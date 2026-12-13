# =====================================================================
#  Умный запуск CS2: проверка сети -> сглаживание потерь -> игра -> «чёрный ящик» -> отчёт.
#
#  1. Быстрая проверка сети (NetCheck.ps1) и история: не портится ли она обычно в это время.
#  2. cl_net_buffer_ticks — штатная настройка CS2 «Буферизация для сглаживания джиттера и потери
#     пакетов»: 0 при чистой сети, 1-2 тика при потерях. Записывается во все профили Steam.
#  3. Запуск CS2 через Steam. Во время матча раз в секунду — пинги до роутера, провайдера и Valve,
#     раз в 10 секунд — частота процессора, память, температура и ограничения видеокарты.
#     Если игра подключена к серверу сообщества (Cybershoke и др.) по ссылке — раз в 3 секунды ещё и
#     стандартный запрос состояния (A2S_INFO, как у браузера серверов): видно, тормозит сервер или сеть.
#  4. После игры: в какие минуты было плохо и почему. Журналы — %LOCALAPPDATA%\KazumaOptimizer\Sessions.
#
#  Прав администратора не требует, в игру не вмешивается (только пинги и чтение счётчиков).
#  Клавиша F9 в игре переключает сглаживание 0 -> 1 -> 2 (строка в csgo\cfg\autoexec.cfg).
#
#  powershell -NoProfile -ExecutionPolicy Bypass -File Scripts\PlayCs2.ps1 [-CheckSeconds 20] [-NoLaunch] [-Restore]
#    -NoLaunch — не запускать игру, а подождать уже открытую;  -Restore — вернуть всё как было
# =====================================================================
param([ValidateRange(5, 120)][int]$CheckSeconds = 20, [switch]$NoLaunch, [switch]$Restore)

$script:PcDir = Join-Path $env:LOCALAPPDATA 'KazumaOptimizer'
$script:PcSaved = Join-Path $script:PcDir 'play-cs2.json'
$script:PcKey = 'F9'
$script:PcBindLine = 'bind "F9" "toggle cl_net_buffer_ticks 0 1 2" // Kazuma Optimizer: сглаживание потерь'

# ---------------------------------------------------------------------
#  Расчёты (проверяются в Tests\Run-Tests.ps1)
# ---------------------------------------------------------------------
# Сколько тиков сглаживания нужно. Сеть сейчас чистая, но в эти же часы за последние трое суток портилась — ставим 1:
# потери появляются посреди матча, а менять настройку тогда уже некогда
function Get-PcBuffer([double]$Loss, [int]$Jitter, $History, [datetime]$Now) {
    if ($Loss -ge 3 -or $Jitter -ge 40) { return [pscustomobject]@{ Ticks = 2; Why = 'сеть сейчас теряет много пакетов' } }
    if ($Loss -ge 0.5 -or $Jitter -ge 16) { return [pscustomobject]@{ Ticks = 1; Why = 'сеть сейчас теряет пакеты' } }
    $inv = [Globalization.CultureInfo]::InvariantCulture
    foreach ($h in @($History)) {
        if (-not $h -or $h.Level -eq 'good') { continue }
        $t = [datetime]::MinValue
        if (-not [datetime]::TryParseExact([string]$h.Time, 'yyyy-MM-dd HH:mm', $inv, [Globalization.DateTimeStyles]::None, [ref]$t)) { continue }
        if (($Now - $t).TotalHours -gt 72 -or $t -gt $Now) { continue }
        $d = [Math]::Abs(($Now.TimeOfDay - $t.TimeOfDay).TotalMinutes)
        if ([Math]::Min($d, 1440 - $d) -le 90) { return [pscustomobject]@{ Ticks = 1; Why = "сейчас чисто, но в это время сеть недавно портилась ($($t.ToString('dd.MM HH:mm')))" } }
    }
    return [pscustomobject]@{ Ticks = 0; Why = 'сеть чистая — сглаживание не нужно, задержка минимальная' }
}

# Последний сервер сообщества из журнала Steam: «steam://rungameid/730//+connect%20IP:порт».
# Подключение по ссылке может само запустить игру, поэтому берём и строки за 10 минут до её старта
function Get-PcServerFromLog([string]$Text, [datetime]$GameStart) {
    $inv = [Globalization.CultureInfo]::InvariantCulture
    $found = $null
    foreach ($m in [regex]::Matches($Text, '(?m)^\[(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d)\] ExecuteSteamURL: .*?connect(?:%20| |/)(\d{1,3}(?:\.\d{1,3}){3}):(\d{1,5})')) {
        $t = [datetime]::ParseExact($m.Groups[1].Value, 'yyyy-MM-dd HH:mm:ss', $inv)
        if ($t -ge $GameStart.AddMinutes(-10)) { $found = [pscustomobject]@{ Address = $m.Groups[2].Value; Port = [int]$m.Groups[3].Value } }
    }
    return $found
}

# Ответ A2S_INFO: имя сервера, карта, игроки. $null — это не он
function ConvertFrom-PcServerInfo([byte[]]$Bytes) {
    if (-not $Bytes -or $Bytes.Length -lt 12 -or $Bytes[4] -ne 0x49) { return $null }
    $p = 6; $f = @()
    foreach ($i in 1..4) {
        $e = [Array]::IndexOf($Bytes, [byte]0, $p)
        if ($e -lt 0) { return $null }
        $f += [Text.Encoding]::UTF8.GetString($Bytes, $p, $e - $p); $p = $e + 1
    }
    if ($p + 3 -ge $Bytes.Length) { return $null }
    [pscustomobject]@{ Name = ($f[0] -replace '[\x00-\x1f\x7f-\x9f]', '').Trim(); Map = $f[1]; Players = [int]$Bytes[$p + 2] }
}

# Что было не так в каждую минуту. Минута: Time, Router, Isp, Valve (потери, %), Cpu (частота, % от базовой), GpuTemp, GpuSlow, FreeMb,
# ServerName, ServerLoss (запросы без ответа, %), ServerMs (медиана ответа)
function Get-PcProblems($Minutes) {
    $list = @($Minutes)
    $cpu = @($list | Where-Object { $_.Cpu -gt 0 } | ForEach-Object { [double]$_.Cpu } | Sort-Object)
    $norm = if ($cpu.Count -gt 0) { $cpu[[int][Math]::Floor(($cpu.Count - 1) / 2)] } else { 0 }
    # Обычное время ответа каждого сервера — с ним сравниваются отдельные минуты
    $usual = @{}
    foreach ($g in @($list | Where-Object { $_.ServerName -and $_.ServerMs -gt 0 } | Group-Object ServerName)) { $x = @($g.Group | ForEach-Object { [int]$_.ServerMs } | Sort-Object); $usual[$g.Name] = $x[[int][Math]::Floor(($x.Count - 1) / 2)] }
    foreach ($m in $list) {
        $why = @()
        if ($m.Valve -ge 2) {
            $why += if ($m.Router -ge 2) { 'потери дома: кабель, Wi-Fi или роутер' } elseif ($m.Isp -ge 2) { 'потери на линии до провайдера' } else { 'потери у провайдера или дальше' }
        }
        elseif ($m.ServerName -and ($m.ServerLoss -ge 15 -or ($m.ServerMs -gt 0 -and $m.ServerMs -ge $usual[$m.ServerName] + 30))) { $why += "тормозил сам сервер $($m.ServerName)" }
        if ($m.Cpu -gt 0 -and $norm -gt 0 -and $m.Cpu -lt $norm * 0.8) { $why += 'процессор сбросил частоту' }
        if ($m.GpuSlow) { $why += 'видеокарта сбросила частоту от нагрева' }
        if ($m.FreeMb -gt 0 -and $m.FreeMb -lt 700) { $why += 'заканчивается оперативная память' }
        if ($why.Count -gt 0) { [pscustomobject]@{ Time = $m.Time; Loss = $m.Valve; Why = $why } }
    }
}

function Get-PcSummary($Minutes) {
    $all = @($Minutes)
    if ($all.Count -eq 0) { return @('Матч слишком короткий — данных нет.') }
    $bad = @(Get-PcProblems $all)
    $out = @("Игра шла $($all.Count) мин.")
    foreach ($g in @($all | Where-Object { $_.ServerName } | Group-Object ServerName)) {
        $ms = @($g.Group | Where-Object { $_.ServerMs -gt 0 } | ForEach-Object { [int]$_.ServerMs } | Sort-Object)
        $lost = '{0:N1}' -f ($g.Group | Measure-Object ServerLoss -Average).Average
        $out += "Сервер «$($g.Name)», $($g.Count) мин: $(if ($ms.Count) { "отвечал за $($ms[[int][Math]::Floor(($ms.Count - 1) / 2)]) мс, " })без ответа $lost % запросов."
    }
    if ($bad.Count -eq 0) { return $out + 'Сеть, частоты, температура и память всё время были в норме.' }
    foreach ($g in @($bad | ForEach-Object { $b = $_; $_.Why | ForEach-Object { [pscustomobject]@{ Why = $_; Time = $b.Time; Loss = $b.Loss } } } | Group-Object Why | Sort-Object Count -Descending)) {
        $times = @($g.Group | ForEach-Object { $_.Time })
        $shown = ($times | Select-Object -First 8) -join ', '
        if ($times.Count -gt 8) { $shown += " и ещё $($times.Count - 8)" }
        $max = ($g.Group | Measure-Object Loss -Maximum).Maximum
        $out += "$($g.Name): $($times.Count) мин из $($all.Count)$(if ($g.Name -like 'потери*') { ', до {0:N0} %' -f $max }) — в $shown."
    }
    if (@($bad | Where-Object { "$($_.Why)" -match 'процессор|видеокарта|память' }).Count -eq 0) { $out += $(if (@($bad | Where-Object { "$($_.Why)" -match 'тормозил' }).Count) { 'Компьютер при этом работал ровно.' } else { 'Компьютер при этом работал ровно: дело только в сети.' }) }
    return $out
}

# Наша строка в autoexec.cfg: добавить или убрать, остальное содержимое не меняется
function Edit-PcAutoexec([string]$Text, [bool]$Add) {
    $lines = @($Text -split "`r?`n" | Where-Object { $_ -notmatch 'Kazuma Optimizer: сглаживание потерь' })
    $t = ($lines -join "`r`n").TrimEnd("`r", "`n")
    if ($Add) { if ($t) { $t += "`r`n" }; $t += $script:PcBindLine + "`r`n" } elseif ($t) { $t += "`r`n" }
    return $t
}

$utf8 = New-Object System.Text.UTF8Encoding($false)

function Find-PcGame {
    $steam = [string](Get-ItemProperty 'HKCU:\Software\Valve\Steam' -ErrorAction SilentlyContinue).SteamPath -replace '/', '\'
    if (-not $steam) { throw 'Steam не найден.' }
    $libs = @($steam)
    $lf = Join-Path $steam 'steamapps\libraryfolders.vdf'
    if (Test-Path -LiteralPath $lf) { $libs += @([regex]::Matches([IO.File]::ReadAllText($lf), '"path"\s+"([^"]+)"') | ForEach-Object { $_.Groups[1].Value -replace '\\\\', '\' }) }
    foreach ($l in $libs) { $d = Join-Path $l 'steamapps\common\Counter-Strike Global Offensive\game\csgo'; if (Test-Path -LiteralPath (Join-Path $d 'pak01_dir.vpk')) { return [pscustomobject]@{ Steam = $steam; Csgo = $d } } }
    throw 'CS2 не найдена в библиотеках Steam.'
}
function Get-PcProfiles([string]$Steam) { @(Get-ChildItem -Path (Join-Path $Steam 'userdata\*\730\local\cfg\cs2_machine_convars.vcfg') -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName }) }

# Value = $null — вернуть сохранённые значения
function Set-PcBuffer([string]$Steam, $Value) {
    $saved = @{}
    if (Test-Path -LiteralPath $script:PcSaved) { foreach ($p in ([IO.File]::ReadAllText($script:PcSaved) | ConvertFrom-Json).PSObject.Properties) { $saved[$p.Name] = [string]$p.Value } }
    $n = 0
    foreach ($f in (Get-PcProfiles $Steam)) {
        $doc = Read-KzVdfFile $f
        $node = Find-KzVdfNode $doc.Nodes @('config', 'convars')
        if (-not $node -or $null -eq $node.Children) { continue }
        $cur = Get-KzVdfValue $doc.Nodes @('config', 'convars', 'cl_net_buffer_ticks')
        if (-not $saved.ContainsKey($f)) { $saved[$f] = if ($null -eq $cur) { '0' } else { $cur } }
        $new = if ($null -eq $Value) { $saved[$f] } else { "$Value" }
        if (Set-KzVdfValue $doc.Nodes @('config', 'convars', 'cl_net_buffer_ticks') $new) { [IO.File]::WriteAllText($f, (Get-KzVdfText $doc), $utf8) }
        $n++
    }
    if ($null -ne $Value) { [void](New-Item -ItemType Directory -Path $script:PcDir -Force); [IO.File]::WriteAllText($script:PcSaved, (ConvertTo-Json $saved), $utf8) }
    elseif (Test-Path -LiteralPath $script:PcSaved) { Remove-Item -LiteralPath $script:PcSaved -Force }
    return $n
}

function Update-PcKey($Game, [bool]$Add) {
    $path = Join-Path $Game.Csgo 'cfg\autoexec.cfg'
    $old = if (Test-Path -LiteralPath $path) { [IO.File]::ReadAllText($path) } else { '' }
    if ($Add -and $old.Contains($script:PcBindLine)) { return $true }
    if ($Add) {
        # Клавиша уже занята в каком-нибудь профиле — не трогаем
        foreach ($k in @(Get-ChildItem -Path (Join-Path $Game.Steam 'userdata\*\730\local\cfg\cs2_user_keys_0_slot0.vcfg') -ErrorAction SilentlyContinue)) {
            $m = [regex]::Match([IO.File]::ReadAllText($k.FullName), '"' + $script:PcKey + '"\s+"([^"]*)"')
            if ($m.Success -and $m.Groups[1].Value -ne '<unbound>' -and $m.Groups[1].Value -notmatch 'cl_net_buffer_ticks') { return $false }
        }
    }
    $new = Edit-PcAutoexec $old $Add
    if ($new) { [IO.File]::WriteAllText($path, $new, $utf8) } elseif (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
    return $true
}

# Новые строки журнала Steam с прошлого чтения. $State: Path, Pos
function Read-PcNewLog($State) {
    try {
        $fs = [IO.File]::Open($State.Path, 'Open', 'Read', 'ReadWrite, Delete')
        try {
            if ($fs.Length -lt $State.Pos) { $State.Pos = 0 }   # журнал начат заново
            [void]$fs.Seek($State.Pos, 'Begin')
            $b = New-Object byte[] ([int][Math]::Min(4MB, $fs.Length - $State.Pos))
            $n = $fs.Read($b, 0, $b.Length); $State.Pos += $n
            return [Text.Encoding]::UTF8.GetString($b, 0, $n)
        } finally { $fs.Dispose() }
    } catch { return '' }
}

# Один запрос состояния серверу. Время ответа включает и дорогу, и задержку самого сервера. Ms = -1 — ответа нет
function Request-PcServer($S) {
    $r = [pscustomobject]@{ Ms = -1; Info = $null }
    $q = [byte[]]((0xFF, 0xFF, 0xFF, 0xFF, 0x54) + [Text.Encoding]::ASCII.GetBytes('Source Engine Query') + 0)
    try {
        if (-not $S.Udp) { $S.Udp = New-Object System.Net.Sockets.UdpClient; $S.Udp.Client.ReceiveTimeout = 500; $S.Udp.Connect($S.Address, $S.Port) }
        $from = New-Object System.Net.IPEndPoint ([System.Net.IPAddress]::Any, 0)
        while ($S.Udp.Available -gt 0) { [void]$S.Udp.Receive([ref]$from) }   # опоздавшие ответы на прошлые запросы
        foreach ($try in 1, 2) {
            $msg = [byte[]]($q + $S.Challenge)
            $clock = [Diagnostics.Stopwatch]::StartNew()
            [void]$S.Udp.Send($msg, $msg.Length)
            $b = $S.Udp.Receive([ref]$from)
            $ms = [int]$clock.ElapsedMilliseconds
            if ($b.Length -ge 9 -and $b[4] -eq 0x41) { $S.Challenge = [byte[]]$b[5..8]; continue }   # сервер просит повторить с кодом
            $r.Info = ConvertFrom-PcServerInfo $b
            if ($r.Info) { $r.Ms = $ms }
            break
        }
    } catch { }
    return $r
}

function Watch-PcGame($Process, $Net, [string]$SteamLog) {
    $t = @()
    if ($Net.Gateway) { $t += [pscustomobject]@{ Kind = 'Router'; Address = $Net.Gateway } }
    if ($Net.Isp) { $t += [pscustomobject]@{ Kind = 'Isp'; Address = $Net.Isp } }
    foreach ($ip in @(@($Net.Regions)[0].Relays | Select-Object -First 2) + @(@($Net.Regions | Select-Object -Skip 1 -First 2) | ForEach-Object { @($_.Relays)[0] })) { if ($ip) { $t += [pscustomobject]@{ Kind = 'Valve'; Address = $ip } } }
    [void](New-Item -ItemType Directory -Path $script:PcDir -Force)
    $gpuFile = Join-Path $script:PcDir "gpu-$PID.tmp"
    $log = @{ Path = $SteamLog; Pos = [long]0 }
    if ($SteamLog -and (Test-Path -LiteralPath $SteamLog)) { $log.Pos = [Math]::Max([long]0, (Get-Item -LiteralPath $SteamLog).Length - 1MB) }
    $started = try { $Process.StartTime } catch { Get-Date }
    $srv = $null
    $smi = $null
    try { $smi = Start-Process 'nvidia-smi.exe' -ArgumentList '--query-gpu=temperature.gpu,clocks_throttle_reasons.active --format=csv,noheader,nounits -l 10' -RedirectStandardOutput $gpuFile -WindowStyle Hidden -PassThru } catch { }
    $minutes = New-Object System.Collections.Generic.List[object]
    $pend = New-Object System.Collections.Generic.List[object]
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $tick = 0; $gpuSeen = 0
    $new = { @{ Time = (Get-Date).ToString('HH:mm'); Sent = @{ Router = 0; Isp = 0; Valve = 0 }; Lost = @{ Router = 0; Isp = 0; Valve = 0 }; Cpu = @(); Free = 0; SrvMs = @(); SrvLost = 0; SrvName = ''; Temp = 0; Slow = $false; Until = $clock.Elapsed.TotalSeconds + 60 } }
    $cur = & $new
    $close = {
        $pc = { param($k) if ($cur.Sent[$k]) { [Math]::Round(100.0 * $cur.Lost[$k] / $cur.Sent[$k], 1) } else { 0 } }
        $minutes.Add([pscustomobject]@{ Time = $cur.Time; Router = (& $pc 'Router'); Isp = (& $pc 'Isp'); Valve = (& $pc 'Valve'); Cpu = $(if ($cur.Cpu.Count) { [int]($cur.Cpu | Measure-Object -Average).Average } else { 0 }); GpuTemp = $cur.Temp; GpuSlow = $cur.Slow; FreeMb = $cur.Free
                ServerName = $cur.SrvName; ServerLoss = $(if ($cur.SrvMs.Count + $cur.SrvLost) { [Math]::Round(100.0 * $cur.SrvLost / ($cur.SrvMs.Count + $cur.SrvLost), 1) } else { 0 })
                ServerMs = $(if ($cur.SrvMs.Count) { $x = @($cur.SrvMs | Sort-Object); $x[[int][Math]::Floor(($x.Count - 1) / 2)] } else { 0 })
            })
    }
    try {
        while (-not $Process.HasExited) {
            foreach ($x in $t) { $pend.Add([pscustomobject]@{ Kind = $x.Kind; Probe = (Send-NcPing $x.Address) }) }
            for ($i = $pend.Count - 1; $i -ge 0; $i--) {
                $ms = Get-NcResult $pend[$i].Probe
                if ($null -eq $ms) { continue }
                $cur.Sent[$pend[$i].Kind]++
                if ($ms -lt 0) { $cur.Lost[$pend[$i].Kind]++ }
                $pend[$i].Probe.Ping.Dispose(); $pend.RemoveAt($i)
            }
            if ($SteamLog -and $tick % 10 -eq 0) {
                $f = Get-PcServerFromLog (Read-PcNewLog $log) $started
                if ($f -and (-not $srv -or $srv.Address -ne $f.Address -or $srv.Port -ne $f.Port)) {
                    if ($srv -and $srv.Udp) { $srv.Udp.Close() }
                    $srv = @{ Address = $f.Address; Port = $f.Port; Udp = $null; Challenge = [byte[]]@(); Name = ''; Map = ''; Streak = 0 }
                }
            }
            if ($srv -and $tick % 3 -eq 1) {
                $a = Request-PcServer $srv
                if ($a.Ms -ge 0) {
                    # Молчал, а ответил уже с другой картой — это смена карты, а не сбой
                    if ($srv.Streak -and $srv.Map -and $srv.Map -ne $a.Info.Map) { $cur.SrvLost = [Math]::Max(0, $cur.SrvLost - $srv.Streak) }
                    $srv.Streak = 0; $srv.Map = $a.Info.Map; $srv.Name = $a.Info.Name
                    $cur.SrvMs += $a.Ms; $cur.SrvName = $srv.Name
                } elseif ($srv.Name) { $srv.Streak++; $cur.SrvLost++; $cur.SrvName = $srv.Name }   # ни разу не ответил — сервер запросы не принимает, не считаем
            }
            if ($tick % 10 -eq 0) {
                try {
                    $c = Get-CimInstance Win32_PerfFormattedData_Counters_ProcessorInformation -Filter "Name='_Total'" -Property PercentProcessorPerformance -ErrorAction Stop
                    $cur.Cpu += [double]$c.PercentProcessorPerformance
                    $cur.Free = [int]((Get-CimInstance Win32_OperatingSystem -Property FreePhysicalMemory).FreePhysicalMemory / 1024)
                } catch { }
                if ($smi) {
                    try {
                        $fs = [IO.File]::Open($gpuFile, 'Open', 'Read', 'ReadWrite'); $rd = New-Object IO.StreamReader($fs); $rows = @($rd.ReadToEnd() -split "`r?`n" | Where-Object { $_ -match ',' }); $rd.Dispose()
                        foreach ($g in @($rows | Select-Object -Skip $gpuSeen)) {
                            $a = $g -split ',\s*'
                            $cur.Temp = [Math]::Max($cur.Temp, [int][double]::Parse($a[0], [Globalization.CultureInfo]::InvariantCulture))
                            if (([Convert]::ToInt64($a[1].Trim(), 16) -band 0x68) -ne 0) { $cur.Slow = $true }   # нагрев: 0x08, 0x20, 0x40
                        }
                        $gpuSeen = $rows.Count
                    } catch { }
                }
            }
            $tick++
            if ($clock.Elapsed.TotalSeconds -ge $cur.Until) { & $close; $cur = & $new }
            $wait = $tick * 1000 - $clock.ElapsedMilliseconds
            if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
        }
        if ($cur.Sent.Valve -ge 60) { & $close }
    } finally {
        if ($srv -and $srv.Udp) { $srv.Udp.Close() }
        if ($smi -and -not $smi.HasExited) { $smi.Kill(); [void]$smi.WaitForExit(2000) }
        Remove-Item -LiteralPath $gpuFile -Force -ErrorAction SilentlyContinue
    }
    return $minutes.ToArray()
}

if ($MyInvocation.InvocationName -eq '.') { return }

# ---------------------------------------------------------------------
$ErrorActionPreference = 'Stop'
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }
. (Join-Path $PSScriptRoot 'NetCheck.ps1') -Seconds $CheckSeconds
. (Join-Path (Split-Path $PSScriptRoot -Parent) 'Core\Vdf.ps1')

try {
    $game = Find-PcGame
    $cs = Get-Process cs2 -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($Restore) {
        if ($cs) { throw 'Сначала закройте CS2.' }
        Write-Host "  Сглаживание возвращено к исходному, профилей: $(Set-PcBuffer $game.Steam $null)."
        [void](Update-PcKey $game $false)
        Write-Host '  Клавиша F9 убрана из autoexec.cfg. В самой игре, если нужно: unbind F9.'
        exit 0
    }
    try { $Host.UI.RawUI.WindowTitle = 'Умный запуск CS2' } catch { }
    $history = if (Test-Path -LiteralPath $script:NcHistory) { @(Import-Csv -LiteralPath $script:NcHistory -Encoding UTF8) } else { @() }
    $Seconds = $CheckSeconds
    [void](Invoke-NcCheck)
    $v = $script:NcLast.Verdict
    $buf = Get-PcBuffer $v.Loss $v.Jitter $history (Get-Date)
    Write-Host ''
    if ($cs) {
        Write-Host "  CS2 уже открыта — настройку в файле не меняю. Нужное сглаживание: $($buf.Ticks) (в игре — клавиша F9)." -ForegroundColor Yellow
    } else {
        $n = Set-PcBuffer $game.Steam $buf.Ticks
        Write-Host "  Сглаживание: $($buf.Ticks) тик(а) — $($buf.Why). Профилей: $n." -ForegroundColor Cyan
        if (Update-PcKey $game $true) { Write-Host '  Начало лагать посреди матча — нажмите F9: сглаживание 0 → 1 → 2.' -ForegroundColor Cyan }
        else { Write-Host '  Клавиша F9 у вас занята. Включить сглаживание в игре: cl_net_buffer_ticks 1 в консоли.' -ForegroundColor DarkYellow }
        if (-not $NoLaunch) { Write-Host '  Запускаю CS2...' -ForegroundColor Green; Start-Process 'steam://rungameid/730' }
    }
    $limit = (Get-Date).AddMinutes(4)
    while (-not $cs -and (Get-Date) -lt $limit) { Start-Sleep -Seconds 2; $cs = Get-Process cs2 -ErrorAction SilentlyContinue | Select-Object -First 1 }
    if (-not $cs) { throw 'CS2 не запустилась за 4 минуты.' }
    Write-Host '  «Чёрный ящик» включён. Играйте, окно не закрывайте — отчёт появится после выхода из игры.' -ForegroundColor Green
    try { (Get-Process -Id $PID).PriorityClass = 'BelowNormal' } catch { }
    $minutes = @(Watch-PcGame $cs $script:NcLast (Join-Path $game.Steam 'logs\console_log.txt'))
    Write-Host ''
    Write-Host '  ИТОГ МАТЧА' -ForegroundColor Cyan
    foreach ($l in (Get-PcSummary $minutes)) { Write-NcWrapped $l 'White' }
    if ($minutes.Count -gt 0) {
        $dir = Join-Path $script:PcDir 'Sessions'
        [void](New-Item -ItemType Directory -Path $dir -Force)
        $file = Join-Path $dir ((Get-Date).ToString('yyyy-MM-dd_HH-mm') + '.csv')
        $minutes | Export-Csv -LiteralPath $file -NoTypeInformation -Encoding UTF8
        Write-Host "  Подробности по минутам: $file" -ForegroundColor DarkGray
    }
} catch { Write-Host ''; Write-Host "  Ошибка: $($_.Exception.Message)" -ForegroundColor Red }
if (-not [Console]::IsInputRedirected) { Write-Host ''; Write-Host '  Нажмите любую клавишу...' -ForegroundColor DarkGray; [void][Console]::ReadKey($true) }
