#ifndef _WIN32
#define _GNU_SOURCE
#endif
#include <stddef.h>
#include <stdlib.h>

#ifdef _WIN32
#include <windows.h>
#define EXPORT __declspec(dllexport)
#define CALL __cdecl
#else
#include <dlfcn.h>
#define EXPORT __attribute__((visibility("default")))
#define CALL
#endif

typedef struct napi_env__ *napi_env;
typedef struct napi_value__ *napi_value;
typedef struct napi_ref__ *napi_ref;
typedef struct napi_callback_info__ *napi_callback_info;
typedef napi_value(CALL *napi_callback)(napi_env, napi_callback_info);

static struct {
    int(CALL *create_function)(napi_env, const char *, size_t, napi_callback, void *, napi_value *);
    int(CALL *get_callback)(napi_env, napi_callback_info, size_t *, napi_value *, napi_value *, void **);
    int(CALL *call_function)(napi_env, napi_value, napi_value, size_t, const napi_value *, napi_value *);
    int(CALL *create_reference)(napi_env, napi_value, unsigned, napi_ref *);
    int(CALL *get_reference)(napi_env, napi_ref, napi_value *);
    int(CALL *get_string)(napi_env, napi_value, char *, size_t, size_t *);
    int(CALL *delete_reference)(napi_env, napi_ref);
    int(CALL *add_finalizer)(napi_env, napi_value, void *, void(CALL *)(napi_env, void *, void *), void *, napi_ref *);
    int(CALL *throw_error)(napi_env, const char *, const char *);
} node;

static void *find(const char *name) {
#ifdef _WIN32
    return (void *)GetProcAddress(GetModuleHandleW(NULL), name);
#else
    return dlsym(RTLD_DEFAULT, name);
#endif
}

static int connect_node(void) {
    return (node.create_function = find("napi_create_function")) &&
        (node.get_callback = find("napi_get_cb_info")) &&
        (node.call_function = find("napi_call_function")) &&
        (node.create_reference = find("napi_create_reference")) &&
        (node.get_reference = find("napi_get_reference_value")) &&
        (node.get_string = find("napi_get_value_string_utf8")) &&
        (node.delete_reference = find("napi_delete_reference")) &&
        (node.add_finalizer = find("napi_add_finalizer")) &&
        (node.throw_error = find("napi_throw_error"));
}

enum { INLINE_ARGUMENTS = 16 };

static napi_value CALL forward(napi_env env, napi_callback_info info) {
    napi_value fixed[INLINE_ARGUMENTS];
    napi_value *arguments = fixed;
    napi_value self = NULL, target = NULL, result = NULL;
    void *reference = NULL;
    size_t count = INLINE_ARGUMENTS;
    if (node.get_callback(env, info, &count, fixed, &self, &reference))
        return NULL;
    if (count > INLINE_ARGUMENTS) {
        arguments = malloc(count * sizeof(*arguments));
        if (!arguments || node.get_callback(env, info, &count, arguments, NULL, NULL)) {
            free(arguments);
            return NULL;
        }
    }
    if (!node.get_reference(env, reference, &target))
        node.call_function(env, self, target, count, arguments, &result);
    if (arguments != fixed)
        free(arguments);
    return result;
}

static void CALL release(napi_env env, void *reference, void *hint) {
    (void)hint;
    node.delete_reference(env, reference);
}

static napi_value CALL make_function(napi_env env, napi_callback_info info) {
    napi_value arguments[2], result = NULL;
    napi_ref target;
    char name[128];
    size_t count = 2, length = 0;
    if (node.get_callback(env, info, &count, arguments, NULL, NULL) || count < 2 ||
        node.get_string(env, arguments[0], name, sizeof(name), &length) ||
        node.create_reference(env, arguments[1], 1, &target) ||
        node.create_function(env, name, length, forward, target, &result) ||
        node.add_finalizer(env, result, target, release, NULL, NULL))
        node.throw_error(env, NULL, "expected a name and a function");
    return result;
}

EXPORT napi_value CALL napi_register_module_v1(napi_env env, napi_value exports) {
    napi_value result = NULL;
    if (!connect_node() || node.create_function(env, "", 0, make_function, NULL, &result))
        return exports;
    return result;
}

EXPORT int CALL node_api_module_get_api_version_v1(void) {
    return 8;
}
