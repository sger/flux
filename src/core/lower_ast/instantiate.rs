//! Type arguments for the uses of polymorphic names (proposal 0213, Phase 2).
//!
//! Lowering builds a block from its last statement to its first, so it meets a
//! name before the binder it stands for. Once binder resolution has said which
//! binder that is, this pass gives the name its arguments. They are the ones
//! inference recorded, when they are for the binder's own variables. A
//! recursive use instantiated nothing, and a specialised or renamed scheme has
//! other variables: those come from matching the binder's type against the
//! type of the use.

use std::collections::{BTreeSet, HashMap};

use super::AstLowerer;
use crate::core::{CoreExpr, CoreProgram, CoreType, TypeId};

impl AstLowerer<'_> {
    /// Writes the type arguments of each use of a name `program` binds, and
    /// of each method selected from a dictionary.
    pub(super) fn instantiate_uses(&mut self, program: &mut CoreProgram) {
        for def in &mut program.defs {
            self.instantiate(&mut def.expr);
        }
    }

    fn instantiate(&mut self, expr: &mut CoreExpr) {
        if let CoreExpr::Typed { expr: inner, ty, .. } = expr
            && let Some((name, recorded)) = named_use(inner)
            && let Some(callee) = self.place_type(name)
        {
            let (span, name) = (name.span(), name.clone());
            *inner = match self.type_args(&callee, *ty, recorded) {
                Some(tys) => Box::new(CoreExpr::TyApp { expr: Box::new(name), tys, span }),
                None => Box::new(name),
            };
            return;
        }
        for child in expr.children_mut() {
            self.instantiate(child);
        }
    }

    /// The arguments that take `callee` to the type `used`, or `None` when
    /// `callee` isn't polymorphic. `recorded` is the scheme inference
    /// instantiated here, with the arguments it gave.
    fn type_args(
        &mut self,
        callee: &CoreType,
        used: TypeId,
        recorded: Option<Recorded<'_>>,
    ) -> Option<Vec<CoreType>> {
        let CoreType::Forall(vars, body) = callee else {
            return None;
        };
        if let Some((scheme, tys)) = recorded
            && matches!(self.types.get(scheme), CoreType::Forall(own, _) if own == vars)
            && tys.len() == vars.len()
        {
            return Some(tys.to_vec());
        }
        let bound: BTreeSet<_> = vars.iter().map(|(var, _)| *var).collect();
        let mut found = HashMap::new();
        body.match_instance(self.types.get(used), &bound, &mut found);
        Some(
            vars.iter()
                .map(|(var, _)| found.remove(var).unwrap_or_else(|| self.fresh_type_var()))
                .collect(),
        )
    }

    /// The type of a name bound in the program, or of what a dictionary holds
    /// at an index. `None` for a name bound elsewhere.
    fn place_type(&self, place: &CoreExpr) -> Option<CoreType> {
        match place {
            CoreExpr::Var { var, .. } => {
                let id = (*self.binder_types.get(var.binder?.0 as usize)?)?;
                Some(self.types.get(id).clone())
            }
            CoreExpr::TupleField { object, index, .. } => {
                self.dicts.fields_at(&self.place_type(object)?)?.into_iter().nth(*index)
            }
            _ => None,
        }
    }
}

/// The type of the scheme a use instantiated, and the arguments it gave.
type Recorded<'a> = (TypeId, &'a [CoreType]);

/// The name `expr` uses, and what inference recorded of its scheme: the shapes
/// [`AstLowerer::typed_name`] writes.
fn named_use(expr: &CoreExpr) -> Option<(&CoreExpr, Option<Recorded<'_>>)> {
    match expr {
        CoreExpr::Var { .. } | CoreExpr::TupleField { .. } => Some((expr, None)),
        CoreExpr::TyApp { expr, tys, .. } => match expr.as_ref() {
            CoreExpr::Typed { expr, ty, .. } if matches!(**expr, CoreExpr::Var { .. }) => {
                Some((expr, Some((*ty, tys))))
            }
            _ => None,
        },
        _ => None,
    }
}
