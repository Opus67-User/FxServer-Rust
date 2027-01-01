#ifndef _WIN32
#define _GNU_SOURCE
#endif
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <windows.h>
#define EXPORT __declspec(dllexport)
#define CALL __cdecl
#else
#include <dlfcn.h>
#include <malloc.h>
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
    int(CALL *set_property)(napi_env, napi_value, const char *, napi_value);
    int(CALL *create_string)(napi_env, const char *, size_t, napi_value *);
    int(CALL *get_integer)(napi_env, napi_value, int64_t *);
    int(CALL *create_integer)(napi_env, int32_t, napi_value *);
    int(CALL *add_cleanup)(napi_env, void(CALL *)(void *), void *);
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
        (node.throw_error = find("napi_throw_error")) &&
        (node.set_property = find("napi_set_named_property")) &&
        (node.create_string = find("napi_create_string_utf8")) &&
        (node.get_integer = find("napi_get_value_int64")) &&
        (node.create_integer = find("napi_create_int32")) &&
        (node.add_cleanup = find("napi_add_env_cleanup_hook"));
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

#ifdef _WIN32
enum { CAPACITY = 64 * 1024, CHECKS = 32, SPIN_MICROSECONDS = 50, LISTENING = 2, KEPT_BUFFER = 1024 * 1024 };
static const uint32_t MAX_MESSAGE = 512u * 1024 * 1024;
static const size_t CLOSED = SIZE_MAX;
static const LONG64 CLOSED_POSITION = -1;

typedef struct {
    __declspec(align(64)) volatile LONG64 written;
    __declspec(align(64)) volatile LONG64 read;
    __declspec(align(64)) volatile LONG waiting;
    __declspec(align(64)) char data[CAPACITY];
} Ring;

C_ASSERT(sizeof(Ring) == 192 + CAPACITY);

static __declspec(thread) struct {
    Ring *incoming;
    Ring *outgoing;
    HANDLE wake;
    HANDLE wake_server;
    LONG64 received;
    LONG64 sent;
    LONG64 spin;
    char *buffer;
    size_t size;
} channel;

static size_t checked(LONG64 size) {
    if (size < 0 || size > CAPACITY)
        ExitProcess(1);
    return (size_t)size;
}

static size_t available(void) {
    const LONG64 written = ReadAcquire64(&channel.incoming->written);
    return written == CLOSED_POSITION ? CLOSED : checked(written - channel.received);
}

static LONG64 ticks(void) {
    LARGE_INTEGER now;
    QueryPerformanceCounter(&now);
    return now.QuadPart;
}

static size_t spin_for_data(void) {
    size_t size = available();
    if (!size && channel.spin) {
        const LONG64 limit = ticks() + channel.spin;
        while (!size && ticks() < limit) {
            for (int check = 0; check < CHECKS && !(size = available()); check++)
                YieldProcessor();
        }
    }
    return size;
}

static size_t wait_for_data(void) {
    size_t size = spin_for_data();
    while (!size) {
        InterlockedExchange(&channel.incoming->waiting, 1);
        size = available();
        if (!size) {
            if (WaitForSingleObject(channel.wake, INFINITE) != WAIT_OBJECT_0)
                ExitProcess(1);
            size = available();
        }
    }
    WriteNoFence(&channel.incoming->waiting, 0);
    return size;
}

static size_t wait_for_space(void) {
    for (int round = 0;; round++) {
        const LONG64 read = ReadAcquire64(&channel.outgoing->read);
        if (read == CLOSED_POSITION)
            return CLOSED;
        const size_t used = checked(channel.sent - read);
        if (used < CAPACITY)
            return CAPACITY - used;
        Sleep(round < 1000 ? 0 : 1);
    }
}

static size_t part(size_t left, size_t ready, LONG64 position) {
    const size_t straight = CAPACITY - (size_t)(position % CAPACITY);
    const size_t size = left < ready ? left : ready;
    return size < straight ? size : straight;
}

static int read_bytes(char *target, size_t size) {
    while (size) {
        const size_t ready = wait_for_data();
        if (ready == CLOSED)
            return 0;
        const size_t count = part(size, ready, channel.received);
        memcpy(target, channel.incoming->data + channel.received % CAPACITY, count);
        channel.received += count;
        WriteRelease64(&channel.incoming->read, channel.received);
        target += count;
        size -= count;
    }
    return 1;
}

static int write_bytes(const char *source, size_t size) {
    while (size) {
        const size_t space = wait_for_space();
        if (space == CLOSED)
            return 0;
        const size_t count = part(size, space, channel.sent);
        memcpy(channel.outgoing->data + channel.sent % CAPACITY, source, count);
        channel.sent += count;
        InterlockedExchange64(&channel.outgoing->written, channel.sent);
        if (ReadNoFence(&channel.outgoing->waiting) && InterlockedExchange(&channel.outgoing->waiting, 0))
            SetEvent(channel.wake_server);
        source += count;
        size -= count;
    }
    return 1;
}

static char *reserve(size_t size) {
    if (size > channel.size) {
        char *grown = realloc(channel.buffer, size);
        if (!grown)
            return NULL;
        channel.buffer = grown;
        channel.size = size;
    }
    return channel.buffer;
}

static void release_large_buffer(void) {
    if (channel.size > KEPT_BUFFER) {
        free(channel.buffer);
        channel.buffer = NULL;
        channel.size = 0;
    }
}

static void CALL close_channel(void *unused) {
    (void)unused;
    if (!channel.incoming)
        return;
    UnmapViewOfFile(channel.incoming);
    CloseHandle(channel.wake);
    CloseHandle(channel.wake_server);
    free(channel.buffer);
    memset(&channel, 0, sizeof(channel));
}

static napi_value closed_error(napi_env env) {
    node.throw_error(env, "ERR_SERVER_CLOSED", "the server closed the connection");
    return NULL;
}

static napi_value CALL open_handle(napi_env env, napi_callback_info info) {
    int(CALL *open)(HANDLE) = (int(CALL *)(HANDLE))find("uv_open_osfhandle");
    napi_value argument, result = NULL;
    int64_t handle;
    size_t count = 1;
    int descriptor = -1;
    if (open && !node.get_callback(env, info, &count, &argument, NULL, NULL) && count == 1 &&
        !node.get_integer(env, argument, &handle))
        descriptor = open((HANDLE)(intptr_t)handle);
    if (descriptor < 0 || node.create_integer(env, descriptor, &result))
        node.throw_error(env, NULL, "cannot open the channel to the server");
    return result;
}

static napi_value CALL open_channel(napi_env env, napi_callback_info info) {
    napi_value arguments[3];
    int64_t handles[3];
    size_t count = 3;
    LARGE_INTEGER frequency;
    SYSTEM_INFO system;
    if (channel.incoming || node.get_callback(env, info, &count, arguments, NULL, NULL) || count < 3 ||
        node.get_integer(env, arguments[0], &handles[0]) || node.get_integer(env, arguments[1], &handles[1]) ||
        node.get_integer(env, arguments[2], &handles[2])) {
        node.throw_error(env, NULL, "expected three handles");
        return NULL;
    }
    Ring *rings = MapViewOfFile((HANDLE)(intptr_t)handles[0], FILE_MAP_WRITE, 0, 0, 2 * sizeof(Ring));
    if (!rings) {
        node.throw_error(env, NULL, "cannot open the shared memory");
        return NULL;
    }
    CloseHandle((HANDLE)(intptr_t)handles[0]);
    channel.wake = (HANDLE)(intptr_t)handles[1];
    channel.wake_server = (HANDLE)(intptr_t)handles[2];
    channel.outgoing = rings + 1;
    channel.incoming = rings;
    node.add_cleanup(env, close_channel, NULL);
    GetSystemInfo(&system);
    QueryPerformanceFrequency(&frequency);
    if (system.dwNumberOfProcessors > 1)
        channel.spin = frequency.QuadPart * SPIN_MICROSECONDS / 1000000;
    return NULL;
}

static napi_value CALL send_text(napi_env env, napi_callback_info info) {
    napi_value text;
    size_t count = 1, length = 0;
    char *buffer = NULL;
    if (!channel.incoming || node.get_callback(env, info, &count, &text, NULL, NULL) || count < 1 ||
        node.get_string(env, text, NULL, 0, &length) || length > MAX_MESSAGE ||
        !(buffer = reserve(sizeof(uint32_t) + length + 1)) ||
        node.get_string(env, text, buffer + sizeof(uint32_t), length + 1, &length)) {
        node.throw_error(env, NULL, "cannot send this message to the server");
        return NULL;
    }
    const uint32_t size = (uint32_t)length;
    memcpy(buffer, &size, sizeof(size));
    const int sent = write_bytes(buffer, sizeof(size) + length);
    release_large_buffer();
    return sent ? NULL : closed_error(env);
}

static napi_value CALL receive_text(napi_env env, napi_callback_info info);

static napi_value CALL finish(napi_env env, napi_callback_info info) {
    volatile LONG *waiting = channel.incoming ? &channel.incoming->waiting : NULL;
    if (waiting && channel.spin)
        InterlockedExchange(waiting, LISTENING);
    send_text(env, info);
    if (!waiting || !channel.spin ||
        (!spin_for_data() && InterlockedCompareExchange(waiting, 0, LISTENING) == LISTENING))
        return NULL;
    return receive_text(env, info);
}

static napi_value CALL receive_text(napi_env env, napi_callback_info info) {
    napi_value result = NULL;
    uint32_t size;
    (void)info;
    if (!channel.incoming) {
        node.throw_error(env, NULL, "the server is not connected");
        return NULL;
    }
    if (!read_bytes((char *)&size, sizeof(size)))
        return closed_error(env);
    char *buffer = size > MAX_MESSAGE ? NULL : reserve((size_t)size + 1);
    if (!buffer)
        ExitProcess(1);
    if (!read_bytes(buffer, size))
        return closed_error(env);
    if (node.create_string(env, buffer, size, &result))
        node.throw_error(env, NULL, "cannot read the message of the server");
    release_large_buffer();
    return result;
}
#endif

static napi_value CALL release_memory(napi_env env, napi_callback_info info) {
    (void)env;
    (void)info;
#ifdef _WIN32
    HEAP_OPTIMIZE_RESOURCES_INFORMATION request = {HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, 0};
    HeapSetInformation(NULL, HeapOptimizeResources, &request, sizeof(request));
    HeapCompact(GetProcessHeap(), 0);
#else
    malloc_trim(0);
#endif
    return NULL;
}

static int add_function(napi_env env, napi_value exports, const char *name, napi_callback run) {
    napi_value function;
    return node.create_function(env, name, strlen(name), run, NULL, &function) ||
        node.set_property(env, exports, name, function);
}

EXPORT napi_value CALL napi_register_module_v1(napi_env env, napi_value exports) {
    if (!connect_node() || add_function(env, exports, "makeFunction", make_function) ||
        add_function(env, exports, "releaseMemory", release_memory))
        return exports;
#ifdef _WIN32
    if (!add_function(env, exports, "send", send_text) && !add_function(env, exports, "receive", receive_text) &&
        !add_function(env, exports, "finish", finish) &&
        !add_function(env, exports, "openHandle", open_handle))
        add_function(env, exports, "open", open_channel);
#endif
    return exports;
}

EXPORT int CALL node_api_module_get_api_version_v1(void) {
    return 8;
}
