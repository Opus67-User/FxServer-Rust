'use strict';

function commonJS(readFile, compile, evaluate, names, host) {
    const cache = Object.create(null);
    const files = new Map();
    function failure(code, message) {
        const error = Error(message);
        error.code = code;
        return error;
    }
    function source(key) {
        if (key.endsWith('.node')) return host?.exists(key) ? '' : null;
        if (!key || (!host && !/\.(?:js|cjs|mjs|json)$/.test(key))) return null;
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
    const foreignRoot = path => /^\/\d+(?=\/|$)/.exec(path)?.[0] ?? '';
    const isRoot = dir => !dir || dir === foreignRoot(dir) + '/';
    function inside(path) {
        const root = foreignRoot(path);
        const result = [];
        for (const part of path.slice(root.length).split('/')) {
            if (!part || part === '.') continue;
            if (part === '..') {
                if (!result.pop()) return;
            } else result.push(part);
        }
        return root ? [root, ...result].join('/') : result.join('/');
    }
    function normalize(path) {
        const key = inside(path);
        if (key === undefined) throw Error('Module outside resource');
        return key;
    }
    function fileAt(base) {
        return [base, base + '.js', base + '.json', base + '.node'].find(key => source(key) != null);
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
        const key = normalize(dir + entry.slice(2));
        if (source(key) != null) return key;
        throw failure('MODULE_NOT_FOUND', 'Missing package entry ' + key);
    }
    function scope(parent) {
        let dir = directory(parent);
        while (!packages(dir)) {
            const info = manifest(dir);
            if (info) return {dir, info};
            if (isRoot(dir)) return;
            dir = directory(dir.slice(0, -1));
        }
    }
    function resolve(id, parent, condition = 'require') {
        const absolute = typeof id === 'string' ? host?.local(id) : undefined;
        if (absolute !== undefined) return find(absolute);
        if (typeof id !== 'string' || !id || /[\\:\0]/.test(id) || id.startsWith('/')) return;
        let dir = directory(parent);
        if (/^\.\.?($|\/)/.test(id)) {
            const key = inside(dir + id) ?? host?.outside(dir, id) ?? normalize(dir + id);
            return find(key, /(?:^|\/)\.{0,2}$/.test(id));
        }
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
            if (isRoot(dir)) return;
            dir = directory(dir.slice(0, -1));
        }
    }
    const builtins = new Set([...names, 'path', 'buffer', 'events', 'stream', 'stream/promises', 'dns', 'dns/promises', 'fs', 'assert', 'assert/strict']);
    const formats = new Map();
    const filename = key => host ? host.filename(key) : key;
    const dirname = key => host ? host.filename(directory(key)) : directory(key).slice(0, -1) || '.';
    function format(key) {
        if (formats.has(key)) return formats.get(key);
        let value = /\.(mjs|cjs|json|node)$/.exec(key)?.[1];
        if (!value && host) {
            const type = scope(key)?.info.type;
            if (type === 'module' || type === 'commonjs') value = type;
            else if (host.isModule(source(key))) value = 'module';
        }
        value = {mjs: 'module', cjs: 'commonjs'}[value] || value || 'commonjs';
        formats.set(key, value);
        return value;
    }
    function locate(id, parent, condition) {
        if (typeof id !== 'string') {
            const received = id == null ? id : 'type ' + typeof id;
            throw Object.assign(TypeError('The "id" argument must be of type string. Received ' + received), { code: 'ERR_INVALID_ARG_TYPE' });
        }
        if (builtins.has(id) || id.startsWith('node:')) return id;
        const key = resolve(id, parent, condition);
        if (!key) throw failure('MODULE_NOT_FOUND', host
            ? `Cannot find module '${id}'\nRequire stack:\n- ${host.filename(parent || 'dummy.js')}` : 'Unsupported Node module: ' + id);
        return host?.real(key) || key;
    }
    function load(key, parent) {
        const name = filename(key);
        if (cache[name]) return cache[name].exports;
        const child = loader(key);
        const module = {
            id: name, path: dirname(key), exports: {}, filename: name, require: child, loaded: false,
            parent, children: [], paths: []
        };
        child.module = module;
        cache[name] = module;
        try {
            const kind = format(key);
            if (kind === 'module') module.exports = evaluate(key);
            else if (kind === 'json') module.exports = JSON.parse(source(key).replace(/^\uFEFF/, ''));
            else if (kind === 'node') host.addon(module);
            else {
                const factory = compile(key, name);
                factory.call(module.exports, module.exports, child, module, name, module.path);
            }
            module.loaded = true;
            parent?.children.push(module);
            return module.exports;
        } catch (error) {
            delete cache[name];
            throw error;
        }
    }
    function loader(parent) {
        function require(id) {
            const key = locate(id, parent);
            if (builtins.has(key) || key.startsWith('node:')) return builtin(key);
            return load(key, require.module);
        }
        require.resolve = id => {
            const key = locate(id, parent);
            return builtins.has(key) || key.startsWith('node:') ? key : filename(key);
        };
        require.resolve.paths = () => [];
        require.cache = cache;
        return require;
    }
    return {
        require: loader(''), createRequire: loader, format, load,
        resolveImport(id, parent) {
            const key = locate(id, parent, 'import');
            return builtins.has(key) ? 'node:' + key : key;
        }
    };
}
