const path = require('node:path');
const https = require('node:https');
const children = require('node:child_process');
const { spawnSync, spawn } = children;

function processQuery(args) {
    if (!Array.isArray(args) || args[0] !== 'PROCESS') return;
    if (args.length === 3 && args[1] === 'get' && args[2] === 'ParentProcessId,ProcessId') {
        return "'ParentProcessId ProcessId'; Get-CimInstance Win32_Process -Property ParentProcessId,ProcessId | ForEach-Object { $_.ParentProcessId,$_.ProcessId -join ' ' }";
    }
    const columns = 'CreationDate,KernelModeTime,ParentProcessId,ProcessId,UserModeTime,WorkingSetSize';
    if (args.length !== 5 || args[1] !== 'where' || args[3] !== 'get' || args[4] !== columns
        || !/^"ProcessId=\d+(?: or ProcessId=\d+)*"$/.test(args[2])) return;
    return "'" + columns + "'; Get-CimInstance Win32_Process -Filter '" + args[2].slice(1, -1) +
        "' | ForEach-Object { ($_.CreationDate.ToUniversalTime().ToString('yyyyMMddHHmmss.ffffff') + '+000')," +
        "$_.KernelModeTime,$_.ParentProcessId,$_.ProcessId,$_.UserModeTime,$_.WorkingSetSize -join ' ' }";
}

if (process.platform === 'win32') {
    children.spawn = function (command, args, options) {
        const query = command === 'wmic' && processQuery(args);
        if (!query) return spawn(command, args, options);
        const shell = path.join(process.env.SystemRoot, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
        return spawn(shell, ['-NoProfile', '-NonInteractive', '-Command', "$ErrorActionPreference='Stop'; " + query],
            { windowsHide: true, timeout: 10000 });
    };
}

const privatePanel = process.env.FXSERVER_PRIVATE_PANEL === '1';
if (privatePanel) {
    const { Server } = require('node:http');
    const listen = Server.prototype.listen;
    const port = Number(process.env.TXHOST_TXA_PORT);
    delete process.env.TXHOST_INTERFACE;
    Server.prototype.listen = function (number, ...args) {
        if (Number(number) === port) {
            if (typeof args[0] === 'string') args.shift();
            args.unshift('127.0.0.1');
        }
        return listen.call(this, number, ...args);
    };
}

const runtime = process.cwd();
const monitor = path.join(runtime, 'citizen', 'system_resources', 'monitor');
const convars = new Map([
    ['monitorMode', 'true'],
    ['citizen_root', runtime + path.sep],
    ['version', 'FXServer-master SERVER v1.0.0.38781 win32'],
]);

globalThis.IsDuplicityVersion = () => true;
globalThis.GetConvar = (name, fallback) => convars.get(name) ?? fallback;
globalThis.GetCurrentResourceName = () => 'monitor';
globalThis.GetResourceMetadata = (name, key, index) =>
    name === 'monitor' && key === 'version' && index === 0 ? '8.1.2' : null;
globalThis.GetResourcePath = name => name === 'monitor' ? monitor : null;

function passwordRequest(request) {
    const result = spawnSync(process.execPath, ['--txadmin-password'], {
        input: JSON.stringify(request),
        encoding: 'utf8',
        windowsHide: true,
        timeout: 15000,
    });
    if (result.status !== 0 || result.error) throw new Error('txAdmin password operation failed');
    return JSON.parse(result.stdout);
}

globalThis.GetPasswordHash = password => passwordRequest({ Hash: password });
globalThis.VerifyPasswordHash = (password, hash) => passwordRequest({ Verify: [password, hash] }) === true;

const startupIpChecks = new Set([
    'api.ipify.org', 'api.myip.com', 'ipv4.jsonip.com', 'api.my-ip.io', 'www.l2.io',
]);

class LoopbackDashboardAgent extends https.Agent {
    createConnection(options, callback) {
        if (!privatePanel && options.localAddress !== '127.0.0.1') return super.createConnection(options, callback);
        if (startupIpChecks.delete(options.host)) {
            queueMicrotask(() => callback(new Error('Loopback dashboard does not need a public IP')));
            return;
        }
        return super.createConnection(options.localAddress === '127.0.0.1'
            ? { ...options, localAddress: undefined } : options, callback);
    }
}

https.globalAgent = new LoopbackDashboardAgent(https.globalAgent.options);
require(path.join(monitor, 'entrypoint.js'));
