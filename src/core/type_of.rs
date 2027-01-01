//! The type of a typed Core expression.
//!
//! A pass that names a value it computed gives the name a type, from which
//! its representation follows. [`TypeOf`] works the type out from the types
//! written in the expression. It checks nothing: the typed lint
//! ([`super::passes::lint::types`]) does, and compares the types given here
//! with its own under `--verify-each`.

use std::collections::HashMap;

use super::{
    AssocTable, CoreBinder, CoreBinderId, CoreEffectRow, CoreExpr, CoreHandler, CoreLit, CorePat,
    CorePrimOp, CoreProgram, CoreType, DictTable, TypeId, TypeTable, passes::lint::types::Globals,
    signatures::Signature,
};
use crate::{
    syntax::Identifier,
    types::{TypeVarId, kind::Kind},
};

/// What an operation's name stands for: its signature, by effect and name.
pub type Operations = HashMap<(Identifier, Identifier), CoreType>;

/// The declared types of the `intrinsic fn`s a program's primitives were calls
/// to.
pub type Primitives = HashMap<CorePrimOp, Option<CoreType>>;

/// What some code does: the effects it performs, and the row variables of the
/// functions it calls.
#[derive(Debug, Default)]
pub struct Effects {
    pub labels: Vec<Identifier>,
    pub tails: Vec<TypeVarId>,
}

impl Effects {
    pub fn add(&mut self, other: &Effects) {
        self.add_all(&other.labels, &other.tails);
    }

    /// Adds the effects of calling a function of row `row`.
    pub fn add_row(&mut self, row: &CoreEffectRow) {
        self.add_all(row.labels(), row.tail().as_slice());
    }

    fn add_all(&mut self, labels: &[Identifier], tails: &[TypeVarId]) {
        for label in labels {
            if !self.labels.contains(label) {
                self.labels.push(*label);
            }
        }
        for tail in tails {
            if !self.tails.contains(tail) {
                self.tails.push(*tail);
            }
        }
    }

    /// Leaves what a handler of `effect` around the code lets through.
    pub fn handled(&mut self, effect: Identifier) {
        self.labels.retain(|label| *label != effect);
    }
}

/// Works out types in one program, with the binders around the expression
/// being looked at.
pub struct TypeOf<'a> {
    pub types: &'a mut TypeTable,
    pub operations: &'a Operations,
    primitives: &'a Primitives,
    dicts: &'a DictTable,
    assocs: &'a AssocTable,
    globals: &'a Globals,
    /// The type of each local binder in scope. A pass can copy a binder under
    /// itself, at another type.
    locals: HashMap<CoreBinderId, Option<TypeId>>,
}

impl<'a> TypeOf<'a> {
    /// For `program`, whose definitions have the types in `globals`.
    pub fn new(program: &'a mut CoreProgram, globals: &'a Globals) -> Self {
        Self {
            types: &mut program.types,
            operations: &program.operations,
            primitives: &program.primitives,
            dicts: &program.dicts,
            assocs: &program.assocs,
            globals,
            locals: HashMap::new(),
        }
    }

    // ── Scopes ───────────────────────────────────────────────────────────────

    /// Runs `inside` with `binders` in scope.
    pub fn under<R>(
        &mut self,
        binders: impl IntoIterator<Item = CoreBinder>,
        inside: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let outer: Vec<_> = binders
            .into_iter()
            .map(|binder| (binder.id, self.locals.insert(binder.id, binder.ty)))
            .collect();
        let result = inside(self);
        for (id, ty) in outer.into_iter().rev() {
            match ty {
                Some(ty) => self.locals.insert(id, ty),
                None => self.locals.remove(&id),
            };
        }
        result
    }

    /// Runs `visit` on each expression directly inside `expr`, with the
    /// binders `expr` puts around it in scope.
    pub fn for_each_child(
        &mut self,
        expr: &mut CoreExpr,
        visit: &mut impl FnMut(&mut Self, &mut CoreExpr),
    ) {
        match expr {
            CoreExpr::Lam { params, body, .. } => {
                self.under(params.iter().copied(), |types| visit(types, body));
            }
            CoreExpr::Let { var, rhs, body, .. } => {
                visit(self, rhs);
                self.under([*var], |types| visit(types, body));
            }
            CoreExpr::LetRec { var, rhs, body, .. } => self.under([*var], |types| {
                visit(types, rhs);
                visit(types, body);
            }),
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                let vars: Vec<_> = bindings.iter().map(|(var, _)| *var).collect();
                self.under(vars, |types| {
                    bindings.iter_mut().for_each(|(_, rhs)| visit(types, rhs));
                    visit(types, body);
                });
            }
            CoreExpr::Case { scrutinee, alts, .. } => {
                visit(self, scrutinee);
                for alt in alts {
                    self.under(pattern_binders(&alt.pat), |types| {
                        alt.guard.iter_mut().for_each(|guard| visit(types, guard));
                        visit(types, &mut alt.rhs);
                    });
                }
            }
            CoreExpr::Handle { body, parameter, handlers, .. } => {
                visit(self, body);
                parameter.iter_mut().for_each(|parameter| visit(self, parameter));
                for handler in handlers {
                    self.under(clause_binders(handler), |types| visit(types, &mut handler.body));
                }
            }
            _ => expr.children_mut().into_iter().for_each(|child| visit(self, child)),
        }
    }

    // ── Types ────────────────────────────────────────────────────────────────

    /// The type of `expr`, or [`TypeId::UNKNOWN`] when Core doesn't say it or
    /// `expr` doesn't return to its place.
    pub fn type_of(&mut self, expr: &CoreExpr) -> TypeId {
        self.value(expr).unwrap_or(TypeId::UNKNOWN)
    }

    /// The type of `expr`, or `None` when it returns early and has none.
    fn value(&mut self, expr: &CoreExpr) -> Option<TypeId> {
        Some(match expr {
            CoreExpr::Var { var, .. } => {
                let ty = match var.binder {
                    Some(id) => match self.locals.get(&id) {
                        Some(ty) => *ty,
                        None => self.globals.binder(id),
                    },
                    None => self.globals.named(var.name),
                };
                ty.unwrap_or(TypeId::UNKNOWN)
            }
            CoreExpr::Lit(lit, _) => self.types.intern(lit_type(lit)),
            CoreExpr::Lam { params, result_ty, body, .. } => {
                let result = match result_ty {
                    Some(ty) => ty.clone(),
                    None => {
                        let ty = self.under(params.iter().copied(), |types| types.type_of(body));
                        self.types.get(ty).clone()
                    }
                };
                let row = self.under(params.iter().copied(), |types| types.row_of_body(body));
                let param = |param: &CoreBinder| param.ty.unwrap_or(TypeId::UNKNOWN);
                let params = params.iter().map(|p| self.types.get(param(p)).clone()).collect();
                let ty = CoreType::Function(params, row, Box::new(result));
                self.types.intern(ty)
            }
            CoreExpr::App { func, .. } => {
                let func = self.value(func)?;
                match self.reduced(func) {
                    CoreType::Function(_, _, result) => self.types.intern(*result),
                    _ => TypeId::UNKNOWN,
                }
            }
            CoreExpr::Let { var, body, .. } | CoreExpr::LetRec { var, body, .. } => {
                return self.under([*var], |types| types.value(body));
            }
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                let vars: Vec<_> = bindings.iter().map(|(var, _)| *var).collect();
                return self.under(vars, |types| types.value(body));
            }
            CoreExpr::Case { alts, join_ty, .. } => {
                let found = alts.iter().find_map(|alt| {
                    self.under(pattern_binders(&alt.pat), |types| types.value(&alt.rhs))
                })?;
                match join_ty {
                    Some(ty) => self.types.intern(ty.clone()),
                    None => found,
                }
            }
            CoreExpr::PrimOp { op, args, .. } => self.primitive(*op, args),
            CoreExpr::TupleField { object, index, .. } => {
                let object = self.value(object)?;
                self.field(object, *index)
            }
            CoreExpr::Return { .. } => return None,
            CoreExpr::Perform { effect, operation, .. } => self.performed(*effect, *operation, &[]),
            CoreExpr::Handle { body, .. } => self.type_of(body),
            CoreExpr::TyLam { vars, expr, .. } => {
                let body = self.type_of(expr);
                let body = Box::new(self.types.get(body).clone());
                self.types.intern(CoreType::Forall(vars.clone(), body))
            }
            CoreExpr::TyApp { expr, tys, .. } => match expr.as_ref() {
                CoreExpr::Perform { effect, operation, .. } => {
                    self.performed(*effect, *operation, tys)
                }
                expr => {
                    let polymorphic = self.value(expr)?;
                    let ty = instantiate(self.types.get(polymorphic), tys);
                    self.types.intern(ty)
                }
            },
            // What inference let `expr` be isn't what it is, except where
            // its own shape says.
            CoreExpr::Typed { expr, ty: TypeId::UNKNOWN, .. } => match expr.untyped() {
                shape @ (CoreExpr::Lit(..) | CoreExpr::PrimOp { .. }) => self.type_of(shape),
                _ => TypeId::UNKNOWN,
            },
            CoreExpr::Typed { ty, .. } => *ty,
            // Lowering records these where it knows them.
            CoreExpr::Con { .. } | CoreExpr::MemberAccess { .. } => TypeId::UNKNOWN,
        })
    }

    /// The row of a function whose body is `body`. A row has one variable, so
    /// one that needs more isn't known.
    fn row_of_body(&mut self, body: &CoreExpr) -> CoreEffectRow {
        let mut effects = Effects::default();
        self.effects(body, &mut effects);
        let tail = match effects.tails.as_slice() {
            [] => None,
            [tail] => Some(*tail),
            _ => unknown_row().tail(),
        };
        CoreEffectRow::new(effects.labels, tail)
    }

    /// Adds what running `expr` does to `out`.
    fn effects(&mut self, expr: &CoreExpr, out: &mut Effects) {
        match expr {
            // Making a function doesn't call it.
            CoreExpr::Lam { .. } => return,
            CoreExpr::App { func, .. } => {
                // As in the lint, the callee's own type is the exact one.
                let row = self.row_of(func.untyped()).or_else(|| self.row_of(func));
                out.add_row(&row.unwrap_or_else(unknown_row));
            }
            CoreExpr::Perform { effect, .. } => {
                out.add_row(&CoreEffectRow::new([*effect], None));
            }
            CoreExpr::Typed { expr, ty, .. } => {
                if let CoreExpr::PrimOp { op, args, .. } = expr.as_ref() {
                    let args: Vec<_> = args.iter().map(|arg| self.type_of(arg)).collect();
                    let args = args.iter().map(|arg| Some(self.types.get(*arg)));
                    let result = self.reduced(*ty);
                    if let Some((_, row)) = declared_primitive(self.primitives, *op, &result, args)
                    {
                        out.add_row(&row);
                    }
                }
            }
            CoreExpr::Handle { body, effect, parameter, handlers, .. } => {
                let mut inside = Effects::default();
                self.effects(body, &mut inside);
                inside.handled(*effect);
                out.add(&inside);
                parameter.iter().for_each(|parameter| self.effects(parameter, out));
                for handler in handlers {
                    self.under(clause_binders(handler), |types| types.effects(&handler.body, out));
                }
                return;
            }
            CoreExpr::Let { var, rhs, body, .. } => {
                self.effects(rhs, out);
                return self.under([*var], |types| types.effects(body, out));
            }
            CoreExpr::LetRec { var, rhs, body, .. } => {
                return self.under([*var], |types| {
                    types.effects(rhs, out);
                    types.effects(body, out);
                });
            }
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                let vars: Vec<_> = bindings.iter().map(|(var, _)| *var).collect();
                return self.under(vars, |types| {
                    bindings.iter().for_each(|(_, rhs)| types.effects(rhs, out));
                    types.effects(body, out);
                });
            }
            CoreExpr::Case { scrutinee, alts, .. } => {
                self.effects(scrutinee, out);
                for alt in alts {
                    self.under(pattern_binders(&alt.pat), |types| {
                        alt.guard.iter().for_each(|guard| types.effects(guard, out));
                        types.effects(&alt.rhs, out);
                    });
                }
                return;
            }
            _ => {}
        }
        expr.children().into_iter().for_each(|child| self.effects(child, out));
    }

    /// The effects of calling `func`, if its type says.
    fn row_of(&mut self, func: &CoreExpr) -> Option<CoreEffectRow> {
        let ty = self.type_of(func);
        match self.reduced(ty) {
            CoreType::Function(_, row, _) => Some(row),
            _ => None,
        }
    }

    fn reduced(&self, ty: TypeId) -> CoreType {
        match self.types.get(ty) {
            CoreType::Assoc(class, name, args) => {
                self.assocs.reduce(*class, *name, args).unwrap_or(CoreType::UNKNOWN)
            }
            ty => ty.clone(),
        }
    }

    fn performed(&mut self, effect: Identifier, operation: Identifier, tys: &[CoreType]) -> TypeId {
        let signature = self.operations.get(&(effect, operation));
        match signature.map(|signature| instantiate(signature, tys)) {
            Some(CoreType::Function(_, _, result)) => self.types.intern(*result),
            _ => TypeId::UNKNOWN,
        }
    }

    fn field(&mut self, object: TypeId, index: usize) -> TypeId {
        let field = match self.reduced(object) {
            CoreType::Tuple(elems) => elems.into_iter().nth(index),
            dict @ CoreType::Dict(..) => {
                self.dicts.fields_at(&dict).and_then(|fields| fields.into_iter().nth(index))
            }
            _ => None,
        };
        field.map_or(TypeId::UNKNOWN, |ty| self.types.intern(ty))
    }

    /// The type of a primitive's result, for one lowering writes itself. The
    /// others come with the type recorded for them.
    fn primitive(&mut self, op: CorePrimOp, args: &[CoreExpr]) -> TypeId {
        let ty = match Signature::of(op) {
            Some(
                Signature::Fixed { result, .. }
                | Signature::Any { result }
                | Signature::Same { result: Some(result) },
            ) => result,
            Some(Signature::Same { result: None }) => {
                let known = args.iter().map(|arg| self.type_of(arg));
                let known = known.into_iter().find(|ty| *ty != TypeId::UNKNOWN);
                return known.unwrap_or(TypeId::UNKNOWN);
            }
            Some(Signature::Tuple) => {
                let elems = args.iter().map(|arg| self.type_of(arg)).collect::<Vec<_>>();
                CoreType::Tuple(elems.into_iter().map(|ty| self.types.get(ty).clone()).collect())
            }
            Some(Signature::Index) => {
                let collection = args.first().map_or(TypeId::UNKNOWN, |arg| self.type_of(arg));
                let elem = match self.reduced(collection) {
                    CoreType::Array(elem) | CoreType::List(elem) | CoreType::Map(_, elem) => elem,
                    _ => Box::new(CoreType::UNKNOWN),
                };
                CoreType::Option(elem)
            }
            None => return TypeId::UNKNOWN,
        };
        self.types.intern(ty)
    }
}

/// The row of a function Core doesn't know the type of.
pub fn unknown_row() -> CoreEffectRow {
    CoreEffectRow::new([], Some(TypeVarId::MAX))
}

/// The parameters and effects of `op`, called with arguments of the types
/// `args` and returning a `result`, or `None` when it has no declaration that
/// takes as many. A type variable the result doesn't say stands for any type,
/// and a row variable for what the arguments do.
pub fn declared_primitive<'t>(
    primitives: &Primitives,
    op: CorePrimOp,
    result: &CoreType,
    args: impl ExactSizeIterator<Item = Option<&'t CoreType>>,
) -> Option<(Vec<CoreType>, CoreEffectRow)> {
    let (vars, body) = match primitives.get(&op)?.as_ref()? {
        CoreType::Forall(vars, body) => (vars.as_slice(), body.as_ref()),
        body => (&[][..], body),
    };
    let CoreType::Function(params, row, returned) = body else {
        return None;
    };
    if params.len() != args.len() {
        return None;
    }
    if vars.is_empty() {
        return Some((params.clone(), row.clone()));
    }
    let mut tys = HashMap::new();
    returned.match_instance(result, &vars.iter().map(|(var, _)| *var).collect(), &mut tys);
    let rows = vars.iter().filter(|(_, kind)| *kind == Kind::Effect).map(|(var, _)| *var).collect();
    for (param, arg) in params.iter().zip(args) {
        if let Some(arg) = arg {
            param.match_instance(arg, &rows, &mut tys);
        }
    }
    for (var, _) in vars {
        tys.entry(*var).or_insert(CoreType::UNKNOWN);
    }
    let params = params.iter().map(|param| param.substitute(&tys)).collect();
    Some((params, row.substitute(&tys)))
}

/// `polymorphic` at the types `tys`.
pub fn instantiate(polymorphic: &CoreType, tys: &[CoreType]) -> CoreType {
    match polymorphic {
        CoreType::Forall(vars, body) if vars.len() == tys.len() => {
            let args = vars.iter().map(|(var, _)| *var).zip(tys.iter().cloned()).collect();
            body.substitute(&args)
        }
        CoreType::Forall(..) => CoreType::UNKNOWN,
        ty => ty.clone(),
    }
}

pub fn lit_type(lit: &CoreLit) -> CoreType {
    match lit {
        CoreLit::Int(_) => CoreType::Int,
        CoreLit::Float(_) => CoreType::Float,
        CoreLit::Bool(_) => CoreType::Bool,
        CoreLit::String(_) => CoreType::String,
        CoreLit::Unit => CoreType::Unit,
    }
}

/// The variables `pat` binds.
pub fn pattern_binders(pat: &CorePat) -> Vec<CoreBinder> {
    match pat {
        CorePat::Var(binder) => vec![*binder],
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            fields.iter().flat_map(pattern_binders).collect()
        }
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => Vec::new(),
    }
}

/// The variables a handler's clause binds.
pub fn clause_binders(handler: &CoreHandler) -> Vec<CoreBinder> {
    handler.params.iter().copied().chain([handler.resume]).chain(handler.state).collect()
}
