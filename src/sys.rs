//! Сведения о системе, только чтение: Windows, железо, видеокарты, сеть, Steam и CS2.

use crate::engine::{Engine, Mode};
use crate::smbios::{self, RamModule};
use crate::vdf::Vdf;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::UI::Shell::IsUserAnAdmin;

pub const NET_CLASS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4D36E972-E325-11CE-BFC1-08002bE10318}";
pub const GPU_CLASS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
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
}

/// Физическая сетевая карта: её раздел в классе сетевых устройств.
#[derive(Clone, Debug)]
pub struct Nic {
    pub key: String,
    pub name: String,
    pub guid: String,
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
    let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: снимок закрывается в конце, размер структуры задан, имя внутри неё завершается нулём.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut more = Process32FirstW(snap, &mut p) != 0;
        let mut found = false;
        while more && !found {
            let len = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(p.szExeFile.len());
            found = String::from_utf16_lossy(&p.szExeFile[..len]).eq_ignore_ascii_case(exe);
            more = Process32NextW(snap, &mut p) != 0;
        }
        CloseHandle(snap);
        found
    }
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

/// Разделы драйвера видеокарт NVIDIA.
pub fn nvidia_keys(e: &Engine) -> Vec<String> {
    let is_nvidia = |k: &String| e.reg_str(k, "MatchingDeviceId").is_some_and(|id| id.to_uppercase().contains("VEN_10DE"));
    class_keys(e, GPU_CLASS).into_iter().filter(is_nvidia).collect()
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
            let guid = e.reg_str(&key, "NetCfgInstanceId").unwrap_or_default();
            Some(Nic { key, name, guid })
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
