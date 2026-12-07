# =====================================================================
#  Чтение и запись файлов Steam KeyValues (.vdf / .acf) без потерь:
#  строки хранятся «как в файле» (с экранированием), порядок и дубликаты
#  ключей сохраняются, поэтому неизменённый файл записывается побайтно так же.
# =====================================================================

function ConvertFrom-KzVdf([string]$Text) {
    $script:VdfText = $Text
    $script:VdfPos = 0
    $nodes = Read-KzVdfNodes
    return , $nodes
}

function Read-KzVdfToken {
    $t = $script:VdfText
    $n = $t.Length
    while ($script:VdfPos -lt $n) {
        $ch = $t[$script:VdfPos]
        if ([char]::IsWhiteSpace($ch)) { $script:VdfPos++; continue }
        if ($ch -eq '/' -and $script:VdfPos + 1 -lt $n -and $t[$script:VdfPos + 1] -eq '/') {
            while ($script:VdfPos -lt $n -and $t[$script:VdfPos] -ne "`n") { $script:VdfPos++ }
            continue
        }
        break
    }
    if ($script:VdfPos -ge $n) { return $null }
    $ch = $t[$script:VdfPos]
    if ($ch -eq '{' -or $ch -eq '}') { $script:VdfPos++; return @{ Type = [string]$ch } }
    if ($ch -eq '"') {
        $start = ++$script:VdfPos
        while ($script:VdfPos -lt $n) {
            $c = $t[$script:VdfPos]
            if ($c -eq '\') { $script:VdfPos += 2; continue }
            if ($c -eq '"') { break }
            $script:VdfPos++
        }
        $raw = $t.Substring($start, [Math]::Min($script:VdfPos, $n) - $start)
        $script:VdfPos++
        return @{ Type = 'str'; Value = $raw }
    }
    $start = $script:VdfPos
    while ($script:VdfPos -lt $n) {
        $c = $t[$script:VdfPos]
        if ([char]::IsWhiteSpace($c) -or $c -eq '{' -or $c -eq '}' -or $c -eq '"') { break }
        $script:VdfPos++
    }
    return @{ Type = 'str'; Value = $t.Substring($start, $script:VdfPos - $start) }
}

function Read-KzVdfNodes {
    $list = New-Object System.Collections.Generic.List[object]
    while ($true) {
        $tok = Read-KzVdfToken
        if ($null -eq $tok -or $tok.Type -eq '}') { break }
        if ($tok.Type -ne 'str') { continue }
        $key = $tok.Value
        $save = $script:VdfPos
        $next = Read-KzVdfToken
        if ($null -eq $next) { break }
        if ($next.Type -eq '{') {
            $children = Read-KzVdfNodes
            $list.Add([pscustomobject]@{ Key = $key; Value = $null; Children = $children })
        } elseif ($next.Type -eq 'str') {
            # Условия вида [$WIN32] после значения пропускаем
            $save2 = $script:VdfPos
            $cond = Read-KzVdfToken
            if (-not ($cond -and $cond.Type -eq 'str' -and $cond.Value.StartsWith('['))) { $script:VdfPos = $save2 }
            $list.Add([pscustomobject]@{ Key = $key; Value = $next.Value; Children = $null })
        } else {
            $script:VdfPos = $save
            break
        }
    }
    return , $list
}

function ConvertTo-KzVdf($Nodes, [int]$Indent = 0, [string]$NewLine = "`n") {
    $sb = New-Object System.Text.StringBuilder
    $tabs = "`t" * $Indent
    foreach ($node in $Nodes) {
        if ($null -ne $node.Children) {
            [void]$sb.Append($tabs + '"' + $node.Key + '"' + $NewLine + $tabs + '{' + $NewLine)
            [void]$sb.Append((ConvertTo-KzVdf $node.Children ($Indent + 1) $NewLine))
            [void]$sb.Append($tabs + '}' + $NewLine)
        } else {
            [void]$sb.Append($tabs + '"' + $node.Key + '"' + "`t`t" + '"' + $node.Value + '"' + $NewLine)
        }
    }
    return $sb.ToString()
}

function Find-KzVdfNode($Nodes, [string[]]$Path) {
    $cur = $Nodes
    $found = $null
    foreach ($p in $Path) {
        $found = $null
        if ($null -eq $cur) { return $null }
        foreach ($n in $cur) { if ($n.Key -ieq $p) { $found = $n; break } }
        if (-not $found) { return $null }
        $cur = $found.Children
    }
    return $found
}

function Get-KzVdfValue($Nodes, [string[]]$Path) {
    $n = Find-KzVdfNode $Nodes $Path
    if ($n -and $null -eq $n.Children) { return (ConvertFrom-KzVdfString $n.Value) }
    return $null
}

# Устанавливает строковое значение, создавая недостающие разделы. Возвращает $true, если что-то изменилось.
function Set-KzVdfValue($Nodes, [string[]]$Path, [string]$Value) {
    $cur = $Nodes
    for ($i = 0; $i -lt $Path.Count - 1; $i++) {
        $found = $null
        foreach ($n in $cur) { if ($n.Key -ieq $Path[$i] -and $null -ne $n.Children) { $found = $n; break } }
        if (-not $found) {
            $found = [pscustomobject]@{ Key = $Path[$i]; Value = $null; Children = (New-Object System.Collections.Generic.List[object]) }
            $cur.Add($found)
        }
        $cur = $found.Children
    }
    $leaf = $Path[$Path.Count - 1]
    foreach ($n in $cur) {
        if ($n.Key -ieq $leaf -and $null -eq $n.Children) {
            if ($n.Value -eq $Value) { return $false }
            $n.Value = $Value
            return $true
        }
    }
    $cur.Add([pscustomobject]@{ Key = $leaf; Value = $Value; Children = $null })
    return $true
}

# Удаляет строковое значение (разделы не трогает). Возвращает $true, если значение было.
function Remove-KzVdfValue($Nodes, [string[]]$Path) {
    $parent = $Nodes
    if ($Path.Count -gt 1) {
        $p = Find-KzVdfNode $Nodes $Path[0..($Path.Count - 2)]
        if (-not $p -or $null -eq $p.Children) { return $false }
        $parent = $p.Children
    }
    $leaf = $Path[$Path.Count - 1]
    for ($i = 0; $i -lt $parent.Count; $i++) {
        if ($parent[$i].Key -ieq $leaf -and $null -eq $parent[$i].Children) { $parent.RemoveAt($i); return $true }
    }
    return $false
}

function ConvertFrom-KzVdfString([string]$Raw) {
    if ($null -eq $Raw) { return $null }
    if ($Raw.IndexOf('\') -lt 0) { return $Raw }
    $sb = New-Object System.Text.StringBuilder
    for ($i = 0; $i -lt $Raw.Length; $i++) {
        $c = $Raw[$i]
        if ($c -eq '\' -and $i + 1 -lt $Raw.Length) {
            $n = $Raw[$i + 1]
            $i++
            switch -CaseSensitive ([string]$n) {
                'n'     { [void]$sb.Append("`n") }
                't'     { [void]$sb.Append("`t") }
                default { [void]$sb.Append($n) }
            }
        } else {
            [void]$sb.Append($c)
        }
    }
    return $sb.ToString()
}

function Read-KzVdfFile([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return $null }
    $text = [System.IO.File]::ReadAllText($Path, [System.Text.Encoding]::UTF8)
    $nl = if ($text.Contains("`r`n")) { "`r`n" } else { "`n" }
    [pscustomobject]@{ Path = $Path; Nodes = (ConvertFrom-KzVdf $text); NewLine = $nl; Original = $text }
}

function Get-KzVdfText($Doc) { ConvertTo-KzVdf $Doc.Nodes 0 $Doc.NewLine }
