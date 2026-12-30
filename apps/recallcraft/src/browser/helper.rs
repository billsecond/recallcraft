//! What the window asks of the language model on this computer: a call's summary, an answer. Each
//! is written on a thread of its own, so the window goes on meanwhile and shows how far it is, and
//! each can be given up. What's written is kept with the call; the window reads it from there.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use recallcraft_assist::write_up::Step;
use recallcraft_assist::{Model, Problem};
use recallcraft_engine::assistant::{self, Frame};
use recallcraft_model::Settings;
use recallcraft_store::calls::CallStore;

/// What's asked about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A call's summary.
    Summary(String),
    /// Questions about a call, or (`None`) about a time frame or them all.
    Questions(Option<String>),
}

/// How far it is.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub question: String,
    /// The time it's about, if it's about one.
    pub frame: Option<Frame>,
    pub step: Step,
    /// The answer so far.
    pub text: String,
    /// Finished: why it didn't work, if it didn't.
    pub done: Option<Option<Problem>>,
}

struct Job {
    target: Target,
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Helper {
    jobs: Vec<Job>,
}

fn with<T>(p: &Mutex<Progress>, f: impl FnOnce(&mut Progress) -> T) -> T {
    f(&mut p.lock().unwrap_or_else(PoisonError::into_inner))
}

impl Helper {
    /// Starts writing (nothing, when the same is being written already). `question`, and the time
    /// it's about, are for [`Target::Questions`].
    pub fn start(&mut self, target: Target, question: &str, frame: Option<Frame>, calls: &Path, settings: &Settings, wake: &egui::Context) {
        if self.jobs.iter().any(|j| j.target == target && with(&j.progress, |p| p.done.is_none())) {
            return;
        }
        self.jobs.retain(|j| j.target != target);
        let progress = Arc::new(Mutex::new(Progress { question: question.to_string(), frame: frame.clone(), ..Progress::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        self.jobs.push(Job { target: target.clone(), progress: progress.clone(), stop: stop.clone() });
        let (calls, s, wake, question) = (CallStore::new(calls), settings.clone(), wake.clone(), question.to_string());
        std::thread::spawn(move || {
            let go_on = || !stop.load(Ordering::Relaxed);
            let mut so_far = |t: &str| {
                with(&progress, |p| p.text = t.to_string());
                wake.request_repaint();
                go_on()
            };
            let r = match &target {
                Target::Summary(id) => assistant::summarize(&calls, id, &s, &mut |step| {
                    with(&progress, |p| p.step = step);
                    wake.request_repaint();
                    go_on()
                })
                .map(|_| ()),
                Target::Questions(Some(id)) => assistant::ask_call(&calls, id, &s, &question, &mut so_far).map(|_| ()),
                Target::Questions(None) => match &frame {
                    Some(f) => assistant::ask_frame(&calls, f, &s, &question, &mut so_far).map(|_| ()),
                    None => assistant::ask_all(&calls, &s, &question, &mut so_far).map(|_| ()),
                },
            };
            if let Err(e) = &r {
                log::info!("the language model: {e}");
            }
            with(&progress, |p| p.done = Some(r.err()));
            wake.request_repaint();
        });
    }

    /// Gives up what's being written, or puts away why it didn't work.
    pub fn stop(&mut self, target: &Target) {
        for j in self.jobs.iter().filter(|j| &j.target == target) {
            j.stop.store(true, Ordering::Relaxed);
        }
        self.jobs.retain(|j| &j.target != target);
    }

    /// Lets go of what's finished (true when something was); what didn't work stays, to say why.
    pub fn tidy(&mut self) -> bool {
        let before = self.jobs.len();
        self.jobs.retain(|j| with(&j.progress, |p| !matches!(p.done, Some(None) | Some(Some(Problem::Stopped)))));
        self.jobs.len() != before
    }

    /// How far something is; `None` when it isn't being written (and nothing went wrong).
    pub fn progress(&self, target: &Target) -> Option<Progress> {
        self.jobs.iter().find(|j| &j.target == target).map(|j| with(&j.progress, |p| p.clone()))
    }
}

/// Ollama's models, asked for on a thread of its own.
#[derive(Clone, Default)]
pub struct Models {
    found: Arc<Mutex<Option<Result<Vec<Model>, Problem>>>>,
}

impl Models {
    pub fn look(port: u16, wake: &egui::Context) -> Models {
        let m = Models::default();
        let (found, wake) = (m.found.clone(), wake.clone());
        std::thread::spawn(move || {
            let r = recallcraft_assist::Assistant::new(port).models();
            *found.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
            wake.request_repaint();
        });
        m
    }

    /// None while it's being asked.
    pub fn found(&self) -> Option<Result<Vec<Model>, Problem>> {
        self.found.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn why_it_did_not_work_stays_until_it_is_put_away() {
        let root = std::env::temp_dir().join(format!("recallcraft-helper-{}", std::process::id()));
        let mut h = Helper::default();
        let t = Target::Summary("no-such-call".into());
        assert!(h.progress(&t).is_none());
        h.start(t.clone(), "", None, &root, &Settings::default(), &egui::Context::default());
        let started = Instant::now();
        while h.progress(&t).is_some_and(|p| p.done.is_none()) && started.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        h.tidy();
        assert!(matches!(h.progress(&t).and_then(|p| p.done), Some(Some(Problem::Failed(_)))));
        h.stop(&t);
        assert!(h.progress(&t).is_none());
    }
}
