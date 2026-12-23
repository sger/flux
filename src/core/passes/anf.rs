/// A-Normal Form (ANF) normalization pass.
///
/// Flattens nested subexpressions so every non-trivial intermediate value
/// is bound to a `Let`. After ANF, compound expressions (App, PrimOp, Con)
/// only contain *trivial* operands (Var or Lit).
///
/// ```text
/// Before:  PrimOp(Add, [App(f, [x]), Lit(1)])
/// After:   Let(t1, App(f, [x]),
///            Let(t2, PrimOp(Add, [Var(t1), Lit(1)]),
///              Var(t2)))
/// ```
///
/// Trivial expressions that are NOT let-bound:
/// - `Var`
/// - `Lit`
///
/// This simplifies the Core→CFG lowering (`to_ir.rs`) because each `Let`
/// maps directly to one IR instruction.
use std::collections::HashMap;

use crate::{
    core::{CoreBinder, CoreBinderId, CoreDef, CoreExpr, CorePrimOp, CoreProgram, FluxRep},
    diagnostics::position::Span,
};

/// ANF-normalize a `CoreExpr`.
///
/// The `next_id` counter is used to allocate fresh `CoreBinderId`s for
/// synthetic let-bindings. It should start above the maximum binder ID
/// in the program.
pub fn anf_normalize(expr: CoreExpr, next_id: &mut u32) -> CoreExpr {
    anf_expr(expr, next_id)
}

/// The top-level definitions whose HM type says a full call returns an Int or
/// a Bool, with how many arguments a full call takes and that representation.
pub fn scalar_result_reps(program: &CoreProgram) -> HashMap<CoreBinderId, (usize, FluxRep)> {
    program
        .defs
        .iter()
        .filter_map(|def| match def_result_rep(def)? {
            (arity, rep @ (FluxRep::IntRep | FluxRep::BoolRep)) => {
                Some((def.binder.id, (arity, rep)))
            }
            _ => None,
        })
        .collect()
}

/// How many arguments a full call of the function `def` takes, and the
/// representation its HM result type has.
pub fn def_result_rep(def: &CoreDef) -> Option<(usize, FluxRep)> {
    let (arity, ret) = match &def.expr {
        CoreExpr::Lam { params, result_ty: Some(ret), .. } => (params.len(), ret),
        CoreExpr::Lam { params, .. } => (params.len(), def.result_ty.as_ref()?.peel_function()?.1),
        _ => return None,
    };
    Some((arity, crate::core::rep_of(ret)))
}

/// The expression a `let` chain gives: its innermost body.
/// @KI-256: ANF puts a computed argument's `let` inside the call's own
/// right-hand side, `let r = (let a = n - 1; f(a))`, so the call is there.
fn tail_call(expr: &CoreExpr) -> &CoreExpr {
    match expr {
        CoreExpr::Let { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::LetRecGroup { body, .. } => tail_call(body),
        other => other,
    }
}

/// ANF names a call's result before knowing its type. A `let` that names a
/// full call of one of `reps`'s definitions takes that definition's result
/// representation, so Aether does not count an Int or a Bool.
pub fn type_call_results(expr: &mut CoreExpr, reps: &HashMap<CoreBinderId, (usize, FluxRep)>) {
    match expr {
        CoreExpr::Let { var, rhs, body, .. } => {
            if var.rep == FluxRep::TaggedRep
                && let CoreExpr::App { func, args, .. } = tail_call(rhs)
                && let CoreExpr::Var { var: callee, .. } = func.as_ref()
                && let Some(&(arity, rep)) = callee.binder.and_then(|id| reps.get(&id))
                && args.len() == arity
            {
                var.rep = rep;
            }
            type_call_results(rhs, reps);
            type_call_results(body, reps);
        }
        CoreExpr::Lam { body, .. } => type_call_results(body, reps),
        CoreExpr::App { func, args, .. } => {
            type_call_results(func, reps);
            for arg in args {
                type_call_results(arg, reps);
            }
        }
        CoreExpr::LetRec { rhs, body, .. } => {
            type_call_results(rhs, reps);
            type_call_results(body, reps);
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                type_call_results(rhs, reps);
            }
            type_call_results(body, reps);
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            type_call_results(scrutinee, reps);
            for alt in alts {
                if let Some(guard) = &mut alt.guard {
                    type_call_results(guard, reps);
                }
                type_call_results(&mut alt.rhs, reps);
            }
        }
        CoreExpr::Con { fields, .. } | CoreExpr::PrimOp { args: fields, .. } => {
            for field in fields {
                type_call_results(field, reps);
            }
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. }
        | CoreExpr::MemberAccess { object: value, .. }
        | CoreExpr::TupleField { object: value, .. } => type_call_results(value, reps),
        CoreExpr::Perform { args, .. } => {
            for arg in args {
                type_call_results(arg, reps);
            }
        }
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            type_call_results(body, reps);
            if let Some(parameter) = parameter {
                type_call_results(parameter, reps);
            }
            for handler in handlers {
                type_call_results(&mut handler.body, reps);
            }
        }
        CoreExpr::Var { .. } | CoreExpr::Lit(_, _) => {}
    }
}

/// Is this expression trivial (no need to let-bind)?
fn is_trivial(expr: &CoreExpr) -> bool {
    matches!(expr, CoreExpr::Var { .. } | CoreExpr::Lit(_, _))
}

/// `Module.member`, where `Module` names an imported module, not a value.
fn is_module_member(expr: &CoreExpr) -> bool {
    matches!(
        expr,
        CoreExpr::MemberAccess { object, .. }
            if matches!(object.as_ref(), CoreExpr::Var { var, .. } if var.binder.is_none())
    )
}

/// Allocate a fresh binder for an ANF temporary with a known rep.
fn fresh_anf_binder(next_id: &mut u32, rep: FluxRep) -> CoreBinder {
    let id = *next_id;
    *next_id += 1;
    // Use the 4_000_000 range for ANF synthetic symbols.
    let sym = crate::syntax::symbol::Symbol::new(4_000_000 + id);
    CoreBinder::with_rep(CoreBinderId(id), sym, rep)
}

/// Ensure `expr` is trivial. If not, let-bind it and return the variable.
/// Accumulated bindings are pushed onto `bindings`.
fn anf_atom(
    expr: CoreExpr,
    next_id: &mut u32,
    bindings: &mut Vec<(CoreBinder, CoreExpr)>,
) -> CoreExpr {
    if is_trivial(&expr) {
        expr
    } else {
        let span = expr.span();
        let rep = rep_of_expr(&expr);
        let binder = fresh_anf_binder(next_id, rep);
        bindings.push((binder, expr));
        CoreExpr::bound_var(&binder, span)
    }
}

/// Infer the `FluxRep` of a Core expression from its structure.
///
/// This is a best-effort analysis — typed primops give precise reps,
/// while generic operations and function calls fall back to `TaggedRep`.
fn rep_of_expr(expr: &CoreExpr) -> FluxRep {
    match expr {
        CoreExpr::Lit(lit, _) => match lit {
            crate::core::CoreLit::Int(_) => FluxRep::IntRep,
            crate::core::CoreLit::Float(_) => FluxRep::FloatRep,
            crate::core::CoreLit::Bool(_) => FluxRep::BoolRep,
            crate::core::CoreLit::String(_) => FluxRep::BoxedRep,
            crate::core::CoreLit::Unit => FluxRep::UnitRep,
        },
        CoreExpr::Var { var, .. } => {
            // If the variable has a resolved binder, we could look up its rep.
            // For now, fall back to TaggedRep.
            let _ = var;
            FluxRep::TaggedRep
        }
        CoreExpr::PrimOp { op, .. } => primop_result_rep(op),
        CoreExpr::Con { tag, .. } => {
            use crate::core::CoreTag;
            match tag {
                CoreTag::None | CoreTag::Nil => FluxRep::UnitRep,
                _ => FluxRep::BoxedRep,
            }
        }
        CoreExpr::Lam { .. } => FluxRep::BoxedRep,
        CoreExpr::Let { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::LetRecGroup { body, .. } => rep_of_expr(body),
        _ => FluxRep::TaggedRep,
    }
}

/// Determine the result representation of a primop.
pub fn primop_result_rep(op: &CorePrimOp) -> FluxRep {
    match op {
        // Typed integer arithmetic → IntRep
        CorePrimOp::IAdd
        | CorePrimOp::ISub
        | CorePrimOp::IMul
        | CorePrimOp::IDiv
        | CorePrimOp::IMod
        | CorePrimOp::BitAnd
        | CorePrimOp::BitOr
        | CorePrimOp::BitXor
        | CorePrimOp::BitShl
        | CorePrimOp::BitShr
        | CorePrimOp::UnboxInt
        | CorePrimOp::UnboxIntMove => FluxRep::IntRep,
        CorePrimOp::BoxInt => FluxRep::TaggedRep,
        CorePrimOp::BoxFloat => FluxRep::BoxedRep,

        // Typed float arithmetic → FloatRep
        CorePrimOp::FAdd
        | CorePrimOp::FSub
        | CorePrimOp::FMul
        | CorePrimOp::FDiv
        | CorePrimOp::FSqrt
        | CorePrimOp::FSin
        | CorePrimOp::FCos
        | CorePrimOp::FExp
        | CorePrimOp::FLog
        | CorePrimOp::FFloor
        | CorePrimOp::FCeil
        | CorePrimOp::FRound
        | CorePrimOp::FTan
        | CorePrimOp::FAsin
        | CorePrimOp::FAcos
        | CorePrimOp::FAtan
        | CorePrimOp::FSinh
        | CorePrimOp::FCosh
        | CorePrimOp::FTanh
        | CorePrimOp::FTruncate
        | CorePrimOp::FNeg
        | CorePrimOp::UnboxFloat
        | CorePrimOp::UnboxFloatMove => FluxRep::FloatRep,

        // Comparisons → BoolRep
        CorePrimOp::Eq
        | CorePrimOp::NEq
        | CorePrimOp::Lt
        | CorePrimOp::Le
        | CorePrimOp::Gt
        | CorePrimOp::Ge
        | CorePrimOp::ICmpEq
        | CorePrimOp::ICmpNe
        | CorePrimOp::ICmpLt
        | CorePrimOp::ICmpLe
        | CorePrimOp::ICmpGt
        | CorePrimOp::ICmpGe
        | CorePrimOp::FCmpEq
        | CorePrimOp::FCmpNe
        | CorePrimOp::FCmpLt
        | CorePrimOp::FCmpLe
        | CorePrimOp::FCmpGt
        | CorePrimOp::FCmpGe
        | CorePrimOp::And
        | CorePrimOp::Or
        | CorePrimOp::Not => FluxRep::BoolRep,

        // String operations → BoxedRep
        CorePrimOp::Concat
        | CorePrimOp::Interpolate
        | CorePrimOp::StringConcat
        | CorePrimOp::StringSlice
        | CorePrimOp::ToString
        | CorePrimOp::Split
        | CorePrimOp::Trim
        | CorePrimOp::Upper
        | CorePrimOp::Lower
        | CorePrimOp::Replace
        | CorePrimOp::Substring => FluxRep::BoxedRep,

        // Collection constructors → BoxedRep
        CorePrimOp::MakeList
        | CorePrimOp::MakeArray
        | CorePrimOp::MakeTuple
        | CorePrimOp::MakeHash => FluxRep::BoxedRep,

        // Array/HAMT operations that return collections → BoxedRep
        CorePrimOp::ArrayConcat
        | CorePrimOp::ArraySlice
        | CorePrimOp::ArrayPush
        | CorePrimOp::HamtSet
        | CorePrimOp::HamtDelete
        | CorePrimOp::HamtKeys
        | CorePrimOp::HamtValues => FluxRep::BoxedRep,

        // Length operations → IntRep
        CorePrimOp::StringLength | CorePrimOp::ArrayLen => FluxRep::IntRep,

        // I/O → UnitRep (print/println) or BoxedRep (read)
        CorePrimOp::Print
        | CorePrimOp::Println
        | CorePrimOp::DebugTrace
        | CorePrimOp::WriteFile => FluxRep::UnitRep,
        CorePrimOp::ReadFile
        | CorePrimOp::TryReadFile
        | CorePrimOp::FsWriteFile
        | CorePrimOp::FsCreateDirAll
        | CorePrimOp::FsRemoveFile
        | CorePrimOp::FsRemoveDirAll
        | CorePrimOp::FsRename
        | CorePrimOp::FsListDir
        | CorePrimOp::FsMetadata
        | CorePrimOp::Sha256
        | CorePrimOp::Sha256File
        | CorePrimOp::EnvVar
        | CorePrimOp::EnvArgs
        | CorePrimOp::EnvCwd
        | CorePrimOp::EnvHomeDir
        | CorePrimOp::ProcRun
        | CorePrimOp::ReadStdin
        | CorePrimOp::ReadLines => FluxRep::BoxedRep,

        // Polymorphic / unknown → TaggedRep
        _ => FluxRep::TaggedRep,
    }
}

/// Wrap a body expression with accumulated let-bindings (innermost last).
fn wrap_lets(bindings: Vec<(CoreBinder, CoreExpr)>, body: CoreExpr, span: Span) -> CoreExpr {
    bindings.into_iter().rev().fold(body, |acc, (binder, rhs)| CoreExpr::Let {
        var: binder,
        rhs: Box::new(rhs),
        body: Box::new(acc),
        span,
    })
}

/// Recursively ANF-normalize an expression.
fn anf_expr(expr: CoreExpr, next_id: &mut u32) -> CoreExpr {
    match expr {
        // Trivial — already in ANF.
        CoreExpr::Var { .. } | CoreExpr::Lit(_, _) => expr,

        // Lambda — normalize body only (params stay as-is).
        CoreExpr::Lam { params, param_types, result_ty, body, span } => CoreExpr::Lam {
            params,
            param_types,
            result_ty,
            body: Box::new(anf_expr(*body, next_id)),
            span,
        },

        // Application — normalize func and each arg to atoms.
        CoreExpr::App { func, args, span } => {
            let mut bindings = Vec::new();
            let func = anf_expr(*func, next_id);
            // A module member stays the callee, so Aether can look up the
            // imported function's signature: hoisted, it is a call to an
            // unknown function, given arguments the function may only borrow.
            let func =
                if is_module_member(&func) { func } else { anf_atom(func, next_id, &mut bindings) };
            let args: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| {
                    let a = anf_expr(a, next_id);
                    anf_atom(a, next_id, &mut bindings)
                })
                .collect();
            let app = CoreExpr::App { func: Box::new(func), args, span };
            wrap_lets(bindings, app, span)
        }
        // Let — normalize RHS and body.
        CoreExpr::Let { var, rhs, body, span } => CoreExpr::Let {
            var,
            rhs: Box::new(anf_expr(*rhs, next_id)),
            body: Box::new(anf_expr(*body, next_id)),
            span,
        },

        // LetRec — normalize RHS and body.
        CoreExpr::LetRec { var, rhs, body, span } => CoreExpr::LetRec {
            var,
            rhs: Box::new(anf_expr(*rhs, next_id)),
            body: Box::new(anf_expr(*body, next_id)),
            span,
        },

        // LetRecGroup — normalize all RHS and body.
        CoreExpr::LetRecGroup { bindings, body, span } => CoreExpr::LetRecGroup {
            bindings: bindings
                .into_iter()
                .map(|(b, rhs)| (b, Box::new(anf_expr(*rhs, next_id))))
                .collect(),
            body: Box::new(anf_expr(*body, next_id)),
            span,
        },

        // Case — normalize scrutinee to atom, normalize alt bodies.
        CoreExpr::Case { scrutinee, alts, join_ty, span } => {
            let mut bindings = Vec::new();
            let scrutinee = anf_expr(*scrutinee, next_id);
            let scrutinee = anf_atom(scrutinee, next_id, &mut bindings);
            let alts = alts
                .into_iter()
                .map(|mut alt| {
                    alt.rhs = anf_expr(alt.rhs, next_id);
                    alt.guard = alt.guard.map(|g| anf_expr(g, next_id));
                    alt
                })
                .collect();
            let case = CoreExpr::Case { scrutinee: Box::new(scrutinee), alts, join_ty, span };
            wrap_lets(bindings, case, span)
        }

        // Constructor — normalize fields to atoms.
        CoreExpr::Con { tag, fields, span } => {
            let mut bindings = Vec::new();
            let fields: Vec<CoreExpr> = fields
                .into_iter()
                .map(|f| {
                    let f = anf_expr(f, next_id);
                    anf_atom(f, next_id, &mut bindings)
                })
                .collect();
            let con = CoreExpr::Con { tag, fields, span };
            wrap_lets(bindings, con, span)
        }

        // PrimOp — normalize args to atoms.
        CoreExpr::PrimOp { op, args, span } => {
            let mut bindings = Vec::new();
            let args: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| {
                    let a = anf_expr(a, next_id);
                    anf_atom(a, next_id, &mut bindings)
                })
                .collect();
            let primop = CoreExpr::PrimOp { op, args, span };
            wrap_lets(bindings, primop, span)
        }

        CoreExpr::TyLam { expr, .. }
        | CoreExpr::TyApp { expr, .. }
        | CoreExpr::Typed { expr, .. } => anf_expr(*expr, next_id),
        // Return — normalize value to atom.
        CoreExpr::Return { value, span } => {
            let mut bindings = Vec::new();
            let value = anf_expr(*value, next_id);
            let value = anf_atom(value, next_id, &mut bindings);
            let ret = CoreExpr::Return { value: Box::new(value), span };
            wrap_lets(bindings, ret, span)
        }

        // Perform — normalize args to atoms.
        CoreExpr::Perform { effect, operation, args, span } => {
            let mut bindings = Vec::new();
            let args: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| {
                    let a = anf_expr(a, next_id);
                    anf_atom(a, next_id, &mut bindings)
                })
                .collect();
            let perform = CoreExpr::Perform { effect, operation, args, span };
            wrap_lets(bindings, perform, span)
        }

        // Handle — normalize body and handler bodies.
        CoreExpr::Handle { body, effect, parameter, handlers, span } => CoreExpr::Handle {
            body: Box::new(anf_expr(*body, next_id)),
            effect,
            parameter: parameter.map(|p| Box::new(anf_expr(*p, next_id))),
            handlers: handlers
                .into_iter()
                .map(|mut h| {
                    h.body = anf_expr(h.body, next_id);
                    h
                })
                .collect(),
            span,
        },

        // MemberAccess — normalize object to atom.
        CoreExpr::MemberAccess { object, member, span } => {
            let mut bindings = Vec::new();
            let object = anf_expr(*object, next_id);
            let object = anf_atom(object, next_id, &mut bindings);
            let access = CoreExpr::MemberAccess { object: Box::new(object), member, span };
            wrap_lets(bindings, access, span)
        }

        // TupleField — normalize object to atom.
        CoreExpr::TupleField { object, index, span } => {
            let mut bindings = Vec::new();
            let object = anf_expr(*object, next_id);
            let object = anf_atom(object, next_id, &mut bindings);
            let field = CoreExpr::TupleField { object: Box::new(object), index, span };
            wrap_lets(bindings, field, span)
        }
    }
}
