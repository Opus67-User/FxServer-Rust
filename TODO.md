# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match). Test cases for real clients are in [testing.md](testing.md).

## Missing for scripts

- [ ] **Lua functions.** `string.blob` with its `blob_pack` and `blob_unpack`, `utf8.strcmputf8i`, `Citizen.LoadNative`, `Citizen.Graph` and the `Citizen.Set*Routine` functions.
- [ ] **JavaScript globals.** `EventEmitter2`, the `msgpack` codec classes, and `Citizen` helpers such as `makeRefFunction` and `getResourceTempPath`.

## Commands and settings

- [ ] **Commands.** `seta`, `wait` and `cmdlist`.
- [ ] **Settings without effect.** `sv_exposePlayerIdentifiersInHttpEndpoint`, `sv_endpointPrivacy`, `sv_pure_verify_client_settings` and its timeout, `sv_threadedClientHttp`, `sv_useAccurateSends`, `netPort` and `con_disableNonTTYReads`.
- [ ] **`GetRegisteredCommands`.** Settings are not listed, and built-in commands have an empty resource name in place of `internal`.

## Small differences

- [ ] **Native errors.** The text lacks the `native HASH:` prefix. `GetPlayerName(nil)`, `DoesPlayerExist(nil)` and player setters with an invalid ID give no error.
- [ ] **Export errors.** An export that fails after it yielded reports `nil` in place of the error text.
- [ ] **Return values.** `MumbleCreateChannel` and `MumbleSetPlayerMuted` return a random number in place of `false`.
- [ ] **HTTP.** `/` returns JSON in place of the server page, and `/perf` has no content type.

## Other games

- [ ] **RedM.** Players can be [admitted](docs/native-compatibility.md#redm-admission), but RDR3 entities and mounts are not synchronized.
