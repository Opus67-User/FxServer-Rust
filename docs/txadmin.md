# txAdmin child lifecycle probe

Run from the checkout with Node.js and a trusted, unmodified Windows FXServer
38781 monitor directory. The probe executes its JavaScript entry point, so
only use a trusted installation. The VM context is not a security boundary.

```powershell
cargo build --locked
node --test tests/txadmin.test.mjs
node tools/txadmin.mjs target/debug/fxserver-rust.exe C:/FXServer/citizen/system_resources/monitor
```

The [launcher notes](native-compatibility.md#bundled-system-resources)
describe the dedicated stock monitor process. In the probe, Node supplies
the server identity and convars to the installed 8.1.2 entry point and
records module requests without loading their targets. The three checks
cover no mode, monitor mode (dashboard core), and server mode (heap reporter).

The installed monitor's `core/index.js` supplies the child argument suffix
`+set txAdminServerMode true +exec server.cfg`, the HTTP health contract,
and the host shutdown command. The probe uses this subset directly with a
temporary TOML file for an ephemeral IPv4 loopback listener. The child
environment excludes all `CFX_*` entries. A Lua resource
reads the child's actual mode convars. The probe requires HTTP 200 without
redirection, validates the client count and optional numeric slot limit,
and checks the CFG's generation-specific hostname. It writes
`quit "host shutting down"` to stdin and waits for exit code zero before
launching again from the same directory. A 15-second deadline per child
forces cleanup on stalls and fails the run.

On 2026-12-12 with Node 26.14.0 on Windows, all three module checks and
four Node tests passed. Two launches of the existing Rust debug executable
reported zero clients and 12 slots, distinct hostnames and clean exits.
The second launch followed the first child's exit.

This is a compatibility probe. It does not change Rust startup without a
CFG, start the actual txAdmin dashboard or child resource, or test IPC,
authenticated management, heap reports, crash recovery or a live stock
server. A successful run establishes no stock end-to-end parity count.
