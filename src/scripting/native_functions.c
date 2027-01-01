#include "lua_tables.h"

#include <lauxlib.h>
#include <stddef.h>

enum marker {
    POINTER_INTEGER,
    POINTER_FLOAT,
    POINTER_VECTOR,
    RETURN_ANYWAY,
    AS_INTEGER,
    AS_LONG,
    AS_FLOAT,
    AS_STRING,
    AS_VECTOR,
    AS_OBJECT,
    MARKER_COUNT
};

struct pointer_field {
    enum marker type;
    lua_Integer value;
};

static char markers[MARKER_COUNT];
static THREAD_LOCAL struct pointer_field pointers[128];
static THREAD_LOCAL size_t next_pointer;

int fxserver_marker(const void *value) {
    const char *field = value;
    return field >= markers && field < markers + MARKER_COUNT ? (int)(field - markers) : -1;
}

static const struct pointer_field *pointer_field(const void *value) {
    const struct pointer_field *field = value;
    return field >= pointers && field < pointers + 128 ? field : NULL;
}

static int push_marker(lua_State *state, enum marker marker) {
    lua_pushlightuserdata(state, &markers[marker]);
    return 1;
}

static int push_pointer(lua_State *state, enum marker type, lua_Integer value) {
    struct pointer_field *field = &pointers[next_pointer];
    next_pointer = (next_pointer + 1) % 128;
    field->type = type;
    field->value = value;
    lua_pushlightuserdata(state, field);
    return 1;
}

static int is_empty_pointer(lua_State *state) {
    const int type = lua_type(state, 1);
    if (type == LUA_TUSERDATA) {
        if (luaL_getmetafield(state, 1, "__unm") != LUA_TNIL)
            luaL_argerror(state, 1, "number expected, got vector");
        return 1;
    }
    return type == LUA_TNIL || type == LUA_TLIGHTUSERDATA;
}

#define MARKER(name, marker) \
    static int name(lua_State *state) { return push_marker(state, marker); }

MARKER(pointer_integer, POINTER_INTEGER)
MARKER(pointer_float, POINTER_FLOAT)
MARKER(pointer_vector, POINTER_VECTOR)
MARKER(return_anyway, RETURN_ANYWAY)
MARKER(as_integer, AS_INTEGER)
MARKER(as_long, AS_LONG)
MARKER(as_float, AS_FLOAT)
MARKER(as_string, AS_STRING)
MARKER(as_vector, AS_VECTOR)
MARKER(as_object, AS_OBJECT)

static int initialized_integer(lua_State *state) {
    const lua_Integer value = is_empty_pointer(state) ? 0 : luaL_checkinteger(state, 1);
    return push_pointer(state, POINTER_INTEGER, (lua_Integer)(int)value);
}

static int initialized_float(lua_State *state) {
    if (!is_empty_pointer(state))
        luaL_checknumber(state, 1);
    return push_pointer(state, POINTER_FLOAT, 0);
}

int fxserver_noop(lua_State *state) {
    (void)state;
    return 0;
}

int fxserver_compact_table(lua_State *state) {
    luaL_checktype(state, 1, LUA_TTABLE);
    Table *table = hvalue(s2v(state->ci->func.p + 1));
    unsigned int used = 0;
    for (int index = 0; index < sizenode(table); index++)
        used += !isempty(gval(gnode(table, index)));
    luaH_resize(state, table, luaH_realasize(table), used);
    return 0;
}

int fxserver_finalize_tables(lua_State *state) {
    lua_settop(state, 0);
    luaL_checkstack(state, 8, NULL);
    lua_finalizabletables(state);
    const lua_Integer count = (lua_Integer)lua_rawlen(state, 1);
    for (lua_Integer index = 1; index <= count; index++) {
        lua_rawgeti(state, 1, index);
        if (luaL_getmetafield(state, 2, "__gc") != LUA_TNIL) {
            lua_insert(state, 2);
            if (lua_pcall(state, 1, 0, 0) != LUA_OK) {
                const char *message = lua_type(state, 2) == LUA_TTABLE
                    ? "error object is not a string"
                    : luaL_tolstring(state, 2, NULL);
                lua_warning(state, "error in __gc (", 1);
                lua_warning(state, message, 1);
                lua_warning(state, ")", 0);
            }
        }
        lua_settop(state, 1);
    }
    return 0;
}

static const luaL_Reg marker_functions[] = {
    {"PointerValueIntInitialized", initialized_integer},
    {"PointerValueFloatInitialized", initialized_float},
    {"PointerValueInt", pointer_integer},
    {"PointerValueFloat", pointer_float},
    {"PointerValueVector", pointer_vector},
    {"ReturnResultAnyway", return_anyway},
    {"ResultAsInteger", as_integer},
    {"ResultAsLong", as_long},
    {"ResultAsFloat", as_float},
    {"ResultAsString", as_string},
    {"ResultAsVector", as_vector},
    {"ResultAsObject", fxserver_noop},
    {"ResultAsObject2", as_object},
    {NULL, NULL}
};

int fxserver_set_markers(lua_State *state) {
    luaL_setfuncs(state, marker_functions, 0);
    return 0;
}

int fxserver_read_marker(lua_State *state) {
    const void *value = lua_touserdata(state, 1);
    const struct pointer_field *field = pointer_field(value);
    const int type = field ? (int)field->type : fxserver_marker(value);
    lua_pushinteger(state, type);
    if (type == POINTER_INTEGER)
        lua_pushinteger(state, field ? field->value : 0);
    else if (type == POINTER_FLOAT)
        lua_pushnumber(state, 0);
    else
        lua_pushnil(state);
    return 2;
}

static int finish_forward(lua_State *state, int status, lua_KContext context) {
    (void)status;
    (void)context;
    return lua_gettop(state);
}

int fxserver_forward(lua_State *state) {
    const int count = lua_gettop(state);
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_callk(state, count, LUA_MULTRET, 0, finish_forward);
    return lua_gettop(state);
}

static int finish_method(lua_State *state, int status, lua_KContext context) {
    (void)context;
    if (status == LUA_OK || status == LUA_YIELD)
        return lua_gettop(state);
    if (lua_type(state, -1) == LUA_TSTRING) {
        luaL_where(state, 1);
        lua_insert(state, -2);
        lua_concat(state, 2);
    }
    return lua_error(state);
}

int fxserver_forward_method(lua_State *state) {
    const int count = lua_gettop(state);
    if (count == 0)
        luaL_argerror(state, 1, "FILE* expected, got no value");
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    return finish_method(state, lua_pcallk(state, count, LUA_MULTRET, 0, 0, finish_method), 0);
}

int fxserver_defer(lua_State *state) {
    luaL_checktype(state, 1, LUA_TFUNCTION);
    lua_createtable(state, 0, 0);
    lua_createtable(state, 0, 1);
    lua_pushvalue(state, 1);
    lua_setfield(state, -2, "__close");
    lua_setmetatable(state, -2);
    return 1;
}

int fxserver_strconcat(lua_State *state) {
    lua_concat(state, lua_gettop(state));
    return 1;
}

static lua_CFunction counted[2];

int fxserver_count_upvalues(lua_State *state) {
    lua_getfield(state, 1, "random");
    lua_getfield(state, 1, "randomseed");
    counted[0] = lua_tocfunction(state, -2);
    counted[1] = lua_tocfunction(state, -1);
    return 0;
}

int fxserver_library_upvalues(lua_State *state, int index) {
    const lua_CFunction function = lua_tocfunction(state, index);
    return function && (function == counted[0] || function == counted[1]);
}

void fxserver_native_error(const char *text);

uint32_t fxserver_hash_string(const char *source) {
    const signed char *text = (const signed char *)source;
    uint32_t hash = 0;
    for (; *text; text++) {
        const signed char letter = *text >= 'A' && *text <= 'Z' ? *text + 32 : *text;
        hash += (uint32_t)letter;
        hash += hash << 10;
        hash ^= hash >> 6;
    }
    hash += hash << 3;
    hash ^= hash >> 11;
    return hash + (hash << 15);
}

static int is_vector(lua_State *state, int index) {
    if (lua_type(state, index) != LUA_TUSERDATA || luaL_getmetafield(state, index, "__unm") == LUA_TNIL)
        return 0;
    lua_pop(state, 1);
    return 1;
}

static void push_typed(lua_State *state, int index, char kind) {
    const int type = lua_type(state, index);
    switch (kind) {
    case 'i':
        if (type != LUA_TNUMBER)
            lua_pushinteger(state, lua_toboolean(state, index));
        else if (lua_isinteger(state, index))
            lua_pushinteger(state, (int32_t)lua_tointeger(state, index));
        else
            lua_pushinteger(state, (int32_t)(int64_t)lua_tonumber(state, index));
        return;
    case 'b':
        lua_pushboolean(state, lua_isinteger(state, index) ? lua_tointeger(state, index) != 0
                                                          : lua_toboolean(state, index));
        return;
    case 'f':
        lua_pushnumber(state, type == LUA_TNUMBER ? (float)lua_tonumber(state, index) : 0);
        return;
    case 'h':
        if (type == LUA_TSTRING)
            lua_pushinteger(state, (int32_t)fxserver_hash_string(lua_tostring(state, index)));
        else
            lua_pushinteger(state, lua_isinteger(state, index) ? (int32_t)lua_tointeger(state, index) : 0);
        return;
    case 's':
        if (type == LUA_TSTRING || (type == LUA_TNUMBER && lua_tonumber(state, index) != 0)) {
            lua_pushvalue(state, index);
            lua_tostring(state, -1);
        } else if (is_vector(state, index)) {
            luaL_tolstring(state, index, NULL);
        } else {
            lua_pushnil(state);
        }
        return;
    }
    if (type == LUA_TNONE)
        lua_pushnil(state);
    else
        lua_pushvalue(state, index);
}

static int finish_typed(lua_State *state, int status, lua_KContext count) {
    if (status == LUA_OK || status == LUA_YIELD)
        return lua_gettop(state) - (int)count;
    fxserver_native_error(luaL_tolstring(state, -1, NULL));
    lua_pushliteral(state, "Native invocation failed.");
    return lua_error(state);
}

int fxserver_typed_native(lua_State *state);

int fxserver_typed_hash_key(lua_State *state) {
    if (lua_gettop(state) != 1 || !lua_isplainstring(state, 1))
        return fxserver_typed_native(state);
    lua_pushinteger(state, (int32_t)fxserver_hash_string(lua_tostring(state, 1)));
    return 1;
}

int fxserver_typed_native(lua_State *state) {
    const int count = lua_gettop(state);
    const char *kinds = lua_tostring(state, lua_upvalueindex(2));
    int expected = 0;
    luaL_checkstack(state, 40, "native arguments");
    lua_pushvalue(state, lua_upvalueindex(1));
    for (; kinds[expected]; expected++) {
        if (expected < count)
            push_typed(state, expected + 1, kinds[expected]);
        else
            push_typed(state, lua_upvalueindex(3), kinds[expected]);
    }
    return finish_typed(state, lua_pcallk(state, expected, LUA_MULTRET, 0, count, finish_typed), count);
}
