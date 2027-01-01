'use strict';
const { workerData: data } = require('node:worker_threads');
const { format } = require('node:util');
const fs = require('node:fs');
process.cwd = () => data.folder;
console.error = (...values) => {
    try { fs.writeSync(data.output, format(...values) + '\n'); } catch {}
};
const link = {
    input: data.input,
    output: data.output,
    options: data.options,
    incoming: () => new (require('node:net').Socket)({ fd: data.asynchronous, readable: true, writable: false }),
    exclusive(run) {
        while (Atomics.compareExchange(data.lock, 0, 0, 1)) Atomics.wait(data.lock, 0, 1);
        try {
            return run();
        } finally {
            Atomics.store(data.lock, 0, 0);
            Atomics.notify(data.lock, 0, 1);
        }
    },
    exit: code => process.reallyExit(code)
};
const { program } = data;
data.program = undefined;
require('node:vm').compileFunction(program, ['require', 'link'], { filename: 'fxserver-node' })(require, link);
