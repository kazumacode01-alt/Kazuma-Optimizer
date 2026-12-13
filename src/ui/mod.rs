//! Окно программы.

mod theme;
mod tools;
mod worker;

use crate::catalog::profiles::{self, Profile};
use crate::catalog::{self, Impact, Kind, Section, State, Tool, Tweak};
use crate::engine::{Engine, Mode};
use crate::sys::Sys;
use eframe::egui::{self, Align, Align2, Color32, CursorIcon, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use theme::{ACCENT, BAD, BG, CARD, CARD_HOVER, DIM, INFO, LINE, OK, SIDE, TEXT, WARN, heading, icon, text};
use worker::{Event, Job, View, Worker};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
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
    sys: Sys,
    data_dir: PathBuf,
    read_only: bool,
    reboot: bool,
    explorer: bool,
    session: bool,
    busy: Option<String>,
    /// Заданий в очереди рабочего потока.
    pending: usize,
    notice: Option<Notice>,
    pub page: Page,
    /// Раскрытая карточка.
    pub open: Option<&'static str>,
    /// Карточку открыли из другого места: прокрутить к ней один раз.
    scroll_to: Option<&'static str>,
    pub search: String,
    confirm: Option<Confirm>,
    profiles: Vec<Profile>,
    /// Открытый список пунктов профиля: номер профиля и отметки.
    checklist: Option<(usize, Vec<Check>)>,
    /// Профиль применён: что сделать вручную.
    manual: Option<&'static [&'static str]>,
    tools: tools::State,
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
            sys,
            data_dir,
            read_only,
            reboot: false,
            explorer: false,
            session: false,
            busy: Some("Чтение состояния".into()),
            pending: 1,
            notice: None,
            page: Page::Home,
            open: None,
            scroll_to: None,
            search: String::new(),
            confirm: None,
            profiles: profiles::all(),
            checklist: None,
            manual: None,
            tools: tools::State::default(),
        };
        if let Some(id) = resume {
            app.expand(&id);
        }
        app
    }

    /// Состояние прочитано и ничего не выполняется.
    pub fn idle(&self) -> bool {
        self.busy.is_none() && self.tools.idle()
    }

    pub fn expand(&mut self, id: &str) {
        if let Some(t) = self.tweaks.iter().find(|t| t.id == id) {
            self.page = Page::Section(t.section);
            self.search.clear();
            self.open = Some(t.id);
            self.scroll_to = Some(t.id);
        }
    }

    /// Переход на страницу: страницы инструментов при первом открытии читают свои данные.
    pub fn go(&mut self, page: Page) {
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
            Page::Journal => self.tools.journal = Some(tools::journal(&self.data_dir)),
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

    fn receive(&mut self) {
        while let Ok(e) = self.worker.events.try_recv() {
            match e {
                Event::Progress(title) => self.busy = Some(title),
                Event::Views { views, reboot, explorer, session } => {
                    self.views = views;
                    self.reboot = reboot;
                    self.explorer = explorer;
                    self.session = session;
                }
                Event::Finished => {
                    self.pending = self.pending.saturating_sub(1);
                    if self.pending == 0 {
                        self.busy = None;
                    }
                }
                Event::Done { errors, .. } if !errors.is_empty() => {
                    let lines: Vec<_> = errors.iter().map(|(t, e)| format!("{t}: {e}")).collect();
                    self.notice = Some(Notice::Error(lines.join("\n")));
                }
                Event::Done { ok, reverted, .. } => {
                    let what = if reverted { "Возвращено как было" } else { "Готово" };
                    self.notice = Some(Notice::Ok(if ok == 1 { what.into() } else { format!("{what}: {ok}") }));
                }
                Event::Message(Ok(m)) => self.notice = Some(Notice::Ok(m)),
                Event::Message(Err(m)) => self.notice = Some(Notice::Error(m)),
                other => {
                    if let Some(n) = self.tools.receive(other) {
                        self.notice = Some(n);
                    }
                }
            }
        }
    }

    fn start(&mut self, job: Job) {
        if !matches!(job, Job::Open(_)) {
            self.notice = None;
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

    /// Что ещё стоит включить: без пунктов, которые снижают защиту или советуются не всем.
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

    // ----- Части окна -----

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let (rect, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
            ui.painter().rect_filled(rect, 9.0, ACCENT);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, "K", theme::semibold(20.0), Color32::from_rgb(30, 16, 6));
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(heading("Kazuma Optimizer", 16.0));
                ui.label(text(format!("версия {}", env!("CARGO_PKG_VERSION")), 12.0, DIM));
            });
        });
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut go = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if theme::nav(ui, icon::HOME, "Главная", "", self.page == Page::Home) {
                go = Some(Page::Home);
            }
            if theme::nav(ui, icon::BOLT, "Быстрая настройка", "", self.page == Page::Profiles) {
                go = Some(Page::Profiles);
            }
            theme::caption(ui, "Настройки");
            for s in Section::ALL {
                let (done, total) = self.counts(Some(s));
                let count = if total > 0 { format!("{done}/{total}") } else { String::new() };
                if theme::nav(ui, section_icon(s), s.title(), &count, self.page == Page::Section(s)) {
                    go = Some(Page::Section(s));
                }
            }
            theme::caption(ui, "Инструменты");
            let warnings = self.tools.diag.as_ref().map_or(0, |d| d.iter().filter(|i| i.level <= crate::tools::diag::Level::Warn).count());
            let diag_count = if warnings > 0 { warnings.to_string() } else { String::new() };
            if theme::nav(ui, icon::HEALTH, "Диагностика", &diag_count, self.page == Page::Diagnostics) {
                go = Some(Page::Diagnostics);
            }
            for (tool, glyph, label) in TOOL_NAV {
                if theme::nav(ui, glyph, label, "", self.page == Page::Tool(tool)) {
                    go = Some(Page::Tool(tool));
                }
            }
            theme::caption(ui, "История");
            let saved = self.saved().len();
            if theme::nav(ui, icon::UNDO, "Вернуть как было", &if saved > 0 { saved.to_string() } else { String::new() }, self.page == Page::Applied) {
                go = Some(Page::Applied);
            }
            if theme::nav(ui, icon::HISTORY, "Журнал действий", "", self.page == Page::Journal) {
                go = Some(Page::Journal);
            }
            ui.add_space(12.0);
            let (glyph, mode, color) = if self.read_only { (icon::LOCK, "Режим просмотра", WARN) } else { (icon::SHIELD, "Администратор", OK) };
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(RichText::new(glyph).font(theme::icons(12.0)).color(color));
                ui.label(text(mode, 12.5, color));
            });
        });
        if let Some(p) = go {
            self.go(p);
        }
    }

    fn banner(&mut self, ui: &mut Ui) {
        let mut job = None;
        if self.read_only {
            let mut relaunch = false;
            strip(ui, WARN, icon::WARNING, "Режим просмотра: чтобы менять настройки, нужны права администратора.", |ui| {
                relaunch = ui.button("Перезапустить от имени администратора").clicked();
            });
            if relaunch && crate::engine::relaunch_as_admin("") {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.session {
            strip(ui, WARN, icon::WARNING, "Игровой сеанс CS2 не завершён: фоновые службы, Wi-Fi или простой процессора остались в игровом режиме.", |ui| {
                if ui.add_enabled(!self.locked(), egui::Button::new("Вернуть настройки")).clicked() {
                    job = Some(Job::RestoreSession);
                }
            });
        }
        if self.explorer && !self.read_only {
            strip(ui, INFO, icon::INFO, "Панель задач и Проводник обновятся после перезапуска Проводника.", |ui| {
                if ui.add_enabled(self.busy.is_none(), egui::Button::new("Перезапустить Проводник")).clicked() {
                    job = Some(Job::RestartExplorer);
                }
            });
        }
        if self.reboot {
            strip(ui, ACCENT, icon::REBOOT, "Часть изменений начнёт действовать после перезагрузки.", |ui| {
                if ui.button("Перезагрузить").clicked() {
                    job = Some(Job::Reboot);
                }
            });
        }
        let mut close = false;
        if let Some(n) = &self.notice {
            let (color, sign, msg) = match n {
                Notice::Ok(m) => (OK, icon::CHECK, m),
                Notice::Error(m) => (BAD, icon::WARNING, m),
            };
            strip(ui, color, sign, msg, |ui| close = ui.button("Скрыть").clicked());
        }
        if close {
            self.notice = None;
        }
        if let Some(j) = job {
            self.start(j);
        }
    }

    fn home(&mut self, ui: &mut Ui) {
        let (done, total) = self.counts(None);
        let todo = self.todo();
        let locked = self.locked();
        let mut go = None;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let head = if todo.is_empty() && total > 0 { "Всё рекомендованное включено" } else { "Настройка Windows под CS2" };
                    ui.label(heading(head, 21.0));
                    ui.label(text(format!("Включено {done} из {total} пунктов. Перед каждым изменением программа сохраняет исходные значения — любой пункт можно вернуть."), 14.0, DIM));
                });
            });
            ui.add_space(4.0);
            theme::progress(ui, if total == 0 { 0.0 } else { done as f32 / total as f32 });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if theme::primary(ui, "Быстрая настройка", true).clicked() {
                    go = Some(Page::Profiles);
                }
                if theme::icon_button(ui, icon::HEALTH, "Диагностика", true).clicked() {
                    go = Some(Page::Diagnostics);
                }
                if !todo.is_empty() && theme::button(ui, format!("Включить рекомендуемое ({})", todo.len()), !locked).clicked() {
                    self.confirm = Some(Confirm::Apply {
                        title: "Включить рекомендуемое?".into(),
                        body: "Пункты из «Базы LLC», которые ещё не включены. Исходные значения сохранятся, каждый пункт можно вернуть отдельно.".into(),
                        button: "Включить",
                        list: todo.iter().map(|id| (*id, None)).collect(),
                        profile: false,
                    });
                }
            });
        });

        ui.add_space(4.0);
        ui.columns(4, |cols| {
            for (i, (page, glyph, title, sub)) in TILES.iter().enumerate() {
                if tile(&mut cols[i], glyph, title, sub) {
                    go = Some(*page);
                }
            }
        });

        ui.add_space(4.0);
        ui.label(heading("Этот компьютер", 16.0));
        let s = &self.sys;
        let gpu = s.gpus.iter().map(|g| format!("{}, драйвер {}", g.name, g.driver)).collect::<Vec<_>>().join("\n");
        let speed = s.ram.iter().map(|m| m.configured).min().map(|c| format!(", {c} МТ/с, планок: {}", s.ram.len())).unwrap_or_default();
        let facts = [
            ("Windows", format!("{} {}, сборка {}.{}", s.os_name, s.release, s.build, s.revision)),
            ("Процессор", format!("{}, потоков: {}", s.cpu, s.threads)),
            ("Видеокарта", if gpu.is_empty() { "не найдена".into() } else { gpu }),
            ("Память", format!("{} ГБ{speed}", s.ram_gb)),
            ("Компьютер", if s.laptop { "ноутбук".into() } else { "настольный".into() }),
            ("CS2", if s.cs2.is_some() { "установлена".into() } else { "не найдена в библиотеках Steam".into() }),
        ];
        card(ui, |ui| {
            egui::Grid::new("facts").num_columns(2).spacing(vec2(28.0, 9.0)).show(ui, |ui| {
                for (k, v) in &facts {
                    ui.label(text(*k, 14.0, DIM));
                    ui.label(text(v, 14.0, TEXT));
                    ui.end_row();
                }
            });
        });

        if !todo.is_empty() {
            ui.add_space(4.0);
            ui.label(heading("Можно включить", 16.0));
            let list: Vec<Tweak> = self.tweaks.iter().filter(|t| todo.contains(&t.id)).cloned().collect();
            for t in &list {
                self.tweak_card(ui, t);
            }
        }
        if let Some(p) = go {
            self.go(p);
        }
    }

    fn profiles_page(&mut self, ui: &mut Ui) {
        if let Some(m) = self.manual {
            card(ui, |ui| {
                ui.label(heading("Профиль применён. Дальше — вручную", 17.0));
                ui.label(text("Эти пункты нельзя применить автоматически: откройте каждый и пройдите шаги. Ещё проверьте XMP/EXPO в BIOS и подключите мышь и клавиатуру к USB-портам процессора.", 14.0, DIM));
                for id in m {
                    let Some(t) = self.tweak(id).cloned() else { continue };
                    ui.horizontal(|ui| {
                        ui.label(text(format!("•  {}", t.title), 14.0, TEXT));
                        if ui.small_button("Открыть").clicked() {
                            match t.kind {
                                Kind::Page(tool) => self.go(Page::Tool(tool)),
                                _ => self.expand(t.id),
                            }
                        }
                    });
                }
            });
        }
        let Some((index, _)) = &self.checklist else {
            ui.label(text("Набор пунктов одной кнопкой. Перед применением вы увидите список и сможете снять любые галочки; создаётся точка восстановления, а каждый пункт можно вернуть отдельно.", 14.0, DIM));
            let mut open = None;
            for (i, p) in self.profiles.iter().enumerate() {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width(ui.available_width() - 200.0);
                            ui.label(heading(p.title, 18.0));
                            ui.label(text(p.summary, 14.0, ACCENT));
                            ui.add(egui::Label::new(text(p.details, 13.5, DIM)).wrap());
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let label = format!("Выбрать пункты ({})", p.items.len());
                            let clicked = if i == 0 { theme::primary(ui, label, true).clicked() } else { theme::button(ui, label, true).clicked() };
                            if clicked {
                                open = Some(i);
                            }
                        });
                    });
                });
            }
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
            ui.label(heading(p_title, 18.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::primary(ui, format!("Применить отмеченные ({checked})"), !self.locked() && checked > 0).clicked() {
                    apply = true;
                }
                if theme::button(ui, "Ничего", true).clicked()
                    && let Some((_, l)) = &mut self.checklist
                {
                    l.iter_mut().for_each(|x| x.2 = false);
                }
                if theme::button(ui, "Все", true).clicked()
                    && let Some((_, l)) = &mut self.checklist
                {
                    let tweaks = &self.tweaks;
                    let sys = &self.sys;
                    l.iter_mut().for_each(|x| x.2 = tweaks.iter().find(|t| t.id == x.0).is_some_and(|t| t.unavailable(sys).is_none()));
                }
            });
        });
        let mut last = None;
        let items = self.checklist.as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
        let mut toggled = None;
        card(ui, |ui| {
            for (n, (id, choice, on)) in items.iter().enumerate() {
                let Some(t) = self.tweak(id) else { continue };
                if last != Some(t.section) {
                    ui.add_space(if last.is_some() { 8.0 } else { 0.0 });
                    ui.label(text(t.section.title(), 13.0, ACCENT));
                    last = Some(t.section);
                }
                let v = self.views.get(id);
                let st = v.map(|v| &v.status);
                let na = st.is_some_and(|s| s.state == State::Unavailable);
                let already = st.is_some_and(|s| s.state == State::Applied && (choice.is_none() || s.choice == *choice));
                ui.horizontal(|ui| {
                    let mut c = *on;
                    if ui.add_enabled(!na, egui::Checkbox::without_text(&mut c)).changed() {
                        toggled = Some(n);
                    }
                    ui.label(text(t.title, 14.0, if na { DIM } else { TEXT }));
                    if let Some(ch) = choice.and_then(|k| t.choice(k)) {
                        theme::chip(ui, ch.short, ACCENT);
                    }
                    if t.lowers_security {
                        theme::chip(ui, "снижает защиту", BAD);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (msg, color) = match st {
                            Some(s) if na => (s.text.clone(), DIM),
                            _ if already => ("уже применено".into(), OK),
                            Some(s) => (format!("сейчас: {}", s.text), DIM),
                            None => (String::new(), DIM),
                        };
                        ui.label(text(msg, 13.0, color));
                    });
                });
            }
        });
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
                body: "Сначала создаётся точка восстановления (если включена защита системы). Исходные значения каждого пункта сохраняются — любой можно вернуть в разделе «Вернуть как было».".into(),
                button: "Применить",
                list,
                profile: true,
            });
        }
    }

    fn list(&mut self, ui: &mut Ui, section: Section) {
        let q = self.search.trim().to_lowercase();
        // Поиск идёт по всем разделам: человек не обязан знать, где лежит пункт
        let hit = |t: &Tweak| [t.title, t.summary, t.details].iter().any(|s| s.to_lowercase().contains(&q));
        let list: Vec<Tweak> = self.tweaks.iter().filter(|t| if q.is_empty() { t.section == section } else { hit(t) }).cloned().collect();
        if q.is_empty() {
            ui.label(text(section.blurb(), 14.0, DIM));
        }
        if list.is_empty() {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| ui.label(text(format!("По запросу «{}» ничего нет", self.search.trim()), 15.0, DIM)));
        }
        for t in &list {
            self.tweak_card(ui, t);
        }
    }

    fn applied(&mut self, ui: &mut Ui) {
        let saved = self.saved();
        if saved.is_empty() {
            card(ui, |ui| {
                ui.label(heading("Пока ничего не менялось", 17.0));
                ui.label(text("Перед первым изменением каждого пункта программа сохраняет исходные значения: реестр, службы, задачи, загрузчик и файлы. Здесь появится список того, что можно вернуть.", 14.0, DIM));
            });
            return;
        }
        let locked = self.locked();
        ui.horizontal(|ui| {
            ui.label(text("Исходные значения сохранены до первого изменения каждого пункта.", 14.0, DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::button(ui, "Вернуть всё", !locked).clicked() {
                    self.confirm = Some(Confirm::RevertAll(saved.clone()));
                }
            });
        });
        let mut one = None;
        for id in &saved {
            let v = &self.views[id];
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(heading(self.title(id), 15.0));
                        ui.label(text(format!("{} · изменено {}", v.status.text, when(v.saved.as_deref())), 13.0, DIM));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::button(ui, "Вернуть", !locked).clicked() {
                            one = Some(*id);
                        }
                    });
                });
            });
        }
        if let Some(id) = one {
            self.start(Job::Revert(vec![id]));
        }
    }

    fn journal(&mut self, ui: &mut Ui) {
        let dir = self.data_dir.display().to_string();
        let mut open = false;
        let mut reload = false;
        ui.horizontal(|ui| {
            ui.label(text(format!("Журнал за сегодня. Все журналы и копии файлов: {dir}"), 13.5, DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                open = theme::icon_button(ui, icon::FOLDER, "Открыть папку", true).clicked();
                reload = theme::button(ui, "Обновить", true).clicked();
            });
        });
        if open {
            self.start(Job::Open(dir));
        }
        if reload {
            self.tools.journal = Some(tools::journal(&self.data_dir));
        }
        let lines = self.tools.journal.clone().unwrap_or_default();
        card(ui, |ui| {
            if lines.is_empty() {
                ui.label(text("Журнал пуст: сегодня ничего не менялось. В режиме просмотра журнал не ведётся.", 14.0, DIM));
            }
            for l in lines.iter().take(400) {
                let c = if l.contains("[ERR]") {
                    BAD
                } else if l.contains("[WARN]") {
                    WARN
                } else if l.contains("[OK]") {
                    OK
                } else if l.contains("[ACT]") {
                    DIM
                } else {
                    TEXT
                };
                ui.add(egui::Label::new(RichText::new(l).monospace().size(11.5).color(c)).wrap());
            }
        });
    }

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
        let frame = Frame::new().fill(if hovered && !open { CARD_HOVER } else { CARD }).corner_radius(12.0).stroke(Stroke::new(1.0, if open { ACCENT.gamma_multiply(0.5) } else { LINE }));
        frame.show(ui, |ui| {
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
            ui.ctx().data_mut(|d| d.insert_temp(hover_id, r.hovered()));
            if self.scroll_to == Some(t.id) {
                r.scroll_to_me(Some(Align::TOP));
            }
            toggle_open = r.clicked();
            let color = if usable { TEXT } else { DIM };
            let control = if t.is_tweak() {
                Rect::from_center_size(pos2(rect.right() - 62.0, rect.center().y), vec2(42.0, 24.0))
            } else {
                Rect::from_center_size(pos2(rect.right() - 86.0, rect.center().y), vec2(96.0, 30.0))
            };
            let status_color = match status.state {
                State::Applied => OK,
                State::Partial => WARN,
                _ => DIM,
            };
            let p = ui.painter();
            let label = p.text(pos2(control.left() - 14.0, rect.center().y), Align2::RIGHT_CENTER, &status.text, FontId::proportional(13.0), status_color);
            let clipped = p.with_clip_rect(rect.with_max_x(label.left() - 12.0));
            let glyph = match t.kind {
                Kind::Page(_) => Some(icon::OPEN),
                Kind::Action => Some(icon::PLAY),
                Kind::Tweak => None,
            };
            let x0 = rect.left() + 18.0;
            let tx = if let Some(g) = glyph {
                clipped.text(pos2(x0 + 6.0, rect.center().y), Align2::CENTER_CENTER, g, theme::icons(14.0), ACCENT);
                x0 + 26.0
            } else {
                x0
            };
            clipped.text(pos2(tx, rect.center().y - 11.0), Align2::LEFT_CENTER, t.title, theme::semibold(15.0), color);
            clipped.text(pos2(tx, rect.center().y + 12.0), Align2::LEFT_CENTER, t.summary, FontId::proportional(13.0), DIM);
            p.text(pos2(rect.right() - 16.0, rect.center().y), Align2::CENTER_CENTER, if open { icon::UP } else { icon::DOWN }, theme::icons(11.0), DIM);
            match t.kind {
                Kind::Tweak => {
                    let on = status.state == State::Applied;
                    if theme::switch(ui, control, ui.make_persistent_id((t.id, "switch")), on, status.state == State::Partial, enabled, t.title) {
                        job = Some(if on { Job::Revert(vec![t.id]) } else { Job::Apply(vec![(t.id, None)]) });
                    }
                }
                Kind::Page(tool) => {
                    if ui.put(control, egui::Button::new("Открыть")).clicked() {
                        nav = Some(Page::Tool(tool));
                    }
                }
                Kind::Action => {
                    let c = t.recommended_for(&self.sys);
                    let short = c.and_then(|k| t.choice(k)).map_or("Выполнить", |c| c.short);
                    let mut chars = short.chars();
                    let label: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
                    if ui.put(control, egui::Button::new(label)).clicked() && usable && !self.busy.is_some() {
                        if t.irreversible || t.lowers_security && c != Some("open") || self.read_only && !matches!(t.id, "tool.sound" | "sec.defender") {
                            ask = Some((t.id, c));
                        } else {
                            job = Some(Job::Apply(vec![(t.id, c)]));
                        }
                    }
                }
            }
            r.on_hover_cursor(CursorIcon::PointingHand);

            if open {
                Frame::new().inner_margin(Margin { left: 18, right: 18, top: 0, bottom: 16 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::Label::new(text(t.details, 14.0, TEXT)).wrap());
                    if let Some(n) = &v.note {
                        ui.add(egui::Label::new(text(n, 13.5, ACCENT)).wrap());
                    }
                    ui.horizontal_wrapped(|ui| {
                        if t.is_tweak() {
                            let (name, c) = match t.impact {
                                Impact::High => ("заметно в игре", OK),
                                Impact::Medium => ("среднее влияние", TEXT),
                                Impact::Low => ("небольшое влияние", DIM),
                            };
                            theme::chip(ui, name, c);
                        }
                        if t.reboot {
                            theme::chip(ui, "после перезагрузки", WARN);
                        }
                        if t.lowers_security {
                            theme::chip(ui, "снижает защиту", BAD);
                        }
                        if t.irreversible {
                            theme::chip(ui, "необратимо", BAD);
                        }
                    });
                    match t.kind {
                        Kind::Tweak => {
                            for c in &t.choices {
                                let current = status.choice == Some(c.key);
                                ui.horizontal(|ui| {
                                    let label = if current { text(c.label, 14.0, OK) } else { text(c.label, 14.0, TEXT) };
                                    if ui.add_enabled(enabled, egui::RadioButton::new(current, label)).clicked() && !current {
                                        job = Some(Job::Apply(vec![(t.id, Some(c.key))]));
                                    }
                                    if c.recommended {
                                        theme::chip(ui, "рекомендуется", OK);
                                    }
                                });
                            }
                        }
                        Kind::Action if t.choices.len() > 1 => {
                            ui.horizontal_wrapped(|ui| {
                                for c in t.choices.iter().filter(|c| c.available(&self.sys)) {
                                    if theme::button(ui, c.label, enabled).clicked() {
                                        if t.irreversible || t.lowers_security && c.key != "open" {
                                            ask = Some((t.id, Some(c.key)));
                                        } else {
                                            job = Some(Job::Apply(vec![(t.id, Some(c.key))]));
                                        }
                                    }
                                }
                            });
                        }
                        _ => {}
                    }
                    if !v.changes.is_empty() {
                        egui::CollapsingHeader::new(text(format!("Что меняется в реестре ({})", v.changes.len()), 13.0, DIM)).id_salt(t.id).show(ui, |ui| {
                            for c in &v.changes {
                                ui.label(RichText::new(c).monospace().size(11.5).color(DIM));
                            }
                        });
                    }
                    if v.can_revert && (v.saved.is_some() || t.is_tweak() && !matches!(status.state, State::Default | State::Unavailable)) {
                        let hint = if v.saved.is_some() { "Вернёт значения, которые были до первого изменения" } else { "Исходные значения не сохранялись: вернёт значения Windows" };
                        if ui.add_enabled(enabled, egui::Button::new("Вернуть как было")).on_hover_text(hint).clicked() {
                            job = Some(Job::Revert(vec![t.id]));
                        }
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
        if let Some((id, c)) = ask {
            let title = if self.read_only { "Нужны права администратора".to_string() } else { format!("{}?", t.title) };
            let label = c.and_then(|k| t.choice(k)).map_or(t.title, |ch| ch.label);
            let body = match () {
                () if self.read_only => "В режиме просмотра ничего не меняется. Перезапустите программу от имени администратора.".to_string(),
                () if c == Some("safeboot") || c == Some("normal") => format!("{label}. Компьютер перезагрузится через 5 секунд — сохраните открытые файлы."),
                () if t.irreversible => format!("{label}. Это нельзя отменить кнопкой «Вернуть как было»."),
                () => format!("{label}. Откроется окно скрипта автора LLC: дождитесь его завершения."),
            };
            self.confirm = Some(Confirm::Apply { title, body, button: if self.read_only { "Понятно" } else { "Выполнить" }, list: if self.read_only { vec![] } else { vec![(id, c)] }, profile: false });
        }
        if let Some(p) = nav {
            self.go(p);
        }
        if let Some(j) = job {
            self.start(j);
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(c) = &mut self.confirm else { return };
        let (title, body, button, ids): (String, String, &str, Vec<&'static str>) = match c {
            Confirm::Apply { title, body, button, list, .. } => (title.clone(), body.clone(), button, list.iter().map(|x| x.0).collect()),
            Confirm::RevertAll(ids) => ("Вернуть всё как было?".into(), "Будут восстановлены значения, сохранённые до изменений.".into(), "Вернуть всё", ids.clone()),
            Confirm::Tool { title, body, button, .. } => (title.clone(), body.clone(), button, vec![]),
        };
        let names: Vec<&str> = ids.iter().map(|id| self.tweaks.iter().find(|t| t.id == *id).map_or("", |t| t.title)).collect();
        let (mut yes, mut no) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(heading(&title, 18.0));
            ui.add(egui::Label::new(text(&body, 14.0, DIM)).wrap());
            if !names.is_empty() {
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for n in &names {
                        ui.label(text(format!("•  {n}"), 14.0, TEXT));
                    }
                });
            }
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                yes = theme::primary(ui, button, true).clicked();
                no = ui.add(egui::Button::new("Отмена").min_size(vec2(0.0, 36.0))).clicked();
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

    pub fn show(&mut self, ui: &mut Ui) {
        self.receive();
        if !self.idle() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        egui::Panel::left("side").exact_size(258.0).resizable(false).show_separator_line(false).frame(Frame::new().fill(SIDE).inner_margin(10)).show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default().frame(Frame::new().fill(BG).inner_margin(Margin { left: 26, right: 14, top: 18, bottom: 0 })).show(ui, |ui| {
            let (title, hint) = page_title(self.page);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(heading(title, 24.0));
                    if !hint.is_empty() {
                        ui.label(text(hint, 13.0, DIM));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(14.0);
                    if matches!(self.page, Page::Section(_)) {
                        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Поиск по всем пунктам").desired_width(220.0).margin(Margin::symmetric(12, 8)));
                        ui.label(RichText::new(icon::SEARCH).font(theme::icons(14.0)).color(DIM));
                    }
                    if let Some(b) = &self.busy {
                        ui.label(text(format!("{b}…"), 13.0, DIM));
                        ui.spinner();
                    }
                });
            });
            ui.add_space(10.0);
            let id = format!("{:?}{}", self.page, self.search);
            egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
                Frame::new().inner_margin(Margin { left: 0, right: 14, top: 0, bottom: 24 }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    self.banner(ui);
                    match self.page {
                        Page::Home => self.home(ui),
                        Page::Profiles => self.profiles_page(ui),
                        Page::Section(s) => self.list(ui, s),
                        Page::Diagnostics => self.diagnostics(ui),
                        Page::Tool(t) => self.tool_page(ui, t),
                        Page::Applied => self.applied(ui),
                        Page::Journal => self.journal(ui),
                    }
                });
            });
        });
        self.confirm_dialog(&ui.ctx().clone());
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
    (Tool::Play, icon::PLAY, "Запуск CS2"),
    (Tool::Services, icon::GEAR, "Службы Windows"),
    (Tool::Devices, icon::CHIP, "Прерывания и MSI"),
    (Tool::Interrupts, icon::SPEED, "Замер DPC и ISR"),
    (Tool::RemoveApps, icon::DELETE, "Удаление приложений"),
    (Tool::Downloads, icon::DOWNLOAD, "Скачивание программ"),
];

const TILES: [(Page, &str, &str, &str); 4] = [
    (Page::Tool(Tool::NetCheck), icon::WIFI, "Проверка интернета", "Где теряются пакеты"),
    (Page::Tool(Tool::Play), icon::PLAY, "Запуск CS2", "Сглаживание и отчёт матча"),
    (Page::Diagnostics, icon::HEALTH, "Диагностика", "Что мешает FPS"),
    (Page::Tool(Tool::Devices), icon::CHIP, "Прерывания и MSI", "Устройства по ядрам"),
];

fn section_icon(s: Section) -> &'static str {
    match s {
        Section::Game => icon::GAME,
        Section::System => icon::POWER,
        Section::Network => icon::GLOBE,
        Section::Security => icon::SHIELD,
        Section::Privacy => icon::LOCK,
        Section::Interface => icon::BRUSH,
        Section::Apps => icon::APPS,
    }
}

fn page_title(p: Page) -> (&'static str, &'static str) {
    match p {
        Page::Home => ("Главная", ""),
        Page::Profiles => ("Быстрая настройка", "Готовые наборы пунктов с галочками"),
        Page::Section(s) => (s.title(), "Нажмите на карточку, чтобы узнать подробности и выбрать вариант"),
        Page::Diagnostics => ("Диагностика", "Что уже настроено и что мешает. Ничего не меняет"),
        Page::Tool(t) => match t {
            Tool::NetCheck => ("Проверка интернета", "Потери и пинг до роутера, провайдера и серверов Valve. Ничего не меняет"),
            Tool::Play => ("Запуск CS2", "Проверка сети, сглаживание потерь, пауза фона и «чёрный ящик» матча"),
            Tool::Services => ("Службы Windows", "Отключайте только то, что тратит процессор или точно не нужно"),
            Tool::Devices => ("Прерывания устройств и MSI", "Привязка прерываний к ядрам и режим MSI. Действует после перезагрузки"),
            Tool::Interrupts => ("Замер DPC и ISR", "Сколько времени каждое ядро тратит на драйверы. Ничего не меняет"),
            Tool::RemoveApps => ("Удаление приложений", "Встроенные приложения, Edge и OneDrive. Необратимо"),
            Tool::Downloads => ("Скачивание программ", "Установщики в папку MyProgramsEXE рядом с программой"),
        },
        Page::Applied => ("Вернуть как было", ""),
        Page::Journal => ("Журнал действий", ""),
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

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new().fill(CARD).corner_radius(12.0).stroke(Stroke::new(1.0, LINE)).inner_margin(18).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// Плитка быстрого перехода на главной.
fn tile(ui: &mut Ui, glyph: &str, title: &str, sub: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 86.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, 12.0, if r.hovered() { CARD_HOVER } else { CARD });
    p.rect_stroke(rect, 12.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    p.text(rect.left_top() + vec2(18.0, 24.0), Align2::LEFT_CENTER, glyph, theme::icons(18.0), ACCENT);
    p.text(rect.left_top() + vec2(18.0, 50.0), Align2::LEFT_CENTER, title, theme::semibold(14.5), TEXT);
    p.text(rect.left_top() + vec2(18.0, 69.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.5), DIM);
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn strip(ui: &mut Ui, color: Color32, sign: &str, message: &str, add: impl FnOnce(&mut Ui)) {
    Frame::new().fill(color.gamma_multiply(0.12)).corner_radius(10.0).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(sign).font(theme::icons(15.0)).color(color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                add(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(text(message, 14.0, TEXT)).wrap()));
            });
        });
    });
}

pub fn options() -> eframe::NativeOptions {
    let size = 64;
    let icon = egui::IconData { rgba: crate::icon::rgba(size), width: size, height: size };
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kazuma Optimizer")
            .with_inner_size([1180.0, 790.0])
            .with_min_inner_size([960.0, 640.0])
            .with_icon(std::sync::Arc::new(icon)),
        centered: true,
        ..Default::default()
    }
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
