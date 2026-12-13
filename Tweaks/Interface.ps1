# =====================================================================
#  Раздел «Интерфейс, время и язык»
# =====================================================================

$desk = 'HKCU:\Control Panel\Desktop'
$advI = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced'

Add-KzTweak @{
    Id = 'ui.visual'; Section = 'interface'; Impact = 'Низкое'; RestartExplorer = $true
    Title = 'Визуальные эффекты: быстродействие, без прозрачности'
    Description = 'Пресет «Обеспечить наилучшее быстродействие»: без анимаций окон, меню и панели задач, теней, Aero Peek и прозрачности (автор LLC советует отключить эффекты прозрачности). Сглаживание шрифтов ClearType остаётся. Меньше работы для DWM, особенно на слабых видеокартах и при игре в окне. Полностью применится после повторного входа в систему.'
    Registry = @(
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects' 'VisualFXSetting' 2
        KReg $desk 'UserPreferencesMask' '9012038010000000' 'Binary' -Default '9E1E078012000000'
        KReg "$desk\WindowMetrics" 'MinAnimate' '0' 'String' -Default '1'
        KReg $desk 'DragFullWindows' '0' 'String' -Default '1'
        KReg $desk 'FontSmoothing' '2' 'String' -Default '2'
        KReg $desk 'FontSmoothingType' 2 -Default 2
        KReg $advI 'ListviewAlphaSelect' 0 -Default 1
        KReg $advI 'ListviewShadow' 0 -Default 1
        KReg $advI 'TaskbarAnimations' 0 -Default 1
        KReg 'HKCU:\Software\Microsoft\Windows\DWM' 'EnableAeroPeek' 0 -Default 1
        KReg 'HKCU:\Software\Microsoft\Windows\DWM' 'AlwaysHibernateThumbnails' 0
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' 'EnableTransparency' 0 -Default 1
    )
}

Add-KzTweak @{
    Id = 'ui.response'; Section = 'interface'; Impact = 'Низкое'
    Title = 'Мгновенные меню и быстрый повтор клавиш'
    Description = 'Меню и подсказки открываются без задержки (MenuShowDelay 0, наведение 10 мс), минимальная задержка перед автоповтором клавиши и максимальная скорость повтора. Применится после повторного входа в систему.'
    Registry = @(
        KReg $desk 'MenuShowDelay' '0' 'String' -Default '400'
        KReg 'HKCU:\Control Panel\Mouse' 'MouseHoverTime' '10' 'String' -Default '400'
        KReg 'HKCU:\Control Panel\Keyboard' 'KeyboardDelay' '0' 'String' -Default '1'
        KReg 'HKCU:\Control Panel\Keyboard' 'KeyboardSpeed' '31' 'String' -Default '31'
    )
}

$acc = 'HKCU:\Control Panel\Accessibility'
Add-KzTweak @{
    Id = 'ui.hotkeys'; Section = 'interface'; Impact = 'Низкое'
    Title = 'Без окон залипания клавиш и приглушения звука игры'
    Description = 'Пять нажатий Shift, долгое удержание правого Shift или Num Lock открывают окна специальных возможностей (залипание клавиш, фильтрация ввода, озвучивание переключения). Окно сворачивает игру посреди раунда, а из эксклюзивного полного экрана выкидывает на рабочий стол. Твик отключает только эти горячие клавиши, сами функции остаются в Параметрах. Заодно Windows перестаёт приглушать звук игры на 80 %, когда в Discord или другом приложении связи начинается звонок. FPS не меняется — это защита от вылета из игры. Применится после повторного входа в систему.'
    Registry = @(
        KReg "$acc\StickyKeys" 'Flags' '506' 'String' -Default '510'
        KReg "$acc\Keyboard Response" 'Flags' '122' 'String' -Default '126'
        KReg "$acc\ToggleKeys" 'Flags' '58' 'String' -Default '62'
        KReg 'HKCU:\Software\Microsoft\Multimedia\Audio' 'UserDuckingPreference' 3
    )
}

Add-KzTweak @{
    Id = 'ui.taskbar'; Section = 'interface'; Impact = 'Низкое'; RestartExplorer = $true
    Title = 'Панель задач: без виджетов, поиска и «Представления задач»'
    Description = 'Убирает поле поиска и кнопку «Представление задач», выключает виджеты и ленту новостей (процесс Widgets и его WebView больше не работают в фоне), показывает все значки в трее и убирает секунды из часов (Проводник перерисовывает их каждую секунду). Кнопка виджетов в Windows 11 защищена драйвером UCPD — запись идёт через копию reg.exe.'
    Registry = @(
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Search' 'SearchboxTaskbarMode' 0 -Default 1
        KReg $advI 'ShowTaskViewButton' 0 -Default 1
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer' 'EnableAutoTray' 0 -Default 1
        KReg $advI 'ShowSecondsInSystemClock' 0 -Default 0
    )
    Apply = {
        param($Choice)
        Set-KzData 'TaskbarDa' (Get-KzRegValue $script:KzAdvKey 'TaskbarDa').Value
        Set-KzRegViaCopiedRegExe $script:KzAdvKey 'TaskbarDa' 0
        Set-KzRegViaCopiedRegExe 'HKLM:\SOFTWARE\Policies\Microsoft\Dsh' 'AllowNewsAndInterests' 0
        Set-KzRegViaCopiedRegExe 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Windows Feeds' 'EnableFeeds' 0
        foreach ($icon in (Get-KzSubKeyNames 'HKCU:\Control Panel\NotifyIconSettings')) {
            Set-KzReg "HKCU:\Control Panel\NotifyIconSettings\$icon" 'IsPromoted' 1
        }
    }
    Revert = {
        param($Data)
        # UCPD может не дать ядру вернуть значение обычным путём — повторяем через копию reg.exe.
        # Значения до применения не было — удаляем (а не ставим 1), чтобы вернуть ровно исходное состояние.
        if ($Data -and $null -ne $Data.TaskbarDa) { Set-KzRegViaCopiedRegExe $script:KzAdvKey 'TaskbarDa' $Data.TaskbarDa }
        else { Remove-KzRegViaCopiedRegExe $script:KzAdvKey 'TaskbarDa' }
    }
    RevertDefault = { Set-KzRegViaCopiedRegExe $script:KzAdvKey 'TaskbarDa' 1 }
}
$script:KzAdvKey = $advI

$clsid = 'HKCU:\Software\Classes\CLSID'
Add-KzTweak @{
    Id = 'ui.explorer'; Section = 'interface'; Impact = 'Низкое'; RestartExplorer = $true
    Title = 'Проводник: открывать «Этот компьютер», без Галереи и «Главной»'
    Description = 'Проводник открывается сразу на «Этот компьютер», из панели навигации убираются «Главная», «Галерея» и «Сеть».'
    Registry = @(
        KReg $advI 'LaunchTo' 1
        KReg "$clsid\{f874310e-b6b7-47dc-bc84-b9e6b38f5903}" 'System.IsPinnedToNameSpaceTree' 0
        KReg "$clsid\{e88865ea-0e1c-4e20-9aa6-edcd0212c87c}" 'System.IsPinnedToNameSpaceTree' 0
        KReg "$clsid\{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}" 'System.IsPinnedToNameSpaceTree' 0
    )
}

Add-KzTweak @{
    Id = 'ui.frequent'; Section = 'interface'; Impact = 'Низкое'; RestartExplorer = $true
    Title = 'Проводник: только закреплённые папки в быстром доступе'
    Description = 'Windows сама добавляет к закреплённым папкам те, что вы часто открываете, — в панели навигации и на «Главной» они идут вперемешку с закреплёнными. Твик снимает галочку «Показывать часто используемые папки» (Параметры папок → Конфиденциальность): остаются только папки, которые вы закрепили сами. Журнал не удаляется — после отката папки вернутся. FPS не меняется.'
    Registry = @(KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer' 'ShowFrequent' 0)
}

$script:KzCtxMenuKey = 'HKCU:\Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}'
Add-KzTweak @{
    Id = 'ui.contextmenu'; Section = 'interface'; Impact = 'Низкое'; Requires = @('Win11'); RestartExplorer = $true
    Title = 'Классическое контекстное меню'
    Description = 'Возвращает полное контекстное меню Windows 10 без промежуточного пункта «Показать дополнительные параметры».'
    Registry = @(KReg "$($script:KzCtxMenuKey)\InprocServer32" '(Default)' '' 'String')
    RevertDefault = { Remove-KzRegKey $script:KzCtxMenuKey }
}

Add-KzTweak @{
    Id = 'ui.hiddenfiles'; Section = 'interface'; Impact = 'Низкое'; RestartExplorer = $true
    Title = 'Показывать скрытые файлы и расширения'
    Description = 'Проводник показывает скрытые файлы и расширения имён (защищённые системные файлы остаются скрытыми).'
    Registry = @(
        KReg $advI 'Hidden' 1 -Default 2
        KReg $advI 'HideFileExt' 0 -Default 1
        KReg $advI 'ShowSuperHidden' 0 -Default 0
    )
}

Add-KzTweak @{
    Id = 'ui.darktheme'; Section = 'interface'; Impact = 'Низкое'; RestartExplorer = $true
    Title = 'Тёмная тема Windows и Office'
    Description = 'Тёмный режим для системы, приложений и Microsoft Office.'
    Registry = @(
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' 'AppsUseLightTheme' 0 -Default 1
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' 'SystemUsesLightTheme' 0 -Default 1
        KReg 'HKCU:\Software\Microsoft\Office\16.0\Common' 'UI Theme' 4
    )
}

Add-KzTweak @{
    Id = 'ui.clipboard'; Section = 'interface'; Impact = 'Низкое'
    Title = 'Журнал буфера обмена (Win+V)'
    Description = 'Включает журнал буфера обмена и службы, которые ему нужны (cbdhsvc и WpnUserService), и снимает политику, запрещающую push-уведомления, — без неё журнал не работает.'
    Registry = @(
        KReg 'HKCU:\Software\Microsoft\Clipboard' 'EnableClipboardHistory' 1
        KReg 'HKLM:\SYSTEM\CurrentControlSet\Services\cbdhsvc' 'Start' 2 -Default 3
        KReg 'HKLM:\SYSTEM\CurrentControlSet\Services\WpnUserService' 'Start' 2 -Default 2
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\CurrentVersion\PushNotifications' 'NoToastApplicationNotification' '<delete>'
        KReg 'HKCU:\Software\Policies\Microsoft\Windows\CurrentVersion\PushNotifications' 'NoToastApplicationNotification' '<delete>'
    )
}

Add-KzTweak @{
    Id = 'ui.mpo'; Section = 'interface'; Impact = 'Низкое'; Reboot = $true
    Title = 'Отключить MPO (только при мерцании)'
    Description = 'Multiplane Overlay выключают, только если есть мерцание, чёрные вспышки или артефакты (особенно с двумя мониторами разной частоты) — это официальный обход от NVIDIA. Если проблем нет, не включайте: MPO позволяет выводить кадры окна без лишней композиции DWM.'
    Registry = @(
        KReg 'HKLM:\SOFTWARE\Microsoft\Windows\Dwm' 'OverlayTestMode' 5
        KReg 'HKLM:\SOFTWARE\Microsoft\Windows\Dwm' 'OverlayMinFPS' 0
    )
}

Add-KzTweak @{
    Id = 'ui.time'; Section = 'interface'; Kind = 'Action'; Impact = 'Низкое'; NoRevert = $true
    Title = 'Время: UTC+05:00 (Астана) и синхронизация'
    Description = 'Ставит часовой пояс UTC+05:00 (Кызылорда / Астана), включает автоматическую синхронизацию времени с time.windows.com и pool.ntp.org без ограничения на величину коррекции, запускает службу времени и сразу синхронизирует часы.'
    Apply = {
        param($Choice)
        $tz = Invoke-KzExternal 'tzutil.exe' @('/s', 'Qyzylorda Standard Time')
        if ($tz.ExitCode -ne 0) { [void](Invoke-KzExternal 'tzutil.exe' @('/s', 'West Asia Standard Time')) }
        $w = 'HKLM:\SYSTEM\CurrentControlSet\Services\W32Time'
        Set-KzReg "$w\Parameters" 'Type' 'NTP' 'String'
        Set-KzReg "$w\TimeProviders\NtpClient" 'Enabled' 1
        Set-KzReg "$w\Config" 'MaxPosPhaseCorrection' 0xFFFFFFFF
        Set-KzReg "$w\Config" 'MaxNegPhaseCorrection' 0xFFFFFFFF
        Set-KzServiceStart 'w32time' 'Automatic'
        [void](Invoke-KzExternal 'sc.exe' @('triggerinfo', 'w32time', 'start/networkon', 'stop/networkoff'))
        [void](Invoke-KzExternal 'net.exe' @('start', 'w32time'))
        [void](Invoke-KzExternal 'w32tm.exe' @('/config', '/manualpeerlist:time.windows.com,0x9 pool.ntp.org,0x9', '/syncfromflags:manual', '/update'))
        $r = Invoke-KzExternal 'w32tm.exe' @('/resync', '/force')
        if ($r.ExitCode -ne 0) {
            Start-Sleep -Seconds 2
            $r = Invoke-KzExternal 'w32tm.exe' @('/resync', '/rediscover')
        }
        if ($r.ExitCode -eq 0) { Write-Host '  Время синхронизировано.' -ForegroundColor Green }
        else { Write-Host '  Часовой пояс установлен, но синхронизировать время не удалось (проверьте Интернет).' -ForegroundColor Yellow }
    }
}

function Set-KzLanguages([string]$Mode) {
    Invoke-KzAction "Раскладки: $Mode" {
        $list = Get-WinUserLanguageList
        $ru = '0419:00000419'; $kzOnRu = '0419:0000043F'
        $new = New-WinUserLanguageList 'en-US'
        $new.Clear()
        $addedRu = $false
        foreach ($item in $list) {
            if ($item.LanguageTag -match '^kk' -and $Mode -eq 'combo') { continue }
            if ($item.LanguageTag -match '^ru') {
                if (-not $addedRu) {
                    $r = (New-WinUserLanguageList 'ru-RU')[0]
                    $r.InputMethodTips.Clear()
                    $r.InputMethodTips.Add($ru)
                    if ($Mode -eq 'combo') { $r.InputMethodTips.Add($kzOnRu) }
                    $new.Add($r); $addedRu = $true
                }
                continue
            }
            $new.Add($item)
        }
        if (-not $addedRu -and $Mode -in @('ru', 'combo')) {
            $r = (New-WinUserLanguageList 'ru-RU')[0]
            if ($Mode -eq 'combo') { $r.InputMethodTips.Clear(); $r.InputMethodTips.Add($ru); $r.InputMethodTips.Add($kzOnRu) }
            $new.Add($r)
        }
        if ($Mode -eq 'kk' -and -not ($list | Where-Object { $_.LanguageTag -match '^kk' })) { $new.Add((New-WinUserLanguageList 'kk-KZ')[0]) }
        Set-WinUserLanguageList $new -Force -WarningAction SilentlyContinue
        if ($Mode -eq 'combo') {
            $t = 'HKCU:\Keyboard Layout\Toggle'
            if (-not (Test-Path $t)) { New-Item -Path $t -Force | Out-Null }
            Set-ItemProperty -Path $t -Name 'Hotkey' -Value '1' -Type String -Force
            Set-ItemProperty -Path $t -Name 'Language Hotkey' -Value '1' -Type String -Force
            Set-ItemProperty -Path $t -Name 'Layout Hotkey' -Value '2' -Type String -Force
        }
        Write-Host '  Готово. Новые раскладки появятся в языковой панели.' -ForegroundColor Green
        if ($Mode -eq 'combo') { Write-Host '  Смена языка: Alt+Shift · смена раскладки РУС/КАЗ: Ctrl+Shift' -ForegroundColor Green }
    }
}

Add-KzTweak @{
    Id = 'ui.language'; Section = 'interface'; Kind = 'Action'; Impact = 'Низкое'; NoRevert = $true
    Title = 'Языки и раскладки (русская, казахская)'
    Description = 'Добавляет русский язык, казахский язык или русскую + казахскую раскладку внутри русского языка (переключение раскладок Ctrl+Shift, языков — Alt+Shift). Остальные языки в списке сохраняются.'
    Choices = @(
        @{ Key = 'ru'; Label = 'Добавить русскую раскладку'; Apply = { Set-KzLanguages 'ru' } }
        @{ Key = 'kk'; Label = 'Добавить казахский язык'; Apply = { Set-KzLanguages 'kk' } }
        @{ Key = 'combo'; Label = 'Русская + казахская раскладка (Ctrl+Shift)'; Recommended = $true; Apply = { Set-KzLanguages 'combo' } }
    )
}
