//! Общие элементы страниц: вопрос поверх окна, полоса-уведомление, сетка плиток, даты.

use super::*;

/// «2026-12-11T22:10:05» → «11.12.2026 в 22:10».
pub(super) fn when(iso: Option<&str>) -> String {
    let parts = iso.and_then(|s| {
        let (date, time) = s.split_once('T')?;
        let mut d = date.split('-');
        let (y, m, day) = (d.next()?, d.next()?, d.next()?);
        Some(format!("{day}.{m}.{y} в {}", time.get(..5)?))
    });
    parts.unwrap_or_else(|| "раньше".into())
}

pub(super) fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

pub(super) fn tone_color(t: Tone) -> Color32 {
    match t {
        Tone::Good => OK,
        Tone::Off => OFF,
        Tone::Warn => WARN,
        Tone::Bad => BAD,
        Tone::Unknown => DIM,
    }
}

pub(super) fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, LINE_SOFT));
}

/// Полоса-уведомление над содержимым страницы.
pub(super) fn strip(ui: &mut Ui, color: Color32, sign: &str, message: &str, add: impl FnOnce(&mut Ui)) {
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

/// Сетка одинаковых плиток: `cols` колонок, высота плитки `h`.
pub(super) fn grid(ui: &mut Ui, cols: usize, n: usize, h: f32, mut add: impl FnMut(&mut Ui, usize)) {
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

/// Вопрос поверх окна. Возвращает номер нажатой кнопки: первая — главная, последняя — отмена, её же даёт Esc.
pub(super) fn ask(ctx: &egui::Context, title: &str, body: &str, list: &[String], buttons: &[&str]) -> Option<usize> {
    let mut pressed = None;
    let id = egui::Id::unique("question");
    let before = ctx.memory(|m| m.area_rect(id)).map(|r| r.size());
    let frame = Frame::new().fill(CARD).corner_radius(16.0).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(22));
    let modal = egui::Modal::new(id).backdrop_color(Color32::from_black_alpha(150)).frame(frame).show(ctx, |ui| {
        ui.set_width(500.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
            theme::icon_disc(ui.painter(), rect.center(), 18.0, icon::INFO, ACCENT);
            ui.add_space(2.0);
            ui.add(egui::Label::new(heading(title, 17.0)).wrap());
        });
        ui.add_space(2.0);
        ui.add(egui::Label::new(text(body, 13.5, DIM)).wrap());
        if !list.is_empty() {
            Frame::new().fill(SIDE).corner_radius(10.0).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().max_height(240.0).min_scrolled_height(240.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.spacing_mut().interact_size.y = 20.0;
                    for n in list {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(icon::CHECK).font(theme::icons(10.0)).color(OK));
                            ui.add(egui::Label::new(text(n, 13.5, TEXT)).wrap());
                        });
                    }
                });
            });
        }
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for (i, label) in buttons.iter().enumerate() {
                let clicked = if i == 0 { theme::primary(ui, *label, true).clicked() } else { theme::button(ui, *label, true).clicked() };
                if clicked {
                    pressed = Some(i);
                }
            }
        });
    });
    // Место окна посчитано по размеру прежнего вопроса: кадр рисуется заново, иначе кнопки сдвинутся под мышью
    let size = modal.response.rect.size();
    if before.is_some_and(|b| (b - size).abs().max_elem() > 0.5) {
        ctx.request_discard("размер вопроса изменился");
    }
    pressed.or_else(|| modal.should_close().then_some(buttons.len() - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Вопрос другого размера сразу стоит по центру: кнопка не сдвигается при первом движении мыши.
    #[test]
    fn a_question_of_another_size_is_centered_at_once() {
        let mut window = raster::Headless::default();
        let mut center = |list: &[String], frames: usize| {
            for _ in 0..frames {
                window.frame([1240, 820], 1.0, |ui| {
                    ask(ui.ctx(), "Вопрос", "Пояснение", list, &["Да", "Отмена"]);
                });
            }
            // Левое поле окна вопроса: сверху вниз только его цвет
            let rgb = window.canvas.rgb();
            let card: Vec<usize> = (0..820).filter(|y| rgb[(y * 1240 + 360) * 3..][..3] == CARD.to_array()[..3]).collect();
            (card[0] + card[card.len() - 1]) as f32 / 2.0
        };
        let list: Vec<String> = (0..8).map(|i| format!("Пункт {i}")).collect();
        // Первый вопрос появляется плавно, следующие меняются за один кадр
        for (lines, frames) in [(0, 20), (8, 1), (2, 1)] {
            let y = center(&list[..lines], frames);
            assert!((y - 410.0).abs() <= 2.0, "строк: {lines}, центр: {y}");
        }
    }

    #[test]
    fn dates_are_readable() {
        assert_eq!(when(Some("2026-12-11T22:10:05")), "11.12.2026 в 22:10");
        assert_eq!(when(Some("")), "раньше");
        assert_eq!(when(None), "раньше");
    }
}
