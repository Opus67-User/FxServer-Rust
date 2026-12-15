use mlua::{Function, Lua, MetaMethod, Result, Table, UserDataFields};

struct Polygon;

pub(super) fn register(lua: &Lua) -> Result<()> {
    let load_glm = lua.create_function(|lua, ()| {
        let allocate = lua.create_function(|lua, ()| lua.create_any_userdata(Polygon))?;
        let glm = crate::scripting::builtin::load!(lua, "glm", include_str!("glm.lua"))?
            .call::<Table>(allocate)?;
        let polygon: Table = glm.raw_get("polygon")?;
        lua.register_userdata_type::<Polygon>(|fields| {
            for op in [
                MetaMethod::Index,
                MetaMethod::NewIndex,
                MetaMethod::Len,
                MetaMethod::ToString,
                MetaMethod::Add,
                MetaMethod::Sub,
                MetaMethod::Mul,
                MetaMethod::Pairs,
            ] {
                let methods = polygon.clone();
                fields.add_meta_field_with(op, move |_| methods.raw_get::<Function>(op.name()));
            }
        })?;
        Ok(glm)
    })?;
    crate::scripting::builtin::load!(
        lua,
        "Built-in modules",
        r##"
        local load_glm = ...
        local loaded, globals, kind, string, raise = nil, _G, type, tostring, error
        local get, count = rawget, select
        function require(...)
            local name = ...
            if kind(name) == "number" then name = string(name) end
            if kind(name) ~= "string" then
                local actual = count("#", ...) == 0 and "no value" or kind(name)
                raise("bad argument #1 to 'require' (string expected, got " .. actual .. ")", 2)
            end
            if name == "glm" then
                if not loaded then
                    loaded = load_glm()
                    globals.glm = loaded
                end
                return loaded
            end
            if name == "math" or name == "string" or name == "table" or name == "utf8"
                or name == "json" or name == "msgpack" or name == "_G" or name == "io"
                or name == "os" or name == "coroutine" or name == "debug" then
                local module = get(globals, name)
                if module ~= nil then return module end
            end
            raise("module '" .. name .. "' not found", 2)
        end
        "##
    )?
    .call(load_glm)
}

#[cfg(test)]
mod tests {
    #[test]
    fn matches_stock_glm_zones_probe() -> anyhow::Result<()> {
        let lua = crate::scripting::new_vm()?;
        super::super::register(&lua)?;
        let cases = lua
            .load(include_str!("glm_probe.lua"))
            .set_name("glm probe")
            .eval::<usize>()?;
        assert_eq!(cases, 28);
        Ok(())
    }
}
