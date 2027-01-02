//! The dictionaries a program defines, for a pass that knows which one a
//! function is given.
//!
//! A known dictionary is a definition, `__dict_Eq_Int`, or one applied to known
//! dictionaries, `__dict_Eq_List(__dict_Eq_Int)`. What a function selects from
//! it is a field of the tuple the definition builds.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::core::{
    CoreBinder, CoreBinderId, CoreDef, CoreExpr, CorePrimOp, CoreProgram, CoreType, CoreVarRef,
    TypeId, TypeTable, operators::dictionary_key,
};
use crate::syntax::Identifier;
use crate::types::TypeVarId;

use super::helpers::subst;
use super::spec_args::{free_locals, fresh_names_for, recorded_type, rename, split_forall};
use super::type_beta;

/// The dictionary definitions, by name: a call names its dictionary argument,
/// which is defined after lowering.
pub(super) struct Dictionaries(HashMap<Identifier, CoreDef>);

impl Dictionaries {
    pub(super) fn of(program: &CoreProgram) -> Self {
        let definitions = program.defs.iter().filter(|def| def.is_dict_def);
        Self(definitions.map(|def| (def.name, def.clone())).collect())
    }

    /// The definition `expr` names as a dictionary, with the dictionaries it
    /// is applied to: `__dict_Eq_Int`, or `__dict_Ord_Int(__dict_Eq_Int)`.
    pub(super) fn find<'e>(&self, expr: &'e CoreExpr) -> Option<(&CoreDef, &'e [CoreExpr])> {
        let (var, args): (&CoreVarRef, &[CoreExpr]) = match expr.untyped() {
            CoreExpr::Var { var, .. } => (var, &[]),
            CoreExpr::App { func, args, .. } => match func.untyped() {
                CoreExpr::Var { var, .. } => (var, args.as_slice()),
                _ => return None,
            },
            _ => return None,
        };
        let def = self.0.get(&var.name)?;
        if var.binder.is_some_and(|id| id != def.binder.id) {
            return None;
        }
        let context = match def.expr.untyped() {
            CoreExpr::Lam { params, .. } => params.len(),
            _ => 0,
        };
        (context == args.len()).then_some((def, args))
    }

    /// `expr` written out, when it is a dictionary built only from
    /// dictionary definitions.
    pub(super) fn key(&self, expr: &CoreExpr) -> Option<String> {
        let (def, args) = self.find(expr)?;
        let args = args.iter().map(|arg| self.key(arg)).collect::<Option<Vec<_>>>()?;
        Some(dictionary_key(def.name, &args))
    }

    /// Field `index` of the dictionary `dict`, with the dictionaries the
    /// definition is applied to in place of its parameters, at the types
    /// `dict` has.
    fn field(&self, dict: &CoreExpr, index: usize, types: &mut TypeTable) -> Option<CoreExpr> {
        let (def, args) = self.find(dict)?;
        let ty = def.binder.ty;
        let (params, mut body): (&[CoreBinder], &CoreExpr) = match def.expr.untyped() {
            CoreExpr::Lam { params, body, .. } => (params, body.untyped()),
            other => (&[], other),
        };
        let mut lets: HashMap<CoreBinderId, &CoreExpr> = HashMap::new();
        while let CoreExpr::Let { var, rhs, body: rest, .. } = body {
            lets.insert(var.id, rhs);
            body = rest.untyped();
        }
        let CoreExpr::PrimOp { op: CorePrimOp::MakeTuple, args: fields, .. } = body else {
            return None;
        };
        let mut field = fields.get(index)?;
        if let CoreExpr::Var { var: CoreVarRef { binder: Some(id), .. }, .. } = field.untyped()
            && let Some(rhs) = lets.get(id)
        {
            field = rhs;
        }
        let mut field = field.clone();
        let params = params.to_vec();
        if let Some(ty) = ty {
            let instance = type_args_of(ty, dict, types);
            type_beta::substitute(&mut field, &instance, types);
        }
        for (param, arg) in params.iter().zip(args) {
            field = subst(field, param.id, arg);
        }
        Some(field)
    }

    /// Replaces each selection from a known dictionary in `expr` with the field
    /// it selects. False when one can't be: its dictionary isn't a tuple, or
    /// the field uses a variable that isn't in scope there.
    pub(super) fn resolve_selections(
        &self,
        expr: &mut CoreExpr,
        types: &mut TypeTable,
        next_id: &mut u32,
        in_scope: &impl Fn(CoreBinderId) -> bool,
    ) -> bool {
        for child in expr.children_mut() {
            if !self.resolve_selections(child, types, next_id, in_scope) {
                return false;
            }
        }
        let CoreExpr::TupleField { object, index, .. } = expr else {
            return true;
        };
        if self.find(object).is_none() {
            return true;
        }
        let Some(mut field) = self.field(object, *index, types) else {
            return false;
        };
        let renames = fresh_names_for(&field, next_id);
        rename(&mut field, &renames);
        if !free_locals(&field, &HashSet::new()).into_iter().all(in_scope) {
            return false;
        }
        *expr = field;
        true
    }
}

/// What each type parameter of a dictionary definition of type `ty` is in
/// `dict`, a use of it.
fn type_args_of(ty: TypeId, dict: &CoreExpr, types: &TypeTable) -> HashMap<TypeVarId, CoreType> {
    let (vars, body) = split_forall(types.get(ty));
    let mut found = HashMap::new();
    if vars.is_empty() {
        return found;
    }
    let vars: BTreeSet<TypeVarId> = vars.iter().map(|(var, _)| *var).collect();
    // Generated code names a dictionary without type arguments, and
    // records the type it has there.
    let used = match dict.untyped() {
        CoreExpr::App { func, .. } => recorded_type(func),
        _ => recorded_type(dict),
    };
    if let Some(used) = used {
        body.match_instance(types.get(used), &vars, &mut found);
    }
    for var in vars {
        found.entry(var).or_insert(CoreType::UNKNOWN);
    }
    found
}
