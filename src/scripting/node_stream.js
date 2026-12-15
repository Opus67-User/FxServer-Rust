function createStreams(EventEmitter) {
    class Stream extends EventEmitter {
        destroyed = false;
        destroy(error) {
            if (!this.destroyed) {
                this.destroyed = true;
                if (error) this.emit('error', error);
                this.emit('close');
            }
            return this;
        }
    }

    class Readable extends Stream {
        #queue = [];
        #ended = false;
        #scheduled = false;
        #reading = false;
        readableEnded = false;
        readableFlowing = null;
        constructor(options = {}) {
            super();
            this.readableObjectMode = !!(options.objectMode || options.readableObjectMode);
            if (options.read) this._read = options.read;
        }
        static from(iterable, options) {
            const source = typeof iterable === 'string' || Buffer.isBuffer(iterable) ? [iterable] : iterable;
            const iterator = source[Symbol.iterator]();
            return new Readable({objectMode: true, ...options, read() {
                const item = iterator.next();
                this.push(item.done ? null : item.value);
            }});
        }
        push(value, encoding) {
            if (this.destroyed) return false;
            if (this.#ended) throw Error('push after EOF');
            this.#reading = false;
            if (value === null) this.#ended = true;
            else this.#queue.push(this.readableObjectMode ? value : Buffer.from(value, encoding));
            this.#schedule();
            return this.#queue.length < 16;
        }
        read() {
            if (this.destroyed || this.readableEnded) return null;
            if (!this.#queue.length && !this.#ended && !this.#reading && this._read) {
                this.#reading = true;
                this._read(16384);
            }
            const value = this.#queue.length ? this.#queue.shift() : null;
            if (this.#ended && !this.#queue.length) {
                this.readableEnded = true;
                Promise.resolve().then(() => this.emit('end'));
            }
            return value;
        }
        #schedule() {
            if (!this.readableFlowing || this.#scheduled) return;
            this.#scheduled = true;
            Promise.resolve().then(() => {
                try {
                    while (this.readableFlowing) {
                        const value = this.read();
                        if (value === null) break;
                        this.emit('data', value);
                    }
                } catch (error) { this.destroy(error); }
                finally { this.#scheduled = false; }
            });
        }
        on(name, fn) {
            super.on(name, fn);
            if (name === 'data' && this.readableFlowing === null) this.resume();
            return this;
        }
        pause() { this.readableFlowing = false; return this; }
        resume() { this.readableFlowing = true; this.#schedule(); return this; }
        pipe(target, options) {
            this.on('data', chunk => {
                if (target.write(chunk) === false) {
                    this.pause();
                    target.once('drain', () => this.resume());
                }
            });
            if (options?.end !== false) this.once('end', () => target.end());
            this.resume();
            return target;
        }
    }

    const writable = Base => class extends Base {
        #tail = Promise.resolve();
        #pending = 0;
        writableEnded = false;
        writableFinished = false;
        constructor(options = {}) {
            super(options);
            this.writableObjectMode = !!(options.objectMode || options.writableObjectMode);
            if (options.write) this._write = options.write;
            if (options.final) this._final = options.final;
        }
        #enqueue(work, callback) {
            this.#tail = this.#tail.then(() => {
                if (this.destroyed) return;
                return new Promise((resolve, reject) => {
                    work(error => error ? reject(error) : resolve());
                }).then(() => callback?.(), error => {
                    this.destroy(error);
                    callback?.(error);
                });
            });
        }
        write(value, encoding, callback) {
            if (this.writableEnded || this.destroyed) throw Error('write after end');
            if (typeof encoding === 'function') { callback = encoding; encoding = undefined; }
            const chunk = this.writableObjectMode ? value : Buffer.from(value, encoding);
            this.#pending++;
            this.#enqueue(done => this._write(chunk, 'buffer', done), error => {
                if (--this.#pending === 15 && !error) this.emit('drain');
                callback?.(error);
            });
            return this.#pending < 16;
        }
        end(value, encoding, callback) {
            if (typeof value === 'function') { callback = value; value = undefined; }
            if (typeof encoding === 'function') { callback = encoding; encoding = undefined; }
            if (value != null) this.write(value, encoding);
            if (callback) this.once('finish', callback);
            if (!this.writableEnded) {
                this.writableEnded = true;
                this.#enqueue(done => this._final ? this._final(done) : done(), error => {
                    if (error) return;
                    this.writableFinished = true;
                    this.emit('finish');
                });
            }
            return this;
        }
    };
    class Writable extends writable(Stream) {}
    class Duplex extends writable(Readable) {}
    class Transform extends Duplex {
        constructor(options = {}) {
            super(options);
            if (options.transform) this._transform = options.transform;
            if (options.flush) this._flush = options.flush;
        }
        _write(chunk, encoding, done) {
            this._transform(chunk, encoding, (error, output) => {
                if (!error && output != null) this.push(output);
                done(error);
            });
        }
        _final(done) {
            const finish = (error, output) => {
                if (!error && output != null) this.push(output);
                if (!error) this.push(null);
                done(error);
            };
            if (this._flush) this._flush(finish);
            else finish();
        }
    }
    class PassThrough extends Transform {
        _transform(chunk, encoding, done) { done(null, chunk); }
    }
    function pipeline(...parts) {
        const callback = parts.pop();
        if (typeof callback !== 'function' || parts.length < 2) throw TypeError('Invalid pipeline');
        const target = parts.at(-1);
        let ended = false;
        function finish(error) {
            if (ended) return;
            ended = true;
            for (const part of parts) {
                part.off('error', finish);
                if (error) part.destroy();
            }
            callback(error);
        }
        for (const part of parts) part.on('error', finish);
        target.once('finish', finish);
        return parts.reduce((input, output) => input.pipe(output));
    }
    const promises = {pipeline: (...parts) => new Promise((resolve, reject) =>
        pipeline(...parts, error => error ? reject(error) : resolve()))};
    return Object.assign(Stream, {Stream, Readable, Writable, Duplex, Transform, PassThrough, pipeline, promises});
}
