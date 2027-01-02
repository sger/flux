//! The instruction an operator is on each type that has one, and the library's
//! dictionaries for those types.
//!
//! `x + y` on two `Int`s is `IAdd`. `Flow.Add` defines `add` for `Int` as
//! `x + y`, so a call of that method is the same instruction, which is how a
//! generic function copied for `Int` gets it back.

use std::collections::HashMap;

use super::CorePrimOp;
use crate::{
    shared::class_prelude::is_class_prelude_module,
    syntax::{Identifier, interner::Interner, type_expr::TypeExpr},
    types::{
        class_env::{ClassEnv, DictSlot, dictionary_name},
        evidence::operator_method_name,
    },
};

/// What is known of the types an operator works on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operands {
    Int,
    Float,
    /// Another type, or one that isn't known: the instruction looks at the
    /// values.
    Other,
}

/// The instruction `operator` is on `operands`, or `None` for an operator that
/// is no instruction.
pub(crate) fn instruction(operator: &str, operands: Operands) -> Option<CorePrimOp> {
    use CorePrimOp::*;
    let (int, float, other) = match operator {
        "+" => (IAdd, FAdd, Add),
        "-" => (ISub, FSub, Sub),
        "*" => (IMul, FMul, Mul),
        "/" => (IDiv, FDiv, Div),
        "%" => (IMod, Mod, Mod),
        "==" => (ICmpEq, FCmpEq, Eq),
        "!=" => (ICmpNe, FCmpNe, NEq),
        "<" => (ICmpLt, FCmpLt, Lt),
        "<=" => (ICmpLe, FCmpLe, Le),
        ">" => (ICmpGt, FCmpGt, Gt),
        ">=" => (ICmpGe, FCmpGe, Ge),
        "++" => (Concat, Concat, Concat),
        _ => return None,
    };
    Some(match operands {
        Operands::Int => int,
        Operands::Float => float,
        Operands::Other => other,
    })
}

/// What a slot of a built-in type's dictionary holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuiltinSlot {
    /// A method that is an operator's instruction.
    Instruction(CorePrimOp),
    /// A superclass's dictionary, for the same type.
    Dictionary(Identifier),
    /// Any other method.
    Method,
}

/// The dictionaries of the library's own instances for the built-in types, by
/// name. They are known even in a module that holds no definition of them.
#[derive(Debug, Clone, Default)]
pub struct BuiltinDictionaries(HashMap<Identifier, Vec<BuiltinSlot>>);

impl BuiltinDictionaries {
    pub(crate) fn from_class_env(class_env: &ClassEnv, interner: &Interner) -> Self {
        let is_library = |module: Option<Identifier>| {
            module.is_some_and(|module| is_class_prelude_module(interner.resolve(module)))
        };
        let mut dictionaries = HashMap::new();
        for instance in &class_env.instances {
            let class = instance.class_id;
            let [TypeExpr::Named { name, args, .. }] = instance.type_args.as_slice() else {
                continue;
            };
            let operands = match interner.resolve(*name) {
                "Int" => Operands::Int,
                "Float" => Operands::Float,
                "String" | "Bool" | "Unit" => Operands::Other,
                _ => continue,
            };
            if !args.is_empty()
                || !is_library(instance.instance_module.as_identifier())
                || !is_library(class.module.as_identifier())
            {
                continue;
            }
            let dictionary =
                |class| interner.lookup(&dictionary_name(class, &instance.type_key, interner));
            let slot = |slot| match slot {
                DictSlot::Superclass(class) => {
                    dictionary(class).map_or(BuiltinSlot::Method, BuiltinSlot::Dictionary)
                }
                DictSlot::Method(method) => method_operator(interner.resolve(method))
                    .and_then(|operator| instruction(operator, operands))
                    .map_or(BuiltinSlot::Method, BuiltinSlot::Instruction),
            };
            if let (Some(name), Some(layout)) =
                (dictionary(class), class_env.dictionary_layout(class))
            {
                dictionaries.insert(name, layout.into_iter().map(slot).collect());
            }
        }
        Self(dictionaries)
    }

    /// Slot `index` of the dictionary `name`, if that is one of these.
    pub(crate) fn slot(&self, name: Identifier, index: usize) -> Option<BuiltinSlot> {
        self.0.get(&name)?.get(index).copied()
    }

    pub(crate) fn contains(&self, name: Identifier) -> bool {
        self.0.contains_key(&name)
    }
}

/// The dictionary `name`, applied to the dictionaries `args`, written out. Two
/// with the same text are the same dictionary.
pub(crate) fn dictionary_key(name: Identifier, args: &[String]) -> String {
    format!("{}({})", name.as_u32(), args.join(","))
}

/// The operator written for the class method `method`.
fn method_operator(method: &str) -> Option<&'static str> {
    const OPERATORS: [&str; 11] = ["+", "-", "*", "/", "==", "!=", "<", "<=", ">", ">=", "++"];
    OPERATORS.into_iter().find(|operator| operator_method_name(operator) == Some(method))
}
