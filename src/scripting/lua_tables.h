#ifndef FXSERVER_LUA_TABLES_H
#define FXSERVER_LUA_TABLES_H

#define LUA_CORE
#include <lua.h>

#include <lgc.h>
#include <lobject.h>
#include <lstate.h>
#include <lstring.h>
#include <ltable.h>
#include <stdint.h>

#ifdef _MSC_VER
#define THREAD_LOCAL __declspec(thread)
#else
#define THREAD_LOCAL _Thread_local
#endif

static inline const TValue *upvalue(lua_State *state, int index) {
    return &clCvalue(s2v(state->ci->func.p))->upvalue[index - 1];
}

static inline const TValue *array_value(Table *table, lua_Integer index) {
    return (lua_Unsigned)index - 1u < table->alimit ? &table->array[index - 1] : luaH_getint(table, index);
}

static inline void push_value(lua_State *state, const TValue *value) {
    setobj2s(state, state->top.p, value);
    state->top.p++;
}

#endif
