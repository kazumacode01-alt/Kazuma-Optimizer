# =====================================================================
#  Раздел «Сеть»
#  Трафик CS2 идёт по UDP (Steam Datagram Relay), поэтому TCP-твики
#  (TCPNoDelay, TcpAckFrequency, CTCP и т. п.) на игру не влияют и убраны.
# =====================================================================

# Параметры драйвера сетевой карты. Пишутся ТОЛЬКО если драйвер их поддерживает
# (есть описание в Ndi\Params или значение уже задано).
# Не добавляй сюда S0MgcPkt и LTROBFF: драйвер Realtek сам записывает их при каждом запуске
# (это его состояние, а не настройка), поэтому запись из реестра стирается при перезагрузке
# и твик навсегда остаётся «частично».
$script:KzNicTweaks = [ordered]@{
    # --- Энергосбережение: выкл ---
    '*EEE' = '0'; 'EEELinkAdvertisement' = '0'; 'AdvancedEEE' = '0'; 'EEEPlus' = '0'
    'EnableGreenEthernet' = '0'; 'GigaLite' = '0'; 'PowerSavingMode' = '0'; 'ReduceSpeedOnPowerDown' = '0'
    'PowerDownPll' = '0'; '*EnableDynamicPowerGating' = '0'; 'EnableD3ColdInS0' = '0'; 'DMACoalescing' = '0'
    '*SelectiveSuspend' = '0'; '*DeviceSleepOnDisconnect' = '0'; '*NicAutoPowerSaver' = '0'; 'ULPMode' = '0'
    'AutoPowerSaveModeEnabled' = '0'; 'EnableSavePowerNow' = '0'; 'EnablePowerManagement' = '0'; 'EnablePME' = '0'
    'DynamicLTR' = '0'; 'EnableModernStandby' = '0'
    '*PacketCoalescing' = '0'
    # --- Пробуждение по сети: выкл ---
    '*WakeOnMagicPacket' = '0'; '*WakeOnPattern' = '0'; 'WakeOnLink' = '0'; 'S5WakeOnLan' = '0'; 'WolShutdownLinkSpeed' = '2'
    # --- Разгрузка на сетевую карту (offload): вкл ---
    '*IPChecksumOffloadIPv4' = '3'; '*TCPChecksumOffloadIPv4' = '3'; '*TCPChecksumOffloadIPv6' = '3'
    '*UDPChecksumOffloadIPv4' = '3'; '*UDPChecksumOffloadIPv6' = '3'
    '*LsoV2IPv4' = '1'; '*LsoV2IPv6' = '1'; '*UsoIPv4' = '1'; '*UsoIPv6' = '1'
    # --- Объединение входящих сегментов (RSC) добавляет задержку: выкл ---
    '*RscIPv4' = '0'; '*RscIPv6' = '0'
    # --- Прочее ---
    '*FlowControl' = '0'; '*JumboPacket' = '1514'; '*RSS' = '1'
}

# Скрытые параметры энергосбережения чипов Intel I21x (читаются драйвером, но не видны в свойствах)
$script:KzNicIntel = [ordered]@{ 'I218DisablePLLShut' = '1'; 'I218DisablePLLShutGiga' = '1'; 'I219DisableK1Off' = '1' }

function Get-KzNicPlan {
    $plan = @()
    foreach ($nic in (Get-KzNicClassKeys)) {
        foreach ($k in $script:KzNicTweaks.Keys) {
            if (Test-KzNicKeyword $nic.Path $k) { $plan += [pscustomobject]@{ Path = $nic.Path; Name = $k; Value = $script:KzNicTweaks[$k]; Nic = $nic.Description } }
        }
        if ($nic.Description -match 'Intel' -and $nic.Description -notmatch 'Wi-?Fi|Wireless') {
            foreach ($k in $script:KzNicIntel.Keys) { $plan += [pscustomobject]@{ Path = $nic.Path; Name = $k; Value = $script:KzNicIntel[$k]; Nic = $nic.Description } }
        }
    }
    return $plan
}

Add-KzTweak @{
    Id = 'net.adapter'; Section = 'network'; Impact = 'Среднее'; Reboot = $true
    Title = 'Сетевая карта: без энергосбережения, с разгрузкой на карту'
    Description = 'Как в рег-файлах автора LLC: полностью отключает энергосбережение сетевой карты (EEE, Green Ethernet, глубокие режимы питания, пробуждение по сети), включает разгрузку контрольных сумм и сегментации на карту (меньше работы процессору), выключает RSC и Flow Control, оставляет RSS. Меняются только параметры, которые поддерживает драйвер ваших Ethernet и Wi-Fi адаптеров. Применится после перезагрузки или переподключения адаптера.'
    Note = {
        $nics = @(Get-KzNicClassKeys)
        if ($nics.Count -eq 0) { 'Физические сетевые адаптеры не найдены.' }
        else { 'Адаптеры: ' + ((@($nics | ForEach-Object { $_.Description })) -join '; ') + '. Параметров к изменению: ' + @(Get-KzNicPlan).Count + '.' }
    }
    Apply = {
        param($Choice)
        foreach ($p in (Get-KzNicPlan)) { Set-KzReg $p.Path $p.Name $p.Value 'String' }
    }
    Status = {
        $plan = @(Get-KzNicPlan)
        if ($plan.Count -eq 0) { return (New-KzStatus 'NA' 'нет адаптеров') }
        $ok = 0
        foreach ($p in $plan) { if ((Get-KzRegData $p.Path $p.Name '') -eq $p.Value) { $ok++ } }
        if ($ok -eq $plan.Count) { New-KzStatus 'Applied' 'применено' }
        elseif ($ok -eq 0) { New-KzStatus 'Default' 'по умолчанию' }
        else { New-KzStatus 'Partial' "частично ($ok/$($plan.Count))" }
    }
}

function Get-KzIntModKeys {
    @(Get-KzNicClassKeys | Where-Object { Test-KzNicKeyword $_.Path '*InterruptModeration' })
}

Add-KzTweak @{
    Id = 'net.intmod'; Section = 'network'; Impact = 'Среднее'; Reboot = $true
    Title = 'Interrupt Moderation сетевой карты'
    Description = 'Модерация прерываний копит пакеты и сообщает о них пачкой — меньше прерываний, но каждый пакет игры ждёт дольше (десятки–сотни микросекунд). Для минимальной сетевой задержки её выключают. Игровой трафик — несколько сотен пакетов в секунду, поэтому лишние прерывания незаметны; при больших загрузках нагрузка на процессор немного вырастет.'
    Choices = @(
        @{ Key = 'off'; Label = 'Выключить — минимальная задержка'; Short = 'выкл'; Recommended = $true
            Apply = { foreach ($n in (Get-KzIntModKeys)) { Set-KzReg $n.Path '*InterruptModeration' '0' 'String' } } }
        @{ Key = 'on'; Label = 'Включить — как по умолчанию'; Short = 'вкл'
            Apply = { foreach ($n in (Get-KzIntModKeys)) { Set-KzReg $n.Path '*InterruptModeration' '1' 'String' } } }
    )
    Status = {
        $keys = @(Get-KzIntModKeys)
        if ($keys.Count -eq 0) { return (New-KzStatus 'NA' 'не поддерживается') }
        $off = @($keys | Where-Object { (Get-KzRegData $_.Path '*InterruptModeration' '1') -eq '0' }).Count
        $rec = Get-KzRecord 'net.intmod'
        $state = if ($rec -or $off -gt 0) { 'Applied' } else { 'Default' }
        if ($off -eq $keys.Count) { New-KzStatus 'Applied' 'выкл' 'off' } else { New-KzStatus $state 'вкл' 'on' }
    }
    RevertDefault = { foreach ($n in (Get-KzIntModKeys)) { Set-KzReg $n.Path '*InterruptModeration' '1' 'String' } }
}

# Параметры Wi-Fi адаптера. Значения не угадываются: берутся из списка вариантов самого драйвера (Ndi\Params\<имя>\enum).
#   RoamAggressiveness / RoamingAggressiveness — минимальный вариант (реже ищет «точку получше»);
#   MIMOPowerSaveMode — вариант «Нет SMPS / No SMPS» (без энергосбережения антенн);
#   RoamingPreferredBandType — вариант с 5 ГГц (предпочтение, не запрет 2,4 ГГц).
function Get-KzNicEnum([string]$ClassKey, [string]$Keyword) {
    $p = "$ClassKey\Ndi\Params\$Keyword\enum"
    $list = @()
    foreach ($n in (Get-KzValueNames $p)) { if ($n -match '^\d+$') { $list += [pscustomobject]@{ Key = $n; Label = [string](Get-KzRegData $p $n '') } } }
    return $list
}

function Get-KzWifiPlan {
    $plan = @()
    foreach ($nic in (Get-KzNicClassKeys)) {
        if ($nic.Description -notmatch '(?i)Wi-?Fi|Wireless|WLAN|802\.11') { continue }
        foreach ($kw in @('RoamAggressiveness', 'RoamingAggressiveness')) {
            $opts = @(Get-KzNicEnum $nic.Path $kw)
            if ($opts.Count -gt 0) { $plan += [pscustomobject]@{ Path = $nic.Path; Name = $kw; Value = (@($opts | Sort-Object { [int]$_.Key })[0].Key); Nic = $nic.Description } }
        }
        $mimo = @(Get-KzNicEnum $nic.Path 'MIMOPowerSaveMode' | Where-Object { $_.Label -match '(?i)no\s*smps|нет\s*smps' })
        if ($mimo.Count -gt 0) { $plan += [pscustomobject]@{ Path = $nic.Path; Name = 'MIMOPowerSaveMode'; Value = $mimo[0].Key; Nic = $nic.Description } }
        $band = @(Get-KzNicEnum $nic.Path 'RoamingPreferredBandType' | Where-Object { $_.Label -match '5\s*(ГГц|GHz)' })
        if ($band.Count -gt 0) { $plan += [pscustomobject]@{ Path = $nic.Path; Name = 'RoamingPreferredBandType'; Value = $band[0].Key; Nic = $nic.Description } }
    }
    return $plan
}

Add-KzTweak @{
    Id = 'net.wifi'; Section = 'network'; Impact = 'Среднее'; Reboot = $true
    Title = 'Wi-Fi: реже искать другие точки, без энергосбережения антенн, 5 ГГц'
    Description = 'При игре по Wi-Fi пинг регулярно подскакивает на десятки миллисекунд, когда адаптер уходит сканировать эфир в поисках «точки получше». Твик ставит минимальную агрессивность роуминга, выключает энергосбережение антенн (MIMO SMPS) и включает предпочтение диапазона 5 ГГц: там меньше помех от соседей, микроволновок и Bluetooth. Значения берутся из списка вариантов вашего драйвера, меняется только то, что он поддерживает (чаще всего Intel). Если в доме несколько точек доступа, ноутбук будет дольше держаться за дальнюю — это цена. Ещё сильнее помогает «Игровой сеанс CS2» с вариантом Wi-Fi и, конечно, кабель.'
    Note = {
        $plan = @(Get-KzWifiPlan)
        if ($plan.Count -eq 0) { 'Wi-Fi адаптеров с такими параметрами не найдено.' }
        else { 'Адаптеры: ' + ((@($plan | ForEach-Object { $_.Nic }) | Select-Object -Unique) -join '; ') + '. Параметров к изменению: ' + $plan.Count + '.' }
    }
    Apply = {
        param($Choice)
        foreach ($p in (Get-KzWifiPlan)) { Set-KzReg $p.Path $p.Name $p.Value 'String' }
    }
    Status = {
        $plan = @(Get-KzWifiPlan)
        if ($plan.Count -eq 0) { return (New-KzStatus 'NA' 'нет Wi-Fi') }
        $ok = @($plan | Where-Object { (Get-KzRegData $_.Path $_.Name '') -eq $_.Value }).Count
        if ($ok -eq $plan.Count) { New-KzStatus 'Applied' 'применено' }
        elseif ($ok -eq 0) { New-KzStatus 'Default' 'по умолчанию' }
        else { New-KzStatus 'Partial' "частично ($ok/$($plan.Count))" }
    }
    RevertDefault = {
        foreach ($p in (Get-KzWifiPlan)) {
            $d = Get-KzRegData "$($p.Path)\Ndi\Params\$($p.Name)" 'default' $null
            if ($null -ne $d) { Set-KzReg $p.Path $p.Name ([string]$d) 'String' }
        }
    }
}

$script:KzSysProfile = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile'
Add-KzTweak @{
    Id = 'net.stack'; Section = 'network'; Impact = 'Низкое'
    Title = 'Сетевой стек: без объединения пакетов и троттлинга'
    Description = 'Выключает объединение входящих пакетов на уровне Windows: RSC (TCP) и URO — объединение UDP-пакетов в Windows 11, которое касается именно игрового трафика. Убирает ограничение обработки сети при воспроизведении звука (NetworkThrottlingIndex). Значения по умолчанию возвращаются при откате.'
    Registry = @(KReg $script:KzSysProfile 'NetworkThrottlingIndex' 0xFFFFFFFF -Default 10)
    Apply = {
        param($Choice)
        if ($script:KzMode -ne 'Test') {
            try {
                $g = Get-NetOffloadGlobalSetting -ErrorAction Stop
                Set-KzData 'Rsc' ([string]$g.ReceiveSegmentCoalescing)
                Set-KzData 'Pcf' ([string]$g.PacketCoalescingFilter)
            } catch { }
        }
        Invoke-KzAction 'RSC и Packet Coalescing Filter: выкл' {
            Set-NetOffloadGlobalSetting -ReceiveSegmentCoalescing Disabled -ErrorAction SilentlyContinue
            Set-NetOffloadGlobalSetting -PacketCoalescingFilter Disabled -ErrorAction SilentlyContinue
        }
        if ($script:KzSys.IsWin11) { [void](Invoke-KzExternal 'netsh.exe' @('int', 'udp', 'set', 'global', 'uro=disabled')) }
    }
    Revert = {
        param($Data)
        $rsc = if ($Data -and $Data.Rsc) { $Data.Rsc } else { 'Enabled' }
        $pcf = if ($Data -and $Data.Pcf) { $Data.Pcf } else { $null }
        Invoke-KzAction "RSC: $rsc" { Set-NetOffloadGlobalSetting -ReceiveSegmentCoalescing $rsc -ErrorAction SilentlyContinue }
        if ($pcf) { Invoke-KzAction "Packet Coalescing Filter: $pcf" { Set-NetOffloadGlobalSetting -PacketCoalescingFilter $pcf -ErrorAction SilentlyContinue } }
        if ($script:KzSys.IsWin11) { [void](Invoke-KzExternal 'netsh.exe' @('int', 'udp', 'set', 'global', 'uro=enabled')) }
    }
    RevertDefault = {
        Invoke-KzAction 'RSC: Enabled' { Set-NetOffloadGlobalSetting -ReceiveSegmentCoalescing Enabled -ErrorAction SilentlyContinue }
        if ($script:KzSys.IsWin11) { [void](Invoke-KzExternal 'netsh.exe' @('int', 'udp', 'set', 'global', 'uro=enabled')) }
    }
}

# Политика QoS в формате New-NetQosPolicy (Version 2.0): Protocol 2 = UDP, NetProfile 7 = все типы сетей
$script:KzQosKey = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\QoS\KazumaOptimizer CS2'
Add-KzTweak @{
    Id = 'net.qos'; Section = 'network'; Impact = 'Низкое'; Reboot = $true
    Title = 'Приоритет пакетов CS2 в сети (QoS, DSCP 46)'
    Description = 'Политика QoS помечает UDP-пакеты cs2.exe классом DSCP 46 (Expedited Forwarding — как голосовые звонки). На Wi-Fi это работает сразу: WMM ставит такие пакеты в приоритетную очередь, и они меньше ждут свободного эфира, когда кто-то в сети качает или смотрит видео. По кабелю метку учитывает только роутер с QoS/SQM, а провайдер обычно её стирает — тогда эффекта нет, но и вреда тоже. Нужен «Планировщик пакетов QoS» в свойствах адаптера (включён по умолчанию). Действует после перезагрузки.'
    Registry = @(
        KReg $script:KzQosKey 'Version' '2.0' 'String'
        KReg $script:KzQosKey 'AppName' 'cs2.exe' 'String'
        KReg $script:KzQosKey 'Protocol' 2
        KReg $script:KzQosKey 'DSCP' 46
        KReg $script:KzQosKey 'NetProfile' 7
        KReg $script:KzQosKey 'Precedence' 127
        KReg 'HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\QoS' 'Do not use NLA' '1' 'String'
    )
    RevertDefault = { Remove-KzRegKeyIfEmpty $script:KzQosKey }
}

$ncsi = 'HKLM:\SYSTEM\CurrentControlSet\Services\NlaSvc\Parameters\Internet'
$ncsiPol = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\NetworkConnectivityStatusIndicator'
Add-KzTweak @{
    Id = 'net.ncsi'; Section = 'network'; Impact = 'Низкое'; Reboot = $true
    Title = 'Исправить «Нет подключения к Интернету» и приоритет IPv4'
    Description = 'Возвращает стандартные проверки подключения Microsoft (NCSI) с коротким таймаутом и заставляет их использовать глобальный DNS — значок сети больше не показывает «Без доступа к Интернету» при раздаче с телефона и медленном DNS. Включает приоритет IPv4 над IPv6 (официальное значение Microsoft 0x20): исчезают задержки при сломанном IPv6 у провайдера.'
    Registry = @(
        KReg $ncsi 'EnableActiveProbing' 1 -Default 1
        KReg $ncsi 'ActiveWebProbeHost' 'www.msftconnecttest.com' 'String' -Default 'www.msftconnecttest.com'
        KReg $ncsi 'ActiveWebProbePath' 'connecttest.txt' 'String' -Default 'connecttest.txt'
        KReg $ncsi 'ActiveWebProbeContent' 'Microsoft Connect Test' 'String' -Default 'Microsoft Connect Test'
        KReg $ncsi 'ActiveDnsProbeHost' 'dns.msftncsi.com' 'String' -Default 'dns.msftncsi.com'
        KReg $ncsi 'ActiveDnsProbeContent' '131.107.255.255' 'String' -Default '131.107.255.255'
        KReg $ncsi 'WebTimeout' 5
        KReg $ncsiPol 'UseGlobalDNS' 1
        KReg $ncsiPol 'NoActiveProbe' '<delete>'
        KReg $ncsiPol 'DisablePassivePolling' '<delete>'
        KReg 'HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters' 'DisabledComponents' 0x20
    )
}

# NetBIOS через TCP/IP настраивается для каждого интерфейса отдельно
$script:KzNetbtRoot = 'HKLM:\SYSTEM\CurrentControlSet\Services\NetBT\Parameters\Interfaces'
function Get-KzNetbtEntries {
    @(Get-KzSubKeyNames $script:KzNetbtRoot | Where-Object { $_ -like 'Tcpip_*' } | ForEach-Object { KReg "$($script:KzNetbtRoot)\$_" 'NetbiosOptions' 2 -Default 0 })
}

Add-KzTweak @{
    Id = 'net.noise'; Section = 'network'; Impact = 'Низкое'
    Title = 'Без широковещательного шума: LLMNR, mDNS, NetBIOS'
    Description = 'Windows постоянно рассылает и слушает в локальной сети запросы имён старых протоколов: LLMNR, mDNS и NetBIOS через TCP/IP. Каждый такой пакет будит сетевой стек и процессор, а в общежитии или большой квартирной сети их сотни в минуту. Заодно закрывается известная атака с подменой имён (LLMNR/NBT-NS). Имена в сети по-прежнему находятся через DNS. Перестанут работать: поиск старых сетевых папок по имени без DNS и обнаружение части устройств по mDNS (некоторые принтеры, Chromecast из приложений Windows).'
    Registry = @(
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows NT\DNSClient' 'EnableMulticast' 0
        KReg 'HKLM:\SYSTEM\CurrentControlSet\Services\Dnscache\Parameters' 'EnableMDNS' 0
    )
    Apply = {
        param($Choice)
        foreach ($e in @(Get-KzNetbtEntries)) { Set-KzReg $e.Path $e.Name $e.Value }
    }
    Status = { Get-KzEntriesStatus (@((Get-KzTweak 'net.noise').Registry) + @(Get-KzNetbtEntries)) }
    RevertDefault = { foreach ($e in @(Get-KzNetbtEntries)) { Set-KzReg $e.Path $e.Name $e.Default } }
}

# Протоколы обнаружения топологии (LLDP и LLTD): рассылают и принимают служебные кадры, для игры бесполезны
$script:KzDiscoveryBindings = @('ms_lldp', 'ms_lltdio', 'ms_rspndr')
function Get-KzDiscoveryBindings {
    if ($script:KzMode -eq 'Test') { return @() }
    try {
        $names = @(Get-NetAdapter -Physical -ErrorAction Stop | ForEach-Object { $_.Name })
        if ($names.Count -eq 0) { return @() }
        return @(Get-NetAdapterBinding -Name $names -ComponentID $script:KzDiscoveryBindings -ErrorAction SilentlyContinue)
    } catch { return @() }
}

Add-KzTweak @{
    Id = 'net.bindings'; Section = 'network'; Impact = 'Низкое'
    Title = 'Отвязать протоколы обнаружения сети (LLDP, LLTD) от адаптеров'
    Description = 'Протокол LLDP и два компонента LLTD («Карта сети» из Windows 7) привязаны к каждому сетевому адаптеру и обрабатывают служебные кадры, которые рассылают роутеры и другие ПК. Для игры они бесполезны: меньше компонентов — меньше работы на пути каждого входящего пакета. TCP/IP, общий доступ к файлам и планировщик QoS не трогаются. Сторонние фильтры в стеке (cFosSpeed, Killer, VPN-драйверы) показывает Диагностика.'
    Apply = {
        param($Choice)
        $bind = @(Get-KzDiscoveryBindings | Where-Object { $_.Enabled })
        $done = Invoke-KzAction 'Отвязка LLDP и LLTD от физических адаптеров' {
            foreach ($b in $bind) {
                try { Disable-NetAdapterBinding -Name $b.Name -ComponentID $b.ComponentID -ErrorAction Stop; "$($b.Name)|$($b.ComponentID)" } catch { }
            }
        }
        Set-KzData 'Disabled' @($done | Where-Object { $_ })
    }
    Revert = {
        param($Data)
        $list = @($Data.Disabled | Where-Object { $_ })
        if ($list.Count -eq 0) { return }
        Invoke-KzAction 'Привязка LLDP и LLTD обратно' {
            foreach ($x in $list) { $p = $x -split '\|'; Enable-NetAdapterBinding -Name $p[0] -ComponentID $p[1] -ErrorAction SilentlyContinue }
        }
    }
    RevertDefault = {
        $bind = @(Get-KzDiscoveryBindings | Where-Object { -not $_.Enabled })
        Invoke-KzAction 'Привязка LLDP и LLTD ко всем адаптерам' {
            foreach ($b in $bind) { Enable-NetAdapterBinding -Name $b.Name -ComponentID $b.ComponentID -ErrorAction SilentlyContinue }
        }
    }
    Status = {
        if ($script:KzMode -eq 'Test') { return (New-KzStatus 'Unknown' '') }
        $all = @(Get-KzDiscoveryBindings)
        if ($all.Count -eq 0) { return (New-KzStatus 'NA' 'нет данных') }
        $on = @($all | Where-Object { $_.Enabled }).Count
        if ($on -eq 0) { New-KzStatus 'Applied' 'отвязаны' }
        elseif ($on -eq $all.Count) { New-KzStatus 'Default' 'по умолчанию' }
        else { New-KzStatus 'Partial' "частично ($($all.Count - $on)/$($all.Count))" }
    }
}

Add-KzTweak @{
    Id = 'net.background'; Section = 'network'; Impact = 'Низкое'
    Title = 'Без P2P-раздачи обновлений и автообновления Store'
    Description = 'Оптимизация доставки (Delivery Optimization) раздаёт скачанные обновления другим компьютерам через ваш исходящий канал. Когда он забит, пакеты игры встают в очередь в роутере (bufferbloat), и пинг прыгает. Магазин Microsoft тем временем сам скачивает и ставит обновления приложений. Твик оставляет загрузку обновлений только напрямую с серверов Microsoft, без раздачи, и выключает автообновление приложений Store — обновлять их можно вручную в Магазине. Эти же значения ставит ручной режим и полная блокировка обновлений, отдельный пункт нужен, если обновления у вас автоматические.'
    Registry = @(
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization' 'DODownloadMode' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\WindowsStore' 'AutoDownload' 2
    )
}

Add-KzTweak @{
    Id = 'tool.netcheck'; Section = 'network'; Kind = 'Tool'; Impact = ''; NoRevert = $true
    Title = 'Проверка интернета перед игрой: потери и пинг до серверов Valve'
    Description = 'За минуту проверяет всю цепочку — роутер, узел провайдера, ближайший адрес и четыре ближайших города Valve — и говорит, можно ли играть, где теряются пакеты (дома, на линии, у провайдера или дальше) и что делать. Ничего не меняет: только пинги, поэтому запускать можно и во время матча. Показывает путь до Valve по сетям (например, «Провайдер → Транстелеком → RETN → Valve») и говорит, изменился ли он с прошлой проверки. Результаты сохраняются, и видно, в какое время интернет портится; готовый текст для поддержки провайдера копируется клавишей C. Без меню оптимизатора: Scripts\NetCheck.ps1.'
    Choices = @(
        @{ Key = 'run'; Label = 'Проверить (1 минута)'; Recommended = $true; Apply = { [void](Invoke-KzScript 'NetCheck.ps1') } }
        @{ Key = 'long'; Label = 'Долгая проверка (5 минут) — если потери то есть, то нет'; Apply = { [void](Invoke-KzScript 'NetCheck.ps1' @('-Seconds', '300')) } }
    )
}
