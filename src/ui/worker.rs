//! Рабочий поток: единственный владелец ядра. Интерфейс шлёт задания и получает готовые данные.

use crate::catalog::{self, Entry, Status, Tweak};
use crate::engine::Engine;
use crate::sys::Sys;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Job {
    Refresh,
    /// Несколько твиков подряд: вариант выбирается из рекомендованных, если не задан.
    Apply(Vec<(&'static str, Option<&'static str>)>),
    Revert(Vec<&'static str>),
    Reboot,
}

/// Всё, что нужно показать про один твик.
pub struct View {
    pub status: Status,
    pub note: Option<String>,
    /// Исходные значения сохранены: когда применили.
    pub saved: Option<String>,
    pub can_revert: bool,
    pub changes: Vec<String>,
}

pub enum Event {
    Views { views: HashMap<&'static str, View>, reboot: bool },
    Progress(&'static str),
    Done { ok: usize, errors: Vec<(&'static str, String)>, reverted: bool },
}

pub struct Worker {
    jobs: Sender<Job>,
    pub events: Receiver<Event>,
}

impl Worker {
    pub fn start(mut engine: Engine, sys: Sys, wake: impl Fn() + Send + 'static) -> Self {
        let (jobs, inbox) = channel();
        let (out, events) = channel();
        std::thread::spawn(move || {
            let tweaks = catalog::all();
            let send = |e: Event| {
                let _ = out.send(e);
                wake();
            };
            while let Ok(job) = inbox.recv() {
                match job {
                    Job::Refresh => {}
                    Job::Apply(list) => send(run(&tweaks, list.into_iter(), false, &mut engine, &sys, &send)),
                    Job::Revert(list) => send(run(&tweaks, list.into_iter().map(|id| (id, None)), true, &mut engine, &sys, &send)),
                    Job::Reboot => {
                        let r = engine.exec_ok("shutdown", &["/r", "/t", "5", "/c", "Kazuma Optimizer: перезагрузка для применения настроек"]);
                        if let Err(e) = r {
                            send(Event::Done { ok: 0, errors: vec![("Перезагрузка", e)], reverted: false });
                        }
                    }
                }
                let views = tweaks.iter().map(|t| (t.id, view(t, &engine, &sys))).collect();
                send(Event::Views { views, reboot: engine.reboot_needed });
            }
        });
        Self { jobs, events }
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

fn run(
    tweaks: &[Tweak],
    list: impl Iterator<Item = (&'static str, Option<&'static str>)>,
    reverted: bool,
    e: &mut Engine,
    s: &Sys,
    send: &dyn Fn(Event),
) -> Event {
    let (mut ok, mut errors) = (0, vec![]);
    for (id, choice) in list {
        let Some(t) = tweaks.iter().find(|t| t.id == id) else { continue };
        send(Event::Progress(t.title));
        let r = if reverted { catalog::revert(t, e, s) } else { catalog::apply(t, choice.or(t.recommended()), e, s) };
        match r {
            Ok(()) => ok += 1,
            Err(why) => errors.push((t.title, why)),
        }
    }
    Event::Done { ok, errors, reverted }
}

fn change(x: &Entry) -> String {
    match &x.value {
        Some(v) => format!(r"{}\{} = {v}", x.path, x.name),
        None => format!(r"{}\{} — удалить", x.path, x.name),
    }
}

fn view(t: &Tweak, e: &Engine, s: &Sys) -> View {
    let status = catalog::status(t, e, s);
    let available = t.unavailable(s).is_none();
    let choice = status.choice.or(t.recommended());
    View {
        note: available.then(|| t.note.and_then(|f| f(e, s))).flatten(),
        saved: e.record(t.id).map(|r| r.applied_at.clone().unwrap_or_default()),
        can_revert: available && t.can_revert(e),
        changes: if available { t.all_entries(e, s, choice).iter().map(change).collect() } else { vec![] },
        status,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::State;
    use crate::engine::tests::Sandbox;
    use std::time::Duration;

    fn wait(w: &Worker) -> (Vec<Event>, HashMap<&'static str, View>) {
        let mut seen = vec![];
        loop {
            match w.events.recv_timeout(Duration::from_secs(10)).expect("рабочий поток молчит") {
                Event::Views { views, .. } => return (seen, views),
                e => seen.push(e),
            }
        }
    }

    /// Тот же путь, что проходит нажатие на переключатель, но в песочнице.
    #[test]
    fn switch_on_and_back() {
        let mut sb = Sandbox::new();
        let engine = std::mem::replace(&mut sb.e, Sandbox::new().e_only());
        let w = Worker::start(engine, Sys::sample(), || {});
        w.send(Job::Refresh);
        assert_eq!(wait(&w).1["game.timer"].status.state, State::Default);

        w.send(Job::Apply(vec![("game.timer", None), ("game.hags", None), ("game.cs2.video", None)]));
        let (seen, views) = wait(&w);
        assert_eq!(views["game.timer"].status.state, State::Applied);
        assert_eq!(views["game.hags"].status.choice, Some("on"), "без выбора берётся рекомендованный вариант");
        assert!(views["game.timer"].saved.is_some() && views["game.timer"].can_revert);
        let Some(Event::Done { ok: 2, errors, reverted: false }) = seen.last() else { panic!("нет итога") };
        assert!(errors[0].1.contains("CS2 не найдена"));

        w.send(Job::Revert(vec!["game.timer", "game.hags"]));
        let views = wait(&w).1;
        assert_eq!(views["game.timer"].status.state, State::Default);
        assert!(views["game.hags"].saved.is_none());
    }
}
