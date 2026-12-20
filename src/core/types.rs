//! The type language of Core (proposal 0213).

use super::FluxRep;
use crate::syntax::Identifier;

/// Core-level type representation.
///
/// Simplified from `InferType`, but capable of preserving semantic residue that
/// reaches Core instead of erasing it to a fake dynamic type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CoreAbstractType {
    ConstructorHead(crate::types::type_constructor::TypeConstructor),
    HigherKindedApp,
    UnsupportedApp(crate::types::type_constructor::TypeConstructor),
    Named(Identifier, Vec<CoreType>),
}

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
    Function(Vec<CoreType>, Box<CoreType>),
    Option(Box<CoreType>),
    Either(Box<CoreType>, Box<CoreType>),
    Map(Box<CoreType>, Box<CoreType>),
    Adt(Identifier, Vec<CoreType>),
    Var(crate::types::TypeVarId),
    Forall(Vec<crate::types::TypeVarId>, Box<CoreType>),
    Abstract(CoreAbstractType),
}

impl CoreType {
    /// Convert an HM-inferred `InferType` into a `CoreType` without
    /// manufacturing a semantic fallback.
    pub fn try_from_infer(ty: &crate::types::infer_type::InferType) -> Option<Self> {
        use crate::types::{infer_type::InferType, type_constructor::TypeConstructor};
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
                | TypeConstructor::Map => {
                    CoreType::Abstract(CoreAbstractType::ConstructorHead(tc.clone()))
                }
                TypeConstructor::Adt(sym) => CoreType::Adt(*sym, Vec::new()),
            },
            InferType::App(tc, args) => {
                let core_args: Vec<CoreType> =
                    args.iter().map(CoreType::try_from_infer).collect::<Option<_>>()?;
                match tc {
                    TypeConstructor::List if core_args.len() == 1 => {
                        CoreType::List(Box::new(core_args.into_iter().next().unwrap()))
                    }
                    TypeConstructor::Array if core_args.len() == 1 => {
                        CoreType::Array(Box::new(core_args.into_iter().next().unwrap()))
                    }
                    TypeConstructor::Option if core_args.len() == 1 => {
                        CoreType::Option(Box::new(core_args.into_iter().next().unwrap()))
                    }
                    TypeConstructor::Either if core_args.len() == 2 => {
                        let mut it = core_args.into_iter();
                        CoreType::Either(Box::new(it.next().unwrap()), Box::new(it.next().unwrap()))
                    }
                    TypeConstructor::Map if core_args.len() == 2 => {
                        let mut it = core_args.into_iter();
                        CoreType::Map(Box::new(it.next().unwrap()), Box::new(it.next().unwrap()))
                    }
                    TypeConstructor::Adt(sym) => CoreType::Adt(*sym, core_args),
                    _ => CoreType::Abstract(CoreAbstractType::UnsupportedApp(tc.clone())),
                }
            }
            InferType::Fun(params, ret, _effects) => {
                let param_tys: Vec<CoreType> =
                    params.iter().map(CoreType::try_from_infer).collect::<Option<_>>()?;
                let ret_ty = CoreType::try_from_infer(ret)?;
                let free_vars: std::collections::BTreeSet<_> = param_tys
                    .iter()
                    .chain(std::iter::once(&ret_ty))
                    .flat_map(CoreType::free_type_vars)
                    .collect();
                let body = CoreType::Function(param_tys, Box::new(ret_ty));
                if free_vars.is_empty() {
                    body
                } else {
                    CoreType::Forall(free_vars.into_iter().collect(), Box::new(body))
                }
            }
            InferType::Tuple(elems) => {
                CoreType::Tuple(elems.iter().map(CoreType::try_from_infer).collect::<Option<_>>()?)
            }
            InferType::HktApp(_, _) => CoreType::Abstract(CoreAbstractType::HigherKindedApp),
        })
    }

    /// Convert an HM-inferred `InferType` into a `CoreType`.
    pub fn from_infer(ty: &crate::types::infer_type::InferType) -> Self {
        Self::try_from_infer(ty).expect("CoreType::try_from_infer is total")
    }

    pub fn free_type_vars(&self) -> Vec<crate::types::TypeVarId> {
        let mut vars = std::collections::BTreeSet::new();
        self.collect_free_type_vars(&mut vars);
        vars.into_iter().collect()
    }

    fn collect_free_type_vars(
        &self,
        out: &mut std::collections::BTreeSet<crate::types::TypeVarId>,
    ) {
        match self {
            CoreType::Var(var) => {
                out.insert(*var);
            }
            CoreType::Forall(bound, body) => {
                let mut nested = std::collections::BTreeSet::new();
                body.collect_free_type_vars(&mut nested);
                for var in nested {
                    if !bound.contains(&var) {
                        out.insert(var);
                    }
                }
            }
            CoreType::List(elem) | CoreType::Array(elem) | CoreType::Option(elem) => {
                elem.collect_free_type_vars(out)
            }
            CoreType::Either(left, right) | CoreType::Map(left, right) => {
                left.collect_free_type_vars(out);
                right.collect_free_type_vars(out);
            }
            CoreType::Tuple(elems) => {
                for elem in elems {
                    elem.collect_free_type_vars(out);
                }
            }
            CoreType::Function(params, ret) => {
                for param in params {
                    param.collect_free_type_vars(out);
                }
                ret.collect_free_type_vars(out);
            }
            CoreType::Adt(_, args) => {
                for arg in args {
                    arg.collect_free_type_vars(out);
                }
            }
            CoreType::Int
            | CoreType::Float
            | CoreType::Bool
            | CoreType::String
            | CoreType::Unit
            | CoreType::Never => {}
            CoreType::Abstract(CoreAbstractType::Named(_, args)) => {
                for arg in args {
                    arg.collect_free_type_vars(out);
                }
            }
            CoreType::Abstract(_) => {}
        }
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
        | CoreType::Function(_, _)
        | CoreType::Option(_)
        | CoreType::Either(_, _)
        | CoreType::Map(_, _)
        | CoreType::Adt(_, _) => FluxRep::BoxedRep,
        CoreType::Var(_) | CoreType::Forall(_, _) | CoreType::Abstract(_) => FluxRep::TaggedRep,
    }
}
