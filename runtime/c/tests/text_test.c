/*
 * text_test.c — flux_to_string keeps a value's whole text, however long
 * (KI-352). It used to build the text in a buffer of 4096 bytes.
 */

#include "flux_test.h"

enum { SOME = 1, LEFT = 2, RIGHT = 3, CONS = 4 };

/* An ADT value { ctor_tag, field_count, fields[] } that owns its fields. */
static int64_t make_adt(int32_t ctor_tag, int32_t count, const int64_t *fields) {
    void *mem = flux_gc_alloc_header((uint32_t)(8 + 8 * count), (uint8_t)count, FLUX_OBJ_ADT);
    int32_t *hdr = (int32_t *)mem;
    hdr[0] = ctor_tag;
    hdr[1] = count;
    memcpy((char *)mem + 8, fields, (size_t)count * sizeof(int64_t));
    return flux_tag_ptr(mem);
}

static int64_t make_tuple(int32_t count, const int64_t *fields) {
    void *mem = flux_gc_alloc_header((uint32_t)(8 + 8 * count), (uint8_t)count, FLUX_OBJ_TUPLE);
    *(uint8_t *)mem = FLUX_OBJ_TUPLE;
    ((int32_t *)mem)[1] = count;
    memcpy((char *)mem + 8, fields, (size_t)count * sizeof(int64_t));
    return flux_tag_ptr(mem);
}

/* `map` with one more entry. Takes all three: flux_hamt_set only borrows. */
static int64_t put(int64_t map, int64_t key, int64_t value) {
    int64_t next = flux_hamt_set(map, key, value);
    flux_drop(map);
    flux_drop(key);
    flux_drop(value);
    return next;
}

/* `len` copies of `x`. */
static int64_t xs(uint32_t len) {
    char *data = (char *)malloc(len + 1);
    memset(data, 'x', len);
    int64_t s = flux_string_new(data, len);
    free(data);
    return s;
}

/* Releases `value` once its text is seen to be `before`, `len` copies of
 * `x`, then `after`. */
static void check_wraps(int64_t value, const char *before, uint32_t len, const char *after) {
    size_t b = strlen(before), a = strlen(after);
    int64_t text = flux_to_string(value);
    const char *data = flux_string_data(text);
    ASSERT_EQ_I64(flux_string_len(text), b + len + a);
    if (flux_string_len(text) == b + len + a) {
        ASSERT_TRUE(memcmp(data, before, b) == 0);
        ASSERT_TRUE(memcmp(data + b + len, after, a) == 0);
        size_t kept = 0;
        while (kept < len && data[b + kept] == 'x') kept++;
        ASSERT_EQ_I64(kept, len);
    }
    flux_drop(text);
    flux_drop(value);
}

TEST(a_string_of_any_length_inside_a_value) {
    const uint32_t lengths[] = {0,    1,    63,   64,   65,   4070, 4080, 4085,  4086,
                                4087, 4088, 4090, 4094, 4095, 4096, 4097, 100000};
    for (size_t i = 0; i < sizeof(lengths) / sizeof(lengths[0]); i++) {
        uint32_t len = lengths[i];
        int64_t s = xs(len);
        check_wraps(make_adt(SOME, 1, &s), "Some(\"", len, "\")");
        s = xs(len);
        check_wraps(make_adt(LEFT, 1, &s), "Left(\"", len, "\")");
        s = xs(len);
        check_wraps(make_adt(RIGHT, 1, &s), "Right(\"", len, "\")");
        int64_t cell[] = {xs(len), FLUX_EMPTY_LIST};
        check_wraps(make_adt(CONS, 2, cell), "[\"", len, "\"]");
        s = xs(len);
        check_wraps(flux_array_new(&s, 1), "[|\"", len, "\"|]");
        s = xs(len);
        check_wraps(make_tuple(1, &s), "(\"", len, "\",)");
        int64_t map = put(flux_hamt_empty(), flux_string_new("k", 1), xs(len));
        check_wraps(map, "{\"k\": \"", len, "\"}");
    }
}

/* The text of `value`, a sequence of 0 to `count - 1`, is what snprintf
 * writes for it. */
static void check_sequence(int64_t value, int count, const char *open, const char *close) {
    char *want = (char *)malloc((size_t)count * 12 + 16);
    int n = sprintf(want, "%s", open);
    for (int i = 0; i < count; i++) n += sprintf(want + n, i ? ", %d" : "%d", i);
    sprintf(want + n, "%s", close);
    int64_t text = flux_to_string(value);
    ASSERT_STR(text, want);
    flux_drop(text);
    flux_drop(value);
    free(want);
}

TEST(a_long_list) {
    const int counts[] = {1, 2, 850, 1000, 1500, 20000};
    for (size_t c = 0; c < sizeof(counts) / sizeof(counts[0]); c++) {
        int64_t list = FLUX_EMPTY_LIST;
        for (int i = counts[c] - 1; i >= 0; i--) {
            int64_t cell[] = {flux_make_int(i), list};
            list = make_adt(CONS, 2, cell);
        }
        check_sequence(list, counts[c], "[", "]");
    }
}

TEST(a_long_array) {
    enum { COUNT = 20000 };
    int64_t *elems = (int64_t *)malloc(COUNT * sizeof(int64_t));
    for (int i = 0; i < COUNT; i++) elems[i] = flux_make_int(i);
    check_sequence(flux_array_new(elems, COUNT), COUNT, "[|", "|]");
    free(elems);
}

TEST(a_long_tuple) {
    int64_t fields[200];
    const uint32_t each = 100;
    for (int i = 0; i < 200; i++) fields[i] = xs(each);
    int64_t tuple = make_tuple(200, fields);
    int64_t text = flux_to_string(tuple);
    /* Quotes around each, ", " between, and the brackets. */
    ASSERT_EQ_I64(flux_string_len(text), 200 * (each + 2) + 199 * 2 + 2);
    flux_drop(text);
    flux_drop(tuple);
}

/* Keys sort by their text, so 10 comes before 2, and a string's quote puts
 * it before any Int. */
TEST(a_map_in_key_order) {
    int64_t map = flux_hamt_empty();
    const int64_t keys[] = {2, 10, 1};
    for (int i = 0; i < 3; i++) {
        map = put(map, flux_make_int(keys[i]), flux_make_int(i));
    }
    map = put(map, flux_string_new("z", 1), FLUX_TRUE);
    map = put(map, flux_string_new("a", 1), FLUX_NONE);
    int64_t text = flux_to_string(map);
    ASSERT_STR(text, "{\"a\": None, \"z\": true, 1: 2, 10: 1, 2: 0}");
    flux_drop(text);
    flux_drop(map);
}

TEST(a_deeply_nested_value) {
    enum { DEPTH = 5000 };
    int64_t value = flux_make_int(7);
    for (int i = 0; i < DEPTH; i++) value = make_adt(SOME, 1, &value);
    int64_t text = flux_to_string(value);
    ASSERT_EQ_I64(flux_string_len(text), DEPTH * 6 + 1);
    ASSERT_TRUE(memcmp(flux_string_data(text), "Some(Some(", 10) == 0);
    flux_drop(text);
    flux_drop(value);
}

TEST(small_values_read_as_before) {
    int64_t pair[] = {flux_make_int(1), flux_string_new("b", 1)};
    int64_t tuple = make_tuple(2, pair);
    int64_t empty = flux_array_new(NULL, 0);
    int64_t map = flux_hamt_empty();
    int64_t texts[] = {flux_to_string(tuple), flux_to_string(empty), flux_to_string(map),
                       flux_to_string(FLUX_NONE), flux_to_string(FLUX_EMPTY_LIST)};
    const char *want[] = {"(1, \"b\")", "[||]", "{}", "None", "[]"};
    for (int i = 0; i < 5; i++) {
        ASSERT_STR(texts[i], want[i]);
        flux_drop(texts[i]);
    }
    flux_drop(tuple);
    flux_drop(empty);
    flux_drop(map);
}

FLUX_TESTS_BEGIN
    CASE(a_string_of_any_length_inside_a_value)
    CASE(a_long_list)
    CASE(a_long_array)
    CASE(a_long_tuple)
    CASE(a_map_in_key_order)
    CASE(a_deeply_nested_value)
    CASE(small_values_read_as_before)
FLUX_TESTS_END
