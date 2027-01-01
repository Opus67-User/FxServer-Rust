'use strict';
const readHost = require('node:fs').readSync;
function readText(length) {
    const bytes = Buffer.alloc(length);
    for (let offset = 0; offset < length;) {
        const n = readHost(0, bytes, offset, length - offset);
        if (!n) throw Error('Incomplete Node resource host');
        offset += n;
    }
    return bytes.toString('utf8');
}
const program = readText(Number(process.argv.splice(1, 1)[0]));
const link = {
    input: process.platform === 'linux' ? require('node:fs').openSync('/proc/self/fd/0') : 0,
    output: 1,
    options: process.argv.splice(1),
    incoming(data, end) {
        if (process.platform !== 'win32') return process.stdin.on('data', data).on('end', end);
        const chunk = Buffer.alloc(65536);
        const onread = { buffer: chunk, callback: length => { data(chunk.subarray(0, length)); } };
        new (require('node:net').Socket)({ fd: 0, readable: true, writable: false, onread }).on('end', end).resume();
    },
    exclusive: run => run(),
    exit() { process.kill(process.pid, 'SIGKILL'); }
};
require('node:vm').compileFunction(program, ['require', 'link'], { filename: 'fxserver-node' })(require, link);
