# Proofs

This folder checks parts of the Flux compiler with [Lean 4](https://lean-lang.org),
a programming language that can also check mathematical proofs. You don't need
Lean to build, test or use Flux.

A test checks the inputs someone thought of. A proof covers every input, but
only for the model it is about. So each project here has a small model of one
part of the compiler, and the model is only useful while it matches the Rust
code.

| Project | What it models | Rust code | Proved so far |
|---|---|---|---|
| [`aether`](aether/README.md) | When memory is copied, released and reused | `src/aether/verify.rs` | A plan that the model's checker accepts never uses freed memory and never frees it twice ([details](aether/README.md#what-is-proved)) |

## Run it

1. Install [elan](https://github.com/leanprover/elan), which manages Lean
   versions the way `rustup` manages Rust's.

   **macOS**, with Homebrew:

   ```sh
   brew install elan-init
   ```

   **Linux**, or macOS without Homebrew:

   ```sh
   curl https://elan.lean-lang.org/elan-init.sh -sSf | sh
   ```

   If you use asdf, install elan this way too. asdf's `lean` plugin installs
   Lean 3, which can't build these projects. elan doesn't need an entry in
   `.tool-versions`: it reads the version from each project's `lean-toolchain`.

   **Windows**, in Command Prompt, or PowerShell 7.4.1 or later:

   ```
   curl -O --location https://elan.lean-lang.org/elan-init.ps1
   powershell -ExecutionPolicy Bypass -f elan-init.ps1
   del elan-init.ps1
   ```

   On Linux and Windows, open a new terminal afterwards so that it finds
   `lake`.

2. Build the project. The first build downloads the Lean version it needs,
   which takes about 3 GB of disk space.

   ```sh
   cd proofs/aether
   lake build
   ```

`Build completed successfully` means that Lean checked every example and every
proof. There is no separate test command: a claim that is false doesn't compile.

For editing, use VS Code with the **Lean 4** extension and open the
`proofs/aether` folder itself. It shows errors, and the state of a proof, as
you type.

## Compare with the compiler

The model is written by hand, so it can drift from the Rust code. To catch that,
the compiler can write out the ownership plan of each function, with the answer
`verify.rs` gave. The `compare` program reads those plans and runs the Lean
checker on them. One command, from the root of the repository, builds both and
does this for every Flux file:

```sh
cargo xtask ownership
```

It compiles each file four ways: on the VM and natively, with and without `-O`,
because the plans differ. Name files or ways to check less while you work:

```sh
cargo xtask ownership --ways llvm_opt tests/parity
```

Run it before you commit a change to `src/aether/`. It isn't part of
`cargo xtask verify` or CI, which work without Lean. The plans and the report go
to `.verify/ownership/`. A file that doesn't compile writes no plans.

To see the plans of one file, run
`cargo run -- <file> --no-cache --dump-aether=plans`.

The report names each function the two disagree on, and the command exits with 1
if there is one. It also counts the functions that have no plan here, and why.
- **Only the model rejects:** `verify.rs` misses a rule, or the model or the
  exporter (`src/aether/export.rs`) is wrong.
- **Only `verify.rs` rejects:** the model misses a rule, or `verify.rs` is too
  strict.

Agreement on every plan is a test, not a proof. It says nothing about a kind of
mistake that no plan contains.

## Read a failure

```
error: Tactic `decide` proved that the proposition
  bad fieldDroppedTwice Err.viewDropped Fault.useAfterFree
is false
```

Lean worked out the answer, and it isn't what the example claims. To see what
does happen, add these lines below the example and build again:

```lean
#eval error? .sound fieldDroppedTwice   -- what the checker says
#eval fault? fieldDroppedTwice          -- what running it does
```

A failure means one of three things: the example is wrong, the model is wrong,
or you have found a real problem. It is a compiler bug only once the Rust code
does the same thing.

## Add a case

Cases go in `aether/Aether/Examples.lean`, in pairs: a program that must be
rejected, and a safe version that must still be accepted. The second one shows
that a rule isn't too strict.

```lean
/-- `b` is dropped on its own, and again with the pair that holds it. -/
def fieldDroppedTwice := open2 (drop 4 (drop 2 (con 5 0 [] (ret 5))))
example : bad fieldDroppedTwice .viewDropped .doubleFree := by decide

/-- The same with a copy first. -/
def fieldCopiedFirst := open2 (dup 4 (drop 4 (drop 2 (con 5 0 [] (ret 5)))))
example : check fieldCopiedFirst ∧ clean fieldCopiedFirst := by decide
```

`open2` builds a pair and matches it, with the pair as variable 2 and its
fields as 3 and 4. `bad` takes the error the checker must give and the fault
that running the program must cause.

## When you change the Rust code

If you change a rule in `src/aether/verify.rs`:

1. Make the same change in `aether/Aether/Check.lean`.
2. Add a rejected and an accepted program for it, and run `lake build`.
3. Add the same two as unit tests in `verify.rs`. See the rejected one fail
   before you change the rule.
4. Compile every Flux file in the repository with the new rule. Unit tests
   don't show a rule that is too strict; real programs do.

   ```sh
   cargo build --features llvm
   cargo xtask sweep --out .verify/my-change --mode cfg --flux target/debug/flux
   ```

   Look for `E999` in `.verify/my-change/results.tsv`. A file that is newly
   there means a compiler bug or a rule that is too strict. A few test programs
   are meant to fail with `E999`.
5. Mend the proof in `aether/Aether/Sound.lean` if it no longer builds. A rule
   that got weaker may make the theorem false: look for a program the checker now
   accepts that faults, and turn it into an example.
6. [Compare](#compare-with-the-compiler) the two checkers on real plans:
   `cargo xtask ownership`.

If you add a kind of expression or a pattern to Aether, `src/aether/export.rs`
has to write it too, or skip it with a reason.

## Rules for proofs

- No `sorry`, which marks a missing proof, and no new `axiom`.
- Don't weaken a theorem to make its proof pass.
- After a main theorem, add `#print axioms <name>`. Its output must not list
  `sorryAx`.
- Say exactly what is proved. "The model's checker is sound" is not "the
  compiler is correct".

## What comes next

1. Extend the model to the functions the comparison skips, those with a handler
   first.
2. Prove that an accepted plan leaves nothing behind. The checker needs a new
   rule for that first: today it accepts a plan that leaks.
3. Model a second part of the compiler: one Core simplification pass, and a
   proof that it keeps a program's meaning.
