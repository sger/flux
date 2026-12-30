# Reviewing changes

This page lists what to check when you review a change to Flux: your own
before you open a pull request, or someone else's. It covers the three
languages where a wrong line can pass every test: the Rust compiler, the C
runtime in `runtime/c/`, and the Lean model in `proofs/`.

You don't need every section. Read [Every change](#every-change), then the
ones for the files that changed:

| Files | Section |
|---|---|
| `src/ast/`, `src/types/`, `src/core/`, `src/aether/`, `src/cfg/`, `src/lir/`, `src/llvm/`, `src/compiler/`, `src/vm/` | [Compiler passes and backends](#compiler-passes-and-backends) and [Rust](#rust) |
| `src/runtime/` and any other Rust | [Rust](#rust) |
| `runtime/c/` | [The C runtime](#the-c-runtime) |
| `src/aether/verify.rs`, `src/aether/export.rs`, `proofs/` | [Lean](#lean) |

The numbers such as KI-394 are bugs Flux has had. Each one is described in
[`known_issues_resolved.md`](../known_issues_resolved.md).

## Every change

- **You can say what it does.** The commits or the PR say what is true now and
  why. If you can't tell what should stay the same, ask.
- **It does one thing.** A rename or a refactoring is in its own commit, apart
  from a change in behavior.
- **A bug fix has a test that fails without it**, and fails for the reason the
  fix is about. The test is in the right folder, with its `mod` line, and its
  name says what it checks and ends in the known issue's number
  ([`tests/README.md`](../../tests/README.md)).
- **The tests are small and steady.** None depends on timing, a fixed port or
  the order of a hash map.
- **Snapshot changes were read**, not only accepted. Each changed line follows
  from the change.
- **Nothing is kept in two places** that have to agree, unless a test compares
  them. If a list already has a copy somewhere, both were updated.
- **Comments and docs are still true**, including the ones the change didn't
  touch.

Leave formatting, lints and the test layout to the tools. CI runs them.

## Compiler passes and backends

The worst bug here prints wrong output with no error. Most of these files are
in a [soundness area](../llm_policy.md#soundness-areas).

- **Both backends agree**, with and without `-O`. A change to what the VM does
  usually needs the same change natively, and the other way round.
- **A cached module behaves like a fresh one.** Nothing about one program,
  such as the number a constructor gets, ends up in an object that another
  program can load (KI-145).
- **Every match handles a new variant.** A `_` arm, an `if let` or a
  `matches!` accepts one silently. Search for the places that list the
  variant's neighbors.
- **Names can't be captured.** Code that moves an expression to another scope
  checks every name in it, not only the one it replaces (KI-281).
- **Core's types stay right** through every Core pass.
- **Ownership balances on every path.** Follow each value through each arm,
  including an arm that never reads it (KI-121), a guard that fails, an early
  return and a panic.
- **Type errors don't depend on `-O`.** An optimization doesn't remove code
  before it has been checked (KI-105).
- **The output doesn't depend on hash-map order.** Sort before anything that
  reaches a dump, a symbol name or generated code.
- **A missing fact is an error**, not a guess or a skipped check. This and the
  rules for which module may use which are in
  [`compiler_architecture.md`](compiler_architecture.md#architectural-rules).
- **A stricter check refuses no valid program.** For a change to a validator,
  the Core lint or `src/aether/verify.rs`, ask what it now refuses that is
  valid, and what it still lets through. The sweeps in `verify` compile every
  Flux file and show the first kind.
- **Work grows in step with the program.** Look for a scan of everything in
  scope inside a loop over definitions (KI-154).

## Rust

- **Each `unsafe` block has a `SAFETY:` comment that a reviewer can check.** It
  names what the operation requires and points at the line or the invariant
  that provides it. "This is fine" and "the pointer is valid" don't. Much of
  the older code has no such comment, so ask only for the blocks a change adds
  or edits.
- **An `unsafe` block holds only the unsafe operation**, and an `unsafe fn`
  says what its caller must guarantee. Where it is cheap, a `debug_assert!`
  checks it.
- **`unsafe` code doesn't trust a generic type or a callback** to give the same
  answer twice.
- **`extern "C"` declarations match the C side**: the number of parameters,
  their order, their widths and the return type. Nothing checks this when
  Flux is built.
- **No panic leaves an `extern "C"` function.** It would abort the program
  with no Flux error.
- **No lock is held while Flux code runs.** A callback can take the same lock,
  or suspend its fiber.
- **Each atomic ordering has a reason.** For `Relaxed`, say why no other data
  depends on it.
- **A user's program can't reach an `unwrap`, an `expect` or an index that
  fails.** A user's mistake gives a diagnostic, and a compiler bug gives an
  internal error.

## The C runtime

No compiler checks these rules, and generated code relies on them.

### Ownership

- **Know which arguments are lent and which are taken.**
  `CorePrimOp::takes_arg` in `src/core/mod.rs` decides it for a primitive
  operation. An argument it doesn't list is lent.
- **Something read out of a lent value gets a `flux_dup`** (or
  `flux_dup_range`) before it is stored or returned, because the caller may
  release the value right after the call.
- **A taken argument is released on every path** that doesn't store it or
  return it: an early return, an index out of bounds, and the path that
  panics, since a caught panic goes on running.
- **Only a value with no other reference is changed in place.**

### The Rust side

A runtime function is also described in Rust. When its behavior or its
signature changes, these have to change with it:

- `CorePrimOp::takes_arg` (`src/core/mod.rs`): what it takes;
- `primop_result_is_fresh` (`src/aether/insert.rs`): whether its result has a
  reference of its own. Aether releases a result listed there, so a missing
  `flux_dup` in C frees a value that is still in use;
- `known_c_decl` (`src/lir/emit_llvm.rs`) and `BUILTIN_MAPPINGS`
  (`src/llvm/codegen/builtins.rs`): its signature;
- `NEVER_RAISES` (`src/llvm/codegen/unwind.rs`): a function that starts to
  panic, to run Flux code, or to call one that does has to leave this list. If
  it stays, a caught panic leaks (KI-394). A unit test in that file compares
  the list with the C code, but it is skipped where there is no clang.

The VM has its own version in `src/vm/` or `src/runtime/`. Compare the
results, the error messages and the edge cases.

### Values

- **`flux_make_int` makes an Int.** `flux_tag_int` cuts one that needs more
  than 63 bits, so it is only for a length, an id or another number known to
  fit (KI-039).
- **A tagged Int is untagged before C uses it.** `flux_array_len` returns a
  tagged one.
- **`FLUX_UNIT` is unit and `FLUX_NONE` is `None`** (KI-307).
- **The object's kind is checked before its fields are read**, with
  `flux_is_ptr` and then `flux_obj_tag`.
  [`backend_representation_contracts.md`](backend_representation_contracts.md)
  has the rules.
- **A function that Flux declares as returning an `Option` returns one**, not
  the bare element.

### Memory

- **A size is checked before it is multiplied or added to** and passed to an
  allocator.
- **A bounds check compares the whole Int.** Cut to 32 bits first, an index of
  2^32 passes as 0.
- **No fixed buffer holds text of any length** (KI-352).
- **Every word of a `_filled` allocation is written** before anything can
  scan, copy or drop the cell. These allocations aren't zeroed.
- **No undefined behavior:** signed overflow, a left shift of a negative
  number, `INT64_MIN / -1`, and reading an `int64_t` or a `double` through a
  pointer that may not be aligned. Use `memcpy` for that.

### Threads

- **A value is promoted with `flux_rc_promote` before another thread can see
  it.**
- **A shared count is only touched through `flux_dup` and `flux_drop`.** The
  comment at the top of `rc.c` explains the two modes of the count.
- **A condition variable's wait is in a loop** that checks its condition
  again.

## Lean

[`proofs/README.md`](../../proofs/README.md) explains the model and the rules
for proofs.

- **No `sorry`, no new `axiom` and no `native_decide`.** The `#guard_msgs` check
  on `#print axioms check_sound` is still there, and its expected text hasn't
  gained an axiom. It covers that theorem only.
- **The theorem says as much as before.** Compare more than its statement:
  `check`, `fault?`, `Rules` and the interpreter in `Run.lean` give it its
  meaning. If `check` rejects more or `fault?` reports less, the theorem reads
  the same and says less.
- **The model matches `verify.rs`.** A rule changed on one side is changed on
  the other, with the same error name.
- **Each rule has two examples**, one rejected and one accepted. The accepted
  one shows that the rule isn't too strict.
- **`export.rs` doesn't skip a new kind of plan without a reason.** A skipped
  plan is never compared.
- **The docs claim what is proved and no more.** "The model's checker is sound"
  isn't "the compiler is correct".
- **A long proof says what its steps are for.**

## Which checks to run

A review ends by asking for the checks the change needs. These are the ones
that are easy to miss:

| Change | Command |
|---|---|
| Any | `cargo xtask affected <git ref>` |
| `runtime/c/` | `cargo test-all -E 'binary(=native_llvm) \| binary(=debug)'` and `cargo xtask sanitize`. The debug-heap tests are in `debug`. |
| Tasks, channels, atomics | `cargo xtask sanitize --thread` |
| `src/aether/` or `proofs/` | `cargo xtask ownership`, and `lake build` in `proofs/aether`. Neither CI nor `verify` runs them. |
| Speed of the compiler | `cargo xtask scale` |
| A soundness area | `cargo xtask verify <tag> --base <main's tag> --cmp`, after a run on `main` ([`verification.md`](verification.md)) |

Never run two of the heavy ones at once.

## Using an LLM to review

The [LLM usage policy](../llm_policy.md) lets anyone review their own work with
an LLM. Its answer is advice: it doesn't replace reading the whole diff
yourself, and it is never enough to merge or reject a change.

- **Prefer a tool that gives the same answer each time**: rustfmt, clippy,
  `cargo xtask tidy`, the sanitizers. If reviews keep finding one kind of
  mistake, write a lint, a `tidy` check or a test for it, and take it off this
  page.
- **Start a new session**, or use another model. The one that wrote the change
  tends to approve it.
- **Ask for the input that breaks it.** A finding without a program, a call
  path or a state that triggers it is a question, not a bug. Reproduce a bug
  before you report it.
- **Ask it to leave out trivia.** A finding you wouldn't act on hides one you
  would.

## Reviewing code an LLM wrote

- Read the soundness areas most slowly. Wrong code there doesn't look wrong,
  and code from an LLM looks tidy whether or not it is right.
- Read `SAFETY` comments, diagnostics and user-facing docs word by word, and
  check each claim against the code.
- Check that a new test can fail. One that repeats the implementation can't.
- Look for a helper that already exists, and for layers nobody asked for.
- Read the PR's "LLM use" section, and don't go looking for LLM use beyond it.

---

This page draws on the Rust project's
[Reviewing with LLMs](https://rustc-dev-guide.rust-lang.org/llm-guidance/reviewing.html),
[coding conventions](https://rustc-dev-guide.rust-lang.org/conventions.html),
[compiler review policy](https://forge.rust-lang.org/compiler/reviews.html) and
[safety comment policy](https://std-dev-guide.rust-lang.org/policy/safety-comments.html).
