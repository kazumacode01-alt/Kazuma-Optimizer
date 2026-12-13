//! Раздел «Игра и задержки»: Windows и драйвер.

use super::*;
use crate::sys;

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

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Game, id, title);
    vec![
        Tweak {
            summary: "Игра выводит кадры напрямую, минуя композитор Windows",
            details: "По умолчанию Windows подменяет полный экран «оптимизированным» (FSO): кадры проходят через \
                      композитор DWM, это около 0,1 мс на кадр и лишняя синхронизация. FSE — настоящий эксклюзивный \
                      полный экран. Включается сразу для всех игр. В самой CS2 должен стоять режим «Полный экран».",
            impact: Impact::Medium,
            choices: vec![
                Choice {
                    key: "fse",
                    label: "Эксклюзивный полный экран (FSE)",
                    short: "FSE",
                    recommended: true,
                    entries: vec![
                        reg(GCS, "GameDVR_FSEBehaviorMode", 2),
                        reg(GCS, "GameDVR_HonorUserFSEBehaviorMode", 1),
                        reg(GCS, "GameDVR_DXGIHonorFSEWindowsCompatible", 1),
                        reg(GCS, "GameDVR_FSEBehavior", 2),
                        reg(GCS, "GameDVR_DSEBehavior", 2),
                        reg(GCS, "GameDVR_EFSEFeatureFlags", 0),
                    ],
                },
                Choice {
                    key: "fso",
                    label: "Как в Windows (FSO)",
                    short: "FSO",
                    recommended: false,
                    entries: vec![
                        reg(GCS, "GameDVR_FSEBehaviorMode", 0),
                        reg(GCS, "GameDVR_HonorUserFSEBehaviorMode", 0),
                        reg(GCS, "GameDVR_DXGIHonorFSEWindowsCompatible", 0),
                        unset(GCS, "GameDVR_FSEBehavior"),
                        unset(GCS, "GameDVR_DSEBehavior"),
                    ],
                },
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
                    list.push(reg(&key, "(Default)", format!("URL:{proto}").as_str()));
                    list.push(reg(&key, "URL Protocol", ""));
                    list.push(reg(&key, "NoOpenWith", ""));
                    list.push(reg(format!(r"{key}\shell\open\command"), "(Default)", stub.as_str()));
                }
                list
            },
            note: Some(x3d_note),
            ..t("game.gamebar", "Отключить Game Bar и Игровой режим")
        },
        Tweak {
            summary: "Очередью кадров управляет сама видеокарта",
            details: "Без HAGS команды на видеокарту отправляет системный поток, и при всплеске прерываний кадр ждёт \
                      дольше: FPS тот же, но картинка сильнее отстаёт. С HAGS этим занимается процессор на видеокарте. \
                      Нужна GTX 10xx, RX 5000 или новее.",
            impact: Impact::Medium,
            reboot: true,
            choices: vec![
                Choice { key: "on", label: "Включить", short: "включено", recommended: true, entries: vec![reg(GRAPHICS, "HwSchMode", 2)] },
                Choice { key: "off", label: "Выключить", short: "выключено", recommended: false, entries: vec![reg(GRAPHICS, "HwSchMode", 1)] },
            ],
            revert_default: Some(|e, _| e.delete_reg(GRAPHICS, "HwSchMode")),
            ..t("game.hags", "Аппаратное планирование GPU (HAGS)")
        },
        Tweak {
            summary: "Фоновые потоки реже прерывают поток игры",
            details: "Win32PrioritySeparation задаёт длину квантов процессора. 0x18 — фиксированный длинный квант: \
                      фоновый поток с тем же приоритетом не вытеснит поток игры посреди работы. Действует сразу.",
            choices: vec![
                Choice { key: "18", label: "0x18 — фиксированный длинный квант", short: "0x18", recommended: true, entries: vec![reg(PRIORITY, "Win32PrioritySeparation", 0x18)] },
                Choice { key: "26", label: "0x26 — короткий квант, приоритет активного окна", short: "0x26", recommended: false, entries: vec![reg(PRIORITY, "Win32PrioritySeparation", 0x26)] },
                Choice { key: "default", label: "2 — как в Windows", short: "по умолчанию", recommended: false, entries: vec![reg(PRIORITY, "Win32PrioritySeparation", 2)] },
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
            summary: "Движение указателя 1:1, без ускорения",
            details: "Выключает «Повышенную точность установки указателя» и ставит скорость 6 из 11. CS2 читает мышь \
                      напрямую, поэтому в матче ничего не изменится, а на рабочем столе и в играх без raw input \
                      движение станет линейным. Действует после повторного входа в систему.",
            entries: vec![
                reg(MOUSE, "MouseSpeed", "0").or("1"),
                reg(MOUSE, "MouseThreshold1", "0").or("6"),
                reg(MOUSE, "MouseThreshold2", "0").or("10"),
                reg(MOUSE, "MouseSensitivity", "10").or("10"),
            ],
            ..t("game.mouse", "Мышь без акселерации")
        },
        Tweak {
            summary: "Игра не запустится на встроенной графике",
            details: "Задаёт для cs2.exe предпочтение «Высокая производительность» в настройках графики Windows. \
                      Критично для ноутбуков с двумя видеокартами. На ПК с одной видеокартой ничего не меняет.",
            impact: Impact::High,
            needs: &[Need::Cs2],
            dynamic: Some(|_, s| vec![reg(DX_PREFS, cs2_path(s), "GpuPreference=2;")]),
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
        Tweak {
            summary: "Видеокарта не сбрасывает частоты, даже на рабочем столе",
            details: "На сотнях FPS видеокарта загружена слабо, сбрасывает частоты и тратит время на их подъём. Твик \
                      держит её в состоянии P0 постоянно. Цена: +20–40 Вт в простое, выше температура и шум. Только \
                      для тех, кому мало режима «Максимальная производительность» в драйвере.",
            needs: &[Need::Nvidia],
            reboot: true,
            dynamic: Some(|e, _| sys::nvidia_keys(e).into_iter().map(|k| reg(k, "DisableDynamicPstate", 1)).collect()),
            note: Some(|_, s| s.laptop.then(|| "Это ноутбук: видеокарта перестанет засыпать и будет разряжать батарею. Не рекомендуется.".into())),
            ..t("game.nvidia.pstate", "NVIDIA: всегда максимальные частоты")
        },
    ]
}

/// Веб-помощники, которые живут весь сеанс.
const BACKGROUND: [&str; 6] =
    ["steamwebhelper.exe", "msedgewebview2.exe", "EpicWebHelper.exe", "OneDrive.exe", "PhoneExperienceHost.exe", "Widgets.exe"];

#[cfg(test)]
mod tests {
    use super::dx_setting;

    #[test]
    fn dx_string_keeps_other_settings() {
        let cur = "VRROptimizeEnable=0;SwapEffectUpgradeEnable=1;";
        assert_eq!(dx_setting(cur, "SwapEffectUpgradeEnable", Some("0")), "VRROptimizeEnable=0;SwapEffectUpgradeEnable=0;");
        assert_eq!(dx_setting(cur, "SwapEffectUpgradeEnable", None), "VRROptimizeEnable=0;");
        assert_eq!(dx_setting("SwapEffectUpgradeEnable=1;", "SwapEffectUpgradeEnable", None), "");
    }
}
