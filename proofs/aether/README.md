# Aether's ownership rules in Lean

A small Lean 4 model of Aether plans and of the checks in
`src/aether/verify.rs`. The goal is to prove that a plan the checker accepts
never uses a freed cell and never frees one twice.

**Status: the theorem is not proved yet.** The model, the checker and the
examples are here, and the build checks every example.

It is not part of the Cargo build or CI, and nothing in Flux depends on it.

## Running it

Install [elan](https://github.com/leanprover/elan), then:

```sh
cd proofs/aether
lake build
```

`lean-toolchain` pins the Lean version. There are no other dependencies.

## Files

| File | What it holds |
|---|---|
| `Aether/Syntax.lean` | The reduced language |
| `Aether/Run.lean` | A counted heap, and an interpreter that returns a fault when a program misuses memory |
| `Aether/Check.lean` | The checker, with errors named after `AetherErrorKind` |
| `Aether/Examples.lean` | Programs that must run clean and programs that must be rejected |

## What the model leaves out

- Calls, borrowed parameters, closures, effects and handlers.
- Guards, nested patterns, and code that follows a match.
- `field_mask`, and unboxed values.
- Leaks. A leaked cell is not a fault here, except for a shell left on a unique
  path, which the checker rejects as `verify.rs` does.

It is a model written by hand, so a result here says nothing about the Rust code
unless the two agree. Nothing checks that yet.
