//! Внешние команды. Окно консоли не появляется, вывод переводится из кодировки OEM.

use super::{Engine, Level, Mode, Res};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Команды чтения, разрешённые в режиме «только чтение».
pub const READ_ONLY_COMMANDS: &[&str] = &[
    "bcdedit /enum",
    "powercfg /getactivescheme",
    "powercfg /list",
    "powercfg /query",
    "powercfg /qh",
    "sc query",
    "sc qc",
    "schtasks /query",
    "fsutil behavior query",
    "nvidia-smi --query-gpu=",
    "nvidia-smi -q",
    "netsh wlan show interfaces",
];

#[derive(Clone, Debug, Default)]
pub struct Output {
    pub code: i32,
    pub text: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == 0
    }
}

pub(crate) fn system_root() -> PathBuf {
    std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()).into()
}

/// Системные программы запускаются по полному пути: с правами администратора нельзя
/// брать первую попавшуюся `sc.exe` из PATH или текущей папки.
fn resolve(program: &str) -> PathBuf {
    if Path::new(program).is_absolute() {
        return program.into();
    }
    system_root().join("System32").join(program).with_extension("exe")
}

fn decode(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.into();
    }
    let len = i32::try_from(bytes.len()).unwrap_or(i32::MAX);
    let mut wide = vec![0u16; bytes.len()];
    // SAFETY: длины обоих буферов переданы честно; OEM-кодировки дают не больше одной единицы UTF-16 на байт.
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), len) };
    String::from_utf16_lossy(&wide[..usize::try_from(n).unwrap_or(0)])
}

fn command_line(program: &str, args: &[&str]) -> String {
    let leaf = Path::new(program).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    std::iter::once(leaf.as_str()).chain(args.iter().copied()).collect::<Vec<_>>().join(" ")
}

fn run(program: &str, args: &[&str]) -> Output {
    match Command::new(resolve(program)).args(args).creation_flags(CREATE_NO_WINDOW).output() {
        Ok(o) => Output { code: o.status.code().unwrap_or(-1), text: decode(&o.stdout) + &decode(&o.stderr) },
        Err(e) => Output { code: -1, text: e.to_string() },
    }
}

fn is_read_only(line: &str) -> bool {
    READ_ONLY_COMMANDS
        .iter()
        .any(|p| line.strip_prefix(p).is_some_and(|r| p.ends_with('=') || r.is_empty() || r.starts_with(' ')))
}

impl Engine {
    fn fake(&mut self, line: &str) -> Output {
        self.calls.push(format!("EXEC {line}"));
        Output { code: 0, text: self.fakes.get(line).cloned().unwrap_or_default() }
    }

    /// Команда, которая меняет систему.
    pub fn exec(&mut self, program: &str, args: &[&str]) -> Res<Output> {
        let line = command_line(program, args);
        if self.mode == Mode::Test {
            return Ok(self.fake(&line));
        }
        self.assert_writable(&line)?;
        let out = run(program, args);
        self.log(Level::Change, format!("EXEC {line} -> {}", out.code));
        Ok(out)
    }

    /// То же, но ненулевой код возврата — ошибка.
    pub fn exec_ok(&mut self, program: &str, args: &[&str]) -> Res<Output> {
        let out = self.exec(program, args)?;
        if out.ok() {
            return Ok(out);
        }
        let why = out.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("без пояснений");
        Err(format!("{}: {why} (код {})", command_line(program, args), out.code))
    }

    /// Команда чтения: должна быть в списке разрешённых в любом режиме.
    pub fn query(&mut self, program: &str, args: &[&str]) -> Res<Output> {
        let line = command_line(program, args);
        if !is_read_only(&line) {
            return Err(format!("Команда не из списка чтения: {line}"));
        }
        Ok(if self.mode == Mode::Test { self.fake(&line) } else { run(program, args) })
    }

    /// Любое другое изменение. В режиме Test действие не выполняется и возвращается `None`.
    pub fn action<T>(&mut self, description: &str, f: impl FnOnce() -> Res<T>) -> Res<Option<T>> {
        if self.mode == Mode::Test {
            self.calls.push(format!("ACTION {description}"));
            return Ok(None);
        }
        self.assert_writable(description)?;
        self.log(Level::Change, format!("ACTION {description}"));
        f().map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_list_is_strict() {
        assert!(is_read_only("bcdedit /enum {current}"));
        assert!(is_read_only("nvidia-smi --query-gpu=name --format=csv"));
        assert!(!is_read_only("bcdedit /set {current} safeboot minimal"));
        assert!(!is_read_only("sc queryfoo"));
        assert!(!is_read_only("powercfg /setactive x"));
    }

    #[test]
    fn decodes_oem_output() {
        assert_eq!(decode("обычный UTF-8".as_bytes()), "обычный UTF-8");
        assert_eq!(decode(b"plain"), "plain");
        assert!(!decode(&[0x8F, 0xE0, 0xA8]).is_empty());
    }
}
