//! Aether use-count analysis for dup/drop insertion.
//!
//! Computes how many times each bound variable is referenced within a Core IR
//! expression. This information drives the dup/drop insertion rules:
//! - 0 uses → insert Drop
//! - 1 use  → ownership transfer (no dup/drop)
//! - N uses → insert (N-1) Dups

use std::collections::{BTreeSet, HashMap};

use crate::aether::{AetherAlt, AetherExpr, AetherHandler};
use crate::core::{CoreBinderId, CoreExpr, CorePat, CoreTag};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueDemand {
    Ignore,
    Borrowed,
    Owned,
}

/// Environment tracked by the reverse Aether planner.
///
/// `live` / `owned` / `borrowed` use [`BTreeSet`] rather than `HashSet`
/// because their iteration order leaks into downstream reuse-spec
/// decisions and code emission (proposal 0174 D1). Set membership itself
/// is order-insensitive, but the reuse pipeline picks among candidates by
/// iteration order, so a `HashSet`'s process-randomized hash order would
/// make the compiler non-deterministic on every run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AetherEnv {
    pub live: BTreeSet<CoreBinderId>,
    pub owned: BTreeSet<CoreBinderId>,
    pub borrowed: BTreeSet<CoreBinderId>,
}

impl AetherEnv {
    pub fn mark_owned(&mut self, binder: CoreBinderId) {
        self.live.insert(binder);
        self.owned.insert(binder);
        self.borrowed.remove(&binder);
    }

    pub fn mark_borrowed(&mut self, binder: CoreBinderId) {
        self.live.insert(binder);
        if !self.owned.contains(&binder) {
            self.borrowed.insert(binder);
        }
    }

    pub fn remove(&mut self, binder: CoreBinderId) {
        self.live.remove(&binder);
        self.owned.remove(&binder);
        self.borrowed.remove(&binder);
    }

    pub fn remove_all<I>(&mut self, binders: I)
    where
        I: IntoIterator<Item = CoreBinderId>,
    {
        for binder in binders {
            self.remove(binder);
        }
    }

    pub fn is_live(&self, binder: CoreBinderId) -> bool {
        self.live.contains(&binder)
    }

    pub fn is_owned(&self, binder: CoreBinderId) -> bool {
        self.owned.contains(&binder)
    }

    pub fn is_borrowed(&self, binder: CoreBinderId) -> bool {
        self.borrowed.contains(&binder) && !self.owned.contains(&binder)
    }

    pub fn union_from(&mut self, other: &Self) {
        self.live.extend(other.live.iter().copied());
        self.owned.extend(other.owned.iter().copied());
        for binder in other.borrowed.iter().copied() {
            self.live.insert(binder);
            if !self.owned.contains(&binder) {
                self.borrowed.insert(binder);
            }
        }
        self.borrowed.retain(|binder| !self.owned.contains(binder));
    }
}

#[derive(Debug, Clone)]
pub struct AetherPlan {
    pub expr: AetherExpr,
    pub env_before: AetherEnv,
}

pub fn join_branch_envs(branches: &[AetherEnv]) -> AetherEnv {
    let mut joined = AetherEnv::default();
    for branch in branches {
        joined.union_from(branch);
    }
    joined
}

/// Count free-variable occurrences in `expr`, respecting scoping.
///
/// Returns a map from binder ID to the number of times that variable appears
/// free (unbound) in the expression. Variables bound within the expression
/// (by Let, Lam, Case patterns, Handle params) are excluded from the count
/// for regions where they are in scope.
pub fn use_counts(expr: &CoreExpr) -> HashMap<CoreBinderId, usize> {
    let mut counts = HashMap::new();
    count_uses(expr, &mut counts);
    counts
}

pub fn use_counts_aether(expr: &AetherExpr) -> HashMap<CoreBinderId, usize> {
    let mut counts = HashMap::new();
    count_uses_aether(expr, &mut counts);
    counts
}

fn count_uses(expr: &CoreExpr, counts: &mut HashMap<CoreBinderId, usize>) {
    match expr {
        CoreExpr::Var { var, .. } => {
            if let Some(id) = var.binder {
                *counts.entry(id).or_insert(0) += 1;
            }
        }
        CoreExpr::Lit(_, _) => {}
        CoreExpr::Lam { params, body, .. } => {
            let mut inner = HashMap::new();
            count_uses(body, &mut inner);
            // Remove params (they're bound, not free)
            for p in params {
                inner.remove(&p.id);
            }
            merge_counts(counts, &inner);
        }
        CoreExpr::App { func, args, .. } => {
            count_uses(func, counts);
            for a in args {
                count_uses(a, counts);
            }
        }
        CoreExpr::Let { var, rhs, body, .. } => {
            count_uses(rhs, counts);
            let mut body_counts = HashMap::new();
            count_uses(body, &mut body_counts);
            body_counts.remove(&var.id);
            merge_counts(counts, &body_counts);
        }
        CoreExpr::LetRec { var, rhs, body, .. } => {
            // var is in scope in both rhs and body
            let mut inner = HashMap::new();
            count_uses(rhs, &mut inner);
            count_uses(body, &mut inner);
            inner.remove(&var.id);
            merge_counts(counts, &inner);
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            let mut inner = HashMap::new();
            for (_, rhs) in bindings {
                count_uses(rhs, &mut inner);
            }
            count_uses(body, &mut inner);
            for (var, _) in bindings {
                inner.remove(&var.id);
            }
            merge_counts(counts, &inner);
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            count_uses(scrutinee, counts);
            for alt in alts {
                let mut alt_counts = HashMap::new();
                count_uses(&alt.rhs, &mut alt_counts);
                if let Some(g) = &alt.guard {
                    count_uses(g, &mut alt_counts);
                }
                // Remove pattern-bound variables
                remove_pat_bindings(&alt.pat, &mut alt_counts);
                merge_counts(counts, &alt_counts);
            }
        }
        CoreExpr::Con { fields, .. } => {
            for f in fields {
                count_uses(f, counts);
            }
        }
        CoreExpr::PrimOp { args, .. } => {
            for a in args {
                count_uses(a, counts);
            }
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => count_uses(value, counts),
        CoreExpr::Perform { args, .. } => {
            for a in args {
                count_uses(a, counts);
            }
        }
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                count_uses(parameter, counts);
            }
            count_uses(body, counts);
            for h in handlers {
                let mut h_counts = HashMap::new();
                count_uses(&h.body, &mut h_counts);
                h_counts.remove(&h.resume.id);
                for p in &h.params {
                    h_counts.remove(&p.id);
                }
                if let Some(state) = h.state {
                    h_counts.remove(&state.id);
                }
                merge_counts(counts, &h_counts);
            }
        }
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            count_uses(object, counts);
        }
    }
}

fn count_uses_aether(expr: &AetherExpr, counts: &mut HashMap<CoreBinderId, usize>) {
    match expr {
        AetherExpr::Var { var, .. } => {
            if let Some(id) = var.binder {
                *counts.entry(id).or_insert(0) += 1;
            }
        }
        AetherExpr::Lit(_, _) => {}
        AetherExpr::Lam { params, body, .. } => {
            let mut inner = HashMap::new();
            count_uses_aether(body, &mut inner);
            for p in params {
                inner.remove(&p.id);
            }
            merge_counts(counts, &inner);
        }
        AetherExpr::App { func, args, .. } | AetherExpr::AetherCall { func, args, .. } => {
            count_uses_aether(func, counts);
            for a in args {
                count_uses_aether(a, counts);
            }
        }
        AetherExpr::Let { var, rhs, body, .. } => {
            count_uses_aether(rhs, counts);
            let mut body_counts = HashMap::new();
            count_uses_aether(body, &mut body_counts);
            body_counts.remove(&var.id);
            merge_counts(counts, &body_counts);
        }
        AetherExpr::LetRec { var, rhs, body, .. } => {
            let mut inner = HashMap::new();
            count_uses_aether(rhs, &mut inner);
            count_uses_aether(body, &mut inner);
            inner.remove(&var.id);
            merge_counts(counts, &inner);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            let mut inner = HashMap::new();
            for (_, rhs) in bindings {
                count_uses_aether(rhs, &mut inner);
            }
            count_uses_aether(body, &mut inner);
            for (var, _) in bindings {
                inner.remove(&var.id);
            }
            merge_counts(counts, &inner);
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            count_uses_aether(scrutinee, counts);
            for alt in alts {
                count_alt_uses_aether(alt, counts);
            }
        }
        AetherExpr::Con { fields, .. } => {
            for f in fields {
                count_uses_aether(f, counts);
            }
        }
        AetherExpr::PrimOp { args, .. } | AetherExpr::Perform { args, .. } => {
            for a in args {
                count_uses_aether(a, counts);
            }
        }
        AetherExpr::Return { value, .. } => count_uses_aether(value, counts),
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                count_uses_aether(parameter, counts);
            }
            count_uses_aether(body, counts);
            for h in handlers {
                count_handler_uses_aether(h, counts);
            }
        }
        AetherExpr::Dup { var, body, .. } => {
            if let Some(id) = var.binder {
                *counts.entry(id).or_insert(0) += 1;
            }
            count_uses_aether(body, counts);
        }
        AetherExpr::Drop { body, .. } | AetherExpr::FreeShell { body, .. } => {
            count_uses_aether(body, counts);
        }
        AetherExpr::Reuse { token, fields, .. } => {
            if let Some(id) = token.binder {
                *counts.entry(id).or_insert(0) += 1;
            }
            for f in fields {
                count_uses_aether(f, counts);
            }
        }
        AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
            count_uses_aether(object, counts)
        }
        AetherExpr::DropSpecialized { unique_body, shared_body, .. } => {
            count_uses_aether(unique_body, counts);
            count_uses_aether(shared_body, counts);
        }
    }
}

fn count_alt_uses_aether(alt: &AetherAlt, counts: &mut HashMap<CoreBinderId, usize>) {
    let mut alt_counts = HashMap::new();
    count_uses_aether(&alt.rhs, &mut alt_counts);
    if let Some(g) = &alt.guard {
        count_uses_aether(g, &mut alt_counts);
    }
    remove_pat_bindings(&alt.pat, &mut alt_counts);
    merge_counts(counts, &alt_counts);
}

fn count_handler_uses_aether(handler: &AetherHandler, counts: &mut HashMap<CoreBinderId, usize>) {
    let mut h_counts = HashMap::new();
    count_uses_aether(&handler.body, &mut h_counts);
    h_counts.remove(&handler.resume.id);
    for p in &handler.params {
        h_counts.remove(&p.id);
    }
    merge_counts(counts, &h_counts);
}

/// Count uses within a single Case alternative's RHS (and guard),
/// excluding pattern-bound variables.
/// Whether every evaluation path through `expr` disposes of `token`'s cell
/// exactly once. On a unique path (`unique`) that is a `Reuse` or a
/// `FreeShell` of it, and a `Drop` is wrong, since the fields were handed to
/// the arm; on a shared path it is a `Drop`. Paths are counted rather than
/// sites: a disposal in one branch does not dispose of the cell on another.
pub(super) fn uses_shell_on_every_path(
    expr: &AetherExpr,
    token: CoreBinderId,
    unique: bool,
) -> bool {
    shell_disposals(expr, token, unique) == Some((1, 1))
}

/// The fewest and most disposals of `token`'s cell along any path through
/// `expr` (capped at 2), or `None` when some use of it is not a disposal of
/// the kind `uses_shell_on_every_path` describes.
pub(super) fn shell_disposals(
    expr: &AetherExpr,
    token: CoreBinderId,
    unique: bool,
) -> Option<(u8, u8)> {
    fn sequence<'a>(
        children: impl IntoIterator<Item = &'a AetherExpr>,
        token: CoreBinderId,
        unique: bool,
    ) -> Option<(u8, u8)> {
        children.into_iter().try_fold((0u8, 0u8), |(min, max), child| {
            let (child_min, child_max) = counts(child, token, unique)?;
            Some(((min + child_min).min(2), (max + child_max).min(2)))
        })
    }

    fn branches<'a>(
        children: impl IntoIterator<Item = &'a AetherExpr>,
        token: CoreBinderId,
        unique: bool,
    ) -> Option<(u8, u8)> {
        children.into_iter().try_fold(None::<(u8, u8)>, |joined, child| {
            let (min, max) = counts(child, token, unique)?;
            Some(Some(match joined {
                None => (min, max),
                Some((lo, hi)) => (min.min(lo), max.max(hi)),
            }))
        })?
    }

    fn counts(expr: &AetherExpr, token: CoreBinderId, unique: bool) -> Option<(u8, u8)> {
        match expr {
            AetherExpr::Var { var, .. } => (var.binder != Some(token)).then_some((0, 0)),
            AetherExpr::Lit(..) => Some((0, 0)),
            AetherExpr::Lam { .. } | AetherExpr::Handle { .. } | AetherExpr::Perform { .. } => {
                (!use_counts_aether(expr).contains_key(&token)).then_some((0, 0))
            }
            AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
                sequence([rhs.as_ref(), body.as_ref()], token, unique)
            }
            AetherExpr::LetRecGroup { bindings, body, .. } => sequence(
                bindings.iter().map(|(_, rhs)| rhs.as_ref()).chain([body.as_ref()]),
                token,
                unique,
            ),
            AetherExpr::Case { scrutinee, alts, .. } => {
                for guard in alts.iter().filter_map(|alt| alt.guard.as_ref()) {
                    if counts(guard, token, unique)? != (0, 0) {
                        return None;
                    }
                }
                let (before_min, before_max) = counts(scrutinee, token, unique)?;
                let (arm_min, arm_max) = branches(alts.iter().map(|alt| &alt.rhs), token, unique)?;
                Some(((before_min + arm_min).min(2), (before_max + arm_max).min(2)))
            }
            AetherExpr::Dup { var, body, .. } => {
                if var.binder == Some(token) {
                    None
                } else {
                    counts(body, token, unique)
                }
            }
            AetherExpr::Drop { var, body, .. } => {
                if var.binder == Some(token) {
                    if unique {
                        return None;
                    }
                    let (min, max) = counts(body, token, unique)?;
                    Some(((min + 1).min(2), (max + 1).min(2)))
                } else {
                    counts(body, token, unique)
                }
            }
            AetherExpr::FreeShell { var, body, .. } => {
                if var.binder == Some(token) {
                    if !unique {
                        return None;
                    }
                    let (min, max) = counts(body, token, unique)?;
                    Some(((min + 1).min(2), (max + 1).min(2)))
                } else {
                    counts(body, token, unique)
                }
            }
            AetherExpr::Reuse { token: reused, fields, .. } => {
                if !unique && reused.binder == Some(token) {
                    return None;
                }
                let (min, max) = sequence(fields, token, unique)?;
                let own = u8::from(reused.binder == Some(token));
                Some(((min + own).min(2), (max + own).min(2)))
            }
            AetherExpr::Con { fields, .. } | AetherExpr::PrimOp { args: fields, .. } => {
                sequence(fields, token, unique)
            }
            AetherExpr::App { func, args, .. } | AetherExpr::AetherCall { func, args, .. } => {
                sequence(std::iter::once(func.as_ref()).chain(args), token, unique)
            }
            AetherExpr::Return { value, .. } => counts(value, token, unique),
            AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
                counts(object, token, unique)
            }
            AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, .. } => {
                if scrutinee.binder == Some(token) {
                    None
                } else {
                    branches([unique_body.as_ref(), shared_body.as_ref()], token, unique)
                }
            }
        }
    }

    counts(expr, token, unique)
}

pub fn alt_use_counts(alt: &crate::core::CoreAlt) -> HashMap<CoreBinderId, usize> {
    let mut counts = HashMap::new();
    count_uses(&alt.rhs, &mut counts);
    if let Some(g) = &alt.guard {
        count_uses(g, &mut counts);
    }
    remove_pat_bindings(&alt.pat, &mut counts);
    counts
}

fn remove_pat_bindings(pat: &CorePat, counts: &mut HashMap<CoreBinderId, usize>) {
    match pat {
        CorePat::Var(binder) => {
            counts.remove(&binder.id);
        }
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            for f in fields {
                remove_pat_bindings(f, counts);
            }
        }
        CorePat::Lit(_) | CorePat::Wildcard | CorePat::EmptyList => {}
    }
}

/// Collect all binder IDs introduced by a pattern.
pub fn pat_binders(pat: &CorePat) -> Vec<CoreBinderId> {
    let mut out = Vec::new();
    collect_pat_binders(pat, &mut out);
    out
}

fn collect_pat_binders(pat: &CorePat, out: &mut Vec<CoreBinderId>) {
    match pat {
        CorePat::Var(binder) => out.push(binder.id),
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            for f in fields {
                collect_pat_binders(f, out);
            }
        }
        CorePat::Lit(_) | CorePat::Wildcard | CorePat::EmptyList => {}
    }
}

/// Count how many times `var` appears in an **owned** (consuming) position.
///
/// A use is "owned" if it stores, returns, or captures the value.
/// A use is "borrowed" if it only reads (PrimOp operand, Case scrutinee,
/// function position of App).
///
/// Returns the number of owned uses. If 0, all uses are borrowed and no
/// Dup is needed regardless of total use count.
pub fn owned_use_count(var: CoreBinderId, expr: &CoreExpr) -> usize {
    count_owned_inner(var, expr, None)
}

/// Like `owned_use_count`, but consults a `BorrowRegistry` to determine
/// if App arguments at borrowed parameter positions should be counted as
/// borrowed (not owned). This eliminates unnecessary Rc::clone at call sites.
pub fn owned_use_count_with_registry(
    var: CoreBinderId,
    expr: &CoreExpr,
    registry: &super::borrow_infer::BorrowRegistry,
) -> usize {
    count_owned_inner(var, expr, Some(registry))
}

fn count_owned_inner(
    var: CoreBinderId,
    expr: &CoreExpr,
    registry: Option<&super::borrow_infer::BorrowRegistry>,
) -> usize {
    match expr {
        // Atoms: a bare Var reference is not in any specific position.
        // It only appears as a subexpression of something else after ANF.
        // If it appears bare (e.g., as the body of a Let), it's a return → owned.
        CoreExpr::Var { var: ref_var, .. } => {
            if ref_var.binder == Some(var) {
                1
            } else {
                0
            }
        }
        CoreExpr::Lit(_, _) => 0,

        // PrimOp operands are READ-ONLY (borrowed).
        // If var appears as a PrimOp arg, it's borrowed → count 0.
        CoreExpr::PrimOp { args, .. } => {
            // Args are trivial after ANF (Var or Lit).
            // Each arg that matches var is a borrowed use → not counted.
            args.iter().map(|a| count_owned_skip_direct(var, a, registry)).sum::<usize>()
        }

        // Case scrutinee is READ-ONLY (borrowed). Pattern RHS is normal.
        CoreExpr::Case { scrutinee, alts, .. } => {
            let scrut = count_owned_skip_direct(var, scrutinee, registry);
            let alts_owned: usize = alts
                .iter()
                .map(|alt| {
                    if pat_binds(var, &alt.pat) {
                        0 // shadowed by pattern
                    } else {
                        let rhs = count_owned_inner(var, &alt.rhs, registry);
                        let guard =
                            alt.guard.as_ref().map_or(0, |g| count_owned_inner(var, g, registry));
                        rhs + guard
                    }
                })
                .sum();
            scrut + alts_owned
        }

        // App: function position is borrowed. Arguments are owned UNLESS the
        // callee declares the corresponding parameter as Borrowed (via registry).
        CoreExpr::App { func, args, .. } => {
            let func_owned = count_owned_skip_direct(var, func, registry);

            let resolved_callee = registry.and_then(|reg| match func.as_ref() {
                CoreExpr::Var { var: callee_var, .. } => {
                    Some(reg.classify_var_ref(callee_var).borrow_callee)
                }
                CoreExpr::MemberAccess { object, member, .. } => match object.as_ref() {
                    CoreExpr::Var { var, .. } => {
                        Some(reg.resolve_member_access_callee(var.name, *member))
                    }
                    _ => None,
                },
                _ => None,
            });

            let args_owned: usize = args
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let param_borrowed = resolved_callee
                        .zip(registry)
                        .is_some_and(|(callee, reg)| reg.is_borrowed(callee, i));

                    if param_borrowed {
                        // Callee borrows this param — skip as borrowed use
                        count_owned_skip_direct(var, a, registry)
                    } else {
                        // Callee owns this param — count as owned
                        count_owned_inner(var, a, registry)
                    }
                })
                .sum();
            func_owned + args_owned
        }
        // Con fields are OWNED (stored in data structure).
        CoreExpr::Con { fields, .. } => {
            fields.iter().map(|f| count_owned_inner(var, f, registry)).sum()
        }

        // Return value is OWNED (escapes scope).
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => count_owned_inner(var, value, registry),

        // Lam: captured values are owned only when the closure body consumes
        // them. Read-only captures can stay borrowed.
        CoreExpr::Lam { params, body, .. } => {
            if params.iter().any(|p| p.id == var) {
                0 // shadowed
            } else {
                count_owned_in_capture(var, body, registry)
            }
        }

        // Let: recurse into rhs and body with proper scoping
        CoreExpr::Let { var: binding, rhs, body, .. } => {
            let rhs_owned = count_owned_inner(var, rhs, registry);
            if binding.id == var {
                rhs_owned // shadowed in body
            } else {
                rhs_owned + count_owned_inner(var, body, registry)
            }
        }

        CoreExpr::LetRec { var: binding, rhs, body, .. } => {
            if binding.id == var {
                0 // shadowed in both
            } else {
                count_owned_inner(var, rhs, registry) + count_owned_inner(var, body, registry)
            }
        }

        CoreExpr::LetRecGroup { bindings, body, .. } => {
            if bindings.iter().any(|(b, _)| b.id == var) {
                0 // shadowed
            } else {
                bindings.iter().map(|(_, rhs)| count_owned_inner(var, rhs, registry)).sum::<usize>()
                    + count_owned_inner(var, body, registry)
            }
        }

        // Perform args are OWNED (continuation capture boundary).
        CoreExpr::Perform { args, .. } => {
            args.iter().map(|a| count_owned_inner(var, a, registry)).sum()
        }

        // Handle: body is normal context, handler bodies have their own scope.
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            let body_owned = count_owned_inner(var, body, registry)
                + parameter.as_ref().map_or(0, |p| count_owned_inner(var, p, registry));
            let handlers_owned: usize = handlers
                .iter()
                .map(|h| {
                    if h.resume.id == var
                        || h.params.iter().any(|p| p.id == var)
                        || h.state.is_some_and(|state| state.id == var)
                    {
                        0
                    } else {
                        count_owned_inner(var, &h.body, registry)
                    }
                })
                .sum();
            body_owned + handlers_owned
        }

        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            count_owned_inner(var, object, registry)
        }
    }
}

/// Count owned uses, but if the expression is a direct Var reference to `var`,
/// return 0 (the variable is in a borrowed position — the caller handles this).
fn count_owned_skip_direct(
    var: CoreBinderId,
    expr: &CoreExpr,
    registry: Option<&super::borrow_infer::BorrowRegistry>,
) -> usize {
    match expr {
        CoreExpr::Var { .. } => 0, // Direct reference in borrowed position — skip
        _ => count_owned_inner(var, expr, registry),
    }
}

/// Inside a Lam body, only consuming free occurrences of `var` force the
/// capture to be owned. Borrow-only captures can remain borrowed.
fn count_owned_in_capture(
    var: CoreBinderId,
    expr: &CoreExpr,
    registry: Option<&super::borrow_infer::BorrowRegistry>,
) -> usize {
    count_owned_inner(var, expr, registry)
}

/// Check if a pattern binds the given variable (shadows it).
fn pat_binds(var: CoreBinderId, pat: &CorePat) -> bool {
    match pat {
        CorePat::Var(b) => b.id == var,
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            fields.iter().any(|f| pat_binds(var, f))
        }
        CorePat::Lit(_) | CorePat::Wildcard | CorePat::EmptyList => false,
    }
}

fn merge_counts(target: &mut HashMap<CoreBinderId, usize>, source: &HashMap<CoreBinderId, usize>) {
    for (&id, &count) in source {
        *target.entry(id).or_insert(0) += count;
    }
}

/// Extract field binder IDs from a constructor pattern, if applicable.
/// Returns `Some(vec)` where `vec[i]` is the binder ID for field `i`, or `None`
/// if the pattern field is not a simple variable binding.
pub(super) fn pat_field_binder_ids(pat: &CorePat) -> Option<Vec<Option<CoreBinderId>>> {
    match pat {
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            let ids = fields
                .iter()
                .map(|f| match f {
                    CorePat::Var(binder) => Some(binder.id),
                    _ => None,
                })
                .collect();
            Some(ids)
        }
        _ => None,
    }
}

/// The constructor a case arm matched and the binder it was matched on, linked
/// to the arms around it. A shape describes its own binder's cell only: other
/// binders die in the arm too, and their cells can be any size.
pub(super) struct ArmShape<'a> {
    pub(super) scrutinee: CoreBinderId,
    pub(super) binders: Option<&'a [Option<CoreBinderId>]>,
    pub(super) tag: &'a CoreTag,
    pub(super) outer: Option<&'a ArmShape<'a>>,
}

impl<'a> ArmShape<'a> {
    /// The pattern binders and tag of the innermost arm that matched `var`, or
    /// `(None, None)`. A value never changes constructor and a binder id is
    /// never rebound, so an outer arm's match still holds here.
    pub(super) fn matched_by(
        arm: Option<&'a ArmShape<'a>>,
        var: Option<CoreBinderId>,
    ) -> (Option<&'a [Option<CoreBinderId>]>, Option<&'a CoreTag>) {
        std::iter::successors(arm, |arm| arm.outer)
            .find(|arm| var == Some(arm.scrutinee))
            .map_or((None, None), |arm| (arm.binders, Some(arm.tag)))
    }
}
