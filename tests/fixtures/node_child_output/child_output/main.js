const childProcess = require('child_process');
const cluster = require('cluster');
const { once } = require('events');
const path = require('path');
const child = path.join(GetResourcePath(GetCurrentResourceName()), 'child.js');
const report = (...values) => console.log(['CHECK', ...values].join('|'));
const finish = async (name, target) => {
    const exit = once(target, 'exit');
    const [message] = await once(target, 'message');
    report(name, message, (await exit)[0]);
};

setTimeout(async () => {
    for (const kind of ['marker', 'unfinished', 'large']) {
        await finish('fork', childProcess.fork(child, [kind], { stdio: ['ignore', 'inherit', 'inherit', 'ipc'] }));
        await finish('numbers', childProcess.fork(child, [kind], { stdio: ['ignore', 1, 1, 'ipc'] }));
    }
    await finish('undefined', childProcess.fork(child, ['marker'], { stdio: undefined }));
    cluster.setupPrimary({ exec: child, args: ['marker'] });
    await finish('cluster', cluster.fork());
    cluster.setupPrimary({ exec: child, args: ['unfinished'], silent: true });
    const silent = cluster.fork();
    let output = '';
    silent.process.stdout.on('data', data => { output += data; });
    await finish('silent', silent);
    report('piped', output);
    report('DONE');
}, 1000);
