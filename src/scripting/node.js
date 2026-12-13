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
function bridge(input) {
    if (typeof input !== 'string' || input.length > 65536) return null;
    try {
        const [operation, method, ...args] = JSON.parse(input);
        if (operation === 'now') return JSON.stringify(performance.now());
        if (operation === 'path') {
            if (!['basename', 'dirname', 'extname', 'join', 'normalize', 'isAbsolute', 'parse'].includes(method)) return null;
            return JSON.stringify(path[method](...args));
        }
        write(input);
        return read();
    } catch {
        return null;
    }
}
function commonJS(entries, compile) {
    const files = new Map(entries);
    const cache = new Map();
    const builtin = globalThis.require;
    const directory = file => file.slice(0, file.lastIndexOf('/') + 1);
    function normalize(path) {
        const result = [];
        for (const part of path.split('/')) {
            if (!part || part === '.') continue;
            if (part === '..') {
                if (!result.pop()) throw Error('Module outside resource');
            } else result.push(part);
        }
        return result.join('/');
    }
    function fileAt(base) {
        return [base, base + '.js', base + '.json'].find(key => files.has(key));
    }
    function find(base) {
        const direct = fileAt(base);
        if (direct) return direct;
        const info = files.get(base + '/package.json');
        if (info) {
            const {main} = JSON.parse(info);
            if (typeof main === 'string') {
                const entry = normalize(base + '/' + main);
                const found = fileAt(entry) || fileAt(entry + '/index');
                if (found) return found;
            }
        }
        return fileAt(base + '/index');
    }
    function condition(entry, match) {
        if (typeof entry === 'string') return match === undefined ? entry : entry.replaceAll('*', () => match);
        if (!entry || typeof entry !== 'object') return null;
        if (Array.isArray(entry)) {
            for (const candidate of entry) {
                const value = condition(candidate, match);
                if (value) return value;
            }
            return null;
        }
        for (const [name, candidate] of Object.entries(entry)) {
            if (['node', 'require', 'default'].includes(name)) {
                const value = condition(candidate, match);
                if (value !== undefined) return value;
            }
        }
    }
    function exported(map, subpath) {
        if (!map || typeof map !== 'object' || !Object.keys(map).some(key => key.startsWith('.'))) {
            if (subpath === '.') return condition(map);
            return;
        }
        if (Object.hasOwn(map, subpath)) return condition(map[subpath]);
        let best;
        for (const key of Object.keys(map)) {
            const star = key.indexOf('*');
            if (star < 0 || key.lastIndexOf('*') !== star || subpath.length < key.length) continue;
            const prefix = key.slice(0, star);
            const suffix = key.slice(star + 1);
            if (!subpath.startsWith(prefix) || !subpath.endsWith(suffix)) continue;
            if (!best || star > best.star || (star === best.star && key.length > best.key.length)) {
                best = {key, star, match: subpath.slice(star, subpath.length - suffix.length)};
            }
        }
        if (best) return condition(map[best.key], best.match);
    }
    function packageFile(root, name, tail) {
        const base = root + name;
        const info = files.get(base + '/package.json');
        if (info) {
            const map = JSON.parse(info).exports;
            if (map != null) {
                const target = exported(map, tail ? './' + tail : '.');
                if (!target) {
                    const error = Error('Package subpath is not exported: ' + name + '/' + tail);
                    error.code = 'ERR_PACKAGE_PATH_NOT_EXPORTED';
                    throw error;
                }
                if (!target.startsWith('./') || /[\\:%\0]/.test(target) ||
                    target.slice(2).split('/').some(part => !part || ['.', '..', 'node_modules'].includes(part))) {
                    const error = Error('Invalid package target for ' + name);
                    error.code = 'ERR_INVALID_PACKAGE_TARGET';
                    throw error;
                }
                const file = base + target.slice(1);
                if (files.has(file)) return file;
                throw Error('Missing package export: ' + file);
            }
        }
        return find(base + (tail ? '/' + tail : ''));
    }
    function resolve(id, parent) {
        if (typeof id !== 'string' || !id || /[\\:\0]/.test(id) || id.startsWith('/')) return;
        let dir = directory(parent);
        if (/^\.\.?($|\/)/.test(id)) return find(normalize(dir + id));
        if (id.split('/').some(part => !part || part === '.' || part === '..')) return;
        const parts = id.split('/');
        const name = parts.splice(0, id.startsWith('@') ? 2 : 1).join('/');
        const tail = parts.join('/');
        for (;;) {
            if (!dir.endsWith('node_modules/')) {
                const found = packageFile(dir + 'node_modules/', name, tail);
                if (found) return found;
            }
            if (!dir) return;
            dir = directory(dir.slice(0, -1));
        }
    }
    function loader(parent) {
        return function require(id) {
            if (id === 'path' || id.startsWith('node:')) return builtin(id);
            const key = resolve(id, parent);
            if (!key) return builtin(id);
            if (cache.has(key)) return cache.get(key).exports;
            const module = {exports: {}, filename: key, loaded: false};
            cache.set(key, module);
            try {
                if (key.endsWith('.json')) {
                    module.exports = JSON.parse(files.get(key));
                } else {
                    const factory = compile(key);
                    if (!factory) throw SyntaxError('Invalid CommonJS module: ' + key);
                    factory.call(module.exports, module.exports, loader(key), module, key, directory(key).slice(0, -1) || '.');
                }
                module.loaded = true;
                return module.exports;
            } catch (error) {
                cache.delete(key);
                throw error;
            }
        };
    }
    return loader;
}

async function main() {
    if (process.argv[1] && process.versions.node.split('.')[0] !== process.argv[1]) {
        throw Error('Configured Node executable does not match node_version ' + process.argv[1]);
    }
    const [name, scripts, modules, convars, version, sources, connection, natives = []] = JSON.parse(read());
    const library = typeof initLibrary === "function";
    const core = typeof initOx === "function";
    const phone = typeof initPhone === "function";
    const context = vm.createContext({ resourceName: name }, {
        codeGeneration: { strings: false, wasm: false },
        microtaskMode: core || library ? undefined : 'afterEvaluate'
    });
    function run(source, filename = 'resource-host') {
        return vm.runInContext(source, context, { filename, timeout: 500 });
    }
    context.bridge = bridge;
    context.pump = core || phone;
    context.settings = JSON.stringify([convars, version, natives]);
    run(`
        const host = ((invoke) => {
            delete globalThis.bridge;
            const keepAlive = pump;
            delete globalThis.pump;
            const commands = [];
            const [convars, version, natives] = JSON.parse(settings);
            delete globalThis.settings;
            const registeredExports = new Map();
            const databaseCallbacks = new Map();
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
                const result = invoke(stringify(args));
                if (typeof result !== 'string') throw Error('Node bridge failure');
                return parse(result);
            }
            function callResult(...args) {
                const result = call(...args);
                if (Object.hasOwn(result, 'error')) throw Error(result.error);
                return result.value;
            }
            function callExport(resource, key, args) {
                const [query, parameters, third] = args;
                const short = typeof parameters === 'function';
                const callback = short ? parameters : third;
                if (resource !== 'oxmysql' || typeof callback !== 'function') {
                    return callResult('export', resource, key, args.length, args) ?? null;
                }
                if (databaseCallbacks.size >= 64) throw Error('Node pending database callback limit exceeded');
                const ticket = ++nextTicket;
                databaseCallbacks.set(ticket, callback);
                try {
                    callResult('databaseCallback', key, ticket, query, short ? null : parameters);
                } catch (error) {
                    databaseCallbacks.delete(ticket);
                    throw error;
                }
            }
            const exports = new Proxy(register, {
                get: (_, resource) => typeof resource === 'string' ? new Proxy(Object.create(null), {
                    get: (_, key) => typeof key === 'string' && key !== 'then'
                        ? (...args) => callExport(resource, key, args)
                        : undefined
                }) : undefined
            });
            const path = { sep: String.fromCharCode(92), delimiter: ':' };
            for (const key of ['basename', 'dirname', 'extname', 'join', 'normalize', 'isAbsolute', 'parse']) {
                path[key] = (...args) => call('path', key, ...args);
            }
            let active = false;
            const name = resourceName;
            const listeners = new Map();
            const timers = new Map();
            const messages = [];
            let messageLength = 0;
            let state = 'starting';
            let id = 0;
            function on(event, handler) {
                if (!listeners.has(event)) listeners.set(event, new Set());
                listeners.get(event).add(handler);
                return handler;
            }
            function emit(event, ...args) {
                if (active) call('emit', event, ...args);
                for (const handler of [...(listeners.get(event) || [])]) handler(...args);
            }
            function schedule(fn, delay, repeat, args) {
                const interval = Math.max(0, Number(delay) || 0);
                timers.set(++id, { fn, interval, repeat, args, due: Date.now() + interval });
                return id;
            }
            function log(level, args) {
                if (messages.length >= 100 || messageLength >= 32768) return;
                const message = args.join(' ').slice(0, 4096);
                messageLength += message.length;
                messages.push([level, '[' + name + '] ' + message]);
            }
            const cancel = key => timers.delete(key);
            Object.assign(globalThis, {
                module: { exports: {} },
                require(module) {
                    if (module === 'path' || module === 'node:path') return path;
                    throw Error('Unsupported Node module: ' + module);
                },
                RegisterCommand(command, handler, restricted = false) {
                    if (active || typeof command !== 'string' || typeof handler !== 'function' || commands.length >= 256)
                        throw Error('Invalid startup command registration');
                    commands.push([command, !!restricted, handler]);
                },
                global: globalThis,
                GetConvar: (key, fallback) => Object.hasOwn(convars, key) ? convars[key] : fallback,
                GetConvarInt: (key, fallback) => Object.hasOwn(convars, key) ? parseInt(convars[key], 10) || 0 : fallback,
                exports,
                MumbleIsPlayerMuted: id => call('muted', id),
                MumbleSetPlayerMuted: (id, value) => call('mute', id, value),
                GlobalState: new Proxy(Object.create(null), {
                    get(_, key) {
                        if (typeof key !== 'string') return undefined;
                        if (key === 'set') return (field, value, replicate) => callResult('globalSet', field, value, replicate);
                        return callResult('globalGet', key);
                    },
                    set(_, key, value) {
                        callResult('globalSet', key, value, true);
                        return true;
                    }
                }),
                Player: id => ({ state: new Proxy({}, {
                    get: (_, key) => key === 'set'
                        ? (field, value, replicate) => call('set', id, field, value, replicate)
                        : call('get', id, key),
                    set: (_, key, value) => { call('set', id, key, value); return true; }
                }) }),
                console: {
                    log: (...args) => log('info', args),
                    info: (...args) => log('info', args),
                    warn: (...args) => log('warn', args),
                    error: (...args) => log('error', args)
                },
                GetCurrentResourceName: () => name,
                GetGameName: () => "fxserver",
                GetResourceState: target => target === name ? state : callResult('native', 'GetResourceState', null, 1, [target]) ?? 'missing',
                IsDuplicityVersion: () => true,
                on, emit, AddEventHandler: on, TriggerEvent: emit,
                onNet(event, fn) {
                    if (active || typeof event !== 'string' || typeof fn !== 'function' || network.length >= 256)
                        throw Error('Invalid startup network event');
                    network.push([event, fn]);
                },
                emitNet: (...args) => call('client', ...args),
                IsPlayerAceAllowed: (...args) => call('ace', ...args),
                setTick: fn => schedule(fn, 0, true, []),
                setImmediate: (fn, ...args) => schedule(fn, 0, false, args),
                setInterval: (fn, delay, ...args) => schedule(fn, delay, true, args),
                setTimeout: (fn, delay, ...args) => schedule(fn, delay, false, args),
                clearTick: cancel, clearImmediate: cancel, clearTimeout: cancel, clearInterval: cancel
            });
            const hashes = new Set(natives.map(([hash]) => hash));
            const markers = Object.create(null);
            const citizen = Object.create(null);
            for (const [suffix, mode] of Object.entries({
                Integer: 'integer', Long: 'long', Float: 'float', String: 'string', Vector: 'vector', Object2: 'object'
            })) {
                const marker = Symbol(suffix);
                markers[marker] = mode;
                citizen['resultAs' + suffix] = () => marker;
            }
            const returnAnyway = Symbol('returnResultAnyway');
            citizen.returnResultAnyway = () => returnAnyway;
            citizen.invokeNative = (hash, ...args) => {
                if (typeof hash === 'string' && !/^(?:0x)?[0-9a-f]{1,16}$/i.test(hash))
                    throw Error('Invalid Node native hash');
                if (typeof hash === 'string') hash = Number(hash.startsWith('0x') || hash.startsWith('0X') ? hash : '0x' + hash);
                if (typeof hash === 'bigint') hash = Number(hash);
                if (!Number.isSafeInteger(hash) || !hashes.has(hash)) throw Error('Unsupported Node native: ' + hash);
                const values = [];
                let result = null;
                for (const arg of args) {
                    if (arg === returnAnyway) continue;
                    if (typeof arg === 'symbol' && Object.hasOwn(markers, arg)) result = markers[arg];
                    else values.push(arg);
                }
                return callResult('native', hash, result, values.length, values);
            };
            citizen.invokeNativeByHash = (high, low, ...args) => {
                if (!Number.isInteger(high) || !Number.isInteger(low)) throw Error('Invalid Node native hash');
                return citizen.invokeNative((BigInt(high >>> 0) << 32n) | BigInt(low >>> 0), ...args);
            };
            globalThis.Citizen = Object.freeze(citizen);
            for (const [, native, result] of natives) {
                if (Object.hasOwn(globalThis, native)) continue;
                globalThis[native] = (...args) => {
                    const value = callResult('native', native, null, args.length, args);
                    return result === 'void' ? undefined : value;
                };
            }
            return {
                now: () => call('now'),
                start() {
                    emit('onResourceStart', name);
                    state = 'started';
                    emit('onServerResourceStart', name);
                },
                dropped(id, reason) {
                    globalThis.source = id;
                    try { for (const fn of listeners.get('playerDropped') || []) fn(reason); }
                    finally { delete globalThis.source; }
                },
                stop() { active = false; emit('onResourceStop', name); },
                ready() {
                    if (response.tick) {
                        pending -= completed.length;
                        response = completed.splice(0);
                    }
                    const registered = active ? response : {
                        commands: commands.map(([key, restricted]) => [key, restricted]),
                        exports: [...registeredExports.keys()],
                        events: network.map(([event]) => event)
                    };
                    response = {};
                    active = true;
                    return stringify(['ready', registered, keepAlive || timers.size > 0 || completed.length > 0, this.flush()]);
                },
                command(input) {
                    const [index, source, args, raw] = parse(input);
                    if (typeof index === 'object' && index?.state) {
                        stateHandlers.get(index.state)(...source);
                    } else if (typeof index === 'object' && index?.database) {
                        const callback = databaseCallbacks.get(index.database);
                        databaseCallbacks.delete(index.database);
                        callback?.(source, args);
                    } else if (index === 0) {
                        this.dropped(source, args);
                    } else if (typeof index === 'string') {
                        try {
                            if (pending >= 64) throw Error('Node pending export limit exceeded');
                            const value = registeredExports.get(index)(...source);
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
                    messageLength = 0;
                    return messages.splice(0);
                },
                tick() {
                    response = { tick: true };
                    const now = Date.now();
                    for (const [key, timer] of [...timers]) {
                        if (timer.due > now || !timers.has(key)) continue;
                        if (timer.repeat) timer.due = now + timer.interval;
                        else timers.delete(key);
                        timer.fn(...timer.args);
                    }
                }
            };
        })(bridge);
    `);
    if (modules) run('(' + isolatedModules.toString() + ')()');
    if (phone) initPhone(context);
    if (!library && Object.keys(sources).length) {
        const loader = run('(' + commonJS.toString() + ')');
        context.loadModule = loader(Object.entries(sources), key => {
            if (typeof key !== 'string' || !Object.hasOwn(sources, key)) return null;
            try {
                return vm.compileFunction(sources[key], ['exports', 'require', 'module', '__filename', '__dirname'],
                    { parsingContext: context, filename: key });
            } catch {
                return null;
            }
        });
    }
    const prepare = core && initOx(context, connection, bridge);
    if (library) await initLibrary(context, sources, run);
    else for (const [filename, source] of scripts) {
        if (context.loadModule) {
            const parent = phone ? '' : filename.replaceAll('\\', '/');
            run('globalThis.require = loadModule(' + JSON.stringify(parent) + ')');
        }
        run(source, filename);
    }
    if (core) await prepare();
    run('host.start()');
    for (;;) {
        if (core || library || phone) await new Promise(resolve => setImmediate(resolve));
        const ready = run('host.ready()');
        if (typeof ready !== 'string') throw Error('Invalid response');
        write(ready);
        const input = read();
        if (input === null) break;
        context.input = input;
        run(input.trim() === 'null' ? 'host.tick()' : 'host.command(input)');
    }
    run('host.stop()');
    for (const [level, message] of run('host.flush()')) {
        if (level === 'error') console.error('[ERROR] %s', message);
        if (level === 'warn') console.error('[WARN] %s', message);
        if (level === 'info') console.error('%s', message);
    }
}
main();
function isolatedModules() {
    const original = require;
    function denied() {
        const error = Error('Operation denied by isolated Node host');
        error.code = 'ERR_ACCESS_DENIED';
        throw error;
    }
    class EventEmitter {
        #listeners = new Map();
        on(key, fn) {
            const list = this.#listeners.get(key) || [];
            list.push(fn);
            this.#listeners.set(key, list);
            return this;
        }
        once(key, fn) {
            const once = (...args) => {
                this.removeListener(key, once);
                fn.apply(this, args);
            };
            return this.on(key, once);
        }
        removeListener(key, fn) {
            const list = this.#listeners.get(key) || [];
            const index = list.lastIndexOf(fn);
            if (index >= 0) list.splice(index, 1);
            return this;
        }
        emit(key, ...args) {
            const list = [...(this.#listeners.get(key) || [])];
            if (key === 'error' && !list.length) throw args[0];
            for (const fn of list) fn.apply(this, args);
            return list.length !== 0;
        }
    }
    class Buffer extends Uint8Array {
        static from(data, encoding = 'utf8') {
            if (typeof data !== 'string') return new Buffer(data);
            if (!/^utf-?8$/i.test(encoding)) return denied();
            return new Buffer([...unescape(encodeURIComponent(data))].map(c => c.charCodeAt(0)));
        }
        static alloc(size, fill = 0) { return new Buffer(size).fill(fill); }
        static allocUnsafe(size) { return new Buffer(size); }
        static isBuffer(value) { return value instanceof Buffer; }
    }
    const process = Object.freeze({
        env: Object.freeze(Object.create(null)),
        nextTick: (fn, ...args) => Promise.resolve().then(() => fn(...args))
    });
    const modules = new Map(Object.entries({
        perf_hooks: { performance: { now: host.now } },
        process, buffer: { Buffer }, events: Object.assign(EventEmitter, { EventEmitter }),
        timers: { setTimeout, clearTimeout, setInterval, clearInterval },
        net: { connect: denied, createConnection: denied },
        tls: { connect: denied, createSecureContext: denied },
        fs: { promises: { stat: denied }, createReadStream: denied, readFile: denied, readFileSync: denied, stat: denied },
        http: { request: denied }, https: { request: denied },
        stream: { Readable: denied, pipeline: denied, PassThrough: denied },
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
        process, Buffer, URLSearchParams: denied,
        require(id) {
            const module = modules.get(id.replace(/^node:/, ''));
            return module || original(id);
        }
    });
}
