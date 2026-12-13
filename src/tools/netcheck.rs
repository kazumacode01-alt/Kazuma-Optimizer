//! Проверка интернета перед игрой (порт NetCheck.ps1): потери, пинг и скачки по всей цепочке —
//! роутер, провайдер, ближайший адрес, точки Valve — и путь по сетям. Только пинги и чтение.

use super::net::{self, Reply};
use crate::engine::Engine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Порог «плохо» — как у самой CS2 (2 %); скачок в один тик — 15,6 мс.
pub const LOSS_OK: f64 = 0.5;
pub const LOSS_BAD: f64 = 2.0;
pub const JITTER_WARN: u32 = 16;
pub const JITTER_BAD: u32 = 40;
const INTERVAL_MS: u64 = 400;
const TIMEOUT_MS: u32 = 1000;
pub const NEAR: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);
const HOME: &str = "Провайдер";
pub const HISTORY: &str = "netcheck.csv";
const PATH_FILE: &str = "netpath.json";

/// Понятные имена сетей по номеру AS.
const NETS: [(&str, &str); 21] = [
    ("32590", "Valve"), ("13335", "Cloudflare"), ("15169", "Google"), ("9198", "Казахтелеком"), ("50482", "Казахтелеком"),
    ("41798", "Транстелеком KZ"), ("9002", "RETN"), ("1299", "Arelion (Telia)"), ("3257", "GTT"), ("6453", "Tata"), ("4637", "Telstra"),
    ("3356", "Lumen"), ("174", "Cogent"), ("2914", "NTT"), ("6939", "Hurricane Electric"), ("12389", "Ростелеком"), ("20485", "ТТК"),
    ("3216", "Билайн"), ("8359", "МТС"), ("31133", "МегаФон"), ("21299", "Kar-Tel (Beeline KZ)"),
];

/// Точки Valve (Steam Datagram Relay), через которые CS2 идёт на серверы.
const CITIES: [(&str, &str); 28] = [
    ("sto", "Стокгольм"), ("sto2", "Стокгольм"), ("waw", "Варшава"), ("vie", "Вена"), ("fra", "Франкфурт"), ("ams", "Амстердам"),
    ("par", "Париж"), ("lhr", "Лондон"), ("mad", "Мадрид"), ("dxb", "Дубай"), ("bom2", "Мумбаи"), ("maa2", "Ченнаи"), ("sgp", "Сингапур"),
    ("hkg", "Гонконг"), ("tyo", "Токио"), ("seo", "Сеул"), ("syd", "Сидней"), ("jnb", "Йоханнесбург"), ("iad", "Вашингтон"),
    ("ord", "Чикаго"), ("atl", "Атланта"), ("dfw", "Даллас"), ("lax", "Лос-Анджелес"), ("sea", "Сиэтл"), ("gru", "Сан-Паулу"),
    ("scl", "Сантьяго"), ("lim", "Лима"), ("eze", "Буэнос-Айрес"),
];

/// Запас на случай, если Steam Web API не ответит (12.12.2026).
const FALLBACK: [(&str, &str); 10] = [
    ("sto", "162.254.198.41"), ("sto2", "155.133.252.37"), ("waw", "155.133.230.100"), ("vie", "146.66.155.66"), ("fra", "155.133.226.68"),
    ("ams", "155.133.248.36"), ("dxb", "185.25.183.163"), ("sgp", "103.10.124.116"), ("hkg", "103.28.54.163"), ("iad", "162.254.192.88"),
];

// ----- Расчёты -----

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub sent: usize,
    pub lost: usize,
    pub loss: f64,
    pub ping: Option<u32>,
    pub jitter: Option<u32>,
}

/// Статистика по ответам: время в мс или -1, если пакет потерян. Пинг — медиана, скачок — 95-й процентиль минус медиана.
pub fn stats(samples: &[i32]) -> Stats {
    let mut ok: Vec<u32> = samples.iter().filter(|s| **s >= 0).map(|s| *s as u32).collect();
    ok.sort_unstable();
    let sent = samples.len();
    let lost = sent - ok.len();
    let ping = (!ok.is_empty()).then(|| ok[(ok.len() - 1) / 2]);
    let jitter = ping.map(|p| ok[((ok.len() - 1) as f64 * 0.95).floor() as usize] - p);
    Stats { sent, lost, loss: if sent > 0 { 100.0 * lost as f64 / sent as f64 } else { 0.0 }, ping, jitter }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Region {
    pub name: String,
    pub stats: Stats,
}

/// Регион из нескольких релеев. Релей, который теряет намного больше соседа, — сбой самого релея
/// (игра возьмёт другой), а не интернета: он не учитывается.
pub fn region(name: &str, relays: &[Vec<i32>]) -> Region {
    let all: Vec<Stats> = relays.iter().map(|r| stats(r)).collect();
    let min = all.iter().map(|s| s.loss).fold(f64::INFINITY, f64::min);
    let mut used: Vec<&Stats> = all.iter().filter(|s| s.loss <= min + 15.0 && s.ping.is_some()).collect();
    if used.is_empty() {
        used = all.iter().collect();
    }
    let sent: usize = used.iter().map(|s| s.sent).sum();
    let lost: usize = used.iter().map(|s| s.lost).sum();
    let best = used.iter().min_by_key(|s| s.ping.unwrap_or(99_999));
    Region {
        name: name.into(),
        stats: Stats {
            sent,
            lost,
            loss: if sent > 0 { 100.0 * lost as f64 / sent as f64 } else { 100.0 },
            ping: best.and_then(|b| b.ping),
            jitter: best.and_then(|b| b.jitter),
        },
    }
}

#[derive(Clone, Debug, Default)]
pub struct Data {
    pub router: Option<Stats>,
    pub isp: Option<Stats>,
    pub near: Option<Stats>,
    pub regions: Vec<Region>,
    pub wifi: bool,
    pub wifi_signal: Option<u32>,
    pub down_mbps: f64,
    pub up_mbps: f64,
    pub game_running: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Level {
    #[default]
    Good,
    Warn,
    Bad,
}

impl Level {
    pub fn key(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Warn => "warn",
            Self::Bad => "bad",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cause {
    #[default]
    Ok,
    Offline,
    Valve,
    Home,
    Line,
    Isp,
    Far,
}

impl Cause {
    pub fn key(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Offline => "offline",
            Self::Valve => "valve",
            Self::Home => "home",
            Self::Line => "line",
            Self::Isp => "isp",
            Self::Far => "far",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Verdict {
    pub level: Level,
    pub title: String,
    pub cause: Cause,
    pub place: String,
    pub advice: Vec<String>,
    pub loss: f64,
    pub jitter: u32,
    pub best: Option<Region>,
    /// Сколько тиков сглаживания поставить в CS2.
    pub buffer: u32,
}

/// Вывод: можно ли играть, где теряется и что делать.
pub fn verdict(d: &Data) -> Verdict {
    let sent: usize = d.regions.iter().map(|r| r.stats.sent).sum();
    let lost: usize = d.regions.iter().map(|r| r.stats.lost).sum();
    let no_net = sent == 0 || lost == sent;
    let loss = if sent > 0 { 100.0 * lost as f64 / sent as f64 } else { 100.0 };
    let best = d.regions.iter().filter(|r| r.stats.ping.is_some()).min_by_key(|r| r.stats.ping).cloned();
    let jitter = best.as_ref().and_then(|b| b.stats.jitter).unwrap_or(0);
    let mut v = Verdict { loss, jitter, best: best.clone(), ..Verdict::default() };

    let near_dead = d.near.as_ref().is_some_and(|n| n.loss >= 100.0);
    if no_net && (near_dead || d.near.is_none()) {
        v.level = Level::Bad;
        v.cause = Cause::Offline;
        v.title = "Интернета нет".into();
        v.place = if d.router.as_ref().is_some_and(|r| r.loss < 100.0) { "Роутер отвечает, а дальше связи нет." } else { "Не отвечает даже роутер." }.into();
        v.advice = vec!["Проверьте кабель и перезагрузите роутер. Не помогло — звоните провайдеру.".into()];
        return v;
    }
    if no_net {
        v.level = Level::Bad;
        v.cause = Cause::Valve;
        v.title = "Серверы Valve не отвечают".into();
        v.place = "Интернет работает, но ни одна точка Valve не ответила: сбой у Valve или блокировка пингов по пути.".into();
        v.advice = vec!["Проверьте, заходит ли в сеть сам Steam, и повторите проверку через несколько минут.".into()];
        return v;
    }
    (v.level, v.title) = match () {
        () if loss >= LOSS_BAD || jitter >= JITTER_BAD => (Level::Bad, "Рейтинг лучше не играть".into()),
        () if loss >= LOSS_OK || jitter >= JITTER_WARN => (Level::Warn, "Играть можно, но возможны рывки".into()),
        () => (Level::Good, "Интернет в порядке, можно играть".into()),
    };
    v.buffer = if loss >= 3.0 || jitter >= JITTER_BAD { 2 } else { u32::from(v.level != Level::Good) };

    let lossy = loss >= LOSS_OK;
    let jumpy = jitter >= JITTER_WARN;
    let busy = !d.game_running && (d.down_mbps >= 10.0 || d.up_mbps >= 3.0);
    // Узел виноват, только если портит то же, что испорчено до Valve: роутеры часто лениво отвечают на пинг
    let bad = |n: &Option<Stats>| {
        n.as_ref().is_some_and(|n| n.loss < 100.0 && ((lossy && n.loss >= 1.0 && n.lost >= 2) || (jumpy && n.jitter.unwrap_or(0) >= JITTER_WARN)))
    };
    let mut advice = vec![];
    if v.level != Level::Good {
        if bad(&d.router) {
            v.cause = Cause::Home;
            v.place = "Проблема дома: связь портится уже между компьютером и роутером.".into();
            advice.push(if d.wifi {
                format!(
                    "Вы играете по Wi-Fi{}. Подключитесь кабелем или сядьте ближе к роутеру и включите 5 ГГц.",
                    d.wifi_signal.map(|s| format!(" (сигнал {s} %)")).unwrap_or_default()
                )
            } else {
                "Замените сетевой кабель, попробуйте другой порт роутера и перезагрузите роутер.".into()
            });
        } else if bad(&d.isp) {
            v.cause = Cause::Line;
            v.place = "Проблема между роутером и провайдером: линия или забитый канал.".into();
            advice.push("Остановите загрузки на других устройствах (телефоны, ТВ, облако) и перезагрузите роутер.".into());
            advice.push("Если не помогло — это линия провайдера: нужна заявка.".into());
        } else if lossy
            && (d.near.as_ref().is_some_and(|n| n.loss >= LOSS_OK && n.lost >= 2) || d.regions.iter().filter(|r| r.stats.loss >= LOSS_OK).count() * 2 > d.regions.len())
        {
            v.cause = Cause::Isp;
            v.place = "Дома всё чисто. Потери начинаются в сети провайдера или сразу за ней.".into();
            advice.push("Настройками компьютера это не исправить. Можно переподключить интернет в роутере (страница роутера → WAN/Интернет → отключить и подключить) и проверить ещё раз: программа покажет, изменился ли путь.".into());
            advice.push("Повторяется — отправьте провайдеру текст для поддержки (кнопка «Скопировать для провайдера»).".into());
        } else {
            v.cause = Cause::Far;
            v.place = "Дома всё чисто. Портится дальний путь до части серверов Valve.".into();
            advice.push("Попробуйте позже или другой регион: часто это перегрузка магистрали, и она проходит сама.".into());
        }
    }
    // Один регион заметно хуже остальных — советуем не его
    let worse: Vec<&str> = d.regions.iter().filter(|r| r.stats.loss >= loss + 3.0).map(|r| r.name.as_str()).collect();
    if !worse.is_empty() && worse.len() < d.regions.len() {
        advice.push(format!("Хуже остальных: {}. Этот регион лучше не выбирать.", worse.join(", ")));
    }
    if busy {
        advice.push(format!(
            "Сейчас что-то качает: приём {:.1}, отдача {:.1} Мбит/с. Закройте загрузки Steam, торренты, облако и повторите.",
            d.down_mbps, d.up_mbps
        ));
    }
    if v.buffer > 0 {
        advice.push(format!(
            "На это время в CS2: Настройки → Игра → «Буферизация для сглаживания джиттера и потери пакетов» → {} тик{} (добавит около {} мс задержки).",
            v.buffer,
            if v.buffer == 2 { "а" } else { "" },
            v.buffer * 16
        ));
    }
    if let Some(b) = &best
        && b.stats.ping.is_some_and(|p| p >= 100)
    {
        advice.push(format!("Пинг до ближайшего региона ({}) — {} мс: это расстояние и маршрут, а не потери.", b.name, b.stats.ping.unwrap_or(0)));
    }
    v.advice = advice;
    v
}

/// Внутренние адреса (дом, сеть провайдера, CGNAT 100.64.0.0/10): владельца в реестре у них нет.
pub fn is_private(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_private() || ip.is_loopback() || ip.is_link_local() || (o[0] == 100 && (64..=127).contains(&o[1]))
}

/// Имя сети из ответа реестра: «KAZTELECOM-AS - JSC Kazakhtelecom, KZ» → «JSC Kazakhtelecom».
pub fn net_name(asn: &str, raw: &str) -> String {
    if let Some((_, n)) = NETS.iter().find(|(a, _)| *a == asn) {
        return (*n).into();
    }
    let tail = raw.split_once(" - ").map_or(raw, |(_, t)| t).trim();
    let name = match tail.rsplit_once(',') {
        Some((n, cc)) if cc.trim().len() == 2 && cc.trim().bytes().all(|b| b.is_ascii_uppercase()) => n.trim(),
        _ => tail,
    };
    if name.is_empty() { format!("AS{asn}") } else { name.into() }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Hop {
    pub ttl: u32,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(skip)]
    pub net: Option<String>,
    #[serde(skip)]
    pub ms: Option<u32>,
    #[serde(skip)]
    pub stats: Option<Stats>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Path {
    pub kind: String,
    pub name: String,
    pub dest: String,
    #[serde(default, deserialize_with = "list")]
    pub chain: Vec<String>,
    #[serde(default, deserialize_with = "list")]
    pub hops: Vec<Hop>,
}

/// PowerShell пишет массив из одного элемента как сам элемент.
fn list<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    crate::engine::state::as_list(&v).into_iter().map(|x| serde_json::from_value(x).map_err(serde::de::Error::custom)).collect()
}

/// Путь как список сетей без повторов. Узлы без ответа и без известного владельца пропускаются.
pub fn chain(hops: &[Hop]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for n in hops.iter().filter_map(|h| h.net.clone()) {
        if out.last() != Some(&n) {
            out.push(n);
        }
    }
    out
}

/// Одна и та же дорога, если короткий список целиком входит в длинный по порядку:
/// узел, который в этот раз промолчал, — не смена пути.
pub fn same_chain(a: &[String], b: &[String]) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let mut i = 0;
    for x in long {
        if i < short.len() && short[i] == *x {
            i += 1;
        }
    }
    i == short.len()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PathState {
    /// Не с чем сравнить.
    #[default]
    First,
    Same,
    /// Те же сети, другие узлы — обычно балансировка внутри магистрали.
    Nodes,
    Networks,
}

#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub state: PathState,
    /// Имя направления, было, стало.
    pub changes: Vec<(String, Vec<String>, Vec<String>)>,
}

/// Сравниваются одинаковые адреса назначения.
pub fn compare_paths(old: &[Path], new: &[Path]) -> Comparison {
    let mut r = Comparison::default();
    for n in new {
        let Some(o) = old.iter().find(|o| o.dest == n.dest) else { continue };
        if r.state == PathState::First {
            r.state = PathState::Same;
        }
        if !same_chain(&o.chain, &n.chain) {
            r.state = PathState::Networks;
            r.changes.push((n.name.clone(), o.chain.clone(), n.chain.clone()));
            continue;
        }
        for h in &n.hops {
            let was = o.hops.iter().find(|x| x.ttl == h.ttl);
            if let (Some(a), Some(b)) = (was.and_then(|w| w.address.as_ref()), &h.address)
                && a != b
                && r.state == PathState::Same
            {
                r.state = PathState::Nodes;
            }
        }
    }
    r
}

/// С какого узла теряется: первый узел, после которого потери есть на всех отвечающих узлах до конца пути.
/// Потери только на одном узле посередине — это он сам лениво отвечает на пинг.
pub fn loss_point(hops: &[Hop], dest: &Stats) -> Option<usize> {
    if dest.lost < 5 || dest.loss < LOSS_BAD {
        return None;
    }
    let answering: Vec<(usize, &Stats)> = hops.iter().enumerate().filter_map(|(i, h)| h.stats.as_ref().filter(|s| s.loss < 100.0).map(|s| (i, s))).collect();
    let mut point = None;
    for (i, s) in answering.iter().rev() {
        if s.lost < 2 || s.loss < dest.loss / 3.0 {
            break;
        }
        point = Some(*i);
    }
    point
}

pub fn format_chain(chain: &[String]) -> String {
    std::iter::once("Дом").chain(chain.iter().map(String::as_str)).collect::<Vec<_>>().join(" → ")
}

/// Текст для поддержки провайдера: только адреса узлов и цифры, без внешнего IP и данных компьютера.
pub fn report(d: &Data, v: &Verdict, when: &str, isp: Option<&str>, paths: &[Path]) -> String {
    let f = |s: &Stats| format!("{} из {} ({:.1} %)", s.lost, s.sent, s.loss);
    let mut l = vec![format!("Здравствуйте. {when} теряются пакеты, подключение {}.", if d.wifi { "по Wi-Fi" } else { "по кабелю" })];
    if let Some(r) = d.router.as_ref().filter(|r| r.loss < 100.0) {
        l.push(format!("До роутера: потеряно {}.", f(r)));
    }
    if let (Some(s), Some(a)) = (d.isp.as_ref().filter(|s| s.loss < 100.0), isp) {
        l.push(format!("До вашего узла {a}: потеряно {}.", f(s)));
    }
    if let Some(n) = &d.near {
        l.push(format!("До {NEAR}: потеряно {}, пинг {} мс.", f(n), n.ping.unwrap_or(0)));
    }
    for r in &d.regions {
        l.push(format!("До серверов Valve, {}: потеряно {}, пинг {} мс.", r.name, f(&r.stats), r.stats.ping.unwrap_or(0)));
    }
    l.push(
        match v.cause {
            Cause::Isp => "Мой роутер и линия до вас чистые, потери начинаются дальше. Проверьте, пожалуйста, вашу сеть и внешние каналы.",
            Cause::Line => "Потери или скачки есть уже до вашего первого узла. Проверьте, пожалуйста, линию и порт.",
            _ => "Проверьте, пожалуйста, линию и внешние каналы.",
        }
        .into(),
    );
    // Конкретная просьба: у провайдера несколько внешних каналов, и Valve идёт не через тот же, что ближайший адрес
    let to_valve = paths.iter().find(|p| p.kind == "valve");
    let to_near = paths.iter().find(|p| p.kind == "near");
    if let Some(tv) = to_valve {
        l.push(format!("Путь до Valve (AS32590): {}.", tv.chain.join(" → ")));
        let first = |p: &Path| p.chain.iter().find(|c| *c != HOME).cloned();
        if let (Some(a), Some(b)) = (first(tv), to_near.and_then(first))
            && a != b
            && a != "Valve"
            && b != "Cloudflare"
        {
            l.push(format!("До {NEAR} вы отправляете трафик через {b}, а до Valve — через {a}. Можно ли направить трафик до AS32590 через {b}?"));
        }
    }
    l.join("\r\n")
}

// ----- История -----

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryRow {
    /// «2026-12-13 18:05».
    pub time: String,
    pub level: String,
    pub cause: String,
    pub loss: f64,
    pub ping: Option<u32>,
}

fn csv_fields(line: &str) -> Vec<String> {
    let mut out = vec![];
    let (mut cur, mut quoted, mut chars) = (String::new(), false, line.chars().peekable());
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// История проверок (совместима с файлом версии 2.x).
pub fn read_history(text: &str) -> Vec<HistoryRow> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(head) = lines.next() else { return vec![] };
    let cols = csv_fields(head.trim_start_matches('\u{feff}'));
    let at = |name: &str| cols.iter().position(|c| c == name);
    let (t, lv, ca, lo, pi) = (at("Time"), at("Level"), at("Cause"), at("LossPct"), at("PingMs"));
    lines
        .map(csv_fields)
        .map(|f| {
            let get = |i: Option<usize>| i.and_then(|i| f.get(i)).cloned().unwrap_or_default();
            HistoryRow { time: get(t), level: get(lv), cause: get(ca), loss: get(lo).parse().unwrap_or(0.0), ping: get(pi).parse().ok() }
        })
        .collect()
}

const HISTORY_HEAD: &str = "\"Time\",\"Level\",\"Cause\",\"LossPct\",\"PingMs\",\"JitterMs\",\"Region\",\"RouterLossPct\",\"IspLossPct\",\"NearLossPct\"\r\n";

fn history_line(when: &str, v: &Verdict, d: &Data) -> String {
    let pct = |s: &Option<Stats>| s.as_ref().map(|s| format!("{:.1}", s.loss)).unwrap_or_default();
    let fields = [
        when.to_string(),
        v.level.key().into(),
        v.cause.key().into(),
        format!("{:.1}", v.loss),
        v.best.as_ref().and_then(|b| b.stats.ping).map(|p| p.to_string()).unwrap_or_default(),
        v.jitter.to_string(),
        v.best.as_ref().map(|b| b.name.clone()).unwrap_or_default(),
        pct(&d.router),
        pct(&d.isp),
        pct(&d.near),
    ];
    fields.iter().map(|f| format!("\"{}\"", f.replace('"', "\"\""))).collect::<Vec<_>>().join(",") + "\r\n"
}

/// Сохранённый путь прошлой проверки (netpath.json, формат 2.x).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PathState2 {
    pub time: String,
    pub loss_pct: Option<f64>,
    pub ip: Option<String>,
    pub owners: BTreeMap<String, String>,
    #[serde(deserialize_with = "list")]
    pub paths: Vec<Path>,
}

// ----- Сбор данных -----

/// Пинги к нескольким адресам сразу. Ответ — время в мс или `None`.
fn alive(targets: &[Ipv4Addr]) -> HashMap<Ipv4Addr, u32> {
    let mut best: HashMap<Ipv4Addr, u32> = HashMap::new();
    for _ in 0..3 {
        let replies: Vec<(Ipv4Addr, Reply)> = std::thread::scope(|s| {
            let jobs: Vec<_> = targets.iter().map(|ip| s.spawn(move || (*ip, net::ping(*ip, 128, TIMEOUT_MS)))).collect();
            jobs.into_iter().filter_map(|j| j.join().ok()).collect()
        });
        for (ip, r) in replies {
            if let Reply::Echo(ms) = r {
                let e = best.entry(ip).or_insert(ms);
                *e = (*e).min(ms);
            }
        }
    }
    best
}

#[derive(Clone, Debug, Default)]
pub struct Connection {
    pub index: u32,
    pub name: String,
    pub gateway: Option<Ipv4Addr>,
    pub wifi: bool,
    pub signal: Option<u32>,
    pub speed_mbps: u64,
}

fn connection(e: &mut Engine) -> Connection {
    let mut c = Connection::default();
    let Some((gw, index)) = net::route(NEAR) else { return c };
    c.gateway = gw;
    c.index = index;
    if let Some(i) = net::interface(index) {
        (c.name, c.wifi, c.speed_mbps) = (i.name, i.wifi, i.speed_mbps);
    }
    if c.wifi
        && let Ok(out) = e.query("netsh", &["wlan", "show", "interfaces"])
    {
        c.signal = out.text.split(':').filter_map(|p| p.trim().strip_suffix('%').or_else(|| p.trim().split('%').next().filter(|_| p.contains('%')))).find_map(|n| n.trim().parse().ok());
    }
    c
}

/// Первый узел после роутера, который отвечает на обычный пинг.
fn isp_node(gateway: Option<Ipv4Addr>) -> Option<Ipv4Addr> {
    for ttl in 2..=4u8 {
        for _ in 0..2 {
            match net::ping(NEAR, ttl, 700) {
                Reply::Echo(_) => return None,
                Reply::Expired(addr) if Some(addr) == gateway => break,
                Reply::Expired(addr) => return alive(&[addr]).contains_key(&addr).then_some(addr),
                Reply::Lost => {}
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
pub struct Target {
    pub name: String,
    pub relays: Vec<Ipv4Addr>,
    pub ping: u32,
    pub trace: Ipv4Addr,
}

#[derive(Deserialize)]
struct SdrConfig {
    pops: BTreeMap<String, Pop>,
}

#[derive(Deserialize)]
struct Pop {
    #[serde(default)]
    relays: Vec<Relay>,
}

#[derive(Deserialize)]
struct Relay {
    ipv4: Option<String>,
}

fn city(code: &str) -> Option<&'static str> {
    CITIES.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
}

/// Четыре ближайших по пингу города Valve, до трёх релеев в каждом.
pub fn regions(e: &Engine) -> Vec<Target> {
    let mut relays: BTreeMap<String, Vec<Ipv4Addr>> = BTreeMap::new();
    let cfg = e.fetch("https://api.steampowered.com/ISteamApps/GetSDRConfig/v1/?appid=730", 8).and_then(|t| serde_json::from_str::<SdrConfig>(&t).ok());
    for (code, pop) in cfg.map(|c| c.pops).unwrap_or_default() {
        let ips: Vec<Ipv4Addr> = pop.relays.iter().filter_map(|r| r.ipv4.as_deref()?.parse().ok()).collect();
        if city(&code).is_some() && !ips.is_empty() {
            relays.insert(code, ips);
        }
    }
    if relays.len() < 5 {
        relays = FALLBACK.iter().map(|(c, ip)| ((*c).to_string(), vec![ip.parse().expect("адрес из списка")])).collect();
    }
    let mut cities: BTreeMap<&str, Vec<Ipv4Addr>> = BTreeMap::new();
    for (code, mut ips) in relays {
        ips.sort();
        // Сортировка — чтобы сравнивать одни и те же адреса от проверки к проверке
        cities.entry(city(&code).unwrap_or("?")).or_default().extend(ips.into_iter().take(2));
    }
    let all: Vec<Ipv4Addr> = cities.values().flatten().copied().collect();
    let ok = alive(&all);
    let mut list: Vec<Target> = cities
        .into_iter()
        .filter_map(|(name, ips)| {
            let mut live: Vec<Ipv4Addr> = ips.into_iter().filter(|ip| ok.contains_key(ip)).collect();
            live.sort_by_key(|ip| ok[ip]);
            live.truncate(3);
            let first = *live.first()?;
            let trace = *live.iter().min()?;
            Some(Target { name: name.into(), ping: ok[&first], relays: live, trace })
        })
        .collect();
    list.sort_by_key(|t| t.ping);
    list.truncate(4);
    list
}

/// Узлы до нескольких адресов сразу: пинги с ограниченным временем жизни, как tracert, но параллельно.
fn routes(goals: &[(String, String, Ipv4Addr)]) -> Vec<Path> {
    const MAX: u8 = 24;
    let mut found: Vec<BTreeMap<u8, Ipv4Addr>> = vec![BTreeMap::new(); goals.len()];
    let mut end: Vec<u8> = vec![MAX; goals.len()];
    for _ in 0..3 {
        let results: Vec<(usize, u8, Reply)> = std::thread::scope(|s| {
            let mut jobs = vec![];
            for (gi, (_, _, dest)) in goals.iter().enumerate() {
                for ttl in 1..=end[gi] {
                    if !found[gi].contains_key(&ttl) {
                        let dest = *dest;
                        jobs.push(s.spawn(move || (gi, ttl, net::ping(dest, ttl, TIMEOUT_MS))));
                    }
                }
            }
            jobs.into_iter().filter_map(|j| j.join().ok()).collect()
        });
        for (gi, ttl, r) in results {
            match r {
                Reply::Expired(a) => {
                    found[gi].insert(ttl, a);
                }
                Reply::Echo(_) => {
                    found[gi].insert(ttl, goals[gi].2);
                    end[gi] = end[gi].min(ttl);
                }
                Reply::Lost => {}
            }
        }
    }
    goals
        .iter()
        .enumerate()
        .map(|(gi, (kind, name, dest))| {
            let mut hops: Vec<Hop> = (1..=end[gi]).map(|ttl| Hop { ttl: u32::from(ttl), address: found[gi].get(&ttl).map(|a| a.to_string()), ..Hop::default() }).collect();
            // Дальше последнего ответившего узла — только молчание
            let last = hops.iter().rposition(|h| h.address.is_some());
            hops.truncate(last.map_or(0, |i| i + 1));
            Path { kind: kind.clone(), name: name.clone(), dest: dest.to_string(), hops, chain: vec![] }
        })
        .collect()
}

/// Владелец адреса — из открытого реестра Team Cymru по DNS; ответы запоминаются.
fn owner(ip: Ipv4Addr, cache: &mut BTreeMap<String, String>) -> Option<String> {
    if is_private(ip) {
        return None;
    }
    if let Some(n) = cache.get(&ip.to_string()) {
        return Some(n.clone());
    }
    let o = ip.octets();
    let txt = net::txt(&format!("{}.{}.{}.{}.origin.asn.cymru.com", o[3], o[2], o[1], o[0]))?;
    let asn = txt.split('|').next()?.split_whitespace().next()?.to_string();
    if !asn.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let raw = if NETS.iter().any(|(a, _)| *a == asn) { String::new() } else { net::txt(&format!("AS{asn}.asn.cymru.com")).and_then(|t| t.rsplit('|').next().map(|s| s.trim().to_string())).unwrap_or_default() };
    let name = net_name(&asn, &raw);
    cache.insert(ip.to_string(), name.clone());
    Some(name)
}

fn external_ip(e: &Engine) -> Option<Ipv4Addr> {
    let t = e.fetch(&format!("https://{NEAR}/cdn-cgi/trace"), 5)?;
    t.lines().find_map(|l| l.strip_prefix("ip=")?.trim().parse().ok())
}

/// Ход проверки для окна.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub phase: String,
    pub part: f32,
    pub loss: Option<f64>,
}

/// Всё, что показывает страница после проверки.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub data: Data,
    pub verdict: Verdict,
    pub connection: Connection,
    pub isp: Option<Ipv4Addr>,
    pub targets: Vec<Target>,
    pub paths: Vec<Path>,
    pub comparison: Comparison,
    pub since: String,
    pub previous_loss: Option<f64>,
    /// Внешний адрес наполовину скрыт: «95.56.x.x».
    pub external: Option<String>,
    pub external_net: Option<String>,
    pub ip_changed: bool,
    pub history: Vec<HistoryRow>,
    pub report: String,
    /// Путь до ближайшего города Valve: узлы с потерями.
    pub main: Option<Path>,
    pub loss_point: Option<usize>,
}

/// Проверка. `seconds` — сколько слать пинги; без прав администратора работает так же.
pub fn run(e: &mut Engine, seconds: u64, progress: &dyn Fn(Progress)) -> Outcome {
    let say = |phase: &str, part: f32, loss: Option<f64>| progress(Progress { phase: phase.into(), part, loss });
    say("Ищу роутер, узел провайдера и ближайшие серверы Valve", 0.0, None);
    let con = connection(e);
    let isp = isp_node(con.gateway);
    let targets = regions(e);

    say("Смотрю, какой дорогой идёт трафик", 0.0, None);
    let state: Option<PathState2> = e.read_own(PATH_FILE).and_then(|t| serde_json::from_str(&t).ok());
    let mut owners = state.as_ref().map(|s| s.owners.clone()).unwrap_or_default();
    let mut goals: Vec<(String, String, Ipv4Addr)> = targets.iter().map(|t| ("valve".to_string(), t.name.clone(), t.trace)).collect();
    goals.push(("near".into(), NEAR.to_string(), NEAR));
    let mut paths = routes(&goals);
    for p in &mut paths {
        for h in &mut p.hops {
            let Some(addr) = h.address.as_ref().and_then(|a| a.parse::<Ipv4Addr>().ok()) else { continue };
            if Some(addr) == con.gateway {
                continue;
            }
            h.net = if is_private(addr) { Some(HOME.into()) } else { owner(addr, &mut owners) };
        }
        p.chain = chain(&p.hops);
    }
    let ext = external_ip(e);
    let ext_net = ext.and_then(|ip| owner(ip, &mut owners));

    // Узлы по дороге к ближайшему городу проверяются вместе со всем остальным
    let main_index = paths.iter().position(|p| p.kind == "valve" && !p.hops.is_empty());
    if let Some(mi) = main_index {
        let dest: Ipv4Addr = paths[mi].dest.parse().unwrap_or(NEAR);
        std::thread::scope(|sc| {
            for h in paths[mi].hops.iter_mut().filter(|h| h.address.is_some()) {
                sc.spawn(move || {
                    for _ in 0..2 {
                        // У ответов «время жизни истекло» Windows не сообщает время — засекаем сами
                        let clock = Instant::now();
                        let r = net::ping(dest, h.ttl as u8, TIMEOUT_MS);
                        let ms = clock.elapsed().as_millis() as u32;
                        if r != Reply::Lost && h.ms.is_none_or(|m| ms < m) {
                            h.ms = Some(ms);
                        }
                    }
                });
            }
        });
    }

    // Основной замер: каждые 400 мс пинг к каждому адресу
    let mut addrs: Vec<(String, Ipv4Addr, u8)> = vec![];
    if let Some(g) = con.gateway {
        addrs.push(("router".into(), g, 128));
    }
    if let Some(i) = isp {
        addrs.push(("isp".into(), i, 128));
    }
    addrs.push(("near".into(), NEAR, 128));
    for t in &targets {
        for ip in &t.relays {
            addrs.push((format!("valve:{}", t.name), *ip, 128));
        }
    }
    let hop_base = addrs.len();
    if let Some(mi) = main_index {
        let dest: Ipv4Addr = paths[mi].dest.parse().unwrap_or(NEAR);
        for h in paths[mi].hops.iter().filter(|h| h.address.is_some()) {
            addrs.push((format!("hop:{}", h.ttl), dest, h.ttl as u8));
        }
    }
    let rounds = (seconds * 1000 / INTERVAL_MS).max(1) as usize;
    let results = Arc::new(Mutex::new(vec![vec![-2i32; rounds]; addrs.len()]));
    let bytes0 = net::interface(con.index);
    let clock = Instant::now();
    let valve: Vec<usize> = addrs.iter().enumerate().filter(|(_, a)| a.0.starts_with("valve:")).map(|(i, _)| i).collect();
    for round in 0..rounds {
        for (i, (kind, ip, ttl)) in addrs.iter().enumerate() {
            let (res, ip, ttl, hop) = (Arc::clone(&results), *ip, *ttl, kind.starts_with("hop:"));
            std::thread::spawn(move || {
                let v = match net::ping(ip, ttl, TIMEOUT_MS) {
                    Reply::Echo(ms) => ms as i32,
                    // Для узлов пути важен сам ответ, а не время
                    Reply::Expired(_) if hop => 0,
                    _ => -1,
                };
                if let Ok(mut r) = res.lock() {
                    r[i][round] = v;
                }
            });
        }
        if round % 3 == 0 {
            let r = results.lock().map(|r| r.clone()).unwrap_or_default();
            let done: Vec<i32> = valve.iter().flat_map(|i| r[*i].iter().copied().filter(|v| *v != -2)).collect();
            let lost = done.iter().filter(|v| **v < 0).count();
            let loss = (!done.is_empty()).then(|| 100.0 * lost as f64 / done.len() as f64);
            say("Проверка потерь", clock.elapsed().as_secs_f32() / seconds as f32, loss);
        }
        let next = Duration::from_millis((round as u64 + 1) * INTERVAL_MS);
        if let Some(wait) = next.checked_sub(clock.elapsed()) {
            std::thread::sleep(wait);
        }
    }
    std::thread::sleep(Duration::from_millis(u64::from(TIMEOUT_MS) + 300));
    let bytes1 = net::interface(con.index);
    let r: Vec<Vec<i32>> = results.lock().map(|r| r.clone()).unwrap_or_default().into_iter().map(|v| v.into_iter().map(|x| if x == -2 { -1 } else { x }).collect()).collect();

    let one = |kind: &str| addrs.iter().position(|a| a.0 == kind).map(|i| stats(&r[i]));
    let mut d = Data {
        router: one("router"),
        isp: one("isp"),
        near: one("near"),
        wifi: con.wifi,
        wifi_signal: con.signal,
        game_running: crate::process_running("cs2.exe"),
        ..Data::default()
    };
    d.regions = targets
        .iter()
        .map(|t| {
            let lists: Vec<Vec<i32>> = addrs.iter().enumerate().filter(|(_, a)| a.0 == format!("valve:{}", t.name)).map(|(i, _)| r[i].clone()).collect();
            region(&t.name, &lists)
        })
        .collect();
    if let Some(mi) = main_index {
        for (k, h) in (hop_base..).zip(paths[mi].hops.iter_mut().filter(|h| h.address.is_some())) {
            h.stats = Some(stats(&r[k]));
        }
    }
    if let (Some(a), Some(b)) = (&bytes0, &bytes1) {
        let s = (seconds as f64 + 1.3).max(1.0);
        d.down_mbps = (b.received.saturating_sub(a.received)) as f64 * 8.0 / s / 1e6;
        d.up_mbps = (b.sent.saturating_sub(a.sent)) as f64 * 8.0 / s / 1e6;
    }
    let v = verdict(&d);

    let now = crate::engine::system::local_time();
    let when = format!("{}.{}.{} {} (UTC{})", &now[8..10], &now[5..7], &now[..4], &now[11..16], crate::engine::system::utc_offset());
    let comparison = compare_paths(state.as_ref().map_or(&[][..], |s| &s.paths), &paths);
    let main = main_index.map(|i| paths[i].clone());
    let point = main.as_ref().and_then(|m| {
        let dest = addrs.iter().position(|a| a.1.to_string() == m.dest && a.0.starts_with("valve:")).map(|i| stats(&r[i]))?;
        loss_point(&m.hops, &dest)
    });

    // История: видно, в какое время интернет портится. Без сети путь не виден — прошлый не затираем
    let saved = PathState2 {
        time: format!("{}.{} {}", &now[8..10], &now[5..7], &now[11..16]),
        loss_pct: Some((v.loss * 100.0).round() / 100.0),
        ip: ext.map(|i| i.to_string()).or_else(|| state.as_ref().and_then(|s| s.ip.clone())),
        owners,
        paths: paths.iter().filter(|p| !p.hops.is_empty()).map(|p| Path { hops: p.hops.iter().filter(|h| h.address.is_some()).cloned().collect(), ..p.clone() }).collect(),
    };
    if !saved.paths.is_empty()
        && let Ok(json) = serde_json::to_string_pretty(&saved)
    {
        let _ = e.save_own(PATH_FILE, &json);
    }
    if e.read_own(HISTORY).is_none() {
        let _ = e.append_own(HISTORY, HISTORY_HEAD);
    }
    let _ = e.append_own(HISTORY, &history_line(&format!("{} {}", &now[..10], &now[11..16]), &v, &d));
    let history = read_history(&e.read_own(HISTORY).unwrap_or_default());

    Outcome {
        report: report(&d, &v, &when, isp.map(|i| i.to_string()).as_deref(), &paths),
        since: state.as_ref().map(|s| s.time.clone()).unwrap_or_default(),
        previous_loss: state.as_ref().and_then(|s| s.loss_pct),
        ip_changed: matches!((state.as_ref().and_then(|s| s.ip.as_deref()), ext), (Some(a), Some(b)) if a != b.to_string()),
        external: ext.map(|ip| format!("{}.{}.x.x", ip.octets()[0], ip.octets()[1])),
        external_net: ext_net,
        data: d,
        verdict: v,
        connection: con,
        isp,
        targets,
        paths,
        comparison,
        history,
        main,
        loss_point: point,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(sent: usize, lost: usize, ping: u32, jitter: u32) -> Stats {
        Stats { sent, lost, loss: 100.0 * lost as f64 / sent as f64, ping: Some(ping), jitter: Some(jitter) }
    }

    fn reg(name: &str, s: Stats) -> Region {
        Region { name: name.into(), stats: s }
    }

    #[test]
    fn stats_use_median_and_95th_percentile() {
        let s = stats(&[10, 12, -1, 11, 50, 11, 10, 13, 12, 11]);
        assert_eq!((s.sent, s.lost, s.ping), (10, 1, Some(11)));
        assert_eq!(s.jitter, Some(2));
        assert_eq!(stats(&[-1, -1]).ping, None);
    }

    #[test]
    fn broken_relay_is_ignored() {
        let r = region("Стокгольм", &[vec![30; 100], [vec![-1; 40], vec![31; 60]].concat()]);
        assert_eq!(r.stats.lost, 0, "сбой одного релея — не потери интернета");
        assert_eq!(r.stats.ping, Some(30));
    }

    #[test]
    fn verdict_finds_the_guilty_part() {
        let clean = st(150, 0, 2, 1);
        let lossy = st(150, 9, 40, 5);
        let d = Data { router: Some(clean.clone()), isp: Some(clean.clone()), near: Some(st(150, 6, 20, 2)), regions: vec![reg("Стокгольм", lossy.clone()), reg("Франкфурт", lossy.clone())], ..Data::default() };
        let v = verdict(&d);
        assert_eq!((v.level, v.cause, v.buffer), (Level::Bad, Cause::Isp, 2));
        let d = Data { router: Some(st(150, 9, 3, 30)), wifi: true, wifi_signal: Some(40), ..d };
        let v = verdict(&d);
        assert_eq!(v.cause, Cause::Home);
        assert!(v.advice[0].contains("Wi-Fi (сигнал 40 %)"));
        let ok = verdict(&Data { regions: vec![reg("Стокгольм", st(150, 0, 35, 3))], near: Some(clean.clone()), ..Data::default() });
        assert_eq!((ok.level, ok.buffer), (Level::Good, 0));
        let off = verdict(&Data { near: Some(st(10, 10, 0, 0)), regions: vec![reg("Стокгольм", Stats { sent: 10, lost: 10, loss: 100.0, ping: None, jitter: None })], ..Data::default() });
        assert_eq!(off.cause, Cause::Offline);
    }

    #[test]
    fn paths_and_names() {
        assert_eq!(net_name("9198", ""), "Казахтелеком");
        assert_eq!(net_name("64496", "EXAMPLE-AS - Example Net LLC, US"), "Example Net LLC");
        assert!(is_private("100.72.1.1".parse().unwrap()) && is_private("192.168.0.1".parse().unwrap()) && !is_private("8.8.8.8".parse().unwrap()));
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(same_chain(&v(&["Провайдер", "RETN", "Valve"]), &v(&["Провайдер", "Valve"])));
        assert!(!same_chain(&v(&["Провайдер", "RETN", "Valve"]), &v(&["Провайдер", "Telia", "Valve"])));
        let p = |dest: &str, chain: &[&str], addr: &str| Path { kind: "valve".into(), name: "Стокгольм".into(), dest: dest.into(), chain: v(chain), hops: vec![Hop { ttl: 3, address: Some(addr.into()), ..Hop::default() }] };
        assert_eq!(compare_paths(&[], &[p("1.2.3.4", &["A"], "x")]).state, PathState::First);
        assert_eq!(compare_paths(&[p("1.2.3.4", &["A"], "x")], &[p("1.2.3.4", &["A"], "x")]).state, PathState::Same);
        assert_eq!(compare_paths(&[p("1.2.3.4", &["A"], "x")], &[p("1.2.3.4", &["A"], "y")]).state, PathState::Nodes);
        assert_eq!(compare_paths(&[p("1.2.3.4", &["A", "B"], "x")], &[p("1.2.3.4", &["A", "C"], "x")]).state, PathState::Networks);
    }

    #[test]
    fn loss_point_needs_losses_till_the_end() {
        let h = |loss: usize| Hop { ttl: 1, address: Some("x".into()), stats: Some(st(100, loss, 5, 1)), ..Hop::default() };
        let dest = st(100, 10, 40, 5);
        assert_eq!(loss_point(&[h(0), h(30), h(0), h(9), h(10)], &dest), Some(3));
        assert_eq!(loss_point(&[h(0), h(0)], &st(100, 1, 40, 5)), None);
    }

    #[test]
    fn history_reads_version_2_file() {
        let text = "\u{feff}\"Time\",\"Level\",\"Cause\",\"LossPct\",\"PingMs\"\r\n\"2026-12-12 21:05\",\"warn\",\"isp\",\"1.3\",\"41\"\r\n";
        let h = read_history(text);
        assert_eq!(h, vec![HistoryRow { time: "2026-12-12 21:05".into(), level: "warn".into(), cause: "isp".into(), loss: 1.3, ping: Some(41) }]);
        let line = history_line("2026-12-13 10:00", &Verdict { loss: 0.5, ..Verdict::default() }, &Data::default());
        assert_eq!(read_history(&format!("{HISTORY_HEAD}{line}"))[0].loss, 0.5);
    }

    #[test]
    fn report_has_no_personal_data() {
        let d = Data { near: Some(st(150, 6, 20, 2)), regions: vec![reg("Стокгольм", st(150, 9, 40, 5))], ..Data::default() };
        let v = verdict(&d);
        let paths = vec![
            Path { kind: "valve".into(), name: "Стокгольм".into(), dest: "x".into(), chain: vec!["Провайдер".into(), "RETN".into(), "Valve".into()], hops: vec![] },
            Path { kind: "near".into(), name: "1.1.1.1".into(), dest: "1.1.1.1".into(), chain: vec!["Провайдер".into(), "Транстелеком KZ".into(), "Cloudflare".into()], hops: vec![] },
        ];
        let t = report(&d, &v, "13.12.2026 18:00 (UTC+05:00)", Some("10.0.0.1"), &paths);
        assert!(t.contains("через Транстелеком KZ, а до Valve — через RETN"));
        assert!(!t.contains("x.x"));
    }
}

#[cfg(test)]
mod live {
    /// Только пинги: `cargo test --lib netcheck::live -- --ignored --nocapture`.
    #[test]
    #[ignore = "пингует настоящую сеть"]
    fn check_this_network() {
        let mut e = crate::engine::Engine::new(crate::engine::Mode::ReadOnly, crate::engine::Engine::default_data_dir()).unwrap();
        let t = std::time::Instant::now();
        let out = super::run(&mut e, 10, &|p| println!("{} {:.0}% {:?}", p.phase, p.part * 100.0, p.loss));
        println!("за {:?}", t.elapsed());
        println!("{:?}\n{:?}", out.connection, out.isp);
        println!("{:?} {} / {}", out.verdict.level, out.verdict.title, out.verdict.place);
        for r in &out.data.regions {
            println!("{}: {:?}", r.name, r.stats);
        }
        println!("роутер {:?}\nближний {:?}", out.data.router, out.data.near);
        for p in &out.paths {
            println!("{} {}: {}", p.kind, p.name, super::format_chain(&p.chain));
        }
        println!("{:?} с {} / внешний {:?} {:?}", out.comparison.state, out.since, out.external, out.external_net);
        println!("история: {}", out.history.len());
    }
}
