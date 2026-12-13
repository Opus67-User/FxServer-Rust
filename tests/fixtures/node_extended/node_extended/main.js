function report(name, fn) {
    try { console.log('CHECK|' + name + '|' + JSON.stringify(fn())); }
    catch (e) { console.log('CHECK|' + name + '|' + (e.code || e.name)); }
}
for (const part of ['nested','numeric','blocked','list','module','sync']) {
    report(part, () => require('cases/' + part));
}
for (const bytes of [[],[0,128,255,42]]) {
    report('binary', () => {
        const packed = msgpack_pack(new Uint8Array(bytes));
        const value = msgpack_unpack(packed);
        return [Array.from(packed),value.constructor.name,Array.from(value)];
    });
}
report('bin', () => {
    const bytes = msgpack_unpack(new Uint8Array([196,3,0,128,255]));
    return [bytes.constructor.name,Array.from(new Uint8Array(bytes)),Array.from(msgpack_pack(bytes))];
});
report('hashLong', () => Citizen.invokeNative('0x98eff6f1','adder',Citizen.resultAsLong()));
report('hashInt', () => Citizen.invokeNativeByHash(0,0x98eff6f1,'adder',Citizen.resultAsInteger()));
report('state', () => Citizen.invokeNative('0x4039b485','node_extended',Citizen.resultAsString()));
on('node:async', async (value,reply) => {
    await Promise.resolve();
    setTimeout(() => reply(value+2), 20);
});
setTimeout(() => emit('node:async', 40, result => {
    report('callback', () => result);
    console.log('CHECK|DONE');
}), 60);
