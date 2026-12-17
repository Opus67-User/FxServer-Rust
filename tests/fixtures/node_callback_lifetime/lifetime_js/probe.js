let first, latest, previous;
exports('beginBatch', () => {
    previous = latest;
    first = latest = undefined;
    return previous !== undefined;
});
exports('save', callback => {
    first ??= callback;
    latest = callback;
});

exports('invoke', which => ({ first, latest, previous })[which]());

function send(start, restarted) {
    const peer = exports.lifetime_lua;
    for (let i = start; i <= 512 && i < start + 32; i++) {
        peer.save(() => i);
        if (i >= 511) {
            const targets = ['first', 'latest'];
            if (restarted && i === 512) targets.push('previous');
            for (const which of targets) {
                const label = `lifetime|js|${i}|${which}`;
                try {
                    console.log(label + '|true|' + peer.invoke(which));
                } catch (error) {
                    console.log(label + '|false|' + String(error));
                }
            }
        }
    }
    if (start < 512) setTimeout(() => send(start + 32, restarted), 1);
}

setTimeout(() => send(0, exports.lifetime_lua.beginBatch()), 250);
