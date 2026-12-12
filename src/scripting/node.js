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
function commonJS(entries) {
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
            const {main, type, exports} = JSON.parse(info);
            if (type === 'module' || exports !== undefined) throw Error('Unsupported package metadata: ' + base);
            if (typeof main === 'string') {
                const entry = normalize(base + '/' + main);
                const found = fileAt(entry) || fileAt(entry + '/index');
                if (found) return found;
            }
        }
        return fileAt(base + '/index');
    }
    function resolve(id, parent) {
        if (typeof id !== 'string' || !id || /[\\:\0]/.test(id) || id.startsWith('/')) return;
        let dir = directory(parent);
        if (/^\.\.?($|\/)/.test(id)) return find(normalize(dir + id));
        if (id.split('/').some(part => !part || part === '.' || part === '..')) return;
        for (;;) {
            if (!dir.endsWith('node_modules/')) {
                const found = find(dir + 'node_modules/' + id);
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
                const source = files.get(key);
                if (typeof source === 'string') module.exports = JSON.parse(source);
                else source.call(module.exports, module.exports, loader(key), module, key, directory(key).slice(0, -1) || '.');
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

function main() {
    const [name, scripts, modules, convars, version, sources] = JSON.parse(read());
    const context = vm.createContext({ resourceName: name }, {
        codeGeneration: { strings: false, wasm: false },
        microtaskMode: 'afterEvaluate'
    });
    function run(source, filename = 'resource-host') {
        return vm.runInContext(source, context, { filename, timeout: 500 });
    }
    context.bridge = bridge;
    context.settings = JSON.stringify([convars, version]);
    run(`
        const host = ((invoke) => {
            delete globalThis.bridge;
            const commands = [];
            const [convars, version] = JSON.parse(settings);
            delete globalThis.settings;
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
                const result = invoke(stringify(args));
                if (typeof result !== 'string') throw Error('Node bridge failure');
                return parse(result);
            }
            const path = { sep: String.fromCharCode(92), delimiter: ':' };
            for (const key of ['basename', 'dirname', 'extname', 'join', 'normalize', 'isAbsolute', 'parse']) {
                path[key] = (...args) => call('path', key, ...args);
            }
            let active = false;
            const name = resourceName;
            const listeners = new Map();
            const timers = new Map();
            const messages = [];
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
            function log(...args) {
                if (messages.length < 100) messages.push(args.join(' ').slice(0, 4096));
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
                GetResourceMetadata: (target, key, index) => target === name && key === 'version' && index === 0 ? version : null,
                exports: Object.defineProperty(register, name, { value: new Proxy({}, {
                    get: (_, key) => (...args) => call('export', key, ...args)
                }) }),
                MumbleIsPlayerMuted: id => call('muted', id),
                MumbleSetPlayerMuted: (id, value) => call('mute', id, value),
                Player: id => ({ state: new Proxy({}, {
                    get: (_, key) => call('get', id, key),
                    set: (_, key, value) => { call('set', id, key, value); return true; }
                }) }),
                console: { log, info: log, warn: log, error: log },
                GetCurrentResourceName: () => name,
                GetResourceState: target => target === name ? state : 'missing',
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
                setInterval: (fn, delay, ...args) => schedule(fn, delay, true, args),
                setTimeout: (fn, delay, ...args) => schedule(fn, delay, false, args),
                clearTick: cancel, clearTimeout: cancel, clearInterval: cancel
            });
            return {
                now: () => call('now'),
                start() {
                    emit('onResourceStart', name);
                    state = 'started';
                    emit('onServerResourceStart', name);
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
                    return stringify(['ready', registered, timers.size > 0 || completed.length > 0]);
                },
                command(input) {
                    const [index, source, args, raw] = parse(input);
                    if (typeof index === 'string') {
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
                flush() { return messages.splice(0).join('\\n'); },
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
    function flush() {
        const output = run('host.flush()');
        if (typeof output === 'string' && output) console.error('[%s] %s', name, output);
    }
    if (modules) run('(' + isolatedModules.toString() + ')()');
    if (Object.keys(sources).length) {
        const entries = Object.entries(sources).map(([key, source]) => {
            if (key.endsWith('.json')) return [key, source];
            const factory = vm.compileFunction(source, ['exports', 'require', 'module', '__filename', '__dirname'],
                { parsingContext: context, filename: key });
            return [key, factory];
        });
        const loader = run('(' + commonJS.toString() + ')');
        context.loadModule = loader(entries);
    }
    for (const [filename, source] of scripts) {
        if (context.loadModule) run('globalThis.require = loadModule(' + JSON.stringify(filename.replaceAll('\\', '/')) + ')');
        run(source, filename);
    }
    run('host.start()');
    for (;;) {
        flush();
        const ready = run('host.ready()');
        if (typeof ready !== 'string') throw Error('Invalid response');
        write(ready);
        const input = read();
        if (input === null) break;
        context.input = input;
        run(input.trim() === 'null' ? 'host.tick()' : 'host.command(input)');
    }
    run('host.stop()');
    flush();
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
