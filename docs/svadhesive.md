# Windows Cfx bridge

For a packaged server use [Asset Escrow](asset-escrow.md). This is the development build.

**Needs:** Rust x64 MSVC, Visual Studio C++ Build Tools, Windows SDK, Git, Python 3.12+ with `six` (`python -m pip install six`), and one unmodified Windows Legacy artifact (38781 or 38790) outside `resources`. Keep `components.json`, the 99 DLLs and `citizen` together.

```powershell
$artifact = 'C:\Cfx\38781'
python -B tools/packaging/build_escrow.py $artifact
Copy-Item target\release\fxserver-rust.exe $artifact
```

From the private server data folder:

```powershell
C:\Cfx\38781\fxserver-rust.exe --cfx-escrow +exec server.cfg
```

`--cfx-components` and `--cfx-init` do not authorize assets. Anti-cheat enforcement is unverified.

**Single EXE:** run the builder with `--bridge-only`, set `CFX_ESCROW_BRIDGE` to the printed DLL path, then run `cargo xtask package D:\Builds\Preview` with a new destination. Distribute only the top-level EXE.
