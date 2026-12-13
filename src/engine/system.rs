//! Службы, загрузчик (BCD), планировщик заданий и время.

use super::state::{BcdBackup, ServiceBackup, TaskBackup};
use super::{Engine, Level, Mode, Res};
use std::collections::BTreeMap;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// Местное время в виде 2026-12-13T16:04:05.
pub fn local_time() -> String {
    let mut t = SYSTEMTIME::default();
    // SAFETY: функция только заполняет переданную структуру.
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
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

    /// Служба могла быть уже остановлена, поэтому код возврата не проверяется.
    pub fn stop_service(&mut self, name: &str) -> Res {
        self.exec("net", &["stop", name, "/y"]).map(drop)
    }

    pub fn start_service(&mut self, name: &str) -> Res {
        self.exec("net", &["start", name]).map(drop)
    }

    pub(super) fn restore_service(&mut self, s: &ServiceBackup) -> Res {
        if self.service(&s.name).is_none() {
            return Ok(());
        }
        self.change_service(&s.name, s.start, s.delayed)
    }

    // ----- Загрузчик -----

    pub fn bcd_values(&mut self) -> &BTreeMap<String, String> {
        if self.bcd_cache.is_none() {
            let out = self.query("bcdedit", &["/enum", "{current}"]).unwrap_or_default();
            self.bcd_cache = Some(parse_bcd(&out.text));
        }
        self.bcd_cache.get_or_insert_default()
    }

    pub fn bcd(&mut self, name: &str) -> Option<String> {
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
        self.bcd_cache = None;
        self.exec_ok("bcdedit", &["/set", "{current}", name, value]).map(drop)
    }

    pub fn delete_bcd(&mut self, name: &str) -> Res {
        self.assert_writable(&format!("загрузчик: {name}"))?;
        if self.bcd(name).is_none() {
            return Ok(());
        }
        self.backup_bcd(name);
        self.bcd_cache = None;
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
        self.exec_ok("schtasks", &["/change", "/tn", path, switch])?;
        if self.mode == Mode::Test {
            self.fakes.insert(format!("task:{path}"), if enabled { "enabled" } else { "disabled" }.into());
        }
        Ok(())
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
