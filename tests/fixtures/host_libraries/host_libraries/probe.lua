local function check(key, ...)
    local row = {'CHECK',key}
    for i=1,select('#',...) do
        local v = select(i,...)
        row[#row+1] = (tostring(v):gsub('[\r\n\t]','~'))
    end
    print(table.concat(row,'|'))
end

local function hex(s)
    return (s:gsub('.',function(c) return ('%02x'):format(c:byte()) end))
end

local m = msgpack
for _,option in ipairs({'double','unsigned','string_compat','without_hole','full64bits',
    'empty_table_as_array','integer','float','string_binary','with_hole','always_as_map',
    'small_lua','long_double','sentinel','ignore_invalid'}) do
    check(option,m.getoption(option))
end
local p = m.new()
m.set_string('string_binary')
p:t():f():null():string('x')
m.packers.fix_int16(p,1)
p(2,3)
local result = p .. 'Z'
check('buffer',#p,hex(tostring(p)),result,hex(m.pack('x')))
m.set_string('string_compat')
local names = {}
for k in pairs(m.packers) do names[#names+1]=k end
table.sort(names)
for _,k in ipairs(names) do
    local v = 1
    if k=='vector' then v=vector3(1,2,3)
    elseif k=='array' or k=='map' or k=='table' or k=='_table' then v={1} end
    local item=m.new()
    local ok,ret=pcall(m.packers[k],item,v)
    check('packer.'..k,ok,ret==item,hex(tostring(item)))
end
local ext=m.extend({__ext=-4,__pack=function(v) return v.text end,
    __unpack=function(data,tag) return tag..':'..hex(data) end})
local encoded=m.pack(setmetatable({text='\0x'},ext))
check('extension',hex(encoded),m.extend_get(-4)==ext,m.unpack(encoded))
m.extend_clear(-4)
check('clear',hex(m.unpack(encoded)))
m.setoption('sentinel',true)
check('null',m.unpack(m.pack_args(nil,1))[1]==m.null)
m.setoption('sentinel',false)
local a,b=vector3(1,2,3),vec(1,2,3)
check('identity',a==b,rawequal(a,b),({[a]='same'})[b])
local entries={}
for k,v in pairs(a) do entries[#entries+1]=k..'='..v end
check('pairs',table.concat(entries,','))
check('concatenate',pcall(function() return 'v='..a end))
check('metamethod',pcall(function() return a+setmetatable({},{__add=function(v) return v.x end}) end))
check('constructor',pcall(function() return vector3(1,2) end))
for i,parts in ipairs({{'return ',42},{'return ',false},{'return 7','','+'},{'return )'},{'return x'}}) do
    local n=0
    local f,err=load(function() n=n+1 return parts[n] end,'=reader','t',{x=19})
    check('reader.'..i,n,f and f(),err)
end
local _,err=load(function() error('reader failure',0) end)
check('reader.error',err)
local function fail() local missing=nil return missing.field end
local ok,message=xpcall(fail,function(e) return debug.traceback(e,2) end)
check('trace',ok,message)
for i,s in ipairs({'[1,,2]','{"a":1,,}','"\\uD800"','[1e]','[+1]','[.5]','{"a":1 "b":2}','[true,]','[0x1]','{"x":/* hi */true}'}) do
    local v,pos,reason=json.decode(s)
    check('json.'..i,v and json.encode(v),pos,reason)
end
for _,s in ipairs({'1e','1e+','1E-','[1e+,2]','[1.]','1.','-','[-]','01','[01]','1e309'}) do
    local v,pos,reason=json.decode(s)
    check('number.'..s,v and json.encode(v),pos,reason)
end
local key={[a]='key'}
check('derived',key[a+vec3(0)],key[a.xyz],key[m.unpack(m.pack(a))],key[-(-a)])
check('quat',rawequal(quat(1,2,3,4),quat(1,2,3,4)))
for _,name in ipairs({'pretty','indent','sort_keys','single_line','vectorarray','null','empty_table_as_array','with_hole','decoder_preset'}) do
    local old=json.getoption(name)
    local new=name=='decoder_preset' and 'extended' or not old
    json.setoption(name,new)
    check('option.'..name,old,json.getoption(name))
    json.setoption(name,old)
end
check('DONE')
