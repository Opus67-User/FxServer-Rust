'use strict';

const vm = require('node:vm');
const net = require('node:net');
const lines = require('node:readline').createInterface({ input: process.stdin, crlfDelay: Infinity });
const operations = ['query', 'single', 'scalar', 'insert', 'update', 'prepare', 'rawExecute', 'transaction', 'execute', 'fetch'];
const methods = new Map(operations.flatMap(name => [
    [name, name + '_async'], [name + '_async', name + '_async'], [name + 'Sync', name + '_async']
]));
const completed = [];
const transactions = new Map();

function openTransaction(ticket, query) {
    return new Promise(resolve => {
        const finish = commit => {
            clearTimeout(timer);
            transactions.delete(ticket);
            resolve(commit);
        };
        const timer = setTimeout(() => finish(false), 30000);
        transactions.set(ticket, {query, finish});
        complete(ticket, {opened: true});
    });
}
let pending = 0;
let sequence = 0;

function connectionUrl(connection) {
    if (/^mysql:\/\//i.test(connection)) return new URL(connection);
    const fields = new Map();
    for (const pair of connection.split(';')) {
        if (!pair.trim()) continue;
        const split = pair.indexOf('=');
        if (split < 1) throw Error('Invalid database option');
        const key = pair.slice(0, split).trim().toLowerCase();
        if (!['host', 'server', 'user', 'uid', 'password', 'pwd', 'database', 'port', 'charset'].includes(key))
            throw Error('Unsupported database option');
        fields.set(key, pair.slice(split + 1).trim());
    }
    const host = fields.get('host') ?? fields.get('server');
    const port = fields.get('port') ?? '3306';
    if (!['127.0.0.1', 'localhost'].includes(host) || !/^\d+$/.test(port)) throw Error('Invalid local endpoint');
    const url = new URL('mysql://127.0.0.1:' + port);
    url.username = encodeURIComponent(fields.get('user') ?? fields.get('uid') ?? '');
    url.password = encodeURIComponent(fields.get('password') ?? fields.get('pwd') ?? '');
    url.pathname = '/' + encodeURIComponent(fields.get('database') ?? '');
    if (fields.has('charset')) url.searchParams.set('charset', fields.get('charset'));
    return url;
}

function start(source, connection) {
    const url = connectionUrl(connection);
    if (url.searchParams.get('charset')?.toLowerCase() === 'utf8mb4') url.searchParams.delete('charset');
    const database = decodeURIComponent(url.pathname.slice(1));
    if (url.protocol !== 'mysql:' || !['127.0.0.1', 'localhost'].includes(url.hostname)
        || !url.username || !url.password || !database || database.includes('/') || url.search || url.hash
        || url.port === '0') throw Error('Invalid local database URL');
    const port = Number(url.port || 3306);
    const api = new Map();
    const modules = new Set(['buffer', 'crypto', 'events', 'perf_hooks', 'stream', 'stream/web',
        'string_decoder', 'timers', 'url', 'util', 'zlib', 'diagnostics_channel']);
    const runtime = Object.freeze({ env: Object.freeze({}), nextTick: process.nextTick, version: process.version });
    const quiet = () => {};
    function status(message) {
        if (typeof message !== 'string') return;
        if (message.includes('Database server connection established!')) console.error('OxMySQL connected');
        if (message.startsWith('^3Unable to establish a connection')) console.error('OxMySQL connection failed');
    }
    const context = vm.createContext({
        Buffer, TextEncoder, TextDecoder, URL, URLSearchParams, AbortController, AbortSignal,
        clearInterval, clearTimeout, clearImmediate, setTimeout, setInterval, setImmediate,
        module: { exports: {} }, process: runtime,
        require(id) {
            const key = id.replace(/^node:/, '');
            if (modules.has(key)) return require('node:' + key);
            if (key === 'process') return runtime;
            if (key === 'fs') return { promises: {} };
            if (['net', 'http', 'https', 'tls'].includes(key)) return {};
            throw Error('Unsupported driver dependency');
        },
        exports: (name, fn) => api.set(name, fn),
        GetCurrentResourceName: () => 'oxmysql',
        GetConvar: (key, fallback) => key === 'mysql_connection_string' ? 'mysql://127.0.0.1/local' : fallback,
        GetConvarInt: (key, fallback) => key === 'mysql_versioncheck' ? 0 : fallback,
        RegisterCommand: quiet, ScheduleResourceTick: quiet, TriggerEvent: quiet, on: quiet, onNet: quiet,
        console: { log: status, warn: quiet, error: quiet }
    }, { codeGeneration: { strings: false, wasm: false } });
    context.global = context;
    vm.runInContext(source, context, { filename: 'oxmysql/dist/build.js', timeout: 500 });
    const driver = context.require_promise();
    const createPool = driver.createPool;
    driver.createPool = options => createPool({
        ...options,
        host: '127.0.0.1', port, database,
        user: decodeURIComponent(url.username), password: decodeURIComponent(url.password),
        stream: () => net.createConnection({ host: '127.0.0.1', port }),
        disableEval: true, connectionLimit: 8, queueLimit: 64, connectTimeout: 5000
    });
    for (const name of [...methods.values(), 'startTransaction', 'isReady', 'awaitConnection']) {
        if (!api.has(name)) throw Error('Missing database export');
    }
    return api;
}

function complete(ticket, result) {
    try {
        const encoded = JSON.stringify({ ticket, ...result });
        if (Buffer.byteLength(encoded) <= 512 * 1024) {
            completed.push(encoded);
            return;
        }
    } catch {}
    completed.push(JSON.stringify({ ticket, error: 'Invalid or oversized database result' }));
}

function dispatch(api, input) {
    if (input === null) {
        const batch = [];
        let size = 0;
        while (completed.length && (size += Buffer.byteLength(completed[0]) + 1) < 768 * 1024) {
            const entry = JSON.parse(completed.shift());
            batch.push(entry);
            if (!entry.opened) pending--;
        }
        return batch;
    }
    const [method, args] = input;
    if (method === 'isReady') return { value: api.get(method)() };
    if (method === 'finishTransaction') {
        transactions.get(args.id)?.finish(args.commit);
        return {};
    }
    if (pending >= 64) return { error: 'Database request limit exceeded' };
    if (!['awaitConnection', 'startTransaction', 'transactionQuery'].includes(method) && !methods.has(method)) return { error: 'Unknown database operation' };
    const ticket = ++sequence;
    pending++;
    const run = async () => {
        if (method === 'transactionQuery') {
            const transaction = transactions.get(args.id);
            if (!transaction) throw Error('Transaction is closed');
            return transaction.query(args.query, args.parameters);
        }
        const deadline = Date.now() + 10000;
        while (!api.get('isReady')()) {
            if (Date.now() >= deadline) throw Error('Database connection unavailable');
            await new Promise(resolve => setTimeout(resolve, 50));
        }
        if (method === 'awaitConnection') return api.get(method)();
        if (method === 'startTransaction') {
            return api.get(method)(query => openTransaction(ticket, query), args.caller);
        }
        return api.get(methods.get(method))(args.query, args.parameters, args.caller);
    };
    run().then(value => complete(ticket, { value }), err => complete(ticket, { error: String(err?.message || 'Database request failed').slice(0, 2048) }));
    return { ticket };
}

let api;
function fail() {
    console.error('OxMySQL host failed. Check the pinned bundle, local database URL and Node version.');
    process.exit(1);
}
process.on('uncaughtException', fail);
process.on('unhandledRejection', fail);
lines.on('line', line => {
    const input = JSON.parse(line);
    let response;
    if (!api) {
        api = start(...input);
        response = { database: true, commands: [], events: [], exports: ['isReady', 'awaitConnection', 'startTransaction', ...methods.keys()] };
    } else response = dispatch(api, input);
    process.stdout.write(JSON.stringify(['ready', response, pending > 0]) + '\n');
});
lines.on('close', () => process.exit(0));
