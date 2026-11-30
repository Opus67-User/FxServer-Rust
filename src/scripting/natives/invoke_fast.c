#include <lua.h>
#include <stdint.h>

static int dispatch(lua_State *state) {
    const int count = lua_gettop(state);
    if (count >= 2 && count <= 4 && lua_isinteger(state, 1)) {
        const lua_Integer hash = lua_tointeger(state, 1);
        const int parameters = count - 2;
        const int scalar = parameters == 2 && (lua_isinteger(state, 3) || lua_isboolean(state, 3));
        int result = -1;
        if (lua_rawequal(state, count, lua_upvalueindex(3)))
            result = 0;
        else if (lua_rawequal(state, count, lua_upvalueindex(4)))
            result = 8;
        else if (lua_rawequal(state, count, lua_upvalueindex(5)))
            result = 16;

        if (result >= 0 && hash >= 0 && hash <= UINT32_MAX &&
            (parameters == 0 || lua_type(state, 2) == LUA_TSTRING) &&
            (parameters < 2 || scalar || lua_type(state, 3) == LUA_TSTRING)) {
            const lua_Integer key = hash * 32 + result + parameters + 4 * scalar;
            if (lua_rawgeti(state, lua_upvalueindex(2), key) == LUA_TFUNCTION) {
                if (parameters >= 1)
                    lua_pushvalue(state, 2);
                if (parameters == 2) {
                    if (scalar) {
                        uint32_t bits = lua_isboolean(state, 3)
                            ? (uint32_t)lua_toboolean(state, 3)
                            : (uint32_t)lua_tointeger(state, 3);
                        lua_pushinteger(state, bits < 0x80000000u
                            ? (lua_Integer)bits : (lua_Integer)bits - 0x100000000LL);
                    } else {
                        lua_pushvalue(state, 3);
                    }
                }
                lua_call(state, parameters, 1);
                if (result == 0 && lua_type(state, -1) == LUA_TBOOLEAN)
                    lua_pushinteger(state, 0);
                return 1;
            }
            lua_pop(state, 1);
        }
    }
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_call(state, count, 1);
    return 1;
}

int fxserver_new_native_dispatch(lua_State *state) {
    lua_settop(state, 5);
    lua_pushcclosure(state, dispatch, 5);
    return 1;
}
