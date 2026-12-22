// В готовой программе консоль не нужна
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kazuma::engine::{Engine, Mode};
use kazuma::ui::launch::{self, RESTART, SOFTWARE};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let preview = has("--preview");
    // Окно уже открыто: выводим его на передний план без запроса прав
    if !has(RESTART) && launch::already_running() {
        return;
    }
    // Без прав администратора программа просит их сама. При отказе в окне UAC открывается режим просмотра.
    let forwarded = if has(SOFTWARE) { SOFTWARE } else { "" };
    if !preview && !kazuma::elevated() && kazuma::engine::relaunch_as_admin(forwarded) {
        return;
    }
    // Второй экземпляр выводит окно первого на передний план и завершается
    let Some(instance) = launch::single_instance(has(RESTART)) else { return };
    let mode = if preview || !kazuma::elevated() { Mode::ReadOnly } else { Mode::Live };
    let engine = match Engine::new(mode, Engine::default_data_dir()).or_else(|_| Engine::new(Mode::ReadOnly, Engine::default_data_dir())) {
        Ok(e) => e,
        Err(why) => return launch::fatal(&why),
    };
    // Безопасный режим и компьютеры без драйвера видеокарты: OpenGL 2.0 нет, окно рисует процессор
    let software = if has(SOFTWARE) { Some("выбрано при запуске") } else { launch::software_reason() };
    let Err(why) = launch::run(engine, software) else { return };
    if software.is_none() {
        // Второе окно в том же процессе не создать: перезапуск с программной отрисовкой
        drop(instance);
        let mut again: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != RESTART).collect();
        again.extend([SOFTWARE, RESTART]);
        if kazuma::engine::relaunch(&again) {
            return;
        }
    }
    launch::fatal(&format!("Окно программы не открылось.\n\n{why}"));
}
