/*
 * effects.c — Koka-style yield-based algebraic effect handlers (Proposal 0134).
 *
 * Replaces the previous setjmp/longjmp implementation with a yield-based
 * continuation composition model inspired by Koka's Perceus runtime.
 *
 * Algorithm overview:
 *   1. `handle` installs an evidence entry (handler) into the evidence vector
 *      and enters a prompt loop.
 *   2. `perform` sets a global yield flag and returns a sentinel value.
 *      Every function, as it returns, checks the yield flag and adds itself
 *      to a continuation array (via flux_yield_extend).
 *   3. The prompt loop detects the yield, composes the accumulated
 *      continuations into a single closure, and calls the handler clause
 *      with (resume_closure, performed_arg).
 *   4. `resume` calls the composed continuation with the resume value.
 *
 * Both the VM (Rust) and native (C) backends implement the same algorithm,
 * eliminating parity bugs from algorithmic differences.
 */

#include "flux_rt.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/*
 * Effect/yield context (proposal 0174 Phase 0d).
 *
 * Yield state, evidence vector, and the legacy direct-resume counters live
 * in a per-thread `FluxEffectContext`. Phase 0d migrated these off process
 * globals so the upcoming worker pool (Phase 1a) can run unrelated fibers
 * on different OS threads without their effect state colliding. Phase 1a/1b
 * will save/restore this struct at fiber suspension points so multiple
 * fibers on the same worker also get independent state.
 *
 * Yield-payload borrowing invariant (proposal 0171 Track 5b, item 3):
 *
 *   - Producer: the LIR continuation lowering writes into the context's
 *     yield slots via flux_yield_to / OpYield-equivalent paths just before
 *     unwinding to the prompt. The perform gives its argument to the
 *     context, and the prompt releases it after the clause; the clause and
 *     state are borrowed from the evidence entry.
 *   - Consumer: flux_yield_prompt reads each slot into a local and clears
 *     it before invoking the handler clause or rethreading the
 *     continuation. After clearing, the slot no longer aliases the
 *     borrowed value.
 *   - Lifetime: the borrowed slots stay alive only while the evidence
 *     vector does, across the unwind window. This is not enforced by the
 *     runtime.
 */

#if defined(_MSC_VER)
#  define FLUX_TLS __declspec(thread)
#else
#  define FLUX_TLS _Thread_local
#endif

#define FLUX_EFFECT_CONTS_MAX 8

typedef struct FluxEffectContext {
    /* Yield payload. */
    int32_t  yielding;             /* 0=no, 1=yielding, 2=final */
    int32_t  marker;               /* target handler's marker */
    int64_t  clause;               /* operation clause closure */
    int64_t  op_arg;               /* performed argument (unused for 0-arity) */
    int64_t  op_state;             /* current handler parameter, or 0 when absent */
    int32_t  op_arity;             /* user-visible arity of the op (0 or 1) */
    int32_t  clause_tail_resumptive; /* the clause only resumes as its last act:
                                      * 1 under the perform's evidence, 2 under
                                      * its handle's (EVV_KIND_LAST_ACT) */
    int64_t  conts[FLUX_EFFECT_CONTS_MAX]; /* accumulated continuation closures */
    int32_t  conts_count;
    int64_t  yield_evv;            /* current_evv at yield time (slice 5-tr-fix) */
    /* Evidence vector. */
    int64_t  current_evv;          /* tagged ptr to the newest evidence entry (0 = empty) */
    int32_t  marker_counter;
    /* Legacy direct-perform short-circuit detector. */
    int32_t  resume_called;
    int32_t  direct_resume_marker;
    /* @KI-243: the state cell of the parameterized handler whose clause runs
     * in place, which its `resume(v, s)` sets. Borrowed from the handler's
     * evidence entry, and set again by whatever runs the clause's frames. */
    int64_t  in_place_cell;
} FluxEffectContext;

static FLUX_TLS FluxEffectContext flux_thread_ctx_tls;

/* @KI-255: on macOS arm64 every read of a thread-local is a call to its
 * thunk, and every runtime entry that touches the context made one: about
 * one per perform and several per handler install. The thread that starts
 * the runtime finds its context through this plain global, by comparing
 * TPIDRRO_EL0, as the inline shell free finds the heap (rc.c's
 * flux_heap_owner); every other thread reads its thread-local as before.
 * Set once in flux_effects_init, before any other thread starts. */
#if defined(__APPLE__) && defined(__aarch64__)
static struct {
    uintptr_t thread;
    FluxEffectContext *ctx;
} flux_ctx_owner;

/* Out of line and declared const, so clang computes the context once per
 * function, as it did the thunk's address: inlined, each use kept its own
 * test and its own call for another thread, and clang read the
 * thread-local on every path, since it may run the thunk early. The value
 * can't change on a thread once flux_effects_init has run, before any
 * effect code. It saves every register, as the thunk does, so a caller
 * keeps none free for it. */
static __attribute__((noinline, const, preserve_all)) FluxEffectContext *ctx_here(void) {
    uintptr_t thread;
    __asm__("mrs %0, TPIDRRO_EL0" : "=r"(thread));
    if (__builtin_expect(thread == flux_ctx_owner.thread, 1)) return flux_ctx_owner.ctx;
    return &flux_thread_ctx_tls;
}
#else
static inline FluxEffectContext *ctx_here(void) {
    return &flux_thread_ctx_tls;
}
#endif

#define flux_thread_ctx (*ctx_here())

void flux_effects_init(void) {
#if defined(__APPLE__) && defined(__aarch64__)
    uintptr_t thread;
    __asm__("mrs %0, TPIDRRO_EL0" : "=r"(thread));
    flux_ctx_owner.ctx = &flux_thread_ctx_tls;
    flux_ctx_owner.thread = thread;
#endif
}
#ifdef FLUX_DEBUG
static FLUX_TLS int flux_thread_ctx_capture_transferred;
#endif

typedef struct FluxEffectContextSnapshot {
    FluxEffectContext ctx;
#ifdef FLUX_DEBUG_HEAP
    const void *thread; /* the capturing thread's flux_snapshot_thread */
#endif
} FluxEffectContextSnapshot;

#ifdef FLUX_DEBUG_HEAP
/* Its address tells threads apart. */
static FLUX_TLS char flux_snapshot_thread;

/* A snapshot is restored and released on whichever worker runs its fiber.
 * On a thread other than the one that captured it, a field still counted
 * by that thread alone would have its count changed on two threads. */
static void flux_effect_context_check_crossing(const FluxEffectContextSnapshot *snapshot,
                                               const char *operation) {
    if (snapshot->thread == &flux_snapshot_thread) return;
    const FluxEffectContext *ctx = &snapshot->ctx;
    const char *field = NULL;
    if (flux_rc_is_thread_local(ctx->current_evv)) field = "evidence vector";
    else if (flux_rc_is_thread_local(ctx->yield_evv)) field = "yield evidence";
    else if (flux_rc_is_thread_local(ctx->clause)) field = "clause";
    else if (flux_rc_is_thread_local(ctx->op_arg)) field = "operation argument";
    else if (flux_rc_is_thread_local(ctx->op_state)) field = "handler state";
    for (int32_t i = 0; !field && i < ctx->conts_count && i < FLUX_EFFECT_CONTS_MAX; i++) {
        if (flux_rc_is_thread_local(ctx->conts[i])) field = "continuation";
    }
    if (!field) return;
    char message[200];
    int len = snprintf(message, sizeof message,
                       "an effect context captured on one thread was %s on another "
                       "while its %s was counted by the first thread alone",
                       operation, field);
    if (len < 0) len = 0;
    if ((size_t)len >= sizeof message) len = (int)sizeof message - 1;
    flux_heap_fault(message, (uint32_t)len);
}
#endif

void flux_effect_context_reset(void);

static void flux_effect_context_dup_fields(const FluxEffectContext *ctx) {
    flux_dup(ctx->clause);
    flux_dup(ctx->op_arg);
    flux_dup(ctx->op_state);
    for (int32_t i = 0; i < ctx->conts_count && i < FLUX_EFFECT_CONTS_MAX; i++) {
        flux_dup(ctx->conts[i]);
    }
    flux_dup(ctx->yield_evv);
    flux_dup(ctx->current_evv);
}

static void flux_effect_context_promote_fields(const FluxEffectContext *ctx) {
    flux_rc_promote(ctx->clause);
    flux_rc_promote(ctx->op_arg);
    flux_rc_promote(ctx->op_state);
    for (int32_t i = 0; i < ctx->conts_count && i < FLUX_EFFECT_CONTS_MAX; i++) {
        flux_rc_promote(ctx->conts[i]);
    }
    flux_rc_promote(ctx->yield_evv);
    flux_rc_promote(ctx->current_evv);
}

static void flux_effect_context_drop_fields(const FluxEffectContext *ctx) {
    flux_drop(ctx->clause);
    flux_drop(ctx->op_arg);
    flux_drop(ctx->op_state);
    for (int32_t i = 0; i < ctx->conts_count && i < FLUX_EFFECT_CONTS_MAX; i++) {
        flux_drop(ctx->conts[i]);
    }
    flux_drop(ctx->yield_evv);
    flux_drop(ctx->current_evv);
}

#ifdef FLUX_DEBUG
static int flux_effect_context_has_tagged_fields(const FluxEffectContext *ctx) {
    if (ctx->clause != 0 || ctx->op_arg != 0 || ctx->op_state != 0 ||
        ctx->yield_evv != 0 || ctx->current_evv != 0) {
        return 1;
    }
    for (int32_t i = 0; i < ctx->conts_count && i < FLUX_EFFECT_CONTS_MAX; i++) {
        if (ctx->conts[i] != 0) return 1;
    }
    return 0;
}
#endif

void *flux_effect_context_capture(void) {
    FluxEffectContextSnapshot *snapshot =
        (FluxEffectContextSnapshot *)malloc(sizeof(FluxEffectContextSnapshot));
    if (!snapshot) return NULL;
    snapshot->ctx = flux_thread_ctx;
    /* The scheduler restores and releases a snapshot on whichever worker
     * runs its fiber, while this thread keeps using the same values. */
    flux_effect_context_promote_fields(&snapshot->ctx);
    flux_effect_context_dup_fields(&snapshot->ctx);
#ifdef FLUX_DEBUG_HEAP
    snapshot->thread = &flux_snapshot_thread;
#endif
#ifdef FLUX_DEBUG
    flux_thread_ctx_capture_transferred = 1;
#endif
    return snapshot;
}

void flux_effect_context_restore(void *snapshot_raw) {
    flux_effect_context_reset();
    if (!snapshot_raw) return;
    FluxEffectContextSnapshot *snapshot = (FluxEffectContextSnapshot *)snapshot_raw;
#ifdef FLUX_DEBUG_HEAP
    flux_effect_context_check_crossing(snapshot, "restored");
#endif
    flux_thread_ctx = snapshot->ctx;
}

/* Reset only clears TLS bookkeeping. It does not drop fields: while a fiber is
 * running, TLS borrows references owned by that fiber's snapshot or by the
 * executing stack. Callers must capture/transfer any state that should survive
 * before calling this helper.
 */
void flux_effect_context_reset(void) {
#ifdef FLUX_DEBUG
    if (flux_effect_context_has_tagged_fields(&flux_thread_ctx) &&
        !flux_thread_ctx_capture_transferred) {
        fprintf(stderr,
                "flux_effect_context_reset: non-empty TLS effect context "
                "without prior capture\n");
        abort();
    }
    flux_thread_ctx_capture_transferred = 0;
#endif
    memset(&flux_thread_ctx, 0, sizeof(flux_thread_ctx));
}

void flux_effect_context_release(void *snapshot_raw) {
    if (!snapshot_raw) return;
    FluxEffectContextSnapshot *snapshot = (FluxEffectContextSnapshot *)snapshot_raw;
#ifdef FLUX_DEBUG_HEAP
    flux_effect_context_check_crossing(snapshot, "released");
#endif
    flux_effect_context_drop_fields(&snapshot->ctx);
    free(snapshot);
}

/* ── Evidence vector ───────────────────────────────────────────────── */

/*
 * Evidence: a list of entries, newest first. An evidence value points at its
 * newest entry, or is 0 when empty. Each entry is a FLUX_OBJ_EVIDENCE object
 * of EVV_ENTRY_WORDS pointer-tagged words:
 *   [0] htag       — effect tag (tagged int)
 *   [1] marker     — handler instance id (tagged int)
 *   [2] handler    — handler clause closure (tagged pointer)
 *   [3] parent_evv — the evidence the handle runs in: where it was
 *                    installed, or where a resume entered it again. It is
 *                    also the rest of the list.
 *   [4] state      — a cell holding a parameterized handler's state, or 0
 *                    when absent
 *   [5] kind       — where its clauses run (EVV_KIND_*)
 *
 * So the entries from a handle's down are the evidence its body runs under.
 *
 * @KI-246: an install adds one entry and shares the rest. The evidence was an
 * array, and each install copied every entry outside it, so nested installs
 * took time and memory in the square of their depth. Entries are never
 * written once built, so lists share their tails.
 */

#define EVV_ENTRY_WORDS  6
#define EVV_HTAG_OFF     0
#define EVV_MARKER_OFF   1
#define EVV_HANDLER_OFF  2
#define EVV_PARENT_OFF   3
#define EVV_STATE_OFF    4
#define EVV_TAIL_OFF     5  /* tagged int: the handle's kind, one of: */

/* Where a handle's clauses run (`aether::tail_resumptive::HandleKind`). */
#define EVV_KIND_CAPTURED      0 /* at the prompt, under the handle's evidence */
#define EVV_KIND_LAST_ACT_PURE 1 /* at the prompt, under the perform's */
#define EVV_KIND_IN_PLACE      2 /* at the perform, under the handle's */
#define EVV_KIND_IN_PLACE_PURE 3 /* at the perform, under the perform's */
#define EVV_KIND_LAST_ACT      4 /* at the prompt, under the handle's, flat resume */
/* @KI-258: added to the kind when no clause names `resume`
 * (`aether::tail_resumptive::FINAL_BIT`). A yield to such a handle is final:
 * the frames it unwinds build no continuation, and the clause gets none. */
#define EVV_KIND_FINAL         8
#define EVV_KIND_MASK          7

/* What code passing a yield on gives back: FLUX_YIELD_FINAL for a final
 * yield, so the compiled frames above take its path without a call (KI-258),
 * and the sentinel for any other. */
static inline int64_t yield_unwinds_with(void) {
    return flux_thread_ctx.yielding == 2 ? FLUX_YIELD_FINAL : FLUX_YIELD_SENTINEL;
}

/* The `resume` a prompt gives a clause (compose_into_closure's `mode`). */
#define RESUME_FLAT       0 /* runs the frames, under the caller's evidence */
#define RESUME_DELIMITS   1 /* under the captured evidence, in a new prompt */
#define RESUME_FLAT_UNDER 2 /* under the captured evidence, in no prompt */

/* ── Helpers ───────────────────────────────────────────────────────── */

/* The newest entry of `evv`, or NULL when it is empty. */
static int64_t *evv_entry(int64_t evv) {
    if (evv == 0 || !flux_is_ptr(evv)) return NULL;
    return (int64_t *)flux_untag_ptr(evv);
}

/* The entry after `entry`, the newest of the evidence it was installed over. */
static int64_t *evv_next(const int64_t *entry) {
    return evv_entry(entry[EVV_PARENT_OFF]);
}

/* An entry for the caller to fill. scan_fsize=0: rc.c's scanner releases the
 * handler, parent and state, and not the tagged ints beside them. */
static int64_t *evv_entry_alloc(void) {
    /* @KI-254: both callers write every word. */
    return (int64_t *)flux_gc_alloc_filled(EVV_ENTRY_WORDS * sizeof(int64_t), 0,
                                           FLUX_OBJ_EVIDENCE);
}

/* @KI-236: a parameterized handler's state is one cell per handle. The
 * entries copied into the evidence of a handle inside it share the cell, so a
 * resume that sets the state there sets it for the handle itself, and it is
 * still set when the inner handle returns. The cell takes the reference to
 * `value`. */
static int64_t state_cell_new(int64_t value) {
    /* @KI-254: every word is written below. */
    int64_t *cell = (int64_t *)flux_gc_alloc_filled(sizeof(int64_t), 1, FLUX_OBJ_CELL);
    cell[0] = value;
    return flux_tag_ptr(cell);
}

/* The state in an entry's cell, borrowed; 0 for a handler without one. */
static int64_t state_cell_value(int64_t slot) {
    return slot ? ((int64_t *)flux_untag_ptr(slot))[0] : 0;
}

static void evv_dup_owned_fields(const int64_t *entry) {
    flux_dup(entry[EVV_HANDLER_OFF]);
    flux_dup(entry[EVV_PARENT_OFF]);
    flux_dup(entry[EVV_STATE_OFF]);
}

/* ── Public API ────────────────────────────────────────────────────── */

void flux_unhandled_effect(const char *where, int64_t htag) {
    flux_debug_on_unhandled_effect(htag);
    fprintf(stderr, "%s: unhandled effect (htag=0x%llx)\n", where,
            (unsigned long long)(uint64_t)htag);
    flux_print_backtrace();
    abort();
}

int64_t flux_evv_get(void) {
    return flux_thread_ctx.current_evv;
}

void flux_evv_set(int64_t evv) {
    flux_thread_ctx.current_evv = evv;
}

/*
 * A panic caught by a try leaves through no prompt: each handle it skipped
 * never put back the evidence it replaced. A catch point saves the evidence
 * it starts under, and puts it back when a panic reaches it, with no yield
 * left in flight. The evidence of the skipped handles is not released.
 */
int64_t flux_effect_catch_point(void) {
    return flux_thread_ctx.current_evv;
}

void flux_effect_unwound(int64_t evv) {
    flux_thread_ctx.current_evv = evv;
    if (flux_thread_ctx.yielding == 0) {
        return;
    }
    flux_drop(flux_thread_ctx.op_arg);
    flux_drop(flux_thread_ctx.op_state);
    for (int32_t i = 0; i < flux_thread_ctx.conts_count; i++) {
        flux_drop(flux_thread_ctx.conts[i]);
    }
    flux_thread_ctx.yielding    = 0;
    flux_thread_ctx.marker      = 0;
    flux_thread_ctx.clause      = 0;
    flux_thread_ctx.op_arg      = 0;
    flux_thread_ctx.op_state    = 0;
    flux_thread_ctx.op_arity    = 0;
    flux_thread_ctx.clause_tail_resumptive = 0;
    flux_thread_ctx.conts_count = 0;
    flux_thread_ctx.yield_evv   = 0;
}

int64_t flux_fresh_marker(void) {
    flux_thread_ctx.marker_counter++;
    return flux_tag_int((int64_t)flux_thread_ctx.marker_counter);
}

/*
 * `evv` with an entry added in front: the evidence a handle's body runs
 * under. @KI-246: one allocation, whatever is installed outside it.
 */
int64_t flux_evv_insert(int64_t evv, int64_t htag, int64_t marker, int64_t handler, int64_t state,
                        int64_t tail_resumptive) {
    int64_t *entry = evv_entry_alloc();
    entry[EVV_HTAG_OFF]    = htag;
    entry[EVV_MARKER_OFF]  = marker;
    entry[EVV_HANDLER_OFF] = handler;
    entry[EVV_PARENT_OFF]  = evv;
    entry[EVV_STATE_OFF]   = state ? state_cell_new(state) : 0;
    entry[EVV_TAIL_OFF]    = tail_resumptive;
    /* The handle gives the clause and the state; the parent stays the
     * caller's, so the entry takes a reference of its own. */
    flux_dup(evv);
    return flux_tag_ptr(entry);
}

/* The newest entry of `evv` for effect tag `htag`, or NULL. */
static int64_t *evv_lookup(int64_t evv, int64_t htag) {
    for (int64_t *entry = evv_entry(evv); entry; entry = evv_next(entry)) {
        if (entry[EVV_HTAG_OFF] == htag) return entry;
    }
    return NULL;
}

/* The entry of `evv` for the handle with `marker` (raw, not tagged), or
 * NULL. */
static int64_t *evv_lookup_by_marker(int64_t evv, int32_t marker) {
    for (int64_t *entry = evv_entry(evv); entry; entry = evv_next(entry)) {
        if ((int32_t)flux_untag_int(entry[EVV_MARKER_OFF]) == marker) return entry;
    }
    return NULL;
}

/* @KI-238: `evv` with a copy of `entry` added, whose parent is `evv`: a
 * handle entered again by a resume, in the context of whoever resumed it, as
 * Koka's `evv-insert` sets `ev.hevv`. It shares the entry's handler and
 * state cell. */
static int64_t evv_insert_entry(int64_t evv, const int64_t *entry) {
    /* @KI-246: one entry in front of `evv`, which it shares. */
    int64_t *copy = evv_entry_alloc();
    memcpy(copy, entry, EVV_ENTRY_WORDS * sizeof(int64_t));
    copy[EVV_PARENT_OFF] = evv;
    evv_dup_owned_fields(copy);
    return flux_tag_ptr(copy);
}

/*
 * The clause to run for operation `optag`. A handler of one operation stores
 * its clause in the entry; a handler of several stores a tuple
 * (optag0, clause0, optag1, clause1, ...), made by the compiler's
 * `make_clause_table`, and the clause is the one paired with `optag`.
 * @KI-185: the entry used to hold the first clause alone, whichever
 * operation was performed. Borrowed, as the entry's handler is.
 */
static int64_t evv_clause_for(int64_t handler, int64_t htag, int64_t optag) {
    if (!flux_is_ptr(handler)) return handler;
    void *ptr = flux_untag_ptr(handler);
    if (flux_obj_tag(ptr) != FLUX_OBJ_TUPLE) return handler;
    uint32_t arity = *(uint32_t *)((char *)ptr + 4);
    int64_t *elems = (int64_t *)((char *)ptr + 8);
    for (uint32_t i = 0; i + 1 < arity; i += 2) {
        if (elems[i] == optag) return elems[i + 1];
    }
    flux_unhandled_effect("evv_clause_for", htag);
    return 0;
}

/*
 * Perform an effect: set yield state and return sentinel.
 *
 * htag:  effect tag (tagged int)
 * optag: operation tag (tagged int), which picks the clause of a handler of
 *        several operations (evv_clause_for)
 * arg:   the performed argument (tagged value)
 * arity: user-visible arity of the op (0 for `() -> T`, 1 for `A -> T`).
 *        Needed so flux_yield_prompt can call the clause with the correct
 *        number of args: `(resume)` when arity=0 (no user arg) or
 *        `(resume, arg)` when arity=1.
 *
 * The caller must check flux_thread_ctx.yielding after every call and propagate
 * the sentinel + extend continuations as needed.
 */
/* Yields to the handler whose evidence entry is `entry`. flux_perform
 * calls it with the entry it has already looked up. */
static inline __attribute__((always_inline)) int64_t yield_to_entry(int64_t *entry, int64_t htag, int64_t optag, int64_t arg,
                                     int64_t arity) {
    int32_t m = (int32_t)flux_untag_int(entry[EVV_MARKER_OFF]);
    int64_t clause = evv_clause_for(entry[EVV_HANDLER_OFF], htag, optag);

    /* The perform gives `arg` to the context: the caller holds no reference
     * of its own afterwards, so the context's is the only one, released by
     * flux_yield_prompt after the clause call. */
    int64_t kind = flux_untag_int(entry[EVV_TAIL_OFF]);
    int is_final = (kind & EVV_KIND_FINAL) != 0;
    flux_thread_ctx.yielding    = is_final ? 2 : 1;
    flux_thread_ctx.marker      = m;
    flux_thread_ctx.clause      = clause;
    flux_thread_ctx.op_arg      = arg;
    /* The clause gets a reference of its own to the state: a resume with a
     * new one releases the entry's while the clause may still read it. */
    flux_thread_ctx.op_state    = state_cell_value(entry[EVV_STATE_OFF]);
    flux_dup(flux_thread_ctx.op_state);
    flux_thread_ctx.op_arity    = (int32_t)flux_untag_int(arity);
    /* @KI-243: only a clause that reads no evidence runs at the prompt under
     * the perform's. flux_perform runs an in-place handle's clauses itself. */
    kind &= EVV_KIND_MASK;
    flux_thread_ctx.clause_tail_resumptive =
        kind == EVV_KIND_LAST_ACT_PURE ? 1 : kind == EVV_KIND_LAST_ACT ? 2 : 0;
    flux_thread_ctx.conts_count = 0;
    /* Slice 5-tr-fix: capture the evv at yield time so the composed
     * continuation can re-install it on resume. Nested handlers rely on
     * this because an inner handle may unwind (restoring its parent evv)
     * before the outer handle's clause decides to resume into the inner
     * scope. */
    flux_thread_ctx.yield_evv         = flux_thread_ctx.current_evv;

    return is_final ? FLUX_YIELD_FINAL : FLUX_YIELD_SENTINEL;
}

int64_t flux_yield_to(int64_t htag, int64_t optag, int64_t arg, int64_t arity) {
    int64_t *entry = evv_lookup(flux_thread_ctx.current_evv, htag);
    if (!entry) {
        flux_unhandled_effect("flux_yield_to", htag);
    }
    return yield_to_entry(entry, htag, optag, arg, arity);
}

/*
 * Perform an effect using the direct (tail-resumptive) fast path.
 *
 * Instead of setting the yield flag and unwinding, this directly calls the
 * handler clause with (resume_closure, arg). The resume_closure is provided
 * by the caller (typically an identity function for tail-resumptive handlers).
 *
 * This is correct when the handler always calls resume in tail position.
 * For the general case (non-tail-resumptive), use flux_yield_to + yield checks.
 *
 * Legacy direct-perform fallback: when the handler clause short-circuits
 * (returns without invoking `resume`), naive direct-perform silently returns
 * the clause's value to the perform site — producing wrong answers because
 * the short-circuit should unwind the entire handle-block, not feed the
 * value back as the perform's result.
 *
 * Detecting the short-circuit requires the caller to set
 * `flux_thread_ctx.resume_called = 0` before calling flux_perform_direct, then check it
 * after. The `resume` closure passed in is synthesized by the compiler; when
 * it is the identity closure, we cannot observe whether it ran. To make the
 * observation possible without rewriting the compiler's closure synthesis,
 * the direct-perform path wraps the clause call in a shared-flag check:
 * short-circuit detection currently reports a structured runtime error so
 * the failure is loud and diagnosable, rather than silently corrupting the
 * result. The default native path uses yield checks for full continuation
 * support; this direct path remains as an opt-out/legacy fast path and keeps
 * loud diagnostics for handler shapes it cannot represent.
 */

/*
 * Shared counter used by the resume-shape detector. Each invocation of the
 * compiler-synthesised identity-resume closure increments it; after the
 * clause returns, flux_perform_direct inspects the counter to classify the
 * handler shape:
 *   - counter == 0 : short-circuit (non-TR discard-style)   → E1200
 *   - counter == 1 : tail-resumptive                         → ok
 *   - counter >= 2 : multi-shot                              → E1201
 *
 * Single-threaded today, fits the rest of the runtime's global-state model.
 * This is a concurrency blocker until resume/effect state becomes fiber-local
 * or is threaded through an explicit runtime context.
 */
/*
 * Replace the parameterized handler state stored against `marker` in the
 * current evidence vector. `resume(value, next_state)` gives `next_state`,
 * and the slot takes that reference over. A clause that passes the state it
 * was called with gave a copy, so releasing the old one leaves it alive; so
 * does the clause's own reference, for a clause that reads it afterwards.
 */
static void flux_update_state_for_marker(int32_t marker, int64_t next_state) {
    int64_t *entry = evv_lookup_by_marker(flux_thread_ctx.current_evv, marker);
    int64_t cell = entry ? entry[EVV_STATE_OFF] : 0;
    if (cell != 0) {
        /* @KI-236: into the handle's cell, which every evidence vector that
         * copied its entry shares. */
        int64_t *slot = &((int64_t *)flux_untag_ptr(cell))[0];
        int64_t previous = *slot;
        *slot = next_state;
        flux_drop(previous);
    } else {
        flux_drop(next_state);
    }
}

/*
 * Called by the compiler-emitted identity-resume closure. Bumps the counter
 * and returns its argument. When flux_perform_direct sees the counter in an
 * unsupported band after the clause returns, it reports a structured error.
 *
 * Kept for the legacy direct-perform path. The default native lowering routes
 * performs through flux_yield_to + prompt handling, which supports non-TR
 * unwinding and native multi-shot composition.
 */
int64_t flux_resume_mark_called(int64_t value) {
    flux_thread_ctx.resume_called += 1;
    return value;
}

/*
 * Closure-entry wrapper for flux_resume_mark_called.
 *
 * The compiler's MakeExternClosure LIR instruction emits a reference to
 * `<symbol>.closure_entry`, which the LLVM backend declares as an external
 * function with signature `i64 (i64 closure_raw, i8* args_ptr, i32 nargs)`.
 * C source can't contain `.` in identifiers, so we declare the wrapper with
 * an asm() label to give it the required LLVM symbol name.  On Mach-O the
 * assembler prefixes an underscore to C symbols; the asm() label must match
 * what the LLVM backend emits, including that platform-specific prefix.
 *
 * Portability note: this GNU/Clang asm-label spelling is only covered by the
 * Unix-like native toolchains used today. Windows/MSVC native support needs a
 * dedicated symbol-export strategy for closure-entry names containing dots.
 */
#if defined(__APPLE__)
#  define FLUX_CLOSURE_ENTRY_SYMBOL "_flux_resume_mark_called.closure_entry"
#else
#  define FLUX_CLOSURE_ENTRY_SYMBOL "flux_resume_mark_called.closure_entry"
#endif

int64_t flux_resume_mark_called_closure_entry(int64_t closure_raw, int64_t *args_ptr, int32_t nargs)
    __asm__(FLUX_CLOSURE_ENTRY_SYMBOL);

int64_t flux_resume_mark_called_closure_entry(int64_t closure_raw, int64_t *args_ptr, int32_t nargs) {
    (void)closure_raw;
    if (nargs >= 2 && flux_thread_ctx.direct_resume_marker != 0) {
        flux_update_state_for_marker(flux_thread_ctx.direct_resume_marker, args_ptr[1]);
    }
    return flux_resume_mark_called(args_ptr[0]);
}

static int64_t perform_in_place(FluxEffectContext *ctx, int64_t *entry, int64_t kind,
                                int64_t htag, int64_t optag, int64_t arg_given, int64_t arity);

int64_t flux_perform_direct(int64_t htag, int64_t optag, int64_t arg, int64_t resume, int64_t arity) {

    int64_t *entry = evv_lookup(flux_thread_ctx.current_evv, htag);

    if (!entry) {
        flux_unhandled_effect("flux_perform_direct", htag);
    }
    /* @KI-247: a clause that runs in place never calls its `resume`, so the
     * count below would call it a short-circuit. It runs as flux_perform
     * runs it, which gives it the cell it writes its state into. */
    int64_t kind = flux_untag_int(entry[EVV_TAIL_OFF]) & EVV_KIND_MASK;
    if (kind == EVV_KIND_IN_PLACE || kind == EVV_KIND_IN_PLACE_PURE) {
        return perform_in_place(&flux_thread_ctx, entry, kind, htag, optag, arg, arity);
    }

    int32_t marker = (int32_t)flux_untag_int(entry[EVV_MARKER_OFF]);
    int64_t clause = evv_clause_for(entry[EVV_HANDLER_OFF], htag, optag);
    int64_t state = state_cell_value(entry[EVV_STATE_OFF]);
    /* As in flux_yield_to: the clause's own reference to the state. */
    flux_dup(state);

    /* Save & reset the counter so nested performs don't confuse the detector. */
    int32_t saved_count = flux_thread_ctx.resume_called;
    int32_t saved_direct_marker = flux_thread_ctx.direct_resume_marker;
    flux_thread_ctx.resume_called = 0;
    flux_thread_ctx.direct_resume_marker = marker;

    /*
     * Direct call: clause(resume, arg0, ..., argN).
     *
     * Today native direct-perform lowering only materializes zero-arg and
     * one-arg effect operations:
     *   - arity == 0: clause(resume)
     *   - arity == 1: clause(resume, arg)
     */
    int64_t argc = flux_untag_int(arity);
    int64_t result;
    if (state != 0 && argc <= 0) {
        int64_t args[2] = { resume, state };
        result = flux_call_closure_c(clause, args, 2);
    } else if (state != 0) {
        int64_t args[3] = { resume, arg, state };
        result = flux_call_closure_c(clause, args, 3);
    } else if (argc <= 0) {
        int64_t args[1] = { resume };
        result = flux_call_closure_c(clause, args, 1);
    } else {
        int64_t args[2] = { resume, arg };
        result = flux_call_closure_c(clause, args, 2);
    }

    /*
     * Classify the clause's resume behaviour:
     *   0  → short-circuit / discard (non-TR)                       E1200
     *   1  → tail-resumptive, correct answer in `result`             ok
     *   2+ → multi-shot (composed branches never materialise on the  E1201
     *        native fast path — the identity closure can't split
     *        execution into independent continuation tails).
     *
     * Both error bands require Phase 3 proper (yield-based unwinding
     * + multi-shot continuation composition) to lift the restriction.
     */
    if (flux_thread_ctx.resume_called == 0) {
        fprintf(stderr,
            "error[E1200]: Non-Tail-Resumptive Handler On Native\n"
            "\n"
            "A handler clause returned without invoking `resume`. This is\n"
            "the exception/short-circuit pattern, which the native backend\n"
            "cannot yet express — the short-circuit would need to unwind\n"
            "the entire handle-block, which requires continuation-capture\n"
            "support planned for Proposal 0162 Phase 3 proper.\n"
            "\n"
            "The VM backend supports this shape. Run with --native disabled\n"
            "(the default) until Phase 3 lands.\n");
        flux_print_backtrace();
        abort();
    }
    if (flux_thread_ctx.resume_called >= 2) {
        fprintf(stderr,
            "error[E1201]: Multi-Shot Handler On Native\n"
            "\n"
            "A handler clause invoked `resume` more than once (%d times).\n"
            "Multi-shot effect handlers (search, backtracking,\n"
            "non-determinism) require composing the captured\n"
            "continuation into independent branches — the native backend's\n"
            "direct-dispatch fast path cannot express this today.\n"
            "\n"
            "Proposal 0162 Phase 3 proper adds multi-shot continuation\n"
            "composition via the yield/prompt runtime.  Until then the VM\n"
            "backend also does not support multi-shot (it enforces\n"
            "one-shot continuations), so this program has no valid\n"
            "execution path — the handler needs to be rewritten.\n",
            (int)flux_thread_ctx.resume_called);
        flux_print_backtrace();
        abort();
    }

    /* Restore the outer counter; we're now unwinding past this perform. */
    flux_thread_ctx.resume_called = saved_count;
    flux_thread_ctx.direct_resume_marker = saved_direct_marker;

    /* The clause only borrowed the argument the perform gave us, and the
     * state it was called with. */
    flux_drop(arg);
    flux_drop(state);

    return result;
}

static int64_t compose_into_closure(int mode, int takes_state);

/*
 * Extend the continuation chain during yield propagation.
 * Called by each function as it unwinds after detecting yield.
 *
 * cont: a closure representing "the rest of this function's computation"
 */
/* @KI-258: nothing resumes a final yield, so a frame's continuation is let
 * go at once. A compiled frame builds one only when the final yield reached
 * it as the plain sentinel, from a runtime function that tests the flag
 * (flux_try); the frames above take FLUX_YIELD_FINAL's path. Out of line, so
 * flux_yield_extend's own path keeps the shape it had: with the call inline,
 * every extend paid for a frame of its own. */
static __attribute__((noinline, cold)) int64_t extend_final(int64_t cont) {
    flux_drop(cont);
    return FLUX_YIELD_FINAL;
}

/* Adds `cont` to the frames of a yield that isn't final. Inlined into the
 * trampolines' loops, as flux_yield_extend was before it tested for a
 * final yield (KI-258). */
static inline __attribute__((always_inline)) void extend_frames(int64_t cont) {
    if (flux_thread_ctx.conts_count >= FLUX_EFFECT_CONTS_MAX) {
        /* Overflow: compose existing conts into one, then add the new one.
         * @KI-224: the fold is a frame like the others, called with one
         * value, so it never takes the handler's state, even when the
         * resume built from all the frames later does. */
        int64_t composed = compose_into_closure(RESUME_FLAT, 0);
        flux_thread_ctx.conts[0] = composed;
        flux_thread_ctx.conts_count = 1;
    }
    flux_thread_ctx.conts[flux_thread_ctx.conts_count++] = cont;
}

int64_t flux_yield_extend(int64_t cont) {
    if (__builtin_expect(flux_thread_ctx.yielding == 2, 0)) {
        return extend_final(cont);
    }
    extend_frames(cont);
    return FLUX_YIELD_SENTINEL;
}

/* ── In-place clauses (proposal 0205, part A) ──────────────────────── */

/*
 * @KI-243, @KI-244: a clause that resumes exactly once, as its last act, runs
 * where the perform was, called as a function under the evidence its handle
 * was installed under, as Koka's `under1` does. Its `resume` gives back its
 * argument, which is the perform's value, so nothing is captured, and a
 * clause that forwards to an outer handler is a call that returns.
 *
 * The two `resume`s are static closures, laid out as the compiler lays out
 * the closure of a function that captures nothing: a sticky count, so a copy
 * or a release of one does nothing.
 */
typedef struct {
    int32_t refcount;
    uint8_t scan_fsize;
    uint8_t obj_tag;
    uint16_t pad;
    void   *fn_ptr;
    int32_t remaining_arity;
    int32_t capture_count;
    int32_t applied_count;
    int32_t _pad;
} FluxStaticClosure;

static int64_t flux_resume_in_place_entry(int64_t closure_raw, int64_t *args_ptr, int32_t nargs) {
    (void)closure_raw;
    (void)nargs;
    return args_ptr[0];
}

/* @KI-247: an in-place perform copies and releases its state and argument,
 * and its clause releases the state it replaces: four reference-count
 * changes a perform, mostly on Ints, or on a block that stays alive. As
 * compiled code's flux_dup_inline and flux_drop_inline do
 * (src/llvm/codegen/prelude.rs), these skip an immediate and change a count
 * one thread owns in place, and call the runtime only for a shared or sticky
 * count, or a last reference. The count is the first word of the 8-byte
 * header before the payload (rc.c); a block the debug heap has freed has
 * count 0, so it still reaches the runtime's check. */
#define PERFORM_RC_STICKY 0x40000000 /* rc.c's FLUX_RC_STICKY */

static inline int32_t *perform_rc_word(int64_t val) {
    return (int32_t *)((char *)flux_untag_ptr(val) - 8);
}

static inline void perform_dup(int64_t val) {
    if (!flux_is_ptr(val)) return;
    int32_t *word = perform_rc_word(val);
    int32_t rc = __atomic_load_n(word, __ATOMIC_RELAXED);
    if (rc > 0 && rc < PERFORM_RC_STICKY) {
        __atomic_store_n(word, rc + 1, __ATOMIC_RELAXED);
        return;
    }
    flux_dup(val);
}

static inline void perform_drop(int64_t val) {
    if (!flux_is_ptr(val)) return;
    int32_t *word = perform_rc_word(val);
    int32_t rc = __atomic_load_n(word, __ATOMIC_RELAXED);
    if (rc > 1 && rc < PERFORM_RC_STICKY) {
        __atomic_store_n(word, rc - 1, __ATOMIC_RELAXED);
        return;
    }
    flux_drop(val);
}

/* The cell of the clause running in place takes the reference to `state`.
 * @KI-247: a clause that runs in place writes its state with this where it
 * called `resume(v, s)`, and gives back `v` itself. The re-entry of a clause
 * that yielded sets `in_place_cell` first, so the write lands in the cell of
 * the entry it runs under (KI-236). */
void flux_in_place_set_state(int64_t state) {
    int64_t cell = flux_thread_ctx.in_place_cell;
    if (cell != 0) {
        int64_t *slot = &((int64_t *)flux_untag_ptr(cell))[0];
        int64_t previous = *slot;
        *slot = state;
        perform_drop(previous);
    } else {
        perform_drop(state);
    }
}

/* `resume(v, s)`: the cell takes the reference to `s`. */
static int64_t flux_resume_in_place_state_entry(int64_t closure_raw, int64_t *args_ptr,
                                                int32_t nargs) {
    (void)closure_raw;
    (void)nargs;
    flux_in_place_set_state(args_ptr[1]);
    return args_ptr[0];
}

static FluxStaticClosure flux_resume_in_place = {
    0x40000000, 0, FLUX_OBJ_CLOSURE, 0, (void *)flux_resume_in_place_entry, 1, 0, 0, 0,
};
static FluxStaticClosure flux_resume_in_place_state = {
    0x40000000, 0, FLUX_OBJ_CLOSURE, 0, (void *)flux_resume_in_place_state_entry, 2, 0, 0, 0,
};

static void in_place_wrap(int64_t marker, int64_t parent, int64_t cell, int64_t pure,
                          int64_t resumer_evv);

/*
 * The continuation of an in-place clause that yielded: what is left of the
 * clause, run again where it was. Koka's `under1x`. It runs the clause's
 * frames under its handle's evidence, as found in the evidence it is called
 * under, and puts that evidence back after them for the frames at the
 * perform. Payload: [inner, parent, cell, marker, pure]; the first three are
 * counted.
 */
static int64_t flux_in_place_reentry_entry(int64_t closure_raw, int64_t *args_ptr, int32_t nargs) {
    (void)nargs;
    int64_t *payload = (int64_t *)((char *)flux_untag_ptr(closure_raw) + 24);
    int64_t inner  = payload[0];
    int64_t parent = payload[1];
    int64_t cell   = payload[2];
    int64_t marker = payload[3];
    int64_t pure   = payload[4];

    int64_t w0 = flux_thread_ctx.current_evv;
    int64_t saved_cell = flux_thread_ctx.in_place_cell;
    /* The entry in the evidence this runs under, whose cell may be a copy
     * of its own (KI-236); the captured ones if it isn't there. */
    int64_t *entry = evv_lookup_by_marker(w0, (int32_t)flux_untag_int(marker));
    int64_t run_parent = entry ? entry[EVV_PARENT_OFF] : parent;
    int64_t run_cell = entry ? entry[EVV_STATE_OFF] : cell;
    if (!flux_untag_int(pure)) flux_thread_ctx.current_evv = run_parent;
    flux_thread_ctx.in_place_cell = run_cell;

    int64_t result = args_ptr[0];
    if (inner != 0) {
        int64_t arg_slot[1] = { result };
        result = flux_call_closure_c(inner, arg_slot, 1);
    }
    if (flux_thread_ctx.yielding != 0) {
        in_place_wrap(marker, parent, cell, pure, w0);
    }
    flux_thread_ctx.current_evv = w0;
    flux_thread_ctx.in_place_cell = saved_cell;
    return result;
}

/*
 * The clause yielded: the frames it extended are all its own, since the
 * perform that yielded started the chain afresh. Fold them into one closure
 * and put a re-entry around it, so whatever resumes them runs them in the
 * clause's place again. `resumer_evv` is the evidence of the frames below
 * the clause; a resumer installs the yield's evidence, so the yield takes it.
 */
static void in_place_wrap(int64_t marker, int64_t parent, int64_t cell, int64_t pure,
                          int64_t resumer_evv) {
    /* @KI-258: a final yield has no frames to wrap. */
    if (flux_thread_ctx.yielding == 2) return;
    int64_t inner = 0;
    if (flux_thread_ctx.conts_count == 1) {
        inner = flux_thread_ctx.conts[0];
        flux_thread_ctx.conts_count = 0;
    } else if (flux_thread_ctx.conts_count > 1) {
        /* A frame like the others, called with one value (KI-224). */
        inner = compose_into_closure(RESUME_FLAT, 0);
    }
    uint32_t size = 24 + (uint32_t)(5 * sizeof(int64_t));
    /* @KI-254: every word is written below, _pad included. */
    void *mem = flux_gc_alloc_filled(size, 3 /* inner, parent, cell */, FLUX_OBJ_CLOSURE);
    struct {
        void   *fn_ptr;
        int32_t remaining_arity;
        int32_t capture_count;
        int32_t applied_count;
        int32_t _pad;
        int64_t payload[5];
    } *clo = mem;
    clo->fn_ptr          = (void *)flux_in_place_reentry_entry;
    clo->remaining_arity = 1;
    clo->capture_count   = 3;
    clo->applied_count   = 0;
    clo->_pad            = 0;
    clo->payload[0]      = inner;
    clo->payload[1]      = parent;
    clo->payload[2]      = cell;
    clo->payload[3]      = marker;
    clo->payload[4]      = pure;
    flux_dup(parent);
    flux_dup(cell);
    flux_thread_ctx.conts[0] = flux_tag_ptr(mem);
    flux_thread_ctx.conts_count = 1;
    flux_thread_ctx.yield_evv = resumer_evv;
}

/* As the prompt's FLUX_RELEASED below: what the perform owns is released
 * when a panic in the clause unwinds through it, on POSIX, where the runtime
 * is built with `-fexceptions`. Windows releases it on the normal path only. */
#ifdef _WIN32
#define FLUX_PERFORM_RELEASED
#else
static void flux_perform_release(int64_t *val) { perform_drop(*val); }
#define FLUX_PERFORM_RELEASED __attribute__((cleanup(flux_perform_release)))
#endif

/*
 * Perform an effect. A handle whose clauses run in place has its clause
 * called here, and its value is the perform's; any other is yielded to
 * (flux_yield_to), and the caller's yield check takes it to the prompt.
 */
int64_t flux_perform(int64_t htag, int64_t optag, int64_t arg_given, int64_t arity) {
    /* @KI-247: read once, and handed to perform_in_place. */
    FluxEffectContext *ctx = &flux_thread_ctx;
    int64_t *entry = evv_lookup(ctx->current_evv, htag);
    if (!entry) {
        flux_unhandled_effect("flux_perform", htag);
    }
    /* The compiler writes the kind as a small tagged Int. */
    int64_t kind = (entry[EVV_TAIL_OFF] >> 1) & EVV_KIND_MASK;
    if (kind != EVV_KIND_IN_PLACE && kind != EVV_KIND_IN_PLACE_PURE) {
        return yield_to_entry(entry, htag, optag, arg_given, arity);
    }
    return perform_in_place(ctx, entry, kind, htag, optag, arg_given, arity);
}

/* What a closure's pointer points at: its entry, then the arguments it still
 * takes (src/llvm/codegen/closure.rs). */
typedef struct {
    int64_t (*fn_ptr)(int64_t, int64_t *, int32_t);
    int32_t remaining_arity;
} FluxClosureHead;

/* @KI-247: an in-place clause is called on every perform, and nearly always
 * with exactly the arguments it takes. flux_call_closure_c would then only
 * branch to its entry, after the frame and arity dispatch its other paths
 * need. Entries use the C convention, so the runtime calls the entry itself,
 * as flux_call_closure's exact path does, and leaves any other case to it. */
static inline int64_t call_clause(int64_t clause, int64_t *args, int32_t nargs) {
    const FluxClosureHead *head = flux_untag_ptr(clause);
    if (__builtin_expect(head->remaining_arity == nargs, 1)) {
        return head->fn_ptr(clause, args, nargs);
    }
    return flux_call_closure_c(clause, args, nargs);
}

/* @KI-247: the argument arrays below have a fixed size and only the runtime
 * writes them, so the stack protector their presence brings in guards
 * nothing, and costs a load and a compare on every perform. */
#if defined(__has_attribute)
#  if __has_attribute(no_stack_protector)
#    define FLUX_NO_STACK_PROTECTOR __attribute__((no_stack_protector))
#  endif
#endif
#ifndef FLUX_NO_STACK_PROTECTOR
#  define FLUX_NO_STACK_PROTECTOR
#endif

/* Kept out of flux_perform, so that a perform that yields doesn't pay for
 * this call's frame: its cleanups and argument arrays. */
static __attribute__((noinline)) FLUX_NO_STACK_PROTECTOR int64_t
perform_in_place(FluxEffectContext *ctx, int64_t *entry, int64_t kind, int64_t htag,
                 int64_t optag, int64_t arg_given, int64_t arity) {
    /* The clause only borrows the argument the perform gave, and the state
     * it is called with. */
    int64_t arg FLUX_PERFORM_RELEASED = arg_given;
    int64_t marker = entry[EVV_MARKER_OFF];
    int64_t clause = evv_clause_for(entry[EVV_HANDLER_OFF], htag, optag);
    int64_t parent = entry[EVV_PARENT_OFF];
    int64_t cell = entry[EVV_STATE_OFF];
    int64_t pure = kind == EVV_KIND_IN_PLACE_PURE;
    /* As in flux_yield_to: the clause's own reference to the state. */
    int64_t state FLUX_PERFORM_RELEASED = state_cell_value(cell);
    perform_dup(state);

    int64_t saved_evv = ctx->current_evv;
    int64_t saved_cell = ctx->in_place_cell;
    /* A clause runs in its handle's context: a perform in it reaches the
     * handlers outside the handle, never this one or one installed between
     * the handle and the perform. One that reads no evidence needs no
     * switch. */
    if (!pure) ctx->current_evv = parent;
    ctx->in_place_cell = cell;
    int64_t resume = flux_tag_ptr(cell != 0 ? (void *)&flux_resume_in_place_state.fn_ptr
                                            : (void *)&flux_resume_in_place.fn_ptr);

    int64_t argc = arity >> 1; /* a small tagged Int, from the compiler */
    int64_t result;
    if (state != 0 && argc <= 0) {
        int64_t args[2] = { resume, state };
        result = call_clause(clause, args, 2);
    } else if (state != 0) {
        int64_t args[3] = { resume, arg, state };
        result = call_clause(clause, args, 3);
    } else if (argc <= 0) {
        int64_t args[1] = { resume };
        result = call_clause(clause, args, 1);
    } else {
        int64_t args[2] = { resume, arg };
        result = call_clause(clause, args, 2);
    }
#ifdef _WIN32
    perform_drop(arg);
    perform_drop(state);
#endif

    if (ctx->yielding != 0) {
        in_place_wrap(marker, parent, cell, flux_tag_int(pure), saved_evv);
    }
    ctx->current_evv = saved_evv;
    ctx->in_place_cell = saved_cell;
    return result;
}

/*
 * Trampoline entry for a multi-cont composed resume closure.
 *
 * The closure captures a single int64 value — the tagged pointer to the
 * conts-array the compose step built. When the clause calls the composed
 * closure with (v), this entry:
 *   1. Reads the conts array from the captures.
 *   2. Calls cont_0(v), then cont_1(result), ..., cont_n(result).
 *   3. Returns the final result.
 *
 * Signature matches the standard closure-entry convention:
 *   (i64 closure, ptr args, i32 nargs) -> i64.
 *
 * Exposed under `flux_compose_trampoline.closure_entry` via an asm() label
 * so flux_make_closure can install it as a function pointer. The `.entry`
 * token can't appear in a C identifier, so we follow the same pattern as
 * flux_resume_mark_called_closure_entry in this file.
 *
 * See the portability note above: Windows/MSVC needs a separate spelling for
 * these exported closure-entry symbols.
 */
#if defined(__APPLE__)
#  define FLUX_COMPOSE_TRAMPOLINE_SYMBOL "_flux_compose_trampoline.closure_entry"
#else
#  define FLUX_COMPOSE_TRAMPOLINE_SYMBOL "flux_compose_trampoline.closure_entry"
#endif

int64_t flux_compose_trampoline_closure_entry(int64_t closure_raw, int64_t *args_ptr, int32_t nargs)
    __asm__(FLUX_COMPOSE_TRAMPOLINE_SYMBOL);

int64_t flux_compose_trampoline_closure_entry(int64_t closure_raw, int64_t *args_ptr, int32_t nargs) {
    (void)nargs; /* always 1 for a resume(v) call */

    /* Unpack captures: conts array plus target marker. FluxClosure layout mirrors
     * flux_rt.c / llvm/codegen/closure.rs — 24-byte header then payload. */
    void *clo_ptr = flux_untag_ptr(closure_raw);
    int64_t *payload = (int64_t *)((char *)clo_ptr + 24);
    /* [frame_0 .. frame_n-1, evidence, marker, mode]: the capture count, n
     * + 1, follows the entry and the arity in the closure's header. */
    int64_t count = ((int32_t *)((char *)clo_ptr + 12))[0] - 1;
    int64_t *frames = payload;
    int64_t captured_evv = payload[count];
    int32_t marker = (int32_t)flux_untag_int(payload[count + 1]);
    int mode = (int)flux_untag_int(payload[count + 2]);
    int delimits = mode == RESUME_DELIMITS;
    int64_t entry_evv = flux_thread_ctx.current_evv;
    int64_t run_evv = 0;

    /* @KI-225: run with this handler installed again, so a perform reaches
     * it even after its clause has returned, and a new state goes to its
     * entry. The prompt below puts the caller's evidence back and releases
     * this run's. @KI-238: only this handler's level, in the context of the
     * caller: the handles inside the continuation are entered again by the
     * re-entries their prompts left in it, each in the context of the one
     * outside it. Inside the clause, where the caller's evidence is the
     * handle's own parent, the captured evidence serves as it is. */
    if (delimits && captured_evv != 0) {
        int64_t *entry = evv_lookup_by_marker(captured_evv, marker);
        if (entry && (entry != evv_entry(captured_evv) || entry[EVV_PARENT_OFF] != entry_evv)) {
            run_evv = evv_insert_entry(entry_evv, entry);
        } else {
            run_evv = captured_evv;
            flux_dup(run_evv);
        }
        flux_thread_ctx.current_evv = run_evv;
    } else if (mode == RESUME_FLAT_UNDER) {
        /* @KI-243, @KI-244: the clause ran under its handle's evidence; the
         * frames it resumes run under the perform's, which hold this
         * handler's entry and its cell, the same ones, not copies: no prompt
         * comes after them, so a perform there goes on to the prompt that
         * ran the clause, and the stack stays flat. */
        flux_thread_ctx.current_evv = captured_evv;
    }

    if (nargs >= 2) {
        flux_update_state_for_marker(marker, args_ptr[1]);
    }

    int64_t result = args_ptr[0];
    for (int64_t i = 0; i < count; i++) {
        int64_t arg_slot[1] = { result };
        result = flux_call_closure_c(frames[i], arg_slot, 1);
        if (flux_thread_ctx.yielding != 0) {
            /* @KI-258: a final yield takes none of the frames left. */
            if (flux_thread_ctx.yielding != 2) {
                for (int64_t j = i + 1; j < count; j++) {
                    /* The closure keeps its own reference, for another
                     * resume of it; the context needs one to give away. */
                    flux_dup(frames[j]);
                    extend_frames(frames[j]);
                }
            }
            result = yield_unwinds_with();
            break;
        }
    }
    /* A deep handler is installed again around what `resume` runs: a perform
     * there is handled at this resume, and its clause's result is the value
     * `resume` returns, so the clause that called it goes on with that. */
    if (delimits) {
        return flux_yield_prompt(flux_tag_int((int64_t)marker), entry_evv, result, run_evv);
    }
    if (mode == RESUME_FLAT_UNDER && flux_thread_ctx.yielding == 0) {
        flux_thread_ctx.current_evv = entry_evv;
    }
    return result;
}

/*
 * Compose accumulated continuations into a single resume closure.
 *
 * Given conts[0..n], returns a closure that when called with a value v,
 * computes: cont_n(...(cont_1(cont_0(v))))
 *
 * i.e., cont_0 is the innermost (closest to perform), cont_n is outermost.
 *
 * Zero conts: returns None — the clause is expected not to call resume.
 * Single cont: returns it directly — no trampoline overhead.
 * Multiple conts: packages into an array and wraps in a trampoline closure.
 */
int64_t flux_compose_conts(void) {
    if (flux_thread_ctx.conts_count == 0) {
        return flux_make_none();
    }
    if (flux_thread_ctx.conts_count == 1 && flux_thread_ctx.op_state == 0) {
        int64_t result = flux_thread_ctx.conts[0];
        flux_thread_ctx.conts_count = 0;
        return result;
    }
    return compose_into_closure(RESUME_FLAT, flux_thread_ctx.op_state != 0);
}

/*
 * The `resume` a prompt hands its clause. Unlike a fold of pending frames
 * (flux_compose_conts), it delimits: what it runs is handled by this handler
 * again, so even a single continuation goes through the trampoline.
 */
int64_t flux_compose_resume(void) {
    if (flux_thread_ctx.conts_count == 0) {
        return flux_make_none();
    }
    return compose_into_closure(RESUME_DELIMITS, flux_thread_ctx.op_state != 0);
}

/* The `resume` of a clause that resumes only as its last act but runs under
 * its handle's evidence (EVV_KIND_LAST_ACT): flat, as flux_compose_conts's,
 * with the perform's evidence put back for the frames it runs. */
static int64_t flux_compose_flat_resume(void) {
    if (flux_thread_ctx.conts_count == 0) {
        return flux_make_none();
    }
    return compose_into_closure(RESUME_FLAT_UNDER, flux_thread_ctx.op_state != 0);
}

/* `mode`: RESUME_FLAT, RESUME_DELIMITS or RESUME_FLAT_UNDER. `takes_state`:
 * the closure is a resume a parameterized handler's clause calls as
 * resume(v, s). */
static int64_t compose_into_closure(int mode, int takes_state) {
    int32_t count = flux_thread_ctx.conts_count;
    int64_t marker = flux_tag_int((int64_t)flux_thread_ctx.marker);
    /* @KI-225: a delimiting resume keeps the evidence it was captured
     * under, the handler's and those inside it, with a reference of its
     * own: called after its clause has returned, it runs under them again,
     * not under its caller's. */
    int64_t evv = mode != RESUME_FLAT ? flux_thread_ctx.yield_evv : 0;
    flux_dup(evv);

    /* A trampoline closure built by hand, in the FluxClosure layout of
     * flux_rt.c: a 24-byte header, then [frame_0 .. frame_n-1, evidence,
     * marker, mode]. @KI-238: the frames are held in the closure itself,
     * so a composed resume costs one allocation; the frames and the
     * evidence are counted. tools/lldb/flux_lldb.py reads the frames from
     * here. */
    uint32_t words = (uint32_t)count + 3;
    uint32_t size = 24 + words * (uint32_t)sizeof(int64_t);
    /* @KI-254: every word is written below, _pad included. */
    void *mem = flux_gc_alloc_filled(size, (uint32_t)count + 1, FLUX_OBJ_CLOSURE);
    struct FluxClosureLayout {
        void   *fn_ptr;
        int32_t remaining_arity;
        int32_t capture_count;
        int32_t applied_count;
        int32_t _pad;
        int64_t payload[];
    };
    struct FluxClosureLayout *clo = (struct FluxClosureLayout *)mem;
    clo->fn_ptr          = (void *)flux_compose_trampoline_closure_entry;
    clo->remaining_arity = takes_state ? 2 : 1;
    clo->capture_count   = count + 1;
    clo->applied_count   = 0;
    clo->_pad            = 0;
    /* The context's references to the frames move into the closure. */
    for (int32_t i = 0; i < count; i++) {
        clo->payload[i] = flux_thread_ctx.conts[i];
    }
    flux_thread_ctx.conts_count = 0;
    clo->payload[count]     = evv;
    clo->payload[count + 1] = marker;
    clo->payload[count + 2] = flux_tag_int(mode);

    return flux_tag_ptr(mem);
}

/*
 * Check if currently yielding.
 * Returns the yielding flag (0, 1, or 2) for LLVM to branch on.
 */
int32_t flux_is_yielding(void) {
    return flux_thread_ctx.yielding;
}

/* ── Native async suspend bridge (proposal 0174 Phase 1b-vi-d) ─────── */

#define FLUX_ASYNC_MARKER (-174)

int64_t flux_async_suspend(int64_t request_id, int64_t resume_value) {
    flux_thread_ctx.yielding    = 1;
    flux_thread_ctx.marker      = FLUX_ASYNC_MARKER;
    flux_thread_ctx.clause      = 0;
    flux_thread_ctx.op_arg      = request_id;
    flux_thread_ctx.op_state    = resume_value;
    flux_thread_ctx.op_arity    = 1;
    flux_thread_ctx.clause_tail_resumptive = 0;
    flux_thread_ctx.conts_count = 0;
    flux_thread_ctx.yield_evv   = flux_thread_ctx.current_evv;
    return FLUX_YIELD_SENTINEL;
}

int32_t flux_async_is_suspended(void) {
    return flux_thread_ctx.yielding != 0 && flux_thread_ctx.marker == FLUX_ASYNC_MARKER;
}

int64_t flux_async_current_request(void) {
    return flux_thread_ctx.op_arg;
}

void flux_async_clear_suspend(void) {
    /* The async marker may have propagated through user effect prompts before
     * the scheduler observes it. In that case current_evv has been restored
     * to an outer handler, while yield_evv still records the handler chain at
     * the actual suspension site. Preserve that chain as the fiber's resume
     * context before clearing the transient yield payload. */
    flux_thread_ctx.current_evv = flux_thread_ctx.yield_evv;
    flux_thread_ctx.yielding    = 0;
    flux_thread_ctx.marker      = 0;
    flux_thread_ctx.clause      = 0;
    flux_thread_ctx.op_arg      = 0;
    flux_thread_ctx.op_state    = 0;
    flux_thread_ctx.op_arity    = 0;
    flux_thread_ctx.clause_tail_resumptive = 0;
    flux_thread_ctx.conts_count = 0;
    flux_thread_ctx.yield_evv   = 0;
}

/* A prompt's references released when their scope ends, which a caught
 * panic unwinding through the prompt reaches too (KI-133). The runtime is
 * built with `-fexceptions` on POSIX so the unwind runs the cleanup. Windows
 * unwinds with SEH, which does not, so there the prompt releases them by
 * hand on the normal path only. */
#ifdef _WIN32
#define FLUX_RELEASED
#else
static void flux_release_local(int64_t *val) { flux_drop(*val); }
#define FLUX_RELEASED __attribute__((cleanup(flux_release_local)))
#endif

/*
 * @KI-238: a prompt passes a yield for an outer handler on, as Koka's do,
 * with what it would have run wrapped in a re-entry: resuming it enters the
 * handle again around the frames below the prompt, which then meet the
 * prompt on their way out, as they would have. Koka's `yield-cont` in
 * `prompt`. The frames are held in the closure itself and run from there,
 * so a wrapped yield costs one allocation. Payload: [w1, w0, state,
 * frame_0 .. frame_n-1, marker]; the first 3 + n are counted. `w1` is
 * the evidence the handle's body ran under, whose last entry is the
 * handle's; `w0` the evidence outside it; `state` the handler's state when
 * the yield passed; frame_0 the innermost.
 */
#define REENTRY_FIXED 3
static int64_t flux_prompt_reentry_entry(int64_t closure_raw, int64_t *args_ptr, int32_t nargs) {
    (void)nargs;
    int64_t *payload = (int64_t *)((char *)flux_untag_ptr(closure_raw) + 24);
    int64_t w1     = payload[0];
    int64_t w0     = payload[1];
    int64_t state  = payload[2];
    int64_t *frames = &payload[REENTRY_FIXED];
    /* The capture count, after the entry and the arity in the closure's
     * header, is REENTRY_FIXED + n; the marker follows the frames. */
    int64_t count = ((int32_t *)((char *)flux_untag_ptr(closure_raw) + 12))[0] - REENTRY_FIXED;
    int64_t marker = frames[count];

    /* The handle runs in the context of whoever resumed it: Koka's
     * `if evv-eq(w0, w0') then w1 else evv-insert(w0', ev)`. */
    int64_t w0_now = flux_thread_ctx.current_evv;
    int64_t run;
    if (w0_now == w0) {
        run = w1;
        flux_dup(run);
    } else {
        run = evv_insert_entry(w0_now, evv_entry(w1));
    }
    /* @KI-236: each resume of a continuation starts with the state the
     * handler inside it had when it was captured, as Koka's
     * `prompt-local-var` writes it back. The cell is the handle's own. */
    if (state != 0) {
        int64_t cell = evv_entry(run)[EVV_STATE_OFF];
        if (cell != 0) {
            int64_t *slot = (int64_t *)flux_untag_ptr(cell);
            int64_t old = slot[0];
            flux_dup(state);
            slot[0] = state;
            flux_drop(old);
        }
    }
    flux_thread_ctx.current_evv = run;

    /* The frames, borrowed: the closure keeps them for another resume. */
    int64_t result = args_ptr[0];
    for (int64_t i = 0; i < count; i++) {
        int64_t arg_slot[1] = { result };
        result = flux_call_closure_c(frames[i], arg_slot, 1);
        if (flux_thread_ctx.yielding != 0) {
            /* @KI-258: a final yield takes none of the frames left. */
            if (flux_thread_ctx.yielding != 2) {
                for (int64_t j = i + 1; j < count; j++) {
                    flux_dup(frames[j]);
                    extend_frames(frames[j]);
                }
            }
            result = yield_unwinds_with();
            break;
        }
    }
    return flux_yield_prompt(marker, w0_now, result, run);
}

/* Wrap the frames extended so far in a re-entry of the handle `marker`
 * names, whose body ran under `own` (the reference passes to the
 * re-entry). Returns 0, taking nothing, if the handle's entry can't be
 * found. */
static int prompt_wrap(int64_t marker, int64_t saved_evv, int64_t own) {
    int32_t m = (int32_t)flux_untag_int(marker);
    int64_t w1 = 0;
    int64_t *own_entry = evv_entry(own);
    if (own_entry && (int32_t)flux_untag_int(own_entry[EVV_MARKER_OFF]) == m) {
        w1 = own;
    } else {
        /* The handle's body runs under evidence it didn't make itself (a
         * handle lowered without its own, or one whose entry isn't last):
         * rebuild its level from wherever its entry is. */
        int64_t *entry = evv_lookup_by_marker(own, m);
        if (!entry) entry = evv_lookup_by_marker(flux_thread_ctx.yield_evv, m);
        if (!entry) return 0;
        w1 = evv_insert_entry(saved_evv, entry);
        flux_drop(own);
    }

    int32_t count = flux_thread_ctx.conts_count;
    int64_t state = state_cell_value(evv_entry(w1)[EVV_STATE_OFF]);
    flux_dup(state);
    flux_dup(saved_evv);

    uint32_t words = (uint32_t)(REENTRY_FIXED + count + 1);
    uint32_t size = 24 + words * (uint32_t)sizeof(int64_t);
    /* @KI-254: every word is written below, _pad included. */
    void *mem = flux_gc_alloc_filled(size, (uint32_t)(REENTRY_FIXED + count), FLUX_OBJ_CLOSURE);
    struct {
        void   *fn_ptr;
        int32_t remaining_arity;
        int32_t capture_count;
        int32_t applied_count;
        int32_t _pad;
        int64_t payload[];
    } *clo = mem;
    clo->fn_ptr          = (void *)flux_prompt_reentry_entry;
    clo->remaining_arity = 1;
    clo->capture_count   = REENTRY_FIXED + count;
    clo->applied_count   = 0;
    clo->_pad            = 0;
    clo->payload[0]      = w1;
    clo->payload[1]      = saved_evv;
    clo->payload[2]      = state;
    /* The context's references to the frames move into the closure. */
    for (int32_t i = 0; i < count; i++) {
        clo->payload[REENTRY_FIXED + i] = flux_thread_ctx.conts[i];
    }
    clo->payload[REENTRY_FIXED + count] = marker;
    flux_thread_ctx.conts[0] = flux_tag_ptr(mem);
    flux_thread_ctx.conts_count = 1;
    /* What resumes the frames above starts them in the evidence outside
     * this handle; the re-entry adds the handle's level. */
    flux_thread_ctx.yield_evv = saved_evv;
    return 1;
}

/*
 * Prompt loop: check if a yield is targeted at this handler.
 *
 * marker:      this handler's marker (tagged int)
 * saved_evv:   the evidence vector before this handler was installed
 * body_result: the result of the handled body expression
 *
 * Returns:
 *   - body_result if not yielding (pure path)
 *   - the handler clause result if this marker matches
 *   - FLUX_YIELD_SENTINEL if yielding but marker doesn't match (propagate)
 */
int64_t flux_yield_prompt(int64_t marker, int64_t saved_evv, int64_t body_result,
                          int64_t own_evv) {
    int32_t m = (int32_t)flux_untag_int(marker);
    int64_t result = body_result;
    int64_t own FLUX_RELEASED = own_evv;
    /* The mode of the last clause this loop ran, or -1 before any. */
    int32_t clause_mode = -1;

    /* Prompt loop: handle re-yields that occur while invoking the clause.
     * A clause that calls `resume(v)` may trigger a nested perform inside
     * the composed continuation, which re-sets yielding=1. We catch the
     * re-yield here and run another iteration. */
    while (flux_thread_ctx.yielding != 0) {
        int is_ours = (flux_thread_ctx.marker == m);
        int64_t yield_evv_local = flux_thread_ctx.yield_evv;
        /* @KI-233: the evidence the handle was installed under. */
        int64_t handle_evv = saved_evv;

        if (!is_ours) {
            flux_thread_ctx.current_evv = saved_evv;
            if (flux_thread_ctx.marker == FLUX_ASYNC_MARKER) {
                /* A suspended fiber passes prompts as it did: the scheduler
                 * resumes it under the evidence it suspended in (proposal
                 * 0205, part C). That evidence may be this handle's. */
                own = 0;
                return FLUX_YIELD_SENTINEL;
            }
            if (clause_mode == 0 || flux_thread_ctx.yielding == 2) {
                /* @KI-258: a final yield takes no frames, so there are none
                 * to wrap in a re-entry.
                 * @KI-238: a clause that delimits runs outside its handle;
                 * the frames below its resume met a prompt of their own, the
                 * resume's, so what yields here is the clause's: it goes on
                 * as it is, as a Koka clause runs in its prompt's tail.
                 * @KI-251: the handle's evidence is released here, since
                 * Windows has no cleanup to release it. */
                flux_drop(own);
                own = 0;
                return yield_unwinds_with();
            }
            /* @KI-238: the body's frames, or those a flat resume ran: they
             * go on wrapped, to enter this handle again when resumed. */
            (void)prompt_wrap(marker, saved_evv, own);
            own = 0;
            return FLUX_YIELD_SENTINEL;
        }

        /* Keep the yield-site evv active for the duration of the clause
         * call so that any resume → composed-continuation → nested perform
         * finds the full installed handler chain (slice 5-tr-fix). */

        int64_t clause   = flux_thread_ctx.clause;
        int64_t op_arg FLUX_RELEASED   = flux_thread_ctx.op_arg;
        int64_t op_state FLUX_RELEASED = flux_thread_ctx.op_state;
        int32_t op_arity = flux_thread_ctx.op_arity;
        int32_t tail_resumptive = flux_thread_ctx.clause_tail_resumptive;
        int64_t yield_evv = yield_evv_local;
        /* @KI-258: a final yield's frames are gone, and the evidence they
         * held may be with them, so its clause, which gets no resume, runs
         * under its handle's. */
        int is_final = flux_thread_ctx.yielding == 2;
        clause_mode = tail_resumptive;

        /* Build the resume closure from accumulated continuations. A clause
         * that only resumes as its last act has nothing to come back to, so
         * a perform inside its resume can go on to this loop instead of a
         * prompt of its own: a loop of such performs keeps a flat stack. */
        int64_t resume_cont FLUX_RELEASED =
            tail_resumptive == 1   ? flux_compose_conts()
            : tail_resumptive == 2 ? flux_compose_flat_resume()
                                   : flux_compose_resume();

        /* Clear yield state so the clause sees a clean slate (it may re-yield). */
        flux_thread_ctx.yielding    = 0;
        flux_thread_ctx.marker      = 0;
        flux_thread_ctx.clause      = 0;
        flux_thread_ctx.op_arg      = 0;
        flux_thread_ctx.op_state    = 0;
        flux_thread_ctx.op_arity    = 0;
        flux_thread_ctx.clause_tail_resumptive = 0;
        flux_thread_ctx.conts_count = 0;
        flux_thread_ctx.yield_evv         = 0;

        /* Re-install the evv that was active at the yield site so the clause
         * — including any resume it calls into the composed continuation —
         * sees the full handler chain the yield was performed under (slice
         * 5-tr-fix: matters for nested handlers where an inner handle may
         * have unwound before the outer prompt decides to resume).
         *
         * @KI-233: only for a tail-resumptive clause that reads no evidence,
         * whose resume above installs none of its own. Any other clause runs
         * under the evidence its handle was installed under, as a deep
         * handler's clause runs outside it: a perform there reaches the
         * handlers outside the handle, its own effect's included, not this
         * one or those between it and the perform. Its resume installs the
         * yield-site evidence for the code it runs (KI-243). */
        flux_thread_ctx.current_evv = tail_resumptive == 1 && !is_final ? yield_evv : handle_evv;

        /* Call the handler clause: clause(resume, [arg], [state]).
         * op_arg carries the reference the perform gave flux_yield_to.
         * The clause receives it as a borrowed argument and will flux_dup
         * it if it needs to store it. We drop our owned reference after
         * the clause returns (regardless of which branch ran). */
        if (op_state != 0 && op_arity <= 0) {
            int64_t args[2] = { resume_cont, op_state };
            result = flux_call_closure_c(clause, args, 2);
        } else if (op_state != 0) {
            int64_t args[3] = { resume_cont, op_arg, op_state };
            result = flux_call_closure_c(clause, args, 3);
        } else if (op_arity <= 0) {
            int64_t args[1] = { resume_cont };
            result = flux_call_closure_c(clause, args, 1);
        } else {
            int64_t args[2] = { resume_cont, op_arg };
            result = flux_call_closure_c(clause, args, 2);
        }
        /* Release the reference the perform gave flux_yield_to, and the
         * resume: the clause only borrowed it, and a later step of the
         * clause that still needs it holds a reference of its own. The same
         * for the clause's reference to the state. */
#ifdef _WIN32
        flux_drop(op_arg);
        flux_drop(resume_cont);
        flux_drop(op_state);
#endif
        /* Loop: if the clause re-yielded (resume inside triggered a nested
         * perform targeting this same handler), iterate. Otherwise exit. */
    }

    /* No more yields — restore parent evv and return the final value. The
     * handle's own evidence goes with it; a yield passed on above took it
     * into the re-entry, or keeps it for a fiber suspended under it. */
    flux_thread_ctx.current_evv = saved_evv;
#ifdef _WIN32
    flux_drop(own);
#endif
    return result;
}
