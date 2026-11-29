local record = NativeParityResult
local duplicity = record("runtime.duplicity", IsDuplicityVersion())
assert(math.type(duplicity) == "integer" and duplicity == 1, "IsDuplicityVersion result")
local resultCount = record("runtime.duplicity_return_count", select("#", IsDuplicityVersion(false, "ignored")))
assert(resultCount == 1, "IsDuplicityVersion result count")

local gameName = record("runtime.game_name", GetGameName())
local gameNameExtraArgument = record("runtime.game_name_extra_argument", GetGameName("ignored"))
assert(gameName == "fxserver" and gameNameExtraArgument == gameName, "GetGameName result")

local modelHash = record("hash.case_fold", GetHashKey("AdDeR"))
assert(math.type(modelHash) == "integer" and modelHash == -1216765807, "GetHashKey signed result")
assert(record("hash.nul", GetHashKey("adder\0ignored")) == modelHash, "GetHashKey C-string termination")
local forwardSlash = record("hash.forward_slash", GetHashKey("a/b"))
local backslash = record("hash.backslash", GetHashKey("a\\b"))
assert(forwardSlash == -1999067001 and backslash == -2044149260, "GetHashKey slashes")

print("[native-parity] passed IsDuplicityVersion, GetGameName, GetHashKey")
