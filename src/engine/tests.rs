use super::system::StartType;
use super::*;
use serde_json::json;
use std::sync::atomic::{AtomicU32, Ordering};

const SVC: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\DiagTrack";

/// Ядро в режиме Test со своей папкой данных; всё удаляется в конце теста.
pub(crate) struct Sandbox {
    pub e: Engine,
    pub dir: PathBuf,
}

fn temp_dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    std::env::temp_dir().join(format!("kazuma-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
}

impl Sandbox {
    pub fn new() -> Self {
        let dir = temp_dir();
        Self { e: Engine::new(Mode::Test, &dir).unwrap(), dir }
    }

    /// Ядро для замены, когда настоящее отдают в другой поток.
    pub fn e_only(&self) -> Engine {
        Engine::new(Mode::Test, &self.dir).unwrap()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Снимок раздела: имена, типы и значения всего дерева.
pub(crate) fn snapshot(e: &Engine, path: &str) -> Vec<String> {
    let mut out: Vec<String> = e.value_names(path).iter().map(|n| format!(r"{path}\{n}={:?}", e.reg(path, n))).collect();
    for k in e.subkeys(path) {
        out.push(format!(r"{path}\{k}\"));
        out.extend(snapshot(e, &format!(r"{path}\{k}")));
    }
    out.sort();
    out
}

#[test]
fn apply_and_restore_return_the_registry_exactly() {
    let mut s = Sandbox::new();
    let e = &mut s.e;
    e.set_reg(r"HKLM:\SOFTWARE\A", "Old", 5).unwrap();
    e.set_reg(r"HKLM:\SOFTWARE\A", "List", RegData::MultiSz(vec!["x".into()])).unwrap();
    e.set_reg(r"HKLM:\SOFTWARE\Gone\Sub", "Deep", "text").unwrap();
    e.set_reg(r"HKLM:\SOFTWARE\Gone", "(Default)", "root").unwrap();
    let before = snapshot(e, r"HKLM\SOFTWARE");

    e.begin("t", "Тест");
    e.set_reg(r"HKLM:\SOFTWARE\A", "Old", 6).unwrap();
    e.set_reg(r"HKLM:\SOFTWARE\A", "Old", 7).unwrap();
    e.delete_reg(r"HKLM:\SOFTWARE\A", "List").unwrap();
    e.set_reg(r"HKLM:\SOFTWARE\New\Deeper", "X", 1).unwrap();
    e.delete_key(r"HKLM:\SOFTWARE\Gone").unwrap();
    e.finish(Some("a"), true, true).unwrap();
    assert_ne!(snapshot(e, r"HKLM\SOFTWARE"), before);

    // Второй вариант не должен подменить исходные значения
    e.begin("t", "Тест");
    e.set_reg(r"HKLM:\SOFTWARE\A", "Old", 8).unwrap();
    e.finish(Some("b"), true, true).unwrap();

    // Откат работает и после перезапуска: состояние читается с диска
    e.state = State::load(&e.data_dir.join("state.json"), false).unwrap().0;
    assert_eq!(e.record("t").unwrap().choice.as_deref(), Some("b"));
    e.restore("t", |_, _| Ok(())).unwrap();
    assert_eq!(snapshot(e, r"HKLM\SOFTWARE"), before);
    assert!(e.record("t").is_none());
}

#[test]
fn recreated_tree_cannot_replace_the_original_backup() {
    let mut sb = Sandbox::new();
    let e = &mut sb.e;
    let key = r"HKLM\SOFTWARE\Example\Tree";
    for value in [1, 2] {
        e.set_reg(key, "Item", value).unwrap();
        e.begin("test.tree", "Тест");
        e.delete_key(key).unwrap();
        e.finish(None, true, true).unwrap();
    }
    assert_eq!(e.record("test.tree").unwrap().deleted_keys.len(), 1);
    e.restore("test.tree", |_, _| Ok(())).unwrap();
    assert_eq!(e.reg_u32(key, "Item"), Some(1));
}

/// Значение уже исходное: откат не пишет, поэтому закрытый на запись раздел ему не мешает.
#[test]
fn restore_does_not_rewrite_values_that_are_already_original() {
    let mut s = Sandbox::new();
    let e = &mut s.e;
    let key = r"HKLM\SOFTWARE\Policies\Example";
    e.set_reg(key, "Same", 2).unwrap();
    e.begin("t", "Тест");
    e.set_reg(key, "Same", 2).unwrap();
    e.set_reg(key, "Changed", 1).unwrap();
    e.finish(None, true, true).unwrap();
    let writes = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let log = writes.clone();
    e.set_sink(Some(Box::new(move |level, m: &str| {
        if level == Level::Change {
            log.lock().unwrap().push(m.to_string());
        }
    })));
    e.restore("t", |_, _| Ok(())).unwrap();
    assert_eq!(*writes.lock().unwrap(), [format!(r"REG- {key}\Changed")]);
    assert!(e.record("t").is_none());
}

#[test]
fn forgotten_value_is_saved_again_by_the_next_change() {
    let mut s = Sandbox::new();
    let e = &mut s.e;
    let key = r"HKLM\SOFTWARE\Policies\Shared";
    e.set_reg(key, "V", 2).unwrap();
    e.begin("t", "Тест");
    e.set_reg(key, "V", 2).unwrap();
    e.finish(None, true, true).unwrap();
    // Другая программа вернула значение Windows, копия «2» больше не исходная
    e.delete_reg(key, "V").unwrap();
    e.forget_value("t", key, "V").unwrap();
    assert!(e.record("t").is_none(), "запись без копий удаляется");
    e.begin("t", "Тест");
    e.set_reg(key, "V", 2).unwrap();
    e.finish(None, true, true).unwrap();
    e.restore("t", |_, _| Ok(())).unwrap();
    assert!(!e.value_exists(key, "V"));
}

#[test]
fn failed_restore_keeps_the_record() {
    let mut s = Sandbox::new();
    let e = &mut s.e;
    e.begin("t", "Тест");
    e.set_reg(r"HKCU:\A", "V", 1).unwrap();
    e.finish(None, true, true).unwrap();
    assert!(e.restore("t", |_, _| Err("CS2 запущена".into())).unwrap_err().contains("CS2 запущена"));
    assert!(e.record("t").is_some());
    e.restore("t", |_, _| Ok(())).unwrap();
    assert!(e.record("t").is_none());
}

#[test]
fn services_tasks_and_bcd_are_restored() {
    let mut s = Sandbox::new();
    let e = &mut s.e;
    e.set_reg(SVC, "Start", 2).unwrap();
    e.set_reg(SVC, "DelayedAutostart", 1).unwrap();
    e.fakes.insert("task:\\Gone".into(), "absent".into());
    e.fakes.insert("bcdedit /enum {current}".into(), "hypervisorlaunchtype    Auto\r\n".into());

    e.begin("t", "Тест");
    e.set_service_start("DiagTrack", StartType::Disabled).unwrap();
    e.set_service_start("NoSuchService", StartType::Disabled).unwrap();
    e.set_task("\\Present", false).unwrap();
    e.set_task("\\Gone", false).unwrap();
    e.set_bcd("hypervisorlaunchtype", "off").unwrap();
    e.finish(None, true, true).unwrap();
    assert_eq!(e.service("DiagTrack").unwrap().start, 4);
    let r = e.record("t").unwrap();
    assert_eq!((r.services.len(), r.tasks.len(), r.registry.len()), (1, 1, 0));

    e.calls.clear();
    e.restore("t", |_, _| Ok(())).unwrap();
    let c = e.service("DiagTrack").unwrap();
    assert!(c.start == 2 && c.delayed);
    assert!(e.calls.contains(&"EXEC sc config DiagTrack start= delayed-auto".into()));
    assert!(e.calls.contains(&"EXEC schtasks /change /tn \\Present /enable".into()));
    assert!(e.calls.contains(&"EXEC bcdedit /set {current} hypervisorlaunchtype Auto".into()));
}

/// sc config при отключении стирает флаг отложенного запуска и у службы «Вручную». Откат возвращает его.
#[test]
fn delayed_flag_of_a_manual_service_is_restored() {
    let mut s = Sandbox::new();
    let e = &mut s.e;
    e.set_reg(SVC, "Start", 3).unwrap();
    e.set_reg(SVC, "DelayedAutostart", 1).unwrap();
    e.begin("t", "Тест");
    e.set_service_start("DiagTrack", StartType::Disabled).unwrap();
    e.finish(None, true, true).unwrap();
    e.set_reg(SVC, "DelayedAutostart", 0).unwrap();
    e.restore("t", |_, _| Ok(())).unwrap();
    assert_eq!((e.reg_u32(SVC, "Start"), e.reg_u32(SVC, "DelayedAutostart")), (Some(3), Some(1)));
    assert!(e.record("t").is_none());
}

/// Задачи оркестратора обновлений меняет только SYSTEM: schtasks администратора получает отказ.
#[test]
fn task_that_only_system_may_change_goes_through_a_temporary_system_task() {
    let mut s = Sandbox::new();
    let e = &mut s.e;
    let task = r"\Microsoft\Windows\UpdateOrchestrator\Schedule Scan";
    let runner = r"\KazumaOptimizer-SYSTEM";
    e.fakes.insert(format!("exit:schtasks /change /tn {task} /disable"), "1".into());
    e.begin("t", "Тест");
    e.set_task(task, false).unwrap();
    e.finish(None, true, true).unwrap();
    assert_eq!(e.task_enabled(task), Some(false));
    let create = format!("EXEC schtasks /create /tn {runner} /tr ");
    assert!(e.calls.iter().any(|c| c.starts_with(&create) && c.contains(&format!("/change /tn \"{task}\" /disable")) && c.ends_with("/ru SYSTEM /f")));
    assert!(e.calls.contains(&format!("EXEC schtasks /run /i /tn {runner}")));
    assert_eq!(e.calls.last().unwrap(), &format!("EXEC schtasks /delete /tn {runner} /f"));

    // Откат той же задачи тоже идёт через SYSTEM
    e.calls.clear();
    e.fakes.insert(format!("exit:schtasks /change /tn {task} /enable"), "1".into());
    e.restore("t", |_, _| Ok(())).unwrap();
    assert_eq!(e.task_enabled(task), Some(true));
    assert!(e.calls.contains(&format!("EXEC schtasks /run /i /tn {runner}")));

    // SYSTEM не запустился: ошибка, временная задача всё равно удаляется
    e.calls.clear();
    e.fakes.insert(format!("exit:schtasks /run /i /tn {runner}"), "1".into());
    assert!(e.set_task(task, false).is_err());
    assert_eq!(e.task_enabled(task), Some(true));
    assert_eq!(e.calls.last().unwrap(), &format!("EXEC schtasks /delete /tn {runner} /f"));
}

#[test]
fn hosts_block_keeps_foreign_lines() {
    let mut s = Sandbox::new();
    let e = &mut s.e;
    let original = "127.0.0.1 localhost\r\n# моя запись\r\n10.0.0.1 nas\r\n";
    std::fs::write(e.hosts_path(), format!("{original}0.0.0.0 a.example\r\n")).unwrap();
    e.set_hosts_block("telemetry", &["a.example", "b.example"]).unwrap();
    e.set_hosts_block("telemetry", &["a.example", "b.example"]).unwrap();
    assert!(e.has_hosts_block("telemetry"));
    assert_eq!(std::fs::read_to_string(e.hosts_path()).unwrap().matches("0.0.0.0 a.example").count(), 1);
    e.remove_hosts_block("telemetry", &["a.example", "b.example"]).unwrap();
    assert_eq!(std::fs::read_to_string(e.hosts_path()).unwrap(), original);

    // Кто-то удалил закрывающую метку: строки ниже блока не должны пропасть
    std::fs::write(e.hosts_path(), "# >>> KazumaOptimizer: telemetry\r\n0.0.0.0 a.example\r\n10.0.0.1 nas\r\n").unwrap();
    e.remove_hosts_block("telemetry", &["a.example"]).unwrap();
    assert_eq!(std::fs::read_to_string(e.hosts_path()).unwrap(), "10.0.0.1 nas\r\n");
}

/// У hosts стоит атрибут «только чтение»: блок всё равно пишется, атрибут возвращается.
#[test]
fn read_only_hosts_keeps_its_attribute() {
    let mut s = Sandbox::new();
    let e = &mut s.e;
    let path = e.hosts_path();
    std::fs::write(&path, "127.0.0.1 localhost\r\n").unwrap();
    super::files::set_read_only(&path, true).unwrap();
    e.set_hosts_block("drivers", &["a.example"]).unwrap();
    assert!(e.has_hosts_block("drivers"));
    assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
    e.remove_hosts_block("drivers", &["a.example"]).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "127.0.0.1 localhost\r\n");
    assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
    super::files::set_read_only(&path, false).unwrap();
}

#[test]
fn read_only_mode_never_writes() {
    let dir = temp_dir();
    let mut e = Engine::new(Mode::ReadOnly, &dir).unwrap();
    assert!(e.set_reg(r"HKCU:\Software\KazumaOptimizer.Test\ro", "X", 1).is_err());
    assert!(e.delete_key(r"HKCU:\Software\KazumaOptimizer.Test").is_err());
    assert!(e.exec("sc", &["config", "X", "start=", "auto"]).is_err());
    assert!(e.unlock_reg(r"HKLM\SOFTWARE\Test").is_err());
    assert!(e.action("что угодно", || Ok(())).is_err());
    assert!(e.set_flag("F", Some(json!(1))).is_err());
    assert!(e.set_hosts_block("x", &["y"]).is_err());
    assert!(e.write_file(&dir.join("f"), "x").is_err());
    assert!(e.query("powercfg", &["/setactive", "x"]).is_err());
    assert!(!dir.exists(), "предпросмотр не создаёт папку данных");
}

#[test]
fn written_file_is_backed_up_once() {
    let mut s = Sandbox::new();
    let f = s.dir.join("cs2_video.txt");
    std::fs::write(&f, "v1").unwrap();
    s.e.begin("game.x", "Тест");
    s.e.write_file(&f, "v2").unwrap();
    s.e.write_file(&f, "v3").unwrap();
    s.e.finish(None, true, true).unwrap();
    let files = &s.e.record("game.x").unwrap().files;
    assert_eq!(files.len(), 1);
    assert_eq!(std::fs::read_to_string(&files[0].backup).unwrap(), "v1");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "v3");
}

#[test]
fn acl_helpers_work_in_sandbox_and_fakes() {
    let mut s = Sandbox::new();
    let e = &mut s.e;
    let key = r"HKLM\SOFTWARE\Policies\Example";
    e.set_reg(key, "V", 1).unwrap();
    e.add_reg_deny(key, None).unwrap();
    assert!(e.reg_denied(key));
    let sddl = e.reg_sddl(key).unwrap();
    assert!(sddl.contains(";;;SY)") && sddl.contains(crate::engine::acl::TI_SID));
    e.unlock_reg(key).unwrap();
    assert!(!e.reg_denied(key));
    assert_eq!(e.reg_sddl(key).as_deref(), Some(crate::engine::acl::RESTORE_ALLOW_SDDL));

    e.fakes.insert("sddl:wuauserv".into(), "(D;;DCRPWPWDWO;;;SY)".into());
    assert!(e.service_dacl_locked("wuauserv"));
    e.set_service_sddl("wuauserv", "D:(A;;CCLCSWRPLORC;;;AU)").unwrap();
    assert!(!e.service_dacl_locked("wuauserv"));
    assert_eq!(e.service_sddl("wuauserv").as_deref(), Some("D:(A;;CCLCSWRPLORC;;;AU)"));

    e.grant_admin_path(Path::new(r"C:\Windows\System32\smartscreen.exe"), false).unwrap();
    e.rename_file(Path::new(r"C:\Windows\System32\smartscreen.exe"), Path::new(r"C:\Windows\System32\smartscreen.exee")).unwrap();
    assert!(e.calls.iter().any(|c| c == "RENAME C:\\Windows\\System32\\smartscreen.exe -> C:\\Windows\\System32\\smartscreen.exee"));
    e.set_task_file_enabled(r"\Microsoft\Windows\Test", true).unwrap();
    assert!(e.calls.iter().any(|c| c.starts_with("TASKFILE")));
}

/// Правило проекта: система меняется только через ядро.
#[test]
fn only_the_engine_touches_the_system() {
    const FORBIDDEN: [&str; 7] =
        ["Command::new", "RegKey::", "fs::write", "fs::remove", "fs::rename", "fs::copy", "ShellExecute"];
    fn walk(dir: &Path, bad: &mut Vec<String>) {
        for f in std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()) {
            if f.is_dir() {
                if f.file_name().unwrap() != "engine" {
                    walk(&f, bad);
                }
            } else if f.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&f).unwrap();
                // Тесты в конце файла могут готовить себе временные файлы
                let code = text.split("#[cfg(test)]").next().unwrap();
                bad.extend(FORBIDDEN.iter().filter(|w| code.contains(**w)).map(|w| format!("{}: {w}", f.display())));
            }
        }
    }
    let mut bad = vec![];
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut bad);
    assert!(bad.is_empty(), "изменения системы в обход ядра: {bad:#?}");
}

/// Проверка на живой системе, только чтение: `cargo test -- --ignored --nocapture`.
#[test]
#[ignore = "читает настоящую систему"]
fn reads_this_computer() {
    let dir = Engine::default_data_dir();
    let mut e = Engine::new(Mode::ReadOnly, &dir).unwrap();
    if let Ok(text) = std::fs::read_to_string(dir.join("state.json")) {
        let raw: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap();
        let expected = raw["Records"].as_object().map_or(0, |r| r.len());
        assert_eq!(e.records().count(), expected, "прочитаны не все записи state.json");
        let mut values = 0;
        for r in e.records() {
            for b in r.registry.iter().filter(|b| b.existed) {
                let kind = b.kind.as_deref().unwrap_or("?");
                assert!(RegData::from_json(kind, &b.value).is_some(), "{}: {kind} {:?}", b.id, b.value);
                values += 1;
            }
        }
        println!("записей в state.json: {expected}, исходных значений: {values}");
    } else {
        println!("state.json нет");
    }
    println!("параметров загрузчика: {}", e.bcd_values().len());
    for t in [r"\Microsoft\Windows\Defrag\ScheduledDefrag", r"\Microsoft\Windows\NoSuchTask"] {
        println!("{t}: {:?}", e.task_enabled(t));
    }
    println!("Schedule: {:?}", e.service("Schedule"));
}
