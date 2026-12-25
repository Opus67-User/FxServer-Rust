import argparse
import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path
from statistics import median

from portable_install import check_static_files
from txadmin_startup import measure


MAP_SHA = "87013eed8b38c376883d1935aa08a8fa476373437a37d61196ecf78265c6846b"
GZIP_SHA = "6bce0aa41ce5407cd2f9d352e83300afc889dcb01afad05966ad208f4a3269c8"


def prepare(args, root):
    source = args.runtime / "citizen/system_resources/monitor/panel/index-lfmle4vp.v800.js.map"
    if hashlib.sha256(source.read_bytes()).hexdigest() != MAP_SHA:
        raise ValueError("Unexpected txAdmin 8.1.3 source map")
    cache = root / "map.gz"
    subprocess.run([
        args.node, "-e",
        "const fs = require('node:fs');"
        "fs.writeFileSync(process.argv[2], require('node:zlib').gzipSync("
        "fs.readFileSync(process.argv[1]), {chunkSize:65536, level:4}));",
        source, cache,
    ], check=True)
    if hashlib.sha256(cache.read_bytes()).hexdigest() != GZIP_SHA:
        raise ValueError("Unexpected gzip bytes. Check the Node version")
    wrapper = Path(__file__).resolve().parents[2] / "src/portable/monitor.cjs"
    text = wrapper.read_text(encoding="utf-8")
    overrides = {
        "let next = 0;": "let next = 0, hits = 0;",
        "file.gz = await compress(file.raw);": f"""
            if (file.raw.length === {source.stat().st_size}) {{
                const digest = b => require("node:crypto").createHash("sha256").update(b).digest("hex");
                if (digest(file.raw) !== "{MAP_SHA}") throw Error("Source changed");
                file.gz = await require("node:fs/promises").readFile({json.dumps(str(cache))});
                if (digest(file.gz) !== "{GZIP_SHA}") throw Error("Cache changed");
                hits++;
            }} else file.gz = await compress(file.raw);
        """,
        "}, worker));": '}, worker)); if (hits !== 1) throw Error("Expected one cache hit");',
    }
    for marker, replacement in overrides.items():
        if text.count(marker) != 1:
            raise ValueError(f"Unexpected wrapper near {marker}")
        text = text.replace(marker, replacement)
    cached = root / "cached.cjs"
    cached.write_text(text, encoding="utf-8")
    return {"normal": wrapper, "cached": cached}


def compare(args, root):
    wrappers = prepare(args, root)
    rows = {name: [] for name in wrappers}
    checks = []

    def verify(status, port):
        if status["vars"]["txAdmin-version"] != "8.1.3" or sorted(status["resources"]) != [
            "hardcap", "monitor", "rust_client"
        ]:
            raise ValueError("Unexpected txAdmin version or game resources")
        assets = check_static_files(args.runtime.parent, port)
        if checks and checks[0] != assets:
            raise ValueError("The panel served different bytes")
        checks.append(assets)

    for i in range(-1, args.rounds):
        for name in reversed(wrappers) if i % 2 else wrappers:
            args.wrapper = wrappers[name]
            with tempfile.TemporaryDirectory() as work:
                row = measure(args, Path(work), verify=verify)
            if i >= 0:
                rows[name].append(row)
    return {"samples": rows, "assets": checks[0], "checked_launches": len(checks)}


def main():
    parser = argparse.ArgumentParser(description="Compare private txAdmin startup with a verified gzip file on Linux")
    parser.add_argument("output", type=Path)
    parser.add_argument("runtime", type=Path)
    parser.add_argument("game", type=Path)
    parser.add_argument("dictionary", type=Path)
    parser.add_argument("--node", default="node")
    parser.add_argument("--rounds", type=int, default=12)
    args = parser.parse_args()
    args.runtime = args.runtime.resolve(strict=True)
    if sys.platform != "linux" or args.runtime.name != "txRuntime" or args.rounds < 1:
        parser.error("Use a prepared txRuntime directory on Linux and positive rounds")
    with tempfile.TemporaryDirectory() as work:
        result = compare(args, Path(work))
    args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    for field in ("panel_ms", "game_ms"):
        print(field, {k: median(r[field] for r in v) for k, v in result["samples"].items()})


if __name__ == "__main__":
    main()
