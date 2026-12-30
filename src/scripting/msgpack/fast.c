#include <lua.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifdef _MSC_VER
#define THREAD_LOCAL __declspec(thread)
#else
#define THREAD_LOCAL _Thread_local
#endif

enum { MAX_TABLE_DEPTH = 16, MAX_SIZED_FIELDS = 64, MAX_BYTES = 64 * 1024 * 1024, KEPT_BYTES = 256 * 1024 };

struct buffer {
    uint8_t *bytes;
    size_t size;
    size_t capacity;
};

static THREAD_LOCAL struct buffer output;

static int write_bytes(const void *bytes, size_t size) {
    if (output.size + size > MAX_BYTES)
        return 0;
    if (output.size + size > output.capacity) {
        size_t capacity = output.capacity ? output.capacity * 2 : 1024;
        while (capacity < output.size + size)
            capacity *= 2;
        uint8_t *grown = realloc(output.bytes, capacity);
        if (!grown)
            return 0;
        output.bytes = grown;
        output.capacity = capacity;
    }
    memcpy(output.bytes + output.size, bytes, size);
    output.size += size;
    return 1;
}

static int write_field(uint8_t marker, uint64_t value, int size) {
    uint8_t bytes[9] = {marker};
    for (int index = 0; index < size; index++)
        bytes[size - index] = (uint8_t)(value >> (8 * index));
    return write_bytes(bytes, (size_t)size + 1);
}

static int write_length(size_t length, uint8_t fixed, size_t fixed_limit, uint8_t marker) {
    if (length < fixed_limit)
        return write_field((uint8_t)(fixed | length), 0, 0);
    if (length <= UINT16_MAX)
        return write_field(marker, length, 2);
    if (length <= UINT32_MAX)
        return write_field((uint8_t)(marker + 1), length, 4);
    return 0;
}

static int write_integer(lua_Integer value) {
    if (value >= 0) {
        if (value < 128)
            return write_field((uint8_t)value, 0, 0);
        if (value <= UINT8_MAX)
            return write_field(0xcc, (uint64_t)value, 1);
        if (value <= UINT16_MAX)
            return write_field(0xcd, (uint64_t)value, 2);
        if (value <= UINT32_MAX)
            return write_field(0xce, (uint64_t)value, 4);
        return write_field(0xcf, (uint64_t)value, 8);
    }
    if (value >= -32)
        return write_field((uint8_t)value, 0, 0);
    if (value >= INT8_MIN)
        return write_field(0xd0, (uint64_t)value, 1);
    if (value >= INT16_MIN)
        return write_field(0xd1, (uint64_t)value, 2);
    if (value >= INT32_MIN)
        return write_field(0xd2, (uint64_t)value, 4);
    return write_field(0xd3, (uint64_t)value, 8);
}

static int write_value(lua_State *state, int index, int depth);

static int write_general(lua_State *state, int index, int depth) {
    size_t size;
    lua_pushvalue(state, lua_upvalueindex(4));
    lua_pushvalue(state, index);
    lua_pushinteger(state, depth);
    const struct buffer outer = output;
    memset(&output, 0, sizeof(output));
    const int status = lua_pcall(state, 2, 1, 0);
    free(output.bytes);
    output = outer;
    if (status != LUA_OK)
        return lua_error(state);
    const char *bytes = lua_tolstring(state, -1, &size);
    const int written = write_bytes(bytes, size);
    lua_pop(state, 1);
    return written;
}

static int has_encoder(lua_State *state, int index) {
    if (!lua_getmetatable(state, index))
        return 0;
    lua_pushliteral(state, "__ext");
    lua_pushliteral(state, "__pack");
    const int found = lua_rawget(state, -3) != LUA_TNIL;
    lua_insert(state, -2);
    const int extended = lua_rawget(state, -3) != LUA_TNIL;
    lua_pop(state, 3);
    return found || extended;
}

static int write_table(lua_State *state, int index, int depth) {
    if (depth >= MAX_TABLE_DEPTH)
        return write_field(0xc0, 0, 0);
    if (!lua_checkstack(state, 8))
        return 0;
    if (has_encoder(state, index))
        return write_general(state, index, depth);
    lua_pushliteral(state, "__cfx_functionReference");
    const int reference = lua_rawget(state, index) != LUA_TNIL;
    lua_pop(state, 1);
    if (reference)
        return write_general(state, index, depth);

    lua_Integer count = 0;
    lua_Integer indices = 0;
    lua_Integer length = 0;
    int array = 1;
    lua_pushnil(state);
    while (lua_next(state, index)) {
        count++;
        if (lua_isinteger(state, -2) && lua_tointeger(state, -2) > 0) {
            indices++;
            if (lua_tointeger(state, -2) > length)
                length = lua_tointeger(state, -2);
        } else {
            size_t size = 0;
            const char *key = lua_type(state, -2) == LUA_TSTRING ? lua_tolstring(state, -2, &size) : NULL;
            if (size == 1 && *key == 'n' && lua_isinteger(state, -1) && lua_tointeger(state, -1) > 0) {
                if (lua_tointeger(state, -1) > length)
                    length = lua_tointeger(state, -1);
            } else {
                array = 0;
            }
        }
        lua_pop(state, 1);
    }
    if (array && length == indices) {
        if (!write_length((size_t)length, 0x90, 16, 0xdc))
            return 0;
        for (lua_Integer position = 1; position <= length; position++) {
            lua_rawgeti(state, index, position);
            const int written = write_value(state, lua_gettop(state), depth + 1);
            lua_pop(state, 1);
            if (!written)
                return 0;
        }
        return 1;
    }
    if (!write_length((size_t)count, 0x80, 16, 0xde))
        return 0;
    lua_pushnil(state);
    while (lua_next(state, index)) {
        const int value = lua_gettop(state);
        const int written = write_value(state, value - 1, depth + 1) && write_value(state, value, depth + 1);
        lua_pop(state, 1);
        if (!written) {
            lua_pop(state, 1);
            return 0;
        }
    }
    return 1;
}

static int write_value(lua_State *state, int index, int depth) {
    switch (lua_type(state, index)) {
    case LUA_TNIL:
        return write_field(0xc0, 0, 0);
    case LUA_TBOOLEAN:
        return write_field(lua_toboolean(state, index) ? 0xc3 : 0xc2, 0, 0);
    case LUA_TNUMBER: {
        if (lua_isinteger(state, index))
            return write_integer(lua_tointeger(state, index));
        const double number = lua_tonumber(state, index);
        uint64_t bits;
        memcpy(&bits, &number, sizeof(bits));
        return write_field(0xcb, bits, 8);
    }
    case LUA_TSTRING: {
        size_t size;
        const char *text = lua_tolstring(state, index, &size);
        return write_length(size, 0xa0, 32, 0xda) && write_bytes(text, size);
    }
    case LUA_TTABLE:
        return write_table(state, index, depth);
    }
    return write_general(state, index, depth);
}

static int is_plain(lua_State *state) {
    return *(const int *)lua_touserdata(state, lua_upvalueindex(2));
}

static int call_general(lua_State *state, int count) {
    lua_settop(state, count);
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_insert(state, 1);
    lua_call(state, count, LUA_MULTRET);
    return lua_gettop(state);
}

int fxserver_msgpack_pack(lua_State *state) {
    const int count = lua_gettop(state);
    const int array = lua_toboolean(state, lua_upvalueindex(3));
    if (!is_plain(state) || (!array && count == 0))
        return call_general(state, count);
    output.size = 0;
    int written = !array || write_length((size_t)count, 0x90, 16, 0xdc);
    for (int index = 1; written && index <= count; index++)
        written = write_value(state, index, 0);
    if (!written)
        return call_general(state, count);
    lua_pushlstring(state, (const char *)output.bytes, output.size);
    if (output.capacity > KEPT_BYTES) {
        free(output.bytes);
        memset(&output, 0, sizeof(output));
    }
    return 1;
}

struct input {
    const uint8_t *next;
    const uint8_t *end;
    uint64_t slots;
};

static int reserve_slots(struct input *input, uint64_t slots) {
    if (slots > input->slots)
        return 0;
    input->slots -= slots;
    return 1;
}

static int read_field(struct input *input, int size, uint64_t *value) {
    if (input->end - input->next < size)
        return 0;
    *value = 0;
    for (int index = 0; index < size; index++)
        *value = *value << 8 | *input->next++;
    return 1;
}

static int read_value(lua_State *state, struct input *input, int depth);

static int read_string(lua_State *state, struct input *input, uint64_t size) {
    if ((uint64_t)(input->end - input->next) < size)
        return 0;
    lua_pushlstring(state, (const char *)input->next, (size_t)size);
    input->next += size;
    return 1;
}

static int read_extension(lua_State *state, struct input *input, const uint8_t *start, uint64_t size) {
    if ((uint64_t)(input->end - input->next) <= size)
        return 0;
    const uint8_t tag = *input->next;
    const uint8_t *payload = input->next + 1;
    input->next = payload + size;
    if (tag >= 20 && tag <= 23 && size == (tag == 20 ? 8 : tag == 21 ? 12 : 16)) {
        char key[17] = {(char)tag};
        memcpy(key + 1, payload, (size_t)size);
        if (lua_getfield(state, LUA_REGISTRYINDEX, "resource.vectors") == LUA_TTABLE) {
            lua_pushlstring(state, key, sizeof(key));
            const int type = lua_rawget(state, -2);
            lua_remove(state, -2);
            if (type != LUA_TNIL)
                return 1;
        }
        lua_pop(state, 1);
    }
    lua_pushvalue(state, lua_upvalueindex(1));
    lua_pushlstring(state, (const char *)start, (size_t)(input->next - start));
    lua_call(state, 1, 1);
    return 1;
}

static int read_array(lua_State *state, struct input *input, uint64_t count, int depth) {
    if (count > (uint64_t)(input->end - input->next) || !reserve_slots(input, count) || !lua_checkstack(state, 6))
        return 0;
    lua_createtable(state, (int)count, 0);
    for (uint64_t index = 1; index <= count; index++) {
        if (!read_value(state, input, depth + 1))
            return 0;
        lua_rawseti(state, -2, (lua_Integer)index);
    }
    return 1;
}

static int is_string_marker(uint8_t marker) {
    return (marker >= 0xa0 && marker < 0xc0) || (marker >= 0xd9 && marker <= 0xdb);
}

static int read_map(lua_State *state, struct input *input, uint64_t count, int depth) {
    if (count > (uint64_t)(input->end - input->next) || !reserve_slots(input, 2 * count) || !lua_checkstack(state, 6))
        return 0;
    const int sized = count > 0 && is_string_marker(*input->next);
    lua_createtable(state, 0, !sized ? 0 : count < MAX_SIZED_FIELDS ? (int)count : MAX_SIZED_FIELDS);
    for (uint64_t index = 0; index < count; index++) {
        if (!read_value(state, input, depth + 1) || !read_value(state, input, depth + 1))
            return 0;
        const int type = lua_type(state, -2);
        if (type == LUA_TNIL) {
            lua_pop(state, 2);
            continue;
        }
        if (type == LUA_TNUMBER && lua_tonumber(state, -2) != lua_tonumber(state, -2))
            return 0;
        lua_rawset(state, -3);
    }
    return 1;
}

static int read_value(lua_State *state, struct input *input, int depth) {
    uint64_t value;
    if (depth > MAX_TABLE_DEPTH || input->next == input->end)
        return 0;
    const uint8_t *start = input->next;
    const uint8_t marker = *input->next++;
    if (marker < 0x80) {
        lua_pushinteger(state, marker);
        return 1;
    }
    if (marker >= 0xe0) {
        lua_pushinteger(state, (int8_t)marker);
        return 1;
    }
    if (marker < 0x90)
        return read_map(state, input, marker & 0x0f, depth);
    if (marker < 0xa0)
        return read_array(state, input, marker & 0x0f, depth);
    if (marker < 0xc0)
        return read_string(state, input, marker & 0x1f);
    switch (marker) {
    case 0xc0:
        lua_pushnil(state);
        return 1;
    case 0xc2:
    case 0xc3:
        lua_pushboolean(state, marker == 0xc3);
        return 1;
    case 0xc4:
    case 0xd9:
        return read_field(input, 1, &value) && read_string(state, input, value);
    case 0xc5:
    case 0xda:
        return read_field(input, 2, &value) && read_string(state, input, value);
    case 0xc6:
    case 0xdb:
        return read_field(input, 4, &value) && read_string(state, input, value);
    case 0xca: {
        float number;
        if (!read_field(input, 4, &value))
            return 0;
        const uint32_t bits = (uint32_t)value;
        memcpy(&number, &bits, sizeof(number));
        lua_pushnumber(state, (lua_Number)number);
        return 1;
    }
    case 0xcb: {
        double number;
        if (!read_field(input, 8, &value))
            return 0;
        memcpy(&number, &value, sizeof(number));
        lua_pushnumber(state, number);
        return 1;
    }
    case 0xcc:
    case 0xcd:
    case 0xce:
    case 0xcf:
        if (!read_field(input, 1 << (marker - 0xcc), &value) || value > INT64_MAX)
            return 0;
        lua_pushinteger(state, (lua_Integer)value);
        return 1;
    case 0xd0:
    case 0xd1:
    case 0xd2:
    case 0xd3: {
        const int size = 1 << (marker - 0xd0);
        if (!read_field(input, size, &value))
            return 0;
        const int shift = 64 - 8 * size;
        lua_pushinteger(state, (lua_Integer)((int64_t)(value << shift) >> shift));
        return 1;
    }
    case 0xc7:
    case 0xc8:
    case 0xc9:
        return read_field(input, 1 << (marker - 0xc7), &value) && read_extension(state, input, start, value);
    case 0xd4:
    case 0xd5:
    case 0xd6:
    case 0xd7:
    case 0xd8:
        return read_extension(state, input, start, 1u << (marker - 0xd4));
    case 0xdc:
        return read_field(input, 2, &value) && read_array(state, input, value, depth);
    case 0xdd:
        return read_field(input, 4, &value) && read_array(state, input, value, depth);
    case 0xde:
        return read_field(input, 2, &value) && read_map(state, input, value, depth);
    case 0xdf:
        return read_field(input, 4, &value) && read_map(state, input, value, depth);
    }
    return 0;
}

int fxserver_msgpack_unpack(lua_State *state) {
    const int count = lua_gettop(state);
    if (count == 1 && lua_type(state, 1) == LUA_TSTRING && is_plain(state)) {
        size_t size;
        const char *bytes = lua_tolstring(state, 1, &size);
        struct input input = {(const uint8_t *)bytes, (const uint8_t *)bytes + size, size};
        if (size > 0 && size <= MAX_BYTES && read_value(state, &input, 0) && input.next == input.end)
            return 1;
    }
    return call_general(state, count);
}
