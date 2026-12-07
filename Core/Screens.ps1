# =====================================================================
#  Экраны меню
# =====================================================================

$script:KzDot = ' ' + [char]0x00B7 + ' '

function Get-KzSectionTweaks([string]$SectionId) { @($script:KzTweaks | Where-Object { $_.Section -eq $SectionId }) }

function Get-KzSectionCounts([string]$SectionId) {
    $all = @(Get-KzSectionTweaks $SectionId | Where-Object { $_.Kind -eq 'Tweak' })
    $applied = 0; $na = 0
    foreach ($t in $all) {
        $st = Get-KzStatus $t
        if ($st.State -eq 'Applied') { $applied++ } elseif ($st.State -eq 'NA') { $na++ }
    }
    [pscustomobject]@{ Applied = $applied; Total = $all.Count - $na }
}

function Get-KzTagText($Tweak) {
    $parts = @()
    foreach ($tag in @($Tweak.Tags)) {
        switch ($tag) {
            'Защита' { $parts += (KC 'Warn') + 'снижает защиту' + (KC 'R') }
            'Необратимо' { $parts += (KC 'Bad') + 'без отката' + (KC 'R') }
            default { $parts += (KC 'Dim') + $tag + (KC 'R') }
        }
    }
    return ($parts -join $script:KzDot)
}

function Get-KzImpactText($Tweak) {
    switch ($Tweak.Impact) {
        'Высокое' { (KC 'Ok') + 'высокое' + (KC 'R') }
        'Среднее' { (KC 'Acc') + 'среднее' + (KC 'R') }
        'Низкое'  { (KC 'Dim') + 'низкое' + (KC 'R') }
        default   { '' }
    }
}

# ---------------------------------------------------------------------
#  Главное меню
# ---------------------------------------------------------------------
function Show-KzMainMenu {
    $idx = 0
    $resume = Get-KzFlag 'ResumeScreen'
    if ($resume -and $script:KzSys.SafeMode) {
        $t = Get-KzTweak $resume
        if ($t) { Show-KzTweak $t @('Главное меню', 'Защита и обновления') }
    }
    while ($true) {
        $rows = @()
        $w = $script:KzUi.Width
        $nameW = [Math]::Min(40, [Math]::Max(28, $w - 60))
        $rows += [pscustomobject]@{ Hotkey = '1'; Data = 'profiles'
            Text = (KC 'Key') + '1  ' + (KC 'Hi') + 'Быстрая настройка (профили)'.PadRight($nameW) + (KC 'Dim') + 'База LLC / Максимум — одной кнопкой' + (KC 'R')
            Detail = @('Применить набор твиков одной кнопкой с предпросмотром и галочками. «База LLC» — всё, что автор LOW LATENCY CORP рекомендует в видео, совместимо с Faceit. «Максимум» — плюс твики, которые дают ещё немного FPS ценой защиты.') }
        $n = 2
        foreach ($sec in $script:KzSections) {
            $c = Get-KzSectionCounts $sec.Id
            $count = if ($c.Total -gt 0) { (KC 'Dim') + 'применено ' + (KC $(if ($c.Applied -eq $c.Total) { 'Ok' } elseif ($c.Applied -gt 0) { 'Acc' } else { 'Dim' })) + "$($c.Applied) из $($c.Total)" + (KC 'R') } else { (KC 'Dim') + 'инструменты' + (KC 'R') }
            $rows += [pscustomobject]@{ Hotkey = [string]$n; Data = $sec
                Text = (KC 'Key') + "$n  " + (KC 'Txt') + $sec.Title.PadRight($nameW) + $count
                Detail = @($sec.Description) }
            $n++
        }
        $rows += [pscustomobject]@{ Hotkey = '9'; Data = 'diag'
            Text = (KC 'Key') + '9  ' + (KC 'Txt') + 'Диагностика системы'.PadRight($nameW) + (KC 'Dim') + 'что уже настроено и что мешает' + (KC 'R')
            Detail = @('Версия Windows, память (XMP/EXPO, каналы), видеокарта (линия PCIe, Resizable BAR), частота монитора и к чему он подключён, диск с игрой, план питания, HAGS, FSE и режим экрана CS2, таймер, MMCSS, сеть (скорость кабеля, Wi-Fi, сторонние фильтры), VBS/HVCI, гипервизор, оверлеи, подсветка и программы-«плацебо» в фоне. M — замер прерываний и DPC по ядрам.') }
        $rows += [pscustomobject]@{ Hotkey = '0'; Data = 'rollback'
            Text = (KC 'Key') + '0  ' + (KC 'Txt') + 'Откат изменений и журнал'.PadRight($nameW) + (KC 'Dim') + "сохранено состояний: $($script:KzState.Records.Count)" + (KC 'R')
            Detail = @('Все применённые твики с исходными значениями, сохранёнными до изменения. Можно откатить любой твик или всё сразу. Здесь же журнал действий.') }

        $r = Read-KzList -Crumbs @('Главное меню') -Rows $rows -Index $idx -DetailLines 4 `
            -Footer ("$([char]0x2191)$([char]0x2193) выбор" + $script:KzDot + 'Enter открыть' + $script:KzDot + 'цифра — быстрый переход' + $script:KzDot + 'Esc выход')
        $idx = $r.Index
        if ($r.Action -eq 'Back') {
            if (Confirm-KzExit) { return }
            continue
        }
        if ($r.Action -ne 'Enter' -or -not $r.Row) { continue }
        switch ($r.Row.Data) {
            'profiles' { Show-KzProfiles }
            'diag' { Show-KzDiagnostics }
            'rollback' { Show-KzRollback }
            default { Show-KzSection $r.Row.Data }
        }
        if ($script:KzUi.Preview) { return }
    }
}

function Confirm-KzExit {
    if ($script:KzUi.Preview) { return $true }
    if (Test-KzPendingReboot) {
        Show-KzBox 'Выход' @('Часть изменений вступит в силу только после перезагрузки.', '', 'R — перезагрузить сейчас', 'Enter — выйти без перезагрузки', 'Esc — вернуться в меню') 'Warn' ''
        while ($true) {
            $k = Read-KzKey
            if ($k.Key -eq 'R') { Invoke-KzReboot; return $true }
            if ($k.Key -eq 'Enter') { return $true }
            if ($k.Key -eq 'Escape') { return $false }
        }
    }
    return $true
}

function Invoke-KzReboot {
    Write-KzLog 'Перезагрузка по запросу пользователя' 'INFO'
    [void](Invoke-KzExternal 'shutdown.exe' @('/r', '/t', '5', '/c', 'Kazuma Optimizer: перезагрузка для применения настроек'))
    Show-KzBox 'Перезагрузка' @('Компьютер перезагрузится через 5 секунд.') 'Warn' ''
}

# ---------------------------------------------------------------------
#  Раздел
# ---------------------------------------------------------------------
function Get-KzTweakRow($t, [int]$TitleWidth) {
    $st = Get-KzStatus $t
    $title = $t.Title
    $titleColor = if ($st.State -eq 'NA') { 'Mute' } else { 'Txt' }
    $flag = if (@($t.Tags) -contains 'Защита') { (KC 'Warn') + '!' } elseif (@($t.Tags) -contains 'Необратимо') { (KC 'Bad') + '!' } else { ' ' }
    $statusTxt = (KC (Get-KzStatusColor $st)) + ([string]$st.Text) + (KC 'R')
    $text = (Get-KzStatusMark $st) + ' ' + (KC $titleColor) + (Format-KzFit $title $TitleWidth) + $flag + ' ' + (Format-KzFit $statusTxt 22) + ' ' + (Get-KzImpactText $t)
    $detail = @()
    $meta = @()
    $meta += (KC 'Dim') + 'Сейчас: ' + (KC (Get-KzStatusColor $st)) + $st.Text + (KC 'R')
    if ($t.Impact) { $meta += (KC 'Dim') + 'влияние: ' + (Get-KzImpactText $t) }
    if ($t.Reboot) { $meta += (KC 'Dim') + 'действует после перезагрузки' + (KC 'R') }
    $tags = Get-KzTagText $t
    if ($tags) { $meta += $tags }
    $detail += ($meta -join $script:KzDot)
    $detail += [string]$t.Description
    return [pscustomobject]@{ Text = $text; Detail = $detail; Data = $t }
}

function Show-KzSection($Sec) {
    $idx = 0
    while ($true) {
        $titleW = [Math]::Max(30, $script:KzUi.Width - 52)
        $rows = @(Get-KzSectionTweaks $Sec.Id | ForEach-Object { Get-KzTweakRow $_ $titleW })
        $r = Read-KzList -Crumbs @('Главное меню', $Sec.Title) -Rows $rows -Index $idx -DetailLines 6 `
            -Footer ("Enter — открыть" + $script:KzDot + 'Esc — назад' + $script:KzDot + (KC 'Ok') + [char]0x25CF + (KC 'Dim') + ' применено  ' + (KC 'Warn') + [char]0x25CF + (KC 'Dim') + ' частично  ' + [char]0x25CB + ' по умолчанию  ' + (KC 'Warn') + '!' + (KC 'Dim') + ' снижает защиту')
        $idx = $r.Index
        if ($r.Action -eq 'Back') { return }
        if ($r.Action -eq 'Enter' -and $r.Row) { Show-KzTweak $r.Row.Data @('Главное меню', $Sec.Title) }
        if ($script:KzUi.Preview) { return }
    }
}

# ---------------------------------------------------------------------
#  Карточка твика
# ---------------------------------------------------------------------
function Format-KzEntryLine($e) {
    $loc = (Get-KzRegLocation $e.Path).Display
    if (Test-KzDeleteMarker $e.Value) { return (KC 'Dim') + $loc + '\' + (KC 'Txt') + $e.Name + (KC 'Bad') + '  удалить' + (KC 'R') }
    return (KC 'Dim') + $loc + '\' + (KC 'Txt') + $e.Name + (KC 'Dim') + ' = ' + (KC 'Acc') + (Format-KzValue $e.Type $e.Value) + (KC 'R')
}

function Get-KzEntriesDetail($Entries, [string]$Intro) {
    $list = @($Entries)
    $out = @()
    if ($Intro) { $out += $Intro }
    if ($list.Count -eq 0) { return $out }
    $out += (KC 'Dim') + 'Что изменится в реестре:' + (KC 'R')
    foreach ($e in ($list | Select-Object -First 12)) { $out += '  ' + (Format-KzEntryLine $e) }
    if ($list.Count -gt 12) { $out += (KC 'Dim') + "  ... и ещё $($list.Count - 12)" + (KC 'R') }
    return $out
}

function Show-KzTweak($t, [string[]]$Crumbs) {
    if ($t.Screen) { & $t.Screen; return }
    $idx = 0
    while ($true) {
        $w = $script:KzUi.Width - 1
        $st = Get-KzStatus $t
        $top = @()
        $top += ''
        $top += '  ' + (KC 'Hi') + $t.Title + (KC 'R')
        $meta = @((KC 'Dim') + 'Сейчас: ' + (Get-KzStatusMark $st) + ' ' + (KC (Get-KzStatusColor $st)) + $st.Text + (KC 'R'))
        if ($t.Impact) { $meta += (KC 'Dim') + 'влияние на игру: ' + (Get-KzImpactText $t) }
        if ($t.Reboot) { $meta += (KC 'Dim') + 'действует после перезагрузки' + (KC 'R') }
        $tags = Get-KzTagText $t
        if ($tags) { $meta += $tags }
        $top += '  ' + ($meta -join $script:KzDot)
        $top += ''
        foreach ($l in (Split-KzWrap $t.Description ($w - 4))) { $top += '  ' + (KC 'Txt') + $l + (KC 'R') }
        if ($t.Note) {
            $note = ''
            try { $note = [string](& $t.Note) } catch { $note = '' }
            if ($note) { foreach ($l in (Split-KzWrap $note ($w - 4))) { $top += '  ' + (KC 'Info') + $l + (KC 'R') } }
        }
        $top += ''
        $top += '  ' + (KC 'Head') + 'Действия' + (KC 'R')

        $rows = @()
        $req = Test-KzRequirements $t
        if (-not $req.Ok) {
            $rows += [pscustomobject]@{ Text = (KC 'Mute') + "Недоступно: $($req.Reason)" + (KC 'R'); Selectable = $false; Data = $null }
        } elseif ($t.Choices.Count -gt 0) {
            foreach ($c in $t.Choices) {
                $avail = $true; $why = ''
                if ($c.Requires) {
                    $rq = Test-KzRequirements ([pscustomobject]@{ Requires = @($c.Requires) })
                    $avail = $rq.Ok; $why = $rq.Reason
                }
                $verb = if ($t.Kind -eq 'Tweak') { 'Применить: ' } else { '' }
                $txt = $verb + $c.Label
                $mark = if ($st.Choice -and $st.Choice -eq $c.Key) { (KC 'Ok') + '  ' + [char]0x25CF + ' сейчас' + (KC 'R') } else { '' }
                $recTxt = if ($c.Recommended) { (KC 'Ok') + '  рекомендуется' + (KC 'R') } else { '' }
                if (-not $avail) {
                    $rows += [pscustomobject]@{ Text = (KC 'Mute') + $txt + "  ($why)" + (KC 'R'); Selectable = $false; Data = $null }
                    continue
                }
                $detail = Get-KzEntriesDetail $c.Registry ''
                if (@($detail).Count -eq 0) { $detail = @($c.Label) }
                $rows += [pscustomobject]@{ Text = (KC 'Txt') + $txt + $recTxt + $mark; Detail = $detail; Data = @{ Op = 'apply'; Choice = $c.Key } }
            }
        } else {
            $label = switch ($t.Kind) { 'Action' { 'Выполнить' } 'Tool' { 'Запустить' } default { 'Применить' } }
            $rows += [pscustomobject]@{ Text = (KC 'Txt') + $label + (KC 'R'); Detail = (Get-KzEntriesDetail $t.Registry ''); Data = @{ Op = 'apply'; Choice = $null } }
        }
        if ((Test-KzCanRevert $t) -and $req.Ok) {
            $rec = Get-KzRecord $t.Id
            $d = if ($rec) {
                $when = ''
                try { $when = ([datetime]$rec.AppliedAt).ToString('dd.MM.yyyy HH:mm') } catch { }
                "Вернёт значения, сохранённые перед первым применением ($when): реестр, службы, задачи, загрузчик."
            } else { 'Исходные значения не сохранялись (твик применялся вручную или старой версией) — будут выставлены значения Windows по умолчанию.' }
            $rows += [pscustomobject]@{ Text = (KC 'Warn') + 'Откатить к исходному' + (KC 'R'); Detail = @($d); Data = @{ Op = 'revert' } }
        }
        $rows += [pscustomobject]@{ Text = (KC 'Dim') + 'Назад' + (KC 'R'); Detail = @(); Data = @{ Op = 'back' } }

        $r = Read-KzList -Crumbs ($Crumbs + @($t.Title)) -Rows $rows -Top $top -Index $idx -DetailLines 6 -Footer ('Enter — выполнить' + $script:KzDot + 'Esc — назад')
        $idx = $r.Index
        if ($r.Action -eq 'Back' -or -not $r.Row -or -not $r.Row.Data) { return }
        if ($r.Action -ne 'Enter') { continue }
        switch ($r.Row.Data.Op) {
            'back' { return }
            'apply' { Invoke-KzTweakUi $t $r.Row.Data.Choice }
            'revert' { Invoke-KzRevertUi $t }
        }
        if ($script:KzUi.Preview) { return }
    }
}

function Get-KzRebootNotice {
    if ($script:KzRebootNow) { return @('', (KC 'Warn') + 'Нужна перезагрузка прямо сейчас — нажмите R.' + (KC 'R')) }
    if ($script:KzRebootNeeded) { return @('', (KC 'Warn') + 'Изменения вступят в силу после перезагрузки.' + (KC 'R')) }
    return @()
}

function Complete-KzAfterChange {
    if ($script:KzExplorerPending -and $script:KzMode -eq 'Live') {
        Show-KzBusy 'Перезапуск Проводника...'
        Restart-KzExplorer
    }
}

function Show-KzResult($Res, [string]$Title) {
    if ($script:KzRebootNow) {
        $body = @($Res.Message, '', 'Для продолжения нужна перезагрузка.', '', 'R — перезагрузить сейчас     Esc — позже')
        Show-KzBox $Title $body 'Warn' ''
        while ($true) {
            $k = Read-KzKey
            if ($k.Key -eq 'R') { Invoke-KzReboot; $script:KzRebootNow = $false; return }
            if ($k.Key -in @('Escape', 'Enter')) { $script:KzRebootNow = $false; return }
        }
    }
    if ($Res.Ok) { Show-KzMessage $Title (@((KC 'Ok') + $Res.Message + (KC 'R')) + (Get-KzRebootNotice)) 'Ok' }
    else { Show-KzMessage $Title @((KC 'Bad') + 'Ошибка: ' + (KC 'Txt') + $Res.Message + (KC 'R'), '', (KC 'Dim') + 'Подробности — в журнале (Откат изменений и журнал).' + (KC 'R')) 'Bad' }
}

function Invoke-KzTweakUi($t, [string]$Choice) {
    if ($script:KzUi.Preview) { return }
    if (@($t.Tags) -contains 'Необратимо') {
        if (-not (Read-KzConfirm 'Подтверждение' @($t.Title, '', 'Это действие нельзя откатить из оптимизатора. Продолжить?'))) { return }
    }
    $c = Get-KzChoice $t $Choice
    $title = if ($c) { $c.Label } else { $t.Title }
    if ($t.Kind -eq 'Tweak') {
        Show-KzBusy "Применение: $title"
        $res = Invoke-KzApply $t $Choice
    } else {
        $res = Invoke-KzConsoleTask $title { Invoke-KzApply $t $Choice } -NoPause:($false)
        if (-not $res) { $res = [pscustomobject]@{ Ok = $true; Message = 'Готово' } }
    }
    Complete-KzAfterChange
    if ($t.Kind -ne 'Tweak' -and $res.Ok -and -not $script:KzRebootNow) { return }
    Show-KzResult $res $t.Title
}

function Invoke-KzRevertUi($t) {
    if ($script:KzUi.Preview) { return }
    if (-not (Read-KzConfirm 'Откат' @("Откатить «$($t.Title)»?"))) { return }
    Show-KzBusy "Откат: $($t.Title)"
    $res = Invoke-KzRevert $t
    Complete-KzAfterChange
    Show-KzResult $res 'Откат'
}

# ---------------------------------------------------------------------
#  Профили
# ---------------------------------------------------------------------
function Show-KzProfiles {
    $idx = 0
    while ($true) {
        $rows = @($script:KzProfiles | ForEach-Object {
                [pscustomobject]@{ Text = (KC 'Hi') + $_.Title + (KC 'Dim') + "   $(@($_.Items).Count) пунктов" + (KC 'R'); Detail = @($_.Description); Data = $_ }
            })
        $r = Read-KzList -Crumbs @('Главное меню', 'Быстрая настройка') -Rows $rows -Index $idx -DetailLines 8 -Footer ('Enter — выбрать пункты и применить' + $script:KzDot + 'Esc — назад')
        $idx = $r.Index
        if ($r.Action -eq 'Back') { return }
        if ($r.Action -eq 'Enter' -and $r.Row) { Show-KzProfileChecklist $r.Row.Data }
        if ($script:KzUi.Preview) { return }
    }
}

function Show-KzProfileChecklist($Prof) {
    $items = @()
    foreach ($it in @($Prof.Items)) {
        $t = Get-KzTweak $it.Id
        if (-not $t) { continue }
        $on = -not $it.Off
        if ((Test-KzRequirements $t).Ok -eq $false) { $on = $false }
        if ($on -and $it.When) { try { $on = [bool](& $it.When) } catch { $on = $false } }
        $secOrder = [Array]::IndexOf(@($script:KzSections | ForEach-Object { $_.Id }), $t.Section)
        $items += [pscustomobject]@{ Tweak = $t; Choice = $it.Choice; On = $on; Order = $secOrder * 1000 + $items.Count }
    }
    # Показываем и применяем по разделам (внутри раздела — в порядке профиля)
    $items = @($items | Sort-Object Order)
    $idx = 0
    while ($true) {
        $titleW = [Math]::Max(28, $script:KzUi.Width - 62)
        $rows = @()
        $lastSec = $null
        for ($i = 0; $i -lt $items.Count; $i++) {
            $it = $items[$i]
            $t = $it.Tweak
            if ($t.Section -ne $lastSec) {
                $secTitle = ($script:KzSections | Where-Object { $_.Id -eq $t.Section } | Select-Object -First 1).Title
                $rows += [pscustomobject]@{ Text = (KC 'Head') + $secTitle + (KC 'R'); Selectable = $false; Data = $null }
                $lastSec = $t.Section
            }
            $st = Get-KzStatus $t
            $na = $st.State -eq 'NA'
            $box = if ($na) { (KC 'Mute') + '[-]' } elseif ($it.On) { (KC 'Ok') + '[x]' } else { (KC 'Dim') + '[ ]' }
            $c = Get-KzChoice $t $it.Choice
            $choiceTxt = if ($c) { if ($c.Short) { $c.Short } else { $c.Label } } else { '' }
            $already = ($st.State -eq 'Applied' -and ((-not $it.Choice) -or $st.Choice -eq $it.Choice))
            $right = if ($na) { (KC 'Mute') + $st.Text } elseif ($already) { (KC 'Ok') + 'уже применено' } else { (KC 'Dim') + 'сейчас: ' + $st.Text }
            $text = $box + ' ' + (KC $(if ($na) { 'Mute' } else { 'Txt' })) + (Format-KzFit $t.Title $titleW) + ' ' + (KC 'Acc') + (Format-KzFit $choiceTxt 16) + ' ' + $right + (KC 'R')
            $rows += [pscustomobject]@{ Text = $text; Detail = @([string]$t.Description); Data = $i }
        }
        $count = @($items | Where-Object { $_.On }).Count
        $r = Read-KzList -Crumbs @('Главное меню', 'Быстрая настройка', $Prof.Title) -Rows $rows -Index $idx -DetailLines 5 -Letters @('A', 'N') `
            -Footer ("Пробел — отметить" + $script:KzDot + 'A — все' + $script:KzDot + 'N — ничего' + $script:KzDot + "Enter — применить отмеченные ($count)" + $script:KzDot + 'Esc — назад')
        $idx = $r.Index
        switch ($r.Action) {
            'Back' { return }
            'Space' { if ($null -ne $r.Row.Data -and (Get-KzStatus $items[$r.Row.Data].Tweak).State -ne 'NA') { $items[$r.Row.Data].On = -not $items[$r.Row.Data].On } }
            'Letter' {
                foreach ($it in $items) { if ((Get-KzStatus $it.Tweak).State -ne 'NA') { $it.On = ($r.Letter -eq 'A') } }
            }
            'Enter' {
                $sel = @($items | Where-Object { $_.On })
                if ($sel.Count -eq 0) { Show-KzMessage 'Профиль' @('Ничего не отмечено.'); continue }
                $body = @("Будет применено пунктов: $($sel.Count).", '', 'Перед применением создаётся точка восстановления (если включена защита системы). Исходные значения каждого твика сохраняются — любой можно откатить в разделе «Откат изменений».', '', 'Скрипты обновлений и драйверов выводят свой журнал — это нормально.')
                if (Read-KzConfirm $Prof.Title $body 'Acc') { Invoke-KzProfileRun $Prof $sel; return }
            }
        }
        if ($script:KzUi.Preview) { return }
    }
}

function Invoke-KzProfileRun($Prof, $Items) {
    $results = New-Object System.Collections.Generic.List[object]
    [void](Invoke-KzConsoleTask "Профиль: $($Prof.Title)" {
            Write-Host '  Точка восстановления...' -ForegroundColor DarkGray -NoNewline
            try {
                Invoke-KzAction 'Точка восстановления' { Checkpoint-Computer -Description 'Kazuma Optimizer' -RestorePointType 'MODIFY_SETTINGS' -ErrorAction Stop }
                Write-Host ' создана' -ForegroundColor Green
            } catch { Write-Host ' не создана (защита системы выключена или точка уже создавалась сегодня)' -ForegroundColor DarkYellow }
            Write-Host ''
            $n = 0
            foreach ($it in $Items) {
                $n++
                $c = Get-KzChoice $it.Tweak $it.Choice
                $label = $it.Tweak.Title + $(if ($c) { " — $($c.Short)" })
                Write-Host ("  [{0}/{1}] {2}" -f $n, $Items.Count, $label) -ForegroundColor Cyan
                $res = Invoke-KzApply $it.Tweak $it.Choice
                $results.Add($res)
                if ($res.Ok) { Write-Host "         готово" -ForegroundColor Green }
                else { Write-Host "         $($res.Message)" -ForegroundColor Red }
            }
            if ($script:KzExplorerPending) { Write-Host ''; Write-Host '  Перезапуск Проводника...' -ForegroundColor DarkGray; Restart-KzExplorer }
            $ok = @($results | Where-Object { $_.Ok }).Count
            Write-Host ''
            Write-Host ("  Применено: {0} из {1}" -f $ok, $results.Count) -ForegroundColor $(if ($ok -eq $results.Count) { 'Green' } else { 'Yellow' })
            $manual = @($Prof.Manual | ForEach-Object { Get-KzTweak $_ } | Where-Object { $_ -and (Test-KzRequirements $_).Ok })
            if ($manual.Count -gt 0) {
                Write-Host ''
                Write-Host '  Дальше вручную (в соответствующих разделах меню):' -ForegroundColor Yellow
                foreach ($m in $manual) { Write-Host "   - $($m.Title)" -ForegroundColor Gray }
                Write-Host '   - Проверьте XMP/EXPO в BIOS и подключите мышь и клавиатуру к USB-портам процессора (см. Диагностику)' -ForegroundColor Gray
            }
        })
    if (Test-KzPendingReboot) {
        Show-KzBox 'Профиль применён' @('Для вступления изменений в силу перезагрузите компьютер.', '', 'R — перезагрузить сейчас     Esc — позже') 'Warn' ''
        while ($true) {
            $k = Read-KzKey
            if ($k.Key -eq 'R') { Invoke-KzReboot; break }
            if ($k.Key -in @('Escape', 'Enter')) { break }
        }
    }
}

# ---------------------------------------------------------------------
#  Откат и журнал
# ---------------------------------------------------------------------
function Show-KzRollback {
    $idx = 0
    while ($true) {
        $rows = @()
        $recs = @($script:KzState.Records.Values | Sort-Object { $_.AppliedAt } -Descending)
        foreach ($rec in $recs) {
            $t = Get-KzTweak $rec.Id
            if (-not $t) { continue }
            $when = ''
            try { $when = ([datetime]$rec.AppliedAt).ToString('dd.MM.yyyy HH:mm') } catch { }
            $c = Get-KzChoice $t $rec.Choice
            $choiceTxt = if ($c) { $c.Short } else { '' }
            $n = @($rec.Registry).Count + @($rec.Services).Count + @($rec.Tasks).Count + @($rec.Bcd).Count + @($rec.DeletedKeys).Count
            $rows += [pscustomobject]@{
                Text = (KC 'Txt') + (Format-KzFit $t.Title ([Math]::Max(30, $script:KzUi.Width - 50))) + ' ' + (KC 'Acc') + (Format-KzFit ([string]$choiceTxt) 14) + (KC 'Dim') + " $when" + (KC 'R')
                Detail = @("Сохранено исходных значений: $n (реестр, службы, задачи, загрузчик). Enter — откатить этот твик.")
                Data = $t
            }
        }
        if ($rows.Count -eq 0) { $rows += [pscustomobject]@{ Text = (KC 'Dim') + 'Резервных копий пока нет — твики ещё не применялись.' + (KC 'R'); Selectable = $false } }
        $rows += [pscustomobject]@{ Text = (KC 'Info') + 'Журнал действий' + (KC 'R'); Detail = @('Последние записи журнала: что и когда было изменено.'); Data = 'log' }
        $rows += [pscustomobject]@{ Text = (KC 'Info') + 'Открыть папку с журналами и резервными копиями' + (KC 'R'); Detail = @($script:KzDataDir); Data = 'folder' }
        $r = Read-KzList -Crumbs @('Главное меню', 'Откат изменений') -Rows $rows -Index $idx -DetailLines 3 -Letters @('A') `
            -Footer ('Enter — откатить / открыть' + $script:KzDot + 'A — откатить всё' + $script:KzDot + 'Esc — назад')
        $idx = $r.Index
        if ($r.Action -eq 'Back') { return }
        if ($r.Action -eq 'Letter' -and $r.Letter -eq 'A') {
            if ($recs.Count -eq 0) { continue }
            if (Read-KzConfirm 'Откатить всё' @("Откатить все применённые твики ($($recs.Count))? Будут возвращены исходные значения.")) {
                $res = Invoke-KzConsoleTask 'Откат всех изменений' {
                    foreach ($rec in $recs) {
                        $t = Get-KzTweak $rec.Id
                        if (-not $t) { continue }
                        Write-Host "  $($t.Title)" -ForegroundColor Cyan
                        $x = Invoke-KzRevert $t
                        if ($x.Ok) { Write-Host '      готово' -ForegroundColor Green } else { Write-Host "      $($x.Message)" -ForegroundColor Red }
                    }
                    if ($script:KzExplorerPending) { Restart-KzExplorer }
                }
            }
            continue
        }
        if ($r.Action -ne 'Enter' -or -not $r.Row) { continue }
        if ($r.Row.Data -eq 'log') { Show-KzLog; continue }
        if ($r.Row.Data -eq 'folder') {
            $dd = $script:KzDataDir
            Invoke-KzAction 'Открыть папку данных' { Start-Process explorer.exe -ArgumentList ('"' + $dd + '"') }
            continue
        }
        if ($r.Row.Data) { Invoke-KzRevertUi $r.Row.Data }
        if ($script:KzUi.Preview) { return }
    }
}

function Show-KzLog {
    $f = Get-KzLogFile
    $rows = @()
    if ($f) {
        $lines = @(Get-Content -LiteralPath $f.FullName -Encoding UTF8 -Tail 400 -ErrorAction SilentlyContinue)
        [array]::Reverse($lines)
        foreach ($l in $lines) {
            $c = if ($l -match '\[ERR\]') { 'Bad' } elseif ($l -match '\[WARN\]') { 'Warn' } elseif ($l -match '\[OK\]') { 'Ok' } elseif ($l -match '\[ACT\]') { 'Dim' } else { 'Txt' }
            $rows += [pscustomobject]@{ Text = (KC $c) + $l + (KC 'R'); Detail = @($l) }
        }
    }
    if ($rows.Count -eq 0) { $rows += [pscustomobject]@{ Text = (KC 'Dim') + 'Журнал пуст.' + (KC 'R'); Selectable = $false } }
    $name = if ($f) { $f.Name } else { '' }
    [void](Read-KzList -Crumbs @('Главное меню', 'Откат изменений', "Журнал $name") -Rows $rows -DetailLines 3 -Footer ('Новые записи сверху' + $script:KzDot + 'Esc — назад'))
}

# ---------------------------------------------------------------------
#  Скачивание программ
# ---------------------------------------------------------------------
function Get-KzInstallAppList {
    $path = Join-Path $script:KzRoot 'Scripts\InstallApps.ps1'
    $list = @()
    foreach ($line in (Get-Content -LiteralPath $path -Encoding UTF8)) {
        if ($line -match '^\s*"(\d+)"\s*=\s*@\("([^"]+)",\s*"[^"]*",\s*"([^"]+)"') {
            $list += [pscustomobject]@{ Id = $Matches[1]; Name = $Matches[2]; File = $Matches[3] }
        }
    }
    return , $list
}

function Test-KzAppDownloaded($App) {
    $dir = Get-KzProgramsDir
    switch ($App.Name) {
        'Autoruns (Sysinternals)' { return (Test-Path -LiteralPath (Join-Path $dir 'Autoruns\Autoruns64.exe')) }
        'NVIDIA Profile Inspector' { return (Test-Path -LiteralPath (Join-Path $dir 'NvidiaProfileInspector\nvidiaProfileInspector.exe')) }
        'MSI Afterburner' { return [bool](Get-ChildItem -LiteralPath $dir -Filter 'MSIAfterburnerSetup*.exe' -ErrorAction SilentlyContinue) }
        default { return (Test-Path -LiteralPath (Join-Path $dir $App.File)) }
    }
}

function Show-KzInstallApps {
    $idx = 0
    while ($true) {
        $apps = Get-KzInstallAppList
        $rows = @()
        foreach ($a in $apps) {
            $done = Test-KzAppDownloaded $a
            $mark = if ($done) { (KC 'Ok') + [char]0x25CF + ' скачано' } else { (KC 'Dim') + [char]0x25CB }
            $rows += [pscustomobject]@{ Text = (KC 'Key') + $a.Id.PadLeft(2) + '  ' + (KC 'Txt') + (Format-KzFit $a.Name 46) + ' ' + $mark + (KC 'R'); Detail = @("Файл: $($a.File) → папка MyProgramsEXE"); Data = $a }
        }
        $r = Read-KzList -Crumbs @('Главное меню', 'Приложения и службы', 'Скачивание программ') -Rows $rows -Index $idx -DetailLines 2 -Letters @('A', 'O') `
            -Footer ('Enter — скачать' + $script:KzDot + 'A — скачать всё' + $script:KzDot + 'O — открыть папку' + $script:KzDot + 'Esc — назад')
        $idx = $r.Index
        if ($r.Action -eq 'Back') { return }
        if ($script:KzUi.Preview) { return }
        if ($r.Action -eq 'Letter' -and $r.Letter -eq 'O') {
            $dir = Get-KzProgramsDir
            Invoke-KzAction 'Открыть папку MyProgramsEXE' {
                if (-not (Test-Path -LiteralPath $dir)) { [void](New-Item -ItemType Directory -Path $dir -Force) }
                Start-Process explorer.exe -ArgumentList ('"' + $dir + '"')
            }
            continue
        }
        $arg = $null
        if ($r.Action -eq 'Letter' -and $r.Letter -eq 'A') { $arg = 'all' }
        elseif ($r.Action -eq 'Enter' -and $r.Row) { $arg = $r.Row.Data.Id }
        if ($arg) {
            [void](Invoke-KzConsoleTask 'Скачивание программ' { [void](Invoke-KzScript 'InstallApps.ps1' @($arg)) })
        }
    }
}
