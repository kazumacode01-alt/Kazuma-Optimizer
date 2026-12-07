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
