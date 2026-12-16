import shutil
import sqlite3
import tempfile
import unittest
from contextlib import closing
from importlib.util import find_spec
from pathlib import Path

if find_spec("rocksdict"):
    from rocksdict import Options, Rdict
    from tools.import_stock_kvp import import_store


@unittest.skipUnless(find_spec("rocksdict"), "install the optional rocksdict import dependency")
class StockKvpImport(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.source = Path(directory.name) / "rocks"
        self.destination = Path(directory.name) / "db" / "default"
        self.values = {b"res:alpha:key": b"\x00\x80\xff", b"res:beta:key": b"\xd1\xfe\xbf"}
        with closing(Rdict(str(self.source), Options(raw_mode=True))) as store:
            store[b"other:key"] = b"before"
            store[b"system:key"] = b"after"
            for key, value in self.values.items():
                store[key] = value
            store.flush()
        self.source = shutil.copytree(self.source, self.source.parent / "copy")

    def contents(self):
        with closing(sqlite3.connect(self.destination / "kvp.sqlite3")) as db:
            return dict(db.execute("SELECT key, value FROM kvp"))

    def test_import_preserves_resource_bytes_and_repeats(self):
        self.assertEqual(import_store(self.source, self.destination), (2, 0))
        self.assertEqual(self.contents(), self.values)
        self.assertEqual(import_store(self.source, self.destination), (0, 2))
        self.assertEqual(self.contents(), self.values)

    def test_late_conflict_rolls_back_earlier_insert(self):
        import_store(self.source, self.destination)
        with closing(Rdict(str(self.source), Options(raw_mode=True))) as store:
            store[b"res:alpha:additional"] = b"new"
            store[b"res:beta:key"] = b"different"
            store.flush()
        with self.assertRaisesRegex(ValueError, "conflicting"):
            import_store(self.source, self.destination)
        self.assertEqual(self.contents(), self.values)

    def test_resource_prefix_enumeration_preserves_byte_order(self):
        with closing(Rdict(str(self.source), Options(raw_mode=True))) as store:
            store[b"res:alpha:z"] = b"\x00"
            store[b"res:alpha:\xff"] = b"\xff"
            store[b"res:alpha2:key"] = b"other"
            store.flush()
        self.assertEqual(import_store(self.source, self.destination), (5, 0))
        with closing(sqlite3.connect(self.destination / "kvp.sqlite3")) as db:
            prefix = b"res:alpha:"
            rows = db.execute("SELECT key FROM kvp WHERE key >= ? ORDER BY key", (prefix,))
            keys = [key[len(prefix):] for key, in rows if key.startswith(prefix)]
            self.assertEqual(keys, [b"key", b"z", b"\xff"])

    def test_trigger_cannot_overwrite_an_already_checked_value(self):
        import_store(self.source, self.destination)
        with closing(sqlite3.connect(self.destination / "kvp.sqlite3")) as db, db:
            db.execute(
                "CREATE TRIGGER rewrite AFTER INSERT ON kvp BEGIN "
                "UPDATE kvp SET value = X'00' WHERE key = CAST('res:alpha:key' AS BLOB); END"
            )
        with closing(Rdict(str(self.source), Options(raw_mode=True))) as store:
            store[b"res:z:key"] = b"new"
            store.flush()
        with self.assertRaisesRegex(ValueError, "trigger"):
            import_store(self.source, self.destination)
        self.assertEqual(self.contents(), self.values)

    def test_pending_journal_preserves_previous_values(self):
        import_store(self.source, self.destination)
        journal = self.destination / "kvp.redo-v1"
        journal.write_bytes(b"pending")
        with self.assertRaisesRegex(ValueError, "pending journal"):
            import_store(self.source, self.destination)
        self.assertEqual(journal.read_bytes(), b"pending")
        self.assertEqual(self.contents(), self.values)

    def test_destination_cannot_overlap_the_source_tree(self):
        for path in [self.source, self.source / "child"]:
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, "outside"):
                import_store(self.source, path)
        self.assertFalse((self.source / "child").exists())
