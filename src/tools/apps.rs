//! Приложения, которые Windows ставит сама: что установлено, что осталось частично и что удалено.
//!
//! Состояние каждый раз определяется проверкой компьютера: пакеты Microsoft Store у всех пользователей,
//! копии, подготовленные для новых учётных записей, дополнительные компоненты, файлы, службы, задачи и реестр.
//! Записи программы об удалении нужны только для одного — заметить, что Windows вернула приложение.

use crate::engine::{Engine, Level, Mode, Res};
use crate::sys::Sys;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// Флаг state.json: приложения, которые удалила программа, и время удаления.
const REMOVED: &str = "RemovedApps";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Cloud,
    Assistant,
    News,
    Media,
    Tools,
    Xbox,
    Support,
    Component,
    Legacy,
    Promo,
    Other,
    System,
}

impl Group {
    pub const ALL: [Self; 12] = [
        Self::Cloud, Self::Assistant, Self::News, Self::Media, Self::Tools, Self::Xbox, Self::Support, Self::Component, Self::Legacy, Self::Promo,
        Self::Other, Self::System,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Cloud => "Облако, связь и браузер",
            Self::Assistant => "Виджеты, поиск и ИИ",
            Self::News => "Новости, погода и игры",
            Self::Media => "Фото, видео и звук",
            Self::Tools => "Стандартные программы",
            Self::Xbox => "Xbox",
            Self::Support => "Справка и служебные",
            Self::Component => "Дополнительные компоненты",
            Self::Legacy => "Приложения Windows 10",
            Self::Promo => "Приложения из рекламы в «Пуске»",
            Self::Other => "Другие приложения из Microsoft Store",
            Self::System => "Системные приложения",
        }
    }
}

/// Откуда приложение берётся и чем удаляется.
#[derive(Clone, Copy, Debug)]
enum Source {
    /// Пакеты Microsoft Store: имена без издателя.
    Store(&'static [&'static str]),
    /// Дополнительный компонент Windows: начало имени до «~».
    Capability(&'static str),
    /// Компонент Windows (dism /get-features).
    Feature(&'static str),
    /// Установщик Windows: названия в списке программ.
    Msi(&'static [&'static str]),
    OneDrive,
    Edge,
    WebView,
}

#[derive(Clone, Copy, Debug)]
struct App {
    id: &'static str,
    name: &'static str,
    what: &'static str,
    group: Group,
    source: Source,
    /// Сборки Windows, в которые приложение входит: с первой включительно до последней.
    builds: (u32, u32),
    /// Почему приложение не удаляется. Пусто — удалить можно.
    keep: &'static str,
}

const ANY: (u32, u32) = (0, u32::MAX);
const WIN10: (u32, u32) = (0, 22000);
const WIN11: (u32, u32) = (22000, u32::MAX);
/// В состав Windows не входит: ставится само позже, поэтому показывается только найденное.
const LATER: (u32, u32) = (0, 0);

const fn app(id: &'static str, name: &'static str, what: &'static str, group: Group, source: Source, builds: (u32, u32)) -> App {
    App { id, name, what, group, source, builds, keep: "" }
}

const fn system(id: &'static str, name: &'static str, what: &'static str, source: Source, builds: (u32, u32), keep: &'static str) -> App {
    App { id, name, what, group: Group::System, source, builds, keep }
}

use Group::*;
use Source::{Capability, Feature, Msi, Store};

/// Всё, что Windows 10 и 11 ставят по умолчанию или добавляют сами.
/// Источники: политика удаления приложений Windows 11 25H2 (AppxPackageManager.admx), состав образов 22H2 и 24H2,
/// перечень дополнительных компонентов Microsoft.
const APPS: &[App] = &[
    app("onedrive", "OneDrive", "Облачное хранилище Microsoft", Cloud, Source::OneDrive, ANY),
    app("edge", "Microsoft Edge", "Браузер. Компонент WebView2 для других программ остаётся", Cloud, Source::Edge, ANY),
    app("office-hub", "Microsoft 365 Copilot (Office)", "Вход в приложения Microsoft 365", Cloud, Store(&["Microsoft.MicrosoftOfficeHub"]), ANY),
    app("outlook", "Outlook для Windows", "Новая почта Microsoft", Cloud, Store(&["Microsoft.OutlookForWindows"]), (19045, u32::MAX)),
    app("mail", "Почта и Календарь", "Прежняя почта Windows", Cloud, Store(&["microsoft.windowscommunicationsapps"]), (0, 26100)),
    app("people", "Люди", "Контакты для «Почты»", Cloud, Store(&["Microsoft.People"]), (0, 26100)),
    app("teams", "Microsoft Teams", "Чаты и звонки", Cloud, Store(&["MSTeams", "MicrosoftTeams"]), WIN11),
    app("todo", "Microsoft To Do", "Список дел", Cloud, Store(&["Microsoft.Todos"]), WIN11),
    app("sticky-notes", "Записки", "Заметки на рабочем столе", Cloud, Store(&["Microsoft.MicrosoftStickyNotes"]), ANY),
    app("power-automate", "Power Automate", "Автоматизация действий", Cloud, Store(&["Microsoft.PowerAutomateDesktop"]), WIN11),
    app("phone-link", "Связь с телефоном", "Уведомления и звонки телефона на компьютере", Cloud, Store(&["Microsoft.YourPhone"]), ANY),
    app("cross-device", "Связь между устройствами", "Фоновый узел для «Связи с телефоном»", Cloud, Store(&["MicrosoftWindows.CrossDevice"]), (22621, u32::MAX)),
    app("family", "Семья", "Родительский контроль Microsoft", Cloud, Store(&["MicrosoftCorporationII.MicrosoftFamily"]), (22000, 26100)),
    app("onenote", "OneNote для Windows 10", "Заметки", Cloud, Store(&["Microsoft.Office.OneNote"]), WIN10),
    app("skype", "Skype", "Звонки и сообщения", Cloud, Store(&["Microsoft.SkypeApp"]), WIN10),
    app(
        "office-agents",
        "Фоновые компоненты Office",
        "ИИ-функции, уведомления и спутники Microsoft 365",
        Cloud,
        Store(&["aimgr", "Microsoft.Office.ActionsServer", "Microsoft.OfficePushNotificationUtility", "Microsoft.M365Companions"]),
        LATER,
    ),
    app("copilot", "Copilot", "ИИ-помощник Microsoft", Assistant, Store(&["Microsoft.Copilot", "Microsoft.Windows.Ai.Copilot.Provider"]), (22631, u32::MAX)),
    app("widgets", "Виджеты", "Лента новостей и погоды на панели задач", Assistant, Store(&["MicrosoftWindows.Client.WebExperience", "Microsoft.WidgetsPlatformRuntime"]), WIN11),
    app("start-experiences", "Start Experiences", "Содержимое ленты виджетов", Assistant, Store(&["Microsoft.StartExperiencesApp"]), (22631, u32::MAX)),
    app("bing-search", "Поиск Bing", "Результаты из интернета в «Пуске»", Assistant, Store(&["Microsoft.BingSearch"]), (26100, u32::MAX)),
    app("cortana", "Кортана", "Голосовой помощник", Assistant, Store(&["Microsoft.549981C3F5F10"]), (19041, 22631)),
    app("ai-hub", "AI Hub", "Рекомендации функций ИИ", Assistant, Store(&["Microsoft.Windows.AIHub"]), LATER),
    app("news", "Новости", "Лента MSN", News, Store(&["Microsoft.BingNews", "Microsoft.News"]), WIN11),
    app("weather", "Погода", "Прогноз MSN", News, Store(&["Microsoft.BingWeather"]), ANY),
    app("maps", "Карты", "Карты Windows", News, Store(&["Microsoft.WindowsMaps"]), (0, 26100)),
    app("solitaire", "Solitaire Collection", "Пасьянсы с рекламой", News, Store(&["Microsoft.MicrosoftSolitaireCollection"]), ANY),
    app(
        "bing-old",
        "Старые приложения Bing",
        "Финансы, спорт, еда, здоровье, путешествия и переводчик",
        News,
        Store(&["Microsoft.BingFinance", "Microsoft.BingSports", "Microsoft.BingFoodAndDrink", "Microsoft.BingHealthAndFitness", "Microsoft.BingTravel", "Microsoft.BingTranslator"]),
        LATER,
    ),
    app("photos", "Фотографии", "Просмотр изображений", Media, Store(&["Microsoft.Windows.Photos"]), ANY),
    app("camera", "Камера", "Съёмка с веб-камеры", Media, Store(&["Microsoft.WindowsCamera"]), ANY),
    app("clipchamp", "Clipchamp", "Видеоредактор", Media, Store(&["Clipchamp.Clipchamp"]), (22621, u32::MAX)),
    app("media-player", "Медиаплеер", "Музыка и видео", Media, Store(&["Microsoft.ZuneMusic"]), ANY),
    app("movies", "Кино и ТВ", "Просмотр видео", Media, Store(&["Microsoft.ZuneVideo"]), (0, 26100)),
    app("sound-recorder", "Звукозапись", "Запись с микрофона", Media, Store(&["Microsoft.WindowsSoundRecorder"]), ANY),
    app("media-player-old", "Проигрыватель Windows Media", "Прежняя версия проигрывателя", Media, Capability("Media.WindowsMediaPlayer"), (17134, u32::MAX)),
    app("calculator", "Калькулятор", "Калькулятор Windows", Tools, Store(&["Microsoft.WindowsCalculator"]), ANY),
    app("clock", "Часы", "Будильник, таймер и секундомер", Tools, Store(&["Microsoft.WindowsAlarms"]), ANY),
    app("snipping", "Ножницы", "Снимки экрана по Win+Shift+S", Tools, Store(&["Microsoft.ScreenSketch"]), ANY),
    app("paint", "Paint", "Графический редактор", Tools, Store(&["Microsoft.Paint"]), WIN11),
    app("notepad", "Блокнот", "Текстовый редактор", Tools, Store(&["Microsoft.WindowsNotepad"]), WIN11),
    app("terminal", "Терминал", "Командная строка и PowerShell", Tools, Store(&["Microsoft.WindowsTerminal"]), WIN11),
    app("remote-desktop", "Подключение к удалённому рабочему столу", "Вход на другие компьютеры (mstsc)", Tools, Feature("Microsoft-RemoteDesktopConnection"), (22631, u32::MAX)),
    app("xbox", "Xbox", "Магазин игр и Game Pass", Xbox, Store(&["Microsoft.GamingApp", "Microsoft.XboxApp"]), ANY),
    app("game-bar", "Xbox Game Bar", "Оверлей по Win+G и запись игр", Xbox, Store(&["Microsoft.XboxGamingOverlay", "Microsoft.XboxGameOverlay"]), ANY),
    app("xbox-identity", "Xbox: учётная запись", "Вход в игры с учётной записью Xbox", Xbox, Store(&["Microsoft.XboxIdentityProvider"]), ANY),
    app("xbox-tcui", "Xbox: окна игр", "Приглашения и профили внутри игр", Xbox, Store(&["Microsoft.Xbox.TCUI"]), ANY),
    app("xbox-speech", "Xbox: речь в текст", "Субтитры игрового чата", Xbox, Store(&["Microsoft.XboxSpeechToTextOverlay"]), ANY),
    app("get-help", "Техническая поддержка", "Справка Microsoft", Support, Store(&["Microsoft.GetHelp"]), ANY),
    app("tips", "Советы", "Подсказки по Windows", Support, Store(&["Microsoft.Getstarted"]), (0, 26100)),
    app("feedback", "Центр отзывов", "Отзывы для Microsoft", Support, Store(&["Microsoft.WindowsFeedbackHub"]), ANY),
    app("quick-assist", "Быстрая помощь", "Доступ к компьютеру для помощника", Support, Store(&["MicrosoftCorporationII.QuickAssist"]), (22621, u32::MAX)),
    app("quick-assist-old", "Быстрая помощь (прежняя)", "Доступ к компьютеру для помощника", Support, Capability("App.Support.QuickAssist"), (0, 22621)),
    app("dev-home", "Dev Home", "Панель разработчика", Support, Store(&["Microsoft.Windows.DevHome"]), (22631, 26200)),
    app("pc-manager", "PC Manager", "Очистка и ускорение от Microsoft", Support, Store(&["Microsoft.PCManager", "Microsoft.MicrosoftPCManager"]), LATER),
    app("health-check", "Проверка работоспособности ПК", "Совместимость с Windows 11", Support, Msi(&["Windows PC Health Check", "Проверка работоспособности ПК Windows"]), LATER),
    app("update-health", "Microsoft Update Health Tools", "Помощник обновления Windows", Support, Msi(&["Microsoft Update Health Tools"]), LATER),
    app("steps-recorder", "Средство записи действий", "Пошаговая запись со снимками экрана", Component, Capability("App.StepsRecorder"), (19041, u32::MAX)),
    app("wordpad", "WordPad", "Текстовый редактор", Component, Capability("Microsoft.Windows.WordPad"), (19041, 26100)),
    app("ie-mode", "Режим Internet Explorer", "Старые сайты в Edge", Component, Capability("Browser.InternetExplorer"), ANY),
    app("math-input", "Распознаватель математических знаков", "Рукописный ввод формул", Component, Capability("MathRecognizer"), (17763, u32::MAX)),
    app("powershell-ise", "PowerShell ISE", "Редактор сценариев PowerShell", Component, Capability("Microsoft.Windows.PowerShell.ISE"), (19041, u32::MAX)),
    app("print-console", "Управление печатью", "Принтеры и серверы печати", Component, Capability("Print.Management.Console"), (19041, u32::MAX)),
    app("fax-scan", "Факсы и сканирование", "Отправка факсов и сканер", Component, Capability("Print.Fax.Scan"), (19041, 22621)),
    app("openssh", "Клиент OpenSSH", "Команда ssh, нужна и для git по SSH", Component, Capability("OpenSSH.Client"), (17134, u32::MAX)),
    app("notepad-classic", "Блокнот (классический)", "Запасной текстовый редактор", Component, Capability("Microsoft.Windows.Notepad"), (19041, u32::MAX)),
    app("paint-classic", "Paint (классический)", "Графический редактор", Component, Capability("Microsoft.Windows.MSPaint"), (19041, 22000)),
    app("hello-face", "Распознавание лиц Windows Hello", "Вход по лицу", Component, Capability("Hello.Face"), ANY),
    app("mail-sync", "Синхронизация почты Exchange", "Для «Почты», «Календаря» и «Людей»", Component, Capability("OneCoreUAP.OneSync"), (16299, u32::MAX)),
    app("themes", "Дополнительные темы и обои", "Встроенные темы оформления", Component, Capability("Microsoft.Wallpapers.Extended"), (22621, u32::MAX)),
    app("vbscript", "VBScript", "Сценарии .vbs, нужны старым установщикам", Component, Capability("VBSCRIPT"), (26100, u32::MAX)),
    app("wmic", "WMIC", "Старая команда управления Windows", Component, Capability("WMIC"), (22621, 26100)),
    app("sense", "Агент Defender for Endpoint", "Защита корпоративных компьютеров", Component, Capability("Microsoft.Windows.Sense.Client"), (26100, u32::MAX)),
    app("work-folders", "Рабочие папки", "Синхронизация с файловым сервером", Component, Feature("WorkFolders-Client"), ANY),
    app("paint-3d", "Paint 3D", "Редактор объёмных рисунков", Legacy, Store(&["Microsoft.MSPaint"]), WIN10),
    app("3d-viewer", "Средство 3D-просмотра", "Просмотр трёхмерных моделей", Legacy, Store(&["Microsoft.Microsoft3DViewer"]), WIN10),
    app("mixed-reality", "Портал смешанной реальности", "Шлемы Windows Mixed Reality", Legacy, Store(&["Microsoft.MixedReality.Portal"]), WIN10),
    app("wallet", "Microsoft Pay", "Карты и оплата", Legacy, Store(&["Microsoft.Wallet"]), WIN10),
    app("3d-builder", "3D Builder и печать 3D", "Подготовка моделей к печати", Legacy, Store(&["Microsoft.3DBuilder", "Microsoft.Print3D"]), LATER),
    app("mobile-plans", "Тарифные планы", "Мобильный интернет", Legacy, Store(&["Microsoft.OneConnect"]), LATER),
    app("messaging", "Сообщения", "СМС", Legacy, Store(&["Microsoft.Messaging"]), LATER),
    app("office-old", "Sway, Office Lens и Power BI", "Старые приложения Office", Legacy, Store(&["Microsoft.Office.Sway", "Microsoft.Office.Lens", "Microsoft.MicrosoftPowerBIForWindows"]), LATER),
    app("whiteboard", "Microsoft Whiteboard", "Доска для рисования", Legacy, Store(&["Microsoft.Whiteboard"]), LATER),
    app("speed-test", "Network Speed Test", "Проверка скорости сети", Legacy, Store(&["Microsoft.NetworkSpeedTest"]), LATER),
    app("linkedin", "LinkedIn", "Социальная сеть", Promo, Store(&["7EE7776C.LinkedInforWindows"]), LATER),
    app("spotify", "Spotify", "Музыка", Promo, Store(&["SpotifyAB.SpotifyMusic"]), LATER),
    app("whatsapp", "WhatsApp", "Сообщения и звонки", Promo, Store(&["5319275A.WhatsAppDesktop"]), LATER),
    app("instagram", "Instagram", "Социальная сеть", Promo, Store(&["Facebook.Instagram*"]), LATER),
    app("facebook", "Facebook", "Социальная сеть", Promo, Store(&["FACEBOOK.FACEBOOK"]), LATER),
    app("messenger", "Messenger", "Сообщения Facebook", Promo, Store(&["FACEBOOK.317180B0BB486"]), LATER),
    app("tiktok", "TikTok", "Короткие видео", Promo, Store(&["BytedancePte.Ltd.TikTok"]), LATER),
    app("twitter", "X (Twitter)", "Социальная сеть", Promo, Store(&["9E2F88E3.Twitter"]), LATER),
    app("netflix", "Netflix", "Фильмы и сериалы", Promo, Store(&["4DF9E0F8.Netflix"]), LATER),
    app("prime-video", "Prime Video", "Фильмы и сериалы", Promo, Store(&["AmazonVideo.PrimeVideo"]), LATER),
    app("disney", "Disney+", "Фильмы и сериалы", Promo, Store(&["Disney.37853FC22B2CE"]), LATER),
    app("candy-crush", "Candy Crush и другие игры King", "Игры из рекламы", Promo, Store(&["king.com.*"]), LATER),
    app(
        "promo-games",
        "Игры из «Пуска»",
        "March of Empires, Magic Kingdoms, Hidden City и другие",
        Promo,
        Store(&["A278AB0D.*", "828B5831.*", "Playtika.*", "*FarmVille*", "*CookingFever*", "flaregamesGmbH.*"]),
        LATER,
    ),
    app(
        "promo-apps",
        "Программы из «Пуска»",
        "Photoshop Express, Duolingo, Flipboard, Eclipse Manager и другие",
        Promo,
        Store(&["AdobeSystemsIncorporated.AdobePhotoshopExpress", "D5EA27B7.*", "*Flipboard*", "46928bounde.*", "ActiproSoftwareLLC.*", "89006A2E.AutodeskSketchBook", "PandoraMediaInc.*", "ShazamEntertainmentLtd.*"]),
        LATER,
    ),
    system("store", "Microsoft Store", "Магазин приложений", Store(&["Microsoft.WindowsStore", "Microsoft.StorePurchaseApp"]), ANY, "через него устанавливаются и обновляются приложения"),
    system("app-installer", "Установщик приложений", "Пакеты MSIX и команда winget", Store(&["Microsoft.DesktopAppInstaller", "Microsoft.Winget.Source"]), ANY, "без него не работает winget"),
    system("security-app", "Безопасность Windows", "Окно настроек защиты", Store(&["Microsoft.SecHealthUI"]), WIN11, "это окно Защитника и брандмауэра"),
    system(
        "codecs",
        "Расширения видео и изображений",
        "HEIC, HEVC, VP9, AV1, WebP и RAW",
        Store(&[
            "Microsoft.HEIFImageExtension", "Microsoft.HEVCVideoExtension*", "Microsoft.VP9VideoExtensions", "Microsoft.AV1VideoExtension",
            "Microsoft.WebMediaExtensions", "Microsoft.WebpImageExtension", "Microsoft.RawImageExtension", "Microsoft.MPEG2VideoExtension",
            "Microsoft.AVCEncoderVideoExtension",
        ]),
        ANY,
        "без них не открываются эти форматы",
    ),
    system("compat", "Улучшения совместимости приложений", "Исправления для старых программ", Store(&["Microsoft.ApplicationCompatibilityEnhancements"]), (26100, u32::MAX), "исправляет работу старых программ"),
    system("directx-db", "База конфигураций DirectX", "Параметры графики для игр", Capability("DirectX.Configuration.Database"), (19041, u32::MAX), "Windows берёт из неё параметры игр"),
    system("webview2", "WebView2", "Окна программ на движке Edge", Source::WebView, ANY, "на нём работают лаунчеры и другие программы"),
];

/// Панели драйверов и языковые пакеты среди прочих приложений Store: удалять их не предлагается.
const DRIVER_APPS: &[&str] = &[
    "*NVIDIA*", "*Realtek*", "*AMD*", "*Radeon*", "*IntelGraphics*", "*IGCC*", "*Thunderbolt*", "*Dolby*", "*Nahimic*", "*MaxxAudio*", "*DTS*",
    "Microsoft.LanguageExperiencePack*",
];

/// Сравнение с образцом: «*» в начале или в конце — любое продолжение.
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

fn any(name: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|p| matches(name, p))
}

// ----- Сведения о компьютере -----

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Package {
    name: String,
    /// Полное имя: «Имя_Версия_Архитектура__Издатель».
    full: String,
    family: String,
    /// System, Store, Developer, Enterprise.
    kind: String,
    /// Windows не даёт удалить пакет.
    fixed: bool,
    /// Установлен у текущего пользователя.
    mine: bool,
    /// Сколько ещё учётных записей его используют.
    users: u32,
}

impl Package {
    fn version(&self) -> &str {
        self.full.split('_').nth(1).unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Named {
    name: String,
    state: String,
}

/// Ответ PowerShell.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Raw {
    /// Видны пакеты всех пользователей (нужны права администратора).
    all_users: bool,
    #[serde(deserialize_with = "crate::health::list")]
    packages: Vec<Package>,
    #[serde(deserialize_with = "crate::health::list")]
    provisioned: Vec<String>,
    /// Компоненты, которые есть в системе. `None` — не запрашивались.
    components: Option<Value>,
}

impl Raw {
    fn component(&self, test: impl Fn(&str) -> bool) -> Option<Named> {
        let list = self.components.as_ref().map(crate::engine::state::as_list).unwrap_or_default();
        list.into_iter().filter_map(|v| serde_json::from_value::<Named>(v).ok()).find(|c| test(&c.name))
    }
}

const PACKAGES: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$o = [ordered]@{}
$mine = @{}; Get-AppxPackage | ForEach-Object { $mine[$_.PackageFullName] = $true }
$sid = ([Security.Principal.WindowsIdentity]::GetCurrent()).User.Value
$all = @(Get-AppxPackage -AllUsers); $o.AllUsers = $all.Count -gt 0
if (-not $o.AllUsers) { $all = @(Get-AppxPackage) }
$o.Packages = @($all | Where-Object { -not $_.IsFramework -and -not $_.IsResourcePackage } | ForEach-Object { [ordered]@{ Name = $_.Name; Full = $_.PackageFullName; Family = $_.PackageFamilyName; Kind = [string]$_.SignatureKind; Fixed = [bool]$_.NonRemovable; Mine = [bool]$mine[$_.PackageFullName]; Users = @($_.PackageUserInformation | Where-Object { [string]$_.InstallState -eq 'Installed' -and $_.UserSecurityId.Sid -ne $sid -and $_.UserSecurityId.Sid -ne 'S-1-5-18' }).Count } })
$o.Provisioned = @(Get-AppxProvisionedPackage -Online | ForEach-Object { [string]$_.DisplayName })
"#;

/// Имена двух компонентов собраны из частей: проверка «запрос только читает» приняла бы их за командлеты.
/// Без прав администратора Windows список не отдаёт: тогда поля в ответе нет и состояние считается неизвестным.
const COMPONENTS: &str = r#"
$known = @(Get-WindowsCapability -Online -LimitAccess)
if ($known.Count) {
$c = @($known | Where-Object { [string]$_.State -ne 'NotPresent' -and $_.Name -notlike 'Language.*' } | ForEach-Object { [ordered]@{ Name = $_.Name; State = [string]$_.State } })
$c += @(('Microsoft-' + 'RemoteDesktopConnection'), ('WorkFolders-' + 'Client') | ForEach-Object { Get-WindowsOptionalFeature -Online -FeatureName $_ } | Where-Object { [string]$_.State -like 'Enable*' } | ForEach-Object { [ordered]@{ Name = $_.FeatureName; State = [string]$_.State } })
$o.Components = $c
}
"#;

fn parse(text: &str) -> Option<Raw> {
    serde_json::from_str(text[text.find('{')?..].trim()).ok()
}

/// Список пакетов, а при `full` и дополнительных компонентов Windows (ещё несколько секунд).
/// Пакеты самой Windows есть всегда, поэтому пустой список — это отказ, а не «всё удалено».
fn read(e: &Engine, full: bool) -> Option<Raw> {
    let script = format!("{PACKAGES}{}$o | ConvertTo-Json -Depth 4 -Compress", if full { COMPONENTS } else { "" });
    parse(&e.ps_read(&script).ok()?.text).filter(|r| !r.packages.is_empty())
}

/// Папки Windows и пользователя. В режиме Test — в песочнице.
struct Places {
    local: PathBuf,
    roaming: PathBuf,
    common: PathBuf,
    programs: PathBuf,
    programs86: PathBuf,
    windows: PathBuf,
    profile: PathBuf,
    public: PathBuf,
    drive: PathBuf,
}

impl Places {
    fn of(e: &Engine) -> Self {
        if e.mode() == Mode::Test {
            let d = |n: &str| e.data_dir().join("fs").join(n);
            return Self {
                local: d("Local"), roaming: d("Roaming"), common: d("ProgramData"), programs: d("Program Files"), programs86: d("Program Files (x86)"),
                windows: d("Windows"), profile: d("User"), public: d("Public"), drive: d("C"),
            };
        }
        let env = |name: &str, or: &str| std::env::var_os(name).map_or_else(|| PathBuf::from(or), PathBuf::from);
        Self {
            local: env("LOCALAPPDATA", r"C:\Users\Default\AppData\Local"),
            roaming: env("APPDATA", r"C:\Users\Default\AppData\Roaming"),
            common: env("ProgramData", r"C:\ProgramData"),
            programs: env("ProgramFiles", r"C:\Program Files"),
            programs86: env("ProgramFiles(x86)", r"C:\Program Files (x86)"),
            windows: crate::engine::system_root(),
            profile: env("USERPROFILE", r"C:\Users\Default"),
            public: env("PUBLIC", r"C:\Users\Public"),
            drive: PathBuf::from(format!(r"{}\", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()))),
        }
    }

    /// Ярлыки программы в «Пуске» и на рабочих столах.
    fn links(&self, name: &str) -> Vec<PathBuf> {
        let file = format!("{name}.lnk");
        let menu = r"Microsoft\Windows\Start Menu\Programs";
        vec![self.roaming.join(menu).join(&file), self.common.join(menu).join(&file), self.profile.join("Desktop").join(&file), self.public.join("Desktop").join(&file)]
    }
}

const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const UNINSTALL: [&str; 3] = [
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
    r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
];
const TASKS: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree";
const DEPROVISIONED: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Deprovisioned";

fn run_values(e: &Engine, prefix: &str) -> Vec<String> {
    e.value_names(RUN).into_iter().filter(|n| n.to_lowercase().starts_with(prefix)).collect()
}

fn tasks(e: &Engine, prefix: &str) -> Vec<String> {
    e.subkeys(TASKS).into_iter().filter(|n| n.to_lowercase().starts_with(prefix)).collect()
}

fn uninstall_keys(e: &Engine, name: &str) -> Vec<String> {
    UNINSTALL.iter().map(|k| format!(r"{k}\{name}")).filter(|k| e.key_exists(k)).collect()
}

fn shown(paths: &[PathBuf], label: &str) -> Vec<String> {
    paths.iter().filter(|p| p.exists()).map(|p| format!("{label}: {}", p.display())).collect()
}

// ----- OneDrive -----

const ONEDRIVE_PACKAGE: &[&str] = &["Microsoft.OneDriveSync"];
const ONEDRIVE_SERVICES: [&str; 2] = ["OneDrive Updater Service", "FileSyncHelper"];
const ONEDRIVE_CLSID: &str = "{018D5C66-4533-4307-9B53-224DE2ED1FE6}";
const ENVIRONMENT: &str = r"HKCU\Environment";
const NAMESPACES: [&str; 2] =
    [r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace", r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace"];

fn onedrive_programs(p: &Places) -> [PathBuf; 3] {
    [p.local.join(r"Microsoft\OneDrive\OneDrive.exe"), p.programs.join(r"Microsoft OneDrive\OneDrive.exe"), p.programs86.join(r"Microsoft OneDrive\OneDrive.exe")]
}

/// Установщик, который лежит в самой Windows: из него OneDrive ставится новым пользователям.
fn onedrive_installers(p: &Places) -> [PathBuf; 2] {
    [p.windows.join(r"System32\OneDriveSetup.exe"), p.windows.join(r"SysWOW64\OneDriveSetup.exe")]
}

fn onedrive_folders(p: &Places) -> [PathBuf; 5] {
    [
        p.local.join(r"Microsoft\OneDrive"),
        p.common.join("Microsoft OneDrive"),
        p.programs.join("Microsoft OneDrive"),
        p.programs86.join("Microsoft OneDrive"),
        p.drive.join("OneDriveTemp"),
    ]
}

/// Значки OneDrive в области навигации Проводника: у каждой учётной записи свой.
fn onedrive_namespaces(e: &Engine) -> Vec<String> {
    let list = NAMESPACES.iter().flat_map(|root| e.subkeys(root).into_iter().map(move |k| format!(r"{root}\{k}")));
    list.filter(|k| k.ends_with(ONEDRIVE_CLSID) || e.reg_str(k, "(Default)").is_some_and(|v| v.contains("OneDrive"))).collect()
}

/// Папки пользователя, которые OneDrive перенёс к себе: «Рабочий стол», «Документы», «Изображения».
fn onedrive_redirected(e: &Engine) -> Vec<String> {
    const FOLDERS: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";
    let names = [("Desktop", "Рабочий стол"), ("Personal", "Документы"), ("My Pictures", "Изображения"), ("My Music", "Музыка"), ("My Video", "Видео")];
    names.iter().filter(|(n, _)| e.reg_str(FOLDERS, n).is_some_and(|v| v.contains(r"\OneDrive"))).map(|(_, l)| (*l).to_string()).collect()
}

/// Установлен ли OneDrive и где он найден.
fn onedrive(e: &Engine, p: &Places, raw: &Raw) -> (bool, Vec<String>) {
    let programs = onedrive_programs(p);
    let installed = programs.iter().any(|x| x.is_file());
    let mut t = shown(&programs, "программа");
    t.extend(shown(&onedrive_installers(p), "установщик Windows"));
    // Папка с самой программой уже показана
    let folders: Vec<PathBuf> = onedrive_folders(p).into_iter().filter(|d| !d.join("OneDrive.exe").is_file()).collect();
    t.extend(shown(&folders, "папка"));
    t.extend(shown(&p.links("OneDrive"), "ярлык"));
    t.extend(run_values(e, "onedrive").iter().map(|n| format!("автозапуск: {n}")));
    t.extend(tasks(e, "onedrive").iter().map(|n| format!("задача: {n}")));
    t.extend(ONEDRIVE_SERVICES.iter().filter(|n| e.service(n).is_some()).map(|n| format!("служба: {n}")));
    if !uninstall_keys(e, "OneDriveSetup.exe").is_empty() {
        t.push("запись в списке программ".into());
    }
    if !onedrive_namespaces(e).is_empty() {
        t.push("значок в Проводнике".into());
    }
    if e.value_names(ENVIRONMENT).iter().any(|n| n.starts_with("OneDrive")) {
        t.push("переменная среды OneDrive".into());
    }
    let (_, mut packages) = store(raw, ONEDRIVE_PACKAGE, p);
    t.append(&mut packages);
    (installed, t)
}

fn remove_onedrive(e: &mut Engine, p: &Places) -> Res {
    let moved = onedrive_redirected(e);
    if !moved.is_empty() {
        return Err(format!(
            "папки {} хранятся в OneDrive. Сначала отключите их резервное копирование в настройках OneDrive: иначе файлы, которые лежат только в облаке, станут недоступны",
            moved.iter().map(|n| format!("«{n}»")).collect::<Vec<_>>().join(", ")
        ));
    }
    e.kill(&["OneDrive.exe", "OneDriveSetup.exe", "FileCoAuth.exe", "OneDriveStandaloneUpdater.exe", "FileSyncHelper.exe"])?;
    // Штатный деинсталлятор нужен, только пока установлена сама программа
    let programs = onedrive_programs(p);
    for (i, exe) in programs.iter().enumerate().filter(|(_, x)| x.is_file()) {
        let Some(setup) = newest_setup(exe).or_else(|| onedrive_installers(p).into_iter().find(|s| s.is_file())) else { continue };
        e.run_program(&setup, if i == 0 { &["/uninstall"] } else { &["/uninstall", "/allusers"] })?;
    }
    for name in ONEDRIVE_SERVICES {
        if e.service(name).is_some() {
            e.stop_service(name)?;
            e.exec("sc", &["delete", name])?;
        }
    }
    for t in tasks(e, "onedrive") {
        e.exec("schtasks", &["/delete", "/tn", &format!(r"\{t}"), "/f"])?;
    }
    for x in onedrive_folders(p).iter().chain(&p.links("OneDrive")) {
        if let Err(why) = e.remove_path(x) {
            e.log(Level::Warn, why);
        }
    }
    for x in onedrive_installers(p) {
        e.remove_system_file(&x)?;
    }
    for n in run_values(e, "onedrive") {
        e.delete_reg(RUN, &n)?;
    }
    for k in uninstall_keys(e, "OneDriveSetup.exe").into_iter().chain(onedrive_namespaces(e)) {
        e.delete_key(&k)?;
    }
    for root in [r"HKCU\Software\Classes", r"HKLM\SOFTWARE\Classes"] {
        for sub in ["CLSID", r"WOW6432Node\CLSID"] {
            e.delete_key(&format!(r"{root}\{sub}\{ONEDRIVE_CLSID}"))?;
        }
    }
    // Значки состояния файлов: Windows использует только первые пятнадцать
    let overlays = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellIconOverlayIdentifiers";
    for k in e.subkeys(overlays).into_iter().filter(|k| k.trim_start().starts_with("OneDrive")) {
        e.delete_key(&format!(r"{overlays}\{k}"))?;
    }
    for n in e.value_names(ENVIRONMENT).into_iter().filter(|n| n.starts_with("OneDrive")) {
        e.delete_reg(ENVIRONMENT, &n)?;
    }
    // Настройки программы. Раздел WOW6432Node остаётся: там отметка деинсталлятора «удалено пользователем»
    for k in [r"HKCU\Software\Microsoft\OneDrive", r"HKLM\SOFTWARE\Microsoft\OneDrive"] {
        e.delete_key(k)?;
    }
    new_users_without_onedrive(e, p)?;
    e.set_reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\OneDrive", "DisableFileSyncNGSC", 1)?;
    // Файлы пользователя остаются, пустая папка — нет
    let files = p.profile.join("OneDrive");
    if let Ok(mut list) = std::fs::read_dir(&files) {
        if list.all(|f| f.is_ok_and(|f| f.file_name().eq_ignore_ascii_case("desktop.ini"))) {
            e.remove_path(&files)?;
        } else {
            e.log(Level::Info, format!("Папка с вашими файлами сохранена: {}", files.display()));
        }
    }
    Ok(())
}

/// Установщик той версии, что стоит сейчас: он лежит в папке с номером версии.
fn newest_setup(program: &Path) -> Option<PathBuf> {
    let dir = program.parent()?;
    let mut list: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|d| d.path().join("OneDriveSetup.exe")).filter(|p| p.is_file()).collect();
    list.sort();
    list.pop().or_else(|| Some(dir.join("OneDriveSetup.exe")).filter(|p| p.is_file()))
}

/// Windows ставит OneDrive каждой новой учётной записи по команде из профиля «Default».
fn new_users_without_onedrive(e: &mut Engine, p: &Places) -> Res {
    const HIVE: &str = r"HKU\KazumaOptimizerDefault";
    let file = p.profile.parent().map(|d| d.join(r"Default\NTUSER.DAT")).filter(|f| f.is_file());
    let Some(file) = file else { return Ok(()) };
    if !e.exec("reg", &["load", HIVE, &file.display().to_string()])?.ok() {
        e.log(Level::Warn, "Профиль новых пользователей не открылся: команда установки OneDrive в нём осталась");
        return Ok(());
    }
    let cleaned = ["OneDrive", "OneDriveSetup"].iter().try_for_each(|n| e.delete_reg(&format!(r"{HIVE}\Software\Microsoft\Windows\CurrentVersion\Run"), n));
    e.exec("reg", &["unload", HIVE])?;
    cleaned
}

// ----- Microsoft Edge -----

const EDGE_PACKAGE: &[&str] = &["Microsoft.MicrosoftEdge.Stable", "Microsoft.MicrosoftEdge"];

fn edge_folders(p: &Places) -> [PathBuf; 2] {
    [p.programs86.join(r"Microsoft\Edge"), p.programs.join(r"Microsoft\Edge")]
}

fn edge(e: &Engine, p: &Places, raw: &Raw) -> (bool, Vec<String>) {
    let programs = edge_folders(p).map(|d| d.join(r"Application\msedge.exe"));
    let installed = programs.iter().any(|x| x.is_file());
    let mut t = shown(&programs, "программа");
    let folders: Vec<PathBuf> = edge_folders(p).into_iter().filter(|d| !d.join(r"Application\msedge.exe").is_file()).collect();
    t.extend(shown(&folders, "папка"));
    t.extend(shown(&p.links("Microsoft Edge"), "ярлык"));
    t.extend(run_values(e, "microsoftedgeautolaunch").iter().map(|_| "автозапуск Edge".to_string()).take(1));
    if !uninstall_keys(e, "Microsoft Edge").is_empty() {
        t.push("запись в списке программ".into());
    }
    let (_, mut packages) = store(raw, EDGE_PACKAGE, p);
    t.append(&mut packages);
    (installed, t)
}

/// Удаление штатным деинсталлятором. Он соглашается только в регионе ЕЭЗ и «из системного процесса»,
/// поэтому на время удаления ставится регион Ирландии и копия cmd.exe с именем dllhost.exe. WebView2 остаётся.
fn remove_edge(e: &mut Engine, p: &Places) -> Res {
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
        let temp = if p.windows.join("SystemTemp").is_dir() { p.windows.join("SystemTemp") } else { std::env::temp_dir() };
        let fake = temp.join("dllhost.exe");
        let stub_dir = p.windows.join(r"SystemApps\Microsoft.MicrosoftEdge_8wekyb3d8bbwe");
        let created = !stub_dir.exists();
        let run = (|| -> Res {
            e.copy_file(&p.windows.join(r"System32\cmd.exe"), &fake)?;
            e.create_dir(&stub_dir)?;
            e.write_file_bytes(&stub_dir.join("MicrosoftEdge.exe"), b"")?;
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
    // Что осталось после деинсталлятора. Папки EdgeWebView, EdgeCore и EdgeUpdate нужны WebView2
    e.kill(&["msedge.exe"])?;
    for x in edge_folders(p).iter().chain(&p.links("Microsoft Edge")) {
        e.remove_path(x)?;
    }
    for k in uninstall_keys(e, "Microsoft Edge") {
        e.delete_key(&k)?;
    }
    for n in run_values(e, "microsoftedgeautolaunch") {
        e.delete_reg(RUN, &n)?;
    }
    Ok(())
}

fn webview_version(e: &Engine) -> Option<String> {
    const CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    [r"HKLM\SOFTWARE\WOW6432Node", r"HKLM\SOFTWARE", r"HKCU\Software"].iter().find_map(|r| e.reg_str(&format!(r"{r}\{CLIENT}"), "pv")).filter(|v| v != "0.0.0.0")
}

// ----- Проверка -----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Installed,
    /// Самого приложения нет, но что-то осталось или подготовлено для новых пользователей.
    Partial,
    Removed,
}

/// Приложение на странице.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Ключ из списка, у прочих приложений — имя пакета.
    pub id: String,
    pub name: String,
    pub what: String,
    pub group: Group,
    pub presence: Presence,
    /// Где именно найдено.
    pub traces: Vec<String>,
    /// Программа удаляла его раньше, а Windows вернула.
    pub returned: bool,
    /// Почему не удаляется. Пусто — удалить можно.
    pub keep: String,
}

impl Found {
    /// Есть что удалять.
    pub fn removable(&self) -> bool {
        self.presence != Presence::Removed && self.keep.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scan {
    pub apps: Vec<Found>,
    /// Пакеты самой Windows, которые она не даёт удалить.
    pub system: Vec<String>,
    /// Проверены и другие учётные записи: нужны права администратора.
    pub all_users: bool,
    /// Дополнительные компоненты Windows проверены: нужны права администратора.
    pub components: bool,
}

impl Scan {
    pub fn count(&self, p: Presence) -> usize {
        self.apps.iter().filter(|a| a.presence == p).count()
    }

    /// Приложения, которые вернула Windows.
    pub fn returned(&self) -> Vec<&Found> {
        self.apps.iter().filter(|a| a.returned).collect()
    }
}

/// Пакеты Microsoft Store: установлен ли у вас и что ещё найдено.
fn store(raw: &Raw, names: &[&str], p: &Places) -> (bool, Vec<String>) {
    let found: Vec<&Package> = raw.packages.iter().filter(|x| any(&x.name, names)).collect();
    let mine: Vec<&&Package> = found.iter().filter(|x| x.mine).collect();
    let mut t = vec![];
    for x in &mine {
        t.push(if mine.len() > 1 { format!("{} {}", x.name, x.version()) } else { format!("версия {}", x.version()) });
    }
    let others: u32 = found.iter().map(|x| x.users).max().unwrap_or(0);
    if others > 0 {
        t.push(format!("у других пользователей: {others}"));
    }
    if found.iter().any(|x| !x.mine && x.users == 0) && mine.is_empty() {
        t.push("файлы пакета на диске".into());
    }
    if raw.provisioned.iter().any(|n| any(n, names)) {
        t.push("подготовлено для новых пользователей".into());
    }
    if mine.is_empty() {
        t.extend(data_folders(p, names).iter().map(|d| format!("папка данных: {}", d.display())));
    }
    (!mine.is_empty(), t)
}

/// Папки данных пакетов в профиле: «Имя_издатель».
fn data_folders(p: &Places, names: &[&str]) -> Vec<PathBuf> {
    let Ok(list) = std::fs::read_dir(p.local.join("Packages")) else { return vec![] };
    let is_ours = |d: &std::fs::DirEntry| d.file_name().to_str().and_then(|n| n.rsplit_once('_')).is_some_and(|(n, _)| any(n, names));
    list.flatten().filter(is_ours).map(|d| d.path()).collect()
}

fn capability_name(full: &str) -> &str {
    full.split('~').next().unwrap_or(full)
}

/// «Hello.Face» находит и «Hello.Face.20134», а «Microsoft.Windows.Notepad» — и вариант «.System».
fn is_capability(full: &str, name: &str) -> bool {
    let n = capability_name(full);
    n.eq_ignore_ascii_case(name) || n.len() > name.len() && n[..name.len()].eq_ignore_ascii_case(name) && n.as_bytes()[name.len()] == b'.'
}

const CAPABILITY_INDEX: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\CapabilityIndex";

/// Пакет компонента помечен в манифесте постоянным (`permanence="permanent"`): Windows отказывает в удалении
/// (0x800F0825). Так помечен агент Defender for Endpoint в сборках 26100.
fn permanent(e: &Engine, p: &Places, name: &str) -> bool {
    let manifests = p.windows.join("servicing").join("Packages");
    let marked = |package: &str| {
        let Ok(bytes) = std::fs::read(manifests.join(format!("{package}.mum"))) else { return false };
        let ascii = br#"permanence="permanent""#;
        let wide: Vec<u8> = ascii.iter().flat_map(|b| [*b, 0]).collect();
        bytes.windows(ascii.len()).any(|w| w == ascii) || bytes.windows(wide.len()).any(|w| w == wide.as_slice())
    };
    e.subkeys(CAPABILITY_INDEX).iter().filter(|k| is_capability(k, name)).flat_map(|k| e.value_names(&format!(r"{CAPABILITY_INDEX}\{k}"))).any(|x| marked(&x))
}

fn msi_keys(e: &Engine, names: &[&str]) -> Vec<String> {
    let keys = UNINSTALL.iter().flat_map(|root| e.subkeys(root).into_iter().map(move |k| (root, k)));
    keys.filter(|(root, k)| k.starts_with('{') && e.reg_str(&format!(r"{root}\{k}"), "DisplayName").is_some_and(|d| names.iter().any(|n| d.eq_ignore_ascii_case(n))))
        .map(|(_, k)| k)
        .collect()
}

/// Что известно о приложении. `None` — сведения о компонентах Windows не запрашивались.
fn look(e: &Engine, raw: &Raw, p: &Places, source: Source) -> Option<(bool, Vec<String>)> {
    Some(match source {
        Source::Store(names) => store(raw, names, p),
        Source::OneDrive => onedrive(e, p, raw),
        Source::Edge => edge(e, p, raw),
        Source::WebView => webview_version(e).map_or((false, vec![]), |v| (true, vec![format!("версия {v}")])),
        Source::Msi(names) => (!msi_keys(e, names).is_empty(), vec![]),
        Source::Capability(name) => {
            raw.components.as_ref()?;
            let c = raw.component(|n| is_capability(n, name));
            component(c)
        }
        Source::Feature(name) => {
            raw.components.as_ref()?;
            component(raw.component(|n| n.eq_ignore_ascii_case(name)))
        }
    })
}

fn component(c: Option<Named>) -> (bool, Vec<String>) {
    match c.as_ref().map(|c| c.state.as_str()) {
        Some("Installed" | "Enabled") => (true, vec![]),
        // Удаление уже выполнено и закончится при перезагрузке
        None | Some("UninstallPending" | "DisablePending") => (false, vec![]),
        Some(_) => (false, vec!["установка закончится после перезагрузки".into()]),
    }
}

fn removed_before(e: &Engine) -> BTreeMap<String, String> {
    let list = e.flag(REMOVED).and_then(Value::as_object);
    list.into_iter().flatten().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect()
}

fn presence(installed: bool, traces: &[String]) -> Presence {
    match () {
        () if installed => Presence::Installed,
        () if !traces.is_empty() => Presence::Partial,
        () => Presence::Removed,
    }
}

fn classify(e: &Engine, s: &Sys, raw: &Raw) -> Scan {
    let p = Places::of(e);
    let removed = removed_before(e);
    let mut apps = vec![];
    for a in APPS {
        let Some((installed, traces)) = look(e, raw, &p, a.source) else { continue };
        let presence = presence(installed, &traces);
        let before = removed.contains_key(a.id);
        let keep = match a.source {
            Source::Capability(name) if installed && a.keep.is_empty() && permanent(e, &p, name) => "в этой сборке Windows пакет компонента постоянный".into(),
            _ => a.keep.into(),
        };
        // Приложения не из этой версии Windows показываются, только если найдены или удалены программой
        if presence == Presence::Removed && !(a.builds.0..a.builds.1).contains(&s.build) && !before {
            continue;
        }
        apps.push(Found {
            id: a.id.into(),
            name: a.name.into(),
            what: a.what.into(),
            group: a.group,
            presence,
            traces,
            returned: before && presence != Presence::Removed,
            keep,
        });
    }
    let known = |name: &str| {
        any(name, ONEDRIVE_PACKAGE) || any(name, EDGE_PACKAGE) || APPS.iter().any(|a| matches!(a.source, Source::Store(names) if any(name, names)))
    };
    let mut system = vec![];
    for x in raw.packages.iter().filter(|x| !known(&x.name)) {
        if x.fixed || x.kind == "System" {
            system.push(x.name.clone());
        } else if x.kind != "Developer" && apps.iter().all(|a| a.id != x.name) {
            // Пакеты разработчика — части обычных программ: они удаляются вместе с программой
            let (installed, traces) = store(raw, &[&x.name], &p);
            let driver = any(&x.name, DRIVER_APPS);
            apps.push(Found {
                id: x.name.clone(),
                name: x.name.clone(),
                what: "Установлено из Microsoft Store".into(),
                group: Group::Other,
                presence: presence(installed, &traces),
                traces,
                returned: removed.contains_key(&x.name),
                keep: if driver { "приложение драйвера или языковой пакет".into() } else { String::new() },
            });
        }
    }
    system.sort();
    system.dedup();
    Scan { apps, system, all_users: raw.all_users, components: raw.components.is_some() }
}

/// Полная проверка, несколько секунд. `None` — PowerShell не ответил.
pub fn scan(e: &Engine, s: &Sys) -> Option<Scan> {
    read(e, true).map(|raw| classify(e, s, &raw))
}

/// Быстрая проверка при запуске: вернула ли Windows то, что удаляла программа. Без дополнительных компонентов.
pub fn returned(e: &Engine, s: &Sys) -> Vec<(String, String)> {
    if removed_before(e).is_empty() {
        return vec![];
    }
    let Some(raw) = read(e, false) else { return vec![] };
    classify(e, s, &raw).returned().into_iter().map(|a| (a.id.clone(), a.name.clone())).collect()
}

/// Человек решил оставить приложения: программа больше не считает их вернувшимися.
pub fn keep(e: &mut Engine, ids: &[String]) -> Res {
    let left: serde_json::Map<String, Value> = removed_before(e).into_iter().filter(|(k, _)| !ids.contains(k)).map(|(k, v)| (k, v.into())).collect();
    e.set_flag(REMOVED, (!left.is_empty()).then_some(Value::Object(left)))
}

// ----- Удаление -----

/// Итог удаления: что исчезло и что осталось, по повторной проверке.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub removed: Vec<String>,
    /// Название и причина.
    pub errors: Vec<(String, String)>,
    pub scan: Option<Scan>,
}

fn remove_packages(e: &mut Engine, raw: &Raw, names: &[String]) -> Res {
    if names.is_empty() {
        return Ok(());
    }
    // Сначала копия для новых пользователей, затем пакет у всех учётных записей
    let script = format!(
        "foreach ($n in @({})) {{ \
         Get-AppxProvisionedPackage -Online | Where-Object {{ $_.DisplayName -eq $n }} | ForEach-Object {{ $p = $_.PackageName; \
         try {{ Remove-AppxProvisionedPackage -Online -AllUsers -PackageName $p -ErrorAction Stop | Out-Null }} \
         catch {{ Remove-AppxProvisionedPackage -Online -PackageName $p -ErrorAction SilentlyContinue | Out-Null }} }}; \
         Get-AppxPackage -AllUsers -Name $n | ForEach-Object {{ $f = $_.PackageFullName; \
         try {{ Remove-AppxPackage -Package $f -AllUsers -ErrorAction Stop }} \
         catch {{ try {{ Remove-AppxPackage -Package $f -ErrorAction Stop }} catch {{ \"$n`: $($_.Exception.Message)\" }} }} }} }}",
        crate::catalog::ps_quote(names)
    );
    let out = e.powershell(&format!("Удаление приложений: {}", names.join(", ")), &script)?;
    for l in out.text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        e.log(Level::Warn, l);
    }
    let p = Places::of(e);
    for x in raw.packages.iter().filter(|x| names.contains(&x.name)) {
        // Отметка Windows «снято с подготовки»: обновление функций не вернёт приложение
        if !x.family.is_empty() {
            e.create_key(&format!(r"{DEPROVISIONED}\{}", x.family))?;
        }
    }
    let patterns: Vec<&str> = names.iter().map(String::as_str).collect();
    for d in data_folders(&p, &patterns) {
        if let Err(why) = e.remove_path(&d) {
            e.log(Level::Warn, why);
        }
    }
    Ok(())
}

/// Имена пакетов, которые есть в системе и относятся к этим образцам.
fn package_names(raw: &Raw, p: &Places, patterns: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = raw.packages.iter().map(|x| x.name.clone()).chain(raw.provisioned.iter().cloned()).filter(|n| any(n, patterns)).collect();
    // От пакета могла остаться только папка данных
    out.extend(data_folders(p, patterns).iter().filter_map(|d| Some(d.file_name()?.to_str()?.rsplit_once('_')?.0.to_string())));
    out.sort();
    out.dedup();
    out
}

/// Удаляет отмеченные приложения и проверяет результат. `step` — что выполняется сейчас.
pub fn remove(e: &mut Engine, s: &Sys, ids: &[String], step: &dyn Fn(&str)) -> Outcome {
    step("Проверка приложений");
    let Some(raw) = read(e, true).or_else(|| (e.mode() == Mode::Test).then(Raw::default)) else {
        return Outcome { errors: vec![("Удаление приложений".into(), "Windows не вернула список приложений".into())], ..Outcome::default() };
    };
    remove_found(e, s, &raw, ids, step)
}

fn remove_found(e: &mut Engine, s: &Sys, raw: &Raw, ids: &[String], step: &dyn Fn(&str)) -> Outcome {
    let p = Places::of(e);
    let before = classify(e, s, raw);
    let chosen: Vec<&Found> = before.apps.iter().filter(|a| ids.contains(&a.id) && a.removable()).collect();
    let mut failed: BTreeMap<String, String> = BTreeMap::new();

    let mut packages: Vec<String> = vec![];
    for a in &chosen {
        match APPS.iter().find(|x| x.id == a.id).map(|x| x.source) {
            Some(Source::Store(names)) => packages.extend(package_names(raw, &p, names)),
            Some(Source::OneDrive) => packages.extend(package_names(raw, &p, ONEDRIVE_PACKAGE)),
            Some(Source::Edge) => packages.extend(package_names(raw, &p, EDGE_PACKAGE)),
            None => packages.push(a.id.clone()),
            _ => {}
        }
    }
    if !packages.is_empty() {
        step(&format!("Удаление приложений Microsoft Store: {}", packages.len()));
        if let Err(why) = remove_packages(e, raw, &packages) {
            e.log(Level::Warn, why);
        }
    }
    for a in &chosen {
        let Some(source) = APPS.iter().find(|x| x.id == a.id).map(|x| x.source) else { continue };
        let result = match source {
            Source::OneDrive => {
                step("Удаление OneDrive");
                remove_onedrive(e, &p)
            }
            Source::Edge => {
                step("Удаление Microsoft Edge");
                remove_edge(e, &p)
            }
            Source::Msi(names) => msi_keys(e, names).iter().try_for_each(|k| {
                step(&format!("Удаление: {}", a.name));
                e.exec_ok("msiexec", &["/x", k, "/qn", "/norestart"]).map(drop)
            }),
            Source::Capability(name) => {
                step(&format!("Удаление компонента: {}", a.name));
                let full = raw.component(|n| is_capability(n, name)).map(|c| c.name).unwrap_or_default();
                component_result(e.powershell(&format!("Удаление компонента {name}"), &format!("Remove-WindowsCapability -Online -Name '{full}' -ErrorAction Stop | Out-Null")))
            }
            Source::Feature(name) => {
                step(&format!("Удаление компонента: {}", a.name));
                component_result(e.powershell(&format!("Отключение компонента {name}"), &format!("Disable-WindowsOptionalFeature -Online -FeatureName '{name}' -NoRestart -ErrorAction Stop | Out-Null")))
            }
            Source::Store(_) | Source::WebView => Ok(()),
        };
        if let Err(why) = result {
            e.log(Level::Warn, format!("{}: {why}", a.name));
            failed.insert(a.id.clone(), why);
        }
    }

    // Итог — по повторной проверке, а не по отсутствию ошибок
    step("Проверка результата");
    let after = match e.mode() {
        Mode::Test => Some(classify(e, s, &Raw { packages: raw.packages.iter().filter(|x| !packages.contains(&x.name)).cloned().collect(), provisioned: raw.provisioned.iter().filter(|n| !packages.contains(n)).cloned().collect(), ..raw.clone() })),
        _ => scan(e, s),
    };
    let mut out = Outcome::default();
    let Some(after) = after else {
        out.errors = chosen.iter().map(|a| (a.name.clone(), failed.get(&a.id).cloned().unwrap_or_else(|| "результат не проверен: Windows не вернула список приложений".into()))).collect();
        return out;
    };
    let mut flags = removed_before(e);
    for a in &chosen {
        let left = after.apps.iter().find(|x| x.id == a.id).filter(|x| x.presence != Presence::Removed);
        match left {
            None => {
                flags.insert(a.id.clone(), crate::engine::system::local_time());
                out.removed.push(a.name.clone());
            }
            Some(x) => {
                let why = failed.remove(&a.id).unwrap_or_else(|| match x.presence {
                    Presence::Partial => format!("осталось — {}", x.traces.join("; ")),
                    _ => "Windows не дала удалить приложение".into(),
                });
                out.errors.push((a.name.clone(), why));
            }
        }
    }
    if !out.removed.is_empty() {
        let map: serde_json::Map<String, Value> = flags.into_iter().map(|(k, v)| (k, json!(v))).collect();
        if let Err(why) = e.set_flag(REMOVED, Some(Value::Object(map))) {
            e.log(Level::Warn, why);
        }
        e.log(Level::Ok, format!("Удалено: {}", out.removed.join(", ")));
    }
    for (name, why) in &out.errors {
        e.log(Level::Error, format!("{name}: {why}"));
    }
    out.scan = Some(scan_after(after, &out.removed));
    out
}

/// Только что удалённое не может быть «вернувшимся».
fn scan_after(mut scan: Scan, removed: &[String]) -> Scan {
    let gone: HashSet<&String> = removed.iter().collect();
    for a in &mut scan.apps {
        a.returned &= !gone.contains(&a.name);
    }
    scan
}

fn component_result(r: Res<crate::engine::Output>) -> Res {
    let out = r?;
    if out.ok() {
        return Ok(());
    }
    let why = out.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("без пояснений");
    Err(format!("{why} (код {})", out.code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    fn raw(text: &str) -> Raw {
        parse(text).expect("ответ PowerShell")
    }

    fn state(scan: &Scan, id: &str) -> Presence {
        scan.apps.iter().find(|a| a.id == id).unwrap_or_else(|| panic!("нет {id}")).presence
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }

    const SAMPLE: &str = r#"{"AllUsers":true,"Packages":[
        {"Name":"Microsoft.WindowsCalculator","Full":"Microsoft.WindowsCalculator_11.2409.0.0_x64__8wekyb3d8bbwe","Family":"Microsoft.WindowsCalculator_8wekyb3d8bbwe","Kind":"Store","Fixed":false,"Mine":true,"Users":1},
        {"Name":"Microsoft.ZuneMusic","Full":"Microsoft.ZuneMusic_11.0.0.0_x64__8wekyb3d8bbwe","Family":"Microsoft.ZuneMusic_8wekyb3d8bbwe","Kind":"Store","Fixed":false,"Mine":false,"Users":2},
        {"Name":"Microsoft.WindowsStore","Full":"Microsoft.WindowsStore_22409.0.0.0_x64__8wekyb3d8bbwe","Family":"Microsoft.WindowsStore_8wekyb3d8bbwe","Kind":"Store","Fixed":false,"Mine":true,"Users":0},
        {"Name":"NVIDIACorp.NVIDIAControlPanel","Full":"NVIDIACorp.NVIDIAControlPanel_8.1.0.0_x64__56jybvy8sckqj","Family":"NVIDIACorp.NVIDIAControlPanel_56jybvy8sckqj","Kind":"Store","Fixed":false,"Mine":true,"Users":0},
        {"Name":"Vendor.Game","Full":"Vendor.Game_1.0.0.0_x64__abc","Family":"Vendor.Game_abc","Kind":"Store","Fixed":false,"Mine":true,"Users":0},
        {"Name":"Editor.Shell","Full":"Editor.Shell_1.0.0.0_x64__abc","Family":"Editor.Shell_abc","Kind":"Developer","Fixed":false,"Mine":true,"Users":0},
        {"Name":"Microsoft.Windows.ShellExperienceHost","Full":"x_1_neutral__cw5n1h2txyewy","Family":"x","Kind":"System","Fixed":true,"Mine":true,"Users":0}],
        "Provisioned":["Microsoft.BingWeather","Microsoft.WindowsCalculator"],
        "Components":[{"Name":"App.StepsRecorder~~~~0.0.1.0","State":"Installed"},{"Name":"Hello.Face.20134~~~~0.0.1.0","State":"Installed"},{"Name":"OpenSSH.Client~~~~0.0.1.0","State":"UninstallPending"},{"Name":"WorkFolders-Client","State":"Enabled"}]}"#;

    #[test]
    fn every_default_application_has_a_real_state() {
        let sb = Sandbox::new();
        let s = Sys::sample();
        let scan = classify(&sb.e, &s, &raw(SAMPLE));
        assert_eq!(state(&scan, "calculator"), Presence::Installed);
        assert_eq!(state(&scan, "media-player"), Presence::Partial, "есть у других пользователей");
        assert_eq!(state(&scan, "weather"), Presence::Partial, "подготовлено для новых пользователей");
        assert_eq!(state(&scan, "photos"), Presence::Removed);
        assert_eq!((state(&scan, "steps-recorder"), state(&scan, "hello-face"), state(&scan, "work-folders")), (Presence::Installed, Presence::Installed, Presence::Installed));
        assert_eq!(state(&scan, "openssh"), Presence::Removed, "удаление закончится при перезагрузке");
        // Приложений Windows 10 на Windows 11 нет в списке, пока они не найдены
        assert!(scan.apps.iter().all(|a| a.id != "paint-3d" && a.id != "spotify"));
        // Системные приложения видны, но не удаляются
        let store = scan.apps.iter().find(|a| a.id == "store").unwrap();
        assert!(store.presence == Presence::Installed && !store.removable());
        // Прочие приложения Store — отдельно; пакеты обычных программ не предлагаются
        let other: Vec<&str> = scan.apps.iter().filter(|a| a.group == Group::Other).map(|a| a.id.as_str()).collect();
        assert_eq!(other, ["NVIDIACorp.NVIDIAControlPanel", "Vendor.Game"]);
        assert!(!scan.apps.iter().find(|a| a.id == "NVIDIACorp.NVIDIAControlPanel").unwrap().removable());
        assert_eq!(scan.system, ["Microsoft.Windows.ShellExperienceHost"]);
        assert!(scan.all_users && scan.components);
    }

    /// Без запроса компонентов их состояние неизвестно: они не показываются удалёнными.
    #[test]
    fn unknown_components_are_not_reported_as_removed() {
        let sb = Sandbox::new();
        let scan = classify(&sb.e, &Sys::sample(), &raw(r#"{"AllUsers":true,"Packages":[],"Provisioned":[]}"#));
        assert!(scan.apps.iter().all(|a| a.id != "steps-recorder" && a.id != "work-folders") && !scan.components);
        assert_eq!(state(&scan, "calculator"), Presence::Removed);
    }

    /// Постоянный пакет (так в сборке 26100.9974 помечен агент Defender for Endpoint) Windows не удаляет:
    /// компонент виден, но не отмечается, и удаление его не запускает.
    #[test]
    fn permanent_components_are_shown_but_not_removed() {
        let mut sb = Sandbox::new();
        let s = Sys::sample();
        const PACKAGE: &str = "Microsoft-Windows-SenseClient-FoD-Package~31bf3856ad364e35~amd64~~10.0.26100.1";
        sb.e.set_reg(&format!(r"{CAPABILITY_INDEX}\Microsoft.Windows.Sense.Client"), PACKAGE, "Microsoft.Windows.Sense.Client~~~~").unwrap();
        sb.e.set_reg(&format!(r"{CAPABILITY_INDEX}\App.StepsRecorder"), "Microsoft-Windows-StepsRecorder-Package~31bf3856ad364e35~amd64~~10.0.26100.1", "App.StepsRecorder~~~~").unwrap();
        let manifests = Places::of(&sb.e).windows.join(r"servicing\Packages");
        std::fs::create_dir_all(&manifests).unwrap();
        std::fs::write(manifests.join(format!("{PACKAGE}.mum")), r#"<?xml version="1.0"?><assembly permanence="permanent"><package/></assembly>"#).unwrap();
        std::fs::write(manifests.join("Microsoft-Windows-StepsRecorder-Package~31bf3856ad364e35~amd64~~10.0.26100.1.mum"), "<assembly><package/></assembly>").unwrap();
        let raw = raw(r#"{"AllUsers":true,"Packages":[{"Name":"Microsoft.WindowsCalculator","Full":"c","Family":"c","Kind":"Store","Fixed":false,"Mine":true,"Users":0}],"Provisioned":[],
            "Components":[{"Name":"Microsoft.Windows.Sense.Client~~~~","State":"Installed"},{"Name":"App.StepsRecorder~~~~0.0.1.0","State":"Installed"}]}"#);
        let scan = classify(&sb.e, &s, &raw);
        let sense = scan.apps.iter().find(|a| a.id == "sense").unwrap();
        assert_eq!(sense.presence, Presence::Installed);
        assert!(!sense.removable() && sense.keep.contains("постоянный"));
        assert!(scan.apps.iter().find(|a| a.id == "steps-recorder").unwrap().removable(), "обычный компонент удаляется");
        let out = remove_found(&mut sb.e, &s, &raw, &["sense".into(), "steps-recorder".into()], &|_| {});
        let ps: Vec<&String> = sb.e.calls.iter().filter(|c| c.starts_with("PS Удаление компонента")).collect();
        assert_eq!(ps, ["PS Удаление компонента App.StepsRecorder"]);
        // Песочница отвечает тем же списком компонентов, поэтому средство записи «осталось»; агента в ошибках нет
        assert!(out.errors.iter().all(|(name, _)| !name.contains("Defender")), "{:?}", out.errors);
    }

    /// Windows не отдала ни одного пакета — это отказ: приложения не показываются удалёнными.
    #[test]
    fn empty_answer_is_a_failure() {
        let sb = Sandbox::new();
        assert!(read(&sb.e, true).is_none());
        assert!(scan(&sb.e, &Sys::sample()).is_none());
    }

    /// OneDrive удалён, но Windows оставила свой установщик: это «частично», а после удаления остатков — «удалено».
    #[test]
    fn onedrive_leftovers_are_found_and_removed_completely() {
        let mut sb = Sandbox::new();
        let s = Sys::sample();
        let p = Places::of(&sb.e);
        let empty = raw(r#"{"AllUsers":true,"Packages":[],"Provisioned":[]}"#);
        assert_eq!(state(&classify(&sb.e, &s, &empty), "onedrive"), Presence::Removed);

        touch(&p.windows.join(r"System32\OneDriveSetup.exe"));
        touch(&p.profile.parent().unwrap().join(r"Default\NTUSER.DAT"));
        touch(&p.links("OneDrive")[0]);
        std::fs::create_dir_all(p.profile.join("OneDrive")).unwrap();
        sb.e.set_reg(ENVIRONMENT, "OneDrive", r"C:\Users\x\OneDrive").unwrap();
        sb.e.set_reg(ENVIRONMENT, "Path", "x").unwrap();
        sb.e.set_reg(RUN, "OneDriveSetup", "x").unwrap();
        sb.e.set_reg(&format!(r"{TASKS}\OneDrive Reporting Task-S-1-5-21"), "Id", "x").unwrap();
        sb.e.set_reg(&format!(r"{}\{{11111111-0000-0000-0000-000000000000}}", NAMESPACES[0]), "(Default)", "OneDrive - Personal").unwrap();
        sb.e.set_reg(r"HKLM\SYSTEM\CurrentControlSet\Services\FileSyncHelper", "Start", 3).unwrap();
        let scan = classify(&sb.e, &s, &empty);
        let found = scan.apps.iter().find(|a| a.id == "onedrive").unwrap();
        assert_eq!(found.presence, Presence::Partial);
        for part in ["установщик Windows", "ярлык", "автозапуск", "задача", "служба", "значок в Проводнике", "переменная среды"] {
            assert!(found.traces.iter().any(|t| t.starts_with(part)), "{part}: {:?}", found.traces);
        }

        // Службу и задачу удаляют внешние команды: в песочнице их роль играет сам тест
        sb.e.delete_key(r"HKLM\SYSTEM\CurrentControlSet\Services\FileSyncHelper").unwrap();
        sb.e.delete_key(&format!(r"{TASKS}\OneDrive Reporting Task-S-1-5-21")).unwrap();
        let out = remove_found(&mut sb.e, &s, &empty, &["onedrive".into()], &|_| {});
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(out.removed, ["OneDrive"]);
        assert_eq!(state(out.scan.as_ref().unwrap(), "onedrive"), Presence::Removed);
        assert!(!p.windows.join(r"System32\OneDriveSetup.exe").exists() && !p.profile.join("OneDrive").exists());
        assert_eq!(sb.e.value_names(ENVIRONMENT), ["Path"], "чужие переменные остаются");
        assert!(sb.e.calls.iter().all(|c| !c.contains("/uninstall")), "деинсталлятор без самой программы не нужен: {:?}", sb.e.calls);
        assert!(sb.e.calls.iter().any(|c| c.starts_with("EXEC reg load")) && sb.e.calls.iter().any(|c| c.starts_with("EXEC reg unload")));

        // Обновление Windows вернуло установщик
        touch(&p.windows.join(r"System32\OneDriveSetup.exe"));
        let scan = classify(&sb.e, &s, &empty);
        assert_eq!(scan.returned().iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["OneDrive"]);
        keep(&mut sb.e, &["onedrive".into()]).unwrap();
        assert!(classify(&sb.e, &s, &empty).returned().is_empty());
    }

    /// Файлы пользователя и папки, перенесённые в облако, важнее полного удаления.
    #[test]
    fn onedrive_never_touches_user_files() {
        let mut sb = Sandbox::new();
        let s = Sys::sample();
        let p = Places::of(&sb.e);
        let empty = raw(r#"{"AllUsers":true,"Packages":[],"Provisioned":[]}"#);
        touch(&p.local.join(r"Microsoft\OneDrive\OneDrive.exe"));
        touch(&p.local.join(r"Microsoft\OneDrive\25.1\OneDriveSetup.exe"));
        touch(&p.profile.join(r"OneDrive\Документ.txt"));
        const FOLDERS: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";
        sb.e.set_reg(FOLDERS, "Desktop", r"C:\Users\x\OneDrive\Desktop").unwrap();
        let out = remove_found(&mut sb.e, &s, &empty, &["onedrive".into()], &|_| {});
        assert!(out.removed.is_empty() && out.errors[0].1.contains("«Рабочий стол»"), "{:?}", out.errors);
        assert!(p.local.join(r"Microsoft\OneDrive\OneDrive.exe").is_file(), "до отключения копирования ничего не удаляется");

        sb.e.set_reg(FOLDERS, "Desktop", r"%USERPROFILE%\Desktop").unwrap();
        let out = remove_found(&mut sb.e, &s, &empty, &["onedrive".into()], &|_| {});
        assert_eq!(out.removed, ["OneDrive"], "{:?}", out.errors);
        assert!(sb.e.calls.iter().any(|c| c.contains(r"25.1\OneDriveSetup.exe /uninstall")), "{:?}", sb.e.calls);
        assert!(p.profile.join(r"OneDrive\Документ.txt").is_file());
    }

    #[test]
    fn store_apps_are_removed_for_everyone_and_do_not_come_back() {
        let mut sb = Sandbox::new();
        let s = Sys::sample();
        let ids = ["calculator".to_string(), "weather".into(), "store".into(), "Vendor.Game".into(), "steps-recorder".into()];
        let out = remove_found(&mut sb.e, &s, &raw(SAMPLE), &ids, &|_| {});
        assert_eq!(out.removed, ["Погода", "Калькулятор", "Vendor.Game"]);
        let calls = sb.e.calls.join("\n");
        assert!(calls.contains("Microsoft.WindowsCalculator") && calls.contains("Microsoft.BingWeather"), "{calls}");
        assert!(!calls.contains("Microsoft.WindowsStore"), "магазин не удаляется даже из старой отметки");
        assert!(calls.contains("Удаление компонента App.StepsRecorder"));
        assert!(sb.e.key_exists(&format!(r"{DEPROVISIONED}\Microsoft.WindowsCalculator_8wekyb3d8bbwe")));
        // Компонент в песочнице остался — это ошибка, а не «удалено»
        assert_eq!(out.errors.len(), 1);
        assert!(sb.e.flag(REMOVED).unwrap().get("calculator").is_some() && sb.e.flag(REMOVED).unwrap().get("steps-recorder").is_none());
    }

    #[test]
    fn list_of_applications_is_consistent() {
        let mut ids = HashSet::new();
        for a in APPS {
            assert!(ids.insert(a.id), "повтор: {}", a.id);
            assert!(!a.name.is_empty() && !a.what.is_empty(), "{}", a.id);
            assert_eq!(a.group == Group::System, !a.keep.is_empty(), "{}", a.id);
            assert!(a.builds.0 < a.builds.1 || a.builds == LATER, "{}", a.id);
        }
        // Официальный перечень удаляемых приложений Windows 11 25H2 входит целиком
        for name in [
            "Microsoft.WindowsFeedbackHub", "Microsoft.MicrosoftOfficeHub", "Clipchamp.Clipchamp", "Microsoft.Copilot", "Microsoft.BingNews",
            "Microsoft.Windows.Photos", "Microsoft.MicrosoftSolitaireCollection", "Microsoft.MicrosoftStickyNotes", "MSTeams", "Microsoft.Todos",
            "Microsoft.BingWeather", "Microsoft.OutlookForWindows", "Microsoft.Paint", "MicrosoftCorporationII.QuickAssist", "Microsoft.ScreenSketch",
            "Microsoft.WindowsCalculator", "Microsoft.WindowsCamera", "Microsoft.ZuneMusic", "Microsoft.WindowsNotepad", "Microsoft.WindowsSoundRecorder",
            "Microsoft.WindowsTerminal", "Microsoft.GamingApp", "Microsoft.XboxIdentityProvider", "Microsoft.XboxSpeechToTextOverlay", "Microsoft.Xbox.TCUI",
        ] {
            let found = APPS.iter().any(|a| a.keep.is_empty() && a.builds.1 > 26200 && matches!(a.source, Source::Store(n) if any(name, n)));
            assert!(found, "нет в списке: {name}");
        }
        assert!(is_capability("Hello.Face.20134~~~~0.0.1.0", "Hello.Face") && !is_capability("OpenSSH.Server~~~~0.0.1.0", "OpenSSH.Client"));
        assert!(is_capability("VBSCRIPT~~~~", "VBSCRIPT"));
    }

    /// Только чтение: состояние приложений этого компьютера.
    #[test]
    #[ignore = "читает настоящую систему"]
    fn applications_of_this_computer() {
        let e = Engine::new(Mode::ReadOnly, Engine::default_data_dir()).unwrap();
        let s = Sys::read(&e);
        let started = std::time::Instant::now();
        let scan = scan(&e, &s).expect("PowerShell не ответил");
        println!("за {:?}; все пользователи: {}", started.elapsed(), scan.all_users);
        println!("установлено {}, частично {}, удалено {}", scan.count(Presence::Installed), scan.count(Presence::Partial), scan.count(Presence::Removed));
        for g in Group::ALL {
            let list: Vec<&Found> = scan.apps.iter().filter(|a| a.group == g).collect();
            if !list.is_empty() {
                println!("== {}", g.title());
            }
            for a in list {
                println!("  {:?} {} {} {}", a.presence, a.name, if a.keep.is_empty() { "" } else { "[не удаляется]" }, a.traces.join("; "));
            }
        }
        println!("системных пакетов: {}", scan.system.len());
    }
}
