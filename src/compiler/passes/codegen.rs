use std::{collections::HashMap, sync::Arc};

use crate::bytecode::op_code::{OpCode, make};
use crate::cfg::IrProgram;
use crate::compiler::symbol_scope::SymbolScope;
use crate::core::{CoreBinderId, CoreExpr, CorePrimOp};
use crate::diagnostics::DiagnosticPhase;
use crate::runtime::{compiled_function::CompiledFunction, value::Value};
use crate::syntax::{
    Identifier, interner::Interner, pattern_validate::validate_program_patterns, program::Program,
    statement::Statement,
};
use crate::types::{
    class_env::{ClassEnv, InstanceDef},
    instance_dictionary::{InstanceTypes, superclass_dictionaries},
    translate::DictArg,
};

use super::super::{Compiler, closure_op, tag_diagnostics, tuple_op};

/// Whether compiling `statement` emits code that runs when the module loads.
///
/// A declaration binds a name and evaluates nothing; these evaluate. The
/// distinction is what decides where the dictionary globals are stored — see
/// `phase_codegen`.
fn runs_at_load_time(statement: &Statement) -> bool {
    match statement {
        Statement::Let { .. }
        | Statement::LetDestructure { .. }
        | Statement::Assign { .. }
        | Statement::Expression { .. }
        | Statement::Return { .. } => true,
        Statement::Function { .. }
        | Statement::Module { .. }
        | Statement::Import { .. }
        | Statement::Data { .. }
        | Statement::EffectDecl { .. }
        | Statement::EffectAlias { .. }
        | Statement::Class { .. }
        | Statement::Instance { .. }
        | Statement::TypeAlias(_) => false,
    }
}

impl Compiler {
    /// Phase 5: Pattern validation and compile all statements to bytecode.
    pub(in crate::compiler) fn phase_codegen(&mut self, program: &Program, ir_program: &IrProgram) {
        let mut pattern_diags = validate_program_patterns(program, &self.file_path, &self.interner);
        tag_diagnostics(&mut pattern_diags, DiagnosticPhase::Validation);
        self.errors.extend(pattern_diags);

        // The dictionary globals are stored once before the first statement
        // that can *run*, and again after the whole program is compiled.
        //
        // A top-level value definition's initializer executes at module load
        // time, and if it calls a constrained function it reads a `__dict_*`
        // slot. Stored only at the end, that slot is still `None` when the
        // initializer runs, and the call fails as `E1001 Cannot call
        // non-function value` — naming the dictionary constructor rather than
        // the user's function, which is what made this look like a problem
        // with the callee (KI-083).
        //
        // Not stored first either: a dictionary is built from its instance's
        // compiled methods, so those globals must already hold their closures.
        // The boundary satisfies both — every declaration ahead of the first
        // executable statement has been compiled, and nothing has executed
        // yet. An instance declared *after* a value definition that needs it
        // stays out of reach, which is the rule the top level already follows:
        // a value definition cannot call a function declared below it either.
        let mut dictionaries_stored = false;
        // A copy is compiled before its callers, which then call it (0212).
        self.plan_copies(program, ir_program);
        self.compile_copies(None, ir_program);
        for statement in &program.statements {
            if !dictionaries_stored && runs_at_load_time(statement) {
                self.store_dictionary_globals(ir_program);
                dictionaries_stored = true;
            }
            // Continue compilation even if there are errors
            let compile_result = match statement {
                Statement::Function {
                    name,
                    parameters,
                    parameter_types,
                    return_type,
                    effects,
                    body,
                    intrinsic,
                    span,
                    id,
                    ..
                } => {
                    let effective_effects: Vec<crate::syntax::effect_expr::EffectExpr> =
                        if effects.is_empty() {
                            self.lookup_unqualified_contract(*name, parameters.len())
                                .map(|contract| contract.effects.clone())
                                .unwrap_or_default()
                        } else {
                            effects.clone()
                        };
                    let ir = self
                        .find_ir_top_level_function(ir_program, *name)
                        .map(|function| (ir_program, function));
                    let result = self.compile_function_statement(
                        *name,
                        parameters,
                        parameter_types,
                        return_type,
                        &effective_effects,
                        body,
                        *intrinsic,
                        ir,
                        *span,
                        *id,
                    );
                    if self.scope_index == 0 {
                        self.file_scope_symbols.insert(*name);
                    }
                    result
                }
                Statement::Module { name, body, span } => {
                    self.compile_module_statement(*name, body, span.start, Some(ir_program))
                }
                _ => self.compile_statement(statement),
            };
            if let Err(err) = compile_result {
                let mut diag = *err;
                if diag.phase().is_none() {
                    diag.set_phase(DiagnosticPhase::TypeCheck);
                }
                self.errors.push(diag);
            }
        }

        // Stored again, unconditionally: the boundary above can only build a
        // dictionary from the methods compiled before it, so an instance
        // declared after the first executable statement would be left holding
        // unassigned slots. Re-storing makes the boundary a strict addition
        // rather than a move, and the two agree wherever both can build a
        // dictionary at all.
        self.store_dictionary_globals(ir_program);

        // The aliases are emitted here and *only* here. Each copies a
        // module-qualified instance method into its canonical name, so run
        // before the module has initialized its functions they would copy
        // `None` over the canonical binding — the very binding a dictionary
        // constructor reads when it is finally called. That is what the
        // boundary store above would otherwise walk straight into.
        self.emit_instance_method_aliases(ir_program);
    }

    /// Store the dictionary globals: the ones this unit defines, and the ones
    /// it imports.
    ///
    /// Both are values built from already-compiled functions, and both are
    /// read by any constrained call. The instance-method aliases are
    /// deliberately not here — see the call site.
    fn store_dictionary_globals(&mut self, ir_program: &IrProgram) {
        self.emit_dict_globals(ir_program);
        self.emit_imported_dict_globals(ir_program);
    }

    /// Store the dictionary globals of instances this unit imports.
    ///
    /// `emit_dict_globals` can only store what this unit's Core defines, and a
    /// cached dependency contributes no Core at all. Its `__dict_*` symbol is
    /// still declared here (`preload_imported_instance_schemes`) because a
    /// constrained call across the module boundary names it, so without this
    /// the global reads back as `None` and the call fails with
    /// `E1001 Cannot call non-function value` (KI-061).
    ///
    /// The layout rebuilt here is [`ClassEnv::dictionary_layout`]'s, the same
    /// one `emit_dict_globals` reproduces from Core.
    ///
    /// [`ClassEnv::dictionary_layout`]: crate::types::class_env::ClassEnv::dictionary_layout
    fn emit_imported_dict_globals(&mut self, ir_program: &IrProgram) {
        let locally_defined: std::collections::HashSet<crate::syntax::Identifier> = ir_program
            .core
            .as_ref()
            .map(|core| {
                core.defs.iter().filter(|def| def.is_dict_def).map(|def| def.name).collect()
            })
            .unwrap_or_default();

        let plans = self.imported_dictionary_plans(&locally_defined);
        for (_, dict_binding, plan) in in_dependency_order(plans) {
            if self.emit_dictionary(&plan) {
                self.emit(OpCode::OpSetGlobal, &[dict_binding]);
            }
        }
    }

    /// The dictionary globals this unit must store on behalf of its imports,
    /// each with its name and global index.
    fn imported_dictionary_plans(
        &mut self,
        locally_defined: &std::collections::HashSet<Identifier>,
    ) -> Vec<(Identifier, usize, DictionaryPlan)> {
        let imported = |instance: &InstanceDef| {
            let dict_str = crate::types::class_env::dictionary_name(
                instance.class_id,
                &instance.type_key,
                &self.interner,
            );
            let dict_name = self.interner.lookup(&dict_str)?;
            if locally_defined.contains(&dict_name) {
                return None;
            }
            let dict_binding = self.symbol_table.resolve(dict_name)?;
            if dict_binding.symbol_scope != SymbolScope::Global {
                return None;
            }
            let plan = DictionaryPlan::of_instance(instance, &self.class_env, &self.interner)?;
            // A marker class (`Sendable`) has no superclasses and no methods,
            // so its dictionary holds nothing and no call can project from it.
            // Storing one would be an `OpTuple 0` in every program.
            (!plan.slots.is_empty()).then_some((dict_name, dict_binding.index, plan))
        };
        self.class_env.instances.iter().filter_map(imported).collect()
    }

    /// Emit bytecode to construct and store dictionary globals.
    ///
    /// A dictionary global has one of two shapes, and both must be stored.
    /// A plain instance lowers to a `MakeTuple` of method references. A
    /// contextual instance (`instance Eq<a> => Eq<List<a>>`) lowers to a
    /// `Lam` taking the context dictionaries and returning that tuple, so it
    /// is stored as the compiled dictionary-constructor function itself.
    ///
    /// Handling only the tuple shape left the contextual global *declared*
    /// (`ir_lowering` registers a slot for every `__dict_*`) but never
    /// *stored*, so the VM read it back as `None` and reported
    /// `E1001 Cannot call non-function value` (Proposal 0179 Stage 2).
    fn emit_dict_globals(&mut self, ir_program: &IrProgram) {
        let Some(core) = ir_program.core.as_ref() else {
            return;
        };

        // Read first, so the emit loop below borrows `self` mutably without
        // holding a borrow of `core`.
        let plans: Vec<(Identifier, DictionaryPlan)> = core
            .defs
            .iter()
            .filter(|def| def.is_dict_def)
            .filter_map(|def| Some((def.name, DictionaryPlan::of_core(&def.expr)?)))
            .collect();

        for (dict_name, plan) in &plans {
            let Some(dict_binding) = self.symbol_table.resolve(*dict_name) else {
                continue;
            };
            if self.emit_dictionary(plan) {
                self.emit(OpCode::OpSetGlobal, &[dict_binding.index]);
            }
        }
    }

    /// Module bodies qualify their generated instance methods (for example
    /// `Flow.Json.__tc_Encode_Int_encode`), while typed dispatch refers to the
    /// canonical hidden name (`__tc_Encode_Int_encode`).  Install the latter
    /// as an alias after the module has initialized its functions.  Interface
    /// preloading already creates these canonical bindings; this also covers
    /// no-cache builds, where the dependency AST is compiled through the same
    /// compiler and no serialized interface supplies the alias.
    fn emit_instance_method_aliases(&mut self, ir_program: &IrProgram) {
        if ir_program.core.is_none() {
            return;
        }
        let aliases: Vec<(usize, usize)> = self
            .symbol_table
            .global_bindings()
            .into_iter()
            .filter_map(|source| {
                let qualified = self.interner.resolve(source.name);
                let (_, suffix) = qualified.rsplit_once('.')?;
                if !crate::types::class_env::is_generated_instance_method(suffix) {
                    return None;
                }
                let alias = self.interner.lookup(suffix)?;
                let target = self.symbol_table.resolve(alias)?;
                Some((source.index, target.index))
            })
            .collect();

        for (source, target) in aliases {
            self.emit(OpCode::OpGetGlobal, &[source]);
            self.emit(OpCode::OpSetGlobal, &[target]);
        }
    }

    /// Push the dictionary `plan` describes: a tuple, or for a contextual
    /// instance the function that builds one. Returns `false`, having pushed
    /// nothing, if a global it names doesn't resolve.
    ///
    /// The Core shape being reproduced for the function is
    /// `λctx. MakeTuple(λargs. __tc_Class_Type_method(ctx, args))`: the outer
    /// function takes the context dictionaries, and each method slot is a
    /// closure capturing them and forwarding to the already-compiled mangled
    /// method, which takes those dictionaries as leading parameters.
    ///
    /// This is assembled directly rather than compiled from Core, because the
    /// definition is synthesised by a Core pass and so never exists as an AST
    /// function that `phase_codegen` could lower.
    fn emit_dictionary(&mut self, plan: &DictionaryPlan) -> bool {
        // Before emitting anything: a partial load would leave operands
        // stranded on the stack, and a slot short of the layout would shift
        // every slot after it.
        let Some(code) = self.dictionary_code(plan) else {
            return false;
        };
        if plan.context_arity == 0 {
            for (op, operands) in &code {
                self.emit(*op, operands);
            }
            return true;
        }
        let mut body: Vec<u8> =
            code.iter().flat_map(|(op, operands)| make(*op, operands)).collect();
        body.push(OpCode::OpReturnValue as u8);
        let constructor = CompiledFunction::new(body, plan.context_arity, plan.context_arity, None);
        let constructor_index = self.add_constant(Value::Function(Arc::new(constructor)));
        self.emit_closure_index(constructor_index, 0);
        true
    }

    /// The instructions that build the tuple `plan` describes, with the
    /// context dictionaries in the first locals.
    fn dictionary_code(&mut self, plan: &DictionaryPlan) -> Option<Vec<(OpCode, Vec<usize>)>> {
        let mut code = Vec::new();
        for slot in &plan.slots {
            match slot {
                DictionarySlot::Value(value) => self.dictionary_value_code(value, &mut code)?,
                // A closure over a forwarder that captures the context
                // dictionaries as free variables.
                DictionarySlot::Method { mangled, arity } => {
                    let method = self.global_index(*mangled)?;
                    let context_arity = plan.context_arity;
                    let forwarder = Self::contextual_dict_forwarder(method, context_arity, *arity);
                    let forwarder = self.add_constant(Value::Function(Arc::new(forwarder)));
                    code.extend((0..context_arity).map(|ctx| (OpCode::OpGetLocal, vec![ctx])));
                    let op = closure_op(forwarder, context_arity);
                    code.push((op, vec![forwarder, context_arity]));
                }
            }
        }
        let count = plan.slots.len();
        code.push((tuple_op(count), vec![count]));
        Some(code)
    }

    fn dictionary_value_code(
        &mut self,
        value: &DictionaryValue,
        code: &mut Vec<(OpCode, Vec<usize>)>,
    ) -> Option<()> {
        match value {
            DictionaryValue::Global(name) => {
                code.push((OpCode::OpGetGlobal, vec![self.global_index(*name)?]));
            }
            DictionaryValue::Context(index) => code.push((OpCode::OpGetLocal, vec![*index])),
            DictionaryValue::Field(object, index) => {
                self.dictionary_value_code(object, code)?;
                code.push((OpCode::OpTupleIndex, vec![*index]));
            }
            DictionaryValue::Applied(function, args) => {
                code.push((OpCode::OpGetGlobal, vec![self.global_index(*function)?]));
                for arg in args {
                    self.dictionary_value_code(arg, code)?;
                }
                code.push((OpCode::OpCall, vec![args.len()]));
            }
        }
        Some(())
    }

    fn global_index(&mut self, name: Identifier) -> Option<usize> {
        let binding = self.symbol_table.resolve(name)?;
        (binding.symbol_scope == SymbolScope::Global).then_some(binding.index)
    }

    /// Build the per-method forwarder `λargs. method(ctx.., args..)`.
    ///
    /// The context dictionaries arrive as free variables (captured by the
    /// enclosing constructor) and are passed ahead of the caller's arguments,
    /// matching the leading dictionary parameters that dictionary elaboration
    /// gave the mangled method.
    fn contextual_dict_forwarder(
        global_index: usize,
        context_arity: usize,
        arity: usize,
    ) -> crate::runtime::compiled_function::CompiledFunction {
        let mut code = Vec::new();
        push_operand(&mut code, OpCode::OpGetGlobal, global_index);
        for ctx in 0..context_arity {
            push_operand(&mut code, OpCode::OpGetFree, ctx);
        }
        for arg in 0..arity {
            push_operand(&mut code, OpCode::OpGetLocal, arg);
        }
        code.push(OpCode::OpCall as u8);
        code.push((context_arity + arity) as u8);
        code.push(OpCode::OpReturnValue as u8);

        crate::runtime::compiled_function::CompiledFunction::new(code, arity, arity, None)
    }
}

/// How a `__dict_*` global is built when a module loads.
///
/// The slots and their order are [`ClassEnv::dictionary_layout`]'s.
struct DictionaryPlan {
    /// How many context dictionaries it takes. With none it is a tuple, and
    /// otherwise a function from them to one.
    context_arity: usize,
    slots: Vec<DictionarySlot>,
}

enum DictionarySlot {
    /// A superclass's dictionary, or the method of an instance with no
    /// context, which is a function already.
    Value(DictionaryValue),
    /// A method of a contextual instance, given the context dictionaries.
    Method {
        /// The mangled `__tc_{Class}_{Type}_{method}` symbol.
        mangled: Identifier,
        /// How many arguments the caller supplies, excluding the leading
        /// context dictionaries.
        arity: usize,
    },
}

/// A value worked out where a dictionary is built.
enum DictionaryValue {
    Global(Identifier),
    /// One of the context dictionaries, by position.
    Context(usize),
    /// What a dictionary holds at an index: a superclass's.
    Field(Box<DictionaryValue>, usize),
    /// A contextual instance's dictionary, given its context's.
    Applied(Identifier, Vec<DictionaryValue>),
}

impl DictionaryPlan {
    /// The dictionary of `instance`, which another module defines. `None`
    /// when a name it needs was never interned.
    fn of_instance(
        instance: &InstanceDef,
        class_env: &ClassEnv,
        interner: &Interner,
    ) -> Option<Self> {
        let class_def = class_env.lookup_class_by_id(instance.class_id)?;
        let context_arity = instance.context.len();
        let types = InstanceTypes::of(instance, class_env, interner);
        let superclasses = superclass_dictionaries(instance, &types, class_env, interner)?;
        let superclasses = superclasses
            .iter()
            .map(|arg| Some(DictionarySlot::Value(DictionaryValue::of_arg(arg, interner)?)));
        let methods = class_def.methods.iter().map(|method| {
            let mangled = interner.lookup(&crate::types::class_env::mangled_method_name(
                instance.class_id,
                &instance.type_key,
                interner.resolve(method.name),
                interner,
            ))?;
            Some(match context_arity {
                0 => DictionarySlot::Value(DictionaryValue::Global(mangled)),
                _ => DictionarySlot::Method { mangled, arity: method.arity },
            })
        });
        let slots = superclasses.chain(methods).collect::<Option<_>>()?;
        Some(Self { context_arity, slots })
    }

    /// The dictionary a Core definition builds, or `None` when its body has
    /// neither shape: a tuple, or a function that returns one.
    fn of_core(expr: &CoreExpr) -> Option<Self> {
        let (context, body): (Vec<_>, _) = match expr {
            CoreExpr::Lam { params, body, .. } => {
                (params.iter().map(|param| param.id).collect(), body.as_ref())
            }
            body => (Vec::new(), body),
        };
        // Core names each part of the tuple in a `let`.
        let mut bound = HashMap::new();
        let CoreExpr::PrimOp { op: CorePrimOp::MakeTuple, args, .. } = under_lets(body, &mut bound)
        else {
            return None;
        };
        let slots: Vec<_> = args
            .iter()
            .map(|slot| DictionarySlot::of_core(slot, &mut bound, &context))
            .collect::<Option<_>>()?;
        (!slots.is_empty()).then_some(Self { context_arity: context.len(), slots })
    }

    /// The globals that must hold their values before it is built.
    fn globals(&self) -> Vec<Identifier> {
        let mut globals = Vec::new();
        for slot in &self.slots {
            if let DictionarySlot::Value(value) = slot {
                value.collect_globals(&mut globals);
            }
        }
        globals
    }
}

impl DictionarySlot {
    fn of_core<'a>(
        slot: &'a CoreExpr,
        bound: &mut HashMap<CoreBinderId, &'a CoreExpr>,
        context: &[CoreBinderId],
    ) -> Option<Self> {
        let slot = match slot {
            CoreExpr::Var { var, .. } => {
                var.binder.and_then(|binder| bound.get(&binder).copied()).unwrap_or(slot)
            }
            other => other,
        };
        let CoreExpr::Lam { params, body, .. } = slot else {
            return Some(Self::Value(DictionaryValue::of_core(slot, bound, context)?));
        };
        // A method slot is a lambda forwarding to a mangled method.
        let CoreExpr::App { func, .. } = body.as_ref() else {
            return None;
        };
        let CoreExpr::Var { var, .. } = func.as_ref() else {
            return None;
        };
        Some(Self::Method { mangled: var.name, arity: params.len() })
    }
}

impl DictionaryValue {
    fn of_arg(arg: &DictArg, interner: &Interner) -> Option<Self> {
        Some(match arg {
            DictArg::Global { instance } => Self::Global(instance.dict_name(interner)?),
            DictArg::Applied { instance, context } => {
                let args = context.iter().map(|arg| Self::of_arg(arg, interner));
                Self::Applied(instance.dict_name(interner)?, args.collect::<Option<_>>()?)
            }
            DictArg::Param { index, path, .. } => path
                .iter()
                .fold(Self::Context(*index), |object, &slot| Self::Field(Box::new(object), slot)),
            DictArg::None => return None,
        })
    }

    fn of_core<'a>(
        value: &'a CoreExpr,
        bound: &mut HashMap<CoreBinderId, &'a CoreExpr>,
        context: &[CoreBinderId],
    ) -> Option<Self> {
        match under_lets(value, bound) {
            CoreExpr::Var { var, .. } => {
                let Some(binder) = var.binder else {
                    return Some(Self::Global(var.name));
                };
                if let Some(index) = context.iter().position(|param| *param == binder) {
                    return Some(Self::Context(index));
                }
                match bound.get(&binder).copied() {
                    Some(value) => Self::of_core(value, bound, context),
                    None => Some(Self::Global(var.name)),
                }
            }
            CoreExpr::TupleField { object, index, .. } => {
                Some(Self::Field(Box::new(Self::of_core(object, bound, context)?), *index))
            }
            CoreExpr::App { func, args, .. } => {
                let CoreExpr::Var { var, .. } = func.as_ref() else {
                    return None;
                };
                let args = args.iter().map(|arg| Self::of_core(arg, bound, context));
                Some(Self::Applied(var.name, args.collect::<Option<_>>()?))
            }
            _ => None,
        }
    }

    fn collect_globals(&self, out: &mut Vec<Identifier>) {
        match self {
            Self::Global(name) => out.push(*name),
            Self::Context(_) => {}
            Self::Field(object, _) => object.collect_globals(out),
            Self::Applied(function, args) => {
                out.push(*function);
                args.iter().for_each(|arg| arg.collect_globals(out));
            }
        }
    }
}

/// The body of `expr`'s leading `let`s, with what each binds in `bound`.
fn under_lets<'a>(
    mut expr: &'a CoreExpr,
    bound: &mut HashMap<CoreBinderId, &'a CoreExpr>,
) -> &'a CoreExpr {
    while let CoreExpr::Let { var, rhs, body, .. } = expr {
        bound.insert(var.id, rhs);
        expr = body;
    }
    expr
}

/// `plans` with each dictionary after the ones it is built from, which may
/// run code: a contextual superclass instance's function.
fn in_dependency_order(
    mut plans: Vec<(Identifier, usize, DictionaryPlan)>,
) -> Vec<(Identifier, usize, DictionaryPlan)> {
    let mut ordered = Vec::with_capacity(plans.len());
    while !plans.is_empty() {
        let waiting: Vec<_> = plans.iter().map(|(name, ..)| *name).collect();
        let (ready, rest): (Vec<_>, Vec<_>) = plans.into_iter().partition(|(name, _, plan)| {
            plan.globals().iter().all(|global| global == name || !waiting.contains(global))
        });
        if ready.is_empty() {
            // A cycle: keep the order for the rest.
            ordered.extend(rest);
            break;
        }
        ordered.extend(ready);
        plans = rest;
    }
    ordered
}

/// Append `op` with a single two-byte operand.
fn push_operand(code: &mut Vec<u8>, op: OpCode, operand: usize) {
    code.push(op as u8);
    match op {
        OpCode::OpGetLocal | OpCode::OpGetFree => code.push(operand as u8),
        _ => code.extend_from_slice(&(operand as u16).to_be_bytes()),
    }
}
