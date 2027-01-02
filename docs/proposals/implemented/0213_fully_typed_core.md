- Feature Name: Fully typed Core, with effect rows checked as limits
- Start Date: 2026-12-19
- Status: Implemented (each phase's outcome is in [Phases and tasks](#phases-and-tasks))
- Proposal PR:
- Flux Issue:
- Depends on: 0104 (Flux Core IR), 0157 (explicit Core types), 0158 (its
  execution record)

## Summary
[summary]: #summary

Core becomes System F with effect rows. Every binder carries a type, type
abstraction and application are explicit nodes, and every function type
carries the effect row inference already computes. A typed lint checks the
program after lowering and after every Core pass, and a failure is a hard
error that names the pass. Each binder's runtime representation is derived
from its type by one function, and types are erased at one boundary, after
explicit boxing.

The structure is GHC's: inference records every instantiation, lowering writes
it into Core, the lint re-checks every pass in the whole test suite, and
representation is read off the type. The content of the types is Flux's own,
which for effects means Koka's rows. Rows are checked as **limits**, not kept
exact: a body may perform no more than its row says, and a function with a
smaller row may be used where a larger one is expected. A row that says too
much stays correct, so passes don't have to keep rows exact.

The work is six phases, 0 to 5, each closed by a gate on the parity corpus and
the fuzzer, and each split into tasks in [Phases and tasks](#phases-and-tasks).

## Motivation
[motivation]: #motivation

Both backends consume the same Core and the same Aether, so a pass that
produces wrong Core gives both of them the same wrong program, and parity
cannot see it. Today the only check on Core is structural
(`src/core/passes/lint.rs`): scope, duplicate binders, parameter-list lengths
and empty cases. It cannot see a wrong type, a wrong arity, a wrong dictionary
or an unhandled effect.

Proposal 0157 removed `CoreType::Dynamic`, but it left Core types optional:

- `CoreBinder` (`src/core/mod.rs:29`) carries only `rep: FluxRep`, which
  defaults to `TaggedRep`.
- `Lam.param_types` is `Vec<Option<CoreType>>` and may be empty;
  `Lam.result_ty`, `Case.join_ty` and `CoreDef.result_ty` are `Option`.
- There is no type abstraction or application. `try_from_infer` wraps any
  function type with free variables in a `Forall` it makes up, and drops the
  effect row (`src/core/mod.rs:156-170`).
- Inference instantiates a scheme at each use and keeps only the monotype
  (`src/ast/type_infer/expression/mod.rs:20`). Generalised schemes are
  recorded by span (`binding_schemes_by_span`) and never reach lowering.
- A dictionary is a `MakeTuple` with a `BoxedRep` binder and no type
  (`src/core/passes/dict_elaborate.rs:245-275`). Dictionary parameters are
  padded with `None`, so a definition's `result_ty` disagrees with its
  lambda's arity.
- Every production caller of lowering passes `None` for the effect
  operations' signatures (`src/compiler/mod.rs:2074`, `src/cfg/mod.rs:166`),
  so handler parameters are untyped and `resume_ty` is a placeholder.
- Passes make binders without types: ANF guesses each temporary's
  representation from its shape and patches it afterwards
  (`src/core/passes/anf.rs:87`); the evidence pass builds untyped lambdas and
  reuses a handler's `resume` binder at a different type
  (`src/core/passes/evidence.rs:111-124`); `canonicalize` merged
  `App(App(f, a), b)` into `App(f, [a, b])` whatever `f`'s arity (KI-183,
  fixed on 2026-12-21).

Known issues show what this costs. Each of these was, or is, a wrong value
type, arity or dictionary in Core, which a typed lint would likely have
reported before either backend ran:

| KI | Status | What was wrong in Core |
| --- | --- | --- |
| KI-097 | open | a top-level `Float` recorded as `List<Int>` |
| KI-183 | fixed | a one-parameter function applied to two arguments |
| KI-090 | open | a constrained function passed as a value loses its dictionary |
| KI-216 | fixed | a generic function lowered with an `Int` parameter, also used at `String` |
| KI-217 | fixed | a module function took another function's scheme |
| KI-175 | fixed | a call given two dictionaries |
| KI-077 | fixed | a superclass slot filled from the wrong dictionary |

The ratings are judgements from each issue's description; nobody has run a
typed lint on these programs.

Core's lack of effect information also costs optimisation. `is_pure` and
`can_discard` (`src/core/passes/helpers.rs:336, 392`) return `false` for
every `App`, because Core can't tell a call to a pure function from any other
call. The simplifier can't drop an unused call, share two equal ones, or move
one, however pure the callee is.

### What GHC and Koka do

GHC's Core is System FC. A variable stores its type
(`compiler/GHC/Types/Var.hs:279`), type application is `App e (Type ty)`, and
`Case` caches its result type. The typechecker records every instantiation as
a wrapper (`WpTyApp`, `WpEvApp`; `Tc/Types/Evidence.hs:288-308`), and the
desugarer translates wrappers into Core mechanically
(`HsToCore/Binds.hs:1608-1638`). Core Lint (`Core/Lint.hs`) re-checks the
program after the desugarer and after every optimiser pass
(`Core/Opt/Pipeline.hs:487`). It is off by default, and the testsuite turns it
on for every test (`testsuite/mk/test.mk:40`). Representation is read off the
type by `typePrimRep` (`Types/RepType.hs:586`), which both the native code
generator and the bytecode backend call. A function type also carries a
multiplicity for linear types (`ft_mult`, `Core/TyCo/Rep.hs:221`), which Lint
checks only on the desugarer's output, because the optimiser does not keep it
exact (Note [Linting linearity], `Core/Lint.hs:3141`).

GHC's Core has no effect rows, but it is not blind to effects: Haskell puts
them in types through monads, and `IO` is state passing
(`newtype IO a = IO (State# RealWorld -> (# State# RealWorld, a #))`,
`libraries/ghc-internal/src/GHC/Internal/Types.hs:576`). Flux has no monads,
so a Flux Core with value types only would see no effects at all.

Koka's Core is System F with an effect row on every function type
(`src/Core/Core.hs:712-728`, `src/Type/Type.hs:95`), produced directly by
inference. Koka keeps rows exact, because its runtime depends on them: its
evidence is a vector indexed by row position, and widening a row is an `.open`
cast that becomes code (`Core/OpenResolve.hs:128-200`). Its checker
(`src/Core/Check.hs`) is opt-in (`--checkcore`), reports warnings rather than
errors (`Check.hs:53`), does not check the effects a body performs
(`Check.hs:195-208`), and is commented out of the test suite
(`test/Spec.hs:30`). Wrong Core built up while it was off; a series of fixes
in late 2026 (8a0e823a, b04eeee6, 351b938e) removed some of it.

This proposal takes GHC's structure and Koka's rows, and avoids both pain
points: rows are limits, so no pass has to keep them exact, and the lint is a
hard error in the whole test suite from the first day.

## Guide-level explanation
[guide-level-explanation]: #guide-level-explanation

Nothing changes for Flux programmers. For contributors, four things change.

**Every binder has a type.** A pass that creates a binder must say its type:

```rust
let tmp = CoreBinder::new(id, name, ty); // ty: CoreType, required
```

Most passes get the type from `type_of(expr)`, which computes the type of a
Core expression structurally, as GHC's `exprType` does.

**Polymorphism is explicit, effects included.** A polymorphic definition is a
`TyLam`, and each use of it is a `TyApp`. Effect variables are type variables
of kind `Effect`:

```text
map : forall a b (e: Effect). ((a) -> b with e, List<a>) -> List<b> with e
map = TyLam [a, b, e] (Lam [f: (a) -> b with e, xs: List<a>] ...)

main = App (TyApp map [Int, String, <>]) [show, ints]
```

Inlining or specialising `map` at those arguments beta-reduces the `TyApp` by
extending a type substitution, so specialisation and inlining share one
mechanism.

**Rows are limits.** A function whose row is `<Read>` may perform `Read` and
nothing else. A pure function, row `<>`, may be passed where a function with
row `<Read>` is expected; no cast is needed. A pass that removes a handler or
inlines a call may leave a row larger than it needs to be, and the program is
still correct.

**A broken invariant fails at the pass that broke it.** With
`--verify-each` (or `FLUX_VERIFY_EACH=1`), the typed lint runs after every
pass:

```text
error[E998]: Core lint failure after `spec_args` in `go`
  argument 2 of `step` has type String, but `step` takes Int
```

The test suite runs with `FLUX_VERIFY_EACH=1`, so a pass that breaks typing
fails its tests, whichever backend runs them.

## Reference-level explanation
[reference-level-explanation]: #reference-level-explanation

### Architecture

```text
 source ── parse ── AST ── HM inference
                             │ records, all keyed by ExprId:
                             │   the type of each expression
                             │   the type arguments at each use (effects included)
                             │   the scheme of each generalised binding
                             ▼
 ┌──────────────── typed Core: System F + effect rows ─────────────────────┐
 │ lowering: TyLam / TyApp, typed binders, typed Perform / Handle / resume │── typed lint
 │ simplify rounds, spec_args                                              │── typed lint after each pass
 │ evidence, handle_frame, ANF                                             │── typed lint after each pass
 │ Aether: worker choice, explicit boxing   (rep_of(ty) decides reps)      │── typed lint
 └────────────────────────────── types erased here ────────────────────────┘
                             │
   Aether: borrow inference, dup/drop, reuse, FBIP   ── Aether contract
                             │
              ┌──────────────┴──────────────┐
      CFG ── validate_ir             LIR ── lir::verify
      bytecode VM                    LLVM
```

Everything inside the box is typed and checked by the typed lint. Everything
below it carries representations and is checked by the checks that exist
today: the Aether contract (`src/aether/verify.rs`), `validate_ir`
(`src/cfg/validate.rs`) and `lir::verify` (`src/lir/verify.rs`). This is GHC's
shape: typed Core, then STG and Cmm checked on representations.

### The type language

`CoreType` (`src/core/mod.rs:84`) becomes total:

- `Abstract` and `UnsupportedApp` go. A type constructor applied to
  arguments, including a higher-kinded type variable, is `App(head, args)`.
- Type variables carry a kind: `Type`, `Effect`, or an arrow between kinds.
- `Function(params, row, result)`. A row is a set of effect labels and an
  optional tail variable of kind `Effect`, the same shape as inference's
  `InferEffectRow` (`src/types/infer_effect_row.rs:27-31`).
- `Forall(vars, body)` appears only where a scheme is quantified: a
  definition's type, a `TyLam`'s type, and a polymorphic method field in a
  dictionary type.

Types are interned: a binder holds a small id into a type table, so carrying a
type on every binder costs little memory, and comparing two types is cheap.

### Nodes

| Node | Change |
| --- | --- |
| `CoreBinder` | gains `ty`; `rep` stays until [Representation](#representation) |
| `Lam` | `param_types` goes, since each parameter binder carries its type; `result_ty` becomes derivable and goes; the lambda's row comes from its type |
| `TyLam { vars, body }` | new |
| `TyApp { expr, tys }` | new; effect arguments are rows |
| `Case` | `result_ty`, required, replacing `join_ty` |
| `Con`, `CorePat::Con` | carry type arguments |
| `PrimOp` | typed by a signature table, effects included; generic operations (`Add`, `Eq`) take type arguments |
| `Perform` | carries the operation's type arguments; its parameter and result types come from the effect declaration |
| `Handle` | carries its result type; each clause's `resume` binder has type `op_result -> handle_result` |
| `CoreDef` | `ty`, the full type including dictionary parameters and the row |
| `CoreDef.binder_types` | goes |

Data declarations become a typed table of constructors and field types,
built once and shared by lowering, the lint and `type_of`.

### Dictionaries

Each class gets a generated dictionary type: a data type with one field per
method, where a method that is polymorphic beyond the class's own parameter
has a `Forall` field. A superclass is a field holding the superclass's
dictionary. Dictionary parameters, dictionary arguments and `TupleField`
method selections are then typed like any other value, so a dictionary of the
wrong class, a missing one or an extra one is a type error.

### Producing typed Core

Inference keeps two records, both keyed by `ExprId`:

- at each use of a polymorphic name, its type arguments in the order of the
  scheme's quantifiers, effect variables included, taken from the mapping
  `scheme.instantiate` already returns;
- at each generalised binding, its scheme.

They are zonked with the rest of `expr_types` (`resolve_expr_types`) and
passed to lowering beside `hm_expr_types`. Lowering writes `TyLam` at each
generalised binding and `TyApp` at each use, as GHC's desugarer writes them
from wrappers. Imported definitions take their schemes from the module
interface, which already stores them (`src/types/module_interface.rs:155`).

A missing type in lowering is an internal compiler error, never a
`TaggedRep` default. During migration it is counted instead (task 0.4).

### Keeping types through the passes

- `type_of(expr)` computes a type from the binder types and the node.
- Substitution gets a type part. Beta-reducing `TyApp(TyLam(vars, body),
  tys)` extends it, and substituting into a binder rewrites the binder's type.
- Rows need no upkeep for correctness: a pass may leave a row larger than
  necessary.
- `canonicalize` never merges nested applications: Flux has no partial
  application, so `f(a)` in `f(a)(b)` is a whole call (KI-183, fixed before
  Phase 2).
- `spec_args` computes each copy's type from its new parameters instead of
  copying the original's.
- The evidence pass types each evidence lambda from the operation's
  signature and creates a fresh `resume` binder for it instead of reusing the
  handler's at a different type.
- ANF types each temporary with `type_of`, which makes `type_call_results`
  unnecessary.
- `dict_elaborate` types dictionaries with the generated dictionary types.

### The typed lint

The lint extends `src/core/passes/lint.rs`. Its value rules:

1. every variable is in scope, with its binder's type;
2. each argument's type matches the parameter's, and the number of arguments
   matches the function's type;
3. each type argument matches its quantifier's kind, and the body is checked
   under the substitution;
4. a `let` binder's type matches its right-hand side, and a definition's
   type matches its body;
5. the scrutinee matches each pattern, and every alternative has the case's
   result type;
6. a primitive's arguments and result match its signature, and a
   constructor's fields match its declaration;
7. a `Perform`'s arguments and result match the operation, and a clause's
   `resume` type matches its `Handle`;
8. until Phase 5, each binder's `rep` equals `rep_of(ty)`. Since then a binder
   in Core has no `rep`, and the rule is gone.

Its effect rules, all checks of containment, written `⊆`:

9. the effects of a lambda's body are contained in the lambda's row. The
   effects of an expression are those of its `Perform`s, plus the rows of the
   functions it calls, minus those discharged by an enclosing `Handle`;
10. a definition's body is contained in the row of its type;
11. where a function value is passed, bound or returned at a function type,
    its row is contained in the expected row: rows are compared covariantly
    in results and contravariantly in parameters;
12. a row with a tail variable is contained in another only when the other
    has the same tail.

`Panic` is treated as inference treats it: it is allowed in any body without
appearing in the row (`src/ast/type_infer/effects.rs:272, 370`).

The lint runs where `core_lint_stage` runs today (`src/core/passes/mod.rs:577`):
after lowering, after each simplifier round and after normalisation. Under
`--verify-each` it also runs after every pass (`check_pass`,
`src/core/passes/mod.rs:625`). A failure is the existing `E998
CORE_LINT_FAILURE`, naming the pass, the definition and the rule.

An exemption is allowed only for an open known issue: it names the pass and
the rule, cites the KI with an `@KI-nnn` tag, and goes when the KI is fixed.
`cargo xtask tidy` checks that every exemption cites an open KI.

*Since 2027-01-02 there are no exemptions, and nothing in Core or `tidy` that
would allow one.*

### Effect rows checked as limits
[effect-rows-checked-as-limits]: #effect-rows-checked-as-limits

Rows are upper bounds on what code may do. Three consequences:

- **No casts.** A function with a smaller row is accepted where a larger one
  is expected (rule 11). Koka needs its `.open` cast because its evidence is a
  runtime vector indexed by row position. Flux's calling convention does not
  depend on rows: the evidence pass is lexical
  (`src/core/passes/evidence.rs:1-20`), and handlers that are not
  tail-resumptive use the runtime's handler stack.
- **Passes keep rows for free.** A row that is too large is still correct.
  After the evidence pass removes a handler, the rows under it may keep the
  handled effect; after inlining, the caller's row is already large enough.
  Only specialisation has work to do: it substitutes row variables, as it
  substitutes type variables.
- **Precision is local.** A pass that needs precise rows, such as a
  compile-time evidence index (0208 S2), computes them for the code it
  changes, rather than every pass keeping rows exact.

This is how GHC treats its multiplicity on arrows: carried through Core,
checked where it is reliable, and not required to stay exact through every
pass.

### Purity from rows

A call whose callee has a closed, empty row performs no effect, so
`can_discard` may drop it when its result is unused. Two limits:

- `Panic` does not appear in declared rows (see above), so purity reads the
  effects the lint computes for the callee's body, which include `Panic`,
  not the declared row.
- Rows don't track non-termination, so a pure call may be discarded but not
  speculated or duplicated, the same policy as today's `CanFail` primitives
  (`src/core/passes/helpers.rs:346-365`). An unused call may be dropped even
  if it might not terminate.

### Representation
[representation]: #representation

`rep_of(&CoreType) -> FluxRep` is the one function that maps a type to its
representation. Phase 0 put it in `src/core/mod.rs` in place of
`FluxRep::from_infer_type` and `FluxRep::from_core_type`; lowering reaches it
for an inferred type through `rep_of_infer`. A binder in Core has a type and no
representation. Aether's explicit boxing calls `rep_of` once per binder, and
the binder keeps the answer from there on. Explicit boxing then changes some of
them, because a representation depends on position (raw workers, uniform slots)
as well as type.

### Where types stop

Core is typed through explicit boxing (`src/aether/explicit_boxing/mod.rs:52`),
which already runs Core lint under `--verify-each`. The rest of Aether, CFG and
LIR carry representations. `AetherExpr` has no optional type fields, and LIR
reads each binder's representation.

Two places after explicit boxing still read types, both for the VM. Its lowering
takes the kind of a parameter from the type of its binder, because boxing has
already made an Int parameter a uniform word. A definition keeps its result
type, for the check at the boundary of a function with a contract.

### Phases and tasks
[phases-and-tasks]: #phases-and-tasks

Each phase ends at a gate. Every phase touches a soundness area (types, the
Core passes, Aether), so each needs `cargo xtask verify <tag> --base <tag>`
before it merges. Sizes are S, M or L.

#### Phase 0: baseline (S)

Gate: the suite passes with `FLUX_VERIFY_EACH=1`, and the baselines below are
recorded.

- 0.1 Run the test suite locally with `FLUX_VERIFY_EACH=1`
  (`src/shared/verify_each.rs`) and triage what fails.
- 0.2 Run the parity corpus tests in CI with `FLUX_VERIFY_EACH=1`
  (`.github/workflows/ci.yml`), within the nextest time limits
  (`.config/nextest.toml`).
- 0.3 Add `rep_of(&CoreType)`, replacing `FluxRep::from_core_type` and
  `from_infer_type` (`src/core/mod.rs:321, 341`), and a lint rule that a
  binder's `rep` equals `rep_of(ty)` wherever a type is known.
- 0.4 Count untyped binders after each pass under `--verify-each`, and record
  the corpus total.
- 0.5 Record compile time and memory for the benchmark programs
  (`--dump-cfg -O --no-cache` under hyperfine). On 2026-12-19 today's
  `--verify-each` added 8 to 11% to that time.
- 0.6 Make 0.5 one command with a committed baseline, so each later phase
  measures the same way: `cargo xtask bench compile`.

Outcome, 2026-12-20 on `feat/typed-core`: 0.1 to 0.6 are done. What Phase 0
decided:

- **Rule 8 until task 1.4.** It checks the binders that their binding form
  types (a lambda's parameters, a handler's parameters and state) or that the
  definition's `binder_types` records. Pattern and definition binders have no
  type yet, so it does not check them.
- **`LintFlags { check_reps }`.** The rep check is switched per stage, as
  GHC's `lf_check_fixed_rep` is. It is off for explicit boxing's output, where
  reps follow position as well as type (0210).
- **What rule 8 found.** Three lowering bugs, fixed. A specialised function
  (0187 B1) recorded its scheme's types while its binders took its
  instantiation's reps; it now records the instantiation's. A handler's state
  binder now has its parameter's rep. A nested function's scheme is looked up
  by its bare name and can be another function's, so it records no parameter
  types; its result type still comes from that lookup (KI-295, fixed by 2.2).
- **0.2 covers the whole suite, in its own CI job.** The `verify-each` job runs
  every test with `FLUX_VERIFY_EACH=1`, on Linux only, since the checks don't
  depend on the platform. The checks turn the module cache off, so a test of
  the cache, or of what a cached run prints, opts out with `NO_VERIFY_EACH`
  (`tests/support/scratch.rs`), as GHC's `no_lint` takes `-dcore-lint` off a
  test. Running uncached showed KI-190 again and found KI-296 and KI-297.
  Uncached, each compile builds the standard library again: on the Linux
  runner the suite took 53 minutes instead of about 10, and nine tests passed
  nextest's 300 s limit. So the job has 120 minutes, and its nextest profile,
  `ci-verify-each`, gives each test 20. The three platform jobs run without the
  checks, as before.
- **0.4 is a metric, not a per-pass count.** `flux --metrics` reports
  `core_untyped_binders` over the program's own definitions, counted on the
  Core that reaches Aether by the same reckoning as rule 8. `cargo xtask
  verify`'s metrics step fails when it grows. The baseline is 43,436 untyped
  binders in 389 fixtures on `vm` (`core_size` 119,401), and 44,198 in 390 on
  `vm_opt`.
- **No exemptions.** Nothing needed one, so task 2.6's list is not built yet.
- **0.5, the compile-time baseline.** Measured on the 69 programs in
  `benchmarks/flux/`, each run compiling the standard library too. They retire
  336.5G instructions in all and take 232 ms at the median, and none peaks
  above 56.5 MiB (`boyer.flx`). `--verify-each` adds 10.0% to instructions,
  8.0 to 10.9% per program, and at most 1.1 MiB. Wall time varied too much
  between runs to judge, so later phases compare instructions retired.
- **0.6, `cargo xtask bench compile`.** It times each program in the bench
  table and its twin (67, without `binarytrees_fbip` and `binarytrees_smoke`)
  plain and with `--verify-each` in one hyperfine run, and compares the
  instruction totals with `benchmarks/baselines/<os>-<arch>/compile.json`.
  The cases run without `MallocNanoZone`: VS Code's terminal sets it to 0,
  which added 9% to the instructions of the same binary. Its baseline: 329.09G
  instructions plain and 361.60G with `--verify-each` (+9.9%, 7.7 to 10.6%
  per program), and at most 57.7 MiB (`boyer.flx`).

#### Phase 1: the type language and typed binders (L)

Gate: every binder in lowering's output has a type, across the corpus.

- 1.1 Intern types: a `TypeId` and a type table.
- 1.2 Make `CoreType` total: remove `Abstract` and `UnsupportedApp`
  (`src/core/mod.rs:76-101`), add `App(head, args)` and kinds.
- 1.3 Add the row to `Function`; `try_from_infer` keeps it instead of
  dropping `_effects` (`src/core/mod.rs:156`).
- 1.4 Add `CoreBinder.ty`, optional while migrating, and a typed
  constructor.
- 1.5 Lowering fills `ty` on every path, including plain `bind_name`
  binders, pattern variables and handler state. A handler's binders take the
  types inference gave that arm, which it records, instead of the operation's
  signature, which is a scheme and is passed as `None` today
  (`src/compiler/mod.rs:2074`, `src/cfg/mod.rs:166`).
- 1.6 Typed tables: constructors and their fields, and one generated
  dictionary type per class.
- 1.7 `--dump-core` prints types and rows.
- 1.8 Bump `CACHE_FORMAT` (`src/shared/cache_paths.rs:16`) if the module
  interface changes.

Changed on 2026-12-20, before the work began:

- **2.2's scheme record comes first.** A nested function has no type without
  its own scheme, so inference's record of each generalised binding's scheme,
  keyed by `ExprId`, moves into Phase 1 with 1.5, and fixes KI-295. Phase 2
  keeps the record of type arguments (2.1).
- **Primitive signatures move to 2.5**, beside rule 6, which is the first
  code to read them.
- **1.8 needs no bump.** Core is never serialized, and the module cache is
  keyed by the compiler's build id (proposal 0204), so `CACHE_FORMAT` changes
  only if an artifact's header does.

Outcome, 2026-12-21 on `feat/typed-core-p1`: 1.1 to 1.7 are done, and 1.8 was
not needed. What Phase 1 decided:

- **The gate is a lint.** Core lint checks lowering's output before any pass
  (`LintFlags::LOWERED`), and an untyped binder there is an `E998`. It runs on
  every compile, not only under `--verify-each`: Phase 1 as a whole, this
  check included, adds 0.4% to the instructions `cargo xtask bench compile`
  counts. Over the 1,512 programs in `examples`, `tests/parity` and
  `tests/flux`, only programs with errors of their own have untyped binders,
  and their own errors are the ones reported.
- **The passes still make untyped binders.** `core_untyped_binders`, counted
  after them, is 23,575 on the `vm` way, from 43,350 on `main`. The rest are
  Phase 3's.
- **The conversion from an inferred type is total** (`CoreType::from_infer`).
  The last type with no Core form was an associated type that can't reduce
  yet, as `Element<c>` is in a function whose callers choose `c`; it is
  `CoreType::Assoc`, represented as a type variable is. Phase 2's lint has to
  reduce it when it compares types.
- **Only a scheme quantifies.** Nothing else adds a `Forall`. A top-level
  definition quantifies every free variable its type has, effect rows
  included, since a generated instance method's scheme leaves its dictionary
  parameter's out. A nested function is quantified over its own variables
  only, and one it captures from the enclosing function stays free in its
  type.
- **A polymorphic `let` in a function has its value's type**, not its
  generalised scheme. Typing its uses is Phase 2's `TyApp`.
- **Constructors are looked up by data type and name.** Two types may share a
  constructor name, and the types of imported constructors come from the
  declarations inference already receives (`TypeRecords.imported_data`). A
  dump merges a program's modules, so there two data types of one name can
  disagree, and their fields are then new type variables.
- **A pattern the value can't match has the type it would match.** Inference
  accepts `[h | t]` on an array. Phase 2's rule for `Case` has to allow for
  such an alternative, or inference has to reject it.
- **Inference had gaps.** An expression that is only checked, such as a lambda
  passed as an argument, had no recorded type. A field read or a spread lost
  its id when it was rewritten to a `match`. An interpolated string's parts
  were not inferred at all, which was a soundness bug (KI-302). Two more were
  found here and fixed after Phase 1, since Phase 2's typed lint would report
  such programs as compiler bugs: a body whose type disagreed with the declared
  return type over a type parameter wasn't reported (KI-304), and an `if` with
  no `else` had its branch's type (KI-305).
- **Codegen changed.** Binders that were `TaggedRep` for lack of a type now
  have the representation of their type, and a discarded Unit result is no
  longer dropped, so the `vm` way has 21% fewer drops.
- **Native instructions are level**, 1.0005× the baseline over 67 cases, with
  `iterator`, `countdown` and `counter` 2 to 4% lower. `pyth` is the one
  program that got slower: 10% more instructions and 8% more time. Its
  specialised folds now take every captured Int raw, so its LIR has fewer
  boxes and one `dup` fewer, but LLVM no longer peels the first iteration of
  the inner loop and spends one more `add` on each.
- **Runtime contracts keep an empty effect set.** `RuntimeType::Function` does
  not take the row's effects, so the VM's contract checks are as they were.
- **`--dump-core=debug` prints types:** `x#12: Int`, and `x#12: ?` for the
  binders passes still make untyped, which Phase 3 types.

#### Phase 2: explicit polymorphism and the typed lint (L)

Gate: the typed lint's value rules are clean on lowering's output for the
corpus and fuzz seeds 1 and 2, with exemptions only for open KIs.

- 2.1 Inference keeps the type arguments of each use, effect variables
  included, keyed by `ExprId` (`src/ast/type_infer/expression/mod.rs:20`).
- 2.2 Inference keeps each generalised binding's scheme by `ExprId`,
  replacing the span-keyed `binding_schemes_by_span`, and passes both records
  to lowering (`src/cfg/mod.rs:161`, `src/compiler/mod.rs:2069`). A nested
  function then records its own parameter and result types, which Phase 0
  left out (KI-295). Done in Phase 1, except for passing 2.1's record.
- 2.3 Add `TyLam` and `TyApp`; make `Case.result_ty` required; add type
  arguments to `Con` and `Perform`, the result type to `Handle`, and a typed
  `resume`.
- 2.4 Lowering emits them, with typed dictionary parameters and arguments
  (`src/core/lower_ast/dict_params.rs`, `src/core/passes/dict_elaborate.rs`).
- 2.5 The typed lint's value rules (1 to 8) in `src/core/passes/lint.rs`,
  run from `core_lint_stage` on lowering's output, and the table of primitive
  signatures that rule 6 reads.
- 2.6 Exemptions: an `@KI-nnn`-tagged list, and a `cargo xtask tidy` check
  that each cites an open KI.

Changed on 2026-12-23, before the work began:

- **Types are erased right after the lint.** `TyLam` and `TyApp` are in
  lowering's output, the lint checks them there, and they are removed before
  the first pass, so the passes and both backends see the Core they saw
  before. Phase 3 moves the erasure later as each pass learns to keep types.
- **2.1 records the scheme as well as the type arguments.** An imported name, a
  module member and an effect operation have no binder in Core to read a type
  from; the scheme inference instantiated is their type.
- **The type rules run on every compile**, not only under `--verify-each`, as
  Phase 1's check for untyped binders does. `FLUX_CORE_TYPES=0` turns them
  off, for when a rule is itself wrong.
- **The new type fields are optional until Phase 3**, `Case.result_ty`
  included. The lint requires them on lowering's output, and the passes that
  can't fill them yet run after the erasure.
- **`Con` carries its data type**, not only the type arguments, since two data
  types may share a constructor name.
- **An `intrinsic fn`'s declaration is its primitive's signature.** The table
  that rule 6 reads covers the primitives lowering emits itself. Phase 3 needs
  the rest, once `primop_promote` runs on typed Core.
- **A type variable no `TyLam` binds matches any type.** It is one inference
  left unsolved. `flux --metrics` counts them.
- **Effect rows are carried but not compared** until Phase 4.

Outcome, 2026-12-23 on `feat/typed-core-p2`: 2.1 to 2.6 are done. What Phase 2
decided:

- **One node holds a recorded type.** `Typed { expr, ty }` wraps an expression
  whose type its parts don't say: the data type a constructor builds, or the
  result of a primitive, a perform, a handle or a `match`. It replaces the new
  fields planned on those nodes, and `erase_types` removes it with `TyLam` and
  `TyApp`. An external name is wrapped too, so no table of their types is kept.
- **`CoreProgram` carries what the rules look up:** the associated types'
  equations (`assocs`), each operation's type (`operations`), and where
  inference let two types disagree (`accepted_mismatches`).
- **The rules** are in `src/core/passes/lint/types.rs`, and the signatures of
  the primitives lowering writes itself in `lint/signatures.rs`. A test compares
  the `intrinsic fn`s that share a primitive. Its one exception is `ArrayGet`
  (KI-147).
- **They run on every compile** of a program inference accepted
  (`LintFlags::COMPILED`). A program with errors of its own shows only those.
- **An exemption is a place in the program, not a rule switched off.** Where
  inference finds a disagreement it can't report, because a type isn't fully
  known, it records the place, and the lint takes that expression as having any
  type. Each site that records one cites an open KI (KI-179, KI-321 and
  KI-322), which `cargo xtask tidy` checks. No rule is off for any program.
  *Since 2027-01-02 inference reports each of these, and `accepted_mismatches`
  is gone.*
- **What is unknown is counted.** `flux --metrics` reports `core_unsolved_types`,
  the comparisons that held only because a type is unknown.
- **Generated code changed only through the bugs fixed**, since the passes see
  erased Core: mostly KI-314, and KI-324, which gives native functions `with IO`
  the continuations they need (KI-336).

Wrong types found while building the lint or by running it, in programs both
backends compiled. Each was fixed here unless it says open:

| KI | What was wrong |
| --- | --- |
| KI-076, KI-090 | an operator in a module, and a constrained function used as a value, lost their dictionaries |
| KI-313, KI-319 | a dictionary's superclass, or an instance's context, was at another type |
| KI-314, KI-316 | a specialised function kept a type variable, or was specialised for one of the two types it calls itself at |
| KI-315, KI-324 | an expression had another one's type; an alias stayed in native's types |
| KI-317, KI-320, KI-323 | inference accepted arithmetic on `!x`, an array whose elements disagree, and a projection past a tuple's end |
| KI-332, KI-333, KI-334 | inference dropped a disagreement: a recursive result, a `let` of a nested call, a lambda's `;` and `return` |
| KI-331 | a function value was called with the wrong number of arguments; fixed with KI-107 |
| KI-321, KI-322 | indexing or projecting an unknown type. Fixed 2027-01-02, but for the result of an old builtin, which has no type (KI-321) |

KI-335, a `return` that left the wrong function after `beta_reduce`, was found by
KI-334's fixture. The lint can't see it: it is a pass's bug, for Phase 3.

#### Phase 3: every pass keeps types (M to L)

Gate: the value rules are clean after every pass, for the corpus and fuzz.

- 3.1 `type_of(expr)`, typed substitution, and a required binder type.
- 3.2 The simplify passes: beta (including `TyApp` of `TyLam`),
  case-of-case, case-of-known-constructor, the inliners, specialisation, dead
  `let`, constant folding, `primop_promote`.
- 3.3 `spec_args` computes each copy's type.
- 3.4 `dict_elaborate` produces typed dictionaries.
- 3.5 `evidence` and `handle_frame` type their lambdas, and the evidence pass
  creates a fresh `resume` binder (`src/core/passes/evidence.rs:111-124`).
- 3.6 ANF types its temporaries with `type_of`; `type_call_results` goes
  (`src/core/passes/anf.rs:87`).
- 3.7 The lint runs after every pass under `--verify-each`; measure whether
  it can stay on by default at the stage points.

Outcome, 2026-12-24 on `feat/typed-core-p3`: 3.1 to 3.7 are done and the gate
passed. With `FLUX_VERIFY_EACH=1` the test suite passes, the corpus has no typed
lint failure, and fuzz seeds 1 and 2, and seed 1 with classes, values and
effects, have none either. What Phase 3 decided:

- **Types are erased after the last Core pass**, at the end of `normalize`, so
  Aether and both backends still see Core without `TyLam`, `TyApp` and `Typed`.
- **A pass looks through the type nodes** for the shape it wants
  (`CoreExpr::untyped`, `src/core/passes/type_layers.rs`) and puts them back
  around what it builds. They count as nothing in `expr_size`, so no inlining
  limit moved.
- **An accepted mismatch is marked on its expression** before the first pass,
  as a `Typed` of an unknown type. Phase 2 found it by its place in the source,
  which a pass that copies code would repeat. The exemptions are the same four.
  *The marks went with the exemptions on 2027-01-02.*
- **A type variable must stay under the `TyLam` that binds it.** Phase 2 lets a
  variable nothing binds match any type, which hid a pass that forgot to
  substitute one. The lint now remembers which variables a definition bound
  before the pass (`src/core/passes/lint/type_scope.rs`).
- **A binder's type stays an `Option` in Rust.** Aether makes binders after the
  erasure, with a representation and no type. The lint requires one of every
  binder the Core passes make, and `core_untyped_binders` now counts the Core
  given to Aether, not Aether's output.
- **A copy `spec_args` makes for a function or a dictionary has the most general
  type its argument allows**, since calls at different types share the copy
  (`src/core/passes/type_unify.rs`). It is polymorphic in the rest.
- **3.4 needed no work in `dict_elaborate`**, whose dictionaries Phase 2 typed.
  What was left is in `spec_args`, which selects methods from them.
- **An operation's evidence keeps the handler's `resume` binder**, at the type
  `(r) -> r`, where 3.5 planned a fresh one. Only one of the two is ever in
  scope.
- **ANF's temporaries get their representation from their type**, so a call that
  returns a Float now binds a raw Float. `scalar_result_reps` went with
  `type_call_results`.
- **The type rules stay on at the stage points in every compile**: after
  lowering, after each round of simplification and after normalization.
  `--verify-each` adds a check after each pass.
- **What it costs**, in instructions on 14 programs compiled to bytecode against
  `main`: keeping the types adds 2.4 to 4.6%, and 3.6 to 6.9% with `-O`. Running
  the type rules after simplification and after normalization adds 0.4 to 1.2%
  more. The compiler allocates 12.7% more over the parity corpus, about 10% per
  program and 15% with `-O`. The programs it makes are level with `main`'s: the
  VM runs the same instructions and allocations, and the native benchmarks are
  within 0.5% or better.

KI-339 was found here, by reading a pass and not by the lint: natively, a clause
that calls `resume` before its last act could lose the rest of the clause.
The lint found KI-340, where inference accepted a call of `list` at any type, and
KI-341, a function generalised over the type of a helper it calls (fixed
2027-01-01).

#### Phase 4: effect rows checked as limits (M)

Gate: the effect rules are clean after every pass, for the corpus and fuzz,
and benchmark instruction counts are no worse.

- 4.1 The lint's effect rules (9 to 12), with `Panic` treated as inference
  treats it.
- 4.2 Specialisation substitutes row variables; `TyApp` checks effect
  arguments against kind `Effect`.
- 4.3 Purity from rows: `is_pure` and `can_discard`
  (`src/core/passes/helpers.rs:336, 392`) accept a call whose callee's
  computed effects are empty, for discarding only.
- 4.4 Tests: a unit test per effect rule, and a fixture that fails if a pass
  moves a `Perform` out from under its `Handle`.

Outcome, 2027-01-01 on `feat/core-effect-rules` (4.1, 4.2) and
`feat/drop-unused-pure-calls` (4.3, 4.4): 4.1 to 4.4 are done and the
gate passed. With `FLUX_VERIFY_EACH=1` the rules refuse no program of the corpus
that compiled before, and fuzz seeds 1 and 2 with classes, values and effects
found nothing. The instruction counts are `main`'s: every program in
`benchmarks/flux` has the same optimised Core as on `main`, and the same CFG and
LIR without `-O`, and nothing after Core changed. What Phase 4 decided:

- **Inference had to be right first.** The rules refused programs whose effects
  inference had lost, so these were fixed before the rules went on: a call
  through a function value (KI-272), a function without annotations used as a
  value (KI-409), and an instance's method that does more than its class says
  (KI-372). An instance may now do less than its class and not more, as in GHC.
- **Rows in the arguments of a data type must be equal**, since it can take its
  argument as well as give it. Everywhere else the smaller row is accepted.
- **Purity reads bodies, not rows or the lint's effects**
  (`src/core/passes/purity.rs`). An `intrinsic fn` such as `chan_make` is
  declared with no effects, and the lint leaves out `Panic`. A function does
  nothing if its body performs nothing, runs only primitives that compute, and
  calls only functions that do nothing. A call through a parameter or a
  dictionary, or into another module, is kept.
- **`is_pure` still refuses calls.** It decides what may be copied or moved.
- **A build with `-g` keeps every call**, so that a debugger can step into it.
- **A primitive is dropped only if it is listed as one that computes.** Before,
  one without an effect label was taken as such, and an `assert_throws` used as
  a statement was deleted (KI-410).
- **The fixture for 4.4 covers both directions**
  (`effect_perform_stays_under_its_handler.flx`). The lint stops a `Perform`
  that leaves its `Handle`. It can't see one that moves into a `Handle`, which
  is well typed and gives the wrong answer, so only the fixture catches that.
- **What it costs.** The effect rules and the inference fixes add 1.0 to 1.4% to
  the instructions of compiling four benchmarks against `main`, almost none of
  it in the lint. Dropping calls adds nothing measurable.
- **What dropping calls gains: nothing on the benchmarks, and almost nothing
  elsewhere.** Six programs of the corpus lost a call. Four were tests of an unused call, and now have a branch
  that could panic so that they keep it. In optimised Core nearly every unused
  call has an effect.

#### Phase 5: representation from types, and the erasure boundary (M)

Gate: parity green, benchmark instruction counts within run-to-run noise
(`cargo xtask bench all` for running, `cargo xtask bench compile` for
compiling), and `cargo xtask verify`.

- 5.1 Binders lose `rep` before Aether; explicit boxing calls `rep_of(ty)`.
- 5.2 Explicit boxing reads types (`src/aether/explicit_boxing/mod.rs:52`);
  `AetherExpr`'s optional type fields go.
- 5.3 LIR picks representations from Aether's annotations instead of
  `Option` fallbacks (`src/lir/lower.rs:72-131`).
- 5.4 Bump `NATIVE_CACHE_ABI_TAG` (`src/llvm/module_cache.rs:17`), and
  `CACHE_FORMAT` if the cache format changes.

Outcome, 2027-01-01 on `feat/rep-from-types`: 5.1 to 5.3 are done, and 5.4 needed
no change. Parity is green, and fuzz seeds 1 and 2 with classes, values and
effects found nothing. The generated code is the same: for the 1,876 files of the
corpus, the optimised Core, the Aether and the LIR are what they were before, so
`bench all` was not run. What Phase 5 decided:

- **A binder in Core stores no representation.** Explicit boxing gives every
  binder the one of its type before it does anything else. Code that reads a
  typed binder earlier stops with an internal error, because a guess could count
  a raw word as a reference. A binder without a type is a uniform word.
- **Rule 8 is gone.** A type and a representation that isn't stored can't
  disagree. Under `--verify-each` the lint checks instead that explicit boxing
  left no binder without one.
- **A `case` in Aether keeps the representation of its result**, in place of an
  optional type. It is filled in once, where Core becomes Aether. OCaml keeps a
  `value_kind` at the same places. `--dump-cfg` now prints `Tagged` for a `case`
  result that it printed as `List` or `String`. Ints, Floats and Bools print as
  before.
- **Most of 5.3 was code that nothing used.** LIR recorded a representation for
  each parameter and result, with fallbacks for a missing type, but the emitter
  reads other fields. Those are deleted.
- **5.4 needs no bump.** Caches are now keyed by the compiler's build id, so a
  new compiler never reads an old one's artifacts. `NATIVE_CACHE_ABI_TAG` is
  frozen for the same reason, and the cache format didn't change.
- **No rule of the ownership checker changed.** `cargo xtask ownership` finds no
  plan on which it and its Lean model disagree.
- **What it costs.** Compiling five of the benchmarks takes 0.3 to 0.8% more
  instructions, and 0.2 to 0.4% more with `--verify-each`. The compiler makes 1 to
  2% more allocations, which `verify` reports as worse. An Aether expression is
  now smaller than a Core one, so turning a list of Core's into Aether's has to
  shrink it, where before it was converted in place. Making it larger again only
  to save that was not worth it.
- **The LLVM tests now go through Aether.** They lowered Core straight to LIR,
  which a build never does, and so read representations that nothing had given.
  Nothing else used that path, so it is deleted.

## Drawbacks
[drawbacks]: #drawbacks

- It is a large change: about 97 non-test places construct a `CoreBinder`,
  214 lines construct or match a `Lam` across 49 files, and Aether mirrors
  the same optional fields.
- Carrying and checking types costs compile time. On 2026-12-19 today's
  `--verify-each`, a structural lint and the Aether contract after every pass,
  added 8 to 11% to lowering the benchmark programs. A typed lint does more per
  node; the estimate is 15 to 35% after every pass, unmeasured, and a few
  percent at the stage points alone. Interned types keep the memory small.
- Effect polymorphism adds type arguments at every call of a higher-order
  function such as `map`.
- The lint fails on open bugs first (KI-097, KI-090), so the gates
  start with a list of exemptions.
- Every new Core pass must keep value types, which makes passes harder to
  write. Rows need no upkeep.

## Rationale and alternatives
[rationale-and-alternatives]: #rationale-and-alternatives

- **Value types only, as GHC.** GHC's Core sees effects through monadic
  types. Flux has no monads, so a value-only Core would be blind to effects:
  no check that every effect is handled, and no purity for the optimiser.
  Flux's inference already has the rows; dropping them throws information
  away.
- **Exact rows, as Koka.** Koka needs exactness for its runtime evidence
  vector and its `.open` casts. Flux's runtime needs neither, so exactness
  would cost every pass and buy nothing. Koka's own checker fell behind its
  passes.
- **A per-function effect set instead of rows.** It closes the same gap but
  can't express effect polymorphism, so a call like `map(pure_f, xs)` would
  never be seen as pure. Rows checked as limits do everything a set does.
- **A Core evaluator as an oracle, without types.** An evaluator checks
  values on the programs it runs. The lint checks every program on every
  compile and names the pass. They are complementary; the lint comes first.
- **A representation-only lint.** It would catch some raw and tagged
  mix-ups, but none of the type, arity, dictionary or effect bugs above.
- **A typed, elaborated AST from inference**, as GHC's typechecker produces,
  instead of side records keyed by `ExprId`. This is the cleaner end state and
  much larger; the records here are a step towards it.

## Prior art
[prior-art]: #prior-art

- GHC: `compiler/GHC/Core.hs`, `Core/Lint.hs`, `Core/TyCo/Rep.hs`
  (multiplicity on arrows), `Tc/Types/Evidence.hs`, `HsToCore/Binds.hs`,
  `Types/RepType.hs`, `CoreToStg.hs`, `Stg/Lint.hs`, read at commit
  59058fbf27.
- Koka: `src/Core/Core.hs`, `Core/Check.hs`, `Core/OpenResolve.hs`,
  `Type/Type.hs`, `Type/Operations.hs`, `Backend/C/Box.hs`,
  `Backend/C/Parc.hs`, read at commit 60ccc012.
- Proposal 0157 named GHC's typed Core with a separate runtime
  representation as "the clearest precedent for Flux".

## Unresolved questions
[unresolved-questions]: #unresolved-questions

- Answered in Phase 5: should a binder keep `rep` before Aether at all, or
  should passes call `rep_of(ty)` when they need it? It keeps none. No Core pass
  needed one.
- Should `Panic` become an ordinary row label, so declared rows say when a
  function can panic?
- Dispatch functions for type class instances are generated as AST before
  inference (`src/compiler/pipeline.rs:57-60`). Can their dictionaries be
  typed from the records above, or does that rewrite have to move after
  inference?
- Does inference keep enough kind information to give every higher-kinded
  type variable a kind in Core?

## Future possibilities
[future-possibilities]: #future-possibilities

- A compile-time evidence index from rows (0208 S2), computing precise rows
  for the code it changes.
- Removing a handler that no code under it can reach, from the rows.
- Type-directed optimisations that are unsafe without types today, such as
  unboxing a field from its declared type.
- A typed, elaborated AST from inference, replacing the side records.
- A Core evaluator over typed Core, which can reject an ill-typed program
  instead of getting stuck on it.
