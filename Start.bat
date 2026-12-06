@echo off
chcp 65001 >nul
setlocal
title Kazuma Optimizer
cd /d "%~dp0"

rem Проверка прав администратора (работает даже при отключённых службах, в отличие от net session)
fsutil dirty query %systemdrive% >nul 2>&1
if errorlevel 1 goto elevate

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Core\Main.ps1"
if errorlevel 1 pause
exit /b

:elevate
echo Запрос прав администратора...
rem Путь передаётся через переменную окружения: в пути установки всегда есть скобки "(N)",
rem а cmd /c срезает внешние кавычки у команды, начинающейся с кавычки
set "KZ_DP0=%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -Command "Start-Process cmd.exe -ArgumentList ('/c cd /d ' + [char]34 + $env:KZ_DP0 + [char]34 + ' && Start.bat') -Verb RunAs"
exit /b
