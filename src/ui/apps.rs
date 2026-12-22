//! Страница «Удаление приложений»: состояние каждого приложения Windows и удаление отмеченных.

use super::theme::{self, ACCENT, DIM, FAINT, INFO, OFF, OK, TEXT, WARN, card, chip, heading, icon, mono, pill, text};
use super::worker::Job;
use super::{App, Confirm, Page, separator};
use crate::catalog::Tool;
use crate::tools::apps::{Found, Group, Presence, Scan};
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Ui, vec2};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct State {
    pub scan: Option<Scan>,
    pub scanning: bool,
    /// Windows не вернула список приложений.
    failed: bool,
    checked: HashSet<String>,
    filter: usize,
    search: String,
    /// Удалённые программой приложения, которые вернула Windows: ключ и название.
    pub returned: Vec<(String, String)>,
}

fn look(p: Presence) -> (&'static str, &'static str, Color32) {
    match p {
        Presence::Installed => (icon::APPS, "установлено", OK),
        Presence::Partial => (icon::WARNING, "осталось частично", WARN),
        Presence::Removed => (icon::CHECK, "удалено", OFF),
    }
}

impl App {
    pub(super) fn scan_apps(&mut self) {
        if !self.apps.scanning {
            self.apps.scanning = true;
            self.apps.failed = false;
            self.worker.scan_apps(self.sys.clone());
        }
    }

    pub(super) fn apps_scanned(&mut self, scan: Option<Scan>) {
        self.apps.scanning = false;
        self.apps.failed = scan.is_none();
        let Some(scan) = scan else { return };
        self.apps.returned = scan.returned().into_iter().map(|a| (a.id.clone(), a.name.clone())).collect();
        self.apps.checked.retain(|id| scan.apps.iter().any(|a| a.id == *id && a.removable()));
        self.apps.scan = Some(scan);
    }

    /// Предупреждение: обновление Windows вернуло удалённые приложения. На главной и на странице приложений.
    pub(super) fn returned_apps(&mut self, ui: &mut Ui) {
        if self.apps.returned.is_empty() {
            return;
        }
        let names: Vec<&str> = self.apps.returned.iter().map(|x| x.1.as_str()).collect();
        let on_page = self.page == Page::Tool(Tool::RemoveApps);
        let (mut mark, mut keep) = (false, false);
        theme::tinted(ui, WARN, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::WARNING).font(theme::icons(16.0)).color(WARN));
                ui.label(heading("Windows вернула удалённые приложения", 15.5));
            });
            ui.add(egui::Label::new(text(names.join(", "), 13.5, TEXT)).wrap());
            ui.horizontal(|ui| {
                mark = theme::primary(ui, if on_page { "Отметить для удаления" } else { "Проверить и удалить" }, !self.read_only).clicked();
                keep = theme::button(ui, "Оставить", !self.locked()).on_hover_text("Программа больше не будет о них напоминать").clicked();
            });
        });
        if mark {
            self.apps.checked.extend(self.apps.returned.iter().map(|x| x.0.clone()));
            self.apps.filter = 0;
            if !on_page {
                self.go(Page::Tool(Tool::RemoveApps));
            }
        }
        if keep {
            let ids = std::mem::take(&mut self.apps.returned).into_iter().map(|x| x.0).collect::<Vec<_>>();
            if let Some(s) = &mut self.apps.scan {
                s.apps.iter_mut().for_each(|a| a.returned = false);
            }
            self.start(Job::KeepApps(ids));
        }
    }

    pub(super) fn remove_apps(&mut self, ui: &mut Ui) {
        let Some(scan) = self.apps.scan.clone() else {
            if self.apps.failed {
                theme::empty(ui, icon::ERROR, "Список приложений не получен", "Windows не ответила на запрос о приложениях.");
                if theme::icon_button(ui, icon::SYNC, "Проверить ещё раз", true).clicked() {
                    self.scan_apps();
                }
            } else {
                theme::loading(ui, "Проверяю пакеты Microsoft Store, компоненты Windows, файлы, службы и реестр…");
            }
            return;
        };
        self.returned_apps(ui);
        self.apps_summary(ui, &scan);

        // Отбор и действия
        let count = |p| scan.count(p);
        let tabs = [
            ("Все".to_string(), scan.apps.len()),
            ("Установлено".to_string(), count(Presence::Installed)),
            ("Частично".to_string(), count(Presence::Partial)),
            ("Удалено".to_string(), count(Presence::Removed)),
        ];
        let mut remove = false;
        // В узком окне поиск и кнопки занимают вторую строку
        let narrow = ui.available_width() < 880.0;
        ui.horizontal(|ui| {
            if let Some(i) = theme::segmented(ui, &tabs, self.apps.filter) {
                self.apps.filter = i;
            }
            if !narrow {
                remove = self.apps_tools(ui);
            }
        });
        if narrow {
            ui.horizontal(|ui| remove = self.apps_tools(ui));
        }
        let wanted = match self.apps.filter {
            1 => Some(Presence::Installed),
            2 => Some(Presence::Partial),
            3 => Some(Presence::Removed),
            _ => None,
        };
        let q = self.apps.search.trim().to_lowercase();
        let hit = |a: &&Found| wanted.is_none_or(|p| a.presence == p) && (q.is_empty() || a.name.to_lowercase().contains(&q) || a.what.to_lowercase().contains(&q) || a.id.to_lowercase().contains(&q));
        let mut any = false;
        for g in Group::ALL {
            let list: Vec<&Found> = scan.apps.iter().filter(|a| a.group == g).filter(hit).collect();
            if !list.is_empty() {
                any = true;
                self.apps_group(ui, g, &list);
            }
        }
        if !any {
            theme::empty(ui, icon::FILTER, "Пусто", "В этом отборе нет приложений.");
        }
        if q.is_empty() && wanted.is_none() && !scan.system.is_empty() {
            card(ui, |ui| {
                let title = text(format!("Части самой Windows, которые она не даёт удалить: {}", scan.system.len()), 13.0, DIM);
                egui::CollapsingHeader::new(title).id_salt("system_packages").show(ui, |ui| {
                    ui.add(egui::Label::new(mono(scan.system.join("\n"), 11.5, FAINT)).wrap());
                });
            });
        }
        if remove {
            let chosen: Vec<&Found> = scan.apps.iter().filter(|a| self.apps.checked.contains(&a.id)).collect();
            self.confirm = Some(Confirm::Tool {
                title: format!("Удалить приложения ({})?", chosen.len()),
                body: "Вернуть их можно только повторной установкой. После удаления программа проверит результат.".into(),
                list: chosen.iter().map(|a| a.name.clone()).collect(),
                button: "Удалить",
                job: Box::new(Some(Job::RemoveApps(chosen.iter().map(|a| a.id.clone()).collect()))),
            });
        }
    }

    /// Поиск и кнопка удаления. `true` — кнопка нажата.
    fn apps_tools(&mut self, ui: &mut Ui) -> bool {
        theme::search(ui, "apps", &mut self.apps.search, "Поиск", 160.0);
        let mut remove = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let n = self.apps.checked.len();
            // Список на экране мог устареть: удаление доступно после проверки
            remove = theme::primary(ui, format!("Удалить отмеченные ({n})"), n > 0 && !self.locked() && !self.apps.scanning).clicked();
            if n > 0 && theme::link(ui, "Снять отметки").clicked() {
                self.apps.checked.clear();
            }
        });
        remove
    }

    /// Итог проверки и кнопка повтора.
    fn apps_summary(&mut self, ui: &mut Ui, scan: &Scan) {
        let partial = scan.count(Presence::Partial);
        let (color, glyph) = if partial > 0 { (WARN, icon::WARNING) } else { (OK, icon::CHECK) };
        let mut again = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                theme::icon_disc(ui.painter(), rect.center(), 20.0, glyph, color);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.set_max_width((ui.available_width() - 180.0).max(200.0));
                    let title = if partial > 0 { format!("Остались частично: {partial}") } else { "Частично удалённых приложений нет".into() };
                    ui.label(heading(title, 16.5));
                    let scope = match (scan.all_users, scan.components) {
                        (true, true) => "Проверены все учётные записи этого компьютера.",
                        (true, false) => "Проверены все учётные записи. Дополнительные компоненты Windows прочитать не удалось.",
                        _ => "Проверена только ваша учётная запись: для остальных и для дополнительных компонентов нужны права администратора.",
                    };
                    let found = format!("Установлено: {}, удалено: {}. {scope}", scan.count(Presence::Installed), scan.count(Presence::Removed));
                    ui.add(egui::Label::new(text(found, 12.5, DIM)).wrap());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.apps.scanning {
                        ui.label(text("Проверяю…", 12.5, DIM));
                        ui.spinner();
                    } else {
                        again = theme::icon_button(ui, icon::SYNC, "Проверить заново", self.busy.is_none()).clicked();
                    }
                });
            });
        });
        if again {
            self.scan_apps();
        }
    }

    fn apps_group(&mut self, ui: &mut Ui, group: Group, list: &[&Found]) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(heading(group.title(), 15.0));
                let n = |p: Presence| list.iter().filter(|a| a.presence == p).count();
                let parts: Vec<String> = [(n(Presence::Installed), "установлено"), (n(Presence::Partial), "частично"), (n(Presence::Removed), "удалено")].iter().filter(|x| x.0 > 0).map(|x| format!("{} {}", x.1, x.0)).collect();
                ui.label(text(parts.join(" · "), 12.5, FAINT));
            });
            for (i, a) in list.iter().enumerate() {
                if i > 0 {
                    separator(ui);
                }
                self.app_row(ui, a);
            }
        });
    }

    fn app_row(&mut self, ui: &mut Ui, a: &Found) {
        let (glyph, label, color) = look(a.presence);
        ui.horizontal(|ui| {
            // Отметка — только у того, что можно удалить
            let (rect, _) = ui.allocate_exact_size(vec2(26.0, 24.0), Sense::hover());
            if a.removable() {
                let mut on = self.apps.checked.contains(&a.id);
                // Отдельная область: размер флажка не сдвигает название
                let mut place = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                if place.add(egui::Checkbox::without_text(&mut on)).changed() {
                    if on {
                        self.apps.checked.insert(a.id.clone());
                    } else {
                        self.apps.checked.remove(&a.id);
                    }
                }
            } else {
                let sign = if a.presence == Presence::Removed { icon::CHECK } else { icon::LOCK };
                ui.painter().text(rect.left_center() + vec2(8.0, 0.0), egui::Align2::CENTER_CENTER, sign, theme::icons(11.0), FAINT);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.set_max_width((ui.available_width() - 190.0).max(200.0));
                ui.horizontal(|ui| {
                    ui.label(text(&a.name, 14.0, if a.presence == Presence::Removed { DIM } else { TEXT }));
                    if a.returned {
                        chip(ui, "вернулось", WARN);
                    }
                });
                ui.label(text(&a.what, 12.0, FAINT));
                if !a.keep.is_empty() && a.presence != Presence::Removed {
                    ui.add(egui::Label::new(text(format!("Не удаляется: {}.", a.keep), 12.0, INFO)).wrap());
                }
                if !a.traces.is_empty() {
                    let (prefix, c) = if a.presence == Presence::Partial { ("Найдено — ", WARN) } else { ("", FAINT) };
                    ui.add(egui::Label::new(text(format!("{prefix}{}", a.traces.join("; ")), 12.0, c)).wrap());
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                pill(ui, Some(glyph), label, if a.keep.is_empty() || a.presence == Presence::Removed { color } else { ACCENT }).on_hover_text(&a.id);
            });
        });
    }
}
