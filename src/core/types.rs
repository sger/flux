//! The type language of Core (proposal 0213).
//!
//! Every type inference can give a value has a `CoreType`: a type constructor
//! applied to arguments it isn't saturated by, or a type variable applied to
//! arguments, is an [`CoreType::App`]. A function type carries its effect row,
//! and a `Forall` gives each quantified variable its kind.

use std::collections::{BTreeMap, BTreeSet, HashMap, hash_map::Entry};

use super::FluxRep;
use crate::{
    ast::type_infer::expand_type_effect_aliases,
    syntax::{Identifier, data_variant::DataVariant, effect_expr::EffectExpr, interner::Interner},
    types::{
        TypeVarId,
        assoc_type::normalize_associated_types,
        class_env::{ClassDef, ClassEnv, method_infer_type},
        class_id::ClassId,
        infer_effect_row::InferEffectRow,
        infer_type::InferType,
        kind::Kind,
        scheme::Scheme,
        type_constructor::TypeConstructor,
        type_env::TypeEnv,
    },
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CoreType {
    Int,
    Float,
    Bool,
    String,
    Unit,
    Never,
    List(Box<CoreType>),
    Array(Box<CoreType>),
    Tuple(Vec<CoreType>),
    /// Parameters, the effects a call may perform, and the result.
    Function(Vec<CoreType>, CoreEffectRow, Box<CoreType>),
    Option(Box<CoreType>),
    Either(Box<CoreType>, Box<CoreType>),
    Map(Box<CoreType>, Box<CoreType>),
    Adt(Identifier, Vec<CoreType>),
    Var(TypeVarId),
    /// A type constructor with no arguments where it takes some, such as the
    /// `List` a `Functor<List>` instance is for.
    Con(TypeConstructor),
    /// A head applied to arguments: a type variable of an arrow kind, or a
    /// type constructor given a number of arguments it isn't saturated by.
    App(Box<CoreType>, Vec<CoreType>),
    /// Quantified variables with their kinds. It appears only where a scheme
    /// is quantified, such as a definition's type.
    Forall(Vec<(TypeVarId, Kind)>, Box<CoreType>),
    /// The dictionary of a class at the given arguments, whose fields
    /// [`DictTable`] gives.
    Dict(ClassId, Vec<CoreType>),
    /// A class's associated type at arguments that don't select an instance
    /// yet, as `Element<c>` is where `c` is a function's own type parameter.
    /// Its value may be of any type, as a type variable's may.
    Assoc(ClassId, Identifier, Vec<CoreType>),
    /// An effect row, as the argument for a variable of kind `Effect`. No
    /// value has it.
    Row(CoreEffectRow),
}

/// The effects a function may perform: a set of labels, and a tail variable
/// of kind `Effect` when the row is open. The labels are sorted and have no
/// duplicates, so two equal rows are equal values.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct CoreEffectRow {
    labels: Vec<Identifier>,
    tail: Option<TypeVarId>,
}

impl CoreEffectRow {
    /// The closed row with no labels: a call performs no effect.
    pub fn pure() -> Self {
        Self::default()
    }

    pub fn new(labels: impl IntoIterator<Item = Identifier>, tail: Option<TypeVarId>) -> Self {
        // Ordered by symbol number, which is fixed within one compilation.
        let labels: BTreeMap<u32, Identifier> =
            labels.into_iter().map(|label| (label.as_u32(), label)).collect();
        Self { labels: labels.into_values().collect(), tail }
    }

    pub fn from_infer(row: &InferEffectRow) -> Self {
        Self::new(row.concrete().iter().copied(), row.tail())
    }

    pub fn labels(&self) -> &[Identifier] {
        &self.labels
    }

    pub fn tail(&self) -> Option<TypeVarId> {
        self.tail
    }

    /// This row with its tail replaced by what `subst` maps it to: another
    /// variable, or a row whose labels join this one's.
    pub fn substitute(&self, subst: &HashMap<TypeVarId, CoreType>) -> Self {
        match self.tail.and_then(|tail| subst.get(&tail)) {
            Some(CoreType::Var(renamed)) => {
                Self { labels: self.labels.clone(), tail: Some(*renamed) }
            }
            Some(CoreType::Row(rest)) => {
                Self::new(self.labels.iter().chain(&rest.labels).copied(), rest.tail)
            }
            _ => self.clone(),
        }
    }
}

impl CoreType {
    /// A type Core doesn't know: a variable nothing binds, so it stands for
    /// any type ([`TypeId::UNKNOWN`]).
    pub const UNKNOWN: Self = Self::Var(TypeVarId::MAX);

    /// The Core type of an inferred type.
    ///
    /// Its free variables stay free: only [`Self::from_scheme`] quantifies.
    pub fn from_infer(ty: &InferType) -> Self {
        match ty {
            InferType::Assoc(class, name, args) => {
                CoreType::Assoc(*class, *name, Self::all_from_infer(args))
            }
            InferType::Var(var) => CoreType::Var(*var),
            InferType::Con(tc) => match tc {
                TypeConstructor::Int => CoreType::Int,
                TypeConstructor::Float => CoreType::Float,
                TypeConstructor::Bool => CoreType::Bool,
                TypeConstructor::String => CoreType::String,
                TypeConstructor::Unit => CoreType::Unit,
                TypeConstructor::Never => CoreType::Never,
                TypeConstructor::List
                | TypeConstructor::Array
                | TypeConstructor::Option
                | TypeConstructor::Either
                | TypeConstructor::Map => CoreType::Con(tc.clone()),
                TypeConstructor::Adt(sym) => CoreType::Adt(*sym, Vec::new()),
            },
            InferType::App(tc, args) => {
                CoreType::apply(CoreType::Con(tc.clone()), Self::all_from_infer(args))
            }
            InferType::Fun(params, ret, effects) => CoreType::Function(
                Self::all_from_infer(params),
                CoreEffectRow::from_infer(effects),
                Box::new(Self::from_infer(ret)),
            ),
            InferType::Tuple(elems) => CoreType::Tuple(Self::all_from_infer(elems)),
            InferType::HktApp(head, args) => {
                CoreType::App(Box::new(Self::from_infer(head)), Self::all_from_infer(args))
            }
        }
    }

    fn all_from_infer(tys: &[InferType]) -> Vec<Self> {
        tys.iter().map(Self::from_infer).collect()
    }

    /// The Core type of `scheme`: its body under a `Forall` of its
    /// variables, each with the kind its uses give it.
    pub fn from_scheme(scheme: &Scheme) -> Self {
        Self::quantified(&scheme.forall, Self::from_infer(&scheme.infer_type))
    }

    /// `body` under a `Forall` of those of `vars` it mentions, each with the
    /// kind its uses give it: the head of an application of n arguments has
    /// an arrow kind of n, a row's tail is `Effect`, and anything else is
    /// `Type`. `body` itself when it mentions none.
    pub fn quantified(vars: &[TypeVarId], body: CoreType) -> Self {
        let mut kinds = BTreeMap::new();
        body.collect_kinds(&mut kinds);
        let bound: Vec<_> =
            vars.iter().filter_map(|var| Some((*var, kinds.remove(var)?))).collect();
        if bound.is_empty() { body } else { CoreType::Forall(bound, Box::new(body)) }
    }

    /// `head` applied to `args`, in the head's saturated shape where it has
    /// one: `List` applied to `Int` is `List<Int>`, and an application of an
    /// application is one application.
    pub fn apply(head: CoreType, mut args: Vec<CoreType>) -> CoreType {
        match head {
            CoreType::Con(TypeConstructor::Adt(adt)) => CoreType::Adt(adt, args),
            CoreType::Adt(adt, mut prior) => {
                prior.append(&mut args);
                CoreType::Adt(adt, prior)
            }
            head if args.is_empty() => head,
            CoreType::App(inner, mut prior) => {
                prior.append(&mut args);
                CoreType::apply(*inner, prior)
            }
            CoreType::Con(tc) => match (&tc, args.len()) {
                (TypeConstructor::List, 1) => CoreType::List(Box::new(args.remove(0))),
                (TypeConstructor::Array, 1) => CoreType::Array(Box::new(args.remove(0))),
                (TypeConstructor::Option, 1) => CoreType::Option(Box::new(args.remove(0))),
                (TypeConstructor::Either, 2) => {
                    let right = args.remove(1);
                    CoreType::Either(Box::new(args.remove(0)), Box::new(right))
                }
                (TypeConstructor::Map, 2) => {
                    let value = args.remove(1);
                    CoreType::Map(Box::new(args.remove(0)), Box::new(value))
                }
                _ => CoreType::App(Box::new(CoreType::Con(tc)), args),
            },
            head => CoreType::App(Box::new(head), args),
        }
    }

    /// This type with each variable `subst` maps replaced by its image, all
    /// at once. A `Forall` that binds a variable free in an image renames its
    /// own first, so the image's variable isn't captured.
    pub fn substitute(&self, subst: &HashMap<TypeVarId, CoreType>) -> CoreType {
        if subst.is_empty() {
            return self.clone();
        }
        let all = |tys: &[CoreType]| tys.iter().map(|ty| ty.substitute(subst)).collect();
        let one = |ty: &CoreType| Box::new(ty.substitute(subst));
        match self {
            CoreType::Var(var) => subst.get(var).cloned().unwrap_or(CoreType::Var(*var)),
            CoreType::App(head, args) => CoreType::apply(head.substitute(subst), all(args)),
            CoreType::Forall(bound, body) => {
                let mut inner = subst.clone();
                for (var, _) in bound {
                    inner.remove(var);
                }
                let captured: BTreeSet<TypeVarId> =
                    inner.values().flat_map(CoreType::free_type_vars).collect();
                let mut fresh = body
                    .free_type_vars()
                    .into_iter()
                    .chain(captured.iter().copied())
                    .chain(bound.iter().map(|(var, _)| *var))
                    // `UNKNOWN` is the last variable, with none after it.
                    .filter(|var| *var != TypeVarId::MAX)
                    .max()
                    .map_or(0, |max| max + 1);
                let mut bound = bound.clone();
                for (var, _) in &mut bound {
                    if captured.contains(var) {
                        inner.insert(*var, CoreType::Var(fresh));
                        *var = fresh;
                        fresh += 1;
                    }
                }
                CoreType::Forall(bound, Box::new(body.substitute(&inner)))
            }
            CoreType::Function(params, row, ret) => {
                CoreType::Function(all(params), row.substitute(subst), one(ret))
            }
            CoreType::Row(row) => CoreType::Row(row.substitute(subst)),
            CoreType::List(elem) => CoreType::List(one(elem)),
            CoreType::Array(elem) => CoreType::Array(one(elem)),
            CoreType::Option(elem) => CoreType::Option(one(elem)),
            CoreType::Either(left, right) => CoreType::Either(one(left), one(right)),
            CoreType::Map(key, value) => CoreType::Map(one(key), one(value)),
            CoreType::Tuple(elems) => CoreType::Tuple(all(elems)),
            CoreType::Adt(adt, args) => CoreType::Adt(*adt, all(args)),
            CoreType::Dict(class, args) => CoreType::Dict(*class, all(args)),
            CoreType::Assoc(class, name, args) => CoreType::Assoc(*class, *name, all(args)),
            CoreType::Int
            | CoreType::Float
            | CoreType::Bool
            | CoreType::String
            | CoreType::Unit
            | CoreType::Never
            | CoreType::Con(_) => self.clone(),
        }
    }

    /// The head and arguments of an application, saturated or not: `Int` is
    /// what `List` is applied to in `List<Int>`. `None` for any other type.
    pub(super) fn as_application(&self) -> Option<(CoreType, Vec<&CoreType>)> {
        Some(match self {
            CoreType::List(elem) => (CoreType::Con(TypeConstructor::List), vec![elem]),
            CoreType::Array(elem) => (CoreType::Con(TypeConstructor::Array), vec![elem]),
            CoreType::Option(elem) => (CoreType::Con(TypeConstructor::Option), vec![elem]),
            CoreType::Either(left, right) => {
                (CoreType::Con(TypeConstructor::Either), vec![left, right])
            }
            CoreType::Map(key, value) => (CoreType::Con(TypeConstructor::Map), vec![key, value]),
            CoreType::Adt(adt, args) => (CoreType::Adt(*adt, Vec::new()), args.iter().collect()),
            CoreType::App(head, args) => (head.as_ref().clone(), args.iter().collect()),
            _ => return None,
        })
    }

    /// Whether `instance` is this type with each variable in `vars` replaced
    /// by some type or row, which `found` collects.
    ///
    /// It keeps going after a part that doesn't match, so a caller that only
    /// wants the arguments gets those the other parts give.
    pub fn match_instance(
        &self,
        instance: &CoreType,
        vars: &BTreeSet<TypeVarId>,
        found: &mut HashMap<TypeVarId, CoreType>,
    ) -> bool {
        let all = |patterns: &[CoreType], instances: &[CoreType], found: &mut HashMap<_, _>| {
            patterns.len() == instances.len()
                && patterns
                    .iter()
                    .zip(instances)
                    .fold(true, |ok, (p, i)| p.match_instance(i, vars, found) && ok)
        };
        match (self, instance) {
            (CoreType::Var(var), _) if vars.contains(var) => match found.entry(*var) {
                Entry::Vacant(entry) => {
                    entry.insert(instance.clone());
                    true
                }
                Entry::Occupied(entry) => entry.get() == instance,
            },
            (CoreType::App(head, args), _) if matches!(head.as_ref(), CoreType::Var(var) if vars.contains(var)) =>
            {
                // `f<a>` matches `Either<String, Int>` at `f = Either<String>`.
                let Some((instance_head, instance_args)) = instance.as_application() else {
                    return false;
                };
                let Some(own) = instance_args.len().checked_sub(args.len()) else {
                    return false;
                };
                let (applied, rest) = instance_args.split_at(own);
                let applied = applied.iter().map(|&arg| arg.clone()).collect();
                let head_ok =
                    head.match_instance(&CoreType::apply(instance_head, applied), vars, found);
                args.iter()
                    .zip(rest)
                    .fold(head_ok, |ok, (arg, rest)| arg.match_instance(rest, vars, found) && ok)
            }
            (CoreType::Function(params, row, ret), CoreType::Function(others, other, result)) => {
                if let Some(tail) = row.tail.filter(|tail| vars.contains(tail)) {
                    let rest = other.labels.iter().filter(|label| !row.labels.contains(label));
                    let rest = CoreEffectRow::new(rest.copied(), other.tail);
                    found.entry(tail).or_insert(CoreType::Row(rest));
                }
                let params_ok = all(params, others, found);
                ret.match_instance(result, vars, found) && params_ok
            }
            (CoreType::List(a), CoreType::List(b))
            | (CoreType::Array(a), CoreType::Array(b))
            | (CoreType::Option(a), CoreType::Option(b)) => a.match_instance(b, vars, found),
            (CoreType::Either(a, b), CoreType::Either(c, d))
            | (CoreType::Map(a, b), CoreType::Map(c, d)) => {
                let first = a.match_instance(c, vars, found);
                b.match_instance(d, vars, found) && first
            }
            (CoreType::Tuple(a), CoreType::Tuple(b)) => all(a, b, found),
            (CoreType::Adt(a, args), CoreType::Adt(b, others)) if a == b => {
                all(args, others, found)
            }
            (CoreType::Dict(a, args), CoreType::Dict(b, others)) if a == b => {
                all(args, others, found)
            }
            (CoreType::App(a, args), CoreType::App(b, others)) => {
                let head = a.match_instance(b, vars, found);
                all(args, others, found) && head
            }
            (CoreType::Assoc(a, name, args), CoreType::Assoc(b, other, others))
                if a == b && name == other =>
            {
                all(args, others, found)
            }
            _ => self == instance,
        }
    }

    /// The parameters and result of a function type, under any `Forall`.
    pub fn peel_function(&self) -> Option<(&[CoreType], &CoreType)> {
        match self {
            CoreType::Function(params, _, ret) => Some((params.as_slice(), ret.as_ref())),
            CoreType::Forall(_, body) => body.peel_function(),
            _ => None,
        }
    }

    /// Whether calling this function performs fewer effects by name than
    /// calling `other`.
    pub fn lists_fewer_effects(&self, other: &CoreType) -> bool {
        match (self, other) {
            (CoreType::Forall(_, a), _) => a.lists_fewer_effects(other),
            (_, CoreType::Forall(_, b)) => self.lists_fewer_effects(b),
            (CoreType::Function(_, a, _), CoreType::Function(_, b, _)) => {
                a.labels.len() < b.labels.len()
            }
            _ => false,
        }
    }

    /// The type variables free in this type, row tails included.
    pub fn free_type_vars(&self) -> BTreeSet<TypeVarId> {
        let mut kinds = BTreeMap::new();
        self.collect_kinds(&mut kinds);
        kinds.into_keys().collect()
    }

    /// Each type variable free in this type, with the kind its uses give it.
    fn collect_kinds(&self, out: &mut BTreeMap<TypeVarId, Kind>) {
        match self {
            CoreType::Var(var) => {
                out.entry(*var).or_insert(Kind::Type);
            }
            CoreType::App(head, args) => {
                if let CoreType::Var(var) = head.as_ref() {
                    let kind = (0..args.len()).fold(Kind::Type, |result, _| {
                        Kind::Arrow(Box::new(Kind::Type), Box::new(result))
                    });
                    out.insert(*var, kind);
                } else {
                    head.collect_kinds(out);
                }
                args.iter().for_each(|arg| arg.collect_kinds(out));
            }
            CoreType::Forall(bound, body) => {
                let mut nested = BTreeMap::new();
                body.collect_kinds(&mut nested);
                for (var, kind) in nested {
                    if !bound.iter().any(|(bound, _)| *bound == var) {
                        out.entry(var).or_insert(kind);
                    }
                }
            }
            CoreType::List(elem) | CoreType::Array(elem) | CoreType::Option(elem) => {
                elem.collect_kinds(out)
            }
            CoreType::Either(left, right) | CoreType::Map(left, right) => {
                left.collect_kinds(out);
                right.collect_kinds(out);
            }
            CoreType::Tuple(elems)
            | CoreType::Adt(_, elems)
            | CoreType::Dict(_, elems)
            | CoreType::Assoc(_, _, elems) => elems.iter().for_each(|elem| elem.collect_kinds(out)),
            CoreType::Function(params, row, ret) => {
                params.iter().for_each(|param| param.collect_kinds(out));
                if let Some(tail) = row.tail {
                    out.insert(tail, Kind::Effect);
                }
                ret.collect_kinds(out);
            }
            CoreType::Row(row) => {
                if let Some(tail) = row.tail {
                    out.insert(tail, Kind::Effect);
                }
            }
            CoreType::Int
            | CoreType::Float
            | CoreType::Bool
            | CoreType::String
            | CoreType::Unit
            | CoreType::Never
            | CoreType::Con(_) => {}
        }
    }
}

/// A type in a program's [`TypeTable`]. Two ids are equal exactly when their
/// types are, so a binder can carry one and stay `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypeId(u32);

impl TypeId {
    /// [`CoreType::UNKNOWN`], in every table. A pass that has no table can
    /// give an expression this type.
    pub const UNKNOWN: Self = Self(u32::MAX);
}

/// The types of one program, each stored once (proposal 0213, task 1.1), as
/// the debug-information builder stores its types.
#[derive(Debug, Clone, Default)]
pub struct TypeTable {
    types: Vec<CoreType>,
    ids: HashMap<CoreType, TypeId>,
    /// How many variables [`Self::fresh_var`] has given.
    fresh_vars: TypeVarId,
}

impl TypeTable {
    /// The id of `ty`, adding it if the table doesn't have it yet.
    pub fn intern(&mut self, ty: CoreType) -> TypeId {
        if ty == CoreType::UNKNOWN {
            return TypeId::UNKNOWN;
        }
        if let Some(&id) = self.ids.get(&ty) {
            return id;
        }
        let id = TypeId(u32::try_from(self.types.len()).expect("fewer than 2^32 types"));
        self.types.push(ty.clone());
        self.ids.insert(ty, id);
        id
    }

    /// The type `id` stands for. `id` must come from this table.
    pub fn get(&self, id: TypeId) -> &CoreType {
        if id == TypeId::UNKNOWN {
            return &CoreType::UNKNOWN;
        }
        &self.types[id.0 as usize]
    }

    /// A type variable nothing in the program names. A pass's are numbered
    /// from the middle of the range, which inference counts up to from 0.
    pub fn fresh_var(&mut self) -> TypeVarId {
        self.fresh_vars += 1;
        TypeVarId::MAX / 2 + self.fresh_vars
    }

    pub fn len(&self) -> usize {
        self.types.len()
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }
}

/// A constructor's type: the parameters of the data type it builds, and its
/// fields' types over them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CtorType {
    pub params: Vec<TypeVarId>,
    pub fields: Vec<CoreType>,
}

impl CtorType {
    /// Its fields' types in the data type at `args`: at `Pair<Int, String>`,
    /// `Pair(a, b)`'s fields are an Int and a String. `None` when `args` has
    /// the wrong length.
    pub fn fields_at(&self, args: &[CoreType]) -> Option<Vec<CoreType>> {
        if args.len() != self.params.len() {
            return None;
        }
        let subst = self.params.iter().copied().zip(args.iter().cloned()).collect();
        Some(self.fields.iter().map(|field| field.substitute(&subst)).collect())
    }
}

/// The type of each constructor a program can name (proposal 0213, task 1.6).
#[derive(Debug, Clone, Default)]
pub struct CtorTable {
    /// By data type and constructor, since two types may each have an `Ok`.
    /// `None` where two declarations disagree, which only a dump sees: it
    /// merges a program's modules, and types of one name become one type.
    ctors: HashMap<(Identifier, Identifier), Option<CtorType>>,
}

impl CtorTable {
    /// Adds the constructors of `data adt<type_params> { variants }`, but not
    /// one with a field that doesn't convert.
    pub fn add_data(
        &mut self,
        adt: Identifier,
        type_params: &[Identifier],
        variants: &[DataVariant],
        interner: &Interner,
    ) {
        let params: Vec<TypeVarId> = (0..type_params.len())
            .map(|i| TypeVarId::try_from(i).expect("fewer than 2^32 type parameters"))
            .collect();
        let vars = type_params.iter().copied().zip(params.iter().copied()).collect();
        for variant in variants {
            let fields: Option<Vec<_>> = variant
                .fields
                .iter()
                .map(|field| TypeEnv::infer_type_from_type_expr(field, &vars, interner))
                .map(|field| field.as_ref().map(CoreType::from_infer))
                .collect();
            let Some(fields) = fields else {
                continue;
            };
            let ctor = Some(CtorType { params: params.clone(), fields });
            match self.ctors.entry((adt, variant.name)) {
                Entry::Vacant(entry) => {
                    entry.insert(ctor);
                }
                Entry::Occupied(mut entry) if *entry.get() != ctor => {
                    entry.insert(None);
                }
                Entry::Occupied(_) => {}
            }
        }
    }

    /// Adds `other`'s constructors, but keeps this table's own type for a
    /// pair both have, as a declaration shadows an imported one.
    pub fn add_missing(&mut self, other: CtorTable) {
        for (key, ctor) in other.ctors {
            self.ctors.entry(key).or_insert(ctor);
        }
    }

    pub fn get(&self, adt: Identifier, ctor: Identifier) -> Option<&CtorType> {
        self.ctors.get(&(adt, ctor))?.as_ref()
    }

    /// Whether two declarations disagree on `ctor`'s fields in the data type
    /// `ty` is an instance of.
    pub fn is_ambiguous(&self, ctor: Identifier, ty: &CoreType) -> bool {
        matches!(ty, CoreType::Adt(adt, _) if self.ctors.get(&(*adt, ctor)) == Some(&None))
    }

    /// The types of `ctor`'s fields in a value of type `ty`, or `None` when
    /// `ty` isn't an instance of a data type with such a constructor.
    pub fn fields_at(&self, ctor: Identifier, ty: &CoreType) -> Option<Vec<CoreType>> {
        match ty {
            CoreType::Adt(adt, args) => self.get(*adt, ctor)?.fields_at(args),
            _ => None,
        }
    }
}

/// A class's dictionary type: what [`CoreType::Dict`] stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictType {
    /// The class's parameters, with the kinds its methods use them at.
    pub params: Vec<(TypeVarId, Kind)>,
    /// One per slot of [`ClassEnv::dictionary_layout`]: each direct
    /// superclass's dictionary, then each method, `Forall` where the method
    /// is polymorphic beyond the class's parameters.
    pub fields: Vec<CoreType>,
}

impl DictType {
    /// Its fields' types in the dictionary at `args`, as `Eq<Int>`'s `eq` is
    /// `(Int, Int) -> Bool`. `None` when `args` has the wrong length.
    pub fn fields_at(&self, args: &[CoreType]) -> Option<Vec<CoreType>> {
        if args.len() != self.params.len() {
            return None;
        }
        let subst = self.params.iter().map(|(var, _)| *var).zip(args.iter().cloned()).collect();
        Some(self.fields.iter().map(|field| field.substitute(&subst)).collect())
    }
}

/// The dictionary type of each class (proposal 0213, task 1.6).
#[derive(Debug, Clone, Default)]
pub struct DictTable {
    dicts: HashMap<ClassId, DictType>,
}

impl DictTable {
    /// The dictionary type of each class in `env` whose signatures convert.
    /// `aliases` are the effect aliases those signatures may be written with.
    pub fn from_class_env(
        env: &ClassEnv,
        aliases: &HashMap<Identifier, EffectExpr>,
        interner: &Interner,
    ) -> Self {
        let dicts = env
            .classes
            .iter()
            .filter_map(|(&id, class)| Some((id, Self::dict_type(class, env, aliases, interner)?)))
            .collect();
        Self { dicts }
    }

    pub fn get(&self, class: ClassId) -> Option<&DictType> {
        self.dicts.get(&class)
    }

    /// The types of the fields of a dictionary of type `ty`, or `None` when
    /// `ty` isn't the type of one.
    pub fn fields_at(&self, ty: &CoreType) -> Option<Vec<CoreType>> {
        match ty {
            CoreType::Dict(class, args) => self.get(*class)?.fields_at(args),
            _ => None,
        }
    }

    /// Class parameter `i` is variable `i`, the numbering
    /// [`MethodSig::infer_type`](crate::types::class_env::MethodSig::infer_type)
    /// uses, so the variables past the class's are a method's own.
    fn dict_type(
        class: &ClassDef,
        env: &ClassEnv,
        aliases: &HashMap<Identifier, EffectExpr>,
        interner: &Interner,
    ) -> Option<DictType> {
        let params: Vec<TypeVarId> = (0..class.type_params.len())
            .map(|i| TypeVarId::try_from(i).ok())
            .collect::<Option<_>>()?;
        let vars = class.type_params.iter().copied().zip(params.iter().copied()).collect();
        let superclasses = class.superclass_class_ids.iter().zip(&class.superclasses).map(
            |(&superclass, constraint)| {
                let args = constraint
                    .type_args
                    .iter()
                    .map(|arg| {
                        TypeEnv::infer_type_from_type_expr(arg, &vars, interner)
                            .map(|ty| CoreType::from_infer(&ty))
                    })
                    .collect::<Option<_>>()?;
                Some(CoreType::Dict(superclass, args))
            },
        );
        let methods = class.methods.iter().map(|method| {
            let signature = match &method.infer_type {
                Some(signature) => signature.clone(),
                None => method_infer_type(
                    &class.type_params,
                    &method.type_params,
                    &method.param_types,
                    &method.return_type,
                    &method.effects,
                    interner,
                )?,
            };
            let signature = normalize_associated_types(&signature, env, interner);
            let signature = expand_type_effect_aliases(&signature, aliases);
            let signature = CoreType::from_infer(&signature);
            let own: Vec<_> = signature
                .free_type_vars()
                .into_iter()
                .filter(|var| !params.contains(var))
                .collect();
            Some(CoreType::quantified(&own, signature))
        });
        let fields: Vec<CoreType> = superclasses.chain(methods).collect::<Option<_>>()?;
        let mut kinds = BTreeMap::new();
        fields.iter().for_each(|field| field.collect_kinds(&mut kinds));
        let params =
            params.into_iter().map(|var| (var, kinds.remove(&var).unwrap_or(Kind::Type))).collect();
        Some(DictType { params, fields })
    }
}

/// The associated types each instance defines: `Element<List<a>> = a`, which
/// says what `Element<c>` is once `c` is a list.
///
/// Inference reduces these with the class environment
/// ([`crate::types::assoc_type`]). Core has the equations themselves, since
/// giving a function its type arguments can make one apply.
#[derive(Debug, Clone, Default)]
pub struct AssocTable {
    equations: HashMap<(ClassId, Identifier), Vec<AssocEquation>>,
}

#[derive(Debug, Clone)]
struct AssocEquation {
    /// The variables of the instance's head, which its body may name.
    vars: BTreeSet<TypeVarId>,
    head: Vec<CoreType>,
    body: CoreType,
}

/// How many equations reducing one type may use. Two instances could define
/// types that reduce to each other, as in [`crate::types::assoc_type`].
const REDUCTION_FUEL: usize = 64;

impl AssocTable {
    pub fn from_class_env(env: &ClassEnv, interner: &Interner) -> Self {
        let mut equations: HashMap<_, Vec<_>> = HashMap::new();
        for instance in &env.instances {
            for equation in &instance.associated_types {
                let mut names = Vec::new();
                for head in &equation.head {
                    ClassEnv::collect_type_vars(head, interner, &mut names);
                }
                let vars: HashMap<_, _> = names.into_iter().zip(0..).collect();
                let convert = |ty| {
                    let ty = TypeEnv::infer_type_from_type_expr(ty, &vars, interner)?;
                    let ty = normalize_associated_types(&ty, env, interner);
                    Some(CoreType::from_infer(&ty))
                };
                let head = equation.head.iter().map(convert).collect::<Option<_>>();
                if let (Some(head), Some(body)) = (head, convert(&equation.body)) {
                    let vars = vars.into_values().collect();
                    equations
                        .entry((instance.class_id, equation.name))
                        .or_default()
                        .push(AssocEquation { vars, head, body });
                }
            }
        }
        Self { equations }
    }

    /// What `class`'s associated type `name` is at `args`, or `None` when
    /// they select no instance.
    pub fn reduce(&self, class: ClassId, name: Identifier, args: &[CoreType]) -> Option<CoreType> {
        self.reduce_within(class, name, args, REDUCTION_FUEL)
    }

    fn reduce_within(
        &self,
        class: ClassId,
        name: Identifier,
        args: &[CoreType],
        fuel: usize,
    ) -> Option<CoreType> {
        let fuel = fuel.checked_sub(1)?;
        // An argument may itself be an associated type: `Element<Key<c>>`.
        let args: Vec<_> = args.iter().map(|arg| self.reduced(arg, fuel)).collect();
        self.equations.get(&(class, name))?.iter().find_map(|equation| {
            let mut found = HashMap::new();
            let matches = equation.head.len() == args.len()
                && equation
                    .head
                    .iter()
                    .zip(&args)
                    .all(|(head, arg)| head.match_instance(arg, &equation.vars, &mut found));
            matches.then(|| self.reduced(&equation.body.substitute(&found), fuel))
        })
    }

    /// `ty`, or what it reduces to when it is an associated type that an
    /// instance defines.
    fn reduced(&self, ty: &CoreType, fuel: usize) -> CoreType {
        match ty {
            CoreType::Assoc(class, name, args) => {
                self.reduce_within(*class, *name, args, fuel).unwrap_or_else(|| ty.clone())
            }
            _ => ty.clone(),
        }
    }
}

/// How [`TypeComparison`] compares the effect rows of the types it is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rows {
    Ignored,
    Equal,
    /// The left row's effects are among the right one's.
    Within,
    /// The right row's effects are among the left one's.
    Around,
}

/// Which of the two types being compared a row is in.
#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
}

/// Compares types as the typed lint does (proposal 0213): exactly, up to the
/// names of `Forall`'s variables, since unification only ever makes two types
/// equal. There are two exceptions:
///
/// - an effect row is a limit, so [`Self::fits`] accepts a function that does
///   less than is expected, and [`Self::same`] doesn't look at rows;
/// - a variable that isn't rigid is one inference left unsolved, such as the
///   element of an empty list nobody uses. It stands for any type or row.
pub struct TypeComparison<'a> {
    assocs: &'a AssocTable,
    rows: Rows,
    /// `Panic`, which any function may do without its row saying so.
    pub unlisted: Option<Identifier>,
    /// The variables that stand for a type of their own: those a `TyLam`
    /// around the code binds.
    is_rigid: &'a dyn Fn(TypeVarId) -> bool,
    /// The variables of the `Forall`s being compared, paired as they are met,
    /// since two `Forall`s may list the same variables in another order.
    pairs: Vec<(TypeVarId, TypeVarId)>,
    left: Vec<TypeVarId>,
    right: Vec<TypeVarId>,
    /// Whether an unsolved variable was matched against another type.
    pub used_unsolved: bool,
}

impl<'a> TypeComparison<'a> {
    pub fn new(assocs: &'a AssocTable, is_rigid: &'a dyn Fn(TypeVarId) -> bool) -> Self {
        Self {
            assocs,
            rows: Rows::Ignored,
            unlisted: None,
            is_rigid,
            pairs: Vec::new(),
            left: Vec::new(),
            right: Vec::new(),
            used_unsolved: false,
        }
    }

    /// Whether `a` and `b` are one type, whatever effects their functions have.
    pub fn same(&mut self, a: &CoreType, b: &CoreType) -> bool {
        self.compare_with(Rows::Ignored, |this| this.compare(a, b))
    }

    /// Whether a value of type `found` can be used as an `expected`: they are
    /// one type, and its functions do no more than is allowed there.
    pub fn fits(&mut self, found: &CoreType, expected: &CoreType) -> bool {
        self.compare_with(Rows::Within, |this| this.compare(found, expected))
    }

    fn compare_with<R>(&mut self, rows: Rows, compare: impl FnOnce(&mut Self) -> R) -> R {
        let outer = std::mem::replace(&mut self.rows, rows);
        let result = compare(self);
        self.rows = outer;
        result
    }

    /// Compares what a function takes: one that may be given more than is
    /// expected can stand in for one that is given less.
    fn all_taken(&mut self, a: &[CoreType], b: &[CoreType]) -> bool {
        let rows = match self.rows {
            Rows::Within => Rows::Around,
            Rows::Around => Rows::Within,
            rows => rows,
        };
        self.compare_with(rows, |this| this.all_same(a, b))
    }

    /// Compares the arguments of a data type or a class, which can use them as
    /// a parameter or as a result.
    fn all_equal(&mut self, a: &[CoreType], b: &[CoreType]) -> bool {
        let rows = if self.rows == Rows::Ignored { Rows::Ignored } else { Rows::Equal };
        self.compare_with(rows, |this| this.all_same(a, b))
    }

    fn compare(&mut self, a: &CoreType, b: &CoreType) -> bool {
        match (a, b) {
            (CoreType::Var(a), CoreType::Var(b)) if a == b && !self.is_bound(*a, *b) => true,
            (CoreType::Var(a), CoreType::Var(b)) if self.is_bound(*a, *b) => {
                self.same_bound(*a, *b)
            }
            (CoreType::Var(var), _) if self.is_unsolved(*var, &self.left) => self.unsolved(),
            (_, CoreType::Var(var)) if self.is_unsolved(*var, &self.right) => self.unsolved(),
            (CoreType::Assoc(class, name, args), other) => {
                if let Some(reduced) = self.assocs.reduce(*class, *name, args) {
                    return self.compare(&reduced, other);
                }
                match other {
                    CoreType::Assoc(class_b, name_b, args_b) => {
                        if let Some(reduced) = self.assocs.reduce(*class_b, *name_b, args_b) {
                            return self.compare(a, &reduced);
                        }
                        (class == class_b && name == name_b && self.all_equal(args, args_b))
                            || self.is_stuck(args)
                            || self.is_stuck(args_b)
                    }
                    _ => self.is_stuck(args),
                }
            }
            (_, CoreType::Assoc(class, name, args)) => {
                match self.assocs.reduce(*class, *name, args) {
                    Some(reduced) => self.compare(a, &reduced),
                    None => self.is_stuck(args),
                }
            }
            (CoreType::App(head_a, _), CoreType::App(head_b, _))
                if !self.has_unsolved_head(head_a) && !self.has_unsolved_head(head_b) =>
            {
                let (CoreType::App(_, args_a), CoreType::App(_, args_b)) = (a, b) else {
                    unreachable!("both are applications");
                };
                self.compare(head_a, head_b) && self.all_equal(args_a, args_b)
            }
            (CoreType::App(head, _), _) | (_, CoreType::App(head, _)) => {
                self.has_unsolved_head(head) && self.unsolved()
            }
            (CoreType::Forall(vars_a, a), CoreType::Forall(vars_b, b)) => {
                let depths = (self.pairs.len(), self.left.len(), self.right.len());
                self.left.extend(vars_a.iter().map(|(var, _)| *var));
                self.right.extend(vars_b.iter().map(|(var, _)| *var));
                let same = vars_a.len() == vars_b.len() && self.compare(a, b);
                self.pairs.truncate(depths.0);
                self.left.truncate(depths.1);
                self.right.truncate(depths.2);
                same
            }
            (
                CoreType::Function(params_a, row_a, ret_a),
                CoreType::Function(params_b, row_b, ret_b),
            ) => {
                self.all_taken(params_a, params_b)
                    && self.compare_rows(row_a, row_b)
                    && self.compare(ret_a, ret_b)
            }
            (CoreType::List(a), CoreType::List(b))
            | (CoreType::Array(a), CoreType::Array(b))
            | (CoreType::Option(a), CoreType::Option(b)) => self.compare(a, b),
            (CoreType::Either(a, b), CoreType::Either(c, d))
            | (CoreType::Map(a, b), CoreType::Map(c, d)) => {
                self.compare(a, c) && self.compare(b, d)
            }
            (CoreType::Tuple(a), CoreType::Tuple(b)) => self.all_same(a, b),
            (CoreType::Adt(a, args), CoreType::Adt(b, others)) => {
                a == b && self.all_equal(args, others)
            }
            (CoreType::Dict(a, args), CoreType::Dict(b, others)) => {
                a == b && self.all_equal(args, others)
            }
            (CoreType::Row(a), CoreType::Row(b)) => self.compare_rows(a, b),
            _ => a == b,
        }
    }

    fn all_same(&mut self, a: &[CoreType], b: &[CoreType]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| self.compare(a, b))
    }

    fn compare_rows(&mut self, a: &CoreEffectRow, b: &CoreEffectRow) -> bool {
        match self.rows {
            Rows::Ignored => true,
            Rows::Within => self.labels_within(a, b, Side::Right) && self.tails(a.tail, b.tail),
            Rows::Around => self.labels_within(b, a, Side::Left) && self.tails(a.tail, b.tail),
            Rows::Equal => {
                self.labels_within(a, b, Side::Right)
                    && self.labels_within(b, a, Side::Left)
                    && self.tails(a.tail, b.tail)
            }
        }
    }

    /// Whether `limit`, the row on the side `side`, allows each effect `row`
    /// names.
    fn labels_within(&mut self, row: &CoreEffectRow, limit: &CoreEffectRow, side: Side) -> bool {
        let is_listed =
            |label| limit.labels.contains(label) || self.unlisted.as_ref() == Some(label);
        row.labels.iter().all(is_listed)
            || (limit.tail.is_some_and(|tail| self.is_unsolved_on(tail, side)) && self.unsolved())
    }

    /// Whether the effects two rows' variables stand for are allowed: only a
    /// variable itself is known to be among its own.
    fn tails(&mut self, a: Option<TypeVarId>, b: Option<TypeVarId>) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), _) if self.is_unsolved(a, &self.left) => self.unsolved(),
            (_, Some(b)) if self.is_unsolved(b, &self.right) => self.unsolved(),
            (Some(a), Some(b)) if self.is_bound(a, b) => self.same_bound(a, b),
            (Some(a), Some(b)) => a == b,
            (None, Some(_)) => self.rows == Rows::Within,
            (Some(_), None) => self.rows == Rows::Around,
        }
    }

    fn is_unsolved_on(&self, var: TypeVarId, side: Side) -> bool {
        match side {
            Side::Left => self.is_unsolved(var, &self.left),
            Side::Right => self.is_unsolved(var, &self.right),
        }
    }

    fn is_bound(&self, a: TypeVarId, b: TypeVarId) -> bool {
        self.left.contains(&a) && self.right.contains(&b)
    }

    /// Whether two `Forall`s' variables stand for each other, pairing them if
    /// neither has been met before.
    fn same_bound(&mut self, a: TypeVarId, b: TypeVarId) -> bool {
        match self.pairs.iter().rev().find(|(left, right)| *left == a || *right == b) {
            Some(pair) => *pair == (a, b),
            None => {
                self.pairs.push((a, b));
                true
            }
        }
    }

    fn is_unsolved(&self, var: TypeVarId, bound: &[TypeVarId]) -> bool {
        !bound.contains(&var) && !(self.is_rigid)(var)
    }

    fn unsolved(&mut self) -> bool {
        self.used_unsolved = true;
        true
    }

    fn has_unsolved_head(&self, head: &CoreType) -> bool {
        matches!(head, CoreType::Var(var)
            if self.is_unsolved(*var, &self.left) && self.is_unsolved(*var, &self.right))
    }

    /// Whether an associated type is waiting for an unsolved variable among
    /// its arguments, so it could still be any type.
    fn is_stuck(&mut self, args: &[CoreType]) -> bool {
        let stuck = args
            .iter()
            .flat_map(CoreType::free_type_vars)
            .any(|var| self.is_unsolved(var, &self.left) && self.is_unsolved(var, &self.right));
        self.used_unsolved |= stuck;
        stuck
    }
}

/// The runtime representation of a value of type `ty`: the one map from a
/// Core type to a representation (proposal 0213), as GHC's `typePrimRep` is.
///
/// Core's binders have only a type. Explicit boxing gives each one the
/// representation of its type, and then changes some by position (raw workers,
/// uniform slots), so from there on the binder's own is the one to read.
pub fn rep_of(ty: &CoreType) -> FluxRep {
    match ty {
        CoreType::Int => FluxRep::IntRep,
        CoreType::Float => FluxRep::FloatRep,
        CoreType::Bool => FluxRep::BoolRep,
        CoreType::Unit | CoreType::Never => FluxRep::UnitRep,
        CoreType::String
        | CoreType::List(_)
        | CoreType::Array(_)
        | CoreType::Tuple(_)
        | CoreType::Function(..)
        | CoreType::Option(_)
        | CoreType::Either(_, _)
        | CoreType::Map(_, _)
        | CoreType::Adt(_, _)
        | CoreType::Dict(_, _) => FluxRep::BoxedRep,
        CoreType::Var(_)
        | CoreType::Con(_)
        | CoreType::App(..)
        | CoreType::Assoc(..)
        | CoreType::Row(_) => FluxRep::TaggedRep,
        // Types are erased, so a polymorphic value is its body's value.
        CoreType::Forall(_, body) => rep_of(body),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AssocTable, CoreEffectRow, CoreType as T, CtorTable, DictTable, DictType, TypeComparison,
        TypeTable, rep_of,
    };
    use crate::{
        core::FluxRep as R,
        syntax::{interner::Interner, lexer::Lexer, parser::Parser, symbol::Symbol},
        types::{
            class_env::ClassEnv, infer_effect_row::InferEffectRow, infer_type::InferType as I,
            kind::Kind, scheme::Scheme, type_constructor::TypeConstructor as Tc,
        },
    };

    fn int() -> I {
        I::Con(Tc::Int)
    }

    /// `rep_of` is the one map from a type to its representation: scalars
    /// are their own reps, every heap type is boxed, and a type that doesn't
    /// fix one (a variable, a scheme, an application of a variable) is the
    /// uniform word.
    #[test]
    fn rep_of_maps_each_type_to_its_representation() {
        let adt = Symbol::new(7);
        let boxed_int = || Box::new(T::Int);
        let cases = [
            (T::Int, R::IntRep),
            (T::Float, R::FloatRep),
            (T::Bool, R::BoolRep),
            (T::Unit, R::UnitRep),
            (T::Never, R::UnitRep),
            (T::String, R::BoxedRep),
            (T::List(boxed_int()), R::BoxedRep),
            (T::Array(boxed_int()), R::BoxedRep),
            (T::Tuple(vec![T::Int, T::Bool]), R::BoxedRep),
            (T::Function(vec![T::Int], CoreEffectRow::pure(), boxed_int()), R::BoxedRep),
            (T::Option(boxed_int()), R::BoxedRep),
            (T::Either(boxed_int(), boxed_int()), R::BoxedRep),
            (T::Map(boxed_int(), boxed_int()), R::BoxedRep),
            (T::Adt(adt, vec![T::Int]), R::BoxedRep),
            (T::Var(0), R::TaggedRep),
            (T::Con(Tc::List), R::TaggedRep),
            (T::App(Box::new(T::Var(0)), vec![T::Int]), R::TaggedRep),
            (T::Forall(vec![(0, Kind::Type)], Box::new(T::Var(0))), R::TaggedRep),
            (T::Forall(vec![(0, Kind::Type)], Box::new(T::List(Box::new(T::Var(0))))), R::BoxedRep),
        ];
        for (ty, rep) in cases {
            assert_eq!(rep_of(&ty), rep, "{ty:?}");
        }
    }

    #[test]
    fn saturated_constructors_keep_their_own_shapes() {
        let cases = [
            (I::Var(0), T::Var(0)),
            (
                I::App(Tc::Map, vec![I::Con(Tc::String), int()]),
                T::Map(Box::new(T::String), Box::new(T::Int)),
            ),
            (
                I::App(Tc::Adt(Symbol::new(7)), vec![int(), I::Var(3)]),
                T::Adt(Symbol::new(7), vec![T::Int, T::Var(3)]),
            ),
        ];
        for (inferred, core) in cases {
            assert_eq!(T::from_infer(&inferred), core);
        }
    }

    /// What `Abstract` stood for before: a bare constructor head, a
    /// constructor applied to the wrong number of arguments, and a type
    /// variable applied to arguments.
    #[test]
    fn heads_and_applications_have_types() {
        let cases = [
            (I::Con(Tc::List), T::Con(Tc::List)),
            (
                I::App(Tc::List, vec![int(), int()]),
                T::App(Box::new(T::Con(Tc::List)), vec![T::Int, T::Int]),
            ),
            (
                I::HktApp(Box::new(I::Var(4)), vec![int()]),
                T::App(Box::new(T::Var(4)), vec![T::Int]),
            ),
        ];
        for (inferred, core) in cases {
            assert_eq!(T::from_infer(&inferred), core);
        }
    }

    #[test]
    fn a_function_type_keeps_its_row() {
        let io = Symbol::new(2);
        let console = Symbol::new(1);
        let inferred = I::Fun(
            vec![int()],
            Box::new(int()),
            InferEffectRow::closed_from_symbols([io, console, io]),
        );
        assert_eq!(
            T::from_infer(&inferred),
            T::Function(vec![T::Int], CoreEffectRow::new([console, io], None), Box::new(T::Int))
        );
    }

    /// A type's variables stay free: the scheme binding them quantifies.
    #[test]
    fn a_polymorphic_function_type_is_not_quantified() {
        let inferred =
            I::Fun(vec![I::Var(1)], Box::new(I::Var(1)), InferEffectRow::open_from_symbols([], 9));
        let ty = T::from_infer(&inferred);
        assert_eq!(
            ty,
            T::Function(vec![T::Var(1)], CoreEffectRow::new([], Some(9)), Box::new(T::Var(1)))
        );
        assert_eq!(rep_of(&ty), R::BoxedRep);
    }

    /// Each variable gets the kind its uses give it: the head of an
    /// application of one argument is `Type -> Type`, and a row's tail is
    /// `Effect`. A variable the body doesn't mention isn't quantified.
    #[test]
    fn a_scheme_quantifies_its_variables_with_their_kinds() {
        let body = I::Fun(
            vec![I::HktApp(Box::new(I::Var(5)), vec![I::Var(1)])],
            Box::new(I::Var(1)),
            InferEffectRow::open_from_symbols([], 9),
        );
        let scheme = |forall| Scheme { forall, constraints: Vec::new(), infer_type: body.clone() };
        let function = T::Function(
            vec![T::App(Box::new(T::Var(5)), vec![T::Var(1)])],
            CoreEffectRow::new([], Some(9)),
            Box::new(T::Var(1)),
        );
        assert_eq!(
            T::from_scheme(&scheme(vec![1, 5, 7, 9])),
            T::Forall(
                vec![(1, Kind::Type), (5, Kind::type1()), (9, Kind::Effect)],
                Box::new(function.clone())
            )
        );
        assert_eq!(T::from_scheme(&scheme(Vec::new())), function);
    }

    /// `Element<c>` stays as it is until something fixes `c`, so its value
    /// has the representation a type variable's has.
    #[test]
    fn an_unreduced_associated_type_keeps_its_arguments() {
        let class = crate::types::class_id::ClassId::from_local_name(Symbol::new(1));
        let element = Symbol::new(2);
        let ty = T::from_infer(&I::Assoc(class, element, vec![I::Var(3)]));
        assert_eq!(ty, T::Assoc(class, element, vec![T::Var(3)]));
        assert_eq!(rep_of(&ty), R::TaggedRep);
        assert_eq!(ty.free_type_vars().into_iter().collect::<Vec<_>>(), [3]);
        let at_int = [(3, T::Int)].into_iter().collect();
        assert_eq!(ty.substitute(&at_int), T::Assoc(class, element, vec![T::Int]));
    }

    #[test]
    fn peel_function_looks_under_forall() {
        let function = T::Function(vec![T::Int], CoreEffectRow::pure(), Box::new(T::Bool));
        let scheme = T::Forall(vec![(0, Kind::Type)], Box::new(function.clone()));
        assert_eq!(scheme.peel_function(), Some((&[T::Int][..], &T::Bool)));
        assert_eq!(function.peel_function(), scheme.peel_function());
        assert_eq!(T::Int.peel_function(), None);
    }

    fn parse(src: &str) -> (Vec<crate::syntax::statement::Statement>, Interner) {
        let mut parser = Parser::new(Lexer::new(src));
        let program = parser.parse_program();
        assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
        let interner = parser.take_interner();
        (program.statements, interner)
    }

    fn ctor_table(src: &str) -> (CtorTable, Interner) {
        let (statements, interner) = parse(src);
        let mut table = CtorTable::default();
        for statement in &statements {
            if let crate::syntax::statement::Statement::Data {
                name, type_params, variants, ..
            } = statement
            {
                table.add_data(*name, type_params, variants, &interner);
            }
        }
        (table, interner)
    }

    fn dict_type(src: &str, class: &str) -> DictType {
        let (statements, interner) = parse(src);
        let (env, diagnostics) = ClassEnv::from_statements(&statements, &interner);
        assert!(diagnostics.is_empty(), "class errors: {diagnostics:?}");
        let class = env
            .classes
            .values()
            .find(|def| interner.resolve(def.name) == class)
            .expect("the class is declared");
        DictTable::from_class_env(&env, &std::collections::HashMap::new(), &interner)
            .get(class.class_id())
            .expect("a type")
            .clone()
    }

    #[test]
    fn a_constructor_s_fields_are_typed_at_an_instance() {
        let (table, interner) =
            ctor_table("data Pair<a, b> { Pair(a, b), Swap(b, List<a>) }\ndata Other { Other }");
        let name = |text| interner.lookup(text).expect("interned");
        let at = T::Adt(name("Pair"), vec![T::Int, T::String]);
        let fields = |ctor| table.fields_at(name(ctor), &at);
        assert_eq!(fields("Pair"), Some(vec![T::Int, T::String]));
        assert_eq!(fields("Swap"), Some(vec![T::String, T::List(Box::new(T::Int))]));
        assert_eq!(table.fields_at(name("Pair"), &T::Adt(name("Other"), Vec::new())), None);
        assert_eq!(table.fields_at(name("Pair"), &T::Adt(name("Pair"), vec![T::Int])), None);
    }

    /// The value's type says which of two types' constructors a name means.
    #[test]
    fn two_types_may_share_a_constructor_name() {
        let (table, interner) = ctor_table("data A { Same(Int) }\ndata B { Same(Bool) }");
        let name = |text| interner.lookup(text).expect("interned");
        let fields = |adt| table.fields_at(name("Same"), &T::Adt(name(adt), Vec::new()));
        assert_eq!(fields("A"), Some(vec![T::Int]));
        assert_eq!(fields("B"), Some(vec![T::Bool]));
    }

    /// A dump merges modules, which can declare one type twice or two types
    /// of one name.
    #[test]
    fn a_constructor_two_declarations_disagree_on_is_ambiguous() {
        let (table, interner) =
            ctor_table("data A { Same(Int), Other(Int) }\ndata A { Same(Int), Other(Bool) }");
        let name = |text| interner.lookup(text).expect("interned");
        let a = T::Adt(name("A"), Vec::new());
        assert_eq!(table.fields_at(name("Same"), &a), Some(vec![T::Int]));
        assert!(!table.is_ambiguous(name("Same"), &a));
        assert_eq!(table.fields_at(name("Other"), &a), None);
        assert!(table.is_ambiguous(name("Other"), &a));
    }

    /// A program's own declaration shadows an imported one.
    #[test]
    fn a_table_keeps_its_own_constructors_over_the_missing_ones() {
        let (statements, interner) = parse("data A { Same(Int) }\ndata A { Same(Bool), More }");
        let table = |statement: &crate::syntax::statement::Statement| {
            let mut table = CtorTable::default();
            let crate::syntax::statement::Statement::Data { name, type_params, variants, .. } =
                statement
            else {
                panic!("not a data declaration: {statement:?}");
            };
            table.add_data(*name, type_params, variants, &interner);
            table
        };
        let mut own = table(&statements[0]);
        own.add_missing(table(&statements[1]));
        let name = |text| interner.lookup(text).expect("interned");
        let a = T::Adt(name("A"), Vec::new());
        assert_eq!(own.fields_at(name("Same"), &a), Some(vec![T::Int]));
        assert_eq!(own.fields_at(name("More"), &a), Some(Vec::new()));
    }

    #[test]
    fn a_dictionary_leads_with_its_superclass_dictionaries() {
        let src = "class S<a> { fn app(x: a, y: a) -> a }\nclass S<a> => M<a> { fn emp() -> a }";
        let dict = dict_type(src, "M");
        let s = match &dict.fields[0] {
            T::Dict(class, args) => {
                assert_eq!(args, &[T::Var(0)]);
                *class
            }
            other => panic!("expected S's dictionary first, found {other:?}"),
        };
        assert_eq!(dict.params, vec![(0, Kind::Type)]);
        assert_eq!(
            dict.fields_at(&[T::Int]),
            Some(vec![
                T::Dict(s, vec![T::Int]),
                T::Function(Vec::new(), CoreEffectRow::pure(), Box::new(T::Int)),
            ])
        );
        assert_eq!(dict.fields_at(&[]), None);
    }

    /// `fmap` is polymorphic in `a`, `b` and its row beyond `f`, so its field
    /// quantifies them, and `f` takes its kind from its use.
    #[test]
    fn a_method_polymorphic_beyond_the_class_is_quantified() {
        let src =
            "class Functor<f> { fn fmap<a, b>(x: f<a>, g: ((a) -> b with |e)) -> f<b> with |e }";
        let dict = dict_type(src, "Functor");
        assert_eq!(dict.params, vec![(0, Kind::type1())]);
        let open = || CoreEffectRow::new([], Some(3));
        let fmap = |f: &dyn Fn(T) -> T| {
            T::Forall(
                vec![(1, Kind::Type), (2, Kind::Type), (3, Kind::Effect)],
                Box::new(T::Function(
                    vec![f(T::Var(1)), T::Function(vec![T::Var(1)], open(), Box::new(T::Var(2)))],
                    open(),
                    Box::new(f(T::Var(2))),
                )),
            )
        };
        assert_eq!(dict.fields, vec![fmap(&|arg| T::App(Box::new(T::Var(0)), vec![arg]))]);
        assert_eq!(
            dict.fields_at(&[T::Con(Tc::List)]),
            Some(vec![fmap(&|arg| T::List(Box::new(arg)))])
        );
    }

    #[test]
    fn an_application_takes_its_head_s_saturated_shape() {
        let either_string = T::App(Box::new(T::Con(Tc::Either)), vec![T::String]);
        assert_eq!(
            T::apply(either_string, vec![T::Int]),
            T::Either(Box::new(T::String), Box::new(T::Int))
        );
        let applied = T::App(Box::new(T::Var(0)), vec![T::Int]);
        let subst = [(0, T::Con(Tc::Option))].into_iter().collect();
        assert_eq!(applied.substitute(&subst), T::Option(Box::new(T::Int)));
    }

    /// Substituting `1` for `0` under a `Forall` binding `1` renames the bound
    /// variable, in a row's tail too, rather than capturing the image.
    #[test]
    fn substitution_renames_a_bound_variable_an_image_would_capture() {
        let subst = [(0, T::Var(1))].into_iter().collect();
        let param = |bound, row| {
            T::Forall(
                vec![(bound, Kind::Type)],
                Box::new(T::Function(vec![T::Var(0), T::Var(bound)], row, Box::new(T::Int))),
            )
        };
        let renamed = |bound, row| {
            T::Forall(
                vec![(bound, Kind::Type)],
                Box::new(T::Function(vec![T::Var(1), T::Var(bound)], row, Box::new(T::Int))),
            )
        };
        assert_eq!(
            param(1, CoreEffectRow::pure()).substitute(&subst),
            renamed(2, CoreEffectRow::pure())
        );
        let tail = |bound| {
            T::Forall(
                vec![(bound, Kind::Effect)],
                Box::new(T::Function(
                    vec![T::Var(0)],
                    CoreEffectRow::new([], Some(bound)),
                    Box::new(T::Int),
                )),
            )
        };
        assert_eq!(
            tail(1).substitute(&subst),
            T::Forall(
                vec![(2, Kind::Effect)],
                Box::new(T::Function(
                    vec![T::Var(1)],
                    CoreEffectRow::new([], Some(2)),
                    Box::new(T::Int)
                ))
            )
        );
    }

    #[test]
    fn equal_types_are_interned_once() {
        let mut table = TypeTable::default();
        let list = |elem| T::List(Box::new(elem));
        let ints = table.intern(list(T::Int));
        let bools = table.intern(list(T::Bool));
        assert_ne!(ints, bools);
        assert_eq!(table.intern(list(T::Int)), ints);
        assert_eq!(table.len(), 2);
        assert_eq!(table.get(ints), &list(T::Int));
        assert_eq!(table.get(bools), &list(T::Bool));
    }

    fn var_set(vars: &[u32]) -> std::collections::BTreeSet<u32> {
        vars.iter().copied().collect()
    }

    /// `((a) -> b with |e, f<a>) -> b with |e`, matched against an instance,
    /// gives each variable its argument: a type, a row, and a constructor for
    /// one applied to arguments.
    #[test]
    fn matching_a_type_against_an_instance_finds_its_arguments() {
        let io = Symbol::new(1);
        let function = |params, row, ret| T::Function(params, row, Box::new(ret));
        let open = || CoreEffectRow::new([], Some(3));
        let io_row = || CoreEffectRow::new([io], None);
        let either = |left, right| T::Either(Box::new(left), Box::new(right));
        let ty = function(
            vec![
                function(vec![T::Var(0)], open(), T::Var(1)),
                T::App(Box::new(T::Var(2)), vec![T::Var(0)]),
            ],
            open(),
            T::Var(1),
        );
        let instance = function(
            vec![function(vec![T::Int], io_row(), T::Bool), either(T::String, T::Int)],
            io_row(),
            T::Bool,
        );
        let mut found = std::collections::HashMap::new();
        assert!(ty.match_instance(&instance, &var_set(&[0, 1, 2, 3]), &mut found));
        assert_eq!(found[&0], T::Int);
        assert_eq!(found[&1], T::Bool);
        assert_eq!(found[&2], T::App(Box::new(T::Con(Tc::Either)), vec![T::String]));
        assert_eq!(found[&3], T::Row(io_row()));
        assert_eq!(ty.substitute(&found), instance);
        assert!(!ty.match_instance(&T::Int, &var_set(&[0]), &mut Default::default()));
    }

    /// A row's labels join those of the row its tail is replaced by.
    #[test]
    fn a_row_takes_the_place_of_a_tail() {
        let [console, io] = [Symbol::new(1), Symbol::new(2)];
        let subst = [(9, T::Row(CoreEffectRow::new([console], Some(4))))].into_iter().collect();
        assert_eq!(
            T::Function(vec![], CoreEffectRow::new([io], Some(9)), Box::new(T::Int))
                .substitute(&subst),
            T::Function(vec![], CoreEffectRow::new([console, io], Some(4)), Box::new(T::Int))
        );
    }

    fn same(rigid: &[u32], a: &T, b: &T) -> (bool, bool) {
        let assocs = AssocTable::default();
        let is_rigid = |var| rigid.contains(&var);
        let mut comparison = TypeComparison::new(&assocs, &is_rigid);
        let same = comparison.same(a, b);
        (same, comparison.used_unsolved)
    }

    /// Two `Forall`s are the same whatever their variables are called and
    /// whichever order they come in, but one variable is not two.
    #[test]
    fn quantified_types_compare_up_to_their_variables_names() {
        let forall = |vars: [u32; 2], params: [u32; 2]| {
            T::Forall(
                vars.map(|var| (var, Kind::Type)).to_vec(),
                Box::new(T::Function(
                    params.map(T::Var).to_vec(),
                    CoreEffectRow::pure(),
                    Box::new(T::Var(params[0])),
                )),
            )
        };
        assert_eq!(same(&[], &forall([0, 1], [0, 1]), &forall([5, 4], [4, 5])), (true, false));
        assert_eq!(same(&[], &forall([0, 1], [0, 1]), &forall([4, 5], [4, 4])), (false, false));
        assert_eq!(same(&[], &forall([0, 1], [0, 0]), &forall([4, 5], [4, 5])), (false, false));
    }

    /// A rigid variable is only itself. One left unsolved is any type, and
    /// the comparison says it relied on that.
    #[test]
    fn an_unsolved_variable_stands_for_any_type() {
        let list = |elem| T::List(Box::new(elem));
        assert_eq!(same(&[1, 2], &list(T::Var(1)), &list(T::Var(1))), (true, false));
        assert_eq!(same(&[1, 2], &list(T::Var(1)), &list(T::Var(2))), (false, false));
        assert_eq!(same(&[1, 2], &list(T::Var(1)), &list(T::Int)), (false, false));
        assert_eq!(same(&[], &list(T::Var(1)), &list(T::Int)), (true, true));
        assert_eq!(same(&[], &list(T::Var(1)), &T::Int), (false, false));
    }

    /// `Element<List<Int>>` is `Int` and `Element<c>` is only itself, while
    /// `c` is a function's own parameter.
    #[test]
    fn an_associated_type_reduces_once_its_argument_selects_an_instance() {
        let src = "class Collection<c> { type Element<c>\n fn first(c: c) -> Element<c> }\n\
                   instance Collection<List<a>> { type Element<List<a>> = a\n \
                   fn first(c) { panic(\"\") } }";
        let (statements, interner) = parse(src);
        let (env, diagnostics) = ClassEnv::from_statements(&statements, &interner);
        assert!(diagnostics.is_empty(), "class errors: {diagnostics:?}");
        let assocs = AssocTable::from_class_env(&env, &interner);
        let class = env.classes.values().find(|c| interner.resolve(c.name) == "Collection");
        let class = class.expect("the class is declared").class_id();
        let element = |ty| T::Assoc(class, interner.lookup("Element").expect("interned"), vec![ty]);
        let is_rigid = |var| var == 7;
        let same = |a, b| TypeComparison::new(&assocs, &is_rigid).same(&a, &b);
        assert!(same(element(T::List(Box::new(T::Int))), T::Int));
        assert!(!same(element(T::List(Box::new(T::Int))), T::Bool));
        assert!(same(element(T::Var(7)), element(T::Var(7))));
        assert!(!same(element(T::Var(7)), T::Int));
        assert!(same(element(T::Var(8)), T::Int));
    }

    /// A method's signature names its class's associated types as such.
    #[test]
    fn a_dictionarys_method_returns_an_associated_type() {
        let src = "class Collection<c> { type Element<c>\n fn first(c: c) -> Element<c> }";
        let (statements, interner) = parse(src);
        let (env, diagnostics) = ClassEnv::from_statements(&statements, &interner);
        assert!(diagnostics.is_empty(), "class errors: {diagnostics:?}");
        let class = env.classes.values().find(|c| interner.resolve(c.name) == "Collection");
        let class = class.expect("the class is declared").class_id();
        let element = interner.lookup("Element").expect("interned");
        let dictionary = T::Dict(class, vec![T::Int]);
        let fields = DictTable::from_class_env(&env, &std::collections::HashMap::new(), &interner)
            .fields_at(&dictionary);
        let returned = T::Assoc(class, element, vec![T::Int]);
        assert_eq!(
            fields,
            Some(vec![T::Function(vec![T::Int], CoreEffectRow::pure(), Box::new(returned))])
        );
    }
}
