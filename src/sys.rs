//! Сведения о системе, только чтение: Windows, железо, видеокарты, сеть, Steam и CS2.

use crate::engine::{Engine, Mode};
use crate::health::{AvProduct, Hotfix, MpPrefs, MpStatus, TaskState};
use crate::smbios::{self, RamModule};
use crate::vdf::Vdf;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATE_ALL,
    SERVICE_STATUS, SERVICE_WIN32,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::UI::Shell::IsUserAnAdmin;

pub const NET_CLASS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4D36E972-E325-11CE-BFC1-08002bE10318}";
const GPU_CLASS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
const CS2_DIR: &str = "Counter-Strike Global Offensive";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

#[derive(Clone, Debug)]
pub struct Gpu {
    pub name: String,
    pub vendor: Vendor,
    pub driver: String,
}

#[derive(Clone, Debug, Default)]
pub struct Sys {
    pub os_name: String,
    /// «25H2».
    pub release: String,
    pub build: u32,
    pub revision: u32,
    pub elevated: bool,
    pub safe_mode: bool,
    pub cpu: String,
    pub threads: usize,
    pub ram_gb: u64,
    pub ram: Vec<RamModule>,
    pub laptop: bool,
    pub bios_date: Option<String>,
    pub gpus: Vec<Gpu>,
    pub steam: Option<PathBuf>,
    pub cs2: Option<PathBuf>,
    /// Медленные сведения (PowerShell): появляются через секунду-две после запуска.
    pub probe: Option<Probe>,
}

/// Сведения, которые есть только в командлетах PowerShell и CIM. Читаются одним запросом.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Probe {
    pub adapters: Vec<Adapter>,
    pub bindings: Vec<Binding>,
    pub rsc: Option<String>,
    pub pcf: Option<String>,
    pub game_bar: Option<bool>,
    pub defender: Option<DefenderPrefs>,
    /// Сводное состояние службы, антивируса и защиты в реальном времени по Get-MpComputerStatus.
    pub defender_healthy: Option<bool>,
    /// Подробный отчёт Get-MpComputerStatus и Get-MpPreference для страницы «Защита и обновления».
    pub mp: Option<MpStatus>,
    pub mp_prefs: Option<MpPrefs>,
    /// Антивирусы, зарегистрированные в Центре безопасности Windows.
    #[serde(deserialize_with = "crate::health::list")]
    pub antivirus: Vec<AvProduct>,
    /// Задачи планировщика Центра обновления и Защитника (`UpdatesProbe`).
    #[serde(deserialize_with = "crate::health::list")]
    pub tasks: Vec<TaskState>,
    /// Последнее установленное обновление Windows (`UpdatesProbe`).
    pub hotfix: Option<Hotfix>,
    pub vbs_status: Option<i32>,
    pub hvci_running: Option<bool>,
    /// Процессор и UEFI дают защиту DMA: IOMMU (AMD-Vi, Intel VT-d) включён.
    pub dma_protection: Option<bool>,
    pub bit_locker: Option<i32>,
    pub recall: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Adapter {
    pub name: String,
    pub up: bool,
    pub description: String,
    pub driver: String,
    pub guid: String,
    pub wifi: bool,
    pub speed: String,
    pub index: u32,
    /// NDIS или NetAdapterCx — по содержимому файла драйвера.
    #[serde(skip)]
    pub model: &'static str,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Binding {
    pub name: String,
    pub component: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct DefenderPrefs {
    pub paths: Vec<String>,
    pub processes: Vec<String>,
}

const PROBE: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$o = [ordered]@{}
$o.Adapters = @(Get-NetAdapter -Physical | ForEach-Object { [ordered]@{ Name = $_.Name; Up = ($_.Status -eq 'Up'); Description = [string]$_.InterfaceDescription; Driver = [string]$_.DriverFileName; Guid = [string]$_.InterfaceGuid; Wifi = ([string]$_.PhysicalMediaType -match '802\.11' -or [int]$_.NdisPhysicalMedium -eq 9); Speed = [string]$_.LinkSpeed; Index = [int]$_.ifIndex } })
$names = @($o.Adapters | ForEach-Object { $_.Name })
if ($names.Count) { $o.Bindings = @(Get-NetAdapterBinding -Name $names -ComponentID ms_lldp, ms_lltdio, ms_rspndr | ForEach-Object { [ordered]@{ Name = $_.Name; Component = $_.ComponentID; Enabled = [bool]$_.Enabled } }) }
$g = Get-NetOffloadGlobalSetting; if ($g) { $o.Rsc = [string]$g.ReceiveSegmentCoalescing; $o.Pcf = [string]$g.PacketCoalescingFilter }
$o.GameBar = [bool](Get-AppxPackage -Name Microsoft.XboxGamingOverlay)
$av = Get-MpComputerStatus
if ($av) {
  $o.DefenderHealthy = ($av.AMServiceEnabled -and $av.AntivirusEnabled -and $av.RealTimeProtectionEnabled)
  $sig = ''; if ($av.AntivirusSignatureLastUpdated) { $sig = $av.AntivirusSignatureLastUpdated.ToString('yyyy-MM-ddTHH:mm') }
  $o.Mp = [ordered]@{ Service = [bool]$av.AMServiceEnabled; Antivirus = [bool]$av.AntivirusEnabled; Antispyware = [bool]$av.AntispywareEnabled; RealTime = [bool]$av.RealTimeProtectionEnabled; Behavior = [bool]$av.BehaviorMonitorEnabled; Ioav = [bool]$av.IoavProtectionEnabled; OnAccess = [bool]$av.OnAccessProtectionEnabled; Nis = [bool]$av.NISEnabled; Tamper = $av.IsTamperProtected; Mode = [string]$av.AMRunningMode; Product = [string]$av.AMProductVersion; Engine = [string]$av.AMEngineVersion; Signature = [string]$av.AntivirusSignatureVersion; SignatureDate = $sig; SignatureAge = [int64]$av.AntivirusSignatureAge; QuickScanAge = [int64]$av.QuickScanAge; FullScanAge = [int64]$av.FullScanAge }
}
$p = Get-MpPreference
if ($p) {
  $o.Defender = [ordered]@{ Paths = @($p.ExclusionPath | Where-Object { $_ -and $_ -notlike 'N/A*' }); Processes = @($p.ExclusionProcess | Where-Object { $_ -and $_ -notlike 'N/A*' }) }
  $o.MpPrefs = [ordered]@{ Maps = [int]$p.MAPSReporting; Samples = [int]$p.SubmitSamplesConsent; Pua = [int]$p.PUAProtection; Folders = [int]$p.EnableControlledFolderAccess; Network = [int]$p.EnableNetworkProtection; RealtimeOff = [bool]$p.DisableRealtimeMonitoring }
}
$o.Antivirus = @(Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct | ForEach-Object { [ordered]@{ Name = [string]$_.displayName; State = [int64]$_.productState } })
$d = Get-CimInstance -ClassName Win32_DeviceGuard -Namespace root\Microsoft\Windows\DeviceGuard; if ($d) { $o.VbsStatus = [int]$d.VirtualizationBasedSecurityStatus; $o.HvciRunning = (@($d.SecurityServicesRunning) -contains 2); $o.DmaProtection = (@($d.AvailableSecurityProperties) -contains 3) }
$v = Get-CimInstance -Namespace root\CIMV2\Security\MicrosoftVolumeEncryption -ClassName Win32_EncryptableVolume -Filter "DriveLetter='$env:SystemDrive'"; if ($v) { $o.BitLocker = [int]$v.ConversionStatus }
$r = Get-WindowsOptionalFeature -Online -FeatureName Recall; if ($r) { $o.Recall = [string]$r.State }
$o | ConvertTo-Json -Depth 4 -Compress
"#;

/// Задачи планировщика и последнее обновление: около двух секунд, поэтому отдельный запрос —
/// при запуске, по кнопке «Обновить» и после изменения пунктов защиты и обновлений.
const PROBE_UPDATES: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$o = [ordered]@{}
$o.Tasks = @(Get-ScheduledTask -TaskPath '\Microsoft\Windows\WindowsUpdate\', '\Microsoft\Windows\UpdateOrchestrator\', '\Microsoft\Windows\InstallService\', '\Microsoft\Windows\WaaSMedic\', '\Microsoft\Windows\Windows Defender\', '\Microsoft\Windows\Device Setup\', '\Microsoft\Windows\Plug and Play\' | ForEach-Object { [ordered]@{ Path = [string]($_.TaskPath + $_.TaskName); State = [string]$_.State } })
$h = Get-HotFix | Where-Object { $_.InstalledOn } | Sort-Object InstalledOn -Descending | Select-Object -First 1
if ($h) { $o.Hotfix = [ordered]@{ Id = [string]$h.HotFixID; Date = $h.InstalledOn.ToString('yyyy-MM-dd') } }
$o | ConvertTo-Json -Depth 4 -Compress
"#;

/// Медленная часть сведений: задачи и обновления.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UpdatesProbe {
    #[serde(deserialize_with = "crate::health::list")]
    pub tasks: Vec<TaskState>,
    pub hotfix: Option<Hotfix>,
}

impl UpdatesProbe {
    pub fn read(e: &Engine) -> Option<Self> {
        let out = e.ps_read(PROBE_UPDATES).ok()?;
        let json = &out.text[out.text.find('{')?..];
        serde_json::from_str(json.trim()).ok()
    }

    /// Дописывает сведения в основной отчёт.
    pub fn merge_into(&self, p: &mut Probe) {
        p.tasks = self.tasks.clone();
        p.hotfix = self.hotfix.clone();
    }
}

impl Probe {
    /// Одна секунда-три. В режиме Test — пусто: железо и командлеты не опрашиваются.
    pub fn read(e: &Engine) -> Option<Self> {
        let out = e.ps_read(PROBE).ok()?;
        let json = &out.text[out.text.find('{')?..];
        let mut p: Self = serde_json::from_str(json.trim()).ok()?;
        for a in &mut p.adapters {
            a.model = driver_model(&a.driver);
        }
        Some(p)
    }

    /// Сетевые адаптеры, подключённые сейчас; если таких нет — все.
    pub fn active_adapters(&self) -> Vec<&Adapter> {
        let up: Vec<_> = self.adapters.iter().filter(|a| a.up).collect();
        if up.is_empty() { self.adapters.iter().collect() } else { up }
    }
}

/// Драйвер на NetAdapterCx упоминает эту библиотеку; остальные — классические NDIS.
fn driver_model(file: &str) -> &'static str {
    let path = crate::engine::system_root().join(r"System32\drivers").join(file);
    let Ok(bytes) = std::fs::read(&path) else { return "NDIS" };
    let bytes = &bytes[..bytes.len().min(2 << 20)];
    let ascii = bytes.windows(10).any(|w| w.eq_ignore_ascii_case(b"NetAdapter"));
    let wide: Vec<u8> = "NetAdapterCx".encode_utf16().flat_map(u16::to_le_bytes).collect();
    if ascii || bytes.windows(wide.len()).any(|w| w == wide.as_slice()) { "NetAdapterCx" } else { "NDIS" }
}

/// MMCSS выключается при драйвере NetAdapterCx и остаётся при NDIS. `None` — ещё не известно.
pub fn mmcss_recommendation(s: &Sys) -> Option<(&'static str, String)> {
    let p = s.probe.as_ref()?;
    let active = p.active_adapters();
    let Some(first) = active.first() else { return Some(("on", "сетевые адаптеры не найдены — MMCSS включена в автоматическом режиме".into())) };
    Some(match active.iter().find(|a| a.model == "NDIS") {
        Some(a) => ("on", format!("драйвер NDIS ({}) — включить MMCSS", a.description)),
        None => ("off", format!("драйвер NetAdapterCx ({}) — отключить MMCSS", first.description)),
    })
}

/// Служба Windows для таблицы служб.
#[derive(Clone, Debug)]
pub struct ServiceInfo {
    pub name: String,
    pub display: String,
    pub running: bool,
}

fn wstr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: строка от Windows завершается нулём.
    unsafe {
        let len = (0..).take_while(|i| *p.add(*i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}

/// Все службы Win32 (без драйверов). Только чтение.
pub fn services() -> Vec<ServiceInfo> {
    let mut out = vec![];
    // SAFETY: буфер выделяется по размеру, который вернула первая попытка; описатели закрываются.
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ENUMERATE_SERVICE | SC_MANAGER_CONNECT);
        if scm.is_null() {
            return out;
        }
        let (mut need, mut count, mut resume) = (0u32, 0u32, 0u32);
        EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, std::ptr::null_mut(), 0, &mut need, &mut count, &mut resume, std::ptr::null());
        let mut buf = vec![0u8; need as usize + 4096];
        resume = 0;
        let ok = EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, buf.as_mut_ptr(), buf.len() as u32, &mut need, &mut count, &mut resume, std::ptr::null());
        if ok != 0 {
            let items = std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize);
            for i in items {
                out.push(ServiceInfo {
                    name: wstr(i.lpServiceName),
                    display: wstr(i.lpDisplayName),
                    running: i.ServiceStatusProcess.dwCurrentState == SERVICE_RUNNING,
                });
            }
        }
        CloseServiceHandle(scm);
    }
    out
}

/// Описание службы: в реестре часто лежит ссылка на ресурс («@%SystemRoot%\\system32\\x.dll,-101»).
pub fn service_description(e: &Engine, name: &str) -> String {
    let raw = e.reg_str(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}"), "Description").unwrap_or_default();
    if !raw.starts_with('@') {
        return raw;
    }
    let src: Vec<u16> = raw.encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 1024];
    // SAFETY: строки завершаются нулём, размер буфера передан.
    let hr = unsafe { windows_sys::Win32::UI::Shell::SHLoadIndirectString(src.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, std::ptr::null()) };
    if hr == 0 { String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)]) } else { String::new() }
}

/// Имена файлов всех запущенных программ.
pub fn process_names() -> Vec<String> {
    let mut out = vec![];
    let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: снимок закрывается в конце, размер структуры задан.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut more = Process32FirstW(snap, &mut p) != 0;
        while more {
            let len = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(p.szExeFile.len());
            out.push(String::from_utf16_lossy(&p.szExeFile[..len]));
            more = Process32NextW(snap, &mut p) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// Модуль TPM версии 2.0. `None` — TPM нет или он выключен в UEFI.
pub fn tpm_version() -> Option<&'static str> {
    use windows_sys::Win32::System::TpmBaseServices::{TPM_DEVICE_INFO, Tbsi_GetDeviceInfo};
    let mut info = TPM_DEVICE_INFO { structVersion: 1, tpmVersion: 0, tpmInterfaceType: 0, tpmImpRevision: 0 };
    // SAFETY: размер структуры передан, функция только заполняет её.
    let ok = unsafe { Tbsi_GetDeviceInfo(size_of::<TPM_DEVICE_INFO>() as u32, (&raw mut info).cast()) } == 0;
    ok.then_some(if info.tpmVersion == 2 { "2.0" } else { "1.2" })
}

/// Физическое ядро процессора.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuCore {
    /// Первый логический процессор ядра — туда стоит привязывать прерывания.
    pub thread: usize,
    /// Энергоэффективное ядро (E-ядро) процессора, где есть и производительные.
    pub efficient: bool,
}

impl CpuCore {
    /// «Ядро 4», «Ядро 16 (E)».
    pub fn label(self) -> String {
        format!("Ядро {}{}", self.thread, if self.efficient { " (E)" } else { "" })
    }
}

/// Физические ядра по порядку номеров. Маски прерываний относятся к первой группе процессоров, она и читается.
pub fn cpu_cores() -> Vec<CpuCore> {
    use windows_sys::Win32::System::SystemInformation::{GetLogicalProcessorInformationEx, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX};
    let mut len = 0u32;
    // Номер первого потока и класс ядра: у производительных он выше, у одинаковых ядер — один и тот же
    let mut found: Vec<(usize, u8)> = vec![];
    // SAFETY: первый вызов узнаёт размер, второй заполняет буфер этого размера, выровненный по 8 байтам. Записи
    // идут подряд, длина каждой — в её поле Size.
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        if !buf.is_empty() && GetLogicalProcessorInformationEx(RelationProcessorCore, buf.as_mut_ptr().cast(), &mut len) != 0 {
            let (base, mut at) = (buf.as_ptr().cast::<u8>(), 0usize);
            while at < len as usize {
                let item = &*base.add(at).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
                let core = &item.Anonymous.Processor;
                if core.GroupMask[0].Group == 0 && core.GroupMask[0].Mask != 0 {
                    found.push((core.GroupMask[0].Mask.trailing_zeros() as usize, core.EfficiencyClass));
                }
                at += (item.Size as usize).max(1);
            }
        }
    }
    if found.is_empty() {
        found = (0..std::thread::available_parallelism().map_or(1, usize::from)).map(|t| (t, 0)).collect();
    }
    found.sort_unstable();
    let fastest = found.iter().map(|c| c.1).max().unwrap_or(0);
    found.into_iter().map(|(thread, class)| CpuCore { thread, efficient: class < fastest }).collect()
}

/// Работает ли служба сейчас. `None` — такой службы нет.
pub fn service_running(name: &str) -> Option<bool> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: имя завершается нулём; описатели закрываются.
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return None;
        }
        let svc = OpenServiceW(scm, wide.as_ptr(), SERVICE_QUERY_STATUS);
        let mut st = SERVICE_STATUS::default();
        let r = (!svc.is_null() && QueryServiceStatus(svc, &mut st) != 0).then_some(st.dwCurrentState == SERVICE_RUNNING);
        if !svc.is_null() {
            CloseServiceHandle(svc);
        }
        CloseServiceHandle(scm);
        r
    }
}

/// Физическая сетевая карта: её раздел в классе сетевых устройств.
#[derive(Clone, Debug)]
pub struct Nic {
    pub key: String,
    pub name: String,
}

impl Sys {
    pub fn read(e: &Engine) -> Self {
        const CV: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let text = |name: &str| e.reg_str(CV, name).unwrap_or_default();
        let build = text("CurrentBuildNumber").parse().unwrap_or(0);
        let mut os_name = text("ProductName");
        if build >= 22000 {
            // Microsoft так и не исправила название в реестре Windows 11
            os_name = os_name.replace("Windows 10", "Windows 11");
        }
        let release = Some(text("DisplayVersion")).filter(|s| !s.is_empty()).unwrap_or_else(|| text("ReleaseId"));
        let cpu = e.reg_str(r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").unwrap_or_default();
        let bios = smbios::read();
        let steam = find_steam(e);
        Self {
            os_name,
            release,
            build,
            revision: e.reg_u32(CV, "UBR").unwrap_or(0),
            elevated: elevated(),
            safe_mode: e.key_exists(r"HKLM\SYSTEM\CurrentControlSet\Control\SafeBoot\Option"),
            cpu: cpu.split_whitespace().collect::<Vec<_>>().join(" "),
            threads: std::thread::available_parallelism().map_or(1, usize::from),
            ram_gb: bios.ram.iter().map(|m| m.megabytes).sum::<u64>().div_ceil(1024),
            laptop: bios.portable || has_battery(),
            ram: bios.ram,
            bios_date: bios.bios_date,
            gpus: gpus(e),
            cs2: steam.as_deref().and_then(find_cs2),
            steam,
            probe: None,
        }
    }

    pub fn is_win11(&self) -> bool {
        self.build >= 22000
    }

    pub fn has_nvidia(&self) -> bool {
        self.gpus.iter().any(|g| g.vendor == Vendor::Nvidia)
    }

    /// Ryzen X3D с двумя кристаллами: драйверу AMD нужны Игровой режим и Game Bar,
    /// чтобы перевести игру на кристалл с кэшем.
    pub fn dual_ccd_x3d(&self) -> bool {
        ["7900X3D", "7950X3D", "9900X3D", "9950X3D"].iter().any(|m| self.cpu.contains(m))
    }

    /// Папки профилей Steam на этом компьютере.
    pub fn steam_users(&self) -> Vec<PathBuf> {
        let Some(dir) = self.steam.as_ref().and_then(|s| std::fs::read_dir(s.join("userdata")).ok()) else { return vec![] };
        let is_user = |n: &str| n != "0" && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
        dir.flatten().filter(|d| d.file_name().to_str().is_some_and(is_user)).map(|d| d.path()).filter(|p| p.is_dir()).collect()
    }

    /// Данные для тестов: в режиме Test железо не опрашивается.
    #[cfg(test)]
    pub fn sample() -> Self {
        Self {
            os_name: "Windows 11 Pro".into(),
            release: "25H2".into(),
            build: 26200,
            elevated: true,
            cpu: "Test CPU".into(),
            threads: 16,
            ram_gb: 32,
            gpus: vec![Gpu { name: "NVIDIA Test".into(), vendor: Vendor::Nvidia, driver: "560.94".into() }],
            ..Self::default()
        }
    }
}

fn has_battery() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: функция только заполняет переданную структуру.
    let ok = unsafe { GetSystemPowerStatus(&mut s) } != 0;
    // 128 — батареи нет, 255 — состояние неизвестно
    ok && s.BatteryFlag & 128 == 0
}

/// Есть ли у программы права администратора.
pub fn elevated() -> bool {
    // SAFETY: функция без параметров, только проверяет токен процесса.
    unsafe { IsUserAnAdmin() != 0 }
}

/// Запущена ли программа с таким именем файла.
pub fn process_running(exe: &str) -> bool {
    !process_ids(exe).is_empty()
}

/// Номера процессов программы с таким именем файла. Завершённый процесс бывает в списке ещё доли секунды.
pub fn process_ids(exe: &str) -> Vec<u32> {
    let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut ids = vec![];
    // SAFETY: снимок закрывается в конце, размер структуры задан, имя внутри неё завершается нулём.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return ids;
        }
        let mut more = Process32FirstW(snap, &mut p) != 0;
        while more {
            let len = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(p.szExeFile.len());
            if String::from_utf16_lossy(&p.szExeFile[..len]).eq_ignore_ascii_case(exe) {
                ids.push(p.th32ProcessID);
            }
            more = Process32NextW(snap, &mut p) != 0;
        }
        CloseHandle(snap);
    }
    ids
}

/// Работает ли оболочка Windows: есть ли окно панели задач Проводника.
pub fn shell_running() -> bool {
    let class: Vec<u16> = "Shell_TrayWnd".encode_utf16().chain([0]).collect();
    // SAFETY: имя класса завершается нулём, окно только ищется.
    !unsafe { windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(class.as_ptr(), std::ptr::null()) }.is_null()
}

/// Номер драйвера NVIDIA из версии Windows: 32.0.16.2114 → 621.14.
fn nvidia_version(v: &str) -> Option<String> {
    let p: Vec<u32> = v.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
    let [_, _, major, minor] = p[..] else { return None };
    let n = major % 10 * 10000 + minor;
    Some(format!("{}.{:02}", n / 100, n % 100))
}

fn gpus(e: &Engine) -> Vec<Gpu> {
    const VIRTUAL: [&str; 5] = ["Basic Display", "Basic Render", "Remote", "Virtual", "Parsec"];
    class_keys(e, GPU_CLASS)
        .into_iter()
        .filter_map(|key| {
            let name = e.reg_str(&key, "DriverDesc").filter(|n| !n.is_empty() && !VIRTUAL.iter().any(|v| n.contains(v)))?;
            let id = e.reg_str(&key, "MatchingDeviceId").unwrap_or_default().to_uppercase();
            let vendor = match () {
                () if id.contains("VEN_10DE") => Vendor::Nvidia,
                () if id.contains("VEN_1002") => Vendor::Amd,
                () if id.contains("VEN_8086") => Vendor::Intel,
                () => Vendor::Other,
            };
            let raw = e.reg_str(&key, "DriverVersion").unwrap_or_default();
            let driver = if vendor == Vendor::Nvidia { nvidia_version(&raw).unwrap_or(raw) } else { raw };
            Some(Gpu { name, vendor, driver })
        })
        .collect()
}

/// Разделы устройств класса: «0000», «0001»…
fn class_keys(e: &Engine, class: &str) -> Vec<String> {
    let is_device = |n: &String| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit());
    e.subkeys(class).into_iter().filter(is_device).map(|n| format!(r"{class}\{n}")).collect()
}

/// Физические сетевые карты: флаг NCF_PHYSICAL и без виртуальных адаптеров.
pub fn nics(e: &Engine) -> Vec<Nic> {
    const NCF_PHYSICAL: u32 = 4;
    const SKIP: [&str; 13] = [
        "Bluetooth", "Virtual", "Hyper-V", "VPN", "TAP-", "WAN Miniport", "Loopback", "Kernel Debug", "Wintun",
        "WireGuard", "VMware", "VirtualBox", "Tunnel",
    ];
    class_keys(e, NET_CLASS)
        .into_iter()
        .filter(|k| e.reg_u32(k, "Characteristics").is_some_and(|c| c & NCF_PHYSICAL != 0))
        .filter_map(|key| {
            let name = e.reg_str(&key, "DriverDesc").filter(|n| !n.is_empty() && !SKIP.iter().any(|s| n.contains(s)))?;
            Some(Nic { key, name })
        })
        .collect()
}

// ----- Steam и CS2 -----

fn find_steam(e: &Engine) -> Option<PathBuf> {
    if e.mode() == Mode::Test {
        return None;
    }
    let from_registry = [
        (r"HKCU\Software\Valve\Steam", "SteamPath"),
        (r"HKLM\SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
        (r"HKLM\SOFTWARE\Valve\Steam", "InstallPath"),
    ]
    .into_iter()
    .filter_map(|(k, v)| e.reg_str(k, v).map(|p| PathBuf::from(p.replace('/', "\\"))));
    let standard = ["ProgramFiles(x86)", "ProgramFiles"].into_iter().filter_map(std::env::var_os).map(|p| PathBuf::from(p).join("Steam"));
    from_registry.chain(standard).find(|p| p.join("steam.exe").is_file())
}

/// Библиотеки Steam. Та, где установлена CS2 (730), — первой.
pub fn steam_libraries(steam: &Path) -> Vec<PathBuf> {
    let mut libs = vec![steam.to_path_buf()];
    if let Some(v) = Vdf::read(&steam.join(r"steamapps\libraryfolders.vdf")) {
        for n in v.keys(&["libraryfolders"]).unwrap_or_default() {
            let Some(path) = v.get(&["libraryfolders", &n, "path"]).map(PathBuf::from) else { continue };
            match v.get(&["libraryfolders", &n, "apps", "730"]) {
                Some(_) => libs.insert(0, path),
                None => libs.push(path),
            }
        }
    }
    // В реестре путь обычно строчными буквами, в файле — как на диске
    let mut seen = std::collections::HashSet::new();
    libs.retain(|p| seen.insert(p.to_string_lossy().trim_end_matches('\\').to_lowercase()));
    libs
}

fn find_cs2(steam: &Path) -> Option<PathBuf> {
    steam_libraries(steam).into_iter().map(|l| l.join("steamapps")).find_map(|apps| {
        let manifest = Vdf::read(&apps.join("appmanifest_730.acf"));
        let dir = manifest.and_then(|m| m.get(&["AppState", "installdir"])).unwrap_or_else(|| CS2_DIR.into());
        Some(apps.join("common").join(dir).join(r"game\bin\win64\cs2.exe")).filter(|p| p.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    #[test]
    fn nvidia_driver_number() {
        assert_eq!(nvidia_version("32.0.16.2114").as_deref(), Some("621.14"));
        assert_eq!(nvidia_version("32.0.15.6094").as_deref(), Some("560.94"));
        assert_eq!(nvidia_version("31.0"), None);
    }

    #[test]
    fn only_physical_adapters() {
        let mut s = Sandbox::new();
        for (n, name, flags) in [("0001", "Realtek Gaming GbE", 0x84), ("0002", "WAN Miniport (IP)", 0x29), ("0003", "Hyper-V Virtual", 0x84)] {
            let k = format!(r"{NET_CLASS}\{n}");
            s.e.set_reg(&k, "DriverDesc", name).unwrap();
            s.e.set_reg(&k, "Characteristics", flags).unwrap();
        }
        let list = nics(&s.e);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Realtek Gaming GbE");
    }

    #[test]
    #[ignore = "читает настоящую систему"]
    fn reads_this_computer() {
        let e = Engine::new(Mode::ReadOnly, Engine::default_data_dir()).unwrap();
        let started = std::time::Instant::now();
        let s = Sys::read(&e);
        println!("за {:?}", started.elapsed());
        println!("{} {} {}.{} админ: {} безопасный режим: {}", s.os_name, s.release, s.build, s.revision, s.elevated, s.safe_mode);
        println!("{} ×{}; {} ГБ; ноутбук: {}; BIOS {:?}", s.cpu, s.threads, s.ram_gb, s.laptop, s.bios_date);
        println!("{:?}\n{:?}", s.ram, s.gpus);
        println!("сеть: {:?}", nics(&e).iter().map(|n| n.name.clone()).collect::<Vec<_>>());
        println!("Steam: {} CS2: {} профилей: {}", s.steam.is_some(), s.cs2.is_some(), s.steam_users().len());
        // Настоящие файлы игры: вставка и удаление значения не оставляют следа
        for u in s.steam_users() {
            for (file, path) in [("cs2_video.txt", "video.cfg"), ("cs2_machine_convars.vcfg", "config")] {
                let Some(mut v) = Vdf::read(&u.join(r"730\local\cfg").join(file)) else { continue };
                let before = v.clone();
                assert!(v.keys(&[path]).is_some_and(|k| !k.is_empty()), "{file} не разобран: {:?}", v.keys(&[]));
                assert!(v.set(&[path, "kazuma_test"], "1") && v.remove(&[path, "kazuma_test"]));
                assert_eq!(v, before);
                println!("{file}: правка без следа");
            }
        }
    }
}
