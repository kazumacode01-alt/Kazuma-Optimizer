# =====================================================================
#  Каталог: разделы меню и общие вспомогательные функции твиков.
#  Сами твики описаны в файлах Tweaks\*.ps1 (порядок в меню = порядок в файле).
#
#  Поля твика (Add-KzTweak):
#    Id, Section, Title, Description  — обязательные/основные
#    Kind      Tweak | Action | Tool  (Action — однократное действие без отката,
#                                       Tool — запуск инструмента/скрипта)
#    Impact    Высокое | Среднее | Низкое — ожидаемое влияние на игру
#    Tags      'Защита' (снижает защиту), 'Необратимо', 'Функции' (что-то перестанет работать)
#    Requires  Win11, NVIDIA, Steam, CS2, SafeMode, NotSafeMode, Ram16
#    Registry  записи KReg для простого твика
#    Choices   варианты: @{ Key; Label; Short; Recommended; Registry; Apply }
#    DefaultChoice  ключ варианта, совпадающего с Windows по умолчанию
#    Apply / Revert / RevertDefault / Status / Note — scriptblock'и
#    Reboot, RestartExplorer, NoRevert — флаги
# =====================================================================

Add-KzSection 'game'      'Игра и задержки'                 'FSE, Game Bar, HAGS, планировщик, таймер, MMCSS, мышь, CS2, профиль NVIDIA и Steam.'
Add-KzSection 'system'    'Питание, память и устройства'    'План электропитания, энергосбережение устройств, Affinity и MSI, память и файл подкачки.'
Add-KzSection 'network'   'Сеть'                            'Сетевая карта без энергосбережения, Interrupt Moderation, сетевой стек и исправление статуса сети.'
Add-KzSection 'security'  'Защита и обновления'             'Защитник, обновления Windows и драйверов, VBS/HVCI, Spectre, UAC, SmartScreen, BitLocker. Здесь FPS покупается ценой защиты.'
Add-KzSection 'privacy'   'Конфиденциальность и фон'        'Телеметрия, Copilot и Recall, реклама, фоновые приложения и уведомления — меньше лишней работы в фоне.'
Add-KzSection 'interface' 'Интерфейс, время и язык'         'Визуальные эффекты, отклик меню и клавиатуры, панель задач, Проводник, время и раскладки.'
Add-KzSection 'apps'      'Приложения и службы'             'Службы, удаление встроенных приложений, скачивание программ, Autoruns.'

# ---------------------------------------------------------------------
#  Общие помощники
# ---------------------------------------------------------------------

# Изменение одного параметра в строке DirectXUserGlobalSettings ("Name=Value;Name2=Value2;")
function Set-KzDxGlobalSetting([string]$Name, $Value) {
    $p = 'HKCU:\Software\Microsoft\DirectX\UserGpuPreferences'
    $cur = [string](Get-KzRegData $p 'DirectXUserGlobalSettings' '')
    $parts = @($cur -split ';' | Where-Object { $_ -and ($_ -notmatch ('^' + [regex]::Escape($Name) + '=')) })
    if ($null -ne $Value) { $parts += "$Name=$Value" }
    if ($parts.Count -eq 0) { Remove-KzReg $p 'DirectXUserGlobalSettings' }
    else { Set-KzReg $p 'DirectXUserGlobalSettings' (($parts -join ';') + ';') 'String' }
}

function Get-KzDxGlobalSetting([string]$Name) {
    $cur = [string](Get-KzRegData 'HKCU:\Software\Microsoft\DirectX\UserGpuPreferences' 'DirectXUserGlobalSettings' '')
    foreach ($p in ($cur -split ';')) { if ($p -match ('^' + [regex]::Escape($Name) + '=(.*)$')) { return $Matches[1] } }
    return $null
}

# Применить к «живой» системе настройки мыши из реестра (без выхода из системы)
function Update-KzMouseLive {
    $m = 'HKCU:\Control Panel\Mouse'
    $t1 = [int](Get-KzRegData $m 'MouseThreshold1' '6')
    $t2 = [int](Get-KzRegData $m 'MouseThreshold2' '10')
    $sp = [int](Get-KzRegData $m 'MouseSpeed' '1')
    $sens = [int](Get-KzRegData $m 'MouseSensitivity' '10')
    Invoke-KzAction 'Применение настроек мыши (SystemParametersInfo)' {
        [void][KzNative]::SystemParametersInfo(0x0004, 0, [int[]]@($t1, $t2, $sp), 2)
        [void][KzNative]::SystemParametersInfo(0x0071, 0, [IntPtr]$sens, 2)
    }
}

function Stop-KzSteam {
    $steamExe = Join-Path $script:KzSys.SteamPath 'steam.exe'
    Invoke-KzAction 'Закрытие Steam' {
        if (Get-Process steam -ErrorAction SilentlyContinue) {
            Write-Host '  Закрываю Steam, чтобы он не перезаписал настройки при выходе...' -ForegroundColor DarkGray
            Start-Process -FilePath $steamExe -ArgumentList '-shutdown' -ErrorAction SilentlyContinue
            $deadline = (Get-Date).AddSeconds(20)
            while ((Get-Process steam -ErrorAction SilentlyContinue) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
            Stop-Process -Name steam, steamwebhelper -Force -ErrorAction SilentlyContinue
            Start-Sleep -Seconds 1
        }
    }
}

# Точечная правка настроек Steam во всех профилях (только нужные ключи; файлы целиком не заменяются)
$script:KzSteamValues = @(
    @{ File = 'config\localconfig.vdf'; Path = @('UserLocalConfigStore', 'system', 'EnableGameOverlay'); On = '0'; Off = '1' }
    @{ File = 'config\localconfig.vdf'; Path = @('UserLocalConfigStore', 'system', 'InGameOverlayScreenshotNotification'); On = '0'; Off = '1' }
    @{ File = 'config\localconfig.vdf'; Path = @('UserLocalConfigStore', 'system', 'InGameOverlayScreenshotPlaySound'); On = '0'; Off = '1' }
    @{ File = 'config\localconfig.vdf'; Path = @('UserLocalConfigStore', 'streaming_v2', 'EnableStreaming'); On = '0'; Off = '1' }
    @{ File = '7\remote\sharedconfig.vdf'; Path = @('UserRoamingConfigStore', 'DisableToastsInGame'); On = '1'; Off = '0' }
)

function Update-KzSteamUserConfigs([bool]$Enable) {
    foreach ($u in (Get-KzSteamUserDirs)) {
        foreach ($file in @($script:KzSteamValues | ForEach-Object { $_.File } | Select-Object -Unique)) {
            $path = Join-Path $u.FullName $file
            $doc = Read-KzVdfFile $path
            if (-not $doc) { continue }
            $changed = $false
            foreach ($v in @($script:KzSteamValues | Where-Object { $_.File -eq $file })) {
                $val = if ($Enable) { $v.On } else { $v.Off }
                if (Set-KzVdfValue $doc.Nodes $v.Path $val) { $changed = $true }
            }
            if (-not $changed) { continue }
            [void](Backup-KzFile $path)
            $text = Get-KzVdfText $doc
            Invoke-KzAction "Steam: $path" { [System.IO.File]::WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding($false))) }
        }
    }
}

function Test-KzSteamUserConfigs {
    $users = @(Get-KzSteamUserDirs)
    if ($users.Count -eq 0) { return $null }
    $doc = Read-KzVdfFile (Join-Path $users[0].FullName 'config\localconfig.vdf')
    if (-not $doc) { return $null }
    return ((Get-KzVdfValue $doc.Nodes @('UserLocalConfigStore', 'system', 'EnableGameOverlay')) -eq '0')
}

# Состояние приложения Appx (без загрузки всего списка пакетов)
function Test-KzAppxInstalled([string]$Name) {
    if ($script:KzMode -eq 'Test') { return $true }
    try { return [bool](Get-AppxPackage -Name $Name -ErrorAction Stop) } catch { return $false }
}

function Get-KzProgramsDir { Join-Path $script:KzRoot 'MyProgramsEXE' }
