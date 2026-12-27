use mlua::{Error, Lua, MultiValue, ObjectLike, Value};

use crate::{
    config::{SharedStartupState, StartupState},
    scripting::messagepack,
};

const EVENT: &[u8] = b"__cfx_export_";

pub(super) fn answer(
    lua: &Lua,
    state: &SharedStartupState,
    event: &[u8],
    payload: &[u8],
) -> mlua::Result<()> {
    let Some(export) = event.strip_prefix(EVENT) else {
        return Ok(());
    };
    let Some(service) = StartupState::read(state).escrow.clone() else {
        return Ok(());
    };
    let Ok(export) = std::str::from_utf8(export) else {
        return Ok(());
    };
    let Some((resource, method)) = export
        .match_indices('_')
        .map(|(index, _)| (&export[..index], &export[index + 1..]))
        .find(|(resource, _)| service.runs_lua(resource))
    else {
        return Ok(());
    };
    let (resource, method) = (resource.to_owned(), method.to_owned());
    let call = lua.create_function(move |lua, arguments: MultiValue| {
        let count = arguments.len();
        let result = service
            .export(&resource, &method, count, messagepack::pack(arguments)?)
            .map_err(Error::external)?;
        let (values, count) = messagepack::unpack_network(lua, &result)?;
        (1..=count)
            .map(|index| values.raw_get::<Value>(index))
            .collect::<mlua::Result<MultiValue>>()
    })?;
    if let Value::Table(arguments) = messagepack::unpack(lua, payload)?
        && let Value::Table(receiver) = arguments.raw_get(1)?
    {
        receiver.call::<()>(call)?;
    }
    Ok(())
}
