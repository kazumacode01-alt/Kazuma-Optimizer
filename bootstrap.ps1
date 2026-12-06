# Установщик Kazuma Optimizer.
# Запуск (PowerShell от имени администратора):
#   irm https://raw.githubusercontent.com/kazumacode01-alt/Kazuma-Optimizer/main/bootstrap.ps1 | iex
# Файл намеренно в UTF-8 БЕЗ BOM: при irm | iex текст уже декодирован как UTF-8.

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$repoUrl = 'https://github.com/kazumacode01-alt/Kazuma-Optimizer/archive/refs/heads/main.zip'
$desktop = [Environment]::GetFolderPath([Environment+SpecialFolder]::Desktop)

# Следующий свободный номер папки: Kazuma_Optimizer(1), Kazuma_Optimizer(2), ...
$highest = 0
foreach ($folder in (Get-ChildItem -LiteralPath $desktop -Directory -Filter 'Kazuma_Optimizer(*)' -ErrorAction SilentlyContinue)) {
    if ($folder.Name -match '^Kazuma_Optimizer\((\d+)\)$') { $highest = [Math]::Max($highest, [int]$Matches[1]) }
}
$folderName = "Kazuma_Optimizer($($highest + 1))"
$finalFolder = Join-Path $desktop $folderName

$tempDir = Join-Path $env:TEMP 'KazumaOptimizerSetup'
$zipFile = Join-Path $env:TEMP 'KazumaOptimizer.zip'
Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $zipFile -Force -ErrorAction SilentlyContinue

Write-Host 'Скачивание Kazuma Optimizer...' -ForegroundColor Yellow
try {
    Invoke-WebRequest -Uri $repoUrl -OutFile $zipFile -UseBasicParsing
} catch {
    Write-Host "Не удалось скачать архив: $($_.Exception.Message)" -ForegroundColor Red
    pause; return
}

Write-Host 'Распаковка...' -ForegroundColor Yellow
try {
    Expand-Archive -LiteralPath $zipFile -DestinationPath $tempDir -Force
} catch {
    Write-Host "Ошибка при распаковке: $($_.Exception.Message)" -ForegroundColor Red
    pause; return
}

$extracted = Get-ChildItem -LiteralPath $tempDir -Directory | Select-Object -First 1
if (-not $extracted) {
    Write-Host 'Неверная структура архива.' -ForegroundColor Red
    pause; return
}

# .bat обязаны иметь окончания CRLF: cmd ищет метки по смещениям в файле
Get-ChildItem -LiteralPath $extracted.FullName -Recurse -Filter *.bat | ForEach-Object {
    $text = [System.IO.File]::ReadAllText($_.FullName)
    $fixed = ($text -replace "`r`n", "`n") -replace "`n", "`r`n"
    if ($fixed -ne $text) { [System.IO.File]::WriteAllText($_.FullName, $fixed, (New-Object System.Text.UTF8Encoding($false))) }
}
Get-ChildItem -LiteralPath $extracted.FullName -Recurse -File | Unblock-File -ErrorAction SilentlyContinue

Move-Item -LiteralPath $extracted.FullName -Destination $finalFolder -Force
Remove-Item -LiteralPath $zipFile -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue

Write-Host "Готово: на Рабочем столе создана папка $folderName" -ForegroundColor Green
Write-Host 'Запустите Start.bat (права администратора будут запрошены автоматически).' -ForegroundColor Green
Start-Process explorer.exe -ArgumentList ('"' + $finalFolder + '"')
