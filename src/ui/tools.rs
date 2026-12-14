//! Страницы инструментов, диагностика и журнал.

use super::theme::{self, ACCENT, BAD, DIM, FAINT, INFO, LINE, OK, RAISED, SIDE, TEXT, WARN, card, chip, heading, icon, mono, pill, text};
use super::worker::{Event, Job};
use super::{App, Confirm, Notice, Page, separator};
use crate::catalog::{Kind, Tool};
use crate::engine::system::StartType;
use crate::tools::netcheck::{self, Level as NetLevel, PathState, Stats};
use crate::tools::services::{self, Category, FIX_PACKS};
use crate::tools::{apps, devices, diag, downloads, interrupts, play};
use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Default)]
pub struct State {
    pub diag: Option<Vec<diag::Item>>,
    diag_filter: usize,
    journal: Option<Vec<String>>,
    journal_days: Vec<String>,
    journal_day: Option<String>,
    journal_filter: usize,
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

/// Заголовок колонки таблицы.
fn th(ui: &mut Ui, label: &str) {
    ui.label(RichText::new(label.to_uppercase()).font(theme::semibold(10.5)).color(FAINT));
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

    /// Журналы по дням (новые сверху) и строки выбранного дня, тоже новые сверху.
    pub fn load_journal(&mut self, data_dir: &Path) {
        let logs = data_dir.join("Logs");
        let mut days: Vec<String> = std::fs::read_dir(&logs)
            .map(|d| d.flatten().filter_map(|f| f.file_name().to_str()?.strip_suffix(".log").map(String::from)).collect())
            .unwrap_or_default();
        days.sort_unstable_by(|a, b| b.cmp(a));
        let today = crate::engine::system::local_time()[..10].to_string();
        let day = self.journal_day.clone().filter(|d| days.contains(d)).or_else(|| days.first().cloned()).unwrap_or(today);
        let text = std::fs::read_to_string(logs.join(format!("{day}.log"))).unwrap_or_default();
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        lines.reverse();
        self.journal = Some(lines);
        self.journal_days = days;
        self.journal_day = Some(day);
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
            ui.add(egui::Label::new(text(tw.details, 13.5, DIM)).wrap());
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
            theme::loading(ui, "Собираю сведения о системе: реестр, оборудование, сеть и CS2…");
            return;
        };
        let count = |l: diag::Level| items.iter().filter(|i| i.level == l).count();
        let (bad, warn, info, ok) = (count(diag::Level::Bad), count(diag::Level::Warn), count(diag::Level::Info), count(diag::Level::Ok));
        let mut copy = false;
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                let (color, glyph, msg) = match bad + warn {
                    0 => (OK, icon::CHECK, "Замечаний нет".to_string()),
                    n => (WARN, icon::WARNING, format!("Замечаний: {n}")),
                };
                let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                theme::icon_disc(ui.painter(), rect.center(), 20.0, glyph, color);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(heading(&msg, 17.0).color(color));
                    ui.label(text("Кнопка «Открыть» ведёт к связанной настройке или инструменту.", 12.5, DIM));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    refresh = theme::icon_button(ui, icon::SYNC, "Проверить заново", self.busy.is_none()).on_hover_text("F5").clicked();
                    copy = theme::icon_button(ui, icon::COPY, "Скопировать отчёт", true).clicked();
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.add_space(48.0);
                for (n, label, color) in [(bad, "проблемы", BAD), (warn, "замечания", WARN), (info, "сведения", INFO), (ok, "в порядке", OK)] {
                    if n > 0 {
                        pill(ui, None, &format!("{label}: {n}"), color);
                    }
                }
            });
        });
        let filters = [("Все".to_string(), items.len()), ("Замечания".to_string(), bad + warn), ("Сведения".to_string(), info), ("В порядке".to_string(), ok)];
        if let Some(i) = theme::segmented(ui, &filters, self.tools.diag_filter) {
            self.tools.diag_filter = i;
        }
        let keep = |l: diag::Level| match self.tools.diag_filter {
            1 => l <= diag::Level::Warn,
            2 => l == diag::Level::Info,
            3 => l == diag::Level::Ok,
            _ => true,
        };
        let mut groups: Vec<&str> = vec![];
        for i in items.iter().filter(|i| keep(i.level)) {
            if !groups.contains(&i.group) {
                groups.push(i.group);
            }
        }
        for g in groups {
            let mut list: Vec<&diag::Item> = items.iter().filter(|i| i.group == g && keep(i.level)).collect();
            list.sort_by_key(|i| i.level);
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(heading(g, 15.5));
                    let worst = list.iter().map(|i| i.level).min();
                    if let Some(w) = worst.filter(|w| *w <= diag::Level::Warn) {
                        chip(ui, &format!("замечаний: {}", list.iter().filter(|i| i.level <= diag::Level::Warn).count()), level_color(w));
                    }
                });
                for (n, it) in list.iter().enumerate() {
                    if n > 0 {
                        separator(ui);
                    }
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                        theme::icon_disc(ui.painter(), rect.center(), 12.0, level_icon(it.level), level_color(it.level));
                        ui.label(text(&it.title, 13.5, TEXT));
                        ui.label(text(&it.value, 13.5, level_color(it.level)));
                        if let Some(id) = it.tweak {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if theme::link(ui, "Открыть").clicked() {
                                    open = Some(id);
                                }
                            });
                        }
                    });
                    if !it.advice.is_empty() && it.level != diag::Level::Ok {
                        ui.horizontal(|ui| {
                            ui.add_space(34.0);
                            ui.add(egui::Label::new(text(&it.advice, 12.5, DIM)).wrap());
                        });
                    }
                }
            });
        }
        if copy {
            let mut out = String::new();
            for i in &items {
                out += &format!("[{:?}] {} / {}: {}{}\n", i.level, i.group, i.title, i.value, if i.advice.is_empty() { String::new() } else { format!(" — {}", i.advice) });
            }
            ui.ctx().copy_text(out);
            self.notify(Notice::Ok("Отчёт диагностики скопирован в буфер обмена".into()), ui.input(|i| i.time));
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

    // ----- Журнал -----

    pub(super) fn journal(&mut self, ui: &mut Ui) {
        let dir = self.data_dir.display().to_string();
        let mut open = false;
        let mut reload = false;
        let mut day = self.tools.journal_day.clone();
        ui.horizontal(|ui| {
            ui.label(text("День", 13.0, DIM));
            let selected = day.clone().map(|d| super::when(Some(&format!("{d}T00:00"))).replace(" в 00:00", "")).unwrap_or_else(|| "сегодня".into());
            egui::ComboBox::from_id_salt("journal_day").width(150.0).selected_text(selected).show_ui(ui, |ui| {
                for d in &self.tools.journal_days {
                    let shown = super::when(Some(&format!("{d}T00:00"))).replace(" в 00:00", "");
                    ui.selectable_value(&mut day, Some(d.clone()), shown);
                }
            });
            let filters = [("Все".to_string(), 0), ("Изменения".to_string(), 0), ("Ошибки и предупреждения".to_string(), 0)];
            if let Some(i) = theme::segmented(ui, &filters, self.tools.journal_filter) {
                self.tools.journal_filter = i;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                open = theme::icon_button(ui, icon::FOLDER, "Открыть папку", true).on_hover_text(&dir).clicked();
                reload = theme::icon_only(ui, icon::SYNC, "Обновить").clicked();
            });
        });
        if day != self.tools.journal_day {
            self.tools.journal_day = day;
            reload = true;
        }
        if open {
            self.start(Job::Open(dir));
        }
        if reload {
            self.tools.load_journal(&self.data_dir);
        }
        let lines = self.tools.journal.clone().unwrap_or_default();
        let filter = self.tools.journal_filter;
        let shown: Vec<&String> = lines
            .iter()
            .filter(|l| match filter {
                1 => l.contains("[ACT]") || l.contains("[OK]") || l.contains("==="),
                2 => l.contains("[ERR]") || l.contains("[WARN]"),
                _ => true,
            })
            .take(600)
            .collect();
        if shown.is_empty() {
            theme::empty(ui, icon::HISTORY, "Записей нет", "В этот день программа ничего не меняла. В режиме просмотра журнал не ведётся.");
            return;
        }
        Frame::new().fill(SIDE).corner_radius(14.0).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            for l in shown {
                let (tag, color) = match () {
                    () if l.contains("[ERR]") => ("ERR", BAD),
                    () if l.contains("[WARN]") => ("WARN", WARN),
                    () if l.contains("[OK]") => ("OK", OK),
                    () if l.contains("[ACT]") => ("ACT", DIM),
                    () => ("", TEXT),
                };
                let (time, rest) = l.split_once(' ').and_then(|(_, r)| r.split_once(' ')).map_or(("", l.as_str()), |(t, r)| (t, r));
                let rest = rest.trim_start_matches(&format!("[{tag}] ")).trim_start_matches("[INFO] ");
                ui.horizontal_top(|ui| {
                    ui.label(mono(time, 11.5, FAINT));
                    if !tag.is_empty() {
                        ui.label(mono(format!("{tag:<4}"), 11.5, color));
                    } else {
                        ui.label(mono("    ", 11.5, color));
                    }
                    let strong = rest.starts_with("===");
                    ui.add(egui::Label::new(mono(rest, 11.5, if strong { ACCENT } else if tag == "ACT" { DIM } else { color })).wrap());
                });
            }
        });
    }

    // ----- Проверка интернета -----

    fn netcheck(&mut self, ui: &mut Ui) {
        let running = self.tools.net_running;
        let mut start = None;
        ui.horizontal(|ui| {
            if theme::primary_icon(ui, icon::PLAY, "Проверить (1 минута)", !running).clicked() {
                start = Some(60);
            }
            if theme::icon_button(ui, icon::HISTORY, "Долгая проверка (5 минут)", !running).on_hover_text("Для редких потерь, которые то появляются, то исчезают").clicked() {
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
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            pill(ui, None, &format!("потери до Valve сейчас: {l:.1} %"), if l >= netcheck::LOSS_OK { WARN } else { OK });
                        });
                    }
                });
                theme::progress(ui, p.part);
            });
        }
        let Some(out) = self.tools.net.clone() else {
            if !running {
                theme::empty(ui, icon::WIFI, "Проверка ещё не запускалась", "Интервал между запросами — 0,4 секунды, расход трафика — около 10 КБ/с.");
            }
            return;
        };
        let v = &out.verdict;
        let color = match v.level {
            NetLevel::Good => OK,
            NetLevel::Warn => WARN,
            NetLevel::Bad => BAD,
        };
        theme::tinted(ui, color, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                theme::icon_disc(ui.painter(), rect.center(), 20.0, icon::WIFI, color);
                ui.label(heading(&v.title, 19.0).color(color));
            });
            if !v.place.is_empty() {
                ui.add(egui::Label::new(text(&v.place, 14.0, TEXT)).wrap());
            }
            for a in &v.advice {
                ui.horizontal_top(|ui| {
                    ui.label(text("•", 14.0, color));
                    ui.add(egui::Label::new(text(a, 13.5, TEXT)).wrap());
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
            ui.horizontal_wrapped(|ui| {
                ui.label(heading("Участки пути", 15.5));
                chip(ui, &format!("подключение: {kind}"), DIM);
                chip(ui, &format!("приём {:.1} · отдача {:.1} Мбит/с", d.down_mbps, d.up_mbps), DIM);
                if d.game_running {
                    chip(ui, "CS2 запущена", INFO);
                }
            });
            egui::Grid::new("net").num_columns(4).spacing(vec2(28.0, 9.0)).show(ui, |ui| {
                for h in ["", "потери", "пинг", "скачки"] {
                    th(ui, h);
                }
                ui.end_row();
                let row = |ui: &mut Ui, name: String, s: Option<&Stats>| {
                    ui.label(text(name, 13.5, TEXT));
                    match s {
                        None => {
                            ui.label(text("нет данных", 13.0, FAINT));
                            ui.label("");
                            ui.label("");
                        }
                        Some(s) if s.loss >= 100.0 => {
                            ui.label(text("не отвечает на пинг", 13.0, FAINT));
                            ui.label("");
                            ui.label("");
                        }
                        Some(s) => {
                            ui.label(RichText::new(format!("{:.1} %", s.loss)).font(theme::semibold(13.5)).color(loss_color(s)));
                            ui.label(text(s.ping.map_or("—".into(), |p| format!("{p} мс")), 13.5, TEXT));
                            let j = s.jitter.unwrap_or(0);
                            ui.label(text(format!("+{j} мс"), 13.5, jitter_color(j)));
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
            ui.label(heading("Путь до серверов", 15.5));
            let mut shown: Vec<(String, Vec<String>)> = vec![];
            for p in out.paths.iter().filter(|p| p.kind == "valve") {
                let chain = netcheck::format_chain(&p.chain);
                match shown.iter_mut().find(|s| s.0 == chain) {
                    Some(s) => s.1.push(p.name.clone()),
                    None => shown.push((chain, vec![p.name.clone()])),
                }
            }
            for (chain, names) in shown {
                ui.horizontal_top(|ui| {
                    ui.label(text(names.join(", "), 13.5, ACCENT));
                    ui.add(egui::Label::new(text(chain, 13.5, TEXT)).wrap());
                });
            }
            for p in out.paths.iter().filter(|p| p.kind == "near") {
                ui.label(text(format!("{}: {}", p.name, netcheck::format_chain(&p.chain)), 12.5, DIM));
            }
            if let Some(ext) = &out.external {
                ui.label(text(format!("Внешний адрес: {ext}{}", out.external_net.as_ref().map(|n| format!(" ({n})")).unwrap_or_default()), 12.5, DIM));
            }
            let trend = out.previous_loss.map(|p| format!(" Потери: было {p:.1} %, стало {:.1} %.", v.loss)).unwrap_or_default();
            let (msg, col) = match out.comparison.state {
                PathState::First => ("Путь запомнен. При следующей проверке программа скажет, изменился ли он.".to_string(), DIM),
                PathState::Same => (format!("С прошлой проверки ({}) путь не изменился.{trend}", out.since), TEXT),
                PathState::Nodes => (format!("С прошлой проверки ({}) сети те же, но часть узлов другая: обычно это балансировка внутри магистрали.{trend}", out.since), TEXT),
                PathState::Networks => (format!("С прошлой проверки ({}) путь изменился.{trend}", out.since), WARN),
            };
            ui.add(egui::Label::new(text(msg, 13.5, col)).wrap());
            for (name, old, new) in &out.comparison.changes {
                ui.label(text(format!("{name}: было {} → стало {}", netcheck::format_chain(old), netcheck::format_chain(new)), 12.5, DIM));
            }
            if out.ip_changed {
                ui.label(text("Внешний адрес сменился: провайдер выдал новое подключение.", 12.5, DIM));
            }
        });
        let mut copy = false;
        let mut router = None;
        ui.horizontal_wrapped(|ui| {
            copy = theme::icon_button(ui, icon::COPY, "Скопировать текст для провайдера", true).clicked();
            if let Some(g) = out.connection.gateway
                && theme::icon_button(ui, icon::GLOBE, "Страница роутера", true).on_hover_text("Там можно переподключить интернет").clicked()
            {
                router = Some(format!("http://{g}"));
            }
            let label = if self.tools.net_details { "Скрыть узлы пути" } else { "Все узлы пути" };
            if theme::icon_button(ui, icon::LIST, label, out.main.is_some()).clicked() {
                self.tools.net_details = !self.tools.net_details;
            }
        });
        if copy {
            ui.ctx().copy_text(out.report.clone());
            self.notify(Notice::Ok("Текст скопирован — вставьте его в чат поддержки провайдера (Ctrl+V)".into()), ui.input(|i| i.time));
        }
        if let Some(url) = router {
            self.start(Job::Open(url));
        }
        if self.tools.net_details
            && let Some(m) = &out.main
        {
            card(ui, |ui| {
                ui.label(heading(format!("Все узлы до Valve: {} ({})", m.name, m.dest), 15.0));
                egui::Grid::new("hops").num_columns(5).spacing(vec2(22.0, 6.0)).striped(true).show(ui, |ui| {
                    for h in ["№", "адрес", "сеть", "пинг", "потери"] {
                        th(ui, h);
                    }
                    ui.end_row();
                    for (i, h) in m.hops.iter().enumerate() {
                        let mark = out.loss_point == Some(i);
                        ui.label(text(h.ttl.to_string(), 13.0, FAINT));
                        match &h.address {
                            None => {
                                ui.label(text("узел не отвечает на пинг", 13.0, FAINT));
                                ui.label("");
                                ui.label("");
                                ui.label("");
                            }
                            Some(a) => {
                                ui.label(mono(a, 12.5, if mark { WARN } else { TEXT }));
                                let net = if Some(a.as_str()) == out.connection.gateway.map(|g| g.to_string()).as_deref() { "ваш роутер".into() } else { h.net.clone().unwrap_or_else(|| "точка обмена трафиком".into()) };
                                ui.label(text(net, 13.0, TEXT));
                                ui.label(text(h.ms.map_or("—".into(), |m| format!("{m} мс")), 13.0, TEXT));
                                let s = h.stats.as_ref();
                                ui.label(text(s.map_or("—".into(), |s| format!("{:.1} %", s.loss)), 13.0, s.map_or(FAINT, loss_color)));
                            }
                        }
                        ui.end_row();
                    }
                });
                let point = out.loss_point.and_then(|i| m.hops.get(i));
                let msg = match point {
                    Some(p) => format!("Потери начинаются с узла {} ({}) и видны на следующих участках.", p.address.clone().unwrap_or_default(), p.net.clone().unwrap_or_else(|| "роутер".into())),
                    None => "Потерь недостаточно для определения участка. Для редких сбоев доступен замер на 5 минут.".into(),
                };
                ui.add(egui::Label::new(text(msg, 13.5, if point.is_some() { WARN } else { DIM })).wrap());
                ui.add(egui::Label::new(text("Если потери видны только на промежуточном узле, это может быть связано с низким приоритетом ответов на пинг. Маршрут игры доступен в консоли CS2 по команде net_print_sdr_ping_times.", 12.5, FAINT)).wrap());
            });
        }
        if out.history.len() > 1 {
            card(ui, |ui| {
                ui.label(heading("Прошлые проверки", 15.0));
                egui::Grid::new("history").num_columns(3).spacing(vec2(24.0, 6.0)).show(ui, |ui| {
                    for h in out.history.iter().rev().skip(1).take(8) {
                        let c = match h.level.as_str() {
                            "good" => OK,
                            "warn" => WARN,
                            _ => BAD,
                        };
                        ui.label(text(&h.time, 13.0, DIM));
                        ui.label(text(format!("потери {:.1} %", h.loss), 13.0, c));
                        ui.label(text(h.ping.map_or("пинг —".into(), |p| format!("пинг {p} мс")), 13.0, TEXT));
                        ui.end_row();
                    }
                });
            });
        }
    }

    // ----- Запуск CS2 -----

    fn play(&mut self, ui: &mut Ui) {
        let running = self.tools.play_running;
        let locked = self.busy.is_some() || running;
        let admin = !self.read_only;
        card(ui, |ui| {
            ui.label(heading("Что сделать перед матчем", 15.5));
            let o = &mut self.tools.play_opts;
            ui.add_enabled_ui(!running, |ui| {
                ui.checkbox(&mut o.check, text("Проверить сеть (20 секунд) и подобрать сглаживание потерь", 13.5, TEXT));
                ui.add_enabled_ui(admin, |ui| {
                    ui.checkbox(&mut o.services, text("Поставить на паузу фоновые службы: поиск, печать, обновления, диагностику", 13.5, TEXT));
                    ui.checkbox(&mut o.wifi, text("Wi-Fi без фонового поиска сетей (только при игре по Wi-Fi)", 13.5, TEXT));
                    ui.checkbox(&mut o.idle, text("Отключить состояния простоя процессора (C-states) на время матча", 13.5, TEXT));
                });
            });
            if !admin {
                ui.label(text("В режиме просмотра доступны проверка сети и запись статистики матча.", 12.5, FAINT));
            }
            ui.add(egui::Label::new(text("После выхода из CS2 программа вернёт параметры служб, Wi-Fi и процессора. Буферизация и привязка F9 сохранятся до отката.", 12.5, DIM)).wrap());
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let label = if crate::process_running("cs2.exe") { "Включить «чёрный ящик» для запущенной CS2" } else { "Запустить CS2" };
                if theme::primary_icon(ui, icon::PLAY, label, !locked && self.sys.cs2.is_some()).clicked() {
                    self.tools.play_report = None;
                    self.tools.play_running = true;
                    let opts = self.tools.play_opts;
                    self.start(Job::Play(opts));
                }
                if self.sys.cs2.is_none() {
                    pill(ui, Some(icon::WARNING), "CS2 не найдена в библиотеках Steam", WARN);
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
                    ui.label(heading(&verdict.title, 15.5));
                    ui.label(text(format!("Сглаживание: {buffer} — {why}."), 13.5, TEXT));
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
                theme::tinted(ui, OK, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon::PLAY).font(theme::icons(16.0)).color(OK));
                        ui.label(heading("«Чёрный ящик» пишет матч", 16.0));
                    });
                    ui.horizontal_wrapped(|ui| {
                        chip(ui, &format!("в игре {} мин {} с", l.seconds / 60, l.seconds % 60), TEXT);
                        chip(ui, &format!("потери в эту минуту: {:.1} %", l.loss_now), if l.loss_now >= netcheck::LOSS_OK { WARN } else { OK });
                        if let Some(s) = &l.server {
                            chip(ui, &format!("сервер: {s}"), INFO);
                        }
                    });
                    ui.label(text("Запись продолжается в фоне. Отчёт появится после выхода из игры.", 12.5, DIM));
                });
            }
            None => {}
        }
        if let Some(r) = &self.tools.play_report {
            card(ui, |ui| match r {
                Ok(rep) => {
                    ui.label(heading("Итог матча", 16.5));
                    for n in &rep.notes {
                        ui.add(egui::Label::new(text(n, 13.0, DIM)).wrap());
                    }
                    for l in &rep.summary {
                        ui.horizontal_top(|ui| {
                            ui.label(text("•", 13.5, ACCENT));
                            ui.add(egui::Label::new(text(l, 13.5, TEXT)).wrap());
                        });
                    }
                    if let Some(f) = &rep.file {
                        ui.label(text(format!("Подробности по минутам: {}", f.display()), 12.5, FAINT));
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
            theme::loading(ui, "Читаю список служб…");
            return;
        };
        let locked = self.locked();
        let tabs = [
            ("Групповое отключение".to_string(), rows.iter().filter(|r| r.category == Category::Recommended).count()),
            ("Остальные".to_string(), rows.iter().filter(|r| r.category == Category::Other).count()),
            ("Критические".to_string(), rows.iter().filter(|r| r.category == Category::Critical).count()),
            ("Исправления".to_string(), FIX_PACKS.len()),
        ];
        if let Some(i) = theme::segmented(ui, &tabs, self.tools.svc_tab) {
            self.tools.svc_tab = i;
        }
        if self.tools.svc_tab == 3 {
            let mut job = None;
            ui.label(text("Выбранный набор переводит связанные службы на автоматический запуск.", 13.5, DIM));
            card(ui, |ui| {
                for (i, p) in FIX_PACKS.iter().enumerate() {
                    if i > 0 {
                        separator(ui);
                    }
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(text(p.name, 14.0, TEXT));
                            ui.label(text(p.what, 12.5, DIM));
                            ui.label(mono(p.services.join(", "), 11.0, FAINT));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::button(ui, "Включить набор", !locked).clicked() {
                                job = Some(Job::Services(p.services.iter().map(|s| (s.to_string(), StartType::Automatic)).collect()));
                            }
                        });
                    });
                }
            });
            if let Some(j) = job {
                self.start(j);
            }
            return;
        }
        let cat = [Category::Recommended, Category::Other, Category::Critical][self.tools.svc_tab];
        let pending = self.tools.svc_target.len();
        let mut apply = false;
        ui.horizontal(|ui| {
            Frame::new().fill(RAISED).corner_radius(10.0).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::symmetric(10, 2)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::SEARCH).font(theme::icons(13.0)).color(FAINT));
                    ui.add(egui::TextEdit::singleline(&mut self.tools.svc_filter).hint_text("Поиск службы").desired_width(200.0).frame(Frame::NONE).margin(Margin::symmetric(2, 7)));
                });
            });
            if cat == Category::Recommended && theme::button(ui, "Отметить все к отключению", true).clicked() {
                for r in rows.iter().filter(|r| r.category == Category::Recommended && r.start != Some(4) && services::can_disable(&r.name)) {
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
            ui.label(text("Системные службы, сеть, звук, вход в учётную запись и обновления.", 13.0, DIM));
        }
        let q = self.tools.svc_filter.to_lowercase();
        card(ui, |ui| {
            egui::Grid::new("svc").num_columns(4).striped(true).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                for h in ["Служба", "Состояние", "Запуск", "Изменить на"] {
                    th(ui, h);
                }
                ui.end_row();
                for r in rows.iter().filter(|r| r.category == cat && (q.is_empty() || r.name.to_lowercase().contains(&q) || r.display.to_lowercase().contains(&q))) {
                    ui.vertical(|ui| {
                        ui.set_max_width(440.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(text(&r.display, 13.5, TEXT)).on_hover_text(if r.description.is_empty() { r.name.clone() } else { format!("{}\n\n{}", r.name, r.description) });
                        let extra = if r.instances.len() > 1 { format!(" · копий: {}", r.instances.len()) } else { String::new() };
                        ui.label(mono(format!("{}{extra}", r.name), 11.0, FAINT));
                    });
                    let state = if r.instances.len() > 1 { format!("{}/{} работают", r.running, r.instances.len()) } else if r.running > 0 { "работает".into() } else { "остановлена".into() };
                    pill(ui, None, &state, if r.running > 0 { OK } else { FAINT });
                    ui.label(text(services::start_label(r.start), 13.0, if r.start == Some(4) { theme::OFF } else { TEXT }));
                    let current = self.tools.svc_target.get(&r.name).copied();
                    let mut sel = current;
                    egui::ComboBox::from_id_salt(("svc", &r.name)).width(150.0).selected_text(sel.map_or("не менять", start_name)).show_ui(ui, |ui| {
                        ui.selectable_value(&mut sel, None, "не менять");
                        if services::can_disable(&r.name) {
                            ui.selectable_value(&mut sel, Some(StartType::Disabled), start_name(StartType::Disabled));
                        }
                        for s in [StartType::Manual, StartType::Automatic] {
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
                body: format!("К отключению выбрано {disable}. Для остальных выбран ручной или автоматический запуск. Исходные значения сохранятся в «Вернуть как было» → «Службы Windows»."),
                button: "Применить",
                job: Box::new(Some(Job::Services(list))),
            });
        }
    }

    // ----- Прерывания устройств -----

    fn devices(&mut self, ui: &mut Ui) {
        let Some(list) = self.tools.dev_list.clone() else {
            theme::loading(ui, "Читаю устройства…");
            return;
        };
        let threads = self.tools.dev_threads.clone();
        let locked = self.locked();
        let changed = self.tools.dev_plan != devices::current(&list);
        let mut apply = false;
        ui.horizontal(|ui| {
            if theme::icon_button(ui, icon::BOLT, "Расставить автоматически", true).on_hover_text("Ядро 0 — для таймера и системы, устройства — на другие физические ядра").clicked() {
                self.tools.dev_plan = devices::auto_plan(&list, &threads);
                for d in list.iter().filter(|d| d.kind == devices::Kind::Storage) {
                    self.tools.dev_plan.push(devices::Change { key: d.key.clone(), msi: d.msi.unwrap_or(false), core: d.core });
                }
            }
            if changed && theme::button(ui, "Как сейчас", true).clicked() {
                self.tools.dev_plan = devices::current(&list);
            }
            if changed {
                pill(ui, Some(icon::INFO), "есть несохранённые изменения", ACCENT);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                apply = theme::primary(ui, "Применить", !locked && changed).clicked();
            });
        });
        if list.is_empty() {
            theme::empty(ui, icon::CHIP, "Устройств нет", "Подходящих устройств PCI не найдено.");
            return;
        }
        card(ui, |ui| {
            egui::Grid::new("dev").num_columns(4).striped(true).spacing(vec2(18.0, 8.0)).show(ui, |ui| {
                for h in ["Устройство", "Тип", "MSI", "Ядро"] {
                    th(ui, h);
                }
                ui.end_row();
                for d in &list {
                    let Some(c) = self.tools.dev_plan.iter_mut().find(|c| c.key == d.key) else { continue };
                    ui.vertical(|ui| {
                        ui.set_max_width(440.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(text(&d.name, 13.5, TEXT));
                        let now = format!(
                            "сейчас: MSI {}, {}",
                            match d.msi {
                                Some(true) => "вкл",
                                Some(false) => "выкл",
                                None => "по умолчанию",
                            },
                            match (d.core, d.custom_mask) {
                                (_, true) => "несколько ядер".into(),
                                (Some(x), _) => format!("ядро {x}"),
                                (None, _) => "все ядра".into(),
                            }
                        );
                        ui.label(text(now, 11.5, FAINT));
                    });
                    chip(ui, d.kind.label(), INFO);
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
        ui.add(egui::Label::new(text("Номера обозначают первые потоки физических ядер. Интервал прерываний USB и сети (IMOD) не меняется.", 12.5, FAINT)).wrap());
        if apply {
            let plan = self.tools.dev_plan.clone();
            self.confirm = Some(Confirm::Tool {
                title: "Применить привязку прерываний?".into(),
                body: "Параметры начнут действовать после перезагрузки. Откат доступен в «Вернуть как было» → «Прерывания устройств и MSI».".into(),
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
            if theme::primary_icon(ui, icon::PLAY, "Замер в простое (10 с)", running.is_none()).clicked() {
                start = Some((10, 0));
            }
            if theme::icon_button(ui, icon::GAME, "Замер в игре (5 + 20 с)", running.is_none()).on_hover_text("Перед замером даётся 5 секунд на переключение в CS2").clicked() {
                start = Some((20, 5));
            }
            let timer = self.tools.timer.or_else(interrupts::timer_resolution);
            if let Some((coarse, fine, cur)) = timer {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    pill(ui, Some(icon::SPEED), &format!("таймер {cur:.2} мс"), if cur <= 0.75 { WARN } else { OK }).on_hover_text(format!("Самый точный — {fine:.2} мс, по умолчанию — {coarse:.2} мс"));
                });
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
        let Some(cores) = self.tools.cores.clone() else {
            if self.tools.measure_running.is_none() {
                theme::empty(ui, icon::SPEED, "Замеров ещё не было", "Замер показывает долю времени каждого ядра, занятую обработкой прерываний (ISR) и отложенных вызовов (DPC).");
            }
            return;
        };
        let (top, verdict, ok) = interrupts::verdict(&cores);
        let max = cores.iter().map(|c| c.dpc + c.isr).fold(0.5f64, f64::max);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                theme::icon_disc(ui.painter(), rect.center(), 16.0, if ok { icon::CHECK } else { icon::WARNING }, if ok { OK } else { WARN });
                ui.add(egui::Label::new(text(verdict, 14.0, if ok { OK } else { WARN })).wrap());
            });
            egui::Grid::new("irq").num_columns(6).striped(true).spacing(vec2(18.0, 6.0)).show(ui, |ui| {
                for h in ["Ядро", "Загрузка", "DPC + ISR", "", "DPC/с", "Прерываний/с"] {
                    th(ui, h);
                }
                ui.end_row();
                for c in &cores {
                    let hot = Some(c.cpu) == top && c.dpc + c.isr > 0.3;
                    ui.label(text(if c.cpu == 0 { "0 · таймер".into() } else { c.cpu.to_string() }, 13.0, if hot { WARN } else { TEXT }));
                    ui.label(text(format!("{:.0} %", c.busy), 13.0, TEXT));
                    ui.label(text(format!("{:.2} % + {:.2} %", c.dpc, c.isr), 13.0, if hot { WARN } else { TEXT }));
                    theme::bar(ui, ((c.dpc + c.isr) / max) as f32, if hot { WARN } else { ACCENT }, 160.0);
                    ui.label(text(format!("{:.0}", c.dpc_rate), 13.0, DIM));
                    ui.label(text(format!("{:.0}", c.int_rate), 13.0, DIM));
                    ui.end_row();
                }
            });
            ui.add(egui::Label::new(text("Проценты показывают долю времени каждого ядра, занятую DPC и ISR. Распределение нагрузки можно сравнить до и после настройки на странице «Прерывания устройств и MSI».", 12.5, FAINT)).wrap());
        });
    }

    // ----- Удаление приложений -----

    fn remove_apps(&mut self, ui: &mut Ui) {
        let Some(list) = self.tools.app_list.clone() else {
            theme::loading(ui, "Читаю список приложений (несколько секунд)…");
            return;
        };
        let locked = self.locked();
        card(ui, |ui| {
            ui.label(heading("Вместе с приложениями", 15.0));
            let (edge, _) = self.tools.app_edge;
            ui.add_enabled_ui(edge, |ui| {
                ui.checkbox(&mut self.tools.app_edge.1, text(if edge { "Удалить Microsoft Edge (WebView2 для игр и лаунчеров остаётся)" } else { "Microsoft Edge уже удалён" }, 13.5, TEXT));
            });
            let (od, _) = self.tools.app_onedrive;
            ui.add_enabled_ui(od, |ui| {
                ui.checkbox(&mut self.tools.app_onedrive.1, text(if od { "Удалить OneDrive" } else { "OneDrive не найден" }, 13.5, TEXT));
            });
            ui.checkbox(&mut self.tools.app_remote, text("Отключить удалённый доступ и удалить «Быструю помощь»", 13.5, TEXT));
            ui.checkbox(&mut self.tools.app_xbox, text("Отключить службы Xbox и Gaming Services для Game Pass", 13.5, TEXT));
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
                go = theme::primary(ui, format!("Применить ({})", n + extra), !locked && n + extra > 0).clicked();
            });
        });
        card(ui, |ui| {
            if list.is_empty() {
                ui.label(text("Список приложений для удаления пуст.", 13.5, DIM));
            }
            ui.columns(2, |cols| {
                for (i, p) in list.iter().enumerate() {
                    let ui = &mut cols[i % 2];
                    let mut on = self.tools.app_checked.contains(&p.name);
                    let label = apps::friendly(&p.name);
                    let r = ui.checkbox(&mut on, text(&label, 13.5, TEXT)).on_hover_text(&p.full);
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
        ui.label(text("Microsoft Store, системные утилиты, кодеки, WebView2 и панели драйверов сохраняются.", 12.5, FAINT));
        if go {
            let plan = apps::Plan {
                packages: self.tools.app_checked.iter().cloned().collect(),
                edge: self.tools.app_edge.1,
                onedrive: self.tools.app_onedrive.1,
                remote: self.tools.app_remote,
                xbox: self.tools.app_xbox,
            };
            let mut actions = Vec::new();
            if !plan.packages.is_empty() {
                actions.push(format!("Удалить приложения из списка ({})", plan.packages.len()));
            }
            if plan.edge {
                actions.push("Удалить Microsoft Edge".into());
            }
            if plan.onedrive {
                actions.push("Удалить OneDrive".into());
            }
            if plan.remote {
                actions.push("Отключить удалённый доступ и удалить «Быструю помощь»".into());
            }
            if plan.xbox {
                actions.push("Отключить службы Xbox и Gaming Services".into());
            }
            self.confirm = Some(Confirm::Tool {
                title: "Применить выбранные действия?".into(),
                body: actions.join("\n"),
                button: "Применить",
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
            ui.label(text("Папка:", 13.0, DIM));
            ui.label(mono(dir.display().to_string(), 12.0, TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::primary_icon(ui, icon::DOWNLOAD, "Скачать всё", !locked).clicked() {
                    job = Some(Job::Download(downloads::APPS.iter().map(|a| a.id).collect()));
                }
                if theme::icon_button(ui, icon::FOLDER, "Открыть папку", true).clicked() {
                    job = Some(Job::Open(dir.display().to_string()));
                }
            });
        });
        card(ui, |ui| {
            for (i, a) in downloads::APPS.iter().enumerate() {
                if i > 0 {
                    separator(ui);
                }
                let path = dir.join(a.unpack.unwrap_or(a.file));
                let have = self.tools.dl_done.contains(a.id) || if a.unpack.is_some() { path.is_dir() } else { path.is_file() };
                let r = ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    theme::icon_disc(ui.painter(), rect.center(), 15.0, if have { icon::CHECK } else { icon::DOWNLOAD }, if have { OK } else { ACCENT });
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(text(a.name, 14.0, TEXT));
                        ui.label(text(a.what, 12.5, DIM));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some((done, total)) = self.tools.dl.get(a.id) {
                            let part = if *total > 0 { *done as f32 / *total as f32 } else { 0.0 };
                            ui.label(text(if *total > 0 { format!("{} из {}", bytes(*done), bytes(*total)) } else { bytes(*done) }, 12.5, DIM));
                            theme::bar(ui, part, ACCENT, 160.0);
                        } else if theme::button(ui, if have { "Скачать заново" } else { "Скачать" }, !locked).clicked() {
                            job = Some(Job::Download(vec![a.id]));
                        }
                        if have {
                            pill(ui, Some(icon::CHECK), "скачано", OK);
                        }
                        if let Some(e) = self.tools.dl_error.get(a.id) {
                            pill(ui, Some(icon::ERROR), "ошибка", BAD).on_hover_text(e);
                        }
                    });
                });
                let _ = r;
            }
        });
        if let Some(j) = job {
            self.start(j);
        }
    }
}
