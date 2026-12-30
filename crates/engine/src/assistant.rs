//! Summaries of calls, and answers about them, kept with the calls: the language model is
//! [`recallcraft_assist`]'s, on this computer.
//!
//! - [`summarize`], [`ask_call`], [`ask_all`]: asked for in the window or the command line.
//! - [`run`]: the service's thread. Once a call has ended and everything said on it is written
//!   down, it's summarized (if the settings say so), never while another call goes on. When
//!   Ollama isn't there, it's tried again a few times. In between, how the lines of calls kept by
//!   an earlier version sound is noted, one call at a time, so who said them can be told better.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use recallcraft_assist::questions::{self, Source};
use recallcraft_assist::write_up::{self, Step};
use recallcraft_assist::{Assistant, Problem};
use recallcraft_model::{Answer, Call, Digest, Line, Settings, time};
use recallcraft_speech::voices::Analyzer;
use recallcraft_store::Layout;
use recallcraft_store::calls::CallStore;
use recallcraft_store::ring::RingReader;

use crate::{Shared, who};

/// A call with fewer lines than this says enough by itself.
const MIN_LINES: usize = 6;
/// When to try again after it didn't work.
const AGAIN_AFTER: [Duration; 3] = [Duration::from_secs(300), Duration::from_secs(1800), Duration::from_secs(7200)];
/// Calls that ended this long ago or less, and have no summary, are summarized when the service
/// starts (it was stopped before it could).
const MISSED_MS: u64 = 24 * 3_600_000;
/// Left alone after the service starts, while everything else starts too.
const SETTLE: Duration = Duration::from_secs(30);
/// The most calls a question about all of them looks through.
const MOST_SEARCHED: usize = 1000;

fn failed(e: impl std::fmt::Display) -> Problem {
    Problem::Failed(e.to_string())
}

/// Writes a call in short and keeps it with the call. `step` hears how far it has got, and says
/// whether to go on.
pub fn summarize(calls: &CallStore, id: &str, s: &Settings, step: &mut dyn FnMut(Step) -> bool) -> Result<Digest, Problem> {
    let (call, lines) = who::open(calls, id, &s.your_name).ok_or_else(|| failed("the call is gone"))?;
    if lines.is_empty() {
        return Err(failed("nothing was written down for this call, so there's nothing to summarize"));
    }
    let a = Assistant::new(s.assistant_port);
    let model = a.choose(&s.assistant_model)?;
    let started = Instant::now();
    let mut d = write_up::digest(&a, &model, &call, &lines, &s.your_name, step)?;
    if let Some(before) = calls.digest(&call) {
        d.keep_done(&before);
    }
    calls.save_digest(id, &d).map_err(failed)?;
    log::info!("summarized {id} ({} lines) with {} in {} s", lines.len(), model.name, started.elapsed().as_secs());
    Ok(d)
}

/// Answers a question about a call, and keeps both with it. `so_far` gets the answer as it's
/// written, and says whether to go on.
pub fn ask_call(calls: &CallStore, id: &str, s: &Settings, question: &str, so_far: &mut dyn FnMut(&str) -> bool) -> Result<Answer, Problem> {
    let (call, lines) = who::open(calls, id, &s.your_name).ok_or_else(|| failed("the call is gone"))?;
    if lines.is_empty() {
        return Err(failed("nothing was written down for this call"));
    }
    let digest = calls.digest(&call);
    ask(calls, Some(id), s, &[Source { call, lines, digest }], question, so_far)
}

/// Answers a question from every call there is a transcript of, and keeps both.
pub fn ask_all(calls: &CallStore, s: &Settings, question: &str, so_far: &mut dyn FnMut(&str) -> bool) -> Result<Answer, Problem> {
    let all: Vec<(Call, Vec<Line>, Option<Digest>)> = calls
        .list()
        .into_iter()
        .take(MOST_SEARCHED)
        .map(|c| {
            let (lines, digest) = (calls.lines(&c.id), calls.digest(&c));
            (c, lines, digest)
        })
        .collect();
    let sources: Vec<Source> = questions::likely(question, &all, time::now_ms())
        .into_iter()
        .filter_map(|i| all.get(i))
        .filter_map(|(c, _, digest)| {
            let (call, lines) = who::open(calls, &c.id, &s.your_name)?;
            Some(Source { call, lines, digest: digest.clone() })
        })
        .collect();
    ask(calls, None, s, &sources, question, so_far)
}

fn ask(
    calls: &CallStore,
    id: Option<&str>,
    s: &Settings,
    sources: &[Source],
    question: &str,
    so_far: &mut dyn FnMut(&str) -> bool,
) -> Result<Answer, Problem> {
    let a = Assistant::new(s.assistant_port);
    let model = a.choose(&s.assistant_model)?;
    let started = Instant::now();
    let answer = questions::ask(&a, &model, sources, &s.your_name, &calls.answers(id), question, so_far)?;
    calls.add_answer(id, &answer).map_err(failed)?;
    log::info!("answered a question from {} calls with {} in {} s", sources.len(), model.name, started.elapsed().as_secs());
    Ok(answer)
}

/// A call to summarize, and when.
struct Due {
    id: String,
    at: Instant,
    tries: usize,
}

/// Whether a call that ended wants a summary: enough was said, and there's none of all of it.
fn wants_summary(calls: &CallStore, call: &Call) -> bool {
    let lines = calls.lines(&call.id).len();
    !call.is_live() && lines >= MIN_LINES && calls.digest(call).is_none_or(|d| d.lines < lines)
}

/// The service's thread: `heard` says which call has ended, with everything said written down.
pub fn run(shared: &Shared, layout: &Layout, heard: &Receiver<String>) {
    let calls = CallStore::new(&layout.calls());
    let started = Instant::now();
    let mut due: VecDeque<Due> = VecDeque::new();
    // Looked for once, when the service has settled.
    let mut older: Option<Vec<String>> = None;
    let analyzer = Analyzer::new();
    while !shared.stopping() {
        match heard.recv_timeout(Duration::from_secs(1)) {
            Ok(id) => due.push_back(Due { id, at: Instant::now(), tries: 0 }),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(500)),
        }
        // Never while a call goes on: the computer is the call's.
        if shared.status().in_call() {
            continue;
        }
        let s = shared.settings();
        if let Some(k) = due.iter().position(|d| d.at <= Instant::now()) {
            if let Some(d) = due.remove(k)
                && let Some(again) = summary_due(shared, &calls, &s, d)
            {
                due.push_back(again);
            }
            continue;
        }
        if started.elapsed() < SETTLE {
            continue;
        }
        let list = older.get_or_insert_with(|| {
            let now = time::now_ms();
            let ended: Vec<Call> = calls.list().into_iter().filter(|c| !c.is_live()).collect();
            for c in ended.iter().filter(|c| now.saturating_sub(c.end_or(now)) < MISSED_MS && calls.digest(c).is_none()) {
                due.push_back(Due { id: c.id.clone(), at: Instant::now(), tries: 0 });
            }
            // The latest last: they're taken from the end.
            ended.into_iter().rev().filter(|c| calls.dir(&c.id).is_some_and(|d| !who::has_prints(&d))).map(|c| c.id).collect()
        });
        if s.separate_voices
            && let Some(id) = list.pop()
        {
            match who::make_prints(&calls, &id, &mut RingReader::new(&layout.ring()), &analyzer) {
                Ok(n) => {
                    log::debug!("{n} lines of {id} noted for how they sound");
                    who::settle(&calls, &id, &s.your_name, &[], |_| {});
                }
                Err(e) => log::warn!("how the lines of {id} sound: {e}"),
            }
        }
    }
}

/// Summarizes a call whose time has come; when to try again, if it didn't work.
fn summary_due(shared: &Shared, calls: &CallStore, s: &Settings, d: Due) -> Option<Due> {
    if !s.assistant || !s.summarize_calls || !calls.load(&d.id).is_some_and(|c| wants_summary(calls, &c)) {
        return None;
    }
    shared.update(|st| st.summarizing.clone_from(&d.id));
    let done = summarize(calls, &d.id, s, &mut |_| !shared.stopping());
    shared.update(|st| st.summarizing.clear());
    match done {
        Ok(_) | Err(Problem::Stopped) => None,
        Err(e) => {
            log::info!("{} isn't summarized yet: {e}", d.id);
            let wait = AGAIN_AFTER.get(d.tries)?;
            Some(Due { id: d.id, at: Instant::now() + *wait, tries: d.tries + 1 })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use recallcraft_model::Speaker;

    use super::*;

    fn store(name: &str, lines: u64) -> (std::path::PathBuf, CallStore) {
        let root = std::env::temp_dir().join(format!("recallcraft-assistant-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let calls = CallStore::new(&root);
        calls.save(&Call { id: "c1".into(), started_ms: 1000, ended_ms: Some(100_000), ..Call::default() }).unwrap();
        let said: Vec<Line> = (0..lines)
            .map(|k| Line { start_ms: 1000 + k * 1000, end_ms: 1900 + k * 1000, speaker: Speaker::Voice(1), text: format!("line {k}") })
            .collect();
        calls.append("c1", &said).unwrap();
        (root, calls)
    }

    #[test]
    fn a_call_is_summarized_once_and_again_when_more_was_said() {
        let (root, calls) = store("wants", 8);
        let c = calls.load("c1").unwrap();
        assert!(wants_summary(&calls, &c));
        calls.save_digest("c1", &Digest { summary: "x".into(), lines: 8, ..Digest::default() }).unwrap();
        assert!(!wants_summary(&calls, &c));
        calls.append("c1", &[Line { start_ms: 50_000, end_ms: 51_000, speaker: Speaker::Me, text: "more".into() }]).unwrap();
        assert!(wants_summary(&calls, &c));
        assert!(!wants_summary(&calls, &Call { ended_ms: None, ..c }), "still going on");
        let _ = std::fs::remove_dir_all(&root);
        let (root, calls) = store("short", 3);
        assert!(!wants_summary(&calls, &calls.load("c1").unwrap()), "too little was said");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Stands in for Ollama: one model, which writes the same summary of anything.
    fn ollama() -> u16 {
        use std::io::{Read, Write};
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { return };
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                // The head, then as much body as it says.
                while let Ok(n) = s.read(&mut buf) {
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_lowercase();
                    let long = text.split("content-length: ").nth(1).and_then(|x| x.split("\r\n").next()?.parse::<usize>().ok()).unwrap_or(0);
                    if n == 0 || text.find("\r\n\r\n").is_some_and(|h| got.len() >= h + 4 + long) {
                        break;
                    }
                }
                let body = if got.starts_with(b"GET /api/tags") {
                    r#"{"models":[{"name":"made-up:1b","capabilities":["completion"]}]}"#.to_string()
                } else {
                    let said = r#"{"summary":"They counted.","tasks":[{"what":"Count on","who":"Bill","line":2}]}"#;
                    format!("{}\n", serde_json::json!({ "message": { "content": said }, "done": true }))
                };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        port
    }

    #[test]
    fn a_call_that_has_ended_is_summarized_by_itself_but_not_during_another() {
        let root = std::env::temp_dir().join(format!("recallcraft-assistant-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let layout = Layout::new(&root);
        let calls = CallStore::new(&layout.calls());
        let call = Call { id: "c1".into(), started_ms: 1000, ended_ms: Some(100_000), ..Call::default() };
        calls.save(&call).unwrap();
        let said: Vec<Line> = (0..8u64)
            .map(|k| Line { start_ms: 1000 + k * 1000, end_ms: 1900 + k * 1000, speaker: Speaker::Voice(1), text: format!("line {k}") })
            .collect();
        calls.append("c1", &said).unwrap();
        let shared = Shared::new(Settings { assistant_port: ollama(), your_name: "Bill".into(), ..Settings::default() });
        shared.update(|st| st.call_id = "another".into());
        let (heard, rx) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            let (sh, l) = (&shared, &layout);
            s.spawn(move || run(sh, l, &rx));
            heard.send("c1".to_string()).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
            assert!(calls.digest(&call).is_none(), "another call is going on");
            shared.update(|st| st.call_id.clear());
            let started = Instant::now();
            while calls.digest(&call).is_none() && started.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(50));
            }
            shared.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let d = calls.digest(&call).unwrap();
        assert_eq!((d.summary.as_str(), d.model.as_str(), d.lines), ("They counted.", "made-up:1b", 8));
        assert_eq!((d.tasks[0].mine, d.tasks[0].at_ms), (true, 2000));
        // Asked about, the answer is kept with it.
        let s = shared.settings();
        assert!(!ask_call(&calls, "c1", &s, "What?", &mut |_| true).unwrap().answer.is_empty());
        assert_eq!(calls.answers(Some("c1")).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn without_ollama_it_is_tried_again_and_then_left() {
        let (root, calls) = store("none", 8);
        // A port nothing listens on.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let s = Settings { assistant_port: port, ..Settings::default() };
        let shared = Shared::new(s.clone());
        let mut d = Due { id: "c1".into(), at: Instant::now(), tries: 0 };
        for k in 1..=AGAIN_AFTER.len() {
            d = summary_due(&shared, &calls, &s, d).unwrap();
            assert_eq!(d.tries, k);
            assert!(d.at > Instant::now());
        }
        assert!(summary_due(&shared, &calls, &s, d).is_none());
        assert!(shared.status().summarizing.is_empty());
        assert_eq!(ask_call(&calls, "c1", &s, "What?", &mut |_| true), Err(Problem::NotRunning));
        assert_eq!(ask_all(&calls, &s, "What?", &mut |_| true), Err(Problem::NotRunning));
        assert!(calls.answers(Some("c1")).is_empty());
        // Off in the settings: not tried at all.
        let off = Settings { summarize_calls: false, ..s };
        assert!(summary_due(&shared, &calls, &off, Due { id: "c1".into(), at: Instant::now(), tries: 0 }).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
