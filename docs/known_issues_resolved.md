# Resolved known issues

Issues from [`known_issues.md`](known_issues.md) that are fixed, couldn't be
reproduced or were decided. They stay here because code, tests and
commit messages cite their numbers. That file has the conventions for both.

## Resolved

### KI-417 — With `-g` on the VM, nested functions that call each other and perform an effect crash the VM — FIXED 2027-01-02

**Severity:** Medium (the VM itself panics, only with `-g`) · **Area:** the VM's AST compiler (`compile_mutual_rec_group`, `src/compiler/statement.rs`) · **Verified:** 2027-01-02 (`main` at 0bd6e3a3 and `fix/typed-lint-exemptions`) · **From:** running every parity fixture with `-g`, for [KI-416](#ki-416)

```flux
fn main() with IO {
    fn ping(n: Int) -> Int with IO { if n == 0 { 0 } else { pong(n - 1) } }
    fn pong(n: Int) -> Int with IO {
        print("pong")
        ping(n)
    }
    print(ping(2))
}
```

It should print `"pong"` twice and then `0`, and does without `-g`. With `-g` it stops
with "index out of bounds: the len is 0 but the index is 0" in `src/vm/dispatch.rs`, where
a function reads a variable it has captured: `OpGetFree` finds none.
`tests/parity/effect_unannotated_function_value_declared_ki409.flx` fails the same way.

It works without the `print`, and with one function that calls itself.

**Workaround:** move the functions to the top level.

**Fixed 2027-01-02:** each of these functions builds the closures of the others when it
is called, from what it captured itself. So all of them need to capture the same things,
and the list was made from the names in the source before any of them was compiled.

Some captures have no name in the source. `print` reads the handler that `main` holds,
and `+` in a generic function reads its class instance. So a generic function around the
nested ones crashed too, with no effect at all. The list now comes from the compiled
functions, and the code that builds the closures goes after the body, where it is known.

**Why no test had caught it:** no test ran such a program on the VM with `-g`, and
without `-g` the CFG compiler's code runs. `tests/debug/vm_debug_build_tests.rs` runs
several with and without `-g`, and
`tests/parity_debug/nested_recursion_with_effect_ki417.flx` stops in one.

### KI-412 — Indexing an empty list stops the program instead of giving `None` — FIXED 2027-01-02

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

**Fixed 2027-01-02:** an index on the empty list gives `None` in both functions.

**Why no test had caught it:** `tests/parity/collection_list_index.flx` indexes past the
end of lists that have elements, never an empty one.
`tests/parity/index_empty_list_ki412.flx` does.

### KI-416 — The VM debugger can't stop inside a function that takes a class dictionary — FIXED 2027-01-02

**Severity:** Medium (a breakpoint moves to another function) · **Area:** the VM's choice of compiler for a function (`src/compiler/statement.rs`) · **Verified:** 2027-01-02 (`main` at 0bd6e3a3 and `fix/typed-lint-exemptions`) · **From:** the changed debug-info snapshots of `fix/typed-lint-exemptions`

```flux
fn twice<a: Add>(x: a) -> a {
    let y = x + x
    y
}

fn main() with IO { print(twice(2)) }
```

```
> break 3
no code on line 3; breakpoint at twice.flx:6
```

A breakpoint in `twice` moved to the next function, and its variables couldn't be
seen. lldb stopped in the right place.

With `-g` the AST compiler compiles a function, because it knows where each statement
starts. A function that takes a dictionary was left to the CFG compiler, which doesn't.
That was rare while only a constraint in the signature made one. Since 2027-01-01 every
helper without a signature that uses `+`, `*` or `==` on a type it doesn't know is one.

**Fixed 2027-01-02:** with `-g` the AST compiler compiles these functions too. Two
things were missing in it, both for a call in tail position. A constrained call in the
argument of a self tail call got no dictionaries (`compile_tail_call_argument`), and a
tail call that passes dictionaries wasn't compiled as one, so a long loop overflowed
the stack.

**Why no test had caught it:** no debugger test stopped inside such a function.
`tests/parity_debug/generic_helper_ki416.flx` does, in both debuggers, and
`tests/parity/tail_call_passes_a_dictionary_ki416.flx` covers the tail calls.

### KI-390 — With `-g`, a constructor built in the argument of a self tail call is a false arity error — FIXED 2027-01-02

**Severity:** Medium (a correct program doesn't compile, only with `-g`) · **Area:** the VM's AST compiler (`compile_tail_call_argument`, `src/compiler/expression.rs`) · **Verified:** 2026-12-30, at d1a23bf0, on the VM and natively, with and without `-O`, and on the VM with `-g` · **From:** checking `-g` for [KI-279](#ki-279)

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

**Fixed 2027-01-02:** `compile_tail_call_argument` tries a constructor call first, as
the code for any other call does. The dictionaries of a constrained call were missing
there as well ([KI-416](#ki-416)).

**Why no test had caught it:** no test ran ordinary programs with `-g` on the VM.
`a_debug_build_prints_what_any_other_does` (`tests/debug/vm_debug_tests.rs`) now does,
for five fixtures.

### KI-325 — A nested function that calls a constrained one at the enclosing function's type fixes that type to `Int` — FIXED 2027-01-02

**Severity:** Medium (loud, but a correct program is refused) · **Area:** Type inference, generalising a nested definition; the cause isn't traced · **Verified:** 2026-12-23 (`main` at 8b54e7ee and `feat/typed-core-p2`) · **From:** [KI-090](#ki-090)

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

**Fixed 2027-01-02:** it was any `let` or nested function that uses `Num`, not only a
call of a constrained function. `fn square(x) { let y = x * x; y }` took only an `Int`
too, and refused its own signature if it had one. Before a binding is made generic, a
`Num` type that nothing can settle becomes `Int`. `decide_quantification`
(`src/types/quantify.rs`) counted the types of the scope *around* the binding among
those, though the callers of that scope settle them. They are now left alone.

A top-level function written as `let f = \x -> …`, with arithmetic in a `let` and no
use in the program, is now refused (E430). Without the inner `let` it already was.

**Why no test had caught it:** the tests of generic arithmetic wrote it as the
function's last expression, without a `let`. Since 2027-01-01 a helper without a
signature is generic, which made this common: a helper that calls another through a
`let` had worked at `Float`, and stopped doing so. The debug-info snapshots led to it.
Pinned by `tests/parity/type_arithmetic_in_a_let_ki325.flx`.

### KI-179 — Without `--strict`, `[]` is accepted as an argument of any type, and natively nothing checks it — FIXED 2027-01-02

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

**Fixed 2027-01-02:** a pair of types that can never be equal is an error, whatever
part of it isn't known yet: E300, or E301 for a type that would hold itself.
Three places decided this, each with its own rule for when to say nothing. Now one
does, `unify_pair` (`src/ast/type_infer/mismatch.rs`).

Two kinds of pair are not errors:
- An associated type over a type that isn't known, such as `Element<_>` beside
  `Int`, can still turn out to be equal. The pair waits until the end of
  inference and is compared again there. A lambda that adds to
  `first_of(xs)` was refused before, and now compiles.
- A function may perform fewer effects than it is allowed to, as in
  `both(left, right)` with a `left` that performs none. Accepting that also
  skipped the rest of the two types, so its result could be declared to be a
  `String` when it was an `Int`. The types are now compared apart from the
  effects.

Two programs in the repository relied on it. `Flow.Http`'s streaming server took
a body of any type `a` and read it as a stream, so its signatures now say
`Stream<String>`. A parity fixture wrapped `Some` around a value of its own type
150,000 times, which no type describes, and now uses a recursive data type.

No test had caught it because inference was written to stay silent here, and the
programs that depended on that ran correctly. The fuzzer writes only programs
whose types agree.

### KI-341 — A function is generalised over the type of an unannotated helper it calls, and a use that disagrees is an internal error — FIXED 2027-01-02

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

`dbl` raised a constraint and had no signature, so it had one type, which `dbl(2)`
made `(Int) -> Int`. `wrap` passes `x` to it, so it should have had one type too.
Instead `wrap` was generic: inference looked for the type variables of the functions
around it in their types as they were stored, and missed that `x`'s variable had
since become part of `dbl`'s type.

**Fixed** in two parts. Inference now looks at those types as they are at that
moment, as it already did for a `let` ([KI-096](#ki-096)). On its own that would have
refused `wrap("a")`, and with it every program that worked because of the mistake, so
a function without a signature is now generic over its operators too, and the program
above prints `4` and `"aa"`. The typed lint had skipped the type variables this left
out of place, and now checks them all. Test:
`toplevel_nested_helper_shares_an_outer_type_ki341.flx`.

### KI-366 — An operator in an imported function without annotations ignores the type's instance — FIXED 2027-01-01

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

This printed `false`, though the instance says every `W` equals every other. `same`
worked on any type, but nothing in it asked for an `Eq` dictionary, so callers passed
none and `==` compared the values field by field. With `+`, a type that has its own
`Add` stopped the program with E1009. A call in `same`'s own file was right, since
`same` then had the type that call gave it.

**Fixed** by inferring the bound, as if `fn same<a: Eq>(a: a, b: a) -> Bool` were
written. A function without a signature is now generic over the operators and class
methods it uses, and each call passes the dictionary for its own type. Within one
file, Core makes a copy for each built-in type, so `==` on two Ints is still one
instruction. The tests hadn't caught it because those of imported helpers used only
built-in types. Test: `import_helper_without_a_signature_ki366.flx`.

### KI-101 — A bounded function without a complete signature cannot call itself — FIXED 2027-01-01

**Severity:** Low · **Area:** Type inference, dictionary passing (`declared_fn_scheme`, `src/ast/type_infer/function.rs`) · **Verified:** 2026-10-11 · **From:** 0.0.8 plan, step 1e

```flux
fn has<a: Eq>(xs: List<a>, x: a) {
    match xs {
        [h | t] -> if h == x { true } else { has(t, x) },
        _ -> false
    }
}
```

Without the `-> Bool`, `has` had no scheme yet inside its own body, so the recursive
call raised no `Eq`, and lowering had no dictionary to pass. It reported an internal
error that named the call. A complete signature, with every parameter and the result
annotated, is declared before the body is inferred, so that always worked.

**Fixed** by completing such a call once the function's scheme is known: it is at the
function's own types, so it passes on the function's own dictionaries. The same holds
for functions that call each other. No program in `lib/`, `examples/` or `tests/` had
this shape, and two unit tests expected the error. Tests:
`toplevel_helper_without_a_result_type_calls_itself_ki101.flx` and
`a_function_without_a_complete_signature_passes_its_dictionary_to_itself_ki101`.

### KI-322 — `.0` on a value that isn't a tuple compiles — FIXED 2027-01-01

**Severity:** High (natively a silent wrong value, or a crash) · **Area:** `infer_tuple_field_access_expression` (`src/ast/type_infer/expression/access.rs`) · **Verified:** 2026-12-23 (`feat/typed-core-p2`, `vm` and `llvm`) · **From:** the typed Core lint of proposal 0213, on an example program

```flux
fn main() with IO {
    let xs = [|1, 2|]
    print(xs.0)          // VM: E1004. Native: prints false
    print(xs.0 + 0.5)    // Native: SIGSEGV
}
```

When the object's type was known and wasn't a tuple, inference gave the
projection an unknown type and reported nothing. It couldn't be an error,
because indexing could give a value the wrong type ([KI-321](known_issues.md#ki-321)),
so a projection that looked wrong could be right.

**Fixed** by reporting it as E495, now that indexing gives the right type. In a
function without a signature, a wrong call gets the same error. The opposite
mistake is fixed too: `snd(head_of(xs))` was refused with E491 when the tuple came
from an associated type, because the check looked at the type before the
instance's answer was put in. No test had caught either, because the tests of
`.0` used only tuples and values of unknown type. Tests:
`tuple_field_of_no_tuple_ki322.flx` and
`tuple_field_of_an_associated_type_ki322.flx`.

### KI-410 — An `assert_throws` that isn't a function's last expression is deleted, so a failing test passes — FIXED 2027-01-01

**Severity:** High (a test that should fail passes) · **Area:** which primitives a Core pass may drop (`primop_effect_class`, `src/core/passes/helpers.rs`) · **Verified:** 2027-01-01 (054dc5fc, `vm`; 57522034, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** planning Phase 4 of proposal 0213

```flux
import Flow.Assert exposing (..)

fn main() with IO {
    assert_throws(\() -> 1, "boom")
    print("after")
}
```

The function doesn't panic, so the program should stop with E1009. It printed
`"after"` and succeeded. `let _ = assert_throws(...)` was lost too, and so was what
the function does, such as printing. `Flow.FTest.throws` never checked anything,
because its call ends in `;`. As a function's last expression, the same call
worked.

The passes drop a `let` that nothing uses if its value does nothing. They decided
that for a primitive by its effect label, and took one without a label as
something that only computes. `assert_throws` is such a primitive and has no
label. Neither have the task, fiber, channel, TCP and HTTP ones, but the library
calls those through functions, which the passes keep.

**Fixed** by listing the primitives that only compute (`only_computes`). One without a label that
isn't on the list is kept, so a new primitive is never dropped by default. Tests:
`assert_throws_statement_fails_ki410.flx`, `assert_throws_statement_runs_ki410.flx` and
`a_primitive_is_dropped_only_if_it_just_computes_ki410`.

### KI-372 — An instance's method may do IO that its class doesn't declare — FIXED 2027-01-01

**Severity:** High (a function typed as pure prints) · **Area:** type classes: the check of an instance's effects (`src/compiler/passes/class_method_effects.rs`) and of a method's body (`src/ast/type_infer/effects.rs`) · **Verified:** 2026-12-27 (8c512f57, `vm`, `vm_cached` and `llvm`) · **From:** fixing [KI-353](#ki-353)

```flux
class Greet<a> { fn greet(x: a) -> Int }
instance Greet<Int> { fn greet(x) with IO { print("side effect"); x } }

fn pure_caller(n: Int) -> Int { greet(n) }
fn main() with IO { print(pure_caller(1)) }
```

Every way printed `"side effect"` and `1`. The class says `greet` is pure, and `pure_caller` was
typed pure from that. An instance's method or a class's default one that printed without declaring
`IO` was accepted too.

There were two causes. Proposal 0151 made a class's effects a minimum that an instance could add
to, and meant a call to need what its instance adds. A call through a bound,
`fn f<a: Greet>(x: a) -> Int { greet(x) }`, can't know its instance, so that could never hold. And
the compiler didn't check a method's calls of functions like `print`, though it did check a
`perform` and calls of the program's own functions.

**Fixed** by taking Haskell's rule. A class's effects are the most its instances may have:

- An instance's `with` that adds an effect is refused with E452, which used to report the
  opposite, an effect left out.
- A method without a `with` has its class's effects, and no longer has to repeat them. One may
  declare fewer.
- Inference holds each method's body to them, default methods included, and reports E400.

A program whose instance did more than its class has to declare the effect in the class. In this
repository only the `EqAuditLogExample` program did. Tests:
`class_method_undeclared_effect_ki372.flx`, `class_method_declared_effect_ki372.flx` and
`module_scoped_classes_tests.rs`.

### KI-409 — A function without annotations hides its effects when it is used as a value — FIXED 2027-01-01

**Severity:** High (an undeclared effect is accepted silently) · **Area:** the effect rows inference gives a function without a `with` (`src/ast/type_infer/effects.rs`, `src/ast/type_infer/function.rs`) · **Verified:** 2027-01-01 (5af63c1c), on the VM · **From:** the typed lint's effect rules

```flux
fn log_line(msg) { print(msg) }

fn quiet(x: String) -> Unit {
    let f = log_line
    f(x)
}

fn main() with IO { quiet("printed") }
```

`quiet` should be refused with E400, as it is when it calls `log_line(x)`. It compiled, and
printed `"printed"`. The same happened with the function in a list, and with one that performs an
effect of the program's own.

A function with no annotations may leave out its `with`, and the compiler works out what it does
(`infer_unannotated_function_effects`, `src/compiler/mod.rs`). It does so only for calls by name.
Inference gave the function's type no effects, so its check of calls through function values
([KI-272](#ki-272)) had nothing to report.

**Fixed** in inference. A function with no annotations and no `with` has the effects its body
needs in its type, less those it handles. So does a nested function without a `with`, which may do
what the function around it may. Functions that call each other share a row variable until the last
of them is inferred. A top-level function with an annotation and no `with` still does nothing, and
what its body does is reported there. Tests: `effect_unannotated_function_value_undeclared_ki409.flx`
and `effect_unannotated_function_value_declared_ki409.flx`.

### KI-272 — A call through a function value never needs its effect, so a function can do IO without declaring it — FIXED 2026-12-31

**Severity:** High (an undeclared effect is accepted silently) · **Area:** effect checking of calls whose callee isn't a named function: `resolve_call_contract` in `src/compiler/expression.rs`, and the effect rows of `src/ast/type_infer/effects.rs` · **Verified:** 2026-12-10, at e0a71844, on both backends · **From:** writing the probes for [KI-271](#ki-271)

```flux
fn noisy() -> Int with IO { print("x"); 1 }

fn f() -> Int { let g = noisy; g() }

fn main() with IO { print(f()) }
```

`f` should be rejected with E400, as it is when its body is `noisy()`. It
compiles, and prints `"x"`. These are accepted too:

- a parameter: `fn run(g: () -> Int with IO) -> Int { g() }`, also with the
  call inside an `if`;
- a row-polymorphic parameter: `fn twice(g: () -> Int with |e) -> Int { g() }`;
- `run(noisy)` in a function that declares nothing, which then has no trace
  of IO at all;
- a field: `(noisy, 1).0()`.

A lambda passed directly is caught, because its body is checked against the
function around it. The compiler finds what a call needs by looking up the
contract of the callee's name, and a function value has none. Its type does
carry the effects, so the check belongs in inference. This isn't KI-271,
which loses a call to a *named* function: here neither of the VM's compilers
reports it. Examples: `.verify/ki272/`.

Fixing it showed more ways to lose an effect:

- a call by name that hands on a `|e`: `fn f(g: (() -> Int with |e)) -> Int { twice(g) }`;
- a nested function's `with |e`, which was a new variable instead of the `|e`
  of the function around it;
- an unannotated callback, `fn ap(f) { f() }`: `ap(noisy)` was found to be a
  mismatch, but wasn't reported because the result's type wasn't known;
- a call by name given the function value in a lambda, `twice(\() -> g())` or
  `List.map(xs, \x -> g(x))`, or as an unannotated parameter beside a typed
  one. The compiler takes what a `|e` stands for from the arguments as they
  are written, and neither says it there.

**Fixed** in inference (`src/ast/type_infer/effects.rs`). A call through a
function value is checked against the effects of the function around it once
that function's body is done, when the callee's row is known, and is reported
with the E400 inference already had. A `|e` that the function doesn't declare
is reported for calls by name too, and so is an effect that reaches one only
through its `|e`. A lambda's type now has the effects its
body needs, and an unannotated callback that is called has to fit what the
function declares. The compiler's own check of calls by name is unchanged.

Programs that relied on the hole are refused now. In the library,
`Flow.Http`'s servers declare their handler's `| e`, and the helpers in
`List.map` and `List.filter` declare `|e`. What the library's own signatures
still hide is [KI-408](known_issues.md#ki-408). Tests:
`effect_function_value_undeclared_ki272.flx` and
`effect_function_value_declared_ki272.flx`.

### KI-407 — A function whose callback's type is written with a type alias can't declare the callback's `|e` — FIXED 2026-12-31

**Severity:** Medium (a valid program is refused) · **Area:** type aliases (`src/ast/expand_type_aliases.rs`) and the effect check of calls by name (`collect_contracts_from_statement`, `src/compiler/mod.rs`) · **Verified:** 2026-12-31 (29697202), on the VM · **From:** fixing [KI-272](#ki-272)

```flux
effect Ask { ask: () -> Int }

alias Asking<a, b, e> = (a) -> b with Ask | e

fn apply<e>(f: Asking<Int, Int, e>, x: Int) -> Int with Ask | e { f(x) }

fn only_asks(x: Int) -> Int with Ask { x + perform Ask.ask() }

fn asks() -> Int with Ask { apply(only_asks, 4) }
```

The call to `apply` was refused with E419. There were two causes:

- the signature that calls are checked against was collected before type
  aliases are replaced, so `f` didn't look like a function there;
- an alias kept its own name for the row. With `alias Named<a, b, r> = (a) -> b
  with Ask | r`, the type `Named<Int, Int, e>` still said `| r`.

**Fixed** by expanding the alias when the signature is collected, and by
replacing an alias's row parameter with the one it is given. Test:
`type_alias_effect_row_declared_ki407.flx`.

### KI-406 — A nested function that hands on a callback of the function around it is refused with E419 — FIXED 2026-12-31

**Severity:** Medium (a valid program is refused) · **Area:** the effect check of calls by name (`build_param_effect_rows`, `src/compiler/mod.rs`) · **Verified:** 2026-12-31 (29697202), on the VM · **From:** fixing [KI-272](#ki-272)

```flux
fn apply(g: (() -> Int with |e)) -> Int with |e { g() }

fn f(g: (() -> Int with |e)) -> Int with |e {
    fn inner() -> Int with |e { apply(g) }
    inner()
}
```

`apply(g)` was refused, because the check knew the effects of `inner`'s own
parameters only, so nothing told it what `e` is in that call. A lambda had the
same problem.

**Fixed** by giving a nested function the rows of the parameters around it. A
row is found by the parameter's name, which a `let` or a pattern can give to
another function, so the effects are those of the type inferred for that use of
the name. Before, `apply(g)` was accepted after `let g = noisy` in a block of a
function with a pure parameter `g`. Tests:
`effect_row_of_outer_callback_ki406.flx` and
`effect_row_of_shadowed_callback_ki406.flx`.

### KI-405 — On Windows, a native build now and then fails with "Access is denied" when another one is running — FIXED 2026-12-31

**Severity:** Medium (a build fails for no reason of its own, and works when run again) · **Area:** the lock around building the C runtime (`RuntimeBuildLock`, `src/llvm/pipeline.rs`) · **Verified:** 2026-12-31 (29697202, `llvm`, Windows CI) · **From:** a Windows CI run of pull request #293

`c_runtime_tests::bigint_ki039::dup_and_drop::plain` failed once on `windows-latest` and passed on
its retry:

```text
runtime library: Io(Os { code: 5, kind: PermissionDenied, message: "Access is denied." })
```

Every native build takes a lock before it checks the C runtime library, by creating a file, and
deletes the file when it is done. On Windows a deleted file can stay for a moment, and creating it
again is then refused with this error, not with "already exists". The lock waited only for the
second. The test failed after 0.1 s, too soon to have compiled anything, and the lock is the only
step before that which can give this error. The race itself hasn't been reproduced.

**Fixed** by waiting for this error too, on Windows, for up to 10 seconds in a row (`lock_is_held`).
A folder that can't be written to gives the same error, and is still reported after that. Test:
`a_lock_being_let_go_on_windows_is_waited_for_ki405`. No test had covered the lock's errors. The
lock in `tests/native_llvm/c_runtime_tests.rs` already waited for this one.

### KI-403 — Natively, a panic in a function that was resumed is reported at a garbled or a wrong place — FIXED 2026-12-31

**Severity:** Medium (the message and the exit code are right, the place isn't) · **Area:** native debug lines (`src/lir/emit_debug.rs`) and stack traces (`src/runtime/backtrace_abi.rs`) · **Verified:** 2026-12-31 (2c696cc5, `llvm`) · **From:** reviewing the change that writes the code after a suspending call once

```flux
effect Pick { pick : (Int) -> Int }

fn f() -> Int with Pick {
    let a = perform Pick.pick(1)
    a + panic("stopped")
}

fn main() with IO { print(f() handle Pick { pick(resume, v) -> resume(v) + 1 }) }
```

The error should point at the `panic`, as on the VM. Natively it named the file
`resumed after 4:13) (…/a.flx`, at line 0, and showed no source. With the `panic` on the perform's
own line, the error pointed at the handler's `resume(v)`, and the stack trace left out `f`.

There were two causes:

- **The name.** The debugger's name for a resumed function got into the trace, as
  `f (resumed after 4:13) (a.flx:5:9)`. The driver took the first parenthesis for the start of the
  place.
- **The line.** The rest of the line a function is resumed on had no line in the debug information,
  so that a debugger doesn't stop there twice. A trace leaves out a frame with no line.

**Fixed** by writing plain `f` in a trace (`place`), as the VM does, and by hiding the line only in
a `-g` build (`add_function`). A `-g` build's own trace still leaves
out such a frame, because there the debugger needs the line hidden. With `-O`, a function that
holds nothing across the perform is still left out ([KI-311](known_issues.md#ki-311)). Test:
`a_panic_in_a_resumed_function_has_its_place_ki403`. No trace test had a resumed function.

### KI-402 — Natively, a `handle` after a perform in the same function crashes when its body performs to an outer handler — FIXED 2026-12-31

**Severity:** High (a crash on a correct program) · **Area:** native continuations (`src/lir/cont_split.rs`) · **Verified:** 2026-12-31 (2c696cc5, `vm`, `llvm`, `llvm_opt`, `llvm_heap`) · **From:** writing the code after a suspending call once

```flux
effect Pick { pick : (Int) -> Int }
effect Ask { ask : (Int) -> Int }

fn inner(n: Int) -> Int with Ask, Pick { perform Ask.ask(n) + perform Pick.pick(n) }

fn outer() -> Int with Pick {
    let a = perform Pick.pick(1)
    let b = inner(a) handle Ask { ask(resume, v) -> resume(v) + 1 }
    a + b
}

fn main() with IO {
    print(outer() handle Pick { pick(resume, v) -> resume(v + 1) + 100 })
}
```

It should print 208, and the VM did. Every native build crashed with a segmentation fault. Without
the first perform in `outer`, native printed the right answer too.

The rest of `outer` after its first perform is compiled a second time, as a function that runs when
the perform is resumed. A `handle` passes on a suspension from its body only in a function that is
known to suspend, and that list was made before the second copy existed. So the copied `handle` had
no such check, and `outer` went on with the marker for "suspended" as the value of `b`.

**Fixed** by looking for the calls that can suspend only in the function as written. A copied call
takes over what was decided for the original (`synthesize_body`, `src/lir/cont_split.rs`). Tests:
`tests/parity/effect_handle_after_a_perform_ki402.flx` and
`a_prompt_copied_into_a_body_keeps_its_continuation_ki402`.

### KI-401 — An error with a suggestion stops the compiler with a Rust panic when the line has accented characters before it — FIXED 2026-12-31

**Severity:** Medium (a crash, but only on a program that doesn't compile) · **Area:** diagnostics (`render_suggestions`, `src/diagnostics/rendering/renderer.rs`) · **Verified:** 2026-12-31 (01c9dd54, `vm`) · **From:** adding `flux fix`

```flux
/* éééééééééééééééééé */ fn f() -> Int { "a" }

fn main() with IO { print(f()) }
```

It should print E300 with the suggestion "Change return type to `String`". It printed
`start byte index 38 is not a char boundary; it is inside 'é'` instead.

A column counts characters, and the renderer cut the line at that many bytes. When the cut fell
between two characters, there was no panic, but the replacement was shown in the wrong place.

**Fixed** by turning the column into a byte offset first (`byte_offset`,
`src/diagnostics/rendering/source.rs`). Test:
`inline_suggestion_after_accented_characters_ki401`. No test had caught it because every line with a
suggestion was plain ASCII, and E300's return type was the only error that had one.

### KI-121 — Natively, a value read in one branch and dead or given away in the other is never released — FIXED 2026-12-30

**Severity:** Medium (a leak for each such value; the output is right) · **Area:** Aether, drop insertion (`Release::after_last_use`, `src/aether/insert.rs`) · **Verified:** 2026-12-30, at ba414dd8, with `--native --leak-check`, with and without `-O` · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S15, the first `--leak-check` runs

```flux
fn numbers(n) { [n, n + 1, n + 2] }

fn bump(xs) { match xs { [h | t] -> [h + 1 | t], _ -> xs } }

fn churn(n, keep) {
    let xs = numbers(n)
    if keep { len(xs) } else { 0 }
}

fn f(n, give) {
    let xs = numbers(n)
    let a = if give { len(bump(xs)) } else { len(xs) }
    a + 1
}

fn main() { print((churn(1, false), f(1, false))) }
```

It prints `(0, 4)`, as it should. Each call used to leave the 3 cells of `xs` live.

**`churn` was fixed in October 2026** (79680750, f6341736, 8fa9a04e and f4001c21),
and this entry wasn't updated. An owned value is released after its last read on
each path, and at the head of an arm that never reads it. That also fixed the
other cases listed here: a list matched with `[h | _]` in `main`, a tuple taken
apart by a `let`, and a variable passed twice in one call.

**`f` was left.** `xs` is given away in one arm and read in the other, inside a
binding. The walk that places the releases stopped at any binding whose value
gives the owner away on some path. An arm there that never mentioned `xs` was
balanced by another step, but an arm that read it was not. A match on such an
`if` leaked in the same way, since the matched value gets a binding too.

**Fixed 2026-12-30.** The walk now goes into the binding's value, where the owner
is dead in the code after it, and releases it in the arms that only read it. It
still stays out when the bound value may point into the owner, because the code
after the binding would read freed memory. That case is
[KI-396](known_issues.md#ki-396). [KI-395](known_issues.md#ki-395) is a third
leak, found on the way.

No test had caught it because every test for a value given away on one path had
its branch at the end of the function, never inside a binding.

Tests:

- `a_value_given_away_or_read_inside_a_binding_is_released_ki121` in
  `tests/debug/native_debug_heap_tests/reuse.rs`.
- `a_value_given_away_in_one_arm_of_a_binding_is_released_in_the_other_ki121` and
  `a_binding_that_may_point_into_the_value_keeps_it_ki121` in
  `src/aether/insert.rs`.

### KI-394 — Natively with `-O`, a caught panic leaks what the frames it unwound through held — FIXED 2026-12-30

**Severity:** Medium (a leak for each caught panic; the output is right) · **Area:** the native backend's declarations of the C runtime (`known_c_decl`, `src/lir/emit_llvm.rs`; `ensure_builtin_declared`, `src/llvm/codegen/builtins.rs`) · **Verified:** 2026-12-30, at e7d7e72a, with `--native --leak-check`, with and without `-O` · **From:** comparing Flux's LLVM declarations with Mojo's

```flux
import Flow.Assert exposing (try_catch)

fn risky(n: Int) -> Int { if n > 0 { risky(n - 1) } else { parse_int("x") } }

fn total(xs: List<Int>, acc: Int) -> Int {
    match xs { [h | t] -> total(t, acc + h), _ -> acc }
}

fn holds(xs: List<Int>, n: Int) -> Int {
    let r = risky(n)
    total(xs, r)
}

fn attempt(n: Int) -> Int {
    let caught = try_catch(\() -> holds([n, n + 1, n + 2], n))
    1
}

fn turn(k: Int, acc: Int) -> Int {
    if k == 0 { acc } else { turn(k - 1, acc + attempt(k)) }
}

fn main() with IO { print(turn(1000, 0)) }
```

It prints `1000`, as it should. With `-O` it leaves 3,000 blocks live at exit,
the list of each turn. Without `-O` it leaves none. `panic` and `unwrap` in
place of `parse_int` do the same.

A caught panic unwinds, and a landing pad in each frame releases what the frame
held ([KI-126](#ki-126)). Flux declares nearly every C
runtime function `nounwind`, those that panic included, and also the
`.closure_entry` wrappers it writes itself. LLVM believes that, takes the Flux
functions that call them to be `nounwind` too, and deletes the landing pads.

**Fixed 2026-12-30.** A runtime function counts as one that can raise unless it
is in one list, `NEVER_RAISES` (`src/llvm/codegen/unwind.rs`), of the 113 that
neither panic nor run Flux code. The wrappers are no longer `nounwind`. Windows
still declares everything `nounwind`, since it catches a panic with SEH.

The landing pads cost nothing measurable: 68 native benchmarks with `-O` run
1.0007 times the instructions on average, and the binaries are 0.3% smaller.

No test had caught it because every leak test for a caught panic ran without
`-O`.

Tests:

- `a_caught_panic_releases_what_the_frames_held_with_o_ki394` in
  `tests/debug/native_debug_heap_tests/collections_and_panics.rs`.
- `what_a_panic_unwinds_through_is_not_nounwind_ki394` in
  `tests/native_llvm/llvm_codegen.rs`.
- `nothing_listed_as_never_raising_reaches_a_panic_ki394` in
  `src/llvm/codegen/unwind.rs`. It follows the calls in the C runtime, as clang
  compiles it, from each function on the list, and names the path to a panic. It
  is skipped where there is no clang.

### KI-385 — On the VM, `unwrap` in a function gives back the option — FIXED 2026-12-29

**Severity:** High (a valid program stops, or prints a wrong value) · **Area:** the VM's `Unwrap` primop (`src/vm/core_dispatch.rs`) · **Verified:** 2026-12-29, at 81db2a50 · **From:** compiling functions with handlers from their CFG ([KI-279](#ki-279))

```flux
fn direct(n: Int) -> Int { unwrap(Some(n)) }

fn main() with IO { print(direct(1)) }
```

The VM stops with E1004: `direct` should return an `Int`, but returns
`Some(1)`. Without the annotations it prints `Some(1)`. The native backend
prints `1`.

The CFG path compiles the prelude's `unwrap` to a primop. The primop stopped on
`None`, but otherwise returned its argument as it was. The AST compiler calls the
function in `lib/Flow/Option.flx`, so `main` worked until its handlers moved to
the CFG path.

**Fixed 2026-12-29.** The primop returns what the option holds.

Tests: `tests/parity/option_unwrap_in_a_function_ki385.flx`.

### KI-279 — The VM compiled a function with a lambda, a handler or a module-qualified name, and every nested function, through its AST compiler — FIXED 2026-12-29

**Severity:** Low (VM speed and memory; the output was right) · **Area:** the VM's choice of compiler (`compile_function_statement` in `src/compiler/statement.rs`, `can_compile_ir_cfg_function` in `src/compiler/cfg_bytecode.rs`) · **Verified:** 2026-12-10, at 25db54ed, with a temporary probe on the choice · **From:** what [KI-250](#ki-250)'s fix leaves

```flux
import Flow.List as List

effect Ask { ask: () -> Int }

fn lambda(xs: List<Int>, n: Int) -> List<Int> { map(xs, \(x) -> x + n) }
fn qualified(xs: List<Int>) -> List<Int> { List.reverse(xs) }
fn outer(n: Int) -> Int {
    fn inner(k: Int) -> Int { if k == 0 { n } else { inner(k - 1) } }
    inner(n)
}
fn answered(n: Int) -> Int { perform Ask.ask() + n handle Ask { ask(resume) -> resume(40) } }
```

None of these functions, `inner` included, got Aether's reuse and drops on
the VM. Over the fixtures of `tests/parity` that was 46% of the functions,
prelude included. A copy that proposal 0212 makes with `-O` has no source for
the AST compiler, so one with a handler wasn't compiled at all.

**Fixed 2026-12-29.** The CFG path compiles all of them:

- A module-qualified name is looked up when the function is planned, so the
  module itself is never read.
- A lambda, a nested function or a handler's clause is compiled when the code
  that makes its closure is.
- A handler installs its clauses before the handled body, and the block after
  the body removes it.

A call with only drops after it, such as one that is lent a closure, is now a
tail call on this path too. Without that, a long loop through a lambda
overflowed the stack.

Three kinds of function still get the AST compiler's code:

- one that has a `return` inside a handled body;
- any function that the AST compiler can compile, with `-g`;
- one with an error.

The AST compiler also still compiles a function with a lambda, a nested
function or a handler first, because it alone reports some of the errors in
their bodies. The CFG path's code then replaces its code.

Handlers gain the most. Against the commit before handlers, with a `profiling`
build on macOS arm64, smoke sizes:

| | CPU instructions | Time |
|---|---:|---:|
| tree_explore | −39% | −43% |
| iterator | −33% | −45% |
| countdown | −27% | −38% |
| counter | −27% | −37% |
| triples | −21% | −21% |
| parsing_dollars | −17% | −20% |
| resume_nontail | −10% | −12% |

Over all 49 benchmarks the CPU runs 4% fewer instructions on average. Two run
more:

- `pyth` runs 11% more since lambdas moved. Core moves `x * x` into the inner
  lambda, so it is computed again at every turn, as it already was natively.
- `handler_sieve` runs 3% more. Its clause passes an `if` to `resume`, and the
  CFG joins the two branches before the call, so the value goes through a local.

What was wrong only in the AST compiler's code is now wrong only with `-g`:
[KI-221](known_issues.md#ki-221), [KI-240](known_issues.md#ki-240) and
[KI-288](known_issues.md#ki-288).

Tests: `tests/parity/module_names_in_every_position_ki279.flx`,
`closure_every_shape_ki279.flx` and `handler_every_shape_ki279.flx`, and the
`_ki279` tests in `src/compiler/compiler_test.rs`.

### KI-384 — On the VM, `m.a` in a function gives `Some(1)` in place of `1` — FIXED 2026-12-29

**Severity:** High (a valid program stops, or prints a wrong value) · **Area:** the VM's CFG path (`encode_expr` in `src/compiler/cfg_bytecode.rs`) · **Verified:** 2026-12-29, at 81db2a50 · **From:** compiling functions with lambdas from their CFG ([KI-279](#ki-279))

```flux
fn read(n: Int) -> Int {
    let m = { "a": n, "b": 2 }
    m.a
}

fn main() with IO { print(read(1)) }
```

The VM stops with E1004: `read` should return an `Int`, but returns `Some(1)`.
The native backend prints `1`.

A member is read by looking its name up in the map, which gives an `Option`.
The AST compiler takes the value out of it. The CFG path left that out, so the
program worked only in a function that it didn't compile.

**Fixed 2026-12-29.** The CFG path takes the value out too.

Tests: `tests/parity/record_member_in_a_function_ki384.flx`.

### KI-276 — The VM turns a stack slot into a `Value` and back on every read and write, and a heap value is boxed again each time — FIXED 2026-12-29

**Severity:** Low (VM speed) · **Area:** the VM's stack (`stack_get`, `push` and `stack_take` in `src/vm/mod.rs`, `NanBox::from_value` and `to_value` in `src/runtime/nanbox.rs`) · **Verified:** 2026-12-10, at 25db54ed, with `sample` on a `profiling` build · **From:** Perf Gaps task T17, the VM against CPython 3.9.6

A slot is a `NanBox`, eight bytes. Every instruction works on `Value`, a
larger enum. So `OpGetLocal0` clones the slot, decodes it to a `Value`,
encodes that again and stores it. For a list, an ADT or a closure, encoding
allocates a new box, though the value was already in one.

Where the VM spends its time, after [KI-250](#ki-250)'s fix:

| | tak | nqueens |
|---|---:|---:|
| Instruction dispatch (`dispatch_instruction`, `run_inner`) | 50% | 34% |
| Converting, cloning and dropping `Value`s and slots | 34% | 35% |
| `malloc` and `free` | 4% | 21% |
| Calls and frames | 10% | 5% |

The VM against CPython 3.9.6, macOS arm64, smoke sizes, both with their
startup:

| | VM | CPython | Ratio |
|---|---:|---:|---:|
| tak | 1,208 ms | 590 ms | 2.1× |
| cfold | 367 ms | 168 ms | 2.2× |
| fibonacci_recursive | 1,078 ms | 476 ms | 2.3× |
| deriv | 692 ms | 258 ms | 2.7× |
| sfib | 2,071 ms | 635 ms | 3.3× |
| binarytrees | 329 ms | 100 ms | 3.3× |
| nqueens | 2,029 ms | 536 ms | 3.8× |
| rbtree | 1,427 ms | 228 ms | 6.3× |
| qsort | 337 ms | 40 ms | 8.4× |
| generator | 311 ms | 27 ms | 11× |
| countdown | 1,340 ms | 49 ms | 27× |
| triples | 1,430 ms | 49 ms | 29× |

The conversion is the largest cost that isn't an instruction's own work.
Copying a slot as it is, for an instruction that only moves a value, would
avoid both the conversion and the box.

**Fixed 2026-12-29.** A slot now holds a common heap value's own pointer: strings, `Some`,
closures, arrays, tuples, ADTs, lists and maps each have a tag in the slot. Putting such a
value in a slot allocates nothing, and a slot counts as one reference to it. Rare values
(`Left`, `Right`, continuations and integers too large for a slot) still get a box.

Three more things follow from that:

- An instruction that only moves a value copies or takes the slot, and never builds a `Value`.
- One that only looks at a value, such as a constructor test or a contract check, reads the
  slot in place and doesn't touch the reference count.
- Arithmetic and comparisons on two small integers read them straight from their slots.

Freeing a value also used to allocate a list of its parts each time. It now does so only when
a second part has to be freed too.

Against the commit before, with a `profiling` build on macOS arm64, smoke sizes:

| | Allocations before | after | CPU instructions | Time |
|---|---:|---:|---:|---:|
| boyer | 46,378,201 | 1,471,731 | −64% | −66% |
| knights | 36,370,246 | 9,175 | −60% | −63% |
| rbtree | 37,724,111 | 2,899,963 | −56% | −55% |
| nqueens | 33,042,835 | 167,862 | −48% | −58% |
| sfib | 17,783,592 | 925 | −38% | −48% |
| tak | 5,815 | 930 | −27% | −35% |
| countdown | 34,005,835 | 22,000,941 | −24% | −22% |
| k_nucleotide | 9,448,526 | 3,509,224 | −5% | −2% |

Over all 49 benchmarks the CPU runs 45% fewer instructions on average, and none runs more.
What `countdown` still allocates comes from its effect handler.

The debugger's reference counts subtract the references its checkpoints hold, for a part of a
value as well as for the whole.

Tests: `moving_a_value_allocates_nothing_ki276` in `tests/vm_runtime/metrics_tests.rs`, and
`a_slot_counts_one_reference_for_every_heap_tag_ki276` and its neighbours in
`src/runtime/nanbox.rs`. The VM also ran every parity fixture under AddressSanitizer with no
report.

### KI-278 — On the VM, a self tail call pushes the function's closure and checks its arguments against its contract on every turn — FIXED 2026-12-29

**Severity:** Low (VM speed) · **Area:** tail calls on the VM (`execute_tail_call` and `tail_call_closure` in `src/vm/function_call.rs`, `call_itself` in `src/compiler/cfg_stack_code.rs`) · **Verified:** 2026-12-10, at 25db54ed, with a release build · **From:** Perf Gaps task T17, profiling nqueens after [KI-250](#ki-250)

```flux
fn turn(n: Int, acc: Int) -> Int {
    if n == 0 { acc } else { turn(n - 1, acc + 1) }
}

fn main() with IO { print(turn(1000000, 0)) }
```

This loop only passes two `Int`s along, and makes 2,002,791 allocations: two
per turn. A call that isn't in tail position uses `OpCallSelf`, which takes
the closure from the frame. A tail call has no such opcode, so the closure is
pushed, which boxes it ([KI-276](#ki-276)), and then read back and replaced by
itself.

In nqueens, `safe` became a self tail call with KI-250's fix. It no longer
uses stack for each queen it checks, but nqueens now makes 58.8 million
allocations where it made 50.3 million. `execute_tail_call` is 5% of its time
and 4% of tak's.

**Fixed 2026-12-29.** A self tail call has its own instruction, `OpTailCallSelf`, which both of
the VM's compilers emit. It moves the arguments into the frame's first slots and starts the
function again, without pushing a closure. Any other tail call moves its arguments too, where
it used to copy them.

It doesn't check the arguments against the contract again. The first call checked them, the
return is still checked, and typed Core lint has checked the types of every turn at compile
time. GHC, Koka and OCaml don't check types when a function is entered at all. The cost is that
if the compiler wrongly accepts a bad argument, the VM no longer stops at that turn with
E1004.

Skipping the check also makes the loops of [KI-268](known_issues.md#ki-268) linear when they
are self tail calls.

Against the commit before, with a `profiling` build on macOS arm64, smoke sizes:

| | Allocations before | after | CPU instructions |
|---|---:|---:|---:|
| tak | 7,920,660 | 5,815 | −16% |
| nqueens | 45,404,578 | 33,042,835 | −14% |
| knights | 43,797,845 | 36,370,246 | −13% |
| mandelbrot | 4,148,724 | 163,350 | −11% |
| sfib | 27,783,593 | 17,783,592 | −11% |

Over all 49 benchmarks the CPU runs 5% fewer instructions on average, and no count of allocations went up.

Tests: `a_self_tail_call_allocates_nothing_ki278` in `tests/vm_runtime/metrics_tests.rs`,
`compile_function_calls_itself_in_tail_position_without_its_closure_ki278` in
`src/compiler/compiler_test.rs`, and
`tests/parity/self_tail_call_moves_its_arguments_ki278.flx`.

### KI-277 — On the VM, each test of a constructor copies the constructor's name into a new string and compares the text — FIXED 2026-12-29

**Severity:** Low (VM speed) · **Area:** constructor tests on the VM (`OpIsAdtJumpLocal`, `OpIsAdt` and their neighbours in `src/vm/dispatch.rs`) · **Verified:** 2026-12-10, at 25db54ed, by reading the code · **From:** Perf Gaps task T17, profiling rbtree after [KI-250](#ki-250)

```flux
data Tree { Leaf, Node(Tree, Int, Tree) }

fn size(t: Tree) -> Int {
    match t { Leaf -> 0, Node(l, _, r) -> size(l) + 1 + size(r) }
}
```

The opcode's operand is a string constant, and the handler calls `to_string`
on it before it compares it with the value's constructor. So `size` allocates
and frees a string for each arm it tries, and compares the names byte by
byte. Natively a constructor is a number. The string's share of the time
hasn't been measured apart from other allocation, which is about 29% of
rbtree's.

**Fixed 2026-12-29.** A constructor's name is now stored once per process, as a `CtorId`
(`src/runtime/ctor_id.rs`), and a test compares two addresses. The opcodes' operand is a
`Value::AdtUnit` constant that holds the id, and so does every ADT value. A slot holds a
constructor without fields inline, so `Leaf` or `Red` takes no memory. The bytecode cache
still writes the name, because an id means nothing in another process.

Constructors that share a name share an id, so the VM tells them apart exactly as it did
before.

Against the same compiler without the fix, with a `profiling` build on macOS arm64, smoke sizes:

| | Allocations before | after | CPU instructions |
|---|---:|---:|---:|
| binarytrees | 10,863,421 | 5,429,391 | −28% |
| deriv | 27,179,002 | 19,298,390 | −21% |
| rbtree | 55,641,383 | 37,875,766 | −21% |
| exp3_8 | 69,912,429 | 53,163,829 | −18% |
| nqueens | 58,841,617 | 45,404,578 | −12% |
| tak | 7,920,660 | 7,920,660 | −4% |

Over all 49 benchmarks the CPU runs 7% fewer instructions on average, and no count of allocations went up.

Test: `a_constructor_test_allocates_nothing_ki277` in `tests/vm_runtime/metrics_tests.rs`.

### KI-281 — With `-O`, a parameter named like a top-level function replaces it in a function that is inlined — FIXED 2026-12-29

**Severity:** High (a silent wrong answer on both backends) · **Area:** source-level inlining (`try_inline_call` in `src/ast/type_informed_fold.rs`) · **Verified:** 2026-12-10, at 66d1f4d1, on the VM and native, with and without `-O` · **From:** the audit for [KI-250](#ki-250)

```flux
fn double(n: Int) -> Int { n * 2 }
fn quad(x: Int) -> Int { double(x) * 2 }
fn apply(double: (Int) -> Int) -> Int { quad(3) }

fn main() with IO { print(apply(\n -> n + 48)) }
```

This prints 12, and 102 with `-O`. The inliner copies `quad`'s body into
`apply`, and there `double` is the parameter. It leaves out a function whose
own name is bound locally somewhere, but doesn't check the names its body
uses.

When the types differ, the failure is loud. With `fn f(two: Int) -> Int { g(two) }`
and a `g` that calls the function `two`, the compiler panics at
`src/aether/mod.rs:481`, "Aether-only expressions cannot be projected back
into semantic Core", or reports a false E300 inside `g`.

**Fixed 2026-12-29.** A function isn't inlined when its body takes a name from outside
that is bound locally anywhere in the file. That is how the pass already treated the
function's own name. The list of local names (`local_binder_names`) was also incomplete. It
missed the parameters of handler clauses and of class and instance methods, and a field bound by
the short pattern `Point { x }`. Constant propagation uses the same list. So with a top-level
`let limit = 5`, a clause's parameter named `limit` was read as 5 with `-O`, with nothing
inlined at all. Inside a `module` block, a name the module declares counts as local too.

The names a body takes from outside come from `collect_outside_names`
(`src/ast/free_vars.rs`). `collect_free_vars` can miss one: a `let` in one branch of an `if`
still counts as bound in the other.

No test had caught this, because none that runs with `-O` gave a local the name of something
an inlined function uses. A function with one parameter and a one-expression body also hides
the bug, because it is inlined itself, from its own correct body.

Tests: `tests/parity/toplevel_inlined_body_keeps_its_names_ki281.flx` and
`toplevel_inlined_body_meets_another_type_ki281.flx`, two unit tests ending in `_ki281` in
`src/ast/type_informed_fold.rs`, and four for `collect_outside_names` in
`tests/ast_passes/free_vars_tests.rs`.

### KI-383 — Natively, a function can replace one of the C runtime's that has the same symbol — FIXED 2026-12-29

**Severity:** High (a silent wrong answer) · **Area:** native symbol names (`build_qualified_names`, `src/lir/lower.rs`) · **Verified:** 2026-12-29 (058b794a, `vm` and `llvm`), macOS arm64 only · **From:** compiling the C runtime as one file ([KI-283](known_issues.md#ki-283))

```flux
// string.flx
fn concat(a: String, b: String) -> String {
    if a == "" { b } else { "mine" }
}

fn main() with IO { println("joined " + to_string(2)) }
```

The VM prints `"joined 2"` and native code printed `"mine"`. A function in the entry file gets
the file's stem in its symbol, so `concat` in `string.flx` is `flux_string_concat`, which is
also the runtime's string join. Apple's linker only warns about the second definition, a
warning nobody saw, and keeps the program's. Every join then called it, in the program and
in the library's modules. Under any other file name the program was right.

**Fixed 2026-12-29.** Lowering knows the runtime's symbols from `runtime/c/flux_rt.h`, and gives
a function that would have one of them a number at the end, as it does when two functions of a
program would share a symbol.

Tests: `a_function_never_replaces_the_runtimes_of_the_same_symbol_ki383` and
`a_function_with_the_symbol_of_an_unused_runtime_function_links_ki383`
(`tests/native_llvm/native_resolution_tests.rs`),
`lowering_knows_every_symbol_the_runtime_defines_ki383` (`src/llvm/pipeline.rs`).

### KI-154 — Compiling a module with about 1,000 functions or more takes time that grows with the square of their number — FIXED 2026-12-28

**Severity:** Low · **Area:** type inference (`report_ambiguous_uses`, `src/ast/type_infer/function.rs`; `ambiguous_uses`, `src/types/quantify.rs`) · **Verified:** 2026-12-28 (c88fd2a0, `vm`) · **From:** the `many_fns` test of `cargo xtask scale`

A module of `n` one-line functions, `fn f0(x) { x + 0 }` up to
`fn f<n-1>(x) { x + <n-1> }`, with a `main` that calls the last one. Four times the
functions took about nine times the compiler's allocations.

After each definition, inference looks for class constraints that nothing can determine
(E459). To judge them it collected the free type variables of every name in scope and of every
definition bound at a monotype, even when the definition had no constraint that could be
ambiguous.

This entry used to suspect the CFG validator. It isn't the cause: with only the scan skipped,
the allocations grow in step with `n`.

**Fixed 2026-12-28.** `report_ambiguous_uses` looks at the constraints first and returns if none
could be ambiguous. The check and the error use the same filter, `is_judged_for_ambiguity`.
Release builds on macOS, recompiling the module after an edit with the library cached:

| Functions | Before | After |
|---:|---:|---:|
| 1,000 | 231 ms | 102 ms |
| 2,000 | 689 ms | 197 ms |
| 4,000 | 2,357 ms | 437 ms |
| 8,000 | 9,155 ms | 1,468 ms |

The `many_fns` test had caught this, but it was marked as a known failure, and it only runs by
hand. A test in the suite now checks it too.

Test: `compiler_allocations_grow_with_the_number_of_functions_ki154`
(`tests/vm_runtime/metrics_tests.rs`).

### KI-381 — Loading a cached module makes a system call for every number in it — FIXED 2026-12-27

**Severity:** Low (speed only) · **Area:** the module cache (`ModuleBytecodeCache`, `src/bytecode/bytecode_cache/module_cache.rs`; `read_u32`, `src/bytecode/bytecode_cache/cache_serialization.rs`) · **Verified:** 2026-12-27 (aacce506, `vm`) · **From:** comparing the compiler with Mojo's

```flux
fn main() with IO { print("hello") }
```

With everything cached, this takes 86 ms on the VM, and nearly all of it goes into loading
the library's modules. The cache reads each field straight from the file, so every number,
flag and string length is a system call. Saving a module does the same with writes. A module
of 7,613 bytes takes 2,123 calls each way.

**Fixed 2026-12-27.** The cache reads a whole file into memory and decodes it there, and it
encodes a module in memory and writes it once. The file format is the same. Release builds of
the compiler on macOS, on the VM, with the benchmarks cut to almost no work so that only
compiling and loading are timed:

| Program | Cached | After an edit | Empty cache |
|---|---|---|---|
| the one above | 86 → 25 ms | 112 → 31 ms | 622 → 288 ms |
| `nbody` | 99 → 26 ms | 149 → 44 ms | 688 → 310 ms |
| `boyer` | 108 → 26 ms | 267 → 109 ms | 814 → 370 ms |

Tests: `loading_a_module_takes_few_reads_ki381`, `storing_a_module_takes_one_write_ki381` and
`a_cut_off_module_is_a_cache_miss_ki381` (`src/bytecode/bytecode_cache/module_cache.rs`).

### KI-380 — On macOS, a native program loses its stack trace when it is moved to another machine or the cache is deleted — FIXED 2026-12-27

**Severity:** Medium (the error and exit code stay) · **Area:** where a native build leaves its line table (`run_native_backend`, `src/driver/run_program/backend/native.rs`) · **Verified:** 2026-12-27 (cd7a148c, native on macOS) · **From:** comparing build profiles with Mojo's

```flux
fn check(n: Int) -> Int {
    if n > 2 { panic("too big") } else { n }
}

fn main() with IO { print(check(3) + 1) }
```

Build it with `flux build --profile release` and run `target/bin/release/<name>`. It prints
`panic: too big` and a stack trace. Move `target/flux` away and run it again: it prints
`panic: too big` alone.

On macOS the linker leaves the line table in the object files, which are in the cache, and
the program holds only their paths. On Linux the table should be in the program itself.

**Fixed 2026-12-27.** A native `flux build` writes a `.dSYM` beside the program, with or without
`-g`, and so do `-o` and `--emit-binary`. A stack trace is read from it. A build that finds it
missing writes it, and linking again removes the old one. For a program of 18 modules it takes
about 0.35 s and 8 MB. `flux run` doesn't write one, because its cache is there.

Test: `a_built_program_names_the_line_of_an_error_without_the_cache_ki380`
(`tests/flume/package_profile_tests.rs`).

### KI-374 — Going back to other build settings compiles every module again — FIXED 2026-12-27

**Severity:** Medium (build time; the output is right) · **Area:** module interfaces in the cache (`resolve_cache_layout`, `src/shared/cache_paths.rs`) · **Verified:** 2026-12-27 (95355a91, `vm` and `llvm`) · **From:** the work on build profiles

```sh
flux run                      # compiles 18 modules
flux run --profile release    # compiles 18
flux run                      # compiles 18 again; nothing was edited
```

The compiled code of each setting was in the cache. A module's interface was not: there was
one file per module, with the settings in it, so every build with other settings replaced it
and the next build found it out of date. Package commands made it worse, because Flume runs
on the VM without optimization before each one, in the same cache: a release build never
found its interfaces, and compiled and linked everything each time.

**Fixed 2026-12-27.** Each set of settings has a folder of its own under `interfaces/`.

Tests: `going_back_to_a_setting_compiles_nothing_ki374`,
`an_edit_reaches_every_setting_ki374` and
`a_native_run_after_a_build_compiles_and_links_nothing_ki374`
(`tests/flume/package_profile_tests.rs`).

### KI-373 — `flux build --profile release` leaves no program to run — FIXED 2026-12-27

**Severity:** Medium (loud: there is no file) · **Area:** package commands (`package_command`, `src/cli/package.rs`), the driver (`run_file`, `src/driver/pipeline/program.rs`) · **Verified:** 2026-12-27 (95355a91, `llvm`) · **From:** the work on build profiles

`flux build` stopped after it had checked the program, whatever the backend. A native build
printed that it compiled each module, exited with 0 and wrote no executable. The only way to
get one from a package was `--native --emit-binary` on its entry file.

**Fixed 2026-12-27.** A native build links `target/bin/<profile>/<name>`, or the file `-o` names, and
`flux run` with that profile runs the same file. A library has no `main`, so it is compiled and
not linked. On the VM, a build fills the cache that `flux run` uses.

Tests: the `_ki373` tests in `tests/flume/package_profile_tests.rs`.

### KI-360 — Natively, undoing an edit runs the program as it was before the undo — FIXED 2026-12-27

**Severity:** High (silent wrong output) · **Area:** native backend, reuse of the linked binary (`should_skip_native_relink`, `src/driver/run_program/backend/native.rs`) · **Verified:** 2026-12-26 (a1d8279d, `llvm`) · **From:** the fix of [KI-145](#ki-145), while checking when a program is linked again

Run a file natively, edit it, run it, undo the edit and run it again. With
`fn main() with IO { print(1) }`, then `print(2)`, then `print(1)`:

```
1
2
2
```

The binary is linked again only when this build compiled an object. After the undo
every object is in the cache from the first run, so nothing is compiled and the
binary of the second run is used. The binary's name is the file's name, so two
programs in different directories with one file name and one cache do the same.

**Workaround:** `--no-cache`.

**Fixed 2026-12-27.** The cache records what each binary was linked from: every object, the runtime
and the settings that change the link. A binary is used again only when that record is the same.

Tests: `undoing_an_edit_runs_the_first_program_again_ki360` and
`two_files_of_one_name_do_not_share_a_binary_ki360`
(`tests/native_llvm/native_shared_cache_tests.rs`).

### KI-267 — `Array.update` with an index out of bounds stops the VM, and natively returns the array unchanged — FIXED 2026-12-27

**Severity:** High (silent natively: a wrong index does nothing) · **Area:** `ArraySet` on the VM (`src/vm/core_dispatch.rs`), `flux_array_set` natively (`runtime/c/array.c`) · **Verified:** 2026-12-10, at 4ef8fc03; both behaviours predate T15 · **From:** Perf Gaps task T15

```flux
import Flow.Array as Array

fn main() with IO {
    print(Array.update([|1, 2, 3|], 5, 9))
}
```

The VM stops with `error[E1009]: array_set: index 5 out of bounds for
length 3`. Native prints `[|1, 2, 3|]` and exits with 0. A negative index
takes the same two branches.

**Fixed 2026-12-27.** Native stops too, with the VM's message and the place of the call. A caller
that isn't sure of its index has `Array.get` and `Array.get_or`.

Tests: the `collection_array_update_*_ki267.flx` fixtures in `tests/parity/`.

### KI-105 — `--optimize` hides type errors in branches it folds away — FIXED 2026-12-27

**Severity:** High (silent: a program with a type error runs) · **Area:** Type inference, AST optimization (`infer_final_program` and `optimize_for_lowering`, `src/compiler/mod.rs`) · **Verified:** 2026-12-26 (7ca1e5fe, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) census c1

```flux
// tests/programs/type_system/failing/134_if_concrete_branch_mismatch.flx
fn main() -> Unit {
    let _x = if true { 42 } else { "nope" }
}
```

```
$ flux --no-cache tests/programs/type_system/failing/134_if_concrete_branch_mismatch.flx
error[E300]: Branch Type Mismatch
$ flux --no-cache --optimize tests/programs/type_system/failing/134_if_concrete_branch_mismatch.flx
(runs, exit 0)
```

Whether a program type-checks depends on the optimization level, on both
backends. With `--optimize`, `infer_final_program` (`src/compiler/mod.rs`)
folds the AST with `type_informed_fold` and infers the folded program again,
and `optimize_for_lowering` folds before the final inference; either way the
dead `else` branch, and its error, is gone before diagnostics are collected.
Diagnostics should come from inference on the program as written. The same
holds for:

- `tests/programs/type_system/failing/92_hm_if_branch_contextual_mismatch.flx`
- `tests/programs/type_system/failing/96_hm_fun_param_mismatch_contextual.flx`
- `tests/programs/type_system/failing/97_hm_fun_return_mismatch_contextual.flx`
- `tests/programs/type_system/failing/98_hm_fun_arity_mismatch_contextual.flx`
- `tests/programs/type_system/failing/133_if_branch_value_span_precision.flx`

**Fixed 2026-12-27.** `type_informed_fold` no longer removes code, so the program whose errors are
reported has every branch. Core's simplifier drops the dead branch later, after every check.

Tests: the `*_dead_branch_*_ki105.flx` fixtures in `tests/parity/`: a wrong type, an unknown
name, a wrong call and an undeclared effect.

### KI-368 — Natively, a lambda in a top-level `let` never releases an argument it only reads — FIXED 2026-12-27

**Severity:** Medium (a leak for each call) · **Area:** native lowering (`lower_program_with_interner_and_externs`, `src/lir/lower.rs`) · **Verified:** 2026-12-27 (8c512f57, `--native --leak-check`) · **From:** fixing [KI-211](#ki-211)

```flux
import Flow.Array as Array
let measures = [\(xs: Array<Int>) -> Array.length(xs)]
fn first(fs: List<(Array<Int>) -> Int>, n: Int) -> Int { match fs { [f | _] -> f([|n, n|]), _ -> 0 } }
fn main() with IO { print(first(measures, 3)) }   // 2, and 1 Array live at exit
```

**Fixed 2026-12-27.** Native code builds a top-level value again where it is used
([KI-290](known_issues.md#ki-290)), and built it from the program as it was before the
releases were placed. It now uses the planned form (`TopLevelValue`, `src/lir/lower.rs`). The
top-level `let`s in the tests held data and no functions.

Test: `tests/parity/top_level_lambda_argument_ki368.flx`.

### KI-353 — A class instance isn't found in a file that doesn't import the type's module — FIXED 2026-12-27

**Severity:** Medium (loud, with a workaround) · **Area:** module compilation (`build_module_compiler`, `src/driver/module_compile.rs`), instance collection · **Verified:** 2026-12-26 (056c19c4, `vm`, `vm_cached` and `llvm`) · **From:** fixing [KI-344](known_issues_resolved.md#ki-344)

```flux
// Lib.flx
module Lib {
    public data Point { Point { px: Int, py: Int } } deriving (Eq)
    public fn point() -> Point { Point { px: 8, py: 9 } }
}

// Mid.flx
import Lib
module Mid { public fn point() { Lib.point() } }

// main.flx
import Mid
fn main() with IO { print(eq(Mid.point(), Mid.point())) }
```

| | |
|---|---|
| VM with `--no-cache` | `true` |
| VM with a cache, the default | `E444`, no instance for `Eq<Point>` |
| Native | `E444` |

An instance written by hand, such as `Show<Name>`, does the same. The cause is that of
KI-344: a build that compiles each module on its own learns only from the modules the file
imports by name. That fix added the types and not the instances. Adding them also needs the
cache to notice a changed instance two modules away, as `types_fingerprint` does for types.

**Workaround:** import the module that declares the type.

**Fixed 2026-12-27.** A module compiled on its own now also gets the public classes and
instances of the modules it reaches only through its imports
(`preload_reachable_instances`, `src/compiler/mod.rs`). They answer the predicates of what
it uses, but no name in the module means one of them: a class of the same name, or a
function named like one of its methods, doesn't clash
(`ClassEnv::nameable_classes`, `src/types/class_env.rs`). A changed class or instance also
changes the fingerprint its users are cached by.

The same gap stopped a program from calling an imported function with a bound whose class it
didn't import: `E000` natively, and on the VM with a cache. Every test with several modules
imported each one it used, and most ran with `--no-cache`, where one compiler sees them all.

Tests: `tests/parity/import_instance_through_module_ki353.flx`,
`tests/parity/import_class_through_module_ki353.flx`, and the `_ki353` tests in
`tests/integration/cache_invalidation_tests.rs` and
`tests/native_llvm/native_shared_cache_tests.rs`.

### KI-211 — Natively, an argument given through a dictionary to an instance method that only borrows it is never released — FIXED 2026-12-27

**Severity:** Low (a leak per call with a counted argument) · **Area:** Aether, type classes (borrow signatures behind dictionary methods); the cause isn't traced · **Verified:** 2026-11-21 (df611fa3), `--native --leak-check` · **From:** left unfiled by the KI-194 fix; heap parity in `cargo xtask verify main`, `tests/parity/functor_applicative_monad.flx` (1 block) and `semigroup_monoid.flx` (6)

```flux
fn twice<a: Semigroup>(x: a) -> a {
    append(x, x)
}

fn main() {
    print(twice("a" + "b"))
}
```

```text
$ flux semigroup_twice.flx --native --leak-check
"abab"
leak: 1 block still live at exit
  a String (16 bytes) allocated at main (semigroup_twice.flx:6:17)
```

The exit code is 3. `chain([|3|])` from `functor_applicative_monad.flx`
(`bind(fmap(x, …), …)` under `f: Monad`) leaves the array the same way.
`chain([1, 2])` with a `List` leaves nothing, and neither does calling
`append("a" + "b", "c")` directly. The VM prints the same. The KI-194 entry
describes it: an argument given through a dictionary's method closure to an
instance method that only borrows it, such as `Semigroup<String>`'s
`append`, which calls `concat_strings`. Most likely the shape of KI-202: a
call through a closure hands its arguments over, as an unknown callee owns
them, so the caller does not release the argument, and the instance method,
which only borrows it, does not release it either. Why a `List` argument is
released is not traced.

**Fixed 2026-12-27.** The cause was wider than dictionaries. Any function that only reads a
parameter leaked its argument when it was called as a value: with
`fn count(xs: Array<Int>) -> Int { Array.length(xs) }`, `apply(count)` left each array. A call
through a closure hands its arguments over, and the function never releases what it borrows.
Such a function now has a wrapper that owns its parameters, `<fn>$value`, and every value use
and every dictionary holds that (`src/aether/owned_values.rs`). A `List` argument was
released because its `append` takes it apart, and so owns it.

A module's instance method called by its file-scope name leaked for a second reason: borrow
inference didn't know the members of the module it was compiling (`own_members`,
`src/aether/borrow_infer.rs`).

The heap check allowed these leaks under this number, so it couldn't show how many programs
had them. KI-329's fix would have made them common: `List.sort` on strings compares through a
dictionary.

Tests: `tests/parity/borrowing_function_as_value_ki211.flx`, and
`import_class_through_module_ki353.flx` on `llvm_heap`.

### KI-328 — Natively, a `Float` passed to an operator's method through a dictionary leaks — FIXED 2026-12-27

**Severity:** Medium (the answers are right; one block for each call) · **Area:** native reference counting of a call through a dictionary; the cause isn't traced · **Verified:** 2026-12-23 (`main` at 8b54e7ee and `feat/typed-core-p2`), `--native --leak-check` · **From:** the fixture for [KI-090](known_issues_resolved.md#ki-090)

```flux
fn triple<a: Num>(x: a) -> a { x + x + x }

fn main() with IO { print(triple(1.5)) }   // 4.5, and 1 Float live at exit
```

The first sum is a new `Float`, passed to the second `+` as an owned argument.
`Add<Float>`'s `add` only reads the number, and nothing releases its box.
`x + x` alone doesn't leak.

`constrained_fn_as_value_ki090.flx` allows its 8 blocks under this KI.

**Fixed 2026-12-27** with [KI-211](#ki-211), whose cause it shared: `add` only reads its
`Float`s, and a dictionary called it as if it owned them. Its fixture allowed the leak, so
nothing failed.

Tests: `tests/parity/constrained_fn_as_value_ki090.flx`, which allows no leak now, and
`tests/parity/borrowing_function_as_value_ki211.flx`.

### KI-086 — A class declared inside a `module` loses its default method bodies — FIXED 2026-12-27

**Severity:** High (a correct program is refused, or stops at run time) · **Area:** type classes, module interfaces (`generate_dispatch_functions`, `src/types/class_dispatch.rs`) · **Verified:** 2026-09-11 · **From:** Proposal 0186

> **`--no-cache` hides failure 1** (measured 2026-09-11). On the same file:
>
> ```
> flux --no-strict            <repro>   ->  error[E1009]: panic: No instance of Greet.greet
> flux --no-cache --no-strict <repro>   ->  prints "hi, someone", exit 0
> ```
>
> This follows from the cause given below — the body is lost when the class is
> rebuilt from a cached `.flxi` entry, and `--no-cache` skips that round-trip —
> but it is worth stating as a reproduction condition, because it is also a
> usable workaround and it makes the defect invisible to any harness that
> passes the flag. `generics_runtime_fixtures_snapshot` does, which is why
> `tests/programs/generics/` pins **failure 2** (the compile-time `E004`, in
> `failing/compile/Ki086Greet.flx`)
> and deliberately does not file failure 1: a snapshot there would pin the bug
> not reproducing.

A default method body works when the class is declared at the top level of a
script and stops working when the same class is declared inside a `module`.
There are two separate failures, with two separate causes.

**1. Across the module boundary the body is silently dropped, and the program
panics at run time.**

```flux
// A.flx
module A {
    public class Greet<a> {
        fn name(x: a) -> String
        fn greet(x: a) -> String { "hi, someone" }
    }
}
```
```flux
// main.flx
import A
data Dog { Dog }
instance Greet<Dog> { fn name(x) { "dog" } }
fn main() with IO { print(greet(Dog)) }
```
```
error[E1009]: panic: No instance of Greet.greet for the given type
  at greet
  at main
```

The identical program with `class Greet` written at the top level of `main.flx`
compiles and prints `"hi, someone"`.

**Cause.** A class rebuilt from a cached `.flxi` interface entry is constructed
with `default_body: None` (`src/compiler/mod.rs:315`) — method *types* survive
the boundary, method *bodies* do not. `generate_dispatch_functions` then finds
no body for the omitted method and `continue`s
(`src/types/class_dispatch.rs:1306-1312`), so the mangled instance method is
never generated and dispatch finds nothing at run time.

Nothing reports this at compile time: `ClassDef::default_methods` is populated
from the source AST, so the instance passes the "missing method" check —
the class *says* it supplies a default, and only dispatch generation discovers
that the body is not there. The check and the generator disagree about what the
class provides.

**2. Within the declaring module, a default body cannot call a sibling method.**

```flux
module Shape {
    public class Greet<a> {
        fn name(x: a) -> String
        fn greet(x: a) -> String { "hello " + name(x) }   // E004
    }
}
```
```
error[E004]: I can't find a value named `name`.
  Shape.flx:4:47
```

The same body resolves `name` when the class is at the top level. Class methods
are not brought into scope for sibling default bodies inside a module — the
same shape as [KI-061](#ki-061), where a dictionary was not declared across a
module boundary.

**Why this is filed now.** Proposal 0186 moves default bodies out of `MethodSig`
into a `ClassBodies` side table, because the class environment should carry
types and not code. That move preserves the behaviour above exactly — the
interface path contributes no bodies before or after — but it makes the reach
of the table explicit and gives the fix one place to land rather than one per
`MethodSig` construction site. Symptom 1 is fixed by recording bodies in the
interface, or by generating the instance method in the defining module; symptom 2
is a scope-construction fix in class collection.

**Fixed 2026-12-27.** Each default body is compiled once, in the class's module, as a
function `__dm_<Class>_<method>` that takes the class's dictionary
(`default_method_functions`, `src/types/class_dispatch.rs`). An instance that leaves the
method out calls it with its own. The class's other methods are in scope in the body,
through the dictionary, and the function crosses modules as an instance's methods do. An
interface needs only to say which methods have a default, which it already did. The table
that held the bodies is gone.

A default is now checked once, for any type of the class. So `x == y` in the default of a
class that doesn't ask for `Eq` is `E489`, where it was accepted as long as every
instance's type had one. The run-time half showed only with the cache, and the tests of
defaults had none.

Tests: `tests/parity/import_default_method_ki086.flx` and
`tests/parity/import_default_method_kinds_ki086.flx`.

### KI-329 — `List.sort` and `List.sort_by` fail on a user type with an `Ord` instance — FIXED 2026-12-27

**Severity:** High (a correct program compiles and then fails) · **Area:** the library (`merge_by_key`, `lib/Flow/List.flx`) · **Verified:** 2026-12-23 (`feat/typed-core-p2` on `vm` and `llvm`) · **From:** [KI-076](#ki-076)

```flux
data V { V(Int) }
fn raw(x: V) -> Int { match x { V(n) -> n } }

instance Eq<V> {
    fn eq(x, y) { raw(x) == raw(y) }
    fn neq(x, y) { raw(x) != raw(y) }
}

instance Ord<V> {
    fn compare(x, y) { raw(x) - raw(y) }
    fn lt(x, y) { raw(x) < raw(y) }
    fn lte(x, y) { raw(x) <= raw(y) }
    fn gt(x, y) { raw(x) > raw(y) }
    fn gte(x, y) { raw(x) >= raw(y) }
}

fn main() with IO { print(map(sort([V(3), V(1)]), raw)) }
```

```
error[E1009]: cannot compare Adt with OpLessThanOrEqual
  lib/Flow/List.flx:621:32
```

`merge_by_key`, which compares the keys, has no `Ord` bound, so it is given no
dictionary and `key_fn(a) <= key_fn(b)` stays a comparison of built-in values,
whatever the `Ord` instance says.

**Workaround:** a sort of your own that calls `lte` or `compare`.

**Fixed 2026-12-27.** The helpers behind `sort`, `sort_by`, `maximum`, `minimum` and
`delete` have signatures with their bounds, so they are given the dictionary and
[KI-362](#ki-362)'s fix makes their operators use it. No operator in `lib/Flow` is left
without a dictionary or a built-in type. The library's own tests sort and search only
`Int`, `Float` and `String`, where the built-in comparison is right.

On `Int`, `contains` and `maximum` are slower for it, which is
[KI-367](known_issues.md#ki-367).

Test: `tests/parity/adt_sort_uses_ord_instance_ki329.flx`.

### KI-162 — A class constraint met by a tuple, an Array, an Either, or an `Ord` container stops the compiler with E000 — FIXED 2026-12-27

**Severity:** Medium · **Area:** type classes, Core lowering (`structural_builtin_evidence`, `src/types/class_solver.rs`; `site_dict_args`, `src/core/lower_ast/emit.rs`) · **Verified:** 2026-11-02 (1032016c), VM and native alike · **From:** checking `Ord` on tuples while deciding KI-157

```flux
fn bigger<a: Ord>(x: a, y: a) -> Bool {
    x > y
}

fn main() with IO {
    print(bigger((1, 2), (0, 9)))
}
```

```text
$ flux bigger.flx
error[E000]: Internal Compiler Error
lowering the site at 6:10 from its evidence: a predicate it raised (Ord) has no answer that can be built
```

The same program with `Eq` and `==`, or with another argument type:

| Constraint | `Some(2)` | `[1, 2]` | `[\|1, 2\|]` | `(1, 2)` | `Left(1)` |
|---|---|---|---|---|---|
| `Eq` | runs | runs | E000 | E000 | E000 |
| `Ord` | E000 | E000 | E000 | E000 | not tried |

`compare((1, 2), (0, 9))` with no generic function in between stops the same
way. `(1, 2) == (1, 2)` with no constraint runs.

The type checker accepts each of these through the built-in structural rule
(`structural_builtin_evidence`, `src/types/class_solver.rs`), which solves
`Eq` and `Ord` for tuples, Option, List, Array and Either from their parts.
Lowering needs a dictionary, and builds one only from an instance declared in
`lib/Flow/`: `Eq.flx` declares `Eq` for List and Option, and `Ord.flx` only
for Int, Float and String. So every type the rule accepts without such an
instance gets as far as `src/core/lower_ast/emit.rs`, which raises the E000.

Not decided: declare the missing instances in Flux, build the dictionary from
the components the rule already found, or narrow the rule to the instances
that exist (an error at type checking instead of the E000). Proposal 0194
relies on this for its `Hash` class having no methods.

**Fixed 2026-12-27.** The missing instances are declared in Flux. `lib/Flow/Eq.flx` has
`Eq` for Array, Either and tuples of two to seven, and `lib/Flow/Ord.flx` has `Ord` for
those, List and Option: parts are compared from the left, `None` comes before `Some` and
`Left` before `Right`. An instance may have several conditions for this,
`instance (Eq<a>, Eq<b>) => Eq<(a, b)>`. The built-in rule in `src/types/class_solver.rs`
answers only `Eq`, for the values `==` can compare itself. A tuple of eight or more that
needs a dictionary, or an ordering, is `E444`.

The fuzzer avoided these types because of this entry, and no test used one with a bound.

Tests: `tests/parity/tuple_and_container_instances_ki162.flx`,
`tests/parity/class_instance_several_conditions_ki162.flx` and
`tests/parity/tuple_of_eight_under_a_bound_ki162.flx`.

### KI-362 — An operator on two values of a user type ignores the type's instance — FIXED 2026-12-27

**Severity:** High (`==` gives a silent wrong answer; `<` compiles and then fails) · **Area:** operator desugaring (`src/ast/desugar.rs`) · **Verified:** 2026-12-26 (a1d8279d, `vm` and `llvm`) · **From:** the fixture for [KI-071](#ki-071)

```flux
data W { W(Int) }

instance Eq<W> { fn eq(x, y) { true } fn neq(x, y) { false } }

fn main() with IO { print(W(2) == W(3)) }
```

This prints `false`, though the instance says every `W` equals every other. With
an `Ord<W>` instance, `W(2) < W(3)` stops with `E1009`, "cannot compare Adt with
OpGreaterThan". An imported type does the same, in its own module too.

An operator becomes a call of its class's method only when the type of an operand
isn't known. When both are known, it is left as the comparison of built-in values,
which is right for `Int`, `Float` and `String` but not for a type with an instance.
In a function with a bound, such as `fn bigger<a: Ord>(x: a, y: a)`, the instance
is used.

**Workaround:** call the method, `eq(a, b)` or `lt(a, b)`.

**Fixed 2026-12-27.** An operator is lowered from the instance inference found for it,
on both paths (`EvidenceMap::operator_method`, `src/types/evidence.rs`): a call of that
instance's method, or the built-in instruction on the primitive types and wherever the
two give the same answer. The rewrite by name in `src/ast/desugar.rs` is gone, and with
it the second inference run it needed and the chance that a program's own function
called `eq` was the one called.

These ignored the instance as well, and are fixed with it: a value inside a tuple, an
array or an `Either`, a field of a type that derives `Eq` (`src/types/derived_eq.rs`),
and an operator inside an instance's own method. Every test of an operator on a user
type was in a function with a bound, or used a derived `Eq`.

Tests: `tests/parity/adt_operator_uses_eq_instance_ki362.flx`,
`tests/parity/adt_operator_uses_ord_instance_ki362.flx`,
`tests/parity/adt_operator_beside_own_eq_function_ki362.flx`,
`tests/parity/derived_eq_uses_field_instance_ki362.flx` and
`tests/parity/import_operator_uses_eq_instance_ki362.flx`.

### KI-327 — A class method passed as a value panics — FIXED 2026-12-27

**Severity:** High (a correct program compiles and then fails; a lambda works around it) · **Area:** `infer_identifier_expression` (`src/ast/type_infer/expression/mod.rs`) · **Verified:** 2026-12-23 (`main` at 8b54e7ee and `feat/typed-core-p2`, `vm` and `llvm`) · **From:** [KI-090](#ki-090)

```flux
fn main() with IO { print(map([1, 2], show)) }
```

```
native, and the VM with the cache:  error[E1009]: No instance of Show.show for the given type
VM without the cache:               error[E1000]: wrong number of arguments: want=2, got=1
```

A call of a class method raises the predicate its dictionary comes from. The
bare name raises none, so the value is the method's dispatch stub, which only
panics. A constrained function used as a value raises its predicates since it
was written, and KI-090 gave it its dictionaries; a method needs the predicate
too.

**Workaround:** `map([1, 2], \x -> show(x))`.

**Fixed 2026-12-27.** A method's name that isn't being called raises the method's
predicate (`emit_method_value_constraint`, `src/ast/type_infer/expression/calls.rs`).
Lowering then uses the instance's own method, or a lambda that passes it the
dictionaries it takes, on both paths. The value has the type the class declares; the
stub's own type also has a `Panic` effect. A name whose instance nothing fixes, such
as `let f = show` with no use, is now `E459` when it compiles. Every test of a class
method called it.

Tests: `tests/parity/closure_class_method_as_value_ki327.flx` and
`tests/parity/class_method_value_kinds_ki327.flx`.

### KI-364 — A `let` annotated `with IO` refuses a function that does IO — FIXED 2026-12-27

**Severity:** Medium (a correct program is refused; leaving the annotation out works) · **Area:** effect aliases (`expand_stmt`, `src/ast/expand_effect_aliases.rs`) · **Verified:** 2026-12-27 (5e0f944e, `vm` and `llvm`) · **From:** the fix of [KI-327](#ki-327)

```flux
fn show_it(x: Int) -> Unit with IO { print(x) }

fn main() with IO {
    let f: (Int) -> Unit with IO = show_it    // E300
    f(4)
}
```

`IO` is an alias for several effects. It was replaced by them everywhere a type can
be written but in a `let`'s annotation, so the two types differed. An alias a
program declares itself did the same.

**Fixed 2026-12-27.** The annotation is expanded like the rest. The tests with an
alias had it on a function or a parameter. Test:
`tests/parity/effect_alias_in_let_annotation_ki364.flx`.

### KI-326 — On the VM, a nested function with a class constraint gets no dictionary — FIXED 2026-12-27

**Severity:** High (a correct program compiles and then fails) · **Area:** the AST compiler, `compile_function_statement` (`src/compiler/statement.rs`) and `build_dictionary_elaborated_call` (`src/compiler/expression.rs`) · **Verified:** 2026-12-23 (`main` at 8b54e7ee and `feat/typed-core-p2`); natively both programs are right · **From:** [KI-090](#ki-090)

```flux
fn main() with IO {
    fn dbl<a: Num>(x: a) -> a { x + x }
    print(dbl(2))   // VM: E1000, want=3, got=2; with the cache, E1009
}
```

The VM compiles a function with a nested function, a lambda or a handler from
the AST, and works out dictionaries again there from types. It finds a
function's constraints by looking its name up at the top level, so a nested
function has none.

It also names a dictionary after its class. When a nested function and the one
around it are constrained on the same class, both dictionaries have one name,
and a use of the outer one gets the inner one:

```flux
fn use(f: (Int) -> Int) -> Int { f(1) }

fn outer<a: Num>(x: a) -> a {
    fn inner<b: Num>(y: b) {
        let n = use(\k -> k + 1)
        let z = y + y
        x + x                       // VM: E1004, adds with Num<Float>
    }
    inner(1.5)
}

fn main() with IO { print(outer(2)) }
```

**Likely fix:** read both from the solver's evidence, which has every
definition's parameters and every call's dictionaries by id. A constrained
function passed as a value already does (`src/compiler/constrained_value.rs`).

**Fixed 2026-12-27.** The AST compiler takes dictionaries from the solver's
evidence, as Core lowering does (`call_with_evidence`,
`src/compiler/constrained_value.rs`), and the code that looked them up by name
and type is gone. A nested function's dictionary parameters come from its own
definition, and each has a name of its own, so an inner one no longer hides an
outer one. The same change fixed [KI-178](#ki-178) and [KI-363](#ki-363). Every
fixture with a class bound had it on a top-level function, and the fuzzer writes no
nested ones.

Tests: `tests/parity/closure_nested_constrained_function_ki326.flx` and
`tests/programs/generics/working/accepts/constraint_nested_function.flx`.

### KI-363 — On the VM, a nested function named like a class method is taken for the method — FIXED 2026-12-27

**Severity:** High (a silent wrong answer) · **Area:** the AST compiler, calls (`src/compiler/expression.rs`) · **Verified:** 2026-12-27 (5e0f944e, `vm` and `vm_opt`) · **From:** the fix of [KI-326](#ki-326)

```flux
fn main() with IO {
    fn add(a: Int, b: Int) -> Int { a * 100 + b }
    let f = \x -> x
    print(add(2, 3))
}
```

On the VM this printed `5`, the answer of `Num`'s or `Add`'s own `add`. Natively
it prints `203`. The AST compiler asked only whether a class has a method of that
name, not whether the name was bound to something else.

**Fixed 2026-12-27** with [KI-326](#ki-326). A call is a method's only when type
inference recorded it as one. The tests for a function named like a method all had
it at the top level or in a module. Test:
`tests/parity/closure_nested_function_named_like_method_ki363.flx`.

### KI-178 — On the VM, a class method named like a prelude function panics when `main` calls it — FIXED 2026-12-27

**Severity:** Medium · **Area:** VM, type classes, name resolution; the cause isn't traced · **Verified:** 2026-11-10 (35c3fce3) · **From:** 0190 S17a (a probe written while checking the exit plant)

```flux
class Two<a> {
    fn first(x: a) -> Int
    fn second(x: a) -> Int
}

instance Two<Int> {
    fn first(x) { x + 1 }
    fn second(x) { x + 100 }
}

fn main() with IO {
    print(first(5))
}
```

On `vm` and `vm_opt` this stops with `error[E1009]: panic: No instance of
Two.first for the given type`, at `first`, called from `main`. On `llvm` and
`llvm_opt` it prints `6`. It needs both of these:
- the method shares its name with a prelude function. The prelude has
  `first` (`Flow.List`, `Flow.Array`, `Flow.Async`). `second(5)` in the same
  program prints `105`, and so does a one-method class whose method is
  `only`;
- the call is in `main`. `fn helper() -> Int { first(5) }` called from `main`
  prints `6` on the VM.

Core keeps a panicking stub for each class method
(`letrec first = λ__x0. panic("No instance of Two.first …")`), and the call in
`main` reaches it on the VM. The VM compiles `main`'s body by its own path
([KI-118](known_issues.md#ki-118)). [KI-091](#ki-091) fixed a user *function* losing to a
prelude function of the same name. A class method was not covered.

The fuzz generator names its methods `m<n>`, so it can't produce this.

**Fixed 2026-12-27** with [KI-326](#ki-326). The VM's own path chose what
`first` means again from its name. It now follows the evidence type inference
recorded for the call. No fixture had a method named like a prelude function, and
the fuzzer calls its methods `m1`, `m2` and so on. Test:
`tests/parity/class_method_named_like_prelude_function_ki178.flx`.

### KI-270 — On the VM, a class method given a record field read directly finds no instance — FIXED 2026-12-27

**Severity:** Medium (it stops the program; binding the field first is the workaround) · **Area:** the VM's AST compiler, class dispatch (`try_resolve_class_method_call` and `class_call_type_args` in `src/compiler/expression.rs`) · **Verified:** 2026-12-10, at 4ef8fc03, with and without `-O` and the cache; the fuzz case also fails at 4a0815e7, before T15 · **From:** `cargo xtask fuzz --seed 11 --with classes,values,effects`, case 6, reduced from 126 lines to 13

```flux
data Rec { Rec { flag: Bool } }

class C<a> {
    fn m(x: a) -> String
}

instance C<Bool> {
    fn m(x) { "bool" }
}

instance C<String> {
    fn m(x) { "string" }
}

fn main() with IO {
    let r = Rec { flag: true }
    print(m(r.flag))
}
```

Natively this prints `"bool"`. The VM stops with `error[E1009]: panic: No
instance of C.m for the given type`, at `m`. What matters is that the
argument is `r.flag` itself and the class has more than one instance:

| Call | VM |
|---|---|
| `m(r.flag)`, in a function with a lambda or a handler, such as `main` | E1009 |
| `let b = r.flag`, then `m(b)` | `"bool"` |
| `m(match r { Rec { flag: b } -> b })` | `"bool"` |
| `m(true)`, `m(yes())` | `"bool"` |
| `m(r.n)` where `C<Int>` is the only instance | works |

A function with a class constraint fails on the same argument in another
way. With `fn same<a: Eq>(x: a, y: a) -> Bool { x == y }` and an Int field
`n`, `same(r.n, 1)` stops with `error[E1000]: wrong number of arguments:
want=3, got=2` on the VM, and prints `true` natively.

Core has the right call (`__tc_C_Bool_m`), so native is right, and so is a
function the VM's CFG path compiles. Since [KI-250](#ki-250)'s fix that is most
functions, and a helper with either call above works. `main` still fails,
because its `print` puts a handler in it and the AST compiler takes it
([KI-279](#ki-279)). That compiler chooses the instance again from the argument types in `hm_expr_types`. The variants
suggest it doesn't have the field read's type, finds no single instance, and
calls the class's panicking stub. A class with one instance needs no type.
Where the type is lost hasn't been traced. This isn't
[KI-178](#ki-178), which needs a method named like a prelude function.

**Fixed 2026-12-27.** Both calls were already right at 5e0f944e, before
[KI-326](#ki-326)'s fix; which change did it wasn't traced. That fix then removed
the code that chose the instance from argument types. Test:
`tests/parity/class_method_on_a_field_read_ki270.flx`.

### KI-145 — Natively, a cached stdlib object keeps the constructor tags of the program that built it — FIXED 2026-12-26

**Severity:** High (a silent wrong answer natively) · **Area:** native backend, module cache (`collect_native_constructor_tags`, `src/compiler/mod.rs`) · **Verified:** 2026-12-26 (7ca1e5fe, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** seeding each test's cache with a pre-built stdlib

Every program in a project shares one cache, and a module's native object
is reused by its cache key. The object for `Flow.Result` compiles the
tags of `Ok` and `Err` into its code, and those tags depend on the whole
program, not on the module, so a later program can link an object whose
tags disagree with its own. Built natively one after the other into the
same cache:

```flux
// first.flx
import Flow.Channel as C
import Flow.Result as R

fn main() with IO {
    print(1)
}
```

```flux
// second.flx
import Flow.Fs as Fs

fn main() with IO {
    let _ = Fs.write_file("f.txt", "payload")
    println(Fs.read_file_or("f.txt", "MISSING"))
}
```

`second.flx` prints `"MISSING"` for a file it has just written. Built on a
cold cache, with `--no-cache`, or on the VM over the same cache, it prints
`"payload"`. The second build recompiles `Flow.IoError` and `Flow.Fs` and
reuses `first.flx`'s `Flow.Result` object. That object has the same file
name and symbols as the one a cold build of `second.flx` makes, but its
code compares tags against 6 where the cold one compares against 15
(`objdump -d` of the two `Result-1528a147….o`). Nothing reports an error.

The tests did not notice because they all ran with `--no-cache` or on an
empty private cache, so no object was ever built by another program.

Every declared type was affected; only `None`, `Some`, `Left`, `Right` and lists
have fixed tags. The VM compares constructors by name, so it can't go wrong this
way.

**Fixed 2026-12-26.** A constructor's tag is now a hash of its name
(`constructor_tag`, `src/lir/tags.rs`), so every object agrees on it whichever
program builds it. OCaml does the same for polymorphic variants, and like OCaml,
two names with one hash are an error: `E493`, on a native build only.

A match compares only the low byte of the tag when the constructors of the type
differ in it, since a compare instruction can hold a byte but not a whole tag.
Without that, `deriv` ran 12.5% more instructions and `rbtree` 6.9%; with it, no
match-heavy benchmark runs 1% more.

Tests, all in `tests/native_llvm/native_shared_cache_tests.rs` but the last:
`a_program_reads_its_file_after_another_built_the_stdlib`,
`a_module_compiles_to_the_same_object_in_any_program_ki145`, which compares the
objects two programs cache byte for byte, and
`tests/parity/adt_match_low_byte_clash_ki145.flx`. The replay tests use the
seeded cache again.

### KI-356 — Natively, a program prints another program's constructor names, or `<adt tag=5>` — FIXED 2026-12-26

**Severity:** High (silent wrong output) · **Area:** native backend, module cache (`emit_user_ctor_name_helper`, `src/lir/emit_llvm.rs`) · **Verified:** 2026-12-26 (a1d8279d, `llvm`) · **From:** the fix of [KI-145](#ki-145), by reading what a cached object holds

```flux
import Flow.Result as R

type Colour = Red | Green(Int)

fn main() with IO { print([Red, Green(1)]) }
```

The native program prints `[<adt tag=5>, <adt tag=6>(1)]`, on a cold cache too.
With `--no-cache` it prints `[Red, Green(1)]`.

The table from tags to names covers the whole program, and it is compiled into the
first module of the build that declares a type.

- When that is a stdlib module, its object is in the stdlib's archive. The linker
  finds the runtime's own empty table first and never takes the archive's.
- When it is a module of the project, its cached object keeps the names of the
  program that built it. The next program, which declares other types, prints
  `[Apple, Pear(1)]` for `[Red, Green(1)]`.

Repro: the two `_ki356` tests in `tests/native_llvm/native_shared_cache_tests.rs`.

**Fixed 2026-12-26.** The table is in the small object made for each program, which
is linked directly (`compile_program_object`, `src/driver/pipeline/native/mod.rs`),
and no module's object has it. No test had caught this because the native tests
that print constructors ran with `--no-cache`.

### KI-357 — Natively, a cached module reads or writes a constructor's Float fields in the wrong form — FIXED 2026-12-26

**Severity:** High (a correct program crashes) · **Area:** native backend, module cache (`record_raw_float_fields`, `src/core/mod.rs`) · **Verified:** 2026-12-26 (a1d8279d, `vm` and `llvm`) · **From:** the fix of [KI-145](#ki-145), by reading what a cached object holds

A constructor stores its last fields declared `Float` as raw bits. Constructors
are known by name, so when two types in a program share a constructor name and
disagree about its Float fields, both store them boxed. That depends on the whole
program, and a cached module's key doesn't say so.

Built natively one after the other into the same cache, with a module `Shapes`
whose `Point` has two Floats: `first.flx` only prints `Shapes.make(2.5).y`.
`second.flx` prints the same and also declares `type Cell = Point(Int, Int)`. It
reuses the `Shapes` object of `first.flx`, which stores the Floats raw, reads
them as boxed and stops with signal 11. On a cold cache it prints `3.5`.

Repro: `a_shared_constructor_name_rebuilds_a_module_with_raw_floats_ki357` in
`tests/native_llvm/native_shared_cache_tests.rs`.

**Fixed 2026-12-26.** When such a disagreement changes the layout of a constructor
that a module can reach, the constructor's name is part of the key of that module's
object (`clashes_in_layout_of`, `src/driver/pipeline/native/constructors.rs`).
Without one the key is as before, so programs still share the standard library. No
test had caught this because none built two programs that disagree into one cache.

### KI-359 — Natively, a cached module's effect isn't handled by another program — FIXED 2026-12-26

**Severity:** High (a correct program stops) · **Area:** native backend, module cache (`lower_perform_aether`, `src/lir/lower.rs`) · **Verified:** 2026-12-26 (a1d8279d, `vm` and `llvm`) · **From:** the object test of [KI-145](#ki-145), which compares what two programs cache

```flux
// Logs.flx
module Logs {
    effect Log { emit: String -> Int }

    public fn note(s: String) -> Int with Log { perform Log.emit(s) }
}
```

Two programs handle `Log` around `Logs.note("a")`. The second also declares a type
and imports `Flow.Fs`. Built natively after the first into the same cache, it
stops with `flux_perform: unhandled effect`. On a cold cache, and on the VM, it
prints its result.

An effect and its operations are known at run time by the numbers of their names in
the compiler's table of names, which depend on everything the program names. The
cached `Logs` performs the first program's number and the second program handles
another one. A number that belongs to another effect would run the wrong handler.
[KI-025](known_issues.md#ki-025) is the same mistake in the VM's cache.

Repro: `a_program_handles_an_effect_of_a_shared_module_ki359` in
`tests/native_llvm/native_shared_cache_tests.rs`.

**Fixed 2026-12-26.** Natively, effects and operations are known by a hash of their
names (`effect_tag`, `src/lir/tags.rs`). No test had caught this because the tests
of effects across modules built one program for each cache.

### KI-071 — An instance method captures unqualified calls to a module-level function of the same name — NOT REPRODUCIBLE 2026-12-26

**Severity:** High (a silent wrong answer, and a crash natively) · **Area:** Type classes / name resolution; the cause isn't traced · **Verified:** 2026-09-03 · **From:** Flume typeclass conversion

> **Re-measured 2026-10-13: does not reproduce.** The program above, with
> `Ver` wrapping an `Int` and `Ord<Ver>`'s `compare` returning `Int`, prints
> `true` on the VM and on native, with no crash (checked at `a0111491`).
> Which change stopped it was not bisected. The likely one is 0.0.8's step 1e:
> lowering now builds a class-method call only where inference raised a
> `MethodCall` predicate, and inference resolves the bare `compare` to the
> module's own function. It stays open until Phase 3 pins it with a fixture.

Declaring an instance inside a module silently rebinds every *unqualified* call
to a module-level function whose name matches one of the instance's methods.

```flux
module M {
    public data Ordering { Lt, Eq, Gt }

    public fn compare(a: Ver, b: Ver) -> Ordering { ... }

    public fn equals(a: Ver, b: Ver) -> Bool {
        match compare(a, b) { Eq -> true, _ -> false }   // resolves to Ord.compare
    }

    public instance Eq<Ver> => Ord<Ver> {
        fn compare(x, y) { ... }                          // returns Int
    }
}
```

`equals(a, a)` returns `false`. The bare `compare(a, b)` reaches the `Ord`
dispatch stub, which returns `Int`, and the `Ordering` constructor patterns then
never match. Deleting the `Ord` instance restores the correct answer, which is
how the capture was isolated.

The two backends do not agree: the VM produces the wrong answer, and **the
native backend terminates with SIGSEGV**. So this is a parity break and a
memory-safety failure, not only a scoping defect.

**The capture happens after type checking**, which is why nothing reports it.
Inference resolves the bare `compare` to the module's own function and types the
scrutinee as `Ordering`, so the arms check out; the rebinding to the class
dispatch stub is introduced during lowering, when the `Int` it actually returns
is no longer checked against anything. Re-verified 2026-09-03 against the fix for
[KI-072](#ki-072): that check now reports a constructor pattern from the wrong
type, including inside a `module` block, and this program is still silent —
confirming the defect is in lowering, not inference.

**Workaround:** qualify the call (`M.compare(a, b)`), or route internal callers
to a differently named private helper. Qualified calls are unaffected.

Found by adding `Eq`/`Ord` instances to `Flume.Resolve.Version`, which turned 21
of its 60 tests red.

**Closed 2026-12-26.** `tests/parity/method_named_like_a_module_function_ki071.flx`
has the program above as a module of its own, where `equals` calls the bare
`compare` and the module's `Ord` instance has a method of that name. It prints the
right answers on `vm`, `vm_opt`, `llvm` and `llvm_opt`, and with the cache. The
change that stopped it wasn't looked for.

### KI-286 — A call to a function with a class bound is refused with E056 when its body compares the values with an operator — FIXED 2026-12-23

**Severity:** Medium (loud: a valid program doesn't compile; there is a workaround) · **Area:** the arity check (`check_known_call_arity` in `src/compiler/expression.rs`) after operators become method calls (`src/ast/desugar.rs`); the cause isn't proven · **Verified:** 2026-12-11 (0d5d14a2), and as far back as e1f1a90b · **From:** writing the `rbtree_poly` benchmark

```flux
fn pick<k: Ord>(a: k, b: k, c: Int) -> Int { if a < b { c } else { 0 } }
fn main() with IO { print(pick(1, 2, 3)) }
```

This should print `3`. On the VM and natively, with and without `-O`, the
compiler stops with E056: "The `pick` function takes 2 arguments, but 4 were
provided." `==` with an `Eq` bound fails the same way, and so does a body that
calls another bounded function that compares.

A call from a function other than `main` compiles without `-O` and can fail with
it. A body with no comparison works, and so does a function with a `Show` bound,
one that takes only the two compared values, or one with no annotations.

**Workaround:** call the method by name, `lt(a, b)` for `a < b`. The program
above then prints `3` on all four ways.

The operator needn't be in the function that is refused (checked 2026-12-12,
a5626d8f, on the VM). With `ins<k: Ord>(t: Tree<k>, key: k)` comparing with
`key < kx`, a call `count_equal([1, 2, 1, 3, 1], 1, 0)` to
`count_equal<a: Ord>(xs: List<a>, wanted: a, acc: Int)` is refused with E056,
"takes 2 arguments, but 4 were provided", though `count_equal` compares with
`eq(x, wanted)` and nothing calls `ins`. Without `ins`, it prints `3`. Writing
`lt(key, kx)` in `ins` avoids it too, so the workaround has to be applied to
every bounded function in the file. `tests/parity/class_copied_for_a_known_dictionary.flx`
does so.

The likely cause is the name the rewrite creates. `desugar.rs` turns `a < b`
into a call of `lt` and gives the new name the id `ExprId::UNSET`. Inference
records types by id, so the check can read the two-parameter type of `lt` for
another callee with no id of its own. The workaround fits this, since a name
written in the source has its own id. Which callee reads that record hasn't been
traced.

`tests/parity/bench_rbtree_poly.flx` covers only `Int` keys because of this.

**Fixed 2026-12-23** (2112803a) by the change for [KI-315](#ki-315), and closed on
2026-12-26. The likely cause above was the cause: the name in the rewritten call
now has an id of its own, and inference records no type for an expression without
one. The arity check that read the wrong type went away later, with
[KI-107](#ki-107).

`tests/parity/operator_in_a_bounded_function_ki286.flx` has each case above. Built
from the commit before the fix, the compiler refuses it with the error above, with
and without `-O`; built from the fix, it prints the right answers. It passes today
on `vm`, `vm_opt`, `llvm` and `llvm_opt`.

### KI-107 — A generic function can be called with the wrong number of arguments; natively the call runs anyway — FIXED 2026-12-26

**Severity:** High (natively a silent wrong answer, or a crash) · **Area:** type checking (`block_has_call_arity_error`, `src/compiler/statement.rs`), native backend (`lower_call_expr_aether`, `src/lir/lower.rs`) · **Verified:** 2026-12-26 (574e1c3e, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) census c1

```flux
fn add(a, b) { a + b }

fn run() { add(1, 2, 3) }

fn main() with IO { print(run()) }
```

The VM stops with `E1000`, wrong number of arguments. Natively the program
prints 3 and exits 0. It should be refused with `E056`. Each program below was
run six times on each way:

| `run` calls | `vm`, `vm_opt` | `llvm` | `llvm_opt` |
|---|---|---|---|
| `add(1, 2, 3)` | `E1000` | prints 3 | prints 3 |
| `one(1)`, for `fn one(a, b) { 7 }` | `E1000` | prints 7 | prints 7 |
| `add(1)` | `E1000` | crashes, signal 11 | `E1009` |

A call through a variable (`let f = add`, then `f(1)`) does the same.
`tests/programs/runtime_errors/indirect_call_wrong_arity.flx`, which throws the
result away, exited 0 in 15 of 20 native runs and crashed in the other 5.

**Cause.** `block_has_call_arity_error` reads the callee's type with
`hm_expr_type_strict_path`, which gives no answer for a type that still has
variables in it, so a call to a generic function isn't checked. With
`fn second(a: Int, b: Int) -> Int` the same calls get `E056`. The other arity
check, `check_known_call_arity`, reads the type with `hm_expr_type_any` for this
reason, but it runs only when a function is compiled from its AST, and this
first check is what decides that.

Natively the call is then lowered as a direct one, with the arguments it was
given. In the LLVM, `add(1)` is `flux_add(i64 %v0)` for a function of two
parameters, so `add` takes its second one from a register nobody set.

[KI-331](#ki-331) shows the call through a variable.

**Fixed 2026-12-26.** Type inference reports `E056` itself, for any callee whose
type is a function (`infer_call_typed_callee`,
`src/ast/type_infer/expression/calls.rs`), and both checks named above are gone.
Inference sees a call as it was written, before dictionaries are added to it, so
it has nothing to discount. The fix also covers:

- names an import brings in unqualified, and builtins ([KI-146](#ki-146));
- a lambda called directly;
- a constrained function with an argument missing, which stopped with `E000`, an
  internal error;
- functions that call each other. The first call used to decide how many
  parameters the function has, so a wrong one ended in `E998`, or the right ones
  after it were refused. Now each function's own parameter list decides
  (`function_placeholder`, `src/ast/type_infer/statement.rs`).

The tests are `tests/parity/wrong_argument_count_ki107.flx`,
`tests/parity/wrong_argument_count_constrained_ki107.flx` and
`tests/parity/wrong_argument_count_recursive_ki107.flx`.

### KI-146 — A function imported unqualified can be called with too many arguments; natively the extras are dropped — FIXED 2026-12-26

**Severity:** High (silent natively: the extra arguments are dropped) · **Area:** type inference, imports, native backend (`check_known_call_arity`, `src/compiler/expression.rs`) · **Verified:** 2026-12-26 (7ca1e5fe, `vm`, `vm_opt`, `llvm` and `llvm_opt`) · **From:** running `benchmarks/flux/qsort.flx` while repairing the benchmark scripts

A call with too many arguments to a function that reached scope unqualified,
through `exposing` or the auto-injected prelude, is not rejected at compile
time. The VM stops at run time, and the native binary runs, ignores the extra
arguments and exits 0:

```flux
fn main() with IO {
    let a = reverse([1], [2])
    print("#{a}")
}
```

| Call | VM | Native |
|---|---|---|
| `reverse([1], [2])` (prelude) | run-time `E1000: wrong number of arguments: want=1, got=2` | prints `"[1]"` |
| `concat([\|1\|], [\|2\|])` (prelude) | the same `E1000` | prints `"[]"` |
| `length([\|1\|], [\|2\|])` after `import Flow.Array exposing (length)` | the same `E1000` | prints `"1"` |

The same call through a module alias (`A.length([|1|], [|2|])` after
`import Flow.Array as A`), and a call to a one-parameter function the program
defines itself, both fail at compile time with E056 on both backends. So the
arity check misses only names that an import brings in unqualified; the
prelude is one such import (`import Flow.List exposing (..)` and the rest of
`FLOW_PRELUDE_MODULES`, `src/driver/frontend.rs`).

An annotation makes the type checker see the call, but it reports the wrong
thing: `let xs: Array<Int> = concat([|1|], [|2|])` gives E300 "this value has
type `List<_>`" instead of E056.

`benchmarks/flux/qsort.flx` calls bare `concat` on arrays. That has meant
`Flow.List.concat` since arrays left the prelude (ebfb9420), so the program
failed with that E300 on both backends. It now calls `Flow.Array.concat`
(6beb7782), which it needed whatever the fix here: once this is fixed the old
call is an E056.

**Fixed 2026-12-26** with [KI-107](#ki-107): type inference reports `E056`, and it
knows the type of an imported name however it was imported. The old check gave up
on a generic name with no definition in the program, which is what an unqualified
import looks like. Too few arguments are refused too. The test is
`tests/parity/wrong_argument_count_imported_ki146.flx`.

### KI-331 — A function value called with the wrong number of arguments compiles — DUPLICATE OF KI-107 2026-12-26

**Severity:** Medium (loud on the VM; natively see [KI-107](#ki-107)) · **Area:** `infer_call_typed_callee` (`src/ast/type_infer/expression/calls.rs`) · **Verified:** 2026-12-23 (`feat/typed-core-p2`, `vm` and `llvm`) · **From:** proposal 0213's Phase 2, whose typed lint reported it

```flux
fn add(a, b) { a + b }

fn main() {
    let f = add
    let ignored = f(1)      // VM: E1000, want=2, got=1
}
```

A call of a function by its own name with the wrong number of arguments is
refused with E056, unless the function is generic ([KI-107](#ki-107)). Inference sees the same mismatch here, where `f`'s type is
a function of two parameters, and says nothing. The typed lint skips such a call,
since the program would otherwise stop with an internal error.

**Closed.** It has the cause of [KI-107](#ki-107), and the fix this entry suggested
was the one made: inference reports `E056` for any callee whose type is a
function.

### KI-111 — The VM rejects a closure where a function type over `Event` is expected — FIXED 2026-12-23

**Severity:** Medium · **Area:** VM, runtime type checks, async (`matches_value`, `src/runtime/runtime_type.rs`) · **Verified:** 2026-10-17 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) census c1

```
$ flux --no-cache examples/async/24_event_composition.flx
error[E1004]: AsyncError: … Panicked …
  error[E1004]: Type Error
  expected type: (Flow.Event.Event<Unit>) -> Flow.Event.Event<Unit>
  found type:    Closure
  at composed (examples/async/24_event_composition.flx:7:24)
```

`llvm` and `llvm_opt` run the program; `vm` and `vm_opt` fail the runtime
boundary check on a closure passed where a function type is declared.

**Fixed 2026-12-23** (65e8c233) by the change for [KI-190](#ki-190), and closed on
2026-12-26. A closure that carries no contract is now accepted when it takes the
declared number of arguments (`matches_value`, `src/runtime/runtime_type.rs`).
With that change switched off,
`tests/parity/async_event_wrapper_takes_a_closure_ki111.flx` fails with the
error above; with it, the fixture passes on `vm`, `vm_opt`, `llvm` and
`llvm_opt`.

### KI-073 — Result-directed selection is lost on native when routed through a constrained function — FIXED 2026-10-11

**Severity:** High (a silent wrong answer natively) · **Area:** Type classes / native backend (`site_dict_args`, `src/core/lower_ast/emit.rs`) · **Verified:** 2026-09-03 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

```flux
class Convert<a, b> { fn convert(x: a) -> b }
instance Convert<Int, String> { fn convert(x) { to_string(x) } }

fn via<a, b>(x: a) -> b where Convert<a, b> { convert(x) }

fn main() with IO {
    let direct: String = convert(42)   // both backends print "42"
    print(direct)
    let routed: String = via(42)       // VM prints "42", native prints <value>
    print(routed)
}
```

A direct class-method call resolves from the result type on both backends —
that is Stage 4 working as specified. Routing the same call through a
`where`-constrained function loses it on native only.

Since `where C<a, b>` is the *only* spelling that reaches a multi-parameter
class (see [type_class_syntax.md](internals/type_class_syntax.md#3-constraining-a-function)),
this makes multi-parameter classes unusable on the native backend in the general
case.

Reproduced by [`tests/programs/type_classes/syntax_tour.flx`](../tests/programs/type_classes/syntax_tour.flx).

**Fixed 2026-10-11** (997aa0ea), and closed on 2026-12-26. Lowering takes its
dictionaries from the evidence the solver found, so the `where` bound's
dictionary reaches `convert`.
`tests/parity/ki_073_result_selection_through_constrained_fn.flx` prints `"42"`
twice on `vm`, `vm_opt`, `llvm` and `llvm_opt`.

### KI-108 — Native async, channel and HTTP programs crash with a signal — NOT REPRODUCIBLE 2026-12-26

**Severity:** High · **Area:** Native backend, async runtime · **Verified:** 2026-11-10 (c84960d9), channel rows only · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) census c1

Each runs to completion on `vm` and `vm_opt`; natively it is killed:

| file | `llvm` | `llvm_opt` |
|---|---|---|
| `examples/http/hello_http_service.flx` | signal 10 | SIGSEGV |
| `examples/http/json_echo_service.flx` | crash | crash |
| `examples/http/parallel_http_fetch.flx` | signal 5 | crash |
| `examples/http/sse_broadcaster.flx` | signal 10 | crash |
| `tests/replay/fixtures/async_channels.flx` | signal 5 | SIGSEGV |
| `tests/debug/vm/async_channel.flx` | SIGSEGV | works |
| `tests/debug/vm/reverse_async_replayed.flx` | crash | crash |
| `tests/debug/vm/reverse_channel.flx` | crash | crash |
| `tests/replay/fixtures/async_events.flx` | timeout | timeout |

```
$ flux --native --no-cache tests/replay/fixtures/async_channels.flx
native program terminated by signal 11 (SIGSEGV): invalid memory access
```

The table is from the census, which runs four files at a time;
`async_channels.flx` fails the same way run alone, and the others are not yet
rechecked alone. Some may share a cause with [KI-009](known_issues.md#ki-009).

**Rechecked 2026-11-10 (c84960d9):** the five files that aren't HTTP
examples (`async_channels.flx`, `async_channel.flx`,
`reverse_async_replayed.flx`, `reverse_channel.flx`, `async_events.flx`) now
print what the VM prints on `llvm` and `llvm_opt`, and `async_channels.flx`
and `async_channel.flx` do so on 10 of 10 runs each. Which commit changed it
isn't known; [KI-122](known_issues_resolved.md#ki-122)'s fix (8887475f) is the likely one. The HTTP
examples, which need a server, are not rechecked, so this stays open for them.
0190 S17d's generated programs send values between fibers over channels.

**Closed.** On 2026-12-26 (7ca1e5fe) every file in the table prints what the VM prints. The
HTTP examples, which start their own server, ran natively five times each with and without
`-O`, and the other five files three times each without it. Which commit fixed it isn't known;
KI-122's fix is the likely one for the channel programs.

### KI-155 — A self tail call with a constructor application as an argument is rejected with a bogus E082 — FIXED 2026-12-26

**Severity:** High · **Area:** compiler, tail calls · **Verified:** 2026-10-31 (a016592f) · **From:** writing a `lookup` benchmark for proposal 0193

```flux
type T = Nl | Cs(Int, T)

fn build(acc: T) -> T {
    build(Cs(1, acc))
}

fn main() with IO {
    print(1)
}
```

fails to compile with:

```text
error[E082]: Constructor Arity Mismatch
Constructor `Cs` expects 2 argument(s) but got 0.
```

It fails the same way for any constructor (a one-field `Bx(1)` reports
"expects 1 argument(s) but got 0"), with or without parameter types, with
`--no-cache`, and inside an `if` branch, as in the common accumulator shape
`build(i - 1, Cons(i, acc))`. It compiles when the call is not in tail
position (`let r = build(Cs(1, acc))` then `r`), or when the constructor is
bound first (`let next = Cs(1, acc)` then `build(next)`).

"got 0" means the constructor reached the arity check in
`src/compiler/expression.rs` with its arguments already gone, so something
that rewrites self tail calls likely takes the call's arguments and leaves the
nested constructor empty. Not yet known: which pass, and whether a non-self
tail call is affected. `benchmarks/flux/nqueens.flx` passes a constructor in a
call that is not a self tail call and compiles.

**Fixed,** found on 2026-12-26 while going through the open High issues. The program above
compiles and prints 1 on both backends, with and without `-O`. Which commit fixed it isn't
known.

Pinned by `tests/parity/tail_call_constructor_argument_ki155.flx`, and the fuzzer builds
constructors in recursive calls under `--with values`.

### KI-205 — Natively, calling a capturing closure stored in a record literal fails with a wrong argument count — DUPLICATE OF KI-208 2026-12-26

**Severity:** High (a program the VM runs fails natively) · **Area:** native backend, closures read from a map · **Verified:** 2026-11-17 (2c1a8b38 and with the KI-203 fix), `--native` · **From:** a probe for KI-204

```flux
fn main() {
    let k = 3
    let m = { "add": fn(x) { x + k } }
    print(m.add(5))
}
```

```text
$ flux payload_closure.flx --vm
8
$ flux payload_closure.flx --native
error[E1000]: wrong number of arguments: want=2, got=1

  payload_closure.flx:4:11
```

The exit code is 1. Binding the lambda with `let add = fn(x) { x + k }`
first and storing `add` fails the same way. A lambda that captures nothing
works (the KI-203 programs). The cause is not traced yet: `want=2` suggests
the call reaches the lambda's function with its captured `k` as a parameter
but without the closure that supplies it.

Re-verified 2026-11-21 (024974a9): the capture is not the cause; the member
name is. `{ "add": fn(x) { x + 1 } }` with `m.add(5)` fails the same way,
and `{ "plus": fn(x) { x + k } }` with `m.plus(5)` prints 8 natively. LIR
resolves `add` as the library's `add` before it looks in the map: KI-208.

**Closed.** This is [KI-208](known_issues.md#ki-208): only the member's name matters. On
2026-12-26 the program still fails natively with `"add"`, and prints 8 with `"plus"`.

### KI-036 — Linked modules used incompatible effect identities — FIXED 2026-08-25

**Area:** effects, module linker · **Verified:** 2026-08-25 · **From:** [0177](proposals/implemented/0177_package_manager.md) `flux update`

The VM linker originally preserved the compiler-local numeric identifiers in
`HandlerDescriptor` and `PerformDescriptor` constants. Each module has its own
symbol interner, so a `Console` or `Fail` operation compiled in a dependency
could not match the handler installed by the entry module. The runtime then
reported:

```
error[E1009]: unhandled effect: Console (no matching handle block)
```

This was exposed by `flux update`: a cold file-backed git fetch performs
`Console` several calls below `Flume.Build.Graph.update`. The handler was
present; only its numeric identity differed. The linker now interns descriptor
effect and operation names in the shared linked-module interner before the VM
executes the program. A module-linker regression test covers mismatched local
identifiers, and the end-to-end update path moves a dependency pin from v1 to
v2 successfully.

The package CLI also decodes quoted progress lines before reading the final
`ok`/`err` record, so fetch progress does not corrupt the update reply.

### KI-355 — Natively, a tree still in use can change when a match takes one of its fields apart again — FIXED 2026-12-26

**Severity:** High (a silent wrong answer) · **Area:** Aether (`src/aether/insert.rs`) · **Verified:** 2026-12-26 (3cad5566, `--native -O` and `--native --leak-check`) · **From:** the Lean model of the ownership rules, `proofs/aether/`

```flux
fn step(l: Tree, k: Int, r: Tree) -> Step {
    match l {
        Node(Black, _, _, _) -> Step(join(set_red(l), k, r), true),
        Node(Red, lx, kx, rx) -> Step(Node(Black, lx, kx, join(set_red(rx), k, r)), false),
        _ -> Step(Leaf, false),
    }
}
```

`set_red` is a match that builds its node again in red, and inlining puts it inside each arm.
With a red tree `t` that is used again after `step(t, 9, Leaf)`:

| | VM, VM `-O`, native | native `-O` |
|---|---|---|
| `t` before | `R(B(..)B(..))` | `R(B(..)B(..))` |
| `t` after | `R(B(..)B(..))` | `R(B(..)R(..))` |

The plan was wrong without `-O` too when the inner matches were written out by hand, but only
native `-O` was seen to print a wrong tree. A tree nobody else held leaked instead: 200 blocks
for 100 calls.

The planner recorded a match that uses its value up as one that only reads it. So in the second
arm, `rx` was reused in place without a copy while `l` still held it, and the arms that don't
use `l` never released it.

`bench_rbtree_del.flx` has the same shape in `rebalance_left` and `rebalance_right`. It keeps no
old tree, so its output was right.

**Fixed:** a match that releases its value in some arm, or gives it away under a new name, now
counts as taking it. The other arms release the value, and an arm that takes a field apart
copies the field first.

Pinned by `tests/parity/adt_field_matched_again_keeps_the_shared_tree_ki355.flx` and
`a_value_matched_again_in_one_arm_is_released_in_the_others_ki355` in `src/aether/insert.rs`.

### KI-352 — Natively, the text of a value over about 4 KB is cut, or the program crashes — FIXED 2026-12-26

**Severity:** High (a silent wrong answer, or a write past a stack buffer) · **Area:** native value formatting (`flux_to_string` in `runtime/c/flux_rt.c`, `flux_hamt_format` in `runtime/c/hamt.c`) · **Verified:** 2026-12-26 (056c19c4) · **From:** fixing [KI-343](known_issues_resolved.md#ki-343)

`to_string` and interpolation build the text of a list, array, tuple, map or constructor in a
buffer of 4096 bytes.

| | VM | native |
|---|---|---|
| `len(to_string(Some(s)))`, `s` of 8192 characters | 8200 | 6: `s` is left out |
| `len(to_string([s]))` | 8196 | 2 |
| `len(to_string(xs))`, `xs` a list of 1 to 1000 | 4893 | stops with SIGABRT |

An element that doesn't fit is left out with no error. The list printer keeps adding
separators after that, so its position passes the end of the buffer and it writes there. The
other printers stop their loop before the end.

`print` of a map was cut the same way, and never released the text it made. `print` of any
other value writes the parts straight to the output, and was right.

**Fixed.** Every value appends its text to one buffer that grows (`flux_text_value` in
`runtime/c/flux_rt.c`, `flux_text_hamt` in `runtime/c/hamt.c`). The buffer is the one the JSON
writer already had, now shared as `FluxTextBuf`. `print` of a map uses it too, and frees it.

A map's keys are turned into text once and then sorted. Before, each comparison made two
strings, and the text of a map with 10,000 entries took 3.5 s. It now takes about 0.01 s.

Pinned by `tests/parity/to_string_large_values_ki352.flx` and `runtime/c/tests/text_test.c`.

### KI-344 — Natively, a public type's fields can't be read in a file that doesn't import its module — FIXED 2026-12-26

**Severity:** Medium (a loud failure, but only when the program runs) · **Area:** native module compilation (`build_module_compiler`, `src/driver/module_compile.rs`) · **Verified:** 2026-12-25 (`vm` and `llvm`) · **From:** fixing KI-342

```flux
// Lib.flx
module Lib {
    public data Point { Point { px: Int } }
    public fn point() -> Point { Point { px: 8 } }
}

// Mid.flx
import Lib
module Mid {
    public fn pub() { Lib.point() }
}

// main.flx
import Mid
fn main() with IO { print(Mid.pub().px) }
```

The VM prints 8. Natively the program compiles, then stops with `error[E1009]: unwrap
called on None`. `match Mid.pub() { Point { px } -> print(px) }` prints 8 on the VM and
is E081, unknown constructor, natively.

The VM did the same whenever it used a cache, which is the default. Only `--no-cache` worked:
it uses one compiler for the whole program, so that compiler knows every type. The other
builds give each module its own compiler, which learned only the types of the modules that
the file imports by name. In a library module the same read could also be `E430`.

**Fixed** in two parts:

- A module also learns the public types of the modules its imports reach, however deep
  (`preload_reachable_types`, `src/compiler/mod.rs`). It gets the types only, so no function
  comes into scope. A type whose name is also another type's is left out, because types are
  matched by name alone ([KI-099](known_issues.md#ki-099)) and guessing could read the wrong
  field. Such a program still fails as above.
- The cache notices a change to such a type. A cached module is checked against its direct
  imports only, so moving a field in `Lib` would have left `main` reading another field, with
  no error. A module's fingerprint now covers every type it can reach
  (`compute_types_fingerprint`, `src/compiler/module_interface.rs`). Changing a function
  still rebuilds only the modules that import it.

Class instances had the same problem ([KI-353](#ki-353)).

Pinned by `tests/parity/import_type_through_module_ki344.flx`, and by the `_ki344` tests in
`tests/integration/cache_invalidation_tests.rs`, `tests/native_llvm/native_shared_cache_tests.rs`
and `src/compiler/compiler_test.rs`.

### KI-343 — On the VM, an interpolated `Left` or `Right` prints `{}` for its value — FIXED 2026-12-26

**Severity:** High (a silent wrong answer) · **Area:** string interpolation on the VM (`Value::to_string_value`, `src/runtime/value.rs`) · **Verified:** 2026-12-25 (421022db, `vm`; native at 78810f07) · **From:** checking `docs/internals/value_system.md` against the code

```flux
fn main() with IO {
    let l: Either<Int, String> = Left(1)
    let r: Either<Int, String> = Right("a")
    print("#{l}")
    print("#{Some(r)}")
}
```

| | VM | native |
|---|---|---|
| `"#{l}"` | `Left({})` | `Left(1)` |
| `"#{Some(r)}"` | `Some(Right({}))` | `Some(Right("a"))` |

`to_string_value` returns the text `"Left({})"` as it is, where a `format!`
with the value was meant. `print(l)` and `to_string(l)` are right on both.

**Fixed.** The rule is now the same on both backends: a string on its own has no quotes, and
any other value reads as `to_string` gives it. So `"#{Right("a")}"` is `Right("a")`, and
`"#{Some("a")}"` is `Some("a")`, which both backends used to print as `Some(a)`. A constructor
of your own did the same on the VM only.

`Value::to_string_value` and native `flux_to_string_value` each had their own copy of the
cases. Both now handle the bare string and leave the rest to the code behind `to_string`.

Pinned by `tests/parity/string_interpolates_constructors_ki343.flx` and `test_to_string_value`
in `src/runtime/value.rs`.

### KI-349 — Natively, `parse_int` accepts text that isn't an Int — FIXED 2026-12-25

**Severity:** High (a silent wrong answer) · **Area:** native `parse_int` (`flux_string_to_int`, `runtime/c/string.c`) · **Verified:** 2026-12-25 (bb8ef60f) · **From:** checking what KI-039 changes for Ints that come from text

`parse_int(text) + 1` for some texts:

| Text | VM | native |
|---|---|---|
| `"9223372036854775808"` | E1009, could not parse | wraps to the smallest Int: `parse_int` gave the largest |
| `"12x"` | E1009 | `13` |
| `""` | E1009 | `1` |
| `"abc"` | E1009 | `1`, and a crash once KI-039 was fixed |

The C function took the digits it could, ignored the rest, and gave the word for `None` when
there were none. Arithmetic then read that word as an Int.

**Fixed:** native `parse_int` takes what the VM takes, an optional sign and digits with
whitespace around them, within 64 bits. Anything else stops the program with the VM's message.
One difference is left: the VM also skips whitespace outside ASCII, such as a no-break space,
where native code stops.

Pinned by `tests/parity/primop_parse_int_rejects_ki349.flx`.

### KI-348 — On the VM, `min` and `max` of two large Ints give a different Int — FIXED 2026-12-25

**Severity:** High (a silent wrong answer) · **Area:** VM (`src/vm/core_dispatch.rs`) · **Verified:** 2026-12-25 (85a3980a) · **From:** the KI-039 fixtures

```flux
fn main() with IO { print(max(9007199254740993, 1)) }
```

The VM printed 9007199254740992 and native code 9007199254740993. The VM compared two Ints as
Floats and turned the Float back into an Int, and a Float holds only 53 bits of one.

**Fixed:** two Ints are compared as Ints.

Pinned by `tests/parity/arith_int_min_max_exact_ki348.flx`.

### KI-347 — Natively, the string `type_of` returns is never released — FIXED 2026-12-25

**Severity:** Low (a leak per call) · **Area:** Aether (`src/aether/insert.rs`) · **Verified:** 2026-12-25 (85a3980a, `--native --leak-check`) · **From:** the KI-039 fixtures

`print(type_of(3))` left one block. The runtime makes a new string on every call, but `TypeOf`
was missing from the operations whose result the caller owns.

**Fixed** by adding it to them.

Pinned by `tests/parity/string_type_of_released_ki347.flx`.

### KI-346 — Natively, a function that consumes a shared list and returns a Float leaks a box per call — FIXED 2026-12-25

**Severity:** Low (a leak per call) · **Area:** Aether, consuming clones (`src/aether/owned_clone.rs`) · **Verified:** 2026-12-25 (85a3980a, `--native --leak-check`) · **From:** the KI-039 fixtures

```flux
fn total(xs: List<Float>, acc: Float) -> Float {
    match xs {
        [h | t] -> total(t, acc + h),
        _ -> acc,
    }
}
```

A function that takes a list apart has a second copy that consumes the list. When something
else still holds the list, the copy calls the original. That call held the original's raw
Float as a uniform word, so native code boxed it, read it back and never released the box.

**Fixed:** the call holds the result raw, as other calls of that function do.

Pinned by `tests/parity/float_shared_list_walk_released_ki346.flx`.

### KI-039 — Native integers truncate values that the VM boxes — FIXED 2026-12-25

**Severity:** High · **Area:** VM/native parity · **Verified:** 2026-08-26

The VM nanobox falls back to a heap box for integers outside its inline payload,
but native `flux_tag_int` has no equivalent fallback. For example, `2^62`
round-trips on the VM and becomes truncated garbage natively. Reproduce by
printing that value under both backends.

Since KI-256 part b, an Int that a raw worker takes or returns stays a raw
word through direct calls, so a value past 63 bits truncates only where it
reaches a uniform position: a wrapper, a closure, a data field
(`tests/parity/arith_int_workers.flx` prints the VM's values).

**Fixed.** An Int from -2^62 up to 2^62 stays in the word itself. Any other is a heap box of
its own, `FLUX_OBJ_BIGINT`, so native code now holds all 64 bits:

- `flux_box_int` and `flux_unbox_int` (`src/llvm/codegen/prelude.rs`) check the range and the
  form at each place where an Int becomes a word or is read from one. `flux_drop_int` releases
  such a word.
- A literal outside that range is a static box (`src/lir/emit_llvm.rs`).
- The C runtime reads, compares, hashes, prints and does arithmetic on either form
  (`flux_make_int` and `flux_untag_int` in `runtime/c/flux_rt.h`).
- The old helpers that cut an Int (`flux_tag_int` in the prelude, `flux_iadd` and the others)
  are gone.

A box costs an allocation, so loops hold their Ints raw in more places. A function that calls
another module's pure function gets a raw worker too (KI-256, `pure_imports` in
`src/aether/workers.rs`). Before that, `qsort` was about 10% slower and `fannkuch_redux` 24%.
Now, over 19 benchmarks, `nqueens` is 7% slower and `fannkuch_redux` 5%, and the rest are
within 2% or faster. What is left comes from [KI-350](known_issues.md#ki-350) and
[KI-351](known_issues.md#ki-351).

Pinned by the `_ki039` fixtures in `tests/parity/`, `runtime/c/tests/bigint_test.c` and
`tests/native_llvm/native_cross_module_worker_tests.rs`. `cargo xtask fuzz --with bigints`
generates programs whose Ints cross the limit.

### KI-265 — Natively, a Float prints with 15 significant digits and C's notation, where the VM prints the shortest digits that read back exactly — FIXED 2026-12-25

**Severity:** High (silent: the two backends print different text for the same value) · **Area:** native Float formatting (`flux_print_value` in `runtime/c/flux_rt.c`, `flux_float_to_string` in `runtime/c/string.c`); the VM formats with Rust's `{}` (`src/runtime/value.rs`) · **Verified:** 2026-12-09, at bcfd3a4a, with and without `-O` · **From:** Perf Gaps task T14, writing proposal 0210

```flux
fn main() with IO {
    print(0.1 + 0.2)
    print(1.0e20)
    print(1.0e-7)
    print(1.2345678901234567)
    print(0.0 / 0.0)
    print("s=#{0.1 + 0.2}")
}
```

The VM prints `0.30000000000000004`, `100000000000000000000`, `0.0000001`,
`1.2345678901234567`, `NaN` and `"s=0.30000000000000004"`. Natively it is
`0.3`, `1e+20`, `1e-07`, `1.23456789012346`, `nan` and `"s=0.3"`. `inf`,
`-0` and whole values such as `3` print the same on both.

Native code formats a Float with `%.15g` in both `print` and `to_string`
(and so interpolation). Fifteen digits don't always identify a double, so
native output can lose the last digits, and `%g` switches to exponent
notation where Rust's `Display` never does. The VM's `{}` prints the
shortest digits that read back as the same double, laid out without an
exponent, with `NaN` and `inf` spelled Rust's way. A fix gives the runtime
one formatter that matches it. For example, find the shortest precision
from 1 to 17 at which `%.*e` reads back exactly with `strtod`, then place
the digits without an exponent. The JSON encoder's `%.17g`
(`runtime/c/json.c`) is a separate format and stays as it is. Parity
fixtures avoid such values today, so no fixture shows it. Examples:
`.verify/ki265/`.

**Fixed.** `flux_format_double` (`runtime/c/string.c`) writes a double as Rust's `{}` does, and
`print`, `to_string` and interpolation all use it. On 20 million doubles, with every power of
two and the subnormals among them, it gave the same text as Rust.

`Json.as_int` reads a whole Float through its text, so natively it gave 9 for
`9007199254740992.0`. It now gives the number.

Pinned by `tests/parity/float_prints_shortest_digits_ki265.flx` and
`tests/parity/json_as_int_large_float_ki265.flx`.

### KI-040 — `i64::MIN / -1` is unguarded — FIXED 2026-12-25

**Severity:** High · **Area:** arithmetic · **Verified:** 2026-08-26

The VM integer division path and native `sdiv` both leave the two's-complement
minimum divided by `-1` unguarded. Reproduce with `(-9223372036854775807 - 1) /
-1` and compare the backend behavior.

**Fixed.** `MIN / -1` is `MIN` and `MIN % -1` is 0, the wrapped answers, on the VM, natively
and when the compiler folds a constant (`src/vm/binary_ops.rs`, `src/vm/dispatch.rs`,
`emit_int_div_at` in `src/llvm/codegen/arith.rs`, `src/core/passes/const_fold.rs`).

Pinned by `tests/parity/arith_int_min_div_neg_one_ki040.flx`.

### KI-038 — VM slow-path arithmetic is unchecked — FIXED 2026-12-25

**Severity:** High · **Area:** VM backend · **Verified:** 2026-08-26

`src/vm/binary_ops.rs` uses plain `+`, `-`, and `*` on its slow path, while
`src/vm/dispatch.rs` uses wrapping operations on the fast path. With Cargo's
current `overflow-checks = false` the difference is hidden; enabling checks
would make integer semantics depend on the emitted opcode shape. Reproduce with
an integer expression that forces the slow path and compare it with the fast
path equivalent.

**Fixed.** `Int` is a 64-bit two's-complement integer that wraps on every path. The slow path
in `src/vm/binary_ops.rs`, negation and `abs` use the wrapping operations of
`src/shared/int_arith.rs`, as native code does.

Pinned by `tests/parity/arith_int_wraps_on_vm_slow_path_ki038.flx` and the tests in
`src/vm/binary_ops_test.rs`.

### KI-342 — Reading a field of another module's private type is an internal error — FIXED 2026-12-25

**Severity:** Medium (loud, and `public data` works around it) · **Area:** field access and constructor patterns in type inference (`resolve_named_field_access`, `src/ast/type_infer/expression/named_fields.rs`) · **Verified:** 2026-12-25 (421022db, on the VM, with and without a cache); **verified fixed** 2026-12-25 (`vm`, `llvm`, `vm_cached` and `llvm_cached`) · **From:** running a command in `docs/internals/modules.md`

```flux
// Lib.flx
module Lib {
    data Circle { Circle { label: String, radius: Int } }
    public fn mk() -> Circle { Circle { label: "c", radius: 3 } }
}

// main.flx
import Lib
fn main() with IO {
    let c = Lib.mk()
    print(c.label)
}
```

```
error[E998]: Core Lint Failure
  [UntypedBinder] in `main` binder CoreBinderId(1) (`6`) has no type
```

A module's interface carries only its public types
(`preloaded_adt_data_statements`, `src/compiler/mod.rs`), so inference in
`main.flx` doesn't know that `Circle` has fields. The field's type is left as a
hole, and the check of Core's types stops the compile.

The same cause gives other errors, none of which say that the type is private:

| Program | Error |
|---|---|
| `match Lib.mk() { Circle { label, radius } -> … }` | `E998` |
| `fn get(c) { c.label }`, called with a `Circle` | `E490`, can't tell which type it is, though it names `Circle` |
| `{ ...Lib.mk(), radius: 4 }` | `E464`, the type has no named fields |

Passing the value around, printing it and giving it back to `Lib` all work.

**Fixed** by telling inference which types the other modules keep private. Reading a field
of one, updating it with `{ ...c, … }` or reading a field in a pattern is now
`E011 PRIVATE MEMBER`, and the message names the type and its module. That includes a value
that came through a module in between. A pattern that reads no field, such as `Pair(_, _)`,
still compiles ([KI-345](known_issues.md#ki-345)).

The code is in `src/ast/type_infer/private_types.rs`, with calls from
`expression/access.rs`, `expression/named_fields.rs`, `expression/patterns.rs` and `mod.rs`
beside it. `note_private_types` (`src/compiler/mod.rs`) collects the types.

Pinned by `tests/parity/import_private_type_field_ki342.flx`,
`tests/parity/import_private_type_passed_around_ki342.flx` and
`reading_a_field_of_an_imported_private_type_is_e011` in `src/compiler/compiler_test.rs`.

### KI-109 — Natively, an array read from a tuple was used after it was freed — FIXED 2026-10-21

**Severity:** High (a crash or a silent wrong answer) · **Area:** Aether, tuple fields · **Verified:** 2026-10-17; **verified fixed** 2026-12-25 (`vm`, `vm_opt`, `llvm`, `llvm_opt` and `llvm_heap`) · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) census c1

```flux
import Flow.Array as Array

fn main() with IO {
    fn first(state) { state.0 }

    fn step(state, k) {
        let xs = first(state)
        if k % 3 == 0 { state } else { (Array.push(xs, k), k) }
    }

    let end = fold(range(0, 3000), ([||], 0), \(state, k) -> step(state, k))
    print(Array.sum(first(end)))
}
```

This prints 3000000. Natively it crashed or printed 2999. It was filed from an
example program that stopped with "index operator not supported: Object", since
the freed array's memory held another value by the time it was indexed. A small
input worked, which hid that the cause was memory and not indexing.

**Fixed** by 1ee791c9, which copies a tuple's field before an owned use of it.
Its parent, de5d648d, still fails on both this program and the original one.

Pinned by `tests/parity/tuple_fold_state_kept_or_rebuilt_ki109.flx`.

### KI-340 — A call of `list` is accepted at any type — FIXED 2026-12-24

**Severity:** High (natively a wrong answer, with no compile error) · **Area:** `infer_call_unresolved_callee` (`src/ast/type_infer/expression/calls.rs`) · **Verified:** 2026-12-24 (`main` at 045e9367, `vm` and `llvm`); **verified fixed** 2026-12-24 · **From:** proposal 0213's Phase 3, running the suite with `FLUX_VERIFY_EACH=1`

```flux
fn main() with IO {
    let x: Int = list(1, 2)
    print(x + 1)
}
```

The VM stopped with "Cannot add List and Int values", and natively the program
printed a number such as 2149401365.

`list` takes any number of arguments, so it has no scheme, and inference
treated it as a name it doesn't know: its call had the type of whatever it was
used as. The typed lint saw a call of a function of that type and had nothing
to compare it with, until `promote_builtins` made it a `MakeList`.

**Fixed:** a call of `list` is inferred as the list literal of its arguments
is, so the program above is an E300, and so is `list(1, "a")`. A binding named
`list` is still called as itself.

### KI-339 — Natively, a clause that calls `resume` before its last act runs as if that call gave back its argument — FIXED 2026-12-24

**Severity:** High (silent wrong output) · **Area:** `is_arm_tail_resumptive` (`src/core/passes/tail_resumptive.rs`) · **Verified:** 2026-12-24 (also `main` at 045e9367); **verified fixed** 2026-12-24 (`vm`, `llvm` and `llvm_opt`) · **From:** proposal 0213's Phase 3, typing the evidence pass

```flux
(perform Ask.ask(3) * 10) handle Ask {
    ask(resume, n) -> match resume(n) {
        x -> resume(x + 1)
    }
}
```

This gave 40 natively and 310 on the VM. The first `resume(3)` runs the rest of
the handled code, so it is 30, and `resume(31)` is 310.

A clause whose last act is its only `resume` can be called where the perform is,
with a `resume` that gives back its argument. The Core pass that does this checked
that every path ends in a `resume`, but not that there is no other one, so the
first `resume(3)` was 3. It shows only when the perform is written in the handle
itself. Aether's check and the VM's (since [KI-243](#ki-243)) were right.

**Fixed 2026-12-24:** the pass also checks that `resume` appears nowhere else.
`a_clause_that_also_resumes_before_its_last_act_is_not_tail_resumptive_ki339` and
`tests/parity/effect_resume_twice_in_a_clause_ki339.flx` cover it.

### KI-338 — The parity runner waits for its timeout when a program prints more than 64 KB — FIXED 2026-12-23

**Severity:** Medium (tooling: a mismatch took minutes to report, and a program with that much output was called a timeout) · **Area:** `spawn_with_timeout` (`src/parity/runner.rs`) · **Verified:** 2026-12-23; **verified fixed** 2026-12-23 · **From:** proposal 0213's Phase 2, `FLUX_VERIFY_EACH=1 cargo test-all`

The runner read a child's output only once the child had exited. A pipe holds
64 KB, so a child with more to print waited for a reader, and the runner for the
child, until the timeout.

It showed when a fixture's ways disagreed, because the runner then dumps each
way's Core, and the standard library's alone is about 65 KB. One mismatch in
`adt_float_fields.flx`, with seven ways, took more than seven minutes.

**Fixed 2026-12-23:** two threads read the output while the child runs.
`output_longer_than_a_pipe_holds_is_read_ki338` covers it.

### KI-337 — Natively, the code after a call that may suspend forgets that a constructor's Float fields are raw — FIXED 2026-12-23

**Severity:** Medium (`--verify-each` refuses the program with E997; no wrong output seen) · **Area:** `carried_raw_words` (`src/lir/cont_split.rs`) · **Verified:** 2026-12-23 (also `main` at 8b54e7ee); **verified fixed** 2026-12-23 (`llvm`, `llvm_opt`, `llvm_verify` and `llvm_heap`) · **From:** proposal 0213's Phase 2, `FLUX_VERIFY_EACH=1 cargo test-all`

The code after a call that may suspend is copied into a function of its own, a
continuation, with the list of the raw words it defines. The list had block
parameters and the results of instructions and calls, but not the fields a
`match` binds. A constructor's trailing Float fields are raw (proposal 0210), so
a continuation that matched one held a raw word it took for a uniform one.

**Fixed 2026-12-23:** the list includes a `match`'s field binders.
`a_continuation_keeps_the_raw_fields_its_match_binds_ki337` and
`tests/parity/float_fields_matched_after_a_suspend_ki337.flx` cover it.

### KI-336 — Natively, a function `with IO` doesn't expect its callback to suspend on a file operation — FIXED 2026-12-23

**Severity:** High (silent wrong output) · **Area:** `effect_expr_can_suspend` (`src/lir/lower.rs`), and the aliases it is given · **Verified:** 2026-12-23 (`main` at 8b54e7ee); **verified fixed** 2026-12-23 (`vm`, `llvm` and `llvm_opt`) · **From:** proposal 0213's Phase 2, looking into [KI-337](#ki-337)

```flux
fn twice(path: String, f: (String) -> Int with IO) -> Int with IO {
    let a = f(path)
    let b = f(path)
    a * 100 + b
}
```

On a fiber, with an `f` that reads a file of 7 characters, `twice` gave 7
natively and 707 on the VM. Reading a file suspends the fiber. Native code checks
for that after a call only where the enclosing function's effects can suspend,
and `IO` was listed as an effect that can't, though it stands for `Console`,
`FileSystem` and `Stdin`. Written `with FileSystem, Console`, the same function
was right.

**Fixed 2026-12-23** by [KI-324](#ki-324)'s fix: native lowering now sees the
effects `IO` stands for. Functions `with IO` have more continuations than before,
and eleven benchmarks retire the same instructions to within 0.14%.
`tests/parity/file_read_in_an_io_callback_ki336.flx` covers it.

### KI-189 — On the VM, a record update on a record type from another module gives back the record unchanged — FIXED 2026-12-23

**Severity:** High (silent wrong output) · **Area:** VM, records, modules · **Verified:** 2026-11-11 (d08667d0); **verified fixed** 2026-12-23 (`vm`, `vm_cached`, `llvm` and `llvm_cached`) · **From:** the first full-generator hunt (`cargo xtask fuzz --seed 2 --count 200 --with classes,values,effects,async,modules`, cases 40 and 166)

`M1.flx`:

```flux
module M1 {
    public data Rec { Rec { a: Int, b: Int } }
}
```

`main.flx`, beside it:

```flux
import M1 exposing (Rec)

fn main() with IO {
    let v: Rec = Rec { a: 1, b: 2 };
    let w: Rec = { ...v, b: 9 };
    print(w.b);
    print(w);
}
```

Natively it prints `9` and `Rec(1, 9)`. On the VM it prints `2` and
`Rec(1, 2)`, with no error: the update gives back `v` as it was.

It happens wherever the update is written outside the module that declares
the record: with `exposing` as here, through an alias (`import M1 as A`,
`{ ...A.make(1), b: 5 }`), and for a generic record (`Box<a>`). A function
inside `M1` that does the same update works on the VM, and so does the same
record declared in `main.flx`, in any field order. Core lowers the update
(`lower_spread_expression`, `src/core/lower_ast/expression.rs`) for both
backends, and parity finds the shared layers equal, so the fault is on the
VM's side.

The VM rewrites an update to a `match` before it compiles it
(`rewrite_spread`, `src/ast/desugar_named_fields.rs`), which needs the variants
of the record's type. It had an imported type's field names, but not its
variants, so it took the update for one that already had an error, and gave its
base back. The new values weren't compiled either, so an undefined name in one
wasn't reported, natively too.

**Fixed 2026-12-23:** the variants come from the imported declarations inference
already receives (`phase_type_inference`,
`src/compiler/passes/type_inference.rs`). Fuzz seed 1 found it again, once its
generator changed. `tests/parity/record_update_imported_ki189.flx` covers it.

### KI-335 — Applying a lambda moves its `return` to the function around the call — FIXED 2026-12-23

**Severity:** High (a wrong result with no error, the same on both backends) · **Area:** `beta_reduce` (`src/core/passes/beta.rs`) · **Verified:** 2026-12-23; **verified fixed** 2026-12-23 (`vm`, `llvm`, `vm_opt` and `llvm_opt`) · **From:** proposal 0213's Phase 2, [KI-334](#ki-334)'s fixture

```flux
fn applied(k: Int) -> Int {
    let n = (fn(x) {
        if x > 0 { return 5; }
        x
    })(k)
    n + 100
}
```

`applied(1)` gave 5, not 105, on every way. Core reduces a call of a known
lambda to the lambda's body, and `return` in Core means "leave the function
this is in". After the reduction that was `applied`. With `--optimize` the same
happened to a lambda passed to a small function, once the function was inlined.

Both backends compile the same Core, so parity saw two equal answers.

**Fixed 2026-12-23:** `beta_reduce` leaves a call alone when the lambda has a
`return` of its own (`returns_from_frame`, `src/core/passes/helpers.rs`).
`tests/parity/return_in_an_inlined_lambda_ki335.flx` covers it.

### KI-334 — A lambda passed as an argument is checked without its `return`s or its closing `;` — FIXED 2026-12-23

**Severity:** High (native printed a wrong value) · **Area:** `check_lambda_expression` and `check_block_value` (`src/ast/type_infer/expression/checked.rs`) · **Verified:** 2026-12-23; **verified fixed** 2026-12-23 (`vm`, `llvm`, `vm_opt` and `llvm_opt`) · **From:** proposal 0213's Phase 2, the typed lint

```flux
fn call(f: (Int) -> Int) -> Int { f(1) }

fn main() with IO { print(call(fn(x) { x * 2; })) }
```

The body ends in `;`, so it gives `()`, but this compiled. The VM stopped with
E1004 and native printed `()`. A block has one rule for its value when its type
is inferred and had another when it was checked against an expected type, as a
lambda passed as an argument is. The second one:

- said nothing of a block that ends in `;`. When the expected type wasn't known
  either (`map(xs, fn(x) { f(x); })`), it stayed unknown.
- compared a lambda's `return` with the result of the function *around* it. That
  refused correct programs and let a wrong `return` through when the two
  results had the same type.
- took the last `return` or value of a block, not the first `return`, so code
  after a `return` had to have the lambda's result type.
- didn't compare a `return` in a `do` block with the function's result.

**Fixed 2026-12-23:** inferring and checking a block share one walk
(`walk_block`, `src/ast/type_infer/statement.rs`), and a checked lambda collects
its own `return`s. A lambda whose body ends in `;` where a value is needed is
now E300, also when the last statement is `panic(...);`, as it already was for a
named function. `tests/parity/lambda_result_mismatch_ki334.flx` and
`tests/parity/lambda_return_and_semicolon_ki334.flx` cover it.

### KI-333 — A `let` of a nested call can be used at two types — FIXED 2026-12-23

**Severity:** High (native segfaulted) · **Area:** `unify_fun_types` and `unify_many` (`src/types/unify.rs`) · **Verified:** 2026-12-23; **verified fixed** 2026-12-23 (`vm` and `llvm`) · **From:** proposal 0213's Phase 2, the typed lint

A `let` bound to a call like `f(apply(f, n))` got the type `forall b. b`. Using
it as an `Int` and as a `String` compiled, then failed with E1004 on the VM and
segfaulted natively.

Unification handles a function type's parameters and result one after the other,
and looked each variable up only in the bindings of the current step. A variable
the parameters had bound was still free when it came to the result, was bound a
second time, and the first binding was lost. What was left looked like a
variable nothing constrains, so the `let` generalised it.

**Fixed 2026-12-23:** a variable is looked up in the bindings of every enclosing
step (`Bindings`, `src/types/unify.rs`). A unit test there and
`tests/parity/let_of_a_nested_call_at_two_types_ki333.flx` cover it.

### KI-332 — A recursive function's result can be used at a type its body doesn't have — FIXED 2026-12-23

**Severity:** High (native printed an address) · **Area:** `refine_unannotated_self_recursive_return` (`src/ast/type_infer/function.rs`) · **Verified:** 2026-12-23; **verified fixed** 2026-12-23 (`vm` and `llvm`) · **From:** proposal 0213's Phase 2, the typed lint

```flux
fn label(n) {
    if n < 2 {
        "one"
    } else {
        let doubled = label(n - 1) * 2
        "many"
    }
}
```

`label` gives a `String` and uses its own result as an `Int`. It compiled when
it had no annotations. The VM stopped with E1004 and native printed
`2171021188`. The body of such a function is inferred twice, and the second time
the disagreement was found and dropped.

**Fixed 2026-12-23:** it is reported as E300, at the body's value.
`tests/parity/recursive_result_at_another_type_ki332.flx` covers it.

### KI-324 — Natively, a type alias or an effect alias stays in the types of the program's second inference — FIXED 2026-12-23

**Severity:** Medium (the unknown type matched anything, so nothing was refused, but its representation was lost) · **Area:** `prepare_program_for_lowering_internal` (`src/compiler/mod.rs`) · **Verified:** 2026-12-23; **verified fixed** 2026-12-23 (`vm`, `vm_cached`, `llvm` and `llvm_cached`) · **From:** proposal 0213's Phase 2

```flux
alias Op = (Int) -> Int

fn dbl<a: Num>(x: a) -> a { x + x }

fn run(x: Int, f: Op) -> Int { f(x) }

fn main() with IO { print(run(5, dbl)) }
```

The compiler infers a program once to check it and, for native code, once more
before lowering it. Only the first time were aliases replaced by what they
stand for. The second time `Op` was a data type nobody had declared, and `with
IO` in a parameter's function type an effect called `IO`. Both disagreed with
what was passed, and inference let them.

Nothing showed until [KI-090](#ki-090)'s fix, which reads a constrained
function's dictionary from its type where it is used. In the program above that
type was never found, so native compilation stopped with an internal compiler
error, "a predicate it raised (Num) has no answer that can be built".

**Fixed 2026-12-23:** both inferences expand aliases with one function,
`Compiler::expand_aliases` (`src/compiler/pipeline.rs`).
`infer_expr_types_for_program_expands_aliases_ki324`
(`src/compiler/compiler_test.rs`) and
`tests/parity/alias_in_a_parameter_ki324.flx` cover it.

### KI-076 — An operator on a class-constrained type parameter does not dispatch inside a `module` block — FIXED 2026-12-23

**Severity:** High · **Area:** Type classes / dictionary passing · **Verified:** 2026-09-11; **verified fixed** 2026-12-23 (`vm`, `vm_cached`, `llvm` and `llvm_cached`) · **From:** Flume typeclass conversion

> **Re-measured 2026-09-11: the symptom below is out of date.** The trap is no
> longer `cannot compare Adt with OpLessThanOrEqual`. It is now
> `error[E1000]: wrong number of arguments: want=3, got=2`, raised at the
> `x <= y` itself. `want=3` is `lte(dict, x, y)` and `got=2` is `lte(x, y)`, so
> the operator *does* now route to the dictionary-passing method — it just
> arrives without the dictionary. That is a different and later failure point
> than "cannot compare", which was a missing dispatch entirely, so anyone
> working from the description below should re-derive it. The control still
> holds: the identical program at the top level of a script prints `9`.
> Reproduced by `tests/programs/generics/failing/runtime/ki_076_operator_in_module.flx`,
> which is snapshot-pinned, so the next change of symptom shows up as a diff.
>
> **Re-measured 2026-10-13: native now runs; the VM does not.** Since 0.0.8's
> step 1e, native prints `9`, as the top-level control does. The VM still fails with
> `want=3, got=2` at the `x <= y`. Evidence is right on both: the `<=` in
> `bigger` is a `MethodCall` answered from `bigger`'s own `Ord` parameter,
> and the merged program's Core projects `lte` out of it. `want=3` is the arity of
> `Ord<V>`'s instance method with its `Eq<V>` context dictionary first, which
> points at how the VM builds or applies a contextual instance's dictionary
> rather than at the operator. Not yet confirmed.

At top level, a constrained function's operator dispatches through the
dictionary and works on a user type:

```flux
fn bigger<a: Ord>(x: a, y: a) -> a { if x <= y { y } else { x } }   // works
```

The identical function inside a `module` block traps at runtime:

```
cannot compare Adt with OpLessThanOrEqual
```

**The visible consequence is that `List.sort` and `List.sort_by` cannot sort a
user type that has an `Ord` instance.** `sort_by<a, b: Ord>` delegates to
`merge_by_key` ([List.flx](../lib/Flow/List.flx)), whose `key_fn(a) <= key_fn(b)`
is inside `module Flow.List`; the public signature promises `b: Ord` and the
implementation cannot honour it. Annotating the private helpers with `<a, b: Ord>`
does *not* fix it — that was checked, and the constraint reaches them correctly;
the operator is what fails to dispatch.

This is the shape of [KI-061](#ki-061) but for *operators* rather than calls by
name, so that fix did not reach it. The claim in
[Flow/Eq.flx](../lib/Flow/Eq.flx) that "operators desugar through a path that
does carry the dictionary" holds only outside module blocks.

Found by trying to replace the hand-rolled insertion sort in
`Flume.Resolve.Solver` — whose comment explains that the sort is hand-rolled
because `Version` cannot be sorted generically — with `List.sort_by`.

**Fixed 2026-12-23** by the change for [KI-313](#ki-313). Building the
dictionary of a class with a superclass filled the superclass's slot and left
out the instance's own context dictionaries, so `Ord<V>`'s `lte` arrived one
argument short, as the 2026-10-13 note suspected. The program fails at
17a17f5b and prints `9` at 26377f5f, the fix. `--strict` still refuses it with
E425, as it does the same function at the top level: it can't check the return
of a function whose result is a type parameter.
`tests/parity/operator_in_module_ki076.flx` covers it.

Sorting a user type with `List.sort` fails for another reason, now
[KI-329](#ki-329).

### KI-090 — A constrained function passed as a value loses its dictionary — FIXED 2026-12-23

**Severity:** High · **Area:** Dictionary elaboration · **Verified:** 2026-09-07; **verified fixed** 2026-12-23 (`vm` and `llvm`) · **From:** Proposal 0186

Referencing a constrained function *as a value* rather than calling it does not
supply its dictionary, so the callee invokes an arity it does not have:

```flux
fn twice<a>(f: (a) -> a, x: a) -> a { f(f(x)) }
fn dbl<a: Num>(x: a) -> a { x + x }

fn main() with IO { print(twice(dbl, 2)) }
```

```
error[E1000]: wrong number of arguments: want=2, got=1
1 | fn twice<a>(f: (a) -> a, x: a) -> a { f(f(x)) }
  |                                         ^^^^
```

`dbl` is elaborated to take `(dictionary, x)`, but `f` is called with one
argument. Elaboration rewrites *call sites* of a constrained function; a
reference that is not a call has no site to rewrite, and nothing eta-expands it
into one.

**Not caused by generalize-by-arity** — it reproduces identically on `main`,
with proposal 0186 stashed. What stage 6 changes is the *reach*: before it, an
unannotated helper was monomorphic and so carried no dictionary, and only a
function whose author wrote `<a: Num>` could hit this. Now any unannotated
helper over a class method can.

**Fix direction:** the single evidence-passing translation (proposal 0186 stage
5), and *only* that — this was attempted locally first and the attempt is what
established it.

Eta-expanding the reference is the right shape: `dbl` becomes
`λp0. dbl(__dict_Num_Int, p0)`, since Flux calls are arity-checked rather than
curried and the dictionary must be applied alongside the value arguments. But
`insert_dict_args_at_call_sites` cannot build that argument. `resolve_dict_arg`
answers only two cases — the caller already holds a dictionary for exactly this
predicate, or the predicate is concrete — and at a reference the scheme's
predicate is `Num<a>`. The instantiation to `Num<Int>` exists at the *use*, and
Core does not carry it: `CoreVarRef` is a name and a binder id, with no type,
and `hm_expr_types` is keyed by AST `ExprId`.

So the missing information is per-site evidence, which is what
`EvidenceMap`/`EvidenceSite` are for. Resolving it any other way here would
mean guessing an instance from the class name — which is what KI-052 was.

**Second attempt (2026-09-07), from AST lowering with evidence in hand.** This
got the Core right and still failed, and the remaining obstacle is *not* about
evidence. Recorded so the next attempt starts here:

- Evidence reaches lowering once `LowerInputs` carries it. Note the VM path
  lowers through `cfg/mod.rs`, not the `compiler/mod.rs` entry point — wiring
  only the latter leaves the map absent where it matters.
- `Num<Int>` is a *contextual* instance (`instance Add<Int> => Num<Int>` in
  `lib/Flow/Num.flx`), so its evidence is `FromInstance` with a context and
  `translate` yields `DictArg::Applied`. That still names a single global: a
  concrete instance's dictionary is built once, already applied. Only a context
  reaching a `DictArg::Param` must be assembled at the use site.
- Naming works. `dictionary_name(class_id, "Int", interner)` produces the
  module-mangled `__dict_m8_466C6F772E4E756D_Num_Int`, which is the symbol the
  program actually defines.
- The lambda's parameters must **not** be named after the function. `λdbl.
  dbl(dict, dbl)` shadows the callee it wraps.

With all of that, `--dump-core` shows exactly the intended form:

```
let %t568 = (λ%t569. dbl(__dict_m8_466C6F772E4E756D_Num_Int, %t569))
twice(%t568, 2)
```

and **both backends still reject it** — the VM reports the same `E1000` and the
native backend segfaults. So the defect is downstream of Core: a synthesized
`CoreExpr::Lam` needs more than the right shape. The prime suspect is
`param_types: vec![None; n]` and `result_ty: None`, which drive `FluxRep`
selection and closure conversion; every lambda the ordinary path builds carries
types. Fixing that is the next step, not more work on evidence.

**Fixed 2026-12-23** (proposal 0213, Phase 2). Core lowering makes the value a
lambda, `\x -> dbl(dictionary, x)`, with the dictionaries the use's evidence
names and the types inference recorded (`lower_name_as_value` in
`src/core/lower_ast/emit.rs`). Natively that was enough once the lambda had
types.

The VM still failed, for a reason the second attempt missed: `main` handles its
effects, so the VM compiles it from the AST and never reads that Core. The AST
compiler now makes the same lambda from the same evidence
(`src/compiler/constrained_value.rs`). A nested constrained function failed
there until [KI-326](#ki-326) was fixed.

`constrained_fn_as_value_ki090.flx` covers it.

### KI-323 — A projection past the end of a tuple of a known type compiles — FIXED 2026-12-23

**Severity:** High (natively a crash, with no compile error) · **Area:** `infer_tuple_field_access_expression` (`src/ast/type_infer/expression/access.rs`) · **Verified:** 2026-12-23 (`feat/typed-core-p2`, `vm` and `llvm`); **verified fixed** 2026-12-23 · **From:** reading the code while tracing [KI-322](#ki-322)

```flux
fn main() with IO {
    let xs = (1, 2)
    print(xs.5)          // VM: E1009. Native: SIGSEGV
}
```

E492 was reported only when the tuple's type became known after the
projection, as for a parameter. When it was known already, the element got an
unknown type and nothing was said.

**Fixed 2026-12-23.** Both cases report E492, with the same message.
`infer_projection_past_a_known_tuple_is_reported_ki323` covers it.

### KI-320 — An array literal forgets what its later elements say of its type — FIXED 2026-12-23

**Severity:** High (natively a crash, with no compile error) · **Area:** `infer_array_literal_expression` (`src/ast/type_infer/expression/collections.rs`) · **Verified:** 2026-12-23 (`feat/typed-core-p2`, `vm` and `llvm`); **verified fixed** 2026-12-23 · **From:** the typed Core lint of proposal 0213, on `examples/patterns/either_match.flx`

```flux
fn half_more(o: Option<Float>) -> Float { match o { Some(f) -> f + 0.5, _ -> 0.0 } }

fn main() with IO {
    let xs = [|None, Some(1)|]
    match xs[1] {
        Some(o) -> print(half_more(o)),   // VM: E1004. Native: SIGSEGV
        _ -> print("missing")
    }
}
```

Inference checked that the elements could have one type, and then kept the
first element's. `None` says nothing of what the option holds, so the array was
usable as an array of any option. The same program with a list was E300.

**Fixed 2026-12-23.** What each element says is kept, as for a list. An array
whose elements only agree with the first one, such as
`[|None, Some(1), Some("a")|]`, is now E300 too.
`infer_array_literal_takes_its_element_type_from_every_element_ki320` covers
it.

### KI-319 — A method of an instance whose context is on a compound type uses the wrong dictionary — FIXED 2026-12-23

**Severity:** High (a wrong answer on both backends, with no error) · **Area:** `collect_scheme_constraints` (`src/types/quantify.rs`) · **Verified:** 2026-12-23 (`feat/typed-core-p2`, `vm` and `llvm`); **verified fixed** 2026-12-23 · **From:** the typed Core lint of proposal 0213, on `aether_superclass_method_view_ki195.flx`

```flux
class S<a> { fn app(x: a, y: a) -> a }
class S<a> => M<a> { fn twice(x: a) -> a }

instance S<Int> { fn app(x, y) { x + y } }
instance S<a> => S<Option<a>> { fn app(x, y) { ... } }   // adds what they hold
instance S<Option<a>> => M<Option<a>> { fn twice(x) { app(x, x) } }

fn main() with IO { print(twice(Some(5))) }   // Some(10), but printed Some(5)
```

The instance's dictionary gives `twice` what the context asks for, the
dictionary of `S<Option<a>>`. Inference reduced the context through the
instances to `S<a>`, and `twice` was compiled as if it had been given that. It
built an `S<Option<a>>` dictionary from the one it had, so `5` was added as an
`Option`. Both backends compile the same Core, so parity saw nothing.

**Fixed 2026-12-23.** An instance's method keeps the context as it is written.
A function's own `where S<Option<a>>` is still reduced, since its callers read
the same reduced context. A method that needs `S<a>` when its instance offers
`S<Option<a>>` is now an error; it used the wrong dictionary before.
`instance_context_on_a_compound_type_ki319.flx` covers it.

### KI-317 — `!x` has the type of `x`, so arithmetic on a `Bool` compiles — FIXED 2026-12-23

**Severity:** High (natively a wrong number or a crash, with no compile error) · **Area:** `src/ast/type_infer/expression/operators.rs` · **Verified:** 2026-12-23 (`feat/typed-core-p2`, `vm` and `llvm`); **verified fixed** 2026-12-23 · **From:** the typed Core lint of proposal 0213, on `examples/optimizations/desugar_demo.flx`

```flux
fn main() with IO {
    print(!5 + 1)       // VM: E1009. Native: 2
    print(!7.5 + 1.0)   // VM: E1009. Native: SIGSEGV
}
```

`!` takes any value, and gives `true` for a false one. Its type was the type of
its operand, so `!5` was an `Int` to the rest of the program. Correct programs
were refused for the same reason: `!5 == false`, and a function that returns
`!x` as a `Bool`, were E300.

**Fixed 2026-12-23.** `!x` is a `Bool`, and `x` may still be anything. A
function declared to return `Int` whose body is `!x` is now E300.
`not_is_a_bool_ki317.flx` and `not_is_no_number_ki317.flx` cover both sides.

### KI-190 — On the VM, a function declared to return a function stops with E1004 when its body is an unannotated lambda — FIXED 2026-12-23

**Severity:** Medium (loud failure; annotating the lambda's parameter works around it) · **Area:** VM, runtime boundary checks · **Verified:** 2026-11-11 (d08667d0); **verified fixed** 2026-12-23 · **From:** 0201 (writing its parity fixture)

```flux
fn curried(a: Int) -> (Int) -> Int { \b -> a + b }

fn main() with IO {
    let g = curried(1)
    print(g(2))
}
```

On the VM, with and without `--optimize`, this stops at run time with
`error[E1004]: Type Error`, "this value has runtime type `Closure`", expected
`(Int) -> Int`, pointing at `curried`'s signature. `--strict` doesn't reject it
at compile time. Natively it prints `3`.

It prints `3` on the VM too when any one thing changes:
- the lambda's parameter is annotated: `\(b: Int) -> a + b`;
- the return type is left out: `fn curried(a: Int) { \b -> a + b }`;
- the lambda is bound first: `let f = \b -> a + b` and then `f`.

`RuntimeType::matches_value` (`src/runtime/runtime_type.rs`) refuses a
closure that has no `FunctionContract` when the expected function type has
parameters, and a unit test pins that
(`function_runtime_type_rejects_closure_missing_contract`). So the likely gap
is that a lambda with unannotated parameters is compiled without a contract,
although inference knows its type, and the return check then sees no contract.
Not confirmed in the code.

2026-12-21: a lambda whose parameter is annotated with a type variable stops
too. `fn constant<a, b>(x: a) -> ((b) -> a) { \(y: b) -> x }`, called as
`constant("kept")(1)`, is an E1004 on the VM, expected `(Int) -> String`.

Calling the result straight away, `curried(1)(2)`, stops the same way on the
VM. Natively it printed a closure until KI-183 was fixed.

2026-12-04 (a4b0dd6f): the example stops with E1004 only with `--no-cache`.
A default run prints `3`, even the first one, which writes the cache. Koka's
`mstate` benchmark hit it the same way, in `action`'s `\(s) -> c`, and
annotates the parameter (`benchmarks/flux/mstate.flx`).

2026-12-10 (bd623d68): a lambda passed as an argument stops the same way, again
only on the VM with `--no-cache`. `rep` here declares no types at all:

```flux
fn rep(i, n, f) { if i > n { 0 } else { f(i) + rep(i + 1, n, f) } }
fn p(n: Int) -> Int { rep(1, n, \(x) -> rep(1, n, \(y) -> rep(y + 1, n, \(z) -> x + y))) }
fn main() with IO { print(p(4)) }
```

2026-12-20 (`feat/typed-core`): `FLUX_VERIFY_EACH=1` turns the cache off, so
it reaches this bug too. `a_value_with_255_fields_runs`
(`tests/debug/native_debug_heap_tests/effects.rs`) returns a lambda over 255
captures from an unannotated `make`, and its VM run stops with E1004 under the
variable. That run keeps the cache on (`NO_VERIFY_EACH`) until this is fixed.

**Fixed 2026-12-23** in `RuntimeType::matches_value`. The likely gap above was
the cause: a lambda records no types unless its source writes them. The check
now compares how many parameters such a function takes, and nothing else, since
inference has checked its types. It had to be fixed with [KI-314](#ki-314),
which gives more functions a known type and so more of these checks.
`function_value_without_a_contract_ki190.flx` has each program above.

### KI-228 — On the VM, `resume` passed to a parameter annotated with a function type fails the runtime type check — FIXED 2026-12-23

**Severity:** Low (loud; leaving the parameter unannotated works) · **Area:** VM runtime boundary checks (`src/runtime/runtime_type.rs`) · **Verified:** 2026-11-25 (169e7b9a, and `main` at 246f4814); **verified fixed** 2026-12-23 · **From:** writing the effects benchmarks (effect-handlers-bench's nqueens)

```flux
effect Ask {
    ask : () -> Int
}

fn twice(resume: (Int) -> Int) -> Int {
    resume(1) + resume(1)
}

fn one() -> Int with Ask {
    perform Ask.ask() + 1
}

fn main() with IO {
    print(one() handle Ask { ask(resume) -> twice(resume) })
}
```

Native code prints `4`. The VM stops with `error[E1004]: Type Error`, "this
value has runtime type `Continuation`", expected `(Int) -> Int`, at the call
to `twice`. With `fn twice(resume)`, the VM prints `4`.

**Fixed 2026-12-23** with [KI-190](#ki-190): the check accepts `resume` where a
function is expected. `effect_resume_as_a_function_ki228.flx` covers a declared
and an inferred parameter.

### KI-316 — A function that calls itself at another type is lowered for one type only — FIXED 2026-12-23

**Severity:** Low (a wrong type in Core, with no wrong output known) · **Area:** `collect_specializations` (`src/core/lower_ast/mod.rs`) · **Verified:** 2026-12-23 (`feat/typed-core-p2`); **verified fixed** 2026-12-23 · **From:** the typed Core lint of proposal 0213, on `annot_polymorphic_recursion.flx`

```flux
fn nest<a>(n: Int, x: a) -> Int { if n <= 0 { 0 } else { nest(n - 1, [x]) + 1 } }
fn main() with IO { print(nest(3, 7)) }   // 3
```

A function that every caller uses at one type is lowered at that type
(proposal 0187). A function's calls of itself were left out of the count, as
always being at its own type. `nest` has its signature written out, so it may
call itself at `List<a>`. It was lowered with `x: Int`, then passed `x` a list.
A value of unknown type is boxed where it crosses a call, which kept the output
right.

**Fixed 2026-12-23.** Such a function stays polymorphic.
`a_function_recursive_at_another_type_stays_polymorphic_ki316` checks it.

### KI-315 — An expression the compiler makes can have the type of an unrelated one — FIXED 2026-12-23

**Severity:** Low (a wrong type in Core, with no wrong output known) · **Area:** `src/ast/desugar.rs`, `src/ast/type_infer/expression/mod.rs` · **Verified:** 2026-12-23 (`feat/typed-core-p2`); **verified fixed** 2026-12-23 · **From:** the typed Core lint of proposal 0213, on `correct_beside_a_constrained_call_ki273.flx`

```flux
data Switch { Switch { on: Bool } }
fn same<t: Eq>(x: t, y: t) -> Bool { x == y }
fn is_on(s: Switch) -> Bool { s.on }
```

Inference records a type per expression id. Expressions made by the compiler
often have none, which is written as id 0. `x == y` becomes a call of `eq` whose
name had id 0, so `eq`'s type was recorded there. `s.on` becomes a `match`
whose parts have id 0 too, so lowering read the field's type as
`(a, a) -> Bool`.

**Fixed 2026-12-23.** The name in the rewritten call has an id of its own, and
inference records nothing under id 0.
`a_field_beside_an_operator_has_its_own_type_ki315` checks the field's type.

### KI-314 — A function used at one type keeps a type variable for its parameters in Core — FIXED 2026-12-23

**Severity:** Low (a missed optimisation) · **Area:** `src/core/lower_ast/mod.rs`, `function_scheme` · **Verified:** 2026-12-23 (`feat/typed-core-p2`); **verified fixed** 2026-12-23 · **From:** the typed Core lint of proposal 0213, on `examples/` and `tests/`

```flux
fn pick(n, f, x) { if n == 0 { x } else { f(x) } }
fn main() with IO { print(pick(1, \y -> y + 1, 2)) }   // 3
```

`==` keeps `pick` from being generalised, so its use says that `x` is an `Int`.
Its body was typed that way, but Core gave its parameter the type `a`. The
output was right, since a value of unknown type is boxed, which costs time.

Lowering looked the function's type up by name in the final type environment,
where the variables solved after the function was bound still stand.

**Fixed 2026-12-23.** Lowering reads the scheme inference recorded for the
declaration, which has them solved, as it did for a nested function already.
`a_function_left_at_one_type_has_its_uses_types_ki314` checks the types.

### KI-313 — A dictionary's superclass slot can hold a dictionary for another type — FIXED 2026-12-23

**Severity:** High (natively a wrong number, with no error) · **Area:** Type classes / `src/core/passes/dict_elaborate.rs`, `src/compiler/passes/codegen.rs` · **Verified:** 2026-12-23 (`feat/typed-core-p2`, `vm` and `llvm`); **verified fixed** 2026-12-23 · **From:** the typed Core lint of proposal 0213, on `tests/programs/type_classes`

```flux
class Base<a> { fn base(x: a) -> Int }
class Base<a> => Mid<a> { fn mid(x: a) -> Int }

data Box<a> { Box(a) }

instance Base<Int> { fn base(x) { x } }
instance Base<a> => Base<Box<a>> { fn base(b) { match b { Box(x) -> base(x) + 100 } } }
instance Base<a> => Mid<Box<a>> { fn mid(b) { match b { Box(x) -> base(x) } } }

fn both<a: Mid>(x: a) -> (Int, Int) { (base(x), mid(x)) }
fn main() with IO { print(both(Box(1))) }   // (101, 1)
```

`Mid<Box<a>>`'s dictionary must hold `Base<Box<a>>`'s, which is that instance's
function given a `Base<a>`. What it held depended on the instance:

- **Its context has the superclass itself**, as here: the slot held
  `Base<a>`'s dictionary. `base(x)` then ran `Int`'s method on a `Box`. The VM
  stopped with E1004, and natively the program printed an address.
- **It has no context** (`instance Mid<List<Int>>`): the slot held the
  function, with no dictionary given to it. Natively that crashed.
- **Its context has a subclass** (`instance Mid<a> => Mid<Pair<a>>`): the
  dictionary wasn't built, and the use failed with E004.

[KI-077](#ki-077) described the first of these, and its fix corrected the
method's parameters but not the slot. Its example never reads the slot.

**Fixed 2026-12-23.** `superclass_dictionaries`
(`src/types/instance_dictionary.rs`) solves each superclass's predicate at the
instance's own type, from the instance's context, with the solver a use goes
through. The Core pass and both ways the VM builds a dictionary now ask it. The
VM recognised a few fixed forms before; it can now store any dictionary the
solver finds, and stores an imported one after those it is built from.
`superclass_dictionary_at_its_own_type_ki313.flx` and
`superclass_dictionary_imported_ki313.flx` in `tests/parity/` read each slot.

### KI-309 — A native build can link an old Rust runtime, because the remembered archive is never replaced — FIXED 2026-12-23

**Severity:** High (local native tests can pass or fail against old code, with no sign of it) · **Area:** `discover_rust_staticlib` and `flux-staticlib.path` (`src/llvm/pipeline.rs`) · **Verified:** 2026-12-23 (`fix/ki193`, Cargo 1.100.1, macOS); **verified fixed** 2026-12-23 · **From:** fixing [KI-193](#ki-193), whose fix had no effect in `target/debug`

`flux` writes the path of the Rust archive it links to
`target/<profile>/flux-staticlib.path`, and uses that archive as long as its
size and time haven't changed. The code expects a rebuild to remove the old
archive. Under Cargo 1.100's layout each build keeps its own
`build/flux/<hash>/out/libflux-<hash>.a`, so once the file names one of those,
later changes to the Rust runtime are never linked.

On 2026-12-23 `target/debug` still linked an archive from 2026-12-20, with
seven newer ones beside it. `cargo test-all` builds there, so its native tests
ran against that runtime. `target/parity_native` and `target/release`, which
parity, verify and the benchmarks use, linked the newest.

**Fixed 2026-12-23** in `src/llvm/pipeline.rs`. `flux-staticlib.path` now also
records the newest archive there was when the choice was made. While that is
still the newest, and neither archive has changed, the remembered choice
stands; otherwise the archives are checked again, newest first. The newest
isn't always the one to link: `cargo test-fast` builds one without the native
backend. A file in the old format counts as out of date, so nothing has to be
deleted by hand. `a_newer_staticlib_replaces_the_remembered_one_ki309` covers a
newer archive that has the native backend and one that doesn't.

### KI-117 — A top-level function written after its caller is typed from the call — FIXED 2026-12-23

**Severity:** Medium · **Area:** Type and effect inference · **Verified:** 2026-10-18; **verified fixed** 2026-12-23 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S7, `cargo xtask rewrite --kind reorder`

Moving a function below `main`, which calls it, changes whether the program
compiles or runs. Top-level functions are predeclared, so the order should not
matter. Two symptoms:

```
$ flux --no-cache tests/parity/fn_after_its_caller_effect.flx
error[E400]: Missing Effect
requires effect `Console` but the enclosing context does not provide it
   |         count(n - 1)
```

`count` declares `with Acc`; written above `main`, it compiles. The reordered
copy of `tests/parity/effect_tr_loop.flx` fails the same way.

```
$ flux --no-cache tests/parity/fn_after_its_caller_higher_order.flx
error[E1004]: Type Error
  expected type: (Int) -> Int
  found type:    Closure
```

The unannotated higher-order `apply_n` fails the VM's runtime check on the
closure passed to it, which is the check [KI-111](#ki-111) hits. That happens
on `vm`, `vm_strict` and `vm_opt`; `vm_cached` and native print `20`. Written
above `main`, it runs on every way. The reordered copies of
`examples/guide/using_modules.flx` and `using_list_module.flx` fail the same
way.

A third symptom, found while fixing it: a call at a second type is refused.

```flux
fn main() with IO {
    print(keep(1))
    print(keep("one"))    // E300: `keep` expects `Int`
}

fn keep(x) { x }
```

**Cause.** Type inference visited statements in source order. A function
without a complete signature has only a placeholder type until it is inferred,
so a caller written first used the placeholder, and its call fixed the
function's type and effects for every other use. Inference already asked
`plan_block` for the binding groups, which come in dependency order, but read
them back by source position and dropped the order.

**Fixed 2026-12-23** in `src/ast/type_infer/statement.rs`. Programs, modules
and blocks are now inferred in the plan's order, as Core lowering and the VM
compiler already walk them, so a function is inferred and generalized before
anything that calls it. A block's value still comes from the statement written
last. The fixtures are `tests/parity/fn_after_its_caller_ki117.flx` and the two
above, which had been skipped, and
`a_functions_scheme_does_not_depend_on_where_it_is_written_ki117` compares the
schemes. `cargo xtask fuzz --with order` writes functions in any order.

**Some programs are now refused.** In a module, a call to a function written
below it wasn't checked against that function's type, so a mistake went
unreported. With `fn quadruple(x) { double(double(x)); }` above
`fn double(x) { x * 2; }`, the semicolon makes `double` return `()`, and
`quadruple` passes that to `double`. This was E300 only with `double` written
first, and is now E300 in either order.

Mutually recursive functions are still not generalized, wherever they are
written: [KI-312](known_issues.md#ki-312).

### KI-097 — A top-level `Float` binding is recorded in Core as `List<Int>` — FIXED 2026-10-07

**Severity:** Low · **Area:** Core lowering, `--dump-core` metadata · **Verified:** 2026-09-10; **verified fixed** 2026-12-23

`tests/programs/aether/verify_aether.flx` lowers `pi` to:

```
def pi : List<Int> =
    3.141592653589793
```

The value is a `Float`; the recorded `CoreDef::result_ty` says `List<Int>`. The
type is metadata for Core dumps and type-directed passes, not something the VM
reads back, which is presumably why nothing has failed on it.

**Pre-existing and not from the 0.0.7 generics work** — it is in the baseline
snapshot on `main`, committed by `10ffdaef`. Found while attributing snapshot
drift, and filed rather than fixed because it is unrelated to that branch.
`def pi` becomes `List<a>` once G5 generalizes, which is differently wrong; both
spellings point at the same defect in how `result_ty` is chosen for a value
binding.

**Fixed 2026-10-07** by `e052f219`, which wasn't made for this entry. A dump
merges the program with its modules, and their expression ids overlapped, so
`pi`'s type was read from another module's expression. Each module's ids are now
shifted past the last one's. Six snapshots in `tests/snapshots/aether/` have
`def pi : Float`.

### KI-193 — Natively, a TCP operation that fails resumes its fiber with `None` instead of failing it — FIXED 2026-12-23

**Severity:** High (a `String` is `None`, and the program prints it with no error) · **Area:** native runtime, async I/O (`src/runtime/async/native_abi.rs`) · **Verified:** 2026-11-11 (638f4054), on Windows, with the program below; **verified fixed** 2026-12-23 (`fix/ki193`), on macOS · **From:** Windows CI, where `native_http_server_tests::native_http_shutdown_now_closes_active_connection` failed on both tries

```flux
import Flow.Async exposing (..)
import Flow.Tcp as Tcp

fn body() -> String with Async, AsyncFail {
    let listener = Tcp.listen("127.0.0.1", 24681)

    fn server() -> String with Async {
        let conn = Tcp.accept(listener)
        let _wait = sleep(200)
        Tcp.close(conn)
        "server"
    }

    fn client() -> String with Async {
        let conn = Tcp.connect("127.0.0.1", 24681)
        Tcp.close(conn)
        fn read_once() with Async {
            Tcp.read(conn, 16)
        }
        result_or(timeout_result(500, read_once), "closed")
    }

    let pair = both(server, client)
    pair.1
}

fn main() with IO {
    print(run_async_with(with_worker_count(1), body))
}
```

The VM prints `"closed"`: the read on a closed connection fails, so
`timeout_result` gives `Err`. Natively it prints `None` and exits 0. With
`"Ok(" + bytes` in place of `result_or`, the native run stops with
`error[E1009]: 0` at `run_async_with`, a message that doesn't say what failed.

The backend reports a failed operation as `CompletionPayload::Error`. The VM
fails the waiting fiber with an `AsyncError` (`src/vm/core_dispatch.rs`, where
it turns a completion into a `FiberOutcome`). Natively,
`completion_payload_value` maps `Error` to `FLUX_NONE` along with `Unit`, and
the fiber resumes with that value. So `Tcp.read`, typed `-> String`, hands
`None` to code that treats it as a string. The same mapping covers every
error the backend sends this way: connect, read, write, listen, accept and
DNS lookups.

The CI failure is this bug, reached through timing. `shutdown_now` closes the
server's end of the open connection. When the handler has already read the
request, the close ends the connection normally, the client's read gets `""`
and the test sees `"closed"`, which is what happens locally (50 passing runs,
30 of them with every core busy). On the slower Windows runner the test's
fixed sleeps (client connects at 50 ms, shutdown at 100 ms) can let the close
come while the request is still unread. Windows then resets the connection,
the client's read fails, and the program printed `None` on both tries. That
reading of the timing is not confirmed. The VM twin of this test orders its
steps with channels (5237f48c); the native one still uses sleeps, and moving
it to channels alone would hide this bug.

It failed CI again on 2026-12-23 (PR #96): `None` on the first try, and a
pass on the second.

**Fixed.** A failed operation now fails its fiber, as on the VM
(`route_backend_completion` and `failed_operation`,
`src/runtime/async/native_abi.rs`). `try` and `timeout_result` give
`Err(Panicked(message))`, and with no `try` the run stops with the backend's
message, such as `read on unknown handle`. A DNS lookup that finds no address
fails the same way; no test covers that case.

The tests are `tcp_failed_operation_is_an_error_ki193.flx` and
`tcp_failed_read_uncaught_ki193.flx` in `tests/parity/`. They read and write
a connection that was never opened, which takes the same path as a reset
connection and needs no port. The CI test should now print `"closed"` when
Windows resets the connection; that run hasn't been reproduced.

### KI-308 — A declared return type isn't checked while the body's type has an unsolved variable: `fn f() -> Int { None }` compiles — FIXED 2026-12-22

**Severity:** High (a wrong answer, silently, natively) · **Area:** `check_return_annotation` and `is_certain_mismatch` (`src/ast/type_infer/function.rs`) · **Verified:** 2026-12-22 (`fix/ki229-ki242-ki307`, and `main` at `5b61b135`); **verified fixed** 2026-12-22 (`fix/ki229-ki242-ki307`) · **From:** the corpus check of [KI-307](#ki-307)'s fix

```flux
fn f() -> Int { None }

fn main() with IO {
    print(f() + 1)
}
```

It compiles. The VM stops at run time with E1004, "expected type: Int";
natively it prints `1`. A body of `[]` is let through the same way.

**Cause.** Since [KI-304](#ki-304)'s fix, a return mismatch is reported only
when it is certain: the unifier tried to bind a type parameter, or neither
side has a variable left to solve. `Option<?a>` against `Int` has one, so
the mismatch is dropped, though no solution for `?a` can make an `Option` an
`Int`.

**Fixed.** `is_certain_mismatch` also counts the pair of types the unifier
failed on when their heads differ (`is_head_conflict`, same file). The pair
is the innermost one, so `[None]` against `List<Int>` is refused on `Option`
against `Int`. A function against data counts as well, so
`fn f() -> Int { \x -> x }` is refused too, though
`InferType::heads_conflict` leaves functions out for the call-argument
check. A variable, an `HktApp` and an associated type still leave the
mismatch undecided.

One example existed only because of this:
`tests/programs/type_system/failing/192_perform_arg_unresolved_strict_e425.flx`.
Its one E425 came from `main`'s `None` against `Unit`, and the unresolved
perform argument it was named for is now inferred, so it was removed. Two
more, `79_hm_module_generic_call_mismatch.flx` and
`206_hm_stage2_generic_module_arg_mismatch.flx` in the same folder, ended a
`main` declared `-> Unit` in `None`, and end in `()` now. A program that
ends a `-> Unit` function in `None` gets E300, and `()` is the change. In
strict mode, `tests/programs/type_system/failing/74_hm_index_non_indexable_compile_mismatch.flx`
gets an E300 beside its E425, since `x[0]` is an `Option` and `bad` returns
`Int`. The tests are `return_type_head_mismatch_ki308.flx` and
`return_type_head_ok_ki308.flx` in `tests/parity/`, and one in
`tests/type_inference/static_type_validation_tests.rs`.

### KI-307 — A unit value prints `None`, because at run time it is Option's `None` — FIXED 2026-12-22

**Severity:** High (a wrong answer, silently: natively a map loses a unit value) · **Area:** the unit value on both backends: `Value::None` on the VM (`src/runtime/value.rs`, `src/vm/`), `FLUX_NONE` natively (`runtime/c/`, `src/lir/`) · **Verified:** 2026-12-22 (`main` at `5b61b135`) · **From:** planning the fix of [KI-229](#ki-229) and [KI-242](#ki-242)

```flux
import Flow.Map as Map

fn nothing() {
    let x = 1;
}

fn main() with IO {
    print(nothing())
    print([nothing(), print("y")])
    print(Map.get(Map.set({}, 1, nothing()), 1))
}
```

Both backends print `None` for `nothing()` and `[None, ()]` for the list. The
map lookup prints `Some(None)` on the VM, and `None` natively.

**Cause.** Unit has two values at run time. A block with no value, and every
unit result of the runtime, is the word that also stands for Option's `None`:
`Value::None` on the VM, `FLUX_NONE` (0) natively. Only the literal `()` is
different, a tuple with no fields, which prints `()`; `print`'s default
handler answers with one, so `print("y")` gives `()`. Natively,
`flux_hamt_get` answers `FLUX_NONE` for a missing key, so a stored unit
reads as absent.

**Likely fix:** give unit its own value on both backends, distinct from
`None`, and make `()` that value too.

**Fixed 2026-12-22.** Unit has its own value on both backends: `Value::Unit`
on the VM, stored inline and pushed by a new `OpUnit`, and the word
`FLUX_UNIT` (12) natively, for which `FLUX_MIN_PTR` moved from 12 to 16.
Every unit result of either runtime gives it: `print`, writes, sleeping,
yielding, cancelling, channel sends and closes, and the rest. The results
that mean Option's `None`, such as a receive on a closed channel or a
timeout, keep `None`. Natively `write_file` answered `true` on success, and
it answers unit now. A unit value prints `()`, and a map keeps it. With
[KI-229](#ki-229)'s fix, the literal `()` is that value too, so unit has one
value.

The VM checks a function's declared `Unit` result against that value, so
`fn main() -> Unit { None }` stopped with E1004; it compiled because of
[KI-308](#ki-308), whose fix now refuses it. Two examples did this, and
return `()` now. Fixture:
`unit_value_prints_unit_ki307.flx`.

### KI-242 — A clause that doesn't resume can't give back unit: E300, "expected type: Unit, found type: ()" — FIXED 2026-12-22

**Severity:** Medium (loud; a non-unit type works) · **Area:** type inference of handler clauses, the two spellings of unit · **Verified:** 2026-11-26 (f485c6da, and `main` at 246f4814) · **From:** writing the parsing_dollars benchmark

```flux
effect Stop {
    stop : () -> ()
}

fn s() with Stop {
    perform Stop.stop()
}

fn main() with IO {
    s() handle Stop { stop(resume) -> () }
    print(1)
}
```

The clause aborts: it gives back unit, the handled expression's type, and
the program should print `1`. Both backends reject it with `error[E300]:
Type Mismatch` at `s()`: "expected type: Unit, found type: ()".

| Clause (`.verify/ki242/`) | Result |
|---|---|
| `stop(resume) -> ()` | E300 |
| `stop(resume) -> unit()`, where `fn unit() { () }` | E300 |
| `stop(resume) -> resume(())` | 1 |
| `stop : () -> Int`, `s() -> Int`, `stop(resume) -> 0` | 0 |

Writing the operation's result as `Unit` or annotating `s` makes no
difference. The note under [KI-093](#ki-093) records that `Unit` and `()`
don't unify, and that one site, `resume_argument_type_for_operation_return`,
reconciles them for `resume`'s argument. A clause's own result has no
such reconciling, so an abort to a unit-typed handle can't be written.

Workaround: give the operation and the handled code a non-unit type. Flux
operations aren't polymorphic, so triples' `fail` already returns `Int`,
and so does parsing_dollars' `stop`.

**Fixed 2026-12-22,** with [KI-229](#ki-229): `()` has the type `Unit`, so a
clause can give back `()` to a handle of type `Unit`, and
`resume_argument_type_for_operation_return` is gone. Fixture:
`handler_abort_unit_ki242.flx`.

### KI-229 — A function annotated `-> ()` is rejected, even when its body is `()` — FIXED 2026-12-22

**Severity:** Low (loud; leaving the return type out works) · **Area:** type annotations, the unit type · **Verified:** 2026-11-25 (169e7b9a, and `main` at 246f4814) · **From:** writing the effects benchmarks

```flux
fn nothing() -> () { () }

fn main() with IO {
    nothing()
    print(1)
}
```

Both backends reject it with `error[E300]: Return Type Mismatch`, "this
expression has type `()`" and "`nothing` was declared to return `Unit`". The
help suggests changing the return type to `()`, which is what it already is.
Without the annotation the program prints `1`. An effect operation declared
`-> ()` works, and so does one declared `-> Unit`. A function annotated
`-> Unit` with a `()` body is rejected the same way, so the annotation and
the value have two different unit types.

2026-12-21: since [KI-305](#ki-305)'s fix, an `if` with no `else` requires its
branch to be `Unit` when it can't tell the type. With
`fn run_if(c: Bool, f) with IO { if c { f() } }`, the call
`run_if(true, \() -> ())` is refused, "expected type: Unit", because the
lambda gives the other unit. `\() -> print("x")` works.

**Fixed 2026-12-22.** The value `()` has the type `Unit`, the type of the
annotation `()` and of a block with no value. `InferType::tuple`
(`src/types/infer_type.rs`) gives `Unit` for a tuple of no elements, and
literals, patterns and type expressions build tuple types through it. Core
lowers `()` to the unit literal and the pattern `()` to a wildcard, and both
backends' fallback paths do the same. `Eq` and `Ord` hold for `Unit` by the
structural rule that covered the empty tuple (`structural_builtin_evidence`,
`src/types/class_solver.rs`), so `() == ()` still compiles. The empty-tuple
case in `if_without_else_type` is gone, and `run_if(true, \() -> ())`
compiles. A message that named the type of a value `()` now says `Unit`.
Tests: `unit_type_ki229.flx` in `tests/parity/`, and
`the_value_unit_has_the_type_unit_ki229` in
`tests/type_inference/static_typing_closure.rs`.

### KI-305 — An `if` with no `else` has its branch's type, but its value is `()` when the condition is false — FIXED 2026-12-21

**Severity:** High (natively a wrong answer for an Int and a crash for a Float) · **Area:** inference, `infer_if_expression` (`src/ast/type_infer/expression/control_flow.rs`) and the checked `if` in `expression/checked.rs` · **Verified:** 2026-12-21 (`main` at `4dc73690` on the VM, and `feat/typed-core-p1` on the VM and natively); **verified fixed** 2026-12-21 (`fix/ki183-ki304-ki305`) · **From:** `FLUX_VERIFY_EACH=1 cargo test-all` in proposal 0213's Phase 1

```flux
fn f(n: Int) -> Int {
    let y = if n < 2 { n }
    y + 1
}

fn main() with IO {
    print(f(1))
    print(f(5))
}
```

This compiles. `f(5)` stops with E1009 on the VM (`Cannot add None and Int
values`), and native prints `1`. With Float in place of Int, native crashes
with SIGSEGV. `fn f(n: Int) -> Int { if n < 2 { n } }` compiles too, and
natively `f(5)` is `0`. With `--verify-each` the first program is an E997: a
literal gives a Uniform word where a Raw(Int) one is wanted.

**Cause.** With no `else`, inference returns the type of the `then` block and
says nothing about the missing branch, which lowering fills with `()`.

**Fixed.** An `if` with no `else` is `()`, so its branch may give only `()`,
or not finish, as in `if n < 2 { return n; }` when every path returns. Any
other value is an E300, "Missing Else Branch", on that value; ending it with
`;` discards it. `if_without_else_type`
(`src/ast/type_infer/expression/control_flow.rs`) decides this, both when the
`if` is inferred and when it is checked against an expected type.
`fn f(n: Int) -> Int { if n < 2 { return n; } }` is refused too, since it
gives no Int when the condition is false. With `-O`, `if false { … }` used to
become `None`, an Option, and is now `()`.

The workaround in `discard_value` (`src/core/lower_ast/mod.rs`) is gone. The
tests are `if_without_else_type_error_ki305.flx` and
`if_without_else_ok_ki305.flx` in `tests/parity/`, and
`a_discarded_if_without_an_else_does_not_have_its_branch_s_type_ki305`. No
`.flx` file had to change, and one test in `tests/vm_runtime/vm_tests.rs` got
an `else`.

A branch whose type isn't known has to be `Unit`, so
[KI-229](#ki-229)'s two unit types show up in one more place.

### KI-304 — A function may return a value that isn't of its declared type when a declared type parameter is involved — FIXED 2026-12-21

**Severity:** High (natively a wrong answer, with a pointer read as an Int) · **Area:** inference, `check_return_annotation` and `is_settled` (`src/ast/type_infer/function.rs`) · **Verified:** 2026-12-21 (`main` at `4dc73690` on the VM, and `feat/typed-core-p1` on the VM and natively); **verified fixed** 2026-12-21 (`fix/ki183-ki304-ki305`) · **From:** proposal 0213's Phase 1, reading the types `--dump-core=debug` now prints

```flux
fn swap<a, b>(x: a, y: b) -> (a, b) { (y, x) }

fn main() with IO {
    let p = swap(1, "s")
    print(p.0 + 1)
}
```

This compiles. The VM stops with E1004, a value with the wrong runtime type,
and native prints `2182492389`. The smallest case is
`fn cast<a>(x: a) -> String { x }`: `cast(5) + "!"` compiles, and both
backends stop at run time with E1009. `fn cast<a, b>(x: a) -> b { x }`
compiles too.

**Cause.** The type of the body doesn't unify with the annotation, since `a`
is rigid. `check_return_annotation` reports that only when both types pass
`is_settled`, which means concrete, or an associated type that can't reduce
over the signature's own rigid variables. A type that mentions `a` in any
other way passes neither test, so the mismatch is dropped, and inference goes
on with the declared type.

The other checks of a rigid variable work: `x + 1` with `x: a`, a call such
as `get(0) + 1` whose result is `a`, and an early `return x` are all E305.

**Fixed.** `check_return_annotation` now reports a mismatch no later inference
can undo (`is_certain_mismatch`, `src/ast/type_infer/function.rs`): every
variable on both sides is rigid, or the error itself is that a rigid variable
would be bound. A type over a variable still to be solved is left alone as
before. The message names the type parameters, "declared to return `(a, b)`",
where every variable used to print as `_`.

Reporting it needed two more fixes, for correct programs the dropped error had
hidden:
- A nested function or a lambda didn't see the enclosing function's type
  parameters. In `fn outer<a>`, the `a` of a nested `fn inner() -> List<a>` was
  an unrelated type that shared the name, as in 16 functions of
  `lib/Flow/Stream.flx`. It is now the enclosing `a`
  (`type_params_in_scope`), unless the nested function declares its own.
- The scheme of a class method held `Element<c>` as an ordinary type, not as
  the class's associated type, so it didn't equal the `Element<c>` of an
  annotation. Schemes are normalized before inference uses them
  (`normalize_preloaded_schemes`, `src/ast/type_infer/mod.rs`).

An instance method is checked the same way: `fn fmap(x, func) { x }` compiled
for a `Functor<List>`. One example had that mistake,
`tests/programs/compiler_errors/kind_invalid_instance_head_e473.flx`, and was
changed so that it still shows only its own error. The tests are
`return_type_param_mismatch_ki304.flx` and `return_type_param_ok_ki304.flx` in
`tests/parity/`, and two in
`tests/type_inference/static_type_validation_tests.rs`.

### KI-183 — Natively, `f(a)(b)` gives back the closure `f(a)` returns, without calling it — FIXED 2026-12-21

**Severity:** High (silent wrong output natively; a closure in an `Int`) · **Area:** Core, native calls · **Verified:** 2026-11-10 (89ba0d17); **verified fixed** 2026-12-21 (`fix/ki183`) · **From:** 0190 S17b (`cargo xtask fuzz reduce` drifted onto it from the exit plant, 3 of 3 reductions)

```flux
fn adder(n: Int) -> (Int) -> Int { \(x: Int) -> (x + n) }

fn main() with IO {
    print(adder(10)(1));
    let h: Int = adder(30)(1);
    print(h);
    let g: (Int) -> Int = adder(20);
    print(g(1));
}
```

The VM prints `11`, `31` and `21`, with and without `--optimize`. Natively
the first two print `<unknown obj=0xf5>` (the closure, printed as in
[KI-182](known_issues.md#ki-182)), so `h`, declared `Int`, holds a closure; the third prints
`21`. `(adder(40))(1)` does the same, and so does a helper with no
parameters (`zero()(1)`), except under `llvm_opt`, which inlines that one.

Core already holds the chained call as one call with both arguments:
`--dump-core` shows `adder(10, 1)` for a one-parameter `adder`. The VM applies
the extra argument to what `adder(10)` returns. Native code makes a direct call
with the extra argument, which is dropped, as it drops the extra arguments of
[KI-146](#ki-146); here the program is valid.

The fuzz generator binds a returned closure before calling it, so its
programs don't show this. `reduce` inlined such a `let` (`let v = f14();
print(v(0, 86))` became `print(f14()(0, 86))`), and the ways still differed on
stdout.

The merge also evaluated the second call's argument before the first call ran:
in `noisy(3)(argument(4))`, native ran `argument` first.

**Fixed** in `src/core/passes/canonicalize.rs`, which merged `f(a)(b)` into
`f(a, b)` whatever `f`'s arity. Flux has no partial application, so `f(a)` is
always a whole call and there is nothing to merge: the rule is gone. ANF binds
the first call's result, as a `let` in the source did. The workaround in
`benchmarks/flux/mstate.flx` and its fixture went with it. Tests:
`call_and_case_canonicalize_keeps_a_call_of_a_calls_result_ki183` and the
parity fixture `closure_returned_and_called_at_once_ki183.flx`.

### KI-302 — Inference doesn't look inside `#{…}`: a type error there compiles, and a class method called there finds no instance — FIXED 2026-12-21

**Severity:** High (natively, a silent wrong answer) · **Area:** type inference of interpolated strings (`infer_expression`, `src/ast/type_infer/expression/mod.rs`) · **Verified:** 2026-12-21 (`feat/typed-core-p1`, VM and native; the code is the same on `main`); **verified fixed** 2026-12-21 (`feat/typed-core-p1`) · **From:** proposal 0213's Phase 1, where the parameter of a lambda inside an interpolation had no type

```flux
fn inc(n: Int) -> Int { n + 1 }

fn main() with IO {
    print("v=#{inc("a")}")
}
```

This compiled. The VM stopped at the call with `error[E1004]`, expected Int,
and native printed a number made from the string's address, such as
`"v=2189218149"`, and exited 0.

A valid program failed too. With a class `Describe` that has an instance for
Int, `print("v=#{describe(3)}")` stopped on both backends with `No instance
of Describe.describe for the given type`.

Inference gave an interpolated string the type String without visiting its
parts. So nothing in them was checked, and a class method called there raised
no predicate, which left its call without an instance. Undefined names and
missing effects were still reported, by other passes.

**Fixed** in `infer_expression`, which infers each part. A part may have any
type. A program with a type error inside `#{…}` no longer compiles. Tests:
`a_lambda_inside_an_interpolation_types_its_parameters_ki302` and the parity
fixtures `interpolation_type_error_ki302.flx` and
`interpolation_resolves_a_class_method_ki302.flx`.

### KI-295 — A nested function that shadows another records that function's result type in Core — FIXED 2026-12-20

**Severity:** Low (a wrong type in Core; no wrong output found) · **Area:** AST to Core lowering of nested functions (`nested_function_signature`, `src/core/lower_ast/mod.rs`) · **Verified:** 2026-12-20 (`feat/typed-core`); **verified fixed** 2026-12-20 (`feat/typed-core-p1`) · **From:** proposal 0213's Phase 0, where Core lint's rep check (rule 8) found nested functions recording the wrong parameter types

```flux
fn helper(x: Int) -> Int { x }

fn outer() -> String {
    fn helper(s: String) -> String { s + "!" }
    helper("hi")
}

fn main() {
    print(outer())
    print(helper(1))
}
```

Lowering looks up a nested function's scheme by its bare name in the final
type environment, which finds whatever was bound last under that name: here
the top-level `helper(x: Int) -> Int`. So the nested `helper`'s `Lam` records
`result_ty: Int` for a function that returns a String. Both backends print
`"hi!"` and `1`.

Its parameter types came from the same lookup and recorded `s` as an Int,
which the rep check reports. Phase 0 stopped recording a nested function's
parameter types, since its binders already take no rep from that scheme
(`bind_annotated_param`). The result type is still recorded, because LIR
reads a closure's result rep from it, and dropping it would change how every
nested Int function returns natively.

The fix is proposal 0213's task 2.2: inference keeps each binding's scheme by
its id, and lowering reads the nested function's own scheme
(`resolved_binding_schemes_by_span` has it today, keyed by span, and doesn't
reach lowering).

**Fixed** by task 2.2 of proposal 0213, moved into Phase 1. Inference
records each binding's scheme under its id (`TypeRecords.binding_schemes`,
keyed by `Statement::binding_id()`), and lowering reads a nested function's
own scheme (`nested_function_scheme`). The nested `helper` now records `s` as
a String and `result_ty: String`, and its parameters take their reps from
that scheme again. Nested functions without annotations, such as the
prelude's `map_go` and `rev_acc`, now give their Int and list parameters
`IntRep` and `BoxedRep` where they had `TaggedRep`, so the code both backends
emit for them changes. Test:
`a_nested_function_records_its_own_types_not_a_same_named_ones_ki295` in
`src/core/lower_ast/mod.rs`.

### KI-287 — Natively with `--leak-check`, `collection_alloc_chunk_refill` takes 20 s, where it takes 0.014 s without it — FIXED 2026-12-20

**Severity:** Low (the debug heap only; no wrong answer) · **Area:** the native debug heap (`--leak-check`, `runtime/c/`) · **Verified:** 2026-12-12 (a5626d8f), and the same with 1845fb6b; **verified fixed** 2026-12-20 (`feat/typed-core`), 19.7 s and passing on `llvm_heap` · **From:** a full parity run for proposal 0212 S1

`tests/parity/collection_alloc_chunk_refill.flx` keeps a tree of several MB
alive while it builds and frees trees of about 0.5 MB many times. Built with
`--native --leak-check`, it prints the right three lines in 19.7 to 20.2 s on
an Apple M5 Pro. Built with `--native` alone it takes 0.014 s, and the VM
takes 0.66 s. The compilers at a5626d8f and 1845fb6b give the same times, so
the change came before them.

Parity gave a way 20 s (`DEFAULT_TIMEOUT_SECS` in `src/parity/runner.rs`),
so `llvm_heap` passed or timed out on this fixture from one run to the next.
It passed in a run on 2026-12-11 and timed out twice on 2026-12-12, so the
fixture skipped `llvm_heap`.

The debug heap records each block it hands out, so it was expected to be
slower, but not by more than a thousand times. A cost that grows with the
number of live blocks at each allocation or free would have fitted, since the
large tree keeps many blocks live.

**Fixed** with KI-299, which found the cost: the debug heap records a
16-frame stack at every allocation and every free, a fixed cost per block
rather than one that grows with the live blocks. Heap parity now gives each
way 300 s (`xtask/src/parity.rs`), and the fixture no longer skips
`llvm_heap`: it takes 19.7 s there and passes. The debug heap's cost stays.

### KI-299 — Under `--leak-check`, a native loop that allocates millions of blocks outruns parity's 60-second limit — FIXED 2026-12-20

**Severity:** Medium (heap parity failed, so `cargo xtask verify` failed, on programs that are right) · **Area:** the debug heap (`runtime/c/rc.c` under `FLUX_DEBUG_HEAP`, which records stacks through `flux_capture_site` in `src/runtime/backtrace_abi.rs`); a limitation of its design · **Verified fixed:** 2026-12-20 (`feat/typed-core`), by heap parity on both fixtures with the new limit · **From:** heap parity in `cargo xtask verify`, which timed out on both fixtures on `main`

```flux
type Gen = Empty | Thunk(Int, () -> Gen)

fn gen(i: Int) -> Gen {
    if i == 0 { Empty } else { Thunk(i, \() -> gen(i - 1)) }
}

fn pull(a: Int, g: Gen) -> Int {
    match g {
        Empty -> a,
        Thunk(v, f) -> pull(v + a, f()),
    }
}

fn main() with IO {
    print(pull(0, gen(2000000)))
}
```

This is `tail_call_passes_a_closure_calls_result_ki234.flx`. Built with
`--native`, it prints 2000001000000 in 0.22 s. Built with `--native
--leak-check`, it prints the same and reports no leak, but takes 73.4 s and
peaks at 1.04 GB. Parity stopped it at 60 s, so its `llvm_heap` way failed.
`tail_call_to_another_function_ki235.flx` takes 0.26 s and 109.1 s.

The time grows with the stream's length: 1.15 s for 25,000 elements, 2.09 s
for 50,000 and 3.97 s for 100,000, about 38 µs an element with the debug
heap against 0.1 µs without. Each element allocates a `Thunk` and a closure.
The debug heap gives every block a prefix and records a 16-frame stack with
`backtrace::trace` when it is allocated and again when it is freed. It never
gives a freed block back, so it can report a later use of it, which is where
the memory goes.

Both fixtures need their 2,000,000 turns: at that length the bugs they guard
overflowed the stack.

Fixtures that finish well inside 60 s alone can still cross it among verify's
parallel jobs. In `verify typed-core-p0b` two more timed out:
`bench_constraints.flx`, 32.1 s alone on the debug heap against 0.32 s
without it, and `effect_forwarded_performs_ki244.flx`, 21.5 s against
0.22 s.

**Fixed** in `xtask/src/parity.rs`: a parity run with `llvm_heap` among its
ways gives each way 300 s, about twice the slowest fixture's time alone, as
nextest's `terminate-after` does, so a program that hangs still fails. The
two tail-call fixtures no longer skip `llvm_heap`, and both pass on it. The
debug heap's cost per block is by design and stays.

KI-287 was this cost too, filed on 2026-12-12 for
`collection_alloc_chunk_refill.flx` (20 s on the debug heap, 0.014 s
without), before its cause was known. It is resolved with this entry, and its
fixture no longer skips `llvm_heap` either.

### KI-300 — `free_port()` picks a new offset at every call, so two tests in one process can get the same port — FIXED 2026-12-20

**Severity:** Low (a network test could fail now and then) · **Area:** tests, `free_port()` in `tests/support/scratch.rs` · **Verified fixed:** 2026-12-20 (`feat/typed-core`), by `free_port_gives_each_call_in_a_process_its_own_port_ki300` · **From:** looking into KI-301 after `cargo xtask verify typed-core-p0b`

KI-141's fix meant each process to start at its own offset in 20000–29999
and count up from it, so that calls in one process never repeat a port. But
`free_port()` computed the offset inside the call, from the process id and
the clock's nanoseconds, so every call started somewhere new and the counter
only added to a random number. `verify` runs the suite with `cargo test`,
where a binary's tests run as threads of one process. Two tests that called
`free_port()` could then draw the same port, and the second to bind it
failed.
Under nextest each test is its own process, and the network tests run one at
a time in the `network` group, so the CI runs rarely met it. A thousand
calls in one process gave 954 different ports.

This was the first suspect for KI-301, but that failure came back after the
fix.

**Fixed** in `tests/support/scratch.rs`: the offset is drawn once per process
and kept in a `OnceLock`, so the counter's steps give each call its own port.
Test: `free_port_gives_each_call_in_a_process_its_own_port_ki300` in
`tests/vm_runtime/vm_tcp_echo.rs`, where 1,000 calls give 1,000 ports.

### KI-262 — Natively, `flux_call_closure` saves six register pairs before it tests for an exact call — FIXED 2026-12-11

**Severity:** Low (a constant cost on every call through the closure trampoline) · **Area:** the trampoline compiled code emits for a closure call (`emit_call_closure` in `src/llvm/codegen/closure.rs`) · **Verified:** 2026-12-07, at a9fdc730 with `-O` on an Apple M5 Pro, by disassembly and `sample` · **From:** Perf Gaps task T7 (proposal 0207 S2)

`flux_call_closure` takes a closure, an argument array and a count. When
the count is the closure's remaining arity, the common case, all it does is
branch to the closure's entry. Its other paths, a partial application that
builds a new closure and an over-application that calls twice, keep values
in callee-saved registers across calls, and the prologue that saves them
comes before the test, so the exact path runs it too:

```
stp x28, x27, [sp, #-0x60]!   ; six pairs saved
...
add x29, sp, #0x50
sub sp, sp, #0x10
ldr x3, [x0]                  ; the entry
ldrsw x21, [x0, #0x8]         ; the remaining arity
cmp w21, w2
b.ne <not exact>
sub sp, x29, #0x50
ldp x29, x30, [sp, #0x50]     ; six pairs restored
...
br x3
```

That is 22 instructions where about 6 do the work. It takes 6.6% of
generator's samples and 7.2% of resume_nontail's. KI-247's fix took it off
the in-place perform by calling the clause's entry from the runtime; every
other call still pays it: compiled code's calls of a closure value, and the
runtime's calls through `flux_call_closure_c` (resume, compose and prompt
trampolines).

Compiled code paid more than that: its calls went to the C function
`flux_call_closure_exact`, which checked the closure and then called the
trampoline. The two took about 58% of the samples of the `lookup` benchmark,
which calls a closure for every element of a list.

**Fixed** in `src/llvm/codegen/closure.rs` and `src/lir/emit_llvm.rs`:

- Compiled code makes the runtime's three checks in place
  (`flux_call_closure_inline`): the value is a pointer, to a closure, that takes
  this many arguments. It then calls the closure's entry. Anything else still
  goes to `flux_call_closure_exact`, so the errors are the same.
- The trampoline's other paths are in a function of their own,
  `flux_call_closure_inexact`, so an exact call through the runtime saves no
  registers for them.

Natively with `-O`, `lookup` takes 0.35 s, from 0.57 s (0.583× the
instructions), `pyth` 0.51 s, from 0.80 s (0.753×), and `rbtree_poly` 0.38 s,
from 0.43 s (0.829×). The handler benchmarks that resume or install most retire
0.90 to 0.95×, and no benchmark retires more. Tests: `*_ki262` in
`closure.rs` and `tests/native_llvm/llvm_closures.rs`.

### KI-285 — An argument with an effect runs once per read of the parameter, or never, when the call is reduced — FIXED 2026-12-11

**Severity:** High (silent: an effect repeated, dropped or out of order, with no error) · **Area:** beta reduction in Core (`src/core/passes/beta.rs`) · **Verified:** 2026-12-11 (24bbe3f9) · **From:** the `pyth` benchmark, whose `size(4000)` ran at every step

```flux
fn noisy(x: Int) -> Int with Console {
    print("ran")
    x
}

fn twice() -> Int with IO { (\(x: Int) -> x + x)(noisy(2)) }
fn main() with IO { print(twice()) }
```

This should print `"ran"` once, then `4`. It printed `"ran"` twice, on the VM and
natively, with and without `-O`. A parameter nothing reads dropped the effect,
and two parameters read in the other order swapped theirs.

`beta_reduce` put each argument's expression in place of its parameter, whatever
the argument did. A lambda called directly in the source was enough to reach it.
With `-O`, `try_inline_call` (`src/ast/type_informed_fold.rs`) also makes such a
call out of a call to a small pure function, so ordinary calls were affected too.
A call in `main` looked right on the VM without `-O`, because `main` goes through
the VM's AST compiler.

[KI-168](#ki-168) was the same mistake in another pass.

**Fixed** in `src/core/passes/beta.rs`: an argument that may have an effect is
bound by a `let` around the body, in the order of the call, and a pure one is
still substituted. Regression fixture:
`tests/parity/beta_argument_with_an_effect_runs_once_ki285.flx`. Unit tests in
`src/core/passes/tests.rs`: `beta_binds_an_argument_that_may_have_an_effect_ki285`
and `beta_substitutes_a_pure_argument`.

### KI-284 — The compiler crashes when an operation takes a variable that is read again later — FIXED 2026-12-10

**Severity:** Medium (loud: the compiler panics; moving the operation into a named function works around it, though `-O` can inline that function back) · **Area:** lowering of Core's operations to CFG (`src/core/to_ir/primop.rs`) · **Verified:** 2026-12-10 (bd623d68), and as far back as e1f1a90b · **From:** writing Koka's `pyth` benchmark

```flux
fn ap(x, f) { f(x) }
fn p(n: Int) -> Int { ap(n, \(x) -> ap(x + 1, \(y) -> ap(y + 1, \(z) -> x + y + z))) }
fn main() with IO { print(p(1)) }
```

This should print `6`. On the VM and natively, with and without `-O`, the
compiler stopped with a panic, "Aether-only expressions cannot be projected
back into semantic Core" (`src/aether/mod.rs`). It needs no closures: a
`panic(s)` in one branch of an `if`, with `s` read after the `if`, crashed it
too.

Aether marks the arguments an operation consumes (`CorePrimOp::takes_arg`),
and wraps such an argument in a `Dup` when its variable is read again later.
Above, `x + 1` takes `x`, a parameter of unknown type that is unboxed there,
and the inner closure captures `x` afterwards. The lowering to CFG expected a
`Dup` only in the arguments of collections and of the array changes. Every
other operation's arguments were turned back into Core first, and Core has no
`Dup`.

KI-281 ends in the same panic for another reason: there the inliner has
already read the wrong variable.

**Fixed** in `src/core/to_ir/primop.rs`: the arguments of every operation are
lowered from Aether as they are, so a `Dup` is lowered wherever it stands. The
special cases for collections and arrays are gone. Regression fixtures:
`tests/parity/closure_reads_its_parameter_then_captures_it_ki284.flx` and
`tests/parity/toplevel_panic_argument_is_read_again_ki284.flx`.

### KI-250 — The VM compiles about two functions in three through its AST compiler, because every `if` or `match` keeps a function off the CFG path — FIXED 2026-12-10

**Severity:** Low (VM speed and memory; the output is right) · **Area:** the VM's choice of compiler (`compile_function_statement` in `src/compiler/statement.rs`, `can_compile_ir_cfg_function` in `src/compiler/cfg_bytecode.rs`) · **Verified:** 2026-12-05 (f29307af), with a temporary probe on the choice · **From:** KI-249, whose bug was only on the AST path

```flux
fn with_binding(x: Option<Int>) -> Int {
    match x { Some(v) -> v, _ -> 0 }
}

fn without_binding(x: Option<Int>) -> Int {
    match x { Some(_) -> 7, _ -> 0 }
}
```

The VM has two compilers: the CFG path, which compiles Aether's output and
so gets its reuse and drop work, and the AST compiler. The CFG path is meant
to be the primary one: the comment above the choice says it "handles all
well-typed functions". Neither function above reaches it, for two reasons.

- **Pre-validation reports an error that isn't there.**
  `block_has_undefined_identifier` walks a `match` arm's body without the
  names its pattern binds, so the `v` in `Some(v) -> v` counts as undefined.
  `quick_validate_function_body` then reports an error, and the function
  goes to the AST compiler, where none is found.
- **The CFG gate takes a forward branch for a loop.**
  `can_compile_ir_cfg_function` refuses any jump to a block at or before
  the jumping one in the function's block list. The lowering puts the join
  block of an `if` or `match` right after the entry block, ahead of the
  arms, so each arm's jump to it counts as backward. `without_binding` is
  refused this way. The refusal returns `None`, whose comment calls it
  unreachable behind a `debug_assert!(false)`, but the dev and test
  profiles turn debug assertions off, so it is never seen.

Across the 260 fixtures in `tests/parity`, prelude included, the VM
compiled 86,650 functions:

| | Functions |
|---|---|
| CFG path | 30,527 (35%) |
| AST: pre-validation reported an error | 37,826 |
| AST: no IR function, HM diagnostics | 2,358 |
| AST: refused by the CFG gate, every one a backward jump | 12,922 |
| AST: the CFG path's compile failed | 3,017 |

In the KI-249 fixture, all 148 functions that failed pre-validation failed
on the undefined-identifier check. The 3,017 compile failures haven't been
looked at. None of the 357 functions that contain a `handle` was compiled
by the CFG path, so the VM's handles all come from `compile_handle`: why
KI-249 was on the AST path only, and why proposal 0207's S1 had no VM half
to reach. Examples: `.verify/ki250/`.

**Tried 2026-12-05, not merged** (`.verify/ki250/fix_attempt.patch`). Opening
the gate alone made tak take 4.4× the time, nqueens and binarytrees 3× and
deriv 2.8×, and broke rbtree, rbtree_del and cfold. The CFG path gave every
value a local, loaded every top-level name of the module on entry, and read
a nested pattern's field before it had tested the constructor around it.

**Fixed** in three parts:
- **Lowering** (`src/core/to_ir/`, `src/cfg/passes.rs`): a top-level name is
  loaded where it is used, a nested pattern is tested by branching, so a
  field is read only once its constructor matched, and blocks are ordered so
  that every jump goes forward.
- **Emitter** (`src/compiler/cfg_stack_code.rs`, new, and
  `src/compiler/cfg_bytecode.rs`): a value used once, by what comes next,
  stays on the stack, a constant or a top-level name is pushed again at each
  use, and the other values share locals.
- **Choice** (`src/compiler/statement.rs`, `src/compiler/own_code.rs`): the
  checks before the CFG path know the names that patterns and nested blocks
  bind. They also report what only the AST compiler did: an unknown
  constructor or a wrong field count in a pattern (E081, E085), and a guard
  that isn't a Bool (E300).

Over the 282 fixtures of `tests/parity`, prelude included, with the same
temporary probe:

| | Functions |
|---|---|
| CFG path | 51,101 (54%) |
| AST: a lambda or a handler | 15,990 |
| AST: no IR function of its own, such as a nested `fn` | 13,601 |
| AST: a module-qualified name, nearly all of them one-line aliases of the prelude's instance methods | 13,079 |
| AST: an error | 184 |

What still goes to the AST compiler is [KI-279](#ki-279). All 31 benchmarks
print the same output and take less time on the VM, at the smoke sizes:

| | Before | After | | Before | After |
|---|---:|---:|---|---:|---:|
| tak | 1,557 ms | 1,212 ms | cfold | 450 ms | 373 ms |
| nqueens | 2,175 ms | 2,008 ms | binarytrees | 398 ms | 332 ms |
| deriv | 953 ms | 688 ms | nbody | 1,532 ms | 702 ms |
| rbtree | 1,952 ms | 1,429 ms | generator | 1,110 ms | 309 ms |

Tests: those ending in `_ki250` in `src/compiler/compiler_test.rs`,
`src/core/to_ir/mod.rs`, `src/cfg/passes.rs` and `tests/parity/`.

### KI-235 — On the VM, a tail call to another function that releases a value first keeps a frame, so a loop through two functions overflows the stack — FIXED 2026-12-10

**Severity:** Medium (a crash on a long loop; one function calling itself works) · **Area:** VM backend, tail calls (Aether → `cfg/` → `src/compiler/cfg_bytecode.rs`) · **Verified:** 2026-11-26 (dece3a75, and `main` at 246f4814) · **From:** fixing KI-234

```flux
fn walk(n: Int, a: Int) -> Int {
    if n == 0 { a } else { step(n, a, [n]) }
}

fn step(n: Int, a: Int, xs: List<Int>) -> Int {
    walk(n - 1, a + len(xs))
}

fn main() with IO {
    print(walk(2000000, 0))
}
```

Each call in the loop is a tail call, so it should run in constant stack
and print `2000000`. Native does, in 2 MB. The VM prints `10000` with
10,000 turns, and stops with `E1009 stack overflow` from 100,000 turns on.

The Aether is what a jump needs. `step` owns `xs`, and releases it before
the call: `drop xs in aether_call[owned, owned] walk(…)`. Without the list,
the same two functions with only `Int` parameters run 20,000,000 turns in
constant stack, so the VM does turn some tail calls to another function into
jumps. A stream of closures pulled through two functions (`sum` and
`sum_next` in KI-234) fails the same way.

`cfg_bytecode.rs` emitted `OpTailCall` only for a function calling itself,
and compiled a tail call to another function as `OpCall` and a return.

**Fixed** with [KI-250](#ki-250): every tail call on the CFG path reuses the
frame. Fixture: `tail_call_to_another_function_ki235.flx`, which now runs on
every way.

### KI-275 — A name bound again in a nested block is E001 or accepted, depending on which of the VM's compilers takes the function — FIXED 2026-12-10

**Severity:** Medium (a correct program is rejected; another name is the workaround) · **Area:** block scopes in the VM's AST compiler (`compile_if_expression` in `src/compiler/expression.rs`), which reports errors for both backends · **Verified:** 2026-12-10, at 03cdec01, on both backends · **From:** Perf Gaps task T17, listing the errors [KI-250](#ki-250)'s fix could lose

| In a function | Result |
|---|---|
| `if a > 0 { let c = 1; c } else { let c = 2; c }` | E001 |
| `let b = 1; if a > 0 { let b = 2; b } else { b }` | E001 |
| `let b = 1; (b, do { let b = 2; b })` | accepted |

The AST compiler kept every name of a function in one scope, except those a
pattern binds. The check before the CFG path counts names per block. An `if`
sends a function to the AST compiler, so fixing KI-250 would have changed
the first two rows.

**Fixed:** an `if` branch and a `do` block are scopes of their own, so all
three rows are accepted. Two `let`s of one name in the same block are still
E001, and so is a `let` named like a parameter in the function's own block.
Tests: `nested_block_reuses_a_name_ki275` and
`same_block_binds_a_name_twice_ki275` in `tests/parity/`.

### KI-274 — On the VM, the value of `let b = b + a` reads an empty slot instead of the `b` it shadows — FIXED 2026-12-10

**Severity:** High (a correct program stops at run time; another name is the workaround) · **Area:** `Statement::Let` in the VM's AST compiler (`src/compiler/statement.rs`) · **Verified:** 2026-12-10, at 03cdec01 · **From:** [KI-275](#ki-275)

```flux
fn g(a: Int) -> Int {
    let b = 10
    let f = \(x) -> { let b = b + x; b }
    f(a) + b
}

fn main() with IO { print(g(1)) }
```

Natively this prints 21. The VM stopped with E1009, "Cannot add Uninit and
Int values". The same happened in a nested function, and to a local named
like a global or a top-level function, in any function the AST compiler took
([KI-250](#ki-250)): it bound the new name before it compiled the value.

**Fixed:** in a function the name is bound after its value. A lambda that
calls the local it is bound to (`let go = \(n) -> go(n - 1)`) is now E004
when compiled, where it stopped with E1001 when it ran. At the top level
such a lambda works on both backends, and still does. Test:
`let_value_reads_the_shadowed_name_ki274` in `tests/parity/`.

### KI-273 — A function that calls one with a class constraint compiles with a name bound twice, an assignment or a missing argument — FIXED 2026-12-10

**Severity:** High (a wrong program is accepted, and natively computes with an argument that was never passed) · **Area:** the choice between the CFG path and the AST compiler (`requires_ir_only` in `compile_function_statement`, `src/compiler/statement.rs`) · **Verified:** 2026-12-10, at 8c4e3e08, on both backends · **From:** fixing [KI-271](#ki-271)

```flux
fn same<t: Eq>(x: t, y: t) -> Bool { x == y }

fn two(a: Int, b: Int) -> Int { a + b }

fn g(a: Int) -> Bool { same(a, two(1)) }

fn main() with IO { print(g(1)) }
```

`g` should be rejected with E056, as it is when `same` takes two `Int`s.

| In `g` | Without the constraint | VM | Native |
|---|---|---|---|
| `two(1)`, an argument short | E056 | E1000 when it runs | prints a result |
| `[\|1\|]["x"]` | E300 | E1009 when it runs | prints a result |
| `-"x"` | E300 | E1009 when it runs | E1009 when it runs |
| `let b = 1; let b = 2;`, or a `let` named like a parameter | E001 | runs | runs |
| `let b = 1; b = 2;` | E002 | runs | runs |

Such a function needs the CFG path, which passes dictionaries from the
evidence; the AST compiler can't. So what the checks before the CFG path find
is ignored, and the CFG path reports none of these. KI-271's fix compiles the
body with the AST compiler first and keeps only its effect errors, since it
also reports errors that aren't there ([KI-270](#ki-270)). Keeping these
codes as well may be enough. Examples, with a control for each:
`.verify/ki273/`.

**Fixed:** E001, E002, E003, E056 and E300 are now reported from that compile
along with the effect errors. Its other errors are still left out.

The fix also changed `let _`. Two in one function were E001, except where
this bug lost the error, and a test relied on that. A function can now have
any number of them. At the top level a second one is still E001, and a
repeated `_` parameter is still E007.

No program in `lib/`, `examples/`, `tests/`, `benchmarks/` or `docs/` is
newly rejected, with or without `--strict`. Tests:
`errors_beside_a_constrained_call_ki273`,
`correct_beside_a_constrained_call_ki273` and
`let_underscore_repeated_ki273` in `tests/parity/`.

### KI-271 — A call inside an operand, a tuple, a `return` or an instance method isn't held to the function's declared effects — FIXED 2026-12-10

**Severity:** High (an undeclared effect is accepted silently) · **Area:** the checks before the CFG path (`quick_validate_function_body` in `src/compiler/statement.rs`) · **Verified:** 2026-12-10, at e0a71844, on both backends · **From:** Perf Gaps task T17, checking what [KI-250](#ki-250)'s fix could break

```flux
fn noisy() -> Int with IO { print("x"); 1 }

fn f(a: Int) -> Int { a + noisy() }

fn main() with IO { print(f(1)) }
```

`f` should be rejected with E400, as it is when its body is `noisy()`. It
compiles, and prints `"x"` and `2`.

| Where the call is | Result |
|---|---|
| the whole body, a call's argument, inside a lambda | E400 |
| an operand of `+` or `-`, a field of a tuple, list, array, map, `Some` or `Left`, an interpolation, an index, the object of `.0` | accepted |
| `return noisy();`, `let b = a + noisy()` | accepted |
| a `perform` of an undeclared effect, as an operand | accepted |
| an argument or a statement in a function that calls one with a class constraint | accepted |
| `x + noisy()` in an instance method or a class's default method | accepted |
| any of these in a function with an `if` or `match` | E400 |

Only the AST compiler reports a missing effect. A function that would take
the CFG path is first searched for calls it isn't allowed to make, and goes
to the AST compiler if there is one. But each of these searches walks the
body by hand and ends in `_ => false`, so it never looks inside an operand.
A function that calls one with a class constraint takes the CFG path
whatever the search finds.

A function with an `if` or `match` is safe only because KI-250 sends it to
the AST compiler. So this has to be fixed before KI-250. Examples:
`.verify/ki271/`.

**Fixed:** the checks before the CFG path now search the body with the AST's
own visitor (`src/compiler/own_code.rs`), which reaches every expression. Only
the search for undefined names still walks by hand. The checks for a wrong argument count, a bad index, a bad
negation and a name bound twice use it too: inside an operand, those also
failed at run time, or natively computed a wrong value.

A function that only the CFG path can compile is first compiled by the AST
compiler when a check finds something. Its effect errors are reported, and
the rest of that result is thrown away. [KI-273](#ki-273) was what this left
out.

A `let` that destructures now binds its names even when its value has an
error. Each use of one was reported as undefined (E004) before, which hid
the E400.

No program in `lib/`, `examples/`, `tests/`, `benchmarks/` or `docs/` is
newly rejected, and the 31 smoke benchmarks run the same number of VM
instructions. Tests: `effect_undeclared_in_an_operand_ki271`,
`effect_undeclared_in_a_statement_ki271`,
`effect_declared_in_an_operand_ki271` and
`type_errors_in_an_operand_ki271` in `tests/parity/`.

### KI-261 — `Array.update`, `push` and `concat` copy the whole array even when it is unique, on both backends, and `Array.get` allocates a `Some` — FIXED 2026-12-10

**Severity:** Medium (a loop that changes or builds an array is quadratic; rewriting it as a list is the workaround) · **Area:** the array primops natively (`runtime/c/array.c`, the borrow modes in `CorePrimOp::takes_arg`, `src/core/mod.rs`) and on the VM (`src/vm/core_dispatch.rs`, the intrinsic wrapper in `src/compiler/statement.rs`, local loads in `src/compiler/`) · **Verified:** 2026-12-09, at 4a0815e7, with `--debug-heap` natively and `--metrics` on the VM · **From:** Perf Gaps task T15

An array is persistent, and every change builds a new one, even when the
old one has no other reference and dies at the call:

```flux
import Flow.Array as Array

fn turns(n, xs) {
    if n == 0 { xs } else { turns(n - 1, Array.update(xs, n % 100, n)) }
}

fn main() with IO {
    print(Array.sum(turns(1000, Array.range(0, 100))))   // 5050
}
```

Natively, on the debug heap, per 1,000 turns:

| Loop | Allocations | Bytes, 1,000 turns | Bytes, 2,000 turns |
|---|---:|---:|---:|
| `Array.update` of a 100-element array | 1,000 | 0.86 MB | 1.68 MB |
| `Array.push` onto the result | 1,000 | 4.0 MB | 16.0 MB |
| `Array.concat(xs, [\|n\|])` | 2,000 | 4.0 MB | 16.1 MB |
| `unwrap_or(Array.get(xs, i), 0)` | 1,000 | | |

- **Natively** the array primops borrow their array (`array.c`: "lent
  their arguments"), so the runtime can't tell a dying array from a live
  one. Each call allocates `len` slots exactly, copies, and dups every
  element; `push` has no spare capacity. `CorePrimOp::borrows_args` calls
  `push`'s and `concat`'s arguments consumed for a call by name, which
  `array.c` doesn't do.
- **On the VM** `Value::Array` is an `Rc<Vec>`, and `ArrayPush` already
  uses `Rc::make_mut`, which writes in place when the count is 1. It never
  is: `ArraySet` and `ArrayConcat` clone the `Rc` out of their arguments
  first, the intrinsic wrapper (`intrinsic fn update … = primop ArraySet`)
  loads its parameter with a copy, and the caller's local keeps its copy
  unless it is read exactly once in the whole function.
- **`Array.get`** returns `Option<a>`, so every hit allocates a `Some`,
  natively (`flux_wrap_some`) and on the VM, which the caller unwraps at
  once.

So `Array.map`, `filter`, `zip`, `enumerate`, `tabulate` and `range`, which
push in a loop, are quadratic, as are `swap` and `update_many`. qsort's port
builds new arrays, and so isn't comparable with the in-place ports (Perf
Gaps T3).

The fix to try: the primops take their array (`takes_arg`), and the runtime
writes in place when the count is exactly 1, growing a `push` by doubling;
on the VM the primops take the `Rc`, the wrapper moves its parameter, and a
local moves at its last use; and an `Array.get_or` returns the element or a
default.

**Fixed 2026-12-10.** An array change takes its array, and changes it in
place when nothing else refers to it.
- **Natively**, `CorePrimOp::takes_arg` gives `update`, `push` and `concat`
  their array, and `update` and `push` their element; `concat`'s right side
  stays borrowed. Aether hands over an array at its last use and dups one
  that is still read. `array.c` writes in place when `flux_rc_is_unique`
  says so, which a sticky, static or thread-shared count never does, and
  copies otherwise. A `push` or `concat` onto a full unique array moves its
  elements into a block of twice the size.
- **On the VM**, the primops take the `Rc` out of their arguments, and the
  wrapper of the three array changes moves its parameters. A local handed
  on for the last time is moved out of its slot: `src/compiler/last_use.rs`
  finds those reads on the AST path, and `cfg_last_use.rs` on the CFG path.
  Scalars are left alone, and so is everything under `-g`, where a moved
  local would vanish from the debugger. Programs execute 0.05% more
  instructions in all, because `OpGetLocalGetLocal` no longer fuses a moved
  argument with its neighbour; their times don't change.
- **`Array.get_or(arr, i, default)`** returns the element or the default,
  with no `Some`. `Array.get` is unchanged.

Per 1,000 more turns the debug heap now counts 0 allocations for `update`,
1 for `push`, 1,001 for `concat` (the one-element literals) and 0 for
`get_or` (`a_unique_array_is_changed_in_place_ki261`,
`get_or_allocates_nothing_ki261`). `tests/parity/collection_array_in_place_ki261.flx`
checks on every way that an array still in use keeps its elements, and
`tests/ast_passes/last_use_tests.rs` the VM's moves. `benchmarks/flux/qsort.flx`
now sorts in place: at 96 it takes 31.3 ms where it took 192 ms, and OCaml
takes 22.8 ms.

In the standard library's 40 interfaces four functions change their modes,
each from all borrowed: `Array.update` to `[Owned, Borrowed, Owned]`,
`Array.push` to `[Owned, Owned]`, and `Array.concat` and the array's
`Semigroup` instance to `[Owned, Borrowed]`.

Two costs remain:
- A pair that is destructured stays alive until its last field is read, and
  holds a second reference to the others. `let (ys, mid) = partition(…)`
  with `mid` read after `ys` is passed on copies `ys` at its next change;
  qsort hands both fields to a helper to avoid it.
- On the VM, a function whose parameter or result is declared or inferred
  as `Array<Int>` has every element checked at each call and return
  (`RuntimeType::matches_value`), so a loop over such an array is still
  quadratic there, though nothing is copied.

### KI-257 — Natively, Perceus reuse misses before a recursive call, so an rbtree insert allocates every node on its path again — FIXED 2026-12-09

**Severity:** Low (allocations per insert grow with the tree's depth) · **Area:** reuse in Aether (`src/aether/reuse.rs`, `reuse_spec.rs`, `drop_spec.rs`) and its lowering (`src/lir/lower.rs`, the reuse path) · **Verified:** 2026-12-05, at aed4f4c7 with `-O` on an Apple M5 Pro; the code is unchanged at 589dadee · **From:** profiling the benchmark suite against Koka and OCaml 5 after Phase 2

```flux
fn ins(tree: Tree, kx: Int, vx: Bool) -> Tree {
    match tree {
        Leaf -> Node(Red, Leaf, kx, vx, Leaf),
        Node(Red, a, ky, vy, b) ->
            if kx < ky {
                Node(Red, ins(a, kx, vx), ky, vy, b)
            ...
```

This is `benchmarks/flux/rbtree.flx`. Aether (`--dump-aether`) dups the
fields the arm keeps, then calls `ins(a, …)`, and reuses `tree` only after
the call:

```
── fn ins ──
  Dups: 6  Drops: 5  Reuses: 6  DropSpecs: 0
    Node(Red, a, ky, vy, b) ->
      dup a in
        dup b in
          dup ky in
            ...
            ins(a, kx, vx)
            reuse tree as Node mask=0x3(Red, <new a>, ky, vy, b)
```

While `ins(a, …)` runs, `a` has a count of 2, so no node below the root is
ever unique there. Each level allocates a new node, and the reuse of `tree`
then drops the old child through the out-of-line `flux_drop`. The debug
heap (`FLUX_HEAP_STATS=1 … --native --debug-heap -O`) counts 13,906
allocations at 1,000 keys, 30,813 at 2,000 and 67,628 at 4,000: 13.9, 15.4
and 16.9 per insert, about 1.5 more for each doubling, as the depth grows.

At 1,000,000 keys native Flux takes 295 ms and 8.80 G instructions, and
OCaml 112 ms and 2.35 G. Koka's own `test/bench/koka/rbtree.kk`, which
uses `int32` keys, takes 63 ms. Natively 41% of Flux's samples are in
`flux_drop`, most of it freeing the old nodes.

Koka takes the reuse token at the match: when the node is unique, it frees
the shell and moves the fields without a dup, so the child stays unique all
the way down. That is Perceus's drop-reuse specialisation; here
`DropSpecs` is 0. rbtree_ck, rbtree_del and rbtree2 have the same shape.

**Fixed 2026-12-09.** The cause was narrower than the reuse placement.
Drop specialisation (`src/aether/drop_spec.rs`) already takes a unique cell
at its match and hands its fields over without copies, as Koka does, but it
skipped every arm with an inner pattern (audit L1): a unique path releases
each field it isn't handed, and an inner pattern leaves that field
unnamed. `ins` matches `Node(Red, a, ky, vy, b)`, so the `Red` alone kept
the plain release. A field only tested against a nullary constructor or
`[]` now needs no name (`is_tested_without_binding`). The cell still owns
it, and the runtime builds some nullary constructors on the heap
(`flux_io_make_adt`, `flux_async_make_adt0`, JSON), so the native unique
path releases it where it starts (`tested_fields` in `src/lir/lower.rs`);
on the VM each pattern field holds its own `Rc`. Both of `ins`'s arms now
split, and the debug heap counts 2,998 allocations for each 1,000 more
keys, at any depth (`an_rbtree_insert_allocates_the_same_per_key_at_any_depth`).
A reuse on a unique path also no longer tests the cell again when nothing
in its function can yield (`cannot_yield`, from
`workers::returning_functions`); where something can, a continuation
resumed twice would share the cell, so the test stays
(`a_reuse_on_a_unique_path_tests_again_only_where_a_yield_can_share_the_cell`).
With `-O` at 1,000,000 keys: rbtree 8.62 G instructions to 4.20 G and
304 ms to 134 ms; rbtree_ck and rbtree2 the same; rbtree_del 8.77 G to
5.03 G and 316 ms to 184 ms. OCaml takes 110 ms. What remains is in
`ins` itself (58% of samples) and `balance1` (34%), whose arms match inner
patterns that bind names, `Node(_, Node(Red, l, kx, vx, r1), ky, vy, r2)`,
and keep L1's plain release; `flux_drop_free` is down to 4%.
`tests/parity/reuse_nullary_inner_pattern_ki257.flx` runs the unique and
shared paths, and an arm that tests `[]`, on every way with `llvm_heap`.

### KI-256 — Natively, an Int call result is dropped as if it could be a heap value, and Ints stay tagged across direct calls, so `fibonacci(42)` takes 2.5 times Rust's time — FIXED 2026-12-08

**Severity:** Low (a constant cost on Int recursion) · **Area:** Int boxing in Aether (`src/aether/explicit_boxing/`, `src/aether/insert.rs`) and direct calls in the native backend (`src/lir/`) · **Verified:** 2026-12-05, at aed4f4c7 with `-O` on an Apple M5 Pro; the code is unchanged at 589dadee · **From:** profiling the benchmark suite against Koka and OCaml 5 after Phase 2

```flux
fn fibonacci(n: Int) -> Int {
    if n == 0 { 0 } else if n == 1 { 1 } else { fibonacci(n - 1) + fibonacci(n - 2) }
}
```

This is `benchmarks/flux/fibonacci_recursive.flx`. At fib(42), 866,988,873
calls, native Flux takes 1057 ms and 15.21 G instructions, Rust 432 ms and
7.55 G, OCaml 687 ms and 16.60 G, Koka 593 ms and 19.73 G. Flux retires no
more instructions than OCaml or Koka, but at half their rate: an IPC of
3.45, against 5.63 and 7.73. Two things in its code cost it:

- **The drop of each call result.** Aether unboxes a call's result with
  `UnboxInt` and then drops it, where a parameter gets `UnboxIntMove` and
  no drop (`--dump-aether`). Each drop is inline, `cmp x, #0xc` then the
  Int tag bit then the count, and its first branch depends on the value:
  tagged fib(0) to fib(4) are below 12, so the predictor can't learn it.
  The drop of the first result also makes the second call an `invoke` with
  a landing pad, so the frame is built on every path. The drop is there
  because an Int could be a BigInt (KI-039; this entry said KI-219 until
  part a was fixed).
- **Tagged arguments and results.** Each call untags and retags. The tagged
  `and`, `add` and `orr` also hide the associative add from LLVM's
  tail-call elimination, which turns Rust's `fib(n-1) + fib(n-2)` into one
  call and a loop.

The same function four ways, from a C harness at fib(42):

| Variant | Time | |
|:---|---:|---:|
| Flux's machine code as built | 931.7 ms | |
| the two drop checks skipped | 733.0 ms | −21% |
| Flux's IR without the drops and the landing pad, through `clang -O2` | 689.3 ms | −26% |
| raw i64 argument and result | 369.6 ms | −60% |
| Rust | 370.9 ms | |

The raw i64 variant gets Rust's one-call loop. tak is level with Rust (371
ms against 341) because its results feed tail calls and are never added.

Two fixes, the first smaller: give an Int call result the parameter's
`UnboxIntMove`, with a BigInt result still released; then a worker that
takes and returns raw i64 for direct calls, with a tagged wrapper for
closure and indirect calls (GHC's worker/wrapper). The second needs a
proposal, which has to settle how a BigInt reaches the worker.

**Part a fixed 2026-12-08.** Boxing already gives an owned call result
`UnboxIntMove` and no drop, but only when the call's `let` has the callee's
result representation. `anf::type_call_results` (`src/core/passes/anf.rs`)
gave it only to a `let` whose right-hand side is the call itself, and ANF
puts a computed argument's `let` there first:
`let r = (let a = n - 1; fibonacci(a))`. It now follows the `let` chain to
the call. With `-O`, against the same programs before: fibonacci_recursive
at 42 retires 0.682× the instructions, 15.19 G to 10.36 G, and takes 0.67 s
from 0.91 s; fib's IR has no `invoke`; nqueens 0.994×; tak, the rec_*
programs, qsort, deriv, countdown and generator within 0.01%. Natively
`UnboxInt`'s `release` is still ignored (`src/lir/mod.rs`, KI-039), which is
right while nothing makes a BigInt box. Part b, raw `i64` workers for direct
calls, was left to proposal 0209.

**Part b fixed 2026-12-08** (proposal 0209 S1, native only).
`src/aether/workers.rs` picks the workers: a named function of the
program, defined once, effect-free, in which no primop can suspend, nor in
any function it calls, with an Int parameter its body reads raw or an Int
result whose every tail is raw. Explicit boxing passes such a function's
Int arguments raw at known calls and lowers its body at its result's
representation (`src/aether/explicit_boxing/`, checked by `check.rs`).
LIR emits the body as `X$w`, internal and `fastcc` over raw `i64`, and
keeps `X`'s symbol as a tagged wrapper that closures and other modules
call; a consuming `$own` clone is its own worker (`src/lir/lower.rs`,
`src/lir/emit_llvm.rs`, and `Rule::Worker` in `src/lir/verify.rs`). The
interfaces don't change: the 40 `lib/Flow` interfaces are byte-identical
to the base's, so no cache key moves. With `-O` on the same machine,
fibonacci_recursive at 42 takes 399 ms from 703 ms and 7.12 G
instructions from 10.36 G (Rust 389 ms and 7.55 G); fib's worker compiles
to one call and a loop, as Rust's does. tak at 33 takes 337 ms from 366
ms (Rust 347 ms). `lib/Flow` has 20 workers, the benchmark programs 88 of
their own, in 33 programs of 51. `tests/parity/arith_int_workers.flx`
covers closures, partial application, a clone, mutual tail calls over
2,000,000 steps and Ints past 63 bits; `an_int_function_calls_its_raw_worker`
(`tests/native_llvm/llvm_codegen.rs`) checks fib's IR, and
`lldb_shows_a_raw_int_worker_as_its_function` its frames. Cross-module
workers (S2) and Bool and Float positions (S3) are not done.

### KI-258 — Natively, an abort builds a closure for every frame it unwinds, which the clause then discards — FIXED 2026-12-08

**Severity:** Low (a constant cost per unwound frame) · **Area:** the yield path natively (`flux_yield_extend` in `runtime/c/effects.c`, the yield blocks in `src/lir/emit_llvm.rs`) and the handle's classification (`src/aether/tail_resumptive.rs`) · **Verified:** 2026-12-05, at aed4f4c7 with `-O` on an Apple M5 Pro; the code is unchanged at 589dadee · **From:** profiling the benchmark suite against Koka and OCaml 5 after Phase 2

```flux
effect Abort {
    done : (Int) -> Int
}

fn product(xs: List<Int>) -> Int with Abort {
    match xs {
        [] -> 0,
        [y | ys] -> if y == 0 { perform Abort.done(0) } else { y * product(ys) },
    }
}

fn run_product(xs: List<Int>) -> Int {
    product(xs) handle Abort { done(resume, r) -> r }
}
```

This is `benchmarks/flux/product_early.flx`: a list of 1000 down to 0, so
each perform unwinds 1,000 frames to a clause that never resumes. When the
perform yields, each frame on the way out runs:

```
bl   _flux_product_early_product   ; the recursive call
mov  x19, x0
bl   _flux_is_yielding             ; out of line, reads TLS (KI-259)
cbz  w0, normal
mov  w0, #0x20                     ; a 32-byte frame closure
bl   _flux_gc_alloc_header         ; take_block, then memset (KI-254, since fixed)
...
str  x19, [x0, #0x18]              ; captures the head
bl   _flux_dup
b    _flux_yield_extend
```

The clause then drops the continuation, which frees the 1,000 closures. At
100,000 aborts this costs 305 instructions a frame over the direct-style
twin, against 211 for Koka and 28 for OCaml 5; 1582 ms, against 1424 ms
and 238 ms. Natively `flux_drop` takes 18% of the samples,
`flux_yield_extend` 12%, `memset` 10%, `take_block` 8%, `_tlv_get_addr` 5%
and `flux_is_yielding` 5%. OCaml's `discontinue` jumps to the trap pointer
(`runtime/arm64.S:866` at 5.5.2); Koka also unwinds frame by frame, except
for an operation declared `final ctl`.

The clause names `resume` but never calls it. When a clause doesn't call
`resume`, the perform could mark its yield as final: a frame that sees a
final yield drops what it holds and returns without capturing, and the
prompt gives back the clause's value. KI-230, the stack each such handle
leaves behind, should be checked again with the fix.

**Fixed 2026-12-08.** A handle none of whose clauses names `resume`
(`never_resumes`, `src/aether/tail_resumptive.rs`) is final: `lower.rs`
sets bit 8 of the kind it writes into the evidence entry. A perform to a
final handle sets `yielding` to 2 and gives back a second sentinel,
`FLUX_YIELD_FINAL` (26), which differs from `FLUX_YIELD_SENTINEL` (10) only
in bit 16. No value can be 26 for the same reasons none can be 10 (KI-259).
A frame tests `(r | 16) == 26` after a call that may yield, so the normal
path pays one `orr`. Its yield block then tests `r == 26`: a final yield
drops the frame's `moved` captures and returns 26, without a closure or a
call to `flux_yield_extend`. Prompts pass a final yield on without wrapping
it, and the target prompt runs the clause with `resume` = none under the
handle's own evidence, since no frame is left to keep the yield's evidence
alive. A final yield that reaches a frame as 10, from `flux_try`, still
works: the frame captures, and `flux_yield_extend` drops the closure and
gives back 26.

A first version had each frame call a runtime function to ask whether the
yield was final; that added about 14% to generator, which captures on
every yield. A second cost came from the runtime: the final test in
`flux_yield_extend` stopped clang from inlining it into the compose
trampoline's and the prompt re-entry's loops. They now call an
always-inline `extend_frames`, and skip the loop under a final yield
(`runtime/c/effects.c`).

A `-g` build keeps capturing: the emitter clears the final bit of the kind
it passes to `EvvInsert`, and its yield blocks have no final branch, so
lldb still shows the frames under a clause that doesn't resume
(`tests/parity_debug/effect_discard.flx`).

With `-O`, against the same programs at 4647a729: product_early costs 11.6
instructions a frame over its direct-style twin, from 225 (23.14 G to
1.78 G instructions; 1.03 s to 0.50 s), against 28 for OCaml 5. The
debug-heap test counts no block allocated per 1,000 frames, from 1,143.
triples 0.942×; nqueens_choice 1.015×, generator 1.014× and
resume_nontail 1.017× in instructions, of which about 0.25 points are the
frame's extra test and the rest the runtime's yield path, with wall time
unchanged; tree_explore 1.005×, rec_fib 0.998×, and the twin,
parsing_dollars, handler_sieve and countdown within 0.01%.

What stays: finality is per handle, like its kind (KI-185). A handle with
one clause that resumes and one that doesn't still captures on every
yield, aborts included. KI-230 no longer reproduces, and did not before
this fix either.

### KI-230 — Natively, each `handle` whose clause doesn't resume leaves stack behind, and about a million of them overflow it — FIXED 2026-12-08

**Severity:** Medium (a crash after many aborts; nothing leaks on the heap) · **Area:** native effects runtime, aborting clauses · **Verified:** 2026-11-25 (efc9d8eb, and `main` at 246f4814) · **From:** sizing the product_early benchmark

```flux
import Flow.Env as Env
import Flow.Array as Array

effect Abort {
    done : (Int) -> Int
}

fn one() -> Int with Abort {
    perform Abort.done(1)
}

fn caught() -> Int {
    one() handle Abort { done(resume, r) -> r }
}

fn run(i: Int, a: Int) -> Int {
    if i == 0 { a } else { run(i - 1, a + caught()) }
}

fn main() with IO {
    let n = match Array.get(Env.args(), 1) { Some(s) -> parse_int(s), None -> 5 }
    print(run(n, 0))
}
```

Built with `--native -O --emit-binary` and run with an argument:

| n | Exit | Peak RSS |
|---:|:---|---:|
| 100,000 | 0, prints `100000` | 10 MB |
| 1,000,000 | 138 (SIGBUS) | 69 MB |
| 4,000,000 | 138 (SIGBUS) | 69 MB |

The VM prints `n`. `run` is a tail call, and `--leak-check` finds no block
live at exit, so the growth looks like the stack: each `handle` whose clause
returns without resuming seems to leave its frames, about 60 bytes, until
the stack runs out. Not confirmed in the code.

effect-handlers-bench's product_early runs one such `handle` per turn. It
crashes the same way at 1,000,000 turns, and runs at its suite size of
100,000.

**Fixed by 2026-12-08.** Retested at d6ba9edb with `--native -O
--emit-binary`: 1,000,000 and 4,000,000 turns print `n` and exit 0, at
2 MB peak RSS. It already ran so at e71a9f29, before KI-258's fix, so an
earlier change on the Perf Gaps branch fixed it; which one was not
bisected. KI-258's fix changed the path such a `handle` takes, and the
program still runs.

### KI-259 — Natively, compiled code calls `flux_is_yielding` after every call that may yield, where a perform compares its result with the sentinel — FIXED 2026-12-08

**Severity:** Low (a call and a thread-local read after every call that may yield) · **Area:** the yield check after a call (`emit_yield_check_after_call`, and its caller for an ordinary call at `src/lir/emit_llvm.rs:3292`), `flux_is_yielding` (`runtime/c/effects.c`) · **Verified:** 2026-12-05, at aed4f4c7 with `-O` on an Apple M5 Pro; the code is unchanged at 589dadee · **From:** profiling the benchmark suite against Koka and OCaml 5 after Phase 2

In a program with yield sites, a call that may yield is followed by a call
to `flux_is_yielding`, which reads the thread's context (on macOS through
`_tlv_get_addr` until KI-255's fix), then a branch. A perform already does without
it: `flux_perform` gives back `FLUX_YIELD_SENTINEL` exactly when it
yields, so `emit_yield_check_after_call` compares the result with the
sentinel (`sentinel_result`, `src/lir/emit_llvm.rs:3198-3269`), as the
comment there says a call to `flux_is_yielding` after every perform cost
more than the perform saved. An ordinary call passes no sentinel result
(`emit_llvm.rs:3292`), so it always takes the call.

In `benchmarks/flux/product_early.flx` every one of the 1,000 recursive
calls of each product is followed by `bl _flux_is_yielding` (KI-258 has the
code); natively `flux_is_yielding` takes 5% of its samples, and
`_tlv_get_addr` another 5%.

Comparing with the sentinel needs every function that may yield to give
back the sentinel exactly when it yields, and no ordinary value that
reaches the check to equal it: the async primops may yield without giving
it back. A fix starts by checking that for every call that reaches the
check.

**Fixed 2026-12-08.** The check was done first, by reading every callee
that reaches an ordinary call's yield check. No value there can be 10: a
function gives back a uniform word, a tagged Int (odd), a pointer of 12 or
more, or one of the constants 0 to 8, and a C primop is a `PrimCall`, which
gets no check. Every callee that yields gives back the sentinel: compiled
yield blocks, `flux_yield_extend`, `flux_call_closure_exact`, the perform
and prompt entries, the re-entry trampolines and the async suspends. Two
runtime functions did not, and only one needed changing:

- `flux_try` (`runtime/c/flux_rt.c`, both versions) gave back an
  `("ok", 10)` tuple when its thunk yielded, and `Flow.Assert.try_catch`
  returns it as it is. It now gives back the sentinel. Such a yield already
  fails on both backends, before and after (KI-264); this keeps it as it
  was.
- `flux_event_poll` gives back `Ready(10)` when a wrap closure yields. It
  stays: `Flow.Event.sync_id` unwraps the `Ready` and returns the 10 itself,
  so the call of `sync` sees the sentinel.

An ordinary call, `Direct`, `DirectClosure`, `DirectExtern` or `Indirect`,
now compares its result with the sentinel (`src/lir/emit_llvm.rs`, the
`Call` arm). Before committing, a build that ran both tests at every check
and aborted when they disagreed passed the parity fixtures on `llvm` and
`llvm_opt`, the 300 saved fuzz cases (`effects`, `effects,async`,
`classes,values,effects`, seeds 1 and 2) on `vm,llvm`, and the examples in
`.verify/t8/` on `vm,llvm,llvm_heap`, with no disagreement. The async
primops (a `YieldTo` other than `flux_perform`) still call
`flux_is_yielding`; they give back the sentinel when they suspend, so they
could compare too, but no benchmark runs them. The native cache needed no
new key: `compiler_build_id()` changes with every compiler build.

With `-O`, against the same programs built before the fix: no
`flux_is_yielding` call is left in the ten programs measured, which had 0
to 10 call sites each. Instructions: product_early 0.939× (1.10 s to
1.03 s), tree_explore 0.992×, generator 0.994×, and resume_nontail,
nqueens_choice, triples, rec_fib, countdown and parsing_dollars within
0.02%; mstate, a 0.03 s run, 1.0015×. In product_early's samples
`ctx_here` falls from 11.2% to 4.1%, and `flux_is_yielding`, 4.5%, is gone.

### KI-255 — Natively on macOS, every runtime entry read thread-local state through `_tlv_get_addr`, several times per perform or install — FIXED 2026-12-07

**Severity:** Low (a constant cost on every runtime call, on macOS) · **Area:** the native runtime's thread-local state (`flux_thread_ctx` in `runtime/c/effects.c`, `flux_heap` in `runtime/c/rc.c`), and the entries that read it: `flux_perform`, `perform_in_place`, `flux_in_place_set_state`, `flux_evv_get`, `flux_evv_set`, `flux_fresh_marker`, `flux_yield_prompt`, `flux_is_yielding`, `flux_gc_alloc_header` · **Verified:** 2026-12-05, at aed4f4c7 with `-O` on an Apple M5 Pro; the code is unchanged at 589dadee · **From:** profiling the benchmark suite against Koka and OCaml 5 after Phase 2

On ELF, `flux_heap` is declared `initial-exec`, so a read is an offset from
the thread pointer. Mach-O has no such model: every read of
`flux_thread_ctx` or `flux_heap` is a call to the thread-local thunk,
`_tlv_get_addr`, and each runtime entry reads them again for itself. A
tail-resumptive perform reads them about three times (in `flux_perform`,
`perform_in_place` and `flux_in_place_set_state`), and a handler install
six or seven times.

Sampled natively on macOS, `_tlv_get_addr` takes 26% of rec_fib, 10.5% of
countdown, 8% of nbody, 6% of parsing_dollars, 5% of product_early and
generator, and 3% to 4% of handler_sieve, resume_nontail and rbtree. Koka
reads no thread-local state on these paths: every generated function takes
the context as an argument, `kk_context_t* _ctx`
(`kklib/include/kklib.h` at Koka v3.2.9).

```sh
cargo xtask bench rec_fib --full --no-vm --no-readme
./target/bench/rec_fib_flux 40 & sample $! 3
```

A fix would first read the context once per runtime entry and pass the
pointer to the helpers it calls. If that leaves a large share, compiled
code could pass the context, as Koka does, starting with the perform and
install paths (proposal 0207's S2 lists one context read per perform).
Linux and Windows aren't measured.

**Fixed 2026-12-07.** The entry's premise was half right: clang already
read each thread-local once per function, so every effects entry made one
`_tlv_get_addr` call. The cost was the number of entries an operation runs
through, about one per perform and eight to ten per handler install with
its allocations and frees, each paying the thunk. On macOS arm64 the thread
that starts the runtime now finds its heap and its effect context without
it, by comparing `TPIDRRO_EL0` with a plain global, as compiled code's
inline shell free already found the heap (0189, P1-3): `owner_heap` reads
`flux_heap_owner` (`runtime/c/rc.c`), and `ctx_here` reads a new
`flux_ctx_owner`, set by `flux_effects_init` from `flux_rt_init`
(`runtime/c/effects.c`). Every other thread, a task worker or the timer,
reads its thread-local as before, and Linux and Windows are unchanged.
`ctx_here` is out of line and declared `const`, so clang computes it once
per function; inlined, each use kept its own test and call, and generator
retired 8% more instructions. `flux_drop_free` finds the heap once and
passes it to every block it frees, and `flux_gc_shutdown` now clears
`flux_heap_owner`, which it used to leave naming the old heap. With `-O`,
against the same programs built before the fix: `_tlv_get_addr` falls from
11.1% of rec_fib's samples, 9.8% of countdown's and 7.3% of nbody's to
none. Instructions: product_early 0.918×, nbody 0.920×, rec_fib 0.934×,
generator 0.963×, parsing_dollars 0.964×, countdown, counter and
resume_nontail 0.975×, handler_sieve 0.984×, rbtree 0.994×. Time: rec_fib
−6.7%, product_early −5.6%, nbody −5%, countdown −2.4%. Code on a worker
thread pays a call and a failed test before the thunk: an example that
performs on two workers retires 1.7% more. The examples and the 44 task,
async, channel, fiber and scope fixtures pass on `llvm` and `llvm_heap`.

### KI-254 — Natively, every runtime allocation zeroed its block, even when the caller wrote every word next — FIXED 2026-12-07

**Severity:** Low (a constant cost on every allocation the runtime makes) · **Area:** the native runtime's allocator (`init_block` and `flux_gc_alloc_header` in `runtime/c/rc.c`), and the runtime allocations that fill their blocks: Float boxes (`runtime/c/flux_rt.c`), evidence nodes and frame closures (`runtime/c/effects.c`), array copies (`runtime/c/array.c`) · **Verified:** 2026-12-05, at aed4f4c7 with `-O` on an Apple M5 Pro; the code is unchanged at 589dadee · **From:** profiling the benchmark suite against Koka and OCaml 5 after Phase 2

Every block the runtime allocates goes through `flux_gc_alloc_header`,
then `take_block`, then `init_block`, which clears the payload with
`memset` (`runtime/c/rc.c:567`). Most callers then write every word: a
Float box its value, an install its evidence node, a yield its frame
closure's entry and captures. Compiled code already avoids this:
`flux_bump_alloc_filled` (`src/llvm/codegen/prelude.rs`) allocates inline
from the bump pointer without zeroing, for blocks the caller fills.

Sampled natively, `memset` and `bzero` take 11% of parsing_dollars and
qsort, 11% of product_early, 10% of rec_fib, 9% of nbody, 6% of generator
and 5% of resume_nontail. With `flux_gc_alloc_header`, `take_block` and
the `memmove` of array copies, the allocation path takes from 19%
(resume_nontail) to 41% (nbody, whose blocks are Float boxes) of those
programs' samples.

```sh
cargo xtask bench rec_fib --full --no-vm --no-readme
./target/bench/rec_fib_flux 40 & sample $! 3
```

A fix would add a filled allocation entry to the runtime, with no `memset`
and an inline bump path, for the callers that write every word. The debug
heap's poisoning would still catch a word a caller forgets.

**Fixed 2026-12-07.** `flux_gc_alloc_filled` (`runtime/c/rc.c`) takes a
block without the `memset`; under the debug heap it fills the block with
`FLUX_POISON`, as `flux_bump_alloc_slow_filled` does, and the two share one
helper. The runtime's callers that write every word use it: Float boxes
(`flux_box_float`), Some, Left and Right, the cons cells of an array's
list, `flux_io_make_adt` when it is given fields (`runtime/c/flux_rt.c`),
evidence entries, state cells, and the in-place re-entry, composed resume
and prompt re-entry closures (`runtime/c/effects.c`). Compiled code's
`flux_make_closure` (`src/llvm/codegen/closure.rs`), which builds every
yield's frame closure, uses it too and stores `_pad`, the one word it left
to the zeroing. Arrays, strings and tuples still zero: an array's capacity
past its length, a string's tail bytes and a tuple's first four bytes are
never written. The inline bump path the entry above suggests isn't done.
With `-O`, against the same programs built before the fix, at their full
sizes: nbody retires 11.2% fewer instructions, rec_fib 10.1%, product_early
12.1%, resume_nontail 7.0%, generator 5.9% and qsort 3.0%; parsing_dollars,
whose Read clause runs in place since its rewrite, is unchanged. `memset`
and `bzero` no longer show in the samples of nbody, rec_fib and
product_early, and the allocation path's share falls from 46% to 31%, 33%
to 18% and 27% to 16%. The examples pass on `vm`, `llvm` and `llvm_heap`.

### KI-253 — Natively, `flux_drop` saved six register pairs before it tested for an immediate, so a drop that did nothing cost about 17 instructions — FIXED 2026-12-06

**Severity:** Low (a constant cost on every runtime drop) · **Area:** the native runtime's reference counts (`flux_drop` in `runtime/c/rc.c`, and its callers in `runtime/c/effects.c`, `array.c` and `flux_rt.c`) · **Verified:** 2026-12-05, at aed4f4c7 with `-O` on an Apple M5 Pro; the code is unchanged at 589dadee · **From:** profiling the benchmark suite against Koka and OCaml 5 after Phase 2

Built with `-O`, `flux_drop` starts like this (`otool -tvV` on any native
program):

```
_flux_drop:
    stp  x28, x27, [sp, #-0x60]!
    stp  x26, x25, [sp, #0x10]
    stp  x24, x23, [sp, #0x20]
    stp  x22, x21, [sp, #0x30]
    stp  x20, x19, [sp, #0x40]
    stp  x29, x30, [sp, #0x50]
    add  x29, sp, #0x50
    cmp  x0, #0xc            ; an immediate: six ldp, then ret
    b.lo out
    mov  x20, x0
    tbnz w20, #0, out        ; a tagged Int: the same
```

A drop of a tagged Int, unit or a static closure pays the six stores, the
tests, the six loads, the call and the return: about 17 instructions that
do nothing. Its free path (`flux_drop_evidence`, `flux_drop_free_recx`,
`flux_block_free`) was inlined into it and needs those registers, and the
compiler saved them on entry. `flux_dup` never had the prologue: it tests
first and returns (this entry said otherwise when it was filed). The
compiler emits its own drops through `flux_drop_inline`, which handles a
count that stays above zero in place, but the runtime's calls go straight
to `flux_drop`.

A tail-resumptive perform drops immediates in the runtime:
`perform_in_place` drops the argument and the state, and
`flux_in_place_set_state` drops the previous state. Sampled at 200,000,000
turns, `benchmarks/flux/countdown.flx` spends 24% in `flux_drop` and 5% in
`flux_dup`. Over ten native programs sampled the same way, `flux_drop`,
`flux_dup` and `flux_dup_range` take from 11% (handler_sieve) to 41%
(rbtree) of the samples; in rbtree, most of it is real frees (KI-257).

```sh
cargo xtask bench countdown --full --no-vm --no-readme
./target/bench/countdown_flux 200000000 & sample $! 3
```

**Fixed 2026-12-06.** The free path is a function of its own,
`flux_drop_free`, marked `noinline` and called when the count reaches zero
(`runtime/c/rc.c`). `flux_drop` now saves nothing: it tests for an
immediate, the Int tag and a sticky count, decrements, and branches to
`flux_drop_free` only to free. `flux_drop_free` isn't marked `cold`: built
for size, it made rbtree, whose drops mostly free, retire 2.9% more
instructions. With `-O`, against the same program built before the fix:
countdown at 20,000,000 turns retires 9.42 G instructions, down from 11.08 G
(235 a perform, down from 277), and runs about 2% faster; `flux_drop` takes
14% of its samples, down from 24%. rbtree is unchanged (0.07% fewer). nbody,
which frees a Float box on almost every drop, retires 0.92% more (22.12 G,
up from 21.92 G), the branch to `flux_drop_free` on each free, with its
time unchanged. The native parity examples pass on `vm`, `llvm` and
`llvm_heap`.

### KI-251 — On Windows, a prompt whose delimiting clause's yield goes on leaks its handle's evidence — FIXED 2026-12-06

**Severity:** Medium (a leak on every such yield; three parity fixtures fail on Windows) · **Area:** native effects runtime, prompts (`flux_yield_prompt` in `runtime/c/effects.c`) · **Verified:** 2026-12-06 (348631a8: Windows CI, and macOS with the runtime built as on Windows) · **From:** the CI run of the `bench/effects` pull request

`effect_multishot_through_nested_prompts_ki238.flx`,
`effect_nontail_resume_then_outer_perform_ki238.flx` and
`effect_outer_clause_works_after_resume_ki238.flx` print the right output
on Windows. On `llvm_heap` each has 7 blocks live at exit, the first an
effect handler (48 bytes) allocated at `main`. They declare no blocks live,
so `parity_fixtures_run_the_same_natively_part_1`, `_part_3` and `_part_6`
fail. On Linux and macOS they pass.

`flux_yield_prompt` holds the handle's evidence in `own`, marked
`FLUX_RELEASED`. On POSIX that is a cleanup that releases `own` when the
function returns. Windows unwinds with SEH, which doesn't run cleanups, so
there `FLUX_RELEASED` is empty, and the prompt releases `own` by hand at its
normal exit. Every early return has to release `own` itself, or set it to 0
when something else takes it. KI-238's return for a yield that goes on
after a delimiting clause (`clause_mode == 0`) does neither. On POSIX the
cleanup releases `own` there; on Windows nothing does.

Reproduced on macOS by building the runtime as on Windows: the five
`#ifdef _WIN32` around `FLUX_RELEASED`, `FLUX_PERFORM_RELEASED` and their hand
releases in `effects.c` changed to `#if 1`. The 14 fixtures that run
`llvm_heap` then fail in exactly those three, with 7 blocks each.

**Fixed 2026-12-06 (24e43d60).** At the `clause_mode == 0` return,
`flux_yield_prompt` releases `own` and sets it to 0, on every platform; on
POSIX the cleanup then has nothing left to release. The three fixtures have
no blocks live at exit with the runtime built as on Windows, and the 14
`llvm_heap` fixtures, the native parity corpus and the debug-heap tests
pass on macOS.

### KI-245 — In lldb, `flux handlers` inside a clause that runs at its prompt doesn't list the clause's own handler — FIXED 2026-12-05

**Severity:** Low (a debugger listing is incomplete) · **Area:** native debugger (`tools/lldb/flux_lldb.py`, `handlers`) · **Verified:** 2026-12-03 (ff51eb23, and `bench/effects` at 98afdb5a) · **From:** checking proposal 0205's S1 on macOS

`tests/debug/native/handlers.flx`, stopped in Flip's clause,
`flip(resume) -> resume(true) + resume(false)`, at line 25. The VM's
debugger lists `#0 Flip` and `#1 Counter state = 5`. lldb's `flux handlers`
lists Counter and `main`'s default handlers, but not Flip, so
`a_handler_arm_shows_the_frames_it_suspended_and_the_handlers` fails.

Since KI-233's fix, a clause that runs at its prompt runs under its
handle's parent evidence, so that a perform in it doesn't reach its own
handler. `handlers` reads the current evidence vector, and Flip's entry
isn't in it. Since S1 an `InPlace` clause runs under the same evidence, and
lldb shows it the same way. The VM's debugger lists its handler frames
instead, which still hold the clause's handler.

A fix would find the arm's own entry elsewhere: in the prompt's frame
(`flux_yield_prompt`'s `entry`), or, for an in-place arm, in the
perform's evidence.

**Fixed 2026-12-05 (d9fa951f).** `handlers` in `tools/lldb/flux_lldb.py`
reads the evidence again when the arm on top isn't in the current one. It
reads it in the runtime frame that runs the arm: `own` or `own_evv` in
`flux_yield_prompt`, and `saved_evv` in `perform_in_place`. Then it lists
from the arm's handler outward, as before. On Ubuntu, with the runtime GCC builds
at `-O2`, that read found nothing under lldb-18 and the test still failed.
Since d339b634, when the read finds nothing, `handlers` scans the registers
and stack of the frames down to that runtime frame for the evidence entry
whose parent is the current evidence: the arm runs under the evidence its
handle was installed over, so that entry is the arm's own. A runtime
function's name is matched without the suffix GCC gives a clone. lldb now lists `#0 Flip` and
`#1 Counter state = 5`, and
`a_handler_arm_shows_the_frames_it_suspended_and_the_handlers` passes. The
listing still ends with an `<effect>` line for each of `main`'s default
handlers whose clause is a table of several operations, as it did before.

### KI-249 — On the VM, a perform after an inner handle of the same operation ends still reaches that handle's clause, when both clauses only resume — FIXED 2026-12-05

**Severity:** High (silent wrong output on the VM) · **Area:** VM, the AST compiler's evidence locals (`compile_handle` in `src/compiler/expression.rs`, `resolve_evidence_binding` in `src/compiler/mod.rs`) · **Verified:** 2026-12-05 (3fcaa013) · **From:** a program written for KI-247

```flux
effect Pick {
    pick : () -> Int
}

fn main() with IO {
    let total = do {
        let inner = perform Pick.pick() handle Pick { pick(resume) -> resume(100) }
        inner + perform Pick.pick()
    } handle Pick { pick(resume) -> resume(1) }
    print(total)
}
```

The second `perform` is outside the inner handle, so it reaches the outer
one: the program should print `101`, and natively it does. The VM prints
`200`. The same happens to any built-in effect a user handles in `main`:
after `greet() handle Console { print(resume, msg) -> resume(()), … }`, a
`print("done")` later in `main` prints nothing on the VM, where natively it
prints `"done"`.

Both handles are direct on the VM: no state, every clause resumes as its
last act, and none performs. `compile_handle` stores a direct handle's
clauses in locals named `__ev_<Effect>_<Op>`, and a perform in the same
function finds the innermost handle of its effect and resolves that
handle's local by name (`resolve_evidence_binding`). The two handles
define the same name, and the inner one's stays in the function's symbol
table after its handle ends, so the outer handle's perform reads the inner
handle's clause. `main` meets it whenever the user handles a built-in
effect, because the default handlers wrap `main`'s body in direct handles
of those same names (`wrap_block_with_default_handlers`,
`src/ast/route_effectful_primops.rs`).

**Fixed 2026-12-05 (4bb03868).** `compile_handle` names a direct handle's
locals `__ev_<Effect>_<Op>#<n>`, with `n` from a counter on the compiler
(`next_evidence_id` in `src/compiler/mod.rs`), so no other handle defines
them. The handle's scope already recorded its own symbols, which
`resolve_evidence_binding` and a nested closure's capture use as they did.
`effect_nested_direct_handles_of_one_operation_ki249.flx` prints `101` and
then `"done"` on every way.

### KI-248 — On the VM, a captured clause that performs to a handler at its prompt and then resumes in tail position loses that handler's work after `resume` — FIXED 2026-12-05

**Severity:** High (silent wrong output on the VM) · **Area:** VM, the tail resume of a captured clause (`execute_resume` in `src/vm/function_call.rs`) · **Verified:** 2026-12-04 (5e50ace0) · **From:** writing KI-247's examples

```flux
effect Ask {
    ask : () -> Int
}

effect Count {
    tick : () -> Int
}

fn loop(n: Int, acc: Int) -> Int with Count {
    if n == 0 { acc } else { loop(n - 1, acc + perform Count.tick()) }
}

fn counted(n: Int) -> Int with Ask {
    loop(n, 0) handle Count(0) {
        tick(resume, c) -> resume(c, c + perform Ask.ask())
    }
}

fn main() with IO {
    print(counted(5) handle Ask { ask(resume) -> resume(10) + 1 })
}
```

`Count`'s clause resumes once, as its last act, so natively it runs in
place (`InPlace`), and it performs `Ask`, whose clause works after `resume`
and so runs at its prompt. Each `tick` gives back the old count and adds 10 to
it, and each of the five `ask` clauses adds 1 once its `resume` returns:
the program should print `105` (0 + 10 + 20 + 30 + 40, and 5). Natively
it does, with and without `-O`. The VM prints `101`, with and without
`-O`: one `+ 1` is applied, not five. With `counted(2)` the VM prints `11`
for `12`, with `counted(3)` `31` for `33`.

With an outer handler that resumes twice
(`flip(resume) -> resume(true) + resume(false)`, and a clause
`resume(c, if perform Flip.flip() { c + 1 } else { c + 100 })`), the VM
stops with `error[E1009]: resumed continuation holds a position below its
boundary` at the second `resume`; natively the program gives the sum the
eight paths should (`.verify/ki247/03` on `draft/ki247`).

The state doesn't matter. On the VM, `Count`'s handle with a state is
captured, not run in place: the AST compiler compiles it (`compile_handle`
in `src/compiler/expression.rs`), and its test (`is_handler_tail_resumptive`)
accepts only a `resume` of one argument. Without a state the handle runs in
place and captures nothing, which is why that version was right. A captured
clause without a state shows the bug too:
`tick(resume) -> if never { 0 } else { resume(perform Ask.ask()) }` printed
`51` for `55` (`effect_captured_tail_resume_after_outer_resume_ki248.flx`).

**Fixed 2026-12-05 (6aeb29c1).** `Count`'s clause runs with its
continuation, which holds absolute positions: the frame and stack slot of
its handler's entry, and each frame's base and return slot. The clause
performs `Ask`, which captures through it, and `Ask`'s clause resumes before
its `+ 1`, so `resume_on_top` runs the frames on top of `Ask`'s clause and
moves every position, `Count`'s handler frame's among them. The
continuation, a value in the clause's locals, kept the old ones. The
clause's tail `resume` found `Count`'s handler installed and transferred to
the continuation's positions, which now lay over `Ask`'s clause: its frame
was overwritten and its `+ 1` lost. With an outer handler that resumes
twice, a position fell below the handler's boundary (E1009). The transfer in
`execute_resume` now compares where the continuation's handler was installed
when it was captured with where the innermost frame with that marker is
installed now, and when they differ moves the frames, the stack positions
and the inner handlers by the difference, with the arithmetic
`resume_on_top` uses (`moved`, now shared). The two fixtures from
KI-247's examples and the one without a state run on every way.

### KI-246 — Installing a handler copies the whole evidence vector, so recursion that installs one per call is quadratic in its depth — FIXED 2026-12-04

**Severity:** Medium (a limitation: sandmark's `rec_eff_` sizes are out of reach) · **Area:** evidence vectors, both backends (`flux_evv_insert` in `runtime/c/effects.c`, `EvidenceVector::insert` in `src/runtime/evidence.rs`) · **Verified:** 2026-12-04 (a4b0dd6f) · **From:** adding OCaml sandmark's `rec_eff_` programs to the effects suite

```flux
effect E {
    e : () -> Int
}

fn even(n: Int) -> Bool {
    if n == 0 { true } else { odd(n - 1) handle E { e(resume) -> false } }
}

fn odd(n: Int) -> Bool {
    if n == 0 { false } else { even(n - 1) }
}

fn main() with IO {
    print(even(20000))
}
```

Nothing performs `E`; the handler is only installed, once per call to
`odd`, each inside the last. Natively, built with `-O`, `even(10000)` takes
about 0.4 s, `even(20000)` about 1.5 s, and `even(100000)` more than 20 s.
`benchmarks/flux/rec_ack.flx` shows the same: `ack(3, 7)` takes about 1.2 s
natively, `ack(3, 8)` about 13 s and `ack(3, 9)` about 120 s, where the
direct-style twin takes milliseconds.

`flux_evv_insert` allocates a vector one entry longer than the one it
extends, copies every entry into it and dups each entry's owned fields, and
freeing the vector when the handle returns drops them again. So the `k`th
nested install costs time in `k`, and `n` nested installs cost time in
`n²`. A sample of `rec_evenodd` natively spends about 73% of its time in
`flux_drop` and 13% in `flux_evv_insert`. `EvidenceVector::insert` copies
the entries the same way on the VM, each copy a `Vec` of `Rc`s, and there
the copies cost memory more than time.

Memory grows the same way, since each vector stays live until the handle
it was installed for returns. With `cargo xtask bench rec_evenodd` at
10,000, the native program peaks at 623 MiB and takes 350 ms, against
2.1 MiB and 1.3 ms for its direct-style twin. The VM peaks at 341 MiB and
takes 180 ms, against 19 MiB and 90 ms. At the suite's full size, 20,000,
the native program peaks at 2.3 GiB.

Shallow recursion pays for its copies too. At the full sizes `rec_fib`
(`fib(31)`, at most 31 handlers deep) takes 808 ms natively against 5.2 ms
for its twin, and `rec_tak` 1.46 s against 6.9 ms.

OCaml 5's port, which installs a real handler at each call, as sandmark's
`rec_eff_evenodd` does, takes 2.4 ms and 6.2 MiB at 10,000 in the same run,
and its `rec_fib` and `rec_tak` ports take 35 ms and 64 ms at the full sizes.

The suite runs `rec_evenodd` and `rec_ack` at sizes far below sandmark's
(`xtask/src/bench/table.rs`).

**Fixed 2026-12-04** on `draft/ki246`, as [proposal
0206](proposals/implemented/0206_constant_time_handler_install.md#as-built). Evidence is
a list: a non-empty evidence value points at its newest entry, and the
entry's `parent`, the evidence it was installed over, is the rest. An
install allocates one entry of six words and dups its parent, and copies
nothing. Lookups walk the parents, newest first, the same entries in the
same order as the scans did. Freeing a chain goes in a loop, in `rc.c` and
in the VM's `Drop`, so a deep one freed at once takes no stack per entry.
On the VM `EvidenceVector` holds an `Rc` of its newest entry, and the `Arc`
mirror for fiber migration rebuilds the list from its oldest entry, where
it promoted each entry's parent vector again.

At the suite's full sizes, against `bench/effects` (3d58a1b0) on the same
machine, natively: `rec_evenodd` (20,000) takes 2.0 ms and 3.7 MiB, where
it took 1.58 s and 2.3 GiB, against 2.5 ms for OCaml 5; `rec_ack`
(`ack(3, 7)`) 12.4 ms, where it took 1.25 s; `rec_fib` 114 ms (832 ms),
`rec_tak` 225 ms (1.48 s), `rec_motzkin` 155 ms (997 ms) and `rec_sudan`
206 ms (1.17 s). handler_sieve at 20,000 takes 394 ms and 3.0 MiB, where it
took 943 ms and 136 MiB, and at 60,000 3.15 s and 4.7 MiB. `even(1000000)`
runs in 0.04 s and 86 MiB, `ack(3, 9)` in 0.17 s and `ack(3, 10)` in
0.68 s. The other effects programs run 0.955 to 0.996 times the base's
native instructions, and the direct-style twins 0.995 to 1.001 times. On
the VM, `rec_evenodd` at 20,000 peaks at 23 MiB.

Files: `runtime/c/effects.c`, `runtime/c/rc.c`, `src/runtime/evidence.rs`,
`src/runtime/value.rs`, `src/vm/dispatch.rs` and `tools/lldb/flux_lldb.py`.
`FLUX_HEAP_STATS` also prints the bytes allocated. Tests:
`an_install_shares_the_handlers_outside_it_ki246` and
`a_long_list_frees_in_a_loop_ki246` (`src/runtime/evidence.rs`),
`nested_installs_allocate_in_proportion_to_their_depth_ki246`
(`tests/debug/native_debug_heap_tests/effects.rs`) and
`effect_deep_handler_chain_ki246.flx`.

What stays: an install is still an allocation and a prompt, so `rec_fib`
takes 22 times its twin's time natively, and 3.3 times OCaml 5's 35 ms. A
perform still walks every handler between it and its own. The suite still
runs `rec_evenodd` and `rec_ack` at the sizes chosen for the copies
(`xtask/src/bench/table.rs`).

### KI-238 — Natively, a perform to an outer handler from inside a resumed continuation is handled at the innermost prompt, so the outer clause's work after `resume` lands in the wrong place — FIXED 2026-12-03

**Severity:** High (wrong values or a crash) · **Area:** native effects runtime, prompts (`runtime/c/effects.c`, `flux_yield_prompt`) · **Verified:** 2026-11-26 (daeb664f) · **From:** fixing KI-227

The program of [KI-237](#ki-237) should print `120`. Native code prints
`60`. With `resume(10) + 1` in the `Ask` clause both give `32`, by
coincidence.

`flux_yield_prompt` services a yield for another handler inline when that
handler's marker is in the yield-site evidence ("slice 5-tr-nested"). The
outer handler's clause then runs in the innermost prompt's loop, with a
`resume` composed only from the frames up to that prompt, and its result
becomes that prompt's result. That is right when the clause resumes as its
last act. For any other clause, the work after `resume` (`* 2` here) is
applied at the inner prompt, once per branch, instead of around the whole
rest of the computation, and the outer handle never sees the clause's
result.

When the inner prompt belongs to an escaping resume's trampoline (KI-225),
the misplaced result has the wrong type. `.verify/ki227/10`: a thunk keeps
`resume`, and the resumed code performs `Ask`, whose clause is
`resume(10) + 1`. The clause adds 1 to the `Step` the thunk should return,
and the `match` on it traps (signal 5). The VM prints `<uninit>` there,
which is KI-237.

The code says the inline path is there because the outer prompt's C frame
may already have unwound. Koka's prompts instead add themselves to the
continuation and pass a foreign yield outwards (`prompt`,
`lib/std/core/hnd.kk`).

Neither triples nor tree_explore performs to an outer handler whose clause
does work after `resume`, so native code gives their expected results.

The same path takes a perform from a clause to the handler outside it,
which KI-233's fix allows (2026-11-26, 8eba737b). When the outer clause
doesn't resume, its result becomes the inner handle's, and the code after
that handle still runs: `effect_clause_forwards_to_an_aborting_outer_ki233.flx`
should print `7` and prints `1007` natively, so it skips `llvm` and
`llvm_opt`. A forwarding chain whose clauses all resume as their last act,
handler_sieve's, gives the right answers.

The fix is planned in [proposal 0205](proposals/0205_native_prompts_and_in_place_clauses.md), part B: a prompt wraps a foreign yield and re-enters itself on resume, as Koka's do. A first attempt, which added the prompt after the frames below it instead of around them, broke five fixtures (`.verify/ki238/outward_prompt_wip.patch`). Its tests were on a first `fix/ki238` (`fea7aefa`), which was never pushed and is lost, with `.verify/`.

**Fixed 2026-12-03** on `fix/ki243-ki244`, as proposal 0205's S2 ([S2 as
built](proposals/0205_native_prompts_and_in_place_clauses.md#s2-as-built)).
The inline service is gone. A prompt passes a yield for an outer handler
on, with the frames below it wrapped in a re-entry closure, Koka's
`yield-cont`. Resuming it enters the handle again in the resumer's
evidence, writes the handler's state at the yield back into its cell, and
runs the frames, which then meet the prompt on their way out. So the outer
clause runs at its own prompt with the whole continuation. A delimiting
`resume` installs only its own handler's level. In LIR the prompt is a call
that may yield, `CallKind::Prompt`, with a continuation and a yield check.
On the VM, a resumed continuation's handles run in the context of the
resume, which an in-place clause reached through an escaped resume needs.

Natively the program of KI-237 prints `120`, the escaped resume's `Ask`
gives `15`, and `effect_clause_forwards_to_an_aborting_outer_ki233.flx`
prints `7` on every way. Files: `runtime/c/effects.c`, `src/lir/mod.rs`,
`src/lir/lower.rs`, `src/lir/cont_split.rs`, `src/lir/emit_llvm.rs`,
`src/aether/held.rs` and `src/vm/function_call.rs`. Tests:
`effect_outer_clause_works_after_resume_ki238.flx`,
`effect_nontail_resume_then_outer_perform_ki238.flx`,
`effect_multishot_through_nested_prompts_ki238.flx` and
`effect_in_place_clause_after_an_escaped_resume_ki238.flx`.

What stays is listed in [S2 as
built](proposals/0205_native_prompts_and_in_place_clauses.md#s2-as-built):
a nested `handle` whose result is used before the outer body ends, a VM
continuation holding an in-place boundary frame, and a `LastAct` clause
that performs twice before it resumes.

### KI-244 — Natively, each perform that a clause forwards to an outer handler leaves C stack behind, so a few hundred thousand overflow it — FIXED 2026-11-26

**Severity:** High (a crash, SIGBUS) · **Area:** native effects runtime, prompts (`runtime/c/effects.c`, `flux_yield_prompt`) · **Verified:** 2026-11-26 (4dd918e5; on `main` at 246f4814 a clause can't perform, KI-226 and KI-233) · **From:** writing the handler_sieve benchmark

```flux
effect Ask {
    ask : () -> Int
}

fn go(i: Int, acc: Int) -> Int with Ask {
    if i == 0 { acc } else { go(i - 1, acc + perform Ask.ask()) }
}

fn inner(t: Int) -> Int with Ask {
    go(t, 0) handle Ask { ask(resume) -> resume(perform Ask.ask()) }
}

fn main() with IO {
    print(inner(200000) handle Ask { ask(resume) -> resume(1) })
}
```

Each of the 200,000 performs is forwarded by the inner clause to the outer
handler. Both backends should print `200000`. The VM does, in 0.23 s.
Natively (`-O`) the binary dies with signal 10 (SIGBUS) on the stack guard,
at about 156,000 performs.

`.verify/ki244/01` forwards `t` performs through a chain of `d` such
handlers. The largest `t` that runs natively falls as `d` grows, so the
stack used grows with the number of forwarding steps, `d × t`:

| d | largest t that runs | d × t |
|---:|---:|---:|
| 1 | about 156,000 | 156,000 |
| 3 | about 78,000 | 234,000 |
| 10 | about 29,000 | 293,000 |
| 30 | about 10,000 | 308,000 |
| 100 | about 3,200 | 317,000 |

The VM runs `d = 30, t = 100,000` in 1.2 s. Raising the stack limit with
`ulimit -s` doesn't move the crash. Without forwarding, a loop of 100,000
performs runs natively. That holds for a clause that isn't tail-resumptive
(`02`), and for one that is (`03`).

handler_sieve is this shape: each prime's handler forwards to the previous
one. Natively it crashes between 2,000 and 2,500 with `-O` (303 and 367
primes), and between 1,000 and 1,500 without. The VM gives the suite's
answers up to 10,000 (`04`).

Not yet known: which frames stay. The likely path is the inline service of
[KI-238](#ki-238). The inner prompt runs the outer clause in its own loop.
That clause's `resume` runs the inner clause's continuation, whose
delimiting `resume` runs the rest of the computation on top of those
frames, so each forwarded perform adds a layer that is never unwound.
Koka's prompts instead add themselves to the continuation and pass a
foreign yield outwards, which would fix both.

**Fixed 2026-11-26**, with [KI-243](#ki-243): a clause that forwards with
`resume(perform Ask.ask())` resumes once, as its last act, so it runs in
place, and a forwarded perform is a chain of calls that return. The program
above prints `200000` natively, where on Windows it overflowed the stack
(status 0xC00000FD), and so do 20,000 performs forwarded through a chain of
10 handlers. A clause that only resumes as its last act, with a path that
performs and doesn't resume, can't run in place; it keeps a `resume` that
doesn't delimit, so 500,000 reads from such a handler, parsing_dollars'
shape, don't nest a prompt each. Test: `effect_forwarded_performs_ki244.flx`.
handler_sieve itself was not rerun. Since 2026-12-03 it is in the effects
suite (`benchmarks/flux/handler_sieve.flx`): natively it runs the suite's
60,000 in about 12.5 s and gives 171848738, the VM's answer.

What stays: a forwarding loop of clauses that don't run in place, such as
one that works after its `resume`, still leaves C stack behind, since the
inner prompt still serves the outer clause inline ([KI-238](#ki-238)). Part B
of proposal 0205 removes that.

**Rechecked 2026-12-03** (`787a0a77`): that was wrong for the shape it
names. With `resume(perform Ask.ask()) + 1` as the inner clause, the loop
above runs natively at 150,000 turns and dies with SIGBUS by 175,000, on
`fix/ki243-ki244` and on `fix/ki238` alike, and so does the same loop with
no forwarding (`ask(resume) -> resume(1) + 1`). The VM reports `E1009`
between 300,000 and 350,000 for both. The stack holds the `+ 1` still to do
after each `resume`, which any implementation must keep; that is
[KI-030](known_issues.md#ki-030)'s non-tail depth, not frames left by forwarding.

### KI-243 — A tail-resumptive clause runs under the handlers installed between its handle and the perform — FIXED 2026-11-26

**Severity:** Medium (wrong values, silently, in an uncommon shape; both backends agree) · **Area:** tail-resumptive handlers: the Core evidence pass, `aether::tail_resumptive`, `flux_yield_prompt` (`runtime/c/effects.c`), `OpPerform` (`src/vm/dispatch.rs`) · **Verified:** 2026-11-26 (8eba737b; on `main` at 246f4814 a clause can't perform at all, KI-226) · **From:** fixing KI-233

```flux
effect Ask {
    ask : () -> Int
}

effect Log {
    get : () -> Int
}

fn asks() -> Int with Ask {
    perform Ask.ask()
}

fn body() -> Int with Ask {
    asks() handle Log { get(resume) -> resume(2) }
}

fn mid() -> Int with Log {
    body() handle Ask { ask(resume) -> resume(perform Log.get()) }
}

fn main() with IO {
    print(mid() handle Log { get(resume) -> resume(1) })
}
```

A clause runs in its handle's context, so the `Ask` clause's `perform
Log.get()` should reach the `Log(1)` handler outside `mid`'s handle, and the
program should print `1`. Both backends print `2`: the `Log(2)` handler
between the handle and the perform answers it (`.verify/ki233/05`).

The clause resumes as its last act, so its handler is tail-resumptive, and
each path that runs such a clause runs it where the perform was:
- the Core evidence pass calls it in place;
- natively its `resume` comes from `flux_compose_conts`, which installs no
  evidence, so the prompt keeps the yield site's;
- the VM takes the same flag and does the same.

With `resume(perform Log.get()) * 10`, which isn't tail-resumptive, both
print `10`, the right answer, since [KI-233](#ki-233)'s fix.

A second effect: the VM compiles a function through the AST compiler when
the CFG path can't take it, and the AST sees a clause before Core
simplifies it. A clause like `resume(perform Log.get()) * 1`, which Core
simplifies to a tail-resumptive one, is tail-resumptive natively and not in
an AST-compiled function on the VM, so the two backends can print `2` and
`1` for it.

**Fixed 2026-11-26**, with [KI-244](#ki-244), by stage S1 of
[proposal 0205](proposals/0205_native_prompts_and_in_place_clauses.md). A
handle's kind (`handle_kind` in `src/aether/tail_resumptive.rs`) says where
its clauses run. A clause that resumes exactly once, as its last act, runs in
place, under its handle's evidence: natively `flux_perform`
(`runtime/c/effects.c`) calls it at the perform, and the VM's `OpPerform`
calls it on top of the perform. A perform in it reaches the handlers outside
the handle. One that reads no evidence keeps the perform's, natively and in
the AST compiler's direct handles. Any other clause runs at the prompt under
its handle's evidence, except one that only resumes as its last act and
performs nothing, which keeps the flat path it had. Natively one that only
resumes as its last act and performs keeps the flat path too, under its
handle's evidence: its `resume` doesn't delimit, and puts the perform's
evidence back for the frames it runs. The Core evidence pass
calls a clause directly only if it reads no evidence. The second effect is
gone too: both VM compile paths run a clause in its handle's context,
whichever of them decides it is tail-resumptive.

An in-place clause runs under its entry's parent evidence. After a resume
that copied the states of the handlers inside its continuation
([KI-236](#ki-236)), that parent still holds the cells from before the copy,
as the evidence a clause at the prompt runs under does.

Tests: `effect_clause_runs_in_its_handles_context_ki243.flx` (1, 1, 12, 15);
`a_clause_that_resumes_once_as_its_last_act_runs_in_place_ki243` and
`a_perform_whose_clause_performs_is_left_to_the_runtime_ki243` in
`tests/aether/core_regressions.rs`; the rule tests in `src/lir/lower.rs` and
`src/compiler/tail_resumptive.rs`.

### KI-233 — A handler clause runs under its own handler, so a clause that performs its own effect reaches itself — FIXED 2026-11-26

**Severity:** Medium (rejected at compile time with E400 until fixed; handler_sieve can't be written) · **Area:** VM and native effects runtimes (`src/vm/dispatch.rs`, `runtime/c/effects.c`) · **Verified:** 2026-11-26 (d4b8adcd with the KI-226 fix applied, before the compile-time rejection) · **From:** fixing KI-226

```flux
effect Ask {
    ask : () -> Int
}

fn asks() -> Int with Ask {
    perform Ask.ask()
}

fn inner() -> Int with Ask {
    asks() handle Ask { ask(resume) -> resume(perform Ask.ask() + 1) }
}

fn main() with IO {
    print(inner() handle Ask { ask(resume) -> resume(100) })
}
```

A deep handler's clause runs outside that handler, so the inner clause's
`perform Ask.ask()` should reach the outer `Ask` handler, and the program
should print `101`. effect-handlers-bench's handler_sieve forwards each
test to the previous prime's handler this way.

With the compile check of KI-226 lifted, the VM stops with `E1009 stack
overflow` and the native binary never ends: the perform finds the clause's
own handler again. The VM takes the most recent evidence entry
(`dispatch.rs`, `OpPerform`), and `flux_yield_prompt` keeps the yield
site's evidence vector, which holds the handler itself, while the clause
runs. A clause performing another effect works on both backends.

Until the runtimes run a clause outside its own handler, the compiler
rejects a perform of a clause's own effect, or a call that performs it,
unless a `handle` inside the clause provides it: E400, "Clause Performs Its
Own Effect" (`reaches_own_clause_handler`, `src/compiler/mod.rs`). Fixture:
`effect_clause_performs_own_effect_ki233.flx`, which expects that error;
once fixed it should run and print 101.

**Fixed 2026-11-26** (8eba737b). A deep handler's clause runs in its
handle's context. Clauses ran in four places, and each needed it:

- The Core evidence pass, `handle_frame`, both backends' tail-resumptive
  flag (`aether::tail_resumptive::handle_is_tail_resumptive`) and the AST
  compiler's direct handlers call a tail-resumptive clause where the
  perform was, under the evidence there. A clause that performs its
  handler's own effect now makes the handler not tail-resumptive
  (`performs_effect`).
- On the VM, `OpPerform` runs any other clause under the handler's
  `saved_evv`. The flag reaches the VM in a new `tail_resumptive` field on
  `IrInstr::HandleScope`, `HandlerDescriptor` and `HandlerFrame`, as the
  native evidence entry has had.
- Natively, `flux_yield_prompt` runs such a clause under the prompt's saved
  evidence, or a foreign entry's parent when it services the yield inline.

The clause's `resume` installs the evidence it captured, as before.

A perform of the clause's own effect written in the clause is no longer
rejected. A call that performs it still is, with the same E400: Core
carries no effect rows, so the tail-resumptive analysis can't see the
effect through the call.

The fix also changed which handler a non-tail-resumptive clause's other
performs reach: the handlers outside its handle, not one installed between
the handle and the perform. Before, the VM stopped there with "missing
handler frame for evidence marker", and native code took the inner one. A
tail-resumptive clause still runs under the handlers between,
[KI-243](#ki-243).

Fixtures: `effect_clause_performs_own_effect_ki233.flx` (101),
`effect_clause_forwards_through_a_chain_ki233.flx` (111),
`effect_clause_runs_outside_inner_handlers_ki233.flx` (10), and
`effect_clause_forwards_to_an_aborting_outer_ki233.flx` (7, VM only:
[KI-238](#ki-238)). Unit tests:
`a_clause_that_performs_its_own_effect_is_not_tail_resumptive_ki233`
(`src/core/passes/handle_frame.rs`) and
`a_clause_that_performs_its_handles_effect_is_not_tail_resumptive_ki233`
(`src/lir/lower.rs`).

### KI-241 — Natively, a tail-recursive loop that performs once per turn is quadratic when another handler is installed outside the one it performs to — FIXED 2026-11-26

**Severity:** Medium (correct output; natively far slower than the VM from a few thousand turns) · **Area:** native effects runtime, yield continuations (`runtime/c/effects.c`) · **Verified:** 2026-11-26 (f485c6da, and `main` at 246f4814) · **From:** writing the parsing_dollars benchmark

```flux
effect Read {
    read : () -> Int
}

effect Stop {
    stop : () -> Int
}

fn go(i: Int) -> Int with Read {
    let c = perform Read.read()
    if i == 0 { c } else { go(i - 1) }
}

fn inner(n: Int) -> Int with Stop {
    go(n) handle Read { read(resume) -> resume(1) }
}

fn main() with IO {
    print(inner(40000) handle Stop { stop(resume) -> 0 })
}
```

Both backends print `1`. Built with `--native -O --emit-binary`, with `n`
read from the command line (`.verify/ki241/`):

| Program | n = 10,000 | 20,000 | 40,000 | Peak RSS at 40,000 | VM at 40,000 |
|---|---:|---:|---:|---:|---:|
| `01`: the loop above | 0.56 s | 1.62 s | 7.12 s | 5.9 MiB | 0.12 s |
| `02`: no `Stop` handler outside | 0.20 s | 0.00 s | 0.00 s | 2.1 MiB | 0.13 s |
| `03`: the loop performs `Stop` at the end | 0.58 s | 1.65 s | 7.70 s | 5.9 MiB | 0.13 s |

The call to `go` is a tail call, the case KI-232's partial fix made linear,
and without an outer handler it is. With one, each doubling of `n` takes
about four times as long and memory grows with `n`, even when the outer
handler is never performed to. On `main`, without KI-232's partial fix,
`02` is quadratic too, and `01` takes 14.2 s at 40,000.

parsing_dollars is this shape: the parser loops on `read`, inside the
`stop` and `emit` handlers. It reads about n²/2 chars, so the suite's
20,000 lines take 2×10⁸ performs. At 400 lines (80,600 reads) it takes
31 s natively.

Not yet known: what each turn leaves behind. Memory grows, so something
is kept per perform, perhaps a continuation or an evidence vector that the
outer handler's prompt keeps alive. Related to [KI-232](known_issues.md#ki-232).

**Fixed 2026-11-26** (3bd20cd3). The cause was the handler clause, not
the loop. A clause written in a function whose effects may suspend, like
`inner` above, has its calls marked as ones that can yield. So its
`resume(1)` got a continuation, `bb1(%r): ret %r`, which only returned the
result. On each perform the clause extended it, the prompt composed it with
the loop's own, and the trampoline extended every earlier one again: the
chain grew by one per turn, folded 8 at a time, and each perform walked
it. A clause in `main` (02) gets no yield check there, so it stayed linear.

`cont_split` now gives no continuation to a call into Flux code whose
continuation only returns its result, using the return-tail test
`promote_tail_calls` already used (now `lir::return_tail_blocks`). On a
yield, such a frame returns the callee's sentinel, which is what the
continuation would have returned. A perform keeps its own continuation
even when it only returns, as a clause's `resume` is built from the chain,
and so does a call to a C function that suspends. A fiber that suspends in
Flux code reached only through skipped calls, as `Flow.Fs.read_file`
through a function value, now has no continuation; resuming it gives back
the value (`runtime/c/tasks.c`).

`01` and `03` take 0.02 s at 1,000,000 natively, with peak RSS flat at
2.1 MiB. The parsing_dollars program takes 0.56 s at 5,000 lines (12.5M
reads) and 8.95 s at the suite's 20,000 (200M reads).

Tests: `a_call_whose_continuation_only_returns_its_result_gets_none_ki241`
and `a_call_that_starts_the_chain_keeps_a_continuation_that_only_returns_ki241`
(`src/lir/cont_split.rs`),
`a_clause_that_resumes_as_its_last_act_extends_nothing_ki241`
(`tests/native_llvm/llvm_codegen.rs`), and the fixture
`async_suspend_under_frames_that_only_return_ki241.flx`.

### KI-236 — Natively, a parameterized handler's state is a copy in each evidence vector, so a `set` made inside a nested `handle` is lost when it returns, and resumes of one continuation share state — FIXED 2026-11-26

**Severity:** High (wrong values, silently) · **Area:** native effects runtime, parameterized handlers (`runtime/c/effects.c`) · **Verified:** 2026-11-26 (daeb664f; the multi-shot cases also on `main` at 246f4814) · **From:** fixing KI-227

```flux
effect St {
    get : () -> Int
    set : (Int) -> ()
}

effect Log {
    log : (Int) -> ()
}

fn work() -> Int with St, Log {
    perform St.set(5)
    perform Log.log(1)
    perform St.get()
}

fn inner() -> Int with St {
    work() handle Log { log(resume, x) -> resume(()) }
}

fn outer() -> Int with St {
    let a = inner()
    a * 10 + perform St.get()
}

fn main() with IO {
    print(outer() handle St(0) { get(resume, s) -> resume(s, s), set(resume, x, s) -> resume((), x) })
}
```

The VM prints `55`. Native code prints `50`: the `set(5)` made inside the
`Log` handle is gone once that handle returns.

Proposal 0169 makes a handler's state continuation state, threaded through
the run in order: a handler outside a captured continuation keeps every
`set`, and one installed inside it starts each resume from the state it was
captured with. Native code breaks both:

| Program | Expected | Native |
|---|---|---|
| the program above | 55 | 50 |
| an outer `St` around a multi-shot `choose` (`resume(true) + resume(false)`); branch one sets 1, branch two adds 10; `get` after the `choose` handle | 12, then 11 | 12, then 0 |
| an `St` handler inside the continuation `flip` captures, resumed twice; each branch reads, sets and reads | 6 | 7 |

The cause: a handler's state is a plain value inside each evidence-vector
entry (`EVV_STATE_OFF`). `flux_evv_insert` copies every entry into the new
handle's vector, and `flux_update_state_for_marker` writes into whichever
vector is current. A write inside a nested handle goes into its copy, and
`flux_yield_prompt` puts the outer vector back when it returns. A
delimiting resume (`compose_into_closure`, since KI-225) keeps one captured
vector and runs every resume under it, so the inner handler's state written
by one resume is what the next reads.

Probes: `.verify/ki227/05`, `06` and `08`.

**Fixed 2026-11-26** (f2f3de30). A parameterized handle's entry holds a
cell for its state (`FLUX_OBJ_CELL`, one scanned field), made by
`flux_evv_insert`. The entries copied into the evidence of a handle inside
it share the cell, so `flux_update_state_for_marker` writes the state every
vector of that handle sees, and `flux_yield_to` and `flux_perform_direct`
read it there. A delimiting resume keeps, at capture, a copy of the
evidence whose entries above its handler's have cells of their own holding
the states then (`evv_copy_inner_states`), and each call runs under a fresh
copy of that, which the prompt releases. Only resumes whose continuation
holds a parameterized handler of its own pay for the copies. The
resumed handler's own entry still shares its cell and takes `s'`, as every
parameterized resume gives a state. As Koka's `prompt-local-var` does, the
states inside the continuation are put back before each resume. All three
programs give the expected answers, and tree_explore gives the suite's 1005
at height 16. countdown and counter, which `set` a state in a loop, cost
within the noise (0–4%). `flux handlers` in lldb reads the state through
the cell (`tools/lldb/flux_lldb.py`). Fixture:
`effect_handler_state_threads_through_resumes_ki236.flx`.

### KI-237 — On the VM, a non-tail `resume` runs its continuation in a nested loop, so a perform there to an outer handler that captures corrupts the frames — FIXED 2026-11-26

**Severity:** High (wrong values or a crash) · **Area:** VM continuations (`src/vm/function_call.rs`, `execute_resume`, `resume_escaped`) · **Verified:** 2026-11-26 (daeb664f) · **From:** fixing KI-227

```flux
effect Choose {
    choose : () -> Bool
}

effect Ask {
    ask : () -> Int
}

fn body() -> Int with Choose, Ask {
    let b = perform Choose.choose()
    let a = perform Ask.ask()
    if b { a } else { a * 2 }
}

fn paths() -> Int with Ask {
    body() handle Choose { choose(resume) -> resume(true) + resume(false) }
}

fn main() with IO {
    print(paths() handle Ask { ask(resume) -> resume(10) * 2 })
}
```

With deep handlers the first ask's `resume(10)` runs the rest of the first
branch and the whole `choose` clause. Its second branch asks again, and
that clause's `resume(10)` runs the rest of the second branch and the
`choose` clause's addition, `10 + 20 = 30`, which it doubles: `60`. That is
what the first ask's `resume` gives, so the program prints `120`. The VM
stops with `E1009 Invalid Operation`. (Native code prints `60`, which is
[KI-238](#ki-238).)

A non-tail resume (`execute_resume` with a caller) puts the continuation's
frames where they were captured, over the clause's own frame, which it
keeps in Rust along with a copy of the stack and the handler stack. It then
runs the frames in a nested dispatch loop until they return to the
handler's entry frame. A perform in them to a handler further out that
captures (on the VM every handler that isn't tail-resumptive, and every
parameterized one) unwinds frames below that boundary. The loop then stops
early, takes the wrong value as the resume's result, and leaves the outer
clause's frame in the slot of the frame it replaced: `Invalid Operation`
(adding `Uninit`) or `Not A Function` follow. After the loop,
`handler_stack = caller_handlers` also puts back the state of every handler
outside the resumed one as it was before the resume, so a `set` on an outer
handler inside a branch is lost to the next. `resume_escaped` (KI-225) runs
its frames in the same kind of nested loop.

tree_explore performs `get` and `set` on an outer state handler inside each
branch of a multi-shot `choose`, and stops this way.

Probes: `.verify/ki227/05`, `07`, `09` and `10`.

**Fixed 2026-11-26** (5a155ee6). Every non-tail resume, and a tail resume
whose handler is gone, now runs the continuation on top of the frame that
called it (`resume_on_top`, which KI-225's `resume_escaped` became): a copy
of the handler goes on the handler stack entered at that frame, marked
`resume_boundary` and holding the caller's evidence, then the inner
handlers, the captured evidence, the stack slice and the frames, all
rebased. There is no nested loop and no copy of the caller's stack, frames
or handlers. When a frame returns into the caller
(`leave_resume_boundaries`, from the three return opcodes), the copy comes
off and its evidence goes back, as `OpEndHandle` does; the value is what
`resume` gives. A capture to a handler further out walks the resumed
frames, the caller's and those below like any others, and takes the copy
along in `inner_handlers`. The outer handlers' state is no longer put back,
so a `set` in one branch is seen by the next. The example prints `120`;
`.verify/ki227/05` gives `12` and `1211`, `10` gives `11` and `12` gives
`7` and `107`.

The debugger had kept the frames a resume covered in resume notes; there
are none now. A suspension whose continuation runs above it is marked
covered and not shown below its arm, and still counts for depth, so
stepping over `resume` runs the continuation. The VM debug transcripts are
unchanged.

Fixture: `effect_resume_then_outer_perform_ki237.flx`, which holds the cases
native code also gets right: with `+ 1` in the `Ask` clause (32), the state
in the branches (12), an escaping resume reading and setting outer state
(7), and tree_explore at height 3 (923).

### KI-227 — On the VM, a continuation resumed twice loses a handler installed inside it — FIXED 2026-11-26

**Severity:** High (an "unhandled effect" stop where native code is right) · **Area:** VM continuations, multi-shot resume · **Verified:** 2026-11-25 (169e7b9a, and `main` at 246f4814) · **From:** writing the effects benchmarks (effect-handlers-bench's triples)

```flux
effect Flip {
    flip : () -> Bool
}

effect Fail {
    fail : () -> Int
}

fn pick() -> Int with Flip, Fail {
    if perform Flip.flip() { 1 } else { perform Fail.fail() }
}

fn main() with IO {
    print((pick() handle Fail { fail(resume) -> 1 }) handle Flip { flip(resume) -> resume(true) + resume(false) })
}
```

Native code prints `2`: the first resume gives `1`, and the second performs
`Fail`, whose handler gives `1`. The VM stops with `error[E1009]: unhandled
effect: Fail (no matching handle block)`. The `Fail` handler is installed
inside the continuation that `flip` captures, so resuming it should put
`Fail` back.

The cause: `OpPerform` finds a handler through `context.evidence`, and a
resume puts the continuation's inner handlers back on `handler_stack` but
not their evidence. The first resume's inner `handle Fail` ends inside it
and resets the evidence to what it was before `Fail`, and the non-tail
resume restores the caller's frames and handlers but not its evidence. The
evidence at the perform is in `Continuation.evidence` (since KI-225), unused
on this path.

A related failure, a continuation resumed twice that then performs an
operation of a stateful handler around the multi-shot one, has another
cause: [KI-237](#ki-237). Native code is not right there either; see
[KI-236](#ki-236).

**Fixed 2026-11-26** (e36d0021). `execute_resume` installs the evidence the
continuation was captured with before its frames run, and a non-tail resume
puts the caller's evidence back after them, as `resume_escaped` does. A
fiber's continuation carries none and leaves the evidence alone. The
handlers installed inside the continuation, and their state, come from its
own copy each time, so each resume also starts from the state an inner
parameterized handler had at capture (`.verify/ki227/06` gives 6 on the
VM). effect-handlers-bench's triples now runs on the VM. Fixture:
`effect_multishot_restores_inner_handlers_ki227.flx`.

### KI-234 — A recursive tail call that passes on a closure call's result is not a jump, so a loop pulling a stream of closures overflows the stack — FIXED 2026-11-26

**Severity:** Medium (a crash on a long stream; no workaround survives `-O`) · **Area:** Aether, borrow inference (`src/aether/borrow_infer.rs`), both backends · **Verified:** 2026-11-26 (0b3c57b2, and `main` at 246f4814) · **From:** writing the generator benchmark

```flux
import Flow.Env as Env
import Flow.Array as Array

type Gen = Empty | Thunk(Int, () -> Gen)

fn gen(i: Int) -> Gen {
    if i == 0 { Empty } else { Thunk(i, \() -> gen(i - 1)) }
}

fn sum(a: Int, g: Gen) -> Int {
    match g {
        Empty -> a,
        Thunk(v, f) -> sum_next(v + a, f),
    }
}

fn sum_next(a: Int, f: () -> Gen) -> Int {
    let g = f()
    sum(a, g)
}

fn main() with IO {
    let n = match Array.get(Env.args(), 1) { Some(s) -> parse_int(s), None -> 1000000 }
    print(sum(0, gen(n)))
}
```

Every call in the loop is a tail call, so it should run in constant stack
and print `n(n+1)/2`. Built with `--native -O --emit-binary`:

| n | VM | Native |
|---:|:---|:---|
| 100,000 | prints `5000050000` | prints `5000050000`, 13 MB peak RSS |
| 1,000,000 | `E1009 stack overflow` | prints `500000500000`, 116 MB |
| 2,000,000 | `E1009 stack overflow` | 138 (SIGBUS), 162 MB |

Writing the arm as `Thunk(v, f) -> sum(v + a, f())`, with no `sum_next`,
gives the same crash natively at 2,000,000.

`--dump-aether` shows the cause. `sum`'s `g` is inferred borrowed, so
the call `sum(a, g)` lends the closure's result, and a `drop` follows the
call (`aether_call[owned, borrowed] sum(…)`, then `drop`). With the drop
after it, the call isn't a jump, and each turn keeps a frame and its
stream cell. KI-128's rule makes a parameter owned when a recursive tail
call passes it a fresh value (`TailCaller`). But `makes_fresh_value`
counts a call as fresh only when its callee resolves to a Flux function.
A closure resolves to `BorrowCallee::Unknown`, so its result doesn't
count.

Calling the closure through `fn force(f: () -> Gen) -> Gen { f() }` makes
`g` owned and the loop constant-stack, but only without `-O`. With `-O`,
`force` is inlined back into a closure call. effect-handlers-bench's
generator sums its stream this way. With `force` and no `-O`, it runs at
the suite's height of 25 natively in 2 MB.

**Fixed 2026-11-26** (dece3a75). `makes_fresh_value` now counts a call by
the rule RC insertion already plans it by (`calls_flux`, `insert.rs`), so
what a closure returns is fresh. A closure's body is Flux, and it returns
an owned value even when it ends in a runtime call, so the question above is
settled. `g` is now owned, the cell is given away, and the call is a jump.
Natively, both loops run at 2,000,000 in constant memory, with and without
`-O`. The generator above runs at height 25 in 2 MB.

On the VM, the two-function loop still overflows. That is
[KI-235](#ki-235): the VM keeps a frame for a tail call to another function
that releases a value first. The one-function loop runs.

Tests: `a_recursive_tail_call_passing_a_closure_calls_result_makes_the_parameter_owned_ki234`
(`src/aether/borrow_infer.rs`), the fixture
`tail_call_passes_a_closure_calls_result_ki234.flx`, and the debug-heap test
`a_stream_pulled_by_a_tail_call_frees_each_cell_once_ki234`, which checks
that each cell is freed once.

### KI-225 — A `resume` called after its clause has returned runs without the handler — FIXED 2026-11-26

**Severity:** High (an "unhandled effect" stop where Koka and OCaml run on) · **Area:** effect handlers, both backends · **Verified:** 2026-11-25 (169e7b9a, and `main` at 246f4814) · **From:** writing the effects benchmarks (effect-handlers-bench's generator, Koka's mstate)

```flux
effect Ask {
    ask : () -> Int
}

type Step = Done(Int) | More(() -> Step)

fn twice() -> Step with Ask {
    let a = perform Ask.ask()
    let b = perform Ask.ask()
    Done(a + b)
}

fn run(s: Step, n: Int) -> Int {
    match s {
        Done(v) -> v,
        More(k) -> next(k, n),
    }
}

fn next(k: () -> Step, n: Int) -> Int {
    let s = k()
    run(s, n + 1)
}

fn main() with IO {
    let first = twice() handle Ask { ask(resume) -> More(\() -> resume(1)) }
    print(run(first, 0))
}
```

The clause keeps `resume` in a closure and returns. When `run` calls the
closure, the continuation performs `Ask` again and finds no handler. The VM
stops with `error[E1009]: unhandled effect: Ask`, and native code with
`flux_yield_to: unhandled effect`. With deep handlers, as in Koka and OCaml 5,
resuming puts the handler back around the continuation, and the program
prints `2`.

It blocks two common forms:
- generators that hand out the rest of a traversal as a thunk;
- state-passing handlers whose clauses return `\s -> …` that resumes later, as in Koka's `mstate`.

Proposal 0199 calls `resume` an ordinary function that can be captured in a
closure, but nothing says what handler a later call runs under.

**Not yet known:** whether this is meant, and so needs a diagnostic, or the
continuation should carry its handler.

**Fixed 2026-11-26** (e8dafdbc native, 55486688 VM), as deep handlers
behave: a resume called after its clause has returned puts its handler back
around the continuation. A perform there runs the clause again, and what the
clause gives is what `resume` returns. Proposal 0199 allows an escaping
resume for a multi-shot operation, so the question above is settled that
way.

- **Native:** a delimiting resume closure keeps the evidence it was captured
  under and runs under it. Freeing that closure exposed a second bug: the
  stackless drop freed an evidence vector it reached as a child as a leaf,
  since its `scan_fsize` is 0, and kept its handlers and parent alive. It now
  uses the evidence's own scanner, as `flux_drop` does (`runtime/c/rc.c`).
- **VM:** a continuation keeps the handler that caught its perform and the
  evidence in place there, and puts them back when that handler is gone
  (`resume_escaped`, `src/vm/function_call.rs`). The VM also restored a
  continuation's frames at their old depth. From a deeper caller it overwrote
  the caller's frames, and from a shallower one it left a gap, so an escaping
  resume failed even when its continuation performed nothing more. The frames
  now go on top of the caller, with every position they hold moved.

Fixture: `effect_escaping_resume_ki225.flx`, the example above, a resume
three calls deeper than its `handle`, effect-handlers-bench's generator at
height 3, Koka's mstate shape, and a parameterized handler given a new state
by an escaped resume.

### KI-226 — A handler clause can't perform an effect, even one the enclosing function declares — FIXED 2026-11-26

**Severity:** Medium (rejected with E400; some programs have no workaround) · **Area:** type inference, effect rows of handler clauses · **Verified:** 2026-11-25 (169e7b9a, and `main` at 246f4814) · **From:** writing the effects benchmarks (effect-handlers-bench's parsing_dollars and handler_sieve)

```flux
effect Read {
    read : () -> Int
}

effect Stop {
    stop : () -> Int
}

fn reads() -> Int with Read {
    perform Read.read()
}

fn stopping() -> Int with Stop {
    reads() handle Read { read(resume) -> perform Stop.stop() }
}

fn main() with IO {
    print(stopping() handle Stop { stop(resume) -> 7 })
}
```

Both backends reject it: `error[E400]: Missing Ambient Effect`, "Performing
`stop` requires effect `Stop` in this function signature", at the `perform`
in the clause, though `stopping` declares `with Stop`. Calling a function
that performs it is rejected the same way. So is a clause that performs the
operation it handles, to reach an outer handler of the same effect. That is
how effect-handlers-bench's handler_sieve forwards a test to the handler of
the previous prime.

A clause body looks checked against the empty effect row, as a lambda's is
([KI-029](known_issues.md#ki-029)). Not confirmed in the code. A clause that only resumes
can sometimes be rewritten so the handled code performs instead. A
forwarding clause can't.

**Fixed 2026-11-26 (13892a49).** The compiler built each clause as a
function with no effects (`compile_handle`, `src/compiler/expression.rs`),
so its effect check found nothing available. A clause now gets the
`ambient` row: the enclosing function's effects and those of the handles
around it in the same function. Type inference no longer treats a clause's
own effect as handled inside it (`infer_handle_arm_body`), since a clause
runs outside its own handler. A clause that performs its own effect, as
handler_sieve's forwarding does, was still rejected, with E400 "Clause
Performs Its Own Effect": the runtimes ran a clause under its own handler,
[KI-233](#ki-233), since fixed for a perform written in the clause. Fixtures: `effect_clause_performs_ki226.flx`, and
`effect_clause_own_effect_unprovided_ki226.flx` and
`effect_clause_undeclared_effect_ki226.flx`, which must stay errors.

### KI-231 — Natively, nested non-tail resumes take time that grows with the square of their depth — FIXED 2026-11-25

**Severity:** Medium (correct output; natively slower than the VM from a depth of about 1,000) · **Area:** native effects runtime, continuations · **Verified:** 2026-11-25 (89c4c91c, and `main` at 246f4814) · **From:** sizing the resume_nontail benchmark

`benchmarks/flux/resume_nontail.flx` performs `operator(i)` for `i` from
`n` down to 1. The clause resumes, then works on the result
(`combine(x, resume(()))`), so the resumes nest `n` deep. That runs 1000
times. Built with `--native -O --emit-binary`:

| n | Native | VM |
|---:|---:|---:|
| 250 | 0.21 s | 0.63 s |
| 500 | 0.78 s | 1.15 s |
| 1,000 | 2.97 s | 2.16 s |
| 2,000 | 12.9 s | 5.68 s |
| 10,000 | 342 s | – |

Natively, each doubling of `n` takes four times as long; on the VM, twice.
`resume_nontail_direct.flx`, the same recursion without a handler, takes
0.09 s natively at 10,000. Every result is right (860 at 10,000, as
effect-handlers-bench gives). A resume that has to return seems to cost time
in proportion to the resumes already pending, perhaps by copying or walking
the continuation chain each time. Not confirmed in the code.

The benchmark runs at 700 rather than the suite's 10,000.

**Fixed 2026-11-25 (37cce3c4)**, by the change for [KI-232](known_issues.md#ki-232): a call
to a function that may yield, whose result is returned, is now a tail call.
resume_nontail's `loop` calls itself after its perform, the shape KI-232
describes, so each turn left a frame pending across the performs after it.
The resumes still nest `n` deep, and time is now linear in `n`, so the
nesting wasn't the cause. Natively the benchmark now takes
0.06 s at 1,000, 0.12 s at 2,000 and 0.59 s at 10,000, and still gives 860
at 10,000.

### KI-224 — Natively, a parameterized handler gives a wrong value once its body has performed more than 8 times — FIXED 2026-11-25

**Severity:** High (a wrong answer, silently) · **Area:** native effects runtime, yield continuations (`runtime/c/`, `flux_yield_extend`) · **Verified:** 2026-11-25 (169e7b9a, and `main` at 246f4814) · **From:** writing the effects benchmarks (effect-handlers-bench's countdown and iterator)

```flux
effect Counter {
    next : () -> Int
}

fn count(i: Int) -> Int with Counter {
    let x = perform Counter.next()
    if i == 0 { x } else { count(i - 1) }
}

fn run(n: Int) -> Int {
    count(n) handle Counter(0) { next(resume, s) -> resume(s, s + 1) }
}

fn main() with IO {
    print(run(7))
    print(run(8))
}
```

The VM prints `7` and `8`. Natively, with or without `-O`, it prints `7`
and `<unknown obj=0xf5>`, a closure (printed as in [KI-182](known_issues.md#ki-182)):
`run(7)` performs 8 times, `run(8)` 9 times. Every count past 8 gives a
closure. A handler that sums into its state instead, as in

```flux
summed(n) handle Emit(0) {
    emit(resume, e, s) -> resume((), s + e),
    total(resume, s) -> resume(s, s)
}
```

over `range(0, 1000000)`, prints `28` natively, the sum of the first 8
values, where the VM prints `500000500000`.

The same loops through a handler without state are right natively. 8 is
where native yield continuations start to be composed
(`tests/parity/effect_yield_conts_overflow.flx`: "compresses at 8 frames"),
so that path likely loses the handler's state. Not confirmed in the code.

**Fixed 2026-11-25.** Past 8 pending frames, `flux_yield_extend` folds them
into one closure and keeps going. The fold was built by the same code as the
`resume` a clause gets, which takes the handler's state as a second argument
when there is one. The fold is called with one value, like every other
frame, so it was only partly applied and handed back a closure where the
frames' value belonged; the summing handler's 28 came from the same fold.
The fold now always takes one argument (`runtime/c/effects.c`,
`compose_into_closure`). Fixture:
`effect_parameterized_handler_many_performs_ki224.flx`.

### KI-223 — Natively, the value a clause resumes with leaks when the `perform` runs in a function the handled expression calls — FIXED 2026-11-25

**Severity:** Medium (a leak each time the clause resumes) · **Area:** Aether, drop insertion (`src/aether/insert.rs`) · **Verified:** 2026-11-25 (1594da02), `--native --leak-check` · **From:** the KI-186 fixture's `llvm_heap` way

```flux
effect Ask { ask : () -> String }

fn callee() -> String with Ask {
    perform Ask.ask() + "!"
}

fn main() with IO {
    print(callee() handle Ask { ask(resume) -> resume("a" + "1") })
}
```

```
$ flux resumed.flx --native --leak-check
"a1!"
leak: 1 block still live at exit
  a String (16 bytes) allocated at <handler Ask.ask> (resumed.flx:8:55)
```

The leaked block is `"a1"`, the value the clause gives to `resume`. Binding
the `perform` by a `let` first leaks the same. With the `perform` in the
handled expression itself, `(perform Ask.ask() + "!") handle Ask { … }`,
nothing leaks unless the clause resumes twice. The VM prints the same.

The runtime hands the continuation the value `resume` was given, with its
reference, so the `perform`'s result is owned. Drop insertion doesn't count it
as a fresh value (`fresh_result`), so `callee`'s plan reads it in the `+` and
never releases it. A `perform` in the handled expression is usually rewritten
to a direct call of the clause, whose result does count as fresh; a clause
that resumes twice keeps it a real `perform`.

**Fixed 2026-11-25.** Drop insertion counts a `perform`'s result as a value
of its own (`fresh_result` in `src/aether/insert.rs`), so a function
releases it after its last use. The prelude's `read_lines` now releases
the file's contents that way too, which it never did. Tests:
`a_perform_result_is_released_after_its_last_read` in
`src/aether/insert.rs`, and
`tests/parity/effect_resumed_value_is_released_ki223.flx`.

### KI-222 — Natively, a counted value that a handler clause reads leaks when nothing reads it after the `handle` — FIXED 2026-11-25

**Severity:** Medium (a leak each time the `handle` runs) · **Area:** Aether, drop insertion around `handle` (`src/aether/insert.rs`) · **Verified:** 2026-11-25 (710630e1), `--native --leak-check` · **From:** the KI-039 plan's P2.6 fixtures

```flux
effect Ask {
    ask : () -> String
}

fn asked(s: String) -> String {
    (perform Ask.ask() + "!") handle Ask { ask(resume) -> resume(s) }
}

fn main() with IO {
    print(asked("a" + "b"))
}
```

```
$ flux asked.flx --native --leak-check
"ab!"
leak: 1 block still live at exit
  a String (16 bytes) allocated at main (asked.flx:10:17)
```

The leaked block is `s`, which only the clause reads. A `let` that only the
clause reads leaks the same way. When the function reads the value again
after the `handle`, as in `let k = s + "b"`, then the `handle`, then `r + k`,
nothing leaks.

**Partly fixed 2026-11-25 (710630e1).** The `handle`'s own value leaked too,
whenever it was counted, as in `(perform Ask.ask() + "!") handle Ask { … }`
returned or bound by a `let`. Drop insertion held it in a temporary and
copied it before releasing what the body read, although the runtime hands it
back with the reference the body or a clause made. Now the body and the
clauses are planned as owned, and a `handle` counts as a fresh value
(`fresh_result`). Fixture: `effect_handle_value_is_released_ki222.flx`.

**Fixed 2026-11-25**, with [KI-186](#ki-186). The clause's copy was never
the leak: the prompt releases the evidence, and with it the clause's
closure and what it captured. The function's own reference was. Drop
insertion planned the clause beside the body, so a clause that gave its
capture to `resume` looked as if it took the function's reference over.
Now a clause is planned as a lambda is: it copies a capture it gives away,
and the function releases its reference after the `handle`. Test:
`tests/parity/effect_clause_only_reads_a_capture_ki222.flx`.

### KI-186 — A handler clause that reads a value the handled call takes over stops the compiler with E999 — FIXED 2026-11-25

**Severity:** Medium (valid programs refused, with an internal error) · **Area:** Aether, ownership, effect handlers · **Verified:** 2026-11-25 (365b3c69) · **From:** 0190 S17c (`cargo xtask fuzz --seed 1 --with effects --gen-only`, case 65 of 200)

```flux
effect Eff { op : (Int) -> Int }

fn f(s: String) -> String with Eff {
    let x: Int = perform Eff.op(1);
    s
}

fn run(n: Int) -> String {
    let s: String = ("ab" + to_string(n));
    f(s) handle Eff { op(resume, p) -> resume(len(s)) }
}

fn main() with IO {
    print(run(3));
}
```

On every way this stops with `error[E999]: Aether Verification Failed`: "the
ownership plan for `run` is unsound … binder … is read after it was released"
(`UsedAfterRelease`, after `lower_core_to_aether_program`). The same `let` in
`main` does it too.

It needs both: the handled call takes `s` over (here `f` returns it), and the
clause reads `s`. With `f` only reading `s` (`(x + len(s))`), or with `s` a
parameter of `run` rather than a `let`, it prints. A lambda that captures `s`
in the same place (`f(s, \(n: Int) -> (n + len(s)))`) also works. So the
plan releases `s` at the call, and doesn't count the clause, which reads it
later, as a use.

The verifier refuses the plan, so nothing runs wrong.

The first full-generator hunt (`cargo xtask fuzz --seed 2 --with
classes,values,effects,async,modules`, 2026-11-11) hit it in 5 programs of
200 (cases 70, 145, 159, 169 and 182), all in a handled `let` in `main`. There
the call doesn't return the value: putting it in a constructor in the call's
arguments is enough to take it over. Case 70 reduced to:

```flux
effect Eff { op : None -> String }

fn f(a: Either<String, String>) -> String with Eff { "" }
fn g() -> String { "" }

fn main() with IO {
    let s: String = g();
    let v: String = f(Left(s)) handle Eff { op(resume, p) -> resume(s) };
}
```

`Right(s)`, a user constructor `C(s, None)`, and a list `["", s, s]` passed
through `map` do the same.

Since the KI-039 plan's `explicit_boxing` step an `Int` does it too, where it
used to print: a `let` bound to a call's `Int` result is a counted word, as a
`String` is. With `s: Int = seed(n)` and the clause `resume(s + p)`, c3dafcc3
prints `21`; 365b3c69 stops with E999 on both backends. `cargo xtask fuzz --seed 2 --with classes,values,effects` hit
it in case 0 of 50.

The cause is the order Aether gives a `handle`. Both backends make each
clause a closure when the handle is installed, before the body runs
(`lower_handler_clause_aether` in `src/lir/lower.rs`, `HandleScope` in
`src/core/to_ir/fn_ctx.rs`), and making it retains what the clause captures.
Drop insertion (`src/aether/insert.rs`) instead plans a clause beside the
body, as another branch, and doesn't lend it its captures, so a clause that
gives one away (`resume(s)`) gives away the outer reference. The verifier
(`check_reads_after_release` in `src/aether/verify.rs`) reads the captures
after the body, and that is the E999.

**Fixed 2026-11-25.** Drop insertion plans each clause as a lambda: its
captures are lent, so one it gives away is copied, and the function keeps
its own reference, which it releases after the `handle`
(`src/aether/insert.rs`). The verifier reads a clause's captures where the
handle is installed, after its initial state and before its body, and
rejects a clause that gives a capture away without a copy
(`ClauseConsumesCapture`, `src/aether/verify.rs`). Tests:
`a_clause_copies_a_capture_it_gives_away` and
`a_capture_the_body_takes_over_is_read_at_install` in
`src/aether/insert.rs`, three `handle` tests in `src/aether/verify.rs`, and
`tests/parity/effect_clause_reads_a_value_the_call_takes_ki186.flx`. Fuzz
seed 1 case 26 and seed 2 case 0 now compile and agree on all six ways.

### KI-220 — A counted value read by a handler's initial state is released too early — FIXED 2026-11-24

**Severity:** Medium (the compiler stops with E999) · **Area:** Aether Dup/Drop insertion (`src/aether/insert.rs`) · **Verified:** 2026-11-24 (e86bae16) · **From:** the KI-039 plan's `explicit_boxing` step, where a native debug-heap test hit it once Int parameters became counted

```flux
effect Counter {
    next : () -> Int
}

fn count_twice() -> Int with Counter {
    let a = perform Counter.next()
    a + perform Counter.next()
}

fn words(s: String) {
    [s, s]
}

fn attempt(s: String) -> Int {
    count_twice() handle Counter(words(s)) {
        next(resume, state) -> resume(len(state), [s | state])
    }
}

fn main() with IO {
    print(attempt("a"))
}
```

Both backends stop with `E999 Aether Verification Failed`: `s` is read after
it was released. Aether plans the expression that gives a `handle` its
initial state (`Counter(words(s))`) as if nothing ran after it, and leaves
what it reads out of the variables the `handle` needs. So `s` is not kept
for that read: here the clause consumes `s` first, and when the clause does
not use `s`, Aether drops `s` before the `handle` instead. Only a counted
value shows it: an Int or Bool read there was never counted.

**Fixed 2026-11-24.** Dup/Drop insertion plans the state expression after
the body and the clauses, with their joined environment as what is live
after it, as it plans a `let`'s right-hand side after the body
(`src/aether/insert.rs`). Test:
`tests/parity/effect_handle_state_reads_a_counted_value_ki220.flx`, which
reads the String in a list literal: a state given by a function call shows
KI-221 on the VM.

### KI-219 — The C runtime's Int arithmetic overflows a signed `int64_t`, which C leaves undefined — FIXED 2026-11-23

**Severity:** Low (no Flux program is known to reach it today; every operation can at the KI-039 flip) · **Area:** C runtime arithmetic (`runtime/c/flux_rt.c`) · **Verified:** 2026-11-23 (a14cc654) · **From:** the KI-039 plan's arithmetic audit

`flux_rt_add`, `flux_rt_sub`, `flux_rt_mul`, `flux_rt_div`, `flux_rt_mod`,
`flux_rt_neg`, their `_loc` forms, `flux_safe_div`, `flux_safe_mod` and
`flux_abs` compute on the untagged `int64_t` with C's signed operators. A
result that leaves `int64_t` is undefined behaviour, and so is
`INT64_MIN / -1`, which also traps on x86-64. Int wraps on every backend
(`src/shared/int_arith.rs`), so these must wrap too.

While native Ints are 63-bit, only `flux_rt_mul` can overflow: two 63-bit
operands always add, subtract, negate and divide within 64 bits. The KI-039
flip lets an operand be a full 64-bit value, and then every operation can.
Calling the runtime directly shows it. `runtime/c/tests/int_arith_test.c`
against the runtime built with UndefinedBehaviorSanitizer stops at:

```text
runtime/c/flux_rt.c:2074:43: runtime error: signed integer overflow:
3037000500 * 3037000500 cannot be represented in type 'int64_t'
```

No Flux program tried reaches these functions for Ints: Int-typed code uses
inline LLVM arithmetic, and code constrained by `Num` calls `Num<Int>`'s
typed methods.

**Fixed 2026-11-23.** The runtime computes Int results with the wrapping
helpers `flux_int_add`, `flux_int_sub`, `flux_int_mul`, `flux_int_neg`,
`flux_int_abs`, `flux_int_div` and `flux_int_rem` (`runtime/c/flux_rt.h`).
They work in `uint64_t`, and a divisor of `-1` gives the negation or `0`
without dividing, as `src/shared/int_arith.rs` does. Each function listed
above uses them (`runtime/c/flux_rt.c`). Tests: the cases in
`runtime/c/tests/int_arith_test.c`, run as
`c_runtime_tests::int_arith_ki219::<case>::{plain,sanitize}`. Division of
`INT64_MIN` by `-1` cannot be built until an Int can be a full 64-bit value.

### KI-125 — `make -C runtime/c test` does not build — FIXED 2026-11-23

**Severity:** Low · **Area:** native runtime, tests · **Verified:** 2026-10-21 · **From:** [0189](proposals/0189_aether_owned_moves.md) F3-0

`runtime/c/smoke_test.c` still uses the NaN-boxing API that aa818699 replaced
with pointer tagging (`flux_is_nanbox`, `flux_nanbox_tag`, `FLUX_TAG_*`,
`FLUX_PAYLOAD_MASK`), so it no longer compiles. Past that, it would not link
either: `flux_rt.c` now calls the Rust side (the async, replay and backtrace
entry points), `tape.c`, and `flux_call_closure_c`, which codegen emits, and
none of these are in `libflux_rt_nomain.a`. CI does not run it. The C
runtime is tested through Flux programs instead: `tests/native_llvm`, the
debug heap, and the parity ways.

**Fixed 2026-11-23.** `tests/native_llvm/c_runtime_tests.rs` builds the
smoke test with `build_c_program` (`src/llvm/pipeline.rs`), which compiles
it with the runtime's own flags and links it as a native Flux program is
linked, the Rust staticlib included. The runtime's `main` calls the test's
`flux_main`, and the test supplies the `flux_call_closure_c` that codegen
would. `smoke_test.c` uses the pointer-tag API, and `make test` runs the
cargo test. Later the same day the C tests moved to `runtime/c/tests/` and
became one cargo test per case (`flux_test.h`); the smoke test's cases run as
`c_runtime_tests::smoke::<case>::plain`.

### KI-218 — Natively, a shift by 64 or more, or by a negative amount, is undefined — FIXED 2026-11-23

**Severity:** High (a wrong value or a crash with `--optimize`) · **Area:** native code for `bit_shl` and `bit_shr` (`src/lir/emit_llvm.rs`) · **Verified:** 2026-11-23 (66fb2051) · **From:** the KI-039 plan's arithmetic audit

```flux
fn amount(n: Int) -> Int {
    if n <= 0 { n } else { 1 + amount(n - 1) }
}

fn main() with IO {
    print(bit_shl(3, amount(65)))
    print(bit_shl(2, amount(-1)))
}
```

The VM prints `6` and `0`: it takes the amount modulo 64
(`masked_shift_amount` in `src/vm/core_dispatch.rs`), as do both constant
folders. Native code emits a bare LLVM `shl` or `ashr` on the raw amount,
and LLVM makes the result poison when the amount is 64 or more, or negative.
With `--native --optimize` the second line prints `<unknown obj=0xcd>` and
the program then exits with an access violation. Without `--optimize` it
prints the VM's numbers only because x86-64's shift instructions mask the
amount to 6 bits themselves. The amounts come through a recursive function
because a literal amount is folded, with the mask, before code generation.

**Fixed 2026-11-23.** Native code ANDs the amount with 63 before `shl` and
`ashr` (`emit_shift` in `src/lir/emit_llvm.rs`). x86-64 folds the `and`
into the shift instruction, so it costs nothing. Tests:
`lowers_bitwise_primops_to_integer_llvm_ops`, which checks that every shift
by a run-time amount is masked, and
`tests/parity/arith_int_shift_amount_masked_ki218.flx`.

### KI-217 — A module function takes the type of whatever is last bound to its name — FIXED 2026-11-23

**Severity:** High (a value can go uncounted; natively it may be freed early or leak) · **Area:** Core lowering, function signatures (`src/core/lower_ast/mod.rs`) · **Verified:** 2026-11-23 (3fdfb619) · **From:** the raw-Int design for KI-039, which needs `IntRep` to mean a certain Int

```flux
// Twins.flx
module Twins {
    public fn with_worker_count(x) { [x, x] }
}

// main.flx
import Twins
import Flow.Async exposing (..)

fn main() with IO {
    let s = "a" + "b"
    print(Twins.with_worker_count(s))
    print(s)
}
```

`--dump-core=debug` shows `Twins.with_worker_count` as `λx:Int.
MakeList(x, x)`: its parameter has the type of `Flow.Async.with_worker_count`,
which takes an `Int`. The native code for it stores `x` into both list cells
without counting it again. The runs tried so far still print the right
output, because the drops happen to balance, but nothing guarantees that.

`bind_fn_params`, `lambda_signature_from_function_name` and
`full_function_core_type_from_name` look a function's scheme up by its bare
name in the final type environment, which returns the last binding of that
name. A module's own scope is closed by then, so a module function can get
a same-named exposed, prelude or top-level function's scheme. The only guard
is that the parameter counts match.

**Fixed 2026-11-23.** Inside a module, Core lowering takes a function's
scheme from the member schemes inference recorded while the module's scope
was open, keyed by module and name (`function_scheme` in
`src/core/lower_ast/mod.rs`), and never from the bare name. The compiler
hands them over from the same inference run as the program it lowers
(`lowering_public_member_schemes` and `lowering_private_member_schemes` in
`src/compiler/mod.rs`). `Twins.with_worker_count` keeps a uniform parameter,
and module functions now get their real parameter types on every path,
which also removes Dup and Drop that their Int parameters never needed.
Test: `a_module_function_takes_its_own_scheme_not_a_same_named_one_ki217`.

### KI-216 — A generic function called once at `Int` and also passed as a value gets an `Int` parameter — FIXED 2026-11-23

**Severity:** High (natively a value is freed twice, or leaks) · **Area:** Core lowering, specialisation (proposal 0187, `src/core/lower_ast/mod.rs`) · **Verified:** 2026-11-23 (5538ab40) · **From:** the raw-Int design for KI-039, which needs `IntRep` to mean a certain Int

```flux
import Flow.List as List

fn twice(x) { (x, x) }

fn main() with IO {
    print(twice(1))
    print(List.map(["a" + "b", "c" + "d"], twice))
}
```

The VM prints `(1, 1)` and `[("ab", "ab"), ("cd", "cd")]`. Natively the
program prints the same and then stops with `error[E1009]: use after free:
dropping a String that was already freed`.

Specialisation lowers a generic function at the one type its direct calls
give it. `CallSiteInstantiations` (`src/core/lower_ast/mod.rs`) counts only
calls whose callee is the function's name, so `twice` passed to `List.map`
is not seen, and its parameter is lowered as `x:Int`. Aether gives an `Int`
binder no reference counts, so it stores each String twice without counting
it again, and both tuple fields release it. `docs/proposals/0187_specialisation.md`
names the function-as-value case as excluded, but the code does not check it.

**Fixed 2026-11-23.** The call-site collector (`CallSiteInstantiations` in
`src/core/lower_ast/mod.rs`) walks only the arguments of a call to a user
function, and a user function named anywhere else counts as a value, which
leaves it with no single instantiation. `twice` keeps a uniform parameter.
Tests: `a_function_also_used_as_a_value_is_not_specialised_ki216` and
`tests/parity/poly_specialised_fn_used_as_value_ki216.flx`.

### KI-206 — Natively, a fiber woken with an error never released its continuation or effect context — FIXED 2026-11-17

**Severity:** Medium (a leak per failed wait; `timeout_result`, `race`, `both` and `first_of` with a panicking body) · **Area:** native async runtime (`src/runtime/async/native_abi.rs`) · **Verified:** 2026-11-17 (f4782d94), `--native --leak-check` · **From:** the heap-leak gate (0190 S15), first filed as KI-150 on `heap-leak-gate-renumbered`, never merged

```flux
import Flow.Async exposing (..)

fn body() -> Int with Async {
    panic("boom")
}

fn main() with IO {
    print(run_async(fn() { timeout_result(100, body) }))
}
```

```text
$ flux timeout_body_panics.flx --native --leak-check
Err(Panicked("boom"))
leak: 9 blocks still live at exit
  an effect handler (56 bytes) allocated at main (timeout_body_panics.flx:7:1)
  an effect handler (104 bytes) allocated at main (timeout_body_panics.flx:7:1)
  an effect handler (152 bytes) allocated at main (timeout_body_panics.flx:7:1)
  an effect handler (200 bytes) allocated at main (timeout_body_panics.flx:7:1)
  an effect handler (248 bytes) allocated at main (timeout_body_panics.flx:7:1)
  a closure (24 bytes) allocated at fiber_timeout_prim (lib/Flow/Async.flx:121:15)
  a closure (24 bytes) allocated at the runtime
  an Array (32 bytes) allocated at the runtime
  a closure (48 bytes) allocated at the runtime
```

Three such runs leave 17 blocks. `try(fn() { race(bad, slow) })` and
`try(fn() { both(good, bad) })` with a panicking `bad` leave 10 each. A body
that returns, or a timer that fires first, leaves nothing. In
`tests/parity/async_try_panic.flx` it is the last case, 4 blocks. The VM
prints the same.

**The cause.** The fiber that calls `fiber_timeout_prim` (`fiber_both_prim`,
…) suspends, keeping `Work::Resume { continuation }` and an `EffectSnapshot`.
The continuation is the 48-byte closure `compose_into_closure` (effects.c)
builds over an array of the two continuations that unwound (24 bytes each),
and the snapshot holds the effect handlers. When the body fails,
`apply_await_events` wakes the request with `FiberOutcome::Error`, and
`NativeRun::wake`'s error branch hands the fiber's id to `complete_fiber` and
drops the `Fiber`, which has no `Drop`: neither is released. `park` does the
same for an error that arrives before the fiber has parked. On success
`execute_fiber` calls `release_finished_fiber`, and `wake`'s cancelled branch
calls `release_cancelled_fiber`.

Test: `a_fiber_woken_with_an_error_releases_its_continuation_ki206` in
`tests/debug/native_debug_heap_tests/leaks_and_moves.rs` runs six programs
under `--native --leak-check` and compares their output with the VM's: the
reproducer, three runs of it, `race` and `both` with a panicking child, and
a timeout whose body returns; a timeout whose timer fires is checked for
early frees only, since it once leaked under load (KI-207). Before the fix
the reproducer left 9 blocks (exit code 3).

**Fixed** in `src/runtime/async/native_abi.rs`: the error branches of
`NativeRun::wake` and `NativeRun::park` release the fiber with
`release_cancelled_fiber`, as `wake`'s cancelled branch does, before
`complete_fiber` passes the error on. `async_try_panic.flx` leaks nothing.
The four panicking programs and the fixture ran clean 120 times with 1, 2
and 4 workers (`FLUX_WORKERS`), and `cargo xtask sanitize --thread` reports
nothing on them; whether a run took `park`'s branch rather than `wake`'s
can't be seen from outside.

### KI-203 — Natively, reading a member of a record literal left an `Option` live — FIXED 2026-11-17

**Severity:** Low (a leak per read) · **Area:** LIR, member access on a map (`src/lir/lower.rs`) · **Verified:** 2026-11-16 (2c1a8b38), `--native --leak-check` · **From:** the heap-leak gate (0190 S15), first filed as KI-149 on `heap-leak-gate-renumbered`, never merged

```flux
fn main() {
    let m = { "square": fn(x) { x * x } }
    print(m.square(5))
}
```

```text
$ flux call_member.flx --native --leak-check
25
leak: 1 block still live at exit
  a constructor value (16 bytes) allocated at main (call_member.flx:3:11)
```

The exit code is 3. Each read leaves one block: two calls through `m.square`
leave 2, and a function that reads `m.f` on each of 10 turns leaves 10. Seen
in `tests/parity/import_member_access.flx` and
`tests/programs/namespaces/namespace_member_access_ok.flx`. The VM prints the same.

**The cause.** A record literal is a map, and LIR lowers a read of one of its
members to `HamtGet` and then `Unwrap`: `flux_hamt_get_option` returns a new
`Some` holding a counted copy of the value, and `flux_unwrap` copies the
payload again and returns it. Nothing releases the `Some`. The block is that
`Some`, allocated where the member is read. Both lowerings have it: the
`CoreExpr::MemberAccess` arm of `lower_expr` and the `AetherExpr::MemberAccess`
arm of `lower_expr_aether`, which the native path uses.

Test: `a_value_read_from_a_record_literal_releases_its_option_ki203` in
`tests/debug/native_debug_heap_tests/leaks_and_moves.rs` runs four programs
under `--native --leak-check` and compares their output with the VM's: the
reproducer, two reads, two members, and 10 reads in a recursive function.
Before the fix the reproducer left 1 block (exit code 3) and the loop 10.

**Fixed** in `src/lir/lower.rs`: both lowerings drop the `Some` right after
the `Unwrap`, which has already counted the value it returns, so what the
read gives back keeps the reference it had. `import_member_access.flx` and
`namespace_member_access_ok.flx` now leak nothing. Found on the way: KI-204
(a counted value read this way and only borrowed still leaks) and KI-205 (a
capturing closure read this way fails natively).

### KI-201 — Natively, the results of `substring`, `array_push`, `safe_div` and other runtime primops were never released — FIXED 2026-11-16

**Severity:** Medium (a leak per call) · **Area:** Aether, drop insertion (`src/aether/insert.rs`) · **Verified:** 2026-11-16 (37f46402), `--native --leak-check` · **From:** the heap-leak gate (0190 S15), first filed as KI-147 on `heap-leak-gate-renumbered`, never merged; its interpolation case was fixed by KI-160

```flux
fn main() {
    let result = safe_div(100, 4)
    match result {
        Some(v) -> print(v),
        None -> print("none"),
    }
}
```

```text
$ flux safe_div_let.flx --native --leak-check
25
leak: 1 block still live at exit
  a constructor value (16 bytes) allocated at main (safe_div_let.flx:2:18)
```

The exit code is 3. The same happens with `substring(s, 0, len(p)) == p` (the
substring), `print(array_push(arr, 4))` (the new array), `print(safe_div(-15,
3))`, `let r = safe_mod(-7, 3)`, and the results of `array_concat`,
`array_slice`, `array_set`, `split`, `trim`, `upper`, `lower` and `replace`
when their argument is a value the function owns, such as a built string or
an array literal. `array_push([||], substring(s, 0, 1))` leaves both the
substring and the array. In the parity fixtures it is the 1 block of
`primop_collection_ops.flx`, the 2 of `safe_arithmetic.flx`, and most of the
11 of `primop_string_ops.flx` (through `Flow.String.starts_with`, `ends_with`,
`chars` and `str_contains`). The VM prints the same and is not affected.

**The cause.** `fresh_result` in `src/aether/insert.rs` lists the primops
whose result has a reference of its own; any other runtime result is taken
for a value that may point into an argument without one. Such a value is
never released when bound (`owner` needs `produces_fresh_value`), and when an
owner it was computed from is released after it, the release walker copies
it first (`let t = ArrayPush(a, 4) in dup t in drop a in t`): one reference
too many. The runtime functions behind these primops all return a new object
or an argument counted again (`flux_array_push`, array.c:145;
`flux_string_slice`, string.c:89, which `flux_substring` calls; `flux_safe_div`
and `flux_safe_mod`, flux_rt.c:2184, through `flux_wrap_some`). `safe_div` and
`safe_mod` reach Aether as calls to a base runtime function, not as primops
(`primop_promote` doesn't list them; LIR maps them by name), so a fix has to
cover that form too. KI-124 (map operations) and KI-129 (built strings) were
the same gap for other primops.

Test: `the_results_of_runtime_primops_are_released_ki201` in
`tests/debug/native_debug_heap_tests/leaks_and_moves.rs` runs 16 programs
under `--native --leak-check` and compares their output with the VM's, one
or two per primop above. Before the fix it failed on `array_push_printed`
(1 block, exit code 3); 15 of the 16 leaked when run alone. `string_slice`
did not: it resolves to a Flux function, whose results were already fresh,
and stays in the test as a check that nothing is freed too early.

**Fixed** in `src/aether/insert.rs`: `primop_result_is_fresh` holds the one
list of primops whose runtime result has a reference of its own, now with
`ArrayPush`, `ArrayConcat`, `ArraySlice`, `ArraySet`, `StringSlice`,
`Substring`, `Split`, `Trim`, `Upper`, `Lower`, `Replace`, `SafeDiv` and
`SafeMod`, each checked against its C function. A call to an unbound name is
looked up the way LIR lowers it: `CorePrimOp::for_unbound_call` (moved from
LIR's `resolve_library_primop` plus its `from_name` fallback, so the two
can't disagree), recorded per name in the borrow registry's
`library_primops`. The I/O, channel, task and JSON primops are not in the
list; most return fresh values too, but none was in this issue's
reproducers. 11 Aether snapshots gained the same drops in `Flow.String`
(`starts_with`, `ends_with`, `chars`, `str_contains`) and were accepted.
`primop_collection_ops.flx` and `safe_arithmetic.flx` now leak nothing, and
`primop_string_ops.flx` leaks 1 block, down from 11: that one is KI-202.

### KI-199 — Natively, a value read only inside an `if` passed as an argument was never released — FIXED 2026-11-16

**Severity:** Medium (a leak that grows with every call) · **Area:** Aether, drop insertion (`src/aether/insert.rs`) · **Verified:** 2026-11-16 (f6defef8), `--native --leak-check` · **From:** writing the KI-161 tests, where `print(if h > 1.0 { 0 } else { 1 })` left the product `h` live

```flux
fn nums(n: Int) -> List<Int> {
    [n, n + 1, n + 2]
}

fn keep_int(n: Int) -> Int {
    n
}

fn main() {
    let xs = nums(1)
    keep_int(if len(xs) > 1 { 0 } else { 1 })
}
```

```text
$ flux if_arg.flx --native --leak-check
leak: 3 blocks still live at exit
  a constructor value (24 bytes) allocated at nums (if_arg.flx:2:5)
  a constructor value (24 bytes) allocated at nums (if_arg.flx:2:5)
  a constructor value (24 bytes) allocated at nums (if_arg.flx:2:5)
```

The exit code is 3. A function that does the same with `print` in place of
`keep_int`, called 10 times, leaves 30 blocks: 3 per call. The emitted
`flux_main` calls `flux_nums` and `flux_rt_len` and has no drop of the list
at all. Not affected: the same `if` bound with `let r = if …` first and then
passed, and `print(len(xs) > 1)`. String arms (`if … { "a" } else { "b" }`)
leak the same way.

**The cause** is the one KI-129 had, in a shape its fix doesn't cover. Core
binds the argument to a temporary,
`%t = (let c = (let n = Len(xs) in ICmpGt(n, 1)) in case c of true → 0 | _ → 1)`.
That temporary has no rep (`TaggedRep`; `--dump-core=debug` prints no
annotation), where `let r = if …` gets `r:Int`. In `src/aether/insert.rs`:

- `alias_of` takes the temporary for a value that may point into `xs`: its rep
  needs counting, its value mentions `xs`, and neither `returns_scalar` (a
  top-level primop only) nor `produces_fresh_value` (a `case` of Int
  literals isn't fresh) sees that every path ends in an Int.
- It is given to the call owned, so `plan_expr` puts it in
  `scope.owned_unknown`.
- `aliases_owned_unknown` then makes `release_owner` return without a
  release, and nothing else drops `xs`.

Koka's Perceus pass (`src/Backend/C/Parc.hs`) has no alias set to get wrong:
it places drops by liveness alone. Flux keeps the alias guard because some
runtime results point into an argument without a reference of their own (the
`owned_unknown` comment), so the fix is in `alias_of`, not in removing the
guard.

Test: `a_value_read_only_in_an_if_argument_is_released_ki199` in
`tests/debug/native_debug_heap_tests/leaks_and_moves.rs` runs five programs
under `--native --leak-check` and compares their output with the VM's: the
reproducer, String arms, the `print` form called 10 times, an arm that gives
the owner away, and a `match` whose arm copies the field it returns. Before
the fix the reproducer left 3 blocks live (exit code 3), the loop 30, and the
`match` 2 (its `None` arm is a literal, so not every arm copied).

**Fixed** in `src/aether/insert.rs`: `alias_of` asks `may_point_into`, which
looks only at what each path of the right-hand side ends in, through lets,
matches, dups and drops. A literal, a scalar runtime result, a fresh value or
a value its block copied (`dup v in … v`, KI-129's rule, now checked per path)
points into nothing; any other end that names an alias may. What a path reads
along the way, such as the `if` condition, no longer counts. The three callers
(`aliases_owned_unknown`, and the release walker's `at_returns` and
`after_last_use`) all use it. No Aether snapshot changed.

### KI-200 — Floats: `x + 0.0` and `x * 0.0` were simplified away, giving IEEE-wrong results and dropping the operand's effects — FIXED 2026-11-16

**Severity:** High (silent wrong output; natively an effect never ran) · **Area:** Core simplification (`src/core/passes/algebraic.rs`) · **Verified:** 2026-11-16 (f6defef8), on both ways, with and without `-O`, and with `--opt-bisect-limit 0` · **From:** writing the KI-161 tests

```flux
fn neg_zero() -> Float {
    -0.0
}

fn main() with IO {
    let x = neg_zero()
    print(x)
    print(x + 0.0)
    print(0.0 + x)
    print(x - 0.0)
    print(1.0 / (x + 0.0))
}
```

IEEE 754 gives `-0`, `0`, `0`, `-0`, `inf`. The VM printed that. Natively:

```text
$ flux add_zero.flx --native
-0
-0
-0
-0
-inf
```

`neg3() * 0.0` and `0.0 * neg3()` natively printed `0` and `0` (IEEE: `-0`,
`-0`), and `(1.0 / zero()) * 0.0` printed `0` (IEEE: NaN). An operand with an
effect was not evaluated at all:

```flux
fn loud() -> Int with IO {
    print("side")
    3
}

fn main() with IO {
    print(loud() * 0)
}
```

The VM printed `"side"` then `0`. Natively only `0` was printed; `Float` did
the same with `* 0.0`. Every one of these natively printed what the VM
printed under `--opt-bisect-limit 0`, and `--opt-bisect-limit -1` listed only
`algebraic_simplify` rewrites (`FAdd`, `FSub`, `FMul`, `IMul`) in `main`.

With literals on both sides the VM was wrong too: in
`fn zeros() -> Float { 0.0 + -0.0 }`, `zeros()` printed `-0` and
`1.0 / zeros()` printed `-inf` on both ways, and `0`, `inf` under
`--opt-bisect-limit 0`. Why the VM's run was unaffected when the rewrite was
in `main` isn't known: the VM's compile fired the same rewrites there
(`--opt-bisect-limit -1`), but they didn't change what it printed. The dump
flags don't show this, as every `--dump-*` lowers the merged program, the
native path's input.

**The cause.** `algebraic_simplify` rewrites before ANF, so an operand can be
any expression:

- `x + 0.0 → x` and `0.0 + x → x`: wrong for `x = -0.0`, since
  `-0.0 + 0.0` is `+0.0`.
- `x * 0.0 → 0.0` and `0.0 * x → 0.0`: wrong for a negative `x` (`-0.0`),
  `±inf` and NaN (NaN), and `x` was dropped unevaluated.
- `x * 0 → 0` and `0 * x → 0` on Ints: right value, but `x` was dropped
  unevaluated, with its effects.
- The guards tested `*v == 0.0`, which a `-0.0` literal also passes; whether
  one reaches the pass wasn't checked.

Koka folds no Float arithmetic at all: its `float64` operators are inline C
(`lib/std/num/float64.kk`), and its only arithmetic peepholes are for Int, in
the C backend.

Test: `tests/parity/arith_float_identities_ki200.flx` pins the IEEE output,
signs shown through `1.0 / …`, and that `loud() * 0` and `loud_f() * 0.0`
still print. Before the fix the VM and native disagreed on it, and the VM's
first line was `-inf` for `inf`; after it both print the expected block. Unit
tests in `src/core/passes/tests.rs`:
`algebraic_simplify_keeps_ieee_float_results_ki200` and
`algebraic_simplify_evaluates_a_dropped_operand_with_effects_ki200` failed on
`x + 0.0` and `f() * 0` before the fix.

**Fixed** in `src/core/passes/algebraic.rs`. The Float rules left are the
exact ones: `x + (-0.0)`, `(-0.0) + x` and `x - (+0.0)` become `x`, matching
the zero by its bits, and `* 1.0`, `1.0 *` and `/ 1.0` as before. `x + 0.0`,
`0.0 + x` and `x * 0.0` are kept. A rule that discards an operand (`x * 0`,
`0 * x`, `x mod 1`, `x && false`, `x || true`) applies only when the operand
is pure (`helpers::is_pure`). `const_fold`, which computes with Rust's `f64`,
still folds `0.0 + -0.0`, now to `+0.0`.

### KI-161 — Natively, a Float literal used as an operand or argument leaked its box — FIXED 2026-11-16

**Severity:** Medium · **Area:** LLVM emission, Floats · **Verified:** 2026-11-02 (afce1a6a) · **From:** the full verify after the Float counting fix (264833ca), whose new fixture `tests/parity/float_let_shared.flx` was the one file added to heap parity's leak list

```flux
fn half(x: Float) -> Float {
    x * 0.5
}

fn main() {
    let h = half(3.0)
    if h > 1.0 { 0 } else { 1 }
}
```

```text
$ flux half.flx --native --leak-check
leak: 3 blocks still live at exit
  a Float (8 bytes) allocated at main (half.flx:6:13)
  a Float (8 bytes) allocated at half (half.flx:2:5)
  a Float (8 bytes) allocated at main (half.flx:7:8)
```

One box per literal: the `3.0` lent to `half`, the `0.5` in `x * 0.5`, and
the `1.0` in the comparison. The result `h` is freed. The Aether dump shows
why: a Float literal stays an operand (`aether_call[borrowed] half(3)`,
`FCmpGt(h, 1)`), so no binder owns it and nothing drops it, but emission
(`LirConst::Float` in `src/lir/emit_llvm.rs`) boxes it with
`flux_box_float_rt` at each use. A `let` bound to a literal is propagated
into its uses, so `let a = 3.14` used twice leaks two boxes.
`examples/guide/float.flx` leaks 4 blocks and `float_let_shared.flx` 6,
all literals; a loop over such code leaks without bound.

Likely fix: emit a Float literal as a static object with a sticky count, as
`StaticObjects` already does for string literals, so it allocates nothing
and dropping it does nothing. That also saves an allocation per use.

Test: `float_literals_leave_nothing_live_ki161` in
`tests/debug/native_debug_heap_tests/leaks_and_moves.rs` runs four programs
under `--native --leak-check`: the one above, a `let` bound to a literal and
used twice, a loop that adds a literal 100 times, and a literal inside a
constructor. Before the fix the first reported 3 blocks; after it all four
leave nothing and print what the VM prints.
`float_literals_are_static_objects_ki161` in `tests/native_llvm/llvm_adt.rs`
checks the emitted IR: no literal is boxed, and a literal used in two
functions is one object.

**Fixed** in `src/lir/emit_llvm.rs`. `StaticObjects` emits each distinct Float
literal, keyed by its bits, as one read-only `{header, double}` object with a
sticky count, as it does for string literals, and `emit_const` refers to it.
Using a literal allocates nothing and dropping it does nothing. A constructor
or tuple whose fields include one is now static too.

### KI-198 — With Cargo 1.100, the debug adapter tests can't find the flux binary — FIXED 2026-11-13

**Severity:** Medium (20 of the 21 tests fail loudly) · **Area:** the `flux-dap` tests (`crates/flux-dap/tests/dap_tests.rs`, `flux_bin`) · **Verified:** 2026-11-13 (7cda1b01), on macOS arm64 with cargo 1.100.0 · **From:** `cargo xtask verify cache-format`, whose tests step failed in `-p flux-dap --test dap_tests`

Every test that launches a program fails at the launch request:

```
cannot start `…/target/debug/build/flux-dap/49ddc6a7d8df9007/flux`: No such file or directory (os error 2)
```

`flux_bin` takes the `flux` binary from the profile directory, which it finds
two levels above the test binary, on the assumption that test binaries run
from `target/<profile>/deps/`. Cargo 1.100 puts them in
`target/<profile>/build/<package>/<hash>/out/`, so two levels up is
`build/flux-dap/<hash>/`. When the binary is missing there, the helper builds
it with `--target-dir` set to the parent of that folder, which puts a
complete build in `target/debug/build/flux-dap/debug/` (1.5 GB here), and
the binary still isn't where the helper looks. The same layout change broke
the native link (KI-196).

CI is not affected: `ci.yml` pins Rust 1.93.0.

Test: the 20 failing tests in `dap_tests` are the test. `flux_bin` is test
code, so no separate test was added. All 21 pass after the fix, and run
directly with `target/debug/flux` deleted, the helper rebuilds it where it
looks and leaves no tree under `build/flux-dap/`.

**Fixed** in `crates/flux-dap/tests/dap_tests.rs`. `flux_bin` takes the profile
directory from the test binary's own directory: its parent for `deps/`, the
folder above `build/` for `build/<package>/<hash>/out/`, as
`staticlib_candidates` does for KI-196, and the directory itself otherwise. The
fallback build's `--target-dir` is the parent of that profile directory.

### KI-197 — Natively, the support object built by one compiler is linked by the next — FIXED 2026-11-12

**Severity:** High (a program can link support code from an older compiler, with no error; not yet seen to change output) · **Area:** build caching, native (`src/driver/pipeline/native/mod.rs`, `compile_native_support_object`) · **Verified:** 2026-11-12 (7648be83), by building one program natively under `FLUX_BUILD_ID=build-a`, then `build-b` · **From:** proposal 0204

The support object holds the functions every native program links. The
compiler emits it from an empty LIR program and caches it as
`<cache>/native/flux_support_O0.o` (`_O2.o` with `-O`).
`compile_native_support_object` reuses that file whenever it exists. Its name
carries neither `compiler_build_id()` nor `CACHE_FORMAT`, so no cache key
reaches it. The build under `build-b` linked the file `build-a` wrote (same
inode, same modification time), where every module object was rebuilt. A
change to the code the support object holds is linked stale until
`flux clean`.

Test: `another_compiler_build_does_not_link_the_cached_support_object_ki197`
in `tests/native_llvm/native_shared_cache_tests.rs` builds under two
`FLUX_BUILD_ID`s and checks that the second leaves a support object the first
didn't write. Before the fix it found only the first one's.

**Fixed** in `src/llvm/module_cache.rs` and
`src/driver/pipeline/native/mod.rs`. `support_object_path` names the file
`flux_support_<level>-<16 hex of the build id>.o`, and
`compile_native_support_object` uses it rather than its own copy of the old
names. Each build leaves its own object in the cache until `flux clean`.

### KI-196 — With Cargo 1.100, every native build fails to link because the Rust staticlib isn't found — FIXED 2026-11-12

**Severity:** High (no native program builds) · **Area:** native linking (`src/llvm/pipeline.rs`, `discover_rust_staticlib`) · **Verified:** 2026-11-12 (033f3aee), on macOS arm64 with cargo 1.100.0 (3acc79c0c 2026-11-05) · **From:** proposal 0204 S2, whose test needs a native link

```sh
cargo native tests/parity/adt_either_match.flx --no-cache
```

The link fails:

```
Undefined symbols for architecture arm64:
  "_flux_print_backtrace", referenced from:
      _flux_report_panic in libflux_rt.a[3](flux_rt.o)
  "_flux_tape_arg", referenced from:
      _flux_tape_start in libflux_rt.a[14](tape.o)
```

The C runtime calls into the Rust staticlib (`libflux.a`).
`discover_rust_staticlib` looks for `libflux-<hash>.a` in
`target/<profile>/deps/` and remembers the one it found in
`flux-staticlib.path`. Cargo 1.100 puts hashed artifacts in
`target/<profile>/build/<package>/<hash>/out/` and creates no `deps/`, so the
search finds nothing and the program is linked without the staticlib. The
uplifted `target/<profile>/libflux.a` is there, but the search never looks at
it. Test binaries moved to `…/out/` too, so the code that maps a test binary's
`deps/` directory back to the profile directory doesn't apply to them either.

CI is not affected: `ci.yml` pins Rust 1.93.0. `release.yml` uses `@stable`.

`build.rs` prunes old archives from `deps/` as well, so under the new layout
nothing is pruned. Four `libflux-*.a` files of about 300 MB each were under
`target/debug/build/flux/` here.

Test: `staticlib_candidates_under_the_build_dir_layout_ki196` in
`src/llvm/pipeline.rs` lays out a fake profile directory the way Cargo 1.100
does, and checks the candidates from the compiler's path and from a test
binary's. Before the fix it found no archives.

**Fixed** in `src/llvm/pipeline.rs`. `staticlib_candidates` maps a binary in
`build/<package>/<hash>/out/` to its profile directory, and lists the archives
in `deps/`, in each `build/flux/<hash>/out/`, and the uplifted `libflux.a`
(`flux.lib` on Windows), newest first. The sentinel check and the sidecar are
unchanged. `build.rs` still prunes only `deps/`, so old archives under
`build/flux/` are not removed.

### KI-194 — Natively, a dictionary given to an instance method from another module is never released — FIXED 2026-11-12

**Severity:** Medium · **Area:** Aether, type classes, module interfaces (`src/compiler/module_interface.rs`, `src/compiler/mod.rs`) · **Verified:** 2026-11-12 (2256684a), `--native --debug-heap --leak-check` · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S15, the heap-leak gate (filed there as KI-144 on `feat/heap-leak-gate`, which never merged)

```flux
import Flow.Monad

fn main() {
    let r = bind(Some(2), fn(x) { Some(x * 10) })
    match r { Some(_) -> (), None -> () }
}
```

leaves 3 blocks live at exit, all allocated at the call: the
`Applicative<Option>` dictionary (a tuple) and its closures for `pure` and
`ap`. Two calls leave 6. A function constrained by `Monad` and given
`Some(2)` leaves 7. `Ord Int` given to a constrained function leaves none:
its dictionary has no context, so it is a static object.

Every `Applicative` and `Monad` instance in `lib/Flow/` is written with its
superclass as a context, so its dictionary is built at each call and passed
to the instance method `__tc_Monad_Option_bind`. That method never reads it,
and borrow inference makes the parameter borrowed, so the method does not
release it. The calling module does not see that signature. The interface
exports borrow signatures only for public members, and instance methods are
generated private. The caller falls back to the unknown callee's signature,
all owned, gives the dictionary away and does not release it either. Within
one module the caller sees the borrowed parameter and releases the
dictionary after the call.

Test: `a_dictionary_given_to_an_imported_instance_method_is_released_ki194`
(`tests/debug/native_debug_heap_tests/collections_and_panics.rs`): per 1000
calls, `bind` on Option left 4000 blocks live, on List and Either 3000, and
a `Monad`-constrained function given `Some` 7000. Unit test:
`build_interface_exports_an_instance_methods_signature_not_its_alias_ki194`
(`src/compiler/module_interface.rs`).

**Fixed** in `build_interface` (`src/compiler/module_interface.rs`): an
interface also exports the borrow signature of each generated instance
method. It leaves out the bare alias a module-owned method also has, which
forwards to `Module.name` and so owns every argument. `preload_module_interface`
keeps these signatures apart from the module's members, and
`build_preloaded_borrow_registry` (`src/compiler/mod.rs`) gives them to every
importer by name, whatever the import exposes. `CACHE_EPOCH` is 145. The test
leaves 0 blocks per 1000 calls in every shape. Of the fixtures that leaked,
`list_instances` (3 blocks), `option_instances` (3), `either_instances` (6)
and `array_instances` (7) now leave none, `functor_applicative_monad` goes
from 27 blocks to 1 and `semigroup_monoid` from 8 to 6. What is left there is
an argument given through a dictionary's method closure to an instance
method that only borrows it, such as the array in `chain([|3|])`; that is not
filed yet. The fix made `semigroup_monoid` crash natively, which was KI-195,
fixed first.

### KI-195 — Natively, a method read out of a superclass dictionary is freed when the dictionary is given away — FIXED 2026-11-12

**Severity:** High (a freed closure is called) · **Area:** Aether (`src/aether/insert.rs`) · **Verified:** 2026-11-12 (2256684a), `--native --debug-heap` · **From:** fixing KI-194, which made `tests/parity/semigroup_monoid.flx` crash natively

```flux
class S<a> {
    fn app(x: a, y: a) -> a
}

class S<a> => M<a> {
    fn emp() -> a
}

instance S<Int> {
    fn app(x, y) { x + y }
}

instance S<a> => S<Option<a>> {
    fn app(x, y) {
        match x {
            Some(u) -> match y { Some(v) -> Some(app(u, v)), _ -> x },
            _ -> y
        }
    }
}

instance S<Option<a>> => M<Option<a>> {
    fn emp() { None }
}

fn mconcat<a: M>(xs: List<a>) -> a {
    match xs {
        [h | t] -> app(h, mconcat(t)),
        _ -> emp()
    }
}

fn main() {
    print(mconcat([Some(1), Some(2)]))
}
```

The VM prints `Some(3)`. Natively, on the debug heap, the call to `app`
stops with `wrong number of arguments: want=-559030611`: the closure it calls
has been freed.

`mconcat` reads `app` through the superclass slot of its dictionary, which
dictionary elaboration writes as a nested `let`: `let m = (let s = d.0 in
s.0)`. Aether takes a `let` for a view of its parent only when the right-hand
side is a field of a variable, so `m` is not a view of `d`. The dictionary
is then given to the recursive call without a copy, the base case releases
it, and each outer frame calls the `app` it read before. With the same
projection written as two `let`s, Aether copies the dictionary before the
call.

Dictionaries from another module hid this: KI-194's leak kept the inner
dictionary alive.

Fixture: `tests/parity/aether_superclass_method_view_ki195.flx`. Natively it
exited with an access violation before the fix.

**Fixed** in `src/aether/insert.rs`: `tuple_field_root` takes a `let` whose
body reads a field of what it bound for a view of the variable at the bottom
of the chain. `mconcat` now copies its dictionary before the recursive call
and releases it after calling `app`, which is then no longer a tail call.
The fixture prints the VM's output on all four ways, and the 29 parity
fixtures with classes run on the debug heap with no fault. `CACHE_EPOCH` 145,
shared with KI-194, covers the change.

### KI-119 — Natively, a program that printed left a closure per `print` call — FIXED 2026-11-12

**Severity:** Low · **Area:** LIR lowering, effect handlers · **Verified:** 2026-10-25 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S15, the first `--leak-check` runs

`fn main() { print(1) }` leaves 2 blocks live at exit under `flux --native
--leak-check`: a closure allocated at the `print` call, and a tuple
allocated in the default handler arm (its `()` result). Three `print` calls
leave three closures and still one tuple. A program that prints nothing
leaks none of them.

The closure is most likely the top-level function value a call builds for
a borrowed use, which nothing releases (not traced yet); that goes when
top-level closures are static (Perceus audit step 10). Until 2026-10-25 the handlers around `main` leaked too, two closures
and their evidence: a `handle` now releases its clause and evidence when its
body is done (Perceus audit R3).

This is why `--leak-check` is a flag of its own and `--debug-heap` alone
does not report leaks.

**Fixed** in `src/lir/emit_llvm.rs`. The closures were gone before this fix:
`print(1)` left only the tuple, and a program of three `print`s left one
block. A tuple whose elements are all constants is now a static object, as a
constant constructor already was (`StaticObjects::tuple`, used by
`emit_make_tuple`), so the `()` each `print` is answered with allocates
nothing. `a_program_that_prints_leaves_nothing_live_ki119` failed with the
tuple live and passes now. The debug-heap tests that pinned that block
(`owned_clones`, `a_failed_file_operation_counts_the_path_its_error_holds`)
now pin none, and one allocation fewer per `print`. Heap parity's leaking
files fell from 177 to 20. The native ABI tag is v37. The same change keeps
KI-185's clause tables off the heap.

### KI-185 — Natively, every operation of an effect ran its handler's first clause — FIXED 2026-11-11

**Severity:** High (silent wrong output natively) · **Area:** Native effects, handler lowering · **Verified:** 2026-11-10 (d5ecd0ee) · **From:** 0190 S17c (a probe of the forms the generator would write)

```flux
effect E {
    a : (Int) -> Int
    b : (Int) -> Int
}

fn g() -> Int with E {
    let x: Int = perform E.a(1);
    let y: Int = perform E.b(1);
    ((x * 1000) + y)
}

fn main() with IO {
    let v: Int = g() handle E { a(resume, n) -> resume(100), b(resume, n) -> resume(200) };
    print(v);
}
```

`vm` and `vm_opt` print `100200`; `llvm` and `llvm_opt` print `100100`:
`perform E.b(1)` ran `a`'s clause. With `perform E.b` alone it's `200` against
`100`. When the clauses' types differ (an `(Int) -> Int` and a
`(String) -> Bool` operation), `b` resumes with `a`'s value, of `a`'s type.

`lower_handle_aether` (`src/lir/lower.rs`) builds the handler's closure from
`handlers[0]` alone (`lower_handler_clause_aether(effect, &handlers[0])`) and
inserts it as the effect's one evidence entry, so whichever operation is
performed, that clause runs. `lower_handle`, the Core path, does the same.
`tests/parity/effect_tr_reader.flx` has a two-operation effect, but it binds
the second operation's result to `_port` and never reads it, so it passes.

The fuzz generator gives each effect one operation.

It was worse than first filed: a parameterized `State(0)` handler with `get`
and `put` crashed natively with SIGSEGV, as `put`'s argument met `get`'s
clause, which takes none.

Fixture: `tests/parity/effect_multi_op_dispatch_ki185.flx` (two operations
both performed, the second alone, operations of different types, one clause
that aborts, and a parameterized `get`/`put`).

**Fixed** in `src/lir/lower.rs` and `runtime/c/effects.c`. A handler of two or
more clauses now gives its evidence entry a clause table, the tuple
`(op_tag0, clause0, op_tag1, clause1, ...)` (`make_clause_table`), in both
`lower_handle_aether` and `lower_handle`. `flux_yield_to` and
`flux_perform_direct` pick the clause paired with the performed operation's
tag (`evv_clause_for`), which they used to ignore. A handler of one clause keeps
the clause itself in the entry, as before. The entry's tail-resumptive flag is
set only when every clause resumes as its last act. The native ABI tag is v36,
so a cached object built with the first-clause handler isn't reused. The
fixture crashed on `llvm` and `llvm_opt` before this and passes on all four
ways now, with no leak under `--leak-check`. When no clause captures anything,
the table is a static object (`emit_make_tuple`, `src/lir/emit_llvm.rs`, native
ABI tag v37). Three of the default handlers around `main` have several
clauses (Env, FileSystem, Console). Built on the heap, their tables added
three blocks to every `main() with IO`, which two pinned debug-heap counts
caught.

### KI-188 — On the VM, a handler that runs inside a `Task.spawn` task stopped with `expected HandlerDescriptor constant` — FIXED 2026-11-11

**Severity:** Medium (valid programs stop with an error) · **Area:** VM tasks, effect handlers · **Verified:** 2026-11-11 (d08667d0) · **From:** the first full-generator hunt (`cargo xtask fuzz --seed 2 --count 200 --with classes,values,effects,async,modules`, 11 programs of 195: cases 7, 38, 39, 63, 76, 81, 108, 114, 138, 158 and 173)

```flux
import Flow.Async as Async
import Flow.Task as Task

effect Eff { op : (Int) -> Int }

fn f() -> Int with Eff {
    perform Eff.op(1)
}

fn g(a: Int) -> Int {
    f() handle Eff { op(resume, p) -> resume(p + a) }
}

fn work() -> Int { g(10) }

fn body() -> Int with Async {
    let t: Task<Int> = Task.spawn(work);
    Task.await(t)
}

fn main() with IO {
    print(Async.run_async(body));
}
```

Natively it prints `11`. On the VM, with or without `-O`, it stops before
printing anything:

```
error[E1004]: AsyncError: Adt(AdtValue { constructor: "Panicked", fields: One(String("OpHandleDirect: expected HandlerDescriptor constant, got None")) })
```

A closure (`Task.spawn(fn() { g(10) })`) does the same. The same call works
on the VM directly in `body`, or in a function run by `Async.both`, which
keeps its fibers on one worker.

The cause is in how a task gets the program's constants. The VM copies them
for the task's thread through `promote_task_constant` (`src/vm/task.rs`),
which runs `validate_task_value` first. That check is for the values a task
is *sent*, and it refuses `HandlerDescriptor` and `PerformDescriptor`.
`promote_task_constant` turns any refused constant into `None`, so the handle
instruction in the task's code finds `None` where its descriptor was.
`promote_value` itself can copy both descriptors (`ArcValue::HandlerDescriptor`,
`ArcValue::PerformDescriptor`), and `worker_shared_state` uses it for
constants. It has been like this since the VM first ran tasks on worker
threads (5f710e72, 2026-05-09).

Fixture: `tests/parity/task_spawn_runs_handler_ki188.flx` (a resuming clause,
the same through a closure, and a clause that never resumes, each in its own
task). Unit test: `task_constants_keep_effect_descriptors_ki188`
(`src/vm/task.rs`).

**Fixed** in `promote_task_constant` (`src/vm/task.rs`): a constant
`HandlerDescriptor` or `PerformDescriptor` is copied for the task with
`promote_value`, as `worker_shared_state` already did for `Async.both`'s
workers. The send check still applies to everything else, and to the values a
task is sent. `promote_value`'s doc comment (`src/runtime/value.rs`), which
said it refused descriptors, now says it refuses only `ReturnValue`. No cache
key changes: the compiler's output is the same. The fixture and the unit test
failed on the VM before this and pass now, and the hunt's 11 cases agree on
all four ways.

### KI-187 — A module file got none of the prelude's imports: natively its calls of `map` or `fold` were undefined — FIXED 2026-11-10

**Severity:** Medium (valid programs refused) · **Area:** Module graph, prelude · **Verified:** 2026-11-10 (208bfe36) · **From:** 0190 S17d (`cargo xtask fuzz --seed 1 --with modules`, 7 of the first 10 cases)

```flux
// M1.flx, beside main.flx
module M1 {
    public fn f(xs: List<Int>) -> Int {
        sum(map(xs, \x -> (x + 1)))
    }
}

// main.flx
import M1 as A
fn main() with IO {
    print(A.f([1, 2]))
}
```

On `vm` this prints `5`; on `llvm` it stops with `error[E004]: Undefined
Variable` ("I can't find a value named `sum`") in `M1.flx`. The same goes for
`map`, `fold`, `filter`, `length` and `reverse`; `len` and `to_string`, which
aren't the prelude's, work. `either` is undefined on both ways.

The driver adds the prelude's imports (`import Flow.List exposing (..)` and the
rest of `FLOW_PRELUDE_MODULES`) to the entry file only (`inject_flow_prelude`,
`src/driver/frontend.rs`). A module file gets none. On the VM, whose `--no-cache`
path compiles every module in one compiler, a name the prelude defined before
the module was compiled resolves anyway, so it depends on the order: `Flow.Either`
comes after the module, and `either` doesn't. Natively each module is compiled
on its own, and none of them resolves.

Fixture: `tests/parity/import_module_uses_prelude_ki187.flx`, beside
`tests/parity/ModulePrelude/Lists.flx`.

**Fixed** in the module graph (`build_with_prelude`, `src/syntax/module_graph/mod.rs`):
each user module file gets the prelude's imports it doesn't make itself, the
lines `flow_prelude_imports` gives the entry file, before its imports are
resolved, so the prelude modules are also ordered before it. A module's own
function of a prelude name still wins, as in an entry file. `CACHE_EPOCH` is 143,
because an earlier unit of a user module was compiled without those imports.
The fixture failed on `vm` and `llvm` before this and passes now.

### KI-175 — A class method or constrained call in an annotated `let`'s `if`, `match` or literal was given its dictionary twice — FIXED 2026-11-09

**Severity:** High (silent wrong output natively; valid programs refused with `E000`) · **Area:** Type inference, dictionary passing · **Verified:** 2026-11-09 (c9aa04ef) · **From:** 0190 S17a (`cargo xtask fuzz --seed 1 --with classes --gen-only`, then `--dump-core`)

```flux
fn render<a: Show>(x: a) -> String {
    show(x)
}

fn label(b: Bool) -> String {
    let s: String = if b { show(1) } else { "z" };
    s
}

fn shown(b: Bool) -> String {
    let u: String = if b { render(1) } else { "z" };
    u
}

fn main() with IO {
    print(label(true))
    print(shown(true))
}
```

`label` stopped the compiler on all four ways (`vm`, `llvm`, `vm_opt`,
`llvm_opt`) with `E000 Internal Compiler Error: lowering the site at 6:27 from
its evidence: a method call answered with more than one dictionary`. A `match`
or a tuple, list or other literal in place of the `if` did it too, with any
class method, the prelude's `show` as well as a user class's. `shown` compiled,
and natively printed `"(<value>,)"` where the VM printed `"1"`. Without the
annotation, or with no `if`, both print `"1"`.

`infer_annotated_let_value` (`src/ast/type_infer/statement.rs`) checks a value
that has a check rule (`benefits_from_check_propagation`) against the
annotation, then infers it again. Both passes raised each class predicate in
the value at the same `ExprId`. So a method call's site recorded `Show`
twice, which `method_call_from_evidence` (`src/core/lower_ast/emit.rs`) read as
two dictionaries. A constrained function's callee also recorded it twice, and
the call passed both dictionaries ahead of its argument. The checked call
argument and a recursive helper's refine pass had the same double pass, and
were fixed in 91d73119 by dropping what the extra pass raised. The annotated
`let` was the third driver, and was missed.

It was 104 of the first 200 programs with classes, which the fuzz run moved to
`internal/`.

**Fixed** in `infer_annotated_let_value`: the check pass runs in a capture
window, and what it raised is dropped. The unifications it made stay, and the
inference after it raises each predicate once. `CACHE_EPOCH` is 142 and the
native cache ABI tag v35, because an earlier unit could hold a constrained
call that passes an extra dictionary.
`an_annotated_lets_checked_value_raises_its_predicates_once` in
`tests/type_inference/typeclass_baseline_tests.rs` (an `if`, a `match`, a
constrained call and a tuple, each raising its predicate twice) and
`tests/parity/annotated_let_method_call_ki175.flx` (with
`--ways vm,llvm,vm_opt,llvm_opt`) failed before this and pass now.

### KI-116 — On the VM, a variable read by a `let` inside a `do` block was uninitialised afterwards — FIXED 2026-11-09

**Severity:** High · **Area:** VM, ownership · **Verified:** 2026-11-09 (705bca0c) · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S7, `cargo xtask rewrite --kind let-wrap`

```flux
fn main() with IO {
    let x = 5
    print(do { let t = x; t })   // 5
    print(x)                     // <uninit> on the VM; 5 natively
}
```

`vm` and `vm_opt` both print `<uninit>`; `llvm` prints `5`. In longer
programs the uninitialised value either fails an operation (`E1009 Cannot add
Uninit and Int values`, `E1009 read from uninitialized stack slot`,
`E1004 primop len expected String`) or prints a wrong answer with no error:
the let-wrapped `examples/guide/array_hash_combo.flx` prints `"unknown"` where
it should print `"unwrap value Alice"`, and the let-wrapped
`stdlib_pipelines.flx` counts an emptied list as `0` (`("eng", 0)` for
`("eng", 3)`). In the full run (seed 1, ways `vm,vm_opt,llvm,llvm_opt`), 51 of
the 192 let-wrapped copies of `tests/parity` and `examples/guide` give
`MISMATCH`: in every one, `vm` and `vm_opt` differ from `llvm` and `llvm_opt`,
which agree with each other. In the five checked against the expected output,
the VM is wrong and native is right.

A program with no `do` block hits it too under `--optimize`: the AST fold
(`type_informed_fold`) turns `if true { let ...; e } else { ... }` into a `do`
block, so any such branch with a `let` that reads an outer variable loses that
variable on `vm_opt`. `cargo xtask fuzz` found 7 of these in 200 programs
(seed 2: `<uninit>` printed, `E1009 Cannot add Uninit and String values`,
`E1004`); after KI-174 and KI-173 were fixed, all 12 mismatches left in seed 1 were this. A closure that captures the lost variable reads
`None`, with no error:

```flux
fn main() with IO {
    let v25: String = "";
    let v28: Int = do {
        let v30: String = "Flux#{v25}";
        1
    };
    print(([false] |> map(\x36 -> v25)));   // [None] on the VM; [""] natively
}
```

The fuzz case it came from (seed 2, case 6, reduced to 11 lines) has
`if true` in place of `do` and prints `[None]` only on `vm_opt`.

After KI-174 was fixed, a block that returned the variable as its last
expression lost it too, when the block sat in a branch:
`let y = do { let t: Bool = true; x }; sum([x])` in an `else` gave `E1004`
(seed 1, case 134).

The VM compiles these functions from the AST (`src/compiler/`), not from the
simplified Core, whose `f` was already `IAdd(x, x)`. The AST compiler turns a
local's read into `OpConsumeLocal`, a move that clears the slot, when the
local is read once in its function's use counts (`try_emit_consumed_param`).
A `do` block compiled through `compile_block_with_tail_mode`, which counted
the block's own statements and pushed those counts in place of the
function's. Inside `do { let t = x; t }`, `x` is read once, so it was moved
there, and the read after the block found `Uninit`. `compile_block` had
already kept a parent's counts for `if` branches, and match arms merged into
them since KI-001; the `do` block was the path left.

**Fixed** in `src/compiler/expression.rs` and `statement.rs`: a `do` block
keeps the enclosing counts, so a read in it is a move only when nothing after
it reads the variable. Function bodies, and `if` branches and `do` blocks in
tail position, still count their own statements, since nothing in their
function runs after them. Keeping the function's counts in a tail-position `do`
too made `tail_call_passes_on_a_field_ki163.flx` copy a stack it used to move,
4000 more VM allocations, which verify's metrics caught.
`a_do_block_in_tail_position_moves_what_it_reads_once` checks the move.
`tests/parity/do_block_keeps_what_it_reads_ki116.flx`
(a `let` that reads a parameter, the branch case, the closure case, and the
folded `if true` under `vm_opt`) failed on `vm` before this and passes on all
four ways now, and `tests/parity/do_block_let_keeps_its_source.flx` runs on
every way with its KI-116 skip removed. All 70 mismatch cases left in seeds
1 and 2 now agree between `vm` and `vm_opt`. Not known: why these functions
took the AST path rather than the CFG one (see [KI-118](known_issues.md#ki-118)).

### KI-173 — Native code returned a call's result when the function returned something else — FIXED 2026-11-09

**Severity:** High · **Area:** native backend, tail calls · **Verified:** 2026-11-09 (1a16d0a2; also main 2a2e18f4) · **From:** 0190 S8 (`cargo xtask fuzz --seed 1`, case 61)

```flux
fn f(n: Int) -> Int {
    if (n <= 0) { n } else { let v: Int = f((n - 1)); n }
}

fn main() with IO {
    print(f(9))
}
```

The VM prints `9`. `--native` printed `0`, with or without `--optimize`, and with no error.
Core and the VM are right; the call is not in tail position. The LIR for the `else` branch is:

```
bb3: ... tailcall f(%12)       ← was `call f(%12) -> bb4`
bb4(%13): %6 = copy %0         ← forwards n, not the call's result %13
          jmp bb1                (bb1 returns %6)
```

`promote_tail_calls` (`src/lir/lower.rs`) turns a `Call` into a `TailCall` when its
continuation block is a "return tail". Its fixed-point step accepted a block whose
instructions are all copies into a successor's block parameter and that jumps to a return
tail, but it didn't check that the copy forwards the block's own parameter. `bb4` forwarded
`n` instead, so it was accepted, and `f` returned the innermost call's result.

Any direct call was affected, not only a self call: with
`fn g(n: Int) -> Int { n * 100 }` and `let v: Int = g((n - 1)); n` in the `else` branch,
`--native` printed `800`, `g(8)`. A call whose argument is a parameter escaped, because the
continuation then started with a `drop`, which isn't a copy.

**Fixed** in `promote_tail_calls`: a block that jumps to a return tail is one
itself only when its last copy into the target's parameter reads its own
parameter, and a call is promoted only when its continuation's parameter is the
call's result. Recursion that does return its call's result is still a tail
call: `tail_recursive_accumulator.flx` and `mutual_tail_recursion.flx`, 100000
calls deep, pass natively. `tests/parity/tail_call_result_unused_ki173.flx`
(the self and the `g` case) and
`a_call_whose_result_is_dropped_before_the_join_stays_a_call` in
`src/lir/lower.rs` failed before this and pass now.

### KI-174 — `--optimize` rejected a valid program whose folded `if true` blocks had different types — FIXED 2026-11-09

**Severity:** Medium · **Area:** Type inference, AST optimization · **Verified:** 2026-11-09 (705bca0c) · **From:** 0190 S8 (`cargo xtask fuzz --seed 1` and `--seed 2`)

```flux
fn f() -> Int {
    let n: Int = if true {
        let t = 1;
        t
    } else {
        0
    };
    n
}

fn g() -> String {
    let s: String = if true {
        let t = "a";
        t
    } else {
        "b"
    };
    s
}

fn main() with IO {
    print(f())
    print(g())
}
```

Without `--optimize` the program prints `1` and `"a"`. With `--optimize`, on
both backends, it stopped with `E300 Annotation Type Mismatch` on `n`
(annotated type `Int`, value type `String`). A declared return type gave
`E300 Return Type Mismatch` instead.

Under `--optimize`, `infer_final_program` (`src/compiler/mod.rs`) folds the
program with `type_informed_fold` and infers it again. The fold replaces
`if true { ... }` with its `then` block (`if false` with its `else`), and when
that block has more than one statement, `block_to_expr`
(`src/ast/type_informed_fold.rs`) wrapped it in a `DoBlock` with
`id: ExprId::UNSET`. Every folded block in the program got that same id, so the
second inference recorded all their types under one key and the last one won:
`f`'s block was checked against `g`'s `String`. A one-statement block keeps its
expression's own id and was not affected.

It was the most common fuzz finding: 43 of 200 programs in seed 1 and 51 of
200 in seed 2, which hid whatever else those programs would show on `vm_opt`
and `llvm_opt`.

**Fixed** in `src/ast/type_informed_fold.rs`: the `DoBlock` takes the id of the
`if` it replaces, as the `if false` with no `else` case already did for the
`None` it returns. `tests/parity/optimize_folded_blocks_ki174.flx` (with
`--ways vm,llvm,vm_opt,llvm_opt`) and `optimize_types_each_folded_block_on_its_own`
in `tests/integration/compiler_optimization_tests.rs` failed before this and
pass now, and all 104 mismatch cases of seeds 1 and 2 compile with `--optimize`.
[KI-105](#ki-105), the same second inference accepting a program it should reject, was
still open then.

### KI-172 — A `let` nobody read released a parameter its branch returned, uncounted — FIXED 2026-11-09

**Severity:** High (silent wrong output natively; valid programs refused with `E999`) · **Area:** Aether, dup/drop insertion · **Verified:** 2026-11-09 (3f15c3a5, and on main at 2a2e18f4) · **From:** 0190 S8, `cargo xtask fuzz --seed 1` (8 of its first 200 programs)

```flux
fn takes(s: String, b: Bool) -> Int {
    let unused: String = if b { s } else { "y" };
    1
}

fn lends(s: String, b: Bool) -> Int {
    let unused: String = if b { s } else { "y" };
    len(s)
}
```

The plans were `drop s; let unused = case b of true -> s | _ -> "y"; drop unused; 1`
for `takes`, and `let unused = case … s …; drop unused; Len(s)` for `lends`.
`takes` read `s` after releasing it and released it twice. Since every build
checks the plan (609213d7, KI-165) it is refused with `E999 Aether Verification
Failed`; main builds it unchecked, and with a heap string the `llvm_heap` way
crashes. `lends` passed the checker: `s` was borrowed, and `drop unused` released
the caller's reference. Called with the last reference, `--native --debug-heap`
printed `3735936685` (`0xDEADBEAD`, freed memory) where the VM printed `8`. A
`match` on an `Int` or a `List` in place of the `if` did the same.

In `plan_expr`'s `Let` (`src/aether/insert.rs`), an unused binder has demand
`Ignore`, so its body is wrapped in `drop unused`, and its value was planned with
that same `Ignore`. Under `Ignore`, `plan_var` returns a variable without counting
it, so an arm returning `s` handed `unused` a reference it never had, which the
drop then released.

**Fixed** in `src/aether/insert.rs`: an unused counted binding's value is planned
with `Owned` demand, since the drop consumes it. An owned `s` now moves into it,
and one read later is copied for it. `tests/parity/aether_dead_let_ki172.flx`,
`a_dead_let_takes_over_an_owned_parameter_its_branch_returns` and
`a_dead_let_copies_a_parameter_its_branch_returns_and_read_later` failed before
this and pass now. `LetRec` and `LetRecGroup` plan an unused binding the same way;
their value is a lambda, always fresh, so they were left.

Still open: the contract checker didn't see `unused` alias the borrowed `s`
through the `case`'s result, which is why `lends` passed it.

### KI-171 — A match arm that builds two constructors from two cells allocates one and frees the other — FIXED 2026-11-05

**Severity:** Low · **Area:** Aether, reuse · **Verified:** 2026-11-05 (f51f8673) · **From:** measuring what free-a-cell can still gain (0200)

`balance1` in `benchmarks/flux/rbtree.flx` rebuilds two nodes from the two it matched:

```flux
Node(_, l, ky, vy, r) -> Node(Black, Node(Red, l, ky, vy, r), kv, vv, tail)
```

`right_tree` was reused for the outer node, the inner node was allocated, and `left_tree` was
freed, so each rebalance did an allocation and a free it didn't need. `balance2` was the same.

Two rules caused it. `unclaimed_con_tag_in_spine` (`src/aether/insert.rs`) stopped looking once
an inner scrutinee claimed a constructor, so the outer cell never claimed one, and it didn't look
in a `let`'s right-hand side, which is where the inner node is once nested constructors are
flattened. `insert_reuse_in_unique` (`src/aether/reuse.rs`) walked past that right-hand side too.

**Fixed:** `spare_constructors_on_a_path` counts the constructors a path builds against the inner
cells that take one, so `pairs` in `nested_match_drops_neither_list_twice`, with one constructor
and two cells, still leaves the outer cell alone. A constructor a `let` binds counts unless a call
comes first, since the cell would then be released and its fields copied for no reuse, as in
`take_while`. On a unique path that constructor takes the cell unless it copies a field, which
means the arm didn't claim the cell. The code after the `let` still runs, but it can't see the
write: the arm read its fields at its head.

`rbtree`, `rbtree_ck` and `rbtree2` retire 11.8% fewer instructions and take 8.5–11% less time at
`limit` 4,000,000. No other benchmark's count moved by more than 0.1%. `List.reverse`, `take` and
Flume's rebuilt `Ok` and `Err` values reuse their cells too, so reversing a list nothing else holds
allocates nothing. 25 functions changed across `lib/`, `examples/` and `benchmarks/`.
`tests/parity/balance_reuses_both_cells_ki171.flx` pins that a tree something else holds stays
unchanged: a caller, a list, a closure, a continuation that resumes twice, another task, and the
same tree passed as both arguments.

### KI-163 — Natively, a self tail call that lends a field of a matched owned value to a borrowed parameter is not a jump — FIXED 2026-11-04

**Severity:** Medium · **Area:** Aether, borrow inference, native backend · **Verified:** 2026-11-02 (3fe2686c) · **From:** timing `benchmarks/flux/binarytrees_fbip.flx` for the binarytrees work, which dies with signal 10 at n=21

```flux
type Tree = Node(Tree, Tree) | Tip

type Stack = Empty | Push(Tree, Stack)

fn spine(n: Int, acc: Tree) -> Tree {
    if n <= 0 {
        acc
    } else {
        let next = Node(Tip, acc)
        spine(n - 1, next)
    }
}

fn walk(tree: Tree, stack: Stack, acc: Int) -> Int {
    match tree {
        Node(left, right) -> do {
            let pushed = Push(right, stack)
            walk(left, pushed, acc + 1)
        },
        Tip -> match stack {
            Push(next, rest) -> walk(next, rest, acc),
            Empty -> acc,
        },
    }
}

fn main() with IO {
    print(walk(spine(3000000, Tip), Empty, 0))
}
```

The VM prints `3000000`. Natively the program exits with "native program
terminated by signal 10"; with 100,000 in place of 3,000,000 it prints
`100000`, and with 1,000,000 it crashes.

`--dump-aether=debug` shows why. `walk` is inferred `[Borrowed, Owned, Owned]`,
and the `Push(next, rest)` arm lends `next`, a field of the owned `stack`, to
the borrowed `tree`. So `stack` must outlive the call, and its drop comes after
it:

```text
let <sym> = aether_call[borrowed, owned, owned] walk(next, dup rest in rest, acc)
drop stack in <sym>
```

That call is a `bl` with the drop after it returns, so every `Tip` keeps a
frame. The `Node` arm, which lends `left` from the borrowed `tree`, is a jump.
`binarytrees_fbip.flx`'s `checkv` has the same shape in its `NodeR(right,
next)` arm.

This is the same family as KI-148 (a literal lent to a borrowed parameter) and
KI-128's `TailCaller` rule (`src/aether/borrow_infer.rs`).

**Fixed:** making the parameter owned is the only fix that keeps the call a jump: a
borrowed parameter needs a reference released after the call, whoever holds it.
`TailCaller` said a pattern variable changes nothing because its scrutinee may be
borrowed. It now counts as what it was matched out of: a field of a borrowed parameter
still changes nothing, a field of an owned parameter makes the target owned, and a
field of a value the caller made forces it. `walk` is `[Owned, Owned, Owned]`, and each
arm ends in a jump.

Across `lib/` and `benchmarks/`, 5 of about 950 signatures changed: `checkv`, and four
that pass on a field in a loop (`Flow.Http`'s `handle_parsed`, Flume's `expand`,
`try_candidates` and `drawn_rest`). The plans for binarytrees, rbtree, rbtree_del,
deriv, cfold, nqueens and qsort are unchanged, with and without `--optimize`.

`binarytrees_fbip` now runs at n=21 and prints what `binarytrees` prints, but it is
slower: 3.68 s against 2.80 s, with 69% more instructions, median of 5, and three times
the allocations at n=12. A unique `Node` is freed and a `Push` of the same size allocated
right after it, rather than reused (`Reuses: 0`). That comparison is on 0200.

`tests/parity/tail_call_passes_on_a_field_ki163.flx` covers the shapes on every way,
including the debug heap. `a_walk_passing_on_a_field_stays_a_jump_at_any_depth_ki163` runs
them at 1,000,000 natively, where a frame per turn overflows the stack. KI-148 is unchanged.

### KI-122 — Natively, the async runtime releases one of its own closures twice — FIXED 2026-10-25

**Severity:** Medium · **Area:** native runtime, async scheduler · **Verified:** 2026-11-04 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S15, the first `llvm_heap` run over `tests/parity`

Two fixtures print the right output natively but stop on the debug heap:

```
$ flux --native --debug-heap tests/parity/async_select_loser_watchers_reclaimed.flx
error[E1009]: use after free: dropping a closure that was already freed
(allocated at fiber_run_async (lib/Flow/Async.flx:72:15),
 freed at fiber_run_async (lib/Flow/Async.flx:72:15))

$ flux --native --debug-heap tests/parity/fs_async.flx
error[E1009]: use after free: dropping a closure that was already freed
(allocated at fiber_run_async_with_prim (lib/Flow/Async.flx:77:15),
 freed at fiber_run_async_with_prim (lib/Flow/Async.flx:77:15))
```

Both sites are inside the `run_async` intrinsic, with no Flux frame below
it, so the closure is one the scheduler or the C runtime made (a
continuation or a watcher), not one from the program. The first fixture
cancels the losing arms of a `select`; the second runs `Flow.Fs` calls on
the blocking pool. Simpler `run_async` programs
(`async_run_async_returns_value.flx`) run clean, so the extra release is on
those paths. On the plain heap the freed block is still readable, which is
why `llvm` passes. Both fixtures carry `skip-way: llvm_heap KI-122`.

**Fixed** by 8887475f, on 2026-10-25, though the entry stayed open until `cargo xtask
verify` reported the skipped ways passing. Bisecting 331 commits between bb717da8 and
b2a0fba2 found it. The extra release was in neither place this entry suspected:
`flux_compose_trampoline_closure_entry` (`runtime/c/effects.c`) passed
`flux_yield_extend` the array's own reference to an outer continuation, which the
context gave away and the array then released again. That commit adds a `flux_dup` first.

The `flux_dup` alone is the fix. Added to 8887475f's parent, it clears the error from
every fixture below; removed at b2a0fba2, `E1009` comes back on all of them, 3 runs out
of 3. So the debug heap still detects this, and 53c3e969, which made capture-free
closures static a day later, didn't hide it.

The two fixtures run on the heap way again. `async_capturing_action_ki122.flx` and
`async_capturing_action_on_pool_ki122.flx` join them with an action that captures a
value, so that the closure is on the heap on both `run_async` paths.

### KI-168 — A match on a value built in place ran its fields twice, never, or out of order — FIXED 2026-11-04

**Severity:** High · **Area:** Core passes · **Verified:** 2026-11-04 · **From:** investigating KI-106

```flux
fn noisy() with IO { print(1); 5 }

fn main() with IO {
    match Some(noisy()) {
        Some(x) -> print(x + x),
        _ -> print(3),
    }
}
```

The VM prints `1`, `10`. Natively this printed `1`, `1`, `10`, with or without
`--optimize`: `noisy()` ran twice. `case_of_known_constructor` and `constant_fold`
copied a known value's fields into the arm that matched, with no check that a
field was safe to copy.

| Arm | VM | Native |
|---|---|---|
| `Some(_) -> print(2)`, or `_ -> print(2)` | `1 2` | `2` |
| `Some(x) -> print(2)` | `1 2` | `2` |
| `Some(x) -> print(x + x)` | `1 10` | `1 1 10` |
| `Some(x) -> print(after(9) + x)`, where `after` prints `0` | `1 0 14` | `0 1 14` |

It was silent, and only built-in constructors reached it: `Some`, `Left`, `Right`
and `[h | t]`, whose two fields also ran in reverse order. Named `data` constructors
printed the right answer. `-g` already bound the variables it keeps, which is why it
got a bound field right, but it dropped a field under `_` like any other build.

**Fixed:** `bind_pattern` substitutes only a pure value (`is_pure`) and binds anything
else with a `let`, in field order. A field that isn't pure and that nothing binds keeps
the `case`, since these passes can't make a binder for it. Core is unchanged for
binarytrees, rbtree, rbtree_del, deriv, cfold, nqueens and qsort, with and without
`--optimize`. `tests/parity/known_constructor_effects_ki168.flx` covers the shapes on
`vm`, `llvm` and `llvm_opt`. `CACHE_EPOCH` is 132.

### KI-106 — A match on a known value skipped an arm it could not decide, so a later `_` won — FIXED 2026-11-04

**Severity:** High · **Area:** Core passes · **Verified:** 2026-11-04 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) census c1

```flux
// tests/programs/patterns/pattern_validation_happy_path.flx
let value = Some(Left(21));
let result = match value {
    Some(Left(v)) -> v + 1,
    Some(Right(v)) -> v,
    _ -> 0,
};
print(result);
```

`vm`, `vm_opt` and `llvm` print `22`, then `10` for the `Some(Right(5))` case;
`llvm_opt` prints `0` and `0`. The guarded `match Some(8)` in the same file is
right on every way.

**Re-checked 2026-11-04:** plain `--native` is affected too when the value is
written in the `match` itself. This prints `7` on the VM and `0` natively, with or
without `-O`:

```flux
fn main() with IO {
    match Some(Some(7)) {
        Some(Some(a)) -> print(a),
        _ -> print(0),
    }
}
```

With `let o = Some(Some(7))` first, only `-O` prints `0`. A tuple holding the
constructor (`match (1, Some(7))`) is right on every way.

**Cause (corrected 2026-11-04).** This entry first put the fault in native
lowering. It is in the optimizer: with every rewrite off (`FLUX_OPT_BISECT=0`)
native prints the right answer, and `--dump-core` already shows the wrong arm.
`case_of_known_constructor` and `constant_fold` each had a matcher whose `None`
meant both "this arm cannot match" and "this pattern is too complex for me", and
both moved on to the next arm on either. So any arm with a literal or a
constructor in a field was skipped, not only nested ones, and a `let` wasn't
needed: `match Some(1) { Some(1) -> 10, _ -> 20 }` printed 20 on plain `--native`.
A value reaching the match through a `let` or an inlined call took the same path
under `--optimize`.

**Fixed:** both passes use one matcher (`select_known_arm`, `core/passes/helpers.rs`)
that tells the two apart. An arm it can't decide stops the search and the `case`
stays, for lowering to match at run time. `tests/parity/known_constructor_match_ki106.flx`
covers the shapes on `vm`, `llvm` and `llvm_opt`. `CACHE_EPOCH` is 131.

### KI-167 — A temporary and a variable bound by a pattern could get the same binder id — FIXED 2026-11-04

**Severity:** High · **Area:** Core passes, Aether · **Verified:** 2026-11-04 · **From:** `cargo xtask verify v1`, the first full run with the Aether contract on in every build (KI-165)

```flux
// Shared.flx, imported by a program with a `main`
module Shared {
    public fn at(arr, idx) {
        match arr[idx] {
            Some(v) -> v,
            _ -> [],
        }
    }
}
```

`next_fresh_binder_id` looked for the highest id in the program, but
`collect_max_binder_id` walked a `Case` arm's guard and body and not its
pattern. When the highest id belonged to a pattern, as with `v` above, a later
temporary got an id already in use. Temporaries and fields then shared a binder
inside one function, which caused three different failures:

- Natively, clang stopped on the program above with `Broken module found`.
- `at`'s plan lost a release. The arm's `dup v; drop temporary` became
  `dup v#3 in v#3`, since both names were binder 3.
- A top-level `match` with a guard on a value built in place stopped with
  `E999`, as `test_match_guards_true_and_false_paths` did under the always-on
  contract. The opt-out build ran it with exit 0.

It needs the highest ids in the unit lowered to be a pattern's, so it mostly
hit small modules: a detector run on both paths over `examples`, `tests`, `lib`
and `benchmarks` found it in one example's `int_at`, like `at` above,
reported from 5 of the 1,644 files.

**Fixed:** the search counts the variables patterns bind, at any depth. The same
scan now reports none. The `E999` message also says "a top-level expression" for
a definition with no name: it had printed the placeholder symbol's text, which
is whatever was interned first (`x`, `Flow`). `CACHE_EPOCH` is 130, since an older
unit can hold one of these plans.

### KI-164 — A unique cell whose arm builds no new cell is released field by field, because Aether cannot free a cell without its fields — FIXED 2026-11-04

**Severity:** Low · **Area:** Aether, drop specialization, reuse · **Verified:** 2026-11-03 (0a8ee96a) · **From:** profiling `benchmarks/flux/binarytrees.flx` natively, where the drop walk is 34% of the run

```flux
type Tree = Node(Tree, Tree) | Tip

fn make(depth: Int) -> Tree {
    if depth <= 0 { Tip } else { Node(make(depth - 1), make(depth - 1)) }
}

// `tree` is owned: the `Tip` arm stores it.
fn nodes(tree: Tree) -> Int {
    match tree {
        Node(left, right) -> nodes(left) + nodes(right) + 1,
        Tip -> len([tree]) - 1,
    }
}

fn main() with IO {
    print(nodes(make(20)))
}
```

Both backends print `1048575`. `--dump-aether` reports `DropSpecs: 0` for
`nodes`, and its `Node` arm is the plain Perceus release:

```text
Node(left, right) ->
  dup left in
    dup right in
      drop tree in
        ... nodes(left) ... nodes(right) ...
```

That is the shape drop specialization looks for (`src/aether/drop_spec.rs`),
and it does split the arm. But its unique path keeps the cell for reuse
(`rewrite_mode`, "The cell stays for reuse"), and when that path builds no
cell to reuse, `insert_reuse_aether` puts the plain release back
(`src/aether/reuse.rs`, the `DropSpecialized` arm of `rewrite_with_ctx`): "A
unique shell has no recursive release available once its fields move". So a
unique `Node` costs two copies and a release whose walk decrements both
children, where Perceus' unique path frees the cell alone and does no
reference counting at all.

This is why a traversal cannot free a tree as it reads it. In
`binarytrees.flx`, `check_tree`'s parameter is inferred borrowed, since
nothing stores it, so `sum_trees` frees each tree afterwards with a second
full walk (`flux_drop_free_recx`): 34% of a native run at n=21, against 37%
for `check_tree` itself. Forcing that parameter owned, in a throwaway build,
made the run 24% slower (2,576 to 3,197 ms), since the copies above replace
the walk instead of removing it.

The likely fix is a release of the shell alone, without its fields, for the
unique path when it reuses nothing. With it, an owned traversal frees each
cell as it reads it, and borrow inference could then make such a parameter
owned where the caller hands over its last reference. Both are in Aether, so
they need `cargo xtask verify`. Not yet known: whether that inference change
costs programs that keep the value after the call.

**Fixed** in `src/aether/reuse.rs` (4a92d6ac, 87182396): `AetherExpr::FreeShell`
frees a cell's block without its fields, and a unique path uses it on each path
that does not reuse the cell, before any call on that path. A `Case` guard, a
call or an impure primop before the branch keeps the plain release, since past a
call a multi-shot resume may have copied the cell. Re-verified 2026-11-04 at
91814f0b: the program above reports `DropSpecs: 1` and `FreeShells: 1`, prints
`1048575` on both backends, and keeps its debug-heap counts
(`allocs=2097157 frees=2097156 live=1`, the block still live being KI-119's
tuple). `nodes` at depth 22 went from 77 to 64 ms.

binarytrees did not change (2,668 to 2,677 ms), since `check_tree` still borrows
its parameter and `sum_trees` still frees each tree with a second walk. That part,
and the inference question above, are [0200](proposals/implemented/0200_aether_consuming_clones.md).
The free itself is still a call to the runtime; 0189's status says why.

### KI-165 — Natively, a rebuild around a field's own field read it after a unique path released it — FIXED 2026-11-04

**Severity:** High (silent wrong output, or a crash) · **Area:** Aether, reuse · **Verified:** 2026-11-04 (ea4c2e06, and the same at 65b0fa5a, before 0189 F3-5) · **From:** implementing 0189 F3-5 P1-2b

```flux
type Item = Wrap(Item) | Leaf(String)

fn peel(xs: List<Item>) -> List<Item> {
    match xs {
        [h | t] -> match h {
            Wrap(x) -> [x | t],
            _ -> [Leaf("none") | t],
        },
        _ -> [],
    }
}
```

Called with a unique list, a plain native build printed freed memory as a
string (`"abc!   � �H…"`) and exited 0. The fixture below crashed with a bus
error under `parity-check`. The VM was right.

The plain-drop rewrite in `reuse_analysis` plans
`drop h in reuse xs as Cons(dup x in x, t)`. That is safe under a plain release,
because `xs` still holds `h` while `x` is read. The reuse pass then kept that
plan on the unique path of a `DropSpecialized`, where the path owns `h`'s only
reference: `drop h` frees `h` and with it `x`, and only then does `dup x` read
`x`. The contract checker reports this as `UsedAfterRelease`, but it runs only
under `--debug-heap`, `--leak-check` or `FLUX_AETHER_VERIFY=1`, so a plain build
never saw it.

**Fixed** in `src/aether/reuse.rs`: a unique path that fails
`reads_after_release` (`src/aether/verify.rs`) is not kept, and the function
keeps its plain release, which copies `h` and `t` first. The shape still reuses
its cell. `tests/parity/unique_cell_field_of_a_field_ki165.flx` and
`a_rebuild_around_a_field_of_a_field_reads_it_before_its_parent_is_released_ki165`
failed before this and pass now. A later change could keep the split by building
first (`let r = reuse … in drop h in r`); nothing plans that today.

Every build now runs the contract checker, so a plan like this one is a compile
error (`E999`) and not freed memory. That was checked by disabling the fix above: a
plain build refuses `peel`, `FLUX_AETHER_VERIFY=0` reproduces the output above, and
`--dump-aether` still prints the plan with `UsedAfterRelease` beside it.

### KI-160 — Natively, an interpolated string with more than one part leaked its pieces — FIXED 2026-11-02

**Severity:** Medium · **Area:** LLVM emission, strings · **Verified:** 2026-11-02 (3f23e523, and the same at 5ccdd74f) · **From:** re-running the native runtime roadmap's leak checks with `--leak-check`

```flux
fn size(i: Int) -> Int {
    let label = "item-#{i}"
    len(label)
}

fn main() with IO {
    print(size(3) + size(40))
}
```

```text
$ flux size.flx --native --leak-check
13
leak: 5 blocks still live at exit
  a String (16 bytes) allocated at size (size.flx:2:17)
  a String (16 bytes) allocated at size (size.flx:2:17)
  a String (16 bytes) allocated at size (size.flx:2:17)
  a String (16 bytes) allocated at size (size.flx:2:17)
  a tuple (8 bytes) allocated at <lambda size.flx:6:1> (size.flx:6:1)
```

Two strings per evaluation of `"item-#{i}"`; the tuple is KI-119's. The
same holds when the result is passed on rather than borrowed. `"#{n}"` alone,
`to_string(i)`, and an interpolation that is never used leak nothing.

`emit_interpolate` (`src/lir/emit_llvm.rs`) turns each part into a string
with `flux_to_string_value` and joins them with `flux_string_concat`, which
only borrows its arguments (it counts once more an argument it returns as it
is). Only the final string is owned by anyone; the part strings and the
intermediate joins are never released. A program that interpolates in a loop
leaks without bound: `tests/parity/collection_alloc_recycle.flx` ends with
111,000 blocks live and `benchmarks/flux/binarytrees_smoke.flx` with 37, all
from interpolations. Likely fix: drop each part string and each intermediate
join once the next concat has copied it.

**Fixed** in `emit_interpolate`: after each join, the join before it and
the part's string are dropped, so only the result has an owner. The runtime
had the same fault one level down: `flux_to_string` and
`flux_to_string_value` built a string for each element of a list, array,
tuple or constructor part and never released it; they now drop it once it
is copied. `tests/debug/heap/interpolated_parts.flx` leaked 580 blocks and
now leaks none. The program above leaks only KI-119's tuple,
`collection_alloc_recycle.flx` none, and `binarytrees_smoke.flx` only the
tuple. Heap parity's leaked blocks fell from 111,433 to 399.

### KI-156 — `&&` and `||` evaluated their right side before testing the left — FIXED 2026-10-31

**Severity:** High · **Area:** Core lowering, both backends · **Verified fixed:** 2026-10-31, by the parity fixture below on both ways · **From:** the GHC backend comparison, while profiling nqueens

Core lowered `a && b` to `CorePrimOp::And` with both operands lowered first
(`src/core/lower_ast/expression.rs`), so the right side always ran before
the left one was tested. `||` did the same with `Or`. The backends did branch
on the left value afterwards, but by then the right side had already run.

- A recursive right side never stopped: `n > 0 && down(n - 1)` overflows the
  stack (E1009 on the VM, a crash natively).
- A guarded division divided by zero: `n != 0 && 10 / n > 1`.
- Natively, an effectful right side ran when it should have been skipped:
  `is_pos(0) && boom()` printed boom's output. The VM's CFG called `boom()`
  too, yet its output didn't appear, so the backends also disagreed.
- With a literal on the left (`false && boom()`), the algebraic pass folds
  the whole expression away, which hid the problem in small examples.

It was also slow. nqueens' `safe` walked the whole list on every call, and
rewriting its `&&` as `if` makes native nqueens 2.3× faster.

Fix: Core lowers `a && b` to the same `case` as `if a then b else false`,
and `a || b` to `if a then true else b`, so the right side is only reached
in the branch that needs it, and a recursive call there is a tail call.
`CACHE_EPOCH` went to 128 so cached modules are rebuilt.

Test: `tests/parity/arith_short_circuit_ki156.flx` failed on both ways
before the fix (E1009 on the VM, signal 10 natively) and passes on both
after it.

### KI-141 — A test's port could be taken between `free_port()` and the bind — FIXED 2026-10-29

**Severity:** Medium · **Area:** tests, networking · **Verified fixed:** 2026-10-29, by reading the code and a test of the range; neither failure was reproduced locally · **From:** a one-off failure of `vm_http_server::shutdown_now_cancels_active_connection` in a full `cargo test-all`

`free_port()` (`tests/support/scratch.rs`) bound port 0, read the port the
OS chose, and closed the listener. The test's Flux program bound that port
later. In between, any other process could take it, including the local end
of another test's outgoing connection, since those also come from the OS's
ephemeral range. The program then failed at once (address in use), or the
client connected to someone else's server.

41 calls in `tests/` use it: the HTTP and TCP tests on the VM and natively,
and replay.

The failure that led here took 0.46 s and passed on every rerun, which fits
this race; its output was not kept. The same test's timing race (fixed sleeps
instead of ordering) was fixed in 5237f48c, and the other tests in
`vm_http_server.rs` in the commit after it.

On 2026-10-29 Windows CI hung in
`vm_http_server::shutdown_drains_active_connection` for over 20 minutes,
until the job timed out. A client that reaches a listener that never answers
waits in `Tcp.read` forever. The test passed 30 runs in a row locally, and
alongside every other network test. Before the fix below, these went in to
contain it, and they stay:
- the network tests run one at a time, in nextest's `network` group, so they
  no longer take each other's ports;
- the VM network tests stop their program after 60 s and say so;
- nextest kills any test after five minutes (`terminate-after`), so a hang
  fails the run instead of stalling it.

**The fix.** `free_port()` picks from 20000–29999, below every OS's
ephemeral range (Linux from 32768, Windows and macOS from 49152), so no
outgoing connection can take its port. Each process starts at its own offset,
since nextest runs each test in its own process, and ports that do not bind
are skipped. Only an unrelated service on the machine could still take one.

Test: `free_port_is_outside_the_ephemeral_range` in
`tests/vm_runtime/vm_tcp_echo.rs`.

A program still cannot ask the OS for a port and learn which it got:
`Tcp.listen` and `serve_config` with port 0 bind, but nothing reports the
port. Adding that is a new primop on both backends and a new replay record;
the tests no longer need it.

### KI-136 — On Linux, lldb lost the frames a `resume` runs on top of — FIXED 2026-10-29

**Severity:** Medium · **Area:** native debugging, native runtime, CI · **Verified fixed:** 2026-10-29 · **From:** the CI run of the verification-toolkit PR

Three debugger tests failed on Linux and passed on macOS and Windows:

- `native_debug_tests::stepping_across_a_perform_follows_the_handler`
- `parity_debug_tests::the_vm_and_native_debuggers_agree` (the `effect_steps`
  and `effect_yield` fixtures)
- `dap_tests::native_handler_arms_show_the_frames_they_suspended`

In each, the program was stopped in a continuation that a handler's `resume`
was running, and `flux bt` showed `decide` alone, where the VM shows
`decide`, `twice`, `<handler Flip.flip>` and `main`.

**The cause.** lldb's raw backtrace went on past the continuation, through
`flux_call_closure` and `flux_call_closure_c`, and stopped at
`flux_compose_trampoline.closure_entry`. GCC at `-O2` moves a function's cold
blocks to a separate `.cold` part (`-freorder-blocks-and-partition`).
`flux_yield_prompt` had one, laid out just after the trampoline, so its DWARF
ranges were `[flux_yield_prompt, …)` and `[flux_yield_prompt.cold, …)` with the
trampoline between them. lldb-18 takes a function to span from the start of its
first range to the end of its last, so it took `flux_yield_prompt` to contain
the trampoline.

Once lldb had unwound through `flux_yield_prompt`, which `flux step` does on its
way into the handler, it kept that function's unwind rules for every address in
the span. In the trampoline it found no call-site plan for the pc and used
`flux_yield_prompt`'s rows instead. On Ubuntu 24.04 (GCC 13.3, lldb 18.1.3)
that row was an epilogue's, CFA=rsp+8, and the walk read `0x7` as the return
address. A fresh `bt` at the same pc, with no step before it, reached the
trampoline first and showed all 20 frames.

How much a build showed depended on the layout. Building the runtime with
`-fno-omit-frame-pointer` made the three tests pass on GCC 15.2 only because
the row lldb borrowed there happened to be CFA=rbp+16, which is right for any
frame with a frame pointer. CI still failed. clang does not split functions by
default, and on Windows the runtime unwinds with `.pdata`, so macOS and Windows
passed.

**The fix.** When the runtime's C compiler is GCC, the runtime is built with
`-fno-reorder-blocks-and-partition` (`ensure_runtime_lib`,
`src/llvm/pipeline.rs`), so no runtime function has a part away from it.
clang rejects the flag and does not need it, so `cc_is_clang` keeps it from
clang, by the compiler's name or its `--version`. The frame-pointer flag was
removed.

**What it does not cover:**
- Checked on x86_64: Ubuntu 24.04 in Docker (GCC 13.3, lldb 18.1.3), where the
  `debug` and `dap_tests` suites pass, and Ubuntu with GCC 15.2 and lldb 18.1.8.
  Not checked on arm64 Linux, where the same tests failed too.
- CI still runs Linux on `ubuntu-24.04` (`ci.yml`).

### KI-053 — `--dump-core` and the other whole-program dumps report types from the wrong module — FIXED 2026-10-29

**Severity:** Medium · **Area:** driver, diagnostics tooling · **Verified fixed:** 2026-10-29 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

Every dump flag that needs a whole-program view — `--dump-core`, `--dump-aether`,
`--dump-cfg`, `--dump-lir`, `--emit-llvm`, `--trace-aether` — concatenates the
modules into one `Program`:

```rust
// src/driver/pipeline/program.rs
fn merge_programs<'a>(programs: impl IntoIterator<Item = &'a Program>) -> Program
```

Each file is parsed by its own `Parser`, and every `ExprIdGen` starts at 1
([`src/syntax/expression.rs`](../src/syntax/expression.rs)), while inferred types
are keyed on that bare number with no module component:

```rust
// src/ast/type_infer/mod.rs
expr_types: HashMap<ExprId, InferType>,
```

So the merged view asks one flat map about ids that several modules each
allocated from 1. Measured on `import Flow.Json` plus a four-line entry file:
each module internally clean, the merge holding **2616 expressions across 987
distinct ids**, with `ExprId(1)` appearing 13 times.

The dumps therefore show expressions annotated with another module's types, and
lowering decisions taken from them — a dumped call can resolve to an instance
the compiler would never pick. Normal compilation is unaffected: modules are
compiled one at a time and `hm_expr_types` is replaced per module, never merged.

**Why this matters more than a cosmetic dump bug.** KI-051's recorded diagnosis
was derived from one of these dumps and was wrong as a result, which cost two
attempts. Any diagnosis that quotes a multi-module dump is unsound.

**A worked example, visible in the checked-in snapshots (2026-09-01).** Once
Stage 7 gave `Eq` a contextual instance over `List`, `--dump-core` began showing
`Flow.Array.contains` — which is generic over `a: Eq` and must dispatch through
its dictionary — statically resolved to the `List` instance:

```
letrec contains =
λ__dict_Eq, arr, x.
    let %t = (λv. __tc_Eq_List<a>_eq(__dict_Eq, v, x))   // wrong instance
    any(arr, %t)
```

The correct lowering, which `Flow.List.contains` still shows in the same dump,
projects the method out of the dictionary (`__dict_Eq.0`). If the dumped form
were what ran, `contains(#[1, 2, 3], 9)` would answer `true`, since an `Int`
matches neither list arm and the fallthrough returns `true`.

It answers `false` — on the VM and natively, with caches cleared. The compiled
program is correct; only the merged view is wrong. The `tests/snapshots/aether/`
files therefore contain a call that no compiled program makes, which is worth
knowing before reading one as evidence.

**The fix.** Each module is shifted past the expression ids of the ones
merged before it. `e052f219` did that in `merge_programs`
(`src/driver/pipeline/program.rs`), which the dumps use. `--emit-llvm` and
`--native --trace-aether` had their own merge, which did not shift, and
once lowering began checking that a site's evidence was raised by that site,
`--emit-llvm` stopped with an internal error on every program. They now use
`merge_programs` too.

The `tests/snapshots/aether/` caveat above no longer holds: `Flow.Array.contains`
projects the method out of its dictionary there.

Test: `emit_llvm_prints_ir_for_a_program_that_imports_the_prelude` in
`tests/native_llvm/llvm_codegen.rs`.

### KI-135 — A handle's value was wrong when its body did work of its own in the handle's frame — FIXED 2026-10-28

**Severity:** High · **Area:** effects, native backend, VM · **Verified fixed:** 2026-10-28 · **From:** KI-133

Filed as "natively, a panic in a handler clause is caught, then reported again
at exit":

```flux
import Flow.Assert exposing (try_catch)

effect Ask { ask : (Int) -> Int }

fn explode(n) -> Int { if n >= 0 { panic("boom") } else { n } }

fn main() with IO {
    let caught = try_catch(\() -> perform Ask.ask(1) handle Ask { ask(resume, x) -> explode(x) })
    print("caught")
    print("after")
}
```

The panic was not reported twice: natively the clause never ran inside the
`try_catch` at all. The real fault was wider, and on both backends. A
`handle` whose clauses are not tail-resumptive delimits the computation by
the frame it runs in: a perform captures the frames above that frame, and the
clause's value comes back to it. Work the body did in that frame itself was
outside the delimited part:

- Natively a perform there returned its yield past the handle's own prompt,
  which sat after the perform in the same function. An outer prompt found the
  yield and ran the clause: inside `try_catch`, after the try had returned,
  so nothing caught the panic. A clause that does not resume gave its value
  to the wrong frame (`<yield>` printed, or nothing).
- On the VM the clause's value came back to where the handle's frame had
  stopped. With the perform in that frame, `OpPerform` ran again with the
  clause's value as its argument, forever; after a call, the rest of the body
  ran again with it (`ask_one() + 1 handle Ask { ask(resume, x) -> x + 100 }`
  gave 102, not 101).
- Natively, `resume(x) * 2` in a clause of that last handle gave 2, not 4.

**The fix.** As Koka defines `handle`, the body is an action the prompt
calls, and the handle's frame does nothing else. Natively a Core pass after
`evidence_pass` (`handle_body_frames`, `src/core/passes/handle_frame.rs`)
rewrites such a body to `(λ. body)()`; the VM's compiler, which compiles
functions with a `handle` from the AST, does the same
(`compile_handle_action`). Tail-resumptive handles, a body that is one call,
one that cannot perform, and one with a `return` keep their body. The action
is compiler-made: debuggers fold its frame into the function it is in.

Tests: `tests/parity/effect_clause_panic_caught.flx` (the KI's program) and
`tests/parity/effect_abort_clause_direct_perform.flx` (five shapes; the VM
hung on it and native printed wrong values).

### KI-134 — Natively, an effect context snapshot shared values between threads uncounted — FIXED 2026-10-28

**Severity:** High · **Area:** native runtime, async scheduler, effects · **Verified fixed:** 2026-10-28 · **From:** `cargo xtask sanitize --thread`

```
$ FLUX_RT_SANITIZE=thread flux --native tests/parity/async_observable_ordering.flx
WARNING: ThreadSanitizer: data race
  Atomic read of size 4 by thread T20:
    #0 flux_drop rc.c:740
    #1 flux_effect_context_release effects.c:168
    #2 ...async::native_abi::execute_fiber
  Previous write of size 4 by main thread:
    #0 flux_drop rc.c:745
    #1 flux_effect_context_release effects.c:168
    #2 ...async::native_abi::execute_fiber
    #3 flux_main async_observable_ordering.flx:50
```

`flux_effect_context_capture` (`runtime/c/effects.c`) copied the thread's
effect context into a snapshot and took a reference to each field with
`flux_dup`, which counts thread-locally. The scheduler captures a snapshot
when it spawns a fiber and when one suspends, then restores and releases it
on whichever worker runs the fiber: a child goes to another worker, and idle
workers steal. So two threads changed the same plain count, and an update
could be lost: a double free or a leak. Everything else the scheduler hands
across threads (closures, continuations, results) is promoted to shared
counting first; the snapshot's fields never were. TSan saw it in about 1 run
in 3 (9 of 30 on 2026-10-28).

**The fix.** Capture promotes each field (`flux_rc_promote`) before taking
its reference. 30 TSan runs of the fixture: 0 races.

**The check.** Under `--debug-heap`, a snapshot remembers the thread that
captured it, and restoring or releasing it on another thread while a field
is still counted by one thread stops the program (E1009). It found this on
every run with `FLUX_WORKERS=2`.

Test: `native_debug_heap_tests::effects::an_effect_context_crossing_threads_is_shared_ki134`.

### KI-143 — A duplicate instance also reported a duplicate internal name, with no location — FIXED 2026-10-28

**Severity:** Low · **Area:** diagnostics, type classes · **Verified fixed:** 2026-10-28 · **From:** moving `tests/programs/compiler_errors` to `//~` annotations (proposal 0191)

```flux
class Sizeable<a> {
    fn size(x: a) -> Int
}

instance Sizeable<Int> {
    fn size(x) { x }
}

instance Sizeable<Int> {
    fn size(x) { x + 1 }
}

fn main() {
    42
}
```

The CLI reported the right error, E443 "Duplicate instance for
`Sizeable<Int>`" at the second instance, and then
`error[E001]: Duplicate binding: '__tc_Sizeable_Int_size' is already
defined` at 0:1. That names a function the compiler generates for the
instance's method, which the user never wrote, and points at line 0.

Collection rejects the second instance, so only the first is collected. But
method generation (`src/types/class_dispatch.rs`) found each declaration's
collected instance by class and head type, so the second declaration matched
the first one's and defined its methods again.

**The fix.** Each collected instance is matched to one declaration only. The
duplicate then finds none, and is treated like any declaration collection
rejected: its methods are not generated.

Test: `compiler_rules_tests::modules_and_matches::a_duplicate_instance_reports_no_duplicate_internal_name_ki143`.

### KI-142 — An error inside a lambda reported a false duplicate name in a later function — FIXED 2026-10-28

**Severity:** Medium · **Area:** compiler, diagnostics · **Verified fixed:** 2026-10-28 · **From:** rewriting the HTTP server tests (KI-141)

```flux
fn apply(f: () -> Int) -> Int { f() }

fn first(x) {
    apply(fn() { print(x); 1 })
}

fn second() -> Int {
    let x = 2
    fn inner() -> Int { x }
    inner()
}
```

The lambda in `first` is an error (E400: it prints where a pure function is
expected). The CLI reported instead `error[E001]: Duplicate binding: 'x' is
already defined` at `second`'s `let x`, "first defined here" at 0:1, and hid
the E400 behind it. So it named a problem that wasn't there and hid the one
that was.

`compile_function_literal` opened the lambda's scope, then returned on the
body's error without closing it. The enclosing function's own cleanup then
closed the lambda's scope instead of its own, so `first`'s parameters
(defined without a span, hence 0:1) stayed visible to later functions.
`compile_expression_in_synthetic_frame` had the same early return.

**The fix.** Both close their scope before returning the error.

**Not covered:** match arms open block scopes and can also return before
closing them (`compile_match_expression` in `src/compiler/expression.rs`). No program
was found that reaches that path with an error; type inference catches the
arm errors tried first.

Test: `compiler_rules_tests::modules_and_matches::an_error_inside_a_lambda_does_not_leak_its_parameters_ki142`.

### KI-140 — The CLI hid a specific effect-row error behind a generic E300 — FIXED 2026-10-28

**Severity:** Low · **Area:** diagnostics, effect rows · **Verified fixed:** 2026-10-28 · **From:** KI-137

```flux
fn run_filtered(f: (() -> Int with IO - Console)) -> Int with IO - Console { f() }

fn io_console_work() -> Int with IO, Console { 1 }

fn main() with IO { run_filtered(io_console_work) }
```

The effect-row check found the real problem, E421 "I cannot subtract effect
`Console`", but the CLI showed only an E300 parameter mismatch, with a type
the program never wrote: `() -> Unit with …` for a function returning `Int`.

- **The type.** Unification reports a row mismatch by wrapping each row in a
  made-up `() -> Unit with row` (`UnifyError::effect_row_mismatch`), and the
  function-parameter wrap kept those instead of the parameter types.
- **The hidden error.** That E300 counted as a type error, and the CLI's
  stage filter hides every effect-phase error when a type error exists.

**The fix.** A row mismatch is flagged on `UnifyError`, and a parameter
mismatch caused by one reports the real parameter types. Its E300 is tagged
with the effect phase, so it no longer hides the effect-row check; the
aggregator drops it when an E419–E422 covers the same call
(`prefer_effect_row_errors`). Where no effect-row error applies, the E300
stays, with the real types (`type_system/failing/45`, `201`).

Tests: `test_runner_cli::examples_manifest::*_ki140`; the fixtures are now
`195_…_e421`, `198_…_e422`, `199_…_e422` and
`row_effects/invalid_row_subtract_e421`, `unsatisfied_row_subset_e422`.

### KI-137 — Twenty failing fixtures were named for an error code the CLI does not report — FIXED 2026-10-28

**Severity:** Low · **Area:** diagnostics, test fixtures · **Verified fixed:** 2026-10-28, by `cargo xtask tidy` · **From:** the test-suite review

In 20 fixtures under `examples/`, the error code in the file name differed
from the one the `expect-error:` header pinned and the CLI printed. A 21st,
`row_effects/unhandled_root_effect_e406.flx`, reported no error at all.

**The fix.** Each fixture now carries the code it reports, or reports the
code it is named for:

| Was named for | Now | Fixtures |
|---|---|---|
| E421, E422 | `_e300` | `type_system/failing/195`, `198`, `199`; `row_effects/invalid_row_subtract`, `unsatisfied_row_subset`. Since KI-140 they report E421/E422 and are named for them |
| E420 | `_e304` | `type_system/failing/197`; `row_effects/unresolved_row_subtract_multi` |
| E1004 | `_e300` | `type_system/failing/185`–`188`, `190`: the mismatch is caught at compile time |
| E425 | `_e004` | `type_system/failing/154`, `155`, `156`, `162`, `168`, without `strict` in the name; `compiler_rules_tests` covers the strict E425 in process |
| E303 | `_e423` | `compiler_errors/invalid_type_annotation` |
| E304 | `_e034` | `compiler_errors/invalid_effect_row` |
| E405 | still `_e405` | `row_effects/unknown_handled_effect` now handles an undeclared effect, so it reports E405; before, it handled `Console` and got E402 |
| E406 | `root_effect_declared_ok` | `row_effects/`: a passing companion fixture |

`cargo xtask tidy` now fails when a fixture's name ends in an error code that
no `// expect-error:` line lists.

### KI-139 — A failing `assert_eq` reported an unhandled Console effect instead of its message — FIXED 2026-10-28

**Severity:** Medium · **Area:** effects, default handlers · **Verified fixed:** 2026-10-28, VM and native · **From:** checking `docs/guide/08_testing.md` against the runner

```flux
fn test_fails() {
    assert_eq(1 + 1, 3)
}
```

`flux --test` reported `unhandled effect: Console (no matching handle
block)` for this test instead of `ASSERTION FAILED: assert_eq`, the two
values and the panic. A `main` that declares no effects failed the same way,
and so did native code (`flux_perform_direct: unhandled effect`). The run
still failed; only the reason was lost.

`main` and `test_*` may leave Console, FileSystem, Stdin, Env, Process and
Clock undeclared. The compiler wraps their bodies in default handlers for the
ones they use (`src/ast/route_effectful_primops.rs`, proposal 0165), but it
found those by scanning the body, and knew a callee's effects only for
functions declared in the same file. `assert_eq` comes from `Flow.Assert`
through the prelude, so the scan saw no Console and added no handler. Type
checking accepted the call from the inferred effects, so the program compiled
and failed when `assert_eq` printed.

**The fix.** The pass also takes the default effects that functions of
already-compiled modules declare, from the compiler's module contracts. A
local function of the same name still wins. This also covers the Flow.Debug
wrappers, which the pass had recognised by name for the same reason.

**What it does not cover:** a call through a function value, or a
qualified call such as `T.eq(...)`. A qualified call to an imported
effectful function is already rejected at compile time unless the caller
declares the effect.

Tests: `test_runner_cli::test_mode::*_ki139`, on the VM, natively, and for
`main`.

### KI-133 — Natively, a caught panic leaked what a `handle` it skipped built — FIXED 2026-10-27

**Severity:** Low · **Area:** native runtime, effects, LLVM emission · **Verified fixed:** 2026-10-27 · **From:** KI-126

```flux
effect Ask { ask : (Int) -> Int }

fn asked(n) -> Int with Ask {
    perform Ask.ask(n) + explode(n)
}

fn attempt(n) -> Int {
    let caught = try_catch(\() -> asked(n) handle Ask { ask(resume, x) -> resume(x + 1) })
    1
}
```

Each caught panic left blocks live under `--native --debug-heap`, one per
`handle` it skipped plus the clause's `resume` closure. Two things held them,
and a panic skipped the release of both:
- The frame that runs a `handle` owns the evidence vector it inserted until
  the handle's prompt takes it over. That vector is a temporary of the
  lowering, not a binder Aether tracks, so no landing pad released it.
- `flux_yield_prompt` holds the clause's `resume`, its argument and its state
  while the clause runs, and the handle's evidence after that. It released
  them only after the clause returned.

**The fix.**
- `HeldAcross` gets `scoped`: the evidence of each `handle` around a call.
  The call's landing pad releases it along with `owned`. A yield ignores it,
  since the continuation copies the rest of the handle along with it.
- A `handle` inside another names the outer handles' evidence after its
  prompt's own arguments, and lowering ends the block there. The emitter
  makes that prompt an `invoke` with a landing pad that releases them.
- `flux_yield_prompt` keeps those references in locals with a `cleanup`
  attribute, which runs at the end of their scope, and when unwinding past
  them. The runtime is built with `-fexceptions` on POSIX so that it does.
  Windows keeps the explicit releases.

**What it does not cover:**
- Windows, as for KI-126.
- A `panic` called directly in a handle's body, not through a call: that is
  a primop with no landing pad, as in KI-126.

Test: `a_caught_panic_releases_what_a_skipped_handle_built` in
`tests/debug/native_debug_heap_tests/` (a panic in the handle's
body, inside `resume`, and under two handles, none leaving a block per
turn).

### KI-126 — Natively, a caught panic leaked what the frames it skipped held — FIXED 2026-10-27

**Severity:** Low · **Area:** native runtime, panics, LLVM emission · **Verified fixed:** 2026-10-27 · **From:** the Perceus audit, R7 and C1

```flux
fn numbers(n) { [n, n + 1, n + 2] }

fn explode(n) -> Int { if n >= 0 { panic("boom") } else { n } }

fn boom(n) -> Int {
    let xs = numbers(n)
    let r = explode(n)
    r + len(xs)
}

fn attempt(n) -> Int {
    let caught = try_catch(\() -> boom(n))
    1
}
```

Each call of `attempt` left the three cells of `xs` live under
`--native --debug-heap`: a panic `longjmp`ed straight to its catch point,
past every release still to come in the frames between.

**The fix.** A caught panic unwinds instead.
- A call across which a frame holds references is an LLVM `invoke`. Its
  landing pad releases them, once per reference, and goes on unwinding.
  Aether already records what a frame holds after each call
  (`owned_after`, `src/aether/held.rs`), for yields.
- Flux functions, and the declarations a Flux call reaches, are no longer
  `nounwind`. A function with an `invoke` has `__gcc_personality_v0` as its
  personality.
- `flux_panic_unhooked` raises `_Unwind_ForcedUnwind` when a try is active.
  It stops at the first frame above the try's `jmp_buf` and jumps there. The
  runtime is built with `-funwind-tables`.
- `panic` and `fiber_fail` take their argument (`CorePrimOp::takes_arg`).
  The catch point holds the payload, and a frame that lent it, such as one
  calling `Flow.Async.fail`, releases its own reference as it unwinds.

**What it does not cover:**
- Windows, which catches a panic with SEH and keeps its frames `nounwind`.
- What the frame that calls `panic` itself holds: that call is a primop,
  not a call with a landing pad.
- What a skipped `handle` built, which KI-133 covers now.

Test: `a_caught_panic_releases_what_the_frames_it_skipped_held` in
`tests/debug/native_debug_heap_tests/` (one frame and two frames
holding a list, none leaving a block per turn).

### KI-132 — Natively, a chain of calls that can suspend grew the program exponentially — FIXED 2026-10-27

**Severity:** Medium · **Area:** LIR, continuation splitting · **Verified fixed:** 2026-10-27 · **From:** KI-130

```flux
import Flow.Fs exposing (create_dir_all)
import Flow.Result as Result

fn main() with IO {
    print(to_string(Result.is_ok(create_dir_all("target/x"))))
    print(to_string(Result.is_ok(create_dir_all("target/x"))))
    // ... 16 times in all
}
```

A native build of 16 such lines took 155 seconds, and 12 took 10. The
example `examples/guide/stdlib_os_pipelines.flx` stopped building at
all: clang ran out of source locations in an IR file of about 2 GB.

**The cause.** For each call that can suspend (here any `Flow.Fs`
function), `src/lir/cont_split.rs` makes a continuation: a copy of the
blocks after the call. It then split each copy again, so every later call
in the copy got a continuation of its own. A chain of n calls made about
2^n functions. Calls through a module alias reached this only from KI-130
on, because before that they went through a closure, which is not split.

**The fix.** A continuation's copy of a call has the same blocks after
it, the same variables live and the same plan as the call it copies, so
it shares that call's continuation. The pass keys each call site by the
function it started with and the block there, and a copy's call site is
pointed at the continuation already made for it. A chain of n calls now
makes n continuations. The 16 lines build in 7 seconds.

Test: `a_chain_of_suspending_calls_makes_one_continuation_per_call` in
`src/lir/cont_split.rs` (10 calls make 10 continuations, not 1023, and
the first continuation's copy of call 2 uses call 2's continuation).

### KI-131 — Natively, a failed file operation's error freed the path it held twice — FIXED 2026-10-27

**Severity:** High · **Area:** native runtime, file system · **Verified fixed:** 2026-10-27 · **From:** KI-130

```flux
import Flow.Fs exposing (remove_file)

fn main() with IO {
    match remove_file("target/absent.txt") {
        Ok(_) -> println("ok"),
        Err(_) -> println("err"),
    }
}
```

On the debug heap this stopped with "use after free: dropping a String
that was already freed". Without it, the path was freed twice. Every
failing `Flow.Fs` operation, `Flow.Process.run` and `Flow.Env.cwd` builds
its `IoError` through `flux_io_fail` (`runtime/c/flux_rt.c`), and
`Flow.Fs.read_file` through the `FLUX_TRY_READ_FAIL` macro in
`flux_try_read_file_sync`. Both put the path they were lent into the error
without counting it. The caller
released the path after the call, and the error released it again.

Calls through a module alias (`Fs.remove_file`) hid this until KI-130:
they gave the path away instead of lending it, so the error held the
caller's only reference.

**The fix.** `flux_io_fail` and `FLUX_TRY_READ_FAIL` count the path they
store. `flux_env_cwd`, the one caller that builds its own path (`""`),
releases it after the call.

Test: `a_failed_file_operation_counts_the_path_its_error_holds` in
`tests/debug/native_debug_heap_tests/` (`remove_file`, `rename`,
`write_file`, `remove_dir_all` and `read_file` on missing paths, run to
the end with nothing left live).

### KI-130 — A call through a module alias was not seen as the call it is, and leaked natively — FIXED 2026-10-26

**Severity:** Medium · **Area:** Core ANF, Aether, LIR lowering · **Verified fixed:** 2026-10-26 · **From:** KI-124

```flux
import Flow.Map as Map

fn turn(n) {
    Map.size(Map.set(Map.set({}, "a", [n]), "b", [n + 1]))
}
```

Natively, a call through a module alias leaked what it was given when the
function only borrows it: 3 blocks per `Array.push`, 3 per `Map.get`, and
6 for the two `Map.set`s above. The same calls through names imported with
`exposing` leaked nothing.

**The cause.** ANF made every callee that is not a variable into a
temporary, so `Map.set(m, k, v)` became `let t = Map.set; t(m, k, v)`.
Aether then saw a call to an unknown function and gave it every argument.
The backend called the module's own `set`, which only borrows its
arguments, so nothing released them. A function that takes its arguments,
like `List.reverse`, was right by chance.

**The fix.**
- ANF leaves `Module.member` as the callee (`is_module_member`). Aether
  then finds the member's signature in the registry built from the
  imported module (`by_member_access`), and the backend calls the member
  directly.
- In `src/lir/lower.rs`, a member-access callee is no longer matched to a
  primop by its bare name, and is no longer looked up as an external
  symbol by its bare name. Either could pick another module's function of
  that name. Anything that is not a member of an imported module is
  lowered as a value, as when it was a temporary.
- `src/lir/emit_llvm.rs` sanitizes a direct external callee's symbol, as
  definitions are named. A class method's name holds a type (`List<a>`).

Test: `a_call_through_a_module_alias_releases_its_arguments` in
`tests/debug/native_debug_heap_tests/` (`Array.push`, `Map.set`,
`Map.get`, and `List.reverse` as a control, none leaving a block per
turn).

### KI-124 — Natively, a map's release freed its root and nothing under it — FIXED 2026-10-26

**Severity:** Low · **Area:** native runtime, maps, Aether · **Verified fixed:** 2026-10-26 · **From:** [0189](proposals/0189_aether_owned_moves.md) F3-1

```flux
fn turn(n) {
    size(set(set({}, "a", [n]), "b", [n + 1]))
}
```

Natively, every map a program built stayed live: its nodes, keys and
values. Sharing a map across threads stopped at its root, so tasks reading
a shared map's values updated their counts without atomics, which
ThreadSanitizer reports as a data race.

**The cause.** The C map (`runtime/c/hamt.c`) could not be counted:
- A branch held its children by value, copied in with `memcpy`, so every
  node built and then copied in was a block nothing pointed to.
- Maps made from one another shared nodes without counting them.
- A delete that collapsed a branch returned a pointer into the middle of
  a block.
- Nodes had no type tag, and `flux_is_hamt` guessed from their first
  words.

Aether kept all of this safe by never releasing a map. It took the result
of `HamtSet`, `HamtDelete` and `HamtMerge` for a possible view of the map
and values it was given. So it released neither, and it copied the result
once more. A map literal also kept one count too many of each key and
value it was given, and the C helpers that build a map step by step
(merge, JSON objects, HTTP headers) never released the maps in between.

**The fix.**
- A map node is a counted block (`FLUX_OBJ_MAP`) whose fields are tagged
  values: a branch's child nodes, or a leaf's or a collision's keys and
  values.
- `rc.c` counts a node's fields in the payload, as it does an array's, so
  the drop and promotion walks handle maps like any other block.
- An update copies the path it changes and takes its own reference to
  everything it shares.
- Aether counts the map operations' results as fresh.
- A map literal releases each map it builds on the way, and its keys and
  values once they are stored. The C helpers release theirs too.

Tests: `a_map_releases_its_nodes_keys_and_values` in
`tests/debug/native_debug_heap_tests/` (built, literal, shared,
deleted, merged, and a map of 100 keys, none leaving a block per turn),
and `tests/parity/task_shared_map.flx`, which
`cargo xtask sanitize --thread` checks for the race. The test imports the
map functions by name, because of KI-130 (since fixed).

### KI-123 — Natively, an array released and promoted at most its first 255 elements — FIXED 2026-10-26

**Severity:** Low · **Area:** native runtime, arrays · **Verified fixed:** 2026-10-26 · **From:** [0189](proposals/0189_aether_owned_moves.md) F3-1

An array of 256 lists, released natively, left the last list live; an array
of 70000 left 69745. Sharing an array across threads stopped at the same
element: past the 255th, `flux_rc_promote` left the single-thread count in
place, and three tasks reading element 299 of a shared array of 300 lists
stopped under ThreadSanitizer with a data race in `flux_dup`.

**The cause.** The block header counts the children to release and promote
in one byte, `scan_fsize`, and `alloc_array` (`runtime/c/array.c`) capped it
at 255. Behind that cap was a second limit: the stackless drop in
`runtime/c/rc.c` kept its place in a block in the header's 16-bit
`_reserved`, so an array past 65535 elements would have wrapped. Arrays are
the only blocks this reaches: constructors, tuples and closures with more
than 255 fields are rejected at compile time (E087).

**The fix.** `rc.c` counts an array's children by its `len` (`scan_count`),
and the drop keeps its place in an array's unused 32-bit `_pad2` word
(`save_progress`, `load_progress`). `alloc_array` no longer sets
`scan_fsize`.

Tests: `an_array_releases_every_element` in
`tests/debug/native_debug_heap_tests/` (an array of 70000 lists
leaves what an array of one leaves), and
`tests/parity/task_shared_wide_array.flx`, which
`cargo xtask sanitize --thread` checks for the race.

### KI-129 — Natively, a value was never released when a result computed from it was given away — FIXED 2026-10-26

**Severity:** Medium · **Area:** Aether, drop insertion · **Verified fixed:** 2026-10-26 · **From:** KI-128, the stress fixture's leak

```flux
fn go(n) with IO {
    let xs = numbers(n)
    print(len(keep(xs)))
    print(sum(xs))
}
```

`xs` was never released: Aether gave `go` no Drop of it at all. The same
happened when the result of `len(keep(xs))` went into a list, a `Some` or
a tuple. It didn't happen when the result was wrapped (`1 + …`, `show(…)`)
or bound with `let` first. A string built from the value with `+` and
`to_string` and then copied into a tuple did the same, and the string was
never released either. `tests/parity/task_shared_stress.flx` has both
shapes in `main`, which is why it left 53 blocks at exit.

**The cause.** Before releasing what the value is computed from, the
release walker in `src/aether/insert.rs` copies a value that might point
into it: `len(keep(xs))` becomes a block ending in `dup l in drop k in l`.
`alias_of` didn't see that copy, so it took the block's unnamed temporary
for a possible view of `xs`. A `let`-bound `Int` has an unboxed rep and was
skipped, which is why the `let` form was fine. Given away owned, the
temporary went into `owned_unknown`, and `aliases_owned_unknown` then
stopped every release of `xs`. A string built with `Add` or `ToString` was
taken for a view in the same way, and as it wasn't counted as fresh it was
never an owner, so nothing released it.

**The fix.**
- `alias_of` skips a result its block already copied (`counted_result`).
- `Add`, `Concat`, `StringConcat` and `ToString` count as fresh:
  `flux_string_concat` and `flux_to_string` always hand out a new string
  or a counted argument, and `Add` on numbers returns a number.

Tests: `a_value_copied_into_a_temporary_given_away_is_released` in
`tests/debug/native_debug_heap_tests/` (a list cell, a `print`,
and a built string, none leaving a block per turn), and a unit test for
`counted_result`. The stress fixture leaves 1 block at exit, the one every
program that prints leaves (KI-119).

### KI-128 — Natively, a value only lent to a call in tail position was never released — FIXED 2026-10-26

**Severity:** Medium · **Area:** Aether, drop insertion, borrow inference · **Verified fixed:** 2026-10-26 · **From:** the Perceus audit, R5 and step 10

Aether kept a value whose last use was a call in tail position, so that the
call could stay a tail call. When the call only borrowed the value, nothing
released it afterwards. Each of these left its blocks on every call under
`--native --debug-heap`:

- **A value lent to the last call.** In `fn turn(xs) { total(bump(xs)) }`,
  `total` only reads the list `bump` builds.
- **A local function walking a list it is given.** Each arm ends in a tail
  call to itself. A local function's parameters are not inferred, so they
  are owned, and the walked cell was never released. `List.count` is
  written this way.
- **A local function called last with a value it captured.** The closure
  and what it held were left.
- **A loop lending each turn's fresh list to the next turn.**
  `walk(n - 1, acc + len(prev), numbers(n))`, with `prev` borrowed.

**The fix.** The release walker (`Release::after_last_use`,
`src/aether/insert.rs`) handles the three shapes:

1. **A call given only copies of what the owner holds**, as in
   `go(dup t in t, s)` in a match on `ys`. The copies are made first and
   the owner released before the call, which stays last and so a tail call.
2. **A recursive tail call lending an owned value to its own parameter.**
   Borrow inference (`TailCaller`, `src/aether/borrow_infer.rs`) makes
   that parameter owned, as Lean's `preserveTailCall` does. A fresh value
   forces it, and a parameter of the caller passes its own mode on. The
   call then gives the value away and stays a jump.
3. **Anything else** is released after the call, like any other read. That
   call is no longer a tail call. Natively it costs one frame, since
   recursion goes through shape 2 or through closure calls, which native
   never turns into jumps.

The stress fixture's 53 blocks at exit were a different bug, KI-129.

Tests: `a_value_lent_to_a_tail_call_is_released` in
`tests/debug/native_debug_heap_tests/` runs the four shapes above
and `List.count`: none leaves a block per turn. The lending loop still runs
ten million turns natively
(`a_loop_that_lends_a_fresh_list_to_its_tail_call_stays_a_tail_call`).
Unit tests cover each shape in `insert.rs` and the inference rule in
`borrow_infer.rs`.

### KI-127 — On the VM, a function with about a hundred `let`s computed a wrong result — FIXED 2026-10-26

**Severity:** High · **Area:** VM, bytecode · **Verified fixed:** 2026-10-26 · **From:** the Perceus audit, step 10

A function that binds many values with `let` gave a wrong answer on the
VM, with no error, while native gave the right one:

```flux
fn total(n) {
    let v0 = n + 0
    let v1 = n + 1
    // … one `let` per value, up to v99
    v0 + v1 + … + v99
}

fn main() {
    print(total(len([1, 2])))
}
```

With 86 `let`s both backends printed the right sum. From 87 on the VM was
off by 85 for each extra `let` (100 `let`s: 6340 instead of 5150).

**The cause.** Every local instruction named its slot in one byte, and
`make` (`src/bytecode/op_code.rs`) wrote the slot number with `as u8` and no
check. The emitter gives each `let` a slot, and each intermediate result
too, so 87 values need more than 256 slots. Slot 256 wrapped to slot 0,
which holds the argument `n`, and every later `n + i` read the wrong
value. A closure did the same: one whose body holds 254 sums gave 33142
instead of 32640. A lambda that captures more than 255 values wrapped its
capture numbers in the same way. The VM compiles a lambda before the
simplifier runs, so it can capture values that E087, which counts captures
after the simplifier, never sees. A call with more than 255 arguments
wrapped its argument count too.

**The fix.** There are long forms of the local and capture instructions
(`OpGetLocalLong`, `OpSetLocalLong`, `OpConsumeLocalLong`,
`OpAetherDropLocalLong`, `OpGetFreeLong`) and of the call instructions
(`OpCallLong`, `OpCallSelfLong`, `OpTailCallLong`), and `OpClosureWide`
carries a capture count in two bytes. `emit` picks the long form when the
operand is above 255. The fused instructions that read a local (`OpGetLocalIndex`,
`OpGetLocalCall1`, `OpIsAdtJumpLocal`) are emitted only for a slot that
fits, and otherwise fall back to the unfused sequence. `make` now panics
when an operand does not fit its width, so a truncation that remains is a
compiler error and not a wrong answer. For that reason the AST emitter
reports E087 itself for a constructor with more than 255 fields: when Core
lowering fails it still compiles each function to find the unit's own
errors, before the Core check's E087 is reported.

Tests: `tests/vm_runtime/vm_local_slots_tests.rs` runs a function with 120
and 300 `let`s, a closure with 254 and 300 sums, and values past slot 255
that are indexed, called and matched, and calls with 300 arguments, each
with and without `--optimize`.

### KI-120 — Natively, every owned argument of a direct call was copied once too often — FIXED 2026-10-20

**Severity:** Medium · **Area:** LIR lowering, call guards · **Verified fixed:** 2026-10-20 · **From:** [0190](proposals/implemented/0190_verification_toolkit.md) S15, the first `--leak-check` runs

`dup_owned_call_args` (`src/lir/lower.rs`, added in 9eb0a753 "fix aether
examples") emits a `dup` of each argument passed `Owned` to a direct call, a
primop or a constructor. Nothing drops that extra reference: Aether already
hands the callee the caller's reference. For

```flux
fn main() {
    let a = discard(numbers(1), false)
    0
}
```

the LIR is `dup %1; dup %3; call discard(%1, %3); drop %3; drop %4`: the
borrowed `false` is guarded and released, the owned list is not. `discard`
drops the list, its count goes from 2 to 1, and its 3 cells are never
freed. So any heap value passed by ownership leaks natively: the debug heap
counted 15 blocks allocated and 0 freed in such a program.

**The fix.** `dup_owned_call_args` is gone. The extra `dup` was hiding one
use after free: a variable passed twice in one call, first to a borrowed
parameter and then to an owned one, as in `both(xs, xs)`. Aether plans the
arguments right to left, so the owned position, the last use of `xs`, took
the caller's only reference without a `Dup`, and the borrowed position lent
that same reference. The callee could free the list through one parameter
and then read it through the other.
`call_guard_mask` (`src/aether/insert.rs`) now also guards a borrowed argument
whose variable, or a value it was taken from, is passed owned at its
rightmost use in the same call. Further left, the owned position already gets
its own `Dup`, and a guard there would only turn a tail call into a plain
call.

Tests: `tests/debug/heap/owned_arg.flx` (nothing live at exit
under `--leak-check`) and `lent_and_owned.flx` (prints what the VM prints on
the debug heap), plus a `call_guard_mask` unit test for both argument orders.
The heap parity run over `tests/parity` and `tests/programs/aether` found no
other heap fault. The debugger's reference counts in `native_debug_tests` and
`dap_tests` drop from 3 to 2, the true count.

### KI-004 — Native subprocess execution is POSIX-only — FIXED 2026-09-05

**Severity:** Medium · **Area:** Native backend, `Flow.Process` · **Verified fixed:** 2026-09-05 · **From:** [0178](proposals/implemented/0178_os_capabilities_for_tooling.md) Q8

`flux_proc_run` returned `ENOSYS` on Windows instead of spawning, so every
`Flow.Process.run` failed identically on the native backend whatever the
command. The VM backend was unaffected, since it goes through Rust's
`std::process::Command` — which is what made this the one deliberate
behavioural difference between the backends.

[`flux_rt.c`](../runtime/c/flux_rt.c) now spawns through `CreateProcessA`.
Three parts of that were not mechanical:

**Arguments.** POSIX hands a child its arguments already separated; Windows
hands it one string and lets it split them itself, so the split has to be
encoded by the caller. `flux_win_push_arg` follows the rule
`CommandLineToArgvW` parses — a run of backslashes doubles exactly when a
quote follows, the closing one included — which is what keeps
`test_arguments_are_never_shell_interpreted`, `..._with_spaces_stay_one_argument`
and `..._empty_string_argument_is_preserved` meaningful. `lpApplicationName` is
left `NULL` so the command resolves against `PATH`/`PATHEXT` the way `execvp`
does on the other branch.

**Draining.** An anonymous pipe cannot be waited on, and reading one stream to
the end before starting the other deadlocks as soon as the child fills the pipe
nobody is reading — the hazard `poll` answers on POSIX, and the one
`test_both_streams_can_be_busy_at_once` provokes on purpose. `PeekNamedPipe`
reports what has arrived without blocking, so each pass takes whatever is ready.

**Exit status.** Windows exit codes are unsigned, and an abnormal termination
reports a status like `0xC0000005`. It is narrowed to signed 32 bits, which is
what Rust's `ExitStatus::code` does, so both backends report one number for one
child and a crash still lands on a negative status the way a signal does.

The fixture that covers this had to move too. It spawned `/bin/echo`, `sh`,
`true` and `false`, none of which exist on Windows — and none of which can be
substituted there, because `cmd` is a shell and would re-parse precisely the
arguments those tests exist to prove are never re-parsed. Nothing on a stock
Windows install passes an argument vector through unaltered, so
[`tests/support/proc_helper.rs`](../tests/support/proc_helper.rs) is now the
child every test spawns, and one set of expectations holds on both platforms.
`tests/flux/stdlib_process.flx` passes 19/19 on the VM and natively on Windows.

### KI-072 — A constructor pattern is never checked against the scrutinee's type — FIXED 2026-09-03

**Severity:** High · **Area:** Type inference / pattern matching · **Verified fixed:** 2026-09-03 · **From:** Flume typeclass conversion

A `match` arm could name a constructor belonging to a completely unrelated type.
It compiled clean and fell through to the wildcard.

```flux
data Colour { Red, Green }
data Shape  { Circle(Int), Square }

fn a(c: Colour) -> Int { match c { Circle(n) -> n, _ -> 0 } }   // compiled, returned 0
```

**The catch-all arm was the trigger.** Without one the mismatch was reported
correctly as `E300`; adding `_` silenced it. `should_isolate_match_arm_scrutinees`
([control_flow.rs](../src/ast/type_infer/expression/control_flow.rs)) binds each
arm against a *fresh* scrutinee variable when a match mixes pattern families, so
that structural constructors like `Some` and `Left` do not constrain one another
through the shared slot. A fresh variable unifies with anything, so an isolated
arm cannot report a mismatch.

The branch taken when no catch-all is present already excluded this case, keeping
the shared scrutinee when every constraining arm is an ADT family. The branch
taken when a catch-all *is* present was missing that rule. Both branches now
share it: isolation is limited to the built-in families it was introduced for,
and an ADT constructor — which names exactly one declaration — always keeps the
shared scrutinee and reports.

Regression coverage: `infer_constructor_pattern_*` in
type_inference_tests.rs and
[`tests/programs/compiler_errors/constructor_pattern_wrong_adt_e300.flx`](../tests/programs/compiler_errors/constructor_pattern_wrong_adt_e300.flx).

**Follow-up not taken here:** the diagnostic underlines the whole `match` rather
than the offending arm, because the scrutinee unification is reported at the
match's span. Worth narrowing to the pattern's own span.

### KI-005 — `Flow.Fs` is async-aware — FIXED 2026-08-26

`Flow.Fs` now routes reads, predicates, mutations, directory listing, and
metadata through the configured blocking filesystem pool while running inside
`Async.run_async`. Calls outside an async boundary retain their synchronous
behavior. Cancellation suppresses completion delivery while allowing the
underlying OS operation to finish safely.

Verified with the VM/native `tests/parity/fs_async.flx` fixture, synchronous
filesystem regression tests, native async runtime tests, and the configured
filesystem-pool path.

### KI-022 — Forwarding an imported constructor's payload failed strict types — FIXED 2026-08-25

Matching a value whose constructor comes from another module and returning the
bound payload unchanged failed to infer, but only when strict types run — which
for an imported module means only under `flux --test`:

```flux
// Mini.flx
import Flume.Value exposing (Toml, TString)

module Mini {
    public fn unwrap(item: Toml) -> Result<String, String> {
        match item {
            TString(text) -> Ok(text),   // error[E430] under `flux --test`
            _ -> Err("not a string"),
        }
    }
}
```

**Root cause.** [KI-014](#ki-014) gave `ModuleInterface` a `public_ctor_types`
map so an imported constructor infers as its ADT, but only
`preload_module_interface` — the *cached* `.flxi` path — ever populated it. Two
paths that compile a dependency fresh in the same run did not:
`preload_dependency_program` collected field *names* but no field types, and the
test runner compiles the whole module graph through one `Compiler` with no
interface step at all. So `TString` was absent from `adt_constructor_types`, its
pattern bound `text` to an unresolved variable, the enclosing `Ok(...)` never
got an argument type, and strict types rejected the residue.

The original report blamed the declared return type for not fixing it. The
return type *was* fixed; the unresolved half was the argument, arriving from the
pattern side. That is also why reconstructing the payload (`Ok(text + "")`)
worked as a workaround — it supplies the constraint the pattern failed to.

**Fix.** `Compiler::preload_ctor_types_from_program` seeds the constructor field
types of a dependency's public ADTs straight from its in-session AST, called
from both fresh-compile paths. `CACHE_EPOCH` bumped 22 → 23. Regression test:
`tests/type_inference/imported_ctor_payload_forwarding_tests.rs`, covering the
positional, generic, and named-field constructor shapes — each forwarding its
payload unchanged, since a fixture that reconstructs passes against the unfixed
compiler.

### KI-034 — A `perform` in another module corrupted every native caller — FIXED 2026-08-25

A user-defined effect performed in one module and handled in another crashed
the native backend with SIGSEGV (or SIGBUS, depending where the bad value
landed). The VM was always correct, so this was also a parity divergence.

```flux
// Effectful.flx — the effect and the perform
module Effectful {
    effect MyFail { boom: String -> Unit }
    public fn abort_it(msg: String) -> String with MyFail {
        perform MyFail.boom(msg)
        ""
    }
}

// main.flx — the handler
fn parse_it(s: String) -> String with MyFail { Effectful.abort_it("bad") }
fn go(line: String) -> Result<Int, String> {
    Ok(from_line(line)) handle MyFail { boom(resume, m) -> Err(m) }
}
```

The same code with the effect and the handler in **one** module always worked —
the module boundary was the trigger.

**Root cause.** A yield unwinds by returning `FLUX_YIELD_SENTINEL` (the raw
value `10`) up the stack, so every caller must test `flux_is_yielding` after a
call that can suspend and propagate instead of using the result. Three separate
places decided that per module, and each was blind across the boundary:

1. `effect_expr_contains_async` (`src/lir/lower.rs`) marked a function's
   indirect call sites `async_capable` only when its row named `Async`. A
   user-defined effect left every caller marked `async_capable: false`.
2. `is_direct_async_extern_symbol` (`src/lir/mod.rs`) answered "can this
   cross-module call suspend?" from a hardcoded 55-entry allowlist of
   `Flow_Async_*` / `Flow_Task_*` / `Flow_Channel_*` symbols. No user effect
   could ever match. `direct_async_func_ids` computes a transitive fixpoint,
   but only over `LirFuncId`s, which are unique within one module.
3. `program_has_yield_sites` (`src/lir/emit_llvm.rs`) enabled yield checks for
   a module only if it contained a `YieldTo` of its own, i.e. a literal
   `perform`. A module that merely *called* a suspending import got none.

So the caller ran straight on with the sentinel in hand. In the reported case
`Flume.Index.from_line` passed it through `field_string` into `Version.parse`
into `trim`, where `flux_string_len(10)` dereferenced address `0xe`.

**Fix.** Make "can suspend" a property that travels with the import.
`ImportedNativeSymbol` gains `can_suspend`, derived from the declared effect row
(`Compiler::native_scheme_can_suspend`); `LirProgram` carries the resulting
`suspending_extern_symbols`; and all three sites consult it. The name-based
allowlist stays as a fallback for stdlib async symbols, which reach lowering
without a scheme.

The rule matches the one lowering already used for local `perform`: every
effect suspends except `Console`, `FileSystem`, `Stdin`, and `Clock`, which
lower to plain C calls that always return a real value. An open row (one with a
tail variable) counts as suspending — over-reporting costs a redundant
`flux_is_yielding` test, under-reporting corrupts memory.

`CACHE_EPOCH` bumped 23 → 24: cached native objects lack the new checks.
Regression test: `tests/native_llvm/native_cross_module_effect_tests.rs`.

**Found by** bisecting a SIGSEGV in `flume_index_tests`, which surfaced after
the qualified-resolution fix removed the SIGBUS that had been masking it.

### KI-033 — A deep stack trace printed one line per frame — FIXED 2026-08-24

A runtime error raised deep in a recursion rendered every frame it unwound. A
stack overflow at ~350k frames produced **11.7 MB** of output, almost all of it
the identical line `at build (Deep.flx:2:29)`, burying the error message and the
source snippet above it.

**Root cause.** `render_stack_trace` looped over the whole frame vector with no
cap (`src/diagnostics/rendering/renderer.rs`), and the driver formatted a
`String` per frame before that (`src/driver/reporting/runtime_errors.rs`).

**Fix.** The renderer keeps the first 20 frames and the last 10 — the raise site
and the entry point, which are the informative ends — and replaces the middle
with `... N more frames ...`. The 11.7 MB case now renders in 1,764 bytes.

GHC caps the same way, and for the stated reason: `MAX_DEPTH = 10` guards `-xc`
CAF chains with the comment *"don't print gigantic chains of stacks"*
(`rts/Profiling.c:934`), and libdw unwinding stops at 5000 frames
(`rts/Libdw.c:19`). Both truncate silently; reporting the elided count is a
small improvement on that.

**Found by** re-measuring KI-030, whose depth table was itself wrong.

### KI-028 — An imported effect was invisible under `flux --test` — FIXED 2026-08-24

A module that imported an effect from another module compiled and ran
correctly, then failed to compile the moment a test fixture imported it: every
`with <Effect>` annotation raised `E407` and every `handle` block `E405`.

**Root cause.** `collect_effect_declarations` resets `effect_ops_registry` from
`preloaded_effect_ops_registry` at the start of each compile. The run drivers
populate that preload by walking each dependency's AST
(`preload_dependency_program`), but the test runner compiles every module
through a single `Compiler` with no preload step — so a module's own effect
declarations were discarded as soon as the next module began compiling. A
`.flxi` interface does not close the gap: it records the effect *rows* on
signatures, not the effect *declarations*.

Instrumenting the registry showed the effect being registered while its own
module compiled and absent immediately afterwards.

**Fix.** `Compiler::promote_effect_declarations` copies the compiled module's
effect registry into the preloaded set, and `run_tests.rs` calls it after each
module. This is the same promotion the REPL already performed between lines
(previously gated on `repl_mode`), for the same reason.

**Consequence of the fix.** A shared effect module now works, so `Flume.Lock`,
`Index`, `Plan`, `Home`, and `Roots` all import `Flume.Fail` instead of each
declaring a private copy — about 20 duplicated lines removed per module.

### KI-031 — Native tests gated on `native` instead of `llvm` fail under `--features native` — FIXED 2026-08-24

`Cargo.toml` declares `llvm = ["native"]`, so `llvm` implies `native` but not the
reverse. Two test files that spawn `flux --native` gated themselves on
`#![cfg(feature = "native")]`, so `cargo test --features native` compiled them
and then failed at runtime with the driver's own refusal:

```
Error: native backend features require `llvm`.
```

Four tests in `backend_representation_runtime_tests.rs` and two in
`non_zero_type_tests.rs` were affected. Every other native-running test in the
tree already gates on `llvm`.

**Fix.** Both files now use `#![cfg(feature = "llvm")]`, with a comment
recording why. Under `--features native` they compile out (0 tests); under
`--features llvm` all six pass.

### KI-026 — `Flow.Result` had no applicative or traversal combinators — FIXED 2026-08-24

`Flow.Result` exposed `map_result`, `map_err_result`, `and_then_result`, and
`or_else_result` — functor and monad, but no applicative and no traversal.
Combining several independent fallible reads into one record could only be
written as a nesting of `and_then_result`, one level per field, and every
"read many, fail once" loop was a hand-written `collect` (three near-identical
copies existed across `Flume.Lock`, `Flume.Index`, and `Flume.Plan`).

**Fix.** Added `map2`, `map3`, `apply`, `sequence`, and `traverse`. All are
defined in terms of the existing combinators and short-circuit on the first
`Err`. `traverse` is written directly rather than as `sequence(List.map(..))`
because `Flow.Result` is a stdlib base module and does not import `Flow.List`.

**Related fix.** `Flow.List.map` and `Flow.List.filter` were monomorphic in
their effect row (`f: (a) -> b`), so they rejected an effectful function with
`E300 Parameter Type Mismatch`. They are now effect-row polymorphic
(`f: ((a) -> b with |e)`), which is what lets a `Fail`-carrying reader be
mapped over a list. The language already supported row polymorphism; the
stdlib simply was not using it. `CACHE_EPOCH` moved to 22, since both stdlib
interfaces changed.

### KI-024 — The resolved-roots cache ignored `flux.lock` — FIXED 2026-08-24

The Phase 1 roots cache fingerprinted every manifest in the dependency graph,
which was complete while path dependencies were the only kind. Once registry
dependencies were resolved through the lockfile, the lockfile became an input
the cache did not track: deleting `flux.lock`, editing it, or publishing a new
version left the previous resolution in place, so a build silently used a
version the lockfile no longer named.

**Reproduction (before the fix).** With `json = "^1.0"` in `flux.toml` and
`1.2.0` locked, publish `1.5.0` to the index and delete `flux.lock`:

```sh
$ rm flux.lock && flux run     # still built json 1.2.0, and wrote no lockfile
```

**Fix.** `write_cached_roots` records a `lock<TAB><hash|absent>` line and
`read_cached_roots` re-checks it. The absent marker matters as much as the
hash: a resolution made without a lockfile must not be replayed once one
appears, and one made with a lockfile must not survive its deletion.
`CACHE_EPOCH` moved to 21, because entries written before the fix carry no
`lock` line and would otherwise keep validating.

Verified in both directions: deleting the lock re-resolves to the newest
matching version and writes a new lock; restoring a lock pinning an older
version rebuilds against that version.



Entries move here with the resolving commit rather than being deleted, so
existing `#KI-nnn` references still explain themselves.

### KI-020 — `flux test` only runs the entry file's tests — FIXED 2026-08-24

`collect_test_functions` matched only a bare `test_*` name or the special-cased
`Tests.test_*` module, so a test declared in any other module was never
discovered even though it was compiled and present in the symbol table. A
package could add whole modules of tests and see a green summary that never
touched them.

**Fix.** Discovery now matches on the *last* dot-separated segment, so
`test_parses`, `Tests.test_parses`, and `Json.Parse.test_parses` are all found,
and every compiled module in the graph contributes. Results are reported by
qualified name. The check is deliberately on the function name rather than the
path: a module named `test_utils` does not make all its members tests.

`--test-filter` matches against the qualified name, so it can now select a
whole module's tests as well as a single function.

### KI-021 — `flux test` does not see path dependencies — FIXED 2026-08-24

The test path resolved modules with unscoped roots: `run_tests.rs` called
`collect_roots` where the run path called `collect_module_roots`, so a
project's package roots never reached it. A package that built and ran failed
to compile under `flux test` with `E012 Unknown Module Member`.

**Fix.** `load_test_file` now resolves the cache layout and calls
`collect_module_roots`, and the graph is built with
`build_with_entry_and_module_roots`, matching the run path. The native test
backend forwards only the user's explicit `--root` flags to its subprocess,
which resolves the manifest itself — forwarding the resolved package roots
would have re-added them unscoped, defeating the namespace rule.

Script mode and `--root` under `--test` are unaffected, and the native
`--test --native` path was verified against a package with a path dependency.

### KI-019 — Some CLI commands exit 0 after failing — FIXED 2026-08-24

`run_command` ends with an unconditional `ExitCode::SUCCESS`, so a command that
printed an error still exited `0` unless its own arm exited first. Scripts and
CI could not detect the failure.

**Fix.** The run and `fmt` paths exit non-zero where they report the error,
matching the `std::process::exit(1)` convention already used across the driver.
The cache commands instead *return* a success flag that the CLI turns into an
exit code: they are called directly from unit tests, and exiting in-process
would kill the test harness. Nine command paths were affected or unguarded:

- the implicit `flux <file.flx>` run path and `flux eval`, whose shared
  frontend error arm printed and fell through;
- `fmt`, on both an unreadable and an unwritable file;
- `cache-info`, which returned early on a missing file;
- `module-cache-info` and `native-cache-info`, which had no existence check at
  all and reported an empty cache for a path that did not exist.

Success paths still exit `0`; `tokens`, `bytecode`, `lint`, `interface-info`,
compile errors, and failing `--test` runs were already correct.

Note `flux <file>.flx` for a program evaluating to `None` is *not* this bug:
`[1, 2, 3][99]` is `None` by design since `Array.get` began returning `Option`
(cache epoch 15), so exiting `0` is correct there.

### KI-013 — `List.map` over a list of tuples yields a null element natively — FIXED 2026-08-24

The minimal TOML reproduction now renders identically on the VM and native
backends:

```text
{a={x="1"},b={y={p="2"},z="3"}}
```

**Root cause.** `Flume.Document.assoc_set` reconstructed a list cell from
pattern-extracted `candidate` and `existing` fields. Aether treated those
fields as borrowed views but allowed them to enter owning tuple/list
constructors without a `Dup`. Its reuse/drop path then invalidated the nested
table list, leaving a null list element. `List.map` was only where the damaged
value became observable.

**Fix.** Pattern fields are duplicated when transferred into owning collection
constructors, Aether-only ownership nodes survive CFG lowering, and tuple
matching applies the existing pointer/sentinel guard before extraction. The
Flume TOML and manifest fixtures now run through VM/native parity assertions.

See the [native-backend debugging guide](debugging_native_backend.md), which
uses KI-013 as a worked example.

### KI-018 — Recursive rebuild mutates a list still held by the caller — FIXED 2026-08-24

The native backend now preserves the caller's list when a recursive rebuild is
performed through a borrowed argument. The regression is covered by
`tests/flux/aether_collection_ownership.flx`, including independent rebuilds
from the same source list.

**Root cause.** A borrowed call argument does not add an owning reference. A
callee containing `DropSpecialized` could nevertheless observe RC==1 and take
its unique reuse arm, even though the caller still retained the value (often as
a field of another list cell). The callee then mutated that shared cell in
place. The existing `flux_rc_is_unique` check was correct; the ownership
information at the call boundary was incomplete.

**Fix.** Aether now marks borrowed call arguments whose caller-side binder or
scrutinee remains live, following chained field aliases and conservatively
guarding non-variable expressions. Native lowering emits a temporary `Dup` and
matching `Drop` only for those mask entries, so the callee sees the true shared
reference count without disabling reuse for genuinely linear borrowed calls.
`--dump-aether` reports the planner-level `Reuses`/`FBIP` separately from the
guard count and debug locations.

### KI-003 — A class-constrained stdlib function accepts the wrong container type — FIXED 2026-08-23

Re-diagnosed and fixed 2026-08-23. The original report — "the bare `contains`
builtin returns false on primop-returned arrays" — was accurate as a symptom but
wrong about the cause, and understated the scope. There is **no bare `contains`
builtin**: `Flow.List` is auto-exposed by the prelude, so bare `contains` is
`List.contains`, and it returned `false` on an array because the array holds no
cons cells. Array provenance was irrelevant — an array *literal* failed the same
way, so `Fs.list_dir` was never implicated.

The real defect was that the call type-checked at all. `List.contains` is
declared `(List<a>, a) -> Bool`, so passing an `Array` must be an E300:

```flux
let arr = [|1, 2|]
contains(arr, 1)         // was: false   → now: E300
not_elem(arr, 1)         // was: true    → now: E300  (wrongly said "absent")
nub(arr)                 // was: []      → now: E300
contains(42, "x")        // was: false   → now: E300  (not even a container)
```

`nub` and `not_elem` are `Eq`-constrained and exist only in `Flow.List`, so this
was never a `Flow.List` / `Flow.Array` name collision — the common factor was a
**class constraint on the element type**.

**Root cause.** `infer_call_fixed_arity_path` emitted its argument-mismatch
diagnostic only when *both* the expected and actual types were
`is_concrete()`. Unification genuinely failed (`List<Var>` vs `Array<Int>`), but
an `Eq`-constrained element type leaves a free variable in the expected type, so
`is_concrete()` was false and the failure was silently discarded. The guard was
added for numeric defaulting, where a not-yet-defaulted `Num` variable can look
transiently mismatched.

**Fix.** `InferType::heads_conflict` reports a definitively incompatible pair of
outermost type constructors, which stays decidable while free variables remain —
no substitution turns `Array<Int>` into `List<a>`. The diagnostic now fires when
both types are concrete *or* their heads conflict. Two guards keep the original
suppression intact where it was load-bearing:

- the callee must have no definition span, i.e. an already-generalized imported
  scheme — a local function may still be having its own parameter types
  inferred, so its provisional head is not yet fixed;
- the argument type must be concrete, so an approximation is never reported as
  the offending value;
- the conflict is tested against the **unsubstituted** parameter type, so the
  head must be written in the signature. `List<a>` in `nub`'s signature cannot
  move; the `a` in `assert_eq<a>(a: a, b: a)` has no written head, and
  substitution may have filled it from an approximation.

All three guards were found by regression rather than by design, each from a
different false positive: unannotated local functions, `List.first` piped into
`upper`, and `assert_eq(List.first(xs), 1)`. The common source of the last two is
that `List.first` returns `h` *or* `None` — a mixed return the stdlib
deliberately leaves unannotated (`lib/Flow/List.flx:225`) — so inference
approximates it as `Option<_>` while the runtime value is a bare `a`. Code that
relies on this is ill-typed but works, and must not start failing to compile.

Verified: the four cases above now error; numeric defaulting, float/string
element types, every `examples/guide/` program, and all 51 `tests/flux/`
fixtures still behave as before.

### KI-002 — `println` prints nothing for cons lists and arrays — NOT REPRODUCIBLE 2026-08-23

Retested 2026-08-23 on both backends. `println` prints lists and arrays
correctly, including arrays returned from a primop (`Fs.list_dir`):

```
[1, 2, 3]
[|1, 2, 3|]
[]
["a", "b"]
```

VM and native agree. No fix was made and no defect was found; the entry is kept
so the `KI-002` reference still resolves.

The original report most likely came from a filtered terminal transcript: a
list prints as `[1, 2, 3]`, and a `grep -v '^\['` intended to drop the
compiler's `[ 1 of 12] Compiling` progress lines removes every list output
line too. `to_string(xs)` appeared to "work" because its output is quoted
(`"[1, 2, 3]"`) and so survives that filter. Verified against raw stdout bytes
rather than filtered output.

### KI-008 — The stdlib is found via a CWD-relative `lib/Flow` — FIXED 2026-08-23

**Severity:** High · **Area:** Driver, tooling · **Verified:** 2026-08-23 · **From:** [0177](proposals/implemented/0177_package_manager.md)

`inject_flow_prelude` resolved the stdlib as the bare relative path `lib/Flow`
against the process CWD and **returned silently** when it was missing;
`collect_roots` did the same for `src` and `lib`. Running Flux from anywhere
but this checkout produced an empty module root list:

```
Looked for module `Flow.List` under roots:  (imported from uses_stdlib.flx).
```

— no diagnosis, just nothing found. That blocked installing Flux as a tool or
shipping a binary.

Resolution is now `find_flow_dir` in `src/driver/frontend.rs`, tried in order:

1. `$FLUX_LIB_DIR/Flow` — explicit override.
2. `lib/Flow` walking up from the **entry file** — a project checkout, and the
   workspace case where the prelude sits above the inner crate.
3. `lib/Flow` walking up from the **executable** — an installed
   `<prefix>/bin/flux` with `<prefix>/lib/Flow`, and a dev binary run from
   `target/debug`.

`collect_roots` also resolves `src`/`lib` relative to the entry file (keeping
the CWD-relative pair, so invocations from a project root still work) and adds
the stdlib's parent as a root.

Verified end to end: a binary copied to `<prefix>/bin/flux` with the stdlib at
`<prefix>/lib/Flow`, invoked from an unrelated directory with no environment
variable, runs a program that imports `Flow.List`. Regression tests:
`tests/integration/stdlib_discovery_tests.rs`.

### KI-010 — The test suite is flaky under load: tests share one on-disk cache — FIXED 2026-08-23

**Severity:** High · **Area:** Test harness · **Verified:** 2026-08-23

`cargo test --all --all-features` intermittently failed targets that passed in
isolation. The failures moved between runs and looked unrelated, which made them
read as separate bugs. They were one bug: test binaries drove the `flux` CLI
against a shared `target/test-scratch/` and the shared compilation cache under
`target/`, so concurrent targets read and wrote each other's `.flxi` interfaces
and bytecode.

Two symptoms, both from that cause: a compiler assertion escaping as
`parallel VM compilation failed: missing global mapping for local index N`, and
a native fixture producing no output so the harness could not parse a summary
(`no native summary for <fixture>`).

`--no-cache` was not sufficient. The native backend writes shared artifacts
under the cache root regardless of it, which is why `*_native_tests` lost these
races most often despite passing the flag; a private `--cache-dir` is what
actually isolates. Verified: with `--cache-dir`, a native run left the shared
`target/flux/native` tree untouched and wrote its 27 artifacts to the private
root instead.

**Fixed** by routing every test that spawns the `flux` binary through the
`Scratch` guard in `tests/support/scratch.rs`, which gives each run its own
directory *and* its own cache root, and removes the directory on drop. All 44
such targets are now isolated — the three shared support runners
(`flux_runner.rs`, `primop_parity.rs`, `semantic_runtime.rs`) cover 26 of them,
and the rest were converted individually. `tests/aether/cli_snapshots.rs`
already had an equivalent private-cache scheme of its own.

**Note for new tests.** A test that spawns `flux` must pass
`Scratch::cache_args()`. `--no-cache` alone does not isolate it.

There is a separate toolchain pitfall: `CARGO_BIN_EXE_flux` points at the
shared `target/debug/flux` path. A plain `cargo build` can replace an
LLVM-enabled binary with one built without `llvm`, causing native tests to fail
before execution with `native backend features require llvm`. Always run native
tests through the same command that builds their binary, for example:

```text
cargo test --features llvm --test native_llvm native_json_tests::
```

This is a stale-binary problem, not a JSON backend failure.

### KI-016 — An exported constructor field type kept its transparent alias — FIXED 2026-08-23

**Severity:** High · **Area:** Module interfaces / HM inference · **Verified:** 2026-08-23

A `public data` field declared with a transparent alias was exported with the
alias unexpanded, so an importing module saw the alias where inference had
produced the underlying type:

```flux
import Flow.Http as Http
print("x" + Http.ok("hi").body)  // error[E300]: String and Bytes
```

`Bytes` is `public alias Bytes = String` in `lib/Flow/Http.flx`, so this
compared a type against itself. It made `Flow.Http`'s response API unusable
from any other module, and failed three `native_http_client_tests`.

Aliases are expanded syntactically in the declaring program, before inference.
Exported *schemes* are therefore already structural, but the `public_ctor_types`
field metadata added for [KI-014](#ki-014) is collected from the **raw AST**,
which still names the alias — so the two disagreed. Introduced with that field;
before it, no unexpanded type crossed the boundary.

Fixed by expanding aliases in the exported field types at interface-build time.
`public_type_aliases` is also recorded so that changing an alias body
invalidates importers whose field types were expanded through it; it is written
for the fingerprint rather than read back. Covered by the
`imported_constructor_types` fixture.

### KI-014 — A constructor imported from another module infers as a type variable — FIXED 2026-08-23

**Severity:** High · **Area:** HM inference / module interfaces · **Verified:** 2026-08-23

A constructor applied in a module other than the one declaring its ADT inferred
as an unresolved type variable rather than the ADT type, so anything keyed on
that type failed. Class dispatch was the visible casualty:

```flux
import Flume.Value exposing (Toml, TString)
render(TString("hi"))  // error[E1009] panic: No instance of Render.render ...
```

Constructor applications route through `adt_constructor_types` in
`infer_call_expression`, and that map was populated only from *local* `data`
statements (`register_data_constructors`). An imported constructor missed the
lookup, fell through to the ordinary function-call path, and produced a fresh
type variable. Dispatch, which keys on the argument's type, then had nothing to
select on.

The metadata to fix it was simply absent: `ModuleInterface` carried
`ctor_field_names` — field *names*, added for the named-field fix — but no field
types and no owning ADT, which is why the named-field path could be fixed
earlier while the positional path could not. `ModuleInterface` now also carries
`public_ctor_types`, which seeds inference on import.

Two details in the original report were wrong: the symbol it named,
`preloaded_adt_constructor_types`, does not exist (the map is
`adt_constructor_types`), and the failure was a routing-guard miss rather than a
constructor scheme that failed to concretise.

Fixed by adding `public_ctor_types` to `ModuleInterface` (fingerprinted, so a
changed field type invalidates importers) and seeding imported ADTs into
inference; `CACHE_EPOCH` bumped 18 → 19. Regression test:
`tests/type_inference/imported_constructor_types_tests.rs`.

### KI-001 — A `let` read inside a `match` arm is `Uninit` after the match — FIXED 2026-08-23

**Severity:** High · **Area:** VM backend, bytecode compiler · **Verified:** 2026-08-23

On the VM backend, a `let` binding read inside a statement-position `match` arm
was the VM's `Uninit` sentinel for the rest of the function — correct inside the
arm, corrupt after it. `Int` printed `<uninit>` with no diagnostic; `String`
aborted with `E1009: Cannot add Uninit and String values`. The LLVM backend was
always correct, so this was also a parity divergence.

```flux
fn main() with IO {
    let n = 42
    match Some(1) {
        Some(_) -> println(to_string(n)),   // "42"       — correct
        None -> println("none"),
    }
    println(to_string(n))                   // "<uninit>"  — no error
}
```

**Root cause.** The VM has two opcodes for reading a local: `OpGetLocal` copies,
and `OpConsumeLocal` *moves* — `stack_take` replaces the slot with `Uninit` so
`Rc::try_unwrap` can succeed downstream without a clone. The compiler picks the
move when a binding's use count is exactly 1.

`compile_match` (`src/compiler/expression.rs`) merged each arm body's use counts
into the enclosing map with `or_insert`. For the arm's *own* pattern bindings
that is right — the arm body is their whole lifetime. For a binding declared
outside, it is not: the arm is one branch of the function, and `or_insert`
silently installed the arm-local count of 1 as the whole-function count whenever
the enclosing map had no entry for that symbol. The read after the match then
found an emptied slot.

**Fix.** Merge a symbol's arm-body count only when the symbol belongs to the
arm's own scope (`exists_in_current_scope`, which is accurate at that point
because `enter_block_scope` and `compile_pattern_bind` have already run). Arm
bindings still compile to `OpConsumeLocal`, so the optimisation is narrowed
rather than disabled.

**A sharper trigger than originally recorded.** The bug reproduced *only in
`main`*, whose body is not compiled under an enclosing use-count map; the same
code inside a called helper was always correct. The first version of the
regression fixture put its cases in helper functions and passed against the
unfixed compiler. `tests/parity/match_arm_outer_binding.flx` therefore writes
every case directly in `main`, and both its assertions were confirmed to fail
without the fix.

### KI-012 — Class dispatch fails for a value built by a named-field constructor — FIXED 2026-08-23

**Severity:** High · **Area:** Type classes / dispatch · **Verified:** 2026-08-23

A class method applied to a value written with named-field syntax reached the
no-instance panic stub instead of its instance:

```flux
data Colour { Red { on: Bool }, Blue { on: Bool } }
class Describe<a> { fn describe(value: a) -> String }
instance Describe<Colour> { fn describe(value) { ... } }

describe(Red { on: true })
// error[E1009] panic: No instance of Describe.describe for the given type
```

**Root cause.** `rewrite_named_constructor` in `src/ast/desugar_named_fields.rs`
rewrites `Red { on: true }` into an ordinary constructor call, and stamped the
synthesized `Expression::Call` with `ExprId::UNSET`. That pass runs *after*
inference, so `hm_expr_types` already held the constructed value's type keyed by
the original `NamedConstructor`'s id — and discarding the id stranded it.
`try_resolve_class_call` (`src/core/lower_ast/mod.rs`) looks the first argument's
type up by id, found nothing, and fell through to the stub whose body is
`panic("No instance ...")`.

The symptom read as "only the first instance dispatches", but neither instance
resolved at compile time; positional constructors were unaffected, which is what
made one arm appear to work.

**Fix.** Carry the original id onto the synthesized call.

### KI-042 — Package-store garbage collection waits for usage data — DECIDED 2026-08-26

**Severity:** Low · **Area:** package store · **Verified:** 2026-08-26 · **From:** [0177](proposals/implemented/0177_package_manager.md)

The content-addressed store supports explicit `flux clean --store`, but it has
no automatic LRU or reachability-based garbage collection. The policy can be
chosen after the store has real usage data.

### KI-045 — Registry yanking rules wait for a registry — DECIDED 2026-08-26

**Severity:** Medium · **Area:** package registry · **Verified:** 2026-08-26 · **From:** [0177](proposals/implemented/0177_package_manager.md)

The future registry has not settled whether and how versions can be yanked,
including how a yanked version behaves when it is already present in a lockfile.

### KI-046 — A publish-age preference waits for a registry — DECIDED 2026-08-26

**Severity:** Low · **Area:** package registry, supply chain · **Verified:** 2026-08-26 · **From:** [0177](proposals/implemented/0177_package_manager.md)

No default policy exists for preferring or delaying newly published versions.
This remains a registry design question rather than a local package-manager
requirement.

### KI-050 — Same-class contextual instances dispatch the element to themselves — FIXED 2026-08-30

**Severity:** High · **Area:** type classes, dictionary dispatch · **Verified:** 2026-08-30 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

When an instance context names the *same* class as its head — the
`instance Encode<a> => Encode<Option<a>>` shape used throughout
[`lib/Flow/Json.flx`](../lib/Flow/Json.flx) — a call to the class method inside
the instance body is ambiguous: it may recurse on the container or dispatch on
the *element*, and only the element case should go through the context
dictionary.

```flux
class MyEq<a> { fn my_eq(x: a, y: a) -> Bool }
instance MyEq<Int> { fn my_eq(x, y) { x == y } }
instance MyEq<a> => MyEq<List<a>> {
    fn my_eq(xs, ys) {
        match xs {
            [h1 | t1] -> match ys { [h2 | t2] -> my_eq(h1, h2) && my_eq(t1, t2), _ -> false },
            _ -> true
        }
    }
}
fn main() with IO { print(my_eq([1], [2])) }   // printed `true`; should be `false`
```

**Root cause.** `rewrite_instance_self_calls` in
[`src/types/class_dispatch.rs`](../src/types/class_dispatch.rs) ran before
inference and matched on the method name alone, so it rewrote *both* calls into
a self-call. `my_eq(h1, h2)` on two `Int`s was sent to
`__tc_MyEq_List<a>_my_eq`, missed the cons arm, and silently answered `true`.
`Json.encode` on a `List`/`Option`/`Array` failed with
`E1001 Cannot call non-function value` for the same reason. The
*different*-class context form (`instance Eq<a> => MyEq<List<a>>`) was
unaffected because the element call resolved to another method name.

**Fix.** The name-directed rewrite is gone. Contextual dictionary resolution is
now type-directed: `ClassEnv::resolve_instance_context_dictionary_requests`
reports each dictionary a matched instance needs, and a request whose type is
still polymorphic is satisfied from the current function's contextual
`__dict_*` parameter by `InferType::same_shape`. Container calls use the current
mangled instance method and forward that dictionary; element calls extract the
method from it. Covered by
[`tests/parity/contextual_instance_eq_list.flx`](../tests/parity/contextual_instance_eq_list.flx)
on both backends and the `Flow.Json` `Encode<Option<Int>>` / `Encode<List<Int>>`
/ `Encode<Array<Int>>` VM regression in `tests/vm_runtime/vm_json.rs`.

Three regressions surfaced while landing the type-directed path and are fixed
alongside it, each guarded by a parity fixture:

- Multi-parameter instances (`Convert<Int, String>`) are matched positionally
  on the first argument, so the context-dictionary resolver cannot match the
  full head. It now keeps the direct call with no dictionaries instead of
  abandoning it to the panicking generic stub
  (`tests/parity/multi_param_class_direct_call.flx`).
- A class default method is cloned into every instance. With name-directed
  self-calls gone, typed dispatch keys on `hm_expr_types[expr_id]`, so the
  clones needed fresh `ExprId`s or the last instance inferred decided dispatch
  for all of them (`tests/parity/class_default_method_recursion.flx`).
- Stdlib modules now generate their declared instance methods, but must not
  also synthesize built-in instance bodies: the runner compiles them through
  one shared interner, and interning `__tc_Num_Int_add` there made a later
  user file resolve its own `add(5, 10)` to a function never generated for it
  (`DispatchGenerationOptions::include_builtin_instances`).

The `Flow.Json` case is covered by the cross-backend and cached-path regression
fixture in [KI-051](#ki-051).

### KI-051 — Cross-module contextual instances — FIXED 2026-08-31

**Severity:** High · **Area:** type classes, module linking, native backend · **Verified:** 2026-08-31 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

```flux
import Flow.Json as Json
import Flow.Json exposing (encode)
fn main() with IO { print(Json.encode_json(encode([1, 2]))) }
```

**Cached parallel VM — FIXED.** The run failed with
`missing imported global __tc_Encode_Int_encode`. A module body defines its
generated instance methods under the module-qualified name
(`Flow.Json.__tc_Encode_Int_encode`), but `preload_imported_instance_schemes`
marked the *bare* name `Imported`, so the linker demanded a global no module
defines. The bare name is only ever written at load time by
`emit_instance_method_aliases`, which emits an `OpSetGlobal` — a store, not a
definition the linker can satisfy.

The importer now imports the qualified symbol the defining module actually
exports and leaves the bare name a local definition for the alias to fill.
Covered by
[`tests/parity/imported_contextual_instance_cached.flx`](../tests/parity/imported_contextual_instance_cached.flx),
which runs the cached ways the `--no-cache` path could not catch, and by
`imported_contextual_instances_link_on_the_cached_path` in
[`tests/vm_runtime/vm_json.rs`](../tests/vm_runtime/vm_json.rs). The parity
fixture deliberately uses imported *concrete* instances so it runs unskipped on
all five ways.

Note when re-testing: a `.fxc` written before the fix replays its own stale
`Imported` classification through `hydrate_cached_module_bytecode`, so clear
`target/flux` before concluding the fix did not work.

**Native — FIXED.** `flux --native` now handles imported contextual
`Flow.Json` instances for `Option`, `List`, and `Array`; the parity fixture
[`tests/parity/imported_contextual_instances_native.flx`](../tests/parity/imported_contextual_instances_native.flx)
runs fresh and warm VM/native paths and checks the encoded `"42"` and
`"[1,2]"` results.

The earlier entry said the gap was in "how the native backend constructs or
applies a contextual dictionary". That is wrong: the fault was *in the Core both
backends share*. `Flow.Json`'s `List` instance lowered to

```
letrec __tc_Encode_List<a>_encode =
λ__dict_Encode, values.
    let %t28 = (λvalue.
      __tc_Encode_List<a>_encode(__dict_Encode, value))    // wrong
```

The inner `encode(value)` encodes an *element* of type `a` and must go through
the context dictionary. Instead it resolves to the enclosing List instance,
so encoding a list recurses on each element as though the element were itself
a list. The same program written outside the standard library lowers correctly:

```
    let %t3 = (λv.
      let %t4 = __dict_Enc.0
      %t4(v))
```

Both backends received the broken Core; only native executed it. The VM reaches
the same call through the AST lowering path in
[`compiler/expression.rs`](../src/compiler/expression.rs), which resolved it
correctly — the same twin-path split that Stage 4 had to keep in lockstep. So
this was a mis-lowering the VM happened to bypass, not a native gap.

An earlier revision of this entry backed that claim with "Core is byte-identical
between the backends (verified: 3016 lines, zero diff)". Disregard it. That
comparison used `--dump-core`, which for a multi-module program is not a view of
anything the compiler builds — see [KI-053](#ki-053). The conclusion happened to
be right; the evidence for it was not, and trusting the same instrument again
will mislead the next person the same way.

The shared Core defect was duplicate expression IDs when explicit instance
method bodies were cloned. The generated copy now refreshes every expression ID,
and the companion qualified-class identity defect is fixed too:
semantic class and instance selection carries `ClassId = (owning module, class
name)`, so same-named classes with identical heads remain distinct. The same
module-aware identity drives `__tc_*` and `__dict_*` symbols on VM and LLVM;
unqualified ambiguous class and method references require qualification.
so `hm_expr_types` cannot reuse the source body's type entry; inner calls
in contextual instances therefore resolve through the dictionary rather than
recursing through the enclosing container instance.

A second, distinct native defect is fixed in the same change. A *dotted* user
module failed to link natively even with a purely concrete instance —
`module Data.Enc { public instance Encodable<Int> { ... } }` imported by an
entry file gave

```
ld: "_flux_Data_Enc___tc_Encodable_Int_enc", referenced from: _flux_main
```

because the reference was module-qualified while the definition had been hoisted
to file scope under the bare name. A single-segment `module Enc` linked fine.
Generated `__tc_*` methods belonging to a module now remain inside that module,
emitting the qualified symbol native callers import. Unscoped instances
remain at file scope, and the bare-name aliases used by VM dispatch are still
emitted. The native multi-module regression
[`dotted_module_instance_dispatches_on_vm_and_llvm` in
`tests/native_llvm/native_typeclass_tests.rs`](../tests/native_llvm/native_typeclass_tests.rs)
covers this path.

### KI-052 — A generic wrapper over a contextual instance loses its dictionary — FIXED 2026-08-31

**Severity:** High · **Area:** type classes, dictionary elaboration · **Verified:** 2026-08-30 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

Calling a contextual instance directly works, but forwarding to it through a
generic function fails at runtime:

```flux
class Enc<a> { fn enc(x: a) -> String }
instance Enc<Int> { fn enc(x) { to_string(x) } }
instance Enc<a> => Enc<List<a>> {
    fn enc(xs) { match xs { [h | t] -> enc(h), _ -> "e" } }
}

fn show_all<a: Enc>(xs: List<a>) -> String { enc(xs) }

fn main() with IO {
    print(enc([5, 6]))        // "5"  — direct call works
    print(show_all([5, 6]))   // E1004 tuple field access expected Tuple, got None
}
```

The wrapper's obligation is `Enc<a>`, but the call inside it needs
`Enc<List<a>>`. Elaboration passes the wrapper's own dictionary rather than
constructing the `List` instance's dictionary from it, so the method extraction
reads a field off `None`.

Both constraint spellings fail identically — `<a: Enc>` and
`where Enc<List<a>>` — so this is not a `where`-clause defect. Verified against
`main` at `c02b680b` before the Stage 3 branch, so it predates the constraint
work: Stage 3 changed which obligations are *retained*, not how a retained
obligation's dictionary is *built*.

**Fixed 2026-08-31 (Stage 4).** Two defects compounded, and the diagnosis in
the paragraph above was wrong: elaboration was not passing the wrapper's own
dictionary, it was passing nothing at all.

`show_all` legitimately holds two dictionaries — `Enc<a>` from its bound, and
`Enc<List<a>>` for the call it makes. Every dictionary parameter was named
`__dict_{Class}` with no occurrence suffix, so both were `__dict_Enc` and the
second shadowed the first. Meanwhile `current_context_dictionary` and its AST
twin have always computed `__dict_Enc_1` for a second occurrence — a name
nothing ever created.

The reference those lookups emit is an *unresolved* variable, because at
AST-lowering time the enclosing function has no dictionary parameters yet;
`dict_elaborate` adds them afterwards. Nothing bound the two together, so the
name escaped to global scope, where no `__dict_Enc` definition exists, and the
call received `None` — hence a field access on `None` rather than on the wrong
dictionary.

The fix names dictionary parameters with the per-class occurrence suffix the
lookups already assumed, pre-interns those names where `&mut Interner` is
available (elaboration only has `&Interner`, and an un-interned name silently
degraded to the bare class name), and binds a dictionary reference to the
parameter that holds it. Both constraint spellings are covered.

Guarded by
[`tests/parity/contextual_dictionary_through_generic_wrapper.flx`](../tests/parity/contextual_dictionary_through_generic_wrapper.flx)
— verified to report MISMATCH with the fix reverted — and by
`a_generic_wrapper_forwards_the_right_contextual_dictionary`, which asserts
stdout so it still catches the bug if both backends were to agree on the wrong
answer.

### KI-057 — A method reachable from two dictionaries always uses the first — FIXED 2026-09-01

**Severity:** High · **Area:** type classes, dictionary elaboration · **Verified:** 2026-09-01 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

A function holding two dictionaries for the same class, over *different* type
variables, dispatches every call to the first of them:

```flux
class Root<a> { fn root(x: a) -> Int }

instance Root<Int>    { fn root(x) { x } }
instance Root<String> { fn root(x) { 7 } }

fn both<a: Root, b: Root>(x: a, y: b) -> Int {
    root(x) + root(y)
}

fn main() with IO {
    print(both(5, "hi"))       // prints 14; should print 12
}
```

`root(x)` must dispatch through `a`'s dictionary and `root(y)` through `b`'s.
Both go through one of them, so the answer is `7 + 7` rather than `5 + 7`. Wrong
output, not a crash, on **both backends**.

The cause is that a class method is mapped to a dictionary by *name alone*.
Natively that map is `method_map` in
[`dict_elaborate.rs`](../src/core/passes/dict_elaborate.rs), keyed on the method
identifier; on the VM it is `dictionary_path_to_method` in
[`expression.rs`](../src/compiler/expression.rs). Neither consults the type of
the argument at the call site, so the constraint a call belongs to is never
determined and the first matching dictionary parameter wins.

KI-052 fixed the *naming* half of this — a second dictionary for one class is
now a distinct parameter, `__dict_Root_1`. This is the *selection* half: the
parameters are distinct but nothing chooses between them.

**This predates Stage 5.** The reproduction above uses no superclasses and
prints `14` on `main` as well. Superclass evidence inherits the same limitation
— two constraints whose closures both reach one superclass pick that superclass's
evidence from whichever dictionary is found first — but does not cause it.

**Fixed** by selecting on the predicate rather than the method name. The map
from method to dictionary now holds every candidate a function's constraints can
reach, and the call's argument types choose between them:
`ClassEnv::dispatch_positions` says which argument reveals each class parameter
and `select_dictionary` matches what it finds against each candidate. Both are
defined once and used by the elaborator and by the check below, so selection
cannot drift between them.

Two rules make it correct rather than merely different:

- **Equal predicates are interchangeable.** There is at most one instance per
  type, so two constraints over the same type reach the same implementation
  whichever is picked. Without this, `fn f<a: Sizeable, b: Sizeable>` calling
  `size` would look ambiguous the moment a superclass gave the method a second
  route to the same dictionary.
- **A call that cannot decide is reported, not guessed.** A class parameter
  mentioned nowhere in its method's signature can never be named by any call
  site; that is now **E485**, not a silent first-match.

Covered by `two_dictionaries_one_class.flx`, `two_dictionaries_superclass.flx`
and `ambiguous_dictionary_e485.flx`, all on both backends.

Selection reads argument types only; a method dispatched on its result type
keeps its previous behavior.

A follow-up investigation looked for the case that would need more — a function
holding two dictionaries for one class, distinguished only by result type — and
found it cannot currently be written: result-directed dispatch is driven by the
return position alone, and a function has one of those. A `let` annotation
cannot supply a second, because annotating with a rigid type parameter is itself
rejected ([KI-058](#ki-058)). So the argument-directed rule covers every
reachable program today. Revisit if KI-058 closes.

The investigation also corrected two claims worth not repeating: `Flow.Json`'s
inner `decode` does **not** go through dictionary elaboration — it takes the
AST path in `compiler/expression.rs` — and it resolves through a single
`Decode<a>` dictionary, not by choosing between two.

### KI-059 — `deriving` on a parameterized ADT produced a dictionary nothing defines — FIXED 2026-09-02

**Severity:** High · **Area:** type classes, dictionary elaboration · **Verified:** 2026-09-02 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

A `deriving` clause on a data declaration that takes type parameters compiled
its methods but not the evidence that reaches them:

```flux
data Box<a> { Box(a) } deriving (Eq)

fn main() with IO {
    print(eq(Box(1), Box(1)))   // error[E004]: I can't find a value named
}                               //              `__dict_Eq_Box<a>`
```

**Cause.** Not the mangling, and not the two-pass disagreement the first
diagnosis proposed. `builtin_method_body` generates `Eq`'s `eq` as
`__x0 == __x1` for every head. On a parameterized head the operands have type
`Box<a>`, so that operator desugars to an `Eq<Box<a>>` obligation — the
instance's *own* dictionary. A parameterized head derives a contextual instance
(`Eq<a> => Eq<Box<a>>`) whose dictionary is a constructor rather than a value,
so the reference resolved to nothing. The monomorphic case survived only
because a context-free dictionary is a plain tuple that does exist, which is
why `data Color { Red, Green } deriving (Eq)` always worked.

A hand-written contextual instance worked because its body destructures the ADT
and compares *fields*, whose types are rigid parameters discharged by the
context dictionary already in scope.

**Fix.** `derived_structural_eq_body` in
[class_dispatch.rs](../src/types/class_dispatch.rs) synthesizes that same body
from the declaration's own variants — the generalization of
`structural_container_eq_body`, which did this for `List<a>` and `Option<a>`
through a table keyed by head name that no user type could enter. `neq` inlines
the comparison rather than calling `eq(__x0, __x1)`, since that call is on the
head type and reintroduces the same self-reference.

Covered by `tests/programs/type_classes/derived_parameterized_eq.flx`, which pins
positional, nullary, named-field and nested (`Box<Box<Int>>`) variants, both
by name and through an `Eq`-constrained function, on VM and native.

**Carve-out — a head with more than one type parameter is now rejected.** Such
a head carries one context constraint per parameter, so the generated body must
choose between two dictionaries of the same class. `choose_candidate` in
[dict_elaborate.rs](../src/core/passes/dict_elaborate.rs) makes that choice from
the argument's recorded type, and the fields being compared are bound by a
`case` pattern: only `Lam` records binder types, so a pattern binder carries
none and every field resolves through the first dictionary. `deriving (Eq)` on
`data Pair<a, b>` therefore compared the second field with `a`'s evidence.

That clause now reports **E486** naming the parameter count
(`tests/programs/compiler_errors/deriving_multi_param_eq_e486.flx`) — a diagnostic
instead of a wrong answer. Lifting it means teaching the Core pass to type
`case` pattern binders, which needs the constructor's field types instantiated
at the scrutinee's type; the pass already has the `TypeEnv` that holds them.
A hand-written instance is unaffected, though the parser's one-constraint limit
means a two-parameter head cannot express one today.

**Still open: a self-recursive parameterized head.** `data Tree<a> { Leaf,
Node(Tree<a>, a, Tree<a>) }` fails with the same `E004` on
`__dict_Eq_Tree<a>`, because a field whose type *is* the head demands the
instance's own dictionary exactly as `==` did. This is not specific to
`deriving` — a hand-written `Eq<a> => Eq<Tree<a>>` fails identically — so it is
tracked separately as [KI-069](#ki-069).

### KI-069 — A contextual instance cannot compare a field of its own head type — FIXED 2026-09-11

**Severity:** Medium · **Area:** type classes, dictionary elaboration · **Verified:** 2026-09-02 · **Fixed:** verified 2026-09-11 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

A recursive parameterized ADT cannot get an `Eq` instance, derived or written
by hand:

```flux
data Tree<a> { Leaf, Node(Tree<a>, a, Tree<a>) }

instance Eq<a> => Eq<Tree<a>> {
    fn eq(x, y) {
        match x {
            Leaf -> match y { Leaf -> true, _ -> false },
            Node(l1, v1, r1) -> match y {
                Node(l2, v2, r2) -> eq(l1, l2) && eq(v1, v2) && eq(r1, r2),
                _ -> false
            }
        }
    }
    fn neq(x, y) { !eq(x, y) }
}
```

`error[E004]: I can't find a value named '__dict_Eq_Tree<a>'`.

The recursive calls `eq(l1, l2)` compare fields whose type is the head type
`Tree<a>`. That resolves to this very instance, whose dictionary is a
constructor rather than a value, so the reference has nothing to bind to — the
same shape as [KI-059](#ki-059), reached through a field instead of through
`==`. A call on a field of type `a` is fine: it is discharged by the context
dictionary in scope.

The fix is for a recursive reference to reuse the dictionary being constructed
rather than demanding it as a value, which is what a self-referential
(knot-tying) dictionary binding provides.

**No longer reproduces (2026-09-11).** The instance above — the entry's own
repro, unchanged — compiles and dispatches correctly at `Tree<Int>`, returning
`true` for equal trees and `false` for unequal ones. The recursive
`eq(l1, l2)` calls resolve, so a recursive reference is no longer demanding its
own dictionary as a value.

**The "no workaround" line below is therefore obsolete**, and was the most
misleading thing in this file: it told anyone who needed `Eq` on a recursive
parameterized ADT that they were blocked, for a shape that works. `deriving
(Eq)` over a parameterized head also works — see
`tests/programs/generics/working/accepts/data_named_fields_deriving_eq.flx`.

The fixing change was not identified; this was found by re-testing while
building `tests/programs/generics/`. Pinned by
`tests/programs/generics/working/accepts/data_contextual_instance_recursive_head.flx`.

**Workaround (obsolete, kept for older trees):** none for a recursive
parameterized head. A recursive *monomorphic* ADT is unaffected, since its
dictionary is a plain tuple.

### KI-060 — A module-scoped contextual instance cannot call its own method on its own head type — FIXED 2026-09-02

**Severity:** High · **Area:** type classes, module-scoped instances · **Verified:** 2026-09-02 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

Inside a `module { }` block, a contextual instance whose method recurses through
the class method *on the instance's own head type* reached the wrong dictionary:

```flux
module M {
    public class MyEq<a> { fn my_eq(x: a, y: a) -> Bool }
    public instance MyEq<Int> { fn my_eq(x, y) { x == y } }
    public instance MyEq<a> => MyEq<List<a>> {
        fn my_eq(xs, ys) {
            match xs {
                [h1 | t1] -> match ys { [h2 | t2] -> my_eq(h1, h2) && my_eq(t1, t2), _ -> false },
                _ -> match ys { [h | t] -> false, _ -> true }
            }
        }
    }
}
```

`my_eq(t1, t2)` compares two `List<a>` and must recurse through the `List`
instance applied to the element dictionary. It reached `MyEq<Int>` instead.

**Cause.** A module-owned instance method is emitted twice: the implementation
inside the module, and a bare forwarding alias outside it, because HM
predeclaration and VM dispatch resolve by the canonical bare name. That alias
forwards *every* parameter, dictionaries included, so its call is already
complete when Core lowering sees it.

`resolve_dict_args_for_module_member_call`
([lower_ast/mod.rs](../src/core/lower_ast/mod.rs)) then inserted evidence a
second time. It had no "the arguments already carry dictionaries" guard, which
the three other insertion sites all have —
`should_insert_source_dict_args_for_identifier`'s sibling branch,
`Compiler::looks_like_dictionary_argument_ast`, and `already_has_dict_args` in
[dict_elaborate.rs](../src/core/passes/dict_elaborate.rs). Resolving from
arguments already shifted by one froze a *concrete* dictionary into a generic
forwarder:

```
λ__dict_MyEq, xs, ys.
    M.__tc_…_List<a>_my_eq(__dict_MyEq_Int, __dict_MyEq, xs, ys)
```

That is the call site's evidence baked into a function that is supposed to be
generic — and a four-argument call into a three-parameter function. The alias
now forwards its own dictionary unchanged. `lib/Flow/Eq.flx` was affected too:
the aether Core dumps show the same `__dict_…_Eq_Int` removed from the
prelude's own `List<a>` and `Option<a>` forwarders.

**Fixed on both backends.** The AST compiler now materializes the runtime
dictionary parameters implied by filtered class constraints, reuses hidden
parameters supplied by the IR, and avoids duplicating dictionary parameters on
generated contextual methods. AST contextual lookup also reuses the method's
explicit leading dictionary, so recursive calls stay on the current context.
The repro prints `true`, `true`, `false` under both the VM and native backend.

Giving the callee those parameters changes its compiled arity, so the caller
side had to move with it — see [KI-061](#ki-061), fixed together with this.

**Correction to the earlier diagnosis.** This entry previously said the alias
*shadows* the real definition. It does not: the module's implementation and the
top-level alias are distinct symbols. The whole-program Core dump renders both
without the module prefix ([KI-053](#ki-053)), which reads as a duplicate
definition and is misleading.

**Workaround:** recurse through a private helper rather than through the class
method, and compare elements with the operator (see KI-061 for why the operator
and not `my_eq(h1, h2)`). `lib/Flow/Eq.flx` is written this way.

### KI-061 — A constrained function inside a module that calls a class method by name gets no dictionary — FIXED 2026-09-02

**Severity:** High · **Area:** type classes, dictionary elaboration, modules · **Verified:** 2026-09-02 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

```flux
import Flow.Eq exposing (..)
module M2 {
    public fn all_same<a: Eq>(xs: List<a>, x: a) -> Bool {
        match xs {
            [h | t] -> eq(h, x) && all_same(t, x),
            _ -> true
        }
    }
}
```

```
error[E1009]: panic: No instance of Eq.eq for the given type
  at Flow.Eq.eq
  at M2.all_same
```

The `eq(h, x)` call is compiled as a plain call to the class's runtime dispatch
stub instead of a projection out of `all_same`'s dictionary parameter, so it
panics for any non-primitive element. Three variations pin the shape:

| where the function lives | how it calls the method | result |
|---|---|---|
| top level of the entry file | `eq(h, x)` | works (`derived_eq.flx`) |
| inside `module M2` | `eq(h, x)` | **panics** |
| inside `module M2` | `h == x` | works |

The class may live in the same module or another; it makes no difference. The
operator form works because it takes a different route to the same obligation,
and that is why every constrained function in `lib/Flow` — `List.contains`,
`Array.sort`, `Assert.assert_gt` — has only ever used operators.

Not to be confused with KI-060, which is about an *instance method* recursing
on its own head; this is about a *free function*.

**Fixed together with [KI-060](#ki-060).** A constrained function's compiled
arity is its source arity plus one leading dictionary per runtime-bearing
constraint, on the AST path as well as the CFG path. KI-060 established that
for the callee; this entry is the caller half, which took three changes:

* `Module.f(..)` prepends the same evidence a local call does
  (`try_build_constrained_module_member_call`), and a bare-name call to a
  module sibling qualifies the name before looking its scheme up — otherwise a
  module's own recursion missed the dictionaries the function was compiled
  with.
* A constraint instantiated at one of the *enclosing* function's type
  parameters forwards that function's own dictionary instead of selecting an
  instance. `sort<a: Ord>` calling `sort_by<a, b: Ord>` at `b = a` has no
  instance to pick; the previous code defaulted the undetermined variable to
  `Int` and passed the wrong evidence.
* An imported instance's `__dict_*` global is declared by both preload paths
  and stored at load time by `emit_imported_dict_globals`. Only the *defining*
  module's Core carries the `__dict_*` def that `ir_lowering` declares from,
  and a cached dependency contributes no Core at all, so a cross-module
  reference otherwise failed with `E004` — or, once declared but unstored,
  `E1001 Cannot call non-function value`.

`CACHE_EPOCH` moved to 40: an epoch-39 `.fxc` was compiled to the old
convention, so a fresh caller would arrive one argument too many.

### KI-062 — The parity harness accepts a fixture that fails to compile on both backends — FIXED 2026-09-08

**Severity:** Medium · **Area:** parity harness · **Verified:** 2026-09-01

`tests/parity/primop_string_ops.flx` declares `expect: success` and uses `++`,
which is not a Flux operator:

```
error[E031]: Expected Expression
Expected expression, found `+`.
```

The five-way parity sweep nonetheless reports it as passing. The harness
compares the two backends' outputs; when both fail to compile with the same
diagnostic, the outputs match, and `expect: success` is never checked against
the compile result. A fixture can therefore pass parity without ever running —
the one thing a parity fixture exists to prove. The fixture is stale and the
harness should enforce `expect:`.

There is also dead code behind this: `infer_semigroup_operator`, the
`"++" => "append"` desugar arm and `CorePrimOp::Concat` all handle an operator
the lexer never produces. `Semigroup` is reached only as `append(x, y)`. **Still
open** — removing a `CorePrimOp` variant changes lowering and owes a cache epoch
bump, so it is tracked separately from the harness fix.

**Fixed** by requiring every run to exit `Success` when a fixture declares
`expect: success`. The verdict had a branch for `compile_error`/`runtime_error`
that checked the failure phase, and no branch at all for `success` — so such a
fixture fell through to `Verdict::Pass` unless it also declared a `stdout:`
block.

**What it found: 7 of 133 fixtures had never run.** Four were merely stale and
are repaired — `primop_string_ops` (four separate rots, including `++`),
`closure_capture_value` (`++`), `core_constant_branching` and
`core_known_shape_specialization` (match-arm commas). The other three were
reproducing real bugs while being reported as passing, and are now filed and
marked `skip:`: [KI-091](#ki-091), [KI-092](#ki-092), [KI-093](#ki-093).

KI-093 is the same failure mode as this issue, found independently: both
backends print `None` for an expression that should be `25`, they agree, and
the fixture written to catch it passed.

### KI-063 — A user function named after a class method broke `--no-cache` — FIXED 2026-09-02

**Severity:** High · **Area:** type classes, compiler · **Verified:** 2026-09-02

A program defining a function named after a prelude class method failed to
compile whenever the standard library was compiled rather than loaded from
cache:

```
$ flux --no-cache file.flx
error[E001]: Duplicate Name
Duplicate binding: `add` is already defined.
```

`fn add`, `fn eq`, `fn show` — any of them. A warm or cold *cached* run was
fine, which is what hid it: only `--no-cache` compiles every stdlib module in
the same `Compiler` as the user's file. Four `examples/` fixtures were failing
in `examples_fixtures_snapshots` for this reason, and it was first mistaken for
a defect in that harness.

**Cause.** Proposal 0179 Stage 8 moved `Eq`, `Ord`, `Num`, `Show` and
`Semigroup` from Rust registration into Flux modules. `generate_dispatch_functions`
emits a polymorphic dispatch stub under each class method's *bare* name, in
every compilation unit that has the class in scope, skipping any name that
unit's own program already defines (`reserved_names`). Compiling
`lib/Flow/Num.flx` therefore defines a top-level `add`, and one `Compiler`
compiles every module of a program, so that stub was still defined when the
user's file declared `fn add`. Before Stage 8 there was no `Flow.Num` module to
compile and nothing generated the stub ahead of user code.

**Fix.** The compiler records the stub names it generates
(`Compiler::generated_dispatch_stub_names`), and `phase_predeclaration` lets a
real function declaration take one over instead of reporting a redeclaration.
That matches the resolution rule already in force: a name bound to a function
never dispatches as a class method, so the user's function was always going to
win — it just could not be declared. A genuine duplicate (two `fn foo` in one
file) still reports E001.

Regression coverage: `tests/parity/user_fn_named_like_class_method.flx`, which
the parity sweep runs with `--no-cache` in its `vm` and `llvm_strict` ways.

### KI-064 — A class over a partially applied type constructor could not be used across a module boundary — FIXED 2026-09-02

**Severity:** High · **Area:** type classes, parser · **Verified:** 2026-09-02

`Either` takes two type parameters, so an `instance Functor<Either<l>>` head is
*partially applied* — the only head of that shape in the stdlib. Two unrelated
defects stood between it and working code.

**1. The predicate matcher rejected a partially applied head.** Matching the
pattern `f<a>` against the actual `Either<String, Int>` compared arities: the
pattern applies one argument and the actual has two, so both higher-kinded arms
in `match_type` (`src/types/class_predicate.rs`) fell through to `_ => false`.
`Option<Int>` lines up one-for-one, which is why nothing had hit this. Across a
module boundary the failure surfaced as `E004 Undefined Variable` on the method
name rather than `E444`, because instance resolution failed and the fallback
dispatch stub is not defined in the calling module. Fixed by binding `f` to the
partially applied head and matching the trailing arguments.

**2. A class method with an effect-row parameter lost its return type.** With
the matcher fixed, the cached path worked and `--no-cache` failed:

```
error[E1004]: Type Error
  expected type: Unit
  found type:    Right    runtime value: Right(3)
  at Flow.Functor.__tc_..._Functor_Either<l>_fmap
```

This was **not** specific to `Either`, or to partially applied heads, or to
`--no-cache` — it was a parser bug affecting every instance of every class
whose method takes an effect-row parameter. `parse_class_method` located the
parameter list's `)` by testing whether the current token was a `)` rather than
by whether any parameters had been parsed. A parameter whose type carries an
effect row is parenthesised (`g: ((a) -> b with |e)`), so parsing it leaves the
cursor on *that* type's closing paren, which was mistaken for the list's. The
real one stayed unconsumed, the `->` after it was never seen, and the method
took the "no return type" branch — becoming `Unit`.

Every `Functor` instance therefore carried a `Unit` return contract. Nothing
rejected it: `List`, `Option` and `Array` bodies tail-call into
`Flow.List.map` and friends, and the return check is not reached on that path.
`Either`'s body returns a constructed `Right(...)` directly, so it was the
first to trip the check. The `Unit` was equally wrong for the other three.

The guard came from the fix for zero-parameter methods (`fn mempty() -> a`),
which needed the cursor to be *on* `)` when the loop never ran. Discriminating
on `params.is_empty()` instead handles both.

Regression coverage:
`class_method_with_effect_row_parameter_keeps_its_return_type` in
`tests/integration/module_scoped_classes_tests.rs` asserts the parse directly,
and `tests/parity/either_instances.flx` runs the whole chain five ways.

**A third gap, found 2026-10-11** (`afbf4285`). The matcher fix covered
instance resolution, not unification. `unify` still could not solve `f<a>`
against `Either<String, Int>`. A unit compile resolved the calls by matching,
but re-inferring a merged program (for `--dump-core`) left `fmap`, `pure` and
`bind` on `Either` unsolved. `unify` now binds `f` to the partially applied
head, `Either<String>`, as the matcher does.

### KI-065 — A module's own function was shadowed by a class-method dispatch stub — FIXED 2026-09-02

**Severity:** High · **Area:** type classes, name resolution · **Verified:** 2026-09-02

A module that defines a function named after a class method reached the class's
*dispatch stub* instead of its own function, from inside its own body:

```flux
module Flume.Resolve.Version {
    public fn compare(a: Version, b: Version) -> Ordering { ... }
    fn lt(a: Version, b: Version) -> Bool {
        match compare(a, b) { Lt -> true, _ -> false }   // panics
    }
}
```

```
panic: No instance of Ord.compare for the given type
  at compare (lib/Flow/Ord.flx:0:1)
```

26 of the 60 tests in `tests/flux/flume_version.flx` failed this way, and every
other `flume_*` fixture with them.

**Cause.** `generate_dispatch_functions` emits a polymorphic stub under each
class method's bare name; compiling `Flow.Ord` therefore defines a global
`compare` whose body panics. Identifier compilation resolves the bare name
first and only then looks for a sibling member of the enclosing module, which
is stored under its qualified key. That order was harmless while no global of
the name existed — before Proposal 0179 Stage 8 there was no `Flow.Ord` module
to compile.

Type inference was never confused: `class_method_call_info` correctly declined
to treat the call as a class method, because the module's own `compare` is
bound with a real span. The misrouting happened later, at symbol resolution.

**Fix.** A generated stub does not shadow a member of the enclosing module. The
check is narrow — it applies only when the resolved symbol is a *global*, the
name is one this compiler generated a stub for, and the enclosing module has a
member of that name — so locals still shadow both, as before.

Regression coverage: `tests/programs/type_classes/module_member_shadows_stub.flx`.

Related: [KI-063](#ki-063) is the same collision at declaration time rather
than at a call site.

### KI-066 — A constrained function's operator resolved to nothing when its unit declared no instances — FIXED 2026-09-02

**Severity:** High · **Area:** type classes · **Verified:** 2026-09-02

Compiling `lib/Flow/Array.flx` on its own failed:

```
error[E004]: Undefined Variable
I can't find a value named `eq`.
  lib/Flow/Array.flx:176:23
```

Line 176 is `any(arr, \v -> v == x)` inside
`public fn contains<a: Eq>(arr: Array<a>, x: a) -> Bool`. Inside an explicit
class-constraint context `==` desugars to `eq(x, y)`, and that call resolved to
nothing.

**Cause.** The polymorphic dispatch stub a desugared call lands on is generated
from `dispatch_table`, which was filled from two places: instances declared in
*this* unit's statements, and the phantom instances the Rust registration
created. Proposal 0179 Stage 8 deleted the second — the standard classes'
instances are now Flux source in `Flow.Eq` and its siblings. A unit that merely
*uses* a class therefore contributed nothing to the table and generated no
stub.

The normal pipeline hid this: compiling `Flow.Eq` fills the table from its own
instance statements and leaves a global `eq` stub behind in the shared
`Compiler`, which later modules found. Only a unit compiled *without* that —
a `Compiler` built directly, as the surface-wrapper tests do — was left with
nothing to resolve against.

**Fix.** `seed_dispatch_table_from_class_env` records every method of every
class the class environment holds an instance for, so a stub is generated in
any unit that can see the class rather than only where its instances are
written. A class with no instance is skipped: there would be nothing for the
stub to stand in for, and its name should stay free.

Regression coverage: `flow_array_surface_wrappers_compile_without_legacy_warning`
and its siblings in `tests/integration/compiler_rules_tests.rs`, which compile
each `Flow.*` surface module through a bare `Compiler`.

### KI-067 — A locally declared class of a prelude name could not be named in a bound — FIXED 2026-09-02

**Severity:** Medium · **Area:** type classes · **Verified:** 2026-09-02

Declaring your own `class Eq` and then constraining on it was rejected:

```
error[E456]: Ambiguous Class Constraint
Class constraint `Eq` is ambiguous: matches classes in <prelude>, Flow.Eq.
```

`report_ambiguous_class_constraint` reported whenever two classes shared a
short name, with no precedence. Since Proposal 0179 Stage 8 the prelude
contributes `Eq`, `Ord`, `Num`, `Show` and `Semigroup` to every module, so any
program declaring a class of one of those names was ambiguous by construction
and could not name its own class in a bound.

**Fix.** A class declared in the module being compiled wins over one merely in
scope — the precedence `ClassEnv::resolve_class_id` already applies, and which
the constraint then resolves through. Two classes of the same name that are
*both* foreign are still ambiguous.

### KI-058 — A `let` annotation naming a rigid type parameter is rejected — FIXED 2026-09-02

**Severity:** High · **Area:** Type inference, annotations · **Verified:** 2026-09-02 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

Inside a generic function, annotating a `let` with the function's own type
parameter was rejected even when trivially correct:

```flux
fn annotated<a: Root>(x: a) -> Int {
    let y: a = x                // error[E300]: Annotation Type Mismatch
    root(y)                     // error[E444]: No Type Class Instance (cascade)
}
```

```
error[E300]: Annotation Type Mismatch
14 |     let y: a = x
   |                - this value has type `_`
   |            - but `y` was annotated as `a`
```

**Correction to the earlier diagnosis.** This entry said the conversion failed.
It did not. `infer_let_binding` converted the annotation with an empty
type-parameter map, and `convert_type_expr_rec` falls through an unknown
nullary name to `TypeConstructor::Adt(sym"a")`
([type_env.rs](../src/types/type_env.rs)) — so `a` became a *nominal type named
`a`*, which then failed to unify with the signature's rigid variable of the same
name. That is why both sides of the diagnostic rendered as `a`, and why the
value's type showed as `_`.

**Fix.** `InferCtx` now carries `signature_type_params`, a stack of the declared
type parameters of each function whose body is being inferred, pushed beside
`mark_signature_skolems` and popped beside `unmark_skolems`
([function.rs](../src/ast/type_infer/function.rs)). `infer_let_binding` reads
its top and routes through `infer_type_from_annotation`, which also applies
`normalize_associated_types` — a second thing the `let` path had been skipping.

A stack rather than the inverted `skolem_names` the earlier note proposed:
`skolem_names` is keyed by `TypeVarId` and is flat across the whole `InferCtx`,
so inverting it collides whenever two functions use the same parameter name,
and nested functions get no shadowing. `let_annotation_rigid_param.flx` covers
the accepted case; `type_inference_tests.rs` covers the genuine-mismatch and
sibling-function-shadowing cases.

**The soundness hole this unblocked is now resolved.** With annotations usable,
a body can hold more than one result-directed class-method call — the shape
dictionary selection could not handle:

```flux
class Make<a> { fn make(tag: Int) -> a }
instance Make<Int>    { fn make(tag) { 7 } }
instance Make<String> { fn make(tag) { "s" } }

fn two<a: Make, b: Make>(pa: a, pb: b) -> a {
    let y: b = make(0)
    make(0)
}

print(two(1, "z"))   // expected 7 — both backends printed "s"
```

A `String` returned from a function whose return type is `Int`, on the VM *and*
natively (an earlier reading of this expected the two backends to disagree; they
do not — both were wrong the same way).

**Both halves are now fixed.** Selection reads the type a call's result is
required to have, taken from the enclosing return type or `let` binder:

- `ClassEnv::result_positions` says which class parameters a method names as
  exactly its return type — the counterpart of `dispatch_positions`, which
  searches value parameters only.
- Core threads an expected type through `rewrite_expr`: a `Lam`'s declared
  result at tail positions, a `let` binder's own type at its right-hand side.
  `choose_candidate` reads those positions instead of falling back to
  `candidates.last()`.
- A `let`'s type cannot be recovered from Core — there is no type annotation
  node and `CoreBinder` keeps only a `FluxRep`, which collapses every boxed
  type to `TaggedRep` and so cannot tell one rigid parameter from another. It
  is recorded at lowering and carried on `CoreDef::binder_types`.
- The AST path derives the same predicate (`context_predicate_args`) and picks
  the matching dictionary through `context_dictionary_symbol`, which already
  knew how to tell `__dict_C` from `__dict_C_1`.

`tests/programs/type_classes/result_directed_two_dictionaries.flx` locks both
directions, including the one that would pass by accident under the old
last-candidate fallback.

**Still reported, correctly:** a method that mentions its class parameter
*nowhere* — `fn mk(tag: Int) -> Int` on `class Mk<a>` — can be named by no call
site at all, and remains `E485`
(`tests/programs/compiler_errors/ambiguous_dictionary_e485.flx`).

**Guarding the trap the notes recorded.** Scheme constraints are not dictionary
parameters: `Flow.Json`'s `Decode<a> => Decode<List<a>>` method carries two
`Decode` constraints but resolves through the one dictionary its context gave
it. `report_ambiguous_dictionary_calls` therefore skips generated instance
methods, testing the last segment of the name because a module qualifies them
(`Flow.Json.__tc_…`) — the same treatment `emit_instance_method_aliases`
applies.

**On the abandoned attempt recorded here earlier:** it looked for a way to hand
per-call inference data to lowering, and stalled on `CoreExpr` having no
expression id (`CoreExpr::App` alone has ~155 construction sites). That was the
wrong shape. What the selection sites need is not the call's identity but the
type its result must have, and that is a property of the *enclosing* binder or
signature — which Core already carries, or which lowering can record once per
binder.

### KI-078 — An instance method calling a sibling method on its own head type gains a dictionary parameter — FIXED 2026-09-03

**Severity:** High · **Area:** Type classes / constraint solving · **Verified:** 2026-09-03 · **From:** Phase 1 of the type-class audit

A constraint on the instance's *own* head, raised inside one of its own
methods, is generalized into a dictionary parameter instead of being
discharged by the instance being defined:

```flux
class MyEq<a> {
    fn meq(x: a, y: a) -> Bool
    fn mneq(x: a, y: a) -> Bool
}

instance MyEq<Int> { fn meq(x, y) { x == y }  fn mneq(x, y) { x != y } }

instance MyEq<a> => MyEq<List<a>> {
    fn meq(xs, ys) { ... }
    fn mneq(xs, ys) { !meq(xs, ys) }        // ← the sibling call
}

fn main() with IO { print(mneq([1, 2], [1, 3])) }
// error[E004]: I can't find a value named `__dict_MyEq_List<a>`
```

`mneq`'s body calls `meq` at `List<a>`, the very head this instance defines.
The solver classifies `MyEq<List<a>>` as `Generalized` — its argument is not
ground, and only ground predicates are matched against instances — so it
becomes a second dictionary parameter:

```
PROBE __tc_MyEq_List<a>_meq:  1 constraints: ["MyEq<?10761>"]
PROBE __tc_MyEq_List<a>_mneq: 2 constraints: ["MyEq<?10775>", "MyEq<List<?10775>>"]

letrec __tc_MyEq_List<a>_mneq = λ__dict_MyEq, __dict_MyEq_1, __dict_MyEq, xs, ys. ...
```

Callers pass one dictionary, the method wants more, and the program fails on
arity — or, when the extra parameter is filled from the enclosing scope,
reaches for a `__dict_*` global that only exists as a Core definition.

A method calling *itself* is unaffected: that lowers to a direct call to the
mangled name and raises no constraint.

The fix is the standard one: match a non-ground predicate against declared
instance heads (THIH's `byInst`, which does not require ground arguments), and
discharge it with that instance's evidence applied to the context the enclosing
function already holds. `resolve_instance_with_subst_by_id`
([class_env.rs](../src/types/class_env.rs)) already does the matching half.

This is the same root cause as the duplicated dictionary parameters in
[KI-077](#ki-077), and it is what kept the helper functions in
[Flow/Eq.flx](../lib/Flow/Eq.flx): until it was fixed the container instances
could not define `eq` by recursion and `neq` as its negation.

**Fixed 2026-09-03 by context reduction.** This entry and [KI-077](#ki-077)
had one cause: the solver retained a scheme constraint whose argument was a
*constructed* type, asking the caller for a dictionary the instance itself
defines. `collect_scheme_constraints`
([class_defaulting.rs](../src/types/class_defaulting.rs)) now reduces every
retained predicate to head-normal form — THIH's `toHnfs` — replacing
`Eq<List<a>>` with the `Eq<a>` its instance requires and dropping the duplicate
that exposes. The extra dictionary parameter disappears, and with it the wrong
evidence in the superclass slot. `lib/Flow/Eq.flx` lost its `list_eq` /
`option_eq` workarounds in the same change.

### KI-079 — A stale bytecode cache runs a program the current compiler rejects — FIXED 2026-09-09

**Severity:** Medium · **Area:** Build caching · **Verified:** 2026-09-03 · **Fixed:** 2026-09-09 · **From:** Phase 1 of the type-class audit

The bytecode cache key covers the module's source hash and
`CARGO_PKG_VERSION` ([artifact_store.rs](../src/driver/artifact_store.rs),
[module_cache.rs](../src/bytecode/bytecode_cache/module_cache.rs)) but not the
compiler binary. Two builds of the same version therefore share cache entries,
so a module compiled by an earlier build is reused verbatim — diagnostics
included, which means diagnostics *not* re-reported:

```
$ ./target/debug/flux tests/programs/compiler_errors/instance_missing_method.flx ; echo $?
0
$ ./target/debug/flux tests/programs/compiler_errors/instance_missing_method.flx --no-cache ; echo $?
error[E442]: Missing Instance Method
1
```

For a released compiler the version bump invalidates everything, so this is a
development-time hazard rather than a user-facing one. It is recorded because
it silently invalidates measurement: several claims in the type-class audit,
including "these fixtures exit 0 with no output", were measured against cached
artifacts and are wrong. **Any behavioural comparison across a compiler change
must pass `--no-cache` or clear the store first** (`flux clean --store`).

**Fix.** Every cache key and every cached-artifact metadata record now embeds
`compiler_build_id()` ([cache_paths.rs](../src/shared/cache_paths.rs)) rather
than `CARGO_PKG_VERSION`: the version plus a fingerprint of the running
executable's path, length and modification time. A rebuild relinks the binary
and so changes the key, and the same source built with and without
`--features llvm` — two compilers that also shared entries — now keys apart
too. The file is deliberately not hashed; a debug binary is hundreds of
megabytes and this runs on every invocation. `FLUX_BUILD_ID` pins the value
when a key reproducible across machines is wanted.

No cache-epoch bump accompanies this. Adding a field to the key changes every
hash, so epoch-47 artifacts are not read and mistaken for current ones — they
simply stop being found, and the metadata comparisons reject the ones stored
under a name-addressed path.

Two builds used alternately each recompile what the other wrote. That is the
point of the fix rather than a cost of it, but it is worth knowing before
timing a parity sweep that builds its own binaries.

Pinned by `a_different_compiler_build_does_not_reuse_cached_modules` in
[tests/integration/cache_invalidation_tests.rs](../tests/integration/cache_invalidation_tests.rs),
which fails on the previous behaviour with `Cached main` where it expects
`Compiling  main`.

### KI-082 — Generalizing an unannotated definition breaks two call sites — FIXED 2026-09-06

**Severity:** Medium · **Area:** Type inference / dictionary elaboration · **Verified:** 2026-09-06 · **From:** Proposal 0183, R6

`finalize_and_bind_function_scheme` binds a function that declared no type
parameters with `Scheme::mono`, so its inferred class obligations are never
generalized and never consumed. Turning that off — generalizing every
definition, quantifying the variables a class constraint mentions — is Proposal
0183's R6, and it works: the standard library's terminal stuck predicates fall
from 9 to **0**.

Two programs of 1,305 stop working, and each is a real gap it exposes rather
than a problem with generalizing:

**1. A top-level `let` cannot call a constrained function.** Filed separately as
[KI-083](#ki-083) — it is **not** caused by generalizing, only exposed by it,
and reproduces on the current compiler with an explicit bound.

**2. An arity error is masked by a worse diagnostic.**

```flux
fn add(a, b) { a + b }
let result3 = add(1, 2, 3);   // E056 "wrong number of arguments" → E430
```

(`tests/programs/diagnostics/hint_demos/function_arg_mismatch.flx`.) The fixture
exists to demonstrate `E056`; with `add` generalized the call's result type
stays unresolved and `E430` is reported instead.

**Two corrections, established when this was fixed.** Neither the entry above
nor its "diagnostic quality, not correctness" reading survived contact.

*It is not confined to generalized definitions.* The arity check accepted any
of `parameters`, `parameters - dictionaries` or `parameters + dictionaries`, a
band `2 * dictionaries` wide, so a call with exactly `dictionaries` too many
arguments landed on the top of it. Every function carrying a class bound
therefore took that many extra arguments silently, on the compiler as shipped:

```flux
fn describe<a: Show>(x: a) -> String { show(x) }

fn main() with IO { print(describe(1, 2)) }
```

Generalizing does not cause this; by making nearly every helper constrained it
makes it universal — the same relationship [KI-083](#ki-083) has.

*The symptom depends on the cache.* Nothing reported the call at all, so with
`--no-cache` it reached the backend as `E430`, and with a warm cache it
compiled and failed at run time with `E1000 wrong number of arguments`. A
reproduction that does not pass `--no-cache` sees the run-time error, not
`E430`.

**Fix.** `parameters + dictionaries` is a real shape, but only for a call that
elaboration has already handed its dictionaries to, so the check counts the
dictionaries a call actually carries rather than offering the count to every
call. It also reaches past `hm_expr_type_strict_path`, which treats a
generalized callee's type as unknown because its variables are free, and
exempts dictionary constructors and generated instance methods, whose arities
belong to elaboration rather than to anyone's source.
Pinned by `tests/programs/diagnostics/hint_demos/constrained_arg_mismatch.flx`.

A third failure — `[DuplicateBinder] in `multiply`` — was a separate latent bug
in the CFG path's binder-id seeding and is fixed (see the commit that added this
entry). The generalization patch this entry used to point at,
`scratchpad/r6-generalize-unannotated.patch`, no longer exists: `scratchpad/`
was never committed. See [Proposal 0185](proposals/0185_generalize_by_arity.md)
Stage 3 for what survives of it.

### KI-091 — A user-defined function is shadowed by a prelude function of the same name — FIXED 2026-09-08

**Severity:** High · **Area:** Name resolution, prelude · **Verified:** 2026-09-08

A top-level definition loses to a prelude function of the same name, so the
name cannot be used at all:

```flux
fn sum(a, b) { a + b }
fn main() with IO { print(sum(3, 4)) }
```
```
error[E300]: Type Mismatch
  expected type: List<Int>
  found type: Int
  argument 1 to `sum` does not match the imported boundary type
```

`sum` resolves to the prelude's `List<Int> -> Int` rather than the definition
two lines above the call. The same applies to any prelude name — `product`,
`min`, `max`, `reverse`, `length`. A user's own top-level definition should win
in its own file.

Found by `tests/parity/user_fn_name_no_collision.flx`, which was written to
catch exactly this and reported as passing for as long as
[KI-062](#ki-062) was open.

**Fixed.** `lookup_unqualified_runtime_contract` resolved an unqualified name
against every imported module's contracts, with "explicit imports beat prelude"
tie-breaking but no check for a definition in the unit itself — so `fn sum` was
checked against `Flow.List.sum`'s `List<Int> -> Int`. The compiler now collects
the unit's own function names once per run (`collect_unit_function_names`, the
same guard `build_native_extern_symbols` already applied to native extern
symbols) and a name in that set is never treated as imported. The fixture is
unskipped and passes.

Nested functions are deliberately excluded from the set: they are scoped to
their enclosing body, while the set is consulted for unqualified names anywhere
in the unit. A nested `fn` shadowing a prelude name is [KI-088](#ki-088)'s
territory.

### KI-092 — A type parameter used only in an effect row is reported as phantom — FIXED 2026-09-08

**Severity:** Medium · **Area:** Type aliases, effect rows · **Verified:** 2026-09-08

```flux
alias Handler<a, e> = (a) -> a with <Async | e>
```
```
error[E308]: Phantom Type Alias Parameter
Transparent type aliases cannot declare unused type parameters.
```

`e` *is* used — in the effect row. The phantom check counts only value
positions, so an effect-polymorphic alias cannot be written. The E308 then
cascades into `E423 Unknown Type` at every use site of the alias, because the
parameter it rejected is the one those sites bind.

Found by `tests/parity/type_alias_transparent.flx`, whose whole purpose is
effect-polymorphic aliases.

**Fixed.** `collect_type_expr_named_symbols` matched
`TypeExpr::Function { params, ret, .. }`, and the `..` discarded the `effects`
field — so the row was never searched for uses. It now walks the row, through
`Add`/`Subtract`, collecting both effect atoms and open row variables. A
genuinely unused parameter still reports `E308`.

Fixing it exposed [KI-094](#ki-094): transparent type aliases did not resolve at
all, which that error had been masking.

### KI-094 — A type alias carrying an effect row is unusable — FIXED 2026-09-09

**Severity:** Medium · **Area:** Type aliases, effect rows · **Verified:** 2026-09-09

Two separable defects, found behind [KI-092](#ki-092) once its `E308` stopped
masking them. Only `tests/parity/type_alias_transparent.flx` exercises
transparent type aliases, and it has never run
([KI-062](#ki-062)) — the feature was effectively untested.

**Fixed: an alias name was reported unknown.** `alias IntPair = (Int, Int)` then
`fn make_pair() -> IntPair` was `E423 I can't find a type named IntPair`, so
*no* transparent type alias was usable. `is_known_annotation_type` consulted
built-ins, both ADT registries and associated types, but not
`transparent_type_aliases` — and that validation runs during collection, before
the Phase 1d expansion that would have rewritten the name away. Adding the map
to the check fixes it; covered by `tests/parity/type_alias_transparent_basic.flx`.

**Fixed: an effect row in an alias.** Two shapes were failing:

```flux
alias Stream<a> = () -> Option<a> with Async        // runtime E1004: expected `() -> Option<Int> with $1`, found Closure
alias AsyncFn<a, b, e> = (a) -> b with <Async | e>  // E423: I can't find a type named `e`
```

Neither was really about aliases, and the second was not a design question.

*The first* is a **phase-order defect with an alias-free reproduction**, which
is how it was found:

```flux
fn five(n: Int) -> Int with Async { n }
fn consume(s: (Int) -> Int with Async) -> Int with Async { s(5) }
fn body() -> Int with Async { consume(five) }   // E422: missing required effects: Async
```

`Async` is an effect *alias* for `<Suspend | Fork | GetContext | AsyncFail>`.
Two sites left it undecomposed while every other row had been rewritten, so the
row solver compared one atom named `Async` against four atoms that are what
`Async` means and reported them disjoint:

- `collect_contracts_from_statement` expanded a function's *own* effect row —
  with a comment saying why a contract has to, since it outlives the AST
  expansion pass — but stored `parameter_types` and `return_type` verbatim, so a
  row nested inside an annotation kept the alias name.
- `pipeline` ran effect-row expansion (Phase 1c) *before* transparent type alias
  expansion (Phase 1d). A row living in an alias *body* does not exist in the
  AST until the type alias has been substituted, so it was never reached at all.
  The two phases are now in the other order; nothing depends on the old one,
  because an effect alias body is an `EffectExpr` and can never name a type
  alias.

The `$1` in the original `E1004` was that undecomposed row reaching runtime
contract lowering, not a distinct defect.

*The second* needed no compiler change. An alias's effect-row parameter is
declared exactly the way any type parameter is — in the function's own `<...>`
list:

```flux
fn apply_async<e>(f: AsyncFn<Int, Int, e>, x: Int) -> Int with Async { f(x) }
```

The fixture had simply omitted the `<e>`, and `E423 I can't find a type named e`
was the correct answer to what it actually wrote. Declaring it works because
[KI-092](#ki-092) stopped rejecting a type parameter used only in an effect row
as phantom — the feature landed with that fix and nothing exercised it.

`tests/parity/type_alias_transparent.flx` is unskipped and expects success.
Because a parity fixture that fails identically on both backends is reported as
passing ([KI-062](#ki-062)) — which is exactly how this feature stayed broken
and unnoticed — `tests/integration/type_alias_effect_row_tests.rs` runs the
fixture and both reproductions and asserts their output.

### KI-093 — A local binding named like an imported module is shadowed by the module — FIXED 2026-09-08

**Severity:** High · **Area:** Name resolution, member access · **Verified:** 2026-09-08

```flux
fn main() with IO {
    let Math = { "square": fn(x) { x * x } }
    print(Math.square(5))
}
```
```
error[E012]: Unknown Module Member
Module `Flow.Math` has no member named `square`.
```

Renaming the binding to `Widget` prints `25`. `resolve_module_name_from_expr`
matched an identifier against imported module names — including by *short* name,
so `Math` matched `Flow.Math` — without first asking whether the program binds
that name itself.

Same family as [KI-091](#ki-091): a definition losing to an import. Different
mechanism — that one was function contracts, this one is the module qualifier in
member-access position.

**Fixed** by checking `SymbolTable::is_bound` first. Modules are not entered in
the symbol table, so a hit there is always a real binding. `is_bound` is a new
read-only counterpart to `resolve`, which may *define* a free-variable binding as
a side effect and so cannot be called from a `&self` context.

> **This issue was originally filed with the wrong diagnosis** — "member access on
> a map holding a function silently yields `None`" — and that was my error, not a
> second bug. The reproduction used `fn(x) { x * x; }`; the trailing semicolon
> makes the body a statement, so the lambda returns unit, which Flux spells
> `None` (`TypeConstructor::Unit` is "spelled `None` in source-level type
> annotations"). Map member access on a function value has always worked:
> without the semicolon the same program prints `25`. The real defect was the
> `Math`/`Flow.Math` collision in the same fixture.

**Noticed while investigating, not filed as a bug:** `Unit` and `()` do not
unify — `unit_fn() == ()` is `E300 expected Unit, found ()`. There is a
workaround for exactly this at one site
(`resume_argument_type_for_operation_return`), whose comment says Flux "writes
the unit value as `()`, which HM *currently* infers as an empty tuple". Two
spellings of one type, reconciled in one place. Worth a decision, but it is a
design question rather than a defect, so it is recorded here rather than filed.

2026-12-22: filed as [KI-229](#ki-229) and [KI-242](#ki-242), and fixed:
`()` has the type `Unit`.

### KI-088 — A `fn` name cannot be shadowed, in two different broken ways — FIXED 2026-09-11

**Severity:** Medium · **Area:** Name resolution, bytecode emission · **Verified:** 2026-09-11 · **From:** Proposal 0186

Originally filed as "a nested `fn` that shadows a top-level name is called at
the outer function's type". Measuring it on 2026-09-08 showed the defect is
neither specific to nested `fn`s nor to forward references. **Shadowing works
for a `let` and is broken for a `fn`**, differently depending on where the `fn`
is:

| shadowing | result |
|---|---|
| a local binding shadows a top-level `let` | **works** |
| a local binding shadows a top-level `fn` | **silently resolves to the outer one** |
| a local binding shadows a `fn` in an enclosing non-top-level scope | **`E001 Duplicate Name`** |

**All three rows are fixed.** The third one was fixed on 2026-09-11, and its
cause is not the shadowing rule but an aliasing one worth recording on its own.

`SymbolTable::resolve` takes `&mut self` and is not a query. On a miss it walks
outward and, for any binding that is not `Global`, calls `define_free` — which
records a capture *and inserts a `Free` entry for that name into the current
scope*. That is correct for compilation: reading an outer local from a closure
has to go through the capture list.

The duplicate check asked it first:

```rust
if let Some(existing) = self.symbol_table.resolve(name)
    && self.symbol_table.exists_in_current_scope(name)
```

so `resolve` **created the current-scope entry that `exists_in_current_scope`
then found**. The check manufactured the duplicate it reported. This also
explains the shape of the table above: a top-level `fn` escaped it because
`resolve` returns a `Global` binding before reaching the capture path, which is
exactly why the row is an enclosing *non-top-level* scope and not the
top-level one.

Two more callers had the same defect, both read-only passes reaching for the
mutating resolver and leaving a capture behind:

- `collect_consumable_param_uses` — counts uses, emits nothing.
- `expr_has_undefined_ident` — a predicate; both it and
  `stmt_has_undefined_ident` are now `&self`, so the type records that they are
  analysis.

The `fn`-shadowing spelling failed through the second one differently: the
stray `Free` entry made `should_predeclare` false in
`compile_block_with_tail_mode_collect_errors`, so the inner definition was
never predeclared and the check then compared it against the *outer* span.

The fix is `SymbolTable::lookup(&self, ...)` — walks outward, captures nothing
— at the analysis sites, plus asking `exists_in_current_scope` before `resolve`
in both duplicate checks. Each half was reverted separately to confirm it is
load-bearing; neither alone is sufficient.

Pinned by `tests/flux/fn_shadowing.flx`, both spellings, VM and native. With
the `src/` changes stashed those cases fail with two errors, so they pin the
behaviour rather than passing by construction.

The middle row is the dangerous one, because it can reach run time:

```flux
fn helper(x: Int) -> Int { x }
fn outer() -> String {
    fn helper(s: String) -> String { s }
    helper("hi")
}
```
```
error[E1000]: wrong number of arguments: want=2, got=1     ← at run time
```

With a `let`-bound lambda instead, the same shadow gives a compile error whose
two halves disagree — the span is the local binding, the type is the top-level
one:

```
3 |     let helper = \(s: String) -> s
  |     ------------------------------ `helper` expects `Int` as the 1st parameter
4 |     helper("hi")
  |            ---- this argument has type `String`
```

Renaming the local binding to anything else makes both programs work, so
`TypeEnv`'s shadow stack is not itself at fault — the local binding never
reaches it under that name.

The bottom row is a separate defect: those two definitions are in *different*
scopes, so `E001 Duplicate binding` — which is about a name defined twice in one
scope — should not fire at all.

**Decided 2026-09-08: `fn` names shadow like `let` names do.** Flux had no
documented shadowing rule and the three behaviours were mutually inconsistent,
so this was a design choice rather than a behaviour to restore.

**Fixed: the typing half.** Inference was never wrong — `TypeEnv::lookup`
returns the shadowing scheme, verified by instrumentation. The error came from
the *compiler*: `check_source_contract_call` → `lookup_unqualified_contract`
resolved a top-level function's contract by name with no scope awareness, so it
was applied to a call the local binding owns. It now returns `None` when the
name is bound in a scope inner to the outermost one
(`SymbolTable::is_bound_in_inner_scope`, a read-only counterpart to `resolve`,
which mutates). Covered end-to-end by
`tests/parity/local_shadows_toplevel_fn.flx`.

**Fixed 2026-09-11: the nested-`fn` half, in codegen.** A nested `fn`
shadowing a top-level `fn` used to fail at run time. The symptom had also
worsened since this was written — by 2026-09-11 it was no longer the `E1000`
below but a VM panic, `index out of bounds: the len is 680 but the index is
915`, which is the slot-versus-constant confusion landing as an out-of-bounds
read rather than an arity check:

```flux
fn helper(x: Int) -> Int { x }
fn outer() -> String {
    fn helper(s: String) -> String { s }
    helper("hi")
}
```
```
error[E1000]: wrong number of arguments: want=2, got=1
```

**Diagnosed 2026-09-09; the fix is larger than the entry assumed.** Core is
correct — `--dump-core` shows `letrec helper = (λs. Add(s, "!"))` inside
`outer` — and so is `compile_function_statement`, which already creates a fresh
local binding for a nested definition that shadows an outer one.

The defect is in `IrExpr::MakeClosure`
([cfg_bytecode.rs](../src/compiler/cfg_bytecode.rs)), which resolved
`FunctionId → Symbol → Binding` and emitted `fn_binding.index`. That is wrong
twice over:

- A binding index is a global or local **slot**; `OpClosure` takes a **constant**
  index. They are different numbering spaces that happen to be small integers.
- A **name** cannot tell a nested definition from a top-level one that shares
  it. The IR knows exactly which function it means — it holds a `FunctionId` —
  and the lookup discards that.

*The path is otherwise unreached.* Instrumented across 60 programs in
`examples/guide` and `tests/parity`: **zero** emit a `MakeClosure` that resolves.
Every other program that reaches this arm fails the lookup, and the caller rolls
the scope and constant table back and recompiles the body on the AST path, which
is correct. So the old code only ever *succeeded* when a shadowed name made it
find the wrong function — the miscompiling case is the only case.

*Fixing the lookup is necessary and not sufficient.* Recording
`FunctionId → constant index` when a function is compiled, and failing the arm
when there is no entry (so the existing rollback runs), removes the arity error:
the nested function is compiled, gets its own constant, and `outer` emits
`OpClosure 3` at it. The dumped bytecode is then correct in every respect.
**The program still returns the wrong value** — `""hi""` for the program above,
with the `!` never appended — so a second defect lies beyond this one, and the
`bytecode` subcommand and the runner disagree about what they compile. That is
the *two paths reach bytecode* split again, and it is why this belongs with
Track C (0186 stage 5) rather than being patched here: E3's unanswered question
is exactly "can the AST bytecode fallback be retired?".

Trading a loud `E1000` for a silent wrong answer is worse than the bug, so the
partial fix was **not** taken.

*What was done instead (2026-09-11): the arm fails, and the AST path takes it.*
The paragraph above chased the wrong fix. Recording `FunctionId → constant
index` makes this arm emit correct bytecode, and then runs into the second
defect. But the instrumentation two paragraphs up already says the arm never
legitimately succeeds — so it does not need to emit anything. Making
`IrExpr::MakeClosure` return `Err` hands the whole function body to the
rollback that every other program already takes, and the AST path compiles it
correctly:

- the program returns `"hi!"`, with the `!` appended — the value the partial
  fix got wrong;
- `flux bytecode` shows two distinct `helper` constants, the top-level one and
  the nested one, where before the nested body was never emitted;
- so the `bytecode` subcommand and the runner no longer disagree, because
  neither uses the CFG path here.

The second defect is therefore not on the path any more, and E3's question —
"can the AST bytecode fallback be retired?" — is untouched by this: the answer
is still no, and this arm is now one more reason why. `HandleScope` resolves
its arm closures the same unsound way (`cfg_bytecode.rs`, the
`IrInstr::HandleScope` arm) and is **not** changed here; handler arms are
exercised by many passing tests, so unlike `MakeClosure` that path evidently
does reach the VM successfully, and whether it does so by luck is a separate
question.

Pinned end-to-end, on the VM and natively, by `tests/flux/fn_shadowing.flx`
and `tests/vm_runtime/fn_shadowing_tests.rs` — including a case where the
shadowing definition takes a *different arity*, which is what tells a wrong
constant from a wrong arity.

Core lowering is correct — `--dump-core` shows `letrec helper = (λs. s)` inside
`outer`, calling itself. The AST bytecode path is not: `outer` compiles to
`OpClosure 0 0`, and constant 0 is the *top-level* `helper`'s compiled function,
so the nested body is never emitted. The symbol binding is already right —
`compile_function_statement` deliberately creates a fresh local binding when an
outer one exists — so the defect is in how the function *constant* is chosen,
not in name resolution. This is the same "two paths reach bytecode" split that
produced the KI-087 regression.

Inference's predeclaration half was fixed in `4654bad1`: its guard asked
`env.lookup(name).is_none()` — whether the name was *visible*, true for any
outer binding — and now asks `TypeEnv::is_bound_in_current_scope`. That fix
stands and is not what remains.

**Why no test pinned it:** the original reproduction is rejected by a *compiler
boundary* check, not by `infer_program`, so a case added to
`tests/type_inference/` passes whether or not the bug is present. Pinning it
needed an end-to-end test that runs the program, which is what
`tests/flux/fn_shadowing.flx` now is.

**Still open: the `E001` row.** A local binding that shadows a `fn` in an
enclosing *non-top-level* scope is still a spurious `error[E001]: Duplicate
Name`, re-verified 2026-09-11:

```flux
fn main() with IO {
    fn helper(x: Int) -> Int { x }
    fn inner() -> String {
        let helper = \(s: String) -> s + "!"   // E001: `helper` is already defined
        helper("hi")
    }
    print(inner())
}
```

Those two definitions are in different scopes, so a check about a name defined
twice in *one* scope should not fire. The guard at the `Statement::Let` arm of
`compile_statement` already asks `exists_in_current_scope`, which is the right
question — so either the nested function's body is not compiled in a scope of
its own, or the enclosing block's predeclaration reaches into it. Untouched by
the 2026-09-11 fix, which was in bytecode emission.

### KI-087 — Mutually recursive nested functions separated by any statement were miscompiled — FIXED 2026-09-08

**Severity:** High · **Area:** Core lowering, VM codegen · **Verified:** 2026-09-08 · **From:** Proposal 0186

> **The first fix, on 2026-09-06, introduced a worse bug.** Grouping by reference was correct,
> but the new planner emitted each group at its *source position*, and both
> consumers that build bindings — Core lowering, which folds the plan from the
> back, and the AST bytecode compiler, which walked the statement slice by
> index — then bound a definition before the one it calls:
>
> ```flux
> fn main() with IO {
>     fn a() -> Int { b() + 1 }
>     fn b() -> Int { 41 }
>     print(a())
> }
> ```
>
> This is a plain forward reference with no mutual recursion, it is far more
> common than the shape above, and it failed with the same
> `E1001 ... (got Uninit)` this issue is about. It survived six full suite runs
> and six parity sweeps: no test asserted `LetRec` *nesting* — the lowering
> tests only counted nodes — and parity cannot see it, because both backends
> fail identically and matching outputs are reported as a pass
> ([KI-062](#ki-062)).
>
> Fixed by ordering the plan with a topological sort over its items and making
> the bytecode compiler walk the plan rather than the statement slice.
> Regression coverage: `test_forward_reference_*` in
> `tests/flux/mutual_recursion.flx`, which *run*, plus ordering unit tests in
> `src/binding_groups.rs`.

Two mutually recursive functions declared inside a block were bound
independently whenever *any* statement stood between them, so the earlier one's
call to the later reached a slot nothing had filled:

```flux
fn main() with IO {
    fn is_even(n: Int) -> Bool { if n <= 0 { true } else { is_odd(n - 1) } }
    let threshold = 5;
    fn is_odd(n: Int) -> Bool { if n <= 0 { false } else { is_even(n - 1) } }
    print(is_even(threshold))
}
```
```
error[E1001]: Not A Function
Cannot call non-function value (got Uninit).
  |
2 |     fn is_even(n: Int) -> Bool { if n <= 0 { true } else { is_odd(n - 1) } }
  |                                                           ^^^^^^^^^^^^^
```

Deleting the `let` makes it compile and print `false`. The program type-checks
either way: this is a lowering fault, discovered at run time.

Top-level declarations were unaffected — they take a different path — so the
shape only appears for functions nested in a block.

**Cause.** Two passes decided which functions form a recursive group, and both
decided it by **adjacency**:

| | scanned |
|---|---|
| `lower_ast::prepend_stmts` (Core) | backward for a contiguous run of `fn` statements |
| `compiler::statement::detect_mutual_rec_groups` (VM) | forward for `[start, end)` ranges of consecutive functions |

Any non-function statement ended the run in both, so the pair became two
separate bindings, nested so that the first could not see the second. This is
the same duplication that produced [KI-085](#ki-085) — one decision made in
more than one place — and it is what Proposal 0186 exists to remove.

**Why parity did not catch it.** Both backends were wrong *identically*: the VM
and native runs agreed on the same wrong answer, and the harness compares them
against each other. A fixture now pins it —
`tests/parity/closure_mutual_recursion_split_by_let.flx`.

**Fix.** Both passes now call one planner,
`binding_groups::plan_block`, which groups by **reference** using the
strongly connected components of the sibling-reference graph
(`crate::shared::scc::strongly_connected_components`) rather than by adjacency.
Placement still respects evaluation order: a group is emitted at its first
member, except where a member reads a name bound between the members, in which
case it moves to the last so that binding exists first. Both adjacency scanners
are deleted.

A second, latent fault was fixed alongside: `lower_scc_group` bound each
member's name and lowered its body in one pass, so the first body was lowered
before the later members existed. A recursive group requires every name bound
before any body.

**Verified when.** Both shapes, not just the one this entry is named after,
because the regression proved the mutual-recursion case can pass while the
plainer one fails:

| shape | pinned by |
|---|---|
| mutual recursion split by a `let` | `tests/parity/closure_mutual_recursion_split_by_let.flx` |
| forward reference, no mutual recursion | `test_forward_reference_without_mutual_recursion` |
| forward reference through a chain | `test_forward_reference_chain` |
| forward reference over a value binding | `test_forward_reference_over_a_value_binding` |
| emission order itself | the ordering unit tests in `src/binding_groups.rs` |

The last three run under `cargo run -- --test tests/flux/mutual_recursion.flx`
and assert output. Treat the parity fixture alone as insufficient evidence
here: it was green throughout the six sweeps the regression survived
([KI-062](#ki-062)).

### KI-085 — A call to a program's own function was dispatched as a class method — FIXED 2026-09-04

**Severity:** High · **Area:** type classes, Core lowering, VM codegen · **Verified:** 2026-09-04 · **From:** Proposal 0183

A bare call to a function the program itself defines was rewritten to a class
method of the same name whenever an instance applied — a **silent wrong
answer**, with no diagnostic:

```flux
fn add(a: String, b: String) -> String {
    "[" + a + "|" + b + "]"
}

fn main() with IO { print(add("a", "b")) }
```

```
"ab"        // Flow.Add's add — string concatenation
```

The user's `add` was compiled correctly and simply never called. `main` held
`__tc_m8_466C6F772E416464_Add_String_add("a", "b")`.

**Cause.** Three places decide whether a bare call is a class method, and only
one of them checked whether the name is already bound:

| | decides by | checked the binding |
|---|---|---|
| `class_method_call_info` (inference) | `env.lookup_span(name) != Span::default()` | yes |
| `LowerCtx::try_resolve_class_call` (Core) | `resolve_method_class_id(name)` | **no** |
| `Compiler::try_resolve_class_method_call` (VM) | `resolve_method_class_id(name)` | **no** |

Inference declined, correctly, and then both lowering paths re-derived dispatch
from the bare name alone and disagreed with it. The two carry comments saying
they "must stay in lockstep"; they were, with each other, and neither with
inference.

**Not introduced by 0183, but widened by it.** On `main` the same program is
wrong whenever an instance exists for the argument type — `fn add(a: Int, b: Int)`
returns `a + b`, and `eq`, `compare` and `show` are hijacked at every type with
an instance. 0183 added `Add<String>`, which `Num` never had, so `add` at
`String` — much the commonest shape — joined them. That is what broke
`tests/flux/flume_edit.flx`: `Flume.Schema.Edit`'s wrapper
`add(name: String, value: String)` became string concatenation, failing 6 of its
18 tests.

Verified against `main` (`b4e35838`): `add(String, String)` and the same call
inside a `module` block both answer correctly there and wrongly on the 0183
branch, while `add(Int, Int)`, `eq`, `compare` and `show` are already wrong on
`main`.

**Fix.** Both lowering sites decline a *bare* name the unit binds to a
user-written function, using the same test inference uses — a `Statement::Function`
carrying a real span, since dispatch generation synthesises its instance bodies
and stubs with `Span::default()`. A **qualified** call still dispatches: it
names the class outright. The fix also closes the pre-existing `eq` / `compare` /
`show` / `add(Int, Int)` cases.

Regression coverage: `tests/programs/type_classes/user_function_shadows_class_method.flx`,
where the user's function and the class method disagree on every line.

Related: [KI-065](#ki-065) is the same collision at symbol resolution, and its
fix covered only a sibling member of an enclosing module.

### KI-083 — A top-level `let` cannot call a constrained function — FIXED 2026-09-05

**Severity:** Medium · **Area:** Core lowering / VM · **Verified:** 2026-09-05 · **From:** Proposal 0183, R6

**Fixed.** The dictionary globals were stored only after the whole program had
been compiled, so a top-level initializer — which runs at module load time —
read a `__dict_*` slot still holding `None`. They are now stored before the
first statement that can run, and again at the end so an instance declared
below a value definition is still complete. Pinned by
`tests/programs/type_classes/toplevel_constrained_call.flx`.

A top-level `let` whose initializer calls a function with a class bound fails at
run time. No generalization is involved — this reproduces on the current
compiler with the bound written out:

```flux
fn square<a: Num>(x: a) -> a { x * x }

let d = square(3)

fn main() with IO {
    print(d)
}
```

```
error[E1001]: Not A Function
Cannot call non-function value (got None).
  tl.flx:3:9
3 | let d = square(3)
  |         ^^^^^^
```

**Dictionary elaboration is not at fault.** The Core it produces is correct, and
passes the dictionary:

```
letrec square =
λ__dict_m8_466C6F772E4E756D_Num, x.
    let %t526 = __dict_m8_466C6F772E4E756D_Num.2
    %t526(x, x)

def d =
let %t527 = __dict_m8_466C6F772E4E756D_Num_Int(__dict_m8_466C6F772E416464_Add_Int)
  square(%t527, 3)
```

The failure is at run time: `square` is `None` when `d`'s initializer runs, so
the binding order between top-level value defs and rewritten `letrec` functions
is wrong. Isolating it:

| top-level `let` calls | dictionaries present | result |
|---|---|---|
| an unconstrained function (`x * x`) | no | works |
| an unconstrained, non-foldable function (`match` over a `List`) | no | works |
| an unconstrained function | yes | works |
| *(the constrained call moved inside `main`)* | yes | works |
| a constrained function, result annotated `Int` | yes | **fails** |
| a constrained function using `+` rather than `*` | yes | **fails** |
| **a constrained function** | yes | **fails** |

Row 3 rules out the prepended dictionary defs on their own; row 4 rules out the
constrained function on its own; row 2 rules out constant folding as the reason
the unconstrained cases pass. Neither annotating the result nor changing which
class is involved makes any difference.

So the failing combination is precisely *a top-level value def calling a
function that dictionary elaboration synthesized*.

**The callee is the dictionary constructor, not the user's function.** Tracing
the VM's `execute_call` at the point it rejects the callee:

```
[call] callee not a function: None num_args=1
```

One argument — so it is `__dict_..._Num_Int(__dict_..._Add_Int)`, not
`square(%t527, 3)`, which takes two. The reported span belongs to the enclosing
call, which is what made this look like a problem with `square`.

Established while investigating, to save the next attempt the detours:

- The VM path lowers through `lower_aether_program`, which carries its **own**
  copy of the seeding loop over `aether.defs()`. Instrumenting `lower_program`
  in the same file traces nothing.
- Lowering resolves the callee correctly: `bound_var` panics on a missing env
  entry, and it does not fire. The `None` is a *runtime* value, so a global slot
  was read before anything assigned it.
- `bind_function_id_in_items` returns `true` for the dictionary constructor, so
  a top-level item for it already exists. It is not the "synthesized function
  with no item" case.
- Binding the function's name to `IrExpr::MakeClosure(fn_id, [])` in the entry
  function, plus an `IrProgram.global_bindings` entry, **does not fix it** —
  and `IrProgram.global_bindings` appears never to be read by the VM backend.
  The compiler reads `symbol_table.global_bindings()`, which is a different
  structure. Whatever assigns a declared function's global slot is elsewhere,
  and that is the thing a synthesized function is missing.

The remaining question is narrow: *what assigns a top-level function's global
slot in the VM path, and why does a dictionary constructor miss it?*
`ir_lowering.rs` already special-cases `__dict_*` names to **define** their
symbols ("weren't predeclared during Phase 2, which only sees AST function
names") without giving them values, which is the strongest hint about where to
look.

`tests/parity/toplevel_pure_expression.flx` carries a comment describing the
same symptom for the native backend, so this is likely one bug seen from two
sides. It blocks Proposal 0183's R6, because generalizing unannotated
definitions turns almost every top-level helper into a constrained one.

### KI-081 — A class-method call emits its instance's context at variables nothing binds — FIXED 2026-09-04

**Severity:** Low · **Area:** Type classes / inference · **Verified:** 2026-09-04 · **From:** Proposal 0183, R6

Resolving a direct class-method call looks up the generated mangled `__tc_*`
function and instantiates its scheme, in order to constrain the caller's ambient
effect row against that function's row
([calls.rs](../src/ast/type_infer/expression/calls.rs),
`propagate_resolved_class_call_effects`). The instantiation also emitted the
scheme's *constraints* — the selected instance's context, `Eq<a>` for
`instance Eq<a> => Eq<List<a>>`.

Those constraints were unsolvable by construction. The instantiated signature is
used only for its effect row; its parameters are never unified with the call's
arguments, so the context landed on fresh variables nothing ever binds. Every
direct class-method call therefore left one predicate over `_` behind:

```flux
instance MyEq<a> => MyEq<List<a>> {
    fn meq(xs, ys) { true }
    fn mneq(xs, ys) { !meq(xs, ys) }     // one stuck MyEq<_> here
}

fn main() with IO {
    print(mneq([1], [1]))                // and one here
}
```

**Fixed 2026-09-04** by not emitting them. The obligation is not lost: the
call's predicate is emitted from the *argument* types by
`emit_class_method_predicate`, it resolves against that same instance, and
`solve_instance_evidence` checks the instance context as part of the evidence it
builds — so `mneq(["s"], ["s"])` with no `MyEq<String>` in scope is still
`E444`. Regression test
`a_class_method_call_enforces_its_instances_context` pins both directions.

The stdlib's stuck predicates fall from 11 to 9, with no diagnostic change
across all 1,305 programs in the repository.

### KI-080 — A match arm binds pattern variables against a fresh type, losing the scrutinee's type — FIXED 2026-09-04

**Severity:** Medium · **Area:** Type classes / inference · **Verified:** 2026-09-04 · **From:** Proposal 0183, R6

A contextual instance's method body raises obligations over a type variable
that is not the instance's own, so the context cannot discharge them. The
program still runs — dispatch resolves separately — but the predicates never
reach a terminal state, and they are the bulk of what
[Proposal 0183](proposals/0183_constraint_solver_terminal_states.md) is trying
to escalate.

```flux
class MyEq<a> {
    fn meq(x: a, y: a) -> Bool
}

instance MyEq<Int> {
    fn meq(x, y) { x == y }
}

instance MyEq<a> => MyEq<List<a>> {
    fn meq(xs, ys) {
        match xs {
            [h1 | t1] -> match ys {
                [h2 | t2] -> meq(h1, h2) && meq(t1, t2),
                _ -> false
            },
            _ -> true
        }
    }
}

fn main() with IO {
    print(meq([1, 2], [1, 2]))
}
```

Prints `true`, and leaves three predicates undischarged. Traced with
`FLUX_STUCK_TRACE=full`, and with the enclosing scope printed at the point
`classify_constraint` gives up:

```
scope=WholeProgram want=[Var(10827)]                 givens=[("MyEq", [Var(10821)])] quant=[10821, 10822]
scope=WholeProgram want=[App(List, [Var(10827)])]    givens=[("MyEq", [Var(10821)])] quant=[10821, 10822]
```

The implication is built correctly: the instance context *is* in scope as a
given, and the method's variables are quantified. But the body's `h1` has type
`Var(10827)` while the instance declared `Var(10821)`, and `10827` is not in the
quantified set at all. `entailed_by_givens` compares type arguments
syntactically, so `MyEq<10827>` cannot match `MyEq<10821>` and the predicate is
recorded stuck.

**Root cause — match-arm scrutinee isolation.** The instance machinery is not
at fault: the synthesized `__tc_*` function binds its parameters correctly
(`params=[Var(10822), App(List, [Var(10821)]), App(List, [Var(10821)])]`). The
connection is lost inside the `match`.

`arm_pattern_scrutinee_ty`
([control_flow.rs](../src/ast/type_infer/expression/control_flow.rs)) returns a
fresh fallback variable instead of the scrutinee's type whenever
`should_isolate_match_arm_scrutinees` says the arms disagree on pattern family:

```rust
if isolate_arm_scrutinees {
    self.alloc_fallback_var()
} else {
    scrutinee_ty.clone()
}
```

`match xs { [h | t] -> ..., _ -> ... }` mixes a `Cons` arm with a
non-constraining one, so each arm binds against a fresh variable that "unifies
with anything" — the comment on `should_isolate_match_arm_scrutinees` says so
outright. `h` therefore gets a variable unrelated to the element type of `xs`,
and every predicate raised on `h` is over a variable no context can discharge.

Reproduced with no instance machinery at all:

```flux
fn direct<a: MyEq>(x: a) -> Bool { meq(x, x) }

fn viapat<a: MyEq>(xs: List<a>) -> Bool {
    match xs {
        [h | t] -> meq(h, h),
        _ -> true
    }
}
```

```
[emit] MyEq [Var(10824)] origin=ExplicitBound   at 9:13     [emit] MyEq [Var(10824)] origin=MethodCall at 9:35
[emit] MyEq [Var(10827)] origin=ExplicitBound   at 11:13    [emit] MyEq [Var(10830)] origin=MethodCall at 13:19
```

`direct` raises its obligation over the *same* variable as its bound; `viapat`
raises it over a fresh one. The parameter is bound correctly
(`params=[App(List, [Var(10827)])]`) and the pattern then sees
`scrut=Var(10829)`.

**Why no program misbehaves today.** The declared bound is still emitted at each
call site, so a missing instance is caught there — `viapat(["s"])` reports
`E444` correctly. The stale predicate is redundant rather than unsound, which is
why this has gone unnoticed. It matters because it is most of what Proposal 0183
would escalate, and escalating it would produce errors on correct programs.

**Fixed 2026-09-04.** Only the head constructor and its arity decide a pattern
family — `List<a>` is as much a list as `List<Int>` — so the check that decides
whether the arms already agree no longer requires the scrutinee to be fully
concrete. `concrete_scrutinee_matches_family` became
`scrutinee_head_matches_family`: it resolves the scrutinee through the current
substitution and matches its head, and a scrutinee whose head is still unknown
(a bare variable) matches nothing and so continues to isolate, which is what
kept `Some` and `Left` arms from constraining one another in the first place.

The stdlib's stuck predicates fall from 15 to 11, and the reproduction above
loses both of its instance-body predicates, with **no diagnostic change across
all 1,305 programs** in the repository. Regression tests
`a_pattern_variable_keeps_the_scrutinees_element_type` and
`a_pattern_variable_from_a_concrete_scrutinee_is_still_checked` in
[typeclass_baseline_tests.rs](../tests/type_inference/typeclass_baseline_tests.rs)
cover both directions.

### KI-077 — Superclass evidence for a contextual superclass instance is built from the wrong dictionary — FIXED 2026-09-03

**Severity:** High · **Area:** Type classes / dictionary passing · **Verified:** 2026-09-03 · **From:** Phase 1 of the type-class audit

An instance whose superclass obligation is discharged by a *contextual*
instance builds its superclass slot from whichever context dictionary names the
same class, without checking that the type arguments agree:

```flux
class Base<a> { fn base(x: a) -> Int }
class Base<a> => Mid<a> { fn mid(x: a) -> Int }

instance Base<Int> { fn base(x) { x } }
instance Base<a> => Base<List<a>> { fn base(xs) { 9 } }
instance Base<a> => Mid<List<a>> { fn mid(xs) { base(xs) } }

fn call_mid<a: Mid>(x: a) -> Int { mid(x) }
fn main() with IO { print(call_mid([1, 2])) }   // E1000: want=4, got=2
```

`Mid<List<a>>` owes evidence for `Base<List<a>>`. Its context supplies
`Base<a>`, which is a different predicate, but `superclass_evidence_expr`
([dict_elaborate.rs](../src/core/passes/dict_elaborate.rs)) matches a context
entry on the class alone — `position(|&class_id| class_id == superclass)` — so
the `Base<a>` dictionary lands in the slot. The correct evidence is the
contextual instance applied to it: `__dict_Base_List<a>(__dict_Base)`.

Two things go wrong together, and the Core dump shows both:

```
def __dict_Mid_List<a> = λ__dict_Base. MakeTuple(__dict_Base, ...)
letrec __tc_Mid_List<a>_mid = λ__dict_Base, __dict_Base_1, __dict_Base, xs. ...
```

The tuple's leading slot holds the wrong dictionary, and the instance method was
given three dictionary parameters for one context predicate. The call therefore
fails on arity before the wrong evidence can be observed — which is the only
reason this is loud rather than silent.

Validation is not at fault: `validate_superclass_obligations_for`
([class_env.rs](../src/types/class_env.rs)) accepts the program correctly,
because `Base<List<a>>` really does have an instance. The defect is entirely in
evidence *construction*, and it has an AST-side twin: `dictionary_slot_names`
names `__dict_Base_List<a>` without applying its context.

The context-free spelling works — an instance that omits the `=>` context
altogether has its superclass slot filled from the plain dictionary of the
superclass instance, which `tests/programs/type_classes/superclass_evidence_without_context.flx`
locks. Only the contextual case is broken.

### KI-015 — A class whose variable appears only in the return position cannot dispatch — FIXED 2026-09-02

**Severity:** Medium · **Area:** Type classes / dispatch · **Verified fixed:** 2026-09-02 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

Dispatch used to select an instance from the *first argument's* type, so a class
whose type variable appeared only in the return position resolved against the
parameter type and failed:

```flux
class Parse<a> { fn from_text(text: String) -> Result<a, String> }
instance Parse<Int> { fn from_text(text) { Ok(len(text)) } }

fn read_int(t: String) -> Result<Int, String> { from_text(t) }
// error[E444]: No instance for `Parse<String>`   ← the parameter type, not `Int`
```

**Fixed by Proposal 0179 Stage 4**, which was never recorded here. A class-method
call now derives its predicate from the positions the *class declaration* puts
its parameters in, reading each from whichever argument — or from the result —
actually carries it (`class_param_bindings`,
[class_predicate.rs](../src/types/class_predicate.rs); `try_resolve_class_call`,
[lower_ast/mod.rs](../src/core/lower_ast/mod.rs)). That subsumed and removed the
hardcoded `Decode.decode` special case this entry described, so the general rule
it asked for is the rule in force.

Verified 2026-09-02 on both backends: the repro above prints `4`; two instances
distinguished only by the expected result select correctly through a return type
*and* through a `let` annotation; and a polymorphic forwarder
`fn read_any<a: Parse>(t: String) -> Result<a, String>` resolves at its call
site. `tests/programs/type_classes/result_directed_resolution.flx` locks the shape.

[KI-058](#ki-058) later extended the annotation channel to an annotation naming
the enclosing signature's own rigid parameter, which had converted to a nominal
type of the same name.

**One shape remains unresolvable, and is reported rather than guessed.** A
function constrained twice on one class, whose method is distinguished only by
its result, cannot say which of its two dictionaries it means — selection reads
argument types, and neither backend has the call's expected type. That is
`E485`, covered by
`tests/programs/compiler_errors/result_directed_ambiguity_e485.flx`. The workaround
this entry recorded still applies there: reify the choice as a value, as
`Flume.Manifest` does with a `Reader<a>` record, which also composes further
than an instance head can (`array_of(element: Reader<a>) -> Reader<List<a>>`
needs no higher-kinded types).

### KI-011 — Re-wrapping `Err(e)` into a `Result` with a different success type fails inference — FIXED 2026-09-11

**Severity:** Medium · **Area:** HM inference · **Verified:** 2026-08-24 · **Fixed:** verified 2026-09-11

The standard error short-circuit — match a `Result`, pass `Err` through
unchanged, produce a different success type — does not infer:

```flux
fn inner() -> Result<Int, String> { Ok(1) }

fn outer() -> Result<Bool, String> {
    match inner() {
        Ok(_)  -> Ok(true),
        Err(e) -> Err(e),      // error[E430]: Could Not Infer Concrete Type
    }
}
```

The declared return type of `outer` fixes both parameters, so the `Err(e)` arm
should unify against `Result<Bool, String>`. Arm order makes no difference, and
annotating the re-wrapped value via an intermediate `let` does not help either.

**Workaround:** chain with `Flow.Result.and_then_result` / `map_result`, which
thread the error without an explicit re-wrap:

```flux
Result.and_then_result(step_one(), \x ->
    Result.map_result(step_two(), \y -> combine(x, y)))
```

**Why it matters:** this is the ordinary shape of any multi-step parser, so it is
hit constantly rather than rarely. `Flume.Version.parse` is written in the
combinator form for exactly this reason. The workaround reads acceptably for two
or three steps and poorly beyond that, which will press harder in
`Flume.Manifest`, where a TOML parser chains many more.

**A module can carry the defect invisibly (verified 2026-08-24).** For a
function in an *imported* module the check runs only under `flux --test`, so a
module full of `Err(e) -> Err(e)` compiles, runs, and produces correct output
under `flux run`, then fails to compile the moment a test fixture imports it:

```sh
$ flux run demo.flx            # imports Mini, which re-wraps Err — works
$ flux --test demo.flx         # error[E430] at Mini.flx, in the imported module
```

`--test` turns on strict mode, and `effective_module_strictness` exempts only
`Flow.*`; every other imported module is validated. `--strict` on a plain run
does *not* reproduce it, so strict mode alone is not the trigger — the test path
is. The practical consequence is that the workaround must be applied when the
code is written, because a green `flux run` is not evidence the module is clean.

Reconstructing the payload rather than forwarding it also avoids the error
(`Err(message) -> Err(message + "")` infers), which is further evidence the
failure is about the *forwarded binding* and not the surrounding types.

**No longer reproduces (2026-09-11).** The program above — the entry's own
repro, unchanged — compiles and runs. `outer`'s declared return type fixes both
parameters and the `Err` arm unifies against `Result<Bool, String>`, which is
what this entry said should happen and did not.

The fixing change was not identified. This was found by re-testing every gap
while building `tests/programs/generics/`, not by a deliberate fix, so the date above
is when it was verified fixed rather than when it was fixed. The workaround and
the `--test`-only visibility note above are kept for anyone reading an older
tree. Pinned by
`tests/programs/generics/working/accepts/data_result_err_rewrap.flx`, so a regression
is a snapshot diff rather than a rediscovery.

### KI-070 — A lambda's parameter or return annotation cannot name an enclosing rigid type parameter — FIXED 2026-09-11

**Severity:** Medium · **Area:** Type inference, annotations · **Verified:** 2026-09-02 · **Fixed:** verified 2026-09-11 · **From:** [0179](proposals/implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md)

```flux
fn outer<a>(x: a) -> a {
    let f = \y: a -> y      // `a` here is a nominal type, not `outer`'s parameter
    f(x)
}
```

The sibling of [KI-058](#ki-058), left open when that was fixed. `infer_lambda_expression`
([lambda.rs](../src/ast/type_infer/expression/lambda.rs)) builds an explicitly
empty `type_params` map and passes it to both `infer_and_bind_parameter_types`
and `infer_return_type_with_optional_annotation`; `check_lambda_expression`
([checked.rs](../src/ast/type_infer/expression/checked.rs)) does the same in
check mode. So a lambda annotation naming `a` converts to
`TypeConstructor::Adt("a")` rather than the enclosing signature's rigid
variable, exactly as `let` annotations did.

The fix is the one KI-058 used: read the top of
`InferCtx::signature_type_params` instead of an empty map. It was scoped out
deliberately rather than missed — the `let` path is what unblocked Stage 4, and
the lambda path has no known consumer waiting on it.

**No longer reproduces (2026-09-11), and the repro above never ran.** Two
separate things were wrong with this entry.

First, `\y: a -> y` is a parse error — `error[E034]: Missing Lambda Arrow` —
because a lambda parameter annotation needs parentheses. So the snippet above
never reached inference at all, and whatever was observed in 2026-09-02 was not
observed through it. Written correctly:

```flux
fn outer<a>(x: a) -> a {
    let f = \(y: a) -> y
    f(x)
}

fn main() with IO { print(outer(1)) print(outer("s")) }
```

Second, that program compiles and prints both lines. If the annotation still
converted to `TypeConstructor::Adt("a")`, `f(x)` would be a mismatch and `outer`
could not be used at two instantiations — so the annotation is reaching the
enclosing signature's rigid variable.

The fixing change was not identified; this was found by re-testing while
building `tests/programs/generics/`. Pinned by
`tests/programs/generics/working/accepts/annot_lambda_names_rigid_param.flx`.

### KI-095 — A field predicate whose receiver is bound by a match arm is never determined — FIXED 2026-09-09

**Severity:** Medium · **Area:** Type inference / proposal 0184 · **Verified:** 2026-09-09 · **Fixed:** 2026-09-09 · **From:** Proposal 0185 stage 5 (E1)

`r.v` where `r` is bound by a *match arm* pattern reports `E490` even when the
call site says exactly what the receiver is:

```flux
data Box { Box { v: Int } }

fn head_v(rs) {
    match rs {
        [r | _] -> r.v,
        _ -> 0
    }
}

fn main() with IO { print(head_v([Box { v: 7 }])) }
```
```
error[E490]: Unresolved Field Receiver
Cannot tell which type this is, so the field `v` cannot be resolved. Inferred receiver: `_`.
```

The program is unambiguous: `head_v` has one call, at `List<Box>`.

**What separates the working cases from the broken one.** Three neighbouring
shapes all compile, which is what narrows it:

| receiver | result |
|---|---|
| a direct parameter (`fn inner(r) { r.v }`) | works |
| a direct parameter, self-recursive helper | works |
| `let (r, _) = pair` destructuring | works |
| **a match-arm pattern (`[r \| _] -> r.v`)** | **`E490`** |

So it is neither nesting nor recursion. `decide_quantification` pins the
*receiver's* variable, which stops the binding generalizing over it and is what
lets a call site determine a direct parameter. A match-arm binding introduces a
fresh variable for `r` that is related to the scrutinee's element type by the
match rather than being it, so pinning `r` leaves the scrutinee's variable
quantified: the call instantiates a copy, `r`'s own variable is determined by
nothing, and the whole-program discharge reports it.

**Why it was not noticed.** Nothing in `lib/Flow` or the test suite accesses a
named field through a match-arm binding, so 0184 shipped over it.

**How it surfaced.** Proposal 0185 stage 5 (E1) converts tuple projection onto
the same predicate, and the standard library *is* full of that shape —
`Flow.Array`'s `update_many_go` and `accum_go` both match a list of pairs and
project `p.0` / `p.1`. Applying the field-predicate template to tuples turns
this latent defect into six errors compiling the standard library, so **E1 is
blocked on this**: the machinery it copies has a hole that tuples hit
immediately and records never did.

The reproduction above is on shipped `main`, with no part of E1 applied.

**Cause, and it is not where the pin is.** Two decisions in
`infer_match_expression` ([control_flow.rs](../src/ast/type_infer/expression/control_flow.rs))
compound. `propagate_match_scrutinee_constraint` declines to propagate the arms'
shared pattern family whenever *any* catch-all arm is present, so an unresolved
scrutinee stays unresolved; `should_isolate_match_arm_scrutinees` then sees a
scrutinee whose head matches no family and isolates the arms — binding each
against a fresh variable that, in its own words, "unifies with anything". The
receiver `r` is therefore related to the scrutinee by nothing, and pinning it
pins a variable no call site can reach.

**Fix.** Propagate to an *unresolved* scrutinee even with a catch-all present —
`[r | _]` can only match a list whatever the catch-all covers, so there is
nothing to contradict — and decide isolation against the propagated scrutinee
rather than the pre-propagation one. Isolating on the strength of ignorance the
propagation just removed is what bound the arms to fresh variables. A resolved
scrutinee keeps the old behaviour exactly, which is what preserves KI-072's
requirement that a mismatched ADT constructor still be reported.

Pinned by `match_arm_bound_receiver_is_determined_by_its_call_site` and
`mixed_pattern_families_still_do_not_constrain_one_another` in
`tests/type_inference/type_inference_tests/`. `CACHE_EPOCH` 47 → 48: a binding
of this shape now infers a type where an epoch-47 compiler reported `E490`.

**This unblocks E1** (0185 stage 5), whose work is on
`wip/e1-tuple-projection-predicate`.

### KI-096 — A recursive group's predeclared monotype is never unified with what the member infers — FIXED 2026-09-09

**Severity:** Medium · **Area:** Type inference / binding groups · **Verified:** 2026-09-09 · **Fixed:** 2026-09-09 · **From:** Proposal 0185 stage 5 (E1), second attempt

A member of a mutually recursive group is predeclared at `Scheme::mono(v)` so
its siblings can refer to it. When that member is then inferred, its result is
**bound over the top of `v`** rather than unified with it, so `v` stays an
unconstrained variable — and any sibling that had already referred to the member
holds a type nothing will ever resolve.

Ordinary uses survive this, because a call unifies argument and result types at
the call site. A *projection* does not: it needs the receiver's type to be
known, so it is where the missing connection becomes visible.

```flux
data Pair { Pair { a: Int, b: Int } }

fn go(n, acc) {
    if n <= 0 { Pair { a: acc, b: 0 } }
    else {
        let r = step(n)
        go(n - 1, acc + r.a)
    }
}

fn step(n) { go(n - 1, 0) }

fn main() with IO { print(go(3, 0).a) }
```
```
error[E490]: Unresolved Field Receiver
Cannot tell which type this is, so the field `a` cannot be resolved. Inferred receiver: `_`.
```

Note `main`'s own `go(3, 0).a` resolves. Only the *within-group* reference fails,
which is what points at the predeclared slot rather than at `go`'s type.

**Cause.** `finalize_and_bind_function_scheme`
([function.rs](../src/ast/type_infer/function.rs)) builds `fn_ty` from the
inferred parameter and return types and calls `env.bind_with_span` — it never
unifies `fn_ty` with the monotype `infer_binding_group` predeclared. The
standard binding-group algorithm is *bind at a monotype, infer the bodies,
**unify**, then generalize the group*; the unify step is missing, so the
monotype and the inferred type are two unrelated things.

Adding a complete signature to both functions fixes it, because
`declared_fn_scheme` then predeclares the real type instead of a fresh variable.

**Fix, in two parts.** The first was the missing algorithm step; the second was
found because the first alone did not repair the reproduction.

1. *Close the loop with the predeclaration.* `finalize_and_bind_function_scheme`
   now unifies the finished function type with the placeholder the group
   predeclared, when the innermost scope holds one. The placeholder is
   recognised by its **stored** shape — no `forall`, a bare variable — not by
   resolving it through the substitution, because a sibling's call has usually
   already unified that variable with a function type by then. The check is
   restricted to the innermost scope so a nested `fn` shadowing an outer
   function of the same name is not tied to it — [KI-088](#ki-088)'s failure
   mode, in a different pass.

2. *Read the environment through the substitution.* Fixing (1) left the
   reproduction failing, and removing the intervening `let` made it pass — which
   pointed at generalization rather than at the group. `TypeEnv::free_vars`
   reads each scheme **as stored**, so a binding held as `Scheme::mono(Var(v))`
   contributes only `v`, never the type `v` has since been unified with. The
   variables inside that type look free in nothing, so the `let` quantifies
   them, binds a fresh variable at every use, and its value's type is again
   determined by nothing. `TypeEnv::free_vars_through` resolves through the
   substitution, and `infer_let_binding` uses it.

Part (2) narrows `let` generalization, which is the risk the 0186 plan names
first. Measured: 431 tests across ten suites, no change.

Pinned by `a_recursive_group_member_resolves_its_siblings_result` and
`a_recursive_group_member_resolves_an_inline_sibling_projection` in
`tests/type_inference/type_inference_tests/` — the second isolates part (1),
since it has no `let` to generalize.

**It blocked E1 a second time, and no longer does.** 0185 stage 5 converts tuple projection onto
the same predicate, so `r.0` in this shape becomes `E491` where it used to
compile, and an example program had exactly this shape. It compiled before only because the old code unified an unresolved
receiver with a *guessed* tuple shape, which is to say it was typed by luck
rather than by inference. Both of E1's blockers ([KI-095](#ki-095) and this) are
pre-existing holes in what it copies, not defects in the conversion.
