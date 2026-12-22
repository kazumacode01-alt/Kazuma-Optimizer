//! Раздел «Сеть». Трафик CS2 идёт по UDP, поэтому TCP-твики сюда не входят.

use super::*;
use crate::sys::{self, Nic};
use serde_json::{Value, json};

/// Параметры драйвера сетевой карты. Пишутся, только если драйвер их знает.
/// Не добавляй S0MgcPkt и LTROBFF: Realtek сам записывает их при каждом запуске, и пункт навсегда остался бы «частично».
const NIC: [(&str, &str); 42] = [
    ("*EEE", "0"), ("EEELinkAdvertisement", "0"), ("AdvancedEEE", "0"), ("EEEPlus", "0"), ("EnableGreenEthernet", "0"),
    ("GigaLite", "0"), ("PowerSavingMode", "0"), ("ReduceSpeedOnPowerDown", "0"), ("PowerDownPll", "0"),
    ("*EnableDynamicPowerGating", "0"), ("EnableD3ColdInS0", "0"), ("DMACoalescing", "0"), ("*SelectiveSuspend", "0"),
    ("*DeviceSleepOnDisconnect", "0"), ("*NicAutoPowerSaver", "0"), ("ULPMode", "0"), ("AutoPowerSaveModeEnabled", "0"),
    ("EnableSavePowerNow", "0"), ("EnablePowerManagement", "0"), ("EnablePME", "0"), ("DynamicLTR", "0"),
    ("EnableModernStandby", "0"), ("*PacketCoalescing", "0"), ("*WakeOnMagicPacket", "0"), ("*WakeOnPattern", "0"),
    ("WakeOnLink", "0"), ("S5WakeOnLan", "0"), ("WolShutdownLinkSpeed", "2"), ("*IPChecksumOffloadIPv4", "3"),
    ("*TCPChecksumOffloadIPv4", "3"), ("*TCPChecksumOffloadIPv6", "3"), ("*UDPChecksumOffloadIPv4", "3"),
    ("*UDPChecksumOffloadIPv6", "3"), ("*LsoV2IPv4", "1"), ("*LsoV2IPv6", "1"), ("*UsoIPv4", "1"), ("*UsoIPv6", "1"),
    ("*RscIPv4", "0"), ("*RscIPv6", "0"), ("*FlowControl", "0"), ("*JumboPacket", "1514"), ("*RSS", "1"),
];

/// Скрытые параметры энергосбережения Intel I21x: драйвер их читает, но в свойствах их не видно.
const INTEL: [&str; 3] = ["I218DisablePLLShut", "I218DisablePLLShutGiga", "I219DisableK1Off"];

const QOS: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\QoS\KazumaOptimizer CS2";
const NCSI: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\NlaSvc\Parameters\Internet";
const NCSI_POLICY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\NetworkConnectivityStatusIndicator";
const NETBT: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\NetBT\Parameters\Interfaces";
const DISCOVERY: [&str; 3] = ["ms_lldp", "ms_lltdio", "ms_rspndr"];

/// Драйвер знает параметр: есть его описание в Ndi\Params или значение уже задано.
fn supports(e: &Engine, nic: &Nic, keyword: &str) -> bool {
    e.key_exists(&format!(r"{}\Ndi\Params\{keyword}", nic.key)) || e.value_exists(&nic.key, keyword)
}

/// Значение по умолчанию из описания драйвера — для отката без резервной копии.
fn ndi_default(e: &Engine, nic: &Nic, keyword: &str) -> Option<String> {
    let d = e.reg(&format!(r"{}\Ndi\Params\{keyword}", nic.key), "default")?;
    Some(d.as_str().map(String::from).unwrap_or_else(|| d.as_u32().map(|x| x.to_string()).unwrap_or_default()))
}

fn nic_entry(e: &Engine, nic: &Nic, keyword: &str, value: &str) -> Entry {
    let x = text(&nic.key, keyword, value);
    match ndi_default(e, nic, keyword) {
        Some(d) => x.or(d.as_str()),
        None => x,
    }
}

fn is_wifi(nic: &Nic) -> bool {
    let n = nic.name.to_lowercase();
    ["wi-fi", "wifi", "wireless", "wlan", "802.11"].iter().any(|w| n.contains(w))
}

fn adapter_plan(e: &Engine, _: &Sys, _: Option<&str>) -> Vec<Entry> {
    let mut plan = vec![];
    for nic in sys::nics(e) {
        plan.extend(NIC.iter().filter(|(k, _)| supports(e, &nic, k)).map(|(k, v)| nic_entry(e, &nic, k, v)));
        if nic.name.contains("Intel") && !is_wifi(&nic) {
            plan.extend(INTEL.iter().map(|k| text(&nic.key, *k, "1")));
        }
    }
    plan
}

fn intmod_plan(e: &Engine, _: &Sys, choice: Option<&str>) -> Vec<Entry> {
    let value = if choice == Some("off") { "0" } else { "1" };
    sys::nics(e).iter().filter(|n| supports(e, n, "*InterruptModeration")).map(|n| text(&n.key, "*InterruptModeration", value).or("1")).collect()
}

/// Варианты из списка драйвера: Ndi\Params\<имя>\enum — номер и подпись.
fn ndi_enum(e: &Engine, nic: &Nic, keyword: &str) -> Vec<(u32, String)> {
    let key = format!(r"{}\Ndi\Params\{keyword}\enum", nic.key);
    let mut list: Vec<(u32, String)> =
        e.value_names(&key).into_iter().filter_map(|n| Some((n.parse().ok()?, e.reg_str(&key, &n).unwrap_or_default()))).collect();
    list.sort();
    list
}

/// Буфер пакетов драйвера: сколько стоит сейчас и какие границы драйвер объявил сам.
struct Buffer {
    keyword: &'static str,
    current: Option<u32>,
    max: u32,
    default: Option<u32>,
}

/// Приёмные и передающие буферы карты. Драйвер без объявленной верхней границы пропускается: угадывать её нельзя.
fn buffers(e: &Engine, nic: &Nic) -> Vec<Buffer> {
    let number = |d: RegData| d.as_u32().or_else(|| d.as_str()?.trim().parse().ok());
    ["*ReceiveBuffers", "*TransmitBuffers"]
        .into_iter()
        .filter_map(|keyword| {
            let key = format!(r"{}\Ndi\Params\{keyword}", nic.key);
            let max = e.reg(&key, "max").and_then(number).filter(|m| *m > 0)?;
            Some(Buffer { keyword, max, current: e.reg(&nic.key, keyword).and_then(number), default: e.reg(&key, "default").and_then(number) })
        })
        .collect()
}

fn buffers_plan(e: &Engine, _: &Sys, _: Option<&str>) -> Vec<Entry> {
    sys::nics(e).iter().flat_map(|n| buffers(e, n).into_iter().map(|b| nic_entry(e, n, b.keyword, &b.max.to_string()))).collect()
}

/// «Приём» или «передача» для подписи.
fn buffer_label(keyword: &str) -> &'static str {
    if keyword.contains("Receive") { "приём" } else { "передача" }
}

/// Карты, у которых буфер больше объявленного драйвером максимума: драйвер вправе отбросить такое значение.
pub fn buffers_over_limit(e: &Engine) -> Vec<String> {
    let over = |n: &Nic| buffers(e, n).into_iter().filter_map(|b| b.current.filter(|c| *c > b.max).map(|c| format!("{}: {} {c}, максимум {}", n.name, buffer_label(b.keyword), b.max))).collect::<Vec<_>>();
    sys::nics(e).iter().flat_map(over).collect()
}

fn buffers_status(e: &Engine, _: &Sys) -> Status {
    let all: Vec<Buffer> = sys::nics(e).iter().flat_map(|n| buffers(e, n)).collect();
    let now = |b: &Buffer| b.current.or(b.default);
    // Драйвер и так ставит максимум: переключателю нечего менять, пока значение не изменила другая программа
    let nothing = e.record("net.buffers").is_none() && all.iter().all(|b| b.default == Some(b.max) && now(b) == Some(b.max));
    match () {
        () if all.is_empty() => Status::new(State::Unavailable, "не поддерживается"),
        () if nothing => Status::new(State::Unavailable, "максимум по умолчанию"),
        () if all.iter().any(|b| now(b).is_some_and(|c| c > b.max)) => Status::new(State::Partial, "больше максимума драйвера"),
        () if all.iter().all(|b| b.current == Some(b.max)) => Status::new(State::Applied, "максимум"),
        () if all.iter().all(|b| now(b) == b.default) => Status::new(State::Default, "по умолчанию"),
        () => Status::new(State::Partial, "заданы вручную"),
    }
}

fn buffers_note(e: &Engine, _: &Sys) -> Option<String> {
    let line = |n: &Nic| {
        let parts: Vec<String> = buffers(e, n).iter().map(|b| format!("{} {} из {}", buffer_label(b.keyword), b.current.or(b.default).map_or("—".into(), |c| c.to_string()), b.max)).collect();
        (!parts.is_empty()).then(|| format!("{}: {}.", n.name, parts.join(", ")))
    };
    let lines: Vec<String> = sys::nics(e).iter().filter_map(line).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Wi-Fi: минимальная агрессивность роуминга, без энергосбережения антенн (No SMPS), предпочтение 5 ГГц.
fn wifi_plan(e: &Engine, _: &Sys, _: Option<&str>) -> Vec<Entry> {
    let mut plan = vec![];
    for nic in sys::nics(e).iter().filter(|n| is_wifi(n)) {
        for kw in ["RoamAggressiveness", "RoamingAggressiveness"] {
            if let Some((k, _)) = ndi_enum(e, nic, kw).first() {
                plan.push(nic_entry(e, nic, kw, &k.to_string()));
            }
        }
        let find = |kw: &str, test: &dyn Fn(&str) -> bool| ndi_enum(e, nic, kw).into_iter().find(|(_, l)| test(&l.to_lowercase())).map(|(k, _)| k);
        if let Some(k) = find("MIMOPowerSaveMode", &|l| l.replace(' ', "").contains("nosmps") || l.replace(' ', "").contains("нетsmps")) {
            plan.push(nic_entry(e, nic, "MIMOPowerSaveMode", &k.to_string()));
        }
        if let Some(k) = find("RoamingPreferredBandType", &|l| l.replace(' ', "").contains("5ghz") || l.replace(' ', "").contains("5ггц")) {
            plan.push(nic_entry(e, nic, "RoamingPreferredBandType", &k.to_string()));
        }
    }
    plan
}

fn netbt_plan(e: &Engine, _: &Sys, _: Option<&str>) -> Vec<Entry> {
    e.subkeys(NETBT).into_iter().filter(|k| k.starts_with("Tcpip_")).map(|k| reg(format!(r"{NETBT}\{k}"), "NetbiosOptions", 2).or(0)).collect()
}

fn plan_status(e: &Engine, s: &Sys, plan: fn(&Engine, &Sys, Option<&str>) -> Vec<Entry>, none: &str) -> Status {
    let entries = plan(e, s, None);
    if entries.is_empty() {
        return Status::new(State::Unavailable, none);
    }
    Status::of_entries(e, &entries)
}

fn adapter_note(e: &Engine, s: &Sys, plan: fn(&Engine, &Sys, Option<&str>) -> Vec<Entry>, wifi: bool) -> Option<String> {
    let names: Vec<String> = sys::nics(e).into_iter().filter(|n| !wifi || is_wifi(n)).map(|n| n.name).collect();
    if names.is_empty() {
        return Some(if wifi { "Wi-Fi адаптеров не найдено." } else { "Сетевых адаптеров не найдено." }.into());
    }
    Some(format!("Адаптеры: {}. Параметров к изменению: {}.", names.join("; "), plan(e, s, None).len()))
}

fn offload(e: &mut Engine, rsc: &str, pcf: Option<&str>) -> Res {
    let mut script = format!("Set-NetOffloadGlobalSetting -ReceiveSegmentCoalescing {rsc} -ErrorAction SilentlyContinue");
    if let Some(p) = pcf {
        script.push_str(&format!("; Set-NetOffloadGlobalSetting -PacketCoalescingFilter {p} -ErrorAction SilentlyContinue"));
    }
    e.powershell(&format!("Объединение пакетов: RSC {rsc}"), &script).map(drop)
}

/// Включено ли объединение UDP-пакетов сейчас. `None` — Windows не ответила. Приём — первая строка отчёта,
/// отправка (USO) — вторая.
fn uro_now(e: &mut Engine) -> Option<bool> {
    let text = e.query("netsh", &["int", "udp", "show", "global"]).ok()?.text;
    text.lines().filter_map(|l| l.rsplit_once(':')).find_map(|(_, v)| match v.trim().to_lowercase().as_str() {
        "enabled" => Some(true),
        "disabled" => Some(false),
        _ => None,
    })
}

fn uro(e: &mut Engine, s: &Sys, on: bool) -> Res {
    if !s.is_win11() {
        return Ok(());
    }
    e.exec("netsh", &["int", "udp", "set", "global", if on { "uro=enabled" } else { "uro=disabled" }]).map(drop)
}

fn bindings_status(e: &Engine, s: &Sys) -> Status {
    let Some(p) = &s.probe else { return Status::by_record(e, "net.bindings", "отвязаны") };
    let all: Vec<_> = p.bindings.iter().filter(|b| DISCOVERY.contains(&b.component.as_str())).collect();
    if all.is_empty() {
        return Status::new(State::Unavailable, "нет данных");
    }
    let on = all.iter().filter(|b| b.enabled).count();
    match on {
        0 => Status::new(State::Applied, "отвязаны"),
        n if n == all.len() => Status::new(State::Default, "по умолчанию"),
        n => Status::new(State::Partial, format!("частично ({} из {})", all.len() - n, all.len())),
    }
}

fn set_bindings(e: &mut Engine, list: &[String], enable: bool) -> Res<Vec<String>> {
    if list.is_empty() {
        return Ok(vec![]);
    }
    let verb = if enable { "Enable" } else { "Disable" };
    let script = format!(
        "foreach ($x in @({})) {{ $p = $x -split '\\|'; try {{ {verb}-NetAdapterBinding -Name $p[0] -ComponentID $p[1] -ErrorAction Stop; $x }} catch {{ }} }}",
        util::ps_list(list)
    );
    let out = e.powershell(if enable { "Привязка LLDP и LLTD обратно" } else { "Отвязка LLDP и LLTD от адаптеров" }, &script)?;
    Ok(out.text.lines().map(str::trim).filter(|l| l.contains('|')).map(String::from).collect())
}

fn bindings_where(s: &Sys, enabled: bool) -> Vec<String> {
    let Some(p) = &s.probe else { return vec![] };
    p.bindings.iter().filter(|b| b.enabled == enabled && DISCOVERY.contains(&b.component.as_str())).map(|b| format!("{}|{}", b.name, b.component)).collect()
}

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Network, id, title);
    vec![
        Tweak {
            summary: "Управление питанием и обработкой пакетов на сетевой карте",
            details: "Отключает энергосбережение, пробуждение по сети, RSC и Flow Control. Включает аппаратную обработку \
                      контрольных сумм и сегментацию. Применяет параметры из списка драйвера после перезагрузки или \
                      переподключения адаптера.",
            impact: Impact::Medium,
            reboot: true,
            dynamic: Some(adapter_plan),
            status: Some(|e, s| plan_status(e, s, adapter_plan, "нет адаптеров")),
            note: Some(|e, s| adapter_note(e, s, adapter_plan, false)),
            ..t("net.adapter", "Сетевая карта без энергосбережения")
        },
        Tweak {
            summary: "Управление группировкой сетевых прерываний",
            details: "При включённой модерации сетевая карта обрабатывает пакеты группами. Отключение сокращает ожидание \
                      пакетов в очереди и увеличивает частоту прерываний.",
            impact: Impact::Medium,
            reboot: true,
            choices: vec![ch("off", "Отключить группировку", "выключена").rec(), ch("on", "Включить, как по умолчанию", "включена")],
            default_choice: Some("on"),
            dynamic: Some(intmod_plan),
            status: Some(|e, s| {
                let off = intmod_plan(e, s, Some("off"));
                match () {
                    () if off.is_empty() => Status::new(State::Unavailable, "не поддерживается"),
                    () if off.iter().all(|x| x.is_set(e)) => Status::new(State::Applied, "выключена").with("off"),
                    () => Status::new(State::Default, "включена").with("on"),
                }
            }),
            ..t("net.intmod", "Interrupt Moderation сетевой карты")
        },
        Tweak {
            summary: "Очереди приёма и передачи по максимуму драйвера",
            details: "Задаёт буферам приёма и передачи наибольшее значение, которое объявил драйвер. Большая очередь \
                      хранит пакеты, пока процессор занят, и расходует больше памяти. Потери до и после сравнивает \
                      страница «Проверка интернета». Действует после перезагрузки.",
            reboot: true,
            dynamic: Some(buffers_plan),
            status: Some(buffers_status),
            note: Some(buffers_note),
            ..t("net.buffers", "Буферы сетевой карты")
        },
        Tweak {
            summary: "Роуминг Wi-Fi, питание антенн и предпочтительный диапазон",
            details: "Выбирает минимальную агрессивность роуминга, выключает энергосбережение антенн (MIMO SMPS) и \
                      задаёт предпочтение 5 ГГц. Доступные значения зависят от драйвера. При нескольких точках доступа \
                      адаптер дольше сохраняет текущее подключение.",
            impact: Impact::Medium,
            reboot: true,
            dynamic: Some(wifi_plan),
            status: Some(|e, s| plan_status(e, s, wifi_plan, "нет Wi-Fi")),
            note: Some(|e, s| adapter_note(e, s, wifi_plan, true)),
            ..t("net.wifi", "Роуминг Wi-Fi и предпочтение 5 ГГц")
        },
        Tweak {
            summary: "Параметры обработки входящих пакетов и сетевого трафика",
            details: "Отключает RSC, объединение UDP-пакетов (URO) в Windows 11 и управление пропускной способностью \
                      сети при воспроизведении звука (NetworkThrottlingIndex).",
            entries: vec![reg(game::SYSTEM_PROFILE, "NetworkThrottlingIndex", 0xFFFF_FFFFu32).or(10)],
            apply: Some(|e, s, _| {
                if let Some(p) = &s.probe {
                    e.set_data("Rsc", json!(p.rsc));
                    e.set_data("Pcf", json!(p.pcf));
                }
                // Запись есть, а исходного URO в ней нет: сейчас он уже выключен самим пунктом, запоминать его нельзя
                if e.record("net.stack").is_none()
                    && let Some(on) = s.is_win11().then(|| uro_now(e)).flatten()
                {
                    e.set_data("Uro", json!(on));
                }
                offload(e, "Disabled", Some("Disabled"))?;
                uro(e, s, false)
            }),
            revert: Some(|e, s, rec| {
                let get = |k: &str| rec.data.get(k).and_then(Value::as_str).filter(|v| !v.is_empty()).map(String::from);
                offload(e, &get("Rsc").unwrap_or_else(|| "Enabled".into()), get("Pcf").as_deref())?;
                uro(e, s, rec.data.get("Uro").and_then(Value::as_bool).unwrap_or(true))
            }),
            revert_default: Some(|e, s| {
                offload(e, "Enabled", None)?;
                uro(e, s, true)
            }),
            ..t("net.stack", "Сетевой стек без объединения пакетов")
        },
        Tweak {
            summary: "Маркировка UDP-пакетов CS2 по классу DSCP 46",
            details: "Политика QoS задаёт для UDP-трафика cs2.exe метку DSCP 46. Приоритет обработки таких пакетов \
                      зависит от настроек адаптера, роутера и сети провайдера.",
            reboot: true,
            entries: vec![
                text(QOS, "Version", "2.0"),
                text(QOS, "AppName", "cs2.exe"),
                reg(QOS, "Protocol", 2),
                reg(QOS, "DSCP", 46),
                reg(QOS, "NetProfile", 7),
                reg(QOS, "Precedence", 127),
                text(r"HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\QoS", "Do not use NLA", "1"),
            ],
            revert_default: Some(|e, _| e.delete_key_if_empty(QOS)),
            ..t("net.qos", "Приоритет пакетов CS2 (QoS, DSCP 46)")
        },
        Tweak {
            summary: "Проверка подключения Windows и предпочтение IPv4",
            details: "Восстанавливает штатные адреса проверки подключения Microsoft (NCSI), устанавливает тайм-аут 5 \
                      секунд и включает глобальный DNS для проверки. При выборе протокола Windows отдаёт предпочтение \
                      IPv4.",
            reboot: true,
            entries: vec![
                reg(NCSI, "EnableActiveProbing", 1).or(1),
                text(NCSI, "ActiveWebProbeHost", "www.msftconnecttest.com").or("www.msftconnecttest.com"),
                text(NCSI, "ActiveWebProbePath", "connecttest.txt").or("connecttest.txt"),
                text(NCSI, "ActiveWebProbeContent", "Microsoft Connect Test").or("Microsoft Connect Test"),
                text(NCSI, "ActiveDnsProbeHost", "dns.msftncsi.com").or("dns.msftncsi.com"),
                text(NCSI, "ActiveDnsProbeContent", "131.107.255.255").or("131.107.255.255"),
                reg(NCSI, "WebTimeout", 5),
                reg(NCSI_POLICY, "UseGlobalDNS", 1),
                unset(NCSI_POLICY, "NoActiveProbe"),
                unset(NCSI_POLICY, "DisablePassivePolling"),
                reg(r"HKLM\SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters", "DisabledComponents", 0x20),
            ],
            ..t("net.ncsi", "Исправить статус сети и приоритет IPv4")
        },
        Tweak {
            summary: "Поиск имён в локальной сети через DNS",
            details: "Отключает запросы LLMNR, mDNS и NetBIOS. Это меняет автоматическое обнаружение сетевых папок, \
                      принтеров и устройств, использующих эти протоколы.",
            entries: vec![
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows NT\DNSClient", "EnableMulticast", 0),
                reg(r"HKLM\SYSTEM\CurrentControlSet\Services\Dnscache\Parameters", "EnableMDNS", 0),
            ],
            dynamic: Some(netbt_plan),
            ..t("net.noise", "Без LLMNR, mDNS и NetBIOS")
        },
        Tweak {
            summary: "Отключает компоненты обнаружения сети на адаптерах",
            details: "Снимает привязки LLDP и LLTD. Привязки TCP/IP, общего доступа к файлам и планировщика QoS \
                      сохраняются.",
            apply: Some(|e, s, _| {
                let done = set_bindings(e, &bindings_where(s, true), false)?;
                e.set_data("Disabled", json!(done));
                Ok(())
            }),
            revert: Some(|e, _, rec| {
                let list: Vec<String> = rec.data.get("Disabled").map(crate::engine::state::as_list).unwrap_or_default().iter().filter_map(|v| v.as_str().map(String::from)).collect();
                set_bindings(e, &list, true).map(drop)
            }),
            revert_default: Some(|e, s| set_bindings(e, &bindings_where(s, false), true).map(drop)),
            status: Some(bindings_status),
            ..t("net.bindings", "Отвязать LLDP и LLTD от адаптеров")
        },
        Tweak {
            summary: "Отключает раздачу обновлений и автообновление приложений Store",
            details: "Доставка обновлений Windows выполняется через серверы Microsoft без обмена с другими компьютерами. \
                      Обновления приложений Microsoft Store устанавливаются вручную.",
            entries: vec![
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", "DODownloadMode", 0),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\WindowsStore", "AutoDownload", 2),
            ],
            ..t("net.background", "Без P2P-раздачи и автообновления Store")
        },
        Tweak {
            kind: Kind::Page(Tool::NetCheck),
            summary: "Потери и задержка по участкам маршрута до узлов Valve",
            details: "Измеряет доступность роутера, узла провайдера и регионов Valve. Показывает, где начинаются потери \
                      и как изменился маршрут с прошлого замера. Сводку для провайдера можно скопировать в буфер обмена.",
            ..t("tool.netcheck", "Проверка интернета перед игрой")
        },
    ]
}

/// Значение для теста: адаптер с параметрами в песочнице.
#[cfg(test)]
pub(super) fn seed_nics(e: &mut Engine) {
    use crate::sys::NET_CLASS;
    let wired = format!(r"{NET_CLASS}\0007");
    e.set_reg(&wired, "DriverDesc", "Intel(R) Ethernet Connection (7) I219-V").unwrap();
    e.set_reg(&wired, "Characteristics", 0x84).unwrap();
    e.set_reg(&wired, "*EEE", "1").unwrap();
    for (kw, d) in [("*EEE", "1"), ("*InterruptModeration", "1"), ("*FlowControl", "3"), ("*RSS", "1")] {
        e.set_reg(&format!(r"{wired}\Ndi\Params\{kw}"), "default", d).unwrap();
    }
    for (kw, max) in [("*ReceiveBuffers", "4096"), ("*TransmitBuffers", "2048")] {
        let p = format!(r"{wired}\Ndi\Params\{kw}");
        e.set_reg(&p, "default", "256").unwrap();
        e.set_reg(&p, "max", max).unwrap();
    }
    let wifi = format!(r"{NET_CLASS}\0008");
    e.set_reg(&wifi, "DriverDesc", "Intel(R) Wi-Fi 6 AX201 160MHz").unwrap();
    e.set_reg(&wifi, "Characteristics", 0x84).unwrap();
    for (kw, values, d) in [
        ("RoamAggressiveness", &[("0", "Lowest"), ("2", "Medium"), ("4", "Highest")][..], "2"),
        ("MIMOPowerSaveMode", &[("0", "Static SMPS"), ("3", "No SMPS")][..], "3"),
        ("RoamingPreferredBandType", &[("0", "No Preference"), ("2", "Prefer 5GHz band")][..], "0"),
    ] {
        let p = format!(r"{wifi}\Ndi\Params\{kw}");
        e.set_reg(&p, "default", d).unwrap();
        for (k, l) in values {
            e.set_reg(&format!(r"{p}\enum"), k, *l).unwrap();
        }
    }
    e.set_reg(&format!(r"{NETBT}\Tcpip_{{TEST}}"), "NetbiosOptions", 0).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    /// Значение больше максимума драйвера видно в статусе, пункт ставит сам максимум, откат — прежнее число.
    #[test]
    fn buffers_follow_the_limits_of_the_driver() {
        let t = tweaks().into_iter().find(|t| t.id == "net.buffers").unwrap();
        let (mut sb, s) = (Sandbox::new(), Sys::sample());
        seed_nics(&mut sb.e);
        let nic = format!(r"{}\0007", sys::NET_CLASS);
        assert_eq!(status(&t, &sb.e, &s).state, State::Default);
        sb.e.set_reg(&nic, "*ReceiveBuffers", "8192").unwrap();
        assert_eq!(status(&t, &sb.e, &s).text, "больше максимума драйвера");
        assert_eq!(buffers_over_limit(&sb.e), ["Intel(R) Ethernet Connection (7) I219-V: приём 8192, максимум 4096"]);
        apply(&t, None, &mut sb.e, &s).unwrap();
        assert_eq!(sb.e.reg_str(&nic, "*ReceiveBuffers").as_deref(), Some("4096"));
        assert_eq!(status(&t, &sb.e, &s).state, State::Applied);
        assert!(buffers_over_limit(&sb.e).is_empty());
        revert(&t, &mut sb.e, &s).unwrap();
        assert_eq!(sb.e.reg_str(&nic, "*ReceiveBuffers").as_deref(), Some("8192"));
        assert!(!sb.e.value_exists(&nic, "*TransmitBuffers"));

        // Максимум и есть значение драйвера: пункт нужен, только если его превысили
        for (kw, max) in [("*ReceiveBuffers", "4096"), ("*TransmitBuffers", "2048")] {
            sb.e.set_reg(&format!(r"{nic}\Ndi\Params\{kw}"), "default", max).unwrap();
        }
        assert_eq!(status(&t, &sb.e, &s).state, State::Partial);
        apply(&t, None, &mut sb.e, &s).unwrap();
        assert_eq!(status(&t, &sb.e, &s).state, State::Applied);
        revert(&t, &mut sb.e, &s).unwrap();
        sb.e.delete_reg(&nic, "*ReceiveBuffers").unwrap();
        assert_eq!(status(&t, &sb.e, &s).state, State::Unavailable);
    }

    /// Объединение UDP-пакетов было выключено до пункта: откат его не включает.
    #[test]
    fn udp_offload_returns_to_its_original_state() {
        let t = tweaks().into_iter().find(|t| t.id == "net.stack").unwrap();
        let s = Sys::sample();
        for (report, expected) in [("disabled", "uro=disabled"), ("enabled", "uro=enabled")] {
            let mut sb = Sandbox::new();
            let line = "netsh int udp show global";
            sb.e.fakes.insert(line.into(), format!("Querying active state...\r\n\r\nUDP Global Parameters\r\n-----\r\nReceive Offload State               : {report} \r\nSend Offload State                  : enabled \r\n"));
            apply(&t, None, &mut sb.e, &s).unwrap();
            // Повторное применение видит уже изменённое значение и первое не затирает
            sb.e.fakes.insert(line.into(), "Receive Offload State : disabled".into());
            apply(&t, None, &mut sb.e, &s).unwrap();
            sb.e.calls.clear();
            revert(&t, &mut sb.e, &s).unwrap();
            assert!(sb.e.calls.contains(&format!("EXEC netsh int udp set global {expected}")), "{:?}", sb.e.calls);
        }
        // Запись без исходного URO: возвращается значение Windows
        let mut sb = Sandbox::new();
        sb.e.begin(t.id, t.title);
        sb.e.finish(None, true, true).unwrap();
        sb.e.fakes.insert("netsh int udp show global".into(), "Receive Offload State : disabled".into());
        apply(&t, None, &mut sb.e, &s).unwrap();
        sb.e.calls.clear();
        revert(&t, &mut sb.e, &s).unwrap();
        assert!(sb.e.calls.iter().any(|c| c.ends_with("uro=enabled")));
    }
}
