use super::*;
use crate::binding_groups::{PlanItem, plan_block};

impl<'a> InferCtx<'a> {
    // ── Program / statement inference ─────────────────────────────────────────

    /// Infer all top-level statements, each after the functions it uses.
    ///
    /// Phase A predeclares constructors and function names for recursive
    /// references; Phase B performs statement-by-statement inference.
    pub(super) fn infer_program(&mut self, program: &Program) {
        // Phase A0: predeclare top-level ADT constructors so functions can
        // reference constructors defined later in the file.
        self.predeclare_data_constructors_in_statements(&program.statements);

        // Phase A: pre-declare all top-level function names. Functions with a
        // complete explicit signature (all parameters annotated + return type)
        // get their declared polymorphic scheme so recursive call sites
        // instantiate at fresh types (Proposal 0159, Phase 3). Functions
        // lacking a complete signature fall back to the `Scheme::mono` slot
        // used for mutual-recursion forward references.
        for stmt in &program.statements {
            if let Statement::Function {
                name,
                span,
                type_params,
                parameters,
                parameter_types,
                return_type,
                effects,
                ..
            } = stmt
            {
                let scheme = self
                    .declared_fn_scheme(type_params, parameter_types, return_type, effects)
                    .unwrap_or_else(|| self.function_placeholder(parameters.len()));
                self.env.bind_with_span(*name, scheme, Some(*span));
            }
        }

        // Phase B: infer each top-level statement, a binding group at a time.
        //
        // @KI-117: in the plan's order, not the source's. A caller inferred
        // first would see only the callee's placeholder, and its call would
        // fix the callee's type and effects for everyone else.
        for item in plan_block(&program.statements) {
            match item {
                PlanItem::Group { members } => self.infer_binding_group(&members),
                PlanItem::Other(_, stmt) => self.infer_top_level_statement(stmt),
            }
        }
    }

    /// Infer a statement of a program or module body, and report the
    /// predicates it leaves over a variable nothing determines (E459).
    ///
    /// A function judges its own body and doesn't come here. A `let` or an
    /// expression at this level is not a definition, but `let n = largest([])`
    /// is ambiguous all the same: nothing can fix the list's element type, so
    /// no instance can be chosen. A `let`'s own type is determined, so a
    /// generalized binding is not judged ambiguous. A destructuring `let` is
    /// left alone: its type is spread over the names it binds.
    fn infer_top_level_statement(&mut self, stmt: &Statement) {
        let window = self.class_constraints.open_window();
        self.infer_statement(stmt);
        let binding_type = match stmt {
            Statement::Let { name, .. } => self
                .env
                .lookup(*name)
                .map(|scheme| scheme.infer_type.clone())
                .unwrap_or(InferType::Con(TypeConstructor::Unit)),
            Statement::Expression { .. } | Statement::Assign { .. } => {
                InferType::Con(TypeConstructor::Unit)
            }
            _ => return,
        };
        self.report_ambiguous_uses(&binding_type, window);
    }

    /// What a function without a complete signature is bound to until its body
    /// is inferred: a variable, whose number of parameters is kept beside it.
    fn function_placeholder(&mut self, arity: usize) -> Scheme {
        let placeholder = self.env.alloc_type_var_id();
        self.body_facts.placeholder_arity.insert(placeholder, arity);
        Scheme::mono(InferType::Var(placeholder))
    }

    /// Infer one binding group: every member is bound before any body is
    /// checked.
    ///
    /// A group of one is an ordinary, possibly self-recursive, definition and
    /// takes the path it always did. For a group of several — definitions that
    /// reference one another — the names are bound together first, so each
    /// body sees its siblings at a shared monotype rather than at whatever a
    /// per-scope predeclaration pass happened to leave behind. That is the
    /// difference that lets mutually recursive members resolve in a module
    /// scope, where predeclaration covers only functions carrying a complete
    /// signature.
    ///
    /// A member that already has a binding in this scope keeps it: the
    /// top-level and block passes predeclare ahead of this, and rebinding
    /// would shadow the scheme their forward references were typed against.
    fn infer_binding_group(&mut self, members: &[(usize, &Statement)]) {
        if members.len() > 1 {
            for (_, stmt) in members {
                let Statement::Function {
                    name,
                    span,
                    type_params,
                    parameters,
                    parameter_types,
                    return_type,
                    effects,
                    ..
                } = stmt
                else {
                    continue;
                };
                if self.env.is_bound_in_current_scope(*name) {
                    continue;
                }
                let scheme = self
                    .declared_fn_scheme(type_params, parameter_types, return_type, effects)
                    .unwrap_or_else(|| self.function_placeholder(parameters.len()));
                self.env.bind_with_span(*name, scheme, Some(*span));
            }
        }
        for (_, stmt) in members {
            self.infer_statement(stmt);
        }
    }

    /// Infer one statement and apply any side effects to environment/substitution state.
    ///
    /// Behavior:
    /// - Routes each statement variant to a focused inference helper.
    /// - Preserves top-level inference order.
    pub(super) fn infer_statement(&mut self, stmt: &Statement) {
        if self.infer_function_statement(stmt) {
            return;
        }
        match stmt {
            Statement::Let { name, type_annotation, value, span, .. } => {
                self.infer_let_binding(*name, *span, type_annotation.as_ref(), value);
            }
            Statement::LetDestructure { pattern, value, span, .. } => {
                let val_ty = self.infer_expression(value);
                self.bind_pattern_variables(pattern, &val_ty, *span);
            }
            Statement::Expression { expression, .. } => {
                // Evaluate for side effects; type is discarded.
                self.infer_expression(expression);
            }
            Statement::Assign { value, .. } => {
                self.infer_expression(value);
            }
            Statement::Module { name, body, .. } => self.infer_module(*name, body),
            Statement::Data { name, type_params, variants, .. } => {
                self.register_data_constructors(*name, type_params, variants);
            }
            // Import, Return at top-level: no HM inference needed.
            _ => {}
        }
    }

    /// Infer function declarations from a statement and return `true` when handled.
    fn infer_function_statement(&mut self, stmt: &Statement) -> bool {
        match stmt {
            Statement::Function {
                name,
                type_params,
                parameters,
                parameter_types,
                return_type,
                effects,
                body,
                span,
                id,
                intrinsic,
                ..
            } => {
                self.infer_function_declaration(FnInferInput {
                    name: *name,
                    fn_span: *span,
                    definition: *id,
                    type_params,
                    parameters,
                    parameter_types,
                    return_type,
                    effects,
                    body,
                    is_intrinsic: intrinsic.is_some(),
                });
                true
            }
            _ => false,
        }
    }

    /// Infer a `let` binding, apply optional annotation constraint, and generalize.
    ///
    /// Annotation mismatches are propagated through substitutions; primary
    /// diagnostics remain owned by compiler boundary checks.
    pub(super) fn infer_let_binding(
        &mut self,
        name: Identifier,
        let_span: Span,
        annotation: Option<&TypeExpr>,
        value: &Expression,
    ) {
        let window = self.class_constraints.open_window();
        // Propagation order (Proposal 0159): when the initializer benefits
        // from expected-type propagation, run check_expression BEFORE the
        // canonical annotation unify. Check mode emits per-sub-expression
        // diagnostics at precise spans; running it first primes the
        // `seen_error_keys` dedup so later broader diagnostics (list-level
        // unify, canonical annotation E300) don't duplicate the same
        // (expected, actual) pair at a vaguer span.
        let final_ty = match annotation {
            Some(ann) => self.infer_annotated_let_value(name, ann, value),
            None => self.infer_expression(value).apply_type_subst(&self.subst),
        };

        // Generalize the let binding (Hindley-Milner let-polymorphism).
        //
        // Read the environment *through* the substitution: a variable that only
        // reaches the environment via a predeclared placeholder is not free to
        // quantify, and reading the schemes as stored misses it — see
        // `TypeEnv::free_vars_through` and KI-096.
        self.solve_index_predicates(window);
        self.improve_from_sole_candidates(window);
        let final_ty = final_ty.apply_type_subst(&self.subst);
        let env_free = self.with_enclosing_skolems(self.env.free_vars_through(&self.subst));
        let scheme = self.finalize_binding_scheme(BindingSchemeSpec {
            infer_type: &final_ty,
            env_free_vars: &env_free,
            window,
            mode: MonoRestriction::Restricted,
            binder: name,
            span: let_span,
            definition: None,
        });
        self.records.binding_schemes.insert(value.expr_id(), scheme.clone());
        self.env.bind_value(name, scheme, None);
    }

    /// Infer an annotated `let` initializer, in the propagation order Proposal
    /// 0159 fixed: `check_expression` before the canonical annotation unify.
    fn infer_annotated_let_value(
        &mut self,
        name: Identifier,
        ann: &TypeExpr,
        value: &Expression,
    ) -> InferType {
        let mut row_var_env = self.row_vars_in_scope(&[]);
        // The enclosing signature's type parameters, so an annotation naming
        // one of them resolves to that rigid variable rather than to a nominal
        // type of the same name (KI-058). Cloned because the conversion needs
        // `&mut self`; the map holds one entry per declared parameter.
        let type_params = self.type_params_in_scope();
        let Some(ann_ty) = self.infer_type_from_annotation(ann, &type_params, &mut row_var_env)
        else {
            return self.infer_expression(value).apply_type_subst(&self.subst);
        };
        if benefits_from_check_propagation(value) {
            // The value is inferred again just below, which raises its
            // predicates at the same `ExprId`s, as for a checked call argument
            // (`infer_call_fixed_arity_path`). Keeping this pass's too recorded
            // each one twice: a method call read two dictionaries, and a
            // constrained call passed an extra one (KI-175).
            let check_pass = self.class_constraints.open_window();
            self.check_expression(value, &ann_ty);
            let _raised_again = self.class_constraints.close_window(check_pass);
        }
        let val_ty = self.infer_expression(value);
        self.check_let_annotation(name, ann, &ann_ty, value, &val_ty)
    }

    /// Unify a `let` binding's value type against its annotation, emitting
    /// E300 (Annotation Type Mismatch) on failure and recovering with the
    /// annotation type so downstream inference remains consistent.
    fn check_let_annotation(
        &mut self,
        name: Identifier,
        ann: &TypeExpr,
        ann_ty: &InferType,
        value: &Expression,
        val_ty: &InferType,
    ) -> InferType {
        match crate::types::unify::unify_core(
            val_ty,
            ann_ty,
            &self.subst,
            Span::default(),
            &mut self.env.counter,
            &self.skolem_vars,
        ) {
            Ok(s) => {
                self.subst = std::mem::take(&mut self.subst).compose(&s);
                val_ty.apply_type_subst(&self.subst)
            }
            Err(_) => {
                let val_resolved = val_ty.apply_type_subst(&self.subst);
                let ann_resolved = ann_ty.apply_type_subst(&self.subst);
                let name_str = self.interner.resolve(name).to_string();
                let ann_str = self.display_type(&ann_resolved);
                let val_str = self.display_type(&val_resolved);
                let diag = crate::diagnostics::compiler_errors::let_annotation_type_mismatch(
                    self.file_path.clone(),
                    ann.span(),
                    value.span(),
                    &name_str,
                    &ann_str,
                    &val_str,
                );
                self.errors.push(diag);
                ann_resolved
            }
        }
    }

    /// Infer a module body in an inner scope and export public function schemes.
    ///
    /// The body is inferred in the plan's order, as in [`Self::infer_program`].
    pub(super) fn infer_module(&mut self, module_name: Identifier, body: &Block) {
        let previous_module = self.current_module;
        self.current_module = crate::types::class_id::ModulePath::from_identifier(module_name);
        self.env.enter_scope();
        self.predeclare_data_constructors_in_statements(&body.statements);
        self.predeclare_module_members(&body.statements);
        for item in plan_block(&body.statements) {
            match item {
                PlanItem::Group { members } => {
                    self.infer_binding_group(&members);
                    for (_, member) in members {
                        self.capture_public_module_member_scheme(module_name, member);
                    }
                }
                PlanItem::Other(_, stmt) => {
                    self.infer_top_level_statement(stmt);
                    self.capture_public_module_member_scheme(module_name, stmt);
                }
            }
        }
        self.env.leave_scope();
        self.current_module = previous_module;
    }

    /// Predeclare module-scope `let` and explicitly-annotated function members.
    ///
    /// This mirrors the top-level Phase A pass, but runs inside the module's
    /// inner scope so recursive and forward references can resolve while
    /// preserving Proposal 0159's annotation-gated polymorphic predeclaration.
    fn predeclare_module_members(&mut self, statements: &[Statement]) {
        // Annotation-gated Phase A for modules (Proposal 0159, Phase 3):
        // only predeclare functions with a complete explicit signature,
        // using their declared polymorphic scheme so each call site
        // instantiates at fresh types. Unannotated helpers are left out —
        // the old `Scheme::mono(fresh)` predeclare caused distinct callers
        // to collapse their polymorphic parameters through a shared var
        // (see docs/internals/proposal_0159_investigation.md).
        for stmt in statements {
            self.predeclare_module_let(stmt);
            self.predeclare_module_function(stmt);
        }
    }

    /// Reserve a module-scope `let` binding before body inference.
    ///
    /// Annotated lets use their declared type as the monomorphic placeholder;
    /// unannotated lets receive a fresh inference variable to be refined once
    /// the initializer is visited.
    fn predeclare_module_let(&mut self, stmt: &Statement) {
        let Statement::Let { name, type_annotation, span, .. } = stmt else {
            return;
        };

        let scheme = match type_annotation {
            Some(annotation) => {
                let mut row_var_env = HashMap::new();
                TypeEnv::convert_type_expr_rec(
                    annotation,
                    &HashMap::new(),
                    self.interner,
                    &mut row_var_env,
                    &mut self.env.counter,
                )
                .map(Scheme::mono)
                .unwrap_or_else(|| {
                    let v = self.env.alloc_infer_type_var();
                    Scheme::mono(v)
                })
            }
            None => {
                let v = self.env.alloc_infer_type_var();
                Scheme::mono(v)
            }
        };
        self.env.bind_value(*name, scheme, Some(*span));
    }

    /// Bind a module function's declared polymorphic scheme when available.
    ///
    /// Functions without a complete explicit signature are left alone here and
    /// inferred normally during the statement pass.
    fn predeclare_module_function(&mut self, stmt: &Statement) {
        let Statement::Function {
            name,
            span,
            type_params,
            parameter_types,
            return_type,
            effects,
            ..
        } = stmt
        else {
            return;
        };

        if let Some(scheme) =
            self.declared_fn_scheme(type_params, parameter_types, return_type, effects)
        {
            self.env.bind_with_span(*name, scheme, Some(*span));
        }
    }

    /// Export the inferred scheme for a public module member after inference,
    /// and keep a private member's apart.
    ///
    /// Module consumers read the public schemes for qualified lookups and
    /// cross-module typechecking. A private member's scheme stays with the
    /// unit: the VM compiler reads a member's dictionary layout from it.
    fn capture_public_module_member_scheme(&mut self, module_name: Identifier, stmt: &Statement) {
        if let Statement::Function { is_public: false, name, .. } = stmt
            && !crate::types::class_env::is_generated_instance_method(self.interner.resolve(*name))
            && let Some(scheme) = self.env.lookup(*name).cloned()
        {
            self.private_member_schemes.insert((module_name, *name), scheme);
            return;
        }
        let name = match stmt {
            Statement::Function { is_public, name, .. }
                if *is_public
                    || crate::types::class_env::is_generated_instance_method(
                        self.interner.resolve(*name),
                    ) =>
            {
                *name
            }
            Statement::Let { is_public: true, name, .. } => *name,
            _ => return,
        };

        if let Some(scheme) = self.env.lookup(name).cloned() {
            self.module_member_schemes.insert((module_name, name), scheme);
        }
    }

    /// Span of the expression that determines a block's value in HM inference.
    /// Falls back to the full block span when the block has no value expression.
    pub(super) fn block_value_span(&self, block: &Block) -> Span {
        let mut value_span = block.span;
        for stmt in &block.statements {
            match stmt {
                Statement::Expression { expression, has_semicolon: false, .. } => {
                    value_span = expression.span();
                }
                Statement::Return { value: Some(expr), .. } => {
                    value_span = expr.span();
                }
                _ => {
                    value_span = block.span;
                }
            }
        }
        value_span
    }

    /// Predeclare nested function names so forward references and mutual
    /// recursion work inside function bodies (mirrors top-level Phase A).
    ///
    /// The guard asks whether *this* scope already declared the name, not
    /// whether the name is visible: a nested `fn` that shadows an outer one
    /// must still be predeclared here, or its siblings resolve their
    /// references to the outer definition instead of to it.
    fn predeclare_nested_functions(&mut self, block: &Block) {
        for stmt in &block.statements {
            if let Statement::Function { name, span, parameters, .. } = stmt
                && !self.env.is_bound_in_current_scope(*name)
            {
                let placeholder = self.function_placeholder(parameters.len());
                self.env.bind_with_span(*name, placeholder, Some(*span));
            }
        }
    }

    /// Infer the type of a block from the statement that gives its value.
    ///
    /// Returns `Unit` when the block has no value expression.
    pub(super) fn infer_block(&mut self, block: &Block) -> InferType {
        self.walk_block(block, Self::infer_block_value)
            .unwrap_or(InferType::Con(TypeConstructor::Unit))
    }

    /// Infer a block's statements, handing the one that gives its value to
    /// `value`. Returns what `value` did, or `None` for a block that is empty
    /// or ends in a function definition, whose value is `()`.
    pub(super) fn walk_block<T>(
        &mut self,
        block: &Block,
        mut value: impl FnMut(&mut Self, &Statement) -> T,
    ) -> Option<T> {
        self.predeclare_nested_functions(block);

        // @KI-117: the statements are inferred in the plan's order, as in
        // `infer_program`, but which one gives the value is a matter of where
        // they are written.
        let value_index = block_value_index(block);
        let mut result = None;
        for item in plan_block(&block.statements) {
            match item {
                PlanItem::Group { members } => self.infer_binding_group(&members),
                PlanItem::Other(index, stmt) if Some(index) == value_index => {
                    result = Some(value(self, stmt));
                }
                PlanItem::Other(_, stmt) => self.infer_statement(stmt),
            }
        }
        result
    }

    /// Infer the statement that gives a block its value, and return the
    /// value's type.
    fn infer_block_value(&mut self, stmt: &Statement) -> InferType {
        match stmt {
            Statement::Expression { expression, has_semicolon: false, .. } => {
                self.infer_expression(expression)
            }
            Statement::Return { value: Some(value), .. } => {
                let ty = self.infer_expression(value);
                self.record_return(&ty, value.span());
                ty
            }
            _ => {
                self.infer_statement(stmt);
                InferType::Con(TypeConstructor::Unit)
            }
        }
    }

    /// Record a `return` for the function or lambda being inferred, which
    /// compares it with its result.
    pub(super) fn record_return(&mut self, ty: &InferType, span: Span) {
        if let Some(frame) = self.body_facts.return_frames.last_mut() {
            frame.push((ty.clone(), span));
        }
    }
}

/// The position of the statement that gives `block` its value: its first
/// `return` of one, or else its last statement.
///
/// What follows the `return` is dead. It is still inferred, for its own
/// errors, but it is not the block's value.
fn block_value_index(block: &Block) -> Option<usize> {
    block
        .statements
        .iter()
        .position(|stmt| matches!(stmt, Statement::Return { value: Some(_), .. }))
        .or_else(|| block.statements.len().checked_sub(1))
}

/// Return true when a typed-`let` initializer benefits from expected-type
/// propagation into sub-expressions (per Proposal 0159, Phase 1 + follow-up).
fn benefits_from_check_propagation(expr: &Expression) -> bool {
    matches!(
        expr,
        Expression::If { .. }
            | Expression::Match { .. }
            | Expression::DoBlock { .. }
            | Expression::TupleLiteral { .. }
            | Expression::ListLiteral { .. }
            | Expression::ArrayLiteral { .. }
            | Expression::Hash { .. }
            | Expression::Cons { .. }
            | Expression::Some { .. }
            | Expression::Left { .. }
            | Expression::Right { .. }
    )
}
