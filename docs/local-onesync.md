# Local GTA V 3889 OneSync

The local OneSync configuration targets the GTA V 3889 executable and two
clients on the same host. It replicates client-owned players through the server using the
FiveM clone protocol, with 13-bit object IDs and fixed client slots.

## Start the server

Place the reference OneSync dictionary in `onesync-dictionary.bin` next to
`server.local-onesync.toml`, or set `onesync_dictionary` to an external path.
The startup checks the file size and SHA-256. See the [dictionary format and
pinned source](onesync-wire.md#client-dictionary).

To prepare it from the pinned header, run this from the repository root.

```powershell
$reference = 'https://raw.githubusercontent.com/citizenfx/fivem/8cbec36a01aedf659430869cddaee6ac1c949d08/code/shared/state/dict_five_20210329.h'
$header = (Invoke-WebRequest -Uri $reference).Content
$entries = [regex]::Matches($header, '0x([0-9a-fA-F]{2})\b')
if ($entries.Count -ne 65536) { throw 'Unexpected OneSync dictionary length' }
$dictionary = [byte[]]($entries | ForEach-Object { [Convert]::ToByte($_.Groups[1].Value, 16) })
[IO.File]::WriteAllBytes((Join-Path (Get-Location).Path 'onesync-dictionary.bin'), $dictionary)
```

Start the Rust executable with the OneSync configuration.

```powershell
pwsh -NoProfile -File .\tools\start-fivem.ps1 -Config .\server.local-onesync.toml
```

Connect to `127.0.0.1:30124`. Start the normal FiveM client with `-b3889`
and the second client with `-cl2 -b3889`. FiveM may perform a documented
build switch if a different executable was previously selected. See the
[FiveM two-client guide](https://docs.fivem.net/docs/client-manual/running-two-fivem-clients/).

## Run the two-client probe

After both clients reach the main menu, run the following command from the
repository root. The test reads fresh portions of the two FiveM client logs
and checks that both reported visible remote characters are still in the
Rust roster. It uses the two local DevCon listeners.

```powershell
pwsh -NoProfile -File .\tools\live_fivem_pair.ps1 -ServerAddress 127.0.0.1:30124 -ExpectedGameBuild 3889
```

## Network time on Windows

OneSync admission, time-sync replies, and server clone frames use the Windows
performance counter in milliseconds. This is the clock behind the reference
server's `std::chrono::high_resolution_clock` on Windows. In a two-client
trial with process-relative time, the second client's network time stopped
advancing, and it sent a player create without subsequent player updates.
[Microsoft C++ clock documentation](https://learn.microsoft.com/en-us/cpp/standard-library/steady-clock-struct?view=msvc-170).

After the clock change, both clients sent updates. Some nonempty updates
still failed the Rust sync tree parser because it expected the known nodes
to consume the full byte span. The reference walk does not require the
cursor to reach the end of the declared payload. Rust bounds the tree walk
to that payload, retains the total node size limit, and ignores trailing
bits after the known nodes have been read.

## Windows live verification

On 2026-12-01, two live FiveM processes using GTA V Legacy 3889 joined
`127.0.0.1:30124` over OneSync and spawned at Legion Square. The probe passed
once against the Rust debug executable and once against the release executable.
In both runs the client Lua probes found the other player's living, visible
ped, `MutualVisibility` returned `True` for server IDs `1` and `2`, and the
HTTP roster confirmed both IDs were still connected. The game clone logs
showed remote player creation and subsequent updates in both directions.
When client 2 disconnected after the debug run, client 1 logged deletion of
its remote object and the roster retained only client 1. The checks used
local DevCon and client logs.

The scope is the local player model and its replicated updates and removal.
Public admission, non-player entities, routing buckets, population sync,
and larger OneSync modes remain on the [roadmap](../TODO.md).
