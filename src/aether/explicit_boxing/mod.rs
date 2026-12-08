//! Makes every conversion between a raw Int and a uniform word explicit,
//! before borrow inference and Dup/Drop insertion, so that Aether sees every
//! Int box (Lean's ExplicitBoxing, run before its RC pass).
//!
//! A binder with `FluxRep::IntRep` holds a raw Int. Every other position
//! takes the uniform word: call arguments and results, fields, captures,
//! and the arguments of every primop but Int arithmetic. Until the native
//! backend makes Ints raw, `BoxInt` and the unboxes are copies on both
//! backends.
//!
//! A parameter, pattern field, handler parameter or capture that holds an
//! Int stays a uniform word (a *source*). Its raw copy is made once, at the
//! top of the scope, and only when something needs it raw. A field's
//! uniform uses read the source itself, so a field passed on unchanged is
//! not reboxed. A parameter read raw is consumed by its unbox instead, and
//! each uniform use gets a fresh box: reading the parameter's own word would
//! have Aether count it, a copy per use and natively an unwind cleanup
//! around every call it is live across.

pub(crate) mod check;
pub(crate) mod reps;

use std::collections::{HashMap, HashSet};

use reps::{Rep, free_locals, gives_raw, int_op, matches_structure, takes_raw};

use crate::core::{
    CoreBinder, CoreBinderId, CoreExpr, CoreHandler, CoreLit, CorePat, CorePrimOp, CoreProgram,
    CoreVarRef, FluxRep, passes::primop_result_rep,
};
use crate::diagnostics::{
    Diagnostic, DiagnosticBuilder, DiagnosticPhase, compiler_errors::IR_VERIFY_FAILURE,
    diagnostic_for, position::Span,
};
use crate::syntax::{Identifier, interner::Interner, symbol::Symbol};

use super::workers::{WorkerAbi, WorkerMap, worker_call};

/// Names of the binders this pass makes, after ANF's 4_000_000 and
/// evidence's 6_000_000 ranges.
const SYNTHETIC_NAMES: u32 = 8_000_000;

/// Runs the pass. Under `--verify-each`, Core lint and the boxing checker
/// then check its output, and a failure stops compilation with E998 or E997.
#[allow(clippy::result_large_err)]
pub(crate) fn run(
    program: &mut CoreProgram,
    interner: Option<&Interner>,
    workers: &WorkerMap,
) -> Result<(), Diagnostic> {
    explicit_boxing(program, workers);
    if !crate::shared::verify_each::is_active() {
        return Ok(());
    }
    crate::core::passes::core_lint_stage(program, PASS, interner)?;
    check::check_program(program, workers).map_err(|violations| {
        let detail = violations
            .iter()
            .map(|violation| {
                let def = interner.and_then(|i| i.try_resolve(violation.def)).unwrap_or("?");
                format!("  in `{def}`: {}", violation.message)
            })
            .collect::<Vec<_>>()
            .join("\n");
        diagnostic_for(&IR_VERIFY_FAILURE)
            .with_message(format!("The Core IR is invalid after `{PASS}`:\n{detail}"))
            .with_phase(DiagnosticPhase::Validation)
    })
}

const PASS: &str = "explicit_boxing";

/// Makes every Int box and unbox in `program` explicit. Dictionaries are left
/// alone: later passes match their shape.
pub(crate) fn explicit_boxing(program: &mut CoreProgram, workers: &WorkerMap) {
    let globals: HashSet<CoreBinderId> = program.defs.iter().map(|def| def.binder.id).collect();
    let mut boxer = Boxer {
        next_id: reps::next_binder_id(program),
        globals: &globals,
        workers,
        env: HashMap::new(),
        sources: Vec::new(),
        result: Rep::Uniform,
    };
    for def in program.defs.iter_mut().filter(|def| !def.is_dict_def) {
        boxer.env.clear();
        boxer.sources.clear();
        let span = def.expr.span();
        let expr = std::mem::replace(&mut def.expr, CoreExpr::Lit(CoreLit::Unit, span));
        def.expr = boxer.def_body(expr, workers.get(&def.binder.id));
    }
}

/// How a local variable is held.
#[derive(Debug, Clone, Copy)]
enum Slot {
    Raw(Identifier),
    Uniform,
    /// A uniform word holding an Int, with a raw copy made on demand.
    Source(usize),
}

struct Source {
    tagged: CoreBinder,
    raw: Option<CoreBinder>,
    /// Whether anything reads the uniform word itself, which rules out
    /// consuming it to make the raw copy.
    read_uniform: bool,
    /// A function parameter: its raw copy may consume it, which makes the
    /// parameter owned, so a caller's fresh box moves in.
    movable: bool,
    /// Whether its type says Int. A uniform parameter of another type is a
    /// source only for the raw reads Int operations already make of it.
    int: bool,
    /// A parameter something reads raw: its raw copy consumes it at entry,
    /// and each uniform use boxes that copy afresh.
    rebox: bool,
}

type Lets = Vec<(CoreBinder, CoreExpr)>;

struct Boxer<'a> {
    next_id: u32,
    globals: &'a HashSet<CoreBinderId>,
    workers: &'a WorkerMap,
    env: HashMap<CoreBinderId, Slot>,
    sources: Vec<Source>,
    /// What the function being lowered returns: a raw word from a worker
    /// whose result is raw, else the uniform word.
    result: Rep,
}

/// Whether `body`, of a function with `params`, reads the parameter `id` raw,
/// as boxing decides which parameters to consume at entry. `workers` says
/// which call arguments are raw.
// @KI-256: part b, a worker's parameter is raw only if its body reads it raw.
pub(crate) fn reads_param_raw(
    globals: &HashSet<CoreBinderId>,
    params: &[CoreBinder],
    body: &CoreExpr,
    id: CoreBinderId,
    workers: &WorkerMap,
) -> bool {
    let mut boxer = Boxer {
        next_id: 0,
        globals,
        workers,
        env: HashMap::new(),
        sources: Vec::new(),
        result: Rep::Uniform,
    };
    for param in params.iter().filter(|param| param.rep == FluxRep::IntRep) {
        boxer.bind(param);
    }
    boxer.reads_raw(body, id, true, &mut HashSet::new())
}

impl Boxer<'_> {
    fn def_body(&mut self, expr: CoreExpr, worker: Option<&WorkerAbi>) -> CoreExpr {
        match (expr, worker) {
            (CoreExpr::Lam { params, param_types, result_ty, body, span }, Some(worker)) => {
                self.worker(params, param_types, result_ty, *body, span, worker)
            }
            (CoreExpr::Lam { params, param_types, result_ty, body, span }, None) => {
                let mut lets = Vec::new();
                let lam = self.lam(params, param_types, result_ty, *body, span, &mut lets);
                wrap(lets, lam)
            }
            (other, _) => self.expr(other, Rep::Uniform),
        }
    }

    /// A worker (proposal 0209): its raw parameters stay `IntRep` binders,
    /// which its callers fill with raw words, and its body gives its result
    /// rep. Its other parameters are sources, as any function's are. A
    /// worker defines no lambda, so it captures nothing.
    // @KI-256: part b, raw Int workers for direct calls.
    fn worker(
        &mut self,
        mut params: Vec<CoreBinder>,
        param_types: Vec<Option<crate::core::CoreType>>,
        result_ty: Option<crate::core::CoreType>,
        body: CoreExpr,
        span: Span,
        worker: &WorkerAbi,
    ) -> CoreExpr {
        let mut sources = Vec::new();
        for (param, &raw) in params.iter_mut().zip(&worker.raw_params) {
            if raw {
                self.bind(param);
            } else if let Some(index) = self.param_source(param) {
                sources.push(index);
            }
        }
        for &index in &sources {
            let id = self.sources[index].tagged.id;
            let int = self.sources[index].int;
            self.sources[index].rebox = self.reads_raw(&body, id, int, &mut HashSet::new());
        }
        self.result = if worker.raw_result { Rep::Raw } else { Rep::Uniform };
        let body = self.expr(body, self.result);
        let body = self.with_raw_copies(&sources, body);
        self.result = Rep::Uniform;
        CoreExpr::Lam { params, param_types, result_ty, body: Box::new(body), span }
    }

    fn mint(&mut self, rep: FluxRep, name: Option<Identifier>) -> CoreBinder {
        let id = self.next_id;
        self.next_id += 1;
        let name = name.unwrap_or_else(|| Symbol::new(SYNTHETIC_NAMES + id));
        let binder = CoreBinder::with_rep(CoreBinderId(id), name, rep);
        self.bind(&binder);
        binder
    }

    fn slot(&self, var: &CoreVarRef) -> Slot {
        match var.binder {
            Some(id) if !self.globals.contains(&id) => {
                self.env.get(&id).copied().unwrap_or(Slot::Uniform)
            }
            _ => Slot::Uniform,
        }
    }

    fn bind(&mut self, binder: &CoreBinder) {
        let slot =
            if binder.rep == FluxRep::IntRep { Slot::Raw(binder.name) } else { Slot::Uniform };
        self.env.insert(binder.id, slot);
    }

    /// Retags an `IntRep` source binder as a uniform word, and returns the
    /// index of its source.
    fn source(&mut self, binder: &mut CoreBinder, movable: bool) -> Option<usize> {
        if binder.rep != FluxRep::IntRep {
            self.env.insert(binder.id, Slot::Uniform);
            return None;
        }
        binder.rep = FluxRep::TaggedRep;
        let index = self.new_source(*binder, movable);
        self.env.insert(binder.id, Slot::Source(index));
        Some(index)
    }

    /// A function parameter. A uniform one that `I*` operations read is an
    /// Int too, though its binder doesn't say so: its raw reads share one
    /// unbox at entry, as an `IntRep` parameter's do, so a parameter read
    /// only raw is owned and a self tail call passing a fresh box stays one.
    fn param_source(&mut self, binder: &mut CoreBinder) -> Option<usize> {
        if binder.rep != FluxRep::TaggedRep {
            return self.source(binder, true);
        }
        self.sources.push(Source {
            tagged: *binder,
            raw: None,
            read_uniform: false,
            movable: true,
            int: false,
            rebox: false,
        });
        let index = self.sources.len() - 1;
        self.env.insert(binder.id, Slot::Source(index));
        Some(index)
    }

    fn new_source(&mut self, tagged: CoreBinder, movable: bool) -> usize {
        self.sources.push(Source {
            tagged,
            raw: None,
            read_uniform: false,
            movable,
            int: true,
            rebox: false,
        });
        self.sources.len() - 1
    }

    fn raw_copy(&mut self, index: usize) -> CoreBinder {
        if let Some(raw) = self.sources[index].raw {
            return raw;
        }
        // A parameter read raw is consumed by its copy, which is then the
        // only binder a debugger can show the value by, so the copy takes
        // its name. Any other source stays alive and shows the value itself:
        // a second binder of the same name would show it twice.
        let source = &self.sources[index];
        let name = (source.movable && source.rebox).then_some(source.tagged.name);
        let raw = self.mint(FluxRep::IntRep, name);
        self.sources[index].raw = Some(raw);
        raw
    }

    fn uniform_read(&mut self, index: usize) -> CoreBinder {
        self.sources[index].read_uniform = true;
        self.sources[index].tagged
    }

    /// A source as a uniform word: the source itself, or a fresh box of its
    /// raw copy once that copy consumes it, bound in `lets`.
    fn uniform_word(&mut self, index: usize, span: Span, lets: &mut Lets) -> CoreBinder {
        if !self.sources[index].rebox {
            return self.uniform_read(index);
        }
        let raw = self.raw_copy(index);
        let boxed = self.mint(FluxRep::TaggedRep, None);
        lets.push((boxed, prim(CorePrimOp::BoxInt, CoreExpr::bound_var(&raw, span), span)));
        boxed
    }

    /// The variable `var` as `want`, binding a conversion in `lets` when it
    /// needs one.
    fn var_as(&mut self, var: CoreVarRef, span: Span, want: Rep, lets: &mut Lets) -> CoreExpr {
        match (self.slot(&var), want) {
            (Slot::Raw(_), Rep::Raw) | (Slot::Uniform, Rep::Uniform) => CoreExpr::Var { var, span },
            (Slot::Raw(_), Rep::Uniform) => {
                let boxed = self.mint(FluxRep::TaggedRep, None);
                lets.push((boxed, prim(CorePrimOp::BoxInt, CoreExpr::Var { var, span }, span)));
                CoreExpr::bound_var(&boxed, span)
            }
            (Slot::Uniform, Rep::Raw) => {
                let raw = self.mint(FluxRep::IntRep, None);
                lets.push((raw, prim(CorePrimOp::UnboxInt, CoreExpr::Var { var, span }, span)));
                CoreExpr::bound_var(&raw, span)
            }
            (Slot::Source(index), Rep::Raw) => {
                let raw = self.raw_copy(index);
                CoreExpr::bound_var(&raw, span)
            }
            (Slot::Source(index), Rep::Uniform) => {
                let tagged = self.uniform_word(index, span, lets);
                CoreExpr::bound_var(&tagged, span)
            }
        }
    }

    /// An argument: after ANF, a variable or a literal.
    fn atom(&mut self, expr: CoreExpr, want: Rep, lets: &mut Lets) -> CoreExpr {
        match expr {
            CoreExpr::Var { var, span } => self.var_as(var, span, want, lets),
            CoreExpr::Lit(..) => expr,
            other => self.expr(other, want),
        }
    }

    fn atoms(&mut self, args: Vec<CoreExpr>, want: Rep, lets: &mut Lets) -> Vec<CoreExpr> {
        args.into_iter().map(|arg| self.atom(arg, want, lets)).collect()
    }

    /// Whether a generic operator's arguments are all Ints, at least one of
    /// them a variable, so the Int operation can take its place.
    fn int_args(&self, args: &[CoreExpr]) -> bool {
        let mut any_var = false;
        let all_int = args.len() == 2
            && args.iter().all(|arg| match arg {
                CoreExpr::Lit(CoreLit::Int(_), _) => true,
                CoreExpr::Var { var, .. } => {
                    any_var = true;
                    match self.slot(var) {
                        Slot::Raw(_) => true,
                        Slot::Source(index) => self.sources[index].int,
                        Slot::Uniform => false,
                    }
                }
                _ => false,
            });
        all_int && any_var
    }

    /// The Int operation a generic operator becomes, if it does.
    fn typed_op(&self, op: CorePrimOp, args: &[CoreExpr]) -> CorePrimOp {
        match int_op(op) {
            Some(int) if self.int_args(args) => int,
            _ => op,
        }
    }

    /// `expr`, whose value is `have`, converted to `want`. `fresh` says
    /// whether Aether owns the value, so an unbox can consume it.
    fn convert(&mut self, expr: CoreExpr, have: Rep, want: Rep, fresh: bool) -> CoreExpr {
        let span = expr.span();
        match (have, want) {
            (Rep::Raw, Rep::Raw) | (Rep::Uniform, Rep::Uniform) => expr,
            (Rep::Raw, Rep::Uniform) => {
                let raw = self.mint(FluxRep::IntRep, None);
                let boxed = prim(CorePrimOp::BoxInt, CoreExpr::bound_var(&raw, span), span);
                let_in(raw, expr, boxed, span)
            }
            (Rep::Uniform, Rep::Raw) => {
                let tagged = self.mint(FluxRep::TaggedRep, None);
                let op = if fresh { CorePrimOp::UnboxIntMove } else { CorePrimOp::UnboxInt };
                let raw = prim(op, CoreExpr::bound_var(&tagged, span), span);
                let_in(tagged, expr, raw, span)
            }
        }
    }

    fn expr(&mut self, expr: CoreExpr, want: Rep) -> CoreExpr {
        match expr {
            CoreExpr::Var { var, span } => match (self.slot(&var), want) {
                (Slot::Raw(_), Rep::Uniform) => {
                    prim(CorePrimOp::BoxInt, CoreExpr::Var { var, span }, span)
                }
                (Slot::Uniform, Rep::Raw) => {
                    prim(CorePrimOp::UnboxInt, CoreExpr::Var { var, span }, span)
                }
                _ => {
                    let mut lets = Vec::new();
                    let var = self.var_as(var, span, want, &mut lets);
                    wrap(lets, var)
                }
            },
            CoreExpr::Lit(..) => expr,
            CoreExpr::Lam { params, param_types, result_ty, body, span } => {
                let mut lets = Vec::new();
                let lam = self.lam(params, param_types, result_ty, *body, span, &mut lets);
                wrap(lets, self.convert(lam, Rep::Uniform, want, true))
            }
            CoreExpr::App { func, args, span } => {
                let mut lets = Vec::new();
                // @KI-256: a worker takes its raw positions as raw words, and
                // may give a raw result.
                let worker = match func.as_ref() {
                    CoreExpr::Var { var, .. } => {
                        worker_call(self.workers, var.binder, args.len()).cloned()
                    }
                    _ => None,
                };
                let (args, have) = match worker {
                    Some(worker) => {
                        let args = args
                            .into_iter()
                            .zip(&worker.raw_params)
                            .map(|(arg, &raw)| {
                                let want = if raw { Rep::Raw } else { Rep::Uniform };
                                self.atom(arg, want, &mut lets)
                            })
                            .collect();
                        (args, if worker.raw_result { Rep::Raw } else { Rep::Uniform })
                    }
                    None => (self.atoms(args, Rep::Uniform, &mut lets), Rep::Uniform),
                };
                let fresh =
                    matches!(func.as_ref(), CoreExpr::Var { var, .. } if var.binder.is_some());
                let call = CoreExpr::App { func, args, span };
                wrap(lets, self.convert(call, have, want, fresh))
            }
            CoreExpr::Con { tag, fields, span } => {
                let mut lets = Vec::new();
                let fields = self.atoms(fields, Rep::Uniform, &mut lets);
                wrap(
                    lets,
                    self.convert(CoreExpr::Con { tag, fields, span }, Rep::Uniform, want, true),
                )
            }
            CoreExpr::PrimOp { op, args, span } => {
                let op = self.typed_op(op, &args);
                let arg_want = if takes_raw(op) { Rep::Raw } else { Rep::Uniform };
                let mut lets = Vec::new();
                let args = self.atoms(args, arg_want, &mut lets);
                let have = if gives_raw(op) { Rep::Raw } else { Rep::Uniform };
                let fresh = op == CorePrimOp::BoxInt;
                wrap(lets, self.convert(CoreExpr::PrimOp { op, args, span }, have, want, fresh))
            }
            CoreExpr::MemberAccess { object, member, span } => {
                let mut lets = Vec::new();
                let object = Box::new(self.atom(*object, Rep::Uniform, &mut lets));
                let read = CoreExpr::MemberAccess { object, member, span };
                wrap(lets, self.convert(read, Rep::Uniform, want, false))
            }
            CoreExpr::TupleField { object, index, span } => {
                let mut lets = Vec::new();
                let object = Box::new(self.atom(*object, Rep::Uniform, &mut lets));
                let read = CoreExpr::TupleField { object, index, span };
                wrap(lets, self.convert(read, Rep::Uniform, want, false))
            }
            // A `return` gives the function's result rep, whatever its
            // context wants, and control does not come back.
            CoreExpr::Return { value, span } => {
                let result = self.result;
                CoreExpr::Return { value: Box::new(self.expr(*value, result)), span }
            }
            CoreExpr::Perform { effect, operation, args, span } => {
                let mut lets = Vec::new();
                let args = self.atoms(args, Rep::Uniform, &mut lets);
                let perform = CoreExpr::Perform { effect, operation, args, span };
                wrap(lets, self.convert(perform, Rep::Uniform, want, false))
            }
            CoreExpr::Let { mut var, rhs, body, span } => {
                if var.rep == FluxRep::TaggedRep
                    && let CoreExpr::PrimOp { op, args, .. } = rhs.as_ref()
                    && int_op(*op).is_some()
                    && self.int_args(args)
                {
                    var.rep = primop_result_rep(&self.typed_op(*op, args));
                }
                // An Int a call or a read hands back stays the uniform word it
                // came as, and is unboxed only for its raw uses: a binder
                // that only goes back out (`let r = f(x); r`) must leave the
                // call last, or it is no longer a tail call.
                if var.rep == FluxRep::IntRep
                    && let Some(fresh) = self.uniform_producer(&rhs)
                {
                    let mut lets = Vec::new();
                    let rhs = self.rhs(*rhs, Rep::Uniform, &mut lets);
                    let source = self.source(&mut var, fresh);
                    let body = self.expr(*body, want);
                    let body = self.with_raw_copies(source.as_slice(), body);
                    return wrap(
                        lets,
                        CoreExpr::Let { var, rhs: Box::new(rhs), body: Box::new(body), span },
                    );
                }
                let rhs_want = if var.rep == FluxRep::IntRep { Rep::Raw } else { Rep::Uniform };
                let mut lets = Vec::new();
                let rhs = self.rhs(*rhs, rhs_want, &mut lets);
                self.bind(&var);
                let body = self.expr(*body, want);
                wrap(lets, CoreExpr::Let { var, rhs: Box::new(rhs), body: Box::new(body), span })
            }
            CoreExpr::LetRec { mut var, rhs, body, span } => {
                var.rep = uniform(var.rep);
                self.bind(&var);
                let mut lets = Vec::new();
                let rhs = self.rhs(*rhs, Rep::Uniform, &mut lets);
                let body = self.expr(*body, want);
                wrap(lets, CoreExpr::LetRec { var, rhs: Box::new(rhs), body: Box::new(body), span })
            }
            CoreExpr::LetRecGroup { bindings, body, span } => {
                let bindings: Vec<_> = bindings
                    .into_iter()
                    .map(|(mut binder, rhs)| {
                        binder.rep = uniform(binder.rep);
                        self.bind(&binder);
                        (binder, rhs)
                    })
                    .collect();
                let mut lets = Vec::new();
                let bindings = bindings
                    .into_iter()
                    .map(|(binder, rhs)| {
                        (binder, Box::new(self.rhs(*rhs, Rep::Uniform, &mut lets)))
                    })
                    .collect();
                let body = Box::new(self.expr(*body, want));
                wrap(lets, CoreExpr::LetRecGroup { bindings, body, span })
            }
            CoreExpr::Case { scrutinee, alts, join_ty, span } => {
                self.case(*scrutinee, alts, join_ty, span, want)
            }
            CoreExpr::Handle { body, effect, parameter, handlers, span } => {
                let mut lets = Vec::new();
                let parameter = parameter.map(|p| Box::new(self.expr(*p, Rep::Uniform)));
                let body = Box::new(self.expr(*body, Rep::Uniform));
                let handlers =
                    handlers.into_iter().map(|handler| self.clause(handler, &mut lets)).collect();
                let handle = CoreExpr::Handle { body, effect, parameter, handlers, span };
                wrap(lets, self.convert(handle, Rep::Uniform, want, false))
            }
        }
    }

    /// Whether `expr` gives a uniform word, and if so whether Aether owns it,
    /// so an unbox may consume it. A `let` chain gives what its tail gives.
    fn uniform_producer(&self, expr: &CoreExpr) -> Option<bool> {
        match expr {
            CoreExpr::App { func, args, .. } => match func.as_ref() {
                // @KI-256: a worker's raw result needs no unbox.
                CoreExpr::Var { var, .. }
                    if worker_call(self.workers, var.binder, args.len())
                        .is_some_and(|worker| worker.raw_result) =>
                {
                    None
                }
                CoreExpr::Var { var, .. } => Some(var.binder.is_some()),
                _ => Some(false),
            },
            CoreExpr::Con { .. } => Some(true),
            CoreExpr::PrimOp { op, args, .. } => {
                let op = self.typed_op(*op, args);
                (!gives_raw(op)).then_some(op == CorePrimOp::BoxInt)
            }
            CoreExpr::Perform { .. }
            | CoreExpr::Handle { .. }
            | CoreExpr::MemberAccess { .. }
            | CoreExpr::TupleField { .. } => Some(false),
            CoreExpr::Let { body, .. }
            | CoreExpr::LetRec { body, .. }
            | CoreExpr::LetRecGroup { body, .. } => self.uniform_producer(body),
            _ => None,
        }
    }

    /// A right-hand side. A lambda's capture boxes go in `lets`, before the
    /// binding, so a recursive binding keeps a lambda as its right-hand side.
    fn rhs(&mut self, rhs: CoreExpr, want: Rep, lets: &mut Lets) -> CoreExpr {
        match rhs {
            CoreExpr::Lam { params, param_types, result_ty, body, span } => {
                let lam = self.lam(params, param_types, result_ty, *body, span, lets);
                self.convert(lam, Rep::Uniform, want, true)
            }
            other => self.expr(other, want),
        }
    }

    fn case(
        &mut self,
        scrutinee: CoreExpr,
        alts: Vec<crate::core::CoreAlt>,
        join_ty: Option<crate::core::CoreType>,
        span: Span,
        want: Rep,
    ) -> CoreExpr {
        let mut lets = Vec::new();
        let scrutinee = if matches_structure(&alts) {
            self.atom(scrutinee, Rep::Uniform, &mut lets)
        } else {
            match scrutinee {
                // An Int matched against literals is read raw, so a parameter
                // matched and then counted down needs no uniform read.
                CoreExpr::Var { var, span } => match self.slot(&var) {
                    Slot::Source(index) if matches_int_literals(&alts) => {
                        CoreExpr::bound_var(&self.raw_copy(index), span)
                    }
                    Slot::Source(index) => {
                        CoreExpr::bound_var(&self.uniform_word(index, span, &mut lets), span)
                    }
                    _ => CoreExpr::Var { var, span },
                },
                other => self.expr(other, Rep::Uniform),
            }
        };
        let scrutinee_raw = matches!(
            &scrutinee,
            CoreExpr::Var { var, .. } if matches!(self.slot(var), Slot::Raw(_))
        );
        let alts = alts
            .into_iter()
            .map(|mut alt| {
                let mut sources = Vec::new();
                match &mut alt.pat {
                    CorePat::Var(binder) if scrutinee_raw => {
                        binder.rep = FluxRep::IntRep;
                        self.bind(binder);
                    }
                    pat => self.pattern(pat, &mut sources),
                }
                alt.guard = alt.guard.map(|guard| {
                    let guard = self.expr(guard, Rep::Uniform);
                    self.with_raw_copies(&sources, guard)
                });
                let rhs = self.expr(alt.rhs, want);
                alt.rhs = self.with_raw_copies(&sources, rhs);
                alt
            })
            .collect();
        wrap(lets, CoreExpr::Case { scrutinee: Box::new(scrutinee), alts, join_ty, span })
    }

    /// Binds a pattern's variables. Each one holds a uniform word: a field,
    /// or the scrutinee itself when it is uniform.
    fn pattern(&mut self, pat: &mut CorePat, sources: &mut Vec<usize>) {
        match pat {
            CorePat::Var(binder) => sources.extend(self.source(binder, false)),
            CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
                for field in fields {
                    self.pattern(field, sources);
                }
            }
            CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
        }
    }

    fn lam(
        &mut self,
        mut params: Vec<CoreBinder>,
        param_types: Vec<Option<crate::core::CoreType>>,
        result_ty: Option<crate::core::CoreType>,
        body: CoreExpr,
        span: Span,
        lets: &mut Lets,
    ) -> CoreExpr {
        let bound: Vec<_> = params.iter().map(|param| param.id).collect();
        let (restore, mut sources) = self.capture(&body, &bound, span, lets);
        // A lambda returns a uniform word, inside a worker too.
        let result = std::mem::replace(&mut self.result, Rep::Uniform);
        for param in &mut params {
            if let Some(index) = self.param_source(param) {
                let int = self.sources[index].int;
                self.sources[index].rebox =
                    self.reads_raw(&body, param.id, int, &mut HashSet::new());
                sources.push(index);
            }
        }
        let body = self.expr(body, Rep::Uniform);
        let body = self.with_raw_copies(&sources, body);
        self.env.extend(restore);
        self.result = result;
        CoreExpr::Lam { params, param_types, result_ty, body: Box::new(body), span }
    }

    fn clause(&mut self, mut handler: CoreHandler, lets: &mut Lets) -> CoreHandler {
        let bound: Vec<_> = handler
            .params
            .iter()
            .chain(handler.state.iter())
            .chain(std::iter::once(&handler.resume))
            .map(|binder| binder.id)
            .collect();
        let (restore, mut sources) = self.capture(&handler.body, &bound, handler.span, lets);
        // The clause's parameters are lent to it, so their raw copies borrow.
        for param in &mut handler.params {
            sources.extend(self.source(param, false));
        }
        if let Some(state) = &mut handler.state {
            sources.extend(self.source(state, false));
        }
        self.bind(&handler.resume);
        let body = std::mem::replace(&mut handler.body, CoreExpr::Lit(CoreLit::Unit, handler.span));
        let body = self.expr(body, Rep::Uniform);
        handler.body = self.with_raw_copies(&sources, body);
        self.env.extend(restore);
        handler
    }

    /// Makes the Ints a closure body reads from outside into sources of its
    /// own. A raw Int is boxed before the closure (in `lets`), since the
    /// closure's environment holds uniform words. Returns the slots to
    /// restore after the body, and the new sources.
    fn capture(
        &mut self,
        body: &CoreExpr,
        bound: &[CoreBinderId],
        span: Span,
        lets: &mut Lets,
    ) -> (Vec<(CoreBinderId, Slot)>, Vec<usize>) {
        let mut free: Vec<_> = free_locals(body)
            .into_iter()
            .filter(|id| !bound.contains(id) && !self.globals.contains(id))
            .collect();
        free.sort();
        let mut restore = Vec::new();
        let mut sources = Vec::new();
        for id in free {
            let Some(&slot) = self.env.get(&id) else {
                continue;
            };
            let tagged = match slot {
                Slot::Uniform => continue,
                // The closure holds the parameter itself, as any uniform word.
                Slot::Source(outer) if !self.sources[outer].int && !self.sources[outer].rebox => {
                    self.uniform_read(outer);
                    restore.push((id, slot));
                    self.env.insert(id, Slot::Uniform);
                    continue;
                }
                Slot::Raw(name) => {
                    let boxed = self.mint(FluxRep::TaggedRep, Some(name));
                    let raw = CoreExpr::Var { var: CoreVarRef { name, binder: Some(id) }, span };
                    lets.push((boxed, prim(CorePrimOp::BoxInt, raw, span)));
                    boxed
                }
                Slot::Source(outer) => self.uniform_word(outer, span, lets),
            };
            let index = self.new_source(tagged, false);
            if let Slot::Source(outer) = slot {
                self.sources[index].int = self.sources[outer].int;
            }
            restore.push((id, slot));
            self.env.insert(id, Slot::Source(index));
            sources.push(index);
        }
        (restore, sources)
    }

    /// Whether `expr` reads the variable `id` raw outside the functions it
    /// defines: as an argument of an Int operation, of a generic one that
    /// becomes an Int operation (when `int` says the variable is an Int), or
    /// as a scrutinee matched against Int literals. `ints` collects the raw
    /// locals seen on the way. A wrong answer costs a rebox, never a wrong
    /// program.
    fn reads_raw(
        &self,
        expr: &CoreExpr,
        id: CoreBinderId,
        int: bool,
        ints: &mut HashSet<CoreBinderId>,
    ) -> bool {
        let is_var =
            |e: &CoreExpr| matches!(e, CoreExpr::Var { var, .. } if var.binder == Some(id));
        match expr {
            CoreExpr::Var { .. } | CoreExpr::Lit(..) | CoreExpr::Lam { .. } => false,
            CoreExpr::PrimOp { op, args, .. } => {
                let int_arg = |e: &CoreExpr| match e {
                    CoreExpr::Lit(CoreLit::Int(_), _) => true,
                    CoreExpr::Var { var, .. } => {
                        var.binder == Some(id)
                            || var.binder.is_some_and(|b| ints.contains(&b))
                            || matches!(self.slot(var), Slot::Raw(_))
                            || matches!(self.slot(var), Slot::Source(i) if self.sources[i].int)
                    }
                    _ => false,
                };
                let raw_op = takes_raw(*op)
                    || (int
                        && int_op(*op).is_some()
                        && args.len() == 2
                        && args.iter().all(int_arg));
                (raw_op && args.iter().any(is_var))
                    || args.iter().any(|arg| self.reads_raw(arg, id, int, ints))
            }
            CoreExpr::App { func, args, .. } => {
                // @KI-256: a worker takes its raw positions as raw words.
                let raw_arg = match func.as_ref() {
                    CoreExpr::Var { var, .. } => worker_call(self.workers, var.binder, args.len())
                        .is_some_and(|abi| {
                            args.iter().zip(&abi.raw_params).any(|(arg, &raw)| raw && is_var(arg))
                        }),
                    _ => false,
                };
                raw_arg
                    || self.reads_raw(func, id, int, ints)
                    || args.iter().any(|arg| self.reads_raw(arg, id, int, ints))
            }
            CoreExpr::Con { fields: args, .. } | CoreExpr::Perform { args, .. } => {
                args.iter().any(|arg| self.reads_raw(arg, id, int, ints))
            }
            CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
                self.reads_raw(object, id, int, ints)
            }
            CoreExpr::Return { value, .. } => self.reads_raw(value, id, int, ints),
            CoreExpr::Let { var, rhs, body, .. } => {
                let in_rhs = self.reads_raw(rhs, id, int, ints);
                if var.rep == FluxRep::IntRep {
                    ints.insert(var.id);
                }
                in_rhs || self.reads_raw(body, id, int, ints)
            }
            CoreExpr::LetRec { rhs, body, .. } => {
                self.reads_raw(rhs, id, int, ints) || self.reads_raw(body, id, int, ints)
            }
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                bindings.iter().any(|(_, rhs)| self.reads_raw(rhs, id, int, ints))
                    || self.reads_raw(body, id, int, ints)
            }
            CoreExpr::Case { scrutinee, alts, .. } => {
                (is_var(scrutinee) && matches_int_literals(alts))
                    || self.reads_raw(scrutinee, id, int, ints)
                    || alts.iter().any(|alt| {
                        alt.guard.as_ref().is_some_and(|guard| self.reads_raw(guard, id, int, ints))
                            || self.reads_raw(&alt.rhs, id, int, ints)
                    })
            }
            // Handler clauses are functions of their own.
            CoreExpr::Handle { body, parameter, .. } => {
                self.reads_raw(body, id, int, ints)
                    || parameter.as_ref().is_some_and(|p| self.reads_raw(p, id, int, ints))
            }
        }
    }

    /// `body` after the raw copies its sources needed. A copy consumes its
    /// source when nothing else reads it and the source may be moved.
    fn with_raw_copies(&mut self, sources: &[usize], body: CoreExpr) -> CoreExpr {
        let span = body.span();
        let mut body = body;
        for &index in sources.iter().rev() {
            let source = &mut self.sources[index];
            let Some(raw) = source.raw.take() else {
                continue;
            };
            // @KI-148: consuming the parameter makes it owned, so a literal a
            // self tail call passes moves in and the call stays a jump.
            let op = if source.movable && !source.read_uniform {
                CorePrimOp::UnboxIntMove
            } else {
                CorePrimOp::UnboxInt
            };
            let tagged = CoreExpr::bound_var(&source.tagged, span);
            body = let_in(raw, prim(op, tagged, span), body, span);
        }
        body
    }
}

fn matches_int_literals(alts: &[crate::core::CoreAlt]) -> bool {
    alts.iter().any(|alt| matches!(alt.pat, CorePat::Lit(CoreLit::Int(_))))
}

fn uniform(rep: FluxRep) -> FluxRep {
    if rep == FluxRep::IntRep { FluxRep::TaggedRep } else { rep }
}

fn prim(op: CorePrimOp, arg: CoreExpr, span: Span) -> CoreExpr {
    CoreExpr::PrimOp { op, args: vec![arg], span }
}

fn let_in(var: CoreBinder, rhs: CoreExpr, body: CoreExpr, span: Span) -> CoreExpr {
    CoreExpr::Let { var, rhs: Box::new(rhs), body: Box::new(body), span }
}

fn wrap(lets: Lets, body: CoreExpr) -> CoreExpr {
    let span = body.span();
    lets.into_iter().rev().fold(body, |body, (var, rhs)| let_in(var, rhs, body, span))
}

#[cfg(test)]
mod tests;
