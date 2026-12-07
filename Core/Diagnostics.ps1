# =====================================================================
#  Диагностика системы (только чтение) и замер прерываний / DPC
# =====================================================================

# ---------------------------------------------------------------------
#  Нативные вызовы только для чтения: дисплеи и их частоты, разрешение
#  системного таймера, тип накопителя (SSD / HDD). Компилируются при первом вызове.
# ---------------------------------------------------------------------
function Initialize-KzDiagNative {
    if ('KzDiag' -as [type]) { return $true }
    try {
        Add-Type -ErrorAction Stop -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class KzDiag {
    [DllImport("ntdll.dll")] static extern int NtQueryTimerResolution(out uint coarsest, out uint finest, out uint current);

    // Миллисекунды: [самое грубое, самое точное, текущее]
    public static double[] TimerResolutionMs() {
        uint c, f, cur;
        if (NtQueryTimerResolution(out c, out f, out cur) != 0) return null;
        return new double[] { c / 10000.0, f / 10000.0, cur / 10000.0 };
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct DISPLAY_DEVICE {
        public int cb;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DeviceString;
        public int StateFlags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DeviceID;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DeviceKey;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct DEVMODE {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmDeviceName;
        public short dmSpecVersion; public short dmDriverVersion; public short dmSize; public short dmDriverExtra; public int dmFields;
        public int dmPositionX; public int dmPositionY; public int dmDisplayOrientation; public int dmDisplayFixedOutput;
        public short dmColor; public short dmDuplex; public short dmYResolution; public short dmTTOption; public short dmCollate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmFormName;
        public short dmLogPixels; public int dmBitsPerPel; public int dmPelsWidth; public int dmPelsHeight; public int dmDisplayFlags; public int dmDisplayFrequency;
        public int dmICMMethod; public int dmICMIntent; public int dmMediaType; public int dmDitherType; public int dmReserved1; public int dmReserved2; public int dmPanningWidth; public int dmPanningHeight;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplayDevices(string lpDevice, uint iDevNum, ref DISPLAY_DEVICE lpDisplayDevice, uint dwFlags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettings(string deviceName, int modeNum, ref DEVMODE devMode);

    // "имя|видеоадаптер|ШxВ|текущая частота|максимальная частота при этом разрешении|основной (1/0)"
    public static string[] GetDisplays() {
        List<string> list = new List<string>();
        for (uint i = 0; i < 32; i++) {
            DISPLAY_DEVICE dd = new DISPLAY_DEVICE();
            dd.cb = Marshal.SizeOf(dd);
            if (!EnumDisplayDevices(null, i, ref dd, 0)) break;
            if ((dd.StateFlags & 1) == 0) continue;
            DEVMODE cur = new DEVMODE();
            cur.dmSize = (short)Marshal.SizeOf(cur);
            if (!EnumDisplaySettings(dd.DeviceName, -1, ref cur)) continue;
            int max = cur.dmDisplayFrequency;
            for (int m = 0; m < 4000; m++) {
                DEVMODE dm = new DEVMODE();
                dm.dmSize = (short)Marshal.SizeOf(dm);
                if (!EnumDisplaySettings(dd.DeviceName, m, ref dm)) break;
                if (dm.dmPelsWidth == cur.dmPelsWidth && dm.dmPelsHeight == cur.dmPelsHeight && dm.dmDisplayFrequency > max) max = dm.dmDisplayFrequency;
            }
            list.Add(dd.DeviceName + "|" + dd.DeviceString + "|" + cur.dmPelsWidth + "x" + cur.dmPelsHeight + "|" + cur.dmDisplayFrequency + "|" + max + "|" + (((dd.StateFlags & 4) != 0) ? "1" : "0"));
        }
        return list.ToArray();
    }

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool DeviceIoControl(IntPtr h, uint code, byte[] inBuf, int inSize, byte[] outBuf, int outSize, out int returned, IntPtr overlapped);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);

    // 1 — HDD (есть задержка позиционирования головок), 0 — SSD, -1 — неизвестно. Только запрос свойств, без доступа к данным.
    public static int SeekPenalty(string driveLetter) {
        IntPtr h = CreateFile("\\\\.\\" + driveLetter + ":", 0, 3, IntPtr.Zero, 3, 0, IntPtr.Zero);
        if (h == new IntPtr(-1)) return -1;
        try {
            byte[] query = new byte[12];
            BitConverter.GetBytes(7).CopyTo(query, 0);   // StorageDeviceSeekPenaltyProperty, PropertyStandardQuery
            byte[] outBuf = new byte[12];
            int ret;
            if (!DeviceIoControl(h, 0x2D1400, query, query.Length, outBuf, outBuf.Length, out ret, IntPtr.Zero) || ret < 9) return -1;
            return outBuf[8] != 0 ? 1 : 0;
        } finally { CloseHandle(h); }
    }
}
'@
        return $true
    } catch { return $false }
}

function Get-KzTimerResolution {
    if ($script:KzMode -eq 'Test') { return $null }
    if (-not (Initialize-KzDiagNative)) { return $null }
    try { return [KzDiag]::TimerResolutionMs() } catch { return $null }
}

function Format-KzMs([double]$Ms) { return ([Math]::Round($Ms, 2)).ToString() + ' мс' }

# ---------------------------------------------------------------------
#  Помощники разбора (без обращения к системе — проверяются тестами)
# ---------------------------------------------------------------------

# Встроенная графика по имени видеоадаптера
function Test-KzIntegratedGpuName([string]$Name) {
    if ($Name -match '(?i)\bArc\b') { return $false }
    return ($Name -match '(?i)UHD Graphics|Iris|HD Graphics|Radeon\(TM\)\s+(\d+M\s+)?Graphics|Radeon\s+Graphics|Vega\s+\d+\s+Graphics|Radeon\s+\d{3}M\b')
}

# Канал памяти по подписи слота («P0 CHANNEL A DIMM 0», «ChannelA-DIMM0», «DIMM_A1»); $null — не определить
function Get-KzRamChannel([string]$Slot) {
    if ($Slot -match '(?i)channel\s*-?\s*([A-H])(?![a-z])') { return $Matches[1].ToUpperInvariant() }
    if ($Slot -match '(?i)\bDIMM[_\s-]?([A-H])\d') { return $Matches[1].ToUpperInvariant() }
    return $null
}

# Все планки (2 и больше) в одном канале — память работает в одноканальном режиме
function Test-KzRamSingleChannel($Modules) {
    $mods = @($Modules)
    if ($mods.Count -lt 2) { return $false }
    $ch = @($mods | ForEach-Object { Get-KzRamChannel ([string]$_.Slot) })
    if (@($ch | Where-Object { -not $_ }).Count -gt 0) { return $false }
    return (@($ch | Select-Object -Unique).Count -eq 1)
}

# Разбор «netsh wlan show interfaces» (английский и русский вывод)
function ConvertFrom-KzWlanText([string]$Text) {
    $info = [pscustomobject]@{ Name = $null; Channel = $null; Signal = $null }
    foreach ($l in ($Text -split "`r?`n")) {
        if (-not $info.Name -and $l -match '^\s*(Name|Имя)\s*:\s*(.+?)\s*$') { $info.Name = $Matches[2] }
        if ($null -eq $info.Channel -and $l -match '^\s*(Channel|Канал)\s*:\s*(\d+)') { $info.Channel = [int]$Matches[2] }
        if ($null -eq $info.Signal -and $l -match '^\s*(Signal|Сигнал)\s*:\s*(\d+)\s*%') { $info.Signal = [int]$Matches[2] }
    }
    return $info
}

# Частота дискретизации из свойства PKEY_AudioEngine_DeviceFormat (8 байт заголовка + WAVEFORMATEX)
function Get-KzAudioRate($Blob) {
    $b = [byte[]]@($Blob)
    if ($b.Length -lt 16) { return 0 }
    return [int][BitConverter]::ToUInt32($b, 12)
}

# Флаги совместимости, которые ломают полный экран (галочка «Отключить оптимизацию во весь экран» не в счёт)
function Get-KzCompatFlags([string]$Value) {
    @(([string]$Value -split '\s+') | Where-Object { $_ -and $_ -ne '~' -and $_ -ne 'DISABLEDXMAXIMIZEDWINDOWEDMODE' })
}

# ---------------------------------------------------------------------
#  Сбор диагностики
# ---------------------------------------------------------------------
function Get-KzDiagnostics {
    $list = New-Object System.Collections.Generic.List[object]
    $add = {
        param($Level, $Group, $Title, $Value, $Advice, $TweakId)
        $list.Add([pscustomobject]@{ Level = $Level; Group = $Group; Title = $Title; Value = [string]$Value; Advice = [string]$Advice; TweakId = $TweakId })
    }
    $s = $script:KzSys
    $live = $script:KzMode -ne 'Test'
    $native = $live -and (Initialize-KzDiagNative)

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
    $sess = Get-KzFlag 'GameSession'
    if ($sess) { & $add 'WARN' 'Windows' 'Игровой сеанс CS2' 'не завершён' 'Сеанс прервался — службы, Wi-Fi или простой процессора могли остаться в игровом режиме. Откройте пункт и выберите «Вернуть настройки прерванного сеанса».' 'tool.session' }

    # --- Железо ---
    $mods = @($s.RamModules)
    if ($mods.Count -gt 0) {
        $type = switch ($mods[0].Type) { 24 { 'DDR3' } 26 { 'DDR4' } 34 { 'DDR5' } default { '' } }
        $cfg = ($mods | Measure-Object -Property Configured -Minimum).Minimum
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
        elseif (Test-KzRamSingleChannel $mods) {
            & $add 'WARN' 'Железо' 'Каналы памяти' ("все планки в канале " + (Get-KzRamChannel $mods[0].Slot)) 'Планки стоят в слотах одного канала — память работает в одноканальном режиме, и CS2 теряет заметную часть FPS. Переставьте планки по инструкции к материнской плате (обычно слоты A2 и B2 — второй и четвёртый от процессора).' $null
        }
    }
    & $add 'INFO' 'Железо' 'Процессор' "$($s.CpuName), потоков: $($s.LogicalCpus)" 'Мышь и клавиатуру подключайте к USB-контроллерам процессора, а не чипсета, и по возможности к разным контроллерам (это пригодится для Affinity). Узнать, какой порт куда ведёт, можно в HWiNFO или Device Tweaker.' 'tool.devicetweaker'
    if (Test-KzDualCcdX3D) {
        $gm = [int](Get-KzRegData 'HKCU:\Software\Microsoft\GameBar' 'AutoGameModeEnabled' 1)
        $gbGone = $live -and -not (Test-KzAppxInstalled 'Microsoft.XboxGamingOverlay')
        if ($gm -eq 0 -or $gbGone) { & $add 'WARN' 'Железо' 'Ryzen X3D (два кристалла)' 'Игровой режим или Game Bar выключен' ($script:KzX3DNote + ' Откатите пункт «Отключить Game Bar...» и при необходимости поставьте Xbox Game Bar из Microsoft Store.') 'game.gamebar' }
        else { & $add 'OK' 'Железо' 'Ryzen X3D (два кристалла)' 'Игровой режим и Game Bar включены' 'Драйвер AMD 3D V-Cache сможет перевести CS2 на кристалл с кэшем.' 'game.gamebar' }
    }
    foreach ($g in @($s.Gpus)) {
        $adv = if ($g.Vendor -eq 'NVIDIA') { 'Автор LLC: удаляйте старый драйвер через DDU и ставьте последний драйвер через NVCleanstall (раздел «Скачивание программ»), предварительно заблокировав автоустановку драйверов.' } else { '' }
        & $add 'INFO' 'Железо' 'Видеокарта' "$($g.Name) — драйвер $($g.Version)" $adv $(if ($g.Vendor -eq 'NVIDIA') { 'game.nvidia' } else { $null })
    }
    if ($live) {
        # Линия PCIe и Resizable BAR видеокарты NVIDIA
        $smi = Join-Path $env:SystemRoot 'System32\nvidia-smi.exe'
        if ($s.HasNvidia -and (Test-Path -LiteralPath $smi)) {
            try {
                $r = Invoke-KzExternal $smi @('--query-gpu=name,pcie.link.width.current,pcie.link.width.max', '--format=csv,noheader,nounits') -ReadOnly
                foreach ($line in ([string]$r.Output -split "`r?`n")) {
                    $f = @($line -split ',\s*')
                    if ($f.Count -lt 3 -or $f[1] -notmatch '^\d+$' -or $f[2] -notmatch '^\d+$') { continue }
                    $cur = [int]$f[1]; $max = [int]$f[2]
                    if ($cur -lt $max) {
                        $lvl = if ($s.IsLaptop) { 'INFO' } else { 'WARN' }
                        $advice = if ($s.IsLaptop) { "Видеокарта подключена по x$cur из x$max — у многих ноутбуков так устроена плата, исправить нельзя. Потеря — единицы процентов." }
                                  else { "Видеокарта работает по x$cur вместо x$($max): стоит не в верхнем слоте PCIe, мешает райзер или пыль/окисел в слоте. Переставьте её в первый слот от процессора." }
                        & $add $lvl 'Железо' 'Линия PCIe видеокарты' "x$cur из x$max" $advice $null
                    }
                }
                $q = Invoke-KzExternal $smi @('-q', '-d', 'MEMORY') -ReadOnly
                if ([string]$q.Output -match 'BAR1 Memory Usage\s*[\r\n]+\s*Total\s*:\s*(\d+)\s*MiB') {
                    $bar = [int]$Matches[1]
                    $nv = @($s.Gpus | Where-Object { $_.Vendor -eq 'NVIDIA' } | Select-Object -First 1)
                    if ($nv.Count -gt 0 -and $nv[0].Name -match '(?i)RTX\s*(30|40|50)\d\d') {
                        if ($bar -le 256) { & $add 'WARN' 'Железо' 'Resizable BAR' 'выключен' 'Видеокарта поддерживает Resizable BAR, но он выключен в BIOS: профиль NVIDIA включает rBAR для CS2, однако без BIOS это не работает. Включите в BIOS «Above 4G Decoding» и «Re-Size BAR Support» (нужен режим UEFI без CSM).' 'game.nvidia' }
                        else { & $add 'OK' 'Железо' 'Resizable BAR' "включён ($bar МБ)" '' 'game.nvidia' }
                    }
                }
            } catch { }
        }
        # Ноутбук от батареи
        if ($s.IsLaptop) {
            try {
                $bat = @(Get-CimInstance Win32_Battery -ErrorAction Stop)
                if ($bat.Count -gt 0 -and [int]$bat[0].BatteryStatus -eq 1) { & $add 'WARN' 'Железо' 'Питание ноутбука' 'от батареи' 'От батареи процессор и видеокарта ограничены по мощности — FPS ниже в разы, а задержки выше. Играйте от сети.' 'power.plan' }
            } catch { }
        }
        # Ryzen + fTPM + старый BIOS: периодические фризы (признано AMD, исправлено в AGESA 1.2.0.7)
        if ($s.CpuName -match 'Ryzen') {
            try {
                $bios = [datetime](Get-CimInstance Win32_BIOS -ErrorAction Stop).ReleaseDate
                $tpm = [string](Get-CimInstance -Namespace 'root\cimv2\Security\MicrosoftTpm' -ClassName Win32_Tpm -ErrorAction Stop).ManufacturerIdTxt
                if ($tpm -match 'AMD' -and $bios -lt [datetime]'2022-06-01') {
                    & $add 'WARN' 'Железо' 'fTPM и BIOS' ('BIOS от ' + $bios.ToString('dd.MM.yyyy')) 'У Ryzen с включённым fTPM на BIOS старше середины 2022 года бывают периодические фризы на доли секунды — AMD признала проблему и исправила её в AGESA 1.2.0.7. Обновите BIOS материнской платы.' $null
                }
            } catch { }
        }
    }

    # --- Монитор ---
    if ($native) {
        $disp = @()
        try { $disp = @([KzDiag]::GetDisplays()) } catch { }
        $n = 0
        $onIgpu = @()
        foreach ($d in $disp) {
            $p = @($d -split '\|')
            if ($p.Count -lt 6) { continue }
            $n++
            $cur = [int]$p[3]; $max = [int]$p[4]
            $label = if ($disp.Count -gt 1) { "Монитор $n" } else { 'Монитор' }
            $val = "$($p[2]), $cur Гц — $($p[1])"
            if ($max -gt $cur + 1) { & $add 'WARN' 'Монитор' $label $val "Монитор поддерживает $max Гц, а работает на $cur Гц — вы видите меньше кадров, чем выдаёт игра. Параметры → Система → Дисплей → Расширенные параметры дисплея → Частота обновления. Если $max Гц нет в списке, проверьте кабель (DisplayPort или HDMI 2.0+) и что он подключён к видеокарте." $null }
            else { & $add 'OK' 'Монитор' $label $val '' $null }
            if (Test-KzIntegratedGpuName $p[1]) { $onIgpu += $p[1] }
        }
        $discrete = @($s.Gpus | Where-Object { $_.Vendor -eq 'NVIDIA' -or ($_.Vendor -in @('AMD', 'Intel') -and -not (Test-KzIntegratedGpuName $_.Name)) })
        if ($discrete.Count -gt 0 -and $onIgpu.Count -gt 0) {
            if (-not $s.IsLaptop) {
                & $add 'WARN' 'Монитор' 'Подключение монитора' "к встроенной графике ($($onIgpu[0]))" "Кабель монитора вставлен в разъём материнской платы, а не видеокарты $($discrete[0].Name): каждый кадр копируется через встроенную графику — меньше FPS и больше задержка. Подключите монитор к разъёму видеокарты." $null
            } else {
                & $add 'INFO' 'Монитор' 'Вывод изображения' "через встроенную графику ($($onIgpu[0]))" 'Ноутбук выводит картинку через встроенную графику (Optimus / гибридный режим): кадры дискретной видеокарты копируются через неё — минус FPS и плюс задержка. Если в утилите производителя или BIOS есть режим «Только дискретная графика» (MUX, Advanced Optimus) — включите его на время игры, либо подключите внешний монитор к порту, который ведёт к видеокарте.' $null
            }
        }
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
    if (Test-KzDualCcdX3D) { }
    elseif ($dvr -eq 0 -and $gm -eq 0) { & $add 'OK' 'Игра' 'Game Bar и Игровой режим' 'выключены' '' 'game.gamebar' }
    else { & $add 'WARN' 'Игра' 'Game Bar и Игровой режим' $(if ($gm -ne 0) { 'Игровой режим включён' } else { 'запись игр включена' }) 'Автор LLC советует выключить оба.' 'game.gamebar' }

    $fse = Get-KzStatus (Get-KzTweak 'game.fse')
    if ($fse.Choice -eq 'fse') { & $add 'OK' 'Игра' 'Полноэкранный режим' 'FSE' '' 'game.fse' }
    else { & $add 'WARN' 'Игра' 'Полноэкранный режим' 'FSO' 'FSO добавляет около 100 мкс на кадр на уровне DWM — включите FSE.' 'game.fse' }
    $vid = Get-KzStatus (Get-KzTweak 'game.cs2.video')
    if ($vid.State -eq 'Default' -or $vid.State -eq 'Partial') { & $add 'WARN' 'Игра' 'CS2: режим экрана' $vid.Text 'FSE работает, только если сама CS2 запущена в режиме «Полный экран». Пункт «CS2: полный экран, Reflex, без V-Sync» выставит это в настройках игры.' 'game.cs2.video' }

    $prio = Get-KzRegValue 'HKLM:\SYSTEM\CurrentControlSet\Control\PriorityControl' 'Win32PrioritySeparation'
    $pv = if ($prio.Exists) { '0x{0:X}' -f [uint32]$prio.Value } else { 'нет' }
    if ($prio.Exists -and [uint32]$prio.Value -eq 0x18) { & $add 'OK' 'Игра' 'Win32PrioritySeparation' $pv '' 'game.win32prio' }
    else { & $add 'INFO' 'Игра' 'Win32PrioritySeparation' $pv 'Автор LLC рекомендует 0x18 (фиксированный длинный квант).' 'game.win32prio' }

    $serialized = [int](Get-KzRegData 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\kernel' 'SerializeTimerExpiration' 0) -eq 1
    if ($serialized) { & $add 'OK' 'Игра' 'Прерывания таймера' 'на ядре 0' '' 'game.timer' }
    else { & $add 'WARN' 'Игра' 'Прерывания таймера' 'по умолчанию' 'SerializeTimerExpiration=1 — меньше таймерных DPC на ядрах игры.' 'game.timer' }

    $tr = Get-KzTimerResolution
    if ($tr) {
        $cs2Running = [bool](Get-Process cs2 -ErrorAction SilentlyContinue)
        if ($tr[2] -le 0.75 -and -not $cs2Running) {
            & $add 'WARN' 'Игра' 'Разрешение таймера' (Format-KzMs $tr[2]) 'Какая-то программа держит системный таймер на 0,5 мс — прерываний таймера становится вдвое больше на всех ядрах. Обычно это TimerResolution, ISLC, Process Lasso или «оптимизаторы». Найти виновника: в командной строке администратора выполните «powercfg /energy /duration 5» и откройте отчёт — раздел «Разрешение таймера платформы».' 'tool.interrupts'
        } else { & $add 'OK' 'Игра' 'Разрешение таймера' (Format-KzMs $tr[2]) 'Игра сама запрашивает 1 мс, пока запущена — этого достаточно.' 'tool.interrupts' }
    }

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
        # Флаги совместимости на cs2.exe (вкладка «Совместимость» в свойствах файла)
        $flags = @()
        foreach ($root in @('HKCU:\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers', 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers')) {
            $flags += @(Get-KzCompatFlags ([string](Get-KzRegData $root $s.Cs2Path '')))
        }
        if ($flags.Count -gt 0) { & $add 'WARN' 'Игра' 'CS2: режим совместимости' (($flags | Select-Object -Unique) -join ' ') 'На cs2.exe стоят флаги совместимости. Режим совместимости со старой Windows, запуск от имени администратора и переопределение DPI мешают эксклюзивному полному экрану и Reflex. В свойствах cs2.exe на вкладке «Совместимость» снимите все галочки, кроме «Отключить оптимизацию во весь экран».' $null }
    } elseif ($s.SteamPath) {
        & $add 'INFO' 'Игра' 'CS2' 'не найдена' 'CS2 не установлена в библиотеках Steam — пункты для cs2.exe недоступны.' $null
    }
    $fth = @(Get-KzFthPrograms)
    if ($fth.Count -gt 0) { & $add 'WARN' 'Игра' 'Fault Tolerant Heap' ("применён к: " + ((@($fth | ForEach-Object { Split-Path $_ -Leaf }) | Select-Object -First 4) -join ', ')) 'Windows подключила этим программам после их вылетов «отказоустойчивую кучу», которая замедляет работу с памятью. Если в списке есть cs2.exe или другие игры — выключите FTH и очистите список.' 'game.fth' }
    if ((Get-KzRegData 'HKCU:\Control Panel\Mouse' 'MouseSpeed' '1') -ne '0') { & $add 'INFO' 'Игра' 'Акселерация мыши' 'включена' 'В CS2 не влияет (raw input), но на рабочем столе движение нелинейное.' 'game.mouse' }

    # --- Диск ---
    if ($native) {
        $sysDrive = $env:SystemDrive.TrimEnd(':')
        if ($s.Cs2Path) {
            $cd = $s.Cs2Path.Substring(0, 1)
            $sp = [KzDiag]::SeekPenalty($cd)
            if ($sp -eq 1) { & $add 'WARN' 'Диск' 'CS2 на диске' "$($cd): — жёсткий диск (HDD)" 'Игра на жёстком диске: долгие загрузки карт и статтеры, когда ресурсы подгружаются прямо во время матча. Перенесите библиотеку Steam на SSD: Steam → Настройки → Хранилище → Переместить.' $null }
            elseif ($sp -eq 0) { & $add 'OK' 'Диск' 'CS2 на диске' "$($cd): — SSD" '' $null }
        }
        try {
            $ld = Get-CimInstance Win32_LogicalDisk -Filter "DeviceID='$($env:SystemDrive)'" -ErrorAction Stop
            if ($ld -and $ld.Size -gt 0) {
                $freePct = [Math]::Round(100.0 * $ld.FreeSpace / $ld.Size)
                $freeGb = [Math]::Round($ld.FreeSpace / 1GB)
                if ($freePct -lt 10) { & $add 'WARN' 'Диск' "Свободно на $($env:SystemDrive)" "$freeGb ГБ ($freePct %)" 'Почти заполненный SSD сильно замедляет запись (кэш SLC и сборка мусора), а Windows не может расширить файл подкачки. Освободите хотя бы 15–20 % места.' $null }
                else { & $add 'OK' 'Диск' "Свободно на $($env:SystemDrive)" "$freeGb ГБ ($freePct %)" '' $null }
            }
        } catch { }
        $pf = @((Get-KzRegValue 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management' 'PagingFiles').Value | Where-Object { $_ })
        if ($pf.Count -gt 0) {
            $pd = $pf[0].Substring(0, 1)
            if ($pd -eq '?') { $pd = $sysDrive }
            if ([KzDiag]::SeekPenalty($pd) -eq 1) { & $add 'WARN' 'Диск' 'Файл подкачки' "$($pd): — жёсткий диск (HDD)" 'Файл подкачки на HDD: когда памяти не хватает, игра замирает на сотни миллисекунд. Перенесите его на SSD.' 'sys.pagefile' }
        }
    }

    # --- Сеть ---
    foreach ($nic in @(Get-KzNicList)) {
        $state = if ($nic.Up) { 'подключён' } else { 'отключён' }
        & $add 'INFO' 'Сеть' 'Адаптер' "$($nic.Description) — $($nic.Model), $state" 'Автор LLC: ставьте последний драйвер с сайта производителя сетевой карты; NetAdapterCx новее и производительнее NDIS.' 'net.adapter'
    }
    if ($live) {
        try {
            $phys = @(Get-NetAdapter -Physical -ErrorAction Stop)
            foreach ($a in @($phys | Where-Object { $_.Status -eq 'Up' -and [int]$_.NdisPhysicalMedium -eq 14 })) {
                $bps = [double]$a.ReceiveLinkSpeed
                if ($bps -gt 0 -and $bps -lt 1e9) { & $add 'WARN' 'Сеть' 'Скорость Ethernet' "$($a.Name): $($a.LinkSpeed)" 'Кабель подключён на 100 Мбит/с вместо 1 Гбит/с: обычно повреждён или некачественный кабель (работают 2 пары из 4) или порт роутера 100 Мбит/с. Загрузки и обновления дольше забивают канал, и пинг в это время растёт. Замените кабель на Cat5e/Cat6.' $null }
            }
            $names = @($phys | ForEach-Object { $_.Name })
            if ($names.Count -gt 0) {
                $binds = @(Get-NetAdapterBinding -Name $names -ErrorAction SilentlyContinue | Where-Object { $_.Enabled })
                $third = @($binds | Where-Object { $_.ComponentID -notlike 'ms_*' -and $_.ComponentID -notlike 'vms_*' })
                if ($third.Count -gt 0) {
                    $txt = (@($third | ForEach-Object { $_.DisplayName }) | Select-Object -Unique) -join '; '
                    & $add 'WARN' 'Сеть' 'Сторонние фильтры в сетевом стеке' $txt 'Через эти компоненты проходит каждый пакет игры. Особенно мешают шейперы трафика: cFosSpeed (ставится с ASUS GameFirst и MSI), Killer/Rivet Bandwidth Control, Dell SmartByte — они дают джиттер. Также здесь бывают Npcap, мосты VirtualBox/VMware, фильтры антивирусов и VPN. Ненужную программу удалите; нужную — отвяжите от адаптера в его свойствах.' 'net.bindings'
                }
                if (@($binds | Where-Object { $_.ComponentID -eq 'vms_pp' }).Count -gt 0) {
                    & $add 'WARN' 'Сеть' 'Виртуальный коммутатор Hyper-V' 'привязан к сетевой карте' 'Внешний коммутатор Hyper-V пропускает весь трафик через виртуальный свитч — это лишние микросекунды на каждый пакет. Если виртуальные машины не нужны, удалите внешний коммутатор в диспетчере Hyper-V.' $null
                }
            }
            if (@($phys | Where-Object { $_.Status -eq 'Up' -and [int]$_.NdisPhysicalMedium -eq 9 }).Count -gt 0) {
                $w = ConvertFrom-KzWlanText ([string](Invoke-KzExternal 'netsh.exe' @('wlan', 'show', 'interfaces') -ReadOnly).Output)
                if ($null -ne $w.Channel) {
                    $band = if ($w.Channel -le 14) { '2,4 ГГц' } else { '5/6 ГГц' }
                    $val = "канал $($w.Channel) ($band)" + $(if ($null -ne $w.Signal) { ", сигнал $($w.Signal) %" })
                    if ($w.Channel -le 14) { & $add 'WARN' 'Сеть' 'Wi-Fi' $val 'Подключение в диапазоне 2,4 ГГц: там помехи от соседских сетей, Bluetooth и микроволновок, пинг скачет. Подключитесь к сети 5 ГГц (у двухдиапазонных роутеров она обычно с суффиксом _5G), а лучше — кабелем.' 'net.wifi' }
                    elseif ($null -ne $w.Signal -and $w.Signal -lt 70) { & $add 'WARN' 'Сеть' 'Wi-Fi' $val 'Слабый сигнал: адаптер чаще переотправляет пакеты и ищет другие точки. Поставьте роутер ближе или используйте кабель.' 'net.wifi' }
                    else { & $add 'INFO' 'Сеть' 'Wi-Fi' $val 'Игра по Wi-Fi: помогут пункты «Wi-Fi: реже искать другие точки...», «Приоритет пакетов CS2 (QoS)» и «Игровой сеанс CS2» с вариантом Wi-Fi. Кабель всё равно лучше.' 'net.wifi' }
                }
            }
        } catch { }
    }
    # RSS сетевой карты на ядре 0, куда собраны прерывания таймера
    if ($serialized -and $s.LogicalCpus -gt 2) {
        foreach ($nk in @(Get-KzNicClassKeys)) {
            if (-not (Test-KzNicKeyword $nk.Path '*RSS') -or [string](Get-KzRegData $nk.Path '*RSS' '1') -ne '1') { continue }
            if ([int](Get-KzRegData $nk.Path '*RssBaseProcNumber' '0') -eq 0) {
                & $add 'INFO' 'Сеть' 'RSS сетевой карты' "$($nk.Description): с ядра 0" 'Обработка входящих пакетов (RSS) начинается с ядра 0, куда пункт «Таймер» собрал прерывания системного таймера. В Device Tweaker назначьте сетевой карте другое ядро — для карт на NDIS он меняет именно базовое ядро RSS.' 'tool.devicetweaker'
            }
        }
    }

    # --- Защита ---
    $p = Get-KzProtectionInfo
    if ($live) {
        try {
            $dg = Get-CimInstance -ClassName Win32_DeviceGuard -Namespace 'root\Microsoft\Windows\DeviceGuard' -ErrorAction Stop
            if (@($dg.SecurityServicesRunning) -contains 2) { & $add 'WARN' 'Защита' 'Целостность памяти (HVCI)' 'работает' 'HVCI заметно снижает FPS. Для Faceit оставьте VBS, а HVCI выключите.' 'sec.vbs' }
            else { & $add 'OK' 'Защита' 'Целостность памяти (HVCI)' 'не работает' '' 'sec.vbs' }
        } catch { }
        # Гипервизор ради Hyper-V / WSL2 / контейнеров (VBS ради Faceit оставляем без замечаний)
        try {
            if ((Get-CimInstance Win32_ComputerSystem -ErrorAction Stop).HypervisorPresent) {
                $why = @()
                foreach ($x in @(@('vmms', 'Hyper-V'), @('WslService', 'WSL2'), @('LxssManager', 'WSL'), @('vmcompute', 'контейнеры / Песочница'))) {
                    $c = Get-KzServiceConfig $x[0]
                    if ($c -and $c.Start -ne 4) { $why += $x[1] }
                }
                $why = @($why | Select-Object -Unique)
                if ($why.Count -gt 0) { & $add 'INFO' 'Защита' 'Гипервизор' ('запущен: ' + ($why -join ', ')) 'Windows работает поверх гипервизора: прерывания и таймеры проходят через него, это несколько процентов FPS и лишние микросекунды. Если Hyper-V, WSL2, Песочница и Docker не нужны — отключите их в «Компонентах Windows». VBS для Faceit работает и без них.' 'sec.vbs' }
            }
        } catch { }
    }
    if ($p.Defender -eq 'вкл') { & $add 'INFO' 'Защита' 'Защитник Windows' 'включён' 'Тратит циклы процессора в фоне. Отключается в Безопасном режиме — оптимизатор сделает это сам. Если оставляете Защитник — добавьте исключения для Steam и CS2.' 'sec.defender' }
    else { & $add 'OK' 'Защита' 'Защитник Windows' $p.Defender '' 'sec.defender' }
    if ($p.Updates -eq 'авто') { & $add 'INFO' 'Защита' 'Обновления Windows' 'автоматически' 'Установите все обновления, затем заблокируйте их, чтобы Windows не сбрасывала настройки.' 'sec.updates' }
    else { & $add 'OK' 'Защита' 'Обновления Windows' $p.Updates '' 'sec.updates' }
    if ([int](Get-KzRegData 'HKLM:\SOFTWARE\WUBlocker' 'DriverUpdatesLocked' 0) -ne 1) { & $add 'WARN' 'Защита' 'Автоустановка драйверов' 'разрешена' 'Windows Update может молча заменить драйвер видеокарты.' 'sec.drivers' }
    else { & $add 'OK' 'Защита' 'Автоустановка драйверов' 'заблокирована' '' 'sec.drivers' }

    # --- Звук ---
    $render = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render'
    foreach ($dev in (Get-KzSubKeyNames $render)) {
        if ([int](Get-KzRegData "$render\$dev" 'DeviceState' 0) -ne 1) { continue }
        $fmt = Get-KzRegData "$render\$dev\Properties" '{f19f064d-082c-4e27-bc73-6882a1bb8e4c},0' $null
        if (-not $fmt) { continue }
        $rate = Get-KzAudioRate (ConvertTo-KzRawValue 'Binary' $fmt)
        if ($rate -gt 48000) {
            $nm = [string](Get-KzRegData "$render\$dev\Properties" '{a45c254e-df1c-4efd-8020-67d146a850e0},2' 'устройство')
            & $add 'INFO' 'Звук' 'Формат звука' "$($nm): $rate Гц" 'Игра выводит звук в 48 кГц, а устройство настроено на 96–192 кГц — Windows пересчитывает каждый звук на лету (audiodg.exe), это лишняя работа процессора без пользы для слуха. Звук → устройство → Свойства → Дополнительно → 24 бит, 48000 Гц.' 'tool.sound'
        }
    }

    # --- Фон ---
    if ($live) {
        $procs = @(Get-Process -ErrorAction SilentlyContinue | ForEach-Object { $_.ProcessName })
        $placebo = @{
            'ProcessLasso' = 'Process Lasso'; 'ProcessGovernor' = 'Process Lasso'; 'ISLC' = 'ISLC'; 'Intelligent standby list cleaner ISLC' = 'ISLC'
            'MemReduct' = 'MemReduct'; 'TimerResolution' = 'TimerResolution'; 'SetTimerResolution' = 'SetTimerResolution'
            'WiseGameBooster' = 'Wise Game Booster'; 'RazerCortex' = 'Razer Cortex'; 'GameFire' = 'Game Fire'
        }
        $found = @($procs | Where-Object { $placebo.ContainsKey($_) } | ForEach-Object { $placebo[$_] } | Select-Object -Unique)
        if ($found.Count -gt 0) { & $add 'WARN' 'Фон' 'Программы-«плацебо»' ($found -join ', ') 'Автор LLC: Process Lasso, ISLC, MemReduct и таймеры 0,5 мс сами тратят процессор, увеличивают page faults и DPC и вызывают статтеры. Закройте и уберите из автозагрузки.' 'tool.autoruns' }
        else { & $add 'OK' 'Фон' 'Программы-«плацебо»' 'не запущены' 'Process Lasso, ISLC, MemReduct, TimerResolution и «бустеры» не найдены.' $null }

        $overlay = @{
            'RTSS' = 'RivaTuner (RTSS)'; 'MSIAfterburner' = 'MSI Afterburner'; 'Overwolf' = 'Overwolf'; 'Medal' = 'Medal'
            'NVIDIA Overlay' = 'NVIDIA Overlay'; 'NVIDIA Share' = 'GeForce Experience Share'; 'obs64' = 'OBS Studio'
        }
        $ov = @($procs | Where-Object { $overlay.ContainsKey($_) } | ForEach-Object { $overlay[$_] } | Select-Object -Unique)
        if ($ov.Count -gt 0) { & $add 'INFO' 'Фон' 'Оверлеи и запись' ($ov -join ', ') 'Оверлеи встраиваются в игру и перехватывают вывод каждого кадра: ограничитель кадров RTSS добавляет задержку, мгновенный повтор NVIDIA постоянно пишет видео. Если сейчас не стримите и не записываете — закройте их перед игрой.' $null }

        $poll = @{
            'HWiNFO64' = 'HWiNFO'; 'HWiNFO32' = 'HWiNFO'; 'aida64' = 'AIDA64'; 'iCUE' = 'Corsair iCUE'; 'LightingService' = 'ASUS Aura (LightingService)'
            'ArmouryCrate' = 'Armoury Crate'; 'ArmouryCrate.Service' = 'Armoury Crate'; 'SignalRgb' = 'SignalRGB'; 'NZXT CAM' = 'NZXT CAM'
            'MSI.CentralServer' = 'MSI Center'; 'OpenRGB' = 'OpenRGB'; 'RzSynapse' = 'Razer Synapse'; 'Razer Synapse 3' = 'Razer Synapse'
            'wallpaper64' = 'Wallpaper Engine'; 'wallpaper32' = 'Wallpaper Engine'; 'Lively' = 'Lively Wallpaper'
            'NahimicSvc64' = 'Nahimic'; 'NahimicSvc32' = 'Nahimic'; 'SonicStudio3' = 'Sonic Studio'
        }
        $pl = @($procs | Where-Object { $poll.ContainsKey($_) } | ForEach-Object { $poll[$_] } | Select-Object -Unique)
        if ($pl.Count -gt 0) { & $add 'WARN' 'Фон' 'Подсветка, датчики, звуковые надстройки' ($pl -join ', ') 'Программы подсветки и мониторинга регулярно опрашивают датчики через шину SMBus и встроенный контроллер — это вызывает периодические микрофризы (особенно HWiNFO и Armoury Crate на ноутбуках). Живые обои тратят видеокарту, Nahimic и Sonic Studio внедряются в каждый процесс со звуком. Настройте подсветку один раз и закройте программу или уберите её из автозагрузки.' 'tool.autoruns' }

        $bg = @{ 'GameBar' = 'Game Bar'; 'Widgets' = 'Виджеты'; 'OneDrive' = 'OneDrive'; 'PhoneExperienceHost' = 'Связь с телефоном'; 'Copilot' = 'Copilot'; 'msedge' = 'Edge' }
        $run = @($procs | Where-Object { $bg.ContainsKey($_) } | ForEach-Object { $bg[$_] } | Select-Object -Unique)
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
        $r = Read-KzList -Crumbs @('Главное меню', "Диагностика — замечаний: $warn") -Rows $rows -Index $idx -DetailLines 5 -Letters @('R', 'M') `
            -Footer ('Enter — открыть связанный пункт' + $script:KzDot + 'M — замер прерываний и DPC' + $script:KzDot + 'R — обновить' + $script:KzDot + 'Esc — назад')
        $idx = $r.Index
        if ($r.Action -eq 'Back') { return }
        if ($r.Action -eq 'Letter' -and $r.Letter -eq 'M') { Show-KzInterrupts -Crumbs @('Главное меню', 'Диагностика'); continue }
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

# ---------------------------------------------------------------------
#  Замер прерываний (ISR) и отложенных вызовов (DPC) по ядрам.
#  Счётчики берутся из Win32_PerfRawData_PerfOS_Processor — имена не зависят от языка Windows.
# ---------------------------------------------------------------------
function Measure-KzInterrupts([int]$Seconds = 10) {
    $q = { @(Get-CimInstance -ClassName Win32_PerfRawData_PerfOS_Processor -ErrorAction Stop) }
    $a = & $q
    Start-Sleep -Seconds $Seconds
    $b = & $q
    $delta = { param($New, $Old) $v = [double]$New - [double]$Old; if ($v -lt 0) { $v += 4294967296 }; $v }
    $res = @()
    foreach ($x in $b) {
        if ($x.Name -notmatch '^\d+$') { continue }
        $y = @($a | Where-Object { $_.Name -eq $x.Name })[0]
        if (-not $y) { continue }
        $t100 = [double]$x.Timestamp_Sys100NS - [double]$y.Timestamp_Sys100NS
        $sec = ([double]$x.Timestamp_PerfTime - [double]$y.Timestamp_PerfTime) / [double]$x.Frequency_PerfTime
        if ($t100 -le 0 -or $sec -le 0) { continue }
        $res += [pscustomobject]@{
            Cpu     = [int]$x.Name
            Busy    = [Math]::Min(100, [Math]::Max(0, 100 - 100 * (& $delta $x.PercentIdleTime $y.PercentIdleTime) / $t100))
            Dpc     = 100 * (& $delta $x.PercentDPCTime $y.PercentDPCTime) / $t100
            Isr     = 100 * (& $delta $x.PercentInterruptTime $y.PercentInterruptTime) / $t100
            DpcRate = (& $delta $x.DPCsQueuedPersec $y.DPCsQueuedPersec) / $sec
            IntRate = (& $delta $x.InterruptsPersec $y.InterruptsPersec) / $sec
        }
    }
    return @($res | Sort-Object Cpu)
}

function Get-KzInterruptRows($Data) {
    $rows = @()
    $list = @($Data)
    if ($list.Count -eq 0) { return $rows }
    $total = 0.0
    foreach ($c in $list) { $total += $c.Dpc + $c.Isr }
    $top = @($list | Sort-Object { $_.Dpc + $_.Isr } -Descending)[0]
    $rows += [pscustomobject]@{ Text = (KC 'Head') + '  ЦП   загрузка      DPC       ISR      DPC/с    прерыв./с' + (KC 'R'); Selectable = $false }
    foreach ($c in $list) {
        $hot = ($c.Cpu -eq $top.Cpu -and ($c.Dpc + $c.Isr) -gt 0.3)
        $color = if ($hot) { 'Warn' } else { 'Txt' }
        $text = (KC $color) + ('{0,4}   {1,6:N0} %   {2,6:N2} %  {3,6:N2} %  {4,9:N0}  {5,10:N0}' -f $c.Cpu, $c.Busy, $c.Dpc, $c.Isr, $c.DpcRate, $c.IntRate) + (KC 'R')
        if ($c.Cpu -eq 0) { $text += (KC 'Dim') + '  таймер' + (KC 'R') }
        $detail = @("ЦП $($c.Cpu): DPC $([Math]::Round($c.Dpc, 2)) % и ISR $([Math]::Round($c.Isr, 2)) % времени, $([Math]::Round($c.DpcRate)) DPC и $([Math]::Round($c.IntRate)) прерываний в секунду.")
        if ($c.Cpu -eq 0) { $detail += 'Ядро 0 обслуживает прерывания системного таймера (пункт «Таймер») и по умолчанию большинство драйверов — игре лучше работать на других ядрах.' }
        $rows += [pscustomobject]@{ Text = $text; Detail = $detail; Data = $c }
    }
    $share = if ($total -gt 0) { 100 * ($top.Dpc + $top.Isr) / $total } else { 0 }
    $rows += [pscustomobject]@{ Text = ''; Selectable = $false }
    if ($total -lt 0.5) {
        $rows += [pscustomobject]@{ Text = (KC 'Ok') + '  Драйверы почти не нагружают процессор — прерываний и DPC мало.' + (KC 'R'); Selectable = $false }
    } elseif ($share -gt 60 -and $list.Count -gt 2) {
        $rows += [pscustomobject]@{ Text = (KC 'Warn') + "  $([Math]::Round($share)) % всей работы драйверов — на ЦП $($top.Cpu). Разнесите устройства по ядрам в Device Tweaker." + (KC 'R'); Selectable = $false }
    } else {
        $rows += [pscustomobject]@{ Text = (KC 'Ok') + "  Работа драйверов распределена: больше всего на ЦП $($top.Cpu) ($([Math]::Round($share)) %)." + (KC 'R'); Selectable = $false }
    }
    return $rows
}

function Show-KzInterrupts {
    param([string[]]$Crumbs = @('Главное меню', 'Питание, память и устройства'), $Data = $null, $Timer = $null)
    if ($null -eq $Timer) { $Timer = Get-KzTimerResolution }
    $idx = 0
    while ($true) {
        $top = @('')
        foreach ($l in (Split-KzWrap 'Сколько времени каждое ядро тратит на прерывания устройств (ISR) и отложенные вызовы драйверов (DPC). Нормально — доли процента; если одно ядро заметно нагружено сильнее других, на нём собралось слишком много устройств.' ($script:KzUi.Width - 6))) { $top += '  ' + (KC 'Txt') + $l + (KC 'R') }
        if ($Timer) {
            $top += '  ' + (KC 'Dim') + 'Системный таймер сейчас: ' + (KC 'Acc') + (Format-KzMs $Timer[2]) + (KC 'Dim') + ' (самый точный — ' + (Format-KzMs $Timer[1]) + ', по умолчанию — ' + (Format-KzMs $Timer[0]) + ')' + (KC 'R')
        }
        $rows = @()
        $rows += [pscustomobject]@{ Text = (KC 'Txt') + 'Замер в простое — 10 секунд' + (KC 'R'); Detail = @('Покажет, как прерывания устройств распределены по ядрам. Не трогайте мышь и клавиатуру во время замера.'); Data = 'idle' }
        $rows += [pscustomobject]@{ Text = (KC 'Txt') + 'Замер в игре — 5 секунд на переход в CS2, затем 20 секунд' + (KC 'R'); Detail = @('Запустите CS2 заранее, нажмите Enter и за 5 секунд переключитесь в игру (Alt+Tab). Играйте 20 секунд, затем вернитесь сюда — результат будет готов.'); Data = 'game' }
        if ($Data) { $rows += [pscustomobject]@{ Text = ''; Selectable = $false }; $rows += @(Get-KzInterruptRows $Data) }
        $r = Read-KzList -Crumbs ($Crumbs + @('Замер прерываний и DPC')) -Rows $rows -Top $top -Index $idx -DetailLines 4 -Footer ('Enter — начать замер' + $script:KzDot + 'Esc — назад')
        $idx = $r.Index
        if ($r.Action -eq 'Back' -or $script:KzUi.Preview) { return }
        if ($r.Action -ne 'Enter' -or -not $r.Row -or $r.Row.Data -notin @('idle', 'game')) { continue }
        try {
            if ($r.Row.Data -eq 'game') {
                for ($i = 5; $i -ge 1; $i--) { Show-KzBox 'Замер в игре' @("Переключитесь в CS2 — замер начнётся через $i с и продлится 20 с.") 'Acc' ''; Start-Sleep -Seconds 1 }
                Show-KzBox 'Замер в игре' @('Идёт замер 20 секунд — играйте.') 'Acc' ''
                $Data = Measure-KzInterrupts 20
            } else {
                Show-KzBusy 'Замер 10 секунд — не трогайте мышь и клавиатуру...'
                $Data = Measure-KzInterrupts 10
            }
            $Timer = Get-KzTimerResolution
            $idx = 2
        } catch { Show-KzMessage 'Замер' @((KC 'Bad') + 'Не удалось прочитать счётчики: ' + (KC 'Txt') + $_.Exception.Message + (KC 'R')) 'Bad' }
    }
}
