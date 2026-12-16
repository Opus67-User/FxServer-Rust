local principals = {
    "group.scope_unrelated",
    "group.scope_link",
    "group.scope_parent",
    "builtin.everyone",
    "group.scope_child"
}

for _, principal in ipairs(principals) do
    for _, rule in ipairs({"direct_allow", "direct_deny", "parent_allow", "parent_deny"}) do
        local allowed = IsPrincipalAceAllowed(principal, "scope." .. rule)
        print(("EVERYONE|%s|%s|%s|%s"):format(principal, rule, type(allowed), tostring(allowed)))
    end
end
