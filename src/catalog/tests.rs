use super::*;
use crate::engine::tests::{Sandbox, snapshot};
use std::collections::HashSet;

fn roots(e: &Engine) -> Vec<String> {
    ["HKLM", "HKCU"].iter().flat_map(|h| ["SOFTWARE", "SYSTEM", "Software", "System", "Control Panel"].iter().flat_map(move |k| snapshot(e, &format!(r"{h}\{k}")))).collect()
}

/// Компьютер, на котором доступны все твики: нужные разделы и чужие значения, которые нельзя потерять.
fn seeded() -> (Sandbox, Sys) {
    let mut sb = Sandbox::new();
    let seed: [(&str, &str, RegData); 11] = [
        (r"HKCU\System\GameConfigStore", "GameDVR_Enabled", 1.into()),
        (r"HKCU\System\GameConfigStore", "GameDVR_FSEBehaviorMode", 0.into()),
        (r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences", "DirectXUserGlobalSettings", "VRROptimizeEnable=0;".into()),
        (r"HKCU\Control Panel\Mouse", "MouseSpeed", "1".into()),
        (r"HKLM\SOFTWARE\Microsoft\FTH\State", r"C:\Games\cs2.exe", 1.into()),
        (r"HKLM\SYSTEM\CurrentControlSet\Services\BDESVC", "Start", 3.into()),
        (r"HKLM\SYSTEM\CurrentControlSet\Services\MMCSS", "Start", 2.into()),
        (r"HKLM\SYSTEM\CurrentControlSet\Services\mpssvc", "Start", 2.into()),
        (r"HKLM\SYSTEM\CurrentControlSet\Control\WMI\Autologger\Diagtrack-Listener", "Start", 1.into()),
        (r"HKLM\SYSTEM\CurrentControlSet\Control\WMI\Autologger\LwtNetLog", "Start", 1.into()),
        (r"HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Microsoft.SkyDrive.Desktop", "Enabled", 1.into()),
    ];
    for (k, n, v) in seed {
        sb.e.set_reg(k, n, v).unwrap();
    }
    network::seed_nics(&mut sb.e);
    let s = cs2::tests::with_steam(&sb);
    (sb, s)
}

fn variants(t: &Tweak) -> Vec<Option<&'static str>> {
    if !t.is_tweak() {
        return vec![];
    }
    if t.choices.is_empty() { vec![None] } else { t.choices.iter().map(|c| Some(c.key)).collect() }
}

#[test]
fn catalog_is_consistent() {
    let mut ids = HashSet::new();
    for t in all() {
        assert!(ids.insert(t.id), "повтор: {}", t.id);
        assert!(!t.title.is_empty() && !t.summary.is_empty() && !t.details.is_empty(), "{}: нет описания", t.id);
        assert!(t.summary.chars().count() <= 75, "{}: длинная строка списка", t.id);
        assert!(t.title.chars().count() <= 45, "{}: длинное название", t.id);
        assert!(t.choices.is_empty() || t.recommended().is_some(), "{}: нет рекомендации", t.id);
        assert!(t.default_choice.is_none_or(|k| t.choice(k).is_some()), "{}", t.id);
    }
}

/// Откат возвращает значение целиком, поэтому два твика на одно значение портили бы друг друга.
#[test]
fn one_value_belongs_to_one_tweak() {
    let (sb, s) = seeded();
    let mut owner = std::collections::HashMap::new();
    for t in all() {
        for v in variants(&t) {
            for x in t.all_entries(&sb.e, &s, v) {
                let key = format!(r"{}\{}", x.path, x.name).to_lowercase();
                let first = *owner.entry(key.clone()).or_insert(t.id);
                assert_eq!(first, t.id, "{key}");
            }
        }
    }
}

#[test]
fn every_variant_applies_and_reverts_exactly() {
    let mut checked = 0;
    for t in all() {
        for v in variants(&t) {
            let (mut sb, s) = seeded();
            let before = roots(&sb.e);
            let name = format!("{} {v:?}", t.id);
            apply(&t, v, &mut sb.e, &s).unwrap_or_else(|e| panic!("{name}: {e}"));
            let st = status(&t, &sb.e, &s);
            if v.is_some() && v == t.default_choice {
                assert_eq!(st.state, State::Default, "{name}");
            } else {
                assert_eq!(st.state, State::Applied, "{name}: {}", st.text);
            }
            assert_eq!(st.choice, v, "{name}");
            revert(&t, &mut sb.e, &s).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(roots(&sb.e), before, "{name}: реестр после отката отличается");
            checked += 1;
        }
    }
    assert!(checked >= 74, "проверено вариантов: {checked}");
}

/// Твик включали вручную или другой программой: исходных значений нет, возвращаем значения Windows.
#[test]
fn revert_without_backup_returns_windows_defaults() {
    for t in all() {
        let (mut sb, s) = seeded();
        if !t.is_tweak() || !t.can_revert(&sb.e) {
            continue;
        }
        for x in t.all_entries(&sb.e, &s, t.recommended()) {
            x.write(&mut sb.e, &x.value).unwrap();
        }
        revert(&t, &mut sb.e, &s).unwrap();
        assert_eq!(status(&t, &sb.e, &s).state, State::Default, "{}", t.id);
    }
}

/// Пункт убрали из каталога: его запись возвращается сама, записи пунктов каталога остаются.
#[test]
fn records_of_removed_items_are_restored() {
    let (mut sb, s) = seeded();
    let tweaks = all();
    apply(tweaks.iter().find(|t| t.id == "game.timer").unwrap(), None, &mut sb.e, &s).unwrap();
    sb.e.reboot_needed = false;
    let before = roots(&sb.e);
    // Запись осталась от версии, в каталоге которой пункт ещё был
    sb.e.begin("game.removed", "Убранный пункт");
    sb.e.set_reg(r"HKLM\SOFTWARE\KazumaRemoved\Key", "Value", 3).unwrap();
    sb.e.finish(None, true, true).unwrap();
    assert_ne!(roots(&sb.e), before);

    let out = removed::restore(&mut sb.e, &tweaks);
    assert_eq!(out, removed::Outcome { restored: vec!["Убранный пункт".into()], ..Default::default() });
    assert_eq!(roots(&sb.e), before, "значение и созданный раздел убраны");
    assert!(sb.e.record("game.removed").is_none() && sb.e.record("game.timer").is_some());
    assert!(sb.e.reboot_needed);
    assert_eq!(removed::restore(&mut sb.e, &tweaks), removed::Outcome::default(), "второй раз возвращать нечего");
}

/// Пункт менял что-то и своим кодом: ядро возвращает своё, а исходные значения остального видны в журнале.
#[test]
fn own_data_of_a_removed_item_goes_to_the_journal() {
    let mut sb = Sandbox::new();
    let journal = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let j = journal.clone();
    sb.e.set_sink(Some(Box::new(move |level, m| if level == Level::Warn { j.lock().unwrap().push(m.to_string()) })));
    sb.e.begin("game.removed", "Убранный пункт");
    sb.e.set_data("WasEnabled", true.into());
    sb.e.finish(None, true, true).unwrap();
    let out = removed::restore(&mut sb.e, &all());
    assert_eq!((out.restored, out.manual), (vec!["Убранный пункт".to_string()], vec!["Убранный пункт".to_string()]));
    assert!(sb.e.record("game.removed").is_none());
    assert!(journal.lock().unwrap().iter().any(|m| m.contains(r#"{"WasEnabled":true}"#)), "{:?}", journal.lock().unwrap());
}

/// Самовосстановление Центра обновления вернуло тип запуска, пока шла блокировка.
#[test]
fn services_returned_by_windows_are_disabled_again() {
    let mut sb = Sandbox::new();
    let e = &mut sb.e;
    let key = r"HKLM\SYSTEM\CurrentControlSet\Services\wuauserv";
    e.set_reg(key, "Start", 3).unwrap();
    e.begin("t", "Тест");
    assert_eq!(util::disable_again(e, &["wuauserv", "NoSuchService"]), 0);
    e.finish(None, true, true).unwrap();
    assert_eq!(e.reg_u32(key, "Start"), Some(4));
    assert_eq!(e.calls.iter().filter(|c| c.starts_with("EXEC net stop")).collect::<Vec<_>>(), ["EXEC net stop wuauserv /y"]);
    e.restore("t", |_, _| Ok(())).unwrap();
    assert_eq!(e.reg_u32(key, "Start"), Some(3));
}

#[test]
fn unavailable_tweaks_refuse_to_apply() {
    let mut sb = Sandbox::new();
    let s = Sys::default();
    for t in all().iter().filter(|t| !t.needs.is_empty()) {
        assert_eq!(status(t, &sb.e, &s).state, State::Unavailable, "{}", t.id);
        assert!(apply(t, t.recommended(), &mut sb.e, &s).is_err());
        assert!(sb.e.record(t.id).is_none());
    }
}

#[test]
#[ignore = "читает настоящую систему"]
fn shows_status_of_this_computer() {
    let e = Engine::new(crate::engine::Mode::ReadOnly, Engine::default_data_dir()).unwrap();
    let s = Sys::read(&e);
    let started = std::time::Instant::now();
    for t in all() {
        let st = status(&t, &e, &s);
        println!("{:<20} {:?} — {}", t.id, st.state, st.text);
    }
    println!("за {:?}", started.elapsed());
}

/// Драйвер Windows UCPD не даёт записать политику виджетов: её записывает служба групповой политики, откат
/// возвращает файл политики. Если служба политику не применила, пункт применяется без неё и называет пропуск.
#[test]
fn taskbar_works_when_windows_guards_the_widgets_policy() {
    const DSH: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Dsh";
    const GPUPDATE: &str = "gpupdate /target:computer /force";
    let t = all().into_iter().find(|t| t.id == "ui.taskbar").unwrap();
    let (mut sb, s) = seeded();
    let pol = sb.dir.join(r"GroupPolicy\Machine\Registry.pol");
    let named = |bytes: &[u8], name: &str| bytes.windows(name.len() * 2).any(|w| w == name.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
    let before = roots(&sb.e);
    sb.e.fakes.insert("ucpd".into(), String::new());
    let warnings = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let w = warnings.clone();
    sb.e.set_sink(Some(Box::new(move |level, m| if level == Level::Warn { w.lock().unwrap().push(m.to_string()) })));

    apply(&t, None, &mut sb.e, &s).unwrap();
    assert_eq!(sb.e.reg(DSH, "AllowNewsAndInterests"), Some(RegData::Dword(0)), "записала служба групповой политики");
    assert!(sb.e.calls.iter().any(|c| c.contains(GPUPDATE)));
    let written = std::fs::read(&pol).unwrap();
    assert!(named(&written, "AllowNewsAndInterests") && named(&written, "EnableFeeds"));
    assert_eq!(status(&t, &sb.e, &s).state, State::Applied);
    assert!(t.note.and_then(|f| f(&sb.e, &s)).is_none(), "виджеты выключены");
    assert!(warnings.lock().unwrap().is_empty(), "{:?}", warnings.lock().unwrap());
    revert(&t, &mut sb.e, &s).unwrap();
    assert!(sb.e.record(t.id).is_none());
    assert_eq!(roots(&sb.e), before);
    assert_eq!(std::fs::read(&pol).unwrap(), b"PReg\x01\x00\x00\x00", "файл политики вернулся");

    // Служба файл не читает (Windows «Домашняя»): пункт применяется без политики и называет пропуск
    sb.e.fakes.insert(format!("exit:{GPUPDATE}"), "1".into());
    apply(&t, None, &mut sb.e, &s).unwrap();
    assert!(warnings.lock().unwrap().iter().any(|m| m.contains("UCPD")), "{:?}", warnings.lock().unwrap());
    assert!(t.note.and_then(|f| f(&sb.e, &s)).is_some_and(|n| n.contains("Удаление приложений")));
    assert!(!named(&std::fs::read(&pol).unwrap(), "AllowNewsAndInterests"), "неприменённая политика не остаётся в файле");
    revert(&t, &mut sb.e, &s).unwrap();
    assert!(sb.e.record(t.id).is_none());
    assert_eq!(roots(&sb.e), before);

    // Политику записали, когда драйвер её ещё не охранял: повторная запись того же значения
    // не нужна, а удалять значение драйвер даёт
    sb.e.fakes.clear();
    apply(&t, None, &mut sb.e, &s).unwrap();
    sb.e.fakes.insert("ucpd".into(), String::new());
    let calls = sb.e.calls.len();
    apply(&t, None, &mut sb.e, &s).unwrap();
    assert!(!sb.e.calls[calls..].iter().any(|c| c.contains("gpupdate")), "{:?}", &sb.e.calls[calls..]);
    revert(&t, &mut sb.e, &s).unwrap();
    assert!(sb.e.record(t.id).is_none());
    assert_eq!(roots(&sb.e), before);
}
