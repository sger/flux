//! Two types that must be equal and aren't.
//!
//! Such a pair is an error at once, even if a part of one isn't known yet:
//! whatever `_` turns out to be, `List<_>` is never an `Int`. The exception is an
//! associated type over a type that isn't known. `Element<_>` can turn out to be
//! an `Int`, so that pair waits, and is compared again at the end.

use super::*;

/// Two types that have to be equal, and how to say that they aren't.
pub(super) struct TypePair {
    pub(super) expected: InferType,
    pub(super) actual: InferType,
    pub(super) span: Span,
    pub(super) role: PairRole,
}

/// What the two types of a [`TypePair`] belong to.
pub(super) enum PairRole {
    Expressions(ReportContext),
    Argument { fn_name: Option<String>, index: usize, fn_def_span: Option<Span> },
    Return { fn_name: Option<Identifier>, annotation: Span },
}

/// A pair that can't be decided yet.
pub(super) struct WaitingPair {
    pair: TypePair,
    /// The type parameters that were rigid where the pair was met, and their
    /// names.
    rigid: HashMap<TypeVarId, Identifier>,
}

impl InferCtx<'_> {
    /// Unify the types of `pair`, and report it if they can never be equal.
    ///
    /// Returns whether they can be: they are, or what decides it isn't known.
    ///
    /// @KI-179: a pair with a part that wasn't known was accepted, so
    /// `print(k(1, []))` ran where `k` takes an `Int` and a `Shape`.
    pub(super) fn unify_pair(&mut self, pair: TypePair) -> bool {
        let Err(error) = self.try_unify_and_compose_subst(&pair.expected, &pair.actual, pair.span)
        else {
            return true;
        };
        if self.is_harmless_effect_difference(&error, &pair.role) {
            return self.unify_apart_from_effects(pair);
        }
        let is_unreduced =
            |ty: &InferType| crate::types::assoc_type::contains_unreduced(&self.applied(ty));
        if !is_unreduced(&pair.expected) && !is_unreduced(&pair.actual) {
            self.report_pair(&pair, &error);
            return false;
        }
        let expected = self.settled_type(&pair.expected);
        let actual = self.settled_type(&pair.actual);
        let pair = TypePair { expected, actual, ..pair };
        match self.try_unify_and_compose_subst(&pair.expected, &pair.actual, pair.span) {
            Ok(_) => true,
            Err(error) if self.can_still_be_equal(&error) => {
                let rigid = self.skolem_names.clone();
                self.body_facts.waiting_pairs.push(WaitingPair { pair, rigid });
                true
            }
            Err(error) => {
                self.report_pair(&pair, &error);
                false
            }
        }
    }

    /// Whether `error` is only about effects, and none that is surely wrong.
    ///
    /// Unification wants the same effects on both sides. A function may perform
    /// fewer than it is allowed to, so that `both(left, right)` takes a `left`
    /// that performs none.
    ///
    /// Two types without variables have to have the same effects. For a body and
    /// its return type, type parameters don't count as variables.
    fn is_harmless_effect_difference(&self, error: &UnifyError, role: &PairRole) -> bool {
        let is_return = matches!(role, PairRole::Return { .. });
        let is_known =
            |ty: &InferType| ty.free_vars().iter().all(|var| is_return && self.is_rigid(*var));
        error.effect_row
            && !self.argument_performs_more(error)
            && !(is_known(&error.expected) && is_known(&error.actual))
    }

    /// Unify the types of `pair`, whose effects differ, as if they didn't.
    fn unify_apart_from_effects(&mut self, pair: TypePair) -> bool {
        let expected = self.applied(&pair.expected);
        let actual = with_effects_of(&self.applied(&pair.actual), &expected);
        match self.try_unify_and_compose_subst(&expected, &actual, pair.span) {
            Err(error) if !error.effect_row => {
                self.report_pair(&pair, &error);
                false
            }
            _ => true,
        }
    }

    /// `ty` as far as it is known.
    fn applied(&self, ty: &InferType) -> InferType {
        ty.apply_type_subst(&self.subst)
    }

    /// Whether what `error` failed on is an associated type that may still turn
    /// out to be another type.
    fn can_still_be_equal(&self, error: &UnifyError) -> bool {
        let is_open = |ty: &InferType| ty.free_type_vars().iter().any(|v| !self.is_rigid(*v));
        let can_reduce = |ty: &InferType| match self.applied(ty) {
            ty @ InferType::Assoc(..) => is_open(&ty),
            // A type that holds itself doesn't, once the part that does is gone.
            ty if matches!(error.kind, UnifyErrorKind::OccursCheck(_)) => {
                crate::types::assoc_type::contains_unreduced(&ty)
            }
            _ => false,
        };
        can_reduce(&error.expected) || can_reduce(&error.actual)
    }

    /// Whether `var` is a type parameter of a definition around this place.
    fn is_rigid(&self, var: TypeVarId) -> bool {
        self.skolem_vars.contains(&var)
    }

    /// Compare the waiting pairs again. Returns whether one was decided.
    pub(super) fn retry_waiting_pairs(&mut self) -> bool {
        let waiting = std::mem::take(&mut self.body_facts.waiting_pairs);
        let before = waiting.len();
        for WaitingPair { pair, rigid } in waiting {
            self.among_rigid(rigid, |ctx| ctx.unify_pair(pair));
        }
        self.body_facts.waiting_pairs.len() < before
    }

    /// Run `check` where the type parameters `rigid` are in scope.
    fn among_rigid<R>(
        &mut self,
        rigid: HashMap<TypeVarId, Identifier>,
        check: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let vars = std::mem::replace(&mut self.skolem_vars, rigid.keys().copied().collect());
        let names = std::mem::replace(&mut self.skolem_names, rigid);
        let result = check(self);
        self.skolem_vars = vars;
        self.skolem_names = names;
        result
    }

    /// Report the pairs that nothing decided.
    ///
    /// Only if the program has no other error, since that may be why, and if no
    /// class predicate waits for the same type. Such a one is reported (E459)
    /// where the type should have been chosen, which says more.
    pub(super) fn report_waiting_pairs(&mut self) {
        let waiting = std::mem::take(&mut self.body_facts.waiting_pairs);
        if waiting.is_empty() || !self.errors.is_empty() {
            return;
        }
        let undetermined = self.predicate_vars(&self.class_constraints);
        for WaitingPair { pair, rigid } in waiting {
            if !self.open_vars(&pair, &rigid).is_disjoint(&undetermined) {
                continue;
            }
            self.among_rigid(rigid, |ctx| {
                let TypePair { expected, actual, span, .. } = &pair;
                if let Err(error) = ctx.try_unify_and_compose_subst(expected, actual, *span) {
                    ctx.report_pair(&pair, &error);
                }
            });
        }
    }

    /// The type variables in the predicates of `wanted`.
    fn predicate_vars(&self, wanted: &constraint::WantedConstraints) -> HashSet<TypeVarId> {
        let args = wanted.simple.iter().flat_map(|predicate| &predicate.type_args);
        let mut vars: HashSet<TypeVarId> =
            args.flat_map(|arg| self.applied(arg).free_type_vars()).collect();
        for implication in &wanted.implications {
            vars.extend(self.predicate_vars(&implication.wanted));
        }
        vars
    }

    /// The type variables of `pair` that aren't type parameters.
    fn open_vars(
        &self,
        pair: &TypePair,
        rigid: &HashMap<TypeVarId, Identifier>,
    ) -> HashSet<TypeVarId> {
        let types = [&pair.expected, &pair.actual].into_iter();
        let vars = types.flat_map(|ty| self.applied(ty).free_type_vars());
        vars.filter(|var| !rigid.contains_key(var)).collect()
    }

    /// The type variables that a waiting pair needs to know. A definition
    /// can't be generic over them: each use would have its own, and the pair
    /// would never be decided.
    pub(super) fn waiting_vars(&self) -> HashSet<TypeVarId> {
        let waiting = self.body_facts.waiting_pairs.iter();
        waiting.flat_map(|waiting| self.open_vars(&waiting.pair, &waiting.rigid)).collect()
    }

    /// Say that the types of `pair` can't be equal, in the words of its role.
    fn report_pair(&mut self, pair: &TypePair, error: &UnifyError) {
        let expected = self.applied(&pair.expected);
        let actual = self.applied(&pair.actual);
        match &pair.role {
            PairRole::Expressions(context) => {
                self.report_unification_error(error, pair.span, context);
            }
            // The two types say little of one that holds itself.
            PairRole::Argument { fn_name, fn_def_span, .. }
                if matches!(error.kind, UnifyErrorKind::OccursCheck(_)) =>
            {
                let (fn_name, fn_def_span) = (fn_name.clone(), *fn_def_span);
                let context = ReportContext::CallArg { fn_name, fn_def_span };
                self.report_unification_error(error, pair.span, &context);
            }
            PairRole::Argument { fn_name, index, fn_def_span } => {
                self.errors.push(call_arg_type_mismatch(
                    self.file_path.clone(),
                    pair.span,
                    fn_name.as_deref(),
                    *index,
                    *fn_def_span,
                    &self.display_type(&expected),
                    &self.display_type(&actual),
                ));
            }
            PairRole::Return { fn_name, annotation } => {
                let fn_name = fn_name.map_or("lambda", |name| self.interner.resolve(name));
                self.errors.push(
                    crate::diagnostics::compiler_errors::fun_return_annotation_mismatch(
                        self.file_path.clone(),
                        *annotation,
                        pair.span,
                        fn_name,
                        &self.display_type(&actual),
                        &self.display_type(&expected),
                    ),
                );
            }
        }
    }
}

/// `ty` with the effects of `other` on each function they both have.
fn with_effects_of(ty: &InferType, other: &InferType) -> InferType {
    let all = |types: &[InferType], others: &[InferType]| {
        types.iter().zip(others).map(|(ty, other)| with_effects_of(ty, other)).collect()
    };
    match (ty, other) {
        (InferType::Fun(params, result, _), InferType::Fun(others, other_result, effects))
            if params.len() == others.len() =>
        {
            let result = with_effects_of(result, other_result);
            InferType::Fun(all(params, others), Box::new(result), effects.clone())
        }
        (InferType::App(head, args), InferType::App(_, others)) if args.len() == others.len() => {
            InferType::App(head.clone(), all(args, others))
        }
        (InferType::Tuple(parts), InferType::Tuple(others)) if parts.len() == others.len() => {
            InferType::Tuple(all(parts, others))
        }
        _ => ty.clone(),
    }
}
