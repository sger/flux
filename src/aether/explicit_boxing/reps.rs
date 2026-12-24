//! What `explicit_boxing` and its checker agree on: which words are raw, of
//! which kind, and which positions take them.

use std::collections::{HashMap, HashSet};

use crate::core::{
    CoreAlt, CoreBinder, CoreBinderId, CoreExpr, CoreLit, CorePat, CorePrimOp, CoreProgram,
    CoreTag, RawKind,
};
use crate::syntax::Identifier;

/// How a value is held: a raw Int or Float, or the uniform word every other
/// position takes. Bool and Unit binders count as uniform here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rep {
    Raw(RawKind),
    Uniform,
}

impl Rep {
    /// A position that takes `kind` raw, or the uniform word.
    pub(crate) fn of(kind: Option<RawKind>) -> Rep {
        kind.map_or(Rep::Uniform, Rep::Raw)
    }
}

/// How many trailing fields of each constructor a native cell stores as
/// raw Floats (proposal 0210 S2), by name. Empty for the VM.
pub(crate) type ConstructorRaw = HashMap<Identifier, u8>;

/// What field `index` of a constructor of `count` fields takes, the last
/// `raw` of them raw Floats.
pub(crate) fn field_rep(raw: u8, count: usize, index: usize) -> Rep {
    if index + usize::from(raw) >= count { Rep::Raw(RawKind::Float) } else { Rep::Uniform }
}

/// How many raw Float fields a cell of `tag` has. A built-in constructor's
/// fields are typed by a parameter, so it has none.
pub(crate) fn tag_raw(table: &ConstructorRaw, tag: &CoreTag) -> u8 {
    match tag {
        CoreTag::Named(name) => table.get(name).copied().unwrap_or(0),
        _ => 0,
    }
}

/// The same for the constructor a call of `func` builds: LIR builds a cell
/// for a call of a constructor's name, which has no binder.
pub(crate) fn call_raw(table: &ConstructorRaw, func: &CoreExpr) -> u8 {
    match func {
        CoreExpr::Var { var, .. } if var.binder.is_none() => {
            table.get(&var.name).copied().unwrap_or(0)
        }
        _ => 0,
    }
}

/// The raw words `op` takes, if it takes any.
pub(crate) fn takes(op: CorePrimOp) -> Option<RawKind> {
    use CorePrimOp::*;
    match op {
        IAdd | ISub | IMul | IDiv | IMod | ICmpEq | ICmpNe | ICmpLt | ICmpLe | ICmpGt | ICmpGe
        | BitAnd | BitOr | BitXor | BitShl | BitShr | BoxInt => Some(RawKind::Int),
        FAdd | FSub | FMul | FDiv | FCmpEq | FCmpNe | FCmpLt | FCmpLe | FCmpGt | FCmpGe | FNeg
        | FSqrt | FSin | FCos | FTan | FExp | FLog | FFloor | FCeil | FRound | FAsin | FAcos
        | FAtan | FSinh | FCosh | FTanh | FTruncate | BoxFloat => Some(RawKind::Float),
        _ => None,
    }
}

/// The raw word `op` gives, if it gives one.
pub(crate) fn gives(op: CorePrimOp) -> Option<RawKind> {
    use CorePrimOp::*;
    match op {
        IAdd | ISub | IMul | IDiv | IMod | BitAnd | BitOr | BitXor | BitShl | BitShr | UnboxInt
        | UnboxIntMove => Some(RawKind::Int),
        FAdd | FSub | FMul | FDiv | FNeg | FSqrt | FSin | FCos | FTan | FExp | FLog | FFloor
        | FCeil | FRound | FAsin | FAcos | FAtan | FSinh | FCosh | FTanh | FTruncate
        | UnboxFloat | UnboxFloatMove => Some(RawKind::Float),
        _ => None,
    }
}

/// Whether `op` unboxes: its argument is a uniform variable, never a literal.
pub(crate) fn unboxes(op: CorePrimOp) -> bool {
    use CorePrimOp::*;
    matches!(op, UnboxInt | UnboxIntMove | UnboxFloat | UnboxFloatMove)
}

/// Whether `op` boxes a raw word, giving a fresh uniform one.
pub(crate) fn boxes(op: CorePrimOp) -> bool {
    matches!(op, CorePrimOp::BoxInt | CorePrimOp::BoxFloat)
}

/// The kind of raw word a literal is, if it can be one.
pub(crate) fn lit_kind(lit: &CoreLit) -> Option<RawKind> {
    match lit {
        CoreLit::Int(_) => Some(RawKind::Int),
        CoreLit::Float(_) => Some(RawKind::Float),
        _ => None,
    }
}

/// The typed operation a generic operator stands for when its `arity`
/// arguments are all raw words of `kind`.
pub(crate) fn typed_op(op: CorePrimOp, kind: RawKind, arity: usize) -> Option<CorePrimOp> {
    match kind {
        RawKind::Int if arity == 2 => int_op(op),
        RawKind::Float => float_op(op, arity),
        RawKind::Int => None,
    }
}

/// The Int operation a generic operator stands for when both of its
/// arguments are Ints.
fn int_op(op: CorePrimOp) -> Option<CorePrimOp> {
    use CorePrimOp::*;
    Some(match op {
        Add => IAdd,
        Sub => ISub,
        Mul => IMul,
        Div => IDiv,
        Mod => IMod,
        Eq => ICmpEq,
        NEq => ICmpNe,
        Lt => ICmpLt,
        Le => ICmpLe,
        Gt => ICmpGt,
        Ge => ICmpGe,
        _ => return None,
    })
}

/// The Float operation a generic operator stands for when its arguments are
/// Floats: lowering already types the binary ones HM proves Float, but `Neg`
/// is always generic.
fn float_op(op: CorePrimOp, arity: usize) -> Option<CorePrimOp> {
    use CorePrimOp::*;
    Some(match (op, arity) {
        (Neg, 1) => FNeg,
        (Add, 2) => FAdd,
        (Sub, 2) => FSub,
        (Mul, 2) => FMul,
        (Div, 2) => FDiv,
        (Eq, 2) => FCmpEq,
        (NEq, 2) => FCmpNe,
        (Lt, 2) => FCmpLt,
        (Le, 2) => FCmpLe,
        (Gt, 2) => FCmpGt,
        (Ge, 2) => FCmpGe,
        _ => return None,
    })
}

/// The kind of literal a `Case` matches its scrutinee against, if any.
pub(crate) fn literal_kind(alts: &[CoreAlt]) -> Option<RawKind> {
    alts.iter().find_map(|alt| match &alt.pat {
        CorePat::Lit(lit) => lit_kind(lit),
        _ => None,
    })
}

/// Whether a `Case` reads its scrutinee as a heap object: a constructor,
/// tuple or list pattern needs the uniform word.
pub(crate) fn matches_structure(alts: &[CoreAlt]) -> bool {
    alts.iter()
        .any(|alt| matches!(alt.pat, CorePat::Con { .. } | CorePat::Tuple(_) | CorePat::EmptyList))
}

/// The local variables `expr` reads but does not bind. Binder ids are unique
/// in a program, so a variable is free when no binder inside `expr` has its id.
pub(crate) fn free_locals(expr: &CoreExpr) -> HashSet<CoreBinderId> {
    let mut read = HashSet::new();
    let mut bound = HashSet::new();
    walk(expr, &mut |node| match node {
        Node::Read(id) => {
            read.insert(id);
        }
        Node::Bind(binder) => {
            bound.insert(binder.id);
        }
    });
    read.retain(|id| !bound.contains(id));
    read
}

/// One past the largest binder id anywhere in `program`, including handler
/// state binders and binders inside a handler's parameter expression.
pub(crate) fn next_binder_id(program: &CoreProgram) -> u32 {
    let mut max = 0;
    for def in &program.defs {
        max = max.max(def.binder.id.0);
        walk(&def.expr, &mut |node| {
            if let Node::Bind(binder) = node {
                max = max.max(binder.id.0);
            }
        });
    }
    max + 1
}

pub(crate) enum Node {
    Read(CoreBinderId),
    Bind(CoreBinder),
}

/// Visits every variable read and every binder in `expr`.
pub(crate) fn walk(expr: &CoreExpr, visit: &mut impl FnMut(Node)) {
    match expr {
        CoreExpr::Var { var, .. } => {
            if let Some(id) = var.binder {
                visit(Node::Read(id));
            }
        }
        CoreExpr::Lit(..) => {}
        CoreExpr::Lam { params, body, .. } => {
            for param in params {
                visit(Node::Bind(*param));
            }
            walk(body, visit);
        }
        CoreExpr::App { func, args, .. } => {
            walk(func, visit);
            for arg in args {
                walk(arg, visit);
            }
        }
        CoreExpr::Let { var, rhs, body, .. } | CoreExpr::LetRec { var, rhs, body, .. } => {
            visit(Node::Bind(*var));
            walk(rhs, visit);
            walk(body, visit);
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            for (binder, rhs) in bindings {
                visit(Node::Bind(*binder));
                walk(rhs, visit);
            }
            walk(body, visit);
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            walk(scrutinee, visit);
            for alt in alts {
                walk_pat(&alt.pat, visit);
                if let Some(guard) = &alt.guard {
                    walk(guard, visit);
                }
                walk(&alt.rhs, visit);
            }
        }
        CoreExpr::Con { fields: args, .. }
        | CoreExpr::PrimOp { args, .. }
        | CoreExpr::Perform { args, .. } => {
            for arg in args {
                walk(arg, visit);
            }
        }
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            walk(object, visit);
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => walk(value, visit),
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            walk(body, visit);
            if let Some(parameter) = parameter {
                walk(parameter, visit);
            }
            for handler in handlers {
                for param in &handler.params {
                    visit(Node::Bind(*param));
                }
                if let Some(state) = &handler.state {
                    visit(Node::Bind(*state));
                }
                visit(Node::Bind(handler.resume));
                walk(&handler.body, visit);
            }
        }
    }
}

/// Visits every binder in `expr`, mutably.
pub(crate) fn binders_mut(expr: &mut CoreExpr, visit: &mut impl FnMut(&mut CoreBinder)) {
    match expr {
        CoreExpr::Var { .. } | CoreExpr::Lit(..) => {}
        CoreExpr::Lam { params, body, .. } => {
            params.iter_mut().for_each(&mut *visit);
            binders_mut(body, visit);
        }
        CoreExpr::App { func, args, .. } => {
            binders_mut(func, visit);
            args.iter_mut().for_each(|arg| binders_mut(arg, visit));
        }
        CoreExpr::Let { var, rhs, body, .. } | CoreExpr::LetRec { var, rhs, body, .. } => {
            visit(var);
            binders_mut(rhs, visit);
            binders_mut(body, visit);
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            for (binder, rhs) in bindings {
                visit(binder);
                binders_mut(rhs, visit);
            }
            binders_mut(body, visit);
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            binders_mut(scrutinee, visit);
            for alt in alts {
                pat_binders_mut(&mut alt.pat, visit);
                if let Some(guard) = &mut alt.guard {
                    binders_mut(guard, visit);
                }
                binders_mut(&mut alt.rhs, visit);
            }
        }
        CoreExpr::Con { fields: args, .. }
        | CoreExpr::PrimOp { args, .. }
        | CoreExpr::Perform { args, .. } => {
            args.iter_mut().for_each(|arg| binders_mut(arg, visit));
        }
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            binders_mut(object, visit);
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => binders_mut(value, visit),
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            binders_mut(body, visit);
            if let Some(parameter) = parameter {
                binders_mut(parameter, visit);
            }
            for handler in handlers {
                handler.params.iter_mut().for_each(&mut *visit);
                if let Some(state) = &mut handler.state {
                    visit(state);
                }
                visit(&mut handler.resume);
                binders_mut(&mut handler.body, visit);
            }
        }
    }
}

fn pat_binders_mut(pat: &mut CorePat, visit: &mut impl FnMut(&mut CoreBinder)) {
    match pat {
        CorePat::Var(binder) => visit(binder),
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            fields.iter_mut().for_each(|field| pat_binders_mut(field, visit));
        }
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
    }
}

pub(crate) fn walk_pat(pat: &CorePat, visit: &mut impl FnMut(Node)) {
    match pat {
        CorePat::Var(binder) => visit(Node::Bind(*binder)),
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            for field in fields {
                walk_pat(field, visit);
            }
        }
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
    }
}
