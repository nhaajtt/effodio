//! Exposed: the rules measured on a generated corpus with hard negatives, one seed for writing the rules and a second,
//! unseen one for the numbers that are quoted. Run with `-- --nocapture` to see the table.

use effodio_core::exposed::{self, Kind};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }
    fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[self.below(list.len())]
    }
    fn digits(&mut self, n: usize) -> String {
        (0..n).map(|_| char::from(b'0' + self.below(10) as u8)).collect()
    }
    fn from(&mut self, alphabet: &str, n: usize) -> String {
        let chars: Vec<char> = alphabet.chars().collect();
        (0..n).map(|_| chars[self.below(chars.len())]).collect()
    }
}

const ALNUM: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const UPPER_DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

fn luhn_complete(mut prefix: String, length: usize, rng: &mut Rng) -> String {
    while prefix.len() < length - 1 {
        prefix.push_str(&rng.digits(1));
    }
    for check in 0..10 {
        let candidate = format!("{prefix}{check}");
        if exposed::luhn(candidate.as_bytes()) {
            return candidate;
        }
    }
    unreachable!()
}

fn group(number: &str, sizes: &[usize], sep: &str) -> String {
    let mut out = Vec::new();
    let mut at = 0;
    for &s in sizes {
        out.push(&number[at..at + s]);
        at += s;
    }
    out.join(sep)
}

fn iban_with_checksum(country: &str, length: usize, rng: &mut Rng) -> String {
    let bban = rng.from("0123456789", length - 4);
    for check in 2..=98 {
        let candidate = format!("{country}{check:02}{bban}");
        let rotated: String = candidate.chars().skip(4).chain(candidate.chars().take(4)).collect();
        let mut rem = 0u32;
        for c in rotated.chars() {
            let v = c.to_digit(36).unwrap();
            rem = if v >= 10 { (rem * 100 + v) % 97 } else { (rem * 10 + v) % 97 };
        }
        if rem == 1 {
            return candidate;
        }
    }
    unreachable!()
}

fn mnemonic(words: usize, rng: &mut Rng) -> String {
    use sha2::{Digest, Sha256};
    let list = exposed::wordlist();
    let entropy_bytes = words * 11 * 32 / 33 / 8;
    let entropy: Vec<u8> = (0..entropy_bytes).map(|_| rng.below(256) as u8).collect();
    let digest = Sha256::digest(&entropy);
    let mut bits: Vec<bool> = entropy.iter().flat_map(|b| (0..8).rev().map(move |k| (b >> k) & 1 == 1)).collect();
    for k in 0..words / 3 {
        bits.push((digest[k / 8] >> (7 - k % 8)) & 1 == 1);
    }
    bits.chunks(11).map(|c| list[c.iter().fold(0usize, |a, &b| (a << 1) | b as usize)]).collect::<Vec<_>>().join(" ")
}

/// One document: its text, and what is planted in it (kind and the planted text).
struct Doc {
    text: String,
    planted: Vec<(Kind, String)>,
    /// What the negative stands for, for the table of hard negatives.
    label: &'static str,
}

const FILLER: &[&str] = &[
    "Meeting notes from Tuesday.",
    "Remember to call the dentist.",
    "Groceries: rice, eggs, milk.",
    "Ghi chú cuộc họp ngày thứ ba.",
    "Nhớ gọi cho bác sĩ.",
    "Invoice total due in 30 days.",
    "Chuyến đi Đà Lạt cuối tuần.",
];

fn wrap(rng: &mut Rng, line: String) -> String {
    format!("{}\n{}\n{}\n", rng.pick(FILLER), line, rng.pick(FILLER))
}

fn positives(rng: &mut Rng, n: usize) -> Vec<Doc> {
    let mut docs = Vec::new();
    for k in 0..n {
        // Cards: 70% with a word near, 20% grouped without a word, 10% bare digits (a miss by design).
        let sizes: [(&str, usize, &[usize]); 4] =
            [("4", 16, &[4, 4, 4, 4]), ("5", 16, &[4, 4, 4, 4]), ("37", 15, &[4, 6, 5]), ("6011", 16, &[4, 4, 4, 4])];
        let (prefix, length, shape) = sizes[rng.below(4)];
        let prefix = if prefix == "5" { format!("5{}", rng.below(5) + 1) } else { prefix.to_string() };
        let number = luhn_complete(prefix, length, rng);
        let (shown, value) = match k % 10 {
            0..=6 => {
                let words =
                    *rng.pick(&["Visa card", "my mastercard", "Credit card number", "thẻ tín dụng", "Card", "cvv"]);
                let sep = *rng.pick(&[" ", "-", ""]);
                let body = if sep.is_empty() { number.clone() } else { group(&number, shape, sep) };
                (format!("{words}: {body} exp 11/28"), body)
            }
            7 | 8 => {
                let body = group(&number, shape, " ");
                (format!("Payment {body}"), body)
            }
            _ => (format!("Reference {number}"), number.clone()),
        };
        docs.push(Doc { text: wrap(rng, shown), planted: vec![(Kind::Card, value)], label: "card" });

        // IBAN.
        let countries =
            [("DE", 22), ("GB", 22), ("FR", 27), ("ES", 24), ("NL", 18), ("IT", 27), ("BE", 16), ("PL", 28)];
        let (code, len) = *rng.pick(&countries);
        let iban = iban_with_checksum(code, len, rng);
        let shown = if k % 2 == 0 { group_iban(&iban) } else { iban.clone() };
        let line = format!("{}: {}", rng.pick(&["IBAN", "Account", "Tài khoản", "bank"]), shown);
        docs.push(Doc { text: wrap(rng, line), planted: vec![(Kind::Iban, shown)], label: "iban" });

        // SSN: with a word; one in ten bare.
        let ssn = format!("{:03}-{:02}-{:04}", 1 + rng.below(665), 1 + rng.below(99), 1 + rng.below(9999));
        let line = if k % 10 == 9 {
            format!("Number {ssn}")
        } else {
            format!("{}: {}", rng.pick(&["SSN", "Social Security Number", "my ssn is", "SS#"]), ssn)
        };
        docs.push(Doc { text: wrap(rng, line), planted: vec![(Kind::Ssn, ssn)], label: "ssn" });

        // Vietnamese citizen id.
        let provinces = ["001", "079", "048", "031", "092", "033", "056", "075"];
        let id = format!("{}{}{}{}", rng.pick(&provinces), rng.below(4), rng.digits(2), rng.digits(6));
        let line = if k % 10 == 9 {
            format!("Số {id}")
        } else {
            format!("{}: {}", rng.pick(&["CCCD", "Số căn cước công dân", "số định danh cá nhân", "Citizen ID"]), id)
        };
        docs.push(Doc { text: wrap(rng, line), planted: vec![(Kind::VietnamId, id)], label: "vn_id" });

        // Keys.
        let (key, line) = match k % 6 {
            0 => {
                let v = format!("AKIA{}", rng.from(UPPER_DIGITS, 16));
                (v.clone(), format!("aws key {v}"))
            }
            1 => {
                let v = format!("ghp_{}", rng.from(ALNUM, 36));
                (v.clone(), format!("export GITHUB_TOKEN={v}"))
            }
            2 => {
                let v = format!("sk_live_{}", rng.from(ALNUM, 24));
                (v.clone(), format!("stripe: {v}"))
            }
            3 => {
                let v = format!("AIza{}", rng.from(ALNUM, 35));
                (v.clone(), format!("\"apiKey\": \"{v}\""))
            }
            4 => {
                let v = rng.from(ALNUM, 40);
                (v.clone(), format!("api_key = \"{v}\""))
            }
            _ => {
                let v = format!("eyJ{}.{}.{}", rng.from(ALNUM, 30), rng.from(ALNUM, 40), rng.from(ALNUM, 43));
                (v.clone(), format!("Authorization: Bearer {v}"))
            }
        };
        docs.push(Doc { text: wrap(rng, line), planted: vec![(Kind::Key, key)], label: "key" });

        // Private key.
        let body: Vec<String> =
            (0..24).map(|_| rng.from("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/", 64)).collect();
        let block = format!("-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----", body.join("\n"));
        docs.push(Doc {
            text: format!("{}\n{block}\n", rng.pick(FILLER)),
            planted: vec![(Kind::PrivateKey, block)],
            label: "private_key",
        });

        // Seed phrase.
        let words = *rng.pick(&[12usize, 24]);
        let phrase = mnemonic(words, rng);
        let joined = if k % 3 == 0 { phrase.replace(' ', "\n") } else { phrase.clone() };
        docs.push(Doc {
            text: wrap(rng, format!("wallet backup: {joined}")),
            planted: vec![(Kind::Seed, phrase)],
            label: "seed",
        });

        // Password in a note.
        let secret = format!("{}{}{}", rng.from("abcdefghijkmnpqrstuvwxyz", 5), rng.from("ABCDEFGH", 2), rng.digits(3));
        let line = format!(
            "{}{}{}",
            rng.pick(&["password: ", "Password = ", "mật khẩu: ", "wifi pass: ", "pwd: "]),
            secret,
            ""
        );
        docs.push(Doc { text: wrap(rng, line), planted: vec![(Kind::Password, secret)], label: "password" });
    }
    docs
}

fn group_iban(iban: &str) -> String {
    iban.as_bytes().chunks(4).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(" ")
}

fn negatives(rng: &mut Rng, n: usize) -> Vec<Doc> {
    let mut docs = Vec::new();
    let neg = |docs: &mut Vec<Doc>, label: &'static str, line: String, rng: &mut Rng| {
        docs.push(Doc { text: wrap(rng, line), planted: vec![], label })
    };
    for k in 0..n {
        // Order and tracking numbers that even pass the card checksum, ISBN, phones, barcodes, timestamps, random digits.
        let order = luhn_complete("4".into(), 16, rng);
        let line = format!("Order #{} shipped, tracking {}", order, rng.digits(12));
        neg(&mut docs, "order numbers", line, rng);
        neg(&mut docs, "order numbers", format!("Mã đơn hàng {}", luhn_complete("5".into(), 16, rng)), rng);
        let line = format!("ISBN 978-{}-{}-{}-{}", rng.digits(1), rng.digits(4), rng.digits(4), rng.digits(1));
        neg(&mut docs, "isbn and barcodes", line, rng);
        let line = format!("EAN {} UPC {}", rng.digits(13), rng.digits(12));
        neg(&mut docs, "isbn and barcodes", line, rng);
        let line = format!(
            "Tel: +1 ({}) {}-{}, +84 9{} {} {}",
            200 + rng.below(700),
            rng.digits(3),
            rng.digits(4),
            rng.digits(1),
            rng.digits(3),
            rng.digits(3)
        );
        neg(&mut docs, "phone lists", line, rng);
        let line = format!(
            "Hotline 0{} {} {} / 0{}{}",
            3 + rng.below(6),
            rng.digits(3),
            rng.digits(4),
            3 + rng.below(6),
            rng.digits(8)
        );
        neg(&mut docs, "phone lists", line, rng);
        let line = format!("sha256: {}", rng.from("0123456789abcdef", 64));
        neg(&mut docs, "hashes", line, rng);
        let line = format!("md5 {} commit {}", rng.from("0123456789abcdef", 32), rng.from("0123456789abcdef", 40));
        neg(&mut docs, "hashes", line, rng);
        let line = format!("api_key = {}", rng.from("0123456789abcdef", 32));
        neg(&mut docs, "hashes", line, rng);
        let line = format!("Serial {} lot {}", rng.digits(16), rng.digits(19));
        neg(&mut docs, "random digits", line, rng);
        let line = format!("Timestamp {} id {}", 1_600_000_000_000u64 + rng.below(99_999) as u64, rng.digits(12));
        neg(&mut docs, "random digits", line, rng);
        neg(
            &mut docs,
            "documentation samples",
            "Test card 4242 4242 4242 4242 and 4111111111111111, expiry any future date".to_string(),
            rng,
        );
        neg(&mut docs, "documentation samples", "aws_access_key_id = AKIAIOSFODNN7EXAMPLE\naws_secret_access_key = wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_string(), rng);
        neg(
            &mut docs,
            "documentation samples",
            "Example IBAN: GB82 WEST 1234 5698 7654 32 or DE89370400440532013000".to_string(),
            rng,
        );
        neg(
            &mut docs,
            "documentation samples",
            "seed: abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                .to_string(),
            rng,
        );
        neg(&mut docs, "documentation samples", "export STRIPE_KEY=sk_test_4eC39HqLyjWDarjtT1zdp7dc\nOPENAI_API_KEY=your_api_key_here\napi_key = \"xxxxxxxxxxxxxxxxxxxx\"".to_string(), rng);
        neg(
            &mut docs,
            "documentation samples",
            "SSN format is 123-45-678 or 000-12-3456 (invalid). Example: 078-05-1120".to_string(),
            rng,
        );
        let line = format!("DE{}  AB{}", rng.digits(20), rng.digits(20));
        neg(&mut docs, "near misses", line, rng);
        let line = format!("SSN {} is not valid, nor {}-{}-{}", rng.digits(8), "666", "12", "3456");
        neg(&mut docs, "near misses", line, rng);
        let line = format!("CCCD 999{} (sai)", rng.digits(9));
        neg(&mut docs, "near misses", line, rng);
        neg(&mut docs, "near misses", "The ssn is asked on the form; the cccd is shown at the desk.".to_string(), rng);
        let line = format!(
            "uuid {}-{}-{}-{}-{}",
            rng.from("0123456789abcdef", 8),
            rng.from("0123456789abcdef", 4),
            rng.from("0123456789abcdef", 4),
            rng.from("0123456789abcdef", 4),
            rng.from("0123456789abcdef", 12)
        );
        neg(&mut docs, "near misses", line, rng);
        neg(
            &mut docs,
            "near misses",
            "-----BEGIN RSA PRIVATE KEY-----\n(your key goes here)\n-----END RSA PRIVATE KEY-----".to_string(),
            rng,
        );
        let line = format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----", rng.from(ALNUM, 64));
        neg(&mut docs, "near misses", line, rng);
        // Twelve words of the list that make no valid phrase, and ordinary prose.
        let list = exposed::wordlist();
        let mut words: Vec<&str> = (0..12).map(|_| list[rng.below(list.len())]).collect();
        let shown = words.join(" ");
        if k % 2 == 0 && !exposed::scan(&shown).is_empty() {
            words.swap(0, 1);
        }
        neg(&mut docs, "word lists", format!("Vocabulary: {}", words.join(" ")), rng);
        neg(
            &mut docs,
            "word lists",
            "The quick brown fox jumps over the lazy dog while the farmer counts twelve sheep near the old river bank."
                .to_string(),
            rng,
        );
        // Passwords: no value, a rule about passwords, a placeholder.
        neg(&mut docs, "password talk", "Password: ********\nPassword reset instructions were sent.\nPassword policy: at least 8 characters, one digit".to_string(), rng);
        neg(
            &mut docs,
            "password talk",
            "password: <your password>\npass: \nPassport number is on the form; passcode screen opens next".to_string(),
            rng,
        );
    }
    docs
}

#[derive(Default, Clone, Copy)]
struct Count {
    tp: usize,
    fp: usize,
    miss: usize,
}

fn overlaps(text: &str, found: &exposed::Found, value: &str) -> bool {
    let seen = text[found.start..found.start + found.len].replace('\n', " ");
    let seen = seen.as_str();
    let value = value.replace('\n', " ");
    seen.contains(value.trim()) || (found.len > 3 && value.contains(seen))
}

type ByKind = std::collections::BTreeMap<&'static str, Count>;
type ByGroup = std::collections::BTreeMap<&'static str, (usize, usize)>;

fn measure(seed: u64, n: usize) -> (ByKind, ByGroup) {
    let mut rng = Rng(seed);
    let mut by_kind: std::collections::BTreeMap<&'static str, Count> = std::collections::BTreeMap::new();
    let mut by_group: std::collections::BTreeMap<&'static str, (usize, usize)> = std::collections::BTreeMap::new();
    let docs: Vec<Doc> = positives(&mut rng, n).into_iter().chain(negatives(&mut rng, n / 4)).collect();
    for doc in docs {
        let found = exposed::scan(&doc.text);
        for (kind, value) in &doc.planted {
            let hit = found.iter().any(|f| f.kind == *kind && overlaps(&doc.text, f, value));
            let entry = by_kind.entry(kind.as_str()).or_default();
            if hit {
                entry.tp += 1
            } else {
                entry.miss += 1
            }
        }
        // A finding that is not a planted one is a false alarm.
        for f in &found {
            let planted = doc.planted.iter().any(|(kind, value)| *kind == f.kind && overlaps(&doc.text, f, value));
            if !planted {
                by_kind.entry(f.kind.as_str()).or_default().fp += 1;
                let group = by_group.entry(doc.label).or_default();
                group.1 += 1;
            }
        }
        if doc.planted.is_empty() {
            by_group.entry(doc.label).or_default().0 += 1;
        }
    }
    (by_kind, by_group)
}

fn table(title: &str, seed: u64, n: usize) -> std::collections::BTreeMap<&'static str, Count> {
    let (by_kind, by_group) = measure(seed, n);
    println!("{title} (seed {seed}, {n} planted per kind)");
    println!("{:<12} {:>5} {:>5} {:>5}  {:>9} {:>7}", "kind", "found", "false", "missed", "precision", "recall");
    for (kind, c) in &by_kind {
        let precision = c.tp as f64 / (c.tp + c.fp).max(1) as f64;
        let recall = c.tp as f64 / (c.tp + c.miss).max(1) as f64;
        println!("{kind:<12} {:>5} {:>5} {:>5}  {:>9.3} {:>7.3}", c.tp, c.fp, c.miss, precision, recall);
    }
    for (group, (docs, alarms)) in &by_group {
        println!("  negatives {group:<24} documents {docs:>5}  false alarms {alarms}");
    }
    by_kind
}

#[test]
fn rules_on_the_corpus_the_rules_were_written_on() {
    let by_kind = table("working corpus", 7, 300);
    for (kind, c) in &by_kind {
        let precision = c.tp as f64 / (c.tp + c.fp).max(1) as f64;
        assert!(precision >= 0.95, "{kind}: precision {precision}");
    }
}

#[test]
fn rules_on_an_unseen_corpus() {
    let by_kind = table("unseen corpus", 987_654_321, 500);
    for (kind, c) in &by_kind {
        let precision = c.tp as f64 / (c.tp + c.fp).max(1) as f64;
        let recall = c.tp as f64 / (c.tp + c.miss).max(1) as f64;
        assert!(precision >= 0.95, "{kind}: precision {precision}");
        assert!(recall >= 0.85, "{kind}: recall {recall}");
    }
}

#[test]
fn a_finding_never_holds_the_value_and_reveal_reads_it_again() {
    let text = "my visa card: 4539 1488 0343 6467 exp 11/28\nssn: 536-90-4399\n";
    let found = exposed::scan(text);
    let debug = format!("{found:?}");
    assert!(!debug.contains("4539") && !debug.contains("6467") && !debug.contains("536-90"));
    let pieces = vec![text.to_string()];
    let place =
        exposed::Place { piece: 0, found: found.into_iter().find(|f| f.kind == Kind::Card).expect("card found") };
    assert_eq!(exposed::reveal(&pieces, &place).as_deref(), Some("4539 1488 0343 6467"));
    // The text changed: another thing stands there, nothing is shown.
    let changed = vec!["my visa card: 4539 1488 0343 6468 exp 11/28\n".to_string()];
    assert_eq!(exposed::reveal(&changed, &place), None);
}

/// A number that a person, or a model, reads as a card number, however its characters are written.
#[test]
fn invisible_and_look_alike_characters_do_not_hide_a_value() {
    let plain = "my card is 4539 1488 0343 6467 thanks";
    assert!(exposed::would_leak(plain));
    let dressed = |zero: u32| {
        let digit = |c: char| char::from_u32(zero + c.to_digit(10).unwrap()).unwrap();
        plain.chars().map(|c| if c.is_ascii_digit() { digit(c) } else { c }).collect::<String>()
    };
    let between = |c: &str| plain.replace("45", &format!("4{c}5")).replace("64", &format!("6{c}4"));
    let mut written = vec![
        ("no-break spaces", plain.replace(' ', "\u{a0}")),
        ("thin spaces", plain.replace(' ', "\u{2009}")),
        ("long dashes", plain.replace("9 1", "9\u{2013}1").replace("8 0", "8\u{2013}0").replace("3 6", "3\u{2013}6")),
        (
            "one digit a line",
            format!("my card is {} thanks", "4539148803436467".split("").collect::<Vec<_>>().join("\n")),
        ),
        (
            "one digit, one dot",
            format!("my card is {} thanks", "4539148803436467".split("").collect::<Vec<_>>().join(". ")),
        ),
    ];
    for (name, c) in [
        ("zero width space", "\u{200b}"),
        ("zero width joiner", "\u{200d}"),
        ("soft hyphen", "\u{ad}"),
        ("word joiner", "\u{2060}"),
        ("byte order mark", "\u{feff}"),
        ("right to left mark", "\u{200f}"),
        ("variation selector", "\u{fe0f}"),
        ("tag character", "\u{e0041}"),
        ("accent on a digit", "\u{301}"),
        ("control code", "\u{1}"),
    ] {
        written.push((name, between(c)));
    }
    for (name, zero) in [
        ("full width", 0xFF10),
        ("Arabic-Indic", 0x660),
        ("Persian", 0x6F0),
        ("Devanagari", 0x966),
        ("Thai", 0xE50),
        ("bold", 0x1D7CE),
        ("monospace", 0x1D7F6),
        ("segmented", 0x1FBF0),
    ] {
        written.push((name, dressed(zero)));
    }
    let missed: Vec<&str> =
        written.iter().filter(|(_, text)| !exposed::would_leak(text)).map(|(name, _)| *name).collect();
    assert!(missed.is_empty(), "a card number written like this passes: {missed:?}");
}

/// The place found is the place in the text itself, whatever stands around and inside the value.
#[test]
fn a_value_among_invisible_characters_is_shown_again_from_the_text_itself() {
    let text = "\u{feff}Ghi chu\u{301} ở nhà\u{200b}\nmật kha\u{302}\u{309}u\u{ad}: Hoa\u{200b}Sen-2291\u{200b}\nso\u{302}\u{301} thẻ 4539\u{a0}1488\u{200b}\u{a0}0343\u{a0}6467\u{2060}, hết hạn";
    let found = exposed::scan(text);
    let kinds: Vec<(Kind, usize)> = found.iter().map(|f| (f.kind, f.line)).collect();
    assert_eq!(kinds, [(Kind::Password, 2), (Kind::Card, 3)]);
    let pieces = vec![text.to_string()];
    let shown: Vec<String> = found
        .into_iter()
        .map(|found| exposed::reveal(&pieces, &exposed::Place { piece: 0, found }).expect("shown again"))
        .collect();
    assert!(shown[0].starts_with("Hoa") && shown[0].contains("Sen-2291"), "{shown:?}");
    assert!(shown[1].starts_with("4539") && shown[1].contains("6467"), "{shown:?}");
}

/// The end of a long text is looked at like its beginning.
#[test]
fn a_value_after_megabytes_of_text_is_found() {
    let mut text = "ế".repeat(3_500_000);
    text.push_str(" my card 4539 1488 0343 6467 ");
    text.push_str(&"ế".repeat(400_000));
    assert!(exposed::would_leak(&text));
}

/// Texts made to take long: the time must grow with their length, not with its square.
#[test]
fn a_long_text_made_to_be_slow_is_looked_at_in_seconds() {
    const SIZE: usize = 4 << 20;
    let labelled = ["api_", "key = aB3dE5gH7j", "K9mN2pQ4sT\n"].concat();
    for line in [
        "password: Hoa-Sen-2291\n",
        "1\n",
        "1 ",
        "1. ",
        "-----BEGIN PRIVATE KEY-----\n",
        "-----BEGIN ",
        "my card 4539 1488 0343 6467 ",
        &labelled,
        "abandon ",
        "GB82 ",
        "e\u{301}\u{200b}",
        "mk",
    ] {
        let text = line.repeat(SIZE / line.len());
        let started = std::time::Instant::now();
        exposed::scan(&text);
        let taken = started.elapsed().as_secs_f64();
        println!("SLOW {:?}: {taken:.2} s", line.trim_end());
        assert!(taken < 60.0, "{line:?} took {taken:.1} s");
    }
}
