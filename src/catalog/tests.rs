use super::*;
use crate::engine::tests::{Sandbox, snapshot};
use crate::sys::GPU_CLASS;
use std::collections::HashSet;

fn roots(e: &Engine) -> Vec<String> {
    ["HKLM", "HKCU"].iter().flat_map(|h| ["SOFTWARE", "SYSTEM", "Software", "System", "Control Panel"].iter().flat_map(move |k| snapshot(e, &format!(r"{h}\{k}")))).collect()
}

/// Компьютер, на котором доступны все твики: нужные разделы и чужие значения, которые нельзя потерять.
fn seeded() -> (Sandbox, Sys) {
    let mut sb = Sandbox::new();
    let gpu = format!(r"{GPU_CLASS}\0000");
    let seed: [(&str, &str, RegData); 13] = [
        (&gpu, "MatchingDeviceId", r"pci\ven_10de&dev_1f15".into()),
        (r"HKCU\System\GameConfigStore", "GameDVR_Enabled", 1.into()),
        (r"HKCU\System\GameConfigStore", "GameDVR_FSEBehaviorMode", 0.into()),
        (r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences", "DirectXUserGlobalSettings", "VRROptimizeEnable=0;".into()),
        (r"HKCU\Control Panel\Mouse", "MouseSpeed", "1".into()),
        (r"HKLM\SOFTWARE\Microsoft\FTH\State", r"C:\Games\cs2.exe", 1.into()),
        (r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\cs2.exe", "Foreign", 7.into()),
        (r"HKLM\SYSTEM\CurrentControlSet\Control\PriorityControl", "Win32PrioritySeparation", 2.into()),
        (r"HKLM\SYSTEM\CurrentControlSet\Services\BDESVC", "Start", 3.into()),
        (r"HKLM\SYSTEM\CurrentControlSet\Services\MMCSS", "Start", 2.into()),
        (r"HKLM\SYSTEM\CurrentControlSet\Control\WMI\Autologger\Diagtrack-Listener", "Start", 1.into()),
        (r"HKLM\SYSTEM\CurrentControlSet\Control\WMI\Autologger\LwtNetLog", "Start", 1.into()),
        (r"HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Microsoft.SkyDrive.Desktop", "Enabled", 1.into()),
    ];
    for (k, n, v) in seed {
        sb.e.set_reg(k, n, v).unwrap();
    }
    network::seed_nics(&mut sb.e);
    game::tests::with_nvidia_profiles(&sb);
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
    assert!(checked >= 80, "проверено вариантов: {checked}");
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
