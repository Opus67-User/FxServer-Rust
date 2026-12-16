import argparse
import hashlib
import shutil
import sqlite3
import subprocess
import sys
import tempfile
from contextlib import closing
from pathlib import Path
from unittest import TestCase

from rocksdict import Options, Rdict

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools.import_stock_kvp import import_store


def snapshot(directory):
    return {
        path.relative_to(directory): hashlib.sha256(path.read_bytes()).digest()
        for path in directory.rglob("*") if path.is_file()
    }


def seed(directory, names):
    with closing(Rdict(str(directory), Options(raw_mode=True))) as store:
        for name in names:
            prefix = f"res:{name}:probe:".encode()
            store[prefix + b"text"] = bytes([0xa0 + len(name)]) + name.encode()
            store[prefix + b"bytes"] = b"\xa2\x80\xff"
            store[prefix + b"int"] = b"\xd1\xfe\xbf"
            store[prefix + b"float"] = b"\xca\x3f\xa0\x00\x00"
        store.flush()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("executable", type=Path)
    parser.add_argument("--source", type=Path, help="Stopped disposable stock store seeded with stock-kvp-import as alpha and beta")
    args = parser.parse_args()
    check = TestCase()
    names = ("alpha", "beta")
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        source = root / "copy"
        if args.source:
            shutil.copytree(args.source, source)
        else:
            seed(source, names)
        original = snapshot(source)
        destination = root / "db" / "default"
        check.assertEqual(import_store(source, destination), (8, 0))
        check.assertEqual(import_store(source, destination), (0, 8))
        check.assertEqual(snapshot(source), original)
        for name in names:
            shutil.copytree(ROOT / "tests/fixtures/stock-kvp-import", root / "resources" / name)
        (root / "server.toml").write_text(
            'bind = "127.0.0.1:0"\nresources_dir = "resources"\nstart_resources = ["alpha", "beta"]\n',
            encoding="utf-8",
        )
        with subprocess.Popen(
            [args.executable.resolve(), "server.toml"], cwd=root,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        ) as process:
            try:
                output, _ = process.communicate(b"quit\n", timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                output, _ = process.communicate()
                raise RuntimeError(output.decode(errors="replace"))
        log = output.decode(errors="replace")
        check.assertEqual(process.returncode, 0, log)
        for name in names:
            record = f"KVP-IMPORT|{name}|{name}|128,255|-321|1.25|probe:bytes,probe:float,probe:int,probe:text|END"
            check.assertEqual(log.count(record), 1, log)
        with closing(sqlite3.connect(destination / "kvp.sqlite3")) as db:
            with db:
                db.execute("DELETE FROM kvp WHERE key = ?", (b"res:alpha:probe:bytes",))
                db.execute("UPDATE kvp SET value = ? WHERE key = ?", (b"conflict", b"res:beta:probe:text"))
            before = dict(db.execute("SELECT key, value FROM kvp"))
            check.assertEqual(len(before), 7)
            with check.assertRaisesRegex(ValueError, "conflicting"):
                import_store(source, destination)
            check.assertEqual(dict(db.execute("SELECT key, value FROM kvp")), before)
        check.assertEqual(snapshot(source), original)
        print("Supplied copy" if args.source else "Synthetic RocksDB", "8 imported, 8 unchanged, 2 Lua probes, rollback and source verified")


if __name__ == "__main__":
    main()
