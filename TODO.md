# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match), and so are the smaller [known differences](docs/native-compatibility.md#known-differences-from-stock). All test cases for real clients are in [testing.md](testing.md). Finished items are removed.

## Asset Escrow

- [ ] **Server scripts of protected resources.** They run in a separate Cfx process, and only exports pass between it and the server. Events, players and entities do not reach it, so most paid scripts with a protected server part cannot work yet. The bridge is in `src/escrow.rs` and `src/components/escrow.cpp`.

## Public server list

- [ ] **Listing.** The server asks to be listed, but Cfx has refused it so far ([details](docs/guide.md#public-server-list)). Not yet tried with a server that Cfx can reach from the internet. Players can join by address. This may need the approval of Cfx.

## OneSync

- [ ] **Rotation and speed of objects and pickups.** `GetEntityRotation`, `GetEntityHeading`, `GetEntityVelocity`, `GetEntityRotationVelocity` and `GetEntitySpeed` always return 0 for them. The original reads the real values. The place is `entity_data` in `src/server/onesync/replication/entity_data.rs`.
- [ ] **Entity lockdown.** `no_dummy` can be set but blocks nothing. The original blocks new map objects from clients there. `strict` and `relaxed` also reject destroyed map objects, such as exploded gas pumps, and parachutes, which the original allows. The check is in `add_entity` in `src/server/onesync/world/entities.rs`.
- [ ] **`GetEntityAttachedTo` for pickups.** It always returns 0, because their attachment is read from the wrong field.
- [ ] **Host vote without OneSync.** `msgHeHost`, with which clients vote for a new host, is ignored.

## Scripts

- [ ] **Files of other resources in JavaScript.** `fs` reaches only the own resource. The original can read every resource, and write to those allowed with `add_filesystem_permission`.
- [ ] **Natives outside the public list.** `CREATE_AUTOMOBILE`, `SET_ENTITY_AS_NO_LONGER_NEEDED`, `SET_SYNC_ENTITY_LOCKDOWN_MODE`, `GET_RESOURCE_KVP`, `GET_RESOURCE_KVP_PROPERTY`, `GET_RESOURCE_RAW_KVP`, `SET_RESOURCE_RAW_KVP` and `SET_RESOURCE_RAW_KVP_NO_SYNC` work in the original with `Citizen.InvokeNative`. Here the call does nothing and gives no error.

## Commands and settings

- [ ] **`sv_pure_verify_client_settings`.** The value and its timeout are kept, but clients are not checked. The original check runs inside the closed Cfx client and server components ([details](docs/native-compatibility.md#client-settings-check)). Needs a supported way to use them.
- [ ] **Smaller settings and commands.** `mumble_adminPass`, `mumble_allowExternalConnections`, `mumble_logLevel`, `mumble_maxClientsPerIP`, `onesync_logFile`, `onesync_workaround763185`, `sv_debugLatentEventAcks`, `con_addChannelFilter`, `con_removeChannelFilter`, `con_channelFilters`, `force_enet_disconnect` and the `script_log` records for txAdmin are missing.

## Linux

- [ ] **C#, Asset Escrow and a download.** C# and protected resources work only on Windows, and there is no Linux release.
- [ ] **Faster answers on Linux.** On Windows JavaScript handles network and background work at once and wakes the server. On Linux it waits for the next server tick, so a transaction with ten queries takes about 0.2 seconds, and work without an open connection, such as `crypto.scrypt`, can wait until the resource is called again. The Windows way in `src/scripting/node.js` needs a second handle for blocking reads there and a test on Linux.

## Other games

- [ ] **RedM.** Players can be [admitted](docs/native-compatibility.md#redm-admission), but RDR3 entities and mounts are not synchronized.
