# Performance TODO

- [ ] [Fresh TCP connections](tools/benchmarks/rust_pair_benchmark.py) — Isolate connection setup from HTTP handling. Eight workers served 6,097 → 5,773 requests/s in longer rounds. Short runs varied. See [P2 measurements](docs/benchmarks.md#network-and-game-ticks).
