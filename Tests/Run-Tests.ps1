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
    }

    $tested = 0
    # Требуют настоящих файлов (Profile Inspector, скачанный Autoruns) — в песочнице не проверяются
    $skipIds = @('game.nvidia', 'tool.autoruns')
    foreach ($t in $script:KzTweaks) {
        if ($skipIds -contains $t.Id) { continue }
        $choices =if ($t.Choices.Count -gt 0) { @($t.Choices | ForEach-Object { $_.Key }) } else { @($null) }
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
    Assert ($tested -ge 45)"проверено вариантов применения: $tested"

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
