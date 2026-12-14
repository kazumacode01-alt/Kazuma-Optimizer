//! Раздел «Система и обновления». Режимы Windows, их статус и возврат настроек.

mod legacy;

use super::util::{disable_again, disable_services, disable_tasks, remove_triggers};
use super::*;
use crate::engine::LlcAction;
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
const UPDATES: &str = "sec.updates";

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

const DRIVER_HOSTS: [&str; 2] = ["dmd.metaservices.microsoft.com", "www.dmd.metaservices.microsoft.com"];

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

/// Отдельный набор прежнего варианта. Ручной режим не должен стирать чужие настройки WSUS.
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
        reg(LEGACY_AU, "AUOptions", 1),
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

/// Политики и службы блокировки на месте, кто бы её ни включил (программа или скрипт LLC).
fn updates_blocked(e: &Engine) -> bool {
    block_entries().iter().all(|x| x.is_set(e)) && services_disabled(e, &UPDATE_SERVICES)
}

fn drivers_blocked(e: &Engine, s: &Sys) -> bool {
    Status::of_entries(e, &driver_entries(e, s, None)).state == State::Applied && services_disabled(e, &DRIVER_SERVICES)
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

fn prepare_updates(e: &mut Engine, s: &Sys, choice: Option<&str>) -> Res<bool> {
    let mode = legacy::updates(e);
    // Режим LLC уже даёт выбранный вариант: записывать нечего
    let same = match mode {
        Some(legacy::Legacy::Updates) => choice == Some("block"),
        Some(legacy::Legacy::Manual) => choice == Some("manual"),
        _ => false,
    };
    if same && mode.is_some_and(|m| m.complete(e, s)) {
        return Ok(false);
    }
    // Иначе сначала снимаем настройки LLC: блокировку — её скриптом, ручной режим — здесь же
    if legacy::restore(mode, e, s)? {
        e.log(Level::Info, "Настройки LLC сняты, применяется выбранный режим");
    }
    if choice == Some("block") {
        return Ok(true);
    }
    // В старых копиях даже ручной режим мог менять сервер и другие политики.
    // Сначала возвращаем весь исходный набор, включая триггеры, и лишь потом меняем NoAutoUpdate.
    if e.record(UPDATES).is_some_and(|r| {
        !r.services.is_empty() || !r.tasks.is_empty() || !r.deleted_keys.is_empty()
            || r.registry.iter().any(|b| !b.path.eq_ignore_ascii_case(AU) || !b.name.eq_ignore_ascii_case("NoAutoUpdate"))
    }) {
        e.restore(UPDATES, |_, _| Ok(()))?;
    }
    if update_access_restricted(e) {
        return Err("Другие политики или службы блокируют Центр обновления. Режим не изменён.".into());
    }
    Ok(true)
}

fn updates_status(e: &Engine, s: &Sys) -> Status {
    if let Some(mode) = legacy::updates(e) {
        return mode.status(e, s);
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
        reg(LEGACY_AU, "IncludeRecommendedUpdates", 0),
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
    if let Some(mode) = legacy::drivers(e) {
        return mode.status(e, s);
    }
    let st = Status::of_entries(e, &driver_entries(e, s, None));
    if st.state == State::Applied && (!e.has_hosts_block("drivers") || restrictions_incomplete(e, "sec.drivers", &DRIVER_SERVICES))
        || st.state == State::Default && e.record("sec.drivers").is_some()
    {
        return Status::new(State::Partial, "применено не всё");
    }
    st
}

fn defender_card() -> Tweak {
    Tweak {
        kind: Kind::Action,
        impact: Impact::Medium,
        // Сводка отчёта Get-MpComputerStatus и типы запуска служб и драйверов антивируса
        status: Some(|e, s| Status::new(State::Info, crate::health::defender_short(e, s))),
        lowers_security: true,
        summary: "Отключение и включение Защитника в безопасном режиме",
        details: "После перезагрузки программа откроет страницу «Защита и обновления» с командами отключения и \
                  включения. Скрипт LLC также меняет настройки брандмауэра. Подробный статус служб, компонентов и \
                  политик Защитника показан на той же странице.",
        choices: vec![
            ch("safeboot", "Перезагрузиться в безопасный режим", "перезапуск").rec().only(&[Need::NotSafeMode]),
            ch("disable", "Отключить Защитник", "отключить").rec().only(&[Need::SafeMode]),
            ch("enable", "Включить Защитник", "включить").only(&[Need::SafeMode]),
            ch("normal", "Вернуться к обычной загрузке", "обычный режим").only(&[Need::SafeMode]),
            ch("open", "Открыть «Безопасность Windows»", "открыть").only(&[Need::NotSafeMode]),
        ],
        apply: Some(|e, _, c| match c {
            Some("safeboot") => enter_safe_mode(e),
            Some("disable") => e.run_llc(LlcAction::DisableDefender),
            Some("enable") => e.run_llc(LlcAction::EnableDefender),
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
            summary: "Исключить библиотеки Steam, процесс CS2 и кэш шейдеров",
            details: "В исключения Защитника добавляются папки steamapps, кэши шейдеров NVIDIA, AMD и DirectX и процесс \
                      cs2.exe. При откате удаляются добавленные программой исключения.",
            apply: Some(|e, s, _| {
                let (mut paths, mut procs) = defender_targets(s);
                if let Some(d) = s.probe.as_ref().and_then(|p| p.defender.as_ref()) {
                    paths.retain(|p| !d.paths.iter().any(|x| x.eq_ignore_ascii_case(p)));
                    procs.retain(|p| !d.processes.iter().any(|x| x.eq_ignore_ascii_case(p)));
                } else if e.mode() != Mode::Test {
                    return Err("Не удалось получить список исключений Защитника.".into());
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
            summary: "Отключение Центра обновления, ручная установка или настройки Windows",
            details: "Отключение меняет политики, службы, триггеры и задачи Центра обновления. При смене режима \
                      программа возвращает сохранённые параметры. Ручная установка и настройки Windows меняют только \
                      политику автоматического обновления.",
            choices: vec![
                ch("block", "Отключить Центр обновления", "блокировка").rec().with(block_entries()),
                ch("manual", "Ручная установка", "ручной режим").with(vec![reg(AU, "NoAutoUpdate", 1)]),
                ch("auto", "Настройки Windows", "по умолчанию").with(vec![unset(AU, "NoAutoUpdate")]),
            ],
            default_choice: Some("auto"),
            prepare: Some(prepare_updates),
            apply: Some(|e, _, c| {
                if c != Some("block") {
                    return Ok(());
                }
                disable_services(e, &UPDATE_SERVICES, true)?;
                let skipped = remove_triggers(e, &UPDATE_SERVICES) + disable_tasks(e, &UPDATE_TASKS) + disable_again(e, &UPDATE_SERVICES);
                report_skipped(e, skipped)
            }),
            status: Some(updates_status),
            unlock: Some(|e, s| {
                if legacy::restore(legacy::updates(e), e, s)? {
                    return Ok(true);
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
            note: Some(|e, s| legacy::updates(e).map(|mode| mode.note(e, s).into())),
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
            unlock: Some(|e, s| legacy::restore(legacy::drivers(e), e, s)),
            note: Some(|e, s| legacy::drivers(e).map(|mode| mode.note(e, s).into())),
            // Полная блокировка LLC уже отключает автоустановку. Неполную сначала снимает её скрипт.
            prepare: Some(|e, s, _| {
                let mode = legacy::drivers(e);
                if mode.is_some_and(|m| m.complete(e, s)) {
                    return Ok(false);
                }
                legacy::restore(mode, e, s).map(|_| true)
            }),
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
            summary: "Режим без запросов или полное отключение UAC",
            details: "Режим без запросов включает UAC и автоматически повышает права администратора. Оба профиля \
                      используют этот вариант. Полное отключение UAC вступает в силу после перезагрузки и может повлиять \
                      на запуск приложений Microsoft Store.",
            choices: vec![
                uac("quiet", "Без запросов для администратора", "без запросов", 1, 0, 0).rec(),
                uac("off", "Полностью отключить UAC", "выключен", 0, 0, 0),
                uac("default", "Как в Windows", "по умолчанию", 1, 5, 1),
            ],
            default_choice: Some("default"),
            ..t("sec.uac", "Контроль учётных записей (UAC)")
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

    #[test]
    fn incomplete_llc_lock_is_removed_by_its_script_before_the_first_write() {
        let mut sb = Sandbox::new();
        let (e, s) = (&mut sb.e, Sys::sample());
        e.set_reg(r"HKLM\SOFTWARE\WUBlocker", "DriverUpdatesLocked", 1).unwrap();
        e.set_reg(WU, "WUServer", "http://localhost").unwrap();
        let before = snapshot(e, r"HKLM\SOFTWARE");
        for (id, script) in [(UPDATES, "SCRIPT WindowsUpdate.ps1 -Action Enable"), ("sec.drivers", "SCRIPT DriverUpdates.ps1 -Action Enable")] {
            let t = tweak(id);
            assert_eq!(status(&t, e, &s).state, State::Partial);
            // В песочнице скрипт только записывается. Нулевой код не доказывает возврат: запись не начинается.
            for result in [apply(&t, t.recommended(), e, &s), revert(&t, e, &s)] {
                let error = result.unwrap_err();
                assert!(error.contains("сохраняется блокировка"), "{error}");
            }
            assert!(e.record(id).is_none());
            assert_eq!(snapshot(e, r"HKLM\SOFTWARE"), before);
            assert_eq!(e.calls, [script, script]);
            e.calls.clear();
        }
    }

    #[test]
    fn complete_llc_lock_counts_as_the_chosen_mode() {
        let mut sb = Sandbox::new();
        let (e, s) = (&mut sb.e, Sys::sample());
        e.set_reg(r"HKLM\SOFTWARE\WUBlocker", "DriverUpdatesLocked", 1).unwrap();
        for x in block_entries().into_iter().chain(driver_entries(e, &s, None)) {
            x.write(e, &x.value).unwrap();
        }
        for name in UPDATE_SERVICES.iter().chain(&DRIVER_SERVICES) {
            e.set_reg(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}"), "Start", 4).unwrap();
        }
        let machine = |e: &Engine| [snapshot(e, r"HKLM\SOFTWARE"), snapshot(e, r"HKLM\SYSTEM")];
        let before = machine(e);
        let (updates, drivers) = (tweak(UPDATES), tweak("sec.drivers"));
        let st = status(&updates, e, &s);
        assert_eq!((st.state, st.choice), (State::Applied, Some("block")));
        assert_eq!(status(&drivers, e, &s).state, State::Applied);
        // Отключать нечего: блокировка LLC сохраняется как есть, записи программы нет
        apply(&updates, Some("block"), e, &s).unwrap();
        apply(&drivers, None, e, &s).unwrap();
        assert!(e.record(UPDATES).is_none() && e.record("sec.drivers").is_none());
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
        let saved = crate::engine::state::State::load(&e.data_dir().join("state.json"), false);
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
