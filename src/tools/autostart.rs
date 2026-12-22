//! Автозагрузка программ: какие записи появились после последнего просмотра в Autoruns. Только чтение.

use crate::engine::{Engine, Mode, RegData, Res};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Флаг state.json: когда открывали Autoruns и какие записи тогда были.
const FLAG: &str = "Autostart";

const CURRENT: &str = r"Microsoft\Windows\CurrentVersion";
const USER: &str = r"HKCU\Software";
const MACHINE: &str = r"HKLM\SOFTWARE";

/// Разделы Run: ветка, раздел и список, в котором «Диспетчер задач» отключает записи.
const RUN_KEYS: [(&str, &str, &str); 3] = [(USER, "", "Run"), (MACHINE, "", "Run"), (MACHINE, r"WOW6432Node\", "Run32")];
/// Папки «Автозагрузка» пользователя и общая: ветка и переменная среды.
const FOLDERS: [(&str, &str); 2] = [(USER, "APPDATA"), (MACHINE, "ProgramData")];

/// Запись отключена в «Диспетчере задач»: первый байт её отметки нечётный.
fn switched_off(e: &Engine, root: &str, list: &str, name: &str) -> bool {
    let mark = e.reg(&format!(r"{root}\{CURRENT}\Explorer\StartupApproved\{list}"), name);
    matches!(mark, Some(RegData::Binary(b)) if b.first().is_some_and(|x| x & 1 == 1))
}

/// Имена программ, которые запускаются при входе в Windows.
pub fn entries(e: &Engine) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (root, node, list) in RUN_KEYS {
        let names = e.value_names(&format!(r"{root}\{node}{CURRENT}\Run"));
        out.extend(names.into_iter().filter(|n| !n.is_empty() && !switched_off(e, root, list, n)));
    }
    if e.mode() != Mode::Test {
        for (root, dir) in FOLDERS {
            let dir = std::env::var_os(dir).map(|d| PathBuf::from(d).join(r"Microsoft\Windows\Start Menu\Programs\Startup"));
            let files = dir.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten();
            let names = files.filter_map(|f| f.file_name().into_string().ok()).filter(|n| !n.eq_ignore_ascii_case("desktop.ini"));
            out.extend(names.filter(|n| !switched_off(e, root, "StartupFolder", n)).map(|n| n.trim_end_matches(".lnk").to_string()));
        }
    }
    out
}

/// Просмотр в Autoruns: текущие записи больше не считаются новыми.
pub fn remember(e: &mut Engine) -> Res {
    let seen: Vec<String> = entries(e).into_iter().collect();
    e.set_flag(FLAG, Some(json!({ "At": crate::engine::system::local_time(), "Seen": seen })))
}

/// Дата последнего просмотра и записи, которые появились после него. `None` — просмотра ещё не было.
fn since_last_look(e: &Engine) -> Option<(String, Vec<String>)> {
    let flag = e.flag(FLAG)?;
    let at = flag.get("At")?.as_str()?;
    let seen: BTreeSet<&str> = flag.get("Seen").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let mut d = at.get(..10)?.split('-');
    let (y, m, day) = (d.next()?, d.next()?, d.next()?);
    Some((format!("{day}.{m}.{y}"), entries(e).into_iter().filter(|n| !seen.contains(n.as_str())).collect()))
}

/// Короткий статус: «новых записей: 2», «проверена 20.12.2026».
pub fn summary(e: &Engine) -> String {
    match since_last_look(e) {
        None => "ещё не проверялась".into(),
        Some((_, new)) if !new.is_empty() => format!("новых записей: {}", new.len()),
        Some((date, _)) => format!("проверена {date}"),
    }
}

/// Пояснение под статусом: новые записи или сколько программ запускается сейчас.
pub fn note(e: &Engine) -> String {
    match since_last_look(e) {
        Some((date, new)) if !new.is_empty() => {
            let more = if new.len() > 3 { format!(" и ещё {}", new.len() - 3) } else { String::new() };
            format!("После просмотра {date} добавились: {}{more}.", new[..new.len().min(3)].join(", "))
        }
        _ => format!("Включённых записей: {}. Проверяйте автозагрузку после каждой установки программ.", entries(e).len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    #[test]
    fn entries_switched_off_in_task_manager_do_not_count() {
        let mut sb = Sandbox::new();
        let run = format!(r"{USER}\{CURRENT}\Run");
        for n in ["A", "B", "C", "D", "E"] {
            sb.e.set_reg(&run, n, "x.exe").unwrap();
        }
        let approved = format!(r"{USER}\{CURRENT}\Explorer\StartupApproved\Run");
        sb.e.set_reg(&approved, "A", RegData::Binary(vec![3, 0, 0, 0])).unwrap();
        sb.e.set_reg(&approved, "B", RegData::Binary(vec![2, 0, 0, 0])).unwrap();
        assert_eq!(entries(&sb.e).into_iter().collect::<Vec<_>>(), ["B", "C", "D", "E"]);
        assert!(note(&sb.e).starts_with("Включённых записей: 4."));

        sb.e.set_flag(FLAG, Some(json!({ "At": "2026-12-20T10:00:00", "Seen": [] }))).unwrap();
        assert_eq!(summary(&sb.e), "новых записей: 4");
        assert_eq!(note(&sb.e), "После просмотра 20.12.2026 добавились: B, C, D и ещё 1.");
    }
}
