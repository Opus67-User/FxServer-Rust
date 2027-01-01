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
    incoming: () => process.stdin,
    exclusive: run => run(),
    exit() { process.kill(process.pid, 'SIGKILL'); }
};
require('node:vm').compileFunction(program, ['require', 'link'], { filename: 'fxserver-node' })(require, link);
