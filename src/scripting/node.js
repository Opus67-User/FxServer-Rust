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
    const data = Buffer.from(line + '\n');
    for (let offset = 0; offset < data.length;) offset += fs.writeSync(1, data, offset);
}
let nested;
function bridge(input, logs, capture = false) {
    if (typeof input !== 'string') return null;
    if (input.length > 65536 &&
        (!capture || !input.startsWith('["callback",') || Buffer.byteLength(input) >= 1024 * 1024)) return null;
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
async function main() {
    if (process.argv[1] && process.versions.node.split('.')[0] !== process.argv[1]) {
        throw Error('Configured Node executable does not match node_version ' + process.argv[1]);
    }
    const [name, scripts, modules, sources, connection, discover, capture] = JSON.parse(read());
    const library = typeof initLibrary === "function";
    const core = typeof initOx === "function";
    const phone = typeof initPhone === "function";
    const context = vm.createContext({ resourceName: name }, {
        codeGeneration: { strings: capture === true, wasm: false },
        microtaskMode: core || library || capture ? undefined : 'afterEvaluate'
    });
    function run(source, filename = 'resource-host') {
        return vm.runInContext(source, context, { filename, timeout: 500 });
    }
    run([createDns, createAssert, createEvents, createStreams].map(fn => fn.toString()).join('\n'));
    context.bridge = capture ? (input, logs) => bridge(input, logs, true) : bridge;
    context.pump = core || phone || capture;
    context.managed = core;
    run(`
        const host = ((invoke) => {
            delete globalThis.bridge;
            const keepAlive = pump;
            delete globalThis.pump;
            const commands = [];
            const localOnly = managed;
            delete globalThis.managed;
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
            function complete(ticket, result) {
                try {
                    const encoded = stringify({ticket, ...result});
                    if (encoded.length <= 4096) {
                        completed.push(parse(encoded));
                        return;
                    }
                } catch {}
                completed.push({ticket, error: 'Invalid or oversized Node promise result'});
            }
            function register(key, handler) {
                if (active || typeof key !== 'string' || typeof handler !== 'function' || registeredExports.size >= 256)
                    throw Error('Invalid startup export');
                registeredExports.set(key, handler);
            }
            const parse = JSON.parse, stringify = JSON.stringify;
            function call(...args) {
                const input = stringify(args);
                const forward = messages.length && input.length <= 65536 && !['now', 'path', 'pack', 'unpack'].includes(args[0]);
                const result = invoke(input, forward ? stringify(messages.splice(0)) : undefined);
                if (typeof result !== 'string') throw Error('Node bridge failure');
                if (result.startsWith('!')) throw Error(result.slice(1));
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
            const dns = createDns(address => call('ip', address));
            const assert = createAssert();
            const events = createEvents();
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
                if (keepAlive) return true;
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
            let messageLength = 0, messageCount = 0;
            let state = 'starting';
            let id = 0;
            const remote = new Set();
            function subscribe(event, handler, net) {
                if (typeof event !== 'string' || typeof handler !== 'function') throw Error('Invalid event registration');
                const first = !listeners.has(event);
                if (first && listeners.size >= 256) throw Error('Node listener limit exceeded');
                if (!localOnly && (first || (net && !remote.has(event)))) call('listen', event, net, first);
                if (net) remote.add(event);
                if (first) listeners.set(event, []);
                listeners.get(event).push(handler);
            }
            function on(event, handler, netSafe = false) {
                subscribe(event, handler, netSafe);
            }
            function registerNetwork(event) {
                if (typeof event !== 'string') throw Error('Invalid event name');
                if (remote.has(event)) return;
                if (remote.size >= 256) throw Error('Node listener limit exceeded');
                if (!localOnly) call('listen', event, true, false);
                remote.add(event);
            }
            function removeEventListener(event, handler) {
                const list = listeners.get(event);
                const index = list?.indexOf(handler);
                if (index >= 0) list.splice(index, 1);
            }
            function deliver(event, source, args) {
                const previous = globalThis.source;
                globalThis.source = source;
                try {
                    for (const handler of [...(listeners.get(event) || [])]) {
                        try {
                            const result = handler(...args);
                            if (result?.then) Promise.resolve(result).catch(error => log('error', ['Event failed', event, reason(error)]));
                        } catch (error) {
                            log('error', ['Event failed', event, reason(error)]);
                        }
                    }
                } finally {
                    if (previous === undefined) delete globalThis.source;
                    else globalThis.source = previous;
                }
            }
            const callbacks = new Map();
            let nextCallback = 0;
            function project(value, leaf, path = []) {
                if (path.length > 64) throw Error('Node value nesting limit exceeded');
                if (Array.isArray(value)) {
                    return value.map((child, i) => project(child, leaf, [...path, i + 1]));
                }
                if (value && typeof value === 'object' &&
                    (Object.getPrototypeOf(value) === Object.prototype || Object.getPrototypeOf(value) === null)) {
                    return Object.fromEntries(Object.entries(value).map(([key, child]) =>
                        [key, project(child, leaf, [...path, key])]));
                }
                return leaf(value, path);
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
                    if (typeof value !== 'function') return value;
                    if (packet.callbacks.length >= 512) throw Error('Node callback limit exceeded');
                    callbacks.set(++nextCallback, value);
                    callbacks.delete(nextCallback - 512);
                    packet.callbacks.push([path, nextCallback]);
                    return null;
                });
                return packet;
            }
            function incoming(values, refs) {
                const invoke = id => (...args) => call('callback', id, outgoing(args));
                for (const [index, ref] of refs || []) {
                    if (typeof ref === 'number') restore(values, index, () => invoke(ref));
                    else values[index - 1] = Object.fromEntries(Object.entries(ref).map(([name, id]) => [name, invoke(id)]));
                }
                return values;
            }
            function emit(event, ...args) {
                if (!localOnly || active) call('emit', event, outgoing(args));
                if (localOnly) deliver(event, '', args);
            }
            const waitingExports = new Map();
            const resourceExports = new Proxy(register, {
                get(target, resource) {
                    if (typeof resource !== 'string' || Object.hasOwn(target, resource)) return Reflect.get(target, resource);
                    return new Proxy({}, {
                        get: (_, key) => (...args) => {
                            if (resource === name && registeredExports.has(key)) return registeredExports.get(key)(...args);
                            const reply = call('export', resource, key, outgoing(args));
                            if (!reply.ticket) return reply.value ?? null;
                            return new Promise((resolve, reject) => waitingExports.set(reply.ticket, {resolve, reject}));
                        }
                    });
                }
            });
            const markers = new WeakMap();
            let customTick;
            const Citizen = {
                trace: (...args) => log('info', args),
                getTickCount: () => Math.floor(call('now')),
                getResourcePath: () => GetResourcePath(name),
                setTickFunction(fn) {
                    cancel(customTick);
                    customTick = schedule(() => fn(Citizen.getTickCount()), 0, true, [], true);
                },
                invokeNative(hash, ...values) {
                    const hex = typeof hash === 'string' ? hash.replace(/^0x/i, '') : hash.toString(16);
                    if (!/^[a-f0-9]{1,16}$/i.test(hex)) throw TypeError('Invalid native hash');
                    const packet = { values, count: values.length, markers: [] };
                    for (let i = 0; i < values.length; i++) {
                        const marker = markers.get(values[i]);
                        if (marker) {
                            packet.markers.push([i + 1, ...marker]);
                            values[i] = null;
                        }
                    }
                    return call('invoke', hex, packet);
                },
                invokeNativeByHash(high, low, ...args) {
                    const hash = (BigInt(high >>> 0) << 32n) | BigInt(low >>> 0);
                    return Citizen.invokeNative(hash, ...args);
                }
            };
            for (const method of [
                'ResultAsInteger', 'ResultAsLong', 'ResultAsString', 'ResultAsFloat', 'ResultAsObject2',
                'ResultAsVector', 'ReturnResultAnyway', 'PointerValueInt', 'PointerValueIntInitialized',
                'PointerValueFloat', 'PointerValueFloatInitialized'
            ]) {
                Citizen[method[0].toLowerCase() + method.slice(1)] = value => {
                    const marker = Object.freeze({});
                    markers.set(marker, [method, value]);
                    return marker;
                };
            }
            globalThis.Citizen = Citizen;
            for (const native of call('names')) {
                globalThis[native] = (...args) => call('native', native, ...args);
            }
            const str = value => value == null || value === false || value === 0 ? null : String(value);
            globalThis.GetConvar = (key, fallback) => call('native', 'GetConvar', str(key), str(fallback));
            const resourceState = GetResourceState;
            const stateHandlers = new Map();
            const cookies = new Map();
            let nextStateHandler = 0;
            function toHex(bytes) {
                if (!(bytes instanceof Uint8Array) || bytes.length > 32000) throw Error('Invalid byte array');
                return Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('');
            }
            function unpack(bytes) {
                if (bytes instanceof Uint8Array && bytes.length <= 32000) {
                    const size = bytes[0] === 0xc4 ? 1 : bytes[0] === 0xc5 ? 2 : bytes[0] === 0xc6 ? 4 : 0;
                    if (size && bytes.length > size) {
                        let length = 0;
                        for (let i = 1; i <= size; i++) length = length * 256 + bytes[i];
                        if (length === bytes.length - size - 1) return Uint8Array.from(bytes.subarray(size + 1)).buffer;
                    }
                }
                const [value, paths] = call('unpack', toHex(bytes));
                for (const path of paths) {
                    restore(value, path, hex => Uint8Array.from(hex.match(/../g) || [], pair => parseInt(pair, 16)).buffer);
                }
                return value;
            }
            function pack(value) {
                if (value instanceof ArrayBuffer) {
                    const n = value.byteLength;
                    const header = n < 256 ? [0xc4, n] : [0xc5, n >>> 8, n & 255];
                    if (n + header.length > 32000) throw Error('Invalid or oversized MessagePack value');
                    const bytes = new Uint8Array(n + header.length);
                    bytes.set(header);
                    bytes.set(new Uint8Array(value), header.length);
                    return bytes;
                }
                const paths = [];
                const data = project(value, (child, path) => {
                    if (!(child instanceof ArrayBuffer)) return child;
                    if (paths.length >= 512) throw Error('Node binary value limit exceeded');
                    paths.push(path);
                    return toHex(new Uint8Array(child));
                });
                const hex = call('pack', data, paths);
                return Uint8Array.from(hex.match(/../g), pair => parseInt(pair, 16));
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
                const timer = {fn, interval, repeat, args, due: Date.now() + interval};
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
                if (messageCount >= 100 || messageLength >= 32768) return;
                const message = args.join(' ').slice(0, 4096);
                messageCount++;
                messageLength += message.length;
                messages.push([level, '[' + name + '] ' + message]);
            }
            function cancel(key) {
                const handle = timers.get(Number(key))?.handle;
                if (handle) handle.close();
                else removeTimer(Number(key));
            }
            function emitNet(...args) { call('client', ...args); }
            function onNet(event, fn) {
                if (!localOnly) return subscribe(event, fn, true);
                if (active || typeof event !== 'string' || typeof fn !== 'function' || network.length >= 256)
                    throw Error('Invalid startup network event');
                network.push([event, fn]);
            }
            Object.assign(globalThis, {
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
                    if (active || typeof command !== 'string' || typeof handler !== 'function' || commands.length >= 256)
                        throw Error('Invalid startup command registration');
                    commands.push([command, !!restricted, handler]);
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
                    if (typeof handler !== 'function' || cookies.size >= 256) throw Error('Invalid state bag handler');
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
                RemoveEventHandler: removeEventListener, RegisterNetEvent: registerNetwork,
                RegisterServerEvent: registerNetwork, addNetEventListener: onNet, onNet,
                emitNet, TriggerClientEvent: emitNet,
                TriggerLatentClientEvent(...args) { call('latent', ...args); },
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
                    try { for (const fn of listeners.get('playerDropped') || []) fn(reason); }
                    finally { delete globalThis.source; }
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
                        httpHandler(req, res);
                    } else if (index?.returned) {
                        const pending = waitingExports.get(index.returned);
                        waitingExports.delete(index.returned);
                        if (index.ok) pending?.resolve(source ?? null);
                        else pending?.reject(Error('Resource callback failed'));
                    } else if (typeof index === 'object' && typeof index?.event === 'string') {
                        deliver(index.event, source, incoming(args, raw));
                    } else if (typeof index === 'object' && index?.state) {
                        stateHandlers.get(index.state)(...source);
                    } else if (index === 0) {
                        this.dropped(source, args);
                    } else if (typeof index === 'string' || index?.callback) {
                        try {
                            if (pending >= 64) throw Error('Node pending export limit exceeded');
                            const handler = typeof index === 'string' ? registeredExports.get(index) : callbacks.get(index.callback);
                            if (!handler) throw Error('Expired Node callback');
                            const value = handler(...incoming(source, args));
                            if (typeof value?.then === 'function') {
                                const ticket = ++nextTicket;
                                pending++;
                                response = { ticket };
                                Promise.resolve(value).then(
                                    value => complete(ticket, { value }),
                                    error => complete(ticket, { error: reason(error) })
                                );
                            } else response = { value };
                        } catch (error) {
                            response = { error: reason(error) };
                        }
                    } else if (index < 0) {
                        globalThis.source = source;
                        try { network[-index - 1][1](...args); }
                        finally { delete globalThis.source; }
                    } else commands[index - 1][2](source, args, raw);
                },
                flush() {
                    messageCount = messageLength = 0;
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
                        timer.fn.apply(timer.handle, timer.args);
                    }
                }
            };
        })(bridge);
    `);
    nested = input => {
        context.input = input;
        return run('host.nested(input)');
    };
    if (!library && !core && !phone) run('(' + installBuffer.toString() + ')')(bufferCodec);
    if (modules) run('(' + isolatedModules.toString() + ')()');
    if (capture) installCaptureModules(context);
    if (phone) initPhone(context);
    if (!library && (discover || Object.keys(sources).length)) {
        const loader = run('(' + commonJS.toString() + ')');
        const modulesByPath = new Map();
        function hasAsyncGraph(module) {
            if (typeof module.hasAsyncGraph === 'function') return module.hasAsyncGraph();
            const wrap = Object.getOwnPropertySymbols(module).find(key => key.description === 'kWrap');
            if (!wrap || typeof module[wrap].isGraphAsync !== 'function') {
                throw Error('Cannot check the ES module graph');
            }
            return module[wrap].isGraphAsync();
        }
        function evaluate(key, resolve) {
            const added = [];
            function load(path) {
                if (modulesByPath.has(path)) return modulesByPath.get(path);
                if (!Object.hasOwn(sources, path)) throw Error('Missing ES module');
                const mod = new vm.SourceTextModule(sources[path], { context, identifier: path });
                modulesByPath.set(path, mod);
                added.push(path);
                mod.linkRequests(mod.moduleRequests.map(({specifier, attributes}) => {
                    if (Object.keys(attributes).length) throw Error('Unsupported import attributes');
                    return load(resolve(specifier, path));
                }));
                return mod;
            }
            try {
                const module = load(key);
                if (module.status === 'unlinked') module.instantiate();
                if (hasAsyncGraph(module)) return 'ERR_REQUIRE_ASYNC_MODULE';
                if (module.status === 'linked') module.evaluate({timeout: 500}).catch(() => {});
                if (module.status !== 'evaluated') return 'ERR_MODULE_EVALUATION';
                return module.namespace;
            } catch (error) {
                for (const path of added) modulesByPath.delete(path);
                return 'ERR_MODULE_LINK_FAILURE';
            }
        }
        context.require = loader(key => {
            if (typeof key !== 'string') return false;
            if (Object.hasOwn(sources, key)) return sources[key];
            if (!discover) return null;
            const response = bridge(JSON.stringify(['module', key]));
            if (!response || response.startsWith('!')) return false;
            const source = JSON.parse(response);
            if (source !== null) sources[key] = source;
            return source;
        }, key => {
            if (typeof key !== 'string' || !Object.hasOwn(sources, key)) return null;
            try {
                return vm.compileFunction(sources[key], ['exports', 'require', 'module', '__filename', '__dirname'],
                    { parsingContext: context, filename: key });
            } catch {
                return null;
            }
        }, evaluate);
    }
    let failure;
    try {
        const prepare = core && initOx(context, connection, bridge);
        if (library) await initLibrary(context, sources, run);
        else for (const [filename, source] of scripts) {
            try {
                run(source, filename);
            } catch (error) {
                if (core) throw error;
                failure = ['failed', filename, String(error).split(/[\r\n]/, 1)[0].slice(0, 1024)];
                return;
            }
        }
        if (core) await prepare();
        await new Promise(resolve => setImmediate(resolve));
        run('host.start()');
        for (;;) {
            if (core || library || phone || capture) await new Promise(resolve => setImmediate(resolve));
            const ready = run('host.ready()');
            if (typeof ready !== 'string') throw Error('Invalid response');
            write(ready);
            const input = read();
            if (input === null) break;
            context.input = input;
            run(input.trim() === 'null' ? 'host.tick()' : 'host.command(input)');
        }
        run('host.stop()');
    } finally {
        for (const [level, message] of JSON.parse(run('host.remainingLogs()'))) {
            if (level === 'error') console.error('[ERROR] %s', message);
            if (level === 'warn') console.error('[WARN] %s', message);
            if (level === 'info') console.error('%s', message);
        }
        if (failure) write(JSON.stringify(failure));
    }
}
main();
function bufferCodec(operation, value, encoding) {
    if (typeof value !== 'string' || typeof encoding !== 'string') return;
    try {
        if (operation === 'encoding') return Buffer.isEncoding(encoding);
        if (operation === 'length') return Buffer.byteLength(value, encoding);
        if (operation === 'encode') return Buffer.from(value, encoding).toString('latin1');
        if (operation === 'decode') return Buffer.from(value, 'latin1').toString(encoding);
    } catch {}
}
function installBuffer(codec) {
    function convert(operation, value, encoding) {
        const result = codec(operation, value, encoding || 'utf8');
        if (result === undefined) throw TypeError('Unknown buffer encoding');
        return result;
    }
    class Buffer extends Uint8Array {
        static from(data, encoding, length) {
            if (typeof data === 'string') {
                const raw = convert('encode', data, typeof encoding === 'string' ? encoding : 'utf8');
                const result = new Buffer(raw.length);
                for (let i = 0; i < raw.length; i++) result[i] = raw.charCodeAt(i);
                return result;
            }
            if (data instanceof ArrayBuffer) return new Buffer(data, encoding, length);
            if (data?.type === 'Buffer' && Array.isArray(data.data)) data = data.data;
            if (data == null || typeof data !== 'object') throw TypeError('Expected buffer data');
            return new Buffer(data);
        }
        static alloc(size, fill = 0, encoding) {
            const result = Buffer.allocUnsafe(size);
            if (typeof fill === 'number') return result.fill(fill);
            const bytes = Buffer.from(fill, encoding);
            if (!bytes.length) return result;
            for (let i = 0; i < result.length; i++) result[i] = bytes[i % bytes.length];
            return result;
        }
        static allocUnsafe(size) {
            if (typeof size !== 'number' || !Number.isFinite(size) || size < 0) throw RangeError('Invalid buffer size');
            return new Buffer(size);
        }
        static isBuffer(value) { return value instanceof Buffer; }
        static isEncoding(encoding) { return codec('encoding', '', encoding) === true; }
        static byteLength(value, encoding) {
            if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer) return value.byteLength;
            return convert('length', value, encoding);
        }
        static concat(list, length = list.reduce((size, item) => size + item.length, 0)) {
            const result = Buffer.allocUnsafe(length);
            let offset = 0;
            for (const item of list) {
                if (!(item instanceof Uint8Array)) throw TypeError('Expected a byte array');
                if (offset >= length) break;
                result.set(item.subarray(0, length - offset), offset);
                offset += item.length;
            }
            return result;
        }
        slice(start, end) { return this.subarray(start, end); }
        equals(other) { return this.length === other.length && this.every((v, i) => v === other[i]); }
        toJSON() { return {type: 'Buffer', data: Array.from(this)}; }
        toString(encoding = 'utf8', start = 0, end = this.length) {
            let raw = '';
            const stop = Math.min(this.length, Math.max(0, end));
            for (let i = Math.max(0, start); i < stop; i += 8192) {
                raw += String.fromCharCode(...this.subarray(i, Math.min(i + 8192, stop)));
            }
            return convert('decode', raw, encoding);
        }
    }
    const builtin = globalThis.require;
    const buffer = { Buffer };
    globalThis.Buffer = Buffer;
    globalThis.require = id => id === 'buffer' || id === 'node:buffer' ? buffer : builtin(id);
}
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
function isolatedModules() {
    const original = require;
    function denied() {
        const error = Error('Operation denied by isolated Node host');
        error.code = 'ERR_ACCESS_DENIED';
        throw error;
    }
    const process = Object.freeze({
        env: Object.freeze(Object.create(null)),
        nextTick: (fn, ...args) => Promise.resolve().then(() => fn(...args))
    });
    const modules = new Map(Object.entries({
        perf_hooks: { performance: { now: host.now } },
        process,
        timers: { setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate },
        net: { connect: denied, createConnection: denied },
        tls: { connect: denied, createSecureContext: denied },
        fs: { promises: { stat: denied }, createReadStream: denied, readFile: denied, readFileSync: denied, stat: denied },
        http: { request: denied }, https: { request: denied },
        url: { URL: denied }, crypto: { randomBytes: denied, createHash: denied },
        zlib: { deflate: denied, inflate: denied },
        string_decoder: { StringDecoder: denied },
        util: {
            deprecate: (fn, text) => function (...args) { console.warn(text); return fn.apply(this, args); },
            promisify: fn => (...args) => new Promise((resolve, reject) => {
                fn(...args, (error, value) => error ? reject(error) : resolve(value));
            })
        }
    }));
    Object.assign(globalThis, {
        process, URLSearchParams: denied,
        require(id) {
            const module = modules.get(id.replace(/^node:/, ''));
            return module || original(id);
        }
    });
}
