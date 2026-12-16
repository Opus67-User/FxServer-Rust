local provider = exports.replacement_provider
local retained = provider.version
print('export-replacement before ' .. retained(provider))
assert(provider:replace())
print('export-replacement same-proxy ' .. provider:version())
print('export-replacement new-proxy ' .. exports.replacement_provider:version())
print('export-replacement retained ' .. retained(provider))
