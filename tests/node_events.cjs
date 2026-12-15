const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync('src/scripting/node.js', 'utf8');
const sandbox = {host: {now: Date.now}, require: () => { throw Error('unexpected module'); }, ...require('node:timers')};
vm.runInNewContext(source.slice(source.indexOf('function isolatedModules()')) + '\nisolatedModules();', sandbox);
const Local = sandbox.require('node:events');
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
