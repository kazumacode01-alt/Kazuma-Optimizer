//! Мышь и клавиатура: к какому USB-контроллеру подключены и как часто мышь на самом деле отправляет данные.
//! Только чтение.

use crate::pnp;
use std::collections::HashMap;
use std::time::Instant;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, GetRegisteredRawInputDevices, HRAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_HEADER, RIDEV_INPUTSINK, RIDEV_REMOVE, RIDI_DEVICENAME,
    RegisterRawInputDevices,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, SetTimer, WM_INPUT, WM_TIMER,
};

/// Мышь, клавиатура или приёмник, который отдаёт и то и другое.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peripheral {
    pub name: String,
    pub mouse: bool,
    pub keyboard: bool,
    /// Контроллер PCI, к которому ведёт порт: «PCI\VEN_1022&DEV_1639…\4&…».
    pub controller: String,
}

impl Peripheral {
    /// «мышь G PRO X», «мышь и клавиатура USB Receiver».
    pub fn label(&self) -> String {
        let what = match (self.mouse, self.keyboard) {
            (true, true) => "мышь и клавиатура",
            (true, false) => "мышь",
            _ => "клавиатура",
        };
        format!("{what} {}", self.name).trim_end().to_string()
    }
}

/// Само устройство среди узлов дерева: не интерфейс («&MI_00») и не концентратор над ним. Мышь по Bluetooth —
/// узел «BTH…».
fn itself(tree: &[String]) -> Option<&String> {
    tree.iter().find(|id| {
        let id = id.to_uppercase();
        id.starts_with(r"USB\VID_") && !id.contains("&MI_") || id.starts_with("BTH")
    })
}

/// Подключённые по USB и Bluetooth мыши и клавиатуры.
pub fn peripherals() -> Vec<Peripheral> {
    let mut found: Vec<(String, Peripheral)> = vec![];
    for (class, mouse) in [(pnp::MOUSE, true), (pnp::KEYBOARD, false)] {
        for id in pnp::present(class) {
            let tree = pnp::ancestors(&id);
            let (Some(device), Some(controller)) = (itself(&tree), tree.iter().find(|x| x.to_uppercase().starts_with(r"PCI\"))) else { continue };
            let at = found.iter().position(|(d, _)| d == device).unwrap_or_else(|| {
                let name = pnp::bus_name(device).or_else(|| pnp::name(device)).unwrap_or_default();
                found.push((device.clone(), Peripheral { name, controller: controller.clone(), ..Peripheral::default() }));
                found.len() - 1
            });
            let p = &mut found[at].1;
            p.mouse |= mouse;
            p.keyboard |= !mouse;
        }
    }
    found.into_iter().map(|x| x.1).collect()
}

/// Измеренная частота мыши.
#[derive(Clone, Debug, PartialEq)]
pub struct Polling {
    pub name: String,
    /// Сообщений в секунду в самые быстрые четверть секунды.
    pub hz: f64,
    pub events: usize,
}

/// Частота по времени сообщений: наибольшее их число за четверть секунды. Среднее за всё время занижает
/// результат: неподвижная мышь ничего не отправляет.
fn peak(times: &[f64]) -> f64 {
    const WINDOW: f64 = 0.25;
    let (mut from, mut best) = (0, 0);
    for (i, t) in times.iter().enumerate() {
        while t - times[from] > WINDOW {
            from += 1;
        }
        best = best.max(i - from);
    }
    best as f64 / WINDOW
}

/// Ближайшая стандартная частота, если измеренная отличается от неё не больше чем на 15 %.
pub fn standard(hz: f64) -> Option<u32> {
    [125u32, 250, 500, 1000, 2000, 4000, 8000].into_iter().find(|s| (hz / f64::from(*s) - 1.0).abs() <= 0.15)
}

/// Имя устройства Raw Input («\\?\HID#VID_046D…#7&…#{класс}») → узел дерева устройств.
fn instance(raw: &str) -> Option<String> {
    let id = raw.trim_start_matches(r"\\?\").rsplit_once('#')?.0;
    Some(id.replace('#', r"\"))
}

fn device_name(handle: HANDLE) -> Option<String> {
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    // SAFETY: длина буфера передана в символах, как требует RIDI_DEVICENAME.
    let n = unsafe { GetRawInputDeviceInfoW(handle, RIDI_DEVICENAME, buf.as_mut_ptr().cast(), &mut len) };
    if n == 0 || n == u32::MAX {
        return None;
    }
    let raw = String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0)?]);
    let id = instance(&raw)?;
    let tree = pnp::ancestors(&id);
    itself(&tree).and_then(|d| pnp::bus_name(d).or_else(|| pnp::name(d))).or_else(|| pnp::name(&id))
}

fn mouse(flags: u32, window: windows_sys::Win32::Foundation::HWND) -> RAWINPUTDEVICE {
    RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: flags, hwndTarget: window }
}

/// Считает сообщения мыши `seconds` секунд. `None` — мышь не двигали. Подписка окна программы на ввод
/// возвращается после замера.
pub fn polling(seconds: u64) -> Option<Polling> {
    const SIZE: u32 = size_of::<RAWINPUTDEVICE>() as u32;
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let mut events: HashMap<usize, Vec<f64>> = HashMap::new();
    // SAFETY: окно только для сообщений создаётся и уничтожается в этом потоке; размеры структур и буферов
    // переданы честно, строка класса завершается нулём.
    unsafe {
        let window = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
        if window.is_null() {
            return None;
        }
        let mut count = 16u32;
        let mut before = [mouse(0, std::ptr::null_mut()); 16];
        let known = GetRegisteredRawInputDevices(before.as_mut_ptr(), &mut count, SIZE);
        let before = (known != u32::MAX).then(|| before[..known as usize].iter().find(|d| d.usUsagePage == 1 && d.usUsage == 2).copied()).flatten();
        if RegisterRawInputDevices(&mouse(RIDEV_INPUTSINK, window), 1, SIZE) != 0 {
            SetTimer(window, 1, (seconds * 1000) as u32, None);
            let started = Instant::now();
            let mut m: MSG = std::mem::zeroed();
            while GetMessageW(&mut m, window, 0, 0) > 0 && m.message != WM_TIMER {
                if m.message == WM_INPUT {
                    let mut head: RAWINPUTHEADER = std::mem::zeroed();
                    let mut len = size_of::<RAWINPUTHEADER>() as u32;
                    if GetRawInputData(m.lParam as HRAWINPUT, RID_HEADER, (&raw mut head).cast(), &mut len, size_of::<RAWINPUTHEADER>() as u32) != u32::MAX {
                        events.entry(head.hDevice as usize).or_default().push(started.elapsed().as_secs_f64());
                    }
                }
                DispatchMessageW(&m);
            }
            RegisterRawInputDevices(&before.unwrap_or_else(|| mouse(RIDEV_REMOVE, std::ptr::null_mut())), 1, SIZE);
        }
        DestroyWindow(window);
    }
    let (device, times) = events.into_iter().max_by_key(|(_, t)| t.len()).filter(|(_, t)| t.len() >= 50)?;
    Some(Polling { name: device_name(device as HANDLE).unwrap_or_else(|| "мышь".into()), hz: peak(&times), events: times.len() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polling_rate_ignores_pauses() {
        // Секунда движения на 1000 Гц, пауза, снова движение
        let times: Vec<f64> = (0..1000).map(|i| f64::from(i) / 1000.0).chain((0..500).map(|i| 3.0 + f64::from(i) / 1000.0)).collect();
        assert_eq!(standard(peak(&times)), Some(1000));
        let slow: Vec<f64> = (0..300).map(|i| f64::from(i) / 125.0).collect();
        assert_eq!(standard(peak(&slow)), Some(125));
        assert_eq!(peak(&[]), 0.0);
        assert_eq!(standard(700.0), None);
    }

    #[test]
    fn raw_input_name_leads_to_the_device_tree() {
        assert_eq!(instance(r"\\?\HID#VID_046D&PID_C547&MI_00#7&1a2b&0&0000#{378de44c-56ef-11d1-bc8c-00a0c91405dd}").as_deref(), Some(r"HID\VID_046D&PID_C547&MI_00\7&1a2b&0&0000"));
        let tree = [r"USB\VID_1&PID_2&MI_00\6", r"USB\VID_1&PID_2\5", r"USB\VID_9&PID_9\hub", r"USB\ROOT_HUB30\4", r"PCI\VEN_1022"].map(String::from);
        assert_eq!(itself(&tree).unwrap(), r"USB\VID_1&PID_2\5");
        assert_eq!(Peripheral { name: "Receiver".into(), mouse: true, keyboard: true, ..Default::default() }.label(), "мышь и клавиатура Receiver");
    }

    /// Мыши и клавиатуры этого компьютера; без движения мыши частоты нет.
    #[test]
    #[ignore = "читает настоящую систему"]
    fn input_of_this_computer() {
        for p in peripherals() {
            println!("{} -> {}", p.label(), p.controller);
        }
        println!("{:?}", polling(3));
    }
}
