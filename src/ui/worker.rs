//! Рабочий поток: единственный владелец ядра. Интерфейс шлёт задания и получает готовые данные.
//! Проверка сети и замер прерываний идут в своих потоках: им ядро нужно только для чтения.

use crate::catalog::{self, Entry, Status, Tweak};
use crate::engine::state::Record;
use crate::engine::system::StartType;
use crate::engine::{Engine, Level, Mode};
use crate::health;
use crate::sys::{Probe, Sys, UpdatesProbe};
use crate::tools::{apps, devices, diag, downloads, interrupts, netcheck, play, services};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Job {
    Refresh,
    /// Перечитать сведения PowerShell (Защитник, обновления, сеть) и статусы.
    Probe,
    /// Несколько твиков подряд: вариант выбирается из рекомендованных, если не задан.
    Apply(Vec<(&'static str, Option<&'static str>)>),
    Revert(Vec<&'static str>),
    /// Профиль: точка восстановления, затем пункты по порядку.
    Profile(Vec<(&'static str, Option<&'static str>)>),
    Reboot,
    RestartExplorer,
    Diagnostics,
    LoadServices,
    Services(Vec<(String, StartType)>),
    LoadDevices,
    Devices(Vec<devices::Change>),
    LoadApps,
    RemoveApps(apps::Plan),
    Download(Vec<&'static str>),
    Play(play::Options),
    RestoreSession,
    Open(String),
}

/// Параметр реестра твика: что в нём сейчас и что запишет выбранный вариант.
#[derive(Clone, Debug)]
pub struct Change {
    pub key: String,
    pub target: String,
    pub current: String,
    pub ok: bool,
}

/// Что сохранено до первого изменения.
#[derive(Clone, Debug, Default)]
pub struct Saved {
    /// Когда применили («2026-12-11T22:10:05»).
    pub at: String,
    pub registry: usize,
    pub services: usize,
    pub tasks: usize,
    pub boot: usize,
    pub files: usize,
}

impl Saved {
    fn of(r: &Record) -> Self {
        Self {
            at: r.applied_at.clone().unwrap_or_default(),
            registry: r.registry.len() + r.deleted_keys.len(),
            services: r.services.len(),
            tasks: r.tasks.len(),
            boot: r.bcd.len(),
            files: r.files.len(),
        }
    }

    /// «реестр: 4, службы: 2».
    pub fn summary(&self) -> String {
        let parts: Vec<String> = [("реестр", self.registry), ("службы", self.services), ("задачи", self.tasks), ("загрузчик", self.boot), ("файлы", self.files)]
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(name, n)| format!("{name}: {n}"))
            .collect();
        parts.join(", ")
    }
}

/// Всё, что нужно показать про один твик.
pub struct View {
    pub status: Status,
    pub note: Option<String>,
    /// Исходные значения сохранены.
    pub saved: Option<Saved>,
    pub can_revert: bool,
    pub changes: Vec<Change>,
}

pub enum Event {
    Views { views: HashMap<&'static str, View>, reboot: bool, explorer: bool, session: bool, health: Box<health::Report> },
    Progress(String),
    /// Идёт фоновый запрос сведений PowerShell (окно при этом не занято).
    Probing(bool),
    /// Задание выполнено полностью (после него может прийти только обновление состояния).
    Finished,
    Done { ok: usize, errors: Vec<(String, String)>, reverted: bool },
    Message(Result<String, String>),
    Diagnostics(Vec<diag::Item>),
    Services(Vec<services::Row>),
    Devices(Vec<devices::Device>, Vec<usize>),
    Apps { packages: Vec<apps::Package>, edge: bool, onedrive: bool },
    Download { id: &'static str, done: u64, total: u64 },
    DownloadDone { id: &'static str, error: Option<String> },
    Play(play::Stage),
    PlayDone(Result<play::Report, String>),
    Net(netcheck::Progress),
    NetDone(Box<netcheck::Outcome>),
    Measure(String),
    MeasureDone(Vec<interrupts::Core>, Option<(f64, f64, f64)>),
}

pub struct Worker {
    jobs: Sender<Job>,
    out: Sender<Event>,
    wake: std::sync::Arc<dyn Fn() + Send + Sync>,
    pub events: Receiver<Event>,
    data_dir: std::path::PathBuf,
    test: bool,
}

impl Worker {
    pub fn start(mut engine: Engine, mut sys: Sys, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(wake);
        let (jobs, inbox) = channel();
        let (out, events) = channel();
        let (data_dir, test) = (engine.data_dir().to_path_buf(), engine.mode() == Mode::Test);
        let (tx, w) = (out.clone(), wake.clone());
        std::thread::spawn(move || {
            let tweaks = catalog::all();
            let send = |e: Event| {
                let _ = tx.send(e);
                w();
            };
            // Окно закрыли посреди матча — возвращаем временные настройки игрового сеанса
            if play::session_pending(&engine) && !crate::process_running("cs2.exe") && engine.mode() == Mode::Live {
                match play::session_restore(&mut engine) {
                    Ok(_) => send(Event::Message(Ok("Настройки прерванного игрового сеанса возвращены".into()))),
                    Err(e) => send(Event::Message(Err(format!("Игровой сеанс: {e}")))),
                }
            }
            let mut probed = false;
            // Задачи и обновления читаются реже основного отчёта и дописываются в него
            let mut updates: Option<UpdatesProbe> = None;
            let merge = |sys: &mut Sys, u: &Option<UpdatesProbe>| {
                if let (Some(p), Some(u)) = (sys.probe.as_mut(), u) {
                    u.merge_into(p);
                }
            };
            while let Ok(job) = inbox.recv() {
                let reread = matches!(job, Job::Diagnostics | Job::Probe);
                let refresh = !matches!(job, Job::Diagnostics | Job::Probe | Job::LoadServices | Job::LoadDevices | Job::LoadApps | Job::Open(_));
                let security = touches_security(&job);
                handle(job, &tweaks, &mut engine, &mut sys, &send);
                if reread {
                    if security {
                        updates = UpdatesProbe::read(&engine);
                    }
                    merge(&mut sys, &updates);
                }
                if refresh || reread {
                    send(views(&tweaks, &engine, &sys));
                }
                send(Event::Finished);
                // Медленные сведения — после первой быстрой отрисовки и после каждого изменения
                if refresh && (!probed || engine.mode() != Mode::ReadOnly) {
                    send(Event::Probing(true));
                    sys.probe = Probe::read(&engine);
                    if !probed || security {
                        updates = UpdatesProbe::read(&engine);
                    }
                    merge(&mut sys, &updates);
                    probed = true;
                    send(views(&tweaks, &engine, &sys));
                    send(Event::Probing(false));
                }
            }
        });
        Self { jobs, out, wake, events, data_dir, test }
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    fn background(&self, f: impl FnOnce(&dyn Fn(Event)) + Send + 'static) {
        let (out, wake) = (self.out.clone(), self.wake.clone());
        std::thread::spawn(move || {
            f(&|e| {
                let _ = out.send(e);
                wake();
            });
        });
    }

    /// Проверка интернета в своём потоке: ядро «только чтение», ничего не меняет.
    pub fn check_network(&self, seconds: u64) {
        let (dir, mode) = (self.data_dir.clone(), if self.test { Mode::Test } else { Mode::ReadOnly });
        self.background(move |send| {
            let Ok(mut e) = Engine::new(mode, dir) else { return };
            let out = netcheck::run(&mut e, seconds, &|p| send(Event::Net(p)));
            send(Event::NetDone(Box::new(out)));
        });
    }

    /// Замер прерываний и DPC. `delay` — время, чтобы переключиться в игру.
    pub fn measure(&self, seconds: u64, delay: u64) {
        self.background(move |send| {
            for left in (1..=delay).rev() {
                send(Event::Measure(format!("Замер в CS2 начнётся через {left} с")));
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            send(Event::Measure(format!("Идёт замер {} · {seconds} с", if delay > 0 { "в игре" } else { "в простое" })));
            let cores = interrupts::measure(seconds);
            send(Event::MeasureDone(cores, interrupts::timer_resolution()));
        });
    }
}

/// Задание меняет или перечитывает пункты защиты и обновлений: нужны свежие задачи и обновления.
fn touches_security(job: &Job) -> bool {
    match job {
        Job::Probe => true,
        Job::Apply(list) | Job::Profile(list) => list.iter().any(|(id, _)| id.starts_with("sec.")),
        Job::Revert(list) => list.iter().any(|id| id.starts_with("sec.")),
        _ => false,
    }
}

fn handle(job: Job, tweaks: &[Tweak], e: &mut Engine, s: &mut Sys, send: &dyn Fn(Event)) {
    match job {
        Job::Refresh => {}
        Job::Probe => {
            send(Event::Progress("Чтение состояния Windows".into()));
            s.probe = Probe::read(e);
        }
        Job::Apply(list) => send(run(tweaks, list.into_iter(), false, e, s, send)),
        Job::Revert(list) => send(run(tweaks, list.into_iter().map(|id| (id, None)), true, e, s, send)),
        Job::Profile(list) => {
            send(Event::Progress("Точка восстановления".into()));
            if let Err(why) = e.restore_point("Kazuma Optimizer") {
                e.log(Level::Warn, format!("Точка восстановления не создана: {why}"));
            }
            let done = run(tweaks, list.into_iter(), false, e, s, send);
            if e.explorer_pending {
                send(Event::Progress("Перезапуск Проводника".into()));
                let _ = e.restart_explorer();
            }
            send(done);
        }
        Job::Reboot => {
            let r = e.exec_ok("shutdown", &["/r", "/t", "5", "/c", "Kazuma Optimizer: перезагрузка для применения настроек"]);
            if let Err(why) = r {
                send(Event::Message(Err(format!("Перезагрузка: {why}"))));
            }
        }
        Job::RestartExplorer => {
            send(Event::Progress("Перезапуск Проводника".into()));
            send(Event::Message(e.restart_explorer().map(|()| "Проводник перезапущен".into())));
        }
        Job::Diagnostics => {
            send(Event::Progress("Сбор сведений о системе".into()));
            s.probe = Probe::read(e);
            send(Event::Diagnostics(diag::collect(e, s)));
        }
        Job::LoadServices => {
            send(Event::Progress("Чтение служб".into()));
            send(Event::Services(services::rows(e)));
        }
        Job::Services(changes) => {
            send(Event::Progress("Службы".into()));
            let r = services::apply(e, &changes);
            send(Event::Message(r.map(|n| format!("Изменено служб: {n}. Действует сразу, отключённые остановлены"))));
            send(Event::Services(services::rows(e)));
        }
        Job::LoadDevices => send(Event::Devices(devices::devices(e), crate::sys::core_first_threads())),
        Job::Devices(changes) => {
            send(Event::Progress("Прерывания устройств".into()));
            let r = devices::apply(e, &changes);
            send(Event::Message(r.map(|n| format!("Изменено устройств: {n}. Начнёт действовать после перезагрузки"))));
            send(Event::Devices(devices::devices(e), crate::sys::core_first_threads()));
        }
        Job::LoadApps => {
            send(Event::Progress("Чтение списка приложений".into()));
            send(Event::Apps { packages: apps::packages(e), edge: apps::edge_installed(e), onedrive: apps::onedrive_installed() });
        }
        Job::RemoveApps(plan) => {
            e.log(Level::Info, "=== Удаление приложений");
            let errors = apps::run(e, &plan, &|step| send(Event::Progress(step.into())));
            send(Event::Done { ok: usize::from(errors.is_empty()), errors, reverted: false });
            send(Event::Apps { packages: apps::packages(e), edge: apps::edge_installed(e), onedrive: apps::onedrive_installed() });
        }
        Job::Download(ids) => {
            for id in ids {
                let Some(app) = downloads::APPS.iter().find(|a| a.id == id) else { continue };
                send(Event::Progress(format!("Скачивание: {}", app.name)));
                let r = downloads::fetch(e, app, &|done, total| send(Event::Download { id, done, total }));
                send(Event::DownloadDone { id, error: r.err() });
            }
        }
        Job::Play(opts) => {
            send(Event::Progress("Запуск CS2".into()));
            e.log(Level::Info, "=== Запуск CS2");
            let r = play::run(e, s, opts, &|st| send(Event::Play(st)));
            send(Event::PlayDone(r));
        }
        Job::RestoreSession => {
            let r = play::session_restore(e);
            send(Event::Message(r.map(|done| if done { "Настройки сеанса возвращены".into() } else { "Незавершённого сеанса нет — возвращать нечего".into() })));
        }
        Job::Open(target) => {
            if let Err(why) = e.open_item(&target, None) {
                send(Event::Message(Err(why)));
            }
        }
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
        send(Event::Progress(t.title.into()));
        let r = if reverted { catalog::revert(t, e, s) } else { catalog::apply(t, choice.or(t.recommended_for(s)), e, s) };
        match r {
            Ok(()) => ok += 1,
            Err(why) => errors.push((t.title.to_string(), why)),
        }
    }
    Event::Done { ok, errors, reverted }
}

fn change(e: &Engine, x: &Entry) -> Change {
    Change {
        key: format!(r"{}\{}", x.path, x.name),
        target: x.value.as_ref().map_or_else(|| "нет значения".into(), ToString::to_string),
        current: e.reg(&x.path, &x.name).map_or_else(|| "нет значения".into(), |v| v.to_string()),
        ok: x.is_set(e),
    }
}

fn view(t: &Tweak, e: &Engine, s: &Sys) -> View {
    let status = catalog::status(t, e, s);
    let available = t.unavailable(s).is_none();
    let choice = status.choice.or(t.recommended_for(s));
    View {
        note: available.then(|| t.note.and_then(|f| f(e, s))).flatten(),
        saved: e.record(t.id).map(Saved::of),
        can_revert: available && t.can_revert(e),
        changes: if available && t.is_tweak() { t.all_entries(e, s, choice).iter().map(|x| change(e, x)).collect() } else { vec![] },
        status,
    }
}

fn views(tweaks: &[Tweak], e: &Engine, s: &Sys) -> Event {
    let views = tweaks.iter().map(|t| (t.id, view(t, e, s))).collect();
    Event::Views { views, reboot: e.reboot_needed, explorer: e.explorer_pending, session: play::session_pending(e), health: Box::new(health::read(e, s)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::State;
    use crate::engine::tests::Sandbox;
    use std::time::Duration;

    /// События одного задания и состояние после него.
    fn wait(w: &Worker) -> (Vec<Event>, HashMap<&'static str, View>) {
        let (mut seen, mut last) = (vec![], None);
        loop {
            match w.events.recv_timeout(Duration::from_secs(20)).expect("рабочий поток молчит") {
                Event::Views { views, .. } => last = Some(views),
                Event::Finished => return (seen, last.expect("нет состояния")),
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
