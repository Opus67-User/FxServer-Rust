let sequence = 0;

function probe() {
    emitNet('jsprobe:request', ++sequence, 'ár');
}

RegisterCommand('jsprobe', probe, false);

onNet('chat:addMessage', message => {
    const args = message && message.args;
    if (args && args[0] === GetPlayerName(PlayerId()) && args[1] === 'jscheck') probe();
});

onNet('jsprobe:reply', (player, next, text, signed) => {
    if (player !== GetPlayerServerId(PlayerId()) || next !== sequence + 1 || text !== 'ár' || !signed) {
        console.log('JSNET|invalid-reply');
        return;
    }
    console.log('JSNET|reply|' + player + '|' + sequence);
    emitNet('jsprobe:ack', sequence);
});
