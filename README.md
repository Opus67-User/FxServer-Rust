# FxServer-Rust

FxServer-Rust is a Rust foundation for a FiveM server implementation. The current
milestone provides an asynchronous HTTP status service, TOML configuration, and
resource discovery. FiveM client connections, game synchronization, and script
execution are future milestones.

## Run locally

From the repository root, run the following command with the stable Rust toolchain.

```sh
cargo run --locked
```

The default listener is `127.0.0.1:30120`. Open the
[server information endpoint](http://127.0.0.1:30120/info.json) while the server
is running. The bundled sample resource appears as `example` under
`discoveredResources`. Press Ctrl+C to stop the server.

To select a different configuration, pass its path after Cargo's argument
separator. Add `--release` for an optimized build.

```sh
cargo run --locked --release -- path/to/server.toml
```

## Configuration

The server reads [`server.toml`](server.toml) at startup. Omitted settings use the
defaults below. Unknown keys, blank text values, and a zero player limit cause
startup to fail with an error.

| Setting | Default | Purpose |
| --- | --- | --- |
| `bind` | `127.0.0.1:30120` | IP address and TCP port for the HTTP listener. Use port `0` to let the operating system choose a free port. |
| `hostname` | `FxServer-Rust` | Server name in the status response. |
| `gametype` | `Freeroam` | Game mode label in the status response. |
| `mapname` | `San Andreas` | Map label in the status response. |
| `max_clients` | `32` | Player capacity advertised by the status endpoints. |
| `resources_dir` | `resources` | Existing directory containing resource folders. Relative paths are resolved from the config file's directory. |

Resource discovery looks for `fxmanifest.lua` or the legacy `__resource.lua` in
resource folders directly below the root or inside bracketed category folders
such as `[local]`. The server lists resource names in sorted order and reports
both paths if a name occurs twice. Discovery uses file metadata. [Cfx.re resource manifest reference](https://docs.fivem.net/docs/scripting-reference/resource-manifest/resource-manifest/).

## HTTP endpoints

All four routes return JSON. The three `.json` routes use FiveM endpoint names.
[FiveM status endpoint reference](https://docs.fivem.net/docs/server-manual/proxy-setup/).

| Route | Response |
| --- | --- |
| `GET /healthz` | `{"status":"ok"}` when the HTTP service responds. |
| `GET /info.json` | Server version, advertised capacity, and discovered resource names. The `resources` array is reserved for running resources and is empty in this milestone. |
| `GET /dynamic.json` | Server name, game mode, map label, advertised capacity, and player count. The prototype reports zero connected players. |
| `GET /players.json` | An empty JSON array in this milestone. |

You can also query the server from PowerShell.

```powershell
Invoke-RestMethod http://127.0.0.1:30120/info.json
```

## Repository layout

| Path | Responsibility |
| --- | --- |
| [`src/main.rs`](src/main.rs) | Command-line arguments and application entry point. |
| [`src/config.rs`](src/config.rs) | Configuration loading, defaults, validation, and path resolution. |
| [`src/resources.rs`](src/resources.rs) | Filesystem discovery of resource manifests. |
| [`src/server/mod.rs`](src/server/mod.rs) | Server startup, listener binding, and shutdown. |
| [`src/server/status.rs`](src/server/status.rs) | HTTP routes and JSON status responses. |
| [`resources/`](resources/) | Sample resource directory referenced by the default configuration. |

The server discovers resources and prepares the status responses at startup.
HTTP requests reuse the serialized responses.

## Development checks

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The tests cover configuration validation, relative resource paths, discovery
through category folders, and duplicate resource names.

## License

[Apache License 2.0](LICENSE).
