# Benchmark

Every number below was measured; the commands are listed so anyone can repeat them. The machine is a shared
desktop (i9-14900KS, Windows 11) that other jobs used at the same time, so times carry some noise.

## Repository benchmark (`bench/run.py`)

200 made-up files, 584 questions with an answer in them and 24 questions with none. Model: EmbeddingGemma 2 Q8_0.

    python bench/run.py <corpus folder> <effodio-helper.exe> --models <models> --home <state> --out result.json --rows rows.json --answers

| | before | after |
|---|---|---|
| first result right (recall@1) | 0.976 | 0.976 |
| right file in the first 10 (recall@10) | 1.000 | 1.000 |
| MRR | 0.985 | 0.985 |
| questions with no answer that still show a "strong" result | 11 of 24 | 2 of 24 |
| questions with no answer where the answers page says "nothing good enough" | 15 of 24 | 22 of 24 |
| questions with an answer where the answers page says "nothing good enough" | 5 of 584 | 12 of 584 |
| search time p50 / p95 | 26.6 / 50.1 ms | 17.8 / 27.8 ms |

The "strong" mark was relative to the best result only, so the best result of a question about nothing was always
strong. It now also needs the meaning to be close (cosine 0.69 or more with the question) or every word of the question
to be in the result. The value 0.69 is the lowest first-result cosine among the 584 questions with an answer (0.693);
no question without an answer reaches above 0.685. A sentence is shown as an answer when its score is at least 0.75,
the point where on this set 99% of the questions with an answer keep one and 78% of those without lose it (on English
XQuAD: 99% and 64%).
The times differ because the runs happened under different machine load; they are not a claim of a faster search.

## Public set: XQuAD (measuring only, CC-BY-SA, not shipped)

`bench/answers.py` indexes each article's paragraphs as files, asks each question, and counts an answer as right when the
sentence given holds the answer text. Every fourth paragraph is left out of the files, and its questions are the
questions without an answer. Source: google-deepmind/xquad at 7d30520c717524000f0d9d2f9c10a069acd9d285
(`xquad.en.json` SHA-256 e4c57d1c9143aaa1c5d265ba5987a65f4e69528d2a98f29d6e75019b10344f29, `xquad.vi.json`
f619a1eb11fb42d3ab0834259e488a65f585447ef6154437bfb7199d85161a04).

English (894 questions with an answer, 296 without):

| | before | after |
|---|---|---|
| right file first / in 10 | 0.960 / 0.999 | 0.960 / 0.999 |
| right sentence given first | 0.822 | 0.817 |
| questions without an answer called strong by search | 282 | 114 |
| questions without an answer met with "nothing good enough" | 14 | 193 |
| questions with an answer met with "nothing good enough" | 0 | 11 |

VIETNAMESE_TABLE

## Time at scale (`crates/core/examples/scale`, release, locked index, synthetic vectors)

Time of one search in milliseconds, p50 / p95.

| segments | meaning, before | meaning, after | query with a common word, before | after |
|---|---|---|---|---|
| 100,000 | 35.5 / 38.0 | 38.3 / 46.5 | 813 / 843 | 43.6 / 52.6 |
| 500,000 | 176.3 / 193.8 | 187.9 / 198.6 | 3,981 / 4,327 | 221.7 / 233.0 |

Plain (unlocked) index: 100,000 segments, meaning 35.9 / 39.0 before and 36.2 / 40.7 after, common word 266 / 287
before and 38.9 / 43.4 after; 500,000 segments, meaning 183.9 / 193.7 before and 173.3 / 186.8 after, common word
1,324 / 1,401 before and 188.4 / 206.0 after. A query made only of a common word: 54.9 / 71.9 ms at 100,000 and
211.6 / 225.0 ms at 500,000 (locked).

A word found in more than 5% of the segments (at least 500) is left out of the keyword step when the question holds a
rarer word, and otherwise only the newest 2,000 segments holding it are looked at. This costs nothing on the 200-file
benchmark (no word reaches the 500 floor).

## What is not claimed

- XQuAD paragraphs are short and clean; real files are not. The numbers say how the method behaves, not how many of
  your questions it will answer.
- The 0.69 value was chosen on the repository questions it is reported on. The 0.75 value was chosen looking at both
  the repository questions and the English XQuAD questions; no set was kept apart for it, so the "after" columns are
  not a test on unseen data.
