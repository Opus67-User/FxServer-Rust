import hashlib
import io
from pathlib import Path
import tempfile
import unittest

from tools.update_server import NAME, digest, replace, select


class UpdateTests(unittest.TestCase):
    def test_release_channel_and_digest(self):
        release = dict(draft=False, prerelease=True, tag_name="v0.1.0-beta.3",
                       assets=[dict(name=NAME, digest="sha256:" + "a" * 64)])
        with self.assertRaises(ValueError):
            select([release], False)
        self.assertEqual(select([release], True), (release["tag_name"], "a" * 64))
        release["assets"][0]["digest"] = None
        with self.assertRaises(ValueError):
            select([release], True)

    def test_atomic_upgrade_and_recovery(self):
        with tempfile.TemporaryDirectory() as root:
            exe = Path(root) / NAME
            exe.write_bytes(b"old")
            previous = digest(exe)
            expected = hashlib.sha256(b"new").hexdigest()
            with self.assertRaises(ValueError):
                replace(exe, io.BytesIO(b"corrupt"), expected)
            self.assertEqual(digest(exe), previous)
            self.assertTrue(replace(exe, io.BytesIO(b"new"), expected))
            self.assertEqual(digest(exe), expected)
            with (exe.parent / f"{NAME}.{previous}.bak").open("rb") as backup:
                replace(exe, backup, previous)
            self.assertEqual(digest(exe), previous)
