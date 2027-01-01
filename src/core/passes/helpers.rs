/// Shared helper functions for Core IR passes.
///
/// These utilities (substitution, tree walking, free-variable analysis) are
/// used by multiple optimization passes.
use super::purity::call_does_nothing;
use super::type_layers::part_of;
use crate::core::{
    CoreAlt, CoreBinder, CoreBinderId, CoreExpr, CoreHandler, CoreLit, CorePat, CorePrimOp, CoreTag,
};

// ── Known values ──────────────────────────────────────────────────────────────

/// What a pattern says about a value known at compile time.
enum KnownArm {
    Binds(Vec<(CoreBinder, CoreExpr)>),
    CannotMatch,
    /// The pattern isn't one these passes look into, which says nothing about
    /// whether it matches. Moving on to the next arm here is KI-106.
    Undecided,
}

/// The arm a known constructor or literal takes, and what its pattern binds.
/// `None` when that can't be decided, so the `case` stays and lowering handles
/// it.
pub(super) fn select_known_arm<'a>(
    scrutinee: &CoreExpr,
    alts: &'a [CoreAlt],
) -> Option<(&'a CoreAlt, Vec<(CoreBinder, CoreExpr)>)> {
    for alt in alts {
        let bindings = match known_arm(&alt.pat, scrutinee)? {
            KnownArm::Binds(bindings) => bindings,
            KnownArm::CannotMatch => continue,
            KnownArm::Undecided => return None,
        };
        match alt.guard.as_ref().map(CoreExpr::untyped) {
            Some(CoreExpr::Lit(CoreLit::Bool(false), _)) => {}
            Some(CoreExpr::Lit(CoreLit::Bool(true), _)) | None => return Some((alt, bindings)),
            Some(_) => return None,
        }
    }
    None
}

/// `None` when `scrutinee` isn't a known value.
fn known_arm(pat: &CorePat, scrutinee: &CoreExpr) -> Option<KnownArm> {
    match scrutinee.untyped() {
        CoreExpr::Con { tag, fields, .. } => Some(known_con_arm(pat, scrutinee, tag, fields)),
        CoreExpr::Lit(lit, _) => Some(known_lit_arm(pat, scrutinee, lit)),
        _ => None,
    }
}

fn known_con_arm(pat: &CorePat, value: &CoreExpr, tag: &CoreTag, fields: &[CoreExpr]) -> KnownArm {
    match pat {
        // Nothing binds the fields here, so an effect in one would be lost.
        CorePat::Wildcard if !fields.iter().all(is_pure) => KnownArm::Undecided,
        CorePat::Wildcard => KnownArm::Binds(Vec::new()),
        CorePat::Var(binder) => KnownArm::Binds(vec![(*binder, value.clone())]),
        CorePat::Con { tag: pat_tag, .. } if pat_tag != tag => KnownArm::CannotMatch,
        CorePat::Con { fields: pat_fields, .. } if pat_fields.len() == fields.len() => {
            let mut bindings = Vec::new();
            for (pat_field, field) in pat_fields.iter().zip(fields) {
                match pat_field {
                    CorePat::Wildcard if is_pure(field) => {}
                    CorePat::Var(binder) => {
                        bindings.push((*binder, part_of(value, field.clone())));
                    }
                    _ => return KnownArm::Undecided,
                }
            }
            KnownArm::Binds(bindings)
        }
        CorePat::EmptyList if *tag == CoreTag::Nil && fields.is_empty() => {
            KnownArm::Binds(Vec::new())
        }
        CorePat::EmptyList => KnownArm::CannotMatch,
        _ => KnownArm::Undecided,
    }
}

fn known_lit_arm(pat: &CorePat, value: &CoreExpr, lit: &CoreLit) -> KnownArm {
    match pat {
        CorePat::Wildcard => KnownArm::Binds(Vec::new()),
        CorePat::Var(binder) => KnownArm::Binds(vec![(*binder, value.clone())]),
        CorePat::Lit(pat_lit) if pat_lit == lit => KnownArm::Binds(Vec::new()),
        CorePat::Lit(_) => KnownArm::CannotMatch,
        _ => KnownArm::Undecided,
    }
}

// ── Frames ────────────────────────────────────────────────────────────────────

/// Whether `found` holds for `expr` or a part of it that runs in the same
/// frame: not inside a lambda, and not in a handler's clauses, which run as
/// closures of their own.
pub(super) fn in_frame(expr: &CoreExpr, found: &dyn Fn(&CoreExpr) -> bool) -> bool {
    if found(expr) {
        return true;
    }
    match expr {
        CoreExpr::Lam { .. } => false,
        CoreExpr::App { func, args, .. } => in_frame(func, found) || any_in_frame(args, found),
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
            in_frame(rhs, found) || in_frame(body, found)
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            any_in_frame(bindings.iter().map(|(_, rhs)| rhs.as_ref()), found)
                || in_frame(body, found)
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            in_frame(scrutinee, found)
                || alts.iter().any(|alt| {
                    in_frame(&alt.rhs, found)
                        || alt.guard.as_ref().is_some_and(|g| in_frame(g, found))
                })
        }
        CoreExpr::Con { fields: args, .. }
        | CoreExpr::PrimOp { args, .. }
        | CoreExpr::Perform { args, .. } => any_in_frame(args, found),
        CoreExpr::Return { value: inner, .. }
        | CoreExpr::MemberAccess { object: inner, .. }
        | CoreExpr::TupleField { object: inner, .. }
        | CoreExpr::TyLam { expr: inner, .. }
        | CoreExpr::TyApp { expr: inner, .. }
        | CoreExpr::Typed { expr: inner, .. } => in_frame(inner, found),
        CoreExpr::Handle { body, parameter, .. } => {
            in_frame(body, found) || parameter.as_ref().is_some_and(|p| in_frame(p, found))
        }
        CoreExpr::Var { .. } | CoreExpr::Lit(..) => false,
    }
}

fn any_in_frame<'a>(
    exprs: impl IntoIterator<Item = &'a CoreExpr>,
    found: &dyn Fn(&CoreExpr) -> bool,
) -> bool {
    exprs.into_iter().any(|e| in_frame(e, found))
}

/// Whether `body` has a `return` that leaves the function `body` is in.
/// Moving such a body to another function changes what its `return` leaves.
pub(super) fn returns_from_frame(body: &CoreExpr) -> bool {
    in_frame(body, &|expr| matches!(expr, CoreExpr::Return { .. }))
}

// ── Substitution ──────────────────────────────────────────────────────────────

/// `body` with a reduced `case`'s pattern variables given their values:
/// substituted when pure, or bound by a `let` at the arm, so a value with an
/// effect runs once and in field order (KI-168). A debug build also binds one
/// it keeps (proposal 0188 S9c), so the debugger shows it.
pub(super) fn bind_pattern(
    body: CoreExpr,
    bindings: Vec<(crate::core::CoreBinder, CoreExpr)>,
    arm: crate::diagnostics::position::Span,
) -> CoreExpr {
    let mut body = body;
    let mut kept = Vec::new();
    for (binder, value) in bindings {
        if super::keep::keeps(binder.id) || !is_pure(&value) {
            kept.push((binder, value));
        } else {
            body = subst(body, binder.id, &value);
        }
    }
    for (binder, value) in kept.into_iter().rev() {
        body = CoreExpr::Let { var: binder, rhs: Box::new(value), body: Box::new(body), span: arm };
    }
    body
}

/// Substitute `replacement` for free occurrences of `var` in `expr`.
///
/// This is capture-avoiding for `Lam` and `Let` binders.
pub(super) fn subst(expr: CoreExpr, var: CoreBinderId, replacement: &CoreExpr) -> CoreExpr {
    match expr {
        CoreExpr::Var { var: ref_var, span } => {
            if ref_var.binder == Some(var) {
                replacement.clone()
            } else {
                CoreExpr::Var { var: ref_var, span }
            }
        }
        CoreExpr::Lam { params, param_types, result_ty, body, span } => {
            if params.iter().any(|p| p.id == var) {
                // Shadowed — don't substitute inside.
                CoreExpr::Lam { params, param_types, result_ty, body, span }
            } else {
                CoreExpr::Lam {
                    params,
                    param_types,
                    result_ty,
                    body: Box::new(subst(*body, var, replacement)),
                    span,
                }
            }
        }
        CoreExpr::Let { var: binding, rhs, body, span } => {
            let rhs = subst(*rhs, var, replacement);
            if binding.id == var {
                CoreExpr::Let { var: binding, rhs: Box::new(rhs), body, span }
            } else {
                CoreExpr::Let {
                    var: binding,
                    rhs: Box::new(rhs),
                    body: Box::new(subst(*body, var, replacement)),
                    span,
                }
            }
        }
        CoreExpr::App { func, args, span } => CoreExpr::App {
            func: Box::new(subst(*func, var, replacement)),
            args: args.into_iter().map(|a| subst(a, var, replacement)).collect(),
            span,
        },
        CoreExpr::Case { scrutinee, alts, join_ty, span } => {
            let scrutinee = subst(*scrutinee, var, replacement);
            let alts = alts
                .into_iter()
                .map(|mut alt| {
                    if !pat_binds(&alt.pat, var) {
                        alt.guard = alt.guard.map(|g| subst(g, var, replacement));
                        alt.rhs = subst(alt.rhs, var, replacement);
                    }
                    alt
                })
                .collect();
            CoreExpr::Case { scrutinee: Box::new(scrutinee), alts, join_ty, span }
        }
        CoreExpr::Con { tag, fields, span } => CoreExpr::Con {
            tag,
            fields: fields.into_iter().map(|f| subst(f, var, replacement)).collect(),
            span,
        },
        CoreExpr::PrimOp { op, args, span } => CoreExpr::PrimOp {
            op,
            args: args.into_iter().map(|a| subst(a, var, replacement)).collect(),
            span,
        },
        CoreExpr::Return { value, span } => {
            CoreExpr::Return { value: Box::new(subst(*value, var, replacement)), span }
        }
        CoreExpr::Perform { effect, operation, args, span } => CoreExpr::Perform {
            effect,
            operation,
            args: args.into_iter().map(|a| subst(a, var, replacement)).collect(),
            span,
        },
        CoreExpr::LetRec { var: binding, rhs, body, span } => {
            if binding.id == var {
                CoreExpr::LetRec { var: binding, rhs, body, span }
            } else {
                CoreExpr::LetRec {
                    var: binding,
                    rhs: Box::new(subst(*rhs, var, replacement)),
                    body: Box::new(subst(*body, var, replacement)),
                    span,
                }
            }
        }
        CoreExpr::LetRecGroup { bindings, body, span } => {
            if bindings.iter().any(|(b, _)| b.id == var) {
                CoreExpr::LetRecGroup { bindings, body, span }
            } else {
                CoreExpr::LetRecGroup {
                    bindings: bindings
                        .into_iter()
                        .map(|(b, rhs)| (b, Box::new(subst(*rhs, var, replacement))))
                        .collect(),
                    body: Box::new(subst(*body, var, replacement)),
                    span,
                }
            }
        }
        CoreExpr::Handle { body, effect, parameter, handlers, span } => CoreExpr::Handle {
            body: Box::new(subst(*body, var, replacement)),
            effect,
            parameter: parameter.map(|p| Box::new(subst(*p, var, replacement))),
            handlers: handlers
                .into_iter()
                .map(|handler| subst_handler(handler, var, replacement))
                .collect(),
            span,
        },
        CoreExpr::MemberAccess { object, member, span } => CoreExpr::MemberAccess {
            object: Box::new(subst(*object, var, replacement)),
            member,
            span,
        },
        CoreExpr::TupleField { object, index, span } => {
            CoreExpr::TupleField { object: Box::new(subst(*object, var, replacement)), index, span }
        }
        CoreExpr::TyLam { vars, expr, span } => {
            CoreExpr::TyLam { vars, expr: Box::new(subst(*expr, var, replacement)), span }
        }
        CoreExpr::TyApp { expr, tys, span } => {
            CoreExpr::TyApp { expr: Box::new(subst(*expr, var, replacement)), tys, span }
        }
        CoreExpr::Typed { expr, ty, span } => {
            CoreExpr::Typed { expr: Box::new(subst(*expr, var, replacement)), ty, span }
        }
        lit @ CoreExpr::Lit(..) => lit,
    }
}

pub(super) fn subst_handler(
    handler: CoreHandler,
    var: CoreBinderId,
    replacement: &CoreExpr,
) -> CoreHandler {
    if handler.resume.id == var
        || handler.params.iter().any(|param| param.id == var)
        || handler.state.as_ref().is_some_and(|state| state.id == var)
    {
        handler
    } else {
        CoreHandler { body: subst(handler.body, var, replacement), ..handler }
    }
}

// ── Tree walker ───────────────────────────────────────────────────────────────

pub(super) fn map_children(expr: CoreExpr, f: fn(CoreExpr) -> CoreExpr) -> CoreExpr {
    match expr {
        CoreExpr::Lam { params, param_types, result_ty, body, span } => {
            CoreExpr::Lam { params, param_types, result_ty, body: Box::new(f(*body)), span }
        }
        CoreExpr::App { func, args, span } => CoreExpr::App {
            func: Box::new(f(*func)),
            args: args.into_iter().map(f).collect(),
            span,
        },
        CoreExpr::Let { var, rhs, body, span } => {
            CoreExpr::Let { var, rhs: Box::new(f(*rhs)), body: Box::new(f(*body)), span }
        }
        CoreExpr::LetRec { var, rhs, body, span } => {
            CoreExpr::LetRec { var, rhs: Box::new(f(*rhs)), body: Box::new(f(*body)), span }
        }
        CoreExpr::LetRecGroup { bindings, body, span } => CoreExpr::LetRecGroup {
            bindings: bindings.into_iter().map(|(b, rhs)| (b, Box::new(f(*rhs)))).collect(),
            body: Box::new(f(*body)),
            span,
        },
        CoreExpr::Case { scrutinee, alts, join_ty, span } => CoreExpr::Case {
            scrutinee: Box::new(f(*scrutinee)),
            alts: alts
                .into_iter()
                .map(|mut alt| {
                    alt.rhs = f(alt.rhs);
                    alt.guard = alt.guard.map(f);
                    alt
                })
                .collect(),
            join_ty,
            span,
        },
        CoreExpr::Con { tag, fields, span } => {
            CoreExpr::Con { tag, fields: fields.into_iter().map(f).collect(), span }
        }
        CoreExpr::PrimOp { op, args, span } => {
            CoreExpr::PrimOp { op, args: args.into_iter().map(f).collect(), span }
        }
        CoreExpr::Return { value, span } => CoreExpr::Return { value: Box::new(f(*value)), span },
        CoreExpr::Perform { effect, operation, args, span } => {
            CoreExpr::Perform { effect, operation, args: args.into_iter().map(f).collect(), span }
        }
        CoreExpr::Handle { body, effect, parameter, handlers, span } => CoreExpr::Handle {
            body: Box::new(f(*body)),
            effect,
            parameter: parameter.map(|p| Box::new(f(*p))),
            handlers: handlers
                .into_iter()
                .map(|mut handler| {
                    handler.body = f(handler.body);
                    handler
                })
                .collect(),
            span,
        },
        CoreExpr::MemberAccess { object, member, span } => {
            CoreExpr::MemberAccess { object: Box::new(f(*object)), member, span }
        }
        CoreExpr::TupleField { object, index, span } => {
            CoreExpr::TupleField { object: Box::new(f(*object)), index, span }
        }
        CoreExpr::TyLam { vars, expr, span } => {
            CoreExpr::TyLam { vars, expr: Box::new(f(*expr)), span }
        }
        CoreExpr::TyApp { expr, tys, span } => {
            CoreExpr::TyApp { expr: Box::new(f(*expr)), tys, span }
        }
        CoreExpr::Typed { expr, ty, span } => {
            CoreExpr::Typed { expr: Box::new(f(*expr)), ty, span }
        }
        atom @ (CoreExpr::Var { .. } | CoreExpr::Lit(..)) => atom,
    }
}

// ── Analysis helpers ──────────────────────────────────────────────────────────

/// Returns true when `expr` is trivially pure — only literals and variables.
/// Used by `inline_trivial_lets` which must not duplicate non-trivial computation.
pub(super) fn is_trivially_pure(expr: &CoreExpr) -> bool {
    matches!(expr.untyped(), CoreExpr::Lit(_, _) | CoreExpr::Var { .. })
}

/// Returns true when `expr` is guaranteed pure (no effects, no calls, cannot fail).
/// Uses primop-level classification: typed arithmetic on proven types is pure,
/// generic arithmetic that may fail on type mismatches is not.
/// Used by passes that speculate — beta, case-of-case, specialize, inliner's
/// multi-use copy rule — where "is this safe to duplicate or reorder?" needs
/// the strict answer.
pub(super) fn is_pure(expr: &CoreExpr) -> bool {
    match expr.untyped() {
        CoreExpr::Var { .. } | CoreExpr::Lit(_, _) => true,
        CoreExpr::Lam { .. } => true,
        CoreExpr::Con { fields, .. } => fields.iter().all(is_pure),
        CoreExpr::PrimOp { op, args, .. } => is_primop_pure(op) && args.iter().all(is_pure),
        _ => false, // App, Let, LetRec, Case, Perform, Handle, Return
    }
}

/// Proposal 0161 Phase 3: three-level effect classification derived from the
/// effect-label registry. Drives the "is it safe to discard a dead binding?"
/// question for `dead_let` and `inliner`'s dead-let rule, where the correct
/// predicate is `!= HasEffect` rather than `== Pure`:
///
/// - `Pure`:      no effects, cannot fail. Speculation-safe. Equivalent to `is_pure`.
/// - `CanFail`:   no observable effect, but may trap (div-by-zero, OOB,
///   unwrap failure, generic arithmetic mismatch, etc.).
///   Safe to *discard* in dead-code elimination (the failure was
///   never observed), but not safe to *speculate* (duplicating the
///   op could turn a run-once trap into multiple traps).
/// - `HasEffect`: observable side effect (I/O, stdout, time, intentional panic),
///   or a primitive not known to have none. Must not be dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PrimOpEffectClass {
    Pure,
    CanFail,
    HasEffect,
}

pub(super) fn primop_effect_class(op: &CorePrimOp) -> PrimOpEffectClass {
    // Consult the fine-grained effect registry: any label other than the
    // failure labels (`Div`) is observable. `Panic` is observable (intentional
    // crash that must not be discarded). Pure primops return None from the
    // registry AND pass the narrow `is_primop_pure` gate.
    match crate::syntax::builtin_effects::primop_fine_effect_label(*op) {
        Some(crate::syntax::builtin_effects::DIV) => PrimOpEffectClass::CanFail,
        Some(_) => PrimOpEffectClass::HasEffect,
        None if is_primop_pure(op) => PrimOpEffectClass::Pure,
        None if only_computes(*op) => PrimOpEffectClass::CanFail,
        None => PrimOpEffectClass::HasEffect,
    }
}

/// Whether all an unlabelled primitive can do besides giving its result is
/// fail.
// @KI-410: a missing label doesn't say that. `assert_throws` has none, nor do
// the task and channel primitives. One left off this list is only kept.
fn only_computes(op: CorePrimOp) -> bool {
    use CorePrimOp::*;
    matches!(
        op,
        Add | Sub
            | Mul
            | Abs
            | Min
            | Max
            | Neg
            | Lt
            | Le
            | Gt
            | Ge
            | CmpEq
            | CmpNe
            | BitAnd
            | BitOr
            | BitXor
            | BitShl
            | BitShr
            | FSqrt
            | FSin
            | FCos
            | FExp
            | FLog
            | FFloor
            | FCeil
            | FRound
            | FTan
            | FAsin
            | FAcos
            | FAtan
            | FSinh
            | FCosh
            | FTanh
            | FTruncate
            | StringLength
            | StringConcat
            | StringSlice
            | ToString
            | Split
            | Trim
            | Upper
            | Lower
            | Replace
            | Substring
            | ParseInt
            | Len
            | ArrayLen
            | ArrayGet
            | ArrayGetOr
            | ArraySet
            | ArrayPush
            | ArrayConcat
            | ArraySlice
            | HamtGet
            | HamtSet
            | HamtDelete
            | HamtKeys
            | HamtValues
            | HamtMerge
            | HamtSize
            | HamtContains
            | TypeOf
            | IsInt
            | IsFloat
            | IsString
            | IsBool
            | IsArray
            | IsNone
            | IsSome
            | IsList
            | IsMap
            | Unwrap
            | Sha256
            | JsonParse
            | JsonStringify
    )
}

/// Returns true when `expr` is safe to drop as dead code: it has no observable
/// side effect. A `CanFail` expression is safe to drop because its failure was
/// never observed (it's on a dead binding). This is strictly weaker than
/// `is_pure`, which additionally guarantees the expression cannot trap.
pub(super) fn can_discard(expr: &CoreExpr) -> bool {
    match expr.untyped() {
        CoreExpr::Var { .. } | CoreExpr::Lit(_, _) => true,
        CoreExpr::Lam { .. } => true,
        CoreExpr::Con { fields, .. } => fields.iter().all(can_discard),
        CoreExpr::PrimOp { op, args, .. } => {
            primop_effect_class(op) != PrimOpEffectClass::HasEffect && args.iter().all(can_discard)
        }
        CoreExpr::App { func, args, .. } => {
            call_does_nothing(func, args.len()) && args.iter().all(can_discard)
        }
        _ => false, // Let, LetRec, Case, Perform, Handle, Return
    }
}

/// Classify whether a primitive operation can fail at runtime.
pub(crate) fn is_primop_pure(op: &CorePrimOp) -> bool {
    match op {
        // Typed arithmetic on proven types — can't type-mismatch
        CorePrimOp::IAdd
        | CorePrimOp::ISub
        | CorePrimOp::IMul
        | CorePrimOp::FAdd
        | CorePrimOp::FSub
        | CorePrimOp::FMul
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
        | CorePrimOp::FCmpGe => true,
        // Boolean/equality — can't fail
        CorePrimOp::And | CorePrimOp::Or | CorePrimOp::Not | CorePrimOp::Eq | CorePrimOp::NEq => {
            true
        }
        // Safe arithmetic (Proposal 0135) — total, always returns Option
        CorePrimOp::SafeDiv | CorePrimOp::SafeMod => true,
        // Int boxing only changes how an Int is held.
        CorePrimOp::BoxInt | CorePrimOp::UnboxInt | CorePrimOp::UnboxIntMove => true,
        CorePrimOp::BoxFloat | CorePrimOp::UnboxFloat | CorePrimOp::UnboxFloatMove => true,
        CorePrimOp::FNeg => true,
        // Constructors — always pure
        CorePrimOp::MakeList
        | CorePrimOp::MakeArray
        | CorePrimOp::MakeTuple
        | CorePrimOp::MakeHash
        | CorePrimOp::Concat
        | CorePrimOp::Interpolate => true,
        // Division — may fail (division by zero)
        CorePrimOp::Div
        | CorePrimOp::IDiv
        | CorePrimOp::FDiv
        | CorePrimOp::Mod
        | CorePrimOp::IMod => false,
        // Generic arithmetic — may fail (type mismatch under gradual typing)
        CorePrimOp::Add
        | CorePrimOp::Sub
        | CorePrimOp::Mul
        | CorePrimOp::Abs
        | CorePrimOp::BitAnd
        | CorePrimOp::BitOr
        | CorePrimOp::BitXor
        | CorePrimOp::BitShl
        | CorePrimOp::BitShr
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
        | CorePrimOp::Min
        | CorePrimOp::Max => false,
        // Comparisons — may fail on incomparable types
        CorePrimOp::Lt | CorePrimOp::Le | CorePrimOp::Gt | CorePrimOp::Ge => false,
        // Negation — may fail (wrong type)
        CorePrimOp::Neg => false,
        // Access ops — may fail (out of bounds, missing key)
        CorePrimOp::Index => false,
        // Promoted primops — most are impure (I/O, side effects) or may fail.
        // Pure type-inspection primops could be true, but conservatively false.
        CorePrimOp::Print
        | CorePrimOp::Println
        | CorePrimOp::DebugTrace
        | CorePrimOp::ReadFile
        | CorePrimOp::TryReadFile
        | CorePrimOp::FsExists
        | CorePrimOp::FsIsDir
        | CorePrimOp::FsIsFile
        | CorePrimOp::FsCreateDirAll
        | CorePrimOp::FsRemoveFile
        | CorePrimOp::FsRemoveDirAll
        | CorePrimOp::FsWriteFile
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
        | CorePrimOp::WriteFile
        | CorePrimOp::ReadStdin
        | CorePrimOp::ReadLines
        | CorePrimOp::StringLength
        | CorePrimOp::StringConcat
        | CorePrimOp::StringSlice
        | CorePrimOp::ToString
        | CorePrimOp::Split
        | CorePrimOp::Trim
        | CorePrimOp::Upper
        | CorePrimOp::Lower
        | CorePrimOp::Replace
        | CorePrimOp::Substring
        | CorePrimOp::ArrayLen
        | CorePrimOp::ArrayGet
        | CorePrimOp::ArrayGetOr
        | CorePrimOp::ArraySet
        | CorePrimOp::ArrayPush
        | CorePrimOp::ArrayConcat
        | CorePrimOp::ArraySlice
        | CorePrimOp::HamtGet
        | CorePrimOp::HamtSet
        | CorePrimOp::HamtDelete
        | CorePrimOp::HamtKeys
        | CorePrimOp::HamtValues
        | CorePrimOp::HamtMerge
        | CorePrimOp::HamtSize
        | CorePrimOp::HamtContains
        | CorePrimOp::TypeOf
        | CorePrimOp::IsInt
        | CorePrimOp::IsFloat
        | CorePrimOp::IsString
        | CorePrimOp::IsBool
        | CorePrimOp::IsArray
        | CorePrimOp::IsNone
        | CorePrimOp::IsSome
        | CorePrimOp::IsList
        | CorePrimOp::IsMap
        | CorePrimOp::Panic
        | CorePrimOp::Unwrap
        | CorePrimOp::ClockNow
        | CorePrimOp::Time
        | CorePrimOp::ParseInt
        | CorePrimOp::Len
        | CorePrimOp::CmpEq
        | CorePrimOp::CmpNe
        | CorePrimOp::Try
        | CorePrimOp::AssertThrows
        | CorePrimOp::TaskSpawn
        | CorePrimOp::TaskSpawnMove
        | CorePrimOp::TaskSpawnScoped
        | CorePrimOp::TaskSpawnScopedMove
        | CorePrimOp::TaskBlockingJoin
        | CorePrimOp::TaskCancel
        // Fiber primops (proposal 0174 Phase 1b) — not higher-order promoted
        | CorePrimOp::FiberSuspend
        | CorePrimOp::FiberFork
        | CorePrimOp::FiberGetContext
        | CorePrimOp::FiberFail
        | CorePrimOp::TaskAwait
        | CorePrimOp::FiberRunAsync
        | CorePrimOp::FiberYieldNow
        | CorePrimOp::FiberSleep
        | CorePrimOp::TcpConnect
        | CorePrimOp::TcpRead
        | CorePrimOp::TcpWriteAll
        | CorePrimOp::TcpClose
        | CorePrimOp::TcpListen
        | CorePrimOp::TcpAccept
        | CorePrimOp::FiberBoth
        | CorePrimOp::FiberRace
        | CorePrimOp::FiberTimeout
        | CorePrimOp::FiberNewScope
        | CorePrimOp::FiberForkScoped
        | CorePrimOp::FiberCancelScope
        | CorePrimOp::FiberCheckCancelled
        | CorePrimOp::FiberCurrentWorkerCount
        | CorePrimOp::FiberRunAsyncWith
        | CorePrimOp::FiberFirstOf
        | CorePrimOp::FiberTry
        | CorePrimOp::ChanMake
        | CorePrimOp::ChanSend
        | CorePrimOp::ChanSendMove
        | CorePrimOp::ChanRecv
        | CorePrimOp::ChanTrySend
        | CorePrimOp::ChanTrySendMove
        | CorePrimOp::ChanTryRecv
        | CorePrimOp::ChanClose
        | CorePrimOp::ChanLen
        | CorePrimOp::ChanCap
        | CorePrimOp::ChanIsClosed
        | CorePrimOp::EventRecv
        | CorePrimOp::EventSend
        | CorePrimOp::EventSendMove
        | CorePrimOp::EventAfter
        | CorePrimOp::EventAlways
        | CorePrimOp::EventNever
        | CorePrimOp::EventChoose
        | CorePrimOp::EventWrap
        | CorePrimOp::EventPoll
        | CorePrimOp::EventSync
        | CorePrimOp::EventWait
        | CorePrimOp::HttpServeConfig
        | CorePrimOp::HttpShutdown
        | CorePrimOp::HttpShutdownNow
        | CorePrimOp::HttpParseRequest
        | CorePrimOp::HttpWriteResponse
        | CorePrimOp::HttpRegisterConnection
        | CorePrimOp::HttpUnregisterConnection
        | CorePrimOp::HttpActiveConnectionCount
        | CorePrimOp::HttpIsShuttingDown
        | CorePrimOp::HttpServerStopped
        | CorePrimOp::HttpIsServerStopped
        | CorePrimOp::HttpParseUrl
        | CorePrimOp::HttpWriteRequest
        | CorePrimOp::HttpParseResponse
        | CorePrimOp::JsonParse
        | CorePrimOp::JsonStringify
        | CorePrimOp::HttpWriteChunkedHead
        | CorePrimOp::HttpWriteChunk
        | CorePrimOp::HttpWriteChunkedEnd => false,
        // Effect handler ops — not higher-order promoted
        CorePrimOp::EvvGet
        | CorePrimOp::EvvSet
        | CorePrimOp::FreshMarker
        | CorePrimOp::EvvInsert
        | CorePrimOp::YieldTo
        | CorePrimOp::YieldExtend
        | CorePrimOp::YieldPrompt
        | CorePrimOp::IsYielding
        | CorePrimOp::PerformDirect
        | CorePrimOp::InPlaceSetState => false,
    }
}

/// Returns true when `var` appears free in `expr`.
pub(super) fn appears_free(var: CoreBinderId, expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Var { var: ref_var, .. } => ref_var.binder == Some(var),
        CoreExpr::Lit(_, _) => false,
        CoreExpr::Lam { params, body, .. } => {
            !params.iter().any(|p| p.id == var) && appears_free(var, body)
        }
        CoreExpr::App { func, args, .. } => {
            appears_free(var, func) || args.iter().any(|a| appears_free(var, a))
        }
        CoreExpr::Let { var: binding, rhs, body, .. } => {
            appears_free(var, rhs) || (binding.id != var && appears_free(var, body))
        }
        CoreExpr::LetRec { var: binding, rhs, body, .. } => {
            binding.id != var && (appears_free(var, rhs) || appears_free(var, body))
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            !bindings.iter().any(|(b, _)| b.id == var)
                && (bindings.iter().any(|(_, rhs)| appears_free(var, rhs))
                    || appears_free(var, body))
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            appears_free(var, scrutinee)
                || alts.iter().any(|alt| {
                    !pat_binds(&alt.pat, var)
                        && (alt.guard.as_ref().is_some_and(|g| appears_free(var, g))
                            || appears_free(var, &alt.rhs))
                })
        }
        CoreExpr::Con { fields, .. } => fields.iter().any(|f| appears_free(var, f)),
        CoreExpr::PrimOp { args, .. } => args.iter().any(|a| appears_free(var, a)),
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => appears_free(var, value),
        CoreExpr::Perform { args, .. } => args.iter().any(|a| appears_free(var, a)),
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            parameter.as_ref().is_some_and(|p| appears_free(var, p))
                || appears_free(var, body)
                || handlers.iter().any(|h| {
                    h.resume.id != var
                        && !h.params.iter().any(|p| p.id == var)
                        && h.state.is_none_or(|state| state.id != var)
                        && appears_free(var, &h.body)
                })
        }
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            appears_free(var, object)
        }
    }
}

/// Count the number of nodes in a `CoreExpr` (for size-based guards). A type
/// node counts for nothing, since no code runs for it.
pub(crate) fn expr_size(expr: &CoreExpr) -> usize {
    match expr {
        CoreExpr::Var { .. } | CoreExpr::Lit(_, _) => 1,
        CoreExpr::Lam { body, .. } => 1 + expr_size(body),
        CoreExpr::App { func, args, .. } => {
            1 + expr_size(func) + args.iter().map(expr_size).sum::<usize>()
        }
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
            1 + expr_size(rhs) + expr_size(body)
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            1 + bindings.iter().map(|(_, rhs)| expr_size(rhs)).sum::<usize>() + expr_size(body)
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            1 + expr_size(scrutinee)
                + alts
                    .iter()
                    .map(|a| expr_size(&a.rhs) + a.guard.as_ref().map_or(0, expr_size))
                    .sum::<usize>()
        }
        CoreExpr::Con { fields, .. } => 1 + fields.iter().map(expr_size).sum::<usize>(),
        CoreExpr::PrimOp { args, .. } => 1 + args.iter().map(expr_size).sum::<usize>(),
        CoreExpr::Return { value, .. } => 1 + expr_size(value),
        CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => expr_size(value),
        CoreExpr::Perform { args, .. } => 1 + args.iter().map(expr_size).sum::<usize>(),
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            1 + expr_size(body)
                + parameter.as_ref().map_or(0, |p| expr_size(p))
                + handlers.iter().map(|h| expr_size(&h.body)).sum::<usize>()
        }
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            1 + expr_size(object)
        }
    }
}

/// Returns true when pattern `pat` introduces a binding for `var`.
pub(super) fn pat_binds(pat: &CorePat, var: CoreBinderId) -> bool {
    match pat {
        CorePat::Var(binder) => binder.id == var,
        CorePat::Con { fields, .. } => fields.iter().any(|f| pat_binds(f, var)),
        CorePat::Tuple(fields) => fields.iter().any(|f| pat_binds(f, var)),
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => false,
    }
}
