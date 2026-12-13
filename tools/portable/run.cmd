@echo off
setlocal
cd /d "%~dp0"
if /i "%~1"=="txadmin" (
    ".\FXServer.exe"
) else (
    ".\FXServer.exe" +exec server.cfg
)
if not errorlevel 1 exit /b 0
echo Startup failed. See the error above and README.txt.
pause
exit /b 1
