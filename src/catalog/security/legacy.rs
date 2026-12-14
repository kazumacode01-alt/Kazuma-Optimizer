//! Возврат настроек LLC, для которых нет резервной копии в state.json.

use super::*;

const FLAGS: &str = r"HKLM\SOFTWARE\WUBlocker";
const MANUAL: &str = "ManualUpdateMode";
const DRIVER_LOCK: &str = "DriverUpdatesLocked";
const SEARCH: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DriverSearching";

// ManualModeValues из WindowsUpdate.ps1. Последние пять параметров общие с DriverUpdates.
const OWN: [(&str, &str, u32); 3] = [
    (AU, "NoAutoUpdate", 1),
    (WU, "SetAllowOptionalContent", 0),
    (r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", "DODownloadMode", 0),
];
const SHARED: [(&str, &str, u32); 5] = [
    (WU, "ExcludeWUDriversInQualityUpdate", 1),
    (SEARCH, "SearchOrderConfig", 0),
    (SEARCH, "DontSearchWindowsUpdate", 1),
    (r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Device Metadata", "PreventDeviceMetadataFromNetwork", 1),
    (r"HKLM\SOFTWARE\Policies\Microsoft\WindowsStore", "AutoDownload", 2),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Legacy {
    Manual,
    Updates,
    Drivers,
}

pub(super) fn updates(e: &Engine) -> Option<Legacy> {
    // При совпадении адреса сервера приоритет у сохранённых исходных значений.
    if e.record(UPDATES).is_some() {
        return None;
    }
    let renamed = e.mode() != Mode::Test && crate::engine::system_root().join(r"System32\WaaSMedicSvc.dll.wublocker.bak").exists();
    let redirected = e.key_exists(FLAGS) && e.reg_str(WU, "WUServer").as_deref() == Some("http://localhost");
    // Флаг ручного режима мог быть отложен до снятия полной блокировки.
    if renamed || redirected {
        Some(Legacy::Updates)
    } else if e.reg(FLAGS, MANUAL) == Some(RegData::Dword(1)) {
        Some(Legacy::Manual)
    } else {
        None
    }
}

pub(super) fn drivers(e: &Engine) -> Option<Legacy> {
    (e.reg(FLAGS, DRIVER_LOCK) == Some(RegData::Dword(1))).then_some(Legacy::Drivers)
}

impl Legacy {
    pub(super) fn status(self) -> Status {
        Status::new(State::Partial, if self == Self::Manual { "ручной режим LLC" } else { "блокировка LLC" })
    }

    pub(super) fn note(self) -> &'static str {
        match self {
            Self::Manual => "«Вернуть как было» уберёт политики ручного режима LLC, значения которых не менялись.",
            _ => "Для снятия блокировки нажмите «Вернуть как было». Скрипт LLC откроется в отдельном окне.",
        }
    }
}

pub(super) fn check(mode: Option<Legacy>) -> Res {
    mode.map_or(Ok(()), |m| Err(m.note().into()))
}

/// Восстановление другой карточки не должно возвращать уже снятую политику.
fn check_conflicts(e: &Engine, ids: &[&str]) -> Res {
    if let Some(record) = ids.iter().find_map(|id| e.record(id)) {
        return Err(format!("Настройки LLC пересекаются с пунктом «{}». Сначала верните его исходные значения.", record.title));
    }
    Ok(())
}

/// Удаляем только совпавшие значения. Остальные политики и разделы оставляем.
fn restore_manual(e: &mut Engine) -> Res {
    check_conflicts(e, &["net.background", "sec.drivers"])?;
    let shared: &[_] = if drivers(e).is_some() { &[] } else { &SHARED };
    // Флаг удаляется последним, чтобы после ошибки можно было повторить возврат.
    let entries = OWN.iter().chain(shared).copied().chain([(FLAGS, MANUAL, 1)]);
    for (path, name, value) in entries.clone() {
        if e.key_present(path) && !e.key_exists(path)
            || e.reg(path, name) == Some(RegData::Dword(value)) && !e.key_writable(path)
        {
            return Err(format!("Не удалось снять ручной режим LLC. Нет доступа к {path}."));
        }
    }
    for (path, name, value) in entries {
        if e.reg(path, name) == Some(RegData::Dword(value)) {
            e.delete_reg(path, name)?;
        }
    }
    Ok(())
}

/// true — возврат закончен, общий сброс значений Windows поверх него не нужен.
pub(super) fn restore(mode: Option<Legacy>, e: &mut Engine) -> Res<bool> {
    let Some(mode) = mode else { return Ok(false) };
    match mode {
        Legacy::Manual => restore_manual(e)?,
        Legacy::Updates => {
            check_conflicts(e, &["net.background", "sec.drivers"])?;
            e.run_llc(LlcAction::RestoreUpdates)?;
            if updates(e) == Some(Legacy::Updates) || update_access_restricted(e) {
                return Err("После возврата сохраняется блокировка Центра обновления.".into());
            }
        }
        Legacy::Drivers => {
            check_conflicts(e, &["net.background", "priv.ads"])?;
            e.run_llc(LlcAction::RestoreDrivers)?;
            if drivers(e).is_some() || DRIVER_SERVICES.iter().any(|name| e.service(name).is_some_and(|cfg| cfg.start == 4)) {
                return Err("После возврата сохраняется блокировка автоустановки драйверов.".into());
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::{Sandbox, snapshot};

    fn manual(e: &mut Engine) -> Tweak {
        for (path, name, value) in OWN.into_iter().chain(SHARED) {
            e.set_reg(path, name, value).unwrap();
        }
        e.set_reg(FLAGS, MANUAL, 1).unwrap();
        tweaks().into_iter().find(|t| t.id == UPDATES).unwrap()
    }

    #[test]
    fn manual_mode_returns_only_unchanged_policies_without_a_script() {
        let mut sb = Sandbox::new();
        let (e, s) = (&mut sb.e, Sys::sample());
        let t = manual(e);
        e.set_reg(WU, "WUServer", "https://updates.example").unwrap();
        e.set_reg(AU, "AUOptions", 4).unwrap();
        e.set_reg(SEARCH, "SearchOrderConfig", 1).unwrap();
        e.set_reg(SEARCH, "DontSearchWindowsUpdate", "1").unwrap();
        let before = snapshot(e, r"HKLM\SOFTWARE");
        assert_eq!(status(&t, e, &s).text, "ручной режим LLC");
        for choice in ["manual", "auto", "block"] {
            assert!(apply(&t, Some(choice), e, &s).is_err());
        }
        assert!(e.record(UPDATES).is_none());
        assert_eq!(snapshot(e, r"HKLM\SOFTWARE"), before);
        revert(&t, e, &s).unwrap();
        assert!(!e.value_exists(FLAGS, MANUAL));
        for (path, name, _) in OWN.into_iter().chain(SHARED).filter(|(p, _, _)| *p != SEARCH) {
            assert!(!e.value_exists(path, name), "{name}");
        }
        assert_eq!(e.reg_u32(SEARCH, "SearchOrderConfig"), Some(1));
        assert_eq!(e.reg_str(SEARCH, "DontSearchWindowsUpdate").as_deref(), Some("1"));
        assert_eq!(e.reg_str(WU, "WUServer").as_deref(), Some("https://updates.example"));
        assert_eq!(e.reg_u32(AU, "AUOptions"), Some(4));
        assert_eq!(status(&t, e, &s).choice, Some("auto"));
        assert!(e.calls.is_empty());
    }

    #[test]
    fn manual_mode_keeps_the_five_shared_driver_policies() {
        let mut sb = Sandbox::new();
        let e = &mut sb.e;
        let t = manual(e);
        e.set_reg(FLAGS, DRIVER_LOCK, 1).unwrap();
        e.delete_reg(AU, "NoAutoUpdate").unwrap(); // повтор после частичного возврата
        revert(&t, e, &Sys::sample()).unwrap();
        for (path, name, _) in OWN {
            assert!(!e.value_exists(path, name));
        }
        for (path, name, value) in SHARED {
            assert_eq!(e.reg_u32(path, name), Some(value));
        }
        assert!(drivers(e).is_some());
        assert!(updates(e).is_none());
        assert!(e.calls.is_empty());
    }

    #[test]
    fn newer_backups_take_priority_over_legacy_cleanup() {
        let mut sb = Sandbox::new();
        let (e, s) = (&mut sb.e, Sys::sample());
        let t = manual(e);
        let background = all().into_iter().find(|t| t.id == "net.background").unwrap();
        apply(&background, None, e, &s).unwrap();
        let before = snapshot(e, r"HKLM\SOFTWARE");
        assert!(revert(&t, e, &s).unwrap_err().contains(background.title));
        assert_eq!(snapshot(e, r"HKLM\SOFTWARE"), before);
        revert(&background, e, &s).unwrap();
        revert(&t, e, &s).unwrap();
        for (path, name, _) in OWN.into_iter().chain(SHARED) {
            assert!(!e.value_exists(path, name));
        }
        assert!(e.calls.is_empty());
    }

    #[test]
    fn full_lock_precedes_pending_manual_mode_and_propagates_script_failure() {
        let mut sb = Sandbox::new();
        let e = &mut sb.e;
        let t = manual(e);
        e.set_reg(WU, "WUServer", "http://localhost").unwrap();
        let before = snapshot(e, r"HKLM\SOFTWARE");
        let call = "SCRIPT WindowsUpdate.ps1 -Action Enable";
        e.fakes.insert(call.into(), "37".into());
        let error = revert(&t, e, &Sys::sample()).unwrap_err();
        assert!(error.contains("37"), "{error}");
        assert_eq!(e.calls, [call]);
        assert_eq!(snapshot(e, r"HKLM\SOFTWARE"), before);
    }
}
