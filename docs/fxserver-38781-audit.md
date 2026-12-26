# FiveM FXServer 38781 comparison

Sampled server behaviour against Windows build 38781, source pinned to [8cbec36a](https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08). This is not line-by-line coverage or a compatibility percentage. Open work is in the [roadmap](../TODO.md), and more results are in [compatibility](native-compatibility.md).

Full older text: <https://github.com/Opus67-User/FxServer-Rust/tree/b590a50f494b2740145ae578653d22d6e8b523dc/docs>

## December 25 follow-up

Rust and stock 38781 ran the same resources on one Windows host.

| Area | Result |
| --- | --- |
| Entity and Player proxies | All 8 rows matched |
| Node callbacks | 18 of 18 lifetime observations matched |
| LAN `getinfo` | 6 challenges matched |
| Ped health | `onPedHealthChanged` and `onPedDeath` use the reference order and arguments |
| State bags | One current value, late joiners get it, equal writes send nothing |
| Ownership | A client-scripted entity returns to its first owner when nobody else is in range |
| Blips and RPCs | Removed blips free capacity. Each ownerless entity has its own queue. |
| Voice | 144,000 bit/s, 32 extra bytes per packet, rejected packets not charged |
| Startup fixture (December 26) | 17 of 17 rows matched |

Kept because stock does the same: a channel change sent with `plugin_context` is not broadcast, an invalid channel stops a self-mute update, and the listing `private` flag depends on master order.

Remaining difference: stock runs the immediate callback before the promise continuation. This server runs it after, as Node.js does.

#### Server profile from the Cfx Portal

- Stock 38781 does not load the Portal profile itself. After a stock heartbeat, Cfx returns it at `https://frontend.cfx-services.net/api/servers/single/CODE`.
- The same heartbeat from Rust was accepted, but Cfx replaced the name with `Invalid server (internal validation failed)`.
- So this server never sends a heartbeat to get the profile. It starts the installed original FXServer with the same key, no resources and a loopback port, reads the published profile and stops it.
- The key is written to a temporary file that is deleted within a few seconds, once the original has read it. If Cfx rate-limits the key check (HTTP 429), the original exits and the saved profile or `server.cfg` is used.
- A profile was still available four minutes after the last stock heartbeat and gone after eight.
- December 26, 2026, with no published profile and no saved file: name and logo loaded 15 to 25 seconds after the start in three runs. No process or key file remained.

Setup steps: [server name and logo](guide.md#server-name-and-logo).

#### Two live clients

Two FiveM Legacy clients ran the `onesync_live_regressions` fixture over loopback on Rust (builds 3889 and 3095) and stock (3889).

| Check | Result |
| --- | --- |
| Late join state bags, deleted bag keys | Same |
| Vehicle after its last owner disconnects | Same |
| Armour, health, scripted NPC kill | Same rows and order. One difference: the first NPC shot healed it to 200 on both, with attacker and weapon only in stock's row. |
| Pistol kill of a player | Same: zero health everywhere, one death event |
| 8,300 blips created and removed | Rust leaves none, stock left 1,697 ([`RemoveBlip`](native-compatibility.md#known-differences-from-stock)) |

Rifles, melee and vehicle damage were not repeated on 3095.

## Player departure

`playerDropped` handlers can read the player's ped and coordinates. Read them before yielding. A player who never synchronized a ped has none. Loopback tests passed for disconnect, quit, shutdown, script kick and timeout. A live comparison is open: see [testing](../testing.md#single-client-checks).

```sh
cargo test --locked --bin fxserver-rust -- departing_ped exposes_player_sync_positions
```

## Classic C# callbacks

- Private and public attributed handlers run. Asynchronous handlers keep stock order (2 of 2 cases).
- Unrestricted member access, skipping IL verification and unmanaged code stay denied.
- Rebuild `Host.exe` and `CitizenFX.Core.Server.dll` together and keep the SHA-256 pins.
- Full host exception handling and signed client comparisons are open. vMenu.Enhanced still [fails to load](managed-vmenu.md).

## Still unverified against stock

| Area | Open |
| --- | --- |
| KVP storage | Stock uses RocksDB, this server SQLite. [Import](guide.md#import-fxserver-kvp-data) a copy and check your data. |
| Raw Node events | Paired stock run |
| Temporary player ID | Ping and last-message values |
| Latent events | Incomplete transfer timeout |
| Profiler | File interchange |
| Commerce | No live Tebex store |
| OneSync, voice, listing | Ownership under packet loss, live playback, directory visibility |

## Local checks

```sh
cargo test --locked stock
python -B tools/native_inventory.py
python -B -m unittest discover -s tests -p test_native_parity.py
```
