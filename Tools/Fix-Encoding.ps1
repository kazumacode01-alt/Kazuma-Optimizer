# Приводит кодировки и окончания строк к правилам проекта (см. AGENTS.md, раздел «Кодировки»):
#   *.ps1 (кроме bootstrap.ps1) — UTF-8 с BOM, CRLF
#   bootstrap.ps1              — UTF-8 без BOM, CRLF (запускается через irm | iex)
#   *.bat                      — UTF-8 без BOM, CRLF
#   *.md, .gitignore, .gitattributes, VERSION — UTF-8 без BOM
# Меняет только файлы проекта. Запуск: powershell -NoProfile -File Tools\Fix-Encoding.ps1
$root = Split-Path -Parent $PSScriptRoot
$bom = New-Object System.Text.UTF8Encoding($true)
$noBom = New-Object System.Text.UTF8Encoding($false)
$skipDirs = @('\.git\', '\MyProgramsEXE\', '\Scripts\RWEVERYTHING\', '\Scripts\logs\')

Get-ChildItem -LiteralPath $root -Recurse -File | Where-Object {
    $p = $_.FullName
    ($_.Extension -in @('.ps1', '.bat', '.md')) -or ($_.Name -in @('.gitignore', '.gitattributes', 'VERSION'))
} | ForEach-Object {
    $p = $_.FullName
    foreach ($d in $skipDirs) { if ($p.Contains($d)) { return } }
    $bytes = [System.IO.File]::ReadAllBytes($p)
    $hasBom = $bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF
    $text = [System.Text.Encoding]::UTF8.GetString($bytes)
    if ($hasBom) { $text = $text.Substring(1) }
    $wantBom = ($_.Extension -eq '.ps1' -and $_.Name -ne 'bootstrap.ps1')
    # Скрипты из Scripts\ (Defender, device_tweaker и др.) перенесены как есть: окончания строк не трогаем,
    # только гарантируем BOM — в их here-string'ах могут быть данные, чувствительные к переводам строк
    $wantCrlf = $_.Extension -in @('.ps1', '.bat') -and -not $p.Contains('\Scripts\')
    $norm = $text
    if ($wantCrlf -or $_.Extension -eq '.md') { $norm = $text -replace "`r`n", "`n" }
    if ($wantCrlf) { $norm = $norm -replace "`n", "`r`n" }
    $enc = if ($wantBom) { $bom } else { $noBom }
    if ($norm -ne $text -or $hasBom -ne $wantBom) {
        [System.IO.File]::WriteAllText($p, $norm, $enc)
        Write-Host "fixed: $($p.Substring($root.Length + 1))"
    }
}
