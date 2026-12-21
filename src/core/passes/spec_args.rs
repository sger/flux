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

use std::collections::{HashMap, HashSet};

use crate::core::{
    CoreBinder, CoreBinderId, CoreDef, CoreExpr, CorePat, CorePrimOp, CoreProgram, CoreType,
    CoreVarRef, TypeTable,
};
use crate::shared::opt_bisect;
use crate::syntax::Identifier;
use crate::syntax::interner::Interner;

use super::helpers::{expr_size, subst};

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
            .filter_map(|def| match &def.expr {
                CoreExpr::Lam { params, .. } => Some((def.binder.id, params.len())),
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
        interner,
        next_id,
    };

    // A copy's body can hold calls that themselves get copies, so the copies
    // join the definitions still to visit.
    let mut index = 0;
    while index < program.defs.len() {
        if !program.defs[index].is_dict_def {
            let scope = binders_of(&program.defs[index], &program.types);
            let def = &mut program.defs[index];
            opt_bisect::set_def(|| opt_bisect::def_name(def.name, Some(pass.interner)));
            pass.rewrite(&mut def.expr, &scope);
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
    let CoreExpr::Lam { params, body, .. } = &def.expr else {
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
        let CoreExpr::Var { var, .. } = expr else {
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
            CoreExpr::App { func, args, .. }
                if matches!(
                    func.as_ref(),
                    CoreExpr::Var { var: CoreVarRef { binder: Some(_), .. }, .. }
                ) =>
            {
                let CoreExpr::Var { var: CoreVarRef { binder: Some(callee), .. }, .. } =
                    func.as_ref()
                else {
                    unreachable!("checked by the guard");
                };
                for (position, arg) in args.iter().enumerate() {
                    match self.param(arg) {
                        Some(slot) => self.forwards[slot].push((*callee, position)),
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
                for child in children(expr) {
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
    /// The top-level functions, with their number of parameters.
    functions: HashMap<CoreBinderId, usize>,
    /// The dictionary definitions, by name: a call names its dictionary
    /// argument, which is defined after lowering.
    dictionaries: HashMap<Identifier, CoreDef>,
    copies: HashMap<CoreBinderId, usize>,
    /// The copy made for a candidate, a position and an argument with no
    /// free variables, which every call with the same argument shares.
    shared: HashMap<(CoreBinderId, usize, Shared), CoreBinder>,
    new_defs: Vec<CoreDef>,
    interner: &'a mut Interner,
    next_id: &'a mut u32,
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
    /// call is copied with that call already rewritten.
    fn rewrite(&mut self, expr: &mut CoreExpr, scope: &Scope) {
        for child in children_mut(expr) {
            self.rewrite(child, scope);
        }
        let CoreExpr::App { func, args, span } = expr else {
            return;
        };
        let CoreExpr::Var { var, .. } = func.as_ref() else {
            return;
        };
        let Some(origin) = var.binder else {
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
            if let Some(call) = self.specialise(origin, slot, kind, args, scope, *span) {
                *expr = call;
                return;
            }
        }
    }

    fn specialise(
        &mut self,
        origin: CoreBinderId,
        slot: usize,
        kind: SlotKind,
        args: &[CoreExpr],
        scope: &Scope,
        span: crate::diagnostics::position::Span,
    ) -> Option<CoreExpr> {
        let arg = &args[slot];
        let known = match (kind, arg) {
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
            ) if self.functions.get(function) == Some(&call_arity) => Known::Function(*function),
            (SlotKind::Dictionary, _) => Known::Dictionary(self.dictionary_key(arg)?),
            _ => return None,
        };
        let kept_args = args.iter().enumerate().filter(|&(index, _)| index != slot);
        let kept_args: Vec<CoreExpr> = kept_args.map(|(_, arg)| arg.clone()).collect();

        let shared = match &known {
            Known::Lambda => None,
            Known::Function(function) => Some(Shared::Function(*function)),
            Known::Dictionary(key) => Some(Shared::Dictionary(key.clone())),
        };
        if let Some(key) = &shared
            && let Some(copy) = self.shared.get(&(origin, slot, key.clone()))
        {
            return Some(call(copy, kept_args, &[], span));
        }
        let made = self.copies.get(&origin).copied().unwrap_or(0);
        if made >= MAX_COPIES {
            return None;
        }
        let free = match known {
            Known::Lambda => free_locals(arg, &self.globals)
                .into_iter()
                .map(|id| scope.get(&id).cloned())
                .collect::<Option<Vec<_>>>()?,
            Known::Function(_) | Known::Dictionary(_) => Vec::new(),
        };

        let origin_def = self.origins[&origin].clone();
        let name = format!("{}$s{}", self.interner.resolve(origin_def.name), made + 1);
        let name_id = self.interner.intern(&name);
        let copy = CoreBinder::with_rep(fresh_id(self.next_id), name_id, origin_def.binder.rep);
        let mut def = copy_of(&origin_def, slot, arg, &free, copy, self.next_id);
        if let Known::Dictionary(_) = known
            && !self.resolve_methods(&origin_def, &mut def)
        {
            return None;
        }
        if !opt_bisect::allow("spec_args", || format!("make {name}")) {
            return None;
        }
        self.new_defs.push(def);
        self.globals.insert(copy.id);
        self.copies.insert(origin, made + 1);
        if let Some(key) = shared {
            self.shared.insert((origin, slot, key), copy);
        }
        let free_binders: Vec<CoreBinder> = free.iter().map(|(binder, _)| *binder).collect();
        Some(call(&copy, kept_args, &free_binders, span))
    }
}

impl Specialiser<'_> {
    /// The definition `expr` names as a dictionary, with the dictionaries it
    /// is applied to: `__dict_Eq_Int`, or `__dict_Ord_Int(__dict_Eq_Int)`.
    fn dictionary_of<'e>(&self, expr: &'e CoreExpr) -> Option<(&CoreDef, &'e [CoreExpr])> {
        let (var, args): (&CoreVarRef, &[CoreExpr]) = match expr {
            CoreExpr::Var { var, .. } => (var, &[]),
            CoreExpr::App { func, args, .. } => match func.as_ref() {
                CoreExpr::Var { var, .. } => (var, args.as_slice()),
                _ => return None,
            },
            _ => return None,
        };
        let def = self.dictionaries.get(&var.name)?;
        if var.binder.is_some_and(|id| id != def.binder.id) {
            return None;
        }
        let context = match &def.expr {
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
    /// definition is applied to in place of its parameters.
    fn field(&self, dict: &CoreExpr, index: usize) -> Option<CoreExpr> {
        let (def, args) = self.dictionary_of(dict)?;
        let (params, mut body): (&[CoreBinder], &CoreExpr) = match &def.expr {
            CoreExpr::Lam { params, body, .. } => (params, body),
            other => (&[], other),
        };
        let mut lets: HashMap<CoreBinderId, &CoreExpr> = HashMap::new();
        while let CoreExpr::Let { var, rhs, body: rest, .. } = body {
            lets.insert(var.id, rhs);
            body = rest;
        }
        let CoreExpr::PrimOp { op: CorePrimOp::MakeTuple, args: fields, .. } = body else {
            return None;
        };
        let mut field = fields.get(index)?;
        if let CoreExpr::Var { var: CoreVarRef { binder: Some(id), .. }, .. } = field
            && let Some(rhs) = lets.get(id)
        {
            field = rhs;
        }
        let mut field = field.clone();
        for (param, arg) in params.iter().zip(args) {
            field = subst(field, param.id, arg);
        }
        Some(field)
    }

    /// Replaces each method or superclass selection from a known dictionary
    /// in `copy` with the field it selects. False when one can't be, or when
    /// the copy would build more dictionaries than `origin` does: a method
    /// of `Ord<List<List<Int>>>` builds `Ord<List<Int>>` at each call, where
    /// the call it replaces built the whole dictionary once.
    fn resolve_methods(&mut self, origin: &CoreDef, copy: &mut CoreDef) -> bool {
        let CoreExpr::Lam { body, .. } = &mut copy.expr else {
            return false;
        };
        self.resolve_selections(body)
            && self.built_dictionaries(body) <= self.built_dictionaries(&origin.expr)
    }

    fn resolve_selections(&mut self, expr: &mut CoreExpr) -> bool {
        for child in children_mut(expr) {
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
            if let CoreExpr::Var { var: CoreVarRef { binder: Some(callee), .. }, .. } =
                func.as_ref()
                && let Some(candidate) = self.candidates.get(callee)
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
        children(expr).into_iter().map(|child| self.built_dictionaries(child)).sum()
    }
}

fn call(
    callee: &CoreBinder,
    mut args: Vec<CoreExpr>,
    extra: &[CoreBinder],
    span: crate::diagnostics::position::Span,
) -> CoreExpr {
    args.extend(extra.iter().map(|binder| CoreExpr::bound_var(binder, span)));
    CoreExpr::App { func: Box::new(CoreExpr::bound_var(callee, span)), args, span }
}

/// `origin` with `arg` in place of its parameter at `slot`, and `free`'s
/// variables as parameters at the end, named `copy`.
fn copy_of(
    origin: &CoreDef,
    slot: usize,
    arg: &CoreExpr,
    free: &[(CoreBinder, Option<CoreType>)],
    copy: CoreBinder,
    next_id: &mut u32,
) -> CoreDef {
    let mut lam = origin.expr.clone();
    let renames = fresh_names_for(&lam, next_id);
    rename(&mut lam, &renames);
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

    let free_params: Vec<CoreBinder> =
        free.iter().map(|(binder, _)| CoreBinder { id: fresh_id(next_id), ..*binder }).collect();
    let mut arg = arg.clone();
    let to_params: HashMap<CoreBinderId, CoreBinderId> =
        free.iter().zip(&free_params).map(|((outer, _), param)| (outer.id, param.id)).collect();
    rename(&mut arg, &to_params);

    let mut body = *body;
    let mut subst = Substitution {
        origin: origin.binder.id,
        copy,
        slot,
        replaced: replaced.id,
        arg: &arg,
        free_params: &free_params,
        next_id,
    };
    subst.apply(&mut body);

    params.extend(free_params.iter().copied());
    param_types.extend(free.iter().map(|(_, ty)| ty.clone()));
    CoreDef {
        name: copy.name,
        binder: copy,
        expr: CoreExpr::Lam { params, param_types, result_ty, body: Box::new(body), span },
        is_dict_def: false,
        borrow_signature: None,
        result_ty: origin.result_ty.clone(),
        is_anonymous: false,
        is_recursive: true,
        fip: None,
        span: origin.span,
    }
}

struct Substitution<'a> {
    origin: CoreBinderId,
    copy: CoreBinder,
    slot: usize,
    replaced: CoreBinderId,
    arg: &'a CoreExpr,
    free_params: &'a [CoreBinder],
    next_id: &'a mut u32,
}

impl Substitution<'_> {
    fn apply(&mut self, expr: &mut CoreExpr) {
        if let CoreExpr::App { func, args, span } = expr
            && is_var(func, self.origin)
        {
            args.remove(self.slot);
            args.extend(self.free_params.iter().map(|param| CoreExpr::bound_var(param, *span)));
            **func = CoreExpr::bound_var(&self.copy, *span);
            for arg in args {
                self.apply(arg);
            }
            return;
        }
        if is_var(expr, self.replaced) {
            // Each use gets its own binders: a binder is bound once per
            // definition.
            let mut arg = self.arg.clone();
            let renames = fresh_names_for(&arg, self.next_id);
            rename(&mut arg, &renames);
            *expr = arg;
            return;
        }
        for child in children_mut(expr) {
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
    matches!(expr, CoreExpr::Var { var, .. } if var.binder == Some(id))
}

fn contains_return(expr: &CoreExpr) -> bool {
    matches!(expr, CoreExpr::Return { .. }) || children(expr).into_iter().any(contains_return)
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
    for child in children(expr) {
        uses_in(child, found);
    }
}

/// Every binder `expr` binds, with its type where Core knows it.
type Scope = HashMap<CoreBinderId, (CoreBinder, Option<CoreType>)>;

fn binders_of(def: &CoreDef, types: &TypeTable) -> Scope {
    let mut scope = Scope::new();
    collect_binders(&def.expr, Some(types), &mut scope);
    scope
}

/// Adds the binders of `expr` to `scope`. Without `types`, for a caller that
/// wants only the binders, their own types are left out.
fn collect_binders(expr: &CoreExpr, types: Option<&TypeTable>, scope: &mut Scope) {
    let typed = |binder: &CoreBinder| {
        (*binder, types.zip(binder.ty).map(|(types, ty)| types.get(ty).clone()))
    };
    match expr {
        CoreExpr::Lam { params, param_types, .. } => {
            let aligned = param_types.len() == params.len();
            for (index, param) in params.iter().enumerate() {
                let ty = if aligned { param_types[index].clone() } else { None };
                scope.insert(param.id, (*param, typed(param).1.or(ty)));
            }
        }
        CoreExpr::Let { var, .. } | CoreExpr::LetRec { var, .. } => {
            scope.insert(var.id, typed(var));
        }
        CoreExpr::LetRecGroup { bindings, .. } => {
            for (var, _) in bindings {
                scope.insert(var.id, typed(var));
            }
        }
        CoreExpr::Case { alts, .. } => {
            for alt in alts {
                let mut bound = Vec::new();
                pattern_binders(&alt.pat, &mut bound);
                for binder in bound {
                    scope.insert(binder.id, typed(&binder));
                }
            }
        }
        CoreExpr::Handle { handlers, .. } => {
            for handler in handlers {
                for (index, param) in handler.params.iter().enumerate() {
                    let ty = handler.param_types.get(index).cloned().flatten();
                    scope.insert(param.id, (*param, typed(param).1.or(ty)));
                }
                let ty = typed(&handler.resume).1.or_else(|| handler.resume_ty.clone());
                scope.insert(handler.resume.id, (handler.resume, ty));
                if let Some(state) = handler.state {
                    let ty = typed(&state).1.or_else(|| handler.state_ty.clone());
                    scope.insert(state.id, (state, ty));
                }
            }
        }
        _ => {}
    }
    for child in children(expr) {
        collect_binders(child, types, scope);
    }
}

fn pattern_binders(pat: &CorePat, out: &mut Vec<CoreBinder>) {
    match pat {
        CorePat::Var(binder) => out.push(*binder),
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            for field in fields {
                pattern_binders(field, out);
            }
        }
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
    }
}

fn bound_in(expr: &CoreExpr, out: &mut Vec<CoreBinderId>) {
    let mut scope = Scope::new();
    collect_binders(expr, None, &mut scope);
    out.extend(scope.into_keys());
}

/// A fresh id for every binder `expr` binds.
fn fresh_names_for(expr: &CoreExpr, next_id: &mut u32) -> HashMap<CoreBinderId, CoreBinderId> {
    let mut bound = Vec::new();
    bound_in(expr, &mut bound);
    bound.sort_by_key(|id| id.0);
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
    for child in children_mut(expr) {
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

fn children(expr: &CoreExpr) -> Vec<&CoreExpr> {
    match expr {
        CoreExpr::Var { .. } | CoreExpr::Lit(..) => Vec::new(),
        CoreExpr::Lam { body, .. } => vec![body],
        CoreExpr::App { func, args, .. } => std::iter::once(&**func).chain(args).collect(),
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => vec![rhs, body],
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            bindings.iter().map(|(_, rhs)| &**rhs).chain(std::iter::once(&**body)).collect()
        }
        CoreExpr::Case { scrutinee, alts, .. } => std::iter::once(&**scrutinee)
            .chain(alts.iter().flat_map(|alt| alt.guard.iter().chain(std::iter::once(&alt.rhs))))
            .collect(),
        CoreExpr::Con { fields: args, .. }
        | CoreExpr::PrimOp { args, .. }
        | CoreExpr::Perform { args, .. } => args.iter().collect(),
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            vec![object]
        }
        CoreExpr::Return { value, .. } => vec![value],
        CoreExpr::Handle { body, parameter, handlers, .. } => std::iter::once(&**body)
            .chain(parameter.as_deref())
            .chain(handlers.iter().map(|handler| &handler.body))
            .collect(),
    }
}

fn children_mut(expr: &mut CoreExpr) -> Vec<&mut CoreExpr> {
    match expr {
        CoreExpr::Var { .. } | CoreExpr::Lit(..) => Vec::new(),
        CoreExpr::Lam { body, .. } => vec![body],
        CoreExpr::App { func, args, .. } => std::iter::once(&mut **func).chain(args).collect(),
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => vec![rhs, body],
        CoreExpr::LetRecGroup { bindings, body, .. } => bindings
            .iter_mut()
            .map(|(_, rhs)| &mut **rhs)
            .chain(std::iter::once(&mut **body))
            .collect(),
        CoreExpr::Case { scrutinee, alts, .. } => std::iter::once(&mut **scrutinee)
            .chain(
                alts.iter_mut()
                    .flat_map(|alt| alt.guard.iter_mut().chain(std::iter::once(&mut alt.rhs))),
            )
            .collect(),
        CoreExpr::Con { fields: args, .. }
        | CoreExpr::PrimOp { args, .. }
        | CoreExpr::Perform { args, .. } => args.iter_mut().collect(),
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            vec![object]
        }
        CoreExpr::Return { value, .. } => vec![value],
        CoreExpr::Handle { body, parameter, handlers, .. } => std::iter::once(&mut **body)
            .chain(parameter.as_deref_mut())
            .chain(handlers.iter_mut().map(|handler| &mut handler.body))
            .collect(),
    }
}
