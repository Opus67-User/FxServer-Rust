const {spawn} = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')
const os = require('node:os')
const assert = require('node:assert/strict')
const {once} = require('node:events')

async function probe(reader) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'trace-'))
    try {
        const resource = path.join(dir, 'resources', 'trace')
        fs.mkdirSync(resource, {recursive: true})
        fs.writeFileSync(path.join(dir, 'server.toml'), 'bind = "127.0.0.1:0"\nresources_dir = "resources"\nstart_resources = ["trace"]\n')
        fs.writeFileSync(path.join(resource, 'fxmanifest.lua'), "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'\n")
        fs.writeFileSync(path.join(resource, 'server.lua'), `
AddEventHandler('onResourceStop', function(name)
    if name ~= GetCurrentResourceName() then return end
    for i = 1, 32 do
        PrintStructuredTrace(json.encode({sequence = i, body = string.rep('x', 8192)}))
    end
    print('TRACE_DONE')
end)
`)
        const child = spawn(path.resolve(process.argv[2]), ['server.toml'], {
            cwd: dir, stdio: ['pipe', 'pipe', 'inherit', 'pipe'], timeout: 10000
        })
        let done
        let stdout = ''
        child.stdout.on('data', chunk => {
            stdout += chunk
            if (done === undefined && stdout.includes('TRACE_DONE')) {
                done = performance.now()
                if (reader === 'delayed') setTimeout(() => pipe.resume(), 40)
            }
        })
        const chunks = []
        const pipe = child.stdio[3]
        pipe.on('data', chunk => chunks.push(chunk))
        if (reader !== 'fast') pipe.pause()
        child.stdin.end('quit\n')
        const closed = once(child, 'close')
        const [code] = await once(child, 'exit')
        const elapsed = performance.now() - done
        pipe.resume()
        await closed
        assert.equal(code, 0)
        const output = Buffer.concat(chunks).toString()
        const handshake = '{"test":"test"}'
        assert.ok(output.startsWith(handshake))
        const lines = output.slice(handshake.length).split(/(?<=\})(?=\{")/)
        if (reader === 'blocked' && !lines.at(-1).endsWith('}')) lines.pop()
        const records = lines.filter(line => !line.includes('"type":"script_log"'))
        if (reader !== 'blocked') assert.equal(lines.length - records.length, 2)
        console.log({reader, elapsed, bytes: output.length, count: records.length})
        assert.ok(elapsed < 2000)
        if (reader !== 'blocked') assert.equal(records.length, 32)
        assert.ok(records.length <= 32)
        for (const [index, record] of records.entries()) {
            const {data} = JSON.parse(record)
            assert.equal(data.resource, 'trace')
            assert.equal(data.payload.sequence, index + 1)
            assert.equal(data.payload.body, 'x'.repeat(8192))
        }
    } finally {
        fs.rmSync(dir, {recursive: true, force: true})
    }
}
probe('blocked').then(() => probe('fast')).then(() => probe('delayed'))
