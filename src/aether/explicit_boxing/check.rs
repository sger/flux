//! Checks a program after `explicit_boxing`: every raw Int reaches only a
//! position that takes one, and every uniform position gets a uniform word.
//! `--verify-each` runs it after the pass.

use std::collections::{HashMap, HashSet};

use super::reps::{
    ConstructorRaw, Node, Rep, call_raw, field_rep, free_locals, gives, lit_kind,
    matches_structure, tag_raw, takes, unboxes, walk,
};
use crate::core::{CoreBinder, CoreBinderId, CoreExpr, CorePat, CoreProgram};
use crate::syntax::Identifier;

use super::super::workers::{WorkerAbi, WorkerMap, worker_call};

/// A word in the wrong representation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoxingViolation {
    pub def: Identifier,
    pub message: String,
}

/// Checks every definition but dictionaries, which the pass leaves alone but
/// for their Floats, which it keeps boxed. `workers` says which functions
/// take or give raw words (proposal 0209), and `ctor_raw` which constructor
/// fields are raw Floats (proposal 0210 S2).
pub(crate) fn check_program(
    program: &CoreProgram,
    workers: &WorkerMap,
    ctor_raw: &ConstructorRaw,
) -> Result<(), Vec<BoxingViolation>> {
    let globals: HashSet<CoreBinderId> = program.defs.iter().map(|def| def.binder.id).collect();
    let mut violations = Vec::new();
    for def in program.defs.iter().filter(|def| def.is_dict_def) {
        walk(&def.expr, &mut |node| {
            if let Node::Bind(binder) = node
                && binder.rep().raw_kind() == Some(crate::core::RawKind::Float)
            {
                violations.push(BoxingViolation {
                    def: def.name,
                    message: format!("dictionary binder {:?} is a raw Float", binder.id),
                });
            }
        });
    }
    for def in program.defs.iter().filter(|def| !def.is_dict_def) {
        let mut reps = HashMap::new();
        walk(&def.expr, &mut |node| {
            if let Node::Bind(binder) = node {
                reps.insert(binder.id, rep_of(&binder));
            }
        });
        let mut checker = Checker {
            reps,
            globals: &globals,
            workers,
            ctor_raw,
            result: Rep::Uniform,
            messages: Vec::new(),
        };
        match (&def.expr, workers.get(&def.binder.id)) {
            (CoreExpr::Lam { params, body, .. }, Some(worker)) => {
                checker.worker(params, body, worker);
            }
            _ => checker.expr(&def.expr, Want::Is(Rep::Uniform)),
        }
        violations.extend(
            checker.messages.into_iter().map(|message| BoxingViolation { def: def.name, message }),
        );
    }
    if violations.is_empty() { Ok(()) } else { Err(violations) }
}

fn rep_of(binder: &CoreBinder) -> Rep {
    Rep::of(binder.rep().raw_kind())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    Is(Rep),
    /// A scrutinee matched only by literals and variables takes either.
    Either,
}

struct Checker<'a> {
    reps: HashMap<CoreBinderId, Rep>,
    globals: &'a HashSet<CoreBinderId>,
    workers: &'a WorkerMap,
    ctor_raw: &'a ConstructorRaw,
    /// What a `return` gives: the function's result rep.
    result: Rep,
    messages: Vec<String>,
}

impl Checker<'_> {
    /// A worker: each parameter is raw exactly where its ABI says, and its
    /// body and every `return` give its result rep.
    // @KI-256: part b, raw Int workers for direct calls.
    fn worker(&mut self, params: &[CoreBinder], body: &CoreExpr, worker: &WorkerAbi) {
        if params.len() != worker.raw_params.len() {
            self.report(format!(
                "a worker of {} parameters has an ABI for {}",
                params.len(),
                worker.raw_params.len()
            ));
        }
        for (param, &raw) in params.iter().zip(&worker.raw_params) {
            let want = Rep::of(raw);
            if rep_of(param) != want {
                self.report(format!(
                    "worker parameter {:?} is {:?} but its ABI says {want:?}",
                    param.id,
                    rep_of(param)
                ));
            }
        }
        self.result = Rep::of(worker.raw_result);
        self.expr(body, Want::Is(self.result));
        self.result = Rep::Uniform;
    }

    /// The rep of a variable: a global is a uniform word even when its
    /// binder is `IntRep`, since globals are stored uniform.
    fn var_rep(&self, id: Option<CoreBinderId>) -> Rep {
        match id {
            Some(id) if !self.globals.contains(&id) => {
                self.reps.get(&id).copied().unwrap_or(Rep::Uniform)
            }
            _ => Rep::Uniform,
        }
    }

    fn report(&mut self, message: String) {
        self.messages.push(message);
    }

    fn gives(&mut self, have: Rep, want: Want, what: &str) {
        if let Want::Is(want) = want
            && have != want
        {
            self.report(format!("{what} gives a {have:?} word where a {want:?} one is wanted"));
        }
    }

    fn expr(&mut self, expr: &CoreExpr, want: Want) {
        match expr {
            CoreExpr::Var { var, .. } => {
                let have = self.var_rep(var.binder);
                self.gives(have, want, &format!("variable {:?}", var.binder));
            }
            // A number literal is either a raw word of its kind or a uniform
            // one: LIR makes the constant each position takes.
            CoreExpr::Lit(lit, _) => {
                let raw_ok =
                    matches!(want, Want::Is(Rep::Raw(kind)) if lit_kind(lit) == Some(kind));
                if !raw_ok {
                    self.gives(Rep::Uniform, want, "a literal");
                }
            }
            CoreExpr::Lam { params, body, .. } => {
                self.closure(params, &[], expr, "lambda");
                let result = std::mem::replace(&mut self.result, Rep::Uniform);
                self.expr(body, Want::Is(Rep::Uniform));
                self.result = result;
                self.gives(Rep::Uniform, want, "a lambda");
            }
            CoreExpr::App { func, args, .. } => {
                let mut worker = None;
                if let CoreExpr::Var { var, .. } = func.as_ref() {
                    if matches!(self.var_rep(var.binder), Rep::Raw(_)) {
                        self.report(format!("a raw word {:?} is called", var.binder));
                    }
                    worker = worker_call(self.workers, var.binder, args.len()).cloned();
                }
                let raw_params = worker.as_ref().map(|worker| worker.raw_params.as_slice());
                let raw_fields = call_raw(self.ctor_raw, func);
                for (index, arg) in args.iter().enumerate() {
                    let want = match raw_params {
                        Some(raw) => Rep::of(raw[index]),
                        None => field_rep(raw_fields, args.len(), index),
                    };
                    self.expr(arg, Want::Is(want));
                }
                let have = Rep::of(worker.and_then(|worker| worker.raw_result));
                self.gives(have, want, "a call");
            }
            CoreExpr::Let { var, rhs, body, .. } => {
                self.expr(rhs, Want::Is(rep_of(var)));
                self.expr(body, want);
            }
            CoreExpr::LetRec { var, rhs, body, .. } => {
                self.uniform_binder(var, "a recursive binder");
                self.expr(rhs, Want::Is(Rep::Uniform));
                self.expr(body, want);
            }
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                for (binder, rhs) in bindings {
                    self.uniform_binder(binder, "a recursive binder");
                    self.expr(rhs, Want::Is(Rep::Uniform));
                }
                self.expr(body, want);
            }
            CoreExpr::Case { scrutinee, alts, .. } => {
                let scrutinee_want =
                    if matches_structure(alts) { Want::Is(Rep::Uniform) } else { Want::Either };
                self.expr(scrutinee, scrutinee_want);
                let scrutinee_rep = match scrutinee.as_ref() {
                    CoreExpr::Var { var, .. } => Some(self.var_rep(var.binder)),
                    _ => None,
                };
                for alt in alts {
                    match &alt.pat {
                        CorePat::Var(binder) => {
                            if let Some(rep) = scrutinee_rep
                                && rep_of(binder) != rep
                            {
                                self.report(format!(
                                    "pattern binder {:?} is {:?} but its scrutinee is {rep:?}",
                                    binder.id,
                                    rep_of(binder)
                                ));
                            }
                        }
                        nested => self.field_binders(nested),
                    }
                    if let Some(guard) = &alt.guard {
                        self.expr(guard, Want::Is(Rep::Uniform));
                    }
                    self.expr(&alt.rhs, want);
                }
            }
            CoreExpr::Con { tag, fields, .. } => {
                let raw = tag_raw(self.ctor_raw, tag);
                for (index, field) in fields.iter().enumerate() {
                    self.expr(field, Want::Is(field_rep(raw, fields.len(), index)));
                }
                self.gives(Rep::Uniform, want, "a constructor");
            }
            CoreExpr::PrimOp { op, args, .. } => {
                for arg in args {
                    if unboxes(*op) {
                        let uniform_var = matches!(
                            arg,
                            CoreExpr::Var { var, .. } if self.var_rep(var.binder) == Rep::Uniform
                        );
                        if !uniform_var {
                            self.report(format!("{op:?} takes {arg:?}, not a uniform variable"));
                        }
                    } else {
                        self.expr(arg, Want::Is(Rep::of(takes(*op))));
                    }
                }
                let have = Rep::of(gives(*op));
                self.gives(have, want, &format!("{op:?}"));
            }
            CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
                self.expr(object, Want::Is(Rep::Uniform));
                self.gives(Rep::Uniform, want, "a field read");
            }
            CoreExpr::TyLam { expr, .. }
            | CoreExpr::TyApp { expr, .. }
            | CoreExpr::Typed { expr, .. } => self.expr(expr, want),
            // A `return` gives the function's result rep, whatever the context
            // around it wants, and control does not come back.
            CoreExpr::Return { value, .. } => self.expr(value, Want::Is(self.result)),
            CoreExpr::Perform { args, .. } => {
                for arg in args {
                    self.expr(arg, Want::Is(Rep::Uniform));
                }
                self.gives(Rep::Uniform, want, "a perform");
            }
            CoreExpr::Handle { body, parameter, handlers, .. } => {
                if let Some(parameter) = parameter {
                    self.expr(parameter, Want::Is(Rep::Uniform));
                }
                self.expr(body, Want::Is(Rep::Uniform));
                for handler in handlers {
                    let bound: Vec<_> = handler
                        .params
                        .iter()
                        .chain(handler.state.iter())
                        .chain(std::iter::once(&handler.resume))
                        .map(|binder| binder.id)
                        .collect();
                    self.closure(&handler.params, &bound, &handler.body, "handler clause");
                    if let Some(state) = &handler.state {
                        self.uniform_binder(state, "a handler state");
                    }
                    self.expr(&handler.body, Want::Is(Rep::Uniform));
                }
                self.gives(Rep::Uniform, want, "a handle");
            }
        }
    }

    /// A field binder holds what its cell holds: a raw Float in one of the
    /// constructor's raw fields, a uniform word anywhere else.
    fn field_binders(&mut self, pat: &CorePat) {
        if let CorePat::Con { tag, fields } = pat {
            let raw = tag_raw(self.ctor_raw, tag);
            for (index, field) in fields.iter().enumerate() {
                match (field_rep(raw, fields.len(), index), field) {
                    (Rep::Raw(kind), CorePat::Var(binder)) if rep_of(binder) != Rep::Raw(kind) => {
                        self.report(format!(
                            "field binder {:?} of a raw Float field is {:?}",
                            binder.id,
                            rep_of(binder)
                        ));
                    }
                    (Rep::Raw(_), _) => {}
                    (Rep::Uniform, field) => self.field_binders(field),
                }
            }
            return;
        }
        match pat {
            CorePat::Tuple(fields) => {
                for field in fields {
                    self.field_binders(field);
                }
            }
            CorePat::Var(binder) => self.uniform_binder(binder, "a field binder"),
            _ => {}
        }
    }

    /// A closure's parameters and captures are uniform words: callers and the
    /// closure's environment hold nothing else.
    fn closure(
        &mut self,
        params: &[CoreBinder],
        bound: &[CoreBinderId],
        body: &CoreExpr,
        what: &str,
    ) {
        for param in params {
            self.uniform_binder(param, &format!("a {what} parameter"));
        }
        let mut captured: Vec<_> = free_locals(body)
            .into_iter()
            .filter(|id| {
                !bound.contains(id)
                    && !self.globals.contains(id)
                    && matches!(self.reps.get(id), Some(Rep::Raw(_)))
            })
            .collect();
        captured.sort();
        for id in captured {
            self.report(format!("a {what} captures the raw word {id:?}"));
        }
    }

    fn uniform_binder(&mut self, binder: &CoreBinder, what: &str) {
        if let Rep::Raw(kind) = rep_of(binder) {
            self.report(format!("{what} {:?} is a raw {kind:?}", binder.id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{CoreAlt, CoreDef, CoreHandler, CoreLit, CorePrimOp, CoreTag, FluxRep};
    use crate::diagnostics::position::Span;
    use crate::syntax::symbol::Symbol;

    const GLOBAL: u32 = 900;

    fn s() -> Span {
        Span::default()
    }

    fn binder(id: u32, rep: FluxRep) -> CoreBinder {
        CoreBinder::with_rep(CoreBinderId(id), Symbol::new(id), rep)
    }

    fn tagged(id: u32) -> CoreBinder {
        binder(id, FluxRep::TaggedRep)
    }

    fn raw(id: u32) -> CoreBinder {
        binder(id, FluxRep::IntRep)
    }

    fn v(binder: CoreBinder) -> CoreExpr {
        CoreExpr::bound_var(&binder, s())
    }

    fn int(n: i64) -> CoreExpr {
        CoreExpr::Lit(CoreLit::Int(n), s())
    }

    fn prim(op: CorePrimOp, args: Vec<CoreExpr>) -> CoreExpr {
        CoreExpr::PrimOp { op, args, span: s() }
    }

    fn let_in(var: CoreBinder, rhs: CoreExpr, body: CoreExpr) -> CoreExpr {
        CoreExpr::Let { var, rhs: Box::new(rhs), body: Box::new(body), span: s() }
    }

    fn call(args: Vec<CoreExpr>) -> CoreExpr {
        CoreExpr::apply(v(tagged(GLOBAL)), args, s())
    }

    /// `fn f(params) = body`, beside a global `g` (binder `GLOBAL`), which
    /// `call` calls.
    fn check(params: Vec<CoreBinder>, body: CoreExpr) -> Vec<String> {
        check_with_global(tagged(GLOBAL), params, body)
    }

    fn check_with_global(
        global: CoreBinder,
        params: Vec<CoreBinder>,
        body: CoreExpr,
    ) -> Vec<String> {
        check_with_workers(global, params, body, &WorkerMap::new())
    }

    fn check_with_workers(
        global: CoreBinder,
        params: Vec<CoreBinder>,
        body: CoreExpr,
        workers: &WorkerMap,
    ) -> Vec<String> {
        let program = CoreProgram::new(
            vec![
                CoreDef::new(global, int(0), false, s()),
                CoreDef::new(tagged(901), CoreExpr::lambda(params, body, s()), false, s()),
            ],
            Vec::new(),
        );
        match check_program(&program, workers, &Default::default()) {
            Ok(()) => Vec::new(),
            Err(violations) => violations.into_iter().map(|v| v.message).collect(),
        }
    }

    fn rejected(messages: Vec<String>, needle: &str) {
        assert!(
            messages.iter().any(|m| m.contains(needle)),
            "expected a violation mentioning `{needle}`, got {messages:?}"
        );
    }

    #[test]
    fn an_explicit_program_is_accepted() {
        // fn f(p) { let x = UnboxIntMove(p); let y = IAdd(x, 1); BoxInt(y) }
        let (p, x, y) = (tagged(1), raw(2), raw(3));
        let body = let_in(
            x,
            prim(CorePrimOp::UnboxIntMove, vec![v(p)]),
            let_in(
                y,
                prim(CorePrimOp::IAdd, vec![v(x), int(1)]),
                prim(CorePrimOp::BoxInt, vec![v(y)]),
            ),
        );
        assert_eq!(check(vec![p], body), Vec::<String>::new());
    }

    #[test]
    fn a_raw_word_passed_to_a_call_is_rejected() {
        let (p, x) = (tagged(1), raw(2));
        let body = let_in(x, prim(CorePrimOp::UnboxInt, vec![v(p)]), call(vec![v(x)]));
        rejected(check(vec![p], body), "Raw(Int) word where a Uniform one");
    }

    #[test]
    fn a_tagged_word_in_int_arithmetic_is_rejected() {
        let p = tagged(1);
        let body = let_in(raw(2), prim(CorePrimOp::IAdd, vec![v(p), int(1)]), int(0));
        rejected(check(vec![p], body), "Uniform word where a Raw(Int) one");
    }

    #[test]
    fn a_raw_binder_bound_to_a_call_result_is_rejected() {
        let p = tagged(1);
        let body = let_in(raw(2), call(vec![v(p)]), int(0));
        rejected(check(vec![p], body), "a call gives a Uniform word");
    }

    #[test]
    fn a_function_returning_a_raw_word_is_rejected() {
        let (p, x) = (tagged(1), raw(2));
        let body = let_in(
            x,
            prim(CorePrimOp::UnboxInt, vec![v(p)]),
            prim(CorePrimOp::IAdd, vec![v(x), int(1)]),
        );
        rejected(check(vec![p], body), "IAdd gives a Raw(Int) word");
    }

    #[test]
    fn an_unbox_takes_only_a_uniform_variable() {
        let x = raw(2);
        let body = let_in(
            x,
            prim(CorePrimOp::UnboxInt, vec![int(1)]),
            let_in(raw(3), prim(CorePrimOp::UnboxInt, vec![v(x)]), int(0)),
        );
        let messages = check(Vec::new(), body);
        rejected(messages.clone(), "UnboxInt takes Lit");
        rejected(messages, "UnboxInt takes Var");
    }

    #[test]
    fn an_int_parameter_is_rejected() {
        rejected(check(vec![raw(1)], int(0)), "a lambda parameter");
    }

    #[test]
    fn an_int_field_binder_is_rejected() {
        let (p, head, tail) = (tagged(1), raw(2), tagged(3));
        let alt = CoreAlt {
            pat: CorePat::Con {
                tag: CoreTag::Cons,
                fields: vec![CorePat::Var(head), CorePat::Var(tail)],
            },
            guard: None,
            rhs: int(0),
            span: s(),
        };
        let body =
            CoreExpr::Case { scrutinee: Box::new(v(p)), alts: vec![alt], join_ty: None, span: s() };
        rejected(check(vec![p], body), "a field binder");
    }

    #[test]
    fn a_variable_pattern_takes_its_scrutinees_rep() {
        let (p, x) = (tagged(1), raw(2));
        let alt = CoreAlt { pat: CorePat::Var(tagged(3)), guard: None, rhs: int(0), span: s() };
        let case =
            CoreExpr::Case { scrutinee: Box::new(v(x)), alts: vec![alt], join_ty: None, span: s() };
        let body = let_in(x, prim(CorePrimOp::UnboxInt, vec![v(p)]), case);
        rejected(check(vec![p], body), "but its scrutinee is Raw(Int)");
    }

    #[test]
    fn a_lambda_capturing_a_raw_word_is_rejected() {
        let (p, x) = (tagged(1), raw(2));
        let lambda = CoreExpr::lambda(vec![tagged(4)], prim(CorePrimOp::BoxInt, vec![v(x)]), s());
        let body =
            let_in(x, prim(CorePrimOp::UnboxInt, vec![v(p)]), let_in(tagged(3), lambda, int(0)));
        rejected(check(vec![p], body), "a lambda captures the raw word");
    }

    #[test]
    fn a_handler_clause_takes_uniform_parameters_and_captures() {
        let (p, x, arg, resume) = (tagged(1), raw(2), raw(3), binder(4, FluxRep::BoxedRep));
        let handler = CoreHandler {
            operation: Symbol::new(50),
            params: vec![arg],
            param_types: Vec::new(),
            state: None,
            state_ty: None,
            resume,
            resume_ty: None,
            body: prim(CorePrimOp::BoxInt, vec![v(x)]),
            span: s(),
        };
        let handle = CoreExpr::Handle {
            body: Box::new(int(0)),
            effect: Symbol::new(51),
            parameter: None,
            handlers: vec![handler],
            span: s(),
        };
        let body = let_in(x, prim(CorePrimOp::UnboxInt, vec![v(p)]), handle);
        let messages = check(vec![p], body);
        rejected(messages.clone(), "a handler clause parameter");
        rejected(messages, "a handler clause captures the raw word");
    }

    #[test]
    fn a_recursive_binder_is_uniform() {
        let f = raw(2);
        let body = CoreExpr::LetRec {
            var: f,
            rhs: Box::new(CoreExpr::lambda(Vec::new(), int(0), s())),
            body: Box::new(int(0)),
            span: s(),
        };
        rejected(check(Vec::new(), body), "a recursive binder");
    }

    #[test]
    fn a_global_is_uniform_even_when_its_binder_is_int() {
        // A top-level `let g = 0` can have an `IntRep` binder; it is stored
        // uniform, so passing it to a call needs no box.
        let body = call(vec![v(raw(GLOBAL))]);
        assert_eq!(check_with_global(raw(GLOBAL), Vec::new(), body), Vec::<String>::new());
    }

    fn worker(raw_params: Vec<bool>) -> WorkerAbi {
        let int = |raw: bool| raw.then_some(crate::core::RawKind::Int);
        WorkerAbi { raw_params: raw_params.into_iter().map(int).collect(), raw_result: int(true) }
    }

    #[test]
    fn a_worker_with_raw_words_in_and_out_is_accepted() {
        // fn f(n: Int) -> Int = g(n) + 1, both workers
        let (n, r) = (raw(1), raw(2));
        let mut workers = WorkerMap::new();
        workers.insert(CoreBinderId(901), worker(vec![true]));
        workers.insert(CoreBinderId(GLOBAL), worker(vec![true]));
        let body = let_in(r, call(vec![v(n)]), prim(CorePrimOp::IAdd, vec![v(r), int(1)]));
        assert_eq!(
            check_with_workers(tagged(GLOBAL), vec![n], body, &workers),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_worker_parameter_against_its_abi_is_rejected() {
        // The ABI says `n` is tagged, but the binder is IntRep.
        let n = raw(1);
        let mut workers = WorkerMap::new();
        workers.insert(CoreBinderId(901), worker(vec![false]));
        rejected(
            check_with_workers(
                tagged(GLOBAL),
                vec![n],
                prim(CorePrimOp::IAdd, vec![v(n), int(1)]),
                &workers,
            ),
            "its ABI says Uniform",
        );
    }

    #[test]
    fn a_uniform_word_passed_to_a_raw_worker_parameter_is_rejected() {
        let n = tagged(1);
        let mut workers = WorkerMap::new();
        workers.insert(CoreBinderId(GLOBAL), worker(vec![true]));
        rejected(
            check_with_workers(tagged(GLOBAL), vec![n], call(vec![v(n)]), &workers),
            "a Uniform word where a Raw(Int) one is wanted",
        );
    }
}
