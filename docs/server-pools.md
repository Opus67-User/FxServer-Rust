# Server pool size requests

`increase_pool_size <pool> <additional entries>` accepts two arguments in
`server.cfg`, on the command line with a leading `+`, or in the running
console. The existing command ACL applies. For example, with GTA V selected
and the corresponding entries present in the Cfx limits, use

```cfg
increase_pool_size Object 2
increase_pool_size Building 1
```

The first numeric request loads the public [FiveM limits](https://gss.cfx-services.net/v1/public/pool-size-limits/fivem)
or [RedM limits](https://gss.cfx-services.net/v1/public/pool-size-limits/redm)
synchronously. The existing HTTP helper limits the response to 100 KiB
and waits up to 30 seconds. A failed request is retried on the next command.
Names are case sensitive. Zero and the exact maximum are valid. A repeated
name replaces its previous increase. The command keeps the previous value
on validation failure, subject to the upstream `moo` debugging override.

The server publishes a compact JSON string in `/info.json` under
`vars.sv_poolSizesIncrease`. Its initial value is the empty string.
The example yields `{"Building":1,"Object":2}`. This internal variable
rejects ordinary assignments and script setters. Existing connections
receive no replicated convar update.

## Reference and scope

The pinned [server command](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp#L417-L447)
passes the [console integer](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/console/Console.Commands.h)
to [pool validation](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/pool-sizes-state/src/PoolSizesState.cpp)
as an unsigned 32-bit value. The [joining client](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net/src/NetLibrary.cpp#L1721-L1736)
reads the server-info string. Rust discards cached limits if a change
of title fails to load fresh limits. The pinned implementation can retain
the previous title's limits on failure. Rust requires unsigned 32-bit
integers in the limits response.

Run `cargo test --locked scripting::administration::pools` for offline
checks of integer conversion, limit loading, retries, title changes,
console dispatch and publication. Windows FXServer 38781 comparisons
were unavailable without a registration key. No stock matches or
in-game allocation results are claimed.

## Windows process checks on 2026-12-12

Started the Rust debug executable with a temporary TOML file, loopback
port zero and `+exec server.cfg`. Both runs used the live Cfx endpoints.
Read `/info.json`, issued `increase_pool_size Object 0` on stdin between
attempts to overwrite the internal variable with `sets` and `setr`, then
read the changed status version and its pool string.

| Game | Accepted at startup | Rejected at startup | Final string |
| --- | --- | --- | --- |
| gta5 | Object 2, Building 1 | Object 2001, object 1 | `{"Building":1,"Object":0}` |
| rdr3 | Object 2, CAnimalGroupMember 1 | CAnimalGroupMember 111, object 1 | `{"CAnimalGroupMember":1,"Object":0}` |

Repeated the GTA V run with a Lua resource started before the cfg.
`GetConvar` returned the empty string after attempted overrides via TOML,
`SetConvar`, `SetConvarReplicated` and `SetConvarServerInfo`.
`AddConvarChangeListener` observed exactly three changes to the canonical
name, one for each accepted command across startup and live execution.
The limits can change independently of the server binary.

## Paired Windows 38781 check on 2026-12-13

On two fresh loopback LAN servers with eight slots, issue the first
command in the CFG and the others on stdin. Read
`/info.json` → `vars.sv_poolSizesIncrease` after each command. The five
strings below matched in order with the live GTA V limits.

| Request | Published JSON |
| --- | --- |
| Object 2 | `{"Object":2}` |
| UnknownFixturePool 1 | `{"Object":2}` |
| Object 2001 | `{"Object":2}` |
| Building 1 | `{"Building":1,"Object":2}` |
| Object 0 | `{"Building":1,"Object":0}` |

Both servers issued a local session for protocol 12 and game build
3889, and the final string was unchanged after `initConnect`. This checks
what a joining peer can read. Client allocation and switching title
while the limits service is unavailable remain unverified.
