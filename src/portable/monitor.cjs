const path = require('node:path');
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

const gameHost = process.env.FXSERVER_GAME_HOST;
if (gameHost) {
    children.spawn = function (command, args, options) {
        if (path.basename(command) !== 'ld-musl-x86_64.so.1') return spawn(command, args, options);
        return spawn(gameHost, args.slice(args.indexOf('citizen_dir') + 2), options);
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
    ['version', 'FXServer-master SERVER v1.0.0.38790 ' + process.platform],
]);

globalThis.IsDuplicityVersion = () => true;
globalThis.GetConvar = (name, fallback) => convars.get(name) ?? fallback;
globalThis.GetCurrentResourceName = () => 'monitor';
globalThis.GetResourceMetadata = (name, key, index) =>
    name === 'monitor' && key === 'version' && index === 0 ? '8.1.3' : null;
globalThis.GetResourcePath = name => name === 'monitor' ? monitor : null;

function passwordRequest(request) {
    const result = spawnSync(gameHost ?? process.execPath, ['--txadmin-password'], {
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

async function compressStaticFiles(state, limits, compress, LimitError) {
    let next = 0;
    async function worker() {
        while (next < state.files.length) {
            const file = state.files[next++];
            try {
                file.gz = await compress(file.raw);
                const elapsed = Date.now() - state.tsStart;
                if (limits.MAX_TIME && elapsed > limits.MAX_TIME) {
                    throw new LimitError('MAX_TIME', limits.MAX_TIME, elapsed);
                }
            } catch (error) {
                next = state.files.length;
                throw error;
            }
        }
    }
    await Promise.all(Array.from({ length: Math.min(4, state.files.length) }, worker));
}

function replaceTogether(source, times, replacements) {
    const edits = [];
    for (const [marker, replacement] of Object.entries(replacements)) {
        let found = 0;
        for (let at = source.indexOf(marker); at >= 0; at = source.indexOf(marker, at + marker.length)) {
            edits.push([at, marker.length, replacement]);
            found++;
        }
        if (found !== times) return source;
    }
    let end = 0;
    const parts = edits.sort((a, b) => a[0] - b[0]).flatMap(([at, length, replacement]) => {
        const kept = source.subarray(end, at);
        end = at + length;
        return [kept, Buffer.from(replacement)];
    });
    return Buffer.concat([...parts, source.subarray(end)]);
}

function checkReadinessSooner(source) {
    const limit = 'const tickLimit=100;let counter=0;let interval;';
    const start = 'interval=setInterval(check,150)';
    return replaceTogether(source, 3, {
        [limit]: limit.replace('100', '1000'),
        [start]: start.replace('150', '15'),
    });
}

function privateStartup() {
    const { registerHooks } = require('node:module');
    const { pathToFileURL } = require('node:url');
    const core = pathToFileURL(require.resolve(path.join(monitor, 'core', 'index.js'))).href;
    const startup = 'Promise.allSettled([getPublicIp(),getOSMessage(),awaitMasterPin,awaitHttp,awaitDatabase])';
    const read = 'const fileData=await getCompressedFile(entryPathAbs);';
    const size = 'const gzSize=scanState.files.reduce(';
    return registerHooks({
        load(url, context, nextLoad) {
            const result = nextLoad(url, context);
            if (url !== core) return result;
            const direct = replaceTogether(checkReadinessSooner(Buffer.from(result.source)), 1, {
                [startup]: startup.replace('getPublicIp()', 'false'),
            });
            const source = replaceTogether(direct, 1, {
                [read]: 'const fileData={raw:await require("node:fs/promises").readFile(entryPathAbs)};',
                [size]: `await (${compressStaticFiles})(scanState,opts.limits,compressGzip,ScanLimitError);${size}`,
            });
            return { ...result, source };
        },
    });
}

const nodeModule = require('node:module');
nodeModule.enableCompileCache?.(path.join(runtime, 'node-cache'));
setTimeout(() => nodeModule.flushCompileCache?.(), 5000).unref();
const hook = privatePanel && privateStartup();
try {
    require(path.join(monitor, 'entrypoint.js'));
} finally {
    if (hook) hook.deregister();
}
