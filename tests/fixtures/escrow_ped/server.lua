assert(GetConvar('sv_licenseKey', 'private') == 'private')
assert(GetConvar('sv_licenseKeyToken', 'private') == 'private')
assert(GetConvar('sv_lan', '') == 'false')
print('ESCROW_CHECK private')

AddEventHandler('playerDropped', function()
    print('ESCROW_CHECK disconnected')
end)

RegisterNetEvent('escrow_check:result', function(result)
    if type(result) == 'string' and #result == 12 and not result:find('[^01]') then
        print('ESCROW_CHECK result ' .. result)
    end
end)
