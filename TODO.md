# Roadmap

Open bugs and missing features. Test cases for real clients are in [testing.md](testing.md).

## Bugs

- [ ] **Kill desync in PvP.** The shooter sees the victim die, but the victim stays alive. Seen in Redzone, not on stock FXServer with the same resources. A scripted pistol kill between two clients works on [builds 3889 and 3095](docs/fxserver-38781-audit.md#december-25-follow-up). The `[sebzes]` log lines (convar `dream_sebzesdiag`) show whether the framework cancels the event.
- [ ] **Shots seen by other players.** A client 4 m from a scripted shooter saw no `IsPedShooting` and no bullet impact.
- [ ] **Custom map props after a resource restart.** Clients can lose a prop from a map resource while Fog of War still uses it as cover ([steps](docs/fog-of-war.md#props)).

## Missing features

- [ ] **C# support.** Only trusted classic assemblies run. [vMenu.Enhanced](docs/managed-vmenu.md) fails to load, and C# resources cannot export to each other.
- [ ] **RedM.** Players can be [admitted](docs/native-compatibility.md#redm-admission), but RDR3 entities and mounts are not synchronized.
