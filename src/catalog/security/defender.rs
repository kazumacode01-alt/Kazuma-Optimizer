//! Отключение и включение Защитника Windows: наборы реестра, ASR, службы и драйверы, задачи,
//! автологгеры, SmartScreen, записи автозапуска и (вне безопасного режима) живые параметры.

use super::defender_data::*;
use super::*;
use crate::engine::Mode;
use crate::engine::system::StartType;
use std::path::{Path, PathBuf};

/// Службы и драйверы Защитника и их штатный тип запуска.
const SERVICES: [(&str, u32); 18] = [
    ("WdBoot", 0),
    ("WdFilter", 0),
    ("WdNisDrv", 3),
    ("WdNisSvc", 3),
    ("WinDefend", 2),
    ("Sense", 3),
    ("SecurityHealthService", 3),
    ("wscsvc", 2),
    ("MsSecCore", 0),
    ("MsSecFlt", 0),
    ("MsSecWfp", 3),
    ("SgrmAgent", 0),
    ("SgrmBroker", 2),
    ("webthreatdefsvc", 3),
    ("webthreatdefusersvc", 3),
    ("MDCoreSvc", 3),
    ("MDDlpSvc", 3),
    ("WdDevFlt", 0),
];

const TASKS: [&str; 7] = [
    r"\Microsoft\Windows\Windows Defender\Windows Defender Cache Maintenance",
    r"\Microsoft\Windows\Windows Defender\Windows Defender Cleanup",
    r"\Microsoft\Windows\Windows Defender\Windows Defender Scheduled Scan",
    r"\Microsoft\Windows\Windows Defender\Windows Defender Verification",
    r"\Microsoft\Windows\ExploitGuard\ExploitGuard MDM policy Refresh",
    r"\Microsoft\Windows\MicrosoftAntimalware\MpIdleTask",
    r"\Microsoft\Windows\MicrosoftAntimalware\MpMpTasks",
];

const POLICY_KEYS: [&str; 15] = [
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Policy Manager",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Real-Time Protection",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Spynet",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\MpEngine",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\NIS\Consumers\IPS",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Scan",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Signature Updates",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Exclusions",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\UX Configuration",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Reporting",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Threats",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Threats\ThreatSeverityDefaultAction",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Windows Defender Exploit Guard\Controlled Folder Access",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Windows Defender Exploit Guard\Network Protection",
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Windows Defender Exploit Guard\ASR",
];

const FEATURES: &str = r"HKLM\SOFTWARE\Microsoft\Windows Defender\Features";
const ASR_RULES: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Windows Defender Exploit Guard\ASR\Rules";
const STARTUP_APPROVED: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const RUN_HKLM: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const RUN_HKCU: &str = r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const SECURITY_HEALTH: &str = r"HKLM\SOFTWARE\Microsoft\Windows Security Health";

const PROCESSES: [&str; 4] = ["SecurityHealthHost.exe", "SecurityHealthSystray.exe", "MpCmdRun.exe", "SecurityHealthService.exe"];

fn log(e: &mut Engine, level: Level, text: impl AsRef<str>) {
    e.log(level, format!("Защитник: {}", text.as_ref()));
}

fn stop_services(e: &mut Engine) {
    let names = [
        "SecurityHealthService",
        "Sense",
        "wscsvc",
        "SgrmBroker",
        "SgrmAgent",
        "webthreatdefsvc",
        "webthreatdefusersvc",
        "WinDefend",
        "WdNisSvc",
        "MDCoreSvc",
        "MDDlpSvc",
    ];
    for name in names {
        if e.service(name).is_some() {
            let _ = e.stop_service(name);
        }
    }
    for name in e.subkeys(r"HKLM\SYSTEM\CurrentControlSet\Services") {
        if name.starts_with("webthreatdefusersvc_") {
            let _ = e.stop_service(&name);
        }
    }
}

/// Все ControlSet-разделы службы. Запись идёт во все существующие: после загрузки Windows применит тот,
/// который станет CurrentControlSet.
fn service_keys(e: &Engine, name: &str) -> Vec<String> {
    e.all_control_sets(name)
}

fn set_start(e: &mut Engine, name: &str, start: u32) -> Res {
    for path in service_keys(e, name) {
        e.set_reg(&path, "Start", start)?;
    }
    Ok(())
}

fn set_start_from_default(e: &mut Engine, name: &str, start: u32) -> Res {
    let start_type = match start {
        2 => StartType::Automatic,
        3 => StartType::Manual,
        4 => StartType::Disabled,
        _ => {
            // Boot/System — StartType ядра не представляет, пишем значение напрямую.
            return set_start(e, name, start);
        }
    };
    if e.service(name).is_some() {
        e.set_service_start(name, start_type)?;
    }
    set_start(e, name, start)
}

fn zero_asr(e: &mut Engine) {
    if !e.key_exists(ASR_RULES) {
        return;
    }
    let names = e.value_names(ASR_RULES);
    for name in names {
        let _ = e.set_reg(ASR_RULES, &name, 0u32);
    }
    let pm = r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Policy Manager";
    if e.reg_str(pm, "ASRRules").is_some_and(|s| !s.is_empty()) {
        let _ = e.set_reg(pm, "ASRRules", "");
    }
}

fn smartscreen_paths() -> (PathBuf, PathBuf) {
    let sys32 = crate::engine::system_root().join("System32");
    (sys32.join("smartscreen.exe"), sys32.join("smartscreen.exee"))
}

fn disable_smartscreen(e: &mut Engine) -> Res {
    let (exe, exee) = smartscreen_paths();
    if e.mode() == Mode::Test {
        return e.rename_file(&exe, &exee);
    }
    if exee.exists() {
        return Ok(());
    }
    if exe.exists() {
        let _ = e.kill(&["smartscreen.exe"]);
        e.grant_admin_path(&exe, false)?;
        e.rename_file(&exe, &exee)?;
    }
    Ok(())
}

fn enable_smartscreen(e: &mut Engine) -> Res {
    let (exe, exee) = smartscreen_paths();
    if e.mode() == Mode::Test {
        return e.rename_file(&exee, &exe);
    }
    if exe.exists() {
        return Ok(());
    }
    if exee.exists() {
        e.grant_admin_path(&exee, false)?;
        e.rename_file(&exee, &exe)?;
    }
    Ok(())
}

fn clear_failure_actions(e: &mut Engine) {
    for name in ["WinDefend", "WdFilter", "MDCoreSvc", "WdNisSvc", "MDDlpSvc"] {
        let key = format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}");
        if e.key_exists(&key) {
            for value in ["FailureActions", "FailureCommand", "FailureActionsOnNonCrashFailures"] {
                let _ = e.delete_reg(&key, value);
            }
        }
    }
}

fn is_guid(name: &str) -> bool {
    name.len() == 38
        && name.starts_with('{')
        && name.ends_with('}')
        && name[1..37].chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn set_autologgers(e: &mut Engine, enabled: bool) {
    const LOGGERS: [&str; 3] = ["DefenderApiLogger", "DefenderAuditLogger", "DefenderRtpLogger"];
    for logger in LOGGERS {
        let key = format!(r"HKLM\SYSTEM\CurrentControlSet\Control\WMI\Autologger\{logger}");
        if !e.key_exists(&key) {
            continue;
        }
        let _ = e.set_reg(&key, "Start", u32::from(enabled));
        for sub in e.subkeys(&key) {
            if is_guid(&sub) {
                let _ = e.set_reg(&format!(r"{key}\{sub}"), "Enabled", u32::from(enabled));
            }
        }
    }
}

fn set_tasks(e: &mut Engine, enabled: bool) {
    for task in TASKS {
        match e.task_enabled(task) {
            Some(state) if state == enabled => {}
            Some(_) => {
                if let Err(why) = e.set_task(task, enabled) {
                    log(e, Level::Warn, format!("задача {task}: {why}"));
                    let _ = e.set_task_file_enabled(task, enabled);
                }
            }
            None => {
                let _ = e.set_task_file_enabled(task, enabled);
            }
        }
    }
}

fn disable_startup(e: &mut Engine) {
    let disabled = RegData::Binary(vec![0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    for name in ["SecurityHealth", "Windows Defender"] {
        let _ = e.set_reg(STARTUP_APPROVED, name, disabled.clone());
    }
    for name in ["WindowsDefender", "SecurityHealth"] {
        let _ = e.delete_reg(RUN_HKLM, name);
    }
    for name in ["Windows Defender", "SecurityHealth"] {
        let _ = e.delete_reg(RUN_HKCU, name);
    }
}

fn enable_startup(e: &mut Engine) {
    let enabled = RegData::Binary(vec![0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    for name in ["SecurityHealth", "Windows Defender"] {
        if e.value_exists(STARTUP_APPROVED, name) {
            let _ = e.set_reg(STARTUP_APPROVED, name, enabled.clone());
        }
    }
    let existing = e.reg_str(RUN_HKLM, "SecurityHealth");
    if existing.is_none() || existing.is_some_and(|s| s.contains('%')) {
        let systray = crate::engine::system_root().join(r"System32\SecurityHealthSystray.exe");
        let alt = Path::new(&std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into()))
            .join(r"Windows Defender\MSASCuiL.exe");
        let value = if e.mode() != Mode::Test && systray.exists() {
            r"%windir%\system32\SecurityHealthSystray.exe"
        } else if e.mode() != Mode::Test && alt.exists() {
            r"%ProgramFiles%\Windows Defender\MSASCuiL.exe"
        } else {
            r"%windir%\system32\SecurityHealthSystray.exe"
        };
        let _ = e.set_reg(RUN_HKLM, "SecurityHealth", RegData::ExpandSz(value.into()));
    }
    // Мастер восстановления Windows Security Health.
    for key in [
        SECURITY_HEALTH.to_string(),
        format!(r"{SECURITY_HEALTH}\Platform"),
        format!(r"{SECURITY_HEALTH}\State"),
    ] {
        let _ = e.create_key(&key);
    }
    let _ = e.set_reg(&format!(r"{SECURITY_HEALTH}\Platform"), "Registered", 1u32);
    let _ = e.delete_reg(&format!(r"{SECURITY_HEALTH}\State"), "Disabled");
    let _ = e.delete_key(r"HKCU\Software\Microsoft\Windows Security Health");
}

fn mp_preferences(e: &mut Engine, disable: bool) -> Res {
    let on = if disable { "$true" } else { "$false" };
    let map = if disable { (0, 2, 0, "Disabled", "Disabled", 0, 0) } else { (2, 1, 1, "Enabled", "Enabled", 1, 50) };
    let script = format!(
        "Set-MpPreference -DisableRealtimeMonitoring {on} -EA SilentlyContinue; \
         Set-MpPreference -DisableBehaviorMonitoring {on} -EA SilentlyContinue; \
         Set-MpPreference -DisableIOAVProtection {on} -EA SilentlyContinue; \
         Set-MpPreference -DisableOnAccessProtection {on} -EA SilentlyContinue; \
         Set-MpPreference -DisableIntrusionPreventionSystem {on} -EA SilentlyContinue; \
         Set-MpPreference -DisableScriptScanning {on} -EA SilentlyContinue; \
         Set-MpPreference -DisableArchiveScanning {on} -EA SilentlyContinue; \
         Set-MpPreference -DisableEmailScanning {on} -EA SilentlyContinue; \
         Set-MpPreference -DisableScanningNetworkFiles {on} -EA SilentlyContinue; \
         Set-MpPreference -DisableRemovableDriveScanning {on} -EA SilentlyContinue; \
         Set-MpPreference -DisableBlockAtFirstSeen {on} -EA SilentlyContinue; \
         Set-MpPreference -MAPSReporting {} -EA SilentlyContinue; \
         Set-MpPreference -SubmitSamplesConsent {} -EA SilentlyContinue; \
         Set-MpPreference -PUAProtection {} -EA SilentlyContinue; \
         Set-MpPreference -EnableControlledFolderAccess {} -EA SilentlyContinue; \
         Set-MpPreference -EnableNetworkProtection {} -EA SilentlyContinue; \
         Set-MpPreference -CloudBlockLevel {} -EA SilentlyContinue; \
         Set-MpPreference -CloudExtendedTimeout {} -EA SilentlyContinue; \
         Set-MpPreference -DisableScanOnRealtimeEnable {on} -EA SilentlyContinue",
        map.0, map.1, map.2, map.3, map.4, map.5, map.6
    );
    e.powershell(if disable { "Защитник: отключить живые параметры" } else { "Защитник: вернуть живые параметры" }, &script)?;
    Ok(())
}

fn start_services_if_normal(e: &mut Engine) {
    for name in ["MDCoreSvc", "MpsSvc", "WinDefend", "SecurityHealthService", "wscsvc", "SgrmBroker", "WdNisSvc", "Sense", "webthreatdefsvc"] {
        if e.service(name).is_some() && e.service_running(name) != Some(true) {
            let _ = e.start_service(name);
        }
    }
}

/// Набор `.reg`: при ошибке — название набора. Остальные наборы и шаги всё равно выполняются.
fn applied(e: &mut Engine, blob: &str, label: &'static str) -> Option<&'static str> {
    let why = e.apply_reg_text(blob, label).err()?;
    log(e, Level::Warn, format!("набор {label}: {why}"));
    Some(label)
}

fn sets_result(failed: &[&str]) -> Res {
    if failed.is_empty() { Ok(()) } else { Err(format!("Не все записи применены, наборы: {}. Подробности в журнале", failed.join(", "))) }
}

pub(super) fn disable(e: &mut Engine, s: &Sys) -> Res {
    log(e, Level::Info, "отключение (перезагрузка вступит в силу)");
    let mut failed = vec![];
    let _ = e.kill(&PROCESSES);
    stop_services(e);
    for (label, blob) in [
        ("Mitigation", DISABLE_MITIGATION),
        ("Antivirus Protection", DISABLE_ANTIVIRUS_PROTECTION),
        ("Defender Policies", DISABLE_DEFENDER_POLICIES),
        ("Notifications", DISABLE_DEFENDERAND_SECURITY_CENTER_NOTIFICATIONS),
        ("SmartScreen", DISABLE_SMART_SCREEN),
        ("Settings Page Visibility", DISABLE_WINDOWS_SETTINGS_PAGE_VISIBILITY),
        ("Security Center Component", DISABLE_SECURITY_COMP),
        ("WTDS", DISABLE_WTDS),
        ("Firewall", DISABLE_FIREWALL),
        ("Defender Direct", DISABLE_DEFENDER_DIRECT),
    ] {
        failed.extend(applied(e, blob, label));
    }
    zero_asr(e);
    if !s.safe_mode && let Err(why) = mp_preferences(e, true) {
        log(e, Level::Warn, format!("живые параметры: {why}"));
    }
    disable_smartscreen(e)?;
    let _ = e.set_reg(FEATURES, "TamperProtectionSource", 0u32);
    let _ = e.set_reg(FEATURES, "TamperProtection", 4u32);
    for (name, _) in SERVICES {
        if e.service(name).is_some() {
            set_start(e, name, 4)?;
        }
    }
    clear_failure_actions(e);
    set_autologgers(e, false);
    set_tasks(e, false);
    disable_startup(e);
    sets_result(&failed)
}

pub(super) fn enable(e: &mut Engine, s: &Sys) -> Res {
    log(e, Level::Info, "включение (перезагрузка вступит в силу)");
    let mut failed = vec![];
    for (label, blob) in [
        ("Mitigation", ENABLE_MITIGATION),
        ("Antivirus Protection", ENABLE_ANTIVIRUS_PROTECTION),
        ("Defender Policies", ENABLE_DEFENDER_POLICIES),
        ("Notifications", ENABLE_DEFENDER_NOTIFICATIONS),
        ("SmartScreen", ENABLE_SMART_SCREEN),
        ("Settings Page Visibility", ENABLE_WINDOWS_SETTINGS_PAGE_VISIBILITY),
        ("Security Center Component", ENABLE_SECURITY_COMP),
        ("WTDS", ENABLE_WTDS),
        ("Firewall", ENABLE_FIREWALL),
        ("Defender Direct", ENABLE_DEFENDER_DIRECT),
    ] {
        failed.extend(applied(e, blob, label));
    }
    let _ = e.delete_reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender", "DisableRealtimeMonitoring");
    for key in POLICY_KEYS {
        if e.key_exists(key) {
            let _ = e.delete_key(key);
        }
    }
    let _ = e.delete_reg(r"HKLM\SOFTWARE\Microsoft\Windows Defender", "PassiveMode");
    if !s.safe_mode && let Err(why) = mp_preferences(e, false) {
        log(e, Level::Warn, format!("живые параметры: {why}"));
    }
    enable_smartscreen(e)?;
    for (name, start) in SERVICES {
        if e.service(name).is_some() {
            set_start_from_default(e, name, start)?;
        }
    }
    if e.service("MpsSvc").is_some() {
        set_start_from_default(e, "MpsSvc", 2)?;
    }
    set_autologgers(e, true);
    set_tasks(e, true);
    enable_startup(e);
    if !s.safe_mode {
        // Перерегистрация интерфейса Безопасности Windows и запуск служб.
        let _ = e.powershell(
            "Защитник: перерегистрировать интерфейс",
            "Get-AppxPackage -AllUsers -Name Microsoft.SecHealthUI -EA SilentlyContinue | ForEach-Object { $m = Join-Path $_.InstallLocation 'AppXManifest.xml'; if (Test-Path $m) { Add-AppxPackage -DisableDevelopmentMode -Register $m -EA SilentlyContinue } }",
        );
        for driver in ["WdFilter", "WdNisDrv"] {
            let _ = e.exec("fltmc", &["load", driver]);
        }
        start_services_if_normal(e);
    }
    let _ = e.set_reg(FEATURES, "TamperProtection", 5u32);
    sets_result(&failed)
}

