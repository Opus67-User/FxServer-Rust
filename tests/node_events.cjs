const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync('src/scripting/node.js', 'utf8');
const emitterSource = source.slice(source.indexOf('function createEvents()'));
const Local = vm.runInNewContext(emitterSource + '\ncreateEvents()');
function probe(Emitter) {
    const emitter = new Emitter();
    const seen = [];
    const fn = n => seen.push(n);
    emitter.once('x', fn).addListener('x', fn).once('x', fn);
    emitter.off('x', fn);
    assert.equal(emitter.listenerCount('x', fn), 2);
    assert.equal(emitter.listeners('x')[0], fn);
    emitter.emit('x', 1);
    emitter.emit('x', 2);
    emitter.removeAllListeners();
    assert.equal(emitter.eventNames().length, 0);
    emitter.once('x', fn).off('x', fn);
    assert.equal(emitter.emit('x', 3), false);
    return seen;
}
assert.deepEqual(probe(Local), probe(require('node:events')));

const start = source.indexOf('const host = ((invoke)');
const end = source.indexOf('})(bridge);', start) + '})(bridge);'.length;
const host = source.slice(start, end).replace('${createEvents}', emitterSource);
const hex = '92c40300ff4107';
for (const isolated of [true, false]) {
    let registrations = 0;
    const logs = [];
    const context = vm.createContext({
        resourceName: 'probe', managed: false, pump: () => false,
        bridge(input, messages) {
            if (messages) logs.push(...JSON.parse(messages));
            const [op, key, value, first] = JSON.parse(input);
            if (op === 'names') return '["GetResourceState"]';
            if (op === 'listen') {
                assert.deepEqual([key, value, first], ['probe:raw11', false, true]);
                registrations++;
            } else if (op === 'pack') {
                assert.deepEqual([key, value], [['00ff41', 7], [[1]]]);
                return JSON.stringify(hex);
            } else if (op === 'emitPacked') {
                assert.equal(value, hex);
                context.dispatch(JSON.stringify([{event: key, payload: value}, '', [], []]));
            } else if (op === 'unpack') {
                assert.equal(key, hex);
                return '[["00ff41",7],[[1]]]';
            } else assert.fail(op);
            return 'null';
        }
    });
    if (isolated) vm.runInContext(emitterSource, context);
    vm.runInContext(host + '\nglobalThis.dispatch = input => host.command(input)', context);
    const result = vm.runInContext(`
        const seen = [];
        const emitter = setMaxRawEventListeners(1);
        const raw = label => (bytes, sender) => seen.push([label, Array.from(bytes), sender, source]);
        const alias = addRawEventListener === addRawEventHandler;
        const first = addRawEventListener('probe:raw11', raw('a'));
        const second = addRawEventHandler('probe:raw11', raw('b'));
        on('probe:raw11', (bytes, n) => seen.push(['decoded', Array.from(new Uint8Array(bytes)), n, source]));
        emit('probe:raw11', Uint8Array.of(0, 255, 65).buffer, 7);
        JSON.stringify([alias, first === emitter, second === emitter, seen]);
    `, context);
    const bytes = Array.from(Buffer.from(hex, 'hex'));
    assert.equal(registrations, 1);
    assert.deepEqual(JSON.parse(result), [true, true, true, [
        ['a', bytes, '', ''], ['b', bytes, '', ''], ['decoded', [0, 255, 65], 7, '']
    ]]);
    assert.deepEqual(logs, [['warn', '[probe] MaxListenersExceededWarning probe:raw11']]);
}
