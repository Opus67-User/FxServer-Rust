'use strict';

const vm = require('node:vm');
const fs = require('node:fs');
const path = require('node:path').win32;
const buffer = Buffer.alloc(65536);
function read() {
    const chunks = [];
    let length;
    do {
        length = fs.readSync(0, buffer);
        if (!length) return null;
        chunks.push(Buffer.from(buffer.subarray(0, length)));
    } while (buffer[length - 1] !== 10);
    return Buffer.concat(chunks).toString();
}
function write(line) {
    const data = Buffer.from('\x01' + line + '\n');
    for (let offset = 0; offset < data.length;) offset += fs.writeSync(1, data, offset);
}
let nested;
function bridge(input, logs) {
    if (typeof input !== 'string' || Buffer.byteLength(input) > 512 * 1024 * 1024) return null;
    try {
        const [operation, method, ...args] = JSON.parse(input);
        if (operation === 'ip') return JSON.stringify(require('node:net').isIP(method));
        if (operation === 'now') return JSON.stringify(performance.now());
        if (operation === 'path') {
            if (!['basename', 'dirname', 'extname', 'join', 'normalize', 'isAbsolute', 'parse'].includes(method)) return null;
            return JSON.stringify(path[method](...args));
        }
        write(logs ? JSON.stringify(['logged', input, JSON.parse(logs)]) : input);
        let reply = read();
        while (reply?.startsWith('@')) {
            write(nested(reply.slice(1)));
            reply = read();
        }
        return reply;
    } catch {
        return null;
    }
}
function loadNativeFunctions(keepPermission) {
    const library = process.env.FXSERVER_NODE_FUNCTIONS;
    if (!library) return undefined;
    delete process.env.FXSERVER_NODE_FUNCTIONS;
    const module = { exports: {} };
    try {
        process.dlopen(module, library);
    } finally {
        if (!keepPermission) process.permission.drop('addon');
    }
    return typeof module.exports === 'function' ? module.exports : undefined;
}
async function main() {
    Object.defineProperty(process, 'stdout', { configurable: true, get: () => process.stderr });
    if (process.argv[1] && process.versions.node.split('.')[0] !== process.argv[1]) {
        throw Error('Configured Node executable does not match node_version ' + process.argv[1]);
    }
    const [name, scripts, sources, connection, discover, bundledPool, resourceRoot, permissions] = JSON.parse(read());
    const makeNative = loadNativeFunctions(permissions?.child_process);
    const library = typeof initLibrary === "function";
    const core = typeof initOx === "function";
    const phone = typeof initPhone === "function";
    const standard = typeof installBuiltins === "function";
    const context = vm.createContext({ resourceName: name }, {
        codeGeneration: { strings: standard, wasm: standard },
        microtaskMode: core || library || standard ? undefined : 'afterEvaluate'
    });
    function run(source, filename = 'resource-host') {
        return vm.runInContext(source, context, { filename });
    }
    if (standard) Object.defineProperty(context, 'gc', { value: undefined, writable: true, configurable: true });
    else run([createDns, createAssert, createEvents, createStreams].map(fn => fn.toString()).join('\n'));
    context.bridge = bridge;
    context.pump = () => core || phone || (standard && process.getActiveResourcesInfo().length > 0);
    context.collect = standard ? () => globalThis.gc() : () => {};
    context.managed = core;
    context.makeNative = makeNative;
    context.takeSnapshot = () => {
        if (standard) require('node:v8').writeHeapSnapshot(path.join(resourceRoot, 'snap.heapsnapshot'));
    };
    context.bundledPool = standard && bundledPool;
    const host = run(`
        ((invoke) => {
            delete globalThis.bridge;
            const keepAlive = pump;
            delete globalThis.pump;
            const collect = globalThis.collect;
            delete globalThis.collect;
            const makeNative = globalThis.makeNative;
            delete globalThis.makeNative;
            const takeSnapshot = globalThis.takeSnapshot;
            delete globalThis.takeSnapshot;
            const commands = [];
            const localOnly = managed;
            delete globalThis.managed;
            let useLocalPool = globalThis.bundledPool;
            delete globalThis.bundledPool;
            const registeredExports = new Map();
            const network = [];
            let response = {};
            let nextTicket = 0;
            let pending = 0;
            const completed = [];
            function reason(error) {
                try { return String(error); }
                catch { return 'Node export failed'; }
            }
            function guard(place, run) {
                try { return run(); }
                catch (error) {
                    let text;
                    try { text = error?.stack || String(error); }
                    catch { text = 'unknown error'; }
                    log('error', ['SCRIPT ERROR in ' + place + ': ' + text]);
                }
            }
            function complete(ticket, result) {
                try {
                    const encoded = stringify({ticket, ...result});
                    if (encoded.length <= maxBytes) {
                        completed.push({ ticket, ...result });
                        return;
                    }
                } catch {}
                completed.push({ticket, error: 'Invalid or oversized Node promise result'});
            }
            function register(key, handler) {
                if ((active && localOnly) || typeof key !== 'string' || typeof handler !== 'function')
                    throw Error('Invalid export');
                const added = !registeredExports.has(key);
                registeredExports.set(key, handler);
                if (active && added) call('addExport', key);
            }
            const parse = JSON.parse, stringify = JSON.stringify;
            function call(...args) {
                const input = stringify(args);
                const forward = messages.length && input.length <= 65536 && !['now', 'path', 'pack', 'unpack'].includes(args[0]);
                const result = invoke(input, forward ? stringify(messages.splice(0)) : undefined);
                if (typeof result !== 'string') throw Error('Node bridge failure');
                if (result.startsWith('!')) throw Error(result.slice(1).trimEnd());
                return parse(result);
            }
            const path = { sep: String.fromCharCode(92), delimiter: ':' };
            for (const key of ['basename', 'dirname', 'extname', 'join', 'normalize', 'isAbsolute', 'parse']) {
                path[key] = (...args) => call('path', key, ...args);
            }
            const resourceFiles = {
                readdirSync(input, options) {
                    const base = path.normalize(GetResourcePath(name));
                    const dir = path.normalize(input);
                    const rel = dir === base ? '' : dir.startsWith(base + path.sep) ? dir.slice(base.length + 1) : dir;
                    if (path.isAbsolute(rel)) throw Error('Directory outside resource');
                    const rows = call('readdir', rel.split(path.sep).join('/').replace(/[/]$/, ''));
                    return rows.map(([name, file]) => options?.withFileTypes
                        ? { name, isFile: () => file, isDirectory: () => !file, isSymbolicLink: () => false }
                        : name);
                }
            };
            const dns = typeof createDns === 'function' && createDns(address => call('ip', address));
            const assert = typeof createAssert === 'function' && createAssert();
            const events = typeof createEvents === 'function' && createEvents();
            let streams;
            let httpHandler;
            let active = false;
            const name = resourceName;
            const listeners = new Map();
            const timers = new Map();
            const immediate = new Set();
            let nextSleeping = Infinity;
            let nextTimer = Infinity;
            function indexTimer(key, timer) {
                timers.set(key, timer);
                if (timer.interval === 0) immediate.add(key);
                else nextSleeping = Math.min(nextSleeping, timer.due);
                if (nextTimer !== undefined) nextTimer = Math.min(nextTimer, timer.due);
            }
            function timerDelay() {
                if (keepAlive() || httpHandler) return true;
                if (completed.length) return 0;
                if (nextTimer === undefined) {
                    nextSleeping = nextTimer = Infinity;
                    for (const timer of timers.values()) {
                        nextTimer = Math.min(nextTimer, timer.due);
                        if (timer.interval) nextSleeping = Math.min(nextSleeping, timer.due);
                    }
                }
                if (nextTimer === Infinity) return false;
                return Math.min(2147483647, Math.max(0, Math.ceil(nextTimer - Date.now())));
            }
            function removeTimer(key) {
                const timer = timers.get(key);
                if (timer && (timer.due === nextTimer || timer.due === nextSleeping)) nextTimer = undefined;
                immediate.delete(key);
                timers.delete(key);
            }
            const messages = [];
            let state = 'starting';
            let id = 0;
            const remote = new Set();
            function listen(event, handler, net, raw = false) {
                if (typeof event !== 'string' || typeof handler !== 'function') throw Error('Invalid event registration');
                const first = !listeners.has(event);
                if (!localOnly && (first || raw || (net && !remote.has(event)))) {
                    call('listen', event, net, first, raw);
                }
                if (net) remote.add(event);
                if (first) listeners.set(event, []);
            }
            function subscribe(event, handler, net) {
                listen(event, handler, net);
                listeners.get(event).push(handler);
            }
            const RawEmitter = events || (${createEvents})();
            const rawEmitter = new class extends RawEmitter {
                #max = 10;
                #warned = new Set();
                setMaxListeners(limit) {
                    if (!Number.isInteger(limit) || limit < 0) throw new RangeError('Invalid listener limit');
                    this.#max = limit;
                    return this;
                }
                getMaxListeners() { return this.#max; }
                removeListener(event, handler) {
                    super.removeListener(event, handler);
                    if (!this.listenerCount(event)) {
                        this.#warned.delete(event);
                        releaseListener(event, true);
                    }
                    return this;
                }
                removeAllListeners(...args) {
                    const names = args.length ? [args[0]] : this.eventNames();
                    super.removeAllListeners(...args);
                    for (const event of names) {
                        this.#warned.delete(event);
                        releaseListener(event, true);
                    }
                    return this;
                }
                on(event, handler) {
                    listen(event, handler, false, !this.listenerCount(event));
                    super.on(event, handler);
                    if (this.#max && this.listenerCount(event) > this.#max && !this.#warned.has(event)) {
                        this.#warned.add(event);
                        log('warn', ['MaxListenersExceededWarning', event]);
                    }
                    return this;
                }
            };
            const addRawEventListener = rawEmitter.on.bind(rawEmitter);
            function on(event, handler, netSafe = false) {
                subscribe(event, handler, netSafe);
            }
            function registerNetwork(event) {
                if (typeof event !== 'string') throw Error('Invalid event name');
                if (remote.has(event)) return;
                if (!localOnly) call('listen', event, true, false);
                remote.add(event);
            }
            function releaseListener(event, removedRaw = false) {
                if (rawEmitter.listenerCount(event) || !listeners.has(event)) return;
                if (listeners.get(event).length) {
                    if (removedRaw && !localOnly) call('unlistenRaw', event);
                    return;
                }
                if (!localOnly) call('unlisten', event);
                listeners.delete(event);
            }
            function removeEventListener(event, handler) {
                const list = listeners.get(event);
                const index = list?.indexOf(handler);
                if (index >= 0) {
                    list.splice(index, 1);
                    releaseListener(event);
                }
            }
            function deliver(event, source, args, payload, wire) {
                globalThis.source = source;
                try {
                    if (rawEmitter.listenerCount(event)) {
                        try {
                            rawEmitter.emit(event, wire ?? payload ?? pack(args), source);
                        } catch (error) {
                            log('error', ['Unhandled error during running raw event listeners', reason(error)]);
                        }
                    }
                    if (payload && listeners.get(event)?.length) args = unpack(payload);
                    for (const handler of [...(listeners.get(event) || [])]) {
                        try {
                            const result = handler.apply(null, args);
                            if (result?.then) Promise.resolve(result).catch(error => log('error', ['Event failed', event, reason(error)]));
                        } catch (error) {
                            log('error', ['Event failed', event, reason(error)]);
                        }
                    }
                } finally {
                    globalThis.source = null;
                }
            }
            const maxCallbacks = 16384;
            const maxBytes = 64 * 1024 * 1024;
            const callbacks = new Map();
            const released = [];
            const leases = new FinalizationRegistry(id => released.push(id));
            let received = 0;
            let nextCallback = 0;
            const isRaw = JSON.isRawJSON ?? (() => false);
            const isDate = value => Object.prototype.toString.call(value) === '[object Date]';
            function scalar(value) {
                if (value === undefined) return null;
                if (Number.isInteger(value) && (value > 0xffffffff || value < -0x80000000)) {
                    return Math.abs(value) < 1e21 && JSON.rawJSON ? JSON.rawJSON(value + 'e0') : value;
                }
                return isDate(value) ? {} : value;
            }
            function project(value, leaf, path = []) {
                if (isRaw(value)) return value;
                if (path.length > 64) throw Error('Node value nesting limit exceeded');
                if (Array.isArray(value)) {
                    return value.map((child, i) => project(child, leaf, [...path, i + 1]));
                }
                if (value && typeof value === 'object' &&
                    (Object.getPrototypeOf(value) === Object.prototype || Object.getPrototypeOf(value) === null)) {
                    return Object.fromEntries(Object.entries(value).map(([key, child]) =>
                        [key, project(child, leaf, [...path, key])]));
                }
                return leaf(scalar(value), path);
            }
            function restore(values, path, convert) {
                let parent = values;
                for (let i = 0; i < path.length; i++) {
                    const key = Array.isArray(parent) ? path[i] - 1 : path[i];
                    if (!Object.hasOwn(parent, key)) throw Error('Missing Node value');
                    if (i + 1 === path.length) parent[key] = convert(parent[key]);
                    else parent = parent[key];
                }
            }
            function outgoing(values) {
                const packet = { callbacks: [], count: values.length };
                packet.values = project(values, (value, path) => {
                    if (value instanceof ArrayBuffer) packet.binary = true;
                    if (typeof value !== 'function') return value;
                    if (packet.callbacks.length >= 512) throw Error('Node callback limit exceeded');
                    callbacks.set(++nextCallback, value);
                    if (callbacks.size > maxCallbacks) callbacks.delete(callbacks.keys().next().value);
                    packet.callbacks.push([path, nextCallback]);
                    return null;
                });
                return packet;
            }
            function incoming(values, refs) {
                const invoke = id => {
                    const callback = (...args) => resultValue(call('callback', id, outgoing(args)));
                    leases.register(callback, id);
                    if (++received % 8192 === 0) collect();
                    return callback;
                };
                for (const [index, ref] of refs || []) {
                    if (typeof ref === 'number') restore(values, index, () => invoke(ref));
                    else values[index - 1] = Object.fromEntries(Object.entries(ref).map(([name, id]) => [name, invoke(id)]));
                }
                if (released.length >= 128) call('release', released.splice(0, 4096));
                return values;
            }
            function returned(value) {
                const packet = outgoing([value]);
                return packet.callbacks.length ? { packet } : { value: packet.values[0] };
            }
            function resultValue(reply) {
                if (reply.error) throw Error(reply.error);
                return incoming(reply.values, reply.refs)[0];
            }
            function emit(event, ...args) {
                if (localOnly && !active) return deliver(event, '', args);
                const packet = outgoing(args);
                if (!packet.callbacks.length && (packet.binary || rawEmitter.listenerCount(event))) {
                    const hex = packHex(packet.values);
                    call('emitPacked', event, hex);
                    if (localOnly) deliver(event, '', args, fromHex(hex));
                } else {
                    call('emit', event, packet);
                    if (localOnly) deliver(event, '', args);
                }
            }
            const waitingExports = new Map();
            const resourceExports = new Proxy(register, {
                get(target, resource) {
                    if (typeof resource !== 'string' || Object.hasOwn(target, resource)) return Reflect.get(target, resource);
                    return new Proxy({}, {
                        get: (_, key) => (...args) => {
                            if (resource === name && registeredExports.has(key)) return registeredExports.get(key)(...args);
                            const reply = call('export', resource, key, outgoing(args));
                            if (!reply.ticket) return resultValue(reply);
                            const result = new Promise((resolve, reject) => waitingExports.set(reply.ticket, {resolve, reject}));
                            result.catch(() => {});
                            return result;
                        }
                    });
                }
            });
            const markers = new WeakMap();
            let customTick;
            const Citizen = {};
            function native(label, run) {
                if (!makeNative) return run;
                const made = makeNative(label, run);
                Object.setPrototypeOf(made, Function.prototype);
                Object.setPrototypeOf(made.prototype, Object.prototype);
                return made;
            }
            function invokeNative(hash, values) {
                const packet = { values, count: values.length, markers: [] };
                for (let i = 0; i < values.length; i++) {
                    const marker = markers.get(values[i]);
                    if (marker) {
                        packet.markers.push([i + 1, ...marker]);
                        values[i] = null;
                    }
                }
                return call('invoke', hash.toString(16), packet);
            }
            function parseHash(value) {
                if (typeof value === 'number' || typeof value === 'bigint') return BigInt.asUintN(64, BigInt(Math.trunc(Number(value)) || 0));
                const digits = /^\\s*(?:0x)?([0-9a-f]{0,16})/i.exec(String(value))[1];
                return BigInt('0x' + (digits || '0'));
            }
            const nothing = () => {};
            const functions = {
                trace: (...args) => log('info', args),
                setTickFunction(fn) {
                    cancel(customTick);
                    customTick = schedule(() => fn(Citizen.getTickCount()), 0, true, [], true);
                },
                setEventFunction: nothing,
                setStackTraceFunction: nothing,
                setUnhandledPromiseRejectionFunction: nothing,
                getTickCount: () => Math.floor(call('now')),
                getResourcePath: () => GetResourcePath(name),
                getResourceTempPath: () => path.normalize(GetResourcePath(name)) + path.sep + '.tmp',
                setCallRefFunction: nothing,
                setDeleteRefFunction: nothing,
                setDuplicateRefFunction: nothing,
                canonicalizeRef: ref => [name, GetInstanceId(), Number(ref) | 0].join(':'),
                makeFunctionReference: ref => native('', args => fromHex(call('callRef', String(ref), toHex(args)))),
                invokeNative(...args) {
                    if (!args.length) throw Error('wrong argument count (needs at least a hash string)');
                    return invokeNative(parseHash(args[0]), args.slice(1));
                },
                invokeNativeByHash(...args) {
                    if (!args.length) throw Error('wrong argument count (needs at least two hash integers)');
                    const [high, low] = args;
                    return invokeNative((BigInt(high >>> 0) << 32n) | BigInt(low >>> 0), args.slice(2));
                },
                snap() { takeSnapshot(); },
                startProfiling: nothing,
                stopProfiling: nothing,
                submitBoundaryStart: nothing,
                submitBoundaryEnd: nothing
            };
            for (const method of [
                'pointerValueIntInitialized', 'pointerValueFloatInitialized', 'pointerValueInt', 'pointerValueFloat',
                'pointerValueVector', 'returnResultAnyway', 'resultAsInteger', 'resultAsLong', 'resultAsFloat',
                'resultAsString', 'resultAsVector', 'resultAsObject2'
            ]) {
                functions[method] = value => {
                    const marker = Object.freeze(Object.create(null));
                    markers.set(marker, [method[0].toUpperCase() + method.slice(1), value]);
                    return marker;
                };
            }
            for (const label of Object.keys(functions)) Citizen[label] = native(label, functions[label]);
            Citizen.makeRefFunction = (refFunction) => {
                const callable = typeof refFunction === 'function' ? refFunction : (...args) => refFunction(...args);
                return call('makeRef', outgoing([callable]));
            };
            Citizen.getRefFunction = (refFunction) => {
                if (typeof refFunction !== "function") {
                    return null;
                }
                return Citizen.makeRefFunction(refFunction);
            };
            globalThis.Citizen = Citizen;
            for (const native of call('names')) {
                globalThis[native] = (...args) => call('native', native, ...args);
            }
            for (const native of ['AddConvarChangeListener', 'RegisterConsoleListener', 'RegisterResourceBuildTaskFactory']) {
                if (typeof globalThis[native] === 'function')
                    globalThis[native] = (...args) => call('register', native, outgoing(args));
            }
            const str = value => value == null || value === false || value === 0 ? null : String(value);
            function connectLocalPool(url) {
                if (!url?.startsWith('mysql://127.0.0.1/') || typeof globalThis.require_promise !== 'function'
                    || resourceState('oxmysql') !== 'started') return;
                useLocalPool = false;
                const driver = globalThis.require_promise();
                if (typeof driver?.createPool !== 'function') return;
                const createPool = driver.createPool;
                const schema = url.slice('mysql://127.0.0.1/'.length);
                driver.createPool = function(options) {
                    if (options !== url && (options?.host !== '127.0.0.1' || options.database !== schema
                        || (options.port != null && !Number.isNaN(options.port))
                        || options.user != null || options.password != null || options.socketPath || options.stream))
                        return createPool.apply(this, arguments);
                    let closed = false;
                    const request = method => async (sql, values = []) => {
                        if (closed) throw Error('Pool is closed.');
                        const rows = await resourceExports.oxmysql[method](sql, values);
                        return [rows, []];
                    };
                    return {
                        query: request('query_async'),
                        execute: request('rawExecute_async'),
                        async end() { closed = true; }
                    };
                };
            }
            globalThis.GetConvar = (key, fallback) => {
                const value = call('native', 'GetConvar', str(key), str(fallback));
                if (useLocalPool && key === 'mysql_connection_string') connectLocalPool(value);
                return value;
            };
            const resourceState = GetResourceState;
            const stateHandlers = new Map();
            const cookies = new Map();
            let nextStateHandler = 0;
            function toHex(bytes) {
                if (!(bytes instanceof Uint8Array) || bytes.length > maxBytes) throw Error('Invalid byte array');
                return Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('');
            }
            function fromHex(hex) {
                const bytes = new Uint8Array(hex.length / 2);
                for (let i = 0; i < bytes.length; i++) bytes[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
                return bytes;
            }
            function unpack(bytes) {
                if (bytes instanceof Uint8Array && bytes.length <= maxBytes) {
                    const size = bytes[0] === 0xc4 ? 1 : bytes[0] === 0xc5 ? 2 : bytes[0] === 0xc6 ? 4 : 0;
                    if (size && bytes.length > size) {
                        let length = 0;
                        for (let i = 1; i <= size; i++) length = length * 256 + bytes[i];
                        if (length === bytes.length - size - 1) return Uint8Array.from(bytes.subarray(size + 1)).buffer;
                    }
                }
                const [value, paths] = call('unpack', toHex(bytes));
                for (const path of paths) {
                    restore(value, path, hex => fromHex(hex).buffer);
                }
                return value;
            }
            function pack(value) {
                if (value instanceof ArrayBuffer) {
                    const n = value.byteLength;
                    const header = n < 256 ? [0xc4, n] : n < 65536 ? [0xc5, n >>> 8, n & 255] : [0xc6, n >>> 24, n >>> 16 & 255, n >>> 8 & 255, n & 255];
                    if (n + header.length > maxBytes) throw Error('Invalid or oversized MessagePack value');
                    const bytes = new Uint8Array(n + header.length);
                    bytes.set(header);
                    bytes.set(new Uint8Array(value), header.length);
                    return bytes;
                }
                return fromHex(packHex(value));
            }
            function packHex(value) {
                const paths = [];
                const data = project(value, (child, path) => {
                    if (!(child instanceof ArrayBuffer)) return child;
                    if (paths.length >= 512) throw Error('Node binary value limit exceeded');
                    paths.push(path);
                    return toHex(new Uint8Array(child));
                });
                return call('pack', data, paths);
            }
            function setState(bag, key, value, replicate) {
                const bytes = pack(value);
                call('bag', bag, key, toHex(bytes), bytes.length, !!replicate);
            }
            function newStateBag(bag) {
                return new Proxy({}, {
                    get: (_, key) => key === 'set'
                        ? (field, value, replicate) => setState(bag, field, value, replicate)
                        : GetStateBagValue(bag, key),
                    set: (_, key, value) => { setState(bag, key, value, true); return true; }
                });
            }
            function schedule(fn, delay, repeat, args, tick = false) {
                if (typeof fn !== 'function') throw TypeError('Expected a timer callback');
                const interval = Math.max(0, Number(delay) || 0);
                const key = ++id;
                const timer = {fn, interval, repeat, args, ticker: tick, due: Date.now() + interval};
                indexTimer(key, timer);
                if (tick) return key;
                let referenced = true, closed = false;
                const handle = {
                    ref() { referenced = true; return handle; },
                    unref() { referenced = false; return handle; },
                    hasRef() { return referenced; },
                    refresh() {
                        if (!closed) {
                            if (timer.due === nextTimer || timer.due === nextSleeping) nextTimer = undefined;
                            timer.due = Date.now() + interval;
                            indexTimer(key, timer);
                        }
                        return handle;
                    },
                    close() { closed = true; removeTimer(key); return handle; },
                    [Symbol.toPrimitive]() { return key; }
                };
                timer.handle = handle;
                return handle;
            }
            function log(level, args) {
                messages.push([level, '[' + name + '] ' + args.join(' ')]);
            }
            function cancel(key) {
                const handle = timers.get(Number(key))?.handle;
                if (handle) handle.close();
                else removeTimer(Number(key));
            }
            const plain = args => project(args, value => value);
            function emitNet(...args) { call('client', ...plain(args)); }
            function onNet(event, fn) {
                if (!localOnly) return subscribe(event, fn, true);
                if (active || typeof event !== 'string' || typeof fn !== 'function' || network.length >= 256)
                    throw Error('Invalid startup network event');
                network.push([event, fn]);
            }
            let frames = [];
            Object.assign(globalThis, {
                _ch: value => typeof value === 'string' ? GetHashKey(value) : value,
                _fv: value => value === 0 ? value : value + 0.0000001,
                _mfr: Citizen.getRefFunction,
                _obj(value) { const bytes = pack(value); return [bytes, bytes.length]; },
                _ts: value => ArrayBuffer.isView(value) || value instanceof ArrayBuffer ? value : str(value),
                printError: (where, error) => log('info', ['SCRIPT ERROR in ' + where + ': ' + (error?.stack || error)]),
                runWithBoundaryStart: (fn, ...args) => fn(...args),
                requestAnimationFrame(fn) {
                    if (frames.push(fn) > 1) return;
                    schedule(() => {
                        const current = frames.reverse();
                        frames = [];
                        for (const frame of current) guard('animation frame', frame);
                    }, 0, false, []);
                },
                module: class Module {
                    constructor(id, parent) { this.id = id; this.parent = parent; this.exports = {}; }
                    require(id) { return require(id); }
                },
                require(module) {
                    if (module === 'stream' || module === 'node:stream') return streams ??= createStreams(events);
                    if (module === 'stream/promises' || module === 'node:stream/promises') return (streams ??= createStreams(events)).promises;
                    if (module === 'events' || module === 'node:events') return events;
                    if (module === 'dns' || module === 'node:dns') return dns;
                    if (module === 'dns/promises' || module === 'node:dns/promises') return dns.promises;
                    if (module === 'assert' || module === 'node:assert') return assert;
                    if (module === 'assert/strict' || module === 'node:assert/strict') return assert.strict;
                    if (module === 'fs' || module === 'node:fs') return resourceFiles;
                    if (module === 'path' || module === 'node:path') return path;
                    throw Error('Unsupported Node module: ' + module);
                },
                RegisterCommand(command, handler, restricted = false) {
                    if ((active && localOnly) || typeof command !== 'string' || typeof handler !== 'function')
                        throw Error('Invalid command registration');
                    commands.push([command, !!restricted, handler]);
                    if (active) call('addCommand', command, commands.length, !!restricted);
                },
                global: globalThis,
                SetHttpHandler(fn) {
                    if (fn != null && typeof fn !== 'function') throw TypeError('Expected an HTTP handler');
                    call('http', !!fn);
                    httpHandler = fn;
                },
                exports: resourceExports,
                getPlayers: () => Array.from({length: GetNumPlayerIndices()}, (_, i) => GetPlayerFromIndex(i)),
                getPlayerTokens: player => Array.from({length: GetNumPlayerTokens(player)}, (_, i) => GetPlayerToken(player, i)),
                getPlayerIdentifiers: player => Array.from({length: GetNumPlayerIdentifiers(player)}, (_, i) => GetPlayerIdentifier(player, i)),
                MumbleIsPlayerMuted: id => call('muted', id),
                MumbleSetPlayerMuted: (id, value) => call('mute', id, value),
                msgpack_pack: pack,
                msgpack_unpack: unpack,
                msgpack: { encode: pack, decode: unpack },
                SetStateBagValue: (bag, key, bytes, length, replicate) => call('bag', bag, key, toHex(bytes), length, replicate),
                NewStateBag: newStateBag,
                GlobalState: newStateBag('global'),
                Player: id => typeof id === 'number' || typeof id === 'string'
                    ? { get state() { return newStateBag('player:' + Number(id)); } } : id,
                Entity: id => typeof id !== 'number' ? id : ({ get state() {
                    EnsureEntityStateBag(id);
                    return newStateBag('entity:' + NetworkGetNetworkIdFromEntity(id));
                } }),
                AddStateBagChangeHandler(key, bag, handler) {
                    if (typeof handler !== 'function') throw Error('Invalid state bag handler');
                    const id = ++nextStateHandler;
                    const cookie = call('watch', key, bag, id);
                    stateHandlers.set(id, handler);
                    cookies.set(cookie, id);
                    return cookie;
                },
                RemoveStateBagChangeHandler(cookie) {
                    if (!cookies.has(cookie)) return;
                    call('unwatch', cookie);
                    stateHandlers.delete(cookies.get(cookie));
                    cookies.delete(cookie);
                },
                console: {
                    log: (...args) => log('info', args),
                    info: (...args) => log('info', args),
                    warn: (...args) => log('warn', args),
                    error: (...args) => log('error', args)
                },
                GetCurrentResourceName: () => name,
                GetResourceState: localOnly ? target => target === name ? state : 'missing' : resourceState,
                on, emit, addEventListener: on, removeEventListener, AddEventHandler: on, TriggerEvent: emit,
                addRawEventListener, addRawEventHandler: addRawEventListener,
                setMaxEventListeners() {},
                setMaxRawEventListeners: rawEmitter.setMaxListeners.bind(rawEmitter),
                RemoveEventHandler: removeEventListener, RegisterNetEvent: registerNetwork,
                RegisterServerEvent: registerNetwork, addNetEventListener: onNet, onNet,
                emitNet, TriggerClientEvent: emitNet,
                TriggerLatentClientEvent(...args) { call('latent', ...plain(args)); },
                IsPlayerAceAllowed: (...args) => call('ace', ...args),
                setImmediate: (fn, ...args) => schedule(fn, 0, false, args),
                clearImmediate: cancel,
                setTick: fn => schedule(fn, 0, true, [], true),
                setInterval: (fn, delay, ...args) => schedule(fn, delay, true, args),
                setTimeout: (fn, delay, ...args) => schedule(fn, delay, false, args),
                clearTick: cancel, clearTimeout: cancel, clearInterval: cancel
            });
            return {
                now: () => call('now'),
                start() {
                    if (!localOnly) return;
                    emit('onResourceStart', name);
                    state = 'started';
                    emit('onServerResourceStart', name);
                },
                dropped(id, reason) {
                    globalThis.source = id;
                    try { for (const fn of listeners.get('playerDropped') || []) fn.call(null, reason); }
                    finally { globalThis.source = null; }
                },
                stop() { active = false; if (localOnly) emit('onResourceStop', name); },
                ready() {
                    if (response.tick) {
                        pending -= completed.length;
                        response = completed.splice(0);
                    }
                    const registered = active ? response : {
                        core: localOnly,
                        commands: commands.map(([key, restricted]) => [key, restricted]),
                        exports: [...registeredExports.keys()],
                        events: network.map(([event]) => event)
                    };
                    response = {};
                    active = true;
                    return stringify(['ready', registered, timerDelay(), this.flush()]);
                },
                failed(error) {
                    if (response.tick) response = {};
                    return stringify(['ready', { failed: error }, timerDelay(), this.flush()]);
                },
                nested(input) {
                    const previous = response;
                    response = {};
                    try {
                        this.command(input);
                        return stringify(['ready', response, timerDelay(), this.flush()]);
                    } finally {
                        response = previous;
                    }
                },
                command(input) {
                    const [index, source, args, raw] = parse(input);
                    if (index?.http) {
                        const [req, res] = incoming(source, args);
                        const register = req.setDataHandler;
                        req.setDataHandler = (handler, mode) => register(encoded => {
                            const data = Buffer.from(encoded, 'base64');
                            handler(mode === 'binary' ? data : data.toString('utf8'));
                        });
                        const write = res.write;
                        res.write = data => write(typeof data === 'string' ? data : toHex(new Uint8Array(data)), typeof data !== 'string');
                        guard('HTTP handler', () => httpHandler(req, res));
                    } else if (index?.release) {
                        for (const id of index.release) callbacks.delete(id);
                    } else if (index?.returned) {
                        const pending = waitingExports.get(index.returned);
                        waitingExports.delete(index.returned);
                        if (index.ok) pending?.resolve(incoming(source, args)[0]);
                        else pending?.reject(index.error);
                    } else if (typeof index === 'object' && typeof index?.event === 'string') {
                        for (const path of index.binary || []) restore(args, path, hex => fromHex(hex).buffer);
                        deliver(index.event, source, incoming(args, raw), index.payload && fromHex(index.payload),
                            index.wire === undefined ? undefined : fromHex(index.wire));
                    } else if (typeof index === 'object' && index?.state) {
                        guard('state bag handler', () => stateHandlers.get(index.state)(...source));
                    } else if (index === 0) {
                        this.dropped(source, args);
                    } else if (typeof index === 'string' || index?.callback) {
                        try {
                            const handler = typeof index === 'string' ? registeredExports.get(index) : callbacks.get(index.callback);
                            if (!handler) throw Error('Expired Node callback');
                            const value = handler(...incoming(source, args));
                            if (typeof value?.then === 'function') {
                                const ticket = ++nextTicket;
                                pending++;
                                response = { ticket };
                                Promise.resolve(value).then(
                                    value => complete(ticket, returned(value)),
                                    error => complete(ticket, { error: reason(error) })
                                );
                            } else response = returned(value);
                        } catch (error) {
                            response = { error: reason(error) };
                        }
                    } else if (index < 0) {
                        globalThis.source = source;
                        try { guard('event', () => network[-index - 1][1].apply(null, args)); }
                        finally { globalThis.source = null; }
                    } else guard('command', () => commands[index - 1][2](source, args, raw));
                },
                flush() {
                    return messages.splice(0);
                },
                remainingLogs() { return stringify(this.flush()); },
                tick() {
                    response = { tick: true };
                    const now = Date.now();
                    if (nextTimer > now) return;
                    const due = [];
                    if (nextSleeping > now && nextTimer !== undefined) {
                        nextTimer = nextSleeping;
                        for (const key of immediate) {
                            const timer = timers.get(key);
                            if (timer.due <= now) due.push(key);
                            else nextTimer = Math.min(nextTimer, timer.due);
                        }
                    } else {
                        nextSleeping = nextTimer = Infinity;
                        for (const [key, timer] of timers) {
                            if (timer.due <= now) due.push(key);
                            else {
                                nextTimer = Math.min(nextTimer, timer.due);
                                if (timer.interval) nextSleeping = Math.min(nextSleeping, timer.due);
                            }
                        }
                    }
                    for (const key of due) {
                        const timer = timers.get(key);
                        if (!timer || timer.due > now) continue;
                        if (timer.repeat) {
                            timer.due = now + timer.interval;
                            if (timer.interval) nextSleeping = Math.min(nextSleeping, timer.due);
                            if (nextTimer !== undefined) nextTimer = Math.min(nextTimer, timer.due);
                        }
                        else removeTimer(key);
                        guard(timer.ticker ? 'ticker' : 'timer', () => timer.fn.apply(timer.handle, timer.args));
                    }
                }
            };
        })(bridge);
    `);
    function enter(method, argument) {
        if (standard) return host[method](argument);
        context.enterHost = () => host[method](argument);
        return run('(call => { delete globalThis.enterHost; return call(); })(enterHost)');
    }
    nested = input => enter('nested', input);
    const builtins = standard ? installBuiltins(context, resourceRoot, permissions) : undefined;
    const names = builtins?.names || [];
    if (standard) {
        const lazy = run(`((name, load) => Object.defineProperty(globalThis, name, {
            configurable: true,
            get() { delete globalThis[name]; load(); return globalThis[name]; },
            enumerable: true,
            set(value) { Object.defineProperty(globalThis, name, { configurable: true, enumerable: true, writable: true, value }); }
        }))`);
        lazy('EventEmitter2', () => run('(' + loadEventEmitter2 + ')()'));
        lazy('msgpack', () => run('(' + loadMsgpack + ')()'));
    }
    let runScript = (source, filename) => { run(source, filename); };
    async function settle(result, filename) {
        if (!standard) return result;
        const limit = performance.now() + 5000;
        let settled = false;
        result.finally(() => { settled = true; }).catch(() => {});
        while (!settled) {
            await new Promise(resolve => setImmediate(resolve));
            if (settled) break;
            if (performance.now() > limit) {
                result.catch(error => context.console.error('Script failed', filename, String(error)));
                return;
            }
            enter('tick');
            await new Promise(resolve => setTimeout(resolve, 1));
        }
        return result;
    }
    if (phone) initPhone(context);
    if (!library && (discover || Object.keys(sources).length)) {
        const createLoader = run('(' + commonJS.toString() + ')');
        const compile = (key, filename) => vm.compileFunction(
            sources[key].replace(/^#!.*/, ''), ['exports', 'require', 'module', '__filename', '__dirname'],
            { parsingContext: context, filename, importModuleDynamically: standard ? id => esModules.importFrom(id, key) : undefined });
        const loader = createLoader(key => {
            if (typeof key !== 'string') return false;
            if (Object.hasOwn(sources, key)) return sources[key];
            if (!discover) return null;
            const response = bridge(JSON.stringify(['module', key]));
            if (!response || response.startsWith('!')) return false;
            const source = JSON.parse(response);
            if (source !== null) sources[key] = source;
            return source;
        }, compile, key => esModules.evaluate(key), names, builtins?.host);
        const builtin = context.require;
        const esModules = createModules(context, sources, loader, builtin, builtins?.host);
        context.require = loader.require;
        builtins?.installLoader(loader);
        if (standard) runScript = (source, filename) => esModules.runScript(source, filename.replaceAll('\\', '/'));
    }
    if (standard) matchNodeGlobals(context, run);
    let failure, loadError;
    async function loadScript(index) {
        const [filename, source] = scripts[index];
        scripts[index] = undefined;
        try {
            await settle(Promise.resolve(runScript(source, filename)), filename);
            await new Promise(resolve => setImmediate(resolve));
        } catch (error) {
            const parsing = error?.unparsed;
            const text = parsing
                ? `Error parsing script @${name}/${filename.replaceAll('\\', '/')} in resource ${name}: ${parsing}`
                : `Error loading script ${filename.replaceAll('\\', '/')} in resource ${name}: ${error}\nstack:\n${error?.stack ?? error}`;
            loadError = text.slice(0, 65536);
        }
        if (!scripts.some(Boolean)) globalThis.gc();
    }
    try {
        const prepare = core && initOx(context, connection, bridge);
        if (library) await initLibrary(context, sources, run);
        else if (!standard) for (const [filename, source] of scripts) {
            try {
                await settle(Promise.resolve(runScript(source, filename)), filename);
            } catch (error) {
                if (core) throw error;
                failure = ['failed', filename, String(error).split(/[\r\n]/, 1)[0].slice(0, 1024)];
                return;
            }
        }
        if (!standard) scripts.length = 0;
        if (core) await prepare();
        await new Promise(resolve => setImmediate(resolve));
        enter('start');
        for (;;) {
            await new Promise(resolve => setImmediate(resolve));
            const ready = loadError === undefined ? enter('ready') : enter('failed', loadError);
            loadError = undefined;
            if (typeof ready !== 'string') throw Error('Invalid response');
            write(ready);
            const input = read();
            if (input === null) break;
            if (standard && input.startsWith('{')) {
                await loadScript(JSON.parse(input).load);
                continue;
            }
            if (input.trim() === 'null') enter('tick');
            else enter('command', input);
        }
        enter('stop');
    } finally {
        for (const [level, message] of JSON.parse(enter('remainingLogs'))) {
            if (level === 'error') console.error('[ERROR] %s', message);
            if (level === 'warn') console.error('[WARN] %s', message);
            if (level === 'info') console.error('%s', message);
        }
        if (failure) write(JSON.stringify(failure));
    }
}
if (typeof initOx !== 'function') {
    for (const event of ['unhandledRejection', 'uncaughtException'])
        process.on(event, error => console.error('SCRIPT ERROR in promise or callback:', error));
}
main().catch(error => {
    console.error(error);
    process.exit(1);
});

function createDns(ipVersion) {
    let order = 'verbatim';
    function setDefaultResultOrder(value) {
        if (!['ipv4first', 'ipv6first', 'verbatim'].includes(value))
            throw TypeError('Invalid DNS result order');
        order = value;
    }
    function lookup(hostname, options, callback) {
        if (typeof options === 'function') { callback = options; options = {}; }
        if (typeof callback !== 'function') throw TypeError('Expected a DNS callback');
        const family = typeof options === 'number' ? options : options?.family || 0;
        const version = ipVersion(hostname);
        const addresses = version ? [{address: hostname, family: version}] :
            hostname.toLowerCase() === 'localhost' ? [
                {address: '127.0.0.1', family: 4}, {address: '::1', family: 6}
            ] : [];
        if ((options?.order || order) === 'ipv6first') addresses.reverse();
        const matches = addresses.filter(entry => !family || entry.family === family);
        queue(() => {
            if (!matches.length) {
                const code = addresses.length ? 'ENOTFOUND' : 'ERR_ACCESS_DENIED';
                callback(Object.assign(Error('DNS lookup unavailable in isolated Node host'), {code, hostname}));
            } else if (options?.all) callback(null, matches);
            else callback(null, matches[0].address, matches[0].family);
        });
    }
    const queue = fn => Promise.resolve().then(fn);
    const getDefaultResultOrder = () => order;
    const promises = {
        setDefaultResultOrder, getDefaultResultOrder,
        lookup: (hostname, options) => new Promise((resolve, reject) => {
            lookup(hostname, options, (error, address, family) =>
                error ? reject(error) : resolve(options?.all ? address : {address, family}));
        })
    };
    return {getDefaultResultOrder, setDefaultResultOrder, lookup, promises};
}

function createAssert() {
    class AssertionError extends Error {
        constructor(message, actual, expected, operator) {
            super(message || 'Assertion failed');
            Object.assign(this, {name: 'AssertionError', code: 'ERR_ASSERTION', actual, expected, operator});
        }
    }
    function ok(value, message) {
        if (!value) throw new AssertionError(message, value, true, '==');
    }
    const methods = { AssertionError, ok,
        fail(message) { throw new AssertionError(message); },
        strictEqual(a, b, message) { if (!Object.is(a,b)) throw new AssertionError(message,a,b,'strictEqual'); },
        notStrictEqual(a, b, message) { if (Object.is(a,b)) throw new AssertionError(message,a,b,'notStrictEqual'); },
        throws(fn, expected) {
            try { fn(); } catch (error) {
                if (expected instanceof RegExp && !expected.test(String(error))) throw error;
                if (typeof expected === 'function' && !(error instanceof expected)) throw error;
                return;
            }
            throw new AssertionError('Missing expected exception');
        }
    };
    const strict = Object.assign((...args) => ok(...args), methods,
        {equal: methods.strictEqual, notEqual: methods.notStrictEqual});
    strict.strict = strict;
    return Object.assign(ok, methods, {strict,
        equal(a,b,message) { if (a != b) throw new AssertionError(message,a,b,'=='); },
        notEqual(a,b,message) { if (a == b) throw new AssertionError(message,a,b,'!='); }
    });
}

function createEvents() {
    class EventEmitter {
        #listeners = new Map();
        #original = new WeakMap();
        addListener(key, fn) { return this.on(key, fn); }
        off(key, fn) { return this.removeListener(key, fn); }
        eventNames() { return Array.from(this.#listeners.keys()); }
        listenerCount(key, fn) {
            const list = this.#listeners.get(key) || [];
            return fn === undefined ? list.length : list.filter(f => f === fn || this.#original.get(f) === fn).length;
        }
        listeners(key) { return this.rawListeners(key).map(f => this.#original.get(f) || f); }
        rawListeners(key) { return Array.from(this.#listeners.get(key) || []); }
        removeAllListeners(key) {
            if (arguments.length) this.#listeners.delete(key);
            else this.#listeners.clear();
            return this;
        }
        on(key, fn) {
            if (typeof fn !== "function") throw new TypeError("Expected a listener function");
            const list = this.#listeners.get(key) || [];
            list.push(fn);
            this.#listeners.set(key, list);
            return this;
        }
        once(key, fn) {
            if (typeof fn !== "function") throw new TypeError("Expected a listener function");
            let fired = false;
            const once = (...args) => {
                if (fired) return;
                fired = true;
                this.removeListener(key, once);
                fn.apply(this, args);
            };
            this.#original.set(once, fn);
            return this.on(key, once);
        }
        removeListener(key, fn) {
            const list = this.#listeners.get(key) || [];
            if (typeof fn !== "function") throw new TypeError("Expected a listener function");
            let index = list.length - 1;
            while (index >= 0 && list[index] !== fn && this.#original.get(list[index]) !== fn) --index;
            if (index >= 0) list.splice(index, 1);
            if (!list.length) this.#listeners.delete(key);
            return this;
        }
        emit(key, ...args) {
            const list = [...(this.#listeners.get(key) || [])];
            if (key === 'error' && !list.length) throw args[0];
            for (const fn of list) fn.apply(this, args);
            return list.length !== 0;
        }
    }
    return Object.assign(EventEmitter, { EventEmitter });
}
