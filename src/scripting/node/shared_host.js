'use strict';
const { Worker } = require('node:worker_threads');
const fs = require('node:fs');
const addon = { exports: {} };
process.dlopen(addon, process.env.FXSERVER_NODE_FUNCTIONS);
process.permission.drop('addon');
const lock = new Int32Array(new SharedArrayBuffer(4));
const workers = new Map();
let program;
function start({ id, input, output, folder, options, flags, memory }) {
    const [asynchronous, blocking, answers] = [...input, output].map(handle => addon.exports.openHandle(handle));
    const worker = new Worker(THREAD, {
        eval: true,
        workerData: { program, lock, folder, options, asynchronous, input: blocking, output: answers },
        execArgv: flags,
        resourceLimits: { maxOldGenerationSizeMb: memory }
    });
    workers.set(id, worker);
    worker.on('error', error => {
        try { fs.writeSync(answers, `${error?.stack ?? error}\n`); } catch {}
    });
    worker.on('exit', () => {
        workers.delete(id);
        fs.closeSync(answers);
        fs.closeSync(blocking);
    });
}
let pending = '';
process.stdin.setEncoding('utf8').on('data', text => {
    const lines = (pending + text).split('\n');
    pending = lines.pop();
    for (const line of lines) {
        const message = JSON.parse(line);
        if (message.program) program = message.program;
        else if (message.stop) workers.get(message.stop)?.terminate();
        else start(message);
    }
}).on('end', () => process.exit());
