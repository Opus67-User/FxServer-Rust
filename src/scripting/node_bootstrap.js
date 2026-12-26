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
require('node:vm').compileFunction(program, ['require', 'readText'], { filename: 'fxserver-node' })(require, readText);
