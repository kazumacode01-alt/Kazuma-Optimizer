//! Раздел «Защита и обновления». Здесь производительность покупается ценой защиты.

use super::util::{disable_services, disable_tasks, remove_triggers};
use super::*;
use crate::engine::Mode;
use crate::engine::system::StartType;
use serde_json::json;
use std::path::PathBuf;

const DG: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\DeviceGuard";
const HVCI: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity";
const CG: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\CredentialGuard";
const MM: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
const UAC: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const BITLOCKER: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\BitLocker";
const WU: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate";
const AU: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU";
const LEGACY_AU: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update";

/// Службы обновлений. WaaSMedicSvc защищена системой: если её не выключить, она со временем вернёт остальные.
const UPDATE_SERVICES: [&str; 6] = ["wuauserv", "UsoSvc", "WaaSMedicSvc", "uhssvc", "BITS", "DoSvc"];

const UPDATE_TASKS: [&str; 15] = [
    r"\Microsoft\Windows\WindowsUpdate\Scheduled Start",
    r"\Microsoft\Windows\WindowsUpdate\UpdatesDeployment",
    r"\Microsoft\Windows\UpdateOrchestrator\Schedule Scan",
    r"\Microsoft\Windows\UpdateOrchestrator\Schedule Scan Static Task",
    r"\Microsoft\Windows\UpdateOrchestrator\USO_UxBroker",
    r"\Microsoft\Windows\UpdateOrchestrator\UpdateModelTask",
    r"\Microsoft\Windows\UpdateOrchestrator\MusUx_UpdateInterval",
    r"\Microsoft\Windows\UpdateOrchestrator\Reboot",
    r"\Microsoft\Windows\UpdateOrchestrator\Reboot_AC",
    r"\Microsoft\Windows\UpdateOrchestrator\Reboot_BAT",
    r"\Microsoft\Windows\InstallService\ScanForUpdates",
    r"\Microsoft\Windows\InstallService\ScanForUpdatesAsUser",
    r"\Microsoft\Windows\WaaSMedic\PerformRemediation",
    r"\Microsoft\Windows\WindowsUpdate\sih",
    r"\Microsoft\Windows\WindowsUpdate\sihboot",
];

const DRIVER_TASKS: [&str; 6] = [
    r"\Microsoft\Windows\Device Setup\Metadata Refresh",
    r"\Microsoft\Windows\Plug and Play\Device Install Group Policy",
    r"\Microsoft\Windows\Plug and Play\Device Install Reboot Required",
    r"\Microsoft\Windows\Plug and Play\Sysprep Generalize Drivers",
    r"\Microsoft\Windows\InstallService\SmartRetry",
    r"\Microsoft\Windows\InstallService\WakeUpAndContinueUpdates",
];

const DRIVER_HOSTS: [&str; 2] = ["dmd.metaservices.microsoft.com", "www.dmd.metaservices.microsoft.com"];

/// Скрипты автора LLC из версии 2.x: Защитник и снятие её блокировок. Встроены в программу как есть.
const DEFENDER_PS1: &str = include_str!("../../assets/llc/Defender.ps1");
const UPDATES_PS1: &str = include_str!("../../assets/llc/WindowsUpdate.ps1");
const DRIVERS_PS1: &str = include_str!("../../assets/llc/DriverUpdates.ps1");
const RUN_ONCE: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce";

/// Перезагрузка в Безопасный режим: запись RunOnce со «*» выполняется и там, поэтому программа
/// откроется сама на этом пункте.
fn enter_safe_mode(e: &mut Engine) -> Res {
    e.set_flag("ResumeScreen", Some(json!("sec.defender")))?;
    let exe = std::env::current_exe().map_err(|x| x.to_string())?;
    e.set_reg(RUN_ONCE, "*KazumaOptimizer", format!("\"{}\" --resume sec.defender", exe.display()).as_str())?;
    e.exec_ok("bcdedit", &["/set", "{current}", "safeboot", "minimal"])?;
    e.exec_ok("shutdown", &["/r", "/t", "5", "/c", "Kazuma Optimizer: перезагрузка в Безопасный режим"]).map(drop)
}

fn leave_safe_mode(e: &mut Engine) -> Res {
    e.set_flag("ResumeScreen", None)?;
    e.delete_reg(RUN_ONCE, "*KazumaOptimizer")?;
    e.exec("bcdedit", &["/deletevalue", "{current}", "safeboot"])?;
    e.exec_ok("shutdown", &["/r", "/t", "5", "/c", "Kazuma Optimizer: возврат в обычный режим"]).map(drop)
}

fn defender_script(e: &mut Engine, mode: &str) -> Res {
    match e.run_script("Defender.ps1", DEFENDER_PS1, &[mode])? {
        0 => Ok(()),
        c => Err(format!("Скрипт Защитника завершился с кодом {c}")),
    }
}

/// Блокировка драйверов версии 2.x: разделы заперты на запись, снимает её только её скрипт.
fn old_driver_lock(e: &Engine) -> bool {
    e.mode() != Mode::Test && e.reg_u32(r"HKLM\SOFTWARE\WUBlocker", "DriverUpdatesLocked") == Some(1)
}

fn defender_targets(s: &Sys) -> (Vec<String>, Vec<String>) {
    let mut paths = vec![];
    if let Some(steam) = &s.steam {
        paths.extend(crate::sys::steam_libraries(steam).into_iter().map(|l| l.join("steamapps")).filter(|p| p.is_dir()).map(|p| p.display().to_string()));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        for rel in [r"NVIDIA\DXCache", r"NVIDIA\GLCache", "D3DSCache", r"AMD\DxCache", r"AMD\DxcCache"] {
            let p = local.join(rel);
            if p.is_dir() {
                paths.push(p.display().to_string());
            }
        }
    }
    (paths, vec!["cs2.exe".into()])
}

fn strings(rec: &Record, key: &str) -> Vec<String> {
    rec.data.get(key).map(crate::engine::state::as_list).unwrap_or_default().iter().filter_map(|v| v.as_str().map(String::from)).collect()
}

/// Признак полной блокировки версии 2.x (с правами TrustedInstaller): снимает её только её скрипт.
fn old_full_block(e: &Engine) -> bool {
    let renamed = crate::engine::system_root().join(r"System32\WaaSMedicSvc.dll.wublocker.bak").exists();
    let marked = e.key_exists(r"HKLM\SOFTWARE\WUBlocker") && e.reg_str(WU, "WUServer").as_deref() == Some("http://localhost");
    e.mode() != Mode::Test && e.record("sec.updates").is_none() && (renamed || marked)
}

fn uac(key: &'static str, label: &'static str, short: &'static str, lua: u32, admin: u32, secure: u32) -> Choice {
    ch(key, label, short).with(vec![
        reg(UAC, "EnableLUA", lua),
        reg(UAC, "ConsentPromptBehaviorAdmin", admin),
        reg(UAC, "ConsentPromptBehaviorUser", 3),
        reg(UAC, "PromptOnSecureDesktop", secure),
        reg(UAC, "EnableInstallerDetection", 1),
    ])
}

fn vbs_status(e: &Engine, _: &Sys) -> Status {
    let off = e.bcd("hypervisorlaunchtype").is_some_and(|v| v.eq_ignore_ascii_case("off"));
    let vbs = e.reg_u32(DG, "EnableVirtualizationBasedSecurity");
    match () {
        () if off || vbs == Some(0) => Status::new(State::Applied, "всё выключено").with("off"),
        () if e.reg_u32(HVCI, "Enabled") == Some(1) => Status::new(State::Default, "VBS + HVCI").with("on"),
        () if vbs.is_some() => Status::new(State::Applied, "VBS вкл, HVCI выкл").with("nohvci"),
        () => Status::new(State::Default, "по умолчанию"),
    }
}

/// Политики, общие для блокировки и ручного режима.
fn update_choice(key: &'static str, label: &'static str, short: &'static str, block: bool, manual: bool) -> Choice {
    let on = |name: &str, v: u32, yes: bool| if yes { reg(if name == "NoAutoUpdate" || name == "AUOptions" || name == "UseWUServer" { AU } else { WU }, name, v) } else { unset(if name == "NoAutoUpdate" || name == "AUOptions" || name == "UseWUServer" { AU } else { WU }, name) };
    let s = |name: &str, v: &str, yes: bool| if yes { text(WU, name, v) } else { unset(WU, name) };
    ch(key, label, short).with(vec![
        on("NoAutoUpdate", 1, block || manual),
        on("SetAllowOptionalContent", 0, block || manual),
        on("AUOptions", 1, block),
        on("UseWUServer", 1, block),
        on("DisableWindowsUpdateAccess", 1, block),
        on("SetDisableUXWUAccess", 1, block),
        s("WUServer", "http://localhost", block),
        s("WUStatusServer", "http://localhost", block),
        if block { reg(LEGACY_AU, "AUOptions", 1) } else { unset(LEGACY_AU, "AUOptions") },
    ])
}

/// Возвращает службы и задачи обновлений, если вариант сменили с полной блокировки на более мягкий.
fn undo_block(e: &mut Engine) -> Res {
    let Some(rec) = e.record("sec.updates").cloned() else { return Ok(()) };
    for s in &rec.services {
        let start = match (s.start, s.delayed) {
            (2, true) => StartType::AutomaticDelayed,
            (2, false) => StartType::Automatic,
            (4, _) => StartType::Disabled,
            _ => StartType::Manual,
        };
        e.set_service_start(&s.name, start)?;
    }
    for t in &rec.tasks {
        if t.enabled {
            let _ = e.set_task(&t.path, true);
        }
    }
    Ok(())
}

fn updates_status(e: &Engine, s: &Sys) -> Status {
    if old_full_block(e) {
        return Status::new(State::Applied, "заблокированы версией 2.x");
    }
    let t = tweaks().into_iter().find(|t| t.id == "sec.updates").expect("пункт есть в каталоге");
    for (key, text) in [("block", "заблокированы"), ("manual", "ручной режим")] {
        if t.all_entries(e, s, Some(key)).iter().all(|x| x.is_set(e)) {
            return Status::new(State::Applied, text).with(key);
        }
    }
    Status::new(State::Default, "автоматически").with("auto")
}

fn driver_entries(e: &Engine, _: &Sys, _: Option<&str>) -> Vec<Entry> {
    // Разделы MDM PolicyManager часто принадлежат SYSTEM — пишем, только если можно
    [
        (r"HKLM\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings", "ExcludeWUDriversInQualityUpdate"),
        (r"HKLM\SOFTWARE\Microsoft\PolicyManager\current\device\Update", "ExcludeWUDriversInQualityUpdate"),
        (r"HKLM\SOFTWARE\Microsoft\PolicyManager\default\Update\ExcludeWUDriversInQualityUpdate", "value"),
    ]
    .into_iter()
    .filter(|(k, _)| e.mode() == Mode::Test || e.key_writable(k))
    .map(|(k, n)| reg(k, n, 1))
    .collect()
}

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Security, id, title);
    let dsearch = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching";
    let dpolicy = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DriverSearching";
    let devinst = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeviceInstall\Settings";
    vec![
        Tweak {
            kind: Kind::Action,
            lowers_security: true,
            impact: Impact::Medium,
            summary: "Отключить или включить обратно через Безопасный режим",
            details: "Потоки и службы Защитника постоянно тратят процессор: сканирование, облачные проверки, защита в \
                      реальном времени. Скрипт автора LLC выключает его обратимо, без вырезания из системы, — включить \
                      можно этим же пунктом. Работает только в Безопасном режиме: программа сама перезагрузит компьютер \
                      туда и откроется на этом пункте, а после выполнения вернёт обычную загрузку. Отключение выключает \
                      и брандмауэр. Мягкая альтернатива без перезагрузок — следующий пункт с исключениями.",
            choices: vec![
                ch("safeboot", "Перезагрузиться в Безопасный режим", "в Безопасный режим").rec().only(&[Need::NotSafeMode]),
                ch("disable", "Отключить Защитник", "отключить").rec().only(&[Need::SafeMode]),
                ch("enable", "Включить Защитник обратно", "включить").only(&[Need::SafeMode]),
                ch("normal", "Выйти из Безопасного режима и перезагрузиться", "обычный режим").only(&[Need::SafeMode]),
                ch("open", "Открыть «Безопасность Windows»", "открыть").only(&[Need::NotSafeMode]),
            ],
            apply: Some(|e, _, c| match c {
                Some("safeboot") => enter_safe_mode(e),
                Some("disable") => defender_script(e, "DISABLE"),
                Some("enable") => defender_script(e, "ENABLE"),
                Some("normal") => leave_safe_mode(e),
                _ => e.open_item("windowsdefender:", None),
            }),
            status: Some(|e, s| {
                let mode = if s.safe_mode { " · Безопасный режим" } else { "" };
                match e.service("WinDefend") {
                    None => Status::new(State::Info, "не установлен"),
                    Some(c) if c.start == 4 => Status::new(State::Info, format!("выключен{mode}")),
                    Some(_) => Status::new(State::Info, format!("включён{mode}")),
                }
            }),
            ..t("sec.defender", "Защитник Windows")
        },
        Tweak {
            lowers_security: true,
            summary: "Антивирус не проверяет игру, Steam и кэш шейдеров",
            details: "Защитник перестаёт проверять папки библиотек Steam, кэши шейдеров NVIDIA, AMD и DirectX и всё, что \
                      открывает cs2.exe. Загрузка карт и компиляция шейдеров больше не ждут антивирус. Цена: вредоносный \
                      файл в этих папках Защитник не заметит — ставьте туда только игры из Steam. Если Защитник \
                      выключен, пункт не нужен.",
            apply: Some(|e, s, _| {
                let (mut paths, mut procs) = defender_targets(s);
                if let Some(d) = s.probe.as_ref().and_then(|p| p.defender.as_ref()) {
                    paths.retain(|p| !d.paths.iter().any(|x| x.eq_ignore_ascii_case(p)));
                    procs.retain(|p| !d.processes.iter().any(|x| x.eq_ignore_ascii_case(p)));
                } else if e.mode() != Mode::Test {
                    return Err("Защитник выключен или недоступен — исключения не нужны.".into());
                }
                if !paths.is_empty() {
                    e.powershell(&format!("Защитник: исключить папки ({})", paths.len()), &format!("Add-MpPreference -ExclusionPath @({}) -ErrorAction Stop", util::ps_list(&paths)))?;
                }
                if !procs.is_empty() {
                    e.powershell("Защитник: исключить cs2.exe", &format!("Add-MpPreference -ExclusionProcess @({}) -ErrorAction Stop", util::ps_list(&procs)))?;
                }
                e.set_data("Paths", json!(paths));
                e.set_data("Processes", json!(procs));
                Ok(())
            }),
            revert: Some(|e, _, rec| {
                let (paths, procs) = (strings(rec, "Paths"), strings(rec, "Processes"));
                if !paths.is_empty() {
                    e.powershell("Защитник: убрать исключения папок", &format!("Remove-MpPreference -ExclusionPath @({}) -ErrorAction SilentlyContinue", util::ps_list(&paths)))?;
                }
                if !procs.is_empty() {
                    e.powershell("Защитник: убрать исключение cs2.exe", &format!("Remove-MpPreference -ExclusionProcess @({}) -ErrorAction SilentlyContinue", util::ps_list(&procs)))?;
                }
                Ok(())
            }),
            status: Some(|e, s| {
                let Some(d) = s.probe.as_ref().and_then(|p| p.defender.as_ref()) else { return Status::by_record(e, "sec.defender.excl", "исключения есть") };
                let (paths, procs) = defender_targets(s);
                let have = |x: &String, list: &[String]| list.iter().any(|y| y.eq_ignore_ascii_case(x));
                let ok = paths.iter().filter(|p| have(p, &d.paths)).count() + procs.iter().filter(|p| have(p, &d.processes)).count();
                Status::ratio(ok, paths.len() + procs.len())
            }),
            note: Some(|_, s| {
                let (paths, _) = defender_targets(s);
                Some(format!("Будут исключены папки ({}) и процесс cs2.exe.", paths.len()))
            }),
            ..t("sec.defender.excl", "Защитник: исключения для Steam и CS2")
        },
        Tweak {
            lowers_security: true,
            reboot: true,
            impact: Impact::Medium,
            summary: "Windows не скачивает и не ставит обновления сама",
            details: "Полная блокировка: политики направляют Windows Update на несуществующий сервер, службы обновлений \
                      и их триггеры выключаются, задачи проверки и перезагрузки — тоже. Windows больше не качает и не \
                      ставит обновления в фоне и не сбрасывает настройки. Ручной режим мягче: без фоновых загрузок, но \
                      «Проверить наличие обновлений» в Параметрах работает. Перед блокировкой установите все обновления.",
            choices: vec![
                update_choice("block", "Полностью заблокировать обновления", "заблокированы", true, false).rec(),
                update_choice("manual", "Ручной режим: только когда я сам нажму «Проверить»", "ручной режим", false, true),
                update_choice("auto", "Автоматически, как в Windows", "автоматически", false, false),
            ],
            default_choice: Some("auto"),
            apply: Some(|e, _, c| {
                if old_full_block(e) {
                    return Err("Действует блокировка версии 2.x — сначала снимите её кнопкой «Вернуть как было».".into());
                }
                if c != Some("block") {
                    return undo_block(e);
                }
                disable_services(e, &UPDATE_SERVICES, true)?;
                remove_triggers(e, &UPDATE_SERVICES)?;
                disable_tasks(e, &UPDATE_TASKS);
                Ok(())
            }),
            status: Some(updates_status),
            unlock: Some(|e, _| {
                if !old_full_block(e) {
                    return Ok(false);
                }
                e.run_script("WindowsUpdate.ps1", UPDATES_PS1, &["-Action", "Enable"])?;
                Ok(true)
            }),
            note: Some(|e, _| old_full_block(e).then(|| "Сейчас действует полная блокировка версии 2.x (с правами TrustedInstaller). «Вернуть как было» снимет её встроенным скриптом автора LLC в отдельном окне.".into())),
            ..t("sec.updates", "Обновления Windows")
        },
        Tweak {
            reboot: true,
            impact: Impact::Medium,
            summary: "Windows не подменит драйвер видеокарты из Центра обновления",
            details: "Блокирует скрытую фоновую установку драйверов: службу установки устройств и её сетевые триггеры, \
                      поиск драйверов через Windows Update, доставку драйверов через обновления, загрузку метаданных \
                      и панелей управления устройств. Иначе Windows может молча заменить драйвер, поставленный через \
                      NVCleanstall. Ручная установка драйверов и работа USB-устройств сохраняются.",
            entries: vec![
                reg(dsearch, "SearchOrderConfig", 0).or(1),
                reg(dsearch, "DontSearchWindowsUpdate", 1),
                reg(dsearch, "DriverUpdateWizardWuSearchEnabled", 0),
                reg(dpolicy, "SearchOrderConfig", 0),
                reg(dpolicy, "DontSearchWindowsUpdate", 1),
                reg(dpolicy, "DontPromptForWindowsUpdate", 1),
                reg(dpolicy, "DriverUpdateWizardWuSearchEnabled", 0),
                reg(devinst, "DisableSendGenericDriverNotFoundToWER", 1),
                reg(devinst, "DisableSendRequestAdditionalSoftwareToWER", 1),
                reg(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\DeviceInstaller", "DisableWuSearch", 1),
                reg(WU, "ExcludeWUDriversInQualityUpdate", 1),
                reg(r"HKLM\SOFTWARE\WOW6432Node\Policies\Microsoft\Windows\WindowsUpdate", "ExcludeWUDriversInQualityUpdate", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Device Metadata", "PreventDeviceMetadataFromNetwork", 1),
                reg(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Device Metadata", "PreventDeviceMetadataFromNetwork", 1).or(0),
                reg(LEGACY_AU, "IncludeRecommendedUpdates", 0),
            ],
            dynamic: Some(driver_entries),
            unlock: Some(|e, _| {
                if !old_driver_lock(e) {
                    return Ok(false);
                }
                e.run_script("DriverUpdates.ps1", DRIVERS_PS1, &["-Action", "Enable"])?;
                Ok(true)
            }),
            note: Some(|e, _| old_driver_lock(e).then(|| "Действует блокировка версии 2.x: её разделы заперты на запись. «Вернуть как было» снимет её встроенным скриптом автора LLC.".into())),
            apply: Some(|e, _, _| {
                if old_driver_lock(e) {
                    return Err("Автоустановка драйверов уже заблокирована версией 2.x.".into());
                }
                disable_services(e, &["DsmSvc", "wuqisvc"], true)?;
                remove_triggers(e, &["DsmSvc", "wuqisvc"])?;
                disable_tasks(e, &DRIVER_TASKS);
                e.set_hosts_block("drivers", &DRIVER_HOSTS)?;
                e.exec("ipconfig", &["/flushdns"]).map(drop)
            }),
            revert: Some(|e, _, _| e.remove_hosts_block("drivers", &DRIVER_HOSTS)),
            revert_default: Some(|e, _| {
                e.set_service_start("DsmSvc", StartType::Manual)?;
                util::enable_tasks(e, &DRIVER_TASKS)?;
                e.remove_hosts_block("drivers", &DRIVER_HOSTS)
            }),
            ..t("sec.drivers", "Без автоустановки драйверов")
        },
        Tweak {
            lowers_security: true,
            impact: Impact::High,
            reboot: true,
            summary: "Целостность памяти выключена, античит Faceit работает",
            details: "HVCI («Целостность памяти») проверяет код ядра через гипервизор и заметно снижает FPS. Оптимально \
                      для Faceit — VBS оставить, HVCI выключить: античит получает нужную ему виртуализацию, а основная \
                      потеря производительности уходит. Полное отключение даёт максимум FPS, но Faceit на некоторых \
                      аккаунтах может потребовать включить VBS — тогда верните первый вариант.",
            choices: vec![
                ch("nohvci", "VBS вкл, HVCI выкл — оптимально для Faceit", "VBS вкл, HVCI выкл").rec().with(vec![
                    reg(DG, "EnableVirtualizationBasedSecurity", 1),
                    reg(HVCI, "Enabled", 0),
                    reg(CG, "Enabled", 0),
                ]),
                ch("off", "Выключить VBS и HVCI полностью — максимум FPS", "всё выключено").with(vec![
                    reg(DG, "EnableVirtualizationBasedSecurity", 0),
                    reg(HVCI, "Enabled", 0),
                    reg(CG, "Enabled", 0),
                ]),
                ch("on", "Всё включено, как в Windows 11", "VBS + HVCI").with(vec![reg(DG, "EnableVirtualizationBasedSecurity", 1), reg(HVCI, "Enabled", 1)]),
            ],
            default_choice: Some("on"),
            apply: Some(|e, _, c| e.set_bcd("hypervisorlaunchtype", if c == Some("off") { "off" } else { "auto" })),
            status: Some(vbs_status),
            note: Some(|_, s| {
                let p = s.probe.as_ref()?;
                let vbs = match p.vbs_status? {
                    0 => "выключен",
                    1 => "включён, но не запущен",
                    2 => "работает",
                    _ => "?",
                };
                Some(format!("Сейчас в системе: VBS — {vbs}, HVCI — {}.", if p.hvci_running == Some(true) { "работает" } else { "не работает" }))
            }),
            ..t("sec.vbs", "VBS и целостность памяти (HVCI)")
        },
        Tweak {
            lowers_security: true,
            impact: Impact::Medium,
            reboot: true,
            summary: "Меньше накладных расходов на системные вызовы",
            details: "Выключает программные защиты от уязвимостей процессора (Spectre v2, Meltdown, Downfall). Прирост \
                      заметнее всего на Intel до 10-го поколения и там, где много системных вызовов — ввод, сеть, \
                      драйверы. На новых процессорах часть защит аппаратная, выигрыш меньше. Защита от атак через \
                      браузер и вредоносный код снижается.",
            entries: vec![reg(MM, "FeatureSettingsOverride", 0x0200_0003), reg(MM, "FeatureSettingsOverrideMask", 3)],
            ..t("sec.spectre", "Без защиты от Spectre и Meltdown")
        },
        Tweak {
            lowers_security: true,
            reboot: true,
            summary: "Программы получают права без затемнения экрана",
            details: "Как советует автор LLC: ползунок UAC на «Никогда не уведомлять» — права администратора без окна \
                      подтверждения, но UAC продолжает работать и приложения из Store запускаются. Полное отключение \
                      ломает Калькулятор, Фотографии, Терминал и некоторые VPN и для FPS не нужно.",
            choices: vec![
                uac("quiet", "Без уведомлений («Никогда не уведомлять»)", "без запросов", 1, 0, 0).rec(),
                uac("off", "Полностью отключить (ломает приложения из Store)", "выключен", 0, 0, 0),
                uac("default", "Как в Windows", "по умолчанию", 1, 5, 1),
            ],
            default_choice: Some("default"),
            ..t("sec.uac", "Контроль учётных записей (UAC)")
        },
        Tweak {
            lowers_security: true,
            summary: "Скачанные программы запускаются без окна SmartScreen",
            details: "Скачанные файлы больше не помечаются «из Интернета»: программы, установщики и архивы запускаются \
                      сразу, без проверки репутации и вопроса «Издатель не может быть проверен». Минус: Windows и Office \
                      перестают отличать файлы из Интернета — например, макросы в скачанных документах больше не \
                      блокируются.",
            entries: {
                let types = ".exe;.bat;.cmd;.msi;.vbs;.js;.lnk;.zip;.rar;.tar;.gz;.7z;.reg;.ps1";
                vec![
                    reg(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Attachments", "SaveZoneInformation", 1),
                    reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments", "SaveZoneInformation", 1),
                    text(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Associations", "LowRiskFileTypes", types),
                    text(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Associations", "LowRiskFileTypes", types),
                    reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings\Zones\3", "1806", 0).or(1),
                    reg(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Internet Settings\Zones\3", "1806", 0).or(1),
                    reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", "EnableSmartScreen", 0),
                    text(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer", "SmartScreenEnabled", "Off"),
                ]
            },
            ..t("sec.smartscreen", "Без SmartScreen для скачанных файлов")
        },
        Tweak {
            lowers_security: true,
            summary: "Диск не шифруется сам, процессор не тратится на шифрование",
            details: "Windows 11 часто сама шифрует системный диск. Программное шифрование добавляет работу процессору \
                      при каждом чтении и записи. Сначала расшифруйте диск (идёт в фоне), а когда расшифровка \
                      закончится — запретите шифрование и выключите службу. Если пользуетесь шифрованием осознанно, \
                      сначала убедитесь, что знаете ключ восстановления.",
            choices: vec![
                ch("off", "Запретить автошифрование и выключить службу BitLocker", "выключено").rec().with(vec![reg(BITLOCKER, "PreventDeviceEncryption", 1)]),
                ch("decrypt", "Расшифровать системный диск (в фоне)", "расшифровка").with(vec![reg(BITLOCKER, "PreventDeviceEncryption", 1)]),
            ],
            apply: Some(|e, s, c| {
                let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
                if c == Some("decrypt") {
                    return e.exec("manage-bde", &["-off", &drive]).map(drop);
                }
                if s.probe.as_ref().and_then(|p| p.bit_locker).is_some_and(|v| v != 0) {
                    return Err("Диск ещё зашифрован или расшифровывается — дождитесь окончания расшифровки.".into());
                }
                e.set_service_start("BDESVC", StartType::Disabled)
            }),
            revert_default: Some(|e, _| {
                e.delete_reg(BITLOCKER, "PreventDeviceEncryption")?;
                e.set_service_start("BDESVC", StartType::Manual)
            }),
            status: Some(|e, _| {
                let prevent = e.reg_u32(BITLOCKER, "PreventDeviceEncryption") == Some(1);
                let decrypting = e.record("sec.bitlocker").is_some_and(|r| r.choice.as_deref() == Some("decrypt"));
                match () {
                    () if prevent && e.service("BDESVC").is_some_and(|c| c.start == 4) => Status::new(State::Applied, "выключено").with("off"),
                    () if prevent && decrypting => Status::new(State::Applied, "расшифровка запущена").with("decrypt"),
                    () if prevent => Status::new(State::Partial, "шифрование запрещено"),
                    () => Status::new(State::Default, "по умолчанию"),
                }
            }),
            note: Some(|_, s| {
                let v = s.probe.as_ref()?.bit_locker?;
                let state = match v {
                    0 => "не зашифрован",
                    1 => "зашифрован",
                    2 => "идёт шифрование",
                    3 => "идёт расшифровка",
                    _ => "состояние неизвестно",
                };
                Some(format!("Системный диск: {state}."))
            }),
            ..t("sec.bitlocker", "BitLocker и автошифрование")
        },
    ]
}
