//! The type nodes around an expression.
//!
//! `TyLam`, `TyApp` and `Typed` run no code, so a pass that looks for a shape,
//! such as a call of a lambda, looks at the expression inside them. It puts
//! them back around what it builds, or its output loses a type.

use crate::{
    core::{CoreExpr, CoreType, TypeId},
    diagnostics::position::Span,
    types::{TypeVarId, kind::Kind},
};

/// The type nodes that were around an expression, the outermost first.
pub(super) struct TypeLayers(Vec<Layer>);

#[derive(Clone)]
enum Layer {
    Lam { vars: Vec<(TypeVarId, Kind)>, span: Span },
    App { tys: Vec<CoreType>, span: Span },
    Typed { ty: TypeId, span: Span },
}

/// `expr` without the type nodes around it, and those nodes.
pub(super) fn split_types(mut expr: CoreExpr) -> (CoreExpr, TypeLayers) {
    let mut layers = Vec::new();
    loop {
        let (inner, layer) = match expr {
            CoreExpr::TyLam { vars, expr, span } => (expr, Layer::Lam { vars, span }),
            CoreExpr::TyApp { expr, tys, span } => (expr, Layer::App { tys, span }),
            CoreExpr::Typed { expr, ty, span } => (expr, Layer::Typed { ty, span }),
            expr => return (expr, TypeLayers(layers)),
        };
        layers.push(layer);
        expr = *inner;
    }
}

impl TypeLayers {
    /// `expr` with these nodes around it.
    pub(super) fn around(&self, expr: CoreExpr) -> CoreExpr {
        self.0.iter().rev().cloned().fold(expr, |expr, layer| {
            let expr = Box::new(expr);
            match layer {
                Layer::Lam { vars, span } => CoreExpr::TyLam { vars, expr, span },
                Layer::App { tys, span } => CoreExpr::TyApp { expr, tys, span },
                Layer::Typed { ty, span } => CoreExpr::Typed { expr, ty, span },
            }
        })
    }

    /// Whether they bind type variables, which code moved out from under them
    /// could still name.
    pub(super) fn bind_types(&self) -> bool {
        self.0.iter().any(|layer| matches!(layer, Layer::Lam { .. }))
    }
}

/// `part`, a part of `whole`, for use on its own. Where inference let `whole`
/// disagree with its surroundings, its parts may too.
pub(super) fn part_of(whole: &CoreExpr, part: CoreExpr) -> CoreExpr {
    if is_unchecked(whole) { part.unchecked() } else { part }
}

/// Whether inference let `expr` disagree with its surroundings
/// ([`CoreExpr::unchecked`]).
pub(super) fn is_unchecked(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Typed { ty: TypeId::UNKNOWN, .. } => true,
        CoreExpr::TyLam { expr, .. }
        | CoreExpr::TyApp { expr, .. }
        | CoreExpr::Typed { expr, .. } => is_unchecked(expr),
        // The value is the body's.
        CoreExpr::Let { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::LetRecGroup { body, .. } => is_unchecked(body),
        _ => false,
    }
}
