//! Каталог твиков и общий механизм «применить — статус — откат».
//!
//! Твик описывается данными: записи реестра, варианты и, если нужно, функции. Записи, которые зависят
//! от компьютера (параметры сетевой карты, имеющиеся разделы), собирает `dynamic` при каждом обращении.

mod cs2;
mod game;

use crate::engine::state::Record;
use crate::engine::{Engine, Level, RegData, Res};
use crate::sys::Sys;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Game,
}

impl Section {
    pub const ALL: [Self; 1] = [Self::Game];

    pub fn title(self) -> &'static str {
        match self {
            Self::Game => "Игра и задержки",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Impact {
    Low,
    Medium,
    High,
}

/// Что нужно твику, чтобы он имел смысл на этом компьютере.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Win11,
    Nvidia,
    Steam,
    Cs2,
    Ram16,
}

impl Need {
    /// Почему твик недоступен; `None` — всё в порядке.
    fn missing(self, s: &Sys) -> Option<&'static str> {
        let (ok, why) = match self {
            Self::Win11 => (s.is_win11(), "только для Windows 11"),
            Self::Nvidia => (s.has_nvidia(), "нет видеокарты NVIDIA"),
            Self::Steam => (s.steam.is_some(), "Steam не найден"),
            Self::Cs2 => (s.cs2.is_some(), "CS2 не найдена"),
            Self::Ram16 => (s.ram_gb >= 15, "нужно 16 ГБ памяти или больше"),
        };
        (!ok).then_some(why)
    }
}

/// Запись реестра. `None` в значении — «удалить», в значении по умолчанию — «в Windows его нет».
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: String,
    pub name: String,
    pub value: Option<RegData>,
    pub default: Option<RegData>,
}

pub fn reg(path: impl Into<String>, name: impl Into<String>, value: impl Into<RegData>) -> Entry {
    Entry { path: path.into(), name: name.into(), value: Some(value.into()), default: None }
}

pub fn unset(path: impl Into<String>, name: impl Into<String>) -> Entry {
    Entry { path: path.into(), name: name.into(), value: None, default: None }
}

impl Entry {
    /// Значение Windows по умолчанию — для отката, если исходное не сохранялось.
    pub fn or(mut self, default: impl Into<RegData>) -> Self {
        self.default = Some(default.into());
        self
    }

    pub fn is_set(&self, e: &Engine) -> bool {
        match &self.value {
            Some(v) => e.reg(&self.path, &self.name).as_ref() == Some(v),
            None => !e.value_exists(&self.path, &self.name),
        }
    }

    fn write(&self, e: &mut Engine, value: &Option<RegData>) -> Res {
        match value {
            Some(v) => e.set_reg(&self.path, &self.name, v.clone()),
            None => e.delete_reg(&self.path, &self.name),
        }
    }
}

type ApplyFn = fn(&mut Engine, &Sys, Option<&str>) -> Res;
type RevertFn = fn(&mut Engine, &Sys, &Record) -> Res;
type DefaultFn = fn(&mut Engine, &Sys) -> Res;
type StatusFn = fn(&Engine, &Sys) -> Status;
type EntriesFn = fn(&Engine, &Sys) -> Vec<Entry>;
type NoteFn = fn(&Engine, &Sys) -> Option<String>;

#[derive(Clone, Debug, Default)]
pub struct Choice {
    pub key: &'static str,
    pub label: &'static str,
    pub short: &'static str,
    pub recommended: bool,
    pub entries: Vec<Entry>,
}

#[derive(Clone)]
pub struct Tweak {
    pub id: &'static str,
    pub section: Section,
    pub title: &'static str,
    /// Одна строка для списка: что изменится для человека.
    pub summary: &'static str,
    /// Подробно: что делает, зачем и чем платим.
    pub details: &'static str,
    pub impact: Impact,
    /// Снижает защиту системы.
    pub lowers_security: bool,
    pub needs: &'static [Need],
    pub reboot: bool,
    pub restart_explorer: bool,
    pub entries: Vec<Entry>,
    pub dynamic: Option<EntriesFn>,
    pub choices: Vec<Choice>,
    /// Вариант, совпадающий с Windows по умолчанию.
    pub default_choice: Option<&'static str>,
    pub apply: Option<ApplyFn>,
    /// Собственный откат в дополнение к сохранённым значениям.
    pub revert: Option<RevertFn>,
    /// Возврат к значениям Windows, когда исходные не сохранялись.
    pub revert_default: Option<DefaultFn>,
    pub status: Option<StatusFn>,
    pub note: Option<NoteFn>,
}

impl Tweak {
    fn new(section: Section, id: &'static str, title: &'static str) -> Self {
        Self {
            id,
            section,
            title,
            summary: "",
            details: "",
            impact: Impact::Low,
            lowers_security: false,
            needs: &[],
            reboot: false,
            restart_explorer: false,
            entries: vec![],
            dynamic: None,
            choices: vec![],
            default_choice: None,
            apply: None,
            revert: None,
            revert_default: None,
            status: None,
            note: None,
        }
    }

    pub fn choice(&self, key: &str) -> Option<&Choice> {
        self.choices.iter().find(|c| c.key == key)
    }

    /// Вариант, который применится, если человек ничего не выбирал.
    pub fn recommended(&self) -> Option<&'static str> {
        self.choices.iter().find(|c| c.recommended).map(|c| c.key)
    }

    pub fn unavailable(&self, s: &Sys) -> Option<&'static str> {
        self.needs.iter().find_map(|n| n.missing(s))
    }

    /// Все записи реестра, которые изменит твик с этим вариантом.
    pub fn all_entries(&self, e: &Engine, s: &Sys, choice: Option<&str>) -> Vec<Entry> {
        let chosen = choice.and_then(|k| self.choice(k)).map_or(&[][..], |c| &c.entries);
        let dynamic = self.dynamic.map(|f| f(e, s)).unwrap_or_default();
        self.entries.iter().chain(chosen).cloned().chain(dynamic).collect()
    }

    pub fn can_revert(&self, e: &Engine) -> bool {
        e.record(self.id).is_some() || self.default_choice.is_some() || self.revert_default.is_some() || !self.entries.is_empty() || self.dynamic.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Applied,
    Partial,
    Default,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    pub text: String,
    pub choice: Option<&'static str>,
}

impl Status {
    pub fn new(state: State, text: impl Into<String>) -> Self {
        Self { state, text: text.into(), choice: None }
    }

    fn with(mut self, choice: &'static str) -> Self {
        self.choice = Some(choice);
        self
    }

    /// По доле совпавших значений.
    fn ratio(ok: usize, total: usize) -> Self {
        match ok {
            _ if total == 0 => Self::new(State::Unavailable, "нечего менять"),
            0 => Self::new(State::Default, "по умолчанию"),
            n if n == total => Self::new(State::Applied, "применено"),
            n => Self::new(State::Partial, format!("частично ({n} из {total})")),
        }
    }

    /// Записи, у которых цель совпадает с Windows по умолчанию, состояние не различают.
    fn of_entries(e: &Engine, entries: &[Entry]) -> Self {
        let telling: Vec<_> = entries.iter().filter(|x| x.value != x.default).collect();
        Self::ratio(telling.iter().filter(|x| x.is_set(e)).count(), telling.len())
    }
}

pub fn status(t: &Tweak, e: &Engine, s: &Sys) -> Status {
    if let Some(why) = t.unavailable(s) {
        return Status::new(State::Unavailable, why);
    }
    if let Some(f) = t.status {
        return f(e, s);
    }
    if t.choices.is_empty() {
        return Status::of_entries(e, &t.all_entries(e, s, None));
    }
    let active = t.choices.iter().find(|c| !c.entries.is_empty() && c.entries.iter().all(|x| x.is_set(e)));
    match active {
        Some(c) if Some(c.key) == t.default_choice => Status::new(State::Default, c.short).with(c.key),
        Some(c) => Status::new(State::Applied, c.short).with(c.key),
        None => Status::new(State::Default, "по умолчанию"),
    }
}

pub fn apply(t: &Tweak, choice: Option<&str>, e: &mut Engine, s: &Sys) -> Res {
    if let Some(why) = t.unavailable(s) {
        return Err(format!("Недоступно: {why}"));
    }
    if t.choices.is_empty() != choice.is_none() || choice.is_some_and(|k| t.choice(k).is_none()) {
        return Err(format!("Неизвестный вариант: {}", choice.unwrap_or("не выбран")));
    }
    e.log(Level::Info, format!("=== Применение: {} {}", t.title, choice.unwrap_or_default()));
    let entries = t.all_entries(e, s, choice);
    e.begin(t.id, t.title);
    let mut result = entries.iter().try_for_each(|x| x.write(e, &x.value));
    if let (Ok(()), Some(f)) = (&result, t.apply) {
        result = f(e, s, choice);
    }
    let saved = e.finish(choice, result.is_ok(), true);
    done(t, e, result.and(saved), "Применено")
}

pub fn revert(t: &Tweak, e: &mut Engine, s: &Sys) -> Res {
    e.log(Level::Info, format!("=== Откат: {}", t.title));
    let result = if e.record(t.id).is_some() {
        e.restore(t.id, |e, rec| t.revert.map_or(Ok(()), |f| f(e, s, rec)))
    } else {
        // Исходные значения не сохранялись: твик применяли вручную
        let mut entries = t.all_entries(e, s, t.default_choice);
        // Значения других вариантов, о которых вариант по умолчанию не знает, тоже убираются
        for x in t.choices.iter().flat_map(|c| &c.entries) {
            if entries.iter().all(|y| (&y.path, &y.name) != (&x.path, &x.name)) {
                entries.push(x.clone());
            }
        }
        // У варианта по умолчанию его значения и есть значения Windows
        let own = |x: &Entry| t.default_choice.and_then(|k| t.choice(k)).is_some_and(|c| c.entries.contains(x));
        let written = entries.iter().try_for_each(|x| if own(x) { x.write(e, &x.value) } else { x.write(e, &x.default) });
        written.and_then(|()| t.revert_default.map_or(Ok(()), |f| f(e, s)))
    };
    done(t, e, result, "Откат выполнен")
}

fn done(t: &Tweak, e: &mut Engine, result: Res, what: &str) -> Res {
    match &result {
        Ok(()) => e.log(Level::Ok, format!("{what}: {}", t.title)),
        Err(why) => e.log(Level::Error, format!("{}: {why}", t.title)),
    }
    e.reboot_needed |= t.reboot;
    e.explorer_pending |= t.restart_explorer;
    result
}

/// Все твики в порядке показа.
pub fn all() -> Vec<Tweak> {
    let mut list = game::tweaks();
    list.extend(cs2::tweaks());
    list
}

#[cfg(test)]
mod tests;
