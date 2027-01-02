'use strict';

const vm = require('node:vm');
const fs = require('node:fs');
const path = require('node:path').win32;
const buffer = Buffer.alloc(65536);
const freeRunning = ['win32', 'linux'].includes(process.platform);
function read() {
    const chunks = [];
    let length;
    do {
        length = fs.readSync(link.input, buffer);
        if (!length) return null;
        chunks.push(Buffer.from(buffer.subarray(0, length)));
    } while (buffer[length - 1] !== 10);
    return Buffer.concat(chunks).toString();
}
function write(line) {
    const data = Buffer.from('\x01' + line + '\n');
    for (let offset = 0; offset < data.length;) offset += fs.writeSync(link.output, data, offset);
}
let nested, input, resume, channel;
function send(line) {
    if (channel) channel.send(line);
    else write(line);
}
function openChannel(functions, handles) {
    if (!functions?.open) return false;
    try {
        functions.open(...handles);
        channel = functions;
        return true;
    } catch {
        return false;
    }
}
let answers = {};
let answersLeft = 0;
let serverWaits = true, asked = false, listening = false;
function wake() {
    if (serverWaits || asked) return;
    asked = true;
    write('["wake"]');
}
function grant(message) {
    input = message;
    serverWaits = true;
    resume();
}
async function receive() {
    if (!freeRunning) return read();
    if (!listening) {
        listening = true;
        const granted = chunk => {
            const text = chunk.toString();
            grant(chunk[chunk.length - 1] === 10 ? text : Buffer.concat([chunk, Buffer.from(read() ?? '')]).toString());
        };
        link.incoming(granted, () => grant(null));
    }
    asked = false;
    const granted = new Promise(resolve => { resume = resolve; });
    serverWaits = false;
    await granted;
    return input;
}
function bridge(request, logs) {
    if (typeof request !== 'string') return null;
    if (request.length > 128 * 1024 * 1024 && Buffer.byteLength(request) > 512 * 1024 * 1024) return null;
    try {
        if (request === '["now"]') return JSON.stringify(process.uptime() * 1000);
        if (request.startsWith('["normalize",')) return JSON.stringify(path.normalize(JSON.parse(request)[1]));
        if (answersLeft && Object.hasOwn(answers, request)) {
            const answer = answers[request];
            delete answers[request];
            answersLeft--;
            return answer;
        }
        if (!serverWaits) {
            wake();
            grant(read());
            if (input === null) return null;
        }
        const receiveReply = channel ? channel.receive : read;
        send(logs ? JSON.stringify(['logged', request, JSON.parse(logs)]) : request);
        let reply = receiveReply();
        while (reply?.startsWith('@')) {
            send(nested(reply.slice(1)));
            reply = receiveReply();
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
    return module.exports;
}
function findGarbageCollector() {
    const { setFlagsFromString } = require('node:v8');
    setFlagsFromString('--expose-gc');
    const collect = vm.runInNewContext('gc');
    setFlagsFromString('--no-expose-gc');
    return collect;
}
function describeProfile(text, title) {
    const profile = JSON.parse(text.replace(/("url":")(.*?)(?="})/g, (_, key, url) => key + url.replaceAll('\\', '/')));
    const nodes = new Map(profile.nodes.map(node => [node.id, node]));
    const describe = ({ id, hitCount, callFrame, deoptReason, children, positionTicks }) => ({
        functionName: callFrame.functionName, url: callFrame.url, lineNumber: callFrame.lineNumber + 1,
        bailoutReason: deoptReason ?? '', id, scriptId: Number(callFrame.scriptId), hitCount,
        children: (children ?? []).map(child => describe(nodes.get(child))),
        lineTicks: positionTicks?.map(({ line, ticks }) => ({ line, hitCount: ticks })) ?? null
    });
    let time = profile.startTime;
    const now = Math.round(performance.now());
    return JSON.stringify({
        typeId: 'CPU', uid: now, title: title || 'Profiling at tick count ' + now,
        head: describe(profile.nodes[0]),
        startTime: Math.trunc(profile.startTime / 1e6), endTime: Math.trunc(profile.endTime / 1e6),
        samples: profile.samples, timestamps: profile.timeDeltas.map(delta => time += delta)
    });
}
async function main() {
    const [mode, version] = link.options;
    const ahead = mode === 'ahead';
    Object.defineProperty(process, 'stdout', { configurable: true, get: () => process.stderr });
    if (version && process.versions.node.split('.')[0] !== version) {
        throw Error('Configured Node executable does not match node_version ' + version);
    }
    const [name, scripts, sources, discover, resourceRoot, permissions, folders, known, names] = JSON.parse(read());
    answers = known;
    if (names) answers['["names"]'] = names;
    answersLeft = Object.keys(answers).length;
    const nativeFunctions = loadNativeFunctions(permissions.child_process);
    const [context, collectGarbage] = link.exclusive(() =>
        [vm.createContext(vm.constants?.DONT_CONTEXTIFY ?? {}), findGarbageCollector()]);
    context.resourceName = name;
    function run(source, filename = 'resource-host') {
        return vm.runInContext(source, context, { filename });
    }
    Object.defineProperty(context, 'gc', { value: undefined, writable: true, configurable: true });
    context.bridge = bridge;
    context.poll = handler => !freeRunning && (handler || process.getActiveResourcesInfo().length > 0);
    context.wake = wake;
    context.collect = () => collectGarbage();
    context.makeNative = nativeFunctions?.makeFunction;
    context.hostBuffer = Buffer;
    context.takeSnapshot = () => {
        require('node:v8').writeHeapSnapshot(path.join(resourceRoot, 'snap.heapsnapshot'));
    };
    let recording;
    context.startProfile = () => { recording ??= require('node:v8').startCpuProfile(); };
    context.stopProfile = title => {
        if (!recording) return;
        const profile = recording.stop();
        recording = undefined;
        return describeProfile(profile, title);
    };
    const host = run(`
        ((invoke) => {
            delete globalThis.bridge;
            const poll = globalThis.poll;
            delete globalThis.poll;
            const wake = globalThis.wake;
            delete globalThis.wake;
            const collect = globalThis.collect;
            delete globalThis.collect;
            const makeNative = globalThis.makeNative;
            delete globalThis.makeNative;
            const takeSnapshot = globalThis.takeSnapshot;
            delete globalThis.takeSnapshot;
            const { startProfile, stopProfile } = globalThis;
            delete globalThis.startProfile;
            delete globalThis.stopProfile;
            const hostBuffer = globalThis.hostBuffer;
            delete globalThis.hostBuffer;
            const commands = [];
            const registeredExports = new Map();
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
                    if (encoded.length > maxBytes) throw Error('Oversized result');
                    completed.push({ ticket, ...result });
                } catch {
                    completed.push({ticket, error: 'Invalid or oversized Node promise result'});
                }
                wake();
            }
            function register(key, handler) {
                if (typeof key !== 'string' || typeof handler !== 'function')
                    throw Error('Invalid export');
                const added = !registeredExports.has(key);
                registeredExports.set(key, handler);
                if (active && added) call('addExport', key);
            }
            const parse = JSON.parse, stringify = JSON.stringify;
            function call(...args) {
                const input = stringify(args);
                const forward = messages.length && input.length <= 65536 && !['now', 'normalize', 'pack', 'unpack'].includes(args[0]);
                const result = invoke(input, forward ? stringify(messages.splice(0)) : undefined);
                if (typeof result !== 'string') throw Error('Node bridge failure');
                if (result.startsWith('!')) throw Error(result.slice(1).trimEnd());
                return parse(result);
            }
            let httpHandler;
            let active = false;
            const name = resourceName;
            const listeners = new Map();
            const timers = new Map();
            const immediate = new Set();
            let nextSleeping = Infinity;
            let nextTimer = Infinity;
            let announced = -Infinity;
            function indexTimer(key, timer) {
                if (timer.due < announced) wake();
                timers.set(key, timer);
                if (timer.interval === 0) immediate.add(key);
                else nextSleeping = Math.min(nextSleeping, timer.due);
                if (nextTimer !== undefined) nextTimer = Math.min(nextTimer, timer.due);
            }
            function timerDelay() {
                announced = -Infinity;
                if (poll(!!httpHandler)) return true;
                if (completed.length) return 0;
                if (nextTimer === undefined) {
                    nextSleeping = nextTimer = Infinity;
                    for (const timer of timers.values()) {
                        nextTimer = Math.min(nextTimer, timer.due);
                        if (timer.interval) nextSleeping = Math.min(nextSleeping, timer.due);
                    }
                }
                announced = nextTimer;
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
            let id = 0;
            const remote = new Set();
            function listen(event, handler, net, raw = false) {
                if (typeof event !== 'string' || typeof handler !== 'function') throw Error('Invalid event registration');
                const first = !listeners.has(event);
                if (first || raw || (net && !remote.has(event))) {
                    call('listen', event, net, first, raw);
                }
                if (net) remote.add(event);
                if (first) listeners.set(event, []);
            }
            function subscribe(event, handler, net) {
                listen(event, handler, net);
                listeners.get(event).push(handler);
            }
            const RawEmitter = (${createEvents})();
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
                call('listen', event, true, false);
                remote.add(event);
            }
            function releaseListener(event, removedRaw = false) {
                if (rawEmitter.listenerCount(event) || !listeners.has(event)) return;
                if (listeners.get(event).length) {
                    if (removedRaw) call('unlistenRaw', event);
                    return;
                }
                call('unlisten', event);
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
            const codec = (${createCodec})(hostBuffer, isRaw, maxBytes);
            const isDate = value => Object.prototype.toString.call(value) === '[object Date]';
            const wellFormed = text => text.toWellFormed?.() ?? text;
            function scalar(value) {
                if (typeof value === 'string') return wellFormed(value);
                if (value === undefined) return null;
                if (Number.isInteger(value) && (value > 0x7fffffff || value < -0x80000000)) {
                    return Math.abs(value) < 1e21 && JSON.rawJSON ? JSON.rawJSON(value + 'e0') : value;
                }
                return typeof value === 'object' && isDate(value) ? {} : value;
            }
            function descend(value, leaf, path, key) {
                path.push(key);
                const result = project(value, leaf, path);
                path.pop();
                return result;
            }
            function project(value, leaf, path = []) {
                if (isRaw(value)) return value;
                if (path.length > 64) throw Error('Node value nesting limit exceeded');
                if (Array.isArray(value)) {
                    return value.map((child, i) => descend(child, leaf, path, i + 1));
                }
                if (value && typeof value === 'object' &&
                    (Object.getPrototypeOf(value) === Object.prototype || Object.getPrototypeOf(value) === null)) {
                    const copy = Object.create(null);
                    for (const key of Object.keys(value)) copy[key] = descend(value[key], leaf, path, key);
                    return copy;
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
            const nonFinite = value => typeof value === 'number' && !Number.isFinite(value);
            function outgoing(values, functions = true) {
                const packed = codec.packHex(values);
                if (packed !== undefined) return { packed, count: values.length };
                const packet = { callbacks: [], count: values.length };
                packet.values = project(values, (value, path) => {
                    if (value instanceof ArrayBuffer) packet.binary = true;
                    if (nonFinite(value)) {
                        packet.callbacks.push([[...path], String(value)]);
                        return null;
                    }
                    if (typeof value !== 'function' || !functions) return value;
                    if (packet.callbacks.length >= 512) throw Error('Node callback limit exceeded');
                    callbacks.set(++nextCallback, value);
                    if (callbacks.size > maxCallbacks) callbacks.delete(callbacks.keys().next().value);
                    packet.callbacks.push([[...path], nextCallback]);
                    return null;
                });
                return packet;
            }
            function incoming(values, refs) {
                const invoke = id => {
                    const callback = (...args) => answer(call('callback', id, outgoing(args)));
                    leases.register(callback, id);
                    if (++received % 8192 === 0) collect();
                    return callback;
                };
                for (const [index, ref] of refs || []) {
                    if (typeof ref === 'number') restore(values, index, () => invoke(ref));
                    else if (typeof ref === 'string') restore(values, index, () => Number(ref));
                    else values[index - 1] = Object.fromEntries(Object.entries(ref).map(([name, id]) => [name, invoke(id)]));
                }
                if (released.length >= 128) call('release', released.splice(0, 4096));
                return values;
            }
            function returned(value) {
                const packet = outgoing([value]);
                return packet.packed || packet.callbacks.length ? { packet } : { value: packet.values[0] };
            }
            function resultValue(reply) {
                if (reply.error) throw Error(reply.error);
                return incoming(reply.values, reply.refs)[0];
            }
            const waitingExports = new Map();
            function answer(reply) {
                if (!reply.ticket) return resultValue(reply);
                const result = new Promise((resolve, reject) => waitingExports.set(reply.ticket, {resolve, reject}));
                result.catch(() => {});
                return result;
            }
            function emit(event, ...args) {
                const packet = outgoing(args);
                if (packet.packed) {
                    call('emitPacked', event, packet.packed);
                    return;
                }
                const functions = packet.callbacks.some(([, id]) => typeof id === 'number');
                if (!functions && (packet.binary || rawEmitter.listenerCount(event))) {
                    call('emitPacked', event, packHex(args));
                } else {
                    call('emit', event, packet);
                }
            }
            const resourceExports = new Proxy(register, {
                get(target, resource) {
                    if (typeof resource !== 'string' || Object.hasOwn(target, resource)) return Reflect.get(target, resource);
                    return new Proxy({}, {
                        get: (_, key) => (...args) => {
                            if (resource === name && registeredExports.has(key)) return registeredExports.get(key)(...args);
                            return answer(call('export', resource, key, outgoing(args)));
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
                getResourceTempPath: () => call('normalize', GetResourcePath(name)) + String.fromCharCode(92) + '.tmp',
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
                startProfiling() { startProfile(); },
                stopProfiling(title) {
                    const profile = stopProfile(title === undefined ? '' : String(title));
                    return profile && JSON.parse(profile);
                },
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
            globalThis.GetConvar = (key, fallback) => call('native', 'GetConvar', str(key), str(fallback));
            const resourceState = GetResourceState;
            const stateHandlers = new Map();
            const cookies = new Map();
            let nextStateHandler = 0;
            function toHex(bytes) {
                if (!(bytes instanceof Uint8Array) || bytes.length > maxBytes) throw Error('Invalid byte array');
                return codec.toHex(bytes);
            }
            const { fromHex } = codec;
            function unpack(bytes) {
                if (bytes instanceof Uint8Array && bytes.length <= maxBytes) {
                    const size = bytes[0] === 0xc4 ? 1 : bytes[0] === 0xc5 ? 2 : bytes[0] === 0xc6 ? 4 : 0;
                    if (size && bytes.length > size) {
                        let length = 0;
                        for (let i = 1; i <= size; i++) length = length * 256 + bytes[i];
                        if (length === bytes.length - size - 1) return Uint8Array.from(bytes.subarray(size + 1)).buffer;
                    }
                }
                const known = bytes instanceof Uint8Array ? codec.unpack(bytes) : undefined;
                if (known) return known.value;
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
                return codec.pack(value) ?? fromHex(packHex(value));
            }
            function packHex(value) {
                const packed = codec.packHex(value);
                if (packed !== undefined) return packed;
                const paths = [];
                const data = project(value, (child, path) => {
                    const number = nonFinite(child);
                    if (!number && !(child instanceof ArrayBuffer)) return child;
                    if (paths.length >= 16384) throw Error('Node binary value limit exceeded');
                    paths.push([...path]);
                    return number ? String(child) : toHex(new Uint8Array(child));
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
            function printed(value) {
                if (value === null || typeof value !== 'object') return String(value);
                if (value instanceof Error) return value.stack || String(value);
                if (!Array.isArray(value) && typeof value.toString === 'function' && String(value) !== '[object Object]') return String(value);
                const seen = new Set();
                return stringify(value, (key, child) => {
                    if (child === null || typeof child !== 'object') return child;
                    if (!seen.has(child)) return seen.add(child) && child;
                }, 2);
            }
            function log(level, args) {
                messages.push([level, wellFormed('[' + name + '] ' + args.map(printed).join(' '))]);
                wake();
            }
            function cancel(key) {
                const handle = timers.get(Number(key))?.handle;
                if (handle) handle.close();
                else removeTimer(Number(key));
            }
            function emitNet(event, target, ...args) { call('client', event, target, outgoing(args, false)); }
            function onNet(event, fn) { subscribe(event, fn, true); }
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
                    throw Error('Unsupported Node module: ' + module);
                },
                RegisterCommand(command, handler, restricted = false) {
                    if (typeof command !== 'string' || typeof handler !== 'function')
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
                GetResourceState: resourceState,
                on, emit, addEventListener: on, removeEventListener, AddEventHandler: on, TriggerEvent: emit,
                addRawEventListener, addRawEventHandler: addRawEventListener,
                setMaxEventListeners() {},
                setMaxRawEventListeners: rawEmitter.setMaxListeners.bind(rawEmitter),
                RemoveEventHandler: removeEventListener, RegisterNetEvent: registerNetwork,
                RegisterServerEvent: registerNetwork, addNetEventListener: onNet, onNet,
                emitNet, TriggerClientEvent: emitNet,
                TriggerClientEventInRadius: (event, x, y, z, radius, ...args) =>
                    call('near', event, x, y, z, radius, outgoing(args, false)),
                SetPlayerDecoy(player, duration, x, y, z, hide, ai, control) {
                    if (typeof control !== 'function' || Number(duration) === 0) {
                        return call('native', 'SetPlayerDecoy', player, duration, x, y, z, hide, ai, control);
                    }
                    const [id, names] = call('decoy', player, duration, x, y, z, hide, ai);
                    if (!id) return 0;
                    const over = Symbol('decoy is over');
                    const ask = (request, ...args) => {
                        const answer = call('decoyControl', id, request, ...args);
                        if (answer === null) throw over;
                        return answer;
                    };
                    const tick = () => new Promise(resolve => schedule(resolve, 0, false, []));
                    const decoy = { player: Number(player), id, getCoords: () => ask('coords') || null };
                    for (const name of names) {
                        decoy[name] = async (...args) => {
                            while (!ask(name, ...args)) await tick();
                            let result;
                            do {
                                await tick();
                                result = ask('result');
                            } while (result === false);
                            return result === 1;
                        };
                    }
                    (async () => control(decoy))().catch(error => { if (error !== over) throw error; });
                    return 1;
                },
                TriggerLatentClientEvent(event, target, bps, ...args) { call('latent', event, target, bps, outgoing(args, false)); },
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
                stop() { active = false; },
                ready() {
                    if (response.tick) {
                        pending -= completed.length;
                        response = completed.splice(0);
                    }
                    const registered = active ? response : {
                        commands: commands.map(([key, restricted]) => [key, restricted]),
                        exports: [...registeredExports.keys()]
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
        return host[method](argument);
    }
    nested = input => enter('nested', input);
    const builtins = installBuiltins(context, resourceRoot, permissions, folders);
    const lazy = run(`((name, load) => Object.defineProperty(globalThis, name, {
        configurable: true,
        get() { delete globalThis[name]; load(); return globalThis[name]; },
        enumerable: true,
        set(value) { Object.defineProperty(globalThis, name, { configurable: true, enumerable: true, writable: true, value }); }
    }))`);
    lazy('EventEmitter2', () => run('(' + loadEventEmitter2 + ')()'));
    lazy('msgpack', () => run('(' + loadMsgpack + ')()'));
    async function settle(result, filename) {
        const limit = process.uptime() + 5;
        let settled = false;
        result.finally(() => { settled = true; }).catch(() => {});
        while (!settled) {
            await new Promise(resolve => setImmediate(resolve));
            if (settled) break;
            if (process.uptime() > limit) {
                result.catch(error => context.console.error('Script failed', filename, String(error)));
                return;
            }
            enter('tick');
            await new Promise(resolve => setTimeout(resolve, 1));
        }
        return result;
    }
    const createLoader = run('(' + commonJS.toString() + ')');
    const compile = (key, filename) => vm.compileFunction(
        sources[key].replace(/^#!.*/, ''), ['exports', 'require', 'module', '__filename', '__dirname'],
        { parsingContext: context, filename, importModuleDynamically: id => esModules.importFrom(id, key) });
    const loader = createLoader(key => {
        if (typeof key !== 'string') return false;
        if (Object.hasOwn(sources, key)) return sources[key];
        if (key.startsWith('/')) {
            const source = builtins.host.read(key);
            if (source !== null) sources[key] = source;
            return source;
        }
        if (!discover) return null;
        const response = bridge(JSON.stringify(['module', key]));
        if (!response || response.startsWith('!')) return false;
        const source = JSON.parse(response);
        if (source !== null) sources[key] = source;
        return source;
    }, compile, key => esModules.evaluate(key), builtins.names, builtins.host);
    const esModules = createModules(context, sources, loader, context.require, builtins.host);
    context.require = loader.require;
    builtins.installLoader(loader);
    matchNodeGlobals(context, run);
    let loadError;
    const setFlag = flag => ahead && require('node:v8').setFlagsFromString(flag);
    setFlag('--no-lazy');
    for (const script of scripts) script[1] = esModules.prepareScript(script[1], script[0].replaceAll('\\', '/'));
    setFlag('--lazy');
    function releaseMemory() {
        const { setFlagsFromString } = require('node:v8');
        setFlagsFromString('--compact-on-every-full-gc');
        collectGarbage({ type: 'major', execution: 'sync', flavor: 'last-resort' });
        setFlagsFromString('--no-compact-on-every-full-gc');
        nativeFunctions?.releaseMemory();
    }
    async function loadScript(index) {
        const [filename, runScript] = scripts[index];
        scripts[index] = undefined;
        try {
            await settle(runScript(), filename);
            await new Promise(resolve => setImmediate(resolve));
        } catch (error) {
            const parsing = error?.unparsed;
            const text = parsing
                ? `Error parsing script @${name}/${filename.replaceAll('\\', '/')} in resource ${name}: ${parsing}`
                : `Error loading script ${filename.replaceAll('\\', '/')} in resource ${name}: ${error}\nstack:\n${error?.stack ?? error}`;
            loadError = text.slice(0, 65536);
        }
        if (scripts.some(Boolean)) return;
        if (freeRunning) setTimeout(releaseMemory, 100).unref();
        else collectGarbage();
    }
    let ticked = false;
    try {
        await new Promise(resolve => setImmediate(resolve));
        for (;;) {
            await new Promise(resolve => setImmediate(resolve));
            const ready = loadError === undefined ? enter('ready') : enter('failed', loadError);
            loadError = undefined;
            if (typeof ready !== 'string') throw Error('Invalid response');
            let message;
            if (!channel) write(ready);
            else if (ticked) channel.send(ready);
            else message = channel.finish(ready);
            message ??= await receive();
            if (message?.startsWith('{"channel"')) {
                const opened = openChannel(nativeFunctions, JSON.parse(message).channel);
                write(JSON.stringify(['channel', opened]));
                message = await receive();
            }
            if (message === null) break;
            if (message.startsWith('{')) {
                await loadScript(JSON.parse(message).load);
                continue;
            }
            ticked = message.trim() === 'null';
            if (ticked) enter('tick');
            else enter('command', message);
        }
        enter('stop');
    } finally {
        for (const [level, message] of JSON.parse(enter('remainingLogs'))) {
            if (level === 'error') console.error('[ERROR] %s', message);
            if (level === 'warn') console.error('[WARN] %s', message);
            if (level === 'info') console.error('%s', message);
        }
    }
}
for (const event of ['unhandledRejection', 'uncaughtException'])
    process.on(event, error => input === null || console.error('SCRIPT ERROR in promise or callback:', error));
main().then(async () => {
    while (process.getActiveResourcesInfo().some(name => /Req|Write/.test(name))) await new Promise(setImmediate);
    process.emit('exit', process.exitCode ?? 0);
    link.exit(process.exitCode ?? 0);
}, error => {
    if (error?.code !== 'ERR_SERVER_CLOSED') console.error(error);
    process.exit(1);
});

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
