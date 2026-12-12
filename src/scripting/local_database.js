'use strict';
function connectionUrl(connection) {
    if (/^mysql:\/\//i.test(connection)) return new URL(connection);
    const fields = new Map();
    for (const pair of connection.split(';')) {
        if (!pair.trim()) continue;
        const split = pair.indexOf('=');
        if (split < 1) throw Error('Invalid database option');
        const key = pair.slice(0, split).trim().toLowerCase();
        if (!['host', 'server', 'user', 'uid', 'password', 'pwd', 'database', 'port', 'charset'].includes(key))
            throw Error('Unsupported database option');
        fields.set(key, pair.slice(split + 1).trim());
    }
    const host = fields.get('host') ?? fields.get('server');
    const port = fields.get('port') ?? '3306';
    if (!['127.0.0.1', 'localhost'].includes(host) || !/^\d+$/.test(port)) throw Error('Invalid local endpoint');
    const url = new URL('mysql://127.0.0.1:' + port);
    url.username = encodeURIComponent(fields.get('user') ?? fields.get('uid') ?? '');
    url.password = encodeURIComponent(fields.get('password') ?? fields.get('pwd') ?? '');
    url.pathname = '/' + encodeURIComponent(fields.get('database') ?? '');
    if (fields.has('charset')) url.searchParams.set('charset', fields.get('charset'));
    return url;
}

function localDatabase(connection) {
    const url = connectionUrl(connection);
    if (url.searchParams.get('charset')?.toLowerCase() === 'utf8mb4') url.searchParams.delete('charset');
    const database = decodeURIComponent(url.pathname.slice(1));
    if (url.protocol !== 'mysql:' || !['127.0.0.1', 'localhost'].includes(url.hostname)
        || !url.username || !url.password || !database || database.includes('/') || url.search || url.hash
        || url.port === '0') throw Error('Invalid local database URL');
    const port = Number(url.port || 3306);
    return { port, database, user: decodeURIComponent(url.username), password: decodeURIComponent(url.password) };
}
