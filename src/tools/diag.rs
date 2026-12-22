//! Диагностика Windows, оборудования и CS2. Только чтение.

use crate::catalog::{self, State};
use crate::engine::{Engine, Mode, RegData};
use crate::sys::{self, Sys, Vendor};
use serde::Deserialize;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsW};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, OPEN_EXISTING};
use windows_sys::Win32::System::IO::DeviceIoControl;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Bad,
    Warn,
    Info,
    Ok,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub level: Level,
    pub group: &'static str,
    pub title: String,
    pub value: String,
    pub advice: String,
    pub tweak: Option<&'static str>,
}

// ----- Разбор (без обращения к системе) -----

/// Встроенная графика по имени адаптера.
pub fn integrated_gpu(name: &str) -> bool {
    let n = name.to_lowercase();
    if n.split_whitespace().any(|w| w == "arc") {
        return false;
    }
    ["uhd graphics", "iris", "hd graphics", "radeon(tm) graphics", "radeon graphics", "vega 8 graphics", "vega 7 graphics", "vega 6 graphics", "vega 3 graphics"]
        .iter()
        .any(|p| n.contains(p))
        || n.split_whitespace().any(|w| w.ends_with('m') && w.len() == 4 && w[..3].bytes().all(|b| b.is_ascii_digit()) && n.contains("radeon"))
}

/// Канал памяти по подписи слота («P0 CHANNEL A DIMM 0», «ChannelA-DIMM0», «DIMM_A1»).
pub fn ram_channel(slot: &str) -> Option<char> {
    let s = slot.to_uppercase();
    if let Some(i) = s.find("CHANNEL") {
        let c = s[i + 7..].trim_start_matches([' ', '-']).chars().next()?;
        let next = s[i + 7..].trim_start_matches([' ', '-']).chars().nth(1);
        return (('A'..='H').contains(&c) && next.is_none_or(|n| !n.is_ascii_alphabetic())).then_some(c);
    }
    let i = s.find("DIMM")?;
    let rest = s[i + 4..].trim_start_matches(['_', ' ', '-']);
    let mut ch = rest.chars();
    let (c, d) = (ch.next()?, ch.next()?);
    (('A'..='H').contains(&c) && d.is_ascii_digit()).then_some(c)
}

/// Все планки (две и больше) в одном канале — память работает в одноканальном режиме.
pub fn single_channel(slots: &[&str]) -> bool {
    if slots.len() < 2 {
        return false;
    }
    let ch: Vec<Option<char>> = slots.iter().map(|s| ram_channel(s)).collect();
    ch.iter().all(Option::is_some) && ch.windows(2).all(|w| w[0] == w[1])
}

/// Разбор «netsh wlan show interfaces» (английский и русский вывод): канал и сигнал.
pub fn wlan(text: &str) -> (Option<u32>, Option<u32>) {
    let (mut channel, mut signal) = (None, None);
    for l in text.lines() {
        let Some((k, v)) = l.split_once(':') else { continue };
        let k = k.trim().to_lowercase();
        if channel.is_none() && (k == "channel" || k == "канал") {
            channel = v.trim().parse().ok();
        }
        if signal.is_none() && (k == "signal" || k == "сигнал") {
            signal = v.trim().trim_end_matches('%').trim().parse().ok();
        }
    }
    (channel, signal)
}

/// Частота дискретизации из PKEY_AudioEngine_DeviceFormat: 8 байт заголовка + WAVEFORMATEX.
pub fn audio_rate(blob: &[u8]) -> u32 {
    blob.get(12..16).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Флаги совместимости, мешающие полному экрану («Отключить оптимизацию во весь экран» не в счёт).
pub fn compat_flags(value: &str) -> Vec<String> {
    value.split_whitespace().filter(|f| *f != "~" && *f != "DISABLEDXMAXIMIZEDWINDOWEDMODE").map(String::from).collect()
}

/// Что античит FACEIT проверяет в компьютере.
struct Faceit {
    installed: bool,
    tpm: Option<&'static str>,
    secure_boot: bool,
    iommu: Option<bool>,
    vbs: Option<bool>,
}

type FaceitLine = (Level, &'static str, &'static str, &'static str, Option<&'static str>);

impl Faceit {
    /// Без установленного античита невыполненное требование — сведение, а не замечание.
    fn report(&self) -> Vec<FaceitLine> {
        let missing = if self.installed { Level::Warn } else { Level::Info };
        let mut out: Vec<FaceitLine> = vec![
            match self.tpm {
                Some("2.0") => (Level::Ok, "TPM 2.0", "включён", "", None),
                Some(_) => (missing, "TPM 2.0", "установлен TPM 1.2", "FACEIT требует TPM 2.0.", None),
                None => (missing, "TPM 2.0", "не найден", "FACEIT требует TPM 2.0. В UEFI он называется fTPM (AMD) или PTT (Intel).", None),
            },
            if self.secure_boot {
                (Level::Ok, "Secure Boot", "включён", "", None)
            } else {
                (missing, "Secure Boot", "выключен", "FACEIT требует Secure Boot. Он включается в UEFI, если Windows установлена в режиме UEFI на диск GPT.", None)
            },
        ];
        const RATED: &str = "FACEIT требует этого от части игроков, в первую очередь с высоким рейтингом.";
        match self.iommu {
            Some(true) => out.push((Level::Ok, "IOMMU", "включён", "", None)),
            Some(false) => out.push((Level::Info, "IOMMU", "выключен", "FACEIT требует IOMMU от части игроков, в первую очередь с высоким рейтингом. В UEFI — AMD-Vi, IOMMU или Intel VT-d.", None)),
            None => {}
        }
        match self.vbs {
            Some(true) => out.push((Level::Ok, "VBS", "работает", "", Some("sec.vbs"))),
            Some(false) => out.push((Level::Info, "VBS", "не работает", RATED, Some("sec.vbs"))),
            None => {}
        }
        out
    }
}

// ----- Нативное чтение -----

#[derive(Clone, Debug)]
pub struct Display {
    pub adapter: String,
    pub size: String,
    pub hz: u32,
    pub max_hz: u32,
}

fn wide_fixed(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

pub fn displays() -> Vec<Display> {
    let mut out = vec![];
    for i in 0..32u32 {
        let mut dd = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        // SAFETY: размер структуры задан; функции только заполняют переданные структуры.
        unsafe {
            if EnumDisplayDevicesW(std::ptr::null(), i, &mut dd, 0) == 0 {
                break;
            }
            if dd.StateFlags & 1 == 0 {
                continue;
            }
            let mut cur = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            if EnumDisplaySettingsW(dd.DeviceName.as_ptr(), ENUM_CURRENT_SETTINGS, &mut cur) == 0 {
                continue;
            }
            let mut max = cur.dmDisplayFrequency;
            for m in 0..4000 {
                let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
                if EnumDisplaySettingsW(dd.DeviceName.as_ptr(), m, &mut dm) == 0 {
                    break;
                }
                if dm.dmPelsWidth == cur.dmPelsWidth && dm.dmPelsHeight == cur.dmPelsHeight {
                    max = max.max(dm.dmDisplayFrequency);
                }
            }
            out.push(Display { adapter: wide_fixed(&dd.DeviceString), size: format!("{}×{}", cur.dmPelsWidth, cur.dmPelsHeight), hz: cur.dmDisplayFrequency, max_hz: max });
        }
    }
    out
}

/// `Some(true)` — жёсткий диск (есть задержка позиционирования головок), `Some(false)` — SSD.
pub fn is_hdd(letter: char) -> Option<bool> {
    let path: Vec<u16> = format!(r"\\.\{letter}:").encode_utf16().chain([0]).collect();
    // SAFETY: только запрос свойств устройства, без доступа к данным; описатель закрывается.
    unsafe {
        let h = CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut query = [0u8; 12];
        query[..4].copy_from_slice(&7u32.to_le_bytes());
        let mut out = [0u8; 12];
        let mut ret = 0u32;
        let ok = DeviceIoControl(h, 0x002D_1400, query.as_ptr().cast(), 12, out.as_mut_ptr().cast(), 12, &mut ret, std::ptr::null_mut()) != 0;
        CloseHandle(h);
        (ok && ret >= 9).then_some(out[8] != 0)
    }
}

/// Свободно и всего байт на диске.
pub fn disk_space(root: &str) -> Option<(u64, u64)> {
    let path: Vec<u16> = root.encode_utf16().chain([0]).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: путь завершается нулём; функция только заполняет числа.
    let ok = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) } != 0;
    ok.then_some((free, total))
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Extra {
    on_battery: bool,
    tpm: String,
    hypervisor: bool,
    filters: Vec<String>,
    hyperv_switch: bool,
    slow_ethernet: Vec<String>,
}

const EXTRA: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$o = [ordered]@{}
$b = @(Get-CimInstance Win32_Battery); $o.OnBattery = ($b.Count -gt 0 -and [int]$b[0].BatteryStatus -eq 1)
$o.Tpm = [string](Get-CimInstance -Namespace root\cimv2\Security\MicrosoftTpm -ClassName Win32_Tpm).ManufacturerIdTxt
$o.Hypervisor = [bool](Get-CimInstance Win32_ComputerSystem).HypervisorPresent
$phys = @(Get-NetAdapter -Physical)
$o.SlowEthernet = @($phys | Where-Object { $_.Status -eq 'Up' -and [int]$_.NdisPhysicalMedium -eq 14 -and [double]$_.ReceiveLinkSpeed -gt 0 -and [double]$_.ReceiveLinkSpeed -lt 1e9 } | ForEach-Object { "$($_.Name): $($_.LinkSpeed)" })
$names = @($phys | ForEach-Object { $_.Name })
if ($names.Count) {
  $binds = @(Get-NetAdapterBinding -Name $names | Where-Object { $_.Enabled })
  $o.Filters = @($binds | Where-Object { $_.ComponentID -notlike 'ms_*' -and $_.ComponentID -notlike 'vms_*' } | ForEach-Object { [string]$_.DisplayName } | Sort-Object -Unique)
  $o.HypervSwitch = @($binds | Where-Object { $_.ComponentID -eq 'vms_pp' }).Count -gt 0
}
$o | ConvertTo-Json -Compress
"#;

const OPTIMIZERS: [(&str, &str); 10] = [
    ("ProcessLasso.exe", "Process Lasso"), ("ProcessGovernor.exe", "Process Lasso"), ("ISLC.exe", "ISLC"), ("Intelligent standby list cleaner ISLC.exe", "ISLC"),
    ("MemReduct.exe", "MemReduct"), ("TimerResolution.exe", "TimerResolution"), ("SetTimerResolution.exe", "SetTimerResolution"),
    ("WiseGameBooster.exe", "Wise Game Booster"), ("RazerCortex.exe", "Razer Cortex"), ("GameFire.exe", "Game Fire"),
];
const OVERLAYS: [(&str, &str); 7] = [
    ("RTSS.exe", "RivaTuner (RTSS)"), ("MSIAfterburner.exe", "MSI Afterburner"), ("Overwolf.exe", "Overwolf"), ("Medal.exe", "Medal"),
    ("NVIDIA Overlay.exe", "NVIDIA Overlay"), ("NVIDIA Share.exe", "GeForce Experience Share"), ("obs64.exe", "OBS Studio"),
];
const POLLERS: [(&str, &str); 19] = [
    ("HWiNFO64.exe", "HWiNFO"), ("HWiNFO32.exe", "HWiNFO"), ("aida64.exe", "AIDA64"), ("iCUE.exe", "Corsair iCUE"), ("LightingService.exe", "ASUS Aura"),
    ("ArmouryCrate.exe", "Armoury Crate"), ("ArmouryCrate.Service.exe", "Armoury Crate"), ("SignalRgb.exe", "SignalRGB"), ("NZXT CAM.exe", "NZXT CAM"),
    ("MSI.CentralServer.exe", "MSI Center"), ("OpenRGB.exe", "OpenRGB"), ("RzSynapse.exe", "Razer Synapse"), ("Razer Synapse 3.exe", "Razer Synapse"),
    ("wallpaper64.exe", "Wallpaper Engine"), ("wallpaper32.exe", "Wallpaper Engine"), ("Lively.exe", "Lively Wallpaper"), ("NahimicSvc64.exe", "Nahimic"),
    ("NahimicSvc32.exe", "Nahimic"), ("SonicStudio3.exe", "Sonic Studio"),
];
const BACKGROUND: [(&str, &str); 6] = [("GameBar.exe", "Game Bar"), ("Widgets.exe", "Виджеты"), ("OneDrive.exe", "OneDrive"), ("PhoneExperienceHost.exe", "Связь с телефоном"), ("Copilot.exe", "Copilot"), ("msedge.exe", "Edge")];

fn found(running: &[String], list: &[(&str, &'static str)]) -> Vec<&'static str> {
    let mut out: Vec<&str> = list.iter().filter(|(exe, _)| running.iter().any(|r| r.eq_ignore_ascii_case(exe))).map(|(_, n)| *n).collect();
    out.dedup();
    out
}

const X3D: &str = "Драйвер AMD 3D V-Cache узнаёт игру через Игровой режим и Xbox Game Bar и только тогда переводит её на кристалл с кэшем.";

/// Сбор диагностики. Около секунды-двух: читает реестр, счётчики и один запрос PowerShell.
pub fn collect(e: &mut Engine, s: &Sys) -> Vec<Item> {
    let mut list = vec![];
    let mut add = |level, group, title: &str, value: String, advice: &str, tweak: Option<&'static str>| {
        list.push(Item { level, group, title: title.into(), value, advice: advice.into(), tweak });
    };
    let live = e.mode() != Mode::Test;
    let tweaks = catalog::all();
    let st = |id: &str| tweaks.iter().find(|t| t.id == id).map(|t| catalog::status(t, e, s));
    let (fse, plan) = (st("game.fse"), st("power.plan"));

    // --- Windows ---
    let ver = format!("{} {}, сборка {}.{}", s.os_name, s.release, s.build, s.revision);
    add(Level::Info, "Windows", "Версия Windows", ver, "", None);
    let pending = e.reboot_needed
        || e.key_exists(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending")
        || e.key_exists(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired");
    if pending && live {
        add(Level::Warn, "Windows", "Ожидается перезагрузка", "да".into(), "Часть изменений вступит в силу после перезагрузки Windows.", None);
    }

    // --- Железо ---
    if let Some(first) = s.ram.first() {
        let kind = match first.kind {
            24 => "DDR3",
            26 => "DDR4",
            34 => "DDR5",
            _ => "",
        };
        let speed = s.ram.iter().map(|m| m.configured).min().unwrap_or(0);
        let val = format!("{} ГБ {kind}, {} шт., работает на {speed} МТ/с", s.ram_gb, s.ram.len());
        let jedec = (kind == "DDR4" && speed <= 2666) || (kind == "DDR5" && speed <= 4800) || (kind == "DDR3" && speed <= 1333);
        if first.sodimm {
            add(Level::Info, "Железо", "Оперативная память", val, "Ноутбучная память (SO-DIMM): профили XMP/EXPO обычно недоступны.", None);
        } else if jedec {
            add(Level::Warn, "Железо", "Оперативная память", val, "Скорость близка к базовой для этого типа памяти. Профиль XMP/EXPO в BIOS, вероятно, выключен.", None);
        } else {
            add(Level::Ok, "Железо", "Оперативная память", val, "Частота выше базовой — профиль XMP/EXPO, по-видимому, включён.", None);
        }
        let slots: Vec<&str> = s.ram.iter().map(|m| m.slot.as_str()).collect();
        if s.ram.len() == 1 {
            add(Level::Warn, "Железо", "Каналы памяти", "одна планка".into(), "Обнаружен один модуль памяти. Пропускная способность зависит от конфигурации каналов.", None);
        } else if single_channel(&slots) {
            add(Level::Warn, "Железо", "Каналы памяти", format!("все планки в канале {}", ram_channel(slots[0]).unwrap_or('?')), "Слоты модулей относятся к одному каналу. Разводка каналов указана в документации платы.", None);
        }
    }
    add(Level::Info, "Железо", "Процессор", format!("{}, потоков: {}", s.cpu, s.threads), "Прерывания разных USB-контроллеров можно распределить по отдельным ядрам.", Some("tool.devicetweaker"));
    if s.dual_ccd_x3d() {
        let game_mode = e.reg_u32(r"HKCU\Software\Microsoft\GameBar", "AutoGameModeEnabled").unwrap_or(1);
        let gone = s.probe.as_ref().and_then(|p| p.game_bar) == Some(false);
        if game_mode == 0 || gone {
            add(Level::Warn, "Железо", "Ryzen X3D (два кристалла)", "Игровой режим или Game Bar выключен".into(), X3D, Some("game.gamebar"));
        } else {
            add(Level::Ok, "Железо", "Ryzen X3D (два кристалла)", "Игровой режим и Game Bar включены".into(), X3D, Some("game.gamebar"));
        }
    }
    for g in &s.gpus {
        let nv = g.vendor == Vendor::Nvidia;
        add(Level::Info, "Железо", "Видеокарта", format!("{} — драйвер {}", g.name, g.driver), "", nv.then_some("game.nvidia"));
    }
    if live && s.has_nvidia() {
        if let Ok(o) = e.query("nvidia-smi", &["--query-gpu=name,pcie.link.width.current,pcie.link.width.max", "--format=csv,noheader,nounits"]) {
            for line in o.text.lines() {
                let f: Vec<&str> = line.split(',').map(str::trim).collect();
                let (Some(cur), Some(max)) = (f.get(1).and_then(|x| x.parse::<u32>().ok()), f.get(2).and_then(|x| x.parse::<u32>().ok())) else { continue };
                if cur < max {
                    let advice = if s.laptop {
                        "Число доступных линий зависит от разводки платы ноутбука."
                    } else {
                        "На число доступных линий влияют выбранный слот, схема платы и подключение через райзер."
                    };
                    add(if s.laptop { Level::Info } else { Level::Warn }, "Железо", "Линия PCIe видеокарты", format!("x{cur} из x{max}"), advice, None);
                }
            }
        }
        if let Ok(o) = e.query("nvidia-smi", &["-q", "-d", "MEMORY"]) {
            let bar = o.text.split("BAR1 Memory Usage").nth(1).and_then(|t| t.split(':').nth(1)).and_then(|v| v.split_whitespace().next()?.parse::<u32>().ok());
            let modern = s.gpus.iter().any(|g| g.vendor == Vendor::Nvidia && ["RTX 30", "RTX 40", "RTX 50"].iter().any(|m| g.name.contains(m)));
            if let (Some(bar), true) = (bar, modern) {
                if bar <= 256 {
                    add(Level::Warn, "Железо", "Resizable BAR", "выключен".into(), "Размер BAR1 не превышает 256 МБ. Настройки Resizable BAR и Above 4G Decoding находятся в UEFI.", Some("game.nvidia"));
                } else {
                    add(Level::Ok, "Железо", "Resizable BAR", format!("включён ({bar} МБ)"), "", Some("game.nvidia"));
                }
            }
        }
    }
    let extra: Extra = if live { e.ps_read(EXTRA).ok().and_then(|o| serde_json::from_str(o.text.trim()).ok()).unwrap_or_default() } else { Extra::default() };
    if s.laptop && extra.on_battery {
        add(Level::Warn, "Железо", "Питание ноутбука", "от батареи".into(), "Для работы от батареи предусмотрены отдельные параметры питания процессора и видеокарты.", Some("power.plan"));
    }
    if s.cpu.contains("Ryzen") && extra.tpm.contains("AMD") && s.bios_date.as_deref().is_some_and(|d| d < "2022-06-01") {
        add(Level::Warn, "Железо", "fTPM и BIOS", format!("BIOS от {}", s.bios_date.clone().unwrap_or_default()), "На ранних версиях BIOS для Ryzen возможны задержки при работе fTPM. Исправление входит в AGESA 1.2.0.7.", None);
    }

    // --- Монитор ---
    if live {
        let disp = displays();
        let mut on_igpu = vec![];
        for (n, d) in disp.iter().enumerate() {
            let label = if disp.len() > 1 { format!("Монитор {}", n + 1) } else { "Монитор".into() };
            let val = format!("{}, {} Гц — {}", d.size, d.hz, d.adapter);
            if d.max_hz > d.hz + 1 {
                add(Level::Warn, "Монитор", &label, val, &format!("Максимальная частота в списке режимов — {} Гц. Выбор частоты доступен в «Система» → «Дисплей» → «Расширенные параметры».", d.max_hz), None);
            } else {
                add(Level::Ok, "Монитор", &label, val, "", None);
            }
            if integrated_gpu(&d.adapter) {
                on_igpu.push(d.adapter.clone());
            }
        }
        let discrete = s.gpus.iter().find(|g| g.vendor == Vendor::Nvidia || (matches!(g.vendor, Vendor::Amd | Vendor::Intel) && !integrated_gpu(&g.name)));
        if let (Some(dg), Some(ig)) = (discrete, on_igpu.first()) {
            if s.laptop {
                add(Level::Info, "Монитор", "Вывод изображения", format!("через встроенную графику ({ig})"), "В гибридном режиме кадры дискретной видеокарты проходят через встроенную графику. Режим вывода зависит от настроек MUX.", None);
            } else {
                add(Level::Warn, "Монитор", "Подключение монитора", format!("к встроенной графике ({ig})"), &format!("В системе также обнаружена дискретная видеокарта {}. Сейчас изображение выводит встроенная графика.", dg.name), None);
            }
        }
    }

    // --- Игра ---
    if let (Some((_, name)), Some(plan)) = (e.active_scheme(), plan) {
        match plan.state {
            State::Applied => add(Level::Ok, "Игра", "Схема питания", name, "", Some("power.plan")),
            _ => add(Level::Info, "Игра", "Схема питания", name, "В карточке «Схема электропитания» — «Сбалансированная» без сна и отключения экрана при питании от сети.", Some("power.plan")),
        }
    }
    match e.reg_u32(r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode") {
        Some(2) => add(Level::Ok, "Игра", "HAGS", "включено".into(), "", Some("game.hags")),
        None => add(Level::Info, "Игра", "HAGS", "по умолчанию".into(), "Режим аппаратного планирования выбирает Windows.", Some("game.hags")),
        Some(_) => add(Level::Warn, "Игра", "HAGS", "выключено".into(), "Быстрая настройка включает аппаратное планирование GPU.", Some("game.hags")),
    }
    let dvr = e.reg_u32(r"HKCU\System\GameConfigStore", "GameDVR_Enabled").unwrap_or(1);
    let gm = e.reg_u32(r"HKCU\Software\Microsoft\GameBar", "AutoGameModeEnabled").unwrap_or(1);
    if !s.dual_ccd_x3d() {
        if dvr == 0 && gm == 0 {
            add(Level::Ok, "Игра", "Game Bar и Игровой режим", "выключены".into(), "", Some("game.gamebar"));
        } else {
            add(Level::Warn, "Игра", "Game Bar и Игровой режим", if gm != 0 { "Игровой режим включён" } else { "запись игр включена" }.into(), "Быстрая настройка отключает Game Bar и игровой режим на этом процессоре.", Some("game.gamebar"));
        }
    }
    if fse.is_some_and(|x| x.choice == Some("fse")) {
        add(Level::Ok, "Игра", "Полноэкранный режим", "FSE".into(), "", Some("game.fse"));
    } else {
        add(Level::Warn, "Игра", "Полноэкранный режим", "FSO".into(), "Включена полноэкранная оптимизация Windows. Быстрая настройка использует эксклюзивный полный экран (FSE).", Some("game.fse"));
    }
    let serialized = e.reg_u32(r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\kernel", "SerializeTimerExpiration") == Some(1);
    if serialized {
        add(Level::Ok, "Игра", "Прерывания таймера", "на ядре 0".into(), "", Some("game.timer"));
    } else {
        add(Level::Warn, "Игра", "Прерывания таймера", "по умолчанию".into(), "SerializeTimerExpiration=1 — меньше таймерных DPC на ядрах игры.", Some("game.timer"));
    }
    if let Some((_, _, cur)) = super::interrupts::timer_resolution().filter(|_| live) {
        if cur <= 0.75 && !crate::process_running("cs2.exe") {
            add(Level::Warn, "Игра", "Разрешение таймера", format!("{cur:.2} мс"), "При закрытой CS2 разрешение таймера составляет не более 0,75 мс. Источник запроса отображается в отчёте powercfg /energy.", Some("tool.interrupts"));
        } else {
            add(Level::Ok, "Игра", "Разрешение таймера", format!("{cur:.2} мс"), "Во время работы CS2 запрашивает разрешение 1 мс.", Some("tool.interrupts"));
        }
    }
    let bcd = e.bcd_values();
    if bcd.get("useplatformclock").is_some_and(|v| v.eq_ignore_ascii_case("yes")) {
        add(Level::Warn, "Игра", "Таймер в загрузчике", "useplatformclock = Yes".into(), "В конфигурации загрузки явно выбран аппаратный источник системного таймера.", None);
    }
    for n in ["useplatformtick", "disabledynamictick", "tscsyncpolicy"] {
        if let Some(v) = bcd.get(n) {
            add(Level::Info, "Игра", "Параметр загрузчика", format!("{n} = {v}"), "Параметр задан явно в конфигурации загрузки Windows.", None);
        }
    }
    if let Some((choice, why)) = sys::mmcss_recommendation(s) {
        let on = e.reg_u32(r"HKLM\SYSTEM\CurrentControlSet\Services\MMCSS", "Start").unwrap_or(2) != 4;
        let text = if on { "включена" } else { "выключена" };
        let level = if (choice == "off") != on { Level::Ok } else { Level::Warn };
        add(level, "Игра", "MMCSS", text.into(), &format!("Автоматический выбор — {why}."), Some("game.mmcss"));
    }
    if let Some(cs2) = &s.cs2 {
        let path = cs2.display().to_string();
        if e.reg_str(r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences", &path).as_deref() == Some("GpuPreference=2;") {
            add(Level::Ok, "Игра", "CS2: видеокарта", "дискретная".into(), &path, Some("game.cs2.gpu"));
        } else if s.laptop {
            add(Level::Warn, "Игра", "CS2: видеокарта", "не задана".into(), "Windows выбирает видеокарту для CS2 автоматически. В карточке игры доступен выбор дискретной графики.", Some("game.cs2.gpu"));
        } else {
            add(Level::Ok, "Игра", "CS2", "найдена".into(), &path, Some("game.cs2.gpu"));
        }
        let mut flags = vec![];
        for root in [r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers", r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers"] {
            flags.extend(compat_flags(&e.reg_str(root, &path).unwrap_or_default()));
        }
        flags.dedup();
        if !flags.is_empty() {
            add(Level::Warn, "Игра", "CS2: режим совместимости", flags.join(" "), "Для cs2.exe заданы параметры совместимости. Они доступны в свойствах файла на вкладке «Совместимость».", None);
        }
    } else if s.steam.is_some() {
        add(Level::Info, "Игра", "CS2", "не найдена".into(), "Игра не найдена в библиотеках Steam.", None);
    }
    let fth = catalog::fth_programs(e);
    if !fth.is_empty() {
        let names: Vec<String> = fth.iter().take(4).filter_map(|p| p.rsplit('\\').next().map(String::from)).collect();
        add(Level::Warn, "Игра", "Fault Tolerant Heap", format!("применён к: {}", names.join(", ")), "Windows включила для этих программ дополнительную обработку ошибок памяти после сбоев.", Some("game.fth"));
    }
    if e.reg_str(r"HKCU\Control Panel\Mouse", "MouseSpeed").as_deref().unwrap_or("1") != "0" {
        add(Level::Info, "Игра", "Акселерация мыши", "включена".into(), "В CS2 не влияет (raw input), но на рабочем столе движение нелинейное.", Some("game.mouse"));
    }

    // --- Диск ---
    if live {
        let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        if let Some(letter) = s.cs2.as_ref().and_then(|p| p.to_str()?.chars().next()) {
            match is_hdd(letter) {
                Some(true) => add(Level::Warn, "Диск", "CS2 на диске", format!("{letter}: — жёсткий диск (HDD)"), "Скорость чтения HDD влияет на загрузку карт и ресурсов матча. Перенос игры доступен в Steam → Настройки → Хранилище.", None),
                Some(false) => add(Level::Ok, "Диск", "CS2 на диске", format!("{letter}: — SSD"), "", None),
                None => {}
            }
        }
        if let Some((free, total)) = disk_space(&format!("{sys_drive}\\")).filter(|(_, t)| *t > 0) {
            let pct = (100.0 * free as f64 / total as f64).round();
            let val = format!("{} ГБ ({pct} %)", free >> 30);
            if pct < 10.0 {
                add(Level::Warn, "Диск", &format!("Свободно на {sys_drive}"), val, "Windows использует свободное место на системном диске для временных файлов и расширения файла подкачки.", None);
            } else {
                add(Level::Ok, "Диск", &format!("Свободно на {sys_drive}"), val, "", None);
            }
        }
        if let Some(RegData::MultiSz(pf)) = e.reg(r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management", "PagingFiles") {
            let first = pf.iter().find(|x| !x.is_empty()).and_then(|x| x.chars().next());
            let letter = match first {
                Some('?') => sys_drive.chars().next(),
                other => other,
            };
            if let Some(l) = letter
                && is_hdd(l) == Some(true)
            {
                add(Level::Warn, "Диск", "Файл подкачки", format!("{l}: — жёсткий диск (HDD)"), "Обращения к файлу подкачки на HDD могут увеличивать задержки при нехватке памяти.", Some("sys.pagefile"));
            }
        }
    }

    // --- Сеть ---
    if let Some(p) = &s.probe {
        for a in &p.adapters {
            add(Level::Info, "Сеть", "Адаптер", format!("{} — {}, {}", a.description, a.model, if a.up { "подключён" } else { "отключён" }), "Автоматический режим MMCSS учитывает тип сетевого драйвера.", Some("net.adapter"));
        }
    }
    for x in &extra.slow_ethernet {
        add(Level::Warn, "Сеть", "Скорость Ethernet", x.clone(), "Согласованная скорость ниже 1 Гбит/с. Она зависит от сетевой карты, кабеля и порта роутера.", None);
    }
    if !extra.filters.is_empty() {
        add(Level::Warn, "Сеть", "Сторонние фильтры в сетевом стеке", extra.filters.join("; "), "К сетевым адаптерам подключены дополнительные фильтры. Список привязок доступен в свойствах адаптера.", Some("net.bindings"));
    }
    if extra.hyperv_switch {
        add(Level::Warn, "Сеть", "Виртуальный коммутатор Hyper-V", "привязан к сетевой карте".into(), "Трафик адаптера проходит через виртуальный коммутатор. Его параметры доступны в диспетчере Hyper-V.", None);
    }
    if live
        && s.probe.as_ref().is_some_and(|p| p.adapters.iter().any(|a| a.up && a.wifi))
        && let Ok(o) = e.query("netsh", &["wlan", "show", "interfaces"])
        && let (Some(ch), signal) = wlan(&o.text)
    {
        let val = format!("канал {ch} ({}){}", if ch <= 14 { "2,4 ГГц" } else { "5/6 ГГц" }, signal.map(|s| format!(", сигнал {s} %")).unwrap_or_default());
        if ch <= 14 {
            add(Level::Warn, "Сеть", "Wi-Fi", val, "В диапазоне 2,4 ГГц на задержку могут влиять соседние сети и устройства Bluetooth.", Some("net.wifi"));
        } else if signal.is_some_and(|x| x < 70) {
            add(Level::Warn, "Сеть", "Wi-Fi", val, "При слабом сигнале адаптер может чаще повторять отправку пакетов и искать другие точки доступа.", Some("net.wifi"));
        } else {
            add(Level::Info, "Сеть", "Wi-Fi", val, "", Some("net.wifi"));
        }
    }
    for line in catalog::buffers_over_limit(e) {
        add(Level::Warn, "Сеть", "Буферы сетевой карты", line, "Значение больше максимума, который объявил драйвер. Пункт «Буферы сетевой карты» ставит допустимый максимум.", Some("net.buffers"));
    }
    if live {
        let devs = crate::tools::devices::devices(e);
        for d in crate::tools::devices::on_efficient_cores(&devs, &sys::cpu_cores()) {
            add(Level::Warn, "Железо", "Прерывания на E-ядре", d.name.clone(), "Устройство привязано к энергоэффективному ядру, обработка его прерываний занимает больше времени.", Some("tool.devicetweaker"));
        }
    }
    if serialized && s.threads > 2 {
        for nic in sys::nics(e) {
            let rss = e.reg_str(&nic.key, "*RSS").unwrap_or_else(|| "1".into());
            if e.key_exists(&format!(r"{}\Ndi\Params\*RSS", nic.key)) && rss == "1" && e.reg_str(&nic.key, "*RssBaseProcNumber").unwrap_or_else(|| "0".into()) == "0" {
                add(Level::Info, "Сеть", "RSS сетевой карты", format!("{}: с ядра 0", nic.name), "Обработка пакетов начинается с ядра 0. Для NDIS-адаптеров базовое ядро RSS меняется вместе с привязкой прерываний.", Some("tool.devicetweaker"));
            }
        }
    }

    // --- Система и обновления ---
    let group = catalog::Section::Security.title();
    if let Some(running) = s.probe.as_ref().and_then(|p| p.hvci_running) {
        let value = if running { "работает" } else { "не работает" };
        add(Level::Info, group, "Целостность памяти (HVCI)", value.into(), "", Some("sec.vbs"));
    }
    if extra.hypervisor {
        let why: Vec<&str> = [("vmms", "Hyper-V"), ("WslService", "WSL2"), ("LxssManager", "WSL"), ("vmcompute", "контейнеры / Песочница")]
            .iter()
            .filter(|(svc, _)| e.service(svc).is_some_and(|c| c.start != 4))
            .map(|(_, n)| *n)
            .collect();
        if !why.is_empty() {
            add(Level::Info, group, "Гипервизор", format!("запущен ({})", why.join(", ")), "", Some("sec.vbs"));
        }
    }
    if live {
        let faceit = Faceit {
            installed: ["FACEITService", "FACEIT"].iter().any(|n| e.service(n).is_some()),
            tpm: sys::tpm_version(),
            secure_boot: e.reg_u32(r"HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled") == Some(1),
            iommu: s.probe.as_ref().and_then(|p| p.dma_protection),
            vbs: s.probe.as_ref().and_then(|p| p.vbs_status).map(|v| v == 2),
        };
        for (level, title, value, advice, tweak) in faceit.report() {
            add(level, "Готовность к FACEIT", title, value.into(), advice, tweak);
        }
    }
    for id in ["sec.defender", "sec.updates", "sec.drivers"] {
        if let Some(t) = tweaks.iter().find(|t| t.id == id) {
            let status = catalog::status(t, e, s);
            let level = if status.state == State::Partial { Level::Warn } else { Level::Info };
            add(level, group, t.title, status.text, "", Some(t.id));
        }
    }

    // --- Звук ---
    let render = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render";
    for dev in e.subkeys(render) {
        let key = format!(r"{render}\{dev}");
        if e.reg_u32(&key, "DeviceState") != Some(1) {
            continue;
        }
        let props = format!(r"{key}\Properties");
        let Some(RegData::Binary(fmt)) = e.reg(&props, "{f19f064d-082c-4e27-bc73-6882a1bb8e4c},0") else { continue };
        let rate = audio_rate(&fmt);
        if rate > 48_000 {
            let name = e.reg_str(&props, "{a45c254e-df1c-4efd-8020-67d146a850e0},2").unwrap_or_else(|| "устройство".into());
            add(Level::Info, "Звук", "Формат звука", format!("{name}: {rate} Гц"), "Частота устройства выше 48 кГц. Выбор формата доступен в «Звук» → свойства устройства → «Дополнительно».", Some("tool.sound"));
        }
    }

    // --- Фон ---
    if live {
        let running = sys::process_names();
        let optimizers = found(&running, &OPTIMIZERS);
        if optimizers.is_empty() {
            add(Level::Ok, "Фон", "Сторонние оптимизаторы", "не запущены".into(), "", None);
        } else {
            add(Level::Warn, "Фон", "Сторонние оптимизаторы", optimizers.join(", "), "Эти утилиты могут менять приоритеты процессов, управлять памятью или разрешением таймера. Записи автозагрузки доступны в Autoruns.", Some("tool.autoruns"));
        }
        let ov = found(&running, &OVERLAYS);
        if !ov.is_empty() {
            add(Level::Info, "Фон", "Оверлеи и запись", ov.join(", "), "Обнаружены процессы с функциями оверлея, захвата кадров или записи видео.", None);
        }
        let pl = found(&running, &POLLERS);
        if !pl.is_empty() {
            add(Level::Warn, "Фон", "Подсветка, датчики, звуковые надстройки", pl.join(", "), "В фоне работают утилиты мониторинга, управления устройствами или оформления рабочего стола. Автозагрузка доступна в Autoruns.", Some("tool.autoruns"));
        }
        let bg = found(&running, &BACKGROUND);
        if !bg.is_empty() {
            add(Level::Info, "Фон", "Фоновые программы Windows", bg.join(", "), "Фоновая работа приложений настраивается в разделах «Фон и телеметрия» и «Интерфейс Windows».", Some("priv.background"));
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Невыполненное требование становится замечанием, только если античит установлен.
    #[test]
    fn faceit_requirements_depend_on_the_installed_client() {
        let bare = Faceit { installed: false, tpm: None, secure_boot: false, iommu: Some(false), vbs: Some(false) };
        assert!(bare.report().iter().all(|x| x.0 == Level::Info));
        let player = Faceit { installed: true, ..bare };
        let levels: Vec<_> = player.report().iter().map(|x| (x.1, x.0)).collect();
        assert_eq!(levels, [("TPM 2.0", Level::Warn), ("Secure Boot", Level::Warn), ("IOMMU", Level::Info), ("VBS", Level::Info)]);
        let ready = Faceit { installed: true, tpm: Some("2.0"), secure_boot: true, iommu: Some(true), vbs: Some(true) };
        assert!(ready.report().iter().all(|x| x.0 == Level::Ok));
        assert_eq!(Faceit { iommu: None, vbs: None, ..ready }.report().len(), 2, "без отчёта Windows строки нет");
    }

    #[test]
    fn system_modes_are_informational_unless_incomplete() {
        let mut sb = crate::engine::tests::Sandbox::new();
        let mut s = Sys::sample();
        s.probe = Some(serde_json::from_str(r#"{"DefenderHealthy":false}"#).unwrap());
        let updates = catalog::all().into_iter().find(|t| t.id == "sec.updates").unwrap();
        for choice in ["manual", "block"] {
            catalog::apply(&updates, Some(choice), &mut sb.e, &s).unwrap();
            let report = collect(&mut sb.e, &s);
            for id in ["sec.defender", "sec.updates"] {
                let item = report.iter().find(|i| i.tweak == Some(id)).unwrap();
                assert_eq!(item.level, Level::Info);
                assert!(item.advice.is_empty());
            }
        }
        sb.e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Services\wuauserv", "Start", 3).unwrap();
        let report = collect(&mut sb.e, &s);
        let item = report.iter().find(|i| i.tweak == Some("sec.updates")).unwrap();
        assert_eq!(item.level, Level::Warn);
        assert_eq!(item.value, catalog::status(&updates, &sb.e, &s).text);
    }

    #[test]
    fn parses_hardware_text() {
        assert_eq!(ram_channel("P0 CHANNEL A DIMM 0"), Some('A'));
        assert_eq!(ram_channel("ChannelB-DIMM0"), Some('B'));
        assert_eq!(ram_channel("DIMM_A1"), Some('A'));
        assert_eq!(ram_channel("BANK 0"), None);
        assert!(single_channel(&["P0 CHANNEL A DIMM 0", "P0 CHANNEL A DIMM 1"]));
        assert!(!single_channel(&["P0 CHANNEL A DIMM 0", "P0 CHANNEL B DIMM 0"]));
        assert!(!single_channel(&["BANK 0", "BANK 1"]), "не определить — не предупреждаем");
        assert!(integrated_gpu("Intel(R) UHD Graphics 630") && integrated_gpu("AMD Radeon(TM) Graphics"));
        assert!(!integrated_gpu("Intel(R) Arc(TM) A770 Graphics") && !integrated_gpu("NVIDIA GeForce RTX 2060"));
    }

    #[test]
    fn parses_netsh_audio_and_flags() {
        assert_eq!(wlan("    Имя                    : Wi-Fi\r\n    Канал                  : 36\r\n    Сигнал                 : 82%\r\n"), (Some(36), Some(82)));
        assert_eq!(wlan("    Channel                : 6\r\n    Signal                 : 54%\r\n"), (Some(6), Some(54)));
        let mut blob = vec![0u8; 8];
        blob.extend([0xFE, 0xFF, 2, 0]);
        blob.extend(96_000u32.to_le_bytes());
        assert_eq!(audio_rate(&blob), 96_000);
        assert_eq!(compat_flags("~ DISABLEDXMAXIMIZEDWINDOWEDMODE RUNASADMIN"), vec!["RUNASADMIN"]);
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Только чтение: `cargo test --lib live -- --ignored --nocapture`.
    #[test]
    #[ignore = "читает настоящую систему"]
    fn diagnostics_of_this_computer() {
        let mut e = Engine::new(Mode::ReadOnly, Engine::default_data_dir()).unwrap();
        let t = std::time::Instant::now();
        let mut s = Sys::read(&e);
        println!("Sys::read {:?}", t.elapsed());
        let t = std::time::Instant::now();
        s.probe = crate::sys::Probe::read(&e);
        println!("Probe {:?}: {:?}", t.elapsed(), s.probe.as_ref().map(|p| (p.adapters.len(), p.bindings.len(), &p.rsc, p.game_bar, p.vbs_status, p.bit_locker, &p.recall)));
        let t = std::time::Instant::now();
        let items = collect(&mut e, &s);
        println!("Диагностика {:?}, пунктов {}", t.elapsed(), items.len());
        for i in &items {
            println!("{:?} {} / {} = {}", i.level, i.group, i.title, i.value);
        }
    }
}
