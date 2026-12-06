# =====================================================================
#  Диагностика системы (только чтение)
# =====================================================================

function Get-KzDiagnostics {
    $list = New-Object System.Collections.Generic.List[object]
    $add = {
        param($Level, $Group, $Title, $Value, $Advice, $TweakId)
        $list.Add([pscustomobject]@{ Level = $Level; Group = $Group; Title = $Title; Value = [string]$Value; Advice = [string]$Advice; TweakId = $TweakId })
    }
    $s = $script:KzSys

    # --- Windows ---
    $ver = "$($s.OsName) $($s.DisplayVersion), сборка $($s.Build).$($s.Ubr)"
    if (-not $s.IsWin11) {
        & $add 'WARN' 'Windows' 'Версия Windows' $ver 'Автор LLC: Windows 11 превосходит Windows 10 во всём — ввод мыши обрабатывается в DWM, ввод для фоновых окон троттлится, лучше предсказание ветвлений на AMD, полная поддержка Thread Director на гибридных Intel.' $null
    } elseif ($s.Build -lt 22631) {
        & $add 'WARN' 'Windows' 'Версия Windows' $ver 'Сборка ниже 23H2 — автор LLC не рекомендует. Ставьте 25H2 (на процессорах слабее Ryzen 5 5600 / i5-12400F с видеокартой NVIDIA — 23H2).' $null
    } elseif ($s.Build -lt 26200) {
        & $add 'INFO' 'Windows' 'Версия Windows' $ver 'Автор LLC советует 25H2, если процессор мощнее Ryzen 5 5600 / i5-12400F; на более слабых процессорах с NVIDIA допустима 23H2 (баг с автобустом).' $null
    } else {
        & $add 'OK' 'Windows' 'Версия Windows' $ver '25H2 и новее — рекомендуемая автором LLC сборка.' $null
    }
    if (Test-KzPendingReboot) { & $add 'WARN' 'Windows' 'Ожидается перезагрузка' 'да' 'Часть изменений (оптимизатора или обновлений Windows) ещё не применена — перезагрузите компьютер.' $null }

    # --- Железо ---
    $mods = @($s.RamModules)
    if ($mods.Count -gt 0) {
        $type = switch ($mods[0].Type) { 24 { 'DDR3' } 26 { 'DDR4' } 34 { 'DDR5' } default { '' } }
        $cfg = ($mods | Measure-Object -Property Configured -Minimum).Minimum
        $rated = ($mods | Measure-Object -Property Speed -Maximum).Maximum
        $sodimm = $mods[0].FormFactor -eq 12
        $val = "$($s.RamGB) ГБ $type, $($mods.Count) шт., работает на $cfg МТ/с"
        $lowJedec = ($type -eq 'DDR4' -and $cfg -le 2666) -or ($type -eq 'DDR5' -and $cfg -le 4800) -or ($type -eq 'DDR3' -and $cfg -le 1333)
        if ($sodimm) {
            & $add 'INFO' 'Железо' 'Оперативная память' $val 'Ноутбучная память (SO-DIMM): профили XMP/EXPO обычно недоступны.' $null
        } elseif ($lowJedec) {
            & $add 'WARN' 'Железо' 'Оперативная память' $val "Частота похожа на базовую JEDEC — вероятно, профиль XMP/EXPO в BIOS выключен. Автор LLC: это частая ошибка, снижающая производительность иногда в разы. Включите XMP/EXPO в BIOS." $null
        } else {
            & $add 'OK' 'Железо' 'Оперативная память' $val 'Частота выше базовой — профиль XMP/EXPO, по-видимому, включён.' $null
        }
        if ($mods.Count -eq 1) { & $add 'WARN' 'Железо' 'Каналы памяти' 'одна планка' 'Одна планка работает в одноканальном режиме — CS2 очень чувствительна к пропускной способности памяти, вторая планка даёт заметный прирост FPS.' $null }
    }
    & $add 'INFO' 'Железо' 'Процессор' "$($s.CpuName), потоков: $($s.LogicalCpus)" 'Мышь и клавиатуру подключайте к USB-контроллерам процессора, а не чипсета, и по возможности к разным контроллерам (это пригодится для Affinity). Узнать, какой порт куда ведёт, можно в HWiNFO или Device Tweaker.' 'tool.devicetweaker'
    foreach ($g in @($s.Gpus)) {
        $adv = if ($g.Vendor -eq 'NVIDIA') { 'Автор LLC: удаляйте старый драйвер через DDU и ставьте последний драйвер через NVCleanstall (раздел «Скачивание программ»), предварительно заблокировав автоустановку драйверов.' } else { '' }
        & $add 'INFO' 'Железо' 'Видеокарта' "$($g.Name) — драйвер $($g.Version)" $adv $(if ($g.Vendor -eq 'NVIDIA') { 'game.nvidia' } else { $null })
    }

    # --- Игра и задержки ---
    $plan = Get-KzActivePowerScheme
    if ($plan.Name -eq 'CS2_Optimized') { & $add 'OK' 'Игра' 'План электропитания' $plan.Name '' 'power.plan' }
    else { & $add 'WARN' 'Игра' 'План электропитания' $plan.Name 'Включите схему CS2_Optimized: без парковки ядер и программных динамических политик.' 'power.plan' }

    $hags = Get-KzRegValue 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers' 'HwSchMode'
    if ($hags.Exists -and [int]$hags.Value -eq 2) { & $add 'OK' 'Игра' 'HAGS' 'включено' '' 'game.hags' }
    elseif (-not $hags.Exists) { & $add 'INFO' 'Игра' 'HAGS' 'по умолчанию' 'В Windows 11 HAGS включается сам на поддерживаемых видеокартах; можно включить явно.' 'game.hags' }
    else { & $add 'WARN' 'Игра' 'HAGS' 'выключено' 'Автор LLC рекомендует включить HAGS: команды рендера не застревают в программной очереди при всплесках ISR/DPC.' 'game.hags' }

    $dvr = [int](Get-KzRegData 'HKCU:\System\GameConfigStore' 'GameDVR_Enabled' 1)
    $gm = [int](Get-KzRegData 'HKCU:\Software\Microsoft\GameBar' 'AutoGameModeEnabled' 1)
    if ($dvr -eq 0 -and $gm -eq 0) { & $add 'OK' 'Игра' 'Game Bar и Игровой режим' 'выключены' '' 'game.gamebar' }
    else { & $add 'WARN' 'Игра' 'Game Bar и Игровой режим' $(if ($gm -ne 0) { 'Игровой режим включён' } else { 'запись игр включена' }) 'Автор LLC советует выключить оба.' 'game.gamebar' }

    $fse = Get-KzStatus (Get-KzTweak 'game.fse')
    if ($fse.Choice -eq 'fse') { & $add 'OK' 'Игра' 'Полноэкранный режим' 'FSE' '' 'game.fse' }
    else { & $add 'WARN' 'Игра' 'Полноэкранный режим' 'FSO' 'FSO добавляет около 100 мкс на кадр на уровне DWM — включите FSE.' 'game.fse' }

    $prio = Get-KzRegValue 'HKLM:\SYSTEM\CurrentControlSet\Control\PriorityControl' 'Win32PrioritySeparation'
    $pv = if ($prio.Exists) { '0x{0:X}' -f [uint32]$prio.Value } else { 'нет' }
    if ($prio.Exists -and [uint32]$prio.Value -eq 0x18) { & $add 'OK' 'Игра' 'Win32PrioritySeparation' $pv '' 'game.win32prio' }
    else { & $add 'INFO' 'Игра' 'Win32PrioritySeparation' $pv 'Автор LLC рекомендует 0x18 (фиксированный длинный квант).' 'game.win32prio' }

    if ([int](Get-KzRegData 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\kernel' 'SerializeTimerExpiration' 0) -eq 1) { & $add 'OK' 'Игра' 'Прерывания таймера' 'на ядре 0' '' 'game.timer' }
    else { & $add 'WARN' 'Игра' 'Прерывания таймера' 'по умолчанию' 'SerializeTimerExpiration=1 — меньше таймерных DPC на ядрах игры.' 'game.timer' }

    $bcd = Get-KzBcdValues
    if ($bcd['useplatformclock'] -ieq 'Yes') {
        & $add 'WARN' 'Игра' 'Таймер в загрузчике' 'useplatformclock = Yes' 'Принудительный HPET как источник QPC — каждый вызов таймера в игре становится медленнее. Удалите: «bcdedit /deletevalue useplatformclock» в командной строке администратора и перезагрузитесь.' $null
    }
    foreach ($n in @('useplatformtick', 'disabledynamictick', 'tscsyncpolicy')) {
        if ($bcd.ContainsKey($n)) { & $add 'INFO' 'Игра' 'Параметр загрузчика' "$n = $($bcd[$n])" "Задан вручную (не оптимизатором). Автор LLC эти параметры не рекомендует; если не уверены — удалите: «bcdedit /deletevalue $n»." $null }
    }

    $mm = Get-KzMmcssRecommendation
    $mmOn = [int](Get-KzRegData 'HKLM:\SYSTEM\CurrentControlSet\Services\MMCSS' 'Start' 2) -ne 4
    $mmTxt = if ($mmOn) { 'включена' } else { 'выключена' }
    if (($mm.Choice -eq 'off' -and -not $mmOn) -or ($mm.Choice -eq 'on' -and $mmOn)) { & $add 'OK' 'Игра' 'MMCSS' $mmTxt "Соответствует рекомендации: $($mm.Reason)." 'game.mmcss' }
    else { & $add 'WARN' 'Игра' 'MMCSS' $mmTxt "Рекомендация автора LLC: $($mm.Reason)." 'game.mmcss' }

    if ($s.Cs2Path) {
        $pref = [string](Get-KzRegData 'HKCU:\Software\Microsoft\DirectX\UserGpuPreferences' $s.Cs2Path '')
        if ($pref -eq 'GpuPreference=2;') { & $add 'OK' 'Игра' 'CS2: видеокарта' 'дискретная' $s.Cs2Path 'game.cs2.gpu' }
        elseif ($s.IsLaptop) { & $add 'WARN' 'Игра' 'CS2: видеокарта' 'не задана' "На ноутбуке CS2 может запуститься на встроенной графике — задайте дискретную. Путь: $($s.Cs2Path)" 'game.cs2.gpu' }
        else { & $add 'OK' 'Игра' 'CS2' 'найдена' $s.Cs2Path 'game.cs2.gpu' }
    } elseif ($s.SteamPath) {
        & $add 'INFO' 'Игра' 'CS2' 'не найдена' 'CS2 не установлена в библиотеках Steam — пункты для cs2.exe недоступны.' $null
    }
    if ((Get-KzRegData 'HKCU:\Control Panel\Mouse' 'MouseSpeed' '1') -ne '0') { & $add 'INFO' 'Игра' 'Акселерация мыши' 'включена' 'В CS2 не влияет (raw input), но на рабочем столе движение нелинейное.' 'game.mouse' }

    # --- Сеть ---
    foreach ($nic in @(Get-KzNicList)) {
        $state = if ($nic.Up) { 'подключён' } else { 'отключён' }
        & $add 'INFO' 'Сеть' 'Адаптер' "$($nic.Description) — $($nic.Model), $state" 'Автор LLC: ставьте последний драйвер с сайта производителя сетевой карты; NetAdapterCx новее и производительнее NDIS.' 'net.adapter'
    }

    # --- Защита ---
    $p = Get-KzProtectionInfo
    if ($script:KzMode -ne 'Test') {
        try {
            $dg = Get-CimInstance -ClassName Win32_DeviceGuard -Namespace 'root\Microsoft\Windows\DeviceGuard' -ErrorAction Stop
            if (@($dg.SecurityServicesRunning) -contains 2) { & $add 'WARN' 'Защита' 'Целостность памяти (HVCI)' 'работает' 'HVCI заметно снижает FPS. Для Faceit оставьте VBS, а HVCI выключите.' 'sec.vbs' }
            else { & $add 'OK' 'Защита' 'Целостность памяти (HVCI)' 'не работает' '' 'sec.vbs' }
        } catch { }
    }
    if ($p.Defender -eq 'вкл') { & $add 'INFO' 'Защита' 'Защитник Windows' 'включён' 'Тратит циклы процессора в фоне. Отключается в Безопасном режиме — оптимизатор сделает это сам.' 'sec.defender' }
    else { & $add 'OK' 'Защита' 'Защитник Windows' $p.Defender '' 'sec.defender' }
    if ($p.Updates -eq 'авто') { & $add 'INFO' 'Защита' 'Обновления Windows' 'автоматически' 'Установите все обновления, затем заблокируйте их, чтобы Windows не сбрасывала настройки.' 'sec.updates' }
    else { & $add 'OK' 'Защита' 'Обновления Windows' $p.Updates '' 'sec.updates' }
    if ([int](Get-KzRegData 'HKLM:\SOFTWARE\WUBlocker' 'DriverUpdatesLocked' 0) -ne 1) { & $add 'WARN' 'Защита' 'Автоустановка драйверов' 'разрешена' 'Windows Update может молча заменить драйвер видеокарты.' 'sec.drivers' }
    else { & $add 'OK' 'Защита' 'Автоустановка драйверов' 'заблокирована' '' 'sec.drivers' }

    # --- Фон ---
    if ($script:KzMode -ne 'Test') {
        $placebo = @{
            'ProcessLasso' = 'Process Lasso'; 'ProcessGovernor' = 'Process Lasso'; 'ISLC' = 'ISLC'; 'Intelligent standby list cleaner ISLC' = 'ISLC'
            'MemReduct' = 'MemReduct'; 'TimerResolution' = 'TimerResolution'; 'SetTimerResolution' = 'SetTimerResolution'
            'WiseGameBooster' = 'Wise Game Booster'; 'RazerCortex' = 'Razer Cortex'; 'GameFire' = 'Game Fire'
        }
        $found = @()
        foreach ($proc in @(Get-Process -ErrorAction SilentlyContinue)) { if ($placebo.ContainsKey($proc.ProcessName)) { $found += $placebo[$proc.ProcessName] } }
        $found = @($found | Select-Object -Unique)
        if ($found.Count -gt 0) { & $add 'WARN' 'Фон' 'Программы-«плацебо»' ($found -join ', ') 'Автор LLC: Process Lasso, ISLC, MemReduct и таймеры 0,5 мс сами тратят процессор, увеличивают page faults и DPC и вызывают статтеры. Закройте и уберите из автозагрузки.' 'tool.autoruns' }
        else { & $add 'OK' 'Фон' 'Программы-«плацебо»' 'не запущены' 'Process Lasso, ISLC, MemReduct, TimerResolution и «бустеры» не найдены.' $null }
        $bg = @{ 'GameBar' = 'Game Bar'; 'Widgets' = 'Виджеты'; 'OneDrive' = 'OneDrive'; 'PhoneExperienceHost' = 'Связь с телефоном'; 'Copilot' = 'Copilot'; 'msedge' = 'Edge' }
        $run = @()
        foreach ($proc in @(Get-Process -ErrorAction SilentlyContinue)) { if ($bg.ContainsKey($proc.ProcessName)) { $run += $bg[$proc.ProcessName] } }
        $run = @($run | Select-Object -Unique)
        if ($run.Count -gt 0) { & $add 'INFO' 'Фон' 'Фоновые программы Windows' ($run -join ', ') 'Работают в фоне и тратят циклы процессора: отключаются пунктами раздела «Конфиденциальность и фон», «Интерфейс» и удалением приложений.' 'priv.background' }
    }
    return , $list.ToArray()
}

function Show-KzDiagnostics {
    if (-not $script:KzUi.Preview) { Show-KzBusy 'Сбор данных о системе...' }
    $items = Get-KzDiagnostics
    $idx = 0
    while ($true) {
        $rows = @()
        $last = $null
        $warn = 0
        foreach ($d in $items) {
            if ($d.Group -ne $last) {
                $rows += [pscustomobject]@{ Text = (KC 'Head') + $d.Group + (KC 'R'); Selectable = $false }
                $last = $d.Group
            }
            $badge = switch ($d.Level) {
                'OK' { (KC 'Ok') + '[ OK ]' } 'WARN' { $warn++; (KC 'Warn') + '[ !! ]' } 'BAD' { $warn++; (KC 'Bad') + '[ XX ]' } default { (KC 'Info') + '[INFO]' }
            }
            $detail = @()
            if ($d.Advice) { $detail += $d.Advice }
            if ($d.TweakId) { $t = Get-KzTweak $d.TweakId; if ($t) { $detail += (KC 'Acc') + "Enter — открыть пункт «$($t.Title)»" + (KC 'R') } }
            $rows += [pscustomobject]@{ Text = $badge + ' ' + (KC 'Txt') + (Format-KzFit $d.Title 30) + ' ' + (KC 'Dim') + $d.Value + (KC 'R'); Detail = $detail; Data = $d }
        }
        $r = Read-KzList -Crumbs @('Главное меню', "Диагностика — замечаний: $warn") -Rows $rows -Index $idx -DetailLines 5 -Letters @('R') `
            -Footer ('Enter — открыть связанный пункт' + $script:KzDot + 'R — обновить' + $script:KzDot + 'Esc — назад')
        $idx = $r.Index
        if ($r.Action -eq 'Back') { return }
        if ($r.Action -eq 'Letter') { Clear-KzStatusCache; $script:KzNicCache = $null; Show-KzBusy 'Сбор данных о системе...'; $items = Get-KzDiagnostics; continue }
        if ($r.Action -eq 'Enter' -and $r.Row -and $r.Row.Data -and $r.Row.Data.TweakId) {
            $t = Get-KzTweak $r.Row.Data.TweakId
            if ($t) {
                $sec = ($script:KzSections | Where-Object { $_.Id -eq $t.Section } | Select-Object -First 1).Title
                Show-KzTweak $t @('Главное меню', $sec)
                Clear-KzStatusCache
                $items = Get-KzDiagnostics
            }
        }
        if ($script:KzUi.Preview) { return }
    }
}
