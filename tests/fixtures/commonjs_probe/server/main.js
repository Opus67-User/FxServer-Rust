const first = require('probe');
if (first !== require('probe') || first.sum !== 42) throw Error('Package load failed');
console.log('COMMONJS|package');
if (first.cycle !== 'loading') throw Error('Cycle failed');
console.log('COMMONJS|cycle');
if (first.retry() !== 2) throw Error('Cache retry failed');
console.log('COMMONJS|retry');
