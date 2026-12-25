- Feature Name: Raw Int workers for direct calls
- Start Date: 2026-12-08
- Status: Implemented (see [As built](#as-built))
- Proposal PR:
- Flux Issue: KI-256 part b (Perf Gaps task T12)

## Summary
[summary]: #summary

Natively, every Flux function takes and returns tagged words, so a direct
call to an Int function untags its arguments and retags its result, and the
tagged arithmetic hides an associative add from LLVM's tail-recursion
elimination. This proposal gives a function that can't yield, and has an
Int parameter or an Int result, a **worker** that takes and returns raw
`i64` for those positions. Known, exact-arity calls in the same module call
the worker. The function's own symbol stays as a tagged **wrapper**, which
unboxes, calls the worker and boxes, so closures, other modules and the
runtime keep the ABI they use today. A hand-edited prototype runs fib(42)
in 380 ms, from 703 ms, against Rust's 377 ms, and tak(33) in 318 ms, from
366 ms, against Rust's 323 ms. S1 is the same-module worker on the native
backend. Cross-module workers (S2) and Bool and Float positions (S3) are
described and not proposed.

## Motivation
[motivation]: #motivation

After Perf Gaps T11 (KI-256 part a, `02bcdeaa`), an Int call result is no
longer dropped, and fib's IR has no `invoke`. What is left is the tagging.
`benchmarks/flux/fibonacci_recursive.flx` at 42, natively with `-O`, still
retires 10.36 G instructions in about 0.70 s; Rust's port retires 7.55 G in
0.38 s. fib's function today:

```llvm
define fastcc i64 @flux_fibonacci_recursive_fibonacci(i64 %v0) uwtable {
  %v1 = ashr i64 %v0, 1                  ; untag n
  ...
  %t6 = shl i64 %v18, 1                  ; retag n - 1
  %v19 = or i64 %t6, 1
  %v20 = call fastcc i64 @flux_fibonacci_recursive_fibonacci(i64 %v19)
  %v22 = ashr i64 %v20, 1                ; untag the result
  ...
  %v30 = add i64 %v22, %v29
  %t8 = shl i64 %v30, 1                  ; retag the sum
  %v31 = or i64 %t8, 1
```

Rust's `fib(n - 1) + fib(n - 2)` becomes one recursive call and a loop that
accumulates: LLVM's TailCallElim treats an associative operation applied to
a recursive call's result as an accumulator. Flux's sum is
`((x >> 1) + (y >> 1)) << 1 | 1`, which isn't of that form, so both calls
stay.

### The prototype

The KI-256 investigation measured a worker by hand, outside the compiler,
with `nounwind` and no personality (variant D, 370 ms,
`.verify/perfgap/calls/FINDINGS.md`). To check that it holds with the
attributes Flux actually emits, the prototype took each program's own
module from a real `-O` build, rewrote one function by hand, compiled it
with `cc -c -x ir -O2` as the pipeline does, and linked it with the
captured link line. Relinking the unmodified module reproduces the build
within 0.01% of instructions. Measured on an Apple M5 Pro at `ac0b71e6`,
hyperfine `-N`, 2 warmups and 10 runs (`.verify/perfgap/workers/`):

| Program | Variant | Wall, mean | Instructions | Cycles |
|:---|:---|---:|---:|---:|
| fib(42) | as built | 703.2 ms | 10.36 G | 3.09 G |
| | **worker, Flux's attributes** | **380.2 ms** | **7.12 G** | **1.66 G** |
| | worker, `nounwind` | 399.3 ms | 7.12 G | 1.66 G |
| | Rust | 377.0 ms | 7.55 G | 1.65 G |
| tak(33) | as built | 366.4 ms | 10.91 G | 1.61 G |
| | **worker, Flux's attributes** | **317.7 ms** | **9.72 G** | **1.42 G** |
| | worker, `nounwind` | 315.2 ms | 9.72 G | 1.42 G |
| | Rust | 323.0 ms | 10.21 G | 1.47 G |

The outputs are identical. `nounwind` changes nothing, so this proposal
doesn't need it. The worker for fib compiles to the code Rust's does:

```text
_flux_fibonacci_recursive_fibonacci$w:
    cmp  x0, #0x2 ; b.hs ...
    sub  x0, x19, #0x1
    bl   _flux_fibonacci_recursive_fibonacci$w   ; fib(n - 1)
    sub  x19, x19, #0x2                         ; n -= 2, then loop
    add  x20, x0, x20                           ; the accumulator
```

tak gains a second way. Its first two call results are tagged words held
across the next calls, which Aether counts, so today the second and third
calls are `invoke`s whose landing pads drop them. A raw result holds nothing
to drop, so the landing pads go.

The Perf Gaps card's target is fib(42) within 10% of Rust's time, with tak
not slower. The prototype meets both.

### Why it wasn't done before

Proposal 0140's Phase 10 emitted a raw copy `flux_X$w` of every function
whose parameters and result were Int, from an emitter "worker mode" in
which every value was raw and nothing was counted. Only another worker
called one and no wrapper did, so no program ran them, and `e6e6d090`
removed them: "a raw calling convention that callers use comes with the
raw-Int work (KI-039)". That work since made `IntRep` binders raw words
inside a function (`38ab1827`) and added `LirFunction.raw_ints` for "a raw
parameter or a raw call result" (`b6b5598f`, `src/lir/mod.rs:547`). So far
it holds only lowering's own raw temporaries (`mark_raw`,
`src/lir/lower.rs:3196`); no parameter or call result is raw. The LIR verifier already requires a raw argument
where the callee's parameter is raw (`src/lir/verify.rs:675-695`). This
proposal is that calling convention.

## Guide-level explanation
[guide-level-explanation]: #guide-level-explanation

Nothing changes in the language. For compiler contributors:

- A native build picks **workers**: top-level functions that can't yield
  and have an Int parameter or an Int result. Each keeps its name as a
  tagged wrapper, and gains a function named `X$w` whose Int parameters,
  and possibly its result, are raw `i64`.
- A call `f(a, b)` where `f` is a worker in the same module, with exactly
  its arity, calls `f$w`. Its Int arguments are passed raw, and if the
  worker's result is raw, so is the call's.
- Everything else calls the wrapper: a closure made from `f`, a partial
  application, another module's call, and the runtime. The wrapper is
  small, and LLVM inlines it where it can see it.
- The VM is unchanged. Its unboxes are copies already
  (`src/core/to_ir/primop.rs:334-338`).

In `--dump-aether`, a worker's Int parameter is no longer unboxed at the
top of the function, and a call to a worker has no `UnboxIntMove` after
it. In the LLVM IR, `define internal fastcc i64 @"flux_M_f$w"(i64 ...)`
appears beside `@flux_M_f`, and the recursive calls name the worker.

### What a worker means for Ints beyond 63 bits

`Int` is a 64-bit integer that wraps on every backend
(`src/shared/int_arith.rs`). Natively a tagged Int has 63 bits, and a value
that leaves them is truncated where it is tagged (KI-039). Raw Ints already
live inside function bodies; a worker only moves the points where they are
tagged, from every call to the wrapper and the uniform positions (fields,
closures, other modules).

- For `+`, `-` and `*`, keeping the low 63 bits commutes with the
  operation. A value that is tagged at the end, after any number of raw
  steps, is what native code computes today.
- Comparisons, `/`, `%` and right shifts of an intermediate beyond 63 bits
  now see all 64 bits, as the VM does.

So a program's output changes only if its Ints leave 63 bits, which already
makes native differ from the VM, and it changes toward the VM's output. For
example (`.verify/perfgap/workers/wide.flx`):

```flux
fn quarter(x: Int) -> Int { x / 4 }
fn is_pos(x: Int) -> Bool { x > 0 }
// main: let n = 2305843009213693952   // 2^61
//       print(quarter(n * 4)); print(is_pos(3000000000000000000 * 2))
```

The VM prints `-2305843009213693952` and `true`. Native code without `-O`
prints `0` and `false`, because `n * 4` is tagged on its way into
`quarter`. With `-O` it prints the VM's values already, because LLVM
inlines both callees into `main`. With workers, both native ways print the
VM's values.

## Reference-level explanation
[reference-level-explanation]: #reference-level-explanation

### S1: same-module workers, native only

**Choosing workers.** A new `src/aether/workers.rs` defines
`WorkerAbi { raw_params: Vec<bool>, raw_result: bool }` and a `WorkerMap`
from `CoreBinderId` to `WorkerAbi`, and a single check,
`worker_call(map, callee, nargs)`, used by boxing, its checker and LIR. A
def is a worker if:

1. it is a top-level `Lam` with no captures, isn't `main`, and has no
   dictionary parameters;
2. its name appears once in the program, as `owned_clone::candidates`
   requires (`src/aether/owned_clone.rs:38-51`), so that LIR's name-based
   re-resolution (`prefer_same_module_binder`, `src/lir/lower.rs:1296`)
   can't send a worker call elsewhere;
3. it has an Int parameter or an Int result;
4. it can't yield. Core drops effect rows, so this is a property of the
   body: `owned_clone::effect_free_functions`
   (`src/aether/owned_clone.rs:499`) already rejects a perform, a handle, a
   lambda, local recursion, a closure call and a call it can't resolve,
   with a fixpoint over the callees. It doesn't look at primops. Natively
   the file-system primops yield (`src/lir/mod.rs:799-813`), and the fiber,
   task and TCP primops yield through their runtime functions
   (`is_direct_async_extern_symbol`, `src/lir/mod.rs:586-656`). A
   whitelist, `CorePrimOp::cannot_suspend`, is added: arithmetic,
   comparisons, bit operations, the boxing primops and `Panic`. A def that
   calls any other primop isn't a worker.

A parameter is raw if its binder is `IntRep` and the body reads it raw: in
a raw primop, as a scrutinee matched against Int literals, or as a raw
argument of a worker call. A parameter the body only passes on tagged, to
a field, a closure or another module, stays tagged, so the worker never
has to box it again. This is GHC's boxity rule, and it is a fixpoint over
the worker calls, started with every `IntRep` parameter raw. The result is
raw if the def's result type is Int and every tail (counting
`let r = f(x); r`) is a raw Int value, a `Panic`, or a call to a def whose
result is raw: a greatest fixpoint, so mutual recursion through tail calls
keeps its tail calls. A def left with no raw parameter and no raw result
isn't a worker. Only a call with exactly the def's arity is a worker call.

The map is computed in `lower_with_clone_names` before
`explicit_boxing::run` (`src/aether/mod.rs:1060`), only when the caller
says it is a native build, and is kept on `AetherProgram`, never on
`CoreDef`, which the VM and module interfaces share.

**Boxing** (`src/aether/explicit_boxing/`). Today every parameter is a
uniform *source* and every call takes uniform arguments and gives a uniform
result (`mod.rs:1-18`, `:162`, `:346-353`). With the worker map:

- a worker's Int parameters stay raw `IntRep` binders, not sources;
- its body, and every return from it, is boxed for its own result rep;
- a worker call's Int arguments are lowered at `Raw`. A parameter is
  consumed by its raw copy when it can be moved, and anything else read
  raw goes through a borrowing `UnboxInt`, as `var_as` (`:240`) already
  does. `reads_raw` (`:676`) counts these positions;
- a worker call with a raw result isn't a `uniform_producer` (`:470`), so
  the `let` that binds it takes the raw path with no unbox.

The checker (`check.rs:94-104`, `:221`) checks a worker's parameters and
body against its `WorkerAbi`, and a worker call's arguments by position.

**Borrow modes.** A raw parameter is fixed at `Owned` after borrow
inference. Today an Int parameter read raw is consumed by `UnboxIntMove`
(`CorePrimOp::takes_arg`, `src/core/mod.rs:1987`), so its mode is already
`Owned`, and the module interface (`borrow_signatures`,
`src/types/module_interface.rs:158`) stays byte-identical. Fingerprints
don't move, and neither do the cache keys frozen by proposal 0204;
`compiler_build_id` invalidates the objects. It also keeps borrowed-argument
guards off raw words, which have nothing to count.

**Consuming clones** (proposal 0200). `plan_clones` copies the boxed body,
so a `$own` clone of a worker already has raw parameters, and the calls
retargeted to it were worker calls. The clone takes the worker's
`WorkerAbi` and gets no wrapper.

**LIR** (`src/lir/`).

- The wrapper keeps the def's `LirFuncId` and name. Closures,
  `.closure_entry` (`src/lir/emit_llvm.rs:533`), calls by name and other modules'
  `DirectExtern` calls reach it unchanged. Its body unboxes the Int
  parameters with `UnboxInt { release: true }`, calls the worker, and boxes
  a raw result.
- The worker gets a synthetic id and the name `X$w`; `$` survives symbol
  sanitizing.
- `LirFunction` gains `raw_result` and `is_worker`. Raw parameters and raw
  call results go into `raw_ints`.
- A call is a worker call if the binder as written is a worker and the
  arity is exact, decided before any re-resolution (`lower_call_expr_aether`,
  `lower.rs:3666`).
- If a worker is in `direct_async_func_ids` (`src/lir/mod.rs:693`), which
  `promote_tail_calls` already computes (`lower.rs:944`), compilation stops
  with an internal error. A gap in the whitelist becomes a compile failure,
  not a raw value read as a yield sentinel.

New verifier rules (`src/lir/verify.rs`): a `Return` is raw if and only if
the function's `raw_result` (`:700`); the result of a call to a
raw-result function is raw; a `TailCall` has the same result rep on both
sides; no closure and no `DirectClosure` names a worker.

**Emitter.** A worker has internal linkage and no `.closure_entry`. It
keeps the def's debug info and name, so a backtrace shows `fibonacci` and
its raw parameters show as `FluxInt` (`src/lir/emit_debug.rs`, through
`raw_words`); `tools/lldb/flux_lldb.py` already renders `FluxInt`. The
wrapper's debug info is artificial, with no location, so a breakpoint on
the def's line stops once.

**Tail calls.** A worker's tail call to a raw-result worker stays a tail
call. A function that isn't a worker and tail-calls a raw-result worker
boxes the result, which costs one frame. That can't build up: a worker
calls only functions that can't yield, so no recursive cycle passes
through a function that isn't a worker.

**At the KI-039 flip.** When an out-of-range Int becomes a heap box, the
wrapper's `UnboxInt { release: true }` and the call sites'
`UnboxIntMove` carry it into the worker as an `i64`, and `BoxInt` makes
one for a result out of range. A worker never sees a box, so it needs no
fallback path. This is why raw parameters are fixed at `Owned`: the unbox
that consumes the box is the caller's.

### Tests

- An IR test (`tests/native_llvm/llvm_codegen.rs`): for
  `fn fibonacci(n: Int) -> Int`, the module defines
  `internal fastcc i64 @"flux_..._fibonacci$w"(i64`, its recursive calls
  name the worker, and the wrapper has one `ashr`, one call and one
  `shl`/`or`. Today the recursive calls take a tagged word. It replaces
  `an_int_function_has_no_unused_worker_copy`, which asserts that no `$w`
  function is emitted, from the time 0140's workers were removed.
- Unit tests:
  - `workers.rs`: a perform, a closure call, a yielding primop, `main`, a
    name defined twice and an imported call each disqualify; the
    raw-result fixpoint through mutual tail calls.
  - `explicit_boxing`: a worker's parameters stay `IntRep`; no box before
    a recursive call and no unbox after it; the checker accepts a worker
    and rejects a raw argument to a function that isn't one.
  - The verifier: one test for each new rule.
- A parity fixture, `tests/parity/arith_int_workers.flx`, on every way:
  a worker passed as a closure; ping/pong mutual recursion over 2,000,000
  steps; a worker with an Int and a list parameter that gets a `$own`
  clone; and the beyond-63-bit calls above, which fail on `llvm` today and
  pass with workers.
- An lldb test: a breakpoint on fib, `bt`, and `frame variable n`.
- `cargo xtask verify` against the base, since boxing and counting change:
  the Aether, LIR and LLVM dumps of every file with a worker change.

### As built
[as-built]: #as-built

On `bench/perf-gaps`: the prior art (`0a2682cc`), the tests (`b642cf78`),
choosing workers (`a15d6db1`), boxing (`5a70fd9e`) and LIR (`7c5ba58c`).
The design is as written above, with these differences:

- A function can't suspend only if no function it calls can either.
  `Flow.Event.sync_id` has no primop that yields, but calls the intrinsic
  `event_wait_id`, whose body is `primop EventWait`; LIR's check after
  `promote_tail_calls` caught it (`returning_functions`, `workers.rs`).
- The wrapper has debug info: the def's name, artificial, its code at line
  0. A fiber is named by its entry, which is the wrapper for a closure of
  a worker; `flux bt` hides the frame.
- A top-level value inlined where it's used is lowered from its boxed
  Core, so the Core call path calls workers too.
- In a raw worker's tail, a clone's `is_unique` branch joins raw words, as
  a `match` does; otherwise the clone's self-call stops being a jump.
- Explicit boxing's `let x = UnboxIntMove(x)` declares no second debug
  variable. Every parameter read raw showed twice in a debugger before;
  workers made it common.
- Left as it is: drop insertion names a call result with a `TaggedRep`
  temporary (`insert.rs`), so a clone's shared path boxes a raw-result
  worker's result and unboxes it again, once a call.
- No cache key moves: with `FLUX_BUILD_ID` pinned, the 40 `lib/Flow`
  interfaces are byte-identical to the base's.
- `-g` keeps workers, and the debugger suites pass. One change shows: a
  line that only returns a raw Int has no code of its own, so a breakpoint
  there binds to the next line.

The census: `lib/Flow` has 20 workers (Numeric and NonZero 5 each, List,
Primops, Fs and Tcp 2, Async and Process 1); the benchmark programs have
88 of their own, in 33 of 51. With `-O` on an Apple M5 Pro, hyperfine -N,
10 runs: fib(42) 399 ms and 7.12 G instructions (Rust 389 ms, 7.55 G),
tak(33) 337 ms and 9.72 G (Rust 347 ms, 10.21 G), the prototype's W
counts exactly.

## Drawbacks
[drawbacks]: #drawbacks

- One more function per worker, the wrapper: a few instructions of code
  each, and a little more compile time.
- Boxing gets a second calling convention, which the checker and the LIR
  verifier have to enforce.
- The eligibility rule is conservative. A function that calls anything
  from another module, or through a closure, isn't a worker, until S2.
- A `-O` backtrace through fib loses frames once TailCallElim turns its
  recursion into a loop, as Rust's does.

## Rationale and alternatives
[rationale-and-alternatives]: #rationale-and-alternatives

- **Rewrite after LIR lowering.** Find `UnboxInt(param)` and
  `Return(BoxInt(x))` patterns and make the worker from them. Rejected:
  whether a value is raw would have to be worked out again through join
  parameters, copies and tagged constants, which boxing already knows
  (fib's returns are tagged constants through two phis). It would also
  change ownership after Dup/Drop insertion: a result that becomes raw
  still has its drops and its uniform uses, and replacing them would leak
  or free twice once a box can be a heap value.
- **0140's emitter mode.** Every value raw, nothing counted, decided in
  the emitter. It only works for functions whose every value is an Int,
  and no caller used it.
- **Inlining.** LLVM already inlines small callees with `-O`, which is why
  `quarter` above prints the VM's value. Recursion can't be inlined away.
- **Doing nothing.** fib stays at about 1.9× Rust's time. Every
  Int-recursive function pays the tagging, and tak keeps its landing pads.

## Prior art
[prior-art]: #prior-art

Read from the compilers' sources (GHC at `853d113a7f`; paths relative to
`compiler/GHC/`, OCaml's `asmcomp/` and `middle_end/`, Koka's `src/`):

- **GHC** splits after demand analysis (`Core/Opt/WorkWrap.hs`, `tryWW`
  and `splitFun`). Three of its rules carry over:
  - *Boxity.* A strict argument is unboxed only if no use in the body needs
    the box (Note [Boxity analysis], `Types/Demand.hs`), so a worker
    doesn't box it again. Flux's raw parameter rule is the same.
  - *CPR.* `cprFix` (`Core/Opt/CprAnal.hs`) starts every binder at bottom
    and joins over the branches. A branch that diverges is bottom, and a
    tail call to an unknown function or one without CPR loses it. Flux's
    raw result is the same fixpoint, with `Panic` as the branch that
    diverges.
  - *One decision.* A CPR property promised must be delivered (Note
    [Always do CPR w/w], `Core/Opt/WorkWrap/Utils.hs`). Flux's `WorkerMap`
    is the one record boxing, its checker and LIR all read.

  GHC never rewrites a call: the wrapper gets an unfolding the simplifier
  always inlines (`mkWWBindPair`), case-of-known-constructor cancels the
  box against the unbox, and recursive calls in the worker reach `$wf` the
  same way. An importer reaches the worker by inlining the wrapper's
  unfolding from the interface; there is no "worker of" field. Flux
  rewrites the known calls in boxing instead, which needs no inliner, and
  S2 would need that interface record.
- **OCaml** never unboxes an int across a call. It does arithmetic on the
  tagged word instead: `a + b` is `a + b - 1`, a comparison compares the
  tagged words, and a tag cancels an untag (`asmcomp/cmm_helpers.ml`,
  `add_int_caml`, `int_comp_caml`, `tag_int`). Flambda has Flux's split
  for another purpose: `remove_unused_arguments.ml` keeps a function's
  name as a stub that is always inlined and calls a worker with fewer
  arguments, and `direct_call_surrogates` (`flambda.mli`) sends known calls
  to the worker. Closures and `caml_curryN` see only the stub.
- **Koka** chooses the representation from the static type: an `int64` is
  an `int64_t` in a monomorphic function, and is boxed only at a
  polymorphic position (`Backend/C/Box.hs`, `bcoerceX`). A function value
  that reaches a boxed position is wrapped there in a lambda that boxes
  and unboxes (`boxCoerceFun`). Koka's `int` is arbitrary precision with a
  small-int fast path, tagged across calls.
- Neither OCaml nor Koka gets fib's accumulator loop: OCaml 5's port takes
  687 ms and Koka's 593 ms on the same machine (KI-256).
- **Flux**: proposal 0140 Phase 10 (removed), proposal 0200's consuming
  clones, whose selection and name rule this reuses, and the raw-Int work
  for KI-039.

## Unresolved questions
[unresolved-questions]: #unresolved-questions

- How many functions in the benchmarks and the standard library qualify.
  S1 reports a census.
- Whether `-g` builds should keep workers. They are proposed for every
  build, since debug info already renders raw Ints; if the debugger suite
  shows a problem, `-g` keeps the tagged function only, as KI-258's final
  yield did.

## Future possibilities
[future-possibilities]: #future-possibilities

- **Since KI-039:** Ints natively have all 64 bits, so nothing is truncated
  at a wrapper or a uniform position any more. A call of another module's
  function no longer rules a worker out when its type says it is pure: no
  effects, no function among its parameters, and called with exactly its
  arguments. The import itself is still called with uniform words.
- **S2: cross-module workers.** An importer can't work out from a scheme
  whether a function qualifies, since that depends on its body. It would
  need a field in the module interface beside `borrow_signatures`, and so
  a change to what the interface caches.
- **S3: Bool and Float positions.** A raw Bool is an `i1` or a 0/1 word.
  A raw Float would remove a heap box per call, which matters more than
  an Int's tag (nbody), but needs raw Floats inside function bodies first.
