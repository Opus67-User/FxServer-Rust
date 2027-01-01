use super::*;
use crate::scripting::node::BROKEN_SCRIPTS;

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_and_lua_files_run_in_manifest_order_past_broken_files() -> Result<()> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/script_order");
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["mixed".into()];
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(&root)?, &config)?;
    let globals = runtime.lifecycle.resources.borrow()[0].test_lua().globals();
    assert_eq!(
        globals.get::<Vec<String>>("steps")?,
        ["a", "throw", "throwlua", "mod", "c", "good:5", "e"]
    );
    assert_eq!(BROKEN_SCRIPTS.take(), ["throw.js", "syntax.js"]);
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_sleeping_resources_receive_long_messages_whole() -> Result<()> {
    for names in [&["first"][..], &["first", "second"]] {
        let directory = tempfile::tempdir()?;
        for name in names {
            let root = directory.path().join(name);
            std::fs::create_dir(&root)?;
            std::fs::write(
                root.join("fxmanifest.lua"),
                "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'test.js', 'test.lua'}",
            )?;
            std::fs::write(root.join("test.js"), "exports('echo', value => value)")?;
            std::fs::write(root.join("test.lua"), "")?;
        }
        let mut config = ServerConfig::default();
        config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
        config.start_resources = names.iter().map(|&name| name.into()).collect();
        let runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
        let lua = runtime.lifecycle.resources.borrow()[0].test_lua().clone();
        let _entered = crate::scripting::script_host::enter(&lua);
        for length in [10, 70_000, 1_000_000] {
            std::thread::sleep(Duration::from_millis(30));
            let same: bool = lua
                .load(format!(
                    "local text = ('a'):rep({length}) return exports.first:echo(text) == text"
                ))
                .eval()?;
            assert!(same);
        }
    }
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_restarts_from_the_console_use_the_newest_files() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("probe");
    std::fs::create_dir(&root)?;
    std::fs::write(
        root.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'test.js', 'test.lua'}",
    )?;
    std::fs::write(root.join("test.lua"), "path = GetResourcePath('probe')")?;
    let script = |version: u32| {
        std::fs::write(
            root.join("test.js"),
            format!(
                "exports('probe', () => [{version}, GetResourcePath('probe'), typeof GetPlayerName])"
            ),
        )
    };
    script(1)?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["probe".into()];
    let resources = directory.path().canonicalize()?;
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(&resources)?, &config)?;
    let metrics = crate::metrics::Metrics::default();
    for (before, during) in [(2, None), (3, Some(4))] {
        script(before)?;
        runtime.resource_command(ResourceCommand::Ensure("probe".into()), Vec::new());
        let old = runtime.lifecycle.resources.borrow()[0].clone();
        assert!(old.active.get());
        runtime.tick(&metrics);
        assert!(
            runtime
                .lifecycle
                .booted_nodes
                .borrow()
                .contains_key("probe")
        );
        if let Some(version) = during {
            script(version)?;
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while !runtime.waiting.is_empty() {
            ensure!(Instant::now() < deadline, "the resource did not restart");
            runtime.tick(&metrics);
        }
        assert!(runtime.lifecycle.notifications.borrow().is_empty());
        assert!(!old.active.get());
        assert!(runtime.lifecycle.booted_nodes.borrow().is_empty());
        let started = runtime.lifecycle.resources.borrow()[0].clone();
        let lua = started.test_lua().clone();
        let _entered = crate::scripting::script_host::enter(&lua);
        let (version, matches): (u32, bool) = lua
            .load(
                "local r = exports.probe:probe() return r[1], r[2] == path and r[3] == 'function'",
            )
            .eval()?;
        assert_eq!(version, during.unwrap_or(before));
        assert!(matches);
    }
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn citizen_functions_are_native_and_add_ons_stay_locked() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("probe");
    std::fs::create_dir(&root)?;
    std::fs::write(
        root.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'test.js', 'test.lua'}",
    )?;
    std::fs::write(
        root.join("test.js"),
        r#"
const assert = require('assert');
for (const [name, value] of Object.entries(Citizen)) {
    if (name === 'makeRefFunction' || name === 'getRefFunction') continue;
    assert.equal(String(value), `function ${name}() { [native code] }`);
    assert(value instanceof Function && value.length === 0);
}
assert.equal(Object.keys(Citizen).length, 34);
assert.equal(Citizen.invokeNative('0x7ebb9929', 'command.x'), false);
assert.equal(Citizen.invokeNative(null), false);
assert.throws(() => Citizen.invokeNative(), /needs at least a hash string/);
assert.equal(Object.getPrototypeOf(Citizen.resultAsString()), null);
assert.equal(Object.getPrototypeOf(Citizen.trace.prototype), Object.prototype);
const reference = Citizen.makeRefFunction((a, b) => [a + b]);
assert.deepEqual(msgpack_unpack(Citizen.makeFunctionReference(reference)(msgpack_pack([2, 3]))), [[5]]);
const host = 1, input = 2;
assert.equal(host + input, 3);
assert.throws(() => process.dlopen({ exports: {} }, 'x.node'), { code: 'ERR_ACCESS_DENIED' });
"#,
    )?;
    std::fs::write(
        root.join("test.lua"),
        "present = {} for _, name in ipairs({'DropPlayer', 'GetResourceState', 'ApplyPedOverlay'}) do present[#present + 1] = tostring(rawget(_G, name)) end",
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["probe".into()];
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
    let globals = runtime.lifecycle.resources.borrow()[0].test_lua().globals();
    assert_eq!(globals.get::<Vec<String>>("present")?, ["nil"; 3]);
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_timer_order_refresh_and_sleep() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let dir = directory.path().join("timers");
    std::fs::create_dir(&dir)?;
    std::fs::write(
        dir.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.js'",
    )?;
    std::fs::write(
        dir.join("test.js"),
        r#"
        let result = '';
        const sleeper = setTimeout(() => { throw Error('early wake'); }, 60000);
        let ticks = 0;
        const tick = setTick(() => {
            if (++ticks === 2) clearTick(tick);
        });
        const repeat = setInterval(() => {
            result += 'a';
            clearInterval(repeat);
            clearTimeout(canceled);
            setTimeout(() => {
                if (ticks !== 2 || result !== 'ab') throw Error('timer order ' + result);
                sleeper.refresh();
            }, 0);
        }, 0);
        const canceled = setTimeout(() => { throw Error('canceled'); }, 0);
        setTimeout(() => { result += 'b'; }, 0).refresh();
    "#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["timers".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
    let metrics = crate::metrics::Metrics::default();
    let ticks = Rc::clone(&runtime.lifecycle.ticks);
    for _ in 0..2 {
        assert!(
            ticks
                .borrow()
                .deadline()
                .is_some_and(|t| t <= Instant::now())
        );
        runtime.tick(&metrics);
    }
    assert!(
        ticks
            .borrow()
            .deadline()
            .is_some_and(|t| t > Instant::now() + Duration::from_secs(30))
    );
    let node = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    assert!(node.node.borrow().as_ref().unwrap().tick().is_none());
    assert!(node.sleeping_host(Instant::now()));
    assert_eq!(runtime.names().collect::<Vec<_>>(), ["timers"]);
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_stream_pipelines_preserve_bytes_and_report_errors() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let resource = dir.path().join("streams");
    std::fs::create_dir(&resource)?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'start.js','verify.js'}",
    )?;
    std::fs::write(
        resource.join("start.js"),
        r#"
        for (const [id, name] of [['node:vm', 'runInThisContext'], ['node:worker_threads', 'Worker'], ['node:child_process', 'spawn']]) {
            require('assert').throws(() => new (require(id)[name])(), {code: 'ERR_ACCESS_DENIED'});
        }
        if (Function('return process')() !== process) throw Error('wrong scope');
        require('assert').throws(() => Buffer.constructor('return process'), /Code generation/);
        const stream = require('stream');
        const { Readable, Writable, Transform, PassThrough } = require('node:stream');
        if (stream !== require('node:stream') || stream.promises !== require('stream/promises')) throw Error('alias');
        const chunks = [];
        const output = new Writable({write(chunk, encoding, done) { chunks.push(chunk); done(); }});
        const input = Readable.from(Array.from({length: 40}, (_, i) => Buffer.from([i, 0, 255])));
        const transform = new Transform({ transform(chunk, encoding, done) { done(null, chunk.slice(1)); }});
        let complete = false, failed = false;
        require('node:stream/promises').pipeline(input, new PassThrough(), transform, output)
            .then(() => { complete = true; });
        stream.pipeline(Readable.from(['x']), new Writable({write(data, enc, done) { done(Error('probe')); }}),
            error => { failed = error?.message === 'probe'; });
    "#,
    )?;
    std::fs::write(
        resource.join("verify.js"),
        r#"
        if (!complete || !failed || !output.writableFinished || Buffer.concat(chunks).toString('hex') !== '00ff'.repeat(40))
            throw Error('stream pipeline failed');
    "#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(dir.path())?, &config)?;
    runtime.lifecycle.start_one("streams", 0)?;
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_builtins_are_shared_with_nested_commonjs_without_host_access() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("buffers");
    std::fs::create_dir_all(resource.join("node_modules/codec"))?;
    let outside = directory.path().join("outside.txt");
    std::fs::write(&outside, "outside")?;
    std::fs::hard_link(&outside, resource.join("node_modules/codec/linked.txt"))?;
    std::fs::hard_link(outside, resource.join("link.txt"))?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.js'",
    )?;
    std::fs::write(
        resource.join("node_modules/codec/check.mjs"),
        r#"
        import crypto, { createHash } from 'node:crypto';
        import { Buffer } from 'buffer';
        import fs from 'node:fs';
        export const digest = createHash('sha256').update(Buffer.from('abc')).digest('hex');
        export { crypto, fs };
        "#,
    )?;
    std::fs::write(
        resource.join("node_modules/codec/index.js"),
        r#"
        const assert = require('assert/strict');
        for (const id of ['crypto', 'http', 'https', 'net', 'process', 'async_hooks', 'util',
                'stream/web', 'querystring', 'url', 'zlib', 'string_decoder', 'timers', 'os', 'domain']) {
            assert.equal(require(id), require('node:' + id));
            assert.equal(require.resolve(id), id);
        }
        assert.equal(require('process'), process);
        assert.equal(process.argv.length, 0);
        assert.equal(process.argv.indexOf('--'), -1);
        assert.equal(process.stdout.isTTY, false);
        assert.equal(typeof require('os').release(), 'string');
        assert.equal(typeof require('domain').create, 'function');
        assert.equal(process.hrtime(process.hrtime()).length, 2);
        assert.equal(typeof process.hrtime.bigint(), 'bigint');
        const esm = require('./check.mjs');
        assert.equal(esm.crypto, require('crypto'));
        assert.equal(esm.fs, require('fs'));
        assert.equal(esm.digest,
            'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
        const zip = require('zlib');
        assert.equal(zip.gunzipSync(zip.gzipSync('round trip')).toString(), 'round trip');
        module.exports = require('node:buffer');
        "#,
    )?;
    std::fs::write(
        resource.join("test.js"),
        r#"
        if (typeof gc !== 'undefined') throw Error('host garbage collector exposed');
        const original = globalThis.Headers;
        if (typeof original !== 'function' || new original({x: 'ok'}).get('x') !== 'ok') throw Error('headers');
        globalThis.Headers = class CustomHeaders {};
        if (Headers.name !== 'CustomHeaders') throw Error('global override');
        globalThis.Headers = original;
        const codec = require('codec');
        if (codec !== require('buffer') || codec.Buffer !== Buffer || require.resolve('buffer') !== 'buffer') throw Error('alias');
        const bytes = Buffer.from('00c3a1ff', 'hex');
        const view = bytes.slice(1, 3);
        if (view.toString() !== 'á' || Buffer.byteLength('á') !== 2) throw Error('utf8');
        if (!Buffer.isBuffer(view) || !Buffer.from('AMOh/w==', 'base64').equals(bytes)) throw Error('binary');
        view[0] = 65;
        if (bytes[1] !== 65 || Buffer.concat([Buffer.alloc(1, 255), view]).toString('hex') !== 'ff41a1') throw Error('view');
        if (Object.keys(process.env).length || process.binding || process.getBuiltinModule) throw Error('process access');
        const assert = require('node:assert/strict');
        const {EventEmitter} = require('node:events');
        assert.equal(EventEmitter, require('events'));
        const emitter = new EventEmitter();
        let calls = 0;
        emitter.once('ready', () => calls++);
        emitter.emit('ready');
        emitter.emit('ready');
        assert.equal(calls, 1);
        const dns = require('node:dns');
        assert.equal(dns, require('dns'));
        dns.setDefaultResultOrder('ipv4first');
        assert.equal(dns.getDefaultResultOrder(), 'ipv4first');
        assert.equal(require('node:dns/promises'), dns.promises);
        let resolved, literal;
        dns.lookup('127.0.0.1', (err, address) => { if (!err) resolved = address; });
        dns.promises.lookup('::1').then(result => { literal = result.family; });
        const fs = require('node:fs');
        assert.equal(fs, require('fs'));
        assert.throws(() => fs.readFileSync('../secret'), {code: 'ERR_ACCESS_DENIED'});
        assert.equal(typeof require('net').connect, 'function');
        assert.equal(require('node:fs/promises'), fs.promises);
        assert.equal(process.allowedNodeEnvironmentFlags, process.allowedNodeEnvironmentFlags);
        assert.ok(process.allowedNodeEnvironmentFlags.has('--max-old-space-size'));
        const dir = require('node:path').join(GetResourcePath(GetCurrentResourceName()), 'node_modules');
        assert.throws(() => fs.readFileSync(0), {code: 'ERR_ACCESS_DENIED'});
        assert.throws(() => fs.writeFileSync(require('path').join(dir, '..', '..', 'other.txt'), 'x'), {code: 'ERR_ACCESS_DENIED'});
        assert.throws(() => fs.readFileSync(require('path').join(dir, '..', 'link.txt')), {code: 'ERR_ACCESS_DENIED'});
        const files = fs.readdirSync(dir, {withFileTypes: true});
        assert.equal(files[0].name, 'codec');
        assert(files[0].isDirectory());
        assert.equal(require('path').relative(dir, files[0].parentPath), '');
        const canonical = fs.realpathSync(dir);
        assert.equal(fs.readdirSync(canonical)[0], 'codec');
        const local = require('path').join(dir, 'roundtrip.txt');
        fs.writeFileSync(local, 'inside');
        assert.equal(fs.readFileSync(require('path').join(canonical, 'roundtrip.txt'), 'utf8'), 'inside');
        fs.unlinkSync(local);
        assert.throws(() => fs.readdirSync(dir, {recursive: true}), {code: 'ERR_ACCESS_DENIED'});
        assert.throws(() => fs.opendirSync(dir, {recursive: true}), {code: 'ERR_ACCESS_DENIED'});
        assert.throws(() => fs.readdirSync('../'));
        assert.throws(() => fs.readdirSync('C:/'));
        on('onResourceStart', () => {
            assert.equal(resolved, '127.0.0.1');
            assert.equal(literal, 6);
        });
        "#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
    runtime.lifecycle.start_one("buffers", 0)?;
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_accepts_portable_windows_paths_without_escaping_the_resource() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().canonicalize()?;
    let resource = root.join("[standalone]/probe");
    std::fs::create_dir_all(resource.join("html/assets"))?;
    std::fs::write(resource.join("html/assets/logo.png"), "asset")?;
    std::fs::write(root.join("outside.txt"), "outside")?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.js'",
    )?;
    std::fs::write(
        resource.join("test.js"),
        r#"
        const assert = require('node:assert/strict');
        const fs = require('node:fs');
        const { join } = require('node:path');
        const root = GetResourcePath(GetCurrentResourceName());
        assert(root.startsWith('//?/'));
        const files = fs.readdirSync(join(root, 'html', 'assets'), {withFileTypes: true});
        assert(files[0].isFile());
        assert.equal(files[0].name, 'logo.png');
        assert.equal(fs.readFileSync(root + '/html/assets/logo.png', 'utf8'), 'asset');
        for (const outside of [root + '/../../outside.txt', join(root, '..', '..', 'outside.txt')]) {
            assert.throws(() => fs.readFileSync(outside), {code: 'ERR_ACCESS_DENIED'});
        }
        require('node:fs/promises').mkdir(join(root, 'tmp'), { recursive: true });
        "#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(&root)?, &config)?;
    runtime.lifecycle.start_one("probe", 0)?;
    let metrics = crate::metrics::Metrics::default();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !resource.join("tmp").is_dir() && Instant::now() < deadline {
        runtime.tick(&metrics);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(resource.join("tmp").is_dir());
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_exports() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resource = root.join("oxmysql");
    std::fs::create_dir(&resource)?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nversion '2.14.4'\nserver_script 'build.js'",
    )?;
    let bundle = std::env::var_os("OXMYSQL_JS");
    let script = match &bundle {
            Some(path) => std::fs::read_to_string(path)?,
            None => r#"
                if (Object.keys(process.env).length || process.binding || process.getBuiltinModule) throw Error('process access');
                for (const operation of [() => require('fs').readFileSync('../secret'), () => require('fs').writeFileSync('../other', 'x')]) {
                    try { operation(); throw Error('access'); }
                    catch (error) { if (error.code !== 'ERR_ACCESS_DENIED') throw error; }
                }
                let ready = false;
                setTimeout(() => { ready = true; }, 0);
                exports('isReady', () => ready);
                exports('sum', (a, b) => a + b);
                exports('awaitConnection', () => new Promise(() => {}));
                exports('deferred', value => new Promise(resolve => setTimeout(resolve, 0, value)));
                exports('fail', () => new Promise((_, reject) => setTimeout(reject, 0, Error('rejected'))));
                exports('immediate', async () => false);
            "#.to_owned(),
        };
    let hash = crate::scripting::node::script_digest(script.as_bytes());
    std::fs::write(resource.join("build.js"), script)?;
    std::fs::create_dir(root.join("probe"))?;
    std::fs::write(
        root.join("probe/fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    std::fs::write(
        root.join("probe/probe.lua"),
        "function ready() return exports.oxmysql:isReady() end",
    )?;
    let config_path = root.join("server.toml");
    let executable = std::env::var("NODE_EXECUTABLE")?;
    std::fs::write(
        &config_path,
        format!(
            "node_executable = '{executable}'\nstart_resources = ['oxmysql', 'probe']\n[node_module_sha256]\noxmysql = '{hash}'"
        ),
    )?;
    let config = ServerConfig::load(&config_path)?;
    let catalog = ResourceCatalog::discover(root)?;
    let mut runtime = ScriptRuntime::start(&catalog, &config)?;
    assert_eq!(catalog.names().collect::<Vec<_>>(), ["oxmysql", "probe"]);
    assert!(runtime.names().eq(catalog.registry_names()));
    let probe = Rc::clone(&runtime.lifecycle.resources.borrow()[1]);
    probe
        .test_lua()
        .load(
            r#"
            assert(ready() == false)
            Citizen.CreateThreadNow(function()
                waiting = true
                connected = pcall(function() return exports.oxmysql:awaitConnection() end)
            end)
            assert(waiting and connected == nil)
        "#,
        )
        .exec()?;
    if bundle.is_none() {
        probe
            .test_lua()
            .load(
                r#"
                Citizen.CreateThreadNow(function()
                    local result = exports.oxmysql:deferred(6)
                    total = exports.oxmysql:sum(result, 2)
                    next_result = exports.oxmysql:deferred(12)
                end)
                Citizen.CreateThreadNow(function()
                    success = pcall(function() return exports.oxmysql:fail() end)
                end)
                Citizen.CreateThreadNow(function()
                    immediate = exports.oxmysql:immediate()
                end)
                assert(total == nil and success == nil and immediate == nil)
            "#,
            )
            .exec()?;
    }
    let metrics = crate::metrics::Metrics::default();
    runtime.tick(&metrics);
    if bundle.is_some() {
        std::thread::sleep(Duration::from_millis(1200));
        runtime.tick(&metrics);
        probe.test_lua().load("assert(ready() == false)").exec()?;
    } else {
        probe
                .test_lua()
                .load("assert(ready() == true); assert(total == 8); assert(success == false); assert(immediate == false)")
                .exec()?;
        runtime.tick(&metrics);
        probe
            .test_lua()
            .load(
                r#"
                assert(next_result == 12)
                received = 0
                for index = 1, 100 do
                    Citizen.CreateThreadNow(function()
                        if exports.oxmysql:deferred(index) == index then received = received + 1 end
                    end)
                end
                assert(received == 0)
            "#,
            )
            .exec()?;
        runtime.tick(&metrics);
        probe
            .test_lua()
            .load("assert(received == 100 and ready())")
            .exec()?;
    }
    probe.test_lua().load("assert(connected == nil)").exec()?;
    runtime.lifecycle.stop_one("oxmysql")?;
    probe.test_lua().load("assert(connected == false)").exec()?;
    std::fs::write(resource.join("build.js"), "throw Error('wrong digest')")?;
    let error = runtime
        .lifecycle
        .start_one("oxmysql", 0)
        .err()
        .expect("digest mismatch must fail");
    assert!(format!("{error:#}").contains("SHA-256 mismatch"));
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_calls_nested_functions_returned_by_lua_exports_and_callbacks() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    for (resource, script) in [("provider", "core.lua"), ("probe", "probe.js")] {
        let dir = root.join(resource);
        std::fs::create_dir(&dir)?;
        std::fs::write(
            dir.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\nserver_script '{script}'"),
        )?;
    }
    std::fs::write(
        root.join("provider/core.lua"),
        r#"
exports('GetCoreObject', function(delayed)
    if delayed then Wait(0) end
    return {
        label = 'core',
        Functions = {
            GetQBPlayers = function()
                return {{id = 7, Functions = {GetName = function() return 'Ada' end}}}
            end,
            make = function(n) return function(value) return n + value end end,
            empty = function() end,
        },
        list = {false, function(x) return x * 2 end},
    }
end)
exports('plain', function() return {{value = false}, {value = 42}} end)
exports('unusual', function()
    return {
        text = {'\xff\x01\xc8', '\xe2\x82', 'é\xff', 'a\xe9b'},
        numbers = {0 / 0, math.huge, -math.huge, 1.5},
    }
end)
exports('failed', function() Wait(0) error('expected') end)
exports('broken', function() error('hidden') end)
exports('pair', function() return 1, 2 end)
exports('later', function() return function(value) Wait(0) return value + 1 end, function() Wait(0) error('refused') end end)
"#,
    )?;
    std::fs::write(
        root.join("probe/probe.js"),
        r#"
const assert = require('node:assert/strict');
function verify(core) {
    assert.equal(core.label, 'core');
    assert.equal(core.list[0], false);
    assert.equal(core.list[1](21), 42);
    const players = core.Functions.GetQBPlayers();
    assert.equal(players[0].id, 7);
    assert.equal(players[0].Functions.GetName(), 'Ada');
    assert.equal(core.Functions.make(12)(30), 42);
    assert.equal(core.Functions.empty(), null);
}
const provider = exports.provider;
verify(provider.GetCoreObject(false));
assert.deepEqual(provider.plain(), [{value: false}, {value: 42}]);
assert.deepEqual(provider.unusual(), {
    text: ['ÿ\u0001Ȁ', '₀', 'éÿ', 'a颀'], numbers: [NaN, Infinity, -Infinity, 1.5]
});
assert.deepEqual(provider.pair(), [1, 2]);
assert.throws(() => provider.broken(), {
    message: 'An error occurred while calling export broken of resource provider - see above for details'
});
assert.throws(() => provider.missing(), /No such export missing in resource provider/);
assert.throws(() => GetPlayerName(null), {
    message: 'native 00000000406b4b20: Argument at index 0 was null.'
});
let result = 'pending';
exports('status', () => result);
const [later, refuse] = provider.later();
Promise.all([later(41).then(value => assert.equal(value, 42)), refuse().then(assert.fail, error => assert.match(error, /refused/)),
    provider.GetCoreObject(true).then(verify), provider.failed().then(assert.fail, error => assert.match(error, /^\^1SCRIPT ERROR: @provider.*expected/))])
    .then(() => result = 'ok', error => result = String(error));
"#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["provider".into(), "probe".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    let lua = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    let metrics = crate::metrics::Metrics::default();
    for _ in 0..20 {
        runtime.tick(&metrics);
        let status: String = lua
            .test_lua()
            .load("return exports.probe:status()")
            .eval()?;
        if status != "pending" {
            assert_eq!(status, "ok");
            return Ok(());
        }
    }
    anyhow::bail!("Lua exports did not settle")
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_oxmysql_callbacks() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let mysql = root.join("oxmysql");
    let probe = root.join("probe");
    std::fs::create_dir(&mysql)?;
    std::fs::create_dir(&probe)?;
    std::fs::write(
        mysql.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'fake.lua'",
    )?;
    std::fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.js'",
    )?;
    std::fs::write(
        mysql.join("fake.lua"),
        r#"
exports('query', function(sql, params, callback, name, returnErrors)
    assert(name == 'probe' and returnErrors)
    Citizen.SetTimeout(0, function()
        if sql == 'valid' then callback(params[1]) else callback(nil, 'rejected') end
    end)
end)
"#,
    )?;
    std::fs::write(
        probe.join("probe.js"),
        r#"
let success, failure;
exports.oxmysql.query('valid', [42], (value, error) => {
    if (error) throw Error(error);
    success = value;
}, GetCurrentResourceName(), true);
exports.oxmysql.query('invalid', null, (value, error) => {
    if (value != null) throw Error('unexpected database result');
    failure = error;
}, GetCurrentResourceName(), true);
exports('complete', () => success === 42 && failure === 'rejected');
"#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["oxmysql".into(), "probe".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    let lua = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    let metrics = crate::metrics::Metrics::default();
    for _ in 0..10 {
        runtime.tick(&metrics);
        if lua
            .test_lua()
            .load("return exports.probe:complete()")
            .eval::<bool>()?
        {
            return Ok(());
        }
    }
    anyhow::bail!("OxMySQL callbacks did not complete")
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_command() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("voice");
    std::fs::create_dir(&resource)?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'mute.js', 'probe.lua'}",
    )?;
    let command = match std::env::var_os("PMA_MUTE_JS") {
            Some(path) => std::fs::read_to_string(path)?,
            None => r#"
                RegisterCommand('muteply', (source, args, raw) => {
                    if (raw !== 'muteply 7 1') throw Error('command text');
                    const id = Number(args[0]);
                    if (!exports[GetCurrentResourceName()].isValidPlayer(id)) return;
                    const mute = !MumbleIsPlayerMuted(id);
                    Player(id).state.muted = mute;
                    MumbleSetPlayerMuted(id, mute);
                    emit('muted', mute);
                    emit('pma-voice:playerMuted', id, source, mute, Number(args[1]));
                    setTimeout(() => { MumbleSetPlayerMuted(id, false); emit('muted', false); }, 1);
                    GlobalState.muteProbe = [id, mute];
                    const current = GlobalState.muteProbe;
                    if (current[0] !== id || current[1] !== mute) throw Error('shared state round trip');
                    const cancelled = setImmediate(() => { throw Error('cancelled immediate ran'); });
                    clearImmediate(cancelled);
                    setImmediate(value => GlobalState.set('immediateProbe', value, true), id);
                }, true);
            "#
            .to_owned(),
        };
    std::fs::write(resource.join("mute.js"), " ".repeat(1024 * 1024) + &command)?;
    std::fs::write(
        resource.join("probe.lua"),
        r#"
            AddEventHandler('muted', function(value) lastMute = value end)
            exports('isValidPlayer', function(id)
                if id == 7 then return {radio = 1} end
            end)
            AddEventHandler('pma-voice:playerMuted', function(id, caller, muted, seconds)
                received = id == 7 and caller == 0 and muted == true and seconds == 1
            end)
        "#,
    )?;
    let config_path = directory.path().join("server.toml");
    let executable = std::env::var("NODE_EXECUTABLE")?;
    std::fs::write(
        &config_path,
        format!("node_executable = '{executable}'\nstart_resources = ['voice']"),
    )?;
    let config = ServerConfig::load(&config_path)?;
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
    let old = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    for input in ConsoleInput::line("muteply 7 1") {
        runtime.registry.admin.terminal(input);
    }
    runtime.apply_commands();
    old.test_lua()
        .load("assert(received); assert(lastMute == true)")
        .exec()?;
    let metrics = crate::metrics::Metrics::default();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        runtime.tick(&metrics);
        if old
            .test_lua()
            .load("return lastMute == false")
            .eval::<bool>()?
        {
            if std::env::var_os("PMA_MUTE_JS").is_none() {
                old.test_lua()
                        .load("assert(GlobalState.muteProbe[1] == 7 and GlobalState.muteProbe[2]); assert(GlobalState.immediateProbe == 7)")
                        .exec()?;
            }
            return Ok(());
        }
    }
    anyhow::bail!("timed unmute did not reach MumbleSetPlayerMuted")
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_commonjs() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let demo = root.join("demo");
    let fixture = std::path::Path::new("tests/fixtures/commonjs_probe");
    fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> Result<()> {
        std::fs::create_dir(to)?;
        for item in std::fs::read_dir(from)? {
            let item = item?;
            let dest = to.join(item.file_name());
            if item.file_type()?.is_dir() {
                copy_tree(&item.path(), &dest)?;
            } else {
                std::fs::copy(item.path(), dest)?;
            }
        }
        Ok(())
    }
    copy_tree(
        std::path::Path::new("tests/fixtures/npm_probe"),
        &root.join("packages"),
    )?;
    copy_tree(fixture, &demo)?;
    let unused = root.join("packages/node_modules/unused.js");
    std::fs::File::create(unused)?.set_len(4 * 1024 * 1024 + 1)?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources.push("demo".into());
    let catalog = ResourceCatalog::discover(root)?;
    let runtime = ScriptRuntime::start(&catalog, &config)?;
    assert_eq!(runtime.names().collect::<Vec<_>>(), ["demo"]);
    runtime.lifecycle.start_one("packages", 0)?;
    assert!(runtime.names().any(|name| name == "packages"));
    runtime.lifecycle.stop_one("packages")?;
    runtime.lifecycle.stop_one("demo")?;
    std::fs::write(root.join("private.json"), "42")?;
    let entry = root.join("packages/server.js");
    for invalid in [
        "./node_modules/unused.js",
        "../private.json",
        "C:/private.json",
    ] {
        std::fs::write(&entry, format!("require('{invalid}');"))?;
        runtime.lifecycle.start_one("packages", 0)?;
        assert_eq!(BROKEN_SCRIPTS.take(), ["server.js"]);
        runtime.lifecycle.stop_one("packages")?;
    }
    std::fs::write(root.join("packages/loaded.json"), "42")?;
    std::fs::write(
        entry,
        "if (require('./loaded.json') !== 42) throw Error('restart');",
    )?;
    runtime.lifecycle.start_one("packages", 0)?;
    runtime.lifecycle.stop_one("packages")?;
    std::fs::write(demo.join("server/main.js"), "require('../../private.json')")?;
    runtime.lifecycle.start_one("demo", 0)?;
    assert_eq!(BROKEN_SCRIPTS.take(), ["server/main.js"]);
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_module_folders_and_package_boundaries() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("paths");
    for (path, source) in [
        (
            "fxmanifest.lua",
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'main.js'",
        ),
        ("package.json", r##"{"imports":{"#x":"./value.js"}}"##),
        ("value.js", "module.exports = 'root';"),
        ("a.js", "module.exports = 'file';"),
        ("a/index.js", "module.exports = 'folder';"),
        ("a/nested/up.js", "module.exports = require('..');"),
        (
            "app_node_modules/package.json",
            r##"{"imports":{"#x":"./value.js"}}"##,
        ),
        ("app_node_modules/value.js", "module.exports = 'local';"),
        (
            "app_node_modules/node_modules/dependency.js",
            "module.exports = 'nested';",
        ),
        (
            "app_node_modules/probe.js",
            "module.exports = require('#x') + '|' + require('dependency');",
        ),
        ("node_modules/dependency.js", "module.exports = 'root';"),
        (
            "main.js",
            r#"
for (const [id, expected] of [['./a', 'file'], ['./a/', 'folder'], ['./a/.', 'folder'],
                              ['./a/nested/..', 'folder'], ['./a/nested/up.js', 'folder'],
                              ['./a/index.js', 'folder'], ['./app_node_modules/probe.js', 'local|nested']]) {
    const value = require(id);
    if (value !== expected) throw Error(id + ' loaded ' + value);
}
let code;
try { require('./value.js/'); } catch (error) { code = error.code; }
if (code !== 'MODULE_NOT_FOUND') throw Error('file with trailing slash: ' + code);
"#,
        ),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().context("missing fixture folder")?)?;
        std::fs::write(path, source)?;
    }
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["paths".into()];
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
    assert_eq!(runtime.names().collect::<Vec<_>>(), ["paths"]);
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_lifecycle() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("demo");
    std::fs::create_dir_all(resource.join("server"))?;
    let provider = directory.path().join("provider");
    std::fs::create_dir(&provider)?;
    std::fs::write(
        provider.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
    )?;
    std::fs::write(
        provider.join("server.lua"),
        "exports('double', function(value) return value * 2 end)",
    )?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\ndependency 'provider'\nserver_script 'server/*.js'\nshared_script 'shared.js'",
    )?;
    std::fs::write(
        resource.join("shared.js"),
        "let count = 0; on('add', n => count += n)",
    )?;
    let server = resource.join("server/main.js");
    std::fs::write(
        &server,
        r#"
            if (Object.keys(process.env).length || typeof bridge !== 'undefined') throw Error('host access');
            if (GetCurrentResourceName() !== 'demo' || GetGameName() !== 'fxserver' || !IsDuplicityVersion()) throw Error('identity');
            if (GetResourceState('provider') !== 'started' || exports.provider.double(21) !== 42) throw Error('dependency');
            if (GetHashKey('adder') !== -1216765807) throw Error('named native');
            if (Citizen.invokeNative('98eff6f1', 'adder', Citizen.resultAsInteger()) !== -1216765807) throw Error('raw native');
            if (Citizen.invokeNativeByHash(0, 0x3ac90869, 0, Citizen.resultAsInteger()) !== 0) throw Error('hash words');
            if (JSON.stringify(GetAllObjects()) !== '[]') throw Error('object native');
            if (JSON.stringify(GetEntityCoords(0)) !== '[0,0,0]') throw Error('vector native');
            try { GetGamePool(null); throw Error('missing native error'); }
            catch (error) { if (!error.message.includes('Argument at index 0 was null')) throw error; }
            if (Citizen.invokeNative(0x6ccd2564, 'sv_licensekey', 'fallback', Citizen.resultAsString()) !== 'fallback') throw Error('private convar access');
            for (const [id, name] of [['vm', 'runInThisContext'], ['child_process', 'execSync']]) {
                try { require(id)[name]('1'); throw Error('host access'); } catch (error) {
                    if (error.code !== 'ERR_ACCESS_DENIED') throw error;
                }
            }
            if (require('path').basename('folder/example.js') !== 'example.js') throw Error('path');
            const received = [];
            const capture = label => (bytes, sender) => received.push([label, Array.from(bytes), sender, source]);
            if (addRawEventListener !== addRawEventHandler) throw Error('raw alias');
            setMaxRawEventListeners(0);
            addRawEventListener('probe:raw11', capture('a'));
            addRawEventHandler('probe:raw11', capture('b'));
            on('probe:raw11', (bytes, n) => received.push(['decoded', Array.from(new Uint8Array(bytes)), n, source]));
            emit('probe:raw11', Uint8Array.of(0, 255, 65).buffer, 7);
            const packet = [146, 196, 3, 0, 255, 65, 7];
            const expected = [['a', packet, '', ''], ['b', packet, '', ''], ['decoded', [0, 255, 65], 7, '']];
            if (JSON.stringify(received) !== JSON.stringify(expected)) throw Error('raw dispatch ' + JSON.stringify(received));
            emit('add', 3);
            on('onResourceStart', name => {
                if (GetResourceState(name) !== 'starting' || count !== 3) throw Error('startup');
                count++;
            });
            on('onServerResourceStart', name => {
                if (GetResourceState(name) !== 'started' || count !== 4) throw Error('started');
                if (GetHashKey('adder') !== -1216765807) throw Error('native during start event');
            });
            on('onResourceStop', name => console.log('stopping', name));
        "#,
    )?;
    let catalog = ResourceCatalog::discover(directory.path())?;
    let config_path = directory.path().join("server.toml");
    let executable = std::env::var("NODE_EXECUTABLE")?;
    std::fs::write(
        &config_path,
        format!("node_executable = '{executable}'\nstart_resources = ['demo']"),
    )?;
    let config = ServerConfig::load(&config_path)?;
    let mut runtime = ScriptRuntime::start(&catalog, &config)?;
    let metrics = crate::metrics::Metrics::default();
    for command in ["restart demo", "stop demo"] {
        assert_eq!(catalog.names().collect::<Vec<_>>(), ["demo", "provider"]);
        assert!(runtime.names().eq(catalog.registry_names()));
        let old = runtime
            .lifecycle
            .resources
            .borrow()
            .iter()
            .find(|resource| resource.name.as_ref() == "demo")
            .cloned()
            .context("demo resource did not start")?;
        assert!(old.node.borrow().is_some());
        for input in ConsoleInput::line(command) {
            runtime.registry.admin.terminal(input);
        }
        runtime.apply_commands();
        while !runtime.waiting.is_empty() {
            runtime.tick(&metrics);
        }
        assert!(old.node.borrow().is_none());
    }
    assert_eq!(runtime.names().collect::<Vec<_>>(), ["provider"]);
    std::fs::write(
        &server,
        r#"
        let ticks = 0;
        setTick(() => { ticks++; throw Error('tick failure'); });
        setTimeout(() => { Promise.reject(Error('lost promise')); }, 0);
        setTimeout(() => {
            exports('ticks', () => ticks);
            RegisterCommand('late_command', () => { ticks = 1000; }, false);
            ExecuteCommand('late_command');
        }, 0);
        "#,
    )?;
    runtime.lifecycle.start_one("demo", 0)?;
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(10));
        runtime.tick(&metrics);
    }
    runtime.lifecycle.resources.borrow()[0]
        .test_lua()
        .load("assert(exports.demo:ticks() > 1000)")
        .exec()?;
    runtime.lifecycle.stop_one("demo")?;
    std::fs::write(&server, "throw Error('failed')")?;
    runtime.lifecycle.start_one("demo", 0)?;
    assert_eq!(BROKEN_SCRIPTS.take(), ["server/main.js"]);
    runtime.lifecycle.stop_one("demo")?;
    std::fs::write(
        &server,
        r#"
        const busy = until => { while (Date.now() < until); };
        busy(Date.now() + 700);
        for (let i = 0; i < 400; i++) { on('many' + i, () => {}); GetGameTimer(); }
        exports('size', value => value.length);
        exports('text', () => 'x'.repeat(2 * 1024 * 1024));
        "#,
    )?;
    runtime.lifecycle.start_one("demo", 0)?;
    runtime.lifecycle.resources.borrow()[0]
        .test_lua()
        .load(
            "assert(exports.demo:size(string.rep('x', 2 * 1024 * 1024)) == 2 * 1024 * 1024)
             assert(#exports.demo:text() == 2 * 1024 * 1024)",
        )
        .exec()?;
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_callbacks_stay_callable_until_their_holder_releases_them() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    for (resource, script) in [("holder", "holder.lua"), ("probe", "probe.js")] {
        let dir = root.join(resource);
        std::fs::create_dir(&dir)?;
        std::fs::write(
            dir.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\nserver_script '{script}'"),
        )?;
    }
    std::fs::write(
        root.join("holder/holder.lua"),
        r#"
local kept
exports('hold', function(callback) kept = callback end)
exports('drop', function(callbacks) return #callbacks end)
exports('invoke', function() return kept() end)
function send(first)
    local peer = exports.probe
    if first then peer:hold(function() return 'lua' end) end
    for _ = 1, 10 do
        local batch = {}
        for i = 1, 500 do batch[i] = function() return i end end
        assert(peer:drop(batch) == 500)
    end
    assert(peer:invoke() == 'lua')
    assert(peer:send(first) == 'js')
end
"#,
    )?;
    std::fs::write(
        root.join("probe/probe.js"),
        r#"
let kept;
exports('hold', callback => { kept = callback; });
exports('drop', callbacks => callbacks.length);
exports('invoke', () => kept());
exports('send', first => {
    const peer = exports.holder;
    if (first) peer.hold(() => 'js');
    for (let i = 0; i < 10; i++) {
        const count = peer.drop(Array.from({length: 500}, (_, n) => () => n));
        if (count !== 500) throw Error('Missing callbacks');
    }
    return peer.invoke();
});
"#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["holder".into(), "probe".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    let holder = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    let send: mlua::Function = holder.test_lua().globals().get("send")?;
    let metrics = crate::metrics::Metrics::default();
    for round in 0..20 {
        send.call::<()>(round == 0)?;
        runtime.tick(&metrics);
    }
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_imports_packages_with_every_module_format() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("packages");
    for (path, source) in [
        (
            "fxmanifest.lua",
            "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'main.js', 'classic.js', 'verify.js'}",
        ),
        (
            "node_modules/dual/package.json",
            r#"{"name":"dual","version":"1.2.3","exports":{".":{"import":"./index.mjs","require":"./index.cjs"},"./package.json":"./package.json"}}"#,
        ),
        ("node_modules/dual/index.mjs", "export default 'import';"),
        ("node_modules/dual/index.cjs", "module.exports = 'require';"),
        (
            "node_modules/modern/package.json",
            r#"{"type":"module","main":"lib/index.js"}"#,
        ),
        (
            "node_modules/modern/lib/index.js",
            "import { named } from 'legacy'; import { late } from './late.js'; export default class Modern {} export { named, late };",
        ),
        (
            "node_modules/modern/lib/late.js",
            "export let late = 0; setTimeout(() => { late = 1; }, 1);",
        ),
        (
            "node_modules/legacy/index.js",
            "exports.named = 7; exports.lazy = () => import('dual');",
        ),
        (
            "node_modules/legacy/bin",
            "#!/usr/bin/env node\nmodule.exports = 'bin';",
        ),
        (
            "node_modules/waiting/index.mjs",
            "export const value = await new Promise(resolve => setTimeout(() => resolve('waited'), 5));",
        ),
        (
            "node_modules/untyped/index.js",
            "export const value = import.meta.url;",
        ),
        (
            "cycle/first.js",
            "import './second.js'; import { DatabaseSync } from 'node:sqlite'; new DatabaseSync('local.db').close(); export class First {} export const third = import('./third.js');",
        ),
        (
            "cycle/second.js",
            "import { First } from './first.js'; export const first = import('./first.js').then(module => module.First === First);",
        ),
        (
            "cycle/third.js",
            "import { First } from './first.js'; export class Third extends First {}",
        ),
        (
            "node_modules/named/index.js",
            "const __dirname = import.meta.dirname; const require = 1; export default __dirname + require;",
        ),
        ("node_modules/broken/index.js", "module.exports = missing;"),
        ("node_modules/native/index.node", "not a library"),
        (
            "main.js",
            r#"
import assert from 'node:assert/strict';
import { createRequire, isBuiltin } from 'module';
import path from 'path';
import dual from 'dual';
import details from 'dual/package.json' with { type: 'json' };
import Modern, { named } from 'modern';
import * as legacy from 'legacy';
import { value } from 'waiting/index.mjs';
import { value as url } from 'untyped';
import named1 from 'named';
const require = createRequire(import.meta.url);
assert.equal(dual, 'import');
assert.equal(require('dual'), 'require');
assert.equal(details.version, '1.2.3');
assert.equal(named, 7);
assert(named1.endsWith('named1'));
assert.equal(legacy.default, require('legacy'));
assert.equal((await legacy.lazy()).default, 'import');
assert.equal(value, 'waited');
assert.equal(path.basename(import.meta.filename), 'main.js');
assert(url.startsWith('file:') && url.endsWith('/node_modules/untyped/index.js'));
const first = require('./cycle/first.js');
assert(new (await first.third).Third() instanceof first.First);
assert(await require('./cycle/second.js').first);
assert.equal(require('modern').default, Modern);
assert.equal(require('legacy/bin'), 'bin');
assert.equal(require(path.join(import.meta.dirname, 'node_modules/legacy')), legacy.default);
assert.equal(require.cache[require.resolve('legacy')].exports, legacy.default);
assert.throws(() => require('waiting/index.mjs'), { code: 'ERR_REQUIRE_ASYNC_MODULE' });
assert.throws(() => require('broken'), /missing is not defined/);
assert.throws(() => require('native'), { code: 'ERR_DLOPEN_DISABLED' });
assert.throws(() => require('absent'), { code: 'MODULE_NOT_FOUND' });
await assert.rejects(import('absent'), { code: 'MODULE_NOT_FOUND' });
assert.throws(() => require('child_process').spawn('cmd'), { code: 'ERR_ACCESS_DENIED' });
assert(isBuiltin('node:worker_threads'));
process.env.PACKAGE_MODE = 'test';
globalThis.fromModule = true;
"#,
        ),
        (
            "classic.js",
            "var classic = 1; import('modern').then(module => { classic = module.named; });",
        ),
        (
            "verify.js",
            "if (!fromModule || classic !== 7 || process.env.PACKAGE_MODE !== 'test') throw Error('order ' + classic);",
        ),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().context("missing fixture folder")?)?;
        std::fs::write(path, source)?;
    }
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
    runtime.lifecycle.start_one("packages", 0)?;
    assert!(BROKEN_SCRIPTS.take().is_empty());
    assert!(root.join("local.db").is_file());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_network_work_continues_between_server_ticks_and_wakes_the_server() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resource = root.join("network");
    std::fs::create_dir(&resource)?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'main.js', 'main.lua'}",
    )?;
    std::fs::write(
        resource.join("main.js"),
        r#"
const net = require('net');
const text = 'x'.repeat(100000);
exports('exchange', (count, progress) => new Promise((resolve, reject) => {
    const server = net.createServer(socket => socket.on('data', data => socket.write(data)));
    server.listen(0, '127.0.0.1', () => {
        let done = 0;
        const socket = net.connect(server.address().port, '127.0.0.1', () => socket.write('a'));
        socket.on('error', reject);
        socket.on('data', () => {
            done++;
            if (done % 100 === 0 && progress(done, text) !== text.length + done) reject(Error('wrong answer'));
            if (done === count) resolve(done);
            else socket.write('a');
        });
    });
}));
exports('echo', value => value);
"#,
    )?;
    std::fs::write(
        resource.join("main.lua"),
        r#"
calls = 0
function begin(count)
    Citizen.CreateThreadNow(function()
        finished = exports.network:exchange(count, function(done, text)
            calls = calls + 1
            return done + #text
        end)
    end)
end
"#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["network".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    let owner = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    let lua = owner.test_lua();
    let metrics = crate::metrics::Metrics::default();
    lua.load("begin(99)").exec()?;
    runtime.tick(&metrics);
    let awake = || runtime.lifecycle.ticks.borrow().awake_hosts().len();
    let deadline = Instant::now() + Duration::from_secs(5);
    while awake() == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(awake(), 1);
    for _ in 0..2 {
        runtime.tick(&metrics);
    }
    lua.load("assert(finished == 99 and calls == 0) finished = nil begin(2000)")
        .exec()?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut size = 1;
    while !lua.globals().contains_key("finished")? && Instant::now() < deadline {
        runtime.tick(&metrics);
        size = size * 7 % 200_003;
        lua.load(format!(
            "local text = ('y'):rep({size}) assert(exports.network:echo(text) == text)"
        ))
        .exec()?;
    }
    lua.load("assert(finished == 2000 and calls == 20)")
        .exec()?;
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn granted_node_resources_can_start_processes_and_workers() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("trusted");
    std::fs::create_dir(&root)?;
    std::fs::write(
        root.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'main.js'",
    )?;
    std::fs::write(root.join("bad.node"), "not a library")?;
    std::fs::write(
        root.join("main.js"),
        r#"
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { Worker } from 'node:worker_threads';
import { createRequire } from 'node:module';
assert.throws(() => createRequire(import.meta.url)('./bad.node'), { code: 'ERR_DLOPEN_FAILED' });
assert.equal(typeof execFileSync, 'function');
const worker = new Worker("require('worker_threads').parentPort.postMessage(42)", { eval: true });
assert.equal(await new Promise((resolve, reject) => worker.once('message', resolve).once('error', reject)), 42);
"#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    let catalog = ResourceCatalog::discover(directory.path())?;
    ScriptRuntime::start(&catalog, &config)?
        .lifecycle
        .start_one("trusted", 0)?;
    assert_eq!(BROKEN_SCRIPTS.take(), ["main.js"]);
    for name in [
        "add_unsafe_worker_permission",
        "add_unsafe_child_process_permission",
    ] {
        config.startup_commands.push(StartupCommand::Assign(
            ConsoleInput::single(&format!("{name} trusted")).context("missing command")?,
        ));
    }
    ScriptRuntime::start(&catalog, &config)?
        .lifecycle
        .start_one("trusted", 0)?;
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE"]
fn node_resources_use_listeners_pointer_natives_and_returned_functions() -> Result<()> {
    let directory = tempfile::tempdir()?;
    for (path, source) in [
        (
            "tools/fxmanifest.lua",
            "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'first.js', 'main.js'}",
        ),
        (
            "tools/first.js",
            "const fs = require('fs'); var util = require('util'); let path = 5; assert(typeof stream.Readable === 'function');",
        ),
        (
            "tools/main.js",
            r#"
const changes = [];
AddConvarChangeListener('tools_*', name => changes.push(name));
SetConvar('tools_mode', 'fast');
const shape = CreateColshapeCircle(1, 2, 3);
assert.deepEqual(GetColshapeCircleData(shape).slice(1), [1, 2, 3]);
assert.equal(GetVehicleColours(0).length, 2);
assert.deepEqual(msgpack.decode(msgpack.encode({ a: [1, 'b'] })), { a: [1, 'b'] });
assert.equal(typeof fs.readFileSync, 'function');
exports('changes', () => changes.join());
exports('counter', start => ({ next: () => ++start }));
exports('later', async start => ({ next: () => ++start }));
RegisterResourceBuildTaskFactory('tools', () => ({ shouldBuild: () => false, build() {} }));
"#,
        ),
        (
            "user/fxmanifest.lua",
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'main.lua'",
        ),
        (
            "user/main.lua",
            r#"
assert(exports.tools:changes() == 'tools_mode')
local counter = exports.tools:counter(4)
assert(counter.next() == 5 and counter.next() == 6)
CreateThread(function() done = exports.tools:later(1).next() end)
"#,
        ),
    ] {
        let path = directory.path().join(path);
        std::fs::create_dir_all(path.parent().context("missing fixture folder")?)?;
        std::fs::write(path, source)?;
    }
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
    runtime.lifecycle.start_one("tools", 0)?;
    runtime.lifecycle.start_one("user", 0)?;
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_helpers_return_the_measured_original_values() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    for (resource, script, source) in [
        (
            "holder",
            "holder.lua",
            r#"
exports('describe', function(value) return math.type(value) .. ' ' .. tostring(value) end)
function check()
    assert(tostring(exports.probe:number()) == '1766700000000.0')
    assert(exports.probe:frames() == '3,2,1')
    assert(exports.probe:add(2, 3) == 5)
    CreateThread(function() half = tostring(exports.probe:half()) end)
end
"#,
        ),
        (
            "probe",
            "probe.js",
            r#"
const assert = require('assert');
const hex = value => Buffer.from(value).toString('hex');
const packed = [
    [new Date(1000), '80'], [{ a: undefined }, '81a161c0'], [4294967296, 'cb41f0000000000000'],
    [Number.MAX_SAFE_INTEGER, 'cb433fffffffffffff'], [200, 'ccc8'], [-1, 'ff'],
];
for (const [value, expected] of packed) assert.equal(hex(msgpack_pack(value)), expected);
assert.equal(exports.holder.describe(5000000000), 'float 5000000000.0');
assert.equal(_ch('adder'), -1216765807);
assert.equal(_ts(0), null);
assert.equal(_fv(1.5), 1.5000001);
assert.equal(_mfr(5), null);
const ref = Citizen.makeRefFunction((a, b) => a + b);
assert.match(ref, /^probe:\d+:\d+$/);
assert.equal(hex(Citizen.makeFunctionReference(ref)(msgpack_pack([2, 3]))), '9105');
assert.throws(() => Citizen.makeFunctionReference('missing:1:2')(msgpack_pack([])));
assert.equal(Object.keys(msgpack).sort().join(), 'Decoder,Encoder,codec,createCodec,decode,encode');
assert.deepEqual(msgpack.decode(msgpack.encode({ a: [1, 'b'] })), { a: [1, 'b'] });
const failure = (() => { try { require('fs').readFileSync(GetResourcePath('probe') + '/none'); } catch (error) { return error; } })();
assert(failure instanceof Error && !(failure instanceof TypeError) && failure.code === 'ENOENT');
assert(new TypeError() instanceof Error && !({} instanceof Error));
assert.equal(new Error('x').stack.split('\n').length, 2);
assert.match(new Error('x').stack, /at @probe\/probe\.js:\d+:\d+$/);
assert.equal(Object.prototype.toString.call(process), '[object process]');
assert.equal(Object.prototype.toString.call(globalThis), '[object global]');
assert(!Object.keys(globalThis).some(key => ['fs', 'http', 'process', 'resourceName'].includes(key)));
assert(['table', 'time', 'timeEnd', 'group', 'assert', 'trace', 'debug'].every(key => typeof console[key] === 'function'));
assert.throws(() => require('missing-package'), { code: 'MODULE_NOT_FOUND', message: /^Cannot find module 'missing-package'/ });
assert.throws(() => process.chdir('.'), { code: 'ERR_WORKER_UNSUPPORTED_OPERATION' });
const events = new EventEmitter2({ wildcard: true });
let seen;
events.on('a.*', value => { seen = value; });
events.emit('a.b', 7);
assert.equal(seen, 7);
assert.equal(runWithBoundaryStart((a, b) => a * b, 6, 7), 42);
console.log('broken \ud800 text', { a: [1] }, null);
assert.equal(msgpack_unpack(msgpack_pack('\ud800')), '\ufffd');
exports('half', async () => '\ud800');
exports('add', (a, b) => a + b);
const order = [];
for (const n of [1, 2, 3]) requestAnimationFrame(() => order.push(n));
exports('frames', () => order.join());
exports('number', () => 1766700000000);
"#,
        ),
    ] {
        let dir = root.join(resource);
        std::fs::create_dir(&dir)?;
        std::fs::write(
            dir.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\nserver_script '{script}'"),
        )?;
        std::fs::write(dir.join(script), source)?;
    }
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["holder".into(), "probe".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    assert_eq!(runtime.names().collect::<Vec<_>>(), ["holder", "probe"]);
    let metrics = crate::metrics::Metrics::default();
    for _ in 0..3 {
        runtime.tick(&metrics);
    }
    let holder = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    holder
        .test_lua()
        .globals()
        .get::<mlua::Function>("check")?
        .call::<()>(())?;
    for _ in 0..3 {
        runtime.tick(&metrics);
    }
    holder
        .test_lua()
        .load("assert(half == '\u{fffd}') assert(exports.probe:add(1, 1) == 2)")
        .exec()?;
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_scripts_read_every_resource_and_write_where_the_server_allows_it() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resources = directory.path().canonicalize()?;
    std::fs::write(resources.join("private.cfg"), "secret")?;
    for name in ["probe", "[group]/open", "other", "other2"] {
        let root = resources.join(name);
        std::fs::create_dir_all(&root)?;
        std::fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script '*.js'",
        )?;
        std::fs::write(root.join("data.json"), "{\"a\":1}")?;
    }
    std::fs::write(
        resources.join("probe/test.js"),
        r"
const fs = require('fs');
const own = GetResourcePath('probe'), open = GetResourcePath('open'), other = GetResourcePath('other');
const attempt = action => { try { const value = action(); return value === undefined ? 'done' : value; } catch (error) { return error.code; } };
SetConvar('file_results', JSON.stringify([
    attempt(() => fs.writeFileSync(own + '/own.txt', 'x')),
    attempt(() => fs.readFileSync(other + '/data.json', 'utf8')),
    attempt(() => fs.readdirSync(GetResourcePath('other2'))),
    attempt(() => fs.statSync(open + '/data.json').isFile()),
    attempt(() => fs.writeFileSync(open + '/new.txt', 'x')),
    attempt(() => fs.renameSync(open + '/new.txt', open + '/newer.txt')),
    attempt(() => fs.writeFileSync(other + '/new.txt', 'x')),
    attempt(() => fs.unlinkSync(other + '/data.json')),
    attempt(() => fs.closeSync(fs.openSync(other + '/data.json', 'r+'))),
    attempt(() => fs.readFileSync(own + '/../private.cfg', 'utf8')),
    attempt(() => fs.readdirSync(own + '/..')),
]));
",
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["probe".into()];
    config
        .resource_write_permissions
        .insert("probe".into(), vec!["open".into()]);
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(&resources)?, &config)?;
    let denied = "ERR_ACCESS_DENIED";
    let expected = serde_json::json!([
        "done",
        "{\"a\":1}",
        ["data.json", "fxmanifest.lua"],
        true,
        "done",
        "done",
        denied,
        denied,
        denied,
        denied,
        denied,
    ]);
    let results = crate::config::StartupState::read(&runtime.state).text_convar("file_results");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&results)?,
        expected
    );
    assert!(resources.join("[group]/open/newer.txt").is_file());
    assert!(!resources.join("other/new.txt").exists());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_requires_files_of_other_resources_and_records_a_profile() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resources = directory.path().canonicalize()?;
    std::fs::write(resources.join("outside.js"), "module.exports = 'outside';")?;
    for (file, text) in [
        (
            "probe/fxmanifest.lua",
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.js'",
        ),
        ("lib/fxmanifest.lua", "fx_version 'cerulean'\ngame 'gta5'"),
        (
            "lib/index.js",
            "module.exports = [require('dep'), require('./inner/near'), require('../probe/own')];",
        ),
        (
            "lib/inner/near.js",
            "module.exports = require('..//data.json').a;",
        ),
        ("lib/data.json", "{\"a\":1}"),
        (
            "lib/esm.mjs",
            "import near from './inner/near.js'; export const value = near;",
        ),
        ("lib/node_modules/dep/index.js", "module.exports = 'dep';"),
        ("probe/own.js", "module.exports = 'own';"),
        (
            "probe/test.js",
            r"
const attempt = action => { try { return action(); } catch (error) { return error.code; } };
const lib = GetResourcePath('lib');
const busy = () => { const end = Date.now() + 60; while (Date.now() < end); };
Citizen.startProfiling();
busy();
const find = node => node.functionName === 'busy' ? node : node.children.map(find).find(Boolean);
const profile = Citizen.stopProfiling('work');
SetConvar('results', JSON.stringify([
    attempt(() => require(lib)),
    attempt(() => require('../lib/index.js') === require(lib + '/index')),
    attempt(() => require(lib + '/esm.mjs').value),
    attempt(() => require('module').createRequire(lib + '/index.js')('dep')),
    attempt(() => require(lib + '/missing.js')),
    attempt(() => require(lib + '/../outside.js')),
    attempt(() => require('../outside.js')),
    attempt(() => require('./own')),
    [profile.typeId, profile.title, find(profile.head).url, profile.samples.length === profile.timestamps.length],
    Citizen.stopProfiling() === undefined,
]));
",
        ),
    ] {
        let path = resources.join(file);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, text)?;
    }
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["probe".into()];
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(&resources)?, &config)?;
    let results = crate::config::StartupState::read(&runtime.state).text_convar("results");
    let expected = serde_json::json!([
        ["dep", 1, "own"],
        true,
        1,
        "dep",
        "MODULE_NOT_FOUND",
        "ERR_ACCESS_DENIED",
        "ERR_ACCESS_DENIED",
        "own",
        ["CPU", "work", "@probe/test.js", true],
        true,
    ]);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&results)?,
        expected
    );
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn a_node_process_that_fails_to_start_reports_its_error_once() -> Result<()> {
    const CHILD: &str = "FXSERVER_RUST_NODE_CRASH_CHILD";
    const TEST: &str = "scripting::lifecycle::node_tests::a_node_process_that_fails_to_start_reports_its_error_once";
    if let Ok(mode) = std::env::var(CHILD) {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("probe");
        std::fs::create_dir(&root)?;
        std::fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nnode_version '99'\nserver_script 'test.js'",
        )?;
        std::fs::write(root.join("test.js"), "")?;
        let node = std::path::PathBuf::from(std::env::var("NODE_EXECUTABLE")?);
        let mut config = ServerConfig::default();
        config.node_executable = Some(node.clone());
        config.node_versions = [("99".into(), node)].into();
        let resources = directory.path().canonicalize()?;
        let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(&resources)?, &config)?;
        runtime.resource_command(ResourceCommand::Start("probe".into()), Vec::new());
        let metrics = crate::metrics::Metrics::default();
        if mode == "changed" {
            runtime.tick(&metrics);
            std::fs::write(root.join("test.js"), "1")?;
        }
        while !runtime.waiting.is_empty() {
            runtime.tick(&metrics);
        }
        std::thread::sleep(Duration::from_millis(500));
        return Ok(());
    }
    for mode in ["same", "changed"] {
        let output = std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", TEST, "--ignored", "--nocapture"])
            .env(CHILD, mode)
            .output()?;
        let text =
            String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{text}");
        let error = "Configured Node executable does not match node_version 99";
        assert_eq!(text.matches(error).count(), 1, "{mode}: {text}");
        assert!(text.contains("at main"), "{mode}: {text}");
    }
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn numbers_that_are_not_finite_reach_lua() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("probe");
    std::fs::create_dir(&root)?;
    std::fs::write(
        root.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'test.lua', 'test.js'}",
    )?;
    std::fs::write(
        root.join("test.lua"),
        r#"
seen = {}
local function text(value)
    if value ~= value then return 'nan' end
    if type(value) == 'table' then return text(value.x) .. '/' .. text(value[1]) end
    return math.type(value) == 'float' and ('%.1f'):format(value) or tostring(value)
end
local function record(...)
    local values = table.pack(...)
    for i = 1, values.n do values[i] = text(values[i]) end
    seen[#seen + 1] = table.concat(values, ' ')
end
AddEventHandler('probe:numbers', record)
exports('numbers', record)
"#,
    )?;
    std::fs::write(
        root.join("test.js"),
        r#"
const values = [NaN, Infinity, -Infinity, { x: NaN }, [-Infinity], 2147483647, 2147483648, 4294967295, 4294967296, -2147483648];
emit('probe:numbers', ...values);
exports.probe.numbers(...values);
emit('probe:numbers', new Uint8Array([1]).buffer, NaN);
GlobalState.number = Infinity;
GlobalState.large = 4294967295;
GlobalState.whole = 2147483647;
"#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["probe".into()];
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
    let lua = runtime.lifecycle.resources.borrow()[0].test_lua().clone();
    let line = "nan inf -inf nan/nil nil/-inf 2147483647 2147483648.0 4294967295.0 4294967296.0 -2147483648";
    assert_eq!(
        lua.globals().get::<Vec<String>>("seen")?,
        [line, line, "\u{1} nan"]
    );
    assert!(lua.load("return GlobalState.number == math.huge").eval()?);
    assert!(
        lua.load("return math.type(GlobalState.large) == 'float' and math.type(GlobalState.whole) == 'integer'")
            .eval()?
    );
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_packs_values_like_the_server_does() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("probe");
    std::fs::create_dir(&root)?;
    std::fs::write(
        root.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'test.lua', 'test.js'}",
    )?;
    std::fs::write(
        root.join("test.lua"),
        "exports('echo', function(...) return ... end) exports('kind', function(value) return math.type(value) or type(value) end)",
    )?;
    std::fs::write(
        root.join("test.js"),
        r#"
const assert = require('assert');
const deep = count => Array.from({ length: count }).reduce(value => ({ value }), 1);
const texts = [0, 1, 15, 16, 31, 32, 255, 256, 65535, 65536].flatMap(size => ['x'.repeat(size), 'é'.repeat(size)]);
const numbers = [0, -0, 1.5, 1e300, 2 ** 53].concat([5, 7, 8, 15, 16, 31, 32].flatMap(bits =>
    [-1, 0, 1].flatMap(step => [2 ** bits + step, -(2 ** bits) + step])));
const lists = [0, 15, 16, 65535, 65536].map(length => Array.from({ length }, (_, i) => i % 200));
const maps = [15, 16, 300].map(size => Object.fromEntries(lists[2].concat(lists[3]).slice(0, size).map((_, i) => ['key' + String(i).padStart(4, '0'), i])));
const plain = [null, true, false, '😀', [], {}, [null, [1, {}]], { a: null, b: [{ c: 'd' }], ř: 1 }, deep(10), ...[29, 30, 31, 32, 33, 50].map(deep),
    ...texts, ...numbers, ...lists, ...maps];
const hex = value => Buffer.from(msgpack_pack(value)).toString('hex');
for (const value of plain) {
    const direct = hex([value]), throughServer = hex([value, new Date(0)]);
    assert.ok(direct.startsWith('91') && throughServer === '92' + direct.slice(2) + '80', JSON.stringify(value).slice(0, 80));
    assert.deepEqual(msgpack_unpack(msgpack_pack(value)), value);
    assert.deepEqual(msgpack_unpack(msgpack_pack([value, new ArrayBuffer(1)]))[0], value);
}
assert.strictEqual(hex([undefined, { a: undefined }, 'a\ud800']), '93c081a161c0a461efbfbd');
assert.deepEqual(Object.keys(msgpack_unpack(msgpack_pack({ b: 1, a: 2 }))), ['b', 'a']);
assert.strictEqual(hex({ get inner() { return msgpack_pack({ x: 1 }).length; }, y: 2 }), '82a5696e6e657204a17902');
const kept = value => !/null|{}/.test(JSON.stringify(value)) && JSON.stringify(value).split('{').length < 16;
for (const value of plain.filter(kept)) assert.deepEqual(exports.probe.echo(value), value);
assert.strictEqual(exports.probe.kind(5), 'integer');
assert.strictEqual(exports.probe.kind(2 ** 31), 'float');
let heard;
on('probe:heard', (...values) => { heard = values; });
emit('probe:heard', NaN, -Infinity, { b: 1 }, 'x'.repeat(200000));
assert.ok(Number.isNaN(heard[0]) && heard[1] === -Infinity && heard[2].b === 1 && heard[3].length === 200000);
const snapshot = { count: 1 };
exports('snapshot', () => { Promise.resolve().then(() => { snapshot.count = 2; }); return snapshot; });
for (const broken of ['', '93', 'a3ff', 'dc', 'dd7fffffff', 'df7fffffff', 'db7fffffff', '81', 'c1'])
    assert.throws(() => msgpack_unpack(new Uint8Array(Buffer.from(broken, 'hex'))), undefined, broken);
"#,
    )?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.start_resources = vec!["probe".into()];
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
    assert!(BROKEN_SCRIPTS.take().is_empty());
    let resource = runtime.lifecycle.resources.borrow()[0].clone();
    let node = resource.node.borrow();
    assert_eq!(node.as_ref().unwrap().shares_memory(), cfg!(windows));
    drop(node);
    resource
        .test_lua()
        .load("assert(exports.probe:snapshot().count == 1)")
        .exec()?;
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resources_share_one_process_but_fail_alone() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let manifest = "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'main.js'";
    let script = r#"
const fs = require('fs');
const free = run => fs.stat(GetResourcePath(GetCurrentResourceName()), run);
const attempt = run => { try { return run() ?? 'done'; } catch (error) { return error.code; } };
exports('ping', () => GetCurrentResourceName());
exports('write', name => attempt(() => fs.writeFileSync(GetResourcePath(name) + '/note.txt', 'x')));
exports('relative', () => require('path').resolve('x') === require('path').resolve(GetResourcePath(GetCurrentResourceName()), 'x'));
exports('spin', () => free(() => { for (;;); }));
exports('fill', () => free(() => { const kept = []; for (;;) kept.push(new Array(100000).fill(1.5)); }));
exports('fail', () => free(() => { throw Error('outside of a callback'); }));
"#;
    for name in ["first", "second", "third", "trusted"] {
        let root = directory.path().join(name);
        std::fs::create_dir(&root)?;
        std::fs::write(root.join("fxmanifest.lua"), manifest)?;
        std::fs::write(root.join("main.js"), script)?;
    }
    let root = directory.path().join("probe");
    std::fs::create_dir(&root)?;
    std::fs::write(
        root.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'main.lua'",
    )?;
    std::fs::write(root.join("main.lua"), "")?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    for command in [
        "add_unsafe_worker_permission trusted",
        "ensure first",
        "ensure second",
        "ensure third",
        "ensure trusted",
        "ensure probe",
    ] {
        let input = ConsoleInput::single(command).context("missing command")?;
        config.startup_commands.push(if command.starts_with("add") {
            StartupCommand::Assign(input)
        } else {
            StartupCommand::Console(input)
        });
    }
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
    let process = |runtime: &ScriptRuntime, wanted: &str| {
        let resources = runtime.lifecycle.resources.borrow();
        let resource = resources.iter().find(|one| *one.name == *wanted)?;
        let node = resource.node.borrow();
        let node = node.as_ref()?;
        Some((node.process(), node.shares_process()))
    };
    let call = |runtime: &ScriptRuntime, code: &str| -> Result<String> {
        let resources = runtime.lifecycle.resources.borrow().clone();
        let probe = resources.iter().find(|one| &*one.name == "probe");
        let lua = probe.context("missing probe")?.test_lua().clone();
        let _entered = crate::scripting::script_host::enter(&lua);
        Ok(lua.load(format!("return tostring(({code}))")).eval()?)
    };
    let shared = process(&runtime, "first").context("first is not running")?;
    assert!(shared.1);
    assert_eq!(process(&runtime, "second"), Some(shared));
    assert_eq!(process(&runtime, "third"), Some(shared));
    let trusted = process(&runtime, "trusted").context("trusted is not running")?;
    assert!(!trusted.1 && trusted.0 != shared.0);

    assert_eq!(call(&runtime, "exports.first:write('first')")?, "done");
    assert_eq!(
        call(&runtime, "exports.first:write('second')")?,
        "ERR_ACCESS_DENIED"
    );
    assert_eq!(call(&runtime, "exports.first:relative()")?, "true");
    call(&runtime, "exports.second:fail()")?;
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(call(&runtime, "exports.second:ping()")?, "second");

    call(&runtime, "exports.first:spin()")?;
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(call(&runtime, "exports.second:ping()")?, "second");
    let started = Instant::now();
    runtime.lifecycle.stop_one("first")?;
    assert!(started.elapsed() < Duration::from_secs(3));
    runtime.lifecycle.start_one("first", 0)?;
    assert_eq!(process(&runtime, "first"), Some(shared));
    assert_eq!(call(&runtime, "exports.first:ping()")?, "first");

    call(&runtime, "exports.third:fill()")?;
    let metrics = crate::metrics::Metrics::default();
    let deadline = Instant::now() + Duration::from_secs(60);
    while process(&runtime, "third").is_some() {
        ensure!(Instant::now() < deadline, "the full resource still runs");
        runtime.tick(&metrics);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(process(&runtime, "second"), Some(shared));
    assert_eq!(call(&runtime, "exports.second:ping()")?, "second");
    runtime.lifecycle.start_one("third", 0)?;
    assert_eq!(call(&runtime, "exports.third:ping()")?, "third");
    assert!(BROKEN_SCRIPTS.take().is_empty());
    Ok(())
}
