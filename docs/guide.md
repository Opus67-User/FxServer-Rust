# Local server setup

For the Windows download, follow [txAdmin](txadmin.md). For a source build, install stable Rust, Visual Studio C++ Build Tools and the Windows SDK, then run `setup.cmd` from the repository root. Start the generated server again with `server-data\run.cmd`.

## Resources

1. Put each trusted resource under `resources\[local]\NAME` with its `fxmanifest.lua`.
2. Add `ensure NAME` to the active `server.cfg` after its dependencies. Use `refresh` then `ensure NAME` for newly installed resources.
3. Check [active resources](http://127.0.0.1:30120/info.json). In FiveM press F8 and enter `connect 127.0.0.1:30120`. Use `restart NAME` to reload or `quit` to stop the server.

For a custom profile, TOML paths are relative to the TOML file. Ordinary `exec` paths use the working directory. See [resource CFGs](txadmin.md#resource-configuration).

### Large streaming resources

Ordinary resources can include up to 65,536 recognized stream files and 32 GiB of packed stream data per resource. Each file must fit within 64 MiB. Asset Escrow staging has separate limits. The client archive still has its own 4,096-file limit.

Leave space under the server root for `.fxserver-stream-index-v1`. Its disk use is roughly the size of the packed assets plus metadata. A rebuild also needs temporary space for the groups being replaced. The server automatically selects up to 16 workers for large packs. Subsequent launches reuse unchanged groups. No configuration change is needed.

## Script runtimes

- **Lua** runs shared scripts before server scripts. See [CfxLua syntax and types](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/cfxlua.md).
- **Node.js** is included in the portable setup. For source builds set `node_executable` to an absolute path in `server.toml`. Optional `[node_versions]` entries map a manifest major version to an executable. Use only trusted scripts. [Modules](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/node-runtime.md) · [Yarn and webpack](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/resource-host-comparison.md#builders-and-chat) · [MySQL](local-mysql.md)
- **C#** supports a limited classic host on Windows. Set `[managed].host` and pin one reviewed assembly per resource by SHA-256. Full vMenu.Enhanced support is pending. [Host build and configuration](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/mono-runtime.md#run-the-trusted-starter-on-windows)

### Lua startup

The Rust host reads manifest-declared server and shared Lua scripts as text up to 8 MiB each. Each file can use up to 8 million counted instructions during synchronous startup, with 32 million shared across the resource. If one file exhausts its allowance, later files can still start while the resource has budget left. Exhausting the resource budget fails the start. Fix the offending script and run `ensure NAME` again. The manifest and dynamic `load()` limit remains 1 MiB, the Lua memory ceiling remains 16 MiB per VM and normal runtime work retains its 1 million instruction budget. These are Rust host limits.

Run `cargo test --locked startup` to cover large shared files, glob order, runaway loops, binary rejection, runtime budgets and retry after a failed start. A separate Windows package check used `[pvp]/framework` with 22,000 translations in a 2,133,843-byte shared script and a 1,600,000-iteration sum in `src/server/systems/f5v3.lua`. A later file read the last translation and the sum `1280000800000` on both start and restart. In a separate run with the same workload and embedded OxMySQL 2.15.0, local MariaDB reads, writes, transaction commit and rollback also passed. These checks used generated scripts.

### Node.js verification

Ordinary server scripts and nested CommonJS modules can use the global `Buffer`, `require('buffer').Buffer` and `require('node:buffer').Buffer`. The implementation covers byte arrays, allocation, shared slices, concatenation, equality, string encodings and byte length. It implements a subset of the Node Buffer API. Synchronous resource exports return directly. A call that suspends while waiting for a result returns a promise to JavaScript. See [embedded OxMySQL](local-mysql.md#choosing-the-resource-name) for a database example.

Set `NODE_EXECUTABLE` to an absolute Node executable path and run `cargo test --locked node_ -- --ignored --test-threads=2`. On Windows with Node 26.14.0, all 19 tests passed. Concurrent exports preserved `false`, `0` and `null` and handled a rejected promise without losing later results. The network test admits an ENet peer, sends a server event, calls Lua and JavaScript exports and exercises a test database driver using both a promise and a callback. The peer received `42` and `ár`, then `43` and `ár` after restarting the provider on the same connection.

For the chat check, copy the two resources and CFG from `tests/fixtures/chat_refresh` to a disposable profile with the 38781 system chat resource available. Run the CFG, then `refresh` and `restart chat`. All five server log markers matched `expected.txt`. A signed FiveM client is still needed to verify input and rendering in the game.

## Developer commands

| Task | Command |
| --- | --- |
| Run workspace tests | `cargo xtask test` or `cargo xtask test --release` |
| Check formatting, Clippy, tests and inventory | `cargo xtask verify` |
| Build one Windows EXE | [Prepare the bridge](svadhesive.md), then run `cargo xtask package D:\Builds\Preview` |
| Run the bundled Lua example | `cargo run --locked` |
| Start a custom profile | `cargo run --release --locked -- server.toml +exec server.cfg` |
| Verify starter data | `python -B tools/verification/check_server_setup.py server-data` |

The ESX and QBCore character probes only run with `set fxserver_character_probe 1`. Use a disposable test database for those fixtures.

See [compatibility checks](native-compatibility.md) and [benchmarks](benchmarks.md).
