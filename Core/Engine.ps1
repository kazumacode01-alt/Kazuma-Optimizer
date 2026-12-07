# =====================================================================
#  Kazuma Optimizer — ядро
#  Режимы работы, журнал, примитивы изменений системы, резервные копии
#  исходных значений и выполнение твиков (применение / откат / статус).
#
#  ПРАВИЛО: любые изменения системы делаются ТОЛЬКО функциями этого файла
#  (Set-KzReg, Remove-KzReg, Set-KzServiceStart, Set-KzBcd, Set-KzTaskEnabled,
#  Invoke-KzExternal, Invoke-KzAction, Invoke-KzScript ...).
#  Тест Tests\Run-Tests.ps1 проверяет это правило по AST.
# =====================================================================

$script:KzVersion         = '2.1.0'
$script:KzMode            = 'Live'      # Live | ReadOnly | Test
$script:KzRoot            = $null
$script:KzDataDir         = $null
$script:KzState           = $null
$script:KzContext         = $null       # запись резервной копии текущего твика
$script:KzRebootNeeded    = $false
$script:KzExplorerPending = $false
$script:KzRebootNow       = $false       # действие требует перезагрузки прямо сейчас (Безопасный режим)
$script:KzTestRoot        = 'Software\KazumaOptimizer.Test'
$script:KzTestCalls       = New-Object System.Collections.Generic.List[string]
$script:KzTestFakes       = @{}
$script:KzBcdCache        = $null
$script:KzStatusCache     = @{}
$script:KzTweaks          = New-Object System.Collections.Generic.List[object]
$script:KzSections        = New-Object System.Collections.Generic.List[object]
$script:KzProfiles        = New-Object System.Collections.Generic.List[object]
$script:KzSys             = $null
$script:KzDelete          = '<delete>'

# Команды, разрешённые в режиме «только чтение» (предпросмотр, диагностика)
$script:KzReadOnlyAllow = @(
    '^bcdedit /enum\b',
    '^powercfg (/|-)(getactivescheme|list|l|query|q|qh|aliases|a)\b',
    '^sc (query|qc|queryex)\b',
    '^fsutil behavior query\b',
    '^schtasks /query\b',
    '^nvidia-smi (--query-gpu=|-q\b)',
    '^netsh wlan show interfaces$'
)

# ---------------------------------------------------------------------
#  Инициализация и журнал
# ---------------------------------------------------------------------
function Initialize-KzEngine {
    param(
        [ValidateSet('Live', 'ReadOnly', 'Test')][string]$Mode = 'Live',
        [Parameter(Mandatory)][string]$Root,
        [string]$DataDir
    )
    $script:KzMode = $Mode
    $script:KzRoot = $Root
    if (-not $DataDir) { $DataDir = Join-Path $env:ProgramData 'KazumaOptimizer' }
    $script:KzDataDir = $DataDir
    if ($Mode -ne 'ReadOnly') {
        foreach ($d in @($DataDir, (Join-Path $DataDir 'Logs'), (Join-Path $DataDir 'Backup'))) {
            if (-not (Test-Path -LiteralPath $d)) { [void](New-Item -ItemType Directory -Path $d -Force) }
        }
    }
    $script:KzState = Read-KzState
    $script:KzTestCalls.Clear()
    $script:KzRebootNeeded = $false
    $script:KzExplorerPending = $false
    $script:KzRebootNow = $false
    Clear-KzStatusCache
}

function Write-KzLog {
    param([string]$Message, [ValidateSet('INFO', 'OK', 'WARN', 'ERR', 'ACT')][string]$Level = 'INFO')
    if ($script:KzMode -eq 'ReadOnly' -or -not $script:KzDataDir) { return }
    $line = '{0} [{1}] {2}' -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $Level, $Message
    try {
        $file = Join-Path $script:KzDataDir ('Logs\' + (Get-Date -Format 'yyyy-MM-dd') + '.log')
        [System.IO.File]::AppendAllText($file, $line + "`r`n", (New-Object System.Text.UTF8Encoding($false)))
    } catch { }
}

function Get-KzLogFile {
    if (-not $script:KzDataDir) { return $null }
    $dir = Join-Path $script:KzDataDir 'Logs'
    if (-not (Test-Path -LiteralPath $dir)) { return $null }
    Get-ChildItem -LiteralPath $dir -Filter '*.log' -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending | Select-Object -First 1
}

function Assert-KzWritable([string]$What) {
    if ($script:KzMode -eq 'ReadOnly') { throw "Режим «только чтение»: изменение запрещено ($What)" }
}

# ---------------------------------------------------------------------
#  Реестр: пути, чтение, нормализация значений
# ---------------------------------------------------------------------
function Get-KzRegLocation([string]$Path) {
    $p = $Path -replace '^Registry::', ''
    if ($p -notmatch '^([A-Za-z_]+):?\\(.+)$') { throw "Неверный путь реестра: $Path" }
    $hive = switch ($Matches[1].ToUpperInvariant()) {
        'HKLM' { 'HKLM' } 'HKEY_LOCAL_MACHINE' { 'HKLM' }
        'HKCU' { 'HKCU' } 'HKEY_CURRENT_USER' { 'HKCU' }
        'HKU'  { 'HKU' }  'HKEY_USERS' { 'HKU' }
        default { $null }
    }
    if (-not $hive) { throw "Неподдерживаемый раздел реестра: $Path" }
    $sub = $Matches[2].TrimEnd('\')
    [pscustomobject]@{ Hive = $hive; SubKey = $sub; Display = "$hive\$sub" }
}

function Get-KzPhysicalLocation($Loc) {
    if ($script:KzMode -eq 'Test') {
        return [pscustomobject]@{
            Hive = 'HKCU'; SubKey = "$($script:KzTestRoot)\$($Loc.Hive)\$($Loc.SubKey)"; Display = $Loc.Display
        }
    }
    return $Loc
}

function Open-KzBaseKey([string]$Hive) {
    $h = switch ($Hive) {
        'HKLM' { [Microsoft.Win32.RegistryHive]::LocalMachine }
        'HKCU' { [Microsoft.Win32.RegistryHive]::CurrentUser }
        'HKU'  { [Microsoft.Win32.RegistryHive]::Users }
    }
    [Microsoft.Win32.RegistryKey]::OpenBaseKey($h, [Microsoft.Win32.RegistryView]::Registry64)
}

function Assert-KzSandbox($Phys, [string]$Path) {
    if ($script:KzMode -ne 'Test') { return }
    if ($Phys.Hive -ne 'HKCU' -or -not $Phys.SubKey.StartsWith($script:KzTestRoot + '\', [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "Тест: запись вне песочницы запрещена: $Path"
    }
}

function Open-KzRegKey {
    param([string]$Path, [switch]$Write, [switch]$Create)
    $phys = Get-KzPhysicalLocation (Get-KzRegLocation $Path)
    if ($Write -or $Create) { Assert-KzSandbox $phys $Path }
    $base = Open-KzBaseKey $phys.Hive
    if ($Create) { return $base.CreateSubKey($phys.SubKey) }
    return $base.OpenSubKey($phys.SubKey, [bool]$Write)
}

function Test-KzRegKey([string]$Path) {
    $k = $null
    try { $k = Open-KzRegKey $Path } catch { return $false }
    if ($k) { $k.Close(); return $true }
    return $false
}

function ConvertTo-KzUInt32($v) {
    if ($v -is [string]) {
        if ($v -match '^0x([0-9a-fA-F]+)$') { return [Convert]::ToUInt32($Matches[1], 16) }
        return [uint32]::Parse($v)
    }
    $d = [decimal]$v
    if ($d -lt 0) { return [uint32]([decimal]4294967296 + $d) }
    return [uint32]$d
}

# Сырое значение из реестра -> нормализованное (пригодное для JSON и сравнения)
function ConvertFrom-KzRawValue([string]$Kind, $Raw) {
    switch ($Kind) {
        'DWord'       { return [BitConverter]::ToUInt32([BitConverter]::GetBytes([int32]$Raw), 0) }
        'QWord'       { return ([BitConverter]::ToUInt64([BitConverter]::GetBytes([int64]$Raw), 0)).ToString() }
        'Binary'      { return (@($Raw) | ForEach-Object { ([byte]$_).ToString('X2') }) -join '' }
        'MultiString' { return , ([string[]]@($Raw)) }
        default       { return [string]$Raw }
    }
}

# Нормализованное значение -> объект для RegistryKey.SetValue
function ConvertTo-KzRawValue([string]$Kind, $Value) {
    switch ($Kind) {
        'DWord' {
            $u = ConvertTo-KzUInt32 $Value
            return [BitConverter]::ToInt32([BitConverter]::GetBytes($u), 0)
        }
        'QWord' {
            $u = [uint64]::Parse("$Value")
            return [BitConverter]::ToInt64([BitConverter]::GetBytes($u), 0)
        }
        'Binary' {
            $hex = ("$Value" -replace '[^0-9A-Fa-f]', '')
            $bytes = New-Object byte[] ($hex.Length / 2)
            for ($i = 0; $i -lt $bytes.Length; $i++) { $bytes[$i] = [Convert]::ToByte($hex.Substring($i * 2, 2), 16) }
            return , $bytes
        }
        'MultiString' { return , ([string[]]@($Value | Where-Object { $null -ne $_ })) }
        default { return [string]$Value }
    }
}

function Format-KzValue([string]$Kind, $Value) {
    if ($Kind -eq 'DWord') {
        $u = ConvertTo-KzUInt32 $Value
        if ($u -gt 255) { return ('0x{0:X}' -f $u) }
        return "$u"
    }
    if ($Kind -eq 'MultiString') { return '[' + (@($Value) -join '; ') + ']' }
    if ($Kind -eq 'Binary') { return "hex:$Value" }
    return '"' + $Value + '"'
}

function Get-KzRegValue([string]$Path, [string]$Name) {
    $none = [pscustomobject]@{ Exists = $false; KeyExists = $false; Kind = $null; Value = $null }
    $k = $null
    try { $k = Open-KzRegKey $Path } catch { return $none }
    if (-not $k) { return $none }
    try {
        $n = if ($Name -eq '(Default)') { '' } else { $Name }
        if (-not (@($k.GetValueNames()) -contains $n)) {
            return [pscustomobject]@{ Exists = $false; KeyExists = $true; Kind = $null; Value = $null }
        }
        $kind = $k.GetValueKind($n).ToString()
        $raw = $k.GetValue($n, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        return [pscustomobject]@{ Exists = $true; KeyExists = $true; Kind = $kind; Value = (ConvertFrom-KzRawValue $kind $raw) }
    } catch {
        return $none
    } finally { $k.Close() }
}

function Get-KzRegData([string]$Path, [string]$Name, $Fallback = $null) {
    $v = Get-KzRegValue $Path $Name
    if ($v.Exists) { return $v.Value }
    return $Fallback
}

function Test-KzDeleteMarker($v) { return ($v -is [string] -and $v -eq $script:KzDelete) }

function Test-KzRegValueEquals([string]$Type, $Target, $Cur) {
    if (-not $Cur.Exists) { return $false }
    $t = ConvertFrom-KzRawValue $Type (ConvertTo-KzRawValue $Type $Target)
    if ($Type -eq 'MultiString') { return ((@($t) -join "`0") -eq (@($Cur.Value) -join "`0")) }
    return ("$t" -eq "$($Cur.Value)")
}

function Test-KzRegEntry($Entry) {
    $cur = Get-KzRegValue $Entry.Path $Entry.Name
    if (Test-KzDeleteMarker $Entry.Value) { return (-not $cur.Exists) }
    return (Test-KzRegValueEquals $Entry.Type $Entry.Value $cur)
}

# ---------------------------------------------------------------------
#  Реестр: изменения с резервным копированием
# ---------------------------------------------------------------------
function Add-KzRegBackup([string]$Path, [string]$Name) {
    $ctx = $script:KzContext
    if (-not $ctx) { return }
    $loc = Get-KzRegLocation $Path
    $id = ($loc.Display + '|' + $Name).ToLowerInvariant()
    foreach ($e in @($ctx.Registry)) { if ($e.Id -eq $id) { return } }
    $cur = Get-KzRegValue $Path $Name
    $ctx.Registry = @($ctx.Registry) + @(@{ Id = $id; Path = $loc.Display; Name = $Name; Existed = $cur.Exists; Kind = $cur.Kind; Value = $cur.Value })
}

function Add-KzCreatedKeyBackup([string]$Path) {
    $ctx = $script:KzContext
    if (-not $ctx) { return }
    $loc = Get-KzRegLocation $Path
    $parts = $loc.SubKey -split '\\'
    for ($i = 0; $i -lt $parts.Count; $i++) {
        $p = "$($loc.Hive)\" + ($parts[0..$i] -join '\')
        if (-not (Test-KzRegKey $p)) {
            if (-not (@($ctx.CreatedKeys) -contains $p)) { $ctx.CreatedKeys = @($ctx.CreatedKeys) + @($p) }
            return
        }
    }
}

function Set-KzReg {
    param(
        [Parameter(Mandatory, Position = 0)][string]$Path,
        [Parameter(Mandatory, Position = 1)][AllowEmptyString()][string]$Name,
        [Parameter(Position = 2)]$Value,
        [Parameter(Position = 3)][ValidateSet('DWord', 'QWord', 'String', 'ExpandString', 'MultiString', 'Binary')][string]$Type = 'DWord'
    )
    Assert-KzWritable "$Path\$Name"
    Add-KzCreatedKeyBackup $Path
    Add-KzRegBackup $Path $Name
    $k = Open-KzRegKey $Path -Create
    try {
        $n = if ($Name -eq '(Default)') { '' } else { $Name }
        $k.SetValue($n, (ConvertTo-KzRawValue $Type $Value), [Microsoft.Win32.RegistryValueKind]$Type)
    } finally { $k.Close() }
    Write-KzLog ("REG  {0}\{1} = {2}" -f (Get-KzRegLocation $Path).Display, $Name, (Format-KzValue $Type $Value)) 'ACT'
}

function Remove-KzReg {
    param([Parameter(Mandatory, Position = 0)][string]$Path, [Parameter(Mandatory, Position = 1)][AllowEmptyString()][string]$Name)
    Assert-KzWritable "$Path\$Name"
    $cur = Get-KzRegValue $Path $Name
    if (-not $cur.Exists) { return }
    Add-KzRegBackup $Path $Name
    $k = Open-KzRegKey $Path -Write
    if (-not $k) { return }
    try {
        $n = if ($Name -eq '(Default)') { '' } else { $Name }
        $k.DeleteValue($n, $false)
    } finally { $k.Close() }
    Write-KzLog ("REG- {0}\{1}" -f (Get-KzRegLocation $Path).Display, $Name) 'ACT'
}

function Export-KzRegTree([string]$Path) {
    $k = Open-KzRegKey $Path
    if (-not $k) { return $null }
    try {
        $values = @()
        foreach ($n in $k.GetValueNames()) {
            $kind = $k.GetValueKind($n).ToString()
            if ($kind -in @('Unknown', 'None')) { continue }
            $raw = $k.GetValue($n, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $values += @(@{ Name = $n; Kind = $kind; Value = (ConvertFrom-KzRawValue $kind $raw) })
        }
        $keys = @{}
        foreach ($s in $k.GetSubKeyNames()) { $keys[$s] = Export-KzRegTree "$Path\$s" }
        return @{ Values = $values; Keys = $keys }
    } finally { $k.Close() }
}

function Import-KzRegTree([string]$Path, $Tree) {
    if (-not $Tree) { return }
    $k = Open-KzRegKey $Path -Create
    $k.Close()
    foreach ($v in @($Tree.Values)) {
        if ($null -eq $v) { continue }
        $name = if ($v.Name -eq '') { '(Default)' } else { $v.Name }
        Set-KzReg $Path $name $v.Value $v.Kind
    }
    if ($Tree.Keys) {
        foreach ($sub in @($Tree.Keys.Keys)) { Import-KzRegTree "$Path\$sub" $Tree.Keys[$sub] }
    }
}

function Remove-KzPhysicalKey([string]$Path, [switch]$Tree) {
    $phys = Get-KzPhysicalLocation (Get-KzRegLocation $Path)
    Assert-KzSandbox $phys $Path
    $base = Open-KzBaseKey $phys.Hive
    if ($Tree) { $base.DeleteSubKeyTree($phys.SubKey, $false) } else { $base.DeleteSubKey($phys.SubKey, $false) }
}

function Remove-KzRegKey([string]$Path) {
    Assert-KzWritable $Path
    if (-not (Test-KzRegKey $Path)) { return }
    $ctx = $script:KzContext
    if ($ctx) {
        $disp = (Get-KzRegLocation $Path).Display
        $ctx.DeletedKeys = @($ctx.DeletedKeys) + @(@{ Path = $disp; Tree = (Export-KzRegTree $Path) })
    }
    Remove-KzPhysicalKey $Path -Tree
    Write-KzLog "REG- раздел $((Get-KzRegLocation $Path).Display)" 'ACT'
}

function Remove-KzRegKeyIfEmpty([string]$Path) {
    $k = $null
    try { $k = Open-KzRegKey $Path } catch { return }
    if (-not $k) { return }
    $subs = @($k.GetSubKeyNames())
    $k.Close()
    foreach ($s in $subs) { Remove-KzRegKeyIfEmpty "$Path\$s" }
    $k = Open-KzRegKey $Path
    if (-not $k) { return }
    $empty = (@($k.GetSubKeyNames()).Count -eq 0 -and @($k.GetValueNames()).Count -eq 0)
    $k.Close()
    if ($empty) { Remove-KzPhysicalKey $Path }
}

# Запись значения через копию reg.exe с другим именем (обход драйвера UCPD.sys в Windows 11,
# который запрещает reg.exe/powershell.exe менять, например, TaskbarDa)
function Set-KzRegViaCopiedRegExe {
    param([string]$Path, [string]$Name, $Value, [string]$Type = 'DWord')
    Assert-KzWritable "$Path\$Name"
    Add-KzRegBackup $Path $Name
    if ($script:KzMode -eq 'Test') { Set-KzReg $Path $Name $Value $Type; return }
    $loc = Get-KzRegLocation $Path
    $regType = @{ DWord = 'REG_DWORD'; String = 'REG_SZ'; QWord = 'REG_QWORD'; ExpandString = 'REG_EXPAND_SZ' }[$Type]
    $copy = Join-Path $env:TEMP 'kz_reg.exe'
    Invoke-KzAction "Копия reg.exe для обхода UCPD" { Copy-Item -LiteralPath "$env:SystemRoot\System32\reg.exe" -Destination $copy -Force }
    try {
        $r = Invoke-KzExternal $copy @('add', $loc.Display, '/v', $Name, '/t', $regType, '/d', "$Value", '/f')
        if ($r.ExitCode -ne 0) { Set-KzReg $Path $Name $Value $Type }
    } finally {
        Invoke-KzAction "Удаление копии reg.exe" { Remove-Item -LiteralPath $copy -Force -ErrorAction SilentlyContinue }
    }
}

# Удаление значения тем же обходом UCPD (нужно для точного отката, если значения до применения не было)
function Remove-KzRegViaCopiedRegExe {
    param([string]$Path, [string]$Name)
    Assert-KzWritable "$Path\$Name"
    if (-not (Get-KzRegValue $Path $Name).Exists) { return }
    Add-KzRegBackup $Path $Name
    if ($script:KzMode -eq 'Test') { Remove-KzReg $Path $Name; return }
    $loc = Get-KzRegLocation $Path
    $copy = Join-Path $env:TEMP 'kz_reg.exe'
    Invoke-KzAction "Копия reg.exe для обхода UCPD" { Copy-Item -LiteralPath "$env:SystemRoot\System32\reg.exe" -Destination $copy -Force }
    try {
        $r = Invoke-KzExternal $copy @('delete', $loc.Display, '/v', $Name, '/f')
        if ($r.ExitCode -ne 0) { Remove-KzReg $Path $Name }
    } finally {
        Invoke-KzAction "Удаление копии reg.exe" { Remove-Item -LiteralPath $copy -Force -ErrorAction SilentlyContinue }
    }
}

# ---------------------------------------------------------------------
#  Внешние команды, действия и скрипты
# ---------------------------------------------------------------------
function Invoke-KzExternal {
    param(
        [Parameter(Mandatory, Position = 0)][string]$FilePath,
        [Parameter(Position = 1)][string[]]$ArgumentList = @(),
        [switch]$ReadOnly
    )
    $leaf = [System.IO.Path]::GetFileNameWithoutExtension($FilePath)
    $cmdLine = ($leaf + ' ' + ($ArgumentList -join ' ')).Trim()
    if ($script:KzMode -eq 'Test') {
        $script:KzTestCalls.Add("EXEC $cmdLine")
        $fake = $null
        if ($script:KzTestFakes.ContainsKey($cmdLine)) { $fake = $script:KzTestFakes[$cmdLine] }
        return [pscustomobject]@{ ExitCode = 0; Output = [string]$fake }
    }
    if (-not $ReadOnly) {
        Assert-KzWritable $cmdLine
    } elseif ($script:KzMode -eq 'ReadOnly') {
        $ok = $false
        foreach ($re in $script:KzReadOnlyAllow) { if ($cmdLine -match $re) { $ok = $true; break } }
        if (-not $ok) { throw "Режим «только чтение»: команда не из списка разрешённых: $cmdLine" }
    }
    $out = ''
    $code = 0
    try {
        $out = (& $FilePath @ArgumentList 2>&1 | Out-String)
        $code = $LASTEXITCODE
    } catch {
        $out = $_.Exception.Message
        $code = -1
    }
    if (-not $ReadOnly) { Write-KzLog "EXEC $cmdLine -> $code" 'ACT' }
    return [pscustomobject]@{ ExitCode = $code; Output = $out }
}

function Invoke-KzAction {
    param([Parameter(Mandatory, Position = 0)][string]$Description, [Parameter(Mandatory, Position = 1)][scriptblock]$Action)
    if ($script:KzMode -eq 'Test') { $script:KzTestCalls.Add("ACTION $Description"); return }
    Assert-KzWritable $Description
    Write-KzLog "ACTION $Description" 'ACT'
    & $Action
}

# Запуск скрипта из папки Scripts в том же окне консоли (вывод и ввод — напрямую)
function Invoke-KzScript {
    param([Parameter(Mandatory, Position = 0)][string]$Name, [Parameter(Position = 1)][string[]]$ArgumentList = @())
    $path = Join-Path $script:KzRoot "Scripts\$Name"
    if ($script:KzMode -eq 'Test') { $script:KzTestCalls.Add("SCRIPT $Name $($ArgumentList -join ' ')".Trim()); return 0 }
    Assert-KzWritable "скрипт $Name"
    if (-not (Test-Path -LiteralPath $path)) { throw "Не найден скрипт: $path" }
    $argLine = '-NoProfile -ExecutionPolicy Bypass -File "' + $path + '"'
    foreach ($a in $ArgumentList) {
        # Простые ключи (-Action, Disable, 12) — как есть; пути и всё остальное — в кавычках
        if ($a -match '^[\w\-\.]+$') { $argLine += ' ' + $a } else { $argLine += ' "' + ($a -replace '"', '\"') + '"' }
    }
    Write-KzLog "SCRIPT $Name $($ArgumentList -join ' ')" 'ACT'
    $p = Start-Process -FilePath 'powershell.exe' -ArgumentList $argLine -NoNewWindow -Wait -PassThru
    return $p.ExitCode
}

function Restart-KzExplorer {
    Invoke-KzAction 'Перезапуск Проводника' {
        Stop-Process -Name explorer -Force -ErrorAction SilentlyContinue
        $deadline = (Get-Date).AddSeconds(4)
        do { Start-Sleep -Milliseconds 400 } while (-not (Get-Process explorer -ErrorAction SilentlyContinue) -and (Get-Date) -lt $deadline)
        if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer.exe }
    }
    $script:KzExplorerPending = $false
}

# ---------------------------------------------------------------------
#  Службы
# ---------------------------------------------------------------------
function Get-KzServiceConfig([string]$Name) {
    $key = "HKLM:\SYSTEM\CurrentControlSet\Services\$Name"
    $v = Get-KzRegValue $key 'Start'
    if (-not $v.Exists) { return $null }
    $d = Get-KzRegValue $key 'DelayedAutostart'
    [pscustomobject]@{ Name = $Name; Start = [int]$v.Value; Delayed = ($d.Exists -and [int]$d.Value -eq 1) }
}

function Get-KzScStartArg([int]$Start, [bool]$Delayed) {
    switch ($Start) {
        0 { 'boot' } 1 { 'system' } 3 { 'demand' } 4 { 'disabled' }
        default { if ($Delayed) { 'delayed-auto' } else { 'auto' } }
    }
}

function Set-KzServiceStartCore([string]$Name, [int]$Start, [bool]$Delayed) {
    $r = Invoke-KzExternal 'sc.exe' @('config', $Name, 'start=', (Get-KzScStartArg $Start $Delayed))
    if ($r.ExitCode -ne 0 -or $script:KzMode -eq 'Test') {
        # В режиме Test sc.exe не запускается — изменение отражается в песочнице реестра, как это сделал бы SCM
        # Запасной путь: напрямую в реестр (служба применит после перезагрузки)
        Set-KzReg "HKLM:\SYSTEM\CurrentControlSet\Services\$Name" 'Start' $Start
        if ($Start -eq 2) { Set-KzReg "HKLM:\SYSTEM\CurrentControlSet\Services\$Name" 'DelayedAutostart' ([int]$Delayed) }
    }
}

function Set-KzServiceStart {
    param(
        [Parameter(Mandatory, Position = 0)][string]$Name,
        [Parameter(Mandatory, Position = 1)][ValidateSet('Automatic', 'AutomaticDelayed', 'Manual', 'Disabled')][string]$StartType,
        [switch]$StopNow,
        [switch]$StartNow
    )
    Assert-KzWritable "служба $Name"
    $cfg = Get-KzServiceConfig $Name
    if (-not $cfg) { Write-KzLog "Служба $Name не найдена — пропуск"; return }
    $ctx = $script:KzContext
    if ($ctx -and -not (@($ctx.Services | ForEach-Object { $_.Name }) -contains $Name)) {
        $ctx.Services = @($ctx.Services) + @(@{ Name = $Name; Start = $cfg.Start; Delayed = $cfg.Delayed })
    }
    $num = @{ Automatic = 2; AutomaticDelayed = 2; Manual = 3; Disabled = 4 }[$StartType]
    Set-KzServiceStartCore $Name $num ($StartType -eq 'AutomaticDelayed')
    if ($StopNow) { [void](Invoke-KzExternal 'net.exe' @('stop', $Name, '/y')) }
    if ($StartNow) { [void](Invoke-KzExternal 'net.exe' @('start', $Name)) }
}

# ---------------------------------------------------------------------
#  Загрузчик (BCD)
# ---------------------------------------------------------------------
function Get-KzBcdValues {
    if ($null -ne $script:KzBcdCache) { return $script:KzBcdCache }
    $h = @{}
    try {
        $r = Invoke-KzExternal 'bcdedit.exe' @('/enum', '{current}') -ReadOnly
        foreach ($line in ($r.Output -split "`r?`n")) {
            if ($line -match '^([A-Za-z][A-Za-z0-9]+)\s{2,}(\S.*?)\s*$') { $h[$Matches[1].ToLowerInvariant()] = $Matches[2] }
        }
    } catch { }
    $script:KzBcdCache = $h
    return $h
}

function Get-KzBcdValue([string]$Name) {
    $h = Get-KzBcdValues
    $n = $Name.ToLowerInvariant()
    if ($h.ContainsKey($n)) { return $h[$n] }
    return $null
}

function Add-KzBcdBackup([string]$Name) {
    $ctx = $script:KzContext
    if (-not $ctx) { return }
    if (@($ctx.Bcd | ForEach-Object { $_.Name }) -contains $Name) { return }
    $cur = Get-KzBcdValue $Name
    $ctx.Bcd = @($ctx.Bcd) + @(@{ Name = $Name; Existed = ($null -ne $cur); Value = $cur })
}

function Set-KzBcd([string]$Name, [string]$Value) {
    Assert-KzWritable "bcd $Name"
    Add-KzBcdBackup $Name
    [void](Invoke-KzExternal 'bcdedit.exe' @('/set', '{current}', $Name, $Value))
    $script:KzBcdCache = $null
}

function Remove-KzBcd([string]$Name) {
    Assert-KzWritable "bcd $Name"
    if ($null -eq (Get-KzBcdValue $Name)) { return }
    Add-KzBcdBackup $Name
    [void](Invoke-KzExternal 'bcdedit.exe' @('/deletevalue', '{current}', $Name))
    $script:KzBcdCache = $null
}

# ---------------------------------------------------------------------
#  Планировщик заданий (через COM — быстро и без парсинга вывода)
# ---------------------------------------------------------------------
function Get-KzTaskObject([string]$FullPath) {
    try {
        $svc = New-Object -ComObject 'Schedule.Service'
        $svc.Connect()
        $i = $FullPath.LastIndexOf('\')
        $folder = if ($i -le 0) { '\' } else { $FullPath.Substring(0, $i) }
        return $svc.GetFolder($folder).GetTask($FullPath.Substring($i + 1))
    } catch { return $null }
}

function Get-KzTaskState([string]$FullPath) {
    if ($script:KzMode -eq 'Test') {
        if ($script:KzTestFakes.ContainsKey("task:$FullPath")) { return $script:KzTestFakes["task:$FullPath"] }
        return 'Enabled'
    }
    $t = Get-KzTaskObject $FullPath
    if (-not $t) { return $null }
    if ($t.Enabled) { return 'Enabled' }
    return 'Disabled'
}

function Set-KzTaskEnabledCore([string]$FullPath, [bool]$Enabled) {
    $desc = if ($Enabled) { "Включение задачи $FullPath" } else { "Отключение задачи $FullPath" }
    Invoke-KzAction $desc {
        $t = Get-KzTaskObject $FullPath
        $done = $false
        if ($t) {
            try {
                if (-not $Enabled) { try { $t.Stop(0) } catch { } }
                $t.Enabled = $Enabled
                $done = $true
            } catch { }
        }
        if (-not $done) {
            $sw = if ($Enabled) { '/enable' } else { '/disable' }
            [void](Invoke-KzExternal 'schtasks.exe' @('/change', '/tn', $FullPath, $sw))
        }
    }
}

function Set-KzTaskEnabled([string]$FullPath, [bool]$Enabled) {
    Assert-KzWritable "задача $FullPath"
    $state = Get-KzTaskState $FullPath
    if (-not $state) { return }
    $ctx = $script:KzContext
    if ($ctx -and -not (@($ctx.Tasks | ForEach-Object { $_.Path }) -contains $FullPath)) {
        $ctx.Tasks = @($ctx.Tasks) + @(@{ Path = $FullPath; Enabled = ($state -eq 'Enabled') })
    }
    Set-KzTaskEnabledCore $FullPath $Enabled
}

# ---------------------------------------------------------------------
#  Файлы
# ---------------------------------------------------------------------
function Backup-KzFile {
    param([Parameter(Mandatory)][string]$Path, [switch]$RestoreOnRevert)
    $ctx = $script:KzContext
    if (-not $ctx -or -not (Test-Path -LiteralPath $Path)) { return $null }
    foreach ($f in @($ctx.Files)) { if ($f.Path -eq $Path) { return $f.Backup } }
    $dir = Join-Path $script:KzDataDir ("Backup\" + ($ctx.Id -replace '[^\w\.-]', '_'))
    $name = (Get-Date -Format 'yyyyMMdd-HHmmss') + '_' + ([Math]::Abs($Path.ToLowerInvariant().GetHashCode())) + '_' + (Split-Path $Path -Leaf)
    $dest = Join-Path $dir $name
    Invoke-KzAction "Резервная копия $Path" {
        if (-not (Test-Path -LiteralPath $dir)) { [void](New-Item -ItemType Directory -Path $dir -Force) }
        Copy-Item -LiteralPath $Path -Destination $dest -Force
    }
    $ctx.Files = @($ctx.Files) + @(@{ Path = $Path; Backup = $dest; Restore = [bool]$RestoreOnRevert })
    return $dest
}

function Get-KzHostsPath {
    if ($script:KzMode -eq 'Test') { return (Join-Path $script:KzDataDir 'hosts.test') }
    return (Join-Path $env:SystemRoot 'System32\drivers\etc\hosts')
}

function Remove-KzHostsLines([string[]]$Lines, [string]$Name, [string[]]$Domains) {
    $out = New-Object System.Collections.Generic.List[string]
    $skip = $false
    foreach ($l in $Lines) {
        if ($l -eq "# >>> KazumaOptimizer: $Name") { $skip = $true; continue }
        if ($skip) { if ($l -eq "# <<< KazumaOptimizer: $Name") { $skip = $false }; continue }
        # Блок старой версии оптимизатора
        if ($l -eq '# [Telemetry Block]') { continue }
        $isOld = $false
        foreach ($d in $Domains) { if ($l -match ('^0\.0\.0\.0\s+' + [regex]::Escape($d) + '\s*$')) { $isOld = $true; break } }
        if (-not $isOld) { $out.Add($l) }
    }
    while ($out.Count -gt 0 -and $out[$out.Count - 1] -eq '') { $out.RemoveAt($out.Count - 1) }
    return , $out.ToArray()
}

function Set-KzHostsBlock([string]$Name, [string[]]$Domains) {
    $path = Get-KzHostsPath
    Assert-KzWritable $path
    $lines = @()
    if (Test-Path -LiteralPath $path) { $lines = @(Get-Content -LiteralPath $path -Encoding Default -ErrorAction SilentlyContinue) }
    $clean = Remove-KzHostsLines $lines $Name $Domains
    $new = @($clean) + @('', "# >>> KazumaOptimizer: $Name") + @($Domains | ForEach-Object { "0.0.0.0 $_" }) + @("# <<< KazumaOptimizer: $Name")
    Invoke-KzAction "hosts: блок $Name" {
        if ($script:KzMode -ne 'Test') { & attrib.exe -r $path 2>$null | Out-Null }
        [System.IO.File]::WriteAllLines($path, [string[]]$new, (New-Object System.Text.UTF8Encoding($false)))
    }
}

function Remove-KzHostsBlock([string]$Name, [string[]]$Domains) {
    $path = Get-KzHostsPath
    Assert-KzWritable $path
    if (-not (Test-Path -LiteralPath $path)) { return }
    $lines = @(Get-Content -LiteralPath $path -Encoding Default -ErrorAction SilentlyContinue)
    $clean = Remove-KzHostsLines $lines $Name $Domains
    Invoke-KzAction "hosts: удаление блока $Name" {
        if ($script:KzMode -ne 'Test') { & attrib.exe -r $path 2>$null | Out-Null }
        [System.IO.File]::WriteAllLines($path, [string[]]$clean, (New-Object System.Text.UTF8Encoding($false)))
    }
}

function Test-KzHostsBlock([string]$Name) {
    $path = Get-KzHostsPath
    if (-not (Test-Path -LiteralPath $path)) { return $false }
    return [bool](Select-String -LiteralPath $path -SimpleMatch "# >>> KazumaOptimizer: $Name" -Quiet)
}

# ---------------------------------------------------------------------
#  Хранилище резервных копий (ProgramData\KazumaOptimizer\state.json)
#  Хранится вне папки проекта: bootstrap.ps1 каждый раз создаёт новую папку.
# ---------------------------------------------------------------------
function ConvertTo-KzHashtable($obj) {
    if ($null -eq $obj) { return $null }
    if ($obj -is [string] -or $obj -is [ValueType]) { return $obj }
    if ($obj -is [System.Collections.IDictionary]) {
        $h = @{}
        foreach ($k in @($obj.Keys)) { $h[$k] = ConvertTo-KzHashtable $obj[$k] }
        return $h
    }
    if ($obj -is [System.Management.Automation.PSCustomObject]) {
        $h = @{}
        foreach ($p in $obj.PSObject.Properties) { $h[$p.Name] = ConvertTo-KzHashtable $p.Value }
        return $h
    }
    if ($obj -is [System.Collections.IEnumerable]) {
        $list = @()
        foreach ($i in $obj) { $list += , (ConvertTo-KzHashtable $i) }
        return , $list
    }
    return $obj
}

function Get-KzStatePath { Join-Path $script:KzDataDir 'state.json' }

function Read-KzState {
    $empty = @{ Version = 1; Records = @{}; Flags = @{} }
    if (-not $script:KzDataDir) { return $empty }
    $p = Get-KzStatePath
    if (-not (Test-Path -LiteralPath $p)) { return $empty }
    try {
        $s = ConvertTo-KzHashtable ([System.IO.File]::ReadAllText($p, [System.Text.Encoding]::UTF8) | ConvertFrom-Json)
        if (-not $s.Records) { $s.Records = @{} }
        if (-not $s.Flags) { $s.Flags = @{} }
        return $s
    } catch {
        try { Copy-Item -LiteralPath $p -Destination ($p + '.corrupt') -Force } catch { }
        return $empty
    }
}

function Save-KzState {
    if ($script:KzMode -eq 'ReadOnly') { return }
    $json = $script:KzState | ConvertTo-Json -Depth 40
    $tmp = (Get-KzStatePath) + '.tmp'
    [System.IO.File]::WriteAllText($tmp, $json, (New-Object System.Text.UTF8Encoding($false)))
    Move-Item -LiteralPath $tmp -Destination (Get-KzStatePath) -Force
}

function Get-KzRecord([string]$Id) {
    if ($script:KzState.Records.ContainsKey($Id)) { return $script:KzState.Records[$Id] }
    return $null
}

function New-KzRecord($Tweak) {
    @{
        Id = $Tweak.Id; Title = $Tweak.Title; Choice = $null; AppliedAt = $null
        Registry = @(); CreatedKeys = @(); DeletedKeys = @(); Services = @(); Bcd = @(); Tasks = @(); Files = @(); Data = @{}
    }
}

function Get-KzFlag([string]$Name) { if ($script:KzState.Flags.ContainsKey($Name)) { return $script:KzState.Flags[$Name] }; return $null }
function Set-KzFlag([string]$Name, $Value) {
    if ($null -eq $Value) { [void]$script:KzState.Flags.Remove($Name) } else { $script:KzState.Flags[$Name] = $Value }
    Save-KzState
}

# Данные твика для своего отката (например, список устройств, которым отключили энергосбережение)
function Set-KzData([string]$Key, $Value) {
    $ctx = $script:KzContext
    if (-not $ctx) { return }
    if (-not $ctx.Data) { $ctx.Data = @{} }
    if (-not $ctx.Data.ContainsKey($Key)) { $ctx.Data[$Key] = $Value }
}

# ---------------------------------------------------------------------
#  Каталог: разделы, твики, профили
# ---------------------------------------------------------------------
$script:KzTweakFields = @('Id', 'Section', 'Title', 'Description', 'Kind', 'Impact', 'Tags', 'Requires', 'Registry',
    'Choices', 'DefaultChoice', 'Apply', 'Revert', 'RevertDefault', 'Status', 'Reboot', 'RestartExplorer', 'Note', 'NoRevert', 'Screen')

function Add-KzSection {
    param([string]$Id, [string]$Title, [string]$Description)
    $script:KzSections.Add([pscustomobject]@{ Id = $Id; Title = $Title; Description = $Description })
}

function KReg {
    # Запись каталога: KReg 'HKCU:\Путь' 'Имя' Значение ['Тип'] [-Default значение|'<delete>']
    param(
        [Parameter(Mandatory, Position = 0)][string]$Path,
        [Parameter(Mandatory, Position = 1)][AllowEmptyString()][string]$Name,
        [Parameter(Position = 2)]$Value,
        [Parameter(Position = 3)][string]$Type = 'DWord',
        $Default = '<delete>'
    )
    @{ Path = $Path; Name = $Name; Value = $Value; Type = $Type; Default = $Default }
}

function Add-KzTweak([hashtable]$Def) {
    foreach ($k in $Def.Keys) {
        if ($script:KzTweakFields -notcontains $k) { throw "Твик '$($Def.Id)': неизвестное поле '$k'" }
    }
    foreach ($f in @('Id', 'Section', 'Title')) { if (-not $Def[$f]) { throw "Твик без обязательного поля $f" } }
    $t = [ordered]@{}
    foreach ($f in $script:KzTweakFields) { $t[$f] = $Def[$f] }
    if (-not $t.Kind) { $t.Kind = 'Tweak' }
    if (-not $t.Impact) { $t.Impact = '' }
    foreach ($f in @('Tags', 'Requires', 'Registry', 'Choices')) { $t[$f] = @($t[$f] | Where-Object { $null -ne $_ }) }
    foreach ($c in $t.Choices) {
        if (-not $c.ContainsKey('Registry')) { $c.Registry = @() } else { $c.Registry = @($c.Registry | Where-Object { $null -ne $_ }) }
    }
    $script:KzTweaks.Add([pscustomobject]$t)
}

function Get-KzTweak([string]$Id) {
    foreach ($t in $script:KzTweaks) { if ($t.Id -eq $Id) { return $t } }
    return $null
}

function Get-KzChoice($Tweak, [string]$Key) {
    if (-not $Key) { return $null }
    foreach ($c in $Tweak.Choices) { if ($c.Key -eq $Key) { return $c } }
    return $null
}

function Add-KzProfile([hashtable]$Def) { $script:KzProfiles.Add([pscustomobject]$Def) }

# ---------------------------------------------------------------------
#  Требования, статус, применение, откат
# ---------------------------------------------------------------------
function Test-KzRequirements($Tweak) {
    $s = $script:KzSys
    foreach ($r in @($Tweak.Requires)) {
        $fail = switch ($r) {
            'Win11'       { if (-not $s.IsWin11) { 'только для Windows 11' } }
            'NVIDIA'      { if (-not $s.HasNvidia) { 'нет видеокарты NVIDIA' } }
            'Steam'       { if (-not $s.SteamPath) { 'Steam не найден' } }
            'CS2'         { if (-not $s.Cs2Path) { 'CS2 не найдена' } }
            'SafeMode'    { if (-not $s.SafeMode) { 'нужен Безопасный режим' } }
            'NotSafeMode' { if ($s.SafeMode) { 'недоступно в Безопасном режиме' } }
            'Ram16'       { if ($s.RamGB -lt 15) { 'нужно 16 ГБ ОЗУ и больше' } }
            default       { $null }
        }
        if ($fail) { return [pscustomobject]@{ Ok = $false; Reason = $fail } }
    }
    return [pscustomobject]@{ Ok = $true; Reason = '' }
}

function Clear-KzStatusCache {
    $script:KzStatusCache = @{}
    $script:KzBcdCache = $null
}

function Get-KzTweakEntries($Tweak, [string]$Choice) {
    $c = Get-KzChoice $Tweak $Choice
    if ($c) { return @($c.Registry) }
    return @($Tweak.Registry)
}

function Test-KzEntries($Entries) {
    $list = @($Entries)
    if ($list.Count -eq 0) { return $false }
    foreach ($e in $list) { if (-not (Test-KzRegEntry $e)) { return $false } }
    return $true
}

function New-KzStatus([string]$State, [string]$Text, [string]$Choice = $null) {
    [pscustomobject]@{ State = $State; Text = $Text; Choice = $Choice }
}

# Статус по записям KReg: применено / по умолчанию / частично (n из m); $null, если различать нечего.
# Записи, у которых целевое значение совпадает со значением Windows по умолчанию, состояние не различают.
function Get-KzEntriesStatus($Entries) {
    $list = @(@($Entries) | Where-Object { $_ -and ((Test-KzDeleteMarker $_.Default) -or ("$($_.Value)" -ne "$($_.Default)")) })
    if ($list.Count -eq 0) { return $null }
    $n = 0
    foreach ($e in $list) { if (Test-KzRegEntry $e) { $n++ } }
    if ($n -eq $list.Count) { return (New-KzStatus 'Applied' 'применено') }
    if ($n -eq 0) { return (New-KzStatus 'Default' 'по умолчанию') }
    return (New-KzStatus 'Partial' "частично ($n/$($list.Count))")
}

function Get-KzStatusCore($Tweak) {
    $req = Test-KzRequirements $Tweak
    if (-not $req.Ok) { return (New-KzStatus 'NA' $req.Reason) }
    $rec = Get-KzRecord $Tweak.Id
    try {
        if ($Tweak.Status) {
            $s = & $Tweak.Status
            if ($s) {
                if (-not $s.Text -and $s.Choice) {
                    $c = Get-KzChoice $Tweak $s.Choice
                    if ($c) { $s.Text = if ($c.Short) { $c.Short } else { $c.Label } }
                }
                return (New-KzStatus $s.State $s.Text $s.Choice)
            }
        }
        if ($Tweak.Kind -eq 'Tool') { return (New-KzStatus 'Info' 'инструмент') }
        if ($Tweak.Kind -eq 'Action') { return (New-KzStatus 'Info' 'действие') }
        if ($Tweak.Choices.Count -gt 0) {
            foreach ($c in $Tweak.Choices) {
                if (@($c.Registry).Count -gt 0 -and (Test-KzEntries $c.Registry)) {
                    $state = if ($c.Key -eq $Tweak.DefaultChoice) { 'Default' } else { 'Applied' }
                    $txt = if ($c.Short) { $c.Short } else { $c.Label }
                    return (New-KzStatus $state $txt $c.Key)
                }
            }
            if ($rec -and $rec.Choice) {
                $c = Get-KzChoice $Tweak $rec.Choice
                if ($c -and @($c.Registry).Count -eq 0) {
                    $txt = if ($c.Short) { $c.Short } else { $c.Label }
                    return (New-KzStatus 'Applied' $txt $c.Key)
                }
            }
            return (New-KzStatus 'Default' 'по умолчанию')
        }
        $es = Get-KzEntriesStatus $Tweak.Registry
        if ($es) { return $es }
        if ($rec) {
            $d = ''
            try { $d = ([datetime]$rec.AppliedAt).ToString('dd.MM HH:mm') } catch { }
            return (New-KzStatus 'Applied' ("применено " + $d).Trim())
        }
        if ($Tweak.Kind -eq 'Tool') { return (New-KzStatus 'Info' 'инструмент') }
        if ($Tweak.Kind -eq 'Action') { return (New-KzStatus 'Info' 'действие') }
        return (New-KzStatus 'Unknown' 'не применялось')
    } catch {
        return (New-KzStatus 'Unknown' 'ошибка чтения')
    }
}

function Get-KzStatus($Tweak) {
    if (-not $script:KzStatusCache.ContainsKey($Tweak.Id)) { $script:KzStatusCache[$Tweak.Id] = Get-KzStatusCore $Tweak }
    return $script:KzStatusCache[$Tweak.Id]
}

function Invoke-KzRegEntry($Entry) {
    if (Test-KzDeleteMarker $Entry.Value) { Remove-KzReg $Entry.Path $Entry.Name }
    else { Set-KzReg $Entry.Path $Entry.Name $Entry.Value $Entry.Type }
}

function Invoke-KzApply {
    param([Parameter(Mandatory)]$Tweak, [string]$Choice)
    $res = [pscustomobject]@{ Id = $Tweak.Id; Title = $Tweak.Title; Ok = $true; Message = '' }
    $req = Test-KzRequirements $Tweak
    if (-not $req.Ok) { $res.Ok = $false; $res.Message = "Пропущено: $($req.Reason)"; return $res }
    if ($Tweak.Choices.Count -gt 0) {
        $cc = Get-KzChoice $Tweak $Choice
        if (-not $cc) { $res.Ok = $false; $res.Message = "Неизвестный вариант '$Choice'"; return $res }
        if ($cc.Requires) {
            $rq = Test-KzRequirements ([pscustomobject]@{ Requires = @($cc.Requires) })
            if (-not $rq.Ok) { $res.Ok = $false; $res.Message = "Пропущено: $($rq.Reason)"; return $res }
        }
    }
    Write-KzLog "=== Применение: $($Tweak.Title) $Choice" 'INFO'
    $rec = Get-KzRecord $Tweak.Id
    if (-not $rec) { $rec = New-KzRecord $Tweak }
    $script:KzContext = $rec
    try {
        foreach ($e in (Get-KzTweakEntries $Tweak $Choice)) { Invoke-KzRegEntry $e }
        $c = Get-KzChoice $Tweak $Choice
        if ($c -and $c.Apply) { [void](& $c.Apply) }
        if ($Tweak.Apply) { [void](& $Tweak.Apply $Choice) }
        $rec.Choice = $Choice
        $rec.AppliedAt = (Get-Date).ToString('s')
        $res.Message = 'Готово'
        Write-KzLog "Применено: $($Tweak.Title) $Choice" 'OK'
    } catch {
        $res.Ok = $false
        $res.Message = $_.Exception.Message
        Write-KzLog "Ошибка ($($Tweak.Id)): $($_.Exception.Message)" 'ERR'
    } finally {
        $script:KzContext = $null
    }
    if (-not $Tweak.NoRevert -and $script:KzMode -ne 'ReadOnly') {
        $script:KzState.Records[$Tweak.Id] = $rec
        Save-KzState
    }
    if ($Tweak.Reboot) { $script:KzRebootNeeded = $true }
    if ($Tweak.RestartExplorer) { $script:KzExplorerPending = $true }
    Clear-KzStatusCache
    return $res
}

function Restore-KzService($s) {
    if (-not (Get-KzServiceConfig $s.Name)) { return }
    Set-KzServiceStartCore $s.Name ([int]$s.Start) ([bool]$s.Delayed)
}

function Restore-KzRecord($Rec) {
    $errors = 0
    $regs = @($Rec.Registry)
    [array]::Reverse($regs)
    foreach ($e in $regs) {
        if (-not $e) { continue }
        try {
            if ($e.Existed) { Set-KzReg $e.Path $e.Name $e.Value $e.Kind } else { Remove-KzReg $e.Path $e.Name }
        } catch {
            $errors++
            Write-KzLog "Не удалось восстановить $($e.Path)\$($e.Name): $($_.Exception.Message)" 'WARN'
        }
    }
    foreach ($d in @($Rec.DeletedKeys)) {
        if (-not $d) { continue }
        try { Import-KzRegTree $d.Path $d.Tree } catch { $errors++; Write-KzLog "Не удалось восстановить раздел $($d.Path): $($_.Exception.Message)" 'WARN' }
    }
    foreach ($k in @($Rec.CreatedKeys)) {
        if (-not $k) { continue }
        try { Remove-KzRegKeyIfEmpty $k } catch { Write-KzLog "Не удалось удалить раздел $k : $($_.Exception.Message)" 'WARN' }
    }
    foreach ($s in @($Rec.Services)) { if ($s) { Restore-KzService $s } }
    foreach ($b in @($Rec.Bcd)) {
        if (-not $b) { continue }
        if ($b.Existed) { [void](Invoke-KzExternal 'bcdedit.exe' @('/set', '{current}', $b.Name, "$($b.Value)")) }
        else { [void](Invoke-KzExternal 'bcdedit.exe' @('/deletevalue', '{current}', $b.Name)) }
    }
    $script:KzBcdCache = $null
    foreach ($t in @($Rec.Tasks)) { if ($t) { Set-KzTaskEnabledCore $t.Path ([bool]$t.Enabled) } }
    foreach ($f in @($Rec.Files)) {
        if (-not $f -or -not $f.Restore) { continue }
        $src = $f.Backup; $dst = $f.Path
        Invoke-KzAction "Восстановление файла $dst" { Copy-Item -LiteralPath $src -Destination $dst -Force }
    }
}

function Invoke-KzRevert {
    param([Parameter(Mandatory)]$Tweak)
    $res = [pscustomobject]@{ Id = $Tweak.Id; Title = $Tweak.Title; Ok = $true; Message = '' }
    Write-KzLog "=== Откат: $($Tweak.Title)" 'INFO'
    $script:KzContext = $null
    $rec = Get-KzRecord $Tweak.Id
    try {
        if ($rec) {
            Restore-KzRecord $rec
            if ($Tweak.Revert) { [void](& $Tweak.Revert $rec.Data) }
            [void]$script:KzState.Records.Remove($Tweak.Id)
            Save-KzState
            $res.Message = 'Исходные значения восстановлены'
        } else {
            # Исходные значения не сохранялись (твик применялся вручную или старой версией) —
            # возвращаем значения Windows по умолчанию.
            if ($Tweak.DefaultChoice) {
                $c = Get-KzChoice $Tweak $Tweak.DefaultChoice
                foreach ($e in @($c.Registry)) { Invoke-KzRegEntry $e }
                if ($c.Apply) { [void](& $c.Apply) }
            } else {
                foreach ($e in @($Tweak.Registry)) {
                    if (Test-KzDeleteMarker $e.Default) { Remove-KzReg $e.Path $e.Name }
                    else { Set-KzReg $e.Path $e.Name $e.Default $e.Type }
                }
            }
            if ($Tweak.RevertDefault) { [void](& $Tweak.RevertDefault) }
            $res.Message = 'Возвращены значения Windows по умолчанию'
        }
        Write-KzLog "Откат выполнен: $($Tweak.Title)" 'OK'
    } catch {
        $res.Ok = $false
        $res.Message = $_.Exception.Message
        Write-KzLog "Ошибка отката ($($Tweak.Id)): $($_.Exception.Message)" 'ERR'
    }
    if ($Tweak.Reboot) { $script:KzRebootNeeded = $true }
    if ($Tweak.RestartExplorer) { $script:KzExplorerPending = $true }
    Clear-KzStatusCache
    return $res
}

function Test-KzCanRevert($Tweak) {
    if ($Tweak.NoRevert -or $Tweak.Kind -ne 'Tweak') { return $false }
    if (Get-KzRecord $Tweak.Id) { return $true }
    if ($Tweak.DefaultChoice -or $Tweak.RevertDefault) { return $true }
    return (@($Tweak.Registry).Count -gt 0)
}
