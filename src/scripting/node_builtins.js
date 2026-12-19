function installBuiltins(context, resourceRoot) {
    const native = new Set([
        'timers/promises', 'diagnostics_channel', 'constants', 'punycode', 'dgram', 'dns', 'dns/promises', 'http', 'http2', 'https', 'net', 'tls',
        'assert', 'assert/strict', 'async_hooks', 'buffer', 'crypto', 'domain', 'events',
        'path', 'path/posix', 'path/win32', 'querystring', 'stream', 'stream/consumers',
        'stream/promises', 'stream/web', 'string_decoder', 'url', 'util', 'util/types', 'zlib'
    ]);
    const system = Object.freeze({ platform: process.platform, version: process.version,
        versions: {node: process.versions.node}, env: Object.freeze(Object.create(null)),
        argv: [], hrtime: process.hrtime,
        stdout: { fd: 1, isTTY: false, write: message => context.console.log(message) },
        stderr: { fd: 2, isTTY: false, write: message => context.console.error(message) },
        nextTick: process.nextTick, cwd: () => '.', pid: 0 });
    const builtin = context.require;
    const files = resourceFilesystem(resourceRoot, context);
    const { setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate } = context;
    const local = new Map(Object.entries({
        process: system,
        os: {platform: () => system.platform, release: require('node:os').release, EOL: require('node:os').EOL},
        tty: {isatty: () => false},
        fs: files, 'fs/promises': files.promises,
        timers: {promises: require('node:timers/promises'), setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate},
        perf_hooks: {performance: {now: () => performance.now()}}
    }));
    for (const key of ['fetch', 'Headers', 'Request', 'Response', 'FormData', 'Blob', 'WebSocket',
                       'ReadableStream', 'WritableStream', 'TransformStream']) {
        Object.defineProperty(context, key, {
            configurable: true, enumerable: true,
            get() { return globalThis[key]; },
            set(value) {
                Object.defineProperty(context, key, { value, writable: true, configurable: true, enumerable: true });
            }
        });
    }
    Object.assign(context, {
        process: system, Buffer, URL, URLSearchParams, AbortController, AbortSignal, TextEncoder, TextDecoder,
        require(id) {
            const key = id.replace(/^node:/, '');
            if (native.has(key)) return require('node:' + key);
            if (local.has(key)) return local.get(key);
            return builtin(id);
        }
    });
    return [...native, ...local.keys()];
}

function resourceFilesystem(resourceRoot, context) {
    const path = require('node:path');
    const { isUtf8 } = require('node:buffer');
    const { fileURLToPath } = require('node:url');
    const stripPrefix = value => value.replace(/^[\\/]{2}\?[\\/](?=[a-z]:[\\/])/i, '');
    const root = path.resolve(stripPrefix(resourceRoot));
    const getResourcePath = context.GetResourcePath;
    const displayPath = getResourcePath(context.GetCurrentResourceName());
    const displayRoot = path.resolve(stripPrefix(displayPath));
    if (path.relative(displayRoot, root)) {
        const canonical = root.split(path.sep).join('/');
        context.GetResourcePath = (...args) => {
            const value = getResourcePath(...args);
            return value === displayPath ? canonical : value;
        };
    }
    function outside(relative) {
        return relative === '..' || relative.startsWith('..' + path.sep) || path.isAbsolute(relative);
    }
    function denied() {
        throw Object.assign(Error('Access outside resource permissions'), { code: 'ERR_ACCESS_DENIED' });
    }
    function childPath(parent, name) {
        if (/[. ]$/.test(name) || name.includes(':')) denied();
        return path.join(parent, name);
    }
    function verifyEntry(current) {
        const stat = fs.lstatSync(current);
        if (stat.isSymbolicLink() || (stat.isFile() && stat.nlink !== 1)) denied();
        if (path.relative(current, stripPrefix(fs.realpathSync.native(current)))) denied();
        return stat;
    }
    function checked(file, allowRoot) {
        if (file instanceof URL) file = fileURLToPath(file);
        if (Buffer.isBuffer(file)) file = file.toString();
        if (typeof file !== 'string') denied();
        file = stripPrefix(file);
        if (!path.isAbsolute(file) || file.includes('\0')) denied();
        const target = path.resolve(file);
        let relative = path.relative(root, target);
        if (outside(relative) && displayRoot !== root) relative = path.relative(displayRoot, target);
        if (!relative) return allowRoot ? root : denied();
        if (outside(relative)) denied();
        let current = root;
        for (const part of relative.split(path.sep)) {
            current = childPath(current, part);
            try {
                verifyEntry(current);
            } catch (error) {
                if (error.code !== 'ENOENT') throw error;
            }
        }
        return current;
    }
    function verifyTree(directory) {
        const pending = [directory];
        while (pending.length) {
            const parent = pending.pop();
            for (const name of fs.readdirSync(parent, {encoding: 'buffer'})) {
                if (!isUtf8(name)) denied();
                const child = childPath(parent, name.toString());
                if (verifyEntry(child).isDirectory()) pending.push(child);
            }
        }
    }
    const files = { constants: fs.constants, Dirent: fs.Dirent, Stats: fs.Stats, promises: {} };
    const descriptors = new Set();
    function owned(fd) {
        if (!descriptors.has(fd)) denied();
        return fd;
    }
    function remember(fd) {
        descriptors.add(fd);
        return fd;
    }
    function callbackOperation(fn) {
        return (...args) => {
            const callback = args[args.length - 1];
            try {
                return fn(...args);
            } catch (error) {
                if (typeof callback !== 'function' || !error.code) throw error;
                callback(error);
            }
        };
    }
    files.openSync = (file, ...args) => remember(fs.openSync(checked(file, false), ...args));
    files.open = callbackOperation((file, ...args) => {
        const callback = args.pop();
        if (typeof callback !== 'function') throw TypeError('Expected open callback');
        fs.open(checked(file, false), ...args, (error, fd) => {
            if (!error) remember(fd);
            callback(error, fd);
        });
    });
    files.closeSync = fd => {
        fs.closeSync(owned(fd));
        descriptors.delete(fd);
    };
    files.close = callbackOperation((fd, callback) => {
        fs.close(owned(fd), callback);
        descriptors.delete(fd);
    });
    for (const operation of ['read', 'readv', 'write', 'writev', 'fstat', 'ftruncate', 'fsync', 'fdatasync', 'futimes']) {
        const sync = operation + 'Sync';
        files[operation] = callbackOperation((fd, ...args) => fs[operation](owned(fd), ...args));
        files[sync] = (fd, ...args) => fs[sync](owned(fd), ...args);
    }
    const queries = new Set(['access', 'exists', 'lstat', 'stat', 'statfs', 'realpath', 'readdir', 'opendir', 'watch']);
    const operations = [...queries, 'mkdir', 'rmdir', 'rm', 'unlink', 'readFile', 'writeFile',
        'appendFile', 'truncate', 'utimes', 'rename', 'copyFile', 'createReadStream', 'createWriteStream'];
    function invoke(method, operation, args) {
        if (typeof args[0] === 'number' && ['readFile', 'writeFile', 'appendFile'].includes(operation)) {
            owned(args[0]);
        } else {
            args[0] = checked(args[0], queries.has(operation));
        }
        if (operation === 'rename' || operation === 'copyFile') args[1] = checked(args[1], false);
        if (['readdir', 'opendir', 'watch'].includes(operation) && args[1] && typeof args[1] === 'object') {
            args[1] = { ...args[1] };
            if (args[1].recursive) {
                if (operation === 'watch') denied();
                verifyTree(args[0]);
            }
        }
        if (operation === 'createReadStream' || operation === 'createWriteStream') {
            if (args[1] && typeof args[1] === 'object') {
                args[1] = {...args[1]};
                if (args[1].fd != null || args[1].fs != null) denied();
            }
        }
        return method(...args);
    }
    for (const operation of operations) {
        for (const key of [operation, operation + 'Sync']) {
            if (typeof fs[key] !== 'function') continue;
            const run = (...args) => invoke(fs[key], operation, args);
            files[key] = key.endsWith('Sync') || ['watch', 'exists', 'createReadStream', 'createWriteStream'].includes(key)
                ? run : callbackOperation(run);
        }
        if (typeof fs.promises[operation] === 'function') {
            files.promises[operation] = async (...args) => invoke(fs.promises[operation], operation, args);
        }
    }
    files.promises.watch = (...args) => invoke(fs.promises.watch, 'watch', args);
    files.realpathSync.native = file => fs.realpathSync.native(checked(file, true));
    files.realpath.native = callbackOperation((file, ...args) => fs.realpath.native(checked(file, true), ...args));
    files.promises.constants = fs.constants;
    files.promises.open = async (file, ...args) => fs.promises.open(checked(file, false), ...args);
    return files;
}
