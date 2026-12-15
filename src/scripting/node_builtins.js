function installBuiltins(context) {
    const native = new Set([
        'assert', 'assert/strict', 'async_hooks', 'buffer', 'crypto', 'events',
        'path', 'path/posix', 'path/win32', 'querystring', 'stream', 'stream/consumers',
        'stream/promises', 'stream/web', 'string_decoder', 'url', 'util', 'util/types', 'zlib'
    ]);
    const system = Object.freeze({ platform: process.platform, version: process.version,
        versions: {node: process.versions.node}, env: Object.freeze(Object.create(null)),
        stderr: { fd: 2, isTTY: false, write: message => context.console.error(message) },
        nextTick: process.nextTick, cwd: () => '.', pid: 0 });
    const builtin = context.require;
    const denied = () => { throw Object.assign(Error('Operation denied by isolated Node host'), {code: 'ERR_ACCESS_DENIED'}); };
    const temporary = new Map();
    const root = path.join(context.GetResourcePath(context.GetCurrentResourceName()), 'tmp');
    const filename = file => {
        if (typeof file !== 'string' || path.dirname(file) !== root || !/^[a-zA-Z0-9_-]+(?:[.][a-zA-Z0-9_-]+)*$/.test(path.basename(file)))
            throw Error('Unsupported temporary file');
        return path.basename(file);
    };
    let used = 0;
    const files = { ...builtin('fs'), readFileSync: denied, readFile: denied, createReadStream: denied, promises: {
        async mkdir(dir) {
            if (dir !== root) throw Error('Unsupported temporary directory');
        },
        async appendFile(file, data) {
            const key = filename(file);
            const bytes = Buffer.from(data);
            if (used + bytes.length > 32 * 1024 * 1024 || (!temporary.has(key) && temporary.size >= 32))
                throw Error('Temporary storage limit exceeded');
            const chunks = temporary.get(key) || [];
            if (chunks.length >= 4096) throw Error('Temporary chunk limit exceeded');
            chunks.push(bytes);
            temporary.set(key, chunks);
            used += bytes.length;
        },
        async readFile(file) {
            const chunks = temporary.get(filename(file));
            if (!chunks) throw Error('Temporary file not found');
            return Buffer.concat(chunks);
        },
        async unlink(file) {
            const key = filename(file);
            for (const chunk of temporary.get(key) || []) used -= chunk.length;
            temporary.delete(key);
        }
    }};
    const { isIP, isIPv4, isIPv6 } = require('node:net');
    const { METHODS, STATUS_CODES, OutgoingMessage, IncomingMessage, ServerResponse } = require('node:http');
    const { setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate } = context;
    function transport(protocol) {
        class Agent extends require(protocol).Agent {
            createConnection() { return denied(); }
        }
        return { Agent, request: denied, get: denied, createServer: denied };
    }
    const local = new Map(Object.entries({
        process: system,
        os: {platform: () => system.platform, EOL: require('node:os').EOL},
        tty: {isatty: () => false},
        fs: files, 'fs/promises': files.promises,
        tls: {connect: denied, createSecureContext: denied},
        net: {isIP, isIPv4, isIPv6, connect: denied, createConnection: denied},
        http: {...transport('node:http'), METHODS, STATUS_CODES, OutgoingMessage, IncomingMessage, ServerResponse},
        https: transport('node:https'),
        timers: {setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate},
        perf_hooks: {performance: {now: () => performance.now()}}
    }));
    Object.assign(context, {
        process: system, Buffer, URL, URLSearchParams, AbortController, TextEncoder, TextDecoder,
        require(id) {
            const key = id.replace(/^node:/, '');
            if (native.has(key)) return require('node:' + key);
            if (local.has(key)) return local.get(key);
            return builtin(id);
        }
    });
    return [...native, ...local.keys()];
}
