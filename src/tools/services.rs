//! Таблица служб (порт Services.ps1 и ServiceLists.ps1). Изменения идут через ядро в запись
//! «tool.services», поэтому любую службу можно вернуть кнопкой «Вернуть как было».

use crate::engine::system::StartType;
use crate::engine::{Engine, Level, Res};

/// Службы для группового отключения.
pub const RECOMMENDED: &[&str] = &[
    // Телеметрия и диагностика
    "DiagTrack", "diagsvc", "WdiServiceHost", "WdiSystemHost", "InventorySvc", "WerSvc", "wercplsupport", "dmwappushservice",
    "PcaSvc", "SysMain", "TrkWks", "TroubleshootingSvc", "pla", "whesvc",
    // Xbox
    "XblAuthManager", "XblGameSave", "XboxGipSvc", "XboxNetApiSvc", "BcastDVRUserService", "GameInputSvc",
    // Печать
    "Spooler", "PrintNotify", "PrintWorkflowUserSvc", "WiaRpc", "PrintDeviceConfigurationService", "PrintScanBrokerService",
    // Сеть и общий доступ
    "LanmanServer", "lmhosts", "SharedAccess", "SSDPSRV", "upnphost", "fdPHost", "FDResPub", "lltdsvc", "icssvc", "NcdAutoSetup",
    "NetTcpPortSharing", "RemoteRegistry", "Netlogon", "ALG", "IKEEXT", "PolicyAgent", "RasAuto", "RemoteAccess", "WebClient", "WinRM", "hns",
    // VPN
    "RasMan", "SstpSvc",
    // Hyper-V; nvagent — служба виртуализации сети, а не NVIDIA
    "HvHost", "vid", "vmcompute", "vmicguestinterface", "vmicheartbeat", "vmickvpexchange", "vmicrdv", "vmicshutdown", "vmictimesync",
    "vmicvmsession", "vmicvss", "nvagent",
    // Биометрия
    "WbioSrvc", "NgcCtnrSvc", "NaturalAuthentication", "SEMgrSvc",
    // Камера
    "FrameServer", "FrameServerMonitor",
    // Производители. NVDisplay.ContainerLocalSystem сюда не добавлять: без неё не открывается Панель управления NVIDIA
    "FMAPOService", "DolbyDAXAPI", "RtkAudioUniversalService", "AMD Crash Defender Service", "AMD External Events Utility", "amdfendr",
    "ArmouryCrateControlInterface", "AsusAppService", "ASUSOptimization", "ASUSSoftwareManager", "ASUSSwitch", "ASUSSystemAnalysis",
    "ASUSSystemDiagnosis", "MicrosoftCopilotElevationService", "GoogleUpdaterInternalService*", "GoogleUpdaterService*",
    "GoogleChromeElevationService", "edgeupdate", "edgeupdatem",
    // Store, смарт-карты
    "AppIDSvc", "ApxSvc", "CertPropSvc", "SCardSvr", "ScDeviceEnum",
    // Устаревшие и редкие
    "OneSyncSvc", "StiSvc", "MapsBroker", "RetailDemo", "SharedRealitySvc", "wisvc", "PhoneSvc", "Fax", "AutoTimeUpdater",
    "bdmshelp32", "ICCSVC", "SmsRouter", "WpcMonSvc", "AppVClient", "SCPolicySvc", "SNMPTRAP", "UevAgentService", "WMPNetworkSvc",
    "SessionEnv", "FvSvc", "WSearch", "DisplayEnhancementService", "ADPSvc", "AppMgmt", "autotimesvc", "AxInstSV", "dcsvc",
    "DmEnrollmentSvc", "embeddedmode", "EntAppSvc", "cloudidsvc", "CscService", "EFS", "hpatchmon", "KtmRm", "MSDTC", "LocalKdc",
    "McpManagementService", "MSiSCSI", "PeerDistSvc", "perceptionsimulation", "QWAVE", "fhsvc", "McmSvc", "midisrv", "refsdedupsvc",
    "RpcLocator", "TieringEngineService", "WalletService", "Wecsvc", "smphost", "WManSvc", "workfolderssvc", "WSAIFabricSvc", "wuqisvc",
    "ZTHELPER", "AssignedAccessManagerSvc", "MsKeyboardFilter", "Sense", "WEPHOSTSVC", "wlpasvc", "BDESVC", "WPDBusEnum",
    // Удалённый доступ
    "ssh-agent", "TermService", "UmRdpService", "TapiSrv",
    "IpxlatCfgSvc", "tzautoupdate",
];

/// Службы вкладки «Критические».
pub const CRITICAL: &[&str] = &[
    "RpcSs", "RpcEptMapper", "DcomLaunch", "LSM", "SamSs", "Power", "BrokerInfrastructure", "CoreMessagingRegistrar",
    "WwanSvc", "EapHost", "dot3svc", "wcncsvc", "WFDSConMgrSvc", "Dnscache", "nsi", "BFE", "mpssvc", "Dhcp", "Wcmsvc", "netprofm",
    "NlaSvc", "NcbService", "WlanSvc", "lfsvc", "WinHttpAutoProxySvc", "RmSvc", "DusmSvc", "LanmanWorkstation", "iphlpsvc", "Netman",
    "NetSetupSvc", "CloudflareWARP", "CDPSvc", "NcaSvc", "ncsi",
    "ProfSvc", "UserManager", "gpsvc", "EventLog", "EventSystem", "SENS", "SystemEventsBroker",
    "bthserv", "BTAGService", "BthAvctpSvc",
    "ShellHWDetection", "DsmSvc", "PlugPlay", "DeviceAssociationService", "DeviceInstall", "DevQueryBroker", "hidserv", "camsvc",
    "SensorDataService", "SensorService", "SensrSvc", "DPS",
    "Schedule", "Winmgmt", "msiserver", "COMSysApp", "defragsvc",
    "CryptSvc", "KeyIso", "SecurityHealthService", "sppsvc", "NgcSvc", "VaultSvc", "seclogon", "WdNisSvc", "webthreatdefsvc",
    "StateRepository", "StorSvc", "VSS", "swprv", "vds", "SDRSVC", "wbengine", "svsvc",
    "FontCache", "TextInputManagementService", "Themes", "DispBrokerDesktopSvc", "GraphicsPerfSvc", "PerfHost", "AppReadiness", "LxpSvc",
    "AudioSrv", "AudioEndpointBuilder",
    "AppXSvc", "WpnService", "WpnUserService*", "cbdhsvc*", "ClipSVC", "InstallService", "DoSvc", "PushToInstall", "UsoSvc",
    "Appinfo", "BITS", "TrustedInstaller", "wuauserv", "WinDefend", "wscsvc", "LicenseManager", "TimeBrokerSvc", "TokenBroker", "wlidsvc",
    "DsSvc", "W32Time", "WarpJITSvc", "wmiApSrv", "DialogBlockingService", "MDCoreSvc", "shpamsvc", "WaaSMedicSvc",
];

pub struct FixPack {
    pub name: &'static str,
    pub what: &'static str,
    pub services: &'static [&'static str],
}

/// Наборы вкладки «Исправления».
pub const FIX_PACKS: [FixPack; 19] = [
    FixPack { name: "Wi-Fi и беспроводные сети", what: "Автонастройка WLAN и WWAN, EAP, подключение к сетям Wi-Fi", services: &["WlanSvc", "WwanSvc", "EapHost", "wcncsvc", "dot3svc", "WFDSConMgrSvc", "NlaSvc"] },
    FixPack { name: "Bluetooth", what: "Беспроводные наушники, колонки, клавиатуры", services: &["bthserv", "BTAGService", "BthAvctpSvc"] },
    FixPack { name: "Принтер", what: "Печать, сканирование, факс", services: &["Spooler", "PrintNotify", "PrintWorkflowUserSvc", "WiaRpc", "PrintDeviceConfigurationService", "PrintScanBrokerService"] },
    FixPack { name: "Windows Hello", what: "ПИН-код, отпечаток пальца, распознавание лица", services: &["WbioSrvc", "NgcCtnrSvc", "NaturalAuthentication"] },
    FixPack { name: "Xbox и Game Pass", what: "Приложение Xbox, Game Pass, облачные сохранения", services: &["XblAuthManager", "XblGameSave", "XboxGipSvc", "XboxNetApiSvc"] },
    FixPack { name: "Поиск Windows", what: "Индексация и поиск файлов", services: &["WSearch"] },
    FixPack { name: "Общие папки (SMB)", what: "Общие папки и сетевые диски", services: &["LanmanWorkstation", "LanmanServer", "lmhosts"] },
    FixPack { name: "Буфер обмена (Win+V)", what: "Журнал буфера обмена", services: &["cbdhsvc"] },
    FixPack { name: "Панель управления NVIDIA", what: "Панель NVIDIA и её пункт в меню рабочего стола", services: &["NVDisplay.ContainerLocalSystem"] },
    FixPack { name: "DLNA и Smart TV", what: "Трансляция на телевизор по локальной сети", services: &["SSDPSRV", "upnphost", "WFDSConMgrSvc", "fdPHost", "FDResPub"] },
    FixPack { name: "Веб-камера", what: "Камера для звонков и записи", services: &["camsvc", "FrameServer", "FrameServerMonitor"] },
    FixPack { name: "Wi-Fi с сертификатом", what: "EAP-аутентификация, корпоративный Wi-Fi", services: &["EapHost"] },
    FixPack { name: "Приложения UWP", what: "Ножницы, Калькулятор, Почта и другие", services: &["AppXSvc"] },
    FixPack { name: "ЭЦП (NCLayer)", what: "Электронная подпись, смарт-карты", services: &["CertPropSvc", "SCardSvr", "ScDeviceEnum"] },
    FixPack { name: "VPN Windows", what: "VPN-подключения средствами Windows", services: &["RasMan", "SstpSvc"] },
    FixPack { name: "Hyper-V и WSL2", what: "Виртуализация, WSL2, Docker, песочница", services: &["vmcompute", "HvHost", "vid", "nvagent"] },
    FixPack { name: "Microsoft Store", what: "Установка и обновление приложений из Store", services: &["ClipSVC", "AppXSvc"] },
    FixPack { name: "Значки устройств", what: "Описания и значки принтеров и флешек", services: &["DsmSvc"] },
    FixPack { name: "Факс", what: "Отправка и приём факсов", services: &["Fax"] },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Recommended,
    Other,
    Critical,
}

/// Сравнение с образцом: «*» в конце — любое продолжение.
fn matches(name: &str, pattern: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(p) => name.len() >= p.len() && name[..p.len()].eq_ignore_ascii_case(p),
        None => name.eq_ignore_ascii_case(pattern),
    }
}

/// Пользовательская служба «Имя_1a2b3» → «Имя»: у каждого пользователя своя копия.
pub fn base_name(name: &str) -> Option<&str> {
    let (base, tail) = name.rsplit_once('_')?;
    (!base.is_empty() && tail.len() >= 4 && tail.bytes().all(|b| b.is_ascii_hexdigit())).then_some(base)
}

pub fn category(name: &str) -> Category {
    let n = base_name(name).unwrap_or(name);
    if CRITICAL.iter().any(|p| matches(n, p) || matches(name, p)) {
        Category::Critical
    } else if RECOMMENDED.iter().any(|p| matches(n, p) || matches(name, p)) {
        Category::Recommended
    } else {
        Category::Other
    }
}

/// Без помощника по входу Microsoft могут не запускаться приложения из Store.
/// Оставляем возможность вернуть запуск вручную, если служба уже отключена.
pub fn can_disable(name: &str) -> bool {
    !base_name(name).unwrap_or(name).eq_ignore_ascii_case("wlidsvc")
}

/// Строка таблицы. Пользовательские копии собраны под шаблоном.
#[derive(Clone, Debug)]
pub struct Row {
    pub name: String,
    pub display: String,
    pub description: String,
    pub running: usize,
    pub instances: Vec<String>,
    pub start: Option<u32>,
    pub category: Category,
}

pub fn rows(e: &Engine) -> Vec<Row> {
    let mut rows: Vec<Row> = vec![];
    for s in crate::sys::services() {
        let start = e.service(&s.name).map(|c| c.start);
        let (key, display) = match base_name(&s.name) {
            Some(b) => (b.to_string(), s.display.trim_end_matches(|c: char| c.is_ascii_hexdigit()).trim_end_matches('_').to_string()),
            None => (s.name.clone(), s.display.clone()),
        };
        if let Some(r) = rows.iter_mut().find(|r| r.name == key) {
            r.instances.push(s.name.clone());
            r.running += usize::from(s.running);
            continue;
        }
        rows.push(Row {
            category: category(&key),
            description: crate::sys::service_description(e, &key),
            start: if key == s.name { start } else { e.service(&key).map(|c| c.start).or(start) },
            instances: vec![s.name],
            running: usize::from(s.running),
            name: key,
            display,
        });
    }
    // Сначала то, что ещё можно отключить
    rows.sort_by_key(|r| (r.start == Some(4), r.display.to_lowercase()));
    rows
}

pub fn start_label(start: Option<u32>) -> &'static str {
    match start {
        Some(0 | 1) => "при загрузке",
        Some(2) => "автоматически",
        Some(3) => "вручную",
        Some(4) => "отключена",
        _ => "—",
    }
}

/// Применяет выбранные типы запуска. Шаблон пользовательской службы меняется вместе с копиями.
pub fn apply(e: &mut Engine, changes: &[(String, StartType)]) -> Res<usize> {
    // Проверяем весь список до первого изменения, в том числе при старых отметках в окне.
    if changes.iter().any(|(name, start)| *start == StartType::Disabled && !can_disable(name)) {
        return Err("Список не применён. Для службы входа Microsoft (wlidsvc) выбран неподдерживаемый тип запуска «Отключить».".into());
    }
    e.begin("tool.services", "Службы Windows");
    let mut done = 0;
    let mut errors = vec![];
    for (name, start) in changes {
        let mut names = vec![name.clone()];
        names.extend(crate::sys::services().into_iter().map(|s| s.name).filter(|n| base_name(n) == Some(name.as_str())));
        for n in names {
            match e.set_service_start(&n, *start) {
                Ok(()) => {
                    done += 1;
                    if *start == StartType::Disabled && crate::sys::service_running(&n) == Some(true) {
                        e.stop_service(&n)?;
                    }
                }
                Err(why) => errors.push(format!("{n}: {why}")),
            }
        }
    }
    e.finish(None, true, true)?;
    e.reboot_needed |= done > 0;
    for x in &errors {
        e.log(Level::Warn, x);
    }
    match errors.first() {
        Some(first) if done == 0 => Err(first.clone()),
        _ => Ok(done),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    #[test]
    fn sign_in_assistant_cannot_be_disabled_even_in_a_batch() {
        let mut sb = Sandbox::new();
        let e = &mut sb.e;
        e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Services\wlidsvc", "Start", 3).unwrap();
        e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Services\Spooler", "Start", 2).unwrap();
        for name in ["wlidsvc", "WlidSvc", "WLIDSVC_12abc"] {
            assert_eq!(category(name), Category::Critical);
            assert!(!can_disable(name));
            let batch = [("Spooler".into(), StartType::Disabled), (name.into(), StartType::Disabled)];
            assert!(apply(e, &batch).unwrap_err().contains("wlidsvc"));
        }
        assert_eq!(e.service("wlidsvc").unwrap().start, 3);
        assert_eq!(e.service("Spooler").unwrap().start, 2);
        assert!(e.calls.is_empty() && e.record("tool.services").is_none());
        assert!(RECOMMENDED.iter().all(|name| can_disable(name)));
    }

    #[test]
    fn categories_and_user_services() {
        assert_eq!(base_name("cbdhsvc_1a2b3"), Some("cbdhsvc"));
        assert_eq!(base_name("AMD External Events Utility"), None);
        assert_eq!(base_name("vmic_vss"), None);
        assert_eq!(category("cbdhsvc_4f2a1"), Category::Critical);
        assert_eq!(category("GoogleUpdaterService128.0"), Category::Recommended);
        assert_eq!(category("DiagTrack"), Category::Recommended);
        assert_eq!(category("wuauserv"), Category::Critical);
        assert_eq!(category("Steam Client Service"), Category::Other);
        assert!(RECOMMENDED.iter().all(|r| !CRITICAL.contains(r)), "служба в двух списках");
    }
}
