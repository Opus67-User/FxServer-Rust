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

## Client dictionary

Provide the raw 65,536 dictionary bytes as a local binary file. The reference
data is the sequence of byte entries in the pinned
[CitizenFX dictionary header](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/shared/state/dict_five_20210329.h).
The expected SHA-256 is
`e3d8f77b3e90bb475910b74feaa6315db4a39b2bb13adfd4585c632d4c0dfdd6`.
The applicable terms for upstream files are stated in the
[CitizenFX license](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/LICENSE).
This repository contains the verification digest and its own codec implementation.

## Regular resource event limits

An admitted peer gets 50 client-to-server Lua events per second with a
burst of 200. While that first bucket is empty, excess events use the
75-per-second flood allowance with a burst of 300. Exhausting both
buckets disconnects the peer. Accepted events also consume the byte
allowance of 128 KiB per second with a burst of 384 KiB, counting the
name without its terminator plus the payload. Overrunning the byte
allowance disconnects the peer immediately. Rust retains its existing
application event name cap.

The constants and outcomes follow the
[pinned server event handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/ServerEventPacketHandler.cpp).
Local checks exercise the two count buckets, byte accounting and a
two-peer ENet session where the over-limit peer is the only one removed.
Stock executable comparison and limiter convar overrides remain open.
