'use strict';
const readHost = require('node:fs').readSync;
const program = Buffer.alloc(Number(process.argv.splice(1, 1)[0]));
for (let offset = 0; offset < program.length;) {
    const n = readHost(0, program, offset, program.length - offset);
    if (!n) throw Error('Incomplete Node resource host');
    offset += n;
}
new Function('require', program.toString('utf8'))(require);
