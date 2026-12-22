//! Раздел «Система и обновления». Режимы Windows, их статус и возврат настроек.

mod block;
mod defender;
mod defender_data;
mod rollback;
mod unrecorded;

use super::util::{disable_again, disable_services, disable_tasks, remove_triggers};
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
const AUTO_UPDATE: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update";
const UPDATES: &str = "sec.updates";
const FIREWALL: &str = "sec.firewall";
const FW: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy";
const FW_POLICY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\WindowsFirewall";
const REMOTE_HELP: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Remote Assistance";
const REMOTE_SERVICES: [&str; 3] = ["SessionEnv", "TermService", "UmRdpService"];

/// Профили брандмауэра: раздел настроек Windows, раздел политики и имя профиля в netsh.
const FW_PROFILES: [(&str, &str, &str); 3] =
    [("DomainProfile", "DomainProfile", "domainprofile"), ("StandardProfile", "PrivateProfile", "privateprofile"), ("PublicProfile", "PublicProfile", "publicprofile")];

/// Службы Центра обновления. Первыми идут службы восстановления и оркестратор: пока они работают,
/// Windows возвращает тип запуска wuauserv через секунду после отключения.
const UPDATE_SERVICES: [&str; 6] = ["WaaSMedicSvc", "UsoSvc", "uhssvc", "wuauserv", "BITS", "DoSvc"];
const DRIVER_SERVICES: [&str; 2] = ["DsmSvc", "wuqisvc"];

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

/// Данные блокировки обновлений: по ним `rollback.rs` возвращает исходное. Имена и формат менять нельзя,
/// иначе действующую блокировку не снять.
const START_BACKUP_KEY: &str = r"HKLM\SOFTWARE\WUBlocker\StartBackup";
const TRIGGER_BACKUP_KEY: &str = r"HKLM\SOFTWARE\WUBlocker\TriggerBackup";
const FAILURE_BACKUP_KEY: &str = r"HKLM\SOFTWARE\WUBlocker\FailureBackup";
const SERVICE_SDDL_KEY: &str = r"HKLM\SOFTWARE\WUBlocker\ServiceSDDL";
const IMAGE_BACKUP_KEY: &str = r"HKLM\SOFTWARE\WUBlocker";
const BACKUP_SUFFIX: &str = ".wublocker.bak";

/// Политики, которые запирает блокировка.
const STORE: &str = r"HKLM\SOFTWARE\Policies\Microsoft\WindowsStore";
const SEARCH: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching";
const SEARCH_POL: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DriverSearching";
const DEV_META_POL: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Device Metadata";

/// Файлы самовосстановления Центра обновления в System32: блокировка их переименовывает.
const WAASMEDIC_FILES: [&str; 5] = ["WaaSMedicSvc.dll", "WaaSMedic.exe", "WaaSMedicAgent.exe", "WaaSMedicCapsule.dll", "WaaSMedicPS.dll"];
const UPFC_FILES: [&str; 2] = ["upfc.exe", "SIHClient.exe"];
const TASK_CACHE: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree";
const WAASMEDIC_TASK_CACHE: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\Microsoft\Windows\WaaSMedic";
const UPDATE_TASK_CACHE: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\Microsoft\Windows\UpdateOrchestrator";

const DRIVER_HOSTS: [&str; 2] = ["dmd.metaservices.microsoft.com", "www.dmd.metaservices.microsoft.com"];

const RUN_ONCE: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce";
/// Флаг state.json: быстрая настройка ушла в безопасный режим, чтобы отключить Защитник.
const SAFE_STEP: &str = "SafeStep";

/// Перезагрузка в Безопасный режим: запись RunOnce со «*» выполняется и там, поэтому программа
/// откроется сама на этом пункте.
fn enter_safe_mode(e: &mut Engine) -> Res {
    e.set_flag("ResumeScreen", Some(json!("sec.defender")))?;
    let exe = std::env::current_exe().map_err(|x| x.to_string())?;
    e.set_reg(RUN_ONCE, "*KazumaOptimizer", format!("\"{}\" --resume sec.defender", exe.display()).as_str())?;
    e.exec_ok("bcdedit", &["/set", "{current}", "safeboot", "minimal"])?;
    e.exec_ok("shutdown", &["/r", "/t", "5", "/c", "Kazuma Optimizer: перезагрузка в Безопасный режим"]).map(drop)
}

/// Следующая загрузка — обычная. Команда программы при входе тоже больше не нужна.
fn next_boot_is_normal(e: &mut Engine) -> Res {
    e.set_flag("ResumeScreen", None)?;
    e.set_flag(SAFE_STEP, None)?;
    e.delete_reg(RUN_ONCE, "*KazumaOptimizer")?;
    let out = e.exec("bcdedit", &["/deletevalue", "{current}", "safeboot"])?;
    // Ошибку команда возвращает и тогда, когда параметра уже нет
    if !out.ok() && e.bcd("safeboot").is_some() {
        return Err("Обычная загрузка не возвращена: Windows не разрешила изменить загрузчик. Повторите «Вернуться к обычной загрузке» в карточке «Защитник Windows».".into());
    }
    Ok(())
}

fn leave_safe_mode(e: &mut Engine) -> Res {
    next_boot_is_normal(e)?;
    e.exec_ok("shutdown", &["/r", "/t", "5", "/c", "Kazuma Optimizer: возврат в обычный режим"]).map(drop)
}

/// Быстрая настройка: компьютер уходит в безопасный режим, и программа продолжает там сама.
pub fn defender_off_after_restart(e: &mut Engine) -> Res {
    e.set_flag(SAFE_STEP, Some(json!({ "Defender": "disable" })))?;
    enter_safe_mode(e)
}

/// Программа открыта в безопасном режиме, чтобы закончить быструю настройку.
pub fn safe_step_pending(e: &Engine, s: &Sys) -> bool {
    s.safe_mode && e.flag(SAFE_STEP).is_some_and(|v| !v.is_null())
}

const BOOT_IS_NORMAL: &str = "Обычная загрузка уже возвращена: повторите отключение в карточке ниже или перезагрузите компьютер.";

/// Отключает Защитник и возвращает обычную загрузку. Она возвращается первой: даже если отключение сорвётся,
/// компьютер не останется в безопасном режиме.
pub fn finish_safe_step(e: &mut Engine, s: &Sys) -> Res {
    next_boot_is_normal(e)?;
    e.log(Level::Info, "=== Быстрая настройка: отключение Защитника в безопасном режиме");
    defender::disable(e, s).map_err(|why| format!("{}. {BOOT_IS_NORMAL}", why.trim_end_matches('.')))?;
    if !crate::health::defender_off(e) {
        return Err(format!("Не все службы и драйверы Защитника отключены. Подробности в журнале. {BOOT_IS_NORMAL}"));
    }
    e.log(Level::Ok, "Защитник отключён");
    let restart = e.exec_ok("shutdown", &["/r", "/t", "15", "/c", "Kazuma Optimizer: Защитник отключён, возврат к обычной загрузке"]);
    restart.map(drop).map_err(|why| format!("Защитник отключён, но перезагрузка не началась ({why}). Перезагрузите компьютер."))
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

fn service_key(svc: &str) -> String {
    format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{svc}")
}

fn service_installed(e: &Engine, svc: &str) -> bool {
    e.service(svc).is_some() || e.key_exists(&service_key(svc))
}

fn sys32() -> PathBuf {
    crate::engine::system_root().join("System32")
}

fn waas_dir() -> PathBuf {
    crate::engine::system_root().join(r"WaaS\Services")
}

fn task_file(task: &str) -> PathBuf {
    sys32().join("Tasks").join(task.trim_start_matches('\\'))
}

/// Полный набор политик блокировки. Ручной режим не должен стирать чужие настройки WSUS.
fn block_entries() -> Vec<Entry> {
    vec![
        reg(AU, "NoAutoUpdate", 1),
        reg(WU, "SetAllowOptionalContent", 0),
        reg(AU, "AUOptions", 1),
        reg(AU, "UseWUServer", 1),
        reg(WU, "DisableWindowsUpdateAccess", 1),
        reg(WU, "SetDisableUXWUAccess", 1),
        text(WU, "WUServer", "http://localhost"),
        text(WU, "WUStatusServer", "http://localhost"),
        reg(AUTO_UPDATE, "AUOptions", 1),
    ]
}

fn update_access_restricted(e: &Engine) -> bool {
    e.reg_u32(WU, "DisableWindowsUpdateAccess") == Some(1)
        || e.reg_u32(WU, "SetDisableUXWUAccess") == Some(1)
        || e.service("wuauserv").is_some_and(|c| c.start == 4)
}

fn services_disabled(e: &Engine, services: &[&str]) -> bool {
    services.iter().all(|name| e.service(name).is_none_or(|c| c.start == 4))
}

/// Политики и службы блокировки на месте, кто бы её ни включил.
fn updates_blocked(e: &Engine) -> bool {
    block_entries().iter().all(|x| x.is_set(e)) && services_disabled(e, &UPDATE_SERVICES)
}

/// Число пропущенных изменений сохраняется между запусками.
fn report_skipped(e: &mut Engine, count: usize) -> Res {
    if let Some(value) = e.data_mut("SkippedSettings") {
        *value = json!(count);
    }
    if count == 0 {
        Ok(())
    } else {
        Err(format!("Применено частично. Пропущено настроек: {count}. Подробности в журнале."))
    }
}

fn restrictions_incomplete(e: &Engine, id: &str, services: &[&str]) -> bool {
    let saved = e.record(id);
    saved.is_some_and(|r| r.data.get("SkippedSettings").and_then(|n| n.as_u64()).unwrap_or(0) > 0)
        || services.iter().any(|name| match e.service(name) {
            Some(cfg) => cfg.start != 4,
            None => saved.is_some_and(|r| r.services.iter().any(|s| s.name.eq_ignore_ascii_case(name))),
        })
}

fn update_record_was_block(e: &Engine) -> bool {
    e.record(UPDATES).is_some_and(|r| {
        r.choice.as_deref() == Some("block")
            || !r.services.is_empty()
            || !r.tasks.is_empty()
            || !r.deleted_keys.is_empty()
            || r.registry.iter().any(|b| b.path.to_ascii_lowercase().contains("\\wublocker"))
            || r.registry.iter().any(|b| !b.path.eq_ignore_ascii_case(AU) || !b.name.eq_ignore_ascii_case("NoAutoUpdate"))
    })
}

fn prepare_updates(e: &mut Engine, s: &Sys, choice: Option<&str>) -> Res<bool> {
    if unrecorded::found(e) {
        // Блокировка уже действует: записывать нечего
        if choice == Some("block") && updates_blocked(e) {
            return Ok(false);
        }
        unrecorded::restore(e, s)?;
        e.log(Level::Info, "Прежняя блокировка снята, применяется выбранный режим");
    }
    if choice == Some("block") {
        // Снять прежние запреты своей же блокировки: иначе значения политик не записать.
        if e.record(UPDATES).is_some() || block::has_artifacts(e) {
            block::unlock_registry(e);
        }
        return Ok(true);
    }
    // Сначала возвращаем весь исходный набор, включая триггеры, и лишь потом меняем NoAutoUpdate.
    let had_block = update_record_was_block(e);
    if had_block {
        block::cleanup(e);
        e.restore(UPDATES, |_, _| Ok(()))?;
    }
    if update_access_restricted(e) {
        return Err("Другие политики или службы блокируют Центр обновления. Режим не изменён.".into());
    }
    Ok(true)
}

fn updates_status(e: &Engine, _: &Sys) -> Status {
    if unrecorded::found(e) {
        return unrecorded::status(e);
    }
    let saved = e.record(UPDATES);
    let choice = saved.and_then(|r| r.choice.as_deref());
    if saved.is_some() && choice.is_none() {
        return Status::new(State::Partial, "применено не всё");
    }
    if [WU, AU].iter().any(|k| e.key_present(k) && !e.key_exists(k)) {
        return Status::new(State::Partial, "нет доступа к политикам");
    }
    if block_entries().iter().all(|x| x.is_set(e)) {
        if choice != Some("block") || restrictions_incomplete(e, UPDATES, &UPDATE_SERVICES) {
            return Status::new(State::Partial, "блокировка неполная");
        }
        return Status::new(State::Applied, "блокировка настроена").with("block");
    }
    if update_access_restricted(e) {
        return Status::new(State::Partial, "доступ заблокирован");
    }
    match (choice, e.reg(AU, "NoAutoUpdate")) {
        (None | Some("manual"), Some(RegData::Dword(1))) => Status::new(State::Applied, "ручной режим").with("manual"),
        (None | Some("auto"), Some(RegData::Dword(0)) | None) => Status::new(State::Default, "по умолчанию").with("auto"),
        _ => Status::new(State::Partial, "настройки изменились"),
    }
}

fn driver_entries(e: &Engine, _: &Sys, _: Option<&str>) -> Vec<Entry> {
    let dsearch = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching";
    let dpolicy = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DriverSearching";
    let devinst = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeviceInstall\Settings";
    let mut entries = vec![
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
        reg(AUTO_UPDATE, "IncludeRecommendedUpdates", 0),
    ];
    // Разделы MDM PolicyManager часто принадлежат SYSTEM — пишем, только если можно
    entries.extend([
        (r"HKLM\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings", "ExcludeWUDriversInQualityUpdate"),
        (r"HKLM\SOFTWARE\Microsoft\PolicyManager\current\device\Update", "ExcludeWUDriversInQualityUpdate"),
        (r"HKLM\SOFTWARE\Microsoft\PolicyManager\default\Update\ExcludeWUDriversInQualityUpdate", "value"),
    ]
    .into_iter()
    .filter(|(k, _)| e.mode() == Mode::Test || e.key_writable(k))
    .map(|(k, n)| reg(k, n, 1)));
    entries
}

fn drivers_status(e: &Engine, s: &Sys) -> Status {
    let st = Status::of_entries(e, &driver_entries(e, s, None));
    if st.state == State::Applied && (!e.has_hosts_block("drivers") || restrictions_incomplete(e, "sec.drivers", &DRIVER_SERVICES))
        || st.state == State::Default && e.record("sec.drivers").is_some()
    {
        return Status::new(State::Partial, "применено не всё");
    }
    st
}

fn firewall_entries() -> Vec<Entry> {
    FW_PROFILES
        .iter()
        .flat_map(|(key, policy, _)| [reg(format!(r"{FW}\{key}"), "EnableFirewall", 0).or(1), reg(format!(r"{FW_POLICY}\{policy}"), "EnableFirewall", 0)])
        .collect()
}

/// Служба брандмауэра перечитывает профили по команде netsh: запись в реестр без неё действует после
/// перезагрузки. Остановленная служба команду не примет — профили применятся при её запуске.
fn firewall_sync(e: &mut Engine) -> Res {
    for (key, _, name) in FW_PROFILES {
        let on = e.reg_u32(&format!(r"{FW}\{key}"), "EnableFirewall").unwrap_or(1) != 0;
        e.exec("netsh", &["advfirewall", "set", name, "state", if on { "on" } else { "off" }])?;
    }
    Ok(())
}

/// После возврата: служба запускается, если её тип запуска снова разрешает запуск, и принимает профили.
fn firewall_back(e: &mut Engine) -> Res {
    if e.service("mpssvc").is_some_and(|c| c.start != 4) && e.service_running("mpssvc") == Some(false) {
        e.start_service("mpssvc")?;
    }
    firewall_sync(e)
}

fn firewall_status(e: &Engine, _: &Sys) -> Status {
    let st = Status::of_entries(e, &firewall_entries());
    let service_off = e.service("mpssvc").is_some_and(|c| c.start == 4);
    match st.state {
        State::Applied if service_off => Status::new(State::Applied, "выключен со службой").with("full"),
        State::Applied => Status::new(State::Applied, "выключен").with("off"),
        State::Default if service_off => Status::new(State::Partial, "служба отключена"),
        _ => st,
    }
}

fn defender_card() -> Tweak {
    Tweak {
        kind: Kind::Action,
        impact: Impact::Medium,
        // Сводка отчёта Get-MpComputerStatus и типы запуска служб и драйверов антивируса
        status: Some(|e, s| Status::new(State::Info, crate::health::defender_short(e, s))),
        lowers_security: true,
        summary: "Отключение и включение Защитника в безопасном режиме",
        details: "После перезагрузки в безопасный режим программа откроет эту карточку с командами отключения и \
                  включения. Отключение также меняет настройки брандмауэра. Подробный статус служб, компонентов и \
                  политик Защитника — на странице «Защита и обновления».",
        note: Some(|_, s| {
            s.safe_mode.then(|| {
                "1. Отключите или включите Защитник: программа изменит службы, драйверы, задачи, политики и брандмауэр. \
                 2. Дождитесь завершения. 3. Вернитесь к обычной загрузке: компьютер перезагрузится через 5 секунд."
                    .into()
            })
        }),
        choices: vec![
            ch("safeboot", "Перезагрузиться в безопасный режим", "перезапуск").rec().only(&[Need::NotSafeMode]),
            ch("disable", "Отключить Защитник", "отключить").rec().only(&[Need::SafeMode]),
            ch("enable", "Включить Защитник", "включить").only(&[Need::SafeMode]),
            ch("normal", "Вернуться к обычной загрузке", "обычный режим").only(&[Need::SafeMode]),
            ch("open", "Открыть «Безопасность Windows»", "открыть").only(&[Need::NotSafeMode]),
        ],
        apply: Some(|e, s, c| match c {
            Some("safeboot") => enter_safe_mode(e),
            Some("disable") => defender::disable(e, s),
            Some("enable") => defender::enable(e, s),
            Some("normal") => leave_safe_mode(e),
            // Без приложения «Безопасность Windows» ссылка windowsdefender: не открывается — тогда «Параметры»
            _ => e.open_item("windowsdefender:", None).or_else(|_| e.open_item("ms-settings:windowsdefender", None)),
        }),
        ..Tweak::new(Section::Security, "sec.defender", "Защитник Windows")
    }
}

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Security, id, title);
    vec![
        defender_card(),
        Tweak {
            lowers_security: true,
            reboot: true,
            impact: Impact::Medium,
            summary: "Отключение Центра обновления, ручная установка или настройки Windows",
            details: "Отключение меняет политики, службы, триггеры и задачи Центра обновления и блокирует \
                      самовосстановление Windows: WaaSMedic, манифесты WaaS, upfc/SIH и задачи оркестратора. При смене \
                      режима программа возвращает сохранённые параметры. Ручная установка и настройки Windows меняют \
                      только политику автоматического обновления.",
            choices: vec![
                ch("block", "Отключить Центр обновления", "блокировка").rec().with(block_entries()),
                ch("manual", "Ручная установка", "ручной режим").with(vec![reg(AU, "NoAutoUpdate", 1)]),
                ch("auto", "Настройки Windows", "по умолчанию").with(vec![unset(AU, "NoAutoUpdate")]),
            ],
            default_choice: Some("auto"),
            prepare: Some(prepare_updates),
            apply: Some(|e, s, c| {
                if c != Some("block") {
                    return Ok(());
                }
                block::disable(e, s)
            }),
            status: Some(updates_status),
            unlock: Some(|e, s| {
                if e.record(UPDATES).is_some() {
                    if update_record_was_block(e) {
                        block::cleanup(e);
                    }
                    return Ok(false);
                }
                if unrecorded::found(e) {
                    return unrecorded::restore(e, s).map(|()| true);
                }
                // Остатки своей же блокировки без записи (потерян state.json) тоже снимаем.
                if block::has_artifacts(e) {
                    block::cleanup(e);
                }
                // Без копии сбрасываем весь набор только при его точном совпадении.
                if block_entries().iter().all(|x| x.is_set(e)) {
                    return Ok(false);
                }
                if update_access_restricted(e) {
                    return Err("Исходные параметры не сохранены. Текущие настройки отличаются от набора программы.".into());
                }
                e.delete_reg(AU, "NoAutoUpdate")?;
                Ok(true)
            }),
            note: Some(|e, _| unrecorded::found(e).then(|| unrecorded::note(e).into())),
            ..t(UPDATES, "Обновления Windows")
        },
        Tweak {
            reboot: true,
            impact: Impact::Medium,
            summary: "Отключает автоматический поиск и установку драйверов через Windows",
            details: "Меняет параметры поиска драйверов и загрузки метаданных устройств, службу установки устройств, её \
                      триггеры, задачи и записи hosts. Режим Центра обновления задаётся отдельно.",
            dynamic: Some(driver_entries),
            status: Some(drivers_status),
            apply: Some(|e, _, _| {
                disable_services(e, &DRIVER_SERVICES, true)?;
                let skipped = remove_triggers(e, &DRIVER_SERVICES) + disable_tasks(e, &DRIVER_TASKS) + disable_again(e, &DRIVER_SERVICES);
                e.set_hosts_block("drivers", &DRIVER_HOSTS)?;
                e.exec("ipconfig", &["/flushdns"])?;
                report_skipped(e, skipped)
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
            summary: "Раздельное управление VBS и целостностью памяти",
            details: "HVCI использует гипервизор для проверки кода ядра. Можно оставить VBS без HVCI, отключить оба \
                      компонента вместе с запуском гипервизора или включить оба компонента.",
            choices: vec![
                ch("nohvci", "Включить VBS без HVCI", "VBS вкл, HVCI выкл").rec().with(vec![
                    reg(DG, "EnableVirtualizationBasedSecurity", 1),
                    reg(HVCI, "Enabled", 0),
                    reg(CG, "Enabled", 0),
                ]),
                ch("off", "Отключить VBS и HVCI", "всё выключено").with(vec![
                    reg(DG, "EnableVirtualizationBasedSecurity", 0),
                    reg(HVCI, "Enabled", 0),
                    reg(CG, "Enabled", 0),
                ]),
                ch("on", "Включить VBS и HVCI", "VBS + HVCI").with(vec![reg(DG, "EnableVirtualizationBasedSecurity", 1), reg(HVCI, "Enabled", 1)]),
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
            summary: "Отключает программные меры против Spectre v2, Meltdown и Downfall",
            details: "Меняет параметры ядра Windows для обработки уязвимостей процессора. Аппаратные механизмы зависят \
                      от модели процессора.",
            entries: vec![reg(MM, "FeatureSettingsOverride", 0x0200_0003), reg(MM, "FeatureSettingsOverrideMask", 3)],
            ..t("sec.spectre", "Отключить меры против Spectre и Meltdown")
        },
        Tweak {
            lowers_security: true,
            reboot: true,
            summary: "Полное отключение UAC или режим без запросов",
            details: "Полное отключение убирает запросы и само повышение прав: программы сразу работают с правами \
                      администратора. Вступает в силу после перезагрузки и может повлиять на запуск приложений Microsoft \
                      Store. Режим без запросов оставляет UAC включённым и повышает права автоматически.",
            choices: vec![
                uac("off", "Полностью отключить UAC", "выключен", 0, 0, 0).rec(),
                uac("quiet", "Без запросов для администратора", "без запросов", 1, 0, 0),
                uac("default", "Как в Windows", "по умолчанию", 1, 5, 1),
            ],
            default_choice: Some("default"),
            ..t("sec.uac", "Контроль учётных записей (UAC)")
        },
        Tweak {
            lowers_security: true,
            reboot: true,
            summary: "Брандмауэр выключен для всех сетей, по выбору — вместе со службой",
            details: "Выключает брандмауэр Windows для доменной, частной и общедоступной сети и закрепляет это \
                      политикой: в «Безопасности Windows» он не включится до отката. Профили выключаются сразу, \
                      политика действует после перезагрузки. Вариант со службой ещё и отключает MpsSvc после \
                      перезагрузки: без неё не устанавливаются и не обновляются приложения Microsoft Store, а меню \
                      «Пуск» может работать со сбоями.",
            entries: firewall_entries(),
            choices: vec![
                ch("off", "Выключить для всех сетей", "выключен").rec(),
                ch("full", "Выключить вместе со службой MpsSvc", "выключен со службой"),
            ],
            // Другой вариант: сначала прежний целиком, иначе служба осталась бы отключённой
            prepare: Some(|e, _, c| {
                if e.record(FIREWALL).is_some_and(|r| r.choice.as_deref() != c) {
                    e.restore(FIREWALL, |e, _| firewall_back(e))?;
                }
                Ok(true)
            }),
            apply: Some(|e, _, c| {
                if c == Some("full") {
                    e.set_service_start("mpssvc", StartType::Disabled)?;
                }
                // Выключенный профиль активной сети Windows сама переводит IKEEXT в «Автоматически»
                e.remember_service("IKEEXT");
                firewall_sync(e)
            }),
            revert: Some(|e, _, _| firewall_back(e)),
            revert_default: Some(|e, _| {
                if e.service("mpssvc").is_some_and(|c| c.start == 4) {
                    e.set_service_start("mpssvc", StartType::Automatic)?;
                }
                firewall_back(e)
            }),
            status: Some(firewall_status),
            ..t(FIREWALL, "Брандмауэр Windows")
        },
        Tweak {
            reboot: true,
            summary: "Выключает удалённый помощник и удалённый рабочий стол",
            details: "К компьютеру нельзя подключиться через «Удалённый помощник» и «Удалённый рабочий стол», их службы \
                      (TermService, SessionEnv, UmRdpService) отключаются. Подключение с этого компьютера к другим \
                      продолжает работать.",
            entries: vec![
                reg(REMOTE_HELP, "fAllowToGetHelp", 0).or(1),
                reg(REMOTE_HELP, "fAllowFullControl", 0).or(1),
                reg(r"HKLM\SYSTEM\CurrentControlSet\Control\Terminal Server", "fDenyTSConnections", 1).or(1),
            ],
            apply: Some(|e, _, _| disable_services(e, &REMOTE_SERVICES, true)),
            revert_default: Some(|e, _| REMOTE_SERVICES.iter().try_for_each(|n| e.set_service_start(n, StartType::Manual))),
            ..t("sec.remote", "Без удалённого доступа к компьютеру")
        },
        Tweak {
            lowers_security: true,
            summary: "Скачанные программы запускаются без окна SmartScreen",
            details: "Отключает проверку репутации файлов в Проводнике и сохранение метки «из Интернета». Метку \
                      источника также используют приложения Office при открытии документов.",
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
            summary: "Фоновая расшифровка диска и отключение автошифрования",
            details: "Расшифровка системного диска выполняется в фоне. Отключение службы BitLocker доступно после \
                      завершения расшифровки. Оба варианта отключают автоматическое шифрование.",
            choices: vec![
                ch("off", "Отключить автошифрование и службу BitLocker", "выключено").rec().with(vec![reg(BITLOCKER, "PreventDeviceEncryption", 1)]),
                ch("decrypt", "Расшифровать системный диск (в фоне)", "расшифровка").with(vec![reg(BITLOCKER, "PreventDeviceEncryption", 1)]),
            ],
            apply: Some(|e, s, c| {
                let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
                if c == Some("decrypt") {
                    return e.exec("manage-bde", &["-off", &drive]).map(drop);
                }
                if s.probe.as_ref().and_then(|p| p.bit_locker).is_some_and(|v| v != 0) {
                    return Err("Служба BitLocker доступна для отключения после расшифровки диска.".into());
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
                    () if prevent => Status::new(State::Partial, "автошифрование выкл."),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::{Sandbox, snapshot};

    fn tweak(id: &str) -> Tweak {
        tweaks().into_iter().find(|t| t.id == id).unwrap()
    }

    #[test]
    fn uac_quiet_and_off_are_distinct_and_restore_the_initial_mode() {
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak("sec.uac"));
        e.set_reg(UAC, "EnableLUA", 0).unwrap();
        let before = snapshot(e, UAC);
        for (mode, enabled) in [("quiet", 1), ("off", 0), ("quiet", 1)] {
            apply(&t, Some(mode), e, &s).unwrap();
            assert_eq!(e.reg_u32(UAC, "EnableLUA"), Some(enabled));
            assert_eq!(status(&t, e, &s).choice, Some(mode));
        }
        revert(&t, e, &s).unwrap();
        assert_eq!(snapshot(e, UAC), before);
    }

    #[test]
    fn manual_updates_preserve_other_policies_with_and_without_a_backup() {
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak(UPDATES));
        e.set_reg(WU, "WUServer", "https://updates.example").unwrap();
        e.set_reg(AU, "UseWUServer", 1).unwrap();
        e.set_reg(AU, "AUOptions", 4).unwrap();
        let policies = snapshot(e, WU);
        e.set_reg(AU, "NoAutoUpdate", 0).unwrap();
        let before = snapshot(e, WU);
        for mode in ["manual", "auto", "manual"] {
            apply(&t, Some(mode), e, &s).unwrap();
            assert_eq!(status(&t, e, &s).choice, Some(mode));
            assert_eq!(e.record(UPDATES).unwrap().registry.len(), 1);
            assert_eq!(e.reg_str(WU, "WUServer").as_deref(), Some("https://updates.example"));
        }
        revert(&t, e, &s).unwrap();
        assert_eq!(snapshot(e, WU), before);
        e.set_reg(AU, "NoAutoUpdate", 1).unwrap();
        revert(&t, e, &s).unwrap();
        assert_eq!(snapshot(e, WU), policies);
        assert!(e.calls.is_empty());
    }

    #[test]
    fn changing_update_mode_restores_the_entire_previous_configuration() {
        const SERVICE: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\wuauserv";
        for next in ["manual", "auto"] {
            let mut sb = Sandbox::new();
            let (e, s, t) = (&mut sb.e, Sys::sample(), tweak(UPDATES));
            e.set_reg(SERVICE, "Start", 2).unwrap();
            e.set_reg(SERVICE, "DelayedAutostart", 1).unwrap();
            e.set_reg(&format!(r"{SERVICE}\TriggerInfo\0"), "Data", 42).unwrap();
            e.set_reg(WU, "WUServer", "https://updates.example").unwrap();
            let original = snapshot(e, SERVICE);
            let policies = snapshot(e, WU);
            let task = UPDATE_TASKS[0];
            let unchanged = UPDATE_TASKS[1];
            e.fakes.insert(format!("task:{unchanged}"), "disabled".into());
            apply(&t, Some("block"), e, &s).unwrap();
            assert_eq!(e.task_enabled(task), Some(false));
            // Служба изменилась вне программы. При прежних политиках полного совпадения уже нет.
            e.set_reg(SERVICE, "Start", 3).unwrap();
            assert_eq!(status(&t, e, &s).state, State::Partial);
            e.calls.clear();
            apply(&t, Some(next), e, &s).unwrap();
            assert_eq!(snapshot(e, SERVICE), original);
            assert_eq!(e.task_enabled(task), Some(true));
            assert_eq!(e.task_enabled(unchanged), Some(false));
            assert!(!e.calls.iter().any(|c| c.contains(unchanged)));
            assert_eq!(status(&t, e, &s).choice, Some(next));
            revert(&t, e, &s).unwrap();
            assert_eq!(snapshot(e, WU), policies);
            assert_eq!(snapshot(e, SERVICE), original);
        }
    }

    /// Выключенный профиль активной сети Windows сама переводит IKEEXT в «Автоматически». Откат возвращает тип запуска.
    #[test]
    fn firewall_revert_returns_the_ipsec_service_changed_by_windows() {
        const IKEEXT: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\IKEEXT";
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak(FIREWALL));
        e.set_reg(IKEEXT, "Start", 3).unwrap();
        apply(&t, Some("off"), e, &s).unwrap();
        e.set_reg(IKEEXT, "Start", 2).unwrap();
        revert(&t, e, &s).unwrap();
        assert!(e.calls.iter().any(|c| c.contains("sc config IKEEXT start= demand")), "{:?}", e.calls);
    }

    /// Задача, выключенная до блокировки, после отката остаётся выключенной.
    #[test]
    fn tasks_disabled_before_the_block_stay_disabled_after_it() {
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak(UPDATES));
        let (off, on) = (UPDATE_TASKS[12], UPDATE_TASKS[0]);
        e.fakes.insert(format!("task:{off}"), "disabled".into());
        apply(&t, Some("block"), e, &s).unwrap();
        let saved = &e.record(UPDATES).unwrap().tasks;
        assert!(saved.iter().any(|x| x.path == off && !x.enabled), "выключенная задача есть в записи");
        revert(&t, e, &s).unwrap();
        assert_eq!((e.task_enabled(off), e.task_enabled(on)), (Some(false), Some(true)));
    }

    #[test]
    fn incomplete_block_without_a_record_is_removed() {
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak(UPDATES));
        e.set_reg(r"HKLM\SOFTWARE\WUBlocker", "WaaSMedicImagePathBackup", "svchost.exe").unwrap();
        e.set_reg(WU, "WUServer", "http://localhost").unwrap();
        assert_eq!(status(&t, e, &s).state, State::Partial);
        revert(&t, e, &s).unwrap();
        assert!(!e.value_exists(WU, "WUServer") && e.record(UPDATES).is_none());
    }

    #[test]
    fn complete_block_without_a_record_counts_as_the_chosen_mode() {
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak(UPDATES));
        e.set_reg(r"HKLM\SOFTWARE\WUBlocker", "WaaSMedicImagePathBackup", "svchost.exe").unwrap();
        for x in block_entries() {
            x.write(e, &x.value).unwrap();
        }
        for name in UPDATE_SERVICES {
            e.set_reg(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}"), "Start", 4).unwrap();
        }
        let machine = |e: &Engine| [snapshot(e, r"HKLM\SOFTWARE"), snapshot(e, r"HKLM\SYSTEM")];
        let before = machine(e);
        let st = status(&t, e, &s);
        assert_eq!((st.state, st.choice), (State::Applied, Some("block")));
        // Отключать нечего: блокировка сохраняется как есть, записи программы нет
        apply(&t, Some("block"), e, &s).unwrap();
        assert!(e.record(UPDATES).is_none());
        assert_eq!(machine(e), before);
        assert!(e.calls.is_empty());
    }

    #[test]
    fn a_skipped_setting_is_not_reported_as_success_after_restarting() {
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak(UPDATES));
        apply(&t, Some("block"), e, &s).unwrap();
        e.begin(UPDATES, t.title);
        assert!(report_skipped(e, 1).is_err());
        e.finish(Some("block"), false, true).unwrap();
        assert_eq!(status(&t, e, &s).state, State::Partial);
        let saved = crate::engine::state::State::load(&e.data_dir().join("state.json"), false).unwrap().0;
        assert_eq!(saved.records[UPDATES].data["SkippedSettings"], 1);
        revert(&t, e, &s).unwrap();
        assert_eq!(status(&t, e, &s).state, State::Default);
    }

    #[test]
    fn external_policy_change_is_visible_and_does_not_trigger_a_write() {
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak(UPDATES));
        apply(&t, Some("manual"), e, &s).unwrap();
        e.delete_reg(AU, "NoAutoUpdate").unwrap();
        assert_eq!(status(&t, e, &s).state, State::Partial);
        assert!(!e.value_exists(AU, "NoAutoUpdate"));
        revert(&t, e, &s).unwrap();
        assert_eq!(status(&t, e, &s).state, State::Default);
    }

    #[test]
    fn update_block_repairs_windows_self_restore_and_locks_it() {
        const SVC: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\wuauserv";
        const MED: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\WaaSMedicSvc";
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak(UPDATES));
        e.set_reg(SVC, "Start", 3).unwrap();
        e.set_reg(SVC, "DelayedAutostart", 0).unwrap();
        e.set_reg(&format!(r"{SVC}\TriggerInfo\0"), "Data", 5u32).unwrap();
        e.set_reg(MED, "Start", 3).unwrap();
        let image = r"%SystemRoot%\system32\svchost.exe -k wusvcs -p";
        e.set_reg(MED, "ImagePath", image).unwrap();
        let sddl = "D:(A;;CCLCSWRPLORC;;;AU)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)";
        e.fakes.insert("sddl:wuauserv".into(), sddl.into());
        apply(&t, Some("block"), e, &s).unwrap();
        assert_eq!(status(&t, e, &s).state, State::Applied);
        assert_eq!(e.reg_u32(SVC, "Start"), Some(4));
        assert_eq!(e.reg_u32(MED, "Start"), Some(4));
        assert!(e.reg_denied(WU) && e.reg_denied(AU));
        assert!(e.reg_denied(SVC) && e.reg_denied(MED));
        assert!(e.service_dacl_locked("wuauserv") && e.service_dacl_locked("WaaSMedicSvc"));
        let backup = r"HKLM\SOFTWARE\WUBlocker\StartBackup";
        assert_eq!(e.reg_str(backup, "wuauserv").as_deref(), Some("3,0"));
        assert_eq!(e.reg_str(r"HKLM\SOFTWARE\WUBlocker\ServiceSDDL", "wuauserv").as_deref(), Some(sddl));
        assert!(e.reg_str(r"HKLM\SOFTWARE\WUBlocker\TriggerBackup", "wuauserv").is_some_and(|x| x.contains("Data")));
        assert!(e.reg_str(r"HKLM\SOFTWARE\WUBlocker", "WaaSMedicImagePathBackup").is_some());
        assert!(e.reg_str(MED, "ImagePath").is_some_and(|x| x.contains("WUBlockerNullified")));
        assert!(e.reg(&format!(r"{SVC}\TriggerInfo\0"), "Data").is_none());

        // Windows вернула тип запуска — статус показывает неполную блокировку.
        e.set_reg(SVC, "Start", 3).unwrap();
        assert_eq!(status(&t, e, &s).state, State::Partial);
        // Повторное применение снимает запреты, возвращает Start=4 и снова запирает.
        apply(&t, Some("block"), e, &s).unwrap();
        assert_eq!(status(&t, e, &s).state, State::Applied);
        assert_eq!(e.reg_u32(SVC, "Start"), Some(4));
        assert!(e.reg_denied(SVC) && e.service_dacl_locked("wuauserv"));

        // Возврат снимает ACL, файлы и артефакты, восстанавливает триггеры и тип запуска.
        revert(&t, e, &s).unwrap();
        assert_eq!(e.reg_u32(SVC, "Start"), Some(3));
        assert_eq!(e.reg_u32(MED, "Start"), Some(3));
        assert_eq!(e.reg_str(MED, "ImagePath").as_deref(), Some(image));
        assert_eq!(e.reg(&format!(r"{SVC}\TriggerInfo\0"), "Data"), Some(RegData::Dword(5)));
        assert!(!e.reg_denied(WU) && !e.reg_denied(AU));
        assert!(!e.service_dacl_locked("wuauserv"));
        assert!(!e.value_exists(r"HKLM\SOFTWARE\WUBlocker", "WaaSMedicImagePathBackup"));
        assert!(!e.value_exists(backup, "wuauserv"));
    }

    /// Права службы скопированы уже с запретом (так делали записи до 3.1): возврат не запирает службу снова.
    #[test]
    fn a_locked_copy_of_service_rights_is_not_restored() {
        let mut sb = Sandbox::new();
        let e = &mut sb.e;
        let s = Sys::sample();
        let t = tweak(UPDATES);
        let open = "D:(A;;CCLCSWRPLORC;;;AU)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)";
        let rights = |e: &Engine, svc: &str| e.reg(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{svc}\Security"), "Security");
        for (svc, sddl) in [("wuauserv", crate::engine::acl::locked_service_sddl(open, None)), ("UsoSvc", open.into())] {
            e.set_reg(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{svc}"), "Start", 3).unwrap();
            e.fakes.insert(format!("sddl:{svc}"), open.into());
            e.write_service_security(svc, &sddl).unwrap();
        }
        let (locked, original) = (rights(e, "wuauserv"), rights(e, "UsoSvc"));
        apply(&t, Some("block"), e, &s).unwrap();
        assert_ne!(rights(e, "UsoSvc"), original);
        revert(&t, e, &s).unwrap();
        assert_ne!(rights(e, "wuauserv"), locked);
        assert_eq!(rights(e, "wuauserv"), original);
        assert_eq!(rights(e, "UsoSvc"), original);
        assert!(e.record(UPDATES).is_none());
    }

    #[test]
    fn defender_disable_and_enable_change_services_and_policies() {
        for choice in ["disable", "enable"] {
            let mut sb = Sandbox::new();
            let (e, mut s, t) = (&mut sb.e, Sys::sample(), tweak("sec.defender"));
            s.safe_mode = true;
            e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Services\WinDefend", "Start", 2).unwrap();
            // Данные службы wscsvc: её подразделы не удаляет даже TrustedInstaller
            let provider = r"HKLM\SOFTWARE\Microsoft\Security Center\Provider\Av";
            e.set_reg(provider, "Registered", 1).unwrap();
            let feature = r"HKLM\SOFTWARE\Microsoft\Windows Defender\Features";
            let policy = r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender";
            apply(&t, Some(choice), e, &s).unwrap();
            if choice == "disable" {
                assert_eq!(e.reg_u32(feature, "TamperProtection"), Some(4));
                assert_eq!(e.service("WinDefend").unwrap().start, 4);
                assert_eq!(e.reg_u32(r"HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\DomainProfile", "EnableFirewall"), Some(0));
                assert_eq!(e.reg_u32(policy, "DisableRealtimeMonitoring"), Some(1));
                assert_eq!(e.reg_u32(r"HKLM\SOFTWARE\Microsoft\Security Center", "AntiVirusOverride"), Some(1));
            } else {
                assert_eq!(e.reg_u32(feature, "TamperProtection"), Some(5));
                assert_eq!(e.service("WinDefend").unwrap().start, 2);
                assert_eq!(e.reg_u32(r"HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\DomainProfile", "EnableFirewall"), Some(1));
                assert!(!e.value_exists(policy, "DisableRealtimeMonitoring"));
            }
            assert_eq!(e.reg_u32(provider, "Registered"), Some(1));
            assert!(e.record("sec.defender").is_none());
        }
    }

    /// Быстрая настройка: переход в безопасный режим, отключение Защитника и возврат к обычной загрузке.
    #[test]
    fn quick_setup_disables_defender_in_safe_mode_and_returns_to_normal_boot() {
        let mut sb = Sandbox::new();
        let (e, mut s) = (&mut sb.e, Sys::sample());
        for (name, _) in crate::health::DEFENDER_CORE {
            e.set_reg(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}"), "Start", 2).unwrap();
        }
        defender_off_after_restart(e).unwrap();
        assert!(e.calls.iter().any(|c| c.contains("safeboot minimal")) && e.calls.last().unwrap().starts_with("EXEC shutdown /r"));
        assert!(e.reg_str(RUN_ONCE, "*KazumaOptimizer").is_some());
        assert!(!safe_step_pending(e, &s), "в обычном режиме шаг не выполняется");

        s.safe_mode = true;
        assert!(safe_step_pending(e, &s));
        e.calls.clear();
        finish_safe_step(e, &s).unwrap();
        assert!(crate::health::defender_off(e));
        // Обычная загрузка возвращается до отключения служб
        let boot = e.calls.iter().position(|c| c.contains("/deletevalue {current} safeboot")).unwrap();
        let stop = e.calls.iter().position(|c| c.contains("net stop WinDefend")).unwrap();
        assert!(boot < stop, "{:?}", e.calls);
        assert!(e.calls.last().unwrap().starts_with("EXEC shutdown /r /t 15"));
        assert!(!safe_step_pending(e, &s) && e.flag("ResumeScreen").is_none());
        assert!(e.reg_str(RUN_ONCE, "*KazumaOptimizer").is_none());
    }

    /// Загрузчик не изменился: программа говорит об этом и не перезагружает компьютер снова в безопасный режим.
    #[test]
    fn failed_return_to_normal_boot_is_reported_and_does_not_restart() {
        let mut sb = Sandbox::new();
        let (e, s) = (&mut sb.e, Sys { safe_mode: true, ..Sys::sample() });
        e.fakes.insert("exit:bcdedit /deletevalue {current} safeboot".into(), "1".into());
        // Параметра уже нет: код ошибки ничего не значит
        next_boot_is_normal(e).unwrap();

        let mut sb = Sandbox::new();
        let e = &mut sb.e;
        e.fakes.insert("exit:bcdedit /deletevalue {current} safeboot".into(), "1".into());
        e.fakes.insert("bcdedit /enum {current}".into(), "safeboot                Minimal".into());
        for result in [finish_safe_step(e, &s), leave_safe_mode(e)] {
            assert!(result.unwrap_err().contains("Обычная загрузка не возвращена"));
        }
        assert!(e.calls.iter().all(|c| !c.contains("shutdown") && !c.contains("WinDefend")), "{:?}", e.calls);
    }

    #[test]
    fn protection_health_requires_a_current_report() {
        let mut sb = Sandbox::new();
        let (e, mut s, t) = (&mut sb.e, Sys::sample(), tweak("sec.defender"));
        e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Services\WinDefend", "Start", 2).unwrap();
        assert_eq!(status(&t, e, &s).text, "нет данных");
        s.probe = Some(serde_json::from_str(r#"{"DefenderHealthy":true}"#).unwrap());
        assert_eq!(status(&t, e, &s).text, "активен");
        s.probe = Some(serde_json::from_str("{}").unwrap());
        assert_eq!(status(&t, e, &s).text, "нет данных");
    }
}
