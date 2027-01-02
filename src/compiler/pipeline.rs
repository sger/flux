use std::borrow::Cow;

use crate::ast::expand_effect_aliases::expand_effect_aliases_in_program;
use crate::ast::expand_type_aliases::expand_type_aliases_in_program;
use crate::ast::route_effectful_primops::route_effectful_primops_and_synthesize_handlers;
use crate::core::passes::lint::LintFlags;
use crate::diagnostics::{Diagnostic, Severity};
use crate::shared::pass_times::time;
use crate::syntax::program::Program;
use crate::syntax::statement::Statement;
use crate::syntax::symbol::Symbol;
use crate::types::class_dispatch::generate_dispatch_functions;

use super::{Compiler, MainValidationState};

/// Result of Phase 1 (collection + validation), consumed by later phases.
pub(super) struct CollectionResult {
    pub(super) main_state: MainValidationState,
}

/// Result of Phase 3 (type inference), consumed by Phases 4–6.
pub(super) struct TypeInferenceResult<'a> {
    pub(super) final_program: Cow<'a, Program>,
    pub(super) hm_diagnostics: Vec<Diagnostic>,
}

impl Compiler {
    /// Orchestrates the full compile pipeline.
    ///
    /// Phases are executed in order; inter-phase data flows through
    /// [`CollectionResult`] and [`TypeInferenceResult`] structs.
    pub(super) fn run_pipeline(&mut self, program: &Program) -> Result<(), Vec<Diagnostic>> {
        // Phase 0: Reset per-file state
        self.phase_reset();

        self.validate_reserved_primop_names(program);

        // Phase 0b (Proposal 0165): route effectful prelude primop calls
        // through `perform` and wrap entrypoints with compiler-provided
        // default handlers before collection/inference see the program.
        let imported_effects = self.imported_default_effects();
        let routing = time("route primops", || {
            route_effectful_primops_and_synthesize_handlers(
                program,
                &mut self.interner,
                &self.user_declared_effect_names,
                &imported_effects,
            )
        });
        self.routed_call_perform_ids = routing.routed_call_perform_ids;
        let routed_program = routing.program;
        let program = &routed_program;

        // The unit's own function names, before anything consults an imported
        // contract. A definition here shadows an import of the same name.
        self.unit_function_names = collect_unit_function_names(program);

        // Phase 1: Collect definitions + validate structure
        let collection = time("collection", || self.phase_collection(program));

        // Phase 1b: Generate dispatch functions for type class instances.
        // This injects mangled instance methods + dispatch functions into the
        // program AST so they compile through the normal pipeline.
        let class_augmented;
        let program = if !self.class_env.classes.is_empty() {
            let additional_reserved_names = self
                .symbol_table
                .all_symbol_names()
                .into_iter()
                .collect::<std::collections::HashSet<_>>();
            let dispatch_options = crate::types::class_dispatch::DispatchGenerationOptions {
                include_builtin_instances: !self.is_flow_library_file(),
            };
            let extra = time("class dispatch", || {
                generate_dispatch_functions(
                    &program.statements,
                    &self.class_env,
                    &mut self.interner,
                    &additional_reserved_names,
                    dispatch_options,
                )
            });
            if !extra.is_empty() {
                class_augmented = self.inject_generated_dispatch_functions(program, extra);
                &class_augmented
            } else {
                program
            }
        } else {
            program
        };

        // Phase 1c: replace aliases, so later phases never see one.
        let alias_expanded = time("expand aliases", || self.expand_aliases(program));
        let program = alias_expanded.as_ref();

        // Phase 2: Predeclare function names
        time("predeclaration", || self.phase_predeclaration(program, &collection));

        // Phase 3: Type inference
        let ti = time("type inference", || self.phase_type_inference(program));
        self.declare_evidence_dictionary_globals();

        // Phase 4: IR lowering (uses the possibly-optimized program)
        let effective_program = ti.final_program.as_ref();
        // A program inference refuses has types that disagree: its own errors
        // say so, not the lint.
        let has_error =
            |diags: &[Diagnostic]| diags.iter().any(|d| d.severity() == Severity::Error);
        let flags = if has_error(&self.errors) || has_error(&ti.hm_diagnostics) {
            LintFlags::LOWERED
        } else {
            LintFlags::COMPILED
        };
        let ir_program = self.phase_ir_lowering(effective_program, flags)?;

        // Phase 5: Code generation
        time("bytecode codegen", || self.phase_codegen(effective_program, &ir_program));

        // Phase 6: Finalization
        time("finalization", || self.phase_finalization(program, &collection, ti.hm_diagnostics))
    }

    /// `program` with each type alias and effect alias replaced by what it
    /// stands for. Both must be collected first.
    ///
    /// Type aliases (proposal 0174) go before effect aliases (proposal 0161):
    /// a type alias's body may carry a row (`alias Stream<a> = () -> Option<a>
    /// with Async`), which is only in the AST once the type alias has been
    /// substituted. Expanding effects first left it as a single atom `Async`
    /// while every other row was decomposed.
    /// See KI-094.
    pub(super) fn expand_aliases<'a>(&mut self, program: &'a Program) -> Cow<'a, Program> {
        let mut program = Cow::Borrowed(program);
        if !self.transparent_type_aliases.is_empty() {
            let diagnostics = expand_type_aliases_in_program(
                program.to_mut(),
                &self.transparent_type_aliases,
                &self.file_path,
            );
            self.errors.extend(diagnostics);
        }
        if !self.effect_row_aliases.is_empty() {
            expand_effect_aliases_in_program(program.to_mut(), &self.effect_row_aliases);
        }
        program
    }
}

/// Every function name a program defines, at top level or inside a `module`.
///
/// Nested functions are deliberately left out: they are scoped to their
/// enclosing body, while this set is consulted for unqualified names anywhere
/// in the unit.
fn collect_unit_function_names(program: &Program) -> std::collections::HashSet<Symbol> {
    fn walk(statements: &[Statement], out: &mut std::collections::HashSet<Symbol>) {
        for statement in statements {
            match statement {
                Statement::Function { name, .. } => {
                    out.insert(*name);
                }
                Statement::Module { body, .. } => walk(&body.statements, out),
                _ => {}
            }
        }
    }
    let mut names = std::collections::HashSet::new();
    walk(&program.statements, &mut names);
    names
}
