//! Раздел «Игра и задержки»: Windows и Steam. Профиль драйвера NVIDIA — в `nvidia.rs`.

use super::*;
use crate::sys;
use crate::vdf::Vdf;
use serde_json::json;
use std::path::{Path, PathBuf};

const GCS: &str = r"HKCU\System\GameConfigStore";
const GAME_BAR: &str = r"HKCU\Software\Microsoft\GameBar";
const DX_PREFS: &str = r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences";
const DX_GLOBAL: &str = "DirectXUserGlobalSettings";
const GRAPHICS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
const KERNEL: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\kernel";
const MOUSE: &str = r"HKCU\Control Panel\Mouse";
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
        "На Ryzen X3D с двумя кристаллами драйвер AMD использует игровой режим и Game Bar для выбора кристалла с 3D V-Cache."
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

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Game, id, title);
    vec![
        Tweak {
            summary: "Эксклюзивный полный экран или полноэкранная оптимизация Windows",
            details: "Режим FSE отключает полноэкранную оптимизацию Windows для игр. Режим экрана самой CS2 задаётся \
                      в её настройках видео.",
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
            summary: "Без оверлея Xbox, фоновой записи и игрового режима",
            details: "Отключает игровой режим, запись клипов и оверлей Game Bar. Для ссылок ms-gamebar задаётся \
                      обработчик, чтобы Windows не открывала окно поиска приложения.",
            impact: Impact::Medium,
            entries: {
                let mut list = vec![
                    reg(GCS, "GameDVR_Enabled", 0).or(0),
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
            summary: "Аппаратное планирование очереди кадров",
            details: "HAGS передаёт часть работы по планированию графических задач видеокарте. Доступность функции \
                      зависит от видеокарты и драйвера.",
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
            summary: "Направляет прерывания системного таймера на ядро 0",
            details: "Параметр SerializeTimerExpiration задаёт обработку системного таймера на ядре 0. Разрешение \
                      таймера отображается на странице «Замер DPC и ISR».",
            reboot: true,
            entries: vec![reg(KERNEL, "SerializeTimerExpiration", 1)],
            ..t("game.timer", "Системный таймер только на ядре 0")
        },
        Tweak {
            summary: "Автоматический выбор режима MMCSS по сетевому драйверу",
            details: "В автоматическом режиме программа отключает MMCSS для NetAdapterCx и включает для NDIS с \
                      параметром SystemResponsiveness = 10. Служба также участвует в обработке звука.",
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
                Some((_, why)) => format!("Автоматический выбор — {why}."),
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
            summary: "Предпочтение дискретной видеокарты для cs2.exe",
            details: "В настройках графики Windows для cs2.exe выбирается «Высокая производительность». Выбор \
                      применяется на компьютерах с несколькими графическими адаптерами.",
            impact: Impact::High,
            needs: &[Need::Cs2],
            dynamic: Some(|_, s, _| vec![text(DX_PREFS, cs2_path(s), "GpuPreference=2;")]),
            note: Some(|_, s| Some(format!("Путь к игре: {}", cs2_path(s)))),
            ..t("game.cs2.gpu", "Видеокарта для CS2")
        },
        Tweak {
            summary: "Отключает Fault Tolerant Heap и очищает список приложений",
            details: "После сбоев Windows может включить для приложения дополнительную обработку ошибок памяти. \
                      Отключение FTH убирает эту обработку, в том числе для уже добавленных программ.",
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

// ----- Steam -----

/// Файл профиля, путь к ключу, значение пункта и значение самого Steam.
type SteamValue = (&'static str, &'static [&'static str], &'static str, &'static str);

const STEAM_VALUES: [SteamValue; 5] = [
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

/// Файлы профилей Steam, в которых лежат эти настройки.
fn steam_docs(s: &Sys) -> Vec<(PathBuf, &'static str, Vdf)> {
    let mut files: Vec<&str> = STEAM_VALUES.iter().map(|v| v.0).collect();
    files.dedup();
    let paths = s.steam_users().into_iter().flat_map(|u| files.iter().map(move |f| (u.join(f), *f)).collect::<Vec<_>>());
    paths.filter_map(|(path, file)| Some((path.clone(), file, Vdf::read(&path)?))).collect()
}

/// Меняет файлы профилей: `value` — новое значение ключа, `None` — ключа нет.
fn steam_files(e: &mut Engine, s: &Sys, value: impl Fn(&Path, &'static SteamValue) -> Keep) -> Res {
    stop_steam(e, s)?;
    for (path, file, mut doc) in steam_docs(s) {
        let mut changed = false;
        for v in STEAM_VALUES.iter().filter(|v| v.0 == file) {
            changed |= match value(&path, v) {
                Keep::AsIs => false,
                Keep::Absent => doc.remove(v.1),
                Keep::Value(x) => doc.set(v.1, &x),
            };
        }
        if changed {
            e.write_file(&path, doc.text())?;
        }
    }
    Ok(())
}

/// Что сделать со значением файла Steam.
enum Keep {
    AsIs,
    Absent,
    Value(String),
}

/// Исходные значения берутся из копии файла, снятой перед первым изменением. Сам файл не возвращается: Steam
/// дописывает в него всё остальное. Нет копии в записи — программа этот файл не меняла.
fn steam_restore(e: &mut Engine, s: &Sys, rec: &Record) -> Res {
    let mut originals: Vec<(String, Option<Vdf>)> = vec![];
    for f in &rec.files {
        // Путь к себе Steam пишет то с заглавной буквой диска, то со строчной: исходная копия — первая
        let path = f.path.to_lowercase();
        if originals.iter().all(|(p, _)| *p != path) {
            let doc = Vdf::read(Path::new(&f.backup));
            if doc.is_none() {
                e.log(Level::Warn, format!("Нет копии {}: ставятся значения Steam", f.backup));
            }
            originals.push((path, doc));
        }
    }
    steam_files(e, s, |path, v| {
        let path = path.display().to_string().to_lowercase();
        match originals.iter().find(|(p, _)| *p == path) {
            None => Keep::AsIs,
            Some((_, None)) => Keep::Value(v.3.into()),
            Some((_, Some(doc))) => doc.get(v.1).map_or(Keep::Absent, Keep::Value),
        }
    })
}

/// Сколько значений во всех профилях Steam уже как нужно и включён ли где-нибудь оверлей.
fn steam_state(s: &Sys) -> (usize, usize, bool) {
    let (mut ok, mut total, mut overlay) = (0, 0, false);
    for (_, file, doc) in steam_docs(s) {
        for v in STEAM_VALUES.iter().filter(|v| v.0 == file) {
            let set = doc.get(v.1).as_deref() == Some(v.2);
            ok += usize::from(set);
            total += 1;
            overlay |= !set && v.1 == STEAM_VALUES[0].1;
        }
    }
    (ok, total, overlay)
}

const STEAM_REG: [&str; 5] = ["GPUAccelWebViewsV3", "GPUAccelWebViewsV2", "GPUAccelWebViews", "SmoothScrollWebViews", "H264HWAccel"];

/// Пункты, которые идут после настроек CS2.
pub fn more() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Game, id, title);
    vec![
        super::nvidia::tweak(),
        Tweak {
            summary: "Без оверлея, Remote Play и всплывающих окон во время игры",
            details: "Во всех профилях Steam выключает внутриигровой оверлей, звук и уведомления скриншотов, Remote Play \
                      и уведомления во время игры; в самом клиенте — ускорение веб-страниц на видеокарте и плавную \
                      прокрутку. Меняются только эти ключи: библиотека, облако и параметры запуска не трогаются. Steam \
                      закрывается перед изменением, иначе он перезапишет настройки при выходе.",
            needs: &[Need::Steam],
            entries: STEAM_REG.iter().map(|n| reg(STEAM, *n, 0)).collect(),
            apply: Some(|e, s, _| steam_files(e, s, |_, v| Keep::Value(v.2.into()))),
            revert: Some(steam_restore),
            revert_default: Some(|e, s| steam_files(e, s, |_, v| Keep::Value(v.3.into()))),
            status: Some(|e, s| {
                let reg_ok = STEAM_REG.iter().filter(|n| e.reg_u32(STEAM, n) == Some(0)).count();
                let (ok, total, overlay) = steam_state(s);
                match () {
                    () if reg_ok == STEAM_REG.len() && ok == total => Status::new(State::Applied, "применено"),
                    () if reg_ok < STEAM_REG.len() && (total == 0 || overlay) => Status::new(State::Default, "по умолчанию"),
                    () => Status::ratio(reg_ok + ok, STEAM_REG.len() + total),
                }
            }),
            ..t("game.steam", "Steam без оверлея и уведомлений")
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    /// Оверлей человек выключил сам, трансляцию не трогал. Откат возвращает именно это, а не «всё включено».
    #[test]
    fn steam_files_return_to_what_the_person_had() {
        const MINE: &str = "\"UserLocalConfigStore\"\n{\n\t\"system\"\n\t{\n\t\t\"EnableGameOverlay\"\t\t\"0\"\n\t\t\"InGameOverlayScreenshotPlaySound\"\t\t\"1\"\n\t}\n\t\"streaming_v2\"\n\t{\n\t}\n}\n";
        const DONE: &str = "\"UserLocalConfigStore\"\n{\n\t\"system\"\n\t{\n\t\t\"EnableGameOverlay\"\t\t\"0\"\n\t\t\"InGameOverlayScreenshotNotification\"\t\t\"0\"\n\t\t\"InGameOverlayScreenshotPlaySound\"\t\t\"0\"\n\t}\n\t\"streaming_v2\"\n\t{\n\t\t\"EnableStreaming\"\t\t\"0\"\n\t}\n}\n";
        let mut sb = Sandbox::new();
        let s = super::super::cs2::tests::with_steam(&sb);
        let t = more().into_iter().find(|t| t.id == "game.steam").unwrap();
        let file = |n: usize| s.steam_users()[n].join(r"config\localconfig.vdf");
        for (n, text) in [(0, MINE), (1, DONE)] {
            std::fs::create_dir_all(file(n).parent().unwrap()).unwrap();
            std::fs::write(file(n), text).unwrap();
        }
        assert_ne!(status(&t, &sb.e, &s).state, State::Applied);
        for _ in 0..2 {
            apply(&t, None, &mut sb.e, &s).unwrap();
            assert_eq!(status(&t, &sb.e, &s).state, State::Applied);
        }
        // Второй профиль снова с оверлеем: первый его больше не скрывает
        let steam_wrote = DONE.replace("\"EnableGameOverlay\"\t\t\"0\"", "\"EnableGameOverlay\"\t\t\"1\"");
        std::fs::write(file(1), steam_wrote).unwrap();
        assert_eq!(status(&t, &sb.e, &s).state, State::Partial);
        std::fs::write(file(1), DONE).unwrap();

        // Steam после применения дописал в файл своё: откат это не теряет
        let now = std::fs::read_to_string(file(0)).unwrap();
        std::fs::write(file(0), now.replace("\t\"system\"", "\t\"news\"\t\t\"5\"\n\t\"system\"")).unwrap();
        revert(&t, &mut sb.e, &s).unwrap();
        assert_eq!(std::fs::read_to_string(file(0)).unwrap(), MINE.replace("\t\"system\"", "\t\"news\"\t\t\"5\"\n\t\"system\""));
        assert_eq!(std::fs::read_to_string(file(1)).unwrap(), DONE, "этот файл программа не меняла");
    }

    #[test]
    fn dx_string_keeps_other_settings() {
        let cur = "VRROptimizeEnable=0;SwapEffectUpgradeEnable=1;";
        assert_eq!(dx_setting(cur, "SwapEffectUpgradeEnable", Some("0")), "VRROptimizeEnable=0;SwapEffectUpgradeEnable=0;");
        assert_eq!(dx_setting(cur, "SwapEffectUpgradeEnable", None), "VRROptimizeEnable=0;");
        assert_eq!(dx_setting("SwapEffectUpgradeEnable=1;", "SwapEffectUpgradeEnable", None), "");
    }
}
