/*
 * array.c — Flux array primitives.
 *
 * FluxArray layout (heap-allocated via flux_gc_alloc):
 *   struct { uint32_t len; uint32_t capacity; int64_t elements[]; }
 *
 * Arrays are persistent (immutable from the Flux perspective). An operation
 * that changes one writes into it when it holds the only reference, and into
 * a copy otherwise (KI-261). Slots from `len` up to `capacity` hold nothing:
 * everything that walks an array, rc.c included, stops at `len`.
 * All values are pointer-tagged i64.
 */

#include "flux_rt.h"
#include <stdlib.h>
#include <string.h>
#include <stdio.h>

/* ── FluxArray layout ───────────────────────────────────────────────── */

typedef struct {
    uint8_t  obj_tag;    /* FLUX_OBJ_ARRAY */
    uint8_t  _pad[3];
    uint32_t len;
    uint32_t capacity;
    uint32_t _pad2;
    int64_t  elements[];
} FluxArray;

/* ── Helpers ────────────────────────────────────────────────────────── */

static FluxArray *array_ptr(int64_t val) {
    if (!flux_is_ptr(val)) return NULL;
    void *ptr = flux_untag_ptr(val);
    if (!ptr || flux_obj_tag(ptr) != FLUX_OBJ_ARRAY) return NULL;
    return (FluxArray *)ptr;
}

static int64_t array_tag(FluxArray *arr) {
    return flux_tag_ptr(arr);
}

static FluxArray *alloc_array(uint32_t capacity) {
    uint32_t size = (uint32_t)(sizeof(FluxArray) + capacity * sizeof(int64_t));
    /* No scan_fsize: rc.c walks an array's elements by `len`, which a header
     * byte could not hold. */
    FluxArray *arr = (FluxArray *)flux_gc_alloc_header(size, 0, FLUX_OBJ_ARRAY);
    arr->obj_tag = FLUX_OBJ_ARRAY;
    arr->len = 0;
    arr->capacity = capacity;
    return arr;
}

static int64_t primop_type_error(const char *primop, uint32_t primop_len,
                                 const char *expected, uint32_t expected_len,
                                 int64_t actual) {
    int64_t prefix = flux_string_new("primop ", 7);
    int64_t primop_name = flux_string_new(primop, primop_len);
    int64_t expected_prefix = flux_string_new(" expected ", 10);
    int64_t expected_name = flux_string_new(expected, expected_len);
    int64_t got_prefix = flux_string_new(", got ", 6);
    int64_t actual_name = flux_type_of(actual);
    int64_t message =
        flux_string_concat(
            flux_string_concat(
                flux_string_concat(
                    flux_string_concat(
                        flux_string_concat(prefix, primop_name),
                        expected_prefix),
                    expected_name),
                got_prefix),
            actual_name);
    flux_panic(message);
    return FLUX_NONE;
}

/* ── Public API ─────────────────────────────────────────────────────── */

int64_t flux_array_new(int64_t *elements, int32_t len) {
    FluxArray *arr = alloc_array((uint32_t)len);
    arr->len = (uint32_t)len;
    if (len > 0 && elements) {
        memcpy(arr->elements, elements, (size_t)len * sizeof(int64_t));
    }
    return array_tag(arr);
}

int64_t flux_array_len(int64_t arr_val) {
    FluxArray *arr = array_ptr(arr_val);
    if (!arr) {
        return primop_type_error("array_len", 9, "Array", 5, arr_val);
    }
    return flux_tag_int((int64_t)arr->len);
}

/* Raw element access for runtime internals: returns the element itself, or
 * FLUX_NONE when out of bounds. Callers inside the runtime (effects.c,
 * json.c, tcp.c) index arrays they built themselves and want the value, not
 * an Option — wrapping here would make them unwrap on every access. */
int64_t flux_array_at(int64_t arr_val, int64_t index_val) {
    FluxArray *arr = array_ptr(arr_val);
    if (!arr) return flux_make_none();
    int64_t idx = flux_untag_int(index_val);
    if (idx < 0 || (uint32_t)idx >= arr->len) return flux_make_none();
    return arr->elements[idx];
}

/* The Flux-facing `Array.get`, declared `-> Option<a>`.
 *
 * The hit must be wrapped: returning the bare element made every Option
 * combinator read a present value as absent, and pattern-matching the result
 * dereferenced a tagged int as an ADT pointer (a segfault on native). */
int64_t flux_array_get(int64_t arr_val, int64_t index_val) {
    FluxArray *arr = array_ptr(arr_val);
    if (!arr) return flux_make_none();
    int64_t idx = flux_untag_int(index_val);
    if (idx < 0 || (uint32_t)idx >= arr->len) return flux_make_none();
    /* The array was only lent, and may be released right after. */
    flux_dup(arr->elements[idx]);
    return flux_wrap_some(arr->elements[idx]);
}

/* `Array.get_or` (KI-261): the element itself, or `otherwise`. All three
 * arguments are lent, so the caller gets a reference of its own. */
int64_t flux_array_get_or(int64_t arr_val, int64_t index_val, int64_t otherwise) {
    FluxArray *arr = array_ptr(arr_val);
    int64_t idx = flux_untag_int(index_val);
    int64_t found = arr && idx >= 0 && idx < (int64_t)arr->len ? arr->elements[idx] : otherwise;
    flux_dup(found);
    return found;
}

/* @KI-261: `set`, `push` and `concat` take the array they change, and `set`
 * and `push` the value they store (`CorePrimOp::takes_arg`). An array with
 * any other reference, or one a thread shares, is copied: the copy counts
 * each element it shares with the old array, which gives up one reference. */

/* A full array grows to twice its length, so a loop that appends to it
 * copies each element a constant number of times. */
static uint32_t grown_capacity(uint32_t len, uint32_t needed) {
    const uint32_t max = (uint32_t)((UINT32_MAX - sizeof(FluxArray)) / sizeof(int64_t));
    uint32_t doubled = len > max / 2 ? max : len * 2;
    if (doubled < 4) doubled = 4;
    return doubled > needed ? doubled : needed;
}

/* Moves the elements of `arr`, which has no other reference, into a block
 * with room for `needed`, and frees the old block. */
static FluxArray *grow_unique(FluxArray *arr, uint32_t needed) {
    FluxArray *grown = alloc_array(grown_capacity(arr->len, needed));
    grown->len = arr->len;
    memcpy(grown->elements, arr->elements, arr->len * sizeof(int64_t));
    flux_free_shell(array_tag(arr));
    return grown;
}

/* A copy of `arr` with room for `capacity` elements. Gives up the reference
 * to `arr`. */
static FluxArray *copy_shared(FluxArray *arr, uint32_t capacity) {
    FluxArray *copy = alloc_array(capacity);
    copy->len = arr->len;
    memcpy(copy->elements, arr->elements, arr->len * sizeof(int64_t));
    flux_dup_range(copy->elements, copy->len);
    flux_drop(array_tag(arr));
    return copy;
}

int64_t flux_array_set(int64_t arr_val, int64_t index_val, int64_t value) {
    FluxArray *arr = array_ptr(arr_val);
    int64_t idx = flux_untag_int(index_val);
    int64_t len = arr ? (int64_t)arr->len : 0;
    if (idx < 0 || idx >= len) {
        /* @KI-267: the VM stops here too, with the same message. The array and
         * the value are this call's own, and a caught panic goes on running. */
        flux_drop(value);
        flux_drop(arr_val);
        flux_runtime_error("array_set: index %lld out of bounds for length %lld",
                           (long long)idx, (long long)len);
    }
    if (!flux_rc_is_unique(arr_val)) arr = copy_shared(arr, arr->len);
    int64_t old = arr->elements[idx];
    arr->elements[idx] = value;
    flux_drop(old);
    return array_tag(arr);
}

int64_t flux_array_push(int64_t arr_val, int64_t value) {
    FluxArray *arr = array_ptr(arr_val);
    if (!arr) {
        flux_drop(arr_val);
        arr = alloc_array(grown_capacity(0, 1));
    } else if (!flux_rc_is_unique(arr_val)) {
        arr = copy_shared(arr, grown_capacity(arr->len, arr->len + 1));
    } else if (arr->len == arr->capacity) {
        arr = grow_unique(arr, arr->len + 1);
    }
    arr->elements[arr->len++] = value;
    return array_tag(arr);
}

/* `b_val` is lent: `concat(a, a)` passes one array twice, and then the
 * reference the caller keeps for the right side makes the left side shared. */
int64_t flux_array_concat(int64_t a_val, int64_t b_val) {
    FluxArray *a = array_ptr(a_val);
    FluxArray *b = array_ptr(b_val);
    uint32_t b_len = b ? b->len : 0;
    if (!a) {
        flux_drop(a_val);
        a = alloc_array(b_len);
    } else if (!flux_rc_is_unique(a_val)) {
        a = copy_shared(a, a->len + b_len);
    } else if (a->capacity - a->len < b_len) {
        a = grow_unique(a, a->len + b_len);
    }
    if (b_len > 0) {
        memcpy(a->elements + a->len, b->elements, b_len * sizeof(int64_t));
        flux_dup_range(a->elements + a->len, b_len);
        a->len += b_len;
    }
    return array_tag(a);
}

int64_t flux_array_slice(int64_t arr_val, int64_t start_val, int64_t end_val) {
    FluxArray *arr = array_ptr(arr_val);
    if (!arr) return flux_array_new(NULL, 0);
    int64_t start = flux_untag_int(start_val);
    int64_t end = flux_untag_int(end_val);
    if (start < 0) start = 0;
    if (end < 0) end = 0;
    if ((uint32_t)start > arr->len) start = arr->len;
    if ((uint32_t)end > arr->len) end = arr->len;
    if (start >= end) return flux_array_new(NULL, 0);
    uint32_t slice_len = (uint32_t)(end - start);
    flux_dup_range(arr->elements + start, slice_len);
    return flux_array_new(arr->elements + start, (int32_t)slice_len);
}
