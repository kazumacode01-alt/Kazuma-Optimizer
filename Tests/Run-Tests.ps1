# =====================================================================
#  Тесты Kazuma Optimizer. Систему НЕ меняют:
#   - ядро работает в режиме Test: реестр перенаправляется в песочницу
#     HKCU\Software\KazumaOptimizer.Test, внешние команды, действия и скрипты
#     только записываются в журнал вызовов;
#   - перед прогоном твиков AST-проверка гарантирует, что каталог не меняет
#     систему в обход ядра (иначе прогон твиков не запускается).
#  Запуск (Windows PowerShell 5.1):
#   powershell -NoProfile -ExecutionPolicy Bypass -File Tests\Run-Tests.ps1
# =====================================================================
param([switch]$Verbose)

$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
$script:Pass = 0
$script:Fail = 0
$script:Failures = New-Object System.Collections.Generic.List[string]

function Assert([bool]$Cond, [string]$Name, [string]$Info = '') {
    if ($Cond) { $script:Pass++; if ($Verbose) { Write-Host "  ok   $Name" -ForegroundColor DarkGreen } }
    else { $script:Fail++; $script:Failures.Add("$Name $Info"); Write-Host "  FAIL $Name $Info" -ForegroundColor Red }
}

function Section([string]$Name) { Write-Host ''; Write-Host "== $Name" -ForegroundColor Cyan }

# ---------------------------------------------------------------------
Section 'Кодировки и окончания строк'
$files = Get-ChildItem -LiteralPath $root -Recurse -File | Where-Object { $_.FullName -notmatch '\\\.git\\|\\MyProgramsEXE\\|\\RWEVERYTHING\\|\\logs\\' }
foreach ($f in $files) {
    $rel = $f.FullName.Substring($root.Length + 1)
    $b = [System.IO.File]::ReadAllBytes($f.FullName)
    $bom = $b.Length -ge 3 -and $b[0] -eq 0xEF -and $b[1] -eq 0xBB -and $b[2] -eq 0xBF
    if ($f.Extension -eq '.ps1') {
        if ($f.Name -eq 'bootstrap.ps1') { Assert (-not $bom) "без BOM: $rel" }
        else { Assert $bom "UTF-8 с BOM: $rel" }
    }
    if ($f.Extension -eq '.bat') {
        Assert (-not $bom) "без BOM: $rel"
        $t = [System.Text.Encoding]::UTF8.GetString($b)
        Assert (($t -replace "`r`n", '') -notmatch "`n") "только CRLF: $rel"
        $firstCyr = ([regex]'[А-Яа-яЁё]').Match($t).Index
        $chcp = $t.IndexOf('chcp 65001')
        Assert ($chcp -ge 0 -and ($firstCyr -le 0 -or $firstCyr -gt $chcp)) "кириллица только после chcp 65001: $rel"
    }
    if ($f.Extension -eq '.md') { Assert (-not $bom) "без BOM: $rel" }
}

# ---------------------------------------------------------------------
Section 'Синтаксис PowerShell 5.1'
$ps1 = @($files | Where-Object { $_.Extension -eq '.ps1' })
foreach ($f in $ps1) {
    $e = $null
    if ($f.Name -eq 'bootstrap.ps1') {
        [void][System.Management.Automation.Language.Parser]::ParseInput([System.IO.File]::ReadAllText($f.FullName, [System.Text.Encoding]::UTF8), [ref]$null, [ref]$e)
    } else {
        [void][System.Management.Automation.Language.Parser]::ParseFile($f.FullName, [ref]$null, [ref]$e)
    }
    Assert (@($e).Count -eq 0) "разбор: $($f.Name)" ((@($e) | Select-Object -First 2 | ForEach-Object { "L$($_.Extent.StartLineNumber): $($_.Message)" }) -join '; ')
}

# ---------------------------------------------------------------------
Section 'Изменения системы — только через ядро (AST)'
$dangerCmd = @(
    'Set-ItemProperty', 'New-ItemProperty', 'Remove-ItemProperty', 'New-Item', 'Remove-Item', 'Copy-Item', 'Move-Item', 'Rename-Item',
    'Set-Content', 'Add-Content', 'Out-File', 'Clear-Content', 'Set-Service', 'Stop-Service', 'Start-Service', 'Restart-Service',
    'Stop-Process', 'Start-Process', 'Remove-AppxPackage', 'Remove-AppxProvisionedPackage', 'Add-AppxPackage',
    'Set-CimInstance', 'Remove-CimInstance', 'New-CimInstance', 'Invoke-CimMethod', 'Invoke-WmiMethod', 'Set-WmiInstance',
    'Disable-MMAgent', 'Enable-MMAgent', 'Set-NetOffloadGlobalSetting', 'Set-NetAdapterAdvancedProperty', 'Disable-NetAdapterPowerManagement',
    'Enable-NetAdapter', 'Disable-NetAdapter', 'Restart-NetAdapter', 'Set-WinUserLanguageList', 'Checkpoint-Computer', 'Set-MpPreference',
    'Set-ProcessMitigation', 'Register-ScheduledTask', 'Unregister-ScheduledTask', 'Disable-ScheduledTask', 'Enable-ScheduledTask',
    'Disable-NetAdapterBinding', 'Enable-NetAdapterBinding', 'Set-NetAdapterRss', 'New-NetQosPolicy', 'Remove-NetQosPolicy',
    'Add-MpPreference', 'Remove-MpPreference', 'Disable-WindowsOptionalFeature', 'Enable-WindowsOptionalFeature', 'Disable-PnpDevice', 'Enable-PnpDevice',
    'defrag', 'defrag.exe', 'rundll32', 'rundll32.exe', 'gpupdate', 'gpupdate.exe',
    'reg', 'reg.exe', 'sc', 'sc.exe', 'bcdedit', 'bcdedit.exe', 'powercfg', 'powercfg.exe', 'schtasks', 'schtasks.exe', 'netsh', 'netsh.exe',
    'fsutil', 'fsutil.exe', 'taskkill', 'taskkill.exe', 'manage-bde', 'manage-bde.exe', 'tzutil', 'tzutil.exe', 'w32tm', 'w32tm.exe',
    'net', 'net.exe', 'shutdown', 'shutdown.exe', 'pnputil', 'pnputil.exe', 'attrib', 'attrib.exe', 'cmd', 'cmd.exe', 'icacls', 'takeown'
)
$dangerMethod = @('SetValue', 'DeleteValue', 'DeleteSubKey', 'DeleteSubKeyTree', 'CreateSubKey', 'WriteAllText', 'WriteAllBytes', 'WriteAllLines',
    'AppendAllText', 'SystemParametersInfo', 'SetConsoleMode')
# Исключения: ядро (сами примитивы), запуск с повышением прав, консоль
$allow = @{
    'Main.ps1' = @('Start-Process')
    'UI.ps1'   = @('SetConsoleMode')
}
function Test-InsideAction($Ast) {
    $p = $Ast.Parent
    while ($p) {
        if ($p -is [System.Management.Automation.Language.ScriptBlockExpressionAst] -and
            $p.Parent -is [System.Management.Automation.Language.CommandAst] -and
            $p.Parent.GetCommandName() -eq 'Invoke-KzAction') { return $true }
        $p = $p.Parent
    }
    return $false
}
$scan = @(Get-ChildItem -LiteralPath (Join-Path $root 'Core') -Filter *.ps1) + @(Get-ChildItem -LiteralPath (Join-Path $root 'Tweaks') -Filter *.ps1)
$astOk = $true
foreach ($f in ($scan | Where-Object { $_.Name -ne 'Engine.ps1' })) {
    $ast = [System.Management.Automation.Language.Parser]::ParseFile($f.FullName, [ref]$null, [ref]$null)
    $allowed = @($allow[$f.Name])
    $cmds = $ast.FindAll({ param($a) $a -is [System.Management.Automation.Language.CommandAst] }, $true)
    foreach ($c in $cmds) {
        $n = $c.GetCommandName()
        if (-not $n -or ($dangerCmd -notcontains $n) -or ($allowed -contains $n)) { continue }
        $inside = Test-InsideAction $c
        if (-not $inside) { $astOk = $false }
        Assert $inside "$($f.Name):$($c.Extent.StartLineNumber) '$n' вне Invoke-KzAction"
    }
    $calls = $ast.FindAll({ param($a) $a -is [System.Management.Automation.Language.InvokeMemberExpressionAst] }, $true)
    foreach ($c in $calls) {
        $m = [string]$c.Member.Value
        if (($dangerMethod -notcontains $m) -or ($allowed -contains $m)) { continue }
        $inside = Test-InsideAction $c
        if (-not $inside) { $astOk = $false }
        Assert $inside "$($f.Name):$($c.Extent.StartLineNumber) '.$m()' вне Invoke-KzAction"
    }
}
Assert $astOk 'AST: каталог и экраны не меняют систему в обход ядра'

# ---------------------------------------------------------------------
Section 'Загрузка в тестовом режиме'
$dataDir = Join-Path ([System.IO.Path]::GetTempPath()) ('kz-test-' + [guid]::NewGuid().ToString('N'))
. (Join-Path $root 'Core\Engine.ps1')
. (Join-Path $root 'Core\Vdf.ps1')
. (Join-Path $root 'Core\System.ps1')
. (Join-Path $root 'Core\UI.ps1')
. (Join-Path $root 'Core\Screens.ps1')
. (Join-Path $root 'Core\Diagnostics.ps1')
Initialize-KzEngine -Mode Test -Root $root -DataDir $dataDir
Initialize-KzSystemInfo
foreach ($kzFile in @('Catalog', 'Gaming', 'System', 'Network', 'Security', 'Privacy', 'Interface', 'Apps', 'Profiles')) {
    . (Join-Path $root "Tweaks\$kzFile.ps1")
}
Assert ($script:KzTweaks.Count -ge 40) "каталог загружен ($($script:KzTweaks.Count) пунктов)"
Assert ($script:KzMode -eq 'Test') 'режим Test'

function Clear-Sandbox { [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($script:KzTestRoot, $false) }
# Снимок песочницы без учёта порядка значений и разделов (только чтение)
function Get-SandboxSnapshot {
    $lines = New-Object System.Collections.Generic.List[string]
    $base = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($script:KzTestRoot)
    if (-not $base) { return '' }
    $walk = {
        param($k, $path)
        foreach ($n in $k.GetValueNames()) {
            $v = $k.GetValue($n, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            if ($v -is [array]) { $v = (@($v) | ForEach-Object { "$_" }) -join ',' }
            $lines.Add("$path|$n|$($k.GetValueKind($n))|$v")
        }
        foreach ($s in $k.GetSubKeyNames()) {
            $sk = $k.OpenSubKey($s)
            $lines.Add("$path\$s\")
            & $walk $sk "$path\$s"
            $sk.Close()
        }
    }
    & $walk $base ''
    $base.Close()
    return ((@($lines) | Sort-Object) -join "`n")
}

# ---------------------------------------------------------------------
Section 'Валидация каталога'
$ids = @{}
$validKinds = @('Tweak', 'Action', 'Tool')
$validImpact = @('', 'Высокое', 'Среднее', 'Низкое')
$validTags = @('Защита', 'Необратимо', 'Функции')
$validReq = @('Win11', 'NVIDIA', 'Steam', 'CS2', 'SafeMode', 'NotSafeMode', 'Ram16')
$validTypes = @('DWord', 'QWord', 'String', 'ExpandString', 'MultiString', 'Binary')
$secIds = @($script:KzSections | ForEach-Object { $_.Id })
foreach ($t in $script:KzTweaks) {
    Assert (-not $ids.ContainsKey($t.Id)) "уникальный Id $($t.Id)"
    $ids[$t.Id] = $true
    Assert ($secIds -contains $t.Section) "$($t.Id): раздел '$($t.Section)'"
    Assert ([string]$t.Description).Length -gt 40 "$($t.Id): описание"
    Assert ($validKinds -contains $t.Kind) "$($t.Id): Kind"
    Assert ($validImpact -contains $t.Impact) "$($t.Id): Impact '$($t.Impact)'"
    foreach ($tag in @($t.Tags)) { Assert ($validTags -contains $tag) "$($t.Id): тег $tag" }
    foreach ($r in @($t.Requires)) { Assert ($validReq -contains $r) "$($t.Id): требование $r" }
    $entries = @($t.Registry) + @($t.Choices | ForEach-Object { @($_.Registry) })
    foreach ($e in $entries) {
        $okPath = $true
        try { [void](Get-KzRegLocation $e.Path) } catch { $okPath = $false }
        Assert $okPath "$($t.Id): путь $($e.Path)"
        Assert ($validTypes -contains $e.Type) "$($t.Id): тип $($e.Type) у $($e.Name)"
    }
    $keys = @{}
    foreach ($c in $t.Choices) {
        Assert ($c.Key -and -not $keys.ContainsKey($c.Key)) "$($t.Id): ключ варианта '$($c.Key)'"
        $keys[$c.Key] = $true
        Assert ([string]$c.Label).Length -gt 3 "$($t.Id): подпись варианта $($c.Key)"
        foreach ($r in @($c.Requires | Where-Object { $_ })) { Assert ($validReq -contains $r) "$($t.Id)/$($c.Key): требование $r" }
    }
    if ($t.DefaultChoice) { Assert ($keys.ContainsKey($t.DefaultChoice)) "$($t.Id): DefaultChoice" }
}
foreach ($p in $script:KzProfiles) {
    foreach ($it in @($p.Items)) {
        $t = Get-KzTweak $it.Id
        Assert ($null -ne $t) "профиль $($p.Id): твик $($it.Id)"
        if ($t -and $t.Choices.Count -gt 0) { Assert ($null -ne (Get-KzChoice $t $it.Choice)) "профиль $($p.Id): вариант $($it.Id)/$($it.Choice)" }
        if ($t -and $t.Choices.Count -eq 0) { Assert (-not $it.Choice) "профиль $($p.Id): у $($it.Id) нет вариантов" }
    }
    foreach ($m in @($p.Manual)) { Assert ($null -ne (Get-KzTweak $m)) "профиль $($p.Id): ручной шаг $m" }
}

# ---------------------------------------------------------------------
Section 'Применение и откат каждого твика (песочница реестра)'
if (-not $astOk) {
    Write-Host '  ПРОПУЩЕНО: AST-проверка не пройдена — прогон твиков небезопасен.' -ForegroundColor Red
    $script:Fail++
} else {
    $nicKey = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E972-E325-11CE-BFC1-08002bE10318}\0001'
    function Initialize-Seed($Tweak) {
        Clear-Sandbox
        # «Чистая Windows»: значения по умолчанию из каталога
        $entries = @($Tweak.Registry) + @($Tweak.Choices | ForEach-Object { @($_.Registry) })
        foreach ($e in $entries) {
            if (-not (Test-KzDeleteMarker $e.Default)) { Set-KzReg $e.Path $e.Name $e.Default $e.Type }
        }
        # Тестовая сетевая карта
        Set-KzReg $nicKey 'DriverDesc' 'Intel(R) Ethernet Connection Test' 'String'
        Set-KzReg $nicKey 'Characteristics' 0x84
        Set-KzReg $nicKey 'NetCfgInstanceId' '{00000000-0000-0000-0000-000000000001}' 'String'
        foreach ($kw in @('*EEE', '*FlowControl', '*InterruptModeration', '*LsoV2IPv4', '*RSS', '*JumboPacket')) { Set-KzReg "$nicKey\Ndi\Params\$kw" 'ParamDesc' $kw 'String' }
        Set-KzReg $nicKey '*EEE' '1' 'String'
        Set-KzReg $nicKey '*InterruptModeration' '1' 'String'
        # Службы, чтобы прошёл путь Set-KzServiceStart
        foreach ($s in @('DiagTrack', 'dmwappushservice', 'WerSvc', 'BDESVC', 'w32time')) { Set-KzReg "HKLM:\SYSTEM\CurrentControlSet\Services\$s" 'Start' 3 }
        Set-KzReg 'HKLM:\SYSTEM\CurrentControlSet\Services\DiagTrack\TriggerInfo\0' 'Type' 7
        # Автологгеры телеметрии как в Windows 11: AutoLogger-Diagtrack-Listener (имя из Windows 10) нет
        Set-KzReg "$script:KzAutologgerRoot\Diagtrack-Listener" 'Start' 1
        Set-KzReg "$script:KzAutologgerRoot\SQMLogger" 'Start' 0
        # Уведомления и значки трея
        Set-KzReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Test.App' 'Enabled' 1
        Set-KzReg 'HKCU:\Control Panel\NotifyIconSettings\123' 'IsPromoted' 0
        Set-KzReg 'HKCU:\Software\Microsoft\DirectX\UserGpuPreferences' 'DirectXUserGlobalSettings' 'VRROptimizeEnable=0;' 'String'
        # Wi-Fi адаптер Intel со списками вариантов драйвера (Ndi\Params\<имя>\enum)
        Set-KzReg $wifiKey 'DriverDesc' 'Intel(R) Wi-Fi 6 AX200 Test' 'String'
        Set-KzReg $wifiKey 'Characteristics' 0x84
        Set-KzReg $wifiKey 'NetCfgInstanceId' '{00000000-0000-0000-0000-000000000002}' 'String'
        $roam = "$wifiKey\Ndi\Params\RoamAggressiveness"
        Set-KzReg $roam 'default' '2' 'String'
        foreach ($i in 0..4) { Set-KzReg "$roam\enum" "$i" "$($i + 1). Уровень $i" 'String' }
        $mimo = "$wifiKey\Ndi\Params\MIMOPowerSaveMode"
        Set-KzReg $mimo 'default' '0' 'String'
        Set-KzReg "$mimo\enum" '0' 'Auto SMPS' 'String'; Set-KzReg "$mimo\enum" '1' 'Static SMPS' 'String'; Set-KzReg "$mimo\enum" '3' 'No SMPS' 'String'
        $bandKey = "$wifiKey\Ndi\Params\RoamingPreferredBandType"
        Set-KzReg $bandKey 'default' '0' 'String'
        Set-KzReg "$bandKey\enum" '0' '1. No Preference' 'String'; Set-KzReg "$bandKey\enum" '1' '2. Prefer 2.4GHz band' 'String'; Set-KzReg "$bandKey\enum" '2' '3. Prefer 5GHz band' 'String'
        Set-KzReg $wifiKey 'RoamAggressiveness' '2' 'String'
        # Видеокарта NVIDIA, интерфейс NetBIOS, программа под FTH, автологгеры, служба геолокации
        Set-KzReg $gpuKey 'MatchingDeviceId' 'pci\ven_10de&dev_1f15' 'String'
        Set-KzReg $gpuKey 'DriverDesc' 'NVIDIA GeForce Test' 'String'
        Set-KzReg "$script:KzNetbtRoot\Tcpip_{00000000-0000-0000-0000-000000000001}" 'NetbiosOptions' 0
        Set-KzReg "$script:KzFth\State" 'C:\Games\cs2.exe' 1
        foreach ($l in @('LwtNetLog', 'WdiContextLog')) { Set-KzReg "$script:KzAutologgerRoot\$l" 'Start' 1 }
        Set-KzReg 'HKLM:\SYSTEM\CurrentControlSet\Services\lfsvc' 'Start' 3
    }
    $wifiKey = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E972-E325-11CE-BFC1-08002bE10318}\0002'
    $gpuKey = "$script:KzGpuClass\0000"

    $tested = 0
    # Требуют настоящих файлов (Profile Inspector, скачанный Autoruns) — в песочнице не проверяются
    $skipIds = @('game.nvidia', 'tool.autoruns')
    foreach ($t in $script:KzTweaks) {
        if ($skipIds -contains $t.Id) { continue }
        # Твик без вариантов прогоняется один раз с $null. Не через «$x = if (...) {} else { @($null) }»:
        # такое присваивание даёт $null, и foreach по нему не выполняется ни разу (так было до 2.1.0).
        $choices = @($null)
        if ($t.Choices.Count -gt 0) { $choices = @($t.Choices | ForEach-Object { $_.Key }) }
        foreach ($ch in $choices) {
            Initialize-Seed $t
            $script:KzState = @{ Version = 1; Records = @{}; Flags = @{} }
            Save-KzState
            Clear-KzStatusCache
            $before = Get-SandboxSnapshot
            $label = "$($t.Id)$(if ($ch) { '/' + $ch })"
            $res = Invoke-KzApply $t $ch
            if (-not $res.Ok -and $res.Message -like 'Пропущено*') { if ($Verbose) { Write-Host "  skip $label ($($res.Message))" -ForegroundColor DarkGray }; continue }
            Assert $res.Ok "применение $label" $res.Message
            $tested++
            $c = Get-KzChoice $t $ch
            $st = Get-KzStatus $t
            if ($c -and @($c.Registry).Count -gt 0) { Assert ($st.Choice -eq $ch) "статус после применения $label" "получено: $($st.Choice) / $($st.Text)" }
            elseif (-not $c -and @($t.Registry).Count -gt 0) { Assert ($st.State -eq 'Applied') "статус после применения $label" "получено: $($st.State) / $($st.Text)" }
            if ($t.NoRevert) { continue }
            # Откат в «новом сеансе»: состояние читается из state.json
            $script:KzState = Read-KzState
            Assert ($null -ne (Get-KzRecord $t.Id)) "резервная копия сохранена: $label"
            $rv = Invoke-KzRevert $t
            Assert $rv.Ok "откат $label" $rv.Message
            $after = Get-SandboxSnapshot
            Assert ($before -eq $after) "откат вернул реестр к исходному: $label"
            Assert ($null -eq (Get-KzRecord $t.Id)) "запись удалена после отката: $label"
        }
    }
    Assert ($tested -ge 90) "проверено вариантов применения: $tested"

    # Откат без резервной копии — значения Windows по умолчанию
    foreach ($id in @('game.gamebar', 'ui.visual', 'game.win32prio', 'sec.uac')) {
        $t = Get-KzTweak $id
        Initialize-Seed $t
        $script:KzState = @{ Version = 1; Records = @{}; Flags = @{} }
        $rv = Invoke-KzRevert $t
        Assert $rv.Ok "откат без копии: $id" $rv.Message
        $st = Get-KzStatus $t
        Assert ($st.State -eq 'Default' -or $st.Choice -eq $t.DefaultChoice) "после отката без копии — по умолчанию: $id" "$($st.State)/$($st.Text)"
    }

    # Повторное применение не затирает исходные значения
    $t = Get-KzTweak 'game.win32prio'
    Initialize-Seed $t
    Set-KzReg 'HKLM:\SYSTEM\CurrentControlSet\Control\PriorityControl' 'Win32PrioritySeparation' 2
    $script:KzState = @{ Version = 1; Records = @{}; Flags = @{} }
    [void](Invoke-KzApply $t '18'); [void](Invoke-KzApply $t '26')
    $rec = Get-KzRecord 'game.win32prio'
    $e = @($rec.Registry | Where-Object { $_.Name -eq 'Win32PrioritySeparation' })[0]
    Assert ([int]$e.Value -eq 2) 'повторное применение сохраняет самое первое исходное значение' "сохранено: $($e.Value)"
    [void](Invoke-KzRevert $t)
    Assert ([int](Get-KzRegData 'HKLM:\SYSTEM\CurrentControlSet\Control\PriorityControl' 'Win32PrioritySeparation' 0) -eq 2) 'после отката — исходное значение 2'

    # Автологгеры телеметрии: Start=0 только в существующих разделах, статус их учитывает
    $t = Get-KzTweak 'priv.telemetry'
    $dl = "$script:KzAutologgerRoot\Diagtrack-Listener"
    Initialize-Seed $t
    $script:KzState = @{ Version = 1; Records = @{}; Flags = @{} }
    [void](Invoke-KzApply $t)
    Assert ([int](Get-KzRegData $dl 'Start' 1) -eq 0) 'телеметрия: автологгер Diagtrack-Listener выключен'
    Assert (-not (Test-KzRegKey "$script:KzAutologgerRoot\AutoLogger-Diagtrack-Listener")) 'телеметрия: отсутствующий раздел автологгера не создаётся'
    [void](Invoke-KzRevert $t)
    Assert ([int](Get-KzRegData $dl 'Start' 0) -eq 1) 'телеметрия: после отката автологгер снова включён'
    [void](Invoke-KzApply $t)
    Set-KzReg $dl 'Start' 1
    Clear-KzStatusCache
    $st = Get-KzStatus $t
    Assert ($st.State -eq 'Partial') 'телеметрия: включённый автологгер даёт статус «частично»' "$($st.State)/$($st.Text)"
    [void](Invoke-KzRevert $t)

    # Сеансы ETW: Start=0 только в существующих разделах
    $t = Get-KzTweak 'priv.etw'
    Initialize-Seed $t
    $script:KzState = @{ Version = 1; Records = @{}; Flags = @{} }
    [void](Invoke-KzApply $t)
    Assert ([int](Get-KzRegData "$script:KzAutologgerRoot\LwtNetLog" 'Start' 1) -eq 0) 'ETW: LwtNetLog выключен'
    Assert (-not (Test-KzRegKey "$script:KzAutologgerRoot\DiagLog")) 'ETW: отсутствующий раздел автологгера не создаётся'
    Clear-KzStatusCache
    Assert ((Get-KzStatus $t).State -eq 'Applied') 'ETW: статус «применено» по существующим разделам' "$((Get-KzStatus $t).Text)"
    [void](Invoke-KzRevert $t)
    Assert ([int](Get-KzRegData "$script:KzAutologgerRoot\LwtNetLog" 'Start' 0) -eq 1) 'ETW: после отката LwtNetLog снова включён'

    # Wi-Fi: значения берутся из списков вариантов драйвера, проводная карта не затрагивается
    Initialize-Seed (Get-KzTweak 'net.wifi')
    $plan = @(Get-KzWifiPlan)
    $pv = @{}
    foreach ($p in $plan) { $pv[$p.Name] = $p.Value }
    Assert ($pv['RoamAggressiveness'] -eq '0') 'Wi-Fi: минимальная агрессивность роуминга' "$($pv['RoamAggressiveness'])"
    Assert ($pv['MIMOPowerSaveMode'] -eq '3') 'Wi-Fi: MIMO без SMPS' "$($pv['MIMOPowerSaveMode'])"
    Assert ($pv['RoamingPreferredBandType'] -eq '2') 'Wi-Fi: предпочтение 5 ГГц' "$($pv['RoamingPreferredBandType'])"
    Assert (@($plan | Where-Object { $_.Nic -notmatch 'Wi-Fi' }).Count -eq 0) 'Wi-Fi: проводная карта не затрагивается'

    # FTH: список программ очищается, откат его возвращает
    $t = Get-KzTweak 'game.fth'
    Initialize-Seed $t
    $script:KzState = @{ Version = 1; Records = @{}; Flags = @{} }
    [void](Invoke-KzApply $t)
    Assert (@(Get-KzFthPrograms).Count -eq 0) 'FTH: список программ очищен'
    [void](Invoke-KzRevert $t)
    Assert (@(Get-KzFthPrograms).Count -eq 1) 'FTH: после отката список возвращён'

    # Игровой сеанс: в режиме Test применяется и сразу возвращается, флаг и RunOnce снимаются
    $t = Get-KzTweak 'tool.session'
    Initialize-Seed $t
    $script:KzState = @{ Version = 1; Records = @{}; Flags = @{} }
    $script:KzTestCalls.Clear()
    $res = Invoke-KzApply $t 'max'
    $calls = @($script:KzTestCalls)
    Assert $res.Ok 'сеанс: запуск' $res.Message
    Assert (@($calls | Where-Object { $_ -like '*IDLEDISABLE 1' }).Count -eq 1) 'сеанс: простой процессора выключался'
    Assert (@($calls | Where-Object { $_ -like '*autoconfig enabled=no*' }).Count -eq 1 -and @($calls | Where-Object { $_ -like '*autoconfig enabled=yes*' }).Count -eq 1) 'сеанс: Wi-Fi выключен и возвращён'
    Assert ($null -eq (Get-KzFlag 'GameSession')) 'сеанс: флаг снят после выхода из игры'
    Assert (-not (Get-KzRegValue $script:KzRunOnce $script:KzSessionRunOnce).Exists) 'сеанс: запись RunOnce удалена'
    $cmd = Get-KzSessionRestoreCommand @{ IdleOld = 0; Wifi = 'Беспроводная сеть' }
    Assert ($cmd -like '*IDLEDISABLE 0*' -and $cmd -like '*interface="Беспроводная сеть"*') 'сеанс: команда возврата для RunOnce' $cmd
    # Прерванный сеанс (окно закрыли посреди игры) возвращается при следующем запуске
    $script:KzState.Flags['GameSession'] = @{ Services = @('WSearch'); Wifi = 'Wi-Fi Test'; IdleOld = 0 }
    Set-KzReg $script:KzRunOnce $script:KzSessionRunOnce 'cmd.exe /c "x"' 'String'
    $script:KzTestCalls.Clear()
    Assert (Restore-KzGameSession) 'сеанс: прерванный сеанс восстанавливается'
    $calls = @($script:KzTestCalls)
    Assert (@($calls | Where-Object { $_ -like '*IDLEDISABLE 0' }).Count -eq 1 -and @($calls | Where-Object { $_ -like 'ACTION*служб*' }).Count -eq 1) 'сеанс: простой процессора и службы возвращены'
    Assert (-not (Get-KzRegValue $script:KzRunOnce $script:KzSessionRunOnce).Exists -and $null -eq (Get-KzFlag 'GameSession')) 'сеанс: RunOnce и флаг сняты'

    # cs2_video.txt во временной папке Steam: статус, исходные значения для отката, запись только через Invoke-KzAction
    $steamTmp = Join-Path $dataDir 'Steam'
    $cfgDir = Join-Path $steamTmp 'userdata\123\730\local\cfg'
    [void](New-Item -ItemType Directory -Path $cfgDir -Force)
    $vfile = Join-Path $cfgDir 'cs2_video.txt'
    [System.IO.File]::WriteAllText($vfile, "`"video.cfg`"`n{`n`t`"Version`"`t`t`"17`"`n`t`"setting.fullscreen`"`t`t`"0`"`n`t`"setting.coop_fullscreen`"`t`t`"1`"`n`t`"setting.mat_vsync`"`t`t`"1`"`n}`n")
    $sysSave = $script:KzSys
    $script:KzSys = [pscustomobject]@{ IsWin11 = $true; Build = 26200; HasNvidia = $true; RamGB = 32; SafeMode = $false; SteamPath = $steamTmp; Cs2Path = (Join-Path $steamTmp 'cs2.exe'); CpuName = 'Test CPU'; LogicalCpus = 16; IsLaptop = $false; Gpus = @() }
    $t = Get-KzTweak 'game.cs2.video'
    Clear-KzStatusCache
    Assert ((Get-KzStatus $t).State -eq 'Default') 'CS2 video: окно — статус «по умолчанию»' "$((Get-KzStatus $t).Text)"
    $script:KzState = @{ Version = 1; Records = @{}; Flags = @{} }
    $script:KzTestCalls.Clear()
    $res = Invoke-KzApply $t
    $old = (Get-KzRecord 'game.cs2.video').Data.Old[$vfile]
    Assert ($res.Ok -and $old['setting.fullscreen'] -eq '0' -and $old['setting.r_low_latency'] -eq $script:KzAbsent) 'CS2 video: исходные значения сохранены, отсутствующий ключ помечен' $res.Message
    Assert (@($script:KzTestCalls | Where-Object { $_ -like "ACTION CS2: *cs2_video.txt" }).Count -eq 1) 'CS2 video: файл записывается только через Invoke-KzAction'
    [System.IO.File]::WriteAllText($vfile, "`"video.cfg`"`n{`n`t`"setting.fullscreen`"`t`t`"1`"`n`t`"setting.coop_fullscreen`"`t`t`"0`"`n`t`"setting.mat_vsync`"`t`t`"0`"`n`t`"setting.r_low_latency`"`t`t`"1`"`n}`n")
    Clear-KzStatusCache
    Assert ((Get-KzStatus $t).State -eq 'Applied') 'CS2 video: полный экран — статус «применено»' "$((Get-KzStatus $t).Text)"
    $script:KzSys = $sysSave
    Clear-KzStatusCache

    # Защита песочницы: запись вне неё невозможна
    $blocked = $false
    try { Assert-KzSandbox ([pscustomobject]@{ Hive = 'HKLM'; SubKey = 'SOFTWARE\X' }) 'HKLM:\SOFTWARE\X' } catch { $blocked = $true }
    Assert $blocked 'запись вне песочницы блокируется'
    $roSet = $false; $roExt = $false
    $script:KzMode = 'ReadOnly'
    try { Set-KzReg 'HKCU:\Software\KzNever' 'X' 1 } catch { $roSet = $true }
    # Безвредная команда не из списка разрешённых должна быть отклонена ещё до запуска
    try { [void](Invoke-KzExternal 'cmd.exe' @('/c', 'echo', 'kz') -ReadOnly) } catch { $roExt = $true }
    $script:KzMode = 'Test'
    Assert ($roSet -and $roExt) 'режим «только чтение» запрещает изменения и неразрешённые команды'
    Assert (-not (Test-Path 'HKCU:\Software\KzNever')) 'в режиме «только чтение» ничего не записано'
    $calls = @($script:KzTestCalls)
    Assert ($calls.Count -gt 0) "внешние вызовы перехвачены ($($calls.Count))"
}

# ---------------------------------------------------------------------
Section 'Файлы hosts и VDF'
$lines = @('127.0.0.1 localhost', '', '# [Telemetry Block]', '0.0.0.0 v10.events.data.microsoft.com', '# >>> KazumaOptimizer: telemetry', '0.0.0.0 x', '# <<< KazumaOptimizer: telemetry', '1.2.3.4 my.host')
$clean = Remove-KzHostsLines $lines 'telemetry' $script:KzTelemetryHosts
Assert ((@($clean) -join '|') -eq '127.0.0.1 localhost||1.2.3.4 my.host') 'hosts: удаляются старый и новый блоки, чужие строки сохраняются' (@($clean) -join '|')

# Синтетический файл: | — перевод строки, \t — табуляция; в Path экранированы \\ и \"
$vdf = ('"UserLocalConfigStore"|{|\t"system"|\t{|\t\t"EnableGameOverlay"\t\t"1"|\t\t"Path"\t\t"C:\\Games\\\"x\""|\t}|\t"apps"|\t{|\t\t"730"|\t\t{|\t\t\t"LaunchOptions"\t\t"-novid +fps_max 0"|\t\t}|\t}|}|' -replace '\|', "`n") -replace '\\t', "`t"
$nodes = ConvertFrom-KzVdf $vdf
Assert ((ConvertTo-KzVdf $nodes) -eq $vdf) 'VDF: файл записывается без изменений'
Assert ((Get-KzVdfValue $nodes @('UserLocalConfigStore', 'apps', '730', 'LaunchOptions')) -eq '-novid +fps_max 0') 'VDF: чтение вложенного значения'
Assert ((Get-KzVdfValue $nodes @('UserLocalConfigStore', 'system', 'Path')) -eq 'C:\Games\"x"') 'VDF: экранирование'
Assert (Set-KzVdfValue $nodes @('UserLocalConfigStore', 'system', 'EnableGameOverlay') '0') 'VDF: изменение значения'
Assert (Set-KzVdfValue $nodes @('UserLocalConfigStore', 'streaming_v2', 'EnableStreaming') '0') 'VDF: создание раздела'
$out = ConvertTo-KzVdf $nodes
Assert ($out.Contains("`t`t`"EnableGameOverlay`"`t`t`"0`"") -and $out.Contains('"streaming_v2"') -and $out.Contains('-novid +fps_max 0')) 'VDF: прочие ключи сохранены'
Assert (Remove-KzVdfValue $nodes @('UserLocalConfigStore', 'system', 'Path')) 'VDF: удаление значения'
Assert ($null -eq (Get-KzVdfValue $nodes @('UserLocalConfigStore', 'system', 'Path')) -and (Get-KzVdfValue $nodes @('UserLocalConfigStore', 'system', 'EnableGameOverlay')) -eq '0') 'VDF: удалено только нужное значение'
Assert (-not (Remove-KzVdfValue $nodes @('UserLocalConfigStore', 'nope', 'x'))) 'VDF: удаление несуществующего значения ничего не ломает'

# ---------------------------------------------------------------------
Section 'Схема питания (регрессия 2.0.0)'
$pp = [System.IO.File]::ReadAllText((Join-Path $root 'Scripts\PowerPlan.ps1'), [System.Text.Encoding]::UTF8)
$ppCode = (($pp -split "`r?`n") | Where-Object { $_ -notmatch '^\s*#' }) -join "`n"
Assert ($ppCode -notmatch 'e73a048d-bf27-4f12-9731-8b2076e8891f') 'схема питания: батарея (критический заряд) не трогается'
Assert ($ppCode -notmatch '4f971e89-eebd-4455-a8de-9e59040e7347') 'схема питания: кнопка питания и крышка не трогаются'
Assert ($ppCode -notmatch 'c36f0eb4-2988-4a70-8eee-0884fc2c2433 50') 'схема питания: без объединения ввода-вывода 50 мс'
Assert ($ppCode -notmatch '0e796bdb-100d-47d6-a2d5-f7d2daa51f51 0 20') 'схема питания: «Сбалансированная» не пишет 20 в «пароль при пробуждении»'
Assert ($ppCode -match 'abfc2519-3608-4c2a-94ea-171b0ed546ab 0 1') 'схема питания: от батареи ноутбук может уснуть'

# ---------------------------------------------------------------------
Section 'Разбор данных диагностики'
Assert ((Get-KzRamChannel 'P0 CHANNEL A DIMM 0') -eq 'A') 'память: канал из «P0 CHANNEL A»'
Assert ((Get-KzRamChannel 'ChannelB-DIMM0') -eq 'B') 'память: канал из «ChannelB-DIMM0»'
Assert ((Get-KzRamChannel 'DIMM_A2') -eq 'A') 'память: канал из «DIMM_A2»'
Assert ($null -eq (Get-KzRamChannel 'BANK 0 DIMM 0')) 'память: неизвестная подпись — канал не определяется'
$m = { param($x) [pscustomobject]@{ Slot = $x } }
Assert (Test-KzRamSingleChannel @((& $m 'ChannelA-DIMM0'), (& $m 'ChannelA-DIMM1'))) 'память: две планки в канале A — одноканальный режим'
Assert (-not (Test-KzRamSingleChannel @((& $m 'P0 CHANNEL A'), (& $m 'P0 CHANNEL B')))) 'память: каналы A и B — двухканальный режим'
Assert (-not (Test-KzRamSingleChannel @((& $m 'BANK 0'), (& $m 'BANK 1')))) 'память: без подписи каналов предупреждения нет'
Assert ((Test-KzIntegratedGpuName 'AMD Radeon(TM) Graphics') -and (Test-KzIntegratedGpuName 'Intel(R) UHD Graphics 770')) 'видео: встроенная графика распознаётся'
Assert (-not (Test-KzIntegratedGpuName 'NVIDIA GeForce RTX 4070') -and -not (Test-KzIntegratedGpuName 'AMD Radeon RX 7800 XT') -and -not (Test-KzIntegratedGpuName 'Intel(R) Arc(TM) A770 Graphics')) 'видео: дискретные видеокарты не считаются встроенными'
$w = ConvertFrom-KzWlanText "    Name                   : Wi-Fi`r`n    Channel                : 36`r`n    Signal                 : 82%"
Assert ($w.Channel -eq 36 -and $w.Signal -eq 82 -and $w.Name -eq 'Wi-Fi') 'Wi-Fi: разбор английского вывода netsh'
$w = ConvertFrom-KzWlanText "    Имя                    : Беспроводная сеть`n    Канал                  : 6`n    Сигнал                 : 55%"
Assert ($w.Channel -eq 6 -and $w.Signal -eq 55 -and $w.Name -eq 'Беспроводная сеть') 'Wi-Fi: разбор русского вывода netsh'
Assert (@(Get-KzCompatFlags '~ DISABLEDXMAXIMIZEDWINDOWEDMODE').Count -eq 0) 'совместимость: галочка «без оптимизации во весь экран» не считается проблемой'
Assert ((@(Get-KzCompatFlags '~ RUNASADMIN WIN8RTM') -join ',') -eq 'RUNASADMIN,WIN8RTM') 'совместимость: прочие флаги находятся'
$blob = [byte[]](0x41, 0, 0, 0, 0x28, 0, 0, 0, 0xFE, 0xFF, 2, 0, 0x00, 0xEE, 0x02, 0x00, 0, 0, 0, 0, 8, 0, 32, 0)
Assert ((Get-KzAudioRate $blob) -eq 192000) 'звук: частота из формата устройства'

# ---------------------------------------------------------------------
Section 'Отрисовка экранов'
$script:KzUi.Preview = $true
$script:KzUi.VT = $true
$script:KzUi.Width = 100
$script:KzUi.Height = 30
Clear-Sandbox
$script:KzState = @{ Version = 1; Records = @{}; Flags = @{} }
Clear-KzStatusCache
$renderOk = $true
try {
    Show-KzMainMenu
    foreach ($p in $script:KzProfiles) { Show-KzProfileChecklist $p }
    foreach ($sec in $script:KzSections) { Show-KzSection $sec }
    foreach ($t in $script:KzTweaks) { if (-not $t.Screen) { Show-KzTweak $t @('Главное меню', 'Тест') } }
    Show-KzInstallApps
    Show-KzDiagnostics
    Show-KzInterrupts
    $fake = @(0..7 | ForEach-Object { [pscustomobject]@{ Cpu = $_; Busy = 12.5; Dpc = $(if ($_ -eq 0) { 1.5 } else { 0.05 }); Isr = 0.02; DpcRate = 1234.5; IntRate = 23456.7 } })
    Show-KzInterrupts -Data $fake -Timer @(15.625, 0.5, 1.0)
    Assert (@(Get-KzInterruptRows $fake | Where-Object { $_.Text -match 'Device Tweaker' }).Count -eq 1) 'замер DPC: перегруженное ядро замечено'
    Show-KzRollback
    Show-KzLog
} catch { $renderOk = $false; Write-Host "  $($_.Exception.Message) $($_.ScriptStackTrace)" -ForegroundColor Red }
Assert $renderOk 'все экраны отрисовываются без ошибок'
$wide = @($script:KzUi.PreviewOut | Where-Object { (Get-KzVisLen $_) -gt 99 })
Assert ($wide.Count -eq 0) 'строки не шире окна' "$($wide.Count) строк"
Assert ($script:KzUi.PreviewOut.Count -gt 500) "кадров отрисовано: $([int]($script:KzUi.PreviewOut.Count / 30))"

# ---------------------------------------------------------------------
Clear-Sandbox
Remove-Item -LiteralPath $dataDir -Recurse -Force -ErrorAction SilentlyContinue
Write-Host ''
$color = if ($script:Fail -eq 0) { 'Green' } else { 'Red' }
Write-Host ("Итог: пройдено {0}, ошибок {1}" -f $script:Pass, $script:Fail) -ForegroundColor $color
if ($script:Fail -gt 0) { exit 1 }
exit 0
