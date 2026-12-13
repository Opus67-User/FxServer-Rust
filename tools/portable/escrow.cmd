@echo off
setlocal
cd /d "%~dp0" || exit /b 1
setlocal
set "CFX_BENCH_LICENSE_KEY="
".\portable-setup.exe" escrow
if errorlevel 1 goto failed
endlocal
".\escrowRuntime\fxserver-rust.exe" --cfx-escrow server.toml +exec server.cfg
if not errorlevel 1 exit /b 0
:failed
echo Asset Escrow startup failed. See README.txt and the error above.
pause
exit /b 1
