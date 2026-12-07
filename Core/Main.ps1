# =====================================================================
#  Kazuma Optimizer — точка входа PowerShell (запускается из Start.bat)
#
#  -Preview   режим «только чтение»: рисует основные экраны в stdout и выходит.
#             Ничего не меняет в системе — для проверки интерфейса.
# =====================================================================
param(
    [switch]$Preview,
    [int]$Width = 110,
    [int]$Height = 34,
    [switch]$NoColor
)

$ErrorActionPreference = 'Continue'
Set-StrictMode -Off
$KzRootDir = Split-Path -Parent $PSScriptRoot

. (Join-Path $PSScriptRoot 'Engine.ps1')
. (Join-Path $PSScriptRoot 'Vdf.ps1')
. (Join-Path $PSScriptRoot 'System.ps1')
. (Join-Path $PSScriptRoot 'UI.ps1')
. (Join-Path $PSScriptRoot 'Screens.ps1')
. (Join-Path $PSScriptRoot 'Diagnostics.ps1')

if (-not $Preview) {
    $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        Write-Host 'Нужны права администратора — перезапуск...' -ForegroundColor Yellow
        Start-Process -FilePath 'powershell.exe' -Verb RunAs -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File "' + $PSCommandPath + '"')
        exit
    }
}

$mode = if ($Preview) { 'ReadOnly' } else { 'Live' }
Initialize-KzEngine -Mode $mode -Root $KzRootDir
Initialize-KzSystemInfo

# Каталог загружается в область скрипта, чтобы функции из файлов Tweaks были доступны всем экранам
foreach ($kzFile in @('Catalog', 'Gaming', 'System', 'Network', 'Security', 'Privacy', 'Interface', 'Apps', 'Profiles')) {
    . (Join-Path $KzRootDir "Tweaks\$kzFile.ps1")
}

if ($Preview) {
    $script:KzUi.Preview = $true
    $script:KzUi.VT = -not $NoColor
    $script:KzUi.Width = $Width
    $script:KzUi.Height = $Height
    Show-KzMainMenu
    Show-KzProfileChecklist $script:KzProfiles[0]
    foreach ($sec in $script:KzSections) { Show-KzSection $sec }
    foreach ($id in @('game.mmcss', 'net.adapter', 'sec.defender')) {
        $t = Get-KzTweak $id
        $secTitle = ($script:KzSections | Where-Object { $_.Id -eq $t.Section } | Select-Object -First 1).Title
        Show-KzTweak $t @('Главное меню', $secTitle)
    }
    Show-KzDiagnostics
    Show-KzRollback
    [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
    foreach ($l in $script:KzUi.PreviewOut) { [Console]::Out.WriteLine($l) }
    return
}

Write-KzLog "Запуск Kazuma Optimizer $($script:KzVersion): $($script:KzSys.OsName) $($script:KzSys.DisplayVersion) ($($script:KzSys.Build).$($script:KzSys.Ubr))" 'INFO'
try {
    # Цвета ANSI для дочерних скриптов (таблица служб и др.)
    if ((Get-KzRegData 'HKCU:\Console' 'VirtualTerminalLevel' 0) -ne 1) { Set-KzReg 'HKCU:\Console' 'VirtualTerminalLevel' 1 }
    # Игровой сеанс CS2 прервался (окно закрыли посреди игры) — возвращаем его временные настройки
    if ((Get-KzFlag 'GameSession') -and -not (Get-Process cs2 -ErrorAction SilentlyContinue)) {
        try { [void](Restore-KzGameSession) } catch { Write-KzLog "Игровой сеанс: не удалось вернуть настройки: $($_.Exception.Message)" 'ERR' }
    }
    Initialize-KzConsole
    Show-KzMainMenu
} catch {
    Restore-KzConsole
    Write-Host ''
    Write-Host "  Критическая ошибка: $($_.Exception.Message)" -ForegroundColor Red
    Write-Host "  $($_.ScriptStackTrace)" -ForegroundColor DarkGray
    Write-KzLog "FATAL: $($_.Exception.Message) | $($_.ScriptStackTrace)" 'ERR'
    Write-Host ''
    Read-Host '  Нажмите Enter для выхода'
} finally {
    Restore-KzConsole
}
