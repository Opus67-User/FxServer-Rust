import argparse
import sqlite3
from contextlib import closing
from pathlib import Path

from rocksdict import AccessType, Options, Rdict


def import_store(source, destination):
    source = source.resolve(strict=True)
    if not (source / "CURRENT").is_file():
        raise ValueError("stock RocksDB directory must contain CURRENT")
    destination = destination.resolve()
    if source == destination or source in destination.parents:
        raise ValueError("use a destination outside the stock database copy")
    with closing(Rdict(str(source), Options(raw_mode=True), access_type=AccessType.read_only())) as stock:
        destination.mkdir(parents=True, exist_ok=True)
        with closing(sqlite3.connect(destination / "kvp.sqlite3")) as db, db:
            db.execute("BEGIN IMMEDIATE")
            journal = destination / "kvp.redo-v1"
            if journal.exists() and journal.stat().st_size:
                raise ValueError("pending journal: open the store with Rust and stop it cleanly first")
            db.execute("CREATE TABLE IF NOT EXISTS kvp (key BLOB PRIMARY KEY NOT NULL, value BLOB NOT NULL) WITHOUT ROWID")
            if db.execute(
                "SELECT 1 FROM sqlite_schema WHERE type = 'trigger' AND tbl_name = 'kvp' COLLATE NOCASE"
            ).fetchone():
                raise ValueError("destination kvp table has a trigger")
            rows = stock.iter()
            rows.seek(b"res:")
            inserted = unchanged = 0
            while rows.valid():
                key = rows.key()
                if not key.startswith(b"res:"):
                    break
                value = rows.value()
                result = db.execute("INSERT INTO kvp (key, value) VALUES (?, ?) ON CONFLICT(key) DO NOTHING", (key, value))
                if result.rowcount:
                    inserted += 1
                elif db.execute("SELECT value FROM kvp WHERE key = ?", (key,)).fetchone() == (value,):
                    unchanged += 1
                else:
                    raise ValueError("conflicting destination value: import rolled back")
                rows.next()
            rows.status()
            return inserted, unchanged


def main():
    parser = argparse.ArgumentParser(description="Import a stopped stock resource KVP store into a stopped Rust store.")
    parser.add_argument("source", type=Path, help="copy of the stock RocksDB directory containing CURRENT")
    parser.add_argument("destination", type=Path, help="Rust db/<sv_kvsName> directory")
    args = parser.parse_args()
    inserted, unchanged = import_store(args.source, args.destination)
    print(f"Inserted {inserted} resource keys; {unchanged} already identical.")


if __name__ == "__main__":
    main()
