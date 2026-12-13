//! Диагностика (порт Diagnostics.ps1): что уже настроено и что мешает. Только чтение.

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

const PLACEBO: [(&str, &str); 10] = [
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
    let (fse, video, updates, drivers) = {
        let st = |id: &str| tweaks.iter().find(|t| t.id == id).map(|t| catalog::status(t, e, s));
        (st("game.fse"), st("game.cs2.video"), st("sec.updates"), st("sec.drivers"))
    };

    // --- Windows ---
    let ver = format!("{} {}, сборка {}.{}", s.os_name, s.release, s.build, s.revision);
    match s.build {
        b if b < 22000 => add(Level::Warn, "Windows", "Версия Windows", ver, "Автор LLC: Windows 11 лучше Windows 10 во всём — ввод мыши обрабатывается в DWM, ввод для фоновых окон ограничивается, полная поддержка гибридных процессоров Intel.", None),
        b if b < 22631 => add(Level::Warn, "Windows", "Версия Windows", ver, "Сборка ниже 23H2 — автор LLC не рекомендует. Ставьте 25H2 (на процессорах слабее Ryzen 5 5600 / i5-12400F с NVIDIA — 23H2).", None),
        b if b < 26200 => add(Level::Info, "Windows", "Версия Windows", ver, "Автор LLC советует 25H2, если процессор мощнее Ryzen 5 5600 / i5-12400F.", None),
        _ => add(Level::Ok, "Windows", "Версия Windows", ver, "25H2 и новее — рекомендуемая автором LLC сборка.", None),
    }
    let pending = e.reboot_needed
        || e.key_exists(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending")
        || e.key_exists(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired");
    if pending && live {
        add(Level::Warn, "Windows", "Ожидается перезагрузка", "да".into(), "Часть изменений (программы или обновлений Windows) ещё не применена — перезагрузите компьютер.", None);
    }
    if super::play::session_pending(e) {
        add(Level::Warn, "Windows", "Игровой сеанс CS2", "не завершён".into(), "Сеанс прервался — службы, Wi-Fi или простой процессора могли остаться в игровом режиме. На странице «Запуск CS2» нажмите «Вернуть настройки сеанса».", Some("tool.play"));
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
            add(Level::Warn, "Железо", "Оперативная память", val, "Частота похожа на базовую JEDEC — вероятно, профиль XMP/EXPO в BIOS выключен. Автор LLC: частая ошибка, которая снижает производительность иногда в разы. Включите XMP/EXPO в BIOS.", None);
        } else {
            add(Level::Ok, "Железо", "Оперативная память", val, "Частота выше базовой — профиль XMP/EXPO, по-видимому, включён.", None);
        }
        let slots: Vec<&str> = s.ram.iter().map(|m| m.slot.as_str()).collect();
        if s.ram.len() == 1 {
            add(Level::Warn, "Железо", "Каналы памяти", "одна планка".into(), "Одна планка работает в одноканальном режиме — CS2 очень чувствительна к пропускной способности памяти, вторая планка даёт заметный прирост FPS.", None);
        } else if single_channel(&slots) {
            add(Level::Warn, "Железо", "Каналы памяти", format!("все планки в канале {}", ram_channel(slots[0]).unwrap_or('?')), "Планки стоят в слотах одного канала — память работает в одноканальном режиме. Переставьте их по инструкции к плате (обычно слоты A2 и B2 — второй и четвёртый от процессора).", None);
        }
    }
    add(Level::Info, "Железо", "Процессор", format!("{}, потоков: {}", s.cpu, s.threads), "Мышь и клавиатуру подключайте к USB-контроллерам процессора, а не чипсета, и по возможности к разным контроллерам — тогда их прерывания можно развести по ядрам.", Some("tool.devicetweaker"));
    if s.dual_ccd_x3d() {
        let game_mode = e.reg_u32(r"HKCU\Software\Microsoft\GameBar", "AutoGameModeEnabled").unwrap_or(1);
        let gone = s.probe.as_ref().and_then(|p| p.game_bar) == Some(false);
        if game_mode == 0 || gone {
            add(Level::Warn, "Железо", "Ryzen X3D (два кристалла)", "Игровой режим или Game Bar выключен".into(), &format!("{X3D} Верните пункт «Отключить Game Bar» и при необходимости поставьте Xbox Game Bar из Store."), Some("game.gamebar"));
        } else {
            add(Level::Ok, "Железо", "Ryzen X3D (два кристалла)", "Игровой режим и Game Bar включены".into(), X3D, Some("game.gamebar"));
        }
    }
    for g in &s.gpus {
        let nv = g.vendor == Vendor::Nvidia;
        add(Level::Info, "Железо", "Видеокарта", format!("{} — драйвер {}", g.name, g.driver), if nv { "Автор LLC: удаляйте старый драйвер через DDU и ставьте последний через NVCleanstall, заблокировав автоустановку драйверов." } else { "" }, nv.then_some("game.nvidia"));
    }
    if live && s.has_nvidia() {
        if let Ok(o) = e.query("nvidia-smi", &["--query-gpu=name,pcie.link.width.current,pcie.link.width.max", "--format=csv,noheader,nounits"]) {
            for line in o.text.lines() {
                let f: Vec<&str> = line.split(',').map(str::trim).collect();
                let (Some(cur), Some(max)) = (f.get(1).and_then(|x| x.parse::<u32>().ok()), f.get(2).and_then(|x| x.parse::<u32>().ok())) else { continue };
                if cur < max {
                    let advice = if s.laptop {
                        format!("Видеокарта подключена по x{cur} из x{max} — у многих ноутбуков так устроена плата. Потеря — единицы процентов.")
                    } else {
                        format!("Видеокарта работает по x{cur} вместо x{max}: стоит не в верхнем слоте, мешает райзер или пыль в слоте. Переставьте её в первый слот от процессора.")
                    };
                    add(if s.laptop { Level::Info } else { Level::Warn }, "Железо", "Линия PCIe видеокарты", format!("x{cur} из x{max}"), &advice, None);
                }
            }
        }
        if let Ok(o) = e.query("nvidia-smi", &["-q", "-d", "MEMORY"]) {
            let bar = o.text.split("BAR1 Memory Usage").nth(1).and_then(|t| t.split(':').nth(1)).and_then(|v| v.split_whitespace().next()?.parse::<u32>().ok());
            let modern = s.gpus.iter().any(|g| g.vendor == Vendor::Nvidia && ["RTX 30", "RTX 40", "RTX 50"].iter().any(|m| g.name.contains(m)));
            if let (Some(bar), true) = (bar, modern) {
                if bar <= 256 {
                    add(Level::Warn, "Железо", "Resizable BAR", "выключен".into(), "Видеокарта поддерживает Resizable BAR, но он выключен в BIOS: профиль NVIDIA включает rBAR для CS2, однако без BIOS это не работает. Включите «Above 4G Decoding» и «Re-Size BAR Support» (нужен UEFI без CSM).", Some("game.nvidia"));
                } else {
                    add(Level::Ok, "Железо", "Resizable BAR", format!("включён ({bar} МБ)"), "", Some("game.nvidia"));
                }
            }
        }
    }
    let extra: Extra = if live { e.ps_read(EXTRA).ok().and_then(|o| serde_json::from_str(o.text.trim()).ok()).unwrap_or_default() } else { Extra::default() };
    if s.laptop && extra.on_battery {
        add(Level::Warn, "Железо", "Питание ноутбука", "от батареи".into(), "От батареи процессор и видеокарта ограничены по мощности — FPS ниже в разы. Играйте от сети.", Some("power.plan"));
    }
    if s.cpu.contains("Ryzen") && extra.tpm.contains("AMD") && s.bios_date.as_deref().is_some_and(|d| d < "2022-06-01") {
        add(Level::Warn, "Железо", "fTPM и BIOS", format!("BIOS от {}", s.bios_date.clone().unwrap_or_default()), "У Ryzen с включённым fTPM на BIOS старше середины 2022 года бывают периодические фризы — AMD исправила это в AGESA 1.2.0.7. Обновите BIOS.", None);
    }

    // --- Монитор ---
    if live {
        let disp = displays();
        let mut on_igpu = vec![];
        for (n, d) in disp.iter().enumerate() {
            let label = if disp.len() > 1 { format!("Монитор {}", n + 1) } else { "Монитор".into() };
            let val = format!("{}, {} Гц — {}", d.size, d.hz, d.adapter);
            if d.max_hz > d.hz + 1 {
                add(Level::Warn, "Монитор", &label, val, &format!("Монитор поддерживает {} Гц, а работает на {} Гц — вы видите меньше кадров, чем выдаёт игра. Параметры → Система → Дисплей → Расширенные параметры → Частота обновления. Нет {} Гц в списке — проверьте кабель (DisplayPort или HDMI 2.0+) и что он подключён к видеокарте.", d.max_hz, d.hz, d.max_hz), None);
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
                add(Level::Info, "Монитор", "Вывод изображения", format!("через встроенную графику ({ig})"), "Ноутбук выводит картинку через встроенную графику (гибридный режим): кадры видеокарты копируются через неё. Если в утилите производителя или BIOS есть режим «Только дискретная графика» (MUX) — включите его на время игры.", None);
            } else {
                add(Level::Warn, "Монитор", "Подключение монитора", format!("к встроенной графике ({ig})"), &format!("Кабель монитора вставлен в разъём материнской платы, а не видеокарты {}: каждый кадр копируется через встроенную графику. Подключите монитор к разъёму видеокарты.", dg.name), None);
            }
        }
    }

    // --- Игра ---
    match e.active_scheme() {
        Some((_, name)) if name == "CS2_Optimized" => add(Level::Ok, "Игра", "Схема питания", name, "", Some("power.plan")),
        Some((_, name)) => add(Level::Warn, "Игра", "Схема питания", name, "Включите схему CS2_Optimized: без парковки ядер и программных политик производительности.", Some("power.plan")),
        None => {}
    }
    match e.reg_u32(r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode") {
        Some(2) => add(Level::Ok, "Игра", "HAGS", "включено".into(), "", Some("game.hags")),
        None => add(Level::Info, "Игра", "HAGS", "по умолчанию".into(), "В Windows 11 HAGS включается сам на поддерживаемых видеокартах; можно включить явно.", Some("game.hags")),
        Some(_) => add(Level::Warn, "Игра", "HAGS", "выключено".into(), "Автор LLC рекомендует включить HAGS: команды рендера не застревают в очереди при всплесках прерываний.", Some("game.hags")),
    }
    let dvr = e.reg_u32(r"HKCU\System\GameConfigStore", "GameDVR_Enabled").unwrap_or(1);
    let gm = e.reg_u32(r"HKCU\Software\Microsoft\GameBar", "AutoGameModeEnabled").unwrap_or(1);
    if !s.dual_ccd_x3d() {
        if dvr == 0 && gm == 0 {
            add(Level::Ok, "Игра", "Game Bar и Игровой режим", "выключены".into(), "", Some("game.gamebar"));
        } else {
            add(Level::Warn, "Игра", "Game Bar и Игровой режим", if gm != 0 { "Игровой режим включён" } else { "запись игр включена" }.into(), "Автор LLC советует выключить оба.", Some("game.gamebar"));
        }
    }
    if fse.is_some_and(|x| x.choice == Some("fse")) {
        add(Level::Ok, "Игра", "Полноэкранный режим", "FSE".into(), "", Some("game.fse"));
    } else {
        add(Level::Warn, "Игра", "Полноэкранный режим", "FSO".into(), "FSO добавляет около 0,1 мс на кадр в композиторе — включите FSE.", Some("game.fse"));
    }
    if let Some(v) = video.filter(|v| matches!(v.state, State::Default | State::Partial)) {
        add(Level::Warn, "Игра", "CS2: режим экрана", v.text, "FSE работает, только если сама CS2 запущена в режиме «Полный экран». Пункт «CS2: полный экран и Reflex» выставит это в настройках игры.", Some("game.cs2.video"));
    }
    match e.reg_u32(r"HKLM\SYSTEM\CurrentControlSet\Control\PriorityControl", "Win32PrioritySeparation") {
        Some(0x18) => add(Level::Ok, "Игра", "Кванты планировщика", "0x18".into(), "", Some("game.win32prio")),
        v => add(Level::Info, "Игра", "Кванты планировщика", v.map_or("нет".into(), |x| format!("0x{x:X}")), "Автор LLC рекомендует 0x18 (фиксированный длинный квант).", Some("game.win32prio")),
    }
    let serialized = e.reg_u32(r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\kernel", "SerializeTimerExpiration") == Some(1);
    if serialized {
        add(Level::Ok, "Игра", "Прерывания таймера", "на ядре 0".into(), "", Some("game.timer"));
    } else {
        add(Level::Warn, "Игра", "Прерывания таймера", "по умолчанию".into(), "SerializeTimerExpiration=1 — меньше таймерных DPC на ядрах игры.", Some("game.timer"));
    }
    if let Some((_, _, cur)) = super::interrupts::timer_resolution().filter(|_| live) {
        if cur <= 0.75 && !crate::process_running("cs2.exe") {
            add(Level::Warn, "Игра", "Разрешение таймера", format!("{cur:.2} мс"), "Какая-то программа держит системный таймер на 0,5 мс — прерываний таймера вдвое больше на всех ядрах. Обычно это TimerResolution, ISLC, Process Lasso или «оптимизаторы». Найти виновника: «powercfg /energy /duration 5» в командной строке администратора, раздел «Разрешение таймера платформы».", Some("tool.interrupts"));
        } else {
            add(Level::Ok, "Игра", "Разрешение таймера", format!("{cur:.2} мс"), "Игра сама запрашивает 1 мс, пока запущена — этого достаточно.", Some("tool.interrupts"));
        }
    }
    let bcd = e.bcd_values();
    if bcd.get("useplatformclock").is_some_and(|v| v.eq_ignore_ascii_case("yes")) {
        add(Level::Warn, "Игра", "Таймер в загрузчике", "useplatformclock = Yes".into(), "Принудительный HPET как источник таймера — каждый вызов таймера в игре медленнее. Удалите: «bcdedit /deletevalue useplatformclock» и перезагрузитесь.", None);
    }
    for n in ["useplatformtick", "disabledynamictick", "tscsyncpolicy"] {
        if let Some(v) = bcd.get(n) {
            add(Level::Info, "Игра", "Параметр загрузчика", format!("{n} = {v}"), &format!("Задан вручную. Автор LLC эти параметры не рекомендует; если не уверены — удалите: «bcdedit /deletevalue {n}»."), None);
        }
    }
    if let Some((choice, why)) = sys::mmcss_recommendation(s) {
        let on = e.reg_u32(r"HKLM\SYSTEM\CurrentControlSet\Services\MMCSS", "Start").unwrap_or(2) != 4;
        let text = if on { "включена" } else { "выключена" };
        if (choice == "off") != on {
            add(Level::Ok, "Игра", "MMCSS", text.into(), &format!("Соответствует рекомендации: {why}."), Some("game.mmcss"));
        } else {
            add(Level::Warn, "Игра", "MMCSS", text.into(), &format!("Рекомендация автора LLC: {why}."), Some("game.mmcss"));
        }
    }
    if let Some(cs2) = &s.cs2 {
        let path = cs2.display().to_string();
        if e.reg_str(r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences", &path).as_deref() == Some("GpuPreference=2;") {
            add(Level::Ok, "Игра", "CS2: видеокарта", "дискретная".into(), &path, Some("game.cs2.gpu"));
        } else if s.laptop {
            add(Level::Warn, "Игра", "CS2: видеокарта", "не задана".into(), "На ноутбуке CS2 может запуститься на встроенной графике — задайте дискретную.", Some("game.cs2.gpu"));
        } else {
            add(Level::Ok, "Игра", "CS2", "найдена".into(), &path, Some("game.cs2.gpu"));
        }
        let mut flags = vec![];
        for root in [r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers", r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers"] {
            flags.extend(compat_flags(&e.reg_str(root, &path).unwrap_or_default()));
        }
        flags.dedup();
        if !flags.is_empty() {
            add(Level::Warn, "Игра", "CS2: режим совместимости", flags.join(" "), "На cs2.exe стоят флаги совместимости: режим совместимости, запуск от имени администратора и переопределение DPI мешают полному экрану и Reflex. В свойствах cs2.exe на вкладке «Совместимость» снимите все галочки, кроме «Отключить оптимизацию во весь экран».", None);
        }
    } else if s.steam.is_some() {
        add(Level::Info, "Игра", "CS2", "не найдена".into(), "CS2 не установлена в библиотеках Steam — пункты для cs2.exe недоступны.", None);
    }
    let fth = catalog::fth_programs(e);
    if !fth.is_empty() {
        let names: Vec<String> = fth.iter().take(4).filter_map(|p| p.rsplit('\\').next().map(String::from)).collect();
        add(Level::Warn, "Игра", "Fault Tolerant Heap", format!("применён к: {}", names.join(", ")), "Windows подключила этим программам после вылетов «отказоустойчивую кучу», которая замедляет работу с памятью. Если в списке есть игры — выключите FTH и очистите список.", Some("game.fth"));
    }
    if e.reg_str(r"HKCU\Control Panel\Mouse", "MouseSpeed").as_deref().unwrap_or("1") != "0" {
        add(Level::Info, "Игра", "Акселерация мыши", "включена".into(), "В CS2 не влияет (raw input), но на рабочем столе движение нелинейное.", Some("game.mouse"));
    }

    // --- Диск ---
    if live {
        let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        if let Some(letter) = s.cs2.as_ref().and_then(|p| p.to_str()?.chars().next()) {
            match is_hdd(letter) {
                Some(true) => add(Level::Warn, "Диск", "CS2 на диске", format!("{letter}: — жёсткий диск (HDD)"), "Игра на жёстком диске: долгие загрузки карт и статтеры, когда ресурсы подгружаются во время матча. Перенесите библиотеку Steam на SSD: Steam → Настройки → Хранилище → Переместить.", None),
                Some(false) => add(Level::Ok, "Диск", "CS2 на диске", format!("{letter}: — SSD"), "", None),
                None => {}
            }
        }
        if let Some((free, total)) = disk_space(&format!("{sys_drive}\\")).filter(|(_, t)| *t > 0) {
            let pct = (100.0 * free as f64 / total as f64).round();
            let val = format!("{} ГБ ({pct} %)", free >> 30);
            if pct < 10.0 {
                add(Level::Warn, "Диск", &format!("Свободно на {sys_drive}"), val, "Почти заполненный SSD сильно замедляет запись, а Windows не может расширить файл подкачки. Освободите хотя бы 15–20 % места.", None);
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
                add(Level::Warn, "Диск", "Файл подкачки", format!("{l}: — жёсткий диск (HDD)"), "Файл подкачки на HDD: когда памяти не хватает, игра замирает на сотни миллисекунд. Перенесите его на SSD.", Some("sys.pagefile"));
            }
        }
    }

    // --- Сеть ---
    if let Some(p) = &s.probe {
        for a in &p.adapters {
            add(Level::Info, "Сеть", "Адаптер", format!("{} — {}, {}", a.description, a.model, if a.up { "подключён" } else { "отключён" }), "Автор LLC: ставьте последний драйвер с сайта производителя сетевой карты; NetAdapterCx новее и быстрее NDIS.", Some("net.adapter"));
        }
    }
    for x in &extra.slow_ethernet {
        add(Level::Warn, "Сеть", "Скорость Ethernet", x.clone(), "Кабель подключён на 100 Мбит/с вместо 1 Гбит/с: обычно повреждён кабель (работают 2 пары из 4) или порт роутера 100 Мбит/с. Замените кабель на Cat5e/Cat6.", None);
    }
    if !extra.filters.is_empty() {
        add(Level::Warn, "Сеть", "Сторонние фильтры в сетевом стеке", extra.filters.join("; "), "Через эти компоненты проходит каждый пакет игры. Особенно мешают шейперы трафика: cFosSpeed (ставится с ASUS GameFirst и MSI), Killer Bandwidth Control, Dell SmartByte. Ненужную программу удалите, нужную — отвяжите от адаптера в его свойствах.", Some("net.bindings"));
    }
    if extra.hyperv_switch {
        add(Level::Warn, "Сеть", "Виртуальный коммутатор Hyper-V", "привязан к сетевой карте".into(), "Внешний коммутатор Hyper-V пропускает весь трафик через виртуальный свитч. Если виртуальные машины не нужны, удалите его в диспетчере Hyper-V.", None);
    }
    if live
        && s.probe.as_ref().is_some_and(|p| p.adapters.iter().any(|a| a.up && a.wifi))
        && let Ok(o) = e.query("netsh", &["wlan", "show", "interfaces"])
        && let (Some(ch), signal) = wlan(&o.text)
    {
        let val = format!("канал {ch} ({}){}", if ch <= 14 { "2,4 ГГц" } else { "5/6 ГГц" }, signal.map(|s| format!(", сигнал {s} %")).unwrap_or_default());
        if ch <= 14 {
            add(Level::Warn, "Сеть", "Wi-Fi", val, "Подключение в диапазоне 2,4 ГГц: помехи от соседских сетей, Bluetooth и микроволновок, пинг скачет. Подключитесь к сети 5 ГГц, а лучше — кабелем.", Some("net.wifi"));
        } else if signal.is_some_and(|x| x < 70) {
            add(Level::Warn, "Сеть", "Wi-Fi", val, "Слабый сигнал: адаптер чаще переотправляет пакеты и ищет другие точки. Поставьте роутер ближе или используйте кабель.", Some("net.wifi"));
        } else {
            add(Level::Info, "Сеть", "Wi-Fi", val, "Игра по Wi-Fi: помогут пункты «Wi-Fi без поиска сетей», «Приоритет пакетов CS2» и «Запуск CS2» с выключенным поиском сетей. Кабель всё равно лучше.", Some("net.wifi"));
        }
    }
    if serialized && s.threads > 2 {
        for nic in sys::nics(e) {
            let rss = e.reg_str(&nic.key, "*RSS").unwrap_or_else(|| "1".into());
            if e.key_exists(&format!(r"{}\Ndi\Params\*RSS", nic.key)) && rss == "1" && e.reg_str(&nic.key, "*RssBaseProcNumber").unwrap_or_else(|| "0".into()) == "0" {
                add(Level::Info, "Сеть", "RSS сетевой карты", format!("{}: с ядра 0", nic.name), "Обработка входящих пакетов начинается с ядра 0, куда пункт «Таймер» собрал прерывания таймера. На странице «Прерывания устройств и MSI» назначьте сетевой карте другое ядро — для карт NDIS меняется и базовое ядро RSS.", Some("tool.devicetweaker"));
            }
        }
    }

    // --- Защита ---
    if let Some(p) = &s.probe {
        match p.hvci_running {
            Some(true) => add(Level::Warn, "Защита", "Целостность памяти (HVCI)", "работает".into(), "HVCI заметно снижает FPS. Для Faceit оставьте VBS, а HVCI выключите.", Some("sec.vbs")),
            Some(false) => add(Level::Ok, "Защита", "Целостность памяти (HVCI)", "не работает".into(), "", Some("sec.vbs")),
            None => {}
        }
    }
    if extra.hypervisor {
        let why: Vec<&str> = [("vmms", "Hyper-V"), ("WslService", "WSL2"), ("LxssManager", "WSL"), ("vmcompute", "контейнеры / Песочница")]
            .iter()
            .filter(|(svc, _)| e.service(svc).is_some_and(|c| c.start != 4))
            .map(|(_, n)| *n)
            .collect();
        if !why.is_empty() {
            add(Level::Info, "Защита", "Гипервизор", format!("запущен: {}", why.join(", ")), "Windows работает поверх гипервизора: прерывания и таймеры проходят через него, это несколько процентов FPS. Если Hyper-V, WSL2, Песочница и Docker не нужны — отключите их в «Компонентах Windows». VBS для Faceit работает и без них.", Some("sec.vbs"));
        }
    }
    match e.service("WinDefend").map(|c| c.start) {
        Some(4) => add(Level::Ok, "Защита", "Защитник Windows", "выключен".into(), "", Some("sec.defender")),
        Some(_) => add(Level::Info, "Защита", "Защитник Windows", "включён".into(), "Тратит процессор в фоне. Если оставляете Защитник — добавьте исключения для Steam и CS2.", Some("sec.defender.excl")),
        None => {}
    }
    if let Some(u) = updates {
        if u.state == State::Applied {
            add(Level::Ok, "Защита", "Обновления Windows", u.text, "", Some("sec.updates"));
        } else {
            add(Level::Info, "Защита", "Обновления Windows", "автоматически".into(), "Установите все обновления, затем заблокируйте их, чтобы Windows не сбрасывала настройки.", Some("sec.updates"));
        }
    }
    let drivers_locked = drivers.is_some_and(|x| x.state == State::Applied) || e.reg_u32(r"HKLM\SOFTWARE\WUBlocker", "DriverUpdatesLocked") == Some(1);
    if drivers_locked {
        add(Level::Ok, "Защита", "Автоустановка драйверов", "заблокирована".into(), "", Some("sec.drivers"));
    } else {
        add(Level::Warn, "Защита", "Автоустановка драйверов", "разрешена".into(), "Windows Update может молча заменить драйвер видеокарты.", Some("sec.drivers"));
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
            add(Level::Info, "Звук", "Формат звука", format!("{name}: {rate} Гц"), "Игра выводит звук в 48 кГц, а устройство настроено на 96–192 кГц — Windows пересчитывает каждый звук на лету. Звук → устройство → Свойства → Дополнительно → 24 бит, 48000 Гц.", Some("tool.sound"));
        }
    }

    // --- Фон ---
    if live {
        let running = sys::process_names();
        let placebo = found(&running, &PLACEBO);
        if placebo.is_empty() {
            add(Level::Ok, "Фон", "Программы-«плацебо»", "не запущены".into(), "Process Lasso, ISLC, MemReduct, TimerResolution и «бустеры» не найдены.", None);
        } else {
            add(Level::Warn, "Фон", "Программы-«плацебо»", placebo.join(", "), "Автор LLC: Process Lasso, ISLC, MemReduct и таймеры 0,5 мс сами тратят процессор и вызывают статтеры. Закройте и уберите из автозагрузки.", Some("tool.autoruns"));
        }
        let ov = found(&running, &OVERLAYS);
        if !ov.is_empty() {
            add(Level::Info, "Фон", "Оверлеи и запись", ov.join(", "), "Оверлеи встраиваются в игру и перехватывают вывод каждого кадра: ограничитель RTSS добавляет задержку, мгновенный повтор NVIDIA постоянно пишет видео. Если не стримите — закройте их перед игрой.", None);
        }
        let pl = found(&running, &POLLERS);
        if !pl.is_empty() {
            add(Level::Warn, "Фон", "Подсветка, датчики, звуковые надстройки", pl.join(", "), "Программы подсветки и мониторинга опрашивают датчики через шину SMBus — это вызывает периодические микрофризы. Живые обои тратят видеокарту, Nahimic и Sonic Studio внедряются в каждый процесс со звуком. Настройте один раз и уберите из автозагрузки.", Some("tool.autoruns"));
        }
        let bg = found(&running, &BACKGROUND);
        if !bg.is_empty() {
            add(Level::Info, "Фон", "Фоновые программы Windows", bg.join(", "), "Работают в фоне и тратят процессор: отключаются пунктами разделов «Фон и телеметрия», «Интерфейс Windows» и удалением приложений.", Some("priv.background"));
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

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
        println!("Probe {:?}: {:?}", t.elapsed(), s.probe.as_ref().map(|p| (p.memory_compression, p.adapters.len(), p.bindings.len(), &p.rsc, p.game_bar, p.vbs_status, p.bit_locker, &p.recall)));
        let t = std::time::Instant::now();
        let items = collect(&mut e, &s);
        println!("Диагностика {:?}, пунктов {}", t.elapsed(), items.len());
        for i in &items {
            println!("{:?} {} / {} = {}", i.level, i.group, i.title, i.value);
        }
    }
}
