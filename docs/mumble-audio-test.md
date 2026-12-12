# Two-client Mumble audio check

Use Python on PATH with PyAV built with the libopus encoder and decoder.
The following commands use Python 3.12 in an activated virtual environment.

```sh
python -m pip install av==16.0.1
cargo test --locked relays_decodable_mumble_audio_between_tls_clients -- --ignored --nocapture
```

The ignored Rust test starts a fresh loopback listener on an ephemeral port,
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

This exercises the Rust TCP tunnel on loopback. It does not measure
real-time latency, UDP delivery, spatial playback or retail-client parity.

On Windows with Python 3.12 and PyAV 16.0.1, the isolated Rust listener
delivered all 50 packets. Each receiver decoded 24,000 samples.

| Sender to receiver | Tone | RMS | Power at tone |
| --- | ---: | ---: | ---: |
| First to Second | 500 Hz | 8,479.4 | 99.5% |
| Second to First | 1,000 Hz | 8,487.8 | 98.3% |
