- Feature Name: Evidence as a persistent list, so a handler install costs the same at any depth
- Start Date: 2026-12-04
- Status: Implemented (on `draft/ki246`, see [As built](#as-built))
- Proposal PR:
- Flux Issue: KI-246

## Summary
[summary]: #summary

Installing a handler copies the whole evidence vector, on both backends, so
the `k`th nested install costs time and memory in `k`. This proposal stores
the evidence as the list it already is: a non-empty evidence value points at
its newest entry, and that entry's `parent`, which every install already
sets to the evidence it extends, is the rest. An install becomes one
allocation of a fixed size. Lookups walk the same entries in the same order
as today's scans, so they cost what they cost now.

## Motivation
[motivation]: #motivation

OCaml sandmark's `rec_eff_` programs install a handler at every call and
never perform to it. Added to the effects suite on 2026-12-04, they
measure the cost of an install, and natively it grows with the depth
(KI-246). From `benchmarks/baselines/macos-aarch64/`, at the suite's full
sizes:

| Program | Native | Its twin | OCaml 5, handlers |
|---|---:|---:|---:|
| `rec_evenodd` (20,000) | 1.59 s, 2.3 GiB peak | 1.25 ms | 2.46 ms |
| `rec_ack` (`ack(3, 7)`) | 1.16 s | 2.96 ms | 10.9 ms |
| `rec_fib` (31) | 808 ms | 5.20 ms | 35.1 ms |
| `rec_tak` (28) | 1.46 s | 6.86 ms | 63.6 ms |

`rec_evenodd` takes about 0.4 s at 10,000 and more than 20 s at 100,000,
and `ack(3, 9)` about 120 s, so the suite runs both far below sandmark's
sizes. Shallow recursion pays too: `rec_fib`'s handlers nest at most 31
deep, and it takes 23× OCaml's time. handler_sieve's memory, 136 MiB at
20,000 against 2 MiB for its twin, is the same copies.

The cause, in `runtime/c/effects.c`:

- `flux_evv_insert` allocates a vector one entry longer than the one it
  extends, `memcpy`s every entry and dups each entry's handler, parent and
  state. Freeing the vector drops them again. A sample of `rec_evenodd`
  spends 73% of its time in `flux_drop` and 13% in `flux_evv_insert`.
- `evv_insert_entry`, which proposal 0205's S2 uses to re-install a
  handle's level over the resumer's evidence, copies the whole vector the
  same way.
- Each vector stays alive while its handle runs, so the vectors alive at
  once hold `n²/2` entries for `n` nested handles.

The VM's `EvidenceVector::insert` (`src/runtime/evidence.rs`) copies a
`Vec` of entries and bumps two `Rc`s per entry, so it is quadratic in the
same way; there the copies cost memory more than time (341 MiB for
`rec_evenodd` at 10,000).

## Guide-level explanation
[guide-level-explanation]: #guide-level-explanation

Nothing changes for Flux programmers: programs print what they printed.
What changes is that a `handle` costs one allocation of fixed size, at any
depth, and the memory a handle holds while it runs is one entry.

For compiler contributors: the evidence a body runs under is its newest
entry, and following `parent` from there gives every handler around it,
newest first. Two evidence values are the same exactly when they point at
the same entry, which is the pointer comparison the evv-eq shortcuts make
today. Entries are never written after they are built, so lists share
their tails freely.

## Reference-level explanation
[reference-level-explanation]: #reference-level-explanation

### Why the array buys nothing

Every use of the evidence vector, on both backends, is one of these:

- **Lookup by effect tag, newest first:** `evv_lookup` (every perform), the
  VM's `EvidenceVector::lookup` (`rposition`). A linear scan from the end.
- **Lookup by marker, newest first:** `evv_lookup_by_marker` (the
  trampoline's delimiting `resume`, `flux_update_state_for_marker`, the
  in-place re-entry, `prompt_wrap`'s fallback). A linear scan from the end.
- **The newest entry:** the trampoline's reuse test, `prompt_wrap`'s fast
  path, `flux_prompt_reentry_entry`'s state cell.
- **An entry's parent:** the evidence an in-place clause runs under
  (`perform_in_place`, the re-entry), and the trampoline's reuse test.
- **Pointer equality** of two vectors: Koka's `evv-eq` shortcut, natively
  in `flux_prompt_reentry_entry` and the trampoline, and on the VM in
  `resume_on_top` (`is_same`).
- **Every entry:** dropping and promoting a vector (`rc.c`), lldb's
  `flux handlers`, and the VM's `Arc` mirror for fiber migration.

No code indexes an entry by a position computed in advance, and no code
writes into a vector after building it; a handler's state lives in a cell
that every copy of its entry shares (KI-236). Every entry's `parent` is the
vector it extended: `flux_evv_insert` and `evv_insert_entry` both set it
so, and the VM's `insert` stores `Some(self.clone())`. So each vector is its
newest entry followed by its parent's entries, and the array only holds a
copy of that parent.

Koka keeps an array because its compiler folds `@evv-index` to a static
index when the effect type makes the position apparent (`lib/std/core/hnd.kk`
at `2d0d6f4851`, "The compiler optimizes `@evv-index` to a static index when
apparent from the effect type"), and `@evv-at` then reads it in constant
time. Flux computes no such index.

### Native

`EvvArray { int32_t count; int64_t data[]; }` becomes a fixed node, a
`FLUX_OBJ_EVIDENCE` object of six words in today's entry order: htag,
marker, handler, parent, state, kind. An evidence value is a tagged pointer
to a node, or `0` when empty, as today.

- `flux_evv_insert(evv, htag, marker, handler, state, kind)` allocates one
  node, takes the caller's handler and state, and dups `evv` as the parent.
- `evv_insert_entry(w0′, entry)` allocates one node with the entry's words,
  dups its handler and state, and sets and dups `w0′` as the parent.
- `evv_lookup` and `evv_lookup_by_marker` walk `parent` links and return a
  node, or `NULL`. Their callers read the node's fields where they read
  `data[idx * EVV_ENTRY_WORDS + …]` today.
- "The vector's last entry" is the node itself. The trampoline's test
  `idx != count - 1 || data[idx].parent != entry_evv` becomes
  `node != carr || node->parent != entry_evv`.
- `rc.c`'s `flux_drop_evidence` drops the handler and state, then follows
  the parent while each node's count falls to zero, freeing in a loop, so a
  deep chain freed at once doesn't recurse on the C stack once per level.
  `flux_rc_promote_evidence` walks the chain the same way. The copy of the
  layout constants in `rc.c` goes; both files read one definition.

Compiled code doesn't change. LIR and LLVM treat evidence as an opaque
`i64` and reach it only through `flux_evv_get`, `flux_evv_set`,
`flux_evv_insert`, `flux_perform` and `flux_yield_prompt`, whose signatures
stay. An install still allocates one block, so the debug heap's block
counts, which `tests/debug/native_debug_heap_tests/` asserts exactly,
shouldn't move.

`tools/lldb/flux_lldb.py`'s `handlers()` reads `count` entries by offset
today. It walks parent links from `current_evv` instead, with the same cap.

### VM

`EvidenceVector` becomes `Option<Rc<Node>>`, with `Node { effect, marker,
arms, parent: EvidenceVector }`.

- `insert` allocates one node: `vm_allocs` per install falls from 2 to 1.
- `lookup(effect)` returns the node; `dispatch.rs`'s `OpPerform` reads its
  marker and arms from it, as it reads them from the cloned `Evidence` now.
- `is_same` stays `Rc` pointer equality.
- `entries`/`from_entries`, used only by the `Arc` mirror for fiber
  migration (`src/runtime/value.rs`), become a walk and a rebuild of the
  chain. Today that mirror re-promotes each entry's parent vector without
  sharing, `2^n − 1` entries for a vector of `n`; the chain ends that.
- A `Drop` for the node unlinks the chain in a loop, so freeing a deep one
  doesn't overflow the Rust stack.

### What is measured

- **Stop line:** if any program in the effects group runs more than 3%
  more native instructions than on `bench/effects`, the work stops and
  reports. Lookups become pointer chases where they were array scans, so
  parsing_dollars, triples and handler_sieve, the programs that perform
  most under several handlers, are the ones to watch.
- **Expected:** `rec_evenodd` and `rec_ack` near their twins' memory and in
  milliseconds at their full sizes, both run at larger sizes, and
  handler_sieve's peak memory near its twin's.

### Tests

- VM, a unit test in `src/runtime/evidence.rs`: after 100 nested installs
  over one `arms`, kept alive, `Rc::strong_count(&arms)` is 2. Today it is
  102, one per vector holding a copy.
- Native, on the debug heap: `FLUX_HEAP_STATS` also prints the bytes
  allocated, from the size the debug heap already keeps per block, and a
  test checks that nested installs at `2n` allocate about twice the bytes
  they do at `n`, not four times.
- A parity fixture nesting handlers about 100,000 deep, so freeing a deep
  chain at once is checked on both backends.

### As built
[as-built]: #as-built

On `draft/ki246`, from `bench/effects` (`a05e5e6e`): the proposal
(`bdadfeb6`), the tests (`968de4a8`), the fix (`e0414a97`). The design is
as written above, with these differences:

- `rc.c` keeps its own copies of the handler, parent and state offsets,
  as it did; no header for both files was added.
- No `CACHE_FORMAT` bump: the runtime is linked at link time and rebuilt
  when its sources are newer, and a cached native run used the new one.
- The deep-chain fixture, `effect_deep_handler_chain_ki246.flx`, nests
  2,000 handles, not 100,000, so it runs on the base too, where 100,000
  would need about 58 GiB natively. It guards, and passes before and after.
- Natively, no test shows that the loop in `flux_drop_evidence` is needed.
  The fixture's abort frees its chain a level at a time as the frames
  return: with a recursive drop in its place, `.verify/ki246/03` at
  100,000 prints `7` and the drop never recurses 50,000 deep. At 1,000,000
  both runtimes die on `deep`'s own non-tail recursion (KI-030). The loop
  stays, as planned. On the VM it is needed:
  `a_long_list_frees_in_a_loop_ki246` overflows the stack without it.
- `vm_allocs` per install falls from 2 to 1, as expected.

The stop line holds. At the suite's full sizes, with `cargo xtask bench
effects --full --no-vm`, against a baseline of `bench/effects` recorded on
the same machine the same day, every program in the effects group runs
0.955 to 1.001 times the base's native instructions, and the direct-style
twins 0.995 to 1.001 times. parsing_dollars runs 0.977 times, triples
0.972 and handler_sieve 0.891: walking parents costs no more than the
scans did.

| Program (full size) | Base | `draft/ki246` | Its twin | OCaml 5, handlers |
|---|---:|---:|---:|---:|
| `rec_evenodd` (20,000) | 1.58 s, 2.3 GiB | 2.0 ms, 3.7 MiB | 1.2 ms | 2.5 ms |
| `rec_ack` (`ack(3, 7)`) | 1.25 s | 12.4 ms | 2.9 ms | 11.3 ms |
| `rec_fib` (31) | 832 ms | 114 ms | 5.2 ms | 35.1 ms |
| `rec_tak` (28) | 1.48 s | 225 ms | 8.0 ms | 63.6 ms |
| `rec_motzkin` | 997 ms | 155 ms | 20.8 ms | |
| `rec_sudan` | 1.17 s | 206 ms | 8.5 ms | |
| handler_sieve (20,000) | 943 ms, 136 MiB | 394 ms, 3.0 MiB | 16.7 ms | |

OCaml's `rec_evenodd` and `rec_ack` times are from the same run; its
`rec_fib` and `rec_tak` times are the ones in [Motivation](#motivation).
Beyond the suite's sizes, natively: `even(1000000)` in 0.04 s and 86 MiB,
`ack(3, 9)` in 0.17 s, `ack(3, 10)` in 0.68 s, handler_sieve at 60,000 in
3.15 s and 4.7 MiB. On the VM, `rec_evenodd` at 20,000 peaks at 23 MiB.

What stays: an install is still an allocation and a prompt, so `rec_fib`
is 22 times its twin and 3.3 times OCaml 5. A perform still walks every
handler between it and its own (Drawbacks). The suite's sizes for
`rec_evenodd` and `rec_ack` were chosen for the copies and could grow.

## Drawbacks
[drawbacks]: #drawbacks

- A lookup chases pointers where it scanned contiguous words. Whether
  that costs anything measurable depends on where the allocator puts the
  nodes, which hasn't been measured; it is the reason for the stop line.
- `lookup` and the marker lookup still cost the distance to the handler
  they find. A perform whose handler sits beneath many others, such as a
  `print` at the bottom of `rec_evenodd`, walks all of them, as it does
  today.

## Rationale and alternatives
[rationale-and-alternatives]: #rationale-and-alternatives

- **A persistent map keyed by effect tag** (a HAMT or a balanced tree,
  with a stack per tag): `O(log n)` installs and lookups, and a far
  lookup no longer walks the handlers in between. It needs much more code
  in two runtimes, its marker lookup still needs another structure, and no
  program in the suite shows far lookups to be hot.
- **Keep the array and copy less,** for example by sharing a prefix in
  chunks: still a copy per install, for a constant-time index Flux doesn't
  use.
- **OCaml 5's fibers:** a handler is a fiber linked to its parent, so an
  install is constant-time. Proposal 0205 rejected stack switching for the
  native backend (its "Rationale and alternatives"), and Flux keeps
  multi-shot resume, which on fibers means copying stacks.

## Prior art
[prior-art]: #prior-art

- Koka (`lib/std/core/hnd.kk` at `2d0d6f4851`): every handler install
  calls `kk_evv_insert`, and evidence is found by `@evv-index`, folded to a
  static index when the effect type makes it apparent. Its context keeps a
  one-entry vector as the bare evidence (`kklib/include/kklib.h`, the
  `evv` field's comment). Whether `kk_evv_insert` copies wasn't read: its
  C body wasn't reachable at that commit.
- OCaml 5: a handler is a fiber linked to its parent, so installing one
  doesn't touch the handlers outside it. A perform goes to the innermost
  handler, and one that doesn't handle the effect passes it to the fiber
  outside: a walk of parent links, as this proposal's lookup is.
- Xie and Leijen, *Generalized Evidence Passing for Effect Handlers*
  (ICFP 2021), the design Flux's evidence passing follows.

## Unresolved questions
[unresolved-questions]: #unresolved-questions

- None left from the draft: no cached object holds runtime code, and the
  stop line holds for parsing_dollars and triples ([As built](#as-built)).

## Future possibilities
[future-possibilities]: #future-possibilities

- Per-tag skip links, or a small per-tag cache in the thread context, if a
  far lookup ever shows up hot.
- Static indices for evidence a function's effect type fixes, as Koka
  does, which would want an array again for that function's handlers only.
