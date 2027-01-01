use std::{ffi::c_int, rc::Rc};

use mlua::{Function, LightUserData, Lua, MultiValue, Result, Table, Value, ffi};

use super::super::arguments::{ScalarArgument, c_string};
use super::super::vectors::Vector;
use crate::scripting::native_functions::{general, with_fast_path};
use crate::server::{ScriptEntity, ScriptWorld};

#[derive(Clone, Copy)]
pub(super) enum Reply {
    Nothing,
    Integer(i32),
    Flag(bool),
    Float(f32),
    Vector([f32; 3]),
    Plate([u8; 8]),
    Integers([i32; 3], usize),
    Outputs(Option<[i32; 3]>, usize),
}

impl Reply {
    unsafe fn push(self, state: *mut ffi::lua_State) -> c_int {
        unsafe {
            match self {
                Self::Nothing => ffi::lua_pushnil(state),
                Self::Integer(value) => ffi::lua_pushinteger(state, value.into()),
                Self::Flag(true) => ffi::lua_pushinteger(state, 1),
                Self::Flag(false) => ffi::lua_pushboolean(state, 0),
                Self::Float(value) => ffi::lua_pushnumber(state, value.into()),
                Self::Vector(components) => Vector::xyz(components).push(state),
                Self::Plate(plate) => {
                    let text = c_string(&plate);
                    ffi::lua_pushlstring(state, text.as_ptr().cast(), text.len());
                }
                Self::Integers(values, count) => {
                    for value in &values[..count] {
                        ffi::lua_pushinteger(state, (*value).into());
                    }
                    return count as c_int;
                }
                Self::Outputs(values, count) => {
                    ffi::lua_pushinteger(state, values.is_some().into());
                    for index in 0..count {
                        match values {
                            Some(values) => ffi::lua_pushinteger(state, values[index].into()),
                            None => ffi::lua_pushnil(state),
                        }
                    }
                    return count as c_int + 1;
                }
            }
        }
        1
    }

    unsafe fn push_boolean(self, state: *mut ffi::lua_State) -> c_int {
        let value = match self {
            Self::Integer(value) => value != 0,
            Self::Flag(value) => value,
            reply => return unsafe { reply.push(state) },
        };
        unsafe { ffi::lua_pushboolean(state, value.into()) };
        1
    }
}

type Words = [i32; 2];
type Read = dyn Fn(&ScriptWorld, Words) -> Option<Reply>;

pub(super) struct Query {
    world: Option<ScriptWorld>,
    slot: ScalarArgument,
    missing: Reply,
    takes_any_handle: bool,
    arguments: usize,
    read: Box<Read>,
}

impl Query {
    fn reply(&self, words: Words) -> Option<Reply> {
        if self.takes_any_handle {
            let world = self.world.as_ref();
            return Some(
                world
                    .and_then(|world| (self.read)(world, words))
                    .unwrap_or(self.missing),
            );
        }
        if words[0] == 0 {
            return Some(self.missing);
        }
        (self.read)(self.world.as_ref()?, words)
    }

    fn function(self, lua: &Lua) -> Result<Function> {
        let query = Rc::new(self);
        let data = LightUserData(Rc::as_ptr(&query).cast_mut().cast());
        let general = lua.create_function(move |lua, (handle, second): (Value, Value)| {
            let handle = query.slot.word(handle)?;
            let second = match query.arguments {
                2 => query.slot.word(second)?,
                _ => 0,
            };
            let reply = query
                .reply([handle, second])
                .ok_or_else(|| query.slot.invalid_entity(handle))?;
            unsafe {
                lua.exec_raw::<MultiValue>((), |state| {
                    reply.push(state);
                })
            }
        })?;
        with_fast_path(lua, &general, data, query_entity)
    }
}

unsafe fn word(state: *mut ffi::lua_State, index: c_int) -> Option<i32> {
    unsafe {
        match ffi::lua_type(state, index) {
            ffi::LUA_TNONE | ffi::LUA_TNIL => Some(0),
            ffi::LUA_TBOOLEAN => Some(ffi::lua_toboolean(state, index)),
            ffi::LUA_TNUMBER if ffi::lua_isinteger(state, index) != 0 => {
                Some(ffi::lua_tointeger(state, index) as i32)
            }
            _ => None,
        }
    }
}

#[unsafe(export_name = "fxserver_query_entity")]
unsafe extern "C-unwind" fn query_entity(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let query = &*ffi::lua_touserdata(state, ffi::lua_upvalueindex(2)).cast::<Query>();
        let second = match query.arguments {
            2 => word(state, 2),
            _ => Some(0),
        };
        if let (Some(handle), Some(second)) = (word(state, 1), second)
            && let Some(reply) = query.reply([handle, second])
        {
            return reply.push(state);
        }
        general(state)
    }
}

#[unsafe(export_name = "fxserver_push_query")]
unsafe extern "C-unwind" fn push_query(
    state: *mut ffi::lua_State,
    query: *const Query,
    handle: i32,
    second: i32,
) -> c_int {
    unsafe {
        (*query)
            .reply([handle, second])
            .map_or(0, |reply| reply.push(state))
    }
}

const QUERY_SLOT: c_int = 4;

unsafe extern "C-unwind" fn query_entity_directly(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let query = &*ffi::lua_touserdata(state, ffi::lua_upvalueindex(QUERY_SLOT)).cast::<Query>();
        let count = query.arguments as c_int;
        let typed = |index| match ffi::lua_type(state, index) {
            ffi::LUA_TBOOLEAN => Some(ffi::lua_toboolean(state, index)),
            _ if ffi::lua_isinteger(state, index) != 0 => {
                i32::try_from(ffi::lua_tointeger(state, index)).ok()
            }
            _ => None,
        };
        if ffi::lua_gettop(state) == count
            && let Some(handle) = typed(1)
            && let Some(second) = if count == 2 { typed(2) } else { Some(0) }
            && let Some(reply) = query.reply([handle, second])
        {
            return if ffi::lua_toboolean(state, ffi::lua_upvalueindex(QUERY_SLOT + 1)) != 0 {
                reply.push_boolean(state)
            } else {
                reply.push(state)
            };
        }
        match ffi::lua_tocfunction(state, ffi::lua_upvalueindex(QUERY_SLOT + 2)) {
            Some(function) => function(state),
            None => 0,
        }
    }
}

pub(in crate::scripting) fn query(lua: &Lua, native: &Function) -> Result<Option<LightUserData>> {
    let mut query = None;
    unsafe {
        lua.exec_raw::<()>(native, |state| {
            if ffi::lua_tocfunction(state, 1).is_some_and(|function| {
                std::ptr::fn_addr_eq(function, query_entity as ffi::lua_CFunction)
            }) {
                ffi::lua_getupvalue(state, 1, 2);
                query = Some(LightUserData(ffi::lua_touserdata(state, -1)));
            }
            ffi::lua_settop(state, 0);
        })?;
    }
    Ok(query)
}

pub(in crate::scripting) fn typed_query(
    lua: &Lua,
    typed: &Function,
    query: LightUserData,
    boolean: bool,
) -> Result<Function> {
    unsafe {
        lua.exec_raw((typed, query, boolean), |state| {
            let function = ffi::lua_tocfunction(state, 1);
            for index in 1..QUERY_SLOT {
                if ffi::lua_getupvalue(state, 1, index).is_null() {
                    ffi::lua_pushnil(state);
                }
            }
            ffi::lua_rotate(state, 2, QUERY_SLOT - 1);
            if let Some(function) = function {
                ffi::lua_pushcfunction(state, function);
            }
            ffi::lua_pushcclosure(state, query_entity_directly, QUERY_SLOT + 2);
            ffi::lua_rotate(state, 1, 1);
            ffi::lua_settop(state, 1);
        })
    }
}

pub(super) struct Queries<'a> {
    pub(super) lua: &'a Lua,
    pub(super) globals: &'a Table,
    pub(super) world: &'a Option<ScriptWorld>,
}

impl Queries<'_> {
    pub(super) fn function(
        &self,
        hash: u32,
        missing: Reply,
        arguments: usize,
        read: impl Fn(&ScriptWorld, Words) -> Option<Reply> + 'static,
    ) -> Result<Function> {
        Query {
            world: self.world.clone(),
            slot: ScalarArgument::new(self.lua, hash)?,
            missing,
            takes_any_handle: false,
            arguments,
            read: Box::new(read),
        }
        .function(self.lua)
    }

    pub(super) fn entity(
        &self,
        name: &str,
        hash: u32,
        missing: Reply,
        read: impl Fn(&ScriptEntity) -> Reply + 'static,
    ) -> Result<()> {
        self.related(name, hash, missing, 1, move |_, entity, _| {
            Some(read(entity))
        })
    }

    pub(super) fn related(
        &self,
        name: &str,
        hash: u32,
        missing: Reply,
        arguments: usize,
        read: impl Fn(&ScriptWorld, &ScriptEntity, i32) -> Option<Reply> + 'static,
    ) -> Result<()> {
        let query = self.function(hash, missing, arguments, move |world, [handle, second]| {
            let entity = world.script_entity(handle)?;
            Some(read(world, &entity, second).unwrap_or(missing))
        })?;
        self.globals.raw_set(name, query)
    }

    pub(super) fn any_handle(
        &self,
        name: &str,
        hash: u32,
        missing: Reply,
        read: impl Fn(&ScriptWorld, i32) -> Option<Reply> + 'static,
    ) -> Result<()> {
        let query = Query {
            world: self.world.clone(),
            slot: ScalarArgument::new(self.lua, hash)?,
            missing,
            takes_any_handle: true,
            arguments: 1,
            read: Box::new(move |world, [handle, _]| read(world, handle)),
        };
        self.globals.raw_set(name, query.function(self.lua)?)
    }
}
