'use strict';

function initOx(context, connection, invoke) {
    let db;
    try {
        db = localDatabase(connection);
    } catch {
        throw Error('Invalid local Ox Core database URL');
    }
    const tasks = [];
    function request(...args) {
        const response = invoke(JSON.stringify(['ox', ...args]));
        if (typeof response !== 'string') throw Error('Ox Core callback failed');
        return JSON.parse(response);
    }
    const modules = new Set(['crypto', 'events', 'stream', 'zlib', 'buffer', 'string_decoder']);
    const api = context.exports;
    api.ox_lib = new Proxy({}, {
        get: (_, method) => (...args) => request('library', method, ...args)
    });
    api.ox_inventory = new Proxy({}, {
        get: (_, method) => (...args) => request('inventory', method, ...args)
    });
    for (const name of ['GetPlayerName', 'GetPlayerPed', 'GetNumPlayerIdentifiers', 'GetPlayerIdentifier',
        'GetPlayerIdentifierByType', 'DoesPlayerExist', 'DropPlayer', 'GetEntityHeading',
        'GetEntityHealth', 'GetPedArmour', 'GetResourceState']) {
        context[name] = (...args) => request('native', name, ...args);
    }
    const convar = context.GetConvar;
    Object.assign(context, {
        Buffer, TextEncoder, TextDecoder, URL, URLSearchParams, AbortController,
        setTimeout, clearTimeout, setInterval, clearInterval, clearImmediate,
        setImmediate: (fn, ...args) => tasks.push(() => fn(...args)),
        process: Object.freeze({env: Object.freeze({}), platform: process.platform, version: process.version,
            versions: Object.freeze({node: process.versions.node}), nextTick: process.nextTick}),
        require(id) {
            const name = id.replace(/^node:/, '');
            if (modules.has(name)) return require('node:' + name);
            if (name === 'net') return {connect: () => require('node:net').connect(db.port, '127.0.0.1')};
            if (name === 'os') return {hostname: () => 'localhost'};
            if (name === 'tls' || name === 'fs') return Object.freeze({});
            throw Error('Unsupported Ox Core module: ' + id);
        },
        GetConvar: (key, fallback) => {
            if (key === 'mysql_connection_string') return 'mysql://127.0.0.1/local';
            if (key === 'sv_lan') return context.GetConvarInt(key, 0) === 1 ? '1' : '0';
            return convar(key, fallback);
        },
        GetEntityCoords: id => request('position', id),
        getPlayerTokens: () => [],
        GetGameTimer: () => Math.floor(performance.now()),
        LoadResourceFile: (resource, file) => resource === 'ox_core' ? request('file', file.replace(/^\//, '')) : null,
        GlobalState: new Proxy(Object.create(null), {
            set(target, key, value) {
                request('global', key, value);
                target[key] = value;
                return true;
            }
        }),
        SetConvar: (key, value) => request('set', key, value, false),
        SetConvarReplicated: (key, value) => request('set', key, value, true),
        IsPrincipalAceAllowed: (...args) => request('principal', ...args)
    });
    return async () => {
        context.setImmediate = setImmediate;
        const pool = context.createPool;
        context.createPool = options => pool({
            ...options, ...db, host: '127.0.0.1', connectTimeout: 2500, bulk: false, fullResult: true
        });
        await tasks.shift()();
        if (!context.pool) throw Error('Ox Core requires a working local MariaDB 11.4+ schema');
        await Promise.all(tasks.map(fn => fn()));
    };
}
