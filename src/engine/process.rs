//! Внешние команды, ссылки, PowerShell и загрузки. Окно консоли не появляется, вывод переводится из кодировки OEM.

use super::{Engine, Level, Mode, Res};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::Globalization::{
    CP_OEMCP, GetLocaleInfoEx, LOCALE_IDEFAULTCODEPAGE, LOCALE_NAME_SYSTEM_DEFAULT, LOCALE_RETURN_NUMBER, MultiByteToWideChar,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Каталог выбирает только действие. Имя файла, содержимое и аргументы задаёт ядро.
#[derive(Clone, Copy)]
pub(crate) enum LlcAction {
    RestoreUpdates,
    RestoreDrivers,
    EnableDefender,
    DisableDefender,
}

impl LlcAction {
    fn script(self) -> (&'static str, &'static [u8], &'static [&'static str]) {
        const RESTORE: &[&str] = &["-Action", "Enable"];
        const DEFENDER: &[u8] = include_bytes!("../../assets/llc/Defender.ps1");
        match self {
            Self::RestoreUpdates => ("WindowsUpdate.ps1", include_bytes!("../../assets/llc/WindowsUpdate.ps1"), RESTORE),
            Self::RestoreDrivers => ("DriverUpdates.ps1", include_bytes!("../../assets/llc/DriverUpdates.ps1"), RESTORE),
            Self::EnableDefender => ("Defender.ps1", DEFENDER, &["ENABLE"]),
            Self::DisableDefender => ("Defender.ps1", DEFENDER, &["DISABLE"]),
        }
    }
}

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
    "netsh int udp show global",
];

/// Командлеты, которыми PowerShell-запрос только читает.
const READ_VERBS: [&str; 9] = ["Get", "Select", "Where", "ForEach", "ConvertTo", "Sort", "Measure", "Out", "Test"];

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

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

/// Системные команды используют абсолютные пути к программам Windows.
fn resolve(program: &str) -> PathBuf {
    if Path::new(program).is_absolute() {
        return program.into();
    }
    if program == "powershell" {
        return system_root().join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    }
    system_root().join("System32").join(program).with_extension("exe")
}

/// Кодировка OEM системы (866 для русской Windows). CP_OEMCP здесь не подходит: манифест программы
/// включает UTF-8 (activeCodePage), и для процесса она равна 65001, а sc, net и schtasks пишут в OEM.
fn system_oem_codepage() -> u32 {
    static CP: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *CP.get_or_init(|| {
        let mut cp = 0u32;
        // SAFETY: с LOCALE_RETURN_NUMBER функция записывает одно число (две единицы UTF-16) в буфер cp.
        let n = unsafe { GetLocaleInfoEx(LOCALE_NAME_SYSTEM_DEFAULT, LOCALE_IDEFAULTCODEPAGE | LOCALE_RETURN_NUMBER, (&raw mut cp).cast(), 2) };
        if n == 0 || cp == 0 { CP_OEMCP } else { cp }
    })
}

fn decode(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.into();
    }
    let len = i32::try_from(bytes.len()).unwrap_or(i32::MAX);
    let mut wide = vec![0u16; bytes.len()];
    // SAFETY: длины обоих буферов переданы честно; OEM-кодировки дают не больше одной единицы UTF-16 на байт.
    let n = unsafe { MultiByteToWideChar(system_oem_codepage(), 0, bytes.as_ptr(), len, wide.as_mut_ptr(), len) };
    String::from_utf16_lossy(&wide[..usize::try_from(n).unwrap_or(0)])
}

fn command_line(program: &str, args: &[&str]) -> String {
    let leaf = Path::new(program).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    std::iter::once(leaf.as_str()).chain(args.iter().copied()).collect::<Vec<_>>().join(" ")
}

pub(super) fn run(program: &str, args: &[&str]) -> Output {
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

/// Все командлеты запроса («Глагол-Существительное») только читают.
fn is_read_only_script(script: &str) -> bool {
    let mut ok = true;
    for word in script.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
        let Some((verb, noun)) = word.split_once('-') else { continue };
        let cmdlet = verb.starts_with(|c: char| c.is_ascii_uppercase()) && noun.starts_with(|c: char| c.is_ascii_uppercase());
        if cmdlet && !READ_VERBS.contains(&verb) {
            ok = false;
        }
    }
    ok
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// PowerShell получает скрипт в Base64 (UTF-16): без экранирования кавычек.
fn encoded(script: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let full = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'; {script}");
    let bytes: Vec<u8> = full.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn shell_open(verb: &str, target: &str, args: Option<&str>) -> Res {
    let (v, t, a) = (wide(verb), wide(target), args.map(wide));
    // SAFETY: строки завершаются нулём и живут до конца вызова; окно-владелец не нужно.
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            v.as_ptr(),
            t.as_ptr(),
            a.as_ref().map_or(std::ptr::null(), |a| a.as_ptr()),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if r as usize > 32 { Ok(()) } else { Err(format!("Не удалось открыть {target} (код {})", r as usize)) }
}

/// Перезапуск программы с правами администратора. `false` — человек отказался в окне UAC.
pub fn relaunch_as_admin(args: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    shell_open("runas", &exe.display().to_string(), Some(args)).is_ok()
}

/// Новый экземпляр программы с теми же правами (например, с программной отрисовкой окна).
pub fn relaunch(args: &[&str]) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    Command::new(exe).args(args).spawn().is_ok()
}

/// Скачанный файл похож на программу или архив, а не на страницу с ошибкой.
fn looks_like_program(path: &Path) -> bool {
    let Ok(b) = std::fs::read(path) else { return false };
    b.len() > 10 * 1024 && matches!(&b[..2], b"MZ" | b"PK" | [0xD0, 0xCF])
}

impl Engine {
    /// Ответ команды в режиме Test: текст — `fakes[строка]`, код возврата — `fakes["exit:строка"]`.
    fn fake(&mut self, line: &str) -> Output {
        self.calls.push(format!("EXEC {line}"));
        let code = self.fakes.get(&format!("exit:{line}")).and_then(|c| c.parse().ok()).unwrap_or(0);
        Output { code, text: self.fakes.get(line).cloned().unwrap_or_default() }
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

    /// Командлеты без замены в WinAPI (Appx, MMAgent, привязки адаптеров). В режиме Test только записывается.
    pub fn powershell(&mut self, description: &str, script: &str) -> Res<Output> {
        if self.mode == Mode::Test {
            self.calls.push(format!("PS {description}"));
            return Ok(Output { code: 0, text: self.fakes.get(&format!("ps:{description}")).cloned().unwrap_or_default() });
        }
        self.assert_writable(description)?;
        self.log(Level::Change, format!("PS {description}"));
        let out = run("powershell", &["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded(script)]);
        if !out.ok() {
            self.log(Level::Warn, format!("PS {description}: код {}", out.code));
        }
        Ok(out)
    }

    /// Запрос PowerShell, который только читает. Разрешён в любом режиме; в режиме Test — пустой ответ.
    pub fn ps_read(&self, script: &str) -> Res<Output> {
        if !is_read_only_script(script) {
            return Err("Запрос PowerShell не соответствует режиму чтения".into());
        }
        if self.mode == Mode::Test {
            return Ok(Output::default());
        }
        Ok(run("powershell", &["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded(script)]))
    }

    /// Ссылка, папка, документ или окно Windows. Систему не меняет, поэтому разрешено и в режиме просмотра.
    pub fn open_item(&mut self, target: &str, args: Option<&str>) -> Res {
        if self.mode == Mode::Test {
            self.calls.push(format!("OPEN {target} {}", args.unwrap_or_default()).trim_end().to_string());
            return Ok(());
        }
        self.log(Level::Info, format!("Открыто: {target}"));
        shell_open("open", target, args)
    }

    /// Запуск программы и ожидание её завершения (установщики, Autoruns, Profile Inspector).
    pub fn run_program(&mut self, path: &Path, args: &[&str]) -> Res<i32> {
        let line = format!("{} {}", path.display(), args.join(" "));
        if self.mode == Mode::Test {
            self.calls.push(format!("RUN {}", line.trim_end()));
            return Ok(0);
        }
        self.assert_writable(&line)?;
        self.log(Level::Change, format!("RUN {line}"));
        let status = Command::new(path).args(args).creation_flags(CREATE_NO_WINDOW).status().map_err(|e| format!("Не удалось запустить {}: {e}", path.display()))?;
        Ok(status.code().unwrap_or(-1))
    }

    /// Запуск с командной строкой как есть: cmd.exe не понимает экранирование кавычек, которое делает Rust.
    pub fn run_raw(&mut self, path: &Path, raw: &str) -> Res<i32> {
        let line = format!("{} {raw}", path.display());
        if self.mode == Mode::Test {
            self.calls.push(format!("RUN {line}"));
            return Ok(0);
        }
        self.assert_writable(&line)?;
        self.log(Level::Change, format!("RUN {line}"));
        let status = Command::new(path).raw_arg(raw).creation_flags(CREATE_NO_WINDOW).status().map_err(|e| format!("Не удалось запустить {}: {e}", path.display()))?;
        Ok(status.code().unwrap_or(-1))
    }

    /// Скрипты LLC выводят ход работы в отдельном окне. Результат изменения проверяет каталог.
    pub(crate) fn run_llc(&mut self, action: LlcAction) -> Res {
        use std::io::Write;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let (name, body, args) = action.script();
        let line = format!("SCRIPT {name} {}", args.join(" "));
        self.assert_writable(&line)?;
        let code = if self.mode == Mode::Test {
            let code = self.fakes.get(&line).map_or(Ok(0), |s| s.parse().map_err(|_| format!("Некорректный код для {line}")))?;
            self.calls.push(line);
            code
        } else {
            // Не перезаписываем чужой файл и не делим путь с другим экземпляром программы.
            let path = std::env::temp_dir().join(format!("KazumaOptimizer-{}-{name}", std::process::id()));
            let mut file = std::fs::File::create_new(&path).map_err(|e| format!("Не удалось создать {name}: {e}"))?;
            let written = file.write_all(body);
            drop(file);
            let result = written.map_err(|e| format!("Не удалось записать {name}: {e}")).and_then(|()| {
                self.log(Level::Change, line);
                Command::new(resolve("powershell"))
                    .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(&path)
                    .args(args)
                    .creation_flags(CREATE_NEW_CONSOLE)
                    .status()
                    .map_err(|e| format!("PowerShell не запустился: {e}"))
            });
            if let Err(err) = std::fs::remove_file(&path) {
                self.log(Level::Warn, format!("Не удалось удалить временный файл {}: {err}", path.display()));
            }
            result?.code().unwrap_or(-1)
        };
        if code != 0 {
            return Err(format!("{name} завершился с кодом {code}."));
        }
        Ok(())
    }

    /// Запуск программы без ожидания (окно Autoruns остаётся открытым).
    pub fn start_program(&mut self, path: &Path, args: &[&str]) -> Res {
        if self.mode == Mode::Test {
            self.calls.push(format!("START {}", path.display()));
            return Ok(());
        }
        self.assert_writable(&path.display().to_string())?;
        self.log(Level::Change, format!("START {}", path.display()));
        Command::new(path).args(args).spawn().map(drop).map_err(|e| format!("Не удалось запустить {}: {e}", path.display()))
    }

    /// Текст по HTTPS (Steam Web API, внешний адрес). Только чтение, разрешено в любом режиме.
    pub fn fetch(&self, url: &str, seconds: u32) -> Option<String> {
        if self.mode == Mode::Test {
            return self.fakes.get(&format!("url:{url}")).cloned();
        }
        let t = seconds.to_string();
        let out = run("curl", &["-s", "-L", "--ssl-no-revoke", "--max-time", &t, "-A", USER_AGENT, url]);
        (out.ok() && !out.text.is_empty()).then_some(out.text)
    }

    /// Заголовки ответа и тело страницы — для сайтов, где ссылка на файл выдаётся формой.
    pub fn fetch_form(&self, url: &str, form: Option<&str>) -> String {
        if self.mode == Mode::Test {
            return String::new();
        }
        let mut args = vec!["-s", "-i", "--ssl-no-revoke", "--max-time", "20", "-A", USER_AGENT];
        if let Some(f) = form {
            args.extend(["-d", f]);
        }
        args.push(url);
        run("curl", &args).text
    }

    /// Скачивает файл. Большие файлы — в `parts` потоков, если сервер это позволяет: так быстрее
    /// там, где провайдер режет скорость одного соединения. `progress` получает (скачано, всего).
    pub fn download(&mut self, url: &str, dest: &Path, parts: u32, progress: &dyn Fn(u64, u64)) -> Res {
        let shown = dest.display().to_string();
        if self.mode == Mode::Test {
            self.calls.push(format!("DOWNLOAD {url} -> {shown}"));
            return Ok(());
        }
        self.assert_writable(&shown)?;
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Нет доступа к папке {}: {e}", dir.display()))?;
        }
        let _ = std::fs::remove_file(dest);
        self.log(Level::Change, format!("DOWNLOAD {url} -> {shown}"));
        let head = run("curl", &["-s", "-L", "--ssl-no-revoke", "-g", "-I", "-A", USER_AGENT, "--connect-timeout", "5", url]).text;
        let header = |name: &str| {
            head.lines().filter_map(|l| l.split_once(':')).filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()).next_back()
        };
        let total: u64 = header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
        let ranges = header("accept-ranges").is_some_and(|v| v.eq_ignore_ascii_case("bytes"));
        if parts > 1 && ranges && total > 10 << 20 && multi_part(url, dest, total, parts, progress) && looks_like_program(dest) {
            return Ok(());
        }
        let mut child = Command::new(resolve("curl"))
            .args(["-s", "-L", "--ssl-no-revoke", "-g", "--retry", "3", "--retry-delay", "2", "-A", USER_AGENT, "-o"])
            .arg(dest)
            .arg(url)
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("curl не запустился: {e}"))?;
        let ok = loop {
            if let Ok(Some(s)) = child.try_wait() {
                break s.success();
            }
            progress(std::fs::metadata(dest).map_or(0, |m| m.len()), total);
            std::thread::sleep(Duration::from_millis(250));
        };
        if ok && looks_like_program(dest) {
            return Ok(());
        }
        let _ = std::fs::remove_file(dest);
        Err("Файл не скачан: сервер не ответил или вернул страницу вместо программы".into())
    }

    /// Распаковка zip встроенным в Windows tar.exe.
    pub fn unzip(&mut self, zip: &Path, dir: &Path) -> Res {
        if self.mode == Mode::Test {
            self.calls.push(format!("UNZIP {}", zip.display()));
            return Ok(());
        }
        self.assert_writable(&dir.display().to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| format!("Нет доступа к папке {}: {e}", dir.display()))?;
        let (z, d) = (zip.display().to_string(), dir.display().to_string());
        let out = run("tar", &["-xf", &z, "-C", &d]);
        if !out.ok() {
            return Err(format!("Архив не распакован: {}", out.text.trim()));
        }
        let _ = std::fs::remove_file(zip);
        self.log(Level::Change, format!("UNZIP {z} -> {d}"));
        Ok(())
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

    /// Завершает программы по имени файла. Незапущенная программа — не ошибка.
    pub fn kill(&mut self, names: &[&str]) -> Res {
        for n in names {
            if self.mode == Mode::Test || crate::sys::process_running(n) {
                self.exec("taskkill", &["/F", "/IM", n])?;
            }
        }
        Ok(())
    }

    /// Перезапуск Проводника, чтобы новые настройки панели задач и меню вступили в силу.
    pub fn restart_explorer(&mut self) -> Res {
        self.kill(&["explorer.exe"])?;
        self.explorer_pending = false;
        if self.mode == Mode::Test {
            return Ok(());
        }
        let started = Instant::now();
        while !crate::sys::process_running("explorer.exe") && started.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(400));
        }
        if !crate::sys::process_running("explorer.exe") {
            Command::new(system_root().join("explorer.exe")).spawn().map_err(|e| format!("Проводник не запустился: {e}"))?;
        }
        Ok(())
    }
}

/// Несколько соединений curl, каждое со своим диапазоном байт; затем части склеиваются.
fn multi_part(url: &str, dest: &Path, total: u64, parts: u32, progress: &dyn Fn(u64, u64)) -> bool {
    let chunk = total.div_ceil(u64::from(parts));
    let mut jobs = vec![];
    for i in 0..u64::from(parts) {
        let (from, to) = (i * chunk, ((i + 1) * chunk).min(total) - 1);
        let part = PathBuf::from(format!("{}.part{i}", dest.display()));
        let child = Command::new(resolve("curl"))
            .args(["-s", "-L", "--ssl-no-revoke", "-g", "--retry", "3", "--retry-delay", "1", "-A", USER_AGENT, "-r", &format!("{from}-{to}"), "-o"])
            .arg(&part)
            .arg(url)
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(child) = child else { return false };
        jobs.push((child, part, to - from + 1));
    }
    loop {
        let done = jobs.iter_mut().all(|(c, _, _)| c.try_wait().is_ok_and(|s| s.is_some()));
        progress(jobs.iter().map(|(_, p, _)| std::fs::metadata(p).map_or(0, |m| m.len())).sum(), total);
        if done {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let ok = jobs.iter().all(|(_, p, size)| std::fs::metadata(p).is_ok_and(|m| m.len() == *size));
    let joined = ok && {
        let mut out = Vec::with_capacity(total as usize);
        jobs.iter().all(|(_, p, _)| std::fs::read(p).map(|b| out.extend(b)).is_ok()) && std::fs::write(dest, out).is_ok()
    };
    for (_, p, _) in &jobs {
        let _ = std::fs::remove_file(p);
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn llc_assets_are_utf8_with_bom_for_windows_powershell() {
        for action in [LlcAction::RestoreUpdates, LlcAction::RestoreDrivers, LlcAction::EnableDefender] {
            let (name, bytes, _) = action.script();
            assert!(std::str::from_utf8(bytes).unwrap().starts_with('\u{feff}'), "{name}");
        }
    }

    #[test]
    fn read_only_list_is_strict() {
        assert!(is_read_only("bcdedit /enum {current}"));
        assert!(is_read_only("nvidia-smi --query-gpu=name --format=csv"));
        assert!(!is_read_only("bcdedit /set {current} safeboot minimal"));
        assert!(!is_read_only("sc queryfoo"));
        assert!(!is_read_only("powercfg /setactive x"));
    }

    #[test]
    fn read_only_scripts_only_read() {
        assert!(is_read_only_script("Get-MMAgent | Select-Object MemoryCompression | ConvertTo-Json"));
        assert!(is_read_only_script("$a = Get-NetAdapter -Physical; $a.Name"));
        assert!(!is_read_only_script("Get-AppxPackage x | Remove-AppxPackage"));
        assert!(!is_read_only_script("Set-NetOffloadGlobalSetting -ReceiveSegmentCoalescing Disabled"));
    }

    #[test]
    fn encodes_scripts_like_powershell_expects() {
        // «A» в UTF-16LE — 41 00; Base64 кратен четырём
        let e = encoded("A");
        assert_eq!(e.len() % 4, 0);
        assert!(e.starts_with("WwBDAG8AbgBzAG8AbABlAF0A"), "{e}");
    }

    #[test]
    fn decodes_oem_output() {
        assert_eq!(decode("обычный UTF-8".as_bytes()), "обычный UTF-8");
        assert_eq!(decode(b"plain"), "plain");
        assert!(!decode(&[0x8F, 0xE0, 0xA8]).is_empty());
        // «Отказано» от schtasks в русской Windows (OEM 866), а не кракозябры UTF-8
        if system_oem_codepage() == 866 {
            assert_eq!(decode(&[0x8E, 0xE2, 0xAA, 0xA0, 0xA7, 0xA0, 0xAD, 0xAE]), "Отказано");
        }
    }
}
