//! The types lowering writes beside expressions (proposal 0213, Phase 2).
//!
//! A `Typed` node says what inference recorded for an expression whose parts
//! don't determine its type: the use of a name, a constructor, an operation.
//! A polymorphic definition gets its `TyLam` here. Its uses get their type
//! arguments in [`super::instantiate`], once each name is bound.
//!
//! None of it is written when the caller has no records or no evidence, as
//! for a test's program. The Core passes keep it up to date, and
//! [`erase_types`](crate::core::erase_types) removes it after them.

use std::collections::BTreeSet;

use super::AstLowerer;
use crate::{
    ast::type_infer::{SchemeUse, TypeArg, constraint::SchemeConstraint},
    core::{CoreBinder, CoreEffectRow, CoreExpr, CoreType},
    syntax::{Identifier, expression::ExprId},
    types::{
        TypeVarId, class_id::ClassId, evidence::EvidenceSite, infer_type::InferType,
        translate::DictArg,
    },
};

impl AstLowerer<'_> {
    /// `expr`, recorded as having the type `ty`.
    pub(super) fn typed(&mut self, expr: CoreExpr, ty: Option<CoreType>) -> CoreExpr {
        match ty {
            Some(ty) if self.writes_types => {
                let span = expr.span();
                CoreExpr::Typed { expr: Box::new(expr), ty: self.types.intern(ty), span }
            }
            _ => expr,
        }
    }

    /// `expr`, recorded as having the type inference gave the expression `id`.
    pub(super) fn typed_as(&mut self, expr: CoreExpr, id: ExprId) -> CoreExpr {
        if !self.writes_types {
            return expr;
        }
        let ty = self.expr_core_type(id);
        self.typed(expr, ty)
    }

    /// `expr`, the name the expression `id` uses, with the type it is used
    /// at. A use of a polymorphic name has its scheme's type and arguments
    /// inside.
    ///
    /// The type is the callee's whole type, the dictionaries its predicates
    /// ask for included. `explicit` of those are already parameters of the
    /// type inference recorded, as in a generated forwarder.
    pub(super) fn typed_name(&mut self, expr: CoreExpr, id: ExprId, explicit: usize) -> CoreExpr {
        if !self.writes_types {
            return expr;
        }
        let Some(ty) = self.expr_core_type(id) else {
            return expr;
        };
        let ty = with_dictionaries(self.raised_dictionaries(id), explicit, ty);
        let expr = match self.records.and_then(|records| records.uses.get(&id)) {
            Some(used) => self.instantiated(expr, used, explicit),
            None => expr,
        };
        self.typed(expr, Some(ty))
    }

    /// `expr`, of the scheme `used` instantiates, at its type arguments.
    fn instantiated(&mut self, expr: CoreExpr, used: &SchemeUse, explicit: usize) -> CoreExpr {
        let dictionaries = used
            .scheme
            .constraints
            .iter()
            .filter(|constraint| self.needs_dictionary(constraint))
            .map(|constraint| self.dictionary_type(constraint.class_id, &constraint.type_args))
            .collect();
        let body = CoreType::from_infer(&self.under_active_subst(&used.scheme.infer_type));
        let body = with_dictionaries(dictionaries, explicit, body);
        let scheme = CoreType::quantified(&used.scheme.forall, body);
        let tys = self.args_for(&scheme, used);
        let span = expr.span();
        let expr = Box::new(self.typed(expr, Some(scheme)));
        CoreExpr::TyApp { expr, tys, span }
    }

    /// The arguments `used` gives the variables `scheme` quantifies, which are
    /// those of its own that the type mentions.
    fn args_for(&self, scheme: &CoreType, used: &SchemeUse) -> Vec<CoreType> {
        let CoreType::Forall(bound, _) = scheme else {
            return Vec::new();
        };
        let args = used.scheme.forall.iter().zip(&used.args);
        args.filter(|(var, _)| bound.iter().any(|(bound, _)| bound == *var))
            .map(|(_, arg)| self.type_arg(arg))
            .collect()
    }

    fn type_arg(&self, arg: &TypeArg) -> CoreType {
        match arg {
            TypeArg::Type(ty) => CoreType::from_infer(&self.under_active_subst(ty)),
            TypeArg::Row(row) => match &self.active_subst {
                Some(subst) => {
                    CoreType::Row(CoreEffectRow::from_infer(&row.apply_row_subst(subst)))
                }
                None => CoreType::Row(CoreEffectRow::from_infer(row)),
            },
        }
    }

    /// The type of the dictionary for `class` at `args`.
    pub(super) fn dictionary_type(&self, class: ClassId, args: &[InferType]) -> CoreType {
        let args =
            args.iter().map(|arg| CoreType::from_infer(&self.under_active_subst(arg))).collect();
        CoreType::Dict(class, args)
    }

    fn needs_dictionary(&self, constraint: &SchemeConstraint) -> bool {
        self.class_env.is_none_or(|env| env.constraint_needs_dictionary(constraint))
    }

    /// The types of the dictionaries the expression `id` owes, one for each
    /// predicate it raised, but none for a marker class's.
    pub(super) fn raised_dictionaries(&self, id: ExprId) -> Vec<CoreType> {
        let Some(evidence) = self.evidence else {
            return Vec::new();
        };
        (0..evidence.raised(id))
            .filter_map(|index| evidence.predicate(&EvidenceSite::new(id, index)))
            .filter(|predicate| {
                let class =
                    self.class_env.and_then(|env| env.lookup_class_by_id(predicate.class_id));
                class.is_none_or(|class| !class.methods.is_empty())
            })
            .map(|predicate| self.dictionary_type(predicate.class_id, &predicate.type_args))
            .collect()
    }

    /// The type of the dictionary `arg` names, when the instance says it. A
    /// parameter's is its binder's.
    pub(super) fn dict_arg_type(&self, arg: &DictArg) -> Option<CoreType> {
        match arg {
            DictArg::Global { instance } | DictArg::Applied { instance, .. } => {
                Some(self.dictionary_type(instance.class_id, &instance.head_type_args))
            }
            DictArg::Param { owner, index, path } => {
                let key = (*owner, u16::try_from(*index).ok()?);
                let ty = self.types.get(self.dict_param_binders.get(&key)?.ty?).clone();
                path.iter()
                    .try_fold(ty, |ty, &slot| self.dicts.fields_at(&ty)?.into_iter().nth(slot))
            }
            DictArg::None => None,
        }
    }

    /// Gives `binder`, a function's name, the type its `params` say, its
    /// dictionaries' included. Its scheme's has none, or a type variable for
    /// one generated code names.
    pub(super) fn retype_function(&mut self, binder: &mut CoreBinder, params: &[CoreBinder]) {
        if !self.writes_types {
            return;
        }
        let Some(ty) = binder.ty.map(|id| self.types.get(id).clone()) else {
            return;
        };
        let (vars, body) = match ty {
            CoreType::Forall(vars, body) => (vars, *body),
            body => (Vec::new(), body),
        };
        let CoreType::Function(old, row, ret) = body else {
            return;
        };
        let types: Option<Vec<_>> =
            params.iter().map(|param| Some(self.types.get(param.ty?).clone())).collect();
        let Some(types) = types.filter(|types| *types != old) else {
            return;
        };
        let dictionaries = types.iter().filter(|ty| matches!(ty, CoreType::Dict(..)));
        let named: BTreeSet<TypeVarId> = dictionaries.flat_map(CoreType::free_type_vars).collect();
        let mut vars: Vec<_> = vars.into_iter().map(|(var, _)| var).collect();
        vars.extend(named.into_iter().filter(|var| !vars.contains(var)).collect::<Vec<_>>());
        let ty = CoreType::quantified(&vars, CoreType::Function(types, row, ret));
        binder.ty = Some(self.types.intern(ty));
        self.record_binder_type(binder);
    }

    /// Remembers the type of `binder` for [`Self::instantiate_uses`], which
    /// meets its uses by id.
    pub(super) fn record_binder_type(&mut self, binder: &CoreBinder) {
        let index = binder.id.0 as usize;
        if self.binder_types.len() <= index {
            self.binder_types.resize(index + 1, None);
        }
        self.binder_types[index] = binder.ty;
    }

    /// `value`, polymorphic in the variables the type of `binder`, which it
    /// is bound to, quantifies.
    pub(super) fn generalised(&self, binder: &CoreBinder, value: CoreExpr) -> CoreExpr {
        match binder.ty.map(|id| self.types.get(id)) {
            Some(CoreType::Forall(vars, _)) if self.writes_types => {
                let span = value.span();
                CoreExpr::TyLam { vars: vars.clone(), expr: Box::new(value), span }
            }
            _ => value,
        }
    }

    /// Records the type of the operation the `perform` with id `id` calls.
    pub(super) fn record_operation(
        &mut self,
        effect: Identifier,
        operation: Identifier,
        id: ExprId,
    ) -> Vec<CoreType> {
        let used = self.records.and_then(|records| records.uses.get(&id));
        let Some(used) = used.filter(|_| self.writes_types) else {
            return Vec::new();
        };
        let ty = CoreType::from_infer(&used.scheme.infer_type);
        let ty = CoreType::quantified(&used.scheme.forall, ty);
        let tys = self.args_for(&ty, used);
        self.operations.entry((effect, operation)).or_insert(ty);
        tys
    }
}

/// The function type `ty` taking `dictionaries` first, the first `explicit`
/// parameters it has being their places already.
pub(super) fn with_dictionaries(
    dictionaries: Vec<CoreType>,
    explicit: usize,
    ty: CoreType,
) -> CoreType {
    if dictionaries.is_empty() {
        return ty;
    }
    match ty {
        CoreType::Function(params, row, ret) => {
            let own = params.into_iter().skip(explicit);
            CoreType::Function(dictionaries.into_iter().chain(own).collect(), row, ret)
        }
        ty => CoreType::Function(dictionaries, CoreEffectRow::pure(), Box::new(ty)),
    }
}
