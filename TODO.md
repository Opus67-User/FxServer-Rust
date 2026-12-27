# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match). Test cases for real clients are in [testing.md](testing.md).

Both open items need something that is not in this repository. Smaller known differences are listed under [compatibility](docs/native-compatibility.md).

## Commands and settings

- [ ] **`sv_pure_verify_client_settings`.** The value and its timeout are kept, but clients are not checked. Blocked: the original check runs inside the closed Cfx client and server components ([details](docs/native-compatibility.md#client-settings-check)). Needs a supported way to use them.

## Other games

- [ ] **RedM with real clients.** [Entities, mounts and script events](docs/native-compatibility.md#redm) work with simulated clients. Blocked: needs two RedM clients for the cases in [testing.md](testing.md#redm).
