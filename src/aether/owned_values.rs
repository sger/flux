//! Gives a function that borrows a parameter a wrapper to use as a value.
//!
//! A call through a closure doesn't know what it calls, so it hands its arguments
//! over, and a function that only borrows one would never release it. The wrapper
//! owns every parameter and makes the known call, so planning it places the
//! releases, also after a call that was suspended and resumed. Koka wraps such a
//! function where it is used; a dictionary is built again at each use, so here
//! every use in a module shares one wrapper.

use std::collections::{HashMap, HashSet};

use crate::core::{
    CoreBinder, CoreBinderId, CoreDef, CoreExpr, CorePrimOp, CoreProgram, CoreVarRef, FluxRep,
    RawKind,
};
use crate::diagnostics::position::Span;
use crate::syntax::{Identifier, interner::Interner, symbol::Symbol};

use super::{
    borrow_infer::{BorrowMode, BorrowProvenance, BorrowRegistry, BorrowSignature},
    explicit_boxing::reps::{Node, next_binder_id, walk},
    workers::{WorkerMap, worker_call},
};

/// Names of the binders this pass makes, after explicit boxing's 8_000_000.
const SYNTHETIC_NAMES: u32 = 9_000_000;

/// `$` can't appear in a source name.
const SUFFIX: &str = "$value";

/// The function a wrapper is for, from its name; `None` for any other function.
pub fn wrapped_function(name: &str) -> Option<&str> {
    Some(name.split_once(SUFFIX)?.0)
}

/// A function as a value names it: `length`, or `Array.length`.
type FunctionName = (Option<Identifier>, Identifier);

/// The name each function used as a value in a program has for its wrapper.
pub type WrapperNames = HashMap<FunctionName, Identifier>;

/// Interns a name for every wrapper [`wrap_borrowing_values`] may make of `core`.
pub fn intern_names(core: &CoreProgram, interner: &mut Interner) -> WrapperNames {
    let mut names = WrapperNames::new();
    for def in &core.defs {
        let locals = locals(&def.expr);
        used_as_values(&def.expr, &locals, &mut |function| {
            names.entry(function).or_insert_with(|| {
                let text = match function {
                    (Some(module), name) => {
                        format!("{}.{}{SUFFIX}", interner.resolve(module), interner.resolve(name))
                    }
                    (None, name) => format!("{}{SUFFIX}", interner.resolve(name)),
                };
                interner.intern(&text)
            });
        });
    }
    names
}

fn used_as_values(
    expr: &CoreExpr,
    locals: &HashSet<CoreBinderId>,
    found: &mut impl FnMut(FunctionName),
) {
    match expr {
        CoreExpr::App { func, args, .. } => {
            if function_name(func, locals).is_none() {
                used_as_values(func, locals, found);
            }
            args.iter().for_each(|arg| used_as_values(arg, locals, found));
        }
        _ => match function_name(expr, locals) {
            Some(function) => found(function),
            None => {
                expr.children().into_iter().for_each(|child| used_as_values(child, locals, found))
            }
        },
    }
}

/// The name `expr` is, unless it is a local's or a member of one. The registry falls
/// back to a name, and a local may have the name of a function.
fn function_name(expr: &CoreExpr, locals: &HashSet<CoreBinderId>) -> Option<FunctionName> {
    let global = |expr: &CoreExpr| match expr {
        CoreExpr::Var { var, .. } if !var.binder.is_some_and(|id| locals.contains(&id)) => {
            Some(var.name)
        }
        _ => None,
    };
    match expr {
        CoreExpr::MemberAccess { object, member, .. } => Some((Some(global(object)?), *member)),
        _ => Some((None, global(expr)?)),
    }
}

fn locals(expr: &CoreExpr) -> HashSet<CoreBinderId> {
    let mut found = HashSet::new();
    walk(expr, &mut |node| {
        if let Node::Bind(binder) = node {
            found.insert(binder.id);
        }
    });
    found
}

/// Adds the wrappers to `core` and has every value use one. Runs after boxing and
/// borrow inference, so a wrapper makes its own boxes.
///
/// Returns each wrapper of a function of this program, with that function.
// @KI-211: also every argument of a function given as a value, and KI-328's Float.
pub(super) fn wrap_borrowing_values(
    core: &mut CoreProgram,
    registry: &mut BorrowRegistry,
    workers: &WorkerMap,
    names: &WrapperNames,
) -> Vec<(CoreBinderId, CoreBinderId)> {
    let mut wrapper = Wrapper {
        registry,
        workers,
        names,
        next_id: next_binder_id(core),
        locals: HashSet::new(),
        made: HashMap::new(),
        defs: Vec::new(),
    };
    for def in &mut core.defs {
        wrapper.locals = locals(&def.expr);
        wrapper.value(&mut def.expr);
    }
    let Wrapper { made, mut defs, .. } = wrapper;
    core.defs.append(&mut defs);
    made.into_iter().filter_map(|((_, callee), wrapper)| Some((wrapper.binder?, callee?))).collect()
}

struct Wrapper<'a> {
    registry: &'a mut BorrowRegistry,
    workers: &'a WorkerMap,
    names: &'a WrapperNames,
    next_id: u32,
    /// The binders of the definition being rewritten.
    locals: HashSet<CoreBinderId>,
    made: HashMap<(FunctionName, Option<CoreBinderId>), CoreVarRef>,
    defs: Vec<CoreDef>,
}

impl Wrapper<'_> {
    /// Rewrites `expr`, whose own value is used.
    fn value(&mut self, expr: &mut CoreExpr) {
        if let CoreExpr::App { func, args, .. } = expr {
            // The call of a function by name knows what it borrows.
            if function_name(func, &self.locals).is_none() {
                self.value(func);
            }
            args.iter_mut().for_each(|arg| self.value(arg));
            return;
        }
        let Some(function) = function_name(expr, &self.locals) else {
            expr.children_mut().into_iter().for_each(|child| self.value(child));
            return;
        };
        if let Some(wrapper) = self.wrapper_of(function, expr) {
            *expr = CoreExpr::Var { var: wrapper, span: expr.span() };
        }
    }

    /// The wrapper of `function`, which `expr` names, if it borrows a parameter.
    fn wrapper_of(&mut self, function: FunctionName, expr: &CoreExpr) -> Option<CoreVarRef> {
        let (callee, binder) = match (function, expr) {
            ((Some(module), name), _) => {
                (self.registry.resolve_member_access_callee(module, name), None)
            }
            (_, CoreExpr::Var { var, .. }) => (self.registry.resolve_var_ref(var), var.binder),
            _ => return None,
        };
        let signature = self.registry.signature_for_callee(callee);
        if !signature.params.contains(&BorrowMode::Borrowed) {
            return None;
        }
        let arity = signature.params.len();
        if let Some(made) = self.made.get(&(function, binder)) {
            return Some(*made);
        }
        let name = *self.names.get(&function)?;
        let mut callee = expr.clone();
        if let CoreExpr::Var { span, .. } | CoreExpr::MemberAccess { span, .. } = &mut callee {
            *span = Span::default();
        }
        let expr = self.wrap(callee, binder, arity);
        let made = CoreBinder::with_rep(self.fresh_id(), name, FluxRep::BoxedRep);
        let signature = BorrowSignature::all(BorrowMode::Owned, arity, BorrowProvenance::Inferred);
        self.registry.by_binder.insert(made.id, signature.clone());
        self.defs.push(CoreDef {
            name,
            binder: made,
            expr,
            is_dict_def: false,
            borrow_signature: Some(signature),
            result_ty: None,
            is_anonymous: false,
            is_recursive: false,
            fip: None,
            span: Span::default(),
        });
        let made = CoreVarRef::resolved(&made);
        self.made.insert((function, binder), made);
        Some(made)
    }

    /// `\a, b -> function(a, b)`, with a worker's raw words unboxed and boxed.
    fn wrap(&mut self, function: CoreExpr, id: Option<CoreBinderId>, arity: usize) -> CoreExpr {
        let span = Span::default();
        let params: Vec<CoreBinder> = (0..arity).map(|_| self.fresh(FluxRep::TaggedRep)).collect();
        let abi = worker_call(self.workers, id, arity).cloned();
        let mut unboxed: Vec<(CoreBinder, CoreExpr)> = Vec::new();
        let args = params
            .iter()
            .enumerate()
            .map(|(index, param)| match abi.as_ref().and_then(|abi| abi.raw_params[index]) {
                Some(kind) => {
                    let raw = self.fresh(kind.rep());
                    unboxed.push((raw, primop(kind.unbox_op(true), read(param))));
                    read(&raw)
                }
                None => read(param),
            })
            .collect();
        let call = CoreExpr::App { func: Box::new(function), args, span };
        let mut body = match abi.and_then(|abi| abi.raw_result) {
            Some(kind) => self.boxed(call, kind),
            None => call,
        };
        for (var, rhs) in unboxed.into_iter().rev() {
            body = CoreExpr::Let { var, rhs: Box::new(rhs), body: Box::new(body), span };
        }
        let param_types = vec![None; params.len()];
        CoreExpr::Lam { params, param_types, result_ty: None, body: Box::new(body), span }
    }

    fn boxed(&mut self, call: CoreExpr, kind: RawKind) -> CoreExpr {
        let raw = self.fresh(kind.rep());
        let body = Box::new(primop(kind.box_op(), read(&raw)));
        CoreExpr::Let { var: raw, rhs: Box::new(call), body, span: Span::default() }
    }

    fn fresh(&mut self, rep: FluxRep) -> CoreBinder {
        let id = self.fresh_id();
        CoreBinder::with_rep(id, Symbol::new(SYNTHETIC_NAMES + id.0), rep)
    }

    fn fresh_id(&mut self) -> CoreBinderId {
        let id = CoreBinderId(self.next_id);
        self.next_id += 1;
        id
    }
}

fn read(binder: &CoreBinder) -> CoreExpr {
    CoreExpr::Var { var: CoreVarRef::resolved(binder), span: Span::default() }
}

fn primop(op: CorePrimOp, arg: CoreExpr) -> CoreExpr {
    CoreExpr::PrimOp { op, args: vec![arg], span: Span::default() }
}
