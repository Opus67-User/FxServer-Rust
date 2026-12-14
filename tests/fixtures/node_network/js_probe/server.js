onNet('jsprobe:request', async (sequence, text) => {
    const player = Number(global.source);
    if (!Number.isSafeInteger(sequence) || typeof text !== 'string' || text.length > 32) return;
    const signed = Boolean(GetPlayerIdentifierByType(String(player), 'license:'));
    const next = exports.js_provider.increment(sequence);
    const echoed = await exports.js_provider.echo(text);
    emitNet('jsprobe:reply', player, player, next, echoed, signed);
});

onNet('jsprobe:ack', sequence => {
    const player = Number(global.source);
    if (!Number.isSafeInteger(sequence)) return;
    console.log('JSNET|ack|' + player + '|' + sequence);
    exports.chat.addMessage(player, { args: ['JS probe', 'Pass ' + sequence] });
});
