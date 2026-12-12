import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { runInNewContext } from 'node:vm';
import { pathToFileURL } from 'node:url';

export function selectModule(source, convars) {
    const modules = [];
    runInNewContext(source, {
        IsDuplicityVersion: () => true,
        GetConvar: (name, fallback) => convars[name] ?? fallback,
        require: name => modules.push(name),
    }, { timeout: 1000 });
    return modules;
}

export function health(status, body) {
    assert.equal(status, 200);
    assert.doesNotMatch(body, /<html/i);
    const data = JSON.parse(body);
    assert.ok(Number.isInteger(data.clients) && data.clients >= 0);
    const result = { clients: data.clients };
    if (Object.hasOwn(data, 'sv_maxclients')) {
        assert.ok(['string', 'number'].includes(typeof data.sv_maxclients));
        const limit = Number(data.sv_maxclients);
        assert.ok(Number.isInteger(limit) && limit > 0);
        result.sv_maxclients = limit;
    }
    return result;
}

async function cycle(binary, cwd, generation) {
    const hostname = `tx-probe-${generation}`;
    await writeFile(join(cwd, 'server.cfg'),
        `sv_hostname "${hostname}"\nsv_maxclients 12\nensure mode_probe\n`);
    const env = Object.fromEntries(
        Object.entries(process.env).filter(([name]) => !/^CFX_/i.test(name))
    );
    const child = spawn(binary, [
        'server.toml', '+set', 'txAdminServerMode', 'true', '+exec', 'server.cfg',
    ], { cwd, env, windowsHide: true, stdio: ['pipe', 'pipe', 'inherit'] });
    const output = createInterface({ input: child.stdout });
    const controller = new AbortController();
    const closed = new Promise(resolve => child.once('close', (...args) => resolve(args)));
    child.stdin.on('error', error => controller.abort(error));
    const timer = setTimeout(() => {
        controller.abort();
        child.kill();
    }, 15000);
    try {
        await once(child, 'spawn');
        let url;
        let serverMode = false;
        for await (const line of output) {
            if (line.includes('TX_PROBE server=true monitor=false')) serverMode = true;
            const match = line.match(/HTTP status listening on (http:\/\/127\.0\.0\.1:\d+) /);
            if (match) url = match[1];
            if (serverMode && url) break;
        }
        assert.ok(serverMode && url, 'child did not confirm game-server mode and listener');
        const response = await fetch(url + '/dynamic.json', {
            redirect: 'error', signal: controller.signal,
        });
        const body = await response.text();
        const state = health(response.status, body);
        assert.deepEqual(state, { clients: 0, sv_maxclients: 12 });
        assert.equal(JSON.parse(body).hostname, hostname);
        child.stdin.end('quit "host shutting down"\n');
        assert.deepEqual(await closed, [0, null]);
        controller.signal.throwIfAborted();
        return { generation, pid: child.pid, url, ...state, exit: 0 };
    } finally {
        clearTimeout(timer);
        output.close();
        if (child.exitCode === null && child.signalCode === null) child.kill();
        await closed;
    }
}

async function probe(binary, monitor) {
    const source = await readFile(join(monitor, 'entrypoint.js'), 'utf8');
    assert.match(await readFile(join(monitor, 'fxmanifest.lua'), 'utf8'),
        /^version\s+['"]8\.1\.2['"]/m);
    assert.deepEqual(selectModule(source, {}), []);
    assert.deepEqual(selectModule(source, { monitorMode: 'true' }), ['./core/index.js']);
    assert.deepEqual(selectModule(source, { txAdminServerMode: 'true' }), ['./resource/sv_reportHeap.js']);
    const cwd = await mkdtemp(join(tmpdir(), 'tx-probe-'));
    try {
        const resource = join(cwd, 'resources', 'mode_probe');
        await mkdir(resource, { recursive: true });
        await writeFile(join(cwd, 'server.toml'), 'bind = "127.0.0.1:0"\n');
        await writeFile(join(resource, 'fxmanifest.lua'),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'check.lua'\n");
        await writeFile(join(resource, 'check.lua'),
            `print('TX_PROBE server=' .. GetConvar('txAdminServerMode', 'false') .. ' monitor=' .. GetConvar('monitorMode', 'false'))\n`);
        for (const generation of [1, 2]) {
            console.log(JSON.stringify(await cycle(resolve(binary), cwd, generation)));
        }
    } finally {
        await rm(cwd, { recursive: true, force: true });
    }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
    assert.equal(process.argv.length, 4, 'usage: node tools/txadmin.mjs BINARY MONITOR_DIRECTORY');
    await probe(...process.argv.slice(2));
}
