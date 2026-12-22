//! Прерывания устройств: режим MSI и привязка к ядрам.
//!
//! Значения пишутся в «Device Parameters\Interrupt Management» устройства через ядро в запись
//! «tool.devicetweaker»: откат возвращает их ровно такими, какими они были. Действуют после перезагрузки.

use crate::engine::{Engine, RegData, Res};
use crate::sys::CpuCore;
use crate::tools::input::{self, Peripheral};

const PCI: &str = r"HKLM\SYSTEM\CurrentControlSet\Enum\PCI";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Gpu,
    Usb,
    Nic,
    Audio,
    Storage,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Gpu => "Видеокарта",
            Self::Usb => "USB-контроллер",
            Self::Nic => "Сеть",
            Self::Audio => "Звук",
            Self::Storage => "Накопитель",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub key: String,
    pub name: String,
    pub kind: Kind,
    /// MSISupported: `None` — не задано (решает драйвер).
    pub msi: Option<bool>,
    /// Ядро из AssignmentSetOverride, если задано одно ядро.
    pub core: Option<usize>,
    /// Задана привязка не к одному ядру.
    pub custom_mask: bool,
    /// Раздел драйвера сетевой карты: там же номер ядра для RSS.
    pub class_key: Option<String>,
    /// Мыши и клавиатуры, подключённые к этому USB-контроллеру.
    pub input: Vec<Peripheral>,
}

impl Device {
    fn msi_key(&self) -> String {
        format!(r"{}\Device Parameters\Interrupt Management\MessageSignaledInterruptProperties", self.key)
    }

    /// К контроллеру подключена мышь.
    fn has_mouse(&self) -> bool {
        self.input.iter().any(|p| p.mouse)
    }

    fn affinity_key(&self) -> String {
        format!(r"{}\Device Parameters\Interrupt Management\Affinity Policy", self.key)
    }
}

/// Желаемое состояние устройства.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub key: String,
    pub msi: bool,
    pub core: Option<usize>,
}

/// «@oem12.inf,%desc%;NVIDIA GeForce RTX 2060» → «NVIDIA GeForce RTX 2060».
/// Бывает и шаблон с параметрами: «@x.sys,#1;Контроллер %1 USB %2;(AMD,3.10)» → «Контроллер AMD USB 3.10».
fn display_name(raw: &str) -> String {
    let parts: Vec<&str> = raw.split(';').collect();
    match parts[..] {
        [.., template, args] if args.starts_with('(') && args.ends_with(')') => {
            let mut out = template.to_string();
            let list: Vec<&str> = args[1..args.len() - 1].split(',').collect();
            for (i, a) in list.iter().enumerate().rev() {
                out = out.replace(&format!("%{}", i + 1), a.trim());
            }
            out.trim().to_string()
        }
        _ => parts.last().unwrap_or(&raw).trim().to_string(),
    }
}

/// Класс устройства: в Windows 11 есть только ClassGUID, в старых сборках — ещё и имя класса.
fn class_name(guid_or_name: &str) -> &str {
    match guid_or_name.to_ascii_lowercase().as_str() {
        "{4d36e968-e325-11ce-bfc1-08002be10318}" => "display",
        "{36fc9e60-c465-11cf-8056-444553540000}" => "usb",
        "{4d36e972-e325-11ce-bfc1-08002be10318}" => "net",
        "{4d36e96c-e325-11ce-bfc1-08002be10318}" => "media",
        "{4d36e97d-e325-11ce-bfc1-08002be10318}" => "system",
        "{4d36e97b-e325-11ce-bfc1-08002be10318}" => "scsiadapter",
        "{4d36e96a-e325-11ce-bfc1-08002be10318}" => "hdc",
        _ => guid_or_name,
    }
}

fn kind_of(class: &str, name: &str) -> Option<Kind> {
    let n = name.to_lowercase();
    Some(match class_name(class).to_ascii_lowercase().as_str() {
        "display" => Kind::Gpu,
        "usb" if ["xhci", "extensible", "host controller", "usb 3", "usb4"].iter().any(|w| n.contains(w)) => Kind::Usb,
        "net" => Kind::Nic,
        "media" => Kind::Audio,
        "system" if n.contains("high definition audio") || n.contains("audio controller") => Kind::Audio,
        "scsiadapter" | "hdc" if n.contains("nvm") || n.contains("sata") || n.contains("ahci") => Kind::Storage,
        _ => return None,
    })
}

fn lowest_bit(mask: u64) -> Option<usize> {
    (mask != 0).then(|| mask.trailing_zeros() as usize)
}

/// Устройства PCI, которые сейчас подключены: у них есть временный раздел Control.
pub fn devices(e: &Engine) -> Vec<Device> {
    let mut out = vec![];
    for hw in e.subkeys(PCI) {
        for inst in e.subkeys(&format!(r"{PCI}\{hw}")) {
            let key = format!(r"{PCI}\{hw}\{inst}");
            if !e.key_present(&format!(r"{key}\Control")) && e.mode() != crate::engine::Mode::Test {
                continue;
            }
            let desc = display_name(&e.reg_str(&key, "DeviceDesc").unwrap_or_default());
            let name = e.reg_str(&key, "FriendlyName").map(|f| display_name(&f)).filter(|f| !f.is_empty()).unwrap_or_else(|| desc.clone());
            let class = e.reg_str(&key, "ClassGUID").or_else(|| e.reg_str(&key, "Class")).unwrap_or_default();
            // Тип — по описанию драйвера: оно на английском и одинаково во всех языках Windows
            let Some(kind) = kind_of(&class, &desc).or_else(|| kind_of(&class, &name)) else { continue };
            let mut d = Device { key, name, kind, msi: None, core: None, custom_mask: false, class_key: None, input: vec![] };
            d.msi = e.reg_u32(&d.msi_key(), "MSISupported").map(|v| v == 1);
            if e.reg_u32(&d.affinity_key(), "DevicePolicy") == Some(4)
                && let Some(RegData::Binary(b)) = e.reg(&d.affinity_key(), "AssignmentSetOverride")
            {
                let mut bytes = [0u8; 8];
                for (x, y) in bytes.iter_mut().zip(&b) {
                    *x = *y;
                }
                let mask = u64::from_le_bytes(bytes);
                d.core = lowest_bit(mask);
                d.custom_mask = mask.count_ones() > 1;
            }
            if kind == Kind::Nic {
                d.class_key = e.reg_str(&d.key, "Driver").map(|drv| format!(r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{drv}"));
            }
            out.push(d);
        }
    }
    if e.mode() != crate::engine::Mode::Test {
        attach_input(&mut out, input::peripherals());
    }
    // Контроллер мыши стоит первым среди USB: при автоматической расстановке ему достаётся первое свободное ядро
    out.sort_by(|a, b| (a.kind, !a.has_mouse(), &a.name).cmp(&(b.kind, !b.has_mouse(), &b.name)));
    out
}

/// Раскладывает мыши и клавиатуры по контроллерам: раздел устройства заканчивается его узлом в дереве.
fn attach_input(devs: &mut [Device], list: Vec<Peripheral>) {
    for p in list {
        let tail = format!(r"\{}", p.controller.to_lowercase());
        if let Some(d) = devs.iter_mut().find(|d| d.key.to_lowercase().ends_with(&tail)) {
            d.input.push(p);
        }
    }
}

/// Автоматическая расстановка: ядро 0 обслуживает таймер и систему, поэтому устройства — на другие
/// физические ядра (первый поток каждого ядра). Видеокарта, затем USB, сеть и звук по кругу.
///
/// В процессорах с P- и E-ядрами устройства получают производительные ядра: на энергоэффективном обработка
/// прерывания длится дольше. Если свободных производительных ядер меньше трёх, сеть и звук уходят на E-ядра,
/// чтобы не занимать ядра игры.
pub fn auto_plan(devs: &[Device], cores: &[CpuCore]) -> Vec<Change> {
    let pick = |efficient: bool| -> Vec<usize> { cores.iter().filter(|c| c.thread != 0 && c.efficient == efficient).map(|c| c.thread).collect() };
    let (mut fast, slow) = (pick(false), pick(true));
    if fast.len() >= 3 {
        // Ядро 1 часто занято системными потоками — начинаем со второго
        fast.rotate_left(1);
    }
    let few = fast.len() < 3;
    // Счётчики отдельные: каждый список ядер обходится по кругу сам
    let mut used = [0usize; 2];
    devs.iter()
        .filter(|d| d.kind != Kind::Storage)
        .map(|d| {
            let to_slow = !slow.is_empty() && (fast.is_empty() || few && matches!(d.kind, Kind::Nic | Kind::Audio));
            let list = if to_slow { &slow } else { &fast };
            let next = &mut used[usize::from(to_slow)];
            let core = (!list.is_empty()).then(|| list[*next % list.len()]);
            *next += 1;
            Change { key: d.key.clone(), msi: true, core }
        })
        .collect()
}

/// Видеокарта и USB-контроллеры, которые привязаны к энергоэффективному ядру, хотя свободные производительные есть.
pub fn on_efficient_cores<'a>(devs: &'a [Device], cores: &[CpuCore]) -> Vec<&'a Device> {
    if !cores.iter().any(|c| c.thread != 0 && !c.efficient) {
        return vec![];
    }
    let slow = |n: usize| cores.iter().any(|c| c.thread == n && c.efficient);
    devs.iter().filter(|d| matches!(d.kind, Kind::Gpu | Kind::Usb) && !d.custom_mask && d.core.is_some_and(slow)).collect()
}

/// Прерывания уже настроены: у каждого устройства, кроме накопителей, есть своё ядро и включён MSI.
/// Ручная расстановка тоже считается: быстрая настройка её не меняет.
pub fn configured(devs: &[Device]) -> bool {
    let mut list = devs.iter().filter(|d| d.kind != Kind::Storage).peekable();
    list.peek().is_some() && list.all(|d| d.msi == Some(true) && (d.core.is_some() || d.custom_mask))
}

/// Текущее состояние в виде изменений: с него начинается правка вручную.
pub fn current(devs: &[Device]) -> Vec<Change> {
    devs.iter().map(|d| Change { key: d.key.clone(), msi: d.msi.unwrap_or(false), core: d.core }).collect()
}

pub fn apply(e: &mut Engine, changes: &[Change]) -> Res<usize> {
    let devs = devices(e);
    e.begin("tool.devicetweaker", "Прерывания устройств и MSI");
    let mut done = 0;
    let result = (|| -> Res {
        for c in changes {
            let Some(d) = devs.iter().find(|d| d.key == c.key) else { continue };
            let msi = d.msi != Some(c.msi);
            if msi {
                e.set_reg(&d.msi_key(), "MSISupported", u32::from(c.msi))?;
            }
            if d.core == c.core && !d.custom_mask {
                done += usize::from(msi);
                continue;
            }
            match c.core {
                Some(core) => {
                    e.set_reg(&d.affinity_key(), "DevicePolicy", 4)?;
                    e.set_reg(&d.affinity_key(), "AssignmentSetOverride", RegData::Binary((1u64 << core).to_le_bytes().to_vec()))?;
                }
                None => {
                    e.delete_reg(&d.affinity_key(), "DevicePolicy")?;
                    e.delete_reg(&d.affinity_key(), "AssignmentSetOverride")?;
                }
            }
            // Сетевой драйвер NDIS с RSS берёт ядро из своего параметра, а не из политики прерываний
            if let (Some(ck), Some(core)) = (&d.class_key, c.core)
                && e.key_exists(&format!(r"{ck}\Ndi\Params\*RssBaseProcNumber"))
            {
                e.set_reg(ck, "*RssBaseProcNumber", core.to_string().as_str())?;
            }
            done += 1;
        }
        Ok(())
    })();
    e.finish(None, result.is_ok(), true)?;
    e.reboot_needed |= done > 0;
    result.map(|()| done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::{Sandbox, snapshot};

    #[test]
    fn device_names_are_readable() {
        assert_eq!(display_name("@oem12.inf,%desc%;NVIDIA GeForce RTX 2060"), "NVIDIA GeForce RTX 2060");
        assert_eq!(display_name("@System32\\drivers\\usbxhci.sys,#1073807361;Хост-контроллер %1 USB %2 — %3;(AMD,3.10,1.10)"), "Хост-контроллер AMD USB 3.10 — 1.10");
        assert_eq!(kind_of("{36fc9e60-c465-11cf-8056-444553540000}", "USB xHCI Compliant Host Controller"), Some(Kind::Usb));
        assert_eq!(kind_of("{4d36e97d-e325-11ce-bfc1-08002be10318}", "PCI Express Root Port"), None);
    }

    #[test]
    fn plan_skips_core_zero_and_storage() {
        let d = |key: &str, kind| Device { key: key.into(), name: key.into(), kind, msi: None, core: None, custom_mask: false, class_key: None, input: vec![] };
        let mut usb = [d(r"HKLM\X\Enum\PCI\VEN_1&DEV_2\3&A", Kind::Usb), d(r"HKLM\X\Enum\PCI\VEN_1&DEV_2\3&B", Kind::Usb)];
        let mouse = Peripheral { name: "Мышь".into(), mouse: true, controller: r"PCI\VEN_1&DEV_2\3&b".into(), ..Peripheral::default() };
        attach_input(&mut usb, vec![mouse, Peripheral { controller: r"PCI\VEN_9".into(), ..Peripheral::default() }]);
        assert!(!usb[0].has_mouse() && usb[1].has_mouse(), "мышь попадает к своему контроллеру");
        let devs = [d("gpu", Kind::Gpu), d("usb1", Kind::Usb), d("usb2", Kind::Usb), d("nvme", Kind::Storage), d("nic", Kind::Nic)];
        let plan = auto_plan(&devs, &same(&[0, 2, 4, 6, 8, 10]));
        assert_eq!(plan.len(), 4);
        assert!(plan.iter().all(|c| c.msi && c.core.is_some_and(|x| x != 0)));
        assert_eq!(plan.iter().map(|c| c.core.unwrap()).collect::<Vec<_>>(), [4, 6, 8, 10]);
        assert!(auto_plan(&devs, &same(&[0])).iter().all(|c| c.core.is_none()), "на одноядерном привязки нет");
    }

    /// Обычный процессор: все ядра одинаковые.
    fn same(threads: &[usize]) -> Vec<CpuCore> {
        threads.iter().map(|t| CpuCore { thread: *t, efficient: false }).collect()
    }

    #[test]
    fn devices_stay_on_performance_cores() {
        let d = |key: &str, kind| Device { key: key.into(), name: key.into(), kind, msi: None, core: None, custom_mask: false, class_key: None, input: vec![] };
        let devs = [d("gpu", Kind::Gpu), d("usb1", Kind::Usb), d("usb2", Kind::Usb), d("nic", Kind::Nic), d("audio", Kind::Audio)];
        let cpu = |fast: &[usize], slow: &[usize]| -> Vec<CpuCore> {
            let mut all: Vec<_> = fast.iter().map(|t| (*t, false)).chain(slow.iter().map(|t| (*t, true))).map(|(thread, efficient)| CpuCore { thread, efficient }).collect();
            all.sort_by_key(|c| c.thread);
            all
        };
        let cores = |c: &[CpuCore]| auto_plan(&devs, c).iter().map(|c| c.core.unwrap()).collect::<Vec<_>>();
        // 8P + 16E с Hyper-Threading и 8P + 16E вперемешку, где номер 2 — уже E-ядро
        assert_eq!(cores(&cpu(&[0, 2, 4, 6, 8, 10, 12, 14], &[16, 17, 18, 19, 20, 21, 22, 23])), [4, 6, 8, 10, 12]);
        let mixed = cpu(&[0, 1, 10, 11, 12, 13, 22, 23], &[2, 3, 4, 5, 6, 7, 8, 9, 14, 15, 16, 17, 18, 19, 20, 21]);
        assert_eq!(cores(&mixed), [10, 11, 12, 13, 22]);
        // Ноутбук 2P + 8E: производительные ядра остаются игре, видеокарте и USB
        assert_eq!(cores(&cpu(&[0, 2], &[4, 5, 6, 7, 8, 9, 10, 11])), [2, 2, 2, 4, 5]);
        assert_eq!(cores(&cpu(&[0], &[1, 2])), [1, 2, 1, 2, 1], "других ядер нет");

        let set = |core| Device { core: Some(core), ..d("gpu", Kind::Gpu) };
        assert_eq!(on_efficient_cores(&[set(2)], &mixed).len(), 1);
        assert!(on_efficient_cores(&[set(10)], &mixed).is_empty() && on_efficient_cores(&[set(2)], &same(&[0, 2, 4])).is_empty());
        assert!(on_efficient_cores(&[Device { core: Some(2), ..d("nic", Kind::Nic) }], &mixed).is_empty());
    }

    #[test]
    fn apply_and_revert_are_exact() {
        let mut s = Sandbox::new();
        let key = format!(r"{PCI}\VEN_10DE&DEV_1F15\4&1");
        s.e.set_reg(&key, "Class", "Display").unwrap();
        s.e.set_reg(&key, "DeviceDesc", "@oem1.inf,%x%;NVIDIA GeForce RTX 2060").unwrap();
        let before = snapshot(&s.e, PCI);
        let devs = devices(&s.e);
        assert_eq!(devs[0].name, "NVIDIA GeForce RTX 2060");
        assert!(!configured(&devs) && !configured(&[]));
        assert_eq!(apply(&mut s.e, &auto_plan(&devs, &same(&[0, 2, 4, 6]))).unwrap(), 1);
        let now = devices(&s.e);
        assert_eq!((now[0].msi, now[0].core), (Some(true), Some(4)));
        assert!(configured(&now));
        s.e.restore("tool.devicetweaker", |_, _| Ok(())).unwrap();
        assert_eq!(snapshot(&s.e, PCI), before);
    }
}

#[cfg(test)]
mod live {
    #[test]
    #[ignore = "читает настоящую систему"]
    fn devices_of_this_computer() {
        let e = crate::engine::Engine::new(crate::engine::Mode::ReadOnly, crate::engine::Engine::default_data_dir()).unwrap();
        for d in super::devices(&e) {
            println!("{:?} {} msi={:?} core={:?} {}", d.kind, d.name, d.msi, d.core, d.key);
        }
        println!("ядра: {:?}", crate::sys::cpu_cores());
    }
}
