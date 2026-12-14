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
    class Agent {
        constructor(options) { this.options = options; }
        createConnection(options) { return options; }
    }
    const https = { Agent, globalAgent: new Agent({ keepAlive: true }) };
    class Server {
        listen(...args) { return args; }
    }
    const children = { spawn, spawnSync };
    const host = {
        process: { cwd: () => cwd, execPath, platform: process.platform, env: { SystemRoot: process.env.SystemRoot, ...env } },
        queueMicrotask,
        require(name) {
            if (name === 'node:http') return { Server };
            if (name === 'node:path') return win32;
            if (name === 'node:https') return https;
            if (name === 'node:child_process') return children;
            modules.push(name);
        },
    };
    runInNewContext(source, host);
    return { host, modules, cwd, children, Server, agent: https.globalAgent };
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
    assert.equal(host.GetResourceMetadata('monitor', 'version', 0), '8.1.2');
    assert.equal(host.GetResourceMetadata('monitor', 'version', 1), null);
    assert.equal(host.GetConvar('monitorMode'), 'true');
    assert.equal(host.GetConvar('txAdminServerMode', 'false'), 'false');
    assert.equal(host.GetConvar('citizen_root'), cwd + win32.sep);
    assert.equal(host.GetConvar('sv_licenseKey', 'missing'), 'missing');
});

test('only the initial loopback address probes are skipped, later diagnostics use normal routing', async () => {
    const { agent } = await loadMonitor();
    assert.equal(agent.options.keepAlive, true);
    const options = { localAddress: '127.0.0.1', port: 443, rejectUnauthorized: true };
    const hosts = ['api.myip.com', 'ipv4.jsonip.com', 'api.ipify.org', 'www.l2.io', 'api.my-ip.io'];
    for (const host of hosts) {
        const probe = { ...options, host };
        const error = await new Promise(resolve => {
            assert.equal(agent.createConnection(probe, resolve), undefined);
        });
        assert.match(error.message, /public IP/);
        assert.equal(agent.createConnection(probe).host, host);
    }
    const update = agent.createConnection({ ...options, host: 'changelogs-live.fivem.net' });
    assert.equal(update.localAddress, undefined);
    assert.equal(update.rejectUnauthorized, true);
    const other = { host: hosts[0], localAddress: '192.0.2.1' };
    assert.equal(agent.createConnection(other), other);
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
