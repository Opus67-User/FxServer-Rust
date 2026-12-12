import hashlib
import io
import unittest
import urllib.request
import zipfile


MANIFESTS = {
    "es_extended": (
        "esx-framework/esx_core/03c3fc7cf41c91663d24b55b7989bc12e39ebc98/%5Bcore%5D/es_extended",
        "ec1540d34cd7d262c006256408d7e3195223b09ad911adb358b9716964986c74",
    ),
    "qb-core": (
        "qbcore-framework/qb-core/9b3cddcce93e5e12cbcf6b47b866b687d32ac7bf",
        "d2368ab4002e3f666d42c028ace78ce5946eb23447d2c6aceaf99453bf6e432e",
    ),
    "qbx_core": (
        "Qbox-project/qbx_core/5e43f63e9cf484549074ced8fee470520d4973d7",
        "bf5a5321d0d35ac89bc4aa795247194e1b07f3d687a51974e73bfe3687b3aae3",
    ),
    "ox_lib": (
        "overextended/ox_lib/1b55a5187e6df22b6b1084bb382bc44d6312e520",
        "7703c67392a807c75f3611f5f29f2dd8317d9e37b6d5f4af063de703d809376a",
    ),
    "ox_inventory": (
        "overextended/ox_inventory/e93310a0df7847d38c39b8a382235cf1d6177e26",
        "b9dcc5b5f9daeb5a370e405141569f2aaffc64586d57f5b4441046de4b1b7ce9",
    ),
    "pma-voice": (
        "AvarianKnight/pma-voice/6c9d96ed7a02e30912f1a0ce92629bf9afbbca8c",
        "b8be970551d4e3b3435c0e04674ad6a83ffeac312ec4266b8d246e1cda255c89",
    ),
}


def fetch(url, limit):
    with urllib.request.urlopen(url, timeout=30) as response:
        data = response.read(limit + 1)
    if len(data) > limit:
        raise ValueError(f"Oversized response from {url}")
    return data


class FrameworkManifests(unittest.TestCase):
    def test_source_manifests(self):
        for name, (path, digest) in MANIFESTS.items():
            with self.subTest(resource=name):
                data = fetch(f"https://raw.githubusercontent.com/{path}/fxmanifest.lua", 65536)
                self.assertEqual(hashlib.sha256(data).hexdigest(), digest)

    def test_oxmysql_release_manifest(self):
        data = fetch(
            "https://github.com/overextended/oxmysql/releases/download/v2.14.4/oxmysql.zip",
            16 * 1024 * 1024,
        )
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            with archive.open("oxmysql/fxmanifest.lua") as manifest:
                data = manifest.read(65537)
        self.assertEqual(
            hashlib.sha256(data).hexdigest(),
            "2c4304c347fecfe50e5c842d08c8bac8837641cd2ee044d3ab3b1dc56e155b24",
        )


if __name__ == "__main__":
    unittest.main()
