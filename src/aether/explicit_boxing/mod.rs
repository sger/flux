//! Makes every conversion between a raw Int and a uniform word explicit,
//! before borrow inference and Dup/Drop insertion, so that Aether sees every
//! Int box (Lean's ExplicitBoxing, run before its RC pass).
//!
//! A binder with `FluxRep::IntRep` holds a raw Int. Every other position
//! takes the uniform word: call arguments and results, fields, captures,
//! and the arguments of every primop but Int arithmetic. Natively a raw Int
//! has all 64 bits and its word is inline or a heap box; on the VM `BoxInt`
//! and the unboxes are copies.
//!
//! A parameter, pattern field, handler parameter or capture that holds an
//! Int stays a uniform word (a *source*). Its raw copy is made once, at the
//! top of the scope, and only when something needs it raw. A field's
//! uniform uses read the source itself, so a field passed on unchanged is
//! not reboxed. A parameter read raw is consumed by its unbox instead, and
//! each uniform use gets a fresh box: reading the parameter's own word would
//! have Aether count it, a copy per use and natively an unwind cleanup
//! around every call it is live across. A Float parameter is borrowed
//! instead, as a field is (proposal 0210): a Float's box is a heap cell, so
//! a fresh one per use would cost an allocation each.

pub(crate) mod check;
pub(crate) mod reps;

use std::collections::{HashMap, HashSet};

pub(crate) use reps::ConstructorRaw;
use reps::{
    Rep, boxes, call_raw, field_rep, free_locals, gives, lit_kind, literal_kind, matches_structure,
    tag_raw, takes,
};

use crate::core::{
    CoreBinder, CoreBinderId, CoreExpr, CoreHandler, CoreLit, CorePat, CorePrimOp, CoreProgram,
    CoreVarRef, FluxRep, RawKind, passes::primop_result_rep,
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
    ctor_raw: &ConstructorRaw,
) -> Result<(), Diagnostic> {
    explicit_boxing(program, workers, ctor_raw);
    if !crate::shared::verify_each::is_active() {
        return Ok(());
    }
    crate::core::passes::core_lint_stage(
        program,
        PASS,
        crate::core::passes::lint::LintFlags::AFTER_BOXING,
        interner,
    )?;
    check::check_program(program, workers, ctor_raw).map_err(|violations| {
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

/// Makes every Int and Float box and unbox in `program` explicit.
/// Dictionaries are left alone, since later passes match their shape, but a
/// Float in one is a box, so its binders are retagged `BoxedRep`: a
/// `FloatRep` binder is raw, and uncounted, everywhere. `ctor_raw` says
/// which constructor fields take and give raw Floats.
pub(crate) fn explicit_boxing(
    program: &mut CoreProgram,
    workers: &WorkerMap,
    ctor_raw: &ConstructorRaw,
) {
    let globals: HashSet<CoreBinderId> = program.defs.iter().map(|def| def.binder.id).collect();
    let mut boxer = Boxer {
        next_id: reps::next_binder_id(program),
        globals: &globals,
        workers,
        ctor_raw,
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
    for def in program.defs.iter_mut().filter(|def| def.is_dict_def) {
        reps::binders_mut(&mut def.expr, &mut |binder| {
            if binder.rep() == FluxRep::FloatRep {
                binder.set_rep(FluxRep::BoxedRep);
            }
        });
    }
}

/// How a local variable is held.
#[derive(Debug, Clone, Copy)]
enum Slot {
    Raw(RawKind, Identifier),
    Uniform,
    /// A uniform word holding an Int or a Float, with a raw copy made on
    /// demand.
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
    /// The raw word its type says it holds. A uniform parameter of another
    /// type is a source only for the raw reads Int operations already make
    /// of it, so its raw copy is an Int.
    kind: Option<RawKind>,
    /// A parameter something reads raw: its raw copy consumes it at entry,
    /// and each uniform use boxes that copy afresh.
    rebox: bool,
}

type Lets = Vec<(CoreBinder, CoreExpr)>;

struct Boxer<'a> {
    next_id: u32,
    globals: &'a HashSet<CoreBinderId>,
    workers: &'a WorkerMap,
    ctor_raw: &'a ConstructorRaw,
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
    ctor_raw: &ConstructorRaw,
) -> bool {
    let mut boxer = Boxer {
        next_id: 0,
        globals,
        workers,
        ctor_raw,
        env: HashMap::new(),
        sources: Vec::new(),
        result: Rep::Uniform,
    };
    for param in params.iter().filter(|param| param.rep().raw_kind().is_some()) {
        boxer.bind(param);
    }
    let kind = params.iter().find(|param| param.id == id).and_then(|param| param.rep().raw_kind());
    boxer.reads_raw(body, id, kind, &mut HashMap::new())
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
            if raw.is_some() {
                self.bind(param);
            } else if let Some(index) = self.param_source(param) {
                sources.push(index);
            }
        }
        for &index in &sources {
            let id = self.sources[index].tagged.id;
            let kind = self.sources[index].kind;
            self.sources[index].rebox =
                self.sources[index].movable && self.reads_raw(&body, id, kind, &mut HashMap::new());
        }
        self.result = Rep::of(worker.raw_result);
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
        let slot = match binder.rep().raw_kind() {
            Some(kind) => Slot::Raw(kind, binder.name),
            None => Slot::Uniform,
        };
        self.env.insert(binder.id, slot);
    }

    /// Retags a source binder of a raw kind as a uniform word, and returns
    /// the index of its source.
    fn source(&mut self, binder: &mut CoreBinder, movable: bool) -> Option<usize> {
        let Some(kind) = binder.rep().raw_kind() else {
            self.env.insert(binder.id, Slot::Uniform);
            return None;
        };
        binder.set_rep(kind.uniform_rep());
        // A Float parameter stays borrowed (proposal 0210): consuming it
        // would rebox each uniform use, a heap box where an Int's is a
        // shift, and would change the borrow signature interfaces carry.
        let movable = movable && kind == RawKind::Int;
        let index = self.new_source(*binder, movable, Some(kind));
        self.env.insert(binder.id, Slot::Source(index));
        Some(index)
    }

    /// A function parameter. A uniform one that `I*` operations read is an
    /// Int too, though its binder doesn't say so: its raw reads share one
    /// unbox at entry, as an `IntRep` parameter's do, so a parameter read
    /// only raw is owned and a self tail call passing a fresh box stays one.
    fn param_source(&mut self, binder: &mut CoreBinder) -> Option<usize> {
        if binder.rep() != FluxRep::TaggedRep {
            return self.source(binder, true);
        }
        self.sources.push(Source {
            tagged: *binder,
            raw: None,
            read_uniform: false,
            movable: true,
            kind: None,
            rebox: false,
        });
        let index = self.sources.len() - 1;
        self.env.insert(binder.id, Slot::Source(index));
        Some(index)
    }

    fn new_source(&mut self, tagged: CoreBinder, movable: bool, kind: Option<RawKind>) -> usize {
        self.sources.push(Source {
            tagged,
            raw: None,
            read_uniform: false,
            movable,
            kind,
            rebox: false,
        });
        self.sources.len() - 1
    }

    /// The kind of a source's raw copy.
    fn raw_kind(&self, index: usize) -> RawKind {
        self.sources[index].kind.unwrap_or(RawKind::Int)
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
        let raw = self.mint(self.raw_kind(index).rep(), name);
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
        let kind = self.raw_kind(index);
        let boxed = self.mint(kind.uniform_rep(), None);
        lets.push((boxed, prim(kind.box_op(), CoreExpr::bound_var(&raw, span), span)));
        boxed
    }

    /// The variable `var` as `want`, binding a conversion in `lets` when it
    /// needs one.
    fn var_as(&mut self, var: CoreVarRef, span: Span, want: Rep, lets: &mut Lets) -> CoreExpr {
        match (self.slot(&var), want) {
            (Slot::Uniform, Rep::Uniform) => CoreExpr::Var { var, span },
            (Slot::Raw(have, _), Rep::Raw(want)) if have == want => CoreExpr::Var { var, span },
            (Slot::Raw(kind, _), _) => {
                let boxed = self.mint(kind.uniform_rep(), None);
                lets.push((boxed, prim(kind.box_op(), CoreExpr::Var { var, span }, span)));
                self.unbox_as(boxed, span, want, lets)
            }
            (Slot::Uniform, Rep::Raw(kind)) => {
                let raw = self.mint(kind.rep(), None);
                lets.push((raw, prim(kind.unbox_op(false), CoreExpr::Var { var, span }, span)));
                CoreExpr::bound_var(&raw, span)
            }
            (Slot::Source(index), Rep::Raw(kind)) if kind == self.raw_kind(index) => {
                let raw = self.raw_copy(index);
                CoreExpr::bound_var(&raw, span)
            }
            (Slot::Source(index), _) => {
                let tagged = self.uniform_word(index, span, lets);
                self.unbox_as(tagged, span, want, lets)
            }
        }
    }

    /// The uniform word `tagged` as `want`: itself, or a borrowing unbox
    /// bound in `lets`. A source read as a raw word of another kind than its
    /// own takes this path, as a raw word of the wrong kind would: neither
    /// happens in a program that type checks.
    fn unbox_as(&mut self, tagged: CoreBinder, span: Span, want: Rep, lets: &mut Lets) -> CoreExpr {
        let Rep::Raw(kind) = want else {
            return CoreExpr::bound_var(&tagged, span);
        };
        let raw = self.mint(kind.rep(), None);
        lets.push((raw, prim(kind.unbox_op(false), CoreExpr::bound_var(&tagged, span), span)));
        CoreExpr::bound_var(&raw, span)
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

    /// A constructor's fields: its last `raw` raw Floats, the rest uniform.
    fn fields(&mut self, fields: Vec<CoreExpr>, raw: u8, lets: &mut Lets) -> Vec<CoreExpr> {
        let count = fields.len();
        fields
            .into_iter()
            .enumerate()
            .map(|(index, field)| self.atom(field, field_rep(raw, count, index), lets))
            .collect()
    }

    /// The kind of raw word a generic operator's arguments all are, at least
    /// one of them a variable, so the typed operation can take its place.
    fn raw_args(&self, args: &[CoreExpr]) -> Option<RawKind> {
        let mut kind = None;
        let mut any_var = false;
        for arg in args {
            let arg_kind = match arg {
                CoreExpr::Lit(lit, _) => lit_kind(lit)?,
                CoreExpr::Var { var, .. } => {
                    any_var = true;
                    match self.slot(var) {
                        Slot::Raw(kind, _) => kind,
                        Slot::Source(index) => self.sources[index].kind?,
                        Slot::Uniform => return None,
                    }
                }
                _ => return None,
            };
            if kind.is_some_and(|kind| kind != arg_kind) {
                return None;
            }
            kind = Some(arg_kind);
        }
        if any_var { kind } else { None }
    }

    /// The typed operation a generic operator becomes, if it does.
    fn typed_op(&self, op: CorePrimOp, args: &[CoreExpr]) -> CorePrimOp {
        self.raw_args(args).and_then(|kind| reps::typed_op(op, kind, args.len())).unwrap_or(op)
    }

    /// `expr`, whose value is `have`, converted to `want`. `fresh` says
    /// whether Aether owns the value, so an unbox can consume it.
    fn convert(&mut self, expr: CoreExpr, have: Rep, want: Rep, fresh: bool) -> CoreExpr {
        let span = expr.span();
        match (have, want) {
            (Rep::Uniform, Rep::Uniform) => expr,
            (Rep::Raw(have), Rep::Raw(want)) if have == want => expr,
            (Rep::Raw(kind), Rep::Uniform) => {
                let raw = self.mint(kind.rep(), None);
                let boxed = prim(kind.box_op(), CoreExpr::bound_var(&raw, span), span);
                let_in(raw, expr, boxed, span)
            }
            (Rep::Uniform, Rep::Raw(kind)) => {
                let tagged = self.mint(kind.uniform_rep(), None);
                let raw = prim(kind.unbox_op(fresh), CoreExpr::bound_var(&tagged, span), span);
                let_in(tagged, expr, raw, span)
            }
            // Raw words of two kinds: see `unbox_as`.
            (Rep::Raw(_), Rep::Raw(_)) => {
                let boxed = self.convert(expr, have, Rep::Uniform, fresh);
                self.convert(boxed, Rep::Uniform, want, true)
            }
        }
    }

    fn expr(&mut self, expr: CoreExpr, want: Rep) -> CoreExpr {
        match expr {
            CoreExpr::Var { var, span } => match (self.slot(&var), want) {
                (Slot::Raw(kind, _), Rep::Uniform) => {
                    prim(kind.box_op(), CoreExpr::Var { var, span }, span)
                }
                (Slot::Uniform, Rep::Raw(kind)) => {
                    prim(kind.unbox_op(false), CoreExpr::Var { var, span }, span)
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
                            .map(|(arg, &raw)| self.atom(arg, Rep::of(raw), &mut lets))
                            .collect();
                        (args, Rep::of(worker.raw_result))
                    }
                    None => {
                        let raw = call_raw(self.ctor_raw, &func);
                        (self.fields(args, raw, &mut lets), Rep::Uniform)
                    }
                };
                let fresh =
                    matches!(func.as_ref(), CoreExpr::Var { var, .. } if var.binder.is_some());
                let call = CoreExpr::App { func, args, span };
                wrap(lets, self.convert(call, have, want, fresh))
            }
            CoreExpr::Con { tag, fields, span } => {
                let mut lets = Vec::new();
                let raw = tag_raw(self.ctor_raw, &tag);
                let fields = self.fields(fields, raw, &mut lets);
                wrap(
                    lets,
                    self.convert(CoreExpr::Con { tag, fields, span }, Rep::Uniform, want, true),
                )
            }
            CoreExpr::PrimOp { op, args, span } => {
                let op = self.typed_op(op, &args);
                let mut lets = Vec::new();
                let args = self.atoms(args, Rep::of(takes(op)), &mut lets);
                let have = Rep::of(gives(op));
                let fresh = boxes(op);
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
            CoreExpr::TyLam { expr, .. }
            | CoreExpr::TyApp { expr, .. }
            | CoreExpr::Typed { expr, .. } => self.expr(*expr, want),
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
                if var.rep() == FluxRep::TaggedRep
                    && let CoreExpr::PrimOp { op, args, .. } = rhs.as_ref()
                {
                    let typed = self.typed_op(*op, args);
                    if typed != *op {
                        var.set_rep(primop_result_rep(&typed));
                    }
                }
                // A worker's raw result stays raw, where the call's own type
                // is unknown and its binder is a tagged word.
                if var.rep() == FluxRep::TaggedRep
                    && let Some(kind) = self.raw_call_result(&rhs)
                {
                    var.set_rep(kind.rep());
                }
                // An Int or Float a call or a read hands back stays the
                // uniform word it came as, and is unboxed only for its raw
                // uses: a binder that only goes back out (`let r = f(x); r`)
                // must leave the call last, or it is no longer a tail call.
                if var.rep().raw_kind().is_some()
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
                let rhs_want = Rep::of(var.rep().raw_kind());
                let mut lets = Vec::new();
                let rhs = self.rhs(*rhs, rhs_want, &mut lets);
                self.bind(&var);
                let body = self.expr(*body, want);
                wrap(lets, CoreExpr::Let { var, rhs: Box::new(rhs), body: Box::new(body), span })
            }
            CoreExpr::LetRec { mut var, rhs, body, span } => {
                var.set_rep(uniform(var.rep()));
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
                        binder.set_rep(uniform(binder.rep()));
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

    /// The raw word `expr` gives when its tail is a full call of a worker
    /// whose result is raw.
    fn raw_call_result(&self, expr: &CoreExpr) -> Option<RawKind> {
        match expr {
            CoreExpr::App { func, args, .. } => match func.as_ref() {
                CoreExpr::Var { var, .. } => {
                    worker_call(self.workers, var.binder, args.len())?.raw_result
                }
                _ => None,
            },
            CoreExpr::Let { body, .. }
            | CoreExpr::LetRec { body, .. }
            | CoreExpr::LetRecGroup { body, .. } => self.raw_call_result(body),
            _ => None,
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
                        .is_some_and(|worker| worker.raw_result.is_some()) =>
                {
                    None
                }
                CoreExpr::Var { var, .. } => Some(var.binder.is_some()),
                _ => Some(false),
            },
            CoreExpr::Con { .. } => Some(true),
            CoreExpr::PrimOp { op, args, .. } => {
                let op = self.typed_op(*op, args);
                gives(op).is_none().then_some(boxes(op))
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
                // An Int or Float matched against literals is read raw, so a
                // parameter matched and then counted down needs no uniform
                // read.
                CoreExpr::Var { var, span } => match self.slot(&var) {
                    Slot::Source(index) if literal_kind(&alts) == Some(self.raw_kind(index)) => {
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
        let scrutinee_kind = match &scrutinee {
            CoreExpr::Var { var, .. } => match self.slot(var) {
                Slot::Raw(kind, _) => Some(kind),
                _ => None,
            },
            _ => None,
        };
        let alts = alts
            .into_iter()
            .map(|mut alt| {
                let mut sources = Vec::new();
                match (&mut alt.pat, scrutinee_kind) {
                    (CorePat::Var(binder), Some(kind)) => {
                        binder.set_rep(kind.rep());
                        self.bind(binder);
                    }
                    (pat, _) => self.pattern(pat, &mut sources),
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
    /// or the scrutinee itself when it is uniform. A raw Float field binds
    /// the raw word the cell holds. A wildcard there gets a raw binder of
    /// its own, so drop specialization, which names every field it
    /// releases, never names that one as a counted word.
    fn pattern(&mut self, pat: &mut CorePat, sources: &mut Vec<usize>) {
        match pat {
            CorePat::Var(binder) => sources.extend(self.source(binder, false)),
            CorePat::Con { tag, fields } => {
                let raw = tag_raw(self.ctor_raw, tag);
                let count = fields.len();
                for (index, field) in fields.iter_mut().enumerate() {
                    match (field_rep(raw, count, index), field) {
                        (Rep::Raw(_), CorePat::Var(binder)) => {
                            binder.set_rep(FluxRep::FloatRep);
                            self.bind(binder);
                        }
                        (Rep::Raw(_), field @ CorePat::Wildcard) => {
                            *field = CorePat::Var(self.mint(FluxRep::FloatRep, None));
                        }
                        (Rep::Raw(_), _) => {}
                        (Rep::Uniform, field) => self.pattern(field, sources),
                    }
                }
            }
            CorePat::Tuple(fields) => {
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
                let kind = self.sources[index].kind;
                self.sources[index].rebox = self.sources[index].movable
                    && self.reads_raw(&body, param.id, kind, &mut HashMap::new());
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
            let kind = match slot {
                Slot::Raw(kind, _) => Some(kind),
                Slot::Source(outer) => self.sources[outer].kind,
                Slot::Uniform => None,
            };
            let tagged = match slot {
                Slot::Uniform => continue,
                // The closure holds the parameter itself, as any uniform word.
                Slot::Source(outer)
                    if self.sources[outer].kind.is_none() && !self.sources[outer].rebox =>
                {
                    self.uniform_read(outer);
                    restore.push((id, slot));
                    self.env.insert(id, Slot::Uniform);
                    continue;
                }
                Slot::Raw(raw_kind, name) => {
                    let boxed = self.mint(raw_kind.uniform_rep(), Some(name));
                    let raw = CoreExpr::Var { var: CoreVarRef { name, binder: Some(id) }, span };
                    lets.push((boxed, prim(raw_kind.box_op(), raw, span)));
                    boxed
                }
                Slot::Source(outer) => self.uniform_word(outer, span, lets),
            };
            let index = self.new_source(tagged, false, kind);
            restore.push((id, slot));
            self.env.insert(id, Slot::Source(index));
            sources.push(index);
        }
        (restore, sources)
    }

    /// Whether `expr` reads the variable `id` raw outside the functions it
    /// defines: as an argument of an operation that takes its raw kind, of a
    /// generic one that becomes such an operation (when `kind`, the type's
    /// raw kind, says the variable is one), of a worker's raw position, or as
    /// a scrutinee matched against literals. A variable with no `kind` is
    /// read raw only as an Int. `locals` collects the raw locals seen on the
    /// way. A wrong answer costs a rebox, never a wrong program.
    fn reads_raw(
        &self,
        expr: &CoreExpr,
        id: CoreBinderId,
        kind: Option<RawKind>,
        locals: &mut HashMap<CoreBinderId, RawKind>,
    ) -> bool {
        let read_as = kind.unwrap_or(RawKind::Int);
        let is_var =
            |e: &CoreExpr| matches!(e, CoreExpr::Var { var, .. } if var.binder == Some(id));
        match expr {
            CoreExpr::Var { .. } | CoreExpr::Lit(..) | CoreExpr::Lam { .. } => false,
            CoreExpr::PrimOp { op, args, .. } => {
                let arg_kind = |e: &CoreExpr| match e {
                    CoreExpr::Lit(lit, _) => lit_kind(lit),
                    CoreExpr::Var { var, .. } if var.binder == Some(id) => kind,
                    CoreExpr::Var { var, .. } => match var.binder.and_then(|b| locals.get(&b)) {
                        Some(&local) => Some(local),
                        None => match self.slot(var) {
                            Slot::Raw(kind, _) => Some(kind),
                            Slot::Source(i) => self.sources[i].kind,
                            Slot::Uniform => None,
                        },
                    },
                    _ => None,
                };
                let typed = kind.is_some_and(|kind| {
                    reps::typed_op(*op, kind, args.len()).is_some()
                        && args.iter().all(|arg| arg_kind(arg) == Some(kind))
                });
                let raw_op = takes(*op) == Some(read_as) || typed;
                (raw_op && args.iter().any(is_var))
                    || args.iter().any(|arg| self.reads_raw(arg, id, kind, locals))
            }
            CoreExpr::App { func, args, .. } => {
                // @KI-256: a worker takes its raw positions as raw words.
                let raw_arg = match func.as_ref() {
                    CoreExpr::Var { var, .. } => worker_call(self.workers, var.binder, args.len())
                        .is_some_and(|abi| {
                            args.iter()
                                .zip(&abi.raw_params)
                                .any(|(arg, &raw)| raw == Some(read_as) && is_var(arg))
                        }),
                    _ => false,
                };
                let raw_field =
                    self.reads_raw_field(args, call_raw(self.ctor_raw, func), read_as, id);
                raw_arg
                    || raw_field
                    || self.reads_raw(func, id, kind, locals)
                    || args.iter().any(|arg| self.reads_raw(arg, id, kind, locals))
            }
            CoreExpr::Con { tag, fields, .. } => {
                self.reads_raw_field(fields, tag_raw(self.ctor_raw, tag), read_as, id)
                    || fields.iter().any(|arg| self.reads_raw(arg, id, kind, locals))
            }
            CoreExpr::Perform { args, .. } => {
                args.iter().any(|arg| self.reads_raw(arg, id, kind, locals))
            }
            CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
                self.reads_raw(object, id, kind, locals)
            }
            CoreExpr::Return { value, .. }
            | CoreExpr::TyLam { expr: value, .. }
            | CoreExpr::TyApp { expr: value, .. }
            | CoreExpr::Typed { expr: value, .. } => self.reads_raw(value, id, kind, locals),
            CoreExpr::Let { var, rhs, body, .. } => {
                let in_rhs = self.reads_raw(rhs, id, kind, locals);
                if let Some(local) = var.rep().raw_kind() {
                    locals.insert(var.id, local);
                }
                in_rhs || self.reads_raw(body, id, kind, locals)
            }
            CoreExpr::LetRec { rhs, body, .. } => {
                self.reads_raw(rhs, id, kind, locals) || self.reads_raw(body, id, kind, locals)
            }
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                bindings.iter().any(|(_, rhs)| self.reads_raw(rhs, id, kind, locals))
                    || self.reads_raw(body, id, kind, locals)
            }
            CoreExpr::Case { scrutinee, alts, .. } => {
                (is_var(scrutinee) && literal_kind(alts) == Some(read_as))
                    || self.reads_raw(scrutinee, id, kind, locals)
                    || alts.iter().any(|alt| {
                        alt.guard
                            .as_ref()
                            .is_some_and(|guard| self.reads_raw(guard, id, kind, locals))
                            || self.reads_raw(&alt.rhs, id, kind, locals)
                    })
            }
            // Handler clauses are functions of their own.
            CoreExpr::Handle { body, parameter, .. } => {
                self.reads_raw(body, id, kind, locals)
                    || parameter.as_ref().is_some_and(|p| self.reads_raw(p, id, kind, locals))
            }
        }
    }

    /// Whether a constructor of `fields`, its last `raw` raw Floats, reads
    /// the variable `id` raw as `read_as`.
    fn reads_raw_field(
        &self,
        fields: &[CoreExpr],
        raw: u8,
        read_as: RawKind,
        id: CoreBinderId,
    ) -> bool {
        read_as == RawKind::Float
            && fields.iter().enumerate().any(|(index, field)| {
                field_rep(raw, fields.len(), index) != Rep::Uniform
                    && matches!(field, CoreExpr::Var { var, .. } if var.binder == Some(id))
            })
    }

    /// `body` after the raw copies its sources needed. A copy consumes its
    /// source when nothing else reads it and the source may be moved.
    fn with_raw_copies(&mut self, sources: &[usize], body: CoreExpr) -> CoreExpr {
        let span = body.span();
        let mut body = body;
        for &index in sources.iter().rev() {
            let kind = self.raw_kind(index);
            let source = &mut self.sources[index];
            let Some(raw) = source.raw.take() else {
                continue;
            };
            // @KI-148: consuming the parameter makes it owned, so a literal a
            // self tail call passes moves in and the call stays a jump.
            let op = kind.unbox_op(source.movable && !source.read_uniform);
            let tagged = CoreExpr::bound_var(&source.tagged, span);
            body = let_in(raw, prim(op, tagged, span), body, span);
        }
        body
    }
}

/// The rep of a binder that must hold a uniform word.
fn uniform(rep: FluxRep) -> FluxRep {
    rep.raw_kind().map_or(rep, RawKind::uniform_rep)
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
