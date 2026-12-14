import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path


SERVER = os.environ.get("FXSERVER_RUST_BIN")
MYSQL = """
assert(GetResourceState('oxmysql') == 'started')
MySQL = { consumer = GetCurrentResourceName() }
"""
LIB = """
assert(GetResourceState('ox_lib') == 'started')
lib = { consumer = GetCurrentResourceName(), version = exports.ox_lib:probe() }
"""
CHECK_LIB = """
assert(lib.consumer == GetCurrentResourceName() and lib.version == 42)
assert(MySQL.consumer == lib.consumer)
"""
RESOURCES = {
    "oxmysql": {
        "fxmanifest.lua": "node_version '22'\nprovide 'mysql-async'\nprovide 'ghmattimysql'",
        "lib/MySQL.lua": MYSQL,
    },
    "esx_lib": {
        "fxmanifest.lua": "version 'probe'",
        "imports.lua": "assert(GetCurrentResourceName() == 'es_extended')\nESX = {}",
        "imports/catalog/bootstrap.lua": "ESX.ready = MySQL.consumer == 'es_extended'",
    },
    "es_extended": {
        "fxmanifest.lua": """
dependencies {'esx_lib', 'oxmysql'}
shared_script '@esx_lib/imports.lua'
server_scripts {'@oxmysql/lib/MySQL.lua', '@esx_lib/imports/catalog/bootstrap.lua', 'server/main.lua'}
""",
        "server/main.lua": "assert(ESX.ready)\nprint('framework-ok es_extended')",
    },
    "qb-core": {
        "fxmanifest.lua": """
dependency 'oxmysql'
shared_scripts {'config.lua', 'locale/*.lua'}
server_scripts {'@oxmysql/lib/MySQL.lua', 'server/exports.lua'}
""",
        "config.lua": "QBConfig = {}",
        "locale/en.lua": "QBConfig.locale = 'en'",
        "server/exports.lua": """
assert(QBConfig.locale == 'en' and MySQL.consumer == 'qb-core')
exports('GetCoreObject', function() return QBConfig end)
""",
    },
    "consumer": {
        "fxmanifest.lua": "server_script 'test.lua'",
        "test.lua": """
assert(exports['qb-core']:GetCoreObject().locale == 'en')
print('framework-ok qb-core')
""",
    },
    "ox_lib": {
        "fxmanifest.lua": """
shared_scripts {'resource/init.lua', 'resource/**/shared.lua'}
server_script 'resource/**/server.lua'
""",
        "resource/init.lua": "probe = 41",
        "resource/test/shared.lua": "probe = probe + 1",
        "resource/test/server.lua": "exports('probe', function() return probe end)",
        "init.lua": LIB,
    },
    "qbx_core": {
        "fxmanifest.lua": """
dependencies {'ox_lib', 'oxmysql'}
provide 'qb-core'
shared_script '@ox_lib/init.lua'
server_scripts {'@oxmysql/lib/MySQL.lua', 'bridge/qb/server/main.lua'}
""",
        "bridge/qb/server/main.lua": CHECK_LIB + """
assert(GetResourceMetadata('qbx_core', 'provide', 0) == 'qb-core')
print('framework-ok qbx_core')
""",
    },
    "ox_inventory": {
        "fxmanifest.lua": """
dependencies {'oxmysql', 'ox_lib'}
shared_script '@ox_lib/init.lua'
server_scripts {'@oxmysql/lib/MySQL.lua', 'init.lua'}
client_script 'init.lua'
""",
        "init.lua": CHECK_LIB + "print('framework-ok ox_inventory')",
    },
    "pma-voice": {
        "fxmanifest.lua": """
shared_script 'shared.lua'
server_script 'server/**/*.lua'
""",
        "shared.lua": "radio = GetConvarInt('voice_enableRadios', 0)",
        "server/module/radio.lua": "assert(radio == 1)\nprint('framework-ok pma-voice')",
    },
}


@unittest.skipUnless(SERVER, "Set FXSERVER_RUST_BIN to a built server executable")
class FrameworkStartup(unittest.TestCase):
    def check_stack(self, resources, markers, definitions=RESOURCES):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in resources:
                for path, body in definitions[name].items():
                    target = root / "resources" / name / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    if path == "fxmanifest.lua":
                        body = "fx_version 'cerulean'\ngame 'gta5'\n" + body
                    target.write_text(body, encoding="utf-8")
            (root / "server.toml").write_text(
                'bind = "127.0.0.1:0"\nresources_dir = "resources"\n'
                f"start_resources = {json.dumps(resources)}\n"
                '[convars]\nvoice_enableRadios = "1"\n',
                encoding="utf-8",
            )
            result = subprocess.run(
                [Path(SERVER).resolve(), "server.toml"],
                cwd=root,
                env={k: v for k, v in os.environ.items() if not k.upper().startswith("CFX_")},
                input="quit\n",
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                timeout=20,
            )
            output = result.stdout
            self.assertEqual(result.returncode, 0, output)
            self.assertNotIn("could not load script", output, output)
            self.assertCountEqual(
                [
                    line.split("framework-ok ", 1)[1]
                    for line in output.splitlines()
                    if "framework-ok " in line
                ],
                markers,
                output,
            )

    def test_esx(self):
        self.check_stack(["oxmysql", "esx_lib", "es_extended"], ["es_extended"])

    def test_two_character_owners(self):
        fixture = Path(__file__).parent / "fixtures" / "framework_characters"
        mock = """
local function license(id) return ('license:%040x'):format(id) end
local function citizen(id) return 'citizen' .. id end
local function qb(id)
    return {PlayerData = {source = id, license = license(id), citizenid = citizen(id)}}
end
"""
        setup = """
local command, result, duplicate
function RegisterCommand(name, handler, restricted)
    assert(name == 'audit_characters' and restricted)
    command = handler
end
function DoesPlayerExist(id) return id == 12 or id == 34 end
function GetPlayerIdentifiers(id) return {license(duplicate and 12 or id)} end
local emit = print
local function print(line) result = line end
"""
        checks = """
for _, framework in ipairs({'es_extended', 'qb-core', 'qbx_core'}) do
    local args = {framework, '12', '34'}
    result = nil
    command(12, args)
    assert(not result)
    command(0, args)
    assert(result == 'CHARACTERS|' .. framework .. '|core|pass', result)
    duplicate = true
    command(0, args)
    assert(result == 'CHARACTERS|' .. framework .. '|core|fail', result)
    duplicate = false
    args[4] = 'ox_inventory'
    command(0, args)
    local expected = framework == 'es_extended' and 'fail' or 'pass'
    assert(result == 'CHARACTERS|' .. framework .. '|ox_inventory|' .. expected, result)
    emit('framework-ok ' .. framework)
end
"""
        scripts = {
            "es_extended": """
exports('getSharedObject', function()
    return {GetPlayerFromId = function(id)
        return {source = id, spawned = true, getIdentifier = function()
            return 'char1:' .. license(id):sub(9)
        end}
    end}
end)
""",
            "qb-core": "exports('GetCoreObject', function() return {Functions={GetPlayer=qb}} end)",
            "qbx_core": "exports('GetPlayer', qb)",
            "ox_inventory": """
exports('GetInventory', function(id) return {id=id, owner=citizen(id), type='player'} end)
""",
            "framework_characters": setup + (fixture / "server.lua").read_text() + checks,
        }
        definitions = {
            name: {"fxmanifest.lua": "server_script 'server.lua'", "server.lua": mock + body}
            for name, body in scripts.items()
        }
        self.check_stack(list(scripts), ["es_extended", "qb-core", "qbx_core"], definitions)

    def test_qbcore(self):
        self.check_stack(["oxmysql", "qb-core", "consumer"], ["qb-core"])

    def test_qbox_inventory_voice(self):
        self.check_stack(
            ["oxmysql", "ox_lib", "ox_inventory", "qbx_core", "pma-voice"],
            ["ox_inventory", "qbx_core", "pma-voice"],
        )
