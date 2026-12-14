//! Настройки LLC, для которых нет резервной копии в state.json: статус и возврат.

use super::*;
use crate::engine::RegPath;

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

/// Карточки, в копиях которых могут быть значения, снимаемые возвратом настроек LLC.
const UPDATE_OVERLAPS: [&str; 2] = ["net.background", "sec.drivers"];
const DRIVER_OVERLAPS: [&str; 2] = ["net.background", "priv.ads"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Режим LLC действует полностью: все его политики и службы на месте.
    pub(super) fn complete(self, e: &Engine, s: &Sys) -> bool {
        match self {
            Self::Manual => e.reg_u32(AU, "NoAutoUpdate") == Some(1),
            Self::Updates => updates_blocked(e),
            Self::Drivers => drivers_blocked(e, s),
        }
    }

    /// Полная блокировка LLC — режим, выбранный человеком, а не ошибка.
    pub(super) fn status(self, e: &Engine, s: &Sys) -> Status {
        match (self, self.complete(e, s)) {
            (Self::Manual, true) => Status::new(State::Applied, "ручной режим LLC").with("manual"),
            (Self::Manual, false) => Status::new(State::Partial, "ручной режим LLC неполный"),
            (Self::Updates, true) => Status::new(State::Applied, "блокировка LLC").with("block"),
            (Self::Drivers, true) => Status::new(State::Applied, "блокировка LLC"),
            _ => Status::new(State::Partial, "блокировка LLC неполная"),
        }
    }

    pub(super) fn note(self, e: &Engine, s: &Sys) -> &'static str {
        match (self, self.complete(e, s)) {
            (Self::Manual, _) => "Ручной режим задан скриптом LLC. Другой режим и «Вернуть как было» уберут его политики, значения которых не менялись.",
            (Self::Updates, true) => "Обновления отключены скриптом LLC. Другой режим и «Вернуть как было» снимут блокировку скриптом LLC в отдельном окне.",
            (Self::Drivers, true) => "Автоустановка отключена скриптом LLC. «Вернуть как было» снимет блокировку скриптом LLC в отдельном окне.",
            _ => "Блокировка LLC неполная. Применение и «Вернуть как было» сначала снимут её скриптом LLC в отдельном окне.",
        }
    }
}

fn same_value(path: &str, name: &str, other_path: &str, other_name: &str) -> bool {
    let norm = |p: &str| RegPath::parse(p).map(|p| p.to_string().to_lowercase()).ok();
    name.eq_ignore_ascii_case(other_name) && norm(path).is_some() && norm(path) == norm(other_path)
}

/// Возврат настроек LLC снимает и значения из копий других карточек. Эти карточки применяли при
/// блокировке LLC, и копия запомнила значение LLC. Скрипт запускается первым: только он снимает запрет
/// записи с разделов LLC. Затем копия каждого изменённого значения заменяется состоянием без LLC, а
/// значение карточки пишется заново, если до возврата оно действовало.
fn keep_overlaps(e: &mut Engine, s: &Sys, ids: &[&str], undo: impl FnOnce(&mut Engine) -> Res) -> Res {
    let mut before = vec![];
    for id in ids {
        if let Some(r) = e.record(id) {
            for b in &r.registry {
                before.push((*id, r.title.clone(), r.choice.clone(), b.path.clone(), b.name.clone(), e.reg(&b.path, &b.name)));
            }
        }
    }
    let result = undo(e);
    let tweaks = all();
    // Ошибка на одном значении не мешает перенести остальные: возвращается первая
    let mut kept = Ok(());
    for (id, title, choice, path, name, was) in before {
        if e.reg(&path, &name) == was {
            continue;
        }
        let target = tweaks
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.all_entries(e, s, choice.as_deref()).into_iter().find(|x| same_value(&x.path, &x.name, &path, &name)))
            .filter(|x| x.value == was);
        let step = e.forget_value(id, &path, &name).and_then(|()| {
            let Some(x) = target else { return Ok(()) };
            e.log(Level::Info, format!("{title}: значение {path}\\{name} возвращено, исходным сохранено состояние без LLC"));
            e.begin(id, &title);
            let written = x.write(e, &x.value);
            e.finish(choice.as_deref(), written.is_ok(), true).and(written)
        });
        if kept.is_ok() {
            kept = step;
        }
    }
    result.and(kept)
}

/// Удаляем только совпавшие значения. Остальные политики и разделы оставляем.
fn restore_manual(e: &mut Engine) -> Res {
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
pub(super) fn restore(mode: Option<Legacy>, e: &mut Engine, s: &Sys) -> Res<bool> {
    let Some(mode) = mode else { return Ok(false) };
    match mode {
        Legacy::Manual => keep_overlaps(e, s, &UPDATE_OVERLAPS, restore_manual)?,
        Legacy::Updates => {
            keep_overlaps(e, s, &UPDATE_OVERLAPS, |e| e.run_llc(LlcAction::RestoreUpdates))?;
            if updates(e) == Some(Legacy::Updates) || update_access_restricted(e) {
                return Err("После возврата сохраняется блокировка Центра обновления.".into());
            }
            // Скрипт возвращает политики ручного режима LLC, если его флаг стоял до блокировки
            if updates(e) == Some(Legacy::Manual) {
                keep_overlaps(e, s, &UPDATE_OVERLAPS, restore_manual)?;
            }
        }
        Legacy::Drivers => {
            keep_overlaps(e, s, &DRIVER_OVERLAPS, |e| e.run_llc(LlcAction::RestoreDrivers))?;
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
        let st = status(&t, e, &s);
        assert_eq!((st.state, st.text.as_str(), st.choice), (State::Applied, "ручной режим LLC", Some("manual")));
        // Ручной режим уже действует: записывать нечего
        apply(&t, Some("manual"), e, &s).unwrap();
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
    fn another_mode_replaces_llc_manual_mode_without_a_script() {
        for next in ["block", "auto"] {
            let mut sb = Sandbox::new();
            let (e, s) = (&mut sb.e, Sys::sample());
            let t = manual(e);
            apply(&t, Some(next), e, &s).unwrap();
            assert_eq!(status(&t, e, &s).choice, Some(next));
            assert!(!e.value_exists(FLAGS, MANUAL));
            // Копия сделана после снятия ручного режима LLC: откат возвращает Windows без его политик
            revert(&t, e, &s).unwrap();
            for (path, name, _) in OWN.into_iter().chain(SHARED) {
                assert!(!e.value_exists(path, name), "{next}: {name}");
            }
            assert!(!e.calls.iter().any(|c| c.starts_with("SCRIPT")));
        }
    }

    #[test]
    fn overlapping_cards_stay_applied_and_get_windows_values_as_backup() {
        let mut sb = Sandbox::new();
        let (e, s) = (&mut sb.e, Sys::sample());
        let t = manual(e);
        let background = all().into_iter().find(|t| t.id == "net.background").unwrap();
        // Карточку применили при ручном режиме LLC: копия запомнила значения LLC
        apply(&background, None, e, &s).unwrap();
        assert!(e.record(background.id).unwrap().registry.iter().all(|b| b.existed));
        revert(&t, e, &s).unwrap();
        // Выбор в другой карточке сохранён, а исходным для неё стало состояние без LLC
        assert_eq!(status(&background, e, &s).state, State::Applied);
        let saved = &e.record(background.id).unwrap().registry;
        assert!(saved.len() == 2 && saved.iter().all(|b| !b.existed));
        revert(&background, e, &s).unwrap();
        for (path, name, _) in OWN.into_iter().chain(SHARED) {
            assert!(!e.value_exists(path, name), "{name}");
        }
        assert!(e.calls.is_empty());
    }

    /// Скрипт LLC снимает и значения карточек, применённых при блокировке: здесь его работу делает замыкание.
    #[test]
    fn values_changed_by_the_script_keep_the_card_applied() {
        let mut sb = Sandbox::new();
        let (e, s) = (&mut sb.e, Sys::sample());
        let ads = all().into_iter().find(|t| t.id == "priv.ads").unwrap();
        const CLOUD: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\CloudContent";
        e.set_reg(CLOUD, "DisableWindowsConsumerFeatures", 1).unwrap();
        e.set_reg(CLOUD, "Foreign", 5).unwrap();
        apply(&ads, ads.recommended(), e, &s).unwrap();
        keep_overlaps(e, &s, &DRIVER_OVERLAPS, |e| {
            e.delete_reg(CLOUD, "DisableWindowsConsumerFeatures")?;
            e.set_reg(CLOUD, "Foreign", 6)
        })
        .unwrap();
        assert_eq!(status(&ads, e, &s).state, State::Applied);
        revert(&ads, e, &s).unwrap();
        assert!(!e.value_exists(CLOUD, "DisableWindowsConsumerFeatures"));
        assert_eq!(e.reg_u32(CLOUD, "Foreign"), Some(6));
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
