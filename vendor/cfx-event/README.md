# Cfx event header

`EventCore.h` comes from [CitizenFX fivem at 8cbec36](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/shared/EventCore.h).
Trailing whitespace was removed on 2026-12-13. The original SHA-256 is
`7f7be686279501e564f55fa558bafdccdd8157489d13a02451e1911ac8d1a4d9`.

The [upstream notice](LICENSE) covers this header under the [GNU Library
General Public License version 2](COPYING.LIB). The Windows MSVC build
includes the header in the server creation bridge. To rebuild with a
modified header, replace this file and run `cargo build --locked`.
