//! What an instance's dictionary holds for its class's superclasses.
//!
//! A dictionary leads with one of each direct superclass, at the instance's
//! own types. Both of the places that build dictionaries ask here: the Core
//! pass that defines the ones a program names, and the VM for the instances
//! of a module it reads from the cache.

use std::collections::HashMap;

use crate::{
    ast::type_infer::constraint::SchemeConstraint,
    syntax::{interner::Interner, type_expr::TypeExpr},
    types::{
        TypeVarId,
        assoc_type::normalize_associated_types,
        class_disposition::InstanceKey,
        class_env::{ClassDef, ClassEnv, InstanceDef},
        class_id::ClassId,
        class_solver::superclass_evidence,
        infer_type::InferType,
        translate::{DictArg, evidence_to_arg},
        type_env::TypeEnv,
        type_subst::TypeSubst,
    },
};

/// The types an instance's declaration names.
pub struct InstanceTypes {
    /// Its type variables, which stand for the types in the rest.
    pub vars: Vec<TypeVarId>,
    /// The types it is for. One that doesn't convert is a variable `vars`
    /// doesn't have.
    pub head: Vec<InferType>,
    /// The predicates of its context.
    pub context: Vec<SchemeConstraint>,
}

impl InstanceTypes {
    pub fn of(instance: &InstanceDef, class_env: &ClassEnv, interner: &Interner) -> Self {
        let mut names = Vec::new();
        let context_args = instance.context.iter().flat_map(|constraint| &constraint.type_args);
        for ty in instance.type_args.iter().chain(context_args) {
            ClassEnv::collect_type_vars(ty, interner, &mut names);
        }
        let vars: HashMap<_, _> = names.into_iter().zip(0..).collect();
        let convert = |ty: &TypeExpr| match TypeEnv::infer_type_from_type_expr(ty, &vars, interner)
        {
            Some(ty) => normalize_associated_types(&ty, class_env, interner),
            None => InferType::Var(TypeVarId::MAX),
        };
        let mut ids: Vec<_> = vars.values().copied().collect();
        ids.sort_unstable();
        Self {
            vars: ids,
            head: instance.type_args.iter().map(convert).collect(),
            context: instance
                .context
                .iter()
                .enumerate()
                .map(|(index, constraint)| SchemeConstraint {
                    class_name: constraint.class_name,
                    class_id: instance.context_class(index),
                    type_args: constraint.type_args.iter().map(convert).collect(),
                    index: None,
                })
                .collect(),
        }
    }
}

/// The dictionary of each direct superclass of `instance`'s class, `types`
/// being the instance's. A [`DictArg::Param`] is a dictionary of its context,
/// by position.
///
/// @KI-313: The solver says how each follows from the context, as it does for
/// a call. A context predicate of the same class may be at another type:
/// `instance Base<a> => Mid<List<a>>` is given a `Base<a>` and owes a
/// `Base<List<a>>`.
///
/// `None` when one doesn't follow. The dictionary then can't be built, since
/// leaving the slot out would move the ones after it.
pub fn superclass_dictionaries(
    instance: &InstanceDef,
    types: &InstanceTypes,
    class_env: &ClassEnv,
    interner: &Interner,
) -> Option<Vec<DictArg>> {
    let class_def = class_env.lookup_class_by_id(instance.class_id)?;
    let superclasses = class_def.superclass_class_ids.iter().zip(&class_def.superclasses);
    superclasses
        .map(|(&superclass, constraint)| {
            let evidence = superclass_args(class_def, &constraint.type_args, &types.head, interner)
                .and_then(|args| {
                    superclass_evidence(superclass, &args, &types.context, class_env, interner)
                });
            let arg = evidence
                .and_then(|evidence| evidence_to_arg(&evidence, &|given| Some(given.index.into())));
            match arg {
                Some(DictArg::None) | None => {
                    same_head_dictionary(superclass, instance, types, class_env)
                }
                arg => arg,
            }
        })
        .collect()
}

/// The dictionary of the instance of `superclass` with `instance`'s head, if
/// it needs nothing: for a marker, and for a head another module's types were
/// resolved differently in.
fn same_head_dictionary(
    superclass: ClassId,
    instance: &InstanceDef,
    types: &InstanceTypes,
    class_env: &ClassEnv,
) -> Option<DictArg> {
    let found = class_env.superclass_instance(superclass, instance)?;
    found.context.is_empty().then(|| DictArg::Global {
        instance: InstanceKey {
            class_id: superclass,
            head_type_args: types.head.clone(),
            dict_type_key: found.type_key.clone(),
            own_comparison: found.own_comparison,
        },
    })
}

/// What `args`, which `class_def`'s declaration applies a superclass to, are
/// when `class_def` is at `head`.
fn superclass_args(
    class_def: &ClassDef,
    args: &[TypeExpr],
    head: &[InferType],
    interner: &Interner,
) -> Option<Vec<InferType>> {
    // Numbered from the top, away from the variables `head` mentions.
    let vars: HashMap<_, _> =
        class_def.type_params.iter().copied().zip((0..TypeVarId::MAX).rev()).collect();
    let mut subst = TypeSubst::empty();
    for (param, ty) in class_def.type_params.iter().zip(head) {
        subst.insert(vars[param], ty.clone());
    }
    args.iter()
        .map(|arg| TypeEnv::infer_type_from_type_expr(arg, &vars, interner))
        .map(|arg| Some(arg?.apply_type_subst(&subst)))
        .collect()
}
