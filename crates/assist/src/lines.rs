//! The transcript as a model is given it: each line with a number, so what it writes can say
//! which line it's from, and the number is taken back to the moment in the call.

use std::collections::{BTreeMap, BTreeSet};

use recallcraft_model::digest::moment;
use recallcraft_model::{Call, Line, time};

/// How often a line says how far into the call it is.
const CLOCK_EVERY_MS: u64 = 5 * 60_000;
/// Lines given either side of one that has the question's words.
const AROUND: usize = 3;

/// Numbered lines, of one call or several.
#[derive(Clone, Debug, Default)]
pub struct Script {
    pub text: String,
    /// The call and moment of each line, the first being number 1.
    moments: Vec<(String, u64)>,
}

/// A line as it's given: who, and what they said, on one line.
fn said(call: &Call, l: &Line, your_name: &str) -> String {
    format!("{}: {}\n", call.line_name(l, your_name), l.text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// How many letters some lines are, given.
pub fn letters(call: &Call, lines: &[Line], your_name: &str) -> usize {
    lines.iter().map(|l| said(call, l, your_name).len() + 7).sum()
}

impl Script {
    /// Adds a call's lines (those of `only`, by their place, when it's given).
    pub fn add(&mut self, call: &Call, lines: &[Line], only: Option<&BTreeSet<usize>>, your_name: &str) {
        let mut clock = 0;
        let mut last: Option<usize> = None;
        for (i, l) in lines.iter().enumerate() {
            if only.is_some_and(|o| !o.contains(&i)) {
                continue;
            }
            if only.is_some() && last.is_some_and(|p| p + 1 != i) {
                self.text.push_str("…\n");
            }
            let into = l.start_ms.saturating_sub(call.started_ms);
            if into >= clock {
                self.text.push_str(&format!("({} into the call)\n", time::clock(into)));
                clock = (into / CLOCK_EVERY_MS + 1).saturating_mul(CLOCK_EVERY_MS);
            }
            self.moments.push((call.id.clone(), l.start_ms));
            self.text.push_str(&format!("[{}] {}", self.moments.len(), said(call, l, your_name)));
            last = Some(i);
        }
    }

    /// The moment of a line, by its number (0 when there's no such line).
    pub fn at_ms(&self, n: u64) -> u64 {
        self.moment(n).map_or(0, |(_, ms)| *ms)
    }

    fn moment(&self, n: u64) -> Option<&(String, u64)> {
        self.moments.get(usize::try_from(n).ok()?.checked_sub(1)?)
    }

    /// What the model wrote, its line numbers ("[12]", "[3, 7-9]") made moments that stay true
    /// however the transcript is numbered next time. Numbers of no line go.
    pub fn cite(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len() + 64);
        let mut rest = text;
        while let Some(open) = rest.find('[') {
            let (before, from) = rest.split_at(open);
            out.push_str(before);
            let inside = from.get(1..).unwrap_or_default();
            let Some(numbers) = inside.find(']').and_then(|end| line_numbers(inside.get(..end)?).map(|n| (n, end))) else {
                out.push('[');
                rest = inside;
                continue;
            };
            let (numbers, end) = numbers;
            // (The moment stands right after the word it's from.)
            out.truncate(out.trim_end_matches(' ').len());
            for (call, ms) in numbers.iter().filter_map(|n| self.moment(*n)) {
                out.push_str(&moment(call, *ms));
            }
            rest = inside.get(end + 1..).unwrap_or_default();
        }
        out.push_str(rest);
        out
    }
}

/// The numbers in "12", "3, 7-9", "lines 3 and 4": the first of each stretch. None when it's
/// anything else in brackets.
fn line_numbers(inside: &str) -> Option<Vec<u64>> {
    if inside.len() > 80 {
        return None;
    }
    let mut out = Vec::new();
    for w in inside.split([',', ';', ' ']).map(str::trim).filter(|w| !w.is_empty()) {
        let w = w.to_ascii_lowercase();
        if ["line", "lines", "and", "&"].contains(&w.as_str()) {
            continue;
        }
        let first = w.trim_start_matches(['l', '#']).split(['-', '–']).next().unwrap_or_default().to_string();
        if !w.trim_start_matches(['l', '#']).chars().all(|c| c.is_ascii_digit() || c == '-' || c == '–') {
            return None;
        }
        out.push(first.parse().ok()?);
        if out.len() >= 8 {
            break;
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Words that say nothing about what a question is about.
const SMALL: &[&str] = &[
    "the", "and", "for", "are", "was", "were", "with", "that", "this", "what", "when", "where", "who", "whom", "why", "how", "did", "does", "about",
    "from", "have", "has", "had", "any", "all", "our", "you", "your", "they", "them", "their", "there", "she", "her", "him", "his", "its", "can",
    "could", "should", "would", "will", "say", "said", "says", "tell", "told", "talk", "talked", "call", "calls", "meeting", "meetings", "anyone",
    "someone", "everyone", "did", "not", "but", "been", "being", "into", "than", "then", "some", "give", "list", "please", "me", "my", "we", "us",
    "is", "in", "on", "of", "to", "do", "it", "or", "at", "be", "by", "as", "an", "if", "so", "up",
];

/// What a question is about: its words but the small ones, without their endings.
pub fn words(question: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in question.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 2 && !SMALL.contains(w)) {
        let long = w.chars().count();
        let stem =
            ["ing", "ed", "es", "s"].iter().find_map(|e| w.strip_suffix(e).filter(|s| s.chars().count() >= 4)).filter(|_| long >= 5).unwrap_or(w);
        if !out.iter().any(|o| o == stem) && out.len() < 24 {
            out.push(stem.to_string());
        }
    }
    out
}

/// How much each of the question's words says: one that's in few lines says more.
pub fn weights<'a>(words: &[String], texts: impl Iterator<Item = &'a str>) -> BTreeMap<String, f32> {
    let mut count: BTreeMap<String, u32> = words.iter().map(|w| (w.clone(), 0)).collect();
    let mut all = 0u32;
    for t in texts {
        let t = t.to_lowercase();
        all = all.saturating_add(1);
        for (w, n) in &mut count {
            if t.contains(w.as_str()) {
                *n = n.saturating_add(1);
            }
        }
    }
    count.into_iter().map(|(w, n)| (w, if n == 0 { 0.0 } else { (1.0 + all as f32 / n as f32).ln() })).collect()
}

/// How much a text is about the question.
pub fn score(text: &str, weights: &BTreeMap<String, f32>) -> f32 {
    let t = text.to_lowercase();
    weights.iter().filter(|(w, _)| t.contains(w.as_str())).map(|(_, x)| *x).sum()
}

/// The lines of a call most about a question, with those around them, `most` letters at most.
pub fn about(call: &Call, lines: &[Line], weights: &BTreeMap<String, f32>, your_name: &str, most: usize) -> BTreeSet<usize> {
    let mut ranked: Vec<(usize, f32)> =
        lines.iter().enumerate().map(|(i, l)| (i, score(&said(call, l, your_name), weights))).filter(|(_, s)| *s > 0.0).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut out = BTreeSet::new();
    let mut used = 0usize;
    for (i, _) in ranked {
        let near: Vec<usize> = (i.saturating_sub(AROUND)..=i.saturating_add(AROUND)).filter(|k| *k < lines.len() && !out.contains(k)).collect();
        let more: usize = near.iter().filter_map(|k| lines.get(*k)).map(|l| said(call, l, your_name).len() + 9).sum();
        if used + more > most {
            break;
        }
        used += more;
        out.extend(near);
    }
    out
}

#[cfg(test)]
mod tests {
    use recallcraft_model::Speaker;

    use super::*;

    fn call() -> (Call, Vec<Line>) {
        let mut c = Call { id: "c1".into(), started_ms: 1_000_000, ..Call::default() };
        c.set_name(Speaker::Voice(1), "Jane Doe");
        let said =
            ["The export is late", "Why is\nthat?", "The parser broke on Tuesday", "Fine", "Lunch then", "At noon", "Yes", "Soup", "Good", "Bye"];
        let lines = said
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let at = 1_000_000 + i as u64 * 60_000;
                Line { start_ms: at, end_ms: at + 1000, speaker: if i % 2 == 0 { Speaker::Voice(1) } else { Speaker::Me }, text: (*t).into() }
            })
            .collect();
        (c, lines)
    }

    #[test]
    fn lines_are_numbered_and_said_by_whom() {
        let (c, lines) = call();
        let mut s = Script::default();
        s.add(&c, &lines, None, "Bill");
        assert!(s.text.starts_with("(0:00 into the call)\n[1] Jane Doe: The export is late\n[2] Bill: Why is that?\n"), "{}", s.text);
        assert!(s.text.contains("(5:00 into the call)\n[6] Bill: At noon\n"), "{}", s.text);
        assert_eq!((s.at_ms(3), s.at_ms(0), s.at_ms(99)), (1_120_000, 0, 0));
        // A second call goes on with the numbers.
        let other = Call { id: "c2".into(), started_ms: 5_000_000, ..Call::default() };
        s.add(&other, &[Line { start_ms: 5_000_000, end_ms: 5_000_100, speaker: Speaker::Me, text: "Hello".into() }], None, "Bill");
        assert_eq!(s.cite("As said [11]."), "As said[@c2/5000000].");
    }

    #[test]
    fn numbers_the_model_gives_become_moments() {
        let (c, lines) = call();
        let mut s = Script::default();
        s.add(&c, &lines, None, "");
        assert_eq!(s.cite("It broke [3]. Fine[1, 2-4]"), "It broke[@c1/1120000]. Fine[@c1/1000000][@c1/1060000]");
        assert_eq!(s.cite("[lines 1 and 3] [L2]"), "[@c1/1000000][@c1/1120000][@c1/1060000]");
        assert_eq!(s.cite("no such line [99], a [note], open [ and [] end ["), "no such line, a [note], open [ and [] end [");
        assert_eq!(s.cite("né [é] [1"), "né [é] [1");
        assert_eq!(s.cite("[99999999999999999999999]"), "[99999999999999999999999]");
    }

    #[test]
    fn the_lines_about_a_question_are_found() {
        let (c, lines) = call();
        let q = words("What did they say about the parsers on Tuesday?");
        assert_eq!(q, ["parser", "tuesday"]);
        let w = weights(&q, lines.iter().map(|l| l.text.as_str()));
        let got = about(&c, &lines, &w, "Bill", 10_000);
        assert_eq!(got.into_iter().collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
        assert!(about(&c, &lines, &w, "Bill", 20).is_empty(), "no room");
        // By name: who said it counts.
        let w = weights(&words("Jane?"), ["Jane Doe: x"].into_iter());
        assert_eq!(about(&c, &lines, &w, "Bill", 10_000).len(), 10);
        assert!(words("what did they say?").is_empty());
        let mut s = Script::default();
        s.add(&c, &lines, Some(&BTreeSet::from([0, 1, 7])), "Bill");
        assert!(s.text.contains("[2] Bill: Why is that?\n…\n(7:00 into the call)\n[3] Bill: Soup\n"), "{}", s.text);
    }
}
