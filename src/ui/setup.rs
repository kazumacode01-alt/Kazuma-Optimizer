//! Быстрая настройка «Максимум»: все переключатели каталога, отключение Защитника и служб, прерывания,
//! удаление приложений и загрузка программ. Применяется только отмеченное.

use super::theme::{self, ACCENT, BAD, DIM, FAINT, OK, TEXT, WARN, card, chip, heading, icon, pill, text};
use super::worker::{Job, Plan, PlanReport};
use super::{App, Page, ask, section_icon, separator, status_look};
use crate::catalog::{Section, State as Status, Tool, Tweak, profiles};
use crate::tools::apps::{Found, Presence};
use crate::tools::{devices, downloads, services};
use eframe::egui::{self, Align, CursorIcon, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use std::collections::HashSet;

/// Пункт каталога в списке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub id: &'static str,
    pub choice: Option<&'static str>,
    pub on: bool,
}

/// Вопросы перед запуском, по порядку.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Question {
    /// Защитник отключается только в безопасном режиме.
    SafeMode,
    /// Отмеченным пунктам нужны программы.
    Programs,
    RemoveApps,
    Start,
}

#[derive(Default)]
pub(super) struct State {
    rows: Vec<Row>,
    defender: bool,
    devices: bool,
    services: HashSet<String>,
    apps: HashSet<String>,
    downloads: HashSet<&'static str>,
    /// Человек менял отметки: новые сведения о Windows их больше не пересчитывают.
    touched: bool,
    /// Показывать и то, что уже применено.
    show_all: bool,
    expanded: HashSet<&'static str>,
    questions: Vec<Question>,
    report: Option<PlanReport>,
    /// Программы, нужные отмеченным пунктам, согласованы.
    programs: Vec<&'static str>,
}

/// Отмеченное для запуска: сколько чего.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Count {
    tweaks: usize,
    services: usize,
    devices: bool,
    apps: usize,
    downloads: usize,
    defender: bool,
}

impl Count {
    fn total(self) -> usize {
        self.tweaks + usize::from(self.services > 0) + usize::from(self.devices) + self.apps + self.downloads + usize::from(self.defender)
    }
}

impl App {
    /// Открытие страницы: сведения о службах, устройствах и приложениях читаются один раз.
    pub(super) fn open_setup(&mut self) {
        if let Some(job) = self.tools.enter(Tool::Services) {
            self.start(job);
        }
        if let Some(job) = self.tools.enter(Tool::Devices) {
            self.start(job);
        }
        if self.apps.scan.is_none() {
            self.scan_apps();
        }
        self.refresh_setup();
    }

    /// Страница со всеми пунктами и раскрытыми списками: для снимков интерфейса.
    pub fn show_whole_setup(&mut self) {
        self.go(Page::Setup);
        self.setup.show_all = true;
        self.setup.expanded = HashSet::from(["services", "devices", "apps", "downloads"]);
    }

    /// Пересчитывает отметки по состоянию Windows, пока человек их не трогал.
    pub(super) fn refresh_setup(&mut self) {
        if self.setup.touched || self.views.is_empty() {
            return;
        }
        self.setup.rows = profiles::maximum(&self.tweaks, &self.sys)
            .into_iter()
            .map(|it| {
                let st = self.views.get(it.id).map(|v| &v.status);
                let applied = st.filter(|s| s.state == Status::Applied);
                // Уже включённый вариант выбрал человек: на другой он сам не меняется
                let choice = applied.and_then(|s| s.choice).or(it.choice);
                Row { id: it.id, choice, on: it.fits && applied.is_none() && st.is_some_and(|s| s.state != Status::Unavailable) }
            })
            .collect();
        self.setup.defender = !self.health.defender_off;
        self.setup.services = self.services_to_disable();
        self.setup.devices = self.devices_to_spread();
    }

    fn services_to_disable(&self) -> HashSet<String> {
        self.tools.svc_rows.as_deref().map(|rows| services::to_disable(rows).iter().map(|r| r.name.clone()).collect()).unwrap_or_default()
    }

    /// Прерывания ещё не распределены. Ручная расстановка на автоматическую сама не меняется.
    fn devices_to_spread(&self) -> bool {
        self.tools.dev_list.as_deref().is_some_and(|d| !d.is_empty() && !devices::configured(d))
    }

    fn setup_count(&self) -> Count {
        let s = &self.setup;
        Count { tweaks: s.rows.iter().filter(|r| r.on).count(), services: s.services.len(), devices: s.devices, apps: s.apps.len(), downloads: s.downloads.len(), defender: s.defender }
    }

    /// Программы, без которых отмеченные пункты не работают.
    fn setup_programs(&self) -> Vec<(&'static str, &'static downloads::App)> {
        self.setup.rows.iter().filter(|r| r.on).filter_map(|r| Some((r.id, self.missing_app(self.tweak(r.id)?)?))).collect()
    }

    fn setup_questions(&self) -> Vec<Question> {
        let mut out = vec![];
        if self.setup.defender {
            out.push(Question::SafeMode);
        }
        if !self.setup_programs().is_empty() {
            out.push(Question::Programs);
        }
        if !self.setup.apps.is_empty() {
            out.push(Question::RemoveApps);
        }
        out.push(Question::Start);
        out
    }

    pub(super) fn setup_done(&mut self, report: PlanReport) {
        self.setup.report = Some(report);
        self.setup.touched = false;
        self.setup.apps.clear();
        self.setup.downloads.clear();
        self.refresh_setup();
    }

    // ----- Страница -----

    pub(super) fn setup_page(&mut self, ui: &mut Ui) {
        if self.sys.safe_mode {
            theme::empty(ui, icon::SAFE, "Безопасный режим", "Быстрая настройка работает при обычной загрузке Windows. Здесь доступна карточка «Защитник Windows».");
            return;
        }
        if self.views.is_empty() {
            theme::loading(ui, "Читаю состояние настроек…");
            return;
        }
        self.setup_report(ui);
        self.setup_header(ui);
        let sections: Vec<Section> = Section::ALL.into_iter().filter(|s| self.setup.show_all || self.setup_rows(*s).next().is_some() || *s == Section::Security && !self.health.defender_off).collect();
        for s in sections {
            self.setup_section(ui, s);
        }
        self.setup_services(ui);
        self.setup_devices(ui);
        self.setup_apps(ui);
        self.setup_downloads(ui);
    }

    /// Пункты раздела, которые видны при текущем отборе.
    fn setup_rows(&self, section: Section) -> impl Iterator<Item = (usize, &Row, &Tweak)> {
        self.setup.rows.iter().enumerate().filter_map(move |(i, r)| {
            let t = self.tweak(r.id).filter(|t| t.section == section)?;
            (self.setup.show_all || r.on || self.state(t) != Status::Applied).then_some((i, r, t))
        })
    }

    fn setup_header(&mut self, ui: &mut Ui) {
        let count = self.setup_count();
        let ready = count.total() > 0 && !self.locked();
        let (mut apply, mut reset, mut all, mut none) = (false, false, false, false);
        Frame::new().fill(theme::HERO).corner_radius(16.0).stroke(Stroke::new(1.0, theme::tint(ACCENT, 0.45))).inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                theme::icon_disc(ui.painter(), rect.center(), 22.0, icon::BOLT, ACCENT);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(heading("Максимум", 20.0));
                    let about = "Все настройки, отключение Защитника, обновлений и служб, прерывания, удаление приложений и загрузка программ. Отмечено то, что ещё не применено.";
                    ui.add(egui::Label::new(text(about, 13.0, DIM)).wrap());
                });
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let part = |ui: &mut Ui, n: usize, label: &str| {
                    chip(ui, &format!("{label}: {n}"), if n > 0 { ACCENT } else { FAINT });
                };
                part(ui, count.tweaks, "настроек");
                part(ui, count.services, "служб");
                part(ui, usize::from(count.devices), "прерывания");
                part(ui, count.apps, "удалить приложений");
                part(ui, count.downloads, "скачать программ");
                if count.defender {
                    chip(ui, "Защитник: через безопасный режим", WARN);
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                apply = theme::primary_icon(ui, icon::BOLT, &format!("Применить ({})", count.total()), ready).clicked();
                all = theme::button(ui, "Отметить всё", true).on_hover_text("Кроме удаления приложений и загрузок: их выбирают поштучно").clicked();
                none = theme::button(ui, "Снять всё", true).clicked();
                reset = self.setup.touched && theme::button(ui, "Как было", true).on_hover_text("Вернуть исходные отметки").clicked();
            });
        });
        let visible = self.setup.rows.iter().filter(|r| r.on || self.tweak(r.id).is_some_and(|t| self.state(t) != Status::Applied)).count();
        let tabs = [("К применению".to_string(), visible), ("Все настройки".to_string(), self.setup.rows.len())];
        if let Some(i) = theme::segmented(ui, &tabs, usize::from(self.setup.show_all)) {
            self.setup.show_all = i == 1;
        }
        if all || none {
            self.setup.touched = true;
            let usable: HashSet<&str> = self.tweaks.iter().filter(|t| all && !matches!(self.state(t), Status::Unavailable | Status::Applied)).map(|t| t.id).collect();
            for r in &mut self.setup.rows {
                r.on = usable.contains(r.id);
            }
            self.setup.defender = all && !self.health.defender_off;
            self.setup.devices = all && self.devices_to_spread();
            self.setup.services = if all { self.services_to_disable() } else { HashSet::new() };
            if none {
                self.setup.apps.clear();
                self.setup.downloads.clear();
            }
        }
        if reset {
            self.setup.touched = false;
            self.setup.apps.clear();
            self.setup.downloads.clear();
            self.refresh_setup();
        }
        if apply {
            self.setup.report = None;
            self.setup.programs.clear();
            self.setup.questions = self.setup_questions();
        }
    }

    fn setup_section(&mut self, ui: &mut Ui, section: Section) {
        let rows: Vec<(usize, Row, Tweak)> = self.setup_rows(section).map(|(i, r, t)| (i, *r, t.clone())).collect();
        let mut toggled: Vec<usize> = vec![];
        let mut chosen = None;
        let mut open = None;
        let mut defender = None;
        card(ui, |ui| {
            let on = rows.iter().filter(|x| x.1.on).count();
            ui.horizontal(|ui| {
                ui.label(RichText::new(section_icon(section)).font(theme::icons(14.0)).color(ACCENT));
                ui.label(heading(section.title(), 15.0));
                ui.label(text(format!("отмечено {on} из {}", rows.len()), 12.5, FAINT));
            });
            ui.add_space(2.0);
            if section == Section::Security {
                defender = self.defender_row(ui);
            }
            for (i, row, t) in &rows {
                let Some(view) = self.views.get(t.id) else { continue };
                let st = &view.status;
                let na = st.state == Status::Unavailable;
                let same = st.state == Status::Applied && (row.choice.is_none() || st.choice == row.choice);
                let line = ui.horizontal(|ui| {
                    let mut on = row.on;
                    if ui.add_enabled(!na, egui::Checkbox::without_text(&mut on)).changed() {
                        toggled.push(*i);
                    }
                    let label = ui.add(egui::Label::new(text(t.title, 13.5, if na { FAINT } else { TEXT })).sense(Sense::click()));
                    if label.on_hover_text(t.summary).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        open = Some(t.id);
                    }
                    if t.reboot && !same {
                        ui.label(RichText::new(icon::REBOOT).font(theme::icons(11.0)).color(FAINT)).on_hover_text("Действует после перезагрузки");
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (glyph, color) = status_look(st.state);
                        match () {
                            () if na => {
                                ui.label(text(&st.text, 12.5, FAINT));
                            }
                            () if same => {
                                pill(ui, glyph, "уже применено", OK);
                            }
                            () => {
                                ui.label(text(format!("сейчас: {}", st.text), 12.5, if st.state == Status::Partial { color } else { DIM }));
                            }
                        }
                        // Вариант, совпадающий с Windows, здесь не нужен: снятая отметка значит то же самое
                        let choices: Vec<_> = t.choices.iter().filter(|c| Some(c.key) != t.default_choice && c.available(&self.sys)).collect();
                        if choices.len() > 1 && !na {
                            let mut pick = row.choice;
                            let shown = row.choice.and_then(|k| t.choice(k)).map_or("", |c| c.short);
                            egui::ComboBox::from_id_salt(("setup", t.id)).width(150.0).selected_text(shown).show_ui(ui, |ui| {
                                for c in choices {
                                    ui.selectable_value(&mut pick, Some(c.key), c.label);
                                }
                            });
                            if pick != row.choice {
                                chosen = Some((*i, pick, st.choice));
                            }
                        }
                    });
                });
                let _ = line;
            }
        });
        if let Some(on) = defender {
            self.setup.touched = true;
            self.setup.defender = on;
        }
        for i in toggled {
            self.setup.touched = true;
            self.setup.rows[i].on ^= true;
        }
        if let Some((i, pick, current)) = chosen {
            self.setup.touched = true;
            // Другой вариант сразу отмечается, действующий — снимается
            self.setup.rows[i] = Row { choice: pick, on: pick != current, ..self.setup.rows[i] };
        }
        if let Some(id) = open {
            self.expand(id);
        }
    }

    /// Защитник — действие, а не переключатель, поэтому у него своя строка. Возвращает новую отметку.
    fn defender_row(&self, ui: &mut Ui) -> Option<bool> {
        let off = self.health.defender_off;
        if off && !self.setup.show_all {
            return None;
        }
        let mut changed = None;
        ui.horizontal(|ui| {
            let mut on = self.setup.defender;
            if ui.add_enabled(!off, egui::Checkbox::without_text(&mut on)).changed() {
                changed = Some(on);
            }
            ui.label(text("Защитник Windows: полностью отключить", 13.5, TEXT)).on_hover_text("Службы, драйверы, задачи и политики антивируса. Выполняется в безопасном режиме после остальных пунктов");
            if !off {
                chip(ui, "безопасный режим", WARN);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let state = self.health.panel("defender").map_or(String::new(), |p| p.state.to_lowercase());
                if off {
                    pill(ui, Some(icon::CHECK), "уже отключён", OK);
                } else {
                    ui.label(text(format!("сейчас: {state}"), 12.5, DIM));
                }
            });
        });
        changed
    }

    /// Заголовок блока со сворачиваемым списком. Возвращает `true`, если список раскрыт.
    fn setup_block(&mut self, ui: &mut Ui, id: &'static str, glyph: &str, title: &str, note: &str, page: Option<(Page, &str)>) -> bool {
        let open = self.setup.expanded.contains(id);
        let mut go = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(glyph).font(theme::icons(14.0)).color(ACCENT));
            ui.label(heading(title, 15.0));
            ui.label(text(note, 12.5, FAINT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_only(ui, if open { icon::UP } else { icon::DOWN }, if open { "Свернуть список" } else { "Показать список" }).clicked() && !self.setup.expanded.remove(id) {
                    self.setup.expanded.insert(id);
                }
                if let Some((p, label)) = page
                    && theme::link(ui, label).clicked()
                {
                    go = Some(p);
                }
            });
        });
        if let Some(p) = go {
            self.go(p);
        }
        open
    }

    fn setup_services(&mut self, ui: &mut Ui) {
        let Some(rows) = self.tools.svc_rows.clone() else { return };
        let list = services::to_disable(&rows);
        card(ui, |ui| {
            let chosen = self.setup.services.len();
            let note = if list.is_empty() { "рекомендованные уже отключены".to_string() } else { format!("отмечено {chosen} из {}", list.len()) };
            let open = self.setup_block(ui, "services", icon::GEAR, "Службы Windows", &note, Some((Page::Tool(Tool::Services), "Все службы")));
            if list.is_empty() {
                return;
            }
            let mut all = chosen > 0;
            let label = text("Отключить и остановить рекомендованные службы", 13.5, TEXT);
            if ui.checkbox(&mut all, label).on_hover_text("Телеметрия, Xbox, печать, общий доступ, VPN, виртуализация, биометрия и службы производителей. Нужные снимите в списке").changed() {
                self.setup.touched = true;
                self.setup.services = if all { list.iter().map(|r| r.name.clone()).collect() } else { HashSet::new() };
            }
            // Чем пользуются на этом компьютере: причины без повторов
            let mut used: Vec<&str> = services::kept(&rows).iter().filter_map(|r| r.used).collect();
            used.sort_unstable();
            used.dedup();
            if !used.is_empty() {
                ui.add(egui::Label::new(text(format!("Не отключаются, потому что используются: {}.", used.join(", ")), 12.5, DIM)).wrap());
            }
            if !open {
                return;
            }
            separator(ui);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.columns(2, |cols| {
                for (i, r) in list.iter().enumerate() {
                    let mut on = self.setup.services.contains(&r.name);
                    let hint = if r.description.is_empty() { r.name.clone() } else { format!("{}\n\n{}", r.name, r.description) };
                    if cols[i % 2].checkbox(&mut on, text(&r.display, 13.0, TEXT)).on_hover_text(hint).changed() {
                        self.setup.touched = true;
                        if on {
                            self.setup.services.insert(r.name.clone());
                        } else {
                            self.setup.services.remove(&r.name);
                        }
                    }
                }
            });
        });
    }

    fn setup_devices(&mut self, ui: &mut Ui) {
        let Some(list) = self.tools.dev_list.clone().filter(|l| !l.is_empty()) else { return };
        let done = devices::configured(&list);
        card(ui, |ui| {
            let note = if done { "уже распределены" } else { "распределены не все" };
            let open = self.setup_block(ui, "devices", icon::CHIP, "Прерывания и MSI", note, Some((Page::Tool(Tool::Devices), "Настроить вручную")));
            let mut on = self.setup.devices;
            let label = text("Распределить прерывания по ядрам и включить MSI", 13.5, TEXT);
            if ui.checkbox(&mut on, label).on_hover_text("Ядро 0 остаётся системному таймеру, видеокарта, USB, сеть и звук получают отдельные физические ядра").changed() {
                self.setup.touched = true;
                self.setup.devices = on;
            }
            if !open {
                return;
            }
            separator(ui);
            let plan = devices::auto_plan(&list, &self.tools.dev_threads);
            egui::Grid::new("setup_devices").num_columns(3).spacing(vec2(22.0, 6.0)).show(ui, |ui| {
                for d in &list {
                    let core = plan.iter().find(|c| c.key == d.key).map(|c| c.core);
                    let now = d.core.map_or_else(|| if d.custom_mask { "несколько ядер".into() } else { "все ядра".to_string() }, |c| format!("ядро {c}"));
                    let next = match core {
                        Some(Some(c)) => format!("ядро {c}, MSI"),
                        Some(None) => "MSI".into(),
                        None => "без изменений".into(),
                    };
                    ui.label(text(&d.name, 13.0, TEXT));
                    ui.label(text(format!("сейчас: {now}"), 12.5, DIM));
                    ui.label(text(next, 12.5, ACCENT));
                    ui.end_row();
                }
            });
        });
    }

    fn setup_apps(&mut self, ui: &mut Ui) {
        let list: Vec<Found> = self.apps.scan.as_ref().map(|s| s.apps.iter().filter(|a| a.removable()).cloned().collect()).unwrap_or_default();
        card(ui, |ui| {
            let note = match &self.apps.scan {
                None if self.apps.scanning => "идёт проверка…".to_string(),
                None => "список не получен".into(),
                Some(_) if list.is_empty() => "всё уже удалено".into(),
                Some(_) => format!("отмечено {} из {}", self.setup.apps.len(), list.len()),
            };
            let open = self.setup_block(ui, "apps", icon::DELETE, "Удаление приложений", &note, Some((Page::Tool(Tool::RemoveApps), "Состояние приложений")));
            if list.is_empty() {
                return;
            }
            ui.label(text("Ничего не отмечено заранее: выберите приложения сами. Перед удалением программа покажет список ещё раз.", 12.5, DIM));
            if !open {
                return;
            }
            separator(ui);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.columns(2, |cols| {
                for (i, a) in list.iter().enumerate() {
                    let mut on = self.setup.apps.contains(&a.id);
                    let ui = &mut cols[i % 2];
                    ui.horizontal(|ui| {
                        let hint = if a.traces.is_empty() { a.what.clone() } else { format!("{}\n{}", a.what, a.traces.join("\n")) };
                        if ui.checkbox(&mut on, text(&a.name, 13.0, TEXT)).on_hover_text(hint).changed() {
                            self.setup.touched = true;
                            if on {
                                self.setup.apps.insert(a.id.clone());
                            } else {
                                self.setup.apps.remove(&a.id);
                            }
                        }
                        if a.presence == Presence::Partial {
                            ui.label(text("осталось частично", 11.5, WARN));
                        }
                    });
                }
            });
        });
    }

    fn setup_downloads(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            let note = format!("отмечено {} из {}", self.setup.downloads.len(), downloads::APPS.len());
            if !self.setup_block(ui, "downloads", icon::DOWNLOAD, "Скачивание программ", &note, Some((Page::Tool(Tool::Downloads), "Папка и состояние"))) {
                return;
            }
            separator(ui);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.columns(2, |cols| {
                for (i, a) in downloads::APPS.iter().enumerate() {
                    let mut on = self.setup.downloads.contains(a.id);
                    let have = self.tools.have(a);
                    let ui = &mut cols[i % 2];
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut on, text(a.name, 13.0, TEXT)).on_hover_text(a.what).changed() {
                            self.setup.touched = true;
                            if on {
                                self.setup.downloads.insert(a.id);
                            } else {
                                self.setup.downloads.remove(a.id);
                            }
                        }
                        if have {
                            ui.label(text("скачано", 11.5, OK));
                        }
                    });
                }
            });
        });
    }

    // ----- Вопросы и запуск -----

    pub(super) fn setup_dialog(&mut self, ctx: &egui::Context) {
        let Some(q) = self.setup.questions.first().copied() else { return };
        let (title, body, list, buttons) = self.setup_question(q);
        if let Some(pressed) = ask(ctx, &title, &body, &list, buttons) {
            self.setup_answer(pressed);
        }
    }

    /// Заголовок, пояснение, список и кнопки вопроса. Последняя кнопка всегда отменяет запуск.
    fn setup_question(&self, q: Question) -> (String, String, Vec<String>, &'static [&'static str]) {
        let count = self.setup_count();
        match q {
            Question::SafeMode => (
                "Перезагрузиться в безопасный режим?".into(),
                "Защитник Windows отключается только в безопасном режиме. Сначала программа применит остальные пункты, затем компьютер перезагрузится в безопасный режим. Там программа сама отключит \
                 Защитник и вернёт обычную загрузку.\n\nЕсли вы входите по ПИН-коду, подготовьте пароль учётной записи: в безопасном режиме ПИН-код может не сработать."
                    .into(),
                vec![],
                &["Да, перезагрузиться", "Убрать пункт Защитника", "Отмена"],
            ),
            Question::Programs => (
                "Нужны программы".into(),
                "Без них не работают отмеченные пункты. Программы скачаются в папку MyProgramsEXE рядом с Kazuma Optimizer.".into(),
                self.setup_programs().iter().map(|(id, a)| format!("{} — для пункта «{}»", a.name, self.title(id))).collect(),
                &["Скачать", "Убрать эти пункты", "Отмена"],
            ),
            Question::RemoveApps => {
                let names = self.apps.scan.iter().flat_map(|s| &s.apps).filter(|a| self.setup.apps.contains(&a.id)).map(|a| a.name.clone()).collect();
                (format!("Удалить приложения ({})?", count.apps), "Вернуть их можно только повторной установкой.".into(), names, &["Удалить", "Не удалять", "Отмена"])
            }
            Question::Start => {
                let chosen = self.setup.rows.iter().filter(|r| r.on).map(|r| {
                    let choice = r.choice.and_then(|k| self.tweak(r.id)?.choice(k)).map(|c| format!(" — {}", c.short)).unwrap_or_default();
                    format!("{}{choice}", self.title(r.id))
                });
                let rest = [
                    (count.devices, "Прерывания и MSI — распределить по ядрам".to_string()),
                    (count.services > 0, format!("Службы Windows — отключить: {}", count.services)),
                    (count.apps > 0, format!("Удалить приложений: {}", count.apps)),
                    (count.downloads > 0, format!("Скачать программ: {}", count.downloads)),
                    (count.defender, "Защитник Windows — отключить в безопасном режиме".to_string()),
                ];
                (
                    "Применить «Максимум»?".into(),
                    "Перед началом программа запросит у Windows точку восстановления. Исходные значения сохранятся для каждого пункта отдельно. Закройте CS2: её файлы меняются только при закрытой игре.".into(),
                    chosen.chain(rest.into_iter().filter(|x| x.0).map(|x| x.1)).collect(),
                    &["Применить", "Отмена"],
                )
            }
        }
    }

    /// Ответ на первый вопрос в очереди: номер нажатой кнопки.
    fn setup_answer(&mut self, pressed: usize) {
        let Some(q) = self.setup.questions.first().copied() else { return };
        if pressed + 1 == self.setup_question(q).3.len() {
            self.setup.questions.clear();
            return;
        }
        match (q, pressed) {
            (Question::SafeMode, 1) => {
                self.setup.defender = false;
                self.setup.touched = true;
            }
            (Question::Programs, 0) => self.setup.programs = self.setup_programs().into_iter().map(|(_, a)| a.id).collect(),
            (Question::Programs, _) => {
                let drop: HashSet<&str> = self.setup_programs().into_iter().map(|(id, _)| id).collect();
                self.setup.touched = true;
                self.setup.rows.iter_mut().filter(|r| drop.contains(r.id)).for_each(|r| r.on = false);
            }
            (Question::RemoveApps, 1) => self.setup.apps.clear(),
            _ => {}
        }
        self.setup.questions.remove(0);
        if q == Question::Start {
            self.start(Job::Plan(Box::new(self.setup_plan())));
        } else if self.setup_count().total() == 0 {
            // Убрали последний пункт: запускать нечего
            self.setup.questions.clear();
        }
    }

    fn setup_plan(&self) -> Plan {
        let s = &self.setup;
        let mut downloads: Vec<&'static str> = downloads::APPS.iter().map(|a| a.id).filter(|id| s.downloads.contains(id) || s.programs.contains(id)).collect();
        downloads.dedup();
        Plan {
            tweaks: s.rows.iter().filter(|r| r.on).map(|r| (r.id, r.choice)).collect(),
            services: s.services.iter().cloned().collect(),
            devices: self.tools.dev_list.as_deref().filter(|_| s.devices).map(|l| devices::auto_plan(l, &self.tools.dev_threads)).unwrap_or_default(),
            apps: s.apps.iter().cloned().collect(),
            downloads,
            defender: s.defender,
        }
    }

    /// Итог запуска: ошибки, перезагрузка и то, что настраивается вручную.
    fn setup_report(&mut self, ui: &mut Ui) {
        let Some(r) = self.setup.report.clone() else { return };
        let (mut close, mut defender, mut open) = (false, false, None);
        let color = if r.errors.is_empty() { OK } else { WARN };
        theme::tinted(ui, color, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(if r.errors.is_empty() { icon::CHECK } else { icon::WARNING }).font(theme::icons(16.0)).color(color));
                let title = if r.errors.is_empty() { format!("Готово, выполнено: {}", r.done) } else { format!("Выполнено: {}, с ошибками: {}", r.done, r.errors.len()) };
                ui.label(heading(title, 16.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = theme::icon_only(ui, icon::CLOSE, "Скрыть").clicked());
            });
            for (name, why) in &r.errors {
                ui.horizontal_top(|ui| {
                    ui.label(text("•", 13.5, BAD));
                    ui.add(egui::Label::new(text(format!("{name}: {why}"), 13.0, TEXT)).wrap());
                });
            }
            if r.restarting {
                ui.label(text("Компьютер перезагружается в безопасный режим. После входа программа откроется сама и отключит Защитник.", 13.5, TEXT));
                return;
            }
            if r.defender_waits {
                ui.label(text("Защитник ещё не отключён: для этого нужна перезагрузка в безопасный режим.", 13.5, TEXT));
                defender = theme::icon_button(ui, icon::REBOOT, "Перезагрузиться в безопасный режим", !self.locked()).clicked();
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(text("Вручную остаются:", 13.0, DIM));
                for (id, label) in [("tool.autoruns", "Автозагрузка"), ("tool.sound", "Звук: лишние устройства")] {
                    if theme::link(ui, label).clicked() {
                        open = Some(id);
                    }
                }
            });
        });
        if close {
            self.setup.report = None;
        }
        if defender {
            self.start(Job::DefenderOff);
        }
        if let Some(id) = open {
            self.expand(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;
    use crate::engine::tests::Sandbox;
    use crate::health::DEFENDER_CORE;
    use crate::tools::apps::{Group, Scan};
    use std::time::{Duration, Instant};

    const SERVICES: &str = r"HKLM\SYSTEM\CurrentControlSet\Services";

    /// Окно программы в песочнице: кадры считаются, но никуда не выводятся.
    struct Window {
        ctx: egui::Context,
        app: App,
        _sandbox: Sandbox,
    }

    impl Window {
        fn open(seed: impl FnOnce(&mut Engine)) -> Self {
            let mut sb = Sandbox::new();
            seed(&mut sb.e);
            let engine = std::mem::replace(&mut sb.e, Sandbox::new().e_only());
            let ctx = egui::Context::default();
            let app = App::new(&ctx, engine);
            let mut w = Self { ctx, app, _sandbox: sb };
            w.wait(|a| a.idle() && a.probed());
            w
        }

        fn draw(&mut self, width: f32, height: f32) {
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height))), ..Default::default() };
            self.ctx.run_ui(raw, |ui| self.app.show(ui)).textures_delta.clear();
        }

        fn wait(&mut self, until: impl Fn(&App) -> bool) {
            let started = Instant::now();
            loop {
                self.draw(1240.0, 820.0);
                if until(&self.app) {
                    return;
                }
                assert!(started.elapsed() < Duration::from_secs(30), "рабочий поток молчит: {:?}", self.app.busy);
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn setup() -> Self {
            let mut w = Self::open(|e| {
                for name in DEFENDER_CORE.iter().map(|x| x.0).chain(["DiagTrack"]) {
                    e.set_reg(&format!(r"{SERVICES}\{name}"), "Start", 2).unwrap();
                }
            });
            w.app.go(Page::Setup);
            w.wait(App::idle);
            w
        }

        /// Отметить только эти пункты и нажать «Применить».
        fn press_apply(&mut self, ids: &[&str]) {
            let a = &mut self.app;
            a.setup.touched = true;
            a.setup.rows.iter_mut().for_each(|r| r.on = ids.contains(&r.id));
            a.setup.services.clear();
            a.setup.questions = a.setup_questions();
        }
    }

    fn found(id: &str, name: &str) -> Found {
        Found { id: id.into(), name: name.into(), what: "x".into(), group: Group::Tools, presence: Presence::Installed, traces: vec![], returned: false, keep: String::new() }
    }

    #[test]
    fn everything_not_applied_is_selected_except_apps_and_downloads() {
        let w = Window::setup();
        let a = &w.app;
        assert!(a.setup.defender && a.setup.services.contains("DiagTrack"));
        assert!(a.setup.apps.is_empty() && a.setup.downloads.is_empty(), "приложения и программы выбирает человек");
        for r in &a.setup.rows {
            let st = a.state(a.tweak(r.id).unwrap());
            let by_choice = crate::catalog::profiles::BY_CHOICE.contains(&r.id);
            assert_eq!(r.on, !by_choice && !matches!(st, Status::Unavailable | Status::Applied), "{}: {st:?}", r.id);
        }
        for id in ["sec.uac", "sec.updates", "power.plan"] {
            assert!(a.setup.rows.iter().any(|r| r.id == id && r.on), "{id}");
        }
    }

    /// Диск зашифрован: окно узнаёт об этом позже статусов и не отмечает отключение службы BitLocker.
    #[test]
    fn an_encrypted_disk_is_known_to_the_window() {
        let marked = |disk: &str| {
            let w = Window::open(|e| {
                e.fakes.insert("ps:Win32_EncryptableVolume".into(), format!(r#"{{"BitLocker":{disk}}}"#));
            });
            w.app.sys.probe.as_ref().and_then(|p| p.bit_locker).map(|_| w.app.setup.rows.iter().any(|r| r.id == "sec.bitlocker" && r.on))
        };
        assert_eq!((marked("0"), marked("1"), marked("3")), (Some(true), Some(false), Some(false)));
    }

    /// Без согласия на безопасный режим остаётся убрать пункт Защитника или отказаться от запуска.
    #[test]
    fn defender_needs_consent_to_safe_mode() {
        let mut w = Window::setup();
        w.press_apply(&["game.timer"]);
        let a = &mut w.app;
        assert_eq!(a.setup.questions, [Question::SafeMode, Question::Start]);
        a.setup_answer(2);
        assert!(a.setup.questions.is_empty() && a.setup.defender && a.busy.is_none(), "отмена ничего не запускает и не меняет");

        a.setup.questions = a.setup_questions();
        a.setup_answer(1);
        assert_eq!(a.setup.questions, [Question::Start]);
        let (.., list, _) = a.setup_question(Question::Start);
        assert_eq!(list, ["Системный таймер только на ядре 0"]);
        a.setup_answer(0);
        w.wait(|a| a.setup.report.is_some() && a.idle());
        let r = w.app.setup.report.clone().unwrap();
        assert!(r.errors.is_empty() && !r.restarting && !r.defender_waits && r.done == 1, "{r:?}");
        assert_eq!(w.app.state(w.app.tweak("game.timer").unwrap()), Status::Applied);
    }

    #[test]
    fn programs_and_apps_are_confirmed_separately() {
        let mut w = Window::setup();
        w.app.tweaks.iter_mut().find(|t| t.id == "game.timer").unwrap().app = Some("autoruns");
        w.app.apps.scan = Some(Scan { apps: vec![found("calculator", "Калькулятор")], ..Scan::default() });
        w.app.setup.apps.insert("calculator".into());
        w.press_apply(&["game.timer", "sec.uac"]);
        let a = &mut w.app;
        assert_eq!(a.setup.questions, [Question::SafeMode, Question::Programs, Question::RemoveApps, Question::Start]);
        a.setup_answer(0);
        assert!(a.setup_question(Question::Programs).2[0].starts_with("Autoruns"));
        a.setup_answer(0);
        assert_eq!(a.setup_question(Question::RemoveApps).2, ["Калькулятор"]);
        a.setup_answer(1);
        let plan = a.setup_plan();
        assert_eq!(plan.tweaks.iter().map(|x| x.0).collect::<Vec<_>>(), ["game.timer", "sec.uac"]);
        assert_eq!(plan.tweaks[1].1, Some("off"), "UAC отключается полностью");
        assert!(plan.downloads == ["autoruns"] && plan.apps.is_empty() && plan.defender);
        a.setup_answer(0);
        w.wait(|a| a.setup.report.is_some() && a.idle());
        let r = w.app.setup.report.clone().unwrap();
        assert!(r.errors.is_empty() && r.restarting, "{r:?}");
    }

    /// Программу скачивать не стали: пункт, которому она нужна, снимается, и запускать больше нечего.
    #[test]
    fn refusing_a_program_drops_the_item() {
        let mut w = Window::setup();
        w.app.tweaks.iter_mut().find(|t| t.id == "game.timer").unwrap().app = Some("autoruns");
        w.app.setup.defender = false;
        w.press_apply(&["game.timer"]);
        let a = &mut w.app;
        assert_eq!(a.setup.questions, [Question::Programs, Question::Start]);
        a.setup_answer(1);
        assert!(a.setup.questions.is_empty() && a.setup_count().total() == 0 && a.busy.is_none());
    }

    /// Все страницы рисуются и в маленьком окне безопасного режима.
    #[test]
    fn pages_draw_in_any_window_size() {
        use crate::tools::{frames::Frames, input::Polling, trace::{Driver, Work}};
        let mut w = Window::setup();
        w.app.lost = vec![("game.timer", None), ("game.hags", Some("on"))];
        let frames = |at: &str, fps| Frames { at: at.into(), fps, low1: fps / 2.0, low01: fps / 3.0, applied: vec!["game.hags=on".into(), format!("game.fps{fps}")], ..Frames::default() };
        w.app.tools.frames.receive(Ok(vec![frames("2026-12-21T10:00:00", 200.0), frames("2026-12-22T10:00:00", 210.0), frames("2026-12-22T11:00:00", 220.0)]));
        w.app.tools.frames.receive(Err("CS2 не запущена".into()));
        w.app.tools.drivers = Some(Ok(vec![Driver { file: "ndis.sys".into(), title: "Драйвер с очень длинным названием для проверки узкого окна".into(), dpc: Work { count: 5, total: 900.0, longest: 1500.0 }, ..Driver::default() }]));
        w.app.tools.cores = Some(vec![crate::tools::interrupts::Core { cpu: 0, busy: 3.0, dpc: 0.4, isr: 0.1, dpc_rate: 100.0, int_rate: 900.0 }]);
        w.app.tools.polling = Some(Some(Polling { name: "Мышь".into(), hz: 990.0, events: 4000 }));
        let sections = Section::ALL.into_iter().map(Page::Section);
        let tools = [Tool::NetCheck, Tool::Services, Tool::Devices, Tool::Interrupts, Tool::Frames, Tool::RemoveApps, Tool::Downloads].into_iter().map(Page::Tool);
        let pages = [Page::Home, Page::Security, Page::Setup, Page::Applied, Page::Journal].into_iter().chain(sections).chain(tools);
        for page in pages {
            w.app.go(page);
            w.wait(App::idle);
            for (width, height) in [(640.0, 480.0), (800.0, 600.0), (1024.0, 728.0), (1920.0, 1080.0)] {
                w.draw(width, height);
            }
        }
        w.app.show_whole_setup();
        w.wait(App::idle);
        for q in [Question::SafeMode, Question::Programs, Question::RemoveApps, Question::Start] {
            w.app.setup.questions = vec![q];
            w.draw(800.0, 600.0);
        }
    }
}
