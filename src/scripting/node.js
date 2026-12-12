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
function main() {
    const [name, scripts] = JSON.parse(read());
    const context = vm.createContext({ resourceName: name }, {
        codeGeneration: { strings: false, wasm: false },
        microtaskMode: 'afterEvaluate'
    });
    function run(source, filename = 'resource-host') {
        return vm.runInContext(source, context, { filename, timeout: 500 });
    }
    context.bridge = bridge;
    run(`
        const host = ((invoke) => {
            delete globalThis.bridge;
            const commands = [];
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
                exports: { [name]: new Proxy({}, {
                    get: (_, key) => (...args) => call('export', key, ...args)
                }) },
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
                setTick: fn => schedule(fn, 0, true, []),
                setInterval: (fn, delay, ...args) => schedule(fn, delay, true, args),
                setTimeout: (fn, delay, ...args) => schedule(fn, delay, false, args),
                clearTick: cancel, clearTimeout: cancel, clearInterval: cancel
            });
            return {
                start() {
                    emit('onResourceStart', name);
                    state = 'started';
                    emit('onServerResourceStart', name);
                },
                stop() { active = false; emit('onResourceStop', name); },
                ready() {
                    const registered = active ? [] : commands.map(([key, restricted]) => [key, restricted]);
                    active = true;
                    return stringify(['ready', registered, timers.size > 0]);
                },
                command(input) {
                    const [index, source, args, raw] = parse(input);
                    commands[index - 1][2](source, args, raw);
                },
                flush() { return messages.splice(0).join('\\n'); },
                tick() {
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
    for (const [filename, source] of scripts) run(source, filename);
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
