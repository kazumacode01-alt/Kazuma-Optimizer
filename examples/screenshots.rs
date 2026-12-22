//! Снимки страниц для проверки интерфейса. Кадры рисует процессор, окно не открывается.
//! Режим «только чтение»: система не меняется.
//!
//! cargo run --example screenshots -- <папка> [имя-снимка …] [--size 1240x820] [--scale 1.0]

use kazuma::catalog::{Section, Tool};
use kazuma::engine::{Engine, Mode};
use kazuma::ui::raster::Headless;
use kazuma::ui::{App, Page};
use std::path::PathBuf;
use std::time::{Duration, Instant};

type Setup = fn(&mut App);

const SHOTS: [(&str, Setup); 21] = [
    ("01-home", |a| a.go(Page::Home)),
    ("02-security", |a| a.go(Page::Security)),
    ("03-setup", |a| a.go(Page::Setup)),
    ("04-setup-all", |a| a.show_whole_setup()),
    ("05-game", |a| a.go(Page::Section(Section::Game))),
    ("06-details", |a| a.expand("game.nvidia")),
    ("07-system", |a| a.expand("power.plan")),
    ("08-network", |a| a.go(Page::Section(Section::Network))),
    ("09-security-section", |a| a.expand("sec.uac")),
    ("10-privacy", |a| a.go(Page::Section(Section::Privacy))),
    ("11-interface", |a| a.go(Page::Section(Section::Interface))),
    ("12-diagnostics", |a| a.go(Page::Diagnostics)),
    ("13-netcheck", |a| a.go(Page::Tool(Tool::NetCheck))),
    ("14-services", |a| a.go(Page::Tool(Tool::Services))),
    ("15-devices", |a| a.go(Page::Tool(Tool::Devices))),
    ("16-interrupts", |a| a.go(Page::Tool(Tool::Interrupts))),
    ("17-apps", |a| a.go(Page::Tool(Tool::RemoveApps))),
    ("18-downloads", |a| a.go(Page::Tool(Tool::Downloads))),
    ("19-applied", |a| a.go(Page::Applied)),
    ("20-journal", |a| a.go(Page::Journal)),
    ("21-frames", |a| a.go(Page::Tool(Tool::Frames))),
];

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().expect("укажите папку для снимков"));
    let (mut size, mut scale, mut only) = ([1240usize, 820usize], 1.0f32, vec![]);
    let rest: Vec<String> = args.collect();
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--size" => {
                let v = rest.get(i + 1).expect("--size ШxВ");
                let (w, h) = v.split_once('x').expect("--size ШxВ");
                size = [w.parse().expect("ширина"), h.parse().expect("высота")];
                i += 1;
            }
            "--scale" => {
                scale = rest.get(i + 1).and_then(|v| v.parse().ok()).expect("--scale число");
                i += 1;
            }
            other => only.push(other.to_string()),
        }
        i += 1;
    }
    std::fs::create_dir_all(&dir).expect("папка для снимков");
    let engine = Engine::new(Mode::ReadOnly, Engine::default_data_dir()).expect("ядро не запустилось");
    let mut h = Headless::default();
    let mut app = App::new(&h.ctx, engine);
    // Окно в программном режиме: тот же интерфейс, что и в безопасном режиме Windows
    app.software = Some("снимки страниц");
    let pump = |h: &mut Headless, app: &mut App, until: &dyn Fn(&App) -> bool, limit: u64| {
        let started = Instant::now();
        while !until(app) && started.elapsed() < Duration::from_secs(limit) {
            h.frame(size, scale, |ui| app.show(ui));
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    // Первое чтение состояния и сведения PowerShell
    pump(&mut h, &mut app, &|a| a.idle() && a.probed(), 60);
    for (name, setup) in SHOTS {
        if !only.is_empty() && !only.iter().any(|o| name.contains(o.as_str())) {
            continue;
        }
        setup(&mut app);
        for _ in 0..3 {
            h.frame(size, scale, |ui| app.show(ui));
        }
        pump(&mut h, &mut app, &|a| a.idle(), 60);
        // Анимации переключателей и прокрутка к карточке успевают закончиться
        for _ in 0..12 {
            h.frame(size, scale, |ui| app.show(ui));
        }
        let path = dir.join(format!("{name}.png"));
        std::fs::write(&path, h.png()).expect("снимок не сохранён");
        println!("{}", path.display());
    }
}
