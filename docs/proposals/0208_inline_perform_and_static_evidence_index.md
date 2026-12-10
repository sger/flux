- Feature Name: An inline perform, a static evidence index, and a clause branch that leaves its handle
- Start Date: 2026-12-08
- Status: Accepted (2026-12-08)
- Proposal PR:
- Flux Issue: KI-247, KI-260 (Perf Gaps task T10)

## Summary
[summary]: #summary

A perform to a clause that runs in place costs about 176 instructions
natively, almost all of it in three C calls and their bookkeeping. This
proposal has three stages. S1 has the compiler emit a perform's fast path
inline: walk the evidence, test that the handler runs in place, and call
its clause's entry directly, falling back to `flux_perform` for anything
else. S2, a compile-time evidence index taken from the effect row as Koka
does it, is described and measured and not proposed: the walk it would
remove is under 0.4% of every effects benchmark. S3 lets a branch of an
in-place clause that doesn't resume leave its handle with a value, through
KI-258's final yield, so that KI-260's clause runs in place as written.

## Motivation
[motivation]: #motivation

After proposal 0207 and Perf Gaps T8 and T9, `benchmarks/flux/countdown.flx`
retires **176 instructions per perform** natively with `-O`: 7.139 G for
40,000,001 performs, against 0.097 G for its direct-style twin. Koka's port
retires about 85 and OCaml 5's about 136 (`.verify/perfgap/perform/FINDINGS.md`).

A perform today:

1. compiled code calls `flux_perform(htag, optag, arg, arity)`
   (`src/lir/lower.rs:4265`, `src/lir/emit_llvm.rs:4106`);
2. `flux_perform` (`runtime/c/effects.c:1034`) reads the thread's context,
   walks the evidence for the effect's tag (`evv_lookup`, `:453`), and
   tests the entry's kind;
3. the `noinline` `perform_in_place` (`:1084`) picks the clause from the
   handler's table (`evv_clause_for`, `:490`), copies the state, saves and
   sets `current_evv` and `in_place_cell`, builds an argument array, and
   calls the clause's entry (`call_clause`, `:1061`);
4. the clause writes its state through `flux_in_place_set_state` (`:901`),
   which reads the context again;
5. `perform_in_place` releases the argument and the state, tests for a
   yield, and restores the context.

### What the walk costs

Koka finds a handler at a constant index when the effect row fixes it
(`src/Core/Simplify.hs:467-468` at `a73c1c10`), so the question for a
compile-time index is how far Flux's walk goes. A runtime build that counts
every `evv_lookup` and the entries it passes, run over the effects group at
the smoke sizes:

| Program | Lookups | Ended at the first entry | Extra steps, as a share of the program's instructions |
|---|---:|---:|---:|
| countdown, counter, iterator | 2–4 M | 100% | 0 |
| handler_sieve | 2.22 M | 100% | 0 |
| generator, resume_nontail, nqueens_choice, mstate, product_early | 0.002–0.4 M | 100% | 0 |
| parsing_dollars | 1.13 M | 99.9% (1,501 at the third) | under 0.01% |
| triples | 2.66 M | 50% (the rest at the second) | about 0.2% |
| tree_explore | 0.12 M | 17% (the rest at the second) | about 0.3% |

The rec_* programs perform nothing in their loops; their cost is the
install. A step is about five instructions, so in no program does the walk
reach half a percent. The cost is the calls around it.

### A prototype of the inline perform

countdown's module was built through the normal pipeline, its two
`call @flux_perform` sites pointed at a hand-written `alwaysinline` IR
function, and the module compiled with `cc -c -x ir -O2` and linked with a
copy of the runtime that exports the four helpers the function needs
(`ctx_here`, `in_place_wrap`, the two static `resume` closures). Everything
else is the normal build. Instructions retired at the full size, the
minimum of three runs, per perform after the twin; each prints the same:

| Variant | What is inline | Per perform | Module `__text` |
|---|---|---:|---:|
| Today | nothing | 176.0 | 7,604 B |
| B | the walk and the kind test, then one call into `perform_in_place` | 151.6 | 7,804 B |
| A | everything `perform_in_place` does, with a direct call of the clause's entry | 106.0 | 8,584 B |
| C | A, and the clauses' state write | **103.1** | 8,624 B |
| C with the context read inline (`mrs TPIDRRO_EL0`) | | 109.5 | |
| C with the clause called directly when the handler is the one static table | | 104.5 | |

Three things follow:
- **The gain is in leaving C, not in the lookup.** B, which keeps
  `perform_in_place`, gets a third of it (24 of 73 instructions); A gets
  the rest.
- **The context read isn't the next cost.** `ctx_here` is declared const,
  so clang hoists it out of the loop; reading the owner inline can't be
  hoisted past the clause call and costs more.
- **Knowing the handler buys little more.** Calling the clauses' fast
  functions directly when the handler is the one static table, which is
  what knowing the handler at compile time would allow, measured 104.5
  against 103.1: the clauses are a few instructions each, and the guard
  costs what the indirect call did.

What C leaves, sampled: 63% countdown's own loop with the inlined perform,
25% the two clauses, 9% `ctx_here`. The 100 the Perf Gaps card asks for is
within reach of S1 with the trims under "Future possibilities", not of a
static index.

### KI-260

parsing_dollars as the benchmark suite writes it, where the `read` clause's
stop branch performs `Stop` instead of resuming, retires **31.36 G**
instructions at 8,000; written with KI-260's workaround,
`resume(perform Stop.stop(), s)`, it retires 10.65 G and prints the same.
The branch that doesn't resume makes the handle `LastAct`
(`src/aether/tail_resumptive.rs:75`), so every `read` yields to the prompt
and builds a continuation.

## Guide-level explanation
[guide-level-explanation]: #guide-level-explanation

Nothing changes for Flux programmers, except that a clause such as

```flux
read(resume, s) -> match s {
    (i, j) -> if i > n { perform Stop.stop() } else { resume(10, (i + 1, j)) }
}
```

runs in place as `resume(perform Stop.stop(), s)` does today, and means
what it says: if `Stop`'s handler does resume, its value leaves `read`'s
handle, not `read`'s caller.

For compiler contributors:
- **A perform is inline natively.** The emitter writes the in-place path at
  each perform: walk the evidence, test the kind, call the clause's entry,
  restore. Any case it doesn't take (a handler that captures, a clause of
  another arity, an unhandled effect) calls `flux_perform` as today.
  `-g` builds keep the call, so the debugger still sees
  `perform_in_place`'s frame.
- **A clause branch can exit its handle.** In a clause whose handle runs in
  place, a branch that never names `resume` gives its value to the handle,
  through a final yield to the handle's own prompt.

## Reference-level explanation
[reference-level-explanation]: #reference-level-explanation

### S1: the inline perform

**What the compiler emits.** An emitter change with no change to LIR. The
prelude gains `flux_perform_inline(htag, optag, arg, arity, opidx)`, an
internal `alwaysinline` function beside `flux_dup_inline` and
`flux_drop_inline` (`src/llvm/codegen/prelude.rs:246-255`), with the body
of the prototype's variant C. The `YieldTo` primop maps to it instead of
`flux_perform` (`emit_llvm.rs:4106`), and `sentinel_result`, which accepts
only a callee named `flux_perform` (`emit_llvm.rs:3296`), accepts it too.
The arguments are constants at every site, so the argument layout and the
table index fold away. LIR dumps don't change.

**The fast path**, in order; a guard that fails calls `flux_perform` with
the same arguments:
1. read the context (`ctx_here`, exported, const, `preserve_all`);
2. walk from `current_evv` while the entry's tag isn't `htag`; an empty
   evidence fails;
3. the kind word, tagged, must satisfy `(w & 0x1C) == 4`: in place, either
   kind, and not final;
4. the clause: the handler itself if it is a closure, or the pair at
   `2 * opidx` of its table if that pair's tag is `optag`. `opidx` is the
   operation's position in its effect's declaration; a wrong position only
   costs the fallback, so a declaration the compiler can't see passes -1;
5. the clause's remaining arity must be the number of arguments passed;
6. copy the state from the cell inline (as `flux_dup_inline`), build the
   argument array, save `current_evv` and `in_place_cell`, set them
   (`InPlace` swaps to the parent, `InPlacePure` doesn't), call the entry;
7. release the argument and the state inline; if `yielding` is set, call
   the exported `flux_in_place_wrap` (which already returns at once for a
   final yield); restore the context.

The clauses' `InPlaceSetState` becomes the same kind of inline write
(variant C): read the cell from the context, swap, release the old state.

**Hazards:**
- **A clause that yields** (to a handler at a prompt) is wrapped as now, by
  `in_place_wrap`, with the marker, parent and cell read before the call,
  as C reads them.
- **Unwinding.** `perform_in_place` releases the argument and the state
  when a panic unwinds through it (`FLUX_PERFORM_RELEASED`). The inline
  call is an `invoke` whose landing pad releases them, on POSIX; Windows
  releases them on the normal path only, as now. The perform's own call is
  never an `invoke` (`emit_llvm.rs:3336`), so values the calling frame
  holds aren't released by a panic in the clause; S1 keeps that and lists
  it under "Unresolved questions".
- **Async.** The context comes from the same getter, so a worker thread
  takes `ctx_here`'s slow path as it does now.
- **Debug builds.** A `-g` build calls `flux_perform`, gated on the
  emitter's `keep_frames`, as KI-258's final branch is. lldb's `flux
  handlers` reads `perform_in_place`'s `saved_evv` (`tools/lldb/flux_lldb.py`).
- **`PerformDirect`** (built-in effects, `FLUX_YIELD_CHECKS=0`) doesn't
  change.
- **Layout.** Compiled code reads the context's `yielding`, `current_evv`
  and `in_place_cell` and the entry's, closure's and table's words.
  `flux_rt.h` names each offset, `effects.c` checks them with
  `_Static_assert(offsetof(...))`, and `emit_llvm.rs` mirrors them, as it
  mirrors `FLUX_YIELD_SENTINEL`.
- **Linux.** `ctx_here` is inline TLS there; the prelude calls an exported
  const getter, or reads an initial-exec thread-local. Measured there
  before it is claimed.
- **Code size.** About 490 bytes a perform site (A against today). If an
  effects program's `__text` grows by more than 2%, the inline path is kept
  only for effects some handle in the program runs in place.
- **The VM** doesn't change.

**Stop line.** If any effects program retires more than 1% more native
instructions than the base, the stage stops and reports. Programs without
a perform get the same IR.

**Target.** countdown at or under 105 instructions per perform from S1
alone; the 100 of the Perf Gaps card with the trims below.

### S2: a compile-time index, measured and not proposed

Koka keeps its evidence as a vector sorted by effect label, copied on every
install (`kk_evv_insert`, `lib/std/core/inline/hnd.c:140` at 3.2.9), folds
`@evv-index` to a constant when the whole effect row is closed
(`Simplify.hs:467-468`), and narrows the vector at a call into a function
whose row is smaller (`@open-at`, `src/Core/OpenResolve.hs:110-200`), so
inside that function the index is again a constant. For Flux it would need:
- the inferred rows carried into Core: `CoreType::try_from_infer` drops
  them (`src/core/mod.rs:156`), and `Lam`, `App` and `Perform` carry none;
- an order on labels, by qualified name, since rows are sets
  (`InferEffectRow`, `src/types/infer_effect_row.rs:27`);
- indexed evidence: a vector copied on install, which undoes proposal 0206
  (KI-246: `rec_evenodd` at 20,000 went from 1.58 s to 2 ms), or a count of
  parent hops on 0206's list, which saves only the compares;
- narrowing at calls, with each yield through such a call wrapped in
  another frame (`open-at1`, `hnd.kk:861`): a new LIR form beside `Prompt`,
  touching continuation splitting and KI-258's final path;
- a search wherever a row is open, as Koka keeps `kk_evv_index`.

The walk this would remove is at most 0.3% of any effects program (the
table above), and S1 already walks inline at about five instructions a
step. S2 is not proposed. It becomes worth revisiting if a program shows
4.5 × (mean steps − 1) × lookups at 5% or more of its instructions after
S1, and 0206's per-tag skip links can't do it more cheaply.

### S3: a branch that leaves its handle (KI-260)

**Classification.** In `src/aether/tail_resumptive.rs`, a leaf of a clause
is one of: it resumes once as its last act (`resumes_once_as_last_act`,
`:105`); it *exits*, never naming `resume` (the test
`resumes_only_as_last_act` already makes, `:231`); or anything else. A
handle runs in place when every leaf of every clause resumes once or exits
and at least one leaf resumes. A handle none of whose clauses names
`resume` stays final (`never_resumes`, `:96`).

**Lowering.** In such a clause an exit leaf with value `v` lowers to
`InPlaceExit(v)`, a new primop. `flux_in_place_exit(v)` makes a final yield
to the handle running in place: `yielding = 2`, the marker of that handle,
a static clause that returns its argument, and `v` as the argument. It
returns `FLUX_YIELD_FINAL`, and KI-258's machinery does the rest: the
clause's frames drop what they hold, `in_place_wrap` returns at once on a
final yield, the frames below the perform drop theirs, and the handle's
prompt calls the static clause under its own evidence, so `v` is the
handle's value. The marker comes from the context (`in_place_marker`,
set and restored beside `in_place_cell`, at two stores a perform), or from
a capture of the handle's marker in clauses that have an exit, which costs
nothing on the paths that resume; the implementation measures both.

**Edges:**
- `flux_perform_direct`, which runs a built-in effect's in-place clause,
  reports E1200 when the clause comes back with a final yield, as it does
  for a `LastAct` handle today.
- The Core evidence pass (`src/core/passes/evidence.rs`) keeps its own
  test, `is_arm_tail_resumptive`, which exits don't pass.
- The VM keeps such a handle on its prompt path, which prints the same.

**Afterwards** the benchmark goes back to KI-260's form, without the
workaround.

**Target.** parsing_dollars as KI-260 writes it at most 1.01× the
instructions of the workaround form.

### Tests

**S1:**
- LLVM IR tests in `tests/native_llvm/llvm_codegen.rs`: with `-O` a perform
  inlines the fast path and calls `flux_perform` only on its slow path; a
  `-g` build calls `flux_perform`; the yield check still compares the
  result. The first fails today.
- Parity fixtures on `vm`, `llvm`, `llvm_opt` and `llvm_heap`, no leaks:
  - a handler found past other handles;
  - clauses written in another order than the effect declares them;
  - an in-place clause with a state that yields to an outer handler which
    resumes once, and one which resumes twice;
  - a panic in an in-place clause inside `try`, with a boxed argument and
    state;
  - a perform on a worker thread.
- The fixtures of KI-236, KI-238, KI-243, KI-244, KI-247, KI-248 and
  KI-258; the debug-heap counts per perform, unchanged; `flux handlers` in
  `tests/parity_debug/`; countdown and the KI-247 built-in fixture with
  `FLUX_YIELD_CHECKS=0`.

**S3:**
- An Aether test in `tests/aether/core_regressions.rs`: parsing_dollars'
  `Read` handle, as KI-260 writes it, is `InPlace`. It is `LastAct` today.
- A LIR test: the exit branch lowers to `InPlaceExit`.
- A parity fixture `effect_in_place_exit_ki260.flx`: a plain exit; KI-260's
  shape; an exit through a handler that resumes, whose value leaves the
  handle (where the workaround gives a different answer); an exit after the
  clause was re-entered; an exit with a state; an exit through
  `PerformDirect` (E1200); a `-g` build.

Each stage is a soundness-area change and is checked with
`cargo xtask gate 0208-sN --base <tag> --fuzz-with effects,async`.

## Drawbacks
[drawbacks]: #drawbacks

- About 490 bytes of code at every perform site, against a call.
- More readers of the runtime's layout outside C: the emitter joins lldb,
  `rc.c` and the debug-heap tests, held together by the static asserts.
- A perform that misses the fast path pays the inline guards before the
  call, a few instructions on a path that already costs hundreds.
- S3 adds a primop and a runtime entry, and a third outcome to the
  classification that KI-185's per-handle rule already makes subtle.

## Rationale and alternatives
[rationale-and-alternatives]: #rationale-and-alternatives

- **Koka's static index first** (S2 as the main stage): the measurements
  above put the walk below half a percent, and the prototype's direct call
  of a known clause saved nothing, so its cost (rows in Core, ordered
  labels, an indexed layout, narrowing at calls) buys almost nothing here.
- **A lean runtime call after an inline lookup** (variant B): smaller code,
  but it keeps 152 of the 176 instructions.
- **An inline cache keyed on the evidence pointer**, per perform site:
  replaces the walk, which isn't the cost, and needs a two-word atomic read
  to be safe with worker threads.
- **The runtime as LLVM bitcode, linked into the program** so LLVM inlines
  `flux_perform` itself: changes the build of every program, and the
  runtime's `-fexceptions` cleanups and `preserve_all` getter would have to
  survive the link.
- **For KI-260, static finality**: treat the exit branch as diverging
  because `Stop`'s handler never resumes. That needs to know, where the
  clause is compiled, which handle the perform reaches, and here it is in
  another function; a whole-program "every handle of this effect is final"
  is fragile under separate compilation, and covers performs, not a branch
  that gives a value.

## Prior art
[prior-art]: #prior-art

- **Koka** (compiler at `a73c1c10`, library 3.2.9):
  - `lib/std/core/hnd.kk`: `under1` (:588) swaps in the handler's
    evidence, calls the operation, and wraps with `yield-cont` on a yield;
    `clause-tail1` (:661) builds the clause; `open-at1` (:861) narrows the
    evidence at a call.
  - `lib/std/core/inline/hnd.c`: `kk_evv_index` (:76), a linear search by
    label name for an open row; `kk_evv_insert` (:140) copies the vector.
  - `src/Core/Simplify.hs:467-468` folds `@evv-index` when `isEffectFixed`;
    `src/Core/OpenResolve.hs:110-200` inserts the narrowing.
  - Generated C for countdown (`.verify/perfgap/perform/koka_countdown.c`):
    the perform is inline at the call site, `kk_evv_at(0)` then one
    indirect call of the clause.
- **OCaml 5** switches to the handler's fiber on every perform and back on
  `continue`; there is no in-place path, and about 136 instructions a
  perform.
- **Flux:** proposal 0205 (in-place clauses), 0206 (evidence as a list),
  0207 (in-place clauses give back their value; the runtime trims), and
  KI-258 (final yields), on which S3 builds.

## Unresolved questions
[unresolved-questions]: #unresolved-questions

- Whether excluding `YieldTo` from `invoke` (`emit_llvm.rs:3336`) is
  deliberate: a panic in an in-place clause doesn't release what the
  performing frame holds.
- How the prelude reads the context on Linux, and what that costs.
- The code-size threshold, and whether the restriction to effects with an
  in-place handle is needed.
- S3's marker: a context field or a capture.

## Future possibilities
[future-possibilities]: #future-possibilities

- **Trims after S1**, each measured: pass the state's cell to the clause
  instead of storing it in the context; skip the copy and release of a
  state or argument whose type is known to be an Int; drop the unused
  `resume` argument (0207's drawback), which also shortens the array.
- **A known clause called with the fast convention**, without the guard,
  where the compiler knows the handle (the Core evidence pass's lexical
  case): the prototype's guarded direct call saved nothing, so this is
  worth it only where no guard is needed.
- **S2**, if a program meets its condition.
