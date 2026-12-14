//! Запуск окна: выбор отрисовки, один экземпляр программы, сообщение о неустранимой ошибке.

use super::{App, soft};
use crate::engine::Engine;
use eframe::egui;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateMutexW, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetSystemMetrics, MB_ICONERROR, MB_OK, MessageBoxW, SM_CLEANBOOT, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

pub const TITLE: &str = "Kazuma Optimizer";
const MUTEX: &str = r"Local\KazumaOptimizer.Instance";

/// Флаг запуска: перезапуск из самой программы, первый экземпляр ещё закрывается.
pub const RESTART: &str = "--restart";
/// Флаг запуска: рисовать без OpenGL.
pub const SOFTWARE: &str = "--software";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Почему нужна программная отрисовка; `None` — OpenGL от драйвера видеокарты есть.
pub fn software_reason() -> Option<&'static str> {
    // SAFETY: функция без побочных действий.
    if unsafe { GetSystemMetrics(SM_CLEANBOOT) } != 0 {
        return Some("безопасный режим");
    }
    (!soft::hardware_opengl()).then_some("нет OpenGL от драйвера видеокарты")
}

/// Владение именованным мьютексом: пока он у нас, второй экземпляр не запускается.
pub struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        if self.0.is_null() {
            return;
        }
        // SAFETY: описатель получен от CreateMutexW и закрывается один раз.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

/// Окно уже запущенного экземпляра — на передний план.
fn focus_existing() {
    let title = wide(TITLE);
    // SAFETY: строка завершается нулём; окно чужого процесса только показывается.
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

/// Программа уже открыта: до запроса прав администратора, чтобы не показывать окно UAC зря.
/// Мьютекс экземпляра с правами администратора обычному процессу недоступен, но отказ в доступе
/// тоже значит, что он есть.
pub fn already_running() -> bool {
    let name = wide(MUTEX);
    // SAFETY: имя завершается нулём; описатель закрывается сразу.
    let running = unsafe {
        let h = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
        if h.is_null() {
            GetLastError() == ERROR_ACCESS_DENIED
        } else {
            CloseHandle(h);
            true
        }
    };
    if running {
        focus_existing();
    }
    running
}

/// Первый экземпляр получает мьютекс. Второй выводит окно первого на передний план и завершается.
/// `wait` — перезапуск из программы: прежний экземпляр закрывается, его дожидаемся до 15 секунд.
pub fn single_instance(wait: bool) -> Option<Instance> {
    let name = wide(MUTEX);
    // SAFETY: имя завершается нулём; описатель закрывается в Drop или здесь же.
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        if h.is_null() {
            // Без мьютекса программа всё равно работает: защита от второго окна — удобство, не условие
            return Some(Instance(std::ptr::null_mut()));
        }
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return Some(Instance(h));
        }
        if wait {
            let r = WaitForSingleObject(h, 15_000);
            if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
                return Some(Instance(h));
            }
        }
        CloseHandle(h);
    }
    focus_existing();
    None
}

/// Сообщение об ошибке, после которой работа невозможна. У программы нет консоли, поэтому — окно Windows.
pub fn fatal(message: &str) {
    let (text, title) = (wide(message), wide(TITLE));
    // SAFETY: строки завершаются нулём и живут до конца вызова.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

/// Текст паники для сообщения об ошибке.
fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_string())).unwrap_or_else(|| "сбой окна программы".into())
}

/// Окно с OpenGL. Ошибка — текст: OpenGL не создан или драйвер упал при запуске.
fn run_gpu(engine: Engine) -> Result<(), String> {
    let options = super::options();
    let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        eframe::run_native(TITLE, options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx, engine)))))
    }));
    match started {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(panic) => Err(panic_text(panic.as_ref())),
    }
}

/// Окно программы. `software` — причина программной отрисовки (безопасный режим, нет OpenGL).
pub fn run(engine: Engine, software: Option<&'static str>) -> Result<(), String> {
    match software {
        None => run_gpu(engine),
        Some(reason) => {
            let mut builder = super::options().viewport;
            if let Some(pos) = super::centered(&builder) {
                builder = builder.with_position(pos);
            }
            let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                soft::run(builder, move |ctx: &egui::Context| {
                    let mut app = App::new(ctx, engine);
                    app.software = Some(reason);
                    app
                })
            }));
            started.unwrap_or_else(|panic| Err(panic_text(panic.as_ref())))
        }
    }
}
