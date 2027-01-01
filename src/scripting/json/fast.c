#include "../codec.h"

enum { MAX_PLAIN_DEPTH = 32, SPARSE_ARRAY_INDEX_CUTOFF = 11, TEXT_CHUNK = 4096, NUMBER_BYTES = 32 };
enum {
    SORT_KEYS = 1,
    VECTOR_ARRAYS = 2,
    EMPTY_TABLE_AS_ARRAY = 4,
    WITH_HOLE = 8,
    PRETTY = 16,
    SINGLE_LINE = 32,
    KEY_ORDER = 64,
    INDENT = 128
};
enum { GENERAL = 1, FLAGS, NULL_FUNCTION, ORDER_KEY, TYPE_KEY };

struct encoder {
    struct buffer output;
    const TValue *null;
    TString *order_key;
    TString *type_key;
    size_t object_budget;
    int flags;
};

size_t fxserver_json_number(double value, uint8_t *output);

static const char escapes[256] = {
    "uuuuuuuubtnufruuuuuuuuuuuuuuuuuu"
    "\0\0\"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"
    "\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\\"
};

static inline int put(struct encoder *encoder, char byte) {
    if (!reserve(&encoder->output, 1))
        return 0;
    encoder->output.bytes[encoder->output.size++] = (uint8_t)byte;
    return 1;
}

static int put_literal(struct encoder *encoder, const char *text, size_t size) {
    if (!reserve(&encoder->output, size))
        return 0;
    memcpy(encoder->output.bytes + encoder->output.size, text, size);
    encoder->output.size += size;
    return 1;
}

static int put_newline(struct encoder *encoder, int depth) {
    const size_t size = 1 + 4 * (size_t)depth;
    if (!reserve(&encoder->output, size))
        return 0;
    uint8_t *to = encoder->output.bytes + encoder->output.size;
    memset(to, ' ', size);
    *to = '\n';
    encoder->output.size += size;
    return 1;
}

static int start_item(struct encoder *encoder, char separator, int depth) {
    return put(encoder, separator) && (!(encoder->flags & PRETTY) || put_newline(encoder, depth + 1));
}

static int start_element(struct encoder *encoder, char separator, int depth) {
    if ((encoder->flags & (PRETTY | SINGLE_LINE)) != (PRETTY | SINGLE_LINE))
        return start_item(encoder, separator, depth);
    return put(encoder, separator) && (separator == '[' || put(encoder, ' '));
}

static int put_colon(struct encoder *encoder) {
    return put(encoder, ':') && (!(encoder->flags & PRETTY) || put(encoder, ' '));
}

static int finish_items(struct encoder *encoder, char separator, char start, char end, int depth) {
    if (separator == start)
        return put(encoder, start) && put(encoder, end);
    const int lines = start == '{' || !(encoder->flags & SINGLE_LINE);
    return (!(encoder->flags & PRETTY) || !lines || put_newline(encoder, depth)) && put(encoder, end);
}

static inline int needs_escape(uint64_t word) {
    const uint64_t ones = 0x0101010101010101u;
    const uint64_t quotes = word ^ (ones * '"');
    const uint64_t slashes = word ^ (ones * '\\');
    const uint64_t found =
        ((word - ones * ' ') & ~word) | ((quotes - ones) & ~quotes) | ((slashes - ones) & ~slashes);
    return (found & (ones * 0x80)) != 0;
}

static int put_text(struct encoder *encoder, const char *text, size_t size) {
    struct buffer *output = &encoder->output;
    if (size > MAX_BYTES || !put(encoder, '"'))
        return 0;
    while (size > 0) {
        const size_t chunk = size < TEXT_CHUNK ? size : TEXT_CHUNK;
        if (output->size > MAX_BYTES || !reserve(output, 6 * chunk))
            return 0;
        const char *end = text + chunk;
        uint8_t *to = output->bytes + output->size;
        while (text < end) {
            uint64_t word;
            if (end - text >= 8 && (memcpy(&word, text, 8), !needs_escape(word))) {
                memcpy(to, &word, 8);
                text += 8;
                to += 8;
                continue;
            }
            const uint8_t byte = (uint8_t)*text++;
            const char escape = escapes[byte];
            if (!escape) {
                *to++ = byte;
                continue;
            }
            *to++ = '\\';
            *to++ = (uint8_t)escape;
            if (escape == 'u') {
                *to++ = '0';
                *to++ = '0';
                *to++ = (uint8_t)('0' + (byte >> 4));
                *to++ = (uint8_t)"0123456789ABCDEF"[byte & 15];
            }
        }
        output->size = (size_t)(to - output->bytes);
        size -= chunk;
    }
    return put(encoder, '"');
}

static int put_string(struct encoder *encoder, const TString *text) {
    return put_text(encoder, getstr(text), tsslen(text));
}

static int put_integer(struct encoder *encoder, lua_Integer value) {
    char digits[NUMBER_BYTES];
    char *start = digits + sizeof(digits);
    lua_Unsigned rest = value < 0 ? 0u - (lua_Unsigned)value : (lua_Unsigned)value;
    do
        *--start = (char)('0' + rest % 10);
    while ((rest /= 10) != 0);
    if (value < 0)
        *--start = '-';
    return put_literal(encoder, start, (size_t)(digits + sizeof(digits) - start));
}

static int put_number(struct encoder *encoder, double value) {
    if (!reserve(&encoder->output, NUMBER_BYTES))
        return 0;
    encoder->output.size += fxserver_json_number(value, encoder->output.bytes + encoder->output.size);
    return 1;
}

static int put_vector(struct encoder *encoder, const char *key, int depth) {
    const int array = encoder->flags & VECTOR_ARRAYS;
    const char start = array ? '[' : '{';
    for (int index = 0; index < vector_dimensions(key); index++) {
        float component;
        const char separator = index ? ',' : start;
        const char name[] = {'"', "xyzw"[index], '"'};
        memcpy(&component, key + 1 + 4 * index, sizeof(component));
        if (!(array ? start_element(encoder, separator, depth)
                    : start_item(encoder, separator, depth) && put_literal(encoder, name, sizeof(name)) &&
                          put_colon(encoder)) ||
            !put_number(encoder, component))
            return 0;
    }
    return finish_items(encoder, ',', start, array ? ']' : '}', depth);
}

static int put_table(struct encoder *encoder, Table *table, int depth);

static int put_value(struct encoder *encoder, const TValue *value, int depth) {
    switch (ttypetag(value)) {
    case LUA_VFALSE:
        return put_literal(encoder, "false", 5);
    case LUA_VTRUE:
        return put_literal(encoder, "true", 4);
    case LUA_VNUMINT:
        return put_integer(encoder, ivalue(value));
    case LUA_VNUMFLT:
        return put_number(encoder, fltvalue(value));
    case LUA_VSHRSTR:
    case LUA_VLNGSTR:
        return put_string(encoder, tsvalue(value));
    case LUA_VTABLE:
        return put_table(encoder, hvalue(value), depth);
    case LUA_VCCL:
    case LUA_VLCL:
        return gcvalue(value) == gcvalue(encoder->null) && put_literal(encoder, "null", 4);
    case LUA_VUSERDATA: {
        const char *key = vector_key(value);
        return key && put_vector(encoder, key, depth);
    }
    }
    return ttisnil(value) && put_literal(encoder, "null", 4);
}

static int spend(struct encoder *encoder, size_t key_bytes) {
    if (encoder->object_budget < key_bytes + 32)
        return 0;
    encoder->object_budget -= key_bytes + 32;
    return 1;
}

static int put_integer_key(struct encoder *encoder, lua_Integer key) {
    const size_t start = encoder->output.size;
    return put(encoder, '"') && put_integer(encoder, key) && spend(encoder, encoder->output.size - start - 1) &&
           put(encoder, '"');
}

static int put_object(struct encoder *encoder, Table *table, unsigned int array_size, int depth) {
    char separator = '{';
    for (unsigned int index = 0; index < array_size; index++) {
        const TValue *value = &table->array[index];
        if (isempty(value))
            continue;
        if (!start_item(encoder, separator, depth) || !put_integer_key(encoder, (lua_Integer)index + 1) ||
            !put_colon(encoder) ||
            !put_value(encoder, value, depth + 1))
            return 0;
        separator = ',';
    }
    const int nodes = sizenode(table);
    for (int index = 0; index < nodes; index++) {
        const Node *node = gnode(table, index);
        if (isempty(gval(node)))
            continue;
        if (!start_item(encoder, separator, depth))
            return 0;
        if (keytt(node) == LUA_VNUMINT) {
            if (!put_integer_key(encoder, keyival(node)))
                return 0;
        } else if (novariant(keytt(node)) == LUA_TSTRING) {
            const TString *key = keystrval(node);
            if (!spend(encoder, tsslen(key)) || !put_string(encoder, key))
                return 0;
        } else {
            return 0;
        }
        if (!put_colon(encoder) || !put_value(encoder, gval(node), depth + 1))
            return 0;
        separator = ',';
    }
    return finish_items(encoder, separator, '{', '}', depth);
}

static int put_array(struct encoder *encoder, Table *table, lua_Integer last, int depth) {
    char separator = '[';
    for (lua_Integer position = 1; position <= last; position++) {
        if (!start_element(encoder, separator, depth) ||
            !put_value(encoder, array_value(table, position), depth + 1))
            return 0;
        separator = ',';
    }
    return finish_items(encoder, separator, '[', ']', depth);
}

static int is_array(int flags, lua_Integer last, lua_Integer present, int object) {
    if (last == 0)
        return (flags & EMPTY_TABLE_AS_ARRAY) && !object;
    return last == present ||
           ((flags & WITH_HOLE) && (last < SPARSE_ARRAY_INDEX_CUTOFF || present >= last / 2));
}

static int put_table(struct encoder *encoder, Table *table, int depth) {
    if (depth >= MAX_PLAIN_DEPTH || encoder->output.size > MAX_BYTES)
        return 0;
    int object = 0;
    if (table->metatable) {
        if (!ttisnil(luaH_getstr(table->metatable, encoder->order_key)))
            return 0;
        const TValue *type = luaH_getstr(table->metatable, encoder->type_key);
        object = ttisstring(type) && tsslen(tsvalue(type)) == 6 && memcmp(getstr(tsvalue(type)), "object", 6) == 0;
    }
    const unsigned int array_size = luaH_realasize(table);
    lua_Integer last = 0;
    lua_Integer present = 0;
    for (unsigned int index = 0; index < array_size; index++) {
        if (!isempty(&table->array[index])) {
            last = (lua_Integer)index + 1;
            present++;
        }
    }
    for (int index = 0; index < sizenode(table); index++) {
        const Node *node = gnode(table, index);
        if (isempty(gval(node)))
            continue;
        if (keytt(node) != LUA_VNUMINT || keyival(node) <= 0)
            return put_object(encoder, table, array_size, depth);
        if (keyival(node) > last)
            last = keyival(node);
        present++;
    }
    return is_array(encoder->flags, last, present, object) ? put_array(encoder, table, last, depth)
                                                           : put_object(encoder, table, array_size, depth);
}

static int encode(lua_State *state, int flags) {
    struct encoder encoder = {
        .output = take_buffer(),
        .null = upvalue(state, NULL_FUNCTION),
        .order_key = tsvalue(upvalue(state, ORDER_KEY)),
        .type_key = tsvalue(upvalue(state, TYPE_KEY)),
        .object_budget = MAX_BYTES,
        .flags = flags,
    };
    if (put_value(&encoder, s2v(state->ci->func.p + 1), 0) && encoder.output.size <= MAX_BYTES)
        return push_buffer(state, &encoder.output);
    keep_buffer(&encoder.output);
    shrink_kept_buffer();
    return 0;
}

static int option_flag(const char *name) {
    static const struct {
        const char *name;
        int flag;
    } options[] = {
        {"sort_keys", SORT_KEYS},
        {"vectorarray", VECTOR_ARRAYS},
        {"empty_table_as_array", EMPTY_TABLE_AS_ARRAY},
        {"with_hole", WITH_HOLE},
        {"pretty", PRETTY},
        {"indent", INDENT},
        {"single_line", SINGLE_LINE},
        {"keyorder", KEY_ORDER},
    };
    for (size_t index = 0; index < sizeof(options) / sizeof(*options); index++) {
        if (strcmp(options[index].name, name) == 0)
            return options[index].flag;
    }
    return 0;
}

static int read_options(const Table *options, int flags) {
    int given = 0;
    int enabled = 0;
    for (int index = 0; index < sizenode(options); index++) {
        const Node *node = gnode(options, index);
        if (isempty(gval(node)) || keytt(node) != ctb(LUA_VSHRSTR))
            continue;
        const int flag = option_flag(getshrstr(keystrval(node)));
        given |= flag;
        enabled |= flag == KEY_ORDER || !l_isfalse(gval(node)) ? flag : 0;
    }
    if ((given & INDENT) && !(given & PRETTY)) {
        given |= PRETTY;
        enabled |= enabled & INDENT ? PRETTY : 0;
    }
    return (flags & ~given) | enabled;
}

int fxserver_json_encode(lua_State *state) {
    const int count = lua_gettop(state);
    int flags = *(const int *)lua_touserdata(state, lua_upvalueindex(FLAGS));
    if (count > 0 && (lua_isnoneornil(state, 2) || lua_istable(state, 2))) {
        if (count > 1 && lua_istable(state, 2))
            flags = read_options(hvalue(s2v(state->ci->func.p + 2)), flags);
        if (!(flags & (SORT_KEYS | KEY_ORDER)) && encode(state, flags))
            return 1;
    }
    lua_pushvalue(state, lua_upvalueindex(GENERAL));
    lua_insert(state, 1);
    lua_call(state, count, 1);
    return 1;
}

static Table *new_table(lua_State *state, int first, int array, int fields) {
    lua_createtable(state, array, fields);
    lua_replace(state, first);
    return hvalue(s2v(state->ci->func.p + first));
}

void fxserver_json_array(lua_State *state, int first, int meta) {
    const int count = lua_gettop(state) - first;
    Table *table = new_table(state, first, count, 0);
    for (int index = 0; index < count; index++) {
        const TValue *value = s2v(state->ci->func.p + first + 1 + index);
        setobj2t(state, &table->array[index], value);
        luaC_barrierback(state, obj2gco(table), value);
    }
    lua_settop(state, first);
    lua_pushvalue(state, meta);
    lua_setmetatable(state, first);
}

void fxserver_json_object(lua_State *state, int first, int meta) {
    const int count = (lua_gettop(state) - first) / 2;
    Table *table = new_table(state, first, 0, count);
    for (int index = 0; index < count; index++) {
        const TValue *key = s2v(state->ci->func.p + first + 1 + 2 * index);
        TValue *value = s2v(state->ci->func.p + first + 2 + 2 * index);
        luaH_set(state, table, key, value);
        luaC_barrierback(state, obj2gco(table), value);
        luaC_barrierback(state, obj2gco(table), key);
    }
    invalidateTMcache(table);
    lua_settop(state, first);
    lua_pushvalue(state, meta);
    lua_setmetatable(state, first);
}
