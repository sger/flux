use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use crate::cfg::{IrFunction, IrProgram};
use crate::{
    ast::type_infer::display_infer_type,
    bytecode::{
        debug_info::{CostCentreInfo, FunctionDebugInfo},
        op_code::{Instructions, OpCode, make},
    },
    compiler::{
        Compiler,
        binding::Binding,
        compilation_scope::CompilationScope,
        contracts::{FnContract, convert_type_expr_checked},
        module_constants::compile_module_constants,
        suggestions::suggest_effect_name,
        symbol_scope::SymbolScope,
        symbol_table::SymbolTable,
    },
    core::CoreType,
    diagnostics::{
        DUPLICATE_PARAMETER, Diagnostic, DiagnosticBuilder, DiagnosticPhase, ICE_SYMBOL_SCOPE_LET,
        IMPORT_SCOPE, INVALID_MODULE_CONTENT, INVALID_MODULE_NAME, MODULE_NAME_CLASH, MODULE_SCOPE,
        compiler_errors::{fun_return_annotation_mismatch, let_annotation_type_mismatch},
        position::{Position, Span},
        types::ErrorType,
    },
    runtime::{
        compiled_function::CompiledFunction,
        function_contract::FunctionContract,
        runtime_type::{AdtConstructorContract, RuntimeType},
        value::Value,
    },
    syntax::{
        block::Block,
        data_variant::DataVariant,
        effect_expr::EffectExpr,
        expression::{Expression, Pattern, StringPart},
        module_graph::{import_binding_name, is_valid_module_name, module_binding_name},
        statement::Statement,
        symbol::Symbol,
        type_expr::TypeExpr,
    },
    types::{infer_type::InferType, type_env::TypeEnv, unify::unify},
};

use super::{
    builder::widened,
    closure_op,
    hm_expr_typer::HmExprTypeResult,
    own_code::{any_block, any_expr, any_pattern, uses_unknown_name},
};

type CompileResult<T> = Result<T, Box<Diagnostic>>;

/// One function's code while it is being compiled, with what it added to the
/// tables all functions share.
struct FunctionCode {
    scope: CompilationScope,
    locals: SymbolTable,
    constants_start: usize,
    constants: Vec<Value>,
    cost_centres_start: usize,
    cost_centres: Vec<CostCentreInfo>,
}

/// A compiled function of a group of nested functions that call each other.
struct GroupMember {
    name: Symbol,
    num_parameters: usize,
    num_locals: usize,
    /// What it captures, in order, as the enclosing scope sees it.
    captures: Vec<Binding>,
    /// Each sibling's place in the group, and the local that holds its closure.
    siblings: Vec<(usize, usize)>,
    /// The jump to the code that builds the siblings' closures.
    build_siblings: usize,
    body_start: usize,
    instructions: Instructions,
    debug_info: FunctionDebugInfo,
}

impl GroupMember {
    /// Adds the code that builds the siblings' closures, after the body, and
    /// points the jump at the start of the function at it. `captures` holds what
    /// each function of the group captures, in the order its body reads them.
    fn append_sibling_closures(&mut self, captures: &[Vec<Symbol>], const_slots: &[usize]) {
        let start = self.instructions.len();
        let jump = make(OpCode::OpJump, &[start]);
        self.instructions[self.build_siblings..self.build_siblings + jump.len()]
            .copy_from_slice(&jump);

        for (sibling, local) in std::mem::take(&mut self.siblings) {
            for name in &captures[sibling] {
                let own = self
                    .captures
                    .iter()
                    .position(|free| free.name == *name)
                    .expect("a group's functions capture the same variables");
                self.append(OpCode::OpGetFree, &[own]);
            }
            let num_captures = captures[sibling].len();
            self.append(
                closure_op(const_slots[sibling], num_captures),
                &[const_slots[sibling], num_captures],
            );
            self.append(OpCode::OpSetLocal, &[local]);
        }
        self.append(OpCode::OpJump, &[self.body_start]);
    }

    fn append(&mut self, op_code: OpCode, operands: &[usize]) {
        self.instructions.extend(make(widened(op_code, operands), operands));
    }
}

/// Makes each function of a group capture what any of them captures. What a
/// function gains goes after its own captures, whose places its code uses.
fn share_group_captures(members: &mut [GroupMember]) {
    let all: Vec<Binding> =
        members.iter().flat_map(|member| member.captures.iter().cloned()).collect();
    for member in members {
        for free in &all {
            if member.captures.iter().all(|own| own.name != free.name) {
                member.captures.push(free.clone());
            }
        }
    }
}

impl Compiler {
    pub(super) fn find_ir_function_by_symbol<'a>(
        &self,
        ir_program: &'a IrProgram,
        symbol: Symbol,
    ) -> Option<&'a IrFunction> {
        ir_program.functions().iter().find(|function| {
            self.ir_function_symbols.get(&function.id).is_some_and(|mapped| *mapped == symbol)
        })
    }

    /// The IR function a top-level `name` compiles from.
    // @KI-250: a module's instance method and its top-level alias share a name.
    // The alias must not compile from the method, whose names are the module's.
    pub(super) fn find_ir_top_level_function<'a>(
        &self,
        ir_program: &'a IrProgram,
        name: Symbol,
    ) -> Option<&'a IrFunction> {
        ir_program
            .top_level_items()
            .iter()
            .find_map(|item| match item {
                crate::cfg::IrTopLevelItem::Function { name: item, function_id, .. }
                    if *item == name =>
                {
                    ir_program.function((*function_id)?)
                }
                _ => None,
            })
            .or_else(|| self.find_ir_function_by_symbol(ir_program, name))
    }

    /// The IR function a member of `module` compiles from.
    ///
    /// Core and IR name a module's functions bare, inside the module's item,
    /// while the VM binds them qualified (`SoleInstance.measure`), so
    /// [`find_ir_function_by_symbol`](Self::find_ir_function_by_symbol)
    /// never matches one. LLVM resolves them the same way
    /// (`cfg::metadata::collect_module_functions`).
    pub(super) fn find_ir_module_function(
        ir_program: &IrProgram,
        module: Symbol,
        member: Symbol,
    ) -> Option<&IrFunction> {
        fn find(
            items: &[crate::cfg::IrTopLevelItem],
            module: Symbol,
            member: Symbol,
            inside: bool,
        ) -> Option<crate::cfg::FunctionId> {
            items.iter().find_map(|item| match item {
                crate::cfg::IrTopLevelItem::Module { name, body, .. } => {
                    find(body, module, member, *name == module)
                }
                crate::cfg::IrTopLevelItem::Function { name, function_id, .. }
                    if inside && *name == member =>
                {
                    *function_id
                }
                _ => None,
            })
        }
        let id = find(ir_program.top_level_items(), module, member, false)?;
        ir_program.function(id)
    }

    /// Quick pre-codegen validation to detect semantic errors that the CFG
    /// path can't catch. Returns `true` if errors are present — caller should
    /// skip CFG and fall through to the AST path for proper error reporting.
    ///
    /// Checks: E001 duplicate let, E002/E003 assignment,
    /// E400/E419-E422 effect row violations.
    fn quick_validate_function_body(
        &mut self,
        body: &Block,
        parameters: &[crate::syntax::symbol::Symbol],
        declared_effects: &[EffectExpr],
        param_effect_rows: &HashMap<Symbol, super::effect_rows::EffectRow>,
    ) -> bool {
        // A class method's declared effect row is not on any contract, so
        // neither the CFG path (primops only) nor `check_static_contract_call`
        // holds a call to it to that row. Check it here, where both routes
        // still pass, with the enclosing function's effects in scope so
        // availability is answered the same way it is for an ordinary call.
        let class_method_effect_errors = self.with_function_context_with_param_effect_rows(
            parameters.len(),
            declared_effects,
            param_effect_rows.clone(),
            |compiler| compiler.check_class_method_effect_calls(body),
        );
        let had_class_method_effect_error = !class_method_effect_errors.is_empty();
        self.errors.extend(class_method_effect_errors);

        let has_operand_type_error = self.with_function_context_with_param_effect_rows(
            parameters.len(),
            declared_effects,
            param_effect_rows.clone(),
            |compiler| compiler.block_has_operand_type_error(body),
        );

        had_class_method_effect_error
            || has_operand_type_error
            || self.block_has_semantic_errors(body, parameters)
            || self.block_has_effect_row_error(body, declared_effects, param_effect_rows)
            || self.block_has_typed_let_error(body)
            || self.block_has_prefix_type_error(body)
            || self.block_has_effectful_base_ref(body, declared_effects)
            || self.block_has_index_type_error(body)
            || self.block_has_undefined_identifier(body, parameters)
            || self.block_has_constructor_pattern_error(body)
    }

    /// The errors the AST compiler finds in `body`, compiled and then thrown
    /// away, of the kinds [`Self::quick_validate_function_body`] looks for.
    /// Its others are left out: it can't pass a dictionary the function takes
    /// from evidence, so it reports some that aren't there.
    fn errors_from_ast_compiler(
        &mut self,
        body: &Block,
        runtime_param_count: usize,
        effects: &[EffectExpr],
        param_effect_rows: &HashMap<Symbol, super::effect_rows::EffectRow>,
    ) -> Vec<Diagnostic> {
        let scope = self.scopes[self.scope_index].clone();
        let symbol_table = self.symbol_table.clone();
        let constants = self.constants.len();
        let warnings = self.warnings.len();
        let errors = self.errors.len();

        let body_errors = self.with_function_context_with_param_effect_rows(
            runtime_param_count,
            effects,
            param_effect_rows.clone(),
            |compiler| {
                compiler.with_last_uses(body, |compiler| {
                    compiler.compile_block_with_tail_mode_collect_errors(body, true, false)
                })
            },
        );

        self.scopes[self.scope_index] = scope;
        self.symbol_table = symbol_table;
        self.constants.truncate(constants);
        self.warnings.truncate(warnings);
        // A nested function's errors go straight to `self.errors`.
        let mut found = self.errors.split_off(errors);
        found.extend(body_errors.into_iter().map(|error| *error));
        found.retain(|error| {
            error.phase() == Some(DiagnosticPhase::Effect)
                || matches!(error.code(), Some("E001" | "E002" | "E003" | "E300"))
        });
        found
    }

    fn runtime_contract_from_ir_function(
        &self,
        ir_function: Option<&IrFunction>,
    ) -> Option<FunctionContract> {
        let ir_function = ir_function?;
        let explicit_start = match ir_function.origin {
            crate::cfg::IrFunctionOrigin::FunctionLiteral => ir_function.captures.len(),
            _ => 0,
        };
        let params = ir_function
            .inferred_param_types
            .iter()
            .skip(explicit_start)
            .map(|ty| {
                ty.as_ref().and_then(|ty| self.core_type_to_runtime_type(ty, &HashMap::new()))
            })
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .map(Some)
            .collect();
        let ret = ir_function
            .inferred_return_type
            .as_ref()
            .and_then(|ty| self.core_type_to_runtime_type(ty, &HashMap::new()))?;
        let effects =
            ir_function.effects.iter().flat_map(EffectExpr::normalized_names).collect::<Vec<_>>();
        Some(FunctionContract { params, ret: Some(ret), effects })
    }

    fn runtime_contract_from_source_annotations(
        &self,
        contract: &FnContract,
    ) -> Option<FunctionContract> {
        if let Some(contract) = self.to_runtime_contract(contract) {
            return Some(contract);
        }
        if !contract.type_params.is_empty() {
            return None;
        }

        let params = contract
            .params
            .iter()
            .map(|ty| {
                ty.as_ref().and_then(|ty| {
                    convert_type_expr_checked(
                        ty,
                        &self.interner,
                        &contract.type_params,
                        &self.adt_contract_specs,
                    )
                    .ok()
                })
            })
            .collect::<Vec<_>>();
        let ret = contract.ret.as_ref().and_then(|ty| {
            convert_type_expr_checked(
                ty,
                &self.interner,
                &contract.type_params,
                &self.adt_contract_specs,
            )
            .ok()
        });
        let effects =
            contract.effects.iter().flat_map(EffectExpr::normalized_names).collect::<Vec<_>>();

        if params.iter().all(Option::is_none) && ret.is_none() && effects.is_empty() {
            None
        } else {
            Some(FunctionContract { params, ret, effects })
        }
    }

    fn core_type_to_runtime_type(
        &self,
        ty: &CoreType,
        bindings: &HashMap<Symbol, RuntimeType>,
    ) -> Option<RuntimeType> {
        match ty {
            CoreType::Int => Some(RuntimeType::Int),
            CoreType::Float => Some(RuntimeType::Float),
            CoreType::Bool => Some(RuntimeType::Bool),
            CoreType::String => Some(RuntimeType::String),
            CoreType::Unit | CoreType::Never => Some(RuntimeType::Unit),
            CoreType::List(inner) => {
                Some(RuntimeType::List(Box::new(self.core_type_to_runtime_type(inner, bindings)?)))
            }
            CoreType::Array(inner) => {
                Some(RuntimeType::Array(Box::new(self.core_type_to_runtime_type(inner, bindings)?)))
            }
            CoreType::Option(inner) => Some(RuntimeType::Option(Box::new(
                self.core_type_to_runtime_type(inner, bindings)?,
            ))),
            CoreType::Either(left, right) => Some(RuntimeType::Either(
                Box::new(self.core_type_to_runtime_type(left, bindings)?),
                Box::new(self.core_type_to_runtime_type(right, bindings)?),
            )),
            CoreType::Map(key, value) => Some(RuntimeType::Map(
                Box::new(self.core_type_to_runtime_type(key, bindings)?),
                Box::new(self.core_type_to_runtime_type(value, bindings)?),
            )),
            CoreType::Tuple(elements) => Some(RuntimeType::Tuple(
                elements
                    .iter()
                    .map(|element| self.core_type_to_runtime_type(element, bindings))
                    .collect::<Option<Vec<_>>>()?,
            )),
            CoreType::Function(params, _, ret) => Some(RuntimeType::Function {
                params: params
                    .iter()
                    .map(|param| self.core_type_to_runtime_type(param, bindings))
                    .collect::<Option<Vec<_>>>()?,
                ret: Box::new(self.core_type_to_runtime_type(ret, bindings)?),
                effects: vec![],
            }),
            CoreType::Adt(name, args) => {
                self.core_adt_type_to_runtime_type(*name, args, bindings, &mut HashSet::new())
            }
            CoreType::Forall(_, body) => self.core_type_to_runtime_type(body, bindings),
            CoreType::Var(_)
            | CoreType::Con(_)
            | CoreType::App(..)
            | CoreType::Dict(..)
            | CoreType::Assoc(..)
            | CoreType::Row(_) => None,
        }
    }

    fn core_adt_type_to_runtime_type(
        &self,
        name: Symbol,
        args: &[CoreType],
        bindings: &HashMap<Symbol, RuntimeType>,
        active_adts: &mut HashSet<Symbol>,
    ) -> Option<RuntimeType> {
        let spec = self.adt_contract_specs.get(&name)?;
        if spec.type_params.len() != args.len() || active_adts.contains(&name) {
            return None;
        }

        let used_type_params = Self::adt_contract_used_type_params(spec);
        let type_args = spec
            .type_params
            .iter()
            .zip(args.iter())
            .map(|(type_param, arg)| {
                if used_type_params.contains(type_param) {
                    self.core_type_to_runtime_type(arg, bindings)
                } else {
                    Some(RuntimeType::Unit)
                }
            })
            .collect::<Option<Vec<_>>>()?;

        let mut child_bindings = bindings.clone();
        for (type_param, arg) in spec.type_params.iter().zip(args.iter()) {
            child_bindings.insert(*type_param, self.core_type_to_runtime_type(arg, bindings)?);
        }

        active_adts.insert(name);
        let constructors = spec
            .constructors
            .iter()
            .map(|ctor| {
                let fields = ctor
                    .fields
                    .iter()
                    .map(|field| {
                        self.type_expr_to_runtime_type_with_bindings(
                            field,
                            &child_bindings,
                            active_adts,
                        )
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(AdtConstructorContract {
                    name: ctor.name,
                    display_name: self.interner.resolve(ctor.name).to_string(),
                    fields,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        active_adts.remove(&name);

        Some(RuntimeType::Adt {
            module_name: spec.module_name,
            module_name_text: spec
                .module_name
                .map(|module_name| self.interner.resolve(module_name).to_string()),
            name: spec.type_name,
            display_name: self.interner.resolve(spec.type_name).to_string(),
            type_args,
            constructors,
        })
    }

    fn type_expr_to_runtime_type_with_bindings(
        &self,
        ty: &TypeExpr,
        bindings: &HashMap<Symbol, RuntimeType>,
        active_adts: &mut HashSet<Symbol>,
    ) -> Option<RuntimeType> {
        match ty {
            TypeExpr::Named { name, args, .. } => {
                if args.is_empty()
                    && let Some(bound) = bindings.get(name)
                {
                    return Some(bound.clone());
                }
                let name_text = self.interner.resolve(*name);
                match (name_text, args.len()) {
                    ("Int", 0) => Some(RuntimeType::Int),
                    ("Float", 0) => Some(RuntimeType::Float),
                    ("Bool", 0) => Some(RuntimeType::Bool),
                    ("String", 0) => Some(RuntimeType::String),
                    ("None" | "Unit", 0) => Some(RuntimeType::Unit),
                    ("Option", 1) => Some(RuntimeType::Option(Box::new(
                        self.type_expr_to_runtime_type_with_bindings(
                            &args[0],
                            bindings,
                            active_adts,
                        )?,
                    ))),
                    ("List", 1) => Some(RuntimeType::List(Box::new(
                        self.type_expr_to_runtime_type_with_bindings(
                            &args[0],
                            bindings,
                            active_adts,
                        )?,
                    ))),
                    ("Array", 1) => Some(RuntimeType::Array(Box::new(
                        self.type_expr_to_runtime_type_with_bindings(
                            &args[0],
                            bindings,
                            active_adts,
                        )?,
                    ))),
                    ("Either", 2) => Some(RuntimeType::Either(
                        Box::new(self.type_expr_to_runtime_type_with_bindings(
                            &args[0],
                            bindings,
                            active_adts,
                        )?),
                        Box::new(self.type_expr_to_runtime_type_with_bindings(
                            &args[1],
                            bindings,
                            active_adts,
                        )?),
                    )),
                    ("Map", 2) => Some(RuntimeType::Map(
                        Box::new(self.type_expr_to_runtime_type_with_bindings(
                            &args[0],
                            bindings,
                            active_adts,
                        )?),
                        Box::new(self.type_expr_to_runtime_type_with_bindings(
                            &args[1],
                            bindings,
                            active_adts,
                        )?),
                    )),
                    _ => {
                        let core_args = args
                            .iter()
                            .map(|arg| self.type_expr_to_core_type_with_bindings(arg, bindings))
                            .collect::<Option<Vec<_>>>()?;
                        self.core_adt_type_to_runtime_type(*name, &core_args, bindings, active_adts)
                    }
                }
            }
            TypeExpr::Tuple { elements, .. } if elements.is_empty() => Some(RuntimeType::Unit),
            TypeExpr::Tuple { elements, .. } => Some(RuntimeType::Tuple(
                elements
                    .iter()
                    .map(|element| {
                        self.type_expr_to_runtime_type_with_bindings(element, bindings, active_adts)
                    })
                    .collect::<Option<Vec<_>>>()?,
            )),
            TypeExpr::Function { params, ret, effects, .. } => {
                if effects.iter().any(|effect| effect.row_var().is_some()) {
                    return None;
                }
                let mut effect_set =
                    effects.iter().flat_map(EffectExpr::normalized_names).collect::<Vec<_>>();
                effect_set.sort_by_key(|sym| sym.as_u32());
                effect_set.dedup();
                Some(RuntimeType::Function {
                    params: params
                        .iter()
                        .map(|param| {
                            self.type_expr_to_runtime_type_with_bindings(
                                param,
                                bindings,
                                active_adts,
                            )
                        })
                        .collect::<Option<Vec<_>>>()?,
                    ret: Box::new(self.type_expr_to_runtime_type_with_bindings(
                        ret,
                        bindings,
                        active_adts,
                    )?),
                    effects: effect_set,
                })
            }
        }
    }

    fn type_expr_to_core_type_with_bindings(
        &self,
        ty: &TypeExpr,
        bindings: &HashMap<Symbol, RuntimeType>,
    ) -> Option<CoreType> {
        self.type_expr_to_runtime_type_with_bindings(ty, bindings, &mut HashSet::new())
            .and_then(|runtime| TypeEnv::try_infer_type_from_runtime(&runtime).ok())
            .map(|infer| CoreType::from_infer(&infer))
    }

    fn adt_contract_used_type_params(
        spec: &crate::compiler::contracts::AdtContractSpec,
    ) -> HashSet<Symbol> {
        let declared: HashSet<_> = spec.type_params.iter().copied().collect();
        let mut used = HashSet::new();
        for ctor in &spec.constructors {
            for field in &ctor.fields {
                Self::collect_used_type_params(field, &declared, &mut used);
            }
        }
        used
    }

    fn collect_used_type_params(
        ty: &TypeExpr,
        declared: &HashSet<Symbol>,
        used: &mut HashSet<Symbol>,
    ) {
        match ty {
            TypeExpr::Named { name, args, .. } => {
                if args.is_empty() && declared.contains(name) {
                    used.insert(*name);
                }
                for arg in args {
                    Self::collect_used_type_params(arg, declared, used);
                }
            }
            TypeExpr::Tuple { elements, .. } => {
                for element in elements {
                    Self::collect_used_type_params(element, declared, used);
                }
            }
            TypeExpr::Function { params, ret, .. } => {
                for param in params {
                    Self::collect_used_type_params(param, declared, used);
                }
                Self::collect_used_type_params(ret, declared, used);
            }
        }
    }

    /// Check if any index expression uses a non-Int index (E300).
    fn block_has_index_type_error(&self, body: &Block) -> bool {
        use crate::types::type_constructor::TypeConstructor;
        any_expr(body, |expr| {
            let Expression::Index { left, index, .. } = expr else {
                return false;
            };
            // Check index type is Int
            if let HmExprTypeResult::Known(idx_ty) = self.hm_expr_type_strict_path(index)
                && !matches!(idx_ty, InferType::Con(TypeConstructor::Int))
            {
                return true;
            }
            // Check left type is indexable
            matches!(
                self.hm_expr_type_strict_path(left),
                HmExprTypeResult::Known(left_ty) if !matches!(
                    left_ty,
                    InferType::App(
                        TypeConstructor::Array | TypeConstructor::List | TypeConstructor::Map,
                        _,
                    ) | InferType::Tuple(_)
                        | InferType::Con(TypeConstructor::String)
                )
            )
        })
    }

    /// Check if any identifier in the body references a base function with
    /// effects not declared by this function. Catches aliased effectful calls
    /// like `let p = print; p("hi")` in a pure function.
    fn block_has_effectful_base_ref(
        &mut self,
        body: &Block,
        declared_effects: &[EffectExpr],
    ) -> bool {
        any_expr(body, |expr| {
            let Expression::Identifier { name, .. } = expr else {
                return false;
            };
            let Some(required_effect) = self.required_effect_for_base_name(self.sym(*name)) else {
                return false;
            };
            let required_sym = self.interner.intern(required_effect);
            !self.is_effect_in_declared(required_sym, declared_effects)
        })
    }

    /// Check if any prefix `-` expression has a non-numeric operand (E300).
    fn block_has_prefix_type_error(&self, body: &Block) -> bool {
        use crate::types::type_constructor::TypeConstructor;
        any_expr(body, |expr| {
            let Expression::Prefix { operator, right, .. } = expr else {
                return false;
            };
            operator == "-"
                && matches!(
                    self.hm_expr_type_strict_path(right),
                    HmExprTypeResult::Known(ty) if !matches!(
                        ty,
                        InferType::Con(TypeConstructor::Int | TypeConstructor::Float)
                    )
                )
        })
    }

    /// Check if any typed let binding carries an unsound annotation-vs-initializer
    /// relationship that the CFG path cannot diagnose:
    ///
    /// 1. **E300 type mismatch** — annotation resolves to a concrete type, the
    ///    initializer's HM type is known and concrete, and they fail to unify.
    /// 2. **E425 unresolved boundary** — strict mode is on and either the
    ///    annotation itself cannot be resolved to a concrete type (unknown
    ///    type constructor), or the initializer's HM type is still unresolved.
    ///
    /// Returns `true` when the function body should fall back to the AST path
    /// so the specialized diagnostic can be rendered. Well-typed annotated
    /// lets return `false` and proceed through CFG (Proposal 0167 Part 4).
    fn block_has_typed_let_error(&self, body: &Block) -> bool {
        any_block(body, &[], |block, _| {
            block.statements.iter().any(|statement| self.typed_let_has_error(statement))
        })
    }

    fn typed_let_has_error(&self, statement: &Statement) -> bool {
        let Statement::Let { type_annotation: Some(annotation), value, .. } = statement else {
            return false;
        };
        let Some(expected) =
            TypeEnv::infer_type_from_type_expr(annotation, &Default::default(), &self.interner)
        else {
            // Annotation could not be resolved (unknown type constructor).
            // In strict mode this is E425 on the AST path; let it fall back.
            return self.strict_mode;
        };
        self.known_concrete_expr_type_mismatch(&expected, value).is_some()
            || self.strict_mode
                && matches!(self.hm_expr_type_strict_path(value), HmExprTypeResult::Unresolved(_))
    }

    fn block_contains_constrained_calls(&self, body: &Block) -> bool {
        body.statements.iter().any(|statement| match statement {
            Statement::Expression { expression, .. } | Statement::Let { value: expression, .. } => {
                self.expr_contains_constrained_calls(expression)
            }
            _ => false,
        })
    }

    fn takes_dictionaries(&self, scheme: &crate::types::scheme::Scheme) -> bool {
        scheme
            .constraints
            .iter()
            .any(|constraint| self.class_env.constraint_needs_dictionary(constraint))
    }

    fn expr_contains_constrained_calls(&self, expr: &Expression) -> bool {
        match expr {
            Expression::Call { function, arguments, .. } => {
                let callee_is_constrained = match function.as_ref() {
                    Expression::Identifier { name, .. } => self
                        .type_env
                        .lookup(*name)
                        .is_some_and(|scheme| self.takes_dictionaries(scheme)),
                    Expression::MemberAccess { object, member, .. } => self
                        .resolve_module_name_from_expr(object)
                        .and_then(|module_name| {
                            self.cached_member_schemes.get(&(module_name, *member))
                        })
                        .is_some_and(|scheme| self.takes_dictionaries(scheme)),
                    _ => false,
                };
                callee_is_constrained
                    || self.expr_contains_constrained_calls(function)
                    || arguments
                        .iter()
                        .any(|argument| self.expr_contains_constrained_calls(argument))
            }
            Expression::If { condition, consequence, alternative, .. } => {
                self.expr_contains_constrained_calls(condition)
                    || self.block_contains_constrained_calls(consequence)
                    || alternative
                        .as_ref()
                        .is_some_and(|block| self.block_contains_constrained_calls(block))
            }
            Expression::DoBlock { block, .. } => self.block_contains_constrained_calls(block),
            Expression::Match { scrutinee, arms, .. } => {
                self.expr_contains_constrained_calls(scrutinee)
                    || arms.iter().any(|arm| self.expr_contains_constrained_calls(&arm.body))
            }
            Expression::Function { body, .. } => self.block_contains_constrained_calls(body),
            _ => false,
        }
    }

    /// Check if any statement in the block (recursively) contains errors
    /// that only the AST path catches: assignments (E002/E003) or duplicate
    /// let bindings in the same scope (E001).
    fn block_has_semantic_errors(&self, body: &Block, parameters: &[Symbol]) -> bool {
        any_block(body, parameters, |block, parameters| {
            // Flux is purely immutable, and a scope binds a name once,
            // parameters included, except `_`.
            let mut seen: HashSet<Symbol> = parameters.iter().copied().collect();
            block.statements.iter().any(|statement| match statement {
                Statement::Assign { .. } => true,
                Statement::Let { name, .. } => self.sym(*name) != "_" && !seen.insert(*name),
                _ => false,
            })
        })
    }

    /// Check if any call in the block would trigger effect row errors
    /// (E400, E419-E422). Uses explicit `declared_effects` and `param_effect_rows`
    /// instead of reading from the function context stack (which hasn't been pushed yet).
    ///
    /// An effect a `handle` provides counts as undeclared here. The CFG path
    /// can't compile a `handle`, so the AST compiler, which knows the
    /// handlers in scope, takes the function either way.
    fn block_has_effect_row_error(
        &mut self,
        body: &Block,
        declared_effects: &[EffectExpr],
        param_effect_rows: &HashMap<Symbol, super::effect_rows::EffectRow>,
    ) -> bool {
        any_expr(body, |expr| match expr {
            Expression::Call { function, arguments, .. } => self.call_has_effect_row_error(
                function,
                arguments,
                declared_effects,
                param_effect_rows,
            ),
            Expression::Sealing { expr, allowed, .. } => {
                self.sealing_has_effect_row_error(expr, allowed, declared_effects)
            }
            // Check perform for unknown effects/operations and missing ambient
            // effects. Routed 0165 primops reach this path as `perform`, so the
            // CFG pre-validator must preserve the same E400 boundary that direct
            // builtin calls had before routing.
            Expression::Perform { effect, operation, .. } => {
                let resolved_effect = self.lookup_effect_alias(*effect).unwrap_or(*effect);
                self.effect_op_signature(resolved_effect, *operation).is_none()
                    || !self.is_effect_in_declared(resolved_effect, declared_effects)
            }
            _ => false,
        })
    }

    /// Check a single call expression for effect row errors.
    /// Returns `true` if the call would trigger E400 or E419-E422.
    fn call_has_effect_row_error(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
        declared_effects: &[EffectExpr],
        param_effect_rows: &HashMap<Symbol, super::effect_rows::EffectRow>,
    ) -> bool {
        use super::effect_rows::{EffectRow, solve_row_constraints};

        // Check base function effect requirements (e.g., print requires IO)
        if let Expression::Identifier { name, .. } = function {
            let name_str = self.sym(*name);
            if let Some(required_effect) = self.required_effect_for_base_name(name_str) {
                let required_sym = self.interner.intern(required_effect);
                if !self.is_effect_in_declared(required_sym, declared_effects) {
                    return true;
                }
            }
        }

        let Some(contract) = self.resolve_call_contract(function, arguments.len()).cloned() else {
            return false;
        };

        if contract.effects.is_empty() {
            return false;
        }

        let required_row = EffectRow::from_effect_exprs(&contract.effects);
        let constraints =
            self.collect_effect_row_constraints_with_rows(&contract, arguments, param_effect_rows);
        let solution = solve_row_constraints(&constraints);

        // Check for constraint violations (E421, E422)
        if !solution.violations.is_empty() {
            return true;
        }

        // Check for unresolved effect variables (E419, E420)
        let unresolved: Vec<Symbol> = required_row
            .unresolved_vars(&solution)
            .into_iter()
            .filter(|effect_var| !self.is_effect_in_declared(*effect_var, declared_effects))
            .collect();
        if !unresolved.is_empty() {
            return true;
        }

        // Check for missing concrete effects (E400)
        let required_effects = required_row.concrete_effects(&solution);
        for required_name in required_effects {
            if !self.is_effect_in_declared(required_name, declared_effects) {
                return true;
            }
        }

        false
    }

    fn sealing_has_effect_row_error(
        &mut self,
        expr: &Expression,
        allowed: &[EffectExpr],
        declared_effects: &[EffectExpr],
    ) -> bool {
        let io_effect = crate::syntax::builtin_effects::io_effect_symbol(&mut self.interner);
        let time_effect = crate::syntax::builtin_effects::time_effect_symbol(&mut self.interner);
        let inferred = self.contract_effect_sets();
        let actual = self.infer_effects_from_expr(
            expr,
            self.current_module_prefix,
            &inferred,
            io_effect,
            time_effect,
        );
        let allowed = self.evaluate_sealing_allowed_effects_for_declared(allowed, declared_effects);
        !actual.is_subset(&allowed)
    }

    fn evaluate_sealing_allowed_effects_for_declared(
        &self,
        allowed: &[EffectExpr],
        declared_effects: &[EffectExpr],
    ) -> HashSet<Symbol> {
        let ambient: HashSet<Symbol> =
            declared_effects.iter().flat_map(EffectExpr::normalized_names).collect();
        let mut out = HashSet::new();
        for effect in allowed {
            out.extend(self.evaluate_sealing_effect_expr_for_declared(effect, &ambient));
        }
        out
    }

    fn evaluate_sealing_effect_expr_for_declared(
        &self,
        effect: &EffectExpr,
        ambient: &HashSet<Symbol>,
    ) -> HashSet<Symbol> {
        match effect {
            EffectExpr::Named { name, .. } => HashSet::from([*name]),
            EffectExpr::RowVar { name, .. } if self.sym(*name) == "ambient" => ambient.clone(),
            EffectExpr::RowVar { .. } => HashSet::new(),
            EffectExpr::Add { left, right, .. } => {
                let mut out = self.evaluate_sealing_effect_expr_for_declared(left, ambient);
                out.extend(self.evaluate_sealing_effect_expr_for_declared(right, ambient));
                out
            }
            EffectExpr::Subtract { left, right, .. } => {
                let mut out = self.evaluate_sealing_effect_expr_for_declared(left, ambient);
                for effect in self.evaluate_sealing_effect_expr_for_declared(right, ambient) {
                    out.remove(&effect);
                }
                out
            }
        }
    }

    /// Declared-only static effect-availability predicate, consulted by
    /// the CFG pre-validator before AST → CFG lowering.
    ///
    /// **Three-way invariant** (proposal 0171, Track 4). This is the
    /// pre-pass safety gate that runs *before* the lowering-time predicate
    /// [`super::Compiler::is_effect_available`]. It intentionally checks
    /// only the function's syntactic `with` clause and ignores any
    /// synthesized or user-installed handlers — those become visible
    /// later, in the lowering pass.
    ///
    /// Directional contract: if this predicate accepts an effect, the
    /// later lowering predicate must also accept it (or the function's
    /// declared effects shrunk between passes, which is a bug). The
    /// inverse does not hold — lowering may legitimately accept effects
    /// this predicate rejects, because handlers are not visible here.
    /// The 0165 bug where a routed `perform` slipped past this check and
    /// was then rejected at lowering was a violation of the *forward*
    /// direction; it was closed by routing `Expression::Perform` through
    /// `block_has_effect_row_error`, the same entry direct builtin calls
    /// use.
    ///
    /// When no effects are declared (empty slice), no effects are
    /// available — matching the AST path's behavior where
    /// `current_function_effects()` returns `Some(&[])` and
    /// `is_effect_available()` returns false.
    fn is_effect_in_declared(&self, effect: Symbol, declared_effects: &[EffectExpr]) -> bool {
        let required: Vec<String> = if let Some(expansion) = self.effect_row_aliases.get(&effect) {
            expansion
                .expand_aliases(&self.effect_row_aliases)
                .normalized_concrete_names()
                .into_iter()
                .map(|name| self.sym(name).to_owned())
                .collect()
        } else {
            vec![self.sym(effect).to_owned()]
        };
        let declared: HashSet<String> = declared_effects
            .iter()
            .flat_map(|effect_expr| {
                effect_expr.expand_aliases(&self.effect_row_aliases).normalized_names()
            })
            .map(|name| self.sym(name).to_owned())
            .collect();
        required.iter().all(|required_name| declared.contains(required_name))
    }

    fn block_contains_cfg_incompatible_statements_ast(body: &Block) -> bool {
        body.statements.iter().any(|statement| {
            matches!(statement, Statement::Module { .. } | Statement::Import { .. })
        })
    }

    /// Check if the function body references identifiers that can't be resolved
    /// against the symbol table, base functions, or local scope. These are truly
    /// undefined variables (e.g. `mystery_value`) whose Core IR degenerates to
    /// `()`, making the CFG path compile without error. The AST path must handle
    /// these for proper E004 reporting.
    fn block_has_undefined_identifier(&mut self, body: &Block, parameters: &[Symbol]) -> bool {
        uses_unknown_name(body, parameters, |name| {
            // `lookup`, not `resolve`: this only asks whether the name is
            // known. `resolve` would capture it into the current scope on the
            // way to answering, which is how a nested `fn` shadowing an
            // enclosing one stopped being predeclared and reported itself as a
            // duplicate. See `SymbolTable::lookup`.
            if self.exposed_bindings.contains_key(&name)
                || self.symbol_table.lookup(name).is_some()
                || self.lookup_constructor_resolved(name).is_some()
                || self.is_current_module_name(name)
            {
                return true;
            }
            // A primop's name, with any number of arguments.
            let name = self.sym(name);
            name == "list"
                || (0..=3).any(|arity| crate::core::CorePrimOp::from_name(name, arity).is_some())
        })
    }

    /// Whether a condition, a guard, an operator's operand or a call's argument
    /// has a type the AST compiler rejects (E300, E425).
    // @KI-250: inference doesn't report them all. A guard that isn't a Bool is
    // one it leaves to the AST compiler.
    fn block_has_operand_type_error(&mut self, body: &Block) -> bool {
        any_expr(body, |expr| match expr {
            Expression::If { condition, .. } => {
                self.validate_boolean_expression(condition, "if condition").is_err()
            }
            Expression::Match { arms, .. } => arms
                .iter()
                .filter_map(|arm| arm.guard.as_ref())
                .any(|guard| self.validate_boolean_expression(guard, "match guard").is_err()),
            Expression::Infix { left, operator, right, .. } => {
                self.validate_infix_operator_types(left, operator, right).is_err()
            }
            Expression::Call { function, arguments, .. } => {
                self.check_static_contract_call(function, arguments).is_err()
            }
            _ => false,
        })
    }

    /// Whether a pattern in `body` names an unknown constructor (E081) or gives
    /// one the wrong number of fields (E085).
    // @KI-250: the CFG path compiles either as a test that never matches.
    fn block_has_constructor_pattern_error(&self, body: &Block) -> bool {
        any_pattern(body, |pattern| match pattern {
            Pattern::Constructor { name, fields, .. } => self
                .lookup_constructor_resolved(*name)
                .is_none_or(|constructor| constructor.arity != fields.len()),
            _ => false,
        })
    }

    /// Whether the module being compiled has a member or a constant called
    /// `name`.
    fn is_current_module_name(&mut self, name: Symbol) -> bool {
        let Some(prefix) = self.current_module_prefix else { return false };
        let qualified = self.interner.intern_join(prefix, name);
        self.symbol_table.lookup(qualified).is_some()
            || self.module_constants.contains_key(&qualified)
    }

    fn destructure_pattern_expected_type(&mut self, pattern: &Pattern) -> Option<InferType> {
        match pattern {
            Pattern::Tuple { elements, .. } => Some(InferType::tuple(
                elements
                    .iter()
                    .map(|elem| {
                        self.destructure_pattern_expected_type(elem)
                            .unwrap_or_else(|| self.type_env.alloc_infer_type_var())
                    })
                    .collect(),
            )),
            Pattern::Some { pattern, .. } => Some(InferType::App(
                crate::types::type_constructor::TypeConstructor::Option,
                vec![
                    self.destructure_pattern_expected_type(pattern)
                        .unwrap_or_else(|| self.type_env.alloc_infer_type_var()),
                ],
            )),
            Pattern::None { .. } => Some(InferType::App(
                crate::types::type_constructor::TypeConstructor::Option,
                vec![self.type_env.alloc_infer_type_var()],
            )),
            Pattern::Left { pattern, .. } => Some(InferType::App(
                crate::types::type_constructor::TypeConstructor::Either,
                vec![
                    self.destructure_pattern_expected_type(pattern)
                        .unwrap_or_else(|| self.type_env.alloc_infer_type_var()),
                    self.type_env.alloc_infer_type_var(),
                ],
            )),
            Pattern::Right { pattern, .. } => Some(InferType::App(
                crate::types::type_constructor::TypeConstructor::Either,
                vec![
                    self.type_env.alloc_infer_type_var(),
                    self.destructure_pattern_expected_type(pattern)
                        .unwrap_or_else(|| self.type_env.alloc_infer_type_var()),
                ],
            )),
            Pattern::EmptyList { .. } => Some(InferType::App(
                crate::types::type_constructor::TypeConstructor::List,
                vec![self.type_env.alloc_infer_type_var()],
            )),
            Pattern::Cons { .. } => Some(InferType::App(
                crate::types::type_constructor::TypeConstructor::List,
                vec![self.type_env.alloc_infer_type_var()],
            )),
            Pattern::Identifier { .. } | Pattern::Wildcard { .. } => {
                Some(self.type_env.alloc_infer_type_var())
            }
            Pattern::Literal { .. }
            | Pattern::Constructor { .. }
            | Pattern::NamedConstructor { .. } => None,
        }
    }

    fn known_concrete_expr_type_mismatch(
        &self,
        expected: &InferType,
        expression: &crate::syntax::expression::Expression,
    ) -> Option<(String, String)> {
        let HmExprTypeResult::Known(actual) = self.hm_expr_type_strict_path(expression) else {
            return None;
        };
        if !expected.is_concrete() || !actual.is_concrete() {
            return None;
        }

        let compatible = if let Ok(subst) = unify(expected, &actual) {
            let resolved_expected = expected.apply_type_subst(&subst);
            let resolved_actual = actual.apply_type_subst(&subst);
            resolved_expected == resolved_actual
        } else {
            false
        };
        if compatible {
            return None;
        }

        Some((
            display_infer_type(expected, &self.interner),
            display_infer_type(&actual, &self.interner),
        ))
    }

    fn is_known_function_effect_annotation(&self, effect: Symbol) -> bool {
        if self.effect_declared_ops(effect).is_some() {
            return true;
        }
        // Proposal 0161 B3: `IO` and `Time` are coarse aliases that expand to
        // fine-grained rows; the decomposed labels themselves are also valid
        // annotations (`with Console`, `with FileSystem`, `with Clock`, …).
        let effect_name = self.sym(effect);
        effect_name == "State"
            || crate::syntax::builtin_effects::is_known_function_effect_annotation_name(effect_name)
    }

    fn effect_named_span(effect: &EffectExpr, target: Symbol) -> Option<Span> {
        match effect {
            EffectExpr::Named { name, span } => (*name == target).then_some(*span),
            EffectExpr::RowVar { name, span } => (*name == target).then_some(*span),
            EffectExpr::Add { left, right, .. } | EffectExpr::Subtract { left, right, .. } => {
                Self::effect_named_span(left, target)
                    .or_else(|| Self::effect_named_span(right, target))
            }
        }
    }

    fn unknown_function_effect_diagnostic(&self, effect: Symbol, span: Span) -> Diagnostic {
        let effect_name = self.sym(effect).to_string();
        let hint = suggest_effect_name(&effect_name).unwrap_or_else(|| {
            "Use a declared effect name in `with ...` or declare the effect first.".to_string()
        });
        Diagnostic::make_error_dynamic(
            "E407",
            "UNKNOWN FUNCTION EFFECT",
            ErrorType::Compiler,
            format!("Function effect annotation references unknown effect `{}`.", effect_name),
            Some(hint),
            self.file_path.clone(),
            span,
        )
        .with_display_title("Unknown Effect")
        .with_category(crate::diagnostics::DiagnosticCategory::Effects)
        .with_primary_label(span, "unknown effect in function annotation")
        .with_phase(DiagnosticPhase::Effect)
    }

    fn compile_statement_collect_error(
        &mut self,
        statement: &Statement,
    ) -> Option<Box<Diagnostic>> {
        self.compile_statement(statement).err()
    }

    /// Checks a `let`'s value against its annotation and compiles it.
    fn compile_let_value(
        &mut self,
        name: Symbol,
        type_annotation: Option<&TypeExpr>,
        value: &Expression,
    ) -> CompileResult<()> {
        if let Some(annotation) = type_annotation {
            if let Some(expected_infer) =
                TypeEnv::infer_type_from_type_expr(annotation, &Default::default(), &self.interner)
            {
                if let Some((expected_str, actual_str)) =
                    self.known_concrete_expr_type_mismatch(&expected_infer, value)
                {
                    let name_str = self.sym(name).to_string();
                    return Err(Self::boxed(let_annotation_type_mismatch(
                        self.file_path.clone(),
                        annotation.span(),
                        value.span(),
                        &name_str,
                        &expected_str,
                        &actual_str,
                    )));
                }
                self.validate_expr_expected_type_with_policy(
                    &expected_infer,
                    value,
                    "initializer type is known at compile time",
                    "binding initializer does not match type annotation".to_string(),
                    "typed let initializer",
                    true,
                )?;
            } else if self.strict_mode {
                return Err(Self::boxed(
                    self.unresolved_boundary_error(value, "typed let initializer"),
                ));
            }
        }
        self.compile_top_level_value(value)
    }

    pub(super) fn compile_statement(&mut self, statement: &Statement) -> CompileResult<()> {
        self.emit_statement_site(statement);
        let previous_span = self.current_span;
        self.current_span = Some(statement.span());
        let result = (|| {
            match statement {
                Statement::Expression { expression, has_semicolon, .. } => {
                    self.compile_top_level_value(expression)?;
                    if !self.in_tail_position || *has_semicolon {
                        self.emit(OpCode::OpPop, &[]);
                    }
                }
                Statement::Let { name, type_annotation, value, span, .. } => {
                    let name = *name;
                    // Check for duplicate in current scope FIRST (takes precedence).
                    //
                    // `exists_in_current_scope` is asked *before* `resolve`, and the
                    // order is the whole point (KI-088).
                    // `SymbolTable::resolve` takes `&mut self` and is not a query: on
                    // a miss it walks outward and, for any binding that is not
                    // `Global`, calls `define_free` — which inserts a `Free` entry for
                    // that name *into this scope*. Asking `resolve` first therefore
                    // creates exactly what `exists_in_current_scope` then finds, and
                    // every `let` shadowing a name from an enclosing function scope
                    // reported a duplicate of itself.
                    //
                    // A top-level `fn` escaped it only because `resolve` returns a
                    // `Global` binding before reaching the capture path, which is why
                    // the entry's table records this row for an enclosing
                    // *non-top-level* scope and not for the top-level one.
                    //
                    // When `exists_in_current_scope` is true the name is already in
                    // this scope's store, so the `resolve` that follows hits that
                    // entry and cannot capture anything.
                    //
                    // @KI-273: `let _` is for a value nobody reads, so a second
                    // one in a function is no duplicate.
                    if (self.scope_index == 0 || self.sym(name) != "_")
                        && self.symbol_table.exists_in_current_scope(name)
                        && let Some(existing) = self.symbol_table.resolve(name)
                    {
                        // A dispatch stub generated for a class method is not
                        // a user declaration, and a binding of that name takes
                        // precedence over it — the same rule `phase_predeclaration`
                        // applies to `fn`. Without this, `let add = fn(x, y) { x + y }`
                        // reads as a redeclaration of `Flow.Num`'s `add` stub.
                        if !self.generated_dispatch_stub_names.remove(&name) {
                            let name_str = self.sym(name);
                            return Err(Self::boxed(self.make_redeclaration_error(
                                name_str,
                                *span,
                                Some(existing.span),
                                None,
                            )));
                        }
                    }
                    // Then check for import collision (only if not a duplicate in same scope)
                    if self.scope_index == 0 && self.file_scope_symbols.contains(&name) {
                        let name_str = self.sym(name);
                        return Err(Self::boxed(self.make_import_collision_error(name_str, *span)));
                    }

                    // @KI-274: the value of a `let` in a function reads any name
                    // it shadows, so the name is bound after it. It is bound
                    // even when the value has an error, or each use of it is
                    // reported as undefined. At the top level a lambda may call
                    // the global it is bound to, so that one is bound first.
                    let global =
                        (self.scope_index == 0).then(|| self.symbol_table.define(name, *span));
                    let compiled = self.compile_let_value(name, type_annotation.as_ref(), value);
                    let symbol = global.unwrap_or_else(|| self.symbol_table.define(name, *span));
                    compiled?;
                    if let Some(annotation) = type_annotation
                        && let Ok(ty) = convert_type_expr_checked(
                            annotation,
                            &self.interner,
                            &[],
                            &self.adt_contract_specs,
                        )
                    {
                        self.bind_static_type(name, ty);
                    } else if let crate::compiler::hm_expr_typer::HmExprTypeResult::Known(inferred) =
                        self.hm_expr_type_strict_path(value)
                        && let Ok(runtime) = TypeEnv::try_to_runtime(&inferred, &Default::default())
                    {
                        self.bind_static_type(name, runtime);
                    }

                    // Track aliases of effectful base functions so indirect calls
                    // like `let p = print; p(...)` keep static effect checking.
                    self.track_effect_alias_for_binding(name, value);

                    match symbol.symbol_scope {
                        SymbolScope::Global => self.emit(OpCode::OpSetGlobal, &[symbol.index]),
                        SymbolScope::Local => self.emit(OpCode::OpSetLocal, &[symbol.index]),
                        _ => {
                            return Err(Self::boxed(Diagnostic::make_error(
                                &ICE_SYMBOL_SCOPE_LET,
                                &[],
                                self.file_path.clone(),
                                Span::new(Position::default(), Position::default()),
                            )));
                        }
                    };

                    self.symbol_table.mark_assigned(name).ok();
                    if self.scope_index == 0 {
                        self.file_scope_symbols.insert(name);
                    }
                }
                Statement::LetDestructure { pattern, value, .. } => {
                    if let Some(expected_infer) = self.destructure_pattern_expected_type(pattern) {
                        self.validate_expr_expected_type_with_policy(
                            &expected_infer,
                            value,
                            "destructure source type is known at compile time",
                            "destructure source does not match pattern shape".to_string(),
                            "tuple destructure source",
                            true,
                        )?;
                    }
                    // @KI-271: the names are bound even when the value has an
                    // error, as a plain `let` binds its own. Each use of one
                    // was reported as undefined otherwise, which hid the
                    // value's error.
                    let compiled = self.compile_top_level_value(value);
                    let temp_symbol = self.symbol_table.define_temp();
                    match temp_symbol.symbol_scope {
                        SymbolScope::Global => {
                            self.emit(OpCode::OpSetGlobal, &[temp_symbol.index]);
                        }
                        SymbolScope::Local => {
                            self.emit(OpCode::OpSetLocal, &[temp_symbol.index]);
                        }
                        _ => {
                            return Err(Self::boxed(Diagnostic::make_error(
                                &ICE_SYMBOL_SCOPE_LET,
                                &[],
                                self.file_path.clone(),
                                Span::new(Position::default(), Position::default()),
                            )));
                        }
                    }
                    self.compile_pattern_bind(&temp_symbol, pattern)?;
                    compiled?;
                }
                Statement::Assign { name, span, .. } => {
                    let name = *name;
                    // Check if variable exists
                    let name_str = self.sym(name).to_string();
                    let symbol = self.resolve_visible_symbol(name).ok_or_else(|| {
                        Self::boxed(self.make_undefined_variable_error(&name_str, *span))
                    })?;

                    if symbol.symbol_scope == SymbolScope::Free {
                        let name_str = self.sym(name);
                        return Err(Self::boxed(self.make_outer_assignment_error(name_str, *span)));
                    }

                    // Flux bindings are immutable today: assignment syntax is parsed so we can
                    // emit a targeted diagnostic, but reassignment is not allowed.
                    let name_str = self.sym(name);
                    return Err(Self::boxed(self.make_immutability_error(name_str, *span)));
                }
                Statement::Return { value, .. } => match value {
                    Some(expr) => {
                        self.compile_expression(expr)?;
                        // Don't emit OpReturnValue if we just emitted a tail call
                        // because the tail call will loop back instead of returning
                        let is_tail_call = [
                            OpCode::OpTailCall,
                            OpCode::OpTailCallLong,
                            OpCode::OpTailCallSelf,
                            OpCode::OpTailCallSelfLong,
                        ]
                        .into_iter()
                        .any(|op| self.is_last_instruction(op));
                        if !is_tail_call {
                            self.emit(OpCode::OpReturnCheck, &[]);
                            self.emit(OpCode::OpReturnValue, &[]);
                        }
                    }
                    None => {
                        self.emit(OpCode::OpReturnCheck, &[]);
                        self.emit(OpCode::OpReturn, &[]);
                    }
                },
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
                    let name = *name;
                    // For top-level functions, checks were already done in pass 1
                    // Only check for nested functions (scope_index > 0)
                    // `exists_in_current_scope` before `resolve`, for the reason
                    // spelled out on the `Let` arm above: `resolve` captures on a
                    // miss, so asking it first manufactures the duplicate it is
                    // then asked about.
                    if self.scope_index > 0
                        && self.symbol_table.exists_in_current_scope(name)
                        && let Some(existing) = self.symbol_table.resolve(name)
                        && existing.symbol_scope != SymbolScope::Function
                        // Skip if this binding was predeclared for forward references
                        && existing.span != *span
                    {
                        let name_str = self.sym(name);
                        return Err(Self::boxed(self.make_redeclaration_error(
                            name_str,
                            *span,
                            Some(existing.span),
                            Some("Use a different name or remove the previous definition"),
                        )));
                    }
                    let effective_effects: Vec<crate::syntax::effect_expr::EffectExpr> =
                        if effects.is_empty() {
                            self.lookup_unqualified_contract(name, parameters.len())
                                .map(|contract| contract.effects.clone())
                                .unwrap_or_default()
                        } else {
                            effects.clone()
                        };
                    self.compile_function_statement(
                        name,
                        parameters,
                        parameter_types,
                        return_type,
                        &effective_effects,
                        body,
                        *intrinsic,
                        None,
                        *span,
                        *id,
                    )?;
                    // For nested functions, add to file_scope_symbols
                    if self.scope_index == 0 {
                        // Already added in pass 1 for top-level functions
                        self.file_scope_symbols.insert(name);
                    }
                }
                Statement::Module { name, body, span } => {
                    let name = *name;
                    if self.scope_index > 0 {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &MODULE_SCOPE,
                            &[],
                            self.file_path.clone(),
                            *span,
                        )));
                    }
                    let name_str = self.sym(name).to_string();
                    let binding_name_str = module_binding_name(&name_str).to_string();
                    let binding_name = self.interner.intern(&binding_name_str);
                    if self.scope_index == 0 && self.file_scope_symbols.contains(&binding_name) {
                        let binding_name_str = self.sym(binding_name);
                        return Err(Self::boxed(
                            self.make_import_collision_error(binding_name_str, *span),
                        ));
                    }
                    let name_str = self.sym(name);
                    if !is_valid_module_name(name_str) {
                        let name_str = self.sym(name);
                        return Err(Self::boxed(Diagnostic::make_error(
                            &INVALID_MODULE_NAME,
                            &[name_str],
                            self.file_path.clone(),
                            *span,
                        )));
                    }
                    self.compile_module_statement(name, body, span.start, None)?;
                    if self.scope_index == 0 {
                        let name_str = self.sym(name).to_string();
                        let binding_name_str = module_binding_name(&name_str).to_string();
                        let binding_name = self.interner.intern(&binding_name_str);
                        self.file_scope_symbols.insert(binding_name);
                    }
                }
                Statement::Import { name, alias, except, exposing, span } => {
                    let name = *name;
                    if self.scope_index > 0 {
                        let name_str = self.sym(name);
                        return Err(Self::boxed(Diagnostic::make_error(
                            &IMPORT_SCOPE,
                            &[name_str],
                            self.file_path.clone(),
                            *span,
                        )));
                    }
                    if self.is_flow_module_symbol(name) {
                        self.compile_import_statement(name, *alias, except)?;
                        self.register_exposed_bindings(name, exposing, *span)?;
                        return Ok(());
                    }
                    let name_str = self.sym(name).to_string();
                    let alias_str = alias.map(|a| self.sym(a).to_string());
                    let binding_name_str =
                        import_binding_name(&name_str, alias_str.as_deref()).to_string();
                    let binding_name = self.interner.intern(&binding_name_str);

                    if self.file_scope_symbols.contains(&binding_name) {
                        let binding_name_str = self.sym(binding_name);
                        return Err(Self::boxed(
                            self.make_import_collision_error(binding_name_str, *span),
                        ));
                    }
                    // Reserve the name for this file so later declarations can't collide.
                    self.file_scope_symbols.insert(binding_name);
                    self.compile_import_statement(name, *alias, except)?;

                    // Register exposed bindings for unqualified access.
                    self.register_exposed_bindings(name, exposing, *span)?;
                }
                Statement::Data { name, variants, .. } => {
                    self.compile_data_statement(*name, variants)?;
                }
                // Effect declarations are syntax only for now no bytecode emitted.
                Statement::EffectDecl { .. } => {}
                // Effect aliases are compile-time only (Proposal 0161 B1); the
                // compiler's alias table is populated before codegen runs.
                Statement::EffectAlias { .. } => {}
                Statement::TypeAlias(_) => {}
                // Type class declarations are syntax only — no bytecode emitted.
                Statement::Class { .. } => {}
                Statement::Instance { .. } => {}
            }
            Ok(())
        })();
        self.current_span = previous_span;
        result
    }

    /// Report calls inside a constrained function that cannot say which of its
    /// dictionaries they mean (KI-057, E485).
    ///
    /// A function constrained twice on one class holds two dictionaries. Selection
    /// normally reads the call's argument types, but a method whose class parameter
    /// appears nowhere in its value parameters reveals nothing, and then either
    /// dictionary would do. They are instances for different types, so choosing is
    /// a guess — this reports instead, which is what makes the selection the
    /// backends perform safe to rely on.
    ///
    /// Runs where the enclosing function's constraints are already in hand, and
    /// uses the same `dispatch_positions` / `select_dictionary` pair the backends
    /// select with, so a call this accepts is one they can resolve.
    fn report_ambiguous_dictionary_calls(
        &mut self,
        function_name: Symbol,
        body: &Block,
        scheme_constraints: &[crate::ast::type_infer::constraint::SchemeConstraint],
    ) {
        // A generated instance method's scheme constraints are not its
        // dictionary parameters. `Flow.Json`'s `Decode<a> => Decode<List<a>>`
        // method carries two `Decode` constraints but resolves through the one
        // dictionary its context gave it, so counting constraints here would
        // report it falsely.
        //
        // A module qualifies its generated methods (`Flow.Json.__tc_…`), so
        // test the last segment, as `emit_instance_method_aliases` does.
        let bare_name = {
            let full = self.sym(function_name);
            full.rsplit_once('.').map_or(full, |(_, suffix)| suffix)
        };
        if crate::types::class_env::is_generated_instance_method(bare_name) {
            return;
        }

        // Only a class constrained more than once can be ambiguous.
        let mut per_class: HashMap<crate::types::class_id::ClassId, Vec<Vec<InferType>>> =
            HashMap::new();
        for constraint in scheme_constraints {
            per_class.entry(constraint.class_id).or_default().push(constraint.type_args.clone());
        }
        per_class.retain(|_, occurrences| occurrences.len() > 1);
        if per_class.is_empty() {
            return;
        }

        // Every method each repeated class reaches, mapped back to the candidates
        // that reach it. A superclass method is reachable through the subclass
        // dictionary, so this is the transitive set, not just the declared one.
        let mut candidates: HashMap<
            crate::syntax::Identifier,
            (crate::types::class_id::ClassId, Vec<Vec<InferType>>),
        > = HashMap::new();
        for (class_id, occurrences) in &per_class {
            for (method, declaring_class, _) in
                crate::core::passes::reachable_methods(&self.class_env, *class_id)
            {
                candidates
                    .entry(method)
                    .or_insert_with(|| (declaring_class, Vec::new()))
                    .1
                    .extend(occurrences.iter().cloned());
            }
        }

        let mut found = Vec::new();
        crate::ast::visit::Visitor::visit_block(&mut CallCollector { calls: &mut found }, body);

        for (name, arguments, call_id, span) in found {
            let Some((declaring_class, occurrences)) = candidates.get(&name) else {
                continue;
            };
            let Some(positions) = self.class_env.dispatch_positions(*declaring_class, name) else {
                continue;
            };
            // Nothing in argument position names the instance. This used to
            // defer to result-directed selection whenever the class parameter
            // still appeared in the return type, but no backend performs it:
            // the old Core elaboration declined once the candidates disagreed,
            // and the AST path projects out of the unsuffixed `__dict_*`. With two
            // dictionaries in scope that silently returns the wrong instance's
            // value — a `String` from a function declared to return `Int`
            // (KI-058). Reporting is the only sound answer while selection
            // reads argument types only.
            //
            // Reached only for a class this function is constrained on more
            // than once, so a singly-constrained result-dispatched call —
            // `Flow.Json`'s `decode`, `mempty`, `pure` — is unaffected.
            let results =
                self.class_env.result_positions(*declaring_class, name).unwrap_or_default();
            let observed: Vec<Option<InferType>> = positions
                .iter()
                .enumerate()
                .map(|(slot, position)| match position {
                    Some(index) => {
                        let argument = arguments.get(*index)?;
                        self.hm_expr_types.get(&argument.expr_id()).cloned()
                    }
                    // The class parameter is the method's return type, so what
                    // fixes it is the type this call's result is required to
                    // have. Selection reads the same position, so a call it can
                    // resolve must not be reported here.
                    None if results.get(slot).copied().unwrap_or(false) => {
                        self.hm_expr_types.get(&call_id).cloned()
                    }
                    None => None,
                })
                .collect();
            let indexed: Vec<(usize, Vec<InferType>)> =
                occurrences.iter().cloned().enumerate().collect();
            if crate::types::class_env::select_dictionary(&indexed, &observed)
                == crate::types::class_env::DictSelection::Ambiguous
            {
                let method_str = self.sym(name);
                let class_str = self.sym(declaring_class.name);
                self.errors.push(Diagnostic::make_error(
                    &crate::diagnostics::compiler_errors::AMBIGUOUS_DICTIONARY_SELECTION,
                    &[method_str, class_str],
                    self.file_path.clone(),
                    span,
                ));
            }
        }
    }

    pub(super) fn runtime_dictionary_parameter_names(
        &mut self,
        constraints: &[crate::ast::type_infer::constraint::SchemeConstraint],
    ) -> Vec<Symbol> {
        let mut occurrences: HashMap<crate::types::class_id::ClassId, usize> = HashMap::new();
        let mut names = Vec::new();
        for constraint in constraints
            .iter()
            .filter(|constraint| self.class_env.constraint_needs_dictionary(constraint))
        {
            let occurrence = occurrences.entry(constraint.class_id).or_insert(0);
            let suffix = (*occurrence > 0).then(|| format!("_{}", *occurrence));
            *occurrence += 1;
            let prefix =
                crate::types::class_env::dictionary_prefix(constraint.class_id, &self.interner);
            names.push(self.interner.intern(&format!("{}{}", prefix, suffix.unwrap_or_default())));
        }
        names
    }

    /// The class constraints of the top-level function or module member `name`.
    fn top_level_constraints(
        &self,
        name: Symbol,
    ) -> Vec<crate::ast::type_infer::constraint::SchemeConstraint> {
        let mut scheme_constraints =
            self.type_env.lookup(name).map(|scheme| scheme.constraints.clone()).unwrap_or_default();
        if scheme_constraints.is_empty()
            && let Some(module_name) = self.current_module_prefix
            && let Some(qualified_name) = self.interner.try_resolve(name)
            && let Some(module_prefix) = self.interner.try_resolve(module_name)
            && let Some(member_name) = qualified_name.strip_prefix(&format!("{module_prefix}."))
        {
            scheme_constraints = self
                .cached_member_schemes
                .iter()
                .chain(&self.private_member_schemes)
                .find_map(|((cached_module, cached_member), scheme)| {
                    (*cached_module == module_name
                        && self.interner.try_resolve(*cached_member) == Some(member_name))
                    .then(|| scheme.constraints.clone())
                })
                .unwrap_or_default();
        }
        scheme_constraints
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn compile_function_statement(
        &mut self,
        name: Symbol,
        parameters: &[Symbol],
        parameter_types: &[Option<TypeExpr>],
        return_type: &Option<TypeExpr>,
        effects: &[EffectExpr],
        body: &Block,
        intrinsic: Option<crate::core::CorePrimOp>,
        ir: Option<(&IrProgram, &IrFunction)>,
        function_span: Span,
        function_id: crate::syntax::expression::ExprId,
    ) -> CompileResult<()> {
        let ir_function = ir.map(|(_, function)| function);
        let nested = self.scope_index > 0;
        let definition_span = Span::new(function_span.start, function_span.start);

        if let Some(param) = Self::find_duplicate_name(parameters) {
            let param_str = self.sym(param);
            return Err(Self::boxed(Diagnostic::make_error(
                &DUPLICATE_PARAMETER,
                &[param_str],
                self.file_path.clone(),
                definition_span,
            )));
        }

        for effect_expr in effects {
            for effect_name in effect_expr.normalized_names() {
                if !self.is_known_function_effect_annotation(effect_name) {
                    let span = Self::effect_named_span(effect_expr, effect_name)
                        .unwrap_or(definition_span);
                    return Err(Self::boxed(
                        self.unknown_function_effect_diagnostic(effect_name, span),
                    ));
                }
            }
        }

        // Only reuse a current-scope predeclaration (for top-level/module pass 1).
        // If an outer or Base binding already exists, this nested function must
        // create a new local binding so it correctly shadows that name.
        let symbol = if self.symbol_table.exists_in_current_scope(name) {
            let existing = self
                .symbol_table
                .resolve(name)
                .expect("current-scope function binding must resolve");
            if existing.symbol_scope == SymbolScope::Function {
                // A current-scope self-binding belongs to the enclosing
                // function, not this nested declaration. Create a new local
                // binding so the nested function shadows the enclosing name.
                self.symbol_table.define(name, definition_span)
            } else {
                existing
            }
        } else {
            self.symbol_table.define(name, definition_span)
        };

        self.enter_scope();
        self.emit_entry_site(definition_span);
        let previous_function_name = self.current_function_name.replace(name);
        self.symbol_table.define_function_name(name, definition_span);
        // A nested function has no scheme under its name, which may even be a
        // top-level function's.
        let scheme_constraints = if nested {
            self.evidence_map
                .definition(function_id)
                .map(|definition| definition.params.clone())
                .unwrap_or_default()
        } else {
            self.top_level_constraints(name)
        };

        self.report_ambiguous_dictionary_calls(name, body, &scheme_constraints);

        // Dictionary elaboration changes the VM calling convention by placing
        // one hidden dictionary parameter in front of every runtime-bearing
        // constraint.  The CFG path exposes those parameters through its IR,
        // but the AST path must establish the same locals itself.  This is
        // especially important for functions inside modules: their IR lookup
        // can be unavailable while the AST compiler still has to project a
        // class method from the dictionary in scope for module-owned methods.
        //
        // Generated contextual instance methods already contain their context
        // dictionaries in `parameters`.  Count and preserve that prefix so
        // the AST path does not prepend a second copy.
        let runtime_dict_names = if nested {
            self.nested_dictionary_names(function_id)
        } else {
            self.runtime_dictionary_parameter_names(&scheme_constraints)
        };
        let existing_dict_count = runtime_dict_names
            .iter()
            .zip(parameters.iter())
            .take_while(|(expected, actual)| expected == actual)
            .count();
        let required_dict_count = runtime_dict_names.len();

        // Prefer the IR's names when available: they are the exact names used
        // by Core dictionary elaboration. If no IR function was produced, the
        // canonical names above give the AST path the same layout.
        let ir_dict_names: Vec<Symbol> = ir_function
            .map(|ir_fn| {
                let extra = ir_fn.params.len().saturating_sub(parameters.len());
                ir_fn.params.iter().take(extra).map(|param| param.name).collect()
            })
            .unwrap_or_default();
        // 0.0.8 plan step 1e: the IR takes its dictionary parameters from
        // evidence, while the layout above comes from the scheme. Both are the
        // call ABI, so they must agree. A class method's dispatch stub is the
        // exception: its scheme carries the method's predicate, but no call
        // passes it a dictionary, since a method call that raised its
        // predicate goes to an instance or a dictionary instead.
        if let Some(ir_fn) = ir_function
            && !matches!(ir_fn.origin, crate::cfg::IrFunctionOrigin::FunctionLiteral)
            && !self.generated_dispatch_stub_names.contains(&name)
        {
            let expected = parameters.len() - existing_dict_count + required_dict_count;
            if ir_fn.params.len() != expected {
                let _ = self.leave_scope();
                self.current_function_name = previous_function_name;
                return Err(Self::boxed(
                    crate::ice!(format!(
                        "`{}` takes {} parameters in its IR, from evidence, but its scheme \
                         gives it {expected}",
                        self.sym(name),
                        ir_fn.params.len(),
                    ))
                    .with_span(function_span),
                ));
            }
        }
        let dict_names = if ir_dict_names.len() >= required_dict_count {
            ir_dict_names[..required_dict_count].to_vec()
        } else {
            runtime_dict_names.clone()
        };
        let missing_dict_names =
            dict_names.iter().skip(existing_dict_count).copied().collect::<Vec<_>>();

        // Define the already-declared dictionary prefix first, then any
        // synthesized/IR-only dictionaries, then the visible source params.
        // This keeps local indices in the same order as the call ABI.
        for param in parameters.iter().take(existing_dict_count) {
            self.symbol_table.define(*param, Span::default());
        }
        for param in &missing_dict_names {
            self.symbol_table.define(*param, Span::default());
        }
        for (index, param) in parameters.iter().enumerate().skip(existing_dict_count) {
            self.symbol_table.define(*param, Span::default());
            if let Some(Some(param_ty)) = parameter_types.get(index)
                && let Ok(runtime_ty) = convert_type_expr_checked(
                    param_ty,
                    &self.interner,
                    &[],
                    &self.adt_contract_specs,
                )
            {
                self.bind_static_type(*param, runtime_ty);
            }
        }

        let runtime_param_count = parameters.len() + missing_dict_names.len();

        // Emit cost centre entry when profiling is enabled.
        if self.profiling {
            self.emit_enter_cost_centre(name);
        }

        // Track the runtime-facing IR parameter count when CFG path succeeds.
        // Dict elaboration may add dictionary parameters that the AST doesn't
        // know about, while lifted function literals also include captures in
        // `ir_fn.params`. The VM closure arity must count only explicit call
        // arguments, not captured values loaded by `OpClosure`.
        let cfg_param_count: std::cell::Cell<Option<usize>> = std::cell::Cell::new(None);
        if let Some(ir_function) = ir_function {
            let explicit_param_count = match ir_function.origin {
                crate::cfg::IrFunctionOrigin::FunctionLiteral => {
                    ir_function.params.len().saturating_sub(ir_function.captures.len())
                }
                _ => ir_function.params.len(),
            };
            cfg_param_count.set(Some(explicit_param_count));
        }

        let compile_result: CompileResult<()> = (|| {
            if let Some(op) = intrinsic {
                for param in parameters {
                    let Some(binding) = self.symbol_table.resolve(*param) else {
                        continue;
                    };
                    // @KI-261: a copy left in the parameter's slot would keep
                    // the array shared while the primop changes it. The other
                    // primops leave theirs for the debugger, which stops
                    // inside `panic` and shows its message.
                    if matches!(
                        op,
                        crate::core::CorePrimOp::ArraySet
                            | crate::core::CorePrimOp::ArrayPush
                            | crate::core::CorePrimOp::ArrayConcat
                    ) && self.is_consumable_local(&binding)
                    {
                        self.emit_consume_local(binding.index);
                    } else {
                        self.load_symbol(&binding);
                    }
                }
                self.emit(OpCode::OpPrimOp, &[op.id() as usize, parameters.len()]);
                self.emit(OpCode::OpReturnCheck, &[]);
                self.emit(OpCode::OpReturnValue, &[]);
                return Ok(());
            }

            // Compile-time return type check: if the declared return type and
            // the static type of the tail expression are both known, verify
            // they're compatible.
            if let Some(ret_annotation) = return_type
                && let Some(expected_ret) = TypeEnv::infer_type_from_type_expr(
                    ret_annotation,
                    &Default::default(),
                    &self.interner,
                )
                // Proposal 0179 Stage 6: this checker converts the annotation
                // itself rather than reusing inference's type, so it has to
                // reduce associated types too. Without this an instance method
                // declared `-> Element<c>` is compared against the unreduced
                // `Element<List<Int>>` and every body looks like a mismatch.
                && let expected_ret = crate::types::assoc_type::normalize_associated_types(
                    &expected_ret,
                    &self.class_env,
                    &self.interner,
                )
                // An application that did not reduce says nothing about the
                // body, so this checker has nothing to compare and defers to
                // inference.
                && !crate::types::assoc_type::contains_unreduced(&expected_ret)
                && self.block_has_value_tail(body)
                && let Some(Statement::Expression {
                    expression,
                    has_semicolon: false,
                    ..
                }) = body.statements.last()
            {
                if let Some((expected_str, actual_str)) =
                    self.known_concrete_expr_type_mismatch(&expected_ret, expression)
                {
                    let fn_name = self.sym(name).to_string();
                    return Err(Self::boxed(fun_return_annotation_mismatch(
                        self.file_path.clone(),
                        ret_annotation.span(),
                        expression.span(),
                        &fn_name,
                        &expected_str,
                        &actual_str,
                    )));
                }
                self.validate_expr_expected_type_with_policy(
                    &expected_ret,
                    expression,
                    "return expression type is known at compile time",
                    "return expression type does not match the declared return type".to_string(),
                    "function return expression",
                    !crate::types::class_env::is_generated_instance_method(self.sym(name))
                        && expression.span().start.line != 0,
                )?;
            }

            let param_effect_rows = self.build_param_effect_rows(parameters, parameter_types);
            let requires_ir_only = ir_function.is_some_and(|function| {
                function.params.len() != parameters.len()
                    || self.block_contains_constrained_calls(body)
            });

            // ── CFG primary path ─────────────────────────────────────────
            // Pre-validate semantic errors that CFG can't catch (E001, E002,
            // E300, E400/E419-E422). If errors exist, fall through to
            // AST for proper diagnostic reporting.
            let has_body_errors =
                self.quick_validate_function_body(body, parameters, effects, &param_effect_rows);

            // CFG handles all well-typed functions. AST fallback is used only
            // for: (a) functions with pre-validation errors (incl. strict-mode
            // typed-let errors — see `block_has_typed_let_error`),
            // (b) HM type errors, (c) CFG-incompatible statements such as
            // module/import statements, (d) functions that return from
            // inside a handled body (`can_compile_ir_cfg_function`).
            //
            // Well-typed strict-mode annotated lets now stay on the CFG path
            // (Proposal 0167 Part 4).
            // Under `-g` the AST compiler, which knows each local's name and
            // where statements start, compiles every function (proposal 0188
            // S2).
            // @KI-416: one that takes dictionaries too, or a breakpoint in it
            // has nowhere to stop.
            let use_ast_path = self.debug_tables_enabled()
                || ir_function.is_none()
                || Self::block_contains_cfg_incompatible_statements_ast(body)
                || (!requires_ir_only
                    && (self.has_hm_diagnostics
                        || (has_body_errors
                            && !ir_function.is_some_and(IrFunction::has_inner_functions))));

            // @KI-279: a lambda's or nested function's body has errors that the
            // checks above don't look for. So the AST compiler compiles a
            // function that has one, and reports them, and if there are none
            // the CFG path's code replaces its code.
            let cfg_replaces =
                ir.filter(|(_, function)| !use_ast_path && function.has_inner_functions());
            let before = cfg_replaces.map(|_| self.function_code_so_far());
            let errors_before = self.errors.len();

            if !use_ast_path && cfg_replaces.is_none() {
                let (ir_program, ir_function) = ir.unwrap();
                // @KI-271, @KI-273: only the CFG path compiles this function,
                // and it reports none of the errors the checks look for.
                if has_body_errors {
                    let errors = self.errors_from_ast_compiler(
                        body,
                        runtime_param_count,
                        effects,
                        &param_effect_rows,
                    );
                    if !errors.is_empty() {
                        self.errors.extend(errors);
                        return Ok(());
                    }
                }
                let scope_snapshot = self.scopes[self.scope_index].clone();
                let const_len = self.constants.len();
                match self.try_compile_ir_cfg_function_body(ir_program, ir_function, name) {
                    Some(Ok(())) => {
                        let explicit_param_count = match ir_function.origin {
                            crate::cfg::IrFunctionOrigin::FunctionLiteral => {
                                ir_function.params.len().saturating_sub(ir_function.captures.len())
                            }
                            _ => ir_function.params.len(),
                        };
                        cfg_param_count.set(Some(explicit_param_count));
                        return Ok(());
                    }
                    Some(Err(ref _e)) => {
                        // CFG compilation error (e.g. unresolved name) — roll
                        // back and fall through to AST for proper diagnostics.
                        self.scopes[self.scope_index] = scope_snapshot;
                        self.constants.truncate(const_len);
                    }
                    // The gate refused it.
                    None => {}
                }
            }

            // ── AST fallback path ──────────────────────────────────────────
            let body_errors = self.with_function_context_with_param_effect_rows(
                runtime_param_count,
                effects,
                param_effect_rows,
                |compiler| {
                    compiler.with_last_uses(body, |compiler| {
                        compiler.compile_block_with_tail_mode_collect_errors(body, true, false)
                    })
                },
            );
            if body_errors.is_empty() {
                if self.block_has_value_tail(body) {
                    if self.is_last_instruction(OpCode::OpPop) {
                        self.replace_last_pop_with_return();
                    } else if self.replace_last_local_read_with_return() {
                        // The replacement turned the last instruction into
                        // OpReturnLocal in-place, so the alternative branch
                        // returns directly.  However, if the body ends with
                        // an if-else expression, the consequence branch's
                        // OpJump was patched to `instructions.len()` (the
                        // position right after the alternative).  Because the
                        // replacement didn't grow the buffer, that jump now
                        // targets one byte past the end.  Emit a landing-pad
                        // OpReturnValue so the jump has a valid target.
                        // It is dead code for the alternative path but
                        // harmless (1 extra byte per affected function).
                        self.emit(OpCode::OpReturnCheck, &[]);
                        self.emit(OpCode::OpReturnValue, &[]);
                    } else if !self.is_last_instruction(OpCode::OpReturnValue)
                        && !self.is_last_instruction(OpCode::OpReturnLocal)
                    {
                        self.emit(OpCode::OpReturnCheck, &[]);
                        self.emit(OpCode::OpReturnValue, &[]);
                    }
                } else if !self.is_last_instruction(OpCode::OpReturnValue)
                    && !self.is_last_instruction(OpCode::OpReturnLocal)
                {
                    self.emit(OpCode::OpReturnCheck, &[]);
                    self.emit(OpCode::OpReturn, &[]);
                }
            }
            for err in body_errors {
                let mut diag = *err;
                if diag.phase().is_none() {
                    diag.set_phase(DiagnosticPhase::TypeCheck);
                }
                self.errors.push(diag);
            }
            if let (Some((ir_program, ir_function)), Some(before)) = (cfg_replaces, before)
                && self.errors.len() == errors_before
            {
                let from_ast = self.swap_function_code(before);
                let compiled = self.try_compile_ir_cfg_function_body(ir_program, ir_function, name);
                if !matches!(compiled, Some(Ok(()))) {
                    self.swap_function_code(from_ast);
                }
            }
            Ok(())
        })();

        let free_symbols = self.symbol_table.free_symbols.clone();
        for free in &free_symbols {
            if free.symbol_scope == SymbolScope::Local {
                self.mark_captured_in_current_function(free.index);
            }
        }

        let num_locals = self.symbol_table.num_definitions;

        let (instructions, locations, files, effect_summary) = self.leave_scope();
        self.current_function_name = previous_function_name;

        compile_result?;

        let boundary_location = {
            let mut files = files;
            let file_id = files
                .iter()
                .position(|file| file == &self.file_path)
                .map(|index| index as u32)
                .unwrap_or_else(|| {
                    files.push(self.file_path.clone());
                    (files.len() - 1) as u32
                });
            (files, crate::bytecode::debug_info::Location { file_id, span: function_span })
        };
        let (files, boundary_location) = boundary_location;

        for free in &free_symbols {
            self.load_symbol(free);
        }

        let runtime_contract = {
            let contract = crate::compiler::contracts::FnContract {
                type_params: vec![],
                params: parameter_types.to_vec(),
                ret: return_type.clone(),
                effects: effects.to_vec(),
            };
            if intrinsic.is_some() {
                self.to_runtime_contract(&contract)
            } else {
                self.runtime_contract_from_source_annotations(&contract)
                    .or_else(|| self.runtime_contract_from_ir_function(ir_function))
            }
        };

        let function_debug_info = {
            let info = FunctionDebugInfo::new(Some(self.sym(name).to_string()), files, locations)
                .with_boundary_location(Some(boundary_location))
                .with_effect_summary(effect_summary);
            self.with_function_debug_tables(info, &free_symbols)
        };
        let fn_idx = self.add_constant(Value::Function(Arc::new(
            CompiledFunction::new(
                instructions,
                num_locals,
                cfg_param_count.get().unwrap_or(runtime_param_count),
                Some(function_debug_info),
            )
            .with_contract(runtime_contract),
        )));
        self.emit_closure_index(fn_idx, free_symbols.len());

        match symbol.symbol_scope {
            SymbolScope::Global => self.emit(OpCode::OpSetGlobal, &[symbol.index]),
            SymbolScope::Local => self.emit(OpCode::OpSetLocal, &[symbol.index]),
            _ => 0,
        };
        Ok(())
    }

    /// What compiling the current function has produced so far, to go back to.
    fn function_code_so_far(&self) -> FunctionCode {
        FunctionCode {
            scope: self.scopes[self.scope_index].clone(),
            locals: self.symbol_table.own_scope(),
            constants_start: self.constants.len(),
            constants: Vec::new(),
            cost_centres_start: self.cost_centre_infos.len(),
            cost_centres: Vec::new(),
        }
    }

    /// Puts `code` in place of what the current function has, which it returns.
    fn swap_function_code(&mut self, code: FunctionCode) -> FunctionCode {
        let scope = std::mem::replace(&mut self.scopes[self.scope_index], code.scope);
        let locals = self.symbol_table.replace_own_scope(code.locals);
        let constants = self.constants.split_off(code.constants_start);
        self.constants.extend(code.constants);
        let cost_centres = self.cost_centre_infos.split_off(code.cost_centres_start);
        self.cost_centre_infos.extend(code.cost_centres);
        FunctionCode { scope, locals, constants, cost_centres, ..code }
    }

    /// Compile a group of mutually recursive nested functions. A closure can't
    /// capture a sibling: that would be a reference cycle, and the first one
    /// built would capture a sibling that doesn't exist yet. So each function
    /// captures what the group reads from outside, and builds its siblings'
    /// closures from its own captures when it is called.
    pub(super) fn compile_mutual_rec_group(
        &mut self,
        fn_stmts: &[&Statement],
    ) -> CompileResult<()> {
        // A function builds its siblings' closures, so it needs their constants
        // before they are compiled.
        let const_slots: Vec<usize> =
            fn_stmts.iter().map(|_| self.add_constant(Value::None)).collect();

        let mut members: Vec<GroupMember> =
            (0..fn_stmts.len()).map(|idx| self.compile_group_member(fn_stmts, idx)).collect();

        // @KI-417: a body captures more than the names in its source: the
        // handler behind a `print`, or the class instance behind a `+`. So what
        // a function captures is known only once its body is compiled, and what
        // the group captures once they all are.
        share_group_captures(&mut members);
        let captures: Vec<Vec<Symbol>> = members
            .iter()
            .map(|member| member.captures.iter().map(|free| free.name).collect())
            .collect();

        for (idx, mut member) in members.into_iter().enumerate() {
            member.append_sibling_closures(&captures, &const_slots);
            self.finish_group_member(member, const_slots[idx]);
        }
        Ok(())
    }

    /// Compiles the body of function `idx` of a group. Its code starts with a
    /// jump that [`GroupMember::append_sibling_closures`] points at the code
    /// that builds the siblings.
    fn compile_group_member(&mut self, group: &[&Statement], idx: usize) -> GroupMember {
        let function = |stmt: &Statement| match stmt {
            Statement::Function { name, span, .. } => (*name, *span),
            _ => unreachable!("a binding group holds only functions"),
        };
        let Statement::Function { name, parameters, body, span, .. } = group[idx] else {
            unreachable!("a binding group holds only functions");
        };
        let definition_span = Span::new(span.start, span.start);

        self.enter_scope();
        self.emit_entry_site(definition_span);
        // A reference to itself is the running closure.
        self.symbol_table.define_function_name(*name, definition_span);
        for param in parameters {
            self.symbol_table.define(*param, Span::default());
        }
        // Locals, so that a use of a sibling isn't a capture.
        let mut siblings = Vec::new();
        for (sibling, stmt) in group.iter().enumerate() {
            if sibling != idx {
                let (name, span) = function(stmt);
                siblings.push((sibling, self.symbol_table.define(name, span).index));
            }
        }
        let build_siblings = self.emit(OpCode::OpJump, &[9999]);
        let body_start = self.current_instructions().len();

        let body_errors = self.with_tail_position(true, |c| {
            c.with_last_uses(body, |c| {
                c.compile_block_with_tail_mode_collect_errors(body, true, false)
            })
        });
        if !self.is_last_instruction(OpCode::OpReturnValue)
            && !self.is_last_instruction(OpCode::OpReturnLocal)
        {
            self.emit(OpCode::OpReturnCheck, &[]);
            let has_value = self.block_has_value_tail(body);
            self.emit(if has_value { OpCode::OpReturnValue } else { OpCode::OpReturn }, &[]);
        }
        self.errors.extend(body_errors.into_iter().map(|err| *err));

        let captures = self.symbol_table.free_symbols.clone();
        let num_locals = self.symbol_table.num_definitions;
        let (instructions, locations, files, effect_summary) = self.leave_scope();
        let info = FunctionDebugInfo::new(Some(self.sym(*name).to_string()), files, locations)
            .with_effect_summary(effect_summary);
        let debug_info = self.with_function_debug_tables(info, &captures);
        GroupMember {
            name: *name,
            num_parameters: parameters.len(),
            num_locals,
            captures,
            siblings,
            build_siblings,
            body_start,
            instructions,
            debug_info,
        }
    }

    /// Stores a function of a group in its constant, and its closure in the
    /// local or global declared for it in the enclosing scope.
    fn finish_group_member(&mut self, member: GroupMember, const_slot: usize) {
        let GroupMember { name, captures, mut debug_info, .. } = member;
        if self.debug_tables_enabled() {
            debug_info.free_names =
                captures.iter().map(|free| self.sym(free.name).to_string()).collect();
        }
        self.constants[const_slot] = Value::Function(Arc::new(CompiledFunction::new(
            member.instructions,
            member.num_locals,
            member.num_parameters,
            Some(debug_info),
        )));

        for free in &captures {
            if free.symbol_scope == SymbolScope::Local {
                self.mark_captured_in_current_function(free.index);
            }
            self.load_symbol(free);
        }
        self.emit_closure_index(const_slot, captures.len());

        let declared = self.symbol_table.resolve(name).expect("a nested function is predeclared");
        match declared.symbol_scope {
            SymbolScope::Global => {
                self.emit(OpCode::OpSetGlobal, &[declared.index]);
            }
            SymbolScope::Local => {
                self.emit(OpCode::OpSetLocal, &[declared.index]);
            }
            _ => {}
        }
    }

    pub(super) fn compile_module_statement(
        &mut self,
        name: Symbol,
        body: &Block,
        position: Position,
        ir_program: Option<&IrProgram>,
    ) -> CompileResult<()> {
        let name_str = self.sym(name);
        if !is_valid_module_name(name_str) {
            return Err(Self::boxed(Diagnostic::make_error(
                &INVALID_MODULE_NAME,
                &[name_str],
                self.file_path.clone(),
                Span::new(position, position),
            )));
        }

        // Check if module is already defined
        let binding_name_str = module_binding_name(name_str).to_string();
        let binding_name = self.interner.intern(&binding_name_str);
        if self.symbol_table.exists_in_current_scope(binding_name) {
            let binding_name_str = self.sym(binding_name);
            return Err(Self::boxed(self.make_redeclaration_error(
                binding_name_str,
                Span::new(position, position),
                None,
                None,
            )));
        }

        // Collect all functions from the module body and validate contents
        for statement in &body.statements {
            match statement {
                Statement::Function { name: fn_name, .. } => {
                    if *fn_name == binding_name {
                        let pos = statement.position();
                        let binding_name_str = self.sym(binding_name);
                        return Err(Self::boxed(Diagnostic::make_error(
                            &MODULE_NAME_CLASH,
                            &[binding_name_str],
                            self.file_path.clone(),
                            Span::new(pos, pos),
                        )));
                    }
                }
                // Module Constants Allow let statements in modules
                Statement::Let { .. } => {
                    // Let statements are allowed for module constants
                }
                // ADT type declarations are allowed inside modules
                Statement::Data { .. } => {}
                // Type class declarations are allowed inside modules (Proposal 0151).
                // Semantic processing happens in the class collection pipeline; the
                // bytecode compiler treats them as transparent here.
                Statement::Class { .. } => {}
                Statement::Instance { .. } => {}
                // Imports inside module bodies are allowed (Proposal 0151 §5a).
                // Resolution happens via the module graph; the bytecode compiler
                // ignores them at this site.
                Statement::Import { .. } => {}
                // Effect declarations are allowed inside modules (Proposal 0151
                // Phase 4a-prereq). Semantic processing happens in the existing
                // effect-handling pipeline; the bytecode compiler treats the
                // declaration as transparent here, identical to how it treats
                // top-level `effect` declarations.
                Statement::EffectDecl { .. } => {}
                // Effect aliases (Proposal 0161 B1) are allowed inside modules
                // for the same reason EffectDecl is — they only affect the
                // compile-time alias table.
                Statement::EffectAlias { .. } => {}
                Statement::TypeAlias(_) => {}
                _ => {
                    let pos = statement.position();
                    return Err(Self::boxed(Diagnostic::make_error(
                        &INVALID_MODULE_CONTENT,
                        &[],
                        self.file_path.clone(),
                        Span::new(pos, pos),
                    )));
                }
            }
        }

        self.imported_modules.insert(binding_name);
        let previous_module = self.current_module_prefix;
        self.current_module_prefix = Some(binding_name);

        // ====================================================================
        // START: MODULE CONSTANTS (bytecode/module_constants/)
        // ====================================================================
        // PASS 0: MODULE CONSTANTS
        // Compile-time constant evaluation with automatic dependency resolution.
        // Implementation uses utilities from bytecode/module_constants/:
        // - find_constant_refs: Find dependencies in expressions
        // - topological_sort_constants: Order constants (dependencies first)
        // - eval_const_expr: Evaluate constant expressions at compile time
        // ====================================================================

        // Compile module constants (analysis + evaluation)
        let constants = match compile_module_constants(body, binding_name, &mut self.interner) {
            Ok(result) => result,
            Err(err) => {
                self.current_module_prefix = previous_module;
                return Err(Self::boxed(self.convert_const_compile_error(err, position)));
            }
        };

        // Store evaluated constants in compiler's module_constants map
        self.module_constants.extend(constants);

        // ====================================================================
        // END: MODULE CONSTANTS
        // ====================================================================

        let module_prefix = format!("{}.", self.sym(binding_name));
        let const_names: HashSet<Symbol> = self
            .module_constants
            .keys()
            .copied()
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|qualified| {
                let qualified_str = self.interner.try_resolve(qualified)?.to_string();
                qualified_str
                    .strip_prefix(module_prefix.as_str())
                    .map(|short| self.interner.intern(short))
            })
            .collect();

        // PASS 1: Predeclare all module function names with qualified names
        // This enables forward references within the module
        for statement in &body.statements {
            if let Statement::Function { name: fn_name, span, .. } = statement {
                let qualified_name = self.interner.intern_join(binding_name, *fn_name);
                // Check for duplicate declaration
                if let Some(existing) = self.symbol_table.resolve(qualified_name)
                    && self.symbol_table.exists_in_current_scope(qualified_name)
                {
                    self.current_module_prefix = previous_module;
                    let qualified_name_str = self.sym(qualified_name);
                    return Err(Self::boxed(self.make_redeclaration_error(
                        qualified_name_str,
                        *span,
                        Some(existing.span),
                        Some("Use a different name or remove the previous definition"),
                    )));
                }
                // Predeclare the function
                self.symbol_table.define(qualified_name, *span);
            }
        }

        // PASS 1b: Predeclare non-constant module values so functions can
        // reference them regardless of source order.
        for statement in &body.statements {
            if let Statement::Let { is_public, name, span, .. } = statement {
                if const_names.contains(name) && !*is_public {
                    continue;
                }
                let qualified_name = self.interner.intern_join(binding_name, *name);
                if self.symbol_table.resolve(qualified_name).is_none() {
                    self.symbol_table.define(qualified_name, *span);
                }
            }
        }

        // PASS 1c: Compile the copies Core made of this module's functions,
        // before the functions that call them (proposal 0212).
        if let Some(ir_program) = ir_program {
            self.compile_copies(Some(binding_name), ir_program);
        }

        // PASS 2: Compile each function body
        for statement in &body.statements {
            if let Statement::Function {
                name: fn_name,
                parameters,
                parameter_types,
                return_type,
                effects,
                body: fn_body,
                intrinsic,
                span,
                id,
                ..
            } = statement
            {
                let qualified_name = self.interner.intern_join(binding_name, *fn_name);
                let effective_effects: Vec<crate::syntax::effect_expr::EffectExpr> =
                    if effects.is_empty() {
                        self.lookup_contract(Some(binding_name), *fn_name, parameters.len())
                            .map(|contract| contract.effects.clone())
                            .unwrap_or_default()
                    } else {
                        effects.clone()
                    };
                if let Err(err) = self.compile_function_statement(
                    qualified_name,
                    parameters,
                    parameter_types,
                    return_type,
                    &effective_effects,
                    fn_body,
                    *intrinsic,
                    ir_program.and_then(|program| {
                        let function = self
                            .find_ir_function_by_symbol(program, qualified_name)
                            .or_else(|| Self::find_ir_module_function(program, name, *fn_name))?;
                        Some((program, function))
                    }),
                    *span,
                    *id,
                ) {
                    let mut diag = *err;
                    if diag.phase().is_none() {
                        diag.set_phase(DiagnosticPhase::TypeCheck);
                    }
                    self.errors.push(diag);
                }
            }
        }

        // PASS 3: Evaluate non-constant module values eagerly once in source order.
        for statement in &body.statements {
            if let Statement::Let { is_public, name, type_annotation, value, span, .. } = statement
            {
                if const_names.contains(name) && !*is_public {
                    continue;
                }
                self.compile_module_value_binding(
                    binding_name,
                    *name,
                    type_annotation,
                    value,
                    *span,
                )?;
            }
        }

        self.current_module_prefix = previous_module;

        Ok(())
    }

    pub(super) fn compile_data_statement(
        &mut self,
        name: Symbol,
        variants: &[DataVariant],
    ) -> CompileResult<()> {
        // Data declarations are handled at the registry level (collect_adt_definitions).
        // No bytecode is emitted here — constructors are compiled on-demand when called.
        let _ = (name, variants);
        Ok(())
    }

    fn compile_module_value_binding(
        &mut self,
        module_name: Symbol,
        name: Symbol,
        type_annotation: &Option<TypeExpr>,
        value: &Expression,
        span: Span,
    ) -> CompileResult<()> {
        let qualified_name = self.interner.intern_join(module_name, name);
        let symbol = self
            .symbol_table
            .resolve(qualified_name)
            .unwrap_or_else(|| self.symbol_table.define(qualified_name, span));

        if let Some(annotation) = type_annotation
            && let Some(expected_infer) =
                TypeEnv::infer_type_from_type_expr(annotation, &Default::default(), &self.interner)
        {
            if let Some((expected_str, actual_str)) =
                self.known_concrete_expr_type_mismatch(&expected_infer, value)
            {
                let name_str = self.sym(name).to_string();
                return Err(Self::boxed(let_annotation_type_mismatch(
                    self.file_path.clone(),
                    annotation.span(),
                    value.span(),
                    &name_str,
                    &expected_str,
                    &actual_str,
                )));
            }
            self.validate_expr_expected_type_with_policy(
                &expected_infer,
                value,
                "initializer type is known at compile time",
                "binding initializer does not match type annotation".to_string(),
                "typed let initializer",
                true,
            )?;
        }

        self.compile_expression(value)?;
        if let Some(annotation) = type_annotation
            && let Ok(ty) =
                convert_type_expr_checked(annotation, &self.interner, &[], &self.adt_contract_specs)
        {
            self.bind_static_type(qualified_name, ty);
        } else if let HmExprTypeResult::Known(inferred) = self.hm_expr_type_strict_path(value)
            && let Ok(runtime) = TypeEnv::try_to_runtime(&inferred, &Default::default())
        {
            self.bind_static_type(qualified_name, runtime);
        }

        self.track_effect_alias_for_binding(qualified_name, value);
        match symbol.symbol_scope {
            SymbolScope::Global => self.emit(OpCode::OpSetGlobal, &[symbol.index]),
            SymbolScope::Local => self.emit(OpCode::OpSetLocal, &[symbol.index]),
            _ => {
                return Err(Self::boxed(Diagnostic::make_error(
                    &ICE_SYMBOL_SCOPE_LET,
                    &[],
                    self.file_path.clone(),
                    Span::new(Position::default(), Position::default()),
                )));
            }
        };
        self.symbol_table.mark_assigned(qualified_name).ok();
        Ok(())
    }

    pub(super) fn compile_import_statement(
        &mut self,
        name: Symbol,
        alias: Option<Symbol>,
        except: &[Symbol],
    ) -> CompileResult<()> {
        if !except.is_empty() {
            let binding_name = alias.unwrap_or(name);
            let excluded: std::collections::HashSet<Symbol> = except.iter().copied().collect();
            self.imported_module_exclusions.insert(binding_name, excluded);
        }

        if let Some(alias) = alias {
            self.import_aliases.insert(alias, name);
        } else {
            self.imported_modules.insert(name);
        }
        Ok(())
    }

    /// Register exposed bindings so module members can be used unqualified.
    ///
    /// For `exposing (..)`, all public members of the module are registered.
    /// For `exposing (a, b)`, only the named members are registered.
    pub(super) fn register_exposed_bindings(
        &mut self,
        module_name: Symbol,
        exposing: &crate::syntax::statement::ImportExposing,
        span: Span,
    ) -> CompileResult<()> {
        use crate::syntax::statement::ImportExposing;

        match exposing {
            ImportExposing::None => {}
            ImportExposing::All => {
                // Expose all public functions / let-bindings of the module.
                let public_members: Vec<Symbol> = self
                    .module_function_visibility
                    .iter()
                    .filter(|((mod_name, _), is_public)| *mod_name == module_name && **is_public)
                    .map(|((_, member), _)| *member)
                    .collect();
                for member in public_members {
                    let qualified = self.interner.intern_join(module_name, member);
                    self.exposed_bindings.insert(member, qualified);
                }
                // Expose public ADT type names so users can write the type in
                // annotations (e.g. `fn helper(s: Scope) -> ...`) without
                // qualifying or listing the type explicitly.
                let public_adt_types: Vec<Symbol> = self
                    .module_adt_visibility
                    .iter()
                    .filter(|((mod_name, _), is_public)| *mod_name == module_name && **is_public)
                    .map(|((_, name), _)| *name)
                    .collect();
                for adt in public_adt_types {
                    let qualified = self.interner.intern_join(module_name, adt);
                    self.exposed_bindings.insert(adt, qualified);
                }
                // Expose constructors of public ADTs so `Ok(x)` / `Err(e)` /
                // `Canceled` etc. resolve unqualified at the call site.
                let public_ctor_short_names: Vec<Symbol> = self
                    .module_adt_constructors
                    .iter()
                    .filter(|((mod_name, _), adt)| {
                        *mod_name == module_name
                            && self
                                .module_adt_visibility
                                .get(&(module_name, **adt))
                                .copied()
                                .unwrap_or(false)
                    })
                    .filter_map(|((_, ctor), _)| {
                        let ctor_name = self.sym(*ctor);
                        if ctor_name.contains('.') { None } else { Some(*ctor) }
                    })
                    .collect();
                for ctor in public_ctor_short_names {
                    let qualified = self.interner.intern_join(module_name, ctor);
                    self.exposed_bindings.insert(ctor, qualified);
                }
            }
            ImportExposing::Names(names) => {
                for &member in names {
                    // Validate the member exists and is public. Resolve in
                    // priority: function/let-binding, then ADT type name,
                    // then ADT constructor (only if its owning ADT is public).
                    let is_public = self
                        .module_function_visibility
                        .get(&(module_name, member))
                        .copied()
                        .or_else(|| self.module_adt_visibility.get(&(module_name, member)).copied())
                        .or_else(|| {
                            self.module_adt_constructors.get(&(module_name, member)).and_then(
                                |adt| self.module_adt_visibility.get(&(module_name, *adt)).copied(),
                            )
                        });
                    match is_public {
                        Some(true) => {
                            let qualified = self.interner.intern_join(module_name, member);
                            self.exposed_bindings.insert(member, qualified);
                        }
                        Some(false) => {
                            let member_str = self.sym(member).to_string();
                            let module_str = self.sym(module_name).to_string();
                            return Err(Self::boxed(Diagnostic::make_error_dynamic(
                                "E420",
                                "Private Member in Exposing",
                                ErrorType::Compiler,
                                format!(
                                    "Cannot expose `{}` because it is not a public member of `{}`.",
                                    member_str, module_str
                                ),
                                Some(
                                    "Mark the function as `public fn` in the module to expose it."
                                        .to_string(),
                                ),
                                self.file_path.clone(),
                                span,
                            )));
                        }
                        None => {
                            let member_str = self.sym(member).to_string();
                            let module_str = self.sym(module_name).to_string();
                            return Err(Self::boxed(Diagnostic::make_error_dynamic(
                                "E421",
                                "Unknown Member in Exposing",
                                ErrorType::Compiler,
                                format!(
                                    "`{}` is not defined in module `{}`.",
                                    member_str, module_str
                                ),
                                Some(format!(
                                    "Check the public members of `{}` or remove `{}` from the exposing list.",
                                    module_str, member_str
                                )),
                                self.file_path.clone(),
                                span,
                            )));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn compile_block(&mut self, block: &Block) -> CompileResult<()> {
        // If we already have consumable counts from a parent scope (e.g.,
        // function body), don't override them with branch-local counts.
        // Branch blocks (if/else, match arms) must use the parent's counts
        // to avoid incorrectly consuming variables that are still needed
        // after the branch.
        if self.current_consumable_local_use_counts().is_some() {
            for statement in &block.statements {
                if let Some(err) = self.compile_statement_collect_error(statement) {
                    return Err(err);
                }
            }
            return Ok(());
        }

        let mut consumable_counts = HashMap::new();
        for statement in &block.statements {
            self.collect_consumable_param_uses_statement(statement, &mut consumable_counts);
        }

        self.with_consumable_local_use_counts(consumable_counts, |compiler| {
            for statement in &block.statements {
                if let Some(err) = compiler.compile_statement_collect_error(statement) {
                    return Err(err);
                }
            }
            Ok(())
        })
    }

    #[allow(clippy::vec_box)]
    fn compile_block_with_tail_mode_collect_errors(
        &mut self,
        block: &Block,
        allow_tail: bool,
        inherit_counts: bool,
    ) -> Vec<Box<Diagnostic>> {
        // Predeclare nested function names so forward references and mutual
        // recursion work inside function bodies (mirrors top-level pass 1).
        if self.scope_index > 0 {
            for stmt in &block.statements {
                if let Statement::Function { name, span, .. } = stmt {
                    let should_predeclare = if self.symbol_table.exists_in_current_scope(*name) {
                        self.symbol_table
                            .resolve(*name)
                            .is_some_and(|binding| binding.symbol_scope == SymbolScope::Function)
                    } else {
                        true
                    };
                    if should_predeclare {
                        self.symbol_table.define(*name, *span);
                    }
                }
            }
        }

        // The same planner Core lowering uses, so both backends group by
        // reference rather than by adjacency and cannot disagree. A run scan
        // lived here too, and left a mutually recursive pair separated by a
        // `let` compiled as two independent bindings — see
        // KI-087.
        //
        // The plan is walked in **its** order, not the statement slice's. A
        // definition's dependencies have to be bound before the closure that
        // captures them is built, and a source-order walk binds `fn a` calling
        // a later `fn b` against b's uninitialised slot.
        let plan = crate::binding_groups::plan_block(&block.statements);

        let len = block.statements.len();
        let mut errors = Vec::new();
        let consumable_counts = match self.current_consumable_local_use_counts() {
            Some(parent) if inherit_counts => parent.clone(),
            _ => {
                let mut counts = HashMap::new();
                for statement in &block.statements {
                    self.collect_consumable_param_uses_statement(statement, &mut counts);
                }
                counts
            }
        };

        self.with_consumable_local_use_counts(consumable_counts, |compiler| {
            for item in &plan {
                // A multi-member group is one recursive binding; a group of one
                // is an ordinary statement compiled where the plan puts it.
                let (i, statement) = match item {
                    crate::binding_groups::PlanItem::Group { members } if members.len() > 1 => {
                        let members: Vec<&Statement> =
                            members.iter().map(|(_, stmt)| *stmt).collect();
                        if let Err(err) = compiler.compile_mutual_rec_group(&members) {
                            errors.push(err);
                        }
                        continue;
                    }
                    crate::binding_groups::PlanItem::Group { members } => members[0],
                    crate::binding_groups::PlanItem::Other(index, stmt) => (*index, *stmt),
                };

                // Tail position is a property of the *source* last statement —
                // the block's value — not of whatever the plan emits last.
                let is_last = i == len - 1;
                let tail_eligible = matches!(
                    statement,
                    Statement::Expression { has_semicolon: false, .. } | Statement::Return { .. }
                );

                let result = if allow_tail && is_last && tail_eligible {
                    compiler
                        .with_tail_position(true, |compiler| compiler.compile_statement(statement))
                } else if is_last && tail_eligible {
                    match statement {
                        Statement::Expression { expression, has_semicolon: false, .. } => compiler
                            .with_tail_position(false, |compiler| {
                                compiler.emit_statement_site(statement);
                                compiler.compile_expression(expression)
                            }),
                        _ => compiler.with_tail_position(false, |compiler| {
                            compiler.compile_statement(statement)
                        }),
                    }
                } else {
                    compiler
                        .with_tail_position(false, |compiler| compiler.compile_statement(statement))
                };

                if let Err(err) = result {
                    errors.push(err);
                }
            }
        });

        errors
    }

    /// Compile a block with tail position awareness for the last statement
    pub(super) fn compile_block_with_tail(&mut self, block: &Block) -> CompileResult<()> {
        self.compile_block_with_tail_mode(block, true, false)
    }

    /// Compile a block using the tail-aware block machinery, optionally
    /// suppressing tail position for the final statement.
    ///
    /// With `inherit_counts`, the block keeps the enclosing scope's use
    /// counts rather than counting its own statements, so a read in it is a
    /// move only when nothing after the block reads the variable again.
    pub(super) fn compile_block_with_tail_mode(
        &mut self,
        block: &Block,
        allow_tail: bool,
        inherit_counts: bool,
    ) -> CompileResult<()> {
        let mut errors = self
            .compile_block_with_tail_mode_collect_errors(block, allow_tail, inherit_counts)
            .into_iter();
        if let Some(first) = errors.next() {
            for err in errors {
                let mut diag = *err;
                if diag.phase().is_none() {
                    diag.set_phase(DiagnosticPhase::TypeCheck);
                }
                self.errors.push(diag);
            }
            return Err(first);
        }

        Ok(())
    }

    pub(super) fn block_has_value_tail(&self, block: &Block) -> bool {
        matches!(block.statements.last(), Some(Statement::Expression { has_semicolon: false, .. }))
    }

    /// Compile a top-level statement's value expression, wrapping it in a
    /// synthetic frame (an inline zero-arg closure) when — and only when — at
    /// file scope and the expression would otherwise allocate a transient binding
    /// in the global namespace (a top-level `match` and the like). Everywhere
    /// else this is just [`compile_expression`](Self::compile_expression), so
    /// ordinary top-level code and nested scopes are untouched.
    pub(super) fn compile_top_level_value(&mut self, value: &Expression) -> CompileResult<()> {
        if self.scope_index == 0 && expression_needs_top_level_frame(value) {
            self.compile_expression_in_synthetic_frame(value)
        } else {
            self.compile_expression(value)
        }
    }
}

/// Whether compiling `expr` at file/top-level scope (scope_index 0) would
/// introduce a transient binding — a `match` scrutinee temp + arm bindings, or a
/// binding-bearing `do` block — that must live in a frame rather than the global
/// namespace. Used by [`Compiler::compile_top_level_value`] to decide whether to
/// wrap the value in a synthetic frame (see
/// [`Compiler::compile_expression_in_synthetic_frame`]).
///
/// Recurses through operand-bearing expressions so a nested `match` (e.g.
/// `("x", match …)`) still triggers, but stops at `Function` literals: a lambda
/// body already compiles in its own frame, so a `match` inside it is fine.
pub(super) fn expression_needs_top_level_frame(expr: &Expression) -> bool {
    match expr {
        // Binding-introducers.
        Expression::Match { .. } => true,
        Expression::DoBlock { block, .. } => block_needs_top_level_frame(block),

        // Operand-bearing: recurse.
        Expression::Prefix { right, .. } => expression_needs_top_level_frame(right),
        Expression::Infix { left, right, .. } => {
            expression_needs_top_level_frame(left) || expression_needs_top_level_frame(right)
        }
        Expression::If { condition, consequence, alternative, .. } => {
            expression_needs_top_level_frame(condition)
                || block_needs_top_level_frame(consequence)
                || alternative.as_ref().is_some_and(block_needs_top_level_frame)
        }
        Expression::Call { function, arguments, .. } => {
            expression_needs_top_level_frame(function)
                || arguments.iter().any(expression_needs_top_level_frame)
        }
        Expression::ListLiteral { elements, .. }
        | Expression::ArrayLiteral { elements, .. }
        | Expression::TupleLiteral { elements, .. } => {
            elements.iter().any(expression_needs_top_level_frame)
        }
        Expression::Index { left, index, .. } => {
            expression_needs_top_level_frame(left) || expression_needs_top_level_frame(index)
        }
        Expression::Hash { pairs, .. } => pairs.iter().any(|(k, v)| {
            expression_needs_top_level_frame(k) || expression_needs_top_level_frame(v)
        }),
        Expression::MemberAccess { object, .. } | Expression::TupleFieldAccess { object, .. } => {
            expression_needs_top_level_frame(object)
        }
        Expression::Some { value, .. }
        | Expression::Left { value, .. }
        | Expression::Right { value, .. } => expression_needs_top_level_frame(value),
        Expression::Cons { head, tail, .. } => {
            expression_needs_top_level_frame(head) || expression_needs_top_level_frame(tail)
        }
        Expression::Perform { args, .. } => args.iter().any(expression_needs_top_level_frame),
        Expression::Handle { expr, parameter, arms, .. } => {
            expression_needs_top_level_frame(expr)
                || parameter.as_ref().is_some_and(|p| expression_needs_top_level_frame(p))
                || arms.iter().any(|arm| expression_needs_top_level_frame(&arm.body))
        }
        Expression::Sealing { expr, .. } => expression_needs_top_level_frame(expr),
        Expression::InterpolatedString { parts, .. } => parts.iter().any(|part| match part {
            StringPart::Interpolation(e) => expression_needs_top_level_frame(e),
            StringPart::Literal(_) => false,
        }),
        // Desugared away before codegen (proposal 0152), but handled defensively.
        Expression::NamedConstructor { fields, .. } => {
            fields.iter().filter_map(|f| f.value.as_deref()).any(expression_needs_top_level_frame)
        }
        Expression::Spread { base, overrides, .. } => {
            expression_needs_top_level_frame(base)
                || overrides
                    .iter()
                    .filter_map(|f| f.value.as_deref())
                    .any(expression_needs_top_level_frame)
        }

        // Stop: lambda bodies compile in their own frame; leaves introduce nothing.
        Expression::Function { .. }
        | Expression::Identifier { .. }
        | Expression::Integer { .. }
        | Expression::Float { .. }
        | Expression::String { .. }
        | Expression::Boolean { .. }
        | Expression::EmptyList { .. }
        | Expression::None { .. } => false,
    }
}

/// Whether a `do`/block needs a top-level frame: it binds a name (a `let` /
/// destructure that would otherwise leak into the global namespace or allocate a
/// global temp) or any statement expression itself needs one.
fn block_needs_top_level_frame(block: &Block) -> bool {
    block.statements.iter().any(|stmt| match stmt {
        Statement::Let { .. } | Statement::LetDestructure { .. } => true,
        Statement::Expression { expression, .. } => expression_needs_top_level_frame(expression),
        Statement::Return { value: Some(value), .. } | Statement::Assign { value, .. } => {
            expression_needs_top_level_frame(value)
        }
        _ => false,
    })
}

/// Collects every call of the form `name(args)` in a function body.
///
/// A plain [`Visitor`] rather than a hand-rolled match: the walker
/// destructures every expression variant exhaustively, so a new one is a
/// compile error here rather than a call this check silently stops seeing.
struct CallCollector<'a, 'ast> {
    calls: &'a mut Vec<(
        crate::syntax::Identifier,
        &'ast [Expression],
        crate::syntax::expression::ExprId,
        Span,
    )>,
}

impl<'ast> crate::ast::visit::Visitor<'ast> for CallCollector<'_, 'ast> {
    fn visit_expr(&mut self, expr: &'ast Expression) {
        if let Expression::Call { function, arguments, id, span } = expr
            && let Expression::Identifier { name, .. } = function.as_ref()
        {
            self.calls.push((*name, arguments.as_slice(), *id, *span));
        }
        crate::ast::visit::walk_expr(self, expr);
    }
}
