//! Окно без OpenGL: кадр egui рисует процессор, а на экран его выводит GDI.
//!
//! В безопасном режиме Windows работает видеоадаптер Microsoft Basic Display без драйвера видеокарты,
//! и OpenGL там только программный, версии 1.1. egui_glow требует OpenGL 2.0, поэтому обычное окно
//! в безопасном режиме не открывается. Здесь тот же интерфейс рисуется без видеокарты.

use super::App;
use super::raster::{Canvas, Renderer};
use eframe::egui::{self, ViewportCommand, ViewportId};
use egui_winit::winit;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

/// Анимации в программном режиме — не чаще 30 кадров в секунду: процессор нужен и самой программе.
const FRAME: Duration = Duration::from_millis(33);

/// Когда перерисовать окно (просьба egui из любого потока).
struct Wake(Instant);

type MakeApp = Box<dyn FnOnce(&egui::Context) -> App>;

struct Shell {
    ctx: egui::Context,
    builder: egui::ViewportBuilder,
    make: Option<MakeApp>,
    app: Option<App>,
    window: Option<Arc<Window>>,
    state: Option<egui_winit::State>,
    info: egui::ViewportInfo,
    renderer: Renderer,
    canvas: Canvas,
    next: Option<Instant>,
    last: Instant,
    error: Option<String>,
}

/// Открывает окно с программной отрисовкой и ждёт его закрытия.
pub fn run(builder: egui::ViewportBuilder, make: impl FnOnce(&egui::Context) -> App + 'static) -> Result<(), String> {
    let event_loop = EventLoop::<Wake>::with_user_event().build().map_err(|e| format!("Цикл событий окна не создан: {e}"))?;
    let proxy = Mutex::new(event_loop.create_proxy());
    let ctx = egui::Context::default();
    ctx.set_request_repaint_callback(move |info| {
        if let Ok(p) = proxy.lock() {
            let _ = p.send_event(Wake(Instant::now() + info.delay));
        }
    });
    let mut shell = Shell {
        ctx,
        builder,
        make: Some(Box::new(make)),
        app: None,
        window: None,
        state: None,
        info: egui::ViewportInfo::default(),
        renderer: Renderer::default(),
        canvas: Canvas::default(),
        next: None,
        last: Instant::now(),
        error: None,
    };
    event_loop.run_app(&mut shell).map_err(|e| format!("Окно завершилось с ошибкой: {e}"))?;
    shell.error.map_or(Ok(()), Err)
}

impl Shell {
    fn paint(&mut self, event_loop: &ActiveEventLoop, window: &Window) {
        let (Some(app), Some(state)) = (self.app.as_mut(), self.state.as_mut()) else { return };
        egui_winit::update_viewport_info(&mut self.info, &self.ctx, window, false);
        let mut raw = state.take_egui_input(window);
        raw.viewports = std::iter::once((ViewportId::ROOT, self.info.clone())).collect();
        let out = self.ctx.run_ui(raw, |ui| app.show(ui));
        self.info.events.clear();
        state.handle_platform_output(window, out.platform_output);
        if let Some(vo) = out.viewport_output.get(&ViewportId::ROOT) {
            if vo.commands.contains(&ViewportCommand::Close) {
                event_loop.exit();
                return;
            }
            let mut actions = vec![];
            egui_winit::process_viewport_commands(&self.ctx, &mut self.info, vo.commands.iter().cloned(), window, &mut actions);
        }
        // Текстуры нужны и свёрнутому окну: следующие кадры дописывают их по частям
        self.renderer.set_textures(&out.textures_delta);
        let size = window.inner_size();
        if size.width > 0 && size.height > 0 {
            let primitives = self.ctx.tessellate(out.shapes, out.pixels_per_point);
            self.canvas.resize(size.width as usize, size.height as usize);
            self.renderer.paint(&mut self.canvas, super::theme::BG, &primitives, out.pixels_per_point);
            present(window, &self.canvas);
        }
        self.renderer.free_textures(out.textures_delta);
        self.last = Instant::now();
    }
}

impl ApplicationHandler<Wake> for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let window = match egui_winit::create_window(&self.ctx, event_loop, &self.builder) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.error = Some(format!("Окно не создано: {e}"));
                event_loop.exit();
                return;
            }
        };
        let state = egui_winit::State::new(self.ctx.clone(), ViewportId::ROOT, event_loop, Some(window.scale_factor() as f32), window.theme(), Some(8192));
        egui_winit::update_viewport_info(&mut self.info, &self.ctx, &window, true);
        if let Some(make) = self.make.take() {
            self.app = Some(make(&self.ctx));
        }
        window.request_redraw();
        self.state = Some(state);
        self.window = Some(window);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else { return };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => self.paint(event_loop, &window),
            other => {
                if let Some(state) = self.state.as_mut()
                    && state.on_window_event(&window, &other).repaint
                {
                    window.request_redraw();
                }
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, Wake(when): Wake) {
        // Анимации не чаще FRAME; ввод перерисовывается сразу через on_window_event
        let when = when.max(self.last + FRAME);
        self.next = Some(self.next.map_or(when, |n| n.min(when)));
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        match self.next {
            Some(t) if t <= Instant::now() => {
                self.next = None;
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(t) => event_loop.set_control_flow(ControlFlow::WaitUntil(t)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

/// Кадр на экран: 32-битный DIB сверху вниз.
fn present(window: &Window, canvas: &Canvas) {
    use windows_sys::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, ReleaseDC, SetDIBitsToDevice};
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
    let hwnd = h.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: canvas.width as i32,
        biHeight: -(canvas.height as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..Default::default()
    };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    // SAFETY: окно живо (им владеет цикл событий), буфер размером width × height пикселей по 4 байта,
    // контекст устройства освобождается в том же вызове.
    unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return;
        }
        SetDIBitsToDevice(dc, 0, 0, canvas.width as u32, canvas.height as u32, 0, 0, 0, canvas.height as u32, canvas.pixels.as_ptr().cast(), &info, DIB_RGB_COLORS);
        ReleaseDC(hwnd, dc);
    }
}

/// Есть ли аппаратный OpenGL: формат пикселей от драйвера видеокарты, а не программный «GDI Generic».
pub fn hardware_opengl() -> bool {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
    use windows_sys::Win32::Graphics::OpenGL::{
        ChoosePixelFormat, DescribePixelFormat, PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW, PFD_GENERIC_ACCELERATED, PFD_GENERIC_FORMAT,
        PFD_SUPPORT_OPENGL, PFD_TYPE_RGBA, PIXELFORMATDESCRIPTOR,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW};
    let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
    // SAFETY: временное невидимое окно системного класса STATIC; контекст и окно освобождаются здесь же.
    unsafe {
        let hwnd = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), WS_OVERLAPPEDWINDOW, 0, 0, 16, 16, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
        if hwnd.is_null() {
            return false;
        }
        let dc = GetDC(hwnd);
        let wanted = PIXELFORMATDESCRIPTOR {
            nSize: size_of::<PIXELFORMATDESCRIPTOR>() as u16,
            nVersion: 1,
            dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
            iPixelType: PFD_TYPE_RGBA,
            cColorBits: 32,
            ..Default::default()
        };
        let mut found = PIXELFORMATDESCRIPTOR::default();
        let format = if dc.is_null() { 0 } else { ChoosePixelFormat(dc, &wanted) };
        let described = format > 0 && DescribePixelFormat(dc, format, size_of::<PIXELFORMATDESCRIPTOR>() as u32, &mut found) > 0;
        if !dc.is_null() {
            ReleaseDC(hwnd, dc);
        }
        DestroyWindow(hwnd);
        described && (found.dwFlags & PFD_GENERIC_FORMAT == 0 || found.dwFlags & PFD_GENERIC_ACCELERATED != 0)
    }
}
