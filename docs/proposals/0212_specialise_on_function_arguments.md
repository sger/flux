- Feature Name: Specialise a recursive function on a function or dictionary it passes on unchanged
- Start Date: 2026-12-12
- Status: Accepted 2026-12-12. S1 and S2 built 2026-12-12, for native code,
  the VM and `--dump-core` (see [The VM](#the-vm)). Since 2027-01-01 the copies
  for a dictionary (S2) are made by a pass of their own (see
  [S2 since 2027-01-01](#s2-since-2027-01-01))
- Proposal PR:
- Flux Issue: Benchmark Roadmap, Phase 3

## Summary
[summary]: #summary

A recursive function that takes a function, or a class dictionary, and
passes it to itself unchanged calls it through a closure on every step.
Koka compiles a copy of such a function for the argument a call site gives
it, and the closure call disappears. This proposal does the same in a Core
pass that runs with `-O`:

- **S1:** copies for a lambda or a top-level function argument.
- **S2:** copies for a known dictionary, so that a method call becomes a
  direct call to the instance's method.

Each copy is a new top-level function. The lambda's free variables become
extra parameters, so Aether's borrow inference covers the copy, as it covers
any top-level function.

## Motivation
[motivation]: #motivation

Three of Phase 3's four benchmarks pass a closure or a dictionary down a
recursion. Natively with `-O`, after KI-262's fix (`d181df39`), on an Apple
M5 Pro, 2026-12-12, the best of three runs:

| Program | Flux | Copy written by hand | Koka 3.2.9 | OCaml 5.5.2 | Rust |
|---|---|---|---|---|---|
| `lookup` (200) | 0.36 s, 11.56 G | 0.19 s, 2.56 G | 196 ms | 377 ms | 163 ms |
| `pyth` (4,000) | 0.52 s, 18.05 G | 0.05 s, 1.60 G | 335 ms | 276 ms | 50 ms |
| `rbtree_poly` (1,000,000) | 0.39 s, 11.07 G | 0.27 s, 8.03 G | 135 ms | 164 ms | 662 ms |

The G figures are instructions retired. The other languages' times are from
the first runs of 2026-12-11, not baselines.

The copies are in `.verify/spec/`, which git ignores:

- `lookup_top.flx` and `pyth_top.flx` are written as this proposal would
  produce them: a top-level function with the lambda's body in place of the
  call, and its free variables as parameters.
- `rbtree_mono.flx` uses `Int` keys and compares them with `<`. That is a
  little better than S2 would do, because S2 would still call `Int`'s `lt`
  in `Flow.Ord`, in another module.

### Why the copy is top-level

`lookup_local.flx` puts the copy at the call site as a local recursive
function, which is the shape Koka's specialiser first produces. It takes
0.27 s and 8.16 G, three times the top-level copy's instructions. The local
function takes the list as owned, so each element costs a count update and
a free. A top-level function borrows it, because borrow inference covers
top-level functions only. Koka lifts its local copies to the top level
after specialising, for the same reason.

### What Koka, GHC and OCaml do

- **Koka** (`src/Core/Specialize.hs`) copies a self-recursive function when
  every recursive call passes a function-typed parameter on unchanged, and a
  call site gives that parameter a lambda or a known function. Its generated
  C for our `lookup` has `kk_lookup__lift_run_10132(i, xs)`, with the
  lambda's body inline and `i` as a parameter. For `rbtree_poly` it copies
  `ins` for `Int`'s `<`, which is an implicit parameter there.
- **GHC** specialises functions on dictionaries (`GHC.Core.Opt.Specialise`),
  and `SpecConstr` does the same for a dictionary passed to a recursive
  function (Note [Specialising on dictionaries]). Note [Specialising for
  lambda parameters] suggests doing it for lambdas, but GHC doesn't. GHC
  makes at most 3 copies of a function by default (`specConstrCount`).
- **OCaml** doesn't copy. It calls a closure with one argument by jumping to
  its code, which KI-262's fix now does in Flux too.

### Why Core can see this

Proposal 0187 found that a Core pass can't copy a function per *type*,
because Core no longer has a call's types. A lambda or a dictionary is an
*argument*, and Core has those. So this pass doesn't need types at all.

## Guide-level explanation
[guide-level-explanation]: #guide-level-explanation

Nothing changes in the language. A program like this one:

```flux
fn lookup(xs, pred) {
    match xs {
        [x | xx] -> if pred(x) { Some(x) } else { lookup(xx, pred) },
        _ -> None,
    }
}

fn run(i, xs) { lookup(xs, \(x) -> x + i == 0) }
```

compiles with `-O` as if it had been written:

```flux
fn lookup$s1(xs, i) {
    match xs {
        [x | xx] -> if x + i == 0 { Some(x) } else { lookup$s1(xx, i) },
        _ -> None,
    }
}

fn run(i, xs) { lookup$s1(xs, i) }
```

`lookup` itself is unchanged, and other calls still use it.

## Reference-level explanation
[reference-level-explanation]: #reference-level-explanation

### Which functions can be copied

A top-level definition `f` of this module, whose expression is a lambda,
where parameter `p`:

1. is passed on unchanged, in the same position, by every call `f` makes to
   itself, and every such call has all its arguments;
2. is used in `f`'s body only as a callee, as the dictionary of a method
   selection (S2), or as that argument to itself.

A parameter used any other way, such as stored in a constructor, makes `f`
not a candidate for `p`. `p` may also be passed to another candidate `g`, in
a position of `g` that holds the same kind of argument (a function called
with the same number of arguments, or a dictionary). A non-recursive `f`
qualifies only that way, so that a copy of `insert` can call a copy of `ins`
(Koka's "multi-step" case). Since `g` may itself qualify through another
function, the pass adds parameters until none is added.

### Which arguments are copied for

- **S1:** a lambda, or a variable naming a top-level function.
- **S2:** a variable naming a dictionary definition (`is_dict_def`), or such
  a definition applied to other known dictionaries, as `make_tree` passes
  `__dict_Ord_Int(__dict_Eq_Int)`. A call names its dictionary, which is
  defined after lowering, so the pass finds the definition by name.

Before ANF, the arguments in the benchmarks are written in the call, so the
pass doesn't look through a `let`.

### The copy

For call `f(a1, ..., ak)` where `ai` is the argument for `p`:

1. Fresh binders throughout a copy of `f`'s lambda.
2. `p` replaced by `ai` in the copy's body. Each use is a callee or a method
   selection:
   - S1: `p(x)` becomes the lambda's body, with `x` for its parameter, in
     the simplification round that follows.
   - S2: the pass itself replaces `__dict_Ord_Int(__dict_Eq_Int).2` with
     field 2 of the definition, its context parameter replaced by
     `__dict_Eq_Int`: `λx y. __tc_Ord_Int_lt(__dict_Eq_Int, x, y)`. Core
     passes work on one definition at a time and wouldn't look into
     another. A superclass selection, `d.0.0`, is replaced from the inside
     out. The simplification round then reduces the call of the lambda.
3. `p` dropped from the parameters, and the lambda's free variables, in a
   fixed order, added at the end.
4. Every recursive call rewritten to call the copy, without `p`, and with
   the free variables passed on unchanged.
5. The call site becomes `f$sN(a1, ..., the free variables)`, without `ai`.

An argument is a value, and building a dictionary is pure, so dropping it
from the call changes nothing but the cost. The copy isn't made if a
selection doesn't reduce, or if the copy would build more dictionaries than
the function did, other than one it passes to a candidate for that
position. That refuses `Less<List<List<Int>>>`, whose method builds
`Less<List<Int>>` at each call, where the call it replaces built the whole
dictionary once.

The lambda's body runs at the same points as it did through the closure, so
effects, handlers and resumed continuations see no difference. The evidence
pass and ANF run after this pass, on the copies as on anything else.

### Where it runs

In `run_semantic_core_passes_with_optional_interner` (`src/core/passes/mod.rs`),
after the simplification rounds and only with `-O`. It is followed by one
more simplification round, which reduces the uses of the replaced parameter.
It doesn't run in a `-g` build (`keep::is_keeping`), whose Core keeps the
program's own binders.

The pass works on the whole module, since it adds definitions and rewrites
calls in other definitions. Each copy is one rewrite for
`cargo xtask bisect-opt` (`opt_bisect::allow`).

### Limits

- At most 3 copies of one function per module, as GHC's default.
- No copy of a function whose body is over a size limit (`expr_size`), to be
  set from the standard library's largest candidates.
- Two calls with the same closed argument, such as one dictionary or one
  top-level function, share a copy.
- A copy is never copied again.

### S2 since 2027-01-01
[s2-since-2027-01-01]: #s2-since-2027-01-01

A helper without a signature now takes dictionaries too
([0187](0187_specialisation.md) stage 2), so most functions with one aren't
recursive, and the copies are needed without `-O` as well. They are made by
`src/core/passes/spec_dicts.rs`, which runs before the first simplification round:

- It copies any function whose call gives it known dictionaries, recursive or
  not, top-level or nested.
- Without `-O` only the dictionaries of built-in types count as known.
- Its copies are named `<name>$d<n>`. Three per function is still the limit, and
  a function over the size limit gets one.

`src/core/passes/spec_args.rs` makes the copies for S1, as described here. What
this document says of S2 elsewhere is how it was first built.

### Names

A copy is named `<name>$s<n>`, with `n` counting the copies of that
function. The pass runs from `run_core_passes_making_copies`, which takes
the interner mutably; `lower_core_from_program_capturing` and its callers
take the compiler mutably to lend it.

Natively a copy, and any function a backend splits from it
(`<name>$s1$cont$2`), has internal linkage, as KI-256's workers do. Only
its own module calls it, and two files with the same stem, such as a
program's `List.flx` and `Flow/List.flx`, would give their copies the same
symbol.

### The VM

The VM's `phase_ir_lowering` lowers to Core, runs the passes with the
interner lent mutably, as the native path does, and then lowers to the CFG
(`lower_program_to_core_typed` and `lower_core_to_ir` in `src/cfg/mod.rs`).
It makes no copies under `-g`, since the VM sets no `keep`.

The VM's codegen compiles the statements the program wrote, and a copy has
none. `src/compiler/spec_copies.rs` finds each copy among the IR functions,
places it in the scope of the function it was copied from (the top level, or
a module under the module's name, `Flow.List.span$s1`), and compiles it
before any statement of that scope, so before its callers. A copy is
compiled by the CFG compiler only, as it has no source for the AST compiler
to fall back on.

The CFG compiler can't compile every copy: one that keeps a handler is
refused (KI-279). Such a copy isn't compiled, the copies of its scope are
compiled again without it, and a caller that names it can't resolve it, so
the caller falls back to the AST compiler and calls the function it was
copied from. That caller runs as it did before 0212.

### Tests

Unit tests in `src/core/passes/spec_args_tests.rs` for each rule above, and
parity fixtures on `vm, llvm, vm_opt, llvm_opt, llvm_verify, llvm_heap` for:

- a copied function that performs an effect between calls of its lambda,
  under a handler that resumes once and one that resumes twice, and a lambda
  that handles an effect of its own. A lambda can't perform an effect
  handled outside it (E400), so that case doesn't arise;
- a lambda that captures a value that changes from one call to the next;
- a parameter changed by one recursive call (no copy);
- a parameter used as a value (no copy);
- two lambdas for one function in one module, and four (the limit);
- S2 (`class_copied_for_a_known_dictionary.flx`): two dictionaries of one
  class, a wrapper, a dictionary built from another (a user class:
  `Ord<List<Int>>` stops the compiler, KI-162), a superclass method, a
  default method, and a recursive function that passes its dictionary to a
  wrapper;
- a panic inside the lambda. Natively with `-O` it reported the line of the
  call of the parameter before S1, and reports the `panic` itself after,
  as an unoptimised build does. On the VM, `vm_opt` now reports the `panic`
  too, and `vm` doesn't (KI-288), so the fixture skips `vm`;
- on the VM (`closure_copied_inside_a_module.flx`, with
  `ModuleCopies/Counting.flx`): copies inside a module and a wrapper there,
  and a copy whose lambda reads another module, which the VM doesn't compile.

Unit tests in `src/compiler/spec_copies_tests.rs` check that the VM compiles
the copies, inside a module too, and that their callers build no closure and
select no method.

`llvm_heap` doesn't optimise, so the fixtures were also leak-checked with
`--native --optimize --leak-check` by hand.

Then `cargo xtask fuzz --with classes,values,effects`, and `cargo xtask
verify`. It is a soundness area.

## Results
[results]: #results

Natively with `-O`, on an Apple M5 Pro, 2026-12-12, the best of three runs,
each stage against the build before it:

| Program | Before | S1 | S2 | Instructions |
|---|---|---|---|---|
| `lookup` | 0.35 s | 0.18 s | | 0.217× (S1) |
| `pyth` | 0.52 s | 0.04 s | | 0.073× (S1) |
| `rec_motzkin` | 0.62 s | 0.57 s | | 0.915× (S1) |
| `rbtree_poly` | 0.38 s | 0.37 s | 0.31 s | 0.993× (S1), 0.809× (S2) |

Every benchmark's output is unchanged, and none runs more than 0.12% more
instructions at either stage. In `rbtree_poly`, `make_tree` now calls
`insert$s1(t, i, …)` and builds no dictionary, and `ins$s1` compares with
`__tc_Ord_Int_lt(__dict_Eq_Int, key, kx)`, a call into `Flow.Ord`.

On the VM with `-O`, at the benchmarks' smoke sizes, the best of three
runs, each run of the build before alternating with one of the build after:

| Program | Before | After | Instructions |
|---|---|---|---|
| `lookup` | 1.49 s | 1.24 s | 0.803× |
| `rbtree_poly` | 2.17 s | 1.95 s | 0.878× |
| `pyth` | 0.96 s | 0.97 s | 1.003× |

Every benchmark's output is unchanged. The others run up to 0.8% more
instructions, and `rec_evenodd` 1.3%, all of it in compiling the program,
which a run of the VM does each time: with an input of 1, `pyth` runs 0.5% to
1% more instructions. `pyth` didn't gain because the AST pass T1
(`src/ast/type_informed_fold.rs`) inlines `pyth` into `main`, and the VM
compiled `main` with the AST compiler (KI-279), which calls `fold_int` with
its closures. The copies that `pyth` itself calls were never reached. Since
KI-279's fix `main` calls them, and `pyth` runs 30% fewer instructions than
just before it.

## Drawbacks
[drawbacks]: #drawbacks

- Code size: up to 3 more copies of each candidate.
- A stack trace, or a profile, shows `lookup$s1` where the program says
  `lookup`.
- Calls across modules, such as to `List.map`, aren't covered. Their bodies
  aren't available when a module is compiled.

## Rationale and alternatives
[rationale-and-alternatives]: #rationale-and-alternatives

- **Cheaper closure calls only.** KI-262's fix did that, and `lookup` still
  takes twice the time of its copy.
- **The copy as a local function.** Measured above: three times the
  instructions, until borrow inference covers local functions.
- **Inlining the whole recursion.** Not possible for a recursive function.

## Prior art
[prior-art]: #prior-art

Koka's `Core/Specialize.hs` and `Core/FunLift.hs`; GHC's
`GHC.Core.Opt.Specialise` and `GHC.Core.Opt.SpecConstr`, as read on
2026-12-12, at Koka `a73c1c10` and GHC `853d113a7f`.

## Unresolved questions
[unresolved-questions]: #unresolved-questions

- **The size limits.** S1 starts with 400 nodes for a function and 200 for
  a lambda (`expr_size`), not yet measured against `lib/Flow`.
- **`main` on the VM.** A function that T1 inlines into `main` gets no
  copies on the VM, as `pyth` shows.
- **Whether a copy should be made for an argument bound by a `let` that is
  used more than once**, which would mean the lambda is still built for the
  other uses.

## Future possibilities
[future-possibilities]: #future-possibilities

- Copies across modules, once a module's interface carries the bodies of its
  candidates.
- Borrow inference for local functions, which would make the local form as
  fast and remove the need for new names.
