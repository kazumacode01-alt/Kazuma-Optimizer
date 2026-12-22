//! Живая проверка: настройки по-настоящему применяются и возвращаются в режиме Live.
//!
//! Изменения — внутри виртуальной машины Hyper-V (`tests\vm\vm.ps1`). На ноутбуке владельца — после проверки
//! в машине, с `--this-computer` и явным списком пунктов.
//!
//! live each [пункт …]            каждый вариант: применить → статус → откат → сравнить систему с исходной
//! live apply <пункт[=вариант]> … применить и оставить
//! live revert <пункт> …          вернуть
//! live status [пункт …]          статусы пунктов, только чтение
//! live entries <пункт> …         записи рекомендованного варианта: цель, сейчас, по умолчанию; только чтение
//! live drs [профиль …]           параметры, заданные в профилях драйвера NVIDIA; только чтение
//! live explorer                  перезапуск Проводника тем же кодом, что и после настроек
//! live download <программа …>    загрузка в MyProgramsEXE рядом с live.exe (ID из списка загрузок)
//! live frames [секунд]           замер кадров запущенной CS2 (PresentMon из MyProgramsEXE рядом с live.exe)
//! live snapshot <файл>           реестр, службы, задачи, загрузчик и питание в текстовый файл, только чтение

use kazuma::catalog::{self, State, Tweak};
use kazuma::engine::{Engine, Level, Mode};
use kazuma::sys::{Probe, Sys, UpdatesProbe};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::{HKEY, RegKey};

type Map = BTreeMap<String, String>;

/// Виртуальная машина Hyper-V: компьютер разработчика сюда не попадает.
fn virtual_machine() -> bool {
    let bios = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS");
    let text = |name: &str| bios.as_ref().ok().and_then(|k| k.get_value::<String, _>(name).ok()).unwrap_or_default();
    text("SystemManufacturer") == "Microsoft Corporation" && text("SystemProductName") == "Virtual Machine"
}

fn output(program: &str, args: &[&str]) -> String {
    Command::new(program).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

// ----- Снимок системы в обход ядра программы -----

fn services(out: &mut Map) {
    let Ok(root) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SYSTEM\CurrentControlSet\Services") else { return };
    for name in root.enum_keys().flatten() {
        // Службы пользователя получают случайный хвост при каждом входе
        let Ok(k) = root.open_subkey(&name) else { continue };
        let Ok(start) = k.get_value::<u32, _>("Start") else { continue };
        let delayed = k.get_value::<u32, _>("DelayedAutostart").unwrap_or(0);
        let triggers = k.open_subkey("TriggerInfo").map_or(0, |t| t.enum_keys().count());
        // Права службы в реестре действуют после перезагрузки
        let mut rights = DefaultHasher::new();
        k.open_subkey("Security").and_then(|s| s.get_raw_value("Security")).map(|v| v.bytes.into_owned()).unwrap_or_default().hash(&mut rights);
        out.insert(format!("служба {name}"), format!("{start} отложенная={delayed} триггеров={triggers} права={:016x}", rights.finish()));
    }
}

fn tasks(dir: &Path, root: &Path, out: &mut Map) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if path.is_dir() {
            tasks(&path, root, out);
        } else if let Ok(raw) = std::fs::read(&path) {
            let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            let text = String::from_utf16_lossy(&units);
            // У триггеров свой <Enabled>: смотрим только <Settings>
            let settings = text.split("<Settings>").nth(1).unwrap_or_default();
            let settings = settings.split("</Settings>").next().unwrap_or_default();
            let state = if settings.contains("<Enabled>false</Enabled>") { "выключена" } else { "включена" };
            out.insert(format!("задача {}", path.strip_prefix(root).unwrap_or(&path).display()), state.into());
        }
    }
}

/// Быстрая часть: службы, задачи, загрузчик, питание, hosts.
fn quick() -> Map {
    let mut out = Map::new();
    services(&mut out);
    let root = Path::new(r"C:\Windows\System32\Tasks");
    tasks(root, root, &mut out);
    let numbered = |out: &mut Map, what: &str, text: String| {
        for (i, l) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            out.insert(format!("{what} {i:04}"), l.trim().into());
        }
    };
    numbered(&mut out, "загрузчик", output("bcdedit", &["/enum", "all"]));
    numbered(&mut out, "схемы", output("powercfg", &["/list"]));
    numbered(&mut out, "питание", output("powercfg", &["/qh"]));
    numbered(&mut out, "hosts", std::fs::read_to_string(r"C:\Windows\System32\drivers\etc\hosts").unwrap_or_default());
    steam_files(&mut out);
    out
}

/// Файлы настроек Steam и CS2, которые меняют пункты раздела «Игры»: построчно.
fn steam_files(out: &mut Map) {
    let steam = Path::new(r"C:\Program Files (x86)\Steam");
    let game = steam.join(r"steamapps\common\Counter-Strike Global Offensive\game\csgo\cfg\autoexec.cfg");
    let mut files = vec![game];
    for user in std::fs::read_dir(steam.join("userdata")).into_iter().flatten().flatten() {
        for file in [r"config\localconfig.vdf", r"7\remote\sharedconfig.vdf", r"730\local\cfg\cs2_machine_convars.vcfg", r"730\local\cfg\cs2_video.txt"] {
            files.push(user.path().join(file));
        }
    }
    for file in files {
        let name = file.strip_prefix(steam).unwrap_or(&file).display().to_string();
        match std::fs::read_to_string(&file) {
            Ok(text) => {
                for (i, l) in text.lines().enumerate() {
                    out.insert(format!("файл {name} {i:04}"), l.trim_end().into());
                }
            }
            Err(_) => {
                out.insert(format!("файл {name}"), "нет".into());
            }
        }
    }
}

fn registry(root: HKEY, name: &str, path: &str, out: &mut Map) {
    let Ok(k) = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ) else { return };
    out.insert(format!(r"{name}\{path}\"), String::new());
    for (value, data) in k.enum_values().flatten() {
        out.insert(format!(r"{name}\{path}\{value}"), format!("{:?}:{}", data.vtype, data.bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()));
    }
    for sub in k.enum_keys().flatten() {
        registry(root, name, &format!(r"{path}\{sub}"), out);
    }
}

fn full() -> Map {
    let mut out = quick();
    for path in ["SOFTWARE", r"SYSTEM\CurrentControlSet", r"SYSTEM\Setup"] {
        registry(HKEY_LOCAL_MACHINE, "HKLM", path, &mut out);
    }
    registry(HKEY_CURRENT_USER, "HKCU", "Software", &mut out);
    registry(HKEY_CURRENT_USER, "HKCU", "Control Panel", &mut out);
    registry(HKEY_CURRENT_USER, "HKCU", "System", &mut out);
    out
}

fn difference(before: &Map, after: &Map) -> Vec<String> {
    let mut out: Vec<String> = before.iter().filter(|(k, v)| after.get(*k) != Some(v)).map(|(k, v)| format!("{k}: было {v}, стало {}", after.get(k).map_or("— нет", String::as_str))).collect();
    out.extend(after.iter().filter(|(k, _)| !before.contains_key(*k)).map(|(k, v)| format!("{k}: не было, стало {v}")));
    out
}

// ----- Проверка -----

struct Live {
    e: Engine,
    s: Sys,
    tweaks: Vec<Tweak>,
    /// Предупреждения и ошибки журнала с последнего обращения.
    log: Arc<Mutex<Vec<String>>>,
}

impl Live {
    fn new(mode: Mode) -> Self {
        let mut e = Engine::new(mode, Engine::default_data_dir()).expect("ядро");
        let log = Arc::new(Mutex::new(vec![]));
        let sink = Arc::clone(&log);
        e.set_sink(Some(Box::new(move |level, text| {
            if matches!(level, Level::Warn | Level::Error) {
                sink.lock().unwrap().push(format!("{level:?}: {text}"));
            }
        })));
        let s = Sys::read(&e);
        let mut live = Self { e, s, tweaks: catalog::all(), log };
        live.probe();
        live
    }

    /// Как рабочий поток программы: после изменения сведения PowerShell читаются заново.
    fn probe(&mut self) {
        self.s = Sys::read(&self.e);
        self.s.probe = Probe::read(&self.e);
        if let (Some(p), Some(u)) = (&mut self.s.probe, UpdatesProbe::read(&self.e)) {
            u.merge_into(p);
        }
    }

    fn messages(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }

    fn find(&self, id: &str) -> usize {
        self.tweaks.iter().position(|t| t.id == id).unwrap_or_else(|| panic!("нет пункта {id}"))
    }

    fn status(&self, i: usize) -> catalog::Status {
        catalog::status(&self.tweaks[i], &self.e, &self.s)
    }

    fn apply(&mut self, i: usize, choice: Option<&str>) -> Result<(), String> {
        let r = catalog::apply(&self.tweaks[i], choice, &mut self.e, &self.s);
        self.probe();
        r
    }

    fn revert(&mut self, i: usize) -> Result<(), String> {
        let r = catalog::revert(&self.tweaks[i], &mut self.e, &self.s);
        self.probe();
        r
    }

    /// Один вариант: применение, повторное чтение, откат и сравнение. Возвращает замечания.
    fn check(&mut self, i: usize, choice: Option<&'static str>) -> Vec<String> {
        let mut bad = vec![];
        let (before, quick_before) = (self.status(i), quick());
        let entries = self.tweaks[i].all_entries(&self.e, &self.s, choice);
        let values = |e: &Engine| entries.iter().map(|x| (format!(r"{}\{}", x.path, x.name), e.reg(&x.path, &x.name))).collect::<Vec<_>>();
        let was = values(&self.e);
        self.messages();

        if let Err(why) = self.apply(i, choice) {
            bad.push(format!("применение: {why}"));
        }
        bad.extend(self.messages().into_iter().map(|m| format!("применение, журнал: {m}")));
        let is_default = choice.is_some() && choice == self.tweaks[i].default_choice;
        let now = self.status(i);
        let right = if is_default { now.state == State::Default } else { now.state == State::Applied && (choice.is_none() || now.choice.is_none() || now.choice == choice) };
        if !right {
            bad.push(format!("статус после применения: {:?} «{}» {:?}", now.state, now.text, now.choice));
        }
        for x in entries.iter().filter(|x| !x.is_set(&self.e)) {
            bad.push(format!(r"не записано: {}\{}", x.path, x.name));
        }

        if let Err(why) = self.revert(i) {
            bad.push(format!("откат: {why}"));
        }
        bad.extend(self.messages().into_iter().map(|m| format!("откат, журнал: {m}")));
        let after = self.status(i);
        if (after.state, &after.text) != (before.state, &before.text) {
            bad.push(format!("статус после отката: «{}», до применения был «{}»", after.text, before.text));
        }
        for ((key, old), (_, new)) in was.iter().zip(values(&self.e)).filter(|((_, a), (_, b))| a != b) {
            bad.push(format!("реестр после отката: {key}: было {old:?}, стало {new:?}"));
        }
        bad.extend(difference(&quick_before, &quick()).into_iter().map(|d| format!("после отката: {d}")));
        if self.e.record(self.tweaks[i].id).is_some() {
            bad.push("запись отката осталась".into());
        }
        bad
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let here = args.iter().any(|a| a == "--this-computer");
    let args: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--this-computer").collect();
    let Some((command, rest)) = args.split_first() else { return eprintln!("укажите команду: each, apply, revert, status, entries, drs, frames, snapshot") };
    let reads = matches!(*command, "status" | "snapshot" | "entries" | "drs" | "frames");
    let listed = *command != "explorer";
    if !reads && !virtual_machine() && (!here || (listed && rest.is_empty())) {
        eprintln!("Это не тестовая виртуальная машина: настройки не применяются.");
        std::process::exit(2);
    }
    if *command == "snapshot" {
        let map = full();
        let text: String = map.iter().map(|(k, v)| format!("{k}\t{v}\n")).collect();
        std::fs::write(rest[0], text).expect("файл снимка");
        return println!("строк: {}", map.len());
    }

    let mut live = Live::new(if reads { Mode::ReadOnly } else { Mode::Live });
    let mut failed = 0;
    match *command {
        "status" => {
            for i in 0..live.tweaks.len() {
                let st = live.status(i);
                let t = &live.tweaks[i];
                if t.is_tweak() && (rest.is_empty() || rest.contains(&t.id)) {
                    let note = t.note.and_then(|f| f(&live.e, &live.s)).map(|n| format!(" | {n}")).unwrap_or_default();
                    println!("{:<22} {:?} «{}» {}{note}", t.id, st.state, st.text, st.choice.unwrap_or_default());
                }
            }
        }
        // Записи рекомендованного варианта: что сейчас в системе и что совпадает с целью
        "entries" => {
            for id in rest {
                let i = live.find(id);
                let t = &live.tweaks[i];
                let choice = t.recommended_for(&live.s);
                println!("{id} {}", choice.unwrap_or_default());
                for x in t.all_entries(&live.e, &live.s, choice) {
                    let mark = if x.is_set(&live.e) { "СОВПАЛО" } else { "      " };
                    println!("  {mark} {}\\{} = {:?} | сейчас {:?} | по умолчанию {:?}", x.path, x.name, x.value, live.e.reg(&x.path, &x.name), x.default);
                }
            }
        }
        "download" => {
            for id in rest {
                let Some(app) = kazuma::tools::downloads::APPS.iter().find(|a| a.id == *id) else {
                    failed += 1;
                    println!("НЕТ {id}");
                    continue;
                };
                let started = Instant::now();
                let result = kazuma::tools::downloads::fetch(&mut live.e, app, &|_, _| {});
                let size = std::fs::metadata(kazuma::catalog::apps_dir(&live.e).join(app.file)).map(|m| m.len()).unwrap_or(0);
                println!("{id}: {result:?}, {size} байт за {:?}", started.elapsed());
                failed += usize::from(result.is_err());
            }
        }
        "explorer" => {
            let started = Instant::now();
            println!("{:?} за {:?}", live.e.restart_explorer(), started.elapsed());
        }
        // Параметры, заданные в профилях драйвера NVIDIA: для сравнения до и после проверки на компьютере
        "drs" => {
            let names: Vec<&str> = if rest.is_empty() { vec!["Base Profile", "Counter-strike 2", "Valve Steam WebHelper"] } else { rest.to_vec() };
            let Some(now) = live.e.nvidia_profiles(&names) else { return println!("драйвера NVIDIA нет") };
            for ((profile, id), value) in &now.values {
                println!("{profile}\t0x{id:08X}\t{value:?}");
            }
        }
        "frames" => {
            let seconds = rest.first().and_then(|s| s.parse().ok()).unwrap_or(10);
            match kazuma::tools::frames::measure(&live.e, vec![], seconds) {
                Ok(list) => println!("{:#?}\nвсего замеров: {}", list.last().expect("замер"), list.len()),
                Err(why) => {
                    failed += 1;
                    println!("ОШИБКА {why}");
                }
            }
        }
        "each" => {
            let mut total = 0;
            for i in 0..live.tweaks.len() {
                let t = &live.tweaks[i];
                if !t.is_tweak() || !rest.is_empty() && !rest.contains(&t.id) {
                    continue;
                }
                if let Some(why) = t.unavailable(&live.s) {
                    println!("ПРОПУСК {} — {why}", t.id);
                    continue;
                }
                // Откат вернул бы состояние до прежнего применения, и сравнивать было бы не с чем
                if live.e.record(t.id).is_some() {
                    println!("ПРОПУСК {} — уже применён этой программой: сначала revert, затем each", t.id);
                    continue;
                }
                let choices: Vec<Option<&'static str>> = if t.choices.is_empty() { vec![None] } else { t.choices.iter().filter(|c| c.available(&live.s)).map(|c| Some(c.key)).collect() };
                let id = t.id;
                // Пункт, который этот компьютер не поддерживает (нет физической сетевой карты, Wi-Fi)
                if let Some(i) = Some(i).filter(|i| live.status(*i).state == State::Unavailable) {
                    println!("ПРОПУСК {id} — {}", live.status(i).text);
                    continue;
                }
                for choice in choices {
                    let started = Instant::now();
                    let bad = live.check(i, choice);
                    total += 1;
                    failed += usize::from(!bad.is_empty());
                    println!("{} {id} {} {:.1} с", if bad.is_empty() { "ХОРОШО" } else { "ОШИБКА" }, choice.unwrap_or("—"), started.elapsed().as_secs_f32());
                    bad.iter().take(25).for_each(|b| println!("    {b}"));
                    if bad.len() > 25 {
                        println!("    … ещё {}", bad.len() - 25);
                    }
                }
            }
            println!("ИТОГО вариантов {total}, с замечаниями {failed}");
        }
        "apply" | "revert" => {
            for item in rest {
                let (id, choice) = item.split_once('=').map_or((*item, None), |(a, b)| (a, Some(b)));
                let i = live.find(id);
                let choice = choice.or_else(|| live.tweaks[i].recommended_for(&live.s)).map(str::to_string);
                let r = if *command == "apply" { live.apply(i, choice.as_deref()) } else { live.revert(i) };
                let st = live.status(i);
                failed += usize::from(r.is_err());
                println!("{id} {}: {r:?} → {:?} «{}»", choice.unwrap_or_default(), st.state, st.text);
                live.messages().iter().for_each(|m| println!("    {m}"));
            }
        }
        other => panic!("неизвестная команда {other}"),
    }
    if failed > 0 {
        std::process::exit(1);
    }
}
