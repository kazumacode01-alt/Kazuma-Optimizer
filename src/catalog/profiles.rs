//! Быстрая настройка «Максимум»: все переключатели каталога. Новый пункт каталога попадает сюда сам.

use super::Tweak;
use crate::sys::Sys;

/// Варианты, которые отличаются от рекомендованных в карточке.
const CHOICES: [(&str, &str); 1] = [("game.cs2.hud", "max")];

/// Заранее не отмечаются: пользу или вред на этом компьютере показывает только замер «до и после».
pub const BY_CHOICE: [&str; 2] = ["ui.mpo", "net.buffers"];

/// Пункт подходит этому компьютеру. Неподходящий остаётся в списке, но не отмечен.
fn suits(id: &str, s: &Sys) -> bool {
    match id {
        // Ryzen X3D с двумя кристаллами: драйверу AMD нужны Игровой режим и Game Bar
        "game.gamebar" => !s.dual_ccd_x3d(),
        // Служба BitLocker отключается только после расшифровки диска
        "sec.bitlocker" => s.probe.as_ref().and_then(|p| p.bit_locker).is_none_or(|v| v == 0),
        _ => !BY_CHOICE.contains(&id),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: &'static str,
    pub choice: Option<&'static str>,
    /// Подходит этому компьютеру.
    pub fits: bool,
}

/// Все переключатели каталога в порядке разделов.
pub fn maximum(tweaks: &[Tweak], s: &Sys) -> Vec<Item> {
    let special = |id: &str| CHOICES.iter().find(|(i, _)| *i == id).map(|(_, c)| *c);
    tweaks
        .iter()
        .filter(|t| t.is_tweak())
        .map(|t| Item { id: t.id, choice: special(t.id).or_else(|| t.recommended_for(s)), fits: t.unavailable(s).is_none() && suits(t.id, s) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::all;

    fn items(s: &Sys) -> Vec<Item> {
        maximum(&all(), s)
    }

    /// «Максимум» применяет всё, что умеет каталог.
    #[test]
    fn maximum_covers_every_switch_of_the_catalog() {
        let s = Sys::sample();
        let (tweaks, list) = (all(), items(&s));
        assert_eq!(list.len(), tweaks.iter().filter(|t| t.is_tweak()).count());
        for it in &list {
            let t = tweaks.iter().find(|t| t.id == it.id).unwrap();
            assert_eq!(it.choice.is_some(), !t.choices.is_empty(), "{}", it.id);
            assert!(it.choice.is_none_or(|k| t.choice(k).is_some()), "{}", it.id);
            assert!(it.choice.is_none() || it.choice != t.default_choice, "{}: вариант совпадает с Windows", it.id);
        }
        let choice = |id: &str| list.iter().find(|i| i.id == id).unwrap().choice;
        assert_eq!(choice("sec.uac"), Some("off"), "UAC отключается полностью");
        assert_eq!(choice("sec.updates"), Some("block"));
        assert_eq!(choice("game.cs2.hud"), Some("max"));
    }

    #[test]
    fn unsuitable_items_are_listed_but_not_selected() {
        let mut s = Sys { cpu: "AMD Ryzen 9 7950X3D".into(), ..Sys::sample() };
        s.probe = Some(serde_json::from_str(r#"{"BitLocker":1}"#).unwrap());
        let fits = |s: &Sys, id: &str| items(s).into_iter().find(|i| i.id == id).unwrap().fits;
        assert!(!fits(&s, "game.gamebar") && !fits(&s, "sec.bitlocker"));
        assert!(!fits(&s, "game.cs2.hud"), "CS2 не установлена");
        assert!(fits(&s, "power.plan"));
        assert!(!fits(&s, "ui.mpo") && !fits(&s, "net.buffers"), "выбирает человек");
        assert!(fits(&Sys::sample(), "game.gamebar") && fits(&Sys::sample(), "sec.bitlocker"));
    }
}
