//! Цвета, шрифты и элементы интерфейса.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Frame, Layout, Margin, Mesh,
    Pos2, Rect, Response, RichText, Sense, Shadow, Shape, Stroke, StrokeKind, TextStyle, Ui, pos2, vec2,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(12, 14, 19);
pub const SIDE: Color32 = Color32::from_rgb(16, 19, 26);
pub const CARD: Color32 = Color32::from_rgb(21, 25, 34);
pub const CARD_HOVER: Color32 = Color32::from_rgb(26, 31, 42);
/// Главная карточка страницы: тёплый оттенок поверхности.
pub const HERO: Color32 = Color32::from_rgb(29, 26, 27);
/// Поля ввода, кнопки, подложки.
pub const RAISED: Color32 = Color32::from_rgb(31, 37, 50);
pub const LINE: Color32 = Color32::from_rgb(37, 44, 58);
pub const LINE_SOFT: Color32 = Color32::from_rgb(29, 35, 46);
pub const TEXT: Color32 = Color32::from_rgb(233, 236, 243);
pub const DIM: Color32 = Color32::from_rgb(152, 160, 178);
pub const FAINT: Color32 = Color32::from_rgb(106, 114, 132);
pub const ACCENT: Color32 = Color32::from_rgb(255, 138, 61);
pub const ACCENT_2: Color32 = Color32::from_rgb(255, 86, 96);
/// Текст на оранжевой кнопке.
pub const ON_ACCENT: Color32 = Color32::from_rgb(33, 15, 4);
pub const OK: Color32 = Color32::from_rgb(61, 214, 140);
pub const WARN: Color32 = Color32::from_rgb(245, 185, 66);
pub const BAD: Color32 = Color32::from_rgb(242, 98, 107);
pub const INFO: Color32 = Color32::from_rgb(91, 155, 255);
/// Выключено по выбору человека: не ошибка и не «как в Windows».
pub const OFF: Color32 = Color32::from_rgb(139, 140, 255);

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
    pub const CLOSE: &str = "\u{E711}";
    pub const REBOOT: &str = "\u{E777}";
    pub const BOLT: &str = "\u{E945}";
    pub const POWER: &str = "\u{E7E8}";
    pub const GLOBE: &str = "\u{E774}";
    pub const SHIELD: &str = "\u{EA18}";
    pub const SHIELD_OK: &str = "\u{E83D}";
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
    pub const SYNC: &str = "\u{E895}";
    pub const FIREWALL: &str = "\u{E785}";
    pub const DRIVER: &str = "\u{E772}";
    pub const EYE: &str = "\u{E7B3}";
    pub const PC: &str = "\u{E7F8}";
    pub const FILTER: &str = "\u{E71C}";
    pub const DOT: &str = "\u{E91F}";
    pub const SAFE: &str = "\u{E8D7}";
    pub const LIST: &str = "\u{E8FD}";
    pub const STARTUP: &str = "\u{E7B5}";
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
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

pub fn mono(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s).family(FontFamily::Monospace).size(size).color(color)
}

/// Цвет поверх фона с прозрачностью (без premultiplied-арифметики в вызывающем коде).
pub fn tint(c: Color32, alpha: f32) -> Color32 {
    c.gamma_multiply(alpha)
}

pub fn install(ctx: &egui::Context) {
    let fonts_dir = crate::engine::system_root().join("Fonts");
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mono_fallback = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let sets: [(FontFamily, &[&str], &Vec<String>); 5] = [
        (FontFamily::Proportional, &["segoeui.ttf"], &fallback),
        (FontFamily::Name("semibold".into()), &["seguisb.ttf", "segoeui.ttf"], &fallback),
        (FontFamily::Name("bold".into()), &["segoeuib.ttf", "seguisb.ttf", "segoeui.ttf"], &fallback),
        (FontFamily::Name("icons".into()), &["SegoeIcons.ttf", "segmdl2.ttf"], &fallback),
        (FontFamily::Monospace, &["consola.ttf"], &mono_fallback),
    ];
    for (family, files, tail) in sets {
        // Если шрифта нет (урезанная сборка Windows), остаётся встроенный
        let mut names = vec![];
        for f in files {
            if !fonts.font_data.contains_key(*f)
                && let Ok(data) = std::fs::read(fonts_dir.join(f))
            {
                fonts.font_data.insert((*f).into(), Arc::new(FontData::from_owned(data)));
            }
            if fonts.font_data.contains_key(*f) {
                names.push((*f).to_string());
            }
        }
        names.extend(tail.iter().cloned());
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(12.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
        s.text_styles.insert(TextStyle::Heading, semibold(20.0));
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(14.0, 7.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.combo_height = 320.0;
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.floating_allocated_width = 0.0;
        s.interaction.selectable_labels = false;
        s.animation_time = 0.12;
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.extreme_bg_color = RAISED;
        v.faint_bg_color = Color32::from_rgb(18, 22, 30);

        v.override_text_color = Some(TEXT);
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = tint(ACCENT, 0.4);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.window_corner_radius = CornerRadius::same(16);
        v.menu_corner_radius = CornerRadius::same(10);
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_shadow = Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(110) };
        v.popup_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(90) };
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
            w.corner_radius = CornerRadius::same(8);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, DIM);
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(50, 59, 77));
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(40, 48, 64);
        v.widgets.hovered.bg_fill = Color32::from_rgb(40, 48, 64);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(56, 66, 86));
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(48, 57, 76);
        v.widgets.active.bg_fill = Color32::from_rgb(48, 57, 76);
        v.widgets.active.bg_stroke = Stroke::new(1.0, tint(ACCENT, 0.6));
        v.widgets.open.weak_bg_fill = Color32::from_rgb(40, 48, 64);
        v.widgets.open.bg_stroke = Stroke::new(1.0, Color32::from_rgb(56, 66, 86));
    });
}

// ----- Кнопки -----

/// Обычная кнопка той же высоты, что и главная.
pub fn button(ui: &mut Ui, label: impl Into<String>, enabled: bool) -> Response {
    ui.add_enabled(enabled, egui::Button::new(RichText::new(label).size(13.5)).min_size(vec2(0.0, 34.0)).corner_radius(CornerRadius::same(9)))
        .on_hover_cursor(CursorIcon::PointingHand)
}

fn icon_job(glyph: &str, label: &str, color: Color32, font: FontId) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(glyph, 0.0, egui::TextFormat { font_id: icons(13.0), color, valign: Align::Center, ..Default::default() });
    if !label.is_empty() {
        job.append(label, 8.0, egui::TextFormat { font_id: font, color, valign: Align::Center, ..Default::default() });
    }
    job
}

/// Кнопка со значком слева.
pub fn icon_button(ui: &mut Ui, glyph: &str, label: &str, enabled: bool) -> Response {
    ui.add_enabled(enabled, egui::Button::new(icon_job(glyph, label, TEXT, FontId::proportional(13.5))).min_size(vec2(0.0, 34.0)).corner_radius(CornerRadius::same(9)))
        .on_hover_cursor(CursorIcon::PointingHand)
}

/// Главная кнопка экрана.
pub fn primary(ui: &mut Ui, label: impl Into<String>, enabled: bool) -> Response {
    let t = RichText::new(label).font(semibold(13.5)).color(ON_ACCENT);
    ui.add_enabled(enabled, egui::Button::new(t).fill(ACCENT).stroke(Stroke::NONE).min_size(vec2(0.0, 36.0)).corner_radius(CornerRadius::same(9)))
        .on_hover_cursor(CursorIcon::PointingHand)
}

/// Главная кнопка со значком.
pub fn primary_icon(ui: &mut Ui, glyph: &str, label: &str, enabled: bool) -> Response {
    let job = icon_job(glyph, label, ON_ACCENT, semibold(13.5));
    ui.add_enabled(enabled, egui::Button::new(job).fill(ACCENT).stroke(Stroke::NONE).min_size(vec2(0.0, 36.0)).corner_radius(CornerRadius::same(9)))
        .on_hover_cursor(CursorIcon::PointingHand)
}

/// Кнопка без подложки: «Открыть», «Подробнее».
pub fn link(ui: &mut Ui, label: &str) -> Response {
    let r = ui.add(egui::Button::new(text(label, 13.0, ACCENT)).frame(false));
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// Квадратная кнопка-значок.
pub fn icon_only(ui: &mut Ui, glyph: &str, hint: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    let fill = if r.hovered() { RAISED } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, icons(13.0), if r.hovered() { TEXT } else { DIM });
    r.on_hover_text(hint).on_hover_cursor(CursorIcon::PointingHand)
}

/// Поле поиска со значком, высотой с соседние кнопки.
pub fn search(ui: &mut Ui, id: &str, value: &mut String, hint: &str, width: f32) -> Response {
    Frame::new()
        .fill(RAISED)
        .corner_radius(10.0)
        .stroke(Stroke::new(1.0, LINE))
        .inner_margin(Margin::symmetric(10, 0))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(vec2(width, 34.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(vec2(width, 34.0));
                ui.label(RichText::new(icon::SEARCH).font(icons(13.0)).color(FAINT));
                let room = ui.available_width() - if value.is_empty() { 0.0 } else { 38.0 };
                // Без явного выравнивания оформление egui прижимает текст к верхнему краю
                let edit = egui::TextEdit::singleline(value).hint_text(hint.to_string()).align(Align2::LEFT_CENTER).frame(Frame::NONE);
                let r = ui.add(edit.id(egui::Id::unique(("search", id))).desired_width(room));
                if !value.is_empty() && icon_only(ui, icon::CLOSE, "Очистить").clicked() {
                    value.clear();
                }
                r
            })
            .inner
        })
        .inner
}

// ----- Подложки и метки -----

/// Карточка: поверхность с рамкой.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(CARD)
        .corner_radius(14.0)
        .stroke(Stroke::new(1.0, LINE))
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Карточка с цветной подсветкой (итог проверки, состояние).
pub fn tinted<R>(ui: &mut Ui, color: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(color.gamma_multiply(0.08).blend_under(CARD))
        .corner_radius(14.0)
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.35)))
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

trait Under {
    fn blend_under(self, base: Color32) -> Color32;
}

impl Under for Color32 {
    /// Полупрозрачный цвет поверх непрозрачной подложки.
    fn blend_under(self, base: Color32) -> Color32 {
        let a = f32::from(self.a()) / 255.0;
        let mix = |c: u8, b: u8| (f32::from(c) + f32::from(b) * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgb(mix(self.r(), base.r()), mix(self.g(), base.g()), mix(self.b(), base.b()))
    }
}

/// Метка: вариант, статус, «после перезагрузки».
pub fn chip(ui: &mut Ui, label: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(label.into(), FontId::proportional(12.0), color);
    let (rect, r) = ui.allocate_exact_size(galley.size() + vec2(18.0, 8.0), Sense::hover());
    ui.painter().rect_filled(rect, rect.height() / 2.0, tint(color, 0.14));
    ui.painter().galley(rect.min + vec2(9.0, 4.0), galley, color);
    r
}

/// Плашка состояния со значком или точкой.
pub fn pill(ui: &mut Ui, glyph: Option<&str>, label: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(label.into(), semibold(12.5), color);
    let lead = if glyph.is_some() { 21.0 } else { 17.0 };
    let (rect, r) = ui.allocate_exact_size(galley.size() + vec2(lead + 12.0, 9.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, rect.height() / 2.0, tint(color, 0.15));
    let c = pos2(rect.left() + if glyph.is_some() { 14.0 } else { 12.0 }, rect.center().y);
    match glyph {
        Some(g) => {
            p.text(c, Align2::CENTER_CENTER, g, icons(10.5), color);
        }
        None => {
            p.circle_filled(c, 3.5, color);
        }
    }
    p.galley(pos2(rect.left() + lead + 2.0, rect.center().y - galley.size().y / 2.0), galley, color);
    r
}

/// Счётчик в боковом меню и на вкладках.
pub fn badge(painter: &egui::Painter, right_center: Pos2, label: &str, color: Color32) -> Rect {
    let galley = painter.layout_no_wrap(label.into(), semibold(11.0), color);
    let w = (galley.size().x + 12.0).max(20.0);
    let rect = Rect::from_center_size(pos2(right_center.x - w / 2.0, right_center.y), vec2(w, 18.0));
    painter.rect_filled(rect, 9.0, tint(color, 0.16));
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    rect
}

/// Подзаголовок в боковом меню.
pub fn caption(ui: &mut Ui, label: &str) {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.label(RichText::new(label.to_uppercase()).font(semibold(10.5)).color(FAINT));
    });
    ui.add_space(2.0);
}

/// Заголовок блока на странице с пояснением.
pub fn section(ui: &mut Ui, title: &str, sub: &str) {
    ui.add_space(6.0);
    ui.label(heading(title, 16.5));
    if !sub.is_empty() {
        ui.add_space(-4.0);
        ui.label(text(sub, 13.0, DIM));
    }
    ui.add_space(2.0);
}

/// Полоса значения: доля от максимума и цвет.
pub fn bar(ui: &mut Ui, part: f32, color: Color32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    paint_bar(ui.painter(), rect, part, color);
}

pub fn paint_bar(p: &egui::Painter, rect: Rect, part: f32, color: Color32) {
    p.rect_filled(rect, rect.height() / 2.0, LINE);
    if part > 0.0 {
        let w = (rect.width() * part.clamp(0.0, 1.0)).max(rect.height());
        p.rect_filled(Rect::from_min_size(rect.min, vec2(w, rect.height())), rect.height() / 2.0, color);
    }
}

/// Полоса «сколько сделано» на всю ширину.
pub fn progress(ui: &mut Ui, part: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    paint_bar(ui.painter(), rect, part, OK);
}

/// Бегущая полоса: работа идёт, но доля неизвестна.
pub fn busy_line(ui: &Ui, rect: Rect) {
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter();
    p.rect_filled(rect, 0.0, tint(ACCENT, 0.12));
    let w = rect.width() * 0.28;
    let x = rect.left() - w + (rect.width() + w) * ((t * 0.7).fract());
    let seg = Rect::from_min_max(pos2(x.max(rect.left()), rect.top()), pos2((x + w).min(rect.right()), rect.bottom()));
    if seg.width() > 0.0 {
        p.rect_filled(seg, 0.0, ACCENT);
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

/// Кольцо прогресса.
pub fn ring(p: &egui::Painter, center: Pos2, radius: f32, part: f32, color: Color32, width: f32) {
    p.circle_stroke(center, radius, Stroke::new(width, LINE));
    let part = part.clamp(0.0, 1.0);
    if part <= 0.0 {
        return;
    }
    let n = (64.0 * part).ceil().max(2.0) as usize;
    let start = -std::f32::consts::FRAC_PI_2;
    let points: Vec<Pos2> = (0..=n).map(|i| {
        let a = start + std::f32::consts::TAU * part * i as f32 / n as f32;
        center + vec2(a.cos(), a.sin()) * radius
    }).collect();
    p.add(Shape::line(points, Stroke::new(width, color)));
}

/// Знак программы: скруглённый квадрат с переходом цвета по диагонали.
pub fn logo(p: &egui::Painter, rect: Rect) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let r = rect.height() * 0.28;
    // Сглаженный край даёт обычный прямоугольник, переход цвета — сетка чуть меньше его
    p.rect_filled(rect, r, ACCENT);
    let inner = rect.shrink(0.6);
    let r = r - 0.6;
    let corners = [
        (inner.right_top() + vec2(-r, r), -FRAC_PI_2),
        (inner.right_bottom() + vec2(-r, -r), 0.0),
        (inner.left_bottom() + vec2(r, -r), FRAC_PI_2),
        (inner.left_top() + vec2(r, r), PI),
    ];
    let color_at = |q: Pos2| {
        let t = ((q.x - rect.left()) + (q.y - rect.top())) / (rect.width() + rect.height());
        ACCENT.lerp_to_gamma(ACCENT_2, t.clamp(0.0, 1.0))
    };
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), color_at(rect.center()));
    for (c, a0) in corners {
        for i in 0..=6 {
            let a = a0 + FRAC_PI_2 * i as f32 / 6.0;
            let q = c + vec2(a.cos(), a.sin()) * r;
            mesh.colored_vertex(q, color_at(q));
        }
    }
    let n = (mesh.vertices.len() - 1) as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(mesh));
    p.text(rect.center() + vec2(0.0, 0.5), Align2::CENTER_CENTER, "K", bold(rect.height() * 0.56), ON_ACCENT);
}

/// Переключатель. Возвращает `true` при нажатии.
pub fn switch(ui: &Ui, rect: Rect, id: egui::Id, on: bool, partial: bool, enabled: bool, label: &str) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let r = ui.interact(rect, id, sense);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, on, label));
    let t = ui.ctx().animate_bool(id, on);
    let off = if r.hovered() && enabled { Color32::from_rgb(64, 74, 96) } else { Color32::from_rgb(50, 59, 78) };
    let fill = if partial { WARN } else { off.lerp_to_gamma(OK, t) };
    let fill = if enabled { fill } else { fill.gamma_multiply(0.4) };
    let radius = rect.height() / 2.0;
    let p = ui.painter();
    p.rect_filled(rect, radius, fill);
    if r.has_focus() {
        p.rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
    }
    let x = egui::lerp(rect.left() + radius..=rect.right() - radius, if partial { 0.5 } else { t });
    let knob = if enabled { Color32::WHITE } else { Color32::from_gray(150) };
    p.circle_filled(pos2(x, rect.center().y + 0.5), radius - 3.0, Color32::from_black_alpha(40));
    p.circle_filled(pos2(x, rect.center().y), radius - 3.5, knob);
    if partial {
        p.rect_filled(Rect::from_center_size(pos2(x, rect.center().y), vec2(6.0, 2.0)), 1.0, WARN);
    }
    if enabled {
        r.clone().on_hover_cursor(CursorIcon::PointingHand);
    }
    r.clicked()
}

/// Пункт бокового меню. `compact` — только значок.
pub fn nav(ui: &mut Ui, glyph: &str, label: &str, count: &str, selected: bool, compact: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label));
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 10.0, tint(ACCENT, 0.12));
    } else if r.hovered() || r.has_focus() {
        p.rect_filled(rect, 10.0, CARD);
    }
    let y = rect.center().y;
    let icon_x = if compact { rect.center().x } else { rect.left() + 22.0 };
    p.text(pos2(icon_x, y), Align2::CENTER_CENTER, glyph, icons(15.0), if selected { ACCENT } else { DIM });
    if !compact {
        p.text(pos2(rect.left() + 44.0, y), Align2::LEFT_CENTER, label, if selected { semibold(13.5) } else { FontId::proportional(13.5) }, if selected { TEXT } else { DIM });
        if !count.is_empty() {
            p.text(pos2(rect.right() - 12.0, y), Align2::RIGHT_CENTER, count, FontId::proportional(11.5), FAINT);
        }
    }
    let r = if compact { r.on_hover_text(label) } else { r };
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// Пункт бокового меню со счётчиком-значком (замечания, сохранённые копии).
pub fn nav_badge(ui: &mut Ui, glyph: &str, label: &str, count: usize, color: Color32, selected: bool, compact: bool) -> Response {
    let r = nav(ui, glyph, label, "", selected, compact);
    if count > 0 {
        let p = ui.painter();
        if compact {
            p.circle_filled(r.rect.right_top() + vec2(-14.0, 9.0), 4.0, color);
        } else {
            badge(p, pos2(r.rect.right() - 10.0, r.rect.center().y), &count.to_string(), color);
        }
    }
    r
}

/// Вкладки-переключатели в одну строку. Возвращает выбранный номер, если он изменился.
pub fn segmented(ui: &mut Ui, items: &[(String, usize)], selected: usize) -> Option<usize> {
    let mut out = None;
    Frame::new().fill(SIDE).corner_radius(10.0).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(3)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.horizontal(|ui| {
            for (i, (label, count)) in items.iter().enumerate() {
                let on = i == selected;
                let font = if on { semibold(13.0) } else { FontId::proportional(13.0) };
                let galley = ui.painter().layout_no_wrap(label.clone(), font, if on { TEXT } else { DIM });
                let count_text = if *count > 0 { count.to_string() } else { String::new() };
                let count_galley = ui.painter().layout_no_wrap(count_text.clone(), FontId::proportional(11.5), FAINT);
                let extra = if count_text.is_empty() { 0.0 } else { count_galley.size().x + 8.0 };
                let (rect, r) = ui.allocate_exact_size(vec2(galley.size().x + 24.0 + extra, 30.0), Sense::click());
                let p = ui.painter();
                if on {
                    p.rect_filled(rect, 8.0, RAISED);
                } else if r.hovered() {
                    p.rect_filled(rect, 8.0, CARD);
                }
                let gx = rect.left() + 12.0;
                p.galley(pos2(gx, rect.center().y - galley.size().y / 2.0), galley.clone(), TEXT);
                if !count_text.is_empty() {
                    p.galley(pos2(gx + galley.size().x + 8.0, rect.center().y - count_galley.size().y / 2.0), count_galley, FAINT);
                }
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() && !on {
                    out = Some(i);
                }
            }
        });
    });
    out
}

/// Пустое состояние страницы.
pub fn empty(ui: &mut Ui, glyph: &str, title: &str, body: &str) {
    card(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(14.0);
            ui.label(RichText::new(glyph).font(icons(28.0)).color(FAINT));
            ui.add_space(4.0);
            ui.label(heading(title, 16.0));
            ui.label(text(body, 13.5, DIM));
            ui.add_space(10.0);
        });
    });
}

/// Строка «идёт чтение» со спиннером.
pub fn loading(ui: &mut Ui, label: &str) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(text(label, 14.0, DIM));
        });
    });
}

/// Значок в цветном круге.
pub fn icon_disc(p: &egui::Painter, center: Pos2, radius: f32, glyph: &str, color: Color32) {
    p.circle_filled(center, radius, tint(color, 0.15));
    p.text(center, Align2::CENTER_CENTER, glyph, icons(radius * 0.9), color);
}
