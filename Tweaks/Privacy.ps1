# =====================================================================
#  Раздел «Конфиденциальность и фон»
# =====================================================================

$dc = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\DataCollection'
$script:KzTelemetryTasks = @(
    '\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser'
    '\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser Exp'
    '\Microsoft\Windows\Application Experience\MareBackup'
    '\Microsoft\Windows\Application Experience\ProgramDataUpdater'
    '\Microsoft\Windows\Application Experience\PcaPatchDbTask'
    '\Microsoft\Windows\Application Experience\StartupAppTask'
    '\Microsoft\Windows\Customer Experience Improvement Program\Consolidator'
    '\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip'
    '\Microsoft\Windows\Autochk\Proxy'
    '\Microsoft\Windows\Windows Error Reporting\QueueReporting'
    '\Microsoft\Windows\Feedback\Siuf\DmClient'
    '\Microsoft\Windows\Feedback\Siuf\DmClientOnScenarioDownload'
    '\Microsoft\Windows\Maps\MapsToastTask'
    '\Microsoft\Windows\Maps\MapsUpdateTask'
    '\Microsoft\Windows\Device Information\Device'
    '\Microsoft\Windows\Device Information\Device User'
    '\Microsoft\Windows\DiskDiagnostic\Microsoft-Windows-DiskDiagnosticDataCollector'
    '\Microsoft\Windows\PI\Sqm-Tasks'
)
$script:KzTelemetryHosts = @(
    'v10.events.data.microsoft.com', 'v20.events.data.microsoft.com', 'self.events.data.microsoft.com',
    'settings-win.data.microsoft.com', 'watson.telemetry.microsoft.com', 'telemetry.microsoft.com'
)

# Автологгеры телеметрии — сеансы ETW, которые Windows запускает при загрузке даже при отключённой DiagTrack.
# Имя раздела зависит от версии: в Windows 11 — Diagtrack-Listener, в Windows 10 — AutoLogger-Diagtrack-Listener.
# Start=0 пишется только в существующие разделы: отсутствующий раздел Windows не читает, создавать его незачем.
# Значение — Start по умолчанию в Windows.
$script:KzAutologgerRoot = 'HKLM:\SYSTEM\CurrentControlSet\Control\WMI\Autologger'
$script:KzTelemetryLoggers = [ordered]@{ 'Diagtrack-Listener' = 1; 'AutoLogger-Diagtrack-Listener' = 1; 'SQMLogger' = 0 }

function Get-KzTelemetryLoggerEntries {
    $list = @()
    foreach ($n in $script:KzTelemetryLoggers.Keys) {
        $p = "$script:KzAutologgerRoot\$n"
        if (Test-KzRegKey $p) { $list += @(KReg $p 'Start' 0 -Default $script:KzTelemetryLoggers[$n]) }
    }
    return $list
}

Add-KzTweak @{
    Id = 'priv.telemetry'; Section = 'privacy'; Impact = 'Среднее'; Reboot = $true
    Title = 'Отключить телеметрию и отчёты об ошибках'
    Description = 'Политики сбора диагностических данных, журнал действий, рекламный ID, сбор рукописного и голосового ввода; службы DiagTrack, dmwappushservice и WerSvc с их триггерами запуска; автологгеры телеметрии; 18 задач планировщика (Compatibility Appraiser, CEIP, Feedback и др.); блокировка серверов телеметрии в hosts. Всё это периодически будит процессор и диск. В Windows Pro уровень «0» система считает как «Обязательные данные» — это нормально.'
    Registry = @(
        KReg $dc 'AllowTelemetry' 0
        KReg $dc 'MaxTelemetryAllowed' 0
        KReg $dc 'DoNotShowFeedbackNotifications' 1
        KReg $dc 'LimitDiagnosticLogCollection' 1
        KReg $dc 'DisableOneSettingsDownloads' 1
        KReg $dc 'AllowDeviceNameInTelemetry' 0
        KReg 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection' 'AllowTelemetry' 0
        KReg 'HKLM:\SOFTWARE\Microsoft\Windows\Windows Error Reporting' 'Disabled' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Windows Error Reporting' 'Disabled' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' 'PublishUserActivities' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' 'UploadUserActivities' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\AdvertisingInfo' 'DisabledByGroupPolicy' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\SQMClient\Windows' 'CEIPEnable' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\AppCompat' 'AITEnable' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\AppCompat' 'DisableInventory' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\AppCompat' 'DisablePCA' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\AppCompat' 'DisableUAR' 1
        KReg 'HKCU:\Software\Policies\Microsoft\Windows\CloudContent' 'DisableTailoredExperiencesWithDiagnosticData' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent' 'DisableTailoredExperiencesWithDiagnosticData' 1
        KReg 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Privacy' 'TailoredExperiencesWithDiagnosticDataEnabled' 0
        KReg 'HKCU:\SOFTWARE\Microsoft\Siuf\Rules' 'NumberOfSIUFInPeriod' 0
        KReg 'HKCU:\SOFTWARE\Microsoft\Siuf\Rules' 'PeriodInNanoSeconds' '<delete>'
        KReg 'HKCU:\Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy' 'HasAccepted' 0
        KReg 'HKCU:\Control Panel\International\User Profile' 'HttpAcceptLanguageOptOut' 1
        KReg 'HKCU:\Software\Microsoft\InputPersonalization' 'RestrictImplicitInkCollection' 1
        KReg 'HKCU:\Software\Microsoft\InputPersonalization' 'RestrictImplicitTextCollection' 1
        KReg 'HKCU:\Software\Microsoft\InputPersonalization\TrainedDataStore' 'HarvestContacts' 0
        KReg 'HKCU:\Software\Microsoft\Personalization\Settings' 'AcceptedPrivacyPolicy' 0
        KReg 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Search' 'DeviceHistoryEnabled' 0
    )
    Apply = {
        param($Choice)
        foreach ($e in @(Get-KzTelemetryLoggerEntries)) { Set-KzReg $e.Path $e.Name $e.Value $e.Type }
        foreach ($s in @('DiagTrack', 'dmwappushservice', 'WerSvc')) {
            Set-KzServiceStart $s 'Disabled' -StopNow
            Remove-KzRegKey "HKLM:\SYSTEM\CurrentControlSet\Services\$s\TriggerInfo"
        }
        foreach ($t in $script:KzTelemetryTasks) { Set-KzTaskEnabled $t $false }
        Set-KzHostsBlock 'telemetry' $script:KzTelemetryHosts
        [void](Invoke-KzExternal 'ipconfig.exe' @('/flushdns'))
    }
    Status = { Get-KzEntriesStatus (@((Get-KzTweak 'priv.telemetry').Registry) + @(Get-KzTelemetryLoggerEntries)) }
    Revert = { param($Data) Remove-KzHostsBlock 'telemetry' $script:KzTelemetryHosts }
    RevertDefault = {
        foreach ($e in @(Get-KzTelemetryLoggerEntries)) { Set-KzReg $e.Path $e.Name $e.Default $e.Type }
        Set-KzServiceStart 'DiagTrack' 'Automatic'
        Set-KzServiceStart 'dmwappushservice' 'Manual'
        Set-KzServiceStart 'WerSvc' 'Manual'
        foreach ($t in $script:KzTelemetryTasks) { if (Get-KzTaskState $t) { Set-KzTaskEnabledCore $t $true } }
        Remove-KzHostsBlock 'telemetry' $script:KzTelemetryHosts
    }
}

# Прочие сеансы ETW, которые Windows запускает при загрузке. Каждое событие, которое они собирают, стоит
# процессорного времени; LwtNetLog пишет события сетевого стека — прямо на пути пакетов.
# Не трогаем: EventLog-* (журналы событий), UBPM (на нём работают триггеры служб и задач), NtfsLog.
# Часть разделов (NetCore, RadioMgr) принадлежит TrustedInstaller — их пропускаем, иначе пункт навсегда «частично».
$script:KzEtwLoggers = @('LwtNetLog', 'WiFiSession', 'WiFiDriverIHVSession', 'WdiContextLog', 'DiagLog', 'Circular Kernel Context Logger', 'ReFSLog', 'Microsoft-Windows-Rdp-Graphics-RdpIdd-Trace')
function Get-KzEtwEntries {
    $list = @()
    foreach ($n in $script:KzEtwLoggers) {
        $p = "$script:KzAutologgerRoot\$n"
        if (Test-KzRegWritable $p) { $list += @(KReg $p 'Start' 0 -Default 1) }
    }
    return $list
}

Add-KzTweak @{
    Id = 'priv.etw'; Section = 'privacy'; Impact = 'Низкое'; Reboot = $true
    Title = 'Отключить лишние сеансы трассировки (ETW)'
    Description = 'Кроме телеметрии, Windows при загрузке запускает ещё десяток сеансов трассировки событий (ETW) для собственной диагностики: сетевой стек (LwtNetLog), Wi-Fi, инфраструктура диагностики, контекст ядра, ReFS, удалённый рабочий стол. Каждое собранное событие стоит процессорного времени, а сетевые сеансы пишут события на пути каждого пакета. Журналы событий Windows и триггеры служб не трогаются. Перестанут работать отчёты о Wi-Fi (netsh wlan show wlanreport) и часть встроенных средств устранения неполадок.'
    Note = { $n = @(Get-KzEtwEntries).Count; "Сеансов, которые можно отключить на этом ПК: $n из $($script:KzEtwLoggers.Count)." }
    Apply = {
        param($Choice)
        foreach ($e in @(Get-KzEtwEntries)) { Set-KzReg $e.Path $e.Name $e.Value }
    }
    Status = {
        $s = Get-KzEntriesStatus @(Get-KzEtwEntries)
        if ($s) { $s } else { New-KzStatus 'NA' 'нет сеансов' }
    }
    RevertDefault = { foreach ($e in @(Get-KzEtwEntries)) { Set-KzReg $e.Path $e.Name $e.Default } }
}

# Задачи диагностики и обслуживания, которые запускаются «в простое» — в том числе в разминке, когда мышь не трогают
$script:KzMaintTasks = @(
    '\Microsoft\Windows\Power Efficiency Diagnostics\AnalyzeSystem'
    '\Microsoft\Windows\Diagnosis\Scheduled'
    '\Microsoft\Windows\DiskFootprint\Diagnostics'
    '\Microsoft\Windows\Maintenance\WinSAT'
    '\Microsoft\Windows\MemoryDiagnostic\ProcessMemoryDiagnosticEvents'
    '\Microsoft\Windows\MemoryDiagnostic\RunFullMemoryDiagnostic'
    '\Microsoft\Windows\Location\Notifications'
    '\Microsoft\Windows\Location\WindowsActionDialog'
    '\Microsoft\Windows\Shell\FamilySafetyMonitor'
    '\Microsoft\Windows\Shell\FamilySafetyRefreshTask'
    '\Microsoft\Windows\WDI\ResolutionHost'
    '\Microsoft\Windows\NetTrace\GatherNetworkInfo'
    '\Microsoft\Windows\Speech\SpeechModelDownloadTask'
)
$maint = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\Maintenance'
Add-KzTweak @{
    Id = 'priv.maintenance'; Section = 'privacy'; Impact = 'Низкое'
    Title = 'Без автоматического обслуживания и фоновой диагностики'
    Description = 'Автоматическое обслуживание Windows запускается, когда система считает компьютер простаивающим, — в том числе в разминке, если не трогать мышь: проверка дисков, оптимизация, диагностика энергопотребления и памяти, WinSAT, семейная безопасность. Твик выключает автоматическое обслуживание и пробуждение ради него, 13 задач диагностики и ежемесячный запуск средства удаления вредоносных программ (MRT) через Windows Update. TRIM для SSD продолжает работать при удалении файлов; полную оптимизацию дисков и прочие задачи раз в месяц запускайте пунктом «Выполнить отложенные фоновые задачи сейчас».'
    Registry = @(
        KReg $maint 'MaintenanceDisabled' 1
        KReg $maint 'WakeUp' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\MRT' 'DontOfferThroughWUAU' 1
    )
    Apply = {
        param($Choice)
        foreach ($t in $script:KzMaintTasks) { Set-KzTaskEnabled $t $false }
    }
    RevertDefault = {
        foreach ($t in $script:KzMaintTasks) { if (Get-KzTaskState $t) { Set-KzTaskEnabledCore $t $true } }
    }
}

Add-KzTweak @{
    Id = 'priv.location'; Section = 'privacy'; Impact = 'Низкое'
    Title = 'Отключить определение местоположения'
    Description = 'Служба геолокации периодически определяет местоположение по окружающим сетям Wi-Fi — для этого адаптер сканирует эфир, что на Wi-Fi даёт скачки пинга, а на кабеле просто тратит ресурсы. Твик запрещает определение местоположения политикой и отключает службу. Перестанут работать: «Поиск устройства», погода и карты по текущему месту, автоматический выбор часового пояса (пункт «Время» ставит пояс вручную).'
    Registry = @(
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors' 'DisableLocation' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors' 'DisableWindowsLocationProvider' 1
    )
    Apply = { param($Choice) Set-KzServiceStart 'lfsvc' 'Disabled' -StopNow }
    RevertDefault = { Set-KzServiceStart 'lfsvc' 'Manual' }
}

$ai = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsAI'
Add-KzTweak @{
    Id = 'priv.ai'; Section = 'privacy'; Impact = 'Низкое'; Reboot = $true
    Title = 'Отключить Copilot, Recall и Click to Do'
    Description = 'Политики запрета Recall (снимки экрана и их анализ ИИ), Click to Do и Copilot, скрытие кнопки Copilot на панели задач, удаление приложения Copilot для всех пользователей. В Windows 11 24H2 и новее компонент Recall ещё и отключается целиком (его можно включить обратно в «Компонентах Windows» или откатом). Recall на поддерживаемых ПК постоянно делает снимки экрана и индексирует их в фоне. Само приложение Copilot удаляется без возврата (можно поставить из Store).'
    Registry = @(
        KReg $ai 'AllowRecall' 0
        KReg $ai 'AllowRecallEnablement' 0
        KReg $ai 'DisableAIDataAnalysis' 1
        KReg $ai 'DisableClickToDo' 1
        KReg 'HKCU:\SOFTWARE\Policies\Microsoft\Windows\WindowsAI' 'DisableAIDataAnalysis' 1
        KReg 'HKCU:\SOFTWARE\Policies\Microsoft\Windows\WindowsAI' 'DisableClickToDo' 1
        KReg 'HKCU:\Software\Policies\Microsoft\Windows\WindowsCopilot' 'TurnOffWindowsCopilot' 1
        KReg 'HKLM:\Software\Policies\Microsoft\Windows\WindowsCopilot' 'TurnOffWindowsCopilot' 1
        KReg $ai 'RemoveMicrosoftCopilotApp' 1
        KReg 'HKCU:\SOFTWARE\Policies\Microsoft\Windows\WindowsAI' 'RemoveMicrosoftCopilotApp' 1
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced' 'ShowCopilotButton' 0
    )
    Apply = {
        param($Choice)
        Invoke-KzAction 'Удаление приложения Copilot' {
            Get-AppxPackage -AllUsers -Name '*Copilot*' -ErrorAction SilentlyContinue | Remove-AppxPackage -AllUsers -ErrorAction SilentlyContinue
            Get-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -like '*Copilot*' } |
                Remove-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue | Out-Null
        }
        # Компонент Recall есть в Windows 11 24H2 (сборка 26100) и новее
        if ($script:KzSys.Build -ge 26100) {
            $was = Invoke-KzAction 'Отключение компонента Windows «Recall»' {
                $f = Get-WindowsOptionalFeature -Online -FeatureName 'Recall' -ErrorAction SilentlyContinue
                if ($f -and [string]$f.State -eq 'Enabled') {
                    Disable-WindowsOptionalFeature -Online -FeatureName 'Recall' -NoRestart -ErrorAction SilentlyContinue | Out-Null
                    'Enabled'
                }
            }
            if ($was -eq 'Enabled') { Set-KzData 'RecallFeature' 'Enabled' }
        }
    }
    Revert = {
        param($Data)
        if ($Data -and $Data.RecallFeature -eq 'Enabled') {
            Invoke-KzAction 'Включение компонента Windows «Recall»' { Enable-WindowsOptionalFeature -Online -FeatureName 'Recall' -NoRestart -ErrorAction SilentlyContinue | Out-Null }
        }
    }
}

$cdm = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager'
$adv = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced'
$cc = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent'
Add-KzTweak @{
    Id = 'priv.ads'; Section = 'privacy'; Impact = 'Низкое'; RestartExplorer = $true
    Title = 'Отключить рекламу, рекомендации и автоустановку приложений'
    Description = 'Рекламный ID, «советы и предложения», рекомендации в меню Пуск, динамический поиск, Spotlight на экране блокировки, тихая установка рекламных приложений (Candy Crush и т. п.) и экран «Давайте завершим настройку» после обновлений. Меньше фоновой загрузки контента и неожиданных установок.'
    Registry = @(
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo' 'Enabled' 0
        KReg $cc 'DisableWindowsConsumerFeatures' 1
        KReg $cc 'DisableSoftLanding' 1
        KReg $cc 'DisableConsumerAccountStateContent' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Explorer' 'HideRecentlyAddedApps' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Explorer' 'HideRecommendedSection' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Explorer' 'HideRecommendedPersonalizedSites' 1
        KReg $adv 'Start_IrisRecommendations' 0
        KReg $adv 'Start_AccountNotifications' 0
        KReg $adv 'ShowSyncProviderNotifications' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Windows Search' 'EnableDynamicContentInWSB' 0
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\SearchSettings' 'IsDynamicSearchBoxEnabled' 0
        KReg $cdm 'ContentDeliveryAllowed' 0 -Default 1
        KReg $cdm 'FeatureManagementEnabled' 0
        KReg $cdm 'OemPreInstalledAppsEnabled' 0 -Default 1
        KReg $cdm 'PreInstalledAppsEnabled' 0 -Default 1
        KReg $cdm 'PreInstalledAppsEverEnabled' 0 -Default 1
        KReg $cdm 'SilentInstalledAppsEnabled' 0 -Default 1
        KReg $cdm 'SoftLandingEnabled' 0 -Default 1
        KReg $cdm 'SystemPaneSuggestionsEnabled' 0 -Default 1
        KReg $cdm 'RotatingLockScreenEnabled' 0 -Default 1
        KReg $cdm 'RotatingLockScreenOverlayEnabled' 0 -Default 1
        KReg $cdm 'SubscribedContent-310093Enabled' 0
        KReg $cdm 'SubscribedContent-338387Enabled' 0
        KReg $cdm 'SubscribedContent-338388Enabled' 0
        KReg $cdm 'SubscribedContent-338389Enabled' 0
        KReg $cdm 'SubscribedContent-338393Enabled' 0
        KReg $cdm 'SubscribedContent-353694Enabled' 0
        KReg $cdm 'SubscribedContent-353696Enabled' 0
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement' 'ScoobeSystemSettingEnabled' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Windows Chat' 'ChatIcon' 3
    )
}

$ws = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Windows Search'
Add-KzTweak @{
    Id = 'priv.search'; Section = 'privacy'; Impact = 'Низкое'; RestartExplorer = $true
    Title = 'Поиск в «Пуске» без Bing и интернета'
    Description = 'Каждая буква в поиске меню «Пуск» уходит запросом в Bing, а SearchHost держит в фоне веб-движок для показа результатов из интернета. Твик оставляет только локальный поиск: приложения, файлы, параметры. Он работает быстрее и не ходит в сеть. Результатов из интернета и подсказок Bing в «Пуске» больше не будет.'
    Registry = @(
        KReg 'HKCU:\Software\Policies\Microsoft\Windows\Explorer' 'DisableSearchBoxSuggestions' 1
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Search' 'BingSearchEnabled' 0
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Search' 'CortanaConsent' 0
        KReg $ws 'ConnectedSearchUseWeb' 0
        KReg $ws 'DisableWebSearch' 1
        KReg $ws 'AllowCloudSearch' 0
    )
}

Add-KzTweak @{
    Id = 'priv.background'; Section = 'privacy'; Impact = 'Среднее'
    Title = 'Запретить фоновую работу приложений и браузеров'
    Description = 'Приложения из Microsoft Store больше не работают в фоне; Edge и Chrome полностью закрываются вместе с последним окном и не запускаются заранее при входе в систему (Startup Boost). Аппаратное ускорение браузера не трогается — автор LLC советует его оставить. Минус: Store-приложения (Телефон, Почта) не присылают уведомления, пока закрыты; в Chrome появится строка «Управляется организацией» — это из-за политики.'
    Registry = @(
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy' 'LetAppsRunInBackground' 2
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications' 'GlobalUserDisabled' 1
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Search' 'BackgroundAppGlobalToggle' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' 'StartupBoostEnabled' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' 'BackgroundModeEnabled' 0
        KReg 'HKLM:\SOFTWARE\Policies\Google\Chrome' 'BackgroundModeEnabled' 0
    )
}

$ns = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings'
$script:KzNotifSettings = $ns
Add-KzTweak @{
    Id = 'priv.notifications'; Section = 'privacy'; Impact = 'Низкое'; RestartExplorer = $true
    Title = 'Отключить уведомления'
    Description = 'Глобально выключает всплывающие уведомления, их звуки, значки и уведомления на экране блокировки, а также уведомления каждого приложения по отдельности и системные (Безопасность и обслуживание, Защитник, резервное копирование, учётная запись). Ничего не всплывает поверх игры. Журнал буфера обмена (Win+V) продолжает работать.'
    Registry = @(
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\CurrentVersion\PushNotifications' 'NoToastApplicationNotification' '<delete>'
        KReg 'HKCU:\Software\Policies\Microsoft\Windows\CurrentVersion\PushNotifications' 'NoToastApplicationNotification' '<delete>'
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\PushNotifications' 'ToastEnabled' 0 -Default 1
        KReg $ns 'NOC_GLOBAL_SETTING_TOASTS_ENABLED' 0 -Default 1
        KReg $ns 'NOC_GLOBAL_SETTING_ALLOW_NOTIFICATION_SOUND' 0 -Default 1
        KReg $ns 'NOC_GLOBAL_SETTING_ALLOW_TOASTS_ABOVE_LOCK' 0
        KReg $ns 'NOC_GLOBAL_SETTING_ALLOW_CRITICAL_TOASTS_ABOVE_LOCK' 0
        KReg $ns 'NOC_GLOBAL_SETTING_BADGE_ENABLED' 0
        KReg $ns 'NOC_GLOBAL_SETTING_GLEAM_ENABLED' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender Security Center\Notifications' 'DisableNotifications' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender Security Center\Notifications' 'DisableEnhancedNotifications' 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender\UX Configuration' 'Notification_Suppress' 1
        KReg "$ns\Windows.SystemToast.SecurityAndMaintenance" 'Enabled' 0
        KReg "$ns\Windows.SystemToast.BackupReminder" 'Enabled' 0
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\SystemSettings\AccountNotifications' 'EnableAccountNotifications' 0
    )
    Apply = {
        param($Choice)
        foreach ($app in (Get-KzSubKeyNames $script:KzNotifSettings)) {
            Set-KzReg "$($script:KzNotifSettings)\$app" 'Enabled' 0
            Set-KzReg "$($script:KzNotifSettings)\$app" 'ShowInActionCenter' 0
        }
        # Служба push-уведомлений нужна журналу буфера обмена — оставляем её включённой
        Set-KzReg 'HKLM:\SYSTEM\CurrentControlSet\Services\WpnUserService' 'Start' 2
    }
    RevertDefault = {
        foreach ($app in (Get-KzSubKeyNames $script:KzNotifSettings)) {
            Remove-KzReg "$($script:KzNotifSettings)\$app" 'Enabled'
            Remove-KzReg "$($script:KzNotifSettings)\$app" 'ShowInActionCenter'
        }
    }
}
