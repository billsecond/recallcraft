//! A call in short: what it was about, what was decided, who's to do what, and the subjects in
//! turn; and the questions the owner asked about it, with their answers.
//!
//! Written by a language model on this computer, so it's as hostile as any other file: every
//! text is clipped, every list cut short, and a moment that isn't in the call is dropped.

use serde::{Deserialize, Serialize};

use crate::call::{MAX_NAME, clip};
use crate::people::same_person;

const MAX_POINT: usize = 600;
const MAX_SUMMARY: usize = 4000;
const MAX_POINTS: usize = 60;
const MAX_ANSWER: usize = 20_000;

/// Something said, and the moment in the call it's from (ms since 1970; 0 when it isn't known).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Point {
    pub text: String,
    pub at_ms: u64,
}

/// Something someone is to do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub what: String,
    /// Who's to do it; empty when it wasn't said.
    pub who: String,
    /// When by, as it was said ("Friday"); empty when it wasn't.
    pub due: String,
    /// It's the owner's.
    pub mine: bool,
    /// The owner ticked it off.
    pub done: bool,
    pub at_ms: u64,
}

/// A subject talked about, from when.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Topic {
    pub title: String,
    pub about: String,
    pub at_ms: u64,
}

/// A call in short (`digest.json` in its folder).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Digest {
    pub summary: String,
    pub decisions: Vec<Point>,
    pub tasks: Vec<Task>,
    pub topics: Vec<Topic>,
    /// Questions raised and not answered on the call.
    pub open: Vec<Point>,
    /// The language model that wrote it.
    pub model: String,
    pub made_ms: u64,
    /// The transcript's lines it was written from: more now, and it's out of date.
    pub lines: usize,
}

/// A question about a call (or about all of them), and its answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub question: String,
    /// The time it was about ("Yesterday"); empty for a call's, and for one about all of them.
    pub about: String,
    pub answer: String,
    pub model: String,
    pub asked_ms: u64,
}

/// A moment of a call, as an answer has it: `[@<call>/<ms since 1970>]`.
pub fn moment(call_id: &str, at_ms: u64) -> String {
    format!("[@{call_id}/{at_ms}]")
}

/// Part of an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    /// The moment of a call something is from.
    Moment {
        call: &'a str,
        at_ms: u64,
    },
}

/// An answer's text and the moments in it, in order.
pub fn pieces(answer: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(open) = answer.get(at..).and_then(|r| r.find("[@")).map(|i| at + i) {
        let read = answer.get(open + 2..).and_then(|r| {
            let inside = r.get(..r.find(']')?)?;
            let (call, ms) = inside.split_once('/')?;
            let ok = !call.is_empty() && call.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            Some((call, ms.parse::<u64>().ok().filter(|_| ok)?, open + 2 + inside.len() + 1))
        });
        let Some((call, at_ms, end)) = read else {
            at = open + 2;
            continue;
        };
        out.extend(answer.get(from..open).filter(|t| !t.is_empty()).map(Piece::Text));
        out.push(Piece::Moment { call, at_ms });
        (from, at) = (end, end);
    }
    out.extend(answer.get(from..).filter(|t| !t.is_empty()).map(Piece::Text));
    out
}

/// An answer as plain text, its moments written as `say` has them.
pub fn plain(answer: &str, say: impl Fn(&str, u64) -> String) -> String {
    pieces(answer)
        .into_iter()
        .map(|p| match p {
            Piece::Text(t) => t.to_string(),
            Piece::Moment { call, at_ms } => say(call, at_ms),
        })
        .collect()
}

/// `text` with one name made another, where it stands on its own ("Speaker 1", not the start of
/// "Speaker 12").
fn renamed(text: &str, from: &str, to: &str) -> String {
    if from.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(from) {
        let (before, after) = (rest.get(..i).unwrap_or_default(), rest.get(i + from.len()..).unwrap_or_default());
        let alone = !before.chars().next_back().is_some_and(char::is_alphanumeric) && !after.chars().next().is_some_and(char::is_alphanumeric);
        out.push_str(before);
        out.push_str(if alone { to } else { from });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn text(s: &str, max: usize) -> String {
    clip(s.trim(), max)
}

impl Digest {
    /// Made safe to keep and show, for a call that went from `from_ms` to `to_ms`.
    pub fn checked(mut self, from_ms: u64, to_ms: u64) -> Digest {
        let at = |ms: u64| if (from_ms..=to_ms).contains(&ms) { ms } else { 0 };
        self.summary = text(&self.summary, MAX_SUMMARY);
        self.model = text(&self.model, MAX_NAME);
        for list in [&mut self.decisions, &mut self.open] {
            for p in list.iter_mut() {
                p.text = text(&p.text, MAX_POINT);
                p.at_ms = at(p.at_ms);
            }
            list.retain(|p| !p.text.is_empty());
            list.truncate(MAX_POINTS);
        }
        for t in &mut self.tasks {
            t.what = text(&t.what, MAX_POINT);
            t.who = text(&t.who, MAX_NAME);
            t.due = text(&t.due, MAX_NAME);
            t.at_ms = at(t.at_ms);
        }
        self.tasks.retain(|t| !t.what.is_empty());
        self.tasks.truncate(MAX_POINTS);
        for t in &mut self.topics {
            t.title = text(&t.title, MAX_NAME);
            t.about = text(&t.about, MAX_POINT);
            t.at_ms = at(t.at_ms);
        }
        self.topics.retain(|t| !t.title.is_empty());
        self.topics.truncate(MAX_POINTS);
        self
    }

    /// Whether there's anything in it.
    pub fn is_empty(&self) -> bool {
        self.summary.is_empty() && self.decisions.is_empty() && self.tasks.is_empty() && self.topics.is_empty() && self.open.is_empty()
    }

    /// The owner said who someone is: they're named so in what was written, too.
    pub fn rename(&mut self, from: &str, to: &str) {
        self.summary = renamed(&self.summary, from, to);
        for p in self.decisions.iter_mut().chain(&mut self.open) {
            p.text = renamed(&p.text, from, to);
        }
        for t in &mut self.tasks {
            t.what = renamed(&t.what, from, to);
            t.who = renamed(&t.who, from, to);
        }
        for t in &mut self.topics {
            t.title = renamed(&t.title, from, to);
            t.about = renamed(&t.about, from, to);
        }
    }

    /// Written again: what the owner ticked off stays ticked, where the task is still there.
    pub fn keep_done(&mut self, before: &Digest) {
        for t in &mut self.tasks {
            t.done |= before.tasks.iter().any(|b| b.done && b.what.eq_ignore_ascii_case(&t.what) && same_person(&b.who, &t.who));
        }
    }

    /// As Markdown, for copying. `clock` says a moment's time in the call.
    pub fn markdown(&self, title: &str, clock: impl Fn(u64) -> String) -> String {
        let mut s = format!("# {title}\n\n");
        let when = |ms: u64| if ms == 0 { String::new() } else { format!(" ({})", clock(ms)) };
        if !self.summary.is_empty() {
            s.push_str(&format!("{}\n\n", self.summary));
        }
        let task = |t: &Task| {
            let who = if t.who.is_empty() || t.mine { String::new() } else { format!("**{}**: ", t.who) };
            let due = if t.due.is_empty() { String::new() } else { format!(", due {}", t.due) };
            format!("- [{}] {who}{}{due}{}\n", if t.done { "x" } else { " " }, t.what, when(t.at_ms))
        };
        for (heading, mine) in [("My tasks", true), ("Others' tasks", false)] {
            let list: String = self.tasks.iter().filter(|t| t.mine == mine).map(task).collect();
            if !list.is_empty() {
                s.push_str(&format!("## {heading}\n\n{list}\n"));
            }
        }
        for (heading, list) in [("Decisions", &self.decisions), ("Still open", &self.open)] {
            if !list.is_empty() {
                let list: String = list.iter().map(|p| format!("- {}{}\n", p.text, when(p.at_ms))).collect();
                s.push_str(&format!("## {heading}\n\n{list}\n"));
            }
        }
        if !self.topics.is_empty() {
            let list: String = self.topics.iter().map(|t| format!("- **{}**{}: {}\n", t.title, when(t.at_ms), t.about)).collect();
            s.push_str(&format!("## Topics\n\n{list}\n"));
        }
        s
    }
}

impl Answer {
    pub fn checked(mut self) -> Answer {
        self.question = text(&self.question, MAX_SUMMARY);
        self.about = text(&self.about, MAX_NAME);
        self.answer = text(&self.answer, MAX_ANSWER);
        self.model = text(&self.model, MAX_NAME);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Digest {
        Digest {
            summary: "  We agreed the date. ".into(),
            decisions: vec![Point { text: "Ship on Friday".into(), at_ms: 1500 }, Point { text: "  ".into(), at_ms: 1 }],
            tasks: vec![
                Task { what: "Send the notes".into(), who: "Bill".into(), mine: true, at_ms: 99, ..Task::default() },
                Task { what: "Fix the export".into(), who: "Jane Doe".into(), due: "Thursday".into(), at_ms: 1200, ..Task::default() },
                Task::default(),
            ],
            topics: vec![Topic { title: "The release".into(), about: "What's left".into(), at_ms: 1000 }, Topic::default()],
            open: vec![],
            ..Digest::default()
        }
    }

    #[test]
    fn what_the_model_wrote_is_made_safe() {
        let d = sample().checked(1000, 2000);
        assert_eq!(d.summary, "We agreed the date.");
        assert_eq!((d.decisions.len(), d.tasks.len(), d.topics.len()), (1, 2, 1), "nothing said is left out");
        assert_eq!(d.tasks[0].at_ms, 0, "a moment that isn't in the call");
        assert_eq!(d.tasks[1].at_ms, 1200);
        assert!(!d.is_empty() && Digest::default().is_empty());
        let long =
            Digest { summary: "é".repeat(9000), tasks: vec![Task { what: "x".into(), ..Task::default() }; 500], ..Digest::default() }.checked(0, 1);
        assert_eq!((long.summary.chars().count(), long.tasks.len()), (MAX_SUMMARY, MAX_POINTS));
        // An older or damaged file: what's missing takes its default.
        let odd: Digest = serde_json::from_str(r#"{"summary":"x","tasks":[{"what":"y"}],"new":1}"#).unwrap();
        assert_eq!(odd.tasks[0].what, "y");
        assert_eq!(Answer { question: " a ".into(), ..Answer::default() }.checked().question, "a");
    }

    #[test]
    fn what_was_ticked_off_stays_so() {
        let mut before = sample().checked(1000, 2000);
        before.tasks[1].done = true;
        let mut again = sample().checked(1000, 2000);
        again.tasks[1].what = "fix the EXPORT".into();
        again.tasks[1].who = "Doe, Jane".into();
        again.keep_done(&before);
        assert_eq!(again.tasks.iter().map(|t| t.done).collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    fn an_answer_s_moments_are_read_back() {
        let a = format!(
            "It broke{}, é then{}{} fixed [note] [@bad] [@/5] [@x/y]",
            moment("c1", 1500),
            moment("2026-11-24_14-30-05_teams", 2),
            moment("c1", 3)
        );
        let p = pieces(&a);
        assert_eq!(p[0], Piece::Text("It broke"));
        assert_eq!(p[1], Piece::Moment { call: "c1", at_ms: 1500 });
        assert_eq!(p[3], Piece::Moment { call: "2026-11-24_14-30-05_teams", at_ms: 2 });
        assert_eq!(p[4], Piece::Moment { call: "c1", at_ms: 3 });
        assert_eq!(p[5], Piece::Text(" fixed [note] [@bad] [@/5] [@x/y]"));
        assert_eq!(plain("a[@c/1000] b", |c, ms| format!(" ({c} {ms})")), "a (c 1000) b");
        assert!(pieces("").is_empty());
        assert_eq!(pieces("[@é"), [Piece::Text("[@é")]);
    }

    #[test]
    fn a_new_name_goes_into_what_was_written() {
        let mut d = Digest {
            summary: "Speaker 1 asked Speaker 12.".into(),
            tasks: vec![Task { what: "Call Speaker 1".into(), who: "Speaker 1".into(), ..Task::default() }],
            ..Digest::default()
        };
        d.rename("Speaker 1", "Jane Doe");
        assert_eq!(d.summary, "Jane Doe asked Speaker 12.");
        assert_eq!((d.tasks[0].what.as_str(), d.tasks[0].who.as_str()), ("Call Jane Doe", "Jane Doe"));
        d.rename("", "x");
        assert_eq!(d.summary, "Jane Doe asked Speaker 12.");
    }

    #[test]
    fn it_copies_as_markdown() {
        let md = sample().checked(1000, 2000).markdown("Weekly", |ms| format!("{}s", ms / 1000));
        assert!(md.starts_with("# Weekly\n\nWe agreed the date.\n\n## My tasks\n\n- [ ] Send the notes\n"), "{md}");
        assert!(md.contains("## Others' tasks\n\n- [ ] **Jane Doe**: Fix the export, due Thursday (1s)\n"), "{md}");
        assert!(md.contains("## Decisions\n\n- Ship on Friday (1s)\n") && md.contains("- **The release** (1s): What's left\n"), "{md}");
        assert!(!md.contains("Still open"));
    }
}
