# =====================================================================
#  Раздел «Игра и задержки»
# =====================================================================

$gcs = 'HKCU:\System\GameConfigStore'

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
    Description = 'Game Bar и фоновая запись (Game DVR) впустую тратят циклы процессора. Игровой режим, по словам автора LLC, не документирован и работает через приоритизацию потоков и CPU Sets — в большинстве случаев он бесполезен или снижает предсказуемость производительности. Протоколы ms-gamebar перенаправляются на заглушку, чтобы при запуске игр не всплывало окно «Получите приложение».'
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
