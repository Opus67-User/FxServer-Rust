# Benchmarks

## FXServer 38781 vs FxServer-Rust

On Windows with an i7-13700H, Rust `dad84fb3b` was faster on 16 of 18 Lua workloads in both launch orders. All checksums matched. Registry reads were slower and password timing varied by order.

| HTTP, 8 keep-alive workers | Rust | FXServer |
| --- | ---: | ---: |
| Requests per second | 11,963 | 6,483 |
| p95 latency | 1.37 ms | 2.02 ms |

Stock closed some connections and led with 32 fresh TCP workers. These local tests do not measure gameplay latency or player capacity.

[Raw data](observations/2026-12-12/stock-vs-rust.json) · [Reproduce](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/benchmarks.md#reproduce)

## Resource startup

On a Ryzen 5 5500, starting 128 resources without scripts took 245 ms on `dcbf5b6` and 821 ms on `cc8a427`. Peak working set fell from 84.1 to 11.9 MiB. Fresh TCP throughput fell 8.3% in one control.

[Raw data](observations/2026-12-13/resources/) · [Reproduce](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/benchmarks.md#reproduce-the-resource-tests) · [Earlier measurements](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/benchmarks.md#earlier-measurements)
