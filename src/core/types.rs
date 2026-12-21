//! The type language of Core (proposal 0213).
//!
//! Every type inference can give a value has a `CoreType`: a type constructor
//! applied to arguments it isn't saturated by, or a type variable applied to
//! arguments, is an [`CoreType::App`]. A function type carries its effect row,
//! and a `Forall` gives each quantified variable its kind.

use std::collections::{BTreeMap, BTreeSet, HashMap, hash_map::Entry};

use super::FluxRep;
use crate::{
    syntax::{Identifier, data_variant::DataVariant, interner::Interner},
    types::{
        TypeVarId,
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
}

impl CoreType {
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
                // Only a renaming reaches a row's tail: no type is a row.
                let tail = row.tail.map(|tail| match subst.get(&tail) {
                    Some(CoreType::Var(renamed)) => *renamed,
                    _ => tail,
                });
                CoreType::Function(
                    all(params),
                    CoreEffectRow { labels: row.labels.clone(), tail },
                    one(ret),
                )
            }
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

    /// The parameters and result of a function type, under any `Forall`.
    pub fn peel_function(&self) -> Option<(&[CoreType], &CoreType)> {
        match self {
            CoreType::Function(params, _, ret) => Some((params.as_slice(), ret.as_ref())),
            CoreType::Forall(_, body) => body.peel_function(),
            _ => None,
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

/// The types of one program, each stored once (proposal 0213, task 1.1), as
/// the debug-information builder stores its types.
#[derive(Debug, Clone, Default)]
pub struct TypeTable {
    types: Vec<CoreType>,
    ids: HashMap<CoreType, TypeId>,
}

impl TypeTable {
    /// The id of `ty`, adding it if the table doesn't have it yet.
    pub fn intern(&mut self, ty: CoreType) -> TypeId {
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
        &self.types[id.0 as usize]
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
    pub fn from_class_env(env: &ClassEnv, interner: &Interner) -> Self {
        let dicts = env
            .classes
            .iter()
            .filter_map(|(&id, class)| Some((id, Self::dict_type(class, interner)?)))
            .collect();
        Self { dicts }
    }

    pub fn get(&self, class: ClassId) -> Option<&DictType> {
        self.dicts.get(&class)
    }

    /// Class parameter `i` is variable `i`, the numbering
    /// [`MethodSig::infer_type`](crate::types::class_env::MethodSig::infer_type)
    /// uses, so the variables past the class's are a method's own.
    fn dict_type(class: &ClassDef, interner: &Interner) -> Option<DictType> {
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

/// The runtime representation of a value of type `ty`: the one map from a
/// Core type to a representation (proposal 0213), as GHC's `typePrimRep` is.
///
/// Before explicit boxing a binder's `rep` must equal `rep_of` of its type,
/// which Core lint checks. Explicit boxing then changes reps by position (raw
/// workers, uniform slots), so after it Aether keeps its own.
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
        | CoreType::Forall(..)
        | CoreType::Assoc(..) => FluxRep::TaggedRep,
    }
}

#[cfg(test)]
mod tests {
    use super::{CoreEffectRow, CoreType as T, CtorTable, DictTable, DictType, TypeTable, rep_of};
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
        let (env, _, diagnostics) = ClassEnv::from_statements(&statements, &interner);
        assert!(diagnostics.is_empty(), "class errors: {diagnostics:?}");
        let class = env
            .classes
            .values()
            .find(|def| interner.resolve(def.name) == class)
            .expect("the class is declared");
        DictTable::from_class_env(&env, &interner).get(class.class_id()).expect("a type").clone()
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
}
