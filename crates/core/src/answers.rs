//! Answers in the person's own words: the sentences of their own files that say most about a question, exactly as
//! written there, best first. Nothing is composed, so nothing can be invented: every answer is a stretch of a stored
//! passage (`passage[start..end]`), and the caller opens the file at that passage.
//!
//! The passages come from the search; here they are cut into sentences, each sentence is given a vector by the same
//! embedding model that finds the passages, and the sentences are ranked by how close they are to the question, with a
//! little credit for the question's own words being in them.

use crate::text;
use anyhow::Result;

/// A stretch of a passage, in bytes, on character boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

const TERMINATORS: [char; 6] = ['.', '!', '?', '…', '。', '？'];
const CLOSERS: [char; 8] = ['"', '\'', ')', ']', '”', '’', '»', '」'];
/// Words that end in a full stop without ending the sentence.
const ABBREVIATIONS: [&str; 16] =
    ["mr", "mrs", "ms", "dr", "prof", "st", "vs", "etc", "no", "fig", "inc", "ltd", "tp", "ts", "gs", "th"];

/// Sentences shorter than this are joined to the next one: a heading, a number, "Fig. 3".
const MIN_SENTENCE: usize = 12;

/// Splits a passage into sentences. A sentence ends at `.`, `!`, `?` or `…` that is followed by a space and a capital
/// letter, a digit or a quote, and not after an abbreviation or a single letter; at a blank line; and at the end.
/// A line break inside a sentence (a hard-wrapped page) does not end it. The spans cover the sentences in order, with
/// the white space between them left out.
pub fn sentences(passage: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut flow_from: Option<usize> = None;
    let mut position = 0;
    let flush = |out: &mut Vec<Span>, from: usize, to: usize| {
        out.extend(flow(&passage[from..to]).into_iter().map(|s| Span { start: s.start + from, end: s.end + from }));
    };
    for line in passage.split_inclusive('\n') {
        let start = position;
        position += line.len();
        match block_line(line) {
            Some(inner) => {
                if let Some(from) = flow_from.take() {
                    flush(&mut out, from, start);
                }
                if let Some((a, b)) = inner {
                    out.push(Span { start: start + a, end: start + b });
                }
            }
            None => {
                flow_from.get_or_insert(start);
            }
        }
    }
    if let Some(from) = flow_from {
        flush(&mut out, from, passage.len());
    }
    out
}

/// A line of Markdown that stands by itself: a heading, a list item, a quote or a table row. `Some(None)` is a line with
/// no words in it (the bars under a table's head); `Some(Some((a, b)))` is the words, without the mark or the bars.
#[allow(clippy::type_complexity)]
fn block_line(line: &str) -> Option<Option<(usize, usize)>> {
    let lead = line.len() - line.trim_start().len();
    let body = line.trim_end();
    let rest = &body[lead.min(body.len())..];
    let first = rest.chars().next()?;
    let (mut a, mut b) = (lead, body.len());
    match first {
        '#' => {
            let marks = rest.chars().take_while(|&c| c == '#').count();
            if marks > 6 || !rest[marks..].starts_with(char::is_whitespace) {
                return None;
            }
            a += marks;
        }
        '-' | '*' | '+' | '•' | '>' => {
            if first != '>' && !rest[first.len_utf8()..].starts_with(char::is_whitespace) {
                return None;
            }
            a += first.len_utf8();
        }
        '|' => {
            a += 1;
            if body[a..].ends_with('|') {
                b -= 1;
            }
            if body[a..b].chars().all(|c| matches!(c, '-' | ':' | '|' | ' ')) {
                return Some(None);
            }
        }
        _ => return None,
    }
    let inner = &line[a..b];
    let (front, back) = (inner.len() - inner.trim_start().len(), inner.len() - inner.trim_end().len());
    let (a, b) = (a + front, b - back);
    Some(if a < b { Some((a, b)) } else { None })
}

fn flow(passage: &str) -> Vec<Span> {
    let chars: Vec<(usize, char)> = passage.char_indices().collect();
    let mut spans: Vec<Span> = Vec::new();
    let mut from: Option<usize> = None;
    let mut index = 0;
    let mut last_end = 0;
    while index < chars.len() {
        let (at, c) = chars[index];
        if from.is_none() {
            if c.is_whitespace() {
                index += 1;
                continue;
            }
            from = Some(at);
        }
        let mut cut = false;
        if c == '\n' {
            // A blank line ends a sentence; a lone line break does not.
            let mut next = index + 1;
            while next < chars.len() && chars[next].1 != '\n' && chars[next].1.is_whitespace() {
                next += 1;
            }
            cut = next < chars.len() && chars[next].1 == '\n';
        } else if TERMINATORS.contains(&c) {
            let mut end = index + 1;
            while end < chars.len() && (TERMINATORS.contains(&chars[end].1) || CLOSERS.contains(&chars[end].1)) {
                end += 1;
            }
            let spaced = end < chars.len() && chars[end].1.is_whitespace();
            let opens_new = {
                let mut next = end;
                while next < chars.len() && chars[next].1.is_whitespace() {
                    next += 1;
                }
                next >= chars.len()
                    || chars[next].1.is_uppercase()
                    || chars[next].1.is_numeric()
                    || matches!(chars[next].1, '"' | '“' | '«' | '(' | '[' | '-' | '–' | '—')
            };
            let fullwidth = matches!(c, '。' | '？');
            if (spaced || end >= chars.len() || fullwidth)
                && (opens_new || fullwidth)
                && !is_abbreviation(passage, at, c)
            {
                last_end = chars.get(end).map_or(passage.len(), |&(next, _)| next);
                spans.push(Span { start: from.unwrap_or(at), end: last_end });
                from = None;
                index = end;
                continue;
            }
        }
        if cut {
            spans.push(Span { start: from.unwrap_or(at), end: at });
            from = None;
        }
        index += 1;
    }
    if let Some(start) = from {
        spans.push(Span { start, end: passage.len() });
    }
    // Trim white space from the ends, and join the short ones to the one after them.
    let mut joined: Vec<Span> = Vec::new();
    let mut pending: Option<Span> = None;
    for span in spans {
        let text = &passage[span.start..span.end];
        let (lead, trail) = (text.len() - text.trim_start().len(), text.len() - text.trim_end().len());
        let span = Span { start: span.start + lead, end: span.end - trail };
        if span.start >= span.end {
            continue;
        }
        let span = match pending.take() {
            Some(before) => Span { start: before.start, end: span.end },
            None => span,
        };
        if passage[span.start..span.end].chars().count() < MIN_SENTENCE {
            pending = Some(span);
        } else {
            joined.push(span);
        }
    }
    if let Some(rest) = pending {
        match joined.last_mut() {
            Some(last) => last.end = rest.end,
            None => joined.push(rest),
        }
    }
    let _ = last_end;
    joined
}

fn is_abbreviation(passage: &str, at: usize, c: char) -> bool {
    if c != '.' {
        return false;
    }
    let before = &passage[..at];
    let word: String =
        before.chars().rev().take_while(|c| c.is_alphabetic()).collect::<Vec<_>>().into_iter().rev().collect();
    word.chars().count() == 1 || ABBREVIATIONS.contains(&word.to_lowercase().as_str())
}

/// The share of the question's content words that a sentence has (an ending may differ). 0 for a question with none.
pub fn overlap(question_terms: &[String], sentence: &str) -> f64 {
    if question_terms.is_empty() {
        return 0.0;
    }
    let found = text::matched_words(sentence, question_terms);
    let folded: Vec<String> = found.iter().map(|word| text::fold(word)).collect();
    let covered = question_terms
        .iter()
        .filter(|term| {
            folded
                .iter()
                .any(|word| word == *term || word.starts_with(term.as_str()) || term.starts_with(word.as_str()))
        })
        .count();
    covered as f64 / question_terms.len() as f64
}

/// A sentence that answers, with where it stands.
#[derive(Clone, Debug)]
pub struct Candidate {
    /// Which passage it is in (the position in the list the caller gave).
    pub passage: usize,
    pub span: Span,
    pub cosine: f64,
    pub overlap: f64,
    pub score: f64,
}

/// A sentence with less closeness than this is not an answer: the window says nothing in the files answers it. Set from
/// the benchmark (bench/answers.py, docs/BENCHMARK.md), not by feel. 0.75 was chosen on English alone; Vietnamese
/// sentences come out a little lower in closeness, so the value is the one that keeps at least 96% of the questions that
/// have an answer in both languages.
pub const ENOUGH: f64 = 0.73;

pub fn is_enough(candidate: &Candidate) -> bool {
    candidate.score >= ENOUGH
}

/// How much the question's own words being in a sentence adds to its closeness in meaning.
pub const OVERLAP_WEIGHT: f64 = 0.15;
/// Sentences are read at most this long by the model.
const MODEL_CHARS: usize = 500;
/// At most this many sentences of the passages are given vectors: the first of each passage come first.
const MAX_SENTENCES: usize = 160;

/// The best sentence of each passage, best first. `question_vector` is the question as the model reads a question;
/// Turns texts into vectors.
pub type Embedder<'a> = dyn FnMut(&[String]) -> Result<Vec<Vec<f32>>> + 'a;

/// `embed` turns texts into vectors as the model reads documents (it adds the prompt). A sentence is only ever a stretch
/// of its passage.
pub fn rank(
    question: &str, question_vector: &[f32], passages: &[&str], embed: &mut Embedder<'_>,
) -> Result<Vec<Candidate>> {
    let terms: Vec<String> = crate::search::terms(question);
    let mut all: Vec<(usize, Span)> = Vec::new();
    for (index, passage) in passages.iter().enumerate() {
        for span in sentences(passage) {
            if all.len() < MAX_SENTENCES {
                all.push((index, span));
            }
        }
    }
    let texts: Vec<String> = all
        .iter()
        .map(|&(index, span)| passages[index][span.start..span.end].chars().take(MODEL_CHARS).collect())
        .collect();
    let vectors = if texts.is_empty() { Vec::new() } else { embed(&texts)? };
    let mut best: Vec<Option<Candidate>> = vec![None; passages.len()];
    for ((index, span), vector) in all.into_iter().zip(vectors) {
        let cosine = crate::search::dot(question_vector, &vector) as f64;
        let share = overlap(&terms, &passages[index][span.start..span.end]);
        let score = cosine + OVERLAP_WEIGHT * share;
        if best[index].as_ref().is_none_or(|known| score > known.score) {
            best[index] = Some(Candidate { passage: index, span, cosine, overlap: share, score });
        }
    }
    let mut found: Vec<Candidate> = best.into_iter().flatten().collect();
    found.sort_by(|a, b| {
        b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then(a.passage.cmp(&b.passage))
    });
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indexer::FakeEmbed;

    fn cut(text: &str) -> Vec<&str> {
        sentences(text).into_iter().map(|span| &text[span.start..span.end]).collect()
    }

    #[test]
    fn sentences_end_where_a_reader_would_end_them() {
        let text = "The warranty lasts two years from the day of purchase. It does not cover water damage! Dr. Lee signed it on 3.5 March. Was it paid?\n\nA new paragraph about shipping and returns starts here.";
        let parts = cut(text);
        assert_eq!(parts.len(), 5, "{parts:?}");
        assert!(parts[0].ends_with("purchase."));
        assert!(parts[2].starts_with("Dr. Lee") && parts[2].ends_with("March."), "{parts:?}");
        assert!(parts[4].starts_with("A new paragraph"));
    }

    #[test]
    fn a_hard_wrapped_page_keeps_its_sentences_whole() {
        let parts = cut("The refund is paid within fourteen\ndays of the return reaching us, by the same\nmeans as the payment. Postage is not refunded.");
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!(parts[0].contains("fourteen\ndays"));
    }

    #[test]
    fn headings_list_marks_and_table_bars_are_not_part_of_a_sentence() {
        let parts = cut("# Ghi chú vườn\nCây cà chua cần tưới nước mỗi sáng sớm.\n\n- Buy tomato seeds today\n- Water the plants daily\n> A quoted line of the note\n| Item | Price |\n|---|---|\n| Tea | 4 euro |\n-5 degrees is cold. 3-4 days.");
        assert_eq!(
            parts,
            [
                "Ghi chú vườn",
                "Cây cà chua cần tưới nước mỗi sáng sớm.",
                "Buy tomato seeds today",
                "Water the plants daily",
                "A quoted line of the note",
                "Item | Price",
                "Tea | 4 euro",
                "-5 degrees is cold. 3-4 days."
            ]
        );
    }

    #[test]
    fn vietnamese_sentences_split_too() {
        let parts = cut("Bảo hành máy xay kéo dài hai năm kể từ ngày mua. Không bảo hành khi máy bị ướt! Liên hệ cửa hàng gần nhất để được hỗ trợ.");
        assert_eq!(parts.len(), 3, "{parts:?}");
    }

    /// The promise: whatever the text, every answer is exactly a stretch of the passage it came from.
    #[test]
    fn an_answer_is_always_a_stretch_of_its_passage_whatever_the_text() {
        let alphabet: Vec<char> = "abc dèé ẩữ. ! ? … 。 \n \n\n 3 .5 \"”» Dr. A B".chars().collect();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..400 {
            let length = (next() % 200) as usize;
            let passage: String = (0..length).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
            let spans = sentences(&passage);
            let mut after = 0;
            for span in &spans {
                assert!(
                    span.start >= after && span.start < span.end && span.end <= passage.len(),
                    "{passage:?} {spans:?}"
                );
                assert!(passage.is_char_boundary(span.start) && passage.is_char_boundary(span.end));
                assert_eq!(&passage[span.start..span.end], passage[span.start..span.end].trim());
                after = span.end;
            }
            let mut embed = |texts: &[String]| -> Result<Vec<Vec<f32>>> {
                Ok(texts.iter().map(|t| FakeEmbed::vector(t)).collect())
            };
            let found = rank("what a b c", &FakeEmbed::vector("what a b c"), &[passage.as_str()], &mut embed).unwrap();
            for candidate in found {
                assert!(spans.contains(&candidate.span));
            }
        }
    }

    #[test]
    fn the_sentence_that_says_it_comes_first_and_is_quoted_exactly() {
        let passages = [
            "Our office opens at nine. Parking is free for visitors after five in the evening.",
            "The warranty on the blender lasts two years from purchase. Water damage is not covered by the warranty.",
        ];
        let mut embed =
            |texts: &[String]| -> Result<Vec<Vec<f32>>> { Ok(texts.iter().map(|t| FakeEmbed::vector(t)).collect()) };
        let question = "how long does the blender warranty last";
        let found = rank(question, &FakeEmbed::vector(question), &passages, &mut embed).unwrap();
        assert_eq!(found[0].passage, 1);
        let said = &passages[1][found[0].span.start..found[0].span.end];
        assert_eq!(said, "The warranty on the blender lasts two years from purchase.");
    }
}
