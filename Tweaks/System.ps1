# =====================================================================
#  Раздел «Питание, память и устройства»
# =====================================================================

function Invoke-KzPowerPlan([string]$Mode) {
    Set-KzData 'ActiveScheme' (Get-KzActivePowerScheme).Guid
    $code = Invoke-KzScript 'PowerPlan.ps1' @('-Mode', $Mode)
    if ($code -ne 0) { throw "PowerPlan.ps1 завершился с кодом $code" }
}

Add-KzTweak @{
    Id = 'power.plan'; Section = 'system'; Impact = 'Высокое'
    Title = 'Схема электропитания'
    Description = 'CS2_Optimized: процессор всегда на максимальной частоте, парковка ядер и программные динамические политики производительности выключены (они мешают аппаратным), политики планирования для процессоров с энергоэффективными ядрами, без энергосбережения PCIe, USB, диска и видеокарты. Простой процессора (idle) не отключается — как и у автора LLC: выигрыш в наносекунды не стоит +5 °C. На ноутбуке от батареи выбирайте «Сбалансированная (оптимизированная)».'
    Choices = @(
        @{ Key = 'perf'; Label = 'CS2_Optimized — максимальная производительность'; Short = 'CS2_Optimized'; Recommended = $true; Apply = { Invoke-KzPowerPlan 'Performance' } }
        @{ Key = 'balanced'; Label = 'Сбалансированная (оптимизированная) — для ноутбука от батареи'; Short = 'Сбаланс. (опт.)'; Apply = { Invoke-KzPowerPlan 'Balanced' } }
        @{ Key = 'restore'; Label = 'Стандартные схемы Windows'; Short = 'стандартная'; Apply = { Invoke-KzPowerPlan 'RestoreDefaults' } }
    )
    DefaultChoice = 'restore'
    Status = {
        $a = Get-KzActivePowerScheme
        if ($a.Name -eq 'CS2_Optimized') { New-KzStatus 'Applied' 'CS2_Optimized' 'perf' }
        elseif ($a.Name -like '*Оптимизированная*') { New-KzStatus 'Applied' 'Сбаланс. (опт.)' 'balanced' }
        elseif ($a.Name) { New-KzStatus 'Default' $a.Name }
        else { New-KzStatus 'Default' 'по умолчанию' }
    }
    Revert = {
        param($Data)
        [void](Invoke-KzScript 'PowerPlan.ps1' @('-Mode', 'RestoreDefaults'))
        if ($Data -and $Data.ActiveScheme) { [void](Invoke-KzExternal 'powercfg.exe' @('/setactive', $Data.ActiveScheme)) }
    }
}

$script:KzUsbPowerValues = @('EnhancedPowerManagementEnabled', 'SelectiveSuspendEnabled', 'EnableSelectiveSuspend', 'AllowIdleIrpInD3')

Add-KzTweak @{
    Id = 'power.devices'; Section = 'system'; Impact = 'Среднее'; Reboot = $true
    Title = 'Отключить энергосбережение устройств и USB'
    Description = 'Снимает «Разрешить отключение этого устройства для экономии энергии» у всех устройств в Диспетчере устройств и отключает выборочную приостановку и энергосбережение в параметрах USB- и Bluetooth-устройств. Мышь, клавиатура, аудио и сеть не засыпают и не тратят время на пробуждение. Пробуждение ПК от мыши и клавиатуры не меняется. На ноутбуке от батареи немного сократится время работы.'
    Apply = {
        param($Choice)
        $names = Invoke-KzAction 'Энергосбережение устройств (MSPower_DeviceEnable)' {
            foreach ($i in @(Get-CimInstance -Namespace 'root\wmi' -ClassName 'MSPower_DeviceEnable' -ErrorAction SilentlyContinue)) {
                if ($i.Enable) {
                    try { $i.Enable = $false; Set-CimInstance -InputObject $i -ErrorAction Stop | Out-Null; $i.InstanceName } catch { }
                }
            }
        }
        Set-KzData 'Devices' @($names | Where-Object { $_ })
        foreach ($root in @('USB', 'USBSTOR', 'BTHUSB')) {
            $rp = "HKLM:\SYSTEM\CurrentControlSet\Enum\$root"
            foreach ($dev in (Get-KzSubKeyNames $rp)) {
                foreach ($inst in (Get-KzSubKeyNames "$rp\$dev")) {
                    $dp = "$rp\$dev\$inst\Device Parameters"
                    if (-not (Test-KzRegKey $dp)) { continue }
                    foreach ($v in $script:KzUsbPowerValues) {
                        try { Set-KzReg $dp $v 0 } catch { Write-KzLog "Нет доступа: $dp\$v" 'WARN' }
                    }
                }
            }
        }
    }
    Revert = {
        param($Data)
        $list = @($Data.Devices | Where-Object { $_ })
        if ($list.Count -eq 0) { return }
        Invoke-KzAction 'Возврат энергосбережения устройств' {
            foreach ($i in @(Get-CimInstance -Namespace 'root\wmi' -ClassName 'MSPower_DeviceEnable' -ErrorAction SilentlyContinue)) {
                if ($list -contains $i.InstanceName -and -not $i.Enable) {
                    try { $i.Enable = $true; Set-CimInstance -InputObject $i -ErrorAction Stop | Out-Null } catch { }
                }
            }
        }
    }
}

Add-KzTweak @{
    Id = 'power.throttling'; Section = 'system'; Impact = 'Низкое'; Reboot = $true
    Title = 'Без Power Throttling (EcoQoS) и оценки энергопотребления'
    Description = 'Power Throttling (EcoQoS) переводит «фоновые» с точки зрения Windows процессы на энергоэффективные ядра и низкие частоты. Под раздачу попадают Discord, OBS, браузер с трансляцией и сама игра на секунды после Alt+Tab — отсюда подлагивания. Твик выключает его для всей системы и заодно отключает постоянную оценку энергопотребления каждого процесса (страница «Батарея» в Параметрах). Сильнее всего заметно на процессорах Intel с E-ядрами и на ноутбуках со схемой «Сбалансированная»; от батареи ноутбук проработает немного меньше.'
    Registry = @(
        KReg 'HKLM:\SYSTEM\CurrentControlSet\Control\Power\PowerThrottling' 'PowerThrottlingOff' 1
        KReg 'HKLM:\SYSTEM\CurrentControlSet\Control\Power' 'EnergyEstimationEnabled' 0 -Default 1
    )
}

Add-KzTweak @{
    Id = 'power.hibernate'; Section = 'system'; Impact = 'Низкое'; Reboot = $true
    Title = 'Отключить быстрый запуск и гибернацию'
    Description = 'Быстрый запуск — это гибернация ядра: при «выключении» драйверы и таймеры не перезапускаются, и система неделями работает без настоящей перезагрузки, накапливая состояние. Без него каждое включение — чистый старт. Заодно удаляется hiberfil.sys (освобождает несколько гигабайт). Режим сна продолжает работать.'
    Registry = @(KReg 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power' 'HiberbootEnabled' 0 -Default 1)
    Apply = {
        param($Choice)
        Set-KzData 'Hibernate' ([int](Get-KzRegData 'HKLM:\SYSTEM\CurrentControlSet\Control\Power' 'HibernateEnabled' 1))
        [void](Invoke-KzExternal 'powercfg.exe' @('/hibernate', 'off'))
    }
    Revert = { param($Data) if ($Data -and [int]$Data.Hibernate -eq 1) { [void](Invoke-KzExternal 'powercfg.exe' @('/hibernate', 'on')) } }
    RevertDefault = { [void](Invoke-KzExternal 'powercfg.exe' @('/hibernate', 'on')) }
}

Add-KzTweak @{
    Id = 'tool.devicetweaker'; Section = 'system'; Kind = 'Tool'; Impact = 'Высокое'; Reboot = $true; NoRevert = $true
    Title = 'Affinity и MSI Mode (Device Tweaker)'
    Description = 'По словам автора LLC — важнейший твик. Привязывает прерывания устройств (USB-контроллеры мыши и клавиатуры, видеокарта, сеть) к разным ядрам: меньше программных очередей ISR/DPC и перегрузки одного ядра, стабильнее производительность между запусками игры. MSI Mode включается всем устройствам с максимумом сообщений. В окне нажмите «Auto Optimization» и проверьте, что мышь и клавиатура видны на отдельных USB-контроллерах (лучше — подключены к портам процессора, а не чипсета). Скрипт сам делает резервную копию и умеет её восстановить.'
    Choices = @(
        @{ Key = 'gui'; Label = 'Открыть Device Tweaker (окно, рекомендуется)'; Recommended = $true; Apply = { [void](Invoke-KzScript 'device_tweaker.ps1') } }
        @{ Key = 'auto'; Label = 'Автоматическая оптимизация без окна (с резервной копией)'; Apply = { [void](Invoke-KzScript 'device_tweaker.ps1' @('-AutoOptimize', '-Backup', 'yes', '-NicMsi', 'yes')) } }
    )
}

Add-KzTweak @{
    Id = 'tool.interrupts'; Section = 'system'; Kind = 'Tool'; Impact = ''; NoRevert = $true; Screen = 'Show-KzInterrupts'
    Title = 'Замер прерываний и DPC по ядрам'
    Description = 'Показывает, сколько времени каждое ядро тратит на прерывания (ISR) и отложенные вызовы драйверов (DPC), и текущее разрешение системного таймера. Так видно, сработал ли Device Tweaker (прерывания разъехались по разным ядрам), не перегружено ли ядро 0 и не держит ли какая-то программа таймер 0,5 мс. Замер — 10 секунд в простое или 20 секунд в игре. Ничего не меняет.'
}

Add-KzTweak @{
    Id = 'sys.memcomp'; Section = 'system'; Impact = 'Низкое'; Requires = @('Ram16'); Reboot = $true
    Title = 'Отключить сжатие памяти'
    Description = 'При 16 ГБ ОЗУ и больше сжатие страниц только тратит процессорное время (процесс «Сжатая память»). После отключения при нехватке памяти Windows сразу использует файл подкачки. Сторонние «чистильщики памяти» (ISLC, MemReduct) не нужны — они увеличивают число page faults и вызывают статтеры.'
    Apply = {
        param($Choice)
        $was = $true
        try { $was = [bool](Get-MMAgent -ErrorAction Stop).MemoryCompression } catch { }
        Set-KzData 'WasEnabled' $was
        Invoke-KzAction 'Disable-MMAgent -MemoryCompression' { Disable-MMAgent -MemoryCompression -ErrorAction Stop }
    }
    Revert = { param($Data) if ($null -eq $Data -or $Data.WasEnabled -ne $false) { Invoke-KzAction 'Enable-MMAgent -MemoryCompression' { Enable-MMAgent -MemoryCompression -ErrorAction SilentlyContinue } } }
    RevertDefault = { Invoke-KzAction 'Enable-MMAgent -MemoryCompression' { Enable-MMAgent -MemoryCompression -ErrorAction SilentlyContinue } }
    Status = {
        if ($script:KzMode -eq 'Test') { return (New-KzStatus 'Unknown' '') }
        try {
            if ((Get-MMAgent -ErrorAction Stop).MemoryCompression) { New-KzStatus 'Default' 'вкл' } else { New-KzStatus 'Applied' 'выкл' }
        } catch { New-KzStatus 'Unknown' 'нет данных' }
    }
}

$mm = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management'
$fs = 'HKLM:\SYSTEM\CurrentControlSet\Control\FileSystem'
Add-KzTweak @{
    Id = 'sys.ntfs'; Section = 'system'; Impact = 'Низкое'; Reboot = $true
    Title = 'Память и NTFS: ядро в ОЗУ, без отметок доступа и имён 8.3'
    Description = 'Ядро и драйверы не выгружаются в файл подкачки; NTFS не обновляет время последнего доступа при каждом чтении файла и не создаёт короткие имена 8.3. Эффект небольшой (меньше лишних операций записи), побочных эффектов при достаточном объёме ОЗУ нет.'
    Registry = @(
        KReg $mm 'DisablePagingExecutive' 1 -Default 0
        KReg $fs 'NtfsDisableLastAccessUpdate' 0x80000001 -Default 0x80000002
        KReg $fs 'NtfsDisable8dot3NameCreation' 1 -Default 2
    )
}

$script:KzPagingFiles = @{ Path = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management'; Name = 'PagingFiles' }
function New-KzPagefileChoice([string]$Key, [string]$Label, [string]$Short, [string[]]$Value) {
    @{ Key = $Key; Label = $Label; Short = $Short; Registry = @(KReg $script:KzPagingFiles.Path 'PagingFiles' $Value 'MultiString') }
}
Add-KzTweak @{
    Id = 'sys.pagefile'; Section = 'system'; Impact = 'Низкое'; Reboot = $true
    Title = 'Файл подкачки'
    Description = 'Фиксированный размер не даёт файлу подкачки расширяться во время игры. 8 ГБ — для 16 ГБ ОЗУ и больше, 16 ГБ — для 8 ГБ ОЗУ. Полное отключение прироста не даёт: лимит выделяемой памяти станет равен объёму ОЗУ, и CS2 или браузер могут вылетать с «нехваткой памяти» даже при свободной ОЗУ; дампы сбоев тоже перестанут создаваться.'
    Choices = @(
        (New-KzPagefileChoice 'auto' 'Автоматически (Windows по умолчанию)' 'авто' @('?:\pagefile.sys'))
        (New-KzPagefileChoice 'f8' 'Фиксированный 8 ГБ на системном диске' 'фикс. 8 ГБ' @("$env:SystemDrive\pagefile.sys 8192 8192"))
        (New-KzPagefileChoice 'f16' 'Фиксированный 16 ГБ на системном диске' 'фикс. 16 ГБ' @("$env:SystemDrive\pagefile.sys 16384 16384"))
        (New-KzPagefileChoice 'none' 'Отключить (не рекомендуется)' 'выключен' @())
    )
    DefaultChoice = 'auto'
    Status = {
        $v = Get-KzRegValue $script:KzPagingFiles.Path 'PagingFiles'
        $items = @($v.Value | Where-Object { $_ })
        if ($items.Count -eq 0) { return (New-KzStatus 'Applied' 'выключен' 'none') }
        if ($items[0].StartsWith('?:')) { return (New-KzStatus 'Default' 'авто' 'auto') }
        if ($items[0] -match '\s(\d+)\s+(\d+)\s*$' -and $Matches[1] -eq $Matches[2] -and [int]$Matches[1] -gt 0) {
            $gb = [Math]::Round([int]$Matches[1] / 1024, 1)
            $key = switch ([int]$Matches[1]) { 8192 { 'f8' } 16384 { 'f16' } default { $null } }
            return (New-KzStatus 'Applied' "фикс. $gb ГБ" $key)
        }
        return (New-KzStatus 'Default' 'по выбору системы')
    }
}

Add-KzTweak @{
    Id = 'sys.shadercache'; Section = 'system'; Impact = 'Низкое'
    Title = 'Не удалять кэш шейдеров DirectX автоматически'
    Description = 'Задача очистки диска (SilentCleanup) и «Контроль памяти» периодически удаляют кэш шейдеров DirectX. После этого CS2 заново компилирует шейдеры, и первые матчи идут со статтерами. Твик запрещает только автоматическую очистку этого кэша: вручную через «Очистку диска» его по-прежнему можно удалить (это нужно после смены драйвера, если появились артефакты). Кэш занимает от сотен мегабайт до нескольких гигабайт.'
    Registry = @(KReg 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\VolumeCaches\D3D Shader Cache' 'Autorun' 0 -Default 1)
}

Add-KzTweak @{
    Id = 'sys.idletasks'; Section = 'system'; Kind = 'Action'; Impact = ''; NoRevert = $true
    Title = 'Выполнить отложенные фоновые задачи сейчас'
    Description = 'После обновлений Windows, .NET и драйверов система неделю доделывает работу «в простое»: компилирует сборки .NET (mscorsvw.exe грузит процессор на минуты), выполняет задачи обслуживания, оптимизирует диски. Простоем Windows считает и разминку, когда вы не трогаете мышь. Этот пункт делает всё сразу, пока вы рядом: компиляция отложенных сборок .NET, задачи простоя, TRIM для SSD. Займёт от минуты до получаса — запускайте после обновлений и не перед матчем.'
    Apply = {
        param($Choice)
        $net = Join-Path $env:SystemRoot 'Microsoft.NET'
        foreach ($fw in @('Framework64', 'Framework')) {
            $ngen = Join-Path $net "$fw\v4.0.30319\ngen.exe"
            if (-not (Test-Path -LiteralPath $ngen)) { continue }
            Write-Host "  .NET ($fw): компиляция отложенных сборок..." -ForegroundColor Cyan
            $r = Invoke-KzExternal $ngen @('executeQueuedItems')
            Write-Host $(if ($r.ExitCode -eq 0) { '      готово' } else { "      код $($r.ExitCode)" }) -ForegroundColor DarkGray
        }
        Write-Host '  Задачи простоя Windows (выполняются в фоне ещё несколько минут)...' -ForegroundColor Cyan
        [void](Invoke-KzExternal 'rundll32.exe' @('advapi32.dll,ProcessIdleTasks'))
        Write-Host '  Оптимизация дисков: TRIM для SSD, дефрагментация HDD...' -ForegroundColor Cyan
        $r = Invoke-KzExternal 'defrag.exe' @('/C', '/O', '/H')
        Write-Host $(if ($r.ExitCode -eq 0) { '      готово' } else { "      код $($r.ExitCode)" }) -ForegroundColor DarkGray
    }
}

Add-KzTweak @{
    Id = 'tool.sound'; Section = 'system'; Kind = 'Tool'; Impact = 'Низкое'; NoRevert = $true
    Title = 'Звук: лишние устройства и монопольный режим'
    Description = 'Рекомендация автора LLC: в окне «Звук» на вкладках «Воспроизведение» и «Запись» отключите все устройства, которыми не пользуетесь (правый клик → Отключить), а в свойствах используемых устройств на вкладке «Дополнительно» снимите обе галочки монопольного режима. Это нельзя надёжно сделать скриптом, поэтому откроется классическое окно «Звук».'
    Choices = @(
        @{ Key = 'open'; Label = 'Открыть окно «Звук»'; Recommended = $true; Apply = { Invoke-KzAction 'Открыть mmsys.cpl' { Start-Process 'control.exe' -ArgumentList 'mmsys.cpl,,0' } } }
    )
}
