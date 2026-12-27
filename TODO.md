# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match). Test cases for real clients are in [testing.md](testing.md).

## Commands and settings

- [ ] **`sv_pure_verify_client_settings`.** The value and its timeout are kept, but clients are not checked. The original check runs inside the closed Cfx client and server components ([details](docs/native-compatibility.md#client-settings-check)). Needs a decision from Cfx or a supported way to use their component.

## Other games

- [ ] **RedM with real clients.** Entities and mounts are [synchronized](docs/native-compatibility.md#redm), but only simulated clients were used. Needs the RedM cases in [testing.md](testing.md#redm).
