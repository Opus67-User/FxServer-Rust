'use strict';
async function initLibrary(context, sources, run) {
    const { DatabaseSync } = require('node:sqlite');
    const modules = new Map();
    const sqlite = new vm.SyntheticModule(['DatabaseSync'], function () {
        this.setExport('DatabaseSync', class extends DatabaseSync {
            constructor(file, options) {
                if (file !== 'ox.db') throw Error('Only the resource-local ox.db is supported');
                super(file, options);
            }
        });
    }, { context });
    modules.set('node:sqlite', sqlite);
    function link(id) {
        if (!modules.has(id)) throw Error('Unsupported ox_lib import');
        return modules.get(id);
    }
    const imports = new Map();
    function dynamic(id) {
        if (!imports.has(id)) imports.set(id, evaluate(link(id)));
        return imports.get(id);
    }
    async function evaluate(module) {
        await Promise.resolve();
        if (module.status === 'evaluated') return module;
        if (module.status === 'unlinked') await module.link(link);
        await module.evaluate({ timeout: 500 });
        return module;
    }
    for (const [id, source] of Object.entries(sources)) {
        if (id.startsWith('./')) modules.set(id, new vm.SourceTextModule(source, {
            identifier: id, context, importModuleDynamically: dynamic
        }));
    }
    function request(...args) {
        return JSON.parse(bridge(JSON.stringify(['library', ...args])));
    }
    context.LoadResourceFile = (name, path) => {
        if (name !== 'ox_lib') return null;
        return path === 'resource/db.sql' ? sources[path] : request('file', path);
    };
    context.GetConvarBool = (key, fallback) => ['true', '1', 'yes', 'on'].includes(
        String(context.GetConvar(key, fallback)).toLowerCase());
    context.stateHandlers = new Map();
    const cookies = new Map();
    let index = 0;
    context.AddStateBagChangeHandler = (key, bag, handler) => {
        const id = ++index;
        context.stateHandlers.set(id, handler);
        const cookie = request('state', key, bag, id);
        cookies.set(cookie, id);
        return cookie;
    };
    context.RemoveStateBagChangeHandler = cookie => {
        if (!cookies.has(cookie)) return;
        request('remove', cookie);
        context.stateHandlers.delete(cookies.get(cookie));
        cookies.delete(cookie);
    };
    for (const key of ['GetNumResourceMetadata', 'GetResourceMetadata', 'GetPlayerFromStateBagName', 'GetEntityFromStateBagName', 'NetworkGetEntityOwner', 'DropPlayer'])
        context[key] = (...args) => request('native', key, ...args);
    context.getPlayers = () => request('native', 'GetPlayers');
    context.Buffer = Buffer;
    run(`{
        const listen = on;
        const resourceState = GetResourceState;
        const name = GetCurrentResourceName();
        globalThis.GetResourceState = target => target === name ? resourceState(target) : 'missing';
        globalThis.on = (event, fn) => event.startsWith('__cfx_export_ox_lib_')
            ? fn(callback => exports(event.slice('__cfx_export_ox_lib_'.length), callback))
            : listen(event, fn);
        globalThis.process = {
            removeAllListeners: () => process,
            on: listen
        };
    }`);
    await dynamic('./server.js');
}
