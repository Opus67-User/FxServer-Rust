import { test } from 'node:test';
import { spawn, spawnSync } from 'node:child_process';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { win32 } from 'node:path';
import { runInNewContext } from 'node:vm';
import { health, selectModule } from '../tools/txadmin.mjs';

test('health accepts an optional limit and coerces a numeric string', () => {
    assert.deepEqual(health(200, '{"clients":0}'), { clients: 0 });
    assert.deepEqual(health(200, '{"clients":3,"sv_maxclients":"32","other":1}'),
        { clients: 3, sv_maxclients: 32 });
});

test('health rejects HTTP errors, HTML and invalid JSON', () => {
    assert.throws(() => health(503, '{"clients":0}'));
    for (const body of ['', 'bad', '{"clients":0,"page":"<HTML>"}']) {
        assert.throws(() => health(200, body));
    }
});

test('health checks integer ranges without coercing clients', () => {
    for (const clients of [undefined, null, false, '1', -1, 0.1]) {
        assert.throws(() => health(200, JSON.stringify({ clients })));
    }
    for (const sv_maxclients of [0, -1, '1.1', 'invalid', true, [12]]) {
        assert.throws(() => health(200, JSON.stringify({ clients: 0, sv_maxclients })));
    }
});

test('module selection records requests without loading a module', () => {
    const source = "if (IsDuplicityVersion()) require(GetConvar('mode', 'fallback'))";
    assert.deepEqual(selectModule(source, {}), ['fallback']);
    assert.deepEqual(selectModule(source, { mode: 'child' }), ['child']);
});

async function loadMonitor(spawnSync, execPath = 'C:\\Server Folder\\txRuntime\\FXServer.exe', env = {}) {
    const source = await readFile(new URL('../src/portable/monitor.cjs', import.meta.url), 'utf8');
    const cwd = 'C:\\Server Folder\\txRuntime';
    const modules = [];
    let load;
    let deregistered = false;
    const hooks = {
        registerHooks(options) {
            load = options.load;
            return { deregister() { deregistered = true; } };
        },
    };
    class Server {
        listen(...args) { return args; }
    }
    const children = { spawn, spawnSync };
    const host = {
        Buffer,
        setTimeout,
        process: { cwd: () => cwd, execPath, platform: process.platform, env: { SystemRoot: process.env.SystemRoot, ...env } },
        require(name) {
            if (name === 'node:http') return { Server };
            if (name === 'node:path') return win32;
            if (name === 'node:module') return hooks;
            if (name === 'node:url') return { pathToFileURL: href => ({ href }) };
            if (name === 'node:child_process') return children;
            modules.push(name);
        },
    };
    host.require.resolve = name => name;
    runInNewContext(source, host);
    return { host, modules, cwd, children, Server, load, deregistered };
}

test('master creation and login send password data only over stdin and fail closed', async () => {
    const calls = [];
    const { host } = await loadMonitor((exe, args, options) => {
        assert.equal(exe, host.process.execPath);
        assert.deepEqual([...args], ['--txadmin-password']);
        assert.equal(options.windowsHide, true);
        calls.push(JSON.parse(options.input));
        return { status: 0, stdout: JSON.stringify(['digest', true, false][calls.length - 1]) };
    });
    const password = 'synthetic-árvíz';
    const hash = host.GetPasswordHash(password);
    assert.equal(hash, 'digest');
    assert.equal(host.VerifyPasswordHash(password, hash), true);
    assert.equal(host.VerifyPasswordHash('incorrect', hash), false);
    assert.deepEqual(calls, [
        { Hash: password },
        { Verify: [password, hash] },
        { Verify: ['incorrect', hash] },
    ]);
    const failed = await loadMonitor(() => ({ status: 1, stdout: 'true' }));
    assert.throws(() => failed.host.VerifyPasswordHash(password, hash), /password operation failed/);
});

test('the installed monitor hashes and verifies with the Rust game host', {
    skip: !process.env.TXADMIN_TEST_BINARY,
}, async () => {
    const { host } = await loadMonitor(spawnSync, process.env.TXADMIN_TEST_BINARY);
    const password = 'synthetic-árvíz';
    const hash = host.GetPasswordHash(password);
    assert.match(hash, /^\$2a\$11\$[./A-Za-z0-9]{53}$/);
    assert.equal(host.VerifyPasswordHash(password, hash), true);
    assert.equal(host.VerifyPasswordHash('incorrect', hash), false);
    assert.equal(host.VerifyPasswordHash(password, 'malformed'), false);
    assert.equal(host.VerifyPasswordHash('synthetic-password',
        '$2a$11$......................Pv9IKrBd2dA7nt87xgafYHXlrDYFD9C'), true);
});

test('the portable host loads the installed monitor with only its server metadata', async () => {
    const { host, modules, cwd } = await loadMonitor();
    const monitor = win32.join(cwd, 'citizen', 'system_resources', 'monitor');
    assert.deepEqual(modules, [win32.join(monitor, 'entrypoint.js')]);
    assert.equal(host.IsDuplicityVersion(), true);
    assert.equal(host.GetCurrentResourceName(), 'monitor');
    assert.equal(host.GetResourcePath('monitor'), monitor);
    assert.equal(host.GetResourcePath('other'), null);
    assert.equal(host.GetResourceMetadata('monitor', 'version', 0), '8.1.3');
    assert.equal(host.GetResourceMetadata('monitor', 'version', 1), null);
    assert.equal(host.GetConvar('version'), 'FXServer-master SERVER v1.0.0.38790 win32');
    assert.equal(host.GetConvar('monitorMode'), 'true');
    assert.equal(host.GetConvar('txAdminServerMode', 'false'), 'false');
    assert.equal(host.GetConvar('citizen_root'), cwd + win32.sep);
    assert.equal(host.GetConvar('sv_licenseKey', 'missing'), 'missing');
});

const startup = 'Promise.allSettled([getPublicIp(),getOSMessage(),awaitMasterPin,awaitHttp,awaitDatabase])';
const readStatic = 'const fileData=await getCompressedFile(entryPathAbs);';
const gzipSize = 'const gzSize=scanState.files.reduce(';

async function privateLoader() {
    const { load, cwd, deregistered } = await loadMonitor(undefined, undefined, {
        FXSERVER_PRIVATE_PANEL: '1', TXHOST_TXA_PORT: '40121',
    });
    assert.equal(deregistered, true);
    const core = win32.join(cwd, 'citizen', 'system_resources', 'monitor', 'core', 'index.js');
    return (result, url = core) => {
        const loaded = load(url, {}, () => result);
        return loaded === result ? result : { ...loaded, source: loaded.source.toString() };
    };
}

test('private startup keeps all readiness checks and runs edited core code unchanged', async () => {
    const load = await privateLoader();
    const diagnostic = 'const ip=await getPublicIp()';
    const markers = [startup, readStatic, gzipSize];
    const result = { format: 'commonjs', source: Buffer.from(markers.join(';') + ';' + diagnostic) };
    assert.equal(load(result, 'other.js'), result);
    const changed = load(result);
    assert.equal(changed.format, result.format);
    assert.ok(changed.source.startsWith('Promise.allSettled([false,getOSMessage(),awaitMasterPin,awaitHttp,awaitDatabase]);'));
    assert.ok(changed.source.endsWith(diagnostic));
    for (const marker of markers) {
        const source = result.source.toString();
        for (const edited of [source.replace(marker, ''), source + marker]) {
            const loaded = load({ source: edited }).source;
            if (marker === startup) {
                assert.equal(loaded.includes('getPublicIp(),getOSMessage()'), edited.includes(startup));
                assert.ok(!loaded.includes(readStatic));
            } else {
                assert.equal(loaded, edited.replace('[getPublicIp()', '[false'));
            }
        }
    }
    const exposed = await loadMonitor();
    assert.equal(exposed.load, undefined);
});

async function staticCache() {
    const load = await privateLoader();
    const source = `
        async function start() { return ${startup}; }
        async function prepare(names, compressGzip, opts) {
            const scanState = { files: [], tsStart: Date.now() };
            for (const entryPathAbs of names) {
                ${readStatic}
                scanState.files.push({ name: entryPathAbs, ...fileData });
            }
            ${gzipSize}(bytes, file) => bytes + file.gz.length, 0);
            return { files: scanState.files, gzSize };
        }
        prepare
    `;
    return runInNewContext(load({ source }).source, {
        require(name) {
            assert.equal(name, 'node:fs/promises');
            return { readFile: async path => Buffer.from(path) };
        },
        ScanLimitError: Error,
    });
}

test('the private static cache bounds concurrent compression and preserves file order and bytes', async () => {
    const prepare = await staticCache();
    const names = Array.from({ length: 11 }, (_, i) => String(i));
    let active = 0;
    let peak = 0;
    const cache = await prepare(names, async raw => {
        peak = Math.max(peak, ++active);
        await new Promise(resolve => setTimeout(resolve, raw.toString() === '0' ? 20 : 1));
        active--;
        return Buffer.from('gz:' + raw);
    }, { limits: {} });
    assert.equal(peak, 4);
    assert.equal(active, 0);
    assert.equal(cache.gzSize, names.join('').length + 3 * names.length);
    assert.deepEqual(Array.from(cache.files, f => [f.name, f.raw.toString(), f.gz.toString()]),
        names.map(name => [name, name, 'gz:' + name]));
});

test('compression errors and scan deadlines prevent publishing the private cache', async () => {
    const prepare = await staticCache();
    let calls = 0;
    await assert.rejects(prepare(['a', 'b', 'c', 'd', 'e'], async () => {
        calls++;
        throw new Error('compression failed');
    }, { limits: {} }), /compression failed/);
    assert.equal(calls, 4);
    await assert.rejects(prepare(['a'], () => new Promise(resolve => setTimeout(resolve, 20)),
        { limits: { MAX_TIME: 1 } }), /MAX_TIME/);
});

test('the Windows monitor supplies pidtree and pidusage data without WMIC', {
    skip: process.platform !== 'win32',
}, async () => {
    const { children } = await loadMonitor();
    function query(args) {
        return new Promise((resolve, reject) => {
            const child = children.spawn('wmic', args, { windowsVerbatimArguments: true });
            let data = '';
            child.stdout.on('data', chunk => data += chunk);
            child.on('error', reject);
            child.on('close', code => code === 0 ? resolve(data.trim().split(/\r\n/)) : reject(new Error(data)));
        });
    }
    const tree = await query(['PROCESS', 'get', 'ParentProcessId,ProcessId']);
    assert.ok(tree.includes(process.ppid + ' ' + process.pid));
    const stats = await query(['PROCESS', 'where', '"ProcessId=' + process.pid + ' or ProcessId=' + process.ppid + '"',
        'get', 'CreationDate,KernelModeTime,ParentProcessId,ProcessId,UserModeTime,WorkingSetSize']);
    const row = stats.slice(1).map(line => line.split(' ')).find(fields => Number(fields[3]) === process.pid);
    assert.equal(row.length, 6);
    assert.match(row[0], /^\d{14}\.\d{6}\+000$/);
    assert.equal(Number(row[2]), process.ppid);
    assert.ok(Number(row[5]) > 0);
});

test('the private panel listens on loopback independently of game endpoints', async () => {
    const { Server, host } = await loadMonitor(undefined, undefined, {
        FXSERVER_PRIVATE_PANEL: '1', TXHOST_TXA_PORT: '40121', TXHOST_INTERFACE: '127.0.0.1',
    });
    const callback = () => {};
    assert.equal(host.process.env.TXHOST_INTERFACE, undefined);
    assert.deepEqual(new Server().listen(40121, '0.0.0.0', callback), [40121, '127.0.0.1', callback]);
    assert.deepEqual(new Server().listen(30120, '0.0.0.0', callback), [30120, '0.0.0.0', callback]);
    const exposed = await loadMonitor();
    assert.deepEqual(new exposed.Server().listen(40120, '0.0.0.0', callback), [40120, '0.0.0.0', callback]);
});
