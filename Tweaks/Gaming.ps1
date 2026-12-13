# =====================================================================
#  Раздел «Игра и задержки»
# =====================================================================

$gcs = 'HKCU:\System\GameConfigStore'
$script:KzX3DNote = 'ВНИМАНИЕ: у вас Ryzen X3D с двумя кристаллами. Драйвер AMD 3D V-Cache узнаёт игру через Игровой режим и Xbox Game Bar и только тогда переводит её на кристалл с кэшем. Без них потоки CS2 расходятся по обоим кристаллам, и задержка между ними снижает FPS. На этом процессоре пункт применять не стоит (в профилях он снят).'

Add-KzTweak @{
    Id = 'game.fse'; Section = 'game'; Impact = 'Среднее'
    Title = 'Полноэкранный режим: FSE вместо FSO'
    Description = 'FSO (оптимизация во весь экран) пропускает кадры игры через композитор DWM: по замерам автора LLC это около 100 мкс накладных расходов на каждый кадр плюс программная синхронизация перед выводом на дисплей. FSE — настоящий эксклюзивный полноэкранный режим. Твик включает FSE сразу для всех игр (галочка «Отключить оптимизацию во весь экран» в свойствах exe не нужна) и выключает «Оптимизации для оконных игр». В CS2 выберите режим отображения «Полный экран».'
    Choices = @(
        @{ Key = 'fse'; Label = 'FSE — эксклюзивный полный экран'; Short = 'FSE'; Recommended = $true
            Registry = @(
                KReg $gcs 'GameDVR_FSEBehaviorMode' 2
                KReg $gcs 'GameDVR_HonorUserFSEBehaviorMode' 1
                KReg $gcs 'GameDVR_DXGIHonorFSEWindowsCompatible' 1
                KReg $gcs 'GameDVR_FSEBehavior' 2
                KReg $gcs 'GameDVR_DSEBehavior' 2
                KReg $gcs 'GameDVR_EFSEFeatureFlags' 0
            )
            Apply = { Set-KzDxGlobalSetting 'SwapEffectUpgradeEnable' '0' }
        }
        @{ Key = 'fso'; Label = 'FSO — как в Windows по умолчанию'; Short = 'FSO'
            Registry = @(
                KReg $gcs 'GameDVR_FSEBehaviorMode' 0
                KReg $gcs 'GameDVR_HonorUserFSEBehaviorMode' 0
                KReg $gcs 'GameDVR_DXGIHonorFSEWindowsCompatible' 0
                KReg $gcs 'GameDVR_FSEBehavior' '<delete>'
                KReg $gcs 'GameDVR_DSEBehavior' '<delete>'
            )
            Apply = { Set-KzDxGlobalSetting 'SwapEffectUpgradeEnable' $null }
        }
    )
    DefaultChoice = 'fso'
    Status = {
        $fse = Get-KzChoice (Get-KzTweak 'game.fse') 'fse'
        if (Test-KzEntries $fse.Registry) { New-KzStatus 'Applied' 'FSE' 'fse' } else { New-KzStatus 'Default' 'FSO' 'fso' }
    }
}

Add-KzTweak @{
    Id = 'game.gamebar'; Section = 'game'; Impact = 'Среднее'
    Title = 'Отключить Game Bar, запись игр и Игровой режим'
    Description = 'Game Bar и фоновая запись (Game DVR) впустую тратят циклы процессора. Игровой режим, по словам автора LLC, не документирован и работает через приоритизацию потоков и CPU Sets — в большинстве случаев он бесполезен или снижает предсказуемость производительности. Протоколы ms-gamebar перенаправляются на заглушку, чтобы при запуске игр не всплывало окно «Получите приложение». Исключение — Ryzen X3D с двумя кристаллами (7900X3D, 7950X3D, 9900X3D, 9950X3D): им Игровой режим и Game Bar нужны.'
    Note = { if (Test-KzDualCcdX3D) { $script:KzX3DNote } }
    Registry = @(
        KReg $gcs 'GameDVR_Enabled' 0 -Default 1
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\GameDVR' 'AppCaptureEnabled' 0
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\GameDVR' 'AllowGameDVR' 0
        KReg 'HKCU:\Software\Microsoft\GameBar' 'UseNexusForGameBarEnabled' 0
        KReg 'HKCU:\Software\Microsoft\GameBar' 'ShowStartupPanel' 0
        KReg 'HKCU:\Software\Microsoft\GameBar' 'AutoGameModeEnabled' 0
        KReg 'HKCU:\Software\Microsoft\GameBar' 'AllowAutoGameMode' 0
    )
    Apply = {
        param($Choice)
        $stub = '"' + $env:SystemRoot + '\System32\systray.exe"'
        foreach ($root in @('HKLM:\SOFTWARE\Classes', 'HKCU:\Software\Classes')) {
            foreach ($proto in @('ms-gamebar', 'ms-gamebarservices')) {
                Set-KzReg "$root\$proto" '(Default)' "URL:$proto" 'String'
                Set-KzReg "$root\$proto" 'URL Protocol' '' 'String'
                Set-KzReg "$root\$proto" 'NoOpenWith' '' 'String'
                Set-KzReg "$root\$proto\shell\open\command" '(Default)' $stub 'String'
            }
        }
        Invoke-KzAction 'Завершение GameBar.exe и bcastdvr.exe' { Stop-Process -Name GameBar, bcastdvr -Force -ErrorAction SilentlyContinue }
    }
}

Add-KzTweak @{
    Id = 'game.gamebar.remove'; Section = 'game'; Kind = 'Action'; Impact = 'Низкое'; NoRevert = $true
    Tags = @('Необратимо')
    Title = 'Удалить приложение Xbox Game Bar'
    Description = 'Удаляет оверлей Xbox Game Bar для всех пользователей и из образа системы, чтобы он не появлялся в фоне. Вернуть его можно только из Microsoft Store («Xbox Game Bar»). Сначала примените пункт «Отключить Game Bar...» — он ставит заглушку на протоколы ms-gamebar.'
    Note = { if (Test-KzDualCcdX3D) { $script:KzX3DNote } }
    Apply = {
        param($Choice)
        Invoke-KzAction 'Удаление Xbox Game Bar' {
            Get-AppxPackage -AllUsers -Name 'Microsoft.XboxGamingOverlay' -ErrorAction SilentlyContinue | Remove-AppxPackage -AllUsers -ErrorAction SilentlyContinue
            Get-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq 'Microsoft.XboxGamingOverlay' } |
                Remove-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue | Out-Null
        }
    }
    Status = {
        if (Test-KzAppxInstalled 'Microsoft.XboxGamingOverlay') { New-KzStatus 'Default' 'установлен' } else { New-KzStatus 'Applied' 'удалён' }
    }
}

Add-KzTweak @{
    Id = 'game.hags'; Section = 'game'; Impact = 'Среднее'; Reboot = $true
    Title = 'Аппаратное планирование GPU (HAGS)'
    Description = 'Без HAGS команды рендера из программной очереди драйвера отправляет системный поток dxgkrnl, и при всплесках ISR/DPC на его ядре кадр дольше ждёт в очереди — FPS не меняется, но изображение сильнее отстаёт от игрового мира. С HAGS отправкой занимается выделенный процессор на видеокарте: нагрузка на CPU падает, а отправка устойчива к прерываниям. Автор LLC рекомендует включать. Нужна видеокарта GTX 10xx / RX 5000 и новее.'
    Choices = @(
        @{ Key = 'on'; Label = 'Включить HAGS'; Short = 'вкл'; Recommended = $true
            Registry = @(KReg 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers' 'HwSchMode' 2) }
        @{ Key = 'off'; Label = 'Выключить HAGS'; Short = 'выкл'
            Registry = @(KReg 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers' 'HwSchMode' 1) }
    )
    Status = {
        $v = Get-KzRegValue 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers' 'HwSchMode'
        if (-not $v.Exists) { New-KzStatus 'Default' 'по умолчанию' }
        elseif ([int]$v.Value -eq 2) { New-KzStatus 'Applied' 'вкл' 'on' }
        else { New-KzStatus 'Applied' 'выкл' 'off' }
    }
    RevertDefault = { Remove-KzReg 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers' 'HwSchMode' }
}

$prio = 'HKLM:\SYSTEM\CurrentControlSet\Control\PriorityControl'
Add-KzTweak @{
    Id = 'game.win32prio'; Section = 'game'; Impact = 'Низкое'
    Title = 'Кванты планировщика (Win32PrioritySeparation)'
    Description = 'Определяет длину квантов потоков. С 24H2 Microsoft обновила размеры квантов, и в переменном режиме фоновый поток с тем же приоритетом может вытеснить поток игры до завершения его работы — это переключение контекста задерживает конвейер кадров. 0x18 форсирует фиксированный длинный квант (рекомендация автора LLC). В Windows это значение совпадает с пресетом «Службы, работающие в фоновом режиме» — так и задумано. Действует сразу.'
    Choices = @(
        @{ Key = '18'; Label = '0x18 — фиксированный длинный квант'; Short = '0x18'; Recommended = $true
            Registry = @(KReg $prio 'Win32PrioritySeparation' 0x18) }
        @{ Key = '26'; Label = '0x26 — короткий переменный квант, буст активного окна («Программы»)'; Short = '0x26'
            Registry = @(KReg $prio 'Win32PrioritySeparation' 0x26) }
        @{ Key = 'default'; Label = '2 — значение Windows по умолчанию'; Short = '2 (по умолч.)'
            Registry = @(KReg $prio 'Win32PrioritySeparation' 2) }
    )
    DefaultChoice = 'default'
}

Add-KzTweak @{
    Id = 'game.timer'; Section = 'game'; Impact = 'Низкое'; Reboot = $true
    Title = 'Прерывания системного таймера на ядре 0 (SerializeTimerExpiration)'
    Description = 'Прерывание таймера, обновляющее системное время, будет генерироваться только на ядре 0. На остальных ядрах таймерные прерывания для расчёта квантов останутся, но станут намного реже — меньше DPC (SymCrypt), переключений контекста и нагрузки на ядра, где работает игра. Рекомендация автора LLC. Программы вроде TimerResolution/ISLC с 0,5 мс не нужны: игры сами ставят 1 мс, а 0,5 мс лишь добавляет DPC.'
    Registry = @(KReg 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\kernel' 'SerializeTimerExpiration' 1)
}

function Invoke-KzMmcssMode([string]$Mode) {
    $svc = 'HKLM:\SYSTEM\CurrentControlSet\Services\MMCSS'
    $sp = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile'
    if ($Mode -eq 'off') {
        Set-KzReg $svc 'Start' 4
    } else {
        Set-KzReg $svc 'Start' 2
        Set-KzReg $sp 'SystemResponsiveness' 10
        Set-KzReg $sp 'NetworkThrottlingIndex' 0xFFFFFFFF
    }
}

Add-KzTweak @{
    Id = 'game.mmcss'; Section = 'game'; Impact = 'Среднее'; Reboot = $true
    Title = 'MMCSS — по типу драйвера сетевой карты'
    Description = 'MMCSS помогает аудиопотокам работать стабильно под нагрузкой, а при драйвере сетевой карты на NDIS переносит обработку сети с уровня DPC на уровень потоков. Рекомендация автора LLC: драйвер NetAdapterCx — MMCSS выключить; драйвер NDIS — оставить включённой с оптимизированными параметрами (SystemResponsiveness 10, без троттлинга сети). Если после выключения появились заикания звука — включите MMCSS обратно.'
    Note = { $r = Get-KzMmcssRecommendation; "Определено на этом ПК: $($r.Reason)." }
    Choices = @(
        @{ Key = 'auto'; Label = 'Автоматически по типу драйвера сети'; Short = 'авто'; Recommended = $true
            Apply = { $r = Get-KzMmcssRecommendation; Set-KzData 'AutoChoice' $r.Choice; Invoke-KzMmcssMode $r.Choice } }
        @{ Key = 'off'; Label = 'Выключить MMCSS'; Short = 'выкл'; Apply = { Invoke-KzMmcssMode 'off' } }
        @{ Key = 'on'; Label = 'Включить MMCSS с оптимизированными параметрами'; Short = 'вкл'; Apply = { Invoke-KzMmcssMode 'on' } }
    )
    Status = {
        $start = [int](Get-KzRegData 'HKLM:\SYSTEM\CurrentControlSet\Services\MMCSS' 'Start' 2)
        $rec = Get-KzRecord 'game.mmcss'
        $state = if ($rec) { 'Applied' } else { 'Default' }
        if ($start -eq 4) { New-KzStatus $state 'выкл' 'off' } else { New-KzStatus $state 'вкл' 'on' }
    }
    RevertDefault = {
        Set-KzReg 'HKLM:\SYSTEM\CurrentControlSet\Services\MMCSS' 'Start' 2
        Set-KzReg 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile' 'SystemResponsiveness' 20
        Set-KzReg 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile' 'NetworkThrottlingIndex' 10
    }
}

Add-KzTweak @{
    Id = 'game.mouse'; Section = 'game'; Impact = 'Низкое'
    Title = 'Мышь: отключить «Повышенную точность» (акселерацию)'
    Description = 'Отключает акселерацию указателя Windows и ставит скорость 6/11 (1:1). Действует сразу. CS2 читает мышь напрямую (raw input), поэтому в игре чувствительность Windows не важна — но в меню, на рабочем столе и в играх без raw input движение становится линейным.'
    Registry = @(
        KReg 'HKCU:\Control Panel\Mouse' 'MouseSpeed' '0' 'String' -Default '1'
        KReg 'HKCU:\Control Panel\Mouse' 'MouseThreshold1' '0' 'String' -Default '6'
        KReg 'HKCU:\Control Panel\Mouse' 'MouseThreshold2' '0' 'String' -Default '10'
        KReg 'HKCU:\Control Panel\Mouse' 'MouseSensitivity' '10' 'String' -Default '10'
    )
    Apply = { param($Choice) Update-KzMouseLive }
    Revert = { param($Data) Update-KzMouseLive }
    RevertDefault = { Update-KzMouseLive }
}

$script:KzGpuPrefKey = 'HKCU:\Software\Microsoft\DirectX\UserGpuPreferences'
Add-KzTweak @{
    Id = 'game.cs2.gpu'; Section = 'game'; Impact = 'Высокое'; Requires = @('CS2')
    Title = 'CS2: всегда запускать на дискретной видеокарте'
    Description = 'Задаёт для cs2.exe предпочтение «Высокая производительность» в настройках графики Windows. Критично для ноутбуков с двумя видеокартами: без этого игра может запуститься на встроенной графике. На ПК с одной видеокартой ничего не меняет.'
    Note = { "Путь к игре: $($script:KzSys.Cs2Path)" }
    Apply = { param($Choice) Set-KzReg $script:KzGpuPrefKey $script:KzSys.Cs2Path 'GpuPreference=2;' 'String' }
    RevertDefault = { Remove-KzReg $script:KzGpuPrefKey $script:KzSys.Cs2Path }
    Status = {
        if ((Get-KzRegData $script:KzGpuPrefKey $script:KzSys.Cs2Path '') -eq 'GpuPreference=2;') { New-KzStatus 'Applied' 'дискретная' }
        else { New-KzStatus 'Default' 'по умолчанию' }
    }
}

$script:KzIfeoCs2 = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\cs2.exe'
Add-KzTweak @{
    Id = 'game.cs2.priority'; Section = 'game'; Impact = 'Низкое'
    Title = 'CS2: высокий приоритет процесса'
    Description = 'Windows будет запускать cs2.exe сразу с классом приоритета «Высокий» (через Image File Execution Options, без сторонних программ в фоне). Приоритет играет роль только когда свободных ядер нет: тогда поток игры вытесняет фоновые потоки, а не ждёт в очереди. Process Lasso для этого не нужен.'
    Registry = @(KReg "$script:KzIfeoCs2\PerfOptions" 'CpuPriorityClass' 3)
    RevertDefault = { Remove-KzRegKeyIfEmpty $script:KzIfeoCs2 }
}

# Фоновые «помощники» лаунчеров и Windows: веб-интерфейсы на Chromium, которые живут весь сеанс.
# Discord сюда не входит: при загрузке процессора на 100 % у него начнёт хрипеть голос.
$script:KzIfeoRoot = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options'
$script:KzBgExes = @('steamwebhelper.exe', 'msedgewebview2.exe', 'EpicWebHelper.exe', 'OneDrive.exe', 'PhoneExperienceHost.exe', 'Widgets.exe')
Add-KzTweak @{
    Id = 'game.bgprio'; Section = 'game'; Impact = 'Низкое'
    Title = 'Пониженный приоритет фоновых веб-помощников'
    Description = 'Обратная сторона высокого приоритета cs2.exe: веб-интерфейсы Steam (steamwebhelper), WebView2 (виджеты, Teams, «Связь с телефоном»), Epic и OneDrive запускаются с приоритетом «Ниже среднего» (через Image File Execution Options, без программ в фоне). Пока процессор не загружен полностью, ничего не меняется; когда загружен — эти процессы ждут, а не отнимают время у игры. Discord не трогается, чтобы не хрипел голос.'
    Registry = @($script:KzBgExes | ForEach-Object { KReg "$script:KzIfeoRoot\$_\PerfOptions" 'CpuPriorityClass' 5 })
    RevertDefault = { foreach ($e in $script:KzBgExes) { Remove-KzRegKeyIfEmpty "$script:KzIfeoRoot\$e" } }
}

# Fault Tolerant Heap: после нескольких падений программы Windows навсегда подключает ей прослойку кучи
$script:KzFth = 'HKLM:\SOFTWARE\Microsoft\FTH'
function Get-KzFthPrograms { @(Get-KzValueNames "$script:KzFth\State" | Where-Object { $_ }) }
Add-KzTweak @{
    Id = 'game.fth'; Section = 'game'; Impact = 'Низкое'
    Title = 'Fault Tolerant Heap: выключить и очистить список'
    Description = 'Если программа несколько раз подряд падала, Windows молча и навсегда включает ей «отказоустойчивую кучу» (FTH) — прослойку, которая перехватывает каждое выделение памяти и замедляет его. Чаще всего это случается с играми после вылетов, в том числе с CS2. Твик выключает FTH и очищает список программ, к которым он уже применён. Цена: программа, которая действительно портит память, будет падать сразу, а не работать медленнее.'
    Note = {
        $p = @(Get-KzFthPrograms)
        if ($p.Count -eq 0) { 'Сейчас FTH не применён ни к одной программе.' }
        else { "FTH сейчас применён к программам ($($p.Count)): " + ((@($p | ForEach-Object { Split-Path $_ -Leaf }) | Select-Object -First 6) -join ', ') + '.' }
    }
    Registry = @(KReg $script:KzFth 'Enabled' 0 -Default 1)
    Apply = {
        param($Choice)
        foreach ($n in (Get-KzFthPrograms)) { Remove-KzReg "$script:KzFth\State" $n }
    }
}

# ---------------------------------------------------------------------
#  CS2: видео-настройки (userdata\<SteamID>\730\local\cfg\cs2_video.txt)
#  Игра перезаписывает файл при выходе, поэтому он меняется только при закрытой CS2.
# ---------------------------------------------------------------------
# Режим экрана задаёт пара fullscreen + coop_fullscreen; nowindowborder в полном экране сама CS2 ставит в 1 — не трогаем.
$script:KzCs2Video = [ordered]@{
    'setting.fullscreen'      = '1'   # полный экран — без него FSE не работает
    'setting.coop_fullscreen' = '0'   # не «полноэкранный в окне»
    'setting.mat_vsync'       = '0'
    'setting.r_low_latency'   = '1'   # NVIDIA Reflex / AMD Anti-Lag 2
}
$script:KzAbsent = '<absent>'

function Get-KzCs2VideoDocs {
    $list = @()
    foreach ($u in (Get-KzSteamUserDirs)) {
        $doc = Read-KzVdfFile (Join-Path $u.FullName '730\local\cfg\cs2_video.txt')
        if (-not $doc) { continue }
        $root = $null
        foreach ($n in $doc.Nodes) { if ($null -ne $n.Children) { $root = $n.Key; break } }
        if ($root) { $list += [pscustomobject]@{ Doc = $doc; Root = $root } }
    }
    return $list
}

function Save-KzCs2VideoDoc($Item) {
    $path = $Item.Doc.Path
    [void](Backup-KzFile $path)
    $text = Get-KzVdfText $Item.Doc
    Invoke-KzAction "CS2: $path" { [System.IO.File]::WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding($false))) }
}

function Assert-KzCs2Closed {
    if ($script:KzMode -ne 'Test' -and (Get-Process cs2 -ErrorAction SilentlyContinue)) {
        throw 'CS2 запущена — закройте игру: при выходе она перезапишет файлы настроек.'
    }
}

Add-KzTweak @{
    Id = 'game.cs2.video'; Section = 'game'; Impact = 'Среднее'; Requires = @('CS2')
    Title = 'CS2: полный экран, Reflex, без V-Sync (cs2_video.txt)'
    Description = 'Твик FSE работает, только если сама CS2 запущена в режиме «Полный экран», а у многих стоит «Полноэкранный в окне» — тогда кадры снова идут через DWM. Пункт точечно меняет видео-настройки во всех профилях Steam: полный экран, NVIDIA Reflex / AMD Anti-Lag 2 включён, вертикальная синхронизация выключена. Разрешение, графика и остальные настройки не трогаются. CS2 должна быть закрыта (при выходе она перезаписывает файл). Копия файла сохраняется в ProgramData\KazumaOptimizer\Backup.'
    Note = {
        $n = @(Get-KzCs2VideoDocs).Count
        if ($n -eq 0) { 'Файл cs2_video.txt не найден — запустите CS2 хотя бы один раз.' } else { "Найдено профилей с настройками CS2: $n." }
    }
    Apply = {
        param($Choice)
        Assert-KzCs2Closed
        $saved = @{}
        foreach ($v in (Get-KzCs2VideoDocs)) {
            $was = @{}
            $changed = $false
            foreach ($k in $script:KzCs2Video.Keys) {
                $cur = Get-KzVdfValue $v.Doc.Nodes @($v.Root, $k)
                $was[$k] = if ($null -eq $cur) { $script:KzAbsent } else { $cur }
                if (Set-KzVdfValue $v.Doc.Nodes @($v.Root, $k) $script:KzCs2Video[$k]) { $changed = $true }
            }
            $saved[$v.Doc.Path] = $was
            if ($changed) { Save-KzCs2VideoDoc $v }
        }
        Set-KzData 'Old' $saved
    }
    Revert = {
        param($Data)
        Assert-KzCs2Closed
        if (-not $Data -or -not $Data.Old) { return }
        foreach ($v in (Get-KzCs2VideoDocs)) {
            $was = $Data.Old[$v.Doc.Path]
            if (-not $was) { continue }
            $changed = $false
            foreach ($k in @($was.Keys)) {
                if ($was[$k] -eq $script:KzAbsent) { if (Remove-KzVdfValue $v.Doc.Nodes @($v.Root, $k)) { $changed = $true } }
                elseif (Set-KzVdfValue $v.Doc.Nodes @($v.Root, $k) ([string]$was[$k])) { $changed = $true }
            }
            if ($changed) { Save-KzCs2VideoDoc $v }
        }
    }
    Status = {
        $docs = @(Get-KzCs2VideoDocs)
        if ($docs.Count -eq 0) { return (New-KzStatus 'NA' 'нет cs2_video.txt') }
        $ok = 0; $total = 0
        foreach ($v in $docs) {
            foreach ($k in $script:KzCs2Video.Keys) { $total++; if ((Get-KzVdfValue $v.Doc.Nodes @($v.Root, $k)) -eq $script:KzCs2Video[$k]) { $ok++ } }
        }
        if ($ok -eq $total) { New-KzStatus 'Applied' 'полный экран' }
        elseif ([string](Get-KzVdfValue $docs[0].Doc.Nodes @($docs[0].Root, 'setting.fullscreen')) -ne '1') { New-KzStatus 'Default' 'не полный экран' }
        else { New-KzStatus 'Partial' "частично ($ok/$total)" }
    }
}

# ---------------------------------------------------------------------
#  CS2: облегчённый интерфейс (userdata\<SteamID>\730\local\cfg\cs2_machine_convars.vcfg)
#  Здесь игра сама хранит архивируемые переменные. Файл правится точечно, а не через autoexec.cfg:
#  autoexec при каждом запуске затирал бы то, что пользователь поменял в меню игры.
#  Set: clean — оба варианта, max — только «Максимум». Default — значение самой игры (версия 1.42.0.1).
# ---------------------------------------------------------------------
$script:KzCs2Convars = @(
    @{ Name = 'cl_hud_radar_blur_background'; Value = 'false'; Default = 'true'; Set = 'clean' }                    # world-blur под радаром
    @{ Name = 'cl_allow_animated_avatars'; Value = 'false'; Default = 'true'; Set = 'clean' }
    @{ Name = 'r_drawtracers_firstperson'; Value = 'false'; Default = 'true'; Set = 'clean' }                       # трассы только своих пуль
    @{ Name = 'cl_show_clan_in_death_notice'; Value = 'false'; Default = 'true'; Set = 'clean' }
    @{ Name = 'r_show_build_info'; Value = 'false'; Default = 'true'; Set = 'clean' }                               # строка с версией игры
    @{ Name = 'cl_teamcounter_playercount_instead_of_avatars'; Value = 'true'; Default = 'false'; Set = 'max' }
    @{ Name = 'cl_hide_avatar_images'; Value = '1'; Default = '0'; Set = 'max' }                                    # 0 — все, 1 — никакие, 2 — только друзья
    @{ Name = 'cl_disable_round_end_report'; Value = 'true'; Default = 'false'; Set = 'max' }
    @{ Name = 'cl_itemimages_dynamically_generated'; Value = '0'; Default = '2'; Set = 'max' }                      # 2 — рендер в текстуру, 0 — с диска
    @{ Name = 'cl_ragdoll_limit'; Value = '4'; Default = '20'; Set = 'max' }
    @{ Name = 'cl_hud_radar_background_alpha'; Value = '1'; Default = '0.627'; Set = 'max' }                       # 1 — фон радара непрозрачный
    @{ Name = 'cl_hud_radar_map_additive'; Value = 'false'; Default = 'true'; Set = 'max' }                         # карта радара не накладывается на фон
    @{ Name = 'cl_obs_interp_enable'; Value = 'false'; Default = 'true'; Set = 'max' }                              # плавный перелёт камеры между игроками
    @{ Name = 'cl_deathcampanel_position_dynamic'; Value = '0'; Default = '1'; Set = 'max' }                        # движение панели убийцы
    @{ Name = 'eom_local_player_defeat_anim_enabled'; Value = 'false'; Default = 'true'; Set = 'max' }
)

function Get-KzCs2ConvarSet([string]$Choice) {
    if (-not $Choice) { return @() }
    return @($script:KzCs2Convars | Where-Object { $Choice -eq 'max' -or $_.Set -eq 'clean' })
}

function Get-KzCs2ConvarDocs {
    $list = @()
    foreach ($u in (Get-KzSteamUserDirs)) {
        $doc = Read-KzVdfFile (Join-Path $u.FullName '730\local\cfg\cs2_machine_convars.vcfg')
        if (-not $doc) { continue }
        $node = Find-KzVdfNode $doc.Nodes @('config', 'convars')
        if ($node -and $null -ne $node.Children) { $list += $doc }
    }
    return $list
}

# Путь к значению. Игра дописывает к имени версию настройки («cl_teamid_overhead_mode$2»), если Valve её сбрасывала
function Get-KzCs2ConvarPath($Doc, [string]$Name) {
    $re = '^(?i)' + [regex]::Escape($Name) + '(\$\d+)?$'
    foreach ($n in (Find-KzVdfNode $Doc.Nodes @('config', 'convars')).Children) {
        if ($n.Key -match $re) { return @('config', 'convars', $n.Key) }
    }
    return @('config', 'convars', $Name)
}

# Логические переменные игра пишет как true/false, но принимает и 1/0
function Test-KzCs2ConvarEquals([string]$A, [string]$B) {
    $norm = { param($x) switch ($x) { 'true' { '1' } 'false' { '0' } default { $x } } }
    return ((& $norm $A) -eq (& $norm $B))
}

# Приводит файл к варианту. $Was — исходные значения (имя -> значение): пополняется для того, что меняется,
# а переменные, которых в варианте нет, возвращаются из него. Пустой вариант — полный откат.
function Update-KzCs2ConvarDoc($Doc, [string]$Choice, [hashtable]$Was) {
    $set = @{}
    foreach ($v in (Get-KzCs2ConvarSet $Choice)) { $set[$v.Name] = $v.Value }
    $changed = $false
    foreach ($v in $script:KzCs2Convars) {
        $name = $v.Name
        $path = Get-KzCs2ConvarPath $Doc $name
        $cur = Get-KzVdfValue $Doc.Nodes $path
        if ($set.ContainsKey($name)) {
            if (-not $Was.ContainsKey($name)) { $Was[$name] = if ($null -eq $cur) { $script:KzAbsent } else { $cur } }
            if ($null -eq $cur -or -not (Test-KzCs2ConvarEquals $cur $set[$name])) {
                if (Set-KzVdfValue $Doc.Nodes $path $set[$name]) { $changed = $true }
            }
        } elseif ($Was.ContainsKey($name)) {
            if ($Was[$name] -eq $script:KzAbsent) { if (Remove-KzVdfValue $Doc.Nodes $path) { $changed = $true } }
            elseif (Set-KzVdfValue $Doc.Nodes $path ([string]$Was[$name])) { $changed = $true }
            $Was.Remove($name)
        }
    }
    return $changed
}

function Save-KzCs2ConvarDoc($Doc) {
    $path = $Doc.Path
    [void](Backup-KzFile $path)
    $text = Get-KzVdfText $Doc
    Invoke-KzAction "CS2: $path" { [System.IO.File]::WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding($false))) }
}

function Get-KzCs2ConvarMatch($Docs, [string]$Choice) {
    $ok = 0; $total = 0
    foreach ($d in $Docs) {
        foreach ($v in (Get-KzCs2ConvarSet $Choice)) {
            $total++
            $cur = Get-KzVdfValue $d.Nodes (Get-KzCs2ConvarPath $d $v.Name)
            if ($null -ne $cur -and (Test-KzCs2ConvarEquals $cur $v.Value)) { $ok++ }
        }
    }
    [pscustomobject]@{ Ok = $ok; Total = $total }
}

Add-KzTweak @{
    Id = 'game.cs2.hud'; Section = 'game'; Impact = 'Низкое'; Requires = @('CS2')
    Title = 'CS2: облегчённый интерфейс — без размытия и лишних элементов'
    Description = 'Меняет настройки самой игры во всех профилях Steam — только те, что Valve разрешает менять игроку, поэтому для VAC и Faceit это обычные настройки. «Чистый»: радар без размытия фона (сейчас игра размывает мир под ним), статичные аватары, без трасс ваших пуль, тегов команд в истории убийств и строки с версией игры. «Максимум» убирает ещё аватары (вверху экрана — только число живых игроков, без имён), отчёт об уроне в конце раунда и рендер иконок предметов (обычные картинки вместо ваших наклеек), делает фон радара полностью непрозрачным и выключает плавный перелёт камеры между игроками после смерти, движение панели убийцы и анимацию поражения, а тел на карте остаётся не больше 4 вместо 20. Это про чистый экран, а не про FPS: в замере на Ryzen 5 4600H и RTX 2060 даже полностью отключённый интерфейс не прибавил кадров. Графика, прицел, звук и клавиши не трогаются. Размытие и прозрачность главного меню так не убрать: они зашиты в подписанные файлы игры. CS2 должна быть закрыта. Копия файла сохраняется в ProgramData\KazumaOptimizer\Backup.'
    Note = {
        $n = @(Get-KzCs2ConvarDocs).Count
        if ($n -eq 0) { 'Файл cs2_machine_convars.vcfg не найден — запустите CS2 хотя бы один раз.' } else { "Найдено профилей с настройками CS2: $n." }
    }
    Choices = @(
        @{ Key = 'clean'; Label = 'Чистый — без размытия, анимаций и лишних надписей'; Short = 'чистый'; Recommended = $true }
        @{ Key = 'max'; Label = 'Максимум — ещё без аватаров, прозрачности радара, переходов, рендера иконок и лишних тел'; Short = 'максимум' }
    )
    Apply = {
        param($Choice)
        Assert-KzCs2Closed
        $docs = @(Get-KzCs2ConvarDocs)
        if ($docs.Count -eq 0) { throw 'Файл cs2_machine_convars.vcfg не найден — запустите CS2 хотя бы один раз.' }
        Set-KzData 'Old' @{}
        $old = $script:KzContext.Data.Old
        foreach ($d in $docs) {
            if (-not $old.ContainsKey($d.Path)) { $old[$d.Path] = @{} }
            if (Update-KzCs2ConvarDoc $d $Choice $old[$d.Path]) { Save-KzCs2ConvarDoc $d }
        }
    }
    Revert = {
        param($Data)
        Assert-KzCs2Closed
        if (-not $Data -or -not $Data.Old) { return }
        foreach ($d in (Get-KzCs2ConvarDocs)) {
            $was = $Data.Old[$d.Path]
            if ($was -and (Update-KzCs2ConvarDoc $d '' $was)) { Save-KzCs2ConvarDoc $d }
        }
    }
    RevertDefault = {
        Assert-KzCs2Closed
        foreach ($d in (Get-KzCs2ConvarDocs)) {
            $was = @{}
            foreach ($v in $script:KzCs2Convars) { $was[$v.Name] = $v.Default }
            if (Update-KzCs2ConvarDoc $d '' $was) { Save-KzCs2ConvarDoc $d }
        }
    }
    Status = {
        $docs = @(Get-KzCs2ConvarDocs)
        if ($docs.Count -eq 0) { return (New-KzStatus 'NA' 'нет настроек CS2') }
        $max = Get-KzCs2ConvarMatch $docs 'max'
        if ($max.Ok -eq $max.Total) { return (New-KzStatus 'Applied' 'максимум' 'max') }
        $clean = Get-KzCs2ConvarMatch $docs 'clean'
        if ($clean.Ok -eq $clean.Total) { return (New-KzStatus 'Applied' 'чистый' 'clean') }
        if ($max.Ok -eq 0) { return (New-KzStatus 'Default' 'по умолчанию') }
        New-KzStatus 'Partial' "частично ($($clean.Ok)/$($clean.Total))"
    }
}

$script:KzNpiPath = { Join-Path (Get-KzProgramsDir) 'NvidiaProfileInspector\nvidiaProfileInspector.exe' }
function Restore-KzNvidiaDrs($Record) {
    $files = @($Record.Files | Where-Object { $_ -and $_.Path -like '*nvdrsdb*' })
    if ($files.Count -eq 0) { throw 'Резервной копии профилей драйвера нет — сбросьте профиль кнопкой «Restore» в NVIDIA Profile Inspector.' }
    Invoke-KzAction 'Восстановление базы профилей NVIDIA (nvdrsdb*.bin)' {
        $svc = 'NVDisplay.ContainerLocalSystem'
        Stop-Service -Name $svc -Force -ErrorAction SilentlyContinue
        foreach ($f in $files) { Copy-Item -LiteralPath $f.Backup -Destination $f.Path -Force }
        Start-Service -Name $svc -ErrorAction SilentlyContinue
    }
}

Add-KzTweak @{
    Id = 'game.nvidia'; Section = 'game'; Kind = 'Tool'; Impact = 'Высокое'; Requires = @('NVIDIA')
    Title = 'Профиль драйвера NVIDIA (LLC)'
    Description = 'Импортирует проверенный профиль автора LLC через NVIDIA Profile Inspector: режим низкой задержки «Ультра» (1 заранее подготовленный кадр, FRL Low Latency выключен), «Предпочтителен режим максимальной производительности», фильтрация текстур — «Высокая производительность», Threaded optimization вкл, V-Sync выкл, G-SYNC/VRR глобально выкл, rBAR принудительно, кэш шейдеров без ограничения, Ansel и FXAA выкл. Перед импортом сохраняется копия базы профилей драйвера — её можно вернуть.'
    Note = {
        if (Test-Path -LiteralPath (& $script:KzNpiPath)) { 'NVIDIA Profile Inspector найден.' }
        else { 'NVIDIA Profile Inspector не скачан: «Приложения и службы» → «Скачивание приложений» → NVIDIA Profile Inspector.' }
    }
    Choices = @(
        @{ Key = 'apply'; Label = 'Импортировать профиль LLC'; Short = 'LLC'; Recommended = $true
            Apply = {
                $npi = & $script:KzNpiPath
                if (-not (Test-Path -LiteralPath $npi)) { throw 'NVIDIA Profile Inspector не найден. Скачайте его в разделе «Приложения и службы» → «Скачивание приложений».' }
                $drs = Join-Path $env:ProgramData 'NVIDIA Corporation\Drs'
                foreach ($f in @('nvdrsdb0.bin', 'nvdrsdb1.bin')) {
                    $p = Join-Path $drs $f
                    if (Test-Path -LiteralPath $p) { try { [void](Backup-KzFile $p) } catch { Write-Host "  Копия $f не создана: $($_.Exception.Message)" -ForegroundColor DarkYellow } }
                }
                $code = Invoke-KzScript 'nvidia_profile.ps1' @('-NpiPath', $npi)
                if ($code -ne 0) { throw "NVIDIA Profile Inspector завершился с кодом $code" }
            }
        }
        @{ Key = 'restore'; Label = 'Вернуть базу профилей драйвера из резервной копии'; Short = 'восстановлено'
            Apply = { Restore-KzNvidiaDrs $script:KzContext } }
    )
    Revert = { param($Data) Restore-KzNvidiaDrs (Get-KzRecord 'game.nvidia') }
    Status = {
        $rec = Get-KzRecord 'game.nvidia'
        if ($rec -and $rec.Choice -eq 'apply') { New-KzStatus 'Applied' 'профиль LLC' 'apply' } else { New-KzStatus 'Default' 'не применялся' }
    }
}

# Разделы драйвера видеокарт NVIDIA в классе видеоадаптеров
function Get-KzNvidiaClassKeys {
    @(Get-KzSubKeyNames $script:KzGpuClass | Where-Object { $_ -match '^\d{4}$' } | ForEach-Object { "$script:KzGpuClass\$_" } |
        Where-Object { [string](Get-KzRegData $_ 'MatchingDeviceId' '') -match '(?i)VEN_10DE' })
}

Add-KzTweak @{
    Id = 'game.nvidia.pstate'; Section = 'game'; Impact = 'Низкое'; Requires = @('NVIDIA'); Reboot = $true
    Title = 'NVIDIA: всегда максимальные частоты (P0) — экстрим'
    Description = 'Запрещает драйверу снижать частоты видеокарты (DisableDynamicPstate): она всё время работает в состоянии P0, даже на рабочем столе. В CS2 на сотнях FPS видеокарта загружена слабо и сбрасывает частоты, а затем тратит время на их подъём — с этим твиком время кадра на GPU стабильнее. Цена: +20–40 Вт и несколько градусов в простое, вентиляторы громче. Профиль NVIDIA («максимальная производительность») уже держит частоты в игре, этот пункт — для тех, кому мало. На ноутбуке не рекомендуется.'
    Note = {
        $n = @(Get-KzNvidiaClassKeys).Count
        $s = "Видеокарт NVIDIA в системе: $n."
        if ($script:KzSys.IsLaptop) { $s += ' Это ноутбук: дискретная видеокарта перестанет засыпать и разрядит батарею.' }
        $s
    }
    Apply = {
        param($Choice)
        $keys = @(Get-KzNvidiaClassKeys)
        if ($keys.Count -eq 0) { throw 'Раздел драйвера NVIDIA не найден.' }
        foreach ($k in $keys) { Set-KzReg $k 'DisableDynamicPstate' 1 }
    }
    Status = {
        $keys = @(Get-KzNvidiaClassKeys)
        if ($keys.Count -eq 0) { return (New-KzStatus 'NA' 'драйвер не найден') }
        $on = @($keys | Where-Object { [int](Get-KzRegData $_ 'DisableDynamicPstate' 0) -eq 1 }).Count
        if ($on -eq $keys.Count) { New-KzStatus 'Applied' 'всегда P0' }
        elseif ($on -eq 0) { New-KzStatus 'Default' 'по умолчанию' }
        else { New-KzStatus 'Partial' "частично ($on/$($keys.Count))" }
    }
    RevertDefault = { foreach ($k in (Get-KzNvidiaClassKeys)) { Remove-KzReg $k 'DisableDynamicPstate' } }
}

Add-KzTweak @{
    Id = 'game.steam'; Section = 'game'; Impact = 'Низкое'; Requires = @('Steam')
    Title = 'Steam: без оверлея, Remote Play и уведомлений в игре'
    Description = 'Во всех профилях Steam выключает внутриигровой оверлей и звуки/уведомления скриншотов, Remote Play и всплывающие уведомления во время игры; в клиенте — GPU-ускорение и плавную прокрутку веб-страниц Steam. Меняются только эти ключи: параметры запуска, библиотека и облако не трогаются. Steam будет закрыт перед изменением (иначе он перезапишет настройки при выходе). Копии файлов сохраняются в ProgramData\KazumaOptimizer\Backup.'
    Registry = @(
        KReg 'HKCU:\Software\Valve\Steam' 'GPUAccelWebViewsV3' 0
        KReg 'HKCU:\Software\Valve\Steam' 'GPUAccelWebViewsV2' 0
        KReg 'HKCU:\Software\Valve\Steam' 'GPUAccelWebViews' 0
        KReg 'HKCU:\Software\Valve\Steam' 'SmoothScrollWebViews' 0
        KReg 'HKCU:\Software\Valve\Steam' 'H264HWAccel' 0
    )
    Apply = { param($Choice) Stop-KzSteam; Update-KzSteamUserConfigs $true }
    Revert = { param($Data) Stop-KzSteam; Update-KzSteamUserConfigs $false }
    RevertDefault = { Stop-KzSteam; Update-KzSteamUserConfigs $false }
    Status = {
        $files = Test-KzSteamUserConfigs
        $regOk = Test-KzEntries (Get-KzTweak 'game.steam').Registry
        if ($regOk -and $files -ne $false) { New-KzStatus 'Applied' 'применено' }
        elseif ($regOk -or $files) { New-KzStatus 'Partial' 'частично' }
        else { New-KzStatus 'Default' 'по умолчанию' }
    }
}

# ---------------------------------------------------------------------
#  Игровой сеанс CS2: то, что нельзя держать включённым постоянно, — только на время матча.
#  Что изменено, записывается во флаг GameSession (state.json) ДО изменений, а команды возврата —
#  в RunOnce: если окно закрыть посреди игры, настройки вернутся при следующем входе в Windows
#  или при следующем запуске оптимизатора.
# ---------------------------------------------------------------------
$script:KzSessionServices = @('WSearch', 'Spooler', 'SysMain', 'DoSvc', 'BITS', 'wuauserv', 'UsoSvc', 'DiagTrack', 'TrkWks', 'WerSvc', 'PcaSvc', 'DPS', 'MapsBroker')
$script:KzSessionRunOnce = 'KazumaGameSessionRestore'

function Get-KzActiveWifiName {
    if ($script:KzMode -eq 'Test') { return 'Wi-Fi Test' }
    try {
        $a = @(Get-NetAdapter -Physical -ErrorAction Stop | Where-Object { $_.Status -eq 'Up' -and ([string]$_.PhysicalMediaType -match '802\.11' -or [int]$_.NdisPhysicalMedium -eq 9) })
        if ($a.Count -gt 0) { return [string]$a[0].Name }
    } catch { }
    return $null
}

# Текущее значение «Отключение простоя процессора» (IDLEDISABLE) от сети в активной схеме
function Get-KzIdleDisableValue {
    $r = Invoke-KzExternal 'powercfg.exe' @('/qh', 'scheme_current', 'sub_processor', 'IDLEDISABLE') -ReadOnly
    $m = [regex]::Matches([string]$r.Output, '0x([0-9a-fA-F]{8})')
    if ($m.Count -ge 2) { return [Convert]::ToInt32($m[$m.Count - 2].Groups[1].Value, 16) }
    return 0
}

function Set-KzIdleDisable([int]$Value) {
    [void](Invoke-KzExternal 'powercfg.exe' @('/setacvalueindex', 'scheme_current', 'sub_processor', 'IDLEDISABLE', "$Value"))
    [void](Invoke-KzExternal 'powercfg.exe' @('/setactive', 'scheme_current'))
}

function Get-KzSessionRestoreCommand($S) {
    $cmds = @()
    if ($null -ne $S.IdleOld) { $cmds += "powercfg /setacvalueindex scheme_current sub_processor IDLEDISABLE $($S.IdleOld)"; $cmds += 'powercfg /setactive scheme_current' }
    if ($S.Wifi) { $cmds += "netsh wlan set autoconfig enabled=yes interface=`"$($S.Wifi)`"" }
    if ($cmds.Count -eq 0) { return $null }
    return 'cmd.exe /c "' + ($cmds -join ' & ') + '"'
}

function Restore-KzGameSession {
    $s = Get-KzFlag 'GameSession'
    if (-not $s) { return $false }
    if ($null -ne $s.IdleOld) { Set-KzIdleDisable ([int]$s.IdleOld) }
    if ($s.Wifi) { [void](Invoke-KzExternal 'netsh.exe' @('wlan', 'set', 'autoconfig', 'enabled=yes', "interface=$($s.Wifi)")) }
    $svcs = @($s.Services | Where-Object { $_ })
    if ($svcs.Count -gt 0) {
        Invoke-KzAction 'Игровой сеанс: запуск фоновых служб' { foreach ($n in $svcs) { Start-Service -Name $n -ErrorAction SilentlyContinue } }
    }
    Remove-KzReg $script:KzRunOnce $script:KzSessionRunOnce
    Set-KzFlag 'GameSession' $null
    Write-KzLog 'Игровой сеанс: настройки возвращены' 'OK'
    return $true
}

function Start-KzGameSession([bool]$Wifi, [bool]$Idle) {
    if (Get-KzFlag 'GameSession') { Write-Host '  Предыдущий сеанс не был завершён — сначала возвращаю его настройки.' -ForegroundColor DarkYellow; [void](Restore-KzGameSession) }
    $running = @()
    if ($script:KzMode -eq 'Test') { $running = @($script:KzSessionServices | Select-Object -First 2) }
    else {
        foreach ($n in $script:KzSessionServices) {
            $svc = Get-Service -Name $n -ErrorAction SilentlyContinue
            if ($svc -and $svc.Status -eq 'Running') { $running += $n }
        }
    }
    $s = @{ Started = (Get-Date).ToString('s'); Services = $running; Wifi = $null; IdleOld = $null }
    if ($Wifi) { $s.Wifi = Get-KzActiveWifiName }
    if ($Idle) { $s.IdleOld = Get-KzIdleDisableValue }
    # Сначала запоминаем, потом меняем: при любом сбое Restore-KzGameSession вернёт всё
    Set-KzFlag 'GameSession' $s
    $restore = Get-KzSessionRestoreCommand $s
    if ($restore) { Set-KzReg $script:KzRunOnce $script:KzSessionRunOnce $restore 'String' }

    if ($running.Count -gt 0) {
        Write-Host "  Пауза фоновых служб: $($running -join ', ')" -ForegroundColor DarkGray
        Invoke-KzAction 'Игровой сеанс: остановка фоновых служб' { foreach ($n in $running) { Stop-Service -Name $n -Force -ErrorAction SilentlyContinue } }
    }
    if ($s.Wifi) {
        Write-Host "  Wi-Fi «$($s.Wifi)»: фоновое сканирование выключено" -ForegroundColor DarkGray
        [void](Invoke-KzExternal 'netsh.exe' @('wlan', 'set', 'autoconfig', 'enabled=no', "interface=$($s.Wifi)"))
    } elseif ($Wifi) { Write-Host '  Подключение не по Wi-Fi — шаг с Wi-Fi пропущен' -ForegroundColor DarkGray }
    if ($Idle) {
        Write-Host '  Простой процессора (C-states) выключен' -ForegroundColor DarkGray
        Set-KzIdleDisable 1
    }
}

function Invoke-KzGameSession([bool]$Wifi, [bool]$Idle) {
    if (-not $script:KzSys.Cs2Path -and $script:KzMode -ne 'Test') { throw 'CS2 не найдена в библиотеках Steam.' }
    Start-KzGameSession $Wifi $Idle
    try {
        if ($script:KzMode -eq 'Test') { return }
        $p = Get-Process cs2 -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $p) {
            Write-Host ''
            Write-Host '  Запуск CS2 через Steam...' -ForegroundColor Cyan
            Invoke-KzAction 'Запуск CS2 (steam://rungameid/730)' { Start-Process 'steam://rungameid/730' }
            $deadline = (Get-Date).AddMinutes(3)
            while (-not $p -and (Get-Date) -lt $deadline) {
                Start-Sleep -Seconds 2
                $p = Get-Process cs2 -ErrorAction SilentlyContinue | Select-Object -First 1
            }
        }
        if (-not $p) { Write-Host '  CS2 не запустилась за 3 минуты — сеанс завершается.' -ForegroundColor Yellow; return }
        Write-Host ''
        Write-Host '  Игра запущена. Не закрывайте это окно: после выхода из CS2 всё вернётся само.' -ForegroundColor Green
        while ($p) {
            $p.WaitForExit()
            # Steam может перезапустить игру (обновление, -insecure) — ждём новый процесс
            Start-Sleep -Seconds 5
            $p = Get-Process cs2 -ErrorAction SilentlyContinue | Select-Object -First 1
        }
        Write-Host '  CS2 закрыта.' -ForegroundColor Green
    } finally {
        if ($script:KzMode -ne 'Test') { Write-Host '  Возврат настроек...' -ForegroundColor DarkGray }
        [void](Restore-KzGameSession)
        if ($script:KzMode -ne 'Test') { Write-Host '  Готово: службы, Wi-Fi и простой процессора возвращены.' -ForegroundColor Green }
    }
}

Add-KzTweak @{
    Id = 'tool.session'; Section = 'game'; Kind = 'Tool'; Impact = 'Низкое'; NoRevert = $true
    Title = 'Игровой сеанс CS2: временные настройки на время матча'
    Description = 'Запускает CS2 через Steam и на время игры включает то, что нельзя держать постоянно, а после выхода из игры всё возвращает. Фоновые службы (поиск, печать, обновления, Delivery Optimization, диагностика) ставятся на паузу. По желанию: Wi-Fi перестаёт сканировать эфир (главный источник скачков пинга раз в минуту при игре по Wi-Fi; если связь оборвётся, Windows сама не переподключится до конца игры) и процессор не уходит в простой (C-states) — так советуют экстремальные гайды, автор LLC это не рекомендует из-за +5 °C, но здесь цена платится только во время матча. Окно оптимизатора остаётся открытым и ждёт выхода из игры, процессор при этом не нагружается. Если окно закрыть, настройки вернутся при следующем входе в Windows.'
    Choices = @(
        @{ Key = 'run'; Label = 'Запустить CS2: фоновые службы на паузе'; Recommended = $true; Apply = { Invoke-KzGameSession $false $false } }
        @{ Key = 'wifi'; Label = 'То же + Wi-Fi без фонового сканирования (игра по Wi-Fi)'; Apply = { Invoke-KzGameSession $true $false } }
        @{ Key = 'max'; Label = 'То же + Wi-Fi + процессор без простоя (C-states) — экстрим, не для ноутбуков'; Apply = { Invoke-KzGameSession $true $true } }
        @{ Key = 'restore'; Label = 'Вернуть настройки прерванного сеанса'; Apply = { if (-not (Restore-KzGameSession)) { Write-Host '  Незавершённого сеанса нет — возвращать нечего.' -ForegroundColor Green } } }
    )
    Status = { if (Get-KzFlag 'GameSession') { New-KzStatus 'Partial' 'сеанс не завершён' } else { New-KzStatus 'Info' 'инструмент' } }
}
