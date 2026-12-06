# =====================================================================
#  Профили быстрой настройки
#  Items: Id твика, Choice (для твиков с вариантами), Off = $true — снят по умолчанию,
#         When — scriptblock: если вернёт $false, пункт снят по умолчанию.
#  Manual: что сделать вручную после профиля (инструменты и Безопасный режим).
# =====================================================================

$script:KzBaseItems = @(
    @{ Id = 'power.plan'; Choice = 'perf' }
    @{ Id = 'game.gamebar' }
    @{ Id = 'game.gamebar.remove' }
    @{ Id = 'game.hags'; Choice = 'on' }
    @{ Id = 'game.fse'; Choice = 'fse' }
    @{ Id = 'game.win32prio'; Choice = '18' }
    @{ Id = 'game.timer' }
    @{ Id = 'game.mmcss'; Choice = 'auto' }
    @{ Id = 'game.mouse' }
    @{ Id = 'game.cs2.gpu' }
    @{ Id = 'game.nvidia'; Choice = 'apply'; When = { Test-Path -LiteralPath (& $script:KzNpiPath) } }
    @{ Id = 'game.steam' }
    @{ Id = 'power.devices' }
    @{ Id = 'net.adapter' }
    @{ Id = 'net.intmod'; Choice = 'off' }
    @{ Id = 'net.stack' }
    @{ Id = 'net.ncsi' }
    @{ Id = 'sec.uac'; Choice = 'quiet' }
    @{ Id = 'sec.vbs'; Choice = 'nohvci' }
    @{ Id = 'sec.drivers'; Choice = 'disable' }
    @{ Id = 'sec.updates'; Choice = 'disable'; Off = $true }
    @{ Id = 'priv.telemetry' }
    @{ Id = 'priv.ai' }
    @{ Id = 'priv.ads' }
    @{ Id = 'priv.background' }
    @{ Id = 'priv.notifications' }
    @{ Id = 'ui.visual' }
    @{ Id = 'ui.response' }
    @{ Id = 'ui.taskbar' }
)

Add-KzProfile @{
    Id = 'base'
    Title = 'База LLC — рекомендуется'
    Description = 'Всё, что автор LOW LATENCY CORP рекомендует в видео «Лучшая настройка Windows для CS2», плюс чистка фона: план питания, FSE, HAGS, без Game Bar и Игрового режима, кванты 0x18, таймер на ядре 0, MMCSS по типу драйвера сети, сетевая карта, энергосбережение устройств, профиль NVIDIA, UAC без запросов, VBS без HVCI (Faceit работает), блокировка драйверов из Windows Update, телеметрия и реклама. Блокировка обновлений Windows снята по умолчанию: сначала установите все обновления.'
    Items = $script:KzBaseItems
    Manual = @('sec.defender', 'tool.devicetweaker', 'tool.services', 'tool.autoruns', 'tool.sound', 'tool.removeapps')
}

Add-KzProfile @{
    Id = 'max'
    Title = 'Максимум — каждый процент FPS'
    Description = 'Профиль «База LLC» плюс всё, что даёт ещё немного производительности ценой защиты или удобства: полная блокировка обновлений Windows, отключение защиты от Spectre/Meltdown/Downfall, без SmartScreen, высокий приоритет cs2.exe, без сжатия памяти (при 16 ГБ+), NTFS и ядро в ОЗУ, без быстрого запуска и гибернации.'
    Items = @($script:KzBaseItems | ForEach-Object { if ($_.Id -eq 'sec.updates') { @{ Id = 'sec.updates'; Choice = 'disable' } } else { $_ } }) + @(
        @{ Id = 'game.cs2.priority' }
        @{ Id = 'sec.spectre' }
        @{ Id = 'sec.smartscreen' }
        @{ Id = 'sys.memcomp' }
        @{ Id = 'sys.ntfs' }
        @{ Id = 'power.hibernate' }
    )
    Manual = @('sec.defender', 'tool.devicetweaker', 'tool.services', 'tool.autoruns', 'tool.sound', 'tool.removeapps')
}
