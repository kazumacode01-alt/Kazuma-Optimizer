# =====================================================================
#  Раздел «Защита и обновления»
#  Здесь производительность покупается ценой защиты — пункты помечены тегом «Защита».
# =====================================================================

$script:KzRunOnce = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce'

function Enter-KzSafeBoot {
    Set-KzFlag 'ResumeScreen' 'sec.defender'
    # Записи RunOnce с «*» в начале имени выполняются и в Безопасном режиме
    $cmd = 'cmd.exe /c ""' + (Join-Path $script:KzRoot 'Start.bat') + '""'
    Set-KzReg $script:KzRunOnce '*KazumaOptimizer' $cmd 'String'
    $r = Invoke-KzExternal 'bcdedit.exe' @('/set', '{current}', 'safeboot', 'minimal')
    if ($r.ExitCode -ne 0) { throw "bcdedit не смог включить Безопасный режим: $($r.Output)" }
    Write-Host '  Следующая загрузка — в Безопасном режиме (минимальный).' -ForegroundColor Green
    Write-Host '  После входа в систему оптимизатор откроется сам на экране «Защитник Windows».' -ForegroundColor Green
    Write-Host '  Если этого не произошло — запустите Start.bat вручную.' -ForegroundColor DarkGray
    $script:KzRebootNeeded = $true
    $script:KzRebootNow = $true
}

function Exit-KzSafeBoot {
    Set-KzFlag 'ResumeScreen' $null
    Remove-KzReg $script:KzRunOnce '*KazumaOptimizer'
    [void](Invoke-KzExternal 'bcdedit.exe' @('/deletevalue', '{current}', 'safeboot'))
    Write-Host '  Обычная загрузка восстановлена. Перезагрузите компьютер.' -ForegroundColor Green
    $script:KzRebootNeeded = $true
    $script:KzRebootNow = $true
}

function Invoke-KzDefender([string]$Mode) {
    if (-not $script:KzSys.SafeMode) { throw 'Нужен Безопасный режим — сначала выберите «Перезагрузиться в Безопасный режим».' }
    [void](Invoke-KzScript 'Defender.ps1' @($Mode))
    Write-Host ''
    Write-Host '  Готово. Теперь выберите «Выйти из Безопасного режима и перезагрузиться».' -ForegroundColor Yellow
}

Add-KzTweak @{
    Id = 'sec.defender'; Section = 'security'; Kind = 'Tool'; Impact = 'Среднее'; Tags = @('Защита'); NoRevert = $true
    Title = 'Защитник Windows'
    Description = 'Потоки и службы Защитника постоянно тратят циклы процессора (сканирование, облачные проверки, реальное время). Скрипт автора LLC выключает его обратимо — без вырезания из системы, включить можно тем же пунктом. Работает только в Безопасном режиме: оптимизатор сам перезагрузит ПК в Безопасный режим и откроется там на этом экране, а после выполнения вернёт обычную загрузку. Режим отключения выключает и брандмауэр.'
    Choices = @(
        @{ Key = 'safeboot'; Label = 'Перезагрузиться в Безопасный режим'; Requires = @('NotSafeMode'); Recommended = $true; Apply = { Enter-KzSafeBoot } }
        @{ Key = 'disable'; Label = 'Отключить Защитник'; Requires = @('SafeMode'); Recommended = $true; Apply = { Invoke-KzDefender 'DISABLE' } }
        @{ Key = 'enable'; Label = 'Включить Защитник обратно'; Requires = @('SafeMode'); Apply = { Invoke-KzDefender 'ENABLE' } }
        @{ Key = 'normal'; Label = 'Выйти из Безопасного режима и перезагрузиться'; Requires = @('SafeMode'); Apply = { Exit-KzSafeBoot } }
    )
    Status = {
        $d = (Get-KzProtectionInfo).Defender
        if ($d -eq 'выкл') { New-KzStatus 'Applied' 'выключен' } elseif ($d -eq 'нет') { New-KzStatus 'NA' 'не установлен' } else { New-KzStatus 'Default' 'включён' }
    }
}

Add-KzTweak @{
    Id = 'sec.updates'; Section = 'security'; Kind = 'Tool'; Impact = 'Среднее'; Tags = @('Защита'); NoRevert = $true; Reboot = $true
    Title = 'Обновления Windows'
    Description = 'Скрипт автора LLC. Полная блокировка останавливает службы и задачи обновления и защищает их от самовосстановления (WaaSMedic) — Windows не будет скачивать и ставить обновления в фоне и «уничтожать» настройки. ВАЖНО: перед блокировкой установите все обновления, пока «Проверить наличие обновлений» не покажет зелёную галочку. Ручной режим — мягкий вариант: без фоновых загрузок, но проверка обновлений в Параметрах работает.'
    Choices = @(
        @{ Key = 'disable'; Label = 'Полностью заблокировать обновления'; Short = 'заблокированы'; Recommended = $true; Apply = { [void](Invoke-KzScript 'WindowsUpdate.ps1' @('-Action', 'Disable')) } }
        @{ Key = 'enable'; Label = 'Снять полную блокировку'; Short = 'авто'; Apply = { [void](Invoke-KzScript 'WindowsUpdate.ps1' @('-Action', 'Enable')) } }
        @{ Key = 'manual'; Label = 'Ручной режим (без фоновых загрузок)'; Short = 'вручную'; Apply = { [void](Invoke-KzScript 'WindowsUpdate.ps1' @('-Action', 'ManualMode')) } }
        @{ Key = 'auto'; Label = 'Выключить ручной режим'; Short = 'авто'; Apply = { [void](Invoke-KzScript 'WindowsUpdate.ps1' @('-Action', 'AutoMode')) } }
        @{ Key = 'status'; Label = 'Показать подробный статус'; Apply = { [void](Invoke-KzScript 'WindowsUpdate.ps1' @('-Action', 'Status')) } }
    )
    Status = {
        switch (Get-KzUpdatesState) {
            'заблокированы' { New-KzStatus 'Applied' 'заблокированы' 'disable' }
            'вручную' { New-KzStatus 'Applied' 'ручной режим' 'manual' }
            default { New-KzStatus 'Default' 'автоматически' }
        }
    }
}

Add-KzTweak @{
    Id = 'sec.drivers'; Section = 'security'; Kind = 'Tool'; Impact = 'Среднее'; NoRevert = $true
    Title = 'Автоустановка драйверов из Windows Update'
    Description = 'Блокирует скрытую фоновую установку драйверов при подключении к сети: службу установки устройств и её сетевые триггеры, поиск драйверов через Windows Update, доставку через UsoSvc, докачку панелей управления из Store и сервер метаданных устройств. Иначе Windows может молча заменить драйвер видеокарты, поставленный через NVCleanstall. Ручная установка драйверов и работа USB-устройств сохраняются.'
    Choices = @(
        @{ Key = 'disable'; Label = 'Заблокировать автоустановку драйверов'; Short = 'заблокирована'; Recommended = $true; Apply = { [void](Invoke-KzScript 'DriverUpdates.ps1' @('-Action', 'Disable')) } }
        @{ Key = 'enable'; Label = 'Вернуть по умолчанию'; Short = 'разрешена'; Apply = { [void](Invoke-KzScript 'DriverUpdates.ps1' @('-Action', 'Enable')) } }
        @{ Key = 'status'; Label = 'Показать подробный статус'; Apply = { [void](Invoke-KzScript 'DriverUpdates.ps1' @('-Action', 'Status')) } }
    )
    Status = {
        if ([int](Get-KzRegData 'HKLM:\SOFTWARE\WUBlocker' 'DriverUpdatesLocked' 0) -eq 1) { New-KzStatus 'Applied' 'заблокирована' 'disable' }
        else { New-KzStatus 'Default' 'разрешена' }
    }
}

$dg = 'HKLM:\SYSTEM\CurrentControlSet\Control\DeviceGuard'
Add-KzTweak @{
    Id = 'sec.vbs'; Section = 'security'; Impact = 'Высокое'; Tags = @('Защита'); Reboot = $true
    Title = 'VBS и целостность памяти (HVCI)'
    Description = 'HVCI («Целостность памяти») проверяет код ядра через гипервизор и заметно снижает FPS и увеличивает задержки. Оптимальный вариант для Faceit — VBS оставить, HVCI выключить: античит получает нужную ему виртуализацию, а основная потеря производительности уходит. Полное отключение даёт максимум FPS, но Faceit на некоторых аккаунтах может потребовать включить VBS/HVCI — тогда верните первый вариант.'
    Choices = @(
        @{ Key = 'nohvci'; Label = 'VBS вкл, HVCI выкл — оптимально для Faceit'; Short = 'VBS вкл, HVCI выкл'; Recommended = $true
            Registry = @(
                KReg $dg 'EnableVirtualizationBasedSecurity' 1
                KReg "$dg\Scenarios\HypervisorEnforcedCodeIntegrity" 'Enabled' 0
                KReg "$dg\Scenarios\CredentialGuard" 'Enabled' 0
            )
            Apply = { Set-KzBcd 'hypervisorlaunchtype' 'auto' } }
        @{ Key = 'off'; Label = 'Полностью выключить VBS и HVCI — максимум FPS'; Short = 'всё выкл'
            Registry = @(
                KReg $dg 'EnableVirtualizationBasedSecurity' 0
                KReg "$dg\Scenarios\HypervisorEnforcedCodeIntegrity" 'Enabled' 0
                KReg "$dg\Scenarios\CredentialGuard" 'Enabled' 0
            )
            Apply = { Set-KzBcd 'hypervisorlaunchtype' 'off' } }
        @{ Key = 'on'; Label = 'Всё включено (VBS + HVCI) — как в Windows 11'; Short = 'VBS + HVCI'
            Registry = @(
                KReg $dg 'EnableVirtualizationBasedSecurity' 1
                KReg "$dg\Scenarios\HypervisorEnforcedCodeIntegrity" 'Enabled' 1
            )
            Apply = { Set-KzBcd 'hypervisorlaunchtype' 'auto' } }
    )
    DefaultChoice = 'on'
    Note = {
        if ($script:KzMode -eq 'Test') { return '' }
        try {
            $d = Get-CimInstance -ClassName Win32_DeviceGuard -Namespace 'root\Microsoft\Windows\DeviceGuard' -ErrorAction Stop
            $vbs = switch ([int]$d.VirtualizationBasedSecurityStatus) { 0 { 'выключен' } 1 { 'включён, но не запущен' } 2 { 'работает' } default { '?' } }
            $hvci = if (@($d.SecurityServicesRunning) -contains 2) { 'работает' } else { 'не работает' }
            "Сейчас в системе: VBS — $vbs, HVCI — $hvci."
        } catch { 'Не удалось прочитать фактическое состояние VBS.' }
    }
    Status = {
        $hlt = [string](Get-KzBcdValue 'hypervisorlaunchtype')
        $vbs = Get-KzRegValue $script:KzDgKey 'EnableVirtualizationBasedSecurity'
        $hvci = [int](Get-KzRegData "$script:KzDgKey\Scenarios\HypervisorEnforcedCodeIntegrity" 'Enabled' 0)
        if ($hlt -ieq 'Off' -or ($vbs.Exists -and [int]$vbs.Value -eq 0)) { return (New-KzStatus 'Applied' 'всё выкл' 'off') }
        if ($hvci -eq 1) { return (New-KzStatus 'Default' 'VBS + HVCI' 'on') }
        if ($vbs.Exists) { return (New-KzStatus 'Applied' 'VBS вкл, HVCI выкл' 'nohvci') }
        return (New-KzStatus 'Default' 'по умолчанию')
    }
}
$script:KzDgKey = $dg

$mmKey = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management'
Add-KzTweak @{
    Id = 'sec.spectre'; Section = 'security'; Impact = 'Среднее'; Tags = @('Защита'); Reboot = $true
    Title = 'Отключить защиту от Spectre, Meltdown и Downfall'
    Description = 'Выключает программные митигации уязвимостей процессора (Spectre v2, Meltdown, Downfall/GDS). Прирост заметнее всего на процессорах Intel до 10-го поколения и в сценариях с большим числом системных вызовов (ввод, сеть, драйверы); на новых CPU часть защит аппаратная и выигрыш меньше. Защита от атак через браузер и вредоносный код снижается.'
    Registry = @(
        KReg $mmKey 'FeatureSettingsOverride' 0x2000003
        KReg $mmKey 'FeatureSettingsOverrideMask' 3
    )
}

$pol = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'
function New-KzUacChoice([string]$Key, [string]$Label, [string]$Short, [int]$Lua, [int]$Admin, [int]$Secure, [bool]$Rec = $false) {
    @{ Key = $Key; Label = $Label; Short = $Short; Recommended = $Rec
        Registry = @(
            KReg $pol 'EnableLUA' $Lua
            KReg $pol 'ConsentPromptBehaviorAdmin' $Admin
            KReg $pol 'ConsentPromptBehaviorUser' 3
            KReg $pol 'PromptOnSecureDesktop' $Secure
            KReg $pol 'EnableInstallerDetection' 1
        ) }
}
Add-KzTweak @{
    Id = 'sec.uac'; Section = 'security'; Impact = 'Низкое'; Tags = @('Защита'); Reboot = $true
    Title = 'Контроль учётных записей (UAC)'
    Description = 'Как советует автор LLC: ползунок UAC на «Никогда не уведомлять» — программы получают права администратора без окна подтверждения и затемнения экрана, но UAC продолжает работать, и приложения из Store запускаются. Полное отключение (EnableLUA=0) ломает Store-приложения (Калькулятор, Фотографии, Терминал) и некоторые VPN — не нужно для FPS.'
    Choices = @(
        (New-KzUacChoice 'quiet' 'Без уведомлений («Никогда не уведомлять»)' 'без запросов' 1 0 0 $true)
        (New-KzUacChoice 'off' 'Полностью отключить UAC (ломает Store-приложения)' 'выкл' 0 0 0)
        (New-KzUacChoice 'default' 'По умолчанию Windows' 'по умолчанию' 1 5 1)
    )
    DefaultChoice = 'default'
}

Add-KzTweak @{
    Id = 'sec.smartscreen'; Section = 'security'; Impact = 'Низкое'; Tags = @('Защита')
    Title = 'Без SmartScreen и предупреждений для скачанных файлов'
    Description = 'Скачанные файлы больше не помечаются «из Интернета»: .exe, .msi, .bat, .ps1 и архивы запускаются сразу, без окна SmartScreen, проверки репутации и вопроса «Издатель не может быть проверен». Минус: Windows и Office перестают отличать файлы из Интернета — например, макросы в скачанных документах Office больше не блокируются.'
    Registry = @(
        KReg 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Attachments' 'SaveZoneInformation' 1
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments' 'SaveZoneInformation' 1
        KReg 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Associations' 'LowRiskFileTypes' '.exe;.bat;.cmd;.msi;.vbs;.js;.lnk;.zip;.rar;.tar;.gz;.7z;.reg;.ps1' 'String'
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\Associations' 'LowRiskFileTypes' '.exe;.bat;.cmd;.msi;.vbs;.js;.lnk;.zip;.rar;.tar;.gz;.7z;.reg;.ps1' 'String'
        KReg 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings\Zones\3' '1806' 0 -Default 1
        KReg 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Internet Settings\Zones\3' '1806' 0 -Default 1
        KReg 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' 'EnableSmartScreen' 0
        KReg 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer' 'SmartScreenEnabled' 'Off' 'String'
    )
}

function Get-KzBitLockerC {
    if ($script:KzMode -eq 'Test') { return $null }
    try {
        return (Get-CimInstance -Namespace 'root\CIMV2\Security\MicrosoftVolumeEncryption' -ClassName 'Win32_EncryptableVolume' -Filter "DriveLetter='$env:SystemDrive'" -ErrorAction Stop)
    } catch { return $null }
}

$blKey = 'HKLM:\SYSTEM\CurrentControlSet\Control\BitLocker'
Add-KzTweak @{
    Id = 'sec.bitlocker'; Section = 'security'; Impact = 'Низкое'; Tags = @('Защита')
    Title = 'BitLocker и автоматическое шифрование диска'
    Description = 'Windows 11 24H2+ часто сама шифрует системный диск (шифрование устройства). Программное шифрование добавляет работу процессору при каждом чтении и записи. Сначала расшифруйте диск (идёт в фоне, можно продолжать работать), а когда расшифровка закончится — запретите шифрование и отключите службу. Перед расшифровкой убедитесь, что знаете ключ восстановления, если пользуетесь шифрованием осознанно.'
    Note = {
        $v = Get-KzBitLockerC
        if (-not $v) { return 'Состояние шифрования диска прочитать не удалось.' }
        $conv = switch ([int]$v.ConversionStatus) { 0 { 'не зашифрован' } 1 { 'зашифрован' } 2 { 'идёт шифрование' } 3 { 'идёт расшифровка' } default { "состояние $($v.ConversionStatus)" } }
        "Диск $($env:SystemDrive): $conv."
    }
    Choices = @(
        @{ Key = 'off'; Label = 'Запретить автошифрование и отключить службу BitLocker'; Short = 'выкл'; Recommended = $true
            Registry = @(KReg $blKey 'PreventDeviceEncryption' 1)
            Apply = {
                $v = Get-KzBitLockerC
                if ($v -and [int]$v.ConversionStatus -ne 0) { throw 'Диск ещё зашифрован или расшифровывается — сначала дождитесь окончания расшифровки.' }
                Set-KzServiceStart 'BDESVC' 'Disabled'
            } }
        @{ Key = 'decrypt'; Label = "Расшифровать диск $($env:SystemDrive) (в фоне)"; Short = 'расшифровка'
            Registry = @(KReg $blKey 'PreventDeviceEncryption' 1)
            Apply = { [void](Invoke-KzExternal 'manage-bde.exe' @('-off', $env:SystemDrive)) } }
    )
    RevertDefault = { Remove-KzReg $script:KzBlKey 'PreventDeviceEncryption'; Set-KzServiceStart 'BDESVC' 'Manual' }
    Status = {
        $svc = Get-KzServiceConfig 'BDESVC'
        $prevent = [int](Get-KzRegData $script:KzBlKey 'PreventDeviceEncryption' 0) -eq 1
        $rec = Get-KzRecord 'sec.bitlocker'
        if ($prevent -and $svc -and $svc.Start -eq 4) { New-KzStatus 'Applied' 'выкл' 'off' }
        elseif ($prevent -and $rec -and $rec.Choice -eq 'decrypt') { New-KzStatus 'Partial' 'идёт расшифровка' 'decrypt' }
        elseif ($prevent) { New-KzStatus 'Partial' 'шифрование запрещено' }
        else { New-KzStatus 'Default' 'по умолчанию' }
    }
}
$script:KzBlKey = $blKey
