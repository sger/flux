//! The quantification decision.
//!
//! GHC's `decideQuantification` (`compiler/GHC/Tc/Solver.hs`): one function
//! that settles, together, *which type variables a binding quantifies* and
//! *which predicates it retains as its context*. The two answers are one
//! answer — a predicate is retained precisely because it mentions a variable
//! that was quantified — so deriving them apart is how they drift.
//!
//! Before proposal 0186 the quantified set was recomputed at four sites: twice
//! inside this module and once in each of `generalize` /
//! `generalize_with_constraints`, which rebuilt it from the type and the
//! environment after the fact. [`decide_quantification`] computes it once and
//! hands it out; [`Quantified::into_scheme`] builds the scheme from that exact
//! set rather than re-deriving a set that merely ought to match.

use std::collections::HashSet;

use crate::{
    ast::type_infer::constraint::{
        SchemeConstraint, WantedClassConstraint, WantedClassConstraintOrigin,
    },
    diagnostics::{
        Diagnostic, DiagnosticBuilder,
        compiler_errors::{AMBIGUOUS_TYPE_VARIABLE, UNDETERMINED_CLASS_PARAMETER},
        diagnostic_for,
    },
    syntax::interner::Interner,
    types::{
        TypeVarId,
        class_defaulting::{apply_wanted_constraints_subst, build_numeric_default_subst},
        class_disposition::{Disposition, DispositionedConstraint, SolveOutcome, SolveScope},
        class_env::ClassEnv,
        class_solver::{solve_class_constraints_dispositioned, split},
        infer_type::InferType,
        scheme::Scheme,
        type_subst::TypeSubst,
    },
};

/// Immutable inputs to [`decide_quantification`].
#[derive(Clone, Copy)]
pub struct QuantifySpec<'a> {
    /// The binding's type as inferred, before the current substitution is
    /// applied.
    pub infer_type: &'a InferType,
    /// Variables free in the enclosing environment. These are monomorphic
    /// here — something outside may still constrain them — so they are never
    /// quantified.
    pub env_free_vars: &'a HashSet<TypeVarId>,
    /// Every predicate this binding owns, in the order the solver was handed
    /// them.
    pub constraints: &'a [WantedClassConstraint],
    pub current_subst: &'a TypeSubst,
    pub class_env: Option<&'a ClassEnv>,
    pub interner: &'a Interner,
    /// Whether the monomorphism restriction applies — see
    /// [`monomorphism_restriction`].
    pub restriction: MonoRestriction,
    /// Whether the signature writes the binding's class constraints, which
    /// then are all that it may need.
    pub is_context_declared: bool,
    /// Whether the binding is a method of an instance, whose dictionary
    /// parameters are that instance's context.
    pub is_instance_method: bool,
}

/// The single decision: what this binding quantifies, and over what context.
#[derive(Debug)]
pub struct Quantified {
    /// The binding's type after substitution and numeric defaulting.
    pub infer_type: InferType,
    /// The variables quantified, sorted. Every other answer here is derived
    /// from this set, and [`Quantified::into_scheme`] uses it verbatim.
    pub forall: Vec<TypeVarId>,
    /// The predicates retained as the binding's context.
    pub scheme_constraints: Vec<SchemeConstraint>,
    /// Substitution produced by numeric defaulting. Callers compose this into
    /// the inference context's substitution so downstream expressions see the
    /// defaulted types (see `InferCtx::finalize_binding`).
    pub default_subst: TypeSubst,
    pub diagnostics: Vec<Diagnostic>,
    /// The outcome assigned to every wanted predicate this binding owns
    /// (Proposal 0179 Stage 3). Exactly one entry per supplied constraint, so
    /// no obligation can go unaccounted for.
    pub dispositions: Vec<DispositionedConstraint>,
}

impl Quantified {
    /// Build the binding's scheme from the decision, without re-deriving it.
    ///
    /// A constraint whose variables are not all quantified here is dropped: it
    /// is either already discharged against an instance or deferred to the
    /// enclosing scope, and in neither case can a caller of *this* binding be
    /// asked for it.
    pub fn into_scheme(self) -> Scheme {
        let forall_set: HashSet<TypeVarId> = self.forall.iter().copied().collect();
        let constraints = self
            .scheme_constraints
            .into_iter()
            .filter(|c| {
                c.type_args.iter().flat_map(InferType::free_vars).all(|v| forall_set.contains(&v))
            })
            .collect();
        Scheme { forall: self.forall, constraints, infer_type: self.infer_type }
    }
}

/// Decide what one binding quantifies.
///
/// Behavior:
/// - Apply the current substitution to the binding type and wanted constraints.
/// - Default truly ambiguous single-parameter `Num` variables to `Int`.
///   One in the binding's type or in the scope around it is not ambiguous.
/// - Compute the quantified set **once**, from the defaulted type.
/// - Partition the predicates against that set (THIH's `split`) and reduce the
///   retained side to a minimal head-normal context.
pub fn decide_quantification(spec: QuantifySpec<'_>) -> Quantified {
    let resolved_type = spec.infer_type.apply_type_subst(spec.current_subst);
    let resolved_constraints = apply_wanted_constraints_subst(spec.constraints, spec.current_subst);
    let mut public_vars: HashSet<TypeVarId> =
        resolved_type.free_vars().difference(spec.env_free_vars).copied().collect();
    add_indexed_elements(&mut public_vars, &resolved_constraints, spec.env_free_vars);

    // @KI-325: a type of the scope around the binding is not ambiguous here.
    // In `fn square(x) { let y = x * x; y }` the `let` can't tell what `x` is,
    // but the callers of `square` can.
    let mut settled_elsewhere = public_vars;
    settled_elsewhere.extend(spec.env_free_vars);
    let default_subst = build_numeric_default_subst(
        &resolved_constraints,
        &settled_elsewhere,
        spec.class_env,
        spec.interner,
    );
    let finalized_type = resolved_type.apply_type_subst(&default_subst);
    let finalized_constraints =
        apply_wanted_constraints_subst(&resolved_constraints, &default_subst);

    // The one derivation of the quantified set. Everything below reads it.
    let mut quantified: HashSet<TypeVarId> =
        finalized_type.free_vars().difference(spec.env_free_vars).copied().collect();
    add_indexed_elements(&mut quantified, &finalized_constraints, spec.env_free_vars);

    // A field predicate never justifies quantification: it *pins* its receiver.
    // A tuple-projection predicate (`pair.0`, proposal 0185 stage 5) says the
    // same thing about the same receiver and is pinned for the same reason.
    //
    // `fn label(r) { r.name }` raises `__field.name<R, T>` (proposal 0184).
    // Quantifying `R` would make the binding polymorphic in a receiver whose
    // field cannot be looked up until some caller says what it is — and, having
    // been quantified, the predicate is discharged nowhere and the E490 that
    // should be reported at the access is silently lost. That is what happened
    // the first time generalization was widened to unannotated functions.
    //
    // Removing the receiver's variables from the quantifiable set leaves the
    // predicate over a monomorphic variable, so `split` defers it to the
    // enclosing scope and the whole-program solve
    // (`discharge_field_predicates`) either determines it from a call site or
    // reports it.
    for constraint in &finalized_constraints {
        if !matches!(
            constraint.origin,
            WantedClassConstraintOrigin::FieldAccess
                | WantedClassConstraintOrigin::TupleProjection { .. }
        ) {
            continue;
        }
        // Only while the receiver is still *unknown*. The pin exists to stop a
        // binding generalizing over a receiver nothing can determine; once the
        // receiver has resolved to a structure it is determined, the predicate
        // is dischargeable, and pinning only strips that structure's variables
        // from the quantified set.
        //
        // Those variables can belong to an enclosing signature.
        // `Flow.Array.sort_by<a, b: Ord>` compares `pair.0` in a nested helper;
        // by the time the predicate floats out to `sort_by`, its receiver has
        // resolved to `(b, a)`. Pinning it there removed `b`, and `sort_by`'s
        // own declared `Ord<b>` was then reported as an ambiguity in a
        // signature that plainly determines it.
        let Some(receiver) = constraint.type_args.first() else {
            continue;
        };
        if !matches!(receiver, InferType::Var(_)) {
            continue;
        }
        for arg in &constraint.type_args {
            for var in arg.free_vars() {
                quantified.remove(&var);
            }
        }
    }

    // The monomorphism restriction (Haskell Report §4.5.5; GHC's
    // `decideMonoTyVars`): a restricted binding does not quantify a variable
    // its *inferred* context constrains. It cannot take a dictionary parameter,
    // so quantifying the variable but not the predicate left the predicate
    // over a variable no use would ever fix (`let add = \(x, y) -> x + y`),
    // and quantifying both gave every use its own type (`let ch =
    // Channel.make(5)`, whose `recv(ch)` never learnt what `send(ch, 4)` sent).
    // Left monomorphic, `split` defers the predicate to the enclosing scope,
    // where the uses determine it. A written bound still quantifies.
    if spec.restriction == MonoRestriction::Restricted {
        for constraint in &finalized_constraints {
            if constraint.origin == WantedClassConstraintOrigin::ExplicitBound
                || constraint.index_key().is_some()
            {
                continue;
            }
            for var in constraint.type_args.iter().flat_map(InferType::free_vars) {
                quantified.remove(&var);
            }
        }
    }
    remove_shared_indexes(&mut quantified, &finalized_constraints);
    let quantified = quantified;

    let outcome = spec
        .class_env
        .map(|env| {
            solve_class_constraints_dispositioned(
                &finalized_constraints,
                SolveScope::Binding,
                env,
                spec.interner,
            )
        })
        .unwrap_or_default();
    let mut diagnostics: Vec<Diagnostic> = outcome.diagnostics().cloned().collect();

    let scheme_constraints = collect_scheme_constraints(&finalized_constraints, &quantified, &spec);
    let dispositions = mark_generalized(outcome, &scheme_constraints);

    // A declared bound over a variable this signature never mentions cannot be
    // discharged by any caller (Haskell Report §4.3.4).
    diagnostics.extend(ambiguous_bound_diagnostics(
        &finalized_constraints,
        &quantified,
        spec.env_free_vars,
        spec.interner,
    ));

    // Quantifier order is stable for reproducible diagnostics and tests.
    let mut forall: Vec<TypeVarId> = quantified.into_iter().collect();
    forall.sort_unstable();

    Quantified {
        infer_type: finalized_type,
        forall,
        scheme_constraints,
        default_subst,
        diagnostics,
        dispositions,
    }
}

/// Add to `vars` the variables that an index predicate settles once its
/// collection, whose own are all in `vars`, is known: `fn has_first(xs)` is
/// generic over the element too, though its type doesn't mention it.
fn add_indexed_elements(
    vars: &mut HashSet<TypeVarId>,
    constraints: &[WantedClassConstraint],
    env_free_vars: &HashSet<TypeVarId>,
) {
    loop {
        let before = vars.len();
        for constraint in constraints.iter().filter(|c| c.index_key().is_some()) {
            let collection = constraint.type_args[0].free_vars();
            if !collection.is_empty() && collection.is_subset(vars) {
                let rest = constraint.type_args[1..].iter().flat_map(InferType::free_vars);
                vars.extend(rest.filter(|var| !env_free_vars.contains(var)));
            }
        }
        if vars.len() == before {
            return;
        }
    }
}

/// Take out of `quantified` the variables of an index predicate that has
/// another one outside it. Such a predicate can't go on the scheme, and a
/// caller's copy of some of its types would no longer be tied to the rest.
fn remove_shared_indexes(
    quantified: &mut HashSet<TypeVarId>,
    constraints: &[WantedClassConstraint],
) {
    loop {
        let before = quantified.len();
        for constraint in constraints.iter().filter(|c| c.index_key().is_some()) {
            // A known collection's predicate is solved, so it ties nothing.
            if !matches!(constraint.type_args[0], InferType::Var(_)) {
                continue;
            }
            let vars: HashSet<TypeVarId> =
                constraint.type_args.iter().flat_map(InferType::free_vars).collect();
            if !vars.is_subset(quantified) {
                quantified.retain(|var| !vars.contains(var));
            }
        }
        if quantified.len() == before {
            return;
        }
    }
}

/// Reconcile the solver's outcome with the constraints generalization kept.
///
/// A predicate the solver left `Stuck` because it was still polymorphic is
/// not undecided if this binding went on to quantify it — it was
/// generalized, and its obligation now transfers to every call site. Marking
/// it here keeps the two halves of the decision consistent while they remain
/// separate functions.
fn mark_generalized(
    outcome: SolveOutcome,
    scheme_constraints: &[SchemeConstraint],
) -> Vec<DispositionedConstraint> {
    outcome
        .dispositions
        .into_iter()
        .map(|mut entry| {
            if matches!(entry.disposition, Disposition::Stuck { .. })
                && let Some(scheme_constraint) = scheme_constraints.iter().find(|candidate| {
                    candidate.class_id == entry.wanted.class_id
                        && candidate.type_args == entry.wanted.type_args
                })
            {
                entry.disposition =
                    Disposition::Generalized { scheme_constraint: scheme_constraint.clone() };
            }
            entry
        })
        .collect()
}

/// Whether a binding's obligations can be passed as dictionary parameters.
///
/// Dictionary parameters belong to definitions (`fn` statements), and their
/// callers pass them from evidence. A `let`-bound lambda inside a function
/// body is a `CoreExpr::Let`, not a definition, so a dictionary parameter
/// added to its scheme would never be supplied by its callers and the call
/// would fail with an arity mismatch at runtime.
///
/// Until elaboration reaches nested bindings, only definitions retain
/// dictionary-carrying obligations. This is a deliberate, narrow restriction
/// on *which* obligations become dictionary parameters, not a return to
/// dropping them: a `let` binding whose obligation cannot be discharged is
/// still reported by the solver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonoRestriction {
    /// The binding quantifies the context it inferred; elaboration rewrites
    /// its call sites to pass the dictionaries.
    Generalize,
    /// The binding does not quantify an *inferred* context: elaboration cannot
    /// give it a dictionary parameter, so such a predicate floats to the
    /// enclosing scope instead. A written bound still quantifies — a complete
    /// signature overrides the restriction.
    Restricted,
}

/// Decide whether the monomorphism restriction applies to a binding group.
///
/// The Haskell Report's rule, by arity: a binding with parameters is a
/// function and generalizes; a nullary binding is a value whose context
/// cannot be re-elaborated per use, and is restricted. A complete signature
/// overrides both — the programmer wrote the type, so it is the type.
///
/// Taking `arity` from the *group* rather than from a member is deliberate:
/// one member's `forall` must not mention a variable another member left free.
pub fn monomorphism_restriction(arity: usize, has_complete_signature: bool) -> MonoRestriction {
    if has_complete_signature || arity > 0 {
        MonoRestriction::Generalize
    } else {
        MonoRestriction::Restricted
    }
}

/// Determine which obligations this binding retains on its scheme.
///
/// This is THIH's `split`: predicates are *partitioned* by whether their
/// variables are quantified here, rather than filtered by a list of ad-hoc
/// conditions. A partition cannot discard, which is what makes Proposal 0179
/// Goal 2 ("never silently discarded") structural rather than a property that
/// has to be separately maintained.
///
/// Every predicate mentioning a variable this binding quantifies is retained,
/// regardless of how it was emitted or which class it names. The four
/// pre-Stage-3 escape hatches this replaces each dropped real obligations:
///
/// - operator-derived predicates were discarded outright, so
///   `fn double<a>(x: a) -> a { x + x }` generalized without `Num<a>` and
///   accepted `double("ab")`;
/// - structured predicates over built-in classes were discarded, losing
///   `Eq<List<a>>`;
/// - deduplication keyed only on bare type variables, so `C<List<a>>` and
///   `C<Option<a>>` collided and one was lost;
/// - retention required all arguments to be bare variables, so anything else
///   vanished.
fn collect_scheme_constraints(
    constraints: &[WantedClassConstraint],
    quantified: &HashSet<TypeVarId>,
    spec: &QuantifySpec<'_>,
) -> Vec<SchemeConstraint> {
    let (_deferred, retained) = split(constraints, spec.env_free_vars, quantified);

    // A signature that names its context owns it. GHC's `decideQuantification`
    // calls this case (P2) in Note [Constraints in partial type signatures]:
    // "Quantify over psig_theta: the user has explicitly specified the entire
    // context. That may mean we have an unsolved residual constraint (Ix a)
    // arising from the RHS of the function. But so be it."
    //
    // Inferring the rest instead is how `fn cmp<a: MyEq>` whose body needs
    // `MyOrd<a>` came to compile: the predicate was quietly added to the
    // scheme, and the mismatch surfaced at whichever caller used a type
    // without that instance. Leaving it out of the scheme leaves it a wanted
    // inside the binding's scope, where it is reported against the context.
    //
    // A signature that names *no* bound is the other case: nothing was
    // specified, so inference still supplies the context, which is what keeps
    // `fn list_size<a>(value: List<a>)` working.
    let declared_context = spec.is_context_declared;

    let mut result: Vec<SchemeConstraint> = Vec::new();
    for constraint in retained {
        // No signature can name an index predicate, and nobody passes evidence
        // for one, so it is added to a declared context. An instance's method
        // can't ask its callers for it.
        if constraint.index_key().is_some() {
            if spec.is_instance_method {
                continue;
            }
        } else if declared_context
            && constraint.origin != WantedClassConstraintOrigin::ExplicitBound
        {
            continue;
        }
        // Only obligations over variables this binding quantifies become
        // scheme constraints; a fully concrete predicate was already
        // discharged against an instance by the solver.
        let mentions_quantified = constraint
            .type_args
            .iter()
            .flat_map(InferType::free_vars)
            .any(|var| quantified.contains(&var));
        if !mentions_quantified {
            continue;
        }

        // A field or tuple-projection predicate whose receiver has already
        // resolved to a structure is discharged where it was raised. The pin
        // above exists for the opposite case — a receiver nothing here can
        // determine — and such a predicate never reaches this loop, because
        // pinning took its variables out of `quantified`.
        //
        // Retaining a determined one is not merely redundant, it loses the
        // access: a `SchemeConstraint` carries the class and its type
        // arguments, and `TupleProjection`'s index lives in the *origin*, so
        // `emit_scheme_constraints` re-raises `pair.0` at each call site as a
        // bare `SchemeUse` and the whole-program solve then looks for a field
        // literally named `__tuple` — E490 at every caller of
        // `Flow.Array.update_many`. Leaving it off the scheme keeps it in this
        // binding's wanted set, where `discharge_field_predicates` resolves it
        // against the receiver it already has.
        if matches!(
            constraint.origin,
            WantedClassConstraintOrigin::FieldAccess
                | WantedClassConstraintOrigin::TupleProjection { .. }
                | WantedClassConstraintOrigin::Index(_)
        ) && !matches!(constraint.type_args.first(), Some(InferType::Var(_)))
        {
            continue;
        }

        let candidate = SchemeConstraint {
            class_name: constraint.class_name,
            class_id: constraint.class_id,
            type_args: constraint.type_args.clone(),
            index: constraint.index_key(),
        };
        // Deduplicate on the whole predicate, so two distinct structured
        // obligations over the same variable both survive.
        if !result.contains(&candidate) {
            result.push(candidate);
        }
    }

    let Some(class_env) = spec.class_env else {
        return result;
    };
    // @KI-319: an instance's method is given the dictionaries of the instance's
    // context as it is written. Reduced, `S<Option<a>>` was `S<a>`, and the
    // method took the one dictionary for the other.
    if !(spec.is_instance_method && declared_context) {
        result = reduce_to_head_normal_form(result, class_env, spec.interner);
    }
    retain_minimal_by_superclasses(result, class_env)
}

/// Drop a retained predicate that another retained predicate already implies.
///
/// GHC's `mkMinimalBySCs`, called from `decideQuantification`
/// (`compiler/GHC/Tc/Solver.hs`). Keeping both `Monoid<a>` and its superclass
/// `Semigroup<a>` on a scheme asks every caller for two dictionaries when one
/// carries the other: every `Monoid` dictionary holds `Semigroup` evidence in a
/// superclass slot, which is where the body should project it from.
///
/// Only predicates over the *same* type arguments imply one another, so
/// `Monoid<a>` says nothing about `Semigroup<b>`. Superclass cycles are already
/// rejected as E477, so no pair can eliminate each other.
fn retain_minimal_by_superclasses(
    constraints: Vec<SchemeConstraint>,
    class_env: &ClassEnv,
) -> Vec<SchemeConstraint> {
    let implied: Vec<bool> = constraints
        .iter()
        .map(|candidate| {
            constraints.iter().any(|other| {
                other != candidate
                    && other.type_args == candidate.type_args
                    && class_env.superclass_path(other.class_id, candidate.class_id).is_some()
            })
        })
        .collect();

    constraints
        .into_iter()
        .zip(implied)
        .filter_map(|(constraint, is_implied)| (!is_implied).then_some(constraint))
        .collect()
}

/// Whether every argument of `constraint` is headed by a type variable.
///
/// THIH's `inHnf`. A predicate over a bare variable is evidence the caller must
/// supply; one over a *constructed* type — `MyEq<List<a>>` — is evidence an
/// instance provides, and keeping it as a scheme constraint asks the caller for
/// a dictionary that the instance already defines.
fn constraint_is_head_normal(constraint: &SchemeConstraint) -> bool {
    fn head_is_var(ty: &InferType) -> bool {
        match ty {
            InferType::Var(_) => true,
            InferType::HktApp(head, _) => head_is_var(head),
            _ => false,
        }
    }
    constraint.type_args.iter().all(head_is_var)
}

/// Replace each predicate that an instance discharges with the context that
/// instance requires, and drop the duplicates that exposes.
///
/// THIH's `toHnfs`. `instance MyEq<a> => MyEq<List<a>>` reduces `MyEq<List<a>>`
/// to `MyEq<a>`, so an instance method calling a sibling method on its own head
/// no longer carries a second dictionary parameter for a predicate the instance
/// itself satisfies (KI-078).
///
/// A predicate no instance matches is kept unchanged: it may still be
/// discharged by a caller, and rejecting it here would report the same missing
/// instance twice.
fn reduce_to_head_normal_form(
    constraints: Vec<SchemeConstraint>,
    class_env: &ClassEnv,
    interner: &Interner,
) -> Vec<SchemeConstraint> {
    let mut result: Vec<SchemeConstraint> = Vec::new();
    for constraint in constraints {
        let original = constraint.clone();
        for reduced in reduce_one(&original, constraint, class_env, interner, 0) {
            if !result.contains(&reduced) {
                result.push(reduced);
            }
        }
    }
    result
}

/// One reduction step. `original` is the predicate reduction started from, and
/// is what an exhausted budget falls back to.
///
/// A context that grows its argument — `instance C<List<a>> => C<a>` — has no
/// head-normal form, so reduction runs to the budget. Returning the predicate
/// *as expanded at that depth* put a 64-deep nested type on the scheme, which
/// then appeared verbatim in diagnostics. The un-reduced predicate is the
/// honest answer: reduction achieved nothing, so it should change nothing.
fn reduce_one(
    original: &SchemeConstraint,
    constraint: SchemeConstraint,
    class_env: &ClassEnv,
    interner: &Interner,
    depth: usize,
) -> Vec<SchemeConstraint> {
    if depth >= crate::types::class_env::MAX_DICTIONARY_RESOLUTION_DEPTH {
        return vec![original.clone()];
    }
    if constraint_is_head_normal(&constraint) {
        return vec![constraint];
    }

    let Some((instance, subst)) = class_env.resolve_instance_with_subst_by_id(
        constraint.class_id,
        &constraint.type_args,
        interner,
    ) else {
        return vec![constraint];
    };

    let mut context = Vec::new();
    for (index, ctx) in instance.context.iter().enumerate() {
        let Some(type_args) = ctx
            .type_args
            .iter()
            .map(|arg| {
                crate::types::class_env::instantiate_instance_type_expr(arg, &subst, interner)
            })
            .collect::<Option<Vec<_>>>()
        else {
            // A context predicate that cannot be instantiated leaves the
            // original in place rather than dropping an obligation.
            return vec![constraint];
        };
        let Some(class_id) = instance
            .context_class_ids
            .get(index)
            .copied()
            .or_else(|| class_env.unique_class_id(ctx.class_name))
        else {
            return vec![constraint];
        };
        context.push(SchemeConstraint {
            class_name: ctx.class_name,
            class_id,
            type_args,
            index: None,
        });
    }

    context
        .into_iter()
        .flat_map(|ctx| reduce_one(original, ctx, class_env, interner, depth + 1))
        .collect()
}

/// Whether [`ambiguous_uses`] could report any of `constraints`, whatever the
/// environment holds.
///
/// `ambiguous_uses` also applies numeric defaulting, which only replaces
/// variables with types, so it can't judge a constraint this leaves out.
pub(crate) fn may_have_ambiguous_uses(
    constraints: &[WantedClassConstraint],
    current_subst: &TypeSubst,
    class_env: Option<&ClassEnv>,
) -> bool {
    class_env.is_some_and(|class_env| {
        apply_wanted_constraints_subst(constraints, current_subst)
            .iter()
            .any(|c| is_judged_for_ambiguity(c, class_env))
    })
}

/// Whether [`ambiguous_uses`] judges `constraint`, whose substitution is
/// already applied. Its documentation says why the others are left out.
fn is_judged_for_ambiguity(constraint: &WantedClassConstraint, class_env: &ClassEnv) -> bool {
    !matches!(
        constraint.origin,
        WantedClassConstraintOrigin::ExplicitBound | WantedClassConstraintOrigin::InferredOperator
    ) && !is_projection(constraint)
        // A predicate the call fixed in part (`Convert<Int, ?b>`) is the
        // solver's: improved from a sole candidate, or E459 with the
        // candidates named, or E444. Only one with nothing fixed is judged.
        && constraint.type_args.iter().all(|arg| matches!(arg, InferType::Var(_)))
        && class_env
            .lookup_class_by_id(constraint.class_id)
            .is_some_and(|class| !class.methods.is_empty())
}

/// Whether `constraint` came from reading a field, a tuple element or an
/// element of a collection.
fn is_projection(constraint: &WantedClassConstraint) -> bool {
    matches!(
        constraint.origin,
        WantedClassConstraintOrigin::FieldAccess
            | WantedClassConstraintOrigin::TupleProjection { .. }
            | WantedClassConstraintOrigin::Index(_)
    )
}

/// Diagnostics for declared bounds whose variables no call can determine.
///
/// Implements the Haskell Report 4.3.4 ambiguity rule (Proposal 0179 Stage 4).
///
/// A bound is ambiguous when it constrains a variable that appears neither in
/// the binding's own type nor in the enclosing environment: instantiating the
/// signature at a call site leaves that variable free, so nothing selects an
/// instance for it.
///
/// Restricted to [`WantedClassConstraintOrigin::ExplicitBound`] on purpose.
/// The Report's rule is about *declared signatures*, and an inference-derived
/// predicate over a fresh variable is routinely refined by a later use — the
/// same reason Stage 3 records those as `Stuck` rather than reporting them.
/// GHC is candid that its own ambiguity check is a good-faith warning rather
/// than a proof of uncallability, so under-reporting here is the safe error.
/// The inferred predicates a definition leaves over a variable nothing can
/// determine, as E459 diagnostics, each with the site it was raised at.
///
/// `sort([])` wants `Ord<?e>`. Once the body is inferred and numeric defaulting
/// has run, `?e` is in neither the definition's type nor the environment: no
/// caller can supply it and no later use can fix it, so no instance — and no
/// dictionary — can be chosen. The old lowering guessed `Int`; this reports it
/// instead (0.0.8 plan, rule 4; Haskell Report §4.3.4).
///
/// `constraints` and `binding_type` are taken as inferred; the substitution
/// and the numeric defaulting `decide_quantification` would apply are applied
/// here, so a definition bound at a monotype is judged the same way.
/// `also_determined` holds variables some other binding owns: an unannotated
/// helper bound at a monotype keeps its parameters' variables open for Phase
/// 2 to generalize, which is not ambiguity in the definition around it.
///
/// Not judged:
/// - a marker class, which needs no dictionary whatever the type;
/// - an operator's predicate: an operator left infix lowers to a primitive,
///   which takes no dictionary, so an undetermined type costs nothing there
///   (`[] == []`; `acc + x` in a callback whose callee inference could not
///   type);
/// - a declared bound, which [`ambiguous_bound_diagnostics`] reports;
/// - a field or tuple-projection predicate, which the whole-program solve
///   determines from a use or reports itself — and which determines its
///   result once its receiver is determined, as a functional dependency
///   would;
/// - an unknown class, already E441.
pub(crate) fn ambiguous_uses(
    constraints: &[WantedClassConstraint],
    binding_type: &InferType,
    env_free_vars: &HashSet<TypeVarId>,
    also_determined: &HashSet<TypeVarId>,
    current_subst: &TypeSubst,
    class_env: Option<&ClassEnv>,
    interner: &Interner,
) -> Vec<(WantedClassConstraint, Diagnostic)> {
    let Some(class_env) = class_env else {
        return Vec::new();
    };
    let resolved_type = binding_type.apply_type_subst(current_subst);
    let resolved = apply_wanted_constraints_subst(constraints, current_subst);
    let public_vars: HashSet<TypeVarId> =
        resolved_type.free_vars().difference(env_free_vars).copied().collect();
    let default_subst =
        build_numeric_default_subst(&resolved, &public_vars, Some(class_env), interner);
    let constraints = apply_wanted_constraints_subst(&resolved, &default_subst);

    let mut determined: HashSet<TypeVarId> = resolved_type.free_vars();
    determined.extend(env_free_vars.iter().copied());
    determined.extend(also_determined.iter().copied());
    loop {
        let before = determined.len();
        for c in constraints.iter().filter(|c| is_projection(c)) {
            let Some(receiver) = c.type_args.first() else {
                continue;
            };
            if receiver.free_vars().iter().all(|var| determined.contains(var)) {
                determined.extend(c.type_args.iter().flat_map(InferType::free_vars));
            }
        }
        if determined.len() == before {
            break;
        }
    }

    constraints
        .into_iter()
        .filter(|c| is_judged_for_ambiguity(c, class_env))
        .filter(|c| {
            c.type_args.iter().flat_map(InferType::free_vars).any(|var| !determined.contains(&var))
        })
        .map(|constraint| {
            let diagnostic = undetermined_parameter(&constraint, interner);
            (constraint, diagnostic)
        })
        .collect()
}

/// E459 for a predicate over a type that nothing determines.
pub(crate) fn undetermined_parameter(
    constraint: &WantedClassConstraint,
    interner: &Interner,
) -> Diagnostic {
    let class = interner.resolve(constraint.class_name);
    diagnostic_for(&UNDETERMINED_CLASS_PARAMETER).with_span(constraint.span).with_message(format!(
        "Cannot determine which `{class}` instance this needs: nothing in this definition \
         fixes its type."
    ))
}

fn ambiguous_bound_diagnostics(
    constraints: &[WantedClassConstraint],
    quantified: &HashSet<TypeVarId>,
    env_free_vars: &HashSet<TypeVarId>,
    interner: &Interner,
) -> Vec<Diagnostic> {
    constraints
        .iter()
        .filter(|c| c.origin == WantedClassConstraintOrigin::ExplicitBound)
        .filter_map(|constraint| {
            // Report the position rather than the variable's name: a wanted
            // constraint keeps `InferType`s, and every unresolved variable
            // renders alike, so naming one would not distinguish it.
            let position = constraint.type_args.iter().position(|arg| {
                arg.free_vars()
                    .iter()
                    .any(|var| !quantified.contains(var) && !env_free_vars.contains(var))
            })?;

            let class = interner.resolve(constraint.class_name);
            let arity = constraint.type_args.len();
            let subject = if arity == 1 {
                format!("The type argument of `{class}`")
            } else {
                format!("Type argument {} of `{class}`", position + 1)
            };
            Some(diagnostic_for(&AMBIGUOUS_TYPE_VARIABLE).with_span(constraint.span).with_message(
                format!(
                    "{subject} is not determined by this signature, so no call can select an \
                         instance for it."
                ),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{MonoRestriction, QuantifySpec, decide_quantification};
    use crate::{
        ast::type_infer::constraint::{WantedClassConstraint, WantedClassConstraintOrigin},
        diagnostics::position::Span,
        syntax::interner::Interner,
        types::{
            class_env::ClassEnv, infer_type::InferType, type_constructor::TypeConstructor,
            type_subst::TypeSubst,
        },
    };

    fn var(id: u32) -> InferType {
        InferType::Var(id)
    }

    fn int() -> InferType {
        InferType::Con(TypeConstructor::Int)
    }

    fn bool_() -> InferType {
        InferType::Con(TypeConstructor::Bool)
    }

    fn wanted(
        class_name: crate::syntax::Identifier,
        type_args: Vec<InferType>,
        origin: WantedClassConstraintOrigin,
    ) -> WantedClassConstraint {
        WantedClassConstraint {
            class_name,
            class_id: crate::types::class_id::ClassId::from_local_name(class_name),
            type_args,
            span: Span::default(),
            expr: None,
            origin,
        }
    }

    #[test]
    fn defaults_truly_ambiguous_num_variable_to_int() {
        let mut interner = Interner::new();
        let num = interner.intern("Num");
        let finalized = decide_quantification(QuantifySpec {
            infer_type: &bool_(),
            env_free_vars: &HashSet::new(),
            constraints: &[wanted(num, vec![var(0)], WantedClassConstraintOrigin::MethodCall)],
            current_subst: &TypeSubst::empty(),
            class_env: None,
            interner: &interner,
            restriction: MonoRestriction::Generalize,
            is_context_declared: false,
            is_instance_method: false,
        });

        assert_eq!(finalized.infer_type, bool_());
        assert_eq!(finalized.default_subst.get(0), Some(&int()));
        assert!(finalized.scheme_constraints.is_empty());
    }

    #[test]
    fn does_not_default_num_variable_that_appears_in_public_type() {
        let mut interner = Interner::new();
        let num = interner.intern("Num");
        let finalized = decide_quantification(QuantifySpec {
            infer_type: &InferType::Fun(
                vec![var(0)],
                Box::new(var(0)),
                crate::types::infer_effect_row::InferEffectRow::closed_empty(),
            ),
            env_free_vars: &HashSet::new(),
            constraints: &[wanted(num, vec![var(0)], WantedClassConstraintOrigin::MethodCall)],
            current_subst: &TypeSubst::empty(),
            class_env: None,
            interner: &interner,
            restriction: MonoRestriction::Generalize,
            is_context_declared: false,
            is_instance_method: false,
        });

        assert!(finalized.default_subst.is_empty());
        assert_eq!(
            finalized.infer_type,
            InferType::Fun(
                vec![var(0)],
                Box::new(var(0)),
                crate::types::infer_effect_row::InferEffectRow::closed_empty()
            )
        );
    }

    #[test]
    fn explicit_num_bound_stays_constrained() {
        let mut interner = Interner::new();
        let num = interner.intern("Num");
        let finalized = decide_quantification(QuantifySpec {
            infer_type: &var(0),
            env_free_vars: &HashSet::new(),
            constraints: &[wanted(num, vec![var(0)], WantedClassConstraintOrigin::ExplicitBound)],
            current_subst: &TypeSubst::empty(),
            class_env: None,
            interner: &interner,
            restriction: MonoRestriction::Generalize,
            is_context_declared: true,
            is_instance_method: false,
        });

        assert!(finalized.default_subst.is_empty());
        assert_eq!(finalized.scheme_constraints.len(), 1);
        assert_eq!(finalized.scheme_constraints[0].type_args, vec![InferType::Var(0)]);
    }

    /// With no class environment there is nothing to verify a candidate
    /// against, so a group spanning more than one class does not default.
    #[test]
    fn mixed_num_and_eq_constraints_do_not_default_without_a_class_env() {
        let mut interner = Interner::new();
        let num = interner.intern("Num");
        let eq = interner.intern("Eq");
        let finalized = decide_quantification(QuantifySpec {
            infer_type: &bool_(),
            env_free_vars: &HashSet::new(),
            constraints: &[
                wanted(num, vec![var(0)], WantedClassConstraintOrigin::MethodCall),
                wanted(eq, vec![var(0)], WantedClassConstraintOrigin::MethodCall),
            ],
            current_subst: &TypeSubst::empty(),
            class_env: None,
            interner: &interner,
            restriction: MonoRestriction::Generalize,
            is_context_declared: false,
            is_instance_method: false,
        });

        assert!(finalized.default_subst.is_empty());
    }

    #[test]
    fn validates_concrete_constraints_after_defaulting() {
        let mut interner = Interner::new();
        let mut class_env = ClassEnv::new();
        class_env.register_builtins(&mut interner);
        class_env.register_prelude_classes(&mut interner);
        let num = interner.lookup("Num").expect("Num should be interned");
        let finalized = decide_quantification(QuantifySpec {
            infer_type: &bool_(),
            env_free_vars: &HashSet::new(),
            constraints: &[wanted(num, vec![var(0)], WantedClassConstraintOrigin::MethodCall)],
            current_subst: &TypeSubst::empty(),
            class_env: Some(&class_env),
            interner: &interner,
            restriction: MonoRestriction::Generalize,
            is_context_declared: false,
            is_instance_method: false,
        });

        assert!(
            finalized.diagnostics.is_empty(),
            "defaulted Num<Int> should validate cleanly, got: {:?}",
            finalized.diagnostics
        );
    }
}

#[cfg(test)]
mod quantification_decision_tests {
    use std::collections::HashSet;

    use super::{MonoRestriction, QuantifySpec, decide_quantification, monomorphism_restriction};
    use crate::{
        syntax::interner::Interner,
        types::{
            infer_effect_row::InferEffectRow, infer_type::InferType,
            type_constructor::TypeConstructor, type_subst::TypeSubst,
        },
    };

    /// The Report's rule, by arity. A written signature wins over both.
    #[test]
    fn restriction_follows_arity_unless_a_signature_says_otherwise() {
        assert_eq!(monomorphism_restriction(1, false), MonoRestriction::Generalize);
        assert_eq!(monomorphism_restriction(0, false), MonoRestriction::Restricted);
        assert_eq!(monomorphism_restriction(0, true), MonoRestriction::Generalize);
    }

    /// The scheme is built from the set the decision produced, not from a set
    /// re-derived afterwards. Before 0186 the quantified set was recomputed at
    /// four sites; this pins the two that used to disagree together.
    #[test]
    fn scheme_quantifies_exactly_the_decided_variables() {
        let interner = Interner::new();
        // `(a, Int) -> b`, with `a` free in the environment.
        let ty = InferType::Fun(
            vec![InferType::Var(0), InferType::Con(TypeConstructor::Int)],
            Box::new(InferType::Var(1)),
            InferEffectRow::closed_empty(),
        );
        let env_free: HashSet<u32> = [0].into_iter().collect();

        let decided = decide_quantification(QuantifySpec {
            infer_type: &ty,
            env_free_vars: &env_free,
            constraints: &[],
            current_subst: &TypeSubst::empty(),
            class_env: None,
            interner: &interner,
            restriction: MonoRestriction::Generalize,
            is_context_declared: false,
            is_instance_method: false,
        });

        assert_eq!(decided.forall, vec![1]);
        let scheme = decided.into_scheme();
        assert_eq!(scheme.forall, vec![1]);
        assert_eq!(scheme.infer_type, ty);
    }
    /// A restricted binding does not quantify a variable its inferred context
    /// constrains (Haskell Report §4.5.5). `let ch = Channel.make(5)` wants
    /// `Sendable<a>` over `Channel<a>`; quantifying `a` gave every use of `ch`
    /// its own element type, so `recv(ch)` was never fixed by `send(ch, 4)`.
    /// Left monomorphic, the predicate floats out and the uses determine it.
    /// An unconstrained variable still generalizes.
    #[test]
    fn a_restricted_binding_leaves_its_constrained_variables_monomorphic() {
        use crate::{
            ast::type_infer::constraint::{WantedClassConstraint, WantedClassConstraintOrigin},
            diagnostics::position::Span,
            syntax::expression::ExprId,
            types::class_id::ClassId,
        };

        let mut interner = Interner::new();
        let sendable = interner.intern("Sendable");
        // `(a, b)`, with `Sendable<a>` raised by a call.
        let ty = InferType::Tuple(vec![InferType::Var(0), InferType::Var(1)]);
        let wanted = WantedClassConstraint {
            class_name: sendable,
            class_id: ClassId::from_local_name(sendable),
            type_args: vec![InferType::Var(0)],
            span: Span::default(),
            expr: Some(ExprId(7)),
            origin: WantedClassConstraintOrigin::SchemeUse,
        };

        let decided = decide_quantification(QuantifySpec {
            infer_type: &ty,
            env_free_vars: &HashSet::new(),
            constraints: std::slice::from_ref(&wanted),
            current_subst: &TypeSubst::empty(),
            class_env: None,
            interner: &interner,
            restriction: MonoRestriction::Restricted,
            is_context_declared: false,
            is_instance_method: false,
        });

        assert_eq!(decided.forall, vec![1]);
        assert!(decided.scheme_constraints.is_empty());
    }
}
