//! Proposal 0212: copies of a recursive function for the lambda, top-level
//! function (S1) or class dictionary (S2) a call gives it.
//!
//! A top-level function that passes a parameter on to itself unchanged, and
//! otherwise only calls it or selects methods from it, calls a closure at
//! every step. For a call that gives that parameter a known argument, this
//! pass makes a new top-level function, `<name>$s<n>`: a copy with the
//! argument in place of the parameter, and a lambda's free variables as
//! parameters at the end. The call then calls the copy. For a dictionary,
//! each method selection in the copy is replaced by the method; the
//! simplification round that follows reduces each call of the argument.
//!
//! The copy is top-level, not a local function at the call site, because
//! borrow inference covers top-level functions only: a local copy would take
//! its list argument as owned (proposal 0212, "Why the copy is top-level").
//!
//! A copy has its own type. The argument's type fixes some of the function's
//! type parameters, and the copy keeps the rest. A lambda can name type
//! variables of the function it is written in, which become parameters of the
//! copy too. [`CopyTypes`] holds both.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::core::{
    CoreBinder, CoreBinderId, CoreDef, CoreExpr, CoreHandler, CorePat, CorePrimOp, CoreProgram,
    CoreType, CoreVarRef, TypeId, TypeTable, type_of::pattern_binders,
};
use crate::diagnostics::position::Span;
use crate::shared::opt_bisect;
use crate::syntax::Identifier;
use crate::syntax::interner::Interner;
use crate::types::{TypeVarId, kind::Kind};

use super::helpers::{expr_size, subst};
use super::lint::type_scope::{Quantified, escaped, quantified};
use super::type_beta;
use super::type_layers::is_unchecked;
use super::type_unify::Unifier;

/// At most this many copies of one function, GHC's default for the same
/// limit (`specConstrCount`).
const MAX_COPIES: usize = 3;

/// No copy is made of a function bigger than this.
const MAX_FUNCTION_SIZE: usize = 400;

/// No copy is made for a lambda bigger than this, since the copy holds it
/// once for each call of the parameter.
const MAX_LAMBDA_SIZE: usize = 200;

/// Whether `name` is that of a copy this pass made, or of a function a
/// backend split from one (`<name>$s1$cont$2`). `$` is in no Flux
/// identifier, so no function the program defines has such a name.
pub(crate) fn is_copy_name(name: &str) -> bool {
    name.split('$').skip(1).any(|part| {
        part.strip_prefix('s')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// Makes the copies for `program`'s calls. Returns whether it made any.
pub(super) fn specialise_arguments(
    program: &mut CoreProgram,
    interner: &mut Interner,
    next_id: &mut u32,
) -> bool {
    let candidates = candidates(program);
    if candidates.is_empty() {
        return false;
    }
    let mut pass = Specialiser {
        origins: program
            .defs
            .iter()
            .filter(|def| candidates.contains_key(&def.binder.id))
            .map(|def| (def.binder.id, def.clone()))
            .collect(),
        candidates,
        globals: program.defs.iter().map(|def| def.binder.id).collect(),
        functions: program
            .defs
            .iter()
            .filter(|def| !def.is_dict_def)
            .filter_map(|def| match def.expr.untyped() {
                CoreExpr::Lam { params, .. } => {
                    Some((def.binder.id, Function { arity: params.len(), ty: def.binder.ty }))
                }
                _ => None,
            })
            .collect(),
        dictionaries: program
            .defs
            .iter()
            .filter(|def| def.is_dict_def)
            .map(|def| (def.name, def.clone()))
            .collect(),
        copies: HashMap::new(),
        shared: HashMap::new(),
        new_defs: Vec::new(),
        quantified: Quantified::new(),
        types: &mut program.types,
        interner,
        next_id,
    };

    // A copy's body can hold calls that themselves get copies, so the copies
    // join the definitions still to visit.
    let mut index = 0;
    while index < program.defs.len() {
        if !program.defs[index].is_dict_def {
            let def = &mut program.defs[index];
            opt_bisect::set_def(|| opt_bisect::def_name(def.name, Some(pass.interner)));
            pass.quantified = quantified(&def.expr);
            pass.rewrite(&mut def.expr, &mut Scope::new());
        }
        program.defs.append(&mut pass.new_defs);
        index += 1;
    }
    !pass.copies.is_empty()
}

/// What a parameter a function can be copied for holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SlotKind {
    /// A function, called with this many arguments (S1).
    Function(usize),
    /// A class dictionary, whose methods the body selects (S2).
    Dictionary,
}

/// A function that can be copied, and the positions of the parameters it can
/// be copied for.
struct Candidate {
    arity: usize,
    slots: Vec<(usize, SlotKind)>,
}

/// The candidates of `program`. A parameter qualifies when the function only
/// calls it, selects from it or passes it on: to itself in the same position,
/// or to another candidate in a position of the same kind. The second case,
/// a function such as `insert` that hands its dictionary to `ins`, is settled
/// by iterating until no parameter is added.
fn candidates(program: &CoreProgram) -> HashMap<CoreBinderId, Candidate> {
    let scans: Vec<(CoreBinderId, Scan)> = program
        .defs
        .iter()
        .filter_map(|def| scan(def).map(|found| (def.binder.id, found)))
        .collect();
    let mut kinds: HashMap<(CoreBinderId, usize), SlotKind> = HashMap::new();
    loop {
        let mut added = false;
        for (id, found) in &scans {
            for slot in 0..found.params.len() {
                if kinds.contains_key(&(*id, slot)) || !found.passed_on[slot] {
                    continue;
                }
                let own = match (found.call_arity[slot], found.selected[slot]) {
                    (Some(_), true) | (Some(None), false) => continue,
                    (Some(Some(arity)), false) => Some(SlotKind::Function(arity)),
                    (None, true) => Some(SlotKind::Dictionary),
                    (None, false) => None,
                };
                if found.forwards[slot].is_empty() && (own.is_none() || found.self_calls == 0) {
                    continue;
                }
                let Some(passed) = found.forwards[slot]
                    .iter()
                    .map(|target| kinds.get(target).copied())
                    .collect::<Option<Vec<_>>>()
                else {
                    continue;
                };
                let mut all = own.into_iter().chain(passed);
                let Some(kind) = all.next() else {
                    continue;
                };
                if all.all(|other| other == kind) {
                    kinds.insert((*id, slot), kind);
                    added = true;
                }
            }
        }
        if !added {
            break;
        }
    }
    let mut found: HashMap<CoreBinderId, Candidate> = HashMap::new();
    for (id, scanned) in &scans {
        let slots: Vec<(usize, SlotKind)> = (0..scanned.params.len())
            .filter_map(|slot| kinds.get(&(*id, slot)).map(|kind| (slot, *kind)))
            .collect();
        if !slots.is_empty() {
            found.insert(*id, Candidate { arity: scanned.params.len(), slots });
        }
    }
    found
}

fn scan(def: &CoreDef) -> Option<Scan> {
    if def.is_dict_def || def.is_anonymous {
        return None;
    }
    let CoreExpr::Lam { params, body, .. } = def.expr.untyped() else {
        return None;
    };
    if expr_size(&def.expr) > MAX_FUNCTION_SIZE {
        return None;
    }
    let mut scan = Scan {
        me: def.binder.id,
        params: params.iter().map(|param| param.id).collect(),
        passed_on: vec![true; params.len()],
        call_arity: vec![None; params.len()],
        selected: vec![false; params.len()],
        forwards: vec![Vec::new(); params.len()],
        self_calls: 0,
        escapes: false,
    };
    scan.walk(body);
    (!scan.escapes).then_some(scan)
}

/// What a function's body does with itself and its parameters.
struct Scan {
    me: CoreBinderId,
    params: Vec<CoreBinderId>,
    /// Whether every call of the function to itself passes the parameter on
    /// in its own position, and the body uses it nowhere else but as a
    /// callee, the dictionary of a selection or an argument to another
    /// function.
    passed_on: Vec<bool>,
    /// `None` until the parameter is called; then `Some` of the number of
    /// arguments, or `Some(None)` once two calls disagree.
    call_arity: Vec<Option<Option<usize>>>,
    /// The body selects a field from the parameter: a method or a
    /// superclass dictionary.
    selected: Vec<bool>,
    /// The functions the parameter is passed to, with its position there.
    forwards: Vec<Vec<(CoreBinderId, usize)>>,
    self_calls: usize,
    /// The function is used other than by calling itself with all its
    /// arguments.
    escapes: bool,
}

impl Scan {
    fn param(&self, expr: &CoreExpr) -> Option<usize> {
        let CoreExpr::Var { var, .. } = expr.untyped() else {
            return None;
        };
        self.params.iter().position(|&param| var.binder == Some(param))
    }

    fn walk(&mut self, expr: &CoreExpr) {
        match expr {
            CoreExpr::App { func, args, .. } if is_var(func, self.me) => {
                if args.len() != self.params.len() {
                    self.escapes = true;
                    return;
                }
                self.self_calls += 1;
                for (slot, arg) in args.iter().enumerate() {
                    if self.param(arg) != Some(slot) {
                        self.passed_on[slot] = false;
                        self.walk(arg);
                    }
                }
            }
            CoreExpr::App { func, args, .. } if self.param(func).is_some() => {
                let slot = self.param(func).expect("checked by the guard");
                self.call_arity[slot] = match self.call_arity[slot] {
                    None => Some(Some(args.len())),
                    Some(Some(arity)) if arity == args.len() => Some(Some(arity)),
                    Some(_) => Some(None),
                };
                for arg in args {
                    self.walk(arg);
                }
            }
            CoreExpr::App { func, args, .. } if callee(func).is_some() => {
                let callee = callee(func).expect("checked by the guard");
                for (position, arg) in args.iter().enumerate() {
                    match self.param(arg) {
                        Some(slot) => self.forwards[slot].push((callee, position)),
                        None => self.walk(arg),
                    }
                }
            }
            CoreExpr::TupleField { object, .. } if self.param(object).is_some() => {
                let slot = self.param(object).expect("checked by the guard");
                self.selected[slot] = true;
            }
            CoreExpr::Var { var, .. } => {
                if var.binder == Some(self.me) {
                    self.escapes = true;
                }
                if let Some(slot) = self.param(expr) {
                    self.passed_on[slot] = false;
                }
            }
            _ => {
                for child in expr.children() {
                    self.walk(child);
                }
            }
        }
    }
}

struct Specialiser<'a> {
    candidates: HashMap<CoreBinderId, Candidate>,
    /// Each candidate as it was before this pass, which is what is copied.
    origins: HashMap<CoreBinderId, CoreDef>,
    globals: HashSet<CoreBinderId>,
    functions: HashMap<CoreBinderId, Function>,
    /// The dictionary definitions, by name: a call names its dictionary
    /// argument, which is defined after lowering.
    dictionaries: HashMap<Identifier, CoreDef>,
    copies: HashMap<CoreBinderId, usize>,
    /// The copy made for a candidate, a position and an argument with no
    /// free variables, which every call with the same argument shares.
    shared: HashMap<(CoreBinderId, usize, Shared), SharedCopy>,
    new_defs: Vec<CoreDef>,
    /// The type variables the definition being rewritten binds.
    quantified: Quantified,
    types: &'a mut TypeTable,
    interner: &'a mut Interner,
    next_id: &'a mut u32,
}

/// A top-level function an argument can name.
struct Function {
    arity: usize,
    ty: Option<TypeId>,
}

/// How a copy's types follow from its origin's.
#[derive(Default)]
struct CopyTypes {
    /// What the argument fixes of the origin's type parameters.
    fixed: HashMap<TypeVarId, CoreType>,
    /// The copy's type parameters.
    params: Vec<TypeParam>,
}

struct TypeParam {
    var: TypeVarId,
    kind: Kind,
    /// Its position in the origin's type parameters, if it is one of them. A
    /// recursive call can give it another type. The others stay the same.
    origin: Option<usize>,
    /// What the call the copy is made for gives it.
    at_call: CoreType,
}

impl CopyTypes {
    fn quantified(&self) -> Vec<(TypeVarId, Kind)> {
        self.params.iter().map(|param| (param.var, param.kind.clone())).collect()
    }

    /// The type arguments of a call of the copy that was a call of the origin
    /// at `tys`. `other` says what a parameter the origin doesn't have is.
    fn args(&self, tys: &[CoreType], other: impl Fn(&TypeParam) -> CoreType) -> Vec<CoreType> {
        self.params
            .iter()
            .map(|param| match param.origin {
                Some(index) => tys.get(index).cloned().unwrap_or(CoreType::UNKNOWN),
                None => other(param),
            })
            .collect()
    }
}

/// A copy other calls can share.
struct SharedCopy {
    binder: CoreBinder,
    types: CopyTypes,
    /// The type of the argument it was made for.
    arg_ty: CoreType,
}

/// The argument a copy is made for.
enum Known {
    Lambda,
    Function(CoreBinderId),
    Dictionary(String),
}

/// An argument with no free variables, which copies can share.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Shared {
    Function(CoreBinderId),
    /// The dictionary, written out with each definition's name.
    Dictionary(String),
}

impl Specialiser<'_> {
    /// Rewrites the calls in `expr`, innermost first: a lambda that holds a
    /// call is copied with that call already rewritten. `scope` has the
    /// binders around `expr`. A binder can be copied at two types, so each is
    /// in it only while its own scope is visited.
    fn rewrite(&mut self, expr: &mut CoreExpr, scope: &mut Scope) {
        match expr {
            CoreExpr::Let { var, rhs, body, .. } => {
                self.rewrite(rhs, scope);
                let var = (*var, None);
                return self.rewrite_under(vec![var], [&mut **body], scope);
            }
            CoreExpr::Case { scrutinee, alts, .. } => {
                self.rewrite(scrutinee, scope);
                for alt in alts {
                    let bound = pattern_binders(&alt.pat)
                        .into_iter()
                        .map(|binder| (binder, None))
                        .collect();
                    self.rewrite_under(bound, alt.guard.iter_mut().chain([&mut alt.rhs]), scope);
                }
                return;
            }
            CoreExpr::Handle { body, parameter, handlers, .. } => {
                self.rewrite(body, scope);
                if let Some(parameter) = parameter {
                    self.rewrite(parameter, scope);
                }
                for handler in handlers {
                    let bound = handler_binders(handler);
                    self.rewrite_under(bound, [&mut handler.body], scope);
                }
                return;
            }
            _ => {
                let bound = own_binders(expr);
                self.rewrite_under(bound, expr.children_mut(), scope);
            }
        }
        let CoreExpr::App { func, args, span } = expr else {
            return;
        };
        let Some(origin) = callee(func) else {
            return;
        };
        let Some(candidate) = self.candidates.get(&origin) else {
            return;
        };
        if args.len() != candidate.arity {
            return;
        }
        let slots = candidate.slots.clone();
        for (slot, kind) in slots {
            if let Some(call) = self.specialise(origin, slot, kind, func, args, scope, *span) {
                *expr = call;
                return;
            }
        }
    }

    /// Rewrites each of `exprs` with `bound` in scope.
    fn rewrite_under<'e>(
        &mut self,
        bound: Vec<ScopedBinder>,
        exprs: impl IntoIterator<Item = &'e mut CoreExpr>,
        scope: &mut Scope,
    ) {
        let outer: Vec<_> = bound
            .into_iter()
            .map(|(binder, ty)| {
                let ty = binder.ty.map(|ty| self.types.get(ty).clone()).or(ty);
                (binder.id, scope.insert(binder.id, (binder, ty)))
            })
            .collect();
        for expr in exprs {
            self.rewrite(expr, scope);
        }
        for (id, binder) in outer.into_iter().rev() {
            match binder {
                Some(binder) => scope.insert(id, binder),
                None => scope.remove(&id),
            };
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn specialise(
        &mut self,
        origin: CoreBinderId,
        slot: usize,
        kind: SlotKind,
        func: &CoreExpr,
        args: &[CoreExpr],
        scope: &Scope,
        span: Span,
    ) -> Option<CoreExpr> {
        let arg = &args[slot];
        let known = match (kind, arg.untyped()) {
            (SlotKind::Function(call_arity), CoreExpr::Lam { params, .. })
                if params.len() == call_arity
                    && expr_size(arg) <= MAX_LAMBDA_SIZE
                    && !contains_return(arg) =>
            {
                Known::Lambda
            }
            (
                SlotKind::Function(call_arity),
                CoreExpr::Var { var: CoreVarRef { binder: Some(function), .. }, .. },
            ) if self.functions.get(function).is_some_and(|known| known.arity == call_arity) => {
                Known::Function(*function)
            }
            (SlotKind::Dictionary, _) => Known::Dictionary(self.dictionary_key(arg)?),
            _ => return None,
        };
        let kept_args = args.iter().enumerate().filter(|&(index, _)| index != slot);
        let kept_args: Vec<CoreExpr> = kept_args.map(|(_, arg)| arg.clone()).collect();

        let origin_def = self.origins[&origin].clone();
        let signature = self.signature(&origin_def);
        let tys = type_args(func);
        let shared = match &known {
            Known::Lambda => None,
            Known::Function(function) => Some(Shared::Function(*function)),
            Known::Dictionary(key) => Some(Shared::Dictionary(key.clone())),
        };
        if let Some(key) = &shared
            && let Some(copy) = self.shared.get(&(origin, slot, key.clone()))
        {
            let slot_ty = signature.as_ref().map(|signature| signature.param_at(slot, tys));
            let tys = shared_type_args(copy, tys, slot_ty);
            return Some(call(&copy.binder, func, tys, kept_args, &[], span));
        }
        let made = self.copies.get(&origin).copied().unwrap_or(0);
        if made >= MAX_COPIES {
            return None;
        }
        let mut free = match known {
            Known::Lambda => free_locals(arg, &self.globals)
                .into_iter()
                .map(|id| scope.get(&id).cloned())
                .collect::<Option<Vec<_>>>()?,
            Known::Function(_) | Known::Dictionary(_) => Vec::new(),
        };

        let name = format!("{}$s{}", self.interner.resolve(origin_def.name), made + 1);
        let name_id = self.interner.intern(&name);
        // What the copy holds in place of the parameter, its type if copies
        // share it, and the copy's types.
        let (arg, arg_ty, types) = match known {
            Known::Lambda => {
                let (arg, types) = self.lambda_types(arg, &mut free, slot, signature.as_ref(), tys);
                (arg, CoreType::UNKNOWN, types)
            }
            Known::Function(_) | Known::Dictionary(_) => {
                self.shared_types(arg, slot, signature.as_ref())
            }
        };
        let copy = CoreBinder::with_rep(fresh_id(self.next_id), name_id, origin_def.binder.rep);
        let mut def = self.copy_of(&origin_def, slot, arg, &free, copy, &types);
        if let Known::Dictionary(_) = known
            && !self.resolve_methods(&origin_def, &mut def)
        {
            return None;
        }
        if !opt_bisect::allow("spec_args", || format!("make {name}")) {
            return None;
        }
        let copy = def.binder;
        self.new_defs.push(def);
        self.globals.insert(copy.id);
        self.copies.insert(origin, made + 1);
        let free_binders: Vec<CoreBinder> = free.iter().map(|(binder, _)| *binder).collect();
        let Some(key) = shared else {
            let tys = types.args(tys, |param| param.at_call.clone());
            return Some(call(&copy, func, tys, kept_args, &free_binders, span));
        };
        let copy = SharedCopy { binder: copy, types, arg_ty };
        let slot_ty = signature.as_ref().map(|signature| signature.param_at(slot, tys));
        let tys = shared_type_args(&copy, tys, slot_ty);
        let call = call(&copy.binder, func, tys, kept_args, &free_binders, span);
        self.shared.insert((origin, slot, key), copy);
        Some(call)
    }

    // ── A copy's types ───────────────────────────────────────────────────────

    /// The type of `def`, a function, or `None` when Core doesn't record it.
    fn signature(&self, def: &CoreDef) -> Option<Signature> {
        let (vars, function) = split_forall(self.types.get(def.binder.ty?));
        match function {
            CoreType::Function(params, ..) => {
                Some(Signature { vars: vars.to_vec(), params: params.clone() })
            }
            _ => None,
        }
    }

    /// The types of a copy made for one call, which holds the lambda `arg`,
    /// and `arg` as the copy has it. The type variables of the caller that
    /// `arg` names are new parameters of the copy, which `free`, the variables
    /// it takes with `arg`, have in their types.
    fn lambda_types(
        &mut self,
        arg: &CoreExpr,
        free: &mut [ScopedBinder],
        slot: usize,
        signature: Option<&Signature>,
        tys: &[CoreType],
    ) -> (CoreExpr, CopyTypes) {
        let Some(signature) = signature else {
            return (arg.clone(), CopyTypes::default());
        };
        let in_slot = signature.params.get(slot).map(CoreType::free_type_vars).unwrap_or_default();
        let at_call = |index: usize| tys.get(index).cloned().unwrap_or(CoreType::UNKNOWN);
        let mut fixed: HashMap<TypeVarId, CoreType> = HashMap::new();
        let mut params = Vec::new();
        for (index, (var, kind)) in signature.vars.iter().enumerate() {
            if in_slot.contains(var) {
                fixed.insert(*var, at_call(index));
            } else {
                let (var, kind, at_call) = (*var, kind.clone(), at_call(index));
                params.push(TypeParam { var, kind, origin: Some(index), at_call });
            }
        }

        let mut named = escaped(arg, &self.quantified, self.types);
        let types = fixed.values().chain(free.iter().filter_map(|(_, ty)| ty.as_ref()));
        let types = CoreType::Tuple(types.cloned().collect());
        let quantified = &self.quantified;
        named.extend(types.free_type_vars().into_iter().filter(|var| quantified.contains_key(var)));
        let mut renames = HashMap::new();
        for var in named {
            let kind = self.quantified[&var].clone();
            let fresh = self.types.fresh_var();
            renames.insert(var, CoreType::Var(fresh));
            params.push(TypeParam { var: fresh, kind, origin: None, at_call: CoreType::Var(var) });
        }
        fixed
            .values_mut()
            .chain(free.iter_mut().filter_map(|(_, ty)| ty.as_mut()))
            .for_each(|ty| *ty = ty.substitute(&renames));
        let mut arg = arg.clone();
        type_beta::substitute(&mut arg, &renames, self.types);
        (arg, CopyTypes { fixed, params })
    }

    /// The types of a copy every call with the argument `arg` shares, with
    /// `arg` and its type as the copy has them: the most general ones.
    fn shared_types(
        &mut self,
        arg: &CoreExpr,
        slot: usize,
        signature: Option<&Signature>,
    ) -> (CoreExpr, CoreType, CopyTypes) {
        let Some(signature) = signature else {
            return (arg.clone(), CoreType::UNKNOWN, CopyTypes::default());
        };
        let mut unifier = Unifier::default();
        let mut own = Vec::new();
        let unchecked = is_unchecked(arg);
        let (mut arg, arg_ty) = self.general(arg, &mut unifier, &mut own);
        unifier.open(signature.vars.iter().map(|(var, _)| *var));
        if let Some(param) = signature.params.get(slot) {
            // The argument's variables first: a call gives the origin's.
            unifier.unify(&arg_ty, param);
        }
        let fixed = unifier.solution();
        let origins = signature.vars.iter().enumerate().map(|(index, var)| (var, Some(index)));
        let params = origins
            .chain(own.iter().map(|var| (var, None)))
            .filter(|((var, _), _)| !fixed.contains_key(var))
            .map(|((var, kind), origin)| TypeParam {
                var: *var,
                kind: kind.clone(),
                origin,
                at_call: CoreType::UNKNOWN,
            })
            .collect();
        type_beta::substitute(&mut arg, &fixed, self.types);
        let arg = if unchecked { arg.unchecked() } else { arg };
        (arg, unifier.resolved(&arg_ty), CopyTypes { fixed, params })
    }

    /// `arg`, a top-level function or a dictionary, at type arguments that are
    /// new variables, which `own` collects, and its type.
    fn general(
        &mut self,
        arg: &CoreExpr,
        unifier: &mut Unifier,
        own: &mut Vec<(TypeVarId, Kind)>,
    ) -> (CoreExpr, CoreType) {
        let span = arg.span();
        let dictionary = self.dictionary_of(arg).map(|(def, args)| (def.binder.ty, args));
        if let Some((ty, args)) = dictionary {
            let (_, ty) = self.instance(ty, unifier, own);
            let named = |expr: &CoreExpr, ty: &CoreType, types: &mut TypeTable| {
                let expr = Box::new(expr.untyped().clone());
                CoreExpr::Typed { expr, ty: types.intern(ty.clone()), span }
            };
            let (CoreExpr::App { func, .. }, CoreType::Function(context, _, result)) =
                (arg.untyped(), &ty)
            else {
                return (named(arg, &ty, self.types), ty);
            };
            let func = Box::new(named(func, &ty, self.types));
            let args = args
                .iter()
                .enumerate()
                .map(|(index, arg)| {
                    let (arg, ty) = self.general(arg, unifier, own);
                    if let Some(needed) = context.get(index) {
                        unifier.unify(needed, &ty);
                    }
                    arg
                })
                .collect();
            let result = result.as_ref().clone();
            return (CoreExpr::App { func, args, span }, result);
        }
        let ty = callee(arg).and_then(|function| self.functions.get(&function)?.ty);
        let (vars, ty) = self.instance(ty, unifier, own);
        let mut expr = arg.untyped().clone();
        if !vars.is_empty() {
            expr = CoreExpr::TyApp { expr: Box::new(expr), tys: vars, span };
        }
        (expr, ty)
    }

    /// `ty` with new variables for those it quantifies, and those variables.
    fn instance(
        &mut self,
        ty: Option<TypeId>,
        unifier: &mut Unifier,
        own: &mut Vec<(TypeVarId, Kind)>,
    ) -> (Vec<CoreType>, CoreType) {
        let ty = ty.map_or(CoreType::UNKNOWN, |ty| self.types.get(ty).clone());
        let (vars, body) = split_forall(&ty);
        let mut fresh = HashMap::new();
        let mut args = Vec::new();
        for (var, kind) in vars {
            let new = self.types.fresh_var();
            unifier.open([new]);
            own.push((new, kind.clone()));
            args.push(CoreType::Var(new));
            fresh.insert(*var, CoreType::Var(new));
        }
        (args, body.substitute(&fresh))
    }
}

/// The type of a function that is copied.
struct Signature {
    vars: Vec<(TypeVarId, Kind)>,
    params: Vec<CoreType>,
}

impl Signature {
    /// The type of the parameter `slot` in a call with the type arguments
    /// `tys`.
    fn param_at(&self, slot: usize, tys: &[CoreType]) -> CoreType {
        let args = self.vars.iter().map(|(var, _)| *var).zip(tys.iter().cloned()).collect();
        self.params.get(slot).map_or(CoreType::UNKNOWN, |param| param.substitute(&args))
    }
}

fn split_forall(ty: &CoreType) -> (&[(TypeVarId, Kind)], &CoreType) {
    match ty {
        CoreType::Forall(vars, body) => (vars, body),
        ty => (&[], ty),
    }
}

/// The type arguments a call gives its callee.
fn type_args(func: &CoreExpr) -> &[CoreType] {
    match func {
        CoreExpr::TyApp { tys, .. } => tys,
        CoreExpr::Typed { expr, .. } | CoreExpr::TyLam { expr, .. } => type_args(expr),
        _ => &[],
    }
}

/// The type arguments of a call of `copy` that was a call of its origin at
/// `tys`, with an argument of type `slot_ty`.
fn shared_type_args(
    copy: &SharedCopy,
    tys: &[CoreType],
    slot_ty: Option<CoreType>,
) -> Vec<CoreType> {
    let own = copy.types.params.iter().filter(|param| param.origin.is_none());
    let own = own.map(|param| param.var).collect();
    let mut found = HashMap::new();
    if let Some(slot_ty) = slot_ty {
        copy.arg_ty.match_instance(&slot_ty, &own, &mut found);
    }
    // A variable the argument's type doesn't say can be any type.
    copy.types.args(tys, |param| found.get(&param.var).cloned().unwrap_or(CoreType::UNKNOWN))
}

impl Specialiser<'_> {
    /// The definition `expr` names as a dictionary, with the dictionaries it
    /// is applied to: `__dict_Eq_Int`, or `__dict_Ord_Int(__dict_Eq_Int)`.
    fn dictionary_of<'e>(&self, expr: &'e CoreExpr) -> Option<(&CoreDef, &'e [CoreExpr])> {
        let (var, args): (&CoreVarRef, &[CoreExpr]) = match expr.untyped() {
            CoreExpr::Var { var, .. } => (var, &[]),
            CoreExpr::App { func, args, .. } => match func.untyped() {
                CoreExpr::Var { var, .. } => (var, args.as_slice()),
                _ => return None,
            },
            _ => return None,
        };
        let def = self.dictionaries.get(&var.name)?;
        if var.binder.is_some_and(|id| id != def.binder.id) {
            return None;
        }
        let context = match def.expr.untyped() {
            CoreExpr::Lam { params, .. } => params.len(),
            _ => 0,
        };
        (context == args.len()).then_some((def, args))
    }

    /// `expr` written out, when it is a dictionary built only from
    /// dictionary definitions.
    fn dictionary_key(&self, expr: &CoreExpr) -> Option<String> {
        let (def, args) = self.dictionary_of(expr)?;
        let args = args.iter().map(|arg| self.dictionary_key(arg)).collect::<Option<Vec<_>>>()?;
        Some(format!("{:?}({})", def.name, args.join(",")))
    }

    /// Field `index` of the dictionary `dict`, with the dictionaries the
    /// definition is applied to in place of its parameters, at the types
    /// `dict` has.
    fn field(&mut self, dict: &CoreExpr, index: usize) -> Option<CoreExpr> {
        let (def, args) = self.dictionary_of(dict)?;
        let ty = def.binder.ty;
        let (params, mut body): (&[CoreBinder], &CoreExpr) = match def.expr.untyped() {
            CoreExpr::Lam { params, body, .. } => (params, body.untyped()),
            other => (&[], other),
        };
        let mut lets: HashMap<CoreBinderId, &CoreExpr> = HashMap::new();
        while let CoreExpr::Let { var, rhs, body: rest, .. } = body {
            lets.insert(var.id, rhs);
            body = rest.untyped();
        }
        let CoreExpr::PrimOp { op: CorePrimOp::MakeTuple, args: fields, .. } = body else {
            return None;
        };
        let mut field = fields.get(index)?;
        if let CoreExpr::Var { var: CoreVarRef { binder: Some(id), .. }, .. } = field.untyped()
            && let Some(rhs) = lets.get(id)
        {
            field = rhs;
        }
        let mut field = field.clone();
        let params = params.to_vec();
        if let Some(ty) = ty {
            let instance = self.type_args_of_dictionary(ty, dict);
            type_beta::substitute(&mut field, &instance, self.types);
        }
        for (param, arg) in params.iter().zip(args) {
            field = subst(field, param.id, arg);
        }
        Some(field)
    }

    /// What each type parameter of a dictionary definition of type `ty` is in
    /// `dict`, a use of it.
    fn type_args_of_dictionary(&self, ty: TypeId, dict: &CoreExpr) -> HashMap<TypeVarId, CoreType> {
        let (vars, body) = split_forall(self.types.get(ty));
        let mut found = HashMap::new();
        if vars.is_empty() {
            return found;
        }
        let vars: BTreeSet<TypeVarId> = vars.iter().map(|(var, _)| *var).collect();
        // Generated code names a dictionary without type arguments, and
        // records the type it has there.
        let used = match dict.untyped() {
            CoreExpr::App { func, .. } => recorded_type(func),
            _ => recorded_type(dict),
        };
        if let Some(used) = used {
            body.match_instance(self.types.get(used), &vars, &mut found);
        }
        for var in vars {
            found.entry(var).or_insert(CoreType::UNKNOWN);
        }
        found
    }

    /// Replaces each method or superclass selection from a known dictionary
    /// in `copy` with the field it selects. False when one can't be, or when
    /// the copy would build more dictionaries than `origin` does: a method
    /// of `Ord<List<List<Int>>>` builds `Ord<List<Int>>` at each call, where
    /// the call it replaces built the whole dictionary once.
    fn resolve_methods(&mut self, origin: &CoreDef, copy: &mut CoreDef) -> bool {
        let CoreExpr::Lam { body, .. } = copy.expr.untyped_mut() else {
            return false;
        };
        self.resolve_selections(body)
            && self.built_dictionaries(body) <= self.built_dictionaries(&origin.expr)
    }

    fn resolve_selections(&mut self, expr: &mut CoreExpr) -> bool {
        for child in expr.children_mut() {
            if !self.resolve_selections(child) {
                return false;
            }
        }
        let CoreExpr::TupleField { object, index, .. } = expr else {
            return true;
        };
        if self.dictionary_of(object).is_none() {
            return true;
        }
        let Some(mut field) = self.field(object, *index) else {
            return false;
        };
        let renames = fresh_names_for(&field, self.next_id);
        rename(&mut field, &renames);
        if !free_locals(&field, &self.globals).is_empty() {
            return false;
        }
        *expr = field;
        true
    }

    /// The dictionaries `expr` builds, other than one it passes to a
    /// candidate that is copied for it.
    fn built_dictionaries(&self, expr: &CoreExpr) -> usize {
        if let CoreExpr::App { func, args, .. } = expr {
            if self.dictionary_of(expr).is_some() {
                return 1;
            }
            if let Some(callee) = callee(func)
                && let Some(candidate) = self.candidates.get(&callee)
            {
                return args
                    .iter()
                    .enumerate()
                    .map(|(position, arg)| {
                        let passed_on = candidate.slots.contains(&(position, SlotKind::Dictionary))
                            && self.dictionary_of(arg).is_some();
                        if passed_on { 0 } else { self.built_dictionaries(arg) }
                    })
                    .sum();
            }
        }
        expr.children().into_iter().map(|child| self.built_dictionaries(child)).sum()
    }
}

impl Specialiser<'_> {
    /// `origin` with `arg` in place of its parameter at `slot`, and `free`'s
    /// variables as parameters at the end, named `copy`, with the types
    /// `types` gives it.
    fn copy_of(
        &mut self,
        origin: &CoreDef,
        slot: usize,
        mut arg: CoreExpr,
        free: &[ScopedBinder],
        copy: CoreBinder,
        types: &CopyTypes,
    ) -> CoreDef {
        let mut lam = origin.expr.untyped().clone();
        let renames = fresh_names_for(&lam, self.next_id);
        rename(&mut lam, &renames);
        type_beta::substitute(&mut lam, &types.fixed, self.types);
        let CoreExpr::Lam { mut params, mut param_types, result_ty, body, span } = lam else {
            unreachable!("a candidate is a lambda");
        };
        let arity = params.len();
        let replaced = params.remove(slot);
        if param_types.len() == arity {
            param_types.remove(slot);
        } else {
            param_types = vec![None; params.len()];
        }

        let mut free_params = Vec::new();
        for (binder, ty) in free {
            let mut param = CoreBinder { id: fresh_id(self.next_id), ..*binder };
            if let (Some(_), Some(ty)) = (binder.ty, ty) {
                param.ty = Some(self.types.intern(ty.clone()));
            }
            rename(&mut arg, &HashMap::from([(binder.id, param.id)]));
            free_params.push(param);
        }

        let copy = self.copy_binder(origin, slot, copy, free, types);
        let mut body = *body;
        let mut subst = Substitution {
            origin: origin.binder.id,
            copy,
            slot,
            replaced: replaced.id,
            arg: &arg,
            free_params: &free_params,
            types,
            next_id: self.next_id,
        };
        subst.apply(&mut body);

        params.extend(free_params);
        param_types.extend(free.iter().map(|(_, ty)| ty.clone()));
        let mut expr = CoreExpr::Lam { params, param_types, result_ty, body: Box::new(body), span };
        if is_unchecked(&origin.expr) {
            expr = expr.unchecked();
        }
        if !types.params.is_empty() {
            let vars = types.quantified();
            expr = CoreExpr::TyLam { vars, expr: Box::new(expr), span };
        }
        CoreDef {
            name: copy.name,
            binder: copy,
            expr,
            is_dict_def: false,
            borrow_signature: None,
            result_ty: copy.ty.map(|ty| self.types.get(ty).clone()).or(origin.result_ty.clone()),
            is_anonymous: false,
            is_recursive: true,
            fip: None,
            span: origin.span,
        }
    }

    /// `copy` with the type of the function [`Self::copy_of`] makes.
    fn copy_binder(
        &mut self,
        origin: &CoreDef,
        slot: usize,
        copy: CoreBinder,
        free: &[ScopedBinder],
        types: &CopyTypes,
    ) -> CoreBinder {
        let Some(ty) = origin.binder.ty else {
            return copy;
        };
        let (_, function) = split_forall(self.types.get(ty));
        let CoreType::Function(mut params, row, result) = function.substitute(&types.fixed) else {
            return copy;
        };
        if slot < params.len() {
            params.remove(slot);
        }
        params.extend(free.iter().map(|(_, ty)| ty.clone().unwrap_or(CoreType::UNKNOWN)));
        let mut ty = CoreType::Function(params, row, result);
        if !types.params.is_empty() {
            ty = CoreType::Forall(types.quantified(), Box::new(ty));
        }
        CoreBinder::typed(copy.id, copy.name, self.types.intern(ty), self.types)
    }
}

/// A call of `callee`, at the type arguments `tys`, in place of one of
/// `func`.
fn call(
    callee: &CoreBinder,
    func: &CoreExpr,
    tys: Vec<CoreType>,
    mut args: Vec<CoreExpr>,
    extra: &[CoreBinder],
    span: Span,
) -> CoreExpr {
    args.extend(extra.iter().map(|binder| CoreExpr::bound_var(binder, span)));
    CoreExpr::App { func: Box::new(named_at(callee, func, tys, span)), args, span }
}

/// `callee` at the type arguments `tys`, in place of `func`.
fn named_at(callee: &CoreBinder, func: &CoreExpr, tys: Vec<CoreType>, span: Span) -> CoreExpr {
    let mut expr = CoreExpr::bound_var(callee, span);
    if !tys.is_empty() {
        expr = CoreExpr::TyApp { expr: Box::new(expr), tys, span };
    }
    if is_unchecked(func) { expr.unchecked() } else { expr }
}

struct Substitution<'a> {
    origin: CoreBinderId,
    copy: CoreBinder,
    slot: usize,
    replaced: CoreBinderId,
    arg: &'a CoreExpr,
    free_params: &'a [CoreBinder],
    types: &'a CopyTypes,
    next_id: &'a mut u32,
}

impl Substitution<'_> {
    fn apply(&mut self, expr: &mut CoreExpr) {
        if let CoreExpr::App { func, args, span } = expr
            && is_var(func, self.origin)
        {
            args.remove(self.slot);
            args.extend(self.free_params.iter().map(|param| CoreExpr::bound_var(param, *span)));
            let tys = self.types.args(type_args(func), |param| CoreType::Var(param.var));
            **func = named_at(&self.copy, func, tys, *span);
            for arg in args {
                self.apply(arg);
            }
            return;
        }
        if matches!(expr, CoreExpr::Var { .. }) && is_var(expr, self.replaced) {
            // Each use gets its own binders: a binder is bound once per
            // definition.
            let mut arg = self.arg.clone();
            let renames = fresh_names_for(&arg, self.next_id);
            rename(&mut arg, &renames);
            *expr = arg;
            return;
        }
        for child in expr.children_mut() {
            self.apply(child);
        }
    }
}

fn fresh_id(next_id: &mut u32) -> CoreBinderId {
    let id = CoreBinderId(*next_id);
    *next_id += 1;
    id
}

fn is_var(expr: &CoreExpr, id: CoreBinderId) -> bool {
    callee(expr) == Some(id)
}

/// The variable `func` names, whatever types it is given.
fn callee(func: &CoreExpr) -> Option<CoreBinderId> {
    match func.untyped() {
        CoreExpr::Var { var, .. } => var.binder,
        _ => None,
    }
}

/// The type `expr` is recorded to have, if inference didn't let it disagree
/// with its surroundings.
fn recorded_type(expr: &CoreExpr) -> Option<TypeId> {
    match expr {
        CoreExpr::Typed { ty, .. } if *ty != TypeId::UNKNOWN => Some(*ty),
        CoreExpr::Typed { expr, .. } => recorded_type(expr),
        _ => None,
    }
}

fn contains_return(expr: &CoreExpr) -> bool {
    matches!(expr, CoreExpr::Return { .. }) || expr.children().into_iter().any(contains_return)
}

/// The variables `expr` uses that are bound neither in it nor at the top
/// level, in the order they first appear.
fn free_locals(expr: &CoreExpr, globals: &HashSet<CoreBinderId>) -> Vec<CoreBinderId> {
    let mut bound = Vec::new();
    bound_in(expr, &mut bound);
    let bound: HashSet<CoreBinderId> = bound.into_iter().collect();
    let mut free = Vec::new();
    uses_in(expr, &mut |id| {
        if !bound.contains(&id) && !globals.contains(&id) && !free.contains(&id) {
            free.push(id);
        }
    });
    free
}

fn uses_in(expr: &CoreExpr, found: &mut impl FnMut(CoreBinderId)) {
    if let CoreExpr::Var { var: CoreVarRef { binder: Some(id), .. }, .. } = expr {
        found(*id);
    }
    for child in expr.children() {
        uses_in(child, found);
    }
}

/// A binder, with its type where Core knows it.
type ScopedBinder = (CoreBinder, Option<CoreType>);

/// The binders around an expression.
type Scope = HashMap<CoreBinderId, ScopedBinder>;

/// The binders `expr` itself binds, other than a handler's, with the types
/// recorded beside them.
fn own_binders(expr: &CoreExpr) -> Vec<ScopedBinder> {
    match expr {
        CoreExpr::Lam { params, param_types, .. } => {
            let aligned = param_types.len() == params.len();
            let ty = |index: usize| if aligned { param_types[index].clone() } else { None };
            params.iter().enumerate().map(|(index, param)| (*param, ty(index))).collect()
        }
        CoreExpr::Let { var, .. } | CoreExpr::LetRec { var, .. } => vec![(*var, None)],
        CoreExpr::LetRecGroup { bindings, .. } => {
            bindings.iter().map(|(var, _)| (*var, None)).collect()
        }
        CoreExpr::Case { alts, .. } => {
            let bound = alts.iter().flat_map(|alt| pattern_binders(&alt.pat));
            bound.map(|binder| (binder, None)).collect()
        }
        _ => Vec::new(),
    }
}

fn handler_binders(handler: &CoreHandler) -> Vec<ScopedBinder> {
    let CoreHandler { params, param_types, resume, resume_ty, state, state_ty, .. } = handler;
    let ty = |index: usize| param_types.get(index).cloned().flatten();
    let params = params.iter().enumerate().map(|(index, param)| (*param, ty(index)));
    params
        .chain([(*resume, resume_ty.clone())])
        .chain(state.map(|state| (state, state_ty.clone())))
        .collect()
}

fn bound_in(expr: &CoreExpr, out: &mut Vec<CoreBinderId>) {
    if let CoreExpr::Handle { handlers, .. } = expr {
        let bound = handlers.iter().flat_map(handler_binders);
        out.extend(bound.map(|(binder, _)| binder.id));
    }
    out.extend(own_binders(expr).into_iter().map(|(binder, _)| binder.id));
    expr.children().into_iter().for_each(|child| bound_in(child, out));
}

/// A fresh id for every binder `expr` binds.
fn fresh_names_for(expr: &CoreExpr, next_id: &mut u32) -> HashMap<CoreBinderId, CoreBinderId> {
    let mut bound = Vec::new();
    bound_in(expr, &mut bound);
    bound.sort_by_key(|id| id.0);
    bound.dedup();
    bound.into_iter().map(|id| (id, fresh_id(next_id))).collect()
}

/// Renames the binders and variables of `expr` that `renames` names.
fn rename(expr: &mut CoreExpr, renames: &HashMap<CoreBinderId, CoreBinderId>) {
    let renamed = |binder: &mut CoreBinder| {
        if let Some(id) = renames.get(&binder.id) {
            binder.id = *id;
        }
    };
    match expr {
        CoreExpr::Var { var, .. } => {
            if let Some(id) = var.binder.and_then(|id| renames.get(&id)) {
                var.binder = Some(*id);
            }
        }
        CoreExpr::Lam { params, .. } => params.iter_mut().for_each(renamed),
        CoreExpr::Let { var, .. } | CoreExpr::LetRec { var, .. } => renamed(var),
        CoreExpr::LetRecGroup { bindings, .. } => {
            bindings.iter_mut().for_each(|(var, _)| renamed(var));
        }
        CoreExpr::Case { alts, .. } => {
            for alt in alts {
                rename_pattern(&mut alt.pat, renames);
            }
        }
        CoreExpr::Handle { handlers, .. } => {
            for handler in handlers {
                handler.params.iter_mut().for_each(renamed);
                renamed(&mut handler.resume);
                if let Some(state) = &mut handler.state {
                    renamed(state);
                }
            }
        }
        _ => {}
    }
    for child in expr.children_mut() {
        rename(child, renames);
    }
}

fn rename_pattern(pat: &mut CorePat, renames: &HashMap<CoreBinderId, CoreBinderId>) {
    match pat {
        CorePat::Var(binder) => {
            if let Some(id) = renames.get(&binder.id) {
                binder.id = *id;
            }
        }
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            for field in fields {
                rename_pattern(field, renames);
            }
        }
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
    }
}
