//! Страницы инструментов.

use super::theme::{self, ACCENT, BAD, DIM, INFO, OK, TEXT, WARN, heading, icon, text};
use super::worker::{Event, Job};
use super::{App, Confirm, Notice, Page, card};
use crate::catalog::{Kind, Tool};
use crate::engine::system::StartType;
use crate::tools::netcheck::{self, Level as NetLevel, PathState, Stats};
use crate::tools::services::{self, Category, FIX_PACKS};
use crate::tools::{apps, devices, diag, downloads, interrupts, play};
use eframe::egui::{self, Align, Color32, Layout, RichText, Ui, vec2};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Default)]
pub struct State {
    pub diag: Option<Vec<diag::Item>>,
    pub journal: Option<Vec<String>>,
    net_running: bool,
    net_progress: Option<netcheck::Progress>,
    net: Option<Box<netcheck::Outcome>>,
    net_details: bool,
    measure_running: Option<String>,
    cores: Option<Vec<interrupts::Core>>,
    timer: Option<(f64, f64, f64)>,
    svc_rows: Option<Vec<services::Row>>,
    svc_tab: usize,
    svc_target: HashMap<String, StartType>,
    svc_filter: String,
    dev_list: Option<Vec<devices::Device>>,
    dev_threads: Vec<usize>,
    dev_plan: Vec<devices::Change>,
    app_list: Option<Vec<apps::Package>>,
    app_checked: HashSet<String>,
    app_edge: (bool, bool),
    app_onedrive: (bool, bool),
    app_remote: bool,
    app_xbox: bool,
    dl: HashMap<&'static str, (u64, u64)>,
    dl_error: HashMap<&'static str, String>,
    dl_done: HashSet<&'static str>,
    play_opts: play::Options,
    play_stage: Option<play::Stage>,
    play_report: Option<Result<play::Report, String>>,
    play_running: bool,
}

/// Строки журнала за сегодня, новые сверху.
pub fn journal(data_dir: &Path) -> Vec<String> {
    let today = &crate::engine::system::local_time()[..10];
    let text = std::fs::read_to_string(data_dir.join("Logs").join(format!("{today}.log"))).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    lines.reverse();
    lines
}

fn loss_color(s: &Stats) -> Color32 {
    match () {
        () if s.loss >= netcheck::LOSS_BAD => BAD,
        () if s.loss >= netcheck::LOSS_OK => WARN,
        () => OK,
    }
}

fn jitter_color(j: u32) -> Color32 {
    match () {
        () if j >= netcheck::JITTER_BAD => BAD,
        () if j >= netcheck::JITTER_WARN => WARN,
        () => OK,
    }
}

fn level_color(l: diag::Level) -> Color32 {
    match l {
        diag::Level::Bad => BAD,
        diag::Level::Warn => WARN,
        diag::Level::Info => INFO,
        diag::Level::Ok => OK,
    }
}

fn level_icon(l: diag::Level) -> &'static str {
    match l {
        diag::Level::Bad => icon::ERROR,
        diag::Level::Warn => icon::WARNING,
        diag::Level::Info => icon::INFO,
        diag::Level::Ok => icon::CHECK,
    }
}

fn start_name(s: StartType) -> &'static str {
    match s {
        StartType::Disabled => "Отключить",
        StartType::Manual => "Вручную",
        StartType::Automatic | StartType::AutomaticDelayed => "Автоматически",
    }
}

fn bytes(n: u64) -> String {
    if n >= 1 << 20 { format!("{:.1} МБ", n as f64 / f64::from(1 << 20)) } else { format!("{} КБ", n >> 10) }
}

impl State {
    pub fn idle(&self) -> bool {
        !self.net_running && self.measure_running.is_none() && !self.play_running
    }

    /// Первое открытие страницы: чтение её данных.
    pub fn enter(&mut self, t: Tool) -> Option<Job> {
        match t {
            Tool::Services if self.svc_rows.is_none() => Some(Job::LoadServices),
            Tool::Devices if self.dev_list.is_none() => Some(Job::LoadDevices),
            Tool::RemoveApps if self.app_list.is_none() => Some(Job::LoadApps),
            _ => None,
        }
    }

    pub fn receive(&mut self, e: Event) -> Option<Notice> {
        match e {
            Event::Diagnostics(items) => self.diag = Some(items),
            Event::Services(rows) => {
                self.svc_rows = Some(rows);
                self.svc_target.clear();
            }
            Event::Devices(list, threads) => {
                self.dev_plan = devices::current(&list);
                self.dev_list = Some(list);
                self.dev_threads = threads;
            }
            Event::Apps { packages, edge, onedrive } => {
                self.app_checked = packages.iter().filter(|p| !apps::basic(&p.name)).map(|p| p.name.clone()).collect();
                self.app_list = Some(packages);
                self.app_edge = (edge, false);
                self.app_onedrive = (onedrive, false);
            }
            Event::Download { id, done, total } => {
                self.dl.insert(id, (done, total));
            }
            Event::DownloadDone { id, error } => {
                self.dl.remove(id);
                match error {
                    Some(e) => {
                        self.dl_error.insert(id, e);
                    }
                    None => {
                        self.dl_error.remove(id);
                        self.dl_done.insert(id);
                    }
                }
            }
            Event::Play(stage) => {
                self.play_running = true;
                self.play_stage = Some(stage);
            }
            Event::PlayDone(r) => {
                self.play_running = false;
                self.play_stage = None;
                let note = r.as_ref().err().map(|e| Notice::Error(e.clone()));
                self.play_report = Some(r);
                return note;
            }
            Event::Net(p) => self.net_progress = Some(p),
            Event::NetDone(out) => {
                self.net_running = false;
                self.net_progress = None;
                self.net = Some(out);
            }
            Event::Measure(text) => self.measure_running = Some(text),
            Event::MeasureDone(cores, timer) => {
                self.measure_running = None;
                self.cores = Some(cores);
                self.timer = timer;
            }
            _ => {}
        }
        None
    }
}

impl App {
    pub(super) fn tool_page(&mut self, ui: &mut Ui, t: Tool) {
        if let Some(tw) = self.tweaks.iter().find(|x| x.kind == Kind::Page(t)) {
            ui.add(egui::Label::new(text(tw.details, 14.0, DIM)).wrap());
        }
        match t {
            Tool::NetCheck => self.netcheck(ui),
            Tool::Play => self.play(ui),
            Tool::Services => self.services(ui),
            Tool::Devices => self.devices(ui),
            Tool::Interrupts => self.interrupts(ui),
            Tool::RemoveApps => self.remove_apps(ui),
            Tool::Downloads => self.downloads(ui),
        }
    }

    // ----- Диагностика -----

    pub(super) fn diagnostics(&mut self, ui: &mut Ui) {
        let mut refresh = false;
        let mut open = None;
        let Some(items) = self.tools.diag.clone() else {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text("Собираю сведения о системе…", 14.0, DIM));
                });
            });
            return;
        };
        let warn = items.iter().filter(|i| i.level <= diag::Level::Warn).count();
        ui.horizontal(|ui| {
            let (msg, color) = if warn == 0 { ("Замечаний нет — всё, что проверяет программа, в порядке.".to_string(), OK) } else { (format!("Замечаний: {warn}. Нажмите «Открыть», чтобы перейти к пункту, который это исправляет."), WARN) };
            ui.label(text(msg, 14.5, color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                refresh = theme::button(ui, "Проверить заново", self.busy.is_none()).clicked();
            });
        });
        let mut groups: Vec<&str> = vec![];
        for i in &items {
            if !groups.contains(&i.group) {
                groups.push(i.group);
            }
        }
        for g in groups {
            let mut list: Vec<&diag::Item> = items.iter().filter(|i| i.group == g).collect();
            list.sort_by_key(|i| i.level);
            card(ui, |ui| {
                ui.label(heading(g, 16.0));
                for it in list {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(level_icon(it.level)).font(theme::icons(14.0)).color(level_color(it.level)));
                        ui.label(text(&it.title, 14.0, TEXT));
                        ui.label(text(&it.value, 14.0, level_color(it.level)));
                        if let Some(id) = it.tweak {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Открыть").clicked() {
                                    open = Some(id);
                                }
                            });
                        }
                    });
                    if !it.advice.is_empty() && it.level != diag::Level::Ok {
                        ui.horizontal(|ui| {
                            ui.add_space(26.0);
                            ui.add(egui::Label::new(text(&it.advice, 13.0, DIM)).wrap());
                        });
                    }
                }
            });
        }
        if refresh {
            self.tools.diag = None;
            self.start(Job::Diagnostics);
        }
        if let Some(id) = open {
            match self.tweak(id).map(|t| t.kind) {
                Some(Kind::Page(tool)) => self.go(Page::Tool(tool)),
                _ => self.expand(id),
            }
        }
    }

    // ----- Проверка интернета -----

    fn netcheck(&mut self, ui: &mut Ui) {
        let running = self.tools.net_running;
        let mut start = None;
        ui.horizontal(|ui| {
            if theme::primary(ui, "Проверить (1 минута)", !running).clicked() {
                start = Some(60);
            }
            if theme::button(ui, "Долгая проверка (5 минут)", !running).on_hover_text("Если потери то есть, то нет").clicked() {
                start = Some(300);
            }
        });
        if let Some(s) = start {
            self.tools.net_running = true;
            self.tools.net_progress = None;
            self.worker.check_network(s);
        }
        if running {
            card(ui, |ui| {
                let p = self.tools.net_progress.clone().unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text(&p.phase, 14.0, TEXT));
                    if let Some(l) = p.loss {
                        ui.label(text(format!("потери до Valve сейчас: {l:.1} %"), 14.0, if l >= netcheck::LOSS_OK { WARN } else { OK }));
                    }
                });
                theme::progress(ui, p.part);
            });
        }
        let Some(out) = self.tools.net.clone() else {
            if !running {
                card(ui, |ui| {
                    ui.label(text("Проверка шлёт пинги каждые 0,4 секунды (около 10 КБ/с) и не мешает игре. Прав администратора не нужно.", 14.0, DIM));
                });
            }
            return;
        };
        let v = &out.verdict;
        let color = match v.level {
            NetLevel::Good => OK,
            NetLevel::Warn => WARN,
            NetLevel::Bad => BAD,
        };
        egui::Frame::new().fill(color.gamma_multiply(0.14)).corner_radius(12.0).inner_margin(18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(heading(&v.title, 20.0).color(color));
            if !v.place.is_empty() {
                ui.add(egui::Label::new(text(&v.place, 14.5, TEXT)).wrap());
            }
            for a in &v.advice {
                ui.horizontal(|ui| {
                    ui.label(text("•", 14.0, color));
                    ui.add(egui::Label::new(text(a, 14.0, TEXT)).wrap());
                });
            }
        });
        let c = &out.connection;
        let kind = if c.wifi {
            format!("Wi-Fi{}", c.signal.map(|s| format!(", сигнал {s} %")).unwrap_or_default())
        } else {
            format!("кабель{}", if c.speed_mbps > 0 { format!(", {} Мбит/с", c.speed_mbps) } else { String::new() })
        };
        let d = &out.data;
        card(ui, |ui| {
            ui.label(text(format!("Подключение: {kind}. Трафик во время проверки: приём {:.1}, отдача {:.1} Мбит/с{}", d.down_mbps, d.up_mbps, if d.game_running { " (CS2 запущена)" } else { "" }), 13.0, DIM));
            egui::Grid::new("net").num_columns(4).spacing(vec2(26.0, 8.0)).show(ui, |ui| {
                for h in ["", "потери", "пинг", "скачки"] {
                    ui.label(text(h, 12.5, DIM));
                }
                ui.end_row();
                let row = |ui: &mut Ui, name: String, s: Option<&Stats>| {
                    ui.label(text(name, 14.0, TEXT));
                    match s {
                        None => {
                            ui.label(text("нет данных", 13.0, DIM));
                            ui.label("");
                            ui.label("");
                        }
                        Some(s) if s.loss >= 100.0 => {
                            ui.label(text("не отвечает на пинг", 13.0, DIM));
                            ui.label("");
                            ui.label("");
                        }
                        Some(s) => {
                            ui.label(text(format!("{:.1} %", s.loss), 14.0, loss_color(s)));
                            ui.label(text(s.ping.map_or("—".into(), |p| format!("{p} мс")), 14.0, TEXT));
                            let j = s.jitter.unwrap_or(0);
                            ui.label(text(format!("+{j} мс"), 14.0, jitter_color(j)));
                        }
                    }
                    ui.end_row();
                };
                row(ui, "Роутер".into(), d.router.as_ref());
                row(ui, format!("Провайдер{}", out.isp.map(|i| format!(" ({i})")).unwrap_or_default()), d.isp.as_ref());
                row(ui, format!("Ближайший адрес ({})", netcheck::NEAR), d.near.as_ref());
                for r in &d.regions {
                    row(ui, format!("Valve: {}", r.name), Some(&r.stats));
                }
            });
        });
        card(ui, |ui| {
            ui.label(heading("Путь до серверов", 16.0));
            let mut shown: Vec<(String, Vec<String>)> = vec![];
            for p in out.paths.iter().filter(|p| p.kind == "valve") {
                let chain = netcheck::format_chain(&p.chain);
                match shown.iter_mut().find(|s| s.0 == chain) {
                    Some(s) => s.1.push(p.name.clone()),
                    None => shown.push((chain, vec![p.name.clone()])),
                }
            }
            for (chain, names) in shown {
                ui.add(egui::Label::new(text(format!("{}: {chain}", names.join(", ")), 14.0, TEXT)).wrap());
            }
            for p in out.paths.iter().filter(|p| p.kind == "near") {
                ui.label(text(format!("{}: {}", p.name, netcheck::format_chain(&p.chain)), 13.0, DIM));
            }
            if let Some(ext) = &out.external {
                ui.label(text(format!("Внешний адрес: {ext}{}", out.external_net.as_ref().map(|n| format!(" ({n})")).unwrap_or_default()), 13.0, DIM));
            }
            let trend = out.previous_loss.map(|p| format!(" Потери: было {p:.1} %, стало {:.1} %.", v.loss)).unwrap_or_default();
            let (msg, col) = match out.comparison.state {
                PathState::First => ("Путь запомнен. При следующей проверке программа скажет, изменился ли он.".to_string(), DIM),
                PathState::Same => (format!("С прошлой проверки ({}) путь не изменился.{trend}", out.since), TEXT),
                PathState::Nodes => (format!("С прошлой проверки ({}) сети те же, но часть узлов другая: обычно это балансировка внутри магистрали.{trend}", out.since), TEXT),
                PathState::Networks => (format!("С прошлой проверки ({}) путь изменился.{trend}", out.since), WARN),
            };
            ui.add(egui::Label::new(text(msg, 14.0, col)).wrap());
            for (name, old, new) in &out.comparison.changes {
                ui.label(text(format!("{name}: было {} → стало {}", netcheck::format_chain(old), netcheck::format_chain(new)), 13.0, DIM));
            }
            if out.ip_changed {
                ui.label(text("Внешний адрес сменился: провайдер выдал новое подключение.", 13.0, DIM));
            }
        });
        let mut copy = false;
        let mut router = None;
        ui.horizontal(|ui| {
            copy = theme::icon_button(ui, icon::COPY, "Скопировать текст для провайдера", true).clicked();
            if let Some(g) = out.connection.gateway
                && theme::icon_button(ui, icon::GLOBE, "Страница роутера", true).on_hover_text("Там можно переподключить интернет").clicked()
            {
                router = Some(format!("http://{g}"));
            }
            let label = if self.tools.net_details { "Скрыть узлы пути" } else { "Все узлы пути" };
            if theme::button(ui, label, out.main.is_some()).clicked() {
                self.tools.net_details = !self.tools.net_details;
            }
        });
        if copy {
            ui.ctx().copy_text(out.report.clone());
            self.notice = Some(Notice::Ok("Текст скопирован — вставьте его в чат поддержки провайдера (Ctrl+V)".into()));
        }
        if let Some(url) = router {
            self.start(Job::Open(url));
        }
        if self.tools.net_details
            && let Some(m) = &out.main
        {
            card(ui, |ui| {
                ui.label(heading(format!("Все узлы до Valve: {} ({})", m.name, m.dest), 15.0));
                egui::Grid::new("hops").num_columns(5).spacing(vec2(22.0, 6.0)).show(ui, |ui| {
                    for h in ["№", "адрес", "сеть", "пинг", "потери"] {
                        ui.label(text(h, 12.5, DIM));
                    }
                    ui.end_row();
                    for (i, h) in m.hops.iter().enumerate() {
                        let mark = out.loss_point == Some(i);
                        ui.label(text(h.ttl.to_string(), 13.0, DIM));
                        match &h.address {
                            None => {
                                ui.label(text("узел не отвечает на пинг", 13.0, DIM));
                                ui.label("");
                                ui.label("");
                                ui.label("");
                            }
                            Some(a) => {
                                ui.label(RichText::new(a).monospace().size(12.5).color(if mark { WARN } else { TEXT }));
                                let net = if Some(a.as_str()) == out.connection.gateway.map(|g| g.to_string()).as_deref() { "ваш роутер".into() } else { h.net.clone().unwrap_or_else(|| "точка обмена трафиком".into()) };
                                ui.label(text(net, 13.0, TEXT));
                                ui.label(text(h.ms.map_or("—".into(), |m| format!("{m} мс")), 13.0, TEXT));
                                let s = h.stats.as_ref();
                                ui.label(text(s.map_or("—".into(), |s| format!("{:.1} %", s.loss)), 13.0, s.map_or(DIM, loss_color)));
                            }
                        }
                        ui.end_row();
                    }
                });
                let point = out.loss_point.and_then(|i| m.hops.get(i));
                let msg = match point {
                    Some(p) => format!("Похоже, теряется начиная с узла {} ({}): потери есть на нём и на всех узлах после него.", p.address.clone().unwrap_or_default(), p.net.clone().unwrap_or_else(|| "роутер".into())),
                    None => "Потерь на этом пути слишком мало, чтобы назвать виновный узел. Если они то есть, то нет — запустите долгую проверку.".into(),
                };
                ui.add(egui::Label::new(text(msg, 13.5, if point.is_some() { WARN } else { DIM })).wrap());
                ui.add(egui::Label::new(text("Как читать: потери на одном узле посередине ничего не значат — он просто лениво отвечает на пинг. Настоящие потери видны на узле и на всех строках ниже. Путь самой игры показывает команда консоли CS2 net_print_sdr_ping_times.", 13.0, DIM)).wrap());
            });
        }
        if out.history.len() > 1 {
            card(ui, |ui| {
                ui.label(heading("Прошлые проверки", 15.0));
                for h in out.history.iter().rev().skip(1).take(6) {
                    let c = match h.level.as_str() {
                        "good" => OK,
                        "warn" => WARN,
                        _ => BAD,
                    };
                    ui.label(text(format!("{}   потери {:.1} %   пинг {}", h.time, h.loss, h.ping.map_or("—".into(), |p| format!("{p} мс"))), 13.5, c));
                }
            });
        }
    }

    // ----- Запуск CS2 -----

    fn play(&mut self, ui: &mut Ui) {
        let running = self.tools.play_running;
        let locked = self.busy.is_some() || running;
        let admin = !self.read_only;
        card(ui, |ui| {
            ui.label(heading("Что сделать перед матчем", 16.0));
            let o = &mut self.tools.play_opts;
            ui.add_enabled_ui(!running, |ui| {
                ui.checkbox(&mut o.check, text("Проверить сеть (20 секунд) и подобрать сглаживание потерь", 14.0, TEXT));
                ui.add_enabled_ui(admin, |ui| {
                    ui.checkbox(&mut o.services, text("Поставить на паузу фоновые службы: поиск, печать, обновления, диагностику", 14.0, TEXT));
                    ui.checkbox(&mut o.wifi, text("Wi-Fi без фонового поиска сетей (только при игре по Wi-Fi)", 14.0, TEXT));
                    ui.checkbox(&mut o.idle, text("Процессор без простоя (C-states) — экстрим, +5 °C, не для ноутбуков", 14.0, TEXT));
                });
            });
            if !admin {
                ui.label(text("Без прав администратора доступна только проверка сети и «чёрный ящик».", 13.0, WARN));
            }
            ui.add(egui::Label::new(text("После выхода из игры службы, Wi-Fi и простой процессора возвращаются сами. Если окно закрыть посреди матча — при следующем входе в Windows. Сглаживание остаётся до «Вернуть как было»; клавиша F9 в игре переключает его 0 → 1 → 2.", 13.0, DIM)).wrap());
            ui.horizontal(|ui| {
                let label = if crate::process_running("cs2.exe") { "Включить «чёрный ящик» для запущенной CS2" } else { "Запустить CS2" };
                if theme::primary(ui, label, !locked && self.sys.cs2.is_some()).clicked() {
                    self.tools.play_report = None;
                    self.tools.play_running = true;
                    let opts = self.tools.play_opts;
                    self.start(Job::Play(opts));
                }
                if self.sys.cs2.is_none() {
                    ui.label(text("CS2 не найдена в библиотеках Steam.", 13.5, WARN));
                }
            });
        });
        match &self.tools.play_stage {
            Some(play::Stage::Checking(p)) => {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(text(&p.phase, 14.0, TEXT));
                    });
                    theme::progress(ui, p.part);
                });
            }
            Some(play::Stage::Checked { verdict, buffer, why }) => {
                card(ui, |ui| {
                    ui.label(heading(&verdict.title, 16.0));
                    ui.label(text(format!("Сглаживание: {buffer} — {why}."), 14.0, TEXT));
                });
            }
            Some(play::Stage::Waiting) => {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(text("Запускаю CS2 через Steam и жду игру (до 4 минут)…", 14.0, TEXT));
                    });
                });
            }
            Some(play::Stage::Playing(l)) => {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon::PLAY).font(theme::icons(16.0)).color(OK));
                        ui.label(heading("«Чёрный ящик» пишет матч", 16.0));
                    });
                    ui.label(text(format!("Игра идёт {} мин {} с. Потери до Valve в эту минуту: {:.1} %.", l.seconds / 60, l.seconds % 60, l.loss_now), 14.0, TEXT));
                    if let Some(s) = &l.server {
                        ui.label(text(format!("Сервер: {s}"), 14.0, TEXT));
                    }
                    ui.label(text("Окно можно свернуть: процессор оно почти не нагружает. Отчёт появится после выхода из игры.", 13.0, DIM));
                });
            }
            None => {}
        }
        if let Some(r) = &self.tools.play_report {
            card(ui, |ui| match r {
                Ok(rep) => {
                    ui.label(heading("Итог матча", 17.0));
                    for n in &rep.notes {
                        ui.add(egui::Label::new(text(n, 13.5, DIM)).wrap());
                    }
                    for l in &rep.summary {
                        ui.add(egui::Label::new(text(l, 14.0, TEXT)).wrap());
                    }
                    if let Some(f) = &rep.file {
                        ui.label(text(format!("Подробности по минутам: {}", f.display()), 13.0, DIM));
                    }
                }
                Err(e) => {
                    ui.label(text(e, 14.0, BAD));
                }
            });
        }
    }

    // ----- Службы -----

    fn services(&mut self, ui: &mut Ui) {
        let Some(rows) = self.tools.svc_rows.clone() else {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text("Читаю список служб…", 14.0, DIM));
                });
            });
            return;
        };
        let locked = self.locked();
        const TABS: [&str; 4] = ["Рекомендуемые к отключению", "Остальные", "Критические", "Исправления"];
        ui.horizontal(|ui| {
            for (i, t) in TABS.iter().enumerate() {
                let count = match i {
                    0 => rows.iter().filter(|r| r.category == Category::Recommended).count(),
                    1 => rows.iter().filter(|r| r.category == Category::Other).count(),
                    2 => rows.iter().filter(|r| r.category == Category::Critical).count(),
                    _ => FIX_PACKS.len(),
                };
                if ui.selectable_label(self.tools.svc_tab == i, text(format!("{t} ({count})"), 14.0, TEXT)).clicked() {
                    self.tools.svc_tab = i;
                }
            }
        });
        if self.tools.svc_tab == 3 {
            let mut job = None;
            ui.label(text("Если после отключения служб что-то перестало работать — включите нужный набор. Службы станут «Автоматически».", 14.0, DIM));
            for p in &FIX_PACKS {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(heading(p.name, 15.0));
                            ui.label(text(format!("{} · {}", p.what, p.services.join(", ")), 13.0, DIM));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::button(ui, "Включить набор", !locked).clicked() {
                                job = Some(Job::Services(p.services.iter().map(|s| (s.to_string(), StartType::Automatic)).collect()));
                            }
                        });
                    });
                });
            }
            if let Some(j) = job {
                self.start(j);
            }
            return;
        }
        let cat = [Category::Recommended, Category::Other, Category::Critical][self.tools.svc_tab];
        let pending = self.tools.svc_target.len();
        let mut apply = false;
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.tools.svc_filter).hint_text("Поиск службы").desired_width(220.0));
            if cat == Category::Recommended && theme::button(ui, "Отметить все к отключению", true).clicked() {
                for r in rows.iter().filter(|r| r.category == Category::Recommended && r.start != Some(4)) {
                    self.tools.svc_target.insert(r.name.clone(), StartType::Disabled);
                }
            }
            if pending > 0 && theme::button(ui, "Сбросить отметки", true).clicked() {
                self.tools.svc_target.clear();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                apply = theme::primary(ui, format!("Применить ({pending})"), !locked && pending > 0).clicked();
            });
        });
        if cat == Category::Critical {
            ui.label(text("Эти службы нужны Windows, сети, звуку и обновлениям. Менять их тип запуска не стоит.", 13.5, WARN));
        }
        let q = self.tools.svc_filter.to_lowercase();
        card(ui, |ui| {
            egui::Grid::new("svc").num_columns(4).striped(false).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                for h in ["Служба", "Состояние", "Запуск", "Изменить на"] {
                    ui.label(text(h, 12.5, DIM));
                }
                ui.end_row();
                for r in rows.iter().filter(|r| r.category == cat && (q.is_empty() || r.name.to_lowercase().contains(&q) || r.display.to_lowercase().contains(&q))) {
                    ui.vertical(|ui| {
                        ui.set_max_width(420.0);
                        ui.label(text(&r.display, 13.5, TEXT)).on_hover_text(if r.description.is_empty() { r.name.clone() } else { format!("{}\n\n{}", r.name, r.description) });
                        let extra = if r.instances.len() > 1 { format!(" · копий: {}", r.instances.len()) } else { String::new() };
                        ui.label(text(format!("{}{extra}", r.name), 11.5, DIM));
                    });
                    let state = if r.instances.len() > 1 { format!("{}/{} работают", r.running, r.instances.len()) } else if r.running > 0 { "работает".into() } else { "остановлена".into() };
                    ui.label(text(state, 13.0, if r.running > 0 { OK } else { DIM }));
                    ui.label(text(services::start_label(r.start), 13.0, if r.start == Some(4) { WARN } else { TEXT }));
                    let current = self.tools.svc_target.get(&r.name).copied();
                    let mut sel = current;
                    egui::ComboBox::from_id_salt(("svc", &r.name)).width(150.0).selected_text(sel.map_or("не менять", start_name)).show_ui(ui, |ui| {
                        ui.selectable_value(&mut sel, None, "не менять");
                        for s in [StartType::Disabled, StartType::Manual, StartType::Automatic] {
                            ui.selectable_value(&mut sel, Some(s), start_name(s));
                        }
                    });
                    if sel != current {
                        match sel {
                            Some(s) => {
                                self.tools.svc_target.insert(r.name.clone(), s);
                            }
                            None => {
                                self.tools.svc_target.remove(&r.name);
                            }
                        }
                    }
                    ui.end_row();
                }
            });
        });
        if apply {
            let list: Vec<(String, StartType)> = self.tools.svc_target.iter().map(|(k, v)| (k.clone(), *v)).collect();
            let disable = list.iter().filter(|x| x.1 == StartType::Disabled).count();
            self.confirm = Some(Confirm::Tool {
                title: format!("Изменить службы ({})?", list.len()),
                body: format!("Отключить: {disable}, остальные — вручную или автоматически. Исходный тип запуска каждой службы сохраняется — его вернёт «Вернуть как было» → «Службы Windows»."),
                button: "Применить",
                job: Box::new(Some(Job::Services(list))),
            });
        }
    }

    // ----- Прерывания устройств -----

    fn devices(&mut self, ui: &mut Ui) {
        let Some(list) = self.tools.dev_list.clone() else {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text("Читаю устройства…", 14.0, DIM));
                });
            });
            return;
        };
        let threads = self.tools.dev_threads.clone();
        let locked = self.locked();
        let changed = self.tools.dev_plan != devices::current(&list);
        let mut apply = false;
        ui.horizontal(|ui| {
            if theme::button(ui, "Расставить автоматически", true).on_hover_text("Ядро 0 — для таймера и системы, устройства — на другие физические ядра").clicked() {
                self.tools.dev_plan = devices::auto_plan(&list, &threads);
                for d in list.iter().filter(|d| d.kind == devices::Kind::Storage) {
                    self.tools.dev_plan.push(devices::Change { key: d.key.clone(), msi: d.msi.unwrap_or(false), core: d.core });
                }
            }
            if changed && theme::button(ui, "Как сейчас", true).clicked() {
                self.tools.dev_plan = devices::current(&list);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                apply = theme::primary(ui, "Применить", !locked && changed).clicked();
            });
        });
        if list.is_empty() {
            card(ui, |ui| {
                ui.label(text("Подходящих устройств PCI не найдено.", 14.0, DIM));
            });
            return;
        }
        card(ui, |ui| {
            egui::Grid::new("dev").num_columns(4).spacing(vec2(18.0, 8.0)).show(ui, |ui| {
                for h in ["Устройство", "Тип", "MSI", "Ядро"] {
                    ui.label(text(h, 12.5, DIM));
                }
                ui.end_row();
                for d in &list {
                    let Some(c) = self.tools.dev_plan.iter_mut().find(|c| c.key == d.key) else { continue };
                    ui.vertical(|ui| {
                        ui.set_max_width(440.0);
                        ui.label(text(&d.name, 13.5, TEXT));
                        let now = format!("сейчас: MSI {}, {}", match d.msi {
                            Some(true) => "вкл",
                            Some(false) => "выкл",
                            None => "по умолчанию",
                        }, match (d.core, d.custom_mask) {
                            (_, true) => "несколько ядер".into(),
                            (Some(x), _) => format!("ядро {x}"),
                            (None, _) => "все ядра".into(),
                        });
                        ui.label(text(now, 11.5, DIM));
                    });
                    ui.label(text(d.kind.label(), 13.0, TEXT));
                    ui.checkbox(&mut c.msi, "");
                    let label = c.core.map_or("Все ядра".into(), |x| format!("Ядро {x}"));
                    egui::ComboBox::from_id_salt(("core", &d.key)).width(110.0).selected_text(label).show_ui(ui, |ui| {
                        ui.selectable_value(&mut c.core, None, "Все ядра");
                        for t in &threads {
                            ui.selectable_value(&mut c.core, Some(*t), format!("Ядро {t}"));
                        }
                    });
                    ui.end_row();
                }
            });
        });
        ui.add(egui::Label::new(text("Номера — первые потоки физических ядер. Настройка интервала прерываний USB и сети (IMOD) через RWEverything в этой версии не переносится: она пишет прямо в регистры устройств через сторонний драйвер.", 13.0, DIM)).wrap());
        if apply {
            let plan = self.tools.dev_plan.clone();
            self.confirm = Some(Confirm::Tool {
                title: "Применить привязку прерываний?".into(),
                body: "Изменения вступят в силу после перезагрузки. Исходные значения сохраняются — их вернёт «Вернуть как было» → «Прерывания устройств и MSI». Если после перезагрузки устройство перестало работать, верните как было.".into(),
                button: "Применить",
                job: Box::new(Some(Job::Devices(plan))),
            });
        }
    }

    // ----- Замер прерываний -----

    fn interrupts(&mut self, ui: &mut Ui) {
        let running = self.tools.measure_running.clone();
        let mut start = None;
        ui.horizontal(|ui| {
            if theme::primary(ui, "Замер в простое (10 с)", running.is_none()).clicked() {
                start = Some((10, 0));
            }
            if theme::button(ui, "Замер в игре (5 + 20 с)", running.is_none()).on_hover_text("Запустите CS2 заранее, нажмите и за 5 секунд переключитесь в игру").clicked() {
                start = Some((20, 5));
            }
        });
        if let Some((s, d)) = start {
            self.tools.measure_running = Some("Подготовка".into());
            self.worker.measure(s, d);
        }
        if let Some(t) = running {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text(t, 14.0, TEXT));
                });
            });
        }
        let timer = self.tools.timer.or_else(interrupts::timer_resolution);
        if let Some((coarse, fine, cur)) = timer {
            ui.label(text(format!("Системный таймер сейчас: {cur:.2} мс (самый точный — {fine:.2} мс, по умолчанию — {coarse:.2} мс)"), 14.0, if cur <= 0.75 { WARN } else { TEXT }));
        }
        let Some(cores) = self.tools.cores.clone() else { return };
        let (top, verdict, ok) = interrupts::verdict(&cores);
        let max = cores.iter().map(|c| c.dpc + c.isr).fold(0.5f64, f64::max);
        card(ui, |ui| {
            ui.label(text(verdict, 14.5, if ok { OK } else { WARN }));
            egui::Grid::new("irq").num_columns(6).spacing(vec2(18.0, 6.0)).show(ui, |ui| {
                for h in ["Ядро", "Загрузка", "DPC + ISR", "", "DPC/с", "Прерываний/с"] {
                    ui.label(text(h, 12.5, DIM));
                }
                ui.end_row();
                for c in &cores {
                    let hot = Some(c.cpu) == top && c.dpc + c.isr > 0.3;
                    ui.label(text(if c.cpu == 0 { "0 · таймер".into() } else { c.cpu.to_string() }, 13.5, if hot { WARN } else { TEXT }));
                    ui.label(text(format!("{:.0} %", c.busy), 13.0, TEXT));
                    ui.label(text(format!("{:.2} % + {:.2} %", c.dpc, c.isr), 13.0, if hot { WARN } else { TEXT }));
                    theme::bar(ui, ((c.dpc + c.isr) / max) as f32, if hot { WARN } else { ACCENT }, 160.0);
                    ui.label(text(format!("{:.0}", c.dpc_rate), 13.0, DIM));
                    ui.label(text(format!("{:.0}", c.int_rate), 13.0, DIM));
                    ui.end_row();
                }
            });
            ui.add(egui::Label::new(text("Нормально — доли процента. Если одно ядро заметно нагружено сильнее других, на нём собралось слишком много устройств — разнесите их на странице «Прерывания и MSI». Ядро 0 обслуживает системный таймер.", 13.0, DIM)).wrap());
        });
    }

    // ----- Удаление приложений -----

    fn remove_apps(&mut self, ui: &mut Ui) {
        let Some(list) = self.tools.app_list.clone() else {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text("Читаю список приложений (несколько секунд)…", 14.0, DIM));
                });
            });
            return;
        };
        let locked = self.locked();
        card(ui, |ui| {
            ui.label(heading("Вместе с приложениями", 15.0));
            let (edge, _) = self.tools.app_edge;
            ui.add_enabled_ui(edge, |ui| {
                ui.checkbox(&mut self.tools.app_edge.1, text(if edge { "Удалить Microsoft Edge (WebView2 для игр и лаунчеров остаётся)" } else { "Microsoft Edge уже удалён" }, 14.0, TEXT));
            });
            let (od, _) = self.tools.app_onedrive;
            ui.add_enabled_ui(od, |ui| {
                ui.checkbox(&mut self.tools.app_onedrive.1, text(if od { "Удалить OneDrive" } else { "OneDrive не найден" }, 14.0, TEXT));
            });
            ui.checkbox(&mut self.tools.app_remote, text("Отключить удалённый помощник, удалённый рабочий стол и «Быструю помощь»", 14.0, TEXT));
            ui.checkbox(&mut self.tools.app_xbox, text("Отключить службы Xbox и Gaming Services (Game Pass перестанет работать)", 14.0, TEXT));
        });
        let n = self.tools.app_checked.len();
        let extra = usize::from(self.tools.app_edge.1) + usize::from(self.tools.app_onedrive.1) + usize::from(self.tools.app_remote) + usize::from(self.tools.app_xbox);
        let mut go = false;
        ui.horizontal(|ui| {
            if theme::button(ui, "Отметить все", true).clicked() {
                self.tools.app_checked = list.iter().map(|p| p.name.clone()).collect();
            }
            if theme::button(ui, "Оставить базовые", true).on_hover_text("Калькулятор, Фотографии, Paint, Камера и Часы").clicked() {
                self.tools.app_checked = list.iter().filter(|p| !apps::basic(&p.name)).map(|p| p.name.clone()).collect();
            }
            if theme::button(ui, "Снять все", true).clicked() {
                self.tools.app_checked.clear();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                go = theme::primary(ui, format!("Удалить отмеченное ({})", n + extra), !locked && n + extra > 0).clicked();
            });
        });
        card(ui, |ui| {
            if list.is_empty() {
                ui.label(text("Удалять нечего: остались только системные и защищённые приложения.", 14.0, DIM));
            }
            ui.columns(2, |cols| {
                for (i, p) in list.iter().enumerate() {
                    let ui = &mut cols[i % 2];
                    let mut on = self.tools.app_checked.contains(&p.name);
                    let label = apps::friendly(&p.name);
                    let r = ui.checkbox(&mut on, text(&label, 14.0, TEXT)).on_hover_text(&p.full);
                    if r.changed() {
                        if on {
                            self.tools.app_checked.insert(p.name.clone());
                        } else {
                            self.tools.app_checked.remove(&p.name);
                        }
                    }
                }
            });
        });
        ui.label(text("Магазин, установщик приложений, Терминал, Блокнот, «Ножницы», кодеки, WebView2 и панели драйверов в список не попадают и не удаляются.", 13.0, DIM));
        if go {
            let plan = apps::Plan {
                packages: self.tools.app_checked.iter().cloned().collect(),
                edge: self.tools.app_edge.1,
                onedrive: self.tools.app_onedrive.1,
                remote: self.tools.app_remote,
                xbox: self.tools.app_xbox,
            };
            self.confirm = Some(Confirm::Tool {
                title: "Удалить без возможности вернуть?".into(),
                body: format!("Приложений: {}{}{}. Вернуть их можно только установкой из Microsoft Store.", plan.packages.len(), if plan.edge { ", Microsoft Edge" } else { "" }, if plan.onedrive { ", OneDrive" } else { "" }),
                button: "Удалить",
                job: Box::new(Some(Job::RemoveApps(plan))),
            });
        }
    }

    // ----- Скачивание программ -----

    fn downloads(&mut self, ui: &mut Ui) {
        let dir = crate::catalog::apps_dir_live();
        let locked = self.locked();
        let mut job = None;
        ui.horizontal(|ui| {
            ui.label(text(format!("Папка: {}", dir.display()), 13.5, DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(ui, icon::FOLDER, "Открыть папку", true).clicked() {
                    job = Some(Job::Open(dir.display().to_string()));
                }
                if theme::primary(ui, "Скачать всё", !locked).clicked() {
                    job = Some(Job::Download(downloads::APPS.iter().map(|a| a.id).collect()));
                }
            });
        });
        card(ui, |ui| {
            for (i, a) in downloads::APPS.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                let path = dir.join(a.unpack.unwrap_or(a.file));
                let have = self.tools.dl_done.contains(a.id) || if a.unpack.is_some() { path.is_dir() } else { path.is_file() };
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(text(a.name, 14.5, TEXT));
                        ui.label(text(a.what, 12.5, DIM));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some((done, total)) = self.tools.dl.get(a.id) {
                            let part = if *total > 0 { *done as f32 / *total as f32 } else { 0.0 };
                            ui.label(text(if *total > 0 { format!("{} из {}", bytes(*done), bytes(*total)) } else { bytes(*done) }, 13.0, DIM));
                            theme::bar(ui, part, ACCENT, 160.0);
                        } else if ui.add_enabled(!locked, egui::Button::new(if have { "Скачать заново" } else { "Скачать" })).clicked() {
                            job = Some(Job::Download(vec![a.id]));
                        }
                        if have {
                            ui.label(text("скачано", 13.0, OK));
                        }
                        if let Some(e) = self.tools.dl_error.get(a.id) {
                            ui.label(text("ошибка", 13.0, BAD)).on_hover_text(e);
                        }
                    });
                });
            }
        });
        if let Some(j) = job {
            self.start(j);
        }
    }
}
