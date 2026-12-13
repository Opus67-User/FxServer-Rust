'use strict';
function connectionUrl(connection) {
    if (/^mysql:\/\//i.test(connection)) return new URL(connection);
    const fields = new Map();
    const aliases = new Map([['server','host'], ['uid','user'], ['user id','user'], ['username','user'], ['pwd','password'], ['initial catalog','database']]);
    for (const pair of connection.split(';')) {
        if (!pair.trim()) continue;
        const split = pair.indexOf('=');
        if (split < 1) throw Error('Invalid database option');
        const field = pair.slice(0, split).trim().toLowerCase();
        const key = aliases.get(field) ?? field;
        if (!['host', 'user', 'password', 'database', 'port', 'charset'].includes(key))
            throw Error('Unsupported database option');
        fields.set(key, pair.slice(split + 1).trim());
    }
    const host = fields.get('host')?.toLowerCase();
    const port = fields.get('port') ?? '3306';
    if (!['127.0.0.1', 'localhost'].includes(host) || !/^\d+$/.test(port)) throw Error('Invalid local endpoint');
    const url = new URL('mysql://127.0.0.1:' + port);
    url.username = encodeURIComponent(fields.get('user') ?? '');
    url.password = encodeURIComponent(fields.get('password') ?? '');
    url.pathname = '/' + encodeURIComponent(fields.get('database') ?? '');
    if (fields.has('charset')) url.searchParams.set('charset', fields.get('charset'));
    return url;
}

function localDatabase(connection) {
    const url = connectionUrl(connection);
    if (url.searchParams.get('charset')?.toLowerCase() === 'utf8mb4') url.searchParams.delete('charset');
    const database = decodeURIComponent(url.pathname.slice(1));
    if (url.protocol !== 'mysql:' || !['127.0.0.1', 'localhost'].includes(url.hostname.toLowerCase())
        || !url.username || !database || database.includes('/') || url.search || url.hash
        || url.port === '0') throw Error('Invalid local database URL');
    const port = Number(url.port || 3306);
    return { port, database, user: decodeURIComponent(url.username), password: decodeURIComponent(url.password) };
}
