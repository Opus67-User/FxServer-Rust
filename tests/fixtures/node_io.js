const fs = require('fs');
const io = require('fs/promises');
const path = require('path');
const net = require('net');
const http = require('http');
const root = GetResourcePath(GetCurrentResourceName());
const local = name => path.join(root, name);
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
    fs.mkdirSync(local('nested'));
    return fs.statSync(local('nested')).isDirectory();
});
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
probe().catch(err => console.error(err.stack));
