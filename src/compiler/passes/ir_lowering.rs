use std::rc::Rc;

use crate::cfg::{
    IrPassContext, IrProgram, lower_core_to_ir, lower_program_to_core_typed, run_ir_pass_pipeline,
};
use crate::core::CoreProgram;
use crate::core::passes::lint::LintFlags;
use crate::core::passes::{
    run_core_passes_making_copies, run_core_passes_with_interner_and_warnings,
};
use crate::diagnostics::Diagnostic;
use crate::syntax::program::Program;

use super::super::{Compiler, KeptCore};

impl Compiler {
    /// Phase 4: Lower AST to backend IR and run IR pass pipeline.
    ///
    /// `flags` says how to lint Core as lowered. Returns the lowered IR
    /// program, or drains accumulated errors on failure.
    pub(in crate::compiler) fn phase_ir_lowering(
        &mut self,
        program: &Program,
        flags: LintFlags,
    ) -> Result<IrProgram, Vec<Diagnostic>> {
        self.deferred_lowering_error = None;
        let mut program = program.clone();
        self.apply_named_field_desugar(&mut program);
        let class_env_ref =
            if self.class_env.classes.is_empty() { None } else { Some(&self.class_env) };
        let mut pre_pass_core = None;
        let debug = self.debug_level().is_enabled();
        let capture = debug.then_some(&mut pre_pass_core);
        let core = lower_program_to_core_typed(
            &program,
            &self.hm_expr_types,
            Some(&self.interner),
            Some(&self.type_env),
            Some(&self.type_records),
            class_env_ref,
            Some(&self.evidence_map),
            Some(self.module_member_schemes()),
            capture,
            flags,
        );
        let lowered = match core {
            Ok(core) => self.lower_core_after_passes(core, debug),
            Err(diag) => Err(diag),
        };
        let (mut ir_program, fbip_warnings) = match lowered {
            Ok(program) => program,
            // Codegen compiles every function on the AST path without IR,
            // which reports the unit's own errors. Finalization reports this
            // one only if there are none, so the unit still never runs.
            Err(mut diag) => {
                if diag.file().is_none() {
                    diag.set_file(self.file_path.clone());
                }
                self.deferred_lowering_error = Some(diag);
                return Ok(IrProgram {
                    top_level_items: Vec::new(),
                    functions: Vec::new(),
                    entry: crate::cfg::FunctionId(0),
                    globals: Vec::new(),
                    global_bindings: Vec::new(),
                    hm_expr_types: std::collections::HashMap::new(),
                    core: None,
                });
            }
        };
        self.warnings.extend(fbip_warnings);
        if let Some(core) = &pre_pass_core {
            self.record_debug_info(core);
        }
        if let Err(diag) = run_ir_pass_pipeline(&mut ir_program, &IrPassContext) {
            self.errors.push(diag);
            return Err(std::mem::take(&mut self.errors));
        }
        if self.analyze_enabled {
            self.tail_calls = super::super::collect_tail_calls_from_ir(&ir_program);
        }
        self.ir_function_symbols.clear();
        self.register_ir_function_symbols_from_backend(ir_program.functions());

        // Register dict globals (__dict_*) injected by dictionary elaboration.
        // These CoreDefs are created during Core-to-Core passes and weren't
        // predeclared during Phase 2 (which only sees AST function names).
        for &global_name in &ir_program.globals {
            let Some(name_str) = self.interner.try_resolve(global_name) else {
                continue;
            };
            if name_str.starts_with("__dict_") && self.symbol_table.resolve(global_name).is_none() {
                self.symbol_table
                    .define(global_name, crate::diagnostics::position::Span::default());
            }
        }

        Ok(ir_program)
    }

    /// Core's passes, then Aether and the CFG. Without `-g`, the passes copy
    /// a function for a known argument (proposal 0212). A debug build keeps
    /// the functions the program wrote, and the VM sets no `keep` to say so.
    #[allow(clippy::result_large_err)]
    fn lower_core_after_passes(
        &mut self,
        mut core: CoreProgram,
        debug: bool,
    ) -> Result<(IrProgram, Vec<Diagnostic>), Diagnostic> {
        let warnings = if debug {
            run_core_passes_with_interner_and_warnings(
                &mut core,
                &self.interner,
                self.type_optimize,
            )?
        } else {
            run_core_passes_making_copies(&mut core, &mut self.interner, self.type_optimize)?
        };
        let lowered = lower_core_to_ir(&core, &self.hm_expr_types, Some(&self.interner), warnings)?;
        self.kept_core = Some(KeptCore::Simplified(Rc::new(core)));
        Ok(lowered)
    }
}
