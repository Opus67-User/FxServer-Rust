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
preserves the client address used by the game admission API.

Zero scenarios have been compared against an executable FXServer 38781 or
retail GTA V client in this milestone.

Pinned references [server transport](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/server.cpp),
[legacy message declarations](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/Mumble.proto),
and [embedded voice client](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-mumble/src/MumbleClient.cpp).
