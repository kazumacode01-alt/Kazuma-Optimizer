//! Настройки, которые перестали действовать: обновление Windows или другая программа вернули прежние значения.

use super::State;
use crate::engine::{Engine, Res};
use serde_json::{Value, json};

/// Флаг state.json: пункты, которые действовали при последней проверке.
const FLAG: &str = "Working";

fn remembered(e: &Engine) -> Vec<String> {
    e.flag(FLAG).and_then(|v| Some(v.as_array()?.iter().filter_map(Value::as_str).map(String::from).collect())).unwrap_or_default()
}

fn store(e: &mut Engine, ids: &[String]) -> Res {
    e.set_flag(FLAG, (!ids.is_empty()).then(|| json!(ids)))
}

/// Сверяет пункты с прошлой проверкой и запоминает действующие. Возвращает те, что применила программа и никто не
/// возвращал, но сейчас они не действуют. Они остаются в списке, пока их не применят снова или не уберут (`forget`).
pub fn check(e: &mut Engine, now: &[(&'static str, State)]) -> Res<Vec<&'static str>> {
    let seen = remembered(e);
    let ours: Vec<_> = now.iter().copied().filter(|(id, _)| e.record(id).is_some()).collect();
    let lost: Vec<&'static str> =
        ours.iter().filter(|(id, st)| matches!(st, State::Default | State::Partial) && seen.iter().any(|s| s == id)).map(|x| x.0).collect();
    // Состояние «нет данных» ничего не говорит: такой пункт остаётся в прежнем списке
    let keep = |(id, st): &(&'static str, State)| *st == State::Applied || !matches!(st, State::Default | State::Partial) && seen.iter().any(|s| s == id);
    let working: Vec<String> = ours.iter().filter(|x| keep(x) || lost.contains(&x.0)).map(|x| x.0.to_string()).collect();
    if working != seen {
        store(e, &working)?;
    }
    Ok(lost)
}

/// Больше не напоминать об этих пунктах.
pub fn forget(e: &mut Engine, ids: &[&str]) -> Res {
    let left: Vec<String> = remembered(e).into_iter().filter(|s| !ids.contains(&s.as_str())).collect();
    store(e, &left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    #[test]
    fn settings_reset_by_windows_are_reported_until_answered() {
        let mut sb = Sandbox::new();
        let e = &mut sb.e;
        for id in ["game.a", "game.b", "game.c"] {
            e.begin(id, id);
            e.finish(None, true, true).unwrap();
        }
        let all = |a, b, c| [("game.a", a), ("game.b", b), ("game.c", c), ("game.foreign", State::Default)];
        use State::{Applied, Default, Partial, Unavailable};
        // Первая проверка только запоминает: частичный пункт таким и был
        assert!(check(e, &all(Applied, Applied, Partial)).unwrap().is_empty());
        assert_eq!(check(e, &all(Default, Partial, Partial)).unwrap(), ["game.a", "game.b"]);
        assert_eq!(check(e, &all(Default, Partial, Partial)).unwrap(), ["game.a", "game.b"], "напоминание не пропадает само");
        // Один применили снова, другой оставили как есть
        assert_eq!(check(e, &all(Default, Applied, Partial)).unwrap(), ["game.a"]);
        forget(e, &["game.a"]).unwrap();
        assert!(check(e, &all(Default, Applied, Partial)).unwrap().is_empty());
        // Временно недоступное состояние пункт не теряет
        assert!(check(e, &all(Default, Unavailable, Partial)).unwrap().is_empty());
        assert_eq!(check(e, &all(Default, Default, Partial)).unwrap(), ["game.b"]);
    }
}
