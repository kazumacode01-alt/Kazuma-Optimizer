//! Реестр: чтение, запись с резервной копией, песочница для тестов.

use super::state::{DeletedKey, KeyTree, RegBackup, TreeValue};
use super::{Engine, Level, Mode, RegData, Res};
use std::io::ErrorKind;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use winreg::RegKey;
use winreg::enums::*;

const SANDBOX_ROOT: &str = r"Software\KazumaOptimizer.Test";

/// Сколько песочниц сейчас живо. Общий раздел удаляется последней: иначе соседний тест получил бы
/// «раздел отмечен для удаления» посреди записи.
static LIVE: Mutex<usize> = Mutex::new(0);

/// У каждого ядра в режиме Test своя песочница: тесты идут параллельно.
pub(super) fn new_sandbox(test: bool) -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    if test && let Ok(mut n) = LIVE.lock() {
        *n += 1;
    }
    format!(r"{SANDBOX_ROOT}\{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegPath {
    hive: &'static str,
    sub: String,
}

impl RegPath {
    pub(super) fn hive(&self) -> &'static str {
        self.hive
    }

    pub(super) fn sub(&self) -> &str {
        &self.sub
    }

    /// Понимает «HKLM:\X», «HKLM\X» и полные имена разделов.
    pub fn parse(path: &str) -> Res<Self> {
        let p = path.strip_prefix("Registry::").unwrap_or(path);
        let (hive, sub) = p.split_once('\\').ok_or_else(|| format!("Неверный путь реестра: {path}"))?;
        let hive = match hive.trim_end_matches(':').to_ascii_uppercase().as_str() {
            "HKLM" | "HKEY_LOCAL_MACHINE" => "HKLM",
            "HKCU" | "HKEY_CURRENT_USER" => "HKCU",
            "HKU" | "HKEY_USERS" => "HKU",
            _ => return Err(format!("Неподдерживаемый раздел реестра: {path}")),
        };
        let sub = sub.trim_matches('\\');
        if sub.is_empty() {
            return Err(format!("Неверный путь реестра: {path}"));
        }
        Ok(Self { hive, sub: sub.into() })
    }
}

impl std::fmt::Display for RegPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, r"{}\{}", self.hive, self.sub)
    }
}

/// «(Default)» в каталоге — значение раздела по умолчанию, в реестре у него пустое имя.
fn raw_name(name: &str) -> &str {
    if name == "(Default)" { "" } else { name }
}

/// Значения, которые охраняет драйвер Windows UCPD: запись и удаление он запрещает любой программе, кроме своих
/// исключений, даже от имени TrustedInstaller (ucpd.sys 4.9 — с обновления 06.12.2026; прежде — только TaskbarDa).
const UCPD: [(&str, &str); 3] = [
    (r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "TaskbarDa"),
    (r"HKLM\SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests"),
    (r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Windows Feeds", "EnableFeeds"),
];

pub(super) fn ucpd_protected(path: &str, name: &str) -> bool {
    let path = RegPath::parse(path).map(|p| p.to_string()).unwrap_or_default();
    UCPD.iter().any(|(p, n)| p.eq_ignore_ascii_case(&path) && n.eq_ignore_ascii_case(name))
}

const UCPD_DENIED: &str = "значение охраняет драйвер Windows UCPD";

fn explain(e: std::io::Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => "нет доступа".into(),
        ErrorKind::NotFound => "раздел не найден".into(),
        _ => e.to_string(),
    }
}

impl Engine {
    fn physical(&self, p: &RegPath) -> (RegKey, String) {
        if self.mode == Mode::Test {
            return (RegKey::predef(HKEY_CURRENT_USER), format!(r"{}\{}\{}", self.sandbox, p.hive, p.sub));
        }
        let root = match p.hive {
            "HKLM" => HKEY_LOCAL_MACHINE,
            "HKCU" => HKEY_CURRENT_USER,
            _ => HKEY_USERS,
        };
        (RegKey::predef(root), p.sub.clone())
    }

    fn open(&self, path: &str, access: u32) -> std::io::Result<RegKey> {
        let p = RegPath::parse(path).map_err(std::io::Error::other)?;
        let (root, sub) = self.physical(&p);
        root.open_subkey_with_flags(sub, access | KEY_WOW64_64KEY)
    }

    // ----- Чтение -----

    pub fn key_exists(&self, path: &str) -> bool {
        self.open(path, KEY_READ).is_ok()
    }

    /// Раздел есть, даже если читать его нельзя (часть разделов устройств открыта только SYSTEM).
    pub fn key_present(&self, path: &str) -> bool {
        match self.open(path, KEY_READ) {
            Ok(_) => true,
            Err(e) => e.kind() == ErrorKind::PermissionDenied,
        }
    }

    /// Раздел есть и в него можно писать (часть разделов принадлежит TrustedInstaller). Ничего не меняет.
    pub fn key_writable(&self, path: &str) -> bool {
        self.open(path, KEY_READ | KEY_WRITE).is_ok()
    }

    pub fn subkeys(&self, path: &str) -> Vec<String> {
        self.open(path, KEY_READ).map(|k| k.enum_keys().flatten().collect()).unwrap_or_default()
    }

    pub fn value_names(&self, path: &str) -> Vec<String> {
        self.open(path, KEY_READ).map(|k| k.enum_values().flatten().map(|(n, _)| n).collect()).unwrap_or_default()
    }

    pub fn reg(&self, path: &str, name: &str) -> Option<RegData> {
        self.open(path, KEY_READ).ok()?.get_raw_value(raw_name(name)).ok().and_then(|v| RegData::from_raw(&v))
    }

    pub fn reg_u32(&self, path: &str, name: &str) -> Option<u32> {
        self.reg(path, name)?.as_u32()
    }

    pub fn reg_str(&self, path: &str, name: &str) -> Option<String> {
        self.reg(path, name)?.as_str().map(String::from)
    }

    /// Значение есть, даже если его тип оптимизатору не знаком.
    pub fn value_exists(&self, path: &str, name: &str) -> bool {
        self.open(path, KEY_READ).is_ok_and(|k| k.get_raw_value(raw_name(name)).is_ok())
    }

    // ----- Запись -----

    fn backup_value(&mut self, path: &RegPath, name: &str) -> Res {
        let id = format!("{path}|{name}").to_lowercase();
        match &self.ctx {
            Some(c) if c.registry.iter().all(|b| b.id != id) => {}
            _ => return Ok(()),
        }
        let shown = path.to_string();
        let old = self.reg(&shown, name);
        // Значение неизвестного типа вернуть не получится — лучше не трогать его вовсе
        if old.is_none() && self.value_exists(&shown, name) {
            return Err(format!(r"{shown}\{name}: неизвестный тип значения, изменение отменено"));
        }
        let backup = RegBackup {
            id,
            path: shown,
            name: name.into(),
            existed: old.is_some(),
            kind: old.as_ref().map(|v| v.kind().into()),
            value: old.map_or(serde_json::Value::Null, |v| v.to_json()),
        };
        if let Some(c) = &mut self.ctx {
            c.registry.push(backup);
        }
        Ok(())
    }

    /// Запоминает самый верхний из разделов, которых ещё нет: при откате пустые будут удалены.
    fn backup_created_key(&mut self, path: &RegPath) {
        if self.ctx.is_none() {
            return;
        }
        let parts: Vec<&str> = path.sub.split('\\').collect();
        let missing = (1..=parts.len())
            .map(|n| format!(r"{}\{}", path.hive, parts[..n].join("\\")))
            .find(|p| !self.key_exists(p));
        if let (Some(p), Some(c)) = (missing, &mut self.ctx)
            && !c.created_keys.contains(&p)
        {
            c.created_keys.push(p);
        }
    }

    pub fn set_reg(&mut self, path: &str, name: &str, value: impl Into<RegData>) -> Res {
        let value = value.into();
        let p = RegPath::parse(path)?;
        self.assert_writable(&format!(r"{p}\{name}"))?;
        self.backup_created_key(&p);
        self.backup_value(&p, name)?;
        // Значение уже такое: записывать нечего. Запись того же значения драйвер UCPD тоже запрещает.
        if self.reg(path, name).as_ref() == Some(&value) {
            return Ok(());
        }
        if self.ucpd_denies(path, name) {
            return self.past_ucpd(&p, name, &value);
        }
        if let Err(e) = self.write_raw(&p, name, &value) {
            // Раздел может принадлежать TrustedInstaller или быть защищён Tamper Protection.
            let mut fallback = false;
            if self.mode == Mode::Live && p.hive() == "HKLM" {
                let sub = p.sub().to_string();
                let value_name = raw_name(name).to_string();
                let copy = value.clone();
                fallback = self
                    .under_ti(&format!(r"запись {p}\{name}"), || {
                        super::native::set_value(&sub, &value_name, &copy)
                    })
                    .is_ok();
            }
            if !fallback && e.kind() == ErrorKind::PermissionDenied && ucpd_protected(path, name) {
                return self.past_ucpd(&p, name, &value);
            }
            if !fallback {
                return Err(format!(r"{p}\{name}: {}", explain(e)));
            }
        }
        self.log(Level::Change, format!(r"REG  {p}\{name} = {value}"));
        Ok(())
    }

    pub fn delete_reg(&mut self, path: &str, name: &str) -> Res {
        let p = RegPath::parse(path)?;
        self.assert_writable(&format!(r"{p}\{name}"))?;
        if !self.value_exists(path, name) {
            return Ok(());
        }
        self.backup_value(&p, name)?;
        let normal = self.open(path, KEY_READ | KEY_WRITE).and_then(|k| k.delete_value(raw_name(name)));
        if let Err(e) = normal {
            let mut fallback = false;
            if self.mode == Mode::Live && p.hive() == "HKLM" {
                let sub = p.sub().to_string();
                let value_name = raw_name(name).to_string();
                fallback = self
                    .under_ti(&format!(r"удаление {p}\{name}"), || {
                        super::native::delete_value(&sub, &value_name)
                    })
                    .is_ok();
            }
            if !fallback {
                return Err(format!(r"{p}\{name}: {}", explain(e)));
            }
        }
        self.log(Level::Change, format!(r"REG- {p}\{name}"));
        Ok(())
    }

    /// Удаляет раздел целиком, сохраняя его содержимое для отката.
    pub fn delete_key(&mut self, path: &str) -> Res {
        let p = RegPath::parse(path)?;
        self.assert_writable(&p.to_string())?;
        if !self.key_exists(path) {
            return Ok(());
        }
        // Если Windows создала раздел заново после применения, для отката нужна первая копия.
        let shown = p.to_string();
        if self.ctx.as_ref().is_some_and(|c| !c.deleted_keys.iter().any(|d| d.path.eq_ignore_ascii_case(&shown))) {
            let tree = self.export_tree(path)?;
            if let Some(c) = &mut self.ctx {
                c.deleted_keys.push(DeletedKey { path: shown, tree });
            }
        }
        let (root, sub) = self.physical(&p);
        if let Err(e) = root.delete_subkey_all(sub) {
            let mut fallback = false;
            if self.mode == Mode::Live && p.hive() == "HKLM" {
                let sub = p.sub().to_string();
                fallback = self
                    .under_ti(&format!("удаление раздела {p}"), || Ok(super::native::delete_tree(&sub).is_ok()))
                    .unwrap_or(false);
            }
            if !fallback {
                return Err(format!("{p}: {}", explain(e)));
            }
        }
        self.log(Level::Change, format!("REG- раздел {p}"));
        Ok(())
    }

    /// Создаёт раздел, если его нет (пустой раздел для диагностики).
    pub fn create_key(&mut self, path: &str) -> Res {
        let p = RegPath::parse(path)?;
        self.assert_writable(path)?;
        if self.key_exists(path) {
            return Ok(());
        }
        self.backup_created_key(&p);
        let (root, sub) = self.physical(&p);
        if let Err(e) = root.create_subkey_with_flags(sub, KEY_READ | KEY_WRITE | KEY_WOW64_64KEY) {
            let mut fallback = false;
            if self.mode == Mode::Live && p.hive() == "HKLM" {
                let sub = p.sub().to_string();
                fallback = self
                    .under_ti(&format!("раздел {path}"), || Ok(super::native::create_key(&sub).is_ok()))
                    .unwrap_or(false);
            }
            if !fallback {
                return Err(format!("{p}: {}", explain(e)));
            }
        }
        Ok(())
    }

    pub(super) fn export_tree(&self, path: &str) -> Res<KeyTree> {
        let key = self.open(path, KEY_READ).map_err(|e| format!("{path}: {}", explain(e)))?;
        let mut tree = KeyTree::default();
        for (name, raw) in key.enum_values().flatten() {
            let v = RegData::from_raw(&raw)
                .ok_or_else(|| format!(r"{path}\{name}: неизвестный тип значения, раздел не удалён"))?;
            tree.values.push(TreeValue { name, kind: v.kind().into(), value: v.to_json() });
        }
        for s in key.enum_keys().flatten() {
            let child = self.export_tree(&format!(r"{path}\{s}"))?;
            tree.keys.insert(s, child);
        }
        Ok(tree)
    }

    pub(super) fn import_tree(&mut self, path: &str, tree: &KeyTree) -> Res {
        let p = RegPath::parse(path)?;
        let (root, sub) = self.physical(&p);
        root.create_subkey_with_flags(sub, KEY_READ | KEY_WRITE | KEY_WOW64_64KEY)
            .map_err(|e| format!("{p}: {}", explain(e)))?;
        for v in &tree.values {
            let data = RegData::from_json(&v.kind, &v.value).ok_or_else(|| format!("{p}: повреждённая резервная копия"))?;
            self.set_reg(path, &v.name, data)?;
        }
        for (name, child) in &tree.keys {
            self.import_tree(&format!(r"{path}\{name}"), child)?;
        }
        Ok(())
    }

    pub fn delete_key_if_empty(&mut self, path: &str) -> Res {
        self.assert_writable(path)?;
        for s in self.subkeys(path) {
            self.delete_key_if_empty(&format!(r"{path}\{s}"))?;
        }
        let Ok(key) = self.open(path, KEY_READ) else { return Ok(()) };
        if key.enum_keys().next().is_some() || key.enum_values().next().is_some() {
            return Ok(());
        }
        drop(key);
        let p = RegPath::parse(path)?;
        let (root, sub) = self.physical(&p);
        root.delete_subkey_with_flags(sub, KEY_WOW64_64KEY).map_err(explain)
    }

    pub(super) fn write_raw(&self, p: &RegPath, name: &str, value: &RegData) -> std::io::Result<()> {
        let (root, sub) = self.physical(p);
        let (key, _) = root.create_subkey_with_flags(sub, KEY_READ | KEY_WRITE | KEY_WOW64_64KEY)?;
        key.set_raw_value(raw_name(name), &value.to_raw())
    }

    /// В режиме Test отказ драйвера UCPD изображает подставной ответ `ucpd`. Удалять значения драйвер даёт.
    fn ucpd_denies(&self, path: &str, name: &str) -> bool {
        self.mode == Mode::Test && self.fakes.contains_key("ucpd") && ucpd_protected(path, name)
    }

    /// Запись не дал драйвер UCPD: политику компьютера записывает служба групповой политики.
    fn past_ucpd(&mut self, p: &RegPath, name: &str, value: &RegData) -> Res {
        let policy = p.hive() == "HKLM" && p.sub().to_ascii_lowercase().starts_with(r"software\policies\");
        match value {
            RegData::Dword(v) if policy => self.set_group_policy(p, name, *v),
            _ => Err(format!(r"{p}\{name}: {UCPD_DENIED}")),
        }
    }

    pub(super) fn restore_value(&mut self, b: &RegBackup) -> Res {
        if !b.existed {
            return self.delete_reg(&b.path, &b.name);
        }
        let data = b.kind.as_deref().and_then(|k| RegData::from_json(k, &b.value));
        let data = data.ok_or_else(|| format!(r"{}\{}: повреждённая резервная копия", b.path, b.name))?;
        // Значение уже исходное. Раздел при этом может быть закрыт на запись (блокировка обновлений).
        if self.reg(&b.path, &b.name).as_ref() == Some(&data) {
            return Ok(());
        }
        self.set_reg(&b.path, &b.name, data)
    }

    /// Удаляет песочницу тестов. В других режимах ничего не делает.
    fn clear_sandbox(&self) {
        if self.mode == Mode::Test {
            let root = RegKey::predef(HKEY_CURRENT_USER);
            let _ = root.delete_subkey_all(&self.sandbox);
            let Ok(mut n) = LIVE.lock() else { return };
            *n = n.saturating_sub(1);
            // Общий раздел удаляется, только когда опустел: рядом могут идти другие процессы тестов
            if *n == 0 {
                let _ = root.delete_subkey(SANDBOX_ROOT);
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.clear_sandbox();
    }
}
