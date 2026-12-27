# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match). Test cases for real clients are in [testing.md](testing.md).

## Commands and settings

- [ ] **`sv_pure_verify_client_settings`.** The value and its timeout are kept, but clients are not checked. Needs a capture of a real client on the original server.

## Other games

- [ ] **RedM with real clients.** Entities and mounts are [synchronized](docs/native-compatibility.md#redm), but only simulated clients were used. Needs the RedM cases in [testing.md](testing.md#redm).
- [ ] **RedM game events in scripts.** Events reach other players, but scripts get no `explosionEvent`, `weaponDamageEvent` or similar and cannot cancel them.
