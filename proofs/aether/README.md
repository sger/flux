# Aether's ownership rules in Lean

A small Lean 4 model of Aether plans and of the checks in
`src/aether/verify.rs`. The goal is to prove that a plan the checker accepts
never uses a freed cell and never frees one twice.

**Status: the theorem is not proved yet.** The model, the checker and the
examples are here, and the build checks every example. The checker can also be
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
| `Aether/Read.lean` | Reads the plans that `flux --dump-aether=plans` writes |
| `Compare.lean` | Compares this checker's answers with those of `verify.rs` |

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
