@echo off
setlocal
cd /d "%~dp0"
if /i "%~1"=="txadmin" (
    ".\portable-setup.exe" txadmin
) else (
    ".\portable-setup.exe"
    if errorlevel 1 goto failed
    ".\fxserver-rust.exe" server.toml +exec server.cfg
)
if not errorlevel 1 exit /b 0
:failed
echo Startup failed. See the error above and README.txt.
pause
exit /b 1
