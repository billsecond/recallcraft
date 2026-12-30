//! A call and its transcript.
//!
//! A call is a stretch of the recording when a calling app (a meeting app, a chat app's call, a
//! browser in a meeting) was using the microphone. Its sound stays in the recording itself
//! (kept as long as the call is); the call adds when, which app, a title, and the names given to
//! who spoke. Times are milliseconds since 1970 (UTC).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::people;
use crate::speaker::Speaker;

/// The longest text kept for a line, a title or a name (a damaged file can say anything).
pub const MAX_TEXT: usize = 4000;
pub const MAX_NAME: usize = 120;

/// One line of a transcript: who said what, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub start_ms: u64,
    pub end_ms: u64,
    pub speaker: Speaker,
    pub text: String,
}

impl Line {
    /// The line made safe to keep and show: its end after its start, its text trimmed and not
    /// too long. None for a line with nothing said.
    pub fn checked(mut self) -> Option<Line> {
        self.text = clip(self.text.trim(), MAX_TEXT);
        if self.text.is_empty() {
            return None;
        }
        self.end_ms = self.end_ms.max(self.start_ms.saturating_add(1));
        Some(self)
    }

    pub fn contains(&self, at_ms: u64) -> bool {
        self.start_ms <= at_ms && at_ms < self.end_ms
    }

    /// What a line is known by when the owner says who said it: its moment and its side. (Not its
    /// voice: voices found to be one person's are made one during a call.)
    pub fn key(&self) -> String {
        format!("{}{}", self.start_ms, if self.speaker.is_me() { "m" } else { "o" })
    }
}

/// `text` cut to at most `max` characters, at a character boundary.
pub fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// A call.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Call {
    /// Its folder's name: when it started, locally, and the app (`2026-11-24_14-30-05_teams`).
    pub id: String,
    /// The app, as people call it ("Microsoft Teams").
    pub app: String,
    /// The app's program file ("ms-teams.exe").
    pub app_exe: String,
    /// The meeting's title, from the app's window, or one the owner gave it.
    pub title: String,
    pub started_ms: u64,
    /// None while it goes on.
    pub ended_ms: Option<u64>,
    /// The names given to who spoke, by [`Speaker::key`].
    pub names: BTreeMap<String, String>,
    /// Kept until the owner deletes it, whatever the settings say.
    pub keep: bool,
    /// The titles of the app's windows seen during the call (where the title came from).
    pub windows: Vec<String>,
    /// Whether the title was given by the owner (it is then never replaced by a window's).
    pub titled_by_owner: bool,
    /// Who the meeting app's window showed on the call (the owner left out).
    pub people: Vec<String>,
    /// The names in `names` (by [`Speaker::key`]) that came from the meeting app rather than the
    /// owner: they're put right as more of the call is seen; the owner's never are.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub named_by_app: BTreeSet<String>,
    /// The speakers (by [`Speaker::key`]) whose name is the owner's word: nothing replaces it.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub named_by_owner: BTreeSet<String>,
    /// Who the owner said said a line, by [`Line::key`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub line_names: BTreeMap<String, String>,
    /// Voices like one the owner named on an earlier call (by [`Speaker::key`]): a guess, less
    /// than what the meeting app shows.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub recognised: BTreeMap<String, String>,
    /// The owner's own name, as the meeting app shows it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<String>,
    /// Who the meeting app showed speaking as a line was said, by [`Line::key`]: found again each
    /// time the call is opened (the engine's `who`), never kept.
    #[serde(skip)]
    pub said_by: BTreeMap<String, String>,
}

/// The most window titles remembered for a call.
pub const MAX_WINDOWS: usize = 24;
/// The most people remembered for a call.
pub const MAX_PEOPLE: usize = 100;
/// The most lines the owner said who said.
const MAX_LINE_NAMES: usize = 20_000;

/// How the meeting app showed someone speaking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// Theirs was the only microphone on: whatever was heard was theirs, if the app showed
    /// everyone. (What a call kept before this was noted is taken for.)
    #[default]
    OnlyMic,
    /// It marked them as speaking.
    Marked,
    /// Its live captions had their name on what was said.
    Caption,
}

/// A stretch of a call the meeting app showed someone speaking (`speaking.jsonl` in its folder).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spoken {
    pub name: String,
    pub from_ms: u64,
    pub to_ms: u64,
    pub how: How,
}

impl Call {
    pub fn is_live(&self) -> bool {
        self.ended_ms.is_none()
    }

    /// How long it was, or has been so far at `now_ms`.
    pub fn duration_ms(&self, now_ms: u64) -> u64 {
        self.ended_ms.unwrap_or(now_ms).saturating_sub(self.started_ms)
    }

    /// Its end, or `now_ms` while it goes on.
    pub fn end_or(&self, now_ms: u64) -> u64 {
        self.ended_ms.unwrap_or(now_ms).max(self.started_ms)
    }

    /// What the list shows: the title, else the app's call.
    pub fn display_title(&self) -> String {
        let t = self.title.trim();
        if !t.is_empty() {
            return t.to_string();
        }
        if self.app.trim().is_empty() { "Call".to_string() } else { format!("{} call", self.app.trim()) }
    }

    /// The name shown for a speaker.
    pub fn speaker_name(&self, s: Speaker, your_name: &str) -> String {
        match self.names.get(&s.key()).map(|n| n.trim()).filter(|n| !n.is_empty()) {
            Some(n) => n.to_string(),
            None => s.default_name(your_name),
        }
    }

    /// The name shown for who said a line: who the owner said, else the name the owner gave the
    /// voice, else who the meeting app showed speaking just then, else the voice's name.
    pub fn line_name(&self, l: &Line, your_name: &str) -> String {
        let key = l.key();
        if let Some(n) = self.line_names.get(&key).filter(|n| !n.trim().is_empty()) {
            return n.clone();
        }
        if !l.speaker.is_me()
            && !self.given_by_owner(&l.speaker.key())
            && let Some(n) = self.said_by.get(&key)
        {
            return n.clone();
        }
        self.speaker_name(l.speaker, your_name)
    }

    /// Whether the owner gave this speaker (by [`Speaker::key`]) their name, rather than the
    /// meeting app or the call's title. (A call kept before the owner's names were marked as such
    /// has them unmarked, as it has those from its title: one that's in the title is taken to be
    /// from it.)
    pub fn given_by_owner(&self, key: &str) -> bool {
        self.names.get(key).is_some_and(|n| {
            let n = n.trim().to_lowercase();
            !n.is_empty()
                && (self.named_by_owner.contains(key)
                    || (!self.named_by_app.contains(key)
                        && !std::iter::once(&self.title).chain(&self.windows).any(|t| t.to_lowercase().contains(&n))))
        })
    }

    /// The owner says who someone is: everything shown as `from` is shown as `to` from now on,
    /// and nothing else changes. Returns the voices now named so (to be known again on later
    /// calls).
    pub fn rename_person(&mut self, lines: &[Line], from: &str, to: &str, your_name: &str) -> Vec<Speaker> {
        let to = clip(to.trim(), MAX_NAME);
        if to.is_empty() || from == to {
            return Vec::new();
        }
        let shown: Vec<(&Line, String)> = lines.iter().filter(|l| !l.speaker.is_me()).map(|l| (l, self.line_name(l, your_name))).collect();
        // The voices named so, or whose every line is shown so.
        let mut voices: Vec<Speaker> = Vec::new();
        for (l, _) in &shown {
            let all = || shown.iter().filter(|(x, _)| x.speaker == l.speaker).all(|(_, n)| n == from);
            if !voices.contains(&l.speaker) && (self.speaker_name(l.speaker, your_name) == from || all()) {
                voices.push(l.speaker);
            }
        }
        for v in &voices {
            self.names.insert(v.key(), to.clone());
            self.named_by_app.remove(&v.key());
            self.named_by_owner.insert(v.key());
        }
        // Lines the voices' names don't say right are said one by one.
        for (l, was) in &shown {
            let want = if was == from { &to } else { was };
            if self.line_name(l, your_name) != *want && self.line_names.len() < MAX_LINE_NAMES {
                self.line_names.insert(l.key(), want.clone());
            }
        }
        voices.retain(|v| matches!(v, Speaker::Voice(_)));
        voices
    }

    /// The owner says who said one line (an empty name takes it back).
    pub fn name_line(&mut self, l: &Line, name: &str) {
        let name = clip(name.trim(), MAX_NAME);
        if name.is_empty() {
            self.line_names.remove(&l.key());
        } else if self.line_names.len() < MAX_LINE_NAMES {
            self.line_names.insert(l.key(), name);
        }
    }

    /// Names a speaker (an empty name takes it back).
    pub fn set_name(&mut self, s: Speaker, name: &str) {
        let name = clip(name.trim(), MAX_NAME);
        if name.is_empty() {
            self.names.remove(&s.key());
        } else {
            self.names.insert(s.key(), name);
        }
    }

    /// Remembers a window title seen during the call.
    pub fn saw_window(&mut self, title: &str) {
        let t = clip(title.trim(), MAX_NAME * 2);
        if t.is_empty() || self.windows.contains(&t) || self.windows.len() >= MAX_WINDOWS {
            return;
        }
        self.windows.push(t);
    }

    /// Remembers someone the meeting app showed on the call.
    pub fn saw_person(&mut self, name: &str) {
        people::add_person(&mut self.people, &clip(name.trim(), MAX_NAME), MAX_PEOPLE);
    }

    /// The call made safe after reading it from a file.
    pub fn checked(mut self) -> Call {
        self.app = clip(&self.app, MAX_NAME);
        self.app_exe = clip(&self.app_exe, MAX_NAME);
        self.title = clip(&self.title, MAX_NAME * 2);
        self.names = self.names.into_iter().filter(|(k, _)| Speaker::from_key(k).is_some()).map(|(k, v)| (k, clip(&v, MAX_NAME))).collect();
        let names = &self.names;
        self.named_by_app.retain(|k| names.contains_key(k));
        self.named_by_owner.retain(|k| names.contains_key(k));
        self.windows.truncate(MAX_WINDOWS);
        // Without what the app says after a name, as calls kept earlier have them.
        let mut on_it = Vec::new();
        for p in &self.people {
            people::add_person(&mut on_it, &clip(p, MAX_NAME), MAX_PEOPLE);
        }
        self.people = on_it;
        for (k, n) in &mut self.names {
            if self.named_by_app.contains(k) {
                *n = people::clean_person(n);
            }
        }
        self.recognised = self.recognised.into_iter().filter(|(k, _)| Speaker::from_key(k).is_some()).map(|(k, v)| (k, clip(&v, MAX_NAME))).collect();
        self.line_names = self.line_names.into_iter().take(MAX_LINE_NAMES).map(|(k, v)| (k, clip(&v, MAX_NAME))).collect();
        self.own.truncate(8);
        for o in &mut self.own {
            *o = clip(o, MAX_NAME);
        }
        if let Some(e) = self.ended_ms {
            self.ended_ms = Some(e.max(self.started_ms));
        }
        self
    }

    /// Whether `[from, to)` (ms) overlaps the call, with `margin` either side.
    pub fn overlaps(&self, from_ms: u64, to_ms: u64, margin_ms: u64, now_ms: u64) -> bool {
        let start = self.started_ms.saturating_sub(margin_ms);
        let end = self.end_or(now_ms).saturating_add(margin_ms);
        from_ms < end && start < to_ms
    }
}

/// A folder name made safe from any text: letters, digits and `-`, lower case, at most `max`.
pub fn slug(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= max {
            break;
        }
    }
    out.trim_end_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_made_safe() {
        let l = Line { start_ms: 10, end_ms: 5, speaker: Speaker::Me, text: "  hi  ".into() }.checked().unwrap();
        assert_eq!((l.start_ms, l.end_ms, l.text.as_str()), (10, 11, "hi"));
        assert!(Line { start_ms: 0, end_ms: 1, speaker: Speaker::Me, text: "   ".into() }.checked().is_none());
        let long = Line { start_ms: 0, end_ms: 1, speaker: Speaker::Others, text: "é".repeat(MAX_TEXT + 50) }.checked().unwrap();
        assert_eq!(long.text.chars().count(), MAX_TEXT);
        assert!(l.contains(10) && !l.contains(11));
    }

    #[test]
    fn a_call_names_its_speakers_and_reads_back() {
        let mut c = Call { id: "x".into(), app: "Zoom".into(), started_ms: 1000, ..Call::default() };
        assert_eq!(c.display_title(), "Zoom call");
        assert!(c.is_live());
        assert_eq!(c.duration_ms(4000), 3000);
        c.set_name(Speaker::Voice(2), "  John Smith ");
        assert_eq!(c.speaker_name(Speaker::Voice(2), ""), "John Smith");
        assert_eq!(c.speaker_name(Speaker::Voice(1), ""), "Speaker 1");
        assert_eq!(c.speaker_name(Speaker::Me, "Bill"), "Bill");
        c.set_name(Speaker::Voice(2), "");
        assert_eq!(c.speaker_name(Speaker::Voice(2), ""), "Speaker 2");
        c.saw_window("Weekly sync | Microsoft Teams");
        c.saw_window("Weekly sync | Microsoft Teams");
        assert_eq!(c.windows.len(), 1);
        let json = serde_json::to_string(&c).unwrap();
        let back: Call = serde_json::from_str::<Call>(&json).unwrap().checked();
        assert_eq!(back, c);
        // Junk names are dropped; a missing field takes its default.
        let odd: Call =
            serde_json::from_str::<Call>(r#"{"id":"y","names":{"nobody":"x","me":"Ann"},"ended_ms":5,"started_ms":9}"#).unwrap().checked();
        assert_eq!(odd.names.len(), 1);
        assert_eq!(odd.ended_ms, Some(9));
        assert!(c.overlaps(0, 1001, 0, 5000));
        assert!(!c.overlaps(0, 999, 0, 5000));
        assert!(c.overlaps(0, 999, 10, 5000));
    }

    #[test]
    fn the_owner_s_word_on_who_said_what_is_last() {
        let line = |at: u64, s: Speaker| Line { start_ms: at, end_ms: at + 1000, speaker: s, text: "hi".into() };
        let (v1, v2) = (Speaker::Voice(1), Speaker::Voice(2));
        let lines = [line(1000, v1), line(2000, v1), line(3000, v2), line(4000, Speaker::Me), line(5000, v2)];
        let mut c = Call { title: "Weekly".into(), ..Call::default() };
        c.set_name(v1, "Jane Doe");
        c.named_by_app.insert(v1.key());
        // The app showed John speaking for one of the lines put down to Jane's voice.
        c.said_by.insert(lines[1].key(), "John Smith".into());
        let shown = |c: &Call| lines.iter().map(|l| c.line_name(l, "Bill")).collect::<Vec<_>>();
        assert_eq!(shown(&c), ["Jane Doe", "John Smith", "Speaker 2", "Bill", "Speaker 2"]);
        // Jane is really Janet: John's line stays his.
        assert_eq!(c.rename_person(&lines, "Jane Doe", " Janet Doe ", "Bill"), vec![v1]);
        assert_eq!(shown(&c), ["Janet Doe", "John Smith", "Speaker 2", "Bill", "Speaker 2"]);
        assert!(c.given_by_owner(&v1.key()));
        // John is really Ann; no voice is named so.
        assert!(c.rename_person(&lines, "John Smith", "Ann Lee", "Bill").is_empty());
        assert_eq!(shown(&c), ["Janet Doe", "Ann Lee", "Speaker 2", "Bill", "Speaker 2"]);
        assert_eq!(c.rename_person(&lines, "Speaker 2", "Bob Ray", "Bill"), vec![v2]);
        // One line, and taken back.
        c.name_line(&lines[4], "Jane Doe");
        assert_eq!(shown(&c), ["Janet Doe", "Ann Lee", "Bob Ray", "Bill", "Jane Doe"]);
        c.name_line(&lines[4], "  ");
        assert_eq!(shown(&c)[4], "Bob Ray");
        assert!(c.rename_person(&lines, "Bob Ray", "  ", "Bill").is_empty(), "nobody is named nothing");
        // Kept with the call; who the app showed isn't (it's found again).
        let back: Call = serde_json::from_str::<Call>(&serde_json::to_string(&c).unwrap()).unwrap().checked();
        assert_eq!(back.line_names, c.line_names);
        assert!(back.said_by.is_empty());
    }

    #[test]
    fn names_from_an_earlier_version_are_put_right() {
        let c: Call = serde_json::from_str::<Call>(
            r#"{"id":"x","title":"Jane Doe","people":["Jane Doe External unfamiliar","Doe, Jane","Ann Lee"],
                "names":{"voice-1":"Jane Doe","voice-2":"Ann Lee External unfamiliar","voice-3":"My Friend"},"named_by_app":["voice-2"]}"#,
        )
        .unwrap()
        .checked();
        assert_eq!(c.people, vec!["Jane Doe", "Ann Lee"]);
        assert_eq!(c.names["voice-2"], "Ann Lee");
        assert!(!c.given_by_owner("voice-1"), "from the title");
        assert!(!c.given_by_owner("voice-2"), "from the app");
        assert!(c.given_by_owner("voice-3"));
        assert!(!c.given_by_owner("voice-4"), "nobody named it");
        // Named by the owner now, it's their word, whatever the title says.
        let mut c = c;
        let line = Line { start_ms: 1, end_ms: 2, speaker: Speaker::Voice(3), text: "hi".into() };
        c.rename_person(&[line], "My Friend", "Jane Doe", "");
        assert!(c.given_by_owner("voice-3"));
        let s: Spoken = serde_json::from_str(r#"{"name":"Jane Doe","from_ms":1,"to_ms":2}"#).unwrap();
        assert_eq!(s.how, How::OnlyMic);
    }

    #[test]
    fn slugs_are_plain() {
        assert_eq!(slug("Microsoft Teams", 20), "microsoft-teams");
        assert_eq!(slug("  ?? ", 20), "");
        assert_eq!(slug("ms-teams.exe", 4), "ms-t");
    }
}
