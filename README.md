![FxServer-Rust](docs/images/header.png)

<div align="center">

**A FiveM server written in Rust. One EXE, with txAdmin included.**

[![Release](https://img.shields.io/github/v/release/Opus67-User/FxServer-Rust?include_prereleases&filter=v*&label=release&color=black)](https://github.com/Opus67-User/FxServer-Rust/releases)
[![Downloads](https://img.shields.io/github/downloads/Opus67-User/FxServer-Rust/total?label=downloads&color=black)](https://github.com/Opus67-User/FxServer-Rust/releases)
[![Views](https://hits.sh/github.com/Opus67-User/FxServer-Rust.svg?label=views&color=000000)](https://hits.sh/github.com/Opus67-User/FxServer-Rust/)
![Windows x64](https://img.shields.io/badge/Windows%2010%20%2F%2011-x64-black)
[![License](https://img.shields.io/badge/license-Apache--2.0-black)](LICENSE)

[**Download**](https://github.com/Opus67-User/FxServer-Rust/releases/download/v0.1.0-beta.56/FXServer.exe) · [Setup guide](docs/guide.md) · [txAdmin](docs/txadmin.md) · [Custom commands](docs/custom-commands.md) · [Compatibility](docs/native-compatibility.md) · [Benchmarks](docs/benchmarks.md) · [Roadmap](TODO.md)

</div>

> [!NOTE]
> This is an experimental beta. Not every FXServer feature works yet.

## Quick start

1. Put [FXServer.exe](https://github.com/Opus67-User/FxServer-Rust/releases/download/v0.1.0-beta.56/FXServer.exe) in an empty, writable folder and start it. The first start needs internet.
2. Enter `n` for a local server, then finish the txAdmin setup at `http://127.0.0.1:40120`.
3. Start the server in txAdmin. In FiveM press **F8** and enter `connect 127.0.0.1:30120`.

**Upgrade:** stop the server, back up your data and replace only `FXServer.exe`.<br>
**Without txAdmin:** `.\FXServer.exe +exec server.cfg`<br>
**Linux:** with txAdmin, but for development only, see [Linux](docs/linux.md).

## Features

| | |
| --- | --- |
| **OneSync** | Entity sync, state bags, routing buckets and server-side entities |
| **Scripts** | Lua, JavaScript with npm packages, and [C#](docs/csharp.md) |
| **Frameworks** | Tested with [ESX](docs/guide.md#esx-startup) and [Qbox](docs/guide.md#qbox-startup), including [MySQL](docs/local-mysql.md) |
| **Fog of War** | Hides players behind walls and props from cheaters ([details](docs/fog-of-war.md)) |
| **Cheater checks** | Reports [hits through walls](docs/shot-check.md) and tests a suspect with a [decoy player](docs/decoy.md) |
| **Extra natives** | Players nearby, line of sight, ground height and events by distance ([list](docs/custom-commands.md#server-natives)) |
| **Block list** | Blocks explosions, particles, weapons and models that clients send ([settings](docs/custom-commands.md#block-things)) |
| **Performance page** | Shows live in the browser what each resource and event costs ([details](docs/performance.md)) |
| **Asset Escrow** | Runs protected resources with your own license key ([details](docs/asset-escrow.md)) |
| **Voice** | Built-in Mumble server |

## Settings

Settings go in `server.cfg`, as on FXServer. See all [custom commands](docs/custom-commands.md).

```cfg
sv_licenseKey "your key"
set onesync on

set sv_enableFogOfWar true

add_unsafe_worker_permission my_resource
add_unsafe_child_process_permission my_resource

add_unsafe_csharp_permission my_resource
```

| Setting | What it does |
| --- | --- |
| `sv_enableFogOfWar` | Hides players behind walls. Restart once after the first download. |
| `sv_shotCheck` | [Reports hits through walls](docs/shot-check.md). |
| `add_unsafe_worker_permission`, `add_unsafe_child_process_permission` | Let a JavaScript resource use workers or child processes. |
| `add_unsafe_csharp_permission` | Lets a C# resource run. |
| `sv_master1` | Leave it out to ask Cfx for a public entry. `sv_master1 ""` keeps an Online server off the [public list](docs/guide.md#public-server-list). |
| `sv_websitePing` | `false` stops the [ping](docs/website-ping.md) that sends the join code of a publicly listed server to our website once a minute. |

Started from txAdmin or with `--escrow`, a server with a license key takes its name, logo, description, tags, language and banner [from the Cfx Portal](docs/guide.md#server-name-and-logo).

## Benchmarks

Beta 55 against the original FXServer 38790 on Windows 11 with an i7-13700H.

| | FXServer | Rust |
| --- | ---: | ---: |
| Startup with 128 Lua resources | 0.95 s | **0.34 s** |
| First start with 1 GB of stream files | 5.87 s | **0.45 s** |
| Memory with 128 Lua resources | 134 MB | **59 MB** |
| Memory with 8 JavaScript resources | 104 MB | **86 MB** |
| HTTP requests, 8 open connections | 9,032/s | **15,039/s** |
| HTTP requests, 8 workers opening new connections | **3,606/s** | 3,432/s |

![Lua batch times against FXServer 38790](docs/images/benchmarks.svg)

FXServer also checked its license during startup and Rust did not. [All results and how to repeat them](docs/benchmarks.md)

## Build from source

```sh
cargo build --release --locked
cargo test --locked
```

See the [developer commands](docs/guide.md#developer-commands) for the single-EXE package.
