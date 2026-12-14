# Windows Cfx bridge

For a packaged server use [Asset Escrow](asset-escrow.md). For development, install Rust x64 MSVC, Visual Studio C++ Build Tools, Windows SDK, Git and Python 3.12+. Extract one unmodified Windows Legacy artifact (38781 or 38790) outside resources. Keep `components.json`, the 99 DLLs and `citizen` together.

```powershell
$artifact = 'C:\Cfx\38781'
python -B tools/packaging/build_escrow.py $artifact
Copy-Item target\release\fxserver-rust.exe $artifact
```

From the private server-data folder run `C:\Cfx\38781\fxserver-rust.exe --cfx-escrow +exec server.cfg`. Passive `--cfx-components` and `--cfx-init` modes do not authorize assets. Gameplay anti-cheat enforcement is unverified.

For a single EXE, run the builder with `--bridge-only`, set `CFX_ESCROW_BRIDGE` to the printed DLL path, then run `.\tools\packaging\package-windows.ps1 -SingleFile -Destination D:\Builds\Preview` with a new destination. Distribute only the top-level EXE. [Component checks](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/svadhesive.md)
