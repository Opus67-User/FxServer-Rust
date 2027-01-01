#include "../codec.h"

enum { MAX_TABLE_DEPTH = 16, MAX_SIZED_FIELDS = 64, NUMBER_BYTES = 9 };
enum { GENERAL = 1, PLAIN_FLAG, ARRAY, NESTED, PACK_KEY, EXTENSION_KEY, REFERENCE_KEY };

static int write_bytes(struct buffer *output, const void *bytes, size_t size) {
    if (output->size + size > MAX_BYTES || !reserve(output, size))
        return 0;
    memcpy(output->bytes + output->size, bytes, size);
    output->size += size;
    return 1;
}

static inline int write_field(struct buffer *output, uint8_t marker, uint64_t value, int size) {
    if (output->size + NUMBER_BYTES > MAX_BYTES || !reserve(output, NUMBER_BYTES))
        return 0;
    uint8_t *to = output->bytes + output->size;
    to[0] = marker;
    for (int index = 0; index < size; index++)
        to[size - index] = (uint8_t)(value >> (8 * index));
    output->size += (size_t)size + 1;
    return 1;
}

static int write_length(struct buffer *output, size_t length, uint8_t fixed, size_t fixed_limit, uint8_t marker) {
    if (length < fixed_limit)
        return write_field(output, (uint8_t)(fixed | length), 0, 0);
    if (length <= UINT16_MAX)
        return write_field(output, marker, length, 2);
    if (length <= UINT32_MAX)
        return write_field(output, (uint8_t)(marker + 1), length, 4);
    return 0;
}

static int write_integer(struct buffer *output, lua_Integer value) {
    const uint64_t bits = (uint64_t)value;
    if (value >= -32 && value < 128)
        return write_field(output, (uint8_t)value, 0, 0);
    if (value >= 0) {
        if (value <= UINT8_MAX)
            return write_field(output, 0xcc, bits, 1);
        if (value <= UINT16_MAX)
            return write_field(output, 0xcd, bits, 2);
        if (value <= UINT32_MAX)
            return write_field(output, 0xce, bits, 4);
        return write_field(output, 0xcf, bits, 8);
    }
    if (value >= INT8_MIN)
        return write_field(output, 0xd0, bits, 1);
    if (value >= INT16_MIN)
        return write_field(output, 0xd1, bits, 2);
    if (value >= INT32_MIN)
        return write_field(output, 0xd2, bits, 4);
    return write_field(output, 0xd3, bits, 8);
}

static int write_string(struct buffer *output, const TString *text) {
    const size_t size = tsslen(text);
    return write_length(output, size, 0xa0, 32, 0xda) && write_bytes(output, getstr(text), size);
}

static int write_vector(struct buffer *output, const char *key) {
    const size_t size = 4 * (size_t)vector_dimensions(key);
    const int written = size == 12 ? write_field(output, 0xc7, 12, 1)
                                   : write_field(output, size == 8 ? 0xd7 : 0xd8, 0, 0);
    return written && write_bytes(output, key, size + 1);
}

static int write_general(lua_State *state, struct buffer *output, const TValue *value, int depth) {
    size_t size;
    push_value(state, upvalue(state, NESTED));
    push_value(state, value);
    lua_pushinteger(state, depth);
    if (lua_pcall(state, 2, 1, 0) != LUA_OK) {
        keep_buffer(output);
        shrink_kept_buffer();
        return lua_error(state);
    }
    const char *bytes = lua_tolstring(state, -1, &size);
    const int written = write_bytes(output, bytes, size);
    lua_pop(state, 1);
    return written;
}

static int has_field(lua_State *state, Table *table, int key) {
    return !ttisnil(luaH_getstr(table, tsvalue(upvalue(state, key))));
}

static int write_value(lua_State *state, struct buffer *output, const TValue *value, int depth);

static int write_array(lua_State *state, struct buffer *output, Table *table, lua_Integer length, int depth) {
    if (!write_length(output, (size_t)length, 0x90, 16, 0xdc))
        return 0;
    for (lua_Integer position = 1; position <= length; position++) {
        const TValue value = *array_value(table, position);
        if (!write_value(state, output, &value, depth))
            return 0;
    }
    return 1;
}

static int write_map(lua_State *state, struct buffer *output, Table *table, lua_Integer count, int depth) {
    if (!write_length(output, (size_t)count, 0x80, 16, 0xde))
        return 0;
    for (unsigned int index = 0; index < luaH_realasize(table); index++) {
        const TValue value = table->array[index];
        if (!isempty(&value) &&
            !(write_integer(output, (lua_Integer)index + 1) && write_value(state, output, &value, depth)))
            return 0;
    }
    for (int index = 0; index < sizenode(table); index++) {
        TValue key;
        const TValue value = *gval(gnode(table, index));
        if (isempty(&value))
            continue;
        getnodekey(state, &key, gnode(table, index));
        push_value(state, &value);
        const int written = write_value(state, output, &key, depth) && write_value(state, output, &value, depth);
        lua_pop(state, 1);
        if (!written)
            return 0;
    }
    return 1;
}

static int write_table(lua_State *state, struct buffer *output, const TValue *value, int depth) {
    if (depth >= MAX_TABLE_DEPTH)
        return write_field(output, 0xc0, 0, 0);
    Table *table = hvalue(value);
    if (table->metatable &&
        (has_field(state, table->metatable, PACK_KEY) || has_field(state, table->metatable, EXTENSION_KEY)))
        return write_general(state, output, value, depth);
    if (has_field(state, table, REFERENCE_KEY))
        return write_general(state, output, value, depth);

    const unsigned int array_size = luaH_realasize(table);
    lua_Integer count = 0;
    lua_Integer length = 0;
    for (unsigned int index = 0; index < array_size; index++) {
        if (!isempty(&table->array[index])) {
            count++;
            length = (lua_Integer)index + 1;
        }
    }
    lua_Integer indices = count;
    int array = 1;
    for (int index = 0; index < sizenode(table); index++) {
        const Node *node = gnode(table, index);
        const TValue *item = gval(node);
        if (isempty(item))
            continue;
        count++;
        if (keytt(node) == LUA_VNUMINT && keyival(node) > 0) {
            indices++;
            if (keyival(node) > length)
                length = keyival(node);
        } else if (keytt(node) == ctb(LUA_VSHRSTR) && keystrval(node)->shrlen == 1 &&
                   *getshrstr(keystrval(node)) == 'n' && ttisinteger(item) && ivalue(item) > 0) {
            if (ivalue(item) > length)
                length = ivalue(item);
        } else {
            array = 0;
        }
    }
    push_value(state, value);
    const int written = array && length == indices ? write_array(state, output, table, length, depth + 1)
                                                   : write_map(state, output, table, count, depth + 1);
    lua_pop(state, 1);
    return written;
}

static int write_value(lua_State *state, struct buffer *output, const TValue *value, int depth) {
    switch (ttypetag(value)) {
    case LUA_VFALSE:
        return write_field(output, 0xc2, 0, 0);
    case LUA_VTRUE:
        return write_field(output, 0xc3, 0, 0);
    case LUA_VNUMINT:
        return write_integer(output, ivalue(value));
    case LUA_VNUMFLT: {
        uint64_t bits;
        memcpy(&bits, &fltvalue(value), sizeof(bits));
        return write_field(output, 0xcb, bits, 8);
    }
    case LUA_VSHRSTR:
    case LUA_VLNGSTR:
        return write_string(output, tsvalue(value));
    case LUA_VTABLE:
        return write_table(state, output, value, depth);
    case LUA_VUSERDATA: {
        const char *key = vector_key(value);
        if (key)
            return write_vector(output, key);
        break;
    }
    }
    return ttisnil(value) ? write_field(output, 0xc0, 0, 0) : write_general(state, output, value, depth);
}

static int is_plain(lua_State *state) {
    return *(const int *)lua_touserdata(state, lua_upvalueindex(PLAIN_FLAG));
}

static int call_general(lua_State *state, int count) {
    lua_settop(state, count);
    lua_pushvalue(state, lua_upvalueindex(GENERAL));
    lua_insert(state, 1);
    lua_call(state, count, LUA_MULTRET);
    return lua_gettop(state);
}

int fxserver_msgpack_pack(lua_State *state) {
    const int count = lua_gettop(state);
    const int array = lua_toboolean(state, lua_upvalueindex(ARRAY));
    if (!is_plain(state) || (!array && count == 0) || !lua_checkstack(state, 2 * MAX_TABLE_DEPTH + 4))
        return call_general(state, count);
    struct buffer output = take_buffer();
    int written = !array || write_length(&output, (size_t)count, 0x90, 16, 0xdc);
    for (int index = 1; written && index <= count; index++) {
        const TValue value = *s2v(state->ci->func.p + index);
        written = write_value(state, &output, &value, 0);
    }
    if (written)
        return push_buffer(state, &output);
    keep_buffer(&output);
    shrink_kept_buffer();
    return call_general(state, count);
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
        char key[VECTOR_KEY_BYTES] = {(char)tag};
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
    Table *table = hvalue(s2v(state->top.p - 1));
    for (uint64_t index = 0; index < count; index++) {
        if (!read_value(state, input, depth + 1))
            return 0;
        const TValue *value = s2v(state->top.p - 1);
        setobj2t(state, &table->array[index], value);
        luaC_barrierback(state, obj2gco(table), value);
        state->top.p--;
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
    Table *table = hvalue(s2v(state->top.p - 1));
    for (uint64_t index = 0; index < count; index++) {
        if (!read_value(state, input, depth + 1) || !read_value(state, input, depth + 1))
            return 0;
        const TValue *key = s2v(state->top.p - 2);
        TValue *value = s2v(state->top.p - 1);
        if (ttisfloat(key) && fltvalue(key) != fltvalue(key))
            return 0;
        if (!ttisnil(key)) {
            luaH_set(state, table, key, value);
            luaC_barrierback(state, obj2gco(table), value);
        }
        state->top.p -= 2;
    }
    invalidateTMcache(table);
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
