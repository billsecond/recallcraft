//! A call looked back on: its summary, the tasks, the subjects in turn, and who spoke when. Each
//! thing has the moment it's from: a click plays the call from there.

use egui::{Align2, FontId, RichText, Sense, vec2};
use recallcraft_model::people::{is_own, same_person};
use recallcraft_model::{Call, Digest, Line, Point, Settings, Speaker, Task, time};

use super::call_view::CallView;
use super::helper::{Helper, Target};
use super::{Action, chat, style, tasks};

/// Someone on the call, with when they spoke.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub me: bool,
    /// Which of the others they are (for their colour).
    pub nth: usize,
    /// How many times they took the word.
    pub turns: usize,
    pub spoke_ms: u64,
    pub spans: Vec<(u64, u64)>,
}

impl Person {
    pub fn color(&self, dark: bool) -> egui::Color32 {
        if self.me { style::me(dark) } else { style::person(self.nth, dark) }
    }
}

/// Lines of one person this close are one stretch.
const JOIN_MS: u64 = 1500;

/// Who's on a call by the names its lines are shown with (the owner first, then as they first
/// spoke), and which of them said each line.
pub fn people(call: &Call, lines: &[Line], your_name: &str) -> (Vec<Person>, Vec<usize>) {
    let mut out = vec![Person { name: call.speaker_name(Speaker::Me, your_name), me: true, ..Person::default() }];
    let mut who = Vec::with_capacity(lines.len());
    for l in lines {
        let name = call.line_name(l, your_name);
        let i = out.iter().position(|p| p.name == name).unwrap_or(out.len());
        if i == out.len() {
            out.push(Person { name, nth: i.saturating_sub(1), ..Person::default() });
        }
        let taken = who.last() != Some(&i);
        who.push(i);
        let Some(p) = out.get_mut(i) else { continue };
        p.turns += usize::from(taken);
        p.spoke_ms = p.spoke_ms.saturating_add(l.end_ms.saturating_sub(l.start_ms));
        match p.spans.last_mut() {
            Some(s) if l.start_ms <= s.1.saturating_add(JOIN_MS) => s.1 = s.1.max(l.end_ms),
            _ => p.spans.push((l.start_ms, l.end_ms)),
        }
    }
    (out, who)
}

/// A heading within a page.
fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).strong().size(15.0));
}

/// A moment's time in the call (none when it isn't known).
fn clock(call: &Call, at_ms: u64) -> Option<String> {
    (at_ms != 0).then(|| time::clock(at_ms.saturating_sub(call.started_ms)))
}

fn points(ui: &mut egui::Ui, call: &Call, title: &str, list: &[Point], hear: &mut Option<u64>) {
    if list.is_empty() {
        return;
    }
    heading(ui, title);
    for p in list {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label("   •  ");
            ui.label(&p.text);
            if let Some(c) = clock(call, p.at_ms) {
                ui.label(" ");
                if ui.link(RichText::new(c).small()).on_hover_text("Hear it").clicked() {
                    *hear = Some(p.at_ms);
                }
            }
        });
    }
}

/// What's clicked on a page of the recap.
#[derive(Default)]
pub struct Clicked {
    /// Play from here.
    pub hear: Option<u64>,
    /// Ticked off, or not after all.
    pub ticked: Option<Task>,
    /// Someone to name.
    pub rename: Option<usize>,
    pub out: Vec<Action>,
}

/// How the summary stands: being written, why it wasn't, or a button to have it written. True
/// when there's a summary to show.
fn standing(ui: &mut egui::Ui, v: &CallView, s: &Settings, helper: &Helper, service_at_it: bool, c: &mut Clicked) -> bool {
    let target = Target::Summary(v.call.id.clone());
    let progress = helper.progress(&target);
    let words = match &progress {
        Some(p) if p.done.is_none() => Some(match (p.step.written, p.step.parts) {
            (0, _) => "Reading the call… the first one takes longer, while the model loads.".to_string(),
            (_, 0 | 1) => "Writing the summary…".to_string(),
            (_, n) => format!("Writing the summary… part {} of {n}", p.step.part),
        }),
        None if service_at_it => Some("Writing the summary…".to_string()),
        _ => None,
    };
    if let Some(words) = words {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(words);
            if progress.is_some() && ui.small_button("Stop").clicked() {
                c.out.push(Action::StopAsking(target.clone()));
            }
        });
        return v.digest.is_some();
    }
    if let Some(Some(Some(why))) = progress.map(|p| p.done) {
        chat::problem(ui, &why);
        ui.horizontal(|ui| {
            if ui.button("Try again").clicked() {
                c.out.push(Action::Summarize(v.call.id.clone()));
            }
            if ui.button("Close").clicked() {
                c.out.push(Action::StopAsking(target.clone()));
            }
        });
        return v.digest.is_some();
    }
    if v.digest.is_some() {
        return true;
    }
    if !s.assistant {
        ui.label(RichText::new("Summaries are off in Settings.").weak());
    } else if v.lines.is_empty() {
        ui.label(RichText::new("Nothing was written down for this call, so there's nothing to summarize.").weak());
    } else {
        ui.label(RichText::new("This call has no summary yet.").weak());
        if ui.button(if v.call.is_live() { "Summarize it so far" } else { "Summarize this call" }).clicked() {
            c.out.push(Action::Summarize(v.call.id.clone()));
        }
    }
    false
}

/// What the call was about, the owner's tasks, what was decided and what wasn't.
pub fn summary(ui: &mut egui::Ui, v: &CallView, s: &Settings, helper: &Helper, service_at_it: bool) -> Clicked {
    let mut c = Clicked::default();
    if !standing(ui, v, s, helper, service_at_it, &mut c) {
        return c;
    }
    let Some(d) = &v.digest else { return c };
    ui.label(RichText::new(&d.summary).size(14.5));
    if d.tasks.iter().any(|t| t.mine) {
        heading(ui, "My tasks");
        task_list(ui, v, d, |t| t.mine, false, &mut c);
    }
    points(ui, &v.call, "Decided", &d.decisions, &mut c.hear);
    points(ui, &v.call, "Still open", &d.open, &mut c.hear);
    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        if ui.button("Copy").on_hover_text("Copy the summary, tasks and topics").clicked() {
            let start = v.call.started_ms;
            ui.ctx().copy_text(d.markdown(&v.call.display_title(), |ms| time::clock(ms.saturating_sub(start))));
            c.out.push(Action::Note("The summary is copied".to_string()));
        }
        if s.assistant && ui.button("Write it again").clicked() {
            c.out.push(Action::Summarize(v.call.id.clone()));
        }
        let more = if v.lines.len() > d.lines { " More was said since." } else { "" };
        ui.label(
            RichText::new(format!(
                "Written on this computer by {}, {} {}.{more} It can be wrong: click a time to hear what was said.",
                d.model,
                time::local_date(d.made_ms),
                time::local_time(d.made_ms)
            ))
            .small()
            .weak(),
        );
    });
    c
}

fn task_list(ui: &mut egui::Ui, v: &CallView, d: &Digest, which: impl Fn(&Task) -> bool, who: bool, c: &mut Clicked) {
    for t in d.tasks.iter().filter(|t| which(t)) {
        let (changed, hear) = tasks::task(ui, t, who, clock(&v.call, t.at_ms));
        if changed {
            c.ticked = Some(t.clone());
        }
        if hear {
            c.hear = Some(t.at_ms);
        }
    }
}

/// Everyone's tasks: the owner's, each of the others', and those nobody was named for.
pub fn tasks(ui: &mut egui::Ui, v: &CallView, s: &Settings, helper: &Helper, service_at_it: bool) -> Clicked {
    let mut c = Clicked::default();
    if !standing(ui, v, s, helper, service_at_it, &mut c) {
        return c;
    }
    let Some(d) = &v.digest else { return c };
    if d.tasks.is_empty() {
        ui.label(RichText::new("Nobody said they'd do anything.").weak());
        return c;
    }
    heading(ui, "Mine");
    if d.tasks.iter().any(|t| t.mine) {
        task_list(ui, v, d, |t| t.mine, false, &mut c);
    } else {
        ui.label(RichText::new("Nothing for you.").weak());
    }
    let mut others: Vec<&str> = Vec::new();
    for t in d.tasks.iter().filter(|t| !t.mine && !t.who.is_empty()) {
        if !others.contains(&t.who.as_str()) {
            others.push(&t.who);
        }
    }
    for who in others {
        heading(ui, who);
        task_list(ui, v, d, |t| !t.mine && t.who == who, false, &mut c);
    }
    if d.tasks.iter().any(|t| !t.mine && t.who.is_empty()) {
        heading(ui, "Nobody named");
        task_list(ui, v, d, |t| !t.mine && t.who.is_empty(), false, &mut c);
    }
    c
}

/// The subjects talked about, in turn.
pub fn topics(ui: &mut egui::Ui, v: &CallView, s: &Settings, helper: &Helper, service_at_it: bool) -> Clicked {
    let mut c = Clicked::default();
    if !standing(ui, v, s, helper, service_at_it, &mut c) {
        return c;
    }
    let Some(d) = &v.digest else { return c };
    if d.topics.is_empty() {
        ui.label(RichText::new("No subjects were found.").weak());
    }
    for t in &d.topics {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if let Some(at) = clock(&v.call, t.at_ms)
                && ui.link(RichText::new(at).monospace()).on_hover_text("Hear it").clicked()
            {
                c.hear = Some(t.at_ms);
            }
            ui.label(RichText::new(&t.title).strong().size(15.0));
        });
        ui.label(&t.about);
    }
    c
}

/// Who spoke when: a line along the call for each, with how much of the talking was theirs.
pub fn who_spoke(ui: &mut egui::Ui, v: &CallView, s: &Settings, at: Option<u64>, end: u64) -> Clicked {
    let mut c = Clicked::default();
    let dark = ui.visuals().dark_mode;
    let (start, end) = (v.call.started_ms, end.max(v.call.started_ms.saturating_add(1000)));
    let all: u64 = v.people.iter().map(|p| p.spoke_ms).sum::<u64>().max(1);
    let mut order: Vec<usize> = (0..v.people.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(v.people.get(*i).map_or(0, |p| p.spoke_ms)));
    for i in order {
        let Some(p) = v.people.get(i).filter(|p| p.turns > 0) else { continue };
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let tip = if p.me { "Click to change your name" } else { "Click if this is someone else" };
            if ui.button(RichText::new(&p.name).strong().color(p.color(dark))).on_hover_text(tip).clicked() {
                c.rename = Some(i);
            }
            let share = p.spoke_ms.saturating_mul(100) / all;
            let turns = if p.turns == 1 { "once".to_string() } else { format!("{} times", p.turns) };
            ui.label(RichText::new(format!("{share}% of the talking · {} · spoke {turns}", time::duration_words(p.spoke_ms))).weak());
        });
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::click());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
        let span = (end - start) as f32;
        let x_of = |t: u64| rect.left() + (t.clamp(start, end) - start) as f32 / span * rect.width();
        for (a, b) in &p.spans {
            let bar = egui::Rect::from_min_max(egui::pos2(x_of(*a), rect.top() + 2.0), egui::pos2(x_of(*b).max(x_of(*a) + 1.5), rect.bottom() - 2.0));
            painter.rect_filled(bar, 1.0, p.color(dark));
        }
        if let Some(at) = at {
            painter.line_segment(
                [egui::pos2(x_of(at), rect.top()), egui::pos2(x_of(at), rect.bottom())],
                egui::Stroke::new(2.0, ui.visuals().strong_text_color()),
            );
        }
        let to_time = |x: f32| start + (((x - rect.left()) / rect.width()).clamp(0.0, 1.0) * span) as u64;
        if let Some(pos) = r.hover_pos() {
            painter.text(
                egui::pos2(pos.x + 6.0, rect.center().y),
                Align2::LEFT_CENTER,
                time::clock(to_time(pos.x) - start),
                FontId::monospace(11.0),
                ui.visuals().strong_text_color(),
            );
        }
        if r.clicked()
            && let Some(pos) = r.interact_pointer_pos()
        {
            c.hear = Some(near(&p.spans, to_time(pos.x), (end - start) / 100));
        }
    }
    let quiet: Vec<&str> = v
        .call
        .people
        .iter()
        .filter(|n| !v.people.iter().any(|p| p.turns > 0 && same_person(&p.name, n)) && !is_own(n, &s.your_name, &v.call.own))
        .map(String::as_str)
        .collect();
    if !quiet.is_empty() {
        ui.add_space(10.0);
        ui.label(RichText::new(format!("Also on the call, and not heard by name: {}", quiet.join(" · "))).weak());
    }
    if v.lines.is_empty() {
        ui.label(RichText::new("Nothing was written down for this call.").weak());
    }
    c
}

/// Where to play from for a click at `t` on someone's line: the start of the stretch that's there
/// or within `slack` of it, else `t` itself.
fn near(spans: &[(u64, u64)], t: u64, slack: u64) -> u64 {
    spans
        .iter()
        .rev()
        .find(|(a, b)| a.saturating_sub(slack) <= t && t <= b.saturating_add(slack))
        .map_or(t, |(a, b)| if t > *a && t < *b { t } else { *a })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_are_told_by_name_whatever_their_voice() {
        let line = |at: u64, s: Speaker| Line { start_ms: at, end_ms: at + 1000, speaker: s, text: "hi".into() };
        let mut c = Call::default();
        c.set_name(Speaker::Voice(1), "Jane Doe");
        c.set_name(Speaker::Voice(3), "Jane Doe");
        let lines = [
            line(0, Speaker::Voice(2)),
            line(1000, Speaker::Voice(1)),
            line(2000, Speaker::Voice(3)),
            line(9000, Speaker::Me),
            line(12_000, Speaker::Voice(1)),
        ];
        let (p, who) = people(&c, &lines, "Bill");
        assert_eq!(p.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Bill", "Speaker 2", "Jane Doe"]);
        assert_eq!(who, [1, 2, 2, 0, 2]);
        assert!(p[0].me && !p[1].me && p[1].nth == 0 && p[2].nth == 1);
        assert_eq!((p[2].turns, p[2].spoke_ms), (2, 3000));
        assert_eq!(p[2].spans, [(1000, 3000), (12_000, 13_000)]);
        let (p, who) = people(&c, &[], "");
        assert!(p.len() == 1 && p[0].turns == 0 && who.is_empty());
    }

    #[test]
    fn a_click_near_a_stretch_plays_it_from_its_start() {
        let s = [(1000, 2000), (5000, 9000)];
        assert_eq!(near(&s, 900, 200), 1000);
        assert_eq!(near(&s, 6000, 200), 6000, "within it: right there");
        assert_eq!(near(&s, 9100, 200), 5000);
        assert_eq!(near(&s, 3500, 200), 3500);
        assert_eq!(near(&[], 7, 200), 7);
    }
}
