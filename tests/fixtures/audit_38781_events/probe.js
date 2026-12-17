'use strict';

function observe(stage, receiver) {
    const value = globalThis.source;
    const source = value === '' ? 'empty' : String(value);
    console.log(['AUDIT38781', 'listener', stage, String(receiver), typeof value, source].join('|'));
}

on('audit38781:inner', function () {
    observe('inner', this);
});

on('audit38781:local', function () {
    observe('outer', this);
    emit('audit38781:inner');
    observe('resumed', this);
    Promise.resolve().then(() => observe('promise', this));
    setImmediate(() => observe('immediate', this));
});

emit('audit38781:local');
observe('returned', undefined);
