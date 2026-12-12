@echo off
setlocal
cd /d "%~dp0"
powershell.exe -NoProfile -File "%~dp0tools\setup-server.ps1"
if errorlevel 1 (
    pause
    exit /b 1
)
call "server-data\run.cmd"
