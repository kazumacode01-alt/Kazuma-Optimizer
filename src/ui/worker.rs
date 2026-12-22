//! Рабочий поток: единственный владелец ядра. Интерфейс шлёт задания и получает готовые данные.
//! Проверка сети, замер прерываний и проверка приложений идут в своих потоках: им ядро нужно только для чтения.

use crate::catalog::{self, Entry, Status, Tweak};
use crate::engine::state::Record;
use crate::engine::system::StartType;
use crate::engine::{Engine, Level, Mode};
use crate::health;
use crate::sys::{CpuCore, Probe, Sys, UpdatesProbe};
use crate::tools::{apps, devices, diag, downloads, frames, input, interrupts, netcheck, release, services, trace};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

/// Быстрая настройка: всё, что отметил человек.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub tweaks: Vec<(&'static str, Option<&'static str>)>,
    /// Службы, которые отключаются.
    pub services: Vec<String>,
    pub devices: Vec<devices::Change>,
    /// Приложения, которые удаляются.
    pub apps: Vec<String>,
    /// Программы, которые скачиваются.
    pub downloads: Vec<&'static str>,
    /// Отключить Защитник: после остальных пунктов компьютер уходит в безопасный режим.
    pub defender: bool,
}

/// Итог быстрой настройки.
#[derive(Clone, Debug, Default)]
pub struct PlanReport {
    pub done: usize,
    pub errors: Vec<(String, String)>,
    /// Компьютер перезагружается в безопасный режим.
    pub restarting: bool,
    /// Защитник ещё не отключён: сначала показаны ошибки остальных пунктов.
    pub defender_waits: bool,
}

pub enum Job {
    Refresh,
    /// Перечитать сведения PowerShell (Защитник, обновления, сеть) и статусы.
    Probe,
    /// Несколько твиков подряд: вариант выбирается из рекомендованных, если не задан.
    Apply(Vec<(&'static str, Option<&'static str>)>),
    Revert(Vec<&'static str>),
    /// Быстрая настройка: точка восстановления, затем всё отмеченное.
    Plan(Box<Plan>),
    /// Перезагрузка в безопасный режим, где программа сама отключит Защитник.
    DefenderOff,
    /// Безопасный режим: отключить Защитник и вернуться к обычной загрузке.
    SafeStep,
    Reboot,
    RestartExplorer,
    Diagnostics,
    LoadServices,
    Services(Vec<(String, StartType)>),
    LoadDevices,
    Devices(Vec<devices::Change>),
    RemoveApps(Vec<String>),
    /// Больше не считать эти приложения вернувшимися.
    KeepApps(Vec<String>),
    /// Больше не напоминать, что эти настройки не действуют.
    KeepLost(Vec<&'static str>),
    /// Прошлые замеры кадров.
    LoadFrames,
    Download(Vec<&'static str>),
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
    /// Статусы пунктов и сведения о компьютере, по которым они получены.
    Views { views: HashMap<&'static str, View>, reboot: bool, explorer: bool, health: Box<health::Report>, probe: Option<Box<Probe>> },
    Progress(String),
    /// Идёт фоновый запрос сведений PowerShell (окно при этом не занято).
    Probing(bool),
    /// Задание выполнено полностью (после него может прийти только обновление состояния).
    Finished,
    Done { ok: usize, errors: Vec<(String, String)>, reverted: bool },
    PlanDone(PlanReport),
    /// Шаг в безопасном режиме закончен: компьютер перезагружается или ошибка.
    SafeDone(Result<(), String>),
    Message(Result<String, String>),
    Diagnostics(Vec<diag::Item>),
    Services(Vec<services::Row>),
    Devices(Vec<devices::Device>, Vec<CpuCore>),
    /// Состояние приложений. `None` — Windows не вернула список.
    AppScan(Option<apps::Scan>),
    /// Приложения, которые удаляла программа, а Windows вернула: ключ и название.
    AppsReturned(Vec<(String, String)>),
    /// Настройки, которые изменили вне программы: пункт и вариант, который был применён.
    Lost(Vec<(&'static str, Option<&'static str>)>),
    /// На GitHub есть выпуск новее этой версии.
    Release(String),
    Download { id: &'static str, done: u64, total: u64 },
    DownloadDone { id: &'static str, error: Option<String> },
    Net(netcheck::Progress),
    NetDone(Box<netcheck::Outcome>),
    Measure(String),
    MeasureDone(Vec<interrupts::Core>, Option<(f64, f64, f64)>, Result<Vec<trace::Driver>, String>),
    /// Все замеры кадров, новый в конце, или почему замер не получился.
    Frames(Result<Vec<frames::Frames>, String>),
    /// Частота мыши. `None` — мышь не двигали.
    Polling(Option<input::Polling>),
}

pub struct Worker {
    jobs: Sender<Job>,
    out: Sender<Event>,
    wake: std::sync::Arc<dyn Fn() + Send + Sync>,
    pub events: Receiver<Event>,
    data_dir: std::path::PathBuf,
    test: bool,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    /// В тестах поток заканчивается раньше процесса: вместе с ядром удаляется его песочница в реестре.
    fn drop(&mut self) {
        if self.test && let Some(thread) = self.thread.take() {
            // Без отправителя заданий поток завершается сам
            self.jobs = channel().0;
            let _ = thread.join();
        }
    }
}

impl Worker {
    pub fn start(mut engine: Engine, mut sys: Sys, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(wake);
        let (jobs, inbox) = channel();
        let (out, events) = channel();
        let (data_dir, test) = (engine.data_dir().to_path_buf(), engine.mode() == Mode::Test);
        let (tx, w) = (out.clone(), wake.clone());
        let thread = std::thread::spawn(move || {
            let tweaks = catalog::all();
            let send = |e: Event| {
                let _ = tx.send(e);
                w();
            };
            // Пункт убрали из программы — возвращаем значения, сохранённые до его применения
            if engine.mode() == Mode::Live {
                let out = catalog::removed::restore(&mut engine, &tweaks);
                let quoted = |t: &String| format!("«{t}»");
                if !out.errors.is_empty() {
                    let lines: Vec<_> = out.errors.iter().map(|(t, e)| format!("{}: {e}", quoted(t))).collect();
                    send(Event::Message(Err(format!("Не удалось вернуть пункты, которых больше нет в программе:\n{}", lines.join("\n")))));
                } else if !out.restored.is_empty() {
                    let names: Vec<_> = out.restored.iter().map(quoted).collect();
                    let mut text = format!("Возвращены исходные значения пунктов, которых больше нет в программе: {}", names.join(", "));
                    if !out.manual.is_empty() {
                        let names: Vec<_> = out.manual.iter().map(quoted).collect();
                        text += &format!(".\nЧасть настроек нужно вернуть вручную, исходные значения записаны в журнал: {}", names.join(", "));
                    }
                    send(Event::Message(Ok(text)));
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
            // Настройки, о сбросе которых окно уже сообщило
            let mut lost: Vec<&'static str> = vec![];
            while let Ok(job) = inbox.recv() {
                let reread = matches!(job, Job::Diagnostics | Job::Probe);
                let refresh = !matches!(job, Job::Diagnostics | Job::Probe | Job::LoadServices | Job::LoadDevices | Job::LoadFrames | Job::KeepApps(_) | Job::KeepLost(_) | Job::Open(_));
                let security = touches_security(&job);
                handle(job, &tweaks, &mut engine, &mut sys, &send);
                if reread {
                    if security {
                        updates = UpdatesProbe::read(&engine);
                    }
                    merge(&mut sys, &updates);
                }
                if refresh || reread {
                    let state = views(&tweaks, &engine, &sys);
                    if probed && reread {
                        find_lost(&tweaks, &mut engine, &sys, &state, &mut lost, true, &send);
                    }
                    send(state);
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
                    let state = views(&tweaks, &engine, &sys);
                    find_lost(&tweaks, &mut engine, &sys, &state, &mut lost, !probed, &send);
                    send(state);
                    if !probed {
                        // Обновление Windows могло вернуть удалённые приложения
                        let list = apps::returned(&engine, &sys);
                        if !list.is_empty() {
                            send(Event::AppsReturned(list));
                        }
                    }
                    probed = true;
                    send(Event::Probing(false));
                }
            }
        });
        Self { jobs, out, wake, events, data_dir, test, thread: Some(thread) }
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

    /// Проверка приложений Windows в своём потоке: занимает несколько секунд, окно при этом не занято.
    pub fn scan_apps(&self, sys: Sys) {
        let (dir, mode) = (self.data_dir.clone(), if self.test { Mode::Test } else { Mode::ReadOnly });
        self.background(move |send| {
            let scan = Engine::new(mode, dir).ok().and_then(|e| apps::scan(&e, &sys));
            send(Event::AppScan(scan));
        });
    }

    /// Номер последнего выпуска программы на GitHub.
    pub fn check_release(&self) {
        let dir = self.data_dir.clone();
        self.background(move |send| {
            if let Some(version) = Engine::new(Mode::ReadOnly, dir).ok().and_then(|e| release::newer(&e)) {
                send(Event::Release(version));
            }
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
            // Ядра и драйверы — за одни и те же секунды
            let drivers = std::thread::spawn(move || trace::measure(seconds));
            let cores = interrupts::measure(seconds);
            let drivers = drivers.join().unwrap_or_else(|_| Err("Замер драйверов прерван".into()));
            send(Event::MeasureDone(cores, interrupts::timer_resolution(), drivers));
        });
    }

    /// Замер кадров CS2: пауза на переключение в игру, затем запись. `applied` — действующие настройки.
    pub fn measure_frames(&self, applied: Vec<String>) {
        let (dir, mode) = (self.data_dir.clone(), if self.test { Mode::Test } else { Mode::ReadOnly });
        self.background(move |send| {
            let run = || {
                let e = Engine::new(mode, dir)?;
                frames::game_running(&e)?;
                for left in (1..=frames::DELAY).rev() {
                    send(Event::Measure(format!("Перейдите в CS2: запись начнётся через {left} с")));
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                send(Event::Measure(format!("Идёт запись кадров · {} с", frames::SECONDS)));
                frames::measure(&e, applied, frames::SECONDS)
            };
            send(Event::Frames(run()));
        });
    }

    /// Частота опроса мыши.
    pub fn measure_mouse(&self) {
        self.background(|send| send(Event::Polling(input::polling(5))));
    }
}

/// Настройки, которые программа применила, а Windows или другая программа вернула. При запуске и повторной проверке
/// (`outside`) новые попадают в напоминание. После собственного задания — нет: один пункт мог изменить другой.
fn find_lost(tweaks: &[Tweak], e: &mut Engine, s: &Sys, state: &Event, shown: &mut Vec<&'static str>, outside: bool, send: &dyn Fn(Event)) {
    let Event::Views { views, .. } = state else { return };
    // В безопасном режиме часть служб и драйверов не запущена: состояние там ничего не доказывает
    if e.mode() == Mode::ReadOnly || s.safe_mode {
        return;
    }
    let now: Vec<_> = tweaks.iter().filter(|t| t.is_tweak()).filter_map(|t| Some((t.id, views.get(t.id)?.status.state))).collect();
    let found = catalog::drift::check(e, &now).and_then(|mut list| {
        if !outside {
            let ours: Vec<&str> = list.extract_if(.., |id| !shown.contains(id)).collect();
            if !ours.is_empty() {
                catalog::drift::forget(e, &ours)?;
            }
        }
        Ok(list)
    });
    match found {
        Ok(list) if list != *shown => {
            let choice = |id: &str| {
                let key = e.record(id)?.choice.as_deref()?;
                tweaks.iter().find(|t| t.id == id)?.choice(key).map(|c| c.key)
            };
            send(Event::Lost(list.iter().map(|id| (*id, choice(id))).collect()));
            *shown = list;
        }
        Ok(_) => {}
        Err(why) => e.log(Level::Warn, format!("Проверка сброшенных настроек: {why}")),
    }
}

/// Задание меняет или перечитывает пункты защиты и обновлений: нужны свежие задачи и обновления.
fn touches_security(job: &Job) -> bool {
    match job {
        Job::Probe | Job::Plan(_) | Job::SafeStep => true,
        Job::Apply(list) => list.iter().any(|(id, _)| id.starts_with("sec.")),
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
        Job::Plan(plan) => {
            let report = run_plan(*plan, tweaks, e, s, send);
            send(Event::PlanDone(report));
        }
        Job::DefenderOff => {
            if let Err(why) = catalog::defender_off_after_restart(e) {
                send(Event::Message(Err(format!("Переход в безопасный режим: {why}"))));
            }
        }
        Job::SafeStep => {
            send(Event::Progress("Отключение Защитника Windows".into()));
            let r = catalog::finish_safe_step(e, s);
            if let Err(why) = &r {
                e.log(Level::Error, format!("Защитник Windows: {why}"));
            }
            send(Event::SafeDone(r));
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
            send(Event::Services(services::rows(e, s)));
        }
        Job::Services(changes) => {
            send(Event::Progress("Службы".into()));
            let r = services::apply(e, &changes);
            send(Event::Message(r.map(|n| format!("Изменено служб: {n}. Действует сразу, отключённые остановлены"))));
            send(Event::Services(services::rows(e, s)));
        }
        Job::LoadDevices => send(Event::Devices(devices::devices(e), crate::sys::cpu_cores())),
        Job::Devices(changes) => {
            send(Event::Progress("Прерывания устройств".into()));
            let r = devices::apply(e, &changes);
            send(Event::Message(r.map(|n| format!("Изменено устройств: {n}. Начнёт действовать после перезагрузки"))));
            send(Event::Devices(devices::devices(e), crate::sys::cpu_cores()));
        }
        Job::RemoveApps(ids) => {
            let out = remove_apps(&ids, e, s, send);
            send(Event::Done { ok: out.removed.len(), errors: out.errors, reverted: false });
        }
        Job::KeepApps(ids) => {
            if let Err(why) = apps::keep(e, &ids) {
                send(Event::Message(Err(why)));
            }
        }
        Job::KeepLost(ids) => {
            if let Err(why) = catalog::drift::forget(e, &ids) {
                send(Event::Message(Err(why)));
            }
        }
        Job::LoadFrames => send(Event::Frames(Ok(frames::history(e)))),
        Job::Download(ids) => {
            download(&ids, e, send);
        }
        Job::Open(target) => {
            if let Err(why) = e.open_item(&target, None) {
                send(Event::Message(Err(why)));
            }
        }
    }
}

fn remove_apps(ids: &[String], e: &mut Engine, s: &Sys, send: &dyn Fn(Event)) -> apps::Outcome {
    e.log(Level::Info, "=== Удаление приложений");
    let mut out = apps::remove(e, s, ids, &|step| send(Event::Progress(step.into())));
    if let Some(scan) = out.scan.take() {
        send(Event::AppScan(Some(scan)));
    }
    out
}

/// Скачивает программы по очереди. Возвращает ошибки.
fn download(ids: &[&'static str], e: &mut Engine, send: &dyn Fn(Event)) -> Vec<(String, String)> {
    let mut errors = vec![];
    for id in ids {
        let Some(app) = downloads::APPS.iter().find(|a| a.id == *id) else { continue };
        send(Event::Progress(format!("Скачивание: {}", app.name)));
        let error = downloads::fetch(e, app, &|done, total| send(Event::Download { id: app.id, done, total })).err();
        errors.extend(error.clone().map(|why| (app.name.to_string(), why)));
        send(Event::DownloadDone { id: app.id, error });
    }
    errors
}

/// Быстрая настройка. Удаление приложений и загрузки идут первыми: твики и отключение служб могут их
/// затронуть. Безопасный режим — последним: там не работают ни драйверы, ни сеть.
fn run_plan(plan: Plan, tweaks: &[Tweak], e: &mut Engine, s: &Sys, send: &dyn Fn(Event)) -> PlanReport {
    e.log(Level::Info, "=== Быстрая настройка «Максимум»");
    send(Event::Progress("Точка восстановления".into()));
    if let Err(why) = e.restore_point("Kazuma Optimizer") {
        e.log(Level::Warn, format!("Точка восстановления не создана: {why}"));
    }
    let mut report = PlanReport::default();
    if !plan.apps.is_empty() {
        let out = remove_apps(&plan.apps, e, s, send);
        report.done += out.removed.len();
        report.errors.extend(out.errors);
    }
    if !plan.downloads.is_empty() {
        let errors = download(&plan.downloads, e, send);
        report.done += plan.downloads.len() - errors.len();
        report.errors.extend(errors);
    }
    let total = plan.tweaks.len();
    let count = std::cell::Cell::new(0);
    let numbered = |event: Event| match event {
        Event::Progress(title) => {
            count.set(count.get() + 1);
            send(Event::Progress(format!("{} из {total}: {title}", count.get())));
        }
        other => send(other),
    };
    if let Event::Done { ok, errors, .. } = run(tweaks, plan.tweaks.into_iter(), false, e, s, &numbered) {
        report.done += ok;
        report.errors.extend(errors);
    }
    if !plan.devices.is_empty() {
        send(Event::Progress("Прерывания устройств и MSI".into()));
        match devices::apply(e, &plan.devices) {
            Ok(_) => report.done += 1,
            Err(why) => report.errors.push(("Прерывания устройств и MSI".into(), why)),
        }
        send(Event::Devices(devices::devices(e), crate::sys::cpu_cores()));
    }
    if !plan.services.is_empty() {
        send(Event::Progress(format!("Отключение служб: {}", plan.services.len())));
        let list: Vec<(String, StartType)> = plan.services.into_iter().map(|n| (n, StartType::Disabled)).collect();
        match services::apply(e, &list) {
            Ok(_) => report.done += 1,
            Err(why) => report.errors.push(("Службы Windows".into(), why)),
        }
        send(Event::Services(services::rows(e, s)));
    }
    if e.explorer_pending {
        send(Event::Progress("Перезапуск Проводника".into()));
        match e.restart_explorer() {
            Ok(()) => e.log(Level::Info, "Проводник перезапущен"),
            Err(why) => report.errors.push(("Перезапуск Проводника".into(), why)),
        }
    }
    if plan.defender {
        // С ошибками компьютер сам не перезагружается: сначала их нужно прочитать
        report.defender_waits = !report.errors.is_empty();
        if report.errors.is_empty() {
            send(Event::Progress("Переход в безопасный режим".into()));
            match catalog::defender_off_after_restart(e) {
                Ok(()) => report.restarting = true,
                Err(why) => {
                    report.defender_waits = true;
                    report.errors.push(("Переход в безопасный режим".into(), why));
                }
            }
        }
    }
    report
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
    Event::Views { views, reboot: e.reboot_needed, explorer: e.explorer_pending, health: Box::new(health::read(e, s)), probe: s.probe.clone().map(Box::new) }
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

        w.send(Job::Apply(vec![("game.timer", None), ("game.hags", None), ("game.cs2.hud", None)]));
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

    /// Настройку изменили вне программы: повторная проверка сообщает о ней, повторное применение снимает напоминание.
    #[test]
    fn settings_changed_outside_are_reported() {
        let mut sb = Sandbox::new();
        let (tweaks, s) = (catalog::all(), Sys::sample());
        let kernel = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\kernel";
        let events = std::cell::RefCell::new(vec![]);
        let send = |e: Event| {
            if let Event::Lost(list) = e {
                events.borrow_mut().push(list);
            }
        };
        let mut shown = vec![];
        let mut check = |e: &mut Engine, outside: bool| {
            let state = views(&tweaks, e, &s);
            find_lost(&tweaks, e, &s, &state, &mut shown, outside, &send);
        };
        run(&tweaks, [("game.timer", None), ("game.hags", None)].into_iter(), false, &mut sb.e, &s, &|_| {});
        check(&mut sb.e, false);
        sb.e.delete_reg(kernel, "SerializeTimerExpiration").unwrap();
        check(&mut sb.e, true);
        assert_eq!(*events.borrow(), [vec![("game.timer", None)]]);
        // Собственное задание программы нового напоминания не создаёт и старого не убирает
        sb.e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", 1).unwrap();
        check(&mut sb.e, false);
        assert_eq!(events.borrow().len(), 1);
        run(&tweaks, [("game.timer", None)].into_iter(), false, &mut sb.e, &s, &|_| {});
        check(&mut sb.e, false);
        assert_eq!(events.borrow().last().unwrap(), &vec![], "напоминание снято");
    }

    /// Быстрая настройка целиком: твики, службы и переход в безопасный режим для Защитника.
    #[test]
    fn plan_applies_everything_and_goes_to_safe_mode_last() {
        let mut sb = Sandbox::new();
        let spooler = r"HKLM\SYSTEM\CurrentControlSet\Services\Spooler";
        sb.e.set_reg(spooler, "Start", 2).unwrap();
        let s = Sys::sample();
        let events = std::cell::RefCell::new(vec![]);
        let send = |e: Event| {
            if let Event::Progress(t) = e {
                events.borrow_mut().push(t);
            }
        };
        let tweaks = catalog::all();
        let plan = Plan { tweaks: vec![("game.timer", None), ("sec.uac", Some("off"))], services: vec!["Spooler".into()], downloads: vec!["autoruns"], defender: true, ..Plan::default() };
        let report = run_plan(plan.clone(), &tweaks, &mut sb.e, &s, &send);
        assert_eq!((report.done, report.errors.len(), report.restarting, report.defender_waits), (4, 0, true, false));
        assert_eq!(sb.e.reg_u32(spooler, "Start"), Some(4));
        assert_eq!(sb.e.reg_u32(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System", "EnableLUA"), Some(0));
        assert!(sb.e.calls.last().unwrap().starts_with("EXEC shutdown /r"), "{:?}", sb.e.calls.last());
        let steps = events.borrow();
        assert!(steps.iter().any(|t| t.starts_with("1 из 2: ")) && steps.last().unwrap() == "Переход в безопасный режим", "{steps:?}");
        drop(steps);

        // Пункт не применился: ошибка показывается, компьютер сам не перезагружается
        sb.e.calls.clear();
        let broken = Plan { tweaks: vec![("game.cs2.hud", Some("max"))], ..plan };
        let report = run_plan(broken, &tweaks, &mut sb.e, &s, &send);
        assert!(report.defender_waits && !report.restarting && report.errors.len() == 1);
        assert!(!sb.e.calls.iter().any(|c| c.contains("shutdown")));
    }
}
