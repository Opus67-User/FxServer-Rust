const main = require('@probe/conditional');
if (main.value !== 42 || main !== require('@probe/conditional')) throw Error('Root export failed');
console.log('NPM|root');
if (require('@probe/conditional/feature/value') !== 17) throw Error('Wildcard export failed');
console.log('NPM|pattern');
if (require('@probe/conditional/feature/exact') !== 18) throw Error('Exact export failed');
console.log('NPM|exact');
if (require('@probe/conditional/meta').name !== '@probe/conditional') throw Error('JSON export failed');
console.log('NPM|json');
function rejects(name, code) {
    try { require('@probe/conditional/' + name); } catch (error) {
        if (error.code === code) return;
        throw error;
    }
    throw Error('Unexpected public entry: ' + name);
}
rejects('private.cjs', 'ERR_PACKAGE_PATH_NOT_EXPORTED');
rejects('feature/hidden', 'ERR_PACKAGE_PATH_NOT_EXPORTED');
console.log('NPM|private');
rejects('escape', 'ERR_INVALID_PACKAGE_TARGET');
console.log('NPM|done');
