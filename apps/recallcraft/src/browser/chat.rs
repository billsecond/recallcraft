//! The chat: a panel beside whatever the window shows, to ask about the call that's open, the one
//! going on now, a time frame, or every call. Questions follow on from those before them. An
//! answer's moments are links: a click opens the call and plays it from there.
//!
//! Each call has a chat of its own, kept with it; time frames and all calls share one, where each
//! question says what it was about.

use std::time::{Duration, Instant};

use egui::{Key, KeyboardShortcut, Modifiers, RichText, TextEdit};
use recallcraft_assist::Problem;
use recallcraft_assist::lines::without_numbers;
use recallcraft_engine::assistant::Frame;
use recallcraft_model::digest::{self, Piece};
use recallcraft_model::{Answer, Call, Settings, time};
use recallcraft_store::calls::CallStore;

use super::helper::{Helper, Target};
use super::{Action, style};

/// Why there's no summary or answer, and what to do about it.
pub fn problem(ui: &mut egui::Ui, p: &Problem) {
    match p {
        Problem::NotRunning => {
            ui.colored_label(style::AMBER, "Ollama isn't running on this computer.");
            ui.label(
                "RecallCraft uses it to write summaries and answer questions here, so nothing that was said leaves this computer. Start it and try again.",
            );
            ui.hyperlink_to("Get Ollama", "https://ollama.com/download");
        }
        Problem::NoModel(None) => {
            ui.colored_label(style::AMBER, "Ollama has no language model yet.");
            ui.label("Get one in a terminal, for example: ollama pull gemma3:12b");
        }
        Problem::NoModel(Some(m)) => {
            ui.colored_label(style::AMBER, format!("Ollama doesn't have the model {m}."));
            ui.label("Choose another in Settings, under Summaries and questions.");
        }
        other => {
            ui.colored_label(style::AMBER, format!("It didn't work: {other}."));
        }
    }
}

/// Text as a model writes it: paragraphs, lists, **strong**; and the moments in it as links, as
/// `name` has them (`None`: the call is gone). Returns the moment clicked.
fn rich(ui: &mut egui::Ui, text: &str, name: &dyn Fn(&str, u64) -> Option<String>) -> Option<(String, u64)> {
    let mut clicked = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            ui.add_space(4.0);
            continue;
        }
        let heading = line.starts_with('#');
        let line = line.trim_start_matches('#').trim_start();
        let (bullet, line) = match line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("• ")) {
            Some(l) => (true, l),
            None => (false, line),
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if bullet {
                ui.label(" •  ");
            }
            let mut strong = heading;
            for p in digest::pieces(line) {
                match p {
                    Piece::Text(t) => {
                        for (k, part) in t.split("**").enumerate() {
                            if k > 0 {
                                strong = !strong;
                            }
                            if !part.is_empty() {
                                ui.label(if strong { RichText::new(part).strong() } else { RichText::new(part) });
                            }
                        }
                    }
                    Piece::Moment { call, at_ms } => {
                        if let Some(n) = name(call, at_ms) {
                            ui.label(" ");
                            if ui.link(RichText::new(n).small()).on_hover_text("Hear it").clicked() {
                                clicked = Some((call.to_string(), at_ms));
                            }
                        }
                    }
                }
            }
        });
    }
    clicked
}

/// What's asked about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum About {
    /// The call the window shows: it changes as another is clicked.
    #[default]
    Shown,
    /// The call going on now, whatever the window shows.
    Live,
    /// The calls in a stretch of time.
    Frame,
    All,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Period {
    LastHour,
    #[default]
    Today,
    Yesterday,
    ThisWeek,
    LastWeek,
    Chosen,
}

impl Period {
    const ALL: [Period; 6] = [Period::LastHour, Period::Today, Period::Yesterday, Period::ThisWeek, Period::LastWeek, Period::Chosen];

    fn label(self) -> &'static str {
        match self {
            Period::LastHour => "The last hour",
            Period::Today => "Today",
            Period::Yesterday => "Yesterday",
            Period::ThisWeek => "This week",
            Period::LastWeek => "Last week",
            Period::Chosen => "From… to…",
        }
    }
}

/// A day and a time of day, as they're chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Moment {
    /// `2026-11-24`.
    day: String,
    /// `14:05`.
    clock: String,
}

/// The time frame meant, at `now`; none when what's chosen isn't one.
fn frame(p: Period, from: &Moment, to: &Moment, now: u64) -> Option<Frame> {
    let monday = time::days_since_monday(now);
    let (a, b) = match p {
        Period::LastHour => (now.saturating_sub(3_600_000), now),
        Period::Today => (time::day_start(now, 0), now),
        Period::Yesterday => (time::day_start(now, 1), time::day_start(now, 0)),
        Period::ThisWeek => (time::day_start(now, monday), now),
        Period::LastWeek => (time::day_start(now, monday + 7), time::day_start(now, monday)),
        Period::Chosen => (time::at_local(&from.day, &from.clock)?, time::at_local(&to.day, &to.clock)?),
    };
    let name = match p {
        Period::Chosen if from.day == to.day => format!("{}, {} to {}", from.day, time::local_time(a), time::local_time(b)),
        Period::Chosen => format!("{} {} to {} {}", from.day, time::local_time(a), to.day, time::local_time(b)),
        other => other.label().to_string(),
    };
    (a < b).then_some(Frame { from_ms: a, to_ms: b, name })
}

#[derive(Default)]
pub struct Chat {
    pub open: bool,
    /// What the owner chose; `about` is that, or all calls while there's no such call.
    wanted: About,
    about: About,
    period: Period,
    from: Moment,
    to: Moment,
    question: String,
    /// Whose chat `answers` is: a call's, or (`None`) that of time frames and all calls.
    of: Option<String>,
    answers: Vec<Answer>,
    read: Option<Instant>,
    /// The call going on, or the last there was: its chat stays when it ends.
    live: Option<String>,
    /// Just opened: the field takes the keyboard.
    fresh: bool,
}

/// What the window knows that the chat needs.
pub struct Around<'a> {
    pub list: &'a [Call],
    /// The call the window shows.
    pub shown: Option<&'a str>,
    /// The call going on now.
    pub live: Option<&'a str>,
    pub settings: &'a Settings,
    pub helper: &'a Helper,
}

impl Chat {
    pub fn open_about(&mut self, about: About) {
        (self.open, self.wanted, self.fresh) = (true, about, true);
    }

    pub fn wanted(&self) -> About {
        self.wanted
    }

    /// The call asked about, if it's one.
    fn call(&self, shown: Option<&str>) -> Option<String> {
        match self.about {
            About::Shown => shown.map(str::to_string),
            About::Live => self.live.clone(),
            About::Frame | About::All => None,
        }
    }

    /// Reads the chat that's open (at once, when `now`).
    pub fn refresh(&mut self, calls: &CallStore, shown: Option<&str>, live: Option<&str>, now: bool) {
        if let Some(l) = live {
            self.live = Some(l.to_string());
        }
        self.about = match self.wanted {
            About::Shown if shown.is_none() => About::All,
            About::Live if self.live.is_none() => About::All,
            other => other,
        };
        let of = self.call(shown);
        if now || of != self.of || self.read.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.read = Some(Instant::now());
            self.answers = calls.answers(of.as_deref());
            self.of = of;
        }
    }

    /// What it's about: the call, or the stretch of time. Returns the time frame, if that's it;
    /// an error when it isn't one.
    fn choose(&mut self, ui: &mut egui::Ui, a: &Around, now: u64) -> Result<Option<Frame>, &'static str> {
        let title = |id: Option<&str>| {
            let c = id.and_then(|id| a.list.iter().find(|c| c.id == id));
            c.map_or("The call shown".to_string(), |c| recallcraft_model::call::clip(&c.display_title(), 40))
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("About").weak());
            let words = |x: About| match x {
                About::Shown => title(a.shown),
                About::Live => "The call going on now".to_string(),
                About::Frame => "A time frame".to_string(),
                About::All => "All calls".to_string(),
            };
            let on = self.about;
            let r = egui::ComboBox::from_id_salt("chat-about").width(190.0).selected_text(words(on)).show_ui(ui, |ui| {
                if a.shown.is_some() {
                    ui.selectable_value(&mut self.wanted, About::Shown, format!("The call shown: {}", title(a.shown)));
                }
                if a.live.is_some() || on == About::Live {
                    ui.selectable_value(&mut self.wanted, About::Live, words(About::Live));
                }
                ui.selectable_value(&mut self.wanted, About::Frame, words(About::Frame));
                if ui.selectable_value(&mut self.wanted, About::All, words(About::All)).clicked() {
                    self.about = About::All;
                }
            });
            r.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, "What to ask about"));
            if self.wanted == About::Frame {
                self.about = About::Frame;
            }
            if self.about == About::Frame {
                let before = self.period;
                let r = egui::ComboBox::from_id_salt("chat-period").width(110.0).selected_text(self.period.label()).show_ui(ui, |ui| {
                    for p in Period::ALL {
                        ui.selectable_value(&mut self.period, p, p.label());
                    }
                });
                r.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, "Which time"));
                if self.period == Period::Chosen && before != Period::Chosen {
                    // To start from: what was chosen before.
                    if let Some(f) = frame(before, &self.from, &self.to, now) {
                        self.from = Moment { day: time::local_date(f.from_ms), clock: time::local_time(f.from_ms) };
                        self.to = Moment { day: time::local_date(f.to_ms), clock: time::local_time(f.to_ms) };
                    }
                }
            }
        });
        if self.about != About::Frame {
            return Ok(None);
        }
        if self.period == Period::Chosen {
            // The days there are calls on, and those chosen.
            let mut days: Vec<String> = Vec::new();
            for d in [self.from.day.clone(), self.to.day.clone(), time::local_date(now)]
                .into_iter()
                .chain(a.list.iter().map(|c| time::local_date(c.started_ms)))
            {
                if !d.is_empty() && !days.contains(&d) {
                    days.push(d);
                }
            }
            days.sort_by(|a, b| b.cmp(a));
            for (label, m) in [("From", &mut self.from), ("To", &mut self.to)] {
                ui.horizontal(|ui| {
                    ui.add_sized([34.0, 18.0], egui::Label::new(RichText::new(label).weak()));
                    egui::ComboBox::from_id_salt(("chat-day", label)).width(110.0).selected_text(m.day.as_str()).show_ui(ui, |ui| {
                        for d in &days {
                            ui.selectable_value(&mut m.day, d.clone(), d);
                        }
                    });
                    let r = ui.add(TextEdit::singleline(&mut m.clock).hint_text("14:30").char_limit(5).desired_width(50.0));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, format!("{label}, time of day")));
                });
            }
        }
        let f = frame(self.period, &self.from, &self.to, now).ok_or("Choose an end after the start, with times like 14:30.")?;
        let n = a.list.iter().filter(|c| c.overlaps(f.from_ms, f.to_ms, 0, now)).count();
        ui.label(RichText::new(if n == 1 { "1 call".to_string() } else { format!("{n} calls") }).small().weak());
        Ok(Some(f))
    }

    fn suggestions(&self, live: bool) -> &'static [&'static str] {
        match self.about {
            About::Shown | About::Live if live => &["What did I miss in the last ten minutes?", "What was decided so far?", "What did I say I'd do?"],
            About::Shown | About::Live => &["What did I say I'd do?", "What was decided?", "What's still open?"],
            About::Frame => &["Sum up these calls", "What did I say I'd do?", "What was decided?"],
            About::All => &["What did I say I'd do this week?", "What was decided this week?", "What did we talk about yesterday?"],
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, a: &Around) -> Vec<Action> {
        let mut out = Vec::new();
        let now = time::now_ms();
        style::reading(ui);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Chat").strong().size(16.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Close the chat").clicked() {
                    self.open = false;
                }
                if !self.answers.is_empty() && ui.small_button("Clear").on_hover_text("Forget the questions and answers of this chat").clicked() {
                    out.push(Action::ClearAnswers(self.of.clone()));
                }
            });
        });
        if !a.settings.assistant {
            ui.label("Summaries and answers are off in Settings.");
            return out;
        }
        let chosen = self.choose(ui, a, now);
        let call = self.call(a.shown);
        let target = Target::Questions(call.clone());
        let progress = a.helper.progress(&target);
        let busy = progress.as_ref().is_some_and(|p| p.done.is_none());
        let mut ask: Option<String> = None;
        ui.separator();

        egui::Panel::bottom("chat-question").show_separator_line(false).show(ui, |ui| {
            if self.answers.is_empty() && progress.is_none() {
                let live = call.as_deref().is_some_and(|id| a.live == Some(id));
                ui.horizontal_wrapped(|ui| {
                    for s in self.suggestions(live) {
                        if ui.small_button(*s).clicked() {
                            ask = Some((*s).to_string());
                        }
                    }
                });
            }
            if let Err(why) = &chosen {
                ui.colored_label(style::AMBER, *why);
            }
            ui.horizontal(|ui| {
                let field = TextEdit::multiline(&mut self.question)
                    .hint_text("Ask anything about it…")
                    .char_limit(2000)
                    .desired_rows(2)
                    // Enter sends; Shift+Enter is a new line.
                    .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                    .desired_width((ui.available_width() - 58.0).max(80.0));
                let r = ui.add(field);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Your question"));
                if std::mem::take(&mut self.fresh) {
                    r.request_focus();
                }
                let sent = |e: &egui::Event| matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if !modifiers.shift);
                let enter = r.has_focus() && ui.input(|i| i.events.iter().any(sent));
                let ready = !busy && !self.question.trim().is_empty();
                if (ui.add_enabled(ready, egui::Button::new("Send")).clicked() || enter) && ready {
                    ask = Some(self.question.trim().to_string());
                }
            });
            ui.add_space(2.0);
        });

        egui::ScrollArea::vertical().id_salt(("chat", self.of.as_deref())).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            if self.answers.is_empty() && progress.is_none() {
                ui.label(
                    RichText::new(
                        "Answers come from what was written down on your calls, with the moments they're from. A language model on this computer writes them, and it can be wrong.",
                    )
                    .weak(),
                );
            }
            let one = self.of.is_some();
            let name = |id: &str, ms: u64| {
                let c = a.list.iter().find(|c| c.id == id)?;
                let clock = time::clock(ms.saturating_sub(c.started_ms));
                Some(if one { clock } else { format!("{}, {clock}", recallcraft_model::call::clip(&c.display_title(), 40)) })
            };
            for x in &self.answers {
                question(ui, &x.question, &x.about);
                if let Some((call, at_ms)) = rich(ui, &x.answer, &name) {
                    out.push(Action::Hear { call, at_ms });
                }
                ui.horizontal(|ui| {
                    let r = ui.small_button("Copy").on_hover_text(format!(
                        "Written by {}, {} {}",
                        x.model,
                        time::local_date(x.asked_ms),
                        time::local_time(x.asked_ms)
                    ));
                    if r.clicked() {
                        ui.ctx().copy_text(digest::plain(&x.answer, |c, ms| name(c, ms).map(|n| format!(" ({n})")).unwrap_or_default()));
                        out.push(Action::Note("The answer is copied".to_string()));
                    }
                });
                ui.add_space(8.0);
            }
            let Some(p) = &progress else { return };
            question(ui, &p.question, p.frame.as_ref().map_or("", |f| f.name.as_str()));
            match &p.done {
                None => {
                    if p.text.is_empty() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Reading… the first question takes longer, while the model loads.").weak());
                        });
                    } else {
                        rich(ui, &without_numbers(&p.text), &|_, _| None);
                    }
                    if ui.small_button("Stop").clicked() {
                        out.push(Action::StopAsking(target.clone()));
                    }
                }
                Some(Some(why)) => {
                    problem(ui, why);
                    ui.horizontal(|ui| {
                        if ui.small_button("Try again").clicked() {
                            out.push(Action::Ask { call: call.clone(), frame: p.frame.clone(), text: p.question.clone() });
                        }
                        if ui.small_button("Close").clicked() {
                            out.push(Action::StopAsking(target.clone()));
                        }
                    });
                }
                Some(None) => {}
            }
        });
        if let (Some(text), Ok(frame)) = (ask, chosen) {
            self.question.clear();
            out.push(Action::Ask { call, frame, text });
        }
        out
    }
}

/// A question, set apart from the answers; and which time it was about, in the chat they share.
fn question(ui: &mut egui::Ui, text: &str, about: &str) {
    ui.horizontal(|ui| {
        ui.add_space(20.0);
        egui::Frame::NONE
            .fill(ui.visuals().selection.bg_fill.gamma_multiply(0.35))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .corner_radius(8.0)
            .show(ui, |ui| {
                // (Within the panel, the frame's margin too: wider, and the panel would grow.)
                ui.set_max_width((ui.available_width() - 4.0).max(40.0));
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(RichText::new(text).strong()).wrap());
                    if !about.is_empty() {
                        ui.label(RichText::new(about).small().weak());
                    }
                });
            });
    });
    ui.add_space(2.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_frame_is_what_it_says() {
        let now = 1_767_000_000_000;
        let none = Moment::default();
        let day = |b: u32| time::local_date(time::day_start(now, b));
        let f = |p| frame(p, &none, &none, now);
        assert_eq!(f(Period::LastHour).map(|f| f.to_ms - f.from_ms), Some(3_600_000));
        assert_eq!(f(Period::Yesterday).map(|f| (time::local_date(f.from_ms), f.to_ms)), Some((day(1), time::day_start(now, 0))));
        for p in [Period::ThisWeek, Period::LastWeek] {
            assert_eq!(f(p).map(|f| time::weekday(f.from_ms)), Some("Monday"));
        }
        assert_eq!(f(Period::ThisWeek).map(|f| f.from_ms), f(Period::LastWeek).map(|f| f.to_ms));
        // Chosen by hand: none until it makes sense.
        assert!(f(Period::Chosen).is_none());
        let at = |d: u32, c: &str| Moment { day: day(d), clock: c.into() };
        let got = frame(Period::Chosen, &at(1, "9:00"), &at(1, "11:30"), now).unwrap();
        assert_eq!(got.to_ms - got.from_ms, 9_000_000);
        assert_eq!(got.name, format!("{}, 09:00 to 11:30", day(1)));
        assert!(frame(Period::Chosen, &at(0, "11:30"), &at(1, "9:00"), now).is_none(), "the end before the start");
        assert!(frame(Period::Chosen, &at(1, "25:00"), &at(0, "9:00"), now).is_none());
    }

    /// The chat in a window of its own size, given what's typed: its width, and what it asks for.
    fn shown(ctx: &egui::Context, c: &mut Chat, list: &[Call], events: Vec<egui::Event>) -> (f32, Vec<Action>) {
        let (settings, helper) = (Settings::default(), Helper::default());
        let a = Around { list, shown: Some("c1"), live: None, settings: &settings, helper: &helper };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))),
            events,
            ..egui::RawInput::default()
        };
        let mut got = (0.0, Vec::new());
        let mut drawn = ctx.run_ui(input, |ui| {
            let r = egui::Panel::right("chat").resizable(true).default_size(360.0).show(ui, |ui| c.show(ui, &a));
            got = (r.response.rect.width(), r.inner);
        });
        drawn.textures_delta.clear();
        got
    }

    #[test]
    fn enter_sends_the_question_and_shift_enter_does_not() {
        let list = [Call { id: "c1".into(), ..Call::default() }];
        let ctx = egui::Context::default();
        let mut c = Chat::default();
        c.open_about(About::Shown);
        let enter = |modifiers| egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers };
        shown(&ctx, &mut c, &list, Vec::new());
        shown(&ctx, &mut c, &list, vec![egui::Event::Text("Who said".into())]);
        assert!(shown(&ctx, &mut c, &list, vec![enter(Modifiers::SHIFT)]).1.is_empty());
        shown(&ctx, &mut c, &list, vec![egui::Event::Text("that?".into())]);
        assert_eq!(c.question, "Who said\nthat?");
        let asked = shown(&ctx, &mut c, &list, vec![enter(Modifiers::NONE)]).1;
        assert_eq!(asked, [Action::Ask { call: Some("c1".into()), frame: None, text: "Who said\nthat?".into() }]);
        assert!(c.question.is_empty());
        assert!(shown(&ctx, &mut c, &list, vec![enter(Modifiers::NONE)]).1.is_empty(), "nothing typed");
        // About a time: which, goes with it.
        c.open_about(About::Frame);
        (c.about, c.period, c.question) = (About::Frame, Period::Yesterday, "What was decided?".into());
        shown(&ctx, &mut c, &list, Vec::new());
        let asked = shown(&ctx, &mut c, &list, vec![enter(Modifiers::NONE)]).1;
        let [Action::Ask { call: None, frame: Some(f), .. }] = asked.as_slice() else { panic!("{asked:?}") };
        assert_eq!((f.name.as_str(), time::day_heading(f.from_ms, time::now_ms()).as_str()), ("Yesterday", "Yesterday"));
    }

    #[test]
    fn the_panel_keeps_its_width_whatever_is_in_it() {
        let list = [Call { id: "c1".into(), title: "A call with a long title, ".repeat(5), ..Call::default() }];
        let long = "What did they say about the budget and the chairs, and who is to do what by when? ".repeat(4);
        let answer = format!("- {long}[@c1/5000][@c1/9000]\n\n**Decided** {}", "unbreakable".repeat(20));
        let ctx = egui::Context::default();
        let one = Answer { question: long, about: "Yesterday".into(), answer, ..Answer::default() };
        let mut c = Chat { answers: vec![one; 3], period: Period::Chosen, ..Chat::default() };
        for about in [About::Shown, About::Frame, About::All] {
            c.open_about(about);
            c.about = about;
            let first = shown(&ctx, &mut c, &list, Vec::new()).0;
            let last = (0..40).map(|_| shown(&ctx, &mut c, &list, Vec::new()).0).last().unwrap();
            assert!((first - last).abs() < 1.0 && last < 380.0, "{about:?}: {first} then {last}");
        }
    }

    #[test]
    fn the_chat_is_about_what_is_there() {
        let root = std::env::temp_dir().join(format!("recallcraft-chat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let calls = CallStore::new(&root);
        for id in ["c1", "c2"] {
            calls.save(&Call { id: id.into(), ..Call::default() }).unwrap();
            calls.add_answer(Some(id), &Answer { question: format!("About {id}?"), answer: "Yes".into(), ..Answer::default() }).unwrap();
        }
        let asked = |c: &Chat| c.answers.iter().map(|a| a.question.clone()).collect::<Vec<_>>();
        let mut c = Chat::default();
        c.refresh(&calls, Some("c1"), None, false);
        assert_eq!(asked(&c), ["About c1?"]);
        // Another call clicked: its chat.
        c.refresh(&calls, Some("c2"), None, false);
        assert_eq!(asked(&c), ["About c2?"]);
        // The one going on, whatever is shown; it stays when the call ends.
        c.open_about(About::Live);
        c.refresh(&calls, Some("c2"), Some("c1"), false);
        assert_eq!(asked(&c), ["About c1?"]);
        c.refresh(&calls, Some("c2"), None, true);
        assert_eq!(asked(&c), ["About c1?"]);
        // No call at all: all of them.
        let mut c = Chat::default();
        c.refresh(&calls, None, None, false);
        assert_eq!((c.about, asked(&c).len()), (About::All, 0));
        let _ = std::fs::remove_dir_all(&root);
    }
}
