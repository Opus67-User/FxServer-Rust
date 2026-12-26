# Managed C# and vMenu Enhanced

> **The released vMenu Enhanced 1.0.22 does not load.** CLR verification rejects its `init` setters (`VerificationException`). The resource stops and the server keeps running.

| File | SHA-256 |
| --- | --- |
| `vMenu.Legacy.Core.Server.net.dll` | `A0FC2ED0770AB25BDB1527BE7DCCBD3B9B36A88BA50547B89CC0667EB877BAB3` |
| `vMenu.Enhanced.Data.dll` | `9B30E1B01D95747A61DC6B4AFA429AFAB8BE21FEA5E9BEE64F15D77619E7EDCE` |

A rebuild with changed source got further but still failed. No rebuild is supported.

## What the classic host supports

- Trusted assemblies pinned by SHA-256, in a restricted domain with IL verification.
- Events with a first `[FromSource]` parameter (`Player` or `string`), commands, ticks, local exports, KVP, ACE and player queries, convar listeners, `SetHttpHandler`.
- Reads of the current resource's files, up to 1 MiB.

Not supported: cross-resource exports, connection deferrals, incremental HTTP responses, custom `SynchronizationContext` and `TaskScheduler` types.

## Limits

| Item | Limit |
| --- | --- |
| Inbound event | 24 KiB, 64 arguments, 16 levels, 4,096 elements |
| Call from C# to the server | 16,384 UTF-16 units |
| HTTP request body | 49,134 bytes, then 413 |
| Pending HTTP replies | 64, expire after 30 seconds |

## vMenu network worker

The network script runs on the default `node_executable` only when pinned. Verify the DLLs first.

```toml
[node_module_sha256]
'vMenu.Enhanced' = '6887daeaaf269603e8dc9ee6989458f3642d75bd9f6f49476807d60eaed81840'
```

## Check the host

Set `FX_CLASSIC_REFERENCE` to the stock `citizen\clr2\lib\mono\4.5\ref\CitizenFX.Core.Server.dll`, then:

```powershell
cargo test --locked --bin fxserver-rust managed_
```

No game client was used.
