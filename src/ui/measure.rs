//! Страница «Замер FPS», работа драйверов на странице «Замер DPC и ISR» и частота мыши на странице прерываний.

use super::theme::{self, ACCENT, DIM, FAINT, INFO, OK, TEXT, WARN, card, heading, icon, mono, pill, text};
use super::tools::th;
use super::worker::Job;
use super::{App, separator};
use crate::catalog::State as Status;
use crate::tools::frames::{self, Frames};
use crate::tools::input::{self, Polling};
use crate::tools::trace::Driver;
use eframe::egui::{self, Align, Color32, Layout, Ui, vec2};

/// Самый долгий вызов DPC, с которого строка выделяется, мкс.
const LONG_DPC: f64 = 1000.0;
/// Сколько драйверов показывает таблица.
const DRIVERS: usize = 12;

#[derive(Default)]
pub(super) struct State {
    pub list: Option<Vec<Frames>>,
    pub error: Option<String>,
    /// Время замера, с которым сравнивается последний. Без выбора — предыдущий.
    base: Option<String>,
}

impl State {
    pub fn receive(&mut self, r: Result<Vec<Frames>, String>) {
        match r {
            Ok(list) => {
                self.error = None;
                self.list = Some(list);
            }
            Err(why) => self.error = Some(why),
        }
    }
}

/// Изменение показателя: подпись и цвет. `noise` — разница, которую даёт повтор без изменений, %.
fn difference(before: f64, after: f64, noise: f64) -> (String, Color32) {
    let p = frames::percent(before, after);
    match () {
        () if p.abs() < noise => (format!("{p:+.1} % · в пределах разброса"), DIM),
        () => (format!("{p:+.1} %"), if p > 0.0 { OK } else { WARN }),
    }
}

/// Строка о выполнении замера.
pub(super) fn running(ui: &mut Ui, label: &str) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(text(label, 14.0, TEXT));
        });
    });
}

impl App {
    /// Применённые настройки в виде «пункт=вариант»: по ним замеры сравниваются между собой.
    fn active_settings(&self) -> Vec<String> {
        let on = self.tweaks.iter().filter(|t| t.is_tweak());
        on.filter_map(|t| {
            let st = &self.views.get(t.id)?.status;
            (st.state == Status::Applied).then(|| st.choice.map_or_else(|| t.id.to_string(), |c| format!("{}={c}", t.id)))
        })
        .collect()
    }

    /// «net.intmod=off» → «Interrupt Moderation сетевой карты: выключена».
    fn setting_name(&self, s: &str) -> String {
        let (id, choice) = s.split_once('=').map_or((s, None), |(id, c)| (id, Some(c)));
        let Some(t) = self.tweak(id) else { return id.into() };
        match choice.and_then(|c| t.choice(c)) {
            Some(c) => format!("{}: {}", t.title, c.short),
            None => t.title.into(),
        }
    }

    pub(super) fn frames(&mut self, ui: &mut Ui) {
        let Some(list) = self.tools.frames.list.clone() else {
            theme::loading(ui, "Читаю прошлые замеры…");
            return;
        };
        let app = crate::tools::downloads::APPS.iter().find(|a| a.id == "presentmon");
        let missing = app.is_some_and(|a| !self.tools.have(a));
        let busy = self.tools.measure_running.clone();
        let (mut start, mut job) = (false, None);
        ui.horizontal(|ui| {
            if missing {
                let r = theme::primary_icon(ui, icon::DOWNLOAD, "Скачать PresentMon", !self.locked());
                if r.on_hover_text("Программа Intel, которая записывает время кадров. Скачивается в папку MyProgramsEXE").clicked() {
                    job = Some(Job::Download(vec!["presentmon"]));
                }
            } else {
                let label = format!("Начать замер ({} + {} с)", frames::DELAY, frames::SECONDS);
                let r = theme::primary_icon(ui, icon::PLAY, &label, busy.is_none() && self.sys.elevated);
                start = r.on_hover_text(format!("{} секунд на переключение в CS2, затем {} секунд записи", frames::DELAY, frames::SECONDS)).clicked();
            }
            if !self.sys.elevated {
                pill(ui, Some(icon::LOCK), "нужны права администратора", INFO);
            }
        });
        if start {
            self.tools.frames.error = None;
            self.tools.measure_running = Some("Подготовка".into());
            self.worker.measure_frames(self.active_settings());
        }
        if let Some(label) = &busy {
            running(ui, label);
        }
        if let Some(why) = &self.tools.frames.error {
            theme::tinted(ui, WARN, |ui| ui.add(egui::Label::new(text(why, 13.5, WARN)).wrap()));
        }
        ui.add(egui::Label::new(text("Для сравнения повторяйте одно и то же: один повтор матча с одного места или одну карту с ботами. Между замерами меняйте одну настройку и перезагружайте компьютер, если она этого требует.", 12.5, FAINT)).wrap());
        if let Some(last) = list.last() {
            self.compare(ui, &list, last);
            self.frames_history(ui, &list);
        } else if busy.is_none() {
            theme::empty(ui, icon::SPEED, "Замеров ещё не было", "Первый замер станет точкой отсчёта: сделайте его до изменения настройки, второй — после.");
        }
        if let Some(j) = job {
            self.start(j);
        }
    }

    /// Последний замер рядом с выбранным прежним.
    fn compare(&mut self, ui: &mut Ui, list: &[Frames], last: &Frames) {
        let older = &list[..list.len() - 1];
        let base = self.tools.frames.base.as_ref().and_then(|at| older.iter().find(|f| f.at == *at)).or(older.last());
        card(ui, |ui| {
            ui.label(heading(if base.is_some() { "До и после" } else { "Последний замер" }, 15.5));
            egui::Grid::new("frames_compare").num_columns(4).striped(true).spacing(vec2(26.0, 8.0)).show(ui, |ui| {
                th(ui, "Показатель");
                if let Some(b) = base {
                    th(ui, &super::when(Some(&b.at)));
                }
                th(ui, &super::when(Some(&last.at)));
                th(ui, if base.is_some() { "Изменение" } else { "" });
                ui.end_row();
                // У 0,1 % в расчёт входит всего несколько кадров, поэтому его разброс больше
                type Read = fn(&Frames) -> f64;
                let rows: [(&str, Read, f64); 3] = [("Средний FPS", |f| f.fps, frames::NOISE), ("1 % медленных кадров, FPS", |f| f.low1, frames::NOISE), ("0,1 % медленных кадров, FPS", |f| f.low01, 3.0 * frames::NOISE)];
                for (name, read, noise) in rows {
                    ui.label(text(name, 13.5, TEXT));
                    if let Some(b) = base {
                        ui.label(text(format!("{:.1}", read(b)), 13.5, DIM));
                    }
                    ui.label(text(format!("{:.1}", read(last)), 13.5, TEXT));
                    if let Some(b) = base {
                        let (label, color) = difference(read(b), read(last), noise);
                        ui.label(text(label, 13.5, color));
                    }
                    ui.end_row();
                }
                type Maybe = fn(&Frames) -> Option<f64>;
                let ms: [(&str, Maybe); 3] = [("99 % кадров быстрее", |f| Some(f.p99)), ("Работа процессора над кадром", |f| f.cpu), ("Работа видеокарты над кадром", |f| f.gpu)];
                for (name, read) in ms {
                    let shown = |f: &Frames| read(f).map_or("—".into(), |v| format!("{v:.2} мс"));
                    ui.label(text(name, 13.5, TEXT));
                    if let Some(b) = base {
                        ui.label(text(shown(b), 13.5, DIM));
                    }
                    ui.label(text(shown(last), 13.5, TEXT));
                    ui.end_row();
                }
            });
            ui.label(text(format!("Кадров: {} за {:.0} с. Вывод: {}", last.frames, last.seconds, last.mode), 12.5, FAINT));
            if let Some(b) = base {
                separator(ui);
                let (on, off) = frames::changes(b, last);
                let names = |ids: &[String]| ids.iter().map(|s| self.setting_name(s)).collect::<Vec<_>>().join("; ");
                if on.is_empty() && off.is_empty() {
                    ui.label(text("Настройки программы в обоих замерах одинаковые.", 13.0, DIM));
                }
                for (label, ids) in [("Добавилось", &on), ("Убрано", &off)] {
                    if !ids.is_empty() {
                        ui.add(egui::Label::new(text(format!("{label}: {}.", names(ids)), 13.0, TEXT)).wrap());
                    }
                }
            }
        });
    }

    fn frames_history(&mut self, ui: &mut Ui, list: &[Frames]) {
        if list.len() < 2 {
            return;
        }
        let older = &list[..list.len() - 1];
        let base = self.tools.frames.base.clone().filter(|at| older.iter().any(|f| f.at == *at)).or_else(|| older.last().map(|f| f.at.clone()));
        card(ui, |ui| {
            ui.label(heading("Прошлые замеры", 15.5));
            egui::Grid::new("frames_history").num_columns(5).striped(true).spacing(vec2(26.0, 6.0)).show(ui, |ui| {
                for h in ["Когда", "FPS", "1 %", "0,1 %", ""] {
                    th(ui, h);
                }
                ui.end_row();
                for f in older.iter().rev() {
                    ui.label(text(super::when(Some(&f.at)), 13.0, DIM));
                    for v in [f.fps, f.low1, f.low01] {
                        ui.label(text(format!("{v:.1}"), 13.0, TEXT));
                    }
                    if base.as_ref() == Some(&f.at) {
                        ui.label(text("сравнивается", 13.0, ACCENT));
                    } else if theme::link(ui, "Сравнить с этим").clicked() {
                        self.tools.frames.base = Some(f.at.clone());
                    }
                    ui.end_row();
                }
            });
        });
    }

    /// Время DPC и ISR по драйверам: показывает, какой именно драйвер задерживает ядро.
    pub(super) fn drivers(&self, ui: &mut Ui) {
        let Some(result) = &self.tools.drivers else { return };
        card(ui, |ui| {
            ui.label(heading("Драйверы", 15.5));
            let list = match result {
                Err(why) => {
                    ui.add(egui::Label::new(text(why, 13.0, DIM)).wrap());
                    return;
                }
                Ok(list) => list,
            };
            let name_width = (ui.available_width() - 470.0).clamp(160.0, 360.0);
            egui::Grid::new("drivers").num_columns(5).striped(true).spacing(vec2(20.0, 6.0)).show(ui, |ui| {
                for h in ["Драйвер", "Долгий DPC", "Долгий ISR", "DPC + ISR", "Вызовов"] {
                    th(ui, h);
                }
                ui.end_row();
                for d in list.iter().take(DRIVERS) {
                    driver_row(ui, d, name_width);
                }
            });
            ui.add(egui::Label::new(text(format!("Пока работает DPC или ISR, поток игры на этом ядре ждёт. Microsoft рекомендует драйверам укладываться в 100 мкс для DPC и 25 мкс для ISR. «Долгий» — самый долгий вызов за время замера, жёлтым отмечены DPC дольше {:.0} мс.", LONG_DPC / 1000.0), 12.5, FAINT)).wrap());
        });
    }

    /// Частота, с которой мышь на самом деле отправляет данные.
    pub(super) fn mouse_rate(&mut self, ui: &mut Ui) {
        let busy = self.tools.measure_running.clone();
        let mut start = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(heading("Частота опроса мыши", 15.5));
                    match &self.tools.polling {
                        None => ui.label(text("Замер считает сообщения мыши за 5 секунд. Всё это время водите ею быстро.", 12.5, DIM)),
                        Some(None) => ui.label(text("Движения мыши не было. Начните замер и водите мышью быстро.", 12.5, WARN)),
                        Some(Some(p)) => ui.label(text(rate_label(p), 13.5, TEXT)),
                    };
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    start = theme::icon_button(ui, icon::PLAY, "Измерить (5 с)", busy.is_none()).clicked();
                });
            });
            if let Some(label) = &busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text(label, 13.5, ACCENT));
                });
            }
        });
        if start {
            self.tools.polling = None;
            self.tools.measure_running = Some("Водите мышью быстро".into());
            self.worker.measure_mouse();
        }
    }
}

fn rate_label(p: &Polling) -> String {
    match input::standard(p.hz) {
        Some(s) => format!("{}: {s} Гц (измерено {:.0})", p.name, p.hz),
        None => format!("{}: {:.0} Гц", p.name, p.hz),
    }
}

fn driver_row(ui: &mut Ui, d: &Driver, name_width: f32) {
    ui.vertical(|ui| {
        ui.set_max_width(name_width);
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add(egui::Label::new(text(if d.title.is_empty() { &d.file } else { &d.title }, 13.0, TEXT)).truncate());
        ui.label(mono(&d.file, 11.0, FAINT));
    });
    let longest = |us: f64| if us > 0.0 { format!("{us:.0} мкс") } else { "—".into() };
    ui.label(text(longest(d.dpc.longest), 13.0, if d.dpc.longest > LONG_DPC { WARN } else { TEXT }));
    ui.label(text(longest(d.isr.longest), 13.0, TEXT));
    ui.label(text(format!("{:.1} мс", (d.dpc.total + d.isr.total) / 1000.0), 13.0, DIM));
    ui.label(text((d.dpc.count + d.isr.count).to_string(), 13.0, DIM));
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_differences_are_not_called_a_gain() {
        assert_eq!(difference(100.0, 102.0, 3.0), ("+2.0 % · в пределах разброса".into(), DIM));
        assert_eq!(difference(100.0, 110.0, 3.0), ("+10.0 %".into(), OK));
        assert_eq!(difference(100.0, 90.0, 3.0), ("-10.0 %".into(), WARN));
        assert_eq!(rate_label(&Polling { name: "Мышь".into(), hz: 987.0, events: 4000 }), "Мышь: 1000 Гц (измерено 987)");
    }
}
