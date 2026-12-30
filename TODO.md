# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match), and so are the smaller [known differences](docs/native-compatibility.md#known-differences-from-stock). All test cases for real clients are in [testing.md](testing.md). Finished items are removed.

## Commands and settings

- [ ] **`sv_pure_verify_client_settings`.** The value and its timeout are kept, but clients are not checked, and the console says so. The original check runs inside the closed Cfx client and server components ([details](docs/native-compatibility.md#client-settings-check)). Needs a supported way to use them.

## Linux

- [ ] **Prove Online mode and Asset Escrow.** The [Linux package](docs/linux.md) loads the original Cfx components and reports a refused key. A successful license check, a player sign-in and a protected resource need a real license key. The steps are in [testing.md](testing.md#linux).
- [ ] **txAdmin and the server profile of the Cfx Portal.** Both work only on Windows.

## Other games

- [ ] **RedM in the game.** RDR3 entities, mounts and events are [synchronized](docs/native-compatibility.md#redm), but no RedM client has joined yet. The steps are in [testing.md](testing.md#redm).
