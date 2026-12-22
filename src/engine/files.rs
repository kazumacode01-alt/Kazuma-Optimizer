//! Файлы: резервные копии, запись и блок в hosts.

use super::state::FileBackup;
use super::{Engine, Level, Mode, Res, process, system};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

fn block_begin(name: &str) -> String {
    format!("# >>> KazumaOptimizer: {name}")
}

fn block_end(name: &str) -> String {
    format!("# <<< KazumaOptimizer: {name}")
}

/// Атрибут файла «только чтение». В Windows `set_readonly(false)` снимает только этот атрибут, права не меняются.
#[allow(clippy::permissions_set_readonly_false)]
pub(super) fn set_read_only(path: &Path, on: bool) -> std::io::Result<()> {
    let mut p = std::fs::metadata(path)?.permissions();
    p.set_readonly(on);
    std::fs::set_permissions(path, p)
}

/// Запись «0.0.0.0 домен» из нашего списка, даже если она стоит вне блока.
fn is_own_entry(line: &str, domains: &[&str]) -> bool {
    let mut p = line.split_whitespace();
    p.next() == Some("0.0.0.0") && p.next().is_some_and(|d| domains.contains(&d)) && p.next().is_none()
}

/// Строки hosts без нашего блока. Без закрывающей метки блок считается повреждённым:
/// тогда убираются только наши записи, а чужие строки ниже остаются.
fn without_block<'a>(text: &'a str, name: &str, domains: &[&str]) -> Vec<&'a str> {
    let (begin, end) = (block_begin(name), block_end(name));
    let closed = text.lines().any(|l| l == end);
    let mut skip = false;
    let mut out = vec![];
    for l in text.lines() {
        if l == begin {
            skip = closed;
        } else if l == end {
            skip = false;
        } else if !skip && !is_own_entry(l, domains) {
            out.push(l);
        }
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out
}

impl Engine {
    /// Копия файла перед первым изменением. `restore` — вернуть файл целиком при откате.
    pub fn backup_file(&mut self, path: &Path, restore: bool) -> Res {
        let shown = path.display().to_string();
        self.assert_writable(&shown)?;
        let new = self.ctx.as_ref().filter(|c| c.files.iter().all(|f| f.path != shown));
        let Some(id) = new.map(|c| c.id.clone()) else { return Ok(()) };
        if !path.exists() {
            return Ok(());
        }
        let folder = id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '.', "_");
        let dir = self.data_dir.join("Backup").join(folder);
        let mut h = DefaultHasher::new();
        shown.to_lowercase().hash(&mut h);
        let leaf = path.file_name().unwrap_or_default().to_string_lossy();
        let stamp = system::local_time().replace(['-', ':'], "").replace('T', "-");
        let dest = dir.join(format!("{stamp}_{:08x}_{leaf}", h.finish() as u32));
        std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::copy(path, &dest))
            .map_err(|e| format!("Не удалось сохранить копию {shown}: {e}"))?;
        self.log(Level::Change, format!("Резервная копия {shown}"));
        if let Some(c) = &mut self.ctx {
            c.files.push(FileBackup { path: shown, backup: dest.display().to_string(), restore });
        }
        Ok(())
    }

    /// Пишет файл пользователя (настройки Steam, CS2), сохранив копию. Через временный файл:
    /// при сбое питания останется либо старое содержимое, либо новое.
    pub fn write_file(&mut self, path: &Path, text: &str) -> Res {
        self.backup_file(path, false)?;
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".kztmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("Не удалось записать {}: {e}", path.display())
        })?;
        self.log(Level::Change, format!("FILE {}", path.display()));
        Ok(())
    }

    /// Заменяет файл целиком без копии в `state.json`: резервная копия уже ведётся самим
    /// механизмом блокировки (файлы WaaS с суффиксом `.wublocker.bak`).
    pub fn write_file_bytes(&mut self, path: &Path, bytes: &[u8]) -> Res {
        let shown = path.display().to_string();
        self.assert_writable(&shown)?;
        if self.mode == Mode::Test {
            self.calls.push(format!("FILEWRITE {shown}"));
            return Ok(());
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".kztmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("Не удалось записать {shown}: {e}")
        })?;
        self.log(Level::Change, format!("FILEWRITE {shown}"));
        Ok(())
    }

    /// Возвращает файл из копии.
    pub fn copy_file(&mut self, from: &Path, to: &Path) -> Res {
        if self.mode == Mode::Test {
            self.calls.push(format!("COPY {} -> {}", from.display(), to.display()));
            return std::fs::copy(from, to).map(drop).or(Ok(()));
        }
        self.assert_writable(&to.display().to_string())?;
        std::fs::copy(from, to).map_err(|e| format!("Не удалось восстановить {}: {e}", to.display()))?;
        self.log(Level::Change, format!("Восстановлен файл {}", to.display()));
        Ok(())
    }

    /// Удаляет файл или папку целиком (остатки удалённых программ). Отсутствие — не ошибка.
    pub fn remove_path(&mut self, path: &Path) -> Res {
        if !path.exists() {
            return Ok(());
        }
        let shown = path.display().to_string();
        let remove = || if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
        if self.mode == Mode::Test {
            self.calls.push(format!("REMOVE {shown}"));
            // Файлы песочницы удаляются по-настоящему, остальные пути только записываются
            return if path.starts_with(&self.data_dir) { remove().map_err(|e| e.to_string()) } else { Ok(()) };
        }
        self.assert_writable(&shown)?;
        remove().map_err(|e| format!("Не удалось удалить {shown}: {e}"))?;
        self.log(Level::Change, format!("Удалено: {shown}"));
        Ok(())
    }

    /// Удаляет файл самой Windows, который принадлежит TrustedInstaller (установщик OneDrive в System32).
    /// Права файла не меняются: жёсткая ссылка связывает его с хранилищем компонентов.
    pub fn remove_system_file(&mut self, path: &Path) -> Res {
        if !path.exists() || self.mode == Mode::Test {
            return self.remove_path(path);
        }
        let shown = path.display().to_string();
        self.assert_writable(&shown)?;
        if std::fs::remove_file(path).is_err() {
            self.under_ti(&format!("удаление {shown}"), || std::fs::remove_file(path).map_err(|e| format!("Не удалось удалить {shown}: {e}")))?;
        }
        self.log(Level::Change, format!("Удалено: {shown}"));
        Ok(())
    }

    pub fn create_dir(&mut self, path: &Path) -> Res {
        if self.mode == Mode::Test {
            self.calls.push(format!("MKDIR {}", path.display()));
            return Ok(());
        }
        self.assert_writable(&path.display().to_string())?;
        std::fs::create_dir_all(path).map_err(|e| format!("Не удалось создать {}: {e}", path.display()))
    }

    /// Папка собственных данных программы: история проверок сети и маршрут.
    /// Хранится у пользователя (%LOCALAPPDATA%), а не в системе, поэтому пишется в любом режиме.
    pub fn own_dir(&self) -> PathBuf {
        match self.mode {
            Mode::Test => self.data_dir.join("own"),
            _ => std::env::var_os("LOCALAPPDATA").map_or_else(|| self.data_dir.clone(), PathBuf::from).join("KazumaOptimizer"),
        }
    }

    pub fn read_own(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.own_dir().join(name)).ok().map(|t| t.trim_start_matches('\u{feff}').to_string())
    }

    pub fn save_own(&self, name: &str, text: &str) -> Res {
        let path = self.own_dir().join(name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Нет доступа к папке {}: {e}", dir.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("Не удалось сохранить {}: {e}", path.display()))
    }

    /// Дописывает строку в свой файл (история проверок).
    pub fn append_own(&self, name: &str, line: &str) -> Res {
        use std::io::Write;
        let path = self.own_dir().join(name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Нет доступа к папке {}: {e}", dir.display()))?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(line.as_bytes()))
            .map_err(|e| format!("Не удалось сохранить {}: {e}", path.display()))
    }

    pub fn hosts_path(&self) -> PathBuf {
        match self.mode {
            Mode::Test => self.data_dir.join("hosts.test"),
            _ => process::system_root().join(r"System32\drivers\etc\hosts"),
        }
    }

    /// Если файл не в UTF-8 (комментарии в cp1251), он не меняется: терять чужие строки нельзя.
    fn read_hosts(&self) -> Res<String> {
        match std::fs::read(self.hosts_path()) {
            Ok(b) => String::from_utf8(b).map_err(|_| "Файл hosts не в UTF-8 — не изменён, чтобы не испортить чужие записи".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(format!("Не удалось прочитать hosts: {e}")),
        }
    }

    fn write_hosts(&mut self, lines: &[&str], what: &str) -> Res {
        let mut text = lines.join("\r\n");
        if !text.is_empty() {
            text.push_str("\r\n");
        }
        let path = self.hosts_path();
        // hosts часто помечают «только чтение». Атрибут снимается на время записи и возвращается.
        let read_only = std::fs::metadata(&path).is_ok_and(|m| m.permissions().readonly());
        if read_only {
            set_read_only(&path, false).map_err(|e| format!("Не удалось снять атрибут «только чтение» с hosts: {e}"))?;
        }
        let written = std::fs::write(&path, text).map_err(|e| format!("Не удалось записать hosts: {e}"));
        if read_only && let Err(e) = set_read_only(&path, true) {
            self.log(Level::Warn, format!("Атрибут «только чтение» у hosts не возвращён: {e}"));
        }
        written?;
        self.log(Level::Change, what);
        Ok(())
    }

    pub fn set_hosts_block(&mut self, name: &str, domains: &[&str]) -> Res {
        self.assert_writable("hosts")?;
        let text = self.read_hosts()?;
        let (begin, end) = (block_begin(name), block_end(name));
        let entries: Vec<String> = domains.iter().map(|d| format!("0.0.0.0 {d}")).collect();
        let mut lines = without_block(&text, name, domains);
        lines.extend(["", &begin]);
        lines.extend(entries.iter().map(String::as_str));
        lines.push(&end);
        self.write_hosts(&lines, &format!("hosts: блок {name}"))
    }

    pub fn remove_hosts_block(&mut self, name: &str, domains: &[&str]) -> Res {
        self.assert_writable("hosts")?;
        let text = self.read_hosts()?;
        let lines = without_block(&text, name, domains);
        if lines.len() == text.lines().count() {
            return Ok(());
        }
        self.write_hosts(&lines, &format!("hosts: удаление блока {name}"))
    }

    pub fn has_hosts_block(&self, name: &str) -> bool {
        self.read_hosts().is_ok_and(|t| t.lines().any(|l| l == block_begin(name)))
    }
}
