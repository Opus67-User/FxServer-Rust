function report(key, fn) {
    try {
        const value = fn();
        console.log('CHECK|' + key + '|' + JSON.stringify(value));
    } catch (e) {
        console.log('CHECK|' + key + '|' + (e.code || e.name));
    }
}
for (const name of [
    './sibling', './src/value', './dist/sibling', '#value', '#nested', '#dep', '#blocked',
    '#pattern/value', '#pattern/extra', '#missing', '#invalid', '@probe/local/value',
    '@probe/local', 'sub', 'sub/ok', 'sub/array', 'sub/unavailable', 'sub/default',
    'sub/null', 'sub/missing', 'missing', './missing'
]) report(name, () => require(name));
for (const name of [
    '#value', '#nested', '#dep', '#blocked', '#pattern/value', '#pattern/extra',
    '#missing', '#invalid', '@probe/local/value', '@probe/local', './value'
]) report('import ' + name, () => require('./src/bridge')(name));
report('resolve', () => require.resolve('sub/ok').replaceAll(String.fromCharCode(92), '/').endsWith('node_modules/sub/meta.json'));
report('cache', () => require('sub') === require('sub'));
report('entry', () => [typeof __dirname,typeof __filename,typeof require,typeof module,typeof exports]);
setTimeout(() => {
    report('deferred', () => require('#value'));
    console.log('CHECK|DONE');
}, 30);
