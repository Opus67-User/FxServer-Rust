exports('increment', value => value + 1);
exports('echo', value => new Promise(resolve => setTimeout(resolve, 10, value)));
console.log('JSNET|provider-ready');
