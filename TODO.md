# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match), and so are the smaller [known differences](docs/native-compatibility.md#known-differences-from-stock). All test cases for real clients are in [testing.md](testing.md).

## Fog of War

- [ ] **Reveal with real clients.** `SetPlayerCanSeeOtherPlayer` and the `bypassFOW` ACE pass with simulated players. The report that an admin with `bypassFOW` cannot see through cover is not reproduced yet. Needs two FiveM clients with a wall between them ([setup](docs/fog-of-war.md)).

## Commands and settings

- [ ] **`sv_pure_verify_client_settings`.** The value and its timeout are kept, but clients are not checked. Blocked: the original check runs inside the closed Cfx client and server components ([details](docs/native-compatibility.md#client-settings-check)). Needs a supported way to use them.

## RedM

- [ ] **Real clients.** [Entities, mounts and script events](docs/native-compatibility.md#redm) pass with simulated clients. Blocked: needs two RedM clients for the cases in [testing.md](testing.md#redm).
- [ ] **Prop set position.** `GetEntityCoords` on a prop set attached to an entity returns its offset instead of its world position.
- [ ] **Health, armour, weapons, attachments and vehicle appearance.** They reach other players, but server natives return default values. The public Cfx source does not describe these fields.
- [ ] **Server-side creation.** `CreateVehicleServerSetter` and similar natives return 0.
- [ ] **Fog of War.** Supports GTA V only and turns itself off on RedM.
