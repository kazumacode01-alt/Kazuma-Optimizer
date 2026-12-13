//! Снимки экранов для проверки интерфейса. Режим «только чтение»: система не меняется.
//!
//! cargo run --example screenshots -- <папка>

use eframe::egui;
use kazuma::catalog::Section;
use kazuma::engine::{Engine, Mode};
use kazuma::ui::{App, Page, options};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

type Setup = fn(&mut App);

const SHOTS: [(&str, Setup); 4] = [
    ("1-home", |a| a.page = Page::Home),
    ("2-game", |a| a.page = Page::Section(Section::Game)),
    ("3-details", |a| a.expand("game.fse")),
    ("4-applied", |a| a.page = Page::Applied),
];

struct Shooter {
    app: App,
    dir: PathBuf,
    next: usize,
    frames: u32,
    tx: Sender<()>,
    rx: Receiver<()>,
}

/// PPM — самый простой формат без зависимостей, его открывает любой конвертер.
fn save(path: PathBuf, img: &egui::ColorImage) {
    let mut out = format!("P6\n{} {}\n255\n", img.resolution()[0], img.resolution()[1]).into_bytes();
    out.extend(img.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b()]));
    std::fs::write(path, out).expect("снимок не сохранён");
}

impl eframe::App for Shooter {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.app.show(ui);
        ctx.request_repaint();
        if self.rx.try_recv().is_ok() {
            self.next += 1;
            self.frames = 0;
        }
        let Some((name, setup)) = SHOTS.get(self.next) else { return ctx.send_viewport_cmd(egui::ViewportCommand::Close) };
        if !self.app.idle() {
            return;
        }
        self.frames += 1;
        match self.frames {
            1 => setup(&mut self.app),
            // Анимация переключателей успевает закончиться
            40 => {
                let (path, tx) = (self.dir.join(format!("{name}.ppm")), self.tx.clone());
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                    save(path, &img);
                    let _ = tx.send(());
                })));
            }
            _ => {}
        }
    }
}

fn main() -> eframe::Result {
    let dir = PathBuf::from(std::env::args().nth(1).expect("укажите папку для снимков"));
    let engine = Engine::new(Mode::ReadOnly, Engine::default_data_dir()).expect("ядро не запустилось");
    eframe::run_native("shots", options(), Box::new(move |cc| {
        let (tx, rx) = channel();
        Ok(Box::new(Shooter { app: App::new(&cc.egui_ctx, engine), dir, next: 0, frames: 0, tx, rx }))
    }))
}
