//! Каталог твиков и общий механизм «применить — статус — откат».
//!
//! Твик описывается данными: записи реестра, варианты и, если нужно, функции. Записи, которые зависят
//! от компьютера (параметры сетевой карты, имеющиеся разделы), собирает `dynamic` при каждом обращении.

mod apps;
mod cs2;
pub mod drift;
mod game;
mod interface;
mod network;
mod nvidia;
mod privacy;
pub mod profiles;
pub mod removed;
mod security;
mod system;

use crate::engine::state::Record;
use crate::engine::{Engine, Level, RegData, Res};
use crate::sys::Sys;

pub use apps::{programs_dir as apps_dir, programs_dir_live as apps_dir_live};
pub use game::fth_programs;
pub use network::buffers_over_limit;
pub use security::{defender_off_after_restart, finish_safe_step, safe_step_pending};
pub use util::ps_list as ps_quote;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Game,
    System,
    Network,
    Security,
    Privacy,
    Interface,
    /// Инструменты и Autoruns: отдельной страницы раздела нет.
    Tools,
}

impl Section {
    /// Разделы со своей страницей.
    pub const ALL: [Self; 6] = [Self::Game, Self::System, Self::Network, Self::Security, Self::Privacy, Self::Interface];

    pub fn title(self) -> &'static str {
        match self {
            Self::Game => "Игра и задержки",
            Self::System => "Питание и устройства",
            Self::Network => "Сеть",
            Self::Security => "Система и обновления",
            Self::Privacy => "Фон и телеметрия",
            Self::Interface => "Интерфейс Windows",
            Self::Tools => "Инструменты",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            Self::Game => "Полный экран, Game Bar, HAGS, таймер, мышь, настройки CS2, драйвер NVIDIA и Steam",
            Self::System => "Электропитание, энергосбережение устройств, память, NTFS и файл подкачки",
            Self::Network => "Сетевая карта без энергосбережения, сетевой стек, Wi-Fi, QoS и протоколы локальной сети",
            Self::Security => "Защитник Windows, обновления и драйверы, брандмауэр, UAC, удалённый доступ, VBS, HVCI, Spectre, SmartScreen и BitLocker",
            Self::Privacy => "Телеметрия, трассировка, Copilot и Recall, реклама, фоновые приложения и уведомления",
            Self::Interface => "Визуальные эффекты, отклик меню и клавиатуры, панель задач, Проводник, время и языки",
            Self::Tools => "Службы, прерывания, замеры, приложения и программы",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Impact {
    Low,
    Medium,
    High,
}

/// Инструменты со своей страницей.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Devices,
    Interrupts,
    Frames,
    NetCheck,
    Services,
    RemoveApps,
    Downloads,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Переключатель с откатом.
    Tweak,
    /// Разовое действие: кнопка, без отката.
    Action,
    /// Открывает страницу инструмента.
    Page(Tool),
}

/// Что нужно твику, чтобы он имел смысл на этом компьютере.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Win11,
    Nvidia,
    Steam,
    Cs2,
    SafeMode,
    NotSafeMode,
}

impl Need {
    /// Почему твик недоступен; `None` — всё в порядке.
    fn missing(self, s: &Sys) -> Option<&'static str> {
        let (ok, why) = match self {
            Self::Win11 => (s.is_win11(), "только для Windows 11"),
            Self::Nvidia => (s.has_nvidia(), "нет видеокарты NVIDIA"),
            Self::Steam => (s.steam.is_some(), "Steam не найден"),
            Self::Cs2 => (s.cs2.is_some(), "CS2 не найдена"),
            Self::SafeMode => (s.safe_mode, "в безопасном режиме"),
            Self::NotSafeMode => (!s.safe_mode, "при обычной загрузке"),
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

/// Строковое значение (REG_SZ).
pub fn text(path: impl Into<String>, name: impl Into<String>, value: &str) -> Entry {
    reg(path, name, RegData::Sz(value.into()))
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
/// `Ok(false)` — вариант уже действует: запись не создаётся, ничего не пишется.
type PrepareFn = fn(&mut Engine, &Sys, Option<&str>) -> Res<bool>;
type RevertFn = fn(&mut Engine, &Sys, &Record) -> Res;
type DefaultFn = fn(&mut Engine, &Sys) -> Res;
type StatusFn = fn(&Engine, &Sys) -> Status;
type EntriesFn = fn(&Engine, &Sys, Option<&str>) -> Vec<Entry>;
type NoteFn = fn(&Engine, &Sys) -> Option<String>;
/// Снять блокировку без резервной копии. `true` — откат на этом закончен.
type UnlockFn = fn(&mut Engine, &Sys) -> Res<bool>;

#[derive(Clone, Debug, Default)]
pub struct Choice {
    pub key: &'static str,
    pub label: &'static str,
    pub short: &'static str,
    pub recommended: bool,
    pub entries: Vec<Entry>,
    /// Вариант доступен не всегда (Безопасный режим).
    pub needs: &'static [Need],
}

/// Вариант твика: `ch("on", "Включить", "вкл").rec().with(записи)`.
pub fn ch(key: &'static str, label: &'static str, short: &'static str) -> Choice {
    Choice { key, label, short, ..Choice::default() }
}

impl Choice {
    pub fn rec(mut self) -> Self {
        self.recommended = true;
        self
    }

    pub fn with(mut self, entries: Vec<Entry>) -> Self {
        self.entries = entries;
        self
    }

    pub fn only(mut self, needs: &'static [Need]) -> Self {
        self.needs = needs;
        self
    }

    pub fn available(&self, s: &Sys) -> bool {
        self.needs.iter().all(|n| n.missing(s).is_none())
    }
}

#[derive(Clone)]
pub struct Tweak {
    pub id: &'static str,
    pub section: Section,
    pub kind: Kind,
    pub title: &'static str,
    /// Одна строка для списка: что изменится для человека.
    pub summary: &'static str,
    /// Действие настройки и связанные изменения.
    pub details: &'static str,
    pub impact: Impact,
    /// Настройка снижает защиту: перед применением нужно подтверждение.
    pub lowers_security: bool,
    /// Действие без автоматического отката, например удаление приложения.
    pub irreversible: bool,
    pub needs: &'static [Need],
    /// Программа из списка скачивания, без которой пункт не работает. Скачивается после подтверждения.
    pub app: Option<&'static str>,
    pub reboot: bool,
    pub restart_explorer: bool,
    pub entries: Vec<Entry>,
    pub dynamic: Option<EntriesFn>,
    pub choices: Vec<Choice>,
    /// Вариант, совпадающий с Windows по умолчанию.
    pub default_choice: Option<&'static str>,
    /// Проверка совместимости и возврат предыдущего режима до начала новой записи.
    pub prepare: Option<PrepareFn>,
    pub apply: Option<ApplyFn>,
    /// Собственный откат в дополнение к сохранённым значениям.
    pub revert: Option<RevertFn>,
    /// Возврат к значениям Windows, когда исходные не сохранялись.
    pub revert_default: Option<DefaultFn>,
    pub status: Option<StatusFn>,
    pub note: Option<NoteFn>,
    pub unlock: Option<UnlockFn>,
}

impl Tweak {
    fn new(section: Section, id: &'static str, title: &'static str) -> Self {
        Self {
            id,
            section,
            kind: Kind::Tweak,
            title,
            summary: "",
            details: "",
            impact: Impact::Low,
            lowers_security: false,
            irreversible: false,
            needs: &[],
            app: None,
            reboot: false,
            restart_explorer: false,
            entries: vec![],
            dynamic: None,
            choices: vec![],
            default_choice: None,
            prepare: None,
            apply: None,
            revert: None,
            revert_default: None,
            status: None,
            note: None,
            unlock: None,
        }
    }

    pub fn choice(&self, key: &str) -> Option<&Choice> {
        self.choices.iter().find(|c| c.key == key)
    }

    /// Вариант, который применится, если человек ничего не выбирал.
    pub fn recommended(&self) -> Option<&'static str> {
        self.choices.iter().find(|c| c.recommended).map(|c| c.key)
    }

    /// Рекомендованный вариант из доступных на этом компьютере.
    pub fn recommended_for(&self, s: &Sys) -> Option<&'static str> {
        self.choices.iter().find(|c| c.recommended && c.available(s)).map(|c| c.key).or_else(|| self.recommended())
    }

    pub fn unavailable(&self, s: &Sys) -> Option<&'static str> {
        self.needs.iter().find_map(|n| n.missing(s))
    }

    pub fn is_tweak(&self) -> bool {
        self.kind == Kind::Tweak
    }

    /// Все записи реестра, которые изменит твик с этим вариантом.
    pub fn all_entries(&self, e: &Engine, s: &Sys, choice: Option<&str>) -> Vec<Entry> {
        let chosen = choice.and_then(|k| self.choice(k)).map_or(&[][..], |c| &c.entries);
        let dynamic = self.dynamic.map(|f| f(e, s, choice)).unwrap_or_default();
        self.entries.iter().chain(chosen).cloned().chain(dynamic).collect()
    }

    pub fn can_revert(&self, e: &Engine) -> bool {
        e.record(self.id).is_some()
            || self.is_tweak()
                && (self.default_choice.is_some()
                    || self.revert_default.is_some()
                    || !self.entries.is_empty()
                    || self.dynamic.is_some())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Applied,
    Partial,
    Default,
    Unavailable,
    /// Действие или инструмент: включённым не бывает.
    Info,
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

    /// Состояние по записи о применении: для твиков, чьё действие не прочитать быстро.
    fn by_record(e: &Engine, id: &str, on: &str) -> Self {
        match e.record(id) {
            Some(_) => Self::new(State::Applied, on),
            None => Self::new(State::Default, "по умолчанию"),
        }
    }
}

pub fn status(t: &Tweak, e: &Engine, s: &Sys) -> Status {
    if let Some(why) = t.unavailable(s) {
        return Status::new(State::Unavailable, why);
    }
    if let Some(f) = t.status {
        return f(e, s);
    }
    if !t.is_tweak() {
        return Status::new(State::Info, if matches!(t.kind, Kind::Page(_)) { "инструмент" } else { "действие" });
    }
    if t.choices.is_empty() {
        return Status::of_entries(e, &t.all_entries(e, s, None));
    }
    let active = t.choices.iter().find(|c| {
        let entries = t.all_entries(e, s, Some(c.key));
        !entries.is_empty() && entries.iter().all(|x| x.is_set(e))
    });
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
    if let Some(why) = choice.and_then(|k| t.choice(k)).and_then(|c| c.needs.iter().find_map(|n| n.missing(s))) {
        return Err(format!("Недоступно: {why}"));
    }
    let what = choice.and_then(|k| t.choice(k)).map(|c| format!(" — {}", c.label)).unwrap_or_default();
    e.log(Level::Info, format!("=== Применение: {}{what}", t.title));
    match t.prepare.map_or(Ok(true), |f| f(e, s, choice)) {
        Ok(true) => {}
        Ok(false) => {
            e.log(Level::Ok, format!("Уже действует: {}{what}", t.title));
            return Ok(());
        }
        Err(why) => {
            e.log(Level::Error, format!("{}: {why}", t.title));
            return Err(why);
        }
    }
    let entries = t.all_entries(e, s, choice);
    e.begin(t.id, t.title);
    let mut result = entries.iter().try_for_each(|x| x.write(e, &x.value));
    if let (Ok(()), Some(f)) = (&result, t.apply) {
        result = f(e, s, choice);
    }
    // Действия не оставляют записи: возвращать в них нечего
    let saved = e.finish(choice, result.is_ok(), t.is_tweak());
    done(t, e, result.and(saved), if t.is_tweak() { "Применено" } else { "Выполнено" })
}

pub fn revert(t: &Tweak, e: &mut Engine, s: &Sys) -> Res {
    // Инструменты (службы, устройства) возвращаются по своей записи
    if !t.is_tweak() && e.record(t.id).is_none() {
        return Err("Для этого действия нет записи отката".into());
    }
    e.log(Level::Info, format!("=== Откат: {}", t.title));
    let result = if e.record(t.id).is_some() {
        // Сначала снимаем запреты ACL/файлов, иначе возврат значений не сможет записать разделы.
        match t.unlock.map_or(Ok(()), |f| f(e, s).map(drop)) {
            Ok(()) => e.restore(t.id, |e, rec| t.revert.map_or(Ok(()), |f| f(e, s, rec))),
            Err(why) => Err(why),
        }
    } else {
        revert_without_backup(t, e, s)
    };
    done(t, e, result, "Откат выполнен")
}

/// Исходные значения не сохранялись: твик применяли вручную или другой программой.
fn revert_without_backup(t: &Tweak, e: &mut Engine, s: &Sys) -> Res {
    // Прежнюю блокировку снимает ядро: оно само возвращает значения Windows
    if let Some(f) = t.unlock
        && f(e, s)?
    {
        return Ok(());
    }
    let mut entries = t.all_entries(e, s, t.default_choice);
    // Значения других вариантов, о которых вариант по умолчанию не знает, тоже убираются
    for c in &t.choices {
        for x in t.all_entries(e, s, Some(c.key)) {
            if entries.iter().all(|y| (&y.path, &y.name) != (&x.path, &x.name)) {
                entries.push(x);
            }
        }
    }
    // У варианта по умолчанию его значения и есть значения Windows
    let own = t.default_choice.map(|k| t.all_entries(e, s, Some(k))).unwrap_or_default();
    let written = entries.iter().try_for_each(|x| if own.contains(x) { x.write(e, &x.value) } else { x.write(e, &x.default) });
    written.and_then(|()| t.revert_default.map_or(Ok(()), |f| f(e, s)))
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
    list.extend(game::more());
    list.extend(system::tweaks());
    list.extend(network::tweaks());
    list.extend(security::tweaks());
    list.extend(privacy::tweaks());
    list.extend(interface::tweaks());
    list.extend(apps::tweaks());
    list
}

/// Общие помощники разделов.
pub(crate) mod util {
    use super::*;

    /// Отключает службы, сохранив тип запуска в записи. Службы, которых нет, пропускаются ядром.
    pub fn disable_services(e: &mut Engine, names: &[&str], stop: bool) -> Res {
        for n in names {
            e.set_service_start(n, crate::engine::system::StartType::Disabled)?;
            if stop && e.service(n).is_some() {
                e.stop_service(n)?;
            }
        }
        Ok(())
    }

    /// Пока шли изменения, Windows могла вернуть тип запуска службы (самовосстановление Центра
    /// обновления). Такие службы отключаются ещё раз; не удалось — пропуск.
    pub fn disable_again(e: &mut Engine, names: &[&str]) -> usize {
        let enabled = |e: &Engine, n: &str| e.service(n).is_some_and(|c| c.start != 4);
        let returned: Vec<&str> = names.iter().copied().filter(|n| enabled(e, n)).collect();
        let mut skipped = 0;
        for n in returned {
            e.log(Level::Warn, format!("Windows вернула тип запуска службы {n}. Служба отключается повторно."));
            let result = e.set_service_start(n, crate::engine::system::StartType::Disabled).and_then(|()| e.stop_service(n));
            if result.is_err() || enabled(e, n) {
                skipped += 1;
                e.log(Level::Warn, format!("Служба {n} не отключена: {}", result.err().unwrap_or_else(|| "тип запуска вернулся снова".into())));
            }
        }
        skipped
    }

    /// Выключает задачи планировщика. Защищённые задачи (их меняет только SYSTEM) пропускаются с предупреждением.
    pub fn disable_tasks(e: &mut Engine, tasks: &[&str]) -> usize {
        let mut skipped = 0;
        for t in tasks {
            if let Err(why) = e.set_task(t, false) {
                skipped += 1;
                e.log(Level::Warn, format!("Задача {t} не выключена: {why}"));
            }
        }
        skipped
    }

    /// Включает задачи, которые есть в системе (откат без резервной копии).
    pub fn enable_tasks(e: &mut Engine, tasks: &[&str]) -> Res {
        for t in tasks {
            if e.task_enabled(t) == Some(false) {
                e.set_task(t, true)?;
            }
        }
        Ok(())
    }

    /// Удаляет триггеры запуска службы: раздел сохраняется целиком и возвращается при откате.
    pub fn remove_triggers(e: &mut Engine, services: &[&str]) -> usize {
        let mut skipped = 0;
        for s in services {
            let key = format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{s}\TriggerInfo");
            if let Err(why) = e.delete_key(&key) {
                skipped += 1;
                e.log(Level::Warn, format!("Триггеры {s} не удалены: {why}"));
            }
        }
        skipped
    }

    /// Пишет значение, если это возможно; часть разделов защищена — тогда пункт продолжает работу.
    pub fn try_set(e: &mut Engine, path: &str, name: &str, value: impl Into<RegData>) {
        if let Err(why) = e.set_reg(path, name, value) {
            e.log(Level::Warn, format!("Пропущено {path}\\{name}: {why}"));
        }
    }

    pub fn ps_list(items: &[String]) -> String {
        items.iter().map(|x| format!("'{}'", x.replace('\'', "''"))).collect::<Vec<_>>().join(",")
    }
}

#[cfg(test)]
mod tests;
