const bin = new Uint8Array([0,128,255,42]).buffer;
const packet = msgpack_pack({data:[{bin},false]});
const copy = msgpack_unpack(packet).data[0].bin;
console.log('CHECK|nested|' + [copy.constructor.name, ...new Uint8Array(copy)].join(','));
console.log('CHECK|bytes|' + Array.from(packet).join(','));
const print = (name, value) => console.log('CHECK|' + name + '|' + value);
const more = msgpack_unpack(msgpack_pack([new ArrayBuffer(0),{second:bin},'plain']));
print('more',[more[0].byteLength, ...new Uint8Array(more[1].second), more[2]].join(','));
on('nested:js', packet => {
    packet.actions[0].reply(21);
});
setTimeout(() => {
    exports.nested_lua.run({nested:{reply:value => print('export', value)}});
    const message = {actions:[{reply:value => print('fromLua', value)}]};
    emit('nested:lua', message);
    print('unchanged', typeof message.actions[0].reply);
    console.log('CHECK|DONE');
}, 250);
