//! Инструменты со своими страницами: службы, прерывания устройств, замер DPC, проверка сети,
//! удаление приложений, скачивание программ и диагностика. Здесь же — учёт автозагрузки.

pub mod apps;
pub mod autostart;
pub mod devices;
pub mod diag;
pub mod downloads;
pub mod frames;
pub mod input;
pub mod interrupts;
mod net;
pub mod netcheck;
pub mod release;
pub mod services;
pub mod trace;

/// Строка Windows (UTF-16 с нулём в конце) по указателю.
pub(crate) fn wide_string(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: строка от Windows завершается нулём.
    unsafe {
        let len = (0..).take_while(|i| *p.add(*i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}
