# Linux

The Linux package runs Lua, JavaScript and C# resources on the same computer, without txAdmin.

> [!IMPORTANT]
> **Players cannot join over the internet yet.** Their Cfx sign-in is checked by the Cfx components, and this server uses those only on Windows. The Linux package always runs in Local mode, for development and automatic tests.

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
| `./start.sh --csharp` | Downloads the original Cfx runtime (70 MB) for [C# resources](csharp.md). |

- **Upgrade:** stop the server and replace `fxserver-rust`, `csharp-host` and `start.sh`.
- [Asset Escrow](asset-escrow.md), Online mode, the server profile of the Cfx Portal and txAdmin work only on Windows.

GitHub builds the package on Ubuntu 22.04, starts it, and compares a C# resource with the output of the original server. No player has joined a Linux server.

## Build it

Run the workflow `Package Linux` on GitHub, or build the C# host with `tools/packaging/build_escrow.py --csharp-host` in Alpine 3.21 as the workflow does, then:

```sh
tools/linux/package.sh csharp-host FXServer-linux-x64.tar.gz
```
