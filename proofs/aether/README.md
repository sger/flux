# Aether's ownership rules in Lean

A small Lean 4 model of Aether plans and of the checks in
`src/aether/verify.rs`, with a proof that a plan the checker accepts never misuses
memory. The build checks the proof and every example. The checker can also be
[compared](../README.md#compare-with-the-compiler) with `verify.rs` on the plans
the compiler makes.

It is not part of the Cargo build or CI, and nothing in Flux depends on it.

## Running it

Install Lean as the [guide](../README.md#run-it) describes, then run
`lake build` in this folder. `lean-toolchain` pins the Lean version. There are
no other dependencies.

## Files

| File | What it holds |
|---|---|
| `Aether/Syntax.lean` | The reduced language |
| `Aether/Run.lean` | A counted heap, and an interpreter that returns a fault when a program misuses memory |
| `Aether/Check.lean` | The checker, with errors named after `AetherErrorKind` |
| `Aether/Examples.lean` | Programs that must run clean and programs that must be rejected |
| `Aether/Count.lean` | Proofs about counts and releasing |
| `Aether/Sound.lean` | The invariant, a lemma for each step, and the theorem |
| `Aether/Read.lean` | Reads the plans that `flux --dump-aether=plans` writes |
| `Compare.lean` | Compares this checker's answers with those of `verify.rs` |

## What is proved

```lean
theorem check_sound (e : Expr) (a : check e = true) : fault? e = none
```

If the checker accepts a plan, then running it, and releasing its result as a
caller would, never:
- reads or releases a freed cell
- reads a shell, or frees a cell that still owns its fields
- reuses a cell for a value of another size

It holds for every plan the model can express, with no limit on size. The proof
uses all four of the rules that `Check.lean` can switch off: without any one of
them it doesn't build.

**It is about this model.** It doesn't say that `verify.rs` or the compiler is
correct. The comparison links the two, and that is a test. Nor does it say
anything about leaks: an accepted plan may leave cells behind.

### How it goes

`Count.lean` is about the heap alone. If every cell's count covers the references
to it, then giving some of those references up can't fault.

`Sound.lean` relates the heap to what the checker knows (`Inv`). Every step that
the checker accepts keeps that relation. Induction over the plan does the rest.

The idea that counts match references is from *Perceus: Garbage Free Reference
Counting with Reuse* (Reinking, Xie, de Moura and Leijen, 2021; the proofs are in
the extended report, MSR-TR-2020-42). The paper proves that the pass that inserts
`dup` and `drop` is right. Here it is the check that is proved, for any plan. The
paper leaves its optimizations out of its proofs, so reuse, the unique path and
views are worked out here.

## How a real plan is written

The model is smaller than Aether, so `src/aether/export.rs` rewrites a plan:

- What follows a match is written once in each arm, because a plan here forks
  and never joins.
- A call takes some values and only reads the others. What the called function
  does is not followed.
- A borrowed parameter is a field of a value the caller holds.
- A lambda's body is a plan of its own, which borrows what the lambda captures.
- A choice the plan doesn't decide, such as a match on a number, is a `branch`,
  and both sides are checked.
- Everything that needs no count is value 0.

## What the model leaves out

- Handlers, guards, and local functions that call each other. The exporter
  skips a function that has one, and says so.
- Whether a called function treats its arguments as its signature says. Each
  function is checked alone.
- How a plan is written, such as `field_mask` and the modes listed on a call.
  `verify.rs` checks those.
- Leaks. A leaked cell is not a fault here, except for a shell left on a unique
  path, which the checker rejects as `verify.rs` does.

It is a model written by hand, so a result here says something about the Rust
code only where the two agree. The comparison tests that on real plans. It
doesn't prove it.
