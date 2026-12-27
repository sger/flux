//! Derived `Eq` instances, and which `Eq` instances the built-in comparison
//! stands in for.
//!
//! `==` on two values is one instruction that compares them part by part. It
//! gives the same answer as the instances in `Flow.Eq`, and as a derived one
//! whose fields all have such instances, so an operator on those types stays
//! that instruction. An instance someone wrote may answer differently, and then
//! so may the derived instance of a type with a field of that type: those are
//! marked [`InstanceDef::own_comparison`], and are called.

use std::collections::{HashMap, HashSet};

use crate::{
    ast::{
        expand_type_aliases::expand_type,
        fold::{self, Folder},
    },
    source::position::Span,
    syntax::{
        Identifier,
        block::Block,
        data_variant::DataVariant,
        expression::Expression,
        interner::Interner,
        statement::{Statement, TypeAliasDecl},
        type_expr::TypeExpr,
    },
    types::{
        class_dispatch::parse_generated_body_with_params,
        class_env::{ClassEnv, InstanceDef, InstanceOrigin},
        class_id::{ClassId, ModulePath},
    },
};

/// The variants of the `data` types a unit declares, by module and name, with
/// type aliases replaced in their fields.
pub struct DataTypes {
    variants: HashMap<(ModulePath, Identifier), Vec<DataVariant>>,
}

impl DataTypes {
    pub fn declared_in(statements: &[Statement]) -> Self {
        let mut aliases = HashMap::new();
        let mut variants = HashMap::new();
        collect(statements, ModulePath::EMPTY, &mut aliases, &mut variants);
        if !aliases.is_empty() {
            for field in variants.values_mut().flatten().flat_map(|variant| &mut variant.fields) {
                // Reported when the program's own aliases are replaced.
                expand_type(field, &aliases, "", &mut Vec::new());
            }
        }
        Self { variants }
    }

    /// The variants of the type `instance` is for, if this unit declares it.
    pub fn of_instance(&self, instance: &InstanceDef) -> Option<&[DataVariant]> {
        let TypeExpr::Named { name, .. } = instance.type_args.first()? else {
            return None;
        };
        self.variants.get(&(instance.head_module(0), *name)).map(Vec::as_slice)
    }
}

fn collect(
    statements: &[Statement],
    module: ModulePath,
    aliases: &mut HashMap<Identifier, TypeAliasDecl>,
    variants: &mut HashMap<(ModulePath, Identifier), Vec<DataVariant>>,
) {
    for statement in statements {
        match statement {
            Statement::Data { name, variants: declared, .. } => {
                variants.insert((module, *name), declared.clone());
            }
            Statement::TypeAlias(alias) => {
                aliases.insert(alias.name, alias.clone());
            }
            Statement::Module { name, body, .. } => {
                let module = ModulePath::from_identifier(*name);
                collect(&body.statements, module, aliases, variants);
            }
            _ => {}
        }
    }
}

/// How two values of a type are compared.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Comparison {
    /// The type has no `Eq` instance, as a function has none.
    NoInstance,
    /// Its instance gives the built-in comparison's answer.
    BuiltIn,
    /// Its instance may give another answer.
    Own,
}

impl InstanceDef {
    /// Whether a `deriving` clause that was accepted produced it. `instance`
    /// blocks have a place in the source and methods.
    fn is_derived(&self) -> bool {
        self.origin == InstanceOrigin::Declared
            && self.span == Span::default()
            && self.method_names.is_empty()
    }
}

impl ClassEnv {
    /// Mark the derived `Eq` instances of the types `statements` declares whose
    /// answer may differ from the built-in comparison's.
    ///
    /// `imported` are the instances in scope this environment doesn't hold.
    pub fn mark_own_comparisons(
        &mut self,
        statements: &[Statement],
        imported: &[InstanceDef],
        interner: &Interner,
    ) {
        let data = DataTypes::declared_in(statements);
        // A type may contain itself through another one, so an instance is
        // marked until none is left to mark.
        loop {
            let newly_own: Vec<usize> = self
                .instances
                .iter()
                .enumerate()
                .filter(|(_, instance)| {
                    !instance.own_comparison
                        && instance.is_derived()
                        && interner.resolve(instance.class_name) == "Eq"
                })
                .filter(|(_, instance)| {
                    data.of_instance(instance).into_iter().flatten().any(|variant| {
                        variant.fields.iter().any(|field| {
                            let class = instance.class_id;
                            self.comparison(class, field, imported, interner) == Comparison::Own
                        })
                    })
                })
                .map(|(index, _)| index)
                .collect();
            if newly_own.is_empty() {
                return;
            }
            for index in newly_own {
                self.instances[index].own_comparison = true;
            }
        }
    }

    /// How two values of type `ty` are compared by `class`, which is an `Eq`.
    fn comparison(
        &self,
        class: ClassId,
        ty: &TypeExpr,
        imported: &[InstanceDef],
        interner: &Interner,
    ) -> Comparison {
        // The instance's context has an `Eq` for each of the type's parameters.
        if let TypeExpr::Named { name, args, .. } = ty
            && args.is_empty()
            && Self::is_instance_type_var(*name, interner)
        {
            return Comparison::BuiltIn;
        }
        let found = self.instances.iter().chain(imported).find_map(|instance| {
            let [head] = instance.type_args.as_slice() else {
                return None;
            };
            let mut subst = HashMap::new();
            (instance.class_id == class
                && Self::match_instance_head(head, ty, &mut subst, interner))
            .then_some((instance, subst))
        });
        let Some((instance, subst)) = found else {
            return Comparison::NoInstance;
        };
        let mut own = instance.own_comparison;
        for (index, constraint) in instance.context.iter().enumerate() {
            let [TypeExpr::Named { name, .. }] = constraint.type_args.as_slice() else {
                continue;
            };
            let Some(arg) = subst.get(name).filter(|_| instance.context_class(index) == class)
            else {
                continue;
            };
            match self.comparison(class, arg, imported, interner) {
                Comparison::NoInstance => return Comparison::NoInstance,
                Comparison::BuiltIn => {}
                Comparison::Own => own = true,
            }
        }
        if own { Comparison::Own } else { Comparison::BuiltIn }
    }
}

/// The body of `eq`, or of `neq`, that compares two values of a type with
/// `variants` field by field.
///
/// `==` on the whole value would be this instance's own `eq` again. On a field
/// it is the field's instance, found by its type like any other operator's.
pub fn field_by_field_body(
    variants: &[DataVariant],
    instance: &InstanceDef,
    negated: bool,
    class_env: &ClassEnv,
    interner: &mut Interner,
) -> Option<Block> {
    if variants.is_empty() {
        return None;
    }
    // The last arm would be unreachable after a type's only variant.
    let otherwise = if variants.len() > 1 { ", _ -> false" } else { "" };
    let mut built_in = HashSet::new();
    let mut arms = Vec::new();
    for (tag, variant) in variants.iter().enumerate() {
        let names = |prefix: &str| -> Vec<String> {
            (0..variant.fields.len()).map(|index| format!("__{prefix}{tag}_{index}")).collect()
        };
        let (left, right) = (names("f"), names("g"));
        let mut equal = Vec::new();
        for ((l, r), field) in left.iter().zip(&right).zip(&variant.fields) {
            let how = class_env.comparison(instance.class_id, field, &[], interner);
            equal.push(if how == Comparison::NoInstance {
                built_in.insert(interner.intern(l));
                format!("Some({l}) == Some({r})")
            } else {
                format!("{l} == {r}")
            });
        }
        let equal = if equal.is_empty() { "true".to_string() } else { equal.join(" && ") };
        arms.push(format!(
            "{} -> match __x1 {{ {} -> {equal}{otherwise} }}",
            pattern(variant, &left, interner),
            pattern(variant, &right, interner),
        ));
    }
    let body = format!("match __x0 {{ {} }}", arms.join(", "));
    let body = if negated { format!("!({body})") } else { body };
    let block = parse_generated_body_with_params(&body, 2, interner)?;
    Some(BuiltInComparisons { fields: built_in }.fold_block(block))
}

/// The pattern for `variant` that names its fields `binders`.
fn pattern(variant: &DataVariant, binders: &[String], interner: &Interner) -> String {
    let constructor = interner.resolve(variant.name);
    match &variant.field_names {
        Some(names) => {
            let fields: Vec<_> = names
                .iter()
                .zip(binders)
                .map(|(name, binder)| format!("{}: {binder}", interner.resolve(*name)))
                .collect();
            format!("{constructor} {{ {} }}", fields.join(", "))
        }
        None if binders.is_empty() => constructor.to_string(),
        None => format!("{constructor}({})", binders.join(", ")),
    }
}

/// Takes the place in the source from the comparisons of `fields`, whose types
/// have no instance: a function has none. The solver reports a predicate it
/// can't answer only where there is a place to report it, so these stay the
/// built-in comparison. That one takes a function or a map only as a part of
/// another value, so each is compared inside a `Some`.
struct BuiltInComparisons {
    fields: HashSet<Identifier>,
}

impl Folder for BuiltInComparisons {
    fn fold_expr(&mut self, expr: Expression) -> Expression {
        let mut expr = fold::fold_expr(self, expr);
        if let Expression::Infix { left, span, .. } = &mut expr
            && let Expression::Some { value, .. } = left.as_ref()
            && let Expression::Identifier { name, .. } = value.as_ref()
            && self.fields.contains(name)
        {
            *span = Span::default();
        }
        expr
    }
}
