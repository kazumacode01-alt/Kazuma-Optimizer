//! Главная страница: сколько настроек включено, автозагрузка, состояние системы и разделы.

use super::*;

impl App {
    pub(super) fn home(&mut self, ui: &mut Ui) {
        let (done, total) = self.counts(None);
        let mut go = None;
        let mut open = None;

        // Баллы и постоянное напоминание об автозагрузке рядом с ними
        let width = ui.available_width();
        let side = if width > 820.0 { 330.0 } else { 0.0 };
        const HEIGHT: f32 = 172.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let main = if side > 0.0 { width - side - 10.0 } else { width };
            ui.allocate_ui_with_layout(vec2(main, HEIGHT), Layout::top_down(Align::Min), |ui| {
                ui.set_width(main);
                go = score_card(ui, done, total, HEIGHT);
            });
            if side > 0.0 {
                ui.allocate_ui_with_layout(vec2(side, HEIGHT), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(side);
                    self.autostart_card(ui, HEIGHT);
                });
            }
        });
        if side == 0.0 {
            self.autostart_card(ui, 0.0);
        }
        self.returned_apps(ui);
        self.lost_settings(ui);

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
        grid(ui, 3, sections.len(), 92.0, |ui, i| {
            let (s, d, t) = sections[i];
            if section_tile(ui, s, d, t) {
                go = Some(Page::Section(s));
            }
        });

        // Компьютер. Инструменты открываются из бокового меню
        ui.add_space(4.0);
        let facts = self.facts();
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

    /// Напоминание об автозагрузке: её настраивают вручную, и новые программы добавляют туда свои записи.
    fn autostart_card(&mut self, ui: &mut Ui, height: f32) {
        let Some(t) = self.tweak("tool.autoruns").cloned() else { return };
        let (state, note) = self.views.get(t.id).map_or(("Чтение…".to_string(), None), |v| (capitalize(&v.status.text), v.note.clone()));
        // Проверена и новых записей нет — спокойный цвет, иначе напоминание заметнее
        let color = if state.starts_with("Проверена") { OK } else if self.views.is_empty() { DIM } else { WARN };
        let missing = self.missing_app(&t).is_some();
        let mut open = false;
        theme::tinted(ui, color, |ui| {
            if height > 0.0 {
                ui.set_min_height(height - 38.0);
            }
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                theme::icon_disc(ui.painter(), rect.center(), 18.0, icon::STARTUP, color);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(heading("Автозагрузка программ", 15.5));
                    ui.label(text(state, 12.5, color));
                });
            });
            ui.add(egui::Label::new(text(note.unwrap_or_else(|| t.summary.into()), 12.5, DIM)).wrap());
            // Рядом с баллами кнопка прижата к низу карточки, под ними — идёт сразу за текстом
            let layout = if height > 0.0 { Layout::bottom_up(Align::Min) } else { Layout::top_down(Align::Min) };
            ui.with_layout(layout, |ui| {
                let label = if missing { "Скачать и открыть Autoruns" } else { "Открыть Autoruns" };
                open = theme::icon_button(ui, icon::OPEN, label, !self.locked()).on_hover_text(t.details).clicked();
            });
        });
        if open {
            self.ask_or_apply(&t, t.recommended());
        }
    }

    /// Настройки, которые программа применила, а обновление Windows или другая программа вернули.
    fn lost_settings(&mut self, ui: &mut Ui) {
        if self.lost.is_empty() {
            return;
        }
        let names: Vec<String> = self.lost.iter().map(|x| self.title(x.0).to_string()).collect();
        let (mut again, mut keep) = (false, false);
        theme::tinted(ui, WARN, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::WARNING).font(theme::icons(16.0)).color(WARN));
                ui.label(heading(format!("Настройки больше не действуют: {}", names.len()), 15.5));
            });
            ui.add(egui::Label::new(text("Их изменили вне программы: обновление Windows, установка драйвера или другая программа.", 12.5, DIM)).wrap());
            ui.add(egui::Label::new(text(names.join("; "), 13.5, TEXT)).wrap());
            ui.horizontal(|ui| {
                again = theme::primary(ui, "Применить снова", !self.locked()).clicked();
                keep = theme::button(ui, "Оставить", !self.locked()).on_hover_text("Программа больше не будет о них напоминать").clicked();
            });
        });
        if again {
            self.confirm = Some(Confirm::Tool {
                title: "Применить настройки снова?".into(),
                body: "Для каждой настройки выбран вариант, который действовал раньше.".into(),
                list: names,
                button: "Применить",
                job: Box::new(Some(Job::Apply(self.lost.clone()))),
            });
        }
        if keep {
            let ids = std::mem::take(&mut self.lost).into_iter().map(|x| x.0).collect();
            self.start(Job::KeepLost(ids));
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
}

struct StatusTile {
    glyph: &'static str,
    title: &'static str,
    state: String,
    color: Color32,
    sub: String,
    target: &'static str,
}

/// Карточка баллов на главной: сколько настроек включено. Возвращает страницу, если нажали кнопку.
fn score_card(ui: &mut Ui, done: usize, total: usize, height: f32) -> Option<Page> {
    let mut go = None;
    Frame::new().fill(CARD).corner_radius(16.0).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(20)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(height - 42.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(96.0, 96.0), Sense::hover());
            let part = if total == 0 { 0.0 } else { done as f32 / total as f32 };
            theme::ring(ui.painter(), rect.center(), 40.0, part, OK, 7.0);
            ui.painter().text(rect.center() - vec2(0.0, 7.0), Align2::CENTER_CENTER, format!("{done}"), theme::bold(24.0), TEXT);
            ui.painter().text(rect.center() + vec2(0.0, 15.0), Align2::CENTER_CENTER, format!("из {total}"), FontId::proportional(12.0), DIM);
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(heading(if done == total && total > 0 { "Все настройки включены" } else { "Настройка Windows под CS2" }, 20.0));
                let note = format!("Включено {done} из {total} настроек. Исходные значения сохраняются перед каждым изменением, их возвращает раздел «Вернуть как было».");
                ui.add(egui::Label::new(text(note, 13.0, DIM)).wrap());
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    if theme::primary_icon(ui, icon::BOLT, "Быстрая настройка", true).clicked() {
                        go = Some(Page::Setup);
                    }
                    if theme::icon_button(ui, icon::HEALTH, "Диагностика", true).clicked() {
                        go = Some(Page::Diagnostics);
                    }
                });
            });
        });
    });
    go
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
