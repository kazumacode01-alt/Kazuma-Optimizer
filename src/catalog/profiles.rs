//! Профили быстрой настройки: наборы пунктов с вариантами, применяются в порядке разделов.

use crate::sys::Sys;

type When = fn(&Sys) -> bool;

#[derive(Clone, Copy)]
pub struct Item {
    pub id: &'static str,
    pub choice: Option<&'static str>,
    /// Отмечен по умолчанию.
    pub on: bool,
    /// Условие: если вернёт `false`, пункт снят.
    pub when: Option<When>,
}

const fn i(id: &'static str) -> Item {
    Item { id, choice: None, on: true, when: None }
}

const fn c(id: &'static str, choice: &'static str) -> Item {
    Item { id, choice: Some(choice), on: true, when: None }
}

/// Ryzen X3D с двумя кристаллами: драйверу AMD нужны Игровой режим и Game Bar.
fn not_x3d(s: &Sys) -> bool {
    !s.dual_ccd_x3d()
}

fn npi_present(_: &Sys) -> bool {
    super::apps::programs_dir_live().join(r"NvidiaProfileInspector\nvidiaProfileInspector.exe").is_file()
}

pub struct Profile {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub details: &'static str,
    pub items: Vec<Item>,
    /// Что сделать вручную после профиля.
    pub manual: &'static [&'static str],
}

const MANUAL: [&str; 5] = ["tool.devicetweaker", "tool.services", "tool.autoruns", "tool.sound", "tool.removeapps"];

fn base_items() -> Vec<Item> {
    vec![
        c("power.plan", "perf"),
        Item { when: Some(not_x3d), ..i("game.gamebar") },
        c("game.hags", "on"),
        c("game.fse", "fse"),
        c("game.win32prio", "18"),
        i("game.timer"),
        c("game.mmcss", "auto"),
        i("game.mouse"),
        i("game.cs2.gpu"),
        i("game.cs2.video"),
        c("game.cs2.hud", "clean"),
        i("game.fth"),
        Item { when: Some(npi_present), ..i("game.nvidia") },
        i("game.steam"),
        i("power.devices"),
        i("power.throttling"),
        i("sys.shadercache"),
        i("net.adapter"),
        c("net.intmod", "off"),
        i("net.stack"),
        i("net.qos"),
        i("net.ncsi"),
        c("sec.uac", "quiet"),
        c("sec.vbs", "nohvci"),
        i("sec.drivers"),
        Item { on: false, ..c("sec.updates", "block") },
        i("priv.telemetry"),
        i("priv.ai"),
        i("priv.ads"),
        i("priv.search"),
        i("priv.background"),
        i("priv.notifications"),
        i("ui.visual"),
        i("ui.response"),
        i("ui.hotkeys"),
        i("ui.taskbar"),
    ]
}

pub fn all() -> Vec<Profile> {
    let mut max: Vec<Item> = base_items()
        .into_iter()
        .map(|x| match x.id {
            "sec.updates" => c("sec.updates", "block"),
            "game.cs2.hud" => c("game.cs2.hud", "max"),
            _ => x,
        })
        .collect();
    max.extend([
        i("game.cs2.priority"),
        i("game.bgprio"),
        i("sec.spectre"),
        i("sec.smartscreen"),
        i("sys.memcomp"),
        i("sys.ntfs"),
        i("power.hibernate"),
        i("net.wifi"),
        i("net.noise"),
        i("net.bindings"),
        i("net.background"),
        i("priv.etw"),
        i("priv.maintenance"),
        i("priv.location"),
    ]);
    vec![
        Profile {
            id: "base",
            title: "База LLC",
            summary: "Всё, что советует автор LOW LATENCY CORP. Совместимо с Faceit",
            details: "Схема питания, настоящий полный экран и настройки самой CS2, HAGS, без Game Bar, кванты 0x18, \
                      таймер на ядре 0, MMCSS по типу драйвера сети, сетевая карта и приоритет пакетов CS2, \
                      энергосбережение устройств, кэш шейдеров, профиль NVIDIA, UAC без запросов, VBS без HVCI, без \
                      автоустановки драйверов, телеметрии, рекламы и Bing. Блокировка обновлений снята: сначала \
                      поставьте все обновления.",
            items: base_items(),
            manual: &MANUAL,
        },
        Profile {
            id: "max",
            title: "Максимум",
            summary: "Каждый процент FPS ценой части защиты и удобства",
            details: "«База LLC» плюс полная блокировка обновлений, самый лёгкий интерфейс CS2, без защиты от Spectre и \
                      SmartScreen, высокий приоритет cs2.exe и пониженный — веб-помощников, без сжатия памяти, NTFS и \
                      ядро в памяти, без быстрого запуска, лишних сеансов трассировки, обслуживания и геолокации, Wi-Fi \
                      без поиска сетей, без широковещательного шума и P2P-раздачи обновлений.",
            items: max,
            manual: &MANUAL,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_point_to_real_tweaks() {
        let tweaks = super::super::all();
        for p in all() {
            for it in &p.items {
                let t = tweaks.iter().find(|t| t.id == it.id).unwrap_or_else(|| panic!("{}: нет пункта {}", p.id, it.id));
                assert!(t.is_tweak(), "{}: {} — не твик", p.id, it.id);
                assert_eq!(it.choice.is_some(), !t.choices.is_empty(), "{}: {}", p.id, it.id);
                assert!(it.choice.is_none_or(|k| t.choice(k).is_some()), "{}: {}", p.id, it.id);
            }
            for m in p.manual {
                assert!(tweaks.iter().any(|t| t.id == *m), "{}: нет {m}", p.id);
            }
        }
    }
}
