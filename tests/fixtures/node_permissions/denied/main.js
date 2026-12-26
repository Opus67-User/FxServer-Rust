const childProcess = require('child_process');
const { Worker } = require('worker_threads');
for (const [name, start] of Object.entries({
    exec: () => childProcess.execSync('echo hi'),
    spawn: () => childProcess.spawn('cmd', ['/c', 'echo hi']),
    fork: () => childProcess.fork('missing.js'),
    worker: () => new Worker('', { eval: true })
})) {
    try {
        start();
        console.log(`CHECK|denied|${name}|started`);
    } catch (error) {
        console.log(`CHECK|denied|${name}|${error.code}|${error.message}`);
    }
}
