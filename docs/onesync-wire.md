# OneSync clone wire format

The codec targets GTA V and the CitizenFX revision
`8cbec36a01aedf659430869cddaee6ac1c949d08`, corresponding to the Windows
FXServer 38781 reference.

Client clone and acknowledgement payloads use a four-byte little-endian
message type followed by a raw LZ4 block with an external dictionary. The
client carries these payloads in `msgRoute` addressed to `0xffff`. The two
message type hashes use the lowercase hash variant.

Server clone and acknowledgement packets carry a case-sensitive message
type hash and a little-endian packed 64-bit frame header before a raw LZ4
block. The header stores a 56-bit frame number, a seven-bit one-based
fragment index, and a final-fragment flag in the low bit. Clone fragments
in a frame share the same frame number and carry complete records. Only
the final fragment has its flag set. Packet bit fields use
most-significant-bit order. The server sends these packets on the
unreliable data channel.

## Mode and packet widths

The server chooses the mode at startup and returns it in `initConnect`.
The pinned client reads `onesync_big` for player virtualization and
`onesync_lh` for the bit-width change independently. Rust maintains
the fixed-slot local OneSync mode and its 55-session capacity.
`local_onesync_extended_ids = true` sets `onesync_lh` and expands the
object ID pool to 65,534. The allocator keeps zero and 65,535 outside
the pool. The default pool supports IDs through 8,191.
[Pinned handshake](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp#L696)

The extended mode widens the clone and acknowledgment object ID fields,
the length fields in client sync-tree nodes, embedded standing and
occupied-vehicle references, and the request-control event object ID.
Client IDs in clone records are always 16 bits. Clone payload byte
lengths stay 12 bits. Server-issued grants use the existing little-endian
range layout. The object ID and field width change follows the pinned
GTA V bit reader and writer.
[Pinned bit buffer](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/shared/state/RlMessageBuffer.h)

`cargo test --locked uses_the_advertised_clone_width` uses real HTTP
admission and two ENet peers for each mode. It checks the HTTP mode
bits, ENet slots 128 and 127, first object grants, acknowledgment bits,
and peer clone bits for both ID widths. The extended case reserves
lower IDs in the fixture and sends an admitted clone at ID 8,193
through the normal transport. `cargo test --locked reads_extended_sync_tree_lengths`
checks embedded references that cross the 13-bit maximum.

The extended mode was verified on the base client-owned clone branch.
Before enabling it with the other OneSync review branches, verify that
the script world and transport share an extended-size object pool, that
server-created clone nodes emit any embedded 13-bit fields at the
selected width, and that Lua game-event decoders read vehicle-component
IDs at that width. Additional imported node readers that consume
13-bit fields need the same check. Big mode still requires per-recipient
player slot and name announcements, scoped slot reuse, and larger
capacity verification. Stock Windows FXServer 38781 and GTA V 3889
connection tests and ARQ remain open.

## Client dictionary

Provide the raw 65,536 dictionary bytes as a local binary file. The reference
data is the sequence of byte entries in the pinned
[CitizenFX dictionary header](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/shared/state/dict_five_20210329.h).
The expected SHA-256 is
`e3d8f77b3e90bb475910b74feaa6315db4a39b2bb13adfd4585c632d4c0dfdd6`.
The applicable terms for upstream files are stated in the
[CitizenFX license](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/LICENSE).
This repository contains the verification digest and its own codec implementation.
