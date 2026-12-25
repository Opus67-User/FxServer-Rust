import subprocess
import sys
import tempfile
import time
from pathlib import Path


PROBE = r"""
local function hex(value)
    return (value:gsub(".", function(c) return string.format("%02X", c:byte()) end))
end

local function check(label, nested, shared)
    local row = {string.char(255)}
    local other = shared and row or {row[1]}
    local input = nested and {{row}, {other}} or {row, other}
    local output = databaseStrings(input, {})
    local function rows(data)
        if nested then return data[1][1], data[2][1] end
        return data[1], data[2]
    end
    local a, b = rows(output)
    assert(row[1] == string.char(255) and other[1] == row[1])
    local ok, wire = pcall(function()
        local x, y = rows(json.decode(json.encode(output)))
        return hex(x[1]) .. "/" .. hex(y[1])
    end)
    print("database-probe " .. label .. " " .. hex(a[1]) .. "/" .. hex(b[1]) .. " json=" .. (ok and wire or "failed"))
    assert(hex(a[1]) == "C3BF" and a[1] == b[1])
    assert(ok and wire == "C3BF/C3BF")
    assert((a == b) == shared and a ~= row and b ~= other)
end

check("distinct", false, false)
check("direct", false, true)
check("nested", true, true)
print("database-probe complete")
"""


def run(binary):
    source = (Path(__file__).resolve().parents[1] / "src/scripting/node.lua").read_text()
    convert = source[source.index("local function databaseStrings"):source.index("local function databaseValue")]
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        resource = root / "resources/database_probe"
        resource.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n"
        )
        (resource / "probe.lua").write_text(convert + PROBE)
        config = root / "server.toml"
        config.write_text(
            'bind = "127.0.0.1:0"\nresources_dir = "resources"\nstart_resources = ["database_probe"]\n'
        )
        log = root / "output.log"
        with log.open("wb") as stream, subprocess.Popen(
            [binary, config], cwd=root, stdin=subprocess.DEVNULL,
            stdout=stream, stderr=subprocess.STDOUT,
        ) as process:
            try:
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    data = log.read_text(errors="replace")
                    if "database-probe complete" in data:
                        for line in data.splitlines():
                            if "database-probe " in line:
                                print(line[line.index("database-probe "):])
                        return
                    if process.poll() is not None:
                        break
                    time.sleep(0.1)
                raise RuntimeError(data)
            finally:
                if process.poll() is None:
                    process.kill()


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve())
