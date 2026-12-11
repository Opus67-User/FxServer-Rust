# Streaming cache on the NonBrandedMaleV4 clothing pack

## Workload

Three Windows resources were started together in local game mode. Their stream directories contain 4,248 supported files. Six names occur twice in the skins resource. The download protocol addresses files by resource and basename, so the resulting registry has 4,242 entries totaling 3,854,007,785 bytes. Other files in those directories, including PNG previews, do not have a supported streaming extension. The benchmark reads the supplied installation in place. The repository contains no clothing assets.

The unmodified baseline (c02a18a, same server source as 2995288) eagerly read all streamed bytes into a shared 512 MiB download budget. Part 1 alone contains 3,441,786,740 bytes. A packaging failure also left a Lua status slot bound to a destroyed VM. This caused the process to panic during rollback. Independently, the cold scanner rejected duplicate basenames. Part 2 alone (360 entries, 375,835,722 bytes) supplies a successful old-versus-new comparison.

## Results

Median launch to verified HTTP readiness in seconds, with fresh Windows release processes on the same host:

| Workload | Trials per build | Original | Initial working disk-cache prototype | Final |
| --- | ---: | ---: | ---: | ---: |
| Three resources, empty cache | 3 | Exited before ready in all 3 | 17.513 | 7.528 |
| Three resources, existing cache | 3 | Unavailable | 2.344 | 0.576 |
| Part 2 only, empty cache | 5 | 1.366 | - | 0.976 |
| Part 2 only, existing cache | 5 | 0.942 | - | 0.283 |

Across the three paired full-pack trials, the initial working prototype used serial packing, unbuffered extent table decoding and whole-file response buffers. The final implementation improved the empty-cache median by 9.985 seconds (57.0%) and warm startup by 1.768 seconds (75.4%) versus that prototype. These figures compare the complete versions. The full-pack final timings ranged from 7.482 to 7.762 seconds cold and 0.522 to 0.581 seconds warm. The original build cannot supply an end-to-end baseline for this workload.

Part 2 started on the original release. Its cold median improved by 0.390 seconds (28.6%) and its warm median by 0.659 seconds (70.0%). Both improved in all five pairs.

One sequential warm loopback transfer of the full pack took 9.132 seconds of HTTP time on the final build and 24.762 seconds on the prototype. Part 2 took 1.191 seconds on the original and 0.997 seconds on the final build. Each transfer matched every advertised hash and source file. These are single transfer samples. The completed cache including metadata occupied 3,857,204,640 bytes.

## Cache behavior

At 32 MiB of automatic streaming assets, or earlier when the remaining memory budget would be exceeded, the server prepares a file in the existing server-local .fxserver-stream-index-v1 directory. Up to four workers read and hash disjoint groups of files, parse their stream headers, and write disjoint ranges of a temporary file. The server publishes the completed pack by atomic replacement. A resource pack can hold up to 8 GiB. The existing per-file and file-count limits still apply. The 512 MiB budget continues to cover resident payloads. If disk caching is unavailable, resources small enough for memory can still start.

On restart, directory enumeration supplies filenames, sizes and modification times. An unchanged snapshot lets the server read the extent table without loading the asset payloads. HTTP responses read the requested extent in 256 KiB chunks. Holding an open file handle preserves an active response across replacement. A change to the stream snapshot rebuilds the affected resource pack as a unit. Rebuilding requires temporary space for the replacement alongside the previous generation. As with the existing metadata index, changes preserving both file length and timestamp are outside snapshot invalidation.

The first occurrence of an exact basename in sorted resource paths wins. The pinned stock source also retains the first inserted entry. Enumeration order for this pack was verified on Rust only. [Stock stream registration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceStreamComponent.cpp#L447-L455)

## Lua and HTTP controls

The ordinary server benchmark used nine Lua batches per workload and seven HTTP trials per configuration. All 13 workload checksums matched between builds. Lua numbers below are batch medians in ms. Baseline ran first in this control campaign.

| Lua workload | Original | Final |
| --- | ---: | ---: |
| arithmetic | 0.0643 | 0.1209 |
| hash | 5.6282 | 6.7231 |
| convar | 29.0960 | 29.3558 |
| state | 9.4838 | 11.2161 |
| simulation | 3.1599 | 2.9591 |
| named | 3.5186 | 2.5785 |
| hashed | 2.6313 | 2.6782 |
| registry | 129.8848 | 151.4894 |
| kvp | 11.7997 | 13.5826 |
| kvpmutation | 49.8590 | 63.9166 |
| kvpscan | 10.5922 | 10.7796 |
| files | 1199.5483 | 1188.2789 |
| password | 722.7920 | 760.0437 |

HTTP values are median requests/s and median trial p95 latency in ms.

| HTTP / clients | Original req/s | Final req/s | Original p95 | Final p95 |
| --- | ---: | ---: | ---: | ---: |
| keep_alive/1 | 1806 | 1690 | 0.721 | 0.787 |
| keep_alive/8 | 2308 | 2223 | 6.585 | 6.341 |
| keep_alive/32 | 2080 | 2092 | 28.724 | 28.804 |
| new_tcp/1 | 112 | 107 | 16.113 | 16.135 |
| new_tcp/8 | 1087 | 1127 | 9.907 | 10.174 |
| new_tcp/32 | 1151 | 1200 | 41.588 | 40.174 |

Formatting and Clippy passed. Debug and release each passed 246 tests with 40 ignored. A malformed stream failed cleanly and the same process started the resource after the file was repaired. All 63 recorded Lua parity scenarios matched between Rust builds. No new stock-client comparison was run. [Raw timing samples](clothing-stream-evidence.zip)

## Reproduction on Windows

Build the baseline and this revision separately with cargo build --release --locked and copy the executables to distinct paths. Run the following in the updated checkout with Python 3.11 or newer. Supply the path to the directory containing the three resource directories.

~~~powershell
$pack = 'C:/Users/Admin/Downloads/NonBrandedMaleV4'
python -B tools/stream_pack_benchmark.py $pack full.json C:/bench/base.exe C:/bench/ship.exe --resources xsnb_male_v4-part1 xsnb_male_v4-part2 xsnb_skins_v4 --trials 3 --verify
python -B tools/stream_pack_benchmark.py $pack subset.json C:/bench/base.exe C:/bench/ship.exe --resources xsnb_male_v4-part2 --trials 5 --verify
~~~

Each trial starts with an empty server cache in a temporary directory, followed by a fresh process with the same cache. The OS file cache is uncontrolled. Build order reverses between trials. Readiness runs from process launch through a successful /info.json and verification of the started resources. Every successful launch also checks the entire advertised filename set. On the first warm trial per build, the benchmark downloads each advertised file through authenticated HTTP and compares its size and SHA-1 against the configuration and the source. Download time sums HTTP calls and excludes local checksum verification. These loopback tests cover the server and transfer path. Client disk caching, rendering, and time to see clothing in GTA were not measured.
