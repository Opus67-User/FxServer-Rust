'use strict';

const vm = require('node:vm');
const lines = require('node:readline').createInterface({ input: process.stdin });

lines.once('line', input => {
    const [name, scripts] = JSON.parse(input);
    const context = vm.createContext({ resourceName: name }, {
        codeGeneration: { strings: false, wasm: false },
        microtaskMode: 'afterEvaluate'
    });
    function run(source, filename = 'resource-host') {
        return vm.runInContext(source, context, { filename, timeout: 500 });
    }
    run(`
        const host = (() => {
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
                stop() { emit('onResourceStop', name); },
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
        })();
    `);
    function flush() {
        const output = run('host.flush()');
        if (typeof output === 'string' && output) console.error('[%s] %s', name, output);
    }
    for (const [filename, source] of scripts) run(source, filename);
    run('host.start()');
    flush();
    const clock = setInterval(() => {
        run('host.tick()');
        flush();
    }, 16);
    lines.once('close', () => {
        clearInterval(clock);
        run('host.stop()');
        flush();
    });
    process.stdout.write('1');
});
