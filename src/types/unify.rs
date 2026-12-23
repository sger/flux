#![allow(clippy::result_large_err, clippy::too_many_arguments)]

use std::collections::HashSet;

use crate::{
    diagnostics::position::Span,
    syntax::Identifier,
    types::{
        TypeVarId,
        infer_effect_row::InferEffectRow,
        infer_type::InferType,
        type_subst::TypeSubst,
        unify_error::{UnifyError, UnifyErrorDetail},
    },
};

/// Unify two types, returning the minimal substitution that makes them equal.
///
/// The substitution must be applied to both types to obtain the unified form.
pub fn unify(t1: &InferType, t2: &InferType) -> Result<TypeSubst, UnifyError> {
    let mut fresh_row_var = 0;
    let empty: HashSet<TypeVarId> = HashSet::new();
    unify_core(t1, t2, &TypeSubst::empty(), Span::default(), &mut fresh_row_var, &empty)
}

/// Unify with an explicit source span for error reporting.
pub fn unify_with_span(
    t1: &InferType,
    t2: &InferType,
    span: Span,
) -> Result<TypeSubst, UnifyError> {
    let mut fresh_row_var = 0;
    let empty: HashSet<TypeVarId> = HashSet::new();
    unify_core(t1, t2, &TypeSubst::empty(), span, &mut fresh_row_var, &empty)
}

/// What variables stand for during a unification: what it has bound so far,
/// then what each unification around it has, then the caller's substitution.
///
/// @KI-333: they are looked up together. A chain of variables may leave one
/// and come back to another, and a variable that looks free in one alone was
/// bound a second time, which `compose` then dropped.
#[derive(Clone, Copy)]
struct Bindings<'a> {
    innermost: &'a TypeSubst,
    outer: Option<&'a Bindings<'a>>,
}

impl<'a> Bindings<'a> {
    fn new(subst: &'a TypeSubst) -> Self {
        Self { innermost: subst, outer: None }
    }

    /// These bindings and those of `subst`, found inside them.
    fn with(&'a self, subst: &'a TypeSubst) -> Self {
        Self { innermost: subst, outer: Some(self) }
    }

    fn substs(self) -> impl Iterator<Item = &'a TypeSubst> {
        std::iter::successors(Some(self), |bindings| bindings.outer.copied())
            .map(|bindings| bindings.innermost)
    }

    /// `ty`, or what it stands for when it is a variable.
    ///
    /// Only resolves top-level `Var` nodes — does NOT recurse into
    /// `Fun`/`App`/`Tuple` children. This is O(chain_length), typically O(1),
    /// instead of the O(type_size) full `apply_type_subst` walk.
    fn resolve_head(self, ty: &'a InferType) -> &'a InferType {
        let mut current = ty;
        for _ in 0..MAX_CHAIN {
            let InferType::Var(var) = current else { break };
            let Some(bound) = self.substs().find_map(|subst| subst.get(*var)) else { break };
            current = bound;
        }
        current
    }

    fn resolve_row(self, row: &InferEffectRow) -> InferEffectRow {
        let mut row = row.clone();
        for _ in 0..MAX_CHAIN {
            let bound = |var| self.substs().find(|subst| subst.get_row(var).is_some());
            let Some(subst) = row.tail().and_then(bound) else { break };
            row = row.apply_row_subst(subst);
        }
        row
    }

    /// `ty` with its variables replaced, for an error's text.
    fn apply(self, ty: &InferType) -> InferType {
        self.substs().fold(ty.clone(), |ty, subst| ty.apply_type_subst(subst))
    }
}

/// Where a chain of variables is taken for a cycle.
const MAX_CHAIN: usize = 128;

/// Check whether type variable `v` occurs anywhere in `ty`, resolving variables
/// lazily at each level (without building a fully-resolved tree).
fn occurs_in(v: TypeVarId, ty: &InferType, bindings: Bindings<'_>) -> bool {
    let occurs = |ty| occurs_in(v, ty, bindings);
    match bindings.resolve_head(ty) {
        InferType::Var(w) => *w == v,
        InferType::Con(_) => false,
        InferType::App(_, args) | InferType::Assoc(_, _, args) => args.iter().any(occurs),
        InferType::Fun(params, ret, _) => params.iter().any(occurs) || occurs(ret),
        InferType::Tuple(elems) => elems.iter().any(occurs),
        InferType::HktApp(head, args) => occurs(head) || args.iter().any(occurs),
    }
}

/// Unify two types with full context: substitution, span, and row-variable state.
///
/// This is the core unification entry point. It:
/// 1. Resolves variables lazily through `ctx_subst`
///    instead of requiring callers to pre-apply substitutions
/// 2. Tracks a `fresh_row_var` counter for fresh row variables during
///    effect-row unification
/// 3. Returns only NEW bindings — callers compose them into their context afterward
pub fn unify_core(
    expected: &InferType,
    actual: &InferType,
    ctx_subst: &TypeSubst,
    span: Span,
    fresh_row_var: &mut u32,
    skolems: &HashSet<TypeVarId>,
) -> Result<TypeSubst, UnifyError> {
    unify_in(expected, actual, Bindings::new(ctx_subst), span, fresh_row_var, skolems)
}

/// [`unify_core`] inside another unification, whose bindings so far are
/// `bindings`. Returns only new ones, for variables none of those bind.
fn unify_in(
    expected: &InferType,
    actual: &InferType,
    bindings: Bindings<'_>,
    span: Span,
    fresh_row_var: &mut u32,
    skolems: &HashSet<TypeVarId>,
) -> Result<TypeSubst, UnifyError> {
    let expected_head = bindings.resolve_head(expected);
    let actual_head = bindings.resolve_head(actual);

    match (expected_head, actual_head) {
        // Identical types unify trivially
        (InferType::Con(c1), InferType::Con(c2)) if c1 == c2 => Ok(TypeSubst::empty()),

        // Two variables: if the expected side is a skolem and the actual side
        // is flexible, flip so the flexible one binds to the skolem instead
        // of the (illegal) reverse. Otherwise fall through to the default
        // var-on-left rule.
        (InferType::Var(v), InferType::Var(w)) if skolems.contains(v) && !skolems.contains(w) => {
            bind_var(*w, &InferType::Var(*v), bindings, span, skolems)
        }

        // Type variable on the left
        (InferType::Var(v), t) => bind_var(*v, t, bindings, span, skolems),

        // Type variable on the right
        (t, InferType::Var(v)) => bind_var(*v, t, bindings, span, skolems),

        // Two type applications: same constructor, same arity
        (InferType::App(c1, args1), InferType::App(c2, args2))
            if c1 == c2 && args1.len() == args2.len() =>
        {
            unify_many(args1, args2, bindings, span, fresh_row_var, skolems)
        }

        // Two unreduced associated types: equal when they name the same
        // declaration and their arguments unify (Proposal 0179 Stage 6).
        //
        // Syntactic, and deliberately so. An associated type is not injective —
        // `Element<a>` equal to `Element<b>` does not make `a` equal to `b` —
        // so this rule proves equality without ever concluding anything about
        // the arguments from the results being equal. Two applications that
        // differ syntactically but would reduce to the same type are rejected;
        // that is incomplete, not unsound, and reduction runs first.
        (InferType::Assoc(class1, name1, args1), InferType::Assoc(class2, name2, args2))
            if class1 == class2 && name1 == name2 && args1.len() == args2.len() =>
        {
            unify_many(args1, args2, bindings, span, fresh_row_var, skolems)
        }

        // Function types: same arity
        (InferType::Fun(params1, ret1, effects1), InferType::Fun(params2, ret2, effects2))
            if params1.len() == params2.len() =>
        {
            unify_fun_types(
                params1,
                ret1,
                effects1,
                params2,
                ret2,
                effects2,
                bindings,
                span,
                fresh_row_var,
                skolems,
            )
        }

        // Function types with different arity.
        (InferType::Fun(params1, ..), InferType::Fun(params2, ..)) => Err(UnifyError::mismatch(
            expected_head.clone(),
            actual_head.clone(),
            span,
            UnifyErrorDetail::FunArityMismatch { expected: params1.len(), actual: params2.len() },
        )),

        // Tuple types: same length
        (InferType::Tuple(elems1), InferType::Tuple(elems2)) if elems1.len() == elems2.len() => {
            unify_many(elems1, elems2, bindings, span, fresh_row_var, skolems)
        }

        // HKT application: unify heads and args pairwise
        (InferType::HktApp(h1, args1), InferType::HktApp(h2, args2))
            if args1.len() == args2.len() =>
        {
            let head_subst = unify_in(h1, h2, bindings, span, fresh_row_var, skolems)?;
            let applied_args1: Vec<InferType> =
                args1.iter().map(|a| a.apply_type_subst(&head_subst)).collect();
            let applied_args2: Vec<InferType> =
                args2.iter().map(|a| a.apply_type_subst(&head_subst)).collect();
            let args_subst = unify_many(
                &applied_args1,
                &applied_args2,
                bindings.with(&head_subst),
                span,
                fresh_row_var,
                skolems,
            )?;
            Ok(head_subst.compose(&args_subst))
        }

        // HktApp(Var(f), args) vs App(tc, args2): bind f → Con(tc), unify args.
        // When the constructor carries more arguments than the pattern
        // applies — `f<a>` against `Either<String, Int>` — the head is the
        // partially applied `Either<String>` and the args are the trailing
        // ones, as the class-predicate matcher reads the same shape.
        (InferType::HktApp(head, args1), InferType::App(tc, args2))
        | (InferType::App(tc, args2), InferType::HktApp(head, args1))
            if args1.len() <= args2.len() =>
        {
            let leading = args2.len() - args1.len();
            let applied_head = if leading == 0 {
                InferType::Con(tc.clone())
            } else {
                InferType::HktApp(Box::new(InferType::Con(tc.clone())), args2[..leading].to_vec())
            };
            let args2 = &args2[leading..];
            let head_subst = unify_in(head, &applied_head, bindings, span, fresh_row_var, skolems)?;
            let applied_args1: Vec<InferType> =
                args1.iter().map(|a| a.apply_type_subst(&head_subst)).collect();
            let applied_args2: Vec<InferType> =
                args2.iter().map(|a| a.apply_type_subst(&head_subst)).collect();
            let args_subst = unify_many(
                &applied_args1,
                &applied_args2,
                bindings.with(&head_subst),
                span,
                fresh_row_var,
                skolems,
            )?;
            Ok(head_subst.compose(&args_subst))
        }

        // Everything else is a mismatch
        _ => Err(UnifyError::mismatch(
            expected_head.clone(),
            actual_head.clone(),
            span,
            UnifyErrorDetail::None,
        )),
    }
}

/// Unify two lists of types pairwise, composing the substitutions.
fn unify_many(
    ts1: &[InferType],
    ts2: &[InferType],
    bindings: Bindings<'_>,
    span: Span,
    fresh_row_var: &mut u32,
    skolems: &HashSet<TypeVarId>,
) -> Result<TypeSubst, UnifyError> {
    debug_assert_eq!(ts1.len(), ts2.len());
    let mut local_subst = TypeSubst::empty();

    for (t1, t2) in ts1.iter().zip(ts2.iter()) {
        // The earlier pairs' bindings are written into the types so that an
        // error shows them; `bindings` are looked up as they are met.
        let t1_sub = t1.apply_type_subst(&local_subst);
        let t2_sub = t2.apply_type_subst(&local_subst);
        let s =
            unify_in(&t1_sub, &t2_sub, bindings.with(&local_subst), span, fresh_row_var, skolems)?;
        local_subst = local_subst.compose(&s);
    }
    Ok(local_subst)
}

/// Unify two function types: effects, parameters (pairwise), and return type.
///
/// Assumes both parameter lists have the same length. Composes substitutions
/// incrementally so that later parameters see bindings from earlier ones.
fn unify_fun_types(
    params1: &[InferType],
    ret1: &InferType,
    effects1: &InferEffectRow,
    params2: &[InferType],
    ret2: &InferType,
    effects2: &InferEffectRow,
    bindings: Bindings<'_>,
    span: Span,
    fresh_row_var: &mut u32,
    skolems: &HashSet<TypeVarId>,
) -> Result<TypeSubst, UnifyError> {
    let mut subst = TypeSubst::empty();
    let row_subst = unify_effect_rows(effects1, effects2, span, fresh_row_var, bindings)?;
    subst = subst.compose(&row_subst);

    for (index, (p1, p2)) in params1.iter().zip(params2.iter()).enumerate() {
        let p1_sub = p1.apply_type_subst(&subst);
        let p2_sub = p2.apply_type_subst(&subst);
        let s = unify_in(&p1_sub, &p2_sub, bindings.with(&subst), span, fresh_row_var, skolems)
            .map_err(|e| {
                let detail = UnifyErrorDetail::FunParamMismatch { index };
                if e.effect_row {
                    // The rows alone, dressed as `() -> Unit with …`, would
                    // misstate the parameter; report the whole parameter types.
                    UnifyError {
                        effect_row: true,
                        ..UnifyError::mismatch(
                            bindings.apply(&p1_sub),
                            bindings.apply(&p2_sub),
                            e.span,
                            detail,
                        )
                    }
                } else {
                    UnifyError::mismatch(e.expected, e.actual, e.span, detail)
                }
            })?;
        subst = subst.compose(&s);
    }

    let ret1_sub = ret1.apply_type_subst(&subst);
    let ret2_sub = ret2.apply_type_subst(&subst);
    let s2 = unify_in(&ret1_sub, &ret2_sub, bindings.with(&subst), span, fresh_row_var, skolems)
        .map_err(|e| {
            UnifyError::mismatch(e.expected, e.actual, e.span, UnifyErrorDetail::FunReturnMismatch)
        })?;
    Ok(subst.compose(&s2))
}

/// Unify two effect rows by dispatching on their tail structure.
///
/// Cases handled:
/// 1. Both closed — require identical effect sets
/// 2. One open, one closed — bind the tail to the difference set
/// 3. Both open, same tail — require identical effect sets
/// 4. Both open, different tails — introduce a fresh residual row variable
fn unify_effect_rows(
    left: &InferEffectRow,
    right: &InferEffectRow,
    span: Span,
    fresh_row_var: &mut u32,
    bindings: Bindings<'_>,
) -> Result<TypeSubst, UnifyError> {
    let left_resolved = bindings.resolve_row(left);
    let right_resolved = bindings.resolve_row(right);
    let left_set: HashSet<_> = left_resolved.concrete().iter().copied().collect();
    let right_set: HashSet<_> = right_resolved.concrete().iter().copied().collect();

    match (left_resolved.tail(), right_resolved.tail()) {
        // Both closed with identical effect sets
        (None, None) if left_set == right_set => Ok(TypeSubst::empty()),

        // Both open with same tail and identical effect sets
        (Some(l), Some(r)) if l == r && left_set == right_set => Ok(TypeSubst::empty()),

        (Some(tail), None) => unify_open_with_closed(
            tail,
            &left_set,
            &right_set,
            &left_resolved,
            &right_resolved,
            span,
            bindings,
        ),

        (None, Some(tail)) => unify_open_with_closed(
            tail,
            &right_set,
            &left_set,
            &left_resolved,
            &right_resolved,
            span,
            bindings,
        ),

        (Some(left_tail), Some(right_tail)) => unify_both_open_rows(
            left_tail,
            right_tail,
            &left_set,
            &right_set,
            span,
            fresh_row_var,
            bindings,
        ),

        _ => Err(UnifyError::effect_row_mismatch(left_resolved, right_resolved, span)),
    }
}

/// Unify an open row (with `open_tail`) against a closed row.
///
/// Succeeds when the open row's concrete effects are a subset of the closed row's.
/// Binds the tail variable to the difference (effects in closed but not in open).
fn unify_open_with_closed(
    open_tail: TypeVarId,
    open_set: &HashSet<Identifier>,
    closed_set: &HashSet<Identifier>,
    left_resolved: &InferEffectRow,
    right_resolved: &InferEffectRow,
    span: Span,
    bindings: Bindings<'_>,
) -> Result<TypeSubst, UnifyError> {
    if !open_set.is_subset(closed_set) {
        return Err(UnifyError::effect_row_mismatch(
            left_resolved.clone(),
            right_resolved.clone(),
            span,
        ));
    }
    let diff = closed_set.difference(open_set).copied().collect::<HashSet<_>>();
    unify_row_var(open_tail, InferEffectRow::closed_from_symbols(diff), span, bindings)
}

/// Unify two open rows with different tail variables.
///
/// Introduces a fresh residual row variable so that each tail absorbs the
/// effects unique to the other side plus the shared residual.
fn unify_both_open_rows(
    left_tail: TypeVarId,
    right_tail: TypeVarId,
    left_set: &HashSet<Identifier>,
    right_set: &HashSet<Identifier>,
    span: Span,
    fresh_row_var: &mut u32,
    bindings: Bindings<'_>,
) -> Result<TypeSubst, UnifyError> {
    let residual = *fresh_row_var;
    *fresh_row_var += 1;

    let left_extra = left_set.difference(right_set).copied().collect::<HashSet<_>>();
    let right_extra = right_set.difference(left_set).copied().collect::<HashSet<_>>();

    let left_bind = InferEffectRow::open_from_symbols(right_extra, residual);
    let right_bind = InferEffectRow::open_from_symbols(left_extra, residual);

    let s1 = unify_row_var(left_tail, left_bind, span, bindings)?;
    let s2 = unify_row_var(right_tail, right_bind, span, bindings.with(&s1))?;
    Ok(s1.compose(&s2))
}

/// Bind a row variable to a resolved row, checking for occurs violations.
fn unify_row_var(
    row_var: TypeVarId,
    row: InferEffectRow,
    span: Span,
    bindings: Bindings<'_>,
) -> Result<TypeSubst, UnifyError> {
    let resolved = bindings.resolve_row(&row);

    if resolved.tail().is_some_and(|tail| tail == row_var) {
        return Err(UnifyError::effect_row_mismatch(
            InferEffectRow::open_from_symbols(std::iter::empty::<Identifier>(), row_var),
            resolved,
            span,
        ));
    }

    let mut subst = TypeSubst::empty();
    subst.insert_row(row_var, resolved);
    Ok(subst)
}

/// Bind a type variable to a type, checking for infinite types and rigid
/// (skolem) variables (Proposal 0159).
fn bind_var(
    v: TypeVarId,
    ty: &InferType,
    bindings: Bindings<'_>,
    span: Span,
    skolems: &HashSet<TypeVarId>,
) -> Result<TypeSubst, UnifyError> {
    // Trivial: v is already the same variable
    if let InferType::Var(w) = ty
        && *w == v
    {
        return Ok(TypeSubst::empty());
    }

    // Rigid-variable rejection: a skolem cannot be bound to anything other
    // than itself. A skolem may still resolve to itself transitively through
    // the substitution (e.g. a flexible var was previously bound to this
    // skolem) — accept that case silently before rejecting anything else.
    if skolems.contains(&v) {
        if let InferType::Var(w) = bindings.resolve_head(ty)
            && *w == v
        {
            return Ok(TypeSubst::empty());
        }
        let ty_resolved = bindings.apply(ty);
        return Err(UnifyError::rigid_bind(v, ty_resolved, span));
    }

    // Occurs check: v must not appear free in ty (resolving through `bindings`)
    if occurs_in(v, ty, bindings) {
        // Resolve for the error message so the user sees meaningful types
        let ty_resolved = bindings.apply(ty);
        return Err(UnifyError::occurs(v, ty_resolved, span));
    }

    let mut subst = TypeSubst::empty();
    subst.insert(v, ty.clone());
    Ok(subst)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use crate::{
        diagnostics::position::{Position, Span},
        types::{
            infer_effect_row::InferEffectRow,
            infer_type::InferType,
            type_constructor::TypeConstructor,
            type_subst::TypeSubst,
            unify::{unify, unify_core, unify_with_span},
            unify_error::{UnifyErrorDetail, UnifyErrorKind},
        },
    };

    fn infer_var(id: u32) -> InferType {
        InferType::Var(id)
    }

    fn int() -> InferType {
        InferType::Con(TypeConstructor::Int)
    }

    fn bool_t() -> InferType {
        InferType::Con(TypeConstructor::Bool)
    }

    #[test]
    fn unify_var_with_concrete_type_binds_variable() {
        let subst = unify(&infer_var(0), &int()).expect("should unify");
        assert_eq!(subst.get(0), Some(&int()));
    }

    #[test]
    fn unify_function_types_propagates_param_substitution_to_return() {
        let left = InferType::Fun(
            vec![infer_var(0)],
            Box::new(infer_var(0)),
            InferEffectRow::closed_empty(),
        );
        let right = InferType::Fun(vec![int()], Box::new(int()), InferEffectRow::closed_empty());

        let subst = unify(&left, &right).expect("function unification should succeed");
        assert_eq!(subst.get(0), Some(&int()));
    }

    /// `(a) -> b` with `(c) -> d`, where the caller already knows `a = Int`
    /// and `b = c`. The parameters give `c = Int`, so the results must give
    /// `d = Int`: looking `b` up in what the caller knows leads back to `c`.
    #[test]
    fn a_variable_bound_by_a_parameter_is_bound_in_the_result_ki333() {
        let (a, b, c, d) = (0, 1, 2, 3);
        let function = |param, result| {
            InferType::Fun(vec![param], Box::new(result), InferEffectRow::closed_empty())
        };
        let mut known = TypeSubst::empty();
        known.insert(a, int());
        known.insert(b, infer_var(c));

        let new = unify_core(
            &function(infer_var(a), infer_var(b)),
            &function(infer_var(c), infer_var(d)),
            &known,
            Span::default(),
            &mut 10,
            &HashSet::new(),
        )
        .expect("the functions unify");

        assert_eq!(infer_var(d).apply_type_subst(&known.compose(&new)), int());
    }

    #[test]
    fn unify_occurs_check_reports_error_kind() {
        let left = infer_var(0);
        let right = InferType::App(TypeConstructor::List, vec![infer_var(0)]);

        let err = unify(&left, &right).expect_err("occurs check should fail");
        assert_eq!(err.kind, UnifyErrorKind::OccursCheck(0));
        assert_eq!(err.detail, UnifyErrorDetail::None);
        assert_eq!(err.expected, infer_var(0));
        assert_eq!(err.actual, right);
    }

    #[test]
    fn unify_mismatch_reports_span_and_types() {
        let span = Span::new(Position::new(3, 5), Position::new(3, 12));
        let err = unify_with_span(&int(), &bool_t(), span).expect_err("should mismatch");

        assert_eq!(err.kind, UnifyErrorKind::Mismatch);
        assert_eq!(err.detail, UnifyErrorDetail::None);
        assert_eq!(err.expected, int());
        assert_eq!(err.actual, bool_t());
        assert_eq!(err.span, span);
    }

    #[test]
    fn unify_tuple_and_scalar_mismatch() {
        let tuple = InferType::Tuple(vec![int(), bool_t()]);
        let err = unify(&int(), &tuple).expect_err("mismatched concrete types should fail");
        assert_eq!(err.kind, UnifyErrorKind::Mismatch)
    }

    #[test]
    fn unify_fun_arity_mismatch_sets_detail() {
        let left = InferType::Fun(vec![int()], Box::new(int()), InferEffectRow::closed_empty());
        let right =
            InferType::Fun(vec![int(), int()], Box::new(int()), InferEffectRow::closed_empty());
        let err = unify(&left, &right).expect_err("should mismatch on arity");
        assert_eq!(err.kind, UnifyErrorKind::Mismatch);
        assert_eq!(err.detail, UnifyErrorDetail::FunArityMismatch { expected: 1, actual: 2 });
    }

    #[test]
    fn unify_fun_param_mismatch_sets_detail() {
        let left = InferType::Fun(vec![int()], Box::new(int()), InferEffectRow::closed_empty());
        let right = InferType::Fun(vec![bool_t()], Box::new(int()), InferEffectRow::closed_empty());
        let err = unify(&left, &right).expect_err("should mismatch on parameter type");
        assert_eq!(err.kind, UnifyErrorKind::Mismatch);
        assert_eq!(err.detail, UnifyErrorDetail::FunParamMismatch { index: 0 });
    }

    #[test]
    fn unify_fun_return_mismatch_sets_detail() {
        let left = InferType::Fun(vec![int()], Box::new(int()), InferEffectRow::closed_empty());
        let right = InferType::Fun(vec![int()], Box::new(bool_t()), InferEffectRow::closed_empty());
        let err = unify(&left, &right).expect_err("should mismatch on return type");
        assert_eq!(err.kind, UnifyErrorKind::Mismatch);
        assert_eq!(err.detail, UnifyErrorDetail::FunReturnMismatch);
    }

    // --- Effect row unification tests ---

    use super::{Bindings, unify_effect_rows};
    use crate::syntax::symbol::Symbol;

    fn sym(i: u32) -> Symbol {
        Symbol::new(i)
    }

    fn effectful_fun(params: Vec<InferType>, ret: InferType, effects: InferEffectRow) -> InferType {
        InferType::Fun(params, Box::new(ret), effects)
    }

    #[test]
    fn effect_rows_both_closed_identical_unify() {
        let row = InferEffectRow::closed_from_symbols([sym(1), sym(2)]);
        let mut fresh = 0;
        let result = unify_effect_rows(
            &row,
            &row,
            Span::default(),
            &mut fresh,
            Bindings::new(&TypeSubst::empty()),
        );
        assert!(result.is_ok());
        assert!(result.unwrap().is_empty());
    }

    #[test]
    fn effect_rows_both_closed_different_fail() {
        let left = InferEffectRow::closed_from_symbols([sym(1)]);
        let right = InferEffectRow::closed_from_symbols([sym(2)]);
        let mut fresh = 0;
        let result = unify_effect_rows(
            &left,
            &right,
            Span::default(),
            &mut fresh,
            Bindings::new(&TypeSubst::empty()),
        );
        assert!(result.is_err());
    }

    #[test]
    fn effect_rows_open_with_closed_binds_tail_to_diff() {
        let open = InferEffectRow::open_from_symbols([sym(1)], 10);
        let closed = InferEffectRow::closed_from_symbols([sym(1), sym(2)]);
        let mut fresh = 0;
        let subst = unify_effect_rows(
            &open,
            &closed,
            Span::default(),
            &mut fresh,
            Bindings::new(&TypeSubst::empty()),
        )
        .expect("open subset of closed should unify");
        let bound = subst.get_row(10).expect("tail 10 should be bound");
        assert!(bound.concrete().contains(&sym(2)));
        assert!(!bound.concrete().contains(&sym(1)));
        assert_eq!(bound.tail(), None);
    }

    #[test]
    fn effect_rows_open_not_subset_of_closed_fails() {
        let open = InferEffectRow::open_from_symbols([sym(3)], 10);
        let closed = InferEffectRow::closed_from_symbols([sym(1)]);
        let mut fresh = 0;
        let result = unify_effect_rows(
            &open,
            &closed,
            Span::default(),
            &mut fresh,
            Bindings::new(&TypeSubst::empty()),
        );
        assert!(result.is_err());
    }

    #[test]
    fn effect_rows_both_open_same_tail_identical_unify() {
        let row = InferEffectRow::open_from_symbols([sym(1)], 10);
        let mut fresh = 0;
        let result = unify_effect_rows(
            &row,
            &row,
            Span::default(),
            &mut fresh,
            Bindings::new(&TypeSubst::empty()),
        );
        assert!(result.is_ok());
        assert!(result.unwrap().is_empty());
    }

    #[test]
    fn effect_rows_both_open_different_tails_introduces_residual() {
        let left = InferEffectRow::open_from_symbols([sym(1)], 10);
        let right = InferEffectRow::open_from_symbols([sym(2)], 11);
        let mut fresh = 100;
        let subst = unify_effect_rows(
            &left,
            &right,
            Span::default(),
            &mut fresh,
            Bindings::new(&TypeSubst::empty()),
        )
        .expect("both open with different tails should unify");

        // fresh should have been incremented for the residual variable
        assert_eq!(fresh, 101);

        // tail 10 should be bound to {sym(2)} | residual(100)
        let bound_left = subst.get_row(10).expect("tail 10 should be bound");
        assert!(bound_left.concrete().contains(&sym(2)));
        assert_eq!(bound_left.tail(), Some(100));

        // tail 11 should be bound to {sym(1)} | residual(100)
        let bound_right = subst.get_row(11).expect("tail 11 should be bound");
        assert!(bound_right.concrete().contains(&sym(1)));
        assert_eq!(bound_right.tail(), Some(100));
    }

    #[test]
    fn unify_fun_types_with_different_closed_effects_fails() {
        let left = effectful_fun(vec![int()], int(), InferEffectRow::closed_from_symbols([sym(1)]));
        let right =
            effectful_fun(vec![int()], int(), InferEffectRow::closed_from_symbols([sym(2)]));
        let err = unify(&left, &right).expect_err("different effects should mismatch");
        assert_eq!(err.kind, UnifyErrorKind::Mismatch);
    }

    #[test]
    fn unify_fun_types_with_open_effect_row_binds_tail() {
        let left =
            effectful_fun(vec![int()], int(), InferEffectRow::open_from_symbols([sym(1)], 10));
        let right = effectful_fun(
            vec![int()],
            int(),
            InferEffectRow::closed_from_symbols([sym(1), sym(2)]),
        );
        let subst = unify(&left, &right).expect("open effect row should unify with superset");
        let bound = subst.get_row(10).expect("row var 10 should be bound");
        assert!(bound.concrete().contains(&sym(2)));
        assert_eq!(bound.tail(), None);
    }

    /// `f<a>` against `Either<String, Int>`: the constructor carries one
    /// argument more than the pattern applies, so `f` is the partially applied
    /// `Either<String>` and `a` is the trailing `Int`. Once `f` is bound, a
    /// second `f<b>` against `Either<String, Bool>` must agree with it.
    #[test]
    fn unify_hkt_app_with_a_constructor_of_more_arguments() {
        let string = InferType::Con(TypeConstructor::String);
        let either = |args: Vec<InferType>| InferType::App(TypeConstructor::Either, args);
        let partial = InferType::HktApp(
            Box::new(InferType::Con(TypeConstructor::Either)),
            vec![string.clone()],
        );

        let pattern = InferType::HktApp(Box::new(infer_var(0)), vec![infer_var(1)]);
        let subst = unify(&pattern, &either(vec![string.clone(), int()]))
            .expect("f<a> unifies with Either<String, Int>");
        assert_eq!(subst.get(0), Some(&partial));
        assert_eq!(subst.get(1), Some(&int()));

        let second = InferType::HktApp(Box::new(partial), vec![infer_var(2)]);
        let subst = unify(&second, &either(vec![string, bool_t()]))
            .expect("Either<String><b> unifies with Either<String, Bool>");
        assert_eq!(subst.get(2), Some(&bool_t()));
    }
}
