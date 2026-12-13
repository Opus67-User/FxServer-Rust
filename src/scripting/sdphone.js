'use strict';

function initPhone(context) {
    const crypto = require('node:crypto');
    const load = context.require;
    const modules = new Map([
        ['crypto', Object.freeze(Object.fromEntries([
            'createCipheriv', 'createDecipheriv', 'createHash', 'createHmac',
            'randomBytes', 'scrypt', 'scryptSync', 'timingSafeEqual'
        ].map(name => [name, crypto[name]])))],
        ['https', Object.freeze({})],
        ['net', Object.freeze({})]
    ]);
    Object.assign(context, {
        Buffer,
        require: id => modules.get(id.replace(/^node:/, '')) ?? load(id)
    });
}
