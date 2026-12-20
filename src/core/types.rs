//! The type language of Core (proposal 0213).
//!
//! Every type inference can give a value has a `CoreType`: a type constructor
//! applied to arguments it isn't saturated by, or a type variable applied to
//! arguments, is an [`CoreType::App`]. A function type carries its effect row,
//! and a `Forall` gives each quantified variable its kind.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::FluxRep;
use crate::{
    syntax::Identifier,
    types::{
        TypeVarId, infer_effect_row::InferEffectRow, infer_type::InferType, kind::Kind,
        type_constructor::TypeConstructor,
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
    /// The Core type of an inferred type. `None` only for an associated type
    /// that hasn't reduced, which must never reach Core.
    ///
    pub fn try_from_infer(ty: &InferType) -> Option<Self> {
        Some(match ty {
            // An unreduced associated type must never reach Core: by this
            // point it has either reduced or been reported. Refusing it keeps
            // a stuck type from being lowered as though it were a real one.
            InferType::Assoc(_, _, _) => return None,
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
                let mut args = Self::all_from_infer(args)?;
                match (tc, args.len()) {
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
                    (TypeConstructor::Adt(sym), _) => CoreType::Adt(*sym, args),
                    _ => CoreType::App(Box::new(CoreType::Con(tc.clone())), args),
                }
            }
            InferType::Fun(params, ret, effects) => {
                let function = CoreType::Function(
                    Self::all_from_infer(params)?,
                    CoreEffectRow::from_infer(effects),
                    Box::new(Self::try_from_infer(ret)?),
                );
                // A function type's free type variables are quantified here
                // until lowering has each binding's scheme (proposal 0213,
                // task 1.5). Its row's tail is not: a function polymorphic in
                // its effects alone keeps the rep of a function.
                let mut kinds = BTreeMap::new();
                function.collect_kinds(&mut kinds);
                let vars: Vec<_> =
                    kinds.into_iter().filter(|(_, kind)| *kind != Kind::Effect).collect();
                if vars.is_empty() { function } else { CoreType::Forall(vars, Box::new(function)) }
            }
            InferType::Tuple(elems) => CoreType::Tuple(Self::all_from_infer(elems)?),
            InferType::HktApp(head, args) => {
                CoreType::App(Box::new(Self::try_from_infer(head)?), Self::all_from_infer(args)?)
            }
        })
    }

    fn all_from_infer(tys: &[InferType]) -> Option<Vec<Self>> {
        tys.iter().map(Self::try_from_infer).collect()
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
            CoreType::Tuple(elems) | CoreType::Adt(_, elems) => {
                elems.iter().for_each(|elem| elem.collect_kinds(out))
            }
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
        | CoreType::Adt(_, _) => FluxRep::BoxedRep,
        CoreType::Var(_) | CoreType::Con(_) | CoreType::App(..) | CoreType::Forall(..) => {
            FluxRep::TaggedRep
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CoreEffectRow, CoreType as T, TypeTable, rep_of};
    use crate::{
        core::FluxRep as R,
        syntax::symbol::Symbol,
        types::{
            infer_effect_row::InferEffectRow, infer_type::InferType as I, kind::Kind,
            type_constructor::TypeConstructor as Tc,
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
            assert_eq!(T::try_from_infer(&inferred), Some(core));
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
            assert_eq!(T::try_from_infer(&inferred), Some(core));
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
            T::try_from_infer(&inferred),
            Some(T::Function(
                vec![T::Int],
                CoreEffectRow::new([console, io], None),
                Box::new(T::Int)
            ))
        );
    }

    /// Until lowering has each binding's scheme, a function type's free type
    /// variables are quantified where it is converted, each with the kind its
    /// uses give it: the head of an application of one argument is
    /// `Type -> Type`. The row's tail stays free, so a function polymorphic
    /// only in its effects keeps a function's rep.
    #[test]
    fn a_polymorphic_function_type_quantifies_its_type_variables_with_kinds() {
        let inferred = I::Fun(
            vec![I::HktApp(Box::new(I::Var(5)), vec![I::Var(1)])],
            Box::new(I::Var(1)),
            InferEffectRow::open_from_symbols([], 9),
        );
        assert_eq!(
            T::try_from_infer(&inferred),
            Some(T::Forall(
                vec![(1, Kind::Type), (5, Kind::type1())],
                Box::new(T::Function(
                    vec![T::App(Box::new(T::Var(5)), vec![T::Var(1)])],
                    CoreEffectRow::new([], Some(9)),
                    Box::new(T::Var(1))
                ))
            ))
        );
    }

    #[test]
    fn a_function_polymorphic_only_in_its_row_is_not_quantified() {
        let inferred =
            I::Fun(vec![int()], Box::new(int()), InferEffectRow::open_from_symbols([], 9));
        let ty = T::try_from_infer(&inferred).expect("a function type");
        assert_eq!(
            ty,
            T::Function(vec![T::Int], CoreEffectRow::new([], Some(9)), Box::new(T::Int))
        );
        assert_eq!(rep_of(&ty), R::BoxedRep);
    }

    #[test]
    fn an_unreduced_associated_type_has_no_core_type() {
        let assoc = I::Assoc(
            crate::types::class_id::ClassId::from_local_name(Symbol::new(1)),
            Symbol::new(2),
            vec![int()],
        );
        assert_eq!(T::try_from_infer(&assoc), None);
    }

    #[test]
    fn peel_function_looks_under_forall() {
        let function = T::Function(vec![T::Int], CoreEffectRow::pure(), Box::new(T::Bool));
        let scheme = T::Forall(vec![(0, Kind::Type)], Box::new(function.clone()));
        assert_eq!(scheme.peel_function(), Some((&[T::Int][..], &T::Bool)));
        assert_eq!(function.peel_function(), scheme.peel_function());
        assert_eq!(T::Int.peel_function(), None);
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
