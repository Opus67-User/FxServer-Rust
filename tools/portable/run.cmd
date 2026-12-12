@echo off
setlocal
cd /d "%~dp0"
powershell.exe -NoProfile -File ".\tools\setup-server.ps1" -AssetsOnly -Destination "."
if errorlevel 1 goto failed
if /i "%~1"=="txadmin" (
    powershell.exe -NoProfile -File ".\tools\txadmin.ps1"
) else (
    ".\fxserver-rust.exe" server.toml +exec server.cfg
)
if not errorlevel 1 exit /b 0
:failed
echo Startup failed. See the error above and README.txt.
pause
exit /b 1
