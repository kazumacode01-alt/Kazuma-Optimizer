# =====================================================================
#  Сведения о системе (только чтение): ОС, железо, видеокарты, сеть,
#  Steam/CS2, состояние защиты, ожидающая перезагрузка.
# =====================================================================

$script:KzNetClass = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E972-E325-11CE-BFC1-08002bE10318}'
$script:KzGpuClass = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}'
$script:KzNicCache = $null

function Get-KzSubKeyNames([string]$Path) {
    $k = $null
    try { $k = Open-KzRegKey $Path } catch { return @() }
    if (-not $k) { return @() }
    try { return @($k.GetSubKeyNames()) } finally { $k.Close() }
}

function Get-KzValueNames([string]$Path) {
    $k = $null
    try { $k = Open-KzRegKey $Path } catch { return @() }
    if (-not $k) { return @() }
    try { return @($k.GetValueNames()) } finally { $k.Close() }
}

# Раздел существует и администратор может в него писать (часть разделов принадлежит TrustedInstaller).
# Только открывает раздел с правом записи и сразу закрывает — ничего не меняет.
function Test-KzRegWritable([string]$Path) {
    $k = $null
    try { $k = Open-KzRegKey $Path -Write } catch { return $false }
    if (-not $k) { return $false }
    $k.Close()
    return $true
}

# Ryzen X3D с двумя кристаллами (CCD): драйвер AMD паркует CCD без 3D V-Cache, только если
# Игровой режим и Xbox Game Bar включены — по ним он узнаёт, что запущена игра.
function Test-KzDualCcdX3D {
    return ([string]$script:KzSys.CpuName -match '\b(7900X3D|7950X3D|9900X3D|9950X3D)\b')
}

function Initialize-KzSystemInfo {
    if ($script:KzMode -eq 'Test') {
        $script:KzSys = [pscustomobject]@{
            OsName = 'Windows 11 Pro'; DisplayVersion = '25H2'; Build = 26200; Ubr = 1; IsWin11 = $true
            IsAdmin = $true; SafeMode = $false; Computer = 'TEST-PC'; CpuName = 'Test CPU'; LogicalCpus = 16
            RamGB = 32; RamModules = @(); IsLaptop = $false; Gpus = @([pscustomobject]@{ Name = 'NVIDIA Test'; Vendor = 'NVIDIA'; Version = '560.94' })
            HasNvidia = $true; SteamPath = $null; Cs2Path = $null
        }
        return
    }
    $cv = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    $build = [int](Get-KzRegData $cv 'CurrentBuildNumber' (Get-KzRegData $cv 'CurrentBuild' '0'))
    $os = [string](Get-KzRegData $cv 'ProductName' 'Windows')
    if ($build -ge 22000) { $os = $os -replace 'Windows 10', 'Windows 11' }
    $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())

    $ramModules = @()
    try {
        $ramModules = @(Get-CimInstance Win32_PhysicalMemory -ErrorAction Stop | ForEach-Object {
                [pscustomobject]@{ Capacity = [uint64]$_.Capacity; Speed = [int]$_.Speed; Configured = [int]$_.ConfiguredClockSpeed; Type = [int]$_.SMBIOSMemoryType; FormFactor = [int]$_.FormFactor
                    Slot = (([string]$_.BankLabel + ' ' + [string]$_.DeviceLocator).Trim()) }
            })
    } catch { }
    $ramBytes = 0
    foreach ($m in $ramModules) { $ramBytes += $m.Capacity }
    if ($ramBytes -eq 0) {
        try { $ramBytes = [uint64](Get-CimInstance Win32_ComputerSystem -ErrorAction Stop).TotalPhysicalMemory } catch { }
    }

    $isLaptop = $false
    try {
        $ch = @((Get-CimInstance Win32_SystemEnclosure -ErrorAction Stop).ChassisTypes)
        foreach ($c in $ch) { if ($c -in @(8, 9, 10, 11, 12, 14, 18, 21, 30, 31, 32)) { $isLaptop = $true } }
        if (-not $isLaptop -and (Get-CimInstance Win32_Battery -ErrorAction SilentlyContinue)) { $isLaptop = $true }
    } catch { }

    $gpus = Get-KzGpuList
    $steam = Get-KzSteamPath
    $script:KzSys = [pscustomobject]@{
        OsName         = $os
        DisplayVersion = [string](Get-KzRegData $cv 'DisplayVersion' (Get-KzRegData $cv 'ReleaseId' ''))
        Build          = $build
        Ubr            = [int](Get-KzRegData $cv 'UBR' 0)
        IsWin11        = ($build -ge 22000)
        IsAdmin        = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
        SafeMode       = (Test-KzRegKey 'HKLM:\SYSTEM\CurrentControlSet\Control\SafeBoot\Option')
        Computer       = $env:COMPUTERNAME
        CpuName        = ([string](Get-KzRegData 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0' 'ProcessorNameString' '')).Trim() -replace '\s{2,}', ' '
        LogicalCpus    = [Environment]::ProcessorCount
        RamGB          = [Math]::Round($ramBytes / 1GB)
        RamModules     = $ramModules
        IsLaptop       = $isLaptop
        Gpus           = $gpus
        HasNvidia      = [bool](@($gpus | Where-Object { $_.Vendor -eq 'NVIDIA' }).Count)
        SteamPath      = $steam
        Cs2Path        = (Get-KzCs2Path $steam)
    }
}

function Get-KzGpuList {
    $list = @()
    foreach ($sub in (Get-KzSubKeyNames $script:KzGpuClass)) {
        if ($sub -notmatch '^\d{4}$') { continue }
        $p = "$script:KzGpuClass\$sub"
        $name = [string](Get-KzRegData $p 'DriverDesc' '')
        $match = [string](Get-KzRegData $p 'MatchingDeviceId' '')
        if (-not $name -or $name -match 'Basic Display|Basic Render|Remote|Virtual|Parsec|Meta Virtual') { continue }
        $vendor = switch -Regex ($match) {
            'VEN_10DE' { 'NVIDIA' } 'VEN_1002' { 'AMD' } 'VEN_8086' { 'Intel' } default { 'Другое' }
        }
        $ver = [string](Get-KzRegData $p 'DriverVersion' '')
        if ($vendor -eq 'NVIDIA' -and $ver -match '^\d+\.\d+\.(\d+)\.(\d+)$') {
            $digits = ([int]$Matches[1] % 10).ToString() + ([int]$Matches[2]).ToString('D4')
            $ver = $digits.Substring(0, 3) + '.' + $digits.Substring(3)
        }
        $list += [pscustomobject]@{ Name = $name; Vendor = $vendor; Version = $ver }
    }
    return $list
}

# ---------------------------------------------------------------------
#  Steam и CS2
# ---------------------------------------------------------------------
function Get-KzSteamPath {
    foreach ($src in @(@('HKCU:\Software\Valve\Steam', 'SteamPath'), @('HKLM:\SOFTWARE\WOW6432Node\Valve\Steam', 'InstallPath'), @('HKLM:\SOFTWARE\Valve\Steam', 'InstallPath'))) {
        $p = [string](Get-KzRegData $src[0] $src[1] '')
        if ($p) {
            $p = $p -replace '/', '\'
            if (Test-Path -LiteralPath (Join-Path $p 'steam.exe')) { return $p }
        }
    }
    foreach ($p in @("${env:ProgramFiles(x86)}\Steam", "$env:ProgramFiles\Steam")) {
        if (Test-Path -LiteralPath (Join-Path $p 'steam.exe')) { return $p }
    }
    return $null
}

# Библиотеки Steam (папки, где лежит steamapps). Библиотека с CS2 (appid 730) — первой.
function Get-KzSteamLibraries([string]$SteamPath) {
    if (-not $SteamPath) { return @() }
    $libs = @($SteamPath)
    $lf = Read-KzVdfFile (Join-Path $SteamPath 'steamapps\libraryfolders.vdf')
    if ($lf) {
        $root = Find-KzVdfNode $lf.Nodes @('libraryfolders')
        if ($root -and $root.Children) {
            foreach ($lib in $root.Children) {
                if (-not $lib.Children) { continue }
                $path = $null; $has730 = $false
                foreach ($n in $lib.Children) {
                    if ($n.Key -ieq 'path') { $path = ConvertFrom-KzVdfString $n.Value }
                    if ($n.Key -ieq 'apps' -and $n.Children) { foreach ($a in $n.Children) { if ($a.Key -eq '730') { $has730 = $true } } }
                }
                if ($path) { if ($has730) { $libs = @($path) + $libs } else { $libs += $path } }
            }
        }
    }
    # Пути без учёта регистра: SteamPath в реестре обычно в нижнем регистре, а в libraryfolders.vdf — как на диске
    $seen = @{}
    $out = @()
    foreach ($l in $libs) {
        $p = ([string]$l).TrimEnd('\')
        if (-not $p -or $seen.ContainsKey($p.ToLowerInvariant())) { continue }
        $seen[$p.ToLowerInvariant()] = $true
        $out += $p
    }
    return $out
}

function Get-KzCs2Path([string]$SteamPath) {
    if (-not $SteamPath) { return $null }
    $libs = @(Get-KzSteamLibraries $SteamPath)
    foreach ($lib in $libs) {
        $dir = 'Counter-Strike Global Offensive'
        $acf = Read-KzVdfFile (Join-Path $lib 'steamapps\appmanifest_730.acf')
        if ($acf) {
            $d = Get-KzVdfValue $acf.Nodes @('AppState', 'installdir')
            if ($d) { $dir = $d }
        }
        $exe = Join-Path $lib "steamapps\common\$dir\game\bin\win64\cs2.exe"
        if (Test-Path -LiteralPath $exe) { return $exe }
    }
    return $null
}

function Get-KzSteamUserDirs {
    $s = $script:KzSys.SteamPath
    if (-not $s) { return @() }
    $ud = Join-Path $s 'userdata'
    if (-not (Test-Path -LiteralPath $ud)) { return @() }
    return @(Get-ChildItem -LiteralPath $ud -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^\d+$' -and $_.Name -ne '0' })
}

# ---------------------------------------------------------------------
#  Сетевые адаптеры
# ---------------------------------------------------------------------
function Get-KzNicDriverModel([string]$DriverPath) {
    if (-not $DriverPath -or -not (Test-Path -LiteralPath $DriverPath)) { return 'NDIS' }
    try {
        $fs = [System.IO.File]::Open($DriverPath, 'Open', 'Read', 'ReadWrite')
        try {
            $len = [int][Math]::Min($fs.Length, 2MB)
            $buf = New-Object byte[] $len
            [void]$fs.Read($buf, 0, $len)
        } finally { $fs.Dispose() }
        $ascii = [System.Text.Encoding]::ASCII.GetString($buf)
        if ($ascii.IndexOf('NetAdapter', [StringComparison]::OrdinalIgnoreCase) -ge 0) { return 'NetAdapterCx' }
        $uni = [System.Text.Encoding]::Unicode.GetString($buf)
        if ($uni.IndexOf('NetAdapterCx', [StringComparison]::OrdinalIgnoreCase) -ge 0) { return 'NetAdapterCx' }
    } catch { }
    return 'NDIS'
}

function Resolve-KzDriverPath([string]$Path, [string]$FileName) {
    $p = $Path
    if ($p) {
        $p = $p -replace '^\\SystemRoot', $env:SystemRoot -replace '^\\\?\?\\', '' -replace '%SystemRoot%', $env:SystemRoot
        if ($p -match '^(?i)system32\\') { $p = Join-Path $env:SystemRoot $p }
        if (Test-Path -LiteralPath $p) { return $p }
    }
    if ($FileName) {
        $p = Join-Path $env:SystemRoot "System32\drivers\$FileName"
        if (Test-Path -LiteralPath $p) { return $p }
    }
    return $null
}

function Get-KzNicList {
    if ($null -ne $script:KzNicCache) { return $script:KzNicCache }
    $list = @()
    if ($script:KzMode -eq 'Test') {
        $list = @([pscustomobject]@{ Name = 'Ethernet'; Up = $true; Description = 'Test NIC'; Model = 'NetAdapterCx'; Guid = '{TEST}' })
    } else {
        try {
            foreach ($a in @(Get-NetAdapter -Physical -ErrorAction Stop)) {
                $drv = Resolve-KzDriverPath ([string]$a.DriverName) ([string]$a.DriverFileName)
                $list += [pscustomobject]@{
                    Name = $a.Name; Up = ($a.Status -eq 'Up'); Description = $a.InterfaceDescription
                    Model = (Get-KzNicDriverModel $drv); Guid = [string]$a.InterfaceGuid
                }
            }
        } catch { }
    }
    $script:KzNicCache = $list
    return $list
}

# Рекомендация автора LLC: MMCSS выключать при драйвере NetAdapterCx, оставлять при NDIS
function Get-KzMmcssRecommendation {
    $nics = @(Get-KzNicList)
    $active = @($nics | Where-Object { $_.Up })
    if ($active.Count -eq 0) { $active = $nics }
    if ($active.Count -eq 0) { return [pscustomobject]@{ Choice = 'on'; Reason = 'сетевые адаптеры не найдены — MMCSS оставляем' } }
    $ndis = @($active | Where-Object { $_.Model -eq 'NDIS' })
    if ($ndis.Count -gt 0) {
        return [pscustomobject]@{ Choice = 'on'; Reason = "драйвер NDIS ($($ndis[0].Description)) — MMCSS нужна" }
    }
    return [pscustomobject]@{ Choice = 'off'; Reason = "драйвер NetAdapterCx ($($active[0].Description)) — MMCSS можно выключить" }
}

# Разделы реестра физических сетевых адаптеров (класс сетевых устройств)
function Get-KzNicClassKeys {
    $res = @()
    foreach ($sub in (Get-KzSubKeyNames $script:KzNetClass)) {
        if ($sub -notmatch '^\d{4}$') { continue }
        $p = "$script:KzNetClass\$sub"
        $desc = [string](Get-KzRegData $p 'DriverDesc' '')
        $char = Get-KzRegData $p 'Characteristics' $null
        if (-not $desc -or $null -eq $char) { continue }
        if ((([uint32]$char) -band 4) -ne 4) { continue }
        if ($desc -match 'Bluetooth|Virtual|Hyper-V|VPN|TAP-|WAN Miniport|Loopback|Kernel Debug|Wintun|WireGuard|VMware|VirtualBox') { continue }
        $res += [pscustomobject]@{ Path = $p; Description = $desc; Guid = [string](Get-KzRegData $p 'NetCfgInstanceId' '') }
    }
    return $res
}

# Ключевое слово драйвера поддерживается, если есть его описание в ndi\params или уже задано значение
function Test-KzNicKeyword([string]$ClassKey, [string]$Keyword) {
    if (Test-KzRegKey "$ClassKey\Ndi\Params\$Keyword") { return $true }
    return (Get-KzRegValue $ClassKey $Keyword).Exists
}

# ---------------------------------------------------------------------
#  Защита, обновления, перезагрузка
# ---------------------------------------------------------------------
function Get-KzProtectionInfo {
    $def = Get-KzServiceConfig 'WinDefend'
    $defender = if (-not $def) { 'нет' } elseif ($def.Start -eq 4) { 'выкл' } else { 'вкл' }

    $pol = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'
    $lua = Get-KzRegData $pol 'EnableLUA' 1
    $cpba = Get-KzRegData $pol 'ConsentPromptBehaviorAdmin' 5
    $uac = if ([int]$lua -eq 0) { 'выкл' } elseif ([int]$cpba -eq 0) { 'без запросов' } else { 'вкл' }

    $dg = 'HKLM:\SYSTEM\CurrentControlSet\Control\DeviceGuard'
    $vbsOn = [int](Get-KzRegData $dg 'EnableVirtualizationBasedSecurity' 0) -eq 1
    $hvciOn = [int](Get-KzRegData "$dg\Scenarios\HypervisorEnforcedCodeIntegrity" 'Enabled' 0) -eq 1
    $vbs = if (-not $vbsOn) { 'выкл' } elseif ($hvciOn) { 'вкл + HVCI' } else { 'вкл, HVCI выкл' }

    $fso = Get-KzRegValue 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management' 'FeatureSettingsOverride'
    $spectre = if ($fso.Exists -and (([uint32]$fso.Value) -band 3) -eq 3) { 'выкл' } else { 'вкл' }

    [pscustomobject]@{ Defender = $defender; Uac = $uac; Vbs = $vbs; Spectre = $spectre; Updates = (Get-KzUpdatesState) }
}

function Get-KzUpdatesState {
    $wu = [string](Get-KzRegData 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate' 'WUServer' '')
    if ($wu -eq 'http://localhost' -or (Test-Path -LiteralPath "$env:SystemRoot\System32\WaaSMedicSvc.dll.wublocker.bak")) { return 'заблокированы' }
    if ([int](Get-KzRegData 'HKLM:\SOFTWARE\WUBlocker' 'ManualUpdateMode' 0) -eq 1) { return 'вручную' }
    return 'авто'
}

function Test-KzPendingReboot {
    if ($script:KzRebootNeeded) { return $true }
    if ($script:KzMode -eq 'Test') { return $false }
    if (Test-KzRegKey 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending') { return $true }
    if (Test-KzRegKey 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired') { return $true }
    return $false
}

function Get-KzActivePowerScheme {
    $base = 'HKLM:\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes'
    $guid = [string](Get-KzRegData $base 'ActivePowerScheme' '')
    $name = ''
    if ($guid) { $name = [string](Get-KzRegData "$base\$guid" 'FriendlyName' '') }
    if ($name -match '^@') {
        switch ($guid) {
            '381b4222-f694-41f0-9685-ff5bb260df2e' { $name = 'Сбалансированная' }
            '8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c' { $name = 'Высокая производительность' }
            'a1841308-3541-4fab-bc81-f71556f20b4a' { $name = 'Экономия энергии' }
            'e9a42b02-d5df-448d-aa00-03f14749eb61' { $name = 'Максимальная производительность' }
            default { $name = 'Схема ' + $guid.Substring(0, 8) }
        }
    }
    [pscustomobject]@{ Guid = $guid; Name = $name }
}
