import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

PROBE = """
const { Writable } = require('stream');
const failure = Error('first failed');
const events = [];
const record = name => error => events.push([name, error === failure]);
const output = new Writable({
    write(chunk, encoding, done) {
        events.push(['write', chunk.toString()]);
        setTimeout(() => {
            done(failure);
            setTimeout(() => console.log('writable53 ' + JSON.stringify(events)), 50);
        }, 0);
    }
});
output.on('error', record('error'));
output.on('close', () => events.push(['close', output.destroyed]));
output.write('one', record('first'));
output.write('two', record('second'));
"""


def observe(command, root):
    log = root / "probe.log"
    with log.open("wb") as stream, subprocess.Popen(
        command, cwd=root, stdin=subprocess.PIPE, stdout=stream, stderr=subprocess.STDOUT
    ) as process:
        try:
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                data = log.read_text(errors="replace")
                for line in data.splitlines():
                    if "writable53 [[" in line:
                        return json.JSONDecoder().raw_decode(line.split("writable53 ", 1)[1])[0]
                if process.poll() is not None:
                    break
                time.sleep(0.05)
            raise RuntimeError(data)
        finally:
            if process.poll() is None:
                try:
                    process.communicate(b"quit\n", timeout=5)
                except subprocess.TimeoutExpired:
                    process.terminate()
                    raise


def main(binary):
    node = shutil.which("node")
    if not node:
        raise RuntimeError("Node executable required")
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        resource = root / "resources" / "writable53"
        resource.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.js'\n"
        )
        script = resource / "probe.js"
        script.write_text(PROBE)
        config = root / "server.toml"
        config.write_text(
            'bind = "127.0.0.1:0"\nresources_dir = "resources"\n'
            'start_resources = ["writable53"]\n'
            f'node_executable = {json.dumps(node)}\n'
        )
        local = observe([node, script], root)
        source = Path(__file__).resolve().parents[1] / "src/scripting/node_stream.js"
        direct = root / "direct.js"
        direct.write_text(source.read_text() + "\n" + PROBE.replace(
            "require('stream')", "createStreams(require('events').EventEmitter)"
        ))
        shim = observe([node, direct], root)
        actual = observe([binary.resolve(), config], root)
        print("Local Node", local)
        print("Direct node_stream.js", shim)
        print("Rust", actual)
        return int(actual != local or shim != local)


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1])))
