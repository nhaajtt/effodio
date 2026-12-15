//! Exposed: private data lying open in the person's own files. Fixed rules with checksums and context, nothing learned and
//! nothing sent anywhere. A finding says what the text looks like and where it stands, never that it is certain, and it
//! never holds the value: only the kind, the place (piece, byte offset, length, line) and a reason code. The value is read
//! again from the file when the person asks to see it (`reveal`).

use sha2::{Digest, Sha256};
use std::collections::HashSet;
use unicode_normalization::char::{compose, is_combining_mark};

/// What a finding looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Card,
    Iban,
    Ssn,
    VietnamId,
    Key,
    PrivateKey,
    Seed,
    Password,
}

impl Kind {
    pub const ALL: [Kind; 8] =
        [Kind::Card, Kind::Iban, Kind::Ssn, Kind::VietnamId, Kind::Key, Kind::PrivateKey, Kind::Seed, Kind::Password];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Card => "card",
            Kind::Iban => "iban",
            Kind::Ssn => "ssn",
            Kind::VietnamId => "vn_id",
            Kind::Key => "key",
            Kind::PrivateKey => "private_key",
            Kind::Seed => "seed",
            Kind::Password => "password",
        }
    }

    pub fn parse(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

/// How sure the rule is, in two steps. Neither is "certain".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Likely,
    Possible,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Likely => "likely",
            Level::Possible => "possible",
        }
    }
}

/// One place that looks like private data. No value in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    pub level: Level,
    /// A code for the facts that made the rule fire, e.g. `checksum+groups`; the window turns it into words.
    pub why: &'static str,
    /// Where the value stands in the piece of text it was found in.
    pub start: usize,
    pub len: usize,
    /// From 1.
    pub line: usize,
}

/// Most findings kept for one piece.
pub const MAX_FINDINGS: usize = 200;

/// Every place in `text` that looks like private data, in order. The rules look at the text as a reader of it sees it
/// (`Seen`); the places are those in `text` itself.
pub fn scan(text: &str) -> Vec<Found> {
    match Seen::of(text) {
        None => rules(text),
        Some(seen) => {
            let mut found = rules(&seen.text);
            let lines = Lines::new(text);
            for f in &mut found {
                let (start, end) = (seen.back(f.start), seen.back(f.start + f.len));
                (f.start, f.len, f.line) = (start, end - start, lines.of(start) + 1);
            }
            found
        }
    }
}

fn rules(text: &str) -> Vec<Found> {
    let lines = Lines::new(text);
    let mut found = Vec::new();
    digits(text, &lines, &mut found);
    ibans(text, &lines, &mut found);
    keys(text, &lines, &mut found);
    private_keys(text, &lines, &mut found);
    seeds(text, &lines, &mut found);
    passwords(text, &lines, &mut found);
    found.sort_by_key(|f| (f.start, f.len));
    // The same stretch is reported once: the first rule that claimed it keeps it.
    let mut kept: Vec<Found> = Vec::new();
    for f in found {
        if kept.last().is_some_and(|last| f.start < last.start + last.len) {
            continue;
        }
        kept.push(f);
        if kept.len() >= MAX_FINDINGS {
            break;
        }
    }
    kept
}

/// What a character is to someone, or to a model, that reads the text.
enum Look {
    Itself,
    /// Not seen at all: characters of no width, marks that only steer the direction, control codes.
    Nothing,
    /// Read as this plain character: digits of other scripts and styles, wide letters, odd spaces and dashes.
    As(char),
}

fn look(c: char) -> Look {
    let digit = |zero: u32| char::from_digit((c as u32 - zero) % 10, 10).map_or(Look::Itself, Look::As);
    let code = c as u32;
    match code {
        0x09 | 0x0A | 0x0D | 0x20..=0x7E => Look::Itself,
        0x00..=0x08 | 0x0E..=0x1F | 0x7F..=0x84 | 0x86..=0x9F => Look::Nothing,
        0x0B | 0x0C | 0x85 | 0x2028 | 0x2029 => Look::As('\n'),
        0xA0 | 0x1680 | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000 => Look::As(' '),
        0xAD
        | 0x034F
        | 0x061C
        | 0x115F
        | 0x1160
        | 0x17B4
        | 0x17B5
        | 0x180B..=0x180F
        | 0x200B..=0x200F
        | 0x202A..=0x202E
        | 0x2060..=0x206F
        | 0x3164
        | 0xFE00..=0xFE0F
        | 0xFEFF
        | 0xFFA0
        | 0xFFF0..=0xFFFB
        | 0x1BCA0..=0x1BCA3
        | 0x1D173..=0x1D17A
        | 0xE0000..=0xE0FFF => Look::Nothing,
        0x2010..=0x2015 | 0x2043 | 0x2212 | 0xFE58 | 0xFE63 => Look::As('-'),
        0xB2 => Look::As('2'),
        0xB3 => Look::As('3'),
        0xB9 => Look::As('1'),
        0x2070 | 0x2074..=0x2079 => digit(0x2070),
        0x2080..=0x2089 => digit(0x2080),
        0x24EA => Look::As('0'),
        0x2460..=0x2468 => digit(0x245F),
        0x2776..=0x277E => digit(0x2775),
        0x2780..=0x2788 => digit(0x277F),
        0x278A..=0x2792 => digit(0x2789),
        // The whole row of wide forms stands in the order of the plain ones.
        0xFF01..=0xFF5E => char::from_u32(code - 0xFEE0).map_or(Look::Itself, Look::As),
        // Letters for formulas: bold, italic, script and so on, capitals and small ones in turn.
        0x1D400..=0x1D6A3 => {
            let at = ((code - 0x1D400) % 52) as u8;
            Look::As(if at < 26 { (b'A' + at) as char } else { (b'a' + at - 26) as char })
        }
        0x1D7CE..=0x1D7FF => digit(0x1D7CE),
        0x1FBF0..=0x1FBF9 => digit(0x1FBF0),
        _ => {
            if let Some(zero) = ZEROS.iter().rev().find(|zero| **zero <= code).filter(|zero| code - **zero < 10) {
                return digit(*zero);
            }
            // A letter whose small form takes more or fewer bytes would shift every place after it in its line.
            let small: usize = c.to_lowercase().map(char::len_utf8).sum();
            match (small == c.len_utf8(), c) {
                (true, _) => Look::Itself,
                (_, '\u{130}') => Look::As('I'),
                (_, '\u{212A}') => Look::As('K'),
                (_, '\u{212B}') => Look::As('A'),
                _ => Look::As('x'),
            }
        }
    }
}

/// The zero of every other script whose digits are read as digits; nine more follow each.
const ZEROS: &[u32] = &[
    0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66, 0x0DE6, 0x0E50,
    0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50,
    0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0,
    0x112F0, 0x11450, 0x114D0, 0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x16A60,
    0x16AC0, 0x16B50, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E950,
];

/// A text as it is read, with the way back to the places in the text itself.
struct Seen {
    text: String,
    /// (place in `text`, place in the original) wherever the distance between the two changes, in order.
    turns: Vec<(usize, usize)>,
}

impl Seen {
    /// `None` when the text reads just as it stands, as nearly every text does.
    fn of(text: &str) -> Option<Seen> {
        let changes = |c: char| !matches!(c, '\t' | '\n' | '\r' | ' '..='~') && !matches!(look(c), Look::Itself);
        if !text.chars().any(|c| changes(c) || is_combining_mark(c)) {
            return None;
        }
        let mut seen = Seen { text: String::with_capacity(text.len()), turns: vec![(0, 0)] };
        // The character before, when a mark may still join it.
        let mut before: Option<char> = None;
        for (at, c) in text.char_indices() {
            if is_combining_mark(c) {
                // An accent written by itself: part of the letter before it, and nothing on a digit.
                let Some(last) = before.filter(|last| last.is_alphabetic()) else { continue };
                if let Some(joined) = compose(last, c).filter(|_| seen.text.ends_with(last)) {
                    seen.text.pop();
                    seen.text.push(joined);
                    before = Some(joined);
                }
                continue;
            }
            let shown = match look(c) {
                Look::Nothing => continue,
                Look::Itself => c,
                Look::As(plain) => plain,
            };
            let (here, there) = *seen.turns.last().expect("one from the start");
            if at - there != seen.text.len() - here {
                seen.turns.push((seen.text.len(), at));
            }
            seen.text.push(shown);
            before = Some(shown);
        }
        seen.turns.push((seen.text.len(), text.len()));
        Some(seen)
    }

    fn back(&self, at: usize) -> usize {
        let (here, there) = self.turns[self.turns.partition_point(|(here, _)| *here <= at) - 1];
        there + (at - here)
    }
}

struct Lines {
    starts: Vec<usize>,
}

impl Lines {
    fn new(text: &str) -> Lines {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
        Lines { starts }
    }
    /// The line (from 0) holding byte `at`.
    fn of(&self, at: usize) -> usize {
        self.starts.partition_point(|&s| s <= at) - 1
    }
    fn range(&self, line: usize, text: &str) -> (usize, usize) {
        let start = self.starts[line];
        let end = self.starts.get(line + 1).map_or(text.len(), |&n| n - 1);
        (start, end.max(start))
    }
    /// The text of the line holding `at` and of the one before it, lowercased: where the context words are looked for.
    fn context(&self, at: usize, text: &str) -> String {
        let line = self.of(at);
        let from = if line > 0 { self.range(line - 1, text).0 } else { 0 };
        near(text, from, at, self.range(line, text).1)
    }
    fn own_line(&self, at: usize, text: &str) -> String {
        let (from, to) = self.range(self.of(at), text);
        near(text, from, at, to)
    }
}

/// How far from a value a word about it may stand, in bytes, in a line that never ends (a whole file in one line).
const REACH: usize = 2000;

/// `text[from..to]` around `at`, lowercased, not further than `REACH` from it.
fn near(text: &str, from: usize, at: usize, to: usize) -> String {
    let (mut from, mut to) = (from.max(at.saturating_sub(REACH)), to.min(at.saturating_add(REACH)));
    while !text.is_char_boundary(from) {
        from += 1;
    }
    while !text.is_char_boundary(to) {
        to -= 1;
    }
    text[from..to.max(from)].to_lowercase()
}

fn push(found: &mut Vec<Found>, lines: &Lines, kind: Kind, level: Level, why: &'static str, start: usize, len: usize) {
    found.push(Found { kind, level, why, start, len, line: lines.of(start) + 1 });
}

fn has_any(context: &str, words: &[&str]) -> bool {
    words.iter().any(|w| context.contains(w))
}

// ---------------------------------------------------------------------------------------------- numbers

const CARD_WORDS: &[&str] = &[
    "card",
    "visa",
    "mastercard",
    "master card",
    "amex",
    "american express",
    "credit",
    "debit",
    "cvv",
    "cvc",
    "expir",
    "exp.",
    "thẻ",
    "the tin dung",
    "thẻ tín dụng",
    "ngân hàng",
    "payment",
    "pan",
];
const SSN_WORDS: &[&str] = &["ssn", "social security", "ss#", "ss #", "ss number", "taxpayer", "tax id", "itin"];
const VN_ID_WORDS: &[&str] = &[
    "cccd",
    "căn cước",
    "can cuoc",
    "cmnd",
    "cmt",
    "chứng minh",
    "chung minh",
    "số định danh",
    "so dinh danh",
    "citizen id",
    "national id",
    "id card",
    "identity card",
    "identification number",
    "ccd",
];

/// Digits joined by single spaces or dashes, bounded by anything that is not a letter or digit.
struct Run {
    start: usize,
    end: usize,
    groups: Vec<(usize, usize)>,
}

impl Run {
    /// A number written digit by digit.
    fn spelled(&self) -> bool {
        self.groups.len() >= 9 && self.groups.iter().all(|(a, b)| b - a == 1)
    }
}

/// Where the next digit of a number written digit by digit stands (one to a line, with dots or commas between), when
/// what stands at `at` is the gap after a single digit and the next one stands alone too.
fn next_spelled(bytes: &[u8], at: usize) -> Option<usize> {
    let gap = bytes[at..].iter().take(4).take_while(|b| b" \r\n\t-.,|/_*:".contains(b)).count();
    let next = at + gap;
    let alone = bytes.get(next)?.is_ascii_digit() && !bytes.get(next + 1).is_some_and(u8::is_ascii_digit);
    ((1..=3).contains(&gap) && alone).then_some(next)
}

fn runs(text: &str) -> Vec<Run> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        // Not the middle of a word or number.
        let before = text[..i].chars().next_back();
        let glued = before.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let mut groups = Vec::new();
        let start = i;
        let mut j = i;
        let mut spelled = true;
        loop {
            let from = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            groups.push((from, j));
            spelled &= j - from == 1;
            if j + 1 < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'-') && bytes[j + 1].is_ascii_digit() {
                j += 1;
            } else if let Some(next) = spelled.then(|| next_spelled(bytes, j)).flatten() {
                j = next;
            } else {
                break;
            }
        }
        let after = text[j..].chars().next();
        let glued_after = after.is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !glued && !glued_after {
            out.push(Run { start, end: j, groups });
        }
        i = j.max(i + 1);
    }
    out
}

pub fn luhn(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    for (n, d) in digits.iter().rev().enumerate() {
        let mut v = (d - b'0') as u32;
        if n % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    sum.is_multiple_of(10)
}

/// A plausible issuer prefix and length: Visa, Mastercard, American Express, Discover, JCB, Diners, UnionPay.
fn card_shape(digits: &[u8]) -> bool {
    let n = digits.len();
    let p = |k: usize| std::str::from_utf8(&digits[..k.min(n)]).unwrap_or("0").parse::<u32>().unwrap_or(0);
    match n {
        13 => p(1) == 4,
        15 => matches!(p(2), 34 | 37),
        14 => (300..=305).contains(&p(3)) || matches!(p(2), 36 | 38 | 39),
        16 => {
            p(1) == 4
                || (51..=55).contains(&p(2))
                || (2221..=2720).contains(&p(4))
                || p(4) == 6011
                || p(2) == 65
                || (644..=649).contains(&p(3))
                || (3528..=3589).contains(&p(4))
                || p(2) == 62
        }
        17..=19 => p(1) == 4 || p(2) == 62 || p(2) == 65 || p(4) == 6011 || (3528..=3589).contains(&p(4)),
        _ => false,
    }
}

/// Numbers the documentation of payment services print as examples. They pass every check and are not anybody's.
const SAMPLE_CARDS: &[&str] = &[
    "4111111111111111",
    "4242424242424242",
    "4012888888881881",
    "4000056655665556",
    "5555555555554444",
    "5105105105105100",
    "5200828282828210",
    "2223003122003222",
    "378282246310005",
    "371449635398431",
    "6011111111111117",
    "6011000990139424",
    "3056930009020004",
    "30569309025904",
    "3530111333300000",
    "3566002020360505",
    "4222222222222",
    "6200000000000005",
    "4000000000000002",
    "4000000000009995",
];

fn all_same_or_stepping(digits: &[u8]) -> bool {
    digits.windows(2).all(|w| w[0] == w[1])
        || digits.windows(2).all(|w| (w[1] + 10 - w[0]) % 10 == 1)
        || digits.windows(2).all(|w| (w[0] + 10 - w[1]) % 10 == 1)
}

fn standard_groups(groups: &[(usize, usize)]) -> bool {
    let sizes: Vec<usize> = groups.iter().map(|(a, b)| b - a).collect();
    sizes == [4, 4, 4, 4]
        || sizes == [4, 6, 5]
        || sizes == [4, 4, 4, 4, 3]
        || sizes == [4, 4, 4, 4, 2]
        || sizes == [4, 6, 4]
}

/// Province codes of the Vietnamese citizen identity number (the first three digits).
const VN_PROVINCES: &[u32] = &[
    1, 2, 4, 6, 8, 10, 11, 12, 14, 15, 17, 19, 20, 22, 24, 25, 26, 27, 30, 31, 33, 34, 35, 36, 37, 38, 40, 42, 44, 45,
    46, 48, 49, 51, 52, 54, 56, 58, 60, 62, 64, 66, 67, 68, 70, 72, 74, 75, 77, 79, 80, 82, 83, 84, 86, 87, 89, 91, 92,
    93, 94, 95, 96,
];

fn ssn_valid(d: &[u8]) -> bool {
    let n = |a: usize, b: usize| std::str::from_utf8(&d[a..b]).unwrap_or("0").parse::<u32>().unwrap_or(0);
    let area = n(0, 3);
    area != 0 && area != 666 && area < 900 && n(3, 5) != 0 && n(5, 9) != 0 && d != b"078051120" && d != b"219099999"
}

fn digits(text: &str, lines: &Lines, found: &mut Vec<Found>) {
    for run in runs(text) {
        let all: Vec<u8> = run.groups.iter().flat_map(|&(a, b)| text.as_bytes()[a..b].iter().copied()).collect();
        let n = all.len();
        let dashed = text.as_bytes()[run.start..run.end].contains(&b'-');
        let len = run.end - run.start;
        // Cards.
        if (13..=19).contains(&n)
            && card_shape(&all)
            && luhn(&all)
            && !all_same_or_stepping(&all)
            && !SAMPLE_CARDS.contains(&std::str::from_utf8(&all).unwrap_or(""))
        {
            let one_group = run.groups.len() == 1 || run.spelled();
            let grouped = standard_groups(&run.groups);
            if one_group || grouped {
                let near = has_any(&lines.context(run.start, text), CARD_WORDS);
                if near || grouped {
                    let (level, why) = match (near, grouped) {
                        (true, true) => (Level::Likely, "checksum+groups+words"),
                        (true, false) => (Level::Likely, "checksum+words"),
                        _ => (Level::Possible, "checksum+groups"),
                    };
                    push(found, lines, Kind::Card, level, why, run.start, len);
                    continue;
                }
            }
        }
        // US social security number: 3-2-4 with a word that says so, or nine digits with that word on the same line.
        let sizes: Vec<usize> = run.groups.iter().map(|(a, b)| b - a).collect();
        let bare = sizes == [9] || (n == 9 && run.spelled());
        if (sizes == [3, 2, 4] || bare) && ssn_valid(&all) {
            let context = if bare { lines.own_line(run.start, text) } else { lines.context(run.start, text) };
            if has_any(&context, SSN_WORDS) {
                push(found, lines, Kind::Ssn, Level::Likely, "pattern+words", run.start, len);
                continue;
            }
        }
        // Vietnamese citizen identity number: 12 digits with a plausible province code, or the old nine digits, and a word.
        if (run.groups.len() == 1 && !dashed || run.spelled()) && (n == 12 || n == 9) {
            let context = lines.context(run.start, text);
            if has_any(&context, VN_ID_WORDS) {
                if n == 12 {
                    let province = std::str::from_utf8(&all[..3]).unwrap_or("0").parse::<u32>().unwrap_or(0);
                    if VN_PROVINCES.contains(&province) {
                        push(found, lines, Kind::VietnamId, Level::Likely, "province+words", run.start, len);
                    }
                } else {
                    push(found, lines, Kind::VietnamId, Level::Possible, "nine+words", run.start, len);
                }
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------- IBAN

const IBAN_LENGTHS: &[(&str, usize)] = &[
    ("AD", 24),
    ("AE", 23),
    ("AL", 28),
    ("AT", 20),
    ("AZ", 28),
    ("BA", 20),
    ("BE", 16),
    ("BG", 22),
    ("BH", 22),
    ("BR", 29),
    ("BY", 28),
    ("CH", 21),
    ("CR", 22),
    ("CY", 28),
    ("CZ", 24),
    ("DE", 22),
    ("DK", 18),
    ("DO", 28),
    ("EE", 20),
    ("EG", 29),
    ("ES", 24),
    ("FI", 18),
    ("FO", 18),
    ("FR", 27),
    ("GB", 22),
    ("GE", 22),
    ("GI", 23),
    ("GL", 18),
    ("GR", 27),
    ("GT", 28),
    ("HR", 21),
    ("HU", 28),
    ("IE", 22),
    ("IL", 23),
    ("IQ", 23),
    ("IS", 26),
    ("IT", 27),
    ("JO", 30),
    ("KW", 30),
    ("KZ", 20),
    ("LB", 28),
    ("LC", 32),
    ("LI", 21),
    ("LT", 20),
    ("LU", 20),
    ("LV", 21),
    ("LY", 25),
    ("MC", 27),
    ("MD", 24),
    ("ME", 22),
    ("MK", 19),
    ("MR", 27),
    ("MT", 31),
    ("MU", 30),
    ("NL", 18),
    ("NO", 15),
    ("PK", 24),
    ("PL", 28),
    ("PS", 29),
    ("PT", 25),
    ("QA", 29),
    ("RO", 24),
    ("RS", 22),
    ("SA", 24),
    ("SC", 31),
    ("SE", 24),
    ("SI", 19),
    ("SK", 24),
    ("SM", 27),
    ("ST", 25),
    ("SV", 28),
    ("TL", 23),
    ("TN", 24),
    ("TR", 26),
    ("UA", 29),
    ("VA", 22),
    ("VG", 24),
    ("XK", 20),
];

const SAMPLE_IBANS: &[&str] = &[
    "GB82WEST12345698765432",
    "DE89370400440532013000",
    "FR1420041010050500013M02606",
    "NL91ABNA0417164300",
    "ES9121000418450200051332",
    "IT60X0542811101000000123456",
    "CH9300762011623852957",
    "BE68539007547034",
    "AT611904300234573201",
    "GB29NWBK60161331926819",
];

fn iban_valid(compact: &str) -> bool {
    let mut remainder = 0u32;
    for c in compact.chars().skip(4).chain(compact.chars().take(4)) {
        let v = match c {
            '0'..='9' => c as u32 - '0' as u32,
            'A'..='Z' => c as u32 - 'A' as u32 + 10,
            _ => return false,
        };
        remainder = if v >= 10 { (remainder * 100 + v) % 97 } else { (remainder * 10 + v) % 97 };
    }
    remainder == 1
}

fn ibans(text: &str, lines: &Lines, found: &mut Vec<Found>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        let starts_here = bytes[i].is_ascii_uppercase()
            && bytes[i + 1].is_ascii_uppercase()
            && bytes[i + 2].is_ascii_digit()
            && bytes[i + 3].is_ascii_digit()
            && !text[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !starts_here {
            i += 1;
            continue;
        }
        let Some(&(_, want)) = IBAN_LENGTHS.iter().find(|(code, _)| code.as_bytes() == &bytes[i..i + 2]) else {
            i += 1;
            continue;
        };
        // Gather letters and digits, allowing one space between them, until the length is reached.
        let mut compact = String::new();
        let mut j = i;
        while j < bytes.len() && compact.len() < want {
            let c = bytes[j];
            if c.is_ascii_alphanumeric() {
                compact.push(c as char);
                j += 1;
            } else if c == b' ' && j + 1 < bytes.len() && bytes[j + 1].is_ascii_alphanumeric() {
                j += 1;
            } else {
                break;
            }
        }
        let bounded = !text[j..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
        if compact.len() == want
            && bounded
            && compact.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && iban_valid(&compact)
            && !SAMPLE_IBANS.contains(&compact.as_str())
        {
            let spaced = text[i..j].contains(' ');
            let near = has_any(
                &lines.context(i, text),
                &["iban", "account", "bank", "tài khoản", "ngân hàng", "swift", "bic"],
            );
            let why = if near || spaced { "checksum+length+words" } else { "checksum+length" };
            push(found, lines, Kind::Iban, Level::Likely, why, i, j - i);
            i = j;
            continue;
        }
        i += 4;
    }
}

// --------------------------------------------------------------------------------------------- keys, tokens

fn entropy(value: &str) -> f64 {
    let mut counts = std::collections::HashMap::<char, f64>::new();
    let mut total = 0.0f64;
    for c in value.chars() {
        *counts.entry(c).or_insert(0.0) += 1.0;
        total += 1.0;
    }
    if total == 0.0 {
        return 0.0;
    }
    -counts.values().map(|&n| (n / total) * (n / total).log2()).sum::<f64>()
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '=' | '.')
}

fn placeholder(value: &str) -> bool {
    let low = value.to_lowercase();
    const MARKS: &[&str] = &[
        "example",
        "xxxx",
        "your",
        "sample",
        "dummy",
        "placeholder",
        "changeme",
        "change_me",
        "redacted",
        "<",
        ">",
        "{{",
        "${",
        "****",
        "....",
        "test",
        "fake",
        "insert",
        "token_here",
        "key_here",
        "0000000",
    ];
    MARKS.iter().any(|m| low.contains(m)) || value.chars().all(|c| c == value.chars().next().unwrap_or('x'))
}

fn is_hex(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|c| c.is_ascii_hexdigit())
}

/// Known shapes: the prefix that the service prints on the key it issues, the characters after it, and the least length.
fn shaped(token: &str) -> Option<&'static str> {
    let body = |prefix: &str, min: usize, ok: fn(char) -> bool| {
        token.strip_prefix(prefix).is_some_and(|rest| rest.len() >= min && rest.chars().all(ok))
    };
    let alnum = |c: char| c.is_ascii_alphanumeric();
    let urlsafe = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if (body("AKIA", 16, |c| c.is_ascii_uppercase() || c.is_ascii_digit())
        || body("ASIA", 16, |c| c.is_ascii_uppercase() || c.is_ascii_digit()))
        && token.len() == 20
    {
        return Some("aws");
    }
    if body("ghp_", 36, alnum)
        || body("gho_", 36, alnum)
        || body("ghu_", 36, alnum)
        || body("ghs_", 36, alnum)
        || body("ghr_", 36, alnum)
    {
        return Some("github");
    }
    if body("github_pat_", 40, urlsafe) {
        return Some("github");
    }
    if body("sk_live_", 24, alnum) || body("rk_live_", 24, alnum) {
        return Some("stripe");
    }
    if body("AIza", 35, urlsafe) && token.len() == 39 {
        return Some("google");
    }
    if body("sk-ant-", 30, urlsafe) {
        return Some("anthropic");
    }
    if (body("sk-proj-", 40, urlsafe) || body("sk-", 40, alnum)) && entropy(token) > 3.8 {
        return Some("openai");
    }
    if (token.starts_with("xoxb-")
        || token.starts_with("xoxp-")
        || token.starts_with("xoxa-")
        || token.starts_with("xoxs-"))
        && token.len() >= 24
        && token.matches('-').count() >= 2
    {
        return Some("slack");
    }
    if token.starts_with("glpat-") && token.len() >= 26 {
        return Some("gitlab");
    }
    if token.starts_with("npm_") && token.len() == 40 && token[4..].chars().all(alnum) {
        return Some("npm");
    }
    // A signed token: three base64url parts, the first of which says `{"` .
    if token.starts_with("eyJ") && token.len() >= 40 {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() == 3 && parts.iter().all(|p| p.len() >= 8 && p.chars().all(urlsafe)) {
            return Some("jwt");
        }
    }
    None
}

const KEY_LABELS: &[&str] = &[
    "api_key",
    "apikey",
    "api-key",
    "api key",
    "secret_key",
    "secret key",
    "secret",
    "access_token",
    "auth_token",
    "access token",
    "token",
    "client_secret",
    "private_key",
    "bearer",
    "authorization",
    "khóa api",
    "mã bí mật",
];
const HASH_LABELS: &[&str] = &["sha", "md5", "hash", "checksum", "commit", "digest", "etag", "uuid", "guid", "id:"];

fn keys(text: &str, lines: &Lines, found: &mut Vec<Found>) {
    let bytes = text.as_bytes();
    // Shapes: any token that looks like what a service issues.
    let mut i = 0;
    while i < bytes.len() {
        let c = text[i..].chars().next().unwrap_or(' ');
        if !is_token_char(c) {
            i += c.len_utf8();
            continue;
        }
        let start = i;
        while i < bytes.len() && is_token_char(text[i..].chars().next().unwrap_or(' ')) {
            i += 1;
        }
        let token = text[start..i].trim_end_matches(['.', '=']);
        let token = if token.starts_with("eyJ") { &text[start..i] } else { token };
        if token.len() >= 20 && !placeholder(token) && shaped(token).is_some() {
            push(found, lines, Kind::Key, Level::Likely, "shape", start, token.len());
        }
    }
    // Labelled: `api_key = value`, long and random-looking.
    let claimed: HashSet<usize> = found.iter().map(|f| f.start).collect();
    for (at, line) in text.match_indices('\n').map(|(a, _)| a + 1).chain(std::iter::once(0)).map(|s| {
        let end = text[s..].find('\n').map_or(text.len(), |e| s + e);
        (s, &text[s..end])
    }) {
        let low = line.to_lowercase();
        if low.len() != line.len() || has_any(&low, HASH_LABELS) {
            continue;
        }
        for label in KEY_LABELS {
            let Some(p) = low.find(label) else { continue };
            let after = &line[(p + label.len()).min(line.len())..];
            let rest = after.trim_start_matches(['"', '\'', ' ', '\t']);
            let Some(rest) = rest.strip_prefix([':', '=']) else { continue };
            let skipped = after.len() - rest.len();
            let value_start = rest.trim_start_matches([' ', '\t', '"', '\'']);
            let value: String = value_start.chars().take_while(|c| is_token_char(*c)).collect();
            let offset = at + p + label.len() + skipped + (rest.len() - value_start.len());
            let letters = value.chars().filter(|c| c.is_ascii_alphabetic()).count();
            let digits = value.chars().filter(|c| c.is_ascii_digit()).count();
            let hex_hash = is_hex(&value) && matches!(value.len(), 32 | 40 | 64);
            if value.len() >= 20
                && !placeholder(&value)
                && !hex_hash
                && letters >= 4
                && digits >= 2
                && entropy(&value) >= 3.5
                && (value.len() - letters - digits) * 2 < value.len()
                && !claimed.contains(&offset)
            {
                push(found, lines, Kind::Key, Level::Possible, "label+random", offset, value.len());
                break;
            }
        }
    }
}

fn private_keys(text: &str, lines: &Lines, found: &mut Vec<Found>) {
    let mut from = 0;
    while let Some(p) = text[from..].find("-----BEGIN ") {
        let start = from + p;
        from = start + 11;
        // The header is one short line.
        let Some(h) = text.as_bytes()[from..].iter().take(100).position(|b| *b == b'-') else { continue };
        let header = &text[from..from + h];
        if !header.ends_with("PRIVATE KEY") && !header.ends_with("PRIVATE KEY BLOCK") {
            continue;
        }
        let Some(rest) = text[from + h..].strip_prefix("-----") else { continue };
        if !rest.starts_with(['\n', '\r']) {
            continue;
        }
        let body_start = from + h + 5;
        // No end after this one means no end after any later one.
        let Some(e) = text[body_start..].find("-----END ") else { break };
        let body = &text[body_start..body_start + e];
        let payload: usize = body
            .lines()
            .filter(|l| !l.contains(':'))
            .map(|l| l.trim())
            .filter(|l| l.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')))
            .map(str::len)
            .sum();
        // A tutorial that shows the header words has no body to speak of.
        if payload >= 80 && !body.to_lowercase().contains("example") {
            push(found, lines, Kind::PrivateKey, Level::Likely, "block", start, body_start + e - start);
        }
        from = body_start + e;
    }
}

// ------------------------------------------------------------------------------------------ seed phrases

/// The English BIP-39 word list (2048 words, sorted), as published with the standard.
pub fn wordlist() -> &'static Vec<&'static str> {
    static LIST: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        include_str!("exposed/bip39_english.txt").lines().map(str::trim).filter(|w| !w.is_empty()).collect()
    })
}

/// The phrases that wallet documentation prints. They are valid and nobody's.
const SAMPLE_SEEDS: &[&str] = &[
    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
    "legal winner thank year wave sausage worth useful legal winner thank yellow",
    "letter advice cage absurd amount doctor acoustic avoid letter advice cage above",
    "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong",
    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon art",
];

fn seed_valid(words: &[&str]) -> bool {
    let list = wordlist();
    let mut bits: Vec<bool> = Vec::with_capacity(words.len() * 11);
    for word in words {
        let Ok(index) = list.binary_search(word) else { return false };
        for b in (0..11).rev() {
            bits.push((index >> b) & 1 == 1);
        }
    }
    let checksum_bits = words.len() / 3;
    let entropy_bits = bits.len() - checksum_bits;
    let bytes: Vec<u8> =
        bits[..entropy_bits].chunks(8).map(|c| c.iter().fold(0u8, |acc, &b| (acc << 1) | b as u8)).collect();
    let digest = Sha256::digest(&bytes);
    (0..checksum_bits).all(|k| ((digest[k / 8] >> (7 - k % 8)) & 1 == 1) == bits[entropy_bits + k])
}

fn seeds(text: &str, lines: &Lines, found: &mut Vec<Found>) {
    // Words of letters, with where they stand; a number such as `1.` before a word is allowed between them.
    let mut words: Vec<(usize, usize, String)> = Vec::new();
    let mut i = 0;
    let bytes = text.as_bytes();
    let mut gap_ok: Vec<bool> = Vec::new(); // whether the gap before word k joins it to word k-1
    let mut last_end = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() {
            let s = i;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let gap = &text[last_end..s];
            let joined = !words.is_empty()
                && gap.chars().all(|c| {
                    c == ' '
                        || c == ','
                        || c == '\n'
                        || c == '\r'
                        || c == '\t'
                        || c.is_ascii_digit()
                        || c == '.'
                        || c == ')'
                        || c == ';'
                })
                && gap.matches('\n').count() <= 1;
            gap_ok.push(joined);
            words.push((s, i, text[s..i].to_ascii_lowercase()));
            last_end = i;
        } else {
            i += 1;
        }
    }
    let list = wordlist();
    let in_list: Vec<bool> = words.iter().map(|w| list.binary_search(&w.2.as_str()).is_ok()).collect();
    let mut k = 0;
    while k < words.len() {
        if !in_list[k] {
            k += 1;
            continue;
        }
        let mut e = k + 1;
        while e < words.len() && in_list[e] && gap_ok[e] {
            e += 1;
        }
        let run = e - k;
        if run >= 12 {
            // The longest valid length first, starting at the run's own start.
            for size in [24usize, 21, 18, 15, 12] {
                if size > run {
                    continue;
                }
                for from in k..=(e - size) {
                    let slice: Vec<&str> = words[from..from + size].iter().map(|w| w.2.as_str()).collect();
                    if seed_valid(&slice) && !SAMPLE_SEEDS.contains(&slice.join(" ").as_str()) {
                        let (start, end) = (words[from].0, words[from + size - 1].1);
                        push(found, lines, Kind::Seed, Level::Likely, "checksum+list", start, end - start);
                        k = from + size - 1;
                        break;
                    }
                }
                if k >= e {
                    break;
                }
            }
        }
        k = e.max(k + 1);
    }
}

// ----------------------------------------------------------------------------------------------- passwords

const PASSWORD_LABELS: &[&str] =
    &["password", "passwd", "pwd", "pass", "mật khẩu", "mat khau", "mk", "passcode", "pin"];

fn passwords(text: &str, lines: &Lines, found: &mut Vec<Found>) {
    let mut at = 0;
    // Lines (from 1) that already hold a finding.
    let mut claimed: HashSet<usize> = found.iter().map(|f| f.line).collect();
    for (number, line) in text.split('\n').enumerate() {
        let line_start = at;
        at += line.len() + 1;
        if line.len() > 400 {
            continue;
        }
        let low = line.to_lowercase();
        if low.len() != line.len() {
            // Lowercasing changed byte lengths (rare letters): positions would drift, so the line is left alone.
            continue;
        }
        for label in PASSWORD_LABELS {
            let mut from = 0;
            while let Some(p) = low[from..].find(label) {
                let s = from + p;
                from = s + label.len();
                let before_ok = !low[..s].chars().next_back().is_some_and(|c| c.is_alphanumeric());
                let after = &line[s + label.len()..];
                if !before_ok || after.chars().next().is_some_and(|c| c.is_alphabetic()) {
                    continue;
                }
                let rest = after.trim_start_matches([' ', '\t']);
                let (rest, sep) = if let Some(r) = rest.strip_prefix([':', '=']) {
                    (r, true)
                } else if let Some(r) = rest.strip_prefix("is ").or_else(|| rest.strip_prefix("là ")) {
                    (r, false)
                } else {
                    continue;
                };
                let _ = sep;
                let value = rest.trim();
                let value = value.trim_matches(['"', '\'', '`']);
                let skipped = line.len() - line[s..].len() + (line[s..].len() - rest.len());
                let lead = rest.len() - rest.trim_start().len()
                    + (rest.trim_start().len() - rest.trim_start().trim_start_matches(['"', '\'', '`']).len());
                if value.is_empty()
                    || value.len() < 4
                    || value.len() > 64
                    || value.contains(' ')
                    || value.contains('\t')
                    || placeholder(value)
                    || value.starts_with(['$', '%', '[', '{', '('])
                    || value.eq_ignore_ascii_case("password")
                    || value.chars().all(|c| matches!(c, '*' | '.' | 'x' | 'X' | '-' | '_' | '•'))
                    || (value.ends_with(['.', ',']) && value.len() < 10)
                    || value.chars().all(|c| c.is_ascii_alphabetic())
                        && value.len() < 6
                        && !value.chars().any(|c| c.is_ascii_uppercase())
                {
                    continue;
                }
                if !claimed.insert(number + 1) {
                    continue;
                }
                let offset = line_start + skipped + lead;
                push(found, lines, Kind::Password, Level::Possible, "label+value", offset, value.len());
                break;
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ reading

/// The pieces of text a file is made of, in a fixed order: the parts of a document, the pages of a PDF, the words read
/// out of a picture, the words said in a recording. The same function is used to look for findings and to read one
/// again, so a place found stands for the same text.
///
/// `ocr` is what was read out of the picture: `Some("")` is "looked, nothing written there", `None` is "not read".
/// A file whose text could not be had gives the reason as an error: not looked at is not the same as clean.
pub fn try_pieces(
    path: &std::path::Path, kind: crate::kinds::FileKind, ocr: Option<&str>,
) -> std::result::Result<Vec<String>, String> {
    use crate::kinds::FileKind;
    match kind {
        FileKind::Doc => crate::readers::office::read(path)
            .map(|parts| parts.into_iter().map(|p| p.text).collect())
            .map_err(|error| format!("the file could not be read ({error:#})")),
        FileKind::Pdf => {
            crate::readers::pdf::page_texts(path).map_err(|error| format!("the file could not be read ({error:#})"))
        }
        FileKind::Image | FileKind::Screenshot => match ocr {
            Some(words) => Ok(Some(words.to_string()).filter(|w| !w.is_empty()).into_iter().collect()),
            None => Err(WORDS_NOT_READ.to_string()),
        },
        FileKind::Audio | FileKind::Video => Err(SPEECH_NOT_WRITTEN.to_string()),
    }
}

pub const WORDS_NOT_READ: &str = "the words in the picture were not read";
pub const SPEECH_NOT_WRITTEN: &str = "what is said in it is not written down";

/// As `try_pieces`, with nothing for a file that could not be read. Only for tests: a caller that has to tell "no text"
/// from "not read" uses `try_pieces`.
pub fn pieces(path: &std::path::Path, kind: crate::kinds::FileKind, ocr: Option<&str>) -> Vec<String> {
    try_pieces(path, kind, ocr).unwrap_or_default()
}

/// A finding with the piece it was found in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub piece: usize,
    pub found: Found,
}

pub fn scan_pieces(pieces: &[String]) -> Vec<Place> {
    let mut out = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        for found in scan(piece) {
            if out.len() >= MAX_FINDINGS {
                return out;
            }
            out.push(Place { piece: index, found });
        }
    }
    out
}

/// The value at `place`, read again from the file. Only if the same kind of thing still stands there.
pub fn reveal(pieces: &[String], place: &Place) -> Option<String> {
    let piece = pieces.get(place.piece)?;
    let again = scan(piece);
    again
        .iter()
        .find(|f| f.kind == place.found.kind && f.start == place.found.start && f.len == place.found.len)
        .and_then(|f| piece.get(f.start..f.start + f.len))
        .map(str::to_string)
}

// ------------------------------------------------------------------------------------------------ storage

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS exposed(
    id INTEGER PRIMARY KEY,
    file INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    level TEXT NOT NULL,
    why TEXT NOT NULL,
    piece INTEGER NOT NULL,
    start INTEGER NOT NULL,
    len INTEGER NOT NULL,
    line INTEGER NOT NULL,
    size INTEGER NOT NULL,
    mtime REAL NOT NULL,
    ignored INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS exposed_file ON exposed(file);
CREATE TABLE IF NOT EXISTS exposed_seen(
    file INTEGER PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE, size INTEGER NOT NULL, mtime REAL NOT NULL,
    -- why the file could not be looked at; NULL when it was
    unknown TEXT
);
CREATE TABLE IF NOT EXISTS exposed_ok(
    path TEXT NOT NULL, kind TEXT NOT NULL, piece INTEGER NOT NULL, start INTEGER NOT NULL, len INTEGER NOT NULL,
    size INTEGER NOT NULL, mtime REAL NOT NULL,
    PRIMARY KEY(path, kind, piece, start, len)
);
";

/// One row of the list in the window: what and where, never the value.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Row {
    pub id: i64,
    pub path: String,
    pub file_kind: String,
    pub kind: String,
    pub level: String,
    pub why: String,
    pub piece: i64,
    pub line: i64,
    pub ignored: bool,
}

/// Brings an index from before up to date: the reason a file was not looked at has a column of its own.
pub fn migrate(db: &Connection) -> Result<()> {
    let has: i64 =
        db.query_row("SELECT COUNT(*) FROM pragma_table_info('exposed_seen') WHERE name = 'unknown'", [], |r| {
            r.get(0)
        })?;
    if has == 0 {
        db.execute_batch("ALTER TABLE exposed_seen ADD COLUMN unknown TEXT;")?;
    }
    Ok(())
}

/// Replaces what is known about one file. A finding the person marked "not a problem" stays marked while the file is the
/// same (size and time); a file that changed is looked at again.
pub fn set(db: &Connection, file: i64, path: &str, size: u64, mtime: f64, places: &[Place]) -> Result<()> {
    db.execute("DELETE FROM exposed WHERE file = ?", [file])?;
    db.execute(
        "INSERT OR REPLACE INTO exposed_seen(file, size, mtime, unknown) VALUES(?, ?, ?, NULL)",
        params![file, size as i64, mtime],
    )?;
    let mut insert = db.prepare(
        "INSERT INTO exposed(file, kind, level, why, piece, start, len, line, size, mtime, ignored)
         VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )?;
    for place in places {
        let f = &place.found;
        let ok: Option<i64> = db
            .query_row(
                "SELECT 1 FROM exposed_ok WHERE path = ? AND kind = ? AND piece = ? AND start = ? AND len = ? AND size = ? AND mtime = ?",
                params![path, f.kind.as_str(), place.piece as i64, f.start as i64, f.len as i64, size as i64, mtime],
                |row| row.get(0),
            )
            .optional()?;
        insert.execute(params![
            file,
            f.kind.as_str(),
            f.level.as_str(),
            f.why,
            place.piece as i64,
            f.start as i64,
            f.len as i64,
            f.line as i64,
            size as i64,
            mtime,
            ok.is_some() as i64
        ])?;
    }
    Ok(())
}

/// The file could not be looked at (`why`). What was known about the very same file (size and time) stays as it is: a
/// file another program holds open, or that cannot be read for a moment, loses no finding by being looked at again. A
/// file that changed since, or was never looked at, becomes "not known": no door opens for it.
pub fn set_unknown(db: &Connection, file: i64, size: u64, mtime: f64, why: &str) -> Result<()> {
    let same: Option<i64> = db
        .query_row(
            "SELECT 1 FROM exposed_seen WHERE file = ? AND size = ? AND abs(mtime - ?) < 1.0",
            params![file, size as i64, mtime],
            |r| r.get(0),
        )
        .optional()?;
    if same.is_some() {
        return Ok(());
    }
    db.execute("DELETE FROM exposed WHERE file = ?", [file])?;
    db.execute(
        "INSERT OR REPLACE INTO exposed_seen(file, size, mtime, unknown) VALUES(?, ?, ?, ?)",
        params![file, size as i64, mtime, why],
    )?;
    Ok(())
}

/// What the file is known to be in the state it is in now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Looked {
    /// Looked at, nothing found.
    Clean,
    /// Looked at, and something found.
    Found,
    /// Not looked at (or it could not be), with the reason.
    Unknown(String),
}

/// What is known of the file as it is now (size and time): `None` when it was not looked at in this state at all.
pub fn looked(db: &Connection, file: i64, size: u64, mtime: f64) -> Option<Looked> {
    let seen: Option<Option<String>> = db
        .query_row(
            "SELECT unknown FROM exposed_seen WHERE file = ? AND size = ? AND abs(mtime - ?) < 1.0",
            params![file, size as i64, mtime],
            |r| r.get(0),
        )
        .optional()
        .ok()?;
    if let Some(why) = seen? {
        return Some(Looked::Unknown(why));
    }
    let any: i64 = db.query_row("SELECT COUNT(*) FROM exposed WHERE file = ?", [file], |r| r.get(0)).ok()?;
    Some(if any == 0 { Looked::Clean } else { Looked::Found })
}

/// Whether the file, as it is now (size and time), was looked at and holds no finding: `Some(true)`; looked at and holds
/// one, or could not be looked at: `Some(false)`; not looked at in this state: `None`. Only `Some(true)` opens a door.
pub fn seen_clean(db: &Connection, file: i64, size: u64, mtime: f64) -> Option<bool> {
    looked(db, file, size, mtime).map(|looked| looked == Looked::Clean)
}

/// The last gate: whether `text`, which is about to leave for a program that is not Effodio's window, holds something
/// that looks like private data, whatever is recorded about the file it comes from.
pub fn would_leak(text: &str) -> bool {
    !scan(text).is_empty()
}

pub fn list(db: &Connection, with_ignored: bool) -> Result<Vec<Row>> {
    let mut select = db.prepare(
        "SELECT e.id, f.path, f.kind, e.kind, e.level, e.why, e.piece, e.line, e.ignored
         FROM exposed e JOIN files f ON f.id = e.file
         WHERE (?1 OR e.ignored = 0) ORDER BY f.path, e.piece, e.start LIMIT 5000",
    )?;
    let rows = select
        .query_map([with_ignored], |row| {
            Ok(Row {
                id: row.get(0)?,
                path: row.get(1)?,
                file_kind: row.get(2)?,
                kind: row.get(3)?,
                level: row.get(4)?,
                why: row.get(5)?,
                piece: row.get(6)?,
                line: row.get(7)?,
                ignored: row.get::<_, i64>(8)? != 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// How many findings stand open, and in how many files.
pub fn counts(db: &Connection) -> Result<(i64, i64)> {
    Ok(db.query_row("SELECT COUNT(*), COUNT(DISTINCT file) FROM exposed WHERE ignored = 0", [], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?)
}

/// The ids of files that have an open finding: what an assistant must never be given.
pub fn files_with_findings(db: &Connection) -> Result<Vec<i64>> {
    let mut select = db.prepare("SELECT DISTINCT file FROM exposed")?;
    let ids = select.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
    Ok(ids)
}

/// "Not a problem": remembered for this file as it is now.
pub fn dismiss(db: &Connection, id: i64, ignore: bool) -> Result<()> {
    let row: Option<(String, String, i64, i64, i64, i64, f64)> = db
        .query_row(
            "SELECT f.path, e.kind, e.piece, e.start, e.len, e.size, e.mtime FROM exposed e JOIN files f ON f.id = e.file WHERE e.id = ?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?)),
        )
        .optional()?;
    let Some((path, kind, piece, start, len, size, mtime)) = row else { bail!("that finding is not there any more") };
    if ignore {
        db.execute(
            "INSERT OR REPLACE INTO exposed_ok(path, kind, piece, start, len, size, mtime) VALUES(?, ?, ?, ?, ?, ?, ?)",
            params![path, kind, piece, start, len, size, mtime],
        )?;
    } else {
        db.execute(
            "DELETE FROM exposed_ok WHERE path = ? AND kind = ? AND piece = ? AND start = ? AND len = ?",
            params![path, kind, piece, start, len],
        )?;
    }
    db.execute("UPDATE exposed SET ignored = ? WHERE id = ?", params![ignore as i64, id])?;
    Ok(())
}

/// Forgets every finding (the person turned Exposed off).
pub fn clear(db: &Connection) -> Result<()> {
    db.execute_batch("DELETE FROM exposed; DELETE FROM exposed_ok; DELETE FROM exposed_seen;")?;
    Ok(())
}

/// Text of a picture, read again: Windows' reader. An error when it could not be read.
fn picture_words(path: &Path) -> std::result::Result<String, String> {
    #[cfg(windows)]
    {
        let picture =
            crate::readers::images::load(path).map_err(|error| format!("the picture could not be read ({error:#})"))?;
        crate::readers::winrt::ocr(&picture)
            .map_err(|error| format!("Windows could not read the words in the picture ({error})"))
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(WORDS_NOT_READ.to_string())
    }
}

/// What was said in a recording or a video, as the index holds it: one piece for each stretch of speech, in order.
pub fn spoken_pieces(db: &Connection, file: i64) -> Vec<String> {
    let Ok(mut select) = db.prepare(
        "SELECT f.original FROM segments s JOIN fts f ON f.rowid = s.id
         WHERE s.file = ? AND s.kind = 'sound' AND s.modality = 'none' ORDER BY s.loc, s.id",
    ) else {
        return Vec::new();
    };
    select
        .query_map([file], |row| row.get::<_, Option<String>>(0))
        .map(|rows| rows.flatten().flatten().collect())
        .unwrap_or_default()
}

/// The pieces of a file read afresh from the file itself; the reason when that cannot be done.
pub fn try_read_pieces(
    path: &Path, kind: crate::kinds::FileKind, ocr: bool,
) -> std::result::Result<Vec<String>, String> {
    use crate::kinds::FileKind;
    match kind {
        FileKind::Image | FileKind::Screenshot => {
            if !ocr {
                return Err(WORDS_NOT_READ.to_string());
            }
            let words = picture_words(path)?;
            try_pieces(path, kind, Some(&words))
        }
        _ => try_pieces(path, kind, None),
    }
}

/// As `try_read_pieces`, with nothing for what could not be read (for the window's own use, never for a door).
pub fn read_pieces(path: &Path, kind: crate::kinds::FileKind, ocr: bool) -> Vec<String> {
    try_read_pieces(path, kind, ocr).unwrap_or_default()
}

/// What can be said about the file at `path` now compared with when its findings were made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Same,
    Changed,
    Gone,
}

pub fn standing(path: &Path, size: u64, mtime: f64) -> Standing {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return Standing::Gone };
    if !meta.is_file() {
        return Standing::Gone;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    if meta.len() == size && (modified - mtime).abs() < 1.0 {
        Standing::Same
    } else {
        Standing::Changed
    }
}

/// The value of finding `id`, read again from its file. `None` with the reason when the file moved, changed, or the thing
/// is no longer there. The value is returned to the caller and nowhere else.
pub fn reveal_finding(db: &Connection, id: i64, ocr: bool) -> Result<std::result::Result<String, &'static str>> {
    type Stored = (String, String, String, i64, i64, i64, i64, f64, i64);
    let row: Option<Stored> = db
        .query_row(
            "SELECT f.path, f.kind, e.kind, e.piece, e.start, e.len, e.size, e.mtime, e.file
             FROM exposed e JOIN files f ON f.id = e.file WHERE e.id = ?",
            [id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                ))
            },
        )
        .optional()?;
    let Some((path, file_kind, kind, piece, start, len, size, mtime, file)) = row else { return Ok(Err("gone")) };
    match standing(Path::new(&path), size as u64, mtime) {
        Standing::Gone => return Ok(Err("moved")),
        Standing::Changed => return Ok(Err("changed")),
        Standing::Same => {}
    }
    let file_kind = crate::kinds::FileKind::parse(&file_kind).context("unknown kind of file")?;
    let texts = match file_kind {
        crate::kinds::FileKind::Audio | crate::kinds::FileKind::Video => spoken_pieces(db, file),
        _ => read_pieces(Path::new(&path), file_kind, ocr),
    };
    let kind = Kind::parse(&kind).context("unknown kind of finding")?;
    let place = Place {
        piece: piece as usize,
        found: Found { kind, level: Level::Possible, why: "", start: start as usize, len: len as usize, line: 0 },
    };
    Ok(reveal(&texts, &place).ok_or("not_there"))
}

/// Moves one file to the Recycle Bin: only the exact file the finding was made in, and only while it is still the same
/// file (size and time as when it was looked at) and still where it was. Anything else is refused and nothing is touched.
pub fn recycle_finding(
    db: &Connection, id: i64, bin: &dyn Fn(&Path) -> Result<()>,
) -> Result<std::result::Result<String, &'static str>> {
    let row: Option<(String, i64, f64)> = db
        .query_row(
            "SELECT f.path, e.size, e.mtime FROM exposed e JOIN files f ON f.id = e.file WHERE e.id = ?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((path, size, mtime)) = row else { return Ok(Err("gone")) };
    if path.contains(['*', '?', '\0']) {
        return Ok(Err("refused"));
    }
    match standing(Path::new(&path), size as u64, mtime) {
        Standing::Gone => return Ok(Err("moved")),
        Standing::Changed => return Ok(Err("changed")),
        Standing::Same => {}
    }
    match bin(Path::new(&path)) {
        Ok(()) => Ok(Ok(path)),
        // The place has no Recycle Bin: nothing was touched, and the person is told so.
        Err(error) if error.downcast_ref::<crate::recycle::NoRecycleBin>().is_some() => Ok(Err("no_bin")),
        Err(error) => Err(error),
    }
}

pub use crate::recycle::recycle_bin;
