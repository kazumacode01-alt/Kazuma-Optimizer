//! Блокировка Центра обновления и защита от самовосстановления Windows.
//!
//! Отключает службы и задачи, убирает триггеры и FailureActions, запирает разделы реестра и DACL
//! служб, убирает WaaSMedic, upfc/SIH и XML-манифесты WaaS. Исходное хранится в разделе
//! `HKLM\SOFTWARE\WUBlocker` и файлах `.wublocker.bak`: по ним блокировку снимает `rollback.rs`.
//! Имена и формат этих данных менять нельзя — иначе действующую блокировку не снять.

use super::rollback;
use super::*;
use crate::engine::Mode;
use crate::engine::acl::{decode_task_xml, encode_task_xml, locked_service_sddl, service_sid};
use crate::engine::system::StartType;
use std::path::{Path, PathBuf};

const DEV_INSTALL_SET: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeviceInstall\Settings";
const DEV_INSTALLER: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\DeviceInstaller";
const DEV_META_CUR: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Device Metadata";
const PM_CUR: &str = r"HKLM\SOFTWARE\Microsoft\PolicyManager\current\device\Update";
const PM_DEF: &str = r"HKLM\SOFTWARE\Microsoft\PolicyManager\default\Update\ExcludeWUDriversInQualityUpdate";
const WU_UX: &str = r"HKLM\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings";

const TASK_DENY_RIGHTS: &str = "(W,D,WDAC,WO)";
const WAAS_DIR_DENY_RIGHTS: &str = "(OI)(CI)(W,D)";
const WAASMEDIC_NULL_IMAGE: &str = r"%SystemRoot%\System32\svchost.exe -k WUBlockerNullified";

fn backup_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(BACKUP_SUFFIX);
    PathBuf::from(s)
}

fn lock_keys() -> [&'static str; 13] {
    [
        WU,
        AU,
        STORE,
        AUTO_UPDATE,
        SEARCH,
        SEARCH_POL,
        DEV_INSTALL_SET,
        DEV_INSTALLER,
        DEV_META_POL,
        DEV_META_CUR,
        PM_CUR,
        PM_DEF,
        WU_UX,
    ]
}

fn save_start_backup(e: &mut Engine, svc: &str) {
    if e.reg_str(START_BACKUP_KEY, svc).is_some_and(|s| !s.is_empty()) {
        return;
    }
    let key = service_key(svc);
    let Some(start) = e.reg_u32(&key, "Start") else { return };
    if start == 4 {
        return;
    }
    let delayed = e.reg_u32(&key, "DelayedAutostart").unwrap_or(0);
    if let Err(why) = e.set_reg(START_BACKUP_KEY, svc, format!("{start},{delayed}").as_str()) {
        e.log(Level::Warn, format!("Не сохранён тип запуска {svc}: {why}"));
    }
}

fn save_and_neutralize_recovery(e: &mut Engine, svc: &str) {
    let backed_up = e
        .reg_str(FAILURE_BACKUP_KEY, svc)
        .and_then(|s| rollback::b64_decode(&s))
        .is_some_and(|b| !rollback::failure_actions_neutral(&b));
    let paths = e.all_control_sets(svc);
    if !backed_up {
        for path in &paths {
            if let Some(RegData::Binary(fa)) = e.reg(path, "FailureActions")
                && !rollback::failure_actions_neutral(&fa)
            {
                let b64 = rollback::b64_encode(&fa);
                if let Err(why) = e.set_reg(FAILURE_BACKUP_KEY, svc, b64.as_str()) {
                    e.log(Level::Warn, format!("FailureActions {svc}: {why}"));
                }
                break;
            }
        }
    }
    for path in &paths {
        let _ = e.set_reg(path, "FailureActions", RegData::Binary(vec![0; 36]));
        let _ = e.delete_reg(path, "FailureCommand");
    }
    let _ = e.exec("sc", &["failure", svc, "reset=", "0", "actions=", "///"]);
    let _ = e.exec("sc", &["failureflag", svc, "0"]);
}

/// Сохраняет TriggerInfo в `WUBlocker\TriggerBackup` и удаляет его. Без копии не удаляем:
/// иначе триггеры не вернуть.
fn remove_triggers_with_backup(e: &mut Engine, svc: &str) -> bool {
    let triggers: Vec<String> = e
        .all_control_sets(svc)
        .into_iter()
        .map(|p| format!(r"{p}\TriggerInfo"))
        .filter(|p| e.key_exists(p))
        .collect();
    let mut has_backup = e.reg_str(TRIGGER_BACKUP_KEY, svc).is_some_and(|s| !s.is_empty());
    if !has_backup {
        for path in &triggers {
            if let Some(text) = e.export_reg_text(path) {
                match e.set_reg(TRIGGER_BACKUP_KEY, svc, text.as_str()) {
                    Ok(()) => {
                        has_backup = true;
                        break;
                    }
                    Err(why) => e.log(Level::Warn, format!("Триггеры {svc}: копия не сохранена: {why}")),
                }
            }
        }
    }
    if !has_backup {
        if !triggers.is_empty() {
            e.log(Level::Warn, format!("Триггеры {svc} не удалены: нет резервной копии"));
        }
        return true;
    }
    let mut ok = true;
    for path in triggers {
        if let Err(why) = e.delete_key(&path) {
            ok = false;
            e.log(Level::Warn, format!("Триггеры {svc} не удалены ({path}): {why}"));
        }
    }
    let _ = e.exec("sc", &["triggerinfo", svc, "delete"]);
    ok
}

fn lock_service(e: &mut Engine, svc: &str) -> bool {
    let existing = e.service_sddl(svc).unwrap_or_default();
    let has_our_lock = |s: &str| s.contains("(D;;DCRPWPWDWO;;;SY)");
    if existing.contains("D:") && !has_our_lock(&existing) {
        let already = e.reg_str(SERVICE_SDDL_KEY, svc).is_some_and(|s| s.contains("D:") && !has_our_lock(&s));
        if !already
            && let Err(why) = e.set_reg(SERVICE_SDDL_KEY, svc, existing.as_str())
        {
            e.log(Level::Warn, format!("ServiceSDDL {svc}: {why}"));
        }
    }
    let saved = e
        .reg_str(SERVICE_SDDL_KEY, svc)
        .filter(|s| s.contains("D:") && !has_our_lock(s))
        .unwrap_or(existing);
    let locked = locked_service_sddl(&saved, Some(&service_sid(svc)));
    let mut ok = true;
    // Сначала реестр: диспетчер служб сам пишет туда новые права, и копия исходных снялась бы уже с запретом
    if let Err(why) = e.write_service_security(svc, &locked) {
        ok = false;
        e.log(Level::Warn, format!("Security службы {svc} не записан: {why}"));
    }
    if let Err(why) = e.set_service_sddl(svc, &locked) {
        ok = false;
        e.log(Level::Warn, format!("DACL службы {svc} не заперт: {why}"));
    }
    ok
}

fn harden_binary(e: &mut Engine, path: &Path) -> Res {
    let bak = backup_path(path);
    if e.mode() == Mode::Test {
        e.grant_admin_path(path, false)?;
        e.rename_file(path, &bak)?;
        e.deny_file(&bak, "(F)", false)?;
        return Ok(());
    }
    if !path.exists() {
        if bak.exists() {
            let _ = e.deny_file(&bak, "(F)", false);
        }
        return Ok(());
    }
    let _ = e.grant_admin_path(path, false);
    let _ = e.remove_file_deny(path, false);
    if bak.exists() {
        let _ = e.grant_admin_path(&bak, false);
        let _ = e.remove_file_deny(&bak, false);
        if let Err(why) = e.remove_path(&bak) {
            e.log(Level::Warn, format!("Старая копия {} не удалена: {why}", bak.display()));
        }
    }
    match e.rename_file(path, &bak) {
        Ok(()) => {
            let _ = e.deny_file(&bak, "(F)", false);
        }
        Err(why) => {
            e.log(Level::Warn, format!("{} не переименован: {why}", path.display()));
            let _ = e.deny_file(path, "(F)", false);
        }
    }
    Ok(())
}

fn harden_binaries(e: &mut Engine, names: &[&str]) {
    let dir = sys32();
    for name in names {
        let _ = harden_binary(e, &dir.join(name));
    }
}

fn nullify_waas_image(e: &mut Engine) {
    if !service_installed(e, "WaaSMedicSvc") {
        return;
    }
    let key = service_key("WaaSMedicSvc");
    if let Some(orig) = e.reg_str(&key, "ImagePath")
        && !orig.is_empty()
        && !orig.contains("WUBlockerNullified")
    {
        let _ = e.set_reg(IMAGE_BACKUP_KEY, "WaaSMedicImagePathBackup", orig.as_str());
    }
    for path in e.all_control_sets("WaaSMedicSvc") {
        let _ = e.set_reg(&path, "ImagePath", RegData::ExpandSz(WAASMEDIC_NULL_IMAGE.into()));
    }
}

/// Меняет `start="demand|auto|delayedAuto"` на `start="disabled"` и `<enabled>true</enabled>`
/// на `<enabled>false</enabled>`, не трогая остальной XML и кодировку.
fn patch_waas_xml(text: &str) -> (String, bool) {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut changed = false;
    let mut i = 0usize;
    while let Some(rel) = lower[i..].find("start") {
        let pos = i + rel;
        let after = pos + 5;
        let prev_ok = pos == 0 || (!bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'_' && bytes[pos - 1] != b'-');
        if !prev_ok || (after < bytes.len() && (bytes[after].is_ascii_alphanumeric() || bytes[after] == b'_')) {
            i = after;
            continue;
        }
        let mut j = after;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b'=' {
            i = after;
            continue;
        }
        j += 1;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || (bytes[j] != b'"' && bytes[j] != b'\'') {
            i = after;
            continue;
        }
        let quote = bytes[j];
        let vstart = j + 1;
        let Some(vend_rel) = bytes[vstart..].iter().position(|&b| b == quote) else { break };
        let vend = vstart + vend_rel;
        let val = &text[vstart..vend];
        if ["demand", "auto", "delayedAuto"].iter().any(|v| v.eq_ignore_ascii_case(val)) {
            out.push_str(&text[last..vstart]);
            out.push_str("disabled");
            last = vend;
            changed = true;
        }
        i = vend + 1;
    }
    out.push_str(&text[last..]);
    let text = out;
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut i = 0usize;
    while let Some(rel) = lower[i..].find("<enabled") {
        let pos = i + rel;
        let after = pos + 8;
        if after < lower.len() && lower.as_bytes()[after] != b'>' && !lower.as_bytes()[after].is_ascii_whitespace() {
            i = after;
            continue;
        }
        let Some(gt_rel) = text[after..].find('>') else { break };
        let gt = after + gt_rel;
        let Some(close_rel) = lower[gt + 1..].find("</enabled") else { break };
        let close_start = gt + 1 + close_rel;
        let Some(close_gt_rel) = text[close_start..].find('>') else { break };
        let close_gt = close_start + close_gt_rel;
        if text[gt + 1..close_start].trim().eq_ignore_ascii_case("true") {
            out.push_str(&text[last..pos]);
            out.push_str("<enabled>false</enabled>");
            last = close_gt + 1;
            changed = true;
        }
        i = close_gt + 1;
    }
    out.push_str(&text[last..]);
    (out, changed)
}

fn harden_waas_xml(e: &mut Engine) {
    if e.mode() == Mode::Test {
        return;
    }
    let dir = waas_dir();
    if !dir.is_dir() {
        return;
    }
    let _ = e.grant_admin_path(&dir, true);
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|x| x.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().ends_with(".xml")))
        .collect();
    files.sort();
    for path in files {
        let _ = e.grant_admin_path(&path, false);
        let bak = backup_path(&path);
        if !bak.exists()
            && let Err(why) = e.copy_file(&path, &bak)
        {
            e.log(Level::Warn, format!("XML WaaS: копия {} не создана: {why}", path.display()));
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let (text, enc) = decode_task_xml(&bytes);
        let (patched, changed) = patch_waas_xml(&text);
        if changed
            && let Err(why) = e.write_file_bytes(&path, &encode_task_xml(&patched, enc))
        {
            e.log(Level::Warn, format!("XML WaaS: {} не изменён: {why}", path.display()));
        }
    }
    let _ = e.deny_file(&dir, WAAS_DIR_DENY_RIGHTS, false);
}

fn harden_tasks(e: &mut Engine) -> usize {
    let mut skipped = 0;
    for task in UPDATE_TASKS {
        // Сначала спрашиваем планировщик и выключаем задачу, потом правим XML и запираем файл:
        // иначе изменённый XML скроет, что задача ещё включена в самом планировщике.
        // Выключенная задача тоже попадает в запись: откат вернёт её выключенной, а не включит
        if e.task_enabled(task).is_some()
            && let Err(why) = e.set_task(task, false)
        {
            skipped += 1;
            e.log(Level::Warn, format!("Задача {task} не выключена: {why}"));
        }
        let file = task_file(task);
        let exists = e.mode() == Mode::Test || file.is_file();
        if exists {
            let _ = e.grant_admin_path(&file, false);
            if let Err(why) = e.set_task_file_enabled(task, false) {
                e.log(Level::Warn, format!("XML задачи {task} не выключен: {why}"));
            }
            let _ = e.remove_file_deny(&file, false);
            let _ = e.deny_file(&file, TASK_DENY_RIGHTS, false);
        }
        let self_healing = task.starts_with(r"\Microsoft\Windows\WaaSMedic\")
            || task.starts_with(r"\Microsoft\Windows\UpdateOrchestrator\")
            || task.ends_with(r"\sih")
            || task.ends_with(r"\sihboot");
        if self_healing {
            let leaf = format!("{TASK_CACHE}{task}");
            if e.key_exists(&leaf) || e.key_present(&leaf) {
                let extra = leaf.contains("WaaSMedic").then(|| service_sid("WaaSMedicSvc"));
                if let Err(why) = e.add_reg_deny(&leaf, extra.as_deref()) {
                    e.log(Level::Warn, format!("TaskCache {task} не заперт: {why}"));
                }
            }
        }
    }
    for (path, extra) in [
        (WAASMEDIC_TASK_CACHE, Some(service_sid("WaaSMedicSvc"))),
        (UPDATE_TASK_CACHE, None),
    ] {
        if (e.key_exists(path) || e.key_present(path))
            && let Err(why) = e.add_reg_deny(path, extra.as_deref())
        {
            e.log(Level::Warn, format!("TaskCache {path} не заперт: {why}"));
        }
    }
    skipped
}

/// Снимает deny-ACE с разделов, служб и задач, а также запреты на файлы задач.
/// Нужно до изменения значений и до `Engine::restore`: иначе администратор не сможет писать.
pub(super) fn unlock_registry(e: &mut Engine) {
    for svc in UPDATE_SERVICES {
        if service_installed(e, svc) {
            rollback::remove_service_deny(e, svc);
        }
    }
    for key in lock_keys() {
        if e.key_exists(key) || e.key_present(key) {
            let _ = e.unlock_reg(key);
        }
    }
    let mut keys: Vec<String> = vec![WAASMEDIC_TASK_CACHE.into(), UPDATE_TASK_CACHE.into()];
    for task in UPDATE_TASKS {
        keys.push(format!("{TASK_CACHE}{task}"));
    }
    for key in keys {
        if e.key_exists(&key) || e.key_present(&key) {
            let _ = e.unlock_reg(&key);
        }
    }
    let recorded = e.record(UPDATES).map(|r| r.tasks.clone());
    if e.mode() == Mode::Test {
        return;
    }
    for task in UPDATE_TASKS {
        let file = task_file(task);
        if !file.is_file() {
            continue;
        }
        let _ = e.remove_file_deny(&file, false);
        let state = recorded.as_ref().and_then(|list| list.iter().find(|t| t.path == task).map(|t| t.enabled));
        let _ = e.set_task_file_enabled(task, state.unwrap_or(true));
    }
}

/// Остались ли следы блокировки: deny-ACE, запертый DACL службы или файлы `.wublocker.bak`.
pub(super) fn has_artifacts(e: &mut Engine) -> bool {
    if lock_keys().iter().any(|k| e.reg_denied(k)) {
        return true;
    }
    for svc in UPDATE_SERVICES {
        if service_installed(e, svc) && (e.reg_denied(&service_key(svc)) || e.service_dacl_locked(svc)) {
            return true;
        }
    }
    if e.reg_str(SERVICE_SDDL_KEY, "WaaSMedicSvc").is_some()
        || e.reg_str(IMAGE_BACKUP_KEY, "WaaSMedicImagePathBackup").is_some()
    {
        return true;
    }
    if e.mode() != Mode::Test {
        if WAASMEDIC_FILES.iter().chain(UPFC_FILES.iter()).any(|n| backup_path(&sys32().join(n)).exists()) {
            return true;
        }
        let dir = waas_dir();
        if dir.is_dir()
            && std::fs::read_dir(&dir).ok().into_iter().flatten().flatten().any(|x| {
                x.file_name().to_string_lossy().ends_with(BACKUP_SUFFIX)
            })
        {
            return true;
        }
    }
    false
}

/// Полный возврат анти-самовосстановления перед `Engine::restore`.
pub(super) fn cleanup(e: &mut Engine) {
    let waas_dir = waas_dir();
    unlock_registry(e);
    for svc in UPDATE_SERVICES {
        let _ = e.forget_locked_security(UPDATES, svc);
        // В песочнице DACL хранится отдельно от раздела службы
        if (e.mode() == Mode::Test || service_installed(e, svc)) && e.service_dacl_locked(svc) {
            rollback::unlock_service_dacl(e, svc, &waas_dir);
        }
    }
    let _ = rollback::restore_waas_medic(e);
    if e.mode() != Mode::Test && waas_dir.is_dir() {
        let _ = e.grant_admin_path(&waas_dir, true);
        let _ = e.remove_file_deny(&waas_dir, true);
    }
}

pub(super) fn disable(e: &mut Engine, _: &Sys) -> Res {
    e.log(Level::Info, "Блокировка Центра обновления: отключение самовосстановления Windows");
    // Сначала останавливаем службы, чтобы они не перечитали старые параметры.
    for svc in UPDATE_SERVICES {
        if service_installed(e, svc) {
            let _ = e.stop_service(svc);
        }
    }
    let mut skipped = 0;
    for svc in UPDATE_SERVICES {
        if !service_installed(e, svc) {
            continue;
        }
        save_start_backup(e, svc);
        rollback::remove_service_deny(e, svc);
        if !remove_triggers_with_backup(e, svc) {
            skipped += 1;
        }
        save_and_neutralize_recovery(e, svc);
        if svc == "WaaSMedicSvc" {
            harden_binaries(e, &WAASMEDIC_FILES);
            nullify_waas_image(e);
        }
        // Тип запуска во всех ControlSet; sc config — для SCM, реестр — для остальных копий.
        if let Err(why) = e.set_service_start(svc, StartType::Disabled) {
            e.log(Level::Warn, format!("Служба {svc}: sc config не сработал: {why}"));
        }
        for path in e.all_control_sets(svc) {
            let _ = e.set_reg(&path, "Start", 4u32);
            let _ = e.set_reg(&path, "DelayedAutostart", 0u32);
        }
        if !lock_service(e, svc) {
            e.log(Level::Warn, format!("DACL службы {svc} заперт не полностью"));
        }
        let extra = service_sid(svc);
        for path in e.all_control_sets(svc) {
            if let Err(why) = e.add_reg_deny(&path, Some(&extra)) {
                e.log(Level::Warn, format!("Раздел службы {svc} не заперт: {why}"));
            }
        }
    }
    harden_binaries(e, &UPFC_FILES);
    harden_waas_xml(e);

    for key in lock_keys() {
        if (e.key_exists(key) || e.key_present(key))
            && let Err(why) = e.add_reg_deny(key, None)
        {
            e.log(Level::Warn, format!("Раздел {key} не заперт: {why}"));
        }
    }
    skipped += harden_tasks(e);

    // Что-то из служб могло успеть восстановиться, пока шли изменения.
    for svc in UPDATE_SERVICES {
        if e.service(svc).is_some_and(|c| c.start != 4) {
            let _ = e.unlock_reg(&service_key(svc));
            let _ = e.set_service_start(svc, StartType::Disabled);
            for path in e.all_control_sets(svc) {
                let _ = e.set_reg(&path, "Start", 4u32);
            }
            let _ = e.add_reg_deny(&service_key(svc), Some(&service_sid(svc)));
            if e.service(svc).is_some_and(|c| c.start != 4) {
                skipped += 1;
            }
        }
    }
    super::report_skipped(e, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_waas_xml_demand_and_enabled() {
        let xml = "<?xml version=\"1.0\"?>\r\n<serviceData name=\"wuauserv\" start = \"demand\" />\r\n<settings><enabled> true </enabled></settings>";
        let (patched, changed) = patch_waas_xml(xml);
        assert!(changed);
        assert!(patched.contains("start = \"disabled\""));
        assert!(patched.contains("<enabled>false</enabled>"));
        assert!(patched.contains("serviceData name=\"wuauserv\""));
        let (again, changed) = patch_waas_xml(&patched);
        assert!(!changed && again == patched);
        // Атрибуты с похожим именем (startup, start2) не трогаем.
        let other = "<x startup=\"auto\" start2=\"auto\"/>";
        assert_eq!(patch_waas_xml(other), (other.to_string(), false));
    }
}
