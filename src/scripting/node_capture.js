function installCaptureModules(context) {
    const allowed = new Set([
        'assert', 'async_hooks', 'buffer', 'crypto', 'events', 'http', 'https', 'net',
        'path', 'querystring', 'stream', 'stream/web', 'url', 'util', 'zlib'
    ]);
    const system = Object.freeze({ platform: process.platform, version: process.version,
        versions: {node: process.versions.node}, env: Object.freeze(Object.create(null)),
        stderr: { fd: 2, isTTY: false, write: message => context.console.error(message) },
        nextTick: process.nextTick, cwd: () => '.', pid: 0 });
    const builtin = context.require;
    const temporary = new Map();
    const root = path.join(context.GetResourcePath(context.GetCurrentResourceName()), 'tmp');
    const filename = file => {
        if (path.dirname(file) !== root || !/^[a-zA-Z0-9_-]+[.]webm$/.test(path.basename(file)))
            throw Error('Unsupported capture file');
        return path.basename(file);
    };
    let used = 0;
    const files = { promises: {
        async mkdir(dir) {
            if (dir !== root) throw Error('Unsupported capture directory');
        },
        async appendFile(file, data) {
            const key = filename(file);
            const bytes = Buffer.from(data);
            if (used + bytes.length > 32 * 1024 * 1024 || (!temporary.has(key) && temporary.size >= 32))
                throw Error('Capture storage limit exceeded');
            const chunks = temporary.get(key) || [];
            if (chunks.length >= 4096) throw Error('Capture chunk limit exceeded');
            chunks.push(bytes);
            temporary.set(key, chunks);
            used += bytes.length;
        },
        async readFile(file) {
            const chunks = temporary.get(filename(file));
            if (!chunks) throw Error('Capture file not found');
            return Buffer.concat(chunks);
        },
        async unlink(file) {
            const key = filename(file);
            for (const chunk of temporary.get(key) || []) used -= chunk.length;
            temporary.delete(key);
        }
    }};
    Object.assign(context, {
        process: system, Buffer, URL, URLSearchParams, AbortController, TextEncoder, TextDecoder,
        require(id) {
            const key = id.replace(/^node:/, '');
            if (allowed.has(key)) return require('node:' + key);
            if (key === 'process') return system;
            if (key === 'os') return {platform: () => system.platform, EOL: require('node:os').EOL};
            if (key === 'tty') return {isatty: () => false};
            if (key === 'fs') return files;
            if (key === 'fs/promises') return files.promises;
            return builtin(id);
        }
    });
}
