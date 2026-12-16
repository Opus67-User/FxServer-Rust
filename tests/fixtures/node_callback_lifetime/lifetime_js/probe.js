let first, latest;
exports('save', callback => {
    first ??= callback;
    latest = callback;
});

exports('invoke', which => (which === 'first' ? first : latest)());

function send(start) {
    const peer = exports.lifetime_lua;
    for (let i = start; i <= 512 && i < start + 32; i++) {
        peer.save(() => i);
        if (i >= 511) {
            for (const which of ['first', 'latest']) {
                const label = `lifetime|js|${i}|${which}`;
                try {
                    console.log(label + '|true|' + peer.invoke(which));
                } catch (error) {
                    console.log(label + '|false|' + String(error));
                }
            }
        }
    }
    if (start < 512) setTimeout(() => send(start + 32), 1);
}

setTimeout(() => send(0), 250);
