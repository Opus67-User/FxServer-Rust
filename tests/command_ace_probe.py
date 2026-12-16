import pathlib
import subprocess
import sys
import tempfile
import time


OBSERVER = """
RegisterCommand('ace_snapshot', function(_, args)
    local function allowed(name)
        return tostring(IsPrincipalAceAllowed('builtin.everyone', 'command.' .. name))
    end
    print(table.concat({'ACE38', args[1], GetResourceState('ace_owner'),
        allowed('foo'), allowed('foo_control')}, '|'))
end, true)
print('ACE38_READY')
"""

OWNER = """
RegisterCommand('foo', function() end, false)
RegisterCommand('foo_control', function() end, false)
"""


def run(binary):
    with tempfile.TemporaryDirectory() as directory:
        root = pathlib.Path(directory)
        for name, script in [('ace_observer', OBSERVER), ('ace_owner', OWNER)]:
            resource = root / 'resources' / name
            resource.mkdir(parents=True)
            (resource / 'fxmanifest.lua').write_text(
                "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n"
            )
            (resource / 'probe.lua').write_text(script)
        (root / 'server.toml').write_text(
            'bind = "127.0.0.1:0"\nresources_dir = "resources"\nstart_resources = ["ace_observer"]\n'
        )
        log = root / 'server.log'
        with log.open('wb') as output, subprocess.Popen(
            [binary, 'server.toml'], cwd=root, stdin=subprocess.PIPE,
            stdout=output, stderr=subprocess.STDOUT
        ) as process:
            try:
                def wait_for(marker):
                    deadline = time.monotonic() + 15
                    while time.monotonic() < deadline:
                        data = log.read_text(errors='replace')
                        if marker in data:
                            return data
                        if process.poll() is not None:
                            break
                        time.sleep(0.02)
                    raise AssertionError(data)

                wait_for('ACE38_READY')
                for command, phase in [
                    ('add_ace builtin.everyone command.foo allow', 'before'),
                    ('start ace_owner', 'active'),
                    ('stop ace_owner', 'after'),
                ]:
                    process.stdin.write(f'{command}\nace_snapshot {phase}\n'.encode())
                    process.stdin.flush()
                    data = wait_for(f'ACE38|{phase}|')
                rows = [line[line.index('ACE38|'):] for line in data.splitlines() if 'ACE38|' in line]
                print(*rows, sep='\n')
                if rows[:2] != ['ACE38|before|stopped|1|false', 'ACE38|active|started|1|1']:
                    raise AssertionError(data)
                if len(rows) != 3 or rows[2] not in (
                    'ACE38|after|stopped|false|false', 'ACE38|after|stopped|1|false'
                ):
                    raise AssertionError(data)
                print('manual grant preserved' if rows[2].endswith('|1|false') else 'manual grant removed')
            finally:
                process.terminate()


if __name__ == '__main__':
    run(pathlib.Path(sys.argv[1]).resolve())
