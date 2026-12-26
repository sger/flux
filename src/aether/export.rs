//! Writes each function's ownership plan for the Lean checker in
//! `proofs/aether`, with the answer `verify.rs` gives beside it.
//!
//! One line per function, all of it numbers and words, front to back:
//!
//! ```text
//! plan <name> <ok, or the errors> <views given away> <the plan>
//! skip <name> <why it has no plan here>
//! ```
//!
//! `proofs/aether/Aether/Syntax.lean` says what each step means. A plan there is
//! one path that forks and never joins, so what follows a match is written once
//! in each arm. Value 0 stands for every value that needs no count.

use std::collections::{BTreeSet, HashSet};

use crate::core::{CoreBinder, CoreBinderId, CoreLit, CorePat, CoreTag, CoreVarRef};
use crate::syntax::interner::Interner;

use super::borrow_infer::BorrowMode;
use super::free_vars::collect_free_vars_aether;
use super::verify::{verify_def_contract_aether, verify_def_views_aether};
use super::{AetherAlt, AetherDef, AetherExpr, AetherProgram};

/// Steps a plan may take. Writing what follows a match in each arm grows it
/// quickly, and a plan this long says little that a shorter one doesn't.
const STEP_LIMIT: usize = 20_000;

/// The tags of the cells that stand for a parameter, and for the caller's value
/// that holds a borrowed one. The program's own tags come after them.
const PARAMETER: usize = 0;
const CALLER: usize = 1;

pub fn export_program(program: &AetherProgram, interner: &Interner) -> String {
    let top_level = program.defs().iter().map(|def| def.binder.id).collect();
    program.defs().iter().map(|def| export_def(def, &top_level, interner) + "\n").collect()
}

fn export_def(def: &AetherDef, top_level: &HashSet<CoreBinderId>, interner: &Interner) -> String {
    let name: String = interner
        .resolve(def.name)
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect();
    let plan = match plan_of(def, top_level) {
        Ok(plan) => plan,
        Err(why) => return format!("skip {name} {why}"),
    };
    let signature = def.borrow_signature.as_ref();
    let errors = verify_def_contract_aether(&def.expr, signature).err().unwrap_or_default();
    let kinds: BTreeSet<String> = errors.iter().map(|error| format!("{:?}", error.kind)).collect();
    let answer = if kinds.is_empty() {
        "ok".to_string()
    } else {
        kinds.into_iter().collect::<Vec<_>>().join(",")
    };
    let views = verify_def_views_aether(&def.expr, signature).len();
    format!("plan {name} {answer} {views} {plan}")
}

/// Why a function has no plan here.
type Written = Result<(), &'static str>;

/// The function's plan, and that of each lambda in it as one more branch: the
/// function is accepted only if they all are.
fn plan_of<'p>(
    def: &'p AetherDef,
    top_level: &'p HashSet<CoreBinderId>,
) -> Result<String, &'static str> {
    let mut writer = Writer { top_level: Some(top_level), ..Writer::default() };
    let mut bodies = Vec::new();
    match &def.expr {
        AetherExpr::Lam { params, body, .. } => {
            let modes = def.borrow_signature.as_ref().map(|signature| signature.params.as_slice());
            let params = params.iter().enumerate().map(|(index, param)| {
                let lent = modes.and_then(|modes| modes.get(index)) == Some(&BorrowMode::Borrowed);
                (param.id, param.rep.needs_rc().then_some(lent))
            });
            writer.function(&params.collect::<Vec<_>>(), body)?;
        }
        other => writer.function(&[], other)?,
    }
    bodies.push(writer.body());
    let mut next = 0;
    while let Some(lambda) = writer.lambdas.get(next) {
        let (params, body) = (lambda.params.clone(), lambda.body);
        writer.function(&params, body)?;
        bodies.push(writer.body());
        next += 1;
    }
    Ok("branch ".repeat(bodies.len() - 1) + &bodies.join(" "))
}

/// What an expression gives: a counted value by its number, or one that needs
/// no count.
#[derive(Clone, Copy)]
enum Atom {
    Plain,
    Cell(usize),
}

impl Atom {
    fn number(self) -> usize {
        match self {
            Atom::Plain => 0,
            Atom::Cell(cell) => cell,
        }
    }
}

#[derive(Clone, PartialEq)]
enum Shape {
    Con(CoreTag),
    Tuple(usize),
}

/// What a path knows, newest first. Each fork extends its own list.
struct Env<'e> {
    fact: Fact,
    before: Option<&'e Env<'e>>,
}

enum Fact {
    Start,
    Name(CoreBinderId, Atom),
    /// The cell was matched with this constructor, and its fields have these
    /// numbers. A later match on it uses them again: the cell still holds one
    /// reference per field.
    Matched(usize, Shape, Vec<usize>),
    /// The number of one field read with `x.i`.
    Field(usize, usize, usize),
}

impl<'e> Env<'e> {
    fn with(&'e self, fact: Fact) -> Env<'e> {
        Env { fact, before: Some(self) }
    }

    fn facts(&self) -> impl Iterator<Item = &Fact> {
        std::iter::successors(Some(self), |env| env.before).map(|env| &env.fact)
    }

    fn binder(&self, id: CoreBinderId) -> Option<Atom> {
        self.facts().find_map(|fact| match fact {
            Fact::Name(name, atom) if *name == id => Some(*atom),
            _ => None,
        })
    }

    fn matched(&self, cell: usize) -> Option<(&Shape, &[usize])> {
        self.facts().find_map(|fact| match fact {
            Fact::Matched(of, shape, fields) if *of == cell => Some((shape, fields.as_slice())),
            _ => None,
        })
    }

    fn field(&self, cell: usize, index: usize) -> Option<usize> {
        if let Some((Shape::Tuple(_), fields)) = self.matched(cell) {
            return fields.get(index).copied();
        }
        self.facts().find_map(|fact| match fact {
            Fact::Field(of, at, field) if (*of, *at) == (cell, index) => Some(*field),
            _ => None,
        })
    }
}

/// A lambda whose body is still to be written. Each parameter or capture says
/// whether it is lent, or `None` when it needs no count.
struct Lambda<'p> {
    params: Vec<(CoreBinderId, Option<bool>)>,
    body: &'p AetherExpr,
}

/// What to write after a value, a list of values, or a pattern.
type Then<'k, 'p> = &'k dyn Fn(&mut Writer<'p>, &Env<'_>, Atom) -> Written;
type ThenAll<'k, 'p> = &'k dyn Fn(&mut Writer<'p>, &Env<'_>, &[Atom]) -> Written;
type ThenArm<'k, 'p> = &'k dyn Fn(&mut Writer<'p>, &Env<'_>) -> Written;

#[derive(Default)]
struct Writer<'p> {
    text: String,
    steps: usize,
    values: usize,
    shapes: Vec<Shape>,
    lambdas: Vec<Lambda<'p>>,
    /// The program's own functions and values.
    top_level: Option<&'p HashSet<CoreBinderId>>,
}

impl<'p> Writer<'p> {
    fn step(&mut self, name: &str, numbers: &[usize]) -> Written {
        self.steps += 1;
        if self.steps > STEP_LIMIT {
            return Err("too long");
        }
        self.text.push_str(name);
        self.text.push(' ');
        self.numbers(numbers);
        Ok(())
    }

    /// The body written since the last one was taken.
    fn body(&mut self) -> String {
        std::mem::take(&mut self.text).trim_end().to_string()
    }

    fn numbers(&mut self, numbers: &[usize]) {
        for number in numbers {
            self.text.push_str(&format!("{number} "));
        }
    }

    fn list(&mut self, numbers: &[usize]) {
        self.numbers(&[numbers.len()]);
        self.numbers(numbers);
    }

    fn value(&mut self) -> usize {
        self.values += 1;
        self.values
    }

    fn tag(&mut self, shape: &Shape) -> usize {
        let index = self.shapes.iter().position(|known| known == shape).unwrap_or_else(|| {
            self.shapes.push(shape.clone());
            self.shapes.len() - 1
        });
        CALLER + 1 + index
    }

    /// A new value with no fields the plan can see.
    fn opaque(&mut self) -> Result<usize, &'static str> {
        let value = self.value();
        self.step("con", &[value, PARAMETER, 0])?;
        Ok(value)
    }

    /// `let y = f(..)`, taking and reading the counted values among these.
    fn call(&mut self, takes: &[Atom], reads: &[Atom]) -> Result<usize, &'static str> {
        let counted = |atoms: &[Atom]| -> Vec<usize> {
            atoms
                .iter()
                .filter_map(|atom| match atom {
                    Atom::Cell(cell) => Some(*cell),
                    Atom::Plain => None,
                })
                .collect()
        };
        let value = self.value();
        self.step("call", &[value])?;
        self.list(&counted(takes));
        self.list(&counted(reads));
        Ok(value)
    }

    /// A function body, which starts with nothing but its parameters.
    fn function(
        &mut self,
        params: &[(CoreBinderId, Option<bool>)],
        body: &'p AetherExpr,
    ) -> Written {
        self.step("plain", &[0])?;
        self.params(&Env { fact: Fact::Start, before: None }, params, body)
    }

    fn params(
        &mut self,
        env: &Env<'_>,
        params: &[(CoreBinderId, Option<bool>)],
        body: &'p AetherExpr,
    ) -> Written {
        let Some(((id, lent), rest)) = params.split_first() else {
            return self.expr(env, body, &|w, _, atom| w.step("ret", &[atom.number()]));
        };
        match lent {
            None => self.params(&env.with(Fact::Name(*id, Atom::Plain)), rest, body),
            Some(false) => {
                let value = self.opaque()?;
                self.params(&env.with(Fact::Name(*id, Atom::Cell(value))), rest, body)
            }
            // The caller keeps a borrowed value: a field of something it holds.
            Some(true) => {
                let held = self.opaque()?;
                let (caller, value) = (self.value(), self.value());
                self.step("con", &[caller, CALLER, 1, held])?;
                self.step("match", &[caller, CALLER, 1, value])?;
                self.params(&env.with(Fact::Name(*id, Atom::Cell(value))), rest, body)?;
                self.step("stop", &[])
            }
        }
    }

    /// A top-level value is copied at each use by lowering, so here it needs no
    /// count.
    fn atom(&self, env: &Env<'_>, var: &CoreVarRef) -> Result<Atom, &'static str> {
        let Some(id) = var.binder else {
            return Ok(Atom::Plain);
        };
        match env.binder(id) {
            Some(atom) => Ok(atom),
            None if self.top_level.is_some_and(|top_level| top_level.contains(&id)) => {
                Ok(Atom::Plain)
            }
            None => Err("a name that nothing binds"),
        }
    }

    /// Writes `expr`, then what `then` makes of its value.
    fn expr(&mut self, env: &Env<'_>, expr: &'p AetherExpr, then: Then<'_, 'p>) -> Written {
        match expr {
            AetherExpr::Var { var, .. } => {
                let atom = self.atom(env, var)?;
                then(self, env, atom)
            }
            AetherExpr::Lit(CoreLit::String(_) | CoreLit::Float(_), _) => {
                let value = self.opaque()?;
                then(self, env, Atom::Cell(value))
            }
            AetherExpr::Lit(_, _) => then(self, env, Atom::Plain),
            AetherExpr::Lam { params, body, .. } => {
                let value = self.lambda(env, expr, params, body, None)?;
                then(self, env, Atom::Cell(value))
            }
            AetherExpr::App { func, args, .. } => self.expr(env, func, &|w, env, func| {
                w.all(env, args, &[], &|w, env, args| {
                    let value = w.call(&[], &[&[func], args].concat())?;
                    then(w, env, Atom::Cell(value))
                })
            }),
            AetherExpr::AetherCall { func, args, arg_modes, .. } => {
                self.expr(env, func, &|w, env, func| {
                    w.all(env, args, &[], &|w, env, args| {
                        let (mut takes, mut reads) = (Vec::new(), vec![func]);
                        for (index, arg) in args.iter().enumerate() {
                            match arg_modes.get(index) {
                                Some(BorrowMode::Owned) => takes.push(*arg),
                                _ => reads.push(*arg),
                            }
                        }
                        let value = w.call(&takes, &reads)?;
                        then(w, env, Atom::Cell(value))
                    })
                })
            }
            AetherExpr::Let { var, rhs, body, .. } => self.expr(env, rhs, &|w, env, atom| {
                let atom = w.bound(var, atom)?;
                w.expr(&env.with(Fact::Name(var.id, atom)), body, then)
            }),
            AetherExpr::LetRec { var, rhs, body, .. } => {
                let AetherExpr::Lam { params, body: inner, .. } = rhs.as_ref() else {
                    return Err("a recursive value that is not a function");
                };
                let value = self.lambda(env, rhs, params, inner, Some(var.id))?;
                self.expr(&env.with(Fact::Name(var.id, Atom::Cell(value))), body, then)
            }
            AetherExpr::LetRecGroup { .. } => Err("mutually recursive local functions"),
            AetherExpr::Case { scrutinee, alts, .. } => {
                self.expr(env, scrutinee, &|w, env, atom| {
                    let takes_apart =
                        alts.first().is_some_and(|alt| constructor_pattern(&alt.pat).is_some());
                    let atom = match atom {
                        Atom::Plain
                            if alts.iter().any(|alt| constructor_pattern(&alt.pat).is_some()) =>
                        {
                            Atom::Cell(w.opaque()?)
                        }
                        // A match on a constructor reads its value; another match
                        // needs a step for that.
                        Atom::Cell(_) if !takes_apart => {
                            w.call(&[], &[atom])?;
                            atom
                        }
                        atom => atom,
                    };
                    w.arms(env, atom, alts, then)
                })
            }
            AetherExpr::Con { tag, fields, .. } => self.all(env, fields, &[], &|w, env, fields| {
                let value = w.value();
                let tag = w.tag(&Shape::Con(tag.clone()));
                w.step("con", &[value, tag])?;
                w.list(&fields.iter().map(|field| field.number()).collect::<Vec<_>>());
                then(w, env, Atom::Cell(value))
            }),
            AetherExpr::PrimOp { op, args, .. } => self.all(env, args, &[], &|w, env, args| {
                let (mut takes, mut reads) = (Vec::new(), Vec::new());
                for (index, arg) in args.iter().enumerate() {
                    if op.takes_arg(index) { &mut takes } else { &mut reads }.push(*arg);
                }
                let value = w.call(&takes, &reads)?;
                then(w, env, Atom::Cell(value))
            }),
            AetherExpr::Perform { args, .. } => self.all(env, args, &[], &|w, env, args| {
                let value = w.call(args, &[])?;
                then(w, env, Atom::Cell(value))
            }),
            AetherExpr::Handle { .. } => Err("a handler"),
            AetherExpr::MemberAccess { object, .. } => self.expr(env, object, &|w, env, object| {
                let value = w.call(&[], &[object])?;
                then(w, env, Atom::Cell(value))
            }),
            AetherExpr::TupleField { object, index, .. } => {
                self.expr(env, object, &|w, env, object| {
                    let Atom::Cell(cell) = object else {
                        let value = w.opaque()?;
                        return then(w, env, Atom::Cell(value));
                    };
                    if let Some(field) = env.field(cell, *index) {
                        return then(w, env, Atom::Cell(field));
                    }
                    let field = w.value();
                    w.step("view", &[field, cell])?;
                    then(w, &env.with(Fact::Field(cell, *index, field)), Atom::Cell(field))
                })
            }
            // Nothing after it runs, so what was to follow is left out.
            AetherExpr::Return { value, .. } => {
                self.expr(env, value, &|w, _, atom| w.step("ret", &[atom.number()]))
            }
            AetherExpr::Dup { var, body, .. } => {
                self.on(env, "dup", var)?;
                self.expr(env, body, then)
            }
            AetherExpr::Drop { var, body, .. } => {
                self.on(env, "drop", var)?;
                self.expr(env, body, then)
            }
            AetherExpr::FreeShell { var, body, .. } => {
                self.on(env, "free_shell", var)?;
                self.expr(env, body, then)
            }
            AetherExpr::Reuse { token, tag, fields, .. } => {
                self.all(env, fields, &[], &|w, env, fields| {
                    let Atom::Cell(token) = w.atom(env, token)? else {
                        return Err("a reuse of a value that needs no count");
                    };
                    let value = w.value();
                    let tag = w.tag(&Shape::Con(tag.clone()));
                    w.step("reuse", &[value, token, tag])?;
                    w.list(&fields.iter().map(|field| field.number()).collect::<Vec<_>>());
                    then(w, env, Atom::Cell(value))
                })
            }
            AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, .. } => {
                let Atom::Cell(cell) = self.atom(env, scrutinee)? else {
                    return Err("a unique path of a value that needs no count");
                };
                self.step("drop_spec", &[cell])?;
                self.expr(env, unique_body, then)?;
                self.expr(env, shared_body, then)
            }
        }
    }

    fn on(&mut self, env: &Env<'_>, step: &str, var: &CoreVarRef) -> Written {
        match self.atom(env, var)? {
            Atom::Cell(cell) => self.step(step, &[cell]),
            Atom::Plain => Ok(()),
        }
    }

    /// `exprs` in order, then what `then` makes of their values and `done`'s.
    fn all(
        &mut self,
        env: &Env<'_>,
        exprs: &'p [AetherExpr],
        done: &[Atom],
        then: ThenAll<'_, 'p>,
    ) -> Written {
        let Some((first, rest)) = exprs.split_first() else {
            return then(self, env, done);
        };
        self.expr(env, first, &|w, env, atom| w.all(env, rest, &[done, &[atom]].concat(), then))
    }

    /// The value `binder` holds once bound to `atom`. The plan counts by the
    /// binder: a number kept in a uniform word is released like a cell.
    fn bound(&mut self, binder: &CoreBinder, atom: Atom) -> Result<Atom, &'static str> {
        match atom {
            _ if !binder.rep.needs_rc() => Ok(Atom::Plain),
            Atom::Plain => Ok(Atom::Cell(self.opaque()?)),
            cell => Ok(cell),
        }
    }

    /// Making a closure reads what it captures, and the closure keeps copies:
    /// its body is lent them.
    fn lambda(
        &mut self,
        env: &Env<'_>,
        whole: &'p AetherExpr,
        params: &[CoreBinder],
        body: &'p AetherExpr,
        own_name: Option<CoreBinderId>,
    ) -> Result<usize, &'static str> {
        let captures: Vec<(CoreBinderId, Atom)> = collect_free_vars_aether(whole)
            .into_iter()
            .filter(|id| Some(*id) != own_name)
            .filter_map(|id| env.binder(id).map(|atom| (id, atom)))
            .collect();
        if !self.lambdas.iter().any(|lambda| std::ptr::eq(lambda.body, body)) {
            let lent = |atom: Atom| matches!(atom, Atom::Cell(_)).then_some(true);
            let params = params
                .iter()
                .map(|param| (param.id, param.rep.needs_rc().then_some(false)))
                .chain(captures.iter().map(|(id, atom)| (*id, lent(*atom))))
                .chain(own_name.map(|id| (id, Some(true))))
                .collect();
            self.lambdas.push(Lambda { params, body });
        }
        let reads: Vec<Atom> = captures.into_iter().map(|(_, atom)| atom).collect();
        self.call(&[], &reads)
    }

    fn arms(
        &mut self,
        env: &Env<'_>,
        matched: Atom,
        alts: &'p [AetherAlt],
        then: Then<'_, 'p>,
    ) -> Written {
        let Some((alt, rest)) = alts.split_first() else {
            return self.step("stop", &[]);
        };
        if alt.guard.is_some() {
            return Err("a guard");
        }
        self.pattern(env, matched, &alt.pat, &|w, env| w.expr(env, &alt.rhs, then), &|w, env| {
            w.arms(env, matched, rest, then)
        })
    }

    /// Matches `matched` with `pat`: `hit` with its names bound, or `miss`.
    fn pattern(
        &mut self,
        env: &Env<'_>,
        matched: Atom,
        pat: &'p CorePat,
        hit: ThenArm<'_, 'p>,
        miss: ThenArm<'_, 'p>,
    ) -> Written {
        let Some((shape, pats)) = constructor_pattern(pat) else {
            return match pat {
                CorePat::Var(binder) => {
                    let atom = self.bound(binder, matched)?;
                    hit(self, &env.with(Fact::Name(binder.id, atom)))
                }
                CorePat::Lit(_) => {
                    self.step("branch", &[])?;
                    hit(self, env)?;
                    miss(self, env)
                }
                _ => hit(self, env),
            };
        };
        let Atom::Cell(cell) = matched else {
            return Err("a constructor pattern on a field that needs no count");
        };
        // Matched before on this path, so its constructor is known.
        if let Some((known, fields)) = env.matched(cell) {
            if *known != shape {
                return miss(self, env);
            }
            return self.fields(env, fields, pats, hit, miss);
        }
        let fields: Vec<usize> = pats.iter().map(|_| self.value()).collect();
        let tag = self.tag(&shape);
        self.step("match", &[cell, tag])?;
        self.list(&fields);
        let known = env.with(Fact::Matched(cell, shape, fields.clone()));
        self.fields(&known, &fields, pats, hit, miss)?;
        miss(self, env)
    }

    fn fields(
        &mut self,
        env: &Env<'_>,
        fields: &[usize],
        pats: &'p [CorePat],
        hit: ThenArm<'_, 'p>,
        miss: ThenArm<'_, 'p>,
    ) -> Written {
        let (Some((field, fields)), Some((pat, pats))) = (fields.split_first(), pats.split_first())
        else {
            return hit(self, env);
        };
        let next: ThenArm<'_, 'p> = &|w, env| w.fields(env, fields, pats, hit, miss);
        self.pattern(env, Atom::Cell(*field), pat, next, miss)
    }
}

/// The constructor a pattern asks for, and the patterns of its fields.
fn constructor_pattern(pat: &CorePat) -> Option<(Shape, &[CorePat])> {
    match pat {
        CorePat::Con { tag, fields } => Some((Shape::Con(tag.clone()), fields)),
        CorePat::Tuple(fields) => Some((Shape::Tuple(fields.len()), fields)),
        CorePat::EmptyList => Some((Shape::Con(CoreTag::Nil), &[])),
        CorePat::Var(_) | CorePat::Lit(_) | CorePat::Wildcard => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::aether::borrow_infer::{BorrowMode, BorrowProvenance, BorrowSignature};
    use crate::aether::{AetherAlt, AetherDef, AetherExpr};
    use crate::core::{CoreBinder, CoreBinderId, CoreLit, CorePat, CoreTag, CoreVarRef, FluxRep};
    use crate::diagnostics::position::Span;
    use crate::syntax::symbol::Symbol;

    use std::collections::HashSet;

    use super::plan_of;

    fn written(def: &AetherDef) -> Result<String, &'static str> {
        plan_of(def, &HashSet::new())
    }

    fn binder(raw: u32) -> CoreBinder {
        CoreBinder::with_rep(CoreBinderId(raw), Symbol::new(raw), FluxRep::BoxedRep)
    }

    fn var(binder: CoreBinder) -> AetherExpr {
        AetherExpr::bound_var(binder, Span::default())
    }

    fn zero() -> AetherExpr {
        AetherExpr::Lit(CoreLit::Int(0), Span::default())
    }

    fn dup(x: CoreBinder, body: AetherExpr) -> AetherExpr {
        let var = CoreVarRef::resolved(&x);
        AetherExpr::Dup { var, body: Box::new(body), span: Span::default() }
    }

    fn drop(x: CoreBinder, body: AetherExpr) -> AetherExpr {
        let var = CoreVarRef::resolved(&x);
        AetherExpr::Drop { var, body: Box::new(body), span: Span::default() }
    }

    fn arm(pat: CorePat, rhs: AetherExpr) -> AetherAlt {
        AetherAlt { pat, guard: None, rhs, span: Span::default() }
    }

    fn case(x: CoreBinder, alts: Vec<AetherAlt>) -> AetherExpr {
        AetherExpr::Case { scrutinee: Box::new(var(x)), alts, join_ty: None, span: Span::default() }
    }

    fn cons(h: CorePat, t: CorePat) -> CorePat {
        CorePat::Con { tag: CoreTag::Cons, fields: vec![h, t] }
    }

    fn function(params: Vec<CoreBinder>, modes: Option<BorrowMode>, body: AetherExpr) -> AetherDef {
        let borrow_signature = modes
            .map(|mode| BorrowSignature::new(vec![mode; params.len()], BorrowProvenance::Inferred));
        AetherDef {
            name: Symbol::new(100),
            binder: binder(100),
            expr: AetherExpr::Lam {
                params,
                param_types: vec![],
                result_ty: None,
                body: Box::new(body),
                span: Span::default(),
            },
            is_dict_def: false,
            borrow_signature,
            result_ty: None,
            is_anonymous: false,
            is_recursive: false,
            fip: None,
            span: Span::default(),
            owned_clone_of: None,
        }
    }

    /// The cell holds one reference per field however often it is matched, so
    /// a field's second name is the same value: 2, not a new number.
    #[test]
    fn a_field_matched_again_keeps_its_number() {
        let [xs, h, h2] = [1, 2, 3].map(binder);
        let again = case(
            xs,
            vec![arm(cons(CorePat::Var(h2), CorePat::Wildcard), dup(h2, drop(xs, var(h2))))],
        );
        let body = case(
            xs,
            vec![
                arm(cons(CorePat::Var(h), CorePat::Wildcard), again),
                arm(CorePat::Wildcard, zero()),
            ],
        );
        assert_eq!(
            written(&function(vec![xs], None, body)).unwrap(),
            "plain 0 con 1 0 0 match 1 2 2 2 3 dup 2 drop 1 ret 2 ret 0"
        );
    }

    /// The parameter, 3, is a field of a value the caller holds, 2.
    #[test]
    fn a_borrowed_parameter_is_held_by_the_caller() {
        let x = binder(1);
        let function = function(vec![x], Some(BorrowMode::Borrowed), dup(x, var(x)));
        assert_eq!(
            written(&function).unwrap(),
            "plain 0 con 1 0 0 con 2 1 1 1 match 2 1 1 3 dup 3 ret 3 stop"
        );
    }

    /// `let y = case flag of true -> a, _ -> b in dup y in y`: the copy is
    /// written in both arms, each with the value that arm gives.
    #[test]
    fn what_follows_a_match_is_written_in_each_arm() {
        let [a, b, y] = [1, 2, 3].map(binder);
        let flag = CoreBinder::with_rep(CoreBinderId(4), Symbol::new(4), FluxRep::BoolRep);
        let choice = case(
            flag,
            vec![arm(CorePat::Lit(CoreLit::Bool(true)), var(a)), arm(CorePat::Wildcard, var(b))],
        );
        let body = AetherExpr::Let {
            var: y,
            rhs: Box::new(choice),
            body: Box::new(dup(y, var(y))),
            span: Span::default(),
        };
        assert_eq!(
            written(&function(vec![flag, a, b], None, body)).unwrap(),
            "plain 0 con 1 0 0 con 2 0 0 branch dup 1 ret 1 dup 2 ret 2"
        );
    }

    #[test]
    fn a_unique_path_is_written_before_the_shared_one() {
        let [xs, h, t] = [1, 2, 3].map(binder);
        let unique = AetherExpr::FreeShell {
            var: CoreVarRef::resolved(&xs),
            body: Box::new(drop(h, var(t))),
            span: Span::default(),
        };
        let split = AetherExpr::DropSpecialized {
            scrutinee: CoreVarRef::resolved(&xs),
            unique_body: Box::new(unique),
            shared_body: Box::new(dup(t, drop(xs, var(t)))),
            span: Span::default(),
        };
        let body = case(xs, vec![arm(cons(CorePat::Var(h), CorePat::Var(t)), split)]);
        assert_eq!(
            written(&function(vec![xs], None, body)).unwrap(),
            "plain 0 con 1 0 0 match 1 2 2 2 3 drop_spec 1 free_shell 1 drop 2 ret 3 \
             dup 3 drop 1 ret 3 stop"
        );
    }

    /// The closure reads `x`, 1, and its own body is a second branch that is
    /// lent it.
    #[test]
    fn a_lambda_body_is_a_branch_of_its_own() {
        let x = binder(1);
        let lambda = AetherExpr::Lam {
            params: vec![],
            param_types: vec![],
            result_ty: None,
            body: Box::new(dup(x, var(x))),
            span: Span::default(),
        };
        assert_eq!(
            written(&function(vec![x], None, lambda)).unwrap(),
            "branch plain 0 con 1 0 0 call 2 0 1 1 ret 2 \
             plain 0 con 3 0 0 con 4 1 1 3 match 4 1 1 5 dup 5 ret 5 stop"
        );
    }

    /// The body reads `flag`, which needs no count, so nothing is lent.
    #[test]
    fn a_lambda_body_knows_a_capture_that_needs_no_count() {
        let flag = CoreBinder::with_rep(CoreBinderId(1), Symbol::new(1), FluxRep::BoolRep);
        let lambda = AetherExpr::Lam {
            params: vec![],
            param_types: vec![],
            result_ty: None,
            body: Box::new(var(flag)),
            span: Span::default(),
        };
        assert_eq!(
            written(&function(vec![flag], None, lambda)).unwrap(),
            "branch plain 0 call 1 0 0 ret 1 plain 0 ret 0"
        );
    }

    #[test]
    fn a_function_with_a_guard_is_skipped() {
        let xs = binder(1);
        let mut guarded = arm(CorePat::Wildcard, zero());
        guarded.guard = Some(zero());
        assert_eq!(written(&function(vec![xs], None, case(xs, vec![guarded]))), Err("a guard"));
    }
}
