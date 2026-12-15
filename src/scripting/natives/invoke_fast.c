#include <lua.h>
#include <stdint.h>
#include <string.h>

enum result_mode {
    INTEGER_RESULT = 0,
    FLOAT_RESULT = 8,
    STRING_RESULT = 16,
    IMPLICIT_RESULT = 24
};

static lua_Integer signed_word(uint32_t bits) {
    return bits < 0x80000000u ? (lua_Integer)bits : (lua_Integer)bits - 0x100000000LL;
}

static void push_implicit_result(lua_State *state) {
    uint32_t bits = 0;
    switch (lua_type(state, -1)) {
    case LUA_TNUMBER:
        if (lua_isinteger(state, -1)) {
            bits = (uint32_t)lua_tointeger(state, -1);
        } else {
            const float number = (float)lua_tonumber(state, -1);
            memcpy(&bits, &number, sizeof(bits));
        }
        break;
    case LUA_TSTRING:
        bits = 0x7fedcafeu;
        break;
    }
    if (bits)
        lua_pushinteger(state, signed_word(bits));
    else
        lua_pushboolean(state, 0);
}

static int dispatch(lua_State *state) {
    const int count = lua_gettop(state);
    if (count >= 1 && count <= 4 && lua_isinteger(state, 1)) {
        const lua_Integer hash = lua_tointeger(state, 1);
        int result = IMPLICIT_RESULT;
        if (lua_type(state, count) == LUA_TUSERDATA) {
            if (lua_rawequal(state, count, lua_upvalueindex(3)))
                result = INTEGER_RESULT;
            else if (lua_rawequal(state, count, lua_upvalueindex(4)))
                result = FLOAT_RESULT;
            else if (lua_rawequal(state, count, lua_upvalueindex(5)))
                result = STRING_RESULT;
            else
                result = -1;
        }
        const int parameters = count - (result == IMPLICIT_RESULT ? 1 : 2);
        const int last_type = parameters == 2 ? lua_type(state, 3) : LUA_TNONE;
        const int scalar = last_type == LUA_TBOOLEAN || (last_type == LUA_TNUMBER && lua_isinteger(state, 3));

        if (result >= 0 && parameters <= 2 && hash >= 0 && hash <= UINT32_MAX &&
            (parameters == 0 || lua_type(state, 2) == LUA_TSTRING) &&
            (parameters < 2 || scalar || last_type == LUA_TSTRING)) {
            const lua_Integer key = hash * 32 + result + parameters + 4 * scalar;
            if (lua_rawgeti(state, lua_upvalueindex(2), key) == LUA_TFUNCTION) {
                if (parameters >= 1)
                    lua_pushvalue(state, 2);
                if (parameters == 2) {
                    if (scalar) {
                        uint32_t bits = last_type == LUA_TBOOLEAN
                            ? (uint32_t)lua_toboolean(state, 3)
                            : (uint32_t)lua_tointeger(state, 3);
                        lua_pushinteger(state, signed_word(bits));
                    } else {
                        lua_pushvalue(state, 3);
                    }
                }
                lua_call(state, parameters, 1);
                if (result == IMPLICIT_RESULT)
                    push_implicit_result(state);
                else if (result == INTEGER_RESULT && lua_type(state, -1) == LUA_TBOOLEAN)
                    lua_pushinteger(state, 0);
                return 1;
            }
            lua_pop(state, 1);
        }
    }
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_call(state, count, LUA_MULTRET);
    return lua_gettop(state);
}

int fxserver_new_native_dispatch(lua_State *state) {
    lua_settop(state, 5);
    lua_pushcclosure(state, dispatch, 5);
    return 1;
}
