//! Which functions do nothing but give a result, so that a call whose result
//! nothing uses can be dropped.
//!
//! Worked out from the functions' bodies, not their declared effects, which
//! leave out `Panic` and which an `intrinsic fn` need not list. A function
//! that may not stop counts as doing nothing, so this never allows a call to
//! be copied or moved.
//!
//! The passes walk with plain `fn` pointers, so the functions of the program
//! being simplified are this thread's, as the binders in [`super::keep`] are.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use super::helpers::{PrimOpEffectClass, in_frame, primop_effect_class};
use crate::core::{CoreBinder, CoreBinderId, CoreExpr, CoreProgram};
use crate::syntax::Identifier;

/// Functions, with how many parameters each takes. With fewer arguments a
/// call does something else, and with more it calls the result too.
type Arities = HashMap<CoreBinderId, usize>;

thread_local! {
    static DO_NOTHING: RefCell<Arities> = RefCell::new(Arities::new());
}

/// While this is held, [`call_does_nothing`] knows the functions of a program.
pub(super) struct Known(());

impl Drop for Known {
    fn drop(&mut self) {
        DO_NOTHING.with(|known| known.borrow_mut().clear());
    }
}

/// Finds the functions of `program` that do nothing. Simplifying one leaves it
/// so, which is why this holds for a whole round.
pub(super) fn know_functions_of(program: &CoreProgram) -> Known {
    DO_NOTHING.with(|known| *known.borrow_mut() = functions_that_do_nothing(program));
    Known(())
}

/// Whether calling `func` with `args` arguments only gives a result.
pub(super) fn call_does_nothing(func: &CoreExpr, args: usize) -> bool {
    callee(func).is_some_and(|id| DO_NOTHING.with(|known| known.borrow().get(&id) == Some(&args)))
}

fn callee(func: &CoreExpr) -> Option<CoreBinderId> {
    match func.untyped() {
        CoreExpr::Var { var, .. } => var.binder,
        _ => None,
    }
}

/// The largest set whose functions call only each other, so that recursive
/// ones are in it.
fn functions_that_do_nothing(program: &CoreProgram) -> Arities {
    let mut uses: HashMap<Identifier, usize> = HashMap::new();
    for def in &program.defs {
        *uses.entry(def.name).or_default() += 1;
    }

    let mut arities = Arities::new();
    let mut calls: HashMap<CoreBinderId, HashSet<(CoreBinderId, usize)>> = HashMap::new();
    for def in &program.defs {
        // With several modules in one program, a call can carry the binder of
        // another function of its name.
        if uses[&def.name] > 1 {
            continue;
        }
        let body = Body::default();
        if body.function_may_act(&def.binder, &def.expr) {
            continue;
        }
        let Body { functions, calls: made } = body;
        let own = functions.into_inner();
        let Some(&arity) = own.get(&def.binder.id) else { continue };
        let others = made.into_inner().into_iter().filter(|(id, args)| own.get(id) != Some(args));
        arities.insert(def.binder.id, arity);
        calls.insert(def.binder.id, others.collect());
    }

    loop {
        let before = arities.len();
        calls.retain(|id, calls| {
            let stays = calls.iter().all(|(callee, args)| arities.get(callee) == Some(args));
            if !stays {
                arities.remove(id);
            }
            stays
        });
        if arities.len() == before {
            return arities;
        }
    }
}

/// What looking through one definition's body found.
#[derive(Default)]
struct Body {
    /// The definition, and the functions its body binds.
    functions: RefCell<Arities>,
    calls: RefCell<HashSet<(CoreBinderId, usize)>>,
}

impl Body {
    /// Whether the function `value`, bound to `binder`, may do something apart
    /// from the calls noted. A value that isn't a function is not one to call,
    /// so it isn't noted as one.
    fn function_may_act(&self, binder: &CoreBinder, value: &CoreExpr) -> bool {
        let CoreExpr::Lam { params, body, .. } = value.untyped() else { return false };
        self.functions.borrow_mut().insert(binder.id, params.len());
        in_frame(body, &|expr| self.may_act(expr))
    }

    fn may_act(&self, expr: &CoreExpr) -> bool {
        match expr {
            CoreExpr::Perform { .. } | CoreExpr::Handle { .. } => true,
            CoreExpr::PrimOp { op, .. } => primop_effect_class(op) == PrimOpEffectClass::HasEffect,
            CoreExpr::App { func, args, .. } => match callee(func) {
                Some(id) => {
                    self.calls.borrow_mut().insert((id, args.len()));
                    false
                }
                None => true,
            },
            CoreExpr::Let { var, rhs, .. } | CoreExpr::LetRec { var, rhs, .. } => {
                self.function_may_act(var, rhs)
            }
            CoreExpr::LetRecGroup { bindings, .. } => {
                bindings.iter().any(|(var, rhs)| self.function_may_act(var, rhs))
            }
            _ => false,
        }
    }
}
