#include <lauxlib.h>
#include <lua.h>
#include <string.h>

void fxserver_submit_start(int present, lua_Integer boundary);
void fxserver_submit_end(lua_Integer boundary);

static void convert_error(lua_State *state, int converter) {
    if (lua_type(state, -1) != LUA_TUSERDATA)
        return;
    lua_pushvalue(state, lua_upvalueindex(converter));
    lua_insert(state, -2);
    lua_call(state, 1, 1);
}

static int finish_protected(lua_State *state, int status, lua_KContext extra) {
    if (status != LUA_OK && status != LUA_YIELD) {
        lua_pushboolean(state, 0);
        lua_pushvalue(state, -2);
        convert_error(state, 1);
        return 2;
    }
    return lua_gettop(state) - (int)extra;
}

int fxserver_pcall(lua_State *state) {
    luaL_checkany(state, 1);
    lua_pushboolean(state, 1);
    lua_insert(state, 1);
    const int status =
        lua_pcallk(state, lua_gettop(state) - 2, LUA_MULTRET, 0, 0, finish_protected);
    return finish_protected(state, status, 0);
}

int fxserver_error_handler(lua_State *state) {
    lua_settop(state, 1);
    convert_error(state, 2);
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_call(state, 1, 1);
    return 1;
}

int fxserver_xpcall(lua_State *state) {
    const int count = lua_gettop(state);
    luaL_checktype(state, 2, LUA_TFUNCTION);
    lua_pushvalue(state, 2);
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_pushcclosure(state, fxserver_error_handler, 2);
    lua_replace(state, 2);
    lua_pushboolean(state, 1);
    lua_pushvalue(state, 1);
    lua_rotate(state, 3, 2);
    const int status = lua_pcallk(state, count - 2, LUA_MULTRET, 2, 2, finish_protected);
    return finish_protected(state, status, 2);
}

int fxserver_resume(lua_State *state) {
    luaL_checktype(state, 1, LUA_TTHREAD);
    const int count = lua_tocfunction(state, lua_upvalueindex(2))(state);
    if (!lua_toboolean(state, -count))
        convert_error(state, 1);
    return count;
}

static void set_count(lua_State *state, int table, lua_Integer count) {
    lua_pushinteger(state, count);
    lua_rawseti(state, table, 0);
}

static int run_thread(lua_State *state, int index, lua_Integer boundary) {
    const int running = lua_upvalueindex(1);
    lua_State *thread = lua_tothread(state, index);
    lua_rawgeti(state, running, 0);
    const lua_Integer count = lua_tointeger(state, -1) + 1;
    lua_pop(state, 1);
    lua_pushvalue(state, index);
    lua_rawseti(state, running, count);
    set_count(state, running, count);
    fxserver_submit_start(1, boundary);

    int results = 0;
    int yielded = 0;
    const int status = lua_resume(thread, state, 0, &results);
    if (status == LUA_OK) {
        lua_pop(thread, results);
    } else {
        lua_pushvalue(state, lua_upvalueindex(2));
        lua_pushvalue(state, index);
        lua_pushinteger(state, boundary);
        lua_pushinteger(state, status);
        lua_pushinteger(state, results);
        if (status == LUA_YIELD && results == 0) {
            lua_pushnil(state);
        } else {
            lua_checkstack(thread, 1);
            lua_pushvalue(thread, -1);
            lua_xmove(thread, state, 1);
            if (status == LUA_YIELD)
                lua_pop(thread, results);
        }
        lua_call(state, 5, 1);
        yielded = lua_toboolean(state, -1);
        lua_pop(state, 1);
    }

    fxserver_submit_start(0, 0);
    lua_pushnil(state);
    lua_rawseti(state, running, count);
    set_count(state, running, count - 1);
    lua_pushboolean(state, yielded);
    return 1;
}

int fxserver_run_thread(lua_State *state) {
    return run_thread(state, 1, lua_tointeger(state, 2));
}

int fxserver_create_thread_now(lua_State *state) {
    lua_settop(state, 1);
    if (lua_rawgeti(state, lua_upvalueindex(3), 1) != LUA_TFUNCTION)
        return luaL_error(state, "the script scheduler is not loaded");
    lua_pushvalue(state, 1);
    lua_call(state, 1, 2);
    lua_State *thread = lua_newthread(state);
    lua_pushvalue(state, 3);
    lua_xmove(state, thread, 1);
    return run_thread(state, 4, lua_tointeger(state, 2));
}

int fxserver_submit(lua_State *state) {
    const lua_Integer boundary = lua_tointeger(state, 1);
    if (lua_toboolean(state, lua_upvalueindex(1)))
        fxserver_submit_start(1, boundary);
    else
        fxserver_submit_end(boundary);
    return 0;
}

static void set_integer(lua_State *state, const char *name, int value) {
    lua_pushinteger(state, value);
    lua_setfield(state, -2, name);
}

static void set_string(lua_State *state, const char *name, const char *value) {
    lua_pushstring(state, value);
    lua_setfield(state, -2, name);
}

static void set_boolean(lua_State *state, const char *name, int value) {
    lua_pushboolean(state, value);
    lua_setfield(state, -2, name);
}

int fxserver_getinfo(lua_State *state) {
    if (lua_type(state, 1) == LUA_TFUNCTION && lua_isnoneornil(state, 2)) {
        lua_Debug info;
        lua_pushvalue(state, 1);
        lua_getinfo(state, ">Su", &info);
        const int native = *info.what == 'C';
        if (*info.source != '=' || native) {
            lua_createtable(state, 0, 12);
            set_string(state, "source", info.source);
            set_string(state, "short_src", info.short_src);
            set_string(state, "what", info.what);
            set_integer(state, "linedefined", info.linedefined);
            set_integer(state, "lastlinedefined", info.lastlinedefined);
            set_integer(state, "currentline", -1);
            set_integer(state, "nups", native ? 0 : info.nups);
            set_integer(state, "nparams", info.nparams);
            set_boolean(state, "isvararg", info.isvararg);
            set_boolean(state, "istailcall", 0);
            set_string(state, "namewhat", "");
            lua_pushvalue(state, 1);
            lua_setfield(state, -2, "func");
            return 1;
        }
    }
    const int count = lua_gettop(state);
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_call(state, count, LUA_MULTRET);
    return lua_gettop(state);
}

int fxserver_reattach(lua_State *state) {
    lua_settop(state, 0);
    for (int index = 1; index <= 3; index++)
        lua_pushvalue(state, lua_upvalueindex(index));
    lua_call(state, 2, 0);
    return 0;
}

int fxserver_wait(lua_State *state) {
    lua_settop(state, 1);
    return lua_yield(state, 1);
}

static void check_arguments(lua_State *state) {
    int index = 1;
    for (const char *kind = lua_tostring(state, lua_upvalueindex(2)); *kind; kind++, index++) {
        const int type = lua_type(state, index);
        switch (*kind) {
        case 'a': luaL_checkany(state, index); break;
        case 't': luaL_checktype(state, index, LUA_TTABLE); break;
        case 'v':
            if (type != LUA_TUSERDATA)
                luaL_checktype(state, index, LUA_TTABLE);
            break;
        case 'l':
            luaL_argexpected(state,
                type == LUA_TTABLE || type == LUA_TSTRING || type == LUA_TUSERDATA,
                index, "table or string or vector");
            break;
        case 's': luaL_checklstring(state, index, NULL); break;
        case 'p':
            if (type == LUA_TNONE)
                luaL_checklstring(state, index, NULL);
            break;
        case 'i': luaL_checkinteger(state, index); break;
        case 'f': luaL_checktype(state, index, LUA_TFUNCTION); break;
        case 'c':
            if (!lua_isstring(state, index))
                luaL_checktype(state, index, LUA_TFUNCTION);
            break;
        case 'h': luaL_argexpected(state, type != LUA_TNONE, index, "FILE*"); break;
        case 'k': luaL_argcheck(state, type == LUA_TSTRING, index, "Lua type"); break;
        }
    }
}

static int finish_call(lua_State *state, int status, lua_KContext context) {
    (void)status;
    (void)context;
    return lua_gettop(state);
}

static int is_plain(lua_State *state) {
    if (lua_type(state, 1) == LUA_TUSERDATA)
        return 0;
    if (!lua_getmetatable(state, 1))
        return 1;
    lua_pop(state, 1);
    return 0;
}

enum { FAST_TYPE = 1, FAST_RAWGET, FAST_NEXT, FAST_PAIRS, FAST_IPAIRS };

static int has_field(lua_State *state, const char *name) {
    if (luaL_getmetafield(state, 1, name) == LUA_TNIL)
        return 0;
    lua_pop(state, 1);
    return 1;
}

static int fast_result(lua_State *state) {
    const int type = lua_type(state, 1);
    const lua_Integer function = lua_tointeger(state, lua_upvalueindex(5));
    if (function == FAST_TYPE) {
        if (type == LUA_TNONE || type == LUA_TUSERDATA)
            return -1;
        lua_pushstring(state, lua_typename(state, type));
        return 1;
    }
    if (type != LUA_TTABLE)
        return -1;
    switch (function) {
    case FAST_RAWGET:
        if (lua_gettop(state) < 2)
            return -1;
        lua_settop(state, 2);
        lua_rawget(state, 1);
        return 1;
    case FAST_NEXT:
        lua_settop(state, 2);
        if (lua_next(state, 1))
            return 2;
        lua_pushnil(state);
        return 1;
    case FAST_PAIRS:
        if (has_field(state, "__pairs"))
            return -1;
        lua_pushvalue(state, lua_upvalueindex(4));
        lua_pushvalue(state, 1);
        lua_pushnil(state);
        return 3;
    case FAST_IPAIRS:
        if (has_field(state, "__ipairs"))
            return -1;
        return lua_tocfunction(state, lua_upvalueindex(3))(state);
    }
    return -1;
}

int fxserver_checked(lua_State *state) {
    const int fast = fast_result(state);
    if (fast >= 0)
        return fast;
    check_arguments(state);
    lua_CFunction direct = lua_tocfunction(state, lua_upvalueindex(3));
    if (direct && is_plain(state)) {
        const int count = direct(state);
        if (lua_toboolean(state, lua_upvalueindex(4))) {
            lua_pushvalue(state, lua_upvalueindex(4));
            lua_replace(state, -count - 1);
        }
        return count;
    }
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_callk(state, lua_gettop(state) - 1, LUA_MULTRET, 0, finish_call);
    return finish_call(state, LUA_OK, 0);
}

static int finish_boolean(lua_State *state, int status, lua_KContext context) {
    (void)status;
    (void)context;
    if (lua_gettop(state) > 0 && lua_type(state, 1) == LUA_TNUMBER) {
        lua_pushboolean(state, lua_tonumber(state, 1) != 0);
        lua_replace(state, 1);
    }
    return lua_gettop(state);
}

int fxserver_oal_boolean(lua_State *state) {
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_callk(state, lua_gettop(state) - 1, LUA_MULTRET, 0, finish_boolean);
    return finish_boolean(state, LUA_OK, 0);
}

static int finish_void(lua_State *state, int status, lua_KContext context) {
    (void)state;
    (void)status;
    (void)context;
    return 0;
}

int fxserver_oal_void(lua_State *state) {
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_callk(state, lua_gettop(state) - 1, 0, 0, finish_void);
    return 0;
}

static int finish_checked(lua_State *state, int status, lua_KContext context) {
    (void)context;
    if (status != LUA_OK && status != LUA_YIELD) {
        const char *text = luaL_tolstring(state, -1, NULL);
        if (strstr(text, "native 0") && strstr(text, " was null."))
            lua_pushliteral(state, "Native invocation failed.");
        else
            lua_pop(state, 1);
        return lua_error(state);
    }
    return lua_gettop(state);
}

int fxserver_oal_checked(lua_State *state) {
    const char *kinds = lua_tostring(state, lua_upvalueindex(2));
    const int count = lua_gettop(state);
    for (int index = 1; index <= count && kinds[index - 1]; index++) {
        const int type = lua_type(state, index);
        int plain = type == LUA_TBOOLEAN;
        if (type == LUA_TTABLE) {
            plain = !lua_getmetatable(state, index);
            if (!plain)
                lua_pop(state, 1);
        }
        if (kinds[index - 1] == 's' && plain) {
            lua_pushliteral(state, "Native invocation failed.");
            return lua_error(state);
        }
    }
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    const int status = lua_pcallk(state, count, LUA_MULTRET, 0, 0, finish_checked);
    return finish_checked(state, status, 0);
}
