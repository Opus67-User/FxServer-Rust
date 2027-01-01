function lazily(target, name, load, enumerable = true) {
    const define = value => Object.defineProperty(target, name, { value, writable: true, configurable: true, enumerable });
    return Object.defineProperty(target, name, {
        configurable: true, enumerable,
        get() {
            const value = load();
            define(value);
            return value;
        },
        set: define
    });
}

const deniedBuiltins = ['child_process', 'cluster', 'inspector', 'inspector/promises', 'repl', 'test', 'trace_events', 'vm', 'wasi',
    'worker_threads'];

const childBuiltins = ['child_process', 'cluster'];

function deniedBuiltin(name, context) {
    const [flag, command] = childBuiltins.includes(name)
        ? ['--allow-child-process', 'add_unsafe_child_process_permission'] : ['--allow-worker', 'add_unsafe_worker_permission'];
    let reported = false;
    const denied = () => {
        if (!reported) {
            reported = true;
            context.console.warn(`Node module ${name} was denied. Add "${command} ${context.GetCurrentResourceName()}" to server.cfg to allow it.`);
        }
        throw Object.assign(Error(`Access to this API has been restricted. Use ${flag} to manage permissions.`), { code: 'ERR_ACCESS_DENIED' });
    };
    const values = Object.fromEntries(Object.entries(require('node:' + name))
        .map(([key, value]) => [key, typeof value === 'function' ? function () { denied(); } : undefined]));
    if (name === 'worker_threads') {
        const threads = require('node:worker_threads');
        for (const key of ['MessageChannel', 'MessagePort', 'isMarkedAsUntransferable', 'markAsUncloneable', 'markAsUntransferable',
            'receiveMessageOnPort']) {
            if (key in threads) values[key] = threads[key];
        }
        Object.assign(values, { isMainThread: true, threadId: 0, parentPort: null, workerData: null });
    }
    if (name === 'cluster') Object.assign(values, { isMaster: true, isPrimary: true, isWorker: false });
    return values;
}

const sharedOutput = ['ignore', 2, 2, 'ipc'];

function detachStdio(options) {
    const stdio = options?.stdio;
    if (stdio === 'inherit') return { ...options, stdio: sharedOutput.slice(0, 3) };
    if (!Array.isArray(stdio)) return options;
    return {
        ...options, stdio: stdio.map((value, index) => {
            const fd = value === 'inherit' ? index : value?.fd ?? value;
            return fd === 0 ? 'ignore' : fd === 1 ? 2 : value;
        })
    };
}

function createCluster() {
    const cluster = require('node:cluster');
    const setup = cluster.setupPrimary;
    Object.assign(cluster.settings, { execArgv: [], stdio: sharedOutput });
    cluster.setupPrimary = cluster.setupMaster = options => setup.call(cluster,
        options?.silent && !options.stdio ? { ...options, stdio: undefined } : detachStdio(options));
    return cluster;
}

function createChildProcess() {
    const childProcess = require('node:child_process');
    const values = { ...childProcess };
    for (const name of ['spawn', 'spawnSync', 'execFileSync', 'execSync']) {
        values[name] = (...args) => childProcess[name](...args.map(detachStdio));
    }
    values.fork = (file, args, options) => {
        if (!Array.isArray(args)) {
            options ??= args;
            args = [];
        }
        const stdio = options?.stdio ?? (options?.silent ? undefined : sharedOutput);
        return childProcess.fork(file, args, detachStdio({ execArgv: [], ...options, stdio }));
    };
    return values;
}

function createProcess(context, root, permissions) {
    const { EventEmitter } = require('node:events');
    const output = (fd, write) => Object.assign(new EventEmitter(), {
        fd, isTTY: false, writable: true, write: message => { write(String(message)); return true; }, end() {}
    });
    const prototype = Object.create(EventEmitter.prototype, {
        constructor: { value: function process() {}, writable: true, configurable: true }
    });
    const system = Object.create(prototype, { [Symbol.toStringTag]: { value: 'process', configurable: true } });
    EventEmitter.call(system);
    const inWorker = name => () => {
        throw Object.assign(TypeError(`process.${name}() is not supported in workers`), { code: 'ERR_WORKER_UNSUPPORTED_OPERATION' });
    };
    const restricted = () => {
        throw Object.assign(Error('Access to this API has been restricted.'), { code: 'ERR_ACCESS_DENIED' });
    };
    lazily(system, 'allowedNodeEnvironmentFlags', () => new Set(process.allowedNodeEnvironmentFlags));
    lazily(system, 'stdin', () => {
        const { PassThrough } = require('node:stream');
        const stdin = Object.assign(new PassThrough(), { fd: 0, isTTY: false });
        stdin.end();
        return stdin;
    });
    return Object.assign(system, {
        title: 'node', platform: process.platform, arch: process.arch, version: process.version,
        versions: { ...process.versions }, release: { name: 'node' }, features: { ...process.features },
        config: { variables: {}, target_defaults: {} },
        env: {}, argv: [], execArgv: [], execPath: permissions.child_process ? process.execPath : '', pid: 0, ppid: 0, exitCode: undefined,
        hrtime: process.hrtime, uptime: process.uptime, memoryUsage: process.memoryUsage,
        cpuUsage: process.cpuUsage, resourceUsage: process.resourceUsage, nextTick: process.nextTick,
        cwd: () => root, umask: () => 0,
        emitWarning: warning => context.console.warn(String(warning)),
        exit() { throw Error('process.exit is not available to resources'); },
        abort: inWorker('abort'), chdir: inWorker('chdir'),
        dlopen: restricted, kill: restricted, loadEnvFile: restricted,
        getActiveResourcesInfo: process.getActiveResourcesInfo, availableMemory: process.availableMemory,
        constrainedMemory: process.constrainedMemory, threadCpuUsage: process.threadCpuUsage,
        hasUncaughtExceptionCaptureCallback: () => false,
        ref() {}, unref() {}, setSourceMapsEnabled() {},
        sourceMapsEnabled: false, domain: null,
        stdout: output(1, message => context.console.log(message)),
        stderr: output(2, message => context.console.error(message))
    });
}

function hideServerFrames(error, frames) {
    const internal = /^(?:fxserver-node|resource-host|\[eval\].*|node:vm|node:internal\/(?:vm|process\/execution).*)$/;
    let text;
    try { text = Error.prototype.toString.call(error); } catch { text = '<error>'; }
    let hidden = false;
    for (const frame of frames) {
        const file = frame.getFileName() ?? '';
        hidden = internal.test(file) || (hidden && file === 'node:internal/process/task_queues');
        if (!hidden) text += '\n    at ' + frame;
    }
    return text;
}

function matchNodeGlobals(context, run) {
    const ordinary = Function.prototype[Symbol.hasInstance];
    for (const name of ['Error', 'TypeError', 'RangeError', 'SyntaxError', 'ReferenceError', 'EvalError', 'URIError', 'AggregateError',
        'Array', 'Promise']) {
        const own = run(name);
        const host = globalThis[name];
        Object.defineProperty(own, Symbol.hasInstance, {
            configurable: true,
            value(value) { return ordinary.call(this, value) || (this === own && ordinary.call(host, value)); }
        });
    }
    Error.prepareStackTrace = hideServerFrames;
    run('Error').prepareStackTrace = hideServerFrames;
    Object.defineProperty(run('globalThis'), Symbol.toStringTag, { value: 'global', configurable: true });
    delete context.resourceName;

    const { log, error, warn } = context.console;
    const stream = write => Object.assign(new (require('node:events'))(), {
        write(text) { write(String(text).replace(/\n$/, '')); return true; }
    });
    let full;
    const createFull = () => full ??= new (require('node:console').Console)({ stdout: stream(log), stderr: stream(error), colorMode: false });
    for (const name of ['time', 'timeLog', 'timeEnd', 'count', 'countReset', 'group', 'groupCollapsed', 'groupEnd',
        'table', 'dir', 'dirxml', 'assert', 'trace']) lazily(context.console, name, () => createFull()[name]);
    context.console.debug = log;
    context.console.clear = () => {};
    context.console.assert = (value, ...args) => {
        if (value) return;
        if (typeof args[0] === 'string') args[0] = 'Assertion failed: ' + args[0];
        else args.unshift('Assertion failed');
        warn(...args);
    };
    for (const key of ['console', 'module', 'process', 'Buffer', 'URL', 'URLSearchParams', 'AbortController', 'AbortSignal',
        'TextEncoder', 'TextDecoder']) {
        Object.defineProperty(context, key, { enumerable: false });
    }
}

function createOs(root) {
    const os = require('node:os');
    const values = Object.fromEntries(['arch', 'availableParallelism', 'cpus', 'endianness', 'freemem', 'loadavg', 'machine',
        'platform', 'release', 'totalmem', 'type', 'uptime', 'version', 'constants', 'EOL', 'devNull'].map(key => [key, os[key]]));
    return Object.assign(values, {
        homedir: () => root, tmpdir: () => root, hostname: () => 'localhost', networkInterfaces: () => ({}),
        userInfo: () => ({ username: '', uid: -1, gid: -1, shell: null, homedir: root })
    });
}

function createSqlite(root) {
    const { resolve } = require('node:path');
    const sqlite = require('node:sqlite');
    const place = file => typeof file === 'string' && file && !/^(?::memory:$|file:)/.test(file) ? resolve(root, file) : file;
    return {
        ...sqlite,
        DatabaseSync: class DatabaseSync extends sqlite.DatabaseSync {
            constructor(file, ...options) { super(place(file), ...options); }
        },
        backup: (database, file, ...options) => sqlite.backup(database, place(file), ...options)
    };
}

const stripPrefix = value => value.replace(/^[\\/]{2}\?[\\/](?=[a-z]:[\\/])/i, '');

function installBuiltins(context, resourceRoot, permissions, folders) {
    const path = require('node:path');
    const { fileURLToPath } = require('node:url');
    const root = path.resolve(stripPrefix(resourceRoot));
    const native = new Set([
        '_http_agent', '_http_client', '_http_common', '_http_incoming', '_http_outgoing', '_http_server', '_tls_common', '_tls_wrap',
        'perf_hooks', 'readline', 'readline/promises', 'sys', 'timers/promises', 'diagnostics_channel', 'constants', 'punycode', 'dgram', 'dns', 'dns/promises', 'http', 'http2', 'https', 'net', 'tls',
        'assert', 'assert/strict', 'async_hooks', 'buffer', 'crypto', 'domain', 'events',
        'path', 'path/posix', 'path/win32', 'querystring', 'stream', 'stream/consumers',
        'stream/promises', 'stream/web', 'string_decoder', 'url', 'util', 'util/types', 'zlib'
    ]);
    const system = createProcess(context, root, permissions);
    const builtin = context.require;
    const { files, locate } = resourceFilesystem(resourceRoot, context, folders);
    const { setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate } = context;
    const local = new Map(Object.entries({
        process: system,
        tty: {isatty: () => false, ReadStream: class ReadStream {}, WriteStream: class WriteStream {}},
        fs: files, 'fs/promises': undefined,
        timers: {setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate},
        console: lazily(Object.create(context.console), 'Console', () => require('node:console').Console),
        module: {}
    }));
    lazily(local.get('timers'), 'promises', () => require('node:timers/promises'));
    const created = {
        os: () => createOs(root),
        sqlite: () => createSqlite(root),
        v8: () => Object.fromEntries(['serialize', 'deserialize', 'Serializer', 'Deserializer', 'DefaultSerializer',
            'DefaultDeserializer', 'getHeapStatistics', 'getHeapSpaceStatistics'].map(key => [key, require('node:v8')[key]]))
    };
    for (const name of Object.keys(created)) local.set(name, undefined);
    for (const name of deniedBuiltins) {
        const allowed = name === 'worker_threads' ? permissions.worker
            : childBuiltins.includes(name) ? permissions.child_process
            : permissions.worker || permissions.child_process;
        if (allowed) native.add(name);
        else local.set(name, undefined);
    }
    if (native.delete('child_process')) local.set('child_process', createChildProcess());
    if (native.delete('cluster')) local.set('cluster', createCluster());
    if (native.delete('vm')) {
        local.set('vm', {
            ...vm,
            runInThisContext: (code, options) => vm.runInContext(code, context, options),
            Script: class Script extends vm.Script {
                runInThisContext(options) { return this.runInContext(context, options); }
            }
        });
    }
    const globals = ['fetch', 'Headers', 'Request', 'Response', 'FormData', 'Blob', 'File', 'WebSocket', 'MessageEvent', 'CloseEvent',
        'ReadableStream', 'WritableStream', 'TransformStream', 'ReadableStreamDefaultReader', 'ByteLengthQueuingStrategy',
        'CountQueuingStrategy', 'TextEncoderStream', 'TextDecoderStream', 'CompressionStream', 'DecompressionStream',
        'Event', 'EventTarget', 'CustomEvent', 'MessageChannel', 'MessagePort', 'DOMException',
        'structuredClone', 'queueMicrotask', 'performance', 'crypto', 'atob', 'btoa', 'navigator', 'Navigator',
        'BroadcastChannel', 'Crypto', 'CryptoKey', 'SubtleCrypto', 'Performance', 'PerformanceEntry', 'PerformanceMark',
        'PerformanceMeasure', 'PerformanceObserver', 'PerformanceObserverEntryList', 'PerformanceResourceTiming',
        'ReadableByteStreamController', 'ReadableStreamBYOBReader', 'ReadableStreamBYOBRequest', 'ReadableStreamDefaultController',
        'TransformStreamDefaultController', 'WritableStreamDefaultController', 'WritableStreamDefaultWriter'];
    const visible = new Set(['fetch', 'structuredClone', 'queueMicrotask', 'performance', 'crypto', 'navigator', 'atob', 'btoa']);
    function provide(key, load) {
        if (key in context) return;
        const enumerable = visible.has(key);
        Object.defineProperty(context, key, {
            configurable: true, enumerable,
            get: load,
            set(value) {
                Object.defineProperty(context, key, { value, writable: true, configurable: true, enumerable });
            }
        });
    }
    for (const key of globals.filter(key => key in globalThis)) provide(key, () => globalThis[key]);
    for (const key of ['ArrayBuffer', 'SharedArrayBuffer', 'DataView', 'Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array',
        'Uint16Array', 'Int32Array', 'Uint32Array', 'Float32Array', 'Float64Array', 'BigInt64Array', 'BigUint64Array', 'WebAssembly']) {
        Object.defineProperty(context, key, { value: globalThis[key], writable: true, configurable: true });
    }
    Object.assign(context, {
        process: system, Buffer, URL, URLSearchParams, AbortController, AbortSignal, TextEncoder, TextDecoder,
        require(id) {
            const key = id.replace(/^node:/, '');
            if (native.has(key)) return require('node:' + key);
            if (key === 'fs/promises') return files.promises;
            if (local.has(key)) {
                if (!local.get(key)) local.set(key, created[key]?.() ?? deniedBuiltin(key, context));
                return local.get(key);
            }
            return builtin(id);
        }
    });
    const names = [...native, ...local.keys()];
    for (const name of names) {
        if (/^[a-z]\w*$/.test(name) && name !== 'module') provide(name, () => context.require(name));
    }
    const foreign = [];
    function place(key) {
        const found = /^\/(\d+)(.*)$/s.exec(key);
        return found ? path.join(foreign[found[1]], found[2]) : path.join(root, key);
    }
    const host = {
        filename: key => place(key).replace(/[\\/]$/, ''),
        exists: key => fs.existsSync(place(key)),
        outside: (dir, id) => host.local(path.resolve(place(dir), id)),
        read(key) {
            try {
                return files.readFileSync(place(key), 'utf8');
            } catch (error) {
                if (['ENOENT', 'ENOTDIR', 'EISDIR'].includes(error.code) || place(key) === foreign[key.slice(1)]) return null;
                throw error;
            }
        },
        real(key) {
            if (key.startsWith('/')) return key;
            try {
                return host.local(fs.realpathSync(place(key))) || key;
            } catch {
                return key;
            }
        },
        local(id) {
            if (id.startsWith('file:')) id = fileURLToPath(id);
            if (!path.isAbsolute(id)) return;
            id = stripPrefix(id);
            const relative = path.relative(root, id);
            if (!path.isAbsolute(relative) && relative.split(path.sep)[0] !== '..') return relative.split(path.sep).join('/');
            const other = locate(path.resolve(id));
            let index = foreign.indexOf(other.place);
            if (index < 0) index = foreign.push(other.place) - 1;
            return ['/' + index, ...other.relative.split(path.sep)].filter(Boolean).join('/');
        },
        isModule(source) {
            if (!/\b(?:import|export|await)\b/.test(source)) return false;
            try {
                vm.compileFunction(source);
                return false;
            } catch (error) {
                return /import statement outside|token 'export'|import\.meta|await is only valid|'import' and 'export'/.test(error.message);
            }
        },
        addon(module) {
            if (!permissions.child_process) {
                throw Object.assign(Error('Native add-on ' + path.relative(root, module.filename) +
                    ' requires "add_unsafe_child_process_permission ' + context.GetCurrentResourceName() + '" in server.cfg'), { code: 'ERR_DLOPEN_DISABLED' });
            }
            process.dlopen(module, module.filename);
        }
    };
    function installLoader(loader) {
        const isBuiltin = id => names.includes(String(id).replace(/^node:/, ''));
        Object.assign(local.get('module'), {
            builtinModules: [...names], isBuiltin,
            createRequire(file) {
                const key = host.local(file instanceof URL ? file.href : String(file));
                if (key === undefined) throw TypeError('createRequire needs a path inside the resource');
                return loader.createRequire(/[\\/]$/.test(file) ? key + '/' : key);
            }
        });
    }
    return { names, host, installLoader };
}

function resourceFilesystem(resourceRoot, context, folders) {
    const path = require('node:path');
    const { isUtf8 } = require('node:buffer');
    const { fileURLToPath } = require('node:url');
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
    const folderKey = process.platform === 'win32' ? folder => folder.toLowerCase() : folder => folder;
    const places = new Map();
    function addPlace([folder, display]) {
        const place = path.resolve(stripPrefix(folder));
        for (const name of [place, path.resolve(stripPrefix(display))]) {
            if (!places.has(folderKey(name))) places.set(folderKey(name), place);
        }
    }
    addPlace([resourceRoot, displayPath]);
    function find(target) {
        for (let folder = target; ; folder = path.dirname(folder)) {
            const place = places.get(folderKey(folder));
            if (place) return { place, relative: path.relative(folder, target) };
            if (path.dirname(folder) === folder) return;
        }
    }
    function locate(target) {
        const own = find(target);
        if (own) return own;
        folders.splice(0).forEach(addPlace);
        return find(target) ?? denied();
    }
    function denied(flag = '--allow-fs-read') {
        throw Object.assign(Error(`Access to this API has been restricted. Use ${flag} to manage permissions.`), { code: 'ERR_ACCESS_DENIED' });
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
        const { place, relative } = locate(path.resolve(file));
        if (!relative) return allowRoot ? place : denied();
        let current = place;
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
    const files = { constants: fs.constants, Dirent: fs.Dirent, Stats: fs.Stats };
    let promises;
    Object.defineProperty(files, 'promises', {
        configurable: true, enumerable: true,
        get: () => promises ??= createPromises(),
        set(value) { promises = value; }
    });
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
    const queries = new Set(['access', 'exists', 'lstat', 'stat', 'statfs', 'realpath', 'readdir', 'opendir', 'watch', 'readlink']);
    const operations = [...queries, 'chmod', 'lchown', 'chown', 'lutimes', 'mkdtemp', 'mkdir', 'rmdir', 'rm', 'unlink', 'readFile', 'writeFile',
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
    }
    for (const key of ['ReadStream', 'WriteStream']) {
        lazily(files, key, () => {
            const stream = function (...args) {
                if (!(this instanceof stream)) return new stream(...args);
                invoke((...checkedArgs) => fs[key].apply(this, checkedArgs), 'create' + key, args);
            };
            stream.prototype = fs[key].prototype;
            return stream;
        });
    }
    function denyRemaining(target, original) {
        for (const key of Object.keys(original)) {
            if (Object.hasOwn(target, key)) continue;
            if (Object.getOwnPropertyDescriptor(original, key).get || typeof original[key] === 'function') target[key] = function () { denied(); };
        }
    }
    denyRemaining(files, fs);
    files.realpathSync.native = file => fs.realpathSync.native(checked(file, true));
    files.realpath.native = callbackOperation((file, ...args) => fs.realpath.native(checked(file, true), ...args));
    function createPromises() {
        const original = fs.promises;
        const created = {};
        for (const operation of operations) {
            if (typeof original[operation] === 'function') {
                created[operation] = async (...args) => invoke(original[operation], operation, args);
            }
        }
        denyRemaining(created, original);
        created.watch = (...args) => invoke(original.watch, 'watch', args);
        created.constants = fs.constants;
        created.open = async (file, ...args) => original.open(checked(file, false), ...args);
        return created;
    }
    return { files, locate };
}
