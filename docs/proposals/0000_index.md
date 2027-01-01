# Proposals

Design proposals for the Flux language, compiler, runtime and tools. Copy
[the template](0000_template.md) to start one, and give it the next free number.

A proposal's folder says where it stands:

- `docs/proposals/`: open. It's a draft, it's accepted, or part of it is built.
- `docs/proposals/implemented/`: built.
- `docs/proposals/superseded/`: replaced by another proposal, or about code that has since been
  removed. Its header says which.

When a proposal is finished or replaced, move its file and update its row here. The proposal's own
header has the details: what was built, what is left and what replaced it.

## Open

| ID | Proposal | Status |
|---|---|---|
| 0003 | [Stdlib proposal](0003_stdlib_proposal.md) | Partially implemented |
| 0004 | [Language features proposal](0004_language_features_proposal.md) | Partially implemented |
| 0010 | [Advanced Linter (Post v0.1.0)](0010_advanced_linter.md) | Partially implemented |
| 0011 | [Phase 2 - Module System Enhancements](0011_phase2_module_system_enhancements.md) | Partially implemented |
| 0013 | [Phase 3 - Advanced Architecture & Future Foundations](0013_phase3_advanced_architecture.md) | Partially implemented |
| 0024 | [Runtime Instrumentation Hooks & Value Graph Tracer](0024_runtime_instrumentation_and_value_tracer.md) | Partially implemented |
| 0025 | [Pure Functional Language Vision](0025_pure_fp_language_vision.md) | Draft |
| 0027 | [Flux Language Syntax Specification](0027_language_syntax_specification.md) | Partially implemented |
| 0037 | [Flux Grammar Improvements](0037_grammar_improvements.md) | Partially implemented |
| 0040 | [Hygienic Macro System for Flux](0040_macro_system.md) | Draft |
| 0052 | [Auto-Currying and Placeholder Partial Application](0052_auto_currying_and_partial_application.md) | Draft |
| 0063 | [True FP completion program](0063_true_fp_completion_program.md) | Partially implemented |
| 0076 | [Flux Debug Toolkit](0076_debug_toolkit.md) | Draft |
| 0082 | [Effect-Directed Pipelines](0082_effect_directed_pipelines.md) | Draft |
| 0083 | [Typed Holes](0083_typed_holes.md) | Draft |
| 0096 | [Tracing GC for VM Values](0096_tracing_gc_for_vm_values.md) | Draft |
| 0099 | [Static Purity Completion](0099_static_purity_completion.md) | Partially implemented |
| 0107 | [General Tail-Call Elimination](0107_general_tail_call_elimination.md) | Partially implemented |
| 0109 | [VM Backend Optimizations](0109_vm_backend_optimizations.md) | Partially implemented |
| 0112 | [Shared Pipeline Optimizations](0112_shared_pipeline_optimizations.md) | Partially implemented |
| 0113 | [CFG Bytecode Full Coverage](0113_cfg_bytecode_full_coverage.md) | Draft |
| 0126 | [Diagnostic Rendering Improvements](0126_diagnostic_rendering_improvements.md) | Partially implemented |
| 0129 | [VM Improvements — GHCi-Inspired Optimizations](0129_vm_improvements_ghc_inspired.md) | Draft |
| 0130 | [Benchmark Framework — GHC + Koka Hybrid Approach](0130_benchmark_framework.md) | Partially implemented |
| 0135 | [Total Functions and Safe Arithmetic](0135_total_functions_and_safe_arithmetic.md) | Partially implemented |
| 0143 | [Actor Concurrency Roadmap (Aether-Aware)](0143_actor_concurrency_roadmap.md) | Deferred |
| 0163 | [Flux Language Server (LSP)](0163_flux_language_server.md) | Partially implemented |
| 0171 | [Effect System Polish and Hardening](0171_effect_system_polish_and_hardening.md) | Draft |
| 0173 | [Diagnostics Polish](0173_diagnostics_polish.md) | Draft |
| 0174 | [Async Effect & Concurrency Roadmap](0174_async_effect_concurrency.md) | Partially implemented |
| 0180 | [Flume distribution and repository split](0180_flume_distribution_and_repository_split.md) | Draft |
| 0181 | [Documentation Generation](0181_documentation_generation.md) | Draft |
| 0182 | [Type Class Syntax Completeness](0182_typeclass_syntax_completeness.md) | Draft |
| 0183 | [Constraint solver terminal states](0183_constraint_solver_terminal_states.md) | Partially implemented |
| 0184 | [Field access constraints](0184_field_access_constraints.md) | Partially implemented |
| 0185 | [Generalize by arity](0185_generalize_by_arity.md) | Partially implemented |
| 0186 | [Generics foundations](0186_generics_foundations.md) | Partially implemented |
| 0187 | [Specialisation, and generalize-by-arity on top of it](0187_specialisation.md) | Partially implemented |
| 0188 | [Flux Debugger — DAP, DWARF and time travel](0188_flux_debugger.md) | Partially implemented |
| 0189 | [Owned arguments are moved](0189_aether_owned_moves.md) | Draft |
| 0192 | [What native tests cost, and what to do about it](0192_native_test_cost.md) | Draft |
| 0193 | [Stating a parameter's ownership](0193_parameter_ownership_annotations.md) | Draft |
| 0194 | [A `Hash` class for map keys](0194_hash_class_for_map_keys.md) | Draft |
| 0195 | [Checked guarantees](0195_checked_guarantees.md) | Draft |
| 0196 | [`@fip` is a checked promise](0196_checked_fip.md) | Draft |
| 0197 | [Partiality as effects](0197_partiality_as_effects.md) | Draft |
| 0198 | [Opaque types and a total standard library](0198_opaque_types_and_total_stdlib.md) | Draft |
| 0199 | [Handler linearity and scoped concurrency](0199_handler_linearity_and_scoped_concurrency.md) | Draft |
| 0202 | [A runtime observer](0202_runtime_observer.md) | Draft |
| 0204 | [Cache identity without a hand-bumped epoch](0204_cache_identity.md) | Partially implemented |
| 0205 | [Native prompts that wrap a foreign yield, and tail-resumptive clauses run in place](0205_native_prompts_and_in_place_clauses.md) | Partially implemented |
| 0207 | [An in-place clause gives back its value, with no call of `resume`](0207_in_place_clauses_return_their_value.md) | Partially implemented |
| 0208 | [An inline perform, a static evidence index, and a clause branch that leaves its handle](0208_inline_perform_and_static_evidence_index.md) | Accepted |
| 0211 | [Native fibers for capture and resume, weighed against per-frame capture](0211_native_fibers.md) | Draft |
| 0212 | [Specialise a recursive function on a function or dictionary it passes on unchanged](0212_specialise_on_function_arguments.md) | Accepted |

## Implemented

| ID | Proposal | Status |
|---|---|---|
| 0001 | [Module Constants](implemented/0001_module_constants.md) | Implemented |
| 0002 | [Error Code Registry](implemented/0002_error_code_registry.md) | Implemented |
| 0005 | [Symbol Interning](implemented/0005_symbol_interning.md) | Implemented |
| 0006 | [Phase 1 - Module Split Plan](implemented/0006_phase1_module_split_plan.md) | Implemented |
| 0007 | [Visitor Pattern for Multi-Pass Compilation](implemented/0007_visitor_pattern.md) | Implemented |
| 0008 | [Base Functions Module Architecture](implemented/0008_builtins_module_architecture.md) | Implemented |
| 0012 | [Phase 2 - Advanced Module Split Plan](implemented/0012_phase2_module_split_plan.md) | Implemented |
| 0014 | [Lexer & Parser Code Review and Refactoring](implemented/0014_lexer_parser_code_review.md) | Implemented |
| 0016 | [Tail-Call Accumulator Optimization](implemented/0016_tail_call_accumulator_optimization.md) | Implemented |
| 0017 | [Persistent Collections and Garbage Collection](implemented/0017_persistent_collections_and_gc.md) | Implemented |
| 0018 | [Runtime and Language Evolution Roadmap](implemented/0018_runtime_language_evolution_roadmap.md) | Implemented |
| 0019 | [Zero-Copy Value Passing via Reference Counting](implemented/0019_zero_copy_value_passing.md) | Implemented |
| 0020 | [`map` / `filter` / `fold` Base Functions](implemented/0020_map_filter_fold_builtins.md) | Implemented |
| 0021 | [Stack Overflow Fix for Higher-Order Base Functions](implemented/0021_stack_overflow_fix_for_builtins.md) | Implemented |
| 0022 | [AST Traversal Framework](implemented/0022_ast_traversal_framework.md) | Implemented |
| 0028 | [Base — Auto-Imported Prelude Module](implemented/0028_base.md) | Implemented |
| 0030 | [Flow — Explicit Standard Library Modules](implemented/0030_flow.md) | Implemented |
| 0031 | [Cranelift JIT Backend for Flux](implemented/0031_cranelift_jit_backend.md) | Implemented |
| 0032 | [Type System with Algebraic Effects for Flux](implemented/0032_type_system_with_effects.md) | Implemented |
| 0033 | [JIT and Cache Compatibility](implemented/0033_jit_cache_compatibility.md) | Implemented |
| 0034 | [Base PrimOps — Structured PrimOp Layer](implemented/0034_builtin_primops.md) | Implemented |
| 0035 | [Unit Test Framework for Flux](implemented/0035_unit_test_framework.md) | Implemented |
| 0036 | [Multi-line String Literals](implemented/0036_multiline_strings.md) | Implemented |
| 0038 | [Deterministic Effect Replay](implemented/0038_deterministic_effect_replay.md) | Implemented |
| 0039 | [Typed Module Contracts (Boundary-First Typing)](implemented/0039_typed_module_contracts.md) | Implemented |
| 0041 | [NaN-boxing Runtime Optimization](implemented/0041_nan_boxing_runtime_optimization.md) | Implemented |
| 0042 | [Effect Rows and Constraint Solving for `with e`](implemented/0042_effect_rows_and_constraints.md) | Implemented |
| 0043 | [Pure Flux checklist](implemented/0043_pure_flux_checklist.md) | Implemented |
| 0044 | [Compiler Phase Pipeline Refactor and Performance Roadmap](implemented/0044_compiler_phase_pipeline_refactor.md) | Implemented |
| 0045 | [Garbage collection](implemented/0045_gc.md) | Implemented |
| 0046 | [Typed AST + TypeEnv Architecture (Post-0.0.4 HM Evolution)](implemented/0046_typed_ast_hm_architecture.md) | Implemented |
| 0047 | [ADT Semantics Deepening (Post-Sugar Hardening)](implemented/0047_adt_semantics_deepening.md) | Implemented |
| 0049 | [Effect Rows Completeness and Principal Solving](implemented/0049_effect_rows_completeness.md) | Implemented |
| 0050 | [Totality and Exhaustiveness Hardening](implemented/0050_totality_and_exhaustiveness_hardening.md) | Implemented |
| 0051 | [Any Fallback Reduction and Typed-Path Soundness](implemented/0051_any_fallback_reduction.md) | Implemented |
| 0054 | [0.0.4 HM/ADT/Exhaustiveness Critical Path + Post-0.0.4 Hardening Roadmap](implemented/0054_0_0_4_hm_adt_exhaustiveness_critical_path.md) | Implemented |
| 0055 | [Lexer Performance and Architecture Hardening](implemented/0055_lexer_performance_and_architecture.md) | Implemented |
| 0056 | [Parser Performance and Architecture Hardening](implemented/0056_parser_performance_and_architecture.md) | Implemented |
| 0057 | [Rich Diagnostics with Inferred Types — Elm-style Errors & Generic Parser](implemented/0057_parser_diagnostics_with_inferred_types.md) | Implemented |
| 0058 | [Contextual Diagnostics — Call-Site Arguments, Let Annotations, and Function Return Types](implemented/0058_contextual_diagnostics_callsite_let_return.md) | Implemented |
| 0059 | [Parser Error Experience — Keyword Aliases, Structural Messages, and Symbol Suggestions](implemented/0059_parser_error_experience.md) | Implemented |
| 0060 | [Parser Recovery Breadth, Diagnostic Precision, HM Hardening, and Type Checker Completeness](implemented/0060_parser_diagnostics_hm_typechecker_hardening.md) | Implemented |
| 0061 | [Stage-Aware Diagnostic Pipeline](implemented/0061_stage_aware_diagnostic_pipeline.md) | Implemented |
| 0064 | [Effect Row Variables (`\|e`) in EffectExpr](implemented/0064_effect_row_variables.md) | Implemented |
| 0070 | [Replace GcHandle with Perceus-managed Persistent Structures](implemented/0070_perceus_gc_heap_replacement.md) | Implemented |
| 0074 | [Base Function HM Signature Tightening](implemented/0074_base_signature_tightening.md) | Implemented |
| 0077 | [Type-Informed Optimization Pass](implemented/0077_type_informed_optimization.md) | Implemented |
| 0078 | [TypeSubst Lazy Normalization](implemented/0078_typesubst_lazy_normalization.md) | Implemented |
| 0079 | [Effect Row Solver Hardening](implemented/0079_effect_row_solver_hardening.md) | Implemented |
| 0080 | [Quality Diagnostics](implemented/0080_quality_diagnostics.md) | Implemented |
| 0081 | [Diagnostic Taxonomy](implemented/0081_diagnostic_taxonomy.md) | Implemented |
| 0084 | [Aether Memory Model](implemented/0084_aether_memory_model.md) | Implemented |
| 0086 | [Backend-Neutral Core IR](implemented/0086_backend_neutral_core_ir.md) | Implemented |
| 0098 | [Cranelift JIT Improvements & Flux IR Layer](implemented/0098_cranelift_jit_improvements.md) | Implemented |
| 0100 | [Core IR Consolidation](implemented/0100_core_ir_consolidation.md) | Implemented |
| 0101 | [Effect Handler Optimizations](implemented/0101_effect_handler_optimizations.md) | Implemented |
| 0102 | [Core IR Optimization Roadmap](implemented/0102_core_ir_optimization_roadmap.md) | Implemented |
| 0103 | [Unified Error Infrastructure](implemented/0103_unified_error_infrastructure.md) | Implemented |
| 0104 | [Flux Core IR](implemented/0104_flux_core_ir.md) | Implemented |
| 0105 | [LLVM Native Backend](implemented/0105_llvm_backend.md) | Implemented |
| 0106 | [Standalone Binary Emission](implemented/0106_standalone_binary_emission.md) | Implemented |
| 0114 | [Aether Perceus Completion Plan](implemented/0114_aether_perceus_completion_plan.md) | Implemented |
| 0116 | [CoreToLlvm — Text IR Code Generation Backend (GHC-style)](implemented/0116_llvm_text_ir_backend.md) | Implemented |
| 0118 | [Backend Consolidation — Two-Backend Architecture](implemented/0118_backend_consolidation.md) | Implemented |
| 0119 | [Typed LLVM Code Generation — Unboxed Values via HM Type Information](implemented/0119_typed_llvm_codegen.md) | Implemented |
| 0120 | [Unified Base Library — Single Source in Flux](implemented/0120_unified_base_library.md) | Implemented |
| 0121 | [Separate Module Compilation and Base Prelude](implemented/0121_separate_module_compilation.md) | Implemented |
| 0122 | [Explicit Stack and Tail Call Optimization](implemented/0122_explicit_stack_and_tco.md) | Implemented |
| 0123 | [Full Static Typing](implemented/0123_full_static_typing.md) | Implemented |
| 0124 | [Pointer Tagging — Replace NaN-Boxing with Tagged Integers](implemented/0124_pointer_tagging.md) | Implemented |
| 0125 | [Cons Lists as First-Class Default Collection](implemented/0125_cons_list_first_class.md) | Implemented |
| 0127 | [Type Inference Completion Roadmap](implemented/0127_type_inference_ghc_parity.md) | Implemented |
| 0132 | [Unified C Runtime — Aether RC](implemented/0132_unified_c_runtime_primops.md) | Implemented |
| 0133 | [Unified PrimOp — VM uses CorePrimOp](implemented/0133_unified_primop_enum.md) | Implemented |
| 0134 | [Shared Low-Level IR — Deprecate CFG](implemented/0134_shared_low_level_ir.md) | Implemented |
| 0137 | [Modular Aether Borrow Inference & Module Interface Caching](implemented/0137_modular_aether_and_module_interfaces.md) | Implemented |
| 0138 | [Flux Parity Ways and Differential Validation](implemented/0138_flux_parity_ways.md) | Implemented |
| 0139 | [Incremental Module Caching and Centralized Cache Layout](implemented/0139_incremental_module_caching.md) | Implemented |
| 0140 | [Native Backend Codegen Optimizations](implemented/0140_native_backend_codegen_optimizations.md) | Implemented |
| 0142 | [JIT Coverage Gaps](implemented/0142_jit_coverage_gaps.md) | Implemented |
| 0145 | [Type Classes](implemented/0145_type_classes.md) | Implemented |
| 0146 | [Type Class Hardening](implemented/0146_type_class_hardening.md) | Implemented |
| 0147 | [Constrained Type Parameters and Instance Context Enforcement](implemented/0147_constrained_type_params_and_instance_contexts.md) | Implemented |
| 0149 | [Early Operator Desugaring](implemented/0149_operator_desugaring.md) | Implemented |
| 0150 | [HKT Instance Resolution](implemented/0150_hkt_instance_resolution.md) | Implemented |
| 0151 | [Module-Scoped Type Classes](implemented/0151_module_scoped_type_classes.md) | Implemented |
| 0152 | [Named Fields for Data Types](implemented/0152_named_fields_for_data_types.md) | Implemented |
| 0153 | [Decouple Aether from Core IR](implemented/0153_decouple_aether_from_core_ir.md) | Implemented |
| 0154 | [CLI / Driver Architecture Split](implemented/0154_cli_driver_split.md) | Implemented |
| 0155 | [Core IR Parity Simplification](implemented/0155_core_ir_parity_simplification.md) | Implemented |
| 0156 | [Static Typing Completion Record](implemented/0156_static_typing_completion_roadmap.md) | Implemented |
| 0157 | [Explicit Core Types and Runtime Representation Split](implemented/0157_explicit_core_types_and_runtime_representation_split.md) | Implemented |
| 0158 | [Core Semantic Types and Backend Representation Split Execution](implemented/0158_core_semantic_types_and_backend_rep_split_execution.md) | Implemented |
| 0159 | [Signature-Directed Checking and Skolemisation](implemented/0159_signature_directed_checking_and_skolemisation.md) | Implemented |
| 0160 | [Static Typing Hardening Closure](implemented/0160_static_typing_hardening_closure.md) | Implemented |
| 0161 | [Effect System Decomposition and Capabilities](implemented/0161_effect_system_decomposition_and_capabilities.md) | Implemented |
| 0162 | [Unified Effect Handler Runtime](implemented/0162_unified_effect_handler_runtime.md) | Implemented |
| 0164 | [Internal PrimOp Contract and Stdlib Surface](implemented/0164_internal_primop_contract_and_stdlib_surface.md) | Implemented |
| 0165 | [IO Primop Migration to Effect Handlers](implemented/0165_io_primop_migration_to_effect_handlers.md) | Implemented |
| 0166 | [Pattern Exhaustiveness and Redundancy Checking](implemented/0166_pattern_exhaustiveness_and_redundancy_checking.md) | Implemented |
| 0167 | [Static Typing Contract Hardening](implemented/0167_static_typing_contract_hardening.md) | Implemented |
| 0168 | [HKT Polymorphic Dispatch Completion](implemented/0168_hkt_polymorphic_dispatch_completion.md) | Implemented |
| 0169 | [Parameterized Effect Handlers](implemented/0169_parameterized_handlers.md) | Implemented |
| 0170 | [Polymorphic Effect Operations](implemented/0170_polymorphic_effect_operations.md) | Implemented |
| 0172 | [Test Suite Reorganization by Compiler Phase](implemented/0172_test_suite_reorganization_by_compiler_phase.md) | Implemented |
| 0175 | [Interactive REPL — Phase 1 (Accumulate-Source MVP)](implemented/0175_interactive_repl.md) | Implemented |
| 0176 | [Interactive REPL — Phase 2 (Persistent-Compiler / Live-VM Engine)](implemented/0176_interactive_repl_persistent_engine.md) | Implemented |
| 0177 | [Flux Package Manager](implemented/0177_package_manager.md) | Implemented |
| 0178 | [OS Capabilities for Tooling](implemented/0178_os_capabilities_for_tooling.md) | Implemented |
| 0179 | [Typeclass Soundness and Extension Roadmap](implemented/0179_typeclass_soundness_dictionary_passing_and_associated_types.md) | Implemented |
| 0190 | [Verification toolkit — failing parity, optimizer ways, dump comparison, fuzzing](implemented/0190_verification_toolkit.md) | Implemented |
| 0191 | [Expected errors tied to a source line](implemented/0191_line_anchored_expected_errors.md) | Implemented |
| 0200 | [A consuming copy of a function that takes its argument apart](implemented/0200_aether_consuming_clones.md) | Implemented |
| 0201 | [A call does not continue onto the next line](implemented/0201_newline_call_boundary.md) | Implemented |
| 0203 | [Module-scoped compile failures](implemented/0203_module_scoped_compile_failures.md) | Implemented |
| 0206 | [Evidence as a persistent list, so a handler install costs the same at any depth](implemented/0206_constant_time_handler_install.md) | Implemented |
| 0209 | [Raw Int workers for direct calls](implemented/0209_raw_int_workers.md) | Implemented |
| 0210 | [Unboxed Float](implemented/0210_unboxed_float.md) | Implemented |
| 0213 | [Fully typed Core, with effect rows checked as limits](implemented/0213_fully_typed_core.md) | Implemented |

## Superseded

| ID | Proposal | Status |
|---|---|---|
| 0009 | [Macro System for Flux](superseded/0009_macro_system.md) | Superseded |
| 0015 | [Package/Module Workflow MVP](superseded/0015_package_module_workflow_mvp.md) | Superseded |
| 0023 | [Bytecode Decode & Pass-Oriented Rewriting API](superseded/0023_bytecode_decode_passes.md) | Superseded |
| 0026 | [Concurrency Model — Async/Await + Actors](superseded/0026_concurrency_model.md) | Superseded |
| 0029 | [Base + Flow — Auto-Imported Prelude and Standard Library](superseded/0029_base_and_flow.md) | Superseded |
| 0048 | [Typed Record Types](superseded/0048_typed_record_types.md) | Superseded |
| 0053 | [Traits and Typeclasses (Eq/Ord/Show/Functor)](superseded/0053_traits_and_typeclasses.md) | Superseded |
| 0062 | [Performance Stabilization Program (No New Features)](superseded/0062_performance_stabilization_program.md) | Superseded |
| 0065 | [Actor Effect Definition in Stdlib](superseded/0065_actor_effect_stdlib.md) | Superseded |
| 0066 | [Thread-per-Actor Runtime Handler (MVP)](superseded/0066_thread_per_actor_handler.md) | Superseded |
| 0067 | [GcHandle Cross-Actor Boundary Error](superseded/0067_gchandle_actor_boundary_error.md) | Superseded |
| 0068 | [Perceus Uniqueness Analysis in the Compiler](superseded/0068_perceus_uniqueness_analysis.md) | Superseded |
| 0069 | [Emit Rc::get_mut Fast Path for Unique Match Sites](superseded/0069_rcget_mut_fast_path.md) | Superseded |
| 0071 | [M:N Scheduler as Swappable Actor Handler](superseded/0071_mn_scheduler_actor_handler.md) | Superseded |
| 0072 | [Evidence Passing for Tail-Resumptive Effect Handlers](superseded/0072_evidence_passing_handlers.md) | Superseded |
| 0073 | [Eliminate Continuation Allocation for State and Reader Effects](superseded/0073_state_reader_continuation_elim.md) | Superseded |
| 0075 | [Effect Sealing](superseded/0075_effect_sealing.md) | Superseded |
| 0085 | [PrimOp / Base / Flow Boundary and Promotion Policy](superseded/0085_primop_base_flow_boundary.md) | Superseded |
| 0087 | [Compatibility and Editions Policy](superseded/0087_compatibility_and_editions_policy.md) | Superseded |
| 0095 | [Actor Runtime Architecture and Backend Isolation](superseded/0095_actor_runtime_architecture.md) | Superseded |
| 0097 | [JIT Default Path and Coverage](superseded/0097_jit_default_path_and_coverage.md) | Superseded |
| 0108 | [Base Function Effect Purity Audit](superseded/0108_base_function_effect_audit.md) | Superseded |
| 0110 | [Cranelift JIT Backend Optimizations](superseded/0110_cranelift_jit_optimizations.md) | Superseded |
| 0111 | [LLVM Backend Optimizations](superseded/0111_llvm_backend_optimizations.md) | Superseded |
| 0115 | [Local/Shared Runtime Stratification](superseded/0115_local_shared_runtime_stratification.md) | Superseded |
| 0117 | [CoreToLlvm Primop Expansion and Flux Prelude](superseded/0117_core_to_llvm_primop_prelude.md) | Superseded |
| 0128 | [Incremental Compilation](superseded/0128_incremental_compilation.md) | Superseded |
| 0131 | [PrimOp Effect Levels](superseded/0131_primop_effect_levels.md) | Superseded |
| 0136 | [Backend Parity Harness](superseded/0136_backend_parity_harness.md) | Superseded |
| 0141 | [Unified Effect Handlers — Koka-style Yield Model](superseded/0141_unified_effect_handlers.md) | Superseded |
