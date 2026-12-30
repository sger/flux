//! Proposal 0212 on the VM: compiling the copies Core makes of a function.
//!
//! With `-O`, `core::passes::spec_args` copies a function for a known lambda,
//! function or dictionary, and rewrites the calls to call the copy. A copy is
//! a Core definition with no statement in the source, so the statement-driven
//! codegen would never compile it. Here each copy is compiled from its IR
//! function, through the CFG compiler only, into the scope its origin is
//! defined in: the top level, or a module under the module's name.
//!
//! A copy is compiled before any statement of its scope, so before any of its
//! callers. A copy the CFG compiler can't compile has no AST to fall back
//! on: it goes into `uncompiled_copies`, the scope's copies are compiled
//! again without it, and its callers, which can't resolve it, fall back to the
//! AST compiler and call the origin.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use crate::{
    bytecode::{debug_info::FunctionDebugInfo, op_code::OpCode},
    cfg::{IrFunction, IrProgram},
    compiler::{Compiler, binding::Binding, symbol_scope::SymbolScope},
    core::passes::spec_args::is_copy_name,
    diagnostics::position::Span,
    runtime::{compiled_function::CompiledFunction, value::Value},
    syntax::{
        module_graph::module_binding_name, program::Program, statement::Statement, symbol::Symbol,
    },
};

/// A copy, and the scope its origin is defined in.
#[derive(Debug, Clone, Copy)]
pub(super) struct PlannedCopy {
    /// Its name in Core and in the IR: `<origin>$s<n>`.
    name: Symbol,
    /// The module its origin belongs to, by its binding name, or `None` at
    /// the top level.
    module: Option<Symbol>,
}

impl Compiler {
    /// Finds the copies in `ir_program` and the scope of each one's origin.
    ///
    /// A copy whose origin's name is defined in more than one scope, or in
    /// none, isn't planned. Nothing defines its name, so its callers fall back.
    pub(super) fn plan_copies(&mut self, program: &Program, ir_program: &IrProgram) {
        self.planned_copies.clear();
        self.uncompiled_copies.clear();

        let mut homes: HashMap<String, Vec<Option<Symbol>>> = HashMap::new();
        for statement in &program.statements {
            match statement {
                Statement::Function { name, .. } => {
                    homes.entry(self.sym(*name).to_string()).or_default().push(None);
                }
                Statement::Module { name, body, .. } => {
                    let binding = module_binding_name(self.sym(*name)).to_string();
                    let binding = self.interner.intern(&binding);
                    for statement in &body.statements {
                        if let Statement::Function { name, .. } = statement {
                            let name = self.sym(*name).to_string();
                            homes.entry(name).or_default().push(Some(binding));
                        }
                    }
                }
                _ => {}
            }
        }

        for function in ir_program.functions() {
            let Some(name) = function.name else { continue };
            let text = self.sym(name);
            if !is_copy_name(text) {
                continue;
            }
            // A copy of a copy is `<origin>$s<n>$s<m>`; `$` is in no Flux name.
            let origin = text.split('$').next().unwrap_or_default();
            if let Some([module]) = homes.get(origin).map(Vec::as_slice) {
                self.planned_copies.push(PlannedCopy { name, module: *module });
            }
        }
    }

    /// Defines and compiles the planned copies whose origin is in `module`
    /// (`None`: the top level), in the scope being compiled.
    pub(super) fn compile_copies(&mut self, module: Option<Symbol>, ir_program: &IrProgram) {
        let planned: Vec<PlannedCopy> =
            self.planned_copies.iter().filter(|copy| copy.module == module).copied().collect();
        let mut copies: Vec<(Symbol, &IrFunction)> = Vec::new();
        for copy in planned {
            let Some(function) =
                ir_program.functions().iter().find(|function| function.name == Some(copy.name))
            else {
                continue;
            };
            let binding = match module {
                Some(module) => self.interner.intern_join(module, copy.name),
                None => copy.name,
            };
            if self.symbol_table.resolve(binding).is_none() {
                self.symbol_table.define(binding, Span::default());
            }
            copies.push((binding, function));
        }

        // Each round compiles every copy not yet given up on. One that fails
        // may be called by one compiled before it, so the round is undone.
        loop {
            let scope = self.scopes[self.scope_index].clone();
            let constants = self.constants.len();
            let mut failed = None;
            for &(binding, function) in &copies {
                if !self.uncompiled_copies.contains(&binding)
                    && !self.compile_copy(binding, ir_program, function)
                {
                    failed = Some(binding);
                    break;
                }
            }
            let Some(failed) = failed else { break };
            self.uncompiled_copies.insert(failed);
            self.scopes[self.scope_index] = scope;
            self.constants.truncate(constants);
        }
    }

    /// Whether a call may name `binding`: a copy only once it is compiled.
    pub(super) fn is_callable_copy(&self, binding: &Binding) -> bool {
        !self.uncompiled_copies.contains(&binding.name)
    }

    /// Compiles one copy and stores it in its global, or returns `false` and
    /// leaves the scope as it found it, apart from the constants.
    fn compile_copy(
        &mut self,
        binding: Symbol,
        ir_program: &IrProgram,
        function: &IrFunction,
    ) -> bool {
        let Some(symbol) = self.symbol_table.resolve(binding) else { return false };
        // A copy is a top-level function: it has a global and captures nothing.
        // Two parameters with one name would share a slot.
        let mut names = HashSet::new();
        if symbol.symbol_scope != SymbolScope::Global
            || !function.captures.is_empty()
            || !function.params.iter().all(|param| names.insert(param.name))
        {
            return false;
        }

        self.enter_scope();
        let previous_function_name = self.current_function_name.replace(binding);
        self.symbol_table.define_function_name(binding, Span::default());
        for param in &function.params {
            self.symbol_table.define(param.name, Span::default());
        }
        let compiled = matches!(
            self.try_compile_ir_cfg_function_body(ir_program, function, binding),
            Some(Ok(()))
        );
        let captures = !self.symbol_table.free_symbols.is_empty();
        let num_locals = self.symbol_table.num_definitions;
        let (instructions, locations, files, effect_summary) = self.leave_scope();
        self.current_function_name = previous_function_name;
        if !compiled || captures {
            return false;
        }

        let debug_info =
            FunctionDebugInfo::new(Some(self.sym(binding).to_string()), files, locations)
                .with_effect_summary(effect_summary);
        let function = CompiledFunction::new(
            instructions,
            num_locals,
            function.params.len(),
            Some(debug_info),
        );
        let index = self.add_constant(Value::Function(Arc::new(function)));
        self.emit_closure_index(index, 0);
        self.emit(OpCode::OpSetGlobal, &[symbol.index]);
        true
    }
}
