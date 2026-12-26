/*
 * string.c — Flux string helpers.
 *
 * FluxString layout (heap-allocated via flux_gc_alloc):
 *   struct { uint32_t len; char data[]; }
 *
 * Strings are immutable.  All operations return new string values.
 * The pointer-tagged i64 representation uses the heap pointer directly
 * (LSB=0, value >= 16) to the FluxString struct payload.
 */

#include "flux_rt.h"
#include <ctype.h>
#include <float.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>

/* ── FluxString layout ──────────────────────────────────────────────── */

typedef struct {
    uint8_t  obj_tag;    /* FLUX_OBJ_STRING */
    uint8_t  _pad[3];
    uint32_t len;
    char     data[];
} FluxString;

/* ── Helpers ────────────────────────────────────────────────────────── */

static FluxString *string_ptr(int64_t val) {
    void *ptr = flux_untag_ptr(val);
    return (FluxString *)ptr;
}

/* ── Public API ─────────────────────────────────────────────────────── */

int64_t flux_string_new(const char *data, uint32_t len) {
    uint32_t alloc_size = (uint32_t)(sizeof(FluxString) + len);
    void *mem = flux_gc_alloc_header(alloc_size, 0, FLUX_OBJ_STRING);
    FluxString *s = (FluxString *)mem;
    s->obj_tag = FLUX_OBJ_STRING;
    s->len = len;
    if (len > 0 && data) {
        memcpy(s->data, data, len);
    }
    return flux_tag_ptr(mem);
}

const char *flux_string_data(int64_t val) {
    FluxString *s = string_ptr(val);
    if (!s) return "";
    return s->data;
}

uint32_t flux_string_len(int64_t val) {
    FluxString *s = string_ptr(val);
    if (!s) return 0;
    return s->len;
}

int64_t flux_string_length(int64_t val) {
    return flux_tag_int((int64_t)flux_string_len(val));
}

int64_t flux_string_concat(int64_t a, int64_t b) {
    FluxString *sa = string_ptr(a);
    FluxString *sb = string_ptr(b);
    if (!sa && !sb) return flux_string_new("", 0);
    /* An argument returned as it is is counted once more for the caller,
     * which was only lending it. */
    if (!sa) {
        flux_dup(b);
        return b;
    }
    if (!sb) {
        flux_dup(a);
        return a;
    }

    uint32_t new_len = sa->len + sb->len;
    uint32_t alloc_size = (uint32_t)(sizeof(FluxString) + new_len);
    void *mem = flux_gc_alloc_header(alloc_size, 0, FLUX_OBJ_STRING);
    FluxString *result = (FluxString *)mem;
    result->obj_tag = FLUX_OBJ_STRING;
    result->len = new_len;
    memcpy(result->data, sa->data, sa->len);
    memcpy(result->data + sa->len, sb->data, sb->len);
    return flux_tag_ptr(mem);
}

int64_t flux_string_slice(int64_t s, int64_t start_val, int64_t end_val) {
    FluxString *str = string_ptr(s);
    if (!str) return flux_string_new("", 0);

    int64_t start = flux_untag_int(start_val);
    int64_t end   = flux_untag_int(end_val);

    /* Clamp bounds. */
    if (start < 0) start = 0;
    if (end < 0) end = 0;
    if ((uint32_t)start > str->len) start = str->len;
    if ((uint32_t)end > str->len) end = str->len;
    if (start >= end) return flux_string_new("", 0);

    uint32_t slice_len = (uint32_t)(end - start);
    return flux_string_new(str->data + start, slice_len);
}

int64_t flux_int_to_string(int64_t n) {
    int64_t raw = flux_untag_int(n);
    char buf[32];
    int len = snprintf(buf, sizeof(buf), "%lld", (long long)raw);
    if (len < 0) len = 0;
    return flux_string_new(buf, (uint32_t)len);
}

int64_t flux_float_to_string(int64_t f) {
    return flux_double_to_string(flux_unbox_float(f));
}

/* Whether `digits` (`count` of them, the first before the point) times
 * 10^exp reads back as `d`. */
static int flux_digits_read_back(const char *digits, int count, int exp, double d) {
    char buf[40];
    snprintf(buf, sizeof(buf), "%c.%.*se%d", digits[0], count - 1, digits + 1, exp);
    return strtod(buf, NULL) == d;
}

/* The next number up with as many digits: 1999 becomes 2000, 999 gives
 * 100 with the exponent one higher. */
static void flux_digits_step_up(char *digits, int count, int *exp) {
    int i = count - 1;
    while (i >= 0 && digits[i] == '9') digits[i--] = '0';
    if (i >= 0) {
        digits[i]++;
    } else {
        digits[0] = '1';
        (*exp)++;
    }
}

/* Whether `d` lies exactly halfway between `digits` and the next number up,
 * where printf has taken the even one, `digits`. */
static int flux_digits_tie_below(const char *digits, int count, double d) {
    /* One digit more settles nearly every value. */
    char exact[800];
    snprintf(exact, sizeof(exact), "%.*e", count, d);
    if (exact[1 + count] != '5') return 0;
    /* The whole value: no double needs more than 767 digits. */
    snprintf(exact, sizeof(exact), "%.*e", 767, d);
    if (exact[0] != digits[0]) return 0;
    if (memcmp(exact + 2, digits + 1, (size_t)(count - 1)) != 0) return 0;
    const char *rest = exact + 2 + (count - 1);
    if (*rest++ != '5') return 0;
    while (*rest == '0') rest++;
    return *rest == 'e';
}

/* The fewest digits that read back as `d`, which is finite and positive,
 * into `digits`. Returns how many, and the first one's power of ten. */
static int flux_shortest_digits(double d, char digits[18], int *exp) {
    /* Any normal double that has a form of 15 digits or fewer shows it when
     * rounded to 15, so only a subnormal has to start from one digit. */
    int count = d < DBL_MIN ? 1 : 15;
    for (;; count++) {
        char buf[32];
        snprintf(buf, sizeof(buf), "%.*e", count - 1, d);
        digits[0] = buf[0];
        memcpy(digits + 1, buf + 2, (size_t)(count - 1));
        *exp = atoi(strchr(buf, 'e') + 1);
        int found = flux_digits_read_back(digits, count, *exp, d);
        if (found && !flux_digits_tie_below(digits, count, d)) break;
        /* The next number up is the answer where it reads back too and is as
         * near, as Rust rounds a tie up, or where only it reads back: at a
         * power of two the doubles below are closer together than the ones
         * above, so the nearest decimal can miss. */
        char up[18];
        int up_exp = *exp;
        memcpy(up, digits, (size_t)count);
        flux_digits_step_up(up, count, &up_exp);
        if (flux_digits_read_back(up, count, up_exp, d)) {
            memcpy(digits, up, (size_t)count);
            *exp = up_exp;
            break;
        }
        if (found) break;
    }
    while (count > 1 && digits[count - 1] == '0') count--;
    return count;
}

/* @KI-265: `d` as the VM prints it, with the fewest digits that read back as
 * the same double and never an exponent. `out` holds
 * FLUX_DOUBLE_TEXT_MAX bytes and isn't terminated; returns the length. */
int flux_format_double(double d, char *out) {
    if (isnan(d)) { memcpy(out, "NaN", 3); return 3; }
    int n = 0;
    if (signbit(d)) { out[n++] = '-'; d = -d; }
    if (isinf(d)) { memcpy(out + n, "inf", 3); return n + 3; }
    if (d == 0) { out[n++] = '0'; return n; }

    char digits[18];
    int exp;
    int count = flux_shortest_digits(d, digits, &exp);
    if (exp < 0) {
        out[n++] = '0';
        out[n++] = '.';
        for (int i = -1; i > exp; i--) out[n++] = '0';
    }
    for (int i = 0; i < count || i <= exp; i++) {
        if (i > 0 && i == exp + 1) out[n++] = '.';
        out[n++] = i < count ? digits[i] : '0';
    }
    return n;
}

static void flux_text_reserve(FluxTextBuf *buf, size_t extra) {
    if (buf->len + extra <= buf->cap) return;
    size_t next = buf->cap == 0 ? 64 : buf->cap * 2;
    while (next < buf->len + extra) next *= 2;
    char *data = (char *)realloc(buf->data, next);
    if (!data) {
        fprintf(stderr, "text buffer out of memory\n");
        abort();
    }
    buf->data = data;
    buf->cap = next;
}

void flux_text_byte(FluxTextBuf *buf, char c) {
    flux_text_reserve(buf, 1);
    buf->data[buf->len++] = c;
}

void flux_text_mem(FluxTextBuf *buf, const char *data, size_t len) {
    if (len == 0) return;
    flux_text_reserve(buf, len);
    memcpy(buf->data + buf->len, data, len);
    buf->len += len;
}

void flux_text_cstr(FluxTextBuf *buf, const char *text) {
    flux_text_mem(buf, text, strlen(text));
}

void flux_text_double(FluxTextBuf *buf, double d) {
    flux_text_reserve(buf, FLUX_DOUBLE_TEXT_MAX);
    buf->len += (size_t)flux_format_double(d, buf->data + buf->len);
}

/* The text as a Flux string. Frees the buffer. */
int64_t flux_text_finish(FluxTextBuf *buf) {
    int64_t text = flux_string_new(buf->data, (uint32_t)buf->len);
    free(buf->data);
    *buf = (FluxTextBuf){0};
    return text;
}

int64_t flux_double_to_string(double d) {
    char buf[FLUX_DOUBLE_TEXT_MAX];
    return flux_string_new(buf, (uint32_t)flux_format_double(d, buf));
}

static int64_t flux_parse_int_error(int64_t s) {
    int64_t before = flux_string_new("parse_int: could not parse '", 28);
    int64_t after = flux_string_new("' as Int", 8);
    int64_t start = flux_string_concat(before, s);
    int64_t msg = flux_string_concat(start, after);
    flux_drop(before);
    flux_drop(after);
    flux_drop(start);
    flux_panic(msg);
    return flux_tag_int(0); /* unreachable */
}

/* @KI-349: a sign and digits with whitespace around them, within 64 bits, as
 * on the VM. Anything else stops the program: the caller reads what comes
 * back as an Int, so there is no word that could say it failed. */
int64_t flux_string_to_int(int64_t s) {
    const char *p = flux_string_data(s);
    const char *end = p + flux_string_len(s);
    while (p < end && isspace((unsigned char)*p)) p++;
    while (p < end && isspace((unsigned char)end[-1])) end--;

    int negative = p < end && *p == '-';
    if (p < end && (*p == '-' || *p == '+')) p++;
    if (p == end) return flux_parse_int_error(s);

    uint64_t limit = (uint64_t)INT64_MAX + (uint64_t)negative;
    uint64_t value = 0;
    for (; p < end; p++) {
        if (*p < '0' || *p > '9') return flux_parse_int_error(s);
        uint64_t digit = (uint64_t)(*p - '0');
        if (value > (limit - digit) / 10) return flux_parse_int_error(s);
        value = value * 10 + digit;
    }
    return flux_make_int((int64_t)(negative ? 0 - value : value));
}

int flux_string_eq(int64_t a, int64_t b) {
    FluxString *sa = string_ptr(a);
    FluxString *sb = string_ptr(b);
    if (sa == sb) return 1;
    if (!sa || !sb) return 0;
    if (sa->len != sb->len) return 0;
    return memcmp(sa->data, sb->data, sa->len) == 0;
}
