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

## Media transport

The [Windows starter configuration](../tools/server-data/server.toml)
enables voice. Other local presets can enable it explicitly. The embedded
client negotiates a session key and separate nonces over TLS. Its UDP
socket uses the same server port as discovery and game traffic. The first
authenticated datagram establishes the voice endpoint for that session.
Unknown traffic continues through normal discovery and ENet processing.
The server echoes encrypted pings and reports the count of accepted UDP
packets in its TLS ping replies.

Receivers can use different transports. Each receives UDP after a valid
datagram, or the TLS tunnel before that, after five seconds without valid
UDP, after sending tunneled voice, or when the UDP write fails. The
five-second idle fallback is local policy. TLS also handles nonce
resynchronization in either direction. UDP and TLS share a per-sender
audio budget of 72,000 bits per second. Control frames are limited to
8 KiB. UDP datagrams, including their four-byte header, and incoming
tunneled voice payloads are each limited to 1 KiB.

The [packet codec](../src/server/voice/crypt.rs) uses the legacy Mumble
AES-OCB2 format with a three-byte tag and accepts reordered packets up
to 29 positions behind the latest authenticated packet. Its reserved
block handling follows [Mumble's OCB2 implementation](https://github.com/mumble-voip/mumble/blob/master/src/crypto/CryptStateOCB2.cpp).
For a penultimate block starting with fifteen zero bytes, encryption
flips a bit in that block. Decryption rejects reserved final blocks.
These safeguards differ from the older pinned implementation. Local
roster matching and the loopback restriction still apply.

## Routing

The [relay](../src/server/voice/routing.rs) inserts the sender's Mumble
session ID. Normal speech reaches other users of the channel and its
listeners. Targets 1 through 30 select sessions or channels, with one
copy per receiver even when targets overlap. Replacing a target with an
empty list clears it. Target 31 echoes only to the sender. Muted senders
and self-deafened recipients are excluded. Disconnects remove the
departing session from other users' targets.

The embedded client appends three position floats and a sending distance to
each Opus frame. Rust accepts that 16-byte suffix, the older three-float
12-byte suffix, and frames without positions. The relay preserves position
for loopback or matching plugin contexts and removes it for other listeners.
The receiving client applies the spatial attenuation.
[Pinned Opus framing](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-mumble/src/MumbleAudioInput.cpp#L404-L448) ·
[Pinned voice relay](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/client.cpp#L810-L1033)

## Verification

Run `cargo test --locked --bin fxserver-rust server::voice` for the
codec, shared game socket, mixed UDP and TLS routing, nonce recovery,
mute, replay rejection and channel tests. The optional
[two-client audio test](#two-client-mumble-audio-check) checks independent Opus
encoding and decoding over both transports.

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
test. The transport retest below covers encrypted UDP negotiation.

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

On 2026-12-12, a release build with the voice implementation from
`bc505c224` ran the Windows starter resources, local system chat and
`voice_probe` on port 30128. The primary GTA V Legacy 3889 process
reconnected from an earlier session. The second started with
`-cl2 -b3889`. Both joined channel 450, reported 450 for their peer,
read back 15 m and logged a switch to UDP. The
[new Rust capture](../tests/fixtures/onesync_voice_transport/rust-udp.log)
contains all five saved stock observations plus one UDP switch for
the second client. The earlier capture remains available above.
The stock log was reused. No new stock run was made.

The proximity getter measures the client setting. The mode messages
verify bidirectional UDP negotiation. The separate audio tests decoded
100 synthetic packets across two transports. Live microphone playback,
distance attenuation, live whisper and listener playback, and external
voice-server coexistence still need direct comparison.

Pinned references [server transport](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/server.cpp),
[legacy message declarations](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/Mumble.proto),
and [embedded voice client](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-mumble/src/MumbleClient.cpp).

## Two-client Mumble audio check

Use Python on PATH with PyAV built with the libopus encoder and decoder.
The following commands use Python 3.12 in an activated virtual environment.

```sh
python -m pip install av==16.0.1
cargo test --locked relays_decodable_mumble_audio_between_tls_clients -- --ignored --nocapture
```

For the UDP check install PyCryptodome and expose the
[PyMumble 1.6.1](https://pypi.org/project/pymumble/1.6.1/) module
`pymumble_py3.crypto` on the same Python path. The Windows run used
only `pymumble_py3/crypto.py` from the source distribution in an empty
directory under `pymumble_py3`, without an `__init__.py`. Set
`PYTHONPATH` to the parent of this package directory. This avoids
loading desktop audio dependencies. The source archive SHA-256 was
`c17300413dbf2d754a8b1edf0bb599320bc50bc31b799fc8c91ce1d4ca6774fa`.

```sh
python -m pip install pycryptodome
cargo test --locked --bin fxserver-rust server::voice -- --include-ignored --nocapture
```

In UDP mode both clients exchange four encrypted pings before sending
Opus. The client transmits exactly the original payload length plus four
header bytes because PyMumble returns a block-padded buffer. The receiving
client must decrypt each datagram independently.

Each ignored Rust test starts a fresh loopback listener on an ephemeral port,
admits two players directly through the game session API, and gives the
[Python clients](../tools/mumble_audio.py) the temporary public certificate.
Both TLS connections verify the certificate and hostname, authenticate
with distinct roster names and exchange Mumble control frames. Both set
the same plugin context before sending positional audio. The fixture
uses no microphone, playback device, game installation or registration key.

Each direction carries 25 mono Opus packets of 20 ms at 48 kHz, with the
end-of-transmission bit on the last packet. The receiver checks the sender
session, sequence, encoded bytes and four-float position and range suffix.
It decodes the received payload and checks for 960 samples per packet.
After excluding the first frame for codec startup, sine and cosine
projections at the transmitted frequency must account for at least 90%
of the measured power. RMS must be between 4,000 and 12,000 in signed
16-bit sample units.

The fixture measures loopback delivery and decoding. Real-time latency,
spatial playback and retail-client audio parity remain unmeasured.

On Windows with Python 3.12 and PyAV 16.0.1, the isolated Rust listener
delivered 50 of 50 packets through TLS and 50 of 50 through UDP. Each
receiver decoded 24,000 samples per transport with identical measurements.

| Sender to receiver | Tone | RMS | Power at tone |
| --- | ---: | ---: | ---: |
| First to Second | 500 Hz | 8,479.4 | 99.5% |
| Second to First | 1,000 Hz | 8,487.8 | 98.3% |

## Voice target and listener checks

Run the loopback suite with `cargo test --locked -j2 --bin fxserver-rust server::voice`.
The case `multiplexes_http_and_tunnels_voice_for_admitted_players` uses two
authenticated TLS streams and a local game roster. It sends Mumble protobuf
updates and tunneled Opus frames to the Rust server.

On 2026-12-12 Windows revision `7948f78bd` passed all nine voice tests,
including the [two audio decoding checks](#two-client-mumble-audio-check). For both
TLS and encrypted UDP, each direction delivered 25 Opus packets and
24,000 decoded samples. The generated 500 Hz and 1,000 Hz tones accounted
for 99.5% and 98.3% of the measured signal power respectively. These
measurements use generated audio and do not test microphone capture or
in-game playback.

### Control messages

The pinned [UserState handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/messagehandler.cpp#L435-L633)
applies self-deaf and self-mute before checking a requested channel. A missing
destination ends processing before listener changes or plugin context changes.
A valid update with a plugin context applies channel and listener changes
before it stores the context privately. It skips the UserState broadcast, including
the echo to the sender. The test checks the next queued packet on both
connections and verifies that matching contexts preserve position and distance.

### Ordinary UserState changes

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

### Radio and proximity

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
