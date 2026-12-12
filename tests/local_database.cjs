'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync(require.resolve('../src/scripting/local_database.js'), 'utf8');
const parse = vm.runInNewContext(source + '\nlocalDatabase', { URL });
for (const input of [
    'mysql://test@localhost:33197/example?charset=utf8mb4',
    'Server=localhost;Port=33197;User Id=test;Password=;Initial Catalog=example',
    'mysql://test:@127.0.0.1:33197/example'
]) {
    assert.deepEqual({ ...parse(input) }, { user: 'test', password: '', database: 'example', port: 33197 });
}
assert.equal(parse('mysql://test:a%23b@localhost/example').password, 'a#b');
for (const input of [
    'mysql://test@remote/example', 'server=remote;user=test;database=example',
    'mysql://test@localhost/db?socketPath=x', 'mysql://test@localhost:0/db',
    'mysql://localhost/db', 'mysql://test@localhost/', 'mysql://test@localhost/db#test'
]) assert.throws(() => parse(input));
