// В готовой программе консоль не нужна
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kazuma::engine::{Engine, Mode};
use kazuma::ui;

fn main() -> eframe::Result {
    let preview = std::env::args().any(|a| a == "--preview");
    // Без прав администратора почти ничего не изменить, поэтому программа работает в режиме просмотра
    let mode = if preview || !kazuma::elevated() { Mode::ReadOnly } else { Mode::Live };
    let engine = Engine::new(mode, Engine::default_data_dir()).or_else(|_| Engine::new(Mode::ReadOnly, Engine::default_data_dir()));
    let engine = engine.map_err(|e| eframe::Error::AppCreation(e.into()))?;
    eframe::run_native("Kazuma Optimizer", ui::options(), Box::new(|cc| Ok(Box::new(ui::App::new(&cc.egui_ctx, engine)))))
}
