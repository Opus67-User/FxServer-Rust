# Voice target and listener checks

Run the loopback suite with `cargo test --locked -j2 --bin fxserver-rust server::voice`.
The case `multiplexes_http_and_tunnels_voice_for_admitted_players` uses two
authenticated TLS streams and a local game roster. It sends Mumble protobuf
updates and tunneled Opus frames to the Rust server.

On 2026-12-12 Windows revision `7948f78bd` passed all nine voice tests,
including the [two audio decoding checks](mumble-audio-test.md). For both
TLS and encrypted UDP, each direction delivered 25 Opus packets and
24,000 decoded samples. The generated 500 Hz and 1,000 Hz tones accounted
for 99.5% and 98.3% of the measured signal power respectively. These
measurements use generated audio and do not test microphone capture or
in-game playback.

## Control messages

The pinned [UserState handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/messagehandler.cpp#L435-L633)
applies self-deaf and self-mute before checking a requested channel. A missing
destination ends processing before listener changes or plugin context changes.
A valid update with a plugin context applies channel and listener changes
before it stores the context privately. It skips the UserState broadcast, including
the echo to the sender. The test checks the next queued packet on both
connections and verifies that matching contexts preserve position and distance.

## Ordinary UserState changes

For the supported client fields, the relay forwards the edited request.
Session and actor (protobuf fields 1 and 2) come from the authenticated
connection. The relay strips the name and ignores requests for another
session. Self-deafening forces self-mute on. Clearing self-mute also clears
self-deaf. Both corrections are included in the outgoing change. Joining a
channel that the player already listens to appends its listener removal.

The transmitted listener lists preserve order, repeated IDs and unknown IDs.
Only existing channels enter the stored subscription set. A subsequent mute
change omits those lists. A new connection still receives the full stored
state, including the authenticated name and the unique valid subscriptions.

Two intentional limits apply to these changes.

- The [reference mute handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/messagehandler.cpp#L491-L508)
  accepts a mute field for the selected user. Rust keeps server mute under
  server control and strips the client-supplied field. Self-mute remains a
  separate client setting.
- Rust drops a request if either listener list exceeds 257 entries, counting
  duplicates. This allows one entry per supported channel plus the root and
  bounds the size of the repeated fields sent to every recipient.

## Radio and proximity

The [pma-voice radio commands](https://github.com/AvarianKnight/pma-voice/blob/6c9d96ed7a02e30912f1a0ce92629bf9afbbca8c/client/module/radio.lua)
add radio recipients during transmission and clear player targets on release
before restoring call recipients. The [proximity code](https://github.com/AvarianKnight/pma-voice/blob/6c9d96ed7a02e30912f1a0ce92629bf9afbbca8c/client/init/proximity.lua)
also sets channel targets and listener subscriptions.

The test models a radio exchange without an active call. With the receiver
outside the targeted channel and unsubscribed, a combined session and channel
target delivers sequence 22. Replacing the same target with just the channel
must suppress 23. An invalid join combined with a listener addition must
suppress 26. A valid subscription combined with a private context update
restores delivery of 28 without resending the target or announcing the update.
Loopback packets share the outgoing queue with relayed speech and state
updates, so unexpected earlier packets fail the check.

This is local protocol coverage. No pma-voice client scripts, game clients or
stock 38781 comparison ran for these cases. See
[local Mumble voice](local-mumble-voice.md) for prior transport evidence
and limits.
