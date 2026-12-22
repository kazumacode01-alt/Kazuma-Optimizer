//! Схемы электропитания через powrprof.dll: параметры меняются за доли секунды, без вызовов powercfg.

use super::{Engine, Level, Mode, Res};
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Power::{
    ACCESS_SCHEME, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING, PowerDeleteScheme, PowerEnumerate, PowerReadACValueIndex,
    PowerReadDCValueIndex, PowerRestoreDefaultPowerSchemes, PowerSetActiveScheme, PowerSettingRegisterNotification,
    PowerSettingUnregisterNotification, PowerWriteACValueIndex, PowerWriteDCValueIndex,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_POWERSETTINGCHANGE};
use windows_sys::core::GUID;

pub const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
pub const POWER_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
pub const ULTIMATE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

/// Управление прерываниями. Прежние версии программы записывали в схему режим 4 и нулевую целевую загрузку.
const STEERING: &str = "48672f38-7a9a-4bb2-8bf8-3d85be19de4e";
const STEERING_MODE: &str = "2bfc24f9-5ea2-4801-8213-3dbae01aa39d";
/// «Блокировать маршрутизацию прерываний»: в этом режиме ядро загрузку не считает.
const STEERING_LOCKED: u32 = 4;
/// «Целевая загрузка», в десятых долях процента. Заводское значение — 50.
const STEERING_LOAD: &str = "73cde64d-d720-4bb2-a860-c755afe77ef2";
const STEERING_LOAD_DEFAULT: u32 = 50;

const SCHEMES: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";

/// «381b4222-f694-…» → GUID.
pub fn guid(s: &str) -> Option<GUID> {
    let hex: String = s.trim_matches(['{', '}']).chars().filter(|c| *c != '-').collect();
    (hex.len() == 32).then(|| u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)).flatten()
}

/// GUID → «381b4222-f694-…».
fn guid_text(g: &GUID) -> String {
    let d = g.data4;
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}

/// Значение параметра, с которым сейчас работает ядро Windows. Запись в схему доходит до него позже:
/// изменения разбирает отдельный поток. `None` — Windows не ответила.
fn kernel_value(setting: &str) -> Option<u32> {
    const NONE: u64 = u64::MAX;
    static LAST: AtomicU64 = AtomicU64::new(NONE);
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    /// Текущее значение приходит сразу после подписки.
    unsafe extern "system" fn received(_: *const c_void, kind: u32, data: *const c_void) -> u32 {
        if kind == PBT_POWERSETTINGCHANGE && !data.is_null() {
            let data = data.cast::<POWERBROADCAST_SETTING>();
            // SAFETY: Windows передаёт структуру с DataLength байтами данных; число занимает четыре байта.
            unsafe {
                if (*data).DataLength == 4 {
                    LAST.store(u64::from((&raw const (*data).Data).cast::<u32>().read_unaligned()), Ordering::SeqCst);
                }
            }
        }
        0
    }

    let id = guid(setting)?;
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    LAST.store(NONE, Ordering::SeqCst);
    let mut subscriber = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(received), Context: std::ptr::null_mut() };
    let mut handle: *mut c_void = std::ptr::null_mut();
    // SAFETY: GUID и описание подписки живут до её снятия, обработчик пишет только в статическую переменную.
    if unsafe { PowerSettingRegisterNotification(&id, DEVICE_NOTIFY_CALLBACK, (&raw mut subscriber).cast(), &mut handle) } != 0 {
        return None;
    }
    let started = Instant::now();
    while LAST.load(Ordering::SeqCst) == NONE && started.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(10));
    }
    // SAFETY: подписка создана выше и снимается один раз.
    unsafe { PowerSettingUnregisterNotification(handle as _) };
    u32::try_from(LAST.load(Ordering::SeqCst)).ok()
}

/// Значение одного параметра схемы: от сети и от батареи.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerValue {
    pub sub: &'static str,
    pub setting: &'static str,
    pub ac: u32,
    pub dc: u32,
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

    /// Схемы, которые показывает Windows (как `powercfg /list`): GUID в нижнем регистре.
    /// Разделы реестра для этого не годятся: там же лежат накладки «Режима питания» из «Параметров»,
    /// и удаление накладки ломает этот переключатель.
    pub fn power_schemes(&self) -> Vec<String> {
        if self.mode == Mode::Test {
            let list = self.fakes.get("power:schemes").cloned().unwrap_or_else(|| [BALANCED, HIGH_PERFORMANCE, POWER_SAVER].join(","));
            return list.split(',').filter(|s| !s.is_empty()).map(String::from).collect();
        }
        let mut out = vec![];
        for index in 0..64 {
            let mut g = GUID::from_u128(0);
            let mut size = size_of::<GUID>() as u32;
            // SAFETY: буфер — один GUID, его размер передан; перечисляются только схемы.
            let status = unsafe { PowerEnumerate(std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), ACCESS_SCHEME, index, (&raw mut g).cast(), &mut size) };
            if status != 0 {
                break;
            }
            out.push(guid_text(&g));
        }
        out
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
        self.checkpoint()?;
        match f() {
            0 => {
                self.log(Level::Change, format!("POWER {line}"));
                Ok(())
            }
            code => Err(format!("Электропитание: {line} — ошибка {code}")),
        }
    }

    /// Целевая загрузка, с которой работает ядро. `None` — такого параметра нет.
    fn steering_load_in_kernel(&self) -> Option<u32> {
        match self.mode {
            Mode::Test => self.fakes.get("power:kernel:load")?.parse().ok(),
            _ => kernel_value(STEERING_LOAD),
        }
    }

    /// Убирает нулевую целевую загрузку до того, как изменится режим управления прерываниями.
    ///
    /// Ядро Windows делит на целевую загрузку без проверки (PpmParkSteerInterrupts), а новый режим получает
    /// раньше новой загрузки. Смена схемы или возврат заводских значений при нулевой загрузке — синий экран
    /// 0x7E. Поэтому сначала ядро получает обычную загрузку при запертой маршрутизации, и только после
    /// подтверждения схему можно менять.
    fn power_clear_zero_load(&mut self) -> Res {
        let normal = |zero: u32| if zero == 0 { STEERING_LOAD_DEFAULT } else { zero };
        for scheme in self.power_schemes() {
            if let Some((ac, dc)) = self.power_value(&scheme, STEERING, STEERING_LOAD)
                && (ac == 0 || dc == 0)
            {
                self.power_set(&scheme, &[PowerValue { sub: STEERING, setting: STEERING_LOAD, ac: normal(ac), dc: normal(dc) }])?;
            }
        }
        if self.steering_load_in_kernel() != Some(0) {
            return Ok(());
        }
        let (active, _) = self.active_scheme().ok_or("Электропитание: активная схема не определена")?;
        let (ac, dc) = self.power_value(&active, STEERING, STEERING_MODE).ok_or("Электропитание: режим управления прерываниями не читается")?;
        let mode = |ac, dc| [PowerValue { sub: STEERING, setting: STEERING_MODE, ac, dc }];
        self.power_set(&active, &mode(STEERING_LOCKED, STEERING_LOCKED))?;
        self.power_switch(&active)?;
        let started = Instant::now();
        while self.steering_load_in_kernel() == Some(0) {
            if started.elapsed() > Duration::from_secs(5) {
                // Режим остаётся запертым: с нулевой загрузкой это единственное безопасное состояние
                return Err("Электропитание: Windows не приняла целевую загрузку управления прерываниями. Схема не изменена".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if self.mode != Mode::Test {
            // Значение видно раньше, чем ядро закончит разбор этого пакета изменений
            std::thread::sleep(Duration::from_secs(1));
        }
        self.power_set(&active, &mode(ac, dc))
    }

    /// Стандартные схемы Windows с заводскими значениями; чужие схемы удаляются.
    pub fn power_restore_defaults(&mut self) -> Res {
        self.power_clear_zero_load()?;
        if self.mode == Mode::Test {
            self.fakes.retain(|k, _| !k.starts_with("power:"));
            self.fakes.insert("power:active".into(), BALANCED.into());
        }
        // SAFETY: функция без параметров.
        self.power_call("restore defaults", || unsafe { PowerRestoreDefaultPowerSchemes() })
    }

    /// Пишет набор значений. Параметры, которых нет на этом компьютере, пропускаются.
    pub fn power_set(&mut self, scheme: &str, values: &[PowerValue]) -> Res {
        let s = guid(scheme).ok_or("Неверный GUID схемы")?;
        if values.iter().any(|v| v.setting == STEERING_LOAD && (v.ac == 0 || v.dc == 0)) {
            return Err("Электропитание: нулевая целевая загрузка управления прерываниями недопустима".into());
        }
        if self.mode == Mode::Test {
            for v in values {
                self.fakes.insert(format!("power:{scheme}:{}", v.setting), format!("{},{}", v.ac, v.dc));
            }
        }
        let known: Vec<_> = values.iter().filter(|v| self.power_value(scheme, v.sub, v.setting).is_some()).filter_map(|v| Some((guid(v.sub)?, guid(v.setting)?, v))).collect();
        self.power_call(&format!("{scheme}: параметров {}", known.len()), || {
            known.iter().map(|(g, p, v)| {
                // SAFETY: GUID — локальные переменные; функции только пишут значения схемы.
                unsafe {
                    match PowerWriteACValueIndex(std::ptr::null_mut(), &s, g, p, v.ac) {
                        0 => PowerWriteDCValueIndex(std::ptr::null_mut(), &s, g, p, v.dc),
                        code => code,
                    }
                }
            })
            .find(|code| *code != 0)
            .unwrap_or(0)
        })
    }

    pub fn power_activate(&mut self, scheme: &str) -> Res {
        self.power_clear_zero_load()?;
        self.power_switch(scheme)
    }

    fn power_switch(&mut self, scheme: &str) -> Res {
        let s = guid(scheme).ok_or("Неверный GUID схемы")?;
        if self.mode == Mode::Test {
            self.fakes.insert("power:active".into(), scheme.into());
            // Ядро получает загрузку активной схемы
            if let Some((ac, _)) = self.power_value(scheme, STEERING, STEERING_LOAD) {
                self.fakes.insert("power:kernel:load".into(), ac.to_string());
            }
        }
        // SAFETY: GUID — локальная переменная.
        self.power_call(&format!("setactive {scheme}"), || unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &s) })
    }

    pub fn power_delete(&mut self, scheme: &str) -> Res {
        let s = guid(scheme).ok_or("Неверный GUID схемы")?;
        if self.mode == Mode::Test {
            let left: Vec<String> = self.power_schemes().into_iter().filter(|x| x != scheme).collect();
            self.fakes.insert("power:schemes".into(), left.join(","));
        }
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
        assert_eq!(guid_text(&g), BALANCED);
        assert!(guid("{8C5E7FDA-E8BF-4A96-9A85-A6E23A8C635C}").is_some());
        assert!(guid("nope").is_none());
    }

    /// Схема прежней версии: режим 4 и нулевая загрузка. Ядро получает обычную загрузку до любых других изменений.
    #[test]
    fn zero_interrupt_load_is_cleared_before_the_scheme_changes() {
        let mut sb = crate::engine::tests::Sandbox::new();
        let e = &mut sb.e;
        let seed = |e: &mut Engine| {
            e.fakes.insert("power:active".into(), BALANCED.into());
            e.fakes.insert(format!("power:{BALANCED}:{STEERING_MODE}"), "4,4".into());
            e.fakes.insert(format!("power:{BALANCED}:{STEERING_LOAD}"), "0,0".into());
            e.fakes.insert("power:kernel:load".into(), "0".into());
            e.calls.clear();
        };
        let first = [format!("POWER {BALANCED}: параметров 1"), format!("POWER {BALANCED}: параметров 1"), format!("POWER setactive {BALANCED}"), format!("POWER {BALANCED}: параметров 1")];

        seed(e);
        e.power_restore_defaults().unwrap();
        assert_eq!(e.calls[..4], first);
        assert_eq!(e.calls[4..], ["POWER restore defaults"]);

        // Переход на другую схему начинается с того же; режим прежней схемы возвращается на место
        seed(e);
        e.power_activate(HIGH_PERFORMANCE).unwrap();
        assert_eq!(e.calls[..4], first);
        assert_eq!(e.calls[4..], [format!("POWER setactive {HIGH_PERFORMANCE}")]);
        assert_eq!(e.power_value(BALANCED, STEERING, STEERING_MODE), Some((4, 4)));
        assert_eq!(e.power_value(BALANCED, STEERING, STEERING_LOAD), Some((50, 50)));

        // Обычная схема: лишних действий нет. Записать ноль нельзя
        e.calls.clear();
        e.power_activate(BALANCED).unwrap();
        assert_eq!(e.calls, [format!("POWER setactive {BALANCED}")]);
        assert!(e.power_set(BALANCED, &[PowerValue { sub: STEERING, setting: STEERING_LOAD, ac: 50, dc: 0 }]).is_err());
    }

    /// Только чтение: управление прерываниями этого компьютера — в схеме и в ядре.
    #[test]
    #[ignore = "читает настоящую систему"]
    fn interrupt_steering_of_this_computer() {
        let e = Engine::new(Mode::ReadOnly, Engine::default_data_dir()).unwrap();
        let (active, _) = e.active_scheme().unwrap();
        for (name, id) in [("режим", STEERING_MODE), ("загрузка", STEERING_LOAD)] {
            println!("{name}: в схеме {:?}, в ядре {:?}", e.power_value(&active, STEERING, id), kernel_value(id));
        }
    }

    /// Только чтение: схемы этого компьютера, как их показывает powercfg.
    #[test]
    #[ignore = "читает настоящую систему"]
    fn schemes_of_this_computer() {
        let e = Engine::new(Mode::ReadOnly, Engine::default_data_dir()).unwrap();
        let list = e.power_schemes();
        println!("активна: {:?}", e.active_scheme());
        for s in &list {
            println!("{s} — {}", e.scheme_name(s));
        }
        assert!(list.iter().any(|s| s == BALANCED));
    }
}
