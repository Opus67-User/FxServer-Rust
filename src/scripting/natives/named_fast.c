#include <lua.h>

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

static int string_getter(lua_State *state) {
    if (lua_type(state, 1) == LUA_TSTRING && !has_string_conversion(state))
        return call_with_first_argument(state, lua_upvalueindex(2));
    return call_with_first_argument(state, lua_upvalueindex(1));
}

int fxserver_new_cached_hash(lua_State *state) {
    lua_settop(state, 2);
    lua_pushliteral(state, "__tostring");
    lua_pushcclosure(state, cached_hash, 3);
    return 1;
}

int fxserver_new_string_getter(lua_State *state) {
    lua_settop(state, 2);
    lua_pushliteral(state, "__tostring");
    lua_pushcclosure(state, string_getter, 3);
    return 1;
}
