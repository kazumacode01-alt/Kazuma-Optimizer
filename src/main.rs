use eframe::egui;

fn main() -> eframe::Result {
    // Проверка сборки и линковки: окно открывается только с ключом --window
    if !std::env::args().any(|a| a == "--window") {
        println!("Kazuma Optimizer {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    eframe::run_ui_native("Kazuma Optimizer", eframe::NativeOptions::default(), |ui, _| {
        egui::CentralPanel::default().show(ui, |ui| ui.label("Kazuma Optimizer"));
    })
}
