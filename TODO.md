# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match), and so are the smaller [known differences](docs/native-compatibility.md#known-differences-from-stock). All test cases for real clients are in [testing.md](testing.md). Finished items move to [DONE.md](DONE.md).

Every open item needs something outside this repository.

## Commands and settings

- [ ] **`sv_pure_verify_client_settings`.** The value and its timeout are kept, but clients are not checked. The original check runs inside the closed Cfx client and server components ([details](docs/native-compatibility.md#client-settings-check)). Needs a supported way to use them.

## RedM

- [ ] **Fog of War.** Supports GTA V only and turns itself off on RedM. The original has no Fog of War. Needs collision data from an RDR3 installation and a tool that can read it.
