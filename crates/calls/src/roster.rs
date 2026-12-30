//! Who's on the call and who's speaking, from what the meeting app's window tells screen readers
//! (UI Automation on Windows: [`crate::uia`]).
//!
//! Meeting apps describe their participants' tiles and lists for screen readers: "Jane Doe,
//! Speaking, Video on", "John Smith (Guest), Muted", "Jane Doe is speaking", "Active speaker:
//! Jane Doe". Their captions, when they're on, name who said each line. [`read`] takes the
//! window's elements (each with its depth, kind and name) and finds:
//! - **speaking**: the people the window marks as speaking just now;
//! - **people**: everyone it names as on the call;
//! - **captions**: the captions on screen, each with who said it;
//! - **own**: the names it marks as the owner ("(You)");
//! - **muted**: the people it shows with their microphone off. When everyone else on a call is
//!   muted but one, whatever the others' side says is that one's.
//!
//! [`Timeline`] turns the moments someone was seen speaking into stretches of time.
//!
//! English words only, for now. Plain logic, tested without a window.

use std::collections::BTreeMap;

use recallcraft_model::people::clean_person;

/// One element of the meeting window, as UI Automation describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Element {
    /// How deep in the window's tree (the window is 0).
    pub depth: u16,
    /// Its control type ("Button", "Text", "ListItem", …).
    pub kind: String,
    /// What a screen reader says for it.
    pub name: String,
    /// Its automation id, if it has one.
    pub id: String,
}

/// What the meeting window says about the people on the call, at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub speaking: Vec<String>,
    pub people: Vec<String>,
    /// (who, what they said), in the order shown; the last is the newest.
    pub captions: Vec<(String, String)>,
    pub own: Vec<String>,
    /// Shown with their microphone off (and nowhere with it on).
    pub muted: Vec<String>,
}

/// The most elements looked at, and the longest name.
pub const MAX_ELEMENTS: usize = 8000;
const MAX_NAME_TEXT: usize = 400;

/// Words that, after a comma, mark the one before it as speaking.
const SPEAKING: &[&str] = &["speaking", "is speaking", "currently speaking", "talking", "is talking", "active speaker", "now speaking"];

/// Words that, after a comma or in brackets, mark a participant: their microphone, camera, role.
const STATUS: &[&str] = &[
    "muted",
    "unmuted",
    "mic muted",
    "mic unmuted",
    "mic on",
    "mic off",
    "microphone muted",
    "microphone on",
    "microphone off",
    "audio muted",
    "audio unmuted",
    "audio on",
    "audio off",
    "video on",
    "video off",
    "video is on",
    "video is off",
    "camera on",
    "camera off",
    "camera is on",
    "camera is off",
    "host",
    "co-host",
    "cohost",
    "organizer",
    "organiser",
    "presenter",
    "attendee",
    "participant",
    "guest",
    "external",
    "unverified",
    "hand raised",
    "raised hand",
    "pinned",
    "spotlighted",
    "in this meeting",
    "you",
    "me",
];

/// Short texts that are the app's own words, never a person.
const NOT_PEOPLE: &[&str] = &[
    "about",
    "activity",
    "add people",
    "admit",
    "apps",
    "audio",
    "back",
    "breakout rooms",
    "calendar",
    "call",
    "calls",
    "camera",
    "captions",
    "chat",
    "chats",
    "close",
    "copilot",
    "copy link",
    "devices",
    "end",
    "end call",
    "everyone",
    "files",
    "forward",
    "gallery",
    "hang up",
    "help",
    "home",
    "invite",
    "join",
    "leave",
    "live captions",
    "maximize",
    "meet",
    "meet now",
    "meeting",
    "meeting chat",
    "meeting notes",
    "mic",
    "microphone",
    "minimize",
    "more",
    "more actions",
    "more options",
    "mute",
    "mute all",
    "new chat",
    "notes",
    "people",
    "participants",
    "raise",
    "raise hand",
    "react",
    "reactions",
    "record",
    "recording",
    "restore",
    "rooms",
    "search",
    "security",
    "settings",
    "share",
    "share content",
    "share screen",
    "speaker",
    "speaker view",
    "speakers",
    "speaking",
    "stop video",
    "start video",
    "subtitles",
    "summary",
    "teams",
    "microsoft teams",
    "transcript",
    "unmute",
    "video",
    "view",
    "waiting",
    "waiting room",
    "whiteboard",
    "zoom",
    "zoom meeting",
    "google meet",
    "webex",
    "slack",
    "huddle",
    "discord",
];

fn plain(s: &str) -> String {
    let s: String = s.chars().take(MAX_NAME_TEXT).map(|c| if c.is_control() { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A bracketed word at the end, and the rest: "Jane Doe (Guest)" is ("Jane Doe", "guest").
fn bracket(s: &str) -> (&str, Option<String>) {
    let t = s.trim_end();
    if let Some(rest) = t.strip_suffix(')')
        && let Some(open) = rest.rfind('(')
    {
        let inner = rest.get(open + 1..).unwrap_or("").trim().to_lowercase();
        let before = rest.get(..open).unwrap_or("").trim_end();
        if !before.is_empty() && inner.len() <= 24 {
            return (before, Some(inner));
        }
    }
    (t, None)
}

/// What apps say around a name on a picture or a video: "Profile picture of Jane Doe", "Jane
/// Doe's video".
const AROUND_NAME: &[&str] = &[
    "profile picture of ",
    "profile picture for ",
    "profile picture, ",
    "picture of ",
    "photo of ",
    "avatar of ",
    "avatar for ",
    "avatar, ",
    "video of ",
    "video from ",
    "video tile of ",
    "video tile for ",
    "tile of ",
    "tile for ",
];
const AFTER_NAME: &[&str] = &["'s video", "\u{2019}s video", "'s profile picture", "\u{2019}s profile picture", " profile picture", " avatar"];

/// The name itself, from "Profile picture of Jane Doe" or "Jane Doe's video".
fn unwrapped(t: &str) -> &str {
    let low = t.to_lowercase();
    // Only ASCII words are cut, so the lengths of the lower-case text are the text's.
    if low.len() != t.len() {
        return t;
    }
    let mut t = t;
    for p in AROUND_NAME {
        if low.starts_with(p) {
            t = t.get(p.len()..).unwrap_or(t);
            break;
        }
    }
    let low = t.to_lowercase();
    for s in AFTER_NAME {
        if low.ends_with(s) && low.len() == t.len() {
            t = t.get(..t.len() - s.len()).unwrap_or(t);
            break;
        }
    }
    t.trim()
}

/// The person a short text names, without what's bracketed after it; None for anything that
/// doesn't look like a name (a sentence, a button, a number, an address). "Doe, Jane" (as many
/// workplaces show names) is a name.
pub fn person_name(text: &str) -> Option<String> {
    let mut t = unwrapped(&plain(text)).to_string();
    // "Jane Doe (Guest) (You)": every bracket at the end goes.
    for _ in 0..3 {
        let (before, inner) = bracket(&t);
        if inner.is_none() {
            break;
        }
        t = before.to_string();
    }
    // "Jane Doe External unfamiliar", as Teams shows people from outside.
    let t = clean_person(&t);
    let t = t.trim().trim_end_matches(',').trim();
    let words: Vec<&str> = t.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > 5 || t.chars().count() < 2 || t.chars().count() > 60 {
        return None;
    }
    if t.chars().any(|c| c.is_ascii_digit() || matches!(c, '@' | ':' | '/' | '\\' | '?' | '!' | '#' | '|' | '"' | '“' | '”')) {
        return None;
    }
    // "Doe, Jane" is a name; "Jane, John, Bob" is a list.
    if t.matches(',').count() > 1 {
        return None;
    }
    if t.ends_with('.') && !(words.len() > 1 && words.last().is_some_and(|w| w.chars().count() <= 3)) {
        // A sentence ("Yes."), not "Jane Doe Jr."
        return None;
    }
    let first = words.first().and_then(|w| w.chars().next())?;
    if !first.is_alphabetic() || first.is_lowercase() {
        return None;
    }
    if words.iter().any(|w| !w.chars().next().is_some_and(char::is_alphabetic)) {
        return None;
    }
    let low = t.to_lowercase();
    if NOT_PEOPLE.contains(&low.as_str()) || STATUS.contains(&low.as_str()) || SPEAKING.contains(&low.as_str()) {
        return None;
    }
    // "Live Caption, Caption Settings": the app's words, whatever their shape.
    if low.split([' ', ',']).any(|w| APP_WORDS.contains(&w)) {
        return None;
    }
    Some(t.to_string())
}

/// Words no one's name has, that the app's controls do.
const APP_WORDS: &[&str] = &["caption", "captions", "subtitle", "subtitles", "settings", "feedback", "transcript", "transcription"];

/// Controls: never a caption, nor whose it is.
const CONTROLS: &[&str] = &[
    "Button",
    "MenuItem",
    "CheckBox",
    "SplitButton",
    "Hyperlink",
    "ToolTip",
    "RadioButton",
    "TabItem",
    "Menu",
    "MenuBar",
    "ComboBox",
    "Edit",
    "ToolBar",
    "Slider",
    "ScrollBar",
    "Thumb",
    "Separator",
    "ProgressBar",
    "Spinner",
    "TitleBar",
];

/// What one element's name says: the person, whether they're speaking, whether it's the owner,
/// and whether it describes a participant at all.
#[derive(Debug, Default, PartialEq, Eq)]
struct Said {
    person: String,
    speaking: bool,
    own: bool,
    /// Their microphone: Some(false) muted, Some(true) on, None not said.
    mic: Option<bool>,
}

/// Whether a mark says the microphone is off (Some(false)) or on (Some(true)).
fn mic_mark(p: &str) -> Option<bool> {
    match p {
        "muted" | "mic muted" | "mic off" | "microphone muted" | "microphone off" | "audio muted" | "audio off" => Some(false),
        "unmuted" | "mic unmuted" | "mic on" | "microphone on" | "audio unmuted" | "audio on" => Some(true),
        _ if p.starts_with("unmuted") => Some(true),
        _ if p.starts_with("muted") => Some(false),
        _ => None,
    }
}

/// What Teams says on a tile after the name that isn't about the person: "Has control of
/// production tools", "Has context menu", "Context menu is available", "Fit to frame".
fn tile_words(p: &str) -> bool {
    p.starts_with("has ") || p.starts_with("context menu") || p == "fit to frame" || p == "fill frame"
}

fn said(name: &str) -> Option<Said> {
    let name = plain(name);
    if name.is_empty() {
        return None;
    }
    let low = name.to_lowercase();
    // "Speaking: Jane Doe", "Active speaker: Jane Doe".
    for prefix in ["speaking:", "now speaking:", "active speaker:", "talking:"] {
        if let Some(rest) = low.strip_prefix(prefix) {
            let rest_at = name.len() - rest.len();
            let who = name.get(rest_at..).unwrap_or("");
            let who = who.split(',').next().unwrap_or("");
            return person_name(who).map(|person| Said { person, speaking: true, ..Said::default() });
        }
    }
    // "Jane Doe is speaking", "Jane Doe is talking".
    for suffix in [" is speaking", " is talking", " is currently speaking"] {
        if let Some(before) = low.strip_suffix(suffix) {
            let who = name.get(..before.len()).unwrap_or("");
            return person_name(who).map(|person| Said { person, speaking: true, ..Said::default() });
        }
    }
    // "Jane Doe, Speaking, Video on", "John Smith (Guest), Muted", and with the name as many
    // workplaces show it, "Doe, Jane, Organizer, Muted".
    let mut parts: Vec<&str> = name.split(',').map(str::trim).filter(|p| !p.is_empty()).take(16).collect();
    // The owner's own tile says so before the name: "Myself video, Jane Doe, Muted".
    let mut own_tile = false;
    while parts.first().is_some_and(|p| OWN_FIRST.contains(&p.to_lowercase().as_str())) {
        parts.remove(0);
        own_tile = true;
    }
    let is_mark = |p: &str| {
        let p = p.to_lowercase();
        let p = p.trim_end_matches('.');
        SPEAKING.contains(&p) || STATUS.contains(&p) || p.starts_with("muted") || p.starts_with("unmuted") || tile_words(p)
    };
    // The name is what comes before the first mark: one part, or "Last, First" (a family name of
    // capitalised words, "van" and the like aside; a first name of one or two words).
    let k = parts.iter().position(|p| is_mark(p)).unwrap_or(parts.len());
    let two_part_name = k == 2
        && parts.first().is_some_and(|p| {
            let words: Vec<&str> = p.split_whitespace().collect();
            words.len() <= 3
                && words.iter().any(|w| w.chars().next().is_some_and(char::is_uppercase))
                && words.iter().all(|w| w.chars().next().is_some_and(char::is_uppercase) || PARTICLES.contains(&w.to_lowercase().as_str()))
        })
        && parts.get(1).and_then(|p| person_name(p)).is_some_and(|p| p.split_whitespace().count() <= 2);
    let head = match k {
        1 => parts.first().map(|p| (*p).to_string())?,
        2 if two_part_name => parts.get(..2)?.join(", "),
        _ => return None,
    };
    let (core, mark) = bracket(&head);
    let mut s = Said { own: own_tile, ..Said::default() };
    let mut participant = own_tile;
    for m in mark.iter().map(String::as_str).chain(bracket(core).1.as_deref()) {
        participant |= STATUS.contains(&m) || m == "you";
        s.own |= m == "you" || m == "me";
    }
    for p in parts.iter().skip(k) {
        let p = p.to_lowercase();
        let p = p.trim_end_matches('.');
        if SPEAKING.contains(&p) {
            s.speaking = true;
            participant = true;
        } else if STATUS.contains(&p) || p.starts_with("muted") || p.starts_with("unmuted") {
            participant = true;
            s.own |= p == "you" || p == "me";
            if let Some(on) = mic_mark(p) {
                // On anywhere is on.
                s.mic = Some(on || s.mic == Some(true));
            }
        }
    }
    if !participant {
        return None;
    }
    s.person = person_name(&head)?;
    Some(s)
}

/// What an owner's own tile says before their name.
const OWN_FIRST: &[&str] = &["myself video", "myself", "my video", "your video", "self view", "self-view", "you", "me"];

/// The small words of family names ("van Beethoven"), not capitalised.
const PARTICLES: &[&str] = &["van", "von", "de", "der", "den", "da", "di", "du", "del", "della", "dos", "das", "la", "le", "bin", "al", "ter"];

/// Whether a short text is a time a caption or a message was shown at ("10:32 AM", "Just now").
fn time_like(text: &str) -> bool {
    let low = text.trim().to_lowercase();
    if matches!(low.as_str(), "now" | "just now" | "a moment ago") {
        return true;
    }
    low.chars().count() <= 12
        && low.chars().any(|c| c.is_ascii_digit())
        && low.chars().all(|c| c.is_ascii_digit() || matches!(c, ':' | '.' | ' ' | 'a' | 'p' | 'm'))
}

/// Whether an element is the captions' area (not a control for them): Some(true) when it's a
/// heading over the area rather than the area itself.
fn captions_area(kind: &str, low: &str) -> Option<bool> {
    if !(low.contains("caption") || low.contains("subtitle")) || low.chars().count() > 40 {
        return None;
    }
    if CONTROLS.contains(&kind) || kind == "Image" {
        return None;
    }
    // "Turn on live captions", "Captions are on", "Caption settings": about them, not them.
    const ABOUT: &[&str] = &["turn ", "show", "hide", "start", "stop", "setting", "language", "style", " on", " off", " are ", " is "];
    if ABOUT.iter().any(|w| low.contains(w)) {
        return None;
    }
    Some(matches!(kind, "Text" | "Header" | "HeaderItem"))
}

/// "Jane Doe: what she said", as some apps' captions are.
fn caption_line(text: &str) -> Option<(String, String)> {
    let t = plain(text);
    let (who, what) = t.split_once(": ")?;
    let what = what.trim();
    (!what.is_empty()).then_some(())?;
    Some((person_name(who)?, what.to_string()))
}

fn push_unique(list: &mut Vec<String>, name: &str) {
    if list.len() < 200 && !list.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        list.push(name.to_string());
    }
}

/// What the window's elements say about the people on the call.
pub fn read(elements: &[Element]) -> Seen {
    let mut seen = Seen::default();
    let mut in_captions: Option<u16> = None;
    let mut mic_on: Vec<String> = Vec::new();
    // A caption's author, waiting for the text after it.
    let mut author: Option<String> = None;
    for e in elements.iter().take(MAX_ELEMENTS) {
        if in_captions.is_some_and(|d| e.depth <= d) {
            in_captions = None;
            author = None;
        }
        let name = plain(&e.name);
        let low = name.to_lowercase();
        if in_captions.is_none()
            && let Some(heading) = captions_area(&e.kind, &low)
        {
            // The captions' area: what's inside it is captions, not tiles. A heading's area is
            // what's beside it, under its parent.
            in_captions = Some(if heading { e.depth.saturating_sub(1) } else { e.depth });
            continue;
        }
        if in_captions.is_some() {
            // The captions' own controls (their height, settings, feedback) aren't captions.
            if name.is_empty() || time_like(&name) || CONTROLS.contains(&e.kind.as_str()) {
                continue;
            }
            // An author, then what they said; or "Author: what they said" in one. The author's
            // name may come twice (their picture, then their name).
            if let Some(who) = author.take() {
                if person_name(&name).is_some_and(|n| n.eq_ignore_ascii_case(&who)) {
                    author = Some(who);
                } else {
                    seen.captions.push((who, name));
                }
            } else if let Some(c) = caption_line(&name) {
                seen.captions.push(c);
            } else if let Some(who) = person_name(&name) {
                author = Some(who);
            }
            continue;
        }
        if let Some(s) = said(&name) {
            push_unique(&mut seen.people, &s.person);
            if s.own {
                push_unique(&mut seen.own, &s.person);
            }
            if s.speaking {
                push_unique(&mut seen.speaking, &s.person);
            }
            match s.mic {
                Some(false) => push_unique(&mut seen.muted, &s.person),
                Some(true) => push_unique(&mut mic_on, &s.person),
                None => {}
            }
        }
    }
    seen.muted.retain(|m| !mic_on.iter().any(|n| n.eq_ignore_ascii_case(m)));
    // Only the newest captions matter.
    let drop = seen.captions.len().saturating_sub(20);
    seen.captions.drain(..drop);
    for (who, _) in seen.captions.clone() {
        push_unique(&mut seen.people, &who);
    }
    seen
}

/// A stretch of time someone was seen speaking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub name: String,
    pub from_ms: u64,
    pub to_ms: u64,
}

/// The moments people were seen speaking, made into stretches: one goes on while they're seen
/// again within `gap_ms`, and ends a little after they were last seen.
#[derive(Debug, Default)]
pub struct Timeline {
    open: BTreeMap<String, (u64, u64)>,
    closed: Vec<Stretch>,
}

impl Timeline {
    /// At `at_ms`, these were seen speaking; `poll_ms` is how often the window is looked at.
    pub fn observe(&mut self, at_ms: u64, speaking: &[String], poll_ms: u64) {
        for name in speaking.iter().take(50) {
            let e = self.open.entry(name.clone()).or_insert((at_ms, at_ms));
            e.1 = e.1.max(at_ms);
        }
        let gap = poll_ms.saturating_mul(3).max(1500);
        let ended: Vec<String> =
            self.open.iter().filter(|(n, (_, last))| !speaking.contains(n) && at_ms.saturating_sub(*last) > gap).map(|(n, _)| n.clone()).collect();
        for n in ended {
            if let Some((from, last)) = self.open.remove(&n) {
                self.closed.push(Stretch { name: n, from_ms: from, to_ms: last.saturating_add(poll_ms / 2) });
            }
        }
    }

    /// The stretches that ended since the last take.
    pub fn take(&mut self) -> Vec<Stretch> {
        std::mem::take(&mut self.closed)
    }

    /// The stretches still going on at `at_ms`, as they are so far.
    pub fn open(&self, at_ms: u64) -> Vec<Stretch> {
        self.open
            .iter()
            .map(|(n, (from, last))| Stretch { name: n.clone(), from_ms: *from, to_ms: (*last).max(at_ms.min(last.saturating_add(1000))) })
            .collect()
    }

    /// The call ended: everything still going on ends.
    pub fn end(&mut self, poll_ms: u64) -> Vec<Stretch> {
        for (n, (from, last)) in std::mem::take(&mut self.open) {
            self.closed.push(Stretch { name: n, from_ms: from, to_ms: last.saturating_add(poll_ms / 2) });
        }
        self.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(depth: u16, kind: &str, name: &str) -> Element {
        Element { depth, kind: kind.to_string(), name: name.to_string(), id: String::new() }
    }

    #[test]
    fn names_are_people_and_buttons_are_not() {
        assert_eq!(person_name("Jane Doe").as_deref(), Some("Jane Doe"));
        assert_eq!(person_name("  John   Smith (Guest) ").as_deref(), Some("John Smith"));
        assert_eq!(person_name("Ann O'Neil-Brown (External) (You)").as_deref(), Some("Ann O'Neil-Brown"));
        assert_eq!(person_name("Ludwig van Beethoven").as_deref(), Some("Ludwig van Beethoven"));
        assert_eq!(person_name("José Álvarez").as_deref(), Some("José Álvarez"));
        assert_eq!(person_name("山田 太郎").as_deref(), Some("山田 太郎"));
        for not in [
            "Mute",
            "Leave",
            "Live captions",
            "Share",
            "More actions",
            "Microsoft Teams",
            "jane@contoso.com",
            "Meeting 3",
            "Hi everyone, can you hear me?",
            "I think we should ship it on Monday and see what happens.",
            "",
            "x",
            "lowercase name",
            "10:32",
            "Yes.",
            "Okay.",
        ] {
            assert_eq!(person_name(not), None, "{not}");
        }
    }

    #[test]
    fn tiles_say_who_is_on_the_call_and_who_is_speaking() {
        let window = [
            el(0, "Window", "Meeting with Jane | Microsoft Teams"),
            el(3, "Button", "Mute"),
            el(5, "Group", "Jane Doe, Speaking, Video on"),
            el(5, "Group", "John Smith (Guest), Muted, Video off"),
            el(5, "Group", "William Daugherty (You), Unmuted"),
            el(6, "Text", "Ann Lee is speaking"),
            el(6, "Text", "Active speaker: Bob Ray"),
            el(6, "Button", "Share"),
            // A chat message that happens to mention a name isn't a tile.
            el(7, "Text", "Jane Doe, could you share the deck"),
        ];
        let s = read(&window);
        assert_eq!(s.speaking, vec!["Jane Doe", "Ann Lee", "Bob Ray"]);
        assert_eq!(s.people, vec!["Jane Doe", "John Smith", "William Daugherty", "Ann Lee", "Bob Ray"]);
        assert_eq!(s.own, vec!["William Daugherty"]);
        assert!(s.captions.is_empty());
    }

    #[test]
    fn captions_say_who_said_each_line() {
        let window = [
            el(0, "Window", "Zoom Meeting"),
            el(2, "Group", "Live Captions"),
            el(3, "ListItem", ""),
            el(4, "Text", "Jane Doe"),
            el(4, "Text", "So the numbers came in lower than we hoped"),
            el(3, "ListItem", ""),
            el(4, "Text", "John Smith: Did we include the refunds?"),
            el(2, "Button", "Leave"),
            el(2, "Text", "Jane Doe"),
        ];
        let s = read(&window);
        assert_eq!(
            s.captions,
            vec![
                ("Jane Doe".to_string(), "So the numbers came in lower than we hoped".to_string()),
                ("John Smith".to_string(), "Did we include the refunds?".to_string())
            ]
        );
        assert_eq!(s.people, vec!["Jane Doe", "John Smith"]);
        assert!(s.speaking.is_empty(), "captions alone don't say who's speaking now");
    }

    #[test]
    fn workplace_names_are_whole() {
        // "Last, First", as many workplaces' directories show names: not just "Doe".
        let window = [
            el(5, "Group", "Doe, Jane, Organizer, Speaking"),
            el(5, "Group", "Smith, John (Contoso), Muted, Video off"),
            el(5, "Group", "Daugherty, William (You), Unmuted"),
            el(5, "Group", "Lee, Ann, Muted"),
            // A message that starts with a name and has a status word in it isn't a tile.
            el(7, "Text", "Jane, John, can you hear me, muted"),
        ];
        let s = read(&window);
        assert_eq!(s.speaking, vec!["Doe, Jane"]);
        assert_eq!(s.people, vec!["Doe, Jane", "Smith, John", "Daugherty, William", "Lee, Ann"]);
        assert_eq!(s.own, vec!["Daugherty, William"]);
        assert_eq!(person_name("Jane, John, Bob"), None, "a list isn't a name");
    }

    #[test]
    fn the_owner_s_own_tile_is_the_owner() {
        // As Teams shows the owner's own video: never "Myself video, …" as someone on the call.
        let window = [
            el(5, "Group", "Myself video, William Daugherty, Muted"),
            el(5, "Group", "Myself video, William Daugherty"),
            el(5, "Group", "Ravi KMehta, Muted"),
            // A family name has capitalised words: "Screen share, Jane Doe" isn't "Last, First".
            el(5, "Group", "Screen share, Jane Doe, Muted"),
            el(5, "Group", "Van der Berg, Anna, Muted"),
        ];
        let s = read(&window);
        assert_eq!(s.people, vec!["William Daugherty", "Ravi KMehta", "Van der Berg, Anna"]);
        assert_eq!(s.own, vec!["William Daugherty"]);
    }

    #[test]
    fn a_one_to_one_call_with_its_chat_window_open() {
        // As Teams laid out a real call (names made up): the owner's own video a picture, the
        // other person in the strip beside shared content; and Teams' chat window, also open,
        // full of names that are nobody on this call.
        let window = [
            el(0, "Window", "Priya Raman | contoso.com | alex@contoso.com | Microsoft Teams"),
            el(16, "Text", "Elapsed time 01:03"),
            el(17, "Group", "Shared content view"),
            el(20, "Image", "Myself video, Alex Morgan, Unmuted, video is on, Fill frame, Has context menu"),
            el(20, "Menu", ""),
            el(23, "MenuItem", "Priya Raman, video is on, Context menu is available"),
            el(29, "Text", "Priya Raman"),
            el(0, "Window", "Chat | Priya Raman | contoso.com | alex@contoso.com | Microsoft Teams"),
            el(16, "Button", "Your profile, status In a call for alex@contoso.com in contoso.com "),
            el(17, "Image", "Profile picture of Alex Morgan."),
            el(18, "TreeItem", "Chat Sam Lee In a call"),
            el(22, "Text", "Sam Lee"),
            el(18, "TreeItem", "Chat Dana Fox External unfamiliar Has pinned messages Busy"),
            el(22, "Text", "Dana Fox"),
            el(18, "TreeItem", "Group chat Sam Lee, +8 Has external participants"),
            el(22, "Text", "Sam Lee, +8"),
            el(22, "Text", "Ana, Ben, Cal, +3"),
            el(26, "ListItem", "Priya Raman In a call"),
            el(29, "Text", "Priya Raman"),
            el(25, "Text", "ok by Priya Raman"),
            el(28, "Text", "Priya Raman"),
            el(26, "Text", "Wednesday, December 9, 2026 1:00 PM."),
            el(28, "Group", "Begin quote, Alex Morgan, 12/9/2026 3:35 PM, (having the box), End quote"),
            el(29, "Button", "Opens card for Alex Morgan"),
            el(30, "Button", "Alex Morgan"),
            el(25, "Text", "Priya Raman started recording."),
            el(
                25,
                "Text",
                "Recording has been saved to Priya Raman's OneDrive, Call with Priya Raman, Friday, December 11, 2026 11:19 AM - 11:24 AM, link to view recap",
            ),
            el(27, "Button", "1 Like reaction."),
        ];
        let s = read(&window);
        assert_eq!(s.people, vec!["Alex Morgan", "Priya Raman"]);
        assert_eq!(s.own, vec!["Alex Morgan"]);
        assert!(s.speaking.is_empty());
        assert!(s.captions.is_empty(), "{:?}", s.captions);
    }

    #[test]
    fn a_group_call_with_the_people_pane_open() {
        // As Teams laid out a real group call (names made up): tiles with no status, the
        // owner's own video, and the People pane listing everyone, the owner first.
        let window = [
            el(0, "Window", "Sam Lee, Dana Fox | contoso.com | alex@contoso.com | Microsoft Teams"),
            el(17, "Group", "Shared content view"),
            el(23, "MenuItem", "Sam Lee, Context menu is available"),
            el(31, "Text", "Sam Lee"),
            el(23, "MenuItem", "Dana Fox, Context menu is available"),
            el(31, "Text", "Dana Fox"),
            el(20, "Slider", "Resize top gallery"),
            el(21, "Image", "Myself video, Alex Morgan, Unmuted, Has context menu"),
            el(16, "Group", "Participants"),
            el(18, "Text", "Participants"),
            el(18, "Button", "Close participants pane"),
            el(19, "Edit", "Type a name"),
            el(18, "Tree", "Attendees"),
            el(20, "TreeItem", "Currently in this call, 3 total Mute all"),
            el(21, "Group", "Currently in this call, 3 total"),
            el(22, "Text", "Currently in this call (3)"),
            el(19, "TreeItem", "Alex Morgan, Organizer, Unmuted"),
            el(20, "Group", "Alex Morgan, Organizer, Unmuted"),
            el(21, "Text", "Alex Morgan"),
            el(21, "Text", "Organizer"),
            el(21, "Image", "Unmuted"),
            el(19, "TreeItem", "Sam Lee, Unmuted"),
            el(20, "Group", "Sam Lee, Unmuted"),
            el(21, "Text", "Sam Lee"),
            el(21, "Image", "Unmuted"),
            el(19, "TreeItem", "Dana Fox, Unmuted"),
            el(20, "Group", "Dana Fox, Unmuted"),
            el(21, "Text", "Dana Fox"),
            el(21, "Image", "Unmuted"),
            // The chat beside it: first names, and a message naming everyone.
            el(0, "Window", "Chat | Sam Lee, Dana Fox +1 | contoso.com | alex@contoso.com | Microsoft Teams"),
            el(26, "ListItem", "Sam In a call"),
            el(29, "Text", "Sam"),
            el(26, "Text", ","),
            el(19, "Button", "Add people and agents, 3 participants"),
            el(21, "Text", "Alex Morgan added Dana Fox and Sam Lee to the chat."),
            el(24, "Button", "Dana Fox"),
            el(22, "Text", "10:39 AM - You started a Meeting."),
            el(24, "Text", "You started a meeting."),
        ];
        let s = read(&window);
        assert_eq!(s.people, vec!["Alex Morgan", "Sam Lee", "Dana Fox"]);
        assert_eq!(s.own, vec!["Alex Morgan"]);
        assert!(s.speaking.is_empty());
        assert!(s.captions.is_empty(), "{:?}", s.captions);
    }

    #[test]
    fn a_big_call_says_who_is_muted() {
        // As Teams laid out a real stand-up (names made up): the owner's own video a menu item
        // that says they run the meeting, and everyone muted but the one talking.
        let window = [
            el(0, "Window", "Platform Dev Scrum | contoso.com | alex@contoso.com | Microsoft Teams"),
            el(16, "Text", "Elapsed time 02:23"),
            el(17, "Button", "Mute mic"),
            el(17, "Group", "Shared content view"),
            el(23, "MenuItem", "Myself video, Alex Morgan, Has control of production tools, Unmuted, video is on, Fit to frame, Has context menu"),
            el(29, "Text", "Alex Morgan"),
            el(22, "MenuItem", "Sam Lee, video is on, muted, Context menu is available"),
            el(28, "Text", "Sam Lee"),
            el(22, "MenuItem", "Dana Fox, video is on, Context menu is available"),
            el(28, "Text", "Dana Fox"),
            el(22, "MenuItem", "Priya Raman, video is on, Has control of production tools, muted, Context menu is available"),
            el(28, "Text", "Priya Raman"),
            el(28, "Button", "More options"),
        ];
        let s = read(&window);
        assert_eq!(s.people, vec!["Alex Morgan", "Sam Lee", "Dana Fox", "Priya Raman"]);
        assert_eq!(s.own, vec!["Alex Morgan"]);
        assert_eq!(s.muted, vec!["Sam Lee", "Priya Raman"]);
        assert!(s.speaking.is_empty());
        // Muted on a tile but unmuted in the People pane: not muted.
        let both = [el(22, "MenuItem", "Sam Lee, video is on, muted"), el(19, "TreeItem", "Sam Lee, Unmuted")];
        assert!(read(&both).muted.is_empty());
    }

    #[test]
    fn teams_live_captions_and_their_controls() {
        // As Teams laid out its live captions on a real call (names made up): the captions'
        // height, feedback and settings are controls, never people or what was said.
        let window = [
            el(0, "Window", "Priya Raman | contoso.com | alex@contoso.com | Microsoft Teams"),
            el(17, "Image", "Transcription started by Alex Morgan."),
            el(17, "Button", "Captions"),
            el(19, "Text", "Transcription has started"),
            el(19, "Button", "Transcription has started Started by You. Let everyone know they're being included. Link Privacy policy . Close"),
            el(20, "Text", "Started by You. Let everyone know they're being included. "),
            el(20, "Image", "Myself video, Alex Morgan, Unmuted, video is on, Fill frame, Has context menu"),
            el(23, "MenuItem", "Priya Raman, video is on, Context menu is available"),
            el(29, "Text", "Priya Raman"),
            el(16, "Group", "Live Captions"),
            el(17, "Slider", "Caption window height"),
            el(17, "Group", ""),
            el(18, "Group", ""),
            el(19, "Group", ""),
            el(20, "Group", ""),
            el(20, "Group", ""),
            el(21, "Text", "Alex Morgan"),
            el(21, "Text", "Give me one second."),
            el(20, "Group", ""),
            el(20, "Group", ""),
            el(21, "Text", "Priya Raman"),
            el(21, "Text", "Sounds good, try the settings."),
            el(17, "Group", ""),
            el(18, "Group", ""),
            el(19, "Button", "Give live captions feedback Thumb up"),
            el(19, "Button", "Live Caption, Caption Settings"),
            el(19, "Button", "Live Caption, Open captions in new window"),
            el(18, "Button", "Hide live captions"),
            el(16, "Group", ""),
            el(22, "MenuItem", "Transcribing"),
        ];
        let s = read(&window);
        assert_eq!(
            s.captions,
            vec![
                ("Alex Morgan".to_string(), "Give me one second.".to_string()),
                ("Priya Raman".to_string(), "Sounds good, try the settings.".to_string())
            ]
        );
        assert_eq!(s.people, vec!["Alex Morgan", "Priya Raman"]);
        assert_eq!(s.own, vec!["Alex Morgan"]);
        assert_eq!(person_name("Live Caption, Caption Settings"), None);
        assert_eq!(person_name("Caption window height"), None);
    }

    #[test]
    fn people_from_outside_are_named_without_what_teams_says_of_them() {
        // As Teams laid out a real call with someone from outside (names made up): the words come
        // straight after the name, and were taken for part of it.
        let window = [
            el(0, "Window", "Jane Doe | contoso.com | alex@contoso.com | Microsoft Teams"),
            el(20, "Image", "Myself video, Alex Morgan, Unmuted, video is on, Fill frame, Has context menu"),
            el(23, "MenuItem", "Jane Doe External unfamiliar, video is on, muted, Context menu is available"),
            el(19, "TreeItem", "Jane Doe External unfamiliar, Muted"),
            el(19, "TreeItem", "Lee, Ann External, Unmuted"),
        ];
        let s = read(&window);
        assert_eq!(s.people, vec!["Alex Morgan", "Jane Doe", "Lee, Ann"]);
        assert_eq!(s.muted, vec!["Jane Doe"]);
        assert_eq!(person_name("External"), None);
    }

    #[test]
    fn pictures_name_their_person() {
        assert_eq!(person_name("Profile picture of Jane Doe").as_deref(), Some("Jane Doe"));
        assert_eq!(person_name("Jane Doe's video").as_deref(), Some("Jane Doe"));
        assert_eq!(person_name("Avatar of Doe, Jane").as_deref(), Some("Doe, Jane"));
    }

    #[test]
    fn captions_keep_their_authors_in_step() {
        // Each caption: the author's picture, their name again, the time, what they said; short
        // replies that look like names ("Sounds good") are what was said, not people.
        let window = [
            el(0, "Window", "Weekly sync | Microsoft Teams"),
            el(2, "Button", "Turn on live captions"),
            el(2, "Text", "Captions are on"),
            el(3, "Group", "Jane Doe, Muted"),
            el(2, "Group", "Live captions"),
            el(3, "ListItem", ""),
            el(4, "Image", "Profile picture of Jane Doe"),
            el(4, "Text", "Jane Doe"),
            el(4, "Text", "10:32 AM"),
            el(4, "Text", "Sounds good"),
            el(3, "ListItem", ""),
            el(4, "Image", "Smith, John"),
            el(4, "Text", "Smith, John"),
            el(4, "Text", "Let's ship it on Monday"),
            el(2, "Button", "Leave"),
        ];
        let s = read(&window);
        assert_eq!(
            s.captions,
            vec![("Jane Doe".to_string(), "Sounds good".to_string()), ("Smith, John".to_string(), "Let's ship it on Monday".to_string())]
        );
        assert_eq!(s.people, vec!["Jane Doe", "Smith, John"], "the tile outside the captions is still read");
        // A heading over the captions marks what's beside it.
        let headed = [el(2, "Group", ""), el(3, "Text", "Live Captions"), el(3, "Text", "Ann Lee"), el(3, "Text", "Hello all"), el(2, "Group", "")];
        assert_eq!(read(&headed).captions, vec![("Ann Lee".to_string(), "Hello all".to_string())]);
    }

    #[test]
    fn junk_is_safe() {
        let long = "A".repeat(100_000);
        let window = vec![el(0, "Window", &long); 20_000];
        let s = read(&window);
        assert!(s.people.is_empty());
        assert_eq!(read(&[]), Seen::default());
        assert_eq!(person_name("\u{0}\u{1}"), None);
        assert_eq!(said("(Guest)"), None);
        assert_eq!(said(", , ,"), None);
    }

    #[test]
    fn moments_become_stretches() {
        let mut t = Timeline::default();
        let jane = vec!["Jane Doe".to_string()];
        t.observe(10_000, &jane, 500);
        t.observe(10_500, &jane, 500);
        t.observe(11_000, &jane, 500);
        // Missed once (a slow look): still the same stretch.
        t.observe(12_000, &jane, 500);
        assert!(t.take().is_empty());
        assert_eq!(t.open(12_200), vec![Stretch { name: "Jane Doe".into(), from_ms: 10_000, to_ms: 12_200 }]);
        // Quiet for a while: it ended a little after she was last seen.
        t.observe(12_500, &[], 500);
        t.observe(14_000, &[], 500);
        assert_eq!(t.take(), vec![Stretch { name: "Jane Doe".into(), from_ms: 10_000, to_ms: 12_250 }]);
        t.observe(20_000, &jane, 500);
        assert_eq!(t.end(500), vec![Stretch { name: "Jane Doe".into(), from_ms: 20_000, to_ms: 20_250 }]);
        assert!(t.open(30_000).is_empty());
    }
}
