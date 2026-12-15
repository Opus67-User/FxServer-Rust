use std::{rc::Rc, time::Instant};

use mlua::{Lua, LuaString, Table, Value};

use super::{
    arguments::{c_string, scalar_argument, string_argument},
    players::Players,
};
use crate::config::{SharedStartupState, StartupState};

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    players: &Rc<Players>,
    state: &SharedStartupState,
) -> mlua::Result<()> {
    let listing = state.clone();
    let scalar = scalar_argument(lua, 0x13b6_855d)?;
    globals.raw_set(
        "FlagServerAsPrivate",
        lua.create_function(move |_, value: Value| {
            let private = scalar.call::<i32>(value)? != 0;
            let mut state = StartupState::write(&listing);
            if state.listing_private != private {
                state.listing_private = private;
                state.listing_refresh.send_replace(());
            }
            Ok(false)
        })?,
    )?;
    let players = players.clone();
    let state = state.clone();
    let ban = lua.create_function(
        move |_, (id, reason): (Option<LuaString>, Option<LuaString>)| {
            if let Some(ids) = id.and_then(|id| players.identifiers(&id)) {
                let reason = reason
                    .map(|s| {
                        String::from_utf8_lossy(c_string(&s.as_bytes()))
                            .chars()
                            .take(512)
                            .collect()
                    })
                    .unwrap_or_default();
                StartupState::write(&state).temporary_ban(&ids, reason, Instant::now());
            }
            Ok(false)
        },
    )?;
    let wrapper = lua.load("local ban, stringify = ...; return function(id, reason) return ban(stringify(id), stringify(reason)) end")
        .set_name("TempBanPlayer")
        .call::<mlua::Function>((ban, string_argument(lua)?))?;
    globals.raw_set("TempBanPlayer", wrapper)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;

    #[test]
    fn listing_and_ban_calls_match_stock_result_counts() -> anyhow::Result<()> {
        use crate::{resources::ResourceCatalog, scripting::ScriptRuntime};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/temporary-player-ban");
        let mut config = ServerConfig::default();
        config.start_resources.push("temp_ban_probe".into());
        let state = StartupState::new(&config);
        let runtime = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&root)?,
            &config,
            state.clone(),
            None,
            None,
            None,
        )?;
        let resources = runtime.lifecycle.resources.borrow();
        let lua = resources[0].test_lua();
        let mut refresh = StartupState::read(&state).listing_refresh.subscribe();
        lua.load(
            r#"
            for _, f in ipairs({FlagServerAsPrivate, TempBanPlayer}) do
                for _, args in ipairs({{}, {false}, {true}, {0}, {'99999'}, {'99999', 'why'}}) do
                    local result = table.pack(f(table.unpack(args)))
                    assert(result.n == 1 and result[1] == false)
                end
            end
            assert(FlagServerAsPrivate(true) == false)
        "#,
        )
        .exec()?;
        assert!(StartupState::read(&state).listing_private);
        assert!(refresh.has_changed()?);
        refresh.borrow_and_update();
        lua.load("assert(Citizen.InvokeNative(0x13b6855d, false) == false)")
            .exec()?;
        assert!(!StartupState::read(&state).listing_private);
        assert!(refresh.has_changed()?);
        Ok(())
    }

    #[test]
    fn temporary_bans_follow_verified_licenses_and_expire() {
        let state = StartupState::new(&ServerConfig::default());
        let mut state = StartupState::write(&state);
        let now = Instant::now();
        let lan = ["ip:127.0.0.1".to_string()];
        state.temporary_ban(&lan, "ignored".into(), now);
        let user = ["license:fixture".to_string(), lan[0].clone()];
        assert!(state.temporary_ban_reason(&user, now).is_none());
        state.temporary_ban(&user, "test reason".into(), now);
        assert!(state.temporary_ban_reason(&lan, now).is_none());
        assert_eq!(
            state.temporary_ban_reason(&user[..1], now),
            Some("test reason")
        );
        assert!(
            state
                .temporary_ban_reason(&user, now + std::time::Duration::from_secs(3600))
                .is_none()
        );
    }
}
