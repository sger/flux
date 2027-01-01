use crate::ast::{Visitor, walk_block, walk_expr, walk_stmt};

use super::*;

impl<'a> InferCtx<'a> {
    // ── Function inference ────────────────────────────────────────────────────

    /// Infer a named function declaration and update its predeclared binding.
    ///
    /// Behavior:
    /// - Enters function local scope.
    /// - Infers parameter, effect, body, and return types.
    /// - Applies optional self-recursive return refinement for unannotated functions.
    /// - Finalizes and binds the resulting scheme in outer scope.
    ///
    /// Side effects:
    /// - Mutates environment scopes and substitution state.
    /// - May emit diagnostics indirectly through delegated inference/unification.
    ///
    /// Invariants:
    /// - Preserves existing function inference ordering and refinement conditions.
    pub(super) fn infer_function_declaration(&mut self, input: FnInferInput<'_>) {
        let constraint_start = self.binding_constraint_start();
        let own_params = self.allocate_type_parameter_vars(input.type_params);
        let tp_map = self.type_params_in_scope_with(own_params);
        let mut row_var_env = self.row_vars_in_scope(input.type_params);
        self.emit_declared_type_param_constraints(input.type_params, &tp_map);
        let skolem_ids = self.mark_signature_skolems(input.type_params, &tp_map);
        // The body needs these too: a `let` annotation may name one of them.
        self.signature_type_params.push(tp_map.clone());

        self.env.enter_scope();

        // Bind each parameter to its annotated type (or a fresh variable).
        let param_tys = self.infer_and_bind_parameter_types(
            &tp_map,
            &mut row_var_env,
            input.parameters,
            input.parameter_types,
        );
        let ambient = self.function_effects(input.effects, &mut row_var_env);

        let effect_checks = self.open_effect_checks(&row_var_env, input);
        let (body_ty, returns) = self.infer_body(&ambient, input.body);
        let mut ret_ty = self.infer_return_type_with_optional_annotation(
            &tp_map,
            &mut row_var_env,
            input.return_type,
            &body_ty,
            Some(input.name),
            input.body,
        );
        ret_ty = self.unify_early_returns(&ret_ty, &returns);

        if self.should_refine_self_recursive_return(input) {
            ret_ty =
                self.refine_unannotated_self_recursive_return(input, &param_tys, &ambient, &ret_ty);
        }

        let needs = self.take_body_needs();
        let ret_ty = self.improved(constraint_start, &ret_ty);
        self.close_effect_checks(effect_checks, &param_tys, &ambient, &needs);
        let needs = if self.has_inferred_effects(input) { needs } else { Vec::new() };
        self.unmark_skolems(&skolem_ids);
        self.signature_type_params.pop();

        self.finalize_and_bind_function_scheme(
            input.name,
            input.fn_span,
            input.definition,
            input.type_params,
            &param_tys,
            &ret_ty,
            &ambient,
            &needs,
            &row_var_env,
            constraint_start,
        )
    }

    /// Return the current index into `class_constraints` so one function can
    /// later slice out only the obligations it introduced during inference.
    fn binding_constraint_start(&self) -> constraint::CaptureWindow {
        self.class_constraints.open_window()
    }

    /// Return whether this function qualifies for the extra self-recursive
    /// return-refinement pass used for unannotated self recursion.
    fn should_refine_self_recursive_return(&self, input: FnInferInput<'_>) -> bool {
        input.return_type.is_none()
            && input.type_params.is_empty()
            && self.block_contains_self_call(input.body, input.name)
    }

    /// Mark the declared type parameters of a function as rigid (skolems)
    /// for the duration of body inference (Proposal 0159, Phase 2).
    fn mark_signature_skolems(
        &mut self,
        type_params: &[crate::syntax::statement::FunctionTypeParam],
        tp_map: &HashMap<Identifier, TypeVarId>,
    ) -> Vec<TypeVarId> {
        type_params
            .iter()
            .filter_map(|tp| tp_map.get(&tp.name).copied().map(|v| (tp.name, v)))
            .map(|(name, v)| {
                self.mark_skolem(v, name);
                v
            })
            .collect()
    }

    /// Construct a polymorphic scheme for a function with a complete explicit
    /// signature (all parameters annotated + return type annotated) so
    /// recursive call sites can instantiate it at fresh types rather than
    /// unifying against the current function's concrete param types.
    ///
    /// Returns `None` when any parameter type or the return type is missing,
    /// or when any annotation fails to lower — the caller then falls back to
    /// the `Scheme::mono(fresh_var)` side-channel.
    pub(super) fn declared_fn_scheme(
        &mut self,
        type_params: &[crate::syntax::statement::FunctionTypeParam],
        parameter_types: &[Option<TypeExpr>],
        return_type: &Option<TypeExpr>,
        effects: &[EffectExpr],
    ) -> Option<Scheme> {
        if parameter_types.iter().any(|ann| ann.is_none()) || return_type.is_none() {
            return None;
        }
        let own_params = self.allocate_type_parameter_vars(type_params);
        let mut forall: Vec<TypeVarId> = own_params.values().copied().collect();
        let tp_map = self.type_params_in_scope_with(own_params);
        let mut row_var_env = self.row_vars_in_scope(type_params);
        let enclosing_rows: HashSet<TypeVarId> = row_var_env.values().copied().collect();
        let param_tys: Vec<InferType> = parameter_types
            .iter()
            .map(|ann| {
                ann.as_ref()
                    .and_then(|t| self.infer_type_from_annotation(t, &tp_map, &mut row_var_env))
            })
            .collect::<Option<Vec<_>>>()?;
        let ret_ann = return_type.as_ref()?;
        let ret_ty = self.infer_type_from_annotation(ret_ann, &tp_map, &mut row_var_env)?;
        let effect_row = if effects.is_empty() && self.is_in_a_function() {
            // A nested function can do what the one around it may, and its
            // body, which says what it does, comes later.
            let row = self.unknown_effects();
            forall.extend(row.tail());
            row
        } else if effects.is_empty() {
            InferEffectRow::closed_empty()
        } else {
            self.infer_effect_row(effects, &mut row_var_env)
        };
        let fn_ty = InferType::Fun(param_tys, Box::new(ret_ty), effect_row);
        forall.extend(row_var_env.values().filter(|var| !enclosing_rows.contains(var)));
        forall.sort_unstable();
        forall.dedup();
        let constraints = self.declared_scheme_constraints(type_params, &tp_map);
        Some(Scheme { forall, constraints, infer_type: fn_ty })
    }

    /// The declared bounds of `type_params`, as the constraints of the
    /// signature's scheme.
    ///
    /// A reference to the function from inside its own binding group
    /// instantiates this scheme, so it raises these predicates there, and the
    /// solver answers them from the definition's givens. Without them a
    /// recursive call raised nothing and passed no dictionaries.
    fn declared_scheme_constraints(
        &mut self,
        type_params: &[crate::syntax::statement::FunctionTypeParam],
        tp_map: &HashMap<Identifier, TypeVarId>,
    ) -> Vec<constraint::SchemeConstraint> {
        let mut constraints = Vec::new();
        for type_param in type_params {
            let Some(type_var) = tp_map.get(&type_param.name).copied() else {
                continue;
            };
            for bound in &type_param.constraints {
                let type_args: Vec<InferType> = if bound.type_args.is_empty() {
                    vec![InferType::Var(type_var)]
                } else {
                    bound
                        .type_args
                        .iter()
                        .map(|arg| {
                            TypeEnv::infer_type_from_type_expr(arg, tp_map, self.interner)
                                .unwrap_or_else(|| self.env.alloc_infer_type_var())
                        })
                        .collect()
                };
                let class_id = self
                    .class_env
                    .as_ref()
                    .and_then(|env| env.resolve_class_id(self.current_module, bound.class_name))
                    .unwrap_or_else(|| {
                        crate::types::class_id::ClassId::from_local_name(bound.class_name)
                    });
                constraints.push(constraint::SchemeConstraint {
                    class_name: bound.class_name,
                    class_id,
                    type_args,
                    index: None,
                });
            }
        }
        constraints
    }

    /// The type parameters an annotation here may name: those of the functions
    /// around it.
    ///
    /// @KI-304: a nested function and a lambda read their annotations with this
    /// too. Without it, the `a` of an enclosing `fn outer<a>` is a nominal type
    /// that only shares the name.
    pub(super) fn type_params_in_scope(&self) -> HashMap<Identifier, TypeVarId> {
        self.signature_type_params.last().cloned().unwrap_or_default()
    }

    /// [`Self::type_params_in_scope`] for a function's own signature:
    /// `own_params` shadow the enclosing ones of the same name.
    fn type_params_in_scope_with(
        &self,
        own_params: HashMap<Identifier, TypeVarId>,
    ) -> HashMap<Identifier, TypeVarId> {
        let mut type_params = self.type_params_in_scope();
        type_params.extend(own_params);
        type_params
    }

    /// Allocate fresh HM type variables for explicit generic type parameters.
    fn allocate_type_parameter_vars(
        &mut self,
        type_params: &[crate::syntax::statement::FunctionTypeParam],
    ) -> HashMap<Identifier, TypeVarId> {
        type_params.iter().map(|param| (param.name, self.env.alloc_type_var_id())).collect()
    }

    /// Emit class constraints declared inline on function generic parameters.
    ///
    /// This reuses the normal wanted-constraint path so explicit bounds like
    /// `fn f<a: Eq + Show>(...)` flow through solving and scheme generation
    /// the same way as constraints inferred from operators or method calls.
    /// Lower each declared bound (`<a: Eq>`) to a wanted predicate.
    ///
    /// Each constraint carries its own span, so a diagnostic points at the
    /// bound rather than at the enclosing signature.
    fn emit_declared_type_param_constraints(
        &mut self,
        type_params: &[crate::syntax::statement::FunctionTypeParam],
        tp_map: &HashMap<Identifier, TypeVarId>,
    ) {
        for type_param in type_params {
            let Some(type_var) = tp_map.get(&type_param.name).copied() else {
                continue;
            };
            for constraint in &type_param.constraints {
                let class_name = constraint.class_name;
                // Proposal 0151, Phase 2: short-name constraint ambiguity (E456).
                //
                // If two or more classes share the same short name in
                // `class_env`, an explicit bound `<a: Foo>` is ambiguous
                // because the constraint solver cannot pick which class
                // the user meant. Fire E456 once per ambiguous bound.
                if self.report_ambiguous_class_constraint(class_name, constraint.span) {
                    continue;
                }

                // A bound written with explicit arguments (`where Convert<a, b>`)
                // carries all of them; the `<a: Eq>` spelling carries none and
                // constrains the parameter it is attached to. Emitting only the
                // attached variable dropped every further argument, so
                // `where Convert<a, b>` became the arity-1 predicate
                // `Convert<a>` and could not match a two-parameter instance.
                let type_args: Vec<InferType> = if constraint.type_args.is_empty() {
                    vec![InferType::Var(type_var)]
                } else {
                    constraint
                        .type_args
                        .iter()
                        .map(|arg| {
                            TypeEnv::infer_type_from_type_expr(arg, tp_map, self.interner)
                                .unwrap_or_else(|| self.env.alloc_infer_type_var())
                        })
                        .collect()
                };

                self.emit_class_constraint_args(
                    class_name,
                    type_args,
                    constraint.span,
                    constraint::WantedClassConstraintOrigin::ExplicitBound,
                );
            }
        }
    }

    /// Phase 2 helper: scan the class environment for classes sharing
    /// `short_name`. If two or more matches exist, emit E456 with a
    /// hint listing the conflicting owning modules.
    fn report_ambiguous_class_constraint(&mut self, short_name: Identifier, span: Span) -> bool {
        let Some(class_env) = self.class_env.as_ref() else {
            return false;
        };
        let matches: Vec<_> =
            class_env.nameable_classes().filter(|def| def.name == short_name).collect();
        if matches.len() < 2 {
            return false;
        }
        // A class declared in the module being compiled wins over one merely
        // in scope — the precedence `resolve_class_id` already applies, and
        // the constraint below resolves through it. Since Proposal 0179
        // Stage 8 the prelude contributes `Eq`, `Ord`, `Num`, `Show` and
        // `Semigroup` to every module, so without this any program declaring
        // a class of one of those names is ambiguous by construction and
        // cannot name its own class in a bound.
        if matches.iter().filter(|def| def.module == self.current_module).count() == 1 {
            return false;
        }

        let display_class = self.interner.resolve(short_name);
        let modules: Vec<String> = matches
            .iter()
            .map(|def| match def.module.as_identifier() {
                Some(id) => self.interner.resolve(id).to_string(),
                None => "<prelude>".to_string(),
            })
            .collect();
        let modules_display = modules.join(", ");

        let diagnostic = crate::diagnostics::diagnostic_for(
            &crate::diagnostics::compiler_errors::AMBIGUOUS_CLASS_CONSTRAINT,
        )
        .with_span(span)
        .with_message(format!(
            "Class constraint `{display_class}` is ambiguous: matches classes in {modules_display}."
        ))
        .with_hint_text(format!(
            "Two or more classes named `{display_class}` are visible. Qualify with the \
             owning module or use `import ... as Alias`."
        ));
        self.errors.push(diagnostic);
        true
    }

    /// Infer and bind function parameters in the current scope.
    ///
    /// Each parameter uses its annotation when provided, otherwise a fresh type
    /// variable. Bound parameter schemes are monomorphic.
    pub(super) fn infer_and_bind_parameter_types(
        &mut self,
        type_params: &HashMap<Identifier, TypeVarId>,
        row_var_env: &mut HashMap<Identifier, TypeVarId>,
        parameters: &[Identifier],
        parameter_types: &[Option<TypeExpr>],
    ) -> Vec<InferType> {
        let mut param_tys: Vec<InferType> = Vec::with_capacity(parameters.len());
        for (index, &param) in parameters.iter().enumerate() {
            let annotation = parameter_types.get(index).and_then(|opt| opt.as_ref());
            let ty = match annotation {
                Some(type_expr) => self
                    .infer_type_from_annotation(type_expr, type_params, row_var_env)
                    .unwrap_or_else(|| {
                        self.emit_invalid_annotation_diag(param, type_expr);
                        self.env.alloc_infer_type_var()
                    }),
                None => self.env.alloc_infer_type_var(),
            };
            param_tys.push(ty.clone());
            self.env.bind_value(param, Scheme::mono(ty), None);
        }
        param_tys
    }

    /// Emit E303 for a parameter whose type annotation could not be lowered.
    fn emit_invalid_annotation_diag(&mut self, param: Identifier, annotation: &TypeExpr) {
        let name = self.interner.resolve(param);
        let diag = Diagnostic::make_error(
            &crate::diagnostics::compiler_errors::INVALID_TYPE_ANNOTATION,
            &[],
            self.file_path.clone(),
            annotation.span(),
        )
        .with_primary_label(
            annotation.span(),
            format!("parameter `{name}` has an unresolvable type annotation"),
        );
        self.errors.push(diag);
    }

    /// Infer the function return type and enforce the optional annotation.
    ///
    /// When a return annotation is present, unifies the body type against it
    /// and emits E300 (Return Type Mismatch) on failure. HM is authoritative;
    /// downstream compiler boundary checks remain a fallback and the
    /// diagnostic aggregator dedupes overlapping E300s.
    pub(super) fn infer_return_type_with_optional_annotation(
        &mut self,
        type_params: &HashMap<Identifier, TypeVarId>,
        row_var_env: &mut HashMap<Identifier, TypeVarId>,
        return_type: &Option<TypeExpr>,
        body_ty: &InferType,
        fn_name: Option<Identifier>,
        body: &Block,
    ) -> InferType {
        match return_type {
            Some(ret_ann) => {
                match self.infer_type_from_annotation(ret_ann, type_params, row_var_env) {
                    Some(ann_ty) => {
                        self.check_return_annotation(fn_name, ret_ann, &ann_ty, body, body_ty)
                    }
                    None => body_ty.apply_type_subst(&self.subst),
                }
            }
            None => body_ty.apply_type_subst(&self.subst),
        }
    }

    /// `ty` after [`Self::improve_from_sole_candidates`] over `window`. Called
    /// before a signature's variables stop being rigid, which the improvement
    /// relies on.
    fn improved(&mut self, window: constraint::CaptureWindow, ty: &InferType) -> InferType {
        self.improve_from_sole_candidates(window);
        ty.apply_type_subst(&self.subst)
    }

    /// Infer a function or lambda body, collecting the `return` values in it
    /// for [`Self::unify_early_returns`].
    pub(super) fn infer_body(
        &mut self,
        ambient: &AmbientEffects,
        body: &Block,
    ) -> (InferType, Vec<(InferType, Span)>) {
        self.body_facts.return_frames.push(Vec::new());
        let body_ty = self.with_ambient_effect_row(ambient.clone(), |ctx| ctx.infer_block(body));
        let returns = self.body_facts.return_frames.pop().unwrap_or_default();
        (body_ty, returns)
    }

    /// Unify a body's early `return` values with its return type.
    ///
    /// The type of a block is its last value, so `if (n <= 1) { return n; }`
    /// typed only its own block, and an unannotated `fib` returned `?r`: every
    /// predicate over a recursive call's result (`fib(n - 1) + fib(n - 2)`
    /// raises `Add<?r>`) was left unsolved, and an annotated function never
    /// had its early returns checked against the annotation.
    pub(super) fn unify_early_returns(
        &mut self,
        ret_ty: &InferType,
        returns: &[(InferType, Span)],
    ) -> InferType {
        for (returned, span) in returns {
            self.unify_reporting(ret_ty, returned, *span);
        }
        ret_ty.apply_type_subst(&self.subst)
    }

    /// Whether `error`, from a body checked against its return annotation, is
    /// a mismatch no later inference can undo.
    ///
    /// An unresolved body is not one: a forward reference inside a library
    /// module, for instance, is left to the downstream boundary checks, since
    /// reporting it here is a false positive.
    ///
    /// @KI-304: a type parameter counts as known on both sides, because the
    /// body can't choose it. Leaving those out accepted
    /// `fn cast<a>(x: a) -> String { x }`, and native then read an `a` as a
    /// `String`.
    ///
    /// @KI-308: so does a failed pair whose heads differ, whatever variables
    /// are left. Leaving those out accepted `fn f() -> Int { None }`.
    fn is_certain_mismatch(&self, error: &UnifyError, body: &InferType, ann: &InferType) -> bool {
        let settled =
            |ty: &InferType| ty.free_type_vars().iter().all(|var| self.skolem_vars.contains(var));
        // An associated type over a variable still to be solved may reduce to
        // the type parameter it was compared with.
        let may_reduce =
            |ty: &InferType| !settled(ty) && crate::types::assoc_type::contains_unreduced(ty);
        let is_rigid_bind = matches!(error.kind, UnifyErrorKind::RigidBind(_));
        (settled(body) && settled(ann))
            || (is_rigid_bind && !may_reduce(body) && !may_reduce(ann))
            || self.is_head_conflict(error)
    }

    /// Whether the pair of types that `error` failed on can never unify,
    /// because their outermost constructors differ.
    ///
    /// The pair is the innermost one that failed, so `[None]` against
    /// `List<Int>` conflicts on `Option` against `Int`. A function against
    /// data counts too, though `InferType::heads_conflict` leaves functions
    /// undecided for the call-argument check.
    fn is_head_conflict(&self, error: &UnifyError) -> bool {
        if error.kind != UnifyErrorKind::Mismatch || error.effect_row {
            return false;
        }
        let expected = error.expected.apply_type_subst(&self.subst);
        let actual = error.actual.apply_type_subst(&self.subst);
        let is_data = |ty: &InferType| {
            matches!(ty, InferType::Con(_) | InferType::App(..) | InferType::Tuple(_))
        };
        let function_against_data =
            |a: &InferType, b: &InferType| matches!(a, InferType::Fun(..)) && is_data(b);
        expected.heads_conflict(&actual)
            || function_against_data(&expected, &actual)
            || function_against_data(&actual, &expected)
    }

    /// Unify the body type against the declared return annotation, emitting
    /// E300 on failure and recovering with the annotation type so downstream
    /// inference remains consistent.
    fn check_return_annotation(
        &mut self,
        fn_name: Option<Identifier>,
        ret_ann: &TypeExpr,
        ann_ty: &InferType,
        body: &Block,
        body_ty: &InferType,
    ) -> InferType {
        match crate::types::unify::unify_core(
            body_ty,
            ann_ty,
            &self.subst,
            Span::default(),
            &mut self.env.counter,
            &self.skolem_vars,
        ) {
            Ok(s) => {
                self.subst = std::mem::take(&mut self.subst).compose(&s);
                body_ty.apply_type_subst(&self.subst)
            }
            Err(error) => {
                let body_resolved = body_ty.apply_type_subst(&self.subst);
                let ann_resolved = ann_ty.apply_type_subst(&self.subst);
                if self.is_certain_mismatch(&error, &body_resolved, &ann_resolved) {
                    let fn_name_str = fn_name
                        .map(|n| self.interner.resolve(n).to_string())
                        .unwrap_or_else(|| "lambda".to_string());
                    let ann_str = self.display_type(&ann_resolved);
                    let body_str = self.display_type(&body_resolved);
                    let diag = crate::diagnostics::compiler_errors::fun_return_annotation_mismatch(
                        self.file_path.clone(),
                        ret_ann.span(),
                        self.block_value_span(body),
                        &fn_name_str,
                        &ann_str,
                        &body_str,
                    );
                    self.errors.push(diag);
                } else {
                    // @KI-179: not reported, because a type isn't fully known.
                    let value_span = self.block_value_span(body);
                    self.records.accepted_mismatches.insert(value_span);
                }
                ann_resolved
            }
        }
    }

    /// Infer one type annotation in the current type/row parameter context.
    ///
    /// Behavior:
    /// - Lowers a syntax level annotation into an HM type using the provided
    ///   type parameter map and row variable environment.
    ///
    /// Side effects:
    /// - May allocate fresh row/type variables by mutating `row_var_env` and
    ///   the type environment counter.
    ///
    /// Diagnostics:
    /// - Emits no diagnostics directly; callers choose fallback/error behavior.
    ///
    /// Returns:
    /// - `Some(InferType)` when lowering succeeds otherwise `None`.
    pub(super) fn infer_type_from_annotation(
        &mut self,
        annotation: &TypeExpr,
        type_params: &HashMap<Identifier, TypeVarId>,
        row_var_env: &mut HashMap<Identifier, TypeVarId>,
    ) -> Option<InferType> {
        let converted = TypeEnv::convert_type_expr_rec(
            annotation,
            type_params,
            self.interner,
            row_var_env,
            &mut self.env.counter,
        )?;

        // Proposal 0179 Stage 6: conversion cannot tell `Element<c>` from an
        // ordinary parameterized type — only the class environment knows which
        // names are associated types. Recognize them here, and reduce the ones
        // whose arguments already select an instance equation. An application
        // that cannot reduce is left standing: inside a function generic in
        // `c`, `Element<c>` is a type waiting for its call site, not an error.
        let Some(class_env) = self.class_env.as_ref() else {
            return Some(converted);
        };
        Some(crate::types::assoc_type::normalize_associated_types(
            &converted,
            class_env,
            self.interner,
        ))
    }

    /// Finalize and bind the inferred function scheme in the outer scope.
    #[allow(clippy::too_many_arguments)]
    fn finalize_and_bind_function_scheme(
        &mut self,
        name: Identifier,
        fn_span: Span,
        definition: crate::syntax::expression::ExprId,
        type_params: &[crate::syntax::statement::FunctionTypeParam],
        param_tys: &[InferType],
        ret_ty: &InferType,
        ambient: &AmbientEffects,
        needs: &[effects::BodyNeed],
        row_var_env: &HashMap<Identifier, TypeVarId>,
        constraint_start: constraint::CaptureWindow,
    ) {
        let final_param_tys: Vec<InferType> =
            param_tys.iter().map(|ty| ty.apply_type_subst(&self.subst)).collect();
        self.env.leave_scope();

        let effect_row = self.function_row(name, ambient, needs);
        let fn_ty = InferType::Fun(final_param_tys, Box::new(ret_ty.clone()), effect_row);

        // Close the loop with the group's predeclaration.
        //
        // A member of a recursive group is predeclared at `Scheme::mono(v)` so
        // its siblings can refer to it. Binding the inferred type over the top
        // of `v` — which is all this used to do — leaves `v` unconstrained, so a
        // sibling that already referred to the member holds a type nothing will
        // ever resolve. Ordinary calls survive that, because the call site
        // unifies arguments and results anyway; a *projection* does not, and
        // that is where it surfaced (KI-096).
        //
        // Bind at a monotype, infer the bodies, **unify**, then generalize — the
        // unify step of the standard binding-group algorithm.
        self.unify_with_group_predeclaration(name, &fn_ty, fn_span);
        self.solve_index_predicates(constraint_start);

        self.report_ambiguous_uses(&fn_ty, constraint_start);
        let scheme =
            if self.should_generalize_function(type_params, param_tys, &fn_ty, constraint_start) {
                let mut env_free_vars = self.with_enclosing_skolems(self.env.free_vars());
                env_free_vars.extend(self.group_tail(ambient, &fn_ty));
                self.finalize_binding_scheme(BindingSchemeSpec {
                    infer_type: &fn_ty,
                    env_free_vars: &env_free_vars,
                    window: constraint_start,
                    mode: MonoRestriction::Generalize,
                    binder: name,
                    span: fn_span,
                    definition: Some(definition),
                })
            } else {
                self.body_facts.mono_definition_types.push(fn_ty.clone());
                // @KI-272: each caller still chooses the signature's `|e`.
                // Shared, it would be the effects of whichever came first.
                let forall = self.own_open_rows(row_var_env, &fn_ty);
                Scheme { forall, ..Scheme::mono(fn_ty) }
            };

        self.records.binding_schemes.insert(definition, scheme.clone());
        self.env.bind_with_span(name, scheme, Some(fn_span));
    }

    /// Report the predicates a definition leaves over a variable nothing
    /// determines (E459), once per site.
    ///
    /// Judged here rather than in `decide_quantification` because a definition
    /// bound at a monotype never reaches that, and because it needs what only
    /// this context knows: which variables other definitions own, and whether
    /// the definition already failed — an arity error leaves its arguments
    /// unconstrained, and calling that ambiguity would only repeat it.
    pub(super) fn report_ambiguous_uses(
        &mut self,
        fn_ty: &InferType,
        window: constraint::CaptureWindow,
    ) {
        let _timer = crate::shared::pass_times::start("ambiguous uses");
        if self.body_facts.arity_mismatches.iter().any(|&position| position >= window.simple) {
            return;
        }
        let constraints = self.class_constraints.captured_since(window);
        // @KI-154: check the constraints first, because collecting the environment's variables
        // for every definition takes time that grows with the square of their number.
        if !crate::types::quantify::may_have_ambiguous_uses(
            &constraints,
            &self.subst,
            self.class_env.as_ref(),
        ) {
            return;
        }
        let also_determined: HashSet<TypeVarId> = self
            .body_facts
            .mono_definition_types
            .iter()
            .flat_map(|ty| ty.apply_type_subst(&self.subst).free_vars())
            .collect();
        let ambiguous = crate::types::quantify::ambiguous_uses(
            &constraints,
            fn_ty,
            &self.env.free_vars_through(&self.subst),
            &also_determined,
            &self.subst,
            self.class_env.as_ref(),
            self.interner,
        );
        for (constraint, diagnostic) in ambiguous {
            let key =
                (constraint.span.start.line, constraint.span.start.column, constraint.class_id);
            if self.body_facts.reported_ambiguous.insert(key) {
                self.errors.push(diagnostic);
            }
        }
    }

    /// Whether a definition's inferred type is generalized rather than bound at
    /// a monotype.
    ///
    /// True for one that declared type parameters, and for an unannotated one
    /// that takes parameters and raised **no class constraints**. An index
    /// predicate is none: a caller raises it again and passes nothing for it.
    ///
    /// Generalizing by arity alone was attempted and reverted: an unannotated
    /// helper then becomes *constrained*, its specialised lowering goes with it
    /// (`IAdd` becomes a dictionary call), and the dictionaries it now needs are
    /// plumbed by the six re-resolution sites that 0186 stage 5 exists to
    /// replace. Both of those are 0.0.8.
    ///
    /// Neither applies to a definition with no constraints. `fn fst(p) { p.0 }`
    /// has no dictionary to plumb and no specialised arithmetic to lose, so the
    /// reason to withhold generalization does not reach it — and this is the
    /// larger half of the unannotated helpers people write. `fn double(x)
    /// { x + x }` raises `Num` and stays monomorphic until the evidence
    /// translation lands.
    fn should_generalize_function(
        &self,
        type_params: &[crate::syntax::statement::FunctionTypeParam],
        param_tys: &[InferType],
        fn_ty: &InferType,
        constraint_start: constraint::CaptureWindow,
    ) -> bool {
        if !type_params.is_empty() {
            return true;
        }
        let unconstrained = self.class_constraints.simple[constraint_start.simple..]
            .iter()
            .all(|constraint| constraint.index_key().is_some())
            && !self.shares_var_with_pending_field_predicate(fn_ty, constraint_start);
        !param_tys.is_empty() && unconstrained
    }

    /// Whether `fn_ty` mentions a variable some *undischarged* field or tuple
    /// predicate is still waiting to have determined.
    ///
    /// Raising no constraint of its own is not enough to make a definition safe
    /// to generalize. A predicate belongs to whichever definition *performed*
    /// the access, but the receiver often arrives from a caller that merely
    /// passes it along — `jump_step(axis, ..)` forwards `axis` to
    /// `jump_step_up`, which projects `axis.1`. Generalizing the forwarder
    /// quantifies that variable, so every call instantiates a fresh copy and the
    /// pinned receiver inside the callee is determined by nothing. It is the
    /// disconnect of KI-095 and KI-096 arriving by a
    /// third route, and it broke four example programs when the rule was first
    /// written without this test.
    ///
    /// Pinning already covers the definition that owns the predicate. This
    /// covers everyone the receiver passes through on its way there.
    ///
    /// An index predicate this definition raised itself goes on its scheme, so
    /// only one raised before `window` counts.
    fn shares_var_with_pending_field_predicate(
        &self,
        fn_ty: &InferType,
        window: constraint::CaptureWindow,
    ) -> bool {
        let Some(module) = self.field_predicate_module else {
            return false;
        };
        let own_vars = fn_ty.apply_type_subst(&self.subst).free_vars();
        if own_vars.is_empty() {
            return false;
        }
        self.class_constraints
            .simple
            .iter()
            .enumerate()
            .filter(|(position, constraint)| {
                constraint.class_id.module == module
                    && (constraint.index_key().is_none() || *position < window.simple)
            })
            .flat_map(|(_, constraint)| constraint.type_args.iter())
            .any(|arg| {
                arg.apply_type_subst(&self.subst)
                    .free_vars()
                    .iter()
                    .any(|var| own_vars.contains(var))
            })
    }

    /// Whether a function without a `with` takes its effects from its body. Any
    /// other one does nothing, and what its body does is reported there.
    fn has_inferred_effects(&self, input: FnInferInput<'_>) -> bool {
        // An `intrinsic fn`'s signature is trusted, and has no `with` when the
        // primitive does nothing its caller must allow.
        if input.is_intrinsic {
            return false;
        }
        let is_annotated =
            input.return_type.is_some() || input.parameter_types.iter().any(Option::is_some);
        !is_annotated || self.is_in_a_function()
    }

    /// Unify a finished function type with the placeholder its binding group
    /// predeclared, if that is what the enclosing scope currently holds.
    ///
    /// The placeholder is recognised by its *stored* shape — a scheme with no
    /// `forall` whose type is a bare variable — rather than by resolving it
    /// through the substitution. By this point a sibling's call has usually
    /// already unified that variable with a function type, so the resolved form
    /// says nothing; the stored form still distinguishes a predeclared slot
    /// from a real earlier binding, whose type is a `Fun`.
    ///
    /// Restricted to the innermost scope on purpose. A nested `fn` may shadow an
    /// outer function of the same name, and unifying with *that* would tie two
    /// unrelated definitions together — the failure mode of
    /// KI-088, in a different pass.
    fn unify_with_group_predeclaration(&mut self, name: Identifier, fn_ty: &InferType, span: Span) {
        if !self.env.is_bound_in_current_scope(name) {
            return;
        }
        let Some(scheme) = self.env.lookup(name) else {
            return;
        };
        if !scheme.forall.is_empty() {
            return;
        }
        let InferType::Var(_) = scheme.infer_type else {
            return;
        };
        let placeholder = scheme.infer_type.apply_type_subst(&self.subst);

        // Parameters and result here, and the effect row apart. The
        // placeholder's row is open, for what the siblings' calls couldn't know
        // yet, and unifying the whole types would leave the result unbound
        // whenever the rows disagree.
        if let (
            InferType::Fun(placeholder_params, placeholder_ret, _),
            InferType::Fun(params, ret, _),
        ) = (&placeholder, fn_ty)
            && placeholder_params.len() == params.len()
        {
            let pairs: Vec<(InferType, InferType)> =
                placeholder_params.iter().cloned().zip(params.iter().cloned()).collect();
            let placeholder_ret = (**placeholder_ret).clone();
            let ret = (**ret).clone();
            for (expected, actual) in pairs {
                self.unify_reporting(&expected, &actual, span);
            }
            self.unify_reporting(&placeholder_ret, &ret, span);
            self.solve_group_row(name, fn_ty);
            return;
        }

        // Still an unresolved variable: nothing has shaped it yet, so binding it
        // to the whole function type is right and there is no row to conflict.
        if matches!(placeholder, InferType::Var(_)) {
            self.unify_reporting(&placeholder, fn_ty, span);
        }
    }

    /// Run a second pass for unannotated self recursive functions to refine type.
    ///
    /// This preserves existing T11 behavior by feeding recursive call result
    /// constraints back into the function return slot.
    pub(super) fn refine_unannotated_self_recursive_return(
        &mut self,
        input: FnInferInput<'_>,
        param_tys: &[InferType],
        ambient: &AmbientEffects,
        current_ret: &InferType,
    ) -> InferType {
        let FnInferInput { name, parameters, body, .. } = input;
        self.env.enter_scope();
        let refined_param_tys: Vec<InferType> =
            param_tys.iter().map(|ty| ty.apply_type_subst(&self.subst)).collect();
        for (param_name, param_ty) in parameters.iter().zip(refined_param_tys.iter()) {
            self.env.bind_value(*param_name, Scheme::mono(param_ty.clone()), None);
        }
        let ret_slot = self.env.alloc_infer_type_var();
        let row = if ambient.is_declared {
            ambient.row.apply_row_subst(&self.subst)
        } else {
            self.unknown_effects()
        };
        let self_fn_ty = InferType::Fun(refined_param_tys, Box::new(ret_slot.clone()), row);
        self.env.bind(name, Scheme::mono(self_fn_ty));
        // This pass exists to refine a type, not to raise obligations: the first
        // pass already raised every predicate in the body, at the same
        // `ExprId`s. Keeping the second copy recorded each one twice, so an
        // operator in an unannotated recursive helper showed `raised=2` for its
        // one dictionary. Drop what this pass raises; the unifications it made
        // stay.
        let second_pass = self.class_constraints.open_window();
        let (second_body_ty, second_returns) = self.infer_body(ambient, body);
        let _raised_again = self.class_constraints.close_window(second_pass);
        // @KI-332: nothing else reports a body whose type isn't the one its
        // recursive calls were used at.
        let refined_ret =
            self.unify_reporting(&ret_slot, &second_body_ty, self.block_value_span(body));
        // The first pass already reported any `return` that disagrees.
        for (returned, _) in &second_returns {
            self.unify_silent(&ret_slot, returned);
        }
        self.env.leave_scope();
        let refined_resolved = refined_ret.apply_type_subst(&self.subst);
        let current_resolved = current_ret.apply_type_subst(&self.subst);
        let current_concrete = Self::is_fully_concrete(&current_resolved);
        let refined_concrete = Self::is_fully_concrete(&refined_resolved);

        if current_concrete && !refined_concrete {
            current_resolved
        } else if (refined_concrete && !current_concrete) || !current_ret.is_concrete() {
            refined_resolved
        } else if !refined_resolved.is_concrete() {
            // Keep the prior concrete inference when the refinement pass did not
            // increase precision and would otherwise fall back to an unresolved variable.
            current_resolved
        } else {
            self.unify_silent(&current_resolved, &refined_resolved).apply_type_subst(&self.subst)
        }
    }

    /// Return `true` when any statement in `block` contains a self call to `name`.
    pub(super) fn block_contains_self_call(&self, block: &Block, name: Identifier) -> bool {
        let mut search = SelfCallSearch::new(name);
        search.visit_block(block);
        search.found
    }
}

/// Read-only AST search for direct self-calls to a named function.
///
/// Short-circuits on first match. Does not descend into nested function literals.
struct SelfCallSearch {
    target_name: Identifier,
    found: bool,
}

impl SelfCallSearch {
    /// Create a new self call search instance for `target_name`.
    fn new(target_name: Identifier) -> Self {
        Self { target_name, found: false }
    }
}

impl<'ast> Visitor<'ast> for SelfCallSearch {
    /// Walk child statements, short-circuiting if already found.
    fn visit_block(&mut self, block: &'ast Block) {
        if self.found {
            return;
        }
        walk_block(self, block);
    }

    /// Walk child expressions, short-circuiting if already found.
    fn visit_stmt(&mut self, stmt: &'ast Statement) {
        if self.found {
            return;
        }
        walk_stmt(self, stmt);
    }

    /// Mark found on direct `target_name(...)` call; skip nested function bodies.
    fn visit_expr(&mut self, expr: &'ast Expression) {
        if self.found {
            return;
        }
        if let Expression::Call { function, .. } = expr
            && let Expression::Identifier { name, .. } = function.as_ref()
            && *name == self.target_name
        {
            self.found = true;
            return;
        }
        if matches!(expr, Expression::Function { .. }) {
            return;
        }
        walk_expr(self, expr);
    }
}
