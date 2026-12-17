on('audit38781:local', function () {
    'use strict';
    console.log('AUDIT38781|receiver|' + (this === null) + '|' + (this === undefined));
    setImmediate(() => console.log('AUDIT38781|source|' + (globalThis.source === null) + '|' + typeof globalThis.source));
});
emit('audit38781:local');
