# Roadmap

Open bugs and missing features, most important first. Measured results are in [compatibility](docs/native-compatibility.md#measured-match), and so are the smaller [known differences](docs/native-compatibility.md#known-differences-from-stock). All test cases for real clients are in [testing.md](testing.md). Finished items are removed.

## Public server list

- [ ] **Listing.** The server asks to be listed, but Cfx has refused it so far ([details](docs/guide.md#public-server-list)). Not yet tried with a server that Cfx can reach from the internet. Players can join by address. This may need the approval of Cfx.

## Asset Escrow

- [ ] **Temporary folder stays behind.** Sometimes a stopped server leaves `fx-resource-...` with about 0.4 MB in the Windows temp folder. The delete in `src/escrow.rs` fails while Windows still holds the DLL of the ended process. The folder holds no license key.

## Commands and settings

- [ ] **`sv_pure_verify_client_settings`.** The value and its timeout are kept, but clients are not checked. The original check runs inside the closed Cfx client and server components ([details](docs/native-compatibility.md#client-settings-check)). Needs a supported way to use them.

## Linux

- [ ] **C#, Asset Escrow and a download.** C# and protected resources work only on Windows, and there is no Linux release.
- [ ] **Faster answers on Linux.** On Windows JavaScript handles network and background work at once and wakes the server. On Linux it waits for the next server tick, so a transaction with ten queries takes about 0.2 seconds, and work without an open connection, such as `crypto.scrypt`, can wait until the resource is called again. The Windows way in `src/scripting/node.js` needs a second handle for blocking reads there and a test on Linux.

## Other games

- [ ] **RedM.** Players can be [admitted](docs/native-compatibility.md#redm-admission), but RDR3 entities and mounts are not synchronized.
