//! Questions and their answers, about one call or all of them; and the owner's tasks from every
//! call. An answer's moments are links: a click plays the call from there.

use std::time::{Duration, Instant};

use egui::{Key, RichText, TextEdit};
use recallcraft_assist::Problem;
use recallcraft_model::digest::{self, Piece};
use recallcraft_model::{Answer, Call, Digest, Settings, Task, time};
use recallcraft_store::calls::CallStore;

use super::helper::{Helper, Target};
use super::{Action, Page, style};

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

/// Text with its line numbers ("[12]") left out: how an answer looks while it's being written.
fn without_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        let (before, from) = rest.split_at(i);
        out.push_str(before);
        let inside = from.get(1..).unwrap_or_default();
        let number = |s: &str| s.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | ' ' | '-' | '–'));
        match inside.find(']') {
            Some(end) if inside.get(..end).is_some_and(number) => rest = inside.get(end + 1..).unwrap_or_default(),
            // Not finished yet.
            None if number(inside) => return out,
            _ => {
                out.push('[');
                rest = inside;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Text as a model writes it: paragraphs, lists, **strong**; and the moments in it as links, as
/// `name` has them (`None`: the call is gone). Returns the moment clicked.
pub fn rich(ui: &mut egui::Ui, text: &str, name: &dyn Fn(&str, u64) -> Option<String>) -> Option<(String, u64)> {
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
                ui.label("   •  ");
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

/// The questions about a call (or all of them), and a place to ask another.
pub struct Asking<'a> {
    pub call: Option<&'a str>,
    pub answers: &'a [Answer],
    pub question: &'a mut String,
    pub hint: &'a str,
    pub suggestions: &'a [&'a str],
    /// A moment's link: its time, and which call it's in when that isn't plain.
    pub name: &'a dyn Fn(&str, u64) -> Option<String>,
}

pub fn show(ui: &mut egui::Ui, a: &mut Asking, helper: &Helper) -> Vec<Action> {
    let mut out = Vec::new();
    let target = Target::Questions(a.call.map(str::to_string));
    let progress = helper.progress(&target);
    let busy = progress.as_ref().is_some_and(|p| p.done.is_none());
    let mut ask: Option<String> = None;
    style::reading(ui);
    ui.horizontal(|ui| {
        let r = ui.add(TextEdit::singleline(a.question).hint_text(a.hint).char_limit(2000).desired_width((ui.available_width() - 70.0).max(120.0)));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let ready = !busy && !a.question.trim().is_empty();
        if (ui.add_enabled(ready, egui::Button::new("Ask")).clicked() || enter) && ready {
            ask = Some(a.question.trim().to_string());
            a.question.clear();
        }
    });
    if !busy {
        ui.horizontal_wrapped(|ui| {
            for s in a.suggestions {
                if ui.small_button(*s).clicked() {
                    ask = Some((*s).to_string());
                }
            }
        });
    }
    if let Some(text) = ask {
        out.push(Action::Ask { call: a.call.map(str::to_string), text });
    }
    ui.add_space(6.0);
    egui::ScrollArea::vertical().id_salt(("answers", a.call)).auto_shrink([false, false]).show(ui, |ui| {
        if let Some(p) = &progress {
            ui.label(RichText::new(&p.question).strong());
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
                            out.push(Action::Ask { call: a.call.map(str::to_string), text: p.question.clone() });
                        }
                        if ui.small_button("Close").clicked() {
                            out.push(Action::StopAsking(target.clone()));
                        }
                    });
                }
                Some(None) => {}
            }
            ui.separator();
        }
        for x in a.answers.iter().rev() {
            ui.label(RichText::new(&x.question).strong());
            if let Some((call, at_ms)) = rich(ui, &x.answer, a.name) {
                out.push(Action::Hear { call, at_ms });
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} {} · {}", time::local_date(x.asked_ms), time::local_time(x.asked_ms), x.model)).small().weak());
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(digest::plain(&x.answer, |c, ms| (a.name)(c, ms).map(|n| format!(" ({n})")).unwrap_or_default()));
                    out.push(Action::Note("The answer is copied".to_string()));
                }
            });
            ui.separator();
        }
        if a.answers.is_empty() {
            if progress.is_none() {
                ui.label(
                    RichText::new("Answers come from what was written down, with the moments they're from. A language model on this computer writes them, and it can be wrong.")
                        .weak(),
                );
            }
        } else if ui.small_button("Clear these questions").clicked() {
            out.push(Action::ClearAnswers(a.call.map(str::to_string)));
        }
    });
    out
}

/// A task with its tick box; `who` says whose it is. Returns whether it was ticked or unticked,
/// and whether its moment was clicked.
pub fn task(ui: &mut egui::Ui, t: &Task, who: bool, clock: Option<String>) -> (bool, bool) {
    let (mut ticked, mut hear) = (false, false);
    ui.horizontal_top(|ui| {
        let mut done = t.done;
        let r = ui.checkbox(&mut done, "").on_hover_text(if t.done { "Not done after all" } else { "Done" });
        // Its words stand beside it: a screen reader has them with the box.
        r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, t.done, &t.what));
        ticked = r.changed();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if who && !t.who.is_empty() {
                ui.label(RichText::new(format!("{}: ", t.who)).strong());
            }
            ui.label(if t.done { RichText::new(&t.what).strikethrough().weak() } else { RichText::new(&t.what) });
            if !t.due.is_empty() {
                ui.label(RichText::new(format!(" · {}", t.due)).color(style::AMBER));
            }
            if let Some(c) = clock {
                ui.label(" ");
                hear = ui.link(RichText::new(c).small()).on_hover_text("Hear it").clicked();
            }
        });
    });
    (ticked, hear)
}

/// Ticks a call's task off, or takes that back, as it is on disk now.
pub fn tick(calls: &CallStore, call: &Call, t: &Task) -> Result<(), String> {
    let mut d = calls.digest(call).ok_or("the summary is gone")?;
    for x in d.tasks.iter_mut().filter(|x| x.what == t.what && x.who == t.who && x.at_ms == t.at_ms) {
        x.done = !t.done;
    }
    calls.save_digest(&call.id, &d).map_err(|e| e.to_string())
}

/// The page of tasks from every call.
#[derive(Default)]
pub struct Tasks {
    read: Option<Instant>,
    calls: Vec<(Call, Digest)>,
    everyone: bool,
    done: bool,
}

impl Tasks {
    pub fn refresh(&mut self, calls: &CallStore, list: &[Call]) {
        if self.read.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        self.read = Some(Instant::now());
        self.calls = list.iter().filter_map(|c| Some((c.clone(), calls.digest(c)?))).filter(|(_, d)| !d.tasks.is_empty()).collect();
    }

    pub fn show(&mut self, ui: &mut egui::Ui, calls: &CallStore) -> Vec<Action> {
        let mut out = Vec::new();
        style::reading(ui);
        ui.heading("Tasks from your calls");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.everyone, false, "Mine");
            ui.selectable_value(&mut self.everyone, true, "Everyone's");
            ui.checkbox(&mut self.done, "Show what's done");
        });
        ui.add_space(4.0);
        let mut ticked = false;
        egui::ScrollArea::vertical().id_salt("tasks").auto_shrink([false, false]).show(ui, |ui| {
            let mut any = false;
            for (c, d) in &self.calls {
                let list: Vec<&Task> = d.tasks.iter().filter(|t| (self.everyone || t.mine) && (self.done || !t.done)).collect();
                if list.is_empty() {
                    continue;
                }
                any = true;
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.link(RichText::new(c.display_title()).strong()).on_hover_text("Open the call").clicked() {
                        out.push(Action::Open(Page::Call(c.id.clone())));
                    }
                    ui.label(RichText::new(format!("{} {}", time::local_date(c.started_ms), time::local_time(c.started_ms))).small().weak());
                });
                for t in list {
                    let clock = (t.at_ms != 0).then(|| time::clock(t.at_ms.saturating_sub(c.started_ms)));
                    let (changed, hear) = task(ui, t, self.everyone, clock);
                    if changed {
                        ticked = true;
                        if let Err(e) = tick(calls, c, t) {
                            out.push(Action::Note(format!("Couldn't save: {e}")));
                        }
                    }
                    if hear {
                        out.push(Action::Hear { call: c.id.clone(), at_ms: t.at_ms });
                    }
                }
            }
            if !any {
                ui.label(RichText::new("Nothing to do. Tasks come from the calls' summaries, written once a call has ended.").weak());
            }
        });
        if ticked {
            self.read = None;
        }
        out
    }
}

/// The page to ask about every call.
#[derive(Default)]
pub struct AskAll {
    question: String,
    answers: Vec<Answer>,
    read: Option<Instant>,
}

impl AskAll {
    pub fn refresh(&mut self, calls: &CallStore, now: bool) {
        if now || self.read.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.read = Some(Instant::now());
            self.answers = calls.answers(None);
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, list: &[Call], s: &Settings, helper: &Helper) -> Vec<Action> {
        style::reading(ui);
        ui.heading("Ask about your calls");
        if !s.assistant {
            ui.label("Summaries and answers are off in Settings.");
            return Vec::new();
        }
        let name = |id: &str, ms: u64| {
            let c = list.iter().find(|c| c.id == id)?;
            Some(format!("{}, {}", recallcraft_model::call::clip(&c.display_title(), 40), time::clock(ms.saturating_sub(c.started_ms))))
        };
        let mut a = Asking {
            call: None,
            answers: &self.answers,
            question: &mut self.question,
            hint: "What did we decide about…? Who said…?",
            suggestions: &["What did I say I'd do this week?", "What was decided this week?", "What did we talk about yesterday?"],
            name: &name,
        };
        show(ui, &mut a, helper)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_being_written_shows_no_line_numbers() {
        assert_eq!(without_numbers("It broke [12], then [3, 7-9] it was fixed [note]"), "It broke , then  it was fixed [note]");
        assert_eq!(without_numbers("It broke [1"), "It broke ");
        assert_eq!(without_numbers("é [é"), "é [é");
        assert_eq!(without_numbers(""), "");
    }

    #[test]
    fn a_task_is_ticked_as_it_is_on_disk() {
        let root = std::env::temp_dir().join(format!("recallcraft-tick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let calls = CallStore::new(&root);
        let c = Call { id: "c1".into(), started_ms: 1000, ended_ms: Some(9000), ..Call::default() };
        calls.save(&c).unwrap();
        let t = Task { what: "Send it".into(), who: "Bill".into(), at_ms: 2000, ..Task::default() };
        assert!(tick(&calls, &c, &t).is_err(), "no summary");
        calls.save_digest("c1", &Digest { tasks: vec![t.clone(), Task { what: "Other".into(), ..Task::default() }], ..Digest::default() }).unwrap();
        tick(&calls, &c, &t).unwrap();
        assert_eq!(calls.digest(&c).unwrap().tasks.iter().map(|t| t.done).collect::<Vec<_>>(), [true, false]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
