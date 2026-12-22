//! Скачивание программ в папку MyProgramsEXE: curl из Windows, большие файлы — в 8 потоков. Каждый файл проверяется:
//! по цифровой подписи издателя, а у программ без подписи — по опубликованной контрольной сумме.

use crate::catalog::apps_dir;
use crate::engine::signature::Trust;
use crate::engine::{Engine, Res};
use std::path::PathBuf;

/// Откуда брать ссылку: прямая, из каталога winget или со страницы сайта.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Direct(&'static str),
    /// Последняя версия из манифеста установщика в открытом каталоге winget (microsoft/winget-pkgs).
    Winget(&'static str),
    /// Файл последнего выпуска на GitHub: репозиторий и имя файла. Сумму SHA-256 публикует сам GitHub.
    GitHub(&'static str, &'static str),
    /// Страница загрузки KMPlayer: ссылку на текущую версию она отдаёт только переходом с сайта.
    Kmplayer,
    /// TechPowerUp выдаёт ссылку формой.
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
    /// Издатель в цифровой подписи (часть названия). `None` — подписи нет, проверяется только контрольная сумма.
    pub signer: Option<&'static str>,
}

/// Ссылка на файл и его контрольная сумма, если она опубликована.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Link {
    url: String,
    sha256: Option<String>,
}

impl Link {
    fn plain(url: impl Into<String>) -> Self {
        Self { url: url.into(), sha256: None }
    }
}

pub const APPS: [App; 15] = [
    App { id: "chrome", name: "Google Chrome", what: "Браузер", source: Source::Direct("https://edgedl.me.gvt1.com/tag/s/appguid%3D%7B8A69D345-D564-463C-AFF1-A69D9E530F96%7D%26appname%3DGoogle%2520Chrome%26needsadmin%3Dprefers/chrome/install/ChromeStandaloneSetup64.exe"), file: "chrome_setup.exe", unpack: None, signer: Some("Google LLC") },
    App { id: "steam", name: "Steam", what: "Клиент Steam", source: Source::Direct("https://cdn.akamai.steamstatic.com/client/installer/SteamSetup.exe"), file: "steam_setup.exe", unpack: None, signer: Some("Valve") },
    App { id: "faceit", name: "Faceit Anti-Cheat", what: "Античит для матчей Faceit", source: Source::Direct("https://anticheat-client.faceit-cdn.net/FACEITInstaller_64.exe"), file: "faceit_ac_setup.exe", unpack: None, signer: Some("FACEIT") },
    App { id: "7zip", name: "7-Zip", what: "Архиватор", source: Source::Winget("7zip.7zip"), file: "7z_setup.exe", unpack: None, signer: None },
    App { id: "kmplayer", name: "KMPlayer", what: "Видеоплеер", source: Source::Kmplayer, file: "kmp_setup.exe", unpack: None, signer: Some("PANDORA") },
    App { id: "honeyview", name: "Honeyview", what: "Просмотр картинок", source: Source::Direct("https://bandisoft.app/honeyview/HONEYVIEW-SETUP.EXE"), file: "honeyview_setup.exe", unpack: None, signer: Some("Bandisoft") },
    App { id: "warp", name: "Cloudflare WARP (1.1.1.1)", what: "Быстрый DNS и обход проблем маршрута", source: Source::Direct("https://1111-releases.cloudflareclient.com/windows/Cloudflare_WARP_Release-x64.msi"), file: "cloudflare_warp_setup.msi", unpack: None, signer: Some("Cloudflare") },
    App { id: "aida64", name: "AIDA64 Extreme", what: "Сведения о железе и тесты", source: Source::Winget("FinalWire.AIDA64.Extreme"), file: "aida64_setup.exe", unpack: None, signer: Some("FinalWire") },
    App { id: "afterburner", name: "MSI Afterburner", what: "Мониторинг и разгон видеокарты", source: Source::Winget("Guru3D.Afterburner"), file: "MSIAfterburnerSetup.zip", unpack: Some("MSIAfterburner"), signer: Some("MICRO-STAR INTERNATIONAL") },
    App { id: "revo", name: "Revo Uninstaller", what: "Удаление программ без следов", source: Source::Direct("https://download.revouninstaller.com/download/RevoUninProSetup.exe"), file: "revo_setup.exe", unpack: None, signer: Some("VS REVO GROUP") },
    App { id: "nvcleanstall", name: "NVCleanstall", what: "Драйвер NVIDIA без лишних компонентов", source: Source::TechPowerUp, file: "NVCleanstall_setup.exe", unpack: None, signer: Some("TechPowerUp") },
    App { id: "autoruns", name: "Autoruns (Sysinternals)", what: "Автозагрузка программ", source: Source::Direct("https://download.sysinternals.com/files/Autoruns.zip"), file: "Autoruns.zip", unpack: Some("Autoruns"), signer: Some("Microsoft Corporation") },
    App { id: "npi", name: "NVIDIA Profile Inspector", what: "Просмотр и правка профилей драйвера NVIDIA", source: Source::GitHub("Orbmu2k/nvidiaProfileInspector", "nvidiaProfileInspector.zip"), file: "nvidiaProfileInspector.zip", unpack: Some("NvidiaProfileInspector"), signer: None },
    App { id: "presentmon", name: "PresentMon", what: "Замер времени кадра для страницы «Замер FPS»", source: Source::Winget("Intel.PresentMon.Console"), file: "PresentMon.exe", unpack: None, signer: Some("Intel Corporation") },
    App { id: "vcredist", name: "Visual C++ Redistributable AIO", what: "Библиотеки, без которых не запускаются игры", source: Source::GitHub("abbodi1406/vcredist", "VisualCppRedist_AIO_x86_x64.exe"), file: "VisualCppRedist_AIO_x86_x64.exe", unpack: None, signer: None },
];

/// Где лежит программа после скачивания (архивы — папкой).
pub fn installed_path(e: &Engine, app: &App) -> PathBuf {
    let dir = apps_dir(e);
    match app.unpack {
        Some(folder) => dir.join(folder),
        None => dir.join(app.file),
    }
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

const WINGET_LIST: &str = "https://api.github.com/repos/microsoft/winget-pkgs/contents/manifests";
const WINGET_RAW: &str = "https://raw.githubusercontent.com/microsoft/winget-pkgs/master/manifests";

/// Папка пакета в каталоге winget: «Guru3D.Afterburner» → «g/Guru3D/Afterburner».
fn winget_path(id: &str) -> String {
    format!("{}/{}", id.get(..1).unwrap_or_default().to_lowercase(), id.replace('.', "/"))
}

/// Старшая версия из списка папок пакета. Папки вроде «Beta» и «.validation» не версии.
fn newest_version(listing: &str) -> Option<String> {
    let list: Vec<serde_json::Value> = serde_json::from_str(listing).ok()?;
    let parse = |name: &str| name.split('.').map(|p| p.parse::<u32>().ok()).collect::<Option<Vec<u32>>>();
    let dirs = list.iter().filter(|x| x["type"] == "dir").filter_map(|x| x["name"].as_str());
    dirs.filter_map(|n| Some((parse(n)?, n.to_string()))).max().map(|(_, n)| n)
}

/// Установщик из манифеста winget: для 64-разрядной Windows, если такой есть, иначе первый в списке.
/// Каждая запись списка начинается с «- Architecture: …».
fn installer(yaml: &str) -> Option<Link> {
    let mut list: Vec<(String, Link)> = vec![];
    for l in yaml.lines().map(str::trim) {
        if let Some(arch) = l.strip_prefix("- Architecture:") {
            list.push((arch.trim().into(), Link::plain("")));
        } else if let (Some(url), Some(x)) = (l.strip_prefix("InstallerUrl:"), list.last_mut()) {
            // Квадратные скобки в имени файла curl принял бы за шаблон адресов
            x.1.url = url.trim().replace('[', "%5B").replace(']', "%5D");
        } else if let (Some(sum), Some(x)) = (l.strip_prefix("InstallerSha256:"), list.last_mut()) {
            x.1.sha256 = Some(sum.trim().to_lowercase());
        }
    }
    list.retain(|(_, x)| x.url.starts_with("https://"));
    let at = list.iter().position(|(arch, _)| arch == "x64").unwrap_or(0);
    (at < list.len()).then(|| list.swap_remove(at).1)
}

/// Файл последнего выпуска на GitHub с контрольной суммой.
fn github(e: &Engine, repo: &str, name: &str) -> Option<Link> {
    let release: serde_json::Value = serde_json::from_str(&e.fetch(&format!("https://api.github.com/repos/{repo}/releases/latest"), 20)?).ok()?;
    let asset = release["assets"].as_array()?.iter().find(|a| a["name"] == name)?;
    let url = asset["browser_download_url"].as_str().filter(|u| u.starts_with("https://github.com/"))?;
    let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    Some(Link { url: url.into(), sha256: Some(sha256.into()) })
}

/// Установщик последней версии из каталога winget.
fn winget(e: &Engine, id: &str) -> Option<Link> {
    let path = winget_path(id);
    let version = newest_version(&e.fetch(&format!("{WINGET_LIST}/{path}"), 20)?)?;
    installer(&e.fetch(&format!("{WINGET_RAW}/{path}/{version}/{id}.installer.yaml"), 20)?)
}

/// Ссылка на текущий KMPlayer: страница загрузки вызывает downloadLINK("…").
fn kmplayer(e: &Engine) -> Option<String> {
    let page = e.fetch_from("https://update.kmpmedia.net/player/download/kmp64x/en_US", Some("https://www.kmplayer.com/home"), 20)?;
    let url = between(&page, "downloadLINK(\"", "\"")?;
    url.starts_with("https://dn.kmplayer.com/").then(|| url.to_string())
}

/// Ссылка на NVCleanstall: TechPowerUp выдаёт её формой.
fn techpowerup(e: &Engine) -> Option<String> {
    let page = "https://www.techpowerup.com/download/techpowerup-nvcleanstall/";
    let html = e.fetch(page, 20)?;
    let id = between(&html, "<input type=\"hidden\" name=\"id\" value=\"", "\"")?;
    location(&e.fetch_form(page, Some(&format!("id={id}&server_id=19"))))
}

/// Скачивает программу и проверяет её; архив распаковывает. `progress` — (скачано, всего байт).
pub fn fetch(e: &mut Engine, app: &App, progress: &dyn Fn(u64, u64)) -> Res {
    let Link { url, sha256 } = match app.source {
        Source::Direct(u) => Link::plain(u),
        Source::Winget(id) => winget(e, id).ok_or("Не удалось получить ссылку из каталога winget")?,
        Source::GitHub(repo, name) => github(e, repo, name).ok_or("GitHub не вернул ссылку на последний выпуск и его контрольную сумму")?,
        Source::Kmplayer => kmplayer(e).map(Link::plain).ok_or("Не удалось получить ссылку со страницы загрузки KMPlayer")?,
        Source::TechPowerUp => techpowerup(e).map(Link::plain).ok_or("Не удалось получить ссылку с TechPowerUp")?,
    };
    let trust = Trust { sha256, signer: app.signer };
    if trust == Trust::default() {
        return Err("Программа не скачана: нет ни цифровой подписи, ни контрольной суммы для проверки".into());
    }
    let dir = apps_dir(e);
    let dest = dir.join(app.file);
    // Некоторые серверы не любят несколько соединений сразу
    let parts = if url.contains("cloudflareclient.com") || url.contains("techpowerup.com") { 1 } else { 8 };
    e.download(&url, &dest, parts, &trust, progress)?;
    if let Some(folder) = app.unpack {
        e.unzip(&dest, &dir.join(folder), &trust)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_download_pages() {
        assert_eq!(location("HTTP/1.1 302 Found\r\nLocation: https://x/y.zip\r\n\r\n").as_deref(), Some("https://x/y.zip"));
        assert!(APPS.iter().all(|a| !a.file.is_empty() && !matches!(a.source, Source::Direct(u) if !u.starts_with("https://"))));
        // Каждую программу есть чем проверить: подпись издателя или опубликованная сумма
        assert!(APPS.iter().all(|a| a.signer.is_some() || matches!(a.source, Source::Winget(_) | Source::GitHub(..))));
    }

    /// Настоящие сайты: ссылки, которые вычисляются, а не записаны в списке.
    #[test]
    #[ignore = "обращается к сайтам"]
    fn links_of_the_real_sites() {
        let e = Engine::new(crate::engine::Mode::ReadOnly, Engine::default_data_dir()).unwrap();
        for a in &APPS {
            let link = match a.source {
                Source::Winget(id) => winget(&e, id),
                Source::GitHub(repo, name) => github(&e, repo, name),
                _ => continue,
            };
            println!("{}: {link:?}", a.name);
            assert!(link.is_some_and(|l| l.sha256.is_some_and(|s| s.len() == 64)), "{}", a.name);
        }
        let kmp = kmplayer(&e);
        let nvc = techpowerup(&e);
        println!("KMPlayer: {kmp:?}\nNVCleanstall: {nvc:?}");
        assert!(kmp.is_some() && nvc.is_some());
    }

    /// Скачанные раньше программы из папки `KAZUMA_PROGRAMS` проходят проверку подписи.
    #[test]
    #[ignore = "нужна папка с программами: переменная KAZUMA_PROGRAMS"]
    fn signatures_of_downloaded_programs() {
        let dir = PathBuf::from(std::env::var("KAZUMA_PROGRAMS").unwrap());
        for a in &APPS {
            let trust = Trust { sha256: None, signer: a.signer };
            let path = dir.join(a.unpack.unwrap_or(a.file));
            if path.exists() {
                let r = if a.unpack.is_some() { trust.check_folder(&path) } else { trust.check(&path) };
                println!("{}: {r:?}", a.name);
                r.unwrap();
            }
        }
    }

    /// Ответы сайтов в том виде, в каком они пришли 21.12.2026.
    #[test]
    fn links_come_from_winget_and_the_kmplayer_page() {
        let mut sb = crate::engine::tests::Sandbox::new();
        let e = &mut sb.e;
        assert_eq!(winget_path("Guru3D.Afterburner"), "g/Guru3D/Afterburner");
        let listing = r#"[{"name":".validation","type":"file"},{"name":"4.6.5","type":"dir"},{"name":"4.6.10","type":"dir"},{"name":"4.6.6","type":"dir"},{"name":"Beta","type":"dir"}]"#;
        assert_eq!(newest_version(listing).as_deref(), Some("4.6.10"), "версии сравниваются числами");
        e.fakes.insert(format!("url:{WINGET_LIST}/g/Guru3D/Afterburner"), listing.into());
        e.fakes.insert(
            format!("url:{WINGET_RAW}/g/Guru3D/Afterburner/4.6.10/Guru3D.Afterburner.installer.yaml"),
            "PackageIdentifier: Guru3D.Afterburner\nInstallers:\n- Architecture: x86\n  InstallerUrl: https://ftp.nluug.nl/pub/games/PC/guru3d/afterburner/[Guru3D]-MSIAfterburnerSetup4610.zip\n  InstallerSha256: 348E9690AB\n".into(),
        );
        let link = winget(e, "Guru3D.Afterburner").unwrap();
        assert_eq!(link.url, "https://ftp.nluug.nl/pub/games/PC/guru3d/afterburner/%5BGuru3D%5D-MSIAfterburnerSetup4610.zip");
        assert_eq!(link.sha256.as_deref(), Some("348e9690ab"));
        // Из нескольких установщиков берётся первый для x64 — и его же сумма
        let several = "Installers:\n- Architecture: x86\n  InstallerUrl: https://a/x86.exe\n  InstallerSha256: 01\n- Architecture: x64\n  InstallerType: exe\n  InstallerUrl: https://a/x64.exe\n  InstallerSha256: 02\n- Architecture: arm64\n  InstallerUrl: https://a/arm64.exe\n  InstallerSha256: 03\n- Architecture: x64\n  InstallerUrl: https://a/x64.msi\n  InstallerSha256: 04\n";
        assert_eq!(installer(several), Some(Link { url: "https://a/x64.exe".into(), sha256: Some("02".into()) }));
        assert_eq!(installer("Installers:\n- Architecture: x64\n  InstallerUrl: http://a/x64.exe\n"), None, "без TLS не скачиваем");
        e.fakes.insert(
            "url:https://api.github.com/repos/a/b/releases/latest".into(),
            r#"{"assets":[{"name":"x.zip","digest":"sha256:aa","browser_download_url":"https://github.com/a/b/releases/download/1/x.zip"},{"name":"y.zip","digest":null,"browser_download_url":"https://github.com/a/b/y.zip"}]}"#.into(),
        );
        assert_eq!(github(e, "a/b", "x.zip"), Some(Link { url: "https://github.com/a/b/releases/download/1/x.zip".into(), sha256: Some("aa".into()) }));
        assert_eq!(github(e, "a/b", "y.zip"), None, "без суммы проверить нечего");
        e.fakes.insert(
            "url:https://update.kmpmedia.net/player/download/kmp64x/en_US".into(),
            r#"<script> function downloadLINK(url){ a = document.createElement("a"); a.href = url; a.click(); } downloadLINK("https://dn.kmplayer.com/Dn/kmp64x/KMP64_2026.10.27.9.exe"); </script>"#.into(),
        );
        assert_eq!(kmplayer(e).as_deref(), Some("https://dn.kmplayer.com/Dn/kmp64x/KMP64_2026.10.27.9.exe"));
        // Чужой адрес вместо файла KMPlayer не принимается
        e.fakes.insert("url:https://update.kmpmedia.net/player/download/kmp64x/en_US".into(), r#"downloadLINK("https://example.com/x.exe")"#.into());
        assert!(kmplayer(e).is_none());
    }
}
