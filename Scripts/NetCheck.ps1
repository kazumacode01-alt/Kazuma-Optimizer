# =====================================================================
#  Проверка интернета перед игрой в CS2: потери, пинг и скачки пинга
#  по всей цепочке — роутер, провайдер, ближайший адрес, серверы Valve,
#  а также путь: через какие сети идёт трафик и изменился ли он с прошлого раза.
#  Ничего не меняет и не требует прав администратора: только пинги
#  (около 10 КБ/с), поэтому запускать можно и во время матча.
#
#  powershell -NoProfile -ExecutionPolicy Bypass -File Scripts\NetCheck.ps1 [-Seconds 60] [-Once] [-Details]
#  Загрузка только функций (для тестов): . Scripts\NetCheck.ps1
# =====================================================================
param([ValidateRange(5, 900)][int]$Seconds = 60, [switch]$Once, [switch]$Details)

# Порог «плохо» — как у самой CS2 (cl_hud_telemetry_net_misdelivery_poor = 2 %); скачок в 1 тик = 15,6 мс
$script:NcLossOk = 0.5
$script:NcLossBad = 2.0
$script:NcJitterWarn = 16
$script:NcJitterBad = 40
$script:NcIntervalMs = 400
$script:NcTimeoutMs = 1000
$script:NcNear = '1.1.1.1'
$script:NcHistory = Join-Path $env:LOCALAPPDATA 'KazumaOptimizer\netcheck.csv'
$script:NcPathFile = Join-Path $env:LOCALAPPDATA 'KazumaOptimizer\netpath.json'
$script:NcHome = 'Провайдер'

# Понятные имена сетей по номеру AS; остальные называются так, как записаны в реестре
$script:NcNets = @{
    '32590' = 'Valve'; '13335' = 'Cloudflare'; '15169' = 'Google'; '9198' = 'Казахтелеком'; '50482' = 'Казахтелеком'; '41798' = 'Транстелеком KZ'
    '9002' = 'RETN'; '1299' = 'Arelion (Telia)'; '3257' = 'GTT'; '6453' = 'Tata'; '4637' = 'Telstra'; '3356' = 'Lumen'; '174' = 'Cogent'
    '2914' = 'NTT'; '6939' = 'Hurricane Electric'; '12389' = 'Ростелеком'; '20485' = 'ТТК'; '3216' = 'Билайн'; '8359' = 'МТС'; '31133' = 'МегаФон'
}

# Точки Valve (Steam Datagram Relay), через которые CS2 идёт на серверы. Адреса берутся из Steam Web API,
# эти — запас на случай, если API не ответит (12.12.2026).
$script:NcCities = @{
    sto = 'Стокгольм'; sto2 = 'Стокгольм'; waw = 'Варшава'; vie = 'Вена'; fra = 'Франкфурт'; ams = 'Амстердам'; par = 'Париж'
    lhr = 'Лондон'; mad = 'Мадрид'; dxb = 'Дубай'; bom2 = 'Мумбаи'; maa2 = 'Ченнаи'; sgp = 'Сингапур'; hkg = 'Гонконг'
    tyo = 'Токио'; seo = 'Сеул'; syd = 'Сидней'; jnb = 'Йоханнесбург'; iad = 'Вашингтон'; ord = 'Чикаго'; atl = 'Атланта'
    dfw = 'Даллас'; lax = 'Лос-Анджелес'; sea = 'Сиэтл'; gru = 'Сан-Паулу'; scl = 'Сантьяго'; lim = 'Лима'; eze = 'Буэнос-Айрес'
}
$script:NcFallback = @{
    sto = @('162.254.198.41'); sto2 = @('155.133.252.37'); waw = @('155.133.230.100'); vie = @('146.66.155.66'); fra = @('155.133.226.68')
    ams = @('155.133.248.36'); dxb = @('185.25.183.163'); sgp = @('103.10.124.116'); hkg = @('103.28.54.163'); iad = @('162.254.192.88')
}

# ---------------------------------------------------------------------
#  Расчёты (проверяются в Tests\Run-Tests.ps1)
# ---------------------------------------------------------------------
# Статистика по списку ответов: время в мс или -1, если пакет потерян
function Get-NcStats([int[]]$Samples) {
    $all = @($Samples)
    $ok = @($all | Where-Object { $_ -ge 0 } | Sort-Object)
    $r = [pscustomobject]@{ Sent = $all.Count; Lost = $all.Count - $ok.Count; Loss = 0.0; Ping = $null; Jitter = $null }
    if ($all.Count -gt 0) { $r.Loss = 100.0 * $r.Lost / $all.Count }
    if ($ok.Count -gt 0) {
        $r.Ping = $ok[[int][Math]::Floor(($ok.Count - 1) / 2)]
        $r.Jitter = $ok[[int][Math]::Floor(($ok.Count - 1) * 0.95)] - $r.Ping
    }
    return $r
}

# Регион из нескольких релеев. Релей, который теряет намного больше соседа, — сбой самого релея
# (игра возьмёт другой), а не интернета: он не учитывается.
function Get-NcRegion([string]$Name, $RelaySamples) {
    $stats = @(foreach ($s in $RelaySamples) { Get-NcStats $s })
    $min = ($stats | Measure-Object Loss -Minimum).Minimum
    $use = @($stats | Where-Object { $_.Loss -le $min + 15 -and $null -ne $_.Ping })
    if ($use.Count -eq 0) { $use = $stats }
    $sent = ($use | Measure-Object Sent -Sum).Sum
    $lost = ($use | Measure-Object Lost -Sum).Sum
    $best = @($use | Sort-Object { if ($null -eq $_.Ping) { 99999 } else { $_.Ping } })[0]
    [pscustomobject]@{
        Name = $Name; Sent = $sent; Lost = $lost; Loss = $(if ($sent -gt 0) { 100.0 * $lost / $sent } else { 100.0 })
        Ping = $best.Ping; Jitter = $best.Jitter
    }
}

# Вывод: можно ли играть, где теряется и что делать.
# $D: Router, Isp, Near (Get-NcStats или $null), Regions, Wifi, WifiSignal, DownMbps, UpMbps, GameRunning
function Get-NcVerdict($D) {
    $regions = @($D.Regions)
    $sent = ($regions | Measure-Object Sent -Sum).Sum
    $lost = ($regions | Measure-Object Lost -Sum).Sum
    $noNet = (-not $sent) -or ($lost -eq $sent)
    $loss = if ($sent) { 100.0 * $lost / $sent } else { 100.0 }
    $best = @($regions | Where-Object { $null -ne $_.Ping } | Sort-Object Ping)[0]
    $jitter = if ($best) { [int]$best.Jitter } else { 0 }
    $v = [pscustomobject]@{ Level = 'good'; Title = ''; Cause = 'ok'; Where = ''; Advice = @(); Loss = $loss; Jitter = $jitter; Best = $best; Buffer = 0 }

    $nearDead = $D.Near -and $D.Near.Loss -ge 100
    if ($noNet -and ($nearDead -or -not $D.Near)) {
        $v.Level = 'bad'; $v.Cause = 'offline'; $v.Title = 'ИНТЕРНЕТА НЕТ'
        $v.Where = if ($D.Router -and $D.Router.Loss -lt 100) { 'Роутер отвечает, а дальше связи нет.' } else { 'Не отвечает даже роутер.' }
        $v.Advice = @('Проверьте кабель и перезагрузите роутер. Не помогло — звоните провайдеру.')
        return $v
    }
    if ($noNet) {
        $v.Level = 'bad'; $v.Cause = 'valve'; $v.Title = 'СЕРВЕРЫ VALVE НЕ ОТВЕЧАЮТ'
        $v.Where = 'Интернет работает, но ни одна точка Valve не ответила: сбой у Valve или блокировка пингов по пути.'
        $v.Advice = @('Проверьте, заходит ли в сеть сам Steam, и повторите проверку через несколько минут.')
        return $v
    }

    if ($loss -ge $script:NcLossBad -or $jitter -ge $script:NcJitterBad) { $v.Level = 'bad'; $v.Title = 'РЕЙТИНГ ЛУЧШЕ НЕ ИГРАТЬ' }
    elseif ($loss -ge $script:NcLossOk -or $jitter -ge $script:NcJitterWarn) { $v.Level = 'warn'; $v.Title = 'ИГРАТЬ МОЖНО, НО ВОЗМОЖНЫ РЫВКИ' }
    else { $v.Title = 'ИНТЕРНЕТ В ПОРЯДКЕ, МОЖНО ИГРАТЬ' }
    if ($loss -ge 3 -or $jitter -ge $script:NcJitterBad) { $v.Buffer = 2 } elseif ($v.Level -ne 'good') { $v.Buffer = 1 }

    $lossy = $loss -ge $script:NcLossOk
    $busy = -not $D.GameRunning -and ($D.DownMbps -ge 10 -or $D.UpMbps -ge 3)
    # Узел виноват, только если портит то же, что испорчено до Valve: роутеры часто отвечают на пинг с задержкой,
    # а игровой трафик при этом проходит нормально
    $jumpy = $jitter -ge $script:NcJitterWarn
    $isBad = { param($n) $n -and $n.Loss -lt 100 -and (($lossy -and $n.Loss -ge 1 -and $n.Lost -ge 2) -or ($jumpy -and $n.Jitter -ge $script:NcJitterWarn)) }
    $routerBad = & $isBad $D.Router
    $ispBad = & $isBad $D.Isp
    $advice = @()
    if ($v.Level -ne 'good') {
        if ($routerBad) {
            $v.Cause = 'home'; $v.Where = 'Проблема дома: связь портится уже между компьютером и роутером.'
            if ($D.Wifi) { $advice += "Вы играете по Wi-Fi$(if ($D.WifiSignal) { " (сигнал $($D.WifiSignal) %)" }). Подключитесь кабелем или сядьте ближе к роутеру и включите 5 ГГц." }
            else { $advice += 'Замените сетевой кабель, попробуйте другой порт роутера и перезагрузите роутер.' }
        } elseif ($ispBad) {
            $v.Cause = 'line'; $v.Where = 'Проблема между роутером и провайдером: линия или забитый канал.'
            $advice += 'Остановите загрузки на других устройствах (телефоны, ТВ, облако) и перезагрузите роутер.'
            $advice += 'Если не помогло — это линия провайдера: нужна заявка.'
        } elseif ($lossy -and (($D.Near -and $D.Near.Loss -ge $script:NcLossOk -and $D.Near.Lost -ge 2) -or
                @($regions | Where-Object { $_.Loss -ge $script:NcLossOk }).Count * 2 -gt $regions.Count)) {
            $v.Cause = 'isp'; $v.Where = 'Дома всё чисто. Потери начинаются в сети провайдера или сразу за ней.'
            $advice += 'Настройками компьютера это не исправить. Можно переподключить интернет в роутере (страница роутера → WAN/Интернет → отключить и подключить; перезагрузка делает то же) и проверить ещё раз: программа покажет, изменился ли путь.'
            $advice += 'Повторяется — отправьте провайдеру текст для поддержки (клавиша C).'
        } else {
            $v.Cause = 'far'; $v.Where = 'Дома всё чисто. Портится дальний путь до части серверов Valve.'
            $advice += 'Попробуйте позже или другой регион: часто это перегрузка магистрали, и она проходит сама.'
        }
    }
    # Один регион заметно хуже остальных — советуем не его
    $badNames = @($regions | Where-Object { $_.Loss -ge $loss + 3 } | ForEach-Object { $_.Name })
    if ($badNames.Count -gt 0 -and $badNames.Count -lt $regions.Count) { $advice += "Хуже остальных: $($badNames -join ', '). Этот регион лучше не выбирать." }
    if ($busy) { $advice += ('Сейчас что-то качает: приём {0:N1}, отдача {1:N1} Мбит/с. Закройте загрузки Steam, торренты, облако и повторите.' -f $D.DownMbps, $D.UpMbps) }
    if ($v.Buffer -gt 0) { $advice += "На это время в CS2: Настройки → Игра → «Буферизация для сглаживания джиттера и потери пакетов» → $($v.Buffer) тик$(if ($v.Buffer -eq 2) { 'а' }) (добавит около $($v.Buffer * 16) мс задержки)." }
    if ($best -and $best.Ping -ge 100) { $advice += "Пинг до ближайшего региона ($($best.Name)) — $($best.Ping) мс: это расстояние и маршрут, а не потери." }
    $v.Advice = $advice
    return $v
}

# Внутренние адреса (дом, сеть провайдера, CGNAT 100.64.0.0/10): владельца в реестре у них нет
function Test-NcPrivate([string]$Ip) {
    return ($Ip -match '^(10\.|127\.|169\.254\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.)')
}

# Имя сети из ответа реестра: «KAZTELECOM-AS - JSC Kazakhtelecom, KZ» -> «JSC Kazakhtelecom»
function Get-NcNetName([string]$Asn, [string]$Raw) {
    if ($script:NcNets.ContainsKey($Asn)) { return $script:NcNets[$Asn] }
    $n = ($Raw -split ' - ', 2)[-1] -replace ',\s*[A-Z]{2}\s*$', ''
    if ($n.Trim()) { return $n.Trim() }
    return "AS$Asn"
}

# Путь как список сетей без повторов. Узлы без ответа и без известного владельца пропускаются.
function Get-NcChain($Hops) {
    $chain = @()
    foreach ($h in @($Hops)) { if ($h.Net -and ($chain.Count -eq 0 -or $chain[-1] -ne $h.Net)) { $chain += [string]$h.Net } }
    return $chain
}

# Одна и та же дорога, если короткий список целиком входит в длинный по порядку:
# узел, который в этот раз промолчал, — не смена пути
function Test-NcSameChain([string[]]$A, [string[]]$B) {
    $short = @($A); $long = @($B)
    if ($short.Count -gt $long.Count) { $short, $long = $long, $short }
    $i = 0
    foreach ($x in $long) { if ($i -lt $short.Count -and $short[$i] -eq $x) { $i++ } }
    return ($i -eq $short.Count)
}

# Сравнение путей двух проверок. Path: Dest, Name, Chain, Hops (Ttl, Address). Сравниваются одинаковые адреса назначения.
# State: first — не с чем сравнить, same — тот же, nodes — другие узлы тех же сетей, networks — другие сети
function Compare-NcPaths($Old, $New) {
    $r = [pscustomobject]@{ State = 'first'; Changes = @() }
    foreach ($n in @($New)) {
        $o = @(@($Old) | Where-Object { $_ -and $_.Dest -eq $n.Dest })[0]
        if (-not $o) { continue }
        if ($r.State -eq 'first') { $r.State = 'same' }
        if (-not (Test-NcSameChain @($o.Chain) @($n.Chain))) {
            $r.State = 'networks'
            $r.Changes += [pscustomobject]@{ Name = $n.Name; Old = @($o.Chain); New = @($n.Chain) }
            continue
        }
        foreach ($h in @($n.Hops)) {
            $was = @(@($o.Hops) | Where-Object { $_.Ttl -eq $h.Ttl })[0]
            if ($was -and $was.Address -and $h.Address -and $was.Address -ne $h.Address -and $r.State -eq 'same') { $r.State = 'nodes' }
        }
    }
    return $r
}

# С какого узла теряется: первый узел, после которого потери есть на всех отвечающих узлах до конца пути.
# Потери только на одном узле посередине — это он сам лениво отвечает на пинг. Мало потерь — $null: назвать узел нельзя.
function Get-NcLossPoint($Hops, $Dest) {
    if (-not $Dest -or $Dest.Lost -lt 5 -or $Dest.Loss -lt $script:NcLossBad) { return $null }
    $point = $null
    $list = @($Hops | Where-Object { $_.Stats -and $_.Stats.Loss -lt 100 })
    for ($i = $list.Count - 1; $i -ge 0; $i--) {
        if ($list[$i].Stats.Lost -lt 2 -or $list[$i].Stats.Loss -lt $Dest.Loss / 3) { break }
        $point = $list[$i]
    }
    return $point
}

function Format-NcChain([string[]]$Chain) { return ((@('Дом') + @($Chain)) -join ' → ') }

# Текст для поддержки: только адреса узлов и цифры, без внешнего IP и данных компьютера
function Get-NcReport($D, $V, [datetime]$When, [string]$IspAddress, $Paths = @()) {
    $f = { param($s) '{0} из {1} ({2:N1} %)' -f $s.Lost, $s.Sent, $s.Loss }
    $l = @("Здравствуйте. $($When.ToString('dd.MM.yyyy HH:mm')) (UTC$($When.ToString('zzz'))) теряются пакеты, подключение $(if ($D.Wifi) { 'по Wi-Fi' } else { 'по кабелю' }).")
    if ($D.Router -and $D.Router.Loss -lt 100) { $l += "До роутера: потеряно $(& $f $D.Router)." }
    if ($D.Isp -and $D.Isp.Loss -lt 100) { $l += "До вашего узла ${IspAddress}: потеряно $(& $f $D.Isp)." }
    if ($D.Near) { $l += "До $($script:NcNear): потеряно $(& $f $D.Near), пинг $($D.Near.Ping) мс." }
    foreach ($r in @($D.Regions)) { $l += "До серверов Valve, $($r.Name): потеряно $(& $f $r), пинг $($r.Ping) мс." }
    $l += $(switch ($V.Cause) {
            'isp'  { 'Мой роутер и линия до вас чистые, потери начинаются дальше. Проверьте, пожалуйста, вашу сеть и внешние каналы.' }
            'line' { 'Потери или скачки есть уже до вашего первого узла. Проверьте, пожалуйста, линию и порт.' }
            default { 'Проверьте, пожалуйста, линию и внешние каналы.' }
        })
    # Конкретная просьба: у провайдера несколько внешних каналов, и Valve идёт не через тот же, что ближайший адрес
    $toValve = @(@($Paths) | Where-Object { $_.Kind -eq 'valve' })[0]
    $toNear = @(@($Paths) | Where-Object { $_.Kind -eq 'near' })[0]
    if ($toValve) {
        $l += "Путь до Valve (AS32590): $(@($toValve.Chain) -join ' → ')."
        $a = @($toValve.Chain | Where-Object { $_ -ne $script:NcHome })[0]
        $b = if ($toNear) { @($toNear.Chain | Where-Object { $_ -ne $script:NcHome })[0] }
        if ($a -and $b -and $a -ne $b -and $a -ne 'Valve' -and $b -ne 'Cloudflare') { $l += "До $($script:NcNear) вы отправляете трафик через $b, а до Valve — через $a. Можно ли направить трафик до AS32590 через ${b}?" }
    }
    return ($l -join "`r`n")
}

# ---------------------------------------------------------------------
#  Сбор данных
# ---------------------------------------------------------------------
function Send-NcPing([string]$Address) {
    $p = New-Object System.Net.NetworkInformation.Ping
    [pscustomobject]@{ Ping = $p; Task = $p.SendPingAsync($Address, $script:NcTimeoutMs) }
}

# Ответ в мс, -1 — потерян, $null — ещё ждём
function Get-NcResult($Probe) {
    if (-not $Probe.Task.IsCompleted) { return $null }
    if ([string]$Probe.Task.Status -eq 'RanToCompletion' -and [string]$Probe.Task.Result.Status -eq 'Success') { return [int]$Probe.Task.Result.RoundtripTime }
    return -1
}

# Отвечает ли адрес: лучший ответ из трёх попыток, $null — молчит
function Test-NcAddress([string[]]$Addresses) {
    $best = @{}
    foreach ($i in 1..3) {
        $batch = @($Addresses | ForEach-Object { [pscustomobject]@{ Address = $_; Probe = (Send-NcPing $_) } })
        Start-Sleep -Milliseconds ($script:NcTimeoutMs + 50)
        foreach ($b in $batch) {
            $ms = Get-NcResult $b.Probe
            if ($null -ne $ms -and $ms -ge 0 -and (-not $best.ContainsKey($b.Address) -or $ms -lt $best[$b.Address])) { $best[$b.Address] = $ms }
        }
    }
    return $best
}

function Get-NcConnection {
    $c = [pscustomobject]@{ Index = 0; Name = ''; Gateway = $null; Wifi = $false; Signal = $null; Link = '' }
    $route = @(Find-NetRoute -RemoteIPAddress $script:NcNear -ErrorAction SilentlyContinue | Where-Object { $_.NextHop })[0]
    if (-not $route) { return $c }
    $c.Index = $route.InterfaceIndex
    if ($route.NextHop -ne '0.0.0.0') { $c.Gateway = $route.NextHop }
    $a = Get-NetAdapter -InterfaceIndex $route.InterfaceIndex -ErrorAction SilentlyContinue
    if ($a) {
        $c.Name = $a.Name; $c.Link = $a.LinkSpeed
        $c.Wifi = ([string]$a.PhysicalMediaType -match '802\.11' -or [int]$a.NdisPhysicalMedium -eq 9)
    }
    if ($c.Wifi) {
        $m = [regex]::Match([string](& netsh.exe wlan show interfaces | Out-String), ':\s*(\d{1,3})%')
        if ($m.Success) { $c.Signal = [int]$m.Groups[1].Value }
    }
    return $c
}

# Первый узел после роутера, который отвечает на обычный пинг
function Get-NcIspNode([string]$Gateway) {
    $p = New-Object System.Net.NetworkInformation.Ping
    foreach ($ttl in 2..4) {
        foreach ($try in 1..2) {
            try { $r = $p.Send($script:NcNear, 700, (New-Object byte[] 32), (New-Object System.Net.NetworkInformation.PingOptions($ttl, $true))) } catch { continue }
            if ([string]$r.Status -eq 'Success') { return $null }
            if ([string]$r.Status -ne 'TtlExpired') { continue }
            $addr = $r.Address.ToString()
            if ($addr -eq $Gateway) { break }
            if ((Test-NcAddress @($addr)).ContainsKey($addr)) { return $addr }
            break
        }
    }
    return $null
}

# Четыре ближайших по пингу города Valve, до трёх релеев в каждом
function Get-NcRegions {
    $relays = @{}
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $cfg = Invoke-RestMethod -Uri 'https://api.steampowered.com/ISteamApps/GetSDRConfig/v1/?appid=730' -TimeoutSec 8 -UseBasicParsing
        foreach ($p in $cfg.pops.PSObject.Properties) {
            $ips = @($p.Value.relays | ForEach-Object { $_.ipv4 } | Where-Object { $_ -match '^\d+\.\d+\.\d+\.\d+$' })
            if ($script:NcCities.ContainsKey($p.Name) -and $ips.Count -gt 0) { $relays[$p.Name] = $ips }
        }
    } catch { }
    if ($relays.Count -lt 5) { $relays = $script:NcFallback }
    $city = @{}
    foreach ($code in $relays.Keys) {
        $n = $script:NcCities[$code]
        if (-not $city.ContainsKey($n)) { $city[$n] = @() }
        $city[$n] += @($relays[$code] | Sort-Object | Select-Object -First 2)   # сортировка — чтобы сравнивать одни и те же адреса
    }
    $alive = Test-NcAddress @($city.Values | ForEach-Object { $_ })
    $list = foreach ($n in $city.Keys) {
        $ok = @($city[$n] | Where-Object { $alive.ContainsKey($_) } | Sort-Object { $alive[$_] } | Select-Object -First 3)
        if ($ok.Count -gt 0) { [pscustomobject]@{ Name = $n; Relays = $ok; Ping = $alive[$ok[0]]; Trace = @($ok | Sort-Object)[0] } }
    }
    return @($list | Sort-Object Ping | Select-Object -First 4)
}

# Узлы до нескольких адресов сразу: пинги с ограниченным временем жизни (как tracert, но параллельно)
function Get-NcRoutes($Targets) {
    $max = 24
    $buf = New-Object byte[] 32
    $found = @{}; $end = @{}
    foreach ($t in $Targets) { $found[$t.Dest] = @{}; $end[$t.Dest] = $max }
    foreach ($try in 1..3) {
        $batch = New-Object System.Collections.Generic.List[object]
        foreach ($t in $Targets) {
            for ($ttl = 1; $ttl -le $end[$t.Dest]; $ttl++) {
                if ($found[$t.Dest].ContainsKey($ttl)) { continue }
                $p = New-Object System.Net.NetworkInformation.Ping
                $task = $p.SendPingAsync([string]$t.Dest, $script:NcTimeoutMs, $buf, (New-Object System.Net.NetworkInformation.PingOptions($ttl, $true)))
                $batch.Add([pscustomobject]@{ Ping = $p; Task = $task; Dest = $t.Dest; Ttl = $ttl })
            }
        }
        Start-Sleep -Milliseconds ($script:NcTimeoutMs + 100)
        foreach ($b in $batch) {
            if ([string]$b.Task.Status -eq 'RanToCompletion') {
                $st = [string]$b.Task.Result.Status
                if ($st -eq 'TtlExpired' -or $st -eq 'Success') { $found[$b.Dest][$b.Ttl] = $b.Task.Result.Address.ToString() }
                if ($st -eq 'Success' -and $b.Ttl -lt $end[$b.Dest]) { $end[$b.Dest] = $b.Ttl }
                $b.Ping.Dispose()
            }
        }
    }
    foreach ($t in $Targets) {
        $hops = @(for ($ttl = 1; $ttl -le $end[$t.Dest]; $ttl++) { [pscustomobject]@{ Ttl = $ttl; Address = $found[$t.Dest][$ttl]; Net = $null; Ms = $null; Stats = $null } })
        # Дальше последнего ответившего узла — только молчание
        $last = @($hops | Where-Object { $_.Address } | Select-Object -Last 1)[0]
        if ($last) { $hops = @($hops | Where-Object { $_.Ttl -le $last.Ttl }) } else { $hops = @() }
        [pscustomobject]@{ Kind = $t.Kind; Name = $t.Name; Dest = $t.Dest; Hops = $hops; Chain = @() }
    }
}

# Владелец адреса — из открытого реестра Team Cymru по DNS; ответы запоминаются, второй раз не спрашиваем
function Get-NcOwner([string]$Ip, [hashtable]$Cache) {
    if (-not $Ip -or (Test-NcPrivate $Ip)) { return $null }
    if ($Cache.ContainsKey($Ip)) { return $Cache[$Ip] }
    try {
        $o = $Ip.Split('.')
        $txt = -join @(Resolve-DnsName "$($o[3]).$($o[2]).$($o[1]).$($o[0]).origin.asn.cymru.com" -Type TXT -QuickTimeout -ErrorAction Stop | Where-Object { $_.Strings } | Select-Object -First 1).Strings
        $asn = (($txt -split '\|')[0].Trim() -split ' ')[0]
        if ($asn -notmatch '^\d+$') { return $null }
        $raw = ''
        if (-not $script:NcNets.ContainsKey($asn)) {
            $raw = (-join @(Resolve-DnsName "AS$asn.asn.cymru.com" -Type TXT -QuickTimeout -ErrorAction Stop | Where-Object { $_.Strings } | Select-Object -First 1).Strings).Split('|')[-1].Trim()
        }
        $Cache[$Ip] = Get-NcNetName $asn $raw
        return $Cache[$Ip]
    } catch { return $null }   # точки обмена трафиком в реестре не записаны — это нормально
}

# Внешний адрес: его видит любой сайт. Показываем без двух последних чисел, чтобы он не попал на скриншот
function Get-NcExternalIp {
    try {
        $t = [string](Invoke-RestMethod -Uri "https://$($script:NcNear)/cdn-cgi/trace" -TimeoutSec 5 -UseBasicParsing)
        $m = [regex]::Match($t, '(?m)^ip=(\d+\.\d+\.\d+\.\d+)\s*$')
        if ($m.Success) { return $m.Groups[1].Value }
    } catch { }
    return $null
}

function Read-NcPathState {
    if (-not (Test-Path -LiteralPath $script:NcPathFile)) { return $null }
    try { return ([System.IO.File]::ReadAllText($script:NcPathFile) | ConvertFrom-Json) } catch { return $null }
}

function Get-NcBytes([int]$Index) {
    if (-not $Index) { return $null }
    $a = Get-NetAdapter -InterfaceIndex $Index -ErrorAction SilentlyContinue
    if (-not $a) { return $null }
    $s = $a | Get-NetAdapterStatistics -ErrorAction SilentlyContinue
    if (-not $s) { return $null }
    [pscustomobject]@{ Down = [double]$s.ReceivedBytes; Up = [double]$s.SentBytes; At = [Diagnostics.Stopwatch]::StartNew() }
}

# ---------------------------------------------------------------------
#  Экран
# ---------------------------------------------------------------------
$script:NcLive = -not [Console]::IsOutputRedirected
function Write-NcProgress([string]$Text, [string]$Color = 'Gray') {
    if (-not $script:NcLive) { return }
    $w = 80; try { $w = [Math]::Max(40, [Console]::WindowWidth - 1) } catch { }
    if ($Text.Length -gt $w) { $Text = $Text.Substring(0, $w) }
    Write-Host ("`r" + $Text.PadRight($w)) -NoNewline -ForegroundColor $Color
}

function Write-NcWrapped([string]$Text, [string]$Color, [string]$First = '  ', [string]$Next = '  ') {
    $w = 90; try { $w = [Math]::Min(100, [Console]::WindowWidth - 2) } catch { }
    if ($w -lt 40) { $w = 90 }
    $line = $First
    foreach ($word in ($Text -split ' ')) {
        if ($line.Length + $word.Length + 1 -gt $w -and $line.Trim()) { Write-Host $line.TrimEnd() -ForegroundColor $Color; $line = $Next }
        $line += $word + ' '
    }
    if ($line.Trim()) { Write-Host $line.TrimEnd() -ForegroundColor $Color }
}

function Write-NcRow([string]$Name, $S) {
    Write-Host ('  ' + $Name.PadRight(38)) -NoNewline -ForegroundColor Gray
    if (-not $S) { Write-Host 'нет данных' -ForegroundColor DarkGray; return }
    if ($S.Loss -ge 100) { Write-Host 'не отвечает на пинг' -ForegroundColor DarkGray; return }
    $lc = if ($S.Loss -ge $script:NcLossBad) { 'Red' } elseif ($S.Loss -ge $script:NcLossOk) { 'Yellow' } else { 'Green' }
    $jc = if ($S.Jitter -ge $script:NcJitterBad) { 'Red' } elseif ($S.Jitter -ge $script:NcJitterWarn) { 'Yellow' } else { 'Green' }
    Write-Host ('{0,6:N1} %' -f $S.Loss) -NoNewline -ForegroundColor $lc
    Write-Host ('{0,9} мс' -f $S.Ping) -NoNewline -ForegroundColor Gray
    Write-Host ('{0,8} мс' -f "+$($S.Jitter)") -ForegroundColor $jc
}

function Invoke-NcCheck {
    Write-Host ''
    Write-Host '  ПРОВЕРКА ИНТЕРНЕТА ПЕРЕД CS2' -ForegroundColor Cyan
    Write-Host ''
    Write-NcProgress '  Ищу роутер, узел провайдера и ближайшие серверы Valve...' 'DarkGray'
    $con = Get-NcConnection
    $isp = Get-NcIspNode $con.Gateway
    $regions = @(Get-NcRegions)
    $targets = New-Object System.Collections.Generic.List[object]
    $add = { param($Kind, $Name, $Address) $targets.Add([pscustomobject]@{ Kind = $Kind; Name = $Name; Address = $Address; Probes = (New-Object System.Collections.Generic.List[object]); Seen = 0 }) }
    if ($con.Gateway) { & $add 'router' 'Роутер' $con.Gateway }
    if ($isp) { & $add 'isp' 'Провайдер' $isp }
    & $add 'near' 'Ближайший адрес' $script:NcNear
    foreach ($r in $regions) { foreach ($ip in $r.Relays) { & $add 'valve' $r.Name $ip } }

    Write-NcProgress '  Смотрю, какой дорогой идёт трафик...' 'DarkGray'
    $state = Read-NcPathState
    $owners = @{}
    if ($state -and $state.Owners) { foreach ($q in $state.Owners.PSObject.Properties) { $owners[$q.Name] = [string]$q.Value } }
    $goals = @(foreach ($r in $regions) { [pscustomobject]@{ Kind = 'valve'; Name = $r.Name; Dest = $r.Trace } }) + @([pscustomobject]@{ Kind = 'near'; Name = $script:NcNear; Dest = $script:NcNear })
    $paths = @(Get-NcRoutes $goals)
    foreach ($w in $paths) {
        foreach ($h in $w.Hops) {
            if (-not $h.Address -or $h.Address -eq $con.Gateway) { continue }
            $h.Net = if (Test-NcPrivate $h.Address) { $script:NcHome } else { Get-NcOwner $h.Address $owners }
        }
        $w.Chain = @(Get-NcChain $w.Hops)
    }
    $extIp = Get-NcExternalIp
    $extNet = Get-NcOwner $extIp $owners
    # Узлы по дороге к ближайшему городу проверяются вместе со всем остальным
    $main = @($paths | Where-Object { $_.Kind -eq 'valve' -and $_.Hops.Count -gt 0 })[0]
    $hopBuf = New-Object byte[] 32
    if ($main) {
        $ping1 = New-Object System.Net.NetworkInformation.Ping
        foreach ($h in $main.Hops) {
            if (-not $h.Address) { continue }
            foreach ($try in 1..2) {
                # У ответов «время жизни истекло» Windows не сообщает время — засекаем сами
                $clock = [Diagnostics.Stopwatch]::StartNew()
                try { $q = $ping1.Send($main.Dest, $script:NcTimeoutMs, $hopBuf, (New-Object System.Net.NetworkInformation.PingOptions($h.Ttl, $true))) } catch { continue }
                $ms = [int]$clock.ElapsedMilliseconds
                if ([string]$q.Status -in @('TtlExpired', 'Success') -and ($null -eq $h.Ms -or $ms -lt $h.Ms)) { $h.Ms = $ms }
            }
            $h | Add-Member -NotePropertyName Probes -NotePropertyValue (New-Object System.Collections.Generic.List[object])
        }
        $ping1.Dispose()
    }

    $bytes0 = Get-NcBytes $con.Index
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $round = 0
    $shown = -1
    $n = 0; $x = 0
    while ($sw.ElapsedMilliseconds -lt $Seconds * 1000) {
        foreach ($t in $targets) { $t.Probes.Add((Send-NcPing $t.Address)) }
        if ($main) {
            foreach ($h in $main.Hops) {
                if (-not $h.Address) { continue }
                $p = New-Object System.Net.NetworkInformation.Ping
                $h.Probes.Add([pscustomobject]@{ Ping = $p; Task = $p.SendPingAsync($main.Dest, $script:NcTimeoutMs, $hopBuf, (New-Object System.Net.NetworkInformation.PingOptions($h.Ttl, $true))) })
            }
        }
        $round++
        $sec = [int]$sw.Elapsed.TotalSeconds
        if ($script:NcLive -and $sec -ne $shown) {
            $shown = $sec
            foreach ($t in $targets) {
                if ($t.Kind -ne 'valve') { continue }
                while ($t.Seen -lt $t.Probes.Count) {
                    $ms = Get-NcResult $t.Probes[$t.Seen]
                    if ($null -eq $ms) { break }
                    $t.Seen++; $n++
                    if ($ms -lt 0) { $x++ }
                }
            }
            $pct = if ($n) { 100.0 * $x / $n } else { 0 }
            $done = [int](20 * $sec / $Seconds)
            Write-NcProgress ('  [{0}{1}] {2}/{3} с   потери до Valve: {4:N1} %' -f ('#' * $done), ('.' * [Math]::Max(0, 20 - $done)), $sec, $Seconds, $pct)
        }
        $wait = $round * $script:NcIntervalMs - $sw.ElapsedMilliseconds
        if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
    }
    Start-Sleep -Milliseconds ($script:NcTimeoutMs + 300)
    $bytes1 = Get-NcBytes $con.Index
    Write-NcProgress ''
    if ($script:NcLive) { Write-Host "`r" -NoNewline }

    $samples = { param($t) [int[]]@(foreach ($q in $t.Probes) { $ms = Get-NcResult $q; if ($null -eq $ms) { -1 } else { $ms } }) }
    $one = { param($Kind) $t = @($targets | Where-Object { $_.Kind -eq $Kind })[0]; if ($t) { Get-NcStats (& $samples $t) } }
    $d = [pscustomobject]@{
        Router = (& $one 'router'); Isp = (& $one 'isp'); Near = (& $one 'near'); Regions = @()
        Wifi = $con.Wifi; WifiSignal = $con.Signal; DownMbps = 0.0; UpMbps = 0.0
        GameRunning = [bool](Get-Process cs2 -ErrorAction SilentlyContinue)
    }
    $d.Regions = @(foreach ($r in $regions) {
            $lists = New-Object System.Collections.Generic.List[object]
            foreach ($t in $targets) { if ($t.Kind -eq 'valve' -and $t.Name -eq $r.Name) { $lists.Add((& $samples $t)) } }
            Get-NcRegion $r.Name $lists
        })
    if ($main) {
        foreach ($h in $main.Hops) {
            if (-not $h.Address) { continue }
            $h.Stats = Get-NcStats ([int[]]@(foreach ($q in $h.Probes) { if ([string]$q.Task.Status -eq 'RanToCompletion' -and [string]$q.Task.Result.Status -in @('TtlExpired', 'Success')) { 0 } else { -1 } }))
            foreach ($q in $h.Probes) { $q.Ping.Dispose() }
        }
    }
    foreach ($t in $targets) { foreach ($q in $t.Probes) { $q.Ping.Dispose() } }
    if ($bytes0 -and $bytes1) {
        $s = [Math]::Max(1, $bytes0.At.Elapsed.TotalSeconds)
        $d.DownMbps = [Math]::Max(0, ($bytes1.Down - $bytes0.Down) * 8 / $s / 1e6)
        $d.UpMbps = [Math]::Max(0, ($bytes1.Up - $bytes0.Up) * 8 / $s / 1e6)
    }
    $v = Get-NcVerdict $d
    $when = Get-Date
    $script:NcLast = [pscustomobject]@{ Verdict = $v; Regions = $regions; Isp = $isp; Gateway = $con.Gateway }   # для PlayCs2.ps1

    $kind = if ($con.Wifi) { "Wi-Fi$(if ($con.Signal) { ", сигнал $($con.Signal) %" })" } else { "кабель$(if ($con.Link) { ", $($con.Link)" })" }
    Write-Host ("  Подключение: {0}   трафик: приём {1:N1}, отдача {2:N1} Мбит/с{3}" -f $kind, $d.DownMbps, $d.UpMbps, $(if ($d.GameRunning) { '   (CS2 запущена)' })) -ForegroundColor DarkGray
    Write-Host ''
    Write-Host ('  ' + ''.PadRight(38) + ' потери       пинг     скачки') -ForegroundColor DarkGray
    Write-NcRow 'Роутер' $d.Router
    Write-NcRow "Провайдер$(if ($isp) { " ($isp)" })" $d.Isp
    Write-NcRow "Ближайший адрес ($($script:NcNear))" $d.Near
    foreach ($r in $d.Regions) { Write-NcRow "Valve: $($r.Name)" $r }
    Write-Host ''
    $color = switch ($v.Level) { 'good' { 'Green' } 'warn' { 'Yellow' } default { 'Red' } }
    Write-Host ('  >>> ' + $v.Title) -ForegroundColor $color
    if ($v.Where) { Write-NcWrapped $v.Where 'White' }
    foreach ($a in $v.Advice) { Write-NcWrapped $a 'Gray' '  - ' '    ' }

    Write-Host ''
    Write-Host '  ВАШ ПУТЬ СЕЙЧАС' -ForegroundColor Cyan
    foreach ($g in @($paths | Where-Object { $_.Kind -eq 'valve' } | Group-Object { Format-NcChain $_.Chain })) {
        Write-NcWrapped ("$(@($g.Group | ForEach-Object { $_.Name }) -join ', '): $($g.Name)") 'White' '  ' '      '
    }
    foreach ($w in @($paths | Where-Object { $_.Kind -eq 'near' })) { Write-NcWrapped "$($w.Name): $(Format-NcChain $w.Chain)" 'DarkGray' '  ' '      ' }
    if ($extIp) { Write-Host ('  Внешний адрес: {0}.x.x{1}' -f (($extIp.Split('.')[0..1]) -join '.'), $(if ($extNet) { " ($extNet)" })) -ForegroundColor DarkGray }
    $old = if ($state) { $state.Paths } else { @() }
    $cmp = Compare-NcPaths $old $paths
    $inv = [Globalization.CultureInfo]::InvariantCulture
    $trend = if ($state -and $null -ne $state.LossPct) { ' Потери: было {0:N1} %, стало {1:N1} %.' -f [double]$state.LossPct, $v.Loss } else { '' }
    $since = if ($state) { $state.Time } else { '' }
    switch ($cmp.State) {
        'first' { Write-NcWrapped 'Путь запомнен. При следующей проверке программа скажет, изменился ли он.' 'DarkGray' }
        'same' { Write-NcWrapped "С прошлой проверки ($since) путь НЕ изменился.$trend" 'Gray' }
        'nodes' { Write-NcWrapped "С прошлой проверки ($since) сети те же, но часть узлов другая: обычно это балансировка внутри одной магистрали.$trend" 'Gray' }
        'networks' {
            Write-NcWrapped "С прошлой проверки ($since) путь ИЗМЕНИЛСЯ.$trend" 'Yellow'
            foreach ($g in @($cmp.Changes | Group-Object { (Format-NcChain $_.Old) + '|' + (Format-NcChain $_.New) })) {
                $pair = $g.Name -split '\|'
                Write-Host "    $(@($g.Group | ForEach-Object { $_.Name }) -join ', ')" -ForegroundColor Gray
                Write-NcWrapped "было:  $($pair[0])" 'DarkGray' '      ' '          '
                Write-NcWrapped "стало: $($pair[1])" 'White' '      ' '          '
            }
        }
    }
    if ($state -and $state.Ip -and $extIp -and $state.Ip -ne $extIp) { Write-NcWrapped 'Внешний адрес сменился: провайдер выдал новое подключение.' 'Gray' }
    $script:NcMain = [pscustomobject]@{ Path = $main; Point = $(if ($main) { Get-NcLossPoint $main.Hops (Get-NcStats (& $samples @($targets | Where-Object { $_.Address -eq $main.Dest })[0])) }); Gateway = $con.Gateway }

    # История: видно, в какое время интернет портится
    try {
        $dir = Split-Path $script:NcHistory -Parent
        if (-not (Test-Path -LiteralPath $dir)) { [void](New-Item -ItemType Directory -Path $dir -Force) }
        $save = [ordered]@{
            Time = $when.ToString('dd.MM HH:mm'); LossPct = [Math]::Round($v.Loss, 2); Ip = $(if ($extIp) { $extIp } elseif ($state) { $state.Ip }); Owners = $owners
            Paths = @($paths | Where-Object { $_.Hops.Count -gt 0 } | ForEach-Object { [ordered]@{ Kind = $_.Kind; Name = $_.Name; Dest = $_.Dest; Chain = @($_.Chain); Hops = @($_.Hops | Where-Object { $_.Address } | ForEach-Object { [ordered]@{ Ttl = $_.Ttl; Address = $_.Address } }) } })
        }
        # Без сети путь не виден — прошлый не затираем
        if ($save.Paths.Count -gt 0) { [System.IO.File]::WriteAllText($script:NcPathFile, (ConvertTo-Json $save -Depth 6), (New-Object System.Text.UTF8Encoding($false))) }
        [pscustomobject]@{
            Time = $when.ToString('yyyy-MM-dd HH:mm'); Level = $v.Level; Cause = $v.Cause; LossPct = $v.Loss.ToString('0.0', $inv)
            PingMs = $(if ($v.Best) { $v.Best.Ping }); JitterMs = $v.Jitter; Region = $(if ($v.Best) { $v.Best.Name })
            RouterLossPct = $(if ($d.Router) { $d.Router.Loss.ToString('0.0', $inv) }); IspLossPct = $(if ($d.Isp) { $d.Isp.Loss.ToString('0.0', $inv) })
            NearLossPct = $d.Near.Loss.ToString('0.0', $inv)
        } | Export-Csv -LiteralPath $script:NcHistory -Append -NoTypeInformation -Encoding UTF8
        $hist = @(Import-Csv -LiteralPath $script:NcHistory -Encoding UTF8)
        if ($hist.Count -gt 1) {
            Write-Host ''
            Write-Host '  Прошлые проверки:' -ForegroundColor DarkGray
            foreach ($h in @($hist | Select-Object -Last 6 | Select-Object -First ([Math]::Min(5, $hist.Count - 1)))) {
                $hc = switch ($h.Level) { 'good' { 'DarkGreen' } 'warn' { 'DarkYellow' } default { 'DarkRed' } }
                Write-Host ('    {0}   потери {1,5} %   пинг {2,4} мс' -f $h.Time, $h.LossPct, $h.PingMs) -ForegroundColor $hc
            }
        }
    } catch { Write-Host "  История не сохранена: $($_.Exception.Message)" -ForegroundColor DarkYellow }
    return (Get-NcReport $d $v $when $isp $paths)
}

# Клавиша D: каждый узел по дороге к ближайшему городу Valve
function Show-NcDetails {
    $m = $script:NcMain
    Write-Host ''
    if (-not $m -or -not $m.Path) { Write-Host '  Путь не определён.' -ForegroundColor DarkGray; return }
    Write-Host "  Все узлы до Valve: $($m.Path.Name) ($($m.Path.Dest))" -ForegroundColor Cyan
    Write-Host ('  {0,3}  {1}{2}{3,8}{4,10}' -f '№', 'адрес'.PadRight(18), 'сеть'.PadRight(26), 'пинг', 'потери') -ForegroundColor DarkGray
    foreach ($h in $m.Path.Hops) {
        if (-not $h.Address) { Write-Host ('  {0,3}  узел не отвечает на пинг' -f $h.Ttl) -ForegroundColor DarkGray; continue }
        $net = if ($h.Address -eq $m.Gateway) { 'ваш роутер' } elseif ($h.Net) { $h.Net } else { 'точка обмена трафиком' }
        if ($net.Length -gt 25) { $net = $net.Substring(0, 25) }
        $c = if ($h.Stats.Loss -ge $script:NcLossBad) { 'Yellow' } else { 'Gray' }
        Write-Host ('  {0,3}  {1}{2}{3,5} мс{4,8:N1} %' -f $h.Ttl, $h.Address.PadRight(18), $net.PadRight(26), $h.Ms, $h.Stats.Loss) -ForegroundColor $c
    }
    if ($m.Point) { Write-NcWrapped "Похоже, теряется начиная с узла $($m.Point.Address) ($(if ($m.Point.Net) { $m.Point.Net } else { 'роутер' })): потери есть на нём и на всех узлах после него." 'Yellow' }
    else { Write-NcWrapped 'Потерь на этом пути слишком мало, чтобы назвать виновный узел. Если они то есть, то нет — запустите проверку на 5 минут.' 'DarkGray' }
    Write-NcWrapped 'Как читать: потери на одном узле посередине ничего не значат, он просто лениво отвечает на пинг. Настоящие потери видны на узле и на всех строках ниже.' 'DarkGray'
    Write-NcWrapped 'Путь самой игры: в консоли CS2 введите net_print_sdr_ping_times — покажет пинг до точек Valve и выбранный маршрут.' 'DarkGray'
}

# Дальше — только при обычном запуске, не при загрузке функций (тесты, PlayCs2.ps1)
if ($MyInvocation.InvocationName -eq '.') { return }

try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }
if ($script:NcLive) { try { $Host.UI.RawUI.WindowTitle = 'Проверка интернета перед CS2' } catch { } }
while ($true) {
    $report = $null
    $script:NcMain = $null
    try { $report = Invoke-NcCheck; if ($Details) { Show-NcDetails } } catch { Write-Host ''; Write-Host "  Ошибка: $($_.Exception.Message)" -ForegroundColor Red }
    if ($Once -or [Console]::IsInputRedirected) { break }
    Write-Host ''
    Write-Host '  Enter — проверить ещё раз   D — все узлы пути   C — скопировать текст для провайдера' -ForegroundColor DarkGray
    Write-Host '  R — открыть страницу роутера (там можно переподключить интернет)   Esc — выход' -ForegroundColor DarkGray
    $again = $false
    while (-not $again) {
        $k = [Console]::ReadKey($true).Key
        if ($k -eq 'Escape') { exit 0 }
        if ($k -eq 'Enter') { $again = $true }
        if ($k -eq 'D') { Show-NcDetails }
        if ($k -eq 'R' -and $script:NcMain -and $script:NcMain.Gateway) { Start-Process "http://$($script:NcMain.Gateway)" }
        if ($k -eq 'C' -and $report) { Set-Clipboard -Value $report; Write-Host '  Текст скопирован — вставьте его в чат поддержки (Ctrl+V).' -ForegroundColor Green }
    }
    Clear-Host
}
exit 0
