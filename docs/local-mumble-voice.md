# Local Mumble voice

Set `local_voice = true` in a server TOML file that already has
`local_game = true`. The built-in voice listener is opt-in. It accepts TLS
Mumble connections on the same TCP endpoint that continues to serve plain HTTP.
The server generates an in-memory loopback certificate on startup. It keeps
voice connections on loopback.

The listener expects the embedded CitizenFX version and an Opus-capable
client. The Mumble username is `[net id] player name`. The net ID, name,
and peer IP must match a connected game session, and each game session gets
one Mumble connection. This local identity check uses the game roster and
the embedded client's normal fields. It does not add a per-player secret
to the voice handshake. A voice connection expires when its game session
closes or when the client goes idle.

The server announces Root and the available game channels, assigns a voice
session ID, responds to pings, and handles channel and mute updates. Lua
resources can call `MumbleCreateChannel`, `MumbleSetPlayerMuted`, and
`MumbleIsPlayerMuted`, either by name or by their pinned native hashes.
Channels created by Lua survive the departure of their users. An embedded
client can create a temporary `Game Channel N`, which is removed after its
last user leaves.

Opus packets sent through the Mumble TCP tunnel are forwarded within the
sender's voice channel or returned to the sender for a loopback target.
The server inserts the authenticated Mumble session ID before relaying
audio and honors mute and self-deafen state. It limits incoming control
frames to 8 KiB, individual voice packets to 1 KiB, and tunneled audio to
72,000 bits per second per sender.

The embedded client appends three position floats and a sending distance to
each Opus frame. Rust accepts that 16-byte suffix, the older three-float
12-byte suffix, and frames without positions. The relay preserves the bytes
for the receiver.
[Pinned Opus framing](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-mumble/src/MumbleAudioInput.cpp#L404-L448)

The local server sends the legacy crypt setup and reports zero UDP packets
in ping responses so a compatible client can select TCP fallback. The
stock build also transports encrypted UDP media and has voice targets,
channel listeners, and proximity controls. Those paths and the embedded
client's fallback timing require a live comparison. The local server's
exact game-roster name/IP check and loopback restriction are stricter than
the stock net-ID check.

## Verification

`cargo test --locked multiplexes_http_and_tunnels_voice_for_admitted_players`
runs a normal Lua resource with admitted local game-roster entries. Two
independent TLS clients exercise authentication, duplicate and mismatched
identity rejection, the Mumble channel and codec handshake, isolated Opus
delivery, server mute transitions, ping, session replacement, and temporary
channel cleanup. The same listener processes a plain HTTP request and
preserves the client address used by the game admission API. The receiver
also checks that both lengths of positional audio are forwarded unchanged.

The [embedded connection probe](../tests/fixtures/onesync_voice_connection/)
uses the retail GTA V Legacy 3889 client. An earlier Rust run reached the
Mumble TLS endpoint, but the client rejected the certificate's year-4096
expiration. The certificate now starts one day before the server clock
and expires 3,650 days after startup. The live Rust TLS endpoint served
that validity interval. Two clients reported successful Mumble connection
and membership in channel 450 on both Rust and Windows FXServer 38781,
for four matching records. The stock client log also showed the switch
to UDP. Local HTTP multiplexing and tunneled audio pass the TLS regression
test. Voice media, proximity, whispers, listeners, and external voice
coexistence remain open.

For the connection check, start the resource with `local_game = true`
and `local_voice = true` on Rust. For Windows FXServer 38781, use the
same fixed-slot setup as the network event comparison and put the
repository spawn script before the probe client script in the temporary
manifest. Connect both 3889 clients and compare `VOICE-PROBE|connected`
and `VOICE-PROBE|channel` in their console logs.

### Embedded client transport

The [transport probe](../tests/fixtures/onesync_voice_transport/) waits
for Mumble connection and joins channel 450. Install it as `voice_probe` with
the same stock and Rust settings as the connection probe. Use a fresh pair
of GTA V Legacy 3889 processes for each runtime. Once both clients print
`VOICE-LIVE|joined|true`, enter `voice_sample 1` on the primary client and
`voice_sample 2` on the secondary. Each client reports its own channel,
the other player's channel, and the directly queried value after setting
the local talker proximity to 15 m. Also record the Mumble client's
UDP or TCP mode message, if present, after the connection stabilizes.

On Windows FXServer 38781, both GTA V Legacy 3889 clients joined and
reported channel 450 for themselves and each other, with a proximity
readback of 15 m. The primary logged a switch to UDP mode before sampling.
Both clients on Rust release `2a8f080` matched all four join and sample
records. The Rust sessions used the GTA client processes returned to the
menu by the clone test. Neither client reported a Mumble mode switch in
the 30 seconds after the samples. The pinned embedded client starts with
UDP disabled and switches after successful UDP traffic in both directions.
[Stock transport records](../tests/fixtures/onesync_voice_transport/stock.log) ·
[Rust transport records](../tests/fixtures/onesync_voice_transport/rust.log) ·
[Pinned client transport](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-mumble/src/MumbleClient.cpp#L935-L965)

The proximity getter checks the client setting. A transport-mode message
checks the Mumble client's negotiation. Measuring delivery requires a
controlled audio source and an independent receiving client. The
Rust-only TLS regression uses synthetic Opus packets and verifies receipt
in the same channel, isolation after changing channels, and server mute.

Pinned references [server transport](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/server.cpp),
[legacy message declarations](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/Mumble.proto),
and [embedded voice client](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-mumble/src/MumbleClient.cpp).
