//! Скачивание программ в папку MyProgramsEXE: curl из Windows, большие файлы — в 8 потоков.

use crate::catalog::apps_dir;
use crate::engine::{Engine, Res};
use std::path::PathBuf;

/// Откуда брать ссылку: прямая или со страницы сайта, который выдаёт её формой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Direct(&'static str),
    Guru3d,
    TechPowerUp,
}

#[derive(Clone, Copy, Debug)]
pub struct App {
    pub id: &'static str,
    pub name: &'static str,
    pub what: &'static str,
    pub source: Source,
    pub file: &'static str,
    /// Архив распаковывается в эту папку.
    pub unpack: Option<&'static str>,
}

pub const APPS: [App; 14] = [
    App { id: "chrome", name: "Google Chrome", what: "Браузер", source: Source::Direct("https://edgedl.me.gvt1.com/tag/s/appguid%3D%7B8A69D345-D564-463C-AFF1-A69D9E530F96%7D%26appname%3DGoogle%2520Chrome%26needsadmin%3Dprefers/chrome/install/ChromeStandaloneSetup64.exe"), file: "chrome_setup.exe", unpack: None },
    App { id: "steam", name: "Steam", what: "Клиент Steam", source: Source::Direct("https://cdn.akamai.steamstatic.com/client/installer/SteamSetup.exe"), file: "steam_setup.exe", unpack: None },
    App { id: "faceit", name: "Faceit Anti-Cheat", what: "Античит для матчей Faceit", source: Source::Direct("https://anticheat-client.faceit-cdn.net/FACEITInstaller_64.exe"), file: "faceit_ac_setup.exe", unpack: None },
    App { id: "7zip", name: "7-Zip", what: "Архиватор", source: Source::Direct("https://github.com/ip7z/7zip/releases/download/24.09/7z2409-x64.exe"), file: "7z_setup.exe", unpack: None },
    App { id: "kmplayer", name: "KMPlayer", what: "Видеоплеер", source: Source::Direct("https://dn.kmplayer.com/Dn/kmp64x/KMP64_2026.6.26.11.exe"), file: "kmp_setup.exe", unpack: None },
    App { id: "honeyview", name: "Honeyview", what: "Просмотр картинок", source: Source::Direct("https://bandisoft.app/honeyview/HONEYVIEW-SETUP.EXE"), file: "honeyview_setup.exe", unpack: None },
    App { id: "warp", name: "Cloudflare WARP (1.1.1.1)", what: "Быстрый DNS и обход проблем маршрута", source: Source::Direct("https://1111-releases.cloudflareclient.com/windows/Cloudflare_WARP_Release-x64.msi"), file: "cloudflare_warp_setup.msi", unpack: None },
    App { id: "aida64", name: "AIDA64 Extreme", what: "Сведения о железе и тесты", source: Source::Direct("https://download2.aida64.com/aida64extreme730.exe"), file: "aida64_setup.exe", unpack: None },
    App { id: "afterburner", name: "MSI Afterburner", what: "Мониторинг и разгон видеокарты", source: Source::Guru3d, file: "MSIAfterburnerSetup.zip", unpack: Some("MSIAfterburner") },
    App { id: "revo", name: "Revo Uninstaller", what: "Удаление программ без следов", source: Source::Direct("https://download.revouninstaller.com/download/RevoUninProSetup.exe"), file: "revo_setup.exe", unpack: None },
    App { id: "nvcleanstall", name: "NVCleanstall", what: "Драйвер NVIDIA без лишних компонентов", source: Source::TechPowerUp, file: "NVCleanstall_setup.exe", unpack: None },
    App { id: "autoruns", name: "Autoruns (Sysinternals)", what: "Автозагрузка программ", source: Source::Direct("https://download.sysinternals.com/files/Autoruns.zip"), file: "Autoruns.zip", unpack: Some("Autoruns") },
    App { id: "npi", name: "NVIDIA Profile Inspector", what: "Нужен для профиля драйвера NVIDIA", source: Source::Direct("https://github.com/Orbmu2k/nvidiaProfileInspector/releases/latest/download/nvidiaProfileInspector.zip"), file: "nvidiaProfileInspector.zip", unpack: Some("NvidiaProfileInspector") },
    App { id: "vcredist", name: "Visual C++ Redistributable AIO", what: "Библиотеки, без которых не запускаются игры", source: Source::Direct("https://github.com/abbodi1406/vcredist/releases/latest/download/VisualCppRedist_AIO_x86_x64.exe"), file: "VisualCppRedist_AIO_x86_x64.exe", unpack: None },
];

/// Где лежит программа после скачивания (архивы — папкой).
pub fn installed_path(e: &Engine, app: &App) -> PathBuf {
    let dir = apps_dir(e);
    match app.unpack {
        Some(folder) => dir.join(folder),
        None => dir.join(app.file),
    }
}

pub fn downloaded(e: &Engine, app: &App) -> bool {
    let p = installed_path(e, app);
    if app.unpack.is_some() { std::fs::read_dir(&p).is_ok_and(|mut d| d.next().is_some()) } else { p.is_file() }
}

/// Первое совпадение «до … после» в тексте.
fn between<'a>(text: &'a str, before: &str, after: &str) -> Option<&'a str> {
    let start = text.find(before)? + before.len();
    let len = text[start..].find(after)?;
    Some(&text[start..start + len])
}

fn location(headers: &str) -> Option<String> {
    headers.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case("location").then(|| v.trim().to_string())
    })
}

/// Ссылка на MSI Afterburner: Guru3D выдаёт её формой и переадресацией.
fn guru3d(e: &Engine) -> Option<String> {
    let page = "https://www.guru3d.com/download/msi-afterburner-beta-download/";
    let html = e.fetch(page, 20)?;
    let form = between(&html, "name=\"aform\"", ">").and_then(|tag| between(tag, "value=\"", "\"")).map(String::from)?;
    let mirrors = e.fetch_form(&format!("{page}mirrors"), Some(&format!("aform={form}")));
    let link = between(&mirrors, "href=\"https://www.guru3d.com/getdownload/", "\"")?;
    let headers = e.fetch_form(&format!("https://www.guru3d.com/getdownload/{link}"), None);
    // На зеркале NLUUG HTTPS искусственно медленный, HTTP — нет
    location(&headers).map(|u| u.replace("https://ftp.nluug.nl/", "http://ftp.nluug.nl/"))
}

/// Ссылка на NVCleanstall: TechPowerUp выдаёт её формой.
fn techpowerup(e: &Engine) -> Option<String> {
    let page = "https://www.techpowerup.com/download/techpowerup-nvcleanstall/";
    let html = e.fetch(page, 20)?;
    let id = between(&html, "<input type=\"hidden\" name=\"id\" value=\"", "\"")?;
    location(&e.fetch_form(page, Some(&format!("id={id}&server_id=19"))))
}

/// Скачивает программу; архив распаковывает. `progress` — (скачано, всего байт).
pub fn fetch(e: &mut Engine, app: &App, progress: &dyn Fn(u64, u64)) -> Res {
    let url = match app.source {
        Source::Direct(u) => u.to_string(),
        Source::Guru3d => guru3d(e).ok_or("Не удалось получить ссылку с Guru3D")?,
        Source::TechPowerUp => techpowerup(e).ok_or("Не удалось получить ссылку с TechPowerUp")?,
    };
    let dir = apps_dir(e);
    let dest = dir.join(app.file);
    // Некоторые серверы не любят несколько соединений сразу
    let parts = if url.contains("cloudflareclient.com") || url.contains("techpowerup.com") { 1 } else { 8 };
    e.download(&url, &dest, parts, progress)?;
    if let Some(folder) = app.unpack {
        let target = dir.join(folder);
        e.remove_path(&target)?;
        e.unzip(&dest, &target)?;
    }
    Ok(())
}

pub fn fetch_app(e: &mut Engine, id: &str, progress: &dyn Fn(u64, u64)) -> Res {
    let app = APPS.iter().find(|a| a.id == id).ok_or_else(|| format!("Неизвестная программа: {id}"))?;
    fetch(e, app, progress)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_download_pages() {
        let html = r#"<form><input name="aform" type="hidden" value="ab12cd"></form>"#;
        let tag = between(html, "name=\"aform\"", ">").unwrap();
        assert_eq!(between(tag, "value=\"", "\""), Some("ab12cd"));
        assert_eq!(location("HTTP/1.1 302 Found\r\nLocation: https://x/y.zip\r\n\r\n").as_deref(), Some("https://x/y.zip"));
        assert!(APPS.iter().all(|a| !a.file.is_empty() && !matches!(a.source, Source::Direct(u) if !u.starts_with("https://"))));
    }
}
