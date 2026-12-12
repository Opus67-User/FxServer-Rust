local joined = 0

AddEventHandler('playerJoining', function()
    joined = joined + 1
    if joined == 2 then
        SetPlayerRoutingBucket(source, 7)
    end
    print(('ARRAY-PEER|%d|%d'):format(joined, GetPlayerRoutingBucket(source)))
end)
