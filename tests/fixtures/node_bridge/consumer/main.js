function probe(label, fn) {
    const value = fn();
    console.log('CHECK|' + label + '|' + typeof value + '|' + JSON.stringify(value));
}

probe('game', GetGameName);
probe('boolOff', () => GetConvarBool('nonexistent', false));
probe('boolOn', () => GetConvarBool('nonexistent', true));
probe('floatFallback', () => GetConvarFloat('none', 2.75));
probe('floatFallbackInt', () => GetConvarFloat('none', 4));
probe('none', () => GetConvar('na'));
probe('stateNo', () => GetResourceState('none'));
probe('idx', () => GetPlayerFromIndex(0));
probe('check', () => IsPlayerAceAllowed('22', 'whatever'));
probe('valid', () => DoesPlayerExist('22'));
probe('gametime', () => typeof GetGameTimer());
probe('position', () => typeof GetEntityCoords);
probe('ping2', () => GetPlayerPing('44'));
probe('sourceStart', () => global.source);
probe('invoking', () => GetInvokingResource());
probe('dupe', () => IsDuplicityVersion());
probe('player', () => GetPlayerName('30'));
probe('fileMissing', () => LoadResourceFile('not_here', 'x.txt'));
probe('net', () => typeof emitNet);
probe('countAlias', () => GetNumResourceMetadata('provider_alias', 'version'));
probe('self', () => GetResourceState('consumer'));
probe('provider', () => GetResourceState('provider'));
probe('other', () => GetResourceState('absent'));
probe('alias', () => GetResourceState('provider_alias'));
probe('shared', () => GetConvar('FXSHARED', 'none'));
probe('cfg', () => GetConvar('sv_filterRequestControl', '0'));
probe('float', () => GetConvarFloat('fxDecimal', 0));
probe('bool', () => GetConvarBool('fxBool', false));
probe('number', () => GetConvarInt('FXTEST', 9));
probe('fallback', () => GetConvarInt('fxBad', 9));
probe('metadata', () => GetResourceMetadata('provider', 'version', 0));
probe('absent', () => GetResourceMetadata('provider', 'version', 5));
probe('metan', () => GetNumResourceMetadata('provider', 'version'));
probe('file', () => LoadResourceFile('provider', 'main.lua').slice(0,7));
probe('hash', () => GetHashKey('adder'));
probe('players', () => getPlayers());
probe('count', () => GetNumPlayerIndices());
probe('export', () => exports.provider.sum(12, 6));
probe('eventStart', () => {
    on('js:local', () => console.log('CHECK|local|' + typeof global.source + '|' + global.source));
    return emit('js:local');
});
probe('setter', () => {
    SetConvar('fnTest', 'on');
    return GetConvar('fnTest', 'missing');
});
probe('cb', () => exports.provider.scale(6, x => x + 5));
probe('evtcb', () => emit('local:request', 7, n => console.log('CHECK|reply|' + n)));
exports('test', (n, fn) => fn(n * 2));
on('fromLua', (n, fn) => fn(n + 1));
probe('pack', () => msgpack_unpack(msgpack_pack([23, 'hi', false])));
probe('kvp', () => {
    SetResourceKvp('probe', 'hi');
    const value = GetResourceKvpString('probe');
    DeleteResourceKvp('probe');
    return value;
});
probe('global', () => {
    GlobalState.fxProbe = 'hi';
    return GlobalState.fxProbe;
});
probe('state', () => {
    const cookie = AddStateBagChangeHandler('fxWatch', 'global', () => console.log('CHECK|unexpected'));
    GlobalState.fxWatch = 42;
    RemoveStateBagChangeHandler(cookie);
    return GetStateBagValue('global', 'fxWatch');
});
probe('sub', () => {
    let calls = 0;
    const cb = () => calls++;
    on('local:count', cb);
    emit('local:count');
    removeEventListener('local:count', cb);
    emit('local:count');
    return calls;
});
probe('invoked', () => exports.provider.caller());
probe('throw', () => {
    try { exports.provider.unavailable(); } catch { return true; }
    return false;
});
probe('afterThrow', () => exports.provider.sum(2, 3));
on('onResourceStart', resource => {
    if (resource === 'consumer') probe('start', () => GetResourceState(resource));
});
on('onServerResourceStart', resource => {
    if (resource === 'consumer') probe('started', () => GetResourceState(resource));
});
on('check:state', () => {
    probe('watch2', () => {
        let calls = 0;
        const cookie = AddStateBagChangeHandler('fxWatch2', 'global', (bag, key, value, reserved, replicated) => {
            calls++;
            console.log('CHECK|watch2data|' + [bag, key, value, reserved, replicated].join('|'));
        });
        GlobalState.fxWatch2 = 18;
        const during = GlobalState.fxWatch2;
        RemoveStateBagChangeHandler(cookie);
        GlobalState.fxWatch2 = 20;
        return [typeof cookie, calls, during, GlobalState.fxWatch2];
    });
    probe('afterSet', () => GlobalState.fxWatch);
});
on('test:read', (...args) => {
    probe('args', () => args);
    probe('change', () => GetConvarInt('fxTest', 0));
    probe('source', () => global.source);
    emit('local:ping', 10);
    setTimeout(() => {
        probe('later', () => GetConvarInt('fxTest', 0));
        console.log('CHECK|DONE');
    }, 20);
});
on('local:pong', value => probe('pong', () => value));
