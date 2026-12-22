//! Внешние команды, ссылки, PowerShell и загрузки. Окно консоли не появляется, вывод переводится из кодировки OEM.

use super::signature::{Trust, looks_like_program};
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

/// Команды чтения, разрешённые в режиме «только чтение».
const READ_ONLY_COMMANDS: &[&str] = &[
    "bcdedit /enum",
    "powercfg /getactivescheme",
    "powercfg /list",
    "powercfg /query",
    "powercfg /qh",
    "sc query",
    "sc qc",
    "sc sdshow",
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
/// PowerShell, запущенный с -EncodedCommand и перенаправленным выводом, пишет ошибки и прогресс в stderr
/// одним XML-блоком «#< CLIXML». Из него остаётся только текст ошибок.
fn plain_clixml(text: &str) -> String {
    let Some(at) = text.find("#< CLIXML") else { return text.into() };
    let (before, xml) = text.split_at(at);
    let mut errors = String::new();
    for part in xml.split("<S S=\"Error\">").skip(1) {
        let Some((body, _)) = part.split_once("</S>") else { continue };
        errors.push_str(&clixml_unescape(body));
    }
    format!("{before}{errors}")
}

/// XML-сущности и `_xHHHH_` — так CLIXML записывает переводы строки и другие служебные символы.
fn clixml_unescape(s: &str) -> String {
    let s = s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(i) = rest.find("_x") {
        out.push_str(&rest[..i]);
        let code = rest.get(i + 2..i + 6).filter(|_| rest.get(i + 6..i + 7) == Some("_")).and_then(|h| u32::from_str_radix(h, 16).ok());
        match code.and_then(char::from_u32) {
            Some(c) => {
                out.push(c);
                rest = &rest[i + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn powershell_run(script: &str) -> Output {
    let mut out = run("powershell", &["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded(script)]);
    out.text = plain_clixml(&out.text);
    out
}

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

/// Имя, под которым файл или папка лежат до проверки: «~7z_setup.exe».
fn unchecked(path: &Path) -> PathBuf {
    path.with_file_name(format!("~{}", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()))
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
        let out = powershell_run(script);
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
            let fake = self.fakes.iter().find(|(k, _)| k.strip_prefix("ps:").is_some_and(|part| script.contains(part)));
            return Ok(Output { text: fake.map(|f| f.1.clone()).unwrap_or_default(), ..Output::default() });
        }
        Ok(powershell_run(script))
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

    /// Программа замера: систему не меняет, поэтому разрешена в любом режиме. Перед запуском ещё раз проверяется
    /// подпись, ответ — всё, что программа вывела. В режиме Test ответ — `fakes["capture"]`.
    pub fn capture(&self, path: &Path, trust: &Trust, args: &[&str]) -> Res<String> {
        if self.mode == Mode::Test {
            return Ok(self.fakes.get("capture").cloned().unwrap_or_default());
        }
        trust.check(path).map_err(|why| why.replace(". Файл удалён", ""))?;
        let out = Command::new(path).args(args).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).output().map_err(|e| format!("Не удалось запустить {}: {e}", path.display()))?;
        if out.status.success() {
            return Ok(decode(&out.stdout));
        }
        let text = decode(&out.stderr);
        let why = text.lines().map(str::trim).find(|l| l.to_lowercase().starts_with("error")).unwrap_or("без пояснений");
        Err(format!("{}: {why} (код {})", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), out.status.code().unwrap_or(-1)))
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
        self.fetch_from(url, None, seconds)
    }

    /// Страница, которую сайт отдаёт только переходом со своей страницы (заголовок Referer).
    pub fn fetch_from(&self, url: &str, referer: Option<&str>, seconds: u32) -> Option<String> {
        if self.mode == Mode::Test {
            return self.fakes.get(&format!("url:{url}")).cloned();
        }
        let t = seconds.to_string();
        let mut args = vec!["-s", "-L", "--compressed", "--ssl-no-revoke", "--max-time", &t, "-A", USER_AGENT];
        if let Some(r) = referer {
            args.extend(["-e", r]);
        }
        args.push(url);
        let out = run("curl", &args);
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

    /// Скачивает файл и проверяет его подпись или контрольную сумму. До проверки он лежит под другим именем:
    /// непроверенный файл не запустить, а прежний остаётся на месте. Большие файлы — в `parts` потоков, если сервер это позволяет: так быстрее
    /// там, где провайдер режет скорость одного соединения. `progress` получает (скачано, всего).
    pub fn download(&mut self, url: &str, dest: &Path, parts: u32, trust: &Trust, progress: &dyn Fn(u64, u64)) -> Res {
        let shown = dest.display().to_string();
        if self.mode == Mode::Test {
            self.calls.push(format!("DOWNLOAD {url} -> {shown}"));
            return Ok(());
        }
        self.assert_writable(&shown)?;
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Нет доступа к папке {}: {e}", dir.display()))?;
        }
        let part = unchecked(dest);
        let _ = std::fs::remove_file(&part);
        self.log(Level::Change, format!("DOWNLOAD {url} -> {shown}"));
        if let Err(why) = fetch_file(url, &part, parts, progress).and_then(|()| trust.check(&part)) {
            let _ = std::fs::remove_file(&part);
            return Err(why);
        }
        std::fs::rename(&part, dest).map_err(|e| format!("Файл {shown} не заменён: {e}"))
    }

    /// Распаковка zip встроенным в Windows tar.exe. Прежняя папка заменяется после проверки подписей.
    pub fn unzip(&mut self, zip: &Path, dir: &Path, trust: &Trust) -> Res {
        if self.mode == Mode::Test {
            self.calls.push(format!("UNZIP {}", zip.display()));
            return Ok(());
        }
        self.assert_writable(&dir.display().to_string())?;
        let fresh = unchecked(dir);
        let _ = std::fs::remove_dir_all(&fresh);
        std::fs::create_dir_all(&fresh).map_err(|e| format!("Нет доступа к папке {}: {e}", fresh.display()))?;
        let (z, d) = (zip.display().to_string(), fresh.display().to_string());
        let out = run("tar", &["-xf", &z, "-C", &d]);
        let checked = if out.ok() { trust.check_folder(&fresh) } else { Err(format!("Архив не распакован: {}", out.text.trim())) };
        let _ = std::fs::remove_file(zip);
        if let Err(why) = checked {
            let _ = std::fs::remove_dir_all(&fresh);
            return Err(why);
        }
        if dir.exists() {
            std::fs::remove_dir_all(dir).map_err(|e| format!("Папка {} не заменена: {e}. Закройте программу из неё", dir.display()))?;
        }
        std::fs::rename(&fresh, dir).map_err(|e| format!("Папка {} не заменена: {e}", dir.display()))?;
        self.log(Level::Change, format!("UNZIP {z} -> {}", dir.display()));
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
        let old = crate::sys::process_ids("explorer.exe");
        self.kill(&["explorer.exe"])?;
        self.explorer_pending = false;
        if self.mode == Mode::Test {
            return Ok(());
        }
        let wait = |seconds: u64, done: &dyn Fn() -> bool| {
            let started = Instant::now();
            while !done() && started.elapsed() < Duration::from_secs(seconds) {
                std::thread::sleep(Duration::from_millis(200));
            }
            done()
        };
        // taskkill отвечает раньше, чем процессы закрываются: прежний Проводник ещё виден в списке
        wait(5, &|| crate::sys::process_ids("explorer.exe").iter().all(|p| !old.contains(p)));
        // Оболочку может запустить заново сама Windows: второй Проводник открыл бы окно папки
        let fresh = || crate::sys::process_ids("explorer.exe").iter().any(|p| !old.contains(p));
        if !wait(2, &fresh) {
            // Из процесса администратора Проводник передаёт запуск задаче CreateExplorerShellUnelevatedTask
            self.log(Level::Change, "START explorer.exe");
            let null = std::process::Stdio::null;
            let shell = Command::new(system_root().join("explorer.exe")).stdin(null()).stdout(null()).stderr(null()).spawn();
            shell.map_err(|e| format!("Проводник не запустился: {e}"))?;
        }
        if !wait(15, &crate::sys::shell_running) {
            return Err("Проводник не запустился: панели задач нет. Его запускает Ctrl+Shift+Esc → «Запустить новую задачу» → explorer".into());
        }
        Ok(())
    }
}

/// Загрузка curl: несколько соединений, если сервер их разрешает, иначе одно.
fn fetch_file(url: &str, dest: &Path, parts: u32, progress: &dyn Fn(u64, u64)) -> Res {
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

    /// Ответ PowerShell 5.1 с прогрессом и ошибкой, снятый на русской Windows 11.
    #[test]
    fn clixml_errors_become_plain_text() {
        let raw = "вывод\r\n#< CLIXML\r\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\"><Obj S=\"progress\" RefId=\"0\"><TN RefId=\"0\"><T>System.Management.Automation.PSCustomObject</T><T>System.Object</T></TN><MS><I64 N=\"SourceId\">1</I64><PR N=\"Record\"><AV>Preparing modules for first use.</AV><AI>0</AI><Nil /><PI>-1</PI><PC>-1</PC><T>Completed</T><SR>-1</SR><SD> </SD></PR></MS></Obj>\
<S S=\"Error\">Remove-WindowsCapability : Не удается удалить пакет &lt;Sense&gt;._x000D__x000A_</S><S S=\"Error\">At line:1 char:48_x000D__x000A_</S><S S=\"Error\">    + FullyQualifiedErrorId : Microsoft.Dism.Commands.RemoveWindowsCapabilityCommand_x000D__x000A_</S></Objs>";
        let text = plain_clixml(raw);
        assert!(!text.contains("CLIXML") && !text.contains("<Obj") && !text.contains("Preparing"));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "вывод");
        assert_eq!(lines[1], "Remove-WindowsCapability : Не удается удалить пакет <Sense>.");
        assert_eq!(lines[2], "At line:1 char:48");
        // Обычный текст не меняется, подчёркивания в именах остаются
        assert_eq!(plain_clixml("Name_xyz _x00 ок"), "Name_xyz _x00 ок");
        assert_eq!(clixml_unescape("a_x005F_b"), "a_b");
    }

    /// Настоящий PowerShell: ошибка командлета приходит обычным текстом, без XML.
    #[test]
    #[ignore = "запускает PowerShell"]
    fn powershell_errors_are_plain_text() {
        let out = powershell_run(r"Get-Item 'C:\нет-такого-файла' -ErrorAction Stop");
        println!("{out:?}");
        assert_eq!(out.code, 1);
        assert!(!out.text.contains("CLIXML") && !out.text.contains("<Obj"));
        assert!(out.text.lines().next().is_some_and(|l| l.starts_with("Get-Item") && l.contains("нет-такого-файла")));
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
