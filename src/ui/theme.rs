//! Цвета, шрифты и мелкие элементы интерфейса.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Rect, Response, RichText,
    Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(15, 17, 22);
pub const SIDE: Color32 = Color32::from_rgb(20, 23, 30);
pub const CARD: Color32 = Color32::from_rgb(26, 30, 39);
pub const CARD_HOVER: Color32 = Color32::from_rgb(31, 36, 47);
pub const LINE: Color32 = Color32::from_rgb(43, 49, 63);
pub const TEXT: Color32 = Color32::from_rgb(232, 235, 242);
pub const DIM: Color32 = Color32::from_rgb(154, 162, 180);
pub const ACCENT: Color32 = Color32::from_rgb(255, 138, 61);
pub const OK: Color32 = Color32::from_rgb(84, 199, 133);
pub const WARN: Color32 = Color32::from_rgb(240, 190, 80);
pub const BAD: Color32 = Color32::from_rgb(240, 105, 105);
pub const INFO: Color32 = Color32::from_rgb(110, 165, 255);

/// Значки из системного шрифта Windows (Segoe Fluent Icons или MDL2 Assets).
pub mod icon {
    pub const HOME: &str = "\u{E80F}";
    pub const GAME: &str = "\u{E7FC}";
    pub const UNDO: &str = "\u{E7A7}";
    pub const SEARCH: &str = "\u{E721}";
    pub const DOWN: &str = "\u{E70D}";
    pub const UP: &str = "\u{E70E}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const CHECK: &str = "\u{E73E}";
    pub const REBOOT: &str = "\u{E777}";
    pub const BOLT: &str = "\u{E945}";
    pub const POWER: &str = "\u{E7E8}";
    pub const GLOBE: &str = "\u{E774}";
    pub const SHIELD: &str = "\u{EA18}";
    pub const LOCK: &str = "\u{E72E}";
    pub const BRUSH: &str = "\u{E771}";
    pub const APPS: &str = "\u{E71D}";
    pub const HEALTH: &str = "\u{E95E}";
    pub const WIFI: &str = "\u{E701}";
    pub const PLAY: &str = "\u{E768}";
    pub const GEAR: &str = "\u{E713}";
    pub const CHIP: &str = "\u{E964}";
    pub const SPEED: &str = "\u{EC4A}";
    pub const DELETE: &str = "\u{E74D}";
    pub const DOWNLOAD: &str = "\u{E896}";
    pub const HISTORY: &str = "\u{E81C}";
    pub const COPY: &str = "\u{E8C8}";
    pub const FOLDER: &str = "\u{E838}";
    pub const INFO: &str = "\u{E946}";
    pub const ERROR: &str = "\u{EA39}";
    pub const OPEN: &str = "\u{E8A7}";
    pub const BACK: &str = "\u{E72B}";
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn text(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s).size(size).color(color)
}

pub fn heading(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).font(semibold(size)).color(TEXT)
}

pub fn install(ctx: &egui::Context) {
    let fonts_dir = crate::engine::system_root().join("Fonts");
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let sets: [(FontFamily, &[&str]); 3] = [
        (FontFamily::Proportional, &["segoeui.ttf"]),
        (FontFamily::Name("semibold".into()), &["seguisb.ttf", "segoeui.ttf"]),
        (FontFamily::Name("icons".into()), &["SegoeIcons.ttf", "segmdl2.ttf"]),
    ];
    for (family, files) in sets {
        // Если шрифта нет (урезанная сборка Windows), остаётся встроенный
        let mut names = vec![];
        for f in files {
            if let Ok(data) = std::fs::read(fonts_dir.join(f)) {
                fonts.font_data.insert((*f).into(), Arc::new(FontData::from_owned(data)));
                names.push((*f).to_string());
            }
        }
        names.extend(fallback.iter().cloned());
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(14.0, 7.0);
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.extreme_bg_color = CARD;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
        v.window_corner_radius = CornerRadius::same(14);
        v.window_stroke = Stroke::new(1.0, LINE);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
            w.corner_radius = CornerRadius::same(8);
            w.expansion = 0.0;
        }
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(42, 48, 62);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(52, 60, 77);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(60, 69, 89);
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.active.bg_stroke = Stroke::NONE;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    });
}

/// Обычная кнопка той же высоты, что и главная.
pub fn button(ui: &mut Ui, label: impl Into<String>, enabled: bool) -> Response {
    ui.add_enabled(enabled, egui::Button::new(RichText::new(label).size(14.0)).min_size(vec2(0.0, 34.0)))
}

/// Кнопка со значком слева.
pub fn icon_button(ui: &mut Ui, glyph: &str, label: &str, enabled: bool) -> Response {
    let text = egui::text::LayoutJob::default();
    let mut job = text;
    job.append(glyph, 0.0, egui::TextFormat { font_id: icons(13.0), color: TEXT, valign: egui::Align::Center, ..Default::default() });
    job.append(&format!("  {label}"), 0.0, egui::TextFormat { font_id: FontId::proportional(14.0), color: TEXT, valign: egui::Align::Center, ..Default::default() });
    ui.add_enabled(enabled, egui::Button::new(job).min_size(vec2(0.0, 34.0)))
}

/// Подзаголовок в боковом меню.
pub fn caption(ui: &mut Ui, label: &str) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(RichText::new(label.to_uppercase()).size(11.0).color(DIM.gamma_multiply(0.8)));
    });
    ui.add_space(2.0);
}

/// Полоса значения: доля от максимума и цвет.
pub fn bar(ui: &mut Ui, part: f32, color: Color32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 8.0), Sense::hover());
    ui.painter().rect_filled(rect, 4.0, LINE);
    let w = (rect.width() * part.clamp(0.0, 1.0)).max(if part > 0.0 { 3.0 } else { 0.0 });
    ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(w, rect.height())), 4.0, color);
}

/// Главная кнопка экрана.
pub fn primary(ui: &mut Ui, label: impl Into<String>, enabled: bool) -> Response {
    let text = RichText::new(label).font(semibold(14.0)).color(Color32::from_rgb(30, 16, 6));
    ui.add_enabled(enabled, egui::Button::new(text).fill(ACCENT).min_size(vec2(0.0, 36.0)))
}

/// Переключатель. Возвращает `true` при нажатии.
pub fn switch(ui: &Ui, rect: Rect, id: egui::Id, on: bool, partial: bool, enabled: bool, label: &str) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let r = ui.interact(rect, id, sense);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, on, label));
    let t = ui.ctx().animate_bool(id, on);
    let off = if r.hovered() && enabled { Color32::from_rgb(70, 79, 99) } else { Color32::from_rgb(56, 64, 81) };
    let fill = if partial { WARN.gamma_multiply(0.75) } else { off.lerp_to_gamma(OK, t) };
    let fill = if enabled { fill } else { fill.gamma_multiply(0.45) };
    let radius = rect.height() / 2.0;
    ui.painter().rect_filled(rect, radius, fill);
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
    }
    let x = egui::lerp(rect.left() + radius..=rect.right() - radius, if partial { 0.5 } else { t });
    ui.painter().circle_filled(pos2(x, rect.center().y), radius - 3.0, Color32::WHITE.gamma_multiply(if enabled { 1.0 } else { 0.5 }));
    if enabled {
        r.clone().on_hover_cursor(CursorIcon::PointingHand);
    }
    r.clicked()
}

/// Небольшая метка: «нужна перезагрузка», «снижает защиту».
pub fn chip(ui: &mut Ui, label: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(label.into(), FontId::proportional(12.0), color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(16.0, 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 9.0, color.gamma_multiply(0.14));
    ui.painter().galley(rect.min + vec2(8.0, 3.0), galley, color);
}

/// Полоса «сколько сделано».
pub fn progress(ui: &mut Ui, part: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
    ui.painter().rect_filled(rect, 4.0, LINE);
    let done = Rect::from_min_size(rect.min, vec2(rect.width() * part.clamp(0.0, 1.0), rect.height()));
    if part > 0.0 {
        ui.painter().rect_filled(done, 4.0, OK);
    }
}

/// Пункт бокового меню.
pub fn nav(ui: &mut Ui, icon: &str, label: &str, count: &str, selected: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label));
    let p = ui.painter();
    if selected || r.hovered() || r.has_focus() {
        p.rect_filled(rect, 9.0, if selected { CARD_HOVER } else { CARD });
    }
    let color = if selected { TEXT } else { DIM };
    let y = rect.center().y;
    if selected {
        p.rect_filled(Rect::from_min_size(pos2(rect.left(), rect.top() + 9.0), vec2(3.0, rect.height() - 18.0)), 2.0, ACCENT);
    }
    p.text(pos2(rect.left() + 22.0, y), Align2::CENTER_CENTER, icon, icons(15.0), if selected { ACCENT } else { DIM });
    p.text(pos2(rect.left() + 42.0, y), Align2::LEFT_CENTER, label, if selected { semibold(13.5) } else { FontId::proportional(13.5) }, color);
    p.text(pos2(rect.right() - 12.0, y), Align2::RIGHT_CENTER, count, FontId::proportional(12.0), DIM);
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
