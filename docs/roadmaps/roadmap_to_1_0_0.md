# Flux Roadmap to 1.0.0

This is the **full** roadmap to `1.0.0`.

Unlike the narrower earlier draft, this roadmap includes:

- proposals with status `Not Implemented`
- proposals with status `Draft`
- proposals with status `Partially Implemented` when they are still relevant release work

It does **not** treat every proposal as a `1.0.0` blocker. The roadmap separates:

- **Core blockers**: work that should land before `1.0.0`
- **Optional / deferable**: valuable work that should not automatically delay `1.0.0`

## 1.0.0 definition

`1.0.0` should mean:

- a stable pure functional language core
- stable HM typing and algebraic effect semantics
- a coherent standard library and package/module workflow
- actor-based concurrency MVP
- a coherent Aether runtime direction
- trustworthy VM/JIT parity
- usable tests, diagnostics, and debugging workflow

It does **not** require:

- macros
- M:N scheduling
- deterministic replay
- NaN-boxing
- every advanced ergonomics feature

## Release roadmap

| Version | Theme | Core blockers | Optional / stretch |
|---|---|---|---|
| `0.0.5` ✅ | Static typing closure | `0127`, `0155`, `0156`, `0157`, `0158`, `0159`, `0160`, `0150`, `0116` | — |
| `0.0.6` | Finish partials + named fields | `0152`, `0151`, `0126`, `0135`, `0015` | `0011` |
| `0.0.7` | Generics foundations | `0186` stages 0–4 (binding groups, one quantification decision, evidence recorded) | — |
| `0.0.8` | Type classes | `0186` stage 5 (one evidence-passing translation), `0187`, `0185` stages 3–4 | `0083` |
| `0.0.9` | Tooling and language identity, and the type-class tail | `0010`, `0025`, `0182` + the Low type-class defects (D11–D16) | `0024` |
| `0.1.0` | First coherent preview | Consolidate `0.0.5` to `0.0.9` | — |
| `0.2.0` | Actor concurrency maturity | `0143` remaining phases | — |
| `0.3.0` | Reuse and ownership hardening | `0068`, `0069` | `0077` |
| `0.4.0` | Handler runtime unification | `0162` Phase 3 (Koka yield algorithm, VM↔LLVM parity by construction) | — |
| `0.5.0` | Capability-oriented effects | `0082`, selective handleable lifting per 0161 future-possibilities | — |
| `0.6.0` | Tooling and developer workflow | `0076`, `0188` S0–S6 (debugger: VM engine, native DWARF, DAP; includes `0038` as S1) | `0188` S7–S10, `0023` if still incomplete |
| `0.7.0` | Standard library and language polish | finish remaining `0003`/`0030` polish, docs/examples alignment, `0052` | `0082` |
| `0.8.0` | Pre-RC stabilization | `0062`, VM/LLVM parity sweep, performance and diagnostic freeze | `0041` |
| `0.9.0` | Release candidate line | compatibility policy, docs freeze, final parity hardening | — (`0038` moved into `0188` S1) |
| `0.9.5` | Conditional FP abstraction layer | any remaining constrained-polymorphism polish | — |
| `1.0.0` | Stable Flux | final stabilization and release promise | — |

## Release notes by version

### `0.0.5` — Syntax, diagnostics, type/effect closure

Core blockers:

- [0027_language_syntax_specification.md](../proposals/0027_language_syntax_specification.md)
- [0032_type_system_with_effects.md](../proposals/implemented/0032_type_system_with_effects.md)
- [0057_parser_diagnostics_with_inferred_types.md](../proposals/implemented/0057_parser_diagnostics_with_inferred_types.md)
- [0058_contextual_diagnostics_callsite_let_return.md](../proposals/implemented/0058_contextual_diagnostics_callsite_let_return.md)
- [0059_parser_error_experience.md](../proposals/implemented/0059_parser_error_experience.md)
- [0060_parser_diagnostics_hm_typechecker_hardening.md](../proposals/implemented/0060_parser_diagnostics_hm_typechecker_hardening.md)
- [0061_stage_aware_diagnostic_pipeline.md](../proposals/implemented/0061_stage_aware_diagnostic_pipeline.md)
- [0063_true_fp_completion_program.md](../proposals/0063_true_fp_completion_program.md)

Optional:

- [0037_grammar_improvements.md](../proposals/0037_grammar_improvements.md)

Exit criteria:

- core syntax is no longer moving casually
- effect/type semantics are clear and test-backed
- parser/type/effect diagnostics feel deliberate rather than transitional

### `0.0.6` — Stdlib and package workflow

Core blockers:

- [0030_flow.md](../proposals/implemented/0030_flow.md)
- [0177_package_manager.md](../proposals/implemented/0177_package_manager.md) (supersedes 0015; Phases 0–3 specified inline)
- [0003_stdlib_proposal.md](../proposals/0003_stdlib_proposal.md)
- [0029_base_and_flow.md](../proposals/superseded/0029_base_and_flow.md)

Optional:

- [0011_phase2_module_system_enhancements.md](../proposals/0011_phase2_module_system_enhancements.md)

Exit criteria:

- `Base` and `Flow` become a coherent public standard library story
- users can structure projects with a real module/package workflow

### `0.0.7` — Generics foundations

Rebuilding generics on GHC's model, in the order GHC does it: dependency
analysis, then one quantification decision, then evidence. Tracked in detail in
[generics_tasks.md](generics_tasks.md).

**What this displaces.** The tests/linter/identity theme this entry used to
carry is mostly *already done*: `0035` (unit test framework) and `0043` (pure
Flux checklist) are both in `proposals/implemented/`. What genuinely remains —
`0010` (advanced linter) and `0025` (pure FP vision) — moves to `0.0.9`.

Core blockers:

- [0186_generics_foundations.md](../proposals/0186_generics_foundations.md) stages 0–4
- [0184_field_access_constraints.md](../proposals/0184_field_access_constraints.md), whose field predicates stage 4's pinning depends on

Optional:

- [0024_runtime_instrumentation_and_value_tracer.md](../proposals/0024_runtime_instrumentation_and_value_tracer.md)

Exit criteria:

- definitions are grouped by *reference* and emitted in *dependency* order, so a
  forward reference between nested functions cannot lower to `Uninit`
- `types/quantify.rs` is the only place that decides what a binding quantifies
  over
- the solver *records* what it decided, keyed by `ExprId` plus argument position
  — consuming that record is 0.0.8

### `0.0.8` — Type classes

The half of the rebuild that *deletes* something. Six places independently
re-derive which instance a call site uses, kept in agreement by hand-written
comments; that duplication has produced the same bug five times. 0186 stage 5
replaces them with one evidence-passing translation.

**What this displaces.** Nothing that is still work. The compiler/runtime
architecture theme this entry used to carry has already landed: `0044` (phase
pipeline refactor) and `0086` (backend-neutral Core IR) are implemented, and
`0085` (PrimOp/Base/Flow boundary) is superseded. The entry was stale rather
than full.

Core blockers:

- [0186_generics_foundations.md](../proposals/0186_generics_foundations.md) stage 5
- [0187_specialisation.md](../proposals/0187_specialisation.md) — the precondition for generalize-by-arity, not an optimisation for later
- [0185_generalize_by_arity.md](../proposals/0185_generalize_by_arity.md) stages 3–5

Optional:

- [0023_bytecode_decode_passes.md](../proposals/superseded/0023_bytecode_decode_passes.md)

Exit criteria:

- one resolver decides what a call site passes; the six re-derivations are gone
- an unannotated function with parameters gets a scheme, and the optimisations
  that assumed it would not still fire — via specialisation, not by weakening
  the tests
- the class-dispatch bugs of Track D close at the root rather than one pass at a
  time

### `0.0.9` — Tooling and language identity

Its former contents have shipped. All three of the Aether-foundation blockers
this entry listed are gone from `docs/proposals/`:
[0084](../proposals/implemented/0084_aether_memory_model.md) and
[0070](../proposals/implemented/0070_perceus_gc_heap_replacement.md) are
implemented, and
[0067](../proposals/superseded/0067_gchandle_actor_boundary_error.md) is
superseded. Aether is the runtime direction already.

What lands here instead is the part of the 0.0.7 theme that is still open, the
generics rebuild having taken its slot:

- [0010_advanced_linter.md](../proposals/0010_advanced_linter.md)
- [0025_pure_fp_language_vision.md](../proposals/0025_pure_fp_language_vision.md)

**Also here, added 2026-09-11: the type-class tail.** 0.0.8 closes the
*semantics* — constrained generalization and every **High** type-class bug. What
it does not close is the class **surface** and a handful of Low defects, and
until now those belonged to no release at all. They land here because they are
independent of the evidence translation 0.0.8 is built around: pulling them
forward would add risk to the release already carrying the hard part.

- [0182_typeclass_syntax_completeness.md](../proposals/0182_typeclass_syntax_completeness.md)
  — parser only. More than one superclass
  (`class (Eq<a>, Show<a>) => Ord<a>`), a superclass over a non-variable type,
  and whether `where` becomes the single spelling for class contexts. Exactly
  one superclass is supported today.
- The Low type-class defects, none of them blocking:
  [KI-054](../known_issues.md#ki-054) and [KI-055](../known_issues.md#ki-055)
  (native: contextual-instance arity, unreferenced forwarding copies),
  [KI-068](../known_issues.md#ki-068) and
  [KI-084](../known_issues.md#ki-084) (a bare `Compiler` cannot supply instance
  bodies or build a contextual dictionary),
  [KI-074](../known_issues.md#ki-074) and
  [KI-075](../known_issues.md#ki-075) (a lowercase class name in `where`;
  `<a: C>` on a multi-parameter class) — roadmap items D11–D16.

Two things deliberately **not** scheduled, here or anywhere:

- **Functional dependencies.** No proposal exists. Flux reaches the same
  determination for field access with a post-unification pass instead, which is
  why its generalization rule needs a side condition GHC has no use for — see
  [the GHC comparison](../internals/typeclass_vs_ghc.md) §4.
- **[0184](../proposals/0184_field_access_constraints.md) stage 2**, genuinely
  record-polymorphic field access. Its evidence carries a runtime accessor,
  unlike stage 1's, so it is a different kind of work rather than a remainder.

Exit criteria:

- linting enforces the language's intended style rather than only checking it
- the project's identity is explicit: pure FP with effects
- the type-class **surface** is complete: more than one superclass is
  declarable, and no open type-class defect is above Low

### `0.1.0` — First coherent preview

This milestone means:

- core syntax and effect semantics are credible
- stdlib and module workflow are credible
- tests/linting exist
- compiler/runtime architecture direction is credible
- Aether direction is explicit

### `0.2.0` — Actor concurrency MVP

Core blockers:

- [0026_concurrency_model.md](../proposals/superseded/0026_concurrency_model.md)
- [0065_actor_effect_stdlib.md](../proposals/superseded/0065_actor_effect_stdlib.md)
- [0066_thread_per_actor_handler.md](../proposals/superseded/0066_thread_per_actor_handler.md)

Important interpretation:

- `0026` should be implemented **actor-first**
- general `async/await` should not be a `1.0.0` blocker

Exit criteria:

- Flux has a real concurrency story
- actor operations are effect-aware and work across VM/JIT

### `0.3.0` — Reuse and ownership

Core blockers:

- [0068_perceus_uniqueness_analysis.md](../proposals/superseded/0068_perceus_uniqueness_analysis.md)
- [0069_rcget_mut_fast_path.md](../proposals/superseded/0069_rcget_mut_fast_path.md)

Optional:

- [0077_type_informed_optimization.md](../proposals/implemented/0077_type_informed_optimization.md)
- [0114_aether_perceus_completion_plan.md](../proposals/implemented/0114_aether_perceus_completion_plan.md)

Exit criteria:

- Aether starts paying off in execution, not just design docs
- reuse legality is compiler-guided and testable

### `0.4.0` — Handler runtime maturity

Core blockers:

- [0072_evidence_passing_handlers.md](../proposals/superseded/0072_evidence_passing_handlers.md)
- [0073_state_reader_continuation_elim.md](../proposals/superseded/0073_state_reader_continuation_elim.md)

Exit criteria:

- effects/handlers are not merely surface syntax
- handler runtime strategy is mature enough for long-term confidence

### `0.5.0` — Records and capability-oriented effects

Core blockers:

- [0048_typed_record_types.md](../proposals/superseded/0048_typed_record_types.md)
- [0075_effect_sealing.md](../proposals/superseded/0075_effect_sealing.md)

Exit criteria:

- records fill a major missing data-model feature
- Flux’s effect system gains a serious capability/security dimension

### `0.6.0` — Tooling and developer workflow

Core blockers:

- [0076_debug_toolkit.md](../proposals/0076_debug_toolkit.md)
- [0083_typed_holes.md](../proposals/0083_typed_holes.md)
- [0188_flux_debugger.md](../proposals/0188_flux_debugger.md) stages S0–S6: shared debug-info model, effect tape (implements 0038), VM engine with reverse execution, `flux-dap`, native DWARF for VS Code and Xcode, debug parity harness

Optional if still unfinished:

- [0188_flux_debugger.md](../proposals/0188_flux_debugger.md) stages S7–S10 (effect, fiber and Aether views)
- [0024_runtime_instrumentation_and_value_tracer.md](../proposals/0024_runtime_instrumentation_and_value_tracer.md) (Part A is consumed by 0188 S2)
- [0023_bytecode_decode_passes.md](../proposals/superseded/0023_bytecode_decode_passes.md)

Exit criteria:

- users can debug Flux programs and Flux compilation stages without immediately dropping
  into Rust internals

### `0.7.0` — Standard library and language polish

Core blockers:

- finish any remaining stdlib polish still open under [0003_stdlib_proposal.md](../proposals/0003_stdlib_proposal.md) and [0030_flow.md](../proposals/implemented/0030_flow.md)

Optional:

- [0082_effect_directed_pipelines.md](../proposals/0082_effect_directed_pipelines.md)
- [0052_auto_currying_and_partial_application.md](../proposals/0052_auto_currying_and_partial_application.md)

Exit criteria:

- stdlib/docs/examples reflect the actual intended Flux style
- optional ergonomics can land here if stable enough

Revision:

- [0052_auto_currying_and_partial_application.md](../proposals/0052_auto_currying_and_partial_application.md)
  is now considered strategically important for Flux's pure functional style and should be
  treated as a likely pre-`1.0.0` feature, provided the design stays predictable and
  minimal.

### `0.8.0` — Pre-RC stabilization

Core blockers:

- [0062_performance_stabilization_program.md](../proposals/superseded/0062_performance_stabilization_program.md)
- VM/JIT parity sweep
- performance and diagnostics freeze

Optional:

- [0041_nan_boxing_runtime_optimization.md](../proposals/implemented/0041_nan_boxing_runtime_optimization.md)

Exit criteria:

- Flux is being hardened for release rather than widened
- performance and behavior are predictable enough for release candidates

### `0.9.0` — Release candidate line

Core blockers:

- compatibility policy
- docs freeze
- examples freeze
- final backend parity and release hardening

Optional:

- [0071_mn_scheduler_actor_handler.md](../proposals/superseded/0071_mn_scheduler_actor_handler.md)

Exit criteria:

- only stabilization work remains
- optional ambitious features either prove themselves or move out of the release path

### `0.9.5` — Conditional FP abstraction layer

This is a conditional milestone, only if the design remains minimal and does not destabilize
the path to `1.0.0`.

Candidate:

- [0053_traits_and_typeclasses.md](../proposals/superseded/0053_traits_and_typeclasses.md)

Exit criteria if shipped:

- the typeclass system remains small, teachable, and unsurprising
- it does not force large redesigns in typing, diagnostics, or standard library policy
- it supports Flux's pure FP direction without bloating the language surface

### `1.0.0` — Stable Flux

`1.0.0` means:

- stable pure FP identity
- stable type/effect core
- stable Base/Flow/package workflow
- stable actor concurrency MVP
- stable Aether direction
- strong diagnostics, testing, and debugging workflow
- trustworthy VM/JIT parity

## Recommended non-blockers for `1.0.0`

These should be treated as deferable unless they become unexpectedly easy and low-risk:

- [0009_macro_system.md](../proposals/superseded/0009_macro_system.md)
- [0040_macro_system.md](../proposals/0040_macro_system.md)
- [0041_nan_boxing_runtime_optimization.md](../proposals/implemented/0041_nan_boxing_runtime_optimization.md)
- [0071_mn_scheduler_actor_handler.md](../proposals/superseded/0071_mn_scheduler_actor_handler.md)
- [0038_deterministic_effect_replay.md](../proposals/implemented/0038_deterministic_effect_replay.md) (now delivered through 0188 S1, targeted at `0.6.0`)

## Biggest risks to the roadmap

The most likely ways to delay `1.0.0` are:

1. treating `0026` as “must ship full async/await” instead of actor-first
2. delaying Core IR / architecture work until after actors and Aether are already complex
3. trying to make macros and advanced scheduler work mandatory before release
4. shipping Aether-related implementation tracks without first locking the Aether model
5. shipping an overly complex typeclass design that fights Flux's minimal syntax goal

## Recommended project priority order

If schedule pressure appears, protect this order:

1. syntax/type/effect stability
2. stdlib/package workflow
3. compiler/runtime architecture cleanup
4. Aether foundation
5. actor concurrency MVP
6. reuse optimization
7. handler runtime maturity
8. tooling and stabilization

Everything else is negotiable.
