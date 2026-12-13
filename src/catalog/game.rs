//! Раздел «Игра и задержки»: Windows, драйвер видеокарты и Steam.

use super::*;
use crate::sys;
use crate::vdf::Vdf;
use serde_json::json;
use std::path::PathBuf;

const GCS: &str = r"HKCU\System\GameConfigStore";
const GAME_BAR: &str = r"HKCU\Software\Microsoft\GameBar";
const DX_PREFS: &str = r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences";
const DX_GLOBAL: &str = "DirectXUserGlobalSettings";
const GRAPHICS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
const PRIORITY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\PriorityControl";
const KERNEL: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\kernel";
const MOUSE: &str = r"HKCU\Control Panel\Mouse";
const IFEO: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
const FTH: &str = r"HKLM\SOFTWARE\Microsoft\FTH";
const MMCSS: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\MMCSS";
pub(super) const SYSTEM_PROFILE: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const STEAM: &str = r"HKCU\Software\Valve\Steam";

/// Меняет один параметр в строке «Имя=Значение;Имя2=Значение2;».
fn dx_setting(current: &str, name: &str, value: Option<&str>) -> String {
    let same = |p: &&str| p.split('=').next() == Some(name);
    let mut parts: Vec<String> = current.split(';').filter(|p| !p.is_empty() && !same(p)).map(String::from).collect();
    parts.extend(value.map(|v| format!("{name}={v}")));
    parts.iter().map(|p| format!("{p};")).collect()
}

fn set_dx(e: &mut Engine, name: &str, value: Option<&str>) -> Res {
    let text = dx_setting(&e.reg_str(DX_PREFS, DX_GLOBAL).unwrap_or_default(), name, value);
    if text.is_empty() { e.delete_reg(DX_PREFS, DX_GLOBAL) } else { e.set_reg(DX_PREFS, DX_GLOBAL, text.as_str()) }
}

fn x3d_note(_: &Engine, s: &Sys) -> Option<String> {
    s.dual_ccd_x3d().then(|| {
        "У вас Ryzen X3D с двумя кристаллами. Драйвер AMD узнаёт игру через Игровой режим и Game Bar и только тогда \
         переводит её на кристалл с кэшем. На этом процессоре пункт применять не стоит."
            .into()
    })
}

/// Программы, которым Windows подключила «отказоустойчивую кучу» после вылетов.
pub fn fth_programs(e: &Engine) -> Vec<String> {
    e.value_names(&format!(r"{FTH}\State")).into_iter().filter(|n| !n.is_empty()).collect()
}

fn cs2_path(s: &Sys) -> String {
    s.cs2.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
}

fn with_priority(exe: &str, class: u32) -> Entry {
    reg(format!(r"{IFEO}\{exe}\PerfOptions"), "CpuPriorityClass", class)
}

/// Веб-помощники, которые живут весь сеанс.
const BACKGROUND: [&str; 6] =
    ["steamwebhelper.exe", "msedgewebview2.exe", "EpicWebHelper.exe", "OneDrive.exe", "PhoneExperienceHost.exe", "Widgets.exe"];

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Game, id, title);
    vec![
        Tweak {
            summary: "Игра выводит кадры напрямую, минуя композитор Windows",
            details: "По умолчанию Windows подменяет полный экран «оптимизированным» (FSO): кадры проходят через \
                      композитор DWM, это около 0,1 мс на кадр и лишняя синхронизация. FSE — настоящий эксклюзивный \
                      полный экран. Включается сразу для всех игр. В самой CS2 должен стоять режим «Полный экран» — \
                      его ставит пункт «CS2: полный экран и Reflex».",
            impact: Impact::Medium,
            choices: vec![
                ch("fse", "Эксклюзивный полный экран (FSE)", "FSE").rec().with(vec![
                    reg(GCS, "GameDVR_FSEBehaviorMode", 2),
                    reg(GCS, "GameDVR_HonorUserFSEBehaviorMode", 1),
                    reg(GCS, "GameDVR_DXGIHonorFSEWindowsCompatible", 1),
                    reg(GCS, "GameDVR_FSEBehavior", 2),
                    reg(GCS, "GameDVR_DSEBehavior", 2),
                    reg(GCS, "GameDVR_EFSEFeatureFlags", 0),
                ]),
                ch("fso", "Как в Windows (FSO)", "FSO").with(vec![
                    reg(GCS, "GameDVR_FSEBehaviorMode", 0),
                    reg(GCS, "GameDVR_HonorUserFSEBehaviorMode", 0),
                    reg(GCS, "GameDVR_DXGIHonorFSEWindowsCompatible", 0),
                    unset(GCS, "GameDVR_FSEBehavior"),
                    unset(GCS, "GameDVR_DSEBehavior"),
                ]),
            ],
            default_choice: Some("fso"),
            apply: Some(|e, _, c| set_dx(e, "SwapEffectUpgradeEnable", (c == Some("fse")).then_some("0"))),
            revert_default: Some(|e, _| set_dx(e, "SwapEffectUpgradeEnable", None)),
            ..t("game.fse", "Настоящий полный экран (FSE)")
        },
        Tweak {
            summary: "Без оверлея Xbox, фоновой записи и Игрового режима",
            details: "Game Bar и фоновая запись тратят процессор впустую, а Игровой режим меняет приоритеты потоков и \
                      делает производительность менее предсказуемой. Ссылки ms-gamebar ведут на заглушку, чтобы при \
                      запуске игр не появлялось окно «Получите приложение».",
            impact: Impact::Medium,
            entries: {
                let mut list = vec![
                    reg(GCS, "GameDVR_Enabled", 0).or(1),
                    reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0),
                    reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\GameDVR", "AllowGameDVR", 0),
                    reg(GAME_BAR, "UseNexusForGameBarEnabled", 0),
                    reg(GAME_BAR, "ShowStartupPanel", 0),
                    reg(GAME_BAR, "AutoGameModeEnabled", 0),
                    reg(GAME_BAR, "AllowAutoGameMode", 0),
                ];
                let stub = format!("\"{}\\System32\\systray.exe\"", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
                for proto in ["ms-gamebar", "ms-gamebarservices"] {
                    let key = format!(r"HKCU\Software\Classes\{proto}");
                    list.push(text(&key, "(Default)", &format!("URL:{proto}")));
                    list.push(text(&key, "URL Protocol", ""));
                    list.push(text(&key, "NoOpenWith", ""));
                    list.push(text(format!(r"{key}\shell\open\command"), "(Default)", &stub));
                }
                list
            },
            apply: Some(|e, _, _| e.kill(&["GameBar.exe", "bcastdvr.exe"])),
            note: Some(x3d_note),
            ..t("game.gamebar", "Отключить Game Bar и Игровой режим")
        },
        Tweak {
            kind: Kind::Action,
            irreversible: true,
            summary: "Убирает оверлей Xbox из системы совсем",
            details: "Удаляет Xbox Game Bar для всех пользователей и из образа системы, чтобы он не появлялся в фоне. \
                      Вернуть его можно только из Microsoft Store («Xbox Game Bar»). Сначала включите пункт «Отключить \
                      Game Bar и Игровой режим»: он ставит заглушку на ссылки ms-gamebar.",
            choices: vec![ch("remove", "Удалить Xbox Game Bar", "удалить").rec()],
            apply: Some(|e, _, _| {
                e.powershell(
                    "Удаление Xbox Game Bar",
                    "Get-AppxPackage -AllUsers -Name Microsoft.XboxGamingOverlay | Remove-AppxPackage -AllUsers -ErrorAction SilentlyContinue; \
                     Get-AppxProvisionedPackage -Online | Where-Object { $_.DisplayName -eq 'Microsoft.XboxGamingOverlay' } | Remove-AppxProvisionedPackage -Online | Out-Null",
                )
                .map(drop)
            }),
            status: Some(|_, s| match s.probe.as_ref().and_then(|p| p.game_bar) {
                Some(true) => Status::new(State::Info, "установлен"),
                Some(false) => Status::new(State::Info, "удалён"),
                None => Status::new(State::Info, "действие"),
            }),
            note: Some(x3d_note),
            ..t("game.gamebar.remove", "Удалить приложение Xbox Game Bar")
        },
        Tweak {
            summary: "Очередью кадров управляет сама видеокарта",
            details: "Без HAGS команды на видеокарту отправляет системный поток, и при всплеске прерываний кадр ждёт \
                      дольше: FPS тот же, но картинка сильнее отстаёт. С HAGS этим занимается процессор на видеокарте. \
                      Нужна GTX 10xx, RX 5000 или новее.",
            impact: Impact::Medium,
            reboot: true,
            choices: vec![
                ch("on", "Включить", "включено").rec().with(vec![reg(GRAPHICS, "HwSchMode", 2)]),
                ch("off", "Выключить", "выключено").with(vec![reg(GRAPHICS, "HwSchMode", 1)]),
            ],
            revert_default: Some(|e, _| e.delete_reg(GRAPHICS, "HwSchMode")),
            ..t("game.hags", "Аппаратное планирование GPU (HAGS)")
        },
        Tweak {
            summary: "Фоновые потоки реже прерывают поток игры",
            details: "Win32PrioritySeparation задаёт длину квантов процессора. 0x18 — фиксированный длинный квант: \
                      фоновый поток с тем же приоритетом не вытеснит поток игры посреди работы. Действует сразу.",
            choices: vec![
                ch("18", "0x18 — фиксированный длинный квант", "0x18").rec().with(vec![reg(PRIORITY, "Win32PrioritySeparation", 0x18)]),
                ch("26", "0x26 — короткий квант, приоритет активного окна", "0x26").with(vec![reg(PRIORITY, "Win32PrioritySeparation", 0x26)]),
                ch("default", "2 — как в Windows", "по умолчанию").with(vec![reg(PRIORITY, "Win32PrioritySeparation", 2)]),
            ],
            default_choice: Some("default"),
            ..t("game.win32prio", "Кванты планировщика")
        },
        Tweak {
            summary: "Меньше прерываний на ядрах, где работает игра",
            details: "Прерывание, обновляющее системное время, приходит только на ядро 0 (SerializeTimerExpiration). \
                      На остальных ядрах таймер срабатывает намного реже. Программы вроде TimerResolution и ISLC не \
                      нужны: игра сама запрашивает 1 мс, а 0,5 мс лишь добавляют работы.",
            reboot: true,
            entries: vec![reg(KERNEL, "SerializeTimerExpiration", 1)],
            ..t("game.timer", "Системный таймер только на ядре 0")
        },
        Tweak {
            summary: "По типу драйвера сетевой карты: NDIS — вкл, NetAdapterCx — выкл",
            details: "Служба MMCSS помогает звуку не заикаться под нагрузкой, а при драйвере сетевой карты на NDIS \
                      переносит обработку сети с уровня DPC на уровень потоков. Рекомендация автора LLC: драйвер \
                      NetAdapterCx — MMCSS выключить, NDIS — оставить с SystemResponsiveness 10. Ограничение сети при \
                      звуке снимает пункт «Сетевой стек». Если после выключения заикается звук — включите обратно.",
            impact: Impact::Medium,
            reboot: true,
            choices: vec![
                ch("auto", "Автоматически по типу драйвера сети", "авто").rec(),
                ch("off", "Выключить MMCSS", "выключена").with(vec![reg(MMCSS, "Start", 4).or(2)]),
                ch("on", "Включить с оптимальными параметрами", "включена")
                    .with(vec![reg(MMCSS, "Start", 2).or(2), reg(SYSTEM_PROFILE, "SystemResponsiveness", 10).or(20)]),
            ],
            apply: Some(|e, s, c| {
                if c != Some("auto") {
                    return Ok(());
                }
                let mode = sys::mmcss_recommendation(s).map_or("on", |(m, _)| m);
                e.set_data("AutoChoice", json!(mode));
                e.set_reg(MMCSS, "Start", if mode == "off" { 4 } else { 2 })?;
                if mode == "on" { e.set_reg(SYSTEM_PROFILE, "SystemResponsiveness", 10) } else { Ok(()) }
            }),
            status: Some(|e, _| {
                let off = e.reg_u32(MMCSS, "Start") == Some(4);
                let text = if off { "выключена" } else { "включена" };
                match e.record("game.mmcss") {
                    Some(r) if r.choice.as_deref() == Some("auto") => Status::new(State::Applied, format!("авто: {text}")).with("auto"),
                    Some(_) => Status::new(State::Applied, text).with(if off { "off" } else { "on" }),
                    None => Status::new(State::Default, text),
                }
            }),
            note: Some(|_, s| Some(match sys::mmcss_recommendation(s) {
                Some((_, why)) => format!("Определено на этом ПК: {why}."),
                None => "Тип драйвера сетевой карты ещё определяется…".into(),
            })),
            ..t("game.mmcss", "MMCSS по типу драйвера сети")
        },
        Tweak {
            summary: "Движение указателя 1:1, без ускорения",
            details: "Выключает «Повышенную точность установки указателя» и ставит скорость 6 из 11. CS2 читает мышь \
                      напрямую, поэтому в матче ничего не изменится, а на рабочем столе и в играх без raw input \
                      движение станет линейным. Действует сразу.",
            entries: vec![
                text(MOUSE, "MouseSpeed", "0").or("1"),
                text(MOUSE, "MouseThreshold1", "0").or("6"),
                text(MOUSE, "MouseThreshold2", "0").or("10"),
                text(MOUSE, "MouseSensitivity", "10").or("10"),
            ],
            apply: Some(|e, _, _| e.apply_mouse()),
            revert: Some(|e, _, _| e.apply_mouse()),
            revert_default: Some(|e, _| e.apply_mouse()),
            ..t("game.mouse", "Мышь без акселерации")
        },
        Tweak {
            summary: "Игра не запустится на встроенной графике",
            details: "Задаёт для cs2.exe предпочтение «Высокая производительность» в настройках графики Windows. \
                      Критично для ноутбуков с двумя видеокартами. На ПК с одной видеокартой ничего не меняет.",
            impact: Impact::High,
            needs: &[Need::Cs2],
            dynamic: Some(|_, s, _| vec![text(DX_PREFS, cs2_path(s), "GpuPreference=2;")]),
            note: Some(|_, s| Some(format!("Путь к игре: {}", cs2_path(s)))),
            ..t("game.cs2.gpu", "CS2 всегда на дискретной видеокарте")
        },
        Tweak {
            summary: "Windows сама запускает cs2.exe с высоким приоритетом",
            details: "Приоритет важен, только когда свободных ядер нет: тогда поток игры вытесняет фоновые, а не ждёт \
                      в очереди. Задаётся средствами Windows — Process Lasso в фоне не нужен.",
            entries: vec![with_priority("cs2.exe", 3)],
            revert_default: Some(|e, _| e.delete_key_if_empty(&format!(r"{IFEO}\cs2.exe"))),
            ..t("game.cs2.priority", "Высокий приоритет CS2")
        },
        Tweak {
            summary: "Веб-окна Steam, Epic и OneDrive уступают процессор игре",
            details: "Веб-интерфейсы лаунчеров и виджеты запускаются с приоритетом «ниже среднего». Пока процессор \
                      свободен, ничего не меняется; когда загружен — ждут они, а не игра. Discord не трогается, чтобы \
                      не хрипел голос.",
            entries: BACKGROUND.iter().map(|exe| with_priority(exe, 5)).collect(),
            revert_default: Some(|e, _| BACKGROUND.iter().try_for_each(|exe| e.delete_key_if_empty(&format!(r"{IFEO}\{exe}")))),
            ..t("game.bgprio", "Пониженный приоритет фоновых помощников")
        },
        Tweak {
            summary: "Снимает замедление, которое Windows включает после вылетов",
            details: "Если программа несколько раз падала, Windows молча и навсегда подключает ей «отказоустойчивую \
                      кучу», которая замедляет каждое выделение памяти. Чаще всего это случается с играми. Твик \
                      выключает её и очищает список. Цена: программа с ошибкой памяти будет падать сразу.",
            entries: vec![reg(FTH, "Enabled", 0).or(1)],
            apply: Some(|e, _, _| fth_programs(e).iter().try_for_each(|n| e.delete_reg(&format!(r"{FTH}\State"), n))),
            note: Some(|e, _| {
                let names: Vec<_> = fth_programs(e).iter().filter_map(|p| p.rsplit('\\').next().map(String::from)).collect();
                (!names.is_empty()).then(|| format!("Сейчас замедлены: {}.", names.join(", ")))
            }),
            ..t("game.fth", "Отключить Fault Tolerant Heap")
        },
    ]
}

// ----- Профиль драйвера NVIDIA -----

/// Где лежит NVIDIA Profile Inspector после скачивания.
pub fn npi_path(e: &Engine) -> PathBuf {
    super::apps::programs_dir(e).join(r"NvidiaProfileInspector\nvidiaProfileInspector.exe")
}

fn drs_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into())).join(r"NVIDIA Corporation\Drs")
}

const NVIDIA_SERVICE: &str = "NVDisplay.ContainerLocalSystem";

/// Профиль LLC для NVIDIA Profile Inspector: (ID параметра, значение, тип).
const NVIDIA_PROFILE: [(u32, &str, &str); 43] = [
    (390467, "2", "Dword"), (1686376, "0", "Dword"), (3066610, "1", "Dword"), (5912412, "2525368439", "Dword"),
    (6600001, "1", "Dword"), (8102046, "1", "Dword"), (8703344, "1", "Dword"), (9990737, "0", "Dword"),
    (11041231, "138504007", "Dword"), (11306135, "4294967295", "Dword"), (13510289, "20", "Dword"), (14019014, "0", "Dword"),
    (15151633, "1", "Dword"), (270198627, "0", "Dword"), (270426537, "1", "Dword"), (271895433, "0", "Dword"),
    (271965065, "0", "Dword"), (272354485, "1", "Dword"), (274197361, "1", "Dword"), (276158834, "0", "Dword"),
    (276652957, "0", "Dword"), (276757595, "1", "Dword"), (277041152, "1", "Dword"), (278196567, "0", "Dword"),
    (278196727, "0", "Dword"), (279476652, "1", "Dword"), (279476686, "0", "Dword"), (279476687, "1", "Dword"),
    (282245910, "1", "Dword"), (282555346, "0", "Dword"), (283312195, "268435457", "Dword"), (283962569, "2", "Dword"),
    (294973784, "0", "Dword"), (538751439, "OPTIMIZED-BY-LLC(LOW-LATENCY-CORP) - https://t.me/LowLatencyCorp", "String"),
    (544392611, "0", "Dword"), (546258734, "1", "Dword"), (546907185, "3", "Dword"), (549528094, "1", "Dword"),
    (550932728, "0", "Dword"), (983226, "1", "Dword"), (983227, "1", "Dword"), (983295, "AAAAQAAAAAA=", "Binary"),
    (1343646814, "0", "Dword"),
];

fn nvidia_profile_xml() -> String {
    let settings: String = NVIDIA_PROFILE
        .iter()
        .map(|(id, v, t)| format!("      <ProfileSetting><SettingNameInfo /><SettingID>{id}</SettingID><SettingValue>{v}</SettingValue><ValueType>{t}</ValueType></ProfileSetting>\r\n"))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-16\"?>\r\n<ArrayOfProfile>\r\n  <Profile>\r\n    <Executeables />\r\n    <Settings>\r\n{settings}    </Settings>\r\n    <ExecutableFindFiles />\r\n  </Profile>\r\n</ArrayOfProfile>\r\n"
    )
}

fn import_nvidia_profile(e: &mut Engine) -> Res {
    let npi = npi_path(e);
    if e.mode() != crate::engine::Mode::Test && !npi.is_file() {
        return Err("NVIDIA Profile Inspector не скачан: «Приложения и службы» → «Скачивание программ».".into());
    }
    for f in ["nvdrsdb0.bin", "nvdrsdb1.bin"] {
        let p = drs_dir().join(f);
        if let Err(why) = e.backup_file(&p, false) {
            e.log(Level::Warn, format!("Копия {f} не создана: {why}"));
        }
    }
    // Профиль в UTF-16 с меткой порядка байт — так его сохраняет сам Profile Inspector
    let bytes: Vec<u8> = [0xFF, 0xFE].into_iter().chain(nvidia_profile_xml().encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let file = e.write_temp("npi_profile_kazuma.nip", &bytes)?;
    let code = e.run_program(&npi, &["-silentImport", &file.display().to_string()]);
    let _ = e.remove_path(&file);
    match code? {
        0 => Ok(()),
        c => Err(format!("NVIDIA Profile Inspector завершился с кодом {c}")),
    }
}

fn restore_nvidia_profile(e: &mut Engine, rec: &Record) -> Res {
    let files: Vec<_> = rec.files.iter().filter(|f| f.path.to_lowercase().contains("nvdrsdb")).cloned().collect();
    if files.is_empty() {
        return Err("Копии базы профилей нет — сбросьте профиль кнопкой «Restore» в NVIDIA Profile Inspector.".into());
    }
    e.stop_service(NVIDIA_SERVICE)?;
    let r = files.iter().try_for_each(|f| e.copy_file(std::path::Path::new(&f.backup), std::path::Path::new(&f.path)));
    e.start_service(NVIDIA_SERVICE)?;
    r
}

// ----- Steam -----

/// Значения в файлах профилей Steam: файл, путь к ключу, «вкл» (без оверлея) и «выкл».
const STEAM_VALUES: [(&str, &[&str], &str, &str); 5] = [
    (r"config\localconfig.vdf", &["UserLocalConfigStore", "system", "EnableGameOverlay"], "0", "1"),
    (r"config\localconfig.vdf", &["UserLocalConfigStore", "system", "InGameOverlayScreenshotNotification"], "0", "1"),
    (r"config\localconfig.vdf", &["UserLocalConfigStore", "system", "InGameOverlayScreenshotPlaySound"], "0", "1"),
    (r"config\localconfig.vdf", &["UserLocalConfigStore", "streaming_v2", "EnableStreaming"], "0", "1"),
    (r"7\remote\sharedconfig.vdf", &["UserRoamingConfigStore", "DisableToastsInGame"], "1", "0"),
];

/// Steam перезаписывает настройки при выходе, поэтому перед правкой его нужно закрыть.
fn stop_steam(e: &mut Engine, s: &Sys) -> Res {
    if e.mode() == crate::engine::Mode::Test || !crate::process_running("steam.exe") {
        return Ok(());
    }
    if let Some(exe) = s.steam.as_ref().map(|p| p.join("steam.exe")) {
        e.start_program(&exe, &["-shutdown"])?;
    }
    let started = std::time::Instant::now();
    while crate::process_running("steam.exe") && started.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    e.kill(&["steam.exe", "steamwebhelper.exe"])
}

fn steam_files(e: &mut Engine, s: &Sys, on: bool) -> Res {
    stop_steam(e, s)?;
    for user in s.steam_users() {
        let mut files: Vec<&str> = STEAM_VALUES.iter().map(|v| v.0).collect();
        files.dedup();
        for file in files {
            let path = user.join(file);
            let Some(mut doc) = Vdf::read(&path) else { continue };
            let mut changed = false;
            for (_, key, yes, no) in STEAM_VALUES.iter().filter(|v| v.0 == file) {
                changed |= doc.set(key, if on { yes } else { no });
            }
            if changed {
                e.write_file(&path, doc.text())?;
            }
        }
    }
    Ok(())
}

fn steam_overlay_off(s: &Sys) -> Option<bool> {
    let user = s.steam_users().into_iter().next()?;
    let doc = Vdf::read(&user.join(r"config\localconfig.vdf"))?;
    Some(doc.get(STEAM_VALUES[0].1).as_deref() == Some("0"))
}

const STEAM_REG: [&str; 5] = ["GPUAccelWebViewsV3", "GPUAccelWebViewsV2", "GPUAccelWebViews", "SmoothScrollWebViews", "H264HWAccel"];

/// Пункты, которые идут после настроек CS2.
pub fn more() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Game, id, title);
    vec![
        Tweak {
            summary: "Ультра-низкая задержка, максимальная производительность, без V-Sync",
            details: "Импортирует проверенный профиль автора LLC через NVIDIA Profile Inspector: режим низкой \
                      задержки «Ультра», «Предпочтителен режим максимальной производительности», фильтрация текстур \
                      «Высокая производительность», Threaded optimization, V-Sync и G-SYNC выключены, rBAR принудительно, \
                      кэш шейдеров без ограничения. Перед импортом сохраняется копия базы профилей драйвера — откат \
                      вернёт её. Profile Inspector скачивается в «Приложения и службы» → «Скачивание программ».",
            impact: Impact::High,
            needs: &[Need::Nvidia],
            apply: Some(|e, _, _| import_nvidia_profile(e)),
            revert: Some(|e, _, rec| restore_nvidia_profile(e, rec)),
            status: Some(|e, _| Status::by_record(e, "game.nvidia", "профиль LLC")),
            note: Some(|e, _| Some(if npi_path(e).is_file() { "NVIDIA Profile Inspector скачан.".into() } else { "NVIDIA Profile Inspector ещё не скачан.".into() })),
            ..t("game.nvidia", "Профиль драйвера NVIDIA (LLC)")
        },
        Tweak {
            summary: "Видеокарта не сбрасывает частоты, даже на рабочем столе",
            details: "На сотнях FPS видеокарта загружена слабо, сбрасывает частоты и тратит время на их подъём. Твик \
                      держит её в состоянии P0 постоянно. Цена: +20–40 Вт в простое, выше температура и шум. Только \
                      для тех, кому мало режима «Максимальная производительность» в драйвере.",
            needs: &[Need::Nvidia],
            reboot: true,
            dynamic: Some(|e, _, _| sys::nvidia_keys(e).into_iter().map(|k| reg(k, "DisableDynamicPstate", 1)).collect()),
            note: Some(|_, s| s.laptop.then(|| "Это ноутбук: видеокарта перестанет засыпать и будет разряжать батарею. Не рекомендуется.".into())),
            ..t("game.nvidia.pstate", "NVIDIA: всегда максимальные частоты")
        },
        Tweak {
            summary: "Без оверлея, Remote Play и всплывающих окон во время игры",
            details: "Во всех профилях Steam выключает внутриигровой оверлей, звук и уведомления скриншотов, Remote Play \
                      и уведомления во время игры; в самом клиенте — ускорение веб-страниц на видеокарте и плавную \
                      прокрутку. Меняются только эти ключи: библиотека, облако и параметры запуска не трогаются. Steam \
                      закрывается перед изменением, иначе он перезапишет настройки при выходе.",
            needs: &[Need::Steam],
            entries: STEAM_REG.iter().map(|n| reg(STEAM, *n, 0)).collect(),
            apply: Some(|e, s, _| steam_files(e, s, true)),
            revert: Some(|e, s, _| steam_files(e, s, false)),
            revert_default: Some(|e, s| steam_files(e, s, false)),
            status: Some(|e, s| {
                let reg_ok = STEAM_REG.iter().all(|n| e.reg_u32(STEAM, n) == Some(0));
                match (reg_ok, steam_overlay_off(s)) {
                    (true, None | Some(true)) => Status::new(State::Applied, "применено"),
                    (false, None | Some(false)) => Status::new(State::Default, "по умолчанию"),
                    _ => Status::new(State::Partial, "частично"),
                }
            }),
            ..t("game.steam", "Steam без оверлея и уведомлений")
        },
        Tweak {
            kind: Kind::Page(Tool::Play),
            impact: Impact::Medium,
            summary: "Проверка сети, сглаживание потерь, пауза фона и отчёт после матча",
            details: "Перед игрой проверяет сеть и подбирает «Буферизацию для сглаживания потерь» (cl_net_buffer_ticks). \
                      На время матча ставит на паузу фоновые службы, по желанию выключает поиск сетей Wi-Fi и простой \
                      процессора. Во время игры пишет «чёрный ящик»: потери до роутера, провайдера и Valve, частоту \
                      процессора, температуру видеокарты, память. После выхода из игры всё возвращается, а вы видите, \
                      в какие минуты было плохо и почему.",
            needs: &[Need::Cs2],
            revert: Some(crate::tools::play::restore),
            status: Some(|e, _| match () {
                () if crate::tools::play::session_pending(e) => Status::new(State::Partial, "сеанс не завершён"),
                () if e.record("tool.play").is_some() => Status::new(State::Info, "сглаживание задано"),
                () => Status::new(State::Info, "инструмент"),
            }),
            ..t("tool.play", "Запуск CS2 с проверкой и «чёрным ящиком»")
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dx_string_keeps_other_settings() {
        let cur = "VRROptimizeEnable=0;SwapEffectUpgradeEnable=1;";
        assert_eq!(dx_setting(cur, "SwapEffectUpgradeEnable", Some("0")), "VRROptimizeEnable=0;SwapEffectUpgradeEnable=0;");
        assert_eq!(dx_setting(cur, "SwapEffectUpgradeEnable", None), "VRROptimizeEnable=0;");
        assert_eq!(dx_setting("SwapEffectUpgradeEnable=1;", "SwapEffectUpgradeEnable", None), "");
    }

    #[test]
    fn nvidia_profile_is_complete() {
        let xml = nvidia_profile_xml();
        assert_eq!(xml.matches("<ProfileSetting>").count(), 43);
        assert!(xml.contains("<SettingID>983295</SettingID><SettingValue>AAAAQAAAAAA=</SettingValue><ValueType>Binary</ValueType>"));
    }
}
