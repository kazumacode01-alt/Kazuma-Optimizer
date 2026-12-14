//! Страница «Защита и обновления»: подробный статус Защитника, Центра обновления, драйверов,
//! брандмауэра и SmartScreen, действия и смена режимов.

use super::theme::{self, ACCENT, CARD, CARD_HOVER, DIM, FAINT, LINE, RAISED, SIDE, TEXT, WARN, chip, heading, icon, text, tint};
use super::worker::Job;
use super::{App, Page, separator, status_pill, tone_color};
use crate::catalog::State;
use crate::health::{Fact, Panel, Tone};
use eframe::egui::{self, Align, Align2, CursorIcon, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

/// Панель страницы для пункта каталога.
pub fn panel_for(id: &str) -> Option<&'static str> {
    match id {
        "sec.defender" => Some("defender"),
        "sec.updates" => Some("updates"),
        "sec.drivers" => Some("drivers"),
        "sec.smartscreen" => Some("smartscreen"),
        _ => None,
    }
}

/// Короткое название для плиток сводки.
fn short_title(id: &str) -> &'static str {
    match id {
        "defender" => "Защитник",
        "updates" => "Центр обновления",
        "drivers" => "Драйверы через ЦО",
        "firewall" => "Брандмауэр",
        _ => "SmartScreen",
    }
}

pub fn panel_icon(id: &str) -> &'static str {
    match id {
        "defender" => icon::SHIELD,
        "updates" => icon::SYNC,
        "drivers" => icon::DRIVER,
        "firewall" => icon::FIREWALL,
        _ => icon::EYE,
    }
}

/// Карточка действий безопасного режима: к ней прокручивается страница после перезагрузки.
pub const SAFE_CARD: &str = "safemode";

/// Остальные карточки раздела в одном списке под панелями.
const OTHER: [&str; 5] = ["sec.vbs", "sec.uac", "sec.spectre", "sec.bitlocker", "sec.defender.excl"];

impl App {
    pub(super) fn security(&mut self, ui: &mut Ui) {
        let panels = self.health.panels.clone();
        if panels.is_empty() {
            theme::loading(ui, "Читаю состояние служб, политик и отчёт Защитника…");
            return;
        }
        let mut focus = None;

        // Сводка: пять плиток в ряд
        let n = panels.len();
        let gap = 10.0;
        let cols = if ui.available_width() > 860.0 { n } else { 3 };
        let w = (ui.available_width() - gap * (cols - 1) as f32) / cols as f32;
        for row in panels.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for p in row {
                    if summary_tile(ui, p, w) {
                        focus = Some(p.id);
                    }
                }
            });
        }

        if self.sys.safe_mode {
            self.safe_mode_card(ui);
        }

        for p in &panels {
            self.panel(ui, p);
        }

        // Остальные пункты раздела
        theme::section(ui, "Другие параметры защиты", "Режимы Windows, которые настраиваются в разделе «Система и обновления»");
        let mut open = None;
        theme::card(ui, |ui| {
            let mut first = true;
            for id in OTHER {
                let (Some(t), Some(v)) = (self.tweak(id), self.views.get(id)) else { continue };
                if !first {
                    separator(ui);
                }
                first = false;
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(text(t.title, 14.0, TEXT));
                            status_pill(ui, &v.status);
                        });
                        let note = v.note.clone().unwrap_or_else(|| t.summary.to_string());
                        ui.add(egui::Label::new(text(note, 12.5, FAINT)).wrap());
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::link(ui, "Открыть").clicked() {
                            open = Some(t.id);
                        }
                    });
                });
            }
        });

        // Обновление и отчёт
        let mut refresh = false;
        let mut copy = false;
        ui.horizontal(|ui| {
            refresh = theme::icon_button(ui, icon::SYNC, "Обновить сведения", self.busy.is_none() && !self.probing).on_hover_text("F5").clicked();
            copy = theme::icon_button(ui, icon::COPY, "Скопировать отчёт", true).clicked();
            let src = if self.probing {
                "Отчёт PowerShell обновляется…"
            } else if self.health.live {
                "Реестр и службы — на этот момент, отчёт Microsoft Defender и задачи — из последнего опроса"
            } else {
                "Отчёт PowerShell ещё не получен: показаны реестр и службы"
            };
            ui.label(text(src, 12.0, FAINT));
        });
        if refresh {
            self.start(Job::Probe);
        }
        if copy {
            ui.ctx().copy_text(self.health.text());
            self.notify(super::Notice::Ok("Отчёт скопирован в буфер обмена".into()), ui.input(|i| i.time));
        }
        if let Some(id) = focus {
            self.folded.remove(id);
            self.scroll_to = Some(id);
        }
        if let Some(id) = open
            && let Some(t) = self.tweak(id)
        {
            self.page = Page::Section(t.section);
            self.open = Some(id);
            self.scroll_to = Some(id);
        }
    }

    /// Безопасный режим: всё, что нужно сделать, — на одной карточке.
    fn safe_mode_card(&mut self, ui: &mut Ui) {
        let Some(t) = self.tweak("sec.defender").cloned() else { return };
        let state = self.health.panel("defender").map(|p| (p.state.clone(), p.tone));
        let mut ask = None;
        let card = theme::tinted(ui, WARN, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                theme::icon_disc(ui.painter(), rect.center(), 20.0, icon::SAFE, WARN);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(heading("Защитник Windows в безопасном режиме", 17.0));
                    if let Some((s, tone)) = &state {
                        ui.horizontal(|ui| {
                            ui.label(text("При следующей обычной загрузке:", 13.0, DIM));
                            theme::pill(ui, None, s, tone_color(*tone));
                        });
                    }
                });
            });
            ui.add_space(4.0);
            for (n, step) in [
                "Отключите или включите Защитник. Скрипт LLC откроется в отдельном окне и изменит службы, драйверы, задачи, политики и брандмауэр.",
                "Дождитесь завершения скрипта и закройте его окно.",
                "Вернитесь к обычной загрузке: компьютер перезагрузится через 5 секунд.",
            ]
            .iter()
            .enumerate()
            {
                ui.horizontal_top(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 10.0, tint(ACCENT, 0.18));
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, (n + 1).to_string(), theme::semibold(12.0), ACCENT);
                    ui.add(egui::Label::new(text(*step, 13.5, TEXT)).wrap());
                });
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let enabled = !self.locked();
                if theme::primary_icon(ui, icon::SHIELD, "Отключить Защитник", enabled).clicked() {
                    ask = Some("disable");
                }
                if theme::icon_button(ui, icon::SHIELD_OK, "Включить Защитник", enabled).clicked() {
                    ask = Some("enable");
                }
                if theme::icon_button(ui, icon::REBOOT, "Вернуться к обычной загрузке", enabled).clicked() {
                    ask = Some("normal");
                }
            });
            ui.min_rect()
        });
        if self.scroll_to == Some(SAFE_CARD) {
            ui.scroll_to_rect(card, Some(Align::TOP));
            self.scroll_to = None;
        }
        if let Some(c) = ask {
            self.ask_or_apply(&t, Some(c));
        }
    }

    fn panel(&mut self, ui: &mut Ui, p: &Panel) {
        let folded = self.folded.contains(p.id);
        let color = tone_color(p.tone);
        let mut toggle = false;
        let mut action: Option<PanelAction> = None;
        let frame = Frame::new().fill(CARD).corner_radius(16.0).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(20));
        let r = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Шапка
            let head = ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                theme::icon_disc(ui.painter(), rect.center(), 22.0, panel_icon(p.id), color);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.horizontal(|ui| {
                        ui.label(heading(p.title, 17.0));
                        theme::pill(ui, Some(tone_glyph(p.tone)), &p.state, color);
                    });
                    ui.add(egui::Label::new(text(&p.summary, 13.5, DIM)).wrap());
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if theme::icon_only(ui, if folded { icon::DOWN } else { icon::UP }, if folded { "Подробнее" } else { "Свернуть" }).clicked() {
                        toggle = true;
                    }
                });
            });
            if head.response.interact(Sense::click()).clicked() {
                toggle = true;
            }
            if !p.badges.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(52.0);
                    for (b, tone) in &p.badges {
                        chip(ui, b, tone_color(*tone));
                    }
                });
            }
            action = self.panel_actions(ui, p);
            if folded {
                return;
            }
            for g in &p.groups {
                ui.add_space(6.0);
                ui.label(RichText::new(g.title.to_uppercase()).font(theme::semibold(11.0)).color(FAINT));
                if g.facts.is_empty() && g.note.is_empty() {
                    continue;
                }
                if !g.facts.is_empty() {
                    Frame::new().fill(SIDE).corner_radius(12.0).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::symmetric(4, 4)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, f) in g.facts.iter().enumerate() {
                            fact_row(ui, f, i % 2 == 1);
                        }
                    });
                }
                if !g.note.is_empty() {
                    ui.horizontal_top(|ui| {
                        ui.label(RichText::new(icon::INFO).font(theme::icons(11.0)).color(FAINT));
                        ui.add(egui::Label::new(text(&g.note, 12.5, FAINT)).wrap());
                    });
                }
            }
        });
        if self.scroll_to == Some(p.id) {
            r.response.scroll_to_me(Some(Align::TOP));
            self.scroll_to = None;
        }
        if toggle {
            if folded {
                self.folded.remove(p.id);
            } else {
                self.folded.insert(p.id);
            }
        }
        match action {
            Some(PanelAction::Ask(id, choice)) => {
                if let Some(t) = self.tweak(id).cloned() {
                    self.ask_or_apply(&t, choice);
                }
            }
            Some(PanelAction::Apply(id, choice)) => self.start(Job::Apply(vec![(id, choice)])),
            Some(PanelAction::Revert(id)) => self.start(Job::Revert(vec![id])),
            Some(PanelAction::Open(target)) => self.start(Job::Open(target.into())),
            Some(PanelAction::Card(id)) => {
                if let Some(t) = self.tweak(id) {
                    let section = t.section;
                    self.page = Page::Section(section);
                    self.open = Some(id);
                    self.scroll_to = Some(id);
                }
            }
            None => {}
        }
    }

    /// Кнопки под шапкой панели: режимы и действия карточки каталога.
    fn panel_actions(&self, ui: &mut Ui, p: &Panel) -> Option<PanelAction> {
        let enabled = !self.locked();
        let mut out = None;
        let id = p.tweak?;
        let view = self.views.get(id)?;
        let t = self.tweak(id)?;
        if view.status.state == State::Unavailable {
            return None;
        }
        ui.add_space(2.0);
        if let Some(n) = &view.note
            && p.id == "updates"
        {
            ui.horizontal_top(|ui| {
                ui.add_space(52.0);
                ui.label(RichText::new(icon::INFO).font(theme::icons(12.0)).color(WARN));
                ui.add(egui::Label::new(text(n, 13.0, WARN)).wrap());
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_space(52.0);
            match p.id {
                "defender" if !self.sys.safe_mode => {
                    if theme::primary_icon(ui, icon::REBOOT, "Перезагрузиться в безопасный режим", enabled).on_hover_text("Отключение и включение Защитника работают только в безопасном режиме").clicked() {
                        out = Some(PanelAction::Ask(id, Some("safeboot")));
                    }
                    if theme::icon_button(ui, icon::OPEN, "Открыть «Безопасность Windows»", true).clicked() {
                        out = Some(PanelAction::Ask(id, Some("open")));
                    }
                }
                "defender" => {
                    for (key, glyph, label) in [("disable", icon::SHIELD, "Отключить Защитник"), ("enable", icon::SHIELD_OK, "Включить Защитник"), ("normal", icon::REBOOT, "Вернуться к обычной загрузке")] {
                        if theme::icon_button(ui, glyph, label, enabled).clicked() {
                            out = Some(PanelAction::Ask(id, Some(key)));
                        }
                    }
                }
                "updates" => {
                    for c in &t.choices {
                        let current = view.status.choice == Some(c.key);
                        let r = if current { theme::primary_icon(ui, icon::CHECK, c.label, false) } else { theme::button(ui, c.label, enabled) };
                        if r.clicked() && !current {
                            out = Some(PanelAction::Apply(id, Some(c.key)));
                        }
                    }
                }
                _ => {
                    let on = view.status.state == State::Applied;
                    let label = match p.id {
                        "drivers" => "Отключить автоустановку драйверов",
                        "smartscreen" => "Отключить SmartScreen для скачанных файлов",
                        _ => t.title,
                    };
                    if !on && theme::button(ui, label, enabled).clicked() {
                        out = Some(PanelAction::Ask(id, t.recommended()));
                    }
                }
            }
            let can = view.can_revert && (view.saved.is_some() || t.is_tweak() && !matches!(view.status.state, State::Default | State::Unavailable));
            if can && theme::icon_button(ui, icon::UNDO, "Вернуть как было", enabled).clicked() {
                out = Some(PanelAction::Revert(id));
            }
            if let Some(s) = &view.saved {
                ui.label(text(format!("изменено {}", super::when(Some(&s.at))), 12.0, FAINT));
            }
            if theme::link(ui, "Карточка настройки").clicked() {
                out = Some(PanelAction::Card(id));
            }
        });
        if p.id == "firewall" {
            ui.horizontal(|ui| {
                ui.add_space(52.0);
                if theme::icon_button(ui, icon::OPEN, "Брандмауэр в «Безопасности Windows»", true).clicked() {
                    out = Some(PanelAction::Open("windowsdefender://network/"));
                }
            });
        }
        out
    }
}

enum PanelAction {
    /// Действие с подтверждением (Защитник, безопасный режим).
    Ask(&'static str, Option<&'static str>),
    Apply(&'static str, Option<&'static str>),
    Revert(&'static str),
    Open(&'static str),
    Card(&'static str),
}

fn tone_glyph(t: Tone) -> &'static str {
    match t {
        Tone::Good => icon::CHECK,
        Tone::Off => icon::DOT,
        Tone::Warn => icon::WARNING,
        Tone::Bad => icon::ERROR,
        Tone::Unknown => icon::INFO,
    }
}

/// Строка таблицы: точка тона, название и источник, значение справа.
fn fact_row(ui: &mut Ui, f: &Fact, odd: bool) {
    let color = tone_color(f.tone);
    // Значение справа, длинное — с переносом в пределах своей колонки; строка растёт по высоте
    let width = ui.available_width();
    let value_w = (width * 0.45).max(140.0);
    let galley = ui.painter().layout(f.value.clone(), theme::semibold(13.0), color, value_w);
    let h = (if f.hint.is_empty() { 34.0f32 } else { 44.0 }).max(galley.size().y + 16.0);
    let (rect, r) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let p = ui.painter();
    if r.hovered() {
        p.rect_filled(rect, 8.0, CARD_HOVER);
    } else if odd {
        p.rect_filled(rect, 8.0, tint(RAISED, 0.35));
    }
    p.circle_filled(pos2(rect.left() + 16.0, rect.center().y), 4.0, color);
    let vy = rect.center().y - galley.size().y / 2.0;
    p.galley(pos2(rect.right() - 14.0 - galley.size().x, vy), galley.clone(), color);
    let label_right = rect.right() - 28.0 - galley.size().x;
    let clip = p.with_clip_rect(Rect::from_min_max(rect.min, pos2(label_right, rect.max.y)));
    if f.hint.is_empty() {
        clip.text(pos2(rect.left() + 32.0, rect.center().y), Align2::LEFT_CENTER, &f.label, FontId::proportional(13.5), TEXT);
    } else {
        clip.text(pos2(rect.left() + 32.0, rect.center().y - 8.0), Align2::LEFT_CENTER, &f.label, FontId::proportional(13.5), TEXT);
        clip.text(pos2(rect.left() + 32.0, rect.center().y + 10.0), Align2::LEFT_CENTER, &f.hint, FontId::monospace(11.0), FAINT);
    }
    if !f.hint.is_empty() {
        r.on_hover_text(format!("{}: {}\n{}", f.label, f.value, f.hint));
    }
}

/// Плитка сводки вверху страницы.
fn summary_tile(ui: &mut Ui, p: &Panel, w: f32) -> bool {
    let color = tone_color(p.tone);
    let (rect, r) = ui.allocate_exact_size(vec2(w, 86.0), Sense::click());
    let painter = ui.painter();
    painter.rect_filled(rect, 14.0, if r.hovered() { CARD_HOVER } else { CARD });
    painter.rect_stroke(rect, 14.0, Stroke::new(1.0, if r.hovered() { tint(color, 0.55) } else { LINE }), egui::StrokeKind::Inside);
    painter.rect_filled(Rect::from_min_size(rect.left_top() + vec2(14.0, 0.0), vec2(rect.width() - 28.0, 3.0)), 1.5, color);
    theme::icon_disc(painter, rect.left_top() + vec2(28.0, 32.0), 14.0, panel_icon(p.id), color);
    let clip = painter.with_clip_rect(rect.shrink(4.0));
    clip.text(rect.left_top() + vec2(50.0, 32.0), Align2::LEFT_CENTER, short_title(p.id), FontId::proportional(12.5), DIM);
    clip.text(rect.left_top() + vec2(16.0, 62.0), Align2::LEFT_CENTER, &p.state, theme::semibold(15.0), color);
    r.on_hover_text(&p.summary).on_hover_cursor(CursorIcon::PointingHand).clicked()
}
