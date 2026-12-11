# Streaming benchmark

Windows startup results for the three NonBrandedMaleV4 clothing resources
(3.85 GB of downloadable assets in Rust). Startup was measured from process
launch until /info.json listed all three resources.

| Server | Empty server cache, median | First restart with cache, median | Trials per condition |
| --- | ---: | ---: | ---: |
| Stock FXServer 38435 under txAdmin | 29.22 s | 19.09 s | 3 |
| FxServer-Rust release (442d6c0) | 3.47 s | 0.91 s | 4 |

The stock run used txAdmin's 600-second resource-start tolerance. Its
timings include supervisor startup and authentication. Rust ran directly.
The campaigns ran on the same Windows host at different times with an
uncontrolled OS file cache. Stock indexed 98 additional PNGs and chose a
different file for one duplicate texture name.

In the Rust run, a restart after replacing one texture took 1.28 s and
replaced 278 MB of cache files. The full 3.85 GB downloaded in 1.136 s
(median of three warm trials with eight concurrent loopback HTTP connections,
including client-side SHA-1 verification). All 4,242 advertised hashes
matched. The benchmark measures server readiness and local HTTP transfer.
GTA rendering time was outside its scope.

[Measurement details and reproduction](incremental-stream-performance.md)
