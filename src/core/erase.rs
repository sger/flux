//! The end of typed Core (proposal 0213).
//!
//! Lowering's output says which types each polymorphic value is used at, and
//! the passes keep that up to date. No code runs for it, so it goes when they
//! are done, before Aether.

use super::{CoreExpr, CoreProgram, passes::lint::LintFlags};

/// Replaces each `TyLam`, `TyApp` and `Typed` in `program` with the
/// expression inside it. Binders keep their types.
pub fn erase_types(program: &mut CoreProgram) {
    for def in &mut program.defs {
        erase(&mut def.expr);
    }
    program.lint = LintFlags::default();
}

impl CoreProgram {
    /// A copy of this program without its types ([`erase_types`]).
    pub fn erased(&self) -> CoreProgram {
        let mut copy = self.clone();
        erase_types(&mut copy);
        copy
    }
}

fn erase(expr: &mut CoreExpr) {
    while let CoreExpr::TyLam { expr: inner, .. }
    | CoreExpr::TyApp { expr: inner, .. }
    | CoreExpr::Typed { expr: inner, .. } = expr
    {
        *expr = std::mem::replace(inner, CoreExpr::placeholder());
    }
    for child in expr.children_mut() {
        erase(child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::{CoreBinder, CoreBinderId, CoreDef, CoreType},
        diagnostics::position::Span,
        syntax::symbol::Symbol,
        types::kind::Kind,
    };

    /// `Λa. λx. (f@[a](x) : a)` is `λx. f(x)`: a type node goes wherever it
    /// is, and the one inside it with it.
    #[test]
    fn erasing_types_leaves_the_expressions_inside() {
        let span = Span::default();
        let x = CoreBinder::new(CoreBinderId(1), Symbol::new(1));
        let f = || CoreExpr::external_var(Symbol::new(2), span);
        let call = |func| CoreExpr::App {
            func: Box::new(func),
            args: vec![CoreExpr::bound_var(&x, span)],
            span,
        };
        let mut program = CoreProgram::new(Vec::new(), Vec::new());
        let ty = program.types.intern(CoreType::Var(0));
        let at_a = CoreExpr::TyApp { expr: Box::new(f()), tys: vec![CoreType::Var(0)], span };
        let body = CoreExpr::Typed { expr: Box::new(call(at_a)), ty, span };
        let typed = CoreExpr::TyLam {
            vars: vec![(0, Kind::Type)],
            expr: Box::new(CoreExpr::lambda(vec![x], body, span)),
            span,
        };
        let g = CoreBinder::new(CoreBinderId(0), Symbol::new(3));
        program.defs.push(CoreDef::new(g, typed, false, span));

        erase_types(&mut program);
        let expected = CoreExpr::lambda(vec![x], call(f()), span);
        assert_eq!(format!("{:?}", program.defs[0].expr), format!("{expected:?}"));
    }
}
