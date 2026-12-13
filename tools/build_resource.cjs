'use strict';

const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');

const pins = {
    'yarn/yarn_builder.js': 'd9127d1037ca966e370603c1985e2378f9cdbd079879fffafe713befb36f4eb8',
    'yarn/yarn_cli.js': 'f486e423decfa982cdbc506f46b127c5d4558493086ce0b215a9ec9ac4cbdb1e',
    'webpack/webpack_builder.js': '606111a12b0cb1c4218dbd57021db0c4def4613f67dd65d9f87be56d4c81aab6',
    'webpack/package.json': '20914f9af6a4f13b83f099761bb4eb9b64884def60da94db8eea2013a228123c',
    'webpack/yarn.lock': '624ba4ccd80e37c2d2dfcc73b6fd255abdf3ef554e25dbcc73ed819718383d5d'
};

function contained(root, file) {
    const target = fs.realpathSync(path.resolve(root, file));
    const relative = path.relative(root, target);
    if (!relative || relative.startsWith('..') || path.isAbsolute(relative) || !fs.statSync(target).isFile()) {
        throw Error('Expected a file under ' + root);
    }
    return target;
}

async function main(systemPath, resourcePath, ...configs) {
    if (!systemPath || !resourcePath || !configs.length) {
        throw Error('Usage: node tools/build_resource.cjs SYSTEM_RESOURCES TRUSTED_RESOURCE CONFIG.js [...]');
    }
    const system = fs.realpathSync(systemPath);
    const resource = fs.realpathSync(resourcePath);
    const name = path.basename(resource);
    if (!/^[\w.-]+$/.test(name) || ['webpack', 'yarn', '.', '..'].includes(name)) {
        throw Error('Invalid build resource name');
    }
    for (const [file, hash] of Object.entries(pins)) {
        const bytes = fs.readFileSync(contained(system, file));
        if (crypto.createHash('sha256').update(bytes).digest('hex') !== hash) {
            throw Error('Expected FXServer 38781 file ' + file);
        }
    }
    configs = configs.map(file => path.relative(resource, contained(resource, file)).split(path.sep).join('/'));
    const factories = new Map();
    const paths = new Map([[name, resource], ['webpack', path.join(system, 'webpack')]]);
    global.RegisterResourceBuildTaskFactory = (id, factory) => factories.set(id, factory);
    global.GetResourcePath = id => paths.get(id);
    global.GetNumResourceMetadata = (id, key) => id === name && key === 'webpack_config' ? configs.length : 0;
    global.GetResourceMetadata = (id, key, index = 0) => id === name && key === 'webpack_config' ? configs[index] : null;
    fs.mkdirSync('cache', {recursive:true});

    async function build(factory, target) {
        const task = factories.get(factory)();
        if (!task.shouldBuild(target)) {
            console.log(factory + ' current ' + target);
            return;
        }
        await new Promise((resolve, reject) => task.build(target, (ok, error) =>
            ok ? resolve() : reject(Error(error || factory + ' failed for ' + target))));
        console.log(factory + ' built ' + target);
    }

    require(path.join(system, 'yarn/yarn_builder.js'));
    await build('yarn', 'webpack');
    require(path.join(system, 'webpack/webpack_builder.js'));
    await build('yarn', name);
    await build('z_webpack', name);
}

for (const key of Object.keys(process.env)) {
    if (!/^(systemroot|windir|comspec|path|temp|tmp|pathext)$/i.test(key)) delete process.env[key];
}
main(...process.argv.slice(2)).catch(error => {
    console.error(error.message);
    process.exitCode = 1;
});
