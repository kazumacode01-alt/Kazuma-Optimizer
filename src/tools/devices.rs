//! Прерывания устройств: режим MSI и привязка к ядрам (то, что делал Device Tweaker).
//!
//! Значения пишутся в «Device Parameters\Interrupt Management» устройства через ядро в запись
//! «tool.devicetweaker»: откат возвращает их ровно такими, какими они были. Действуют после перезагрузки.

use crate::engine::{Engine, RegData, Res};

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
}

impl Device {
    fn msi_key(&self) -> String {
        format!(r"{}\Device Parameters\Interrupt Management\MessageSignaledInterruptProperties", self.key)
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
            let mut d = Device { key, name, kind, msi: None, core: None, custom_mask: false, class_key: None };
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
    out.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    out
}

/// Автоматическая расстановка: ядро 0 обслуживает таймер и систему, поэтому устройства — на другие
/// физические ядра (первый поток каждого ядра). Видеокарта, затем USB, сеть и звук по кругу.
pub fn auto_plan(devs: &[Device], first_threads: &[usize]) -> Vec<Change> {
    let mut cores: Vec<usize> = first_threads.iter().copied().filter(|c| *c != 0).collect();
    if cores.len() >= 3 {
        // Ядро 1 часто занято системными потоками — начинаем со второго
        cores.rotate_left(1);
    }
    let mut next = 0;
    devs.iter()
        .filter(|d| d.kind != Kind::Storage)
        .map(|d| {
            let core = (!cores.is_empty()).then(|| {
                let c = cores[next % cores.len()];
                next += 1;
                c
            });
            Change { key: d.key.clone(), msi: true, core }
        })
        .collect()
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
        let d = |key: &str, kind| Device { key: key.into(), name: key.into(), kind, msi: None, core: None, custom_mask: false, class_key: None };
        let devs = [d("gpu", Kind::Gpu), d("usb1", Kind::Usb), d("usb2", Kind::Usb), d("nvme", Kind::Storage), d("nic", Kind::Nic)];
        let plan = auto_plan(&devs, &[0, 2, 4, 6, 8, 10]);
        assert_eq!(plan.len(), 4);
        assert!(plan.iter().all(|c| c.msi && c.core.is_some_and(|x| x != 0)));
        assert_eq!(plan.iter().map(|c| c.core.unwrap()).collect::<Vec<_>>(), [4, 6, 8, 10]);
        assert!(auto_plan(&devs, &[0]).iter().all(|c| c.core.is_none()), "на одноядерном привязки нет");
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
        assert_eq!(apply(&mut s.e, &auto_plan(&devs, &[0, 2, 4, 6])).unwrap(), 1);
        let now = devices(&s.e);
        assert_eq!((now[0].msi, now[0].core), (Some(true), Some(4)));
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
        println!("ядра: {:?}", crate::sys::core_first_threads());
    }
}
