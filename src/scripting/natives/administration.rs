use std::rc::Rc;

use mlua::{Function, Lua, LuaString, MultiValue, Table, Value};

use super::{
    arguments::{c_string, convert_string, scalar_argument, string_argument},
    players::player_id,
};
use crate::scripting::ScriptResources;

pub(super) const CONSOLE_LISTENER: i64 = 0x281b_5448;

pub(super) const REGISTER: i64 = 0x5fa7_9b0f;

fn word(allowed: bool) -> Value {
    if allowed {
        Value::Integer(1)
    } else {
        Value::Boolean(false)
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    resources: &Rc<ScriptResources>,
    get_reference: &Function,
) -> mlua::Result<(Function, Function)> {
    let admin = Rc::clone(&resources.admin);
    let tostring: Function = globals.raw_get("tostring")?;
    let channel = format!("script:{resource}");
    let references = Rc::clone(&resources.references);
    let output = Rc::new(move |parts: Vec<Vec<u8>>| {
        if admin.capturing_print() {
            for part in parts {
                admin.capture_print(&String::from_utf8_lossy(&part));
            }
        } else {
            crate::console::write(&channel, &parts.concat(), false)
                .map_err(mlua::Error::external)?;
            for part in parts {
                admin.console.record(&references, &channel, c_string(&part));
            }
        }
        mlua::Result::Ok(())
    });
    let write = Rc::clone(&output);
    let trace = lua.create_function(move |lua, values: MultiValue| {
        let Some(text) = values
            .front()
            .filter(|value| {
                matches!(
                    value,
                    Value::String(_) | Value::Integer(_) | Value::Number(_)
                )
            })
            .map(|value| lua.coerce_string(value.clone()))
            .transpose()?
            .flatten()
        else {
            let name = lua
                .inspect_stack(0, |frame| frame.names().name.map(|name| name.into_owned()))
                .flatten();
            let name = name.as_deref().unwrap_or("Trace");
            return Err(crate::scripting::library::argument_error(
                lua, name, 1, "string", &values,
            ));
        };
        write(vec![c_string(&text.as_bytes()).to_vec()])
    })?;
    globals.raw_set("RconPrint", trace)?;
    globals.raw_set("RconLog", lua.create_function(|_, _: MultiValue| Ok(()))?)?;
    globals.raw_set(
        "print",
        lua.create_function(move |_, values: MultiValue| {
            let mut parts = Vec::new();
            for (index, value) in values.into_iter().enumerate() {
                let text: LuaString = tostring.call(value)?;
                if index != 0 {
                    parts.push(b"\t".to_vec());
                }
                parts.push(text.as_bytes().to_vec());
            }
            parts.push(b"\n".to_vec());
            output(parts)
        })?,
    )?;

    let admin = Rc::clone(&resources.admin);
    globals.raw_set(
        "GetConsoleBuffer",
        lua.create_function(move |lua, ()| admin.console.buffer(lua))?,
    )?;

    let admin = Rc::clone(&resources.admin);
    let owner = resource.to_owned();
    let references = Rc::clone(&resources.references);
    let convert = string_argument(lua)?;
    let register_listener = lua.create_function(move |_, identity: Value| {
        let identity = convert_string(&convert, identity, CONSOLE_LISTENER as u32, 0)?;
        if let Some(reference) = references.retain(c_string(&identity.as_bytes()))? {
            admin.console.register(&owner, reference);
        }
        Ok(false)
    })?;
    let named_listener = crate::scripting::builtin::load!(
        lua,
        "Resource console listener registration",
        "local register, ref = ...; return function(callback) return register(ref(callback)) end"
    )?
    .call::<Function>((&register_listener, get_reference))?;
    globals.raw_set("RegisterConsoleListener", named_listener)?;

    let owner = resource.to_owned();
    let admin = Rc::clone(&resources.admin);
    let refs = Rc::clone(&resources.references);
    let convert = string_argument(lua)?;
    let restriction = scalar_argument(lua, REGISTER as u32)?;
    let register = lua.create_function(
        move |_, (name, identity, restricted): (Value, Value, Value)| {
            let name = convert_string(&convert, name, REGISTER as u32, 0)?;
            let identity = convert_string(&convert, identity, REGISTER as u32, 1)?;
            let restricted = restriction.call::<i32>(restricted)? != 0;
            if let Some(reference) = refs.retain(c_string(&identity.as_bytes()))?
                && let Some((_, handler)) = reference.resolve()?
            {
                admin.register(
                    &owner,
                    &String::from_utf8_lossy(c_string(&name.as_bytes())),
                    restricted,
                    handler,
                );
            }
            Ok(false)
        },
    )?;
    let named = crate::scripting::builtin::load!(lua, "Resource command registration", "local register, ref = ...; return function(name, fn, restricted) return register(name, ref(fn), restricted) end")?
        .call::<Function>((&register, get_reference))?;
    globals.raw_set("RegisterCommand", named)?;

    let admin = Rc::clone(&resources.admin);
    let owner = resource.to_owned();
    let convert = string_argument(lua)?;
    globals.raw_set(
        "ExecuteCommand",
        lua.create_function(move |_, command| {
            let text = convert_string(&convert, command, 0x561c_060b, 0)?;
            admin.execute(&owner, &String::from_utf8_lossy(c_string(&text.as_bytes())));
            Ok(false)
        })?,
    )?;
    let admin = Rc::clone(&resources.admin);
    globals.raw_set(
        "GetRegisteredCommands",
        lua.create_function(move |lua, ()| admin.enumerate(lua, None))?,
    )?;

    let admin = Rc::clone(&resources.admin);
    let convert = string_argument(lua)?;
    globals.raw_set(
        "GetResourceCommands",
        lua.create_function(move |lua, name| {
            let name = convert_string(&convert, name, 0x9762_8584, 0)?;
            admin.enumerate(
                lua,
                Some(&String::from_utf8_lossy(c_string(&name.as_bytes()))),
            )
        })?,
    )?;
    let admin = Rc::clone(&resources.admin);
    let convert = string_argument(lua)?;
    globals.raw_set(
        "IsAceAllowed",
        lua.create_function(move |_, object| {
            let object = convert_string(&convert, object, 0x7ebb_9929, 0)?;
            Ok(word(admin.current_allowed(&String::from_utf8_lossy(
                c_string(&object.as_bytes()),
            ))))
        })?,
    )?;
    let admin = Rc::clone(&resources.admin);
    let convert = string_argument(lua)?;
    globals.raw_set(
        "IsPrincipalAceAllowed",
        lua.create_function(move |_, (principal, object)| {
            let principal = convert_string(&convert, principal, 0x37cf_52ce, 0)?;
            let object = convert_string(&convert, object, 0x37cf_52ce, 1)?;
            Ok(word(admin.principal_allowed(
                &String::from_utf8_lossy(c_string(&principal.as_bytes())),
                &String::from_utf8_lossy(c_string(&object.as_bytes())),
            )))
        })?,
    )?;
    let admin = Rc::clone(&resources.admin);
    let convert = string_argument(lua)?;
    globals.raw_set(
        "IsPlayerAceAllowed",
        lua.create_function(move |_, (id, object)| {
            let id = convert_string(&convert, id, 0xdeda_e23d, 0)?;
            let Some(id) = player_id(&id.as_bytes()) else {
                return Ok(Value::Boolean(false));
            };
            if matches!(object, Value::Nil) {
                return Ok(Value::Boolean(false));
            }
            let object = convert_string(&convert, object, 0xdeda_e23d, 1)?;
            Ok(word(admin.player_allowed(
                id,
                &String::from_utf8_lossy(c_string(&object.as_bytes())),
            )))
        })?,
    )?;
    Ok((register, register_listener))
}
