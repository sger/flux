//! The signatures of the primitives lowering writes itself (proposal 0213,
//! rule 6): operators, interpolation, tuples and indexing.
//!
//! Any other primitive reaches Core through an `intrinsic fn`, whose
//! declaration is its signature.

use super::{CorePrimOp, CoreType};

/// What a primitive takes and returns.
pub(in crate::core) enum Signature {
    /// Every operand has the type `param`.
    Fixed { param: CoreType, result: CoreType },
    /// Every operand has one type, which is the result's too unless it has
    /// its own.
    Same { result: Option<CoreType> },
    /// Operands of any types.
    Any { result: CoreType },
    /// Operands of any types, the result's elements.
    Tuple,
    /// A collection and an index.
    Index,
}

impl Signature {
    pub(in crate::core) fn of(op: CorePrimOp) -> Option<Self> {
        use CorePrimOp::*;
        let fixed = |param, result| Signature::Fixed { param, result };
        Some(match op {
            IAdd | ISub | IMul | IDiv | IMod => fixed(CoreType::Int, CoreType::Int),
            FAdd | FSub | FMul | FDiv => fixed(CoreType::Float, CoreType::Float),
            ICmpEq | ICmpNe | ICmpLt | ICmpLe | ICmpGt | ICmpGe => {
                fixed(CoreType::Int, CoreType::Bool)
            }
            FCmpEq | FCmpNe | FCmpLt | FCmpLe | FCmpGt | FCmpGe => {
                fixed(CoreType::Float, CoreType::Bool)
            }
            And | Or => fixed(CoreType::Bool, CoreType::Bool),
            Not => Signature::Any { result: CoreType::Bool },
            Add | Sub | Mul | Div | Mod | Neg | Concat => Signature::Same { result: None },
            Eq | NEq | Lt | Le | Gt | Ge | CmpEq | CmpNe => {
                Signature::Same { result: Some(CoreType::Bool) }
            }
            Interpolate => Signature::Any { result: CoreType::String },
            MakeTuple => Signature::Tuple,
            Index => Signature::Index,
            _ => return None,
        })
    }
}
