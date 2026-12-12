#include <lua.h>
#include <stdint.h>

static int has_string_conversion(lua_State *state) {
    if (!lua_getmetatable(state, 1))
        return 0;
    lua_pushvalue(state, lua_upvalueindex(3));
    const int has_conversion = lua_rawget(state, -2) != LUA_TNIL;
    lua_pop(state, 2);
    return has_conversion;
}

static int call_with_first_argument(lua_State *state, int function) {
    lua_settop(state, 1);
    lua_pushvalue(state, function);
    lua_pushvalue(state, 1);
    lua_call(state, 1, 1);
    return 1;
}

static int cached_hash(lua_State *state) {
    if (lua_type(state, 1) == LUA_TSTRING) {
        lua_rawgeti(state, lua_upvalueindex(2), 1);
        lua_pushvalue(state, 1);
        if (lua_rawget(state, -2) != LUA_TNIL && !has_string_conversion(state))
            return 1;
    }
    return call_with_first_argument(state, lua_upvalueindex(1));
}

static int single_string_getter(lua_State *state) {
    if (lua_type(state, 1) == LUA_TSTRING && !has_string_conversion(state))
        return call_with_first_argument(state, lua_upvalueindex(2));
    return call_with_first_argument(state, lua_upvalueindex(1));
}

static int finish_getter(lua_State *state, int status, lua_KContext context) {
    (void)state;
    (void)status;
    (void)context;
    return 1;
}

static int string_getter(lua_State *state) {
    const int count = (int)lua_tointeger(state, lua_upvalueindex(4));
    lua_settop(state, count);
    int direct = lua_type(state, 1) == LUA_TSTRING &&
        lua_type(state, 2) == LUA_TSTRING &&
        !has_string_conversion(state);
    if (direct && count == 3) {
        direct = lua_isinteger(state, 3) &&
            lua_tointeger(state, 3) >= INT32_MIN && lua_tointeger(state, 3) <= INT32_MAX;
    }
    lua_pushvalue(state, lua_upvalueindex(direct ? 2 : 1));
    lua_insert(state, 1);
    lua_callk(state, count, 1, 0, finish_getter);
    return 1;
}

static int resource_state(lua_State *state) {
    if (lua_type(state, 1) == LUA_TSTRING &&
        lua_rawequal(state, 1, lua_upvalueindex(2)) && !has_string_conversion(state)) {
        lua_rawgeti(state, lua_upvalueindex(4), 1);
        return 1;
    }
    lua_settop(state, 1);
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_callk(state, 1, 1, 0, finish_getter);
    return 1;
}

int fxserver_new_resource_state(lua_State *state) {
    lua_settop(state, 3);
    lua_pushliteral(state, "__tostring");
    lua_insert(state, 3);
    lua_pushcclosure(state, resource_state, 4);
    return 1;
}

static int numeric_getter(lua_State *state) {
    lua_settop(state, 2);
    if (lua_type(state, 1) == LUA_TSTRING && !has_string_conversion(state)) {
        lua_Integer value;
        if (lua_isinteger(state, 2)) {
            value = lua_tointeger(state, 2);
            if (value < INT32_MIN || value > INT32_MAX)
                goto fallback;
        } else if (lua_isboolean(state, 2) || lua_isnil(state, 2)) {
            value = lua_toboolean(state, 2);
        } else {
            goto fallback;
        }
        lua_pushvalue(state, lua_upvalueindex(2));
        lua_pushvalue(state, 1);
        lua_pushinteger(state, value);
        lua_call(state, 2, 1);
        return 1;
    }
fallback:
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_callk(state, 2, 1, 0, finish_getter);
    return 1;
}

int fxserver_new_numeric_getter(lua_State *state) {
    lua_settop(state, 2);
    lua_pushliteral(state, "__tostring");
    lua_pushcclosure(state, numeric_getter, 3);
    return 1;
}

int fxserver_new_cached_hash(lua_State *state) {
    lua_settop(state, 2);
    lua_pushliteral(state, "__tostring");
    lua_pushcclosure(state, cached_hash, 3);
    return 1;
}

int fxserver_new_string_getter(lua_State *state) {
    const lua_Integer count = lua_tointeger(state, 3);
    lua_settop(state, 2);
    lua_pushliteral(state, "__tostring");
    if (count == 2 || count == 3) {
        lua_pushinteger(state, count);
        lua_pushcclosure(state, string_getter, 4);
    } else {
        lua_pushcclosure(state, single_string_getter, 3);
    }
    return 1;
}
