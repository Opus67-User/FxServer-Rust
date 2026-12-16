const fs = require('fs');
const io = require('fs/promises');
const path = require('path');
const net = require('net');
const http = require('http');
const root = GetResourcePath(GetCurrentResourceName());
const local = name => path.join(root, name);
const nested = local('nested');
const listing = files => files.map(file => file.split(path.sep).join('/')).sort().join(',');
const describe = entry => path.relative(nested, path.join(entry.parentPath, entry.name)) + (entry.isDirectory() ? ':d' : ':f');
function check(id, fn) {
    let result;
    try { result = fn(); }
    catch (error) { result = error.code; }
    console.log('PROBE|' + id + '|' + result);
}
check('version', () => process.version);
check('cwd', () => process.cwd() === root);
check('abs', () => fs.readFileSync(local('data.txt'), 'utf8'));
check('rel', () => fs.readFileSync('data.txt', 'utf8'));
check('mount', () => fs.readFileSync('@probe/data.txt', 'utf8'));
check('write', () => {
    fs.writeFileSync(local('out.bin'), Buffer.from([0, 255]));
    return fs.readFileSync(local('out.bin')).toString('hex');
});
check('dir', () => {
    fs.mkdirSync(path.join(nested, 'sub'), {recursive: true});
    fs.writeFileSync(path.join(nested, 'sub', 'item'), 'item');
    return fs.statSync(nested).isDirectory();
});
check('recursive-sync', () => listing(fs.readdirSync(nested, {recursive: true})));
check('opendir-sync', () => {
    const dir = fs.opendirSync(nested, {recursive: true});
    const entries = [];
    try {
        for (let entry; (entry = dir.readSync());) entries.push(describe(entry));
        return listing(entries);
    } finally { dir.closeSync(); }
});
fs.readdir(nested, {recursive: true}, (error, files) => check('recursive-cb', () => error?.code || listing(files)));
check('recursive-denied', () => fs.readdirSync(local('../other'), {recursive: true}));
check('relwrite', () => { fs.writeFileSync('relative.txt', 'a'); return true; });
check('other', () => fs.readFileSync(local('../other/data.txt'), 'utf8'));
check('js', () => { fs.writeFileSync(local('new.js'), 'x'); return true; });
check('missing', () => fs.readFileSync(local('missing')));
check('stat', () => fs.statSync(local('data.txt')).size);
check('fetch', () => typeof fetch);
check('exists', () => fs.existsSync('data.txt'));
check('fd', () => {
    const fd = fs.openSync(local('data.txt'), 'r');
    try { return fs.readFileSync(fd, 'utf8'); }
    finally { fs.closeSync(fd); }
});
check('denied-cb', () => {
    fs.readFile('../file', err => check('denied-result', () => err.code));
    return 'sent';
});
check('realpath', () => path.basename(fs.realpathSync(root)));
check('net', () => typeof net.createServer);
const srv = http.createServer((req, res) => res.end('hello'));
srv.listen(0, '127.0.0.1', () => http.get('http://127.0.0.1:' + srv.address().port + '/', res => {
    res.on('data', data => check('http', () => data.toString()));
    res.on('end', () => srv.close());
}));
async function probe() {
    const entries = await io.readdir(nested, {recursive: true, withFileTypes: true});
    check('recursive-entries', () => listing(entries.map(describe)));
    const items = [];
    for await (const entry of await io.opendir(nested, {recursive: true})) items.push(describe(entry));
    check('opendir-async', () => listing(items));
    const file = local('item.bin'), next = local('renamed.bin');
    await io.writeFile(file, Buffer.from([65, 0, 66]));
    await io.appendFile(file, 'C');
    await io.rename(file, next);
    const handle = await io.open(next, 'r');
    check('promises', () => fs.statSync(next).size);
    await handle.close();
    const parts = [];
    for await (const data of fs.createReadStream(next)) parts.push(data);
    check('stream', () => Buffer.concat(parts).toString('hex'));
    fs.readFile(next, (err, data) => check('cb', () => err?.code || data.length));
    const {address} = await require('dns').promises.lookup('localhost', {family: 4});
    check('dns', () => address);
    const listen = server => new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
    const echo = net.createServer(socket => socket.pipe(socket));
    await listen(echo);
    const client = net.connect(echo.address().port, '127.0.0.1', () => client.write('ping'));
    client.on('data', data => {
        check('tcp', () => String(data));
        client.destroy();
        echo.close();
    });
    const sock = require('dgram').createSocket('udp4');
    sock.on('message', data => { check('udp', () => String(data)); sock.close(); });
    sock.bind(0, '127.0.0.1', () => sock.send(Buffer.from('pong'), sock.address().port, '127.0.0.1'));
    const web = http.createServer((req, res) => res.end('ok'));
    await listen(web);
    try {
        const response = await fetch('http://127.0.0.1:' + web.address().port + '/');
        const text = await response.text();
        check('fetch-result', () => text);
    } finally { web.close(); }
}
async function dnsTimeout() {
    const socket = require('dgram').createSocket('udp4');
    let packets = 0;
    socket.on('message', () => packets++);
    await new Promise(resolve => socket.bind(0, '127.0.0.1', resolve));
    try {
        const dns = require('dns');
        const servers = ['127.0.0.1:' + socket.address().port];
        const options = { timeout: 150, tries: 1 };
        const resolver = new dns.Resolver(options);
        resolver.setServers(servers);
        const code = await new Promise(resolve => resolver.resolve4('timeout.invalid', error => resolve(error?.code)));
        check('dns-timeout-cb', () => code);
        const promises = new dns.promises.Resolver(options);
        promises.setServers(servers);
        const result = await promises.resolve4('timeout.invalid').catch(error => error.code);
        check('dns-timeout-promise', () => result);
        check('dns-packets', () => packets);
    } finally { socket.close(); }
}
dnsTimeout().catch(err => console.error(err.stack));
probe().catch(err => console.error(err.stack));
