# Roadmap

Open bugs and missing features. Test cases for real clients are in [testing.md](testing.md).

## Bugs

- [ ] **Shots seen by other players.** A client 4 m from a scripted shooter saw no `IsPedShooting` and no bullet impact.
- [ ] **Custom map props after a resource restart.** Clients can lose a prop from a map resource while Fog of War still uses it as cover ([steps](docs/fog-of-war.md#props)).

## Missing features

- [ ] **C# support.** Only trusted classic assemblies run. [vMenu.Enhanced](docs/managed-vmenu.md) fails to load, and C# resources cannot export to each other.
- [ ] **RedM.** Players can be [admitted](docs/native-compatibility.md#redm-admission), but RDR3 entities and mounts are not synchronized.
