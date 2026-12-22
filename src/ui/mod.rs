//! Окно программы: каркас, навигация, уведомления и вопросы. Страницы — в соседних файлах.

mod apps;
mod cards;
mod home;
pub mod launch;
mod measure;
pub mod raster;
mod security;
mod setup;
mod soft;
mod theme;
mod tools;
mod widgets;
mod worker;

use crate::catalog::{self, Impact, Kind, Section, State, Tool, Tweak};
use crate::engine::{Engine, Mode};
use crate::health::{self, Tone};
use crate::sys::Sys;
use crate::tools::{downloads, release};
use eframe::egui::{self, Align, Align2, Color32, CursorIcon, FontId, Frame, Key, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use theme::{
    ACCENT, BAD, BG, CARD, CARD_HOVER, DIM, FAINT, INFO, LINE, LINE_SOFT, OFF, OK, RAISED, SIDE, TEXT, WARN, card, chip, heading, icon, mono, pill,
    text, tint,
};
use cards::status_look;
use widgets::{ask, capitalize, grid, separator, strip, tone_color, when};
use worker::{Event, Job, View, Worker};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Security,
    /// Быстрая настройка «Максимум».
    Setup,
    Section(Section),
    Tool(Tool),
    Diagnostics,
    Applied,
    Journal,
}

enum Notice {
    Ok(String),
    Error(String),
}

/// Всплывающее сообщение в углу окна.
struct Toast {
    notice: Notice,
    since: f64,
}

/// Отбор карточек в разделе.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Filter {
    #[default]
    All,
    On,
    Off,
    Partial,
}

enum Confirm {
    Apply { title: String, body: String, button: &'static str, list: Vec<(&'static str, Option<&'static str>)>, downloads: Vec<&'static str> },
    RevertAll(Vec<&'static str>),
    Tool { title: String, body: String, list: Vec<String>, button: &'static str, job: Box<Option<Job>> },
}

/// Быстрая настройка ушла в безопасный режим, чтобы отключить Защитник.
enum SafeStep {
    Running,
    /// Защитник отключён, компьютер перезагружается.
    Done,
    Failed(String),
}

pub struct App {
    worker: Worker,
    tweaks: Vec<Tweak>,
    views: HashMap<&'static str, View>,
    health: health::Report,
    sys: Sys,
    data_dir: PathBuf,
    read_only: bool,
    reboot: bool,
    explorer: bool,
    busy: Option<String>,
    /// Заданий в очереди рабочего потока.
    pending: usize,
    /// Идёт фоновый запрос сведений PowerShell.
    probing: bool,
    /// Сведения PowerShell получены хотя бы раз.
    probed: bool,
    toast: Option<Toast>,
    pub page: Page,
    /// Раскрытая карточка.
    pub open: Option<&'static str>,
    /// Карточку или панель открыли из другого места: прокрутить к ней один раз.
    scroll_to: Option<&'static str>,
    pub search: String,
    filter: Filter,
    focus_search: bool,
    confirm: Option<Confirm>,
    setup: setup::State,
    safe_step: Option<SafeStep>,
    apps: apps::State,
    tools: tools::State,
    /// Свёрнутые панели на странице «Защита и обновления».
    folded: HashSet<&'static str>,
    /// Что случилось с файлом исходных значений (state.json).
    state_notice: Option<String>,
    /// Настройки, которые изменили вне программы: пункт и вариант, который был применён.
    lost: Vec<(&'static str, Option<&'static str>)>,
    /// Новый выпуск программы на GitHub.
    release: Option<String>,
    /// Причина программной отрисовки окна (безопасный режим, нет OpenGL).
    pub software: Option<&'static str>,
}

impl App {
    pub fn new(ctx: &egui::Context, engine: Engine) -> Self {
        theme::install(ctx);
        let sys = Sys::read(&engine);
        let read_only = engine.mode() == Mode::ReadOnly;
        // После перезагрузки в Безопасный режим программа открывается на пункте, ради которого туда ушли
        let resume = engine.flag("ResumeScreen").and_then(|v| v.as_str()).filter(|_| sys.safe_mode).map(String::from);
        let safe_step = !read_only && catalog::safe_step_pending(&engine, &sys);
        let data_dir = engine.data_dir().to_path_buf();
        let state_notice = engine.state_notice().map(String::from);
        let wake = ctx.clone();
        let worker = Worker::start(engine, sys.clone(), move || wake.request_repaint());
        worker.send(Job::Refresh);
        let mut app = Self {
            worker,
            tweaks: catalog::all(),
            views: HashMap::new(),
            health: health::Report::default(),
            sys,
            data_dir,
            read_only,
            reboot: false,
            explorer: false,
            busy: Some("Чтение состояния".into()),
            pending: 1,
            probing: false,
            probed: false,
            toast: None,
            page: Page::Home,
            open: None,
            scroll_to: None,
            search: String::new(),
            filter: Filter::All,
            focus_search: false,
            confirm: None,
            setup: setup::State::default(),
            safe_step: None,
            apps: apps::State::default(),
            tools: tools::State::default(),
            folded: HashSet::from(["firewall", "smartscreen"]),
            state_notice,
            lost: vec![],
            release: None,
            software: None,
        };
        // В безопасном режиме нужны только команды Защитника: они в его карточке
        if let Some(id) = resume.or_else(|| app.sys.safe_mode.then(|| "sec.defender".to_string())) {
            app.expand(&id);
        }
        // Быстрая настройка продолжается сама: согласие получено до перезагрузки
        if safe_step {
            app.safe_step = Some(SafeStep::Running);
            app.start(Job::SafeStep);
        }
        app
    }

    /// Проверка нового выпуска. В безопасном режиме сети нет.
    pub fn check_release(&self) {
        if !self.sys.safe_mode {
            self.worker.check_release();
        }
    }

    /// Состояние прочитано и ничего не выполняется.
    pub fn idle(&self) -> bool {
        self.busy.is_none() && self.tools.idle() && !self.apps.scanning
    }

    /// Сведения PowerShell получены (Защитник, обновления, сеть).
    pub fn probed(&self) -> bool {
        self.probed && !self.probing
    }

    /// Открыть пункт каталога: карточку в её разделе, инструмент — на его странице, Autoruns — на главной.
    pub fn expand(&mut self, id: &str) {
        let Some(t) = self.tweaks.iter().find(|t| t.id == id) else { return };
        match t.kind {
            Kind::Page(tool) => return self.go(Page::Tool(tool)),
            _ if t.section == Section::Tools => return self.go(Page::Home),
            _ => {}
        }
        let id = t.id;
        self.page = Page::Section(t.section);
        self.open = Some(id);
        self.scroll_to = Some(id);
        self.search.clear();
        self.filter = Filter::All;
    }

    /// Переход на страницу: страницы инструментов при первом открытии читают свои данные.
    pub fn go(&mut self, page: Page) {
        if self.page != page {
            self.filter = Filter::All;
        }
        self.page = page;
        self.search.clear();
        match page {
            Page::Diagnostics if self.tools.diag.is_none() => self.start(Job::Diagnostics),
            Page::Setup => self.open_setup(),
            // Состояние приложений — на момент открытия страницы. Пока идёт удаление, его проверит само удаление
            Page::Tool(Tool::RemoveApps) if self.apps.scan.is_none() || self.busy.is_none() => self.scan_apps(),
            Page::Tool(t) => {
                if let Some(j) = self.tools.enter(t) {
                    self.start(j);
                }
            }
            Page::Journal => self.tools.load_journal(&self.data_dir),
            _ => {}
        }
    }

    fn notify(&mut self, n: Notice, now: f64) {
        self.toast = Some(Toast { notice: n, since: now });
    }

    fn receive(&mut self, now: f64) {
        while let Ok(e) = self.worker.events.try_recv() {
            match e {
                Event::Progress(title) => self.busy = Some(title),
                Event::Probing(on) => {
                    self.probing = on;
                    self.probed |= !on;
                }
                Event::Views { views, reboot, explorer, health, probe } => {
                    self.sys.probe = probe.map(|p| *p);
                    self.views = views;
                    self.reboot = reboot;
                    self.explorer = explorer;
                    self.probed |= health.live;
                    self.health = *health;
                    self.refresh_setup();
                }
                Event::Finished => {
                    self.pending = self.pending.saturating_sub(1);
                    if self.pending == 0 {
                        self.busy = None;
                    }
                }
                Event::Done { errors, .. } if !errors.is_empty() => {
                    let lines: Vec<_> = errors.iter().map(|(t, e)| format!("{t}: {e}")).collect();
                    self.notify(Notice::Error(lines.join("\n")), now);
                }
                Event::Done { ok, reverted, .. } => {
                    let what = if reverted { "Возвращено как было" } else { "Готово" };
                    self.notify(Notice::Ok(if ok == 1 { what.into() } else { format!("{what}: {ok}") }), now);
                }
                Event::PlanDone(report) => self.setup_done(report),
                Event::SafeDone(r) => self.safe_step = Some(r.map_or_else(SafeStep::Failed, |()| SafeStep::Done)),
                Event::AppScan(scan) => self.apps_scanned(scan),
                Event::Release(version) => self.release = Some(version),
                Event::Lost(list) => self.lost = list,
                Event::AppsReturned(list) => self.apps.returned = list,
                Event::Message(Ok(m)) => self.notify(Notice::Ok(m), now),
                Event::Message(Err(m)) => self.notify(Notice::Error(m), now),
                other => {
                    let lists = matches!(other, Event::Services(_) | Event::Devices(..));
                    self.tools.receive(other);
                    if lists {
                        self.refresh_setup();
                    }
                }
            }
        }
    }

    fn start(&mut self, job: Job) {
        if !matches!(job, Job::Open(_)) {
            self.toast = None;
        }
        self.busy = Some("Подготовка".into());
        self.pending += 1;
        self.worker.send(job);
    }

    fn locked(&self) -> bool {
        self.read_only || self.busy.is_some()
    }

    fn state(&self, t: &Tweak) -> State {
        self.views.get(t.id).map_or(State::Unavailable, |v| v.status.state)
    }

    fn counts(&self, section: Option<Section>) -> (usize, usize) {
        let list = self.tweaks.iter().filter(|t| t.is_tweak() && section.is_none_or(|s| t.section == s));
        let states: Vec<_> = list.map(|t| self.state(t)).filter(|s| !matches!(s, State::Unavailable | State::Info)).collect();
        (states.iter().filter(|s| **s == State::Applied).count(), states.len())
    }

    fn saved(&self) -> Vec<&'static str> {
        self.tweaks.iter().filter(|t| self.views.get(t.id).is_some_and(|v| v.saved.is_some())).map(|t| t.id).collect()
    }

    /// Порядок возврата всего сразу: последнее изменение отменяется первым. Копия пункта, применённого
    /// позже, могла запомнить значение другого пункта.
    fn revert_order(&self) -> Vec<&'static str> {
        let mut list = self.saved();
        list.sort_by_key(|id| std::cmp::Reverse(self.views.get(id).and_then(|v| v.saved.as_ref()).map(|s| s.at.clone())));
        list
    }

    fn title(&self, id: &str) -> &'static str {
        self.tweaks.iter().find(|t| t.id == id).map_or("", |t| t.title)
    }

    fn tweak(&self, id: &str) -> Option<&Tweak> {
        self.tweaks.iter().find(|t| t.id == id)
    }

    fn warnings(&self) -> usize {
        self.tools.diag.as_ref().map_or(0, |d| d.iter().filter(|i| i.level <= crate::tools::diag::Level::Warn).count())
    }

    // ----- Части окна -----

    fn sidebar(&mut self, ui: &mut Ui, compact: bool) {
        let mut go = None;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(if compact { 7.0 } else { 6.0 });
            let (rect, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
            theme::logo(ui.painter(), rect);
            if !compact {
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space(1.0);
                    ui.label(heading("Kazuma Optimizer", 15.0));
                    ui.label(text(format!("Windows под CS2 · {}", release::VERSION), 11.5, FAINT));
                });
            }
        });
        ui.add_space(10.0);
        let footer = if compact { 76.0 } else { 96.0 };
        egui::ScrollArea::vertical().id_salt("nav").max_height((ui.available_height() - footer).max(80.0)).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if !compact {
                theme::caption(ui, "Обзор");
            }
            if theme::nav(ui, icon::HOME, "Главная", "", self.page == Page::Home, compact).clicked() {
                go = Some(Page::Home);
            }
            let sec = self.health.panels.iter().filter(|p| p.tone == Tone::Warn || p.tone == Tone::Bad).count();
            if theme::nav_badge(ui, icon::SHIELD, "Защита и обновления", sec, WARN, self.page == Page::Security, compact).clicked() {
                go = Some(Page::Security);
            }
            if theme::nav(ui, icon::BOLT, "Быстрая настройка", "", self.page == Page::Setup, compact).clicked() {
                go = Some(Page::Setup);
            }
            if theme::nav_badge(ui, icon::HEALTH, "Диагностика", self.warnings(), WARN, self.page == Page::Diagnostics, compact).clicked() {
                go = Some(Page::Diagnostics);
            }
            theme::caption(ui, if compact { "" } else { "Настройки" });
            for s in Section::ALL {
                let (done, total) = self.counts(Some(s));
                let count = if total > 0 { format!("{done}/{total}") } else { String::new() };
                if theme::nav(ui, section_icon(s), s.title(), &count, self.page == Page::Section(s), compact).clicked() {
                    go = Some(Page::Section(s));
                }
            }
            theme::caption(ui, if compact { "" } else { "Инструменты" });
            for (tool, glyph, label) in TOOL_NAV {
                let badge = if tool == Tool::RemoveApps { self.apps.returned.len() } else { 0 };
                if theme::nav_badge(ui, glyph, label, badge, WARN, self.page == Page::Tool(tool), compact).clicked() {
                    go = Some(Page::Tool(tool));
                }
            }
            theme::caption(ui, if compact { "" } else { "История" });
            let saved = self.saved().len();
            if theme::nav_badge(ui, icon::UNDO, "Вернуть как было", saved, ACCENT, self.page == Page::Applied, compact).clicked() {
                go = Some(Page::Applied);
            }
            if theme::nav(ui, icon::HISTORY, "Журнал действий", "", self.page == Page::Journal, compact).clicked() {
                go = Some(Page::Journal);
            }
        });
        // Подвал: режим работы
        ui.add_space(6.0);
        let mut lines: Vec<(&str, String, Color32, String)> = vec![];
        if self.read_only {
            lines.push((icon::LOCK, "Режим просмотра".into(), INFO, "Без прав администратора настройки не меняются".into()));
        } else {
            lines.push((icon::SHIELD_OK, "Администратор".into(), OK, "Изменения доступны".into()));
        }
        if self.sys.safe_mode {
            lines.push((icon::SAFE, "Безопасный режим".into(), WARN, "Windows загружена в безопасном режиме".into()));
        }
        if let Some(why) = self.software {
            lines.push((icon::PC, "Программная отрисовка".into(), DIM, format!("Окно рисует процессор: {why}")));
        }
        Frame::new().fill(CARD).corner_radius(10.0).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            for (glyph, label, color, hint) in &lines {
                let r = ui.horizontal(|ui| {
                    ui.label(RichText::new(*glyph).font(theme::icons(12.0)).color(*color));
                    if !compact {
                        ui.label(text(label, 12.0, *color));
                    }
                });
                r.response.on_hover_text(if compact { format!("{label}. {hint}") } else { hint.clone() });
            }
        });
        if let Some(p) = go {
            self.go(p);
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let (title, hint) = page_title(self.page);
        let searchable = matches!(self.page, Page::Home | Page::Section(_));
        // Справа — поиск и индикатор работы: заголовок не заходит под них
        let reserve = if searchable { 300.0 } else { 0.0 } + if self.busy.is_some() || self.probing { 230.0 } else { 0.0 };
        ui.horizontal(|ui| {
            let left = (ui.available_width() - reserve).max(160.0);
            ui.allocate_ui_with_layout(vec2(left, 48.0), Layout::top_down(Align::Min), |ui| {
                ui.set_max_width(left);
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.add(egui::Label::new(heading(title, 23.0)).truncate());
                if !hint.is_empty() {
                    ui.add(egui::Label::new(text(hint, 13.0, DIM)).truncate());
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if searchable {
                    let r = theme::search(ui, "settings", &mut self.search, "Поиск настроек  Ctrl+F", 256.0);
                    if std::mem::take(&mut self.focus_search) {
                        r.request_focus();
                    }
                }
                if let Some(b) = &self.busy {
                    ui.add_space(8.0);
                    ui.label(text(format!("{b}…"), 13.0, DIM));
                    ui.spinner();
                } else if self.probing {
                    ui.add_space(8.0);
                    ui.label(text("Обновление сведений…", 12.5, FAINT));
                    ui.add(egui::Spinner::new().size(12.0).color(FAINT));
                }
            });
        });
    }

    fn banners(&mut self, ui: &mut Ui) {
        let mut job = None;
        if let Some(step) = &self.safe_step {
            match step {
                SafeStep::Running => strip(ui, ACCENT, icon::SHIELD, "Быстрая настройка: отключаю Защитник Windows. После этого компьютер сам вернётся к обычной загрузке.", |ui| {
                    ui.spinner();
                }),
                SafeStep::Done => strip(ui, OK, icon::CHECK, "Защитник Windows отключён. Компьютер перезагрузится в обычный режим через 15 секунд.", |_| {}),
                SafeStep::Failed(why) => strip(ui, BAD, icon::ERROR, why, |ui| {
                    if theme::button(ui, "Перезагрузить", self.busy.is_none()).clicked() {
                        job = Some(Job::Reboot);
                    }
                }),
            }
        } else if self.sys.safe_mode {
            let mut defender = false;
            strip(ui, WARN, icon::SAFE, "Безопасный режим. Защитник Windows здесь не запускается, поэтому его можно отключить или включить. После этого вернитесь к обычной загрузке.", |ui| {
                let shown = self.page == Page::Section(Section::Security) && self.open == Some("sec.defender");
                defender = !shown && theme::button(ui, "Защитник Windows", true).clicked();
            });
            if defender {
                self.expand("sec.defender");
            }
        }
        // Права есть, но файл исходных значений не читается: менять настройки нельзя, иначе он сотрётся
        let no_state = self.read_only && self.sys.elevated && self.state_notice.is_some();
        if let Some(why) = &self.state_notice {
            let mut close = false;
            let text = if no_state { format!("{why}. Изменения отключены, чтобы не потерять исходные значения. Закройте программы, которые открывают этот файл, и перезапустите Kazuma Optimizer.") } else { why.clone() };
            strip(ui, if no_state { BAD } else { WARN }, icon::ERROR, &text, |ui| {
                close = !no_state && theme::button(ui, "Понятно", true).clicked();
            });
            if close {
                self.state_notice = None;
            }
        }
        if self.read_only && !no_state {
            let mut relaunch = false;
            strip(ui, INFO, icon::LOCK, "Режим просмотра: изменения недоступны без прав администратора.", |ui| {
                relaunch = theme::button(ui, "Перезапустить от имени администратора", true).clicked();
            });
            let args = if self.software.is_some() { format!("{} {}", launch::RESTART, launch::SOFTWARE) } else { launch::RESTART.into() };
            if relaunch && crate::engine::relaunch_as_admin(&args) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.explorer && !self.read_only {
            strip(ui, INFO, icon::INFO, "Панель задач и Проводник обновятся после перезапуска Проводника.", |ui| {
                if theme::button(ui, "Перезапустить Проводник", self.busy.is_none()).clicked() {
                    job = Some(Job::RestartExplorer);
                }
            });
        }
        if let Some(version) = self.release.clone().filter(|_| self.page == Page::Home) {
            let mut close = false;
            strip(ui, INFO, icon::DOWNLOAD, &format!("Вышла версия {version}. Сейчас открыта {}.", release::VERSION), |ui| {
                close = theme::button(ui, "Скрыть", true).clicked();
                if theme::button(ui, "Страница выпуска", true).clicked() {
                    job = Some(Job::Open(release::PAGE.into()));
                }
            });
            if close {
                self.release = None;
            }
        }
        if self.reboot {
            strip(ui, ACCENT, icon::REBOOT, "Часть изменений начнёт действовать после перезагрузки.", |ui| {
                if theme::button(ui, "Перезагрузить", true).clicked() {
                    job = Some(Job::Reboot);
                }
            });
        }
        if let Some(j) = job {
            self.start(j);
        }
    }

    /// Сообщение о результате в правом нижнем углу. Успех скрывается сам, ошибка — по кнопке.
    fn toast(&mut self, ctx: &egui::Context, now: f64) {
        let Some(t) = &self.toast else { return };
        let ok = matches!(t.notice, Notice::Ok(_));
        if ok && now - t.since > 6.0 {
            self.toast = None;
            return;
        }
        if ok {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        let (color, glyph, msg) = match &t.notice {
            Notice::Ok(m) => (OK, icon::CHECK, m.clone()),
            Notice::Error(m) => (BAD, icon::ERROR, m.clone()),
        };
        let mut close = false;
        let mut copy = false;
        egui::Area::new(egui::Id::unique("toast")).anchor(Align2::RIGHT_BOTTOM, vec2(-22.0, -22.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            Frame::new()
                .fill(Color32::from_rgb(27, 32, 44))
                .corner_radius(12.0)
                .stroke(Stroke::new(1.0, tint(color, 0.45)))
                .shadow(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(120) })
                .inner_margin(Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.horizontal_top(|ui| {
                        ui.label(RichText::new(glyph).font(theme::icons(16.0)).color(color));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.label(heading(if ok { "Выполнено" } else { "Ошибка" }, 14.0).color(color));
                            ui.add(egui::Label::new(text(&msg, 13.0, TEXT)).wrap());
                            if !ok {
                                ui.horizontal(|ui| {
                                    copy = theme::link(ui, "Скопировать").clicked();
                                    close = theme::link(ui, "Закрыть").clicked();
                                });
                            }
                        });
                        if ok && theme::icon_only(ui, icon::CLOSE, "Скрыть").clicked() {
                            close = true;
                        }
                    });
                });
        });
        if copy {
            ctx.copy_text(msg);
        }
        if close {
            self.toast = None;
        }
    }

    // ----- Подтверждение -----

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.confirm else { return };
        let names = |ids: &mut dyn Iterator<Item = &'static str>| ids.map(|id| self.title(id).to_string()).collect::<Vec<_>>();
        let (title, body, button, list) = match c {
            Confirm::Apply { title, body, button, list, .. } => (title.clone(), body.clone(), *button, names(&mut list.iter().map(|x| x.0))),
            Confirm::RevertAll(ids) => ("Вернуть всё как было?".into(), "Будут восстановлены значения, сохранённые до изменений.".into(), "Вернуть всё", names(&mut ids.iter().copied())),
            Confirm::Tool { title, body, button, list, .. } => (title.clone(), body.clone(), *button, list.clone()),
        };
        match ask(ctx, &title, &body, &list, &[button, "Отмена"]) {
            Some(0) => {}
            Some(_) => {
                self.confirm = None;
                return;
            }
            None => return,
        }
        match self.confirm.take() {
            Some(Confirm::Apply { list, downloads, .. }) if !list.is_empty() => {
                if !downloads.is_empty() {
                    self.start(Job::Download(downloads));
                }
                self.start(Job::Apply(list));
            }
            Some(Confirm::RevertAll(ids)) => self.start(Job::Revert(ids)),
            Some(Confirm::Tool { job, .. }) => {
                if let Some(j) = *job {
                    self.start(j);
                }
            }
            _ => {}
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let (find, refresh, escape) = ctx.input(|i| (i.modifiers.command && i.key_pressed(Key::F), i.key_pressed(Key::F5), i.key_pressed(Key::Escape)));
        if find {
            if !matches!(self.page, Page::Home | Page::Section(_)) {
                self.go(Page::Home);
            }
            self.focus_search = true;
        }
        if escape && !self.search.is_empty() && self.confirm.is_none() {
            self.search.clear();
        }
        if refresh && self.busy.is_none() {
            match self.page {
                Page::Diagnostics => {
                    self.tools.diag = None;
                    self.start(Job::Diagnostics);
                }
                Page::Tool(Tool::RemoveApps) => self.scan_apps(),
                _ => self.start(Job::Probe),
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.receive(now);
        self.shortcuts(&ctx);
        if !self.idle() || self.probing {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        let compact = ui.available_width() < 1040.0;
        egui::Panel::left("side")
            .exact_size(if compact { 68.0 } else { 248.0 })
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(SIDE).inner_margin(Margin::symmetric(10, 14)))
            .show(ui, |ui| self.sidebar(ui, compact));
        egui::CentralPanel::default().frame(Frame::new().fill(BG).inner_margin(Margin::ZERO)).show(ui, |ui| {
            let width = ui.available_width();
            let content = (width - 56.0).min(1180.0);
            let pad = ((width - content) / 2.0).max(28.0);
            let content = width - 2.0 * pad;
            // Шапка
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(content);
                    self.header(ui);
                });
            });
            ui.add_space(10.0);
            let y = ui.cursor().top();
            let full = ui.max_rect().x_range();
            let line = Rect::from_x_y_ranges(full, y..=y + 2.0);
            if self.busy.is_some() {
                theme::busy_line(ui, line);
            } else {
                ui.painter().hline(full, y, Stroke::new(1.0, LINE_SOFT));
            }
            ui.add_space(2.0);
            let id = format!("{:?}{}", self.page, self.search.is_empty());
            egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(content);
                        ui.add_space(14.0);
                        ui.spacing_mut().item_spacing.y = 10.0;
                        self.banners(ui);
                        let searching = !self.search.trim().is_empty() && matches!(self.page, Page::Home | Page::Section(_));
                        match self.page {
                            _ if searching => self.search_results(ui),
                            Page::Home => self.home(ui),
                            Page::Security => self.security(ui),
                            Page::Setup => self.setup_page(ui),
                            Page::Section(s) => self.list(ui, s),
                            Page::Diagnostics => self.diagnostics(ui),
                            Page::Tool(t) => self.tool_page(ui, t),
                            Page::Applied => self.applied(ui),
                            Page::Journal => self.journal(ui),
                        }
                        ui.add_space(28.0);
                    });
                });
            });
        });
        self.toast(&ctx, now);
        self.confirm_dialog(&ctx);
        self.setup_dialog(&ctx);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }
}

const TOOL_NAV: [(Tool, &str, &str); 7] = [
    (Tool::NetCheck, icon::WIFI, "Проверка интернета"),
    (Tool::Services, icon::GEAR, "Службы Windows"),
    (Tool::Devices, icon::CHIP, "Прерывания и MSI"),
    (Tool::Interrupts, icon::SPEED, "Замер DPC и ISR"),
    (Tool::Frames, icon::PLAY, "Замер FPS"),
    (Tool::RemoveApps, icon::DELETE, "Удаление приложений"),
    (Tool::Downloads, icon::DOWNLOAD, "Скачивание программ"),
];

fn section_icon(s: Section) -> &'static str {
    match s {
        Section::Game => icon::GAME,
        Section::System => icon::POWER,
        Section::Network => icon::GLOBE,
        Section::Security => icon::SHIELD,
        Section::Privacy => icon::EYE,
        Section::Interface => icon::BRUSH,
        Section::Tools => icon::APPS,
    }
}

fn page_title(p: Page) -> (&'static str, &'static str) {
    match p {
        Page::Home => ("Главная", "Состояние системы, разделы и быстрые действия"),
        Page::Security => ("Защита и обновления", "Защитник, Центр обновления, драйверы, брандмауэр и SmartScreen — по службам, политикам и отчёту Windows"),
        Page::Setup => ("Быстрая настройка", "«Максимум»: все настройки программы одним запуском"),
        Page::Section(s) => (s.title(), "Нажмите на карточку, чтобы увидеть описание, варианты и параметры реестра"),
        Page::Diagnostics => ("Диагностика", "Состояние Windows, оборудования, сети и CS2"),
        Page::Tool(t) => match t {
            Tool::NetCheck => ("Проверка интернета", "Потери пакетов и задержка до роутера, провайдера и узлов Valve"),
            Tool::Services => ("Службы Windows", "Состояние служб, тип запуска и наборы для восстановления"),
            Tool::Devices => ("Прерывания устройств и MSI", "Привязка прерываний к ядрам и режим MSI. Действует после перезагрузки"),
            Tool::Interrupts => ("Замер DPC и ISR", "Время обработки прерываний и отложенных вызовов по ядрам и драйверам"),
            Tool::Frames => ("Замер FPS", "Время кадров CS2 до и после изменения настроек"),
            Tool::RemoveApps => ("Удаление приложений", "Всё, что Windows ставит сама: установлено, осталось частично, удалено"),
            Tool::Downloads => ("Скачивание программ", "Установщики в папку MyProgramsEXE рядом с программой"),
        },
        Page::Applied => ("Вернуть как было", "Сохранённые исходные значения по каждому пункту"),
        Page::Journal => ("Журнал действий", "Что и когда меняла программа"),
    }
}
