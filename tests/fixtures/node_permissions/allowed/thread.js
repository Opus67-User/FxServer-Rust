const { parentPort, workerData } = require('node:worker_threads');
console.log('CHECK|allowed|worker console');
parentPort.on('message', value => {
    parentPort.postMessage(new Function('a', 'b', 'return a * b')(value, workerData));
    parentPort.close();
});
