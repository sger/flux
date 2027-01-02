//! Binding groups: functions that call each other get their types together.
//!
//! While the bodies of a group are inferred, each member has one type that all
//! its uses share. Then the whole group is made generic at once, over the same
//! type variables and the same class constraints. Every member takes a
//! dictionary for each of these constraints, so one that calls another has the
//! dictionaries to pass on.

use super::*;
use crate::binding_groups::recursive_groups;

/// The use of a function inside its own group, where it has no scheme yet.
#[derive(Debug, Clone, Copy)]
pub(super) struct GroupUse {
    /// The variable the function is bound to until its type is known.
    placeholder: TypeVarId,
    expr: ExprId,
    span: Span,
}

/// A function whose body has been inferred, and whose type is not yet generic.
pub(super) struct InferredFunction<'a> {
    pub(super) input: FnInferInput<'a>,
    pub(super) fn_ty: InferType,
    pub(super) ambient: AmbientEffects,
    /// The effect rows its signature names.
    pub(super) row_vars: HashMap<Identifier, TypeVarId>,
    /// Where the predicates of its body start.
    pub(super) window: constraint::CaptureWindow,
    /// What it was bound to, unless its signature is complete.
    pub(super) placeholder: Option<TypeVarId>,
    /// Where its body uses the functions of its group.
    pub(super) uses: Vec<GroupUse>,
}

impl InferredFunction<'_> {
    /// Whether the signature writes a class constraint, which then has to be
    /// all that the body needs.
    fn declares_constraints(&self) -> bool {
        self.input.type_params.iter().any(|param| !param.constraints.is_empty())
    }
}

impl<'a> InferCtx<'a> {
    /// What a function without a complete signature is bound to until its body
    /// is inferred: a variable, whose number of parameters is kept beside it.
    pub(super) fn function_placeholder(&mut self, arity: usize) -> Scheme {
        let placeholder = self.env.alloc_type_var_id();
        self.body_facts.placeholder_arity.insert(placeholder, arity);
        Scheme::mono(InferType::Var(placeholder))
    }

    /// The placeholder that `scheme` is, if it is one.
    fn as_placeholder(&self, scheme: &Scheme) -> Option<TypeVarId> {
        match scheme.infer_type {
            InferType::Var(var) if scheme.forall.is_empty() => {
                self.body_facts.placeholder_arity.contains_key(&var).then_some(var)
            }
            _ => None,
        }
    }

    /// The placeholder that the current scope binds `name` to.
    pub(super) fn placeholder_of(&self, name: Identifier) -> Option<TypeVarId> {
        if !self.env.is_bound_in_current_scope(name) {
            return None;
        }
        self.as_placeholder(self.env.lookup(name)?)
    }

    /// Remember that `expr` uses a function whose type isn't known yet, if
    /// `scheme` says so. [`Self::pass_group_dictionaries`] completes the use.
    pub(super) fn record_group_use(&mut self, scheme: &Scheme, expr: &Expression) {
        if let Some(placeholder) = self.as_placeholder(scheme) {
            let (expr, span) = (expr.expr_id(), expr.span());
            self.body_facts.group_uses.push(GroupUse { placeholder, expr, span });
        }
    }

    /// Infer one binding group: every member is bound before any body is
    /// checked.
    ///
    /// A member that already has a binding in this scope keeps it: the
    /// top-level and block passes predeclare ahead of this, and rebinding
    /// would shadow the scheme their forward references were typed against.
    ///
    /// A member with a complete signature is not part of what has to be
    /// inferred together, since its callers read its type from the signature.
    /// The others can fall into smaller groups without it.
    pub(super) fn infer_binding_group(&mut self, members: &[&Statement]) {
        for member in members {
            self.predeclare_group_member(member);
        }
        let (inferred, declared): (Vec<&Statement>, Vec<&Statement>) =
            members.iter().partition(|member| {
                FnInferInput::of(member)
                    .is_some_and(|input| self.placeholder_of(input.name).is_some())
            });
        for group in recursive_groups(&inferred) {
            let inputs = group.into_iter().filter_map(FnInferInput::of);
            let functions = inputs.map(|input| self.infer_function(input)).collect();
            self.generalize_group(functions);
        }
        for input in declared.into_iter().filter_map(FnInferInput::of) {
            let function = self.infer_function(input);
            self.generalize_group(vec![function]);
        }
    }

    /// Bind a member of a group to the type its signature declares, or to a
    /// placeholder.
    fn predeclare_group_member(&mut self, member: &Statement) {
        let Some(input) = FnInferInput::of(member) else {
            return;
        };
        if self.env.is_bound_in_current_scope(input.name) {
            return;
        }
        let scheme = self
            .declared_fn_scheme(
                input.type_params,
                input.parameter_types,
                input.return_type,
                input.effects,
            )
            .unwrap_or_else(|| self.function_placeholder(input.parameters.len()));
        self.env.bind_with_span(input.name, scheme, Some(input.fn_span));
    }

    /// Take the uses of the group's own functions recorded since `start`. Those
    /// of a group around it stay for that one.
    pub(super) fn take_group_uses(&mut self, start: usize) -> Vec<GroupUse> {
        self.body_facts.group_uses.split_off(start)
    }

    /// Make the types of a group generic, and bind its functions to them.
    fn generalize_group(&mut self, mut group: Vec<InferredFunction<'_>>) {
        let Some(window) = group.first().map(|function| function.window) else {
            return;
        };
        self.return_outer_uses(&mut group);
        self.solve_index_predicates(window);
        for function in &mut group {
            function.fn_ty = function.fn_ty.apply_type_subst(&self.subst);
        }
        let group_ty = group_type(&group);
        self.report_ambiguous_uses(&group_ty, window);
        let schemes = if self.should_generalize_group(&group, &group_ty, window) {
            self.generic_group_schemes(&group, &group_ty, window)
        } else {
            self.shared_group_schemes(&group)
        };
        for (function, scheme) in group.iter().zip(schemes) {
            let FnInferInput { name, definition, fn_span, .. } = function.input;
            self.records.binding_schemes.insert(definition, scheme.clone());
            self.env.bind_finished(name, scheme, Some(fn_span));
        }
    }

    /// Hand the uses of a function outside `group` to the group it belongs to.
    fn return_outer_uses(&mut self, group: &mut [InferredFunction<'_>]) {
        let own: HashSet<TypeVarId> = group.iter().filter_map(|f| f.placeholder).collect();
        for function in group {
            let (uses, outer) = function
                .uses
                .drain(..)
                .partition(|used: &GroupUse| own.contains(&used.placeholder));
            function.uses = uses;
            self.body_facts.group_uses.extend(outer);
        }
    }

    /// Whether the types of a group are made generic, rather than shared by all
    /// their uses.
    ///
    /// They are, if a function declares type parameters or takes parameters. A
    /// function without either is like a value, whose type its uses decide.
    ///
    /// @KI-366: one with an operator wasn't generic. A caller in another module
    /// couldn't say which type's operator to use, and got the built-in one.
    fn should_generalize_group(
        &self,
        group: &[InferredFunction<'_>],
        group_ty: &InferType,
        window: constraint::CaptureWindow,
    ) -> bool {
        group.iter().any(|function| !function.input.type_params.is_empty())
            || (group.iter().any(|function| !function.input.parameters.is_empty())
                && !self.shares_var_with_pending_field_predicate(group_ty, window))
    }

    /// The schemes of a group that isn't generic.
    fn shared_group_schemes(&mut self, group: &[InferredFunction<'_>]) -> Vec<Scheme> {
        let schemes = group.iter().map(|function| {
            self.body_facts.mono_definition_types.push(function.fn_ty.clone());
            // @KI-272: each caller still chooses the signature's `|e`.
            // Shared, it would be the effects of whichever came first.
            let forall = self.own_open_rows(&function.row_vars, &function.fn_ty);
            Scheme { forall, ..Scheme::mono(function.fn_ty.clone()) }
        });
        schemes.collect()
    }

    /// The schemes of a generic group, all with the same constraints.
    fn generic_group_schemes(
        &mut self,
        group: &[InferredFunction<'_>],
        group_ty: &InferType,
        window: constraint::CaptureWindow,
    ) -> Vec<Scheme> {
        let mut decided = self.decide_group(group, group_ty, window);
        let scopes = self.close_group_scopes(group, &decided);
        self.errors.extend(std::mem::take(&mut decided.diagnostics));
        if !decided.default_subst.is_empty() {
            self.subst = std::mem::take(&mut self.subst).compose(&decided.default_subst);
        }
        let schemes: Vec<Scheme> =
            group.iter().map(|function| self.member_scheme(function, &decided)).collect();
        self.remember_untyped_vars(&decided.forall);
        for (function, mut scope) in group.iter().zip(scopes) {
            self.pass_group_dictionaries(function, group, &schemes, &mut scope);
            self.class_constraints.implications.push(constraint::Implication {
                givens: decided.scheme_constraints.clone(),
                quantified: decided.forall.clone(),
                wanted: scope,
                span: function.input.fn_span,
                binder: function.input.name,
                definition: function.input.definition,
            });
        }
        schemes
    }

    /// Decide what a group is generic over.
    ///
    /// Every member takes a dictionary for each constraint. One over a type that
    /// a member's own type doesn't mention can't be chosen by that member's
    /// callers, so such a type is left for the uses of the group to settle.
    fn decide_group(
        &self,
        group: &[InferredFunction<'_>],
        group_ty: &InferType,
        window: constraint::CaptureWindow,
    ) -> Quantified {
        let constraints = self.class_constraints.captured_since(window);
        let mut vars = group_ty.free_vars();
        vars.extend(
            constraints
                .iter()
                .flat_map(|constraint| &constraint.type_args)
                .flat_map(|arg| arg.apply_type_subst(&self.subst).free_vars()),
        );
        let mut fixed = self.group_environment(group, &vars);
        fixed.extend(self.untyped_constraint_vars(&constraints));
        fixed.extend(self.waiting_vars());
        loop {
            let decided = decide_quantification(QuantifySpec {
                infer_type: group_ty,
                env_free_vars: &fixed,
                constraints: &constraints,
                current_subst: &self.subst,
                class_env: self.class_env.as_ref(),
                interner: self.interner,
                restriction: MonoRestriction::Generalize,
                is_context_declared: group.iter().all(InferredFunction::declares_constraints),
                is_instance_method: crate::types::class_env::is_generated_instance_method(
                    self.interner.resolve(group[0].input.name),
                ),
            });
            let unshared = unshared_constraint_vars(group, &decided);
            if unshared.is_empty() {
                return decided;
            }
            fixed.extend(unshared);
        }
    }

    /// Those of a group's type variables, `vars`, that aren't for it to be
    /// generic over: the definitions around it have them too, or a member
    /// without parameters, whose uses settle its type.
    ///
    /// @KI-341: a type around it is read as it is now. As it was stored, it can
    /// be missing a variable that it has had since.
    fn group_environment(
        &self,
        group: &[InferredFunction<'_>],
        vars: &HashSet<TypeVarId>,
    ) -> HashSet<TypeVarId> {
        // @KI-154: nothing is left open in most functions, and looking through
        // every definition for each one takes time that grows with the square
        // of their number.
        if vars.is_empty() {
            return HashSet::new();
        }
        let names: Vec<Identifier> = group
            .iter()
            .filter(|function| function.placeholder.is_some())
            .map(|function| function.input.name)
            .collect();
        let mut fixed =
            self.with_enclosing_skolems(self.env.free_outside(vars, &names, &self.subst));
        for function in group {
            fixed.extend(self.group_tail(&function.ambient, &function.fn_ty));
            if function.input.parameters.is_empty() && function.input.type_params.is_empty() {
                fixed.extend(function.fn_ty.free_vars());
            }
        }
        fixed
    }

    /// Mark `ty` as the type of an old builtin, or of its result.
    pub(super) fn mark_untyped(&mut self, ty: &InferType) {
        self.unchecked_vars.untyped.extend(ty.free_vars());
    }

    /// The variables left in the results of old builtins.
    fn untyped_vars(&self) -> HashSet<TypeVarId> {
        self.unchecked_vars
            .untyped
            .iter()
            .flat_map(|var| InferType::Var(*var).apply_type_subst(&self.subst).free_vars())
            .collect()
    }

    /// Whether `ty` has a part that comes from an old builtin.
    pub(super) fn is_untyped(&self, ty: &InferType) -> bool {
        let untyped = self.untyped_vars();
        ty.free_vars().iter().any(|var| untyped.contains(var))
    }

    /// Remember which generic variables of a definition, `forall`, come from
    /// an old builtin, so that each use of the definition knows it too.
    pub(super) fn remember_untyped_vars(&mut self, forall: &[TypeVarId]) {
        if forall.is_empty() {
            return;
        }
        let untyped = self.untyped_vars();
        self.unchecked_vars.untyped.extend(forall.iter().filter(|var| untyped.contains(var)));
    }

    /// The variables of `constraints` that stand for the result of an old
    /// builtin.
    ///
    /// No caller can say what those are, so it can't choose a dictionary for
    /// them. An operator on one looks at the value instead. A type parameter
    /// with a written bound is the caller's to choose, whatever has its type.
    fn untyped_constraint_vars(
        &self,
        constraints: &[constraint::WantedClassConstraint],
    ) -> HashSet<TypeVarId> {
        if constraints.is_empty() {
            return HashSet::new();
        }
        let vars_of = |constraint: &constraint::WantedClassConstraint| {
            let args = constraint.type_args.iter();
            args.flat_map(|arg| arg.apply_type_subst(&self.subst).free_vars()).collect::<Vec<_>>()
        };
        let (bounds, needs): (Vec<_>, Vec<_>) = constraints
            .iter()
            .filter(|constraint| constraint.index_key().is_none())
            .partition(|constraint| {
                constraint.origin == constraint::WantedClassConstraintOrigin::ExplicitBound
            });
        let declared: HashSet<TypeVarId> = bounds.into_iter().flat_map(vars_of).collect();
        let untyped = self.untyped_vars();
        needs
            .into_iter()
            .flat_map(vars_of)
            .filter(|var| untyped.contains(var) && !declared.contains(var))
            .collect()
    }

    /// Move the predicates of each member's body out of the scope around the
    /// group.
    ///
    /// A predicate that the scheme kept stays in the member's own scope too: the
    /// solver answers it from the dictionary parameter, and lowering reads that
    /// answer. An index predicate has no evidence to find there. Its caller
    /// raises one the scheme kept; any other waits for the definition around
    /// this one, whose parameter the collection can be.
    fn close_group_scopes(
        &mut self,
        group: &[InferredFunction<'_>],
        decided: &Quantified,
    ) -> Vec<constraint::WantedConstraints> {
        let mut scopes: Vec<constraint::WantedConstraints> = group
            .iter()
            .rev()
            .map(|function| self.class_constraints.close_window(function.window))
            .collect();
        scopes.reverse();
        debug_assert_eq!(
            scopes.iter().map(|scope| scope.simple.len()).sum::<usize>(),
            decided.dispositions.len(),
            "every captured predicate must carry exactly one disposition"
        );
        for scope in &mut scopes {
            let (indexes, rest) = std::mem::take(&mut scope.simple)
                .into_iter()
                .partition(|predicate| predicate.index_key().is_some());
            scope.simple = rest;
            self.leave_to_enclosing_scope(indexes, decided);
        }
        scopes
    }

    /// The scheme of one member, generic over the variables in its own type and
    /// constraints.
    fn member_scheme(&self, function: &InferredFunction<'_>, decided: &Quantified) -> Scheme {
        let infer_type = function.fn_ty.apply_type_subst(&self.subst);
        let constraint_vars = decided
            .scheme_constraints
            .iter()
            .flat_map(|c| &c.type_args)
            .flat_map(|t| t.free_vars());
        let mut own = infer_type.free_vars();
        own.extend(constraint_vars);
        let forall: Vec<TypeVarId> =
            decided.forall.iter().copied().filter(|var| own.contains(var)).collect();
        let is_own = |c: &&constraint::SchemeConstraint| {
            c.type_args.iter().flat_map(InferType::free_vars).all(|var| forall.contains(&var))
        };
        let constraints = decided.scheme_constraints.iter().filter(is_own).cloned().collect();
        Scheme { forall, constraints, infer_type }
    }

    /// Complete the uses of the group's functions in one member's body.
    ///
    /// Such a use is at the types of the group itself, so it takes the
    /// dictionaries that this member was given.
    ///
    /// @KI-101: the use had no scheme to raise predicates from, and passed none.
    fn pass_group_dictionaries(
        &mut self,
        function: &InferredFunction<'_>,
        group: &[InferredFunction<'_>],
        schemes: &[Scheme],
        scope: &mut constraint::WantedConstraints,
    ) {
        let mut completed = HashSet::new();
        for used in &function.uses {
            let target = group.iter().position(|f| f.placeholder == Some(used.placeholder));
            let Some(scheme) = target.map(|target| &schemes[target]) else {
                continue;
            };
            // A body can be inferred twice.
            if !completed.insert(used.expr) {
                continue;
            }
            let needed = scheme.constraints.iter().filter(|constraint| constraint.index.is_none());
            scope.simple.extend(needed.map(|needed| constraint::WantedClassConstraint {
                class_name: needed.class_name,
                class_id: needed.class_id,
                type_args: needed.type_args.clone(),
                span: used.span,
                expr: Some(used.expr),
                origin: constraint::WantedClassConstraintOrigin::SchemeUse,
            }));
            if !scheme.forall.is_empty() {
                let same = scheme.forall.iter().map(|var| (*var, *var)).collect();
                self.records.uses.insert(used.expr, SchemeUse::new(scheme.clone(), &same));
            }
        }
    }
}

/// The type of a group: its member's, or a tuple of all its members'.
fn group_type(group: &[InferredFunction<'_>]) -> InferType {
    match group {
        [function] => function.fn_ty.clone(),
        _ => InferType::Tuple(group.iter().map(|function| function.fn_ty.clone()).collect()),
    }
}

/// The variables of each constraint that some member of `group` could not take
/// a dictionary for, because its type doesn't mention them.
fn unshared_constraint_vars(
    group: &[InferredFunction<'_>],
    decided: &Quantified,
) -> HashSet<TypeVarId> {
    let mut unshared = HashSet::new();
    if group.len() < 2 {
        return unshared;
    }
    for function in group {
        let mut own = function.fn_ty.apply_type_subst(&decided.default_subst).free_vars();
        // The type of an element follows from its collection's.
        for constraint in decided.scheme_constraints.iter().filter(|c| c.index.is_some()) {
            if constraint.type_args[0].free_vars().is_subset(&own) {
                own.extend(constraint.type_args.iter().flat_map(InferType::free_vars));
            }
        }
        for constraint in &decided.scheme_constraints {
            let vars: HashSet<TypeVarId> =
                constraint.type_args.iter().flat_map(InferType::free_vars).collect();
            if !vars.is_subset(&own) {
                unshared.extend(vars.into_iter().filter(|var| decided.forall.contains(var)));
            }
        }
    }
    unshared
}
