//! Таблица служб. Изменения идут через ядро в запись «tool.services», поэтому любую службу можно
//! вернуть кнопкой «Вернуть как было».

use crate::engine::system::StartType;
use crate::engine::{Engine, Level, Mode, Res};
use crate::pnp;
use crate::sys::Sys;
use std::path::{Path, PathBuf};

/// Службы для группового отключения.
pub const RECOMMENDED: &[&str] = &[
    // Телеметрия и диагностика
    "DiagTrack", "diagsvc", "WdiServiceHost", "WdiSystemHost", "InventorySvc", "WerSvc", "wercplsupport", "dmwappushservice",
    "PcaSvc", "SysMain", "TrkWks", "TroubleshootingSvc", "pla", "whesvc",
    // Xbox
    "XblAuthManager", "XblGameSave", "XboxGipSvc", "XboxNetApiSvc", "BcastDVRUserService", "GameInputSvc", "GamingServices", "GamingServicesNet",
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
    FixPack { name: "Xbox и Game Pass", what: "Приложение Xbox, Game Pass, облачные сохранения", services: &["XblAuthManager", "XblGameSave", "XboxGipSvc", "XboxNetApiSvc", "GamingServices", "GamingServicesNet"] },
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
    FixPack { name: "Hyper-V и WSL2", what: "Виртуализация, WSL2, Docker, песочница", services: &["vmcompute", "HvHost", "vid", "hns", "nvagent", "SharedAccess"] },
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

/// Службы интеграции Hyper-V. Если Windows сама работает в виртуальной машине Hyper-V, через них идут
/// синхронизация времени, выключение из диспетчера Hyper-V и PowerShell Direct.
const HYPERV_GUEST: [&str; 8] =
    ["vmicguestinterface", "vmicheartbeat", "vmickvpexchange", "vmicrdv", "vmicshutdown", "vmictimesync", "vmicvmsession", "vmicvss"];

/// Windows работает в виртуальной машине Hyper-V.
fn hyperv_guest(e: &Engine) -> bool {
    let bios = r"HKLM\HARDWARE\DESCRIPTION\System\BIOS";
    e.reg_str(bios, "SystemManufacturer").as_deref() == Some("Microsoft Corporation")
        && e.reg_str(bios, "SystemProductName").as_deref() == Some("Virtual Machine")
}

/// Службы, без которых не работают виртуальные машины этого компьютера: запуск машин (vmcompute, HvHost,
/// драйвер vid), сеть «Default Switch» и сеть WSL2 (hns, nvagent, SharedAccess) и диски VHD (smphost: Get-Disk,
/// New-Partition).
const HYPERV_HOST: [&str; 7] = ["vmcompute", "HvHost", "vid", "hns", "nvagent", "SharedAccess", "smphost"];

/// Службы программ, которые запускают виртуальные машины Hyper-V: сам Hyper-V, WSL (из Store и из состава Windows)
/// и Docker Desktop.
const HYPERV_USERS: [&str; 4] = ["vmms", "WslService", "LxssManager", "com.docker.service"];

/// На компьютере есть Hyper-V, WSL, Docker или Песочница Windows: их служба установлена и не отключена.
fn hyperv_host(e: &Engine) -> bool {
    HYPERV_USERS.iter().any(|n| e.service(n).is_some_and(|c| c.start != 4))
        || e.mode() != Mode::Test && crate::engine::system_root().join(r"System32\WindowsSandbox.exe").exists()
}

/// Чем пользуются на этом компьютере. Службы этих возможностей «Максимум» не отключает.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InUse {
    printer: bool,
    scanner: bool,
    camera: bool,
    biometrics: bool,
    pin: bool,
    vpn: bool,
    smart_card: bool,
    shares: bool,
    brightness: bool,
    encrypted: bool,
}

/// Принтеры, которые Windows и Office создают сами: печать в файл и факс.
const VIRTUAL_PRINTERS: [&str; 6] = ["print to pdf", "xps document writer", "microsoft shared fax", "onenote", "software printer driver", "enhanced point and print"];

/// Есть ли в телефонной книге Windows подключения (VPN и модем): у каждого свой раздел «[имя]».
fn has_connections(book: &Path) -> bool {
    std::fs::read(book).is_ok_and(|b| String::from_utf8_lossy(&b).lines().any(|l| l.trim_start().starts_with('[')))
}

impl InUse {
    fn read(e: &Engine, s: &Sys) -> Self {
        let printers = r"HKLM\SYSTEM\CurrentControlSet\Control\Print\Printers";
        let real = |name: &String| {
            let driver = e.reg_str(&format!(r"{printers}\{name}"), "Printer Driver").unwrap_or_default().to_lowercase();
            !driver.is_empty() && !VIRTUAL_PRINTERS.iter().any(|v| driver.contains(v))
        };
        // ПИН-код: 1 — задан, 2 — не задан
        let pin = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\Credential Providers\{D6886603-9D2F-4EB2-B667-1971041FA96B}";
        let books = ["ProgramData", "APPDATA"].into_iter().filter_map(std::env::var_os).map(|d| PathBuf::from(d).join(r"Microsoft\Network\Connections\Pbk\rasphone.pbk"));
        // Веб-камера со старым драйвером числится в одном классе со сканерами
        let images = pnp::present(pnp::IMAGE);
        let webcam = |id: &String| pnp::driver(id).is_some_and(|d| d.eq_ignore_ascii_case("usbvideo"));
        Self {
            printer: e.subkeys(printers).iter().any(real) || !e.subkeys(r"HKCU\Printers\Connections").is_empty(),
            scanner: images.iter().any(|id| !webcam(id)),
            camera: !pnp::present(pnp::CAMERA).is_empty() || images.iter().any(webcam),
            biometrics: !pnp::present(pnp::BIOMETRIC).is_empty(),
            pin: e.subkeys(pin).iter().any(|user| e.reg_u32(&format!(r"{pin}\{user}"), "LogonCredsAvailable") == Some(1)),
            vpn: books.into_iter().any(|b| has_connections(&b)),
            smart_card: !pnp::present(pnp::SMART_CARD_READER).is_empty(),
            shares: !e.value_names(r"HKLM\SYSTEM\CurrentControlSet\Services\LanmanServer\Shares").is_empty(),
            brightness: s.laptop,
            encrypted: s.probe.as_ref().and_then(|p| p.bit_locker).is_some_and(|v| v != 0),
        }
    }

    /// Чем занята служба: «принтер», «ПИН-код».
    fn reason(&self, service: &str) -> Option<&'static str> {
        let used: [(bool, &'static str, &[&str]); 10] = [
            (self.printer, "принтер", &["Spooler", "PrintNotify", "PrintWorkflowUserSvc", "WiaRpc", "PrintDeviceConfigurationService", "PrintScanBrokerService"]),
            (self.scanner, "сканер", &["StiSvc", "WiaRpc", "PrintScanBrokerService"]),
            (self.camera, "камера", &["FrameServer", "FrameServerMonitor"]),
            (self.biometrics, "отпечаток пальца или распознавание лица", &["WbioSrvc", "NgcCtnrSvc", "NaturalAuthentication"]),
            (self.pin, "вход по ПИН-коду", &["NgcCtnrSvc"]),
            (self.vpn, "VPN-подключение Windows", &["RasMan", "SstpSvc", "IKEEXT", "PolicyAgent"]),
            (self.smart_card, "считыватель смарт-карт", &["SCardSvr", "ScDeviceEnum", "CertPropSvc", "SCPolicySvc"]),
            (self.shares, "общие папки этого компьютера", &["LanmanServer", "lmhosts", "FDResPub"]),
            (self.brightness, "яркость экрана ноутбука", &["DisplayEnhancementService"]),
            (self.encrypted, "шифрование диска BitLocker", &["BDESVC"]),
        ];
        used.into_iter().find(|(on, _, list)| *on && list.iter().any(|n| n.eq_ignore_ascii_case(service))).map(|x| x.1)
    }
}

/// Где работает Windows: в виртуальной машине Hyper-V (`guest`) или с установленным Hyper-V, WSL или Docker (`host`).
#[derive(Clone, Copy, Default)]
struct Machine {
    guest: bool,
    host: bool,
}

/// Категория службы на этом компьютере: в виртуальной машине Hyper-V критические её службы интеграции,
/// на компьютере с Hyper-V — службы, без которых не работают его виртуальные машины.
fn category_here(name: &str, m: Machine) -> Category {
    let listed = |list: &[&str]| list.iter().any(|g| name.eq_ignore_ascii_case(g));
    if (m.guest && listed(&HYPERV_GUEST)) || (m.host && listed(&HYPERV_HOST)) { Category::Critical } else { category(name) }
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

/// Службы для группового отключения, которые есть в системе, ещё не отключены и здесь никому не нужны.
pub fn to_disable(rows: &[Row]) -> Vec<&Row> {
    rows.iter().filter(|r| r.category == Category::Recommended && r.start != Some(4) && r.used.is_none() && can_disable(&r.name)).collect()
}

/// Рекомендованные службы, которые остаются включёнными, потому что ими пользуются.
pub fn kept(rows: &[Row]) -> Vec<&Row> {
    rows.iter().filter(|r| r.category == Category::Recommended && r.start != Some(4) && r.used.is_some()).collect()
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
    /// Чем служба занята на этом компьютере: групповое отключение её не трогает.
    pub used: Option<&'static str>,
}

pub fn rows(e: &Engine, s: &Sys) -> Vec<Row> {
    let in_use = InUse::read(e, s);
    let mut rows: Vec<Row> = vec![];
    let here = Machine { guest: hyperv_guest(e), host: hyperv_host(e) };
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
            category: category_here(&key, here),
            used: in_use.reason(&key),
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
            // Тип запуска уже такой: копия «отключена» исказила бы возврат, если службу отключил другой пункт
            if *start == StartType::Disabled && e.service(&n).is_some_and(|c| c.start == 4) {
                continue;
            }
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

    /// В виртуальной машине Hyper-V без служб интеграции машина теряет связь с диспетчером.
    #[test]
    fn hyperv_integration_services_are_critical_only_inside_hyperv() {
        let mut sb = Sandbox::new();
        let e = &mut sb.e;
        assert!(!hyperv_guest(e));
        let guest = Machine { guest: true, host: false };
        assert_eq!(category_here("vmicheartbeat", Machine::default()), Category::Recommended);
        let bios = r"HKLM\HARDWARE\DESCRIPTION\System\BIOS";
        e.set_reg(bios, "SystemManufacturer", "Microsoft Corporation").unwrap();
        e.set_reg(bios, "SystemProductName", "Virtual Machine").unwrap();
        assert!(hyperv_guest(e));
        assert_eq!(category_here("vmicheartbeat", guest), Category::Critical);
        assert_eq!(category_here("vmcompute", guest), Category::Recommended);
    }

    /// Службы Hyper-V этого компьютера: категория и что отметит «Максимум».
    #[test]
    #[ignore = "читает настоящую систему"]
    fn hyperv_services_of_this_computer() {
        let e = Engine::new(crate::engine::Mode::ReadOnly, Engine::default_data_dir()).unwrap();
        let mut s = Sys::read(&e);
        s.probe = crate::sys::Probe::read(&e);
        println!("Используется: {:?}", InUse::read(&e, &s));
        let rows = rows(&e, &s);
        println!("Hyper-V, WSL или Docker установлены: {}", hyperv_host(&e));
        for r in kept(&rows) {
            println!("остаётся {}: {:?}", r.name, r.used);
        }
        for r in rows.iter().filter(|r| HYPERV_HOST.iter().any(|h| r.name.eq_ignore_ascii_case(h))) {
            println!("{}: {:?}, запуск {}", r.name, r.category, start_label(r.start));
        }
        let marked: Vec<&str> = to_disable(&rows).iter().map(|r| r.name.as_str()).filter(|n| HYPERV_HOST.iter().any(|h| n.eq_ignore_ascii_case(h))).collect();
        println!("«Максимум» отметит из них: {marked:?}");
        println!("«Максимум» отключит: {:?}", to_disable(&rows).iter().map(|r| (&r.name, r.start, r.running)).collect::<Vec<_>>());
        assert!(!hyperv_host(&e) || marked.is_empty());
    }

    /// На компьютере с Hyper-V «Максимум» не отключает службы, без которых не запускаются его машины.
    #[test]
    fn hyperv_host_services_are_critical_where_hyperv_is_installed() {
        let mut sb = Sandbox::new();
        let e = &mut sb.e;
        let vmms = r"HKLM\SYSTEM\CurrentControlSet\Services\vmms";
        assert!(!hyperv_host(e), "Hyper-V не установлен");
        e.set_reg(vmms, "Start", 4).unwrap();
        assert!(!hyperv_host(e), "Hyper-V отключён");
        e.set_reg(vmms, "Start", 3).unwrap();
        assert!(hyperv_host(e));
        let host = Machine { guest: false, host: true };
        for name in HYPERV_HOST {
            assert_eq!(category(name), Category::Recommended, "{name}: без Hyper-V отключается");
            assert_eq!(category_here(name, host), Category::Critical, "{name}");
        }
        assert_eq!(category_here("VMCOMPUTE", host), Category::Critical);
        assert_eq!(category_here("vmicheartbeat", host), Category::Recommended, "службы интеграции нужны только внутри машины");
        let row = |name: &str| Row {
            name: name.into(),
            display: name.into(),
            description: String::new(),
            running: 0,
            instances: vec![name.into()],
            start: Some(3),
            category: category_here(name, host),
            used: None,
        };
        let rows = [row("vmcompute"), row("HvHost"), row("smphost"), row("DiagTrack")];
        assert_eq!(to_disable(&rows).iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["DiagTrack"]);
    }

    /// WSL2 и Docker запускают машину Hyper-V, даже когда самого Hyper-V в Windows нет.
    #[test]
    fn wsl_and_docker_keep_hyperv_services() {
        for name in ["WslService", "LxssManager", "com.docker.service"] {
            let mut sb = Sandbox::new();
            let key = format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}");
            assert!(!hyperv_host(&sb.e));
            sb.e.set_reg(&key, "Start", 4).unwrap();
            assert!(!hyperv_host(&sb.e), "{name} отключена");
            sb.e.set_reg(&key, "Start", 2).unwrap();
            assert!(hyperv_host(&sb.e), "{name}");
        }
    }

    /// Службы того, чем пользуются на этом компьютере, групповое отключение не трогает.
    #[test]
    fn services_in_use_are_kept() {
        let mut sb = Sandbox::new();
        let (e, mut s) = (&mut sb.e, Sys { laptop: false, ..Sys::sample() });
        let printers = r"HKLM\SYSTEM\CurrentControlSet\Control\Print\Printers";
        let pin = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\Credential Providers\{D6886603-9D2F-4EB2-B667-1971041FA96B}\S-1-5-21-1";
        // Печать в PDF, незаданный ПИН-код и настольный компьютер ничего не держат
        e.set_reg(&format!(r"{printers}\Microsoft Print to PDF"), "Printer Driver", "Microsoft Print To PDF").unwrap();
        e.set_reg(pin, "LogonCredsAvailable", 2).unwrap();
        let idle = InUse::read(e, &s);
        assert!(!idle.printer && !idle.pin && !idle.shares && !idle.brightness && !idle.encrypted, "{idle:?}");

        e.set_reg(&format!(r"{printers}\HP"), "Printer Driver", "Microsoft IPP Class Driver").unwrap();
        e.set_reg(pin, "LogonCredsAvailable", 1).unwrap();
        e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Services\LanmanServer\Shares", "Игры", "Path=D:\\Games").unwrap();
        s.laptop = true;
        s.probe = Some(serde_json::from_str(r#"{"BitLocker":1}"#).unwrap());
        let busy = InUse::read(e, &s);
        assert!(busy.printer && busy.pin && busy.shares && busy.brightness && busy.encrypted, "{busy:?}");
        assert_eq!(InUse { printer: true, ..InUse::default() }.reason("spooler"), Some("принтер"));
        assert_eq!(InUse { pin: true, ..InUse::default() }.reason("NgcCtnrSvc"), Some("вход по ПИН-коду"));
        assert_eq!(InUse::default().reason("Spooler"), None);

        let row = |name: &str, used| Row { name: name.into(), display: name.into(), description: String::new(), running: 0, instances: vec![], start: Some(3), category: category(name), used };
        let rows = [row("Spooler", busy.reason("Spooler")), row("DiagTrack", busy.reason("DiagTrack"))];
        assert_eq!(to_disable(&rows).iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["DiagTrack"]);
        assert_eq!(kept(&rows).iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Spooler"]);

        let book = std::env::temp_dir().join(format!("kazuma-pbk-{}", std::process::id()));
        assert!(!has_connections(&book));
    }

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

    /// Службу уже отключил другой пункт: её исходный тип запуска знает он, вторая копия не нужна.
    #[test]
    fn services_disabled_by_another_item_are_not_recorded_again() {
        let mut sb = Sandbox::new();
        let e = &mut sb.e;
        for (name, start) in [("DiagTrack", 4), ("Spooler", 2)] {
            e.set_reg(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}"), "Start", start).unwrap();
        }
        apply(e, &[("DiagTrack".into(), StartType::Disabled), ("Spooler".into(), StartType::Disabled)]).unwrap();
        let saved: Vec<&str> = e.record("tool.services").unwrap().services.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(saved, ["Spooler"]);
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
