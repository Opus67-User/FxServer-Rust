local resourceName = GetCurrentResourceName()
local resourceState = GetResourceState(resourceName)
print(("[FxServer-Rust] Resource %s is %s"):format(resourceName, resourceState))
