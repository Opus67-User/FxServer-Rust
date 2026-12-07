AddEventHandler("playerConnecting", function(name, _, deferrals)
    deferrals.defer()
    Wait(100)
    local card = {
        type = "AdaptiveCard",
        version = "1.0",
        body = {{type = "TextBlock", text = "Local admission"}},
        actions = {
            {type = "Action.Submit", title = "Continue", data = {choice = "yes"}},
            {type = "Action.Submit", title = "Decline", data = {choice = "no"}}
        }
    }
    if name == "Serialized" then
        card = '{"type":"AdaptiveCard","version":"1.0","body":[{"type":"TextBlock","text":"Local admission"}],"actions":[{"type":"Action.Submit","title":"Continue","data":{"choice":"yes"}},{"type":"Action.Submit","title":"Decline","data":{"choice":"no"}}]}'
    end
    deferrals.presentCard(card, function(data, raw)
        print(("CARD-UI|%s|%s"):format(tostring(data.choice), tostring(type(raw) == "string")))
        if data.choice == "yes" and raw == '{"choice":"yes"}' then
            deferrals.done()
        else
            deferrals.done("Card declined.")
        end
    end)
end)
