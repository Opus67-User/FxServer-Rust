use std::{fs, path::Path};

use mlua::{Lua, Result, Table};

const CLIENT: &str = r#"
running, handlers, points = {}, {}, {}
auto, forced, following = false, 0, 1
function GetCurrentResourceName() return 'freeroam' end
function GetResourceState(name) return running[name] and 'started' or 'stopped' end
function AddEventHandler(name, handler) handlers[name] = handler end
local manager = {}
function manager:addSpawnPoint(point)
    assert(running.spawnmanager)
    local copy = {}
    for key, value in pairs(point) do copy[key] = value end
    copy.idx, following = following, following + 1
    points[#points + 1] = copy
    return copy.idx
end
function manager:removeSpawnPoint(idx)
    assert(running.spawnmanager)
    for i, point in ipairs(points) do
        if point.idx == idx then return table.remove(points, i) end
    end
    error('unknown spawn point')
end
function manager:setAutoSpawn(value) assert(running.spawnmanager) auto = value end
function manager:forceRespawn() assert(running.spawnmanager) forced = forced + 1 end
exports = { spawnmanager = manager }
function start(name)
    running[name] = true
    if name == 'freeroam' then script() end
end
function started(name)
    if running.freeroam then handlers.onClientResourceStart(name) end
end
function stop(name)
    if running.freeroam then handlers.onResourceStop(name) end
    running[name] = nil
    if name == 'spawnmanager' then points, auto, following = {}, false, 1 end
end
"#;

fn client() -> Result<Lua> {
    let lua = Lua::new();
    lua.load(CLIENT).exec()?;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/[local]/freeroam/client.lua");
    let script = lua.load(fs::read_to_string(path)?).into_function()?;
    lua.globals().set("script", script)?;
    Ok(lua)
}

#[test]
fn first_spawn_waits_for_spawnmanager_in_every_start_order() -> Result<()> {
    for order in [
        "start('spawnmanager') started('spawnmanager') start('freeroam') started('freeroam')",
        "start('spawnmanager') start('freeroam') started('spawnmanager') started('freeroam')",
        "start('freeroam') started('freeroam') start('spawnmanager') started('spawnmanager')",
    ] {
        let lua = client()?;
        lua.load(order).exec()?;
        lua.load("started('other') assert(#points == 6 and auto and forced == 1)")
            .exec()?;
        for point in lua
            .globals()
            .get::<Table>("points")?
            .sequence_values::<Table>()
        {
            let point = point?;
            for key in ["x", "y", "z", "heading"] {
                assert_ne!(point.get::<f64>(key)?.fract(), 0.);
            }
            assert_eq!(point.get::<String>("model")?, "a_m_y_skater_01");
        }
    }
    Ok(())
}

#[test]
fn restarting_either_resource_keeps_one_set_of_spawn_points() -> Result<()> {
    client()?
        .load(
            r#"
            start('spawnmanager')
            exports.spawnmanager:addSpawnPoint({ other = true })
            start('freeroam')
            started('freeroam')
            assert(#points == 7 and auto and forced == 1)

            stop('freeroam')
            assert(#points == 1 and points[1].other and not auto)
            start('freeroam')
            started('freeroam')
            assert(#points == 7 and auto and forced == 2)

            stop('spawnmanager')
            start('spawnmanager')
            exports.spawnmanager:addSpawnPoint({ other = true })
            started('spawnmanager')
            assert(#points == 7 and auto and forced == 3)

            stop('spawnmanager')
            stop('freeroam')
            start('spawnmanager')
            start('freeroam')
            started('spawnmanager')
            started('freeroam')
            assert(#points == 6 and auto and forced == 4)
            "#,
        )
        .exec()
}
