- Feature Name: Native fibers for capture and resume, weighed against per-frame capture
- Start Date: 2026-12-10
- Status: Draft (a design note: nothing here is built, and no prototype was run)
- Proposal PR:
- Flux Issue: Perf Gaps task T16

## Summary
[summary]: #summary

When a native perform has to capture its continuation, every frame between
it and its handler returns and leaves a heap closure behind, and `resume`
runs those closures. OCaml 5 switches stacks instead, and spends 5 to 11
times fewer instructions per perform on the same programs. This note asks
whether Flux should do the same. It recommends:

1. **Keep per-frame capture as the general mechanism.** Async, multi-shot
   `resume` and handlers nested a million deep all depend on it.
2. **Make it cheaper first**, by moving references where it now copies and
   releases them. The second half of that work lets a call consume the
   closure it calls.
3. **Then decide about fibers with a small measurement prototype**, about a
   week's work, of one hybrid design: a continuation gets a stack of its own
   only once it is resumed.

Fibers also need the consuming call from step 2. Today the runtime can't
tell that a `resume` is being called for the last time, and a stack can be
resumed only once. So step 2 pays off whatever the prototype shows.

## Motivation
[motivation]: #motivation

The full-size benchmark runs of 2026-12-10 (macos-aarch64, `4ef8fc03`):

| Program | Flux native | OCaml 5.5.2 | Koka 3.2.9 |
|---|---|---|---|
| generator (23) | 639 ms, 18.92 G instructions | 209 ms, 1.68 G | 855 ms, 23.50 G |
| resume_nontail (10,000) | 460 ms, 10.13 G | 228 ms, 2.22 G | 567 ms, 14.53 G |
| mstate (300,000) | 36.5 ms, 0.84 G, 128 MiB | 15.9 ms, 0.12 G, 4.8 MiB | 40.5 ms, 1.19 G, 3.0 MiB |

Divided by the number of performs, which follows from each program's size:

| Program | Performs | Flux | OCaml | Koka |
|---|---|---|---|---|
| generator | 8.39 M | 2,255 | 200 | 2,801 |
| resume_nontail | 10 M | 1,013 | 222 | 1,453 |
| mstate | 0.6 M | 1,405 | 203 | 1,983 |

Koka captures the way Flux does and is slower on all three, so this is the
cost of the technique more than of our version of it.

Only handles that capture are affected. When every clause resumes exactly
once, as its last act, the clauses run in place and no continuation is built
(proposal 0205). When no clause mentions `resume`, none is built either
(KI-258).

### Where the time goes

Samples of the native programs, taken 2026-12-10 with the benchmark's own
binaries at larger sizes (generator 25, resume_nontail 40,000), about 2,100
samples each:

| Function | generator | resume_nontail |
|---|---|---|
| `flux_drop_free` (releases a block's children and frees it) | 26.7% | 25.5% |
| `flux_compose_trampoline` | 15.5% | 10.0% |
| `flux_dup` | 12.2% | 3.6% |
| `flux_drop` | 4.5% | 5.6% |
| `flux_call_closure` | 7.5% | 8.6% |
| `flux_yield_prompt` | 3.3% | 11.2% |
| allocation (`take_block`, `flux_gc_alloc_filled`) | 10.9% | 12.4% |

Copying, releasing and freeing references is the largest cost, at 43% and
35%. Unwinding isn't: resume_nontail captures a single frame per perform and
still retires about 1,013 instructions, so most of its cost is fixed work
around the frame.

### What a capture does to a reference

Take a value that a frame owns across a perform. Today its count changes
four times per capture and resume:

1. `flux_make_closure` retains it for the frame's closure
   (`flux_retain_i64s`, `src/llvm/codegen/closure.rs`).
2. The frame releases its own reference (`build_yield_block_instrs`,
   `src/lir/emit_llvm.rs`).
3. The continuation's entry copies it (`synthesize_entry`,
   `src/lir/cont_split.rs`), because the closure may be resumed again.
4. Releasing the closure releases the closure's reference.

When the continuation is resumed once, which is the common case, all four
could be moves. The first two could be a single move even when it isn't.

## Guide-level explanation
[guide-level-explanation]: #guide-level-explanation

Nothing changes for someone writing Flux. `resume` stays an ordinary
function that can be stored, called later, called twice or never called.
This is for compiler contributors, who need three terms:

- **Closure form.** A continuation as a chain of heap closures, one per
  suspended frame. It can be resumed any number of times, on any thread.
  This is the only form today.
- **Stack form.** A continuation as a suspended native stack. Resuming it is
  a stack switch. It can be resumed once, on the thread that owns it.
- **Conversion.** Turning a stack form into a closure form. The stack's
  suspended perform returns the yield sentinel, as it would have without
  fibers, and each frame builds its closure on the way out.

Conversion is what makes a hybrid possible. Compiled code already knows how
to leave any perform by building closures, so a stack can be turned into
closures at any time without stack maps. The reverse isn't possible.

This program is why the stack form can't be used blindly. It prints 24 on
both backends (run 2026-12-10), and must continue to:

```flux
type Gen = Empty(Int) | Thunk(Int, () -> Gen)

effect Yield {
    yield : (Int) -> Int
}

fn body() -> Gen with Yield {
    let a = perform Yield.yield(1)
    let b = perform Yield.yield(a + 10)
    Empty(a + b)
}

fn gen() -> Gen {
    body() handle Yield { yield(resume, v) -> Thunk(v, \() -> resume(v)) }
}

fn last(g: Gen) -> Int {
    match g {
        Empty(n) -> n,
        Thunk(_, f) -> last(f()),
    }
}

fn twice(g: Gen) -> Int {
    match g {
        Empty(n) -> n,
        Thunk(_, f) -> last(f()) + last(f()),
    }
}

fn main() with IO {
    print(twice(gen()))
}
```

## Reference-level explanation
[reference-level-explanation]: #reference-level-explanation

### Step 1: a frame moves its references into its closure

A frame's closure is built from values whose ownership the compiler knows:
`moved` in `YieldCont` lists those the frame owns. Store them without
retaining them, and leave out the releases that follow. A lent capture is
still retained, and a raw Float's fresh box can be moved in too.

This needs no knowledge of how often the continuation is resumed. It saves
two of the four count changes per owned capture. The change is in
`src/lir/emit_llvm.rs` and in a variant of `flux_make_closure`
(`src/llvm/codegen/closure.rs`).

### Step 2: a call can consume the closure it calls

A closure call only borrows its callee, and inside a lambda a capture is
lent (`src/aether/insert.rs`, 0189 V2). In generator:

```text
Thunk(v, f) ->
  let next = aether_call[] f()      // f lent: g still holds it
  drop g in                         // released only now
    aether_call[owned, owned] sum(…, next)
```

While `f` runs, the thunk holds `f` and `f` holds `resume`, each with a
count of 1. The counts in the `twice` program above are the same during its
first `f()`. **A count of 1 at the time of the call therefore doesn't mean
that this is the last call**, and neither the trampoline nor a frame's entry
may take anything out of the closure.

With a consuming call, the caller gives up its reference when it has no
further use for the closure:

- **Aether** marks the callee of a closure call owned at its last use, as it
  does for an argument. The default lowering is the call followed by the
  release, which is today's code, so the VM and any call that isn't
  converted keep working.
- **Native code** passes the reference on. The callee's entry moves its
  captures out and frees the shell if the closure is unique. Otherwise it
  copies them and releases the closure.
- **The trampoline and the prompt re-entry** (`runtime/c/effects.c`) do the
  same with their frames.

**The entry is a function of its own.** Since December 2026 a continuation is
two functions (`src/lir/cont_split.rs`). The closure points at a small entry,
which unboxes and copies the captures and jumps to the body. The body holds
the code up to the next call that can suspend, then jumps to that call's body,
passing the values its closure would have held. So only the entry reads a
closure, and only the entry has to learn to move its captures out. A body
reached from another body has no closure to consume. Step 1 isn't affected,
and a continuation that becomes a fiber still starts from the same closures.

Koka's calls work this way. Its lambdas begin with `kk_drop_match`, which
moves the captures out of a unique closure, and `kcompose` has a separate
path for a unique continuation.

This also makes some calls tail calls. mstate's clause ends with
`let k = resume(s)` and `k(s)`, and Aether emits the call, then `drop k`.
The release keeps every turn pending, which is the mstate case in KI-030:
its memory grows with the number of turns (34, 65 and 128 MiB at 75,000,
150,000 and 300,000, built with `-O`), and 600,000 turns overflow the native
stack. If `k` is consumed, the call is the last thing the clause does, so it
could become a jump.

**What steps 1 and 2 can gain.** If they removed all of `flux_dup`,
`flux_drop` and `flux_drop_free`, generator would take about 360 ms and
resume_nontail about 300 ms. Those are bounds, not estimates: every closure
still has to be freed. Even at the bound, generator would take 1.7 times
OCaml's time and resume_nontail 1.3 times. Koka moves its references already
and is slower than Flux, so these steps alone won't reach OCaml.

### Step 3: the hybrid, fibers from the resume

This design is new in this note and hasn't been tried. It covers handles of
kind `Captured` (`HandleKind`, `src/aether/tail_resumptive.rs`), whose
`resume` puts the handler back around what it runs. The two `LastAct` kinds
keep today's path.

1. **A `handle` runs its body on the current stack.** Installing a handler
   costs what it costs today. The first perform that captures builds
   closures, as today.
2. **`resume` runs those closures on a separate stack.** The trampoline
   takes one from a cache and runs its frame loop there. Its prompt stays on
   the resumer's stack.
3. **The next perform to that handler switches stacks.** It fills in the
   yield context as now, but switches to the resumer instead of returning.
   The prompt finds one frame in the context: a closure whose entry switches
   back to the suspended stack. The clause runs on the resumer's stack.
4. **Resuming that continuation is a switch**, if the call consumes it and it
   is unique. Otherwise it is converted first.

Two sentinels that compiled code already handles do the rest:

| The continuation is | The suspended perform returns | The frames |
|---|---|---|
| converted to closures | `FLUX_YIELD_SENTINEL` (10) | build their closures |
| dropped without being resumed | `FLUX_YIELD_FINAL` (26) | release what they own (KI-258) |

Two checks keep a switch from happening where it would be wrong.

**At the perform**, which then returns 10 as it does today:
- The target handler is outside the stack's own handler, or is the async
  scheduler.
- A `flux_try` frame lies between the perform and the prompt. The closure
  form loses that frame (KI-264), so a stack that kept it couldn't be
  converted. KI-264 should be fixed first.

**At the resume**, which then converts the stack first:
- The resumer's evidence isn't what the stack was suspended under. Frames on
  the stack hold the old evidence, and only the closures' re-entries rebuild
  it (KI-238).

generator, resume_nontail and mstate would each use one extra stack. A
program that never resumes a captured continuation would use none.

### What fibers cost, topic by topic

#### Stack switching per architecture

A switch saves the callee-saved registers and swaps the stack pointer, about
20 instructions. OCaml's are `caml_perform` and `caml_resume` in
`runtime/arm64.S`. Flux builds for arm64 macOS, x86-64 Linux and x86-64
Windows in CI, so it needs three versions. Compiled Flux code needs no
changes: to it, the switch is a C call that returns later.

A switch also has to save and restore what the runtime keeps per thread but
means per stack: `current_evv`, `in_place_cell` and `flux_try_jmp`.

#### Stack size and the stack cache

OCaml starts a fiber at 64 words, checks for space in function prologues,
and grows by copying the stack and fixing the few pointers into it
(`caml_try_realloc_stack`). C code runs on a separate system stack.

Flux can't copy that. LLVM code passes pointers to its own stack slots
(`args_ptr` in every closure call), C frames are mixed in with Flux frames,
and there is no prologue check. So a Flux stack would be:

- a fixed reservation made with `mmap`, with a guard page, whose pages are
  committed as they are touched;
- as large as the main stack, 64 MB on macOS, or a program that recurses
  today inside a resumed body would overflow;
- at least one 16 KiB page in use on this Mac, where a frame's closure takes
  tens of bytes;
- kept in a small cache per thread, since an `mmap` and `munmap` per resume
  would cost more than the closures do.

That is why a fiber per `handle` is out. rec_evenodd nests 1,000,000
handlers, and one page each would be about 15 GiB. Even with OCaml's small
stacks it takes OCaml 668 ms and 319 MiB, against 31 ms and 86 MiB for Flux.

A program that holds many suspended continuations at once would also use far
more memory than today. The hybrid can limit that by converting the oldest
stack when the cache's limit is reached.

#### Multi-shot resumptions

OCaml's continuations are one-shot. Flux's aren't, and triples,
tree_explore and nqueens_choice depend on it. The hybrid converts a shared
continuation to closures before its first resume. This relies on step 2:
without a consuming call, every `resume` looks shared.

A static rule isn't enough. The multiplicity inference in proposal 0199
would find that resume_nontail's clause resumes once, but generator and
mstate store `resume` in a lambda, which it calls "many, escaping".

#### Perceus reference counts

A suspended stack owns references that the runtime can't see. GHC copies
stacks because its collector can walk them. To copy one, Flux would need to
know which slots hold counted references at every call that can yield, so
stack maps, which the backend doesn't emit. Conversion avoids that, since the
compiled code of each frame handles its own references.

There are two costs:

- **Releasing a continuation runs compiled code.** `flux_drop` of a
  suspended stack has to switch to it and let its frames return 26, in the
  middle of whatever was being released.
- **The debug heap and the leak check** would report a suspended stack's
  values as held by nobody they can name.

#### Caught panics

On macOS and Linux a caught panic unwinds with `_Unwind_ForcedUnwind` and
stops at the first frame whose address is above the `jmp_buf` of its `try`
(`flux_panic_stop`, `runtime/c/flux_rt.c`). That compares two addresses on
one stack. When the panic is on a fiber and the `try` is on the resumer's
stack, the comparison means nothing: the unwind may stop too early, or end
at the fiber's base. Either way the frames between the fiber and the `try`
release nothing, which brings back the leak that KI-126 fixed.

The fix is to unwind one stack at a time: stop at the fiber's base, switch
to the resumer and continue from there.

#### The debugger

`tools/lldb/flux_lldb.py` finds suspended frames by reading the trampoline's
and the re-entry's closures (`FRAME_HOLDERS`). A stack form has no closures
to read, so the script would have to unwind from the saved registers. A
backtrace inside a resumed body would also end at the fiber's base unless
the switch carries unwind information that links to the resumer.

`-g` builds could leave fibers off. The debugger would then keep working,
but the program being debugged would take a different path from the released
one.

#### The async runtime

A suspended async fiber is a continuation in closure form plus a snapshot of
its effect context. When a worker has nothing to run, it may steal the fiber
from another worker's queue (`pop_ready_or_steal`,
`src/runtime/async/native_abi.rs`). So **a native stack must never be part of
something another thread can reach**, for two reasons:

- **Counts.** A value is promoted to atomic counting before it crosses to
  another thread, by walking it from the heap (`flux_rc_promote`,
  `runtime/c/rc.c`). The walk can't see values held on a stack.
- **Thread-locals.** A C frame that suspended on one thread may keep the
  address of that thread's effect context in a register (`ctx_here`).

An async suspend returns 10 through the running stack, which converts that
one. The harder case is a *suspended* stack that the async fiber merely
holds, such as a half-read generator. Promotion would meet it in its walk
and have to convert it there, which means running compiled code inside
`flux_rc_promote`.

Changes under discussion for the async runtime add three requirements:

- **Preemption** at function entry would yield through the same path, so a
  stack would have to be convertible wherever preemption can happen. That
  follows from what preemption needs anyway: a sentinel check after every
  call it can interrupt.
- **Cancelling by resuming** with an error, so that cleanup runs. Today a
  cancelled fiber is released without being resumed
  (`release_cancelled_fiber`). A stack form would need a third way to wake
  up: neither a value, 10 nor 26, but a raise.
- **One scheduler in Rust for both backends** doesn't conflict: yields and
  prompts stay in C.

#### Windows

These points come from general knowledge of the platform and weren't tested.

- The thread's environment block records the stack's bounds. Exception
  handling and stack probes read them, so a switch has to update them.
- With shadow stacks enabled, a hand-written switch fails. The system's own
  fiber functions handle both, at a higher cost per switch.
- `flux_try` uses structured exceptions there, which don't cross stacks.

OCaml's `runtime/amd64nt.asm` doesn't appear to handle the first two. The
practical choice is to leave fibers off on Windows at first. The closure path
stays complete on every platform, so that is only a difference in speed.

### The measurement prototype

Its only purpose is to find the hybrid's best case before paying for the
rest. It wouldn't be merged.

**Scope.** arm64 macOS only. It assumes that every continuation is resumed
at most once and aborts on a second resume, which holds for generator,
resume_nontail and mstate. With that assumption its code doesn't depend on
step 2. It leaves out panics, async, Windows and the debugger.

**Files.**
- `runtime/c/effects.c`: the trampoline takes a stack for a delimiting
  resume, the yield entry switches when its handler is the stack's own, and
  a new closure entry switches back.
- A new assembly file with the switch.
- `runtime/c/Makefile`.

**Cost: about 3 to 5 days** for someone who knows `effects.c`, including the
measurements. This is an estimate from reading the code.

**What to measure.** Compare against the closure path *after steps 1 and 2*,
not against today's:

| Programs | Question |
|---|---|
| generator, resume_nontail, mstate | the gain |
| rec_evenodd, rec_fib, countdown | nothing that doesn't resume a capture gets slower |
| triples, tree_explore, nqueens_choice | with fibers off for them, the test in `resume` costs nothing measurable |

**Go** if, against the improved closure path:
- generator takes at most 0.6 times its time and resume_nontail at most 0.8
  times; and
- no other program in the effects group is more than 2% slower.

**Otherwise stop** and keep the closure path. At step 2's bounds these limits
are about 220 ms and 240 ms, close to OCaml's times. They are strict because
the prototype skips all the checks, and because the full version adds a
second way to suspend that has to be kept correct.
resume_nontail's is looser because its clause and closure calls cost the same
either way.

### What the full version would cost

Also estimates, in days of focused work, after steps 1 and 2 are done:

| Part | Days |
|---|---|
| Switches for arm64 and x86-64, the stack cache, guard pages | 4–5 |
| Conversion: shared, dropped, promoted, cache limit | 5–7 |
| Panics across stacks, and KI-264 | 4–5 |
| The debugger, the debug heap and the leak check | 3–4 |
| Windows, if fibers aren't left off there | 4–6 |
| Tests, fuzzing with effects and async, `cargo xtask verify` | 4–5 |
| **Total** | **20–26, and 4–6 more for Windows** |

Steps 1 and 2 come first: about 2 days for step 1, and 6 to 9 for step 2,
which changes Aether, LIR, the closure helpers and the C runtime.

All of it, step 1 included, is in a soundness area: ownership, the C
runtime's reference counting and continuations. Each step needs its failing
test first and `cargo xtask verify` before merging.

## Drawbacks
[drawbacks]: #drawbacks

- **Two forms of one thing.** Every feature that touches a continuation would
  have to work for both, and a bug may appear only when a conversion happens
  at a particular moment.
- **Assembly per platform**, where the runtime has almost none today.
- **The gain is narrow.** It helps clauses that keep `resume` for later, as
  generators do, or that work after it returns. State, reader and exception
  handlers mostly avoid capture already.
- **Step 2 changes a calling convention** that hand-written C also follows.
  Every C caller in `runtime/c` has to be checked.

## Rationale and alternatives
[rationale-and-alternatives]: #rationale-and-alternatives

- **A fiber for every `handle`, as in OCaml.** Rejected: installs would cost
  a stack each (see rec_evenodd above), and a shared continuation would still
  need a conversion. 0205 and 0206 rejected stack switching as well, because
  it needs runtime-managed stacks, a calling convention that LLVM and the C
  runtime don't have, and copying for multi-shot. The hybrid avoids the last
  two: a switch is an ordinary C call, and conversion replaces copying.
- **Copy the stack, as GHC does.** Rejected: it needs a map of the counted
  references in every frame, and interior pointers rule out moving frames to
  another address.
- **Make `resume` one-shot unless marked otherwise.** Rejected here as a
  language change. 0199 proposes the opposite default, an opt-in `@once`. An
  `@once` operation could use a stack without the uniqueness test, so the two
  would fit together.
- **Only steps 1 and 2.** This is the recommendation unless the prototype
  clears its limits.
- **Do nothing.** Flux is already faster than Koka on these three programs.
  The gap to OCaml stays at 2 to 3 times, and mstate keeps its stack limit.

## Prior art
[prior-art]: #prior-art

The versions read are ocaml `c7b6787eb4` (5.5.2), ghc `853d113a7f` and koka
`a73c1c10`.

- **OCaml 5** (`runtime/fiber.c`, `runtime/arm64.S`).
  - Each handler runs its body on a fiber, with a cache of stacks in five
    size classes.
  - A perform detaches the fiber and runs the clause on the parent's stack.
    The hybrid takes that from here.
  - Resuming takes the stack out of the continuation, so a second resume
    raises.
  - A perform can't cross a callback from C. In Flux every resumed body runs
    under the trampoline, which is C, so it can't have that limit.
- **GHC** (`rts/Continuation.c`). `control0#` copies the stack up to the
  prompt into a heap object, and each resume copies it back, so it is
  multi-shot. It refuses to capture across thunk update frames and STM
  frames, as the hybrid refuses to switch across a `try`.
- **Koka** (`lib/std/core/inline/hnd.c`, `kklib/include/kklib.h`). Flux's
  design comes from here: frames extend a yield, eight at a time, and are
  composed. The difference that matters is the consuming call of step 2.

## Unresolved questions
[unresolved-questions]: #unresolved-questions

- Are the prototype's limits, 0.6 and 0.8, right? They set how much speed is
  worth a second mechanism, which is the maintainer's call.
- Should step 2 cover every closure call, or only calls of `resume` and of
  lambdas that capture it? The first is simpler to specify. The second
  touches less code.
- How many suspended stacks may a thread hold before the oldest is
  converted?
- What else holds a frame between a perform and its prompt? This note found
  the trampoline, the prompt re-entry, the prompt itself, `flux_try` and
  `flux_assert_throws`. The prototype should check at run time.

## Future possibilities
[future-possibilities]: #future-possibilities

- **Consuming calls outside effects.** Any closure called once, such as a
  thunk or a partial application, could give its captures away. A list held
  only by such a closure could then be updated in place.
- **`@once` operations (0199)** could skip the uniqueness test and the
  closure form.
- **A cheaper trampoline.** It and the prompt take 19% of generator's time
  and 21% of resume_nontail's. Steps 1 and 2 don't aim at that, and it would
  be worth a profile of its own afterwards.
