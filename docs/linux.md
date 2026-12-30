# Linux

The Linux package runs Lua, JavaScript and C# resources, without txAdmin. It starts in Local mode for development, or in Online mode for players from the internet.

> [!IMPORTANT]
> **Online mode is not proven yet.** The original Cfx components load and answer on Linux, and Cfx refused a made-up license key with a clear message. A start with a real key, a player and a protected resource were not tested.

**Needs:** x64 Linux with glibc 2.35 or newer, such as Ubuntu 22.04 or Debian 12, `curl` and `xz-utils`.

```sh
tar -xzf FXServer-linux-x64.tar.gz
cd FXServer
./start.sh
```

The first start asks for Local or Online mode, and downloads Node.js, the base resources and the OneSync dictionary. Without a terminal it chooses Local. Every download is checked against a fixed checksum.

| Command | What it does |
| --- | --- |
| `./start.sh` | Starts the server with `server.cfg`. |
| `./start.sh +exec other.cfg` | Starts it with other arguments. |
| `./start.sh --network-setup` | Asks for Local or Online mode again, then starts. |
| `./start.sh --setup` | Only prepares the folder. |
| `./start.sh --cfx` | Downloads the original Cfx runtime (70 MB) for [C# resources](csharp.md) and Online mode. |

- **Upgrade:** stop the server and replace `fxserver-rust`, `csharp-host`, `license-host` and `start.sh`.
- The server profile of the Cfx Portal and txAdmin work only on Windows.

## Online mode

1. Add `sv_licenseKey "YOUR_KEY"` to `server.cfg`. Never share this file.
2. Run `./start.sh --network-setup` and choose Online. The first time it downloads the Cfx runtime.
3. Look for `Cfx license authentication succeeded`.

Open TCP and UDP port 30120 in the firewall yourself. In Online mode the server listens on all addresses and appears in the server list.

The license check connects to `portal-api.cfx.re`. If it fails, the server prints the reason that Cfx gave and stops. If the `cfx` folder was changed, no key is sent. Editing `cfx/citizen/system_resources` is fine.

Allowing protected resources works as on Windows, see [Asset Escrow](asset-escrow.md).

## How it works

The original libraries need musl, the server uses glibc. So the server starts a worker of itself, and the worker starts `license-host` with the original loader. `license-host` loads the unmodified Cfx components and calls them. The worker talks to it over a socket pair that only the started process inherits. The key goes straight to `license-host`.

## What was checked

GitHub builds the package on Ubuntu 22.04, starts it in Local mode, and compares a C# resource with the output of the original server. The license host was checked by hand against the original Linux build 38790. No player has joined a Linux server.

## Build it

Run the workflow `Package Linux` on GitHub, or build the two hosts with `tools/packaging/build_escrow.py --linux-hosts hosts` in Alpine 3.21 as the workflow does, then:

```sh
tools/linux/package.sh hosts FXServer-linux-x64.tar.gz
```
