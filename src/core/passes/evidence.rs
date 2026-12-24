/// Evidence-passing transformation for tail-resumptive effect handlers.
///
/// Rewrites `Handle { body, effect, handlers }` + `Perform { effect, op, args }`
/// into explicit evidence passing when all handlers are tail-resumptive:
///
/// ```text
/// Handle {
///     body: ... Perform(Eff, op, [a]) ...,
///     effect: Eff,
///     handlers: [{ op, resume, params: [x], body: resume(f(x)) }]
/// }
///   →
/// Let(ev_op, Lam([resume, x], resume(f(x))),
///   ... App(ev_op, [Lam([r], r), a]) ...)
/// ```
///
/// The `resume` parameter in each arm becomes an identity function since
/// tail-resumptive handlers always resume exactly once in tail position.
///
/// So the evidence for an operation has the operation's own type, with
/// `resume` before its parameters: `(resume: (r) -> r, x: a) -> r`. In the
/// handler, `resume` gives the handled code's value. In the evidence it gives
/// the operation's, and so does each expression the clause ends with. The
/// evidence for a polymorphic operation is polymorphic.
///
/// Non-tail-resumptive handlers are left unchanged — they require full
/// continuation capture at runtime.
use std::collections::{HashMap, HashSet};

use crate::{
    core::{
        CoreBinder, CoreBinderId, CoreEffectRow, CoreExpr, CoreHandler, CoreType, TypeId,
        TypeTable, type_of::Operations,
    },
    diagnostics::position::Span,
    syntax::Identifier,
    types::{TypeVarId, kind::Kind},
};

use super::tail_resumptive::{is_core_handler_tail_resumptive, performs_nothing};
use super::type_beta;

/// Evidence-passing transformation entry point.
///
/// `next_id` is a mutable counter for allocating fresh `CoreBinderId`s
/// (should start above the program's max binder ID). `pure_calls`: the
/// functions a clause can call and still read no evidence, the intrinsics
/// the prelude's default handlers call.
pub fn evidence_pass(
    mut expr: CoreExpr,
    next_id: &mut u32,
    pure_calls: &HashSet<Identifier>,
    operations: &Operations,
    types: &mut TypeTable,
) -> CoreExpr {
    let mut pass = EvidencePass { next_id, pure_calls, operations, types };
    pass.transform(&mut expr, &EvidenceMap::new());
    expr
}

/// Evidence map: maps (effect, operation) → the evidence variable.
type EvidenceMap = HashMap<(Identifier, Identifier), Evidence>;

#[derive(Clone)]
struct Evidence {
    var: CoreBinder,
    /// The type variables of a polymorphic operation, and what it returns.
    vars: Vec<(TypeVarId, Kind)>,
    result: CoreType,
}

struct EvidencePass<'a> {
    next_id: &'a mut u32,
    pure_calls: &'a HashSet<Identifier>,
    operations: &'a Operations,
    types: &'a mut TypeTable,
}

impl EvidencePass<'_> {
    /// Rewrites each tail-resumptive `Handle` in `expr`, and the `Perform`s it
    /// handles there.
    fn transform(&mut self, expr: &mut CoreExpr, evidence: &EvidenceMap) {
        let lets = self.transform_under(expr, evidence);
        let span = expr.span();
        for (var, rhs) in lets.into_iter().rev() {
            let body = Box::new(std::mem::replace(expr, CoreExpr::placeholder()));
            *expr = CoreExpr::Let { var, rhs: Box::new(rhs), body, span };
        }
    }

    /// [`Self::transform`], giving the evidence to bind around `expr` and not
    /// binding it: the types recorded for a `Handle` stay on it.
    fn transform_under(
        &mut self,
        expr: &mut CoreExpr,
        evidence: &EvidenceMap,
    ) -> Vec<(CoreBinder, CoreExpr)> {
        match expr {
            CoreExpr::Typed { expr, .. } => return self.transform_under(expr, evidence),
            CoreExpr::TyApp { expr: performed, tys, span } => {
                if let CoreExpr::Perform { effect, operation, args, .. } = performed.as_mut()
                    && let Some(used) = evidence.get(&(*effect, *operation))
                {
                    let call = self.call(used, std::mem::take(tys), args, *span, evidence);
                    *expr = call;
                } else {
                    self.transform(performed, evidence);
                }
            }
            CoreExpr::Perform { effect, operation, args, span } => {
                if let Some(used) = evidence.get(&(*effect, *operation)) {
                    let call = self.call(used, Vec::new(), args, *span, evidence);
                    *expr = call;
                } else {
                    args.iter_mut().for_each(|arg| self.transform(arg, evidence));
                }
            }
            CoreExpr::Handle { body, effect, parameter, handlers, .. } => {
                // @KI-243: a direct call runs the clause under the perform's
                // evidence, which only a clause that reads none can run under. A
                // clause that performs runs in its handle's context, which the
                // runtime gives it.
                let direct = is_core_handler_tail_resumptive(*effect, handlers)
                    && handlers
                        .iter()
                        .all(|h| performs_nothing(&h.body, h.resume.id, self.pure_calls));
                let mut inner = evidence.clone();
                let mut lets = Vec::new();
                if direct {
                    for handler in handlers.iter() {
                        let (used, lambda) = self.evidence_for(*effect, handler);
                        lets.push((used.var, lambda));
                        inner.insert((*effect, handler.operation), used);
                    }
                } else {
                    // A perform of this effect in the body reaches this handler.
                    inner.retain(|(handled, _), _| handled != effect);
                }
                // The handle stays, for a perform in a function the body calls.
                self.transform(body, &inner);
                if let Some(parameter) = parameter {
                    self.transform(parameter, evidence);
                }
                if !direct {
                    for handler in handlers {
                        self.transform(&mut handler.body, evidence);
                    }
                }
                return lets;
            }
            _ => {
                expr.children_mut().into_iter().for_each(|child| self.transform(child, evidence));
            }
        }
        Vec::new()
    }

    /// The call `Perform(effect, op, args)` becomes: `App(ev, [identity, args...])`.
    fn call(
        &mut self,
        used: &Evidence,
        tys: Vec<CoreType>,
        args: &mut [CoreExpr],
        span: Span,
        evidence: &EvidenceMap,
    ) -> CoreExpr {
        let result = if used.vars.len() == tys.len() {
            let at = used.vars.iter().map(|(var, _)| *var).zip(tys.iter().cloned()).collect();
            used.result.substitute(&at)
        } else {
            CoreType::UNKNOWN
        };
        let mut call_args = vec![self.identity(result, span)];
        for arg in args {
            self.transform(arg, evidence);
            call_args.push(std::mem::replace(arg, CoreExpr::placeholder()));
        }
        let mut func = CoreExpr::bound_var(&used.var, span);
        if !used.vars.is_empty() {
            func = CoreExpr::TyApp { expr: Box::new(func), tys, span };
        }
        CoreExpr::App { func: Box::new(func), args: call_args, span }
    }

    /// An identity lambda `Lam([x], Var(x))` for the resume parameter.
    fn identity(&mut self, ty: CoreType, span: Span) -> CoreExpr {
        let x = self.fresh_binder(ty.clone());
        CoreExpr::Lam {
            params: vec![x],
            param_types: Vec::new(),
            result_ty: Some(ty),
            body: Box::new(CoreExpr::bound_var(&x, span)),
            span,
        }
    }

    /// The evidence for the operation `handler` handles, and the lambda it is
    /// bound to: the clause, which takes `resume` before its parameters.
    fn evidence_for(&mut self, effect: Identifier, handler: &CoreHandler) -> (Evidence, CoreExpr) {
        let id = self.fresh_id();
        let Signature { vars, params, result } = self.signature(effect, handler);
        let mut body = handler.body.clone();
        // What the clause calls the operation's type variables, which
        // inference left unsolved in it.
        let renames = self.renames(handler, &vars, &params, &result);
        type_beta::substitute(&mut body, &renames, self.types);

        let typed = |binder: CoreBinder, ty: CoreType, types: &mut TypeTable| {
            CoreBinder::typed(binder.id, binder.name, types.intern(ty), types)
        };
        let resumes = CoreType::Function(
            vec![result.clone()],
            CoreEffectRow::pure(),
            Box::new(result.clone()),
        );
        let resume = typed(handler.resume, resumes.clone(), self.types);
        let result_id = self.types.intern(result.clone());
        resume_with(&mut body, &resume, result_id, &result);

        let mut lam_params = vec![resume];
        for (&param, ty) in handler.params.iter().zip(&params) {
            lam_params.push(typed(param, ty.clone(), self.types));
        }
        lam_params.extend(handler.state);
        let taken = lam_params.iter().map(|param| param.ty.unwrap_or(TypeId::UNKNOWN));
        let taken = taken.map(|ty| self.types.get(ty).clone()).collect();

        let mut lambda = CoreExpr::Lam {
            params: lam_params,
            param_types: Vec::new(),
            result_ty: Some(result.clone()),
            body: Box::new(body),
            span: handler.span,
        };
        let mut ty = CoreType::Function(taken, CoreEffectRow::pure(), Box::new(result.clone()));
        if !vars.is_empty() {
            let span = handler.span;
            lambda = CoreExpr::TyLam { vars: vars.clone(), expr: Box::new(lambda), span };
            ty = CoreType::Forall(vars.clone(), Box::new(ty));
        }
        let var = CoreBinder::typed(id, symbol_of(id), self.types.intern(ty), self.types);
        (Evidence { var, vars, result }, lambda)
    }

    /// The signature of the operation `handler` handles, with type variables
    /// of its own: a clause's can have the numbers of the ones the program
    /// gave it. Without a recorded one, what the clause's binders say.
    fn signature(&mut self, effect: Identifier, handler: &CoreHandler) -> Signature {
        let (vars, body) = match self.operations.get(&(effect, handler.operation)) {
            Some(CoreType::Forall(vars, body)) => (vars.as_slice(), Some(body.as_ref())),
            signature => (&[][..], signature),
        };
        let fresh: Vec<_> =
            vars.iter().map(|(_, kind)| (self.types.fresh_var(), kind.clone())).collect();
        let renames = vars
            .iter()
            .zip(&fresh)
            .map(|((var, _), (fresh, _))| (*var, CoreType::Var(*fresh)))
            .collect();
        if let Some(CoreType::Function(params, _, result)) = body
            && params.len() == handler.params.len()
        {
            let params = params.iter().map(|param| param.substitute(&renames)).collect();
            return Signature { vars: fresh, params, result: result.substitute(&renames) };
        }
        let of = |binder: &CoreBinder| {
            binder.ty.map_or(CoreType::UNKNOWN, |ty| self.types.get(ty).clone())
        };
        let result = match of(&handler.resume) {
            CoreType::Function(params, ..) => params.into_iter().next(),
            _ => None,
        };
        Signature {
            vars: Vec::new(),
            params: handler.params.iter().map(of).collect(),
            result: result.unwrap_or(CoreType::UNKNOWN),
        }
    }

    /// Each type variable of `handler`'s own types that stands where the
    /// signature has one of `vars`.
    fn renames(
        &self,
        handler: &CoreHandler,
        vars: &[(TypeVarId, Kind)],
        params: &[CoreType],
        result: &CoreType,
    ) -> HashMap<TypeVarId, CoreType> {
        let of = |binder: &CoreBinder| {
            binder.ty.map_or(CoreType::UNKNOWN, |ty| self.types.get(ty).clone())
        };
        let resumed = match of(&handler.resume) {
            CoreType::Function(resumed, ..) => resumed.into_iter().next(),
            _ => None,
        };
        let resumed = resumed.unwrap_or(CoreType::UNKNOWN);
        let own = CoreType::Tuple(handler.params.iter().map(of).chain([resumed]).collect());
        let signature = CoreType::Tuple(params.iter().chain([result]).cloned().collect());
        let mut found = HashMap::new();
        own.match_instance(&signature, &own.free_type_vars(), &mut found);
        found.retain(|var, ty| {
            *var != TypeVarId::MAX
                && matches!(ty, CoreType::Var(var) if vars.iter().any(|(own, _)| own == var))
        });
        found
    }

    fn fresh_id(&mut self) -> CoreBinderId {
        let id = CoreBinderId(*self.next_id);
        *self.next_id += 1;
        id
    }

    fn fresh_binder(&mut self, ty: CoreType) -> CoreBinder {
        let id = self.fresh_id();
        CoreBinder::typed(id, symbol_of(id), self.types.intern(ty), self.types)
    }
}

/// What an operation takes and returns.
struct Signature {
    vars: Vec<(TypeVarId, Kind)>,
    params: Vec<CoreType>,
    result: CoreType,
}

fn symbol_of(id: CoreBinderId) -> Identifier {
    crate::syntax::symbol::Symbol::new(6_000_000 + id.0)
}

/// Gives the `resume` a tail-resumptive clause ends with the type `resume`
/// has, and the expressions that end with it its result's, `ty`.
fn resume_with(clause: &mut CoreExpr, resume: &CoreBinder, ty: TypeId, result: &CoreType) {
    match clause {
        CoreExpr::Typed { expr, ty: recorded, .. } => {
            if *recorded != TypeId::UNKNOWN {
                *recorded = ty;
            }
            resume_with(expr, resume, ty, result);
        }
        CoreExpr::Let { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::LetRecGroup { body, .. } => resume_with(body, resume, ty, result),
        CoreExpr::Case { alts, join_ty, .. } => {
            if let Some(join_ty) = join_ty {
                *join_ty = result.clone();
            }
            for alt in alts {
                resume_with(&mut alt.rhs, resume, ty, result);
            }
        }
        CoreExpr::App { func, .. } => **func = CoreExpr::bound_var(resume, func.span()),
        _ => {}
    }
}
