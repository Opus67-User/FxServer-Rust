# Done

Finished roadmap items, newest first. Open work is in [TODO.md](TODO.md). An item here is finished in code and passes the automated tests. Cases that still need real clients are in [testing.md](testing.md).

## December 27, 2026

- [x] **RedM prop set position.** `GetEntityCoords` on a prop set attached to an entity returns its world position and follows the entity.
- [x] **RedM server natives compared.** Default values for health, armour, weapons and vehicle appearance, and no server-side creation, are [the same as in the public Cfx source](docs/native-compatibility.md#redm). No code change was needed.
- [x] **Windows checks.** The portable setup test uses its own resource catalog again. It stopped working when the shared helper was removed.
- [x] **Checks on macOS.** The test suite and Clippy pass there. Two tests accept platform rounding outside Windows.
- [x] **Forwarded natives on RedM.** The ones that can work are [listed](docs/native-compatibility.md#forwarded-natives-on-redm).
- [x] **RedM script events.** Scripts receive 12 game events, such as `explosionEvent` and `weaponDamageEvent`, and can stop them with `CancelEvent()`.
- [x] **RedM OneSync.** All 30 RDR3 entity types and mounts are [synchronized](docs/native-compatibility.md#redm). Tested with simulated clients.
- [x] **`SetCanSeePlayer`.** Hides a player, or turns [Fog of War](docs/fog-of-war.md#control-who-is-visible) off for what one player sees. It replaces `SetPlayerCanSeeOtherPlayer`. Tested with simulated players.
