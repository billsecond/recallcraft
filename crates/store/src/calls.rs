//! The calls: a folder each (`calls/<id>/`), with `call.json` (when, which app, the title, the
//! names) and `transcript.jsonl` (a line of JSON for each line said, appended as it's heard).

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use recallcraft_model::call::slug;
use recallcraft_model::{Answer, Call, Digest, Line, Spoken, time};

const CALL: &str = "call.json";
const TRANSCRIPT: &str = "transcript.jsonl";
/// Who the meeting app showed speaking, and when.
const SPEAKING: &str = "speaking.jsonl";
const MAX_SPEAKING: u64 = 8 * 1024 * 1024;
/// How each line sounds (written by the engine's `who`).
pub const PRINTS: &str = "prints.jsonl";
/// The call in short, and the questions asked about it.
const DIGEST: &str = "digest.json";
const ANSWERS: &str = "answers.jsonl";
const MAX_DIGEST: u64 = 4 * 1024 * 1024;
/// The most questions and answers read, the latest.
const MAX_ANSWERS: usize = 500;
/// The largest call file or transcript read.
const MAX_CALL: u64 = 1024 * 1024;
const MAX_TRANSCRIPT: u64 = 64 * 1024 * 1024;
/// The most calls listed.
const MAX_CALLS: usize = 20_000;

/// A new call's id: when it started, locally, and the app.
pub fn new_id(started_ms: u64, app: &str) -> String {
    let s = slug(app, 24);
    if s.is_empty() { time::local_stamp(started_ms) } else { format!("{}_{s}", time::local_stamp(started_ms)) }
}

/// Whether an id is one of ours (letters, digits, `-` and `_`): nothing else is ever a path.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// One change to a call's file at a time: several of the service's threads change it.
static CHANGING: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug)]
pub struct CallStore {
    root: PathBuf,
}

impl CallStore {
    pub fn new(root: &Path) -> CallStore {
        CallStore { root: root.to_path_buf() }
    }

    pub fn dir(&self, id: &str) -> Option<PathBuf> {
        valid_id(id).then(|| self.root.join(id))
    }

    /// Every call, the latest first.
    pub fn list(&self) -> Vec<Call> {
        let Ok(entries) = std::fs::read_dir(&self.root) else { return Vec::new() };
        let mut calls: Vec<Call> = entries
            .flatten()
            .take(MAX_CALLS)
            .filter_map(|e| {
                let id = e.file_name().to_str()?.to_string();
                self.load(&id)
            })
            .collect();
        calls.sort_by(|a, b| b.started_ms.cmp(&a.started_ms).then_with(|| b.id.cmp(&a.id)));
        calls
    }

    pub fn load(&self, id: &str) -> Option<Call> {
        let path = self.dir(id)?.join(CALL);
        let meta = std::fs::metadata(&path).ok()?;
        if meta.len() > MAX_CALL {
            log::warn!("{} is too large to be a call; left out", path.display());
            return None;
        }
        let text = std::fs::read_to_string(&path).ok()?;
        match serde_json::from_str::<Call>(&text) {
            Ok(mut c) => {
                c.id = id.to_string();
                Some(c.checked())
            }
            Err(e) => {
                log::warn!("{}: {e}; left out", path.display());
                None
            }
        }
    }

    pub fn save(&self, call: &Call) -> std::io::Result<()> {
        let dir = self.dir(&call.id).ok_or_else(|| std::io::Error::other("not a call id"))?;
        std::fs::create_dir_all(&dir)?;
        let json = serde_json::to_string_pretty(call).map_err(std::io::Error::other)?;
        crate::write_atomic(&dir.join(CALL), json.as_bytes())
    }

    /// Changes a call as it is on disk now, one change at a time, and writes it if that changed
    /// anything. Returns it as it is then.
    pub fn update(&self, id: &str, f: impl FnOnce(&mut Call)) -> std::io::Result<Option<Call>> {
        let _one = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(mut c) = self.load(id) else { return Ok(None) };
        let before = c.clone();
        f(&mut c);
        c.said_by.clear();
        if c != before {
            self.save(&c)?;
        }
        Ok(Some(c))
    }

    /// Says when anything of a call changes: its files' sizes and times.
    pub fn stamp(&self, id: &str) -> Vec<(u64, u128)> {
        let Some(dir) = self.dir(id) else { return Vec::new() };
        [CALL, TRANSCRIPT, SPEAKING, DIGEST, ANSWERS, PRINTS]
            .iter()
            .map(|f| {
                let Ok(m) = std::fs::metadata(dir.join(f)) else { return (0, 0) };
                let at = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
                (m.len(), at)
            })
            .collect()
    }

    /// A call in short, if it's been written.
    pub fn digest(&self, call: &Call) -> Option<Digest> {
        let path = self.dir(&call.id)?.join(DIGEST);
        if std::fs::metadata(&path).ok()?.len() > MAX_DIGEST {
            return None;
        }
        let d: Digest = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).inspect_err(|e| log::warn!("{}: {e}", path.display())).ok()?;
        Some(d.checked(call.started_ms, call.end_or(time::now_ms())))
    }

    /// Writes a call in short (a call deleted meanwhile isn't brought back).
    pub fn save_digest(&self, id: &str, d: &Digest) -> std::io::Result<()> {
        let dir = self.dir(id).filter(|d| d.join(CALL).exists()).ok_or_else(|| std::io::Error::other("the call is gone"))?;
        let json = serde_json::to_string_pretty(d).map_err(std::io::Error::other)?;
        crate::write_atomic(&dir.join(DIGEST), json.as_bytes())
    }

    /// The questions asked, and their answers, in order: about a call, or (`None`) about them all.
    pub fn answers(&self, id: Option<&str>) -> Vec<Answer> {
        let Some(path) = self.answers_file(id) else { return Vec::new() };
        if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_TRANSCRIPT) {
            return Vec::new();
        }
        let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
        let mut out: Vec<Answer> = text.lines().filter_map(|l| serde_json::from_str::<Answer>(l).ok()).map(Answer::checked).collect();
        out.drain(..out.len().saturating_sub(MAX_ANSWERS));
        out
    }

    fn answers_file(&self, id: Option<&str>) -> Option<PathBuf> {
        match id {
            Some(id) => Some(self.dir(id)?.join(ANSWERS)),
            None => Some(self.root.join(ANSWERS)),
        }
    }

    pub fn add_answer(&self, id: Option<&str>, a: &Answer) -> std::io::Result<()> {
        let path = self.answers_file(id).filter(|p| p.parent().is_some_and(Path::exists)).ok_or_else(|| std::io::Error::other("the call is gone"))?;
        let mut text = serde_json::to_string(a).map_err(std::io::Error::other)?;
        text.push('\n');
        OpenOptions::new().create(true).append(true).open(path)?.write_all(text.as_bytes())
    }

    /// Forgets the questions asked, and their answers.
    pub fn clear_answers(&self, id: Option<&str>) -> std::io::Result<()> {
        match self.answers_file(id) {
            Some(p) if p.exists() => std::fs::remove_file(p),
            _ => Ok(()),
        }
    }

    /// Adds lines to a call's transcript.
    pub fn append(&self, id: &str, lines: &[Line]) -> std::io::Result<()> {
        let dir = self.dir(id).ok_or_else(|| std::io::Error::other("not a call id"))?;
        std::fs::create_dir_all(&dir)?;
        let mut text = String::new();
        for l in lines {
            if let Ok(j) = serde_json::to_string(l) {
                text.push_str(&j);
                text.push('\n');
            }
        }
        let mut f = OpenOptions::new().create(true).append(true).open(dir.join(TRANSCRIPT))?;
        f.write_all(text.as_bytes())
    }

    /// A call's transcript, in the order it was said.
    pub fn lines(&self, id: &str) -> Vec<Line> {
        let Some(dir) = self.dir(id) else { return Vec::new() };
        let path = dir.join(TRANSCRIPT);
        let Ok(meta) = std::fs::metadata(&path) else { return Vec::new() };
        if meta.len() > MAX_TRANSCRIPT {
            log::warn!("{} is too large; left out", path.display());
            return Vec::new();
        }
        let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
        let mut lines: Vec<Line> = text.lines().filter_map(|l| serde_json::from_str::<Line>(l).ok()).filter_map(Line::checked).collect();
        lines.sort_by_key(|l| (l.start_ms, l.end_ms));
        lines
    }

    /// Adds stretches the meeting app showed someone speaking.
    pub fn append_speaking(&self, id: &str, spoken: &[Spoken]) -> std::io::Result<()> {
        let dir = self.dir(id).ok_or_else(|| std::io::Error::other("not a call id"))?;
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(SPEAKING);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_SPEAKING) {
            return Ok(());
        }
        let mut text = String::new();
        for s in spoken {
            if let Ok(j) = serde_json::to_string(s) {
                text.push_str(&j);
                text.push('\n');
            }
        }
        let mut f = OpenOptions::new().create(true).append(true).open(path)?;
        f.write_all(text.as_bytes())
    }

    /// The stretches the meeting app showed someone speaking, in order.
    pub fn speaking(&self, id: &str) -> Vec<Spoken> {
        let Some(dir) = self.dir(id) else { return Vec::new() };
        let path = dir.join(SPEAKING);
        if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_SPEAKING) {
            return Vec::new();
        }
        let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
        let mut out: Vec<Spoken> = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Spoken>(l).ok())
            .filter(|s| !s.name.trim().is_empty() && s.to_ms >= s.from_ms)
            .collect();
        out.sort_by_key(|s| (s.from_ms, s.to_ms));
        out
    }

    /// The transcript's size: it changes when lines are added.
    pub fn transcript_len(&self, id: &str) -> u64 {
        self.dir(id).and_then(|d| std::fs::metadata(d.join(TRANSCRIPT)).ok()).map_or(0, |m| m.len())
    }

    /// Writes the whole transcript again (the owner edited it).
    pub fn replace_lines(&self, id: &str, lines: &[Line]) -> std::io::Result<()> {
        let dir = self.dir(id).ok_or_else(|| std::io::Error::other("not a call id"))?;
        std::fs::create_dir_all(&dir)?;
        let mut text = String::new();
        for l in lines {
            if let Ok(j) = serde_json::to_string(l) {
                text.push_str(&j);
                text.push('\n');
            }
        }
        crate::write_atomic(&dir.join(TRANSCRIPT), text.as_bytes())
    }

    pub fn delete(&self, id: &str) -> std::io::Result<()> {
        let dir = self.dir(id).ok_or_else(|| std::io::Error::other("not a call id"))?;
        if dir.exists() { std::fs::remove_dir_all(dir) } else { Ok(()) }
    }

    /// Calls whose transcript has all of `words` (any case), the latest first, with the lines
    /// that matched.
    pub fn search(&self, words: &str) -> Vec<(Call, Vec<Line>)> {
        let needles: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        if needles.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for call in self.list() {
            let title = call.display_title().to_lowercase();
            let lines = self.lines(&call.id);
            let all: String = lines.iter().map(|l| l.text.to_lowercase()).collect::<Vec<_>>().join(" ");
            let names: String = call.names.values().chain(&call.people).map(|n| n.to_lowercase()).collect::<Vec<_>>().join(" ");
            if !needles.iter().all(|n| all.contains(n) || title.contains(n) || names.contains(n)) {
                continue;
            }
            let hits: Vec<Line> = lines.into_iter().filter(|l| needles.iter().any(|n| l.text.to_lowercase().contains(n))).collect();
            out.push((call, hits));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use recallcraft_model::{Speaker, Task};

    use super::*;

    #[test]
    fn a_call_in_short_and_its_questions_are_kept_with_it() {
        let root = crate::temp_dir("digest");
        let store = CallStore::new(&root);
        let call = Call { id: "c1".into(), started_ms: 1000, ended_ms: Some(9000), ..Call::default() };
        let d =
            Digest { summary: "We talked.".into(), tasks: vec![Task { what: "Write".into(), at_ms: 2000, ..Task::default() }], ..Digest::default() };
        assert!(store.save_digest("c1", &d).is_err(), "no call to keep it with");
        store.save(&call).unwrap();
        assert_eq!(store.digest(&call), None);
        let before = store.stamp("c1");
        store.save_digest("c1", &d).unwrap();
        assert_eq!(store.digest(&call), Some(d));
        assert_ne!(store.stamp("c1"), before);
        std::fs::write(root.join("c1").join(DIGEST), "{nope").unwrap();
        assert_eq!(store.digest(&call), None, "a damaged one is none");
        // Questions: about the call, and about them all.
        let a = |q: &str| Answer { question: q.into(), answer: "Yes.".into(), ..Answer::default() };
        store.add_answer(Some("c1"), &a("One?")).unwrap();
        store.add_answer(Some("c1"), &a("Two?")).unwrap();
        store.add_answer(None, &a("All?")).unwrap();
        assert!(store.add_answer(Some("gone"), &a("?")).is_err() && store.add_answer(Some("not an id"), &a("?")).is_err());
        assert_eq!(store.answers(Some("c1")).iter().map(|a| a.question.as_str()).collect::<Vec<_>>(), ["One?", "Two?"]);
        assert_eq!(store.answers(None).len(), 1);
        assert_eq!(store.list().len(), 1, "the file of questions isn't a call");
        store.clear_answers(Some("c1")).unwrap();
        store.clear_answers(Some("c1")).unwrap();
        assert!(store.answers(Some("c1")).is_empty() && !store.answers(None).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn changes_made_at_once_are_all_kept() {
        // The service's threads each add their own to a call; none is written over.
        let root = crate::temp_dir("update");
        let store = CallStore::new(&root);
        store.save(&Call { id: "c1".into(), ..Call::default() }).unwrap();
        std::thread::scope(|s| {
            for t in 0..4u32 {
                let store = &store;
                s.spawn(move || {
                    for k in 0..10u32 {
                        store.update("c1", |c| c.people.push(format!("Person {}", t * 10 + k))).unwrap();
                    }
                });
            }
        });
        assert_eq!(store.load("c1").unwrap().people.len(), 40);
        assert!(store.update("none", |c| c.keep = true).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn calls_are_kept_listed_searched_and_deleted() {
        let root = crate::temp_dir("calls");
        let store = CallStore::new(&root);
        let a = Call {
            id: new_id(1_764_000_000_000, "Microsoft Teams"),
            app: "Microsoft Teams".into(),
            started_ms: 1_764_000_000_000,
            ..Call::default()
        };
        let b = Call {
            id: new_id(1_764_000_900_000, "Zoom"),
            app: "Zoom".into(),
            title: "Budget".into(),
            started_ms: 1_764_000_900_000,
            ..Call::default()
        };
        assert!(a.id.ends_with("_microsoft-teams") && valid_id(&a.id), "{}", a.id);
        store.save(&a).unwrap();
        store.save(&b).unwrap();
        let line = |s: u64, sp: Speaker, t: &str| Line { start_ms: s, end_ms: s + 1000, speaker: sp, text: t.into() };
        store.append(&a.id, &[line(1_764_000_005_000, Speaker::Others, "Are you the developer on this?")]).unwrap();
        store.append(&a.id, &[line(1_764_000_002_000, Speaker::Me, "Hello everyone")]).unwrap();
        let lines = store.lines(&a.id);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Hello everyone", "in the order said");
        let list = store.list();
        assert_eq!(list.iter().map(|c| c.id.clone()).collect::<Vec<_>>(), vec![b.id.clone(), a.id.clone()]);
        let found = store.search("DEVELOPER");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1.len(), 1);
        assert_eq!(store.search("budget").len(), 1, "the title counts");
        assert!(store.search("  ").is_empty());
        store.replace_lines(&a.id, &lines[..1]).unwrap();
        assert_eq!(store.lines(&a.id).len(), 1);
        store.delete(&a.id).unwrap();
        assert_eq!(store.list().len(), 1);
        // Ids that aren't ours are never paths.
        for bad in ["", "..", "../x", "a/b", "c:\\x", "x y"] {
            assert!(store.dir(bad).is_none(), "{bad}");
            assert!(store.load(bad).is_none());
            assert!(store.delete(bad).is_err());
        }
        // Damaged files are left out.
        let junk = root.join("junk");
        std::fs::create_dir_all(&junk).unwrap();
        std::fs::write(junk.join(CALL), "{nope").unwrap();
        std::fs::write(root.join(&b.id).join(TRANSCRIPT), "{\"bad\"\n\n{\"start_ms\":1,\"end_ms\":2,\"speaker\":\"me\",\"text\":\"ok\"}\n").unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.lines(&b.id).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
