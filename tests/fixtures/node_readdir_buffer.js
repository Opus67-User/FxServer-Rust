const fs = require('fs');
const path = require('path');

function inspect(files, directory) {
    const results = {};
    for (const [label, options] of Object.entries({
        default: undefined,
        shorthand: 'buffer',
        buffer: {encoding: 'buffer'},
        entries: {withFileTypes: true},
        bufferEntries: {encoding: 'buffer', withFileTypes: true}
    })) {
        const rows = files.readdirSync(directory, options);
        results[label] = rows.map(row => {
            const entry = options?.withFileTypes;
            const name = entry ? row.name : row;
            const type = Buffer.isBuffer(name) ? 'Buffer' : typeof name;
            const kind = entry ? [row.constructor.name, row.isFile(), row.isDirectory()] : [];
            return [Buffer.from(name).toString('hex'), type, ...kind];
        }).sort();
    }
    return results;
}

function populate(root) {
    const directory = path.join(root, 'unicode-listing');
    fs.mkdirSync(directory);
    fs.mkdirSync(path.join(directory, '東京'));
    fs.writeFileSync(path.join(directory, 'árvíz🌊.txt'), '');
    return directory;
}

if (typeof GetCurrentResourceName === 'function') {
    const directory = populate(GetResourcePath(GetCurrentResourceName()));
    for (const [label, rows] of Object.entries(inspect(fs, directory))) {
        console.log('READDIR|' + label + '|' + JSON.stringify(rows));
    }
} else {
    const root = fs.mkdtempSync(path.join(require('os').tmpdir(), 'readdir-'));
    try {
        const directory = populate(root);
        const source = fs.readFileSync(path.join(__dirname, '../../src/scripting/node.js'), 'utf8');
        const start = source.indexOf('const resourceFiles = {');
        const end = source.indexOf('const dns =', start);
        if (start < 0 || end < 0) throw Error('Cannot locate resourceFiles');
        const files = require('vm').runInNewContext(source.slice(start, end) + 'resourceFiles', {
            path, name: 'probe', GetResourcePath: () => root,
            call(operation, relative) {
                if (operation !== 'readdir' || relative !== 'unicode-listing') throw Error(relative);
                return fs.readdirSync(directory, {withFileTypes: true}).map(row => [row.name, row.isFile()]);
            }
        });
        const native = inspect(fs, directory);
        const actual = inspect(files, directory);
        for (const label of Object.keys(native)) {
            console.log('READDIR|' + label + '|' + JSON.stringify(native[label]));
            console.log('RESOURCE|' + label + '|' + JSON.stringify(actual[label]));
            if (JSON.stringify(native[label]) !== JSON.stringify(actual[label])) process.exitCode = 1;
        }
    } finally {
        fs.rmSync(root, {recursive: true, force: true});
    }
}
