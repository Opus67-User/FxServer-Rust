# Linux

The Linux package runs Lua, JavaScript, C# and [Asset Escrow](asset-escrow.md) resources and can appear in the public server list. txAdmin is not included.

> [!IMPORTANT]
> **No player has joined a Linux server yet.** The sign-in of players uses the same original Cfx components as on Windows, but it was not tried with a FiveM client.

**Needs:** x64 Linux with glibc 2.35 or newer, such as Ubuntu 22.04 or Debian 12, `curl` and `xz-utils`.

```sh
tar -xzf FXServer-linux-x64.tar.gz
cd FXServer
./start.sh
```

The first start downloads Node.js, the base resources and the OneSync dictionary. Every download is checked against a fixed checksum.

| Command | What it does |
| --- | --- |
| `./start.sh` | Starts the server with `server.cfg`. |
| `./start.sh +exec other.cfg` | Starts it with other arguments. |
| `./start.sh --setup` | Only prepares the folder. |
| `./start.sh --cfx` | Downloads the original Cfx runtime (70 MB), which [C#](csharp.md) and Asset Escrow need. |
| `./start.sh --escrow` | Starts with the `sv_licenseKey` from `server.cfg`, for Asset Escrow and Online mode. |
| `./start.sh --online`, `--local` | Chooses whether other computers can connect. The default is local. |

- **Upgrade:** stop the server and replace `fxserver-rust`, `csharp-host`, `escrow-host` and `start.sh`.

## Public server

1. Put `sv_licenseKey "your key"` into `server.cfg`.
2. Run `./start.sh --online` once and open TCP and UDP port 30120 to the internet.
3. Start with `./start.sh --escrow`. After one to two minutes the console shows `Listed publicly` with the join link.

`sv_master1 ""` in `server.cfg` keeps the server off the [public list](guide.md#public-server-list).

## Tests

In an Ubuntu 24.04 VM the license check, the public list and the test scripts of [Asset Escrow](asset-escrow.md#server-scripts) worked. The scripts gave the same 75 lines as FXServer. A purchased resource was not tested.

GitHub builds the package on Ubuntu 22.04, starts it, and compares a C# resource with the output of the original server.

## Build it

Run the workflow `Package Linux` on GitHub, or build the two hosts with `tools/packaging/build_escrow.py --csharp-host csharp-host --escrow-host escrow-host` in Alpine 3.21 as the workflow does, then:

```sh
tools/linux/package.sh csharp-host escrow-host FXServer-linux-x64.tar.gz
```
