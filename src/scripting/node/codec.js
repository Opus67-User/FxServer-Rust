function createCodec(Buffer, isRaw, maxBytes) {
    const packDepth = 31, unpackDepth = 64;
    let output = Buffer.allocUnsafeSlow(65536);
    let end = 0;
    let packing = false;
    let input, position;

    function reserve(size) {
        const needed = end + size;
        if (needed <= output.length) return true;
        if (needed > maxBytes) return false;
        const grown = Buffer.allocUnsafeSlow(Math.min(maxBytes, Math.max(needed, output.length * 2)));
        output.copy(grown, 0, 0, end);
        output = grown;
        return true;
    }
    function putLength(length, compact, limit, short, long) {
        if (length < limit) output[end++] = compact | length;
        else if (length < 65536) {
            output[end++] = short;
            end = output.writeUInt16BE(length, end);
        } else {
            output[end++] = long;
            end = output.writeUInt32BE(length, end);
        }
    }
    function putShortAscii(text) {
        const { length } = text;
        for (let i = 0; i < length; i++) {
            const code = text.charCodeAt(i);
            if (code > 127) return false;
            output[end + 1 + i] = code;
        }
        output[end] = 0xa0 | length;
        end += length + 1;
        return true;
    }
    function putText(text) {
        if (!reserve(text.length * 3 + 5)) return false;
        if (text.length < 32 && putShortAscii(text)) return true;
        const start = end;
        const size = output.write(text, start + 5);
        if (size >= 32 && size < 256) {
            output[end++] = 0xd9;
            output[end++] = size;
        } else putLength(size, 0xa0, 32, 0xda, 0xdb);
        output.copyWithin(end, start + 5, start + 5 + size);
        end += size;
        return true;
    }
    function putNumber(number) {
        if (!reserve(9)) return false;
        if (!Number.isInteger(number) || number > 0x7fffffff || number < -0x80000000) {
            output[end++] = 0xcb;
            if (Number.isNaN(number)) end = output.writeBigUInt64BE(0x7ff0000000000001n, end);
            else end = output.writeDoubleBE(number, end);
        } else if (number >= 0) {
            if (number < 128) output[end++] = number;
            else if (number < 256) {
                output[end++] = 0xcc;
                output[end++] = number;
            } else if (number < 65536) {
                output[end++] = 0xcd;
                end = output.writeUInt16BE(number, end);
            } else {
                output[end++] = 0xce;
                end = output.writeUInt32BE(number, end);
            }
        } else if (number >= -32) output[end++] = number & 255;
        else if (number >= -128) {
            output[end++] = 0xd0;
            output[end++] = number & 255;
        } else if (number >= -32768) {
            output[end++] = 0xd1;
            end = output.writeInt16BE(number, end);
        } else {
            output[end++] = 0xd2;
            end = output.writeInt32BE(number, end);
        }
        return true;
    }
    function putByte(byte) {
        if (!reserve(1)) return false;
        output[end++] = byte;
        return true;
    }
    function putObject(value, depth) {
        if (depth > packDepth) return false;
        if (Array.isArray(value)) {
            const { length } = value;
            if (!reserve(5)) return false;
            putLength(length, 0x90, 16, 0xdc, 0xdd);
            for (let i = 0; i < length; i++) if (!put(value[i], depth + 1)) return false;
            return value.length === length;
        }
        const prototype = Object.getPrototypeOf(value);
        if (prototype !== Object.prototype && (prototype !== null || isRaw(value))) return false;
        const keys = Object.keys(value);
        if (!reserve(5)) return false;
        putLength(keys.length, 0x80, 16, 0xde, 0xdf);
        for (const key of keys) if (!putText(key) || !put(value[key], depth + 1)) return false;
        return true;
    }
    function put(value, depth) {
        switch (typeof value) {
            case 'string': return putText(value);
            case 'number': return putNumber(value);
            case 'boolean': return putByte(value ? 0xc3 : 0xc2);
            case 'undefined': return putByte(0xc0);
            case 'object': return value === null ? putByte(0xc0) : putObject(value, depth);
            default: return false;
        }
    }
    function packed(value, finish) {
        if (packing) return undefined;
        packing = true;
        end = 0;
        try {
            return put(value, 0) ? finish() : undefined;
        } finally {
            packing = false;
            if (output.length > 1048576) output = Buffer.allocUnsafeSlow(65536);
        }
    }

    const failed = Symbol('failed');
    function takeText(size) {
        const start = position;
        position += size;
        if (position > input.length) return failed;
        if (size < 16) {
            let text = '';
            for (let i = start; i < position; i++) {
                if (input[i] > 127) {
                    text = undefined;
                    break;
                }
                text += String.fromCharCode(input[i]);
            }
            if (text !== undefined) return text;
        }
        const text = input.toString('utf8', start, position);
        return text.includes('\ufffd') ? failed : text;
    }
    function takeKey() {
        const byte = input[position++];
        let key = failed;
        if (byte >= 0xa0 && byte < 0xc0) key = takeText(byte & 31);
        else if (byte === 0xd9 && position < input.length) key = takeText(input[position++]);
        return key === '__proto__' ? failed : key;
    }
    function takeArray(length, depth) {
        if (depth > unpackDepth || length > input.length - position) return failed;
        const values = [];
        for (let i = 0; i < length; i++) {
            const value = take(depth + 1);
            if (value === failed) return failed;
            values.push(value);
        }
        return values;
    }
    function takeMap(length, depth) {
        if (depth > unpackDepth || length > input.length - position) return failed;
        const values = {};
        for (let i = 0; i < length; i++) {
            const key = takeKey();
            if (key === failed) return failed;
            const value = take(depth + 1);
            if (value === failed) return failed;
            values[key] = value;
        }
        return values;
    }
    const sizes = { 0xca: 4, 0xcb: 8, 0xcc: 1, 0xcd: 2, 0xce: 4, 0xcf: 8, 0xd0: 1, 0xd1: 2, 0xd2: 4, 0xd3: 8,
        0xd9: 1, 0xda: 2, 0xdb: 4, 0xdc: 2, 0xdd: 4, 0xde: 2, 0xdf: 4 };
    function take(depth) {
        const byte = input[position++];
        if (byte < 0x80) return byte;
        if (byte < 0x90) return takeMap(byte & 15, depth);
        if (byte < 0xa0) return takeArray(byte & 15, depth);
        if (byte < 0xc0) return takeText(byte & 31);
        if (byte >= 0xe0) return byte - 256;
        if (byte === 0xc0) return null;
        if (byte === 0xc2) return false;
        if (byte === 0xc3) return true;
        const at = position;
        position += sizes[byte];
        if (!(position <= input.length)) return failed;
        switch (byte) {
            case 0xca: return input.readFloatBE(at);
            case 0xcb: return input.readDoubleBE(at);
            case 0xcc: return input[at];
            case 0xcd: return input.readUInt16BE(at);
            case 0xce: return input.readUInt32BE(at);
            case 0xcf: return Number(input.readBigUInt64BE(at));
            case 0xd0: return input.readInt8(at);
            case 0xd1: return input.readInt16BE(at);
            case 0xd2: return input.readInt32BE(at);
            case 0xd3: return Number(input.readBigInt64BE(at));
            case 0xd9: return takeText(input[at]);
            case 0xda: return takeText(input.readUInt16BE(at));
            case 0xdb: return takeText(input.readUInt32BE(at));
            case 0xdc: return takeArray(input.readUInt16BE(at), depth);
            case 0xdd: return takeArray(input.readUInt32BE(at), depth);
            case 0xde: return takeMap(input.readUInt16BE(at), depth);
            default: return takeMap(input.readUInt32BE(at), depth);
        }
    }

    const view = bytes => Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    return {
        pack: value => packed(value, () => new Uint8Array(output.subarray(0, end))),
        packHex: value => packed(value, () => output.toString('hex', 0, end)),
        unpack(bytes) {
            input = view(bytes);
            position = 0;
            const value = take(0);
            const complete = value !== failed && position === input.length;
            input = undefined;
            return complete ? { value } : undefined;
        },
        toHex: bytes => view(bytes).toString('hex'),
        fromHex: hex => new Uint8Array(Buffer.from(hex, 'hex'))
    };
}
