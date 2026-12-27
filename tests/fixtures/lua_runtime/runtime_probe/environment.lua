records = {}
local function record(label, value)
    records[#records + 1] = ('CHECK|' .. label .. '|' .. value):gsub('%^%d', '')
    print(records[#records])
end
local function clean(v) return (tostring(v):gsub('0x%x+', 'PTR'):gsub('function: builtin: %w+','PTR'):gsub('function: %x+', 'function: PTR'):gsub('table: %x+','table: PTR'):gsub('userdata: %x+','userdata: PTR'):gsub('[\r\n\t]', '~')) end
local function out(k, ...) local t = table.pack(...) for i=1,t.n do t[i]=clean(t[i]) end record(k, table.concat(t, ' ; ')) end
local function info(f) local d = debug.getinfo(f, 'Su') return d.what .. ' ' .. d.source .. ' ' .. d.linedefined .. '-' .. d.lastlinedefined .. ' p' .. d.nparams .. ' u' .. d.nups .. ' ' .. tostring(d.isvararg) end
local function dump(prefix, t)
  local keys = {} for k in next, t do keys[#keys+1] = k end
  table.sort(keys, function(x, y) return tostring(x) < tostring(y) end)
  for _, k in ipairs(keys) do local v = t[k]
    if type(v) == 'function' then out(prefix .. tostring(k), info(v)) elseif type(v) ~= 'table' then out(prefix .. tostring(k), type(v), v) else out(prefix .. tostring(k), 'table') end
  end
end
dump('G.', _G) dump('Citizen.', Citizen) dump('msgpack.', msgpack) local json_null = json.null json.null = nil dump('json.', json) json.null = json_null dump('promise.', promise) dump('debug.', debug) dump('coroutine.', coroutine)
local function ups(name, f) local r = {} for i = 1, 40 do local ok, n, v = pcall(debug.getupvalue, f, i) if not ok then r[#r+1] = n break end if not n then break end r[#r+1] = n .. '=' .. type(v) end out('up.' .. name, table.concat(r, ',')) end
for _, n in ipairs({'AddEventHandler','RemoveEventHandler','RegisterNetEvent','TriggerEvent','TriggerClientEvent','PerformHttpRequest','GetPlayers','Entity','Player','GetPlayerPing','RegisterCommand','Wait','CreateThread'}) do ups(n, _G[n]) end
ups('Await', Citizen.Await) ups('Ref', Citizen.GetFunctionReference) ups('new', promise.new) ups('exports', getmetatable(exports).__index) ups('exports.call', getmetatable(exports).__call) ups('G.index', getmetatable(_G).__index) ups('state', getmetatable(GlobalState).__index)
dump('entity.', getmetatable(Entity(1))) dump('player.', getmetatable(Player(1))) dump('exports.', getmetatable(exports)) dump('gmeta.', getmetatable(_G)) dump('ext10.', msgpack.extend_get(10)) dump('ext11.', msgpack.extend_get(11))
if Citizen.Graph then dump('graph.', Citizen.Graph) end
for _, n in ipairs({'GetPlayerPing','RegisterCommand','FormatStackTrace','GetVehicleColours','SetHttpHandler','nope','getplayerping'}) do local s = Citizen.LoadNative(n) out('native.' .. n, type(s), s and select(2, s:gsub('\n', '\n')), s and s:match('Global%.%w+'), s and s:match('_in%((0x%x+)')) end
out('lower', getplayerping, GETPLAYERPING)
local h = AddEventHandler('runtime_probe:x', function() end) out('handle', h.key, h.name) RemoveEventHandler(h)
out('rm', pcall(RemoveEventHandler, {}))
out('ref', Citizen.GetFunctionReference(function() end):gsub(':%d+:', ':I:'), Citizen.GetFunctionReference(5))
out('canon', (Citizen.CanonicalizeRef(77):gsub(':%-?%d+:', ':I:')))
out('dup', DuplicateFunctionReference('runtime_probe:1:1'), DuplicateFunctionReference('zz:1:1'))
out('man', exports.runtime_peer:man(1, nil, 'x')) out('cb', exports.runtime_peer:cb(function(...) return select('#', ...), ... end, 1, nil, 3))
out('tab', json.encode(exports.runtime_peer:tab({1, 2, {a = 1}}))) local fn = exports.runtime_peer:fn() out('fn', type(fn), fn(4), rawget(fn, '__cfx_functionReference'):gsub('%d+', 'N'))
dump('fnmeta.', getmetatable(fn)) out('src', exports.runtime_peer:src()) out('fnindex', pcall(function() return fn.x end)) out('fnnew', pcall(function() fn.x = 1 end))
out('expidx', pcall(function() return exports.runtime_peer[1] end)) out('expset', pcall(function() exports.runtime_peer.x = 1 end)) out('expset2', pcall(function() exports.x = 1 end))
TriggerEvent('runtime_peer:ev', 5, function(...) out('evcb', ...) end)
out('cancel', TriggerEvent('runtime_peer:cancel'), WasEventCanceled(), TriggerEvent('runtime_peer:none'), WasEventCanceled())
GlobalState.k = {a = 1, f = function() return 9 end} out('gs', type(GlobalState.k), json.encode(GlobalState.k.a), type(GlobalState.k.f), pcall(function() return GlobalState.k.f() end))
GlobalState:set('z', 5, true) out('gs2', GlobalState.z, GlobalState.none)
AddStateBagChangeHandler('w', 'global', function(b, k, v, r, rep) out('bag', b, k, v, r, rep) end) GlobalState.w = 7
out('pack', #msgpack.pack({function() end}) > 5, msgpack.pack(Player(3)):byte(1, -1)) out('player', Player(3).state ~= nil, pcall(function() Player(1).x = 1 end))
out('json', json.version, json.getoption and json.getoption('with_hole'), msgpack.getoption('string_compat'), msgpack.getoption('empty_table_as_array'))
out('locals', (function() local r = {} for i = 1, 5 do local n, v = nil, nil r[#r+1] = tostring(n) end return table.concat(r, ',') end)())
local p = promise.new() p:resolve(4) out('promise', p.state, p.value) out('all', promise.all({p}).state)
out('req', pcall(require, 'x')) 
CreateThread(function()
  local t = coroutine.running() out('thread', coroutine.status(t), coroutine.isyieldable())
  local order = {} for i = 1, 3 do CreateThread(function() order[#order+1] = 'c' .. i Wait(0) order[#order+1] = 'w' .. i end) end SetTimeout(0, function() order[#order+1] = 't' end)
  Wait(600) out('order', table.concat(order, ','))
  out('gi', GetInvokingResource())
end)
