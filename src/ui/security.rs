//! Страница «Защита и обновления»: подробный статус Защитника, Центра обновления, драйверов,
//! брандмауэра и SmartScreen. Сами режимы меняются в карточках раздела «Система и обновления».

use super::theme::{self, CARD, CARD_HOVER, DIM, FAINT, LINE, RAISED, SIDE, TEXT, WARN, chip, heading, icon, text, tint};
use super::worker::Job;
use super::{App, tone_color};
use crate::health::{Fact, Panel, Tone};
use eframe::egui::{self, Align, Align2, CursorIcon, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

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

        for p in &panels {
            self.panel(ui, p);
        }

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
            Some(PanelAction::Open(target)) => self.start(Job::Open(target.into())),
            Some(PanelAction::Card(id)) => self.expand(id),
            None => {}
        }
    }

    /// Под шапкой панели: когда пункт менялся и ссылка на его карточку. Режимы меняются только в карточке.
    fn panel_actions(&self, ui: &mut Ui, p: &Panel) -> Option<PanelAction> {
        let mut out = None;
        let id = p.tweak?;
        let view = self.views.get(id)?;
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
            if theme::link(ui, "Карточка настройки").clicked() {
                out = Some(PanelAction::Card(id));
            }
            if let Some(s) = &view.saved {
                ui.label(text(format!("изменено {}", super::when(Some(&s.at))), 12.0, FAINT));
            }
            if p.id == "firewall" && theme::link(ui, "Брандмауэр в «Безопасности Windows»").clicked() {
                out = Some(PanelAction::Open("windowsdefender://network/"));
            }
        });
        out
    }
}

enum PanelAction {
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
