//! Снимки экранов для проверки интерфейса. Режим «только чтение»: система не меняется.
//!
//! cargo run --example screenshots -- <папка> [имя-снимка …]

use eframe::egui;
use kazuma::catalog::{Section, Tool};
use kazuma::engine::{Engine, Mode};
use kazuma::ui::{App, Page, options};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

type Setup = fn(&mut App);

const SHOTS: [(&str, Setup); 18] = [
    ("01-home", |a| a.go(Page::Home)),
    ("02-profiles", |a| a.go(Page::Profiles)),
    ("03-checklist", |a| a.open_profile(0)),
    ("04-game", |a| a.go(Page::Section(Section::Game))),
    ("05-details", |a| a.expand("game.mmcss")),
    ("06-system", |a| a.go(Page::Section(Section::System))),
    ("07-network", |a| a.go(Page::Section(Section::Network))),
    ("08-security", |a| a.expand("sec.updates")),
    ("09-privacy", |a| a.go(Page::Section(Section::Privacy))),
    ("10-diagnostics", |a| a.go(Page::Diagnostics)),
    ("11-netcheck", |a| a.go(Page::Tool(Tool::NetCheck))),
    ("12-play", |a| a.go(Page::Tool(Tool::Play))),
    ("13-services", |a| a.go(Page::Tool(Tool::Services))),
    ("14-devices", |a| a.go(Page::Tool(Tool::Devices))),
    ("15-interrupts", |a| a.go(Page::Tool(Tool::Interrupts))),
    ("16-apps", |a| a.go(Page::Tool(Tool::RemoveApps))),
    ("17-downloads", |a| a.go(Page::Tool(Tool::Downloads))),
    ("18-applied", |a| a.go(Page::Applied)),
];

struct Shooter {
    app: App,
    dir: PathBuf,
    only: Vec<String>,
    next: usize,
    frames: u32,
    ready: Option<u32>,
    started: std::time::Instant,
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
        while let Some((name, _)) = SHOTS.get(self.next) {
            if self.only.is_empty() || self.only.iter().any(|o| name.contains(o.as_str())) {
                break;
            }
            self.next += 1;
        }
        let Some((name, setup)) = SHOTS.get(self.next) else { return ctx.send_viewport_cmd(egui::ViewportCommand::Close) };
        self.frames += 1;
        if self.frames == 1 {
            setup(&mut self.app);
            self.ready = None;
            self.started = std::time::Instant::now();
        }
        // Страницы инструментов успевают прочитать данные, анимация переключателей — закончиться
        if self.frames < 3 {
            return;
        }
        if self.ready.is_none() && (self.app.idle() || self.started.elapsed().as_secs() > 40) {
            self.ready = Some(self.frames);
        }
        if self.ready.is_some_and(|r| self.frames == r + 40) {
            let (path, tx) = (self.dir.join(format!("{name}.ppm")), self.tx.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                save(path, &img);
                let _ = tx.send(());
            })));
        }
    }
}

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().expect("укажите папку для снимков"));
    let only: Vec<String> = args.collect();
    std::fs::create_dir_all(&dir).expect("папка для снимков");
    let engine = Engine::new(Mode::ReadOnly, Engine::default_data_dir()).expect("ядро не запустилось");
    eframe::run_native("shots", options(), Box::new(move |cc| {
        let (tx, rx) = channel();
        Ok(Box::new(Shooter { app: App::new(&cc.egui_ctx, engine), dir, only, next: 0, frames: 0, ready: None, started: std::time::Instant::now(), tx, rx }))
    }))
}
