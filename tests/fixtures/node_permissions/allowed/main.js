const childProcess = require('child_process');
const { once } = require('events');
const path = require('path');
const { promisify } = require('util');
const { Worker } = require('worker_threads');
const root = GetResourcePath(GetCurrentResourceName());
const wait = delay => new Promise(resolve => setTimeout(resolve, delay));
const report = (...values) => console.log(['CHECK', 'allowed', ...values].join('|'));

setTimeout(async () => {
    report('execSync', childProcess.execSync('echo hi').toString().trim());
    report('exec', (await promisify(childProcess.exec)('echo later')).stdout.trim());
    await wait(500);
    report('inherit', childProcess.spawnSync('cmd', ['/c', 'echo CHECK^|allowed^|child console'], {
        stdio: 'inherit', windowsVerbatimArguments: true
    }).status);
    await wait(500);
    const spawned = childProcess.spawn('cmd', ['/c', 'more'], { stdio: ['pipe', 'pipe', 'inherit'] });
    spawned.stdin.end('typed\r\n');
    let output = '';
    spawned.stdout.on('data', data => { output += data; });
    report('spawn', (await once(spawned, 'close'))[0], output.trim());
    const forked = childProcess.fork(path.join(root, 'forked.js'));
    forked.send(1);
    const forkExit = once(forked, 'exit');
    const answer = await once(forked, 'message');
    await forkExit;
    await wait(500);
    report('fork', answer[0]);
    const worker = new Worker(path.join(root, 'thread.js'), { workerData: 7 });
    worker.postMessage(6);
    const workerExit = once(worker, 'exit');
    const product = await once(worker, 'message');
    await workerExit;
    await wait(500);
    report('worker', product[0]);
    const chatty = new Worker("for (let i = 0; i < 20000; i++) console.log('x'.repeat(40)); require('worker_threads').parentPort.postMessage('flooded')", { eval: true, stdout: true });
    chatty.stdout.resume();
    report('flood', (await once(chatty, 'message'))[0]);
    console.log('CHECK|DONE');
}, 1000);
