//! Which functions get a raw worker (proposals 0209 S1 and 0210 S1).
//!
//! A worker takes the Int and Float parameters its body reads raw as raw
//! words, and may return a raw Int or Float. Known calls of exactly its arity in the same program call
//! it; the function's own symbol stays a wrapper in the uniform ABI, for
//! closures, other modules and the runtime. This module only decides: boxing
//! lowers worker calls and bodies from the map, its checker and LIR read the
//! same map, and nothing works the answer out again.

use std::collections::{HashMap, HashSet};

use crate::core::{CoreBinderId, CoreExpr, CoreProgram, RawKind, passes::def_result_rep};
use crate::lir::lower::ImportedNativeSymbol;
use crate::syntax::{Identifier, interner::Interner};

use super::{
    borrow_infer::{BorrowMode, BorrowRegistry},
    explicit_boxing, owned_clone,
};

/// Which of a worker's positions are raw words, and of which kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerAbi {
    pub raw_params: Vec<Option<RawKind>>,
    pub raw_result: Option<RawKind>,
}

/// The imported functions a raw worker may call, each with its arity, by the
/// name a call uses: `Array.get_or`, or `get_or` if the import exposes it.
pub type PureImports = HashMap<String, usize>;

/// The [`PureImports`] among the symbols lowering resolves imports with.
pub fn pure_imports(symbols: &HashMap<String, ImportedNativeSymbol>) -> PureImports {
    symbols
        .iter()
        .filter(|(_, symbol)| {
            symbol.is_pure
                && !symbol.is_value
                && !crate::lir::is_direct_async_extern_symbol(&symbol.symbol)
        })
        .map(|(name, symbol)| (name.clone(), symbol.arity))
        .collect()
}

/// Each worker's raw positions, by the function's binder.
pub type WorkerMap = HashMap<CoreBinderId, WorkerAbi>;

/// The worker a call reaches, if any: its callee is a worker and the call
/// passes exactly the worker's arguments. A partial or an over-application
/// goes through the wrapper, as any closure call does.
pub fn worker_call(
    workers: &WorkerMap,
    callee: Option<CoreBinderId>,
    nargs: usize,
) -> Option<&WorkerAbi> {
    workers.get(&callee?).filter(|abi| abi.raw_params.len() == nargs)
}

/// The workers of `core`, before explicit boxing.
///
/// A function qualifies if it is named, top level and not `main` or a
/// dictionary; its name is defined once, so LIR's name-based resolution can't
/// send a worker call elsewhere; and it can't yield. Core keeps no effect rows,
/// so that is a property of the body: `effect_free_functions` already rejects
/// performs, handlers, lambdas and calls it can't name, and every primop must
/// be one that can't suspend. An imported function's body isn't here, so a
/// call to one counts only if its type says it is pure (`imports`).
///
/// Then two fixpoints shrink the choice together, as GHC's boxity and CPR
/// analyses do. A parameter is raw if it is `IntRep` or `FloatRep` and the body
/// reads it raw, a worker call's raw argument included: one only passed on
/// uniform would have to be boxed again. The result is raw if the function
/// returns an Int or a Float and no tail of it calls something whose result
/// isn't raw, which would no longer be a tail call. A function left with
/// nothing raw isn't a worker.
// @KI-256: part b, raw Int workers for direct calls.
pub fn choose(
    core: &CoreProgram,
    interner: &Interner,
    imports: &PureImports,
    ctor_raw: &explicit_boxing::ConstructorRaw,
) -> WorkerMap {
    let returning = returning_functions(core, interner, imports);
    let mut name_uses: HashMap<Identifier, usize> = HashMap::new();
    for def in &core.defs {
        *name_uses.entry(def.name).or_insert(0) += 1;
    }
    let globals: HashSet<CoreBinderId> = core.defs.iter().map(|def| def.binder.id).collect();

    let mut workers: WorkerMap = core
        .defs
        .iter()
        .filter(|def| returning.contains(&def.binder.id))
        .filter(|def| owned_clone::is_named_function(def, interner))
        .filter(|def| name_uses[&def.name] == 1)
        .filter_map(|def| {
            let CoreExpr::Lam { params, .. } = &def.expr else { return None };
            let raw_params = params.iter().map(|param| param.rep().raw_kind()).collect();
            let raw_result = def_result_rep(def)
                .filter(|&(arity, _)| arity == params.len())
                .and_then(|(_, rep)| rep.raw_kind());
            Some((def.binder.id, WorkerAbi { raw_params, raw_result }))
        })
        .filter(|(_, abi)| has_raw(abi))
        .collect();

    loop {
        let mut next = workers.clone();
        for def in &core.defs {
            let Some(abi) = next.get_mut(&def.binder.id) else { continue };
            let CoreExpr::Lam { params, body, .. } = &def.expr else { continue };
            for (index, param) in params.iter().enumerate() {
                if abi.raw_params[index].is_some()
                    && !explicit_boxing::reads_param_raw(
                        &globals, params, body, param.id, &workers, ctor_raw,
                    )
                {
                    abi.raw_params[index] = None;
                }
            }
            if abi.raw_result.is_some() && !tails_raw(body, &workers) {
                abi.raw_result = None;
            }
        }
        next.retain(|_, abi| has_raw(abi));
        if next == workers {
            return workers;
        }
        workers = next;
    }
}

/// Fixes each raw Int parameter's borrow mode at `Owned`, after inference. A
/// raw word holds nothing to count, so inside the worker the mode means
/// nothing. It does mean something to the wrapper, whose unbox then consumes
/// the uniform word, and the module interface shows the mode a parameter read
/// raw already had: its unbox consumed it. A raw Float parameter keeps its
/// inferred mode, which the interface already shows: its wrapper's unbox
/// borrows a borrowed box, so the caller's box is not handed over.
pub(super) fn own_raw_params(
    core: &mut CoreProgram,
    registry: &mut BorrowRegistry,
    workers: &WorkerMap,
) {
    for def in &mut core.defs {
        let (Some(abi), Some(signature)) =
            (workers.get(&def.binder.id), def.borrow_signature.as_mut())
        else {
            continue;
        };
        let mut changed = false;
        for (mode, &raw) in signature.params.iter_mut().zip(&abi.raw_params) {
            if raw == Some(RawKind::Int) && *mode != BorrowMode::Owned {
                *mode = BorrowMode::Owned;
                changed = true;
            }
        }
        if changed {
            registry.upsert_user_signature(def.binder, signature.clone());
        }
    }
}

fn has_raw(abi: &WorkerAbi) -> bool {
    abi.raw_result.is_some() || abi.raw_params.iter().any(Option::is_some)
}

/// The effect-free functions that always return to their caller: no primop
/// in them can suspend, and neither can any function they call.
// @KI-256: `effect_free_functions` admits a call to an intrinsic like
// `Flow.Event.event_wait_id`, whose body is a yielding primop.
pub(crate) fn returning_functions(
    core: &CoreProgram,
    interner: &Interner,
    imports: &PureImports,
) -> HashSet<CoreBinderId> {
    let defined: HashSet<Identifier> = core.defs.iter().map(|def| def.name).collect();
    let is_pure_import = |callee: &CoreExpr, nargs: usize| {
        let name = match callee {
            CoreExpr::MemberAccess { object, member, .. } => match object.as_ref() {
                CoreExpr::Var { var, .. } => {
                    format!("{}.{}", interner.resolve(var.name), interner.resolve(*member))
                }
                _ => return false,
            },
            // LIR calls the program's own function of a name before an import.
            CoreExpr::Var { var, .. } if var.binder.is_none() && !defined.contains(&var.name) => {
                interner.resolve(var.name).to_string()
            }
            _ => return false,
        };
        imports.get(&name) == Some(&nargs)
    };
    let mut returning = owned_clone::effect_free_functions(core, &is_pure_import);
    let bodies: HashMap<CoreBinderId, &CoreExpr> =
        core.defs.iter().map(|def| (def.binder.id, &def.expr)).collect();
    returning.retain(|id| bodies.get(id).is_some_and(|body| only_primops_that_return(body)));
    loop {
        let before = returning.len();
        let kept = returning.clone();
        returning.retain(|id| {
            let mut ok = true;
            visit(bodies[id], &mut |node| {
                if let CoreExpr::App { func, .. } = node
                    && let CoreExpr::Var { var, .. } = func.as_ref()
                    && let Some(callee) = var.binder
                    && bodies.contains_key(&callee)
                {
                    ok &= kept.contains(&callee);
                }
            });
            ok
        });
        if returning.len() == before {
            return returning;
        }
    }
}

fn only_primops_that_return(expr: &CoreExpr) -> bool {
    let mut ok = true;
    visit(expr, &mut |node| {
        if let CoreExpr::PrimOp { op, .. } = node {
            ok &= op.cannot_suspend();
        }
    });
    ok
}

/// Whether every value `body` returns can be a raw word without costing a
/// tail call: no tail calls a function whose result isn't raw. A tail that
/// names a call's `let` (`let r = f(x); r`) counts as that call, since LIR
/// makes it one, and so does every `return`.
fn tails_raw(body: &CoreExpr, workers: &WorkerMap) -> bool {
    let mut calls: HashMap<CoreBinderId, &CoreExpr> = HashMap::new();
    visit(body, &mut |node| {
        if let CoreExpr::Let { var, rhs, .. } = node {
            calls.insert(var.id, tail(rhs));
        }
    });
    let mut returns = Vec::new();
    visit(body, &mut |node| {
        if let CoreExpr::Return { value, .. } = node {
            returns.push(value.as_ref());
        }
    });
    returns.into_iter().chain(std::iter::once(body)).all(|value| tail_raw(value, &calls, workers))
}

fn tail_raw(
    expr: &CoreExpr,
    calls: &HashMap<CoreBinderId, &CoreExpr>,
    workers: &WorkerMap,
) -> bool {
    match expr {
        CoreExpr::Let { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::LetRecGroup { body, .. } => tail_raw(body, calls, workers),
        CoreExpr::Case { alts, .. } => alts.iter().all(|alt| tail_raw(&alt.rhs, calls, workers)),
        CoreExpr::App { func, args, .. } => match func.as_ref() {
            CoreExpr::Var { var, .. } => worker_call(workers, var.binder, args.len())
                .is_some_and(|abi| abi.raw_result.is_some()),
            _ => false,
        },
        CoreExpr::Var { var, .. } => match var.binder.and_then(|id| calls.get(&id)) {
            Some(call @ CoreExpr::App { .. }) => tail_raw(call, calls, workers),
            _ => true,
        },
        _ => true,
    }
}

fn tail(expr: &CoreExpr) -> &CoreExpr {
    match expr {
        CoreExpr::Let { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::LetRecGroup { body, .. } => tail(body),
        other => other,
    }
}

/// Calls `f` on `expr` and every expression inside it.
fn visit<'a>(expr: &'a CoreExpr, f: &mut impl FnMut(&'a CoreExpr)) {
    f(expr);
    for child in owned_clone::children(expr) {
        visit(child, f);
    }
}

#[cfg(test)]
mod tests;
