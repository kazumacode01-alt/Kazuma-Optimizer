//! Окно программы.

mod theme;
mod worker;

use crate::catalog::{self, Impact, Section, State, Tweak};
use crate::engine::{Engine, Mode};
use crate::sys::Sys;
use eframe::egui::{self, Align, Align2, Color32, CursorIcon, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use std::collections::HashMap;
use theme::{ACCENT, BAD, BG, CARD, CARD_HOVER, DIM, LINE, OK, SIDE, TEXT, WARN, heading, icon, text};
use worker::{Event, Job, View, Worker};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Section(Section),
    Applied,
}

enum Notice {
    Ok(String),
    Error(String),
}

pub struct App {
    worker: Worker,
    tweaks: Vec<Tweak>,
    views: HashMap<&'static str, View>,
    sys: Sys,
    read_only: bool,
    reboot: bool,
    busy: Option<&'static str>,
    notice: Option<Notice>,
    pub page: Page,
    /// Раскрытая карточка.
    pub open: Option<&'static str>,
    pub search: String,
    confirm: Option<Confirm>,
}

enum Confirm {
    Recommended(Vec<&'static str>),
    RevertAll(Vec<&'static str>),
}

impl App {
    pub fn new(ctx: &egui::Context, engine: Engine) -> Self {
        theme::install(ctx);
        let sys = Sys::read(&engine);
        let read_only = engine.mode() == Mode::ReadOnly;
        let wake = ctx.clone();
        let worker = Worker::start(engine, sys.clone(), move || wake.request_repaint());
        worker.send(Job::Refresh);
        Self {
            worker,
            tweaks: catalog::all(),
            views: HashMap::new(),
            sys,
            read_only,
            reboot: false,
            busy: Some("Чтение состояния"),
            notice: None,
            page: Page::Home,
            open: None,
            search: String::new(),
            confirm: None,
        }
    }

    /// Состояние прочитано и ничего не выполняется.
    pub fn idle(&self) -> bool {
        self.busy.is_none()
    }

    pub fn expand(&mut self, id: &str) {
        self.open = self.tweaks.iter().find(|t| t.id == id).map(|t| t.id);
    }

    fn receive(&mut self) {
        while let Ok(e) = self.worker.events.try_recv() {
            match e {
                Event::Progress(title) => self.busy = Some(title),
                Event::Views { views, reboot } => {
                    self.views = views;
                    self.reboot = reboot;
                    self.busy = None;
                }
                Event::Done { errors, .. } if !errors.is_empty() => {
                    let lines: Vec<_> = errors.iter().map(|(t, e)| format!("{t}: {e}")).collect();
                    self.notice = Some(Notice::Error(lines.join("\n")));
                }
                Event::Done { ok, reverted, .. } => {
                    let what = if reverted { "Возвращено как было" } else { "Применено" };
                    self.notice = Some(Notice::Ok(if ok == 1 { what.into() } else { format!("{what}: {ok}") }));
                }
            }
        }
    }

    fn start(&mut self, job: Job) {
        self.notice = None;
        self.busy = Some("Подготовка");
        self.worker.send(job);
    }

    fn state(&self, t: &Tweak) -> State {
        self.views.get(t.id).map_or(State::Unavailable, |v| v.status.state)
    }

    fn counts(&self, section: Option<Section>) -> (usize, usize) {
        let list = self.tweaks.iter().filter(|t| section.is_none_or(|s| t.section == s));
        let states: Vec<_> = list.map(|t| self.state(t)).filter(|s| *s != State::Unavailable).collect();
        (states.iter().filter(|s| **s == State::Applied).count(), states.len())
    }

    /// Что ещё стоит включить: без пунктов, которые снижают защиту или советуются не всем.
    fn todo(&self) -> Vec<&'static str> {
        const BY_CHOICE: [&str; 1] = ["game.nvidia.pstate"];
        let skip = |t: &Tweak| t.lowers_security || BY_CHOICE.contains(&t.id) || (self.sys.dual_ccd_x3d() && t.id == "game.gamebar");
        self.tweaks.iter().filter(|t| matches!(self.state(t), State::Default | State::Partial) && !skip(t)).map(|t| t.id).collect()
    }

    fn saved(&self) -> Vec<&'static str> {
        self.tweaks.iter().filter(|t| self.views.get(t.id).is_some_and(|v| v.saved.is_some())).map(|t| t.id).collect()
    }

    fn title(&self, id: &str) -> &'static str {
        self.tweaks.iter().find(|t| t.id == id).map_or("", |t| t.title)
    }

    // ----- Части окна -----

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(heading("Kazuma", 22.0).color(ACCENT));
                ui.label(text(format!("Optimizer {}", env!("CARGO_PKG_VERSION")), 12.5, DIM));
            });
        });
        ui.add_space(18.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        let mut go = None;
        if theme::nav(ui, icon::HOME, "Главная", "", self.page == Page::Home) {
            go = Some(Page::Home);
        }
        for s in Section::ALL {
            let (done, total) = self.counts(Some(s));
            if theme::nav(ui, icon::GAME, s.title(), &format!("{done}/{total}"), self.page == Page::Section(s)) {
                go = Some(Page::Section(s));
            }
        }
        let saved = self.saved().len();
        if theme::nav(ui, icon::UNDO, "Вернуть как было", &saved.to_string(), self.page == Page::Applied) {
            go = Some(Page::Applied);
        }
        if let Some(p) = go {
            self.page = p;
            self.search.clear();
        }
    }

    fn banner(&mut self, ui: &mut Ui) {
        if self.read_only {
            strip(ui, WARN, icon::WARNING, "Режим просмотра: чтобы менять настройки, запустите программу от имени администратора.", |_| {});
        }
        if self.reboot {
            let mut now = false;
            strip(ui, ACCENT, icon::REBOOT, "Часть изменений начнёт действовать после перезагрузки.", |ui| {
                now = ui.button("Перезагрузить").clicked();
            });
            if now {
                self.start(Job::Reboot);
            }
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
    }

    fn home(&mut self, ui: &mut Ui) {
        let (done, total) = self.counts(None);
        let todo = self.todo();
        let locked = self.read_only || self.busy.is_some();
        let mut ask = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let head = if todo.is_empty() { "Всё рекомендованное включено" } else { "Настройка под CS2" };
                    ui.label(heading(head, 20.0));
                    ui.label(text(format!("Включено {done} из {total} пунктов. Любой можно вернуть как было."), 14.0, DIM));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !todo.is_empty() {
                        ask = theme::primary(ui, format!("Включить рекомендуемое ({})", todo.len()), !locked).clicked();
                    }
                });
            });
            ui.add_space(6.0);
            theme::progress(ui, if total == 0 { 0.0 } else { done as f32 / total as f32 });
        });
        if ask {
            self.confirm = Some(Confirm::Recommended(todo.clone()));
        }

        ui.add_space(6.0);
        ui.label(heading("Этот компьютер", 16.0));
        let s = &self.sys;
        let gpu = s.gpus.iter().map(|g| format!("{}, драйвер {}", g.name, g.driver)).collect::<Vec<_>>().join("\n");
        let speed = s.ram.first().map(|m| format!(", {} МТ/с", m.configured)).unwrap_or_default();
        let facts = [
            ("Windows", format!("{} {}, сборка {}.{}", s.os_name, s.release, s.build, s.revision)),
            ("Процессор", format!("{}, потоков: {}", s.cpu, s.threads)),
            ("Видеокарта", if gpu.is_empty() { "не найдена".into() } else { gpu }),
            ("Память", format!("{} ГБ{speed}", s.ram_gb)),
            ("CS2", if s.cs2.is_some() { "установлена".into() } else { "не найдена в библиотеках Steam".into() }),
        ];
        card(ui, |ui| {
            egui::Grid::new("facts").num_columns(2).spacing(vec2(28.0, 10.0)).show(ui, |ui| {
                for (k, v) in &facts {
                    ui.label(text(*k, 14.0, DIM));
                    ui.label(text(v, 14.0, TEXT));
                    ui.end_row();
                }
            });
        });

        if !todo.is_empty() {
            ui.add_space(6.0);
            ui.label(heading("Можно включить", 16.0));
            let list: Vec<Tweak> = self.tweaks.iter().filter(|t| todo.contains(&t.id)).cloned().collect();
            for t in &list {
                self.tweak_card(ui, t);
            }
        }
    }

    fn list(&mut self, ui: &mut Ui, section: Section) {
        let q = self.search.trim().to_lowercase();
        // Поиск идёт по всем разделам: человек не обязан знать, где лежит пункт
        let hit = |t: &Tweak| [t.title, t.summary, t.details].iter().any(|s| s.to_lowercase().contains(&q));
        let list: Vec<Tweak> = self.tweaks.iter().filter(|t| if q.is_empty() { t.section == section } else { hit(t) }).cloned().collect();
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
            ui.label(text("Пока ничего не менялось: возвращать нечего.", 15.0, DIM));
            return;
        }
        let locked = self.read_only || self.busy.is_some();
        ui.horizontal(|ui| {
            ui.label(text("Перед первым изменением каждого пункта программа сохраняет исходные значения.", 14.0, DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!locked, egui::Button::new("Вернуть всё")).clicked() {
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
                        if ui.add_enabled(!locked, egui::Button::new("Вернуть")).clicked() {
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

    fn tweak_card(&mut self, ui: &mut Ui, t: &Tweak) {
        let Some(v) = self.views.get(t.id) else { return };
        let status = &v.status;
        let usable = status.state != State::Unavailable;
        let enabled = usable && !self.read_only && self.busy.is_none();
        let open = self.open == Some(t.id);
        let mut job = None;
        let mut toggle_open = false;

        let hovered = ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::unique((t.id, "hover")))).unwrap_or(false);
        let frame = Frame::new().fill(if hovered && !open { CARD_HOVER } else { CARD }).corner_radius(12.0).stroke(Stroke::new(1.0, if open { ACCENT.gamma_multiply(0.5) } else { LINE }));
        frame.show(ui, |ui| {
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::click());
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique((t.id, "hover")), r.hovered()));
            toggle_open = r.clicked();
            let color = if usable { TEXT } else { DIM };
            let toggle = Rect::from_center_size(pos2(rect.right() - 58.0, rect.center().y), vec2(42.0, 24.0));
            let status_color = match status.state {
                State::Applied => OK,
                State::Partial => WARN,
                _ => DIM,
            };
            let p = ui.painter();
            let label = p.text(pos2(toggle.left() - 14.0, rect.center().y), Align2::RIGHT_CENTER, &status.text, FontId::proportional(13.0), status_color);
            let clipped = p.with_clip_rect(rect.with_max_x(label.left() - 12.0));
            clipped.text(pos2(rect.left() + 18.0, rect.center().y - 11.0), Align2::LEFT_CENTER, t.title, theme::semibold(15.0), color);
            clipped.text(pos2(rect.left() + 18.0, rect.center().y + 12.0), Align2::LEFT_CENTER, t.summary, FontId::proportional(13.0), DIM);
            p.text(pos2(rect.right() - 18.0, rect.center().y), Align2::CENTER_CENTER, if open { icon::UP } else { icon::DOWN }, theme::icons(11.0), DIM);
            let on = status.state == State::Applied;
            if theme::switch(ui, toggle, ui.scope_id().with((t.id, "switch")), on, status.state == State::Partial, enabled, t.title) {
                job = Some(if on { Job::Revert(vec![t.id]) } else { Job::Apply(vec![(t.id, None)]) });
            }
            r.on_hover_cursor(CursorIcon::PointingHand);

            if open {
                Frame::new().inner_margin(Margin { left: 18, right: 18, top: 0, bottom: 16 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(text(t.details, 14.0, TEXT));
                    if let Some(n) = &v.note {
                        ui.label(text(n, 13.0, ACCENT));
                    }
                    ui.horizontal_wrapped(|ui| {
                        let (name, c) = match t.impact {
                            Impact::High => ("заметно в игре", OK),
                            Impact::Medium => ("среднее влияние", TEXT),
                            Impact::Low => ("небольшое влияние", DIM),
                        };
                        theme::chip(ui, name, c);
                        if t.reboot {
                            theme::chip(ui, "после перезагрузки", WARN);
                        }
                        if t.lowers_security {
                            theme::chip(ui, "снижает защиту", BAD);
                        }
                    });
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
                    if !v.changes.is_empty() {
                        egui::CollapsingHeader::new(text(format!("Что меняется в реестре ({})", v.changes.len()), 13.0, DIM)).id_salt(t.id).show(ui, |ui| {
                            for c in &v.changes {
                                ui.label(RichText::new(c).monospace().size(11.5).color(DIM));
                            }
                        });
                    }
                    if v.can_revert && (v.saved.is_some() || status.state != State::Default) {
                        let hint = if v.saved.is_some() { "Вернёт значения, которые были до первого изменения" } else { "Исходные значения не сохранялись: вернёт значения Windows" };
                        if ui.add_enabled(enabled, egui::Button::new("Вернуть как было")).on_hover_text(hint).clicked() {
                            job = Some(Job::Revert(vec![t.id]));
                        }
                    }
                });
            }
        });
        if toggle_open && job.is_none() {
            self.open = if open { None } else { Some(t.id) };
        }
        if let Some(j) = job {
            self.start(j);
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.confirm else { return };
        let (title, body, button, ids) = match c {
            Confirm::Recommended(ids) => ("Включить рекомендуемое?", "Исходные значения сохранятся, каждый пункт можно вернуть отдельно.", "Включить", ids),
            Confirm::RevertAll(ids) => ("Вернуть всё как было?", "Будут восстановлены значения, сохранённые до изменений.", "Вернуть всё", ids),
        };
        let (mut yes, mut no) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(heading(title, 18.0));
            ui.label(text(body, 14.0, DIM));
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for id in ids {
                    ui.label(text(format!("•  {}", self.title(id)), 14.0, TEXT));
                }
            });
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                yes = theme::primary(ui, button, true).clicked();
                no = ui.add(egui::Button::new("Отмена").min_size(vec2(0.0, 36.0))).clicked();
            });
        });
        if yes {
            let job = match c {
                Confirm::Recommended(ids) => Job::Apply(ids.iter().map(|id| (*id, None)).collect()),
                Confirm::RevertAll(ids) => Job::Revert(ids.clone()),
            };
            self.confirm = None;
            self.start(job);
        } else if no || modal.should_close() {
            self.confirm = None;
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.receive();
        egui::Panel::left("side").exact_size(250.0).resizable(false).show_separator_line(false).frame(Frame::new().fill(SIDE).inner_margin(12)).show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default().frame(Frame::new().fill(BG).inner_margin(Margin { left: 26, right: 14, top: 20, bottom: 0 })).show(ui, |ui| {
            let (title, hint) = match self.page {
                Page::Home => ("Главная", ""),
                Page::Section(s) => (s.title(), "Нажмите на карточку, чтобы узнать подробности"),
                Page::Applied => ("Вернуть как было", ""),
            };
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
                    if let Some(b) = self.busy {
                        ui.label(text(format!("{b}…"), 13.0, DIM));
                        ui.spinner();
                    }
                });
            });
            ui.add_space(10.0);
            let id = format!("{}{}", title, self.search);
            egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
                Frame::new().inner_margin(Margin { left: 0, right: 14, top: 0, bottom: 24 }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    self.banner(ui);
                    match self.page {
                        Page::Home => self.home(ui),
                        Page::Section(s) => self.list(ui, s),
                        Page::Applied => self.applied(ui),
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
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Kazuma Optimizer").with_inner_size([1120.0, 760.0]).with_min_inner_size([900.0, 600.0]),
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
