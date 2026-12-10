- Feature Name: An in-place clause gives back its value, with no call of `resume`
- Start Date: 2026-12-04
- Status: Partially Implemented (S1 natively on `main`, see [S1 as built](#s1-as-built); S2 on `bench/perf-gaps`, see [S2 as built](#s2-as-built); the VM step open)
- Proposal PR:
- Flux Issue: KI-247

## Summary
[summary]: #summary

A clause that resumes once, as its last act, runs in place at the perform
(proposal 0205), but it is still compiled as a function of a `resume`
closure, which it calls. This proposal compiles the call away: in an
in-place handle's clause, `resume(v)` becomes `v`, and `resume(v, s)`
becomes a write of `s` into the handler's state followed by `v`, which is
what the runtime's in-place `resume` does today. The clause keeps its
parameters, so nothing that calls it changes. A second stage then trims
what remains of a perform in the runtimes, measuring each step.

## Motivation
[motivation]: #motivation

KI-247: natively, with `-O`, `benchmarks/flux/countdown.flx` retires about
339 instructions per perform, 13.60 G for 40,000,000 performs, where
OCaml 5's port retires about 136, and the direct-style twin about 4 per
turn of the loop, which performs twice. counter and iterator are the same shape. Their
handles run in place and allocate nothing, so the whole cost is calls:

| Where a sample of countdown lands | Share |
|---|---:|
| `flux_call_closure`, `flux_call_closure_exact` | 28% |
| `perform_in_place` | 22% |
| `flux_drop`, `flux_dup`, on values they leave alone | 23% |
| `_tlv_get_addr` (the thread's context, on macOS) | 6.5% |
| `flux_perform` | 6% |
| the Flux code | ~10% |

Calling `resume` is three generic calls deep (`flux_call_closure_exact`,
`flux_call_closure_c`, `flux_call_closure`) before
`flux_resume_in_place_state_entry` writes the state and gives back its
first argument. On the VM a countdown turn costs 24 Rust heap allocations
and about 14,850 machine instructions, against about 2,700 for the twin;
but there the handle doesn't run in place (see "S1 as built").

In the effects suite six programs have in-place handles, read from the
kind each `EvvInsert` carries in their LIR: countdown, counter, iterator
(`InPlacePure`), tree_explore and parsing_dollars (one `InPlacePure` handle
each, beside others) and handler_sieve (`InPlace`).

## Guide-level explanation
[guide-level-explanation]: #guide-level-explanation

Nothing changes for Flux programmers. A clause such as

```flux
get(resume, s) -> resume(s, s)
```

behaves as it does: its handle runs it in place because every path through
it ends in one call of `resume`. What changes is that such a call no
longer is one. The clause gives back the value it resumes with, and writes
the state it resumes with, as Koka's `fun` clauses do, except that Flux
finds the shape itself instead of asking for a separate keyword.

For compiler contributors: in a clause of a handle whose kind is `InPlace`
or `InPlacePure` (`src/aether/tail_resumptive.rs`), the `resume` parameter
is never called. It is still passed, so every caller keeps its convention.

## Reference-level explanation
[reference-level-explanation]: #reference-level-explanation

### Why the rewrite is exact

`handle_kind` gives a handle an in-place kind only when every clause passes
`resumes_once_as_last_act`: every path ends in exactly one call of
`resume`, with all its arguments, and `resume` appears nowhere else, not in
those arguments, not in a `dup` or a `drop`. Every caller of such a clause
found so far passes a `resume` that only gives back its argument and sets
the state: `flux_perform` sends every perform to an in-place entry through
`perform_in_place`; `flux_perform_direct`, which performs to built-in
effects reach, and with `FLUX_YIELD_CHECKS=0` performs to any effect
without a state, passes an identity closure, which also counts its calls
(see "S1 as built"); the VM's `OpPerform`
runs it through its in-place branch, or its direct branch with the identity
closure. The `resume` is one of these:

- natively, `flux_resume_in_place` (no state), which gives back its
  argument, or `flux_resume_in_place_state`, which writes its second
  argument into `flux_thread_ctx.in_place_cell`, drops the cell's previous
  value, and gives back its first;
- on the VM, the identity closure (no state), or a `Continuation` whose
  `in_place_marker` names the handler whose state it sets.

So `resume(v)` is `v`, and `resume(v, s)` is "write `s` as that handler's
state, then `v`", with the same ownership: the call consumes `v` and `s`,
and the rewrite moves `v` into the result and `s` into the cell.

A clause that yields part-way (it performs to a handler at a prompt) is
re-entered later by `flux_in_place_reentry_entry`, which sets
`in_place_cell` to the cell of the entry it finds by marker before running
the rest of the clause (KI-236). The rewritten write reads the same field
at the same point, so it lands where the call's write lands today.

### S1: the rewrite

- **Native.** `lower_handler_clause_aether` (`src/lir/lower.rs`) knows the
  handle's kind (`handle_kind`, already computed in `lower_handle_aether`).
  For an in-place kind it records the clause's `resume` binder, and the
  lowering of an `App` or `AetherCall` of that binder emits, for two
  arguments, a new primop `InPlaceSetState(s)` and gives back `v`; for one
  argument it gives back `v`. `InPlaceSetState` calls a runtime function
  with the body of `flux_resume_in_place_state_entry`'s write.
- **VM.** The same in the CFG lowering of a clause (`src/core/to_ir/`,
  where `fn_ctx.rs` computes the kind), with an opcode that sets the state
  of the handler running in place. The VM keeps that handler's marker
  while the clause runs, as the C runtime keeps its cell, so `OpPerform`'s
  in-place branch passes the identity closure for `resume` instead of
  allocating a `Continuation`. Whether `src/compiler/expression.rs`'s
  `compile_handle` still compiles any handle is to be checked in S1; if it
  does, it gets the same rewrite.
- Nothing else changes: the clause's parameters, the evidence entry, the
  runtime's callers (`perform_in_place`, `flux_perform_direct`, the VM's
  direct and in-place branches), lldb's view of a clause's frame
  (`resume=<closure>`), and the debug-heap counts, since neither `resume`
  allocated natively.

### S2: what remains of a perform, one step at a time

Each step is measured on its own against S1, and kept only if it lowers
countdown's instructions without raising another program's:

- `perform_in_place` calls the clause's entry function directly when the
  clause is a closure of the right arity, rather than through
  `flux_call_closure_c`.
- `flux_dup` and `flux_drop` of the argument and the state are skipped for
  values that aren't pointers, with the test inline in the caller.
- The thread's context is read once per perform where it is read three or
  four times now.
- On the VM, the in-place branch stops collecting arguments into a `Vec`
  and cloning the evidence entry.

### What is measured

- **Stop line:** if any program in the effects group runs more than 1%
  more native instructions than on `bench/effects`, the work stops and
  reports. S1 removes work and adds none, so any rise means the rewrite
  does something unexpected.
- **Expected:** fewer instructions per perform for countdown, counter and
  iterator, and for the in-place handles of tree_explore, parsing_dollars
  and handler_sieve; on the VM, `vm_allocs` per perform to an in-place
  handle with a state down by at least one. No number is promised before
  S1 measures it.

### Tests

- A LIR test: an in-place handle's clause calls no closure for its
  `resume`. It fails today, where the clause calls `resume`.
- A VM test on the metrics: a loop of performs to an in-place handle with
  a state allocates fewer times per perform than today.
- Parity fixtures for the cases the rewrite must keep:
  - a clause with a state that performs to an outer handler at a prompt
    before its `resume(v, s)`, so the write happens after re-entry;
  - the same with the outer handler resuming twice, so the write happens
    once per branch, each to its own copy of the cell (KI-236);
  - a clause whose branches resume with different states.
- The fixtures of KI-236, KI-238, KI-243 and KI-244, on every way, with no
  leaks on `llvm_heap`.

### S1 as built

- **Native, as above.** The rewrite is in `lower_in_place_resume`
  (`src/lir/lower.rs`), reached from `lower_call_expr_aether` for the
  clause's `resume` binder when `lower_handle_aether` found an in-place
  kind. `InPlaceSetState` takes the state alone, and
  `flux_in_place_set_state(state)` writes it into
  `flux_thread_ctx.in_place_cell`; `flux_resume_in_place_state_entry` now
  calls it too. An argument the call only borrowed is copied, since the
  call consumed both.
- **`flux_perform_direct` counted its `resume`.** Its identity closure is
  `flux_resume_mark_called`, and after the clause returns it reports E1200
  when there were no calls and E1201 when there were two. A handle of a
  built-in effect whose clauses run in place reaches it on the default
  path, so S1 broke it (`effect_in_place_builtin_effect_handler_ki247.flx`).
  `flux_perform_direct` now sends an in-place entry to `perform_in_place`,
  which also gives the clause the cell and the handle's evidence. With
  `FLUX_YIELD_CHECKS=0`, where `bench/effects` stopped every handle with a
  state with E1000, countdown and the branches fixture now run correctly;
  KI-248's shape still doesn't.
- **The VM is unchanged.** Its handles are compiled by the AST compiler
  (`compile_handle`, `src/compiler/expression.rs`): the CFG path
  (`can_compile_ir_cfg_function`) refuses a function with a jump to an
  earlier block, which every `if` and nested `handle` makes, and across
  `tests/parity/` it compiled no handle. The AST compiler's test
  (`is_handler_tail_resumptive`) accepts only a one-argument `resume`, so
  a handle with a state is `Captured` on the VM, and countdown's 24
  allocations a turn are a capture's. A rewrite in `src/core/to_ir/` would
  never run, so S1 has none; making the VM run a handle with a state in
  place is a separate change (KI-248 is a bug in what it does now).
- **Measured** (`-O`, the full sizes, instructions retired, against
  `bench/effects` at 58d45c23): countdown 13.60 G → 11.08 G, counter
  13.64 G → 11.12 G, iterator 14.06 G → 11.58 G, handler_sieve 6.10 G →
  4.74 G, tree_explore 5.80 G → 5.59 G; the other fourteen within 0.02%,
  rec_evenodd 0.4% lower.
- The evidence pass's `ev_lam` copies of a clause, called with an identity
  `resume`, aren't under a handle and so aren't rewritten.

### S2 as built

Built on `bench/perf-gaps` (Perf Gaps task T7), after two runtime fixes
there had already cut countdown from 277 instructions a perform to 229.5:
KI-253 (`flux_drop`'s frame) and KI-255 (the thread's context on macOS).
All three steps are in `runtime/c/effects.c`; the compiler is unchanged.
Measured with `-O` at the full sizes, instructions retired, each step
against the one before:

| Step | Commit | countdown, a perform | Also |
|---|---|---:|---|
| Before | 72efb89c | 229.5 | |
| The clause's entry called directly | 5a9d98d0 | 210.5 | handler_sieve −10%, parsing_dollars −5% |
| Counts changed in place | 3755f7a7 | 197.9 | handler_sieve −6.5%, parsing_dollars −1.7% |
| One context read, no stack protector | 7c8b44e5 | 178.0 | handler_sieve −12.6%, parsing_dollars −5.7% |

- **The entry, directly.** Closure entries use the C convention
  (`src/llvm/codegen/closure.rs`), so `perform_in_place` reads the clause's
  entry and remaining arity and calls the entry itself when the arity is
  the number of arguments it passes (`call_clause`). Anything else still
  goes through `flux_call_closure_c`. Every clause the benchmarks and the
  in-place fixtures run takes exactly its arguments; whether the compiler
  ever makes one that doesn't wasn't checked, and it would still run
  correctly. This needed no compiler change, so `src/lir/` isn't touched.
- **Counts in place.** The perform's copy and release of the state and the
  argument, and `flux_in_place_set_state`'s release of the state it
  replaces, skip an immediate and change a count one thread owns in place
  (`perform_dup`, `perform_drop`), as compiled code's `flux_dup_inline` and
  `flux_drop_inline` do; a shared or sticky count, or a last reference,
  still reaches the runtime. Skipping only the immediate, and calling
  `flux_drop` otherwise, made parsing_dollars 1.7% slower, since its state
  is a tuple and the test then ran twice. The entry's kind and the arity are
  small tagged Ints, read with a shift.
- **One context read.** `flux_perform` reads the context and passes it to
  `perform_in_place`, which no longer reads it itself. The argument arrays
  brought in a stack protector, a load and a compare on every perform;
  `perform_in_place` is now built without one where the compiler offers
  `no_stack_protector`.

Over the three steps countdown, counter and iterator retire 22% fewer
instructions, handler_sieve 26.5%, parsing_dollars 11.9% and tree_explore
3.2%. rec_fib, generator, resume_nontail and product_early, which have no
in-place handle, move by under 0.05%. Now 56% of countdown's samples are
`perform_in_place`, 18% `ctx_here`, 9% `flux_in_place_set_state` and 8%
`flux_perform`.

Not done:

- **The VM step.** The VM runs no handle with a state in place (see "S1 as
  built"), so countdown never reaches its in-place branch.
- **`flux_call_closure`'s own frame.** Its exact path saves six register
  pairs that only its other paths need. It is off the perform path now, but
  every other closure call pays it; it is KI-262.

## Drawbacks
[drawbacks]: #drawbacks

- A clause's `resume` parameter stays, unused. Removing it would save
  passing one argument, but every caller of a clause would change, and so
  would what lldb shows of a clause's frame. That is left for later.
- The compiled clause no longer says, in LIR or bytecode, that it resumes;
  someone reading a dump sees a state write and a return. The handle's
  kind, the constant its `EvvInsert` carries, says why.

## Rationale and alternatives
[rationale-and-alternatives]: #rationale-and-alternatives

- **Runtime trimming alone** (S2 without S1): a direct call of the static
  `resume` closure, inline pointer tests, one read of the thread's context.
  It keeps a call per `resume` and the VM's `Continuation`, and much of it
  speeds up a call that S1 removes; so S1 comes first and S2 is measured
  against it.
- **A `fun` keyword, as Koka has:** the programmer marks a clause that
  gives back its value. Flux already finds the shape, so a keyword would
  only add a way to say what the compiler knows.
- **Inlining the clause at the perform:** the handler is found at run time,
  through the evidence, so the clause isn't known where the perform is
  compiled. Specialising performs to statically known handlers is a larger
  change, in the spirit of Koka's static evidence indices (proposal 0206's
  "Future possibilities").

## Prior art
[prior-art]: #prior-art

- Koka, `2d0d6f4851`:
  - `lib/std/core/hnd.kk`: `clause-tail1` builds
    `Clause1(fn(_m,ev,x){ under1(ev,op,x) })`, and `under1` swaps in the
    handler's evidence, calls `op(x)`, wraps the rest with `yield-cont` if
    the operation yielded, and puts the evidence back. No `resume` is built
    or called. `clause-tail-noop1` calls `op(x)` without the swap, as
    Flux's `InPlacePure` runs without one.
  - `src/Type/Infer.hs`, `inferHandler`: `val` and `fun` clauses become
    `clause-tail`, `ctl` clauses `clause-control`, chosen by the keyword
    and never from the body. A commented-out rule would have sent a `ctl`
    clause that never mentions `resume` to `clause-never`.
    `src/Core/AnalysisResume.hs` classifies how a clause uses `resume`
    (`ResumeTail` among others), but its import in `Infer.hs` is commented
    out.
- OCaml 5: a perform always switches to the handler's fiber; a clause that
  ends in `continue k v` switches back. There is no in-place path; its
  countdown retires about 136 instructions per perform.
- Proposal 0205, part A, which made these clauses run in place.

## Unresolved questions
[unresolved-questions]: #unresolved-questions

- Whether the VM should run a handle with a state in place, as the native
  backend does, and so whether its AST compiler should take the rewrite
  (see "S1 as built").
- How far a perform can go below 178 instructions without the compiler's
  help (S2 as built). KI-255's fix made the context's declaration no
  obstacle.

## Future possibilities
[future-possibilities]: #future-possibilities

- Dropping the unused `resume` parameter, with lldb's frame view and every
  clause caller updated together.
- The same rewrite for `LastAct` and `LastActPure` clauses on the paths
  where they resume as their last act, which would need the clause to know
  at run time how it was reached.
- Specialising a perform whose handler is statically known.
