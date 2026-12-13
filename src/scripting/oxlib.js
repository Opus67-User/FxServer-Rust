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
    const load = context.LoadResourceFile;
    context.LoadResourceFile = (name, path) => name === 'ox_lib' && path === 'resource/db.sql'
        ? sources[path] : load(name, path);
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
