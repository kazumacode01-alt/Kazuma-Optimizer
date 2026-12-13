# Установщик Kazuma Optimizer 3.
# Запуск (PowerShell):
#   irm https://raw.githubusercontent.com/kazumacode01-alt/Kazuma-Optimizer/main/bootstrap.ps1 | iex
# Скачивает готовый KazumaOptimizer.exe из последнего выпуска на GitHub в папку на Рабочем столе.
# Файл намеренно в UTF-8 БЕЗ BOM: при irm | iex текст уже декодирован как UTF-8.

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$exeUrl = 'https://github.com/kazumacode01-alt/Kazuma-Optimizer/releases/latest/download/KazumaOptimizer.exe'
$desktop = [Environment]::GetFolderPath([Environment+SpecialFolder]::Desktop)
$folder = Join-Path $desktop 'Kazuma_Optimizer'
$exe = Join-Path $folder 'KazumaOptimizer.exe'
$tmp = Join-Path $env:TEMP 'KazumaOptimizer.download.exe'

# Новая версия заменяет старую: скачанные программы (MyProgramsEXE) и резервные копии
# (C:\ProgramData\KazumaOptimizer) остаются на месте
if (Get-Process KazumaOptimizer -ErrorAction SilentlyContinue) {
    Write-Host 'Закройте Kazuma Optimizer и запустите установку ещё раз.' -ForegroundColor Red
    return
}

Write-Host 'Скачивание Kazuma Optimizer...' -ForegroundColor Yellow
try {
    Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
    Invoke-WebRequest -Uri $exeUrl -OutFile $tmp -UseBasicParsing
} catch {
    Write-Host "Не удалось скачать: $($_.Exception.Message)" -ForegroundColor Red
    return
}

# Защита от страницы с ошибкой вместо программы
$head = [byte[]]::new(2)
$stream = [System.IO.File]::OpenRead($tmp)
[void]$stream.Read($head, 0, 2)
$stream.Close()
if ($head[0] -ne 0x4D -or $head[1] -ne 0x5A) {
    Write-Host 'Скачанный файл — не программа. Попробуйте позже.' -ForegroundColor Red
    Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
    return
}

New-Item -ItemType Directory -Path $folder -Force | Out-Null
Move-Item -LiteralPath $tmp -Destination $exe -Force
Unblock-File -LiteralPath $exe -ErrorAction SilentlyContinue

Write-Host "Готово: $exe" -ForegroundColor Green
Write-Host 'Запускаю. Права администратора программа попросит сама.' -ForegroundColor Green
Start-Process -FilePath $exe
