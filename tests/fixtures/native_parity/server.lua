local duplicity = IsDuplicityVersion()
assert(math.type(duplicity) == "integer" and duplicity == 1, "IsDuplicityVersion result")
assert(select("#", IsDuplicityVersion(false, "ignored")) == 1, "IsDuplicityVersion result count")
assert(GetGameName() == "fxserver" and GetGameName("ignored") == "fxserver", "GetGameName result")

local modelHash = GetHashKey("AdDeR")
assert(math.type(modelHash) == "integer" and modelHash == -1216765807, "GetHashKey signed result")
assert(GetHashKey("adder\0ignored") == modelHash, "GetHashKey C-string termination")
assert(GetHashKey("a/b") == -1999067001 and GetHashKey("a\\b") == -2044149260, "GetHashKey slashes")

print("[native-parity] passed IsDuplicityVersion, GetGameName, GetHashKey")
