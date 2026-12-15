use std::{fs, rc::Rc};

use anyhow::{Result, ensure};
use mlua::Lua;

use crate::scripting::{messagepack, new_vm, scheduler};

use super::{
    build_tasks::{self, BuildState},
    references::{self, References},
    vectors,
};

fn resource(references: &Rc<References>, name: &str, instance: i32) -> Result<Lua> {
    let lua = new_vm()?;
    let globals = lua.globals();
    globals.raw_set(
        "GetInstanceId",
        lua.create_function(move |_, ()| Ok(instance))?,
    )?;
    let citizen = lua.create_table()?;
    let helpers = references::register(&lua, &globals, name, &[], Default::default(), references)?;
    build_tasks::register(&lua, &globals, name, references, &helpers[0].1)?;
    for (name, helper) in helpers {
        citizen.raw_set(name, helper)?;
    }
    globals.raw_set("Citizen", citizen)?;
    vectors::register(&lua)?;
    scheduler::register(&lua)?;
    Ok(lua)
}

fn tick(lua: &Lua, name: &str) {
    if let Some(deadline) = scheduler::next_deadline(lua) {
        scheduler::tick(lua, name, deadline);
    }
}

#[test]
fn build_factory_reports_the_first_missing_string_after_conversion() -> Result<()> {
    let references = Rc::new(References::default());
    let lua = resource(&references, "provider", 1)?;
    lua.load(
        r#"
local function missing(id, index)
    local ok, err = pcall(RegisterResourceBuildTaskFactory, id, nil)
    local expected = "native 00000000285b43ca: Argument at index " .. index .. " was null."
    assert(not ok and tostring(err):find(expected, 1, true))
end
missing(false, 0)
missing(0, 0)
missing("", 1)
local calls = 0
missing(setmetatable({}, { __tostring = function()
    calls = calls + 1
    return "factory"
end }), 1)
assert(calls == 1)
"#,
    )
    .exec()?;
    Ok(())
}

#[test]
fn resumes_exports_across_vms_and_transfers_vectors_and_callbacks() -> Result<()> {
    let references = Rc::new(References::default());
    let provider = resource(&references, "provider", 1)?;
    let caller = resource(&references, "caller", 2)?;
    provider
        .load(
            r#"
exports('later', function(payload, callback)
    assert(GetInvokingResource() == 'caller')
    assert(type(payload.location) == 'vector3')
    assert(payload.location == vec(1, 2, 3) and -payload.location == vec3(-1, -2, -3))
    Wait(0)
    assert(GetInvokingResource() == 'caller')
    local next_location = callback(payload.location * 2)
    assert(GetInvokingResource() == 'caller')
    return next_location, function()
        return GetInvokingResource(), quat(1, 2, 3, 4)
    end
end)
"#,
        )
        .exec()?;
    caller.load(
        r#"
CreateThread(function()
    local location, describe = exports.provider:later({ location = vector3(1, 2, 3) }, function(point)
        assert(GetInvokingResource() == 'provider')
        assert(point.x == 2 and point.y == 4 and point.z == 6)
        Wait(0)
        assert(GetInvokingResource() == 'provider')
        return vector2(point.x, point.z)
    end)
    assert(location == vec2(2, vector(6)))
    local caller, rotation = describe()
    assert(caller == 'caller')
    assert(type(rotation) == 'quat' and rotation.w == 1 and rotation.z == 4)
    assert(GetInvokingResource() == nil)
    completed = true
end)
"#,
    ).exec()?;
    for _ in 0..16 {
        tick(&caller, "caller");
        tick(&provider, "provider");
    }
    ensure!(caller.globals().raw_get::<bool>("completed")?);
    Ok(())
}

#[test]
fn reloads_exports_after_restart_and_rejects_old_references() -> Result<()> {
    let references = Rc::new(References::default());
    let provider = resource(&references, "provider", 1)?;
    let caller = resource(&references, "caller", 2)?;
    provider
        .load("exports('version', function() return 'first', function() return 7 end end)")
        .exec()?;
    caller
        .load(
            r#"
held_export = exports.provider.version
version, held_ref = held_export(nil)
raw_reference = held_ref.__cfx_functionReference
local meta = getmetatable(held_ref)
assert(type(meta.__call) == 'function')
meta.__index = meta
meta.__newindex = nil
held_ref.hookId = 'probe'
assert(held_ref.hookId == 'probe' and version == 'first' and held_ref() == 7)
"#,
        )
        .exec()?;
    references.remove_resource("provider");
    drop(provider);
    ensure!(caller.load("return held_ref()").exec().is_err());
    ensure!(caller.load("return held_export(nil)").exec().is_err());
    ensure!(
        caller
            .load("return exports.provider.missing")
            .exec()
            .is_err()
    );
    let replacement = resource(&references, "provider", 1)?;
    replacement
        .load("exports('version', function() return 'second' end)")
        .exec()?;
    caller
        .load("assert(exports.provider:version() == 'second'); assert(DuplicateFunctionReference(raw_reference):match(':%-1$'))")
        .exec()?;
    ensure!(caller.load("return held_ref()").exec().is_err());
    Ok(())
}

#[test]
fn encodes_vector_extensions_in_reference_wire_format() -> Result<()> {
    let references = Rc::new(References::default());
    let lua = resource(&references, "vector_fixture", 1)?;
    let vector = lua.load("return vec(1, -2, 0.5)").eval::<mlua::Value>()?;
    let bytes = [
        0x91, 0xc7, 0x0c, 21, 0, 0, 0x80, 0x3f, 0, 0, 0, 0xc0, 0, 0, 0, 0x3f,
    ];
    let encoded = messagepack::pack_for(&lua, mlua::MultiValue::from_vec(vec![vector]))?;
    ensure!(encoded == bytes);
    let decoded = messagepack::unpack_values(&lua, &bytes)?;
    let check = lua
        .load("return function(v) return type(v) == 'vector3' and v.y == -2 end")
        .eval::<mlua::Function>()?;
    ensure!(check.call::<bool>(decoded)?);
    Ok(())
}

#[test]
fn waits_for_build_callbacks_and_removes_factories_on_stop() -> Result<()> {
    let references = Rc::new(References::default());
    let provider = resource(&references, "provider", 1)?;
    let directory = tempfile::tempdir()?;
    let generated = directory.path().join("generated.lua");
    let destination = generated.clone();
    provider.globals().raw_set(
        "WriteGenerated",
        provider.create_function(move |_, ()| {
            fs::write(&destination, "generated = 37").map_err(mlua::Error::external)
        })?,
    )?;
    provider
        .load(
            r#"
RegisterResourceBuildTaskFactory('generate', function()
    return {
        shouldBuild = function(resource) return resource ~= 'provider' end,
        build = function(resource, finish)
            if resource == 'blocked' then
                return
            end
            Wait(0)
            if resource == 'bad' then
                finish(false, 'fixture failure')
            else
                WriteGenerated()
                finish(true, '')
            end
        end
    }
end)
"#,
        )
        .exec()?;
    let tasks = references.build_tasks();
    ensure!(matches!(tasks.poll("target")?, BuildState::Pending));
    ensure!(!generated.exists());
    tick(&provider, "provider");
    ensure!(matches!(tasks.poll("target")?, BuildState::Ready));
    ensure!(fs::read_to_string(&generated)? == "generated = 37");
    ensure!(matches!(tasks.poll("bad")?, BuildState::Pending));
    tick(&provider, "provider");
    ensure!(
        tasks
            .poll("bad")
            .err()
            .is_some_and(|error| error.to_string().contains("fixture failure"))
    );
    ensure!(matches!(tasks.poll("blocked")?, BuildState::Pending));
    references.remove_resource("provider");
    ensure!(tasks.poll("blocked").is_err());
    ensure!(matches!(tasks.poll("target")?, BuildState::Ready));
    Ok(())
}
