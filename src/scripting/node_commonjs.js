'use strict';

function commonJS(readFile, compile, evaluate, names) {
    const cache = Object.create(null);
    const files = new Map();
    function failure(code, message) {
        const error = Error(message);
        error.code = code;
        return error;
    }
    function source(key) {
        if (!/\.(?:js|cjs|mjs|json)$/.test(key)) return null;
        if (!files.has(key)) {
            const text = readFile(key);
            if (text === false) throw failure('ERR_ACCESS_DENIED', 'Cannot load Node module ' + key);
            files.set(key, text);
        }
        return files.get(key);
    }
    function manifest(dir) {
        const text = source(dir + 'package.json');
        return text == null ? null : JSON.parse(text);
    }
    const builtin = globalThis.require;
    const directory = file => file.slice(0, file.lastIndexOf('/') + 1);
    const packages = dir => /(?:^|\/)node_modules\/$/.test(dir);
    function normalize(path) {
        const result = [];
        for (const part of path.split('/')) {
            if (!part || part === '.') continue;
            if (part === '..') {
                if (!result.pop()) throw Error('Module outside resource');
            } else result.push(part);
        }
        return result.join('/');
    }
    function fileAt(base) {
        return [base, base + '.js', base + '.json'].find(key => source(key) != null);
    }
    function find(base, folder = false) {
        const direct = !folder && fileAt(base);
        if (direct) return direct;
        const info = manifest(base ? base + '/' : '');
        if (info) {
            const {main} = info;
            if (typeof main === 'string') {
                const entry = normalize(base + '/' + main);
                const found = fileAt(entry) || fileAt(entry + '/index');
                if (found) return found;
            }
        }
        return fileAt(base ? base + '/index' : 'index');
    }
    function target(entry, match, internal, condition) {
        if (typeof entry === 'string') {
            const name = match === undefined ? entry : entry.replaceAll('*', () => match);
            const local = name.startsWith('./');
            const parts = (local ? name.slice(2) : name).split('/');
            if ((!local && (!internal || name.startsWith('#'))) || /[\\:%\0]/.test(name) ||
                parts.some(part => !part || ['.', '..', 'node_modules'].includes(part))) {
                throw failure('ERR_INVALID_PACKAGE_TARGET', 'Invalid package target ' + name);
            }
            return name;
        }
        if (entry === null) return null;
        if (typeof entry !== 'object') throw failure('ERR_INVALID_PACKAGE_TARGET', 'Invalid package target');
        if (Array.isArray(entry)) {
            let last;
            for (const candidate of entry) {
                try {
                    const value = target(candidate, match, internal, condition);
                    if (value) return value;
                    if (value === null) last = null;
                } catch (error) {
                    if (error.code !== 'ERR_INVALID_PACKAGE_TARGET') throw error;
                    last = error;
                }
            }
            if (last) throw last;
            return null;
        }
        if (Object.keys(entry).some(k => String(k >>> 0) === k && k !== '4294967295')) {
            throw failure('ERR_INVALID_PACKAGE_CONFIG', 'Numeric condition in package');
        }
        for (const [name, candidate] of Object.entries(entry)) {
            if (['node', condition, 'default', 'node-addons', 'module-sync'].includes(name)) {
                const value = target(candidate, match, internal, condition);
                if (value !== undefined) return value;
            }
        }
    }
    function exported(map, subpath, internal, condition) {
        if (map == null) return;
        const keys = Object.keys(map);
        if (!internal && !keys.some(key => key.startsWith('.'))) {
            if (subpath === '.') return target(map, undefined, false, condition);
            return;
        }
        if (!internal && !keys.every(key => key.startsWith('.'))) {
            throw failure('ERR_INVALID_PACKAGE_CONFIG', 'Mixed conditions and paths in package exports');
        }
        if (Object.hasOwn(map, subpath)) return target(map[subpath], undefined, internal, condition);
        let best;
        for (const key of Object.keys(map)) {
            const star = key.indexOf('*');
            if (star < 0 || key.lastIndexOf('*') !== star || subpath.length < key.length) continue;
            const prefix = key.slice(0, star);
            const suffix = key.slice(star + 1);
            if (!subpath.startsWith(prefix) || !subpath.endsWith(suffix)) continue;
            if (!best || star > best.star || (star === best.star && key.length > best.key.length)) {
                best = {key, star, match: subpath.slice(star, subpath.length - suffix.length)};
            }
        }
        if (best) return target(map[best.key], best.match, internal, condition);
    }
    function mapped(dir, info, subpath, internal, condition) {
        const entry = exported(internal ? info?.imports : info?.exports, subpath, internal, condition);
        if (!entry) {
            throw failure(internal ? 'ERR_PACKAGE_IMPORT_NOT_DEFINED' : 'ERR_PACKAGE_PATH_NOT_EXPORTED',
                'Unavailable package path ' + subpath);
        }
        if (!entry.startsWith('./')) return resolve(entry, dir + 'package.json', condition);
        const key = dir + entry.slice(2);
        if (source(key) != null) return key;
        throw failure('MODULE_NOT_FOUND', 'Missing package entry ' + key);
    }
    function scope(parent) {
        let dir = directory(parent);
        while (!packages(dir)) {
            const info = manifest(dir);
            if (info) return {dir, info};
            if (!dir) return;
            dir = directory(dir.slice(0, -1));
        }
    }
    function resolve(id, parent, condition = 'require') {
        if (typeof id !== 'string' || !id || /[\\:\0]/.test(id) || id.startsWith('/')) return;
        let dir = directory(parent);
        if (/^\.\.?($|\/)/.test(id)) return find(normalize(dir + id), /(?:^|\/)\.{0,2}$/.test(id));
        if (id.split('/').some(part => !part || part === '.' || part === '..')) return;
        const local = parent && scope(parent);
        if (parent && id.startsWith('#')) return mapped(local?.dir, local?.info, id, true, condition);
        const parts = id.split('/');
        const name = parts.splice(0, id.startsWith('@') ? 2 : 1).join('/');
        const tail = parts.join('/');
        const subpath = tail ? './' + tail : '.';
        if (local?.info?.name === name && local.info.exports != null) {
            return mapped(local.dir, local.info, subpath, false, condition);
        }
        for (;;) {
            if (!packages(dir)) {
                const base = dir + 'node_modules/' + name;
                const info = manifest(base + '/');
                if (info?.exports != null) return mapped(base + '/', info, subpath, false, condition);
                const found = find(base + (tail ? '/' + tail : ''));
                if (found) return found;
            }
            if (!dir) return;
            dir = directory(dir.slice(0, -1));
        }
    }
    const builtins = new Set([...names, 'path', 'buffer', 'events', 'stream', 'stream/promises', 'dns', 'dns/promises', 'fs', 'assert', 'assert/strict']);
    function loader(parent) {
        function lookup(id) {
            if (typeof id !== 'string') throw TypeError('Expected a module name');
            if (builtins.has(id) || id.startsWith('node:')) return id;
            const key = resolve(id, parent);
            if (!key) throw failure('MODULE_NOT_FOUND', 'Unsupported Node module: ' + id);
            return key;
        }
        function require(id) {
            const key = lookup(id);
            if (builtins.has(key) || key.startsWith('node:')) return builtin(key);
            if (cache[key]) return cache[key].exports;
            const child = loader(key);
            const module = {id: key, exports: {}, filename: key, require: child, loaded: false};
            cache[key] = module;
            try {
                if (key.endsWith('.mjs')) {
                    const value = evaluate(key, (id, from) => {
                        if (builtins.has(id)) return 'node:' + id;
                        if (id.startsWith('node:')) return id;
                        const path = resolve(id, from, 'import');
                        if (!path || !path.endsWith('.mjs')) throw failure('MODULE_NOT_FOUND', 'Unsupported ES module');
                        return path;
                    });
                    if (typeof value === 'string') throw failure(value, 'Cannot load ES module ' + key);
                    module.exports = value;
                } else if (key.endsWith('.json')) {
                    module.exports = JSON.parse(source(key));
                } else {
                    const factory = compile(key);
                    if (!factory) throw SyntaxError('Invalid CommonJS module: ' + key);
                    factory.call(module.exports, module.exports, child, module, key, directory(key).slice(0, -1) || '.');
                }
                module.loaded = true;
                return module.exports;
            } catch (error) {
                delete cache[key];
                throw error;
            }
        }
        require.resolve = lookup;
        require.cache = cache;
        return require;
    }
    return loader('');
}
