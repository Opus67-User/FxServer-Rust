# Two-client Mumble audio check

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
