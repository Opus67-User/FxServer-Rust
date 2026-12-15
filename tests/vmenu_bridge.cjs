'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const crypto = require('node:crypto');
const { spawn } = require('node:child_process');
const readline = require('node:readline');
const { once } = require('node:events');
const { setTimeout: wait } = require('node:timers/promises');
const source = fs.readFileSync(process.argv[2], 'utf8');
assert.equal(crypto.createHash('sha256').update(source).digest('hex'),
    '6887daeaaf269603e8dc9ee6989458f3642d75bd9f6f49476807d60eaed81840');
const name = 'vMenu.Enhanced';
const sender = Buffer.from(name).toString('base64') + ':';
const namespace = name + ':NetBridge:';
function text(s) {
    const data = Buffer.from(s);
    const n = data.length;
    assert(n < 16384);
    return Buffer.concat([Buffer.from(n < 128 ? [n] : [(n & 127) | 128, n >> 7]), data]);
}
function packet(event, ...args) {
    const values = args.map(arg => typeof arg === 'string'
        ? Buffer.concat([Buffer.from([1]), text(arg)]) : Buffer.from([2, arg, 0, 0, 0]));
    return sender + Buffer.concat([text(event), Buffer.from([args.length]), ...values]).toString('base64');
}
async function main() {
    const service = http.createServer((req, res) => res.end('local probe'));
    service.on('upgrade', (req, socket) => {
        const accept = crypto.createHash('sha1')
            .update(req.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
        socket.write(['HTTP/1.1 101 Switching Protocols', 'Upgrade: websocket', 'Connection: Upgrade',
            'Sec-WebSocket-Accept: ' + accept, '', ''].join('\r\n'));
        let data = Buffer.alloc(0);
        socket.on('data', chunk => {
            data = Buffer.concat([data, chunk]);
            if (data.length < 6) return;
            const size = data[1] & 127;
            if (data.length < 6 + size) return;
            if (data[0] === 0x88) return socket.end(Buffer.from([0x88, 0]));
            const payload = data.subarray(6, 6 + size);
            for (let i = 0; i < size; i++) payload[i] ^= data[2 + (i % 4)];
            socket.write(Buffer.concat([Buffer.from([0x81, size]), payload]));
            data = data.subarray(6 + size);
        });
    });
    const runner = fs.readFileSync('src/scripting/vmenu_bridge.js');
    const child = spawn(process.execPath, ['--permission', '--allow-net', '--disable-warning=ExperimentalWarning',
        '--no-addons', '-e', fs.readFileSync('src/scripting/node_bootstrap.js', 'utf8'), String(runner.length)],
        {env: {SystemRoot: process.env.SystemRoot}, windowsHide: true, stdio: ['pipe', 'pipe', 'inherit']});
    const lines = readline.createInterface({input: child.stdout})[Symbol.asyncIterator]();
    const timeout = setTimeout(() => child.kill(), 10000);
    async function send(line) {
        child.stdin.write(line + '\n');
        const next = await lines.next();
        assert(!next.done);
        return next.value;
    }
    async function receive(line) {
        for (let i = 0; i < 100; i++) {
            const result = await send(i ? '-' : line);
            if (result) {
                assert(result.startsWith(sender));
                return Buffer.from(result.slice(sender.length), 'base64');
            }
            await wait(10);
        }
        throw Error('Bridge reply missing');
    }
    try {
        child.stdin.write(runner);
        assert.equal(await send(JSON.stringify(source)), 'ready');
        const dh = crypto.getDiffieHellman('modp14');
        dh.generateKeys();
        const hello = packet(namespace + 'Hello', dh.getPublicKey('hex'));
        assert.equal(await send('b3RoZXI=:' + hello.slice(sender.length)), '');
        const reply = await receive(hello);
        const header = Buffer.concat([text(namespace + 'HelloBack'), Buffer.from([1, 1])]);
        assert(reply.subarray(0, header.length).equals(header));
        const secret = dh.computeSecret(reply.subarray(header.length + 2).toString(), 'hex').toString('hex').replace(/^0+/, '');
        const prefix = namespace + crypto.createHash('sha256').update(secret).digest('hex').slice(0, 32) + ':';
        service.listen(0, '127.0.0.1');
        await once(service, 'listening');
        const request = {method: 'GET', url: 'http://127.0.0.1:' + service.address().port, timeoutMs: 2000};
        const response = await receive(packet(prefix + 'Http', 7, JSON.stringify(request)));
        assert.equal(sender + response.toString('base64'), packet(prefix + 'HttpDone', 7,
            JSON.stringify({status: 200, body: 'local probe', retryAfter: null})));
        const ws = 'ws://127.0.0.1:' + service.address().port;
        const opened = await receive(packet(prefix + 'WsOpen', 8, ws, '{}'));
        assert.equal(sender + opened.toString('base64'), packet(prefix + 'WsOpened', 8));
        const echo = await receive(packet(prefix + 'WsSend', 8, 'local echo'));
        assert.equal(sender + echo.toString('base64'), packet(prefix + 'WsMessage', 8, 'local echo'));
        const closed = await receive(packet(prefix + 'WsClose', 8));
        assert(closed.subarray(0, text(prefix + 'WsClosed').length).equals(text(prefix + 'WsClosed')));
        console.log('vMenu 1.0.22 handshake, sender filtering, loopback HTTP and WebSocket echo passed');
    } finally {
        clearTimeout(timeout);
        service.close();
        child.kill();
    }
}
main().catch(error => { console.error(error.message); process.exitCode = 1; });
