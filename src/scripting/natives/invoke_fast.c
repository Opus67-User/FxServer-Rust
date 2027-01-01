#include "../lua_tables.h"

#include <lauxlib.h>
#include <string.h>

int fxserver_marker(const void *value);
uint32_t fxserver_hash_string(const char *source);

#define GET_HASH_KEY 0x98eff6f1LL

enum { AS_INTEGER = 4 };

enum result_mode {
    INTEGER_RESULT = 0,
    FLOAT_RESULT = 8,
    STRING_RESULT = 16,
    IMPLICIT_RESULT = 24,
    OBJECT_RESULT = 32,
    VECTOR_RESULT = 40,
    LONG_RESULT = 48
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

enum { MAX_ARGUMENTS = 16 };

static uint32_t float_bits(lua_Number value) {
    const float number = (float)value;
    uint32_t bits;
    memcpy(&bits, &number, sizeof(bits));
    return bits;
}

static int push_word(lua_State *state, int index, int type, uint32_t *word) {
    switch (type) {
    case LUA_TNIL:
    case LUA_TNONE:
        *word = 0;
        return 1;
    case LUA_TBOOLEAN:
        *word = (uint32_t)lua_toboolean(state, index);
        return 1;
    case LUA_TSTRING:
        *word = 0x7fedcafeu;
        return 1;
    case LUA_TNUMBER:
        *word = lua_isinteger(state, index)
            ? (uint32_t)lua_tointeger(state, index)
            : float_bits(lua_tonumber(state, index));
        return 1;
    }
    return 0;
}

static int push_argument(lua_State *state, int index, int type, char expected) {
    uint32_t word;
    switch (expected) {
    case 's':
        if (type == LUA_TSTRING) {
            lua_pushvalue(state, index);
            return 1;
        }
        if (!push_word(state, index, type, &word) || type == LUA_TBOOLEAN && word)
            return 0;
        if (type == LUA_TNUMBER &&
            (lua_isinteger(state, index) ? lua_tointeger(state, index) != 0 : word != 0))
            return 0;
        lua_pushnil(state);
        return 1;
    case 'i':
        if (!push_word(state, index, type, &word))
            return 0;
        lua_pushinteger(state, (lua_Integer)word);
        return 1;
    case 'f': {
        float number;
        if (!push_word(state, index, type, &word))
            return 0;
        memcpy(&number, &word, sizeof(number));
        lua_pushnumber(state, (lua_Number)number);
        return 1;
    }
    case 'n':
        if (type > LUA_TSTRING || type == LUA_TLIGHTUSERDATA)
            return 0;
        if (type == LUA_TNONE)
            lua_pushnil(state);
        else
            lua_pushvalue(state, index);
        return 1;
    }
    return 0;
}

static int push_result(lua_State *state, const char *declared, int requested) {
    const int type = lua_type(state, -1);
    uint64_t word = 0;
    if (strcmp(declared, "string") == 0 || strcmp(declared, "object") == 0 || type == LUA_TSTRING) {
        word = type == LUA_TNIL ? 0 : 0xdeadbeef7fedcafeu;
    } else if (type == LUA_TNUMBER) {
        if (strcmp(declared, "float") == 0)
            word = float_bits(lua_tonumber(state, -1));
        else if (lua_isinteger(state, -1))
            word = (uint64_t)lua_tointeger(state, -1);
        else
            return 0;
        if (strcmp(declared, "void") == 0 && word)
            word = 0xdeadbeef7fedcafeu;
    } else if (type != LUA_TNIL && !(type == LUA_TBOOLEAN && !lua_toboolean(state, -1))) {
        return 0;
    }
    const uint32_t low = (uint32_t)word;
    if (requested == LONG_RESULT) {
        const int narrow = strcmp(declared, "int32") == 0 || strcmp(declared, "float_bits") == 0 ||
            strcmp(declared, "any") == 0;
        lua_pushinteger(state, narrow ? (lua_Integer)low : (lua_Integer)word);
        return 1;
    }
    if (requested == FLOAT_RESULT) {
        float number;
        memcpy(&number, &low, sizeof(number));
        lua_pushnumber(state, (lua_Number)number);
    } else if (low == 0 && requested == IMPLICIT_RESULT) {
        lua_pushboolean(state, 0);
    } else {
        lua_pushinteger(state, signed_word(low));
    }
    return 1;
}

static int returns_unchanged(const char *declared, int requested) {
    return requested == STRING_RESULT ? strcmp(declared, "string") == 0
        : requested == OBJECT_RESULT  ? strcmp(declared, "object") == 0
        : requested == VECTOR_RESULT  ? strcmp(declared, "vector") == 0
                                      : 0;
}

static int is_scalar(const TValue *value) {
    return ttype(value) <= LUA_TSTRING && ttype(value) != LUA_TLIGHTUSERDATA;
}

static int dispatch_scalars(lua_State *state, lua_Integer hash, int count, int parameters, int requested) {
    if (count > MAX_ARGUMENTS)
        return 0;
    const TValue *slot = luaH_getint(hvalue(upvalue(state, 3)), hash);
    if (!ttisinteger(slot))
        return 0;
    Table *entries = hvalue(upvalue(state, 4));
    const lua_Integer signature = ivalue(slot) >> 32;
    const TString *types = tsvalue(array_value(entries, signature));
    const char *declared = getstr(tsvalue(array_value(entries, signature + 1)));
    const int unchanged = returns_unchanged(declared, requested);
    const int expected = (int)tsslen(types);
    if (expected > MAX_ARGUMENTS ||
        !(unchanged || ((requested <= IMPLICIT_RESULT || requested == LONG_RESULT) && requested != STRING_RESULT &&
            strcmp(declared, "vector") != 0)))
        return 0;
    for (int index = 2; index <= parameters + 1; index++) {
        if (!is_scalar(s2v(state->ci->func.p + index)))
            return 0;
    }
    push_value(state, array_value(entries, ivalue(slot) & 0xffffffff));
    for (int index = 0; index < expected; index++) {
        const int type = index < parameters ? lua_type(state, index + 2) : LUA_TNONE;
        if (!push_argument(state, index + 2, type, getstr(types)[index])) {
            lua_settop(state, count);
            return 0;
        }
    }
    lua_call(state, expected, 1);
    if (unchanged)
        return 1;
    if (!push_result(state, declared, requested))
        return luaL_error(state, "unexpected native result");
    return 1;
}

static int is_hash_key_call(lua_State *state) {
    const TValue *arguments = s2v(state->ci->func.p + 1);
    return ttisinteger(&arguments[0]) && ivalue(&arguments[0]) == GET_HASH_KEY && ttisstring(&arguments[1]) &&
           ttislightuserdata(&arguments[2]) && fxserver_marker(pvalue(&arguments[2])) == AS_INTEGER;
}

static int dispatch(lua_State *state) {
    const int count = lua_gettop(state);
    if (count == 3 && is_hash_key_call(state)) {
        const TString *name = tsvalue(s2v(state->ci->func.p + 2));
        lua_pushinteger(state, (int32_t)fxserver_hash_string(getstr(name)));
        return 1;
    }
    if (count >= 1 && lua_isinteger(state, 1)) {
        const lua_Integer hash = lua_tointeger(state, 1);
        int result = IMPLICIT_RESULT;
        int marker = 0;
        if (lua_type(state, count) == LUA_TLIGHTUSERDATA) {
            static const signed char modes[] = {
                -1, -1, -1, IMPLICIT_RESULT, INTEGER_RESULT, LONG_RESULT,
                FLOAT_RESULT, STRING_RESULT, VECTOR_RESULT, OBJECT_RESULT
            };
            const int type = fxserver_marker(lua_touserdata(state, count));
            marker = 1;
            result = type < 0 ? -1 : modes[type];
        }
        const int parameters = count - 1 - marker;
        const int last_type = parameters == 2 ? lua_type(state, 3) : LUA_TNONE;
        const int scalar = last_type == LUA_TBOOLEAN || (last_type == LUA_TNUMBER && lua_isinteger(state, 3));

        if (result >= 0 && result <= IMPLICIT_RESULT && parameters <= 2 && hash >= 0 && hash <= UINT32_MAX &&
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
        if (result >= 0 && dispatch_scalars(state, hash, count, parameters, result))
            return 1;
    }
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_call(state, count, LUA_MULTRET);
    return lua_gettop(state);
}

int fxserver_new_native_dispatch(lua_State *state) {
    lua_settop(state, 4);
    lua_pushcclosure(state, dispatch, 4);
    return 1;
}
