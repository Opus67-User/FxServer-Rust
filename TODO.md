# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match). Test cases for real clients are in [testing.md](testing.md).

## Missing for scripts

- [ ] **Lua functions.** `string.blob` with its `blob_pack` and `blob_unpack`, `utf8.strcmputf8i`, `Citizen.LoadNative`, `Citizen.Graph` and the `Citizen.Set*Routine` functions.
- [ ] **JavaScript globals.** `EventEmitter2`, the `msgpack` codec classes, and `Citizen` helpers such as `makeRefFunction` and `getResourceTempPath`.

## Commands and settings

- [ ] **`sv_pure_verify_client_settings`.** The value and its timeout are kept, but clients are not checked.
- [ ] **Order.** After `vstr NAME;COMMAND`, stock runs `COMMAND` first. A `wait` in a file that `server.cfg` loads holds back the rest of `server.cfg` too.

## Small differences

- [ ] **State bags.** `SetStateBagValue` with a damaged payload gives an error. Stock ignores it.
- [ ] **HTTP.** `/files/` returns 404 in place of 400, and a file of an unknown resource 403 in place of 404.

## Other games

- [ ] **RedM.** Players can be [admitted](docs/native-compatibility.md#redm-admission), but RDR3 entities and mounts are not synchronized.
