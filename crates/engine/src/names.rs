//! Names from the meeting app: during a call, its window is read as a screen reader reads it
//! ([`recallcraft_calls::uia`]), about twice a second, for who it shows speaking and who's on
//! the call ([`recallcraft_calls::roster`]). The stretches each person was shown speaking go to
//! the call's `speaking.jsonl`, the people to the call; and who said each line is worked out from
//! them ([`crate::who`]). When everyone else is muted but one, that one is taken as speaking
//! whenever the others' side is heard ([`open_mic`]).
//!
//! Only the meeting app's own windows are read (the one that appeared with the call, when
//! there is one), nothing in them is changed, and the owner is never one of the names. A name
//! the owner gave is never replaced. Off with
//! [`Settings::names_from_app`](recallcraft_model::Settings).

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use recallcraft_calls::roster::{self, Stretch, Timeline};
use recallcraft_calls::{probe, titles, uia};
use recallcraft_model::people::{add_person, same_person};
use recallcraft_model::{How, Settings, Spoken, time};
use recallcraft_store::Layout;
use recallcraft_store::calls::CallStore;

use crate::{Shared, who};

/// What the devices loop tells this thread.
#[derive(Debug)]
pub enum ToNames {
    /// A call started in `app_exe`, whose windows were titled `before` just before it.
    Started {
        id: String,
        app_exe: String,
        before: Vec<String>,
    },
    Ended,
}

/// How often what was found is saved, and the voices named.
const SAVE_EVERY: Duration = Duration::from_secs(5);
/// Captions show what was said a moment after it was said.
const CAPTION_LAG_MS: u64 = 1000;
/// Someone whose microphone was on, and whom the app hasn't shown for this long, isn't counted as
/// one who may be heard (they left, most likely: an app shows whoever speaks).
const GONE_AFTER_MS: u64 = 120_000;

struct Current {
    id: String,
    app_exe: String,
    before: Vec<String>,
    pids: Vec<u32>,
    pids_at: Option<Instant>,
    own: Vec<String>,
    tiles: Timeline,
    captions: Timeline,
    mics: Timeline,
    muted: Muted,
    last_caption: Option<(String, String)>,
    people: Vec<String>,
    saved_at: Instant,
    /// What was there when the names were last worked out: the transcript, the people.
    saved: (u64, usize),
}

fn stretches(s: Vec<Stretch>, how: How) -> Vec<Spoken> {
    s.into_iter().map(|s| Spoken { name: s.name, from_ms: s.from_ms, to_ms: s.to_ms, how }).collect()
}

/// Whether each of the others' microphone was off, and when, as the app last showed them: it
/// doesn't show everyone all the time.
#[derive(Default)]
struct Muted(BTreeMap<String, (bool, u64)>);

impl Muted {
    /// The app shows `others`, of whom `muted` are. Returns the one who's heard, if there's one.
    fn observe(&mut self, now: u64, others: &[String], muted: &[String]) -> Option<String> {
        if others.is_empty() {
            return None;
        }
        for p in others.iter().take(200) {
            self.0.insert(p.clone(), (muted.iter().any(|m| same_person(m, p)), now));
        }
        self.0.retain(|_, (off, at)| *off || now.saturating_sub(*at) < GONE_AFTER_MS);
        let all: Vec<String> = self.0.keys().cloned().collect();
        let off: Vec<String> = self.0.iter().filter(|(_, (off, _))| *off).map(|(p, _)| p.clone()).collect();
        open_mic(&all, &off)
    }
}

pub fn run(shared: &Shared, layout: &Layout, rx: Receiver<ToNames>) {
    let calls = CallStore::new(&layout.calls());
    // Made here: it sets this thread up for COM.
    let reader = match uia::Reader::new() {
        Ok(r) => Some(r),
        Err(e) => {
            log::info!("names from the meeting app: {e}");
            None
        }
    };
    let mut current: Option<Current> = None;
    let mut poll = Duration::from_millis(500);
    while !shared.stop.load(Ordering::Relaxed) {
        let msg = match rx.recv_timeout(if current.is_some() { poll } else { Duration::from_millis(500) }) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        for m in msg.into_iter().chain(rx.try_iter()) {
            match m {
                ToNames::Started { id, app_exe, before } => {
                    if let Some(c) = current.take() {
                        finish(&calls, c, poll, &shared.settings());
                    }
                    current = Some(Current {
                        id,
                        app_exe,
                        before,
                        pids: Vec::new(),
                        pids_at: None,
                        own: Vec::new(),
                        tiles: Timeline::default(),
                        captions: Timeline::default(),
                        mics: Timeline::default(),
                        muted: Muted::default(),
                        last_caption: None,
                        people: Vec::new(),
                        saved_at: Instant::now(),
                        saved: (0, 0),
                    });
                }
                ToNames::Ended => {
                    if let Some(c) = current.take() {
                        finish(&calls, c, poll, &shared.settings());
                    }
                }
            }
        }
        let (Some(c), Some(reader)) = (current.as_mut(), reader.as_ref()) else { continue };
        let settings = shared.settings();
        if !settings.names_from_app {
            continue;
        }
        if c.pids_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            c.pids_at = Some(Instant::now());
            c.pids = probe::pids_of(&c.app_exe, &probe::processes());
        }
        let started = Instant::now();
        let titles_now = reader.titles(&c.pids);
        // The meeting's window: one that wasn't there before the call, when there is one.
        let meeting: Vec<String> = titles_now.iter().filter(|t| !c.before.contains(t)).cloned().collect();
        let elements = reader.read(&c.pids, &meeting, roster::MAX_ELEMENTS);
        let took = started.elapsed();
        // A slow window is looked at less often.
        poll = (took * 4).clamp(Duration::from_millis(400), Duration::from_secs(3));
        let poll_ms = u64::try_from(poll.as_millis()).unwrap_or(3000);
        let now = time::now_ms();
        let seen = roster::read(&elements);
        for o in seen.own.iter().chain(&titles::own_names(&titles_now)) {
            if !c.own.contains(o) {
                c.own.push(o.clone());
            }
        }
        let own = c.own.clone();
        let is_own = |n: &str| titles::is_own(n, &settings.your_name, &own);
        let speaking: Vec<String> = seen.speaking.iter().filter(|n| !is_own(n)).cloned().collect();
        c.tiles.observe(now, &speaking, poll_ms);
        // The newest caption growing: its speaker is speaking (a moment ago).
        let newest = seen.captions.last().cloned();
        let caption_speaker = match (&newest, &c.last_caption) {
            (Some(n), Some(last)) if n != last && !is_own(&n.0) => vec![n.0.clone()],
            _ => Vec::new(),
        };
        if newest.is_some() {
            c.last_caption = newest;
        }
        c.captions.observe(now.saturating_sub(CAPTION_LAG_MS), &caption_speaker, poll_ms);
        let others: Vec<String> = seen.people.iter().filter(|n| !is_own(n)).cloned().collect();
        // The owner may be known only now: they were never one of the others.
        c.people.retain(|p| !is_own(p));
        c.muted.0.retain(|p, _| !is_own(p));
        let heard = c.muted.observe(now, &others, &seen.muted);
        c.mics.observe(now, &heard.into_iter().collect::<Vec<_>>(), poll_ms);
        for p in &others {
            add_person(&mut c.people, p, 200);
        }
        if c.saved_at.elapsed() >= SAVE_EVERY {
            c.saved_at = Instant::now();
            save(&calls, c, now, &settings);
        }
    }
    if let Some(c) = current.take() {
        finish(&calls, c, poll, &shared.settings());
    }
}

/// The stretches that ended go to the call's file, the people to the call, and who said what is
/// worked out again.
fn save(calls: &CallStore, c: &mut Current, now: u64, settings: &Settings) {
    let mut ended = stretches(c.tiles.take(), How::Marked);
    ended.extend(stretches(c.captions.take(), How::Caption));
    ended.extend(stretches(c.mics.take(), How::OnlyMic));
    let state = (calls.transcript_len(&c.id), c.people.len());
    if ended.is_empty() && state == c.saved {
        return;
    }
    c.saved = state;
    if let Err(e) = calls.append_speaking(&c.id, &ended) {
        log::warn!("saving who spoke on {}: {e}", c.id);
    }
    // What's still going on counts too.
    let mut open = stretches(c.tiles.open(now), How::Marked);
    open.extend(stretches(c.captions.open(now), How::Caption));
    open.extend(stretches(c.mics.open(now), How::OnlyMic));
    who::settle(calls, &c.id, &settings.your_name, &open, |call| {
        for o in &c.own {
            if !call.own.contains(o) {
                call.own.push(o.clone());
            }
        }
        call.people.retain(|p| !titles::is_own(p, &settings.your_name, &c.own));
        for p in &c.people {
            call.saw_person(p);
        }
    });
}

/// The call ended: what's still going on ends, and is saved with the rest.
fn finish(calls: &CallStore, mut c: Current, poll: Duration, settings: &Settings) {
    if calls.load(&c.id).is_none() {
        // Too short to be kept, or deleted.
        return;
    }
    let poll_ms = u64::try_from(poll.as_millis()).unwrap_or(3000);
    let mut ended = stretches(c.tiles.end(poll_ms), How::Marked);
    ended.extend(stretches(c.captions.end(poll_ms), How::Caption));
    ended.extend(stretches(c.mics.end(poll_ms), How::OnlyMic));
    if !ended.is_empty()
        && let Err(e) = calls.append_speaking(&c.id, &ended)
    {
        log::warn!("saving who spoke on {}: {e}", c.id);
    }
    c.saved = (u64::MAX, 0);
    save(calls, &mut c, time::now_ms(), settings);
    if !c.people.is_empty() {
        log::info!("{} people seen on {}", c.people.len(), c.id);
    }
}

/// The one other person whose microphone is on, when the app shows two or more others and every
/// other one of them muted: what the others' side says just then is theirs, as no one muted is
/// heard. None when the app doesn't say who's muted, or two are on.
pub fn open_mic(others: &[String], muted: &[String]) -> Option<String> {
    if others.len() < 2 {
        return None;
    }
    let mut open = others.iter().filter(|p| !muted.iter().any(|m| same_person(m, p)));
    match (open.next(), open.next()) {
        (Some(one), None) => Some(one.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people(n: &[&str]) -> Vec<String> {
        n.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn the_one_unmuted_is_the_one_heard() {
        let others = people(&["Jane Doe", "John Smith", "Ann Lee"]);
        assert_eq!(open_mic(&others, &people(&["John Smith", "ann lee"])).as_deref(), Some("Jane Doe"));
        assert_eq!(open_mic(&others, &people(&["John Smith"])), None, "two on: either could be heard");
        assert_eq!(open_mic(&others, &others), None, "everyone muted: nobody's heard");
        assert_eq!(open_mic(&others, &[]), None, "the app said nothing about microphones");
        assert_eq!(open_mic(&people(&["Jane Doe"]), &[]), None, "one other person is named another way");
    }

    #[test]
    fn someone_the_app_does_not_show_just_now_may_still_be_heard() {
        let mut m = Muted::default();
        assert_eq!(m.observe(0, &people(&["Jane Doe", "John Smith", "Ann Lee"]), &people(&["Ann Lee"])), None);
        // John's picture is off the screen, his microphone still on: it may be him.
        assert_eq!(m.observe(1_000, &people(&["Jane Doe", "Ann Lee"]), &people(&["Ann Lee"])), None);
        // The window can't be read just now.
        assert_eq!(m.observe(2_000, &[], &[]), None);
        // Seen again, muted: it's Jane, whether his picture stays or not.
        assert_eq!(m.observe(3_000, &people(&["Jane Doe", "John Smith"]), &people(&["Smith, John"])).as_deref(), Some("Jane Doe"));
        assert_eq!(m.observe(4_000, &people(&["Jane Doe", "Ann Lee"]), &people(&["Ann Lee"])).as_deref(), Some("Jane Doe"));
        // Someone who left with their microphone on is forgotten in the end.
        assert_eq!(m.observe(5_000, &people(&["Jane Doe", "Bob Ray"]), &[]), None);
        assert_eq!(m.observe(5_000 + GONE_AFTER_MS, &people(&["Jane Doe"]), &[]).as_deref(), Some("Jane Doe"));
    }

    #[test]
    fn what_was_seen_goes_to_the_call_and_names_its_lines() {
        use recallcraft_model::{Call, Line, Speaker};
        let root = std::env::temp_dir().join(format!("recallcraft-names-{}", std::process::id()));
        let calls = CallStore::new(&root);
        calls.save(&Call { id: "c1".into(), title: "Weekly".into(), ..Call::default() }).unwrap();
        let line = |n: u8, from: u64, to: u64| Line { start_ms: from, end_ms: to, speaker: Speaker::Voice(n), text: "words".into() };
        let lines = [line(1, 1_000, 4_000), line(1, 5_000, 9_000), line(2, 11_000, 14_000), line(2, 15_000, 19_000)];
        calls.append("c1", &lines).unwrap();
        let mut c = Current {
            id: "c1".into(),
            app_exe: String::new(),
            before: vec![],
            pids: vec![],
            pids_at: None,
            own: people(&["bill doe"]),
            tiles: Timeline::default(),
            captions: Timeline::default(),
            mics: Timeline::default(),
            muted: Muted::default(),
            last_caption: None,
            people: people(&["Jane Doe", "John Smith"]),
            saved_at: Instant::now(),
            saved: (0, 0),
        };
        let others = c.people.clone();
        for k in 0..40u64 {
            let at = k * 500;
            let off = people(if at < 10_000 { &["John Smith"] } else { &["Jane Doe"] });
            let heard = c.muted.observe(at, &others, &off);
            c.mics.observe(at, &heard.into_iter().collect::<Vec<_>>(), 500);
        }
        finish(&calls, c, Duration::from_millis(500), &Settings::default());
        let call = calls.load("c1").unwrap();
        assert_eq!((call.people.clone(), call.own.clone()), (others, people(&["bill doe"])));
        assert_eq!(call.speaker_name(Speaker::Voice(1), ""), "Jane Doe");
        assert_eq!(call.speaker_name(Speaker::Voice(2), ""), "John Smith");
        assert!(calls.speaking("c1").iter().all(|s| s.how == How::OnlyMic));
        let _ = std::fs::remove_dir_all(&root);
    }
}
