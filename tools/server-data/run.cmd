@echo off
setlocal
cd /d "%~dp0"
if not exist "server.cfg" (
    echo Missing server.cfg in the server-data directory.
    pause
    exit /b 1
)
".\fxserver-rust.exe" server.toml +exec server.cfg
if errorlevel 1 (
    pause
    exit /b 1
)
