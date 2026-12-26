'use strict';

const vm = require('node:vm');
const net = require('node:net');
let bundle = readText(Number(process.argv.splice(1, 1)[0]));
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
let connected = false;

function start(source, connection, resource, filename) {
    let settings;
    try {
        settings = localDatabase(connection);
    } catch {
        console.error('Invalid mysql_connection_string. Use mysql://user:password@127.0.0.1:3306/database?charset=utf8mb4 or local server, user, password and database fields. Encode special URL characters.');
        process.exit(1);
    }
    const { port, database, user, password } = settings;
    const api = new Map();
    const modules = new Set(['assert', 'path', 'buffer', 'crypto', 'events', 'perf_hooks', 'stream', 'stream/web',
        'string_decoder', 'timers', 'url', 'util', 'zlib', 'diagnostics_channel']);
    const runtime = Object.freeze({
        env: Object.freeze({}), stderr: Object.freeze({ fd: 2 }),
        nextTick: process.nextTick, version: process.version
    });
    const deny = () => { throw Error('Database driver file access disabled'); };
    const quiet = () => {};
    function status(message) {
        if (typeof message !== 'string') return;
        if (message.includes('Database server connection established!')) connected = true;
        if (message.startsWith('^3Unable to establish a connection')) console.error('OxMySQL connection failed. Check the local port, database name and account grants.');
    }
    const context = vm.createContext({
        Buffer, TextEncoder, TextDecoder, URL, URLSearchParams, AbortController, AbortSignal,
        clearInterval, clearTimeout, clearImmediate, setTimeout, setInterval, setImmediate,
        module: { exports: {} }, process: runtime,
        require(id) {
            const key = id.replace(/^node:/, '');
            if (modules.has(key)) return require('node:' + key);
            if (key === 'process') return runtime;
            if (key === 'tty') return { isatty: () => false };
            if (key === 'fs') return {
                promises: {}, stat: deny, readFile: deny, writeFile: deny, readdir: deny, mkdir: deny
            };
            if (['net', 'http', 'https', 'tls', 'os'].includes(key)) return {};
            throw Error('Unsupported driver dependency');
        },
        exports: (name, fn) => api.set(name, fn),
        GetCurrentResourceName: () => resource,
        GetConvar: (key, fallback) => key === 'mysql_connection_string' ? 'mysql://127.0.0.1/local' : fallback,
        GetConvarInt: (key, fallback) => key === 'mysql_versioncheck' ? 0 : fallback,
        RegisterCommand: quiet, ScheduleResourceTick: quiet, TriggerEvent: quiet, on: quiet, onNet: quiet,
        console: { log: status, warn: quiet, error: quiet }
    }, { codeGeneration: { strings: false, wasm: false } });
    context.global = context;
    vm.runInContext(source, context, { filename, timeout: 500 });
    const driver = context.require_promise();
    const createPool = driver.createPool;
    driver.createPool = options => createPool({
        ...options,
        host: '127.0.0.1', port, database,
        user, password,
        stream: () => net.createConnection({ host: '127.0.0.1', port }),
        disableEval: true, connectionLimit: 8, queueLimit: 64, connectTimeout: 5000
    });
    for (const name of [...methods.values(), 'startTransaction', 'isReady', 'awaitConnection']) {
        if (!api.has(name)) throw Error('Missing database export');
    }
    return api;
}

function encodeResult(result, method) {
    const types = [];
    function convert(value, path) {
        if (Buffer.isBuffer(value)) {
            if (method !== 'prepare_async') types.push(['bytes', path]);
            return Array.from(value);
        }
        if (typeof value === 'number' && Number.isInteger(value) && (value > 0xffffffff || value < -0x80000000)) {
            types.push(['double', path]);
        }
        if (Array.isArray(value)) return value.map((item, i) => convert(item, [...path, i + 1]));
        if (value && typeof value === 'object' && typeof value.toJSON !== 'function') {
            return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, convert(item, [...path, key])]));
        }
        return value;
    }
    const value = convert(result, []);
    return types.length ? { value, types } : { value };
}

function complete(ticket, result) {
    try {
        const encoded = JSON.stringify({ ticket, ...result });
        const bytes = Buffer.byteLength(encoded);
        if (bytes <= 512 * 1024) {
            completed.push({ encoded, bytes, opened: result.opened === true });
            return;
        }
    } catch {}
    const encoded = JSON.stringify({ ticket, error: 'Invalid or oversized database result' });
    completed.push({ encoded, bytes: Buffer.byteLength(encoded), opened: false });
}

function pollResults() {
    const batch = [];
    let size = 0;
    while (completed.length && (size += completed[0].bytes + 1) < 768 * 1024) {
        const entry = completed.shift();
        batch.push(entry.encoded);
        if (!entry.opened) pending--;
    }
    return '[' + batch.join(',') + ']';
}

function dispatch(api, input) {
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
    run().then(value => complete(ticket, encodeResult(value, methods.get(method))), err => complete(ticket, { error: String(err?.message || 'Database request failed').slice(0, 2048) }));
    return { ticket };
}

let api;
function fail() {
    console.error('OxMySQL host failed. Check the installed bundle, local database URL and Node version.');
    process.exit(1);
}
process.on('uncaughtException', fail);
process.on('unhandledRejection', fail);
lines.on('line', line => {
    const input = JSON.parse(line);
    let encoded;
    if (!api) {
        api = start(bundle, ...input);
        bundle = null;
        encoded = JSON.stringify({ database: true, commands: [], events: [], exports: ['isReady', 'awaitConnection', 'startTransaction', ...methods.keys()] });
    } else if (input === null) encoded = pollResults();
    else encoded = JSON.stringify(dispatch(api, input));
    const messages = connected ? [['info', 'OxMySQL connected']] : [];
    connected = false;
    process.stdout.write(`\x01["ready",${encoded},${pending > 0},${JSON.stringify(messages)}]\n`);
});
lines.on('close', () => process.exit(0));
