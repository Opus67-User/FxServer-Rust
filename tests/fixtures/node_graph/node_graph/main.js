function probe(name, id) {
    try {
        const value = require(id);
        console.log('CHECK|' + name + '|' + value.answer);
    } catch (error) {
        console.log('CHECK|' + name + '|' + error.code);
    }
}
globalThis.graphEffects = 0;
probe('nested', './index.mjs');
probe('direct', './dep.mjs');
probe('repeat', './index.mjs');
probe('sync', './sync.mjs');
probe('sync-repeat', './sync.mjs');
console.log('CHECK|effects|' + globalThis.graphEffects);
import('./index.mjs').then(
    () => console.log('CHECK|dynamic|loaded'),
    error => console.log('CHECK|dynamic|' + error.code)
).finally(() => console.log('CHECK|DONE'));
