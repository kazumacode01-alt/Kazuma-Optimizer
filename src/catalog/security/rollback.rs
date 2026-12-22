//! Снятие блокировки обновлений по данным раздела `WUBlocker`: возвращаются политики,
//! ACL служб и разделов, триггеры, FailureActions, файлы и задачи.

use super::*;
use crate::engine::Mode;
use crate::engine::system::StartType;
use std::path::{Path, PathBuf};

const DENY_PATTERN: &str = "(D;;DCRPWPWDWO;;;SY)";

pub(super) fn b64_decode(s: &str) -> Option<Vec<u8>> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = vec![];
    let mut buf = 0u32;
    let mut bits = 0;
    for b in bytes {
        if b == b'=' {
            break;
        }
        let v = T.iter().position(|x| *x == b)? as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

pub(super) fn b64_encode(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// Читает UTF-16 LE/BE или UTF-8 файл с BOM (манифесты WaaS и XML задач хранятся в UTF-16).
fn read_text_file(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        Some(String::from_utf16_lossy(&units))
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
        Some(String::from_utf16_lossy(&units))
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        Some(String::from_utf8_lossy(&bytes[3..]).into_owned())
    } else {
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }
}

pub(super) fn failure_actions_neutral(fa: &[u8]) -> bool {
    if fa.len() < 20 {
        return true;
    }
    let count = i32::from_le_bytes(fa[12..16].try_into().unwrap());
    if count <= 0 {
        return true;
    }
    let mut off = i32::from_le_bytes(fa[16..20].try_into().unwrap());
    if off < 20 {
        off = 20;
    }
    for i in 0..count as usize {
        let pos = off as usize + 8 * i;
        if pos + 4 > fa.len() {
            break;
        }
        if i32::from_le_bytes(fa[pos..pos + 4].try_into().unwrap()) != 0 {
            return false;
        }
    }
    true
}

fn default_failure_actions(service: &str, waas_dir: &Path, test: bool) -> Option<Vec<u8>> {
    // Сначала ищем failureActions в манифестах WaaS (оригинал или .wublocker.bak).
    if !test && waas_dir.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(waas_dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".xml") || n.to_string_lossy().ends_with(".wublocker.bak")))
            .collect();
        files.sort();
        for f in files {
            let Some(txt) = read_text_file(&f) else { continue };
            let Some(name_pos) = txt.find(&format!("name=\"{service}\"")) else { continue };
            // Убеждаемся, что это <serviceData ... name="...">.
            if !txt[..name_pos].contains("<serviceData") {
                continue;
            }
            let Some(fa_pos) = txt.find("<failureActions") else { continue };
            let tail = &txt[fa_pos..];
            let Some(end) = tail.find("</failureActions>") else { continue };
            let block = &tail[..end];
            let Some(rp) = block.find("resetPeriod=\"") else { continue };
            let reset: i32 = block[rp + 13..].split('"').next()?.parse().ok()?;
            let mut actions: Vec<(i32, i32)> = vec![];
            let mut rest = block;
            while let Some(ap) = rest.find("<action") {
                let tail = &rest[ap..];
                let Some(gt) = tail.find('>') else { break };
                let tag = &tail[..gt];
                let ty = tag.split("type=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
                let delay: i32 = tag.split("delay=\"").nth(1).and_then(|s| s.split('"').next()).and_then(|s| s.parse().ok()).unwrap_or(0);
                let code: i32 = match ty {
                    "restartService" => 1,
                    "reboot" => 2,
                    "runCommand" => 3,
                    _ => 0,
                };
                actions.push((code, delay));
                rest = &tail[gt + 1..];
            }
            if actions.is_empty() {
                continue;
            }
            let mut buf = vec![0u8; 20 + 8 * actions.len()];
            buf[0..4].copy_from_slice(&reset.to_le_bytes());
            buf[12..16].copy_from_slice(&(actions.len() as i32).to_le_bytes());
            buf[16..20].copy_from_slice(&20i32.to_le_bytes());
            for (i, (code, delay)) in actions.iter().enumerate() {
                buf[20 + 8 * i..24 + 8 * i].copy_from_slice(&code.to_le_bytes());
                buf[24 + 8 * i..28 + 8 * i].copy_from_slice(&delay.to_le_bytes());
            }
            return Some(buf);
        }
    }
    type FailureRow = (&'static str, i32, &'static [(i32, i32)]);
    let table: [FailureRow; 5] = [
        ("wuauserv", 86400, &[(1, 60000), (0, 0), (0, 0)]),
        ("BITS", 86400, &[(1, 60000), (1, 120000), (0, 0)]),
        ("DoSvc", 86400, &[(1, 60000), (1, 60000), (0, 0)]),
        ("UsoSvc", 86400, &[(1, 120000), (1, 300000), (0, 0)]),
        ("WaaSMedicSvc", 900, &[(1, 120000), (1, 300000), (0, 0)]),
    ];
    let (_, reset, actions) = table.iter().find(|(n, _, _)| *n == service)?;
    let (reset, actions): (i32, &[(i32, i32)]) = (*reset, actions);
    let mut buf = vec![0u8; 20 + 8 * actions.len()];
    buf[0..4].copy_from_slice(&reset.to_le_bytes());
    buf[12..16].copy_from_slice(&(actions.len() as i32).to_le_bytes());
    buf[16..20].copy_from_slice(&20i32.to_le_bytes());
    for (i, (code, delay)) in actions.iter().enumerate() {
        buf[20 + 8 * i..24 + 8 * i].copy_from_slice(&code.to_le_bytes());
        buf[24 + 8 * i..28 + 8 * i].copy_from_slice(&delay.to_le_bytes());
    }
    Some(buf)
}

fn default_service_sddl(service: &str, waas_dir: &Path, test: bool) -> String {
    if !test && waas_dir.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(waas_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".xml") || n.to_string_lossy().ends_with(".wublocker.bak")))
            .collect();
        files.sort();
        for f in files {
            let Some(txt) = read_text_file(&f) else { continue };
            let Some(np) = txt.find(&format!("name=\"{service}\"")) else { continue };
            if !txt[..np].contains("<serviceData") {
                continue;
            }
            let Some(sd_pos) = txt.find("securityDescriptorDefinition") else { continue };
            let tail = &txt[sd_pos..];
            if let Some(idx) = tail.find("sddl=\"") {
                let val = &tail[idx + 6..];
                if let Some(end) = val.find('"') {
                    let sd = val[..end].replace(";GA;", ";CCDCLCSWRPWPDTLOCRSDRCWDWO;");
                    if let Some(d) = sd.find("D:") {
                        return sd[d..].to_string();
                    }
                }
            }
        }
    }
    crate::engine::acl::default_service_sddl(service).to_string()
}

fn set_service_start_raw(e: &mut Engine, service: &str, start: u32, delayed: bool) -> Res {
    if e.service(service).is_some() {
        let st = match (start, delayed) {
            (2, true) => Some(StartType::AutomaticDelayed),
            (2, false) => Some(StartType::Automatic),
            (3, _) => Some(StartType::Manual),
            (4, _) => Some(StartType::Disabled),
            _ => None,
        };
        if let Some(st) = st {
            let _ = e.set_service_start(service, st);
        }
    }
    for path in e.all_control_sets(service) {
        e.set_reg(&path, "Start", start)?;
        e.set_reg(&path, "DelayedAutostart", u32::from(delayed))?;
    }
    Ok(())
}

pub(super) fn unlock_service_dacl(e: &mut Engine, service: &str, waas_dir: &Path) {
    let saved = e.reg_str(SERVICE_SDDL_KEY, service);
    let mut sddl = saved.filter(|s| !s.contains(DENY_PATTERN));
    if sddl.is_none() {
        if !e.service_dacl_locked(service) {
            return;
        }
        sddl = Some(default_service_sddl(service, waas_dir, e.mode() == Mode::Test));
        e.log(Level::Warn, format!("Для службы {service} нет сохранённого дескриптора — возвращён стандартный"));
    }
    let sddl = sddl.unwrap();
    let _ = e.write_service_security(service, &sddl);
    if let Err(why) = e.set_service_sddl(service, &sddl) {
        e.log(Level::Warn, format!("Дескриптор службы {service} не возвращён: {why}"));
        return;
    }
    if !e.service_dacl_locked(service) {
        let _ = e.delete_reg(SERVICE_SDDL_KEY, service);
    }
}

pub(super) fn restore_trigger(e: &mut Engine, service: &str, backup_key: &str) {
    if let Some(text) = e.reg_str(backup_key, service) {
        match e.apply_reg_text(&text, &format!("триггеры {service}")) {
            Ok(()) => {
                let _ = e.delete_reg(backup_key, service);
            }
            Err(why) => e.log(Level::Warn, format!("Триггеры {service} не восстановлены: {why}")),
        }
    }
}

fn restore_failure_actions(e: &mut Engine, service: &str, waas_dir: &Path) {
    let backup = e.reg_str(FAILURE_BACKUP_KEY, service).and_then(|s| b64_decode(&s));
    let mut fa = backup.filter(|b| !failure_actions_neutral(b));
    if fa.is_none() {
        let current = e.reg(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{service}"), "FailureActions");
        let neutral = match current {
            Some(RegData::Binary(b)) => failure_actions_neutral(&b),
            None => true,
            _ => true,
        };
        if !neutral {
            // Текущее значение не нейтрализовано — оно и есть исходное.
            let _ = e.delete_reg(FAILURE_BACKUP_KEY, service);
            return;
        }
        fa = default_failure_actions(service, waas_dir, e.mode() == Mode::Test);
    }
    let Some(fa) = fa else { return };
    let mut ok = true;
    for path in e.all_control_sets(service) {
        if let Err(why) = e.set_reg(&path, "FailureActions", RegData::Binary(fa.clone())) {
            ok = false;
            e.log(Level::Warn, format!("FailureActions {service}: {why}"));
        }
    }
    if ok {
        let _ = e.delete_reg(FAILURE_BACKUP_KEY, service);
    }
}

fn restore_waas_files(e: &mut Engine, sys32: &Path, targets: &[&str]) {
    if e.mode() == Mode::Test {
        return;
    }
    for name in targets {
        let orig = sys32.join(name);
        let bak = sys32.join(format!("{name}{BACKUP_SUFFIX}"));
        if !bak.exists() {
            if orig.exists() {
                let _ = e.remove_file_deny(&orig, false);
            }
            continue;
        }
        let _ = e.grant_admin_path(&bak, false);
        let _ = e.remove_file_deny(&bak, false);
        if !orig.exists() {
            let _ = e.rename_file(&bak, &orig);
        } else {
            let _ = e.remove_path(&bak);
            let _ = e.remove_file_deny(&orig, false);
        }
    }
}

fn restore_waas_xml(e: &mut Engine, waas_dir: &Path) {
    if e.mode() == Mode::Test || !waas_dir.is_dir() {
        return;
    }
    let _ = e.grant_admin_path(waas_dir, true);
    let Ok(entries) = std::fs::read_dir(waas_dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(orig_name) = name.strip_suffix(BACKUP_SUFFIX) {
            let orig = waas_dir.join(orig_name);
            if e.copy_file(&path, &orig).is_ok() {
                let _ = e.remove_path(&path);
            }
        }
    }
    let _ = e.remove_file_deny(waas_dir, true);
}

pub(super) fn restore_waas_medic(e: &mut Engine) -> Res {
    let sys32 = sys32();
    restore_waas_files(e, &sys32, &WAASMEDIC_FILES);
    restore_waas_files(e, &sys32, &UPFC_FILES);
    restore_waas_xml(e, &waas_dir());
    // ImagePath WaaSMedicSvc.
    let backup = e.reg_str(IMAGE_BACKUP_KEY, "WaaSMedicImagePathBackup");
    let orig = backup.unwrap_or_else(|| r"%SystemRoot%\system32\svchost.exe -k wusvcs -p".into());
    let mut all_ok = true;
    for path in e.all_control_sets("WaaSMedicSvc") {
        if let Err(why) = e.set_reg(&path, "ImagePath", RegData::ExpandSz(orig.clone())) {
            all_ok = false;
            e.log(Level::Warn, format!("ImagePath WaaSMedicSvc: {why}"));
        }
    }
    if all_ok {
        let _ = e.delete_reg(IMAGE_BACKUP_KEY, "WaaSMedicImagePathBackup");
    }
    Ok(())
}

fn unlock_tree_key(e: &mut Engine, path: &str) {
    if e.key_exists(path) {
        let _ = e.remove_reg_deny(path);
    }
}

fn enable_task_file(e: &mut Engine, task: &str) {
    let file = task_file(task);
    if e.mode() != Mode::Test && file.is_file() {
        let _ = e.grant_admin_path(&file, false);
        let _ = e.remove_file_deny(&file, false);
    }
    let _ = e.set_task_file_enabled(task, true);
}

fn enable_task(e: &mut Engine, task: &str) -> Res {
    unlock_tree_key(e, &format!("{TASK_CACHE}{task}"));
    enable_task_file(e, task);
    match e.task_enabled(task) {
        Some(false) => {
            if let Err(why) = e.set_task(task, true) {
                e.log(Level::Warn, format!("Задача {task} не включена: {why}"));
            }
        }
        Some(true) => {}
        None => {
            let file = task_file(task);
            if e.mode() == Mode::Test || file.is_file() {
                let _ = e.exec("schtasks", &["/create", "/xml", &file.display().to_string(), "/tn", task, "/f"]);
            }
        }
    }
    Ok(())
}

fn schedule_safe_mode_start(e: &mut Engine, s: &Sys) -> Vec<String> {
    let mut added = vec![];
    if !s.safe_mode || crate::sys::service_running("Schedule") == Some(true) {
        return added;
    }
    for mode in ["Minimal", "Network"] {
        for name in ["Schedule", "TimeBrokerSvc", "DcomLaunch", "RpcSs", "RpcEptMapper"] {
            let key = format!(r"HKLM\SYSTEM\CurrentControlSet\Control\SafeBoot\{mode}\{name}");
            if !e.key_exists(&key) && e.create_key(&key).is_ok() {
                let _ = e.set_reg(&key, "(Default)", "Service");
                added.push(key);
            }
        }
    }
    let _ = e.start_service("TimeBrokerSvc");
    if e.start_service("Schedule").is_ok() {
        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_secs(12) {
            if crate::sys::service_running("Schedule") == Some(true) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
    added
}

fn schedule_safe_mode_stop(e: &mut Engine, added: &[String]) {
    if added.is_empty() {
        return;
    }
    let _ = e.stop_service("Schedule");
    for key in added {
        let _ = e.delete_key(key);
    }
}

/// Снимает deny-ACE со всех ControlSet службы, её `Security` и `TriggerInfo`.
pub(super) fn remove_service_deny(e: &mut Engine, svc: &str) {
    for path in e.all_control_sets(svc) {
        let _ = e.remove_reg_deny(&path);
        let sec = format!(r"{path}\Security");
        if e.key_exists(&sec) {
            let _ = e.remove_reg_deny(&sec);
        }
        let trig = format!(r"{path}\TriggerInfo");
        if e.key_exists(&trig) {
            let _ = e.remove_reg_deny(&trig);
            for sub in e.subkeys(&trig) {
                let _ = e.remove_reg_deny(&format!(r"{trig}\{sub}"));
            }
        }
    }
}

pub(super) fn enable_updates(e: &mut Engine, s: &Sys) -> Res {
    e.log(Level::Info, "Снятие блокировки Центра обновления");
    let waas_dir = waas_dir();
    let services = UPDATE_SERVICES.map(|svc| (svc, service_installed(e, svc)));

    // Шаг 0: снять DENY со всех ControlSet и разделов служб.
    for (svc, _) in services.iter().filter(|(_, installed)| *installed) {
        remove_service_deny(e, svc);
    }

    // Шаг 1-2: вернуть бинарники WaaS, XML и дескрипторы служб.
    let _ = restore_waas_medic(e);
    for (svc, _) in services.iter().filter(|(_, installed)| *installed) {
        unlock_service_dacl(e, svc, &waas_dir);
    }

    // Шаг 3: триггеры, FailureActions, тип запуска.
    let build = s.build;
    for svc in UPDATE_SERVICES {
        if e.key_exists(&service_key(svc)) {
            restore_trigger(e, svc, TRIGGER_BACKUP_KEY);
            restore_failure_actions(e, svc, &waas_dir);
            let backup = e.reg_str(START_BACKUP_KEY, svc);
            let parsed = backup.as_deref().and_then(|b| {
                let (a, d) = b.split_once(',')?;
                Some((a.parse::<u32>().ok()?, d.parse::<u32>().ok()? != 0))
            });
            let (start, delayed) = match parsed {
                Some((a, d)) if a != 4 => (a, d),
                _ => match svc {
                    "UsoSvc" => (2, true),
                    "uhssvc" => (2, false),
                    "BITS" | "DoSvc" if build >= 22000 => (3, false),
                    "BITS" | "DoSvc" => (2, true),
                    _ => (3, false),
                },
            };
            set_service_start_raw(e, svc, start, delayed)?;
            if parsed.is_some() {
                let _ = e.delete_reg(START_BACKUP_KEY, svc);
            }
        }
    }
    // Шаг 4: политики.
    for path in [WU, AU, STORE, AUTO_UPDATE, SEARCH, SEARCH_POL, DEV_META_POL] {
        if e.key_exists(path) || e.key_present(path) {
            let _ = e.remove_reg_deny(path);
        }
    }
    e.delete_key(AU)?;
    for name in ["DisableWindowsUpdateAccess", "SetDisableUXWUAccess", "SetDisablePauseUpdates", "WUServer", "WUStatusServer", "ExcludeWUDriversInQualityUpdate"] {
        let _ = e.delete_reg(WU, name);
    }
    let _ = e.delete_key_if_empty(WU);
    for name in ["AutoDownload", "DisableOSUpgrade"] {
        let _ = e.delete_reg(STORE, name);
    }
    for name in ["AUOptions", "IncludeRecommendedUpdates"] {
        let _ = e.delete_reg(AUTO_UPDATE, name);
    }
    if e.key_exists(SEARCH) {
        let _ = e.set_reg(SEARCH, "SearchOrderConfig", 1u32);
        let _ = e.delete_reg(SEARCH, "DontSearchWindowsUpdate");
        let _ = e.delete_reg(SEARCH, "DriverUpdateWizardWuSearchEnabled");
    }
    if e.key_exists(SEARCH_POL) {
        let _ = e.delete_reg(SEARCH_POL, "DriverUpdateWizardWuSearchEnabled");
        let _ = e.delete_reg(SEARCH_POL, "DontPromptForWindowsUpdate");
    }
    if e.key_exists(DEV_META_POL) {
        let _ = e.delete_reg(DEV_META_POL, "PreventDeviceMetadataFromNetwork");
    }

    // Шаг 5: задачи.
    for parent in [WAASMEDIC_TASK_CACHE, UPDATE_TASK_CACHE] {
        unlock_tree_key(e, parent);
    }
    let added = schedule_safe_mode_start(e, s);
    for task in UPDATE_TASKS {
        enable_task(e, task)?;
    }
    schedule_safe_mode_stop(e, &added);

    if s.safe_mode {
        e.log(Level::Info, "Безопасный режим: службы обновлений запустятся после обычной загрузки");
    } else {
        for svc in ["BITS", "wuauserv", "UsoSvc"] {
            if e.service(svc).is_some() {
                let _ = e.start_service(svc);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    #[test]
    fn enable_updates_restores_registry_acl_and_trigger_backup() {
        let mut sb = Sandbox::new();
        let e = &mut sb.e;
        e.set_reg(WU, "WUServer", "http://localhost").unwrap();
        let svc = r"HKLM\SYSTEM\CurrentControlSet\Services\wuauserv";
        e.set_reg(svc, "Start", 4).unwrap();
        let saved_sddl = "D:(A;;CCLCSWRPLORC;;;AU)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)";
        e.set_reg(SERVICE_SDDL_KEY, "wuauserv", saved_sddl).unwrap();
        e.fakes.insert("sddl:wuauserv".into(), "(D;;DCRPWPWDWO;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)".into());
        let export = "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\wuauserv\\TriggerInfo\\0]\r\n\"Data\"=hex:01,02\r\n";
        e.set_reg(TRIGGER_BACKUP_KEY, "wuauserv", export).unwrap();
        enable_updates(e, &Sys::sample()).unwrap();
        assert!(!e.value_exists(WU, "WUServer"));
        assert_eq!(e.reg_u32(svc, "Start"), Some(3));
        assert_eq!(e.reg(&format!(r"{svc}\TriggerInfo\0"), "Data"), Some(RegData::Binary(vec![1, 2])));
        assert_eq!(e.fakes.get("sddl:wuauserv").map(String::as_str), Some(saved_sddl));
        assert!(!e.value_exists(SERVICE_SDDL_KEY, "wuauserv"));
    }

    #[test]
    fn base64_round_trip() {
        for b in [vec![], vec![1u8], vec![1, 2, 3], (0u8..=255).collect::<Vec<_>>()] {
            let text = b64_encode(&b);
            assert_eq!(b64_decode(&text), Some(b));
        }
    }
}
