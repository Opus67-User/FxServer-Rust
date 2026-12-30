# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match), and so are the smaller [known differences](docs/native-compatibility.md#known-differences-from-stock). All test cases for real clients are in [testing.md](testing.md). Finished items are removed.

## Commands and settings

- [ ] **`sv_pure_verify_client_settings`.** The value and its timeout are kept, but clients are not checked, and the console says so. The original check runs inside the closed Cfx client and server components ([details](docs/native-compatibility.md#client-settings-check)). Needs a supported way to use them.

## Linux

- [ ] **Online mode, Asset Escrow and txAdmin.** The [Linux package](docs/linux.md) runs Lua, JavaScript and C#, but only in Local mode. The Cfx components that check a player's sign-in and protected resources are used only on Windows. Porting them needs a Linux computer with a license key for the tests.

## Other games

- [ ] **RedM in the game.** RDR3 entities, mounts and events are [synchronized](docs/native-compatibility.md#redm), but no RedM client has joined yet. The steps are in [testing.md](testing.md#redm).
