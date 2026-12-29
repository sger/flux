/*
 * rc.c — Flux Aether RC: Perceus-inspired reference counting.
 *
 * Inspired by Koka's kklib runtime (Perceus RC). Every heap-allocated
 * object has an 8-byte FluxHeader at ptr - 8 containing:
 *   - _Atomic(int32_t) refcount  (sign-bit-encoded, see below)
 *   - uint8_t scan_fsize  (number of child tagged fields to scan on drop;
 *                          arrays and map nodes count theirs in the payload)
 *   - uint8_t obj_tag     (FLUX_OBJ_STRING, FLUX_OBJ_ARRAY, etc.)
 *   - uint8_t progress    (the stackless drop's field index)
 *   - uint8_t size_class  (the block's free-list class, 0 for none, plus
 *                          FLUX_FROM_CHUNK for a chunk block)
 *
 * Memory layout:
 *   ┌─────────────────────────┐  ← malloc'd or chunk block
 *   │  FluxHeader (8 bytes)   │
 *   │  ├─ refcount            │
 *   │  ├─ scan_fsize          │
 *   │  ├─ obj_tag             │
 *   │  ├─ progress            │
 *   │  └─ size_class          │
 *   ├─────────────────────────┤
 *   │  payload                │  ← returned pointer
 *   └─────────────────────────┘
 *
 * Hybrid atomic-on-share refcount (proposal 0174 Phase 1a-iv):
 *
 *   Sign-bit encoding (Lean 4 / Koka scheme):
 *     rc >  0 — single-threaded mode. rc = number of references. Owner
 *               thread increments/decrements with relaxed atomics; on x86
 *               this compiles to plain `mov`. No cross-thread cost.
 *     rc <  0 — thread-shared mode. -rc = number of references. dup uses
 *               relaxed atomic fetch_sub (more refs → more negative); drop
 *               uses acq_rel atomic fetch_add. The last drop (transition
 *               to 0) is the synchronization point: acquire pairs with the
 *               releases of every prior drop so the final freeing thread
 *               sees all writes that happened-before any reference release.
 *     rc == 0 — ready to free in either mode.
 *
 *   Promotion (ST → MT) happens at explicit cross-worker boundaries
 *   (`Channel.send`, `Task.spawn`) via flux_rc_promote_deep. While the
 *   object is ST, the LLVM-emitted inline `rc == 1` uniqueness checks
 *   (in src/llvm/codegen/prelude.rs) work as before because rc=1 means
 *   "1 ST owner = unique." Once promoted, every rc < 0 fails those
 *   inline checks and falls back to flux_drop / fresh allocation, which
 *   then takes the atomic path.
 *
 * Mixing atomic (this file) and non-atomic (LLVM-emitted) accesses to the
 * same word is sound here because the modes do not overlap in practice:
 * while rc > 0, only the owning thread reads/writes; while rc < 0, only
 * flux_dup/flux_drop touch the field, and they use atomic ops. The
 * publication of an MT object (the negation in flux_rc_promote_deep) is
 * the synchronization point that gives every other thread a happens-after
 * view of the prior ST writes.
 *
 * Phase 7 (Proposal 0140): bump allocation. The thread that inits owns the
 * heap: its blocks of up to 256 bytes come from size-class free lists, else
 * from 1 MB chunks it bumps through, and go back on those lists when freed.
 * Larger blocks, and every block of other threads, come from malloc (see
 * "Heap" below).
 */

#include "flux_rt.h"
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <stddef.h>

/* ── FluxHeader ────────────────────────────────────────────────────── */

typedef struct {
    _Atomic(int32_t) refcount;  /* sign-bit-encoded; see top-of-file comment */
    uint8_t  scan_fsize;        /* number of child tagged fields to scan */
    uint8_t  obj_tag;           /* FLUX_OBJ_STRING, FLUX_OBJ_ARRAY, etc. */
    uint8_t  progress;          /* see save_progress */
    uint8_t  size_class;        /* see "Heap"; 0 = never recycled */
} FluxHeader;

/* ── Refcount helpers ──────────────────────────────────────────────── */

static inline int32_t rc_load_relaxed(FluxHeader *hdr) {
    return atomic_load_explicit(&hdr->refcount, memory_order_relaxed);
}

static inline void rc_store_relaxed(FluxHeader *hdr, int32_t v) {
    atomic_store_explicit(&hdr->refcount, v, memory_order_relaxed);
}

/*
 * A thread-local count (rc > 0) is changed only by the thread that owns its
 * value. ThreadSanitizer treats every atomic access as race-free, so in its
 * build the change is a plain write: a second thread that changes it without
 * synchronising with the owner is then a data race it reports (audit L7).
 * Generated code changes a thread-local count in place without calling here
 * (flux_dup_inline and flux_drop_inline in src/llvm/codegen/prelude.rs), and
 * it is not built with ThreadSanitizer, so those changes go unseen
 * (KI-159).
 */
static inline void rc_store_local(FluxHeader *hdr, int32_t v) {
#ifdef FLUX_TSAN_COUNTS
    *(int32_t *)&hdr->refcount = v;
#else
    rc_store_relaxed(hdr, v);
#endif
}

/*
 * A count at or past FLUX_RC_STICKY in either mode never changes again, and
 * its block is never freed. Static objects the compiler emits (string
 * literals, closures of top-level functions) start there: they are read-only
 * and have no debug-heap prefix, so the test comes before anything else
 * touches the header. A heap count that grows to the boundary sticks too,
 * instead of overflowing into the other mode (audit L8).
 */
#define FLUX_RC_STICKY 0x40000000

static inline int rc_sticky(int32_t rc) {
    return rc >= FLUX_RC_STICKY || rc <= -FLUX_RC_STICKY;
}

/* _Static_assert is C11; MSVC uses static_assert in C mode. */
#if defined(_MSC_VER)
static_assert(sizeof(FluxHeader) == 8, "FluxHeader must be 8 bytes");
#else
_Static_assert(sizeof(FluxHeader) == 8, "FluxHeader must be 8 bytes");
#endif

#define FLUX_HEADER_SIZE  sizeof(FluxHeader)
#define FLUX_ALIGN        8

static inline FluxHeader *header_of(void *payload) {
    return (FluxHeader *)((char *)payload - FLUX_HEADER_SIZE);
}

static inline size_t align_up(size_t n, size_t align) {
    return (n + align - 1) & ~(align - 1);
}

/* ── Debug heap (0188 S10c) ─────────────────────────────────────────── */

/*
 * Built with -DFLUX_DEBUG_HEAP into libflux_rt_debug.a, which
 * `flux --debug-heap` links instead of libflux_rt.a. Generated code is the
 * same: no thread owns chunks, so the inline bump never fits and every block
 * is malloc'd here behind a prefix that records where it was allocated.
 *
 *   ┌──────────────────────────┐
 *   │ FluxDebugPrefix          │  magic, size, allocation and free sites
 *   ├──────────────────────────┤
 *   │ FluxHeader (8 bytes)     │
 *   ├──────────────────────────┤
 *   │ payload                  │
 *   └──────────────────────────┘
 *
 * A freed block is never given back: it keeps rc 0, its payload is filled
 * with 0xDEAD…, an odd word that reads as an Int and never as a pointer,
 * and its free site is recorded. The next dup or drop of it stops the
 * program with both sites and the Flux trace.
 */
#ifdef FLUX_DEBUG_HEAP

#define FLUX_SITE_DEPTH  16
#define FLUX_LIVE_MAGIC  0x464c55584c495645ull  /* "FLUXLIVE" */
#define FLUX_FREED_MAGIC 0x464c555846524545ull  /* "FLUXFREE" */
#define FLUX_POISON      0xDEADDEADDEADDEADull

typedef struct FluxDebugPrefix {
    uint64_t  magic;
    uint64_t  size;   /* aligned payload bytes */
    uintptr_t alloc_site[FLUX_SITE_DEPTH];
    uintptr_t free_site[FLUX_SITE_DEPTH];
    /* The live list, in allocation order (0190 S15). */
    struct FluxDebugPrefix *prev;
    struct FluxDebugPrefix *next;
} FluxDebugPrefix;

#if defined(_MSC_VER)
static_assert(sizeof(FluxDebugPrefix) % 8 == 0, "FluxDebugPrefix keeps 8-byte alignment");
#else
_Static_assert(sizeof(FluxDebugPrefix) % 8 == 0, "FluxDebugPrefix keeps 8-byte alignment");
#endif

/* Implemented in Rust (src/runtime/backtrace_abi.rs). */
void   flux_capture_site(uintptr_t *out, size_t len);
size_t flux_describe_site(const uintptr_t *site, size_t len, char *buf, size_t cap);

static inline FluxDebugPrefix *prefix_of(FluxHeader *hdr) {
    return (FluxDebugPrefix *)((char *)hdr - sizeof(FluxDebugPrefix));
}

/* Every block not yet freed, so that the end of the program can name the
 * ones nothing dropped (0190 S15). Task workers allocate too, hence the
 * lock; a spinlock, because MSVC has no pthreads and the sections are a few
 * pointer writes. */
static FluxDebugPrefix *live_first = NULL;
static FluxDebugPrefix *live_last  = NULL;
static size_t           live_count = 0;
static atomic_flag      live_lock  = ATOMIC_FLAG_INIT;
/* Every block allocated and freed so far, for FLUX_HEAP_STATS (0189 F3-0).
 * In-place reuse goes through neither, so a reused cell counts once. */
static size_t           heap_allocs = 0;
static size_t           heap_frees  = 0;
/* The payload bytes of every block allocated, so a test can see what an
 * operation allocates grow with its input (KI-246). */
static size_t           heap_bytes  = 0;

static void live_lock_acquire(void) {
    while (atomic_flag_test_and_set_explicit(&live_lock, memory_order_acquire)) {
    }
}

static void live_lock_release(void) {
    atomic_flag_clear_explicit(&live_lock, memory_order_release);
}

static void live_link(FluxDebugPrefix *prefix) {
    live_lock_acquire();
    prefix->prev = live_last;
    prefix->next = NULL;
    if (live_last) {
        live_last->next = prefix;
    } else {
        live_first = prefix;
    }
    live_last = prefix;
    live_count++;
    heap_allocs++;
    heap_bytes += prefix->size;
    live_lock_release();
}

static void live_unlink(FluxDebugPrefix *prefix) {
    live_lock_acquire();
    if (prefix->prev) {
        prefix->prev->next = prefix->next;
    } else {
        live_first = prefix->next;
    }
    if (prefix->next) {
        prefix->next->prev = prefix->prev;
    } else {
        live_last = prefix->prev;
    }
    prefix->prev = prefix->next = NULL;
    live_count--;
    heap_frees++;
    live_lock_release();
}

static FluxHeader *debug_alloc(size_t aligned) {
    FluxDebugPrefix *prefix =
        (FluxDebugPrefix *)malloc(sizeof(FluxDebugPrefix) + FLUX_HEADER_SIZE + aligned);
    if (!prefix) {
        fprintf(stderr, "flux_gc_alloc: out of memory (%zu bytes)\n", aligned);
        abort();
    }
    prefix->magic = FLUX_LIVE_MAGIC;
    prefix->size  = aligned;
    flux_capture_site(prefix->alloc_site, FLUX_SITE_DEPTH);
    memset(prefix->free_site, 0, sizeof prefix->free_site);
    live_link(prefix);
    return (FluxHeader *)(prefix + 1);
}

/* Quarantines a block instead of freeing it. */
static void debug_free(FluxHeader *hdr) {
    FluxDebugPrefix *prefix = prefix_of(hdr);
    if (prefix->magic != FLUX_LIVE_MAGIC) return;
    live_unlink(prefix);
    prefix->magic = FLUX_FREED_MAGIC;
    flux_capture_site(prefix->free_site, FLUX_SITE_DEPTH);
    rc_store_relaxed(hdr, 0);
    hdr->scan_fsize = 0;
    uint64_t *payload = (uint64_t *)((char *)hdr + FLUX_HEADER_SIZE);
    for (uint64_t i = 0; i < prefix->size / 8; i++) {
        payload[i] = FLUX_POISON;
    }
}

static const char *debug_kind(uint8_t obj_tag) {
    switch (obj_tag) {
        case FLUX_OBJ_STRING:   return "a String";
        case FLUX_OBJ_ADT:      return "a constructor value";
        case FLUX_OBJ_TUPLE:    return "a tuple";
        case FLUX_OBJ_ARRAY:    return "an Array";
        case FLUX_OBJ_CLOSURE:  return "a closure";
        case FLUX_OBJ_BIGINT:   return "a BigInt";
        case FLUX_OBJ_EVIDENCE: return "an effect handler";
        case FLUX_OBJ_FLOAT:    return "a Float";
        case FLUX_OBJ_THUNK:    return "a thunk";
        case FLUX_OBJ_MAP:      return "a Map node";
        case FLUX_OBJ_CELL:     return "a handler's state";
        default:                return "a value";
    }
}

/* Stops the program at an operation on a freed block. */
static void debug_check(FluxHeader *hdr, const char *operation) {
    FluxDebugPrefix *prefix = prefix_of(hdr);
    if (prefix->magic != FLUX_FREED_MAGIC) return;
    char allocated[512], freed[512], message[1200];
    flux_describe_site(prefix->alloc_site, FLUX_SITE_DEPTH, allocated, sizeof allocated);
    flux_describe_site(prefix->free_site, FLUX_SITE_DEPTH, freed, sizeof freed);
    int len = snprintf(message, sizeof message,
                       "use after free: %s %s that was already freed "
                       "(allocated at %s, freed at %s)",
                       operation, debug_kind(hdr->obj_tag), allocated, freed);
    if (len < 0) len = 0;
    if ((size_t)len >= sizeof message) len = (int)sizeof message - 1;
    flux_heap_fault(message, (uint32_t)len);
}

#define DEBUG_CHECK(hdr, operation) debug_check((hdr), (operation))

#define FLUX_LEAK_SITES 10

void flux_debug_heap_report_stats(void) {
    const char *wanted = getenv("FLUX_HEAP_STATS");
    if (!wanted || !*wanted || strcmp(wanted, "0") == 0) return;
    live_lock_acquire();
    size_t allocs = heap_allocs, frees = heap_frees, live = live_count, bytes = heap_bytes;
    live_lock_release();
    fprintf(stderr, "heap: allocs=%zu frees=%zu live=%zu bytes=%zu\n", allocs, frees, live, bytes);
    fflush(stderr);
}

void flux_debug_heap_report_leaks(void) {
    /* Opt-in while nearly every program still leaks (KI-119, KI-121):
     * --debug-heap alone stays a use-after-free check. */
    const char *wanted = getenv("FLUX_LEAK_CHECK");
    if (!wanted || !*wanted || strcmp(wanted, "0") == 0) return;
    live_lock_acquire();
    size_t count = live_count;
    if (count == 0) {
        live_lock_release();
        return;
    }
    fprintf(stderr, "leak: %zu block%s still live at exit\n", count, count == 1 ? "" : "s");
    size_t shown = 0;
    for (FluxDebugPrefix *p = live_first; p && shown < FLUX_LEAK_SITES; p = p->next, shown++) {
        FluxHeader *hdr = (FluxHeader *)(p + 1);
        char allocated[512];
        flux_describe_site(p->alloc_site, FLUX_SITE_DEPTH, allocated, sizeof allocated);
        fprintf(stderr, "  %s (%llu bytes) allocated at %s\n",
                debug_kind(hdr->obj_tag), (unsigned long long)p->size, allocated);
    }
    if (count > shown) {
        fprintf(stderr, "  and %zu more\n", count - shown);
    }
    live_lock_release();
    fflush(stderr);
    exit(FLUX_EXIT_LEAK);
}

#else

#define DEBUG_CHECK(hdr, operation) ((void)0)

#endif /* FLUX_DEBUG_HEAP */

/* ── Heap: chunks and free lists ───────────────────────────────────── */

/*
 * One thread owns the heap: the one that runs flux_gc_init. It takes every
 * block of up to FLUX_SMALL_MAX payload bytes from a size-class free list,
 * else by bumping through 1 MB chunks it mallocs as it needs them. Such a
 * block has FLUX_FROM_CHUNK in its class byte, and when it is freed it goes
 * back on the owner's list for its class, linked through its first payload
 * word, never to free(): the next block of that size is the same memory.
 * So the heap only grows, to the sum of each class's peak, and is given back
 * when the process exits, as GHC's is.
 *
 * Every other block, and every block of every other thread (task workers,
 * the timer and async threads), comes from malloc and goes back to free().
 * A chunk block freed on another thread is pushed on remote_free, which the
 * owner empties onto its lists before it carves a new chunk, so the lists
 * themselves are only ever touched by the owner.
 *
 * The bump pointers and the lists are one thread-local, flux_heap, which
 * the LLVM inline allocation in src/llvm/codegen/prelude.rs reads too: it
 * pops a class's list, else bumps, else calls the slow path here, which
 * drains the remote frees and adds a chunk. flux_heap stays all zero on every
 * thread but the owner, so neither the pop nor the bump succeeds there and
 * allocation takes the slow path; the inline path needs no test of which
 * thread it is on. The debug heap owns no
 * chunks, so every block goes through the slow path that records it, and
 * neither does an ASan build, so that ASan sees every block: generated code
 * bumping through a chunk would hide them from it.
 */
#define FLUX_CHUNK_SIZE  ((size_t)1 << 20)
#define FLUX_SMALL_MAX   256
#define FLUX_NUM_CLASSES (FLUX_SMALL_MAX / FLUX_ALIGN + 1)
#define FLUX_CLASS_MASK  0x3f
#define FLUX_FROM_CHUNK  0x80

#if defined(__has_feature)
#  if __has_feature(address_sanitizer)
#    define FLUX_ASAN 1
#  endif
#endif
#if defined(__SANITIZE_ADDRESS__)
#  define FLUX_ASAN 1
#endif

/* Generated code reads hp, limit and free[] at the offsets prelude.rs
 * names (FLUX_HEAP_LIMIT, FLUX_HEAP_FREE, FLUX_HEAP_WORDS). */
typedef struct {
    char *hp;
    char *limit;
    FluxHeader *free[FLUX_NUM_CLASSES];
    int owner;
} FluxHeap;

#if defined(_MSC_VER)
static_assert(offsetof(FluxHeap, limit) == 8 && offsetof(FluxHeap, free) == 16 &&
                  FLUX_NUM_CLASSES == 33,
              "FluxHeap's layout is fixed by the inline allocator");
#else
_Static_assert(offsetof(FluxHeap, limit) == 8 && offsetof(FluxHeap, free) == 16 &&
                   FLUX_NUM_CLASSES == 33,
               "FluxHeap's layout is fixed by the inline allocator");
#endif

/* The runtime is linked into the executable, so on ELF this thread's copy is
 * at a fixed offset from the thread pointer; Mach-O always goes through its
 * thunk. */
#if defined(__ELF__)
__thread FluxHeap flux_heap __attribute__((tls_model("initial-exec")));
#else
__thread FluxHeap flux_heap;
#endif

/* The owner's thread and heap, as a plain global, for the inline shell free
 * on macOS arm64 (flux_free_shell_inline in prelude.rs). There flux_heap is
 * reached through a thunk call, which LLVM hoists into every call of a
 * function that frees on any path (0189, P1-3); comparing the thread's
 * TPIDRRO_EL0 with the owner's needs no call. TPIDR_EL0, which
 * __builtin_thread_pointer reads, holds the CPU number on Darwin, so two
 * threads can share it. Both fields stay zero unless a thread owns the
 * heap, and no thread's TPIDRRO_EL0 is zero. They share one global so a
 * function that frees keeps one address live, not two. */
typedef struct {
    uintptr_t thread;
    FluxHeap *heap;
} FluxHeapOwner;

#if defined(_MSC_VER)
static_assert(offsetof(FluxHeapOwner, heap) == 8, "prelude.rs reads the heap at offset 8");
#else
_Static_assert(offsetof(FluxHeapOwner, heap) == 8, "prelude.rs reads the heap at offset 8");
#endif

FluxHeapOwner flux_heap_owner;

static inline uint8_t size_class_of(size_t aligned) {
    return aligned <= FLUX_SMALL_MAX ? (uint8_t)(aligned / FLUX_ALIGN) : 0;
}

/* This thread's heap if it is the owner, else NULL.
 * @KI-255: on macOS arm64 every read of flux_heap is a call to the
 * thread-local thunk, and an allocation or a free made one or more. The
 * owner is found the way the inline shell free finds it, by comparing
 * TPIDRRO_EL0 with flux_heap_owner (see its comment): flux_heap_owner.thread
 * is set exactly when flux_heap.owner is, and only on the owner. */
static inline FluxHeap *owner_heap(void) {
#if defined(__APPLE__) && defined(__aarch64__)
    /* @KI-283: `Q` tells the compiler what the asm reads. Given only the
     * address, an optimizer that sees the whole program (`--lto`) could drop
     * or move the writes in arena_init and flux_gc_shutdown. Not a memory
     * clobber, so a function that frees on several paths reads it once. */
    uintptr_t thread, owner;
    FluxHeap *heap;
    __asm__("mrs %0, TPIDRRO_EL0" : "=r"(thread));
    __asm__("ldp %0, %1, %2" : "=r"(owner), "=r"(heap) : "Q"(flux_heap_owner));
    return thread == owner ? heap : NULL;
#else
    return flux_heap.owner ? &flux_heap : NULL;
#endif
}

#ifndef FLUX_DEBUG_HEAP

/* The owner's chunks, linked through their first word. */
static char *chunks = NULL;
static _Atomic(FluxHeader *) remote_free = NULL;

static inline FluxHeader **free_link(FluxHeader *hdr) {
    return (FluxHeader **)((char *)hdr + FLUX_HEADER_SIZE);
}

static inline FluxHeader *free_list_pop(FluxHeap *heap, uint8_t size_class) {
    FluxHeader *hdr = heap->free[size_class];
    if (hdr) {
        heap->free[size_class] = *free_link(hdr);
    }
    return hdr;
}

static inline void free_list_push(FluxHeap *heap, FluxHeader *hdr) {
    uint8_t size_class = hdr->size_class & FLUX_CLASS_MASK;
    *free_link(hdr) = heap->free[size_class];
    heap->free[size_class] = hdr;
}

static void remote_push(FluxHeader *hdr) {
    FluxHeader *head = atomic_load_explicit(&remote_free, memory_order_relaxed);
    do {
        *free_link(hdr) = head;
    } while (!atomic_compare_exchange_weak_explicit(&remote_free, &head, hdr,
                                                    memory_order_release,
                                                    memory_order_relaxed));
}

/* Takes the whole stack at once, so with one taker there is no ABA. */
static void remote_drain(FluxHeap *heap) {
    if (!atomic_load_explicit(&remote_free, memory_order_relaxed)) return;
    FluxHeader *hdr = atomic_exchange_explicit(&remote_free, NULL, memory_order_acquire);
    while (hdr) {
        FluxHeader *next = *free_link(hdr);
        free_list_push(heap, hdr);
        hdr = next;
    }
}

/* A block of `total` bytes from the current chunk, or from a new one. */
static FluxHeader *chunk_bump(FluxHeap *heap, size_t total) {
    char *hp = heap->hp;
    if (total > (size_t)(heap->limit - hp)) {
        char *chunk = (char *)malloc(FLUX_CHUNK_SIZE);
        if (!chunk) {
            fprintf(stderr, "flux: out of memory (a %zu-byte heap chunk)\n",
                    (size_t)FLUX_CHUNK_SIZE);
            abort();
        }
        *(char **)chunk = chunks;
        chunks = chunk;
        hp = chunk + FLUX_ALIGN;
        heap->limit = chunk + FLUX_CHUNK_SIZE;
    }
    heap->hp = hp + total;
    return (FluxHeader *)hp;
}

#endif /* !FLUX_DEBUG_HEAP */

static void arena_init(void) {
#if !defined(FLUX_DEBUG_HEAP) && !defined(FLUX_ASAN)
    flux_heap.owner = 1;
#if defined(__APPLE__) && defined(__aarch64__)
    uintptr_t thread;
    __asm__("mrs %0, TPIDRRO_EL0" : "=r"(thread));
    flux_heap_owner.heap = &flux_heap;
    flux_heap_owner.thread = thread;
#endif
#endif
}

/* `heap` is owner_heap(), found by the caller: one that frees many blocks
 * finds it once. */
static inline void heap_block_free(FluxHeap *heap, void *ptr) {
    FluxHeader *hdr = header_of(ptr);
#ifdef FLUX_DEBUG_HEAP
    (void)heap;
    debug_free(hdr);
#else
    if (!(hdr->size_class & FLUX_FROM_CHUNK)) {
        free(hdr);
    } else if (heap) {
        free_list_push(heap, hdr);
    } else {
        remote_push(hdr);
    }
#endif
}

static inline void flux_block_free(void *ptr) {
    heap_block_free(owner_heap(), ptr);
}

/* ── Allocation ────────────────────────────────────────────────────── */

static inline void *init_header(FluxHeader *hdr, size_t aligned, uint8_t scan_fsize,
                                uint8_t obj_tag, int from_chunk) {
    rc_store_relaxed(hdr, 1);
    hdr->scan_fsize = scan_fsize;
    hdr->obj_tag    = obj_tag;
    hdr->progress   = 0;
    hdr->size_class = (uint8_t)(size_class_of(aligned) | (from_chunk ? FLUX_FROM_CHUNK : 0));
    return (char *)hdr + FLUX_HEADER_SIZE;
}

static inline void *init_block(FluxHeader *hdr, size_t aligned, uint8_t scan_fsize,
                               uint8_t obj_tag, int from_chunk) {
    void *payload = init_header(hdr, aligned, scan_fsize, obj_tag, from_chunk);
    memset(payload, 0, aligned);
    return payload;
}

/* A block for `aligned` payload bytes; sets *from_chunk when it is the
 * owner's (see "Heap" above). `who` names the caller in the out-of-memory
 * message. */
static FluxHeader *take_block(uint32_t payload_size, size_t aligned, int *from_chunk,
                              const char *who) {
#ifdef FLUX_DEBUG_HEAP
    (void)payload_size;
    (void)who;
    *from_chunk = 0;
    return debug_alloc(aligned);
#else
    uint8_t size_class = size_class_of(aligned);
    FluxHeap *heap = size_class ? owner_heap() : NULL;
    if (heap) {
        FluxHeader *hdr = free_list_pop(heap, size_class);
        if (!hdr) {
            remote_drain(heap);
            hdr = free_list_pop(heap, size_class);
        }
        *from_chunk = 1;
        return hdr ? hdr : chunk_bump(heap, FLUX_HEADER_SIZE + aligned);
    }
    *from_chunk = 0;
    FluxHeader *hdr = (FluxHeader *)malloc(FLUX_HEADER_SIZE + aligned);
    if (!hdr) {
        fprintf(stderr, "%s: out of memory (%u bytes)\n", who, payload_size);
        abort();
    }
    return hdr;
#endif
}

void *flux_gc_alloc_header(uint32_t payload_size, uint8_t scan_fsize, uint8_t obj_tag) {
    size_t aligned = align_up((size_t)payload_size, FLUX_ALIGN);
    int from_chunk;
    FluxHeader *hdr = take_block(payload_size, aligned, &from_chunk, "flux_gc_alloc");
    return init_block(hdr, aligned, scan_fsize, obj_tag, from_chunk);
}

/*
 * Backward-compatible allocator (scan_fsize = 0).
 * Existing code that calls flux_gc_alloc() will not get recursive drop.
 * Migration: switch callers to flux_gc_alloc_header() with correct scan_fsize.
 */
void *flux_gc_alloc(uint32_t size) {
    return flux_gc_alloc_header(size, 0, 0);
}

/*
 * Slow-path allocator for Phase 7b inline LLVM bump allocation.
 * Called when the inline bump check fails: the current chunk is full, the
 * block has no size class, or this thread owns no heap.
 */
void *flux_bump_alloc_slow(uint32_t payload_size, uint8_t scan_fsize, uint8_t obj_tag) {
    size_t aligned = align_up((size_t)payload_size, FLUX_ALIGN);
    int from_chunk;
    FluxHeader *hdr = take_block(payload_size, aligned, &from_chunk, "flux_bump_alloc_slow");
    return init_block(hdr, aligned, scan_fsize, obj_tag, from_chunk);
}

/* For a caller that writes every payload word before anything reads the
 * block, so zeroing it would be wasted. The debug heap fills it with
 * FLUX_POISON instead, so a word the caller forgot reads as a stray Int and
 * shows up as a heap-parity mismatch. */
static inline void *alloc_filled(uint32_t payload_size, uint8_t scan_fsize, uint8_t obj_tag,
                                 const char *who) {
    size_t aligned = align_up((size_t)payload_size, FLUX_ALIGN);
    int from_chunk;
    FluxHeader *hdr = take_block(payload_size, aligned, &from_chunk, who);
    void *payload = init_header(hdr, aligned, scan_fsize, obj_tag, from_chunk);
#ifdef FLUX_DEBUG_HEAP
    uint64_t *words = (uint64_t *)payload;
    for (size_t i = 0; i < aligned / 8; i++) {
        words[i] = FLUX_POISON;
    }
#endif
    return payload;
}

/* The slow path of compiled code's `flux_bump_alloc_filled`. */
void *flux_bump_alloc_slow_filled(uint32_t payload_size, uint8_t scan_fsize, uint8_t obj_tag) {
    return alloc_filled(payload_size, scan_fsize, obj_tag, "flux_bump_alloc_slow");
}

/* @KI-254: for the runtime's own blocks and compiled code's closures, whose
 * callers write every word. Through flux_gc_alloc_header each paid a memset
 * call, since the size isn't a constant there.
 *
 * @KI-283: kept a call. Inlined where a handle installs its evidence, it made
 * programs that install a handler at every call, rec_fib and rec_tak, take 6
 * to 8% more cycles on average over random function orders, with fewer
 * instructions. */
__attribute__((noinline)) void *flux_gc_alloc_filled(uint32_t payload_size, uint8_t scan_fsize, uint8_t obj_tag) {
    return alloc_filled(payload_size, scan_fsize, obj_tag, "flux_gc_alloc");
}

void flux_gc_free(void *ptr) {
    if (!ptr) return;
    flux_block_free(ptr);
}

/* ── Reference Counting ────────────────────────────────────────────── */

/*
 * Word offset where scannable tagged fields start, per object type.
 *
 * Each object type has a fixed-size prefix (metadata) before the
 * tagged fields that flux_drop should recursively scan.
 *
 * FluxString: { uint8_t tag, pad[3], uint32_t len, char data[] }
 *   → 0 scannable fields (data is raw bytes, scan_fsize should be 0)
 *
 * FluxArray:  { uint8_t tag, pad[3], uint32_t len, uint32_t cap, pad2, i64 elements[] }
 *   → prefix = 16 bytes = 2 words, elements at offset 2
 *
 * FluxTuple:  { uint8_t tag, pad[3], uint32_t arity, i64 elements[] }
 *   → prefix = 8 bytes = 1 word, elements at offset 1
 *
 * ADT:        { int32_t ctor_tag, uint16_t count, uint16_t raw, i64 fields[] }
 *   → prefix = 8 bytes = 1 word, fields at offset 1
 *
 * BigInt:     { int64_t value }, tagged FLUX_OBJ_BIGINT in the header
 *   → 0 scannable fields (value is a raw int, not a tagged word)
 */
static int flux_scan_offset(uint8_t obj_tag) {
    switch (obj_tag) {
        case FLUX_OBJ_ARRAY:  return 2;  /* skip tag+pad+len+cap+pad2 (16 bytes) */
        case FLUX_OBJ_TUPLE:  return 1;  /* skip tag+pad+arity (8 bytes) */
        case FLUX_OBJ_ADT:    return 1;  /* skip ctor_tag+count+raw (8 bytes) */
        case FLUX_OBJ_CLOSURE: return 3; /* skip fn_ptr + arity/count metadata (24 bytes) */
        case FLUX_OBJ_MAP:    return 2;  /* skip kind+nfields+hash (16 bytes) */
        default:              return 0;
    }
}

/*
 * Arrays and map nodes keep their field count in the payload's second word,
 * since it is known only at run time and can exceed the header's one byte.
 */
static inline int counted_in_payload(void *ptr) {
    uint8_t tag = header_of(ptr)->obj_tag;
    return tag == FLUX_OBJ_ARRAY || tag == FLUX_OBJ_MAP;
}

/* How many fields the drop and promotion walks visit. */
static inline uint32_t scan_count(void *ptr) {
    if (counted_in_payload(ptr)) {
        return ((uint32_t *)ptr)[1];
    }
    return header_of(ptr)->scan_fsize;
}

/*
 * Where the stackless drop keeps a block's next field index while it walks a
 * child. The header's `progress` byte is enough for a count that fits in
 * `scan_fsize`, but too small for a long array or collision node; those keep
 * it in their fourth word instead, an array's unused `_pad2` and half a map
 * node's hash, which a node being freed no longer needs.
 */
static inline void save_progress(void *ptr, uint32_t i) {
    if (counted_in_payload(ptr)) {
        ((uint32_t *)ptr)[3] = i;
    } else {
        header_of(ptr)->progress = (uint8_t)i;
    }
}

static inline uint32_t load_progress(void *ptr) {
    if (counted_in_payload(ptr)) {
        return ((uint32_t *)ptr)[3];
    }
    return header_of(ptr)->progress;
}

/*
 * An evidence entry (effects.c) is not compatible with the generic
 * scan_fsize scanner: its six words mix tagged ints with the three owned
 * references below, at the offsets effects.c gives them.
 */
#define FLUX_EVV_HANDLER_OFF  2
#define FLUX_EVV_PARENT_OFF   3
#define FLUX_EVV_STATE_OFF    4

static inline void *flux_field_should_free(void *ptr, int field_idx);

/* @KI-246: an entry's parent is the rest of the evidence list. It is
 * released in a loop, so a long list freed at once takes no stack per
 * entry. */
static void flux_drop_evidence(FluxHeap *heap, void *ptr) {
    while (ptr) {
        int64_t *entry = (int64_t *)ptr;
        flux_drop(entry[FLUX_EVV_HANDLER_OFF]);
        flux_drop(entry[FLUX_EVV_STATE_OFF]);
        void *parent = flux_field_should_free(entry, FLUX_EVV_PARENT_OFF);
        heap_block_free(heap, ptr);
        ptr = parent;
    }
}

void flux_dup_range(const int64_t *vals, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) flux_dup(vals[i]);
}

void flux_dup(int64_t val) {
    if (!flux_is_ptr(val)) return;
    void *ptr = flux_untag_ptr(val);
    if (!ptr) return;
    FluxHeader *hdr = header_of(ptr);
    int32_t rc = rc_load_relaxed(hdr);
    if (rc_sticky(rc)) return;
    DEBUG_CHECK(hdr, "copying");
    if (rc > 0) {
        /* ST mode: only the owning thread is here, plain store is fine. */
        rc_store_local(hdr, rc + 1);
    } else {
        /* MT mode: |rc| owners; one more reference makes rc more negative. */
        atomic_fetch_sub_explicit(&hdr->refcount, 1, memory_order_relaxed);
    }
}

/*
 * Decrement refcount of a child field.  If the child becomes ready-to-free
 * (refcount drops to 0), return it for further processing; otherwise
 * return NULL. Honours the same sign-bit encoding as flux_drop.
 */
static inline void *flux_field_should_free(void *ptr, int field_idx) {
    int64_t *fields = (int64_t *)ptr;
    int64_t val = fields[field_idx];
    if (!flux_is_ptr(val)) return NULL;
    void *child = flux_untag_ptr(val);
    if (!child) return NULL;
    FluxHeader *hdr = header_of(child);
    int32_t rc = rc_load_relaxed(hdr);
    if (rc_sticky(rc)) return NULL;
    DEBUG_CHECK(hdr, "dropping");
    if (rc > 0) {
        int32_t new_rc = rc - 1;
        rc_store_local(hdr, new_rc);
        if (new_rc > 0) return NULL;
    } else {
        /* Last MT drop pairs with all prior releases. */
        int32_t old = atomic_fetch_add_explicit(&hdr->refcount, 1,
                                                memory_order_acq_rel);
        if (old + 1 != 0) return NULL;
    }
    return child;
}

/*
 * Stackless recursive drop.
 *
 * Stores the current field index in the block during traversal (see
 * save_progress), and overwrites field[0] with the parent
 * pointer to maintain an explicit parent chain — no call stack needed.
 *
 * This prevents stack overflow when freeing deep structures like long
 * lists (100K+ Cons cells).
 */
static void flux_drop_free_recx(FluxHeap *heap, void *ptr) {
    void *parent = NULL;
    uint32_t scan_fsize;
    uint32_t i;

    int offset;
    int64_t *fields;

move_down:
    scan_fsize = scan_count(ptr);
    offset = flux_scan_offset(header_of(ptr)->obj_tag);
    fields = (int64_t *)((char *)ptr + offset * 8);

    if (header_of(ptr)->obj_tag == FLUX_OBJ_EVIDENCE) {
        /* @KI-225: evidence has no scannable fields (its scan_fsize is 0)
         * but a scanner of its own, as in flux_drop. A resume closure holds
         * one, and freed as a leaf here it kept its handlers, states and
         * parent alive. */
        flux_drop_evidence(heap, ptr);
    }
    else if (scan_fsize == 0) {
        /* Leaf node: free directly. */
        heap_block_free(heap, ptr);
    }
    else if (scan_fsize == 1) {
        /* Single child: free block and tail-call into child. */
        void *child = flux_field_should_free(fields, 0);
        heap_block_free(heap, ptr);
        if (child) { ptr = child; goto move_down; }
    }
    else {
        /* Multiple children: iterate fields, saving progress in header. */
        i = 0;

    scan_fields:
        do {
            void *child = flux_field_should_free(fields, i);
            i++;
            if (child) {
                if (i < scan_fsize) {
                    /* Save progress: parent pointer in field[0],
                     * current index in the block. */
                    fields[0] = (int64_t)parent;
                    save_progress(ptr, i);
                    parent = ptr;
                }
                else {
                    /* Last field: free block, continue with child. */
                    heap_block_free(heap, ptr);
                }
                ptr = child;
                goto move_down;
            }
        } while (i < scan_fsize);
        heap_block_free(heap, ptr);
    }

    /* Move up along the parent chain. */
    if (parent) {
        ptr = parent;
        offset = flux_scan_offset(header_of(ptr)->obj_tag);
        fields = (int64_t *)((char *)ptr + offset * 8);
        parent = (void *)fields[0];
        scan_fsize = scan_count(ptr);
        i = load_progress(ptr);
        goto scan_fields;
    }
}

/* @KI-253: the free path is outlined, so a drop that doesn't free needs no
 * frame: inlined into flux_drop, it made every call save six register pairs
 * before the immediate test. It isn't marked cold: compiled for size, it
 * made a program whose drops mostly free, rbtree, retire 3% more. */
static __attribute__((noinline)) void flux_drop_free(void *ptr, FluxHeader *hdr) {
    /* @KI-255: found once for every block this drop frees. */
    FluxHeap *heap = owner_heap();
    if (hdr->obj_tag == FLUX_OBJ_EVIDENCE) {
        flux_drop_evidence(heap, ptr);
    } else if (scan_count(ptr) > 0) {
        flux_drop_free_recx(heap, ptr);
    } else {
        heap_block_free(heap, ptr);
    }
}

void flux_drop(int64_t val) {
    if (!flux_is_ptr(val)) return;
    void *ptr = flux_untag_ptr(val);
    if (!ptr) return;
    FluxHeader *hdr = header_of(ptr);
    int32_t rc = rc_load_relaxed(hdr);
    if (rc_sticky(rc)) return;
    DEBUG_CHECK(hdr, "dropping");
    if (rc > 0) {
        int32_t new_rc = rc - 1;
        rc_store_local(hdr, new_rc);
        if (new_rc > 0) return;
    } else {
        int32_t old = atomic_fetch_add_explicit(&hdr->refcount, 1,
                                                memory_order_acq_rel);
        if (old + 1 != 0) return;
    }
    flux_drop_free(ptr, hdr);
}

/*
 * Frees a cell's block without releasing its fields, which the match arm
 * that holds the cell took over (Aether's FreeShell, KI-164). Generated
 * code calls it only right after flux_rc_is_unique said yes, with no call
 * in between, so the count is still 1; the debug heap checks that.
 */
void flux_free_shell(int64_t val) {
    if (!flux_is_ptr(val)) return;
    void *ptr = flux_untag_ptr(val);
    if (!ptr) return;
    FluxHeader *hdr = header_of(ptr);
#ifdef FLUX_DEBUG_HEAP
    DEBUG_CHECK(hdr, "freeing");
    int32_t rc = rc_load_relaxed(hdr);
    if (rc != 1) {
        char message[200];
        int len = snprintf(message, sizeof message,
                           "freeing the cell of %s that is not unique (count %d)",
                           debug_kind(hdr->obj_tag), (int)rc);
        if (len < 0) len = 0;
        if ((size_t)len >= sizeof message) len = (int)sizeof message - 1;
        flux_heap_fault(message, (uint32_t)len);
    }
#endif
    flux_block_free(ptr);
}

int flux_rc_is_unique(int64_t val) {
    if (!flux_is_ptr(val)) return 1;
    void *ptr = flux_untag_ptr(val);
    if (!ptr) return 1;
    FluxHeader *hdr = header_of(ptr);
    int32_t rc = rc_load_relaxed(hdr);
    if (rc_sticky(rc)) return 0;
    DEBUG_CHECK(hdr, "reusing");
    /* Unique = the caller is the sole ST owner. A shared (rc < 0) object
     * is never reported as unique even if -rc happens to be 1, because
     * other threads may still hold the reference and the inline-reuse
     * fast path is not safe to take. */
    return rc == 1;
}

/*
 * True if `val` has been shared across threads (rc < 0). Used by the
 * scheduler to decide whether a value crossing a worker boundary still
 * needs promotion.
 */
int flux_rc_is_shared(int64_t val) {
    if (!flux_is_ptr(val)) return 0;
    void *ptr = flux_untag_ptr(val);
    if (!ptr) return 0;
    return rc_load_relaxed(header_of(ptr)) < 0;
}

/* True if `val` is counted by one thread only (rc > 0, not sticky). */
int flux_rc_is_thread_local(int64_t val) {
    if (!flux_is_ptr(val)) return 0;
    void *ptr = flux_untag_ptr(val);
    if (!ptr) return 0;
    int32_t rc = rc_load_relaxed(header_of(ptr));
    return rc > 0 && !rc_sticky(rc);
}

/*
 * Recursively promote `val` from ST to MT mode (proposal 0174 Phase 1a-iv).
 *
 * Walks the object graph and atomically negates every refcount it finds
 * still in ST mode. Idempotent — already-shared subgraphs are skipped.
 *
 * Synchronization: the caller must own the only reference to `val` (and
 * everything reachable from it) at the moment of the call. The release
 * semantics on the negation publish all prior writes from the owning
 * thread; subsequent threads that load the negative rc with acquire
 * semantics (in flux_drop) see a consistent view.
 *
 * This walks the same field offsets flux_drop_free_recx uses, so any
 * object the recursive drop can scan, this can promote. Evidence vectors
 * have a custom layout and are handled separately.
 */
static void flux_rc_promote_recurse(void *ptr);

/* @KI-246: the parent, the rest of the evidence list, is promoted in a
 * loop, as far as the first entry already shared. */
static void flux_rc_promote_evidence(void *ptr) {
    for (;;) {
        int64_t *entry = (int64_t *)ptr;
        flux_rc_promote(entry[FLUX_EVV_HANDLER_OFF]);
        flux_rc_promote(entry[FLUX_EVV_STATE_OFF]);
        int64_t parent = entry[FLUX_EVV_PARENT_OFF];
        if (!flux_is_ptr(parent)) return;
        ptr = flux_untag_ptr(parent);
        if (!ptr) return;
        FluxHeader *hdr = header_of(ptr);
        int32_t rc = rc_load_relaxed(hdr);
        if (rc <= 0 || rc_sticky(rc)) return;
        atomic_store_explicit(&hdr->refcount, -rc, memory_order_release);
    }
}

static void flux_rc_promote_recurse(void *ptr) {
    FluxHeader *hdr = header_of(ptr);
    int offset = flux_scan_offset(hdr->obj_tag);
    int64_t *fields = (int64_t *)((char *)ptr + offset * 8);
    if (hdr->obj_tag == FLUX_OBJ_EVIDENCE) {
        flux_rc_promote_evidence(ptr);
        return;
    }
    uint32_t count = scan_count(ptr);
    for (uint32_t i = 0; i < count; i++) {
        flux_rc_promote(fields[i]);
    }
}

void flux_rc_promote(int64_t val) {
    if (!flux_is_ptr(val)) return;
    void *ptr = flux_untag_ptr(val);
    if (!ptr) return;
    FluxHeader *hdr = header_of(ptr);
    int32_t rc = rc_load_relaxed(hdr);
    if (rc <= 0 || rc_sticky(rc)) {
        /* Already shared (or freed-in-progress), or never freed: a static
         * object is read-only and any thread may read it. */
        return;
    }
    /* Negate with release ordering so subsequent acquire loads in
     * flux_drop on other threads see all of this thread's prior writes
     * to the payload. */
    atomic_store_explicit(&hdr->refcount, -rc, memory_order_release);
    flux_rc_promote_recurse(ptr);
}

/* ── Lifecycle (no-ops for API compatibility) ──────────────────────── */

void flux_gc_init(size_t heap_size) {
    (void)heap_size;
    arena_init();
}

/* For a program that embeds the runtime: the CLI's flux_rt_shutdown never
 * calls this. Runs on the owner, with no worker left that could free a
 * chunk block; every listed block lives in a chunk, so freeing the chunks
 * frees them all. */
void flux_gc_shutdown(void) {
#ifndef FLUX_DEBUG_HEAP
    atomic_store_explicit(&remote_free, NULL, memory_order_relaxed);
    while (chunks) {
        char *next = *(char **)chunks;
        free(chunks);
        chunks = next;
    }
#endif
    memset(&flux_heap, 0, sizeof flux_heap);
    /* @KI-255: the owner is found through flux_heap_owner too, so it must
     * stop naming a heap that no longer owns anything. */
    flux_heap_owner.thread = 0;
    flux_heap_owner.heap = NULL;
}

void flux_gc_collect(void) {
    /* No-op: Aether RC handles memory deterministically. */
}

void flux_gc_push_root(int64_t *root) {
    (void)root; /* No-op: no tracing GC, no root stack. */
}

void flux_gc_pop_root(void) {
    /* No-op. */
}
