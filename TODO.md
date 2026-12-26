# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match). Test cases for real clients are in [testing.md](testing.md).

## Limits that stop working scripts

FXServer passed the same checks without these limits.

- [ ] **Long Lua loops.** A loop of 400,000 rounds without `Wait` ends with `Lua instruction budget exceeded`. FXServer ran 100 million.
- [ ] **Lua memory.** A resource gets 16 MiB. A table with 200,000 rows fails with `not enough memory`.
- [ ] **Busy JavaScript.** Code that blocks for more than 0.5 seconds stops the whole resource.
- [ ] **Large values.** Events, exports, JSON and `load()` stop at 1 MiB, and state bag values at 16 KiB. JSON with 20,000 rows fails.
- [ ] **Nested exports.** 20 exports calling each other back fail.
- [ ] **JavaScript console.** Only 100 lines per tick are printed, and a line is cut at 4,096 characters.

## Missing for scripts

- [ ] **Lua `coroutine`.** The whole library is hidden from resources.
- [ ] **Lua functions.** `Citizen.Trace`, `RconPrint`, `RconLog`, `defer`, `mat2` to `mat4`, `debug.getmetatable`, `os.rename`, `os.remove`, `os.tmpname`, `string.blob` and extra `math` functions such as `math.round` and `math.clamp`.
- [ ] **JavaScript natives.** 19 are missing, including `GetVehicleColours` and the other vehicle colour natives, `GetColshape*Data`, `RemoveBlip`, `AddConvarChangeListener` and `RegisterConsoleListener`.
- [ ] **JavaScript globals.** `print`, `msgpack`, `EventEmitter2`, several `Citizen` helpers and Node modules without `require`.

## Commands and settings

- [ ] **Commands.** `seta`, `wait` and `cmdlist`.
- [ ] **Settings without effect.** `sv_exposePlayerIdentifiersInHttpEndpoint`, `sv_endpointPrivacy`, `sv_pure_verify_client_settings` and its timeout, `sv_threadedClientHttp`, `sv_useAccurateSends`, `netPort` and `con_disableNonTTYReads`.
- [ ] **`GetRegisteredCommands`.** Settings are not listed, and built-in commands have an empty resource name in place of `internal`.

## Small differences

- [ ] **Native errors.** The text lacks the `native HASH:` prefix. `GetPlayerName(nil)`, `DoesPlayerExist(nil)` and player setters with an invalid ID give no error.
- [ ] **Return values.** `MumbleCreateChannel` and `MumbleSetPlayerMuted` return a random number in place of `false`.
- [ ] **HTTP.** `/` returns JSON in place of the server page, and `/perf` has no content type.

## Other games

- [ ] **RedM.** Players can be [admitted](docs/native-compatibility.md#redm-admission), but RDR3 entities and mounts are not synchronized.
