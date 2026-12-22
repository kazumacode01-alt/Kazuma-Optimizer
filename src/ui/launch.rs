//! Запуск окна: выбор отрисовки, размер и место, один экземпляр программы, сообщение о неустранимой ошибке.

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
    let options = options();
    let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        eframe::run_native(TITLE, options, Box::new(|cc| {
            let app = App::new(&cc.egui_ctx, engine);
            app.check_release();
            Ok(Box::new(app))
        }))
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
            let mut builder = options().viewport;
            if let Some(pos) = centered(&builder) {
                builder = builder.with_position(pos);
            }
            let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                soft::run(builder, move |ctx: &egui::Context| {
                    let mut app = App::new(ctx, engine);
                    app.software = Some(reason);
                    app.check_release();
                    app
                })
            }));
            started.unwrap_or_else(|panic| Err(panic_text(panic.as_ref())))
        }
    }
}

pub fn options() -> eframe::NativeOptions {
    let size = 64;
    let icon = egui::IconData { rgba: crate::icon::rgba(size), width: size, height: size };
    // Окно помещается в рабочую область: на ноутбуках 1366×768 и в безопасном режиме экран меньше
    let (w, h) = work_area().map_or((1240.0, 820.0), |(_, _, w, h)| (w, h));
    let inner = [(w - 40.0).clamp(640.0, 1240.0), (h - 70.0).clamp(480.0, 820.0)];
    let min = [inner[0].min(900.0), inner[1].min(600.0)];
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(TITLE).with_inner_size(inner).with_min_inner_size(min).with_icon(std::sync::Arc::new(icon)),
        centered: true,
        ..Default::default()
    }
}

/// Положение окна по центру рабочей области основного монитора (в точках).
pub fn centered(builder: &egui::ViewportBuilder) -> Option<egui::Pos2> {
    let (x, y, w, h) = work_area()?;
    let size = builder.inner_size?;
    Some(egui::pos2(x + ((w - size.x) / 2.0).max(0.0), y + ((h - size.y - 32.0) / 2.0).max(0.0)))
}

/// Рабочая область основного монитора без панели задач, в точках: x, y, ширина, высота.
fn work_area() -> Option<(f32, f32, f32, f32)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, LOGPIXELSX, ReleaseDC};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
    let mut r = RECT::default();
    // SAFETY: функции только заполняют переданную структуру; контекст экрана освобождается.
    let (ok, dpi) = unsafe {
        let ok = SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut r).cast(), 0) != 0;
        let dc = GetDC(std::ptr::null_mut());
        let dpi = if dc.is_null() { 96 } else { GetDeviceCaps(dc, LOGPIXELSX as i32) };
        ReleaseDC(std::ptr::null_mut(), dc);
        (ok, dpi)
    };
    let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
    (ok && r.right > r.left && r.bottom > r.top).then(|| (r.left as f32 / scale, r.top as f32 / scale, (r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale))
}
