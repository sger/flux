use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use super::suggestions::suggest_effect_name;
use crate::{
    ast::{free_vars::collect_free_vars_in_function_body, type_infer::display_infer_type},
    bytecode::{
        debug_info::FunctionDebugInfo,
        op_code::{MAX_SHORT_LOCAL, OpCode, make},
    },
    compiler::{
        Compiler,
        binding::Binding,
        contracts::{ContractLoweringIssue, FnContract, convert_type_expr_checked},
        effect_rows::{EffectRow, RowConstraint, RowConstraintViolation, solve_row_constraints},
        hm_expr_typer::HmExprTypeResult,
        symbol_scope::SymbolScope,
    },
    core::CorePrimOp,
    diagnostics::{
        CONSTRUCTOR_ARITY_MISMATCH, DUPLICATE_PARAMETER, Diagnostic, DiagnosticBuilder,
        DiagnosticCategory, ICE_SYMBOL_SCOPE_PATTERN, ICE_TEMP_SYMBOL_LEFT_BINDING,
        ICE_TEMP_SYMBOL_LEFT_PATTERN, ICE_TEMP_SYMBOL_MATCH, ICE_TEMP_SYMBOL_RIGHT_BINDING,
        ICE_TEMP_SYMBOL_RIGHT_PATTERN, ICE_TEMP_SYMBOL_SOME_BINDING, ICE_TEMP_SYMBOL_SOME_PATTERN,
        LEGACY_LIST_TAIL_NONE, MODULE_NOT_IMPORTED, PRIVATE_MEMBER, UNKNOWN_CONSTRUCTOR,
        UNKNOWN_INFIX_OPERATOR, UNKNOWN_MODULE_MEMBER, UNKNOWN_PREFIX_OPERATOR,
        compiler_errors::{
            call_arg_type_mismatch, constructor_pattern_arity_mismatch,
            cross_module_constructor_access_error, cross_module_constructor_access_warning,
            too_many_fields, type_unification_error, wrong_argument_count,
        },
        diagnostic_for, dynamic_explained_diagnostic,
        position::{Position, Span},
        quality::{EffectConstraintOrigin, with_effect_constraint_origin},
        types::ErrorType,
    },
    runtime::{
        compiled_function::CompiledFunction, function_contract::FunctionContract,
        handler_descriptor::HandlerDescriptor, perform_descriptor::PerformDescriptor,
        runtime_type::RuntimeType, value::Value,
    },
    syntax::{
        block::Block,
        effect_expr::EffectExpr,
        expression::{ExprId, Expression, HandleArm, MatchArm, Pattern, StringPart},
        module_graph::is_valid_module_name,
        statement::Statement,
        symbol::Symbol,
        type_expr::TypeExpr,
    },
    types::{
        infer_type::InferType, type_constructor::TypeConstructor, type_env::TypeEnv,
        type_subst::TypeSubst, unify::unify,
    },
};

type CompileResult<T> = Result<T, Box<Diagnostic>>;

#[derive(Debug, Clone, Copy)]
struct ConditionalJump {
    position: usize,
    leaves_condition_on_jump: bool,
    /// For 2-operand jumps (e.g. `OpIsAdtJump`): the first operand that must be
    /// preserved when patching the jump target. `None` for single-operand jumps.
    first_operand: Option<usize>,
}

impl Compiler {
    fn collect_consumable_captured_uses(
        &mut self,
        free_vars: impl IntoIterator<Item = Symbol>,
        counts: &mut HashMap<Symbol, usize>,
    ) {
        for name in free_vars {
            if let Some(symbol) = self.symbol_table.resolve(name)
                && self.is_consumable_local(&symbol)
            {
                *counts.entry(name).or_insert(0) += 1;
            }
        }
    }

    /// Patch a conditional jump's target, handling single-, two-, and three-operand jump opcodes.
    fn patch_cond_jump(&mut self, jump: &ConditionalJump, target: usize) {
        let op = OpCode::from(self.current_instructions()[jump.position]);
        if op == OpCode::OpIsAdtJumpLocal {
            // 3-operand instruction: [local_idx: u8, const_idx: u16, jump_offset: u16].
            // Read local_idx and const_idx from the already-emitted bytes, then rewrite
            // all 6 bytes in-place with the patched jump target.
            let local_idx = self.current_instructions()[jump.position + 1] as usize;
            let const_hi = self.current_instructions()[jump.position + 2] as usize;
            let const_lo = self.current_instructions()[jump.position + 3] as usize;
            let const_idx = (const_hi << 8) | const_lo;
            self.replace_instruction(jump.position, make(op, &[local_idx, const_idx, target]));
            return;
        }
        match jump.first_operand {
            None => self.change_operand(jump.position, target),
            Some(first) => {
                self.replace_instruction(jump.position, make(op, &[first, target]));
            }
        }
    }

    /// Returns `true` if this Constructor pattern qualifies for the fast
    /// `OpIsAdtJump` + `OpAdtFields2` path: all fields are simple
    /// (Identifier or Wildcard) and arity is 0, 1, or 2.
    fn is_simple_adt_pattern(fields: &[Pattern]) -> bool {
        fields.len() <= 2
            && fields
                .iter()
                .all(|f| matches!(f, Pattern::Identifier { .. } | Pattern::Wildcard { .. }))
    }

    /// Fast path for `Pattern::Constructor` arms where all fields are
    /// Identifier or Wildcard and arity ≤ 2.
    ///
    /// Emits:
    /// - `load_symbol(scrutinee)` (one Rc clone)
    /// - `OpIsAdtJump const_idx <placeholder>` — peeks at constructor, jumps
    ///   on mismatch leaving the ADT on the stack.  Falls through on match
    ///   with the ADT still on the stack.
    /// - Field extraction from the on-stack ADT (no further loads):
    ///   - arity 0: `OpPop` (clean up the ADT)
    ///   - arity 1: `OpAdtField 0` (pops ADT, pushes field)
    ///   - arity 2: `OpAdtFields2` (pops ADT, pushes field0 then field1)
    /// - Identifier bindings: `define(name)` + `OpSetLocal` for each non-wildcard field.
    ///
    /// Returns the `ConditionalJump` that must be patched to the next arm.
    fn compile_adt_arm_simple(
        &mut self,
        name: &crate::syntax::symbol::Symbol,
        fields: &[Pattern],
        pattern_span: Span,
        scrutinee: &Binding,
    ) -> CompileResult<ConditionalJump> {
        // Validate constructor exists and arity matches (same as compile_pattern_check).
        let constructor_name = self.interner.resolve(*name).to_string();
        if let Some(info) = self.lookup_constructor_resolved(*name)
            && fields.len() != info.arity
        {
            return Err(Self::boxed(
                constructor_pattern_arity_mismatch(
                    pattern_span,
                    &constructor_name,
                    info.arity,
                    fields.len(),
                )
                .with_file(self.file_path.clone()),
            ));
        }
        // If the constructor is unknown, compile_pattern_check will produce the
        // proper diagnostic.  The caller guarantees this path is only taken for
        // constructors whose arity equals `fields.len()` (checked via
        // `is_known_simple_adt_arm` before this call).

        let const_idx = self.add_constant(Value::String(Rc::new(constructor_name.clone())));

        self.load_symbol(scrutinee);
        let jump_pos = self.emit(OpCode::OpIsAdtJump, &[const_idx, 9999]);

        match fields.len() {
            0 => {
                // ADT (AdtUnit) is on stack after a successful match; pop it.
                self.emit(OpCode::OpPop, &[]);
            }
            1 => {
                // ADT is on stack; extract field 0 with the existing opcode.
                self.emit(OpCode::OpAdtField, &[0]);
                if let Pattern::Identifier { name: field_name, span } = &fields[0] {
                    let sym = self.symbol_table.define(*field_name, *span);
                    match sym.symbol_scope {
                        SymbolScope::Local => {
                            self.emit(OpCode::OpSetLocal, &[sym.index]);
                        }
                        SymbolScope::Global => {
                            self.emit(OpCode::OpSetGlobal, &[sym.index]);
                        }
                        _ => {}
                    }
                } else {
                    // Wildcard: field is on stack but unused; discard it.
                    self.emit(OpCode::OpPop, &[]);
                }
            }
            2 => {
                // ADT is on stack; extract both fields atomically.
                self.emit(OpCode::OpAdtFields2, &[]);
                // Stack after: [..., field0, field1]  (field1 on top)
                // Bind field1 first (top of stack), then field0.
                for field_pat in fields.iter().rev() {
                    if let Pattern::Identifier { name: field_name, span } = field_pat {
                        let sym = self.symbol_table.define(*field_name, *span);
                        match sym.symbol_scope {
                            SymbolScope::Local => {
                                self.emit(OpCode::OpSetLocal, &[sym.index]);
                            }
                            SymbolScope::Global => {
                                self.emit(OpCode::OpSetGlobal, &[sym.index]);
                            }
                            _ => {}
                        }
                    } else {
                        // Wildcard: discard the field.
                        self.emit(OpCode::OpPop, &[]);
                    }
                }
            }
            _ => unreachable!("compile_adt_arm_simple: arity > 2 should not be called"),
        }

        Ok(ConditionalJump {
            position: jump_pos,
            // ADT clone is on the stack when jumping → needs OpPop at the next arm.
            leaves_condition_on_jump: true,
            first_operand: Some(const_idx),
        })
    }

    /// Variant of `compile_adt_arm_simple` for when the scrutinee is a consumable local variable.
    ///
    /// Emits `OpIsAdtJumpLocal` (peeks at the local slot without cloning) followed by
    /// `OpConsumeLocal` (moves the value to the stack with `Rc` strong_count == 1). This
    /// allows `Rc::try_unwrap` in `OpAdtFields2` / `OpAdtField` to succeed, eliminating
    /// the clone-then-drop cycle that `OpGetLocal` + `OpAdtFields2` would otherwise produce.
    ///
    /// Unlike `compile_adt_arm_simple`, the returned `ConditionalJump` has
    /// `leaves_condition_on_jump: false` — no value is left on the stack when the jump is
    /// taken, so the next arm needs no `OpPop` prefix.
    fn compile_adt_arm_simple_local(
        &mut self,
        name: &crate::syntax::symbol::Symbol,
        fields: &[Pattern],
        pattern_span: Span,
        local_idx: usize,
    ) -> CompileResult<ConditionalJump> {
        let constructor_name = self.interner.resolve(*name).to_string();
        if let Some(info) = self.lookup_constructor_resolved(*name)
            && fields.len() != info.arity
        {
            return Err(Self::boxed(
                constructor_pattern_arity_mismatch(
                    pattern_span,
                    &constructor_name,
                    info.arity,
                    fields.len(),
                )
                .with_file(self.file_path.clone()),
            ));
        }

        let const_idx = self.add_constant(Value::String(Rc::new(constructor_name.clone())));

        // Peek at the local slot without cloning (no stack push).
        // On match: fall through; on mismatch: jump (local unchanged, nothing on stack).
        let jump_pos = self.emit(OpCode::OpIsAdtJumpLocal, &[local_idx, const_idx, 9999]);

        // Move the matched value from the local slot onto the stack.
        // After this, local[local_idx] == Uninit and Rc strong_count == 1.
        self.emit_consume_local(local_idx);

        match fields.len() {
            0 => {
                // AdtUnit on stack; pop it.
                self.emit(OpCode::OpPop, &[]);
            }
            1 => {
                self.emit(OpCode::OpAdtField, &[0]);
                if let Pattern::Identifier { name: field_name, span } = &fields[0] {
                    let sym = self.symbol_table.define(*field_name, *span);
                    match sym.symbol_scope {
                        SymbolScope::Local => {
                            self.emit(OpCode::OpSetLocal, &[sym.index]);
                        }
                        SymbolScope::Global => {
                            self.emit(OpCode::OpSetGlobal, &[sym.index]);
                        }
                        _ => {}
                    }
                } else {
                    self.emit(OpCode::OpPop, &[]);
                }
            }
            2 => {
                // Rc strong_count == 1 here → Rc::try_unwrap succeeds → zero field clones.
                self.emit(OpCode::OpAdtFields2, &[]);
                for field_pat in fields.iter().rev() {
                    if let Pattern::Identifier { name: field_name, span } = field_pat {
                        let sym = self.symbol_table.define(*field_name, *span);
                        match sym.symbol_scope {
                            SymbolScope::Local => {
                                self.emit(OpCode::OpSetLocal, &[sym.index]);
                            }
                            SymbolScope::Global => {
                                self.emit(OpCode::OpSetGlobal, &[sym.index]);
                            }
                            _ => {}
                        }
                    } else {
                        self.emit(OpCode::OpPop, &[]);
                    }
                }
            }
            _ => unreachable!("compile_adt_arm_simple_local: arity > 2 should not be called"),
        }

        Ok(ConditionalJump {
            position: jump_pos,
            // Nothing is left on the stack when jumping → no OpPop needed at the next arm.
            leaves_condition_on_jump: false,
            first_operand: None,
        })
    }

    /// Returns `true` if every arm in `arms` satisfies the simple ADT fast-path conditions:
    /// no guard, `Constructor` pattern, arity ≤ 2, all-identifier/wildcard fields, known ADT.
    fn all_arms_simple_adt(&mut self, arms: &[MatchArm]) -> bool {
        for arm in arms {
            if arm.guard.is_some() {
                return false;
            }
            let Pattern::Constructor { name, fields, .. } = &arm.pattern else {
                return false;
            };
            if !Self::is_simple_adt_pattern(fields) {
                return false;
            }
            if self
                .adt_registry
                .lookup_constructor(*name)
                .is_none_or(|info| info.arity != fields.len())
            {
                return false;
            }
        }
        true
    }

    /// If `scrutinee` is a simple identifier that refers to a consumable local variable
    /// used exactly once in the enclosing function body, returns its local slot index.
    /// Otherwise returns `None`.
    ///
    /// When `Some(idx)` is returned it is safe to replace the temp-variable pattern with
    /// `OpIsAdtJumpLocal(idx, …)` + `OpConsumeLocal(idx)`, keeping `Rc` strong_count == 1
    /// at the point of field extraction.
    fn scrutinee_as_simple_consumable_local(&mut self, scrutinee: &Expression) -> Option<usize> {
        let Expression::Identifier { name, .. } = scrutinee else {
            return None;
        };
        let name = *name;
        let symbol = self.resolve_visible_symbol(name)?;
        if !self.is_consumable_local(&symbol) {
            return None;
        }
        let counts = self.current_consumable_local_use_counts()?.clone();
        if counts.get(&name) != Some(&1) {
            return None;
        }
        Some(symbol.index)
    }

    fn emit_conditional_jump_not_truthy_for_compiled_comparison(
        &mut self,
        comparison_op: OpCode,
    ) -> ConditionalJump {
        ConditionalJump {
            position: self.emit_jump_not_truthy_comparison(comparison_op),
            leaves_condition_on_jump: false,
            first_operand: None,
        }
    }

    fn compile_jump_not_truthy_condition(
        &mut self,
        condition: &Expression,
    ) -> CompileResult<ConditionalJump> {
        if let Expression::Infix { left, operator, right, .. } = condition {
            let comparison_op = match operator.as_str() {
                "==" => Some(OpCode::OpEqual),
                "!=" => Some(OpCode::OpNotEqual),
                ">" => Some(OpCode::OpGreaterThan),
                ">=" => Some(OpCode::OpGreaterThanOrEqual),
                "<=" => Some(OpCode::OpLessThanOrEqual),
                "<" => Some(OpCode::OpGreaterThan),
                _ => None,
            };

            if let Some(comparison_op) = comparison_op {
                if operator == "<" {
                    self.compile_non_tail_expression(right)?;
                    self.compile_non_tail_expression(left)?;
                } else {
                    self.compile_non_tail_expression(left)?;
                    self.compile_non_tail_expression(right)?;
                }
                return Ok(
                    self.emit_conditional_jump_not_truthy_for_compiled_comparison(comparison_op)
                );
            }
        }

        self.compile_non_tail_expression(condition)?;
        Ok(ConditionalJump {
            position: self.emit(OpCode::OpJumpNotTruthy, &[9999]),
            leaves_condition_on_jump: true,
            first_operand: None,
        })
    }

    fn effect_constraint_origin(
        &self,
        function: &Expression,
        expected_row: Option<String>,
    ) -> EffectConstraintOrigin {
        let call_name = self.call_function_name(function);
        let mut origin = EffectConstraintOrigin::new(
            function.span(),
            format!("this call to `{call_name}` creates the effect obligation"),
            format!("constraint source: effect-row checking for `{call_name}`"),
        );
        if let Some(expected_row) = expected_row {
            origin = origin.with_expected_row(expected_row);
        }
        origin
    }

    fn effect_operation_function_parts(
        &mut self,
        effect: Symbol,
        op: Symbol,
        span: Span,
        context: &str,
    ) -> CompileResult<(Vec<InferType>, InferType)> {
        let Some(signature) = self.effect_op_signature(effect, op).cloned() else {
            let effect_name = self.sym(effect).to_string();
            let op_name = self.sym(op).to_string();
            return Err(Self::boxed(
                Diagnostic::make_error_dynamic(
                    "E404",
                    "UNKNOWN EFFECT OPERATION",
                    ErrorType::Compiler,
                    format!("Effect `{}` has no declared operation `{}`.", effect_name, op_name),
                    Some("Add the operation to the effect declaration or rename it.".to_string()),
                    self.file_path.clone(),
                    span,
                )
                .with_primary_label(span, "unknown operation in effect declaration lookup"),
            ));
        };

        let (ty, _mapping, _constraints) = signature.instantiate(&mut self.type_env.counter);
        let InferType::Fun(params, ret, _effects) = ty else {
            return Err(Self::boxed(
                Diagnostic::make_error_dynamic(
                    "E300",
                    "TYPE UNIFICATION ERROR",
                    ErrorType::Compiler,
                    format!(
                        "Effect operation `{}` in `{}` must use a function type declaration for {}.",
                        self.sym(op),
                        self.sym(effect),
                        context
                    ),
                    Some("Declare operations as function types (for example `op: A -> B`).".to_string()),
                    self.file_path.clone(),
                    span,
                )
                .with_primary_label(span, "invalid effect operation signature"),
            ));
        };

        Ok((params, *ret))
    }

    pub(super) fn compile_expression(&mut self, expression: &Expression) -> CompileResult<()> {
        if self.debug_tables_enabled() {
            return self.compile_expression_tracking_pipes(expression);
        }
        self.compile_expression_untracked(expression)
    }

    pub(super) fn compile_expression_untracked(
        &mut self,
        expression: &Expression,
    ) -> CompileResult<()> {
        if let Some(function) = self.constrained_fn_as_value(expression) {
            return self.compile_expression(&function);
        }
        let previous_span = self.current_span;
        self.current_span = Some(expression.span());
        match expression {
            Expression::Integer { value, .. } => {
                let idx = self.add_constant(Value::Integer(*value));
                self.emit_constant_index(idx);
            }
            Expression::Float { value, .. } => {
                let idx = self.add_constant(Value::Float(*value));
                self.emit_constant_index(idx);
            }
            Expression::String { value, .. } => {
                let idx = self.add_constant(Value::String(value.clone().into()));
                self.emit_constant_index(idx);
            }
            Expression::InterpolatedString { parts, .. } => {
                self.compile_interpolated_string(parts)?;
            }
            Expression::Boolean { value, .. } => {
                if *value {
                    self.emit(OpCode::OpTrue, &[]);
                } else {
                    self.emit(OpCode::OpFalse, &[]);
                }
            }
            Expression::Identifier { name, span, id } => {
                let name = *name;
                // Local/lexically visible bindings must shadow names imported
                // via `import M exposing (..)`.
                //
                // A generated class-method dispatch stub is the exception. It
                // is a global fallback that panics, defined by whichever
                // module happened to bring the class into scope, so a member
                // of the enclosing module with the same name is the real
                // definition and has to win — `Flume.Resolve.Version.compare`
                // over `Ord`'s `compare`. Locals still shadow both, which is
                // why this is restricted to a global.
                let stub_shadows_module_member = self
                    .resolve_visible_symbol(name)
                    .is_some_and(|symbol| symbol.symbol_scope == SymbolScope::Global)
                    && self.generated_dispatch_stub_names.contains(&name)
                    && self.current_module_member(name).is_some();
                if let Some(symbol) = self.resolve_visible_symbol(name)
                    && !stub_shadows_module_member
                {
                    if !self.try_emit_consumed_local(name) && !self.try_emit_last_use(&symbol, *id)
                    {
                        self.load_symbol(&symbol);
                    }
                } else if let Some(member) = self.current_module_member(name) {
                    // A sibling member of the enclosing module. Stored under the
                    // qualified key, so the bare lookup above misses it — without
                    // this it would fall through to `exposed_bindings` and load the
                    // prelude's binding of the same name instead of the local one.
                    self.load_symbol(&member);
                } else if let Some(&qualified) = self.exposed_bindings.get(&name) {
                    // Unqualified access to an exposed module member.
                    if let Some(symbol) = self.resolve_visible_symbol(qualified) {
                        self.load_symbol(&symbol);
                    } else if let Some(info) = self.lookup_constructor_resolved(name) {
                        // Zero-arg ADT constructor exposed via `import M exposing (..)`
                        // (e.g. `Canceled`, `TimedOut`). Non-zero-arg constructors used as
                        // values flow through Application/Constructor expression compile.
                        if info.arity == 0 {
                            let constructor_name = self.interner.resolve(name).to_string();
                            let const_idx =
                                self.add_constant(Value::String(Rc::new(constructor_name.clone())));
                            self.emit(OpCode::OpMakeAdt, &[const_idx, 0]);
                        } else {
                            let name_str = self.interner.resolve(name).to_string();
                            return Err(Self::boxed(
                                diagnostic_for(&CONSTRUCTOR_ARITY_MISMATCH)
                                    .with_span(*span)
                                    .with_message(format!(
                                        "Constructor `{}` expects {} argument(s) but got 0.",
                                        name_str, info.arity
                                    )),
                            ));
                        }
                    } else {
                        let name_str = self.sym(name).to_string();
                        if crate::ast::type_infer::is_hole_name(&name_str) {
                            // A typed hole (`_` / `_name`) is already reported by HM
                            // inference as E469; emit a placeholder so codegen does
                            // not *also* report E004. The compile still fails on the
                            // E469 error, so this value is never executed.
                            self.emit_constant_value(Value::Integer(0));
                        } else {
                            return Err(Self::boxed(
                                self.make_undefined_variable_error(&name_str, *span),
                            ));
                        }
                    }
                } else if let Some(prefix) = self.current_module_prefix {
                    let qualified = self.interner.intern_join(prefix, name);
                    if let Some(symbol) = self.resolve_visible_symbol(qualified) {
                        if !self.try_emit_consumed_local(qualified) {
                            self.load_symbol(&symbol);
                        }
                    } else if let Some(constant_value) = self.module_constants.get(&qualified) {
                        // Module constant - inline the value
                        self.emit_constant_value(constant_value.clone());
                    } else if let Some(info) = self.lookup_constructor_resolved(name) {
                        // Zero-arg ADT constructor used inside a module (e.g. `Dot`, `Leaf`)
                        if info.arity != 0 {
                            let name_str = self.interner.resolve(name).to_string();
                            return Err(Self::boxed(
                                diagnostic_for(&CONSTRUCTOR_ARITY_MISMATCH)
                                    .with_span(*span)
                                    .with_message(format!(
                                        "Constructor `{}` expects {} argument(s) but got 0.",
                                        name_str, info.arity
                                    )),
                            ));
                        }

                        let constructor_name = self.interner.resolve(name).to_string();
                        let const_idx =
                            self.add_constant(Value::String(Rc::new(constructor_name.clone())));
                        self.emit(OpCode::OpMakeAdt, &[const_idx, 0]);
                    } else {
                        if let Some((member_name, qualifier)) =
                            self.module_constructor_boundary_from_qualified_identifier(name)
                        {
                            if self.strict_mode {
                                return Err(Self::boxed(
                                    cross_module_constructor_access_error(
                                        *span,
                                        member_name.as_str(),
                                        qualifier.as_str(),
                                    )
                                    .with_file(self.file_path.clone()),
                                ));
                            }
                            self.warnings.push(
                                cross_module_constructor_access_warning(
                                    *span,
                                    member_name.as_str(),
                                    qualifier.as_str(),
                                )
                                .with_file(self.file_path.clone()),
                            );
                        }
                        let name_str = self.sym(name).to_string();
                        if crate::ast::type_infer::is_hole_name(&name_str) {
                            // A typed hole (`_` / `_name`) is already reported by HM
                            // inference as E469; emit a placeholder so codegen does
                            // not *also* report E004. The compile still fails on the
                            // E469 error, so this value is never executed.
                            self.emit_constant_value(Value::Integer(0));
                        } else {
                            return Err(Self::boxed(
                                self.make_undefined_variable_error(&name_str, *span),
                            ));
                        }
                    }
                } else if let Some(info) = self.lookup_constructor_resolved(name) {
                    // Zero-arg ADT constructor used as a value (e.g. `Point`, `None_`)
                    if info.arity != 0 {
                        let name_str = self.interner.resolve(name).to_string();
                        return Err(Self::boxed(
                            diagnostic_for(&CONSTRUCTOR_ARITY_MISMATCH)
                                .with_span(*span)
                                .with_message(format!(
                                    "Constructor `{}` expects {} argument(s) but got 0.",
                                    name_str, info.arity
                                )),
                        ));
                    }
                    let constructor_name = self.interner.resolve(name).to_string();
                    let const_idx =
                        self.add_constant(Value::String(Rc::new(constructor_name.clone())));
                    self.emit(OpCode::OpMakeAdt, &[const_idx, 0]);
                } else {
                    if let Some((member_name, qualifier)) =
                        self.module_constructor_boundary_from_qualified_identifier(name)
                    {
                        if self.strict_mode {
                            return Err(Self::boxed(
                                cross_module_constructor_access_error(
                                    *span,
                                    member_name.as_str(),
                                    qualifier.as_str(),
                                )
                                .with_file(self.file_path.clone()),
                            ));
                        }
                        self.warnings.push(
                            cross_module_constructor_access_warning(
                                *span,
                                member_name.as_str(),
                                qualifier.as_str(),
                            )
                            .with_file(self.file_path.clone()),
                        );
                    }
                    let name_str = self.sym(name).to_string();
                    if crate::ast::type_infer::is_hole_name(&name_str) {
                        // A typed hole (`_` / `_name`) is already reported by HM
                        // inference as E469; emit a placeholder so codegen does not
                        // *also* report E004. The compile still fails on the E469
                        // error, so this value is never executed.
                        self.emit_constant_value(Value::Integer(0));
                    } else {
                        return Err(Self::boxed(
                            self.make_undefined_variable_error(&name_str, *span),
                        ));
                    }
                }
            }
            Expression::Prefix { operator, right, .. } => {
                self.validate_prefix_operator_types(operator, right)?;
                self.compile_non_tail_expression(right)?;
                match operator.as_str() {
                    "!" => self.emit(OpCode::OpBang, &[]),
                    "-" => self.emit(OpCode::OpMinus, &[]),
                    _ => {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &UNKNOWN_PREFIX_OPERATOR,
                            &[operator],
                            self.file_path.clone(),
                            expression.span(),
                        )));
                    }
                };
            }
            Expression::Infix { left, operator, right, .. } => {
                self.validate_infix_operator_types(left, operator, right)?;

                if operator == "<" {
                    self.compile_non_tail_expression(right)?;
                    self.compile_non_tail_expression(left)?;
                    self.emit(OpCode::OpGreaterThan, &[]);
                    return Ok(());
                }

                if operator == "<=" {
                    self.compile_non_tail_expression(left)?;
                    self.compile_non_tail_expression(right)?;
                    self.emit(OpCode::OpLessThanOrEqual, &[]);
                    return Ok(());
                }
                // a && b: if a is falsy, result is a (short-circuit); otherwise result is b
                // OpJumpNotTruthy: peeks value, jumps if falsy (keeps value), pops if truthy
                if operator == "&&" {
                    self.compile_non_tail_expression(left)?;
                    let jump_pos = self.emit(OpCode::OpJumpNotTruthy, &[9999]);
                    self.compile_non_tail_expression(right)?;
                    self.change_operand(jump_pos, self.current_instructions().len());
                    return Ok(());
                }
                // a || b: if a is truthy, result is a (short-circuit); otherwise result is b
                // OpJumpTruthy: peeks value, jumps if truthy (keeps value), pops if falsy
                if operator == "||" {
                    self.compile_non_tail_expression(left)?;
                    let jump_pos = self.emit(OpCode::OpJumpTruthy, &[9999]);
                    self.compile_non_tail_expression(right)?;
                    self.change_operand(jump_pos, self.current_instructions().len());
                    return Ok(());
                }

                self.compile_non_tail_expression(left)?;
                self.compile_non_tail_expression(right)?;

                match operator.as_str() {
                    "+" => self.emit(OpCode::OpAdd, &[]),
                    "-" => self.emit(OpCode::OpSub, &[]),
                    "*" => self.emit(OpCode::OpMul, &[]),
                    "/" => self.emit(OpCode::OpDiv, &[]),
                    "%" => self.emit(OpCode::OpMod, &[]),
                    "==" => self.emit(OpCode::OpEqual, &[]),
                    "!=" => self.emit(OpCode::OpNotEqual, &[]),
                    ">" => self.emit(OpCode::OpGreaterThan, &[]),
                    ">=" => self.emit(OpCode::OpGreaterThanOrEqual, &[]),
                    _ => {
                        return Err(Self::boxed(
                            Diagnostic::make_error(
                                &UNKNOWN_INFIX_OPERATOR,
                                &[operator],
                                self.file_path.clone(),
                                expression.span(),
                            )
                            .with_secondary_label(left.span(), "left operand")
                            .with_secondary_label(right.span(), "right operand"),
                        ));
                    }
                };
            }
            Expression::If { condition, consequence, alternative, .. } => {
                self.compile_if_expression(condition, consequence, alternative)?;
            }
            Expression::DoBlock { block, .. } => {
                // A `do` block is part of its function: a variable read once in
                // it may be read again after it, so it is moved only if the
                // function's counts say this is its only read (KI-116). In tail
                // position nothing in the function runs after it, so its own
                // reads decide, as for an `if` branch there.
                let in_tail = self.in_tail_position;
                self.in_block_scope(|compiler| {
                    compiler.compile_block_with_tail_mode(block, in_tail, !in_tail)
                })?;
                if !self.block_has_value_tail(block) {
                    self.emit(OpCode::OpUnit, &[]);
                }
            }
            Expression::Function {
                parameters,
                parameter_types,
                return_type,
                effects,
                body,
                id,
                ..
            } => {
                self.compile_function_literal(
                    *id,
                    parameters,
                    parameter_types,
                    return_type,
                    effects,
                    body,
                )?;
            }
            Expression::ListLiteral { elements, .. } => {
                // Build cons-list: push elements forward, then EmptyList,
                // then OpCons N times (right-to-left construction).
                for element in elements {
                    self.compile_non_tail_expression(element)?;
                }
                self.emit_constant_value(Value::EmptyList);
                for _ in 0..elements.len() {
                    self.emit(OpCode::OpCons, &[]);
                }
            }
            Expression::ArrayLiteral { elements, .. } => {
                for element in elements {
                    self.compile_non_tail_expression(element)?;
                }
                self.emit_array_count(elements.len());
            }
            // @KI-229: `()` is the unit value.
            Expression::TupleLiteral { elements, .. } if elements.is_empty() => {
                self.emit(OpCode::OpUnit, &[]);
            }
            Expression::TupleLiteral { elements, .. } => {
                for element in elements {
                    self.compile_non_tail_expression(element)?;
                }
                self.emit_tuple_count(elements.len());
            }
            Expression::EmptyList { .. } => {
                self.emit_constant_value(Value::EmptyList);
            }
            Expression::Hash { pairs, .. } => {
                let mut sorted_pairs: Vec<_> = pairs.iter().collect();
                sorted_pairs.sort_by_key(|a| a.0.to_string());

                for (key, value) in sorted_pairs {
                    self.compile_non_tail_expression(key)?;
                    self.compile_non_tail_expression(value)?;
                }
                self.emit_hash_count(pairs.len() * 2);
            }
            Expression::Index { left, index, .. } => {
                self.validate_index_expression_types(left, index)?;
                if let Expression::Identifier { name, .. } = left.as_ref()
                    && let Some(binding) = self.resolve_visible_symbol(*name)
                    && binding.symbol_scope == SymbolScope::Local
                    && binding.index <= MAX_SHORT_LOCAL
                {
                    self.compile_non_tail_expression(index)?;
                    self.emit(OpCode::OpGetLocalIndex, &[binding.index]);
                } else {
                    self.compile_non_tail_expression(left)?;
                    self.compile_non_tail_expression(index)?;
                    self.emit(OpCode::OpIndex, &[]);
                }
            }
            // Note: Pipe operator (|>) is handled at parse time by transforming
            // `a |> f(b, c)` into `f(a, b, c)` - a regular Call expression.
            // No special compilation needed here.
            Expression::Call { function, arguments, id, .. } => {
                self.check_known_call_arity(expression.span(), function, arguments)?;
                self.check_static_contract_call(function, arguments)?;

                if self.try_emit_adt_constructor_call(function, arguments, expression.span())? {
                    self.current_span = previous_span;
                    return Ok(());
                }

                if self.try_emit_primop_call(function, arguments)? {
                    self.current_span = previous_span;
                    return Ok(());
                }

                // Phase 4 Step 5: compile-time class method dispatch.
                // If the callee is a class method with a known argument type,
                // compile a call to the mangled instance function directly.
                if let Expression::Identifier { name, .. } = function.as_ref()
                    && let Some(mangled) = self.try_resolve_class_method_call(*name, arguments, *id)
                    && let Some(mut resolved_args) = self.resolve_direct_class_call_dict_args_ast(
                        *name,
                        arguments,
                        *id,
                        function.span(),
                    )
                {
                    resolved_args.extend(arguments.clone());
                    let mangled_expr = Expression::Identifier {
                        name: mangled,
                        span: function.span(),
                        id: crate::syntax::expression::ExprId::UNSET,
                    };
                    let call = Expression::Call {
                        function: Box::new(mangled_expr),
                        arguments: resolved_args,
                        span: expression.span(),
                        id: crate::syntax::expression::ExprId::UNSET,
                    };
                    self.compile_non_tail_expression(&call)?;
                    self.current_span = previous_span;
                    return Ok(());
                }

                // Proposal 0151: module-qualified class
                // method dispatch. `Module.method(...)` where `Module` resolves
                // to a module and `method` is a class method should lower to
                // the same ClassId-derived `__tc_*` call as the bare-name form.
                if let Expression::MemberAccess { object, member, .. } = function.as_ref()
                    && let Some(module_name) = self.resolve_module_name_from_expr(object)
                    && let Expression::Identifier { .. } = object.as_ref()
                    && let Some(class_id) = self.class_env.resolve_qualified_method_class_id(
                        module_name,
                        *member,
                        &self.interner,
                    )
                    && let Some(mangled) =
                        self.try_resolve_class_method_call_for_id(class_id, *member, arguments, *id)
                    && let Some(mut resolved_args) = self
                        .resolve_direct_class_call_dict_args_ast_for_id(
                            class_id,
                            *member,
                            arguments,
                            *id,
                            function.span(),
                        )
                {
                    resolved_args.extend(arguments.clone());
                    let mangled_expr = Expression::Identifier {
                        name: mangled,
                        span: function.span(),
                        id: crate::syntax::expression::ExprId::UNSET,
                    };
                    let call = Expression::Call {
                        function: Box::new(mangled_expr),
                        arguments: resolved_args,
                        span: expression.span(),
                        id: crate::syntax::expression::ExprId::UNSET,
                    };
                    self.compile_non_tail_expression(&call)?;
                    self.current_span = previous_span;
                    return Ok(());
                }

                if let Expression::Identifier { name, span, .. } = function.as_ref()
                    && let Some(dict_call) = self.try_build_dict_class_method_call(
                        *name,
                        *span,
                        arguments,
                        *id,
                        expression.span(),
                    )
                {
                    self.compile_non_tail_expression(&dict_call)?;
                    self.current_span = previous_span;
                    return Ok(());
                }

                // Dictionary elaboration also changes the calling convention
                // of constrained user functions. The Core path already adds
                // these hidden arguments, but the bytecode AST fallback must
                // do the same when a function body (for example one with an
                // effect handler) cannot use CFG code generation.
                if let Expression::Identifier { name, span, .. } = function.as_ref()
                    && let Some(dict_call) = self.try_build_constrained_user_fn_call(
                        *name,
                        *span,
                        arguments,
                        *id,
                        expression.span(),
                    )
                {
                    self.compile_non_tail_expression(&dict_call)?;
                    self.current_span = previous_span;
                    return Ok(());
                }

                // The same convention across a module boundary: an imported
                // constrained function was compiled to expect its dictionaries,
                // so `Module.f(..)` has to supply them (KI-061).
                if let Some(dict_call) = self.try_build_constrained_module_member_call(
                    function,
                    arguments,
                    *id,
                    expression.span(),
                ) {
                    self.compile_non_tail_expression(&dict_call)?;
                    self.current_span = previous_span;
                    return Ok(());
                }

                let is_direct_self_call = self.is_self_call(function);
                let is_self_tail_call = self.in_tail_position && is_direct_self_call;
                let is_self_non_tail_call = !self.in_tail_position && is_direct_self_call;

                if !is_self_tail_call
                    && !is_self_non_tail_call
                    && !self.in_tail_position
                    && arguments.len() == 1
                    && let Expression::Identifier { name, .. } = function.as_ref()
                    && let Some(binding) = self.resolve_visible_symbol(*name)
                    && binding.symbol_scope == SymbolScope::Local
                    && binding.index <= MAX_SHORT_LOCAL
                {
                    self.compile_non_tail_expression(&arguments[0])?;
                    self.emit_pending_pipe_site();
                    self.emit(OpCode::OpGetLocalCall1, &[binding.index]);
                    self.current_span = previous_span;
                    return Ok(());
                }

                if !is_self_non_tail_call {
                    self.compile_callee(function)?;
                }

                let mut consumable_counts: HashMap<Symbol, usize> = HashMap::new();

                if is_self_tail_call {
                    for argument in arguments {
                        self.collect_consumable_param_uses(argument, &mut consumable_counts);
                    }
                }

                let contextual_contracts =
                    self.contextual_function_contracts_for_call(function, arguments);

                for (index, argument) in arguments.iter().enumerate() {
                    let previous_context = if let Some(contract) =
                        contextual_contracts.get(index).and_then(|contract| contract.as_ref())
                        && let Expression::Function { id, .. } = argument
                    {
                        Some((
                            *id,
                            self.contextual_function_contracts.insert(*id, contract.clone()),
                        ))
                    } else {
                        None
                    };
                    let compile_result = if is_self_tail_call {
                        self.compile_tail_call_argument(argument, &consumable_counts)
                    } else {
                        self.compile_non_tail_expression(argument)
                    };
                    if let Expression::Function { id, .. } = argument
                        && contextual_contracts.get(index).is_some_and(Option::is_some)
                    {
                        if let Some((_, Some(previous))) = previous_context {
                            self.contextual_function_contracts.insert(*id, previous);
                        } else {
                            self.contextual_function_contracts.remove(id);
                        }
                    }
                    compile_result?;
                }

                // Emit OpTailCall for tail-position calls (self or sibling),
                // otherwise OpCall. OpTailCall reuses the current stack frame
                // and works for any callee (self-recursive, mutual, or any
                // known function).
                self.emit_pending_pipe_site();
                if is_self_tail_call || self.in_tail_position {
                    self.emit(OpCode::OpTailCall, &[arguments.len()]);
                } else if is_self_non_tail_call {
                    self.emit(OpCode::OpCallSelf, &[arguments.len()]);
                } else {
                    self.emit(OpCode::OpCall, &[arguments.len()]);
                }
            }
            Expression::MemberAccess { object, member, .. } => {
                let expr_span = expression.span();
                let member = *member;

                let module_binding_name = match object.as_ref() {
                    Expression::Identifier { name, .. } => Some(*name),
                    _ => None,
                };
                let module_name = self.resolve_module_name_from_expr(object);

                if module_name.is_none()
                    && let Some(field_index) = self.try_named_adt_member_index(object, member)
                {
                    self.compile_non_tail_expression(object)?;
                    self.emit(OpCode::OpAdtField, &[field_index]);
                    return Ok(());
                }

                if let Some(module_name) = module_name {
                    if let Some(binding_name) = module_binding_name
                        && self
                            .imported_module_exclusions
                            .get(&binding_name)
                            .is_some_and(|excluded| excluded.contains(&member))
                    {
                        let module_name_str = self.sym(module_name);
                        let member_str = self.sym(member);
                        return Err(Self::boxed(Diagnostic::make_error(
                            &UNKNOWN_MODULE_MEMBER,
                            &[module_name_str, member_str],
                            self.file_path.clone(),
                            expr_span,
                        )));
                    }

                    let member_str = self.sym(member);
                    // Module-owned generated methods are private implementation
                    // details, but their synthetic bare-name forwarding alias
                    // must reach them from file scope so VM dispatch can keep
                    // using the canonical name.
                    //
                    // The final test asks the class environment whether this
                    // symbol really is one the compiler generated for this
                    // module, rather than trusting the name to look generated.
                    // A user may write a function whose name carries the
                    // reserved prefix, and privacy must not turn on spelling.
                    // The cheap tests come first so the instance walk runs only
                    // for a name that could plausibly be an alias.
                    let generated_alias =
                        crate::types::class_env::is_generated_instance_method(member_str)
                            && self.current_function_name == Some(member)
                            && self
                                .generated_instance_methods_for_module(module_name)
                                .contains(&member);
                    if !generated_alias {
                        self.check_private_member(
                            member_str,
                            expr_span,
                            Some(self.sym(module_name)),
                        )?;
                    }
                    if self.current_module_prefix != Some(module_name)
                        && self.module_member_function_is_public(module_name, member) == Some(false)
                    {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &PRIVATE_MEMBER,
                            &[member_str],
                            self.file_path.clone(),
                            expr_span,
                        )));
                    }

                    let qualified = self.interner.intern_join(module_name, member);
                    // Module Constants check if this is a compile-time constant
                    // If so, inline the constant value directly instead of loading from symbol
                    if let Some(constant_value) = self.module_constants.get(&qualified) {
                        self.emit_constant_value(constant_value.clone());
                        return Ok(());
                    }

                    if let Some(symbol) = self.resolve_visible_symbol(qualified) {
                        self.load_symbol(&symbol);
                        return Ok(());
                    }

                    let module_name_str = self.sym(module_name).to_string();
                    let member_str = self.sym(member).to_string();
                    if self.current_module_prefix != Some(module_name)
                        && self.module_member_adt_constructor_owner(module_name, member).is_some()
                    {
                        if self.strict_mode {
                            return Err(Self::boxed(
                                cross_module_constructor_access_error(
                                    expr_span,
                                    member_str.as_str(),
                                    module_name_str.as_str(),
                                )
                                .with_file(self.file_path.clone()),
                            ));
                        }
                        self.warnings.push(
                            cross_module_constructor_access_warning(
                                expr_span,
                                member_str.as_str(),
                                module_name_str.as_str(),
                            )
                            .with_file(self.file_path.clone()),
                        );
                    }

                    return Err(Self::boxed(Diagnostic::make_error(
                        &UNKNOWN_MODULE_MEMBER,
                        &[module_name_str.as_str(), member_str.as_str()],
                        self.file_path.clone(),
                        expr_span,
                    )));
                }

                if let Some(name) = module_binding_name
                    && module_name.is_none()
                    && is_valid_module_name(self.sym(name))
                {
                    let has_symbol = self.resolve_visible_symbol(name).is_some();
                    if !has_symbol {
                        let name_str = self.sym(name);
                        return Err(Self::boxed(Diagnostic::make_error(
                            &MODULE_NOT_IMPORTED,
                            &[name_str],
                            self.file_path.clone(),
                            expr_span,
                        )));
                    }
                }

                let member_str = self.sym(member);
                self.check_private_member(member_str, expr_span, None)?;

                // Compile the object (e.g., the module identifier)
                self.compile_non_tail_expression(object)?;

                // Emit the member name as a string constant (the hash key)
                let member_str = self.sym(member).to_string();
                let member_idx = self.add_constant(Value::String(member_str.into()));
                self.emit_constant_index(member_idx);

                // Use index operation to access the member from the hash
                self.emit(OpCode::OpIndex, &[]);
                // Member access should yield the value, not Option.
                self.emit(OpCode::OpUnwrapSome, &[]);
            }
            Expression::TupleFieldAccess { object, index, .. } => {
                self.compile_non_tail_expression(object)?;
                self.emit(OpCode::OpTupleIndex, &[*index]);
            }
            Expression::None { .. } => {
                self.emit(OpCode::OpNone, &[]);
            }
            Expression::Some { value, .. } => {
                self.compile_non_tail_expression(value)?;
                self.emit(OpCode::OpSome, &[]);
            }
            // Either type expressions
            Expression::Left { value, .. } => {
                self.compile_non_tail_expression(value)?;
                self.emit(OpCode::OpLeft, &[]);
            }
            Expression::Right { value, .. } => {
                self.compile_non_tail_expression(value)?;
                self.emit(OpCode::OpRight, &[]);
            }
            Expression::Match { scrutinee, arms, span, .. } => {
                self.compile_match_expression(scrutinee, arms, *span)?;
            }
            Expression::Cons { head, tail, .. } => {
                if let Expression::None { span, .. } = tail.as_ref() {
                    return Err(Self::boxed(Diagnostic::make_error(
                        &LEGACY_LIST_TAIL_NONE,
                        &[],
                        self.file_path.clone(),
                        *span,
                    )));
                }
                self.compile_non_tail_expression(head)?;
                self.compile_non_tail_expression(tail)?;
                self.emit(OpCode::OpCons, &[]);
            }
            Expression::Perform { effect, operation, args, id, .. } => {
                self.compile_perform(*effect, *operation, args, *id)?;
            }
            Expression::Handle { expr, effect, parameter, arms, .. } => {
                self.compile_handle(expr, *effect, parameter.as_deref(), arms)?;
            }
            Expression::Sealing { expr, allowed, span, .. } => {
                self.check_sealing_expression(expr, allowed, *span)?;
                self.compile_non_tail_expression(expr)?;
            }
            Expression::NamedConstructor { .. } | Expression::Spread { .. } => {
                unreachable!(
                    "named-field expression must be desugared during type inference \
                     (proposal 0152 Phase 3)"
                );
            }
        }
        self.current_span = previous_span;
        Ok(())
    }

    pub(super) fn check_static_contract_call(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
    ) -> CompileResult<()> {
        self.check_direct_builtin_effect_call(function)?;

        if let Some(contract) = self.resolve_call_contract(function, arguments.len()).cloned() {
            return self.check_source_contract_call(function, arguments, &contract);
        }

        let Some(contract) = self.resolve_call_runtime_contract(function).cloned() else {
            return Ok(());
        };
        self.check_imported_runtime_contract_call(function, arguments, &contract)
    }

    fn contextual_function_contracts_for_call(
        &self,
        function: &Expression,
        arguments: &[Expression],
    ) -> Vec<Option<FunctionContract>> {
        let mut contracts = vec![None; arguments.len()];
        if let Some(contract) = self.resolve_call_contract(function, arguments.len()) {
            for (index, param) in contract.params.iter().enumerate().take(arguments.len()) {
                let Some(param_ty) = param.as_ref() else {
                    continue;
                };
                let Ok(runtime_ty) = convert_type_expr_checked(
                    param_ty,
                    &self.interner,
                    &contract.type_params,
                    &self.adt_contract_specs,
                ) else {
                    continue;
                };
                contracts[index] = Self::function_contract_from_runtime_type(&runtime_ty);
            }
            return contracts;
        }

        let Some(contract) = self.resolve_call_runtime_contract(function) else {
            return contracts;
        };
        for (index, param) in contract.params.iter().enumerate().take(arguments.len()) {
            let Some(runtime_ty) = param.as_ref() else {
                continue;
            };
            contracts[index] = Self::function_contract_from_runtime_type(runtime_ty);
        }
        contracts
    }

    fn function_contract_from_runtime_type(runtime_ty: &RuntimeType) -> Option<FunctionContract> {
        match runtime_ty {
            RuntimeType::Function { params, ret, effects } => Some(FunctionContract {
                params: params.iter().cloned().map(Some).collect(),
                ret: Some((**ret).clone()),
                effects: effects.clone(),
            }),
            _ => None,
        }
    }

    /// Hold every class-method call in `body` to the effect row its class
    /// declares.
    ///
    /// A class method's row lives on the class declaration, not on a function,
    /// so it has no entry in the contract table and
    /// [`Self::check_static_contract_call`] never sees it. It is also invisible
    /// to the CFG path, which checks primops only. The result was that
    ///
    /// ```text
    /// class Flash<a> { fn flash(x: a) -> Int with IO }
    /// fn leaky(x: Int) -> Int { flash(x) }     // accepted, and prints
    /// ```
    ///
    /// compiled, while the same call to an ordinary `with IO` function was
    /// rejected with E400 — so a function could claim to be pure and perform
    /// console output, and every one of its callers inherited that silently.
    ///
    /// Run before the body is compiled, so the answer does not depend on
    /// whether this function ends up on the CFG or the AST path.
    pub(super) fn check_class_method_effect_calls(&mut self, body: &Block) -> Vec<Diagnostic> {
        if self.class_env.classes.is_empty() {
            return Vec::new();
        }

        let mut calls: Vec<(crate::syntax::Identifier, Expression, Vec<Expression>)> = Vec::new();
        collect_class_method_calls(body, &mut calls);

        let mut diagnostics = Vec::new();
        for (name, callee, arguments) in calls {
            let module = self
                .current_module_prefix
                .map(crate::types::class_id::ModulePath::from_identifier)
                .unwrap_or(crate::types::class_id::ModulePath::EMPTY);
            let Some(class_id) = self.class_env.resolve_method_class_id(module, name) else {
                continue;
            };
            let Some(effects) = self
                .class_env
                .lookup_class_by_id(class_id)
                .and_then(|class_def| class_def.methods.iter().find(|m| m.name == name))
                .filter(|method| !method.effects.is_empty())
                .map(|method| (method.effects.clone(), method.param_types.clone()))
            else {
                continue;
            };
            let (effects, param_types) = effects;
            // A *local* binding of the same name shadows the class method, so
            // the call is not dispatching through the class. The generated
            // dispatch stub is a global of the same name and must not count as
            // shadowing, or this check would skip every class-method call.
            if self.resolve_visible_symbol(name).is_some_and(|binding| {
                binding.symbol_scope != crate::compiler::symbol_scope::SymbolScope::Global
            }) {
                continue;
            }
            // The class declaration is not alias-expanded, so `with IO` is
            // still the alias here while the enclosing function's available
            // set holds the labels it expands to.
            let effects = effects
                .iter()
                .map(|effect| effect.expand_aliases(&self.effect_row_aliases))
                .collect();
            let contract = FnContract {
                type_params: Vec::new(),
                // Real parameter types, not placeholders: a method declared
                // effect-polymorphic (`fmap(f: a -> b with e, ...) with e`)
                // binds its row variable from a function-typed argument, and
                // with placeholders `e` is left unresolved (E419).
                params: param_types.into_iter().map(Some).collect(),
                ret: None,
                effects,
            };
            if let Err(diagnostic) = self.check_contract_effect_row(&callee, &arguments, &contract)
            {
                diagnostics.push(*diagnostic);
            }
        }
        diagnostics
    }

    /// Check a call's declared effect row against what the enclosing function
    /// makes available.
    ///
    /// Split out of [`Self::check_source_contract_call`] so that a call whose
    /// callee has no registered contract — a class method, whose row lives on
    /// the class declaration rather than on a function — can be held to the
    /// same rule.
    pub(super) fn check_contract_effect_row(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
        contract: &FnContract,
    ) -> CompileResult<()> {
        if contract.effects.is_empty() {
            return Ok(());
        }

        let required_row = EffectRow::from_effect_exprs(&contract.effects);
        let constraints = self.collect_effect_row_constraints(contract, arguments);
        let solution = solve_row_constraints(&constraints);

        if let Some(first_violation) = solution.violations.first() {
            return Err(Self::boxed(self.diagnostic_for_row_violation(function, first_violation)));
        }

        let unresolved: Vec<Symbol> = required_row
            .unresolved_vars(&solution)
            .into_iter()
            .filter(|effect_var| !self.is_effect_available(*effect_var))
            .collect();

        let function_name = self.call_function_name(function);
        if !unresolved.is_empty()
            && function_name != crate::syntax::select_desugar::EVENT_RUN_SELECTED_FN
        {
            let origin = self.effect_constraint_origin(function, None);
            return Err(Self::boxed(self.unresolved_effect_vars_diagnostic(
                &unresolved,
                function.span(),
                &origin,
            )));
        }

        let mut required_effects: Vec<Symbol> =
            required_row.concrete_effects(&solution).into_iter().collect();
        required_effects.sort_by_key(|symbol| self.sym(*symbol).to_string());

        for required_name in required_effects {
            if self.reaches_own_clause_handler(required_name) {
                let what = format!("Calling `{function_name}`, which performs it,");
                return Err(self.own_clause_handler_error(required_name, what, function.span()));
            }
            if !self.is_effect_available(required_name) {
                let missing = self.sym(required_name).to_string();
                return Err(Self::boxed(
                    Diagnostic::make_error_dynamic(
                        "E400",
                        "MISSING EFFECT",
                        ErrorType::Compiler,
                        format!(
                            "Call to `{}` requires effect `{}` in this function signature.",
                            function_name, missing
                        ),
                        Some(format!("Add `with {}` to the enclosing function.", missing)),
                        self.file_path.clone(),
                        function.span(),
                    )
                    .with_display_title("Missing Ambient Effect")
                    .with_category(DiagnosticCategory::Effects)
                    .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
                    .with_primary_label(function.span(), "effectful call occurs here"),
                ));
            }
        }
        Ok(())
    }

    fn check_source_contract_call(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
        contract: &FnContract,
    ) -> CompileResult<()> {
        self.check_contract_effect_row(function, arguments, contract)?;

        let function_name = self.call_function_name(function);
        let def_span = self.call_definition_span(function);

        let hidden_dicts =
            self.contract_argument_offset(function, arguments, contract.params.len());
        for (index, argument) in arguments.iter().skip(hidden_dicts).enumerate() {
            let Some(expected_ty) = contract.params.get(index).and_then(|p| p.as_ref()) else {
                continue;
            };
            let expected_runtime = match convert_type_expr_checked(
                expected_ty,
                &self.interner,
                &contract.type_params,
                &self.adt_contract_specs,
            ) {
                Ok(runtime) => runtime,
                Err(err) => {
                    let static_argument_matches = if let Some(actual) =
                        self.hm_expr_types.get(&argument.expr_id())
                        && let Some(InferType::Fun(hm_params, _, _)) =
                            self.hm_expr_types.get(&function.expr_id())
                        && let Some(hm_expected) = hm_params.get(index)
                        && let Ok(subst) = unify(hm_expected, actual)
                    {
                        hm_expected.apply_type_subst(&subst) == actual.apply_type_subst(&subst)
                    } else {
                        false
                    };
                    // Function-typed boundaries defer the shape check to the runtime:
                    // `callable_contract` inspects the closure's stored `FunctionContract`
                    // at call time. An unresolvable function type here is therefore not a
                    // strict-mode failure — skip E425 and let the runtime check handle it.
                    // Generic collection helpers likewise have an unresolved runtime
                    // contract (`Array<a>`, `List<a>`, ...), but HM can still prove the
                    // concrete call-site argument type. In that case strict mode should
                    // accept the statically-validated call instead of requiring an
                    // impossible runtime boundary for the generic parameter.
                    if self.strict_mode
                        && !matches!(expected_ty, TypeExpr::Function { .. })
                        && !static_argument_matches
                        && matches!(
                            err,
                            ContractLoweringIssue::GenericParameter
                                | ContractLoweringIssue::UnsupportedBoundaryType
                        )
                    {
                        return Err(Self::boxed(
                            Diagnostic::make_error_dynamic(
                                "E425",
                                "STRICT UNRESOLVED BOUNDARY TYPE",
                                ErrorType::Compiler,
                                format!(
                                    "Strict mode cannot enforce runtime boundary check for unresolved parameter type `{}`.",
                                    expected_ty
                                ),
                                Some(
                                    "Use a concrete parameter type (avoid unresolved generic-only boundary types) or make this API internal."
                                        .to_string(),
                                ),
                                self.file_path.clone(),
                                argument.span(),
                            )
                            .with_display_title("Unresolved Boundary Type")
                            .with_category(DiagnosticCategory::TypeInference)
                            .with_primary_label(
                                argument.span(),
                                "runtime boundary check is unresolved in strict mode",
                            ),
                        ));
                    }
                    if !self.type_error_already_reported_for(argument) {
                        use super::hm_expr_typer::HmExprTypeResult;
                        if let HmExprTypeResult::Known(InferType::Fun(hm_params, _, _)) =
                            self.hm_expr_type_strict_path(function)
                            && let Some(hm_expected) = hm_params.get(index)
                            && hm_expected.free_vars().is_empty()
                            && let HmExprTypeResult::Known(actual) =
                                self.hm_expr_type_strict_path(argument)
                            && actual.free_vars().is_empty()
                        {
                            let types_match = if let Ok(subst) = unify(hm_expected, &actual) {
                                hm_expected.apply_type_subst(&subst)
                                    == actual.apply_type_subst(&subst)
                            } else {
                                false
                            };
                            if !types_match {
                                let expected_str = display_infer_type(hm_expected, &self.interner);
                                let actual_str = display_infer_type(&actual, &self.interner);
                                return Err(Self::boxed(call_arg_type_mismatch(
                                    self.file_path.clone(),
                                    argument.span(),
                                    Some(&function_name),
                                    index + 1,
                                    def_span,
                                    &expected_str,
                                    &actual_str,
                                )));
                            }
                        }
                    }
                    continue;
                }
            };
            let Ok(expected_infer) = TypeEnv::try_infer_type_from_runtime(&expected_runtime) else {
                continue;
            };
            let maybe_contextual = match self.hm_expr_type_strict_path(argument) {
                super::hm_expr_typer::HmExprTypeResult::Known(actual) => {
                    if expected_infer.is_concrete() && actual.is_concrete() {
                        let compatible = if let Ok(subst) = unify(&expected_infer, &actual) {
                            expected_infer.apply_type_subst(&subst)
                                == actual.apply_type_subst(&subst)
                        } else {
                            false
                        };
                        if compatible {
                            None
                        } else {
                            let expected_str = display_infer_type(&expected_infer, &self.interner);
                            let actual_str = display_infer_type(&actual, &self.interner);
                            Some(call_arg_type_mismatch(
                                self.file_path.clone(),
                                argument.span(),
                                Some(&function_name),
                                index + 1,
                                def_span,
                                &expected_str,
                                &actual_str,
                            ))
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(diag) = maybe_contextual {
                return Err(Self::boxed(diag));
            }
            self.validate_expr_expected_type_with_policy(
                &expected_infer,
                argument,
                "argument type is known at compile time",
                format!("argument #{} does not match function contract", index + 1),
                "function contract argument",
                true,
            )?;
        }

        Ok(())
    }

    fn check_imported_runtime_contract_call(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
        contract: &crate::runtime::function_contract::FunctionContract,
    ) -> CompileResult<()> {
        let function_name = self.call_function_name(function);
        let hidden_dicts =
            self.contract_argument_offset(function, arguments, contract.params.len());
        for (index, argument) in arguments.iter().skip(hidden_dicts).enumerate() {
            let Some(expected_runtime) =
                contract.params.get(index).and_then(|param| param.as_ref())
            else {
                continue;
            };
            self.validate_runtime_expected_type(
                expected_runtime,
                argument,
                "argument type is known at compile time",
                format!(
                    "argument {} to `{}` does not match the imported boundary type",
                    index + 1,
                    function_name
                ),
            )?;
        }
        Ok(())
    }

    fn call_function_name(&self, function: &Expression) -> String {
        match function {
            Expression::Identifier { name, .. } => self.sym(*name).to_string(),
            Expression::MemberAccess { member, .. } => self.sym(*member).to_string(),
            _ => "<call>".to_string(),
        }
    }

    fn call_definition_span(&mut self, function: &Expression) -> Option<Span> {
        match function {
            Expression::Identifier { name, .. } => {
                self.symbol_table.lookup(*name).map(|binding| binding.span)
            }
            Expression::MemberAccess { object, member, .. } => {
                let module_name = self.resolve_module_name_from_expr(object)?;
                let qualified = self.interner.intern_join(module_name, *member);
                self.symbol_table.lookup(qualified).map(|binding| binding.span)
            }
            _ => None,
        }
    }

    fn check_known_call_arity(
        &mut self,
        call_span: Span,
        function: &Expression,
        arguments: &[Expression],
    ) -> CompileResult<()> {
        // Dictionary constructors and generated instance methods are built by
        // elaboration, not written by anyone. Their arities are this
        // compiler's own business — reporting one to a user names a symbol
        // they never typed — and elaboration hands them their arguments in
        // stages, so a partially applied one is a normal intermediate state
        // rather than a mistake.
        let callee_name = self.call_function_name(function);
        if crate::types::class_env::is_dictionary_name(&callee_name)
            || crate::types::class_env::is_generated_instance_method(&callee_name)
        {
            return Ok(());
        }

        // Deliberately not the strict path: arity is a property of the `Fun`
        // shape, so a callee whose parameter types are still variables — every
        // generalized function at its call site — must be checked too.
        let Some(recorded) = self.hm_expr_type_any(function).cloned() else {
            return Ok(());
        };
        let InferType::Fun(params, _, _) = &recorded else {
            return Ok(());
        };

        let def_span = self.call_definition_span(function);
        if !recorded.free_vars().is_empty() && def_span.is_none() {
            // Reaching past the strict path is only safe for a callee some
            // declaration stands behind. A builtin bound at one arity only —
            // `print` — records a type here but no definition to point at, and
            // a call at another arity is not a miscount of its parameters: the
            // name is genuinely unbound at that arity, which is what name
            // resolution already reports.
            return Ok(());
        }

        let raw_expected = params.len();
        let hidden_dicts = self.injected_dictionary_count(function);
        let visible_expected = raw_expected.saturating_sub(hidden_dicts);

        let actual = arguments.len();

        // Whether the recorded type counts the dictionary parameters varies by
        // callee — a generated `__tc_*` method declares them outright, while an
        // ordinary constrained function keeps them in its scheme's constraints
        // — and a dictionary parameter is a bare type variable either way, so
        // the type alone cannot say. What does say is the call: elaboration
        // prepends its dictionaries, so counting the ones actually there gives
        // the source-level argument count without consulting the type at all.
        //
        // `hidden_dicts` is not that count. It is read from the callee's
        // scheme, which at this point may hold no constraints even for a call
        // that was elaborated, so it under-reports; it stays only for the
        // unelaborated arm, where nothing better is available.
        let supplied_dicts = arguments
            .iter()
            .take_while(|argument| self.looks_like_dictionary_argument_ast(argument))
            .count();

        let acceptable = if supplied_dicts > 0 {
            // Elaboration inserts exactly as many dictionaries as the callee
            // declares, so if the type counts them it counts these same ones.
            actual - supplied_dicts == raw_expected || actual == raw_expected
        } else {
            actual == raw_expected || actual == visible_expected
        };
        if acceptable {
            return Ok(());
        }

        // The two arms above are what makes this exact. The check used to
        // offer all of `raw - dicts`, `raw` and `raw + dicts` to every call,
        // a band `2 * dicts` wide — so an unelaborated call with exactly
        // `dicts` too many arguments landed on `raw + dicts` and was waved
        // through, silently, and only for a callee carrying class
        // constraints. The arity error then escaped type checking altogether
        // and surfaced from the backend as `E430`, or from the VM as a
        // run-time `E1000` (KI-082). A call that really does carry
        // dictionaries is still accepted, by the first arm.
        Err(Self::boxed(wrong_argument_count(
            self.file_path.clone(),
            call_span,
            &callee_name,
            raw_expected,
            actual,
            def_span,
        )))
    }

    fn contract_argument_offset(
        &self,
        function: &Expression,
        arguments: &[Expression],
        contract_parameter_count: usize,
    ) -> usize {
        let dictionary_count = self.injected_dictionary_count(function);
        if dictionary_count > 0
            && arguments.len() >= dictionary_count + contract_parameter_count
            && arguments
                .iter()
                .take(dictionary_count)
                .all(|argument| self.looks_like_dictionary_argument_ast(argument))
        {
            dictionary_count
        } else {
            0
        }
    }

    fn module_constructor_boundary_from_qualified_identifier(
        &self,
        name: Symbol,
    ) -> Option<(String, String)> {
        let full_name = self.sym(name);
        let (qualifier, member) = full_name.rsplit_once('.')?;
        let module_name = self
            .imported_modules
            .iter()
            .copied()
            .find(|module| self.sym(*module) == qualifier)
            .or_else(|| {
                self.import_aliases
                    .iter()
                    .find(|(alias, _)| self.sym(**alias) == qualifier)
                    .map(|(_, target)| *target)
            })?;
        let is_adt_constructor = self
            .module_adt_constructors
            .keys()
            .any(|(owner, ctor)| *owner == module_name && self.sym(*ctor) == member);
        if !is_adt_constructor {
            return None;
        }

        Some((member.to_string(), qualifier.to_string()))
    }

    fn unresolved_effect_vars_diagnostic(
        &self,
        vars: &[Symbol],
        span: Span,
        origin: &EffectConstraintOrigin,
    ) -> Diagnostic {
        if vars.len() == 1 {
            let effect_name = self.sym(vars[0]).to_string();
            with_effect_constraint_origin(dynamic_explained_diagnostic(
                "E419",
                "UNRESOLVED EFFECT VARIABLE",
                format!(
                    "I cannot resolve the effect variable `{effect_name}` introduced by this call."
                ),
                self.file_path.clone(),
                span,
                "this call leaves an effect variable unconstrained",
                [format!("unresolved effect variable: {effect_name}")],
                format!(
                    "Add an explicit effect annotation such as `with {effect_name}` or pass a callback with concrete effects."
                ),
            ), origin)
            .with_display_title("Unresolved Effect Row")
            .with_category(DiagnosticCategory::Effects)
            .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
        } else {
            let mut names: Vec<String> =
                vars.iter().map(|symbol| self.sym(*symbol).to_string()).collect();
            names.sort();
            with_effect_constraint_origin(dynamic_explained_diagnostic(
                "E420",
                "AMBIGUOUS EFFECT VARIABLES",
                format!(
                    "I cannot determine which effects this call should carry because these effect variables stay ambiguous: {}.",
                    names.join(", ")
                ),
                self.file_path.clone(),
                span,
                "this call leaves multiple effect variables ambiguous",
                [format!("ambiguous effect variables: {}", names.join(", "))],
                "Add explicit `with ...` annotations or use callbacks with concrete effects to disambiguate.",
            ), origin)
            .with_display_title("Unresolved Effect Row")
            .with_category(DiagnosticCategory::Effects)
            .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
        }
    }

    fn diagnostic_for_row_violation(
        &self,
        function: &Expression,
        violation: &RowConstraintViolation,
    ) -> Diagnostic {
        let origin = self.effect_constraint_origin(function, None);
        match violation {
            RowConstraintViolation::InvalidSubtract { atom } => {
                let effect_name = self.sym(*atom).to_string();
                with_effect_constraint_origin(
                    dynamic_explained_diagnostic(
                        "E421",
                        "INVALID EFFECT SUBTRACTION",
                        format!("I cannot subtract effect `{effect_name}` from this effect row."),
                        self.file_path.clone(),
                        function.span(),
                        "this call violates an effect-row subtraction constraint",
                        [format!("requested subtraction: {effect_name}")],
                        "Handle or include this effect before subtracting it from an effect row.",
                    ),
                    &origin,
                )
                .with_display_title("Effect Requirement Mismatch")
                .with_category(DiagnosticCategory::Effects)
                .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
            }
            RowConstraintViolation::UnresolvedVars { vars } => {
                self.unresolved_effect_vars_diagnostic(vars, function.span(), &origin)
            }
            RowConstraintViolation::UnsatisfiedSubset { missing } => {
                let mut names: Vec<String> =
                    missing.iter().map(|effect| self.sym(*effect).to_string()).collect();
                names.sort();
                with_effect_constraint_origin(dynamic_explained_diagnostic(
                    "E422",
                    "UNSATISFIED EFFECT SUBSET",
                    format!(
                        "This call requires effects that are missing from the surrounding effect row: {}.",
                        names.join(", ")
                    ),
                    self.file_path.clone(),
                    function.span(),
                    "this call needs effects that are not currently available",
                    [format!("missing required effects: {}", names.join(", "))],
                    "Add the missing effects to the enclosing function or handle them before this call.",
                ), &origin)
                .with_display_title("Effect Requirement Mismatch")
                .with_category(DiagnosticCategory::Effects)
                .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
            }
        }
    }

    fn check_direct_builtin_effect_call(&mut self, function: &Expression) -> CompileResult<()> {
        // A local definition shadows the builtin, so the builtin's effect
        // requirement no longer applies: a pure `fn read_file(p)` in this
        // module must not force `with FileSystem` on its callers.
        if let Expression::Identifier { name, .. } = function
            && (self.symbol_table.lookup(*name).is_some()
                || self.module_member_shadows_builtin(*name))
        {
            return Ok(());
        }

        let required_name = match function {
            Expression::Identifier { name, .. } => {
                self.lookup_effect_alias(*name).map(|effect| self.sym(effect).to_string())
            }
            _ => None,
        };

        let Some(required_name) = required_name else {
            return Ok(());
        };

        if self.is_effect_available_name(required_name.as_str()) {
            return Ok(());
        }

        let function_name = match function {
            Expression::Identifier { name, .. } => self.sym(*name).to_string(),
            _ => "<call>".to_string(),
        };
        Err(Self::boxed(
            Diagnostic::make_error_dynamic(
                "E400",
                "MISSING EFFECT",
                ErrorType::Compiler,
                format!(
                    "Call to `{}` requires effect `{}` in this function signature.",
                    function_name, required_name
                ),
                Some(format!("Add `with {}` to the enclosing function.", required_name)),
                self.file_path.clone(),
                function.span(),
            )
            .with_display_title("Missing Ambient Effect")
            .with_category(DiagnosticCategory::Effects)
            .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
            .with_primary_label(function.span(), "effectful call occurs here"),
        ))
    }

    pub(super) fn required_effect_for_base_name(&self, base_name: &str) -> Option<&'static str> {
        if base_name.starts_with("__primop_") {
            return None;
        }
        for arity in 0..=3 {
            let Some(primop) = CorePrimOp::from_name(base_name, arity) else {
                continue;
            };
            let Some(label) = crate::syntax::builtin_effects::primop_fine_effect_label(primop)
            else {
                continue;
            };
            if label != crate::syntax::builtin_effects::PANIC {
                return Some(label);
            }
        }
        None
    }

    pub(super) fn check_sealing_expression(
        &mut self,
        expr: &Expression,
        allowed: &[EffectExpr],
        span: Span,
    ) -> CompileResult<()> {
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
        let allowed = self.evaluate_sealing_allowed_effects(allowed);
        let mut missing: Vec<Symbol> = actual.difference(&allowed).copied().collect();
        if missing.is_empty() {
            return Ok(());
        }

        missing.sort_by_key(|effect| self.sym(*effect).to_string());
        let missing_text = missing
            .iter()
            .map(|effect| self.sym(*effect).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let allowed_text = self.format_effect_set(&allowed);
        let actual_text = self.format_effect_set(&actual);
        Err(Self::boxed(
            Diagnostic::make_error_dynamic(
                "E427",
                "SEALED EFFECT VIOLATION",
                ErrorType::Compiler,
                format!(
                    "This expression was sealed to allow {{{allowed_text}}}, but it performs {{{actual_text}}}."
                ),
                Some(format!(
                    "Remove the sealed call or include these effects in the sealing row: {missing_text}."
                )),
                self.file_path.clone(),
                span,
            )
            .with_display_title("Sealed Effect Violation")
            .with_category(DiagnosticCategory::Effects)
            .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
            .with_primary_label(span, "sealed expression exceeds its allowed effects")
            .with_note(format!("missing sealed effects: {missing_text}")),
        ))
    }

    pub(super) fn evaluate_sealing_allowed_effects(
        &self,
        allowed: &[EffectExpr],
    ) -> HashSet<Symbol> {
        let mut out = HashSet::new();
        for effect in allowed {
            out.extend(self.evaluate_sealing_effect_expr(effect));
        }
        out
    }

    fn evaluate_sealing_effect_expr(&self, effect: &EffectExpr) -> HashSet<Symbol> {
        match effect {
            EffectExpr::Named { name, .. } => HashSet::from([*name]),
            EffectExpr::RowVar { name, .. } if self.sym(*name) == "ambient" => {
                let mut out = HashSet::new();
                if let Some(effects) = self.current_function_effects() {
                    out.extend(effects.iter().copied());
                }
                out.extend(self.handled_effects.iter().copied());
                out
            }
            EffectExpr::RowVar { .. } => HashSet::new(),
            EffectExpr::Add { left, right, .. } => {
                let mut out = self.evaluate_sealing_effect_expr(left);
                out.extend(self.evaluate_sealing_effect_expr(right));
                out
            }
            EffectExpr::Subtract { left, right, .. } => {
                let mut out = self.evaluate_sealing_effect_expr(left);
                for effect in self.evaluate_sealing_effect_expr(right) {
                    out.remove(&effect);
                }
                out
            }
        }
    }

    fn format_effect_set(&self, effects: &HashSet<Symbol>) -> String {
        let mut names: Vec<String> =
            effects.iter().map(|effect| self.sym(*effect).to_string()).collect();
        names.sort();
        names.join(", ")
    }

    fn collect_effect_row_constraints(
        &mut self,
        contract: &FnContract,
        arguments: &[Expression],
    ) -> Vec<RowConstraint> {
        let mut constraints = Vec::new();

        for (idx, argument) in arguments.iter().enumerate() {
            let Some(Some(TypeExpr::Function { params, effects: param_effects, .. })) =
                contract.params.get(idx)
            else {
                continue;
            };

            let expected = EffectRow::from_effect_exprs(param_effects);
            let Some(actual) = self.infer_argument_function_effect_row(argument, params.len())
            else {
                // Keep current permissive behavior when argument effect info is unavailable.
                continue;
            };

            constraints.push(RowConstraint::Eq(expected.clone(), actual.clone()));
            constraints.push(RowConstraint::Subset(expected, actual.clone()));
            for effect in param_effects {
                self.collect_effect_expr_absence_constraints(effect, &actual, &mut constraints);
            }
        }

        constraints
    }

    pub(super) fn collect_effect_expr_absence_constraints(
        &self,
        effect: &EffectExpr,
        actual: &EffectRow,
        constraints: &mut Vec<RowConstraint>,
    ) {
        match effect {
            EffectExpr::Named { .. } | EffectExpr::RowVar { .. } => {}
            EffectExpr::Add { left, right, .. } => {
                self.collect_effect_expr_absence_constraints(left, actual, constraints);
                self.collect_effect_expr_absence_constraints(right, actual, constraints);
            }
            EffectExpr::Subtract { left, right, .. } => {
                self.collect_effect_expr_absence_constraints(left, actual, constraints);
                self.collect_effect_expr_absence_constraints(right, actual, constraints);

                let right_row = EffectRow::from_effect_expr(right);

                for atom in right_row.atoms {
                    constraints.push(RowConstraint::Absent(actual.clone(), atom));
                }
            }
        }
    }

    fn infer_argument_function_effect_row(
        &mut self,
        argument: &Expression,
        expected_arity: usize,
    ) -> Option<EffectRow> {
        match argument {
            Expression::Function { effects, .. } => {
                Some(self.effect_row_from_function_effects(effects))
            }
            Expression::Identifier { name, .. } => {
                if let Some(local) = self.current_function_param_effect_row(*name) {
                    return Some(local);
                }
                self.lookup_unqualified_contract(*name, expected_arity)
                    .map(|contract| EffectRow::from_effect_exprs(&contract.effects))
                    .or_else(|| self.infer_argument_effect_row_from_hm(argument))
            }
            Expression::MemberAccess { object, member, .. } => {
                let module_name = self.resolve_module_name_from_expr(object);
                module_name
                    .and_then(|module_name| {
                        self.lookup_contract(Some(module_name), *member, expected_arity)
                    })
                    .map(|contract| EffectRow::from_effect_exprs(&contract.effects))
                    .or_else(|| self.infer_argument_effect_row_from_hm(argument))
            }
            _ => self.infer_argument_effect_row_from_hm(argument),
        }
    }

    /// Like `collect_effect_row_constraints`, but uses explicit `param_effect_rows`
    /// instead of reading from the function context stack. Used by pre-codegen
    /// validation before the function context has been pushed.
    pub(super) fn collect_effect_row_constraints_with_rows(
        &mut self,
        contract: &FnContract,
        arguments: &[Expression],
        param_effect_rows: &HashMap<Symbol, EffectRow>,
    ) -> Vec<RowConstraint> {
        let mut constraints = Vec::new();

        for (idx, argument) in arguments.iter().enumerate() {
            let Some(Some(TypeExpr::Function { params, effects: param_effects, .. })) =
                contract.params.get(idx)
            else {
                continue;
            };

            let expected = EffectRow::from_effect_exprs(param_effects);
            let Some(actual) = self.infer_argument_function_effect_row_with_rows(
                argument,
                params.len(),
                param_effect_rows,
            ) else {
                continue;
            };

            constraints.push(RowConstraint::Eq(expected.clone(), actual.clone()));
            constraints.push(RowConstraint::Subset(expected, actual.clone()));
            for effect in param_effects {
                self.collect_effect_expr_absence_constraints(effect, &actual, &mut constraints);
            }
        }

        constraints
    }

    /// Like `infer_argument_function_effect_row`, but uses explicit `param_effect_rows`
    /// instead of reading from the function context stack.
    fn infer_argument_function_effect_row_with_rows(
        &mut self,
        argument: &Expression,
        expected_arity: usize,
        param_effect_rows: &HashMap<Symbol, EffectRow>,
    ) -> Option<EffectRow> {
        match argument {
            Expression::Function { effects, .. } => {
                Some(self.effect_row_from_function_effects(effects))
            }
            Expression::Identifier { name, .. } => {
                if let Some(local) = param_effect_rows.get(name).cloned() {
                    return Some(local);
                }
                self.lookup_unqualified_contract(*name, expected_arity)
                    .map(|contract| EffectRow::from_effect_exprs(&contract.effects))
                    .or_else(|| self.infer_argument_effect_row_from_hm(argument))
            }
            Expression::MemberAccess { object, member, .. } => {
                let module_name = self.resolve_module_name_from_expr(object);
                module_name
                    .and_then(|module_name| {
                        self.lookup_contract(Some(module_name), *member, expected_arity)
                    })
                    .map(|contract| EffectRow::from_effect_exprs(&contract.effects))
                    .or_else(|| self.infer_argument_effect_row_from_hm(argument))
            }
            _ => self.infer_argument_effect_row_from_hm(argument),
        }
    }

    pub(super) fn resolve_call_contract<'a>(
        &'a self,
        function: &Expression,
        arity: usize,
    ) -> Option<&'a FnContract> {
        match function {
            Expression::Identifier { name, .. } => self.lookup_unqualified_contract(*name, arity),
            Expression::MemberAccess { object, member, .. } => {
                let module_name = self.resolve_module_name_from_expr(object)?;
                self.lookup_contract(Some(module_name), *member, arity)
            }
            _ => None,
        }
    }

    fn resolve_call_runtime_contract<'a>(
        &'a self,
        function: &Expression,
    ) -> Option<&'a crate::runtime::function_contract::FunctionContract> {
        match function {
            Expression::Identifier { name, .. } => self.lookup_unqualified_runtime_contract(*name),
            Expression::MemberAccess { object, member, .. } => {
                let module_name = self.resolve_module_name_from_expr(object)?;
                self.lookup_runtime_contract(module_name, *member)
            }
            _ => None,
        }
    }

    fn try_named_adt_member_index(&self, object: &Expression, member: Symbol) -> Option<usize> {
        use crate::types::{infer_type::InferType, type_constructor::TypeConstructor};

        let adt_name = match self.hm_expr_type_strict_path(object) {
            HmExprTypeResult::Known(InferType::Con(TypeConstructor::Adt(name)))
            | HmExprTypeResult::Known(InferType::App(TypeConstructor::Adt(name), _)) => name,
            _ => return None,
        };

        let variants = self.preloaded_adt_variants.get(&adt_name)?;
        let mut shared_index = None;
        for variant in variants {
            let field_names = self.preloaded_ctor_field_names.get(variant)?;
            let index = field_names.iter().position(|field| *field == member)?;
            match shared_index {
                Some(existing) if existing != index => return None,
                None => shared_index = Some(index),
                _ => {}
            }
        }
        shared_index
    }

    pub(super) fn validate_runtime_expected_type(
        &self,
        expected: &RuntimeType,
        expression: &Expression,
        primary_label: &str,
        help: String,
    ) -> CompileResult<()> {
        let Ok(expected_infer) = TypeEnv::try_infer_type_from_runtime(expected) else {
            if self.strict_mode {
                return Err(Self::boxed(
                    self.unresolved_boundary_error(expression, "runtime-typed expectation"),
                ));
            }
            return Ok(());
        };
        self.validate_expr_expected_type(
            &expected_infer,
            expression,
            primary_label,
            help,
            "runtime-typed expectation",
        )
    }

    pub(super) fn validate_infix_operator_types(
        &self,
        left: &Expression,
        operator: &str,
        right: &Expression,
    ) -> CompileResult<()> {
        let crate::compiler::hm_expr_typer::HmExprTypeResult::Known(left_ty) =
            self.hm_expr_type_strict_path(left)
        else {
            return Ok(());
        };
        let crate::compiler::hm_expr_typer::HmExprTypeResult::Known(right_ty) =
            self.hm_expr_type_strict_path(right)
        else {
            return Ok(());
        };
        let is_num = |ty: &InferType| {
            matches!(
                ty,
                InferType::Con(
                    crate::types::type_constructor::TypeConstructor::Int
                        | crate::types::type_constructor::TypeConstructor::Float
                )
            )
        };
        let is_bool = |ty: &InferType| {
            *ty == InferType::Con(crate::types::type_constructor::TypeConstructor::Bool)
        };
        let is_int = |ty: &InferType| {
            *ty == InferType::Con(crate::types::type_constructor::TypeConstructor::Int)
        };
        let is_float = |ty: &InferType| {
            *ty == InferType::Con(crate::types::type_constructor::TypeConstructor::Float)
        };
        let is_string = |ty: &InferType| {
            *ty == InferType::Con(crate::types::type_constructor::TypeConstructor::String)
        };
        let op_compatible = match operator {
            "+" => {
                (is_int(&left_ty) && is_int(&right_ty))
                    || (is_float(&left_ty) && is_float(&right_ty))
                    || (is_string(&left_ty) && is_string(&right_ty))
            }
            "-" | "*" | "/" | "%" => is_num(&left_ty) && is_num(&right_ty),
            "&&" | "||" => is_bool(&left_ty) && is_bool(&right_ty),
            _ => true,
        };
        if op_compatible {
            return Ok(());
        }

        let expected = match operator {
            "+" => "matching '+' operands (Int+Int, Float+Float, or String+String)".to_string(),
            "-" | "*" | "/" | "%" => "numeric operands (Int or Float)".to_string(),
            "&&" | "||" => "Bool operands".to_string(),
            _ => return Ok(()),
        };
        let actual = format!(
            "{} and {}",
            TypeEnv::try_to_runtime(&left_ty, &TypeSubst::empty())
                .map(|ty| ty.type_name())
                .unwrap_or_else(|_| display_infer_type(&left_ty, &self.interner)),
            TypeEnv::try_to_runtime(&right_ty, &TypeSubst::empty())
                .map(|ty| ty.type_name())
                .unwrap_or_else(|_| display_infer_type(&right_ty, &self.interner))
        );
        let op_span = Span::new(left.span().start, right.span().end);

        Err(Self::boxed(
            type_unification_error(self.file_path.clone(), op_span, &expected, &actual)
                .with_secondary_label(op_span, "operator operands are known at compile time")
                .with_help("adjust operand types or add explicit conversion"),
        ))
    }

    fn validate_prefix_operator_types(
        &self,
        operator: &str,
        right: &Expression,
    ) -> CompileResult<()> {
        if operator != "-" {
            return Ok(());
        }
        let crate::compiler::hm_expr_typer::HmExprTypeResult::Known(right_ty) =
            self.hm_expr_type_strict_path(right)
        else {
            return Ok(());
        };
        if matches!(
            right_ty,
            InferType::Con(
                crate::types::type_constructor::TypeConstructor::Int
                    | crate::types::type_constructor::TypeConstructor::Float
            )
        ) {
            return Ok(());
        }

        let actual = TypeEnv::try_to_runtime(&right_ty, &TypeSubst::empty())
            .map(|ty| ty.type_name())
            .unwrap_or_else(|_| display_infer_type(&right_ty, &self.interner));
        Err(Self::boxed(
            type_unification_error(
                self.file_path.clone(),
                right.span(),
                "numeric operand (Int or Float)",
                &actual,
            )
            .with_secondary_label(right.span(), "unary '-' operand is known at compile time")
            .with_help("use a numeric operand or convert the value before applying unary '-'"),
        ))
    }

    fn validate_index_expression_types(
        &self,
        left: &Expression,
        index: &Expression,
    ) -> CompileResult<()> {
        let crate::compiler::hm_expr_typer::HmExprTypeResult::Known(left_ty) =
            self.hm_expr_type_strict_path(left)
        else {
            return Ok(());
        };
        let index_known = matches!(
            self.hm_expr_type_strict_path(index),
            crate::compiler::hm_expr_typer::HmExprTypeResult::Known(_)
        );

        match left_ty {
            InferType::App(
                crate::types::type_constructor::TypeConstructor::Array
                | crate::types::type_constructor::TypeConstructor::List,
                _,
            )
            | InferType::Tuple(_) => {
                if index_known {
                    self.validate_runtime_expected_type(
                        &RuntimeType::Int,
                        index,
                        "index expression is known at compile time",
                        "use an Int index for Array/List/Tuple access".to_string(),
                    )?;
                }
                Ok(())
            }
            InferType::App(crate::types::type_constructor::TypeConstructor::Map, _) => Ok(()),
            other => Err(Self::boxed(
                type_unification_error(
                    self.file_path.clone(),
                    left.span(),
                    "indexable value (Array/List/Tuple/Map)",
                    &TypeEnv::try_to_runtime(&other, &TypeSubst::empty())
                        .map(|ty| ty.type_name())
                        .unwrap_or_else(|_| display_infer_type(&other, &self.interner)),
                )
                .with_secondary_label(left.span(), "indexed value is known at compile time")
                .with_help("index only arrays, lists, tuples, or maps"),
            )),
        }
    }

    pub(super) fn validate_boolean_expression(
        &self,
        expression: &Expression,
        context: &str,
    ) -> CompileResult<()> {
        self.validate_runtime_expected_type(
            &RuntimeType::Bool,
            expression,
            &format!("{context} is known at compile time"),
            "use a Bool expression, or make the condition/guard explicitly boolean".to_string(),
        )
    }

    pub(super) fn compile_function_literal(
        &mut self,
        expr_id: ExprId,
        parameters: &[Symbol],
        parameters_types: &[Option<TypeExpr>],
        return_type: &Option<TypeExpr>,
        effects: &[crate::syntax::effect_expr::EffectExpr],
        body: &Block,
    ) -> CompileResult<()> {
        if let Some(name) = Self::find_duplicate_name(parameters) {
            let name_str = self.sym(name);
            return Err(Self::boxed(Diagnostic::make_error(
                &DUPLICATE_PARAMETER,
                &[name_str],
                self.file_path.clone(),
                Span::new(Position::default(), Position::default()),
            )));
        }

        // The name a caller gave this function, before a lambda inside its
        // body takes it.
        let name = self.pipe_sites.next_function_name.take();
        self.enter_scope();

        for (index, param) in parameters.iter().enumerate() {
            self.symbol_table.define(*param, Span::default());
            if let Some(Some(param_ty)) = parameters_types.get(index)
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

        let param_effect_rows = self.build_param_effect_rows(parameters, parameters_types);
        let compiled = self.with_function_context_with_param_effect_rows(
            parameters.len(),
            effects,
            param_effect_rows,
            |compiler| {
                compiler.with_last_uses(body, |compiler| compiler.compile_block_with_tail(body))
            },
        );
        if let Err(error) = compiled {
            // Close the lambda's scope before reporting, or its parameters stay
            // visible to every function compiled after it (KI-142).
            let _ = self.leave_scope();
            return Err(error);
        }

        if self.block_has_value_tail(body) {
            if self.is_last_instruction(OpCode::OpPop) {
                self.replace_last_pop_with_return();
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

        let free_symbols = self.symbol_table.free_symbols.clone();

        for free in &free_symbols {
            if free.symbol_scope == SymbolScope::Local {
                self.mark_captured_in_current_function(free.index);
            }
        }

        let num_locals = self.symbol_table.num_definitions;

        let (instructions, locations, files, effect_summary) = self.leave_scope();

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
            (files, crate::bytecode::debug_info::Location { file_id, span: body.span() })
        };
        let (files, boundary_location) = boundary_location;

        for free in &free_symbols {
            self.load_symbol(free);
        }

        let runtime_contract = {
            let contract = FnContract {
                type_params: vec![],
                params: parameters_types.to_vec(),
                ret: return_type.clone(),
                effects: effects.to_vec(),
            };
            self.contextual_function_contracts
                .get(&expr_id)
                .cloned()
                .or_else(|| self.to_runtime_contract(&contract))
        };

        let function_debug_info = {
            let info = FunctionDebugInfo::new(None, files, locations)
                .with_boundary_location(Some(boundary_location))
                .with_effect_summary(effect_summary);
            self.pipe_sites.next_function_name = name;
            self.with_function_debug_tables(info, &free_symbols)
        };
        let fn_idx = self.add_constant(Value::Function(Arc::new(
            CompiledFunction::new(
                instructions,
                num_locals,
                parameters.len(),
                Some(function_debug_info),
            )
            .with_contract(runtime_contract),
        )));

        self.emit_closure_index(fn_idx, free_symbols.len());

        Ok(())
    }

    /// Compile `expr` inside a synthesized zero-argument closure that is invoked
    /// immediately (an IIFE: `OpClosure idx 0` then `OpCall 0`), leaving the
    /// expression's value on the stack just like [`compile_expression`].
    ///
    /// At file/top-level scope there is no enclosing function, so any transient
    /// binding an expression introduces (a `match` scrutinee temp, its arm
    /// pattern bindings) would otherwise be allocated in the *global* namespace —
    /// the scrutinee temp as an unmappable anonymous global, and arm bindings as
    /// `Local`s indexed off the main frame's `base_pointer == 0`, aliasing the
    /// operand stack. Running the expression inside this synthetic frame makes
    /// those transients proper locals of the closure's own frame, fixing both the
    /// "missing global mapping" link error and the silent base-0 miscompile.
    ///
    /// The wrapped node is compiled as-is (same `ExprId`s), so `hm_expr_types`
    /// lookups during codegen still resolve. At true top level the body resolves
    /// outer names as globals (`OpGetGlobal`, frame-independent), so the closure
    /// captures no free variables.
    pub(super) fn compile_expression_in_synthetic_frame(
        &mut self,
        expr: &Expression,
    ) -> CompileResult<()> {
        self.enter_scope();

        let compiled = self.with_function_context_with_param_effect_rows(
            0,
            &[],
            std::collections::HashMap::new(),
            |compiler| compiler.compile_non_tail_expression(expr),
        );
        if let Err(error) = compiled {
            let _ = self.leave_scope();
            return Err(error);
        }

        if !self.is_last_instruction(OpCode::OpReturnValue)
            && !self.is_last_instruction(OpCode::OpReturnLocal)
        {
            self.emit(OpCode::OpReturnCheck, &[]);
            self.emit(OpCode::OpReturnValue, &[]);
        }

        let free_symbols = self.symbol_table.free_symbols.clone();
        for free in &free_symbols {
            if free.symbol_scope == SymbolScope::Local {
                self.mark_captured_in_current_function(free.index);
            }
        }
        debug_assert!(
            free_symbols.is_empty(),
            "a top-level synthetic frame should capture no free variables"
        );

        let num_locals = self.symbol_table.num_definitions;
        let (instructions, locations, files, effect_summary) = self.leave_scope();

        let (files, boundary_location) = {
            let mut files = files;
            let file_id = files
                .iter()
                .position(|file| file == &self.file_path)
                .map(|index| index as u32)
                .unwrap_or_else(|| {
                    files.push(self.file_path.clone());
                    (files.len() - 1) as u32
                });
            (files, crate::bytecode::debug_info::Location { file_id, span: expr.span() })
        };

        for free in &free_symbols {
            self.load_symbol(free);
        }

        let function_debug_info = {
            let info = FunctionDebugInfo::new(None, files, locations)
                .with_boundary_location(Some(boundary_location))
                .with_effect_summary(effect_summary);
            self.with_function_debug_tables(info, &free_symbols)
        };
        let fn_idx = self.add_constant(Value::Function(Arc::new(CompiledFunction::new(
            instructions,
            num_locals,
            0,
            Some(function_debug_info),
        ))));

        self.emit_closure_index(fn_idx, free_symbols.len());
        self.emit(OpCode::OpCall, &[0]);

        Ok(())
    }

    pub(super) fn compile_interpolated_string(
        &mut self,
        parts: &[StringPart],
    ) -> CompileResult<()> {
        if parts.is_empty() {
            // Empty interpolated string - just push an empty string
            let idx = self.add_constant(Value::String(String::new().into()));
            self.emit_constant_index(idx);
            return Ok(());
        }

        // Compile the first part
        match &parts[0] {
            StringPart::Literal(s) => {
                let idx = self.add_constant(Value::String(s.clone().into()));
                self.emit_constant_index(idx);
            }
            StringPart::Interpolation(expression) => {
                self.compile_non_tail_expression(expression)?;
                self.emit(OpCode::OpToString, &[]);
            }
        }

        // Compile remaining parts, concatenating each with OpAdd
        for part in &parts[1..] {
            match part {
                StringPart::Literal(s) => {
                    let idx = self.add_constant(Value::String(s.clone().into()));
                    self.emit_constant_index(idx);
                }
                StringPart::Interpolation(expression) => {
                    self.compile_non_tail_expression(expression)?;
                    self.emit(OpCode::OpToString, &[]);
                }
            }
            self.emit(OpCode::OpAdd, &[]);
        }

        Ok(())
    }

    /// Compiles a branch of an `if`, whose value is the `if`'s own.
    fn compile_branch(&mut self, block: &Block) -> CompileResult<()> {
        self.in_block_scope(|compiler| {
            if compiler.in_tail_position {
                compiler.compile_block_with_tail(block)
            } else {
                compiler.compile_block(block)
            }
        })
    }

    pub(super) fn compile_if_expression(
        &mut self,
        condition: &Expression,
        consequence: &Block,
        alternative: &Option<Block>,
    ) -> CompileResult<()> {
        self.validate_boolean_expression(condition, "if condition")?;
        let condition_jump = self.compile_jump_not_truthy_condition(condition)?;

        let consequence_has_value = self.block_has_value_tail(consequence);
        // Consequence branch inherits tail position
        self.compile_branch(consequence)?;

        if consequence_has_value {
            if self.is_last_instruction(OpCode::OpPop) {
                self.remove_last_pop();
            }
        } else {
            self.emit(OpCode::OpUnit, &[]);
        }

        let jump_pos = self.emit(OpCode::OpJump, &[9999]);
        self.change_operand(condition_jump.position, self.current_instructions().len());

        // Pop the condition value that was left on stack when we jumped here
        // (OpJumpNotTruthy keeps value on stack when jumping for short-circuit support)
        if condition_jump.leaves_condition_on_jump {
            self.emit(OpCode::OpPop, &[]);
        }

        // Alternative branch also inherits tail position
        if let Some(alt) = alternative {
            let alternative_has_value = self.block_has_value_tail(alt);
            self.compile_branch(alt)?;

            if alternative_has_value {
                if self.is_last_instruction(OpCode::OpPop) {
                    self.remove_last_pop();
                }
            } else {
                self.emit(OpCode::OpUnit, &[]);
            }
        } else {
            self.emit(OpCode::OpUnit, &[]);
        }

        self.change_operand(jump_pos, self.current_instructions().len());
        Ok(())
    }

    pub(super) fn compile_match_expression(
        &mut self,
        scrutinee: &Expression,
        arms: &[MatchArm],
        _match_span: Span,
    ) -> CompileResult<()> {
        // Exhaustiveness and redundant-arm checks are handled by the
        // matrix coverage checker in HM inference (Proposal 0166).
        // Any diagnostic emitted there reaches this point through
        // `hm_diagnostics`, so nothing to do here.
        // Optimisation: if the scrutinee is a simple consumable local used exactly once AND
        // every arm is a simple ADT pattern (no guards, arity ≤ 2, all-identifier/wildcard
        // fields, known constructor), skip the temp variable entirely.
        //
        // Instead, each arm emits `OpIsAdtJumpLocal(local_idx, …)` which peeks at the local
        // slot without cloning (Rc strong_count stays 1), then on match emits
        // `OpConsumeLocal(local_idx)` to move the value to the stack — so `Rc::try_unwrap`
        // succeeds in `OpAdtFields2`, moving fields without any clone/drop overhead.
        let consume_local_idx: Option<usize> = if self.all_arms_simple_adt(arms) {
            self.scrutinee_as_simple_consumable_local(scrutinee)
                .filter(|idx| *idx <= MAX_SHORT_LOCAL)
        } else {
            None
        };

        // Compile scrutinee once and store it in a temp symbol (standard path only).
        // Keep it in the current scope so top-level matches use globals, not stack-backed locals.
        let temp_symbol: Option<Binding> = if consume_local_idx.is_none() {
            self.compile_non_tail_expression(scrutinee)?;
            let sym = self.symbol_table.define_temp();
            match sym.symbol_scope {
                SymbolScope::Global => {
                    self.emit(OpCode::OpSetGlobal, &[sym.index]);
                }
                SymbolScope::Local => {
                    self.emit(OpCode::OpSetLocal, &[sym.index]);
                }
                _ => {
                    return Err(Self::boxed(Diagnostic::make_error(
                        &ICE_TEMP_SYMBOL_MATCH,
                        &[],
                        self.file_path.clone(),
                        Span::new(Position::default(), Position::default()),
                    )));
                }
            };
            Some(sym)
        } else {
            None
        };

        let mut end_jumps = Vec::new();
        let mut next_arm_jumps: Vec<ConditionalJump> = Vec::new();

        // Compile each arm
        for arm in arms {
            if !next_arm_jumps.is_empty() {
                let pop_start = self.current_instructions().len();
                let arm_start = if next_arm_jumps.iter().any(|jump| jump.leaves_condition_on_jump) {
                    self.emit(OpCode::OpPop, &[]);
                    self.current_instructions().len()
                } else {
                    pop_start
                };
                for jump in next_arm_jumps.drain(..) {
                    let target = if jump.leaves_condition_on_jump { pop_start } else { arm_start };
                    self.patch_cond_jump(&jump, target);
                }
            }

            // Fast path: Constructor patterns with all-identifier/wildcard fields,
            // arity ≤ 2, a known constructor, and no guard.
            // When `consume_local_idx` is set, uses OpIsAdtJumpLocal which avoids cloning
            // and keeps Rc strong_count == 1 so OpAdtFields2's Rc::try_unwrap succeeds.
            let mut arm_next_jumps = if arm.guard.is_none()
                && let Pattern::Constructor { name, fields, span: pat_span } = &arm.pattern
                && Self::is_simple_adt_pattern(fields)
                && self
                    .adt_registry
                    .lookup_constructor(*name)
                    .is_some_and(|info| info.arity == fields.len())
            {
                self.enter_block_scope();
                let jump = if let Some(local_idx) = consume_local_idx {
                    self.compile_adt_arm_simple_local(name, fields, *pat_span, local_idx)?
                } else {
                    self.compile_adt_arm_simple(
                        name,
                        fields,
                        *pat_span,
                        temp_symbol.as_ref().expect("temp_symbol must exist for standard path"),
                    )?
                };
                vec![jump]
            } else {
                // General path: separate check + bind.
                let ts = temp_symbol.as_ref().expect("temp_symbol must exist for general path");
                let jumps = self.compile_pattern_check(ts, &arm.pattern)?;
                self.enter_block_scope();
                self.compile_pattern_bind(ts, &arm.pattern)?;
                jumps
            };

            // Guard runs only after a successful pattern match and in the arm binding scope.
            if let Some(guard) = &arm.guard {
                self.validate_boolean_expression(guard, "match guard")?;
                arm_next_jumps.push(self.compile_jump_not_truthy_condition(guard)?);
            }

            // Compute arm-binding-specific use counts so that bindings used exactly
            // once in the arm body (e.g. `left`, `right` in a Node pattern) are emitted
            // as `OpConsumeLocal` instead of `OpGetLocal`, keeping Rc strong_count == 1
            // and enabling `Rc::try_unwrap` to succeed in `OpAdtFields2` / `OpAdtField`.
            //
            // Only the arm's *own* bindings may take their count from the arm body.
            // For anything declared outside, the arm body is one branch of the
            // function, not the whole of it: a binding read once here may be read
            // again after the match, and consuming it there leaves the slot
            // `Uninit` for that later read (KI-001). Merging those outer symbols
            // with `or_insert` was exactly that mistake — when the outer map had no
            // entry for them, the arm-local count of 1 became the whole-function
            // count.
            //
            // `enter_block_scope` and `compile_pattern_bind` have already run, so
            // the arm's pattern bindings are the ones in the current scope, and
            // `exists_in_current_scope` distinguishes them.
            let merged_counts = {
                let outer_clone = self.current_consumable_local_use_counts().cloned();
                if let Some(mut merged) = outer_clone {
                    let mut arm_body_counts: HashMap<Symbol, usize> = HashMap::new();
                    self.collect_consumable_param_uses(&arm.body, &mut arm_body_counts);
                    for (sym, count) in arm_body_counts {
                        if self.symbol_table.exists_in_current_scope(sym) {
                            merged.entry(sym).or_insert(count);
                        }
                    }
                    Some(merged)
                } else {
                    None
                }
            };
            self.emit_site(crate::bytecode::debug_info::SiteKind::MatchArm, arm.body.span());
            let in_tail = self.in_tail_position;
            if let Some(counts) = merged_counts {
                self.with_consumable_local_use_counts(counts, |compiler| -> CompileResult<()> {
                    if in_tail {
                        compiler.with_tail_position(true, |c| c.compile_expression(&arm.body))
                    } else {
                        compiler.compile_expression(&arm.body)
                    }
                })?;
            } else if in_tail {
                self.with_tail_position(true, |compiler| compiler.compile_expression(&arm.body))?;
            } else {
                self.compile_expression(&arm.body)?;
            }
            self.leave_block_scope();

            // Jump to end after executing this arm's body.
            end_jumps.push(self.emit(OpCode::OpJump, &[9999]));
            next_arm_jumps = arm_next_jumps;
        }

        // If no arm matched (or all guards failed), leave a sentinel value on stack.
        if !next_arm_jumps.is_empty() {
            let pop_start = self.current_instructions().len();
            let no_match_start = if next_arm_jumps.iter().any(|jump| jump.leaves_condition_on_jump)
            {
                self.emit(OpCode::OpPop, &[]);
                self.current_instructions().len()
            } else {
                pop_start
            };
            for jump in next_arm_jumps {
                let target = if jump.leaves_condition_on_jump { pop_start } else { no_match_start };
                self.patch_cond_jump(&jump, target);
            }
        }
        self.emit(OpCode::OpNone, &[]);

        // Patch all end jumps to point here
        for jump_pos in end_jumps {
            self.change_operand(jump_pos, self.current_instructions().len());
        }

        Ok(())
    }

    fn compile_pattern_check(
        &mut self,
        scrutinee: &Binding,
        pattern: &Pattern,
    ) -> CompileResult<Vec<ConditionalJump>> {
        match pattern {
            Pattern::Wildcard { .. } => {
                // Wildcard always matches, so we never jump to next arm
                // Emit OpTrue and OpJumpNotTruthy (which will never jump)
                // Actually, for wildcard we should always execute this arm
                // So we return a dummy jump position that will never be used
                // For simplicity, emit a condition that's always true
                self.emit(OpCode::OpTrue, &[]);
                Ok(vec![ConditionalJump {
                    position: self.emit(OpCode::OpJumpNotTruthy, &[9999]),
                    leaves_condition_on_jump: true,
                    first_operand: None,
                }])
            }
            Pattern::Literal { expression, .. } => {
                // Push pattern value onto stack: [scrutinee, pattern]
                // OpEqual compares and pushes boolean: [result]
                // OpJumpNotTruthy jumps when false (no match), continues when true (match)
                self.load_symbol(scrutinee);
                self.compile_non_tail_expression(expression)?;
                Ok(vec![
                    self.emit_conditional_jump_not_truthy_for_compiled_comparison(OpCode::OpEqual),
                ])
            }
            Pattern::None { .. } => {
                // Check if scrutinee is None
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpNone, &[]);
                Ok(vec![
                    self.emit_conditional_jump_not_truthy_for_compiled_comparison(OpCode::OpEqual),
                ])
            }
            Pattern::Some { pattern: inner, .. } => {
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpIsSome, &[]);
                let mut jumps = vec![ConditionalJump {
                    position: self.emit(OpCode::OpJumpNotTruthy, &[9999]),
                    leaves_condition_on_jump: true,
                    first_operand: None,
                }];

                match inner.as_ref() {
                    Pattern::Wildcard { .. } | Pattern::Identifier { .. } => Ok(jumps),
                    _ => {
                        let inner_symbol = self.symbol_table.define_temp();
                        self.load_symbol(scrutinee);
                        self.emit(OpCode::OpUnwrapSome, &[]);
                        match inner_symbol.symbol_scope {
                            SymbolScope::Global => {
                                self.emit(OpCode::OpSetGlobal, &[inner_symbol.index]);
                            }
                            SymbolScope::Local => {
                                self.emit(OpCode::OpSetLocal, &[inner_symbol.index]);
                            }
                            _ => {
                                return Err(Self::boxed(Diagnostic::make_error(
                                    &ICE_TEMP_SYMBOL_SOME_PATTERN,
                                    &[],
                                    self.file_path.clone(),
                                    Span::new(Position::default(), Position::default()),
                                )));
                            }
                        }
                        let inner_jumps = self.compile_pattern_check(&inner_symbol, inner)?;
                        jumps.extend(inner_jumps);
                        Ok(jumps)
                    }
                }
            }
            Pattern::Left { pattern: inner, .. } => {
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpIsLeft, &[]);

                let mut jumps = vec![ConditionalJump {
                    position: self.emit(OpCode::OpJumpNotTruthy, &[9999]),
                    leaves_condition_on_jump: true,
                    first_operand: None,
                }];

                match inner.as_ref() {
                    Pattern::Wildcard { .. } | Pattern::Identifier { .. } => Ok(jumps),
                    _ => {
                        let inner_symbol = self.symbol_table.define_temp();
                        self.load_symbol(scrutinee);
                        self.emit(OpCode::OpUnwrapLeft, &[]);

                        match inner_symbol.symbol_scope {
                            SymbolScope::Global => {
                                self.emit(OpCode::OpSetGlobal, &[inner_symbol.index]);
                            }
                            SymbolScope::Local => {
                                self.emit(OpCode::OpSetLocal, &[inner_symbol.index]);
                            }
                            _ => {
                                return Err(Self::boxed(Diagnostic::make_error(
                                    &ICE_TEMP_SYMBOL_LEFT_PATTERN,
                                    &[],
                                    self.file_path.clone(),
                                    Span::new(Position::default(), Position::default()),
                                )));
                            }
                        }

                        let inner_jumps = self.compile_pattern_check(&inner_symbol, inner)?;
                        jumps.extend(inner_jumps);
                        Ok(jumps)
                    }
                }
            }
            Pattern::Right { pattern: inner, .. } => {
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpIsRight, &[]);

                let mut jumps = vec![ConditionalJump {
                    position: self.emit(OpCode::OpJumpNotTruthy, &[9999]),
                    leaves_condition_on_jump: true,
                    first_operand: None,
                }];

                match inner.as_ref() {
                    Pattern::Wildcard { .. } | Pattern::Identifier { .. } => Ok(jumps),
                    _ => {
                        let inner_symbol = self.symbol_table.define_temp();
                        self.load_symbol(scrutinee);
                        self.emit(OpCode::OpUnwrapRight, &[]);

                        match inner_symbol.symbol_scope {
                            SymbolScope::Global => {
                                self.emit(OpCode::OpSetGlobal, &[inner_symbol.index]);
                            }
                            SymbolScope::Local => {
                                self.emit(OpCode::OpSetLocal, &[inner_symbol.index]);
                            }
                            _ => {
                                return Err(Self::boxed(Diagnostic::make_error(
                                    &ICE_TEMP_SYMBOL_RIGHT_PATTERN,
                                    &[],
                                    self.file_path.clone(),
                                    Span::new(Position::default(), Position::default()),
                                )));
                            }
                        }

                        let inner_jumps = self.compile_pattern_check(&inner_symbol, inner)?;
                        jumps.extend(inner_jumps);
                        Ok(jumps)
                    }
                }
            }
            Pattern::Identifier { .. } => {
                // Identifier patterns always match; value binding is performed in
                // `compile_pattern_bind` after a successful check.
                self.emit(OpCode::OpTrue, &[]);
                Ok(vec![ConditionalJump {
                    position: self.emit(OpCode::OpJumpNotTruthy, &[9999]),
                    leaves_condition_on_jump: true,
                    first_operand: None,
                }])
            }
            Pattern::EmptyList { .. } => {
                // Check if scrutinee is an empty list
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpIsEmptyList, &[]);
                Ok(vec![ConditionalJump {
                    position: self.emit(OpCode::OpJumpNotTruthy, &[9999]),
                    leaves_condition_on_jump: true,
                    first_operand: None,
                }])
            }
            Pattern::Cons { head, tail, .. } => {
                // Check if scrutinee is a non-empty cons cell
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpIsCons, &[]);
                let mut jumps = vec![ConditionalJump {
                    position: self.emit(OpCode::OpJumpNotTruthy, &[9999]),
                    leaves_condition_on_jump: true,
                    first_operand: None,
                }];

                // Check head pattern
                let head_symbol = self.symbol_table.define_temp();
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpConsHead, &[]);

                match head_symbol.symbol_scope {
                    SymbolScope::Global => {
                        self.emit(OpCode::OpSetGlobal, &[head_symbol.index]);
                    }
                    SymbolScope::Local => {
                        self.emit(OpCode::OpSetLocal, &[head_symbol.index]);
                    }
                    _ => {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &ICE_TEMP_SYMBOL_MATCH,
                            &[],
                            self.file_path.clone(),
                            Span::new(Position::default(), Position::default()),
                        )));
                    }
                }
                match head.as_ref() {
                    Pattern::Wildcard { .. } | Pattern::Identifier { .. } => {}
                    _ => {
                        let head_jumps = self.compile_pattern_check(&head_symbol, head)?;
                        jumps.extend(head_jumps);
                    }
                }

                // Check tail pattern
                let tail_symbol = self.symbol_table.define_temp();
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpConsTail, &[]);

                match tail_symbol.symbol_scope {
                    SymbolScope::Global => {
                        self.emit(OpCode::OpSetGlobal, &[tail_symbol.index]);
                    }
                    SymbolScope::Local => {
                        self.emit(OpCode::OpSetLocal, &[tail_symbol.index]);
                    }
                    _ => {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &ICE_TEMP_SYMBOL_MATCH,
                            &[],
                            self.file_path.clone(),
                            Span::new(Position::default(), Position::default()),
                        )));
                    }
                }
                match tail.as_ref() {
                    Pattern::Wildcard { .. } | Pattern::Identifier { .. } => {}
                    _ => {
                        let tail_jumps = self.compile_pattern_check(&tail_symbol, tail)?;
                        jumps.extend(tail_jumps);
                    }
                }

                Ok(jumps)
            }
            // @KI-229: `()` is the unit pattern, which unit always matches.
            Pattern::Tuple { elements, .. } if elements.is_empty() => Ok(Vec::new()),
            Pattern::Tuple { elements, .. } => {
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpIsTuple, &[]);
                let mut jumps = vec![ConditionalJump {
                    position: self.emit(OpCode::OpJumpNotTruthy, &[9999]),
                    leaves_condition_on_jump: true,
                    first_operand: None,
                }];

                for (index, element) in elements.iter().enumerate() {
                    match element {
                        Pattern::Wildcard { .. } | Pattern::Identifier { .. } => continue,
                        _ => {}
                    }
                    let inner_symbol = self.symbol_table.define_temp();
                    self.load_symbol(scrutinee);
                    self.emit(OpCode::OpTupleIndex, &[index]);
                    match inner_symbol.symbol_scope {
                        SymbolScope::Global => {
                            self.emit(OpCode::OpSetGlobal, &[inner_symbol.index]);
                        }
                        SymbolScope::Local => {
                            self.emit(OpCode::OpSetLocal, &[inner_symbol.index]);
                        }
                        _ => {
                            return Err(Self::boxed(Diagnostic::make_error(
                                &ICE_TEMP_SYMBOL_MATCH,
                                &[],
                                self.file_path.clone(),
                                Span::new(Position::default(), Position::default()),
                            )));
                        }
                    }
                    let inner_jumps = self.compile_pattern_check(&inner_symbol, element)?;
                    jumps.extend(inner_jumps);
                }

                Ok(jumps)
            }
            Pattern::Constructor { name, fields, span } => {
                // 1. Check if this is a known constructor
                let Some(constructor_info) = self.lookup_constructor_resolved(*name) else {
                    // Before reporting unknown constructor, check for cross-module access
                    // via a qualified name (e.g. Module.Ctor used in a pattern).
                    if let Some((member_name, qualifier)) =
                        self.module_constructor_boundary_from_qualified_identifier(*name)
                    {
                        if self.strict_mode {
                            return Err(Self::boxed(
                                cross_module_constructor_access_error(
                                    *span,
                                    member_name.as_str(),
                                    qualifier.as_str(),
                                )
                                .with_file(self.file_path.clone()),
                            ));
                        }
                        self.warnings.push(
                            cross_module_constructor_access_warning(
                                *span,
                                member_name.as_str(),
                                qualifier.as_str(),
                            )
                            .with_file(self.file_path.clone()),
                        );
                    }
                    let name_str = self.interner.resolve(*name).to_string();
                    return Err(Self::boxed(
                        diagnostic_for(&UNKNOWN_CONSTRUCTOR)
                            .with_span(*span)
                            .with_message(format!("Unknown constructor `{}`.", name_str)),
                    ));
                };

                if fields.len() != constructor_info.arity {
                    let name_str = self.interner.resolve(*name).to_string();
                    return Err(Self::boxed(
                        constructor_pattern_arity_mismatch(
                            *span,
                            &name_str,
                            constructor_info.arity,
                            fields.len(),
                        )
                        .with_file(self.file_path.clone()),
                    ));
                }

                // tag_idx not used in check
                let _ = constructor_info.tag_idx;

                // 2. Load scrutinee, emit OpIsAdt with constructor name constant
                self.load_symbol(scrutinee);
                let constructor_name = self.interner.resolve(*name).to_string();
                let const_idx = self.add_constant(Value::String(Rc::new(constructor_name.clone())));
                self.emit(OpCode::OpIsAdt, &[const_idx]);

                let mut jumps = vec![ConditionalJump {
                    position: self.emit(OpCode::OpJumpNotTruthy, &[9999]),
                    leaves_condition_on_jump: true,
                    first_operand: None,
                }];

                // 3. For each non-wildcard/non-identifier field pattern, extract and sub-check
                for (field_idx, field_pat) in fields.iter().enumerate() {
                    if matches!(field_pat, Pattern::Wildcard { .. } | Pattern::Identifier { .. }) {
                        continue;
                    }

                    let inner_symbol = self.symbol_table.define_temp();
                    self.load_symbol(scrutinee);
                    self.emit(OpCode::OpAdtField, &[field_idx]);

                    match inner_symbol.symbol_scope {
                        SymbolScope::Global => {
                            self.emit(OpCode::OpSetGlobal, &[inner_symbol.index]);
                        }
                        SymbolScope::Local => {
                            self.emit(OpCode::OpSetLocal, &[inner_symbol.index]);
                        }
                        _ => {
                            return Err(Self::boxed(Diagnostic::make_error(
                                &ICE_TEMP_SYMBOL_MATCH,
                                &[],
                                self.file_path.clone(),
                                Span::new(Position::default(), Position::default()),
                            )));
                        }
                    }
                    let inner_jumps = self.compile_pattern_check(&inner_symbol, field_pat)?;
                    jumps.extend(inner_jumps);
                }

                Ok(jumps)
            }
            Pattern::NamedConstructor { .. } => {
                unreachable!(
                    "named-field pattern must be desugared during type inference \
                     (proposal 0152 Phase 3)"
                );
            }
        }
    }

    pub(super) fn compile_pattern_bind(
        &mut self,
        scrutinee: &Binding,
        pattern: &Pattern,
    ) -> CompileResult<()> {
        match pattern {
            Pattern::Identifier { name, span } => {
                self.load_symbol(scrutinee);
                let symbol = self.symbol_table.define(*name, *span);
                match symbol.symbol_scope {
                    SymbolScope::Global => {
                        self.emit(OpCode::OpSetGlobal, &[symbol.index]);
                    }
                    SymbolScope::Local => {
                        self.emit(OpCode::OpSetLocal, &[symbol.index]);
                    }
                    _ => {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &ICE_SYMBOL_SCOPE_PATTERN,
                            &[],
                            self.file_path.clone(),
                            Span::new(Position::default(), Position::default()),
                        )));
                    }
                };
            }
            Pattern::Some { pattern: inner, .. } => {
                let inner_symbol = self.symbol_table.define_temp();
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpUnwrapSome, &[]);
                match inner_symbol.symbol_scope {
                    SymbolScope::Global => {
                        self.emit(OpCode::OpSetGlobal, &[inner_symbol.index]);
                    }
                    SymbolScope::Local => {
                        self.emit(OpCode::OpSetLocal, &[inner_symbol.index]);
                    }
                    _ => {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &ICE_TEMP_SYMBOL_SOME_BINDING,
                            &[],
                            self.file_path.clone(),
                            Span::new(Position::default(), Position::default()),
                        )));
                    }
                }
                self.compile_pattern_bind(&inner_symbol, inner)?;
            }
            // Either type pattern bindings
            Pattern::Left { pattern: inner, .. } => {
                let inner_symbol = self.symbol_table.define_temp();
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpUnwrapLeft, &[]);

                match inner_symbol.symbol_scope {
                    SymbolScope::Global => {
                        self.emit(OpCode::OpSetGlobal, &[inner_symbol.index]);
                    }
                    SymbolScope::Local => {
                        self.emit(OpCode::OpSetLocal, &[inner_symbol.index]);
                    }
                    _ => {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &ICE_TEMP_SYMBOL_LEFT_BINDING,
                            &[],
                            self.file_path.clone(),
                            Span::new(Position::default(), Position::default()),
                        )));
                    }
                }
                self.compile_pattern_bind(&inner_symbol, inner)?;
            }
            Pattern::Right { pattern: inner, .. } => {
                let inner_symbol = self.symbol_table.define_temp();
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpUnwrapRight, &[]);
                match inner_symbol.symbol_scope {
                    SymbolScope::Global => {
                        self.emit(OpCode::OpSetGlobal, &[inner_symbol.index]);
                    }
                    SymbolScope::Local => {
                        self.emit(OpCode::OpSetLocal, &[inner_symbol.index]);
                    }
                    _ => {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &ICE_TEMP_SYMBOL_RIGHT_BINDING,
                            &[],
                            self.file_path.clone(),
                            Span::new(Position::default(), Position::default()),
                        )));
                    }
                }
                self.compile_pattern_bind(&inner_symbol, inner)?;
            }
            Pattern::EmptyList { .. } => {}
            Pattern::Cons { head, tail, .. } => {
                // Bind head
                let head_symbol = self.symbol_table.define_temp();
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpConsHead, &[]);
                match head_symbol.symbol_scope {
                    SymbolScope::Global => {
                        self.emit(OpCode::OpSetGlobal, &[head_symbol.index]);
                    }
                    SymbolScope::Local => {
                        self.emit(OpCode::OpSetLocal, &[head_symbol.index]);
                    }
                    _ => {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &ICE_TEMP_SYMBOL_MATCH,
                            &[],
                            self.file_path.clone(),
                            Span::new(Position::default(), Position::default()),
                        )));
                    }
                }
                self.compile_pattern_bind(&head_symbol, head)?;

                // Bind tail
                let tail_symbol = self.symbol_table.define_temp();
                self.load_symbol(scrutinee);
                self.emit(OpCode::OpConsTail, &[]);
                match tail_symbol.symbol_scope {
                    SymbolScope::Global => {
                        self.emit(OpCode::OpSetGlobal, &[tail_symbol.index]);
                    }
                    SymbolScope::Local => {
                        self.emit(OpCode::OpSetLocal, &[tail_symbol.index]);
                    }
                    _ => {
                        return Err(Self::boxed(Diagnostic::make_error(
                            &ICE_TEMP_SYMBOL_MATCH,
                            &[],
                            self.file_path.clone(),
                            Span::new(Position::default(), Position::default()),
                        )));
                    }
                }
                self.compile_pattern_bind(&tail_symbol, tail)?;
            }
            Pattern::Tuple { elements, .. } => {
                for (index, element) in elements.iter().enumerate() {
                    let inner_symbol = self.symbol_table.define_temp();
                    self.load_symbol(scrutinee);
                    self.emit(OpCode::OpTupleIndex, &[index]);
                    match inner_symbol.symbol_scope {
                        SymbolScope::Global => {
                            self.emit(OpCode::OpSetGlobal, &[inner_symbol.index]);
                        }
                        SymbolScope::Local => {
                            self.emit(OpCode::OpSetLocal, &[inner_symbol.index]);
                        }
                        _ => {
                            return Err(Self::boxed(Diagnostic::make_error(
                                &ICE_TEMP_SYMBOL_MATCH,
                                &[],
                                self.file_path.clone(),
                                Span::new(Position::default(), Position::default()),
                            )));
                        }
                    }
                    self.compile_pattern_bind(&inner_symbol, element)?;
                }
            }
            Pattern::Wildcard { .. } | Pattern::Literal { .. } | Pattern::None { .. } => {}
            Pattern::Constructor { name, fields, span } => {
                let Some(constructor_info) = self.lookup_constructor_resolved(*name) else {
                    // Before reporting unknown constructor, check for cross-module access
                    // via a qualified name (e.g. Module.Ctor used in a pattern).
                    if let Some((member_name, qualifier)) =
                        self.module_constructor_boundary_from_qualified_identifier(*name)
                    {
                        if self.strict_mode {
                            return Err(Self::boxed(
                                cross_module_constructor_access_error(
                                    *span,
                                    member_name.as_str(),
                                    qualifier.as_str(),
                                )
                                .with_file(self.file_path.clone()),
                            ));
                        }
                        self.warnings.push(
                            cross_module_constructor_access_warning(
                                *span,
                                member_name.as_str(),
                                qualifier.as_str(),
                            )
                            .with_file(self.file_path.clone()),
                        );
                    }
                    let name_str = self.interner.resolve(*name).to_string();
                    return Err(Self::boxed(
                        diagnostic_for(&UNKNOWN_CONSTRUCTOR)
                            .with_span(*span)
                            .with_message(format!("Unknown constructor `{}`.", name_str)),
                    ));
                };
                if fields.len() != constructor_info.arity {
                    let name_str = self.interner.resolve(*name).to_string();
                    return Err(Self::boxed(
                        constructor_pattern_arity_mismatch(
                            *span,
                            &name_str,
                            constructor_info.arity,
                            fields.len(),
                        )
                        .with_file(self.file_path.clone()),
                    ));
                }

                for (field_idx, field_pat) in fields.iter().enumerate() {
                    if matches!(field_pat, Pattern::Wildcard { .. }) {
                        continue;
                    }

                    let inner_symbol = self.symbol_table.define_temp();
                    self.load_symbol(scrutinee);
                    self.emit(OpCode::OpAdtField, &[field_idx]);

                    match inner_symbol.symbol_scope {
                        SymbolScope::Global => {
                            self.emit(OpCode::OpSetGlobal, &[inner_symbol.index]);
                        }
                        SymbolScope::Local => {
                            self.emit(OpCode::OpSetLocal, &[inner_symbol.index]);
                        }
                        _ => {
                            return Err(Self::boxed(Diagnostic::make_error(
                                &ICE_TEMP_SYMBOL_MATCH,
                                &[],
                                self.file_path.clone(),
                                Span::new(Position::default(), Position::default()),
                            )));
                        }
                    }
                    self.compile_pattern_bind(&inner_symbol, field_pat)?;
                }
            }
            Pattern::NamedConstructor { .. } => {
                unreachable!(
                    "named-field pattern must be desugared during type inference \
                     (proposal 0152 Phase 3)"
                );
            }
        }
        Ok(())
    }

    fn try_emit_primop_call(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
    ) -> CompileResult<bool> {
        let Expression::Identifier { name, .. } = function else {
            return Ok(false);
        };

        // Exposed Flux stdlib functions shadow primops only when the exposed
        // binding currently resolves to a real value. This keeps stale or
        // non-value exports from blocking bare primop names.
        if let Some(&qualified) = self.exposed_bindings.get(name)
            && self.resolve_visible_symbol(qualified).is_some()
        {
            return Ok(false);
        }

        // Shadowed names must resolve through the regular call path.
        if self.resolve_visible_symbol(*name).is_some() {
            return Ok(false);
        }

        // A bare call inside `module M` may name a sibling member. Module
        // members live in the symbol table under the *qualified* key `M.name`,
        // so neither bare lookup above can see them — without this, a
        // module-level `public fn trim(s)` loses to the builtin `trim` for every
        // bare call in its own module, and the builtin silently runs instead.
        //
        // Locals win over builtins (see `docs/internals/primops_vs_base.md`).
        // Where the builtin also has a qualified name it stays reachable as
        // `Flow.Primops.<name>`; the demotion here is scoped to bare calls.
        if self.module_member_shadows_builtin(*name) {
            return Ok(false);
        }

        // Special case: `list(a, b, c)` → cons-list construction.
        // Variadic, so can't be in the fixed-arity primop table.
        if self.sym(*name) == "list" {
            for arg in arguments {
                self.compile_non_tail_expression(arg)?;
            }
            self.emit_constant_value(Value::EmptyList);
            for _ in 0..arguments.len() {
                self.emit(OpCode::OpCons, &[]);
            }
            return Ok(true);
        }

        let Some(primop) = Self::resolve_library_primop(self.sym(*name), arguments.len())
            .or_else(|| CorePrimOp::from_name(self.sym(*name), arguments.len()))
        else {
            return Ok(false);
        };

        let required_name = crate::syntax::builtin_effects::primop_fine_effect_label(primop)
            .filter(|label| {
                // Control-flow labels (Panic) do not yet require a `with` clause.
                *label != crate::syntax::builtin_effects::PANIC
                    && !self.sym(*name).starts_with("__primop_")
            });
        if let Some(required_name) = required_name
            && !self.is_effect_available_name(required_name)
        {
            return Err(Self::boxed(
                Diagnostic::make_error_dynamic(
                    "E400",
                    "MISSING EFFECT",
                    ErrorType::Compiler,
                    format!(
                        "Call to `{}` requires effect `{}` in this function signature.",
                        self.sym(*name),
                        required_name
                    ),
                    Some(format!("Add `with {}` to the enclosing function.", required_name)),
                    self.file_path.clone(),
                    function.span(),
                )
                .with_display_title("Missing Ambient Effect")
                .with_category(DiagnosticCategory::Effects)
                .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
                .with_primary_label(function.span(), "effectful call occurs here"),
            ));
        }

        for argument in arguments {
            self.compile_non_tail_expression(argument)?;
        }

        self.emit_pending_pipe_site();
        self.emit(OpCode::OpPrimOp, &[primop.id() as usize, arguments.len()]);
        Ok(true)
    }

    /// Compile `perform Effect.op(args)` — push args, then `OpPerform`.
    ///
    /// `perform_id` identifies the Perform node for origin-aware diagnostics.
    /// When the id matches an entry in `routed_call_perform_ids`, the node
    /// was synthesized from a direct user call (e.g. `println(x)`); E400,
    /// E403, and E404 then render call-shape terminology rather than
    /// `perform`-shape terminology.
    fn compile_perform(
        &mut self,
        effect: Symbol,
        op: Symbol,
        args: &[Expression],
        perform_id: crate::syntax::expression::ExprId,
    ) -> CompileResult<()> {
        let span = self
            .current_span
            .unwrap_or_else(|| Span::new(Position::default(), Position::default()));

        let lowered_from_call = self.routed_call_perform_ids.contains(&perform_id);

        let Some(has_operation) = self.effect_declared_ops(effect).map(|ops| ops.contains(&op))
        else {
            let effect_name = self.sym(effect).to_string();
            let op_name = self.sym(op).to_string();
            let suggestion = suggest_effect_name(&effect_name);
            let hint = if lowered_from_call {
                suggestion.clone().unwrap_or_else(|| {
                    format!(
                        "Declare effect `{effect_name}` (with operation `{op_name}`) before \
                         calling `{op_name}`."
                    )
                })
            } else {
                suggestion
                    .clone()
                    .unwrap_or_else(|| "Declare the effect before using `perform`.".to_string())
            };
            let label = if lowered_from_call {
                "unknown effect in call"
            } else {
                "unknown effect in perform"
            };
            return Err(Self::boxed(
                Diagnostic::make_error_dynamic(
                    "E403",
                    "UNKNOWN EFFECT",
                    ErrorType::Compiler,
                    format!("Effect `{}` is not declared.", effect_name),
                    Some(hint),
                    self.file_path.clone(),
                    span,
                )
                .with_display_title("Unknown Effect")
                .with_category(DiagnosticCategory::Effects)
                .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
                .with_primary_label(span, label),
            ));
        };
        if !has_operation {
            let effect_name = self.sym(effect).to_string();
            let op_name = self.sym(op).to_string();
            let label = if lowered_from_call {
                "unknown operation in call"
            } else {
                "unknown operation in perform"
            };
            return Err(Self::boxed(
                Diagnostic::make_error_dynamic(
                    "E404",
                    "UNKNOWN EFFECT OPERATION",
                    ErrorType::Compiler,
                    format!("Effect `{}` has no declared operation `{}`.", effect_name, op_name),
                    Some("Add the operation to the effect declaration or rename it.".to_string()),
                    self.file_path.clone(),
                    span,
                )
                .with_display_title("Unknown Effect Operation")
                .with_category(DiagnosticCategory::Effects)
                .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
                .with_primary_label(span, label),
            ));
        }
        let (op_params, _op_ret) =
            self.effect_operation_function_parts(effect, op, span, "perform checks")?;
        if args.len() != op_params.len() {
            return Err(Self::boxed(
                Diagnostic::make_error_dynamic(
                    "E300",
                    "TYPE UNIFICATION ERROR",
                    ErrorType::Compiler,
                    format!(
                        "`perform {}.{}` expects {} argument(s), got {}.",
                        self.sym(effect),
                        self.sym(op),
                        op_params.len(),
                        args.len()
                    ),
                    Some("Pass arguments that match the effect operation signature.".to_string()),
                    self.file_path.clone(),
                    span,
                )
                .with_display_title("Wrong Number Of Arguments")
                .with_category(DiagnosticCategory::TypeInference)
                .with_phase(crate::diagnostics::DiagnosticPhase::TypeInference)
                .with_primary_label(span, "perform argument count mismatch"),
            ));
        }

        for (arg, expected_ty) in args.iter().zip(op_params.iter()) {
            self.validate_expr_expected_type_with_policy(
                expected_ty,
                arg,
                "perform argument type is known at compile time",
                "argument does not match effect operation signature".to_string(),
                "perform argument",
                false,
            )?;
        }

        if !self.is_effect_available(effect) {
            let effect_name = self.sym(effect).to_string();
            let (message, label) = if lowered_from_call {
                (
                    format!(
                        "Call to `{}` requires effect `{}` in this function signature.",
                        self.sym(op),
                        effect_name
                    ),
                    "effectful call occurs here",
                )
            } else {
                (
                    format!(
                        "Performing `{}` requires effect `{}` in this function signature.",
                        self.sym(op),
                        effect_name
                    ),
                    "effectful perform occurs here",
                )
            };
            return Err(Self::boxed(
                Diagnostic::make_error_dynamic(
                    "E400",
                    "MISSING EFFECT",
                    ErrorType::Compiler,
                    message,
                    Some(format!("Add `with {}` to the enclosing function.", effect_name)),
                    self.file_path.clone(),
                    span,
                )
                .with_display_title("Missing Ambient Effect")
                .with_category(DiagnosticCategory::Effects)
                .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
                .with_primary_label(span, label),
            ));
        }

        // Evidence-passing path: if the handler has evidence locals, emit a
        // direct function call (load arm closure + identity resume + args +
        // OpCall) instead of handler stack access. We resolve through the
        // symbol table so nested closures automatically capture the evidence
        // binding via free-variable promotion.
        if let Some(ev_binding) = self.resolve_evidence_binding(effect, op) {
            self.load_symbol(&ev_binding);
            // Push identity closure as resume parameter.
            self.emit_identity_closure();
            // Compile arguments.
            for arg in args {
                self.compile_non_tail_expression(arg)?;
            }
            self.emit_perform_sites(span);
            // Call: arm_closure(resume, arg0, ..., argN)
            self.emit(OpCode::OpCall, &[1 + args.len()]);
        } else {
            // Non-evidence path: compile args first, then dispatch opcode.
            for arg in args {
                self.compile_non_tail_expression(arg)?;
            }
            self.emit_perform_sites(span);
            if let Some((depth, arm_idx)) = self.resolve_handler_statically(effect, op) {
                self.emit(OpCode::OpPerformDirectIndexed, &[depth, arm_idx, args.len()]);
            } else {
                let effect_name = self.interner.resolve(effect).to_string().into_boxed_str();
                let op_name = self.interner.resolve(op).to_string().into_boxed_str();
                let desc = Value::PerformDescriptor(Rc::new(PerformDescriptor {
                    effect,
                    op,
                    effect_name,
                    op_name,
                }));
                let const_idx = self.add_constant(desc);
                self.emit(OpCode::OpPerform, &[const_idx, args.len()]);
            }
        }

        Ok(())
    }

    /// Compile `expr handle Effect { op(resume, args) -> body, ... }`.
    ///
    /// Emits one `OpClosure` per arm (leaving closures on the stack in order),
    /// then `OpHandle desc_idx`, then the handled `expr`, then `OpEndHandle`.
    fn compile_handle(
        &mut self,
        expr: &Expression,
        effect: Symbol,
        parameter: Option<&Expression>,
        arms: &[HandleArm],
    ) -> CompileResult<()> {
        let mut operations = Vec::new();
        let mut arm_ops = HashSet::new();

        let Some(declared_ops) = self.effect_declared_ops(effect) else {
            let effect_name = self.sym(effect).to_string();
            let hint = suggest_effect_name(&effect_name).unwrap_or_else(|| {
                "Declare the effect before using `handle`, or fix the effect name.".to_string()
            });
            return Err(Self::boxed(
                Diagnostic::make_error_dynamic(
                    "E405",
                    "UNKNOWN HANDLER EFFECT",
                    ErrorType::Compiler,
                    format!("Effect `{}` is not declared for this handle block.", effect_name),
                    Some(hint),
                    self.file_path.clone(),
                    expr.span(),
                )
                .with_display_title("Unknown Effect")
                .with_category(DiagnosticCategory::Effects)
                .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
                .with_primary_label(expr.span(), "unknown effect in handle"),
            ));
        };

        for arm in arms {
            if !declared_ops.contains(&arm.operation_name) {
                let effect_name = self.sym(effect).to_string();
                let op_name = self.sym(arm.operation_name).to_string();
                return Err(Self::boxed(
                    Diagnostic::make_error_dynamic(
                        "E401",
                        "UNKNOWN HANDLER OPERATION",
                        ErrorType::Compiler,
                        format!(
                            "Handler for `{}` includes unknown operation `{}`.",
                            effect_name, op_name
                        ),
                        Some(
                            "Add this operation to the effect declaration or remove the arm."
                                .to_string(),
                        ),
                        self.file_path.clone(),
                        arm.span,
                    )
                    .with_display_title("Unknown Effect Operation")
                    .with_category(DiagnosticCategory::Effects)
                    .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
                    .with_primary_label(arm.span, "unknown operation arm"),
                ));
            }
            arm_ops.insert(arm.operation_name);
        }

        let mut missing: Vec<Symbol> = declared_ops.difference(&arm_ops).copied().collect();
        if !missing.is_empty() {
            missing.sort_by_key(|sym| self.sym(*sym).to_string());
            let missing_names =
                missing.iter().map(|sym| self.sym(*sym).to_string()).collect::<Vec<_>>().join(", ");
            let effect_name = self.sym(effect).to_string();

            // Build a copy-pasteable arm skeleton for each missing operation.
            // Parameterized handlers thread a `state` as the final arm
            // parameter; stateless handlers do not. The resume value is
            // `()` for `Unit`-returning ops (discard-style handler) and a
            // typed placeholder for other return types.
            let is_parameterized = parameter.is_some();
            let mut skeleton_lines: Vec<String> = Vec::new();
            for op in &missing {
                let op_name = self.sym(*op).to_string();
                let (op_params, op_ret) = match self.effect_operation_function_parts(
                    effect,
                    *op,
                    expr.span(),
                    "missing-arm skeleton",
                ) {
                    Ok(parts) => parts,
                    Err(_) => {
                        // Signature unavailable — fall back to a minimal
                        // placeholder rather than aborting the whole
                        // diagnostic.
                        skeleton_lines.push(format!("    {op_name}(resume, ...) -> resume(...)"));
                        continue;
                    }
                };

                let mut params: Vec<String> = vec!["resume".to_string()];
                for i in 0..op_params.len() {
                    params.push(format!("_arg{}", i + 1));
                }
                if is_parameterized {
                    params.push("_state".to_string());
                }

                use crate::types::type_constructor::TypeConstructor;
                let returns_unit = matches!(op_ret, InferType::Con(TypeConstructor::Unit));
                let resume_arg = if returns_unit {
                    "()".to_string()
                } else {
                    format!("/* : {} */ todo!()", op_ret)
                };
                let body = if is_parameterized {
                    format!("resume({resume_arg}, _state)")
                } else {
                    format!("resume({resume_arg})")
                };

                skeleton_lines.push(format!("    {}({}) -> {}", op_name, params.join(", "), body));
            }

            let skeleton = skeleton_lines.join(",\n");
            let hint = format!(
                "Add {} arm(s) to the handle block:\n\n{}\n\nTip: `resume(())` consumes the \
                 operation and discards its effect; use it when the handler only cares about \
                 observing the call.",
                missing.len(),
                skeleton,
            );

            return Err(Self::boxed(
                Diagnostic::make_error_dynamic(
                    "E402",
                    "INCOMPLETE EFFECT HANDLER",
                    ErrorType::Compiler,
                    format!(
                        "Handler for `{}` is missing operations: {}.",
                        effect_name, missing_names
                    ),
                    Some(hint),
                    self.file_path.clone(),
                    expr.span(),
                )
                .with_display_title("Missing Effect Handler Arm")
                .with_category(DiagnosticCategory::Effects)
                .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
                .with_primary_label(expr.span(), "handled expression"),
            ));
        }

        let handled_expression_type = match self.hm_expr_type_strict_path(expr) {
            crate::compiler::hm_expr_typer::HmExprTypeResult::Known(ty) => Some(ty),
            _ => None,
        };

        for arm in arms {
            let (op_params, _op_ret) = self.effect_operation_function_parts(
                effect,
                arm.operation_name,
                arm.span,
                "handle arm checks",
            )?;
            let expected_param_count = op_params.len() + usize::from(parameter.is_some());
            if arm.params.len() != expected_param_count {
                return Err(Self::boxed(
                    Diagnostic::make_error_dynamic(
                        "E300",
                        "TYPE UNIFICATION ERROR",
                        ErrorType::Compiler,
                        format!(
                            "Handle arm `{}` expects {} parameter(s), got {}.",
                            self.sym(arm.operation_name),
                            expected_param_count,
                            arm.params.len()
                        ),
                        Some(
                            "Adjust handler arm parameters to match the effect operation signature."
                                .to_string(),
                        ),
                        self.file_path.clone(),
                        arm.span,
                    )
                    .with_display_title("Wrong Number Of Arguments")
                    .with_category(DiagnosticCategory::TypeInference)
                    .with_phase(crate::diagnostics::DiagnosticPhase::TypeInference)
                    .with_primary_label(arm.span, "handler arm parameter mismatch"),
                ));
            }

            if let Some(expected_handled_ty) = handled_expression_type.as_ref() {
                self.validate_expr_expected_type_with_policy(
                    expected_handled_ty,
                    &arm.body,
                    "handler arm result type is known at compile time",
                    "handler arm result should match the handled expression type".to_string(),
                    "handle arm result",
                    true,
                )?;
            }

            operations.push(arm.operation_name);

            // Build parameter list: [resume_param, param0, param1, ...]
            let mut params: Vec<Symbol> = Vec::with_capacity(1 + arm.params.len());
            params.push(arm.resume_param);
            params.extend_from_slice(&arm.params);
            let mut parameter_types: Vec<Option<TypeExpr>> =
                Vec::with_capacity(1 + expected_param_count);
            parameter_types.push(None);
            for _ in op_params {
                parameter_types.push(None);
            }
            if parameter.is_some() {
                parameter_types.push(None);
            }

            // Wrap arm body in a synthetic block for compile_function_literal
            let arm_span = arm.body.span();
            let arm_block = Block {
                statements: vec![Statement::Expression {
                    expression: arm.body.clone(),
                    has_semicolon: false,
                    span: arm_span,
                }],
                span: arm_span,
            };

            // A debug build names the arm after the operation it handles. The
            // default handlers the compiler wraps around `main` share the
            // handle's span; they are compiler-made, so hidden.
            if self.debug_tables_enabled() {
                let operation = format!("{}.{}", self.sym(effect), self.sym(arm.operation_name));
                self.pipe_sites.next_function_name = Some(if arm_span == expr.span() {
                    format!("__default_handler {operation}")
                } else {
                    format!("<handler {operation}>")
                });
            }
            // compile_function_literal emits OpClosure, leaving a closure on the stack.
            // The arm's entry site is at the arm, not at the `handle`.
            let handle_span = self.current_span.replace(arm_span);
            // @KI-226: a clause may perform what the enclosing function
            // declares and what the handles around this one provide: the
            // `ambient` row is both. The arm's own effect isn't among them
            // yet (the handled expression is compiled under it below), as a
            // clause runs outside its own handler.
            let ambient = crate::syntax::effect_expr::EffectExpr::RowVar {
                name: self.interner.intern("ambient"),
                span: arm_span,
            };
            self.clause_effects.push((effect, self.handled_effects.len()));
            let compiled = self.compile_function_literal(
                ExprId::UNSET,
                &params,
                &parameter_types,
                &None,
                std::slice::from_ref(&ambient),
                &arm_block,
            );
            self.clause_effects.pop();
            self.current_span = handle_span;
            compiled?;
        }

        if let Some(parameter) = parameter {
            self.compile_expression(parameter)?;
        }

        // Detect tail-resumptive handlers and emit the optimized opcode.
        // @KI-243: a clause in place runs under its handle's evidence, which
        // `OpPerform` installs. A direct one is called where the perform was,
        // under the perform's, so only a clause that reads none is direct.
        let tail_resumptive = crate::compiler::tail_resumptive::is_handler_tail_resumptive(arms);
        // The default handlers' clauses call the routed intrinsics, which
        // perform nothing.
        let interner = &self.interner;
        let reads_no_evidence =
            crate::compiler::tail_resumptive::arms_perform_nothing(arms, &|name| {
                let name = interner.resolve(name);
                crate::ast::route_effectful_primops::routed_intrinsic_names().any(|n| n == name)
            });
        let is_direct = parameter.is_none() && tail_resumptive && reads_no_evidence;
        let kind = match (tail_resumptive, reads_no_evidence) {
            (true, true) => crate::aether::tail_resumptive::HandleKind::InPlacePure,
            (true, false) => crate::aether::tail_resumptive::HandleKind::InPlace,
            (false, _) => crate::aether::tail_resumptive::HandleKind::Captured,
        };
        // Save operations for handler scope before moving into descriptor.
        let scope_ops = operations.clone();

        // Evidence-passing: for TR handlers, store arm closures in local
        // variables under interned `__ev_<Effect>_<Op>` names so that performs
        // resolve them through the symbol table, picking up free-variable
        // capture for nested closures automatically.
        let evidence_symbols = if is_direct {
            let n = arms.len();
            let mut ev_locals = vec![0usize; n];
            let mut ev_symbols = vec![Symbol::new(0); n];
            let effect_name = self.sym(effect).to_string();
            // @KI-249: a name of this handle's own. A perform resolves the
            // name, and an inner handle of the same operation leaves its
            // locals defined after it ends, so a shared name sent the
            // performs after it to its clauses.
            let id = self.next_evidence_id;
            self.next_evidence_id += 1;
            // Stack has [c0, c1, ..., cN-1]. Pop in reverse order into locals.
            for i in (0..n).rev() {
                let op_name = self.sym(scope_ops[i]).to_string();
                let ev_name = format!("__ev_{}_{}#{}", effect_name, op_name, id);
                let ev_symbol = self.interner.intern(&ev_name);
                let binding = self.symbol_table.define(ev_symbol, Span::default());
                self.emit(OpCode::OpSetLocal, &[binding.index]);
                ev_locals[i] = binding.index;
                ev_symbols[i] = ev_symbol;
            }
            // Reload closures onto stack for OpHandleDirect fallback
            // (needed for cross-function performs that use handler_stack).
            for ev_local in &ev_locals {
                self.emit(OpCode::OpGetLocal, &[*ev_local]);
            }
            Some(ev_symbols)
        } else {
            None
        };

        let is_discard = parameter.is_none()
            && !is_direct
            && crate::compiler::tail_resumptive::is_handler_discard(arms);

        let desc = Value::HandlerDescriptor(Rc::new(HandlerDescriptor {
            effect,
            effect_name: self.interner.resolve(effect).to_string().into_boxed_str(),
            ops: operations,
            op_names: scope_ops
                .iter()
                .map(|op| self.interner.resolve(*op).to_string().into_boxed_str())
                .collect(),
            has_state: parameter.is_some(),
            is_discard,
            // @KI-233, @KI-243: as the native kind decides it, as near as
            // the AST shows it.
            kind,
        }));

        let desc_idx = self.add_constant(desc);
        let handle_op = if is_direct { OpCode::OpHandleDirect } else { OpCode::OpHandle };
        self.emit(handle_op, &[desc_idx]);

        // Push handler scope for static handler resolution.
        self.handler_scopes.push(super::HandlerScope {
            effect,
            is_direct,
            ops: scope_ops,
            evidence_symbols,
        });

        // Compile the handled expression with the effect available in scope.
        // A handle that is not tail-resumptive runs its body in a frame of its
        // own, as `handle_body_frames` does in Core for the other backends: a
        // perform delimits by the handle's frame, so the clause's value comes
        // back to where that frame stopped, which must be the end of the body.
        let in_own_frame = !is_direct && handle_body_needs_frame(expr);
        self.with_handled_effect(effect, |compiler| {
            if in_own_frame {
                compiler.compile_handle_action(expr)
            } else {
                compiler.compile_non_tail_expression(expr)
            }
        })?;

        // Pop handler scope and remove the handler frame.
        self.handler_scopes.pop();
        self.emit(OpCode::OpEndHandle, &[]);
        Ok(())
    }

    /// `expr` as a closure with no parameters, called at once.
    fn compile_handle_action(&mut self, expr: &Expression) -> CompileResult<()> {
        let span = expr.span();
        let block = Block {
            statements: vec![Statement::Expression {
                expression: expr.clone(),
                has_semicolon: false,
                span,
            }],
            span,
        };
        // Compiler-made, so the debugger hides it.
        if self.debug_tables_enabled() {
            self.pipe_sites.next_function_name = Some(crate::vm::debug::HANDLE_BODY.to_string());
        }
        self.compile_function_literal(ExprId::UNSET, &[], &[], &None, &[], &block)?;
        self.emit(OpCode::OpCall, &[0]);
        Ok(())
    }

    fn compile_non_tail_expression(&mut self, expression: &Expression) -> CompileResult<()> {
        self.with_tail_position(false, |compiler| compiler.compile_expression(expression))
    }

    /// Compile the function of a call, which gets its dictionaries from the
    /// call.
    fn compile_callee(&mut self, function: &Expression) -> CompileResult<()> {
        self.compiling_callee = Some(function.expr_id());
        self.compile_non_tail_expression(function)
    }

    fn compile_tail_call_argument(
        &mut self,
        expression: &Expression,
        consumable_counts: &HashMap<Symbol, usize>,
    ) -> CompileResult<()> {
        match expression {
            Expression::Identifier { name, .. } => {
                if self.try_emit_consumed_param(*name, consumable_counts) {
                    Ok(())
                } else {
                    self.compile_non_tail_expression(expression)
                }
            }
            Expression::Call { function, arguments, .. } => {
                // Check primop first — if the callee is a known primop, emit
                // the primop instruction directly instead of compiling it as
                // a function+call.
                if self.try_emit_primop_call(function, arguments)? {
                    return Ok(());
                }

                self.compile_callee(function)?;

                for arg in arguments {
                    if let Expression::Identifier { name, .. } = arg {
                        if !self.try_emit_consumed_param(*name, consumable_counts) {
                            self.compile_non_tail_expression(arg)?;
                        }
                    } else {
                        self.compile_non_tail_expression(arg)?;
                    }
                }
                self.emit(OpCode::OpCall, &[arguments.len()]);
                Ok(())
            }
            _ => self.compile_non_tail_expression(expression),
        }
    }

    fn try_emit_consumed_param(
        &mut self,
        name: Symbol,
        consumable_counts: &HashMap<Symbol, usize>,
    ) -> bool {
        if consumable_counts.get(&name).copied().unwrap_or(0) != 1 {
            return false;
        }
        if let Some(symbol) = self.resolve_visible_symbol(name)
            && self.is_consumable_local(&symbol)
        {
            self.emit_consume_local(symbol.index);
            return true;
        }
        false
    }

    fn try_emit_consumed_local(&mut self, name: Symbol) -> bool {
        let Some(counts) = self.current_consumable_local_use_counts().cloned() else {
            return false;
        };
        self.try_emit_consumed_param(name, &counts)
    }

    /// @KI-261: moves a local that is handed on for the last time, so an array
    /// update behind a call finds its array unique. A scalar, and a local the
    /// function returns, are left to `OpGetLocal`, which the peephole pass
    /// fuses and `OpConsumeLocal` would not be.
    fn try_emit_last_use(&mut self, symbol: &Binding, read: ExprId) -> bool {
        // A moved local is gone from the debugger for the rest of its
        // function, so a `-g` build leaves it in its slot.
        if self.debug_tables_enabled()
            || self.in_tail_position
            || !self.is_last_use(read)
            || !self.is_consumable_local(symbol)
        {
            return false;
        }
        let is_scalar = matches!(
            self.hm_expr_types.get(&read),
            Some(InferType::Con(
                TypeConstructor::Int | TypeConstructor::Float | TypeConstructor::Bool
            ))
        );
        if is_scalar {
            return false;
        }
        self.emit_consume_local(symbol.index);
        true
    }

    pub(super) fn collect_consumable_param_uses_statement(
        &mut self,
        statement: &Statement,
        counts: &mut HashMap<Symbol, usize>,
    ) {
        match statement {
            Statement::Expression { expression, .. } => {
                self.collect_consumable_param_uses(expression, counts);
            }
            Statement::Let { value, .. } | Statement::Assign { value, .. } => {
                self.collect_consumable_param_uses(value, counts)
            }
            Statement::LetDestructure { value, .. } => {
                self.collect_consumable_param_uses(value, counts)
            }
            Statement::Return { value, .. } => {
                if let Some(value) = value {
                    self.collect_consumable_param_uses(value, counts);
                }
            }
            Statement::Function { parameters, body, .. } => {
                let free_vars = collect_free_vars_in_function_body(parameters, body);
                self.collect_consumable_captured_uses(free_vars, counts);
            }
            Statement::Module { body, .. } => {
                for statement in &body.statements {
                    self.collect_consumable_param_uses_statement(statement, counts);
                }
            }
            Statement::Import { .. } => {}
            Statement::Data { .. } => {}
            Statement::EffectDecl { .. } => {}
            Statement::EffectAlias { .. } => {}
            Statement::TypeAlias(_) => {}
            Statement::Class { .. } => {}
            Statement::Instance { .. } => {}
        }
    }

    pub(super) fn collect_consumable_param_uses(
        &mut self,
        expression: &Expression,
        counts: &mut HashMap<Symbol, usize>,
    ) {
        match expression {
            Expression::Identifier { name, .. } => {
                // `lookup`, not `resolve`: this pass counts uses and emits
                // nothing, and `resolve` would capture the name into this scope
                // as a side effect. See `SymbolTable::lookup`.
                if let Some(symbol) = self.symbol_table.lookup(*name)
                    && self.is_consumable_local(&symbol)
                {
                    *counts.entry(*name).or_insert(0) += 1;
                }
            }
            Expression::Prefix { right, .. } => self.collect_consumable_param_uses(right, counts),
            Expression::Infix { left, right, .. } => {
                self.collect_consumable_param_uses(left, counts);
                self.collect_consumable_param_uses(right, counts);
            }
            Expression::If { condition, consequence, alternative, .. } => {
                self.collect_consumable_param_uses(condition, counts);
                for statement in &consequence.statements {
                    self.collect_consumable_param_uses_statement(statement, counts);
                }
                if let Some(alt) = alternative {
                    for statement in &alt.statements {
                        self.collect_consumable_param_uses_statement(statement, counts);
                    }
                }
            }
            Expression::DoBlock { block, .. } => {
                for statement in &block.statements {
                    self.collect_consumable_param_uses_statement(statement, counts);
                }
            }
            Expression::Call { function, arguments, .. } => {
                self.collect_consumable_param_uses(function, counts);

                for argument in arguments {
                    self.collect_consumable_param_uses(argument, counts);
                }
            }
            Expression::ListLiteral { elements, .. }
            | Expression::ArrayLiteral { elements, .. }
            | Expression::TupleLiteral { elements, .. } => {
                for element in elements {
                    self.collect_consumable_param_uses(element, counts);
                }
            }
            Expression::Index { left, index, .. } => {
                self.collect_consumable_param_uses(left, counts);
                self.collect_consumable_param_uses(index, counts);
            }
            Expression::Hash { pairs, .. } => {
                for (key, value) in pairs {
                    self.collect_consumable_param_uses(key, counts);
                    self.collect_consumable_param_uses(value, counts);
                }
            }
            Expression::MemberAccess { object, .. } => {
                self.collect_consumable_param_uses(object, counts);
            }
            Expression::TupleFieldAccess { object, .. } => {
                self.collect_consumable_param_uses(object, counts);
            }
            Expression::Match { scrutinee, arms, .. } => {
                self.collect_consumable_param_uses(scrutinee, counts);

                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        self.collect_consumable_param_uses(guard, counts);
                    }
                    self.collect_consumable_param_uses(&arm.body, counts);
                }
            }
            Expression::InterpolatedString { parts, .. } => {
                for part in parts {
                    if let StringPart::Interpolation(expression) = part {
                        self.collect_consumable_param_uses(expression, counts);
                    }
                }
            }
            Expression::Some { value, .. }
            | Expression::Left { value, .. }
            | Expression::Right { value, .. } => self.collect_consumable_param_uses(value, counts),
            Expression::Cons { head, tail, .. } => {
                self.collect_consumable_param_uses(head, counts);
                self.collect_consumable_param_uses(tail, counts);
            }
            Expression::Perform { args, .. } => {
                for arg in args {
                    self.collect_consumable_param_uses(arg, counts);
                }
            }
            Expression::Handle { expr, parameter, arms, .. } => {
                self.collect_consumable_param_uses(expr, counts);
                if let Some(parameter) = parameter {
                    self.collect_consumable_param_uses(parameter, counts);
                }

                for arm in arms {
                    self.collect_consumable_param_uses(&arm.body, counts);
                }
            }
            Expression::Sealing { expr, .. } => {
                self.collect_consumable_param_uses(expr, counts);
            }
            Expression::Function { parameters, body, .. } => {
                let free_vars = collect_free_vars_in_function_body(parameters, body);
                self.collect_consumable_captured_uses(free_vars, counts);
            }
            Expression::Integer { .. }
            | Expression::Float { .. }
            | Expression::String { .. }
            | Expression::Boolean { .. }
            | Expression::None { .. }
            | Expression::EmptyList { .. } => {}
            Expression::NamedConstructor { fields, .. } => {
                for field in fields {
                    if let Some(value) = &field.value {
                        self.collect_consumable_param_uses(value, counts);
                    }
                }
            }
            Expression::Spread { base, overrides, .. } => {
                self.collect_consumable_param_uses(base, counts);
                for field in overrides {
                    if let Some(value) = &field.value {
                        self.collect_consumable_param_uses(value, counts);
                    }
                }
            }
        }
    }

    /// Check if an expression is a self recursive call
    fn is_self_call(&mut self, expression: &Expression) -> bool {
        match expression {
            Expression::Identifier { name, .. } => {
                if let Some(symbol) = self.symbol_table.resolve(*name) {
                    symbol.symbol_scope == SymbolScope::Function
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    pub(super) fn is_consumable_local(&self, symbol: &Binding) -> bool {
        if symbol.symbol_scope != SymbolScope::Local {
            return false;
        }
        if self
            .current_function_captured_locals()
            .is_some_and(|captured| captured.contains(&symbol.index))
        {
            return false;
        }
        true
    }

    fn try_emit_adt_constructor_call(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
        span: Span,
    ) -> CompileResult<bool> {
        let (name, boundary_module): (Symbol, Option<Symbol>) = match function {
            Expression::Identifier { name, .. } => (*name, None),
            Expression::MemberAccess { object, member, .. } => {
                let Some(module_name) = self.resolve_module_name_from_expr(object) else {
                    return Ok(false);
                };
                let Some(_adt_owner) =
                    self.module_member_adt_constructor_owner(module_name, *member)
                else {
                    return Ok(false);
                };
                (*member, Some(module_name))
            }
            _ => return Ok(false),
        };

        // Only intercept if the constructor is known.
        let info_arity = self.lookup_constructor_resolved(name).map(|info| info.arity);
        let Some(expected_arity) = info_arity else {
            if let Some((member_name, qualifier)) =
                self.module_constructor_boundary_from_qualified_identifier(name)
            {
                if self.strict_mode {
                    return Err(Self::boxed(
                        cross_module_constructor_access_error(
                            span,
                            member_name.as_str(),
                            qualifier.as_str(),
                        )
                        .with_file(self.file_path.clone()),
                    ));
                }
                self.warnings.push(
                    cross_module_constructor_access_warning(
                        span,
                        member_name.as_str(),
                        qualifier.as_str(),
                    )
                    .with_file(self.file_path.clone()),
                );
                self.check_constructor_field_count(span, arguments.len())?;
                for arg in arguments {
                    self.compile_non_tail_expression(arg)?;
                }
                let const_idx = self.add_constant(Value::String(Rc::new(member_name.clone())));
                self.emit(OpCode::OpMakeAdt, &[const_idx, arguments.len()]);
                return Ok(true);
            }
            return Ok(false);
        };

        if let Some(module_name) = boundary_module
            && self.current_module_prefix != Some(module_name)
        {
            let module_name_str = self.sym(module_name).to_string();
            let ctor_name_str = self.sym(name).to_string();
            if self.strict_mode {
                return Err(Self::boxed(
                    cross_module_constructor_access_error(
                        span,
                        ctor_name_str.as_str(),
                        module_name_str.as_str(),
                    )
                    .with_file(self.file_path.clone()),
                ));
            }
            self.warnings.push(
                cross_module_constructor_access_warning(
                    span,
                    ctor_name_str.as_str(),
                    module_name_str.as_str(),
                )
                .with_file(self.file_path.clone()),
            );
        }

        let actual_arity = arguments.len();

        if actual_arity != expected_arity {
            let name_str = self.interner.resolve(name).to_string();
            return Err(Self::boxed(
                diagnostic_for(&CONSTRUCTOR_ARITY_MISMATCH).with_span(span).with_message(format!(
                    "Constructor `{}` expects {} argument(s) but got {}.",
                    name_str, expected_arity, actual_arity
                )),
            ));
        }

        self.check_constructor_field_count(span, actual_arity)?;

        // Compile each argument
        for arg in arguments {
            self.compile_non_tail_expression(arg)?;
        }

        // Add constructor name as a string constant
        let constructor_name = self.interner.resolve(name).to_string();
        let const_idx = self.add_constant(Value::String(Rc::new(constructor_name.clone())));
        self.emit(OpCode::OpMakeAdt, &[const_idx, actual_arity]);

        Ok(true)
    }

    /// The Core check reports E087 for a constructor with too many fields,
    /// but when Core lowering fails this path still compiles every function
    /// to find the unit's own errors, and `OpMakeAdt` counts fields in one
    /// byte. Reporting E087 here keeps it from building that instruction.
    fn check_constructor_field_count(&self, span: Span, count: usize) -> CompileResult<()> {
        if count > u8::MAX as usize {
            return Err(Self::boxed(
                too_many_fields(span, "constructor", "fields", count)
                    .with_file(self.file_path.clone()),
            ));
        }
        Ok(())
    }
    /// Try to resolve a class method call at compile time.
    ///
    /// If `name` is a class method and the first argument's HM-inferred type
    /// is concrete, returns the mangled instance function symbol.
    fn try_resolve_class_method_call(
        &self,
        name: crate::syntax::Identifier,
        arguments: &[Expression],
        call_id: crate::syntax::expression::ExprId,
    ) -> Option<crate::syntax::Identifier> {
        if self.class_env.classes.is_empty() {
            return None;
        }
        // A bare name this unit binds to its own function is that function, not
        // a class method that happens to share the name. `LowerCtx` declines
        // the same call for the same reason, and type inference never treated
        // it as a class method at all — without this the VM alone rewrites it
        // to `__tc_<Class>_<Type>_<name>` and silently computes something else.
        // A *qualified* call still dispatches: it names the class outright,
        // which is why the guard is here and not in
        // `try_resolve_class_method_call_for_id`.
        if self.user_function_names.contains(&name) {
            return None;
        }
        let class_id = self.class_env.resolve_method_class_id(
            self.current_module_prefix
                .map(crate::types::class_id::ModulePath::from_identifier)
                .unwrap_or(crate::types::class_id::ModulePath::EMPTY),
            name,
        )?;

        // Resolve from the predicate the class declaration describes: every
        // class parameter is read from the position it actually occupies in
        // the method signature, arguments and result alike, as the solver does
        // for the evidence the IR is lowered from.
        //
        // It subsumes dispatch on an argument other than the first, and
        // result-directed dispatch, which used to be a hardcoded special case
        // for `Decode.decode` matched by string comparison.
        let known = self.class_call_type_args(class_id, name, arguments, call_id)?;
        let instance = self.class_env.unique_instance_for_known_args_by_id(
            class_id,
            &known,
            &self.interner,
        )?;

        let type_key = instance.type_key.clone();
        let method_str = self.interner.resolve(name);
        let mangled = crate::types::class_env::mangled_method_name(
            instance.class_id,
            &type_key,
            method_str,
            &self.interner,
        );
        if let Some(sym) = self.interner.lookup(&mangled) {
            return Some(sym);
        }

        // No compile-time resolution possible — return None.
        // Dictionary elaboration handles polymorphic calls via dict params.
        None
    }

    fn try_resolve_class_method_call_for_id(
        &self,
        class_id: crate::types::class_id::ClassId,
        name: crate::syntax::Identifier,
        arguments: &[Expression],
        call_id: crate::syntax::expression::ExprId,
    ) -> Option<crate::syntax::Identifier> {
        let known = self.class_call_type_args(class_id, name, arguments, call_id)?;
        let instance = self.class_env.unique_instance_for_known_args_by_id(
            class_id,
            &known,
            &self.interner,
        )?;
        let type_key = instance.type_key.clone();
        let mangled = crate::types::class_env::mangled_method_name(
            instance.class_id,
            &type_key,
            self.interner.resolve(name),
            &self.interner,
        );
        self.interner.lookup(&mangled)
    }

    fn try_build_dict_class_method_call(
        &mut self,
        name: crate::syntax::Identifier,
        function_span: Span,
        arguments: &[Expression],
        call_id: crate::syntax::expression::ExprId,
        call_span: Span,
    ) -> Option<Expression> {
        if self.class_env.classes.is_empty() {
            return None;
        }
        let class_id = self.class_env.resolve_method_class_id(
            self.current_module_prefix
                .map(crate::types::class_id::ModulePath::from_identifier)
                .unwrap_or(crate::types::class_id::ModulePath::EMPTY),
            name,
        )?;
        let wanted = self.context_predicate_args(class_id, name, arguments, call_id);
        let (dict_sym, path) = self.dictionary_path_to_method(class_id, name, &wanted)?;

        let callee = path.into_iter().fold(
            Expression::Identifier {
                name: dict_sym,
                span: function_span,
                id: crate::syntax::expression::ExprId::UNSET,
            },
            |object, index| Expression::TupleFieldAccess {
                object: Box::new(object),
                index,
                span: function_span,
                id: crate::syntax::expression::ExprId::UNSET,
            },
        );

        Some(Expression::Call {
            function: Box::new(callee),
            arguments: arguments.to_vec(),
            span: call_span,
            id: crate::syntax::expression::ExprId::UNSET,
        })
    }

    /// The class type arguments this call fixes, read from the positions the
    /// class declaration puts its parameters in.
    ///
    /// Unlike [`class_call_type_args`](Self::class_call_type_args) this keeps a
    /// type variable rather than discarding it: inside a constrained function
    /// the answer *is* one of the signature's rigid parameters, and that is
    /// precisely what says which dictionary the call means. Returns empty when
    /// any position is unknown, so the caller falls back rather than selecting
    /// on a partial predicate.
    fn context_predicate_args(
        &mut self,
        class_id: crate::types::class_id::ClassId,
        method: crate::syntax::Identifier,
        arguments: &[Expression],
        call_id: crate::syntax::expression::ExprId,
    ) -> Vec<crate::types::infer_type::InferType> {
        let Some(positions) = self.class_env.dispatch_positions(class_id, method) else {
            return Vec::new();
        };
        let results = self.class_env.result_positions(class_id, method).unwrap_or_default();
        let mut wanted = Vec::with_capacity(positions.len());
        for (slot, position) in positions.iter().enumerate() {
            let found = match position {
                Some(index) => arguments
                    .get(*index)
                    .and_then(|argument| self.hm_expr_types.get(&argument.expr_id())),
                None if results.get(slot).copied().unwrap_or(false) => {
                    self.hm_expr_types.get(&call_id)
                }
                None => None,
            };
            match found {
                Some(ty) => wanted.push(ty.clone()),
                None => return Vec::new(),
            }
        }
        wanted
    }

    /// Find a dictionary in scope that reaches `method` of `class_id`, and the
    /// slot path from it to that method.
    ///
    /// The method's own class dictionary is preferred. Failing that, any
    /// dictionary in scope whose superclass closure includes `class_id` will
    /// do — `fn f<a: Ord>` holds only `__dict_Ord`, so a call to `eq` is
    /// reached as slot 0 of that dictionary (`Ord`'s `Eq` evidence) and then
    /// `eq`'s slot inside it.
    fn dictionary_path_to_method(
        &mut self,
        class_id: crate::types::class_id::ClassId,
        method: crate::syntax::Identifier,
        wanted: &[crate::types::infer_type::InferType],
    ) -> Option<(crate::syntax::Identifier, Vec<usize>)> {
        let method_index = self.class_env.method_index_by_id(class_id, method)?;
        // With two dictionaries for one class in scope, `dictionary_in_scope`
        // can only name the unsuffixed one. Ask the predicate which constraint
        // this call means first; it is the only thing that tells `__dict_C`
        // from `__dict_C_1` (Proposal 0179 Stage 4).
        if !wanted.is_empty()
            && let Some(dict_sym) = self.context_dictionary_symbol(class_id, wanted)
        {
            return Some((dict_sym, vec![method_index]));
        }
        if let Some(dict_sym) = self.dictionary_in_scope(class_id) {
            return Some((dict_sym, vec![method_index]));
        }

        // `holder` is a class whose dictionary is in scope; walk from it down
        // to `class_id` through superclass slots. Only classes that actually
        // reach `class_id` are worth probing the symbol table for.
        let mut holders: Vec<(crate::types::class_id::ClassId, Vec<usize>)> = self
            .class_env
            .classes
            .values()
            .filter_map(|holder| {
                let holder_id = holder.class_id();
                Some((holder_id, self.class_env.superclass_path(holder_id, class_id)?))
            })
            .collect();
        // `classes` is a `HashMap`: order by nearest holder, then by name, so
        // which dictionary a call projects through does not vary run to run.
        holders.sort_by_key(|(holder_id, path)| {
            (path.len(), self.interner.resolve(holder_id.name).to_string())
        });

        holders.into_iter().find_map(|(holder_id, mut path)| {
            let dict_sym = self.dictionary_in_scope(holder_id)?;
            path.push(method_index);
            Some((dict_sym, path))
        })
    }

    /// The symbol naming an in-scope dictionary for `class_id`, if there is one.
    ///
    /// CFG/Core retain the canonical `__dict_Class` name. The Aether fallback
    /// can expose the same hidden parameter under the class name (`Class`)
    /// after binder normalization, so accept that representation too when it is
    /// a local binding in the current function.
    fn dictionary_in_scope(
        &mut self,
        class_id: crate::types::class_id::ClassId,
    ) -> Option<crate::syntax::Identifier> {
        let dict_name = crate::types::class_env::dictionary_prefix(class_id, &self.interner);
        self.interner
            .lookup(&dict_name)
            .filter(|symbol| self.symbol_table.resolve(*symbol).is_some())
            .or_else(|| self.symbol_table.resolve(class_id.name).map(|_| class_id.name))
    }

    fn try_build_constrained_user_fn_call(
        &mut self,
        name: crate::syntax::Identifier,
        function_span: Span,
        arguments: &[Expression],
        call_id: crate::syntax::expression::ExprId,
        call_span: Span,
    ) -> Option<Expression> {
        let scheme = self.constrained_callee_scheme(name)?;
        let callee = Expression::Identifier {
            name,
            span: function_span,
            id: crate::syntax::expression::ExprId::UNSET,
        };
        self.build_dictionary_elaborated_call(
            &scheme,
            callee,
            function_span,
            arguments,
            call_id,
            call_span,
        )
    }

    /// The scheme of the function a bare-name call reaches, when that function
    /// belongs to this program rather than being an opaque local binding.
    ///
    /// A bare name reaches a callee three ways, and the scheme is filed under
    /// a different key in each:
    ///
    /// * a top-level function of this unit, keyed by the name as written;
    /// * a sibling of the enclosing module, declared under the qualified name
    ///   (`M.f`), so the bare lookup misses it — a module's own recursion
    ///   takes this path;
    /// * a member exposed by `import M exposing (..)`, recorded in
    ///   `exposed_bindings` as bare → qualified. The prelude puts most of
    ///   `Flow` here, so `lookup(pairs, key)` for `Flow.List.lookup<k: Eq, v>`
    ///   is this case.
    ///
    /// A name that resolves to a local binding is left alone: the local
    /// shadows any of the above, and its value is opaque here.
    fn constrained_callee_scheme(
        &mut self,
        name: crate::syntax::Identifier,
    ) -> Option<crate::types::scheme::Scheme> {
        if self.file_scope_symbols.contains(&name) {
            return self.type_env.lookup(name).cloned();
        }
        if self.symbol_table.resolve(name).is_some() {
            return None;
        }
        // A sibling member shadows any exposed binding of the same name, so it
        // is the callee whether or not its scheme is on file. Falling through
        // to `exposed_bindings` here would read the constraints of a different
        // function: `Flume.Build.Plan` has its own unconstrained `lookup`, and
        // the prelude exposes `Flow.List.lookup<k: Eq, v>`.
        if self.current_module_member(name).is_some() {
            let prefix = self.current_module_prefix?;
            let qualified = self.interner.intern_join(prefix, name);
            return self
                .type_env
                .lookup(qualified)
                .or_else(|| self.cached_member_schemes.get(&(prefix, name)))
                .or_else(|| self.private_member_schemes.get(&(prefix, name)))
                .cloned();
        }
        let qualified = *self.exposed_bindings.get(&name)?;
        if let Some(scheme) = self.type_env.lookup(qualified) {
            return Some(scheme.clone());
        }
        // `cached_member_schemes` is keyed by the pair, so recover the module
        // from the qualified name the exposure recorded.
        let (module, member) = self.interner.resolve(qualified).rsplit_once('.')?;
        let module = self.interner.lookup(module)?;
        let member = self.interner.lookup(member)?;
        self.cached_member_schemes.get(&(module, member)).cloned()
    }

    /// The module-qualified counterpart: `Module.f(..)` where `f` carries
    /// runtime class constraints.
    ///
    /// A constrained function's compiled arity is its source arity plus one
    /// leading dictionary per runtime-bearing constraint, on the CFG path and
    /// the AST path alike (see `compile_function_statement`). That convention
    /// has to hold across compilation units too, so an importing unit must
    /// supply the evidence the callee's own unit was compiled to expect —
    /// otherwise the call arrives one argument short (KI-061).
    fn try_build_constrained_module_member_call(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
        call_id: crate::syntax::expression::ExprId,
        call_span: Span,
    ) -> Option<Expression> {
        let Expression::MemberAccess { object, member, .. } = function else {
            return None;
        };
        let module_name = self.resolve_module_name_from_expr(object)?;
        let scheme = self.cached_member_schemes.get(&(module_name, *member))?.clone();
        self.build_dictionary_elaborated_call(
            &scheme,
            function.clone(),
            function.span(),
            arguments,
            call_id,
            call_span,
        )
    }

    /// Rebuild `callee(arguments)` with one leading dictionary argument per
    /// runtime-bearing constraint in `scheme`, or `None` when `scheme` needs
    /// no evidence or the evidence cannot be resolved here.
    fn build_dictionary_elaborated_call(
        &mut self,
        scheme: &crate::types::scheme::Scheme,
        callee: Expression,
        function_span: Span,
        arguments: &[Expression],
        call_id: crate::syntax::expression::ExprId,
        call_span: Span,
    ) -> Option<Expression> {
        let dictionary_constraint_count = scheme
            .constraints
            .iter()
            .filter(|constraint| self.is_runtime_dictionary_constraint(constraint))
            .count();
        if dictionary_constraint_count == 0 {
            return None;
        }

        // The rewritten call is compiled recursively. Do not prepend the
        // same evidence a second time when its first arguments are already
        // dictionary values emitted by this helper.
        if arguments.len() >= dictionary_constraint_count
            && arguments
                .iter()
                .take(dictionary_constraint_count)
                .all(|argument| self.looks_like_dictionary_argument_ast(argument))
        {
            return None;
        }

        let runtime_constraints = scheme
            .constraints
            .iter()
            .filter(|constraint| self.is_runtime_dictionary_constraint(constraint))
            .collect::<Vec<_>>();
        let mut elaborated_arguments =
            Vec::with_capacity(dictionary_constraint_count + arguments.len());
        for constraint in runtime_constraints {
            let type_args = self.resolve_constraint_type_args_ast_keeping_vars(
                constraint, scheme, call_id, arguments,
            )?;
            // A constraint instantiated at one of the enclosing function's own
            // type parameters has no instance to select: the evidence is the
            // dictionary this function was itself passed.
            let forwarded = type_args
                .iter()
                .any(|type_arg| !type_arg.free_vars().is_empty())
                .then(|| self.current_context_dictionary_ast(constraint.class_id, &type_args))
                .flatten();
            let dictionary = match forwarded {
                Some(dictionary) => dictionary,
                None => {
                    let type_args =
                        type_args.iter().map(Self::default_type_vars_to_int).collect::<Vec<_>>();
                    let dict_ref = self.class_env.resolve_dictionary_ref_by_id(
                        constraint.class_id,
                        &type_args,
                        &self.interner,
                    )?;
                    self.lower_dictionary_ref_ast(&dict_ref, function_span)
                }
            };
            elaborated_arguments.push(dictionary);
        }
        elaborated_arguments.extend_from_slice(arguments);
        Some(Expression::Call {
            function: Box::new(callee),
            arguments: elaborated_arguments,
            span: call_span,
            id: crate::syntax::expression::ExprId::UNSET,
        })
    }

    fn is_runtime_dictionary_constraint(
        &self,
        constraint: &crate::ast::type_infer::constraint::SchemeConstraint,
    ) -> bool {
        self.class_env.constraint_needs_dictionary(constraint)
    }

    fn looks_like_dictionary_argument_ast(&self, expression: &Expression) -> bool {
        match expression {
            Expression::Identifier { name, .. } => {
                self.interner.resolve(*name).starts_with("__dict_")
            }
            // A dictionary tuple holds one identifier per slot: a mangled
            // instance method, or — for a class with superclasses — the
            // `__dict_*` global standing for that superclass's evidence.
            // Missing the second kind made this return `false` for every
            // dictionary of a class that has a superclass, so the call was
            // elaborated again on each recompilation and the rewrite never
            // terminated.
            Expression::TupleLiteral { elements, .. } => {
                !elements.is_empty()
                    && elements.iter().all(|element| {
                        matches!(element, Expression::Identifier { name, .. }
                        if crate::types::class_env::is_generated_instance_method(
                            self.interner.resolve(*name),
                        ) || crate::types::class_env::is_dictionary_name(
                            self.interner.resolve(*name),
                        ))
                    })
            }
            Expression::Call { function, .. } => matches!(
                function.as_ref(),
                Expression::Identifier { name, .. } if self.interner.resolve(*name).starts_with("__dict_")
            ),
            _ => false,
        }
    }

    /// The historical defaulting for a constraint variable the call leaves
    /// undetermined and no enclosing dictionary can supply.
    ///
    /// NOTE (Proposal 0179): defaulting an undetermined variable to `Int` can
    /// dispatch to the wrong dictionary. It cannot simply decline — callers
    /// read an empty result as "no dictionary needed" and emit the call
    /// without it, which regresses the async/channel paths to an E1000 arity
    /// error. Removing this fallback belongs with Stage 2's strict dictionary
    /// arity contract, which gives callers a way to report the failure.
    fn default_type_vars_to_int(type_arg: &InferType) -> InferType {
        let substitution = type_arg.free_vars().into_iter().fold(
            TypeSubst::empty(),
            |mut substitution, type_var| {
                substitution.insert(
                    type_var,
                    InferType::Con(crate::types::type_constructor::TypeConstructor::Int),
                );
                substitution
            },
        );
        type_arg.apply_type_subst(&substitution)
    }

    /// Instantiate `constraint`'s type arguments at this call, from the
    /// argument and result types the call was inferred with.
    ///
    /// A variable that nothing at the call determines stays a variable. That
    /// is the caller's signal that the callee's evidence is the enclosing
    /// function's own — `sort<a: Ord>` calling `sort_by<a, b: Ord>` at
    /// `b = a` must forward its `Ord<a>` parameter, not pick an instance.
    fn resolve_constraint_type_args_ast_keeping_vars(
        &self,
        constraint: &crate::ast::type_infer::constraint::SchemeConstraint,
        scheme: &crate::types::scheme::Scheme,
        call_id: crate::syntax::expression::ExprId,
        arguments: &[Expression],
    ) -> Option<Vec<InferType>> {
        let InferType::Fun(param_tys, ret_ty, _) = &scheme.infer_type else {
            return None;
        };
        let param_offset = param_tys.len().saturating_sub(arguments.len());
        let call_result_ty = self.hm_expr_types.get(&call_id);
        let type_vars = constraint
            .type_args
            .iter()
            .flat_map(InferType::free_vars)
            .collect::<Vec<_>>()
            .into_iter();
        let mut substitution = TypeSubst::empty();
        for type_var in type_vars {
            let resolved = param_tys
                .iter()
                .enumerate()
                .skip(param_offset)
                .filter_map(|(index, param_ty)| {
                    let arg = arguments.get(index - param_offset)?;
                    let actual = self.hm_expr_types.get(&arg.expr_id())?;
                    crate::types::class_dispatch::match_constraint_type_var(
                        param_ty, actual, type_var,
                    )
                    .filter(|ty| !matches!(ty, InferType::Var(_)))
                })
                .next()
                .or_else(|| {
                    call_result_ty.and_then(|actual| {
                        crate::types::class_dispatch::match_constraint_type_var(
                            ret_ty, actual, type_var,
                        )
                        .filter(|ty| !matches!(ty, InferType::Var(_)))
                    })
                });
            if let Some(resolved) = resolved {
                substitution.insert(type_var, resolved);
            }
        }
        Some(
            constraint
                .type_args
                .iter()
                .map(|type_arg| type_arg.apply_type_subst(&substitution))
                .collect(),
        )
    }

    /// The full predicate type arguments for a class-method call.
    ///
    /// Shared by dispatch resolution and dictionary-argument construction so
    /// the two cannot disagree, and mirrors `LowerCtx::class_call_type_args`
    /// on the Core path.
    fn class_call_type_args(
        &self,
        class_id: crate::types::class_id::ClassId,
        method_name: crate::syntax::Identifier,
        arguments: &[Expression],
        call_id: crate::syntax::expression::ExprId,
    ) -> Option<Vec<Option<crate::types::infer_type::InferType>>> {
        let class_def = self.class_env.lookup_class_by_id(class_id)?.clone();
        let method = class_def.methods.iter().find(|m| m.name == method_name)?.clone();

        let actual_args: Vec<crate::types::infer_type::InferType> = arguments
            .iter()
            .filter_map(|arg| self.hm_expr_types.get(&arg.expr_id()).cloned())
            .collect();
        let actual_result = self.hm_expr_types.get(&call_id).cloned()?;

        // Code generation runs after inference, so a slot that is still a
        // variable here will stay one. It is reported as unknown rather than
        // guessed; a unique instance head can still supply it.
        let bindings = crate::types::class_predicate::class_param_bindings(
            &class_def,
            &method,
            &actual_args,
            &actual_result,
            &self.interner,
            || crate::types::infer_type::InferType::Var(u32::MAX),
        );
        Some(
            bindings
                .iter()
                .map(|b| match b.type_arg() {
                    Some(crate::types::infer_type::InferType::Var(_)) | None => None,
                    Some(ty) => Some(ty.clone()),
                })
                .collect(),
        )
    }

    fn resolve_direct_class_call_dict_args_ast(
        &mut self,
        method_name: crate::syntax::Identifier,
        arguments: &[Expression],
        call_id: crate::syntax::expression::ExprId,
        span: Span,
    ) -> Option<Vec<Expression>> {
        let class_id = self.class_env.resolve_method_class_id(
            self.current_module_prefix
                .map(crate::types::class_id::ModulePath::from_identifier)
                .unwrap_or(crate::types::class_id::ModulePath::EMPTY),
            method_name,
        )?;
        self.resolve_direct_class_call_dict_args_ast_for_id(
            class_id,
            method_name,
            arguments,
            call_id,
            span,
        )
    }

    fn resolve_direct_class_call_dict_args_ast_for_id(
        &mut self,
        class_id: crate::types::class_id::ClassId,
        method_name: crate::syntax::Identifier,
        arguments: &[Expression],
        call_id: crate::syntax::expression::ExprId,
        span: Span,
    ) -> Option<Vec<Expression>> {
        // Derive the full predicate the same way dispatch does, so the
        // dictionaries passed match the instance the call resolves to. Using
        // only the first argument produced an arity-1 predicate that could
        // never match a multi-parameter head.
        let known = self.class_call_type_args(class_id, method_name, arguments, call_id)?;
        let instance = self.class_env.unique_instance_for_known_args_by_id(
            class_id,
            &known,
            &self.interner,
        )?;
        // Use the selected head so an undetermined slot still contributes the
        // type the instance fixes it to.
        let actual_type_args =
            self.class_env.instantiate_instance_head(instance, &known, &self.interner)?;

        // See `AstLowerer::resolve_direct_class_call_dict_args`: an unmatched
        // head means a positionally matched multi-parameter instance, which
        // keeps its direct call with no dictionary arguments.
        let Some(requests) = self.class_env.resolve_instance_context_dictionary_requests_by_id(
            class_id,
            &actual_type_args,
            &self.interner,
        ) else {
            return Some(Vec::new());
        };
        let mut dicts = Vec::with_capacity(requests.len());
        for request in requests {
            let dictionary = match request.dictionary {
                Some(dict_ref) => self.lower_dictionary_ref_ast(&dict_ref, span),
                None => {
                    self.current_context_dictionary_ast(request.class_id, &request.type_args)?
                }
            };
            dicts.push(dictionary);
        }
        Some(dicts)
    }

    fn current_context_dictionary_ast(
        &mut self,
        class_id: crate::types::class_id::ClassId,
        wanted: &[crate::types::infer_type::InferType],
    ) -> Option<Expression> {
        let name = self.context_dictionary_symbol(class_id, wanted)?;
        Some(Expression::Identifier {
            name,
            span: Span::default(),
            id: crate::syntax::expression::ExprId::UNSET,
        })
    }

    /// The symbol naming the enclosing function's dictionary for `class_id` at
    /// type arguments `wanted`.
    ///
    /// A function constrained twice on one class holds `__dict_C` and
    /// `__dict_C_1`; which one a call means is decided by matching `wanted`
    /// against each constraint's own type arguments.
    fn context_dictionary_symbol(
        &mut self,
        class_id: crate::types::class_id::ClassId,
        wanted: &[crate::types::infer_type::InferType],
    ) -> Option<crate::syntax::Identifier> {
        let current = self.current_function_name?;
        let fallback = |compiler: &mut Self| {
            let name = compiler.interner.lookup(&crate::types::class_env::dictionary_prefix(
                class_id,
                &compiler.interner,
            ))?;
            compiler.symbol_table.resolve(name)?;
            Some(name)
        };
        let Some(scheme) = self.type_env.lookup(current) else {
            // Synthetic module-owned instance methods have an explicit
            // contextual dictionary parameter, but their qualified generated
            // name is not always present in the ordinary TypeEnv. The symbol
            // table still has the parameter, so use it as the AST fallback.
            return fallback(self);
        };

        // Candidates are this class's constraints, in declaration order, since
        // the dictionary parameter's suffix is that position.
        let candidates = scheme
            .constraints
            .iter()
            .filter(|constraint| constraint.class_id == class_id)
            .enumerate()
            .filter(|(_, constraint)| constraint.type_args.len() == wanted.len())
            .collect::<Vec<_>>();

        // Prefer an exact match before a structural one. `same_shape` treats
        // any two type variables as interchangeable, so on a context with more
        // than one constraint of the same class — `Eq<a>` and `Eq<b>` from
        // `deriving (Eq)` on `data Pair<a, b>` — every lookup would otherwise
        // match the first and both fields would be compared through `a`'s
        // dictionary. Falling back to `same_shape` keeps the case where
        // instantiation has renamed the variables and only the shape survives.
        let exact = candidates.iter().find(|(_, constraint)| {
            constraint.type_args.iter().zip(wanted).all(|(left, right)| left == right)
        });
        let structural = candidates.iter().find(|(_, constraint)| {
            constraint.type_args.iter().zip(wanted).all(|(left, right)| left.same_shape(right))
        });

        for (current_occurrence, _) in exact.into_iter().chain(structural) {
            let current_occurrence = *current_occurrence;
            let suffix = (current_occurrence > 0).then(|| format!("_{current_occurrence}"));
            let name = format!(
                "{}{}",
                crate::types::class_env::dictionary_prefix(class_id, &self.interner),
                suffix.unwrap_or_default()
            );
            let Some(name) = self.interner.lookup(&name) else {
                continue;
            };
            if self.symbol_table.resolve(name).is_some() {
                return Some(name);
            }
        }
        // A generated contextual instance method can have a qualified scheme
        // with no retained source constraint because its dictionary is already
        // an explicit leading parameter. Do not fall back when a same-class
        // constraint was present: that would collapse repeated constraints
        // onto the first dictionary. With no same-class candidate, the
        // canonical leading parameter is the correct generated-method route.
        if !scheme.constraints.iter().any(|constraint| constraint.class_id == class_id) {
            fallback(self)
        } else {
            None
        }
    }

    pub(super) fn lower_dictionary_ref_ast(
        &mut self,
        dict_ref: &crate::types::class_env::ResolvedDictionaryRef,
        span: Span,
    ) -> Expression {
        if dict_ref.context_args.is_empty() {
            if let Some(method_names) = self.dictionary_slot_symbol_names_ast(dict_ref.dict_name) {
                return Expression::TupleLiteral {
                    elements: method_names
                        .into_iter()
                        .map(|name| {
                            let name = self.interner.intern(&name);
                            if self.symbol_table.resolve(name).is_none() {
                                self.symbol_table.define(name, Span::default());
                            }
                            Expression::Identifier {
                                name,
                                span,
                                id: crate::syntax::expression::ExprId::UNSET,
                            }
                        })
                        .collect(),
                    span,
                    id: crate::syntax::expression::ExprId::UNSET,
                };
            }
            if let Some(methods) =
                self.class_env.dictionary_slot_symbols(dict_ref.dict_name, &self.interner)
            {
                return Expression::TupleLiteral {
                    elements: methods
                        .into_iter()
                        .map(|name| Expression::Identifier {
                            name,
                            span,
                            id: crate::syntax::expression::ExprId::UNSET,
                        })
                        .collect(),
                    span,
                    id: crate::syntax::expression::ExprId::UNSET,
                };
            }
            return Expression::Identifier {
                name: dict_ref.dict_name,
                span,
                id: crate::syntax::expression::ExprId::UNSET,
            };
        }

        Expression::Call {
            function: Box::new(Expression::Identifier {
                name: dict_ref.dict_name,
                span,
                id: crate::syntax::expression::ExprId::UNSET,
            }),
            arguments: dict_ref
                .context_args
                .iter()
                .map(|arg| self.lower_dictionary_ref_ast(arg, span))
                .collect(),
            span,
            id: crate::syntax::expression::ExprId::UNSET,
        }
    }

    fn dictionary_slot_symbol_names_ast(
        &self,
        dict_name: crate::syntax::Identifier,
    ) -> Option<Vec<String>> {
        let dict_name_str = self.interner.resolve(dict_name);
        self.class_env.instances.iter().find_map(|instance| {
            let type_name = instance.type_key.clone();
            if dict_name_str
                != crate::types::class_env::dictionary_name(
                    instance.class_id,
                    &type_name,
                    &self.interner,
                )
            {
                return None;
            }
            self.class_env.dictionary_slot_names(instance, &self.interner)
        })
    }
}

/// Collect every `name(args)` call in `block`, innermost first.
///
/// Only calls through a bare identifier are collected: a class method reached
/// through a dictionary projection or a qualified path is resolved elsewhere.
fn collect_class_method_calls(
    block: &Block,
    out: &mut Vec<(crate::syntax::Identifier, Expression, Vec<Expression>)>,
) {
    struct Collector<'a> {
        out: &'a mut Vec<(crate::syntax::Identifier, Expression, Vec<Expression>)>,
    }

    impl<'ast> crate::ast::visit::Visitor<'ast> for Collector<'_> {
        fn visit_expr(&mut self, expr: &'ast Expression) {
            if let Expression::Call { function, arguments, .. } = expr
                && let Expression::Identifier { name, .. } = function.as_ref()
            {
                self.out.push((*name, (**function).clone(), arguments.clone()));
            }
            crate::ast::visit::walk_expr(self, expr);
        }
    }

    let mut collector = Collector { out };
    crate::ast::visit::walk_block(&mut collector, block);
}

/// Whether a handle's body needs a frame of its own: when it can perform
/// (a call, perform or handle outside a lambda), unless it is already one
/// call with nothing to compute in its arguments. A body with a `return`
/// keeps its frame, since the `return` would leave the closure instead of the
/// function.
fn handle_body_needs_frame(expr: &Expression) -> bool {
    #[derive(Default)]
    struct Finds {
        returns: bool,
        performs: bool,
    }
    impl<'ast> crate::ast::visit::Visitor<'ast> for Finds {
        fn visit_stmt(&mut self, stmt: &'ast Statement) {
            if matches!(stmt, Statement::Return { .. }) {
                self.returns = true;
            }
            crate::ast::visit::walk_stmt(self, stmt);
        }
        fn visit_expr(&mut self, expr: &'ast Expression) {
            if matches!(
                expr,
                Expression::Call { .. } | Expression::Perform { .. } | Expression::Handle { .. }
            ) {
                self.performs = true;
            }
            // A lambda's body runs in a frame of its own.
            if !matches!(expr, Expression::Function { .. }) {
                crate::ast::visit::walk_expr(self, expr);
            }
        }
    }
    let one_call = matches!(expr, Expression::Call { function, arguments, .. }
        if matches!(function.as_ref(), Expression::Identifier { .. } | Expression::MemberAccess { .. })
            && arguments.iter().all(|arg| matches!(arg, Expression::Identifier { .. })));
    if one_call {
        return false;
    }
    let mut finds = Finds::default();
    crate::ast::visit::Visitor::visit_expr(&mut finds, expr);
    finds.performs && !finds.returns
}
