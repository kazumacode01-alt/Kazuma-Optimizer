//! Запуск CS2: проверка сети → сглаживание потерь → игровой сеанс → «чёрный ящик» → отчёт.
//! Порт PlayCs2.ps1 и игрового сеанса из Tweaks\Gaming.ps1.
//!
//! Игровой сеанс сначала записывает, что будет изменено (флаг GameSession в state.json и команду возврата в
//! RunOnce), и только потом меняет. Возврат срабатывает после выхода из игры, при следующем запуске программы
//! и при следующем входе в Windows.

use super::net::{self, Reply};
use super::netcheck::{self, HistoryRow};
use crate::engine::power::{IDLE_DISABLE, PowerValue, SUB_PROCESSOR};
use crate::engine::state::Record;
use crate::engine::{Engine, Level, Mode, Res};
use crate::sys::Sys;
use crate::vdf::Vdf;
use serde_json::{Value, json};
use std::net::{Ipv4Addr, UdpSocket};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const RUN_ONCE: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce";
const RUN_ONCE_NAME: &str = "KazumaGameSessionRestore";
const CONVARS: &str = r"730\local\cfg\cs2_machine_convars.vcfg";
const BIND_LINE: &str = "bind \"F9\" \"toggle cl_net_buffer_ticks 0 1 2\" // Kazuma Optimizer: сглаживание потерь";
const BIND_MARK: &str = "Kazuma Optimizer: сглаживание потерь";
pub const RECORD: &str = "tool.play";

/// Фоновые службы, которые встают на паузу на время матча (не отключаются).
pub const SESSION_SERVICES: [&str; 13] = ["WSearch", "Spooler", "SysMain", "DoSvc", "BITS", "wuauserv", "UsoSvc", "DiagTrack", "TrkWks", "WerSvc", "PcaSvc", "DPS", "MapsBroker"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub check: bool,
    pub services: bool,
    pub wifi: bool,
    pub idle: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { check: true, services: true, wifi: false, idle: false }
    }
}

// ----- Расчёты -----

/// Минуты от начала эпохи для «ГГГГ-ММ-ДД ЧЧ:ММ» — чтобы сравнивать время без календарной библиотеки.
pub fn minutes(stamp: &str) -> Option<i64> {
    let p = |r: std::ops::Range<usize>| stamp.get(r)?.parse::<i64>().ok();
    let (y, m, d, h, mi) = (p(0..4)?, p(5..7)?, p(8..10)?, p(11..13)?, p(14..16)?);
    // Дни от 1970-01-01 по алгоритму Хиннанта
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days * 1440 + h * 60 + mi)
}

/// Обратно к «ГГГГ-ММ-ДД ЧЧ:ММ:00».
pub fn stamp(total: i64) -> String {
    let (days, rest) = (total.div_euclid(1440), total.rem_euclid(1440));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:00", rest / 60, rest % 60)
}

/// Сколько тиков сглаживания нужно. Сейчас чисто, но в эти же часы за трое суток сеть портилась — ставим 1:
/// потери появляются посреди матча, а менять настройку тогда уже некогда.
pub fn buffer(loss: f64, jitter: u32, history: &[HistoryRow], now: &str) -> (u32, String) {
    if loss >= 3.0 || jitter >= 40 {
        return (2, "высокие потери пакетов или скачки задержки".into());
    }
    if loss >= 0.5 || jitter >= 16 {
        return (1, "обнаружены потери пакетов или скачки задержки".into());
    }
    let Some(now_m) = minutes(now) else { return (0, "сеть чистая".into()) };
    for h in history.iter().filter(|h| h.level != "good" && !h.level.is_empty()) {
        let Some(t) = minutes(&h.time) else { continue };
        if now_m - t > 72 * 60 || t > now_m {
            continue;
        }
        let d = ((now_m - t) % 1440).abs();
        if d.min(1440 - d) <= 90 {
            return (1, format!("в это время ранее фиксировались потери или скачки задержки ({}.{} {})", &h.time[8..10], &h.time[5..7], &h.time[11..16]));
        }
    }
    (0, "потери и скачки задержки ниже порога сглаживания".into())
}

/// Последний сервер сообщества из журнала Steam: «steam://rungameid/730//+connect%20IP:порт».
pub fn server_from_log(text: &str, not_before: &str) -> Option<(Ipv4Addr, u16)> {
    let mut found = None;
    for line in text.lines() {
        let Some(rest) = line.strip_prefix('[') else { continue };
        let Some((stamp, tail)) = rest.split_once("] ") else { continue };
        if !tail.starts_with("ExecuteSteamURL:") || stamp < not_before {
            continue;
        }
        let Some(pos) = tail.find("connect") else { continue };
        let after = tail[pos + 7..].trim_start_matches("%20").trim_start_matches([' ', '/']);
        let addr: String = after.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ':').collect();
        if let Some((ip, port)) = addr.split_once(':')
            && let (Ok(ip), Ok(port)) = (ip.parse(), port.parse())
        {
            found = Some((ip, port));
        }
    }
    found
}

/// Ответ A2S_INFO: имя сервера, карта, игроки.
pub fn parse_a2s(b: &[u8]) -> Option<(String, String, u8)> {
    if b.len() < 12 || b[4] != 0x49 {
        return None;
    }
    let mut p = 6;
    let mut f = vec![];
    for _ in 0..4 {
        let end = b[p..].iter().position(|x| *x == 0)? + p;
        f.push(String::from_utf8_lossy(&b[p..end]).into_owned());
        p = end + 1;
    }
    let players = *b.get(p + 2)?;
    let name: String = f[0].chars().filter(|c| !c.is_control()).collect();
    Some((name.trim().to_string(), f[1].clone(), players))
}

/// Одна минута матча.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Minute {
    pub time: String,
    pub router: f64,
    pub isp: f64,
    pub valve: f64,
    /// Частота процессора, % от базовой.
    pub cpu: f64,
    pub gpu_temp: u32,
    pub gpu_slow: bool,
    pub free_mb: u64,
    pub server: String,
    /// Запросы к серверу без ответа, %.
    pub server_loss: f64,
    pub server_ms: u32,
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    if v.is_empty() { 0.0 } else { v[(v.len() - 1) / 2] }
}

/// Что было не так в каждую минуту.
pub fn problems(list: &[Minute]) -> Vec<(String, f64, Vec<String>)> {
    let norm = median(&mut list.iter().filter(|m| m.cpu > 0.0).map(|m| m.cpu).collect::<Vec<_>>());
    let usual = |name: &str| median(&mut list.iter().filter(|m| m.server == name && m.server_ms > 0).map(|m| f64::from(m.server_ms)).collect::<Vec<_>>());
    let mut out = vec![];
    for m in list {
        let mut why = vec![];
        if m.valve >= 2.0 {
            why.push(
                if m.router >= 2.0 {
                    "потери дома: кабель, Wi-Fi или роутер"
                } else if m.isp >= 2.0 {
                    "потери на линии до провайдера"
                } else {
                    "потери у провайдера или дальше"
                }
                .to_string(),
            );
        } else if !m.server.is_empty() && (m.server_loss >= 15.0 || (m.server_ms > 0 && f64::from(m.server_ms) >= usual(&m.server) + 30.0)) {
            why.push(format!("тормозил сам сервер {}", m.server));
        }
        if m.cpu > 0.0 && norm > 0.0 && m.cpu < norm * 0.8 {
            why.push("процессор сбросил частоту".into());
        }
        if m.gpu_slow {
            why.push("видеокарта сбросила частоту от нагрева".into());
        }
        if m.free_mb > 0 && m.free_mb < 700 {
            why.push("заканчивается оперативная память".into());
        }
        if !why.is_empty() {
            out.push((m.time.clone(), m.valve, why));
        }
    }
    out
}

pub fn summary(list: &[Minute]) -> Vec<String> {
    if list.is_empty() {
        return vec!["Матч слишком короткий — данных нет.".into()];
    }
    let mut out = vec![format!("Игра шла {} мин.", list.len())];
    let mut servers: Vec<&str> = list.iter().filter(|m| !m.server.is_empty()).map(|m| m.server.as_str()).collect();
    servers.dedup();
    for s in servers {
        let g: Vec<&Minute> = list.iter().filter(|m| m.server == s).collect();
        let ms = median(&mut g.iter().filter(|m| m.server_ms > 0).map(|m| f64::from(m.server_ms)).collect::<Vec<_>>());
        let lost = g.iter().map(|m| m.server_loss).sum::<f64>() / g.len() as f64;
        out.push(format!("Сервер «{s}», {} мин: {}без ответа {lost:.1} % запросов.", g.len(), if ms > 0.0 { format!("отвечал за {ms:.0} мс, ") } else { String::new() }));
    }
    let bad = problems(list);
    if bad.is_empty() {
        out.push("Сеть, частоты, температура и память всё время были в норме.".into());
        return out;
    }
    let mut groups: Vec<(String, Vec<String>, f64)> = vec![];
    for (time, loss, why) in &bad {
        for w in why {
            match groups.iter_mut().find(|g| g.0 == *w) {
                Some(g) => {
                    g.1.push(time.clone());
                    g.2 = g.2.max(*loss);
                }
                None => groups.push((w.clone(), vec![time.clone()], *loss)),
            }
        }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.1.len()));
    for (why, times, max) in &groups {
        let mut shown = times.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
        if times.len() > 8 {
            shown.push_str(&format!(" и ещё {}", times.len() - 8));
        }
        let peak = if why.starts_with("потери") { format!(", до {max:.0} %") } else { String::new() };
        out.push(format!("{why}: {} мин из {}{peak} — в {shown}.", times.len(), list.len()));
    }
    let hardware = bad.iter().any(|(_, _, w)| w.iter().any(|x| x.contains("процессор") || x.contains("видеокарта") || x.contains("память")));
    if !hardware {
        let server = bad.iter().any(|(_, _, w)| w.iter().any(|x| x.contains("тормозил")));
        out.push(if server { "Компьютер при этом работал ровно." } else { "Компьютер при этом работал ровно: дело только в сети." }.into());
    }
    out
}

/// Наша строка в autoexec.cfg: добавить или убрать, остальное содержимое не меняется.
pub fn edit_autoexec(text: &str, add: bool) -> String {
    let kept: Vec<&str> = text.lines().filter(|l| !l.contains(BIND_MARK)).collect();
    let mut t = kept.join("\r\n").trim_end_matches(['\r', '\n']).to_string();
    if add {
        if !t.is_empty() {
            t.push_str("\r\n");
        }
        t.push_str(BIND_LINE);
        t.push_str("\r\n");
    } else if !t.is_empty() {
        t.push_str("\r\n");
    }
    t
}

// ----- Сглаживание и клавиша F9 -----

fn csgo_dir(s: &Sys) -> Option<PathBuf> {
    // …\game\bin\win64\cs2.exe → …\game\csgo
    Some(s.cs2.as_ref()?.parent()?.parent()?.parent()?.join("csgo"))
}

/// Ставит cl_net_buffer_ticks во всех профилях. Исходные значения — в записи «tool.play».
pub fn set_buffer(e: &mut Engine, s: &Sys, ticks: u32) -> Res<usize> {
    e.begin(RECORD, "Запуск CS2: сглаживание и клавиша F9");
    let result = (|| -> Res<usize> {
        let mut n = 0;
        for user in s.steam_users() {
            let path = user.join(CONVARS);
            let Some(mut doc) = Vdf::read(&path) else { continue };
            if doc.keys(&["config", "convars"]).is_none() {
                continue;
            }
            let file = path.display().to_string();
            let key = ["config", "convars", "cl_net_buffer_ticks"];
            let current = doc.get(&key).unwrap_or_else(|| "0".into());
            if let Some(d) = e.data_mut("Old") {
                if !d.is_object() {
                    *d = json!({});
                }
                if d.get(&file).is_none() {
                    d[&file] = json!(current);
                }
            }
            if doc.set(&key, &ticks.to_string()) {
                e.write_file(&path, doc.text())?;
            }
            n += 1;
        }
        Ok(n)
    })();
    e.finish(Some("set"), result.is_ok(), true)?;
    result
}

/// Клавиша F9 переключает сглаживание 0 → 1 → 2. `false` — F9 уже занята в каком-нибудь профиле.
pub fn add_key(e: &mut Engine, s: &Sys) -> Res<bool> {
    let Some(dir) = csgo_dir(s) else { return Ok(false) };
    let path = dir.join(r"cfg\autoexec.cfg");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    if old.contains(BIND_LINE) {
        return Ok(true);
    }
    for user in s.steam_users() {
        let Ok(keys) = std::fs::read_to_string(user.join(r"730\local\cfg\cs2_user_keys_0_slot0.vcfg")) else { continue };
        let taken = keys.lines().any(|l| {
            let t = l.trim();
            t.starts_with("\"F9\"") && !t.contains("<unbound>") && !t.contains("cl_net_buffer_ticks")
        });
        if taken {
            return Ok(false);
        }
    }
    e.begin(RECORD, "Запуск CS2: сглаживание и клавиша F9");
    let r = e.write_file(&path, &edit_autoexec(&old, true));
    e.finish(Some("set"), r.is_ok(), true)?;
    r.map(|()| true)
}

/// Откат «tool.play»: исходное сглаживание и autoexec.cfg без нашей строки.
pub fn restore(e: &mut Engine, s: &Sys, rec: &Record) -> Res {
    if e.mode() != Mode::Test && crate::process_running("cs2.exe") {
        return Err("CS2 запущена. Изменение файлов доступно после выхода из игры.".into());
    }
    let old = rec.data.get("Old").and_then(Value::as_object).cloned().unwrap_or_default();
    for user in s.steam_users() {
        let path = user.join(CONVARS);
        let Some(v) = old.get(&path.display().to_string()).and_then(Value::as_str) else { continue };
        let Some(mut doc) = Vdf::read(&path) else { continue };
        if doc.set(&["config", "convars", "cl_net_buffer_ticks"], v) {
            e.write_file(&path, doc.text())?;
        }
    }
    if let Some(dir) = csgo_dir(s) {
        let path = dir.join(r"cfg\autoexec.cfg");
        if let Ok(text) = std::fs::read_to_string(&path)
            && text.contains(BIND_MARK)
        {
            let new = edit_autoexec(&text, false);
            if new.is_empty() { e.remove_path(&path)? } else { e.write_file(&path, &new)? }
        }
    }
    Ok(())
}

// ----- Игровой сеанс -----

fn active_wifi(s: &Sys) -> Option<String> {
    s.probe.as_ref()?.adapters.iter().find(|a| a.up && a.wifi).map(|a| a.name.clone())
}

fn set_idle(e: &mut Engine, value: u32) -> Res {
    let Some((scheme, _)) = e.active_scheme() else { return Ok(()) };
    let dc = e.power_value(&scheme, SUB_PROCESSOR, IDLE_DISABLE).map_or(0, |(_, dc)| dc);
    e.power_set(&scheme, &[PowerValue { sub: SUB_PROCESSOR, setting: IDLE_DISABLE, ac: value, dc }])?;
    e.power_activate(&scheme)
}

fn restore_command(s: &Value) -> Option<String> {
    let mut cmds = vec![];
    if let Some(old) = s.get("IdleOld").and_then(Value::as_u64) {
        cmds.push(format!("powercfg /setacvalueindex scheme_current sub_processor IDLEDISABLE {old}"));
        cmds.push("powercfg /setactive scheme_current".into());
    }
    if let Some(w) = s.get("Wifi").and_then(Value::as_str) {
        cmds.push(format!("netsh wlan set autoconfig enabled=yes interface=\"{w}\""));
    }
    (!cmds.is_empty()).then(|| format!("cmd.exe /c \"{}\"", cmds.join(" & ")))
}

/// Есть незавершённый сеанс: окно закрыли посреди игры.
pub fn session_pending(e: &Engine) -> bool {
    e.flag("GameSession").is_some_and(|v| !v.is_null())
}

/// Возвращает всё, что поменял сеанс. `false` — возвращать нечего.
pub fn session_restore(e: &mut Engine) -> Res<bool> {
    let Some(s) = e.flag("GameSession").cloned().filter(|v| !v.is_null()) else { return Ok(false) };
    if let Some(old) = s.get("IdleOld").and_then(Value::as_u64) {
        set_idle(e, old as u32)?;
    }
    if let Some(w) = s.get("Wifi").and_then(Value::as_str) {
        e.exec("netsh", &["wlan", "set", "autoconfig", "enabled=yes", &format!("interface={w}")])?;
    }
    for name in crate::engine::state::as_list(s.get("Services").unwrap_or(&Value::Null)).iter().filter_map(Value::as_str) {
        e.start_service(name)?;
    }
    e.delete_reg(RUN_ONCE, RUN_ONCE_NAME)?;
    e.set_flag("GameSession", None)?;
    e.log(Level::Ok, "Игровой сеанс: настройки возвращены");
    Ok(true)
}

pub fn session_start(e: &mut Engine, s: &Sys, opts: Options) -> Res {
    if session_pending(e) {
        session_restore(e)?;
    }
    let running: Vec<&str> = if !opts.services {
        vec![]
    } else if e.mode() == Mode::Test {
        SESSION_SERVICES[..2].to_vec()
    } else {
        SESSION_SERVICES.iter().copied().filter(|n| crate::sys::service_running(n) == Some(true)).collect()
    };
    let wifi = if opts.wifi { if e.mode() == Mode::Test { Some("Wi-Fi Test".to_string()) } else { active_wifi(s) } } else { None };
    let idle_old = if opts.idle { e.active_scheme().and_then(|(id, _)| e.power_value(&id, SUB_PROCESSOR, IDLE_DISABLE)).map(|(ac, _)| ac).or(Some(0)) } else { None };
    let flag = json!({ "Started": crate::engine::system::local_time(), "Services": running, "Wifi": wifi, "IdleOld": idle_old });
    // Сначала запоминаем, потом меняем: при любом сбое возврат знает всё
    e.set_flag("GameSession", Some(flag.clone()))?;
    if let Some(cmd) = restore_command(&flag) {
        e.set_reg(RUN_ONCE, RUN_ONCE_NAME, cmd.as_str())?;
    }
    for n in &running {
        e.stop_service(n)?;
    }
    if let Some(w) = &wifi {
        e.exec("netsh", &["wlan", "set", "autoconfig", "enabled=no", &format!("interface={w}")])?;
    }
    if opts.idle {
        set_idle(e, 1)?;
    }
    Ok(())
}

// ----- «Чёрный ящик» -----

/// Частота процессора в % от базовой — счётчик Windows «% Processor Performance».
struct CpuCounter {
    query: isize,
    counter: isize,
}

impl CpuCounter {
    fn new() -> Option<Self> {
        use windows_sys::Win32::System::Performance::{PdhAddEnglishCounterW, PdhCollectQueryData, PdhOpenQueryW};
        let path: Vec<u16> = r"\Processor Information(_Total)\% Processor Performance".encode_utf16().chain([0]).collect();
        let (mut q, mut c) = (0isize, 0isize);
        // SAFETY: путь завершается нулём; описатели запроса живут, пока жив объект.
        unsafe {
            if PdhOpenQueryW(std::ptr::null(), 0, &mut q as *mut isize as _) != 0 {
                return None;
            }
            if PdhAddEnglishCounterW(q as _, path.as_ptr(), 0, &mut c as *mut isize as _) != 0 {
                return None;
            }
            PdhCollectQueryData(q as _);
        }
        Some(Self { query: q, counter: c })
    }

    fn read(&self) -> Option<f64> {
        use windows_sys::Win32::System::Performance::{PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PdhCollectQueryData, PdhGetFormattedCounterValue};
        let mut v = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: описатели созданы в new(); значение заполняется функцией.
        unsafe {
            PdhCollectQueryData(self.query as _);
            (PdhGetFormattedCounterValue(self.counter as _, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut v) == 0).then_some(v.Anonymous.doubleValue)
        }
    }
}

impl Drop for CpuCounter {
    fn drop(&mut self) {
        // SAFETY: запрос открыт в new().
        unsafe { windows_sys::Win32::System::Performance::PdhCloseQuery(self.query as _) };
    }
}

fn free_memory_mb() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: размер структуры задан.
    unsafe { GlobalMemoryStatusEx(&mut m) };
    m.ullAvailPhys / (1 << 20)
}

/// Запрос A2S_INFO к серверу. Время включает и дорогу, и задержку самого сервера.
struct Server {
    addr: (Ipv4Addr, u16),
    sock: Option<UdpSocket>,
    challenge: Vec<u8>,
    name: String,
    map: String,
    streak: u32,
}

impl Server {
    fn request(&mut self) -> Option<(u32, String, String)> {
        if self.sock.is_none() {
            let s = UdpSocket::bind("0.0.0.0:0").ok()?;
            s.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
            s.connect(self.addr).ok()?;
            self.sock = Some(s);
        }
        let s = self.sock.as_ref()?;
        let mut buf = [0u8; 1400];
        // Опоздавшие ответы на прошлые запросы
        s.set_nonblocking(true).ok()?;
        while s.recv(&mut buf).is_ok() {}
        s.set_nonblocking(false).ok()?;
        for _ in 0..2 {
            let mut q = vec![0xFF, 0xFF, 0xFF, 0xFF, 0x54];
            q.extend(b"Source Engine Query\0");
            q.extend(&self.challenge);
            let clock = Instant::now();
            s.send(&q).ok()?;
            let n = s.recv(&mut buf).ok()?;
            let ms = clock.elapsed().as_millis() as u32;
            if n >= 9 && buf[4] == 0x41 {
                // Сервер просит повторить с кодом
                self.challenge = buf[5..9].to_vec();
                continue;
            }
            let (name, map, _) = parse_a2s(&buf[..n])?;
            return Some((ms, name, map));
        }
        None
    }
}

/// Текущая минута, пока она копится.
#[derive(Default)]
struct Acc {
    time: String,
    sent: [u32; 3],
    lost: [u32; 3],
    cpu: Vec<f64>,
    free: u64,
    srv_ms: Vec<u32>,
    srv_lost: u32,
    srv_name: String,
    temp: u32,
    slow: bool,
}

impl Acc {
    fn close(&self) -> Minute {
        let pct = |i: usize| if self.sent[i] > 0 { (1000.0 * f64::from(self.lost[i]) / f64::from(self.sent[i])).round() / 10.0 } else { 0.0 };
        let total = self.srv_ms.len() as u32 + self.srv_lost;
        let mut ms = self.srv_ms.clone();
        ms.sort_unstable();
        Minute {
            time: self.time.clone(),
            router: pct(0),
            isp: pct(1),
            valve: pct(2),
            cpu: if self.cpu.is_empty() { 0.0 } else { self.cpu.iter().sum::<f64>() / self.cpu.len() as f64 },
            gpu_temp: self.temp,
            gpu_slow: self.slow,
            free_mb: self.free,
            server: self.srv_name.clone(),
            server_loss: if total > 0 { (1000.0 * f64::from(self.srv_lost) / f64::from(total)).round() / 10.0 } else { 0.0 },
            server_ms: ms.get(ms.len().saturating_sub(1) / 2).copied().unwrap_or(0),
        }
    }
}

/// Что показывает окно во время матча.
#[derive(Clone, Debug, Default)]
pub struct Live {
    pub minutes: Vec<Minute>,
    pub seconds: u64,
    pub loss_now: f64,
    pub server: Option<String>,
}

fn now_hm() -> String {
    crate::engine::system::local_time()[11..16].to_string()
}

/// Пишет «чёрный ящик», пока игра запущена. `targets`: роутер, провайдер и релеи Valve.
pub fn watch(e: &mut Engine, s: &Sys, targets: &[(usize, Ipv4Addr)], live: &dyn Fn(&Live)) -> Vec<Minute> {
    let log_path = s.steam.as_ref().map(|p| p.join(r"logs\console_log.txt"));
    let start = minutes(&crate::engine::system::local_time().replace('T', " ")).unwrap_or(0);
    let mut log_pos = log_path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len().saturating_sub(1 << 20));
    let cpu = CpuCounter::new();
    let pending: std::sync::Arc<std::sync::Mutex<Vec<(usize, bool)>>> = Default::default();
    let mut out = Live::default();
    let mut acc = Acc { time: now_hm(), ..Acc::default() };
    let mut server: Option<Server> = None;
    let clock = Instant::now();
    let mut tick = 0u64;
    let mut minute_end = 60u64;
    while crate::process_running("cs2.exe") || e.mode() == Mode::Test && tick < 3 {
        for (kind, ip) in targets {
            let (p, kind, ip) = (std::sync::Arc::clone(&pending), *kind, *ip);
            std::thread::spawn(move || {
                let lost = !matches!(net::ping(ip, 128, 1000), Reply::Echo(_));
                if let Ok(mut v) = p.lock() {
                    v.push((kind, lost));
                }
            });
        }
        for (kind, lost) in pending.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default() {
            acc.sent[kind] += 1;
            acc.lost[kind] += u32::from(lost);
        }
        if tick.is_multiple_of(10)
            && let Some(path) = &log_path
            && let Ok(bytes) = std::fs::read(path)
        {
            if (bytes.len() as u64) < log_pos {
                log_pos = 0;
            }
            let text = String::from_utf8_lossy(&bytes[log_pos as usize..]).into_owned();
            log_pos = bytes.len() as u64;
            // Подключение по ссылке может само запустить игру: берём строки и за 10 минут до старта
            let found = server_from_log(&text, &stamp(start - 10));
            if let Some(addr) = found
                && server.as_ref().is_none_or(|s| s.addr != addr)
            {
                server = Some(Server { addr, sock: None, challenge: vec![], name: String::new(), map: String::new(), streak: 0 });
            }
        }
        if tick % 3 == 1
            && let Some(srv) = &mut server
        {
            match srv.request() {
                Some((ms, name, map)) => {
                    // Молчал, а ответил уже с другой картой — это смена карты, а не сбой
                    if srv.streak > 0 && !srv.map.is_empty() && srv.map != map {
                        acc.srv_lost = acc.srv_lost.saturating_sub(srv.streak);
                    }
                    (srv.streak, srv.map, srv.name) = (0, map, name);
                    acc.srv_ms.push(ms);
                    acc.srv_name = srv.name.clone();
                }
                // Ни разу не ответил — сервер запросы не принимает, не считаем
                None if !srv.name.is_empty() => {
                    srv.streak += 1;
                    acc.srv_lost += 1;
                    acc.srv_name = srv.name.clone();
                }
                None => {}
            }
        }
        if tick.is_multiple_of(10) {
            if let Some(v) = cpu.as_ref().and_then(CpuCounter::read) {
                acc.cpu.push(v);
            }
            acc.free = free_memory_mb();
            if s.has_nvidia()
                && let Ok(o) = e.query("nvidia-smi", &["--query-gpu=temperature.gpu,clocks_throttle_reasons.active", "--format=csv,noheader,nounits"])
                && let Some((t, r)) = o.text.lines().next().and_then(|l| l.split_once(','))
            {
                acc.temp = acc.temp.max(t.trim().parse().unwrap_or(0));
                // Нагрев: 0x08, 0x20, 0x40
                let reasons = u64::from_str_radix(r.trim().trim_start_matches("0x"), 16).unwrap_or(0);
                acc.slow |= reasons & 0x68 != 0;
            }
        }
        tick += 1;
        out.seconds = tick;
        out.loss_now = if acc.sent[2] > 0 { 100.0 * f64::from(acc.lost[2]) / f64::from(acc.sent[2]) } else { 0.0 };
        out.server = server.as_ref().map(|s| s.name.clone()).filter(|n| !n.is_empty());
        if clock.elapsed().as_secs() >= minute_end {
            out.minutes.push(acc.close());
            acc = Acc { time: now_hm(), ..Acc::default() };
            minute_end += 60;
        }
        live(&out);
        if let Some(wait) = Duration::from_secs(tick).checked_sub(clock.elapsed()) {
            std::thread::sleep(wait);
        }
    }
    if acc.sent[2] >= 60 {
        out.minutes.push(acc.close());
    }
    out.minutes
}

/// Журнал матча по минутам: %LOCALAPPDATA%\KazumaOptimizer\Sessions.
pub fn save_minutes(e: &Engine, list: &[Minute]) -> Option<PathBuf> {
    if list.is_empty() {
        return None;
    }
    let mut csv = String::from("\"Time\",\"Router\",\"Isp\",\"Valve\",\"Cpu\",\"GpuTemp\",\"GpuSlow\",\"FreeMb\",\"ServerName\",\"ServerLoss\",\"ServerMs\"\r\n");
    for m in list {
        csv.push_str(&format!(
            "\"{}\",\"{}\",\"{}\",\"{}\",\"{:.0}\",\"{}\",\"{}\",\"{}\",\"{}\",\"{}\",\"{}\"\r\n",
            m.time, m.router, m.isp, m.valve, m.cpu, m.gpu_temp, m.gpu_slow, m.free_mb, m.server.replace('"', "'"), m.server_loss, m.server_ms
        ));
    }
    let stamp = crate::engine::system::local_time().replace(':', "-").replace('T', "_");
    let name = format!(r"Sessions\{}.csv", &stamp[..16]);
    e.save_own(&name, &csv).ok().map(|()| e.own_dir().join(name))
}

/// Ход запуска для окна.
#[derive(Clone, Debug)]
pub enum Stage {
    Checking(netcheck::Progress),
    Checked { verdict: netcheck::Verdict, buffer: u32, why: String },
    Waiting,
    Playing(Live),
}

/// Итог запуска.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub buffer: Option<(u32, String)>,
    pub key: bool,
    pub minutes: Vec<Minute>,
    pub summary: Vec<String>,
    pub file: Option<PathBuf>,
    pub notes: Vec<String>,
}

pub fn run(e: &mut Engine, s: &Sys, opts: Options, stage: &dyn Fn(Stage)) -> Res<Report> {
    if s.cs2.is_none() && e.mode() != Mode::Test {
        return Err("CS2 не найдена в библиотеках Steam.".into());
    }
    let mut rep = Report::default();
    let mut targets: Vec<(usize, Ipv4Addr)> = vec![];
    let already = crate::process_running("cs2.exe");
    if opts.check {
        let out = netcheck::run(e, 20, &|p| stage(Stage::Checking(p)));
        let now = crate::engine::system::local_time().replace('T', " ");
        let (ticks, why) = buffer(out.verdict.loss, out.verdict.jitter, &out.history[..out.history.len().saturating_sub(1)], &now);
        stage(Stage::Checked { verdict: out.verdict.clone(), buffer: ticks, why: why.clone() });
        if already {
            rep.notes.push(format!("CS2 уже запущена. Файлы сохранены без изменений. Расчётная буферизация в тиках — {ticks}."));
        } else if e.mode() != Mode::ReadOnly {
            let n = set_buffer(e, s, ticks)?;
            rep.notes.push(format!("Сглаживание: {ticks} — {why}. Профилей: {n}."));
            rep.key = add_key(e, s)?;
            rep.notes.push(if rep.key { "F9 переключает буферизацию в игре по кругу — 0 → 1 → 2." } else { "F9 уже назначена. В консоли игры буферизацией управляет cl_net_buffer_ticks." }.into());
        }
        rep.buffer = Some((ticks, why));
        targets.extend(out.connection.gateway.map(|g| (0, g)));
        targets.extend(out.isp.map(|i| (1, i)));
        let mut relays: Vec<Ipv4Addr> = out.targets.first().map(|t| t.relays.iter().take(2).copied().collect()).unwrap_or_default();
        relays.extend(out.targets.iter().skip(1).take(2).filter_map(|t| t.relays.first().copied()));
        targets.extend(relays.into_iter().map(|r| (2, r)));
    }
    let session = (opts.services || opts.wifi || opts.idle) && e.mode() != Mode::ReadOnly;
    if session {
        session_start(e, s, opts)?;
    }
    let result = (|| -> Res {
        if !already {
            e.open_item("steam://rungameid/730", None)?;
        }
        stage(Stage::Waiting);
        let limit = Instant::now() + Duration::from_secs(240);
        while e.mode() != Mode::Test && !crate::process_running("cs2.exe") {
            if Instant::now() > limit {
                return Err("CS2 не запустилась за 4 минуты.".into());
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        rep.minutes = watch(e, s, &targets, &|l| stage(Stage::Playing(l.clone())));
        Ok(())
    })();
    if session && let Err(why) = session_restore(e) {
        e.log(Level::Error, format!("Игровой сеанс: не удалось вернуть настройки: {why}"));
    }
    result?;
    rep.summary = summary(&rep.minutes);
    rep.file = save_minutes(e, &rep.minutes);
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    fn h(time: &str, level: &str) -> HistoryRow {
        HistoryRow { time: time.into(), level: level.into(), ..HistoryRow::default() }
    }

    #[test]
    fn buffer_by_network_and_history() {
        assert_eq!(buffer(3.5, 0, &[], "2026-12-13 20:00").0, 2);
        assert_eq!(buffer(0.6, 0, &[], "2026-12-13 20:00").0, 1);
        assert_eq!(buffer(0.0, 5, &[h("2026-12-12 19:10", "warn")], "2026-12-13 20:00").0, 1, "в это же время вчера портилось");
        assert_eq!(buffer(0.0, 5, &[h("2026-12-12 14:00", "warn")], "2026-12-13 20:00").0, 0);
        assert_eq!(buffer(0.0, 5, &[h("2026-12-08 20:00", "bad")], "2026-12-13 20:00").0, 0, "старше трёх суток");
        assert_eq!(buffer(0.0, 5, &[h("2026-12-13 00:20", "bad")], "2026-12-13 23:55").0, 1, "через полночь");
        assert_eq!(minutes("1970-01-02 00:01"), Some(1441));
        for t in ["2026-12-13 18:05", "2024-02-29 00:00", "2027-01-01 23:59"] {
            assert_eq!(stamp(minutes(t).unwrap()), format!("{t}:00"));
        }
    }

    #[test]
    fn finds_server_in_steam_log() {
        let log = "[2026-12-13 18:00:00] ExecuteSteamURL: \"steam://rungameid/730//+connect%2045.136.205.10:27015\"\r\n\
                   [2026-12-13 18:20:00] ExecuteSteamURL: \"steam://connect/45.136.205.11:27016\"\r\n";
        assert_eq!(server_from_log(log, "2026-12-13 18:10:00"), Some(("45.136.205.11".parse().unwrap(), 27016)));
        assert_eq!(server_from_log(log, "2026-12-13 18:30:00"), None);
    }

    #[test]
    fn parses_a2s_info() {
        let mut b = vec![0xFF, 0xFF, 0xFF, 0xFF, 0x49, 17];
        for s in ["Cybershoke #1\u{1}", "de_mirage", "csgo", "Counter-Strike 2"] {
            b.extend(s.as_bytes());
            b.push(0);
        }
        b.extend([0xDA, 0x02, 9, 10, 0]);
        assert_eq!(parse_a2s(&b), Some(("Cybershoke #1".into(), "de_mirage".into(), 9)));
        assert_eq!(parse_a2s(&[0xFF, 0xFF, 0xFF, 0xFF, 0x41, 1, 2, 3, 4]), None);
    }

    #[test]
    fn summary_explains_bad_minutes() {
        let m = |time: &str, valve: f64, router: f64, cpu: f64| Minute { time: time.into(), valve, router, cpu, ..Minute::default() };
        let list = [m("18:00", 0.0, 0.0, 110.0), m("18:01", 5.0, 4.0, 110.0), m("18:02", 0.0, 0.0, 70.0), m("18:03", 3.0, 0.0, 112.0)];
        let s = summary(&list);
        assert_eq!(s[0], "Игра шла 4 мин.");
        assert!(s.iter().any(|l| l.starts_with("потери дома") && l.contains("18:01")));
        assert!(s.iter().any(|l| l.starts_with("процессор сбросил частоту") && l.contains("18:02")));
        assert_eq!(summary(&[m("18:00", 0.0, 0.0, 100.0)]).last().unwrap(), "Сеть, частоты, температура и память всё время были в норме.");
    }

    #[test]
    fn autoexec_keeps_foreign_lines() {
        let t = "exec my.cfg\r\nfps_max 400\r\n";
        let added = edit_autoexec(t, true);
        assert!(added.ends_with(&format!("{BIND_LINE}\r\n")) && added.starts_with("exec my.cfg"));
        assert_eq!(edit_autoexec(&edit_autoexec(&added, true), false), t);
        assert_eq!(edit_autoexec(&edit_autoexec("", true), false), "");
    }

    /// Сеанс сначала записывается, потом меняет; возврат убирает всё.
    #[test]
    fn session_is_recorded_before_changes_and_restored() {
        let mut sb = Sandbox::new();
        let s = Sys::sample();
        session_start(&mut sb.e, &s, Options { check: false, services: true, wifi: true, idle: false }).unwrap();
        assert!(session_pending(&sb.e));
        assert!(sb.e.reg_str(RUN_ONCE, RUN_ONCE_NAME).is_some_and(|c| c.contains("autoconfig enabled=yes")));
        let calls = sb.e.calls.join("\n");
        assert!(calls.contains("net stop WSearch /y") && calls.contains("enabled=no interface=Wi-Fi Test"), "{calls}");
        assert!(session_restore(&mut sb.e).unwrap());
        assert!(!session_pending(&sb.e) && sb.e.reg_str(RUN_ONCE, RUN_ONCE_NAME).is_none());
        assert!(sb.e.calls.iter().any(|c| c == "EXEC net start WSearch"));
        assert!(!session_restore(&mut sb.e).unwrap(), "второй раз возвращать нечего");
    }
}
