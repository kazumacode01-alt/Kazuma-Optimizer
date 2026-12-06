# Параметр -KeepBasics сохраняет Калькулятор, Фотографии, Paint, Камеру и Часы
param([switch]$KeepBasics)

# === WHITELIST: Список приложений и компонентов, не подлежащих удалению ===
# Примечание: без -KeepBasics Калькулятор, Фотографии, Paint, Xbox, GameBar, Outlook (new) — УДАЛЯЮТСЯ
$White = @(
    # Магазин и установка пакетов
    "*WindowsStore*",
    "*StorePurchaseApp*",
    "*DesktopAppInstaller*",
    "*Winget.Source*",

    # Стандартные нужные утилиты
    "*ScreenSketch*",
    "*WindowsNotepad*",
    "*WindowsTerminal*",

    # Системные библиотеки и фреймворки
    "*VCLibs*",
    "*NET.Native*",
    "*UI.Xaml*",
    "*WindowsAppRuntime*",
    "*DirectXRuntime*",

    # Медиа-расширения и кодеки
    "*HEIFImageExtension*",
    "*VP9VideoExtensions*",
    "*WebMediaExtensions*",
    "*WebpImageExtension*",
    "*RawImageExtension*",
    "*AV1VideoExtension*",
    "*MPEG2VideoExtension*",
    "*HEVCVideoExtension*",

    # Системный интерфейс и безопасность
    "*ShellExperienceHost*",
    "*StartMenuExperienceHost*",
    "*Windows.Search*",
    "*CloudExperienceHost*",
    "*SecHealthUI*",
    "*immersivecontrolpanel*",

    # WebView2 (необходим для игр, лаунчеров и античитов)
    "*WebView2*",
    "*EdgeWeb*",
    "*EdgeCore*",
    "*Win32WebViewHost*",

    # Панели управления драйверами и оборудованием (NVIDIA, AMD, Intel, Realtek и др.)
    "*NVIDIAControlPanel*",
    "*NVIDIA*",
    "*Realtek*",
    "*AMD*",
    "*Radeon*",
    "*IntelGraphics*",
    "*IGCC*",
    "*Thunderbolt*",
    "*Dolby*",
    "*Nahimic*",
    "*MaxxAudio*",

    # Пользовательские инструменты и подсистемы
    "*NotepadPlusPlus*",
    "*WindowsSubsystemForLinux*"
)

if ($KeepBasics) {
    $White += @("*WindowsCalculator*", "*Windows.Photos*", "*Microsoft.Paint*", "*WindowsCamera*", "*WindowsAlarms*")
    Write-Host "Базовые приложения (Калькулятор, Фотографии, Paint, Камера, Часы) будут сохранены." -ForegroundColor Green
}

function Test-White($n) {
    foreach ($p in $White) {
        if ($n -like $p) { return $true }
    }
    return $false
}

Write-Host "--- ГЛУБОКАЯ ОЧИСТКА WINDOWS (Избавление от мусора) ---" -ForegroundColor Green

# 1. Удаление UWP-приложений (включая новый Outlook, Xbox, Калькулятор, Фото и др.)
Write-Host "`nШаг 1: Удаление UWP-приложений..." -ForegroundColor Cyan
$removed = 0
Get-AppxPackage -AllUsers | Where-Object {
    -not $_.NonRemovable -and
    -not $_.IsFramework -and
    $_.SignatureKind -ne 'System' -and
    $_.SignatureKind -ne 'Developer' -and
    -not (Test-White $_.Name)
} | ForEach-Object {
    Write-Host "  Удаление: $($_.Name)" -ForegroundColor Yellow
    try {
        Remove-AppxPackage -Package $_.PackageFullName -AllUsers -ErrorAction Stop
        $removed++
    } catch {
        # Если пакет не удалось удалить для AllUsers, пробуем для текущего пользователя
        try {
            Remove-AppxPackage -Package $_.PackageFullName -ErrorAction Stop
            $removed++
        } catch {}
    }
}
Write-Host "  Удалено приложений: $removed" -ForegroundColor Gray

# 2. Удаление заготовок (Deprovision)
Write-Host "`nШаг 2: Удаление заготовок (Deprovision)..." -ForegroundColor Cyan
$deprov = 0
Get-AppxProvisionedPackage -Online | Where-Object { -not (Test-White $_.DisplayName) } | ForEach-Object {
    Write-Host "  Удаление заготовки: $($_.DisplayName)" -ForegroundColor Yellow
    try {
        Remove-AppxProvisionedPackage -Online -PackageName $_.PackageName -ErrorAction Stop | Out-Null
        $deprov++
    } catch {}
}
Write-Host "  Удалено заготовок: $deprov" -ForegroundColor Gray

# 3. Удаление Microsoft Edge (WebView2 сохраняется)
Write-Host "`nШаг 3: Удаление Microsoft Edge..." -ForegroundColor Cyan

$edgeUWP = "$env:SystemRoot\SystemApps\Microsoft.MicrosoftEdge_8wekyb3d8bbwe"
$unKey = $null
$selectedMS = $null

# Поиск Edge в ветках реестра (64-бит и 32-бит)
foreach ($view in ([Microsoft.Win32.RegistryView]::Registry64, [Microsoft.Win32.RegistryView]::Registry32)) {
    $ms = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::LocalMachine, $view).OpenSubKey('SOFTWARE\Microsoft', $true)
    if ($ms) {
        $key = $ms.OpenSubKey('Windows\CurrentVersion\Uninstall\Microsoft Edge', $true)
        if ($key) {
            $unKey = $key
            $selectedMS = $ms
            break
        }
    }
}

$edgeExe = "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
if ($unKey -or (Test-Path $edgeExe)) {
    $geoPath = "HKCU:\Control Panel\International\Geo"
    $origName = (Get-ItemProperty -Path $geoPath -Name "Name" -EA 0).Name
    $origNation = (Get-ItemProperty -Path $geoPath -Name "Nation" -EA 0).Nation
    $tempDirCreated = $null
    $fake = $null
    $uwpCreated = -not (Test-Path $edgeUWP)

    try {
        # Остановка процессов браузера Edge (не затрагивая msedgewebview2)
        Stop-Process -Name "msedge", "MicrosoftEdgeUpdate" -Force -EA 0

        # Запрет повторной автоматической установки браузера Edge (WebView2 не блокируется)
        foreach ($euPath in @("HKLM:\SOFTWARE\Microsoft\EdgeUpdate", "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate")) {
            if (-not (Test-Path $euPath)) { New-Item -Path $euPath -Force -EA 0 | Out-Null }
            Set-ItemProperty -Path $euPath -Name "DoNotUpdateToEdgeWithChromium" -Value 1 -Type DWord -Force -EA 0
            Set-ItemProperty -Path $euPath -Name "Install{56EB18F8-B008-4CBD-B6D2-8C97FE7E9062}" -Value 0 -Type DWord -Force -EA 0
        }

        if ($unKey) {
            $uns = $unKey.GetValue('UninstallString') + ' --force-uninstall'
            $unKey.DeleteValue('NoRemove', $false)

            # Временное разрешение деинсталляции через EEA-регион и EdgeUpdateDev
            if (Test-Path $geoPath) {
                Set-ItemProperty -Path $geoPath -Name "Name" -Value "IE" -Force -EA 0
                Set-ItemProperty -Path $geoPath -Name "Nation" -Value "68" -Force -EA 0
            }
            $selectedMS.CreateSubKey('EdgeUpdateDev').SetValue('AllowUninstall', '')

            if (Test-Path "$env:SystemRoot\SystemTemp") {
                $tp = "$env:SystemRoot\SystemTemp"
            } else {
                $tempDirCreated = (New-Item "$env:TEMP\edge_remove_$(Get-Random)" -ItemType Directory -Force).FullName
                $tp = $tempDirCreated
            }
            $fake = "$tp\dllhost.exe"
            Copy-Item "$env:SystemRoot\System32\cmd.exe" $fake -Force
            [void](New-Item $edgeUWP -ItemType Directory -Force -EA 0)
            [void](New-Item "$edgeUWP\MicrosoftEdge.exe" -ItemType File -Force -EA 0)

            Start-Process $fake -ArgumentList "/c $uns" -WindowStyle Hidden -Wait
        }

        # Если штатный деинсталлятор заблокировал удаление, принудительно очищаем папку браузера Edge (сохраняя EdgeWebView и EdgeCore)
        if (Test-Path "${env:ProgramFiles(x86)}\Microsoft\Edge") {
            Stop-Process -Name "msedge" -Force -EA 0
            Remove-Item "${env:ProgramFiles(x86)}\Microsoft\Edge" -Recurse -Force -EA 0
        }
        foreach ($uPath in @(
            "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Microsoft Edge",
            "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Microsoft Edge"
        )) {
            if (Test-Path $uPath) { Remove-Item $uPath -Recurse -Force -EA 0 }
        }

        # Удаление ярлыков браузера Edge
        @(
            "$env:Public\Desktop\Microsoft Edge.lnk",
            "$env:USERPROFILE\Desktop\Microsoft Edge.lnk",
            "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\Microsoft Edge.lnk",
            "$env:AppData\Microsoft\Windows\Start Menu\Programs\Microsoft Edge.lnk"
        ) | Where-Object { Test-Path $_ } | Remove-Item -Force -EA 0

        if (-not (Test-Path $edgeExe)) {
            Write-Host "  Edge успешно удален. WebView2 сохранен!" -ForegroundColor Green
        } else {
            Write-Warning "  Не удалось полностью удалить файлы Microsoft Edge (возможно, файлы заняты)."
        }
    } catch {
        Write-Warning "Не удалось удалить Edge: $_"
    } finally {
        if ($null -ne $origName)   { Set-ItemProperty -Path $geoPath -Name "Name" -Value $origName -Force -EA 0 }
        if ($null -ne $origNation) { Set-ItemProperty -Path $geoPath -Name "Nation" -Value $origNation -Force -EA 0 }
        if ($fake -and (Test-Path $fake)) { Remove-Item $fake -Force -EA 0 }
        if ($tempDirCreated -and (Test-Path $tempDirCreated)) { Remove-Item $tempDirCreated -Recurse -Force -EA 0 }
        if (Test-Path "$edgeUWP\MicrosoftEdge.exe") { Remove-Item "$edgeUWP\MicrosoftEdge.exe" -Force -EA 0 }
        if ($uwpCreated -and (Test-Path $edgeUWP)) { Remove-Item $edgeUWP -Recurse -Force -EA 0 }
    }
} else {
    Write-Host "  Edge не найден в системе (уже удален)." -ForegroundColor Gray
}

# 4. Удаление OneDrive
Write-Host "`nШаг 4: Удаление OneDrive..." -ForegroundColor Cyan
try {
    $odProc = Get-Process "OneDrive", "OneDriveSetup" -EA 0
    if ($odProc) {
        Stop-Process -Name "OneDrive", "OneDriveSetup" -Force -EA 0
        $deadline = (Get-Date).AddSeconds(5)
        while ((Get-Process "OneDrive" -EA 0) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
    }

    # Поиск деинсталлятора OneDrive во всех возможных расположениях (включая версионные подпапки)
    $odCandidates = @()
    $odSearchPaths = @(
        "$env:LocalAppData\Microsoft\OneDrive\*\OneDriveSetup.exe",
        "$env:LocalAppData\Microsoft\OneDrive\OneDriveSetup.exe",
        "$env:ProgramFiles\Microsoft OneDrive\*\OneDriveSetup.exe",
        "$env:ProgramFiles\Microsoft OneDrive\OneDriveSetup.exe",
        "${env:ProgramFiles(x86)}\Microsoft OneDrive\*\OneDriveSetup.exe",
        "${env:ProgramFiles(x86)}\Microsoft OneDrive\OneDriveSetup.exe",
        "$env:SystemRoot\SysWOW64\OneDriveSetup.exe",
        "$env:SystemRoot\System32\OneDriveSetup.exe"
    )
    foreach ($pattern in $odSearchPaths) {
        $found = Get-Item $pattern -EA 0 | Select-Object -ExpandProperty FullName
        if ($found) { $odCandidates += $found }
    }

    $uninstalled = $false
    foreach ($p in ($odCandidates | Select-Object -Unique)) {
        if (Test-Path $p) {
            if ($p -like "$env:ProgramFiles*") {
                Start-Process $p -ArgumentList "/uninstall /allusers" -Wait -WindowStyle Hidden -EA 0
            }
            Start-Process $p -ArgumentList "/uninstall" -Wait -WindowStyle Hidden -EA 0
            $uninstalled = $true
            break
        }
    }

    if ($uninstalled) { Start-Sleep -Seconds 2 }

    # Очистка остаточных папок, ярлыков, задач и автозагрузки OneDrive
    @(
        "$env:LocalAppData\Microsoft\OneDrive",
        "$env:ProgramData\Microsoft OneDrive",
        "$env:SystemDrive\OneDriveTemp",
        "$env:ProgramFiles\Microsoft OneDrive",
        "${env:ProgramFiles(x86)}\Microsoft OneDrive"
    ) | Where-Object { Test-Path $_ } | Remove-Item -Recurse -Force -EA 0

    @(
        "$env:AppData\Microsoft\Windows\Start Menu\Programs\OneDrive.lnk",
        "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\OneDrive.lnk"
    ) | Where-Object { Test-Path $_ } | Remove-Item -Force -EA 0

    Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "OneDrive" -Force -EA 0
    Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "OneDriveSetup" -Force -EA 0
    Get-ScheduledTask -TaskName "*OneDrive*" -EA 0 | Unregister-ScheduledTask -Confirm:$false -EA 0

    # Удаление иконки OneDrive из боковой панели Проводника (с использованием Registry::HKEY_CLASSES_ROOT)
    @(
        "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace\{018D5C66-4533-4307-9B53-224DE2ED1FE6}",
        "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace\DelegateFolders\{018D5C66-4533-4307-9B53-224DE2ED1FE6}",
        "Registry::HKEY_CLASSES_ROOT\CLSID\{018D5C66-4533-4307-9B53-224DE2ED1FE6}",
        "Registry::HKEY_CLASSES_ROOT\Wow6432Node\CLSID\{018D5C66-4533-4307-9B53-224DE2ED1FE6}"
    ) | Where-Object { Test-Path $_ } | Remove-Item -Recurse -Force -EA 0

    # Блокировка OneDrive через групповую политику
    $odPolicy = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\OneDrive"
    if (-not (Test-Path $odPolicy)) { New-Item -Path $odPolicy -Force -EA 0 | Out-Null }
    Set-ItemProperty -Path $odPolicy -Name "DisableFileSyncNGSC" -Value 1 -Type DWord -Force -EA 0

    if ($uninstalled) {
        Write-Host "  OneDrive успешно удален и заблокирован." -ForegroundColor Green
    } else {
        Write-Host "  OneDrive не найден (остаточные хвосты и иконка в Проводнике очищены)." -ForegroundColor Gray
    }
} catch {
    Write-Warning "Ошибка удаления OneDrive: $_"
}

# 5. Отключение удаленного доступа
Write-Host "`nШаг 5: Отключение удаленного доступа..." -ForegroundColor Cyan
try {
    foreach ($raPath in @("HKLM:\System\CurrentControlSet\Control\Remote Assistance", "HKLM:\System\CurrentControlSet\Control\Terminal Server")) {
        if (-not (Test-Path $raPath)) { New-Item -Path $raPath -Force -EA 0 | Out-Null }
    }
    Set-ItemProperty "HKLM:\System\CurrentControlSet\Control\Remote Assistance" "fAllowToGetHelp" 0 -Type DWord -Force -EA 0
    Set-ItemProperty "HKLM:\System\CurrentControlSet\Control\Remote Assistance" "fAllowFullControl" 0 -Type DWord -Force -EA 0
    Set-ItemProperty "HKLM:\System\CurrentControlSet\Control\Terminal Server" "fDenyTSConnections" 1 -Type DWord -Force -EA 0
    "SessionEnv", "TermService", "UmRdpService" | ForEach-Object {
        Stop-Service $_ -Force -EA 0
        Set-Service $_ -StartupType Disabled -EA 0
    }
    Get-WindowsCapability -Online -EA 0 | Where-Object { $_.Name -like "*QuickAssist*" -and $_.State -eq "Installed" } | ForEach-Object {
        Remove-WindowsCapability -Online -Name $_.Name -EA 0 | Out-Null
    }
    Write-Host "  Удаленный доступ успешно отключен." -ForegroundColor Green
} catch {
    Write-Warning "Ошибка: $_"
}

# 6. Остановка и отключение служб Xbox и Gaming Services
Write-Host "`nШаг 6: Остановка и отключение служб Xbox и Gaming Services..." -ForegroundColor Cyan
Stop-Process -Name "GameBar", "GameBarFTServer", "bcastdvr" -Force -EA 0

$XboxServices = @(
    "XblAuthManager",      # Xbox Live Auth Manager
    "XblGameSave",         # Xbox Live Game Save
    "XboxNetApiSvc",       # Xbox Live Networking Service
    "XboxGipSvc",          # Xbox Accessory Management Service
    "GamingServices",      # Игровые службы Microsoft (Gaming Services)
    "GamingServicesNet",   # Игровые службы сети
    "BcastDVRUserService"  # Пользовательская служба записи и трансляции игр
)

foreach ($svc in $XboxServices) {
    if (Get-Service $svc -ErrorAction SilentlyContinue) {
        Write-Host "  Остановка и отключение службы: $svc" -ForegroundColor Yellow
        Stop-Service $svc -Force -EA SilentlyContinue
        Set-Service $svc -StartupType Disabled -EA SilentlyContinue
        Set-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Services\$svc" -Name "Start" -Value 4 -Type DWord -Force -EA SilentlyContinue
    }
}

# 7. Настройка параметров Game DVR, Game Bar и подавление всплывающего окна ms-gamebar
Write-Host "`nШаг 7: Настройка Game DVR и Game Bar в реестре..." -ForegroundColor Cyan
try {
    # Создание разделов реестра при их отсутствии
    $GameConfigKey = "HKCU:\System\GameConfigStore"
    $GameDVRPolicy = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\GameDVR"
    $GameDVRKey    = "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\GameDVR"
    $GameBarKey    = "HKCU:\Software\Microsoft\GameBar"

    foreach ($k in @($GameConfigKey, $GameDVRPolicy, $GameDVRKey, $GameBarKey)) {
        if (-not (Test-Path $k)) { New-Item -Path $k -Force -EA 0 | Out-Null }
    }

    # Отключение игрового режима DVR (Game DVR)
    Set-ItemProperty -Path $GameConfigKey -Name "GameDVR_Enabled" -Value 0 -Type DWord -Force -EA 0
    Set-ItemProperty -Path $GameDVRPolicy -Name "AllowGameDVR" -Value 0 -Type DWord -Force -EA 0

    # Отключение панели Game Bar и авто-режима
    Set-ItemProperty -Path $GameDVRKey -Name "AppCaptureEnabled" -Value 0 -Type DWord -Force -EA 0
    Set-ItemProperty -Path $GameBarKey -Name "AllowAutoGameMode" -Value 0 -Type DWord -Force -EA 0
    Set-ItemProperty -Path $GameBarKey -Name "AutoGameModeEnabled" -Value 0 -Type DWord -Force -EA 0
    Set-ItemProperty -Path $GameBarKey -Name "UseNexusForGameBarEnabled" -Value 0 -Type DWord -Force -EA 0
    Set-ItemProperty -Path $GameBarKey -Name "ShowStartupPanel" -Value 0 -Type DWord -Force -EA 0

    # Перехват протоколов ms-gamebar и ms-gamebarservices (чтобы игры не выдавали ошибку "Вам понадобится новое приложение ms-gamebar")
    foreach ($proto in @("ms-gamebar", "ms-gamebarservices")) {
        foreach ($root in @("HKCU:\Software\Classes", "Registry::HKEY_CLASSES_ROOT")) {
            $pKey = "$root\$proto"
            $cmdKey = "$pKey\shell\open\command"
            if (-not (Test-Path $cmdKey)) { New-Item -Path $cmdKey -Force -EA 0 | Out-Null }
            Set-ItemProperty -Path $pKey -Name "(Default)" -Value "URL:$proto" -Force -EA 0
            Set-ItemProperty -Path $pKey -Name "URL Protocol" -Value "" -Force -EA 0
            Set-ItemProperty -Path $pKey -Name "NoOpenWith" -Value "" -Force -EA 0
            Set-ItemProperty -Path $cmdKey -Name "(Default)" -Value "`"$env:SystemRoot\System32\systray.exe`"" -Force -EA 0
        }
    }

    Write-Host "  Game DVR, Game Bar и заглушка ms-gamebar успешно настроены." -ForegroundColor Green
} catch {
    Write-Warning "Не удалось настроить параметры для Game DVR: $_"
}

Write-Host "`n--- ОЧИСТКА ЗАВЕРШЕНА ---" -ForegroundColor Green