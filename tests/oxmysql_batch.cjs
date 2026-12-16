'use strict';

const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { createInterface } = require('node:readline');
const { once } = require('node:events');

const source = name => readFileSync(join(__dirname, '../src/scripting', name + '.js'), 'utf8');
const program = source('local_database') + source('oxmysql');
const driver = `
function require_promise() { return {}; }
function query(sql) {
    if (sql === 'rows') return Array.from({ length: 1000 }, () => ({ text: 'a'.repeat(500) }));
    if (sql === 'binary') return [{ data: Buffer.from([0, 255, 10]), id: 4294967296 }];
    if (sql === 'invalid') return 1n;
    if (sql === 'error') throw Error('failed\\n"query"');
    return 'é'.repeat(Math.floor(sql / 2)) + 'x'.repeat(sql % 2);
}
for (const name of ['query','single','scalar','insert','update','prepare','rawExecute','transaction','execute','fetch'])
    exports(name + '_async', query);
exports('isReady', () => true);
exports('awaitConnection', () => true);
exports('startTransaction', callback => callback(query));
`;

const benchmark = process.argv.includes('--bench');
const metrics = benchmark ? `
process.on('exit', () => {
    const { userCPUTime, systemCPUTime, maxRSS } = process.resourceUsage();
    console.error({ cpuMs: (userCPUTime + systemCPUTime) / 1000, peakKiB: maxRSS });
});
` : '';

async function test() {
    const child = spawn(process.execPath, ['-e', source('node_bootstrap') + metrics, Buffer.byteLength(program), Buffer.byteLength(driver)], { stdio: ['pipe', 'pipe', 'inherit'] });
    const exit = once(child, 'exit');
    const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
    child.stdin.write(program + driver);
    let ticket = 0;
    async function request(input, pending) {
        child.stdin.write(JSON.stringify(input) + '\n');
        const { value } = await lines.next();
        const [status, response, active, messages] = JSON.parse(value);
        assert.equal(status, 'ready');
        assert.equal(active, pending);
        assert.deepEqual(messages, []);
        return response;
    }
    async function submit(query, method = 'query') {
        assert.deepEqual(await request([method, { query }], true), { ticket: ++ticket });
        return ticket;
    }
    async function sized(bytes) {
        const overhead = JSON.stringify({ ticket: ticket + 1, value: '' }).length;
        return submit(bytes - overhead);
    }
    try {
        assert.ok((await request(['mysql://fixture@127.0.0.1/local', 'oxmysql', 'fixture.js'], false)).database);
        const limit = 512 * 1024;
        const batch = 768 * 1024;
        await sized(limit);
        await sized(batch - limit - 2);
        const first = await request(null, true);
        assert.equal(first.length, 1);
        assert.equal(Buffer.byteLength(JSON.stringify(first[0])), limit);
        assert.equal((await request(null, false))[0].ticket, 2);
        await sized(limit);
        await sized(batch - limit - 3);
        assert.equal((await request(null, false)).length, 2);
        const error = 'Invalid or oversized database result';
        const oversized = await sized(limit + 1);
        const invalid = await submit('invalid');
        const failed = await submit('error');
        assert.deepEqual(await request(null, false), [
            { ticket: oversized, error }, { ticket: invalid, error }, { ticket: failed, error: 'failed\n"query"' }
        ]);
        const binary = await submit('binary');
        const prepared = await submit('binary', 'prepare');
        const value = [{ data: [0, 255, 10], id: 4294967296 }];
        const double = ['double', [1, 'id']];
        assert.deepEqual(await request(null, false), [
            { ticket: binary, value, types: [['bytes', [1, 'data']], double] },
            { ticket: prepared, value, types: [double] }
        ]);
        const id = await submit(null, 'startTransaction');
        assert.deepEqual(await request(null, true), [{ ticket: id, opened: true }]);
        assert.deepEqual(await request(['finishTransaction', { id, commit: true }], true), {});
        assert.deepEqual(await request(null, false), [{ ticket: id, value: true }]);
        assert.deepEqual(await request(null, false), []);
        if (benchmark) {
            const rows = process.argv.includes('--rows');
            const expected = rows ? Array.from({ length: 1000 }, () => ({ text: 'a'.repeat(500) })) : 'é'.repeat(250 * 1024);
            const times = [];
            for (let i = -10; i < 100; i++) {
                const start = performance.now();
                const current = await submit(rows ? 'rows' : 500 * 1024);
                const result = await request(null, false);
                if (i >= 0) times.push(performance.now() - start);
                assert.deepEqual(result, [{ ticket: current, value: expected }]);
            }
            times.sort((a, b) => a - b);
            console.log({ medianMs: times[49], p95Ms: times[94], totalMs: times.reduce((a, b) => a + b) });
        }
    } finally {
        child.stdin.end();
        assert.equal((await exit)[0], 0);
    }
}

test();
