//! The most general type two types share.
//!
//! A copy made for a known argument is shared by every call with that
//! argument. Its types can say what the argument fixes and nothing about one
//! call: a `map` copied for `same: ∀c. (c) -> c` maps a list of any one type
//! to itself.

use std::collections::{BTreeSet, HashMap};

use crate::{
    core::{CoreEffectRow, CoreType},
    types::TypeVarId,
};

/// Finds what each of some type variables stands for.
#[derive(Default)]
pub(super) struct Unifier {
    /// The variables that can be given a type, unless `solved` has one.
    open: BTreeSet<TypeVarId>,
    solved: HashMap<TypeVarId, CoreType>,
}

impl Unifier {
    pub(super) fn open(&mut self, vars: impl IntoIterator<Item = TypeVarId>) {
        self.open.extend(vars);
    }

    /// What each variable that got a type stands for. No image names one of
    /// them.
    pub(super) fn solution(&self) -> HashMap<TypeVarId, CoreType> {
        self.solved.keys().map(|var| (*var, self.resolved(&CoreType::Var(*var)))).collect()
    }

    /// `ty` with the solved variables replaced.
    pub(super) fn resolved(&self, ty: &CoreType) -> CoreType {
        let mut ty = ty.clone();
        // An image can name a variable solved after it. None names itself,
        // even through others, so this ends.
        while ty.free_type_vars().iter().any(|var| self.solved.contains_key(var)) {
            ty = ty.substitute(&self.solved);
        }
        ty
    }

    /// Makes `a` and `b` the same type where solving a variable can. Parts
    /// that disagree are left to the lint, which reports them where the copy
    /// uses them.
    pub(super) fn unify(&mut self, a: &CoreType, b: &CoreType) {
        let (a, b) = (self.resolved(a), self.resolved(b));
        match (&a, &b) {
            (CoreType::Var(var), other) | (other, CoreType::Var(var)) if self.is_open(*var) => {
                self.solve(*var, other.clone());
            }
            (CoreType::Function(params, row, result), CoreType::Function(others, other, ret)) => {
                // First, while both rows are still resolved.
                self.rows(row, other);
                self.all(params, others);
                self.unify(result, ret);
            }
            (CoreType::Tuple(a), CoreType::Tuple(b)) => self.all(a, b),
            (CoreType::Dict(a, args), CoreType::Dict(b, others)) if a == b => {
                self.all(args, others);
            }
            _ => {
                let (Some((head, args)), Some((other, others))) =
                    (a.as_application(), b.as_application())
                else {
                    return;
                };
                // `f<a>` and `Either<String, Int>` agree at the last argument.
                let shared = args.len().min(others.len());
                let (own, args) = args.split_at(args.len() - shared);
                let (other_own, others) = others.split_at(others.len() - shared);
                let head = CoreType::apply(head, own.iter().map(|&ty| ty.clone()).collect());
                let other =
                    CoreType::apply(other, other_own.iter().map(|&ty| ty.clone()).collect());
                if head != other && [&head, &other].iter().all(|head| !self.is_open_head(head)) {
                    return;
                }
                self.solve_head(&head, &other);
                args.iter().zip(others).for_each(|(a, b)| self.unify(a, b));
            }
        }
    }

    fn all(&mut self, a: &[CoreType], b: &[CoreType]) {
        a.iter().zip(b).for_each(|(a, b)| self.unify(a, b));
    }

    fn rows(&mut self, a: &CoreEffectRow, b: &CoreEffectRow) {
        let (a, b) = match a.tail() {
            Some(tail) if self.is_open(tail) => (a, b),
            _ => (b, a),
        };
        let Some(tail) = a.tail().filter(|tail| self.is_open(*tail)) else {
            return;
        };
        let rest = b.labels().iter().filter(|label| !a.labels().contains(label));
        self.solve(tail, CoreType::Row(CoreEffectRow::new(rest.copied(), b.tail())));
    }

    fn is_open(&self, var: TypeVarId) -> bool {
        self.open.contains(&var) && !self.solved.contains_key(&var)
    }

    fn is_open_head(&self, head: &CoreType) -> bool {
        matches!(head, CoreType::Var(var) if self.is_open(*var))
    }

    fn solve_head(&mut self, a: &CoreType, b: &CoreType) {
        match (a, b) {
            (CoreType::Var(var), head) | (head, CoreType::Var(var)) if self.is_open(*var) => {
                self.solve(*var, head.clone());
            }
            _ => {}
        }
    }

    fn solve(&mut self, var: TypeVarId, ty: CoreType) {
        if !ty.free_type_vars().contains(&var) {
            self.solved.insert(var, ty);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: TypeVarId = 1;
    const B: TypeVarId = 2;
    const W: TypeVarId = 3;

    fn function(param: CoreType, result: CoreType) -> CoreType {
        CoreType::Function(vec![param], CoreEffectRow::pure(), Box::new(result))
    }

    fn list(elem: CoreType) -> CoreType {
        CoreType::List(Box::new(elem))
    }

    /// What `a` and `b` are when `param` is the type of `arg`.
    fn solved(param: CoreType, arg: CoreType) -> [CoreType; 2] {
        let mut unifier = Unifier::default();
        unifier.open([A, B, W]);
        unifier.unify(&param, &arg);
        [A, B].map(|var| unifier.resolved(&CoreType::Var(var)))
    }

    #[test]
    fn a_polymorphic_argument_relates_the_parameters() {
        let (a, b, w) = (CoreType::Var(A), CoreType::Var(B), CoreType::Var(W));
        let param = || function(a.clone(), b.clone());
        // `same: ∀w. (w) -> w`
        let [a_is, b_is] = solved(param(), function(w.clone(), w.clone()));
        assert_eq!(a_is, b_is);
        assert!(matches!(a_is, CoreType::Var(_)));
        // `wrap: ∀w. (w) -> List<w>`
        let [a_is, b_is] = solved(param(), function(w.clone(), list(w.clone())));
        assert_eq!(b_is, list(a_is));
        // A parameter that says more than the argument.
        let [_, b_is] = solved(function(CoreType::Int, b.clone()), function(w.clone(), w));
        assert_eq!(b_is, CoreType::Int);
    }

    #[test]
    fn a_type_constructor_variable_gets_the_constructor() {
        let applied = |ty| CoreType::App(Box::new(CoreType::Var(A)), vec![ty]);
        let [a_is, b_is] = solved(applied(CoreType::Var(B)), list(CoreType::Int));
        assert_eq!(CoreType::apply(a_is, vec![CoreType::Int]), list(CoreType::Int));
        assert_eq!(b_is, CoreType::Int);
    }

    #[test]
    fn a_variable_is_not_solved_with_itself() {
        let [a_is, _] = solved(CoreType::Var(A), list(CoreType::Var(A)));
        assert_eq!(a_is, CoreType::Var(A));
    }
}
