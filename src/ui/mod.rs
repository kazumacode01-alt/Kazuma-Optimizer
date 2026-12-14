//! Окно программы: каркас, навигация, главная страница и карточки настроек.

pub mod launch;
pub mod raster;
mod security;
mod soft;
mod theme;
mod tools;
mod worker;

use crate::catalog::profiles::{self, Profile};
use crate::catalog::{self, Impact, Kind, Section, State, Tool, Tweak};
use crate::engine::{Engine, Mode};
use crate::health::{self, Tone};
use crate::sys::Sys;
use eframe::egui::{self, Align, Align2, Color32, CursorIcon, FontId, Frame, Key, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use theme::{
    ACCENT, BAD, BG, CARD, CARD_HOVER, DIM, FAINT, INFO, LINE, LINE_SOFT, OFF, OK, RAISED, SIDE, TEXT, WARN, card, chip, heading, icon, mono, pill,
    text, tint,
};
use worker::{Event, Job, View, Worker};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Security,
    Profiles,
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

/// Пункт профиля в списке: твик, вариант, отмечен.
type Check = (&'static str, Option<&'static str>, bool);

enum Confirm {
    Apply { title: String, body: String, button: &'static str, list: Vec<(&'static str, Option<&'static str>)>, profile: bool },
    RevertAll(Vec<&'static str>),
    Tool { title: String, body: String, button: &'static str, job: Box<Option<Job>> },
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
    session: bool,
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
    profiles: Vec<Profile>,
    /// Открытый список пунктов профиля: номер профиля и отметки.
    checklist: Option<(usize, Vec<Check>)>,
    /// Профиль применён: что сделать вручную.
    manual: Option<&'static [&'static str]>,
    tools: tools::State,
    /// Свёрнутые панели на странице «Защита и обновления».
    folded: HashSet<&'static str>,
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
        let data_dir = engine.data_dir().to_path_buf();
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
            session: false,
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
            profiles: profiles::all(),
            checklist: None,
            manual: None,
            tools: tools::State::default(),
            folded: HashSet::from(["firewall", "smartscreen"]),
            software: None,
        };
        if let Some(id) = resume {
            app.expand(&id);
        } else if app.sys.safe_mode {
            app.page = Page::Security;
        }
        app
    }

    /// Состояние прочитано и ничего не выполняется.
    pub fn idle(&self) -> bool {
        self.busy.is_none() && self.tools.idle()
    }

    /// Сведения PowerShell получены (Защитник, обновления, сеть).
    pub fn probed(&self) -> bool {
        self.probed && !self.probing
    }

    /// Открыть пункт каталога: системные режимы — на странице «Защита и обновления», остальное — в разделе.
    pub fn expand(&mut self, id: &str) {
        let Some(t) = self.tweaks.iter().find(|t| t.id == id) else { return };
        let id = t.id;
        if let Some(panel) = security::panel_for(id) {
            self.page = Page::Security;
            self.folded.remove(panel);
            // В безопасном режиме действия Защитника собраны в карточке над панелями
            self.scroll_to = Some(if self.sys.safe_mode && panel == "defender" { security::SAFE_CARD } else { panel });
        } else {
            self.page = Page::Section(t.section);
            self.open = Some(id);
            self.scroll_to = Some(id);
        }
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
        self.checklist = None;
        match page {
            Page::Diagnostics if self.tools.diag.is_none() => self.start(Job::Diagnostics),
            Page::Tool(t) => {
                if let Some(j) = self.tools.enter(t) {
                    self.start(j);
                }
            }
            Page::Journal => self.tools.load_journal(&self.data_dir),
            _ => {}
        }
    }

    /// Открыть профиль: отметки по умолчанию — как в профиле, недоступные и неподходящие сняты.
    pub fn open_profile(&mut self, index: usize) {
        self.page = Page::Profiles;
        let p = &self.profiles[index];
        let mut items: Vec<Check> = p
            .items
            .iter()
            .filter_map(|it| {
                let t = self.tweaks.iter().find(|t| t.id == it.id)?;
                // Уже применённое с тем же вариантом снято: применять его заново незачем
                let st = self.views.get(it.id).map(|v| &v.status);
                let done = st.is_some_and(|s| s.state == State::Applied && (it.choice.is_none() || s.choice == it.choice));
                let on = it.on && !done && t.unavailable(&self.sys).is_none() && it.when.is_none_or(|f| f(&self.sys));
                Some((it.id, it.choice, on))
            })
            .collect();
        let order = |id: &str| self.tweaks.iter().position(|t| t.id == id).unwrap_or(usize::MAX);
        items.sort_by_key(|(id, _, _)| order(id));
        self.checklist = Some((index, items));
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
                Event::Views { views, reboot, explorer, session, health } => {
                    self.views = views;
                    self.reboot = reboot;
                    self.explorer = explorer;
                    self.session = session;
                    self.probed |= health.live;
                    self.health = *health;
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
                Event::Message(Ok(m)) => self.notify(Notice::Ok(m), now),
                Event::Message(Err(m)) => self.notify(Notice::Error(m), now),
                other => {
                    if let Some(n) = self.tools.receive(other) {
                        self.notify(n, now);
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

    /// Пункты «Базы LLC» для применения с главной страницы.
    fn todo(&self) -> Vec<&'static str> {
        let base: Vec<&str> = self.profiles[0].items.iter().filter(|i| i.on && i.when.is_none_or(|f| f(&self.sys))).map(|i| i.id).collect();
        self.tweaks
            .iter()
            .filter(|t| base.contains(&t.id) && !t.lowers_security && matches!(self.state(t), State::Default | State::Partial))
            .map(|t| t.id)
            .collect()
    }

    fn saved(&self) -> Vec<&'static str> {
        self.tweaks.iter().filter(|t| self.views.get(t.id).is_some_and(|v| v.saved.is_some())).map(|t| t.id).collect()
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

    /// Применить вариант с подтверждением, если пункт снижает защиту или необратим.
    fn ask_or_apply(&mut self, t: &Tweak, choice: Option<&'static str>) {
        let needs_ask = t.irreversible || t.lowers_security && choice != Some("open") || self.read_only && !matches!(t.id, "tool.sound" | "sec.defender");
        if !needs_ask {
            self.start(Job::Apply(vec![(t.id, choice)]));
            return;
        }
        let title = if self.read_only { "Нужны права администратора".to_string() } else { format!("{}?", t.title) };
        let label = choice.and_then(|k| t.choice(k)).map_or(t.title, |ch| ch.label);
        let body = match () {
            () if self.read_only => "Действие доступно при запуске от имени администратора.".to_string(),
            () if choice == Some("safeboot") => format!("{label}. Перезагрузка через 5 секунд. После входа в Windows программа откроется на странице «Защита и обновления»."),
            () if choice == Some("normal") => format!("{label}. Перезагрузка через 5 секунд."),
            () if t.irreversible => format!("{label}. Для возврата приложения потребуется повторная установка."),
            () if matches!(choice, Some("disable" | "enable")) && t.id == "sec.defender" => format!("{label}. Скрипт LLC откроется в отдельном окне. Изменения вступят в силу после перезагрузки."),
            () => format!("{label}."),
        };
        self.confirm = Some(Confirm::Apply { title, body, button: if self.read_only { "Понятно" } else { "Выполнить" }, list: if self.read_only { vec![] } else { vec![(t.id, choice)] }, profile: false });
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
                    ui.label(text("Windows под CS2", 11.5, FAINT));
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
            if theme::nav(ui, icon::BOLT, "Быстрая настройка", "", self.page == Page::Profiles, compact).clicked() {
                go = Some(Page::Profiles);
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
                if theme::nav(ui, glyph, label, "", self.page == Page::Tool(tool), compact).clicked() {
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
                    let id = egui::Id::unique("search");
                    Frame::new().fill(RAISED).corner_radius(10.0).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::symmetric(10, 0)).show(ui, |ui| {
                        ui.allocate_ui_with_layout(vec2(256.0, 34.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.label(RichText::new(icon::SEARCH).font(theme::icons(13.0)).color(FAINT));
                            let r = ui.add(egui::TextEdit::singleline(&mut self.search).id(id).hint_text("Поиск настроек  Ctrl+F").desired_width(210.0).frame(Frame::NONE).margin(Margin::symmetric(2, 7)));
                            if self.focus_search {
                                r.request_focus();
                                self.focus_search = false;
                            }
                            if !self.search.is_empty() && theme::icon_only(ui, icon::CLOSE, "Очистить").clicked() {
                                self.search.clear();
                            }
                        });
                    });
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
        let mut go = None;
        if self.sys.safe_mode {
            strip(ui, WARN, icon::SAFE, "Безопасный режим. Защитник Windows здесь не запускается, поэтому его можно отключить или включить скриптом LLC. После этого вернитесь к обычной загрузке.", |ui| {
                if self.page != Page::Security && theme::button(ui, "Защита и обновления", true).clicked() {
                    go = Some(Page::Security);
                }
            });
        }
        if self.read_only {
            let mut relaunch = false;
            strip(ui, INFO, icon::LOCK, "Режим просмотра: изменения недоступны без прав администратора.", |ui| {
                relaunch = theme::button(ui, "Перезапустить от имени администратора", true).clicked();
            });
            let args = if self.software.is_some() { format!("{} {}", launch::RESTART, launch::SOFTWARE) } else { launch::RESTART.into() };
            if relaunch && crate::engine::relaunch_as_admin(&args) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.session {
            strip(ui, WARN, icon::WARNING, "Игровой сеанс CS2 не завершён: фоновые службы, Wi-Fi или простой процессора остались в игровом режиме.", |ui| {
                if theme::button(ui, "Вернуть настройки", !self.locked()).clicked() {
                    job = Some(Job::RestoreSession);
                }
            });
        }
        if self.explorer && !self.read_only {
            strip(ui, INFO, icon::INFO, "Панель задач и Проводник обновятся после перезапуска Проводника.", |ui| {
                if theme::button(ui, "Перезапустить Проводник", self.busy.is_none()).clicked() {
                    job = Some(Job::RestartExplorer);
                }
            });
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
        if let Some(p) = go {
            self.go(p);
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

    // ----- Главная -----

    fn home(&mut self, ui: &mut Ui) {
        let (done, total) = self.counts(None);
        let todo = self.todo();
        let locked = self.locked();
        let mut go = None;
        let mut open = None;

        // Итог и главные действия
        let hero = Frame::new().fill(CARD).corner_radius(16.0).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(22));
        hero.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(96.0, 96.0), Sense::hover());
                let part = if total == 0 { 0.0 } else { done as f32 / total as f32 };
                theme::ring(ui.painter(), rect.center(), 40.0, part, OK, 7.0);
                ui.painter().text(rect.center() - vec2(0.0, 7.0), Align2::CENTER_CENTER, format!("{done}"), theme::bold(24.0), TEXT);
                ui.painter().text(rect.center() + vec2(0.0, 15.0), Align2::CENTER_CENTER, format!("из {total}"), FontId::proportional(12.0), DIM);
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let head = if todo.is_empty() && total > 0 { "Набор «База LLC» применён" } else { "Настройка Windows под CS2" };
                    ui.label(heading(head, 21.0));
                    ui.add(egui::Label::new(text(format!("Включено {done} из {total} настроек. Перед каждым изменением программа сохраняет исходные значения — их можно вернуть в разделе «Вернуть как было»."), 13.5, DIM)).wrap());
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if theme::primary_icon(ui, icon::BOLT, "Быстрая настройка", true).clicked() {
                            go = Some(Page::Profiles);
                        }
                        if !todo.is_empty() && theme::icon_button(ui, icon::CHECK, &format!("Применить «Базу LLC» ({})", todo.len()), !locked).clicked() {
                            self.confirm = Some(Confirm::Apply {
                                title: "Применить пункты из «Базы LLC»?".into(),
                                body: "В списке только ещё не применённые настройки. Полный состав профиля доступен в «Быстрой настройке».".into(),
                                button: "Применить",
                                list: todo.iter().map(|id| (*id, None)).collect(),
                                profile: false,
                            });
                        }
                        if theme::icon_button(ui, icon::HEALTH, "Диагностика", true).clicked() {
                            go = Some(Page::Diagnostics);
                        }
                    });
                });
            });
        });

        // Состояние системы
        theme::section(ui, "Состояние системы", "Защита, обновления и режимы Windows. Подробности — на странице «Защита и обновления»");
        let tiles = self.status_tiles();
        let cols = if ui.available_width() > 900.0 { 3 } else { 2 };
        grid(ui, cols, tiles.len(), 104.0, |ui, i| {
            let t = &tiles[i];
            if status_tile(ui, t) {
                open = Some(t.target);
            }
        });

        // Разделы
        theme::section(ui, "Разделы настроек", "");
        let sections: Vec<(Section, usize, usize)> = Section::ALL
            .iter()
            .map(|s| {
                let (d, t) = self.counts(Some(*s));
                (*s, d, t)
            })
            .collect();
        let cols = if ui.available_width() > 900.0 { 4 } else { 3 };
        grid(ui, cols, sections.len(), 92.0, |ui, i| {
            let (s, d, t) = sections[i];
            if section_tile(ui, s, d, t) {
                go = Some(Page::Section(s));
            }
        });

        // Компьютер и инструменты
        ui.add_space(4.0);
        let wide = ui.available_width() > 860.0;
        let facts = self.facts();
        let mut tool_go = None;
        let computer = |ui: &mut Ui| {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::PC).font(theme::icons(15.0)).color(ACCENT));
                    ui.label(heading("Этот компьютер", 15.5));
                });
                ui.add_space(4.0);
                egui::Grid::new("facts").num_columns(2).spacing(vec2(22.0, 8.0)).show(ui, |ui| {
                    for (k, v) in &facts {
                        ui.label(text(*k, 13.0, FAINT));
                        ui.add(egui::Label::new(text(v, 13.5, TEXT)).wrap());
                        ui.end_row();
                    }
                });
            });
        };
        let mut tools_card = |ui: &mut Ui| {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::TOOLS).font(theme::icons(15.0)).color(ACCENT));
                    ui.label(heading("Инструменты", 15.5));
                });
                ui.add_space(2.0);
                for (page, glyph, title, sub) in TILES {
                    if list_link(ui, glyph, title, sub) {
                        tool_go = Some(page);
                    }
                }
            });
        };
        if wide {
            ui.columns(2, |cols| {
                cols[0].with_layout(Layout::top_down(Align::Min), computer);
                cols[1].with_layout(Layout::top_down(Align::Min), &mut tools_card);
            });
        } else {
            computer(ui);
            tools_card(ui);
        }
        if let Some(p) = tool_go {
            go = Some(p);
        }

        if !todo.is_empty() {
            theme::section(ui, "Не применено из «Базы LLC»", "Настройки без снижения защиты, которые входят в основной профиль");
            let list: Vec<Tweak> = self.tweaks.iter().filter(|t| todo.contains(&t.id)).cloned().collect();
            for t in &list {
                self.tweak_card(ui, t);
            }
        }
        if let Some(id) = open {
            match id {
                "page:security" => go = Some(Page::Security),
                id => self.expand(id),
            }
        }
        if let Some(p) = go {
            self.go(p);
        }
    }

    fn facts(&self) -> Vec<(&'static str, String)> {
        let s = &self.sys;
        let gpu = s.gpus.iter().map(|g| format!("{} · драйвер {}", g.name, g.driver)).collect::<Vec<_>>().join("\n");
        let speed = s.ram.iter().map(|m| m.configured).min().map(|c| format!(" · {c} МТ/с · планок: {}", s.ram.len())).unwrap_or_default();
        vec![
            ("Windows", format!("{} {} · сборка {}.{}", s.os_name, s.release, s.build, s.revision)),
            ("Процессор", format!("{} · потоков: {}", s.cpu, s.threads)),
            ("Видеокарта", if gpu.is_empty() { "не найдена".into() } else { gpu }),
            ("Память", format!("{} ГБ{speed}", s.ram_gb)),
            ("Компьютер", if s.laptop { "ноутбук".into() } else { "настольный".into() }),
            ("CS2", if s.cs2.is_some() { "установлена".into() } else { "не найдена в библиотеках Steam".into() }),
        ]
    }

    /// Плитки состояния на главной.
    fn status_tiles(&self) -> Vec<StatusTile> {
        let mut out = vec![];
        for p in &self.health.panels {
            if matches!(p.id, "smartscreen") {
                continue;
            }
            let sub = p.badges.first().map(|b| b.0.clone()).unwrap_or_else(|| p.summary.clone());
            out.push(StatusTile { glyph: security::panel_icon(p.id), title: p.title, state: p.state.clone(), color: tone_color(p.tone), sub, target: "page:security" });
        }
        if out.is_empty() {
            for (id, title) in [("defender", "Защитник Windows"), ("updates", "Центр обновления Windows"), ("drivers", "Драйверы через Центр обновления"), ("firewall", "Брандмауэр Windows")] {
                out.push(StatusTile { glyph: security::panel_icon(id), title, state: "Чтение…".into(), color: FAINT, sub: String::new(), target: "page:security" });
            }
        }
        for (id, glyph) in [("sec.vbs", icon::CHIP), ("sec.uac", icon::LOCK)] {
            if let (Some(t), Some(v)) = (self.tweak(id), self.views.get(id)) {
                let color = match v.status.state {
                    State::Applied => OFF,
                    State::Partial => WARN,
                    _ => OK,
                };
                let sub = v.note.clone().unwrap_or_else(|| t.summary.to_string());
                out.push(StatusTile { glyph, title: t.title, state: capitalize(&v.status.text), color, sub, target: t.id });
            }
        }
        out
    }

    // ----- Быстрая настройка -----

    fn profiles_page(&mut self, ui: &mut Ui) {
        if let Some(m) = self.manual {
            theme::tinted(ui, OK, |ui| {
                ui.label(heading("Профиль применён", 16.5));
                ui.label(text("Эти инструменты настраиваются вручную:", 13.5, DIM));
                ui.horizontal_wrapped(|ui| {
                    for id in m {
                        let Some(t) = self.tweak(id).cloned() else { continue };
                        if theme::button(ui, t.title, true).clicked() {
                            match t.kind {
                                Kind::Page(tool) => self.go(Page::Tool(tool)),
                                _ => self.expand(t.id),
                            }
                        }
                    }
                });
            });
        }
        let Some((index, _)) = &self.checklist else {
            ui.label(text("У каждого профиля свой список настроек. Применяются отмеченные пункты, уже включённые варианты сняты с выбора.", 13.5, DIM));
            let mut open = None;
            let n = self.profiles.len();
            let profiles: Vec<(&str, &str, &str, usize)> = self.profiles.iter().map(|p| (p.title, p.summary, p.details, p.items.len())).collect();
            ui.columns(n, |cols| {
                for (i, (title, summary, details, count)) in profiles.iter().enumerate() {
                    let main = i == 0;
                    cols[i].with_layout(Layout::top_down(Align::Min), |ui| {
                        let frame = Frame::new()
                            .fill(if main { Color32::from_rgb(29, 26, 27) } else { CARD })
                            .corner_radius(16.0)
                            .stroke(Stroke::new(1.0, if main { tint(ACCENT, 0.45) } else { LINE }))
                            .inner_margin(Margin::same(20));
                        frame.show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_height(230.0);
                            ui.horizontal(|ui| {
                                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                                theme::icon_disc(ui.painter(), rect.center(), 18.0, if main { icon::BOLT } else { icon::STAR }, ACCENT);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    ui.label(heading(*title, 18.0));
                                    ui.label(text(format!("пунктов: {count}"), 12.0, FAINT));
                                });
                            });
                            ui.add_space(6.0);
                            ui.label(text(*summary, 14.0, ACCENT));
                            ui.add(egui::Label::new(text(*details, 13.0, DIM)).wrap());
                            ui.add_space(8.0);
                            let clicked = if main { theme::primary(ui, "Выбрать пункты", true).clicked() } else { theme::button(ui, "Выбрать пункты", true).clicked() };
                            if clicked {
                                open = Some(i);
                            }
                        });
                    });
                }
            });
            if let Some(i) = open {
                self.manual = None;
                self.open_profile(i);
            }
            return;
        };
        let index = *index;
        let mut apply = false;
        let mut back = false;
        let p_title = self.profiles[index].title;
        let checked = self.checklist.as_ref().map_or(0, |(_, l)| l.iter().filter(|x| x.2).count());
        ui.horizontal(|ui| {
            if theme::icon_button(ui, icon::BACK, "Назад", true).clicked() {
                back = true;
            }
            ui.add_space(4.0);
            ui.label(heading(p_title, 18.0));
            ui.label(text(format!("отмечено {checked}"), 13.0, DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::primary(ui, format!("Применить отмеченные ({checked})"), !self.locked() && checked > 0).clicked() {
                    apply = true;
                }
                if theme::button(ui, "Снять все", true).clicked()
                    && let Some((_, l)) = &mut self.checklist
                {
                    l.iter_mut().for_each(|x| x.2 = false);
                }
                if theme::button(ui, "Отметить все", true).clicked()
                    && let Some((_, l)) = &mut self.checklist
                {
                    let tweaks = &self.tweaks;
                    let sys = &self.sys;
                    l.iter_mut().for_each(|x| x.2 = tweaks.iter().find(|t| t.id == x.0).is_some_and(|t| t.unavailable(sys).is_none()));
                }
            });
        });
        let items = self.checklist.as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
        let mut toggled = None;
        let mut sections: Vec<Section> = vec![];
        for (id, _, _) in &items {
            if let Some(t) = self.tweak(id)
                && !sections.contains(&t.section)
            {
                sections.push(t.section);
            }
        }
        for s in sections {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(section_icon(s)).font(theme::icons(14.0)).color(ACCENT));
                    ui.label(heading(s.title(), 15.0));
                });
                ui.add_space(2.0);
                for (n, (id, choice, on)) in items.iter().enumerate() {
                    let Some(t) = self.tweak(id) else { continue };
                    if t.section != s {
                        continue;
                    }
                    let st = self.views.get(id).map(|v| &v.status);
                    let na = st.is_some_and(|s| s.state == State::Unavailable);
                    let already = st.is_some_and(|s| s.state == State::Applied && (choice.is_none() || s.choice == *choice));
                    let row = ui.horizontal(|ui| {
                        let mut c = *on;
                        if ui.add_enabled(!na, egui::Checkbox::without_text(&mut c)).changed() {
                            toggled = Some(n);
                        }
                        ui.label(text(t.title, 13.5, if na { FAINT } else { TEXT }));
                        if let Some(ch) = choice.and_then(|k| t.choice(k)) {
                            chip(ui, ch.short, ACCENT);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| match st {
                            Some(s) if na => {
                                ui.label(text(&s.text, 12.5, FAINT));
                            }
                            _ if already => {
                                pill(ui, Some(icon::CHECK), "уже применено", OK);
                            }
                            Some(s) => {
                                ui.label(text(format!("сейчас: {}", s.text), 12.5, DIM));
                            }
                            None => {}
                        });
                    });
                    row.response.on_hover_text(t.summary);
                }
            });
        }
        if let (Some(n), Some((_, l))) = (toggled, &mut self.checklist) {
            l[n].2 = !l[n].2;
        }
        if back {
            self.checklist = None;
        }
        if apply {
            let list: Vec<_> = items.iter().filter(|x| x.2).map(|x| (x.0, x.1)).collect();
            self.confirm = Some(Confirm::Apply {
                title: format!("Применить «{p_title}»?"),
                body: "Перед применением программа запросит у Windows точку восстановления. Исходные значения сохранятся для каждого пункта отдельно.".into(),
                button: "Применить",
                list,
                profile: true,
            });
        }
    }

    // ----- Разделы -----

    fn search_results(&mut self, ui: &mut Ui) {
        let q = self.search.trim().to_lowercase();
        let hit = |t: &Tweak| [t.title, t.summary, t.details, t.id].iter().any(|s| s.to_lowercase().contains(&q));
        let list: Vec<Tweak> = self.tweaks.iter().filter(|t| hit(t)).cloned().collect();
        ui.label(text(format!("Найдено: {}", list.len()), 13.5, DIM));
        if list.is_empty() {
            theme::empty(ui, icon::SEARCH, "Ничего не найдено", &format!("По запросу «{}» нет настроек.", self.search.trim()));
        }
        let mut last = None;
        for t in &list {
            if last != Some(t.section) {
                ui.add_space(2.0);
                ui.label(text(t.section.title(), 12.5, ACCENT));
                last = Some(t.section);
            }
            self.tweak_card(ui, t);
        }
    }

    fn list(&mut self, ui: &mut Ui, section: Section) {
        let list: Vec<Tweak> = self.tweaks.iter().filter(|t| t.section == section).cloned().collect();
        let count = |f: Filter| list.iter().filter(|t| self.matches(t, f)).count();
        let items = vec![
            ("Все".to_string(), list.len()),
            ("Включено".to_string(), count(Filter::On)),
            ("Не включено".to_string(), count(Filter::Off)),
            ("Частично".to_string(), count(Filter::Partial)),
        ];
        let filters = [Filter::All, Filter::On, Filter::Off, Filter::Partial];
        let current = filters.iter().position(|f| *f == self.filter).unwrap_or(0);
        ui.horizontal(|ui| {
            if let Some(i) = theme::segmented(ui, &items, current) {
                self.filter = filters[i];
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (done, total) = self.counts(Some(section));
                if total > 0 {
                    theme::bar(ui, done as f32 / total as f32, OK, 120.0);
                    ui.label(text(format!("включено {done} из {total}"), 12.5, DIM));
                }
            });
        });
        ui.add(egui::Label::new(text(section.blurb(), 13.0, FAINT)).wrap());
        if section == Section::Security {
            let mut go = false;
            strip(ui, INFO, icon::SHIELD, "Подробное состояние Защитника, Центра обновления, драйверов и брандмауэра — на отдельной странице.", |ui| {
                go = theme::button(ui, "Защита и обновления", true).clicked();
            });
            if go {
                self.go(Page::Security);
            }
        }
        let shown: Vec<Tweak> = list.iter().filter(|t| self.matches(t, self.filter)).cloned().collect();
        if shown.is_empty() {
            theme::empty(ui, icon::FILTER, "Пусто", "В этом отборе нет пунктов.");
        }
        for t in &shown {
            self.tweak_card(ui, t);
        }
    }

    fn matches(&self, t: &Tweak, f: Filter) -> bool {
        let st = self.state(t);
        match f {
            Filter::All => true,
            Filter::On => st == State::Applied,
            Filter::Off => t.is_tweak() && st == State::Default,
            Filter::Partial => st == State::Partial,
        }
    }

    // ----- Вернуть как было -----

    fn applied(&mut self, ui: &mut Ui) {
        let saved = self.saved();
        if saved.is_empty() {
            theme::empty(ui, icon::UNDO, "Пока ничего не менялось", "Перед первым изменением каждого пункта программа сохраняет исходные значения: реестр, службы, задачи, загрузчик и файлы.");
            return;
        }
        let locked = self.locked();
        ui.horizontal(|ui| {
            ui.label(text(format!("Сохранено пунктов: {}. Исходные значения записаны до первого изменения каждого из них.", saved.len()), 13.5, DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(ui, icon::UNDO, "Вернуть всё", !locked).clicked() {
                    self.confirm = Some(Confirm::RevertAll(saved.clone()));
                }
            });
        });
        let mut one = None;
        let mut open = None;
        card(ui, |ui| {
            for (i, id) in saved.iter().enumerate() {
                let v = &self.views[id];
                let Some(s) = &v.saved else { continue };
                if i > 0 {
                    separator(ui);
                }
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    let section = self.tweak(id).map_or(Section::Game, |t| t.section);
                    theme::icon_disc(ui.painter(), rect.center(), 16.0, section_icon(section), status_color(v.status.state));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            ui.label(text(self.title(id), 14.0, TEXT));
                            status_pill(ui, &v.status);
                        });
                        let what = s.summary();
                        ui.label(text(format!("изменено {}{}", when(Some(&s.at)), if what.is_empty() { String::new() } else { format!(" · сохранено — {what}") }), 12.0, FAINT));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::button(ui, "Вернуть", !locked).clicked() {
                            one = Some(*id);
                        }
                        if theme::link(ui, "Открыть").clicked() {
                            open = Some(*id);
                        }
                    });
                });
            }
        });
        if let Some(id) = one {
            self.start(Job::Revert(vec![id]));
        }
        if let Some(id) = open {
            match self.tweak(id).map(|t| t.kind) {
                Some(Kind::Page(tool)) => self.go(Page::Tool(tool)),
                _ => self.expand(id),
            }
        }
    }

    // ----- Карточка настройки -----

    fn tweak_card(&mut self, ui: &mut Ui, t: &Tweak) {
        let Some(v) = self.views.get(t.id) else { return };
        let status = &v.status;
        let usable = status.state != State::Unavailable;
        let enabled = usable && !self.locked();
        let open = self.open == Some(t.id);
        let mut job = None;
        let mut nav = None;
        let mut ask = None;
        let mut toggle_open = false;

        let hover_id = egui::Id::unique((t.id, "hover"));
        let hovered = ui.ctx().data(|d| d.get_temp::<bool>(hover_id)).unwrap_or(false);
        let accent = match status.state {
            State::Applied => Some(OK),
            State::Partial => Some(WARN),
            _ => None,
        };
        let frame = Frame::new().fill(if hovered && !open { CARD_HOVER } else { CARD }).corner_radius(14.0).stroke(Stroke::new(1.0, if open { tint(ACCENT, 0.5) } else { LINE }));
        frame.show(ui, |ui| {
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::click());
            ui.ctx().data_mut(|d| d.insert_temp(hover_id, r.hovered()));
            if self.scroll_to == Some(t.id) {
                r.scroll_to_me(Some(Align::TOP));
            }
            toggle_open = r.clicked();
            let color = if usable { TEXT } else { FAINT };
            let control = if t.is_tweak() {
                Rect::from_center_size(pos2(rect.right() - 62.0, rect.center().y), vec2(44.0, 24.0))
            } else {
                Rect::from_center_size(pos2(rect.right() - 92.0, rect.center().y), vec2(108.0, 32.0))
            };
            let (glyph, scol) = status_look(status.state);
            let p = ui.painter();
            // Плашка статуса справа
            let galley = p.layout_no_wrap(status.text.clone(), theme::semibold(12.0), scol);
            let pw = galley.size().x + 32.0;
            let prect = Rect::from_min_size(pos2(control.left() - 14.0 - pw, rect.center().y - 12.0), vec2(pw, 24.0));
            p.rect_filled(prect, 12.0, tint(scol, 0.13));
            match glyph {
                Some(g) => {
                    p.text(pos2(prect.left() + 13.0, prect.center().y), Align2::CENTER_CENTER, g, theme::icons(10.0), scol);
                }
                None => {
                    p.circle_filled(pos2(prect.left() + 13.0, prect.center().y), 3.5, scol);
                }
            }
            p.galley(pos2(prect.left() + 23.0, prect.center().y - galley.size().y / 2.0), galley, scol);
            let clipped = p.with_clip_rect(rect.with_max_x(prect.left() - 12.0));
            let lead = match t.kind {
                Kind::Page(_) => Some(icon::OPEN),
                Kind::Action => Some(icon::PLAY),
                Kind::Tweak => None,
            };
            let x0 = rect.left() + 20.0;
            if let Some(c) = accent {
                p.rect_filled(Rect::from_min_size(pos2(rect.left() + 1.0, rect.top() + 14.0), vec2(3.0, rect.height() - 28.0)), 2.0, c);
            }
            let tx = if let Some(g) = lead {
                clipped.text(pos2(x0 + 6.0, rect.center().y), Align2::CENTER_CENTER, g, theme::icons(14.0), ACCENT);
                x0 + 26.0
            } else {
                x0
            };
            clipped.text(pos2(tx, rect.center().y - 11.0), Align2::LEFT_CENTER, t.title, theme::semibold(14.5), color);
            clipped.text(pos2(tx, rect.center().y + 11.0), Align2::LEFT_CENTER, t.summary, FontId::proportional(12.5), DIM);
            p.text(pos2(rect.right() - 17.0, rect.center().y), Align2::CENTER_CENTER, if open { icon::UP } else { icon::DOWN }, theme::icons(10.5), FAINT);
            match t.kind {
                Kind::Tweak => {
                    let on = status.state == State::Applied;
                    if theme::switch(ui, control, ui.make_persistent_id((t.id, "switch")), on, status.state == State::Partial, enabled, t.title) {
                        job = Some(if on { Job::Revert(vec![t.id]) } else { Job::Apply(vec![(t.id, None)]) });
                    }
                }
                Kind::Page(tool) => {
                    if ui.put(control, egui::Button::new(text("Открыть", 13.0, TEXT)).corner_radius(egui::CornerRadius::same(9))).clicked() {
                        nav = Some(Page::Tool(tool));
                    }
                }
                Kind::Action => {
                    let c = t.recommended_for(&self.sys);
                    let short = c.and_then(|k| t.choice(k)).map_or("Выполнить", |c| c.short);
                    if ui.put(control, egui::Button::new(text(capitalize(short), 13.0, TEXT)).corner_radius(egui::CornerRadius::same(9))).clicked() && usable && self.busy.is_none() {
                        ask = Some(c);
                    }
                }
            }
            r.on_hover_cursor(CursorIcon::PointingHand);

            if open {
                Frame::new().inner_margin(Margin { left: 20, right: 20, top: 0, bottom: 18 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    separator(ui);
                    ui.add(egui::Label::new(text(t.details, 13.5, TEXT)).wrap());
                    if let Some(n) = &v.note {
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new(icon::INFO).font(theme::icons(12.0)).color(ACCENT));
                            ui.add(egui::Label::new(text(n, 13.0, ACCENT)).wrap());
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        if t.is_tweak() {
                            let (name, c) = match t.impact {
                                Impact::High => ("заметно в игре", OK),
                                Impact::Medium => ("среднее влияние", INFO),
                                Impact::Low => ("небольшое влияние", DIM),
                            };
                            chip(ui, name, c);
                        }
                        if t.reboot {
                            chip(ui, "после перезагрузки", WARN);
                        }
                        if t.restart_explorer {
                            chip(ui, "после перезапуска Проводника", INFO);
                        }
                        if t.irreversible {
                            chip(ui, "без отката", FAINT);
                        }
                    });
                    match t.kind {
                        Kind::Tweak if !t.choices.is_empty() => {
                            ui.add_space(2.0);
                            ui.label(text("Варианты", 12.5, FAINT));
                            for c in &t.choices {
                                let current = status.choice == Some(c.key);
                                if choice_row(ui, c.label, current, c.recommended, enabled) && !current {
                                    job = Some(Job::Apply(vec![(t.id, Some(c.key))]));
                                }
                            }
                        }
                        Kind::Action if t.choices.len() > 1 => {
                            ui.horizontal_wrapped(|ui| {
                                for c in t.choices.iter().filter(|c| c.available(&self.sys)) {
                                    if theme::button(ui, c.label, enabled).clicked() {
                                        ask = Some(Some(c.key));
                                    }
                                }
                            });
                        }
                        _ => {}
                    }
                    if !v.changes.is_empty() {
                        let ok = v.changes.iter().filter(|c| c.ok).count();
                        let title = text(format!("Параметры реестра: совпадает {ok} из {}", v.changes.len()), 12.5, DIM);
                        egui::CollapsingHeader::new(title).id_salt((t.id, "reg")).show(ui, |ui| {
                            egui::Grid::new((t.id, "grid")).num_columns(4).spacing(vec2(12.0, 5.0)).show(ui, |ui| {
                                ui.label("");
                                ui.label(text("параметр", 11.5, FAINT));
                                ui.label(text("сейчас", 11.5, FAINT));
                                ui.label(text("вариант", 11.5, FAINT));
                                ui.end_row();
                                for c in &v.changes {
                                    let (g, col) = if c.ok { (icon::CHECK, OK) } else { (icon::DOT, FAINT) };
                                    ui.label(RichText::new(g).font(theme::icons(10.0)).color(col));
                                    ui.add(egui::Label::new(mono(&c.key, 11.5, DIM)).truncate()).on_hover_text(&c.key);
                                    ui.label(mono(&c.current, 11.5, if c.ok { OK } else { TEXT }));
                                    ui.label(mono(&c.target, 11.5, DIM));
                                    ui.end_row();
                                }
                            });
                        });
                    }
                    let can = v.can_revert && (v.saved.is_some() || t.is_tweak() && !matches!(status.state, State::Default | State::Unavailable));
                    if can || v.saved.is_some() {
                        ui.horizontal(|ui| {
                            if can {
                                let hint = if v.saved.is_some() { "Вернёт значения, которые были до первого изменения" } else { "Исходные значения не сохранялись: вернёт значения Windows" };
                                if theme::icon_button(ui, icon::UNDO, "Вернуть как было", enabled).on_hover_text(hint).clicked() {
                                    job = Some(Job::Revert(vec![t.id]));
                                }
                            }
                            if let Some(s) = &v.saved {
                                ui.label(text(format!("изменено {}", when(Some(&s.at))), 12.0, FAINT));
                            }
                        });
                    }
                });
            }
        });
        if self.scroll_to == Some(t.id) {
            self.scroll_to = None;
        }
        if toggle_open && job.is_none() && nav.is_none() && ask.is_none() {
            self.open = if open { None } else { Some(t.id) };
        }
        if let Some(c) = ask {
            self.ask_or_apply(t, c);
        }
        if let Some(p) = nav {
            self.go(p);
        }
        if let Some(j) = job {
            self.start(j);
        }
    }

    // ----- Подтверждение -----

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(c) = &mut self.confirm else { return };
        let (title, body, button, ids): (String, String, &str, Vec<&'static str>) = match c {
            Confirm::Apply { title, body, button, list, .. } => (title.clone(), body.clone(), button, list.iter().map(|x| x.0).collect()),
            Confirm::RevertAll(ids) => ("Вернуть всё как было?".into(), "Будут восстановлены значения, сохранённые до изменений.".into(), "Вернуть всё", ids.clone()),
            Confirm::Tool { title, body, button, .. } => (title.clone(), body.clone(), button, vec![]),
        };
        let names: Vec<&str> = ids.iter().map(|id| self.tweaks.iter().find(|t| t.id == *id).map_or("", |t| t.title)).collect();
        let (mut yes, mut no) = (false, false);
        let frame = Frame::new().fill(CARD).corner_radius(16.0).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(22));
        let modal = egui::Modal::new(egui::Id::unique("confirm")).backdrop_color(Color32::from_black_alpha(150)).frame(frame).show(ctx, |ui| {
            ui.set_width(480.0);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                theme::icon_disc(ui.painter(), rect.center(), 18.0, icon::INFO, ACCENT);
                ui.add_space(2.0);
                ui.label(heading(&title, 17.0));
            });
            ui.add_space(2.0);
            ui.add(egui::Label::new(text(&body, 13.5, DIM)).wrap());
            if !names.is_empty() {
                Frame::new().fill(SIDE).corner_radius(10.0).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for n in &names {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(icon::CHECK).font(theme::icons(10.0)).color(OK));
                                ui.label(text(*n, 13.5, TEXT));
                            });
                        }
                    });
                });
            }
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                yes = theme::primary(ui, button, true).clicked();
                no = theme::button(ui, "Отмена", true).clicked();
            });
        });
        if yes {
            let job = match self.confirm.take() {
                Some(Confirm::Apply { list, profile, .. }) if !list.is_empty() => {
                    if profile {
                        self.manual = self.checklist.as_ref().map(|(i, _)| self.profiles[*i].manual);
                        self.checklist = None;
                        Some(Job::Profile(list))
                    } else {
                        Some(Job::Apply(list))
                    }
                }
                Some(Confirm::RevertAll(ids)) => Some(Job::Revert(ids)),
                Some(Confirm::Tool { job, .. }) => *job,
                _ => None,
            };
            if let Some(j) = job {
                self.start(j);
            }
        } else if no || modal.should_close() {
            self.confirm = None;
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
            if self.page == Page::Diagnostics {
                self.tools.diag = None;
                self.start(Job::Diagnostics);
            } else {
                self.start(Job::Probe);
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
                            Page::Profiles => self.profiles_page(ui),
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

// ----- Общие части страниц -----

const TOOL_NAV: [(Tool, &str, &str); 7] = [
    (Tool::NetCheck, icon::WIFI, "Проверка интернета"),
    (Tool::Play, icon::PLAY, "Запуск CS2"),
    (Tool::Services, icon::GEAR, "Службы Windows"),
    (Tool::Devices, icon::CHIP, "Прерывания и MSI"),
    (Tool::Interrupts, icon::SPEED, "Замер DPC и ISR"),
    (Tool::RemoveApps, icon::DELETE, "Удаление приложений"),
    (Tool::Downloads, icon::DOWNLOAD, "Скачивание программ"),
];

const TILES: [(Page, &str, &str, &str); 4] = [
    (Page::Tool(Tool::NetCheck), icon::WIFI, "Проверка интернета", "Где теряются пакеты по пути до Valve"),
    (Page::Tool(Tool::Play), icon::PLAY, "Запуск CS2", "Сглаживание потерь и отчёт матча"),
    (Page::Tool(Tool::Devices), icon::CHIP, "Прерывания и MSI", "Устройства по ядрам процессора"),
    (Page::Tool(Tool::Interrupts), icon::SPEED, "Замер DPC и ISR", "Нагрузка драйверов на ядра"),
];

struct StatusTile {
    glyph: &'static str,
    title: &'static str,
    state: String,
    color: Color32,
    sub: String,
    target: &'static str,
}

fn section_icon(s: Section) -> &'static str {
    match s {
        Section::Game => icon::GAME,
        Section::System => icon::POWER,
        Section::Network => icon::GLOBE,
        Section::Security => icon::SHIELD,
        Section::Privacy => icon::EYE,
        Section::Interface => icon::BRUSH,
        Section::Apps => icon::APPS,
    }
}

fn page_title(p: Page) -> (&'static str, &'static str) {
    match p {
        Page::Home => ("Главная", "Состояние системы, разделы и быстрые действия"),
        Page::Security => ("Защита и обновления", "Защитник, Центр обновления, драйверы, брандмауэр и SmartScreen — по службам, политикам и отчёту Windows"),
        Page::Profiles => ("Быстрая настройка", "Профили и выбор настроек"),
        Page::Section(s) => (s.title(), "Нажмите на карточку, чтобы увидеть описание, варианты и параметры реестра"),
        Page::Diagnostics => ("Диагностика", "Состояние Windows, оборудования, сети и CS2"),
        Page::Tool(t) => match t {
            Tool::NetCheck => ("Проверка интернета", "Потери пакетов и задержка до роутера, провайдера и узлов Valve"),
            Tool::Play => ("Запуск CS2", "Проверка сети, сглаживание потерь, пауза фона и «чёрный ящик» матча"),
            Tool::Services => ("Службы Windows", "Состояние служб, тип запуска и наборы для восстановления"),
            Tool::Devices => ("Прерывания устройств и MSI", "Привязка прерываний к ядрам и режим MSI. Действует после перезагрузки"),
            Tool::Interrupts => ("Замер DPC и ISR", "Время обработки прерываний и отложенных вызовов по ядрам"),
            Tool::RemoveApps => ("Удаление приложений", "Встроенные приложения, Edge, OneDrive и компоненты Xbox"),
            Tool::Downloads => ("Скачивание программ", "Установщики в папку MyProgramsEXE рядом с программой"),
        },
        Page::Applied => ("Вернуть как было", "Сохранённые исходные значения по каждому пункту"),
        Page::Journal => ("Журнал действий", "Что и когда меняла программа"),
    }
}

/// «2026-12-11T22:10:05» → «11.12.2026 в 22:10».
fn when(iso: Option<&str>) -> String {
    let parts = iso.and_then(|s| {
        let (date, time) = s.split_once('T')?;
        let mut d = date.split('-');
        let (y, m, day) = (d.next()?, d.next()?, d.next()?);
        Some(format!("{day}.{m}.{y} в {}", time.get(..5)?))
    });
    parts.unwrap_or_else(|| "раньше".into())
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

pub(crate) fn tone_color(t: Tone) -> Color32 {
    match t {
        Tone::Good => OK,
        Tone::Off => OFF,
        Tone::Warn => WARN,
        Tone::Bad => BAD,
        Tone::Unknown => DIM,
    }
}

fn status_color(s: State) -> Color32 {
    status_look(s).1
}

/// Значок и цвет состояния карточки.
fn status_look(s: State) -> (Option<&'static str>, Color32) {
    match s {
        State::Applied => (Some(icon::CHECK), OK),
        State::Partial => (Some(icon::WARNING), WARN),
        State::Default => (None, DIM),
        State::Unavailable => (Some(icon::LOCK), FAINT),
        State::Info => (Some(icon::INFO), INFO),
    }
}

fn status_pill(ui: &mut Ui, s: &catalog::Status) {
    let (g, c) = status_look(s.state);
    pill(ui, g, &s.text, c);
}

fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, LINE_SOFT));
}

/// Строка варианта: круглая отметка, название и метки «сейчас», «при включении».
fn choice_row(ui: &mut Ui, label: &str, current: bool, recommended: bool, enabled: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    if current {
        p.rect_filled(rect, 9.0, tint(OK, 0.08));
    } else if r.hovered() && enabled {
        p.rect_filled(rect, 9.0, RAISED);
    }
    let c = pos2(rect.left() + 16.0, rect.center().y);
    p.circle_stroke(c, 7.0, Stroke::new(1.5, if current { OK } else { FAINT }));
    if current {
        p.circle_filled(c, 3.5, OK);
    }
    let galley = p.layout_no_wrap(label.into(), FontId::proportional(13.5), if enabled || current { TEXT } else { FAINT });
    let gw = galley.size().x;
    p.galley(pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    let mut x = rect.left() + 32.0 + gw + 10.0;
    for (on, l, col) in [(current, "сейчас", OK), (recommended, "при включении", ACCENT)] {
        if on {
            let g = p.layout_no_wrap(l.into(), FontId::proportional(11.5), col);
            let w = g.size().x + 14.0;
            let chip = Rect::from_min_size(pos2(x, rect.center().y - 10.0), vec2(w, 20.0));
            p.rect_filled(chip, 10.0, tint(col, 0.14));
            p.galley(pos2(chip.left() + 7.0, chip.center().y - g.size().y / 2.0), g, col);
            x += w + 6.0;
        }
    }
    let clicked = enabled && r.clicked();
    if enabled {
        r.on_hover_cursor(CursorIcon::PointingHand);
    }
    clicked
}

/// Сетка одинаковых плиток: `cols` колонок, высота плитки `h`.
fn grid(ui: &mut Ui, cols: usize, n: usize, h: f32, mut add: impl FnMut(&mut Ui, usize)) {
    let gap = 10.0;
    let w = (ui.available_width() - gap * (cols - 1) as f32) / cols as f32;
    for row in 0..n.div_ceil(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for c in 0..cols {
                let i = row * cols + c;
                if i >= n {
                    break;
                }
                ui.allocate_ui_with_layout(vec2(w, h), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(w);
                    add(ui, i);
                });
            }
        });
    }
}

fn status_tile(ui: &mut Ui, t: &StatusTile) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 104.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, 14.0, if r.hovered() { CARD_HOVER } else { CARD });
    p.rect_stroke(rect, 14.0, Stroke::new(1.0, if r.hovered() { tint(t.color, 0.5) } else { LINE }), egui::StrokeKind::Inside);
    theme::icon_disc(p, rect.left_top() + vec2(32.0, 34.0), 16.0, t.glyph, t.color);
    let clip = p.with_clip_rect(rect.shrink(1.0));
    clip.text(rect.left_top() + vec2(58.0, 24.0), Align2::LEFT_CENTER, t.title, FontId::proportional(12.5), DIM);
    clip.text(rect.left_top() + vec2(58.0, 44.0), Align2::LEFT_CENTER, &t.state, theme::semibold(16.0), t.color);
    let sub = ui.painter().layout(t.sub.clone(), FontId::proportional(12.0), FAINT, rect.width() - 34.0);
    let sub_rect = Rect::from_min_size(rect.left_top() + vec2(18.0, 64.0), vec2(rect.width() - 34.0, 34.0));
    ui.painter().with_clip_rect(sub_rect).galley(sub_rect.min, sub, FAINT);
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn section_tile(ui: &mut Ui, s: Section, done: usize, total: usize) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 92.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, 14.0, if r.hovered() { CARD_HOVER } else { CARD });
    p.rect_stroke(rect, 14.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    p.text(rect.left_top() + vec2(20.0, 27.0), Align2::CENTER_CENTER, section_icon(s), theme::icons(16.0), ACCENT);
    let clip = p.with_clip_rect(rect.shrink(2.0));
    clip.text(rect.left_top() + vec2(38.0, 27.0), Align2::LEFT_CENTER, s.title(), theme::semibold(13.5), TEXT);
    let label = if total > 0 { format!("включено {done} из {total}") } else { "инструменты".into() };
    clip.text(rect.left_top() + vec2(14.0, 54.0), Align2::LEFT_CENTER, label, FontId::proportional(12.0), DIM);
    if total > 0 {
        let bar = Rect::from_min_size(rect.left_top() + vec2(14.0, 70.0), vec2(rect.width() - 28.0, 5.0));
        theme::paint_bar(p, bar, done as f32 / total as f32, if done == total { OK } else { ACCENT });
    }
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Строка-ссылка со значком и подписью.
fn list_link(ui: &mut Ui, glyph: &str, title: &str, sub: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    let p = ui.painter();
    if r.hovered() {
        p.rect_filled(rect, 10.0, RAISED);
    }
    theme::icon_disc(p, pos2(rect.left() + 20.0, rect.center().y), 14.0, glyph, ACCENT);
    p.text(pos2(rect.left() + 44.0, rect.center().y - 8.0), Align2::LEFT_CENTER, title, theme::semibold(13.5), TEXT);
    p.text(pos2(rect.left() + 44.0, rect.center().y + 10.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), FAINT);
    p.text(pos2(rect.right() - 14.0, rect.center().y), Align2::CENTER_CENTER, icon::RIGHT, theme::icons(10.0), FAINT);
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Полоса-уведомление над содержимым страницы.
fn strip(ui: &mut Ui, color: Color32, sign: &str, message: &str, add: impl FnOnce(&mut Ui)) {
    Frame::new().fill(tint(color, 0.1)).corner_radius(12.0).stroke(Stroke::new(1.0, tint(color, 0.3))).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(sign).font(theme::icons(15.0)).color(color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                add(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(text(message, 13.5, TEXT)).wrap()));
            });
        });
    });
}

pub fn options() -> eframe::NativeOptions {
    let size = 64;
    let icon = egui::IconData { rgba: crate::icon::rgba(size), width: size, height: size };
    // Окно помещается в рабочую область: на ноутбуках 1366×768 и в безопасном режиме экран меньше
    let (w, h) = work_area().map_or((1240.0, 820.0), |(_, _, w, h)| (w, h));
    let inner = [(w - 40.0).clamp(640.0, 1240.0), (h - 70.0).clamp(480.0, 820.0)];
    let min = [inner[0].min(900.0), inner[1].min(600.0)];
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(launch::TITLE).with_inner_size(inner).with_min_inner_size(min).with_icon(std::sync::Arc::new(icon)),
        centered: true,
        ..Default::default()
    }
}

/// Положение окна по центру рабочей области основного монитора (в точках).
pub fn centered(builder: &egui::ViewportBuilder) -> Option<egui::Pos2> {
    let (x, y, w, h) = work_area()?;
    let size = builder.inner_size?;
    Some(egui::pos2(x + ((w - size.x) / 2.0).max(0.0), y + ((h - size.y - 32.0) / 2.0).max(0.0)))
}

/// Рабочая область основного монитора без панели задач, в точках: x, y, ширина, высота.
fn work_area() -> Option<(f32, f32, f32, f32)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, LOGPIXELSX, ReleaseDC};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
    let mut r = RECT::default();
    // SAFETY: функции только заполняют переданную структуру; контекст экрана освобождается.
    let (ok, dpi) = unsafe {
        let ok = SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut r).cast(), 0) != 0;
        let dc = GetDC(std::ptr::null_mut());
        let dpi = if dc.is_null() { 96 } else { GetDeviceCaps(dc, LOGPIXELSX as i32) };
        ReleaseDC(std::ptr::null_mut(), dc);
        (ok, dpi)
    };
    let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
    (ok && r.right > r.left && r.bottom > r.top).then(|| (r.left as f32 / scale, r.top as f32 / scale, (r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_readable() {
        assert_eq!(when(Some("2026-12-11T22:10:05")), "11.12.2026 в 22:10");
        assert_eq!(when(Some("")), "раньше");
        assert_eq!(when(None), "раньше");
    }
}
