# Known issues

Confirmed bugs, accepted limitations, and open design questions that outlive the
proposal or PR that raised them.

**Why this file exists.** Proposals go to `docs/proposals/implemented/` once they
ship, taking their unanswered "Unresolved questions" with them — 27 implemented
proposals currently carry 114 such questions, and nobody re-reads an implemented
proposal. Anything still live belongs here instead, where it is one file to scan.

## What goes here

- **Bugs** — reproducible defects not yet fixed. A reproduction is mandatory.
- **Limitations** — behaviour that is working as designed but will surprise
  someone, including backend divergences.
- **Questions** — design decisions deliberately deferred, where deferring has an
  ongoing cost (a compatibility commitment, a workaround people keep writing).

Not here: anything with an obvious fix (just fix it), speculative future work
(that is `docs/roadmaps/`), or a question with no consequence if it goes
unanswered for another year.

## Conventions

Each entry has a number, `KI-nnn`, that code comments and commit messages use.
Numbers are never reused. A resolved entry isn't deleted: it moves to the top of
[`known_issues_resolved.md`](known_issues_resolved.md), so its number still leads
to an explanation. A comment in the code gives only the number, not a link,
because a link would break when the entry moves.

### Writing an entry

Copy this to the top of "Open", with the next free number:

````markdown
### KI-nnn — What goes wrong, in one line and without a final full stop

**Severity:** High (a silent wrong answer) · **Area:** native input (`flux_read_line`, `runtime/c/flux_rt.c`) · **Verified:** 2026-01-31 (1a2b3c4d, `vm` and `llvm`) · **From:** fixing KI-nnn

```flux
fn main() with IO { print(1) }
```

What the program prints on each backend, what it should print, and the cause.

**Workaround:** if there is one.
````

`cargo xtask tidy` checks every open entry, and CI and the commit hook run it:

- **The fields** are one paragraph, in this order. `From` may be left out.
- **Severity** is High, Medium or Low, and High says why in brackets.
- **Area** names the code: a file, and the function in it when it's known. Each
  name in backticks must still be in one of the files, so a rename in the code
  fails `tidy` until the entry is updated. If nobody has found the cause, write
  `the cause isn't traced`, and for a missing feature `not built yet`. Don't
  guess: a wrong name sends the reader to the wrong code.
- **Verified** starts with the date the program was last run.
- Name functions, not line numbers. A line number soon shows other code.

When an issue is closed, its title ends with the outcome and the date:
`— FIXED 2026-01-31`, `— DECIDED …`, `— NOT REPRODUCIBLE …` or
`— DUPLICATE OF KI-nnn …`.

The **Fixed** paragraph also says, in a sentence, why no test had caught the
problem: "every arity test called a function with written types". That shows where
the tests or the fuzzer need more.

### Finding the cause

When the cause isn't plain from the first small program, compare several
explanations before changing the compiler. The first one that sounds right is
often only where the bug shows.

1. **Shrink the program** until removing anything else makes the problem go away.
2. **Write down at least three explanations** in `.verify/kinnn/causes.md`. Each
   names a phase and says what a dump or a small program will show if it is right,
   and what it will show if it is wrong.
3. **Test each one** and write the result beside it: confirmed, ruled out or
   partly right, with the command that showed it. Use the dumps, `--verify-each`
   and one-line changes to the program before adding prints to the compiler.
4. **Fix only a confirmed cause.** If none is confirmed, write new explanations
   from what the tests showed. If the fix doesn't work, the cause was wrong: take
   the fix out and come back to this step.
5. **Run the small program and the tests again** after the fix, and remove any
   prints.

The confirmed cause goes in the entry, with any ruled-out one the next reader would
also suspect. The notes stay in `.verify/`, which git ignores.

### Marking the code

Code that a known issue shaped carries the tag `@KI-nnn` in a comment, so
`git grep -n "@KI-187"` lists every place the issue touches:

```rust
// @KI-187: a user module gets the prelude imports the entry file gets.
// @KI-243, @KI-244: one comment can name several issues.
```

`tidy` accepts only this form: the tag, a colon and the reason.

- **A fix** marks the code it changes or adds, at each site. A fix spread over
  several files gets a tag in each.
- **A workaround or an avoidance** for an open issue marks the code that steers
  around it: a guard, a skip, a generator choice in `xtask/src/fuzz/`. When the
  issue is fixed, the workaround and its tag go together.
- A fix's tag stays after the issue is resolved, as long as the code it marks
  is there, because it explains why that code has its shape.
- The comment gives the reason in a line. The full story stays in the entry.
- The number must have an entry. File the entry first, then tag the code.
- Tests aren't tagged. Their names end in `_kinnn`, and parity fixtures carry
  the number in their header ([tests/README.md](../tests/README.md)).
- The older form, a bare `(KI-034)` in prose, still points at its entry.
  Change it to `@KI-034` when you work on that code.
- A Fixed paragraph names the files it changed. Their tags lead to the exact
  lines.

Every entry states **how it was verified and when** — an unverified issue report
ages into misinformation. Re-verify before acting on one.

Severity is about consequence, not effort:

| | |
|---|---|
| **High** | Silent wrong answers, or a workaround is required to proceed |
| **Medium** | Loud failure, or a limitation with a documented workaround |
| **Low** | Papercut, or a question with no present cost |

## GitHub issues

Each open entry has a copy on GitHub, labelled `known-issue`, where the list can
be filtered, planned and commented on. `cargo xtask issues sync` makes the copies,
and a workflow runs it when this file changes on `main`.

- **This file is the source.** To file, change or close a known issue, edit the
  file. The sync overwrites a copy's title, text and severity labels, and closes
  it when its entry moves to the resolved file.
- **Comments, milestones and other labels stay.** The sync doesn't touch them, or
  any issue without the `known-issue` label.
- **A milestone means "planned for this release".** It is set by hand on GitHub.
- **Commits, code and tests use the KI number,** never GitHub's. A pull request
  can link the issue, but shouldn't say "Fixes #123", because moving the entry
  is what closes it.
- `silent-wrong-answer` marks a High entry whose severity line says "silent".
- Security problems are reported privately, through the repository's Security tab.

## Triage

A report from someone else arrives with the label `needs triage`. An entry in this
file never needs it, since it is already reproduced and has a severity.

Run the report's program on the VM and natively, then remove the label:

| Result | What to do |
|---|---|
| A bug, fixed right away | Fix it with a test, then close the report |
| A bug, for later | Add an entry here, then close the report with a link to the entry's issue |
| Already an entry here | Label it `duplicate`, link the entry's issue and close it |
| Not a bug | Explain why, label it `invalid` or `question` and close it |
| Can't be reproduced | Ask for what is missing and label it `needs info`; close it after about a month without an answer |

Look at the list when a report arrives, and before each release.

---

## Open

### KI-414 — With `-O`, a wrong argument's error says "to this function" instead of naming it

**Severity:** Low (wording) · **Area:** call-argument errors (`report_call_arg_mismatch`, `src/ast/type_infer/expression/calls.rs`; `build_call_arg_context_diagnostic`, `src/ast/type_infer/unification.rs`) · **Verified:** 2027-01-01 (86057b7a, `vm` and `vm_opt`) · **From:** fixing KI-321

```flux
fn twice(x: Int) -> Int { x + x }
fn main() with IO { print(twice("a")) }
```

Without `-O`, E300 says "the 1st argument to `twice`" and points at its definition.
With `-O` it says "the 1st argument to this function" and doesn't. It happens
when the wrong call is itself an argument: as the body of a function, the same
call is reported with the name in both. The cause isn't known yet.

### KI-413 — `.name` on a value that isn't a record compiles

**Severity:** High (natively a crash, with no compile error) · **Area:** `infer_member_access_expression` (`src/ast/type_infer/expression/access.rs`) · **Verified:** 2027-01-01 (86057b7a, `vm` and `llvm`) · **From:** fixing [KI-322](known_issues_resolved.md#ki-322)

```flux
fn name_of(n: Int) -> String { n.name }    // VM: E1009. Native: SIGSEGV
fn main() with IO { print(name_of(1)) }
```

On an array, native stops with "unwrap called on None" instead. When the
object's type is known and has no such field, inference gives the access an
unknown type and reports nothing.

It can't simply be reported there, because `a.b` is also how a module's member
is written. An access that names a missing or private member gets its own error
later (E011, E012 and E013), and would get two. A map's `m.key` is correct too.

**Workaround:** none needed in a correct program.

### KI-412 — Indexing an empty list stops the program instead of giving `None`

**Severity:** Medium (loud, but a correct program stops) · **Area:** run-time indexing (`execute_index_expression`, `src/vm/index_ops.rs`; `flux_rt_index`, `runtime/c/flux_rt.c`) · **Verified:** 2027-01-01 (d4d212ac, `vm` and `llvm`) · **From:** fixing KI-321

```flux
fn main() with IO {
    let xs: List<Int> = []
    print(xs[0])
}
```

Both backends stop with `error[E1009]: index operator not supported: List`.
Past the end of any other list, an index gives `None`, and it should here too.

Each backend looks at the value to see what kind of collection it is. The empty
list is a value of its own, not a cell with a head and a tail, and neither
function has a case for it.

**Workaround:** match on the list (`[h | t]`), or use `List.first`.

### KI-411 — An unused division by zero is reported only with `-g`

**Severity:** Medium (the error is lost, but no result is wrong) · **Area:** which operations a Core pass may drop (`primop_effect_class` and `can_discard`, `src/core/passes/helpers.rs`) · **Verified:** 2027-01-01 (42aa72a8, `vm`, `vm_opt`, `llvm` and `llvm_opt`, and both backends with `-g`) · **From:** reviewing Phase 4 of proposal 0213

```flux
fn ten_over(n: Int) -> Int {
    let unused = 10 / n
    n
}

fn main() with IO {
    print(ten_over(0))
}
```

With `-g` this stops with E1008, division by zero. Without it, with or without
`-O`, it prints `0`. Both backends agree, and `%` and `let _ =` behave the same.
So a program that runs can fail when it is built for a debugger, and an
`assert_throws` that expects the error fails in a normal build.

`primop_effect_class` puts division among the operations that can fail but do
nothing else (`CanFail`), and the passes drop one of those when nothing uses its
result. `-g` keeps every `let` the program wrote. An unused call to a function
that divides is dropped for the same reason. Before proposal 0213's Phase 4, the
VM lost that error only with `-O`, which puts the function's body in place of the
call.

GHC drops such a division too, but there the raw operation is undefined at zero
and Haskell never computes an unused value. In Koka division always succeeds:
`x / 0` is `0`. OCaml runs code in order, as Flux does, and never drops a division
that can fail.

**To decide:** whether to follow OCaml and keep every operation that can fail. The
error would then not depend on the build. It would also keep an unused conversion
or lookup, so measure the cost on `cargo xtask bench all` first.

**Workaround:** use the result, or check for zero and call `panic`, which is always
kept.

Examples: `.verify/ki411/`.

### KI-408 — `run_async`, `try_catch`, `both` and `race` hide the effects of the function they run

**Severity:** High (an undeclared effect is accepted silently) · **Area:** the signatures in `lib/Flow/Async.flx` and `lib/Flow/Assert.flx` · **Verified:** 2026-12-31 (e50f4067 with KI-272's fix), on the VM · **From:** fixing [KI-272](known_issues_resolved.md#ki-272)

```flux
import Flow.Async exposing (..)

fn noisy() -> Int with Async, Console { print("printed"); 1 }

fn quiet() -> Int { run_async(noisy) }

fn main() with IO { print(quiet()) }
```

`quiet` should be refused with E400, as it prints. It compiles. Each of these
functions takes a callback `with ... | e` and leaves `e` out of its own row:
`run_async`, `run_async_with`, `run_async_with_workers`, `both` and `race` in
`Flow.Async`, and `try_catch` in `Flow.Assert`.

KI-272's check doesn't see it, because the signature of an `intrinsic fn` is
trusted. `try_catch` is one, and the others end up in one that leaves `e` out
too, so both signatures need the row. `both` and `race` take two rows, `e1`
and `e2`, and a row can have only one variable, so theirs need one `e` for the
two callbacks. Programs that call these from a function that declares too
little will then be refused.

Examples: `.verify/ki408/`.

### KI-404 — An `elif` or `elsif` is reported twice

**Severity:** Low (the message and its suggestion are right) · **Area:** the parser (`parse_if_expression`, `src/syntax/parser/expression.rs`, and `parse_expression_statement`, `src/syntax/parser/statement.rs`) · **Verified:** 2026-12-31 (35e4764d, `vm`) · **From:** adding `flux fix`

```flux
fn f(n: Int) -> Int {
    if n > 1 { 1 } elif n > 0 { 2 } else { 3 }
}

fn main() with IO { print(f(1)) }
```

It prints E030, "Unknown keyword `elif`", twice for the same place, and "Found 2 errors". One is
enough. `parse_if_expression` reports the word after the `if` branch but doesn't step over it. The
statement that holds the `if` then finds a name after its expression, and reports it again.

When the `if` isn't a statement, the second error is a different one. After `let x = if …` it is
E034, "Unexpected Token". As a call's argument, the `if` gives four more errors, three of them
"Missing Comma".

`tests/programs/type_system/failing/115_keyword_alias_elif.flx` expects both errors, so a fix has
to change it and its snapshot.

### KI-399 — On the VM, `Array.slice` with a negative end stops with a Rust panic

**Severity:** Medium (the program stops, with a message about the compiler's own code) · **Area:** the VM's `ArraySlice` primop (`src/vm/core_dispatch.rs`) · **Verified:** 2026-12-30 (35412675, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** the trial reviews for `docs/internals/reviewing.md`

```flux
import Flow.Array as Array

fn main() with IO { print(Array.take([|1, 2|], -1)) }
```

Natively it prints `[||]`. The VM stops with exit code 101 and
`range end index 18446744073709551615 out of range for slice of length 2`.
`Array.slice([|1, 2|], 0, -1)`, which `take` calls, does the same.

The VM turns a negative start into 0, but casts the end to `usize` as it is, so
-1 becomes the largest index there is. Its `StringSlice` primop turns both into
0, and so does the C runtime.

### KI-398 — Natively, `Array.slice` and `string_slice` cut a bound to 32 bits before checking it

**Severity:** High (a silent wrong answer, or a read outside the array) · **Area:** native slices (`flux_array_slice`, `runtime/c/array.c`; `flux_string_slice`, `runtime/c/string.c`) · **Verified:** 2026-12-30 (35412675, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** the trial reviews for `docs/internals/reviewing.md`

```flux
import Flow.Array as Array
import Flow.String as String

fn main() with IO {
    print(Array.slice([|1, 2, 3|], 0, 4294967298))
    print(String.string_slice("abc", 0, 4294967298))
}
```

The VM prints `[|1, 2, 3|]` and `"abc"`, as it should. Natively it prints
`[|1, 2|]` and `"ab"`. The end is 2^32 + 2, and both functions compare
`(uint32_t)end` with the length, so it passes as 2.

An end whose low 32 bits are below the start is worse. The length of
`Array.slice([|1, 2, 3|], 1, 4294967296)` is 2 on the VM. Natively the end isn't
clamped, the slice gets a length of 2^32 - 1, and the program crashes with a
signal.

**Workaround:** keep the bounds within the length.

### KI-397 — Natively, a `None` stored in a map reads as a missing key

**Severity:** High (a silent wrong answer) · **Area:** native map lookup (`flux_hamt_get`, `runtime/c/hamt.c`; `flux_hamt_get_option`, `runtime/c/flux_rt.c`) · **Verified:** 2026-12-30 (35412675, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** the trial reviews for `docs/internals/reviewing.md`

```flux
import Flow.Map as Map

fn main() with IO {
    let m = Map.set({}, 1, None)
    print(Map.get(m, 1))
    print(Map.has(m, 1))
}
```

The VM prints `Some(None)` and `true`, as it should. Natively it prints `None`
and `false`. `m[1]` gives `None` too, while `Map.size(m)` is right.

`flux_hamt_get` answers `FLUX_NONE` for a key it doesn't find, and also when the
value it finds is `None`. `flux_hamt_get_option` takes either for a missing key.
[KI-307](known_issues_resolved.md#ki-307) was the same mistake with unit, which
was fixed by giving unit a value of its own.

`tests/parity/collection_map_stored_none_ki397.flx` shows it, with the native
ways skipped.

**Workaround:** store a value of a type other than `Option`, such as `Either`.

### KI-396 — Natively, a binding that is an existing value on one path and a new one on another is never released

**Severity:** Medium (a leak for each such binding; the output is right) · **Area:** Aether, drop insertion (`fresh_result` and `release_owner`, `src/aether/insert.rs`) · **Verified:** 2026-12-30, at ba414dd8 with KI-121's fix, with `--native --leak-check`, with and without `-O` · **From:** fixing [KI-121](known_issues_resolved.md#ki-121)

```flux
fn numbers(n) { [n, n + 1, n + 2] }

fn bump(xs) { match xs { [h | t] -> [h + 1 | t], _ -> xs } }

fn made(n, keep) {
    let xs = numbers(n)
    let ys = if keep { xs } else { numbers(n + 5) }
    len(ys)
}

fn given(n, keep) {
    let xs = numbers(n)
    let ys = if keep { xs } else { bump(xs) }
    len(ys)
}

fn main() { print((made(1, false), given(1, true), given(1, false))) }
```

It prints `(3, 3, 3)`, as it should, and each call leaves 3 cells live.
`made(1, true)` leaves none.

A binding is released only when every path makes a new value (`fresh_result`).
Here one path hands back `xs`, so `ys` is taken for another name for `xs` and
is never released, and the list another path makes is lost. In `given`, `xs`
isn't released either: the walk that would do it leaves the binding alone, since
the code after it still reads `ys`, which may be `xs`.

With `-O` it also happens where the source has no such binding, because an
inlined function that ends in `_ -> xs`, as `bump` does, leaves one behind.

A likely fix is to count a path that ends in a variable as one that can give the
binding a reference of its own. That adds a copy where the variable is read
again, so it needs measuring.

### KI-395 — Natively, a field of a field copied before a balancing release is never released

**Severity:** Low (a leak in an uncommon shape; the output is right) · **Area:** Aether, drop insertion (`plan_expr`, `src/aether/insert.rs`) · **Verified:** 2026-12-30, at ba414dd8 with KI-121's fix, with `--native --leak-check`, with and without `-O` · **From:** fixing [KI-121](known_issues_resolved.md#ki-121)

```flux
fn numbers(n) { [n, n + 1, n + 2] }

fn bump(xs) { match xs { [h | t] -> [h + 1 | t], _ -> xs } }

fn f(xs, c) {
    match xs {
        [_ | t] -> match t {
            [_ | r] -> if c { bump(xs) } else { [len(r) | []] },
            _ -> [],
        },
        _ -> [],
    }
}

fn main() { print(len(f(numbers(1), false))) }
```

It prints `1`, as it should, and leaves 1 cell live.

One arm gives `xs` away, so the other releases it to balance. That arm still
reads `r`, which is inside `xs`, so it copies `r` first, and nothing releases the
copy. A field read straight out of `xs` is planned as owned (`owned_views`) and
is released, but `r` is a field of `t`, which is itself a field.

### KI-393 — A call to a local or a parameter named like a class method calls the method instead

**Severity:** High (a silent wrong answer on every backend, and a native crash) · **Area:** type inference of calls (`class_method_call_info`, `src/ast/type_infer/expression/calls.rs`) · **Verified:** 2026-12-30, at d1a23bf0, on the VM and natively, with and without `-O` · **From:** testing lambdas for [KI-279](known_issues_resolved.md#ki-279)

```flux
fn twice(n: Int) -> Int {
    let show = \x -> x + n
    show(1)
}

fn main() with IO { print(twice(10)) }
```

It should print `11`. Every backend prints `"1"`, a String from a function that
returns an Int, because the call goes to `Show`'s `show`. With `-g` it stops
with E1004 instead. A type annotation on `show` changes nothing, and a
parameter does the same: `fn apply(show: (Int) -> Int) -> Int { show(1) }`.

A method that takes more arguments fails differently. With `add` in place of
`show`, the VM stops with E1000 (`wrong number of arguments: want=2, got=1`),
and the native program crashes with SIGSEGV or prints a garbage number.

`class_method_call_info` skips a name only when it has a recorded span. A local
or a parameter has none, so it is taken for the method. `names_class_method`, in
the same file, does look for such a binding. Making the first function check the
same way gave the right answer on the VM for all of these programs. A nested
`fn` and a top-level `fn` named `show` already work.

**Workaround:** give the local or the parameter another name.

### KI-392 — Natively, a handled nested function that performs crashes when the clause doesn't resume and the body has work left

**Severity:** High (a native crash; the VM is right) · **Area:** native lowering of `handle`; the cause isn't traced · **Verified:** 2026-12-30, at d1a23bf0, on the VM and natively, with and without `-O` · **From:** testing handlers for [KI-279](known_issues_resolved.md#ki-279)

```flux
effect Stop { stop: (Int) -> Int }

fn f(limit: Int, n: Int) -> Int {
    fn go(k: Int) -> Int with Stop { if k > limit { perform Stop.stop(k) } else { 0 } }
    go(n) + 1 handle Stop { stop(resume, x) -> x * 100 }
}

fn main() with IO { print(f(3, 5)) }
```

It should print `500`, and the VM does. The native program dies with SIGSEGV,
with and without `-O`. Each of these changes makes it work:

- `go(n)` in place of `go(n) + 1`, so nothing is left to do after the call;
- a clause that resumes, `stop(resume, x) -> resume(x * 100)`;
- `f(30, 5)`, which never performs.

The captured `limit` doesn't matter: `k > 3` crashes too. With `go` at the top
level, it works.

**Workaround:** move the nested function to the top level.

### KI-391 — Natively, a long loop that lends a lambda in its last call overflows the stack

**Severity:** Medium (a native crash, only in a long loop and without `-O`) · **Area:** native tail calls; the cause isn't traced · **Verified:** 2026-12-30, at d1a23bf0, on the VM and natively, with and without `-O` · **From:** testing lambdas for [KI-279](known_issues_resolved.md#ki-279)

```flux
fn run_it(twice: Bool, f: () -> Int) -> Int { if twice { f() + f() } else { f() } }
fn go(n: Int) -> Int { if n == 0 { 0 } else { run_it(false, \() -> go(n - 1)) } }

fn main() with IO { print(go(1000000)) }
```

It should print `0`. The VM does, and so does `cargo native … -O`. Without `-O`
the native program is terminated by signal 10. `go(1000)` works everywhere.

It looks like [KI-148](#ki-148), where a value lent to a borrowed parameter is
dropped after the call, so the call isn't a jump. Nobody has checked that the
cause is the same.

**Workaround:** compile with `-O`.

### KI-390 — With `-g`, a constructor built in the argument of a self tail call is a false arity error

**Severity:** Medium (a correct program doesn't compile, only with `-g`) · **Area:** the VM's AST compiler (`compile_tail_call_argument`, `src/compiler/expression.rs`) · **Verified:** 2026-12-30, at d1a23bf0, on the VM and natively, with and without `-O`, and on the VM with `-g` · **From:** checking `-g` for [KI-279](known_issues_resolved.md#ki-279)

```flux
data Chain { Stop, Link(Int, Chain) }

fn build(n: Int, acc: Chain) -> Chain {
    if n == 0 { acc } else { build(n - 1, Link(n, acc)) }
}

fn size(c: Chain) -> Int { match c { Link(_, r) -> 1 + size(r), Stop -> 0 } }

fn main() with IO { print(size(build(3, Stop))) }
```

It should print `3`, and does without `-g`. With `-g` it stops with E082,
"Constructor `Link` expects 2 argument(s) but got 0."
`tests/parity/tail_call_constructor_argument_ki155.flx` fails the same way.

`compile_tail_call_argument` compiles the callee of any call as a value of its
own. A constructor with fields has no value without its arguments, so it is
reported. Only a `-g` build compiles such a function from its AST.

**Workaround:** bind the constructor first, `let next = Link(n, acc)`, and pass
`next`.

### KI-389 — A nested function named like a prelude function is checked against the prelude function's types

**Severity:** Medium (a correct program doesn't compile) · **Area:** the VM's AST compiler (`check_imported_runtime_contract_call`, `src/compiler/expression.rs`) · **Verified:** 2026-12-30, at d1a23bf0, on the VM and natively, with and without `-O` · **From:** testing nested functions for [KI-279](known_issues_resolved.md#ki-279)

```flux
fn outer(xs: List<Int>) -> List<Int> {
    fn odd(ys: List<Int>) -> List<Int> { match ys { [h | t] -> [h | odd(t)], _ -> [] } }
    odd(xs)
}

fn main() with IO { print(outer([1, 2])) }
```

It should print `[1, 2]`. Every backend rejects it with E300 on the call
`odd(t)`: "argument 1 to `odd` does not match the imported boundary type". The
check uses the types of `odd` in `Flow.Numeric`, which takes an `Int`, and not
those of the nested function.

**Workaround:** give the nested function another name.

### KI-388 — With debug assertions on, the compiler panics on every program

**Severity:** Medium (no build with debug assertions can compile a program; other builds aren't affected) · **Area:** class collection (`collect_class_declarations_diagnostics`, `src/compiler/mod.rs`) · **Verified:** 2026-12-30, at d1a23bf0, on the VM, with a one-line program · **From:** an AddressSanitizer build for [KI-276](known_issues_resolved.md#ki-276)

```sh
echo 'fn main() with IO { print(1) }' > one.flx
CARGO_TARGET_DIR=target/assertions RUSTFLAGS="-C debug-assertions" \
    cargo run -- one.flx --no-cache
```

It should print `1`. It compiles the prelude as far as `Eq`, then panics with
"the class prelude must collect cleanly" and a list of E445 errors, such as "No
instance for `Eq<List<a>>` (required by `Ord<List<a>>`)."

`collect_class_declarations_diagnostics` registers the prelude's classes for the
next module and asserts that this reports nothing. The dev profile turns debug
assertions off, and without them the errors are thrown away, so no ordinary
build shows this. Why the `Eq` instances are missing at that point isn't traced,
and neither is whether an ordinary build suffers from it.

### KI-387 — Natively, a `return` out of a handled body never releases the handler

**Severity:** Low (a leak for each such `return`; the output is right) · **Area:** native lowering of `handle`; the cause isn't traced · **Verified:** 2026-12-30, at 1289d095, with `--native --leak-check` · **From:** the fixtures for [KI-279](known_issues_resolved.md#ki-279)

```flux
effect Ask { ask: () -> Int }

fn returned(n: Int) -> Int {
    do {
        if n > 3 { return n * 1000 }
        perform Ask.ask()
    } handle Ask { ask(resume) -> resume(n) }
}

fn main() with IO { print((returned(2), returned(4))) }
```

It prints `(2, 4000)`, as it should. In `tests/parity/handler_every_shape_ki279.flx`
the leak check finds 7 blocks live at exit, the first an effect handler, and
none without the call that returns early.

### KI-386 — Natively, a module's function that calls itself by its qualified name leaks the list it is given

**Severity:** Medium (a leak that grows with the list; the output is right) · **Area:** native reference counting for a call through the module's own name; the cause isn't traced · **Verified:** 2026-12-30, at 1289d095, with `--native --leak-check` · **From:** the fixtures for [KI-279](known_issues_resolved.md#ki-279)

```flux
module M.A {
    public fn qual(xs: List<Int>, acc: Int) -> Int {
        match xs { [_ | r] -> A.qual(r, acc + 1), _ -> acc }
    }
}
```

Called on a list of 10 elements that nothing else holds, `A.qual` returns 10
and leaves 9 cells live at exit. With `qual(r, acc + 1)` in place of
`A.qual(r, acc + 1)`, nothing leaks.

### KI-382 — A module imported on two lines adds a false duplicate instance error to a real one

**Severity:** Low (an extra error on a program that is wrong anyway) · **Area:** reading a module's interface (`preload_module_interface` and `merge_imported_public_instances`, `src/compiler/mod.rs`) · **Verified:** 2026-12-28 (1de058b8, `vm` and `llvm`) · **From:** making native builds compile each module once less, where the error stopped 11 tests

```flux
// Lib/Ver.flx
import Flow.Eq

module Lib.Ver {
    public data V { V(Int) }
    public instance Eq<V> {
        fn eq(a, b) { match a { V(x) -> match b { V(y) -> x == y } } }
        fn neq(a, b) { !eq(a, b) }
    }
}
```

```flux
// main.flx
import Lib.Ver as Ver
import Lib.Ver exposing (V)

fn main() with IO { print(1 + "a") }
```

The VM reports the real error, E300, and then one that isn't true:

```text
error[E443]: Duplicate Instance

Duplicate instance for `Eq<V>`.

Hint:
  Another instance of `Eq<V>` already lives in module `Lib.Ver`; imported public instance came from `Lib.Ver`.
```

With `--no-cache`, and natively, only E300 is reported. So it is when `Lib.Ver` is imported
on one line, or reached a second time through another module.

A module compiled in parallel gets the interface of each import line in turn
(`build_module_compiler`, `src/driver/module_compile.rs`). `preload_module_interface` adds
the interface's instances every time without looking for them first, so two lines add
each one twice, and `merge_imported_public_instances` takes the second for a rival.
`preload_dependency_class_metadata`, which adds instances from a module's source, does look
first.

The false error is put among the module's warnings, so it never makes a compile fail. When a
module compiles, the driver drops every error found there (`filter_non_error_diagnostics`,
`src/driver/pipeline/parallel_shared.rs`), and a right program shows nothing. Without that
filter, natively, the library's own `lib/Flume/Schema/Lock.flx` is refused. The filter would
hide any other error left among the warnings too.

**Workaround:** use one line, `import Lib.Ver as Ver exposing (V)`.

### KI-379 — `verify`'s behaviour step compares nothing when the library uses new syntax

**Severity:** Low (a check fails for every file and says nothing about the change) · **Area:** the behaviour step of `cargo xtask verify` (`behaviour_step`, `xtask/src/verify.rs`) · **Verified:** 2026-12-27 (95355a91) · **From:** `cargo xtask verify class-instances --base ki145`

The step runs each fixture with the compiler the base saved, but that compiler reads this
checkout's `lib/Flow`. The class-instances branch gave an instance several conditions and
used them in `lib/Flow/Eq.flx`, which the older compiler can't parse. All 546 files were
reported as different, each one a compile error with the base's compiler. A real change in
behaviour would have been lost among them.

The base could save its `lib/` beside its compiler, and the step could run each compiler
with its own library.

**Workaround:** check out the base's `lib/` and `Cargo.toml` in a folder of their own and
run the base's compiler from there.

### KI-378 — The tuple instances of `Eq` and `Ord` make every program slower to compile and start

**Severity:** Low (speed only) · **Area:** the prelude (`lib/Flow/Eq.flx`, `lib/Flow/Ord.flx`), which is compiled and loaded whole · **Verified:** 2026-12-27 (95355a91, `vm`) · **From:** the metrics step of `cargo xtask verify class-instances`, after [KI-162](known_issues_resolved.md#ki-162)

CPU instructions for a program that only prints `hello`, with one compiler and three
versions of the library:

| Library | `--no-cache` | cached |
|---|---|---|
| before the new instances | 1.92 billion | 0.71 billion |
| now, without the tuple instances | 2.25 billion | 0.80 billion |
| now | 3.24 billion | 0.93 billion |

That is 0.15 s against 0.25 s without a cache, and 0.06 s against 0.07 s with one. A
typical program's bytecode is about 5.7 KB larger, and it runs about 1,800 more VM
instructions. Each class has an instance for every tuple size from 2 to 7,
and a program pays for all of them whether it uses them or not.

Loading only the instances a program reaches would remove most of the cost, and so would
keeping fewer tuple sizes in the prelude.

### KI-377 — `--dump-core` and the other dumps fail when two modules declare a class with the same name

**Severity:** Medium (loud, and only with a dump; the program itself runs) · **Area:** the merged program the dumps are made from (`merge_programs`, `src/driver/pipeline/program.rs`) · **Verified:** 2026-12-27 (95355a91, `vm`) · **From:** the sweeps of `cargo xtask verify class-instances`

```flux
// Sizes.flx
module Sizes {
    public class Size<a> { fn size(x: a) -> Int }
    public instance Size<Int> { fn size(x) { x } }
    public data Wrap<a> { Wrap(a) }
    public instance Size<a> => Size<Wrap<a>> {
        fn size(x) { match x { Wrap(inner) -> size(inner) + 1 } }
    }
    public fn measured(n: Int) -> Int { size(Wrap(n)) }
}

// main.flx
import Sizes as Sizes

class Size<a> { fn size(x: a) -> String }
instance Size<Int> { fn size(x) { "mine" } }

fn main() with IO {
    print(Sizes.measured(3))
    print(size(1))
}
```

The program prints `4` and `"mine"`, which is right. With `--dump-core`, `--dump-cfg` or
`--dump-aether` it is an internal error, `E000`: "its explicit dictionary parameters are
not the ones evidence records". A dump joins every module into one program first, and the
two classes called `Size` are then in one scope. The parity fixture
`import_class_through_module_ki353.flx` has the same shape, so each dump sweep reports one
internal error.

**Workaround:** rename one of the classes while looking at the dump.

### KI-376 — Two builds that fill one empty cache at the same time can fail

**Severity:** Medium (loud, and the next run works) · **Area:** the VM's module cache (`ModuleBytecodeCache`, `src/bytecode/bytecode_cache/module_cache.rs`) and `save_interface` (`src/compiler/module_interface.rs`) · **Verified:** 2026-12-27 (95355a91, `vm`) · **From:** the work on build profiles, a package test that failed once

Start several `flux` processes on one program with an empty `--cache-dir`. Of 48 runs, 4
failed, with one of these:

```
corrupt payload
missing global mapping for local index <n>
```

A module is written to `<file>.tmp` and then renamed, but that name is the same in every
process, so two writers share the temporary file and one of them publishes a mix of both.
This is read from the code; the failing write wasn't caught in the act. `save_interface`
writes its file in place, so a reader can also see half of one.

**Workaround:** run it again, or give each process its own `--cache-dir`.

### KI-375 — A record update ignores a local variable that has a field's name

**Severity:** High (silent wrong output) · **Area:** the AST rewrite of `{ ...record, field: value }` (`rewrite_spread`, `src/ast/desugar_named_fields.rs`) · **Verified:** 2026-12-27 (95355a91, `vm` and `llvm`) · **From:** the work on build profiles

```flux
data Point { Point { x: Int, y: Int } }

fn moved(p: Point, x: Int) -> Point { { ...p, x: x } }
fn swapped(p: Point, x: Int) -> Point { { ...p, y: x } }

fn main() with IO {
    let p = Point { x: 1, y: 2 }
    print(moved(p, 7).x)
    print(swapped(p, 7).y)
}
```

Both backends print `1` and `1` for `7` and `7`. The update becomes a match on the
record that binds each field to a variable of the same name, so `x` in the new value is the old field
and not the parameter. When the two have different types, compiling stops with `E998`.

**Workaround:** give the variable another name.

### KI-371 — On the VM with `--no-cache`, a program can call a class method it never imported

**Severity:** Low (a wrong program is accepted, on one way) · **Area:** module compilation, the one compiler of a VM build with `--no-cache`; the cause isn't traced · **Verified:** 2026-12-27 (8c512f57) · **From:** fixing [KI-353](known_issues_resolved.md#ki-353)

```flux
// Cls.flx
module Cls {
    public class Size<a> { fn size(x: a) -> Int }
    public instance Size<Int> { fn size(x) { x + 1 } }
}

// Mid.flx
import Cls as Cls
module Mid { public fn two() -> Int { Cls.size(1) } }

// main.flx
import Mid as Mid
fn main() with IO { print(size(1)) }
```

The VM with `--no-cache` prints `2`. With a cache, and natively, it is `E004`, `size` isn't
defined, which is right. One compiler compiles every module there, and a class method's name
seems to stay in scope for the modules after it.

### KI-370 — Natively, two equal maps inside a value of a derived type compare as different

**Severity:** High (a silent wrong answer) · **Area:** native equality (`flux_rt_eq`, `runtime/c/flux_rt.c`) · **Verified:** 2026-12-27 (8c512f57, `vm` and `llvm`) · **From:** the field-by-field `Eq` of [KI-362](known_issues_resolved.md#ki-362)

```flux
data Box { Box(Map<String, Int>) } deriving (Eq)
fn main() with IO { print(Box({ "x": 1, "y": 2 }) == Box({ "x": 1, "y": 2 })) }
```

The VM prints `true` and native code `false`. `Map` has no `Eq` instance, so `==` on two maps
is `E444`, but deriving `Eq` over a field that holds one is accepted. Either the derived
instance should be refused, or the native comparison should compare the maps.

### KI-369 — The result of a method typed by an associated type isn't its concrete type

**Severity:** Medium (a correct program is refused, one form with an internal error) · **Area:** type inference (`normalize_associated_types`, `src/types/assoc_type.rs`) · **Verified:** 2026-12-27 (8c512f57, `vm` and `llvm`) · **From:** fixing [KI-353](known_issues_resolved.md#ki-353)

```flux
class Bag<c> {
    type Item<c>
    fn first(x: c) -> Item<c>
}
instance Bag<Int> {
    type Item<Int> = Int
    fn first(x) { x }
}
fn main() with IO { let n: Int = first(3); print(n) }
```

`E300`: `n` is `Int` and the value is `Item<Int>`. `first(3) + 1` and returning `first(3)` as
an `Int` fail the same way, and `show(first(3))` is an internal error, "a predicate it raised
(Show) has no answer that can be built". Only a use that needs no type, such as
`print(first(3))`, works. The type is reduced for an instance's own method and in Core, but
not when inference compares it with another type or looks for an instance.

### KI-367 — `List.contains`, `List.maximum` and other library functions with a bound are slower on `Int`

**Severity:** Medium (speed only) · **Area:** specialisation across modules (`collect_specializations`, `src/core/lower_ast/mod.rs`) · **Verified:** 2026-12-27 (d7375831 with KI-329's fix, `vm` and `llvm`) · **From:** the fixes for [KI-362](known_issues_resolved.md#ki-362) and [KI-329](known_issues_resolved.md#ki-329)

An operator in a library function with a bound calls the method in its dictionary, which
is what makes `sort` right for a user's type. The library is compiled once for every
type, so a list of `Int` pays for that call too, where the comparison used to be one
instruction. Instructions run, against the compiler before the fixes:

| On a list of `Int` | native | native, `-O` | VM |
|---|---|---|---|
| `contains` | +121% | +96% | +39% |
| `maximum` | +101% | +63% | +86% |
| `sort` | +11% | +2% | +14% |

A function with a bound in the program's own file, and the usual benchmarks, are
unchanged. The cost was accepted on 2026-12-27: the answers come first. The way back is
to compile a copy of such a function for the type it is called with under `-O`, as
already happens within one file, or to keep a copy for `Int` in the library's module.

**Workaround:** a function of your own on `List<Int>`.

### KI-366 — An operator in an imported function without annotations ignores the type's instance

**Severity:** High (a silent wrong answer) · **Area:** operators and generalization (`emit_operator_constraint`, `src/ast/type_infer/expression/operators.rs`) · **Verified:** 2026-12-27 (c5581bd3, `vm` and `llvm`) · **From:** the plan for [KI-362](known_issues_resolved.md#ki-362)

```flux
// Ki366Same.flx
module Ki366Same { public fn same(a, b) { a == b } }

// main.flx
import Ki366Same as Same

data W { W(Int) }

instance Eq<W> { fn eq(x, y) { true } fn neq(x, y) { false } }

fn main() with IO { print(Same.same(W(2), W(3))) }
```

This prints `false`, though the instance says every `W` equals every other. `same`
works on any type, but nothing in it asks for an `Eq` dictionary, so callers pass none
and `==` compares the values field by field. The fix is to infer the bound, as if
`fn same<a: Eq>(a: a, b: a) -> Bool` were written, which is the constrained functions
work in `docs/roadmaps/0_0_8_plan.md`, step 2b. A call in `same`'s own file is right,
since `same` then has the type that call gives it. The program is
`tests/programs/generics/failing/runtime/ki_366_unannotated_operator.flx`.

**Workaround:** write the signature with its bound.

### KI-365 — A local variable named like a prelude function is checked against that function's type

**Severity:** Medium (a correct program is refused; another name works) · **Area:** calls (`check_imported_runtime_contract_call`, `src/compiler/expression.rs`) · **Verified:** 2026-12-27 (5e0f944e, `vm` and `llvm`) · **From:** a fixture for [KI-327](known_issues_resolved.md#ki-327)

```flux
fn main() with IO {
    let log = \x -> x + 1
    print(log(8))
}
```

This should print `9`. Both backends stop with `E300`, "argument 1 to `log` does not
match the imported boundary type", because the prelude's `log` takes a `Float`. Type
inference uses the local one. The check of an imported function's argument types,
which runs after it, seems to find the function by name alone; that isn't confirmed.

**Workaround:** give the variable another name.

### KI-361 — Natively, a program that declares its own `JsonFloat` crashes when it reads a parsed Float

**Severity:** Medium (a crash; it takes a constructor named `JsonFloat`) · **Area:** native backend, C runtime (`flux_json_parse`, `runtime/c/json.c`) · **Verified:** 2026-12-26 (a1d8279d, `vm` and `llvm`) · **From:** the fix of [KI-357](known_issues_resolved.md#ki-357)

```flux
import Flow.Json as Json

type Mine = JsonFloat(Int) | Other

fn main() with IO { print(Json.as_float(Json.parse("1.5"), "x")) }
```

The VM prints `JsonOk(1.5)`. The native program stops with signal 11, with and
without the cache.

Two types that share a constructor name and disagree about its Float fields both
store them boxed. The C runtime builds `JsonFloat` itself and always stores the
Float raw, so the compiled code reads raw bits as a boxed value.

**Workaround:** name the constructor something else.

### KI-358 — Natively, a field read fails when a type in another module shares the constructor's name

**Severity:** High (a correct program compiles and then stops; there is a workaround) · **Area:** native backend, field access across modules; the cause isn't traced · **Verified:** 2026-12-26 (a1d8279d, `vm`, `vm_opt` and `llvm`) · **From:** the programs for [KI-357](known_issues_resolved.md#ki-357)

```flux
// Shapes.flx
module Shapes {
    public data Shape { Point { x: Int, y: Int } }

    public fn make(x: Int) -> Shape { Point { x: x, y: x + 1 } }
}
```

```flux
// main.flx
import Shapes

data Cell { Point { a: Int, b: Int } }

fn total(c: Cell) -> Int { c.a + c.b }

fn main() with IO {
    print(total(Point { a: 1, b: 2 }))
    let p = Shapes.make(2)
    print(p.x + p.y)
}
```

The VM prints 3 and 5. The native program prints 3 and stops with `E1009`,
"unwrap called on None", at `p.x + p.y`. The cache plays no part: it fails with
`--no-cache` too. When `Cell` has no field names, `type Cell = Point(Int, Int)`,
the read of `p.y` works.

**Workaround:** give the two constructors different names.

### KI-354 — Natively, `read_stdin` reads one line, where the VM reads all the input

**Severity:** High (a silent wrong answer) · **Area:** native input (`flux_read_line_untaped`, `runtime/c/flux_rt.c`; `read_stdin` maps to it in `src/llvm/codegen/builtins.rs`) · **Verified:** 2026-12-26 (1aaf2c27) · **From:** fixing [KI-352](known_issues_resolved.md#ki-352)

```flux
fn main() with IO { print(read_stdin()) }
```

| Input | VM | native |
|---|---|---|
| `one` and `two`, a line each | both lines, each with its line break | `"one"` |
| a line of 5000 characters, then `bb` | 5004 characters | the first 4095 |

Native code reads one line, up to 4095 characters, and drops its line break. A program that
calls `read_stdin` again gets the next line natively and `""` on the VM.

The fix has to decide what `read_stdin` means. Its name and the VM say all of the input, and
a program that reads one line at a time would then need an operation of its own.

### KI-351 — Natively, an Int in a constructor's field is always a uniform word

**Severity:** Low (slower, not wrong) · **Area:** native data layout (`src/lir/lower.rs`, `runtime/c/flux_rt.c`) · **Verified:** 2026-12-25 (bb8ef60f) · **From:** measuring the KI-039 fix

A constructor keeps its trailing `Float` fields raw
([0210](proposals/implemented/0210_unboxed_float.md)), but an `Int` field is always a uniform
word. Building a value checks whether the Int fits 63 bits, and reading the field checks which
form it has. `nqueens`, which keeps its columns in `Cons(Int, Solution)`, got about 7%
slower when Ints became 64 bits, and an Int outside 63 bits also costs a box.

Only trailing fields can be raw today, and the `Int` in `Cons(Int, Solution)` comes first.
Pointer fields would have to be stored first. The runtime prints, compares and hashes fields in
their declared order, and so does the debugger, so each of them would need to know the new
order. That needs its own proposal.

### KI-350 — Natively, an array operation takes its index as a uniform word

**Severity:** Low (slower, not wrong) · **Area:** native calls of `Flow.Array`'s operations (`lib/Flow/Array.flx`, `src/lir/lower.rs`) · **Verified:** 2026-12-25 (bb8ef60f) · **From:** measuring the KI-039 fix

`Array.get_or(xs, i, 0)` names a runtime operation, but another module calls it as a function
of `Flow.Array`, with `i` and the result as uniform words. A loop that holds `i` raw makes a
word for each call and reads the result back from one, with a check each way. That is
extra work `fannkuch_redux` does, which got about 5% slower when Ints became 64 bits.

A caller could use the runtime operation directly, with the index raw, as it does for
arithmetic.

### KI-345 — A private type's values can be built outside its module

**Severity:** Medium (a value can break a rule that its module is meant to keep) · **Area:** constructor visibility (`cross_module_constructor_access_warning`, `src/compiler/expression.rs`) · **Verified:** 2026-12-25 (`vm` and `llvm`) · **From:** fixing KI-342

```flux
// Lib.flx
module Lib {
    data Pair { Pair(Int, Int) }
}

// main.flx
import Lib
fn main() with IO { print(Pair(1, 2)) }
```

This prints `Pair(1, 2)`. `Lib.Pair(1, 2)` also compiles, with the warning W201, and
prints the same on the VM (natively it hits [KI-103](#ki-103)). A private type's constructors should be invisible outside its module
([0151](proposals/implemented/0151_module_scoped_type_classes.md)), and
[0198](proposals/0198_opaque_types_and_total_stdlib.md) plans to close the same gap for
`exposing (..)`.

A pattern can name a private constructor too, as long as it reads no field:
`match Lib.pair() { Pair(_, _) -> … }` compiles. Whether that stays allowed should be
decided with the fix.

A field read of a value built this way gives E490, "cannot tell which type this is",
because inference doesn't know the constructor.

**Workaround:** none needed; use the module's public functions.

### KI-341 — A function is generalised over the type of an unannotated helper it calls, and a use that disagrees is an internal error

**Severity:** Medium (loud, and signatures work around it) · **Area:** function generalisation (`finalize_and_bind_function_scheme`, `src/ast/type_infer/function.rs`) · **Verified:** 2026-12-24 (`main` at 045e9367, `vm` and `llvm`) · **From:** proposal 0213's Phase 3, running the suite with `FLUX_VERIFY_EACH=1`

```flux
fn main() with IO {
    fn dbl(a) { a + a }
    fn wrap(x) { dbl(x) }
    print(dbl(2))
    print(wrap("a"))
}
```

```
error[E998]: Core Lint Failure
  [RecordedTypeMismatch] in `main` `wrap` is `(Int) -> Int`, but `(String) -> String` is needed
```

`dbl` raises a constraint and has no signature, so it has one type, which
`dbl(2)` makes `(Int) -> Int`. `wrap` passes `x` to it, so it should have one
type too, and `wrap("a")` should be an ordinary type error (E300). Instead
`wrap` is generalised: it reads the environment's free variables as they were
stored (`TypeEnv::free_vars`), not through the substitution, and misses that
`x`'s variable is in `dbl`'s type. A `let` reads them through it
([KI-096](known_issues_resolved.md#ki-096)).

Without `dbl(2)`, the program compiles and prints the right thing, since
nothing fixes `dbl`'s type and its code stays generic.

**Why it isn't a one-line fix.** Reading through the substitution, and leaving
out the function's own placeholder, reports the program above. But
`Flow.List.sort` depends on the looseness: `sort<a: Ord>` calls
`merge_sort_by`, which has a constraint and no signature, and `sort` then
lost its `Ord` parameter. So did every user function that works today only
because of this. The fix needs signatures on those helpers, or constrained
functions generalised without one.

The typed lint's scope check (`src/core/passes/lint/type_scope.rs`) leaves out
a type variable that was out of scope before the pass, for this issue.

**Workaround:** define the helper at the top level with a signature,
`fn dbl<a: Num>(a: a) -> a`.

### KI-330 — Natively, a module's cached object doesn't say whether it was compiled as the entry file

**Severity:** Medium (loud, and `--no-cache` works around it) · **Area:** native module cache (`compute_native_cache_key`, `src/driver/pipeline/native/parallel.rs`) · **Verified:** 2026-12-23 (`main` at 8b54e7ee and `feat/typed-core-p2`) · **From:** proposal 0213's Phase 2, running the corpus natively with a cache

```flux
// Rolemod.flx
module Rolemod { public fn f(x: Int) -> Int { x + 1 } }

// use.flx
import Rolemod
fn main() with IO { print(Rolemod.f(1)) }
```

```
$ flux --native use.flx
2
$ flux --native Rolemod.flx
llvm linker failed: cc failed (exit 1): Undefined symbols for architecture arm64:
  "_flux_main", referenced from: _main in libflux_rt.a
```

Compiled as the entry file, a module's object defines `flux_main`. Compiled as
an import, it doesn't. The cache key is the same for both, so whichever was
compiled first is reused. The other way round, a file that was an entry first
and is imported later brings a second `flux_main`: "duplicate symbol
'_flux_main'", which a program gives after its own modules have been run.

[KI-110](#ki-110) is the uncached failure to link a module without `main`.

**Workaround:** `--no-cache`.

### KI-325 — A nested function that calls a constrained one at the enclosing function's type fixes that type to `Int`

**Severity:** Medium (loud, but a correct program is refused) · **Area:** Type inference, generalising a nested definition; the cause isn't traced · **Verified:** 2026-12-23 (`main` at 8b54e7ee and `feat/typed-core-p2`) · **From:** [KI-090](known_issues_resolved.md#ki-090)

```flux
fn dbl<a: Num>(x: a) -> a { x + x }

fn outer<a: Num>(x: a) {
    fn inner<b: Num>(y: b) { (dbl(x), dbl(y)) }
    inner(1.5)
}

fn main() with IO { print(outer(2.5)) }   // E300: `outer` takes an `Int`
```

The same happens when `inner` is `\y -> (dbl(x), y)`. It works when `inner` has
no constraint and isn't a lambda, or when it uses an operator on `x` instead of
calling `dbl`. The `Num` that `dbl(x)` raises on `outer`'s `a` seems to be
defaulted when `inner` is generalised; not confirmed.

### KI-321 — Indexing says nothing of its result when the collection's type is never known

**Severity:** High (natively a crash, with no compile error) · **Area:** `discharge_index_predicate` (`src/ast/type_infer/expression/index.rs`) · **Verified:** 2027-01-01 (`fix/typed-lint-exemptions`, `vm` and `llvm`) · **From:** the typed Core lint of proposal 0213, on `examples/guide/grade_analyzer.flx`

```flux
// Rest/Totals.flx
module Rest.Totals {
    public fn bigger(xs) {
        match xs[0] { Some(x) -> if x > x { xs[0] } else { xs[1] }, None -> None }
    }
}

// main.flx
import Rest.Totals as Totals

fn half_more(o: Option<Float>) -> Float { match o { Some(f) -> f + 0.5, _ -> 0.0 } }

fn main() with IO {
    print(half_more(Totals.bigger([|1, 2|])))   // VM: E1004. Native: SIGSEGV
}
```

`xs[i]` raises a predicate that ties the element's type to the collection's,
and it is solved once the collection is known. A function without constraints
passes the predicate on to its callers. Two cases are left where nothing ever
settles the collection, and then the element can be anything:

- **A function without a signature that also compares or adds**, as `bigger`
  does. Inference doesn't make it generic, so the predicate stays in its module,
  and a caller in another module knows nothing of it.
- **The result of an old builtin that has no type**, as in
  `array_set(xs, 0, 9)[0]`. The compiler already warns about those (`W034`).

Core's typed lint doesn't check such an index.

**Likely fix:** make functions like `bigger` generic over their constraints
(proposal 0187, stage 2), and then report a collection nothing settles.

**Workaround:** annotate the collection (`xs: Array<Int>`).

### KI-318 — On the VM, a program with more than 65,535 constants can crash the compiler

**Severity:** Low (loud, and it takes a very large program) · **Area:** `src/compiler/`, `src/compiler/module_linker.rs`, `src/bytecode/op_code.rs` · **Verified:** 2026-12-23 (`feat/typed-core-p2`) · **From:** proposal 0213's Phase 2, whose dictionary code used a short instruction in `map_filter_fold_across_u16_boundary`

Many instructions name a constant with two bytes. `OpConstant`, `OpClosure` and
`OpTuple` have a long form, and the compiler picks it when it's needed. The
rest have none, such as `OpHandleDirect`, `OpPerform` and `OpMakeAdt`. After a
list or array literal of 66,000 different numbers, a `handle` panics:

```
OpHandleDirect operand 0 is 66234, which does not fit in 2 byte(s)
```

With the module cache on, the linker moves each module's constants after those
of the modules before it, and can't lengthen an instruction. Such a program
then stops earlier, with "constant index overflow for OpConstant: 65536".

### KI-312 — Mutually recursive functions without signatures can be used at one type only

**Severity:** Medium (loud, and a signature works around it) · **Area:** Type inference, binding groups (`infer_binding_group` in `src/ast/type_infer/statement.rs`) · **Verified:** 2026-12-23 (`fix/ki193-ki309-ki117-ki097`), on the VM · **From:** writing [KI-117](known_issues_resolved.md#ki-117)'s fixture

```flux
fn ping(n, x) { if n == 0 { x } else { pong(n - 1, x) } }
fn pong(n, x) { if n == 0 { x } else { ping(n - 1, x) } }

fn main() with IO {
    print(ping(3, "a"))
    print(pong(3, 1))    // E300: wrong type in the 2nd argument to `pong`
}
```

Each function alone, or a pair that isn't mutually recursive, can be used at
several types. The order they are written in makes no difference.

**Likely cause, not confirmed.** The members of a group are inferred and
generalized one at a time. While the first is generalized, the others still
have placeholder types that share its variables, so those variables aren't
free to quantify. The usual rule is to infer every body and then generalize
the group together, which is also what [KI-096](known_issues_resolved.md#ki-096) describes.

**Workaround:** give each function a complete signature.

### KI-311 — Natively, `-O` drops an inlined library function from a stack trace, so an error is placed at its caller

**Severity:** Low (the message is right; the place shown differs) · **Area:** native stack traces, `-O`; the cause isn't traced · **Verified:** 2026-12-23 (`fix/ki193`, macOS) · **From:** writing [KI-193](known_issues_resolved.md#ki-193)'s fixtures

```flux
import Flow.Async exposing (..)

fn body() -> Int with Async {
    let _w = sleep(1)
    panic("boom")
}

fn main() with IO {
    print(run_async_with(with_worker_count(1), body))
}
```

Natively the error is at `lib/Flow/Async.flx:221:9`, inside `run_async_with`.
With `-O` it is at the call in `main`, and the trace has no `run_async_with`
line. So `parity-check --ways llvm,llvm_opt` reports a mismatch for a fixture
that fails this way. The VM shows the same trace with and without `-O`. A
fixture can call `run_async`, which gives the same output on both.

**It isn't only library functions** (2026-12-31, 2c696cc5). With `-O`, `f` is missing here too:

```flux
effect Pick { pick : (Int) -> Int }

fn stop(n: Int) -> Int {
    if n > 0 { panic("stopped") } else { n }
}

fn f() -> Int with Pick {
    let a = perform Pick.pick(1)
    a + stop(a)
}

fn main() with IO { print(f() handle Pick { pick(resume, v) -> resume(v) + 1 }) }
```

`f` holds nothing across the perform, so the rest of it is called through a `.closure_entry`
wrapper (`emit_closure_wrapper`, `src/lir/emit_llvm.rs`). The wrapper has no debug information, so
LLVM probably drops the lines of what it inlines there. When `f` holds a value, its frame is shown.

### KI-400 — Natively, an uncaught async error prints garbage where its message should be

**Severity:** Medium (the program fails as it should, but nothing says why) · **Area:** native error reports (`flux_report_panic` and `flux_panic_exit`, `runtime/c/flux_rt.c`) · **Verified:** 2026-12-30 (ddc73fe9, `vm` and `llvm`, macOS) · **From:** a Windows CI run of pull request #287

```flux
import Flow.Async exposing (..)

fn body() -> Int with Async { fail(ProtocolError(7, "boom")) }

fn main() with IO { print(run_async(body)) }
```

The VM prints `ProtocolError` and `boom` (inside Rust debug output, see
[KI-310](#ki-310)). Natively the message is a byte or more of garbage:
`error[E1009]: ` and a control character. A failed `Tcp.connect` or a `panic`
does the same if a `try` ran earlier in the program. Without one, the
error is still a plain string and prints correctly.

`flux_report_panic` means to turn an error that isn't a string into one:

```c
if (!flux_is_string_val(msg)) {
    msg = flux_to_string(msg);
}
```

`flux_is_string_val` returns a Flux `Bool`, and `FLUX_FALSE` is 2, so the
condition never holds. The constructor is then read as if it were a string.
`flux_panic_exit` does the same when a run is recorded: it writes any heap value
to the tape as a string.

This also hides a flaky test. On `windows-latest`,
`native_http_serves_repeated_browser_style_connections` failed once and passed
on its retry (7198676c). Its program ended with an async error whose message
was garbage, so what went wrong isn't known.

### KI-310 — On the VM, an async failure that nothing catches prints the compiler's own form of the error

**Severity:** Low (the message is there, inside Rust debug output) · **Area:** VM, async errors (`src/vm/core_dispatch.rs`, `"AsyncError: {:?}"`) · **Verified:** 2026-12-23 (`fix/ki193`) · **From:** fixing [KI-193](known_issues_resolved.md#ki-193)

The program in [KI-311](#ki-311) stops natively with `error[E1009]: boom`. The
VM prints:

```
error[E1009]: AsyncError: Adt(AdtValue { constructor: "Panicked", fields: One(String("boom")) })
```

`src/vm/debug/mod.rs` looks for the `AsyncError: ` prefix, so a fix has to
change both.

### KI-306 — The inliner copies a `let` that builds a string into each of its uses

**Severity:** Medium (the program does the work again at each use; its result is right) · **Area:** Core, `inline_lets` (`src/core/passes/inliner.rs`) · **Verified:** 2026-12-21 (`main` at `4dc73690` and `feat/typed-core-p1`, `--dump-core`) · **From:** the metrics step of `cargo xtask verify typed-core-p1`

```flux
fn size(s: String) -> Int { string_length(s) }

fn main() with IO {
    let i = 4
    let label = "item-#{i}"
    print(size(label) + size(label))
}
```

`--dump-core` has two `Interpolate`s, so the string is built twice, with and
without `-O`.

**Cause.** `inline_lets` copies a pure right-hand side of at most
`INLINE_THRESHOLD` (10) nodes into every use, however many there are. Size
stands for cost there, but `Interpolate` allocates and takes time that grows
with its parts. `is_pure` says only that repeating it is safe.

Proposal 0213's Phase 1 exposes one more case. In
`tests/parity/collection_alloc_recycle.flx`, `"item-#{i}-#{i * 31}"` was kept
while its `*` was the generic `Mul`, which isn't pure. Interpolated parts have
types since KI-302's fix, so it is `IMul`, and the string is now built twice.

**Likely fix:** copy a right-hand side with several uses only when it is cheap
as well as small, so an operation that allocates or loops is never copied.

### KI-303 — With `-O`, the message for a wrong argument doesn't name the function when the call is inlined

**Severity:** Low (the error is right and in the right place; its message says less) · **Area:** source-level inlining (`type_informed_fold`, `src/ast/type_informed_fold.rs`), which runs before the inference that reports type errors · **Verified:** 2026-12-21 (`feat/typed-core-p1` on the VM and natively, and on the VM a build from before its first commit) · **From:** proposal 0213's Phase 1, where KI-302's fixture printed two messages in `parity-check --ways vm,vm_opt`

```flux
fn inc(n: Int) -> Int { n + 1 }

fn main() with IO {
    print(inc("a"))
}
```

Without `-O` the E300 says `I found the wrong type in the 1st argument to
inc` and shows the declaration of `inc`. With `-O` it says `to this
function` and shows only the call.

The inliner replaces `inc` at the call with a lambda of its body, and the
type errors come from inferring the rewritten program, where the call's
function has no name. A function that isn't inlined, such as a recursive one,
keeps its name. Likely fix: report the errors of the inference that runs
before the inliner.

A return mismatch is reported twice with `-O`: once for the function, and
once for its inlined copy at each call, as `The body of \`lambda\``. Found
2026-12-22 by `return_type_head_mismatch_ki308.flx`, whose `main` no longer
calls the functions it refuses.

### KI-301 — `async_replay_opens_no_sockets` fails now and then: the recording can't listen on its port

**Severity:** Low (one test fails now and then, and passes rerun) · **Area:** tests, `assert_tcp_replays_without_sockets` in `tests/replay/replay_cli_tests.rs`; the cause isn't found · **Verified:** 2026-12-20 (`feat/typed-core`) · **From:** `cargo xtask verify typed-core-p0b`

`replay_cli_tests::async_replay_opens_no_sockets` records `async_tcp.flx`,
which listens on a port from `free_port()`. Now and then the recording stops
at once with `listen failed: Address already in use (os error 48)`, so the
assertion on its exit code fails. It failed in `verify typed-core-p0b`'s
suite, under `cargo test`, and once in 20 runs of
`cargo test --all-features --test replay` after KI-300's fix. Both failures
were this test on the VM; its native twin and
`each_async_fixture_replays_on_the_vm`, which records the same program, did
not fail. The second failure's output wasn't kept.

What has been ruled out:
- two calls in one process getting the same port: KI-300, fixed before the
  second failure;
- an outgoing connection taking the port: macOS's ephemeral range here is
  49152–65535, and test ports are 20000–29999;
- a closing connection still holding the port: `mio` binds with
  `SO_REUSEADDR` on Unix.

Another process listening in 20000–29999 at that moment, such as a second
test run on the same machine, would explain it, as KI-141 allowed.

### KI-298 — Natively, the value `main` returns is never released

**Severity:** Low (one value leaks at exit; the answers are right) · **Area:** native code for `main`'s result; the cause isn't traced · **Verified:** 2026-12-20 (`main` at cdf2826e through `bench_fasta.flx`, and `feat/typed-core`) · **From:** heap parity in `cargo xtask verify`, which found the fasta fixture failing on `main`

```flux
fn half(x: Float) -> Float { x / 2.0 }

fn main() with IO {
    print(1)
    half(3.0)
}
```

Both backends print 1. Built with `--native --leak-check`, the program
reports one block live at exit, a Float allocated at `main` (line 5,
`half(3.0)`). Printed instead, as `print(half(3.0))`, the value is released
and nothing leaks. A `main` that ends with a call returning a two-element
list leaks both cells.

The fasta parity fixture, `bench_fasta.flx`, ends its `main` with
`random(…)`, which returns the last seed. So one Float allocated in
`next_seed` is live at exit, and the fixture's `llvm_heap` way allows that one
block under this KI.

### KI-297 — On the VM, a function with no annotations checks its arguments' types on entry only when compiled without the cache

**Severity:** Low (only a program that already fails at run time fails differently) · **Area:** VM function contracts (`compile_function_statement`, `src/compiler/statement.rs`) under the module cache; the cause isn't traced · **Verified:** 2026-12-20 (`main` at cdf2826e, and `feat/typed-core`) · **From:** proposal 0213's Phase 0, where `cargo xtask verify` found the KI-090 fixture failing differently on `vm` and `vm_cached`

```flux
fn twice(f, x) {
    f(f(x)) + 0
}

fn dbl<a: Num>(x: a) -> a {
    x + x
}

fn main() with IO {
    print(twice(dbl, 2))
}
```

This is KI-090's program with `twice` left unannotated. With `--no-cache` the
VM stops at the call to `twice` with `error[E1004]`, expected `(Int) -> Int`;
with the cache, first run included, it stops inside `twice` with `error[E1000]`,
wrong number of arguments, want=2, got=1. Both are KI-090; only where it is
caught differs.

A function with no annotations takes its runtime contract from the types its
CFG function records (`runtime_contract_from_ir_function`). The uncached build
gets one for `twice`; the cached build, which compiles module by module, checks
nothing on entry. A function whose types are a variable gets no contract either
way, which is why the two agreed on the generic `twice` until Phase 0 recorded
a specialised function's types as its instantiation's.

That program was KI-090's fixture. KI-090 is fixed since, so it prints `8`
with and without the cache. The difference is still there for
[KI-327](known_issues_resolved.md#ki-327): a class method passed to a function that takes
`(Int) -> String` fails at the call without the cache, and inside the function
with it.

### KI-296 — On the VM, a run with a cached stdlib and one without show different stack traces and reference counts

**Severity:** Low (what a stack trace and the debugger show; no program prints differently) · **Area:** VM entry function and module loading under `--no-cache` (`bytecode`, `src/compiler/mod.rs`) · **Verified:** 2026-12-20 (`feat/typed-core`) · **From:** proposal 0213's Phase 0, running the suite with `FLUX_VERIFY_EACH=1`, which turns the cache off

```flux
fn f(x: Int) -> Int { 10 / x }

fn main() with IO {
    print(f(0))
}
```

The stack trace of this division by zero ends `at <entry>` on a default run
and `at <main>` with `--no-cache`. The uncached path builds the entry function
with `Compiler::bytecode`, which names it `<main>` (`src/compiler/mod.rs`); the
cached path's entry has no name, and the trace falls back to `<entry>`
(`src/vm/trace.rs`).

In the debugger, `tests/debug/vm/refs.flx` stopped at line 6 shows `pair.1`,
the literal `"pair"`, with 2 references cached and 3 uncached. The extra
reference isn't traced.

Uncached runs also load the stdlib under bare module names (`Add`, not
`Flow.Add`), which may be the common cause. The VM debugger's
snapshot tests record the cached run, so their runner keeps the cache on
(`NO_VERIFY_EACH`).

### KI-294 — On the VM, a program with nested closures runs a different number of instructions from run to run

**Severity:** Medium (verify's metrics step fails with nothing changed) · **Area:** the VM's run counts (`instructions_executed`, `src/vm/dispatch.rs`); the cause isn't traced · **Verified:** 2026-12-19 (72ce8945) · **From:** Phase 6 of the benchmark roadmap, where `cargo xtask verify p6-inject --base p6-base --only parity,metrics` failed on two runs of the same tree

```flux
fn fold_int(lo: Int, hi: Int, acc: Int, f: (Int, Int) -> Int) -> Int {
    if lo > hi { acc } else { fold_int(lo + 1, hi, f(lo, acc), f) }
}

fn fold_while(lo: Int, hi: Int, acc: Int, f: (Int, Int) -> Option<Int>) -> Int {
    if lo > hi { acc } else {
        match f(lo, acc) {
            Some(next) -> fold_while(lo + 1, hi, next, f),
            None -> acc,
        }
    }
}

fn pyth(n: Int) -> Int {
    fold_int(1, n / 3, 0, \(x, xcount) -> {
        let xx = x * x
        fold_int(x + 1, n / 2, xcount, \(y, ycount) -> {
            let yy = y * y
            fold_while(y + 1, n / 2, ycount, \(z, zcount) -> {
                let zz = z * z
                if xx + yy == zz { Some(zcount + 1) }
                else if xx + yy >= zz && x + y + z <= n { Some(zcount) }
                else { None }
            })
        })
    })
}

fn main() with IO {
    print(pyth(12))
}
```

It prints 1 every time. Run 20 times with `flux program.flx --metrics m.tsv`,
`vm_instructions` is 2710 in 18 runs and 2714 in 2. With `pyth(100)` it is
167472 or 167505. `tests/parity/bench_pyth.flx`, which runs both and leaves
the folds unannotated, gave 172534 or 172571 on `vm`, and four values from
172550 to 172587 on `vm_opt`, with and without `--no-cache`. `vm_allocs`,
`bytecode_bytes`, `core_size` and the `aether_*` counts are the same on
every run, and so are the `--dump-core -O` and `--dump-cfg -O` output. An
empty program and one fold with a single closure over 1..1000 give the same
count every time.

So the program compiles the same way and the VM runs more instructions on
some runs. The counter is one increment per dispatched instruction, so some
path the VM takes depends on something other than the program: an address,
a hash order, or the time. Which one isn't known.

verify's metrics step judges `vm_instructions` exactly (0190 §12), so a run
that gets the other value fails it on `bench_pyth.flx` with nothing changed,
as [KI-212](#ki-212) does for async programs. Pass such a run with
`--accept-metrics` after checking that the only worse count is this one.

### KI-293 — Natively, joining many outstanding tasks takes time quadratic in their number

**Severity:** Medium (the answers are right; 16,000 tasks take 7.9 s) · **Area:** native task runtime (`runtime/c/tasks.c`) · **Verified:** 2026-12-19 (3485f881), macOS arm64 only · **From:** the fan-out benchmark's prototype (Phase 5)

```flux
import Flow.Task as Task

fn job(i: Int) -> Int { i * 2 }

fn spawn_all(i: Int, n: Int, acc: List<Task<Int>>) -> List<Task<Int>> {
    if i > n { acc } else { spawn_all(i + 1, n, [Task.spawn(fn() { job(i) }) | acc]) }
}

fn join_all(ts: List<Task<Int>>, sum: Int) -> Int {
    match ts {
        [t | rest] -> join_all(rest, sum + Task.blocking_join(t)),
        [] -> sum
    }
}

fn main() with IO {
    print(join_all(spawn_all(1, 16000, []), 0))
}
```

Both backends print the same sum. With each task looping 200 times, native
runs take 0.02, 0.11, 0.46, 1.92 and 7.94 s for 1,000, 2,000, 4,000, 8,000
and 16,000 tasks: four times as long for each doubling. The VM takes 0.83,
1.14 and 2.31 s for 5,000, 10,000 and 20,000. Spawning each task and joining
it at once is linear natively: 16,000 take 0.22 s.

`flux_task_spawn` starts a pthread for every task, where the VM runs tasks on
a pool of worker threads. `flux_task_blocking_join` calls `pthread_join` on a
thread that has usually already exited, and a sample of the 20,000-task run
has `_pthread_join` at the top of the stack almost all the time. So the cost
of one join seems to grow with the number of exited threads not yet joined.
That is a guess about macOS's libpthread, not read in its source. Linux and
Windows weren't measured. The task registry is a linked list, and
`flux_task_lookup` and `flux_task_free_slot` walk it, but with the newest
task joined first, as here, that walk stops at the head.

### KI-292 — Natively, under `run_async_with_workers`, a forked fiber still running when the root returns leaks

**Severity:** Medium (a fixed number of blocks per run; the answers are right) · **Area:** native async scheduler, teardown of a run; the cause isn't traced · **Verified:** 2026-12-19 (3485f881), `--native --debug-heap --leak-check` · **From:** the chameneos benchmark's prototype (Phase 5)

```flux
import Flow.Async exposing (..)
import Flow.Channel as Channel

fn child(done: Channel<Int>) -> Int with Async {
    Channel.send(done, 1)
    0
}

fn body() -> Int with Async {
    let done = Channel.make(1)
    fn run() -> Int with Async { child(done) }
    fn inner(s: Scope) -> Int with Async {
        fork(s, run)
        match Channel.recv(done) { Some(v) -> v, None -> 0 }
    }
    scope(inner)
}

fn main() with IO {
    print(run_async_with_workers(1, body))
}
```

Both backends print 1. Natively, `--leak-check` reports 8 blocks live at exit,
the first effect handlers allocated at `main`, then closures from
`fiber_run_async_with_prim`. With `run_async(body)` nothing leaks;
`run_async_with_workers(2, body)` leaks the same 8. Two `yield_now()`
calls after the `recv`, which let `child` return before the root does, stop
the leak. So it seems a fiber the run's teardown finds unfinished isn't freed.
In the chameneos prototype, two `run_async` calls whose fibers were still
running leaked too (12 blocks); a program with two `run_async` calls and no
`fork` doesn't leak.

### KI-291 — A lambda that calls a function declared `with Async` is refused: E400, missing `AsyncFail`

**Severity:** Medium (a valid program is refused; a nested named function works) · **Area:** effect inference for lambdas, the Async effect alias (`check_contract_effect_row`, `src/compiler/expression.rs`); the cause isn't traced · **Verified:** 2026-12-19 (3485f881), on the VM and natively · **From:** the ping-pong benchmark's prototype (Phase 5)

```flux
import Flow.Async exposing (..)

fn work(x: Int) -> Int with Async { yield_now(); x + 1 }

fn body() -> Int with Async {
    let k = 5
    let f = fn() { work(k) }
    f()
}

fn main() with IO {
    print(run_async(body))
}
```

```text
error[E400]: Missing Ambient Effect
Call to `work` requires effect `AsyncFail` in this function signature.
```

The same lambda passed straight to `both` or `run_async` is refused the same
way. A lambda that calls `yield_now()` itself, not through `work`, compiles,
and so does a nested `fn left() -> Int with Async { work(k) }` that captures
`k`. `Async` is an alias for `<Suspend | Fork | GetContext | AsyncFail>`
(KI-094's entry tells how such an alias was left unexpanded once), so the
lambda's inferred row likely misses the alias's expansion at some step; not
traced.

### KI-290 — Natively, a top-level `let` whose value is computed is computed again at each use, and each result leaks

**Severity:** Medium (memory grows with each use; the answers are right) · **Area:** native lowering of a zero-argument top-level definition (`def x = …` in Core); the cause isn't traced · **Verified:** 2026-12-19 (69aaadeb) · **From:** the fasta benchmark (Phase 4b), whose peak memory grew with its size

```flux
import Flow.String as String

let base = "GGCCGGGCGC"

let twice = base + base

fn walk(i: Int, acc: Int) -> Int {
    if i == 0 { acc } else { walk(i - 1, acc + String.string_len(twice)) }
}

fn main() with IO {
    print(walk(1000, 0))
}
```

Both backends print 20000. Built with `--native --leak-check`, the program
reports 1,000 leaked Strings of 32 bytes, each allocated in `walk` at
`glob3.flx:5:13`, the `base + base` of `twice`'s definition, and
`FLUX_HEAP_STATS` shows
`allocs=1005 frees=5 live=1000`. Core has `def twice = Add(base, base)`, so
each read of `twice` runs the concatenation again, and nothing releases the
result. With `base` 287 characters long, a million reads peak at 629 MiB
natively; the VM stays at 18 MiB.

A top-level list of constructors leaks the same way. Knights' `moves` is
eight `Move`s in a list, and the knights parity fixture,
`bench_knights.flx`, built with `--native --leak-check`, ends with 9,744
blocks live, all allocated at `moves`' definition: 609 reads of 16 blocks
each. Knights still peaks at only 1.7 MiB at its full size, because each
leaked copy is small. `FLUX_HEAP_STATS` shows `allocs=9941 frees=197`
(2026-12-20, `feat/typed-core`). The fixture's `llvm_heap` way allows those
9,744 blocks under this KI.

fasta now builds `alu + alu` once, in `main`, and passes it down.

### KI-289 — `string_slice` counts characters on the VM and bytes natively, and on the VM it copies the whole string

**Severity:** High (silent: the backends give different answers on non-ASCII text) · **Area:** the `StringSlice` and `Substring` primops: the VM's in `src/vm/core_dispatch.rs`, the C runtime's `flux_string_slice` in `runtime/c/string.c` · **Verified:** 2026-12-19 (69aaadeb) · **From:** writing the k-nucleotide benchmark (Phase 4b)

```flux
import Flow.String as String

fn main() with IO {
    print(String.string_len("héllo"))
    print(String.string_slice("héllo", 0, 2))
    print(String.string_slice("héllo", 2, 5))
}
```

Both backends print 6 for the length, the string's bytes. The VM then prints
`"hé"` and `"llo"`, taking the indices as characters. Natively the indices
are bytes, so it prints `"h\xC3"` and `"\xA9ll"`, which cut `é` in half. On
ASCII text the two agree.

The VM's slice also collects the whole string into a `Vec<char>` before it
takes the part asked for, so each call costs the string's length, wherever
the slice starts. A loop of one-character slices over a 160,000-character
string takes 8.8 s on the VM, and four times as long for twice the string.
Natively a slice copies only its own bytes. k-nucleotide slices every k-mer
out of its sequence, so its VM time is quadratic in the sequence's length.

Deciding the fix means choosing the unit: bytes, as `string_len` and the C
runtime use, or characters, as the VM's slice uses.

### KI-288 — With `-g` on the VM, a panic inside a lambda is reported at `<unknown>:0:1`

**Severity:** Low (the error's place only; the program stops as it should) · **Area:** how the VM's AST compiler calls `panic` (`src/compiler/`) · **Verified:** 2026-12-29 · **From:** proposal 0212 on the VM

```flux
fn apply(f, x) { f(x) }

fn main() with IO {
    print(apply(\(x) -> if x > 1 { panic("too big") } else { x }, 2))
}
```

With `-g` the VM prints `error[E1009]: panic: too big` at `<unknown>:0:1`, and
its stack trace starts `at Flow.Primops.panic`. Natively the error is placed at
the `panic` call, 4:36.

The AST compiler calls `panic` through the `Flow.Primops.panic` function. The
error is raised in that function's frame, which has no place. The CFG compiler
emits the primop where the call is, with its span.

Until 2026-12-29 the place was missing without `-g` too, because the AST compiler
compiled every function with a lambda
([KI-279](known_issues_resolved.md#ki-279)).
`tests/parity/closure_copied_lambda_panics.flx` covers the VM without `-g`.

### KI-283 — Natively, no function of the C runtime can be inlined into compiled Flux code

**Severity:** Low (native speed; the output is right) · **Area:** how native objects are compiled and linked (`src/llvm/pipeline.rs`), and the runtime's hot paths (`runtime/c/rc.c`, `effects.c`) · **Verified:** 2026-12-10, at 81efc69d with `-O` on an Apple M5 Pro (macOS arm64 only), by disassembly and timing · **From:** Perf Gaps task T18

The C runtime is compiled to machine code on its own, and so is every module,
so each runtime call stays a call:

```sh
cargo run --release --features llvm -- benchmarks/flux/rec_fib.flx --native -O --emit-binary -o /tmp/rec_fib
otool -tvV /tmp/rec_fib
```

`flux_rec_fib_fib` there holds 16 calls into the runtime, among them four to
`flux_drop`, two to `flux_dup` and two to `flux_yield_prompt`.

Link-time optimization (LTO) shows what inlining would gain. It was tried
through a `$CC` wrapper, with no change to Flux, on the 31 benchmarks at their
full sizes, against the build as it is (geomeans):

| | Time | Instructions |
|---|---|---|
| full LTO | 0.931× | 0.938× |
| ThinLTO | 0.944× | 0.948× |

Programs that install a handler at every call gain the most: rec_fib takes
0.81× the time. On countdown, rec_fib and nbody, leaving the `Flow.*` modules
out of LTO gives the same gain, so it comes from the runtime.

**Since 2026-12-27 a build can ask for ThinLTO**, with `--lto` or `lto = true` in a build
profile, on macOS with clang. The runtime is then compiled to bitcode too
(`RuntimeVariant::Lto`), and its functions are inlined into Flux code. In one run on a busy
machine, rec_fib took 0.84× the CPU time and ran 0.89× the instructions, and countdown ran
0.95× the instructions. No built-in profile turns it on. The parity way `llvm_lto` runs it.

This entry stays open for builds without `--lto`, and for Linux and Windows, where `--lto` gives
a warning and builds without it because it hasn't been checked there.

**Since 2026-12-29 the runtime itself is compiled as one file**, `runtime/c/runtime.c`, in every build,
so its functions are inlined into each other. That needs no `--lto` and works with any C
compiler. Runtime calls from Flux code still stay calls. Cycles with `-O`, against the same
files compiled apart, each averaged over 6 random orders of the runtime's functions
(macOS arm64 only):

| | Cycles | Instructions |
|---|---|---|
| qsort | 0.678× | 0.846× |
| fannkuch_redux | 0.710× | 0.822× |
| parsing_dollars | 0.794× | 0.971× |
| rec_fib | 0.982× | 0.995× |
| rec_tak | 0.981× | 0.995× |
| 47 benchmarks, geomean | 0.956× | 0.981× |

The slowest, nbody, takes 1.004×. The order of the functions alone moves some programs by more
than 5%, so one build against another says little about a small difference. With
`flux_gc_alloc_filled` inlined too, rec_fib and rec_tak took 6 to 8% more cycles on average, so
it is kept a call.

**Measured again on 2026-12-30** (690c6c84, macOS arm64), `--lto` gains little over that runtime.
The 67 benchmark programs at full size print the same with and without it. Against `-O` alone:

| | Instructions | Cycles |
|---|---|---|
| fannkuch_redux | 0.879× | 0.918× |
| qsort | 0.891× | 0.962× |
| rec_fib | 0.931× | 0.902× |
| binarytrees | 1.048× | 1.011× |
| product_early | 1.332× | 1.029× |
| 67 programs, geomean | 0.988× | 0.980× |

The machine was busy, so the cycles are less certain than the instructions. product_early loses
because LLVM inlines the code of a `perform` into `product`, which runs it once in 1,000 calls:
every call then saves twice as many registers. A rebuild after an edit takes 1.3 to 2.2× as long
(0.33 s against 0.71 s for a one-line program), and the linker's own cache (`-cache_path_lto`) made
it no faster. So `--lto` stays something a build asks for, and no built-in profile turns it on.

fannkuch_redux gains because `flux_array_get_or` is inlined into its caller.

**Since 2026-12-31 every native build reads arrays in place**, as it does `dup` and `drop`, with no
`--lto`. `Array.get_or` and `Array.length` were two calls: one to the library's one-line function
and one from there to the runtime. Now the caller holds the read, and calls the runtime only for
an index outside the array, an index too big for 63 bits, or a value that isn't an array.
`Array.get` still calls, since it has to build a `Some`. With `-O`, against the compiler without
the change, on the same 67 programs and with the same output (macOS arm64, on a busy machine):

| | Instructions | Cycles |
|---|---|---|
| spectral_norm | 0.798× | 0.801× |
| fannkuch_redux | 0.835× | 0.800× |
| qsort | 0.837× | 0.826× |
| fasta, the worst | 1.004× | 1.013× |
| 67 programs, geomean | 0.989× | 0.985× |

The `--lto` figures above are from before this change.

What stood in the way, and what was done:

- **Error locations.** 10 of the 270 native fixtures in `tests/parity` reported a
  runtime error at the wrong line, for two reasons. The line tables are in objects the linker
  makes and then deletes, so they are now kept, in the cache (`-object_path_lto`). And the
  runtime was compiled with DWARF 5 where Flux emits DWARF 4. The linker used 5 for the
  whole program, and the trace then lost the names and folders of its frames. The bitcode
  runtime is compiled with DWARF 4.
- **Linking.** Full LTO fails to link 21 of those fixtures, and binarytrees and
  deriv, because a runtime function is "referenced but missing in compiled
  objects". ThinLTO links them all, so it is the only kind `--lto` offers.
- **The CPU attribute.** Flux's IR functions had no `target-cpu`, and clang
  gives the runtime's `apple-m1`, so LLVM refused to inline one into the other. An `--lto`
  build puts clang's own attributes on them.
- **`owner_heap`** (`runtime/c/rc.c`) read `flux_heap_owner` in assembly
  without declaring the read. With the whole program in view, LLVM could have dropped or
  moved the writes to it. The read is now declared, and the runtime's code is the same.
- **Stack depth.** Inlining makes some frames bigger, so recursion that isn't in tail position
  overflows sooner ([KI-030](#ki-030)). Building a list with
  `[n | build(n - 1)]` reaches about 1.05 million calls with `--lto` and 2.1 million with `-O`
  alone. The VM stops before both. This is accepted and not changed.
- **binarytrees** ran 5% more instructions with either kind when LTO was first tried, and still
  does. The cause isn't traced.

`-mcpu` isn't part of this. Apple's `cc` already targets `apple-m1`, and
`-mcpu=native` changed no Flux or runtime function in the 31 programs.

### KI-282 — Natively, a lambda given to `map` leaks one closure per call when the program imports `Flow.List`

**Severity:** Medium (a leak that grows with the number of calls; the output is right) · **Area:** native reference counting for a prelude name that is also imported; the cause isn't traced · **Verified:** 2026-12-10, at 66d1f4d1, with `parity-check --ways vm,llvm_heap` · **From:** [KI-250](known_issues_resolved.md#ki-250)'s examples

```flux
import Flow.List as List

fn lambda(xs: List<Int>, n: Int) -> List<Int> { map(xs, \(x) -> x + n) }

fn turn(k: Int, acc: Int) -> Int {
    if k == 0 { acc } else { turn(k - 1, acc + len(lambda([1, 2], k))) }
}

fn main() with IO { print(turn(100, 0)) }
```

`llvm_heap` reports 100 blocks live at exit, each a closure of 32 bytes
allocated in `lambda`. Nothing leaks without the import, with `List.map` in
place of `map`, or with a higher-order function the program defines itself.

[KI-130](known_issues_resolved.md#ki-130) was the opposite case: there the call through the alias
leaked. The leak is older than KI-250's fix, which changed no native code.

### KI-280 — A match that misses a case is accepted when the case is inside a recursive type, or when a pattern has `...` or a Float

**Severity:** High (native gives a silent wrong answer) · **Area:** the exhaustiveness check (`src/ast/type_infer/pattern_coverage.rs`, `pattern_coverage_adapter.rs`) · **Verified:** 2026-12-10, at 66d1f4d1, on the VM and native, with and without `-O` · **From:** the audit for [KI-250](known_issues_resolved.md#ki-250)

```flux
data L { End, Link(Int, L) }

fn first(l: L) -> Int {
    match l { End -> 0, Link(n, End) -> n }
}

fn main() with IO { print(first(Link(1, Link(2, End)))) }
```

No arm matches `Link(_, Link(_, _))`, so this should be E015. It compiles.
Native prints 1. The VM panics with E1009, "entered unreachable CFG block",
and with `-O` it prints `None`, which isn't an `Int`.

There are three ways in:

- **A recursive type.** The check unfolds a type once. The second time it
  meets `L`, in `Link`'s field, it treats it as a type whose constructors it
  doesn't know, and `missing_witnesses_opaque` then reports nothing missing.
- **A pattern with `...`.** `Circle { r, ... }` becomes a wildcard, so it
  counts as covering `Rect` too (`named_ctor_pat`).
- **A Float literal.** `match x { 1.5 -> 1 }` is accepted, because `lit_pat`
  turns a literal it doesn't know into a wildcard. The same match on an `Int`
  is E015.

The last two also compile, print a wrong value natively, and fail at run time
on the VM with E1009, or E1004 with `-O`.

The recursive case gives a false warning as well. Here the second
arm is reported as a Redundant Match Arm, though only it matches
`Add(Val(1), Var(2))`:

```flux
data Expr { Var(Int), Val(Int), Add(Expr, Expr) }

fn g(e: Expr) -> Int {
    match e {
        Add(_, Val(_)) -> 1,
        Add(Val(_), _) -> 2,
        _ -> 3,
    }
}
```

`specialize_tys` gives such a constructor no field types, while its pattern
still adds its fields as columns, so the two no longer line up.

Until this is fixed, end a match on one of these with a `_` arm.

### KI-269 — A destructured pair stays alive until its last field is read, so an array taken out of it is copied at its next change

**Severity:** Low (a program does more work, and a helper function avoids it) · **Area:** Aether's drop placement for a matched value's fields; seen natively (`plan_expr`, `src/aether/insert.rs`) · **Verified:** 2026-12-10, at 4ef8fc03, natively with `--debug-heap` and `FLUX_HEAP_STATS=1` · **From:** Perf Gaps task T15, qsort's first in-place version

```flux
import Flow.Array as Array

fn step<a>(xs: Array<a>, v: a, i: Int) -> (Array<a>, Int) {
    (Array.update(xs, i % 100, v), i)
}

fn turns(n: Int, xs: Array<Int>) -> Array<Int> {
    if n == 0 { xs } else {
        let (ys, mid) = step(xs, n, n)
        let zs = Array.update(ys, 0, n)
        turns(mid - 1, zs)
    }
}

fn main() with IO {
    print(Array.sum(turns(1000, Array.range(0, 100))))
}
```

`mid` is read after `ys` is handed on. Until then the pair is alive and holds
its own reference to `ys`, so the second `update` sees a shared array and
copies it. Handing both fields to a helper at once lets the pair go first:

```flux
        let (ys, mid) = step(xs, n, n)
        next(ys, mid)                    // turns(mid - 1, Array.update(ys, 0, mid))
```

| Per 1,000 turns, 100 elements | Allocations | Bytes |
|---|---:|---:|
| `mid` read after the update | 2,000 | 840,000 |
| both fields handed to a helper | 1,000 | 24,000 |

The 1,000 allocations left are the pairs. In qsort this copied about one
array for every second partition, so `benchmarks/flux/qsort.flx` uses the
helper (`qsort_sides`). A fix would take every field out of a pair that isn't
used again when it is matched, and release the pair there.

### KI-268 — On the VM, a recursion that isn't a loop takes time that grows with the square of its list's or array's length, because each call checks every element

**Severity:** Medium (silent, and only slow; a generic signature avoids it) · **Area:** the VM's runtime contract checks (`RuntimeType::matches_value`, `src/runtime/runtime_type.rs`) · **Verified:** 2026-12-29, on top of 3e02beba, with a `profiling` build and no cache · **From:** Perf Gaps task T15

```flux
fn build<a>(n: Int, acc: List<a>, x: a) -> List<a> {
    if n == 0 { acc } else { build(n - 1, [x | acc], x) }
}

fn size(xs: List<Int>) -> Int {
    match xs { [_ | rest] -> 1 + size(rest), _ -> 0 }
}

fn main() with IO { print(size(build(32000, [], 1))) }
```

| Elements | `size` over `List<Int>` | The same over `List<a>` |
|---:|---:|---:|
| 8,000 | 0.23 s | 0.16 s |
| 16,000 | 0.44 s | 0.16 s |
| 32,000 | 1.34 s | 0.18 s |

A function whose parameter or result is a `List<Int>` or an `Array<Int>`,
declared or inferred, has the value checked at each call and return, and
`matches_value` walks all of it. A type parameter has nothing to check, so the
generic recursion is linear. Natively there is no such check.

A function that calls itself in tail position is no longer affected. Since
[KI-278](known_issues_resolved.md#ki-278) a turn doesn't check its arguments
again. Filling an `Array<Int>` of 32,000 elements in place, this entry's first
example, went from 3.5 s to 0.18 s. What is left is a call that isn't in tail
position, like `size`'s, and a loop made of two functions that call each other
or that calls a helper with the whole list.

Since proposal 0213's Phase 2 (2026-12-23) inference finds the element type of
more recursive functions over lists, where it used to leave a variable, so more
of them have this check. A program can also be fast from the cache and slow
without it: before KI-278's fix, `benchmarks/flux/lookup.flx` took 2.5 s from
the cache and hadn't finished after nine minutes without it. Why the two
differ hasn't been looked into.

Checking less, for example only the outer constructor, also changes what the
VM catches at run time when a value's type is wrong, so it is a decision to
make and not only a speed fix.

### KI-266 — A value holding a NaN can equal itself, depending on the backend and on sharing

**Severity:** High (silent: `==` gives different answers for the same values) · **Area:** structural equality, `flux_rt_eq` natively (`runtime/c/flux_rt.c`); the VM's list and tuple equality · **Verified:** 2026-12-26 (7ca1e5fe, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** Perf Gaps task T14, writing proposal 0210 S2's fixture

```flux
data Vec { Vec(Float, Float) } deriving (Eq)

fn main() with IO {
    let nan = 0.0 / 0.0
    let v = Vec(nan, 1.0)
    print(v == v)
    print([nan] == [nan])
    let xs = [nan]
    print(xs == xs)
    print((nan, 1) == (nan, 1))
    let t = (nan, 1)
    print(t == t)
    print(nan == nan)
}
```

| | `v == v` | `[nan] == [nan]` | `xs == xs` | `(nan, 1) == (nan, 1)` | `t == t` | `nan == nan` |
|:---|:---|:---|:---|:---|:---|:---|
| VM | false | false | true | false | true | false |
| native | true | false | false | false | false | false |
| native `-O` | true | true | true | true | true | false |

A NaN is unequal to itself, so a value that holds one should be too, as the
last column is everywhere. `flux_rt_eq` returns true at once when its two
words are equal, which they are for one cell compared with itself, or for
two values `-O` made into one shared object. The VM's list and tuple
equality appear to take the same shortcut, while its derived `Eq` on a
constructor compares the fields. A fix decides one rule for both backends.
For IEEE equality, the shortcut stays only for immediates and strings, so a
structure is walked even when compared with itself. Fixture:
`tests/parity/adt_nan_self_equality_ki266.flx`.

### KI-264 — A thunk passed to `try_catch` that performs an effect handled outside it fails on both backends when the clause is not tail-resumptive

**Severity:** Medium (a loud failure; a tail-resumptive clause, or a handle inside the thunk, works) · **Area:** `flux_try` (`runtime/c/flux_rt.c`) natively, the VM's try boundary · **Verified:** 2026-12-08, at 4ae9a52f, without `-O`, on the VM and natively · **From:** Perf Gaps task T8, auditing the callees of a yield check (KI-259)

```flux
import Flow.Assert as Assert

effect Ask {
    ask : (Int) -> Int
}

fn thunk() -> String with Ask {
    to_string(perform Ask.ask(1) + 1)
}

fn body() -> (String, String) with Ask {
    Assert.try_catch(thunk)
}

fn main() with IO {
    let r = body() handle Ask { ask(resume, x) -> match resume(x * 40) { (t, v) -> (t, v + "!") } }
    match r {
        (tag, v) -> print(tag + " " + v)
    }
}
```

It should print `ok 41!`. The VM panics, `index out of bounds: the len is
848 but the index is 56492053` at `src/vm/mod.rs:740`. Natively it stops
with `E1009 Cannot add None and String values` in the clause. With the
clause `resume(x * 40)`, which runs in place, both print `ok 41`. A lambda
can't perform an effect handled outside it (E400), so the thunk has to be a
named function.

The perform yields out of `flux_try`, and the continuation it captures ends
at the try: the frames between the perform and the try are kept, and the
try itself is not. When the clause resumes, the thunk's rest runs and its
value has nowhere to go. KI-259's fix made `flux_try` give back the
sentinel when its thunk yields, not an `("ok", 10)` tuple, so its caller
takes the yield path as it did when it read the flag. That keeps the
failure as it was, and does not fix it. A fix needs the try to be a frame
the continuation keeps, as a prompt is, or the type checker to refuse an
effect that escapes `try_catch`'s thunk. Examples: `.verify/ki264/`.

### KI-263 — Natively, `flux_call_closure`'s over-application path calls the sentinel when its first call yields

**Severity:** Low (a crash, reached only when the runtime calls a closure with more arguments than its arity) · **Area:** the over-application path of `flux_call_closure` (`emit_call_closure`, `src/llvm/codegen/closure.rs`) · **Verified:** 2026-12-08, at 4ae9a52f, by reading the code · **From:** Perf Gaps task T8, auditing the callees of a yield check (KI-259)

When `flux_call_closure` gets more arguments than the closure's remaining
arity, it calls the closure with the first ones and then calls the result
with the rest (the `over` block). If the first call yields, its result is
`FLUX_YIELD_SENTINEL`, and the second call treats 10 as a closure. Compiled
code doesn't reach this path: its calls of a closure value go through
`flux_call_closure_exact`, which rejects a mismatched count. The runtime's
calls through `flux_call_closure_c` can. No program is known to reach it.
The fix is a test of the first call's result, which gives back the sentinel
as it is.

### KI-260 — A clause whose last act, on some branch, performs another effect is classed `LastAct`, so every perform to it yields to the prompt

**Severity:** Low (a clause that could run in place goes through the prompt; rewriting it is a workaround when the other effect never resumes) · **Area:** the handle's classification (`src/aether/tail_resumptive.rs`) · **Verified:** 2026-12-05, at aed4f4c7 with `-O` on an Apple M5 Pro; the code is unchanged at 589dadee · **From:** profiling the benchmark suite against Koka and OCaml 5 after Phase 2

```flux
fn fed(n: Int) -> Int with Emit, Stop {
    start() handle Read((0, 0)) {
        read(resume, s) -> match s {
            (i, j) -> if i > n { perform Stop.stop() } else {
                if j == 0 { resume(10, (i + 1, i + 1)) } else { resume(36, (i, j - 1)) }
            }
        }
    }
}
```

This is from `benchmarks/flux/parsing_dollars.flx`. One branch of the
clause resumes as its last act; the other performs `Stop`, which a handler
outside catches without resuming. Because that branch doesn't end in a
`resume`, the handle is classed `LastAct` (`classify` in
`src/aether/tail_resumptive.rs`), not in place, and every `read` yields to
the prompt: native Flux takes 1214 ms and 35.92 G instructions, OCaml 5
402 ms and 4.83 G, Koka 253 ms and 8.37 G. Natively `flux_drop` takes 32%
of the samples, the allocator 27% and the closure calls 14%.

Written as `resume(perform Stop.stop(), s)`, the clause runs in place and
the program prints the same: 1.18 s becomes 0.405 s. The Koka port's
`read` is a `fun` operation, which is that form.

The rewrite means the same only because `Stop` never resumes. If it did,
the original gives its value back as the handle's result, and the rewrite
gives it to `read`'s caller. So the compiler can't rewrite it; to run such
a clause in place it needs a way for a branch without a `resume` to leave
the handle with a value, which KI-258's final yield would give.

### KI-252 — On Windows, VM HTTP server tests now and then get an empty response, or none, and pass on a retry

**Severity:** Medium (CI fails on a flaky test; the cause is unknown) · **Area:** VM HTTP server and TCP on Windows (`lib/Flow/Http.flx`, `src/runtime/async/backends/mio.rs`), or the tests (`tests/vm_runtime/vm_http_server.rs`) · **Verified:** 2026-12-06, from two Windows CI runs of the `bench/effects` pull request (348631a8 and e101b5ff); not reproduced on macOS, where all of `vm_http_server` passed 10 runs in 10 · **From:** that pull request's CI

Three tests failed once and passed on their retry, each on `windows-latest`:

- `empty_streaming_response_writes_only_terminator` (348631a8): the
  program printed nothing, so `stdout.contains("HTTP/1.1 204 No Content")`
  failed on `""`.
- `max_connections_backpressures_live_connections` (348631a8): the
  second connection's response, read with a 1000 ms timeout, didn't contain
  `second`.
- `handler_timeout_does_not_break_graceful_shutdown_drain` (e101b5ff): the
  program never finished and was killed at the test's limit, 120 s with
  CI's timeout scale of 2. The test's message names KI-141, the port race,
  but that is fixed, and a taken port fails at once rather than hanging.

In each the client got an empty response or none. Ubuntu and macOS passed
the same commits.

`max_connections_backpressures_live_connections` is the worst of them, and
`bench/effects` didn't cause it: `main` had failed the same way on 2026-11-09,
after pull request #75. It failed in 12 CI jobs from then to 2026-12-27, for
two reasons:

- On Windows, in 8 jobs, the second connection got an empty response. It
  passed on the retry each time. The cause is unknown.
- On macOS, in 4 jobs, the first connection was refused for 3 seconds, the
  test's limit. The test runs its program with `--no-cache`, so the standard
  library is compiled before the server starts, and a loaded runner needs
  about that long. Two of the four failed on the retry too. A longer limit
  that stops early when the program exits should fix this one.

CI skips that test on Windows and macOS until both are fixed
(`.config/nextest.toml`); Ubuntu runs it.

`handler_timeout_does_not_break_graceful_shutdown_drain` is ignored on
Windows until this is understood. `empty_streaming_response_writes_only_terminator`
still runs everywhere.

### KI-247 — A perform to a clause that runs in place costs about 340 instructions natively, where OCaml 5's costs about 136

**Severity:** Low (a constant cost on every perform) · **Area:** in-place clauses, both backends (`perform_in_place` and `flux_resume_in_place_state_entry` in `runtime/c/effects.c`, the clause's lowering in `src/lir/lower.rs`, `OpPerform` in `src/vm/dispatch.rs`) · **Verified:** 2026-12-04 (5e50ace0) · **From:** profiling the effects suite after KI-246's fix

```flux
effect State {
    get : () -> Int
    set : (Int) -> ()
}

fn countdown() -> Int with State {
    let i = perform State.get()
    if i == 0 { i } else {
        perform State.set(i - 1)
        countdown()
    }
}

fn main() with IO {
    print(countdown() handle State(20000000) {
        get(resume, s) -> resume(s, s),
        set(resume, x, s) -> resume((), x)
    })
}
```

This is `benchmarks/flux/countdown.flx`. Both clauses resume once, as their
last act, so the handle runs them in place (`InPlacePure`, proposal 0205):
no continuation is captured and nothing is allocated. Natively, built with
`-O`, the program still retires about 679 instructions a turn, 339 for each
of its two performs: 6.81 G at 10,000,000 turns and 13.60 G at 20,000,000.
The direct-style twin retires about 4 a turn. In the suite's full run it
takes 420 ms, against 486 ms for OCaml 5's port, which retires 5.43 G, about
136 instructions a perform. counter and iterator are the same shape and
cost the same.

A sample of the program natively puts 28% of its time in the generic
closure calls (`flux_call_closure`, `flux_call_closure_exact`), 22% in
`perform_in_place`, 23% in `flux_drop` and `flux_dup`, 6.5% in
`_tlv_get_addr` and 6% in `flux_perform`; the Flux code itself takes about
10%. Each perform:

- finds the entry (`evv_lookup`) and the clause in the handler's table of
  operations (`evv_clause_for`), and reads and dups the state;
- calls the clause through `flux_call_closure_c`, with a static `resume`
  closure as its first argument;
- the clause calls `resume(v, s)` through `flux_call_closure_exact`,
  `flux_call_closure_c` and `flux_call_closure`, which reach
  `flux_resume_in_place_state_entry`. It writes `s` into the handler's
  state cell and gives back `v`;
- `flux_drop` and `flux_dup` are called five or so times, on tagged
  integers and static closures, where they only return;
- `perform_in_place`, the resume entry and `flux_perform` each read the
  thread's context, which on macOS goes through `_tlv_get_addr`.

The debug heap counts 11 allocations at 1,000 turns and at 2,000.

On the VM a turn costs 24 Rust heap allocations (`vm_allocs`, 24,002,990 at
1,000,000 turns) and about 14,850 machine instructions, against about 2,700
for the twin. That isn't the in-place path: the VM's AST compiler compiles
the handle and gives a handle with a state no in-place kind, so each
perform captures (KI-248 has why).

Koka (`lib/std/core/hnd.kk` at `2d0d6f4851`) compiles a `fun` clause with
`clause-tail1`, which calls the operation under the handler's evidence
(`under1`) with no `resume` at all. Its compiler does that only for clauses
written `fun` or `val`; a `ctl` clause is never turned into one
(`src/Type/Infer.hs`). Flux finds the shape itself (`HandleKind::InPlace`,
`src/aether/tail_resumptive.rs`) but still passes and calls a `resume`.

**Partly fixed 2026-12-05 (5efa3eae), proposal 0207's S1.** Natively, a
clause of a handle that runs in place no longer calls its `resume`:
`resume(v)` is lowered as `v`, and `resume(v, s)` as a call of
`flux_in_place_set_state(s)`, which writes the cell
`flux_resume_in_place_state_entry` wrote, and `v`
(`lower_in_place_resume` in `src/lir/lower.rs`, the primop
`InPlaceSetState` in `src/core/mod.rs`, `runtime/c/effects.c`).
`flux_perform_direct`, which counted the calls of its identity `resume` and
reported E1200 when a clause made none, runs an in-place entry through
`perform_in_place` instead. With `-O` at the full sizes, countdown retires
11.08 G instructions (277 a perform, down from 339), counter 11.12 G,
iterator 11.58 G, each about 18% fewer; handler_sieve 22% fewer and
tree_explore 3.6% fewer. No other effects benchmark moves by more than
0.02%, and every one prints what it did. The VM is unchanged, since none
of its handles with a state runs in place. Open: proposal 0207's S2, the
runtime's own share of a perform.

**S2, 2026-12-07 (cee796e7, be775313, a9fdc730), Perf Gaps task T7.** After
KI-253's and KI-255's fixes countdown retired 9.18 G instructions with
`-O`, 229.5 a perform. Three changes to `perform_in_place` and
`flux_in_place_set_state` in `runtime/c/effects.c`, each measured alone:

- the runtime calls the clause's entry itself when the clause takes exactly
  the arguments it is given (`call_clause`), not through
  `flux_call_closure_c` and `flux_call_closure`: 210.5 a perform;
- the perform's copy and release of the state and the argument, and the
  clause's release of the state it replaces, skip an immediate and change a
  count one thread owns in place, as compiled code's `flux_dup_inline` and
  `flux_drop_inline` do; the entry's kind and the arity are read with a
  shift: 197.9. A first version that only skipped the call for an
  immediate made parsing_dollars, whose state is a tuple, 1.7% slower;
- `flux_perform` reads the thread's context once and hands it on, and
  `perform_in_place` has no stack protector: 178.0.

countdown retires 7.12 G, counter and iterator 22% fewer too, handler_sieve
26.5% fewer, parsing_dollars 11.9% and tree_explore 3.2%; rec_fib,
generator, resume_nontail and product_early move by under 0.05%. Every
program prints what it did. countdown's samples are now 56%
`perform_in_place`, 18% `ctx_here` (read by `flux_perform` and
`flux_in_place_set_state`), 9% `flux_in_place_set_state` and 8% `flux_perform`;
`flux_drop`, `flux_dup` and `flux_call_closure` are gone from them. Still
open: a perform costs more than OCaml 5's 136 and Koka's 85. The
trampoline's frame that every other closure call pays is KI-262.

### KI-240 — With `-g` on the VM, a handler clause that ends in a `match` binding a name fails after `resume`

**Severity:** Medium (loud, with a workaround) · **Area:** the VM's AST compiler (`compile_handle` in `src/compiler/expression.rs`); the cause isn't traced · **Verified:** 2026-12-29 · **From:** filing KI-239

```flux
effect Choose {
    choose : () -> Bool
}

fn only_choose() -> Int with Choose {
    if perform Choose.choose() { 1 } else { 2 }
}

fn main() with IO {
    let r = only_choose() handle Choose { choose(resume) -> match resume(true) { p -> p } }
    print(r)
}
```

It should print `1`, and does natively. With `-g` the VM stops with
`error[E1001]: Not A Function`, "Cannot call non-function value (got None)".

Until 2026-12-29 it did so without `-g` too. The mistake is in the VM's AST
compiler, which now compiles a function with a handler only with `-g`, or if
a `return` leaves the handled body ([KI-279](known_issues_resolved.md#ki-279)).
`tests/parity/effect_clause_ends_in_a_match_ki240.flx` covers the VM without
`-g`.

| The clause | VM, with `-g` |
|---|---|
| `match resume(true) { p -> p }` | `E1001` |
| `match resume(true) { p -> id_of(p) }` | `E1001` |
| `match (resume(true), 5) { (p, q) -> p + q }` | `E1001` |
| `match resume(true) { p -> p + 1 }` | right |
| `match resume(true) { 1 -> 10, _ -> 20 }` | right |
| `match 7 { p -> p }` | right |
| `resume(true) + 10`, `do { let r = resume(true); r }` | right |

What the `handle` surrounds makes no difference: a call, a tuple, `Some(…)` and a
list all fail with the first clause and work with `resume(true)`. Why reading the
bound name fails isn't known yet.

**Workaround:** bind the result with `let` in a `do` block.

This entry used to say that natively a `handle` around a tuple, a list or a
constructor crashed. Checked again on 2026-12-26, it doesn't.

### KI-239 — A call that performs an effect of the enclosing function is rejected with E400 inside a `handle` whose expression isn't a plain call, or is a call with arguments under a clause that performs

**Severity:** Medium (loud; moving the expression into a function works) · **Area:** the compiler's effect check (`src/compiler/expression.rs`), both backends · **Verified:** 2026-11-26 (a0efcf15, and `main` at 246f4814) · **From:** writing the tree_explore benchmark

```flux
effect Choose {
    choose : () -> Bool
}

effect St {
    get : () -> Int
}

fn pick() -> Int with Choose, St {
    if perform Choose.choose() { perform St.get() } else { 2 }
}

fn run() -> Int with St {
    (pick() + 1) handle Choose { choose(resume) -> resume(true) + resume(false) }
}

fn main() with IO {
    print(run() handle St { get(resume) -> resume(10) })
}
```

`run` declares `St` and the `handle` provides `Choose`, so `pick` has both,
and the program should print `14`. Both backends reject it: `error[E400]:
Missing Ambient Effect`, "Call to `pick` requires effect `St` in this
function signature", at `pick`.

| Handled expression (`.verify/ki239/`) | Result |
|---|---|
| `pick()` alone, or `one()` where `fn one() -> List<Int> with Choose, St { [pick()] }` | runs |
| `(pick() + 1)` | E400 |
| `[pick()]` | E400 |
| `[only_choose()]`, a call that needs `Choose` only | runs |

So the handled effect is available in the expression and the enclosing
function's are not, once the expression is more than a call. A tuple,
`(pick(), 0)`, compiles; natively it then crashes, which is
[KI-240](#ki-240).

A plain call fails too, once it has an argument and the clause performs
an effect of its own (found writing parsing_dollars, 2026-11-26, on
f485c6da):

```flux
fn go(a: Int) -> Int with Read, Emit, Stop { … }

fn run() -> Int with Emit, Stop {
    go(0) handle Read { read(resume) -> perform Stop.stop() }
}
```

| Handled call and clause (`.verify/ki239/`) | Result |
|---|---|
| `go(0)`, `perform Stop.stop()` (`12`) | E400, "Call to `go` requires effect `Emit`" |
| `go()`, `perform Stop.stop()` (`13`) | 7 |
| `go(0)`, `resume(3)` (`14`) | 3 |

On `main` at 246f4814, `13` is rejected too: a clause couldn't perform
before [KI-226](known_issues_resolved.md#ki-226) was fixed.

Not yet known: which path the expression takes. The message is the
compiler's check for a call (`Call to … requires effect …`, at
`src/compiler/expression.rs`, the row check in the named-call path), whose
`is_effect_available` doesn't find the enclosing function's effects.

Workaround: put the expression in a function of its own, with no
arguments, which the `handle` calls. tree_explore's `paths` does (`one`),
and parsing_dollars' `fed` (`start`).

### KI-232 — Natively, a loop that performs once per turn and works on its recursive call's result takes time that grows with the square of its turns

**Severity:** Medium (correct output; natively slower than the VM from a few thousand turns) · **Area:** native effects runtime, yield continuations (`runtime/c/effects.c`), tail calls (`src/lir/lower.rs`) · **Verified:** 2026-11-25 (43a73e46, and `main` at 246f4814; partly fixed at 37cce3c4) · **From:** sizing the countdown benchmark

```flux
effect Tick {
    tick : (Int) -> ()
}

fn countdown(i: Int) -> Int with Tick {
    if i == 0 { i } else {
        perform Tick.tick(i)
        countdown(i - 1)
    }
}

fn main() with IO {
    print(countdown(64000) handle Tick { tick(resume, x) -> resume(()) })
}
```

Both backends print `0`. Built with `--native -O --emit-binary`, with `n`
read from the command line:

| n | Native | Native peak RSS | VM |
|---:|---:|---:|---:|
| 16,000 | 0.82 s | 3.7 MiB | – |
| 32,000 | 3.55 s | 5.3 MiB | – |
| 64,000 | 15.3 s | 8.4 MiB | – |
| 128,000 | – | – | 0.14 s |

Natively, each doubling of `n` takes about four times as long, and memory
grows with `n`. The clause resumes as its last act, and the handler has no
state. effect-handlers-bench's countdown, a state handler read and written
once per turn, scales the same way (0.42 s at 8,000, 1.79 s at 16,000), so
it can't run natively at the suite's 200,000,000. Perhaps the recursive call
after the perform stops being a tail call: each turn would leave a pending
frame, `flux_yield_extend` folds them 8 at a time, and every later perform
would pass through the folds already made. Not confirmed in the code.
Related to [KI-231](known_issues_resolved.md#ki-231), which is about nested resumes that aren't
tail calls.

**Partly fixed 2026-11-25 (37cce3c4).** The recursive call wasn't a tail
call: `promote_tail_calls` kept a frame for every call to a function that
may yield, a rule from native async (f0146bc3). Its continuation only
returned the result. Each turn left one more of them pending, folded 8 at a
time, and every later perform yielded through all the folds. Such a call to a
local function is now a tail call. The loop above is linear: 0.17 s at
10,000,000, with peak RSS flat at 2.2 MiB. effect-handlers-bench's countdown
runs at its 200,000,000 in 14.7 s. Test:
`an_effectful_call_whose_result_is_returned_is_a_tail_call_ki232`
(`tests/native_llvm/llvm_codegen.rs`).

What remains is a loop whose frame has work left after the recursive call,
as in `countdown(i - 1) + 1`. Every turn's frame is then real work, still
pending across the performs after it:

| n | Native | Native peak RSS | VM |
|---:|---:|---:|---:|
| 8,000 | 0.38 s | 2.9 MiB | – |
| 16,000 | 0.81 s | 3.7 MiB | 0.10 s |
| 32,000 | 3.52 s | 5.3 MiB | 0.10 s |
| 64,000 | – | – | 0.12 s |

A fix would keep a fold from being walked again by each perform inside it.

A loop under another handler stayed quadratic for another reason: its
clause's `resume` kept a continuation that only returned the result
([KI-241](known_issues_resolved.md#ki-241), fixed).

### KI-221 — With `-g` on the VM, a function whose body is a `handle` with a computed initial state returns the state

**Severity:** High (a wrong answer, silently) · **Area:** the VM's AST compiler (`compile_handle` in `src/compiler/expression.rs`); the cause isn't traced · **Verified:** 2026-12-29 · **From:** the KI-039 plan's `explicit_boxing` step, while writing the KI-220 fixture

```flux
effect Counter {
    next : () -> Int
}

fn count_twice() -> Int with Counter {
    let a = perform Counter.next()
    a + perform Counter.next()
}

fn start() {
    [1, 2]
}

fn counted() -> Int {
    count_twice() handle Counter(start()) {
        next(resume, state) -> resume(len(state), state)
    }
}

fn main() with IO {
    print(counted())
}
```

Native code prints `4`. With `-g` the VM prints `[1, 2]`, the handler's initial
state. It prints `4` when the state is a literal (`Counter([1, 2])`), and when
the `handle` is bound with `let` rather than being the function's result. The
cause is not investigated yet.

Until 2026-12-29 the VM printed `[1, 2]` without `-g` too. The mistake is in its
AST compiler, which now compiles a function with a handler only with `-g`, or if
a `return` leaves the handled body ([KI-279](known_issues_resolved.md#ki-279)).
`tests/parity/effect_handler_with_a_computed_state_ki221.flx` covers the VM
without `-g`.

### KI-176 — An uppercase type parameter breaks `deriving` on a generic type and an instance's context

**Severity:** Medium · **Area:** Type classes, deriving (`is_type_param_name`, `src/types/class_dispatch.rs`; `is_instance_type_var`, `src/types/class_env.rs`) · **Verified:** 2026-11-09 (c9aa04ef) · **From:** 0190 S17a (`cargo xtask fuzz --with classes`, the generator's first version)

```flux
data Box<T> { Full(T), Empty } deriving (Eq)

fn main() with IO {
    print(Full(1) == Full(1))
}
```

On all four ways the compiler reports `E444 No Type Class Instance: No instance
for Eq<T>`, at the top of the file. With `data Box<a>` it prints `true`. A
contextual instance does the same: `instance Size<T> => Size<Box<T>>` whose
method calls `size` on a `T` field gives `No instance for Size<T>`, and with `a`
it runs. An uppercase parameter works on a function (`fn identity<T>(x: T)`),
and nothing documents that it can't be used here. `cargo xtask fuzz` writes `a`
until this is fixed.

### KI-177 — A method call on a generic type's nullary constructor stops the compiler with E000

**Severity:** Low · **Area:** Type classes, diagnostics (`site_dict_args`, `src/core/lower_ast/emit.rs`) · **Verified:** 2026-11-09 (c9aa04ef) · **From:** 0190 S17a (`cargo xtask fuzz --with classes`)

```flux
data Box<a> { Full(a), Empty }

class Size<a> {
    fn size(x: a) -> Int
}

instance Size<Int> {
    fn size(x) { x }
}

instance Size<a> => Size<Box<a>> {
    fn size(x) { match x { Full(v) -> size(v), Empty -> 0 } }
}

fn main() with IO {
    print(size(Empty))
}
```

Nothing fixes `Empty`'s `a`, so `Size<a>` has no answer. The program is wrong,
but the compiler stops with `E000 Internal Compiler Error: ... a predicate it
raised (Size) has no answer that can be built` on all four ways, where
`E476 Ambiguous Type Variable` would say what to fix. With
`let b: Box<Int> = Empty` before the call it prints `0`. `cargo xtask fuzz`
only calls a method on a generic type's value through an annotated variable.

### KI-179 — Without `--strict`, `[]` is accepted as an argument of any type, and natively nothing checks it

**Severity:** High (a silent wrong answer natively) · **Area:** Type inference, runtime boundary checks, native backend (`accepted_mismatches`, `src/ast/type_infer/mod.rs`) · **Verified:** 2026-12-26 (7ca1e5fe, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** 0190 S17a (`cargo xtask fuzz reduce` drifted onto it from a planted miscompile)

```flux
data D3 { C4, C5(String) }

fn k(x: Int, y: D3) -> Bool {
    true
}

fn main() with IO {
    print(k(1, []))
}
```

Without `--strict` this compiles, though `[]` is passed where a `D3` is declared:
- **The VM** stops at run time with `error[E1004]: Type Error`, "a value with
  the wrong runtime type", from the boundary check it puts at the argument.
- **Natively** there's no check, and the program prints `true`.

`--strict` rejects it with `E425 Unresolved Boundary Type`. So inference leaves
`[]`'s type unresolved rather than unifying it with the declared type, and the
default mode turns that into a runtime check. Natively that check isn't emitted.

A returned `[]` had the same problem. It is now an `E300`, in a generic function too.

The fuzz generator writes `[]` only at list types, so its programs don't hit
this. `cargo xtask fuzz reduce` does: it tries `[]` in place of an
expression, keeps it while the two ways still differ, and so turned a planted
dictionary miscompile into this (`case_2` and `case_64` of seed 1's run with
classes).

**2026-12-23, in general:** when two types disagree and one of them isn't fully
known (`[]` is a `List<a>`, `a` unsolved), inference reports nothing, at an
argument, a returned value or anywhere two types must agree. It records the
place instead (`TypeRecords::accepted_mismatches`), and the typed lint of
proposal 0213 checks nothing there, as it would stop the program with an
internal error.

### KI-180 — A named-field constructor with no lowercase letter in its name can be declared but not built

**Severity:** Low · **Area:** Parser, named fields (`parse_prefix`, `src/syntax/parser/expression.rs`; `is_pascal_case_ident`, `src/syntax/parser/mod.rs`) · **Verified:** 2026-11-10 (174784ff) · **From:** 0190 S17b (a probe of the forms the generator would write)

```flux
data R5 { R5 { f6: Int, f7: String } }

fn main() with IO {
    let r = R5 { f6: 1, f7: "x" };
    print(r.f6);
}
```

The declaration is accepted, but the construction is not parsed as one. It
stops with `error[E082]: Constructor Arity Mismatch` ("Constructor `R5`
expects 2 argument(s) but got 0"), and with an annotation (`let r: R5 = …`)
with `E300`, the value's type being the constructor's function type. The same
program with the constructor named `Rx`, `Pt` or `Rec5` prints `1`.

`parse_prefix` (`src/syntax/parser/expression.rs`) takes `Name { … }` as a
construction only when `is_pascal_case_ident` (`src/syntax/parser/mod.rs`)
holds: an uppercase first letter and at least one lowercase letter, the rule
that tells a module name like `Math` from a constant like `PI`. `R5`, `RGB` or
`HTTP` fail it, so their named-field form can't be written, and the error
doesn't say why.

The fuzz generator names its records `Rec<n>`.

### KI-181 — A named-field construction inside an `if` condition or a `match` scrutinee doesn't parse, even in parentheses or a call

**Severity:** Low · **Area:** Parser, named fields (`allow_struct_literal`, `src/syntax/parser/expression.rs`) · **Verified:** 2026-11-10 (3d734a00) · **From:** 0190 S17b (a probe of the forms the generator would write)

```flux
data Rec5 { Rec5 { f6: Int, f7: String } }

fn pos(r: Rec5) -> Bool { (r.f6 > 0) }

fn main() with IO {
    let a: Bool = if pos(Rec5 { f6: 1, f7: "z" }) {
        true
    } else {
        false
    };
    print(a);
}
```

This stops with `error[E073]: Missing Comma` ("Missing comma between
arguments") at the construction. `match pos(Rec5 { … }) {` does the same,
`match (Rec5 { … }) {` and `if ((Rec5 { … }).f6 > 0) {` stop with
`E034 Missing Closing Delimiter`. Bound to a `let` first, each one works.

An `if` condition and a `match` scrutinee turn off struct literals
(`allow_struct_literal` in `src/syntax/parser/expression.rs`), so that the `{`
of `if x {` isn't read as a construction. Nothing turns them back on inside
parentheses, brackets or a call's arguments, where that `{` can't be the
block's, so a construction nested anywhere in the condition is refused. A Map
literal there (`if Map.has({1: "a"}, 1) {`) parses.

The fuzz generator builds no record while it writes a condition or a
scrutinee: a record there comes from a variable.

### KI-182 — Natively, a printed closure shows as `<unknown obj=0xf5>`

**Severity:** Low · **Area:** C runtime, printing (`flux_print_value`, `runtime/c/flux_rt.c`) · **Verified:** 2026-11-10 (387b4801) · **From:** 0190 S17b (`cargo xtask fuzz reduce` drifted onto it)

```flux
fn main() with IO {
    print([\(x: String, y: String) -> true | []]);
}
```

The VM prints `[<closure>]` (`src/runtime/value.rs`). Natively the program
prints `[<unknown obj=0xf5>]`: `flux_print_value` (`runtime/c/flux_rt.c`) has
no case for `FLUX_OBJ_CLOSURE` (`0xF5`), so a closure falls through to the
last branch. Printing a closure on its own, or in a record, does the same.

The fuzz generator never prints a value that holds a function. `reduce` did:
it replaced `map(v50, \g -> g("", ""))` with `v50`, and the two ways still
differed on stdout, so a reduction of S17b's exit plant drifted onto this.

### KI-184 — Natively, an effect operation of two or more parameters gives its handle a closure

**Severity:** High (silent wrong output natively) · **Area:** Native effects, `perform` lowering (`lower_perform_aether`, `src/lir/lower.rs`) · **Verified:** 2026-11-10 (2cb5132c) · **From:** 0190 S17c (a probe of the forms the generator would write)

```flux
effect Ask { ask : (Int, Int) -> Int }

fn calc() -> Int with Ask { perform Ask.ask(2, 5) }

fn main() with IO {
    let v: Int = calc() handle Ask { ask(resume, n, m) -> resume((n - m)) };
    print(v);
}
```

`vm` and `vm_opt` print `-3`. `llvm` and `llvm_opt` print
`<unknown obj=0xf5>`, a closure (printed as in [KI-182](#ki-182)), so `v`,
declared `Int`, holds one. An aborting clause (`ask(resume, n, m) -> (n - m)`)
and parameters of different types (`(Int, String) -> Int`) do the same. An
operation of no parameter or of one works on all four ways.

`lower_perform_aether` (`src/lir/lower.rs`) lowers only `args[0]` and passes
`args.len()` as the arity beside it; the other arguments are dropped. The
clause closure takes `(resume, n, m)`, so called with `(resume, n)` it gives
back a closure that waits for `m`, and that becomes the handle's value. No
parity fixture has an operation of two parameters; `lib/Flow/Effects.flx`,
which isn't compiled, is the only place one is written.

The fuzz generator writes operations of at most one parameter.

### KI-191 — `flux fmt` indents the lines of a `"""` string, which changes the string

**Severity:** High (silent: formatting changes what a program prints) · **Area:** Formatter (`src/syntax/formatter.rs`), LSP formatting · **Verified:** 2026-11-11 (d08667d0) · **From:** 0201 (formatting `examples/guide/newline_calls.flx`)

```flux
fn main() with IO {
    let s = """
ab
"""
    print(len(s))
}
```

This prints `3`. After `flux fmt` the file reads

```flux
fn main() with IO {
    let s = """
    ab
    """
    print(len(s))
}
```

and prints `11`: the string is now `"    ab\n    "`. A `"""` string has no
indentation stripping, so every space the formatter adds becomes part of the
value.

`format_source` works line by line and re-indents each line by brace depth. It
tracks block comments so it leaves their lines alone, but it doesn't track
`"""` strings, so it indents their content and closing line like code. The
editor's format command (`crates/flux-lsp/src/handlers/formatting.rs`) calls
the same function, so formatting in VS Code changes the string too.

### KI-192 — `flux fmt` indents every line one level too deep after a line that closes more brackets than it opens

**Severity:** Low (output unchanged; the file's layout is wrong until its end) · **Area:** Formatter (`src/syntax/formatter.rs`) · **Verified:** 2026-11-11 (d08667d0) · **From:** 0201 (formatting `examples/guide/newline_calls.flx`)

```flux
fn f(x: Int) -> Int { x }
fn main() with IO {
    print(f(1)
        + 2)
    print(3)
}
```

`flux fmt` leaves `print(3)` and the closing `}` one level too deep:

```flux
    print(f(1)
        + 2)
        print(3)
    }
```

The program still prints `3` and `3`, and every later line in the file stays
one level too deep.

`brace_delta` counts the `{`, `(` and `[` a line opens minus the ones it closes
(not counting closers at the start of the line), and returns
`delta.max(0) as usize`. A line whose net is negative, like `+ 2)` here or
`handle B { … })`, counts as 0 instead of -1, so the level opened on the
`print(f(1)` line is never closed. Closers at the start of a line are handled,
which is why `)` on a line of its own works.

The formatter also puts lines that start with `|>`, `+` or `&&` at the
block's indentation. That is a style choice, not this bug.

### KI-202 — Natively, a call through `import Flow.String` as `String.join(…)` hands over arguments the function only borrows

**Severity:** Medium (a leak per call with a fresh argument) · **Area:** Aether, callee signatures (`src/aether/borrow_infer.rs`) · **Verified:** 2026-11-16 (5c68e0f5), `--native --leak-check` and `--dump-aether` · **From:** fixing KI-201, the 1 block `tests/parity/primop_string_ops.flx` still leaves

```flux
import Flow.String

fn main() {
    print(String.join([|"x", "y", "z"|], "-"))
}
```

```text
$ flux join_import_short.flx --native --leak-check
"x-y-z"
leak: 1 block still live at exit
  an Array (40 bytes) allocated at main (join_import_short.flx:4:23)
```

`main` calls `aether_call[owned, owned] String.join(…)`, but `join` borrows
`arr`: its body releases it on no path. Every `String.*` call in
`primop_string_ops.flx` is planned all-owned the same way. Written
`import Flow.String as S` and `S.join(…)`, or `Flow.String.join(…)`, the call
is `aether_call[borrowed, borrowed]` and nothing leaks. The same program
without the import also leaks. A literal String argument shows nothing,
since it is a static object; an argument with a count of its own, such as an
array literal or a built string, is never released. Where the call loses
`join`'s signature (the `String` name against `by_member_access`) is not
traced yet.

### KI-204 — Natively, a value read from a record literal and only borrowed is never released

**Severity:** Low (a leak per read of a counted value) · **Area:** Aether and LIR, member access on a map (`src/aether/insert.rs`, `src/lir/lower.rs`) · **Verified:** 2026-11-17 (with the KI-203 fix), `--native --leak-check` and `--dump-lir` · **From:** fixing KI-203

```flux
fn main() {
    let m = { "name": "a" + "b" }
    print(m.name == "ab")
}
```

```text
$ flux payload_string.flx --native --leak-check
true
leak: 1 block still live at exit
  a String (16 bytes) allocated at main (payload_string.flx:2:23)
```

The two sides disagree about who owns what a member read returns. LIR
lowers `m.name` to `HamtGet` and `Unwrap`, and `flux_unwrap` returns the
value with a reference of its own. Aether plans the read as a value that
may point into the map without one (`MemberAccess` is not fresh, so its
binder is never released). In the LIR above, the string `Unwrap` returns
(`%21`) goes to `Eq` and is never dropped; dropping the map gives back only
the map's reference. When the value is called instead, as in
`m.square(5)`, Aether also copies it before it releases the map
(`dup %19` then `drop %16`). The KI-203 lambdas show nothing because a
lambda that captures nothing is a static object.

Making Aether count a member read as fresh needs it to follow LIR's choice
first: before the map lookup, LIR returns a binder whose name is the
member's, or an extern symbol, and neither adds a reference.

### KI-207 — Natively, a timeout whose timer fires before its sleeping body once left the effect handlers live

**Severity:** Low (one sighting, under load) · **Area:** native async runtime, cancellation (`src/runtime/async/native_abi.rs`) · **Verified:** 2026-11-17 (f7e7ef06), one failure in a full serial `cargo test --all-features --workspace` run · **From:** the KI-206 test

```flux
import Flow.Async exposing (..)

fn body() -> Int with Async {
    sleep(50)
    7
}

fn main() with IO {
    print(run_async(fn() { timeout_result(1, body) }))
}
```

In the full run this printed `Err(TimedOut)` and then
`leak: 5 blocks still live at exit`: five effect handlers (56 to 248 bytes)
allocated at `main` (line 8), the vectors an `EffectSnapshot` holds, with no
continuation beside them. The exit code was 3. It did not happen again in 30
runs one after another, in 300 runs of the built binary 50 at a time with
`FLUX_LEAK_CHECK=1`, or in 10 runs of the test. The timer path wakes the
waiting fiber with `Value(None)` and cancels the sleeping body; the KI-206
change (the `Error` branches of `wake` and `park`) is not on it. Which
cancellation path drops a fiber's snapshot is not traced. The KI-206 test
checks this program for early frees only (`--debug-heap`, no leak check).

### KI-208 — Natively, a record member named like a library function is called as that function

**Severity:** High (silent wrong output) · **Area:** LIR, member access (`src/lir/lower.rs`) · **Verified:** 2026-11-21 (024974a9), `--native` with `--dump-core`, `--dump-aether` and `--dump-lir` · **From:** a control program for the KI-202 fix

```flux
fn main() {
    let m = { "reverse": fn(x) { x + 1 } }
    print(m.reverse(1))
}
```

```text
$ flux member_reverse.flx --vm
2
$ flux member_reverse.flx --native
[]
```

The exit code is 0. With `"map"` in place of `"reverse"` the native run fails
with `error[E1000]: wrong number of arguments: want=2, got=1` (exit code 1), and
with `"add"` the same, which was filed as KI-205. `"square"` and `"plus"` work,
with or without captured variables. The record's own name doesn't matter: `m`,
`Lst` and `List` behave alike.

**The cause.** Core and Aether are right: `main` reads `%t487.reverse` from
the `MakeHash` value and calls what the read returns. LIR goes wrong. Both
member-access arms in `src/lir/lower.rs` (`CoreExpr::MemberAccess` in
`lower_expr` and `AetherExpr::MemberAccess` in `lower_expr_aether`) try
module-style resolution before the map lookup: a global named
`object.member`, a global named after the member alone, an extern symbol for
the qualified name, then a binder of the member's name in `name_binder_map`.
None of them checks that the object is a bound value. For the program above,
the LIR builds the map, drops it unread, and calls `get_global(101)` with
the 1. `Flow.List.reverse` given an Int returns `[]`, and `map` reaches a
two-parameter function with one argument. The AST compiler guards the same
shape for a bound name (KI-093, `resolve_module_name_from_expr`). KI-204
meets the same lookup order from the ownership side.

Likely fix: when the object is a variable with a binder, a value and not a
module qualifier, skip the global, extern and binder lookups and lower the
read as `HamtGet` and `Unwrap`. The KI-202 fix makes the same test on the
Aether side, in `resolve_member_access_callee`.

### KI-209 — Natively, the value `Json.parse` returns is never released

**Severity:** Medium (a leak per parse, of the whole parsed value) · **Area:** Aether, primop results (`src/aether/insert.rs`), `Flow.Json` · **Verified:** 2026-11-21 (df611fa3), `--native --leak-check` · **From:** heap parity in `cargo xtask verify main`

```flux
import Flow.Json as Json

fn main() with IO {
    print(Json.stringify(Json.parse("1")))
}
```

```text
$ flux json_parse.flx --native --leak-check
"1"
leak: 2 blocks still live at exit
  a constructor value (16 bytes) allocated at json_parse_prim (lib/Flow/Json.flx:41:15)
  a constructor value (16 bytes) allocated at json_parse_prim (lib/Flow/Json.flx:41:15)
```

The exit code is 3. `let r = Json.parse("[1, 2]")` then `Json.stringify(r)`
leaves 6 blocks, and ten parses of `{"a": "b"}` in a recursive function leave
50, 5 per parse. `Json.stringify(Json.int(5))` leaves nothing, so the leak is
on the parse side. The VM prints the same. In heap parity it is all of
`json_derived_codecs.flx` (10 blocks), `json_derived_decode_errors.flx` (41),
`json_parse_stringify_sorts_keys.flx` (26),
`json_int_decode_rejects_fractions.flx` (2), `json_integer_round_trip.flx`
(2), `json_as_int_large_float_ki265.flx` (6) and `json_int_boxed_ki039.flx`
(13, three of them boxed Ints).

Likely cause, not traced: `json_parse_prim` is `primop JsonParse`
(`lib/Flow/Json.flx:41`), and `flux_json_parse` (`runtime/c/json.c`) builds a
new value (`json_make_adt`). `primop_result_is_fresh` in `src/aether/insert.rs`
lists neither `JsonParse` nor `JsonStringify`, so Aether takes the result for
a view, as it did for the primops KI-201 fixed. The counts fit the parsed
value's root keeping one reference too many: the `JsonOk` and everything under
it stay live. `flux_json_stringify` also returns a new string
(`flux_string_new`) but shows no leak in these programs. The entry program's
`--dump-aether` does not include `Flow.Json`, so the plan around the primop is
not seen yet.

### KI-210 — Natively, a field read from a constructor a call returns leaves the constructor live

**Severity:** Low (a leak per read) · **Area:** Aether, named-field access (proposal 0152 lowers it to a match; `src/core/lower_ast/expression.rs`, `src/aether/insert.rs`) · **Verified:** 2026-11-21 (df611fa3), `--native --leak-check` · **From:** heap parity in `cargo xtask verify main`, the 1 block of `tests/parity/imported_constructor_types.flx` (`Shapes.tagged("tag").label + "!"`)

```flux
data Tagged { Tagged { label: String } }

fn tagged(label: String) -> Tagged {
    Tagged { label: label }
}

fn main() with IO {
    print(tagged("tag").label + "!")
}
```

```text
$ flux call_field.flx --native --leak-check
"tag!"
leak: 1 block still live at exit
  a constructor value (16 bytes) allocated at tagged (call_field.flx:4:5)
```

The exit code is 3. `print(len(tagged("tag").label))` leaves the same block.
A tuple does too: with `fn pair(s: String) -> (String, Int) { (s + "!", 1) }`,
`print(len(pair("abc").0))` leaves one, and so does giving `pair("abc").0` to a
function that only borrows it. `print(pair("abc").0)` doesn't.
Bound first, `let t = tagged("tag")` then `print(t.label + "!")`, nothing
leaks. The VM prints the same. Not traced: `try_lower_adt_field_access`
lowers the read to a match on the call's result, and the temporary that holds
the result is most likely never released, a shape like KI-199's `if`
argument. The heap-leak gate filed a related case as KI-148 on
`heap-leak-gate-renumbered` (a field of a matched value given to `print`),
which never merged.

### KI-212 — verify's metrics step fails on async programs whose run counts depend on scheduling

**Severity:** Low (a false failure, passed with `--accept-metrics`) · **Area:** `flux --metrics` run counts, verify's `metrics` step (`add_run_metrics`, `src/driver/run_program/backend/vm.rs`) · **Verified:** 2026-11-22 (85b56b0f) · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S11 exit check

```text
$ cargo xtask verify s11a --base s6shuffle --only parity,metrics
FAIL metrics (1 count(s) worse than s6shuffle, 0 better, 0 only on one side)
worse   tests/parity/async_select_loser_watchers_reclaimed.flx vm_opt vm_instructions 33493 -> 33543 (+0.1%)
```

Nothing changed between the two runs. `vm_instructions` is judged exactly
(0190 §12), but for this fixture it depends on timing. It loops 100 times
over a `select` whose `after 1` arm races a channel that never sends:

| run (2026-11-21 to 22) | `vm_opt` `vm_instructions` |
|---|---|
| main, s11a, s11j1, s11plant | 33543 |
| s6shuffle, s11accept | 33493 |

The `vm` way gave 33543 in all six. Twelve runs one after another, and 26
run at once, gave 33543 every time, so the other value shows up only now and
then, under verify's load. s6shuffle's "1 count better" against main was the
same flake.

The `vm` way flakes too. `cargo xtask verify s15 --base s10` (2026-11-22)
failed metrics on `async_select_loser_watchers_reclaimed.flx vm
vm_instructions 33493 -> 33543`: the base run, s10, had the rare value on
`vm`. The branch changed only `src/parity/`, xtask, tests and docs.

`tests/parity/assert_throws_one_arg_native.flx`, which spawns a task and
cancels it, shows the other half. `flux --metrics` leaves the run counts out
when a program started a worker VM, and whether one starts depends on timing
too. s11a and s11j1 have no `vm_instructions` or `vm_allocs` row for it;
main, s11plant and s11accept have one. Under load, 1 of 26 runs wrote them.
The comparison counts a row only one side has without judging it, so this
fixture only adds to "only on one side".

The run counts skip programs that start worker VMs
(`add_run_metrics`, `src/driver/run_program/backend/vm.rs`). They also need
to skip a program that waits on the async runtime at all (timers, `select`,
a task that may run inline or on a worker), or the comparison needs a
tolerance for those. Until then, a metrics step that fails only on
`async_*` or task fixtures' run counts is this issue.

### KI-170 — A VM debugger session going back across a task can stop with a replay divergence

**Severity:** Low · **Area:** VM debugger, replay; the cause isn't traced · **Verified:** 2026-12-25 (three sightings, the first on the KI-163 change) · **From:** a full run of `cargo test --all --all-features`

`vm_debug_tests::going_back_across_a_task` failed once in a full suite run, with the rest
of the `debug` suite running around it:

```text
> continue
stopped: breakpoint at reverse_task.flx:9:5 in main (position 7)
error[E1022]: Replay diverged at event #1: the tape expected task_start(task 1), but the program performed task_end(task 1, done).
```

The re-run after `reverse-next` recorded the task ending before the tape's record of it
starting, so this looks like the order of two threads' events, not the program. That is
a guess: the cause hasn't been traced.

It failed a second time on 2026-12-25, in a run of the default test suite. That
run's output wasn't kept, so whether it was the same divergence isn't known. The
test then passed 3 times alone and in 2 more runs of the suite.

The third was the same day, in CI's `verify-each` job on Linux, with the divergence shown
above. The retry passed. CI now retries this test and accepts a pass
(`.config/nextest.toml`); remove that entry with the fix.

After the first failure, the test passed 6 times alone and in 2 more runs of the whole `debug`
suite, and 400 sessions of its program at 14 at a time ran clean, on each of a compiler with
and without the KI-163 change. That change leaves this program's Aether plan
byte-identical, so it isn't the cause. Those 800 sessions used a release build, and the
failure was on a debug build, so they don't rule out a timing that only a slower build hits.

### KI-169 — Natively, the second `run_async` in a program finds no handler for a builtin effect

**Severity:** Medium · **Area:** native runtime, async scheduler; the cause isn't traced · **Verified:** 2026-11-04 (b2a0fba2, and the same at bb717da8) · **From:** writing a fixture for KI-122

```flux
import Flow.Async exposing (run_async)

fn first() -> Int with Async { 1 }
fn second() -> Int with Async, Console { println(9); 2 }

fn main() -> Unit with IO {
    print(run_async(first))
    print(run_async(second))
}
```

```text
$ flux program.flx
1
9
2
$ flux program.flx --native
1
flux_perform_direct: unhandled effect (htag=0x11)
```

It stops the same way when the first run also prints, and when the second is a
`run_async_with` that reads a file and prints. One `run_async` that prints is right, and
so are two runs where the second performs no builtin effect. `Console` still works in
`main` between the runs, so the handlers aren't gone from the program, only from what
the second run sees.

Not yet known: why the second run doesn't see them.

### KI-166 — Natively, the first rebuilds under `-g` recompile the whole stdlib

**Severity:** Low · **Area:** Native driver, module cache (`compute_artifact_config_hash`, `src/compiler/module_interface.rs`); the cause isn't traced · **Verified:** 2026-11-04 (c3f9695f) · **From:** turning on the Aether contract for every build

On a fresh cache, build a program natively, then change a comment in it before each
further build. Modules compiled per build, counted from `Compiling` in the progress
output:

| Build | 1st | 2nd | 3rd | 4th | 5th |
|---|---|---|---|---|---|
| plain, or `-O` | 19 | 2 | 2 | 2 | 2 |
| `-g` | 19 | 19 | 6 | 2 | 2 |

`FLUX_AETHER_VERIFY=0` shows the same 19, 19, 6, 2. It settles, so only the first
rebuilds after a new cache are slower: 392 and 172 ms against 133 ms on `rbtree`,
measured with the contract's old gate on, which behaved the same way.

Not fully traced. These are the settings where `compute_artifact_config_hash` differs
from `compute_semantic_config_hash` (`src/compiler/module_interface.rs`). The stage
that loads interfaces validates them with the artifact hash
(`src/driver/run_program/modules.rs`), and the native stage saves them with the
semantic one (`src/driver/pipeline/native/parallel.rs`), which is the likely cause.
Under `--verbose` the second build reports `module-cache: miss (reason: dependency
interface changed)` for some modules. A default build keeps the two hashes equal, and
`an_edit_recompiles_only_the_edited_file_on_the_next_build` pins that.

### KI-159 — The sanitizer runs check only the C runtime, not generated code

**Severity:** Medium · **Area:** native runtime, sanitizers (`link_flags`, `src/llvm/pipeline.rs`) · **Verified:** 2026-11-02 (3f23e523), by reading the build and the emitted IR · **From:** inline reference counting (native runtime roadmap task 5b), an accepted gap

`cargo xtask sanitize` and `cargo xtask sanitize --thread` link each program
against a runtime built with `-fsanitize` (`RuntimeVariant::defines` and
`link_flags` in `src/llvm/pipeline.rs`). The program's own code is the same
LLVM IR as in any other build and is not instrumented, so nothing it does
there is checked. That code now does work the runtime used to do:

- Since b6655dc7, `flux_dup_inline` and `flux_drop_inline` change a
  thread-local count in place and call `flux_dup` or `flux_drop` only for a
  shared count, a free, or a count of 0 or below. TSan found KI-134's race
  inside `flux_drop`; the same race through the inline path goes unreported.
  The comment above `rc_store_local` in `runtime/c/rc.c` says the same.
- ASan does not see the inline allocators (`flux_bump_alloc_inline`,
  `flux_bump_alloc_filled`) or the stores that fill a new object.

The debug heap still catches a use after free through the inline paths: a
freed block's count is 0, which they hand to the runtime.

Not decided: compile the generated code with the same `-fsanitize` flags in
those variants, which makes the object cache depend on the variant.

### KI-158 — lldb sessions differ now and then under load: two `debug` tests and a debug-parity fixture

**Severity:** Low · **Area:** tests, native debugger (`assert_lines`, `tests/debug/native_debug_tests.rs`); the cause isn't traced · **Verified:** 2026-11-02 (3f23e523), macOS arm64, lldb-2103.0.34.407; `effect_steps` on 2026-12-20 · **From:** verification runs for the native runtime roadmap, tasks 5 and 6

In five full runs of `cargo test --all-features --test debug --
--test-threads=1` on 2026-11-01 and 2026-11-02, two failed, each on one test
and each time in `assert_lines` (`tests/debug/native_debug_tests.rs:643`),
which means an expected line was missing from the lldb session's output:

- `native_debug_tests::a_caught_panic_stops_at_the_call_to_panic`, in the
  run for b6655dc7;
- `native_debug_tests::lldb_runs_a_replay_to_an_event_and_back`, in the run
  for 38612972.

Both passed 5 of 5 times when re-run alone straight after, and 10 of 10 each
on 2026-11-02; the other three full runs passed. The failing runs kept only
the panic line, not the session, so which line was missing is not known, nor
the cause: lldb timing under load, or state left by an earlier test.

On 2026-12-20 the debug parity step of `cargo xtask verify typed-core-p0b`,
which runs its fixtures in parallel jobs, failed on
`tests/parity_debug/effect_steps.flx`. After `step` from the `perform` at line
25, lldb stopped at `decide` line 26 where the VM debugger stopped in the
handler at line 36, and its backtraces listed the frames in a different
order. The compiler hadn't changed since a run where it passed, and rerun
alone the fixture passed 5 of 5 (`feat/typed-core`).

### KI-157 — A map key that is not an Int, Bool or String type-checks, then stops at run time

**Severity:** Medium (was High until 2026-11-02: natively the answers were silently wrong) · **Area:** types, maps, native runtime (`set`, `lib/Flow/Map.flx`; `check_key`, `runtime/c/hamt.c`; `check_ordered`, `runtime/c/flux_rt.c`) · **Verified:** 2026-11-02 (3f23e523, and the same at 5ccdd74f) · **From:** planning static nullary constructors (native runtime roadmap task 6a)

**Now:** both backends stop with the same error. Natively, `Map.set`, `get`,
`has` and `delete` refuse such a key with the VM's E1004, a map literal and
`m[key]` with its E1009 (`unusable as hash key`):
`flux_hamt_key_ok` and `check_key` in `runtime/c/hamt.c`, and one fixture per
case, `tests/parity/map_*_refused.flx`. What stays open is that the types accept
these programs; proposal 0194 (a `Hash` class for map keys) closes it.

The ordering half is fixed: `<`, `<=`, `>` and `>=` use the type's `Ord`
instance ([KI-362](known_issues_resolved.md#ki-362)), which tuples, lists and arrays have, and a type
without one is refused with E444 (`tests/parity/tuple_ordering_ki157.flx`).

What it was, natively, before the refusal:

```flux
import Flow.Map as Map

fn pair(a: Int, b: Int) -> (Int, Int) { (a, b) }

type Color = Red | Green

fn main() with IO {
    print(Map.get(Map.set({}, pair(1, 2), "a"), pair(1, 3)))
    let both = Map.set(Map.set({}, Red, "red"), Green, "green")
    print(Map.size(both))
    print(Map.get(both, Red))
}
```

Natively this prints `Some("a")`, `1` and `Some("green")`: `(1, 3)` finds
the entry for `(1, 2)`, and `Green` replaces `Red`. A Float key computed
twice (`half(3.0)` for `fn half(x: Float) -> Float { x / 2.0 }`) is not
found at all. The VM takes only `Int`, `Bool` and `String` keys and stops at
the first `Map.set`:

```text
error[E1004]: primop put expects hashable key (String, Int, Bool), got Tuple
```

`Map.set<k, v>` (`lib/Flow/Map.flx`) puts no constraint on `k`, so the
program type-checks. In `runtime/c/hamt.c`, `hamt_hash` hashes a key that is
not a String as its raw word (for a boxed value, its address), and
`keys_equal` hands any two boxed keys to `flux_string_eq`, which does not
check that they are strings: it reads the word at offset 4 as a length (a
tuple's arity, a constructor's field count) and compares that many bytes
after it. So any two constructors without fields are equal, and two tuples
are equal when their first `arity` payload bytes are. A leaf compares keys
without checking the hash, so which wrong answer comes out depends on the
map's shape: `pair(5, 2)` against `pair(1, 2)`, and `Some(2)` against
`Some(1)`, happened to give `None`.

Same family: natively `pair(1, 2) < pair(0, 9)` is `true`, because
`flux_rt_lt` (`runtime/c/flux_rt.c`) compares any value that is not a String
or Float as a word, so tuples by address. The VM stops with
`error[E1009]: cannot compare Tuple with OpGreaterThan`.

Decided (2026-11-02): reject such keys in the types, with a `Hash` class as
Haskell, Rust, Swift and Lean do, rather than hash them by structure in C as
OCaml does; see proposal 0194.

### KI-153 — With a warm cache, `--native --emit-llvm` fails with an internal compiler error

**Severity:** Medium · **Area:** native backend, module cache; the cause isn't traced · **Verified:** 2026-10-31 (b3e762da) · **From:** inspecting the LLVM for KI-148

`--native --emit-llvm` works on a cache that does not yet hold the stdlib, and
fails on every later run that reads it:

```sh
flux one.flx --native --emit-llvm --cache-dir c   # prints the IR
flux one.flx --native --emit-llvm --cache-dir c   # fails
```

where `one.flx` is `fn main() with IO { print(1) }`. The second run reports:

```text
error[E000]: Internal Compiler Error
lowering the site at 39:11 from its evidence: the definition `assert_gt`: a dictionary parameter name was never interned
```

`assert_gt` is `lib/Flow/Assert.flx:39`, an `Ord`-constrained function. A
plain native run and a VM run on the same warm cache both print `1`, so only
the `--emit-llvm` path lowers something from the cache that the others do not.
`--no-cache` avoids it.

Not yet known: whether `--dump-lir-llvm` fails the same way, and which cached
artifact is missing the interned dictionary parameter name.

### KI-152 — A function with about 2,500 `let`s overflows the compiler's stack

**Severity:** Medium · **Area:** Aether (`plan_expr`, `src/aether/insert.rs`) · **Verified:** 2026-10-31 (b3e762da) · **From:** a scale probe for proposal 0192

One function made of a chain of `let`s, `let x1 = x0 + 1` and so on, compiles
at 2,000 `let`s and crashes the compiler at 2,500:

```text
thread 'main' has overflowed its stack
fatal runtime error: stack overflow, aborting
```

It crashes on the VM, natively, and under `--dump-core`, so it happens before
code generation. lldb stops in `flux::aether::insert::plan_expr`
(`src/aether/insert.rs`), which walks the nested `let`s by recursion, one frame
or more per `let`. Generator:

```sh
python3 -c "
n = 2500
print('fn main() with IO {')
print('    let x0 = 1')
for i in range(1, n): print(f'    let x{i} = x{i-1} + {i}')
print(f'    print(x{n-1})')
print('}')" > lets.flx
```

Not yet known: whether other passes over the same chain (Core lowering, ANF)
would overflow next once Aether no longer does, and whether generated code
(a long `match` or a big literal) reaches the limit in practice.

### KI-151 — Compiler allocations grow with the square of a function's length

**Severity:** Low · **Area:** compiler performance; the cause isn't traced · **Verified:** 2026-10-31 (b3e762da) · **From:** a scale probe for proposal 0192

With the same `let` chain as KI-152, `--metrics` counts the compiler's own
allocations. Above an empty program:

| `let`s | `compiler_allocs` | Growth when doubled |
|---:|---:|---:|
| 125 | 443,863 | |
| 250 | 1,383,781 | ×3.12 |
| 500 | 4,420,247 | ×3.19 |
| 1,000 | 15,743,445 | ×3.56 |
| 2,000 | 59,389,595 | ×3.77 |

A pass that does a fixed amount of work per `let` would double. This one
approaches ×4, so some pass allocates in proportion to the square of the
function's length. Wall time grew less over the same range (1.2 s to 2.2 s
from 1,000 to 2,000), so a timing check would not have flagged it.

Not yet known: which pass. A `sample` profile of a 2,400-`let` compile puts
most of the time in `malloc` and `free`, called from Aether cloning
`AetherExpr` (`gives_away` in `src/aether/insert.rs`, and `reuse_spec`), and
in `operand_widths` in the bytecode emitter. A heap profiler would say which
of these allocates per `let` per `let`. The `let_chain` test of `cargo xtask
scale` fails until it is fixed.

### KI-148 — Natively, a self tail call that lends a literal to a borrowed parameter is not a jump, and a long loop overflows the stack

**Severity:** Medium · **Area:** Aether, borrow inference, native backend (`TailCaller`, `src/aether/borrow_infer.rs`) · **Verified:** 2026-11-25 (2e202551) · **From:** adding `benchmarks/flux/sfib.flx`

A recursive tail call stops being compiled as a jump when it passes a literal
to a parameter that borrow inference made borrowed. Each turn through that
call keeps a frame, and the native binary dies with a stack overflow:

```flux
fn walk(n: Int, s: String) -> Int {
    if n <= 0 { 0 } else if len(s) > 1 { walk(n - 1, "a") } else { walk(n - 1, "bb") }
}
fn main() with IO { print(walk(10000000, "a")) }
```

The VM prints `0`. Natively the program exits with "native program terminated
by signal 10". `--dump-aether` reports `BorrowedCallGuards: 2` for `walk`. In
the LLVM (`--emit-llvm --no-cache`), each such call is a `flux_dup` of the
literal, an `invoke` of `@flux_walk` that is not a tail call, and a
`flux_drop` after it returns.

An `Int` parameter that is only lent to a callee that borrows it, as in
`fn wide(x: Int) -> Bool { len(to_string(x)) > 1 }`, does the same:
`walk(n - 1, 0)` with `if wide(x)` as the test gets 2 guards and crashes.
`tests/parity/tail_call_lends_a_literal_to_a_borrowed_parameter_ki148.flx`
runs both loops 2,000,000 times and skips the native ways.

**Partly fixed 2026-11-25 (86d4297f).** Since explicit_boxing runs before
borrow inference, an `Int` parameter that is read raw is consumed by its
unbox (`UnboxIntMove`, `src/aether/explicit_boxing/mod.rs`), which makes it
owned. The literal then moves in, no guard is needed, and the call is a jump.
That covers an `Int` parameter compared or computed with in its own function,
and one passed to a callee that does, whose parameter is owned for the same
reason. The entry's first reproduction, where `x > 5` reads `x`, now prints
`0` natively, and so does `sfib`. Before that commit:

| Change to `walk(n: Int, x: Int)`, with `if x > 5` | Inferred | Native, 10M turns |
|---|---|---|
| `walk(n - 1, 0)` and `walk(n - 1, 9)` | `[borrowed, borrowed]`, 2 guards | crashes |
| `walk(n - 1, x - 1)` in place of `walk(n - 1, 0)` | `[borrowed, borrowed]`, 1 guard | crashes |
| base case returns `x` instead of `0` | `[borrowed, owned]`, no guard | prints `0` |

The second row also shows that the fresh `x - 1` did not make `x` owned. That
is the rule KI-128 relies on to keep a tail call a jump (`TailCaller`,
`src/aether/borrow_infer.rs`), and it is unchanged.
`tests/parity/tail_call_passes_an_int_literal_to_a_parameter_read_raw_ki148.flx`
guards the fixed part.

Workaround: make the parameter owned, for example by returning it from the base
case.

Not yet known: whether the guard should be skipped for a literal, or the
`TailCaller` rule should count a literal or a primop result as fresh. Either fix
is in Aether, so it needs `cargo xtask verify`.

### KI-147 — The prelude's `array_get` is typed as returning the element, but returns an `Option`

**Severity:** High (a silent wrong answer natively) · **Area:** stdlib, type inference, native backend (`array_get`, `lib/Flow/Primops.flx`) · **Verified:** 2026-12-26 (7ca1e5fe, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** fixing `benchmarks/flux/qsort.flx` (KI-146)

`Flow.Primops` declares `array_get<a>(arr: Array<a>, i: Int) -> a with Div`,
and the prelude exposes it to every program. It is bound to the same
`primop ArrayGet` as `Flow.Array.get`, which is declared `-> Option<a>`.
Since 0d1ca91f the primop returns `Some(x)`, or `None` out of range, on both
backends. The type checker therefore accepts code that uses the `Option` as
an element:

```flux
fn main() with IO, Div {
    let arr = [|10, 20, 30|]
    print(array_get(arr, 1) + 1)
}
```

On the VM this fails at run time with `E1009: Cannot add Some and Int
values`. Natively it prints a wrong number, such as
`4294967298`, and exits 0. `print(array_get(arr, 1))`
prints `Some(20)` on both, so the run-time behaviour agrees between backends,
and only the declared type is wrong.

`benchmarks/flux/qsort.flx` used `array_get` this way. Its checksum came out
as `114980667603374` natively, against `3569966470400` from the Python
version. It now reads through `Flow.Array.get` and `unwrap_or` instead
(6beb7782). The only other user is `tests/programs/primop/arrays.flx`, which only
prints the result.

Open question: which signature is meant. `-> Option<a>` matches what the
primop does and makes `array_get` a second name for `Flow.Array.get`.
`-> a with Div` matches the declared effect, but needs a primop that returns
the bare element and fails out of range. Either is a typing change, so the
fix needs `cargo xtask verify`.

### KI-144 — On the VM, a fiber on a second worker cannot perform a builtin effect

**Severity:** Medium (loud, and only with more than one worker) · **Area:** VM runtime, async scheduler, effect handlers (`worker_dispatch_loop`, `src/vm/core_dispatch.rs`) · **Verified:** 2026-12-26 (7ca1e5fe, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** rewriting the flaky `multiworker_sleep_both_overlaps` test

With `run_async_with_workers(n)` for `n > 1`, the VM runs fibers on `n - 1`
extra OS threads (`flux-fiber-worker-{w}`, `src/vm/core_dispatch.rs`). A
fiber that runs on one of them and performs `Console` or `Clock` stops the
whole run:

```flux
import Flow.Async exposing (..)

fn left() -> Int with Async, IO {
    print("left")
    1
}

fn right() -> Int with Async, IO {
    print("right")
    2
}

fn body() -> (Int, Int) with Async, IO {
    both(left, right)
}

fn main() with IO {
    let pair = run_async_with_workers(2, body)
    print(pair.0 + pair.1)
}
```

```
"left"
error[E1009]: AsyncError: Adt(AdtValue { constructor: "Panicked", fields:
One(String("unhandled effect: Console (no matching handle block)")) })
```

The fiber on worker 0, the caller's thread, prints. The one placed on
worker 1 does not find the builtin handler, so the handlers `main` runs
under look to be installed only on the caller's thread. With one worker
the program prints `left`, `right`, `3`. It type-checks, and native code
runs it correctly. None of the other multiworker tests notice, because
their fibers only return constants or `sleep`, which goes through the
async backend rather than a handler.

Repro: `vm_fiber_multiworker::multiworker_both_runs_on_two_workers_at_once`
(`tests/vm_runtime/vm_fiber_multiworker.rs`) is ignored for this issue. Its
fibers read `now_ms()` and fail on `Clock` the same way. Run it with
`--run-ignored only`; un-ignoring it is the failing test for a fix.

Not yet known: whether user-defined handlers outside `run_async` are lost
the same way, and whether a fiber that steals or migrates between workers
(`FLUX_FIBER_MIGRATION`) loses them mid-run.

### KI-138 — Natively, malformed JSON reports a different error from the VM

**Severity:** Low · **Area:** native runtime, Flow.Json (`src/runtime/json.rs`, `runtime/c/json.c`) · **Verified:** 2026-10-28 · **From:** merging the VM and native JSON tests into one parity fixture

The VM parses JSON in `src/runtime/json.rs` and native code in
`runtime/c/json.c`. On malformed input they report different messages,
and the C parser does not report where in the input it stopped:

| Input | VM | Native |
|---|---|---|
| `{` | `$: expected string object key` | `$: unterminated object` |
| `[1,` | `$[1]: unexpected end of input` | `$: unterminated array` |

Both reject the input; only `Json.error_message` differs, so a program
that prints or matches on the message behaves differently natively. The
two tests this fixture replaced each checked one backend's message, which
is how the difference went unseen.

Repro: `tests/parity/json_escapes_and_malformed_input.flx` skips its
`llvm` and `llvm_opt` ways for this issue. Deleting that `skip-way:` line is
the failing test for a fix.

### KI-118 — On the VM, `main`'s own body is not run through the Core simplifier

**Severity:** Low · **Area:** VM, optimizer coverage; the cause isn't traced · **Verified:** 2026-10-18 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S13, the `--opt-bisect-limit` exit check

With a wrong `IAdd` fold planted in `src/core/passes/const_fold.rs`, active
only under `--optimize`, `tests/parity/core_disciplined_inline.flx` printed:

```
$ flux --no-cache --optimize tests/parity/core_disciplined_inline.flx            # vm_opt
42
$ flux --no-cache --native --optimize tests/parity/core_disciplined_inline.flx   # llvm_opt
43
```

The fold fired in `main` (`opt-bisect: 49 constant_fold: fold IAdd in main`),
and `main`'s Core and Aether after the passes both held the planted `43`, but
the VM printed `42` and its CFG has no folded literal. Moved into a function
`f` that `main` calls, the same code printed `43` on the VM too, so the VM
runs the simplified Core for other functions but not for `main`'s body.

No program prints anything wrong because of this. The cost is coverage:
`vm_opt` never checks an optimization inside `main`, where many fixtures put
all their code (with the plant above, `parity-check tests/parity --ways
vm,vm_opt` reported no mismatch). `tests/parity/core_inline_outside_main.flx`
puts the same shape in a function so `vm_opt` sees it. Not yet known: where
the VM compiles `main` from instead.

### KI-115 — A cached module with type-class instances is written differently from one run to the next

**Severity:** Low · **Area:** VM bytecode cache; the cause isn't traced · **Verified:** 2026-10-17 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S6, `sweep --determinism --mode cache`

```
$ cargo xtask sweep --determinism --mode cache --out .verify/det/cache
NOT deterministic: 12 cache file(s) differ between two runs
```

Six of the 136 `tests/parity` programs write a different `.fxm` for their own
module on each run, from the same compiler and source:

- `tests/parity/array_instances.flx`
- `tests/parity/either_instances.flx`
- `tests/parity/functor_applicative_monad.flx`
- `tests/parity/imported_constructor_types.flx`
- `tests/parity/list_instances.flx`
- `tests/parity/option_instances.flx`

The `$FLUX_HOME/store` copy of each differs with it. In `list_instances` the
instance methods appear in a different order: one run writes
`__tc_…_Functor_Array_fmap` where the other writes
`__tc_…_Applicative_Array_pure`. The program runs the same either way, but the
cache is not reproducible, and a stale-cache bug would be hard to tell apart
from this.

The `--dump-cfg`, `--dump-core` and `--dump-aether` sweeps of the same files
are deterministic, so the order comes from the cached, per-module path. The
likely place is where instances from imported interfaces are gathered.

S6 fixed the other causes the check found:
- interface maps serialized in hash order;
- a loaded interface's new symbols interned in hash order;
- effect lists in runtime contracts and effect rows;
- an interface's members defined as globals in hash order.

### KI-114 — The VM runs a user effect named `Console` with the builtin handler; native reports it unhandled

**Severity:** Medium · **Area:** Effects, VM; the cause isn't traced · **Verified:** 2026-10-17 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S5, which made untracked skips cite a KI

```flux
effect Console {
    print: String -> ()
}

fn log(msg: String) -> Unit with Console {
    perform Console.print(msg)
}

fn main() -> Unit with Console {
    log("x")
}
```

```
$ flux tests/programs/type_system/failing/43_main_unhandled_custom_effect.flx
"x"
$ flux --native tests/programs/type_system/failing/43_main_unhandled_custom_effect.flx
flux_perform_direct: unhandled effect (htag=0x1)
```

The program declares its own `effect Console`, and nothing handles it. Natively
the `perform` finds no handler, which is what the fixture expects
(`expect: runtime_error`). The VM prints `x` instead, with or without the cache
and with `--optimize`, as if the builtin `Console` handler took the user's
effect. [KI-102](#ki-102) is the same name collision going the other way:
there the user's effect suppresses the builtin handler that the program's own
`print` needs. Not traced.

Parity records the fixture with
`// skip-way: vm, vm_cached, vm_strict, vm_opt: KI-114`.

### KI-113 — A label whose span is in another file is drawn on the reporting file's lines

**Severity:** Low · **Area:** Diagnostics rendering (`Label`, `src/diagnostics/types/label.rs`) · **Verified:** 2026-10-17 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) census c3

```
$ flux --no-cache --root tests/programs/type_system tests/programs/type_system/failing/206_hm_stage2_generic_module_arg_mismatch.flx
error[E300]: Argument Type Mismatch
  tests/programs/type_system/failing/206_hm_stage2_generic_module_arg_mismatch.flx:18:34
   |
14 |
   | - `prepend` expects `Array<String>` as the 2nd parameter
```

The label points at `prepend`'s signature, which is line 14 of
`tests/programs/type_system/TypeSystem/HmGenericModule.flx`, but it is drawn under
line 14 of the importing file (here a blank line; before the fixture's header
was rewritten, a comment line). Labels carry a span and no file, so the
renderer reads every label from the diagnostic's own file. The snapshot
`type_system__failing__206_hm_stage2_generic_module_arg_mismatch.snap` pins
the wrong rendering; fixing this changes it.

Old captured `parity-expected-stderr` blocks in `tests/programs/type_system/failing`
quoted their own comment lines for the same reason.

### KI-112 — A module can use a type it does not import, when the module importing it does

**Severity:** Medium · **Area:** Module system, name resolution (`is_known_annotation_type`, `src/compiler/mod.rs`) · **Verified:** 2026-10-17 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) census c1

```flux
// lib/Flume/Fail.flx — no `import Flow.Result`
module Flume.Fail {
    public fn ok_or_abort<a>(result: Result<a, String>, fallback: a) -> a with Fail { … }
}
```

```
$ flux --no-cache --root lib lib/Flume/Fail.flx
error[E423]: Unknown Type — I can't find a type named `Result`.
$ flux --no-cache --root lib lib/Flume/Resolve/Plan.flx    # imports Flow.Result and Flume.Fail
(compiles, on every way)
```

Compiled alone, `Flume.Fail` is rejected; compiled as a dependency of a module
that imports `Flow.Result`, the same source is accepted. A module's type names
should resolve through its own imports only. `lib/Flume/Fail.flx` is left as
the reproduction; the fix there is `import Flow.Result`.

### KI-110 — Natively, a module file without `main` that imports others fails to link

**Severity:** Low · **Area:** Native backend, linking; the cause isn't traced · **Verified:** 2026-10-17 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) census c1

```
$ flux --native --no-cache lib/Flume/Cli.flx
llvm linker failed: cc failed (exit 1): Undefined symbols for architecture arm64:
  "_flux_main", referenced from: _main in libflux_rt.a
```

The VM compiles and exits 0. The same holds for `lib/Flume/Build/Graph.flx`.
A single module without `main` (`tests/programs/Modules/TestSupport/Math.flx`)
links, so the difference is in how the multi-module native build emits the
entry point.

### KI-102 — A user effect named after a builtin suppresses the builtin's default handler on `--no-cache` VM runs

**Severity:** Medium · **Area:** Effects, module compilation (`wrap_block_with_default_handlers`, `src/ast/route_effectful_primops.rs`; `compile_modules`, `src/driver/run_program/modules.rs`) · **Verified:** 2026-10-16 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S2 triage

```
$ flux --no-cache tests/programs/type_classes/console_logger_example.flx
error[E1009]: unhandled effect: Console (no matching handle block)
  tests/programs/type_classes/console_logger_example.flx:4:5
4 |     print(to_string(Main.run()))
```

The same program prints `1` with the cache, and natively with or without it.
`custom_handled_tracer_example.flx` fails the same way. Both ship their own
`Flow/Console.flx`, which declares `effect Console`. `--optimize` changes
nothing. `foldable_row_poly_example.flx` also fails only under `--no-cache`,
but with a different symptom: see [KI-104](#ki-104).

**Cause.** With `--no-cache`, a multi-module VM run compiles every module in one
shared `Compiler` (`compile_modules`, `src/driver/run_program/modules.rs`). The
cached path builds a fresh `Compiler` per module (`build_module_compiler`,
`src/driver/module_compile.rs`), and so does native. The shared compiler's
`user_declared_effect_names` is never cleared between modules. By the time the
entry module compiles, the example's `effect Console` is in it, and
`wrap_block_with_default_handlers` (`src/ast/route_effectful_primops.rs`) treats
the builtin `Console` as redefined by the user. It does not wrap `main` in the
default `Console` handler, so `main`'s own `print` performs an effect nothing
handles. `--dump-core` shows the entry wrapped in `Process`, `Env`, `Stdin` and
`FileSystem` handlers, with no `Console`.

The cached path passes by accident, not by design: the set is documented as
covering "this module or one of its transitive dependencies", and the example's
`Flow.Console` is a transitive dependency of the entry. The cached path only
preloads direct imports. The underlying defect is that effects are matched by
bare name, so a user's `ConsoleLoggerExample.Flow.Console.Console` is taken for
the builtin `Console`. The progress lines under `--no-cache` name modules by
file stem (`Compiling  Console`), because the serial path never builds an
interface.

Parity records the two fixtures with `// skip-way: vm, vm_strict, vm_opt: KI-102`,
and the cached and native ways still compare.

A program needs no effect of its own to hit this. One that imports both `Flow.Crypto`
and `Flow.Effects`, the library module that declares the built-in effects, fails at its
first `print` in the same way (2026-12-27).

### KI-104 — Under `--no-cache`, an instance method's call to itself passes a dictionary it does not take

**Severity:** Medium · **Area:** Type classes, module compilation (`compile_modules`, `src/driver/run_program/modules.rs`); the cause isn't traced · **Verified:** 2026-10-17 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S3 triage

```flux
// tests/programs/type_classes/FoldableRowPolyExample/Flow/Foldable.flx
public instance Foldable<List> {
    fn fold(xs, init, step) {
        match xs {
            []      -> init,
            [h | t] -> fold(t, step(init, h), step),
            _       -> init
        }
    }
}
```

```
$ flux --no-cache tests/programs/type_classes/foldable_row_poly_example.flx
error[E1000]: wrong number of arguments: want=3, got=4
  at FoldableRowPolyExample.Flow.Foldable.__tc_m36_…_Foldable_List_fold (Foldable.flx:14:31)
```

The program prints `3` with the cache, and natively. `--optimize` changes
nothing. `--strict --no-cache` rejects it with E425 instead. `Foldable<List>`
has no context, so its `fold` takes three arguments; under `--no-cache` the
recursive `fold(t, …)` is called with a dictionary as well. [KI-078](known_issues_resolved.md#ki-078)'s
fix says a method calling itself lowers to a direct call and raises no
constraint, which holds on the cached path.

Like [KI-102](#ki-102), this happens only on the serial `--no-cache` path, which
compiles every module in one shared `Compiler`. The cached path and native build
a fresh one per module. Not yet traced. Compiling the `--no-cache` VM run per
module, as the cached path does, would likely clear both.

Parity records the fixture with `// skip-way: vm, vm_strict, vm_opt: KI-104`.

### KI-103 — Natively, a constructor reached through a module alias fails at run time

**Severity:** Medium · **Area:** Native backend, LIR lowering (`build_native_extern_symbols`, `src/compiler/mod.rs`; `lower_call_expr_aether`, `src/lir/lower.rs`) · **Verified:** 2026-10-16 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S2 triage

```flux
import ModuleMemberShadowsStub.Version as V

fn main() {
    print(V.less(V.Ver(1), V.Ver(2)))   // native: error[E1009]: unwrap called on None
}
```

The VM prints `true`. Natively the call fails at `V.Ver(1)` (column 18), with or
without the cache. `tests/programs/type_classes/module_member_shadows_stub.flx` is the
only program in the repository with this shape, and it gets warning W201 for it.

**Cause.** Core lowers `V.Ver` as a `MemberAccess` on the alias, and ANF binds it
to a temporary before the call. LIR's `MemberAccess` lowering
(`src/lir/lower.rs`, the Core and Aether twins) finds no global map natively and
no qualified extern, because `build_native_extern_symbols`
(`src/compiler/mod.rs`) builds `alias.member` entries only for functions. Its
last fallback is a runtime HAMT lookup followed by `flux_unwrap`, which panics.
The constructor shortcut in `lower_call_expr_aether` only fires when the callee
is itself a `MemberAccess` or an unbound `Var`, not a let-bound temporary.

**Fix direction.** Lower `Alias.Ctor` to the constructor itself in Core
(`src/core/lower_ast/expression.rs`, the `MemberAccess` arm) when the object
names a module and the member one of its constructors. The existing `MakeCtor`
paths then apply. Alternatively, have LIR check `constructor_tags` before the
HAMT fallback. Same-named constructors in two modules ([KI-099](#ki-099)) are
the case to test.

Parity records the fixture with `// skip-way: llvm, llvm_opt: KI-103`.

**Without an alias too** (census c4, 2026-10-17). The full module path fails
the same way, with a different message: `TypeSystem.BoundaryCtor.SomeInt(1)` in
`tests/programs/type_system/failing/150_cross_module_constructor_access_nonstrict_warning.flx`
gets W201, runs on the VM, and natively stops with `error[E1001]: Not A
Function — Cannot call non-function value (got None)`. A `public data` type
fails the same way, so this is not about the constructor being private. Not
traced past that; the `MemberAccess` path above is the likely shared cause.

### KI-006 — I/O uses `String`, so binary data cannot round-trip

**Severity:** Medium · **Area:** `Flow.Fs`, stdlib API surface (`read_file`, `lib/Flow/Fs.flx`) · **Verified:** 2026-12-26 (26f24fef), by reading `lib/Flow/Fs.flx` · **From:** [0178](proposals/implemented/0178_os_capabilities_for_tooling.md) Q7

File I/O reads and writes `String`. `Flow.Http` already uses `Bytes` for
response bodies, so the stdlib is inconsistent — and a binary file cannot survive
a `read_file` / `write_file` round-trip.

This is a **compatibility commitment that hardens with age**: every program
written against the `String` API is one more thing to migrate. Worth deciding
before the surface has real users, not after.

### KI-007 — No streaming reads for large files

**Severity:** Low · **Area:** `Flow.Fs` (`read_file`, `lib/Flow/Fs.flx`) · **Verified:** 2026-12-26 (26f24fef), by reading `lib/Flow/Fs.flx` · **From:** [0178](proposals/implemented/0178_os_capabilities_for_tooling.md) Q6

`Flow.Fs.read_file` returns the whole file as one `String`, so a file's full contents must fit
in memory. `Crypto.sha256_file` streams internally and shows the shape a public
streaming API could take.

### KI-009 — `Http.serve` answers one connection at a time

**Severity:** Medium (the answers are right; clients wait for each other) · **Area:** HTTP server (`accepted_connection`, `lib/Flow/Http.flx`) · **Verified:** 2026-12-26 (26f24fef, `vm` and `llvm`) · **From:** [0174](proposals/0174_async_effect_concurrency.md)

```flux
import Flow.Async exposing (..)
import Flow.Http exposing (..)

fn handler(req) with Async {
    let _w = sleep(400)
    ok(req.path)
}

fn server() -> Unit with Async, AsyncFail {
    let h = serve("127.0.0.1", 24917, handler)
    let _wait = sleep(1500)
    shutdown(h)
}

fn one() -> String with Async, AsyncFail {
    let r = get("http://127.0.0.1:24917/one")
    r.body
}

fn two() -> String with Async, AsyncFail {
    let r = get("http://127.0.0.1:24917/two")
    r.body
}

fn client() -> Int with Async, AsyncFail, IO, Clock {
    let _w = sleep(50)
    let t = now_ms()
    let p = both(one, two)
    now_ms() - t
}

fn body() -> Int with Async, AsyncFail, IO, Clock {
    let p = both(server, client)
    p.1
}

fn main() with IO, Clock { print(run_async(body)) }
```

The two requests are sent together and each handler sleeps for 400 ms. The
program prints about 810 on both backends, so the second request waits for the
first. `accepted_connection` calls `connection_worker`, which runs the
connection to its end, and only then goes back to accept the next one.

This entry used to say that TCP operations block the fiber scheduler. They
don't any more: two readers that accept and read while two writers sleep,
connect, sleep and write finish together in about 605 ms on both backends.

### KI-023 — `exposing` cannot rename, so two modules' same-named types cannot both be used

**Severity:** Low · **Area:** Module system (`ImportExposing`, `src/syntax/statement.rs`) · **Verified:** 2026-08-24

A type may be written in a signature only by its bare name: a qualified type
(`Manifest.Dep`) is a parse error in type position, so the only way to name an
imported type is `import M exposing (Dep)`. But `exposing` has no rename form,
so when two modules each export a type of the same name, a signature can name at
most one of them:

```flux
import Flume.Manifest exposing (Dep)   // Manifest's Dep
import Flume.Resolve exposing (Dep)    // shadows it — no way to name both
```

`Flume.Manifest.Dep` (a manifest entry) and `Flume.Resolve.Dep` (a solver
requirement) are exactly this case.

**Workaround:** keep the two types out of one module. `Flume.Plan` takes the
manifest's dependencies pre-split into `(name, requirement)` pairs rather than
taking `Manifest.Dep` values, so only the resolver's `Dep` is ever named there.
That is a reasonable shape on its own — the caller decides which dependency
kinds enter the build graph — but it was forced, not chosen.

**Why it matters:** it is a naming collision that cannot be worked around
locally; it has to be designed around at the module boundary. The cost grows
with the number of modules, since "some other module might export this name"
is not checkable from where the signature is written.

Two candidate fixes: allow `exposing (Dep as ManifestDep)`, or accept qualified
type names in type position. The second also removes the reason most `Flume`
modules carry a second `exposing` import beside their `as` alias.

### KI-025 — A stale bytecode cache can desync effect-operation symbols

**Severity:** Medium · **Area:** Bytecode cache, effect handlers (`remap_cached_constant_symbols`, `src/compiler/mod.rs`) · **Verified:** 2026-08-24

Effect operations are identified at runtime by interned `Identifier` symbols.
The cache stores raw symbol ids, which are meaningless in a fresh interner, so
`Compiler::remap_cached_constant_symbols` re-interns `PerformDescriptor` and
`HandlerDescriptor` constants by *name* when cached module bytecode is
hydrated.

When a cache entry survives from a **different compiler build**, that remap can
leave the `perform` site and the handler arms holding different symbols for the
same operation, and the handler silently stops matching:

```
error[E1009]: unhandled operation: Fail.fail
```

Instrumenting the arm lookup showed the mismatch directly — the perform site
carried `Symbol(9)` while the only handler arm carried `Symbol(10)`, for the
same name `fail`.

**Reproduced during compiler development**, by running a program against a
cache written by a previous build of `flux`. It does **not** reproduce from a
clean cache: with caches cleared, the same sources run correctly cold, warm,
after editing the entry file, and after adding an operation to the effect
declaration. `--no-cache` always works.

**Consequence.** Rare for users, but a real trap while working on the compiler:
the failure looks like a language limitation ("custom effects don't work across
modules") when it is a stale artifact. `CACHE_EPOCH` guards format changes, not
interner-layout changes.

**Workaround:** `--no-cache`, or clear the cache after changing the compiler.

**Note.** Custom module-declared effects *do* work: an effect declared inside a
module, imported with `import M as M`, and handled with `expr handle M { ... }`
resolves correctly, including the abort path where the handler never calls
`resume`. The handler must scope a call expression directly — wrapping it, as
in `Ok(f(x)) handle E { ... }`, does not install the handler over `f`.

### KI-032 — An unannotated wrapper over a row-polymorphic function does not infer

**Severity:** Medium · **Area:** Effect rows, inference (`unresolved_effect_vars_diagnostic`, `src/compiler/expression.rs`) · **Verified:** 2026-08-24

Making `Flow.List.map` / `filter` effect-row polymorphic
(`f: ((a) -> b with |e)`) let them accept effectful functions, but it broke
*unannotated* wrappers around them:

```flux
import Flow.List as L
fn map(xs, f) { L.map(xs, f) }    // error[E419]: Unresolved Effect Row
```

```
error[E419]: I cannot resolve the effect variable `e` introduced by this call.
  this call leaves an effect variable unconstrained
```

With no annotation on the wrapper there is nothing to fix `|e`, so the
obligation escapes unresolved. Two `vm_tests` cases regressed this way
(`test_list_comprehension_with_guard`, `test_list_comprehension_cons_list`);
they pass against the pre-change `Flow.List` and fail after it — 119/119
versus 117/119.

The two `vm_tests` cases turned out to carry the wrappers as vestigial
scaffolding — list comprehensions are lowered natively, not desugared to
`map`/`filter`/`flat_map` — so removing them restored 119/119. The underlying
inference limitation is unchanged.

**Workaround:** annotate the wrapper, propagating the row explicitly:

```flux
fn map<a, b>(xs: List<a>, f: ((a) -> b with |e)) -> List<b> with |e { L.map(xs, f) }
```

Verified working.

**The trade.** Row polymorphism is what allows an effectful reader to be mapped
over a list at all, which is why `Flow.List` now uses it; the cost is that
point-free wrappers over those functions must carry a signature. Whether
inference should instead default an otherwise-unconstrained row to empty is the
open question — that would restore the unannotated form without giving up the
polymorphism.

### KI-029 — A lambda cannot carry its enclosing function's effects

**Severity:** Medium · **Area:** Effect rows, closures (`check_contract_effect_row`, `src/compiler/expression.rs`) · **Verified:** 2026-08-24

A lambda body is checked against the empty effect row, so calling an effectful
function inside one fails even when the enclosing function declares that
effect. Passing the same function *by reference* works:

```flux
fn check(n: Int) -> Int with Fail { ... }

// Works — direct reference, row propagates through `List.map`'s `|e`.
fn all_direct(xs: List<Int>) -> List<Int> with Fail { List.map(xs, check) }

// error[E400]: Call to `check` requires effect `Fail` in this function signature
fn all_lambda(xs: List<Int>) -> List<Int> with Fail { List.map(xs, \x -> check(x)) }
```

**Consequence.** Any effectful map/filter has to be expressed as a named
function rather than a lambda, so a call needing extra arguments cannot be
written inline — it needs a helper that takes them as parameters. This is the
main source of small named helpers in `Flume.Index` and `Flume.Lock`.

**Workaround:** pass a direct function reference, adding a named helper when
the lambda existed only to close over extra arguments.

### KI-030 — Non-tail recursion overflows the VM at a depth the native backend survives

**Severity:** Low · **Area:** VM, native backend, parity (`MAX_STACK_SIZE`, `src/vm/mod.rs`) · **Verified:** 2026-08-24

Flux has no loops, so every iteration is recursion. Tail-recursive functions are
optimised on both backends, but *non-tail* recursion — the natural shape for
building a list, `[f(head) | recurse(rest)]` — consumes a stack frame per
element, and the two backends tolerate different depths:

| Form | Depth | VM | Native (`--native`) |
|---|---|---|---|
| non-tail | 300k | works | works |
| non-tail | 400k | **`E1009` stack overflow** | works |
| tail + accumulator | 200k | works | works |

The tail-recursive form survives every depth tested on both backends, including
through an effect row (`with Fail`), so tail-call optimisation is applied even
when the function performs effects.

**Consequence.** A program that builds a very long list by non-tail recursion
can pass a native build and fail under the VM. The boundary is high enough
(between 300k and 400k frames) that ordinary programs do not reach it.

**Native has a limit too, and it isn't reported.** Verified 2026-11-05 (f51f8673):
`benchmarks/flux/cfold.flx` with `mk_expr(21, 1)` recurses too deeply in `append_add`.
n=20 runs. At n=21 the VM reports `E1009`, while the native binary dies with signal 10, with
no message and with a 64 MB stack limit as well; `lldb` shows `EXC_BAD_ACCESS` at the stack
guard in `append_add`. The benchmark itself uses n=12.

**A clause that works after `resume` is non-tail too.** Verified 2026-12-03
(`787a0a77`): a loop of performs whose clause is `resume(1) + 1` keeps the
`+ 1` of every turn pending. Natively, with `-O`, 150,000 turns run and
175,000 die with signal 10. The VM runs 300,000 and reports `E1009` at
350,000. Here native code gives out first.

The mstate benchmark is the same case, verified 2026-12-05 (9bb3f0ad):
- Its clauses call what `resume` gives back, so each perform's resume stays
  pending inside the function the clause returns.
- Natively, with `-O`, 500,000 runs and 550,000 dies with signal 10. Without
  `-O`, even 500,000 does, since its frames are larger.
- The VM runs 3,000,000.
- The suite's full size stays at 300,000.

**What actually binds.** Not an allocation failure: the VM stack already grows
on demand. `ensure_stack_capacity_with_headroom` (`src/vm/mod.rs`) resizes by
1.5x or `STACK_GROW_MIN_CHUNK` (4096 slots), whichever is larger, from an
`INITIAL_STACK_SIZE` of 2048. Overflow is the ceiling being reached:

```rust
const MAX_STACK_SIZE: usize = 1 << 20; // 1,048,576 slots
```

The observed boundary fits — roughly 350k frames at about 3 slots each. With
NaN-boxing that ceiling is about 8 MB.

**Prior art.** GHC has the same divergence in kind, and treats it as a constant
factor rather than a defect. GHCi and compiled code share one stack mechanism —
a heap-allocated `StgStack` grown in 32 KiB chunks by `threadStackOverflow`
(`rts/Threads.c:645-706`), bounded by `-K`, which defaults to 80% of physical
memory (`rts/RtsFlags.c:139-150`); 8 MB is only its fallback when memory
detection fails. There is no interpreter-specific limit; a program can still
overflow in GHCi and not when compiled, because bytecode frames are fatter and
unoptimised, so the same depth consumes more of the same budget. Flux's VM/native
gap has the same character.

GHC's chunk *chain*, linked by `UNDERFLOW_FRAME`, exists because a live
`StgStack` cannot be moved once heap pointers refer to it. The VM's stack is a
`Vec` that can be reallocated wholesale, so contiguous growth is both simpler
and sufficient; there is nothing to copy there.

**If the limit ever binds** the change is to `MAX_STACK_SIZE`, not to frame
management — and the part of GHC's design worth taking is that `-K` is a *flag*.
Ours is a hard-coded constant, so the policy is not the user's to set. Raising
it trades a diagnostic with a stack trace for OOM-killer behaviour, which is why
a ceiling is deliberate rather than a limitation.

**Guidance.** For any list whose length is driven by input rather than by a
fixed small bound, use the accumulator form and reverse at the end:

```flux
fn all(xs: List<a>, acc: List<b>) -> List<b> {
    match xs {
        [] -> List.reverse(acc),
        [h | t] -> all(t, [f(h) | acc]),
    }
}
```

Flume's own recursions (dependency lists, lockfile entries, index lines) are
far below the limit and are left in the direct form, which reads better.

**Correction.** This entry previously reported the VM overflowing between 80k
and 120k frames. That was measured with a harness whose `main` never ran — the
test file wrapped `main` in a named module, so the program produced no output
at any depth and every run was read as a failure. Re-measured with a top-level
`main`, the VM reaches 300k. The severity is lowered from Medium accordingly.

### KI-027 — Match on a tuple of two `Result`s is reported non-exhaustive

**Severity:** Low · **Area:** Exhaustiveness checking (`check_match`, `src/ast/type_infer/pattern_coverage.rs`) · **Verified:** 2026-08-24

```flux
match (ra, rb) {
    (Ok(a), Ok(b)) -> Ok(a + b),
    (Err(e), _)    -> Err(e),
    (_, Err(e))    -> Err(e),
}
```

```
error[E015]: Non-Exhaustive Match — 1 missing pattern
```

The three arms do cover every inhabitant: `(Ok, Ok)`, then any `Err` in either
position. The checker does not see that the wildcards close the space.

**Workaround:** nest the matches, or express the combination with
`and_then_result` / `map_result`.

### KI-035 — `Flow.Http` has no TLS, so no HTTPS host is reachable

**Severity:** Medium (a missing feature, reported clearly; another program can do the fetch) · **Area:** `Flow.Http`, runtime (`parse_url`, `src/runtime/http/mod.rs`) · **Verified:** 2026-12-26 (7ca1e5fe, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** [0177](proposals/implemented/0177_package_manager.md) Phase 2 fetching

`parse_url` ([../src/runtime/http/mod.rs:332](../src/runtime/http/mod.rs#L332))
rejects any URL that does not begin with `http://`:

```
error[E1009]: AsyncError: ProtocolError(0, "only http:// URLs are supported in this phase")
```

Plain HTTP works end to end — `Http.get("http://example.com")` returns
`status=200` with a 559-byte body — so this is a missing TLS layer, not a
broken client. There is no `https://` support anywhere in the runtime.

The consequence is that **no real code-hosting or package host is reachable**:
GitHub, GitLab, and crates.io-style registries are all HTTPS-only and either
redirect or refuse plain HTTP. Anything that must fetch over the network has to
shell out to a program that brings its own TLS.

This is why [0177](proposals/implemented/0177_package_manager.md)'s git dependencies fetch
by invoking `git` through `Flow.Process` rather than over `Flow.Http`: the
system `git` binary supplies TLS. The same restriction blocks a future
HTTP-based registry client, which cannot be built until TLS lands.

Two adjacent gaps matter to any future fetcher: `Response.body` is `Bytes` but
I/O is `String`-based ([KI-006](#ki-006)), so an archive cannot round-trip
through the filesystem; and `Flow.Async.run_async` discharges `AsyncFail` only
for a named function, not for a lambda literal.

### KI-037 — A type with the name of an imported module's type fails its exhaustiveness check

**Severity:** Medium (a correct program is refused; renaming one of the types avoids it) · **Area:** exhaustiveness checking (`InferAdtResolver`, `src/ast/type_infer/expression/control_flow.rs`) · **Verified:** 2026-12-26 (574e1c3e, `vm` and `llvm`, with and without `--no-cache`)

```flux
// Pack/Plan.flx
module Pack.Plan {
    public data Outcome { Done(Int), Failed(String), Skipped }
    public fn plan() -> Outcome { Skipped }
}
```

```flux
// main.flx
import Pack.Plan as Plan

data Outcome { Outcome { failed: Bool, message: String } }

fn failed(o: Outcome) -> Bool {
    match o { Outcome { failed, message: _ } -> failed }
}

fn main() with IO {
    print(failed(Outcome { failed: true, message: "x" }))
}
```

```text
error[E015]: Non-Exhaustive Match
Match is not exhaustive: 3 missing patterns.
```

The three patterns are the constructors of `Plan`'s `Outcome`, which this file
doesn't expose. With that type renamed, the program prints `true`.

**Cause.** `InferAdtResolver` gives a type every constructor whose type has the
same bare name, whatever module declares it. [KI-099](#ki-099) is the same
confusion for instances, and giving a type its module would fix both.

This entry used to blame `--no-cache`, because `lib/Flume/Cli.flx` failed with
it and compiled without it. That file compiles now only because `Flume.Plan` has
no `Outcome` any more.

### KI-099 — Two modules' same-named types are one type at a use site

**Severity:** Medium · **Area:** Types, type classes (`TypeConstructor`, `src/types/type_constructor.rs`) · **Verified:** 2026-10-08 · **From:** 0.0.8 Phase 1c

`Two/Label.flx` declares `public class Label<a> { fn label(x: a) -> String }`.
`Two/Shop.flx` and `Two/Game.flx` each declare their own `Item`, and give it
an instance:

```flux
import Two.Label

module Two.Shop {
    public data Item { Item(Int) }
    public instance Label<Item> { fn label(x) { "shop" } }
    public fn make() -> Item { Item(1) }
}
```

```flux
import Two.Label exposing (label)
import Two.Shop as Shop
import Two.Game as Game

fn main() with IO {
    print(label(Shop.make()))   // error[E454]: Multiple instances match `Label<Item>`
    print(label(Game.make()))   // error[E454]
}
```

Both instances compile. Since `c68e385d`, each instance head records the
module that defines it, so the two instances have different keys and
different dictionaries. A **type**, though, is still its bare name
(`TypeConstructor::Adt(Symbol)`). At the use site, `Shop.Item` and
`Game.Item` are the same type, so both instances match.

The fix is to give `TypeConstructor::Adt` the defining module, as instance
heads now have. Every place that builds or compares an ADT type changes, and
so does the `.flxi` format. The workaround is to give the types different
names.

### KI-101 — A bounded function without a complete signature cannot call itself

**Severity:** Low · **Area:** Type inference, dictionary passing (`declared_fn_scheme`, `src/ast/type_infer/function.rs`) · **Verified:** 2026-10-11 · **From:** 0.0.8 plan, step 1e

```flux
fn has<a: Eq>(xs: List<a>, x: a) {
    match xs {
        [h | t] -> if h == x { true } else { has(t, x) },
        _ -> false
    }
}
```

A recursive call instantiates the function's declared signature, bounds
included, so it raises them and passes the function's own dictionaries. Only a
*complete* signature, every parameter and the result annotated, is declared
before the body is inferred. Without the `-> Bool`, `has` is a monotype inside
its own body, and the recursive call raises no `Eq`. Lowering from evidence
then has no dictionary to pass. It reports an internal error naming the call,
rather than building a call one argument short.

No program in `lib/`, `examples/` or `tests/` has this shape. Annotating the
result fixes it. A real fix declares a scheme from the bounds and whatever
annotations there are, or passes a monomorphic recursive call the definition's
own parameters, as GHC's `AbsBinds` do.

### KI-100 — `flux bytecode` compiles one file, without its imports or the prelude

**Severity:** Low · **Area:** CLI (`show_bytecode`, `src/driver/command/inspect.rs`) · **Verified:** 2026-10-08

```flux
fn main() with IO {
    print(sort([3, 1, 2]))
}
```

`flux p.flx` prints `[1, 2, 3]`. `flux bytecode p.flx` stops with E004, "I
can't find a value named `sort`". A file that imports one of its own modules
gets E421 for every imported name.

The subcommand compiles the file on its own: it builds no module graph, and it
loads no prelude. So it only works on a file that uses nothing outside itself.
Its output is therefore not the bytecode `flux` runs. Either build the module
graph as `flux` does, or document it as a single-file tool.

### KI-098 — A generalized helper used at two types loses its representation

**Severity:** Low · **Area:** Core lowering, specialisation (`collect_specializations`, `src/core/lower_ast/mod.rs`) · **Verified:** 2026-09-10 · **From:** G5 / 0187 B1

Generalizing an unannotated definition (G5) replaces a concrete parameter type
with a variable, and a variable carries no `FluxRep`. B1 restores it for a
definition whose call sites all agree on **one** concrete instantiation, by
lowering the body under that substitution. A definition used at *two* types is
still left generalized, and stays despecialised:

```
- ::(h#343:Int, t#344:Box) →        before G5
+ ::(h#343, t#344:Box) →            after G5 and B1
```

Seven such places remain in `tests/snapshots/aether/`, all in `lib/Flow/`
helpers, and they are recorded in the accepted baseline rather than hidden —
`aether_cli_snapshots` is the only suite that shows this, because a
despecialised program still compiles, still runs and still gives the right
answer. A corpus sweep cannot see it; see [KI-062](known_issues_resolved.md#ki-062) for the parity
harness's version of the same blindness.

**Not a correctness bug.** The generated code is slower and allocates more; it
is not wrong.

**The fix is cloning**, which B1 deliberately does not do: specialise a
definition at *each* concrete instantiation and rewrite each call site to its
clone. That is owed to 0.0.8's B2 regardless — generalizing constrained
definitions makes this the common case rather than a seven-site curiosity — so
it is scoped there rather than retrofitted onto B1.

### KI-041 — E1010 and E060 describe unwired overflow behavior

**Severity:** Medium · **Area:** diagnostics (`INTEGER_OVERFLOW`, `src/diagnostics/runtime_errors.rs`; `CONST_OVERFLOW`, `src/diagnostics/compiler_errors.rs`) · **Verified:** 2026-08-26

`INTEGER_OVERFLOW` (E1010) and `CONST_OVERFLOW` (E060) are registered and
documented, but have no construction sites. Their documented behavior is not
currently observable. Reproduce by searching the source for constructors of
both diagnostics; either wire the codes to defined semantics or remove them.

### KI-043 — Workspace field inheritance is incomplete

**Severity:** Medium · **Area:** package manager, workspaces (`workspace_package_version`, `lib/Flume/Schema/Manifest.flx`) · **Verified:** 2026-08-26 · **From:** [0177](proposals/implemented/0177_package_manager.md)

Workspace member discovery, shared cache placement, shared lockfiles, and
version inheritance are implemented. Members cannot yet inherit `license` or
common dependencies from the workspace root.

### KI-044 — Registry hosting and package naming policy are deferred

**Severity:** Medium · **Area:** package registry; not built yet · **Verified:** 2026-08-26 · **From:** [0177](proposals/implemented/0177_package_manager.md)

Flux has no hosted registry yet, so registry ownership, naming, squatting rules,
and the initial hosting policy remain undecided. This is intentionally deferred
until Flux is released and has users; local index and Git workflows remain
available.

### KI-047 — Lockfile v1 serialization needs external compatibility validation

**Severity:** Low · **Area:** package manager, lockfiles (`parse`, `lib/Flume/Schema/Lock.flx`) · **Verified:** 2026-08-26 · **From:** [0177](proposals/implemented/0177_package_manager.md)

The v1 lockfile has deterministic ordering, inline checksums, and format
preservation, but it has not yet been validated against real multi-contributor
merge-conflict patterns. The format should remain stable while this evidence is
collected.

### KI-048 — Windows store path limits are not validated

**Severity:** Medium · **Area:** package store, Windows (`entry`, `lib/Flume/Build/Store.flx`) · **Verified:** 2026-08-26 · **From:** [0177](proposals/implemented/0177_package_manager.md)

The store layout has not been tested against long package names, compiler ABI
segments, and nested target paths on Windows. A path-shortening strategy may be
needed before Windows becomes a supported package-manager target.

**Partly addressed 2026-09-05.** One case was reached in practice: a git
checkout directory was named after the whole URL with its separators
flattened, so a `file://` URL naming a deep directory produced a segment long
enough to push the checkout past the 260-character limit, and `git clone`
failed with "Filename too long". `Flume.Source.Git.slug` now names it
`<repo>-<8 hex of the URL digest>`, bounded by the repository's own name
whatever the URL's length. The rest of the entry stands: package names, ABI
segments and target paths are still unmeasured.

### KI-049 — One-version-per-package remains a linker limitation

**Severity:** Medium · **Area:** package resolver, linker (`consistent_with_picks`, `lib/Flume/Resolve/Solver.flx`) · **Verified:** 2026-08-26 · **From:** [0177](proposals/implemented/0177_package_manager.md)

The resolver permits only one version of a package name in a graph because the
current linker uses flat global names. Per-package symbol mangling would be
required before semver-incompatible duplicate versions can be supported safely.

### KI-054 — An imported contextual instance method is declared one parameter short natively

**Severity:** Low · **Area:** type classes, native backend (`preload_imported_instance_schemes` and `native_function_arity`, `src/compiler/mod.rs`) · **Verified:** 2026-08-31 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

`build_public_class_method_scheme`
([`src/compiler/mod.rs`](../src/compiler/mod.rs)) rebuilds an imported instance
method's scheme from the *class* method signature and ends in `generalize(...,
&HashSet::new())`, so `Scheme.constraints` is always empty — the instance's
`context` is dropped. `native_function_arity` derives an extern's arity from
exactly those constraints, so a contextual instance method is registered with
only its declared parameters:

```
extern __tc_Encode_Int_encode        arity=1 constraints=0   # correct
extern __tc_Encode_List<a>_encode    arity=1 constraints=0   # takes 2
```

The definition takes one leading dictionary per context entry, prepended by
`context_dict_param_names` in
[`class_dispatch.rs`](../src/types/class_dispatch.rs). Concrete instances have
an empty context and are unaffected.

**Not currently observable.** `resolve_external_symbol` ignores the `arity`
field for a direct extern call, and both the flat (`encode([1, 2])`) and nested
(`encode([[1, 2], [3]])`) cases were verified to behave identically with and
without a correction. It is recorded because it is a real disagreement between
what the extern declares and what the callee takes, in the area KI-051 came
from, and because the VM masks the same class of mismatch behind a deliberate
fixup for `__tc_*` closures in
[`vm/function_call.rs`](../src/vm/function_call.rs) — so nothing would catch it
if a code path started honouring the field.

### KI-055 — Native builds emit an unreferenced forwarding copy of every module-owned class method

**Severity:** Low · **Area:** type classes, native backend (`generated_instance_method_alias`, `src/compiler/mod.rs`) · **Verified:** 2026-09-01 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

A module-owned instance method is emitted twice: the real definition inside its
module, and a file-scope bare-name forwarding alias
(`generated_instance_method_alias` in
[`src/compiler/mod.rs`](../src/compiler/mod.rs)). The alias exists so VM dispatch
can keep using the canonical short name — `emit_instance_method_aliases`
([`compiler/passes/codegen.rs`](../src/compiler/passes/codegen.rs)) overwrites
the bare global with the module's function at load time via `OpSetGlobal`.

The native backend has no such load step, so the alias is compiled as a real
function. Both copies are exported, and their qualified names collide whenever a
single-segment module shares its file's stem — resolved by the name-claiming
de-duplication in [`src/lir/lower.rs`](../src/lir/lower.rs), which gives the
second claimant a `_1` suffix:

```
_flux_Alpha___tc_m5_416C706861_Render_Int_render
_flux_Alpha___tc_m5_416C706861_Render_Int_render_1     ← the alias
_flux_Alpha_render
_flux_Alpha_render_1                                   ← the stub's alias
```

**Measured: zero references to the `_1` copies across every object in the
build**, while each is still exported as `T`. `main.o` resolves straight to the
module-qualified definitions, as it should. So natively the alias is dead
exported code, and de-duplication is suppressing a symbol nothing wants.

GHC has no analogue. A dictionary function there is one top-level binding with
one name derived from `(module, unique)`; nothing resolves dfuns by short name,
so there is nothing to alias. Not emitting the alias natively is therefore the
more GHC-faithful shape, not a departure from it.

**Fix:** skip the alias in native lowering, where the module already exports the
qualified symbol, and keep the de-duplication as a backstop rather than the
mechanism. Marking generated aliases structurally — a flag on the def rather
than a name prefix — would let lowering handle them deliberately instead of
discovering the clash by string equality.

Not urgent: the emitted programs are correct, and the cost is object size plus
one call hop per native class-method dispatch. Recorded so the measurement above
does not have to be re-derived.

### KI-056 — Two module files sharing a stem collide natively

**Severity:** Medium · **Area:** native backend, module linking (`collect_module_paths`, `src/lir/lower.rs`) · **Verified:** 2026-09-01

Two modules in different directories whose *files* share a stem fail to link:

```
examples/.../QualifiedClassId/Alpha/Render.flx    module QualifiedClassId.Alpha.Render
examples/.../QualifiedClassId/Beta/Render.flx     module QualifiedClassId.Beta.Render
```

```
ld: 105 duplicate symbols
```

The module-qualified names are distinct (`QualifiedClassId_Alpha_Render_…` vs
`…_Beta_…`), so the module's own functions are fine. The collision is in the
*file-scope* definitions each module carries — chiefly its private copies of the
built-in instance methods (`__tc_Show_Int_show`, `__tc_Ord_Int_gt`, …), which
`collect_module_paths` in [`src/lir/lower.rs`](../src/lir/lower.rs) qualifies
with the entry file's **stem**. Both files are `Render.flx`, so both produce
`flux_Render___tc_Show_Int_show`.

The stem is a reasonable guard against clashing with C runtime primops
(`flux_sum` in `libflux_rt.a`) but is not unique across a project — only the
module path is. Deriving the qualifier from the module path, and falling back to
the stem only for a file that declares no module, would remove the collision.

Discovered while adding `tests/programs/type_classes/qualified_class_id.flx`, which
was written with both modules in `Render.flx` and had to be restructured to
distinct stems to compile natively. The VM is unaffected.

### KI-068 — A bare `Compiler` cannot supply the standard classes' instance bodies

**Severity:** Low · **Area:** type classes, embedding (`register_prelude_classes`, `src/types/class_env.rs`) · **Verified:** 2026-09-02

Proposal 0179 Stage 8 moved `Eq`, `Ord`, `Num`, `Show` and `Semigroup` out of
Rust and into `lib/Flow/*.flx`, deleting the `builtin_method_body` generation
that used to synthesize `__tc_Ord_Int_lt` and friends into *every* compilation
unit. Their implementations now exist only where those modules are compiled.

A `Compiler` constructed directly — no module graph, no driver — therefore
cannot build a working program that uses them. `ClassEnv::register_prelude_classes`
puts the classes and instances in the environment, so inference and dispatch
succeed, but no implementation is generated. For a *contextual* instance the
failure is visible at compile time: `Ord<Int>` is `Eq<Int> => Ord<Int>`, its
dictionary is a constructor, and `build_contextual_dictionary_expr` bails when
the mangled method names are not interned, so the definition is skipped and the
reference reports `E004 I can't find a value named '__dict_..._Ord_Int'`. A
non-contextual instance such as `Num<Int>` is emitted as a plain tuple of
external references and compiles, but would not link or run.

Every real path is unaffected — the driver, `flux --test`, and the REPL all
compile the `Flow` modules, and `fn max_of<A: Ord>(x: A, y: A)` using `>` works
on both backends and under `--no-cache`. Only a directly constructed
`Compiler` is affected, which is a test and embedding concern.
Two tests drive the real binary for this reason:
`generic_ord_operator_compiles_without_strict_types` in
`tests/type_inference/constrained_type_params_integration.rs`, whose doc comment
records why its `Eq`/`Num` siblings can still use a bare `Compiler`, and
`polymorphic_operator_dump_core_uses_named_class_methods` in
`tests/core_ir/ir_pipeline_tests.rs`, which needs a Core dump and so goes
through `--dump-core --no-cache`.

Restoring the capability means making the prelude modules' instance statements
available to a unit that has no imported implementation — not reinstating the
Rust bodies, which Stage 8 removed deliberately so there is one source of
truth.

### KI-074 — A lowercase class name is declarable but unusable in a `where` clause

**Severity:** Low · **Area:** Parser (`peek_starts_class_constraint`, `src/syntax/parser/statement.rs`) · **Verified:** 2026-09-03 · **From:** syntax reference audit

```flux
class sz<a> { fn size_of(x: a) -> Int }              // accepted
fn twice<a>(x: a) -> Int where sz<a> { ... }         // error[E034]
```

`peek_starts_class_constraint` ([statement.rs](../src/syntax/parser/statement.rs))
distinguishes a signature-position `where` constraint from a `where x = expr`
local binding by testing whether the next identifier begins with an uppercase
letter. A lowercase class therefore cannot be written in the `where` spelling,
though `<a: sz>` still works.

The diagnostic compounds it: the error blames a missing function body ("This
looks like the function body… Try adding `{` after the function signature")
rather than naming the real rule.

**Either** reject a lowercase class name at its declaration, **or** stop
inferring class-ness from capitalisation. Accepting the declaration and then
refusing the use is the one combination that should not stand.

### KI-075 — `<a: C>` on a multi-parameter class suggests an instance that cannot be written

**Severity:** Low · **Area:** Diagnostics / type classes (`classify_constraint`, `src/types/class_solver.rs`) · **Verified:** 2026-09-03 · **From:** syntax reference audit

```flux
class Convert<a, b> { fn convert(x: a) -> b }
fn via<a: Convert>(x: a) -> String { convert(x) }
```

```
error[E444]: No instance for `Convert<Int>`
Hint: Add an instance: `instance Convert<Int> { ... }`
```

The hint proposes a one-argument instance of a two-parameter class, which is
itself a parse error. The real problem is that the `<a: C>` sugar always means
`C<a>` and cannot supply a second argument, so the constraint is unwritable in
this spelling; `where Convert<a, b>` is what the user needs.

The diagnostic should say so — that the class takes two parameters and the bound
sugar reaches only one — rather than suggesting an impossible declaration.

### KI-084 — A bare `Compiler` cannot build a dictionary for a contextual prelude instance

**Severity:** Low · **Area:** Compiler harness / LSP (`register_prelude_classes`, `src/types/class_env.rs`) · **Verified:** 2026-09-04 · **From:** Proposal 0183

A `Compiler` built directly — `Compiler::new_with_interner` plus
`compile_with_opts`, with no module graph — rejects any program that needs a
dictionary for a *contextual* instance of a prelude class:

```flux
fn big<A: Ord>(x: A, y: A) -> Bool { x < y }

fn main() { big(8, 2) }
```

```
error[E004]: I can't find a value named `__dict_m8_466C6F772E4F7264_Ord_Int`.
```

The same program compiles and runs through the driver, which is the path the
CLI, the test runner and every real compilation take. Only the bare-`Compiler`
harness is affected: unit tests that build one directly, and the LSP's
"view Core IR" / "view bytecode" commands (`crates/flux-lsp/src/handlers/view.rs`),
which show the error text in place of the dump. Ordinary LSP diagnostics,
hovers and completion do not use it.

**Cause.** `ClassEnv::register_prelude_classes` parses `lib/Flow/Eq.flx` and its
siblings for their *declarations*, so the class environment knows every prelude
class and instance. It never compiles their *bodies*, so no
`__tc_<class>_<type>_<method>` symbol is interned. `emit_dictionary_defs`
(`src/core/passes/dict_elaborate.rs`) needs all of a dictionary's slots or none
— a short tuple would read every later slot at the wrong index — so it emits no
def for any prelude instance. For a plain instance that is harmless: the
dictionary is a tuple of external references and the reference resolves against
the predeclared global. For a contextual instance the dictionary is a
*constructor*, the reference is a call, and nothing defines it.

`Compiler::predeclare_instance_dictionary_globals` does not cover the gap: it
demands only classes some *visible* binding constrains, and in this harness
`type_env.visible_bindings()` is empty at Phase 2. Declaring a global for every
known instance closes the error, but the global is then never stored, which
turns a compile error into a run-time nil — worse, not better.

**Not a regression.** `Ord` has had this since Proposal 0179 Stage 8 made it
`Eq<a> => Ord<a>`; verified failing at `f8d8f585^`. Proposal 0183 moved `Num`
into the same position by giving it `Add` as a superclass, which is why
`tests/type_inference/constrained_type_params_integration.rs` now runs its two
`Num` cases through the driver, as the `Ord` case already did.

**Fix would be** to compile the prelude bodies in this harness, or to fall back
to direct dispatch when a unit cannot define the dictionary it references.
