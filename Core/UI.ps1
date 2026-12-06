# =====================================================================
#  Отрисовка консольного интерфейса: цвета, кадры, списки, диалоги.
#  Кадр рисуется целиком (позиционирование курсора по строкам), поэтому
#  нет мерцания и прокрутки. Работает в conhost и Windows Terminal.
# =====================================================================

$script:KzUi = [pscustomobject]@{
    VT = $false; Alt = $false; Preview = $false; Width = 110; Height = 32
    PreviewOut = (New-Object System.Collections.Generic.List[string])
}

$script:KzPal = @{
    R = '0'; Dim = '38;5;245'; Mute = '38;5;240'; Txt = '38;5;252'; Hi = '1;38;5;231'
    Title = '1;38;5;45'; Acc = '38;5;45'; Key = '38;5;222'; Sel = '48;5;237'
    Ok = '38;5;78'; Warn = '38;5;214'; Bad = '38;5;203'; Info = '38;5;111'; Head = '1;38;5;117'
}

function KC([string]$Name) {
    if ($script:KzUi.VT) { return ([string][char]27 + '[' + $script:KzPal[$Name] + 'm') }
    return ''
}

function Initialize-KzNative {
    if ('KzNative' -as [type]) { return }
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class KzNative {
    [DllImport("kernel32.dll", SetLastError = true)] public static extern IntPtr GetStdHandle(int nStdHandle);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool GetConsoleMode(IntPtr hConsoleHandle, out uint lpMode);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool SetConsoleMode(IntPtr hConsoleHandle, uint dwMode);
    [DllImport("user32.dll", SetLastError = true)] public static extern bool SystemParametersInfo(uint uiAction, uint uiParam, int[] pvParam, uint fWinIni);
    [DllImport("user32.dll", SetLastError = true)] public static extern bool SystemParametersInfo(uint uiAction, uint uiParam, IntPtr pvParam, uint fWinIni);
}
'@
}

function Enable-KzVirtualTerminal {
    try {
        if ([Console]::IsOutputRedirected) { return $false }
        $h = [KzNative]::GetStdHandle(-11)
        $mode = [uint32]0
        if (-not [KzNative]::GetConsoleMode($h, [ref]$mode)) { return $false }
        if (($mode -band 4) -eq 0) { if (-not [KzNative]::SetConsoleMode($h, ($mode -bor 4))) { return $false } }
        return $true
    } catch { return $false }
}

function Initialize-KzConsole {
    Initialize-KzNative
    [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
    $script:KzUi.VT = Enable-KzVirtualTerminal
    try { $Host.UI.RawUI.WindowTitle = "Kazuma Optimizer $script:KzVersion" } catch { }
    try { [Console]::TreatControlCAsInput = $true } catch { }
    Enter-KzAltScreen
}

function Restore-KzConsole {
    Exit-KzAltScreen
    try { [Console]::TreatControlCAsInput = $false } catch { }
    if ($script:KzUi.VT) { [Console]::Write([string][char]27 + '[0m') }
}

function Enter-KzAltScreen {
    if ($script:KzUi.Preview) { return }
    if ($script:KzUi.VT) { [Console]::Write([string][char]27 + '[?1049h' + [char]27 + '[?25l' + [char]27 + '[2J') }
    else { Clear-Host }
    $script:KzUi.Alt = $true
}

function Exit-KzAltScreen {
    if ($script:KzUi.Preview) { return }
    if ($script:KzUi.VT) { [Console]::Write([string][char]27 + '[0m' + [char]27 + '[?25h' + [char]27 + '[?1049l') }
    $script:KzUi.Alt = $false
}

function Update-KzSize {
    if ($script:KzUi.Preview) { return }
    try {
        $script:KzUi.Width = [Math]::Max(70, [Console]::WindowWidth)
        $script:KzUi.Height = [Math]::Max(22, [Console]::WindowHeight)
    } catch { }
}

# ---------------------------------------------------------------------
#  Строки: видимая длина, подгонка по ширине, перенос слов
# ---------------------------------------------------------------------
$script:KzAnsiRe = [regex]'\x1b\[[0-9;?]*[A-Za-z]'

function Get-KzVisLen([string]$s) { return ($script:KzAnsiRe.Replace($s, '')).Length }

function Format-KzFit([string]$s, [int]$w) {
    if ($w -le 0) { return '' }
    $len = Get-KzVisLen $s
    if ($len -le $w) { return $s + (' ' * ($w - $len)) }
    $sb = New-Object System.Text.StringBuilder
    $vis = 0; $i = 0
    while ($i -lt $s.Length -and $vis -lt ($w - 1)) {
        if ($s[$i] -eq [char]27) {
            $m = $script:KzAnsiRe.Match($s, $i)
            if ($m.Success -and $m.Index -eq $i) { [void]$sb.Append($m.Value); $i += $m.Length; continue }
        }
        [void]$sb.Append($s[$i]); $vis++; $i++
    }
    [void]$sb.Append([char]0x2026)
    return $sb.ToString()
}

function Split-KzWrap([string]$Text, [int]$Width) {
    $out = New-Object System.Collections.Generic.List[string]
    if ($Width -lt 10) { $Width = 10 }
    foreach ($para in ([string]$Text -split "`r?`n")) {
        $line = ''
        foreach ($word in ($para -split ' ')) {
            if ($line.Length -eq 0) { $line = $word }
            elseif ($line.Length + 1 + $word.Length -le $Width) { $line += ' ' + $word }
            else { $out.Add($line); $line = $word }
            while ($line.Length -gt $Width) { $out.Add($line.Substring(0, $Width)); $line = $line.Substring($Width) }
        }
        $out.Add($line)
    }
    return , $out.ToArray()
}

function Format-KzRight([string]$Left, [string]$Right, [int]$Width) {
    $room = $Width - (Get-KzVisLen $Left) - 2
    if ($room -lt 8) { return $Left }
    if ((Get-KzVisLen $Right) -gt $room) { $Right = Format-KzFit $Right $room }
    $gap = $Width - (Get-KzVisLen $Left) - (Get-KzVisLen $Right)
    return $Left + (' ' * [Math]::Max(1, $gap)) + $Right
}

# ---------------------------------------------------------------------
#  Кадр
# ---------------------------------------------------------------------
function Write-KzFrame($Lines) {
    $w = $script:KzUi.Width - 1
    $h = $script:KzUi.Height
    if ($script:KzUi.Preview) {
        foreach ($l in $Lines) { $script:KzUi.PreviewOut.Add(((Format-KzFit $l $w).TrimEnd())) }
        $script:KzUi.PreviewOut.Add(('#' * $w))
        return
    }
    $e = [string][char]27
    $sb = New-Object System.Text.StringBuilder
    [void]$sb.Append($e + '[?25l')
    for ($i = 0; $i -lt $h; $i++) {
        $l = if ($i -lt $Lines.Count) { [string]$Lines[$i] } else { '' }
        if ($script:KzUi.VT) { [void]$sb.Append($e + '[' + ($i + 1) + ';1H') }
        [void]$sb.Append((Format-KzFit $l $w))
        if ($script:KzUi.VT) { [void]$sb.Append($e + '[0m') } elseif ($i -lt $h - 1) { [void]$sb.Append("`r`n") }
    }
    if (-not $script:KzUi.VT) { [Console]::SetCursorPosition(0, 0) }
    [Console]::Write($sb.ToString())
}

function Read-KzKey {
    if ($script:KzUi.Preview) { return [pscustomobject]@{ Key = 'Escape'; Char = [char]0 } }
    while ($true) {
        $k = [Console]::ReadKey($true)
        $name = [string]$k.Key
        if ($name -match '^D(\d)$' -or $name -match '^NumPad(\d)$') { return [pscustomobject]@{ Key = 'Digit'; Char = [char]$Matches[1]; Raw = $k } }
        return [pscustomobject]@{ Key = $name; Char = $k.KeyChar; Raw = $k }
    }
}

function Get-KzRule([string]$Text = '') {
    $w = $script:KzUi.Width - 1
    if ($Text) {
        $t = ' ' + $Text + ' '
        $left = [Math]::Max(2, 3)
        return (KC 'Mute') + ([string][char]0x2500 * $left) + (KC 'Dim') + $t + (KC 'Mute') + ([string][char]0x2500 * [Math]::Max(0, $w - $left - (Get-KzVisLen $t))) + (KC 'R')
    }
    return (KC 'Mute') + ([string][char]0x2500 * $w) + (KC 'R')
}

# ---------------------------------------------------------------------
#  Шапка: версия, система, защита
# ---------------------------------------------------------------------
function Get-KzHeaderLines {
    $s = $script:KzSys
    $w = $script:KzUi.Width - 1
    $dot = ' ' + [char]0x00B7 + ' '
    $kind = if ($s.IsLaptop) { 'Ноутбук' } else { 'ПК' }
    $gpu = @($s.Gpus | Where-Object { $_.Vendor -ne 'Intel' } | Select-Object -First 1)
    if ($gpu.Count -eq 0) { $gpu = @($s.Gpus | Select-Object -First 1) }
    $gpuText = if ($gpu.Count -gt 0) { ($gpu[0].Name -replace '^(NVIDIA|AMD|Intel\(R\))\s+', '') + $(if ($gpu[0].Version) { " ($($gpu[0].Version))" }) } else { '' }
    $cpu = ($s.CpuName -replace '\(R\)|\(TM\)|\bCPU\b|Processor|with Radeon.*$|\s+@.*$|\d+-Core|^Intel\s+Core\s+|^AMD\s+|^Intel\s+', '' -replace '\s{2,}', ' ').Trim()
    $gpuText = $gpuText -replace '^GeForce\s+', ''

    $l1 = ' ' + (KC 'Title') + 'KAZUMA OPTIMIZER' + (KC 'Dim') + "  v$($script:KzVersion)" + $dot + 'CS2 / низкие задержки' + (KC 'R')
    $r1 = (KC 'Dim') + $kind + $dot + $cpu + $dot + "$($s.RamGB) ГБ ОЗУ" + ' ' + (KC 'R')

    $mode = if ($s.SafeMode) { (KC 'Warn') + 'Безопасный режим' } else { (KC 'Dim') + 'обычный режим' }
    if ($script:KzMode -eq 'ReadOnly') { $mode = (KC 'Info') + 'предпросмотр (только чтение)' }
    $l2 = ' ' + (KC 'Txt') + "$($s.OsName) $($s.DisplayVersion)" + (KC 'Dim') + " (сборка $($s.Build).$($s.Ubr))" + $dot + $mode + (KC 'R')
    $r2 = if ($gpuText) { (KC 'Dim') + $gpuText + ' ' + (KC 'R') } else { '' }

    $p = Get-KzProtectionInfo
    $fmt = {
        param($label, $val, $badWhen)
        $c = if ($val -in $badWhen) { 'Ok' } else { 'Dim' }
        (KC 'Mute') + $label + ' ' + (KC $c) + $val + (KC 'R')
    }
    $l3 = ' ' + (& $fmt 'Защитник' $p.Defender @('выкл')) + $dot + (& $fmt 'UAC' $p.Uac @('выкл', 'без запросов')) + $dot +
        (& $fmt 'VBS' $p.Vbs @('выкл', 'вкл, HVCI выкл')) + $dot + (& $fmt 'Spectre' $p.Spectre @('выкл')) + $dot + (& $fmt 'Обновления' $p.Updates @('заблокированы', 'вручную'))
    $r3 = if (Test-KzPendingReboot) { (KC 'Warn') + '(!) нужна перезагрузка ' + (KC 'R') } else { '' }

    return @(
        (Format-KzRight $l1 $r1 $w)
        (Format-KzRight $l2 $r2 $w)
        (Format-KzRight $l3 $r3 $w)
        (Get-KzRule)
    )
}

function Get-KzStatusMark($St) {
    switch ($St.State) {
        'Applied' { return (KC 'Ok') + [char]0x25CF + (KC 'R') }
        'Partial' { return (KC 'Warn') + [char]0x25CF + (KC 'R') }
        'NA'      { return (KC 'Mute') + [char]0x00B7 + (KC 'R') }
        'Info'    { return (KC 'Info') + [char]0x00BB + (KC 'R') }
        default   { return (KC 'Dim') + [char]0x25CB + (KC 'R') }
    }
}

function Get-KzStatusColor($St) {
    switch ($St.State) { 'Applied' { 'Ok' } 'Partial' { 'Warn' } 'NA' { 'Mute' } 'Info' { 'Info' } default { 'Dim' } }
}

# ---------------------------------------------------------------------
#  Универсальный список с прокруткой и панелью описания
#  Rows: @{ Text; Detail; Selectable; Hotkey; Data }
#  Возвращает @{ Action = 'Enter'|'Back'|'Space'|'Letter'; Letter; Index; Row }
# ---------------------------------------------------------------------
function Read-KzList {
    param(
        [string[]]$Crumbs,
        [object[]]$Rows,
        [string[]]$Top = @(),
        [string]$Footer = '',
        [int]$Index = 0,
        [int]$DetailLines = 5,
        [string[]]$Letters = @()
    )
    $rows = @($Rows)
    $sel = @(for ($i = 0; $i -lt $rows.Count; $i++) { if ($rows[$i].Selectable -ne $false) { $i } })
    if ($sel.Count -gt 0 -and ($sel -notcontains $Index)) { $Index = $sel[0] }
    $topIdx = 0
    while ($true) {
        Update-KzSize
        $w = $script:KzUi.Width - 1
        $H = $script:KzUi.Height
        $header = Get-KzHeaderLines
        $crumb = ' ' + (KC 'Acc') + (($Crumbs) -join ((KC 'Mute') + ' > ' + (KC 'Acc'))) + (KC 'R')
        $detailN = [Math]::Min($DetailLines, [Math]::Max(2, $H - 16))
        $fixed = $header.Count + 1 + $Top.Count + 1 + $detailN + 1
        $listH = [Math]::Max(3, $H - $fixed)
        $topLines = @($Top)
        if ($H - ($header.Count + 1 + $detailN + 2 + 3) -lt $topLines.Count) {
            $topLines = @($topLines | Select-Object -First ([Math]::Max(0, $H - ($header.Count + 1 + $detailN + 2 + 3))))
            $listH = 3
        }

        if ($Index -lt $topIdx) { $topIdx = $Index }
        if ($Index -ge $topIdx + $listH) { $topIdx = $Index - $listH + 1 }
        if ($topIdx -lt 0) { $topIdx = 0 }
        # Заголовки групп над выбранной строкой не прячем
        if ($topIdx -gt 0 -and $topIdx -eq $Index -and $rows[$topIdx - 1].Selectable -eq $false) { $topIdx-- }

        $lines = New-Object System.Collections.Generic.List[string]
        foreach ($l in $header) { $lines.Add($l) }
        $lines.Add($crumb)
        foreach ($l in $topLines) { $lines.Add($l) }
        $selBg = KC 'Sel'
        $reset = KC 'R'
        for ($i = $topIdx; $i -lt [Math]::Min($rows.Count, $topIdx + $listH); $i++) {
            $r = $rows[$i]
            if ($i -eq $Index) {
                $t = (KC 'Acc') + ' ' + [char]0x25BA + ' ' + $reset + [string]$r.Text
                if ($reset) { $t = $selBg + $t.Replace($reset, $reset + $selBg) }
                $lines.Add((Format-KzFit $t $w) + $reset)
            } else {
                $lines.Add('   ' + [string]$r.Text)
            }
        }
        for ($i = $lines.Count; $i -lt $header.Count + 1 + $topLines.Count + $listH; $i++) { $lines.Add('') }

        $scroll = ''
        if ($rows.Count -gt $listH) {
            $pos = [Array]::IndexOf($sel, $Index) + 1
            $scroll = "$pos/$($sel.Count)" + $(if ($topIdx -gt 0) { ' ' + [char]0x2191 }) + $(if ($topIdx + $listH -lt $rows.Count) { ' ' + [char]0x2193 })
        }
        $lines.Add((Get-KzRule $scroll))
        $detail = @()
        if ($rows.Count -gt 0 -and $Index -lt $rows.Count -and $rows[$Index].Detail) {
            foreach ($d in @($rows[$Index].Detail)) {
                if ($d -match '\x1b') { $detail += $d }
                else { foreach ($x in (Split-KzWrap $d ($w - 2))) { $detail += (KC 'Txt') + $x + $reset } }
            }
        }
        if ($detail.Count -gt $detailN) { $detail = @($detail | Select-Object -First $detailN); $detail[$detailN - 1] = (Format-KzFit $detail[$detailN - 1] ($w - 3)) }
        foreach ($d in $detail) { $lines.Add(' ' + $d) }
        for ($i = $detail.Count; $i -lt $detailN; $i++) { $lines.Add('') }
        $lines.Add(' ' + (KC 'Dim') + $Footer + $reset)
        Write-KzFrame $lines

        $k = Read-KzKey
        $cur = [Array]::IndexOf($sel, $Index)
        switch ($k.Key) {
            'UpArrow'   { if ($cur -gt 0) { $Index = $sel[$cur - 1] } elseif ($sel.Count) { $Index = $sel[$sel.Count - 1] }; continue }
            'DownArrow' { if ($cur -lt $sel.Count - 1) { $Index = $sel[$cur + 1] } elseif ($sel.Count) { $Index = $sel[0] }; continue }
            'PageUp'    { $Index = $sel[[Math]::Max(0, $cur - $listH)]; continue }
            'PageDown'  { $Index = $sel[[Math]::Min($sel.Count - 1, $cur + $listH)]; continue }
            'Home'      { $Index = $sel[0]; continue }
            'End'       { $Index = $sel[$sel.Count - 1]; continue }
            'Enter'     { return [pscustomobject]@{ Action = 'Enter'; Index = $Index; Row = $rows[$Index] } }
            'RightArrow' { return [pscustomobject]@{ Action = 'Enter'; Index = $Index; Row = $rows[$Index] } }
            'Escape'    { return [pscustomobject]@{ Action = 'Back'; Index = $Index; Row = $null } }
            'Backspace' { return [pscustomobject]@{ Action = 'Back'; Index = $Index; Row = $null } }
            'LeftArrow' { return [pscustomobject]@{ Action = 'Back'; Index = $Index; Row = $null } }
            'Spacebar'  { return [pscustomobject]@{ Action = 'Space'; Index = $Index; Row = $rows[$Index] } }
            'Digit' {
                for ($i = 0; $i -lt $rows.Count; $i++) {
                    if ($rows[$i].Hotkey -and [string]$rows[$i].Hotkey -eq [string]$k.Char) { return [pscustomobject]@{ Action = 'Enter'; Index = $i; Row = $rows[$i] } }
                }
                continue
            }
            default {
                if ($Letters -contains $k.Key) { return [pscustomobject]@{ Action = 'Letter'; Letter = $k.Key; Index = $Index; Row = $rows[$Index] } }
                if ($k.Key -eq 'C' -and $k.Raw -and ($k.Raw.Modifiers -band [ConsoleModifiers]::Control)) { return [pscustomobject]@{ Action = 'Back'; Index = $Index; Row = $null } }
            }
        }
    }
}

# ---------------------------------------------------------------------
#  Диалоги
# ---------------------------------------------------------------------
function Get-KzBoxLines([string]$Title, [string[]]$Body, [string]$Color = 'Acc', [string]$Hint = '') {
    $w = $script:KzUi.Width - 1
    $bw = [Math]::Min($w - 6, 96)
    $inner = $bw - 4
    $content = New-Object System.Collections.Generic.List[string]
    foreach ($b in $Body) {
        if ($b -match '\x1b') { $content.Add($b) } else { foreach ($x in (Split-KzWrap $b $inner)) { $content.Add((KC 'Txt') + $x + (KC 'R')) } }
    }
    $pad = ' ' * [Math]::Max(0, [int](($w - $bw) / 2))
    $h = [string][char]0x2500
    $v = (KC $Color) + [char]0x2502 + (KC 'R')
    $out = New-Object System.Collections.Generic.List[string]
    $t = ' ' + $Title + ' '
    $out.Add($pad + (KC $Color) + [char]0x250C + $h + (KC 'Hi') + $t + (KC $Color) + ($h * [Math]::Max(0, $bw - 3 - (Get-KzVisLen $t))) + [char]0x2510 + (KC 'R'))
    $out.Add($pad + $v + (' ' * ($bw - 2)) + $v)
    foreach ($c in $content) { $out.Add($pad + $v + ' ' + (Format-KzFit $c ($bw - 4)) + ' ' + $v) }
    $out.Add($pad + $v + (' ' * ($bw - 2)) + $v)
    if ($Hint) { $out.Add($pad + $v + ' ' + (Format-KzFit ((KC 'Dim') + $Hint + (KC 'R')) ($bw - 4)) + ' ' + $v) }
    $out.Add($pad + (KC $Color) + [char]0x2514 + ($h * ($bw - 2)) + [char]0x2518 + (KC 'R'))
    return , $out.ToArray()
}

function Show-KzBox([string]$Title, [string[]]$Body, [string]$Color = 'Acc', [string]$Hint = 'Нажмите любую клавишу') {
    Update-KzSize
    $lines = New-Object System.Collections.Generic.List[string]
    foreach ($l in (Get-KzHeaderLines)) { $lines.Add($l) }
    $box = Get-KzBoxLines $Title $Body $Color $Hint
    $space = $script:KzUi.Height - $lines.Count - $box.Count
    for ($i = 0; $i -lt [Math]::Max(1, [int]($space / 3)); $i++) { $lines.Add('') }
    foreach ($b in $box) { $lines.Add($b) }
    Write-KzFrame $lines
}

function Show-KzMessage([string]$Title, [string[]]$Body, [string]$Color = 'Acc') {
    Show-KzBox $Title $Body $Color 'Нажмите любую клавишу, чтобы продолжить'
    [void](Read-KzKey)
}

function Read-KzConfirm([string]$Title, [string[]]$Body, [string]$Color = 'Warn') {
    Show-KzBox $Title $Body $Color 'Enter или Y — да     Esc или N — нет'
    while ($true) {
        $k = Read-KzKey
        if ($k.Key -in @('Enter', 'Y')) { return $true }
        if ($k.Key -in @('Escape', 'N', 'Backspace')) { return $false }
    }
}

function Show-KzBusy([string]$Text) {
    Show-KzBox 'Подождите' @($Text) 'Acc' ''
}

# Выполнение в обычном экране консоли: вывод скриптов и их вопросы видны пользователю
function Invoke-KzConsoleTask([string]$Title, [scriptblock]$Body, [switch]$NoPause) {
    if ($script:KzUi.Preview) { return }
    Exit-KzAltScreen
    try { [Console]::TreatControlCAsInput = $false } catch { }
    Clear-Host
    Write-Host ''
    Write-Host ("  " + $Title) -ForegroundColor Cyan
    Write-Host ("  " + ([string][char]0x2500 * [Math]::Min(80, $script:KzUi.Width - 4))) -ForegroundColor DarkGray
    Write-Host ''
    $result = $null
    try { $result = & $Body }
    catch { Write-Host "  Ошибка: $($_.Exception.Message)" -ForegroundColor Red }
    if (-not $NoPause) {
        Write-Host ''
        Write-Host '  Нажмите любую клавишу, чтобы вернуться в меню...' -ForegroundColor DarkGray
        try { [Console]::TreatControlCAsInput = $true } catch { }
        [void][Console]::ReadKey($true)
    }
    try { [Console]::TreatControlCAsInput = $true } catch { }
    Enter-KzAltScreen
    return $result
}
