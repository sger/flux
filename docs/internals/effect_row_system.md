# Effect Row System (Internal Reference)

> **Proposals:** [0042](../proposals/implemented/0042_effect_rows_and_constraints.md) · [0049](../proposals/implemented/0049_effect_rows_completeness.md) · [0064](../proposals/implemented/0064_effect_row_variables.md)
> **Guide:** [Chapter 10 — Effects and Purity](../guide/10_effects_and_purity.md) · [Chapter 11 — HOF and Effect Polymorphism](../guide/11_hof_effect_polymorphism.md)

This document is the canonical implementation reference for the Flux effect row system as of v0.0.4.

---

## 1. Surface Syntax

Effect annotations appear in `with` clauses on function signatures:

```
effect_annotation := "with" effect_row
effect_row         := effect_atom ("+" effect_atom)* ("-" effect_atom)* ("|" IDENT)?
effect_atom        := IDENT
```

The `|` introduces a **row variable tail** — the open part of the row. Row variables must be lowercase identifiers and always appear last.

| Example | Meaning |
|---------|---------|
| `with IO` | Closed row containing `IO` |
| `with IO, Time` | Closed row containing `IO` and `Time` |
| `with \|e` | Open row — `e` stands for any set of effects |
| `with IO \| e` | Open row — `IO` plus whatever `e` resolves to |
| `with IO + State - Console` | Row extension/subtraction |

Parser: `src/syntax/parser/helpers.rs` — `parse_effect_expr()`.

---

## 2. AST Representation (`EffectExpr`)

File: `src/syntax/effect_expr.rs`

```rust
pub enum EffectExpr {
    Named { name: Identifier, span: Span },    // concrete: IO, State, Time
    Add { left, right, span },                 // IO + State
    Subtract { left, right, span },            // IO - Console
    RowVar { name: Identifier, span: Span },   // |e  (open row tail)
}
```

Key methods:
- `row_var() -> Option<Identifier>` — extracts the tail variable, if any.
- `is_open() -> bool` — true if the expression contains a `RowVar`.

`RowVar` is a first-class AST node since proposal 0064. The legacy pattern of detecting row variables via `is_effect_variable` (checking if an identifier was lowercase) has been removed.

---

## 3. HM-Level Representation (`InferEffectRow`)

File: `src/types/infer_effect_row.rs`

```rust
pub struct InferEffectRow {
    pub concrete: HashSet<Identifier>,  // concrete effect atoms
    pub tail: Option<TypeVarId>,        // open row tail variable, if any
}
```

Construction:
- `InferEffectRow::closed(concrete)` — no tail, fixed effect set.
- `InferEffectRow::open(concrete, tail)` — tail variable can be unified.
- `InferEffectRow::from_effect_expr(expr, interner)` — lowering from AST.

Substitution: `apply_substitution(subst)` follows the tail chain transitively, collecting concrete atoms and merging them until the tail resolves to a concrete row or remains as a free variable.

Unification follows standard row-polymorphism rules:
- Two closed rows must have equal concrete sets.
- Closed + open: the tail unifies with the difference `(closed \ open_concrete)`.
- Two open rows: cross-differences are unified with the respective tails.

---

## 4. Constraint Solver

File: `src/compiler/effect_rows.rs`

The solver uses a worklist algorithm over four constraint types:

| Constraint | Semantics | Emitted by |
|-----------|-----------|------------|
| `Eq(row1, row2)` | Rows must be equal; links vars bidirectionally | Callback effect matching |
| `Subset(row1, row2)` | `row1 ⊆ row2`; binds missing atoms to vars or emits E422 | Callback subset checks |
| `Absent(row, atom)` | `atom ∉ row`; deferred until after `resolve_links` | Subtraction expressions |
| `Link(var, row)` | Internal; var is bound to row | Var unification |

**Deferred `Absent` evaluation** — `Absent` constraints are accumulated during the worklist pass and re-evaluated after all `Link` bindings are resolved. This ensures correct results when multiple arguments share a row variable and later arguments bind it to effects that earlier subtraction constraints must exclude.

Entry point: `solve_row_constraints(constraints) -> Vec<Diagnostic>`.

**Deterministic diagnostics**: symbols are sorted by ID before emitting multi-effect error messages, ensuring stable output across runs.

---

## 5. Error Codes

| Code | Name | Trigger |
|------|------|---------|
| `E400` | MISSING EFFECT | Call or operation requires an ambient effect not in scope |
| `E419` | UNRESOLVED ROW VAR (SINGLE) | One row variable remains free after solving |
| `E420` | UNRESOLVED ROW VAR (MULTI) | Multiple row variables remain ambiguous |
| `E421` | INVALID EFFECT SUBTRACTION | Concrete atom subtracted that is not in the row |
| `E422` | UNSATISFIED EFFECT SUBSET | Required subset not satisfied by provided row |

---

## 6. Solver Completeness Matrix

| Row form | Completeness | Diagnostic |
|----------|-------------|------------|
| Concrete atom equivalence (`with IO, Time` == `with Time, IO`) | complete | no diagnostic |
| Higher-order propagation via `\|e` row vars | complete | E400 / E419 / E420 |
| Deterministic first-failure for multi-missing obligations | complete | E400 (first missing) |
| Strict unresolved boundary safeguards | complete (strict path) | E425 |
| Row subtraction via surface normalization (`with A + B - B`) | complete | E400 for missing residuals |
| General absence/subset solving | complete | E421 / E422 |

---

## 7. Effect Rows on Type Class Methods (Proposal 0151, Phase 4)

> **Proposal:** [0151](../proposals/implemented/0151_module_scoped_type_classes.md) — Phase 4 (Effects on instance methods)

Type class methods participate in the effect row system.

### 7.1 A class says what its methods may do

The effects a class's method declares are the most any instance of it may have:

```flux
class Logger<h> {
    fn log(hnd: h, msg: String) -> Unit with Console
}
```

| Instance's `with` | Result |
|-------------------|--------|
| *(none)* | OK: the method has the class's effects, `Console` |
| `with Console` | OK |
| `with Console, AuditLog` | **E452**: the class doesn't declare `AuditLog` |

An instance may also declare fewer effects than its class. A class's method without a `with` does
nothing, and neither may its instances. An instance can still use an effect that it handles itself.

The method's body is held to the instance's own `with` when it has one, and otherwise to the
class's. A default method's body is held to the class's. A body that does more is refused with
E400.

This is the rule Haskell has. GHC checks a method's body against the class's signature, or against
the instance's own signature, which must be at least as general (`tcMethodBodyHelp` in
`GHC/Tc/TyCl/Instance.hs`). Until 2027-01-01 the class's effects were a minimum instead, to which
an instance could add (proposal 0151, Phase 4). A call through a bound can't know its instance,
so what an instance added could reach a caller unseen
([KI-372](../known_issues_resolved.md#ki-372)).

### 7.2 What a Call of a Method Needs

A call needs the effects its class declares, whichever instance it reaches:

```flux
fn report<h: Logger>(hnd: h) -> Unit with Console { log(hnd, "report") }
```

An effect that only some instances have belongs in the class's declaration, or in the callback of
a method that takes one, with `|e`.

### 7.3 Row-Polymorphic Class Methods

Class methods can use row variables (`|e`) just like regular functions:

```flux
class Foldable<f> {
    fn fold<a, b>(xs: f<a>, init: b, step: (b, a) -> b with |e) -> b with |e
}
```

The row variable `e` is instantiated freshly at each call site and unifies with the callback's actual effects. The instance body itself may be pure — the row variable is bound at the call site, not at the instance.

### 7.4 Implementation Files

- `src/syntax/parser/statement.rs` — `parse_class_method()` and `parse_instance_method()` call `parse_effect_list()` for the `with` clause
- `src/syntax/type_class.rs` — `ClassMethod.effects` and `InstanceMethod.effects` AST fields
- `src/types/class_dispatch.rs` — Phase 1b mangling pass forwards effects to mangled function signatures
- `src/compiler/passes/class_method_effects.rs` — E452, an instance's `with` against its class's
- `src/ast/type_infer/effects.rs` — `defer_method_checks` holds a method's body to its effects

---

## 8. Fixture Evidence

**Passing (constraint correctness):**
- `100_effect_row_order_equivalence_ok.flx` — concrete ordering is non-semantic
- `163_effect_row_multi_atom_closure_ok.flx` — multi-atom row solving
- `164_effect_row_subtract_resolved_ok.flx` — subtraction with resolved var
- `165_effect_row_subset_ok.flx` — subset constraint satisfied
- `104_effect_row_absent_ordering_linked_ok.flx` — deferred absent with shared var

**Failing (diagnostic correctness):**
- `194_effect_row_multi_missing_deterministic_e400.flx` — E400 deterministic first-missing
- `195_effect_row_invalid_subtract_e421.flx` — E421 concrete invalid subtraction
- `196_effect_row_subtract_unresolved_single_e419.flx` — E419 single unresolved var
- `197_effect_row_subtract_unresolved_multi_e304.flx` — multi ambiguous vars (E304 at the annotation, before E420)
- `198_effect_row_subset_unsatisfied_e422.flx` — E422 unsatisfied subset
- `199_effect_row_subset_ordered_missing_e422.flx` — E422 ordered missing
- `200_effect_row_absent_ordering_linked_violation_e421.flx` — E421 deferred absent violation

---

## 9. Contributor Rules

When changing effect row semantics:

1. Update this document.
2. Add/update fixtures in `tests/programs/type_system/` and `tests/programs/type_system/failing/`.
3. If `EffectExpr` or `InferEffectRow` changes, update the constraint solver and `from_effect_expr`.
4. Run:
   ```bash
   cargo test --test type_inference type_inference_tests::
   cargo test --test integration compiler_rules_tests::
   cargo run --features llvm -- parity-check tests/programs/type_system --ways vm,llvm
   ```
5. Check that the VM and native backends report the same codes for any new diagnostic.
