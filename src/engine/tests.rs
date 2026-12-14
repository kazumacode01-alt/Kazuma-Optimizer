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
    e.state = State::load(&e.data_dir.join("state.json"), false);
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

#[test]
fn read_only_mode_never_writes() {
    let dir = temp_dir();
    let mut e = Engine::new(Mode::ReadOnly, &dir).unwrap();
    assert!(e.set_reg(r"HKCU:\Software\KazumaOptimizer.Test\ro", "X", 1).is_err());
    assert!(e.delete_key(r"HKCU:\Software\KazumaOptimizer.Test").is_err());
    assert!(e.exec("sc", &["config", "X", "start=", "auto"]).is_err());
    assert!(e.run_llc(LlcAction::RestoreUpdates).is_err());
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
