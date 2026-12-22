//! Службы, загрузчик (BCD), планировщик заданий и время.

use super::state::{BcdBackup, ServiceBackup, TaskBackup};
use super::{Engine, Level, Mode, Res};
use std::collections::BTreeMap;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::Restore::{BEGIN_SYSTEM_CHANGE, END_SYSTEM_CHANGE, MODIFY_SETTINGS, RESTOREPOINTINFOW, SRSetRestorePointW, STATEMGRSTATUS};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_SETMOUSE, SPI_SETMOUSESPEED, SPIF_SENDCHANGE, SystemParametersInfoW};

/// Местное время в виде 2026-12-13T16:04:05.
pub fn local_time() -> String {
    let mut t = SYSTEMTIME::default();
    // SAFETY: функция только заполняет переданную структуру.
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Смещение местного времени от UTC: «+05:00».
pub fn utc_offset() -> String {
    use windows_sys::Win32::System::SystemInformation::GetSystemTime;
    let (mut l, mut u) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: функции только заполняют переданные структуры.
    unsafe {
        GetLocalTime(&mut l);
        GetSystemTime(&mut u);
    }
    let mins = |t: &SYSTEMTIME| i32::from(t.wDay) * 1440 + i32::from(t.wHour) * 60 + i32::from(t.wMinute);
    let mut d = mins(&l) - mins(&u);
    // Переход через границу месяца
    if d > 14 * 60 {
        d -= 1440 * ((d + 720) / 1440);
    } else if d < -14 * 60 {
        d += 1440 * ((-d + 720) / 1440);
    }
    format!("{}{:02}:{:02}", if d < 0 { '-' } else { '+' }, d.abs() / 60, d.abs() % 60)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartType {
    Automatic,
    AutomaticDelayed,
    Manual,
    Disabled,
}

impl StartType {
    fn raw(self) -> (u32, bool) {
        match self {
            Self::Automatic => (2, false),
            Self::AutomaticDelayed => (2, true),
            Self::Manual => (3, false),
            Self::Disabled => (4, false),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceConfig {
    pub start: u32,
    pub delayed: bool,
}

/// Временная задача, через которую SYSTEM меняет защищённые задачи. Удаляется сразу после запуска.
const SYSTEM_RUNNER: &str = r"\KazumaOptimizer-SYSTEM";

fn service_key(name: &str) -> String {
    format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}")
}

/// Параметры записи загрузчика: «имя   значение». Заголовок и рамка отсеиваются сами.
fn parse_bcd(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let (name, value) = l.split_once("  ")?;
            let simple = name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(|c| c.is_ascii_alphanumeric());
            (simple && !value.trim().is_empty()).then(|| (name.to_ascii_lowercase(), value.trim().to_string()))
        })
        .collect()
}

/// Включена ли задача: у <Settings> свой <Enabled>, а у триггеров — другой. Нет элемента — включена.
fn parse_task(xml: &str) -> Option<bool> {
    let settings = &xml[xml.find("<Settings")?..];
    let settings = &settings[..settings.find("</Settings>")?];
    Some(!settings.contains("<Enabled>false</Enabled>"))
}

impl Engine {
    // ----- Службы -----

    pub fn service(&self, name: &str) -> Option<ServiceConfig> {
        let key = service_key(name);
        let start = self.reg_u32(&key, "Start")?;
        Some(ServiceConfig { start, delayed: self.reg_u32(&key, "DelayedAutostart") == Some(1) })
    }

    /// Работает ли служба или драйвер сейчас. `None` — не известно (нет такой службы или нет доступа).
    /// В режиме Test ответ берётся из `fakes` («svc:имя» = running / stopped).
    pub fn service_running(&self, name: &str) -> Option<bool> {
        if self.mode == Mode::Test {
            return match self.fakes.get(&format!("svc:{name}")).map(String::as_str) {
                Some("running") => Some(true),
                Some("stopped") => Some(false),
                _ => None,
            };
        }
        crate::sys::service_running(name)
    }

    fn change_service(&mut self, name: &str, start: u32, delayed: bool) -> Res {
        let arg = match (start, delayed) {
            (0, _) => "boot",
            (1, _) => "system",
            (3, _) => "demand",
            (4, _) => "disabled",
            (_, true) => "delayed-auto",
            _ => "auto",
        };
        let out = self.exec("sc", &["config", name, "start=", arg])?;
        if out.ok() && self.mode != Mode::Test {
            return Ok(());
        }
        // Запасной путь — реестр: служба увидит его после перезагрузки.
        // Копия значений не нужна: тип запуска уже сохранён в списке служб.
        let ctx = self.ctx.take();
        let key = service_key(name);
        let mut r = self.set_reg(&key, "Start", start);
        if r.is_ok() && start == 2 && (delayed || self.value_exists(&key, "DelayedAutostart")) {
            r = self.set_reg(&key, "DelayedAutostart", u32::from(delayed));
        }
        self.ctx = ctx;
        r
    }

    /// Отсутствующая служба — не ошибка: в разных версиях Windows набор служб разный.
    pub fn set_service_start(&mut self, name: &str, start: StartType) -> Res {
        self.assert_writable(&format!("служба {name}"))?;
        let Some(cfg) = self.service(name) else {
            self.log(Level::Info, format!("Служба {name} не найдена — пропуск"));
            return Ok(());
        };
        if let Some(c) = &mut self.ctx
            && c.services.iter().all(|s| s.name != name)
        {
            c.services.push(ServiceBackup { name: name.into(), start: cfg.start, delayed: cfg.delayed });
        }
        let (raw, delayed) = start.raw();
        self.change_service(name, raw, delayed)
    }

    /// Сохраняет тип запуска службы, которую меняет сама Windows в ответ на изменение твика:
    /// откат вернёт его, ничего не меняя сейчас.
    pub fn remember_service(&mut self, name: &str) {
        let Some(cfg) = self.service(name) else { return };
        if let Some(c) = &mut self.ctx
            && c.services.iter().all(|s| s.name != name)
        {
            c.services.push(ServiceBackup { name: name.into(), start: cfg.start, delayed: cfg.delayed });
        }
    }

    /// Служба могла быть уже остановлена, поэтому код возврата не проверяется.
    pub fn stop_service(&mut self, name: &str) -> Res {
        self.exec("net", &["stop", name, "/y"]).map(drop)
    }

    pub fn start_service(&mut self, name: &str) -> Res {
        self.exec("net", &["start", name]).map(drop)
    }

    pub(super) fn restore_service(&mut self, s: &ServiceBackup) -> Res {
        let Some(current) = self.service(&s.name) else { return Ok(()) };
        if current.start != s.start || (s.start == 2 && current.delayed != s.delayed) {
            self.change_service(&s.name, s.start, s.delayed)?;
        }
        // У службы «Вручную» флаг отложенного запуска не действует, но sc config при отключении его стирает.
        // Откат возвращает и его.
        if s.start != 2 && self.service(&s.name).is_some_and(|c| c.delayed != s.delayed) {
            let ctx = self.ctx.take();
            let r = self.set_reg(&service_key(&s.name), "DelayedAutostart", u32::from(s.delayed));
            self.ctx = ctx;
            r?;
        }
        Ok(())
    }

    // ----- Загрузчик -----

    /// Параметры текущей записи загрузчика. Читаются один раз и кешируются до первого изменения.
    pub fn bcd_values(&self) -> BTreeMap<String, String> {
        if let Some(c) = self.bcd_cache.borrow().as_ref() {
            return c.clone();
        }
        let text = match self.mode {
            Mode::Test => self.fakes.get("bcdedit /enum {current}").cloned().unwrap_or_default(),
            _ => super::process::run("bcdedit", &["/enum", "{current}"]).text,
        };
        let map = parse_bcd(&text);
        *self.bcd_cache.borrow_mut() = Some(map.clone());
        map
    }

    pub fn bcd(&self, name: &str) -> Option<String> {
        self.bcd_values().get(&name.to_ascii_lowercase()).cloned()
    }

    fn backup_bcd(&mut self, name: &str) {
        let value = self.bcd(name);
        if let Some(c) = &mut self.ctx
            && c.bcd.iter().all(|b| b.name != name)
        {
            c.bcd.push(BcdBackup { name: name.into(), existed: value.is_some(), value });
        }
    }

    pub fn set_bcd(&mut self, name: &str, value: &str) -> Res {
        self.assert_writable(&format!("загрузчик: {name}"))?;
        self.backup_bcd(name);
        *self.bcd_cache.borrow_mut() = None;
        self.exec_ok("bcdedit", &["/set", "{current}", name, value]).map(drop)
    }

    pub fn delete_bcd(&mut self, name: &str) -> Res {
        self.assert_writable(&format!("загрузчик: {name}"))?;
        if self.bcd(name).is_none() {
            return Ok(());
        }
        self.backup_bcd(name);
        *self.bcd_cache.borrow_mut() = None;
        self.exec_ok("bcdedit", &["/deletevalue", "{current}", name]).map(drop)
    }

    pub(super) fn restore_bcd(&mut self, b: &BcdBackup) -> Res {
        match (&b.value, b.existed) {
            (Some(v), true) => self.set_bcd(&b.name, v),
            _ => self.delete_bcd(&b.name),
        }
    }

    // ----- Планировщик заданий -----

    /// `None` — такой задачи в этой версии Windows нет.
    pub fn task_enabled(&mut self, path: &str) -> Option<bool> {
        if self.mode == Mode::Test {
            return match self.fakes.get(&format!("task:{path}")).map(String::as_str) {
                Some("absent") => None,
                Some("disabled") => Some(false),
                _ => Some(true),
            };
        }
        let out = self.query("schtasks", &["/query", "/tn", path, "/xml"]).ok()?;
        if out.ok() { parse_task(&out.text) } else { None }
    }

    pub(super) fn change_task(&mut self, path: &str, enabled: bool) -> Res {
        let switch = if enabled { "/enable" } else { "/disable" };
        // Часть задач Центра обновления и установки устройств меняет только SYSTEM: администраторам
        // их дескриптор даёт лишь чтение и запуск
        if let Err(why) = self.exec_ok("schtasks", &["/change", "/tn", path, switch]) {
            self.log(Level::Info, format!("{why}. Задача меняется от имени SYSTEM."));
            self.change_task_as_system(path, enabled).map_err(|e| format!("{why}. От имени SYSTEM: {e}"))?;
        }
        self.mark_task(path, enabled);
        Ok(())
    }

    fn mark_task(&mut self, path: &str, enabled: bool) {
        if self.mode == Mode::Test {
            self.fakes.insert(format!("task:{path}"), if enabled { "enabled" } else { "disabled" }.into());
        }
    }

    /// schtasks выполняет временная задача от имени SYSTEM, затем она удаляется. Итог проверяется по самой задаче.
    fn change_task_as_system(&mut self, path: &str, enabled: bool) -> Res {
        if path.contains('"') {
            return Err("недопустимое имя задачи".into());
        }
        let schtasks = super::process::system_root().join(r"System32\schtasks.exe");
        let command = format!("\"{}\" /change /tn \"{path}\" {}", schtasks.display(), if enabled { "/enable" } else { "/disable" });
        self.exec_ok("schtasks", &["/create", "/tn", SYSTEM_RUNNER, "/tr", &command, "/sc", "once", "/st", "00:00", "/ru", "SYSTEM", "/f"])?;
        // /i — без условий задачи: на ноутбуке от батареи она иначе не запустится
        let ran = self.exec_ok("schtasks", &["/run", "/i", "/tn", SYSTEM_RUNNER]).map(drop);
        let mut changed = false;
        if ran.is_ok() {
            if self.mode == Mode::Test {
                self.mark_task(path, enabled);
            }
            let started = std::time::Instant::now();
            while !changed && started.elapsed() < std::time::Duration::from_secs(10) {
                changed = self.task_enabled(path) == Some(enabled);
                if !changed {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        }
        if let Err(why) = self.exec_ok("schtasks", &["/delete", "/tn", SYSTEM_RUNNER, "/f"]) {
            self.log(Level::Warn, format!("Временная задача {SYSTEM_RUNNER} не удалена: {why}"));
        }
        ran?;
        if changed { Ok(()) } else { Err("состояние задачи не изменилось".into()) }
    }

    pub fn set_task(&mut self, path: &str, enabled: bool) -> Res {
        self.assert_writable(&format!("задача {path}"))?;
        let Some(was) = self.task_enabled(path) else { return Ok(()) };
        if let Some(c) = &mut self.ctx
            && c.tasks.iter().all(|t| t.path != path)
        {
            c.tasks.push(TaskBackup { path: path.into(), enabled: was });
        }
        if was == enabled {
            return Ok(());
        }
        self.change_task(path, enabled)
    }
}

impl Engine {
    // ----- Прочее -----

    /// Точка восстановления системы. Ошибка — защита системы выключена или точка уже создавалась сегодня.
    pub fn restore_point(&mut self, description: &str) -> Res {
        self.action("Точка восстановления", || {
            let mut text = [0u16; 256];
            for (d, s) in text.iter_mut().zip(description.encode_utf16().take(255)) {
                *d = s;
            }
            let mut info = RESTOREPOINTINFOW { dwEventType: BEGIN_SYSTEM_CHANGE, dwRestorePtType: MODIFY_SETTINGS, ..Default::default() };
            info.szDescription = text;
            let mut status = STATEMGRSTATUS::default();
            // SAFETY: структуры инициализированы и живут до конца вызовов; описание завершается нулём.
            unsafe {
                if SRSetRestorePointW(&info, &mut status) == 0 {
                    let code = { status.nStatus };
                    return Err(format!("точка восстановления не создана (код {code})"));
                }
                info.dwEventType = END_SYSTEM_CHANGE;
                info.llSequenceNumber = status.llSequenceNumber;
                SRSetRestorePointW(&info, &mut status);
            }
            Ok(())
        })
        .map(drop)
    }

    /// Применяет настройки мыши из реестра сразу, без повторного входа в систему.
    pub fn apply_mouse(&mut self) -> Res {
        const MOUSE: &str = r"HKCU\Control Panel\Mouse";
        let num = |e: &Self, n: &str, d: u32| e.reg(MOUSE, n).and_then(|v| v.as_u32()).unwrap_or(d);
        let mut accel = [num(self, "MouseThreshold1", 6), num(self, "MouseThreshold2", 10), num(self, "MouseSpeed", 1)];
        let speed = num(self, "MouseSensitivity", 10) as usize;
        self.action("Настройки мыши (SystemParametersInfo)", || {
            // SAFETY: массив из трёх чисел — формат SPI_SETMOUSE; скорость передаётся самим указателем.
            unsafe {
                SystemParametersInfoW(SPI_SETMOUSE, 0, accel.as_mut_ptr().cast(), SPIF_SENDCHANGE);
                SystemParametersInfoW(SPI_SETMOUSESPEED, 0, speed as *mut _, SPIF_SENDCHANGE);
            }
            Ok(())
        })
        .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bcdedit_in_any_language() {
        let m = parse_bcd(
            "\r\nЗагрузка Windows\r\n-------------------\r\nидентификатор           {current}\r\n\
             device                  partition=C:\r\nhypervisorlaunchtype    Auto\r\nuseplatformclock        Yes\r\n",
        );
        assert_eq!(m.get("hypervisorlaunchtype").map(String::as_str), Some("Auto"));
        assert_eq!(m.get("useplatformclock").map(String::as_str), Some("Yes"));
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn task_state_ignores_triggers() {
        let xml = |s: &str| format!("<Task><Triggers><T><Enabled>false</Enabled></T></Triggers><Settings>{s}</Settings></Task>");
        assert_eq!(parse_task(&xml("<Hidden>true</Hidden>")), Some(true));
        assert_eq!(parse_task(&xml("<Enabled>false</Enabled>")), Some(false));
        assert_eq!(parse_task("ERROR"), None);
    }
}
