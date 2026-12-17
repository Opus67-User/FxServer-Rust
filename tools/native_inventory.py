"""Reproduce the public server native inventory from a pinned FXServer artifact."""

import argparse
import csv
import hashlib
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import zipfile


INVENTORY = Path(__file__).resolve().parents[1] / "docs/server-native-inventory.csv"
INVENTORY_SHA256 = "3f928edee1368f6fad253c00fbf91a08c03c4f27ab1561ba91353d18303bf9f6"
SCRIPT_ROOT = "citizen/scripting/"
LUA = "lua/natives_server.lua"
LAZY_LUA = "lua/natives_server.zip"
TYPESCRIPT = "v8/natives_server.d.ts"
RPC = "rpc_natives.json"
MEMBERS_BY_ARCHIVE = {
    "f135fd055d1fc1a430a5278378591a0499030c527fdf190beef688da78b94624": {
        LUA: "446dfa4cb228c92e7af545bbd42a87fa6183e6f7bed48e70a4b224857a74e6f3",
        LAZY_LUA: "8fb88eca6d3894c65f24e309490025a99a63710e7110f2b10e5c8e80d27c26e9",
        TYPESCRIPT: "026699c7ffa578c60dc9b73aceefd4972444c44d5ac42d7e16fac34ed84acec9",
        RPC: "a65a7dd541418dbb1d49a8ce8ca5d564a8db6a16d131136b2ecf8776ca905589",
    },
    "871075af90455c0ac78ae1af7b77e68c49d58f57616d52270c2e0c7ea9ab5406": {
        LUA: "786f6084404340122d5208ae55affb7a8700da6e286f1e74eebd21f7dbc2247e",
        LAZY_LUA: "6f2e637e7307d2a1b75d88017c2c9043d3f722fa192d9009b331df0d088ffcb9",
        TYPESCRIPT: "7fad438a58a4e61f950f0970dcf45ce6f291a3ce3320ab79dfcabe073931e346",
        RPC: "6e9f1ed1c4a4147a8666a9e56fa3838f311a94106c29e40e3cba15acc3ccbb81",
    },
}
RPC_KINDS = {"ctx", "entity", "object"}
FIELDS = ("name", "server_hash", "aliases", "rpc_kind", "rpc_client_hash")
SYMBOL = r"[A-Za-z_][A-Za-z_0-9]*"
LUA_FUNCTION = re.compile(
    rf"^function Global\.({SYMBOL})\([^\n]*\)\n(.*?)^end$", re.M | re.S
)
LUA_ALIAS = re.compile(rf"^Global\.({SYMBOL}) = Global\.({SYMBOL})$", re.M)
LUA_HASH = re.compile(r"\b_in\((0x[0-9a-fA-F]+)(?:,|\))")
TYPESCRIPT_FUNCTION = re.compile(rf"^declare function ({SYMBOL})\(", re.M)


def parse_lua(data):
    source = data.decode("utf-8").replace("\r\n", "\n")
    functions = {}
    for name, body in LUA_FUNCTION.findall(source):
        hashes = LUA_HASH.findall(body)
        if name in functions or len(hashes) != 1:
            raise ValueError(f"expected one invocation hash for Lua function {name}")
        functions[name] = int(hashes[0], 16)

    alias_pairs = LUA_ALIAS.findall(source)
    aliases = dict(alias_pairs)
    if len(aliases) != len(alias_pairs):
        raise ValueError("duplicate Lua alias")
    return functions, aliases


def verify_lazy_exports(data, expected_functions, expected_aliases):
    expected = expected_functions | {
        alias: expected_functions[target] for alias, target in expected_aliases.items()
    }
    functions = {}
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        for name in archive.namelist():
            file_functions, file_aliases = parse_lua(archive.read(name))
            if len(file_functions) != 1 or file_aliases:
                raise ValueError(f"expected one native export in lazy Lua member {name}")
            symbol, hash_value = next(iter(file_functions.items()))
            if symbol in functions or name != f"0x{joaat(symbol):08x}.lua":
                raise ValueError(f"unexpected lazy Lua export for {symbol} in {name}")
            functions[symbol] = hash_value
    if functions != expected:
        raise ValueError("lazy Lua and monolithic Lua exports differ")


def joaat(name):
    """Hash a codegen identifier with the Jenkins one-at-a-time algorithm."""
    value = 0
    mask = 0xFFFFFFFF
    for byte in name.encode("ascii"):
        value = (value + byte) & mask
        value = (value + (value << 10)) & mask
        value ^= value >> 6
    value = (value + (value << 3)) & mask
    value ^= value >> 11
    return (value + (value << 15)) & mask


def read_artifact(archive, tar):
    with archive.open("rb") as source:
        hashes = MEMBERS_BY_ARCHIVE.get(hashlib.file_digest(source, "sha256").hexdigest())
        if hashes is None:
            raise ValueError("archive SHA-256 does not match Windows FXServer 38781 or 38790")
    members = {}
    for name, digest in hashes.items():
        data = subprocess.run(
            [tar, "-xOf", str(archive), SCRIPT_ROOT + name],
            check=True,
            capture_output=True,
        ).stdout
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"SHA-256 mismatch for archive member {name}")
        members[name] = data
    return members


def generate(members):
    functions, aliases = parse_lua(members[LUA])
    if len(functions) != len(set(functions.values())):
        raise ValueError("more than one canonical Lua function uses the same native hash")
    if functions.keys() & aliases or aliases.values() - functions.keys():
        raise ValueError("Lua alias overlaps a canonical name or has an unknown target")
    verify_lazy_exports(members[LAZY_LUA], functions, aliases)

    type_names = TYPESCRIPT_FUNCTION.findall(members[TYPESCRIPT].decode("utf-8"))
    if len(type_names) != len(set(type_names)) or set(type_names) != functions.keys() | aliases:
        raise ValueError("generated TypeScript and Lua export names differ")

    rpc_by_hash = {}
    name_by_hash = {hash_value: name for name, hash_value in functions.items()}
    for rpc in json.loads(members[RPC]):
        native_hash = joaat(rpc["name"].lower())
        name = name_by_hash.get(native_hash)
        if name is None or name.replace("_", "").lower() != rpc["name"].replace("_", "").lower():
            raise ValueError(f"RPC definition has no matching Lua export: {rpc['name']}")
        if native_hash in rpc_by_hash or rpc["type"] not in RPC_KINDS:
            raise ValueError(f"unexpected RPC definition: {rpc['name']}")
        rpc_by_hash[native_hash] = (rpc["type"], f"0x{int(rpc['hash'], 16):016X}")

    buffer = io.StringIO(newline="")
    writer = csv.writer(buffer, lineterminator="\n")
    writer.writerow(FIELDS)
    for name, native_hash in sorted(functions.items()):
        names = "|".join(sorted(alias for alias, target in aliases.items() if target == name))
        rpc_kind, rpc_client_hash = rpc_by_hash.get(native_hash, ("", ""))
        writer.writerow((name, f"0x{native_hash:08X}", names, rpc_kind, rpc_client_hash))
    return buffer.getvalue()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, help="Windows 38781 or 38790 server.7z")
    parser.add_argument("--tar", default="tar", help="libarchive tar command for reading 7z")
    parser.add_argument("--write", action="store_true", help="regenerate the checked-in CSV")
    options = parser.parse_args()
    if options.write and options.archive is None:
        parser.error("--write requires --archive")

    try:
        generated = None
        if options.archive is not None:
            generated = generate(read_artifact(options.archive, options.tar))
        if options.write:
            snapshot = generated
        else:
            snapshot = INVENTORY.read_text(encoding="utf-8")
            if generated is not None and generated != snapshot:
                raise ValueError("checked-in CSV differs from the pinned artifact")

        canonical_bytes = snapshot.encode("utf-8")
        digest = hashlib.sha256(canonical_bytes).hexdigest()
        if digest != INVENTORY_SHA256:
            raise ValueError(f"inventory SHA-256 mismatch: {digest}")
        if options.write:
            INVENTORY.write_bytes(canonical_bytes)
        rows = list(csv.DictReader(io.StringIO(snapshot)))
        aliases = sum(len(row["aliases"].split("|")) for row in rows if row["aliases"])
        rpc_count = sum(bool(row["rpc_kind"]) for row in rows)
        print(f"Verified {len(rows)} native hashes, {aliases} aliases, and {rpc_count} RPC entries")
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"Native inventory error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
