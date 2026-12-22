//! Ядро: режимы работы, журнал, резервные копии и ВСЕ примитивы изменения системы.
//!
//! Остальной код меняет систему только методами `Engine`. Каждый метод сначала проверяет режим,
//! затем один раз сохраняет исходное состояние в запись текущего твика и лишь потом пишет.

pub(crate) mod acl;
mod files;
mod native;
pub mod nvidia;
pub mod power;
mod regfile;
mod process;
mod policy;
mod registry;
pub mod signature;
pub mod state;
pub mod system;
pub mod value;

pub(crate) use native::enable_process_privileges;
pub(crate) use process::system_root;
pub use process::{Output, relaunch, relaunch_as_admin};
pub use registry::RegPath;
pub use value::RegData;

use serde_json::Value;
use state::{Record, State};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Ошибка — готовый текст для пользователя.
pub type Res<T = ()> = Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Обычная работа.
    Live,
    /// Любая запись — ошибка; внешние команды — только из списка чтения.
    ReadOnly,
    /// Реестр перенаправлен в песочницу HKCU, внешние команды только записываются.
    Test,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Ok,
    Warn,
    Error,
    Change,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Ok => "OK",
            Self::Warn => "WARN",
            Self::Error => "ERR",
            Self::Change => "ACT",
        }
    }
}

type Sink = Box<dyn FnMut(Level, &str) + Send>;

pub struct Engine {
    mode: Mode,
    data_dir: PathBuf,
    sandbox: String,
    state: State,
    /// Что случилось с state.json при запуске: текст для человека.
    state_notice: Option<String>,
    ctx: Option<Record>,
    bcd_cache: std::cell::RefCell<Option<BTreeMap<String, String>>>,
    nvidia: nvidia::Cache,
    sink: Option<Sink>,
    pub reboot_needed: bool,
    pub explorer_pending: bool,
    /// Режим Test: какие команды и действия были бы выполнены.
    pub calls: Vec<String>,
    /// Режим Test: ответы на команды и состояние задач («task:\путь»).
    pub fakes: HashMap<String, String>,
}

impl Engine {
    pub fn new(mode: Mode, data_dir: impl Into<PathBuf>) -> Res<Self> {
        let data_dir = data_dir.into();
        if mode != Mode::ReadOnly {
            for d in [data_dir.clone(), data_dir.join("Logs"), data_dir.join("Backup")] {
                std::fs::create_dir_all(&d).map_err(|e| format!("Нет доступа к папке {}: {e}", d.display()))?;
            }
        }
        let (state, state_notice) = match State::load(&data_dir.join("state.json"), mode != Mode::ReadOnly) {
            Ok(x) => x,
            // Без прав на запись состояние только показывается: терять нечего
            Err(why) if mode == Mode::ReadOnly => (State::empty(), Some(why)),
            Err(why) => return Err(why),
        };
        let mut engine = Self {
            mode,
            sandbox: registry::new_sandbox(mode == Mode::Test),
            state,
            data_dir,
            state_notice,
            ctx: None,
            bcd_cache: std::cell::RefCell::new(None),
            nvidia: std::cell::RefCell::new(None),
            sink: None,
            reboot_needed: false,
            explorer_pending: false,
            calls: vec![],
            fakes: HashMap::new(),
        };
        if let Some(why) = engine.state_notice.clone() {
            engine.log(Level::Error, why);
        }
        Ok(engine)
    }

    /// Файл исходных значений был повреждён, пропал или не читается. `None` — с ним всё в порядке.
    pub fn state_notice(&self) -> Option<&str> {
        self.state_notice.as_deref()
    }

    /// %ProgramData%\KazumaOptimizer не зависит от расположения EXE.
    pub fn default_data_dir() -> PathBuf {
        PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into())).join("KazumaOptimizer")
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Куда, кроме файла, отправлять строки журнала (окно выполнения в интерфейсе).
    pub fn set_sink(&mut self, sink: Option<Sink>) {
        self.sink = sink;
    }

    pub fn log(&mut self, level: Level, message: impl AsRef<str>) {
        let message = message.as_ref();
        if let Some(s) = &mut self.sink {
            s(level, message);
        }
        if self.mode == Mode::ReadOnly {
            return;
        }
        let now = system::local_time();
        let file = self.data_dir.join("Logs").join(format!("{}.log", &now[..10]));
        let line = format!("{} [{}] {message}\r\n", now.replace('T', " "), level.tag());
        use std::io::Write;
        // Журнал не должен мешать работе: если диск недоступен, твик всё равно применяется
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(file).and_then(|mut f| {
            f.write_all(line.as_bytes())?;
            // Начало и итог твика должны пережить сбой Windows: по ним видно, что выполнялось
            if level == Level::Change { Ok(()) } else { f.sync_data() }
        });
    }

    pub(crate) fn assert_writable(&self, what: &str) -> Res {
        match self.mode {
            Mode::ReadOnly => Err(format!("Режим просмотра. Изменение не выполнено ({what})")),
            _ => Ok(()),
        }
    }

    // ----- Записи о применённых твиках -----

    pub fn record(&self, id: &str) -> Option<&Record> {
        self.state.records.get(id)
    }

    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.state.records.values()
    }

    /// Начинает изменение твика. Исходные значения, сохранённые раньше, не перезаписываются.
    pub fn begin(&mut self, id: &str, title: &str) {
        let mut rec = self.state.records.get(id).cloned().unwrap_or_default();
        rec.id = id.into();
        rec.title = title.into();
        self.ctx = Some(rec);
    }

    /// Сохраняет запись до завершения твика. Нужна перед вызовами драйверов и ядра Windows: после сбоя
    /// исходные значения остаются на диске.
    pub(crate) fn checkpoint(&mut self) -> Res {
        match self.ctx.clone() {
            Some(rec) if self.mode != Mode::ReadOnly => {
                self.state.records.insert(rec.id.clone(), rec);
                self.save_state()
            }
            _ => Ok(()),
        }
    }

    /// Завершает изменение. Запись сохраняется и после ошибки: часть значений уже могла измениться.
    pub fn finish(&mut self, choice: Option<&str>, ok: bool, keep: bool) -> Res {
        let Some(mut rec) = self.ctx.take() else { return Ok(()) };
        if ok {
            rec.choice = choice.map(String::from);
            rec.applied_at = Some(system::local_time());
        }
        if keep && self.mode != Mode::ReadOnly {
            self.state.records.insert(rec.id.clone(), rec);
            self.save_state()?;
        }
        Ok(())
    }

    /// Данные твика для собственного отката. Первое значение не перезаписывается.
    pub fn set_data(&mut self, key: &str, value: Value) {
        if let Some(r) = &mut self.ctx {
            r.data.entry(key).or_insert(value);
        }
    }

    /// Прямой доступ к данным твика, когда их нужно дополнять при повторном применении.
    pub fn data_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.ctx.as_mut().map(|r| r.data.entry(key).or_insert(Value::Null))
    }

    pub fn flag(&self, name: &str) -> Option<&Value> {
        self.state.flags.get(name)
    }

    pub fn set_flag(&mut self, name: &str, value: Option<Value>) -> Res {
        self.assert_writable(&format!("флаг {name}"))?;
        match value {
            Some(v) => self.state.flags.insert(name.into(), v),
            None => self.state.flags.remove(name),
        };
        self.save_state()
    }

    /// Значение вернули к исходному в обход записи твика (снятие блокировки обновлений), и копия в ней
    /// больше не исходная. Копия удаляется: следующая запись твика сохранит текущее значение.
    /// Запись без копий удаляется.
    pub fn forget_value(&mut self, id: &str, path: &str, name: &str) -> Res {
        self.assert_writable(id)?;
        let key = format!("{}|{name}", RegPath::parse(path)?).to_lowercase();
        let Some(rec) = self.state.records.get_mut(id) else { return Ok(()) };
        rec.registry.retain(|b| b.id != key);
        let empty = rec.registry.is_empty()
            && rec.created_keys.is_empty()
            && rec.deleted_keys.is_empty()
            && rec.services.is_empty()
            && rec.bcd.is_empty()
            && rec.tasks.is_empty()
            && rec.files.is_empty()
            && rec.data.is_empty();
        if empty {
            self.state.records.remove(id);
        }
        self.save_state()
    }

    fn save_state(&self) -> Res {
        if self.mode == Mode::ReadOnly {
            return Ok(());
        }
        self.state.save(&self.data_dir.join("state.json"))
    }

    /// Возвращает всё, что сохранено в записи твика, в обратном порядке.
    ///
    /// Запись удаляется, только если восстановлено всё. Иначе в ней остаётся невосстановленное,
    /// и откат можно повторить. `own` — собственный откат твика (файлы Steam, устройства и т. п.).
    pub fn restore(&mut self, id: &str, own: impl FnOnce(&mut Self, &Record) -> Res) -> Res {
        let Some(rec) = self.state.records.get(id).cloned() else { return Ok(()) };
        self.assert_writable(&rec.title)?;
        self.ctx = None;
        let mut left = Record { registry: vec![], deleted_keys: vec![], ..rec.clone() };
        let mut errors = vec![];

        // Значения из файла групповой политики убирает сама служба, когда файл вернулся: раньше всех остальных
        let policy = self.policy_file();
        for f in rec.files.iter().filter(|f| f.restore && Path::new(&f.path) == policy) {
            if let Err(e) = self.copy_file(Path::new(&f.backup), &policy).and_then(|()| self.refresh_group_policy()) {
                errors.push(e);
            }
        }
        for b in rec.registry.iter().rev() {
            match self.restore_value(b) {
                // Значение охраняет драйвер Windows UCPD: вернуть его не может никто, запись из-за него не застревает
                Err(e) if registry::ucpd_protected(&b.path, &b.name) => self.log(Level::Warn, format!("Не возвращено: {e}")),
                Err(e) => {
                    errors.push(e);
                    left.registry.insert(0, b.clone());
                }
                Ok(()) => {}
            }
        }
        for d in &rec.deleted_keys {
            if let Err(e) = self.import_tree(&d.path, &d.tree) {
                errors.push(e);
                left.deleted_keys.push(d.clone());
            }
        }
        // Сначала самые вложенные разделы: иначе пустой родитель не удалится, пока в нём ребёнок.
        for k in rec.created_keys.iter().rev() {
            if let Err(e) = self.delete_key_if_empty(k) {
                self.log(Level::Warn, format!("Пустой раздел {k} не удалён: {e}"));
            }
        }
        for s in &rec.services {
            if let Err(e) = self.restore_service(s) {
                errors.push(format!("служба {}: {e}", s.name));
            }
        }
        for b in &rec.bcd {
            if let Err(e) = self.restore_bcd(b) {
                errors.push(format!("загрузчик {}: {e}", b.name));
            }
        }
        for t in &rec.tasks {
            // Защищённая задача могла не измениться. Не требуем права записи, если она уже в порядке.
            if self.task_enabled(&t.path) != Some(t.enabled)
                && let Err(e) = self.change_task(&t.path, t.enabled)
            {
                errors.push(format!("задача {}: {e}", t.path));
            }
        }
        for f in rec.files.iter().filter(|f| f.restore && Path::new(&f.path) != policy) {
            if let Err(e) = self.copy_file(Path::new(&f.backup), Path::new(&f.path)) {
                errors.push(e);
            }
        }
        if let Err(e) = own(self, &rec) {
            errors.push(e);
        }

        if errors.is_empty() {
            self.state.records.remove(id);
            return self.save_state();
        }
        for e in &errors {
            self.log(Level::Warn, format!("Не восстановлено — {e}"));
        }
        self.state.records.insert(id.into(), left);
        self.save_state()?;
        Err(format!("Восстановлено не всё ({}): {}", errors.len(), errors[0]))
    }
}

#[cfg(test)]
pub(crate) mod tests;
