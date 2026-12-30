//! A call: its title and who was on it (each can be named, or put right, from who the meeting app
//! showed), its sound (play, skip, speed, an overview of each side along the call), and its pages:
//! the summary, the tasks, the topics, who spoke when (`recap`), the transcript with a waveform to
//! zoom into and play from the exact moment, and questions about it (`ask`). The line being played
//! is marked and kept in view. During a call, lines appear a few seconds after they're said.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{Align, Color32, Key, Label, Margin, RichText, Sense, TextEdit, vec2};
use recallcraft_audio::playback::{Mix, Player};
use recallcraft_desktop::settings as prefs;
use recallcraft_engine::who;
use recallcraft_model::people::{is_own, same_person};
use recallcraft_model::settings::SPEEDS;
use recallcraft_model::{Answer, Call, Digest, Line, Settings, Speaker, Stream, TranscriptFormat, time};
use recallcraft_store::calls::CallStore;
use recallcraft_store::ring::{RingReader, SILENT_DB};

use super::helper::Helper;
use super::recap::{self, Clicked, Person};
use super::waveform::{self, Labels, Span, Wave};
use super::{Action, ask, style};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Summary,
    Tasks,
    Topics,
    People,
    Transcript,
    Ask,
}

/// Someone being named.
struct Naming {
    /// The name they're shown with.
    from: String,
    me: bool,
    /// They have no name yet ("Speaker 2").
    unnamed: bool,
    /// Only this line is theirs.
    line: Option<Line>,
    text: String,
    /// Just opened: the field takes the keyboard.
    fresh: bool,
}

pub struct CallView {
    pub call: Call,
    pub lines: Vec<Line>,
    pub people: Vec<Person>,
    /// Which of `people` said each line.
    who: Vec<usize>,
    pub digest: Option<Digest>,
    answers: Vec<Answer>,
    question: String,
    pub tab: Tab,
    stamp: Vec<(u64, u128)>,
    /// The owner's name the lines were named with.
    your_name: String,
    checked: Instant,
    naming: Option<Naming>,
    title: Option<String>,
    activity: Vec<(f32, f32)>,
    activity_for: (u64, u64, usize),
    activity_at: Option<Instant>,
    scrolled_to: Option<usize>,
    mix: Mix,
    wave: Wave,
}

/// What the page works with.
pub struct With<'a> {
    pub player: Option<&'a Player>,
    pub settings: &'a mut Settings,
    pub calls: &'a CallStore,
    pub reader: &'a mut RingReader,
    pub settings_dir: &'a Path,
    pub helper: &'a Helper,
    /// The call the service is summarizing (empty: none).
    pub summarizing: &'a str,
}

/// Where the sound is.
struct Playing {
    start: u64,
    end: u64,
    live: bool,
    /// The moment of this call that's playing, or paused at.
    pos: Option<u64>,
    playing: bool,
}

impl CallView {
    pub fn open(calls: &CallStore, id: &str, s: &Settings) -> Option<CallView> {
        let call = calls.load(id)?;
        let tab = if call.is_live() || !s.assistant { Tab::Transcript } else { Tab::Summary };
        let mut v = CallView {
            call,
            lines: Vec::new(),
            people: Vec::new(),
            who: Vec::new(),
            digest: None,
            answers: Vec::new(),
            question: String::new(),
            tab,
            stamp: Vec::new(),
            your_name: String::new(),
            checked: Instant::now(),
            naming: None,
            title: None,
            activity: Vec::new(),
            activity_for: (0, 0, 0),
            activity_at: None,
            scrolled_to: None,
            mix: Mix::default(),
            wave: Wave::default(),
        };
        v.read(calls, &s.your_name);
        Some(v)
    }

    /// Reads the call as it is on disk now.
    fn read(&mut self, calls: &CallStore, your_name: &str) {
        self.stamp = calls.stamp(&self.call.id);
        self.your_name = your_name.to_string();
        // (Being deleted: what's shown stays until the page changes.)
        let Some((call, lines)) = who::open(calls, &self.call.id, your_name) else { return };
        (self.call, self.lines) = (call, lines);
        (self.people, self.who) = recap::people(&self.call, &self.lines, your_name);
        self.digest = calls.digest(&self.call).filter(|d| !d.is_empty());
        self.answers = calls.answers(Some(&self.call.id));
    }

    /// What was written since (lines heard, the title found, the call ended, its summary).
    pub fn refresh(&mut self, calls: &CallStore, your_name: &str, now: bool) {
        if now || self.checked.elapsed() >= Duration::from_millis(700) || self.your_name != your_name {
            self.checked = Instant::now();
            if self.your_name != your_name || calls.stamp(&self.call.id) != self.stamp {
                self.read(calls, your_name);
            }
        }
    }

    /// The owner's change to the call, made to it as it is on disk now: the service may have
    /// changed it meanwhile.
    fn change(&mut self, calls: &CallStore, f: impl FnOnce(&mut Call)) -> Option<Action> {
        let r = calls.update(&self.call.id, f);
        let your_name = self.your_name.clone();
        self.read(calls, &your_name);
        r.err().map(|e| Action::Note(format!("Couldn't save: {e}")))
    }

    fn person(&self, line: usize) -> Option<&Person> {
        self.people.get(*self.who.get(line)?)
    }

    fn name_of(&self, line: usize) -> &str {
        self.person(line).map_or("", |p| p.name.as_str())
    }

    /// Whether a name is only what a voice is called until it has one ("Speaker 2").
    fn is_unnamed(&self, name: &str) -> bool {
        self.lines.iter().any(|l| !l.speaker.is_me() && l.speaker.default_name("") == name)
    }

    fn start_naming(&mut self, person: usize) {
        let Some(p) = self.people.get(person) else { return };
        let unnamed = !p.me && self.is_unnamed(&p.name);
        let text = if unnamed { String::new() } else { p.name.clone() };
        self.naming = Some(Naming { from: p.name.clone(), me: p.me, unnamed, line: None, text, fresh: true });
    }

    /// Everyone someone could be: who the meeting app showed, and who's been named.
    fn candidates(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let named = self.people.iter().filter(|p| !p.me && !self.is_unnamed(&p.name)).map(|p| &p.name);
        for n in named.chain(&self.call.people) {
            if !out.iter().any(|o| same_person(o, n)) && !is_own(n, &self.your_name, &self.call.own) && out.len() < 40 {
                out.push(n.clone());
            }
        }
        out
    }

    /// Plays from a moment, the waveform with it.
    pub fn hear(&mut self, at_ms: u64) -> Action {
        self.wave.center_on(at_ms);
        self.wave.follow = true;
        play_from(&self.call, at_ms)
    }
}

fn play_from(call: &Call, at_ms: u64) -> Action {
    Action::Play { at_ms, end_ms: call.ended_ms, live: call.is_live() }
}

fn level_height(db: f32) -> f32 {
    if db <= SILENT_DB + 1.0 {
        return 0.0;
    }
    ((db + 65.0) / 55.0).clamp(0.04, 1.0)
}

/// The app's name, for sentences.
fn app_name(call: &Call) -> &str {
    if call.app.trim().is_empty() { "the app" } else { call.app.trim() }
}

pub fn show(ui: &mut egui::Ui, v: &mut CallView, w: &mut With) -> Vec<Action> {
    let mut out = Vec::new();
    let now = time::now_ms();
    let (start, end) = (v.call.started_ms, v.call.end_or(now));
    let pos = w.player.map(|p| p.position_us() / 1000).filter(|p| (start.saturating_sub(1000)..=end.saturating_add(5000)).contains(p));
    let at = Playing { start, end, live: v.call.is_live(), pos, playing: pos.is_some() && w.player.is_some_and(Player::is_playing) };
    header(ui, v, w, &at, now, &mut out);
    people_row(ui, v, w, &mut out);
    ui.add_space(4.0);
    controls(ui, v, w, &at, now, &mut out);
    overview(ui, v, w, &at);
    ui.add_space(4.0);

    ui.horizontal_wrapped(|ui| {
        let open = v.digest.as_ref().map_or(0, |d| d.tasks.iter().filter(|t| !t.done).count());
        let tasks = if open > 0 { format!("Tasks ({open})") } else { "Tasks".to_string() };
        for (t, label) in [
            (Tab::Summary, "Summary"),
            (Tab::Tasks, tasks.as_str()),
            (Tab::Topics, "Topics"),
            (Tab::People, "Who spoke"),
            (Tab::Transcript, "Transcript"),
            (Tab::Ask, "Ask"),
        ] {
            ui.selectable_value(&mut v.tab, t, RichText::new(label).size(14.5));
        }
    });
    ui.separator();
    if v.tab == Tab::Transcript {
        transcript(ui, v, w, &at, &mut out);
        return out;
    }
    if v.tab == Tab::Ask {
        if !w.settings.assistant {
            ui.label("Summaries and answers are off in Settings.");
            return out;
        }
        let name = |_: &str, ms: u64| Some(time::clock(ms.saturating_sub(start)));
        let suggestions: &[&str] = if at.live {
            &["What did I miss in the last ten minutes?", "What was decided so far?", "What did I say I'd do?"]
        } else {
            &["What did I say I'd do?", "What was decided?", "What's still open?"]
        };
        let mut a = ask::Asking {
            call: Some(&v.call.id),
            answers: &v.answers,
            question: &mut v.question,
            hint: "Ask about this call…",
            suggestions,
            name: &name,
        };
        out.extend(ask::show(ui, &mut a, w.helper));
        return out;
    }
    let by_service = w.summarizing == v.call.id;
    let clicked = egui::ScrollArea::vertical()
        .id_salt(("recap", v.call.id.as_str(), v.tab as u8))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            style::reading(ui);
            match v.tab {
                Tab::Tasks => recap::tasks(ui, v, w.settings, w.helper, by_service),
                Tab::Topics => recap::topics(ui, v, w.settings, w.helper, by_service),
                Tab::People => recap::who_spoke(ui, v, w.settings, at.pos, end),
                _ => recap::summary(ui, v, w.settings, w.helper, by_service),
            }
        })
        .inner;
    let Clicked { hear, ticked, rename, out: more } = clicked;
    out.extend(more);
    if let Some(t) = hear {
        out.push(v.hear(t));
    }
    if let Some(i) = rename {
        v.start_naming(i);
    }
    if let Some(t) = ticked {
        if let Err(e) = ask::tick(w.calls, &v.call, &t) {
            out.push(Action::Note(format!("Couldn't save: {e}")));
        }
        let your_name = v.your_name.clone();
        v.read(w.calls, &your_name);
    }
    out
}

/// The title, and what can be done with the call.
fn header(ui: &mut egui::Ui, v: &mut CallView, w: &mut With, at: &Playing, now: u64, out: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        if let Some(t) = v.title.as_mut() {
            let r = ui.add(TextEdit::singleline(t).desired_width(420.0).font(egui::TextStyle::Heading));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if ui.button("Save").clicked() || enter {
                let title = t.trim().to_string();
                v.title = None;
                out.extend(v.change(w.calls, |c| {
                    c.titled_by_owner = !title.is_empty();
                    c.title = title;
                }));
            } else if ui.button("Cancel").clicked() {
                v.title = None;
            }
        } else {
            let r = ui
                .add(Label::new(RichText::new(v.call.display_title()).size(21.0).strong()).sense(Sense::click()))
                .on_hover_text("Double-click to rename it");
            if r.double_clicked() {
                v.title = Some(v.call.display_title());
            }
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if ui.button("🗑").on_hover_text("Delete this call").clicked() {
                out.push(Action::DeleteCall(v.call.id.clone()));
            }
            if ui.button("Export…").clicked() {
                out.push(Action::Export { call: v.call.clone(), lines: v.lines.clone(), from_ms: at.start, to_ms: at.end });
            }
            if ui.button("Copy text").on_hover_text("Copy the transcript").clicked() {
                let text = recallcraft_store::transcript::render(TranscriptFormat::Text, &v.call, &v.lines, &w.settings.your_name);
                ui.ctx().copy_text(text);
                out.push(Action::Note("The transcript is copied".to_string()));
            }
            let keep = v.call.keep;
            if ui.selectable_label(keep, "📌 Keep").on_hover_text("Kept until you delete it, however long the settings keep calls").clicked() {
                out.extend(v.change(w.calls, |c| c.keep = !keep));
            }
        });
    });
    ui.horizontal(|ui| {
        let when = format!("{} {}", time::day_heading(at.start, now), time::local_time(at.start));
        let len = time::duration_words(at.end.saturating_sub(at.start));
        ui.label(RichText::new(format!("{} · {when} · {len}", v.call.app)).weak());
        if at.live {
            ui.label(RichText::new("● Live").color(style::RED).strong());
        }
    });
}

/// Who was on it, and naming one of them.
fn people_row(ui: &mut egui::Ui, v: &mut CallView, w: &mut With, out: &mut Vec<Action>) {
    let dark = ui.visuals().dark_mode;
    let mut name: Option<usize> = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("People").weak());
        for (i, p) in v.people.iter().enumerate() {
            let tip = if p.me {
                "You (the microphone). Click to change your name"
            } else if v.is_unnamed(&p.name) {
                "One of the others, told apart by voice. Click to name them; RecallCraft knows the voice again next time"
            } else {
                "Click if this is someone else; RecallCraft knows the voice again next time"
            };
            if ui.button(RichText::new(&p.name).color(p.color(dark))).on_hover_text(tip).clicked() {
                name = Some(i);
            }
        }
    });
    if let Some(i) = name {
        v.start_naming(i);
    }
    if !v.call.people.is_empty() {
        let shown: Vec<&str> = v.call.people.iter().take(30).map(String::as_str).collect();
        let more = v.call.people.len().saturating_sub(shown.len());
        let list = if more > 0 { format!("{} and {more} more", shown.join(" · ")) } else { shown.join(" · ") };
        ui.label(RichText::new(format!("In the meeting, as {} showed it: {list}", app_name(&v.call))).small().weak());
    }
    let candidates = if v.naming.is_some() { v.candidates() } else { Vec::new() };
    let Some(n) = v.naming.as_mut() else { return };
    let mut close = false;
    let mut chosen: Option<String> = None;
    ui.horizontal(|ui| {
        ui.label(match (&n.line, n.unnamed || n.me) {
            (Some(_), _) => "Who said this line:".to_string(),
            (None, true) => format!("Name for {}:", n.from),
            (None, false) => format!("{} is really:", n.from),
        });
        let r = ui.add(TextEdit::singleline(&mut n.text).desired_width(220.0).hint_text("Their name"));
        if std::mem::take(&mut n.fresh) {
            r.request_focus();
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if ui.button("Save").clicked() || enter {
            chosen = Some(n.text.trim().to_string());
        }
        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
    });
    // Who it could be, to pick from with a click.
    if !n.me && !candidates.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("On this call:").small().weak());
            for p in candidates.iter().filter(|p| **p != n.from) {
                if ui.small_button(p).clicked() {
                    chosen = Some(p.clone());
                }
            }
        });
    }
    if let Some(name) = chosen {
        let n = v.naming.take();
        if let Some(n) = n.filter(|n| !name.is_empty() || n.me) {
            if n.me {
                *w.settings = prefs::update(|x| x.your_name = name.clone());
            } else if let Some(l) = n.line {
                said_by(w.calls, &v.call.id, &w.settings.your_name, &l, &name);
            } else if let Err(e) = who::rename(w.calls, w.settings_dir, &v.call.id, &n.from, &name, &w.settings.your_name) {
                out.push(Action::Note(format!("Couldn't save: {e}")));
            }
            v.read(w.calls, &w.settings.your_name);
        }
    } else if close {
        v.naming = None;
    }
}

/// The owner says who said one line (an empty name takes it back); the others like it follow.
fn said_by(calls: &CallStore, id: &str, your_name: &str, l: &Line, name: &str) {
    who::settle(calls, id, your_name, &[], |c| c.name_line(l, name));
}

/// Play, skip, speed, and which side to hear.
fn controls(ui: &mut egui::Ui, v: &mut CallView, w: &mut With, p: &Playing, now: u64, out: &mut Vec<Action>) {
    let (start, end) = (p.start, p.end);
    let at = p.pos.unwrap_or(start).clamp(start, end);
    let settings = &*w.settings;
    ui.horizontal(|ui| {
        if ui.button("⏪ 15 s").clicked() {
            out.push(if p.pos.is_some() { Action::Seek(at.saturating_sub(15_000).max(start)) } else { play_from(&v.call, start) });
        }
        if ui.button(if p.playing { "⏸ Pause" } else { "▶ Play" }).clicked() {
            out.push(if p.pos.is_some() { Action::Toggle } else { play_from(&v.call, start) });
        }
        if w.player.is_some() && ui.button("⏹ Stop").on_hover_text("Stop listening").clicked() {
            out.push(Action::Stop);
        }
        if ui.button("15 s ⏩").clicked() {
            out.push(if p.pos.is_some() { Action::Seek((at + 15_000).min(end)) } else { play_from(&v.call, start) });
        }
        ui.label(RichText::new(format!("{} / {}", time::clock(at - start), time::clock(end - start))).monospace());
        let mut speed = settings.playback_speed;
        egui::ComboBox::from_id_salt("speed").width(70.0).selected_text(format!("{speed}×")).show_ui(ui, |ui| {
            for s in SPEEDS {
                ui.selectable_value(&mut speed, s, format!("{s}×"));
            }
        });
        if (speed - settings.playback_speed).abs() > f32::EPSILON {
            out.push(Action::Speed(speed));
        }
        let mut mix = v.mix;
        let mut me_on = mix.mic > 0.0;
        let mut them_on = mix.system > 0.0;
        ui.checkbox(&mut me_on, v.call.speaker_name(Speaker::Me, &settings.your_name)).on_hover_text("Hear your side");
        ui.checkbox(&mut them_on, "Them").on_hover_text("Hear the others");
        mix.mic = if me_on { 1.0 } else { 0.0 };
        mix.system = if them_on { 1.0 } else { 0.0 };
        if mix != v.mix {
            v.mix = mix;
            out.push(Action::Mix(mix));
        }
        if p.live
            && ui
                .button("⏪ Catch up")
                .on_hover_text(format!("Play the last {} seconds again, faster; it stops when it's caught up", settings.replay_seconds))
                .clicked()
        {
            out.push(Action::Speed(settings.replay_speed.max(settings.playback_speed)));
            out.push(Action::Play { at_ms: now.saturating_sub(u64::from(settings.replay_seconds) * 1000), end_ms: None, live: true });
        }
    });
}

/// Activity along the whole call, you above the line, them below: the waveform's part of it is
/// marked; click or drag to look there.
fn overview(ui: &mut egui::Ui, v: &mut CallView, w: &mut With, p: &Playing) {
    let dark = ui.visuals().dark_mode;
    let (start, end, live) = (p.start, p.end, p.live);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click_and_drag());
    let buckets = (rect.width() / 3.0).clamp(40.0, 600.0) as usize;
    let fresh = v.activity_at.is_some_and(|t| t.elapsed() < Duration::from_secs(if live { 3 } else { 600 }));
    if !fresh || v.activity_for != (start, if live { 0 } else { end }, buckets) {
        let (a, b) = (start * 1000, end.max(start + 1000) * 1000);
        let step = ((b - a) / buckets as u64).max(20_000);
        let mic = w.reader.levels(Stream::Mic, a, b, step);
        let sys = w.reader.levels(Stream::System, a, b, step);
        v.activity = mic.into_iter().zip(sys).collect();
        v.activity_for = (start, if live { 0 } else { end }, buckets);
        v.activity_at = Some(Instant::now());
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, ui.visuals().extreme_bg_color);
    let mid = rect.center().y;
    let n = v.activity.len().max(1) as f32;
    let width = rect.width() / n;
    for (i, (m, s)) in v.activity.iter().enumerate() {
        let x = rect.left() + i as f32 * width;
        let (hm, hs) = (level_height(*m) * (rect.height() / 2.0 - 3.0), level_height(*s) * (rect.height() / 2.0 - 3.0));
        if hm > 0.0 {
            let bar = egui::Rect::from_min_max(egui::pos2(x, mid - hm), egui::pos2(x + (width - 1.0).max(1.0), mid));
            painter.rect_filled(bar, 1.0, style::me(dark));
        }
        if hs > 0.0 {
            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(x, mid), egui::pos2(x + (width - 1.0).max(1.0), mid + hs)), 1.0, style::TEAL);
        }
    }
    let span = end.saturating_sub(start).max(1) as f32;
    let x_of = |t: u64| rect.left() + (t.clamp(start, end) - start) as f32 / span * rect.width();
    if let Some((a, b)) = v.wave.visible().filter(|_| v.tab == Tab::Transcript) {
        let shown = egui::Rect::from_min_max(egui::pos2(x_of(a), rect.top()), egui::pos2(x_of(b).max(x_of(a) + 3.0), rect.bottom()));
        painter.rect_filled(shown, 4.0, ui.visuals().selection.bg_fill.gamma_multiply(0.25));
        painter.rect_stroke(shown, 4.0, egui::Stroke::new(1.5, ui.visuals().selection.stroke.color), egui::StrokeKind::Inside);
    }
    if let Some(at) = p.pos {
        let px = x_of(at);
        painter.line_segment([egui::pos2(px, rect.top()), egui::pos2(px, rect.bottom())], egui::Stroke::new(2.0, ui.visuals().strong_text_color()));
    }
    let to_time = |x: f32| start + (((x - rect.left()) / rect.width()).clamp(0.0, 1.0) * span) as u64;
    if let Some(p) = resp.hover_pos() {
        resp.clone().on_hover_text_at_pointer(format!("{} · click to look here in the waveform", time::clock(to_time(p.x) - start)));
    }
    if (resp.clicked() || resp.dragged())
        && let Some(p) = resp.interact_pointer_pos()
    {
        v.wave.center_on(to_time(p.x));
        v.tab = Tab::Transcript;
    }
}

/// The waveform, and what was said.
fn transcript(ui: &mut egui::Ui, v: &mut CallView, w: &mut With, p: &Playing, out: &mut Vec<Action>) {
    let dark = ui.visuals().dark_mode;
    let (start, end) = (p.start, p.end);
    // The waveform: zoom in on the part that matters, then click exactly where to listen.
    let you = v.call.speaker_name(Speaker::Me, &w.settings.your_name);
    let spans: Vec<Span> = v
        .lines
        .iter()
        .enumerate()
        .map(|(i, l)| Span {
            from_ms: l.start_ms,
            to_ms: l.end_ms.max(l.start_ms + 300),
            color: v.person(i).map_or(style::TEAL, |p| p.color(dark)).gamma_multiply(0.85),
            label: format!("{}: {}", v.name_of(i), recallcraft_model::call::clip(&l.text, 160)),
        })
        .collect();
    let shown = waveform::Shown {
        bounds: (start, end.max(start + 1000)),
        live: p.live,
        at: p.pos.map(|p| p.clamp(start, end)),
        playing: p.playing,
        spans: &spans,
        labels: Labels::Since(start),
        you: &you,
        them: "Them",
    };
    if let Some(t) = waveform::show(ui, &mut v.wave, w.reader, &shown) {
        out.push(if p.playing { Action::Seek(t) } else { play_from(&v.call, t) });
    }
    ui.add_space(6.0);

    let current = p.pos.and_then(|at| v.lines.iter().rposition(|l| l.start_ms <= at));
    let mut name: Option<usize> = None;
    // A line said by someone else: its place, and who (None: to be typed).
    let mut said: Option<(usize, Option<String>)> = None;
    let mut hear: Option<u64> = None;
    let mut focus: Option<(u64, u64)> = None;
    let mut scrolled_to = v.scrolled_to;
    egui::ScrollArea::vertical().id_salt(("transcript", v.call.id.as_str())).auto_shrink([false, false]).stick_to_bottom(p.live && !p.playing).show(
        ui,
        |ui| {
            if v.lines.is_empty() {
                let why = if !w.settings.transcribe_calls {
                    "Writing down calls is off in Settings."
                } else if p.live {
                    "Listening… what's said shows up here a few seconds after it's said."
                } else {
                    "Nothing was written down for this call."
                };
                ui.label(RichText::new(why).weak());
            }
            let mut last: Option<usize> = None;
            let mut last_end = 0u64;
            for (i, l) in v.lines.iter().enumerate() {
                let who = v.who.get(i).copied();
                if last != who || l.start_ms > last_end + 30_000 {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let color = v.person(i).map_or(style::TEAL, |p| p.color(dark));
                        let r = ui.add(Label::new(RichText::new(v.name_of(i)).strong().color(color)).sense(Sense::click()));
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Click if this is someone else").clicked() {
                            name = who;
                        }
                        ui.label(RichText::new(time::clock(l.start_ms.saturating_sub(start))).small().weak());
                    });
                }
                let is_current = current == Some(i);
                let fill = if is_current { ui.visuals().selection.bg_fill.gamma_multiply(0.35) } else { Color32::TRANSPARENT };
                let r = egui::Frame::NONE
                    .fill(fill)
                    .inner_margin(Margin::symmetric(6, 2))
                    .corner_radius(4.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(Label::new(&l.text).wrap());
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.clicked() {
                    hear = Some(l.start_ms);
                }
                r.context_menu(|ui| {
                    if ui.button("Play from here").clicked() {
                        hear = Some(l.start_ms);
                        ui.close();
                    }
                    if ui.button("Show in the waveform").clicked() {
                        focus = Some((l.start_ms.saturating_sub(2_000), l.end_ms.saturating_sub(l.start_ms) + 4_000));
                        ui.close();
                    }
                    ui.menu_button("This line was said by", |ui| {
                        for c in v.candidates().into_iter().filter(|c| c != v.name_of(i)) {
                            if ui.button(&c).clicked() {
                                said = Some((i, Some(c)));
                                ui.close();
                            }
                        }
                        if ui.button("Someone else…").clicked() {
                            said = Some((i, None));
                            ui.close();
                        }
                        if v.call.line_names.contains_key(&l.key()) && ui.button("Not what I said: work it out").clicked() {
                            said = Some((i, Some(String::new())));
                            ui.close();
                        }
                    });
                    if ui.button("Copy this line").clicked() {
                        ui.ctx().copy_text(format!("{}: {}", v.name_of(i), l.text));
                        ui.close();
                    }
                });
                if is_current && p.playing && scrolled_to != Some(i) {
                    r.scroll_to_me(Some(Align::Center));
                    scrolled_to = Some(i);
                }
                last = who;
                last_end = l.end_ms;
            }
            if p.live && !v.lines.is_empty() {
                ui.label(RichText::new("…").weak());
            }
        },
    );
    v.scrolled_to = scrolled_to;
    if let Some(t) = hear {
        out.push(v.hear(t));
    }
    if let Some((from, span)) = focus {
        v.wave.focus(from, span);
    }
    if let Some(i) = name {
        v.start_naming(i);
    }
    match said.and_then(|(i, n)| Some((v.lines.get(i)?.clone(), n))) {
        Some((l, Some(n))) => {
            said_by(w.calls, &v.call.id, &w.settings.your_name, &l, &n);
            v.read(w.calls, &w.settings.your_name);
        }
        Some((l, None)) => {
            v.naming = Some(Naming { from: String::new(), me: false, unnamed: false, line: Some(l), text: String::new(), fresh: true })
        }
        None => {}
    }
}
