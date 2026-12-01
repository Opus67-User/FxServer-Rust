local name = GetCurrentResourceName()
local variables = {
    'cfg_phase', 'cfg_conflict', 'cfg_cli', 'cfg_public', 'cfg_cli_public',
    'cfg_replicated', 'cfg_empty', 'cfg_words', 'cfg_url', 'cfg_quote',
    'cfg_backslash', 'cfg_json', 'cfg_tail', 'cfg_bad', 'resources_useSystemChat', 'sv_hostname'
}
local function hex(value)
    return (value:gsub('.', function(byte) return ('%02x'):format(byte:byte()) end))
end
for _, variable in ipairs(variables) do
    print(('CFGPROBE|%s|%s|%s'):format(name, variable, hex(GetConvar(variable, '<missing>'))))
end
if name == 'cfg_cli_end' then print('CFG_PROBE_DONE') end
