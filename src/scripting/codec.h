#ifndef FXSERVER_CODEC_H
#define FXSERVER_CODEC_H

#include "lua_tables.h"

#include <stdlib.h>
#include <string.h>

enum { MAX_BYTES = 64 * 1024 * 1024, KEPT_BYTES = 256 * 1024, MAX_VECTOR_BYTES = 16 };

struct buffer {
    uint8_t *bytes;
    size_t size;
    size_t capacity;
};

static THREAD_LOCAL struct buffer kept;

static struct buffer take_buffer(void) {
    struct buffer buffer = kept;
    memset(&kept, 0, sizeof(kept));
    buffer.size = 0;
    return buffer;
}

static void keep_buffer(const struct buffer *buffer) {
    free(kept.bytes);
    kept = *buffer;
}

static void shrink_kept_buffer(void) {
    if (kept.capacity > KEPT_BYTES) {
        free(kept.bytes);
        memset(&kept, 0, sizeof(kept));
    }
}

static int push_buffer(lua_State *state, const struct buffer *buffer) {
    keep_buffer(buffer);
    lua_pushlstring(state, (const char *)kept.bytes, kept.size);
    shrink_kept_buffer();
    return 1;
}

static int grow_buffer(struct buffer *buffer, size_t extra) {
    size_t capacity = buffer->capacity ? buffer->capacity * 2 : 1024;
    while (capacity < buffer->size + extra)
        capacity *= 2;
    uint8_t *grown = realloc(buffer->bytes, capacity);
    if (!grown)
        return 0;
    buffer->bytes = grown;
    buffer->capacity = capacity;
    return 1;
}

static inline int reserve(struct buffer *buffer, size_t extra) {
    return buffer->capacity - buffer->size >= extra || grow_buffer(buffer, extra);
}

#endif
