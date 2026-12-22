//! Состояние защиты и обновлений: Защитник, Центр обновления, драйверы, брандмауэр и SmartScreen.
//!
//! Только чтение. Реестр и службы читаются при каждом обновлении карточек и работают в любом режиме
//! загрузки, в том числе в безопасном. Отчёт Microsoft Defender, задачи планировщика и последнее
//! обновление приходят из общего запроса PowerShell (`sys::Probe`).

use crate::catalog::{self, State};
use crate::engine::{Engine, Mode};
use crate::sys::Sys;
use serde::{Deserialize, Deserializer, de::DeserializeOwned};

// ----- Данные из PowerShell -----

/// Get-MpComputerStatus.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MpStatus {
    pub service: bool,
    pub antivirus: bool,
    pub antispyware: bool,
    pub real_time: bool,
    pub behavior: bool,
    pub ioav: bool,
    pub on_access: bool,
    pub nis: bool,
    pub tamper: Option<bool>,
    pub mode: String,
    pub product: String,
    pub engine: String,
    pub signature: String,
    pub signature_date: String,
    pub signature_age: Option<i64>,
    pub quick_scan_age: Option<i64>,
    pub full_scan_age: Option<i64>,
}

/// Get-MpPreference.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MpPrefs {
    pub maps: Option<i64>,
    pub samples: Option<i64>,
    pub pua: Option<i64>,
    pub folders: Option<i64>,
    pub network: Option<i64>,
    pub realtime_off: Option<bool>,
}

/// Антивирус из Центра безопасности Windows.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AvProduct {
    pub name: String,
    pub state: i64,
}

impl AvProduct {
    /// productState: биты 12–13 — включена ли защита.
    pub fn enabled(&self) -> bool {
        (self.state >> 12) & 0x3 == 1
    }

    pub fn is_defender(&self) -> bool {
        self.name.contains("Defender")
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TaskState {
    pub path: String,
    /// Ready, Running, Disabled, Queued.
    pub state: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Hotfix {
    pub id: String,
    /// ГГГГ-ММ-ДД.
    pub date: String,
}

/// Список из ответа PowerShell 5.1: null, один объект или {"value": [...]}.
pub fn list<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(crate::engine::state::as_list(&v).into_iter().filter_map(|x| serde_json::from_value(x).ok()).collect())
}

// ----- Отчёт -----

/// Тон значения: зелёный — работает, нейтральный — выключено выбором, жёлтый — неполное состояние.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tone {
    Bad,
    Warn,
    Good,
    Off,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub label: String,
    pub value: String,
    pub tone: Tone,
    /// Имя службы, путь реестра или пояснение мелким шрифтом.
    pub hint: String,
}

fn fact(label: impl Into<String>, value: impl Into<String>, tone: Tone, hint: impl Into<String>) -> Fact {
    Fact { label: label.into(), value: value.into(), tone, hint: hint.into() }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub title: &'static str,
    pub facts: Vec<Fact>,
    /// Пояснение под таблицей.
    pub note: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub id: &'static str,
    pub title: &'static str,
    /// Коротко: «Активен», «Отключено».
    pub state: String,
    pub tone: Tone,
    /// Что это значит — одна-две фразы.
    pub summary: String,
    /// Главные признаки для шапки панели.
    pub badges: Vec<(String, Tone)>,
    pub groups: Vec<Group>,
    /// Карточка каталога с действиями.
    pub tweak: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub panels: Vec<Panel>,
    /// Отчёт PowerShell получен (без него часть сведений — только из реестра).
    pub live: bool,
    /// Все службы и драйверы антивируса отключены. Пассивный режим рядом с другим антивирусом сюда не входит.
    pub defender_off: bool,
}

impl Report {
    pub fn panel(&self, id: &str) -> Option<&Panel> {
        self.panels.iter().find(|p| p.id == id)
    }

    /// Текст для буфера обмена.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for p in &self.panels {
            out += &format!("== {}: {} ==\n{}\n", p.title, p.state, p.summary);
            for g in &p.groups {
                out += &format!("-- {}\n", g.title);
                for f in &g.facts {
                    let hint = if f.hint.is_empty() { String::new() } else { format!(" ({})", f.hint) };
                    out += &format!("   {}: {}{hint}\n", f.label, f.value);
                }
                if !g.note.is_empty() {
                    out += &format!("   {}\n", g.note);
                }
            }
            out.push('\n');
        }
        out
    }
}

// ----- Службы -----

fn start_label(start: u32, delayed: bool) -> &'static str {
    match start {
        0 => "при загрузке",
        1 => "системная",
        2 if delayed => "автоматически (отложенно)",
        2 => "автоматически",
        3 => "вручную",
        4 => "отключена",
        _ => "неизвестно",
    }
}

/// Служба или драйвер: тип запуска и работает ли сейчас.
fn service_fact(e: &Engine, s: &Sys, name: &str, label: &str) -> Fact {
    let Some(cfg) = e.service(name) else {
        return fact(label, "нет в системе", Tone::Unknown, name);
    };
    let start = start_label(cfg.start, cfg.delayed);
    let running = e.service_running(name);
    let now = match running {
        Some(true) => " · работает",
        Some(false) => " · остановлена",
        None => "",
    };
    let tone = match (cfg.start, running) {
        (4, _) => Tone::Off,
        (_, Some(true)) => Tone::Good,
        // В безопасном режиме службы безопасности не запускаются
        _ if s.safe_mode => Tone::Unknown,
        (0..=2, Some(false)) => Tone::Warn,
        _ => Tone::Unknown,
    };
    fact(label, format!("{start}{now}"), tone, name)
}

fn disabled(e: &Engine, name: &str) -> bool {
    e.service(name).is_some_and(|c| c.start == 4)
}

// ----- Защитник -----

const WD_POLICY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender";
const WD_POLICY_RTP: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Real-Time Protection";
const WD_POLICY_SPYNET: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Spynet";
const WD: &str = r"HKLM\SOFTWARE\Microsoft\Windows Defender";
const WD_RTP: &str = r"HKLM\SOFTWARE\Microsoft\Windows Defender\Real-Time Protection";
const WD_FEATURES: &str = r"HKLM\SOFTWARE\Microsoft\Windows Defender\Features";

/// Службы и драйверы, без которых антивирус не работает.
pub const DEFENDER_CORE: [(&str, &str); 5] = [
    ("WinDefend", "Служба антивируса"),
    ("WdFilter", "Драйвер мини-фильтра"),
    ("WdBoot", "Драйвер ранней загрузки"),
    ("WdNisSvc", "Служба проверки сети"),
    ("WdNisDrv", "Драйвер проверки сети"),
];

/// Остальные службы «Безопасности Windows».
const DEFENDER_EXTRA: [(&str, &str); 7] = [
    ("SecurityHealthService", "Служба «Безопасность Windows»"),
    ("wscsvc", "Центр безопасности"),
    ("Sense", "Defender for Endpoint"),
    ("MDCoreSvc", "Defender Core Service"),
    ("webthreatdefsvc", "Защита от веб-угроз"),
    ("SgrmBroker", "System Guard"),
    ("MsSecFlt", "Фильтр Microsoft Security"),
];

/// Все службы и драйверы антивируса, которые есть в системе, отключены.
pub fn defender_off(e: &Engine) -> bool {
    let mut found = DEFENDER_CORE.iter().filter(|(n, _)| e.service(n).is_some()).peekable();
    found.peek().is_some() && found.all(|(n, _)| disabled(e, n))
}

/// Короткий статус Защитника для карточки каталога: по сводке отчёта Get-MpComputerStatus и службам.
pub fn defender_short(e: &Engine, s: &Sys) -> &'static str {
    let off = DEFENDER_CORE.iter().filter(|(n, _)| disabled(e, n)).count();
    match s.probe.as_ref().and_then(|p| p.defender_healthy) {
        _ if s.safe_mode && off == DEFENDER_CORE.len() => "безопасный режим, отключён",
        _ if s.safe_mode && off > 0 => "безопасный режим, частично",
        _ if s.safe_mode => "безопасный режим",
        Some(true) => "активен",
        _ if off == DEFENDER_CORE.len() || disabled(e, "WinDefend") => "отключён",
        Some(false) => "не все компоненты активны",
        None => "нет данных",
    }
}

fn on_off(v: bool) -> (&'static str, Tone) {
    if v { ("включено", Tone::Good) } else { ("выключено", Tone::Off) }
}

fn days(n: Option<i64>) -> Option<String> {
    let n = n.filter(|d| (0..10_000).contains(d))?;
    Some(match n {
        0 => "сегодня".into(),
        1 => "вчера".into(),
        n => format!("{n} дн. назад"),
    })
}

/// «2026-12-11T22:10» → «11.12.2026 22:10».
fn date(iso: &str) -> String {
    let (d, t) = iso.split_once('T').unwrap_or((iso, ""));
    let mut p = d.split('-');
    match (p.next(), p.next(), p.next()) {
        (Some(y), Some(m), Some(day)) if !day.is_empty() => format!("{day}.{m}.{y}{}", if t.is_empty() { String::new() } else { format!(" {}", &t[..t.len().min(5)]) }),
        _ => iso.to_string(),
    }
}

/// Значения политики: показываются только заданные.
fn policies(e: &Engine, list: &[(&str, &str, &str, u32)]) -> Vec<Fact> {
    list.iter()
        .filter_map(|(path, name, label, blocking)| {
            let v = e.reg(path, name)?;
            let on = v.as_u32() == Some(*blocking);
            let shown = if on { format!("да ({v})") } else { format!("нет ({v})") };
            Some(fact(*label, shown, if on { Tone::Off } else { Tone::Unknown }, format!(r"{path}\{name}")))
        })
        .collect()
}

fn defender(e: &Engine, s: &Sys) -> Panel {
    let probe = s.probe.as_ref();
    let mp = probe.and_then(|p| p.mp.as_ref()).filter(|_| !s.safe_mode);
    let prefs = probe.and_then(|p| p.mp_prefs.as_ref()).filter(|_| !s.safe_mode);
    let core_off: Vec<&str> = DEFENDER_CORE.iter().filter(|(n, _)| disabled(e, n)).map(|(_, l)| *l).collect();
    let others: Vec<&crate::health::AvProduct> = probe.map(|p| p.antivirus.iter().filter(|a| !a.is_defender()).collect()).unwrap_or_default();
    let other_active = others.iter().find(|a| a.enabled()).map(|a| a.name.clone());
    let tamper_reg = e.reg_u32(WD_FEATURES, "TamperProtection");
    let tamper = mp.and_then(|m| m.tamper).or(tamper_reg.map(|v| v == 5 || v == 1));
    let policy_off = e.reg_u32(WD_POLICY, "DisableAntiSpyware") == Some(1) || e.reg_u32(WD_POLICY_RTP, "DisableRealtimeMonitoring") == Some(1);

    let all = DEFENDER_CORE.len();
    let (state, tone, summary): (String, Tone, String) = if s.safe_mode {
        match core_off.len() {
            n if n == all => ("Отключён".into(), Tone::Off, "Безопасный режим: Защитник не запускается. Службы и драйверы антивируса отключены и при обычной загрузке.".into()),
            0 => ("Безопасный режим".into(), Tone::Unknown, "В безопасном режиме Защитник не запускается. При обычной загрузке службы и драйверы антивируса запустятся.".into()),
            _ => ("Частично отключён".into(), Tone::Warn, format!("Безопасный режим. Отключены: {}. Остальные компоненты запустятся при обычной загрузке.", core_off.join(", ").to_lowercase())),
        }
    } else if let Some(m) = mp {
        let passive = m.mode.to_lowercase().contains("passive");
        let mut off: Vec<&str> = vec![];
        for (on, name) in [(m.behavior, "поведенческий анализ"), (m.ioav, "проверка загрузок"), (m.on_access, "проверка при доступе"), (m.nis, "проверка сети")] {
            if !on {
                off.push(name);
            }
        }
        match () {
            () if passive => ("Пассивный режим".into(), Tone::Off, format!("Основная защита — {}. Защитник выполняет только плановые проверки.", other_active.unwrap_or_else(|| "другой антивирус".into()))),
            () if m.service && m.antivirus && m.real_time && off.is_empty() => ("Активен".into(), Tone::Good, "Служба антивируса работает, защита в реальном времени включена.".into()),
            () if m.service && m.antivirus && m.real_time => ("Активен".into(), Tone::Good, format!("Защита в реальном времени включена. Выключено: {}.", off.join(", "))),
            () if m.service && m.antivirus => ("Реальное время выключено".into(), Tone::Warn, "Служба антивируса работает, но защита в реальном времени выключена.".into()),
            () if !core_off.is_empty() => ("Отключён".into(), Tone::Off, format!("Отключены: {}.", core_off.join(", ").to_lowercase())),
            () => ("Отключён".into(), Tone::Off, "Служба антивируса не работает.".into()),
        }
    } else {
        let running = e.service_running("WinDefend");
        match () {
            () if core_off.len() == all => ("Отключён".into(), Tone::Off, "Службы и драйверы антивируса отключены.".into()),
            () if !core_off.is_empty() => ("Частично отключён".into(), Tone::Warn, format!("Отключены: {}.", core_off.join(", ").to_lowercase())),
            () if disabled(e, "WinDefend") || running == Some(false) => ("Не запущен".into(), Tone::Warn, "Служба антивируса WinDefend не работает.".into()),
            () if policy_off => ("Отключён политикой".into(), Tone::Off, "Групповая политика выключает антивирус или защиту в реальном времени.".into()),
            () => ("Нет данных".into(), Tone::Unknown, "Отчёт Microsoft Defender ещё не получен. Службы показаны по реестру.".into()),
        }
    };

    let mut badges = vec![];
    if let Some(m) = mp {
        let (v, t) = on_off(m.real_time);
        badges.push((format!("Реальное время: {v}"), t));
        if let Some(age) = days(m.signature_age) {
            badges.push((format!("Сигнатуры: {age}"), if m.signature_age.unwrap_or(0) > 7 { Tone::Warn } else { Tone::Good }));
        }
    }
    if let Some(t) = tamper {
        badges.push((format!("Защита от подделки: {}", if t { "вкл" } else { "выкл" }), if t { Tone::Good } else { Tone::Off }));
    }
    if s.safe_mode {
        badges.push(("Безопасный режим".into(), Tone::Unknown));
    }

    let mut groups = vec![];
    // Компоненты по отчёту
    let mut comp = vec![];
    if let Some(m) = mp {
        for (label, on, hint) in [
            ("Антивирус", m.antivirus, "AntivirusEnabled"),
            ("Защита в реальном времени", m.real_time, "RealTimeProtectionEnabled"),
            ("Поведенческий анализ", m.behavior, "BehaviorMonitorEnabled"),
            ("Проверка загрузок и вложений", m.ioav, "IoavProtectionEnabled"),
            ("Проверка файлов при доступе", m.on_access, "OnAccessProtectionEnabled"),
            ("Проверка сетевого трафика", m.nis, "NISEnabled"),
            ("Защита от шпионских программ", m.antispyware, "AntispywareEnabled"),
        ] {
            let (v, t) = on_off(on);
            comp.push(fact(label, v, t, hint));
        }
    }
    if let Some(p) = prefs {
        let maps = match p.maps {
            Some(0) => ("выключена", Tone::Off),
            Some(1) => ("базовая", Tone::Good),
            Some(2) => ("расширенная", Tone::Good),
            _ => ("нет данных", Tone::Unknown),
        };
        comp.push(fact("Облачная защита (MAPS)", maps.0, maps.1, "MAPSReporting"));
        let samples = match p.samples {
            Some(0) => ("спрашивать", Tone::Good),
            Some(1) => ("безопасные образцы", Tone::Good),
            Some(2) => ("не отправлять", Tone::Off),
            Some(3) => ("все образцы", Tone::Good),
            _ => ("нет данных", Tone::Unknown),
        };
        comp.push(fact("Отправка образцов", samples.0, samples.1, "SubmitSamplesConsent"));
        let mode = |v: Option<i64>| match v {
            Some(1) => ("включено", Tone::Good),
            Some(2) => ("аудит", Tone::Good),
            Some(0) => ("выключено", Tone::Off),
            _ => ("нет данных", Tone::Unknown),
        };
        let pua = mode(p.pua);
        comp.push(fact("Нежелательные приложения (PUA)", pua.0, pua.1, "PUAProtection"));
        let folders = mode(p.folders);
        comp.push(fact("Контролируемый доступ к папкам", folders.0, folders.1, "EnableControlledFolderAccess"));
        let net = mode(p.network);
        comp.push(fact("Защита сети", net.0, net.1, "EnableNetworkProtection"));
    }
    if let Some(t) = tamper {
        let src = if mp.and_then(|m| m.tamper).is_some() { "IsTamperProtected" } else { r"Features\TamperProtection" };
        comp.push(fact("Защита от подделки", if t { "включена" } else { "выключена" }, if t { Tone::Good } else { Tone::Off }, src));
    }
    let comp_note = match () {
        () if s.safe_mode => "В безопасном режиме отчёт Microsoft Defender недоступен: состояние служб и политик прочитано из реестра.".to_string(),
        () if mp.is_none() => "Отчёт Get-MpComputerStatus не получен: служба антивируса не отвечает или отключена.".to_string(),
        () => String::new(),
    };
    groups.push(Group { title: "Компоненты защиты", facts: comp, note: comp_note });

    let mut services: Vec<Fact> = DEFENDER_CORE.iter().map(|(n, l)| service_fact(e, s, n, l)).collect();
    services.extend(DEFENDER_EXTRA.iter().filter(|(n, _)| e.service(n).is_some()).map(|(n, l)| service_fact(e, s, n, l)));
    let process = if e.mode() == Mode::Test { None } else { Some(crate::process_running("MsMpEng.exe")) };
    if let Some(p) = process {
        services.push(fact("Процесс антивируса", if p { "запущен" } else { "не запущен" }, if p { Tone::Good } else if s.safe_mode { Tone::Unknown } else { Tone::Off }, "MsMpEng.exe"));
    }
    groups.push(Group { title: "Службы и драйверы", facts: services, note: String::new() });

    let pol = policies(
        e,
        &[
            (WD_POLICY, "DisableAntiSpyware", "Антивирус выключен политикой", 1),
            (WD_POLICY, "DisableAntiVirus", "Антивирус выключен политикой", 1),
            (WD_POLICY_RTP, "DisableRealtimeMonitoring", "Реальное время выключено политикой", 1),
            (WD_POLICY_RTP, "DisableBehaviorMonitoring", "Поведенческий анализ выключен", 1),
            (WD_POLICY_RTP, "DisableOnAccessProtection", "Проверка при доступе выключена", 1),
            (WD_POLICY_RTP, "DisableIOAVProtection", "Проверка загрузок выключена", 1),
            (WD_POLICY_RTP, "DisableScanOnRealtimeEnable", "Проверка при включении выключена", 1),
            (WD_POLICY_SPYNET, "SpynetReporting", "Облачная защита", 0),
            (WD_POLICY_SPYNET, "SubmitSamplesConsent", "Отправка образцов", 2),
            (WD, "DisableAntiSpyware", "Антивирус выключен (без политики)", 1),
            (WD_RTP, "DisableRealtimeMonitoring", "Реальное время выключено (без политики)", 1),
        ],
    );
    let pol_note = if pol.is_empty() { "Политики Защитника не заданы — действуют настройки «Безопасности Windows».".into() } else { String::new() };
    groups.push(Group { title: "Политики и параметры реестра", facts: pol, note: pol_note });

    let mut info = vec![];
    if let Some(m) = mp {
        if !m.mode.is_empty() {
            info.push(fact("Режим работы", translate_mode(&m.mode), Tone::Unknown, "AMRunningMode"));
        }
        if !m.signature.is_empty() {
            let when = if m.signature_date.is_empty() { String::new() } else { format!(" от {}", date(&m.signature_date)) };
            info.push(fact("Сигнатуры", format!("{}{when}", m.signature), if m.signature_age.unwrap_or(0) > 7 { Tone::Warn } else { Tone::Unknown }, "AntivirusSignatureVersion"));
        }
        let engine = [m.engine.as_str(), m.product.as_str()].into_iter().filter(|v| !v.is_empty() && *v != "0.0.0.0").collect::<Vec<_>>().join(" · ");
        if !engine.is_empty() {
            info.push(fact("Ядро и платформа", engine, Tone::Unknown, "AMEngineVersion · AMProductVersion"));
        }
        info.push(fact("Быстрая проверка", days(m.quick_scan_age).unwrap_or_else(|| "не выполнялась".into()), Tone::Unknown, "QuickScanAge"));
        info.push(fact("Полная проверка", days(m.full_scan_age).unwrap_or_else(|| "не выполнялась".into()), Tone::Unknown, "FullScanAge"));
    }
    for a in &others {
        info.push(fact("Другой антивирус", format!("{} — {}", a.name, if a.enabled() { "включён" } else { "выключен" }), Tone::Unknown, "Центр безопасности Windows"));
    }
    let tray = e.value_exists(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run", "SecurityHealth");
    info.push(fact("Значок в области уведомлений", if tray { "запускается" } else { "убран из автозагрузки" }, if tray { Tone::Good } else { Tone::Off }, r"Run\SecurityHealth"));
    if let Some(excl) = probe.and_then(|p| p.defender.as_ref()) {
        info.push(fact("Исключения", format!("папок: {}, процессов: {}", excl.paths.len(), excl.processes.len()), Tone::Unknown, "Get-MpPreference"));
    }
    let tasks = task_summary(s, r"\Microsoft\Windows\Windows Defender\");
    if let Some(t) = tasks {
        info.push(t);
    }
    groups.push(Group { title: "Сведения", facts: info, note: String::new() });

    Panel { id: "defender", title: "Защитник Windows", state, tone, summary, badges, groups, tweak: Some("sec.defender") }
}

fn translate_mode(mode: &str) -> String {
    match mode.to_lowercase().as_str() {
        "normal" => "обычный".into(),
        "passive mode" | "passive" => "пассивный".into(),
        "sxs passive mode" => "пассивный (параллельно с другим антивирусом)".into(),
        "edr block mode" => "блокировка EDR".into(),
        "not running" => "не запущен".into(),
        _ => mode.into(),
    }
}

/// «включено N из M» по задачам с этим путём.
fn task_summary(s: &Sys, prefix: &str) -> Option<Fact> {
    let tasks: Vec<_> = s.probe.as_ref()?.tasks.iter().filter(|t| t.path.starts_with(prefix)).collect();
    if tasks.is_empty() {
        return None;
    }
    let on = tasks.iter().filter(|t| !t.state.eq_ignore_ascii_case("Disabled")).count();
    let tone = match on {
        0 => Tone::Off,
        n if n == tasks.len() => Tone::Good,
        _ => Tone::Warn,
    };
    Some(fact("Задачи планировщика", format!("включено {on} из {}", tasks.len()), tone, prefix.trim_end_matches('\\').to_string()))
}

// ----- Центр обновления -----

const WU: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate";
const AU: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU";
const UX: &str = r"HKLM\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings";
const REBOOT_WU: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired";
const REBOOT_CBS: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending";

const UPDATE_SERVICES: [(&str, &str); 6] = [
    ("wuauserv", "Центр обновления Windows"),
    ("UsoSvc", "Оркестратор обновлений"),
    ("WaaSMedicSvc", "Служба восстановления Центра обновления"),
    ("BITS", "Фоновая передача (BITS)"),
    ("DoSvc", "Оптимизация доставки"),
    ("uhssvc", "Microsoft Update Health"),
];

fn au_options(v: u32) -> &'static str {
    match v {
        1 => "1 — не проверять",
        2 => "2 — уведомлять перед загрузкой",
        3 => "3 — загружать, уведомлять перед установкой",
        4 => "4 — устанавливать по расписанию",
        5 => "5 — выбор администратора",
        7 => "7 — загружать, устанавливать по уведомлению",
        _ => "другое",
    }
}

fn status_of(e: &Engine, s: &Sys, id: &str) -> Option<catalog::Status> {
    catalog::all().into_iter().find(|t| t.id == id).map(|t| catalog::status(&t, e, s))
}

fn updates(e: &Engine, s: &Sys) -> Panel {
    let st = status_of(e, s, "sec.updates");
    let services_off: Vec<&str> = UPDATE_SERVICES.iter().filter(|(n, _)| disabled(e, n)).map(|(n, _)| *n).collect();
    let wu_off = disabled(e, "wuauserv");
    let redirected = e.reg_str(WU, "WUServer").is_some_and(|v| v.contains("localhost") || v.contains("127.0.0.1")) && e.reg_u32(AU, "UseWUServer") == Some(1);
    let no_auto = e.reg_u32(AU, "NoAutoUpdate") == Some(1);
    let access_off = e.reg_u32(WU, "DisableWindowsUpdateAccess") == Some(1) || e.reg_u32(WU, "SetDisableUXWUAccess") == Some(1);

    let (state, tone) = match st.as_ref() {
        Some(st) => {
            let label = match st.choice {
                Some("block") => "Отключён".to_string(),
                Some("manual") => "Ручная установка".to_string(),
                Some("auto") => "Автоматически".to_string(),
                _ => capitalize(&st.text),
            };
            let tone = match st.state {
                State::Applied => Tone::Off,
                State::Partial => Tone::Warn,
                _ if wu_off || redirected => Tone::Off,
                _ => Tone::Good,
            };
            (label, tone)
        }
        None => ("Нет данных".into(), Tone::Unknown),
    };
    // Что происходит на самом деле, по службам и политикам
    let summary = match () {
        () if wu_off && redirected => "Служба Центра обновления отключена, сервер обновлений подменён на локальный адрес. Обновления не загружаются.".to_string(),
        () if wu_off => "Служба Центра обновления отключена: проверка, загрузка и установка обновлений не выполняются.".to_string(),
        () if redirected => "Сервер обновлений подменён на локальный адрес: Windows не получает обновления.".to_string(),
        () if access_off => "Доступ к Центру обновления закрыт политикой.".to_string(),
        () if no_auto => "Автоматическая установка выключена: обновления устанавливаются вручную в «Параметрах».".to_string(),
        () => "Windows сама проверяет, загружает и устанавливает обновления.".to_string(),
    };

    let mut badges = vec![];
    badges.push((format!("Служба: {}", if wu_off { "отключена" } else { "включена" }), if wu_off { Tone::Off } else { Tone::Good }));
    if !services_off.is_empty() {
        badges.push((format!("Отключено служб: {} из {}", services_off.len(), UPDATE_SERVICES.len()), Tone::Off));
    }
    if let Some(pause) = e.reg_str(UX, "PauseUpdatesExpiryTime").filter(|v| !v.is_empty()) {
        badges.push((format!("Пауза до {}", date(pause.trim_end_matches('Z'))), Tone::Off));
    }
    let reboot = e.key_exists(REBOOT_WU) || e.key_exists(REBOOT_CBS);
    if reboot {
        badges.push(("Ожидает перезагрузки".into(), Tone::Warn));
    }

    let mut groups = vec![];
    let mut svc: Vec<Fact> = UPDATE_SERVICES.iter().filter(|(n, _)| e.service(n).is_some()).map(|(n, l)| service_fact(e, s, n, l)).collect();
    let triggers: Vec<&str> = ["wuauserv", "UsoSvc", "WaaSMedicSvc", "BITS", "DoSvc"]
        .into_iter()
        .filter(|n| e.service(n).is_some() && !e.key_exists(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{n}\TriggerInfo")))
        .collect();
    if !triggers.is_empty() {
        svc.push(fact("Триггеры запуска", format!("нет у {}", triggers.join(", ")), Tone::Off, "TriggerInfo"));
    }
    groups.push(Group { title: "Службы", facts: svc, note: String::new() });

    let mut pol = vec![];
    if let Some(v) = e.reg_u32(AU, "NoAutoUpdate") {
        pol.push(fact("Автоматическое обновление", if v == 1 { "выключено (NoAutoUpdate = 1)" } else { "включено (NoAutoUpdate = 0)" }, if v == 1 { Tone::Off } else { Tone::Good }, r"AU\NoAutoUpdate"));
    }
    if let Some(v) = e.reg_u32(AU, "AUOptions") {
        pol.push(fact("Режим установки", au_options(v), if v == 1 { Tone::Off } else { Tone::Unknown }, r"AU\AUOptions"));
    }
    if let Some(server) = e.reg_str(WU, "WUServer") {
        let used = e.reg_u32(AU, "UseWUServer") == Some(1);
        pol.push(fact("Сервер обновлений (WSUS)", format!("{server}{}", if used { "" } else { " (не используется)" }), if redirected { Tone::Off } else { Tone::Unknown }, r"WindowsUpdate\WUServer"));
    }
    for (name, label) in [("DisableWindowsUpdateAccess", "Доступ к Центру обновления"), ("SetDisableUXWUAccess", "Кнопки обновления в «Параметрах»")] {
        if let Some(v) = e.reg_u32(WU, name) {
            pol.push(fact(label, if v == 1 { "закрыт" } else { "открыт" }, if v == 1 { Tone::Off } else { Tone::Good }, format!(r"WindowsUpdate\{name}")));
        }
    }
    if let Some(v) = e.reg_u32(WU, "ExcludeWUDriversInQualityUpdate") {
        pol.push(fact("Драйверы в обновлениях", if v == 1 { "не загружаются" } else { "загружаются" }, if v == 1 { Tone::Off } else { Tone::Good }, "ExcludeWUDriversInQualityUpdate"));
    }
    if let Some(v) = e.reg_u32(WU, "SetAllowOptionalContent") {
        pol.push(fact("Необязательные обновления", if v == 0 { "не предлагаются" } else { "предлагаются" }, Tone::Unknown, "SetAllowOptionalContent"));
    }
    if e.reg_u32(WU, "TargetReleaseVersion") == Some(1) {
        let target = [e.reg_str(WU, "ProductVersion"), e.reg_str(WU, "TargetReleaseVersionInfo")].into_iter().flatten().collect::<Vec<_>>().join(" ");
        pol.push(fact("Закреплённый выпуск", if target.is_empty() { "задан".into() } else { target }, Tone::Off, "TargetReleaseVersion"));
    }
    for (name, label) in [("DeferFeatureUpdatesPeriodInDays", "Отсрочка обновлений функций"), ("DeferQualityUpdatesPeriodInDays", "Отсрочка исправлений")] {
        if let Some(v) = e.reg_u32(WU, name).filter(|v| *v > 0) {
            pol.push(fact(label, format!("{v} дн."), Tone::Off, name));
        }
    }
    let pol_note = if pol.is_empty() { "Политики Центра обновления не заданы — действуют настройки Windows.".into() } else { String::new() };
    groups.push(Group { title: "Политики", facts: pol, note: pol_note });

    let mut info = vec![];
    info.push(fact("Сборка Windows", format!("{} {} · {}.{}", s.os_name, s.release, s.build, s.revision), Tone::Unknown, "CurrentBuild.UBR"));
    if let Some(h) = s.probe.as_ref().and_then(|p| p.hotfix.as_ref()) {
        info.push(fact("Последнее установленное обновление", format!("{} от {}", h.id, date(&h.date)), Tone::Unknown, "Get-HotFix"));
    }
    if let Some(t) = task_summary(s, r"\Microsoft\Windows\UpdateOrchestrator\") {
        info.push(Fact { label: "Задачи оркестратора".into(), ..t });
    }
    if let Some(t) = task_summary(s, r"\Microsoft\Windows\WindowsUpdate\") {
        info.push(Fact { label: "Задачи Центра обновления".into(), ..t });
    }
    if let Some(pause) = e.reg_str(UX, "PauseUpdatesExpiryTime").filter(|v| !v.is_empty()) {
        info.push(fact("Пауза обновлений", format!("до {}", date(pause.trim_end_matches('Z'))), Tone::Off, r"UX\Settings"));
    }
    info.push(fact("Перезагрузка для обновлений", if reboot { "ожидается" } else { "не требуется" }, if reboot { Tone::Warn } else { Tone::Good }, "RebootRequired / RebootPending"));
    let renamed = e.mode() != Mode::Test && crate::engine::system_root().join(r"System32\WaaSMedicSvc.dll.wublocker.bak").exists();
    if renamed {
        info.push(fact("Самовосстановление Windows", "файл WaaSMedicSvc.dll переименован", Tone::Off, "WaaSMedicSvc.dll.wublocker.bak"));
    }
    if e.key_exists(r"HKLM\SOFTWARE\WUBlocker") {
        info.push(fact("Данные для снятия блокировки", "сохранены", Tone::Off, r"HKLM\SOFTWARE\WUBlocker"));
    }
    groups.push(Group { title: "Сведения", facts: info, note: String::new() });

    Panel { id: "updates", title: "Центр обновления Windows", state, tone, summary, badges, groups, tweak: Some("sec.updates") }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

// ----- Драйверы через Центр обновления -----

fn drivers(e: &Engine, s: &Sys) -> Panel {
    let st = status_of(e, s, "sec.drivers");
    let (state, tone) = match st.as_ref().map(|x| x.state) {
        Some(State::Applied) => ("Не устанавливаются".to_string(), Tone::Off),
        Some(State::Partial) => (capitalize(&st.as_ref().map(|x| x.text.clone()).unwrap_or_default()), Tone::Warn),
        Some(_) => ("Устанавливаются".to_string(), Tone::Good),
        None => ("Нет данных".to_string(), Tone::Unknown),
    };
    let summary = match tone {
        Tone::Off => "Windows не ищет и не устанавливает драйверы через Центр обновления. Драйверы обновляются вручную.",
        Tone::Warn => "Автоустановка драйверов отключена не полностью.",
        _ => "Windows сама загружает драйверы устройств через Центр обновления.",
    };
    let mut facts = vec![];
    for (n, l) in [("DsmSvc", "Установка устройств"), ("wuqisvc", "Качество обновлений")] {
        if e.service(n).is_some() {
            facts.push(service_fact(e, s, n, l));
        }
    }
    let search = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching";
    if let Some(v) = e.reg_u32(search, "SearchOrderConfig") {
        facts.push(fact("Поиск драйверов в Центре обновления", if v == 0 { "выключен" } else { "включён" }, if v == 0 { Tone::Off } else { Tone::Good }, "SearchOrderConfig"));
    }
    if let Some(v) = e.reg_u32(WU, "ExcludeWUDriversInQualityUpdate") {
        facts.push(fact("Драйверы в ежемесячных обновлениях", if v == 1 { "исключены" } else { "включены" }, if v == 1 { Tone::Off } else { Tone::Good }, "ExcludeWUDriversInQualityUpdate"));
    }
    let hosts = e.has_hosts_block("drivers");
    facts.push(fact("Сервер метаданных устройств в hosts", if hosts { "заблокирован" } else { "доступен" }, if hosts { Tone::Off } else { Tone::Good }, "dmd.metaservices.microsoft.com"));
    if let Some(t) = task_summary(s, r"\Microsoft\Windows\Plug and Play\") {
        facts.push(Fact { label: "Задачи Plug and Play".into(), ..t });
    }
    Panel {
        id: "drivers",
        title: "Драйверы через Центр обновления",
        state,
        tone,
        summary: summary.into(),
        badges: vec![],
        groups: vec![Group { title: "Параметры", facts, note: String::new() }],
        tweak: Some("sec.drivers"),
    }
}

// ----- Брандмауэр и SmartScreen -----

fn firewall(e: &Engine, s: &Sys) -> Panel {
    const FW: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy";
    const FW_POLICY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\WindowsFirewall";
    let profiles = [("DomainProfile", "DomainProfile", "Доменная сеть"), ("StandardProfile", "PrivateProfile", "Частная сеть"), ("PublicProfile", "PublicProfile", "Общедоступная сеть")];
    let mut facts = vec![];
    let mut on = 0;
    for (key, policy, label) in profiles {
        let forced = e.reg_u32(&format!(r"{FW_POLICY}\{policy}"), "EnableFirewall");
        let v = forced.or(e.reg_u32(&format!(r"{FW}\{key}"), "EnableFirewall")).unwrap_or(1) == 1;
        on += usize::from(v);
        let hint = if forced.is_some() { "задано политикой" } else { "EnableFirewall" };
        facts.push(fact(label, if v { "включён" } else { "выключен" }, if v { Tone::Good } else { Tone::Off }, hint));
    }
    facts.push(service_fact(e, s, "mpssvc", "Служба брандмауэра"));
    facts.push(service_fact(e, s, "BFE", "Служба базовой фильтрации"));
    let (state, tone) = match on {
        3 if !disabled(e, "mpssvc") => ("Включён", Tone::Good),
        0 => ("Выключен", Tone::Off),
        _ if disabled(e, "mpssvc") => ("Служба отключена", Tone::Off),
        _ => ("Частично", Tone::Warn),
    };
    Panel {
        id: "firewall",
        title: "Брандмауэр Windows",
        state: state.into(),
        tone,
        summary: format!("Включён для профилей сети: {on} из 3."),
        badges: vec![],
        groups: vec![Group { title: "Профили и службы", facts, note: String::new() }],
        tweak: Some("sec.firewall"),
    }
}

fn smartscreen(e: &Engine, s: &Sys) -> Panel {
    let exe = crate::engine::system_root().join(r"System32\smartscreen.exe");
    let renamed = crate::engine::system_root().join(r"System32\smartscreen.exee");
    let live = e.mode() != Mode::Test;
    let mut facts = vec![];
    if live {
        let (v, t) = match (exe.exists(), renamed.exists()) {
            (true, _) => ("на месте", Tone::Good),
            (false, true) => ("переименован в smartscreen.exee", Tone::Off),
            (false, false) => ("не найден", Tone::Off),
        };
        facts.push(fact("Программа SmartScreen", v, t, r"System32\smartscreen.exe"));
    }
    let explorer = e.reg_str(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer", "SmartScreenEnabled");
    if let Some(v) = &explorer {
        let off = v.eq_ignore_ascii_case("off");
        facts.push(fact("Проверка файлов в Проводнике", if off { "выключена" } else { "включена" }, if off { Tone::Off } else { Tone::Good }, format!("SmartScreenEnabled = {v}")));
    }
    let policy = e.reg_u32(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", "EnableSmartScreen");
    if let Some(v) = policy {
        facts.push(fact("Политика SmartScreen", if v == 0 { "выключено" } else { "включено" }, if v == 0 { Tone::Off } else { Tone::Good }, "EnableSmartScreen"));
    }
    let zone = e.reg_u32(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments", "SaveZoneInformation") == Some(1);
    facts.push(fact("Метка «скачано из Интернета»", if zone { "не сохраняется" } else { "сохраняется" }, if zone { Tone::Off } else { Tone::Good }, "SaveZoneInformation"));
    let off = policy == Some(0) || explorer.as_deref().is_some_and(|v| v.eq_ignore_ascii_case("off")) || live && !exe.exists();
    let st = status_of(e, s, "sec.smartscreen");
    let (state, tone) = match () {
        () if st.as_ref().is_some_and(|x| x.state == State::Partial) => ("Частично".to_string(), Tone::Warn),
        () if off => ("Выключен".to_string(), Tone::Off),
        () => ("Включён".to_string(), Tone::Good),
    };
    Panel {
        id: "smartscreen",
        title: "SmartScreen",
        state,
        tone,
        summary: if off { "Скачанные программы запускаются без проверки репутации.".into() } else { "Windows проверяет репутацию скачанных программ перед запуском.".into() },
        badges: vec![],
        groups: vec![Group { title: "Параметры", facts, note: String::new() }],
        tweak: Some("sec.smartscreen"),
    }
}

/// Полный отчёт. Около десятка миллисекунд: реестр и диспетчер служб.
pub fn read(e: &Engine, s: &Sys) -> Report {
    Report { panels: vec![defender(e, s), updates(e, s), drivers(e, s), firewall(e, s), smartscreen(e, s)], live: s.probe.is_some(), defender_off: defender_off(e) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    fn sys_with(probe: &str) -> Sys {
        let mut s = Sys::sample();
        s.probe = Some(serde_json::from_str(probe).unwrap());
        s
    }

    fn panel<'a>(r: &'a Report, id: &str) -> &'a Panel {
        r.panel(id).unwrap()
    }

    fn value<'a>(p: &'a Panel, label: &str) -> &'a Fact {
        p.groups.iter().flat_map(|g| &g.facts).find(|f| f.label == label).unwrap_or_else(|| panic!("нет {label}"))
    }

    #[test]
    fn defender_report_shows_each_component() {
        let mut sb = Sandbox::new();
        for (n, _) in DEFENDER_CORE {
            sb.e.set_reg(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{n}"), "Start", 2).unwrap();
        }
        sb.e.fakes.insert("svc:WinDefend".into(), "running".into());
        let s = sys_with(
            r#"{"DefenderHealthy":true,"Mp":{"Service":true,"Antivirus":true,"Antispyware":true,"RealTime":true,"Behavior":false,"Ioav":true,"OnAccess":true,"Nis":true,"Tamper":true,"Mode":"Normal","Signature":"1.421.0.0","SignatureDate":"2026-12-13T08:15","SignatureAge":1,"QuickScanAge":4294967295},"MpPrefs":{"Maps":2,"Samples":1,"Pua":1,"Folders":0,"Network":0}}"#,
        );
        let r = read(&sb.e, &s);
        let d = panel(&r, "defender");
        assert_eq!((d.state.as_str(), d.tone), ("Активен", Tone::Good));
        assert!(d.summary.contains("поведенческий анализ"), "{}", d.summary);
        assert_eq!(value(d, "Поведенческий анализ").tone, Tone::Off);
        assert_eq!(value(d, "Защита от подделки").value, "включена");
        assert_eq!(value(d, "Служба антивируса").value, "автоматически · работает");
        assert_eq!(value(d, "Сигнатуры").value, "1.421.0.0 от 13.12.2026 08:15");
        assert_eq!(value(d, "Быстрая проверка").value, "не выполнялась");
        assert!(d.badges.iter().any(|b| b.0 == "Сигнатуры: вчера"));
        assert!(r.text().contains("Защитник Windows: Активен"));
    }

    #[test]
    fn disabled_defender_is_reported_without_a_live_report() {
        let mut sb = Sandbox::new();
        for (n, _) in DEFENDER_CORE {
            sb.e.set_reg(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{n}"), "Start", 4).unwrap();
        }
        sb.e.set_reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender", "DisableAntiSpyware", 1).unwrap();
        let mut s = Sys::sample();
        let d = defender(&sb.e, &s);
        assert!(read(&sb.e, &s).defender_off);
        assert_eq!((d.state.as_str(), d.tone), ("Отключён", Tone::Off));
        assert_eq!(value(&d, "Антивирус выключен политикой").tone, Tone::Off);
        assert_eq!(defender_short(&sb.e, &s), "отключён");
        s.safe_mode = true;
        let d = defender(&sb.e, &s);
        assert!(d.summary.contains("Безопасный режим"), "{}", d.summary);
        assert_eq!(defender_short(&sb.e, &s), "безопасный режим, отключён");
        // Часть драйверов включена — частичное состояние видно сразу
        sb.e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Services\WdFilter", "Start", 0).unwrap();
        let d = defender(&sb.e, &s);
        assert!(!read(&sb.e, &s).defender_off);
        assert_eq!((d.state.as_str(), d.tone), ("Частично отключён", Tone::Warn));
    }

    #[test]
    fn update_panel_follows_the_catalog_mode_and_services() {
        let mut sb = Sandbox::new();
        let s = Sys::sample();
        sb.e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Services\wuauserv", "Start", 3).unwrap();
        let p = updates(&sb.e, &s);
        assert_eq!((p.state.as_str(), p.tone), ("Автоматически", Tone::Good));
        let t = catalog::all().into_iter().find(|t| t.id == "sec.updates").unwrap();
        catalog::apply(&t, Some("manual"), &mut sb.e, &s).unwrap();
        let p = updates(&sb.e, &s);
        assert_eq!((p.state.as_str(), p.tone), ("Ручная установка", Tone::Off));
        assert!(p.summary.contains("вручную"), "{}", p.summary);
        catalog::apply(&t, Some("block"), &mut sb.e, &s).unwrap();
        let p = updates(&sb.e, &s);
        assert_eq!((p.state.as_str(), p.tone), ("Отключён", Tone::Off));
        assert_eq!(value(&p, "Центр обновления Windows").value, "отключена");
        assert_eq!(value(&p, "Сервер обновлений (WSUS)").tone, Tone::Off);
        // Служба вернулась вне программы: блокировка неполная
        sb.e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Services\wuauserv", "Start", 3).unwrap();
        let p = updates(&sb.e, &s);
        assert_eq!(p.tone, Tone::Warn, "{}", p.state);
    }

    #[test]
    fn powershell_lists_accept_single_objects() {
        let s = sys_with(r#"{"Antivirus":{"Name":"ESET Security","State":266240},"Tasks":{"value":[{"Path":"\\Microsoft\\Windows\\WindowsUpdate\\Scheduled Start","State":"Disabled"}],"Count":1}}"#);
        let p = s.probe.as_ref().unwrap();
        assert_eq!(p.antivirus.len(), 1);
        assert!(p.antivirus[0].enabled());
        assert_eq!(task_summary(&s, r"\Microsoft\Windows\WindowsUpdate\").unwrap().value, "включено 0 из 1");
    }
}
