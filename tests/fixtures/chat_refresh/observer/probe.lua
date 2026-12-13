local function report(label)
    print('CHECK|'..label..'|'..GetResourceMetadata('chat','version',0)..'|'..GetResourceState('chat'))
    print('CHECK|ui|'..tostring(LoadResourceFile('chat','dist/ui.html') ~= nil))
end
report('before')
AddEventHandler('onResourceStart', function(name)
    if name=='chat' then
        SetTimeout(250,function()
            report('after')
            print('CHECK|DONE')
        end)
    end
end)
