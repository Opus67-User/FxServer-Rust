#include <lauxlib.h>
#include <lua.h>
#include <string.h>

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
    lua_State *thread = lua_tothread(state, 1);
    lua_pushvalue(state, 1);
    const int detached = lua_rawget(state, lua_upvalueindex(3)) != LUA_TNIL;
    lua_pop(state, 1);
    const int status = lua_status(thread);
    lua_Debug frame;
    const int dead = status > LUA_YIELD ||
        (status == LUA_OK && lua_gettop(thread) == 0 && !lua_getstack(thread, 0, &frame));
    if (detached && dead) {
        lua_pushvalue(state, lua_upvalueindex(4));
        lua_insert(state, -count - 1);
        lua_pushvalue(state, 1);
        lua_insert(state, -count - 1);
        const int base = lua_gettop(state) - count - 2;
        lua_call(state, count + 1, LUA_MULTRET);
        return lua_gettop(state) - base;
    }
    if (!lua_toboolean(state, -count))
        convert_error(state, 1);
    return count;
}

int fxserver_wait(lua_State *state) {
    lua_settop(state, 1);
    return lua_yield(state, 1);
}

int fxserver_noop(lua_State *state) {
    (void)state;
    return 0;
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

int fxserver_checked(lua_State *state) {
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
