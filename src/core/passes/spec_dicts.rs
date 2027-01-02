//! Copies of an overloaded function for the types and dictionaries its calls
//! give it.
//!
//! `fn dbl(x) { x + x }` takes an `Add` dictionary and calls the method it
//! finds there. For a call such as `dbl(2)`, whose dictionary is a known one,
//! this pass makes a copy, `dbl$d1`, at that type. The copy takes no
//! dictionary and its methods are the instance's own, which for a built-in type
//! are single instructions. The call then calls the copy.
//!
//! - **The function itself stays**, for a call whose dictionary isn't known,
//!   for other modules, and for the functions the VM compiles from the syntax
//!   tree. A nested function has none of those callers, so it goes if nothing
//!   calls it any more.
//! - **Calls in a copy are rewritten too.** That is how a copy calls itself, and
//!   how a helper's helper gets its own copy.
//! - **A nested function's call can name what is around the function**: the
//!   type parameters and the dictionaries of the one it is written in.
//! - **Without `-O` only the built-in types' dictionaries count as known.** A
//!   helper without a signature takes a dictionary too, and adding two integers
//!   shouldn't be a call because of that. Any other method is a call anyway.

use std::collections::{HashMap, HashSet};

use crate::core::{
    CoreBinder, CoreBinderId, CoreDef, CoreExpr, CoreProgram, CoreType, TypeTable,
    operators::{BuiltinDictionaries, BuiltinSlot, dictionary_key},
};
use crate::diagnostics::position::Span;
use crate::shared::opt_bisect;
use crate::syntax::{Identifier, interner::Interner};
use crate::types::{TypeVarId, kind::Kind};

use super::helpers::expr_size;
use super::known_dictionaries::Dictionaries;
use super::spec_args::{
    callee, fresh_id, fresh_names_for, named_at, rename, split_forall, type_args,
};
use super::type_beta;

/// At most this many copies of one function. The calls after that pass their
/// dictionaries.
const MAX_COPIES: usize = 3;

/// A function bigger than this gets one copy only.
const MAX_SIZE_TO_COPY_AGAIN: usize = 400;

/// Makes the copies for `program`'s calls. Returns whether it made any.
pub(super) fn specialise_overloaded(
    program: &mut CoreProgram,
    interner: &mut Interner,
    next_id: &mut u32,
    optimize: bool,
) -> bool {
    let mut pass = Specialiser {
        optimize,
        functions: HashMap::new(),
        copies: HashMap::new(),
        unvisited: HashMap::new(),
        dictionaries: Dictionaries::of(program),
        builtins: &program.builtin_dictionaries,
        scope: Scope::default(),
        types: &mut program.types,
        interner,
        next_id,
        made: false,
        dictionary_copies: HashMap::new(),
    };
    for def in program.defs.iter().filter(|def| !def.is_dict_def) {
        pass.add_function(&def.binder, &def.expr, true);
    }

    for def in program.defs.iter_mut().filter(|def| !def.is_dict_def) {
        opt_bisect::set_def(|| opt_bisect::def_name(def.name, Some(pass.interner)));
        pass.visit(&mut def.expr);
    }
    // A copy goes after the function it is a copy of. The calls in it can ask
    // for more copies, so this goes on until there is none left to visit.
    while let Some(origin) = pass.next_unvisited(&program.defs) {
        let position = program.defs.iter().position(|def| def.binder.id == origin);
        let position = position.expect("only a definition's copies are left");
        for copy in pass.unvisited.remove(&origin).unwrap_or_default().into_iter().rev() {
            let origin = &program.defs[position];
            let mut def = copy.definition(origin, pass.types);
            opt_bisect::set_def(|| opt_bisect::def_name(def.name, Some(pass.interner)));
            pass.visit(&mut def.expr);
            program.defs.insert(position + 1, def);
        }
    }
    let Specialiser { dictionary_copies, made, .. } = pass;
    program.dictionary_copies = dictionary_copies;
    made
}

/// A function that takes dictionaries, the first of its parameters.
struct Overloaded {
    binder: CoreBinder,
    is_top_level: bool,
    /// Its type parameters.
    vars: Vec<(TypeVarId, Kind)>,
    dictionaries: usize,
    arity: usize,
    size: usize,
    expr: CoreExpr,
    /// What is in scope where it is defined.
    scope: Scope,
}

/// The type parameters and the dictionary parameters around an expression.
#[derive(Clone, Default)]
struct Scope {
    types: HashSet<TypeVarId>,
    dictionaries: HashSet<CoreBinderId>,
}

/// What a call gives a function that a copy can have built in: the type or
/// the dictionary for each parameter, or `None` where the copy keeps it.
struct Given {
    types: Vec<Option<CoreType>>,
    dictionaries: Vec<Option<CoreExpr>>,
    /// The dictionaries written out, if all of them are known.
    dictionary_keys: Option<String>,
}

impl Given {
    /// What is left of `args`, the types or the values of a call.
    fn kept<T: Clone, U>(given: &[Option<U>], args: &[T]) -> Vec<T> {
        let is_kept = |index: usize| given.get(index).is_none_or(Option::is_none);
        args.iter()
            .enumerate()
            .filter(|(index, _)| is_kept(*index))
            .map(|(_, a)| a.clone())
            .collect()
    }
}

/// A copy, before the calls in it are rewritten.
struct Copy {
    binder: CoreBinder,
    expr: CoreExpr,
}

impl Copy {
    /// The definition of this copy of the definition `origin`.
    fn definition(self, origin: &CoreDef, types: &TypeTable) -> CoreDef {
        let Self { binder, expr } = self;
        CoreDef {
            name: binder.name,
            binder,
            expr,
            is_dict_def: false,
            borrow_signature: None,
            result_ty: binder.ty.map(|ty| types.get(ty).clone()).or(origin.result_ty.clone()),
            is_anonymous: origin.is_anonymous,
            is_recursive: origin.is_recursive,
            fip: origin.fip,
            span: origin.span,
        }
    }
}

struct Specialiser<'a> {
    optimize: bool,
    /// The copies of top-level functions for which every dictionary of the call
    /// is known. A nested function can have a top-level one's name.
    dictionary_copies: HashMap<(Identifier, String), Identifier>,
    functions: HashMap<CoreBinderId, Overloaded>,
    /// The copies of each function by what they are for, or `None` for a copy
    /// that isn't worth making.
    copies: HashMap<CoreBinderId, HashMap<String, Option<CoreBinder>>>,
    /// The copies still to visit, by the function they are copies of.
    unvisited: HashMap<CoreBinderId, Vec<Copy>>,
    dictionaries: Dictionaries,
    builtins: &'a BuiltinDictionaries,
    /// What is in scope at the expression being visited.
    scope: Scope,
    types: &'a mut TypeTable,
    interner: &'a mut Interner,
    next_id: &'a mut u32,
    made: bool,
}

impl Specialiser<'_> {
    fn next_unvisited(&self, defs: &[CoreDef]) -> Option<CoreBinderId> {
        // In the program's order, so that the copies' ids don't depend on a
        // hash map's.
        defs.iter().map(|def| def.binder.id).find(|id| self.unvisited.contains_key(id))
    }

    /// Notes `binder`, defined as `expr`, if it takes dictionaries.
    fn add_function(&mut self, binder: &CoreBinder, expr: &CoreExpr, is_top_level: bool) -> bool {
        let CoreExpr::Lam { params, .. } = expr.untyped() else {
            return false;
        };
        let Some(ty) = binder.ty else {
            return false;
        };
        let (vars, function) = split_forall(self.types.get(ty));
        let CoreType::Function(param_types, ..) = function else {
            return false;
        };
        let is_dictionary = |ty: &&CoreType| matches!(ty, CoreType::Dict(..));
        let dictionaries = param_types.iter().take_while(is_dictionary).count();
        if dictionaries == 0 || param_types.len() != params.len() {
            return false;
        }
        let function = Overloaded {
            binder: *binder,
            is_top_level,
            vars: vars.to_vec(),
            dictionaries,
            arity: params.len(),
            size: expr_size(expr),
            expr: expr.clone(),
            scope: self.scope.clone(),
        };
        self.functions.insert(binder.id, function);
        true
    }

    /// Rewrites the calls in `expr`.
    fn visit(&mut self, expr: &mut CoreExpr) {
        match expr {
            CoreExpr::TyLam { vars, expr, .. } => {
                let added: Vec<_> = vars
                    .iter()
                    .map(|(var, _)| *var)
                    .filter(|var| self.scope.types.insert(*var))
                    .collect();
                self.visit(expr);
                self.scope.types.retain(|var| !added.contains(var));
            }
            CoreExpr::Lam { params, body, .. } => {
                let added: Vec<_> = params
                    .iter()
                    .filter(|param| self.is_dictionary(param))
                    .map(|param| param.id)
                    .collect();
                self.scope.dictionaries.extend(&added);
                self.visit(body);
                self.scope.dictionaries.retain(|id| !added.contains(id));
            }
            CoreExpr::Let { .. } | CoreExpr::LetRec { .. } | CoreExpr::LetRecGroup { .. } => {
                self.visit_bindings(expr);
            }
            _ => expr.children_mut().into_iter().for_each(|child| self.visit(child)),
        }
        if let CoreExpr::App { func, args, span } = expr
            && let Some(call) = self.call_of_copy(func, args, *span)
        {
            *expr = call;
        }
    }

    fn is_dictionary(&self, binder: &CoreBinder) -> bool {
        binder.ty.is_some_and(|ty| matches!(self.types.get(ty), CoreType::Dict(..)))
    }

    /// Visits `expr`, a `let` of some kind, whose functions get their copies
    /// beside them.
    fn visit_bindings(&mut self, expr: &mut CoreExpr) {
        let functions = match expr {
            CoreExpr::Let { var, rhs, .. } | CoreExpr::LetRec { var, rhs, .. } => {
                vec![(*var, &**rhs)]
            }
            CoreExpr::LetRecGroup { bindings, .. } => {
                bindings.iter().map(|(var, rhs)| (*var, &**rhs)).collect()
            }
            _ => unreachable!("only a `let` has bindings"),
        };
        let overloaded: HashSet<CoreBinderId> = functions
            .into_iter()
            .filter(|(var, rhs)| self.add_function(var, rhs, false))
            .map(|(var, _)| var.id)
            .collect();
        if overloaded.is_empty() {
            expr.children_mut().into_iter().for_each(|child| self.visit(child));
            return;
        }

        let whole = std::mem::replace(expr, CoreExpr::placeholder());
        let (bindings, mut body, span) = match whole {
            CoreExpr::Let { var, rhs, body, span } | CoreExpr::LetRec { var, rhs, body, span } => {
                (vec![(var, rhs)], body, span)
            }
            CoreExpr::LetRecGroup { bindings, body, span } => (bindings, body, span),
            _ => unreachable!("only a `let` has bindings"),
        };
        self.visit(&mut body);

        // What is used from the body, and from what that uses.
        let mut waiting = bindings;
        let mut kept: Vec<(CoreBinder, Box<CoreExpr>)> = Vec::new();
        loop {
            let position = waiting.iter().position(|(var, _)| {
                !overloaded.contains(&var.id)
                    || uses(&body, var.id)
                    || kept.iter().any(|(_, rhs)| uses(rhs, var.id))
            });
            if let Some(position) = position {
                let (var, mut rhs) = waiting.remove(position);
                self.visit(&mut rhs);
                kept.push((var, rhs));
                continue;
            }
            let mut copied: Vec<_> =
                overloaded.iter().filter(|id| self.unvisited.contains_key(id)).copied().collect();
            copied.sort_by_key(|id| id.0);
            let Some(origin) = copied.first() else { break };
            for copy in self.unvisited.remove(origin).unwrap_or_default() {
                let mut rhs = Box::new(copy.expr);
                self.visit(&mut rhs);
                kept.push((copy.binder, rhs));
            }
        }
        for id in overloaded {
            self.functions.remove(&id);
            self.copies.remove(&id);
        }
        *expr = bind(kept, body, span);
    }

    /// The call of a copy that `func(args)` becomes, if it calls a function
    /// with a dictionary that is known.
    fn call_of_copy(&mut self, func: &CoreExpr, args: &[CoreExpr], span: Span) -> Option<CoreExpr> {
        let origin = callee(func)?;
        let function = self.functions.get(&origin)?;
        let tys = type_args(func);
        if args.len() != function.arity || tys.len() != function.vars.len() {
            return None;
        }
        let (given, key) = self.given(function, tys, args)?;
        let existing = self.copies.get(&origin).and_then(|copies| copies.get(&key));
        let copy = match existing {
            Some(copy) => (*copy)?,
            None => {
                let copy = self.make_copy(origin, &given);
                if let Some(copy) = copy
                    && let Some(dictionaries) = given.dictionary_keys
                    && self.functions[&origin].is_top_level
                {
                    let origin = self.functions[&origin].binder.name;
                    self.dictionary_copies.entry((origin, dictionaries)).or_insert(copy.name);
                }
                self.copies.entry(origin).or_default().insert(key, copy);
                copy?
            }
        };
        let func = named_at(&copy, Given::kept(&given.types, tys), span);
        let args = Given::kept(&given.dictionaries, args);
        Some(CoreExpr::App { func: Box::new(func), args, span })
    }

    /// What a call of `function` gives it that a copy can have built in, and
    /// that written out. `None` if no dictionary is known.
    fn given(
        &self,
        function: &Overloaded,
        tys: &[CoreType],
        args: &[CoreExpr],
    ) -> Option<(Given, String)> {
        let scope = &function.scope;
        let known: Vec<_> = args[..function.dictionaries]
            .iter()
            .map(|arg| self.dictionary_key(arg, scope).map(|key| (arg.clone(), key)))
            .collect();
        if known.iter().all(Option::is_none) {
            return None;
        }
        let in_scope =
            |ty: &&CoreType| ty.free_type_vars().iter().all(|var| scope.types.contains(var));
        let types: Vec<_> = tys.iter().map(|ty| Some(ty).filter(in_scope).cloned()).collect();
        let keys: Vec<_> = known.iter().map(|known| known.as_ref().map(|(_, key)| key)).collect();
        let key = format!("{types:?} {keys:?}");
        let dictionary_keys =
            keys.iter().map(|key| key.map(String::as_str)).collect::<Option<Vec<_>>>();
        let dictionary_keys = dictionary_keys.map(|keys| keys.join(","));
        let dictionaries = known.into_iter().map(|known| known.map(|(arg, _)| arg)).collect();
        Some((Given { types, dictionaries, dictionary_keys }, key))
    }

    /// `arg` written out, if it is a dictionary built from the program's
    /// definitions and from the dictionary parameters in `scope`.
    fn dictionary_key(&self, arg: &CoreExpr, scope: &Scope) -> Option<String> {
        // One that this program doesn't define has its name only.
        if let Some(name) = self.builtin_dictionary(arg) {
            return Some(dictionary_key(name, &[]));
        }
        if !self.optimize {
            return None;
        }
        if let Some((def, args)) = self.dictionaries.find(arg) {
            let args = args.iter().map(|arg| self.dictionary_key(arg, scope));
            return Some(dictionary_key(def.name, &args.collect::<Option<Vec<_>>>()?));
        }
        match arg.untyped() {
            CoreExpr::TupleField { object, index, .. } => {
                Some(format!("{}.{index}", self.dictionary_key(object, scope)?))
            }
            other => {
                let id = callee(other).filter(|id| scope.dictionaries.contains(id))?;
                Some(format!("#{}", id.0))
            }
        }
    }

    /// Makes the copy of `origin` for `given`, which still has to be visited.
    fn make_copy(&mut self, origin: CoreBinderId, given: &Given) -> Option<CoreBinder> {
        let function = &self.functions[&origin];
        let made = self.copies.get(&origin).map_or(0, |c| c.values().flatten().count());
        if made >= MAX_COPIES || (made > 0 && function.size > MAX_SIZE_TO_COPY_AGAIN) {
            return None;
        }

        let fixed: HashMap<TypeVarId, CoreType> = function
            .vars
            .iter()
            .zip(&given.types)
            .filter_map(|((var, _), ty)| Some((*var, ty.clone()?)))
            .collect();
        let vars = Given::kept(&given.types, &function.vars);

        let mut lam = function.expr.untyped().clone();
        let renames = fresh_names_for(&lam, self.next_id);
        rename(&mut lam, &renames);
        type_beta::substitute(&mut lam, &fixed, self.types);
        let CoreExpr::Lam { params, param_types, result_ty, mut body, span } = lam else {
            unreachable!("an overloaded function is a lambda");
        };
        for (param, dictionary) in params.iter().zip(&given.dictionaries) {
            if let Some(dictionary) = dictionary {
                *body = super::helpers::subst(
                    std::mem::replace(&mut *body, CoreExpr::placeholder()),
                    param.id,
                    dictionary,
                );
            }
        }
        self.use_instructions(&mut body);
        let scope = &function.scope.dictionaries;
        let params = Given::kept(&given.dictionaries, &params);
        let in_scope = |id| scope.contains(&id) || params.iter().any(|param| param.id == id);
        if !self.dictionaries.resolve_selections(&mut body, self.types, self.next_id, &in_scope)
            || self.built(&body) > self.built(&function.expr)
        {
            return None;
        }

        let name = format!("{}$d{}", self.interner.resolve(function.binder.name), made + 1);
        if !opt_bisect::allow("spec_dicts", || format!("make {name}")) {
            return None;
        }
        let param_types = if param_types.is_empty() {
            param_types
        } else {
            Given::kept(&given.dictionaries, &param_types)
        };
        let mut expr = CoreExpr::Lam { params, param_types, result_ty, body, span };
        let ty = function.binder.ty.expect("a function with dictionaries has a type");
        let (_, ty) = split_forall(self.types.get(ty));
        let CoreType::Function(param_types, row, result) = ty.substitute(&fixed) else {
            unreachable!("an overloaded function has a function's type");
        };
        let param_types = Given::kept(&given.dictionaries, &param_types);
        let mut ty = CoreType::Function(param_types, row, result);
        if !vars.is_empty() {
            expr = CoreExpr::TyLam { vars: vars.clone(), expr: Box::new(expr), span };
            ty = CoreType::Forall(vars, Box::new(ty));
        }
        let ty = self.types.intern(ty);
        let binder = CoreBinder::typed(fresh_id(self.next_id), self.interner.intern(&name), ty);
        self.unvisited.entry(origin).or_default().push(Copy { binder, expr });
        self.made = true;
        Some(binder)
    }

    /// The dictionaries `expr` builds each time it runs, apart from one it
    /// passes to a function that gets a copy for it. A copy that builds more
    /// than the function did, which was given them, would be slower.
    fn built(&self, expr: &CoreExpr) -> usize {
        if let CoreExpr::App { func, args, .. } = expr {
            if self.dictionaries.find(expr).is_some() {
                return 1;
            }
            if let Some(function) = callee(func).and_then(|id| self.functions.get(&id)) {
                let is_passed_on = |(index, arg): &(usize, &CoreExpr)| {
                    *index < function.dictionaries && self.dictionaries.key(arg).is_some()
                };
                let args = args.iter().enumerate().filter(|arg| !is_passed_on(arg));
                return args.map(|(_, arg)| self.built(arg)).sum();
            }
        }
        expr.children().into_iter().map(|child| self.built(child)).sum()
    }

    /// The name of the built-in type's dictionary that `expr` is.
    fn builtin_dictionary(&self, expr: &CoreExpr) -> Option<Identifier> {
        match expr.untyped() {
            CoreExpr::Var { var, .. } => {
                Some(var.name).filter(|name| self.builtins.contains(*name))
            }
            // Applied to the dictionaries its instance asks for.
            CoreExpr::App { func, .. } => self.builtin_dictionary(func),
            CoreExpr::TupleField { object, index, .. } => {
                match self.builtins.slot(self.builtin_dictionary(object)?, *index)? {
                    BuiltinSlot::Dictionary(name) => Some(name),
                    BuiltinSlot::Instruction(_) | BuiltinSlot::Method => None,
                }
            }
            _ => None,
        }
    }

    /// Replaces each call of a method that is one instruction with that
    /// instruction.
    fn use_instructions(&self, expr: &mut CoreExpr) {
        for child in expr.children_mut() {
            self.use_instructions(child);
        }
        if let CoreExpr::App { func, args, span } = expr
            && let CoreExpr::TupleField { object, index, .. } = func.untyped()
            && let Some(dictionary) = self.builtin_dictionary(object)
            && let Some(BuiltinSlot::Instruction(op)) = self.builtins.slot(dictionary, *index)
        {
            *expr = CoreExpr::PrimOp { op, args: std::mem::take(args), span: *span };
        }
    }
}

fn uses(expr: &CoreExpr, id: CoreBinderId) -> bool {
    matches!(expr, CoreExpr::Var { var, .. } if var.binder == Some(id))
        || expr.children().into_iter().any(|child| uses(child, id))
}

/// `body` with `bindings` around it: as one group where one uses another, and
/// else each on its own.
fn bind(bindings: Vec<(CoreBinder, Box<CoreExpr>)>, body: Box<CoreExpr>, span: Span) -> CoreExpr {
    let is_group = bindings.iter().any(|(var, _)| {
        bindings.iter().any(|(other, rhs)| other.id != var.id && uses(rhs, var.id))
    });
    if is_group {
        return CoreExpr::LetRecGroup { bindings, body, span };
    }
    bindings.into_iter().rev().fold(*body, |body, (var, rhs)| {
        let body = Box::new(body);
        if uses(&rhs, var.id) {
            CoreExpr::LetRec { var, rhs, body, span }
        } else {
            CoreExpr::Let { var, rhs, body, span }
        }
    })
}
