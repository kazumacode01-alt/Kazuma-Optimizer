//! Схемы электропитания через powrprof.dll: сотни параметров меняются за доли секунды, без сотен вызовов powercfg.

use super::{Engine, Level, Mode, Res};
use windows_sys::Win32::System::Power::{
    PowerDeleteScheme, PowerDuplicateScheme, PowerReadACValueIndex, PowerReadDCValueIndex, PowerRestoreDefaultPowerSchemes,
    PowerSetActiveScheme, PowerWriteACValueIndex, PowerWriteDCValueIndex, PowerWriteDescription, PowerWriteFriendlyName,
};
use windows_sys::core::GUID;

pub const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
pub const POWER_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
pub const ULTIMATE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";
pub const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
pub const IDLE_DISABLE: &str = "5d76a2ca-e8c0-402f-a133-2158492d58ad";

const SCHEMES: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";

/// «381b4222-f694-…» → GUID.
pub fn guid(s: &str) -> Option<GUID> {
    let hex: String = s.trim_matches(['{', '}']).chars().filter(|c| *c != '-').collect();
    (hex.len() == 32).then(|| u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)).flatten()
}

/// Значение одного параметра схемы: от сети и от батареи.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerValue {
    pub sub: &'static str,
    pub setting: &'static str,
    pub ac: u32,
    pub dc: u32,
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// Для схем Windows в реестре лежит ссылка на ресурс, а не имя.
fn known_name(guid: &str) -> Option<&'static str> {
    Some(match guid {
        BALANCED => "Сбалансированная",
        HIGH_PERFORMANCE => "Высокая производительность",
        POWER_SAVER => "Экономия энергии",
        ULTIMATE => "Максимальная производительность",
        _ => return None,
    })
}

impl Engine {
    /// Активная схема: GUID и имя.
    pub fn active_scheme(&self) -> Option<(String, String)> {
        let id = match self.mode {
            // В песочнице схемы изображаются записями в `fakes`: настоящие не трогаются
            Mode::Test => self.fakes.get("power:active")?.clone(),
            _ => self.reg_str(SCHEMES, "ActivePowerScheme")?.to_lowercase(),
        };
        Some((id.clone(), self.scheme_name(&id)))
    }

    pub fn scheme_name(&self, id: &str) -> String {
        let raw = match self.mode {
            Mode::Test => self.fakes.get(&format!("power:name:{id}")).cloned().unwrap_or_default(),
            _ => self.reg_str(&format!(r"{SCHEMES}\{id}"), "FriendlyName").unwrap_or_default(),
        };
        if raw.starts_with('@') || raw.is_empty() {
            return known_name(id).map_or_else(|| format!("Схема {}", &id[..8.min(id.len())]), String::from);
        }
        raw
    }

    /// Все схемы: GUID в нижнем регистре.
    pub fn power_schemes(&self) -> Vec<String> {
        if self.mode == Mode::Test {
            return [BALANCED, HIGH_PERFORMANCE, POWER_SAVER].map(String::from).to_vec();
        }
        self.subkeys(SCHEMES).into_iter().map(|s| s.to_lowercase()).filter(|s| guid(s).is_some()).collect()
    }

    /// Значение параметра схемы, `None` — такого параметра на этом компьютере нет.
    pub fn power_value(&self, scheme: &str, sub: &str, setting: &str) -> Option<(u32, u32)> {
        if self.mode == Mode::Test {
            let v = self.fakes.get(&format!("power:{scheme}:{setting}"))?;
            let (ac, dc) = v.split_once(',')?;
            return Some((ac.parse().ok()?, dc.parse().ok()?));
        }
        let (s, g, p) = (guid(scheme)?, guid(sub)?, guid(setting)?);
        let (mut ac, mut dc) = (0u32, 0u32);
        // SAFETY: GUID и выходные значения — локальные переменные, живущие до конца вызова.
        let ok = unsafe {
            PowerReadACValueIndex(std::ptr::null_mut(), &s, &g, &p, &mut ac) == 0
                && PowerReadDCValueIndex(std::ptr::null_mut(), &s, &g, &p, &mut dc) == 0
        };
        ok.then_some((ac, dc))
    }

    fn power_call(&mut self, line: &str, f: impl FnOnce() -> u32) -> Res {
        if self.mode == Mode::Test {
            self.calls.push(format!("POWER {line}"));
            return Ok(());
        }
        self.assert_writable(line)?;
        match f() {
            0 => {
                self.log(Level::Change, format!("POWER {line}"));
                Ok(())
            }
            code => Err(format!("Электропитание: {line} — ошибка {code}")),
        }
    }

    pub fn power_restore_defaults(&mut self) -> Res {
        if self.mode == Mode::Test {
            self.fakes.retain(|k, _| !k.starts_with("power:name:"));
            self.fakes.insert("power:active".into(), BALANCED.into());
        }
        // SAFETY: функция без параметров.
        self.power_call("restore defaults", || unsafe { PowerRestoreDefaultPowerSchemes() })
    }

    /// Копия схемы с заданным GUID (нужна, если «Высокой производительности» нет, как при Modern Standby).
    pub fn power_duplicate(&mut self, from: &str, to: &str) -> Res {
        let (Some(src), Some(mut dst)) = (guid(from), guid(to)) else { return Err("Неверный GUID схемы".into()) };
        // SAFETY: указатель на GUID назначения задан — функция пишет схему с этим GUID и не выделяет память.
        self.power_call(&format!("duplicate {from} {to}"), || unsafe {
            let mut p: *mut GUID = &mut dst;
            PowerDuplicateScheme(std::ptr::null_mut(), &src, &mut p)
        })
    }

    pub fn power_rename(&mut self, scheme: &str, name: &str, description: &str) -> Res {
        let s = guid(scheme).ok_or("Неверный GUID схемы")?;
        if self.mode == Mode::Test {
            self.fakes.insert(format!("power:name:{scheme}"), name.into());
        }
        let (n, d) = (utf16z(name), utf16z(description));
        // SAFETY: буферы с завершающим нулём, размер передан честно.
        self.power_call(&format!("rename {scheme} «{name}»"), || unsafe {
            let r = PowerWriteFriendlyName(std::ptr::null_mut(), &s, std::ptr::null(), std::ptr::null(), n.as_ptr(), n.len() as u32);
            if r != 0 { r } else { PowerWriteDescription(std::ptr::null_mut(), &s, std::ptr::null(), std::ptr::null(), d.as_ptr(), d.len() as u32) }
        })
    }

    /// Пишет набор значений. Параметров, которых нет на этом компьютере, пропускаются — как у powercfg.
    pub fn power_set(&mut self, scheme: &str, values: &[PowerValue]) -> Res {
        let s = guid(scheme).ok_or("Неверный GUID схемы")?;
        self.power_call(&format!("{scheme}: параметров {}", values.len()), || {
            for v in values {
                let (Some(g), Some(p)) = (guid(v.sub), guid(v.setting)) else { continue };
                // SAFETY: GUID — локальные переменные; функции только пишут значения схемы.
                unsafe {
                    PowerWriteACValueIndex(std::ptr::null_mut(), &s, &g, &p, v.ac);
                    PowerWriteDCValueIndex(std::ptr::null_mut(), &s, &g, &p, v.dc);
                }
            }
            0
        })
    }

    pub fn power_activate(&mut self, scheme: &str) -> Res {
        let s = guid(scheme).ok_or("Неверный GUID схемы")?;
        if self.mode == Mode::Test {
            self.fakes.insert("power:active".into(), scheme.into());
        }
        // SAFETY: GUID — локальная переменная.
        self.power_call(&format!("setactive {scheme}"), || unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &s) })
    }

    pub fn power_delete(&mut self, scheme: &str) -> Res {
        let s = guid(scheme).ok_or("Неверный GUID схемы")?;
        // SAFETY: GUID — локальная переменная.
        self.power_call(&format!("delete {scheme}"), || unsafe { PowerDeleteScheme(std::ptr::null_mut(), &s) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_guids() {
        let g = guid(BALANCED).unwrap();
        assert_eq!((g.data1, g.data2, g.data3), (0x381b4222, 0xf694, 0x41f0));
        assert_eq!(g.data4, [0x96, 0x85, 0xff, 0x5b, 0xb2, 0x60, 0xdf, 0x2e]);
        assert!(guid("{8C5E7FDA-E8BF-4A96-9A85-A6E23A8C635C}").is_some());
        assert!(guid("nope").is_none());
    }
}
