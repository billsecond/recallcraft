//! Who said each line of a call, from everything that says so.
//!
//! Voices put in groups as they're heard ([`recallcraft_speech::voices::VoiceBook`]) aren't enough
//! to name people by: two people on one call can sound alike enough to be one group, and one
//! person can be two. What the meeting app shows is right nearly always, but not for every line.
//! So each line is looked at on its own ([`resolve`]):
//!
//! 1. the owner's word (a line or a voice they named) is never changed;
//! 2. on a call with one other person, everything the others' side says is theirs;
//! 3. a line said while the app showed one person speaking is that person's;
//! 4. those lines (and the ones the owner named) say how each person sounds on this call, and any
//!    other line that's clearly nearest one of them is theirs ([`nearest`]);
//! 5. a voice most of whose lines are one person's is named after them, for the lines too short
//!    to compare; and a voice like one named on an earlier call gets that name when nothing on
//!    this call says otherwise. When the call's title is one person and nearly every line is one
//!    voice, that voice is theirs, even if the app showed someone else too.
//!
//! Everything but the owner's word is worked out again each time, from the evidence kept with the
//! call: a guess made early, on little, never outlives it.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

use recallcraft_model::people::{self, add_person, is_own, same_person, title_people};
use recallcraft_model::{Call, How, Line, Speaker, Spoken, Stream};
use recallcraft_speech::voices::{self, Analyzer};
use recallcraft_store::calls::{CallStore, PRINTS};
use recallcraft_store::ring::RingReader;
use serde::{Deserialize, Serialize};

/// The share of a line (in a hundred) that has to fall in one person's stretches to be theirs,
/// and the most that may fall in anyone else's.
const MARKED: u64 = 60;
const MARKED_ELSE: u64 = 30;
/// Speech (10 ms steps) a line needs for its voice to be compared.
const ENOUGH: f32 = 60.0;
/// A line nearer than this to how a person sounds may be theirs (nine in ten of a person's own
/// lines are within 0.08, half within 0.025).
const NEAR: f32 = 0.08;
/// And the next nearest person has to be this many times further.
const CLEARLY: f32 = 1.5;
/// Further than this from everyone known on the call, it's someone else.
const STRANGER: f32 = 0.16;
/// The most lines compared on a call.
const MAX_PRINTS: usize = 50_000;

const MAX_PRINTS_FILE: u64 = 64 * 1024 * 1024;

/// How a line sounds: its voice's fingerprint (numbers, no sound), and how much speech it's from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Print {
    /// The line ([`Line::key`]).
    pub k: String,
    pub v: Vec<f32>,
    pub n: f32,
}

/// The fingerprints of a call's lines, by [`Line::key`].
pub type Prints = BTreeMap<String, Print>;

/// The fingerprints kept with a call.
pub fn prints(call_dir: &Path) -> Prints {
    let path = call_dir.join(PRINTS);
    if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_PRINTS_FILE) {
        return Prints::new();
    }
    let Ok(text) = std::fs::read_to_string(&path) else { return Prints::new() };
    text.lines()
        .take(MAX_PRINTS)
        .filter_map(|l| serde_json::from_str::<Print>(l).ok())
        .filter(|p| p.v.len() == voices::DIMS && p.n.is_finite() && p.v.iter().all(|x| x.is_finite()))
        .map(|p| (p.k.clone(), p))
        .collect()
}

/// Whether a call's lines have been fingerprinted.
pub fn has_prints(call_dir: &Path) -> bool {
    call_dir.join(PRINTS).exists()
}

/// Adds fingerprints to a call's.
pub fn add_prints(call_dir: &Path, new: &[Print]) -> std::io::Result<()> {
    let mut text = String::new();
    for p in new {
        // Four decimals are plenty, and a third of the size.
        let short = Print { k: p.k.clone(), v: p.v.iter().map(|x| (x * 10_000.0).round() / 10_000.0).collect(), n: p.n };
        if let Ok(j) = serde_json::to_string(&short) {
            text.push_str(&j);
            text.push('\n');
        }
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(call_dir.join(PRINTS))?;
    f.write_all(text.as_bytes())
}

/// The fingerprint of a line heard in `sound` (16 kHz).
pub fn print_of(analyzer: &Analyzer, l: &Line, sound: &[f32]) -> Option<Print> {
    let f = analyzer.fingerprint(sound)?;
    Some(Print { k: l.key(), v: f.v, n: f.frames as f32 })
}

/// Fingerprints the others' lines of a call from its sound (as long as that's kept).
pub fn prints_from(lines: &[Line], ring: &mut RingReader, analyzer: &Analyzer) -> Vec<Print> {
    let mut out = Vec::new();
    for l in lines.iter().filter(|l| !l.speaker.is_me()).take(MAX_PRINTS) {
        let ms = l.end_ms.saturating_sub(l.start_ms).min(15_000);
        if ms < 500 {
            continue;
        }
        let n = usize::try_from(ms * 16).unwrap_or(0);
        let sound = ring.read(Stream::System, l.start_ms.saturating_mul(1000), n, 16_000);
        out.extend(print_of(analyzer, l, &sound));
    }
    out
}

/// Fingerprints a call kept before its lines were. Returns how many.
pub fn make_prints(calls: &CallStore, id: &str, ring: &mut RingReader, analyzer: &Analyzer) -> std::io::Result<usize> {
    let Some(dir) = calls.dir(id) else { return Ok(0) };
    let out = prints_from(&calls.lines(id), ring, analyzer);
    // Written even when there are none, so it isn't tried again.
    add_prints(&dir, &out)?;
    Ok(out.len())
}

/// Everyone else on the call, as the app showed them and as a title that's just names says; and
/// whether there are more than those.
pub fn others(call: &Call, your_name: &str) -> (Vec<String>, bool) {
    let mine = |n: &str| is_own(n, your_name, &call.own);
    let mut out: Vec<String> = Vec::new();
    for p in call.people.iter().filter(|p| !mine(p)) {
        add_person(&mut out, p, recallcraft_model::call::MAX_PEOPLE);
    }
    let (titled, more) = title_people(&call.title);
    // One name alone may be a meeting's name that looks like a person's: it counts when the app
    // showed nobody, or them.
    let alone = titled.len() == 1 && !out.is_empty() && !titled.iter().any(|t| out.iter().any(|p| same_person(p, t)));
    if !alone {
        for p in titled.iter().filter(|p| !mine(p)) {
            add_person(&mut out, p, recallcraft_model::call::MAX_PEOPLE);
        }
    }
    (out, more && !alone)
}

/// Whether the call is surely with one other person: its title is their name.
pub fn is_one_to_one(call: &Call, your_name: &str) -> bool {
    let (all, more) = others(call, your_name);
    !more && all.len() == 1 && title_people(&call.title).0.iter().any(|t| all.first().is_some_and(|one| same_person(t, one)))
}

/// The one other person on the call, when there's just one.
fn only_other(call: &Call, lines: &[Line], your_name: &str) -> Option<String> {
    let (all, more) = others(call, your_name);
    let [one] = all.as_slice() else { return None };
    if more {
        return None;
    }
    if is_one_to_one(call, your_name) {
        return Some(one.clone());
    }
    // A meeting where the app showed one person: it may not have shown everyone. More voices
    // than one person's is ever split into, and it didn't.
    let mut count: BTreeMap<Speaker, u32> = BTreeMap::new();
    for l in lines.iter().filter(|l| matches!(l.speaker, Speaker::Voice(_))) {
        *count.entry(l.speaker).or_default() += 1;
    }
    (count.values().filter(|n| **n >= 3).count() <= 2).then(|| one.clone())
}

/// The voice nearly every line is, of the lines with a voice.
fn one_voice(theirs: &[&Line]) -> Option<Speaker> {
    let mut count: BTreeMap<Speaker, usize> = BTreeMap::new();
    for l in theirs.iter().filter(|l| l.speaker != Speaker::Others) {
        *count.entry(l.speaker).or_default() += 1;
    }
    let all: usize = count.values().sum();
    count.into_iter().max_by_key(|(_, n)| *n).filter(|(_, n)| *n >= 5 && n * 10 >= all * 9).map(|(s, _)| s)
}

/// The person the app showed speaking for most of a line, when it's only one.
fn marked<'a>(l: &Line, spoken: &'a [Spoken]) -> Option<&'a str> {
    let long = l.end_ms.saturating_sub(l.start_ms).max(1);
    // Marked by the app itself (or named by its captions) counts before the only microphone on.
    for sure in [true, false] {
        let mut per: Vec<(&str, u64)> = Vec::new();
        for s in spoken.iter().filter(|s| (s.how != How::OnlyMic) == sure) {
            let ms = s.to_ms.min(l.end_ms).saturating_sub(s.from_ms.max(l.start_ms));
            if ms == 0 {
                continue;
            }
            match per.iter_mut().find(|(n, _)| same_person(n, &s.name)) {
                Some((_, sum)) => *sum += ms,
                None => per.push((s.name.as_str(), ms)),
            }
        }
        per.sort_by_key(|(_, ms)| std::cmp::Reverse(*ms));
        let share = |k: usize| per.get(k).map_or(0, |(_, ms)| ms.saturating_mul(100) / long);
        if share(0) >= MARKED && share(1) <= MARKED_ELSE {
            return per.first().map(|(n, _)| *n);
        }
        if share(0) >= MARKED {
            // Two people at once: no saying whose.
            return None;
        }
    }
    None
}

/// How a person sounds on this call: the average of their lines' fingerprints.
fn sounds_like(of: &[&Print]) -> Option<Vec<f32>> {
    let total: f32 = of.iter().map(|p| p.n).sum();
    if total <= 0.0 {
        return None;
    }
    Some((0..voices::DIMS).map(|i| of.iter().map(|p| p.v.get(i).copied().unwrap_or(0.0) * p.n).sum::<f32>() / total).collect())
}

/// Whose voice a line's is, of the people known on the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match<'a> {
    /// Clearly this person's.
    Theirs(&'a str),
    /// Nobody's known so far.
    Nobody,
    /// Too close to say.
    Unclear,
}

pub fn nearest<'a>(p: &Print, known: &'a [(String, Vec<f32>)]) -> Match<'a> {
    if p.n < ENOUGH || known.is_empty() {
        return Match::Unclear;
    }
    let mut d: Vec<(&str, f32)> = known.iter().map(|(n, v)| (n.as_str(), voices::distance(v, &p.v))).collect();
    d.sort_by(|a, b| a.1.total_cmp(&b.1));
    let Some((name, first)) = d.first().copied() else { return Match::Unclear };
    let second = d.get(1).map_or(f32::INFINITY, |x| x.1);
    if first > STRANGER {
        Match::Nobody
    } else if first < NEAR && second >= first * CLEARLY {
        Match::Theirs(name)
    } else {
        Match::Unclear
    }
}

/// Works out who said each of the others' lines: the names of the call's voices, and
/// [`Call::said_by`] for the lines known better than by their voice. The owner's names stay.
pub fn resolve(call: &mut Call, lines: &[Line], spoken: &[Spoken], prints: &Prints, your_name: &str) {
    call.said_by.clear();
    let theirs: Vec<&Line> = lines.iter().filter(|l| !l.speaker.is_me()).collect();
    let speakers: BTreeSet<Speaker> = theirs.iter().map(|l| l.speaker).collect();
    // Every name that isn't the owner's word is found again.
    let before: Vec<String> = call.names.keys().cloned().collect();
    for k in before {
        if !call.given_by_owner(&k) && k != Speaker::Me.key() {
            call.names.remove(&k);
            call.named_by_app.remove(&k);
        }
    }
    let name = |call: &mut Call, s: Speaker, n: &str| {
        if !call.given_by_owner(&s.key()) {
            call.set_name(s, n);
            call.named_by_app.insert(s.key());
        }
    };
    if let Some(one) = only_other(call, lines, your_name) {
        for s in &speakers {
            name(call, *s, &one);
        }
        // Before anything's been written down, for the first lines to come.
        if speakers.is_empty() {
            name(call, Speaker::Others, &one);
            name(call, Speaker::Voice(1), &one);
        }
        return;
    }
    // One way of writing each name: the app's.
    let (everyone, _) = others(call, your_name);
    let written = |n: &str| everyone.iter().find(|p| same_person(p, n)).cloned().unwrap_or_else(|| people::clean_person(n));
    let mut spoken: Vec<Spoken> = spoken.iter().filter(|s| s.to_ms > s.from_ms).cloned().collect();
    spoken.sort_by_key(|s| s.from_ms);
    let longest = spoken.iter().map(|s| s.to_ms - s.from_ms).max().unwrap_or(0);
    // Only the stretches that can touch a line are looked at.
    let around = |l: &Line| {
        let from = spoken.partition_point(|s| s.from_ms.saturating_add(longest) <= l.start_ms);
        let to = spoken.partition_point(|s| s.from_ms < l.end_ms);
        spoken.get(from..to).unwrap_or_default()
    };
    let mut said: BTreeMap<String, String> = BTreeMap::new();
    for l in &theirs {
        let k = l.key();
        // A line the owner named says how that person sounds, as one the app marked does.
        if let Some(n) = call.line_names.get(&k) {
            said.insert(k, written(n));
        } else if call.given_by_owner(&l.speaker.key()) {
            if let Some(n) = call.names.get(&l.speaker.key()) {
                said.insert(k, written(n));
            }
        } else if let Some(n) = marked(l, around(l)) {
            said.insert(k, written(n));
        }
    }
    let mut of: BTreeMap<String, Vec<&Print>> = BTreeMap::new();
    for (k, n) in &said {
        if let Some(p) = prints.get(k).filter(|p| p.n >= ENOUGH) {
            of.entry(n.clone()).or_default().push(p);
        }
    }
    let known: Vec<(String, Vec<f32>)> = of.into_iter().filter_map(|(n, p)| Some((n, sounds_like(&p)?))).collect();
    let mut strangers: BTreeSet<String> = BTreeSet::new();
    for l in &theirs {
        let k = l.key();
        if said.contains_key(&k) {
            continue;
        }
        match prints.get(&k).map_or(Match::Unclear, |p| nearest(p, &known)) {
            Match::Theirs(n) => {
                said.insert(k, n.to_string());
            }
            Match::Nobody => {
                strangers.insert(k);
            }
            Match::Unclear => {}
        }
    }
    let titled = match title_people(&call.title) {
        (t, false) if t.len() == 1 => t.first().and_then(|t| everyone.iter().find(|p| same_person(p, t))).cloned(),
        _ => None,
    };
    let one_voice = one_voice(&theirs);
    // The voices, by whose their lines are: for lines too short to compare.
    for s in &speakers {
        let mut votes: BTreeMap<&str, u32> = BTreeMap::new();
        let mut unlike = 0u32;
        for l in theirs.iter().filter(|l| l.speaker == *s) {
            match said.get(&l.key()) {
                Some(n) => *votes.entry(n.as_str()).or_default() += 1,
                None if strangers.contains(&l.key()) => unlike += 1,
                None => {}
            }
        }
        let all: u32 = votes.values().sum::<u32>() + unlike;
        // Everyone together (voices not told apart): nearly every line has to be one person's.
        let (least, share) = if *s == Speaker::Others { (3, 90) } else { (2, 70) };
        match votes.into_iter().max_by_key(|(_, n)| *n) {
            Some((n, count)) if count >= least && count * 100 >= all * share => {
                // Short lines with no voice at all, when voices are told apart, could be anyone's.
                if *s != Speaker::Others || speakers.len() == 1 {
                    let n = n.to_string();
                    name(call, *s, &n);
                }
            }
            Some(_) => {}
            None => {
                // Someone the app doesn't show on this call isn't on it, however alike.
                let here = |n: &String| everyone.is_empty() || everyone.iter().any(|p| same_person(p, n));
                if let Some(n) = call.recognised.get(&s.key()).filter(|n| here(n)).cloned() {
                    name(call, *s, &n);
                } else if let Some(n) = titled.as_ref().filter(|_| one_voice.is_some_and(|v| v == *s || *s == Speaker::Others)) {
                    name(call, *s, n);
                }
            }
        }
    }
    // Lines whose voice's name says it already needn't be said again; a stranger in a named
    // voice isn't that person.
    for l in &theirs {
        let k = l.key();
        match said.get(&k) {
            Some(n) if call.names.get(&l.speaker.key()) != Some(n) => {
                call.said_by.insert(k, n.clone());
            }
            None if strangers.contains(&k) && call.names.contains_key(&l.speaker.key()) => {
                call.said_by.insert(k, l.speaker.default_name(your_name));
            }
            _ => {}
        }
    }
}

/// A call as it's shown: its lines, and who said each.
pub fn open(calls: &CallStore, id: &str, your_name: &str) -> Option<(Call, Vec<Line>)> {
    let mut call = calls.load(id)?;
    let lines = calls.lines(id);
    let spoken = calls.speaking(id);
    let prints = calls.dir(id).map(|d| prints(&d)).unwrap_or_default();
    resolve(&mut call, &lines, &spoken, &prints, your_name);
    Some((call, lines))
}

/// The owner says who someone is: every line shown as `from`'s is `to`'s, and what was written
/// of the call says so too. How they sound is learned, to know them on later calls.
pub fn rename(calls: &CallStore, settings_dir: &Path, id: &str, from: &str, to: &str, your_name: &str) -> std::io::Result<()> {
    let to = to.trim();
    let Some((shown, lines)) = open(calls, id, your_name) else { return Ok(()) };
    if to.is_empty() || from == to {
        return Ok(());
    }
    let theirs: Vec<&Line> = lines.iter().filter(|l| !l.speaker.is_me() && shown.line_name(l, your_name) == from).collect();
    calls.update(id, |call| {
        // As it was shown when they said so.
        call.names.clone_from(&shown.names);
        call.said_by.clone_from(&shown.said_by);
        call.named_by_app.clone_from(&shown.named_by_app);
        call.rename_person(&lines, from, to, your_name);
    })?;
    if let Some(mut d) = calls.digest(&shown) {
        d.rename(from, to);
        calls.save_digest(id, &d)?;
    }
    learn(calls, settings_dir, id, &theirs, to);
    Ok(())
}

/// Learns how someone sounds from lines that are theirs.
fn learn(calls: &CallStore, settings_dir: &Path, id: &str, theirs: &[&Line], name: &str) {
    let Some(dir) = calls.dir(id) else { return };
    let prints = prints(&dir);
    let of: Vec<&Print> = theirs.iter().filter_map(|l| prints.get(&l.key())).filter(|p| p.n >= ENOUGH).collect();
    let speech: f32 = of.iter().map(|p| p.n).sum();
    if let Some(v) = sounds_like(&of) {
        let mut known = crate::known::library(settings_dir);
        voices::learn(&mut known, name, &v, speech);
        crate::known::save_library(settings_dir, &known);
    }
}

/// Writes a call's names as they are now, from all that's known of it (`also`: stretches not yet
/// in its file). `change` is made first, in the same go.
pub fn settle(calls: &CallStore, id: &str, your_name: &str, also: &[Spoken], change: impl FnOnce(&mut Call)) {
    let lines = calls.lines(id);
    let mut spoken = calls.speaking(id);
    spoken.extend_from_slice(also);
    let prints = calls.dir(id).map(|d| prints(&d)).unwrap_or_default();
    let done = calls.update(id, |call| {
        change(call);
        resolve(call, &lines, &spoken, &prints, your_name);
    });
    if let Err(e) = done {
        log::warn!("saving {id}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(s: Speaker, from: u64, to: u64) -> Line {
        Line { start_ms: from, end_ms: to, speaker: s, text: "words".into() }
    }

    fn spoke(name: &str, from_ms: u64, to_ms: u64, how: How) -> Spoken {
        Spoken { name: name.into(), from_ms, to_ms, how }
    }

    /// A made-up voice: every average at `at`, moving by 1 (so the distance of two is an eighth
    /// of the square of how far apart they are).
    fn print(l: &Line, at: f32) -> (String, Print) {
        let mut v = vec![at; voices::DIMS / 2];
        v.extend(vec![1.0; voices::DIMS / 2]);
        (l.key(), Print { k: l.key(), v, n: 200.0 })
    }

    fn shown(c: &Call, lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| c.line_name(l, "Bill")).collect()
    }

    const V1: Speaker = Speaker::Voice(1);
    const V2: Speaker = Speaker::Voice(2);

    #[test]
    fn two_people_put_in_one_voice_are_told_apart_line_by_line() {
        // As on real stand-ups: two people sound alike enough to be one voice, which was then
        // named after one of them, for every line.
        let mut c =
            Call { title: "Platform Dev Scrum".into(), people: vec!["Jane Doe".into(), "John Smith".into(), "Ann Lee".into()], ..Call::default() };
        let lines: Vec<Line> = (0..8u64).map(|k| line(V1, k * 10_000, k * 10_000 + 4_000)).collect();
        let spoken = [
            spoke("Jane Doe", 0, 5_000, How::OnlyMic),
            spoke("Jane Doe", 10_000, 15_000, How::OnlyMic),
            spoke("John Smith", 20_000, 25_000, How::OnlyMic),
            spoke("John Smith", 30_000, 35_000, How::OnlyMic),
        ];
        // The app showed nobody for the rest: said by how they sound.
        let at = [0.0, 0.1, 1.0, 1.1, 0.05, 1.05, 0.5, 9.0];
        let prints: Prints = lines.iter().zip(at).map(|(l, a)| print(l, a)).collect();
        resolve(&mut c, &lines, &spoken, &prints, "Bill");
        assert_eq!(
            shown(&c, &lines),
            ["Jane Doe", "Jane Doe", "John Smith", "John Smith", "Jane Doe", "John Smith", "Speaker 1", "Speaker 1"],
            "between the two, or like neither: nobody's name is put on it"
        );
        assert!(c.names.is_empty(), "the voice is nobody's in particular");
    }

    #[test]
    fn a_wrong_early_name_does_not_stay() {
        let mut c = Call { title: "Weekly".into(), people: vec!["Jane Doe".into(), "John Smith".into()], ..Call::default() };
        c.set_name(V1, "John Smith");
        c.named_by_app.insert(V1.key());
        let lines: Vec<Line> = (0..3u64).map(|k| line(V1, k * 10_000, k * 10_000 + 4_000)).collect();
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Speaker 1"; 3], "nothing says so any more");
        let spoken = [spoke("Jane Doe", 0, 14_000, How::Marked)];
        resolve(&mut c, &lines, &spoken, &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Jane Doe"; 3]);
        // The owner's word stays, whatever the app showed.
        c.rename_person(&lines, "Jane Doe", "Janet", "Bill");
        resolve(&mut c, &lines, &spoken, &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Janet"; 3]);
    }

    #[test]
    fn a_meeting_s_title_is_not_a_person() {
        // Kept by an earlier version, which took the title for who the call was with.
        let mut c = Call { title: "Acme Grand Opening".into(), people: vec!["Jane Doe".into(), "Ann Lee".into()], ..Call::default() };
        c.set_name(V1, "Acme Grand Opening");
        c.set_name(Speaker::Others, "Acme Grand Opening");
        let lines = [line(V1, 0, 4_000), line(V2, 5_000, 9_000), line(Speaker::Others, 9_000, 9_400)];
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Speaker 1", "Speaker 2", "Them"]);
    }

    #[test]
    fn one_other_person_says_everything() {
        let lines = [line(V1, 0, 4_000), line(V2, 5_000, 9_000), line(Speaker::Voice(3), 9_000, 9_900), line(Speaker::Others, 9_000, 9_400)];
        // The app showed them, with what it says about people from outside.
        let mut c = Call { title: "Jane Doe".into(), people: vec!["Jane Doe External unfamiliar".into()], ..Call::default() };
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Jane Doe"; 4]);
        // The app showed nobody: the title says who.
        let mut c = Call { title: "Jane Doe".into(), ..Call::default() };
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Jane Doe"; 4]);
        // The title says there are others the app didn't show: nobody's voice is put down to her.
        let mut c = Call { title: "Jane Doe, John Smith, Ann Lee".into(), people: vec!["Jane Doe".into()], ..Call::default() };
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Speaker 1", "Speaker 2", "Speaker 3", "Them"]);
        let mut c = Call { title: "Jane Doe +2".into(), people: vec!["Jane Doe".into()], ..Call::default() };
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines)[1], "Speaker 2");
        // The owner is never the other person.
        let mut c =
            Call { title: "Jane Doe".into(), people: vec!["Jane Doe".into(), "Doe, Bill".into()], own: vec!["Bill Doe".into()], ..Call::default() };
        resolve(&mut c, &lines, &[], &Prints::new(), "B");
        assert_eq!(shown(&c, &lines), ["Jane Doe"; 4]);
    }

    #[test]
    fn a_meeting_that_showed_one_person_may_have_more() {
        let mut lines: Vec<Line> = (0..3u64).map(|k| line(V1, k * 1_000, k * 1_000 + 900)).collect();
        let mut c = Call { title: "Budget review".into(), people: vec!["Jane Doe".into()], ..Call::default() };
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Jane Doe"; 3]);
        for v in 2..=3u8 {
            lines.extend((0..3u64).map(|k| line(Speaker::Voice(v), u64::from(v) * 10_000 + k * 1_000, u64::from(v) * 10_000 + k * 1_000 + 900)));
        }
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines)[0], "Speaker 1", "three voices: the app didn't show everyone");
    }

    #[test]
    fn a_call_titled_with_one_person_and_one_voice_is_theirs() {
        let mut lines: Vec<Line> = (0..10u64).map(|k| line(V1, k * 10_000, k * 10_000 + 4_000)).collect();
        lines.push(line(Speaker::Others, 200_000, 200_300));
        let start = Call { title: "Jane Doe".into(), people: vec!["Jane Doe".into(), "John Smith".into()], ..Call::default() };
        let mut c = start.clone();
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Jane Doe"; 11]);
        // John was shown speaking for some of them: it isn't only her.
        resolve(&mut c, &lines, &[spoke("John Smith", 0, 34_000, How::Marked)], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines)[9], "John Smith", "the voice is his");
        // Two voices: either could be hers.
        let mut c = start;
        lines.extend((30..36u64).map(|k| line(V2, k * 10_000, k * 10_000 + 4_000)));
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines)[0], "Speaker 1");
    }

    #[test]
    fn what_the_app_marks_counts_before_the_only_microphone_on() {
        let l = line(V1, 1_000, 5_000);
        let mic = spoke("Jane Doe", 0, 6_000, How::OnlyMic);
        assert_eq!(marked(&l, std::slice::from_ref(&mic)), Some("Jane Doe"));
        assert_eq!(marked(&l, &[mic.clone(), spoke("John Smith", 1_000, 5_000, How::Caption)]), Some("John Smith"));
        // Two marked at once: no saying whose the line is.
        assert_eq!(marked(&l, &[mic, spoke("John Smith", 0, 6_000, How::Marked), spoke("Ann Lee", 0, 6_000, How::Marked)]), None);
        // Only part of the line.
        assert_eq!(marked(&l, &[spoke("Jane Doe", 0, 3_000, How::Marked)]), None);
        assert_eq!(marked(&l, &[spoke("Jane Doe", 9_000, 1_000, How::Marked)]), None, "a stretch that ends before it starts");
        assert_eq!(marked(&l, &[]), None);
    }

    #[test]
    fn a_line_the_owner_named_teaches_the_rest() {
        let mut c = Call { title: "Weekly".into(), people: vec!["Jane Doe".into(), "John Smith".into()], ..Call::default() };
        let lines: Vec<Line> = (0..4u64).map(|k| line(V1, k * 10_000, k * 10_000 + 4_000)).collect();
        let prints: Prints = lines.iter().zip([0.0, 1.5, 0.1, 1.6]).map(|(l, a)| print(l, a)).collect();
        resolve(&mut c, &lines, &[], &prints, "Bill");
        assert_eq!(shown(&c, &lines), ["Speaker 1"; 4]);
        c.name_line(&lines[0], "Jane Doe");
        c.name_line(&lines[1], "John Smith");
        resolve(&mut c, &lines, &[], &prints, "Bill");
        assert_eq!(shown(&c, &lines), ["Jane Doe", "John Smith", "Jane Doe", "John Smith"]);
    }

    #[test]
    fn a_voice_known_from_before_is_a_guess() {
        let mut c = Call { title: "Weekly".into(), people: vec!["Jane Doe".into(), "John Smith".into()], ..Call::default() };
        c.recognised.insert(V1.key(), "John Smith".into());
        let lines: Vec<Line> = (0..3u64).map(|k| line(V1, k * 10_000, k * 10_000 + 4_000)).collect();
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["John Smith"; 3]);
        // Someone who isn't on this call, by the app: not them.
        c.people = vec!["Jane Doe".into(), "Ann Lee".into()];
        resolve(&mut c, &lines, &[], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Speaker 1"; 3]);
        // What the app shows on this call comes first.
        resolve(&mut c, &lines, &[spoke("Jane Doe", 0, 30_000, How::Marked)], &Prints::new(), "Bill");
        assert_eq!(shown(&c, &lines), ["Jane Doe"; 3]);
    }

    #[test]
    fn someone_named_in_the_window_is_named_everywhere_and_known_again() {
        let root = std::env::temp_dir().join(format!("recallcraft-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (calls, settings) = (CallStore::new(&root.join("calls")), root.join("settings"));
        calls
            .save(&Call { id: "c1".into(), title: "Weekly".into(), people: vec!["Jane Doe".into(), "John Smith".into()], ..Call::default() })
            .unwrap();
        // One voice for two people; the app showed John for one line.
        let lines: Vec<Line> = (0..4u64).map(|k| line(V1, k * 10_000, k * 10_000 + 4_000)).collect();
        calls.append("c1", &lines).unwrap();
        calls.append_speaking("c1", &[spoke("John Smith", 0, 5_000, How::Marked)]).unwrap();
        let p: Vec<Print> = lines.iter().zip([0.0, 3.0, 3.1, 3.05]).map(|(l, a)| print(l, a).1).collect();
        add_prints(&calls.dir("c1").unwrap(), &p).unwrap();
        calls.save_digest("c1", &recallcraft_model::Digest { summary: "Speaker 1 spoke.".into(), ..Default::default() }).unwrap();
        let (c, l) = open(&calls, "c1", "Bill").unwrap();
        assert_eq!(shown(&c, &l), ["John Smith", "Speaker 1", "Speaker 1", "Speaker 1"]);
        rename(&calls, &settings, "c1", "Speaker 1", " Jane Doe ", "Bill").unwrap();
        let (c, l) = open(&calls, "c1", "Bill").unwrap();
        assert_eq!(shown(&c, &l), ["John Smith", "Jane Doe", "Jane Doe", "Jane Doe"], "John's line stays his");
        assert_eq!(calls.digest(&c).unwrap().summary, "Jane Doe spoke.");
        // Learned from her lines alone, not from the voice they shared.
        let known = crate::known::library(&settings);
        assert_eq!(known.len(), 1);
        assert!((known[0].v[0] - 3.05).abs() < 0.01, "{}", known[0].v[0]);
        rename(&calls, &settings, "c1", "Jane Doe", "  ", "Bill").unwrap();
        rename(&calls, &settings, "gone", "Jane Doe", "x", "Bill").unwrap();
        assert_eq!(shown(&open(&calls, "c1", "Bill").unwrap().0, &l)[1], "Jane Doe");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prints_are_kept_with_the_call_and_junk_is_left_out() {
        let dir = std::env::temp_dir().join(format!("recallcraft-prints-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!has_prints(&dir) && prints(&dir).is_empty());
        let l = line(V1, 5, 900);
        add_prints(&dir, &[print(&l, 0.123_456).1]).unwrap();
        let more = "nope\n{\"k\":\"1o\",\"v\":[1.0],\"n\":5}\n{}\n";
        std::fs::OpenOptions::new().append(true).open(dir.join(PRINTS)).unwrap().write_all(more.as_bytes()).unwrap();
        let back = prints(&dir);
        assert_eq!(back.len(), 1);
        assert!((back[&l.key()].v[0] - 0.1235).abs() < 1e-6);
        assert_eq!(nearest(&Print::default(), &[]), Match::Unclear);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
