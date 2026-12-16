function report(label, load) {
    try {
        console.log('CHECK|' + label + '|' + load());
    } catch (error) {
        console.log('CHECK|' + label + '|' + (error.code || error.name));
    }
}

for (const dir of ['app_node_modules', 'node_modules']) {
    const probe = require('./' + dir + '/probe.js');
    report(dir + '/imports', probe.imports);
    report(dir + '/dependency', probe.dependency);
}
console.log('CHECK|DONE');
