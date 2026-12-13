//! Раздел «Фон и телеметрия».

use super::util::{disable_services, disable_tasks, enable_tasks, remove_triggers};
use super::*;
use crate::engine::system::StartType;
use serde_json::{Value, json};

const DC: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection";
const AUTOLOGGER: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\WMI\Autologger";
const AI: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsAI";
const AI_USER: &str = r"HKCU\SOFTWARE\Policies\Microsoft\Windows\WindowsAI";
const CDM: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const ADV: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const CC: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\CloudContent";
const WS: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Windows Search";
const NS: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
const MAINT: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\Maintenance";

const TELEMETRY_TASKS: [&str; 18] = [
    r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser",
    r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser Exp",
    r"\Microsoft\Windows\Application Experience\MareBackup",
    r"\Microsoft\Windows\Application Experience\ProgramDataUpdater",
    r"\Microsoft\Windows\Application Experience\PcaPatchDbTask",
    r"\Microsoft\Windows\Application Experience\StartupAppTask",
    r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator",
    r"\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip",
    r"\Microsoft\Windows\Autochk\Proxy",
    r"\Microsoft\Windows\Windows Error Reporting\QueueReporting",
    r"\Microsoft\Windows\Feedback\Siuf\DmClient",
    r"\Microsoft\Windows\Feedback\Siuf\DmClientOnScenarioDownload",
    r"\Microsoft\Windows\Maps\MapsToastTask",
    r"\Microsoft\Windows\Maps\MapsUpdateTask",
    r"\Microsoft\Windows\Device Information\Device",
    r"\Microsoft\Windows\Device Information\Device User",
    r"\Microsoft\Windows\DiskDiagnostic\Microsoft-Windows-DiskDiagnosticDataCollector",
    r"\Microsoft\Windows\PI\Sqm-Tasks",
];

const TELEMETRY_HOSTS: [&str; 6] = [
    "v10.events.data.microsoft.com",
    "v20.events.data.microsoft.com",
    "self.events.data.microsoft.com",
    "settings-win.data.microsoft.com",
    "watson.telemetry.microsoft.com",
    "telemetry.microsoft.com",
];

const TELEMETRY_SERVICES: [&str; 3] = ["DiagTrack", "dmwappushservice", "WerSvc"];

/// Автологгеры телеметрии и их Start по умолчанию. Имя зависит от версии Windows, пишем только в имеющиеся.
const TELEMETRY_LOGGERS: [(&str, u32); 3] = [("Diagtrack-Listener", 1), ("AutoLogger-Diagtrack-Listener", 1), ("SQMLogger", 0)];

/// Прочие сеансы ETW. Не трогаем EventLog-*, UBPM (триггеры служб и задач) и NtfsLog.
const ETW_LOGGERS: [&str; 8] =
    ["LwtNetLog", "WiFiSession", "WiFiDriverIHVSession", "WdiContextLog", "DiagLog", "Circular Kernel Context Logger", "ReFSLog", "Microsoft-Windows-Rdp-Graphics-RdpIdd-Trace"];

const MAINT_TASKS: [&str; 13] = [
    r"\Microsoft\Windows\Power Efficiency Diagnostics\AnalyzeSystem",
    r"\Microsoft\Windows\Diagnosis\Scheduled",
    r"\Microsoft\Windows\DiskFootprint\Diagnostics",
    r"\Microsoft\Windows\Maintenance\WinSAT",
    r"\Microsoft\Windows\MemoryDiagnostic\ProcessMemoryDiagnosticEvents",
    r"\Microsoft\Windows\MemoryDiagnostic\RunFullMemoryDiagnostic",
    r"\Microsoft\Windows\Location\Notifications",
    r"\Microsoft\Windows\Location\WindowsActionDialog",
    r"\Microsoft\Windows\Shell\FamilySafetyMonitor",
    r"\Microsoft\Windows\Shell\FamilySafetyRefreshTask",
    r"\Microsoft\Windows\WDI\ResolutionHost",
    r"\Microsoft\Windows\NetTrace\GatherNetworkInfo",
    r"\Microsoft\Windows\Speech\SpeechModelDownloadTask",
];

fn telemetry_loggers(e: &Engine, _: &Sys, _: Option<&str>) -> Vec<Entry> {
    TELEMETRY_LOGGERS
        .iter()
        .map(|(n, d)| (format!(r"{AUTOLOGGER}\{n}"), *d))
        .filter(|(k, _)| e.key_exists(k))
        .map(|(k, d)| reg(k, "Start", 0).or(d))
        .collect()
}

/// Только разделы, доступные для записи: часть принадлежит TrustedInstaller, и пункт навсегда остался бы «частично».
fn etw_loggers(e: &Engine, _: &Sys, _: Option<&str>) -> Vec<Entry> {
    ETW_LOGGERS.iter().map(|n| format!(r"{AUTOLOGGER}\{n}")).filter(|k| e.key_writable(k)).map(|k| reg(k, "Start", 0).or(1)).collect()
}

fn copilot_removal(e: &mut Engine) -> Res {
    e.powershell(
        "Удаление приложения Copilot",
        "Get-AppxPackage -AllUsers -Name '*Copilot*' | Remove-AppxPackage -AllUsers -ErrorAction SilentlyContinue; \
         Get-AppxProvisionedPackage -Online | Where-Object { $_.DisplayName -like '*Copilot*' } | Remove-AppxProvisionedPackage -Online | Out-Null",
    )
    .map(drop)
}

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Privacy, id, title);
    vec![
        Tweak {
            impact: Impact::Medium,
            reboot: true,
            summary: "Без сбора данных, отчётов об ошибках и их служб",
            details: "Политики сбора диагностических данных, журнал действий, рекламный ID, сбор рукописного и \
                      голосового ввода; службы DiagTrack, dmwappushservice и WerSvc с их триггерами; автологгеры \
                      телеметрии; 18 задач планировщика (Compatibility Appraiser, CEIP, Feedback); блокировка серверов \
                      телеметрии в hosts. Всё это периодически будит процессор и диск.",
            entries: vec![
                reg(DC, "AllowTelemetry", 0),
                reg(DC, "MaxTelemetryAllowed", 0),
                reg(DC, "DoNotShowFeedbackNotifications", 1),
                reg(DC, "LimitDiagnosticLogCollection", 1),
                reg(DC, "DisableOneSettingsDownloads", 1),
                reg(DC, "AllowDeviceNameInTelemetry", 0),
                reg(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection", "AllowTelemetry", 0),
                reg(r"HKLM\SOFTWARE\Microsoft\Windows\Windows Error Reporting", "Disabled", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Windows Error Reporting", "Disabled", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", "PublishUserActivities", 0),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", "UploadUserActivities", 0),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\AdvertisingInfo", "DisabledByGroupPolicy", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\SQMClient\Windows", "CEIPEnable", 0),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\AppCompat", "AITEnable", 0),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\AppCompat", "DisableInventory", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\AppCompat", "DisablePCA", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\AppCompat", "DisableUAR", 1),
                reg(r"HKCU\Software\Policies\Microsoft\Windows\CloudContent", "DisableTailoredExperiencesWithDiagnosticData", 1),
                reg(CC, "DisableTailoredExperiencesWithDiagnosticData", 1),
                reg(r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Privacy", "TailoredExperiencesWithDiagnosticDataEnabled", 0),
                reg(r"HKCU\SOFTWARE\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", 0),
                unset(r"HKCU\SOFTWARE\Microsoft\Siuf\Rules", "PeriodInNanoSeconds"),
                reg(r"HKCU\Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy", "HasAccepted", 0),
                reg(r"HKCU\Control Panel\International\User Profile", "HttpAcceptLanguageOptOut", 1),
                reg(r"HKCU\Software\Microsoft\InputPersonalization", "RestrictImplicitInkCollection", 1),
                reg(r"HKCU\Software\Microsoft\InputPersonalization", "RestrictImplicitTextCollection", 1),
                reg(r"HKCU\Software\Microsoft\InputPersonalization\TrainedDataStore", "HarvestContacts", 0),
                reg(r"HKCU\Software\Microsoft\Personalization\Settings", "AcceptedPrivacyPolicy", 0),
                reg(r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Search", "DeviceHistoryEnabled", 0),
            ],
            dynamic: Some(telemetry_loggers),
            apply: Some(|e, _, _| {
                disable_services(e, &TELEMETRY_SERVICES, true)?;
                remove_triggers(e, &TELEMETRY_SERVICES)?;
                disable_tasks(e, &TELEMETRY_TASKS);
                e.set_hosts_block("telemetry", &TELEMETRY_HOSTS)?;
                e.exec("ipconfig", &["/flushdns"]).map(drop)
            }),
            revert: Some(|e, _, _| e.remove_hosts_block("telemetry", &TELEMETRY_HOSTS)),
            revert_default: Some(|e, _| {
                e.set_service_start("DiagTrack", StartType::Automatic)?;
                e.set_service_start("dmwappushservice", StartType::Manual)?;
                e.set_service_start("WerSvc", StartType::Manual)?;
                enable_tasks(e, &TELEMETRY_TASKS)?;
                e.remove_hosts_block("telemetry", &TELEMETRY_HOSTS)
            }),
            ..t("priv.telemetry", "Отключить телеметрию и отчёты об ошибках")
        },
        Tweak {
            reboot: true,
            summary: "Меньше событий, которые Windows пишет на пути каждого пакета",
            details: "Кроме телеметрии, Windows при загрузке запускает десяток сеансов трассировки событий (ETW) для \
                      собственной диагностики: сетевой стек, Wi-Fi, инфраструктура диагностики, контекст ядра, ReFS. \
                      Каждое событие стоит процессорного времени, а сетевые сеансы пишут события на пути каждого \
                      пакета. Журналы событий и триггеры служб не трогаются. Перестанут работать отчёты о Wi-Fi \
                      (netsh wlan show wlanreport) и часть средств устранения неполадок.",
            dynamic: Some(etw_loggers),
            status: Some(|e, s| {
                let list = etw_loggers(e, s, None);
                if list.is_empty() { Status::new(State::Unavailable, "нет сеансов") } else { Status::of_entries(e, &list) }
            }),
            note: Some(|e, s| Some(format!("Сеансов, которые можно отключить на этом ПК: {} из {}.", etw_loggers(e, s, None).len(), ETW_LOGGERS.len()))),
            ..t("priv.etw", "Отключить лишние сеансы трассировки")
        },
        Tweak {
            summary: "Проверки дисков и диагностика не запускаются в разминке",
            details: "Автоматическое обслуживание запускается, когда Windows считает компьютер простаивающим, — в том \
                      числе в разминке, если не трогать мышь. Твик выключает обслуживание и пробуждение ради него, 13 \
                      задач диагностики и ежемесячное средство удаления вредоносных программ. TRIM для SSD продолжает \
                      работать. Раз в месяц запускайте «Выполнить отложенные задачи сейчас».",
            entries: vec![
                reg(MAINT, "MaintenanceDisabled", 1),
                reg(MAINT, "WakeUp", 0),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\MRT", "DontOfferThroughWUAU", 1),
            ],
            apply: Some(|e, _, _| {
                disable_tasks(e, &MAINT_TASKS);
                Ok(())
            }),
            revert_default: Some(|e, _| enable_tasks(e, &MAINT_TASKS)),
            ..t("priv.maintenance", "Без автоматического обслуживания")
        },
        Tweak {
            summary: "Адаптер Wi-Fi не сканирует эфир ради определения места",
            details: "Служба геолокации периодически определяет местоположение по окружающим сетям Wi-Fi — для этого \
                      адаптер сканирует эфир, и пинг по Wi-Fi скачет. Твик запрещает определение местоположения и \
                      отключает службу. Перестанут работать «Поиск устройства», погода по текущему месту и \
                      автоматический выбор часового пояса.",
            entries: vec![
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors", "DisableLocation", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors", "DisableWindowsLocationProvider", 1),
            ],
            apply: Some(|e, _, _| disable_services(e, &["lfsvc"], true)),
            revert_default: Some(|e, _| e.set_service_start("lfsvc", StartType::Manual)),
            ..t("priv.location", "Отключить определение местоположения")
        },
        Tweak {
            reboot: true,
            summary: "Без снимков экрана Recall и кнопки Copilot",
            details: "Политики запрета Recall (снимки экрана и их анализ ИИ), Click to Do и Copilot, скрытие кнопки \
                      Copilot, удаление приложения Copilot. В Windows 11 24H2 и новее компонент Recall ещё и \
                      отключается целиком — его можно включить откатом. Приложение Copilot удаляется без возврата \
                      (его можно поставить из Store).",
            entries: vec![
                reg(AI, "AllowRecall", 0),
                reg(AI, "AllowRecallEnablement", 0),
                reg(AI, "DisableAIDataAnalysis", 1),
                reg(AI, "DisableClickToDo", 1),
                reg(AI_USER, "DisableAIDataAnalysis", 1),
                reg(AI_USER, "DisableClickToDo", 1),
                reg(r"HKCU\Software\Policies\Microsoft\Windows\WindowsCopilot", "TurnOffWindowsCopilot", 1),
                reg(r"HKLM\Software\Policies\Microsoft\Windows\WindowsCopilot", "TurnOffWindowsCopilot", 1),
                reg(AI, "RemoveMicrosoftCopilotApp", 1),
                reg(AI_USER, "RemoveMicrosoftCopilotApp", 1),
                reg(ADV, "ShowCopilotButton", 0),
            ],
            apply: Some(|e, s, _| {
                copilot_removal(e)?;
                let enabled = s.probe.as_ref().and_then(|p| p.recall.as_deref()).is_some_and(|r| r == "Enabled");
                if s.build >= 26100 && enabled {
                    e.powershell("Отключение компонента Recall", "Disable-WindowsOptionalFeature -Online -FeatureName Recall -NoRestart -ErrorAction SilentlyContinue | Out-Null")?;
                    e.set_data("RecallFeature", json!("Enabled"));
                }
                Ok(())
            }),
            revert: Some(|e, _, rec| {
                if rec.data.get("RecallFeature").and_then(Value::as_str) == Some("Enabled") {
                    e.powershell("Включение компонента Recall", "Enable-WindowsOptionalFeature -Online -FeatureName Recall -NoRestart -ErrorAction SilentlyContinue | Out-Null")?;
                }
                Ok(())
            }),
            ..t("priv.ai", "Отключить Copilot, Recall и Click to Do")
        },
        Tweak {
            restart_explorer: true,
            summary: "Без рекламы, «советов» и тихой установки игр-приманок",
            details: "Рекламный ID, «советы и предложения», рекомендации в меню «Пуск», динамический поиск, Spotlight \
                      на экране блокировки, тихая установка рекламных приложений и экран «Давайте завершим настройку» \
                      после обновлений. Меньше фоновой загрузки контента и неожиданных установок.",
            entries: vec![
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0),
                reg(CC, "DisableWindowsConsumerFeatures", 1),
                reg(CC, "DisableSoftLanding", 1),
                reg(CC, "DisableConsumerAccountStateContent", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Explorer", "HideRecentlyAddedApps", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Explorer", "HideRecommendedSection", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Explorer", "HideRecommendedPersonalizedSites", 1),
                reg(ADV, "Start_IrisRecommendations", 0),
                reg(ADV, "Start_AccountNotifications", 0),
                reg(ADV, "ShowSyncProviderNotifications", 0),
                reg(WS, "EnableDynamicContentInWSB", 0),
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\SearchSettings", "IsDynamicSearchBoxEnabled", 0),
                reg(CDM, "ContentDeliveryAllowed", 0).or(1),
                reg(CDM, "FeatureManagementEnabled", 0),
                reg(CDM, "OemPreInstalledAppsEnabled", 0).or(1),
                reg(CDM, "PreInstalledAppsEnabled", 0).or(1),
                reg(CDM, "PreInstalledAppsEverEnabled", 0).or(1),
                reg(CDM, "SilentInstalledAppsEnabled", 0).or(1),
                reg(CDM, "SoftLandingEnabled", 0).or(1),
                reg(CDM, "SystemPaneSuggestionsEnabled", 0).or(1),
                reg(CDM, "RotatingLockScreenEnabled", 0).or(1),
                reg(CDM, "RotatingLockScreenOverlayEnabled", 0).or(1),
                reg(CDM, "SubscribedContent-310093Enabled", 0),
                reg(CDM, "SubscribedContent-338387Enabled", 0),
                reg(CDM, "SubscribedContent-338388Enabled", 0),
                reg(CDM, "SubscribedContent-338389Enabled", 0),
                reg(CDM, "SubscribedContent-338393Enabled", 0),
                reg(CDM, "SubscribedContent-353694Enabled", 0),
                reg(CDM, "SubscribedContent-353696Enabled", 0),
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement", "ScoobeSystemSettingEnabled", 0),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Windows Chat", "ChatIcon", 3),
            ],
            ..t("priv.ads", "Отключить рекламу и рекомендации")
        },
        Tweak {
            restart_explorer: true,
            summary: "Поиск ищет только на компьютере и работает быстрее",
            details: "Каждая буква в поиске меню «Пуск» уходит запросом в Bing, а SearchHost держит в фоне веб-движок. \
                      Твик оставляет только локальный поиск: приложения, файлы, параметры. Результатов из интернета и \
                      подсказок Bing в «Пуске» больше не будет.",
            entries: vec![
                reg(r"HKCU\Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1),
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Search", "BingSearchEnabled", 0),
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Search", "CortanaConsent", 0),
                reg(WS, "ConnectedSearchUseWeb", 0),
                reg(WS, "DisableWebSearch", 1),
                reg(WS, "AllowCloudSearch", 0),
            ],
            ..t("priv.search", "Поиск в «Пуске» без Bing")
        },
        Tweak {
            impact: Impact::Medium,
            summary: "Приложения Store и браузеры не работают в фоне",
            details: "Приложения из Microsoft Store больше не работают в фоне; Edge и Chrome закрываются вместе с \
                      последним окном и не запускаются заранее при входе (Startup Boost). Аппаратное ускорение браузера \
                      не трогается. Минус: Store-приложения (Телефон, Почта) не присылают уведомления, пока закрыты; в \
                      Chrome появится строка «Управляется организацией».",
            entries: vec![
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy", "LetAppsRunInBackground", 2),
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications", "GlobalUserDisabled", 1),
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Search", "BackgroundAppGlobalToggle", 0),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Edge", "StartupBoostEnabled", 0),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Edge", "BackgroundModeEnabled", 0),
                reg(r"HKLM\SOFTWARE\Policies\Google\Chrome", "BackgroundModeEnabled", 0),
            ],
            ..t("priv.background", "Запретить фоновую работу приложений")
        },
        Tweak {
            restart_explorer: true,
            summary: "Ничего не всплывает поверх игры",
            details: "Выключает всплывающие уведомления, их звуки, значки и уведомления на экране блокировки, \
                      уведомления каждого приложения и системные (Безопасность и обслуживание, Защитник, резервное \
                      копирование, учётная запись). Журнал буфера обмена (Win+V) продолжает работать.",
            entries: vec![
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\PushNotifications", "ToastEnabled", 0).or(1),
                reg(NS, "NOC_GLOBAL_SETTING_TOASTS_ENABLED", 0).or(1),
                reg(NS, "NOC_GLOBAL_SETTING_ALLOW_NOTIFICATION_SOUND", 0).or(1),
                reg(NS, "NOC_GLOBAL_SETTING_ALLOW_TOASTS_ABOVE_LOCK", 0),
                reg(NS, "NOC_GLOBAL_SETTING_ALLOW_CRITICAL_TOASTS_ABOVE_LOCK", 0),
                reg(NS, "NOC_GLOBAL_SETTING_BADGE_ENABLED", 0),
                reg(NS, "NOC_GLOBAL_SETTING_GLEAM_ENABLED", 0),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender Security Center\Notifications", "DisableNotifications", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender Security Center\Notifications", "DisableEnhancedNotifications", 1),
                reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\UX Configuration", "Notification_Suppress", 1),
                reg(format!(r"{NS}\Windows.SystemToast.SecurityAndMaintenance"), "Enabled", 0),
                reg(format!(r"{NS}\Windows.SystemToast.BackupReminder"), "Enabled", 0),
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\SystemSettings\AccountNotifications", "EnableAccountNotifications", 0),
            ],
            apply: Some(|e, _, _| {
                for app in e.subkeys(NS) {
                    let key = format!(r"{NS}\{app}");
                    if app.starts_with("Windows.SystemToast.SecurityAndMaintenance") || app.starts_with("Windows.SystemToast.BackupReminder") {
                        continue;
                    }
                    e.set_reg(&key, "Enabled", 0)?;
                    e.set_reg(&key, "ShowInActionCenter", 0)?;
                }
                Ok(())
            }),
            revert_default: Some(|e, _| {
                for app in e.subkeys(NS) {
                    let key = format!(r"{NS}\{app}");
                    e.delete_reg(&key, "Enabled")?;
                    e.delete_reg(&key, "ShowInActionCenter")?;
                }
                Ok(())
            }),
            ..t("priv.notifications", "Отключить уведомления")
        },
    ]
}
