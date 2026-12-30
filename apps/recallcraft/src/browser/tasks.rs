//! The owner's tasks from every call, and a task as it's shown on a call's page too.

use std::time::{Duration, Instant};

use egui::RichText;
use recallcraft_model::{Call, Digest, Task, time};
use recallcraft_store::calls::CallStore;

use super::{Action, Page, style};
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

#[cfg(test)]
mod tests {
    use super::*;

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
