//! Удаление встроенных приложений, Edge и OneDrive (порт RemoveApps.ps1). Необратимо: только по выбору человека.

use crate::engine::system::StartType;
use crate::engine::{Engine, Level, Res};
use serde::Deserialize;
use std::path::PathBuf;

/// Не предлагаются к удалению: магазин, системные библиотеки, кодеки, WebView2, панели драйверов.
const KEEP: &[&str] = &[
    "*WindowsStore*", "*StorePurchaseApp*", "*DesktopAppInstaller*", "*Winget.Source*", "*ScreenSketch*", "*WindowsNotepad*",
    "*WindowsTerminal*", "*VCLibs*", "*NET.Native*", "*UI.Xaml*", "*WindowsAppRuntime*", "*DirectXRuntime*", "*HEIFImageExtension*",
    "*VP9VideoExtensions*", "*WebMediaExtensions*", "*WebpImageExtension*", "*RawImageExtension*", "*AV1VideoExtension*",
    "*MPEG2VideoExtension*", "*HEVCVideoExtension*", "*ShellExperienceHost*", "*StartMenuExperienceHost*", "*Windows.Search*",
    "*CloudExperienceHost*", "*SecHealthUI*", "*immersivecontrolpanel*", "*WebView2*", "*EdgeWeb*", "*EdgeCore*", "*Win32WebViewHost*",
    "*NVIDIA*", "*Realtek*", "*AMD*", "*Radeon*", "*IntelGraphics*", "*IGCC*", "*Thunderbolt*", "*Dolby*", "*Nahimic*", "*MaxxAudio*",
    "*NotepadPlusPlus*", "*WindowsSubsystemForLinux*",
];

/// Базовые приложения: по умолчанию остаются.
const BASICS: &[&str] = &["*WindowsCalculator*", "*Windows.Photos*", "*Microsoft.Paint*", "*WindowsCamera*", "*WindowsAlarms*"];

/// Понятные имена частых пакетов.
const NAMES: &[(&str, &str)] = &[
    ("Microsoft.BingNews", "Новости"),
    ("Microsoft.BingWeather", "Погода"),
    ("Microsoft.BingSearch", "Поиск Bing"),
    ("Microsoft.GetHelp", "Техническая поддержка"),
    ("Microsoft.Getstarted", "Советы"),
    ("Microsoft.MicrosoftOfficeHub", "Microsoft 365 (Office)"),
    ("Microsoft.MicrosoftSolitaireCollection", "Пасьянсы"),
    ("Microsoft.MicrosoftStickyNotes", "Записки"),
    ("Microsoft.People", "Люди"),
    ("Microsoft.PowerAutomateDesktop", "Power Automate"),
    ("Microsoft.Todos", "Microsoft To Do"),
    ("Microsoft.WindowsAlarms", "Часы"),
    ("Microsoft.WindowsCalculator", "Калькулятор"),
    ("Microsoft.WindowsCamera", "Камера"),
    ("Microsoft.WindowsFeedbackHub", "Центр отзывов"),
    ("Microsoft.WindowsMaps", "Карты"),
    ("Microsoft.WindowsSoundRecorder", "Звукозапись"),
    ("Microsoft.Windows.Photos", "Фотографии"),
    ("Microsoft.Paint", "Paint"),
    ("Microsoft.Xbox.TCUI", "Xbox: окна входа"),
    ("Microsoft.XboxApp", "Xbox"),
    ("Microsoft.GamingApp", "Xbox"),
    ("Microsoft.XboxGameOverlay", "Xbox Game Bar: оверлей"),
    ("Microsoft.XboxGamingOverlay", "Xbox Game Bar"),
    ("Microsoft.XboxIdentityProvider", "Xbox: учётная запись"),
    ("Microsoft.XboxSpeechToTextOverlay", "Xbox: речь в текст"),
    ("Microsoft.YourPhone", "Связь с телефоном"),
    ("Microsoft.ZuneMusic", "Медиаплеер"),
    ("Microsoft.ZuneVideo", "Кино и ТВ"),
    ("Microsoft.OutlookForWindows", "Outlook (новый)"),
    ("microsoft.windowscommunicationsapps", "Почта и Календарь"),
    ("Microsoft.Windows.DevHome", "Dev Home"),
    ("MicrosoftCorporationII.QuickAssist", "Быстрая помощь"),
    ("MicrosoftTeams", "Teams"),
    ("MSTeams", "Teams"),
    ("Clipchamp.Clipchamp", "Clipchamp"),
    ("Microsoft.549981C3F5F10", "Cortana"),
    ("MicrosoftWindows.CrossDevice", "Связь между устройствами"),
    ("Microsoft.Copilot", "Copilot"),
    ("Microsoft.Windows.Ai.Copilot.Provider", "Copilot"),
];

fn matches(name: &str, pattern: &str) -> bool {
    let p = pattern.trim_matches('*').to_lowercase();
    let n = name.to_lowercase();
    match (pattern.starts_with('*'), pattern.ends_with('*')) {
        (true, true) => n.contains(&p),
        (true, false) => n.ends_with(&p),
        (false, true) => n.starts_with(&p),
        (false, false) => n == p,
    }
}

pub fn protected(name: &str) -> bool {
    KEEP.iter().any(|p| matches(name, p))
}

pub fn basic(name: &str) -> bool {
    BASICS.iter().any(|p| matches(name, p))
}

pub fn friendly(name: &str) -> String {
    NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map_or_else(|| name.to_string(), |(_, f)| f.to_string())
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Package {
    pub name: String,
    pub full: String,
}

const LIST: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$p = @(Get-AppxPackage -AllUsers); if ($p.Count -eq 0) { $p = @(Get-AppxPackage) }
@($p | Where-Object { -not $_.NonRemovable -and -not $_.IsFramework -and $_.SignatureKind -ne 'System' -and $_.SignatureKind -ne 'Developer' } |
  Sort-Object Name -Unique | ForEach-Object { [ordered]@{ Name = $_.Name; Full = $_.PackageFullName } }) | ConvertTo-Json -Compress
"#;

/// Установленные приложения, которые можно удалить. Защищённые не показываются.
pub fn packages(e: &Engine) -> Vec<Package> {
    let Ok(out) = e.ps_read(LIST) else { return vec![] };
    let text = out.text.trim();
    let mut list: Vec<Package> = match text.chars().next() {
        Some('[') => serde_json::from_str(text).unwrap_or_default(),
        Some('{') => serde_json::from_str(text).map(|p| vec![p]).unwrap_or_default(),
        _ => vec![],
    };
    list.retain(|p| !protected(&p.name));
    list.sort_by_key(|p| friendly(&p.name).to_lowercase());
    list
}

pub fn remove_packages(e: &mut Engine, names: &[String]) -> Res {
    if names.is_empty() {
        return Ok(());
    }
    let script = format!(
        "$names = @({}); foreach ($n in $names) {{ Get-AppxPackage -AllUsers -Name $n | ForEach-Object {{ \
         try {{ Remove-AppxPackage -Package $_.PackageFullName -AllUsers -ErrorAction Stop }} catch {{ Remove-AppxPackage -Package $_.PackageFullName -ErrorAction SilentlyContinue }} }} }}; \
         Get-AppxProvisionedPackage -Online | Where-Object {{ $names -contains $_.DisplayName }} | ForEach-Object {{ Remove-AppxProvisionedPackage -Online -PackageName $_.PackageName -ErrorAction SilentlyContinue | Out-Null }}",
        crate::catalog::ps_quote(names)
    );
    e.powershell(&format!("Удаление приложений ({})", names.len()), &script).map(drop)
}

fn env_path(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_default()
}

fn program_files_x86() -> PathBuf {
    std::env::var_os("ProgramFiles(x86)").map_or_else(|| PathBuf::from(r"C:\Program Files (x86)"), PathBuf::from)
}

pub fn edge_installed(e: &Engine) -> bool {
    program_files_x86().join(r"Microsoft\Edge\Application\msedge.exe").is_file()
        || e.key_exists(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Microsoft Edge")
        || e.key_exists(r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Microsoft Edge")
}

/// Удаление Edge штатным деинсталлятором. Он соглашается только в регионе ЕЭЗ и «из системного процесса»,
/// поэтому на время удаления ставится регион Ирландии и копия cmd.exe с именем dllhost.exe. WebView2 остаётся.
pub fn remove_edge(e: &mut Engine) -> Res {
    e.kill(&["msedge.exe", "MicrosoftEdgeUpdate.exe"])?;
    for k in [r"HKLM\SOFTWARE\Microsoft\EdgeUpdate", r"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate"] {
        e.set_reg(k, "DoNotUpdateToEdgeWithChromium", 1)?;
        e.set_reg(k, "Install{56EB18F8-B008-4CBD-B6D2-8C97FE7E9062}", 0)?;
    }
    let found = [r"HKLM\SOFTWARE\Microsoft", r"HKLM\SOFTWARE\WOW6432Node\Microsoft"]
        .into_iter()
        .map(|ms| (ms, format!(r"{ms}\Windows\CurrentVersion\Uninstall\Microsoft Edge")))
        .find(|(_, k)| e.key_exists(k));
    if let Some((ms, key)) = found
        && let Some(uninstall) = e.reg_str(&key, "UninstallString")
    {
        e.delete_reg(&key, "NoRemove")?;
        const GEO: &str = r"HKCU\Control Panel\International\Geo";
        let (name, nation) = (e.reg_str(GEO, "Name"), e.reg_str(GEO, "Nation"));
        e.set_reg(GEO, "Name", "IE")?;
        e.set_reg(GEO, "Nation", "68")?;
        e.set_reg(&format!(r"{ms}\EdgeUpdateDev"), "AllowUninstall", "")?;
        let root = crate::engine::system_root();
        let temp = if root.join("SystemTemp").is_dir() { root.join("SystemTemp") } else { std::env::temp_dir() };
        let fake = temp.join("dllhost.exe");
        let stub_dir = root.join(r"SystemApps\Microsoft.MicrosoftEdge_8wekyb3d8bbwe");
        let created = !stub_dir.exists();
        let run = (|| -> Res {
            e.copy_file(&root.join(r"System32\cmd.exe"), &fake)?;
            e.create_dir(&stub_dir)?;
            e.write_file(&stub_dir.join("MicrosoftEdge.exe"), "")?;
            e.run_raw(&fake, &format!("/c {uninstall} --force-uninstall")).map(drop)
        })();
        // Регион и временные файлы возвращаются в любом случае
        for (n, v) in [("Name", name), ("Nation", nation)] {
            if let Some(v) = v {
                e.set_reg(GEO, n, v.as_str())?;
            }
        }
        let _ = e.remove_path(&fake);
        let _ = e.remove_path(&stub_dir.join("MicrosoftEdge.exe"));
        if created {
            let _ = e.remove_path(&stub_dir);
        }
        if let Err(why) = run {
            e.log(Level::Warn, format!("Деинсталлятор Edge: {why}"));
        }
    }
    // Штатный деинсталлятор отказался — убираем папку браузера (EdgeWebView и EdgeCore остаются)
    let edge_dir = program_files_x86().join(r"Microsoft\Edge");
    if edge_dir.exists() {
        e.kill(&["msedge.exe"])?;
        e.remove_path(&edge_dir)?;
    }
    for k in [r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Microsoft Edge", r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Microsoft Edge"] {
        e.delete_key(k)?;
    }
    for lnk in [
        env_path("PUBLIC").join(r"Desktop\Microsoft Edge.lnk"),
        env_path("USERPROFILE").join(r"Desktop\Microsoft Edge.lnk"),
        env_path("ProgramData").join(r"Microsoft\Windows\Start Menu\Programs\Microsoft Edge.lnk"),
        env_path("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs\Microsoft Edge.lnk"),
    ] {
        e.remove_path(&lnk)?;
    }
    Ok(())
}

fn onedrive_setups() -> Vec<PathBuf> {
    let mut out = vec![];
    let local = env_path("LOCALAPPDATA").join(r"Microsoft\OneDrive");
    let pf = env_path("ProgramFiles").join("Microsoft OneDrive");
    let pf86 = program_files_x86().join("Microsoft OneDrive");
    for dir in [&local, &pf, &pf86] {
        out.push(dir.join("OneDriveSetup.exe"));
        if let Ok(list) = std::fs::read_dir(dir) {
            out.extend(list.flatten().map(|d| d.path().join("OneDriveSetup.exe")));
        }
    }
    let root = crate::engine::system_root();
    out.extend([root.join(r"SysWOW64\OneDriveSetup.exe"), root.join(r"System32\OneDriveSetup.exe")]);
    out.retain(|p| p.is_file());
    out
}

pub fn onedrive_installed() -> bool {
    !onedrive_setups().is_empty() || env_path("LOCALAPPDATA").join(r"Microsoft\OneDrive\OneDrive.exe").is_file()
}

pub fn remove_onedrive(e: &mut Engine) -> Res {
    e.kill(&["OneDrive.exe", "OneDriveSetup.exe"])?;
    if let Some(setup) = onedrive_setups().first() {
        if setup.starts_with(env_path("ProgramFiles")) {
            e.run_program(setup, &["/uninstall", "/allusers"])?;
        }
        e.run_program(setup, &["/uninstall"])?;
    }
    for dir in [
        env_path("LOCALAPPDATA").join(r"Microsoft\OneDrive"),
        env_path("ProgramData").join("Microsoft OneDrive"),
        PathBuf::from(format!(r"{}\OneDriveTemp", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()))),
        env_path("ProgramFiles").join("Microsoft OneDrive"),
        program_files_x86().join("Microsoft OneDrive"),
        env_path("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs\OneDrive.lnk"),
        env_path("ProgramData").join(r"Microsoft\Windows\Start Menu\Programs\OneDrive.lnk"),
    ] {
        if let Err(why) = e.remove_path(&dir) {
            e.log(Level::Warn, why);
        }
    }
    let run = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    e.delete_reg(run, "OneDrive")?;
    e.delete_reg(run, "OneDriveSetup")?;
    let clsid = "{018D5C66-4533-4307-9B53-224DE2ED1FE6}";
    for k in [
        format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace\{clsid}"),
        format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace\DelegateFolders\{clsid}"),
        format!(r"HKLM\SOFTWARE\Classes\CLSID\{clsid}"),
        format!(r"HKLM\SOFTWARE\Classes\WOW6432Node\CLSID\{clsid}"),
        format!(r"HKCU\Software\Classes\CLSID\{clsid}"),
    ] {
        e.delete_key(&k)?;
    }
    e.powershell("Задачи OneDrive", "Get-ScheduledTask -TaskName '*OneDrive*' -ErrorAction SilentlyContinue | Unregister-ScheduledTask -Confirm:$false -ErrorAction SilentlyContinue")?;
    e.set_reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\OneDrive", "DisableFileSyncNGSC", 1)
}

/// Удалённый помощник, удалённый рабочий стол и «Быстрая помощь».
pub fn disable_remote(e: &mut Engine) -> Res {
    e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Control\Remote Assistance", "fAllowToGetHelp", 0)?;
    e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Control\Remote Assistance", "fAllowFullControl", 0)?;
    e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Control\Terminal Server", "fDenyTSConnections", 1)?;
    for s in ["SessionEnv", "TermService", "UmRdpService"] {
        e.stop_service(s)?;
        e.set_service_start(s, StartType::Disabled)?;
    }
    e.powershell(
        "Удаление «Быстрой помощи»",
        "Get-WindowsCapability -Online | Where-Object { $_.Name -like '*QuickAssist*' -and $_.State -eq 'Installed' } | ForEach-Object { Remove-WindowsCapability -Online -Name $_.Name | Out-Null }",
    )
    .map(drop)
}

pub const XBOX_SERVICES: [&str; 7] = ["XblAuthManager", "XblGameSave", "XboxNetApiSvc", "XboxGipSvc", "GamingServices", "GamingServicesNet", "BcastDVRUserService"];

pub fn disable_xbox(e: &mut Engine) -> Res {
    e.kill(&["GameBar.exe", "GameBarFTServer.exe", "bcastdvr.exe"])?;
    for s in XBOX_SERVICES {
        e.stop_service(s)?;
        e.set_service_start(s, StartType::Disabled)?;
    }
    Ok(())
}

/// Что удалить: выбор человека на странице.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub packages: Vec<String>,
    pub edge: bool,
    pub onedrive: bool,
    pub remote: bool,
    pub xbox: bool,
}

pub fn run(e: &mut Engine, plan: &Plan, step: &dyn Fn(&str)) -> Vec<(String, String)> {
    let mut errors = vec![];
    let mut go = |name: &str, r: Res| {
        if let Err(why) = r {
            errors.push((name.to_string(), why));
        }
    };
    step("Удаление приложений");
    go("Приложения", remove_packages(e, &plan.packages));
    if plan.edge {
        step("Удаление Microsoft Edge");
        go("Microsoft Edge", remove_edge(e));
    }
    if plan.onedrive {
        step("Удаление OneDrive");
        go("OneDrive", remove_onedrive(e));
    }
    if plan.remote {
        step("Отключение удалённого доступа");
        go("Удалённый доступ", disable_remote(e));
    }
    if plan.xbox {
        step("Службы Xbox");
        go("Службы Xbox", disable_xbox(e));
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_store_drivers_and_basics() {
        assert!(protected("Microsoft.WindowsStore"));
        assert!(protected("NVIDIACorp.NVIDIAControlPanel"));
        assert!(protected("Microsoft.WebMediaExtensions"));
        assert!(!protected("Microsoft.BingWeather"));
        assert!(basic("Microsoft.WindowsCalculator") && !basic("Microsoft.BingNews"));
        assert_eq!(friendly("Microsoft.BingWeather"), "Погода");
        assert_eq!(friendly("Some.App"), "Some.App");
    }
}
