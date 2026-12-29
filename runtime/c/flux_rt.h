/*
 * flux_rt.h — Flux minimal C runtime for the core_to_llvm backend.
 *
 * This runtime provides only what cannot be expressed as pure LLVM IR:
 * GC allocation, I/O, string helpers, HAMT persistent maps, and effect
 * handler continuations.  Arithmetic, closures, ADTs, and pattern matching
 * are emitted as inline LLVM IR by the codegen and are NOT part of this
 * runtime.
 *
 * Pointer-tagged value encoding (Phase 9, Proposal 0124):
 *   bit 0 = 1  →  tagged integer: 63-bit signed (val >> 1)
 *   bit 0 = 0  →  heap pointer (8-byte aligned) or sentinel
 *
 * Sentinel values (even, < FLUX_MIN_PTR):
 *   0  = None
 *   2  = false
 *   4  = true
 *   6  = EmptyList
 *   8  = Uninit
 *   10 = YieldSentinel
 *   12 = Unit
 *
 * Floats are heap-boxed: pointer to { FluxHeader, double }. An Int outside
 * 63 bits is too: { FluxHeader, int64_t } (see flux_make_int).
 */

#ifndef FLUX_RT_H
#define FLUX_RT_H

#include <stdint.h>
#include <stddef.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ── Pointer-tag sentinel values ───────────────────────────────────── */

#define FLUX_NONE              ((int64_t)0)
#define FLUX_FALSE             ((int64_t)2)
#define FLUX_TRUE              ((int64_t)4)
#define FLUX_EMPTY_LIST        ((int64_t)6)
#define FLUX_UNINIT            ((int64_t)8)
#define FLUX_YIELD_SENTINEL    ((int64_t)10)
/* @KI-307: unit's own value, so it isn't Option's `None`. FLUX_MIN_PTR moved
 * from 12 to 16 to make room; a heap pointer is far above either. */
#define FLUX_UNIT              ((int64_t)12)
/* @KI-258: what a final yield unwinds with in place of the sentinel, so a
 * frame tells it apart from the value it compares with no call: no value is
 * 26, as none is 10 (an odd tagged Int, a constant below, or an 8-byte
 * aligned pointer of FLUX_MIN_PTR or more). */
#define FLUX_YIELD_FINAL       ((int64_t)26)
#define FLUX_MIN_PTR           ((uint64_t)16)

/* ── Inline pointer-tag helpers ────────────────────────────────────── */

static inline int flux_is_ptr(int64_t val) {
    return !(val & 1) && (uint64_t)val >= FLUX_MIN_PTR;
}

/* Pointer tagging is zero-cost: heap pointers are naturally even. */
static inline int64_t flux_tag_ptr(void *ptr) {
    return (int64_t)(uintptr_t)ptr;
}

static inline void *flux_untag_ptr(int64_t val) {
    return (void *)(uintptr_t)val;
}

/* ── Heap object type tags ──────────────────────────────────────────── */
/*
 * Every heap object's FluxHeader carries a uint8_t type tag, so that
 * flux_print and the rest of the runtime can tell the object kind.
 */

/* Tags are chosen to not collide with ADT constructor tags (0-255). */
#define FLUX_OBJ_STRING   0xF1
#define FLUX_OBJ_ADT      0xF2
#define FLUX_OBJ_TUPLE    0xF3
#define FLUX_OBJ_ARRAY    0xF4
#define FLUX_OBJ_CLOSURE  0xF5
#define FLUX_OBJ_BIGINT   0xF6
#define FLUX_OBJ_EVIDENCE 0xF7
#define FLUX_OBJ_FLOAT    0xF8
#define FLUX_OBJ_THUNK    0xF9
#define FLUX_OBJ_MAP      0xFA
/* @KI-236: a parameterized handler's state, one scanned field that the
 * evidence entries of the handle and of every handle inside it share. */
#define FLUX_OBJ_CELL     0xFB

static inline uint8_t flux_obj_tag(void *ptr) {
    /* Read obj_tag from the FluxHeader at ptr - 8.
     * Layout: { i32 refcount, u8 scan_fsize, u8 obj_tag, u8 progress, u8 size_class }
     * obj_tag is at offset 5 within the header. */
    return *((uint8_t *)ptr - 3);
}

void *flux_gc_alloc_header(uint32_t payload_size, uint8_t scan_fsize, uint8_t obj_tag);
/* As flux_gc_alloc_header, but the payload isn't zeroed: the caller writes
 * every word (rc.c). */
void *flux_gc_alloc_filled(uint32_t payload_size, uint8_t scan_fsize, uint8_t obj_tag);

/* ── Ints ───────────────────────────────────────────────────────────── */

/* 63-bit signed integer range (±4.6 quintillion). */
#define FLUX_MAX_INLINE_INT  ((int64_t)((1LL << 62) - 1))
#define FLUX_MIN_INLINE_INT  ((int64_t)(-(1LL << 62)))

/* @KI-039: an Int outside 63 bits is a BIGINT box, { FluxHeader, int64_t },
 * and one inside is always inline, so a box never holds an Int that fits.
 * flux_make_int makes either form; flux_tag_int is only for an Int known to
 * fit, such as a length or an id, and cuts any other. */
static inline int flux_is_bigint(int64_t val) {
    return flux_is_ptr(val) && flux_obj_tag(flux_untag_ptr(val)) == FLUX_OBJ_BIGINT;
}

static inline int flux_is_int(int64_t val) {
    return (val & 1) || flux_is_bigint(val);
}

static inline int64_t flux_tag_int(int64_t raw) {
    /* Shifted unsigned: a left shift of a negative signed value is undefined
     * in C (UBSan reports it, 0190 S15); the bits are the same. */
    return (int64_t)(((uint64_t)raw << 1) | 1);
}

static inline int64_t flux_untag_int(int64_t val) {
    if (val & 1) return val >> 1;  /* arithmetic right shift — sign-extends */
    if (flux_is_bigint(val)) {
        int64_t raw;
        memcpy(&raw, flux_untag_ptr(val), sizeof(raw));
        return raw;
    }
    return val >> 1;
}

/* The Int for `raw`: inline when it fits 63 bits, else a new box. */
static inline int64_t flux_make_int(int64_t raw) {
    if (raw >= FLUX_MIN_INLINE_INT && raw <= FLUX_MAX_INLINE_INT) return flux_tag_int(raw);
    void *mem = flux_gc_alloc_header(sizeof(raw), 0, FLUX_OBJ_BIGINT);
    memcpy(mem, &raw, sizeof(raw));
    return flux_tag_ptr(mem);
}

/* @KI-219: Int wraps on every backend (src/shared/int_arith.rs), but a
 * signed overflow is undefined in C, and so is INT64_MIN / -1. These
 * compute in uint64_t, which wraps by definition, and give a divisor of -1
 * its wrapped answer instead of dividing. */
static inline int64_t flux_int_add(int64_t a, int64_t b) {
    return (int64_t)((uint64_t)a + (uint64_t)b);
}

static inline int64_t flux_int_sub(int64_t a, int64_t b) {
    return (int64_t)((uint64_t)a - (uint64_t)b);
}

static inline int64_t flux_int_mul(int64_t a, int64_t b) {
    return (int64_t)((uint64_t)a * (uint64_t)b);
}

static inline int64_t flux_int_neg(int64_t a) {
    return (int64_t)(0 - (uint64_t)a);
}

static inline int64_t flux_int_abs(int64_t a) {
    return a < 0 ? flux_int_neg(a) : a;
}

/* The divisor must not be 0; callers report that themselves. */
static inline int64_t flux_int_div(int64_t a, int64_t b) {
    return b == -1 ? flux_int_neg(a) : a / b;
}

static inline int64_t flux_int_rem(int64_t a, int64_t b) {
    return b == -1 ? 0 : a % b;
}

/* Booleans */
static inline int64_t flux_make_bool(int b) {
    return b ? FLUX_TRUE : FLUX_FALSE;
}

/* None / EmptyList */
static inline int64_t flux_make_none(void) { return FLUX_NONE; }
static inline int64_t flux_make_empty_list(void) { return FLUX_EMPTY_LIST; }

/* Float boxing — floats are heap-allocated { FluxHeader, double }. */
static inline int64_t flux_box_float(double f) {
    /* @KI-254: every word is written below. */
    void *mem = flux_gc_alloc_filled(sizeof(double), 0, FLUX_OBJ_FLOAT);
    memcpy(mem, &f, sizeof(double));
    return flux_tag_ptr(mem);
}

static inline double flux_unbox_float(int64_t val) {
    double f;
    memcpy(&f, flux_untag_ptr(val), sizeof(double));
    return f;
}

/* An ADT's payload starts with { i32 tag, u16 count, u16 raw } and holds
 * `count` fields. The last `raw` of them are a Float's f64 bits, not values
 * (proposal 0210 S2), so the header scans only the first `count - raw`. */
static inline int32_t flux_adt_count(const void *payload) {
    return (int32_t)(((const uint32_t *)payload)[1] & 0xFFFFu);
}

static inline int32_t flux_adt_raw(const void *payload) {
    return (int32_t)(((const uint32_t *)payload)[1] >> 16);
}

static inline void flux_adt_set_counts(void *payload, int32_t count, int32_t raw) {
    ((uint32_t *)payload)[1] = ((uint32_t)count & 0xFFFFu) | ((uint32_t)raw << 16);
}

static inline int flux_adt_field_is_raw(const void *payload, int32_t i) {
    return i >= flux_adt_count(payload) - flux_adt_raw(payload);
}

static inline double flux_raw_float(int64_t bits) {
    double f;
    memcpy(&f, &bits, sizeof(double));
    return f;
}

/* Thunk detection — thunks are heap pointers with FLUX_OBJ_THUNK tag. */
static inline int flux_is_thunk(int64_t val) {
    return flux_is_ptr(val) && flux_obj_tag(flux_untag_ptr(val)) == FLUX_OBJ_THUNK;
}

/* Thunk tag/untag are the same as pointer tag/untag. */
static inline int64_t flux_tag_thunk(void *ptr) { return flux_tag_ptr(ptr); }
static inline void *flux_untag_thunk(int64_t val) { return flux_untag_ptr(val); }

/* Float detection — floats are heap-boxed pointers with FLUX_OBJ_FLOAT tag. */
static inline int flux_val_is_float(int64_t val) {
    return flux_is_ptr(val) && flux_obj_tag(flux_untag_ptr(val)) == FLUX_OBJ_FLOAT;
}

/* ── Allocation & Reference Counting (Aether RC) ──────────────────── */
/*
 * Every heap object has an 8-byte FluxHeader at (payload - 8):
 *   { int32_t refcount, uint8_t scan_fsize, uint8_t obj_tag, uint8_t progress,
 *     uint8_t size_class }
 *
 * flux_gc_alloc_header: allocate with explicit scan_fsize and obj_tag
 * flux_gc_alloc: backward-compatible (scan_fsize=0, obj_tag=0)
 * flux_dup: increment refcount
 * flux_drop: decrement refcount, recursively drop scan_fsize children, free at 0
 */

void  flux_gc_init(size_t heap_size);
void  flux_gc_shutdown(void);
void *flux_gc_alloc(uint32_t size);
void *flux_bump_alloc_slow(uint32_t payload_size, uint8_t scan_fsize, uint8_t obj_tag);
void *flux_bump_alloc_slow_filled(uint32_t payload_size, uint8_t scan_fsize, uint8_t obj_tag);
void  flux_gc_free(void *ptr);
void  flux_gc_collect(void);
void  flux_gc_push_root(int64_t *root);
void  flux_gc_pop_root(void);

/* Aether RC: dup/drop for pointer-tagged heap values.
 *
 * Hybrid atomic-on-share refcount (proposal 0174 Phase 1a-iv): the rc
 * field is sign-bit-encoded. rc > 0 = single-threaded mode (relaxed
 * non-atomic ops); rc < 0 = thread-shared mode, |rc| references
 * (atomic ops). flux_rc_promote flips ST → MT recursively at cross-
 * worker boundaries; flux_rc_is_shared reports the current mode. */
void flux_dup(int64_t val);
void flux_drop(int64_t val);
/* flux_dup on each of `n` values: what a primop copies out of a value it was
 * lent, since the lender may release that value right after the call. */
void flux_dup_range(const int64_t *vals, uint32_t n);
int  flux_rc_is_unique(int64_t val);
/* Frees a unique cell without releasing its fields (Aether's FreeShell). */
void flux_free_shell(int64_t val);
int  flux_rc_is_shared(int64_t val);
int  flux_rc_is_thread_local(int64_t val);
void flux_rc_promote(int64_t val);

/* Concurrency / Task<a> (proposal 0174 D5-b/c). Implemented in tasks.c
 * using POSIX threads; Phase 1a semantics (thread-per-task, best-effort
 * cancel). Windows implementation is a follow-up. */
int64_t flux_task_spawn(int64_t closure);
int64_t flux_task_spawn_move(int64_t closure);
int64_t flux_task_blocking_join(int64_t task);
int64_t flux_task_cancel(int64_t task);

/* Fiber / structured concurrency (proposal 0174 Phase 1b+). */
int64_t flux_fiber_suspend(int64_t setup_closure);
int64_t flux_fiber_fork(int64_t body_closure);
int64_t flux_fiber_get_context(void);
int64_t flux_fiber_fail(int64_t error_value);
int64_t flux_task_await(int64_t task);
/* Entry-point / scheduling (Phase 1b-vi sequential semantics). */
int64_t flux_fiber_run_async(int64_t closure);
int64_t flux_fiber_yield_now(void);
int64_t flux_fiber_sleep(int64_t ms);
/* Fiber combinators — sequential-equivalent (proposal 0174 Phase 1b-vi-d). */
int64_t flux_fiber_both(int64_t f, int64_t g);
int64_t flux_fiber_race(int64_t f, int64_t g);
int64_t flux_fiber_first_of(int64_t children);
int64_t flux_fiber_try(int32_t ok_ctor_tag, int32_t err_ctor_tag, int32_t panicked_ctor_tag, int64_t body);
int64_t flux_fiber_timeout(int64_t ms, int64_t f);
/* scope_ctor_tag: Scope constructor's integer tag, supplied by LLVM codegen. */
int64_t flux_fiber_new_scope(int32_t scope_ctor_tag);
int64_t flux_fiber_fork_scoped(int64_t s, int64_t f);
int64_t flux_fiber_cancel_scope(int64_t s);
/* Phase 2 slice 2-iv: poll whether the current fiber's enclosing scope
 * has been cancelled. Returns a tagged Flux Bool. Outside run_async,
 * returns FLUX_FALSE. */
int64_t flux_fiber_check_cancelled(void);
/* Slice 2-vii follow-up: report the active scheduler's worker count.
 * Returns a tagged Flux Int. Outside run_async, returns 0. */
int64_t flux_fiber_current_worker_count(void);
/* Phase 2 slice 2-vii: run an async action with explicit RuntimeConfig
 * (worker_count, fs_pool_size, dns_pool_size). Each int is a tagged Flux
 * Int; a value of 0 means "use the default". */
int64_t flux_fiber_run_async_with(int64_t worker_count, int64_t fs_pool_size, int64_t dns_pool_size, int64_t closure);

/* Flow.Channel<a> (bounded producer/consumer channels). */
int64_t flux_chan_make(int64_t capacity);
int64_t flux_chan_send(int64_t id, int64_t value);
int64_t flux_chan_send_move(int64_t id, int64_t value);
int64_t flux_chan_recv(int64_t id);
int64_t flux_chan_try_send(int64_t id, int64_t value);
int64_t flux_chan_try_send_move(int64_t id, int64_t value);
int64_t flux_chan_try_recv(int64_t id);
int64_t flux_chan_close(int64_t id);
int64_t flux_chan_len(int64_t id);
int64_t flux_chan_cap(int64_t id);
int64_t flux_chan_is_closed(int64_t id);
int32_t flux_chan_event_can_recv(int64_t id);
int32_t flux_chan_event_can_send(int64_t id);
void flux_chan_event_watch_recv(int64_t id, uint64_t request_id);
void flux_chan_event_watch_send(int64_t id, uint64_t request_id);
int64_t flux_event_recv(int64_t ch);
int64_t flux_event_send(int64_t ch, int64_t value);
int64_t flux_event_send_move(int64_t ch, int64_t value);
int64_t flux_event_after(int64_t ms);
int64_t flux_event_always(int64_t value);
int64_t flux_event_never(void);
int64_t flux_event_choose(int64_t ids);
int64_t flux_event_wrap(int64_t id, int64_t closure);
int64_t flux_event_sync(int64_t id);
int64_t flux_event_poll(int32_t ready_tag, int32_t pending_tag, int64_t id);
int64_t flux_event_wait(int64_t id);
void flux_event_complete_wait(uint64_t request_id);
int flux_event_wait_is_active(uint64_t request_id);

/* Native async bridge (proposal 0174 Phase 1b-vi-d). */
typedef struct FluxAsyncCallbacks {
    int64_t (*call0)(int64_t closure);
    int64_t (*resume1)(int64_t continuation, int64_t value);
    int32_t (*try_call0)(int64_t closure, int64_t *out);
    int32_t (*try_resume1)(int64_t continuation, int64_t value, int64_t *out);
    void (*retain)(int64_t value);
    void (*release)(int64_t value);
    int64_t (*make_tuple2)(int64_t left, int64_t right);
    int64_t (*wrap_some)(int64_t value);
    int64_t (*make_adt0)(int32_t ctor_tag);
    int64_t (*make_adt1)(int32_t ctor_tag, int64_t value);
    int64_t (*make_adt_fields)(int32_t ctor_tag, const int64_t *fields, int32_t count);
    int64_t (*make_bool)(int32_t value);
    int64_t (*make_array)(const int64_t *elements, uintptr_t len);
    int64_t (*suspend)(int64_t request_id, int64_t resume_value);
    int32_t (*is_suspended)(void);
    int64_t (*current_request)(void);
    void (*clear_suspend)(void);
    int64_t (*compose_conts)(void);
    void   *(*capture_effect_context)(void);
    void    (*restore_effect_context)(void *snapshot);
    void    (*reset_effect_context)(void);
    void    (*release_effect_context)(void *snapshot);
    void (*promote)(int64_t value);
    void (*enter_worker_thread)(void);
    int64_t (*make_string)(const uint8_t *data, uintptr_t len);
    int64_t (*task_spawn)(int64_t closure);
    int64_t (*task_spawn_move)(int64_t closure);
    int64_t (*task_cancel)(int64_t task_id);
    void    (*register_root_task)(int64_t task_id);
    void    (*deregister_root_task)(int64_t task_id);
    /* The calling OS thread's id, as a debugger names it (0188 S8b). */
    uint64_t (*os_thread_id)(void);
} FluxAsyncCallbacks;

typedef struct FluxFsTags {
    int32_t ok_tag;
    int32_t err_tag;
    int32_t io_error_tag;
    int32_t not_found_tag;
    int32_t permission_denied_tag;
    int32_t already_exists_tag;
    int32_t not_a_directory_tag;
    int32_t is_a_directory_tag;
    int32_t directory_not_empty_tag;
    int32_t interrupted_tag;
    int32_t other_tag;
    int32_t file_meta_tag;
} FluxFsTags;

int32_t  flux_async_set_callbacks(const FluxAsyncCallbacks *callbacks);
int32_t  flux_async_runtime_init(void);
int32_t  flux_async_is_active(void);
uint64_t flux_async_fs_request(int32_t kind, const uint8_t *path, uintptr_t path_len,
                               const uint8_t *extra, uintptr_t extra_len,
                               const FluxFsTags *tags);
int64_t  flux_async_run_root(int64_t root_closure);
int32_t  flux_async_last_run_failed(void);
int64_t  flux_async_run_root_with(int64_t worker_count, int64_t fs_pool_size, int64_t dns_pool_size, int64_t root_closure);
uint64_t flux_async_timer_start(int64_t ms);
int64_t  flux_async_suspend(int64_t request_id, int64_t resume_value);
int64_t  flux_async_suspend_request(uint64_t request_id);
uint64_t flux_async_task_await_request(void);
uint64_t flux_async_yield_request(void);
void     flux_async_task_complete(uint64_t request_id, int64_t value);
uint64_t flux_async_fiber_both(int64_t left, int64_t right);
uint64_t flux_async_fiber_race(int64_t left, int64_t right);
uint64_t flux_async_fiber_first_of(const int64_t *children, uintptr_t len);
uint64_t flux_async_fiber_try(int32_t ok_ctor_tag, int32_t err_ctor_tag, int32_t panicked_ctor_tag, int64_t body);
uint64_t flux_async_fiber_timeout(int64_t ms, int64_t body);
uint64_t flux_async_scope_new(void);
int32_t  flux_async_fork_scoped(uint64_t scope_id, int64_t body);
int32_t  flux_async_cancel_scope(uint64_t scope_id);
int64_t  flux_async_task_spawn_scoped(uint64_t scope_id, int64_t closure);
int64_t  flux_async_task_spawn_scoped_move(uint64_t scope_id, int64_t closure);
void     flux_async_register_root_task(int64_t task_id);
void     flux_async_deregister_root_task(int64_t task_id);
int32_t  flux_async_check_cancelled(void);
/* What the current fiber parks for, for the debugger's thread view (0188
 * S8b): one of the FLUX_DEBUG_BLOCK_* kinds and its argument. */
void     flux_async_debug_block(uint64_t request_id, int32_t kind, int64_t arg);
#define FLUX_DEBUG_BLOCK_CHANNEL_RECV 2
#define FLUX_DEBUG_BLOCK_CHANNEL_SEND 3
#define FLUX_DEBUG_BLOCK_TASK         4
#define FLUX_DEBUG_BLOCK_EVENT        5
#define FLUX_DEBUG_BLOCK_TCP          6
/* The program's fibers as JSON, for `flux_lldb.py` (0188 S8b). */
const char *flux_debug_fibers(void);
int32_t  flux_async_current_worker_count(void);
uint64_t flux_async_tcp_connect(const uint8_t *host, uintptr_t host_len, int64_t port);
uint64_t flux_async_tcp_listen(const uint8_t *host, uintptr_t host_len, int64_t port);
uint64_t flux_async_tcp_read(uint64_t handle, uintptr_t max);
uint64_t flux_async_tcp_write_all(uint64_t handle, const uint8_t *data, uintptr_t len);
uint64_t flux_async_tcp_accept(uint64_t handle);
int32_t  flux_async_tcp_close(uint64_t handle);
int32_t  flux_async_poll_dispatch(uint64_t request_id);
int32_t  flux_async_shutdown(void);
int32_t  flux_async_is_suspended(void);
int64_t  flux_async_current_request(void);
void     flux_async_clear_suspend(void);
int64_t  flux_async_call0(int64_t closure);
int64_t  flux_async_resume1(int64_t continuation, int64_t value);
int32_t  flux_async_try_call0(int64_t closure, int64_t *out);
int32_t  flux_async_try_resume1(int64_t continuation, int64_t value, int64_t *out);
void     flux_async_retain(int64_t value);
void     flux_async_release(int64_t value);
int64_t  flux_async_make_tuple2(int64_t left, int64_t right);
int64_t  flux_async_wrap_some(int64_t value);
int64_t  flux_async_make_adt0(int32_t ctor_tag);
int64_t  flux_async_make_adt1(int32_t ctor_tag, int64_t value);
int64_t  flux_async_make_adt_fields(int32_t ctor_tag, const int64_t *fields, int32_t count);
int64_t  flux_async_make_bool(int32_t value);
int64_t  flux_async_make_array(const int64_t *elements, uintptr_t len);
void     flux_async_promote(int64_t value);
void     flux_async_enter_worker_thread(void);
int64_t  flux_async_make_string(const uint8_t *data, uintptr_t len);

/* Native async bridge (proposal 0174 Phase 1b-vi-d). */
int32_t  flux_async_runtime_init(void);
int64_t  flux_async_run_root(int64_t root_closure);
int32_t  flux_async_last_run_failed(void);
uint64_t flux_async_timer_start(int64_t ms);
void     flux_async_event_timer(uint64_t request_id, int64_t ms);
int64_t  flux_async_suspend(int64_t request_id, int64_t resume_value);
int64_t  flux_async_suspend_request(uint64_t request_id);
uint64_t flux_async_task_await_request(void);
uint64_t flux_async_yield_request(void);
void     flux_async_task_complete(uint64_t request_id, int64_t value);
uint64_t flux_async_fiber_both(int64_t left, int64_t right);
uint64_t flux_async_fiber_race(int64_t left, int64_t right);
uint64_t flux_async_fiber_first_of(const int64_t *children, uintptr_t len);
uint64_t flux_async_fiber_try(int32_t ok_ctor_tag, int32_t err_ctor_tag, int32_t panicked_ctor_tag, int64_t body);
uint64_t flux_async_fiber_timeout(int64_t ms, int64_t body);
uint64_t flux_async_scope_new(void);
int32_t  flux_async_fork_scoped(uint64_t scope_id, int64_t body);
int32_t  flux_async_cancel_scope(uint64_t scope_id);
int64_t  flux_async_task_spawn_scoped(uint64_t scope_id, int64_t closure);
void     flux_async_register_root_task(int64_t task_id);
void     flux_async_deregister_root_task(int64_t task_id);
int32_t  flux_async_poll_dispatch(uint64_t request_id);
int32_t  flux_async_shutdown(void);
int32_t  flux_async_is_suspended(void);
int64_t  flux_async_current_request(void);
void     flux_async_clear_suspend(void);
int64_t  flux_async_call0(int64_t closure);
int64_t  flux_async_resume1(int64_t continuation, int64_t value);
int32_t  flux_async_try_call0(int64_t closure, int64_t *out);
int32_t  flux_async_try_resume1(int64_t continuation, int64_t value, int64_t *out);
void     flux_async_retain(int64_t value);
void     flux_async_release(int64_t value);
int64_t  flux_async_make_tuple2(int64_t left, int64_t right);
int64_t  flux_async_wrap_some(int64_t value);
int64_t  flux_async_make_adt0(int32_t ctor_tag);
int64_t  flux_async_make_adt1(int32_t ctor_tag, int64_t value);

int32_t flux_try_call0_raw(int64_t closure, int64_t *out);
int32_t flux_try_resume1_raw(int64_t continuation, int64_t value, int64_t *out);

/* ── TCP (proposal 0174 Phase 1b-vii) ──────────────────────────────── */
/* VM: blocking POSIX calls.  Native: will become fiber-suspending in Phase 2. */
int64_t flux_tcp_connect(int64_t host_val, int64_t port_val);
int64_t flux_tcp_read(int64_t handle_val, int64_t max_val);
int64_t flux_tcp_write_all(int64_t handle_val, int64_t data_val);
int64_t flux_tcp_close(int64_t handle_val);
int64_t flux_tcp_listen(int64_t host_val, int64_t port_val);
int64_t flux_tcp_accept(int64_t listener_val);

/* ── HTTP (proposal 0174 Phase 3a reserved server-manager hooks) ───── */
int64_t flux_http_serve_config(int64_t listener_val, int64_t scope_val, int64_t config_val);
int64_t flux_http_shutdown(int64_t handle_val);
int64_t flux_http_shutdown_now(int64_t handle_val);
int64_t flux_http_parse_request(
    int32_t need_more_tag,
    int32_t parsed_tag,
    int32_t parse_failure_tag,
    int32_t request_tag,
    int32_t get_tag,
    int32_t post_tag,
    int32_t put_tag,
    int32_t delete_tag,
    int32_t patch_tag,
    int32_t head_tag,
    int32_t options_tag,
    int64_t raw_val,
    int64_t server_val
);
int64_t flux_http_write_response(int64_t response_val, int64_t keep_alive_val);
int64_t flux_http_write_chunked_head(int64_t response_val);
int64_t flux_http_write_chunk(int64_t chunk_val);
int64_t flux_http_write_chunked_end(void);
int64_t flux_http_parse_url(int32_t parsed_tag, int32_t failure_tag, int64_t url_val);
int64_t flux_http_write_request(
    int32_t get_tag,
    int32_t post_tag,
    int32_t put_tag,
    int32_t delete_tag,
    int32_t patch_tag,
    int32_t head_tag,
    int32_t options_tag,
    int64_t method_val,
    int64_t host_val,
    int64_t target_val,
    int64_t headers_val,
    int64_t body_val
);
int64_t flux_http_parse_response(
    int32_t need_more_tag,
    int32_t parsed_tag,
    int32_t failure_tag,
    int32_t response_tag,
    int64_t raw_val
);
int64_t flux_http_register_connection(int64_t server_val, int64_t conn_val);
int64_t flux_http_unregister_connection(int64_t server_val, int64_t conn_val);
int64_t flux_http_active_connection_count(int64_t server_val);
int64_t flux_http_is_shutting_down(int64_t server_val);
int64_t flux_http_server_stopped(int64_t server_val);
int64_t flux_http_is_server_stopped(int64_t server_val);

/* ── JSON (proposal 0174 Phase 3 Json-a) ───────────────────────────── */
int64_t flux_json_parse(
    int32_t json_null_tag,
    int32_t json_bool_tag,
    int32_t json_number_tag,
    int32_t json_int_tag,
    int32_t json_float_tag,
    int32_t json_string_tag,
    int32_t json_array_tag,
    int32_t json_object_tag,
    int32_t json_error_tag,
    int32_t json_ok_tag,
    int32_t json_err_tag,
    int64_t raw_val
);
int64_t flux_json_stringify(
    int32_t json_null_tag,
    int32_t json_bool_tag,
    int32_t json_number_tag,
    int32_t json_int_tag,
    int32_t json_float_tag,
    int32_t json_string_tag,
    int32_t json_array_tag,
    int32_t json_object_tag,
    int64_t value
);

/* ── I/O ────────────────────────────────────────────────────────────── */

/* They return Unit (FLUX_UNIT): compiled code drops a primop's result. */
int64_t flux_print(int64_t value);
int64_t flux_println(int64_t value);
int64_t flux_debug_trace(int64_t value);
int64_t flux_read_line(void);
int64_t flux_read_file(int64_t path);

/* Recoverable I/O: every fallible operation returns Result<_, IoError> and
 * takes the constructor tags it needs as leading arguments, because tags are
 * assigned per compilation rather than fixed.
 *
 * The IoErrorKind tags must cover every variant declared in Flow.IoError —
 * a kind missing here is a kind the native backend can never report, which
 * shows up as a VM/native parity divergence. */
#define FLUX_IO_TAGS_DECL                                                      \
    int32_t ok_tag, int32_t err_tag, int32_t io_error_tag,                     \
    int32_t not_found_tag, int32_t permission_denied_tag,                      \
    int32_t already_exists_tag, int32_t not_a_directory_tag,                   \
    int32_t is_a_directory_tag, int32_t directory_not_empty_tag,               \
    int32_t interrupted_tag, int32_t other_tag

/* The same tags as a struct, for helpers shared across translation units. */
typedef struct {
    int32_t ok_tag;
    int32_t err_tag;
    int32_t io_error_tag;
    int32_t not_found_tag;
    int32_t permission_denied_tag;
    int32_t already_exists_tag;
    int32_t not_a_directory_tag;
    int32_t is_a_directory_tag;
    int32_t directory_not_empty_tag;
    int32_t interrupted_tag;
    int32_t other_tag;
} FluxIoTags;

/* Bind the FLUX_IO_TAGS_DECL parameters into a FluxIoTags. */
#define FLUX_IO_TAGS_INIT                                                      \
    { ok_tag, err_tag, io_error_tag, not_found_tag, permission_denied_tag,     \
      already_exists_tag, not_a_directory_tag, is_a_directory_tag,             \
      directory_not_empty_tag, interrupted_tag, other_tag }

/* ── Effect tape (proposal 0188 S1) ─────────────────────────────────────
 *
 * With --record / --replay, every synchronous effect is recorded to a tape or
 * answered from one. The tape itself lives in Rust (src/runtime/replay); C
 * describes each request and hands over, or rebuilds, its result through the
 * flat FluxTapeOutcome. tape.c holds the C half.
 */
extern int32_t flux_tape_mode;   /* 0 off, 1 record, 2 replay */

/* Request kinds: must match EventKind in src/runtime/replay/native_abi.rs. */
#define FLUX_TAPE_EV_READ_STDIN        0
#define FLUX_TAPE_EV_READ_FILE         1
#define FLUX_TAPE_EV_READ_LINES        2
#define FLUX_TAPE_EV_TRY_READ_FILE     3
#define FLUX_TAPE_EV_FS_EXISTS         4
#define FLUX_TAPE_EV_FS_IS_DIR         5
#define FLUX_TAPE_EV_FS_IS_FILE        6
#define FLUX_TAPE_EV_FS_LIST_DIR       7
#define FLUX_TAPE_EV_FS_METADATA       8
#define FLUX_TAPE_EV_SHA256_FILE       9
#define FLUX_TAPE_EV_ENV_VAR           10
#define FLUX_TAPE_EV_ENV_ARGS          11
#define FLUX_TAPE_EV_ENV_CWD           12
#define FLUX_TAPE_EV_ENV_HOME_DIR      13
#define FLUX_TAPE_EV_PROC_RUN          14
#define FLUX_TAPE_EV_CLOCK_NOW         15
#define FLUX_TAPE_EV_WRITE_FILE        16
#define FLUX_TAPE_EV_FS_WRITE_FILE     17
#define FLUX_TAPE_EV_FS_CREATE_DIR_ALL 18
#define FLUX_TAPE_EV_FS_REMOVE_FILE    19
#define FLUX_TAPE_EV_FS_REMOVE_DIR_ALL 20
#define FLUX_TAPE_EV_FS_RENAME         21
#define FLUX_TAPE_EV_EVENT_CLOCK       22

/* Outcome tags: must match OUT_* in native_abi.rs. */
#define FLUX_TAPE_OUT_UNIT 0
#define FLUX_TAPE_OUT_BOOL 1
#define FLUX_TAPE_OUT_INT  2
#define FLUX_TAPE_OUT_TEXT 3
#define FLUX_TAPE_OUT_LIST 4
#define FLUX_TAPE_OUT_SOME 5
#define FLUX_TAPE_OUT_NONE 6
#define FLUX_TAPE_OUT_ERR  7
#define FLUX_TAPE_OUT_META 8
#define FLUX_TAPE_OUT_PROC 9
#define FLUX_TAPE_OUT_FAIL 10

/* Must match FluxTapeOutcome in native_abi.rs, field for field. */
typedef struct {
    int32_t        tag;
    int32_t        ok;        /* 1: the outcome is wrapped in Ok(..) */
    int32_t        err_kind;  /* IoError kind, in Flow.IoError declaration order */
    int32_t        b0, b1;
    int32_t        pad;
    int64_t        i0, i1;
    const uint8_t *s0;
    size_t         n0;
    const uint8_t *s1;
    size_t         n1;
    size_t         list_len;
} FluxTapeOutcome;

/* Rust (native_abi.rs). */
int32_t        flux_tape_init(const char *program_hash, int32_t argc, char **argv);
void           flux_tape_begin(uint32_t kind);
void           flux_tape_arg(const uint8_t *ptr, size_t len);
void           flux_tape_list_push(const uint8_t *ptr, size_t len);
void           flux_tape_record(const FluxTapeOutcome *outcome);
void           flux_tape_replay(FluxTapeOutcome *out);
const uint8_t *flux_tape_list_item(size_t index, size_t *len);
int32_t        flux_tape_console(int32_t stream, const uint8_t *ptr, size_t len);
void           flux_tape_console_done(void);
void           flux_tape_enter_task(uint32_t task);
uint64_t       flux_tape_ordered_begin(uint32_t kind, uint64_t a, uint64_t b);
void           flux_tape_ordered_end(int32_t shape, int64_t value);
int32_t        flux_tape_has_tasks(void);

/* What crosses threads under a tape (0188 S8c): flux_tape_ordered_begin's
 * kinds, and the channel operations FLUX_TAPE_CHANNEL names in its `b`. */
#define FLUX_TAPE_TASK_SPAWN   1
#define FLUX_TAPE_TASK_START   2
#define FLUX_TAPE_TASK_END     3
#define FLUX_TAPE_TASK_CANCEL  4
#define FLUX_TAPE_TASK_JOIN    5
#define FLUX_TAPE_TASK_AWAIT   6
#define FLUX_TAPE_CHANNEL      7
#define FLUX_TAPE_CHAN_MAKE      0
#define FLUX_TAPE_CHAN_SEND      1
#define FLUX_TAPE_CHAN_RECV      2
#define FLUX_TAPE_CHAN_TRY_SEND  3
#define FLUX_TAPE_CHAN_TRY_RECV  4
#define FLUX_TAPE_CHAN_CLOSE     5
#define FLUX_TAPE_CHAN_LEN       6
#define FLUX_TAPE_CHAN_IS_CLOSED 7
#define FLUX_TAPE_NONE 0
#define FLUX_TAPE_BOOL 1
#define FLUX_TAPE_INT  2
void           flux_tape_finish(int32_t failed, const uint8_t *ptr, size_t len);
void           flux_tape_refuse(const char *what);

/* How a primop's native result is shaped, so tape.c can take it apart and
 * rebuild it. RES_* are Result<_, IoError>; WRITE is the legacy write_file,
 * which answers a Bool. */
#define FLUX_TAPE_SH_TEXT      0
#define FLUX_TAPE_SH_BOOL      1
#define FLUX_TAPE_SH_INT       2
#define FLUX_TAPE_SH_OPT_TEXT  3
#define FLUX_TAPE_SH_LIST_TEXT 4
#define FLUX_TAPE_SH_RES_TEXT  5
#define FLUX_TAPE_SH_RES_UNIT  6
#define FLUX_TAPE_SH_RES_LIST  7
#define FLUX_TAPE_SH_RES_META  8
#define FLUX_TAPE_SH_RES_PROC  9
#define FLUX_TAPE_SH_WRITE     10

/* tape.c. Each effect primop, while flux_tape_mode is set, calls
 * flux_tape_start with its string arguments (0 for none); when that returns
 * 1 it is replaying and returns flux_tape_replay_value, otherwise it runs and
 * returns flux_tape_record_value of its real result. */
void    flux_tape_c_init(int argc, char **argv);
int     flux_tape_start(uint32_t kind, int64_t arg0, int64_t arg1);
int     flux_tape_start_proc(int64_t cmd, int64_t argv);
int64_t flux_tape_record_value(int64_t value, int shape, const FluxIoTags *tags,
                               int32_t extra_tag);
int64_t flux_tape_replay_value(int shape, const FluxIoTags *tags, int32_t extra_tag);

/* Shared by every fallible operation, including those in other .c files. */
int64_t flux_io_make_adt(int32_t ctor_tag, const int64_t *fields, int32_t count);
int64_t flux_io_fail(FluxIoTags tags, int errnum, int64_t path);
char   *flux_io_cstr(int64_t s);   /* null-terminate a Flux string; caller frees */

/* Recoverable read: returns Result<String, IoError> instead of aborting. */
int64_t flux_try_read_file(FLUX_IO_TAGS_DECL, int64_t path);

/* Filesystem predicates: FLUX_TRUE / FLUX_FALSE, false on any failure. */
int64_t flux_fs_exists(int64_t path);
int64_t flux_fs_is_dir(int64_t path);
int64_t flux_fs_is_file(int64_t path);

/* Filesystem mutations: Result<Unit, IoError>. */
int64_t flux_fs_write_file(FLUX_IO_TAGS_DECL, int64_t path, int64_t contents);
int64_t flux_fs_create_dir_all(FLUX_IO_TAGS_DECL, int64_t path);
int64_t flux_fs_remove_file(FLUX_IO_TAGS_DECL, int64_t path);
int64_t flux_fs_remove_dir_all(FLUX_IO_TAGS_DECL, int64_t path);
int64_t flux_fs_rename(FLUX_IO_TAGS_DECL, int64_t from, int64_t to);

/* Directory listing: Result<Array<String>, IoError>. Entries are bare file
 * names excluding "." and "..". */
int64_t flux_fs_list_dir(FLUX_IO_TAGS_DECL, int64_t path);

/* Stat: Result<FileMeta, IoError>. Takes one extra leading tag for the
 * FileMeta constructor, since it builds a record rather than Unit. */
int64_t flux_fs_metadata(FLUX_IO_TAGS_DECL, int32_t file_meta_tag, int64_t path);

/* Run a subprocess to completion, capturing stdout and stderr.
   No shell: `argv` is passed to execvp directly, so quoting cannot become
   injection. Returns Result<ProcOutput, IoError>. */
int64_t flux_proc_run(FLUX_IO_TAGS_DECL, int32_t proc_output_tag, int64_t cmd,
                      int64_t argv);

int64_t flux_write_file(int64_t path, int64_t content);

/* ── Hashing (proposal 0178) ────────────────────────────────────────── */

/* SHA-256 as 64 lowercase hex characters. Pure: no tags, no effect. */
int64_t flux_sha256(int64_t data);
/* SHA-256 of a file's contents; streams rather than loading it whole. */
int64_t flux_sha256_file(FLUX_IO_TAGS_DECL, int64_t path);

/* ── Process environment (proposal 0178) ────────────────────────────── */

/* Stash the process argv; called from main() before anything runs. */
void    flux_env_set_args(int argc, char **argv);
int64_t flux_env_args(void);                  /* -> Array<String>, argv[0] first */
int64_t flux_env_var(int64_t name);           /* -> Option<String> */
int64_t flux_env_cwd(FLUX_IO_TAGS_DECL);      /* -> Result<String, IoError> */
int64_t flux_env_home_dir(void);              /* -> Option<String> */

/* ── Runtime lifecycle ──────────────────────────────────────────────── */

void flux_rt_init(void);
void flux_rt_shutdown(void);

/* ── Strings ────────────────────────────────────────────────────────── */

/*
 * FluxString layout (heap-allocated, pointer-tagged):
 *   struct { uint8_t obj_tag, pad[3], uint32_t len, char data[] }
 */

int64_t flux_string_new(const char *data, uint32_t len);
int64_t flux_string_concat(int64_t a, int64_t b);
int64_t flux_string_slice(int64_t s, int64_t start, int64_t end);
int64_t flux_string_length(int64_t s);
int64_t flux_int_to_string(int64_t n);
int64_t flux_float_to_string(int64_t f);
int64_t flux_double_to_string(double d);
/* The longest text of a double is 327 bytes, a small one with 17 digits. */
#define FLUX_DOUBLE_TEXT_MAX 336
int flux_format_double(double d, char *out);

/* Text of any length, built up piece by piece. Starts as {0}; the caller
 * frees `data`, or hands it all to flux_text_finish. Running out of memory
 * ends the program. */
typedef struct {
    char  *data;
    size_t len;
    size_t cap;
} FluxTextBuf;
void    flux_text_byte(FluxTextBuf *buf, char c);
void    flux_text_mem(FluxTextBuf *buf, const char *data, size_t len);
void    flux_text_cstr(FluxTextBuf *buf, const char *text);
void    flux_text_double(FluxTextBuf *buf, double d);
int64_t flux_text_finish(FluxTextBuf *buf);
/* Appends what flux_to_string gives for `val`, which is only read. */
void    flux_text_value(FluxTextBuf *buf, int64_t val);
void    flux_text_hamt(FluxTextBuf *buf, int64_t map);
int64_t flux_string_to_int(int64_t s);
int     flux_string_eq(int64_t a, int64_t b);

/* Access raw C string pointer and length (valid until next GC). */
const char *flux_string_data(int64_t s);
uint32_t    flux_string_len(int64_t s);

/* ── Arrays ─────────────────────────────────────────────────────────── */

int64_t flux_array_new(int64_t *elements, int32_t len);
int64_t flux_array_len(int64_t arr);
int64_t flux_array_get(int64_t arr, int64_t index);   /* -> Option<a>, for Flux */
int64_t flux_array_get_or(int64_t arr, int64_t index, int64_t otherwise);
int64_t flux_array_at(int64_t arr, int64_t index);    /* -> raw element, internal */
/* These three take `arr` (`a`), and `set` and `push` take `value` (KI-261). */
int64_t flux_array_set(int64_t arr, int64_t index, int64_t value);
int64_t flux_array_push(int64_t arr, int64_t value);
int64_t flux_array_concat(int64_t a, int64_t b);
int64_t flux_array_slice(int64_t arr, int64_t start, int64_t end);

/* ── HAMT (persistent hash map) ─────────────────────────────────────── */

int64_t flux_hamt_empty(void);
int64_t flux_hamt_get(int64_t map, int64_t key);
int64_t flux_hamt_set(int64_t map, int64_t key, int64_t value);
int64_t flux_hamt_delete(int64_t map, int64_t key);
int64_t flux_hamt_contains(int64_t map, int64_t key);
/* Whether `key` is one the VM can key a map with: an Int, a Bool or a
 * String. */
int     flux_hamt_key_ok(int64_t key);
/* A map literal's entry: `flux_hamt_set` with the VM's literal error. */
int64_t flux_hamt_set_literal(int64_t map, int64_t key, int64_t value);
int64_t flux_hamt_size(int64_t map);
int     flux_is_hamt(void *ptr);

/* ── Numeric ────────────────────────────────────────────────────────── */

int64_t flux_abs(int64_t n);
int64_t flux_min(int64_t a, int64_t b);
int64_t flux_max(int64_t a, int64_t b);
int64_t flux_sqrt(int64_t n);
int64_t flux_sin(int64_t n);
int64_t flux_cos(int64_t n);
int64_t flux_exp(int64_t n);
int64_t flux_log(int64_t n);
int64_t flux_floor(int64_t n);
int64_t flux_ceil(int64_t n);
int64_t flux_round(int64_t n);
int64_t flux_tan(int64_t n);
int64_t flux_asin(int64_t n);
int64_t flux_acos(int64_t n);
int64_t flux_atan(int64_t n);
int64_t flux_sinh(int64_t n);
int64_t flux_cosh(int64_t n);
int64_t flux_tanh(int64_t n);
int64_t flux_truncate(int64_t n);

/* ── Runtime-dispatching arithmetic (int/float/string) ──────────────── */

int64_t flux_rt_add(int64_t a, int64_t b);
int64_t flux_rt_sub(int64_t a, int64_t b);
int64_t flux_rt_mul(int64_t a, int64_t b);
int64_t flux_rt_div(int64_t a, int64_t b);
int64_t flux_rt_mod(int64_t a, int64_t b);
/* Native Int division calls this for a zero divisor: the message carries
 * the source position. It does not return. */
void    flux_panic_division_by_zero_at(int64_t line, int64_t column);
int64_t flux_rt_div_loc(int64_t a, int64_t b, int64_t line, int64_t column);
int64_t flux_rt_mod_loc(int64_t a, int64_t b, int64_t line, int64_t column);
int64_t flux_rt_neg(int64_t a);

/* Print value with trailing space (for multi-arg print). */
void    flux_print_space(int64_t val);

/* Runtime-dispatching comparisons (int/float/string/tuple). */
int64_t flux_rt_eq(int64_t a, int64_t b);
int64_t flux_rt_neq(int64_t a, int64_t b);
int64_t flux_rt_lt(int64_t a, int64_t b);
int64_t flux_rt_le(int64_t a, int64_t b);
int64_t flux_rt_gt(int64_t a, int64_t b);
int64_t flux_rt_ge(int64_t a, int64_t b);

/* Runtime-dispatching index (array, tuple, HAMT). */
int64_t flux_rt_index(int64_t collection, int64_t key);

/* ── Type inspection ────────────────────────────────────────────────── */

int64_t flux_type_of(int64_t val);
/* Note: the runtime-callable type inspectors are named flux_rt_is_*
 * to avoid collision with the static inline helpers (flux_is_int, etc.)
 * in this header.  The LLVM emitter maps IsInt → "flux_is_int" but
 * see the builtins table which should remap to these names. */
int64_t flux_is_int_val(int64_t val);
int64_t flux_is_float_val(int64_t val);
int64_t flux_is_string_val(int64_t val);
int64_t flux_is_bool_val(int64_t val);
int64_t flux_is_none_val(int64_t val);

/* ── Control ────────────────────────────────────────────────────────── */

void    flux_panic(int64_t msg);
/* Panics with one of the VM's runtime error messages, word for word; the
 * driver gives it the VM's code (`render_native_runtime_error`). */
void    flux_runtime_error(const char *fmt, ...);
/* The name the VM gives a value's kind in its errors (`Value::type_name`). */
const char *flux_value_kind_name(int64_t val);

/* Debugger hooks (proposal 0188 S7b): empty functions the runtime calls
 * just before it reports an error, so a debugger can stop there by name.
 * `flux_lldb.py`'s `flux catch` sets its breakpoints on them. They cost a
 * call only on paths that are already failing. */
void    flux_debug_on_panic(int64_t msg);
void    flux_debug_on_unhandled_effect(int64_t htag);
/* `Async.fail(err)` (0188 S8b). */
void    flux_debug_on_fiber_failure(int64_t err);
/* `flux_panic` without its debugger hook: for a failure the debugger has
 * already seen where it happened. */
void    flux_panic_unhooked(int64_t msg);
/* Stops the program at a fault the debug heap found (0188 S10c): the
 * debugger hook, then the message and the Flux trace, as a panic nothing
 * catches. A `try` does not catch it: the heap is no longer sound. */
void    flux_heap_fault(const char *msg, uint32_t len);
#ifdef FLUX_DEBUG_HEAP
/* At the program's normal end, with the debug heap and FLUX_LEAK_CHECK set
 * (`flux --leak-check`): names up to ten blocks nothing freed, with where
 * each was allocated, and exits with FLUX_EXIT_LEAK. Returns when every
 * block was freed, or when the check is off (0190 S15). */
#define FLUX_EXIT_LEAK 3
void    flux_debug_heap_report_leaks(void);
/* At the program's normal end, with the debug heap and FLUX_HEAP_STATS
 * set: one stderr line, `heap: allocs=N frees=N live=N`, counting every
 * block the program allocated and freed. Exact, since every block goes through the debug
 * allocator; the oracle 0189's steps are checked against. */
void    flux_debug_heap_report_stats(void);
#endif
/* Reports an effect no handler covers and aborts. */
void    flux_unhandled_effect(const char *where, int64_t htag);
/* Prints the Flux frames the program is in to stderr, from its line table
 * (0188 S10a). In the Rust staticlib. */
void    flux_print_backtrace(void);
int64_t flux_clock_now(void);
int64_t flux_try(int64_t thunk);
int64_t flux_assert_throws(int64_t thunk, int64_t expected_msg);

/* ── Extended I/O ───────────────────────────────────────────────────── */

int64_t flux_read_lines(int64_t path);
int64_t flux_trim(int64_t s);
int64_t flux_upper(int64_t s);
int64_t flux_lower(int64_t s);
int64_t flux_replace(int64_t s, int64_t from, int64_t to);
int64_t flux_chars(int64_t s);
int64_t flux_str_contains(int64_t haystack, int64_t needle);
int64_t flux_split(int64_t s, int64_t delim);
int64_t flux_substring(int64_t s, int64_t start, int64_t end);
int64_t flux_parse_int(int64_t s);
int64_t flux_parse_ints(int64_t arr);
int64_t flux_to_string(int64_t val);
int64_t flux_to_string_value(int64_t val);

/* Called by compiled code only. */
int64_t flux_safe_div(int64_t a, int64_t b);
int64_t flux_safe_mod(int64_t a, int64_t b);
int64_t flux_box_big_int(int64_t raw);
int64_t flux_box_float_rt(double f);
double  flux_unbox_float_rt(int64_t val);

/* ── Collection helpers ─────────────────────────────────────────────── */

int64_t flux_rt_len(int64_t collection);
int64_t flux_to_list(int64_t arr);
int64_t flux_is_array(int64_t val);
int64_t flux_is_map(int64_t val);
int64_t flux_hamt_keys(int64_t map);
int64_t flux_hamt_values(int64_t map);
int64_t flux_hamt_get_option(int64_t map, int64_t key);
int64_t flux_hamt_merge(int64_t a, int64_t b);
int64_t flux_to_array(int64_t list);
int64_t flux_hamt_values(int64_t map);
int64_t flux_is_list(int64_t val);
int64_t flux_is_some(int64_t val);
int64_t flux_unwrap(int64_t val);
int64_t flux_unwrap_or(int64_t val, int64_t def);

int64_t flux_split_ints(int64_t s, int64_t delim);
int64_t flux_starts_with(int64_t s, int64_t prefix);
int64_t flux_ends_with(int64_t s, int64_t suffix);

/* ── ADT construction (LIR native backend) ─────────────────────────── */
int64_t flux_wrap_some(int64_t val);
int64_t flux_make_left(int64_t val);
int64_t flux_make_right(int64_t val);

/* ── Globals table (LIR native backend) ─────────────────────────────── */
int64_t flux_get_global(int64_t idx);
void flux_set_global(int64_t idx, int64_t val);

/* ── Higher-order functions (closure calling) ──────────────────────── */
/* flux_call_closure_c is defined in LLVM IR (ccc trampoline). */
extern int64_t flux_call_closure_c(int64_t closure, int64_t *args, int32_t nargs);
int64_t flux_call_closure_exact(int64_t closure, int64_t *args, int32_t nargs);

/* ── Effect handlers (Koka-style yield model, Proposal 0134) ───────── */

/* Yield state lives in a per-thread FluxEffectContext (proposal 0174 Phase
 * 0d). Generated LLVM IR reaches it through `flux_is_yielding()` and the
 * other entry points below — the storage is intentionally not exposed as
 * an extern global. */

/* Evidence vector management. */
int64_t flux_evv_get(void);
void    flux_evv_set(int64_t evv);
void    flux_in_place_set_state(int64_t state);
int64_t flux_effect_catch_point(void);
void    flux_effect_unwound(int64_t evv);
int64_t flux_fresh_marker(void);
int64_t flux_evv_insert(int64_t evv, int64_t htag, int64_t marker, int64_t handler, int64_t state,
                        int64_t tail_resumptive);

/* Yield operations. */
int64_t flux_yield_to(int64_t htag, int64_t optag, int64_t arg, int64_t arity);
/* Runs an in-place handle's clause at the perform and gives back its value,
 * or yields as flux_yield_to does (proposal 0205, part A). */
int64_t flux_perform(int64_t htag, int64_t optag, int64_t arg, int64_t arity);
int64_t flux_perform_direct(int64_t htag, int64_t optag, int64_t arg, int64_t resume, int64_t arity);
int64_t flux_yield_extend(int64_t cont);
int64_t flux_yield_prompt(int64_t marker, int64_t saved_evv, int64_t body_result,
                          int64_t own_evv);
int64_t flux_compose_conts(void);
int64_t flux_compose_resume(void);
int32_t flux_is_yielding(void);
void   *flux_effect_context_capture(void);
void    flux_effect_context_restore(void *snapshot);
void    flux_effect_context_reset(void);
void    flux_effects_init(void);
void    flux_effect_context_release(void *snapshot);

/* Proposal 0162 Phase 3 (partial): short-circuit detection for non-TR
 * handlers on the native backend.  `flux_resume_mark_called` is used as
 * the `resume` closure passed to `flux_perform_direct`: the compiler
 * changes its identity-resume synthesis to call this function (which
 * both marks the flag and returns its argument) instead of the pure
 * identity.  When a clause returns without having invoked resume, the
 * flag is still 0 — flux_perform_direct then emits a structured error
 * instead of silently returning the wrong value. The counter itself lives
 * in the per-thread FluxEffectContext (proposal 0174 Phase 0d). */
int64_t flux_resume_mark_called(int64_t value);

#ifdef __cplusplus
}
#endif

#endif /* FLUX_RT_H */
