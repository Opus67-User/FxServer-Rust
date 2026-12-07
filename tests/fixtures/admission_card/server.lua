AddEventHandler("playerConnecting", function(name, _, deferrals)
    deferrals.defer()
    Wait(100)
    local card = {
        type = "AdaptiveCard",
        version = "1.0",
        body = {{type = "TextBlock", text = "Local admission"}},
        actions = {{type = "Action.Submit", title = "Continue", data = {choice = "yes"}}}
    }
    if name == "Serialized" then
        card = '{"type":"AdaptiveCard","version":"1.0","body":[{"type":"TextBlock","text":"Local admission"}],"actions":[{"type":"Action.Submit","title":"Continue","data":{"choice":"yes"}}]}'
    end
    deferrals.presentCard(card, function(data, raw)
        if data.choice == "yes" and raw == '{"choice":"yes"}' then
            deferrals.done()
        else
            deferrals.done("Card declined.")
        end
    end)
end)
