'use strict';

const resource = 'vMenu.Enhanced';
const sender = Buffer.from(resource).toString('base64') + ':';
const namespace = resource + ':NetBridge:';
const handlers = new Map();
const replies = [];
let queued = 0;
let ready = false;

function encodeString(text) {
    const data = Buffer.from(text);
    const length = [];
    let n = data.length;
    while (n >= 128) {
        length.push((n & 127) | 128);
        n >>>= 7;
    }
    length.push(n);
    return Buffer.concat([Buffer.from(length), data]);
}

function emit(name, ...args) {
    if (!name.startsWith(namespace)) throw Error('Unexpected vMenu event');
    const parts = [encodeString(name), Buffer.from([args.length])];
    for (const arg of args) {
        if (typeof arg === 'string') {
            parts.push(Buffer.from([1]), encodeString(arg));
        } else if (Number.isSafeInteger(arg)) {
            const field = Buffer.alloc(5);
            field[0] = 2;
            field.writeInt32LE(arg, 1);
            parts.push(field);
        } else {
            throw Error('Invalid vMenu event value');
        }
    }
    const frame = sender + Buffer.concat(parts).toString('base64');
    if (frame.length > 65536 || queued + frame.length > 262144) throw Error('vMenu reply limit exceeded');
    replies.push(frame);
    queued += frame.length;
}

function deliver(frame) {
    if (!frame.startsWith(sender)) return;
    const bytes = Buffer.from(frame.slice(sender.length), 'base64');
    let offset = 0;
    function text() {
        let length = 0;
        for (let shift = 0; shift <= 21; shift += 7) {
            const next = bytes.readUInt8(offset++);
            length |= (next & 127) << shift;
            if (next < 128) {
                if (offset + length > bytes.length) throw Error('Truncated vMenu string');
                const value = bytes.toString('utf8', offset, offset + length);
                offset += length;
                return value;
            }
        }
        throw Error('Invalid vMenu length');
    }
    const name = text();
    if (!name.startsWith(namespace) || !handlers.has(name)) return;
    const count = bytes.readUInt8(offset++);
    const args = [];
    for (let i = 0; i < count; i++) {
        const tag = bytes.readUInt8(offset++);
        if (tag === 1) args.push(text());
        else if (tag === 2) {
            args.push(bytes.readInt32LE(offset));
            offset += 4;
        } else throw Error('Invalid vMenu argument');
    }
    if (offset !== bytes.length) throw Error('Trailing vMenu event data');
    handlers.get(name)(...args);
}

const lines = require('node:readline').createInterface({input: process.stdin});
lines.on('line', line => {
    if (!ready) {
        const run = new Function('require', 'GetCurrentResourceName', 'GetInvokingResource', 'on', 'emit', JSON.parse(line));
        run(require, () => resource, () => resource, (name, fn) => handlers.set(name, fn), emit);
        if (!handlers.has(namespace + 'Hello')) throw Error('Missing vMenu handshake');
        ready = true;
        process.stdout.write('\x01ready\n');
        return;
    }
    if (line !== '-') for (const frame of line.split(',')) deliver(frame);
    const batch = [];
    let size = 0;
    while (replies.length && size + replies[0].length + Number(batch.length > 0) <= 65536) {
        const frame = replies.shift();
        size += frame.length + Number(batch.length > 0);
        queued -= frame.length;
        batch.push(frame);
    }
    process.stdout.write('\x01' + batch.join(',') + '\n');
});
lines.on('close', () => handlers.get('onResourceStop')?.(resource));
