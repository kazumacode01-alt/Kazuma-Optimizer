//! Блокировка Центра обновления, о которой нет записи в state.json (файл потерян или удалён): статус,
//! пояснение и возврат. Исходные значения для возврата лежат в разделе `WUBlocker`.

use super::*;
use crate::engine::RegPath;

const STORE: &str = r"HKLM\SOFTWARE\WUBlocker";

/// Карточки, в копиях которых могут быть значения, снимаемые вместе с блокировкой.
const OVERLAPS: [&str; 2] = ["net.background", "sec.drivers"];

/// Блокировка есть, а записи о ней нет. При записи приоритет у сохранённых исходных значений.
pub(super) fn found(e: &Engine) -> bool {
    if e.record(UPDATES).is_some() {
        return false;
    }
    let renamed = e.mode() != Mode::Test && crate::engine::system_root().join(r"System32\WaaSMedicSvc.dll.wublocker.bak").exists();
    renamed || e.key_exists(STORE) && e.reg_str(WU, "WUServer").as_deref() == Some("http://localhost")
}

/// Полная блокировка — режим, выбранный человеком, а не ошибка.
pub(super) fn status(e: &Engine) -> Status {
    if updates_blocked(e) {
        Status::new(State::Applied, "блокировка").with("block")
    } else {
        Status::new(State::Partial, "блокировка неполная")
    }
}

pub(super) fn note(e: &Engine) -> &'static str {
    if updates_blocked(e) {
        "Обновления отключены, но резервной копии нет. Другой режим и «Вернуть как было» снимут блокировку."
    } else {
        "Блокировка неполная, резервной копии нет. Применение и «Вернуть как было» сначала снимут её."
    }
}

/// Снимает блокировку. Возвращённое ей общий сброс значений Windows не трогает.
pub(super) fn restore(e: &mut Engine, s: &Sys) -> Res {
    keep_overlaps(e, s, |e| rollback::enable_updates(e, s))?;
    if found(e) || update_access_restricted(e) {
        return Err("После возврата сохраняется блокировка Центра обновления.".into());
    }
    // Копии использованы: от раздела остаются пустые папки
    e.delete_key_if_empty(STORE)
}

fn same_value(path: &str, name: &str, other_path: &str, other_name: &str) -> bool {
    let norm = |p: &str| RegPath::parse(p).map(|p| p.to_string().to_lowercase()).ok();
    name.eq_ignore_ascii_case(other_name) && norm(path).is_some() && norm(path) == norm(other_path)
}

/// Вместе с блокировкой снимаются и значения из копий других карточек: эти карточки применяли уже при
/// блокировке, и копия запомнила её значение. Блокировка снимается первой, потому что запирает разделы на
/// запись. Затем копия каждого изменённого значения заменяется состоянием без блокировки, а значение карточки
/// пишется заново, если до возврата оно действовало.
fn keep_overlaps(e: &mut Engine, s: &Sys, undo: impl FnOnce(&mut Engine) -> Res) -> Res {
    let mut before = vec![];
    for id in OVERLAPS {
        if let Some(r) = e.record(id) {
            for b in &r.registry {
                before.push((id, r.title.clone(), r.choice.clone(), b.path.clone(), b.name.clone(), e.reg(&b.path, &b.name)));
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
            e.log(Level::Info, format!("{title}: значение {path}\\{name} возвращено, исходным сохранено состояние без блокировки"));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    const POLICY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\WindowsStore";

    fn card(id: &str) -> Tweak {
        all().into_iter().find(|t| t.id == id).unwrap()
    }

    /// Блокировку поставила эта же программа, а state.json пропал.
    fn blocked_without_record(e: &mut Engine) {
        e.set_reg(STORE, "WaaSMedicImagePathBackup", r"%SystemRoot%\system32\svchost.exe -k wusvcs -p").unwrap();
        for x in block_entries() {
            x.write(e, &x.value).unwrap();
        }
        for name in UPDATE_SERVICES {
            e.set_reg(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}"), "Start", 4).unwrap();
        }
    }

    #[test]
    fn another_mode_and_revert_remove_the_block() {
        for next in [Some("manual"), Some("auto"), None] {
            let mut sb = Sandbox::new();
            let (e, s, t) = (&mut sb.e, Sys::sample(), card(UPDATES));
            blocked_without_record(e);
            match next {
                Some(mode) => apply(&t, next, e, &s).map(|()| assert_eq!(super::super::super::status(&t, e, &s).choice, Some(mode))),
                None => revert(&t, e, &s),
            }
            .unwrap();
            assert!(!found(e) && !e.value_exists(WU, "WUServer") && !update_access_restricted(e), "{next:?}");
            assert_eq!(e.record(UPDATES).is_some(), next.is_some());
        }
    }

    /// Карточку применили при блокировке, и копия запомнила значения блокировки. После её снятия выбор в
    /// карточке сохранён, а исходным для неё стало состояние без блокировки.
    #[test]
    fn overlapping_card_stays_applied_and_gets_windows_values_as_backup() {
        let mut sb = Sandbox::new();
        let (e, s, background) = (&mut sb.e, Sys::sample(), card("net.background"));
        blocked_without_record(e);
        for x in background.all_entries(e, &s, None) {
            x.write(e, &x.value).unwrap();
        }
        apply(&background, None, e, &s).unwrap();
        assert!(e.record(background.id).unwrap().registry.iter().all(|b| b.existed));

        revert(&card(UPDATES), e, &s).unwrap();
        assert_eq!(super::super::super::status(&background, e, &s).state, State::Applied);
        revert(&background, e, &s).unwrap();
        assert!(!e.value_exists(POLICY, "AutoDownload"), "значение блокировки не вернулось");
    }

    /// Снятие блокировки изменило чужое значение рядом: карточка его не трогает.
    #[test]
    fn values_changed_by_the_rollback_keep_the_card_applied() {
        let mut sb = Sandbox::new();
        let (e, s, background) = (&mut sb.e, Sys::sample(), card("net.background"));
        e.set_reg(POLICY, "AutoDownload", 2).unwrap();
        e.set_reg(POLICY, "Foreign", 5).unwrap();
        apply(&background, None, e, &s).unwrap();
        keep_overlaps(e, &s, |e| {
            e.delete_reg(POLICY, "AutoDownload")?;
            e.set_reg(POLICY, "Foreign", 6)
        })
        .unwrap();
        assert_eq!(super::super::super::status(&background, e, &s).state, State::Applied);
        revert(&background, e, &s).unwrap();
        assert!(!e.value_exists(POLICY, "AutoDownload"));
        assert_eq!(e.reg_u32(POLICY, "Foreign"), Some(6));
    }
}
