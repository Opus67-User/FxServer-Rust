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

## Local NAK recovery

The local server uses the OneSync negative acknowledgment path. For a
valid missing-frame report, it retries a create that was sent in the
reported range and resends the current full sync state when its last
update fell in the range. A missing fragment is reported using the
same frame index for both ends of the missing range. A matching
removal is queued for retry, and reuse of that network ID remains
blocked for the recipient until the removal retry window allows it.

The regression tests send raw compressed client packets through
`OneSync::route` and decode the server's numbered, compressed clone
fragments. They omit a middle fragment and verify recovery of its
creates, omit a sync frame and verify the replacement's exact payload,
and omit a removal before reusing its ID with a new uniqifier. A late
positive create acknowledgment cannot clear an already scheduled
recreation. Lua player scope emits one enter and one exit across a lost
or retried creation.

Run `cargo test --locked server::onesync::replication` to reproduce
the deterministic wire tests. They exercise local NAK recovery
without launching a GTA V client. Stock Windows FXServer 38781 under
packet loss and positive-acknowledgment mode are separate open
verification targets.
[Pinned server NAK handling](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L4353) ·
[Pinned NAK packet declaration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/GameStateNAck.h)

## Client dictionary

Provide the raw 65,536 dictionary bytes as a local binary file. The reference
data is the sequence of byte entries in the pinned
[CitizenFX dictionary header](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/shared/state/dict_five_20210329.h).
The expected SHA-256 is
`e3d8f77b3e90bb475910b74feaa6315db4a39b2bb13adfd4585c632d4c0dfdd6`.
The applicable terms for upstream files are stated in the
[CitizenFX license](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/LICENSE).
This repository contains the verification digest and its own codec implementation.
