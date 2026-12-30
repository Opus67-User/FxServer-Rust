#!/usr/bin/env bash
set -euo pipefail
[ $# -eq 2 ] || { echo "Usage: package.sh HOSTS_FOLDER OUTPUT.tar.gz" >&2; exit 1; }
hosts=$(readlink -f "$1")
output=$(readlink -m "$2")
cd "$(dirname "$(readlink -f "$0")")/../.."
cargo build --locked --release --bin fxserver-rust
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
root="$stage/FXServer"
mkdir -p "$root/licenses" "$root/resources/[local]"
install -m 755 target/release/fxserver-rust "$hosts/csharp-host" "$hosts/license-host" tools/linux/start.sh "$root"
strip "$root/fxserver-rust"
cp tools/server-data/server.toml tools/server-data/server.cfg LICENSE "$root"
cp -r "resources/[local]/freeroam" "$root/resources/[local]/"
cp vendor/cfx-event/LICENSE "$root/licenses/cfx-LICENSE"
cp vendor/cfx-event/COPYING.LIB "$root/licenses/cfx-COPYING.LIB"
cargo metadata --format-version 1 --locked --filter-platform x86_64-unknown-linux-gnu | python3 -c '
import json, pathlib, re, sys
for package in json.load(sys.stdin)["packages"]:
    print(package["name"], package["version"], "-", package["license"], package["repository"])
    folder = pathlib.Path(package["manifest_path"]).parent
    for file in sorted(folder.iterdir()):
        if file.is_file() and re.match(r"(LICEN[CS]E|COPYING|NOTICE)([-.].*)?$", file.name):
            print(file.read_text(encoding="utf-8", errors="replace"))
for script in "eventemitter2.js", "msgpack.js":
    source = pathlib.Path("src/scripting/node", script).read_text(encoding="utf-8")
    print(script, source[:source.index("*/") + 2], sep="\n")
' > "$root/THIRD-PARTY.txt"
tar -czf "$output" --owner=0 --group=0 -C "$stage" FXServer
sha256sum "$output"
