function report(key, fn) {
    try {console.log('CHECK|' + key + '|' + JSON.stringify(fn()));}
    catch (e) {console.log('CHECK|' + key + '|' + (e.code || e.name));}
}
report('emit', () => typeof emit);
report('on', () => typeof on('test', () => {}));
report('once', () => typeof once);
report('off', () => typeof off);
report('aliases', () => [typeof AddEventHandler, typeof TriggerEvent, typeof GetPlayers, typeof GetPlayerIdentifiers, typeof GetPlayerTokens, typeof getPlayerTokens, typeof getPlayerIdentifiers, typeof getPlayers]);
report('vars', () => [typeof Player, typeof Entity, typeof NewStateBag, typeof Citizen, typeof global, typeof RemoveEventHandler, typeof TriggerClientEvent, typeof RegisterNetEvent, typeof RegisterServerEvent]);
report('duplicate', () => {let n = 0; const f = () => n++; on('dup', f); on('dup', f); emit('dup'); removeEventListener('dup',f); emit('dup'); return n;});
report('player', () => [Player(42).__data, Player(42).state.probe,Entity(0).__data]);
report('unavailablePlayer', () => getPlayerTokens('42'));
report('pack', () => [msgpack_pack([1]).constructor.name, msgpack_unpack(msgpack_pack(null)), msgpack_unpack(msgpack_pack([{},[]]))]);
report('getbool', () => [GetConvarBool('test_missing', true), GetConvarBool('test_missing', false)]);
report('void', () => [SetConvar('fxString','test'), SetResourceKvp('x', 'y'), DeleteResourceKvp('x'), SetGameType('race'), SetMapName('map')]);
report('globalObject', () => {GlobalState.fxTest = {};return GlobalState.fxTest;});
report('obj', () => {GlobalState.fxTest2 = {str: [1,2], foo: true};return [GlobalState.fxTest2.str, GlobalState.fxTest2.foo];});
report('nested', () => msgpack_unpack(msgpack_pack([null,false,[],{}, {x: null}])));
report('float', () => {SetResourceKvpFloat('a', 8);const v = GetResourceKvpFloat('a');DeleteResourceKvp('a'); return v;});
report('timer', () => {
    const tick = setTick(() => {});
    const repeat = setInterval(() => {}, 1000);
    const result = [typeof tick, typeof setTimeout(() => {}, 1).ref, typeof repeat.unref];
    clearTick(tick);
    clearInterval(repeat);
    return result;
});
report('ace', () => [IsPrincipalAceAllowed('everyone', 'test'), IsAceAllowed('test')]);
report('is', () => [GetNumPlayerIndices(),GetResourceState('none'),GetGameName(),DoesEntityExist(0)]);
report('sign', () => [GetHashKey('adder'), GetHashKey(''), GetHashKey('player')]);
report('get', () => [typeof GetResourceKvpString('blank'), typeof GetResourceKvpInt('blank')]);
report('eventcb', () => {let cb; on('reply', fn => cb = fn); emit('reply', (n) => n * 2); return cb(4);});

report('cancel', () => {on('c', () => CancelEvent());emit('c');return WasEventCanceled();});
report('event', () => [typeof addEventListener, typeof removeEventListener, typeof onNet, typeof emitNet, typeof setImmediate]);
report('native', () => [typeof Citizen.invokeNative, typeof Citizen.trace, typeof Citizen.wait, typeof Citizen.setTickFunction]);
report('set', () => [typeof setImmediate(() => {}), typeof setTimeout(() => {}, 10)]);
report('require', () => [typeof require.cache, typeof require.resolve, typeof module.exports]);
report('bytes', () => [null, 0, true, false, 42, -4, 1.5, 'a', {}, [], [1,{}], {n: 2}, 'x'+String.fromCharCode(0)+'y'].map(x => Array.from(msgpack_pack(x))));
report('invoke-hash-prefixed', () => Citizen.invokeNative('0x98EFF6F1','adder'));
report('invoke-hash', () => Citizen.invokeNative('98EFF6F1','adder'));

report('invoke-duplicity', () => Citizen.invokeNative('0xCF24C52E'));
report('invoke-by-hash', () => Citizen.invokeNativeByHash(0,0x98EFF6F1,'adder', Citizen.resultAsInteger()));
report('invoke-game', () => Citizen.invokeNative('0xe8eaa18b', Citizen.resultAsString()));
report('invoke-integer', () => Citizen.invokeNative('0x935C0AB2','probe123', 9, Citizen.resultAsInteger()));
report('invoke-resource', () => Citizen.invokeNative('0xE5E9EBBB', Citizen.resultAsString()));
report('invoke-zero', () => Citizen.invokeNative('0x98EFF6F1','', Citizen.resultAsInteger()));
report('handles', () => [typeof setImmediate(() => {}).unref, typeof clearTick, typeof setTimeout(() => {},100).hasRef, typeof setTimeout(() => {},10).refresh]);
report('convar', () => [GetConvar('x', 5),GetConvar('x',true), GetConvar('x',false),GetConvar('x',0)]);
console.log('CHECK|DONE');
