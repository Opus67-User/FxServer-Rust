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

#endif
