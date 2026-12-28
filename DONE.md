# Done

Finished roadmap items, newest first. Open work is in [TODO.md](TODO.md). An item here is finished in code and passes the automated tests. Cases that still need real clients are in [testing.md](testing.md).

## December 28, 2026

- [x] **Fog of War against forged client data.** A forged camera, seat, position or speed no longer shows players behind cover ([details](docs/fog-of-war.md#forged-client-data)). Tested with simulated attacks.
- [x] **Fog of War at corners.** Players are sent before they come around a corner and do not blink when they step back. The server predicts the movement from speed and ping ([details](docs/fog-of-war.md#how-visibility-works)). Tested with simulated players.

## December 27, 2026

- [x] **Windows checks.** The portable setup test uses its own resource catalog again. It stopped working when the shared helper was removed.
- [x] **Checks on macOS.** The test suite and Clippy pass there. Two tests accept platform rounding outside Windows.
- [x] **`SetCanSeePlayer`.** Hides a player, or turns [Fog of War](docs/fog-of-war.md#control-who-is-visible) off for what one player sees. It replaces `SetPlayerCanSeeOtherPlayer`. Tested with simulated players.
