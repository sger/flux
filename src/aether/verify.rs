//! Aether verification.
//!
//! This module has two responsibilities:
//! - `verify_contract`: fatal semantic-contract checks for emitted Aether Core
//! - `verify_diagnostics`: optional non-fatal optimization diagnostics

use std::collections::{HashMap, HashSet};

use crate::core::{CoreBinder, CoreBinderId, CoreExpr, CorePat, CoreTag};

use super::analysis::{ArmShape, use_counts_aether};
use super::reuse_analysis::diagnose_drop_body;
use super::{AetherExpr, constructor_shape_for_tag_aether, is_heap_tag};

/// Fatal Aether verification error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AetherError {
    pub kind: AetherErrorKind,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AetherErrorKind {
    UnresolvedAetherVar,
    UnsafeDrop,
    InvalidAetherCallModes,
    InvalidAetherCallGuards,
    InvalidReuseTag,
    ReuseTokenEscapesIntoFields,
    InvalidFieldMask,
    InvalidDropSpecializedScrutinee,
    InvalidDropSpecializedUse,
    /// A binder released twice on one path: dropped, reused or
    /// drop-specialized after it already was, or after it was given away, or
    /// while the value it was read out of still holds its only reference.
    DoubleDrop,
    /// A parameter the definition's borrow signature marks Borrowed is
    /// released (dropped, reused or drop-specialized): its caller still
    /// holds it.
    BorrowedParamReleased,
    /// A `Reuse` whose token is not the value an enclosing arm matched with
    /// the same constructor: only that cell is known to have the right shape
    /// and to be released on this path (audit M1).
    ReuseOfUnmatchedToken,
    /// A guard gives a value away without copying it. A failed guard falls
    /// through to the later arms, which may still use it (audit M2).
    GuardConsumes,
    /// A handler clause gives away a value it captures without copying it.
    /// The clause's closure keeps its reference for every run of the clause
    /// and releases it with the handler (KI-186).
    ClauseConsumesCapture,
    /// A view, a value read out of something else that holds it, given away
    /// without a copy. Its holder still releases it, so it is freed twice.
    ViewConsumed,
    /// A binder read after a path released it, or a view read after the
    /// value holding it was released without a copy of the view first.
    UsedAfterRelease,
    /// A `FreeShell` of a value that is not the scrutinee of an enclosing
    /// `DropSpecialized`'s unique path, the only place its cell is known to
    /// be the path's alone with its fields already handed to the arm.
    FreeShellOutsideUniquePath,
    /// A `DropSpecialized` whose unique path does not dispose of the cell
    /// exactly once on every path, by a `Reuse` or a `FreeShell`: it would
    /// leak the cell, or free it twice.
    ShellNotDisposed,
}

/// Non-fatal Aether diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AetherDiagnostic {
    pub kind: AetherDiagnosticKind,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AetherDiagnosticKind {
    /// Case arm destructures value and reconstructs same shape — could reuse.
    MissedReuse,
    /// A view (a value read out of something else that holds it, with no
    /// reference of its own) given away without a copy; the contract reports
    /// it under the same name.
    ViewConsumed,
    /// A guard gives a value away without a copy; the contract reports it
    /// as `GuardConsumes`.
    GuardConsumed,
    /// A handler clause gives a capture away without a copy; the contract
    /// reports it as `ClauseConsumesCapture`.
    ClauseCaptureConsumed,
}

/// Verify the fatal Aether contract for an expression.
pub fn verify_contract(expr: &CoreExpr) -> Result<(), Vec<AetherError>> {
    verify_contract_aether(&AetherExpr::from_core(expr.clone()))
}

static CONTRACT_SKIPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Skips the Aether contract for this process. The driver does this for
/// `--dump-aether`, which prints what the check finds beside the plan: a plan
/// the check rejects is the one someone needs to read.
pub fn skip_contract() {
    CONTRACT_SKIPPED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether this build checks the Aether contract. Every build does, because a
/// plan that fails it runs as a memory bug with nothing to say so (KI-165).
/// `FLUX_AETHER_VERIFY=0` opts out, for when the check itself is wrong and is
/// blocking a build.
pub fn contract_gate() -> bool {
    !CONTRACT_SKIPPED.load(std::sync::atomic::Ordering::Relaxed)
        && gate_from(std::env::var("FLUX_AETHER_VERIFY").ok().as_deref())
}

fn gate_from(value: Option<&str>) -> bool {
    value != Some("0")
}

/// Verify the fatal Aether contract for a backend-only Aether expression.
pub fn verify_contract_aether(expr: &AetherExpr) -> Result<(), Vec<AetherError>> {
    let mut errors = Vec::new();
    check_contract(expr, &mut errors);
    check_single_release(expr, &mut Vec::new(), &mut errors);
    check_shells(expr, &mut Vec::new(), &mut errors);
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// Verify the fatal Aether contract for a definition: the expression's, and
/// that no parameter its borrow `signature` marks Borrowed is released.
pub fn verify_def_contract_aether(
    expr: &AetherExpr,
    signature: Option<&super::borrow_infer::BorrowSignature>,
) -> Result<(), Vec<AetherError>> {
    let mut errors = match verify_contract_aether(expr) {
        Ok(()) => Vec::new(),
        Err(errors) => errors,
    };
    // Rules about the planned dups and reuses, which the Core passes checked
    // by `verify_contract_aether` have not placed yet.
    check_reuse_tokens(expr, None, &mut errors);
    check_reads_after_release(expr, &mut ReleasedSoFar::default(), &mut errors);
    errors.extend(verify_def_views_aether(expr, signature).into_iter().filter_map(|diag| {
        let kind = match diag.kind {
            AetherDiagnosticKind::GuardConsumed => AetherErrorKind::GuardConsumes,
            AetherDiagnosticKind::ClauseCaptureConsumed => AetherErrorKind::ClauseConsumesCapture,
            AetherDiagnosticKind::ViewConsumed => AetherErrorKind::ViewConsumed,
            AetherDiagnosticKind::MissedReuse => return None,
        };
        Some(AetherError { kind, message: diag.message })
    }));
    if let (AetherExpr::Lam { params, body, .. }, Some(signature)) = (expr, signature) {
        let borrowed = borrowed_params(params, signature);
        if !borrowed.is_empty() {
            check_borrowed_kept(body, &borrowed, &mut errors);
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// The parameters `signature` marks Borrowed.
fn borrowed_params(
    params: &[CoreBinder],
    signature: &super::borrow_infer::BorrowSignature,
) -> Vec<CoreBinderId> {
    params
        .iter()
        .zip(&signature.params)
        .filter(|(_, mode)| **mode == super::borrow_infer::BorrowMode::Borrowed)
        .map(|(param, _)| param.id)
        .collect()
}

/// Reports every view of a definition given away without a copy.
/// [`verify_def_contract_aether`] makes each one an error.
pub fn verify_def_views_aether(
    expr: &AetherExpr,
    signature: Option<&super::borrow_infer::BorrowSignature>,
) -> Vec<AetherDiagnostic> {
    let mut diags = Vec::new();
    let mut views = Views::default();
    match expr {
        AetherExpr::Lam { params, body, .. } => {
            let borrowed =
                signature.map(|signature| borrowed_params(params, signature)).unwrap_or_default();
            for param in params {
                views.bind(param, borrowed.contains(&param.id));
            }
            check_views(body, true, &mut views, &mut diags);
        }
        _ => check_views(expr, true, &mut views, &mut diags),
    }
    diags
}

/// What `check_views` knows on the path it walks.
#[derive(Clone, Default)]
struct Views {
    /// Binders bound in the definition, and whether each is counted: only
    /// these can be a lambda's or a handler's captures.
    locals: HashMap<CoreBinderId, bool>,
    /// The views on this path.
    binders: HashSet<CoreBinderId>,
    /// Copies made of a view and not yet given away on this path, under the
    /// value's first name.
    copies: HashMap<CoreBinderId, usize>,
    /// The first name of each view bound again under another. A copy belongs
    /// to the value, so any of its names may give the copy away.
    names: HashMap<CoreBinderId, CoreBinderId>,
    /// The scrutinee each top-level pattern field was read from.
    parents: HashMap<CoreBinderId, CoreBinderId>,
    /// The values the enclosing guard was lent, and other names for them.
    /// Giving one away without a copy breaks the contract; a value bound
    /// inside the guard is an ordinary view.
    lent: HashSet<CoreBinderId>,
    /// The values the enclosing handler clause captures, and other names
    /// for them. Giving one away without a copy breaks the contract.
    captured: HashSet<CoreBinderId>,
}

impl Views {
    fn bind(&mut self, binder: &CoreBinder, view: bool) {
        let counted = binder.rep.needs_rc();
        self.locals.insert(binder.id, counted);
        if view && counted {
            self.binders.insert(binder.id);
        }
    }

    /// A lambda's or a handler clause's body: the closure holds its own
    /// reference to each capture, so inside the body a capture is a view.
    fn function(&self, body: &AetherExpr, own: &[CoreBinder]) -> Views {
        let mut inner = Views { locals: self.locals.clone(), ..Views::default() };
        for id in super::free_vars::collect_free_vars_aether(body) {
            if self.locals.get(&id) == Some(&true) && !own.iter().any(|b| b.id == id) {
                inner.binders.insert(id);
            }
        }
        inner
    }

    fn first_name(&self, binder: CoreBinderId) -> CoreBinderId {
        self.names.get(&binder).copied().unwrap_or(binder)
    }

    /// A release takes a copy of the value too, whichever name it goes by.
    fn release(&mut self, binder: Option<CoreBinderId>) {
        if let Some(copies) =
            binder.and_then(|binder| self.copies.get_mut(&self.first_name(binder)))
        {
            *copies = copies.saturating_sub(1);
        }
    }

    fn give_away(&mut self, binder: CoreBinderId, diags: &mut Vec<AetherDiagnostic>) {
        if !self.binders.contains(&binder) {
            return;
        }
        match self.copies.get_mut(&self.first_name(binder)) {
            Some(copies) if *copies > 0 => *copies -= 1,
            _ if self.lent.contains(&binder) => diags.push(AetherDiagnostic {
                kind: AetherDiagnosticKind::GuardConsumed,
                message: format!("guard gives away {binder:?} without a copy"),
            }),
            _ if self.captured.contains(&binder) => diags.push(AetherDiagnostic {
                kind: AetherDiagnosticKind::ClauseCaptureConsumed,
                message: format!("handler clause gives away its capture {binder:?} without a copy"),
            }),
            _ => diags.push(AetherDiagnostic {
                kind: AetherDiagnosticKind::ViewConsumed,
                message: format!("view {binder:?} is given away without a copy"),
            }),
        }
    }
}

/// Walks `expr`, whose value is given away when `owned`, reporting each view
/// given away with no `Dup` of it before.
fn check_views(
    expr: &AetherExpr,
    owned: bool,
    views: &mut Views,
    diags: &mut Vec<AetherDiagnostic>,
) {
    match expr {
        AetherExpr::Var { var, .. } => {
            if owned && let Some(binder) = var.binder {
                views.give_away(binder, diags);
            }
        }
        AetherExpr::Lit(_, _) => {}
        AetherExpr::Lam { params, body, .. } => {
            let mut inner = views.function(body, params);
            for param in params {
                inner.bind(param, false);
            }
            check_views(body, true, &mut inner, diags);
        }
        AetherExpr::App { func, args, .. } => {
            check_views(func, false, views, diags);
            for arg in args {
                check_views(arg, true, views, diags);
            }
        }
        AetherExpr::AetherCall { func, args, arg_modes, .. } => {
            check_views(func, false, views, diags);
            for (i, arg) in args.iter().enumerate() {
                let lent = arg_modes.get(i) == Some(&super::borrow_infer::BorrowMode::Borrowed);
                check_views(arg, !lent, views, diags);
            }
        }
        AetherExpr::Let { var, rhs, body, .. } => {
            match rhs.as_ref() {
                // Another name for a view, or a field read out of a tuple.
                AetherExpr::Var { var: of, .. }
                    if of.binder.is_some_and(|b| views.binders.contains(&b)) =>
                {
                    if let Some(of) = of.binder {
                        views.names.insert(var.id, views.first_name(of));
                    }
                    if of.binder.is_some_and(|b| views.lent.contains(&b)) {
                        views.lent.insert(var.id);
                    }
                    if of.binder.is_some_and(|b| views.captured.contains(&b)) {
                        views.captured.insert(var.id);
                    }
                    views.bind(var, true);
                }
                AetherExpr::TupleField { object, .. }
                    if matches!(object.as_ref(), AetherExpr::Var { .. }) =>
                {
                    views.bind(var, true);
                }
                // Whether the bound value is given away depends on the body;
                // only what it gives away inside is checked.
                _ => {
                    check_views(rhs, false, views, diags);
                    views.bind(var, false);
                }
            }
            check_views(body, owned, views, diags);
        }
        AetherExpr::LetRec { var, rhs, body, .. } => {
            views.bind(var, false);
            check_views(rhs, false, views, diags);
            check_views(body, owned, views, diags);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            for (var, _) in bindings {
                views.bind(var, false);
            }
            for (_, rhs) in bindings {
                check_views(rhs, false, views, diags);
            }
            check_views(body, owned, views, diags);
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            check_views(scrutinee, false, views, diags);
            let parent = match scrutinee.as_ref() {
                AetherExpr::Var { var, .. } => var.binder,
                _ => None,
            };
            let mut joined: Option<HashMap<CoreBinderId, usize>> = None;
            for alt in alts {
                let mut arm = views.clone();
                match &alt.pat {
                    // The matched value itself, under another name.
                    CorePat::Var(binder) => {
                        let view = parent.is_some_and(|p| views.binders.contains(&p));
                        arm.bind(binder, view);
                    }
                    pat => {
                        let mut binders = Vec::new();
                        pattern_binders(pat, &mut binders);
                        for binder in binders {
                            arm.bind(binder, true);
                        }
                        // A nested field is held by an inner cell, which the
                        // outer cell's unique path does not own.
                        if let (
                            Some(parent),
                            CorePat::Con { fields, .. } | CorePat::Tuple(fields),
                        ) = (parent, pat)
                        {
                            for field in fields {
                                if let CorePat::Var(binder) = field {
                                    arm.parents.insert(binder.id, parent);
                                }
                            }
                        }
                    }
                }
                if let Some(guard) = &alt.guard {
                    // A failed guard falls through to the later arms, which
                    // may still use what it reads, so the planner lends the
                    // guard every value it uses (audit M2).
                    let mut lent = arm.function(guard, &[]);
                    lent.lent = lent.binders.clone();
                    check_views(guard, false, &mut lent, diags);
                }
                check_views(&alt.rhs, owned, &mut arm, diags);
                if leaves(&alt.rhs) {
                    continue;
                }
                joined = Some(match joined {
                    None => arm.copies,
                    Some(copies) => fewest(copies, &arm.copies),
                });
            }
            // What follows the match runs after any one arm that does not
            // return.
            if let Some(copies) = joined {
                views.copies = copies;
            }
        }
        AetherExpr::Con { fields, .. } | AetherExpr::Reuse { fields, .. } => {
            for field in fields {
                check_views(field, true, views, diags);
            }
            if let AetherExpr::Reuse { token, .. } = expr {
                views.release(token.binder);
            }
        }
        AetherExpr::PrimOp { op, args, .. } => {
            for (index, arg) in args.iter().enumerate() {
                check_views(arg, op.takes_arg(index), views, diags);
            }
        }
        AetherExpr::Perform { args, .. } => {
            for arg in args {
                check_views(arg, true, views, diags);
            }
        }
        AetherExpr::Return { value, .. } => check_views(value, true, views, diags),
        AetherExpr::MemberAccess { object, .. } => check_views(object, false, views, diags),
        AetherExpr::TupleField { object, index, .. } => {
            check_views(object, false, views, diags);
            if owned
                && let AetherExpr::Var { var, .. } = object.as_ref()
                && let Some(binder) = var.binder
            {
                diags.push(AetherDiagnostic {
                    kind: AetherDiagnosticKind::ViewConsumed,
                    message: format!("field {index} of {binder:?} is given away without a copy"),
                });
            }
        }
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                check_views(parameter, true, views, diags);
            }
            check_views(body, owned, views, diags);
            // The runtime lends a clause its arguments, state and `resume`,
            // and releases them after it returns (`runtime/c/effects.c`).
            for handler in handlers {
                let own: Vec<CoreBinder> = handler
                    .params
                    .iter()
                    .chain(&handler.state)
                    .chain([&handler.resume])
                    .copied()
                    .collect();
                let mut inner = views.function(&handler.body, &own);
                inner.captured = inner.binders.clone();
                for binder in &own {
                    inner.bind(binder, true);
                }
                check_views(&handler.body, true, &mut inner, diags);
            }
        }
        AetherExpr::Dup { var, body, .. } => {
            if let Some(binder) = var.binder {
                *views.copies.entry(views.first_name(binder)).or_default() += 1;
            }
            check_views(body, owned, views, diags);
        }
        AetherExpr::Drop { var, body, .. } | AetherExpr::FreeShell { var, body, .. } => {
            views.release(var.binder);
            check_views(body, owned, views, diags)
        }
        AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, .. } => {
            // On the unique side the cell is this path's alone: it hands the
            // arm its one reference to each field it holds, in place of the
            // copy drop_spec removed. A second use still needs a copy.
            let mut unique = views.clone();
            if let Some(cell) = scrutinee.binder {
                for (field, _) in views.parents.iter().filter(|(_, p)| **p == cell) {
                    *unique.copies.entry(views.first_name(*field)).or_default() += 1;
                }
            }
            check_views(unique_body, owned, &mut unique, diags);
            let mut shared = views.clone();
            check_views(shared_body, owned, &mut shared, diags);
            views.copies = fewest(unique.copies, &shared.copies);
        }
    }
}

/// The copies left on both of two paths that join.
fn fewest(
    mut copies: HashMap<CoreBinderId, usize>,
    other: &HashMap<CoreBinderId, usize>,
) -> HashMap<CoreBinderId, usize> {
    copies.retain(|binder, n| {
        *n = (*n).min(other.get(binder).copied().unwrap_or(0));
        *n > 0
    });
    copies
}

fn pattern_binders<'a>(pat: &'a CorePat, out: &mut Vec<&'a CoreBinder>) {
    match pat {
        CorePat::Var(binder) => out.push(binder),
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            for field in fields {
                pattern_binders(field, out);
            }
        }
        CorePat::Lit(_) | CorePat::Wildcard | CorePat::EmptyList => {}
    }
}

/// Reports every release of one of the `borrowed` parameters in `expr`.
fn check_borrowed_kept(
    expr: &AetherExpr,
    borrowed: &[crate::core::CoreBinderId],
    errors: &mut Vec<AetherError>,
) {
    let released = |var: &crate::core::CoreVarRef| {
        var.binder.is_some_and(|binder| borrowed.contains(&binder)).then(|| AetherError {
            kind: AetherErrorKind::BorrowedParamReleased,
            message: format!(
                "borrowed parameter {:?} is released by the function that borrows it",
                var.binder
            ),
        })
    };
    let mut walk = |child: &AetherExpr| check_borrowed_kept(child, borrowed, errors);
    match expr {
        AetherExpr::Var { .. } | AetherExpr::Lit(_, _) => {}
        AetherExpr::Lam { body, .. }
        | AetherExpr::Return { value: body, .. }
        | AetherExpr::Dup { body, .. } => walk(body),
        AetherExpr::Drop { var, body, .. } | AetherExpr::FreeShell { var, body, .. } => {
            errors.extend(released(var));
            check_borrowed_kept(body, borrowed, errors);
        }
        AetherExpr::App { func, args, .. } | AetherExpr::AetherCall { func, args, .. } => {
            walk(func);
            args.iter().for_each(walk);
        }
        AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
            walk(rhs);
            walk(body);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            bindings.iter().for_each(|(_, rhs)| walk(rhs));
            walk(body);
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            walk(scrutinee);
            for alt in alts {
                if let Some(guard) = &alt.guard {
                    walk(guard);
                }
                walk(&alt.rhs);
            }
        }
        AetherExpr::Con { fields: args, .. }
        | AetherExpr::PrimOp { args, .. }
        | AetherExpr::Perform { args, .. } => args.iter().for_each(walk),
        AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
            walk(object)
        }
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                walk(parameter);
            }
            walk(body);
            handlers.iter().for_each(|handler| walk(&handler.body));
        }
        AetherExpr::Reuse { token, fields, .. } => {
            errors.extend(released(token));
            fields.iter().for_each(|field| check_borrowed_kept(field, borrowed, errors));
        }
        AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, .. } => {
            errors.extend(released(scrutinee));
            check_borrowed_kept(unique_body, borrowed, errors);
            check_borrowed_kept(shared_body, borrowed, errors);
        }
    }
}

/// Verify optional non-fatal diagnostics for an expression.
pub fn verify_diagnostics(expr: &CoreExpr) -> Vec<AetherDiagnostic> {
    verify_diagnostics_aether(&AetherExpr::from_core(expr.clone()))
}

/// Verify optional non-fatal diagnostics for a backend-only Aether expression.
pub fn verify_diagnostics_aether(expr: &AetherExpr) -> Vec<AetherDiagnostic> {
    let mut diags = Vec::new();
    check_diagnostics(expr, &mut diags);
    diags
}

/// Whether every path through `expr` returns from the function, so that
/// nothing after it runs.
fn leaves(expr: &AetherExpr) -> bool {
    match expr {
        AetherExpr::Return { .. } => true,
        AetherExpr::Let { rhs, body, .. } => leaves(rhs) || leaves(body),
        AetherExpr::Case { alts, .. } => alts.iter().all(|alt| leaves(&alt.rhs)),
        AetherExpr::Dup { body, .. }
        | AetherExpr::Drop { body, .. }
        | AetherExpr::FreeShell { body, .. } => leaves(body),
        _ => false,
    }
}

/// Checks that no path releases a binder twice. `released` holds the
/// binders released so far on the path being walked, in evaluation order;
/// a case's arms each continue from it, and what follows the case continues
/// from every arm.
fn check_single_release(
    expr: &AetherExpr,
    released: &mut Vec<crate::core::CoreBinderId>,
    errors: &mut Vec<AetherError>,
) {
    let release = |var: &crate::core::CoreVarRef,
                   released: &mut Vec<crate::core::CoreBinderId>,
                   errors: &mut Vec<AetherError>| {
        let Some(binder) = var.binder else {
            return;
        };
        if released.contains(&binder) {
            errors.push(AetherError {
                kind: AetherErrorKind::DoubleDrop,
                message: format!("binder {binder:?} is released twice on one path"),
            });
        } else {
            released.push(binder);
        }
    };
    match expr {
        AetherExpr::Var { .. } | AetherExpr::Lit(_, _) => {}
        // Another function: its own paths.
        AetherExpr::Lam { body, .. } => check_single_release(body, &mut Vec::new(), errors),
        AetherExpr::Return { value, .. } => check_single_release(value, released, errors),
        AetherExpr::App { func, args, .. } | AetherExpr::AetherCall { func, args, .. } => {
            check_single_release(func, released, errors);
            for arg in args {
                check_single_release(arg, released, errors);
            }
        }
        AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
            check_single_release(rhs, released, errors);
            check_single_release(body, released, errors);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                check_single_release(rhs, released, errors);
            }
            check_single_release(body, released, errors);
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            check_single_release(scrutinee, released, errors);
            // A failed guard falls through to the next arm with what it
            // released.
            let mut fallthrough = released.clone();
            for alt in alts {
                let mut path = fallthrough.clone();
                if let Some(guard) = &alt.guard {
                    check_single_release(guard, &mut path, errors);
                    fallthrough.clone_from(&path);
                }
                check_single_release(&alt.rhs, &mut path, errors);
                if leaves(&alt.rhs) {
                    continue;
                }
                for binder in path {
                    if !released.contains(&binder) {
                        released.push(binder);
                    }
                }
            }
        }
        AetherExpr::Con { fields: args, .. }
        | AetherExpr::PrimOp { args, .. }
        | AetherExpr::Perform { args, .. } => {
            for arg in args {
                check_single_release(arg, released, errors);
            }
        }
        AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
            check_single_release(object, released, errors)
        }
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                check_single_release(parameter, released, errors);
            }
            check_single_release(body, released, errors);
            // Each clause runs as a function of its own.
            for handler in handlers {
                check_single_release(&handler.body, &mut Vec::new(), errors);
            }
        }
        AetherExpr::Dup { body, .. } => check_single_release(body, released, errors),
        AetherExpr::Drop { var, body, .. } | AetherExpr::FreeShell { var, body, .. } => {
            release(var, released, errors);
            check_single_release(body, released, errors);
        }
        AetherExpr::Reuse { token, fields, .. } => {
            for field in fields {
                check_single_release(field, released, errors);
            }
            release(token, released, errors);
        }
        AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, .. } => {
            // Each side releases the scrutinee explicitly: reuse on the
            // unique side, a drop after the copies on the shared side.
            let entry = released.clone();
            if scrutinee.binder.is_some_and(|binder| entry.contains(&binder)) {
                release(scrutinee, &mut entry.clone(), errors);
            }
            let mut unique = entry.clone();
            check_single_release(unique_body, &mut unique, errors);
            let mut shared = entry.clone();
            check_single_release(shared_body, &mut shared, errors);
            for binder in unique.into_iter().chain(shared).chain(scrutinee.binder) {
                if !released.contains(&binder) {
                    released.push(binder);
                }
            }
        }
    }
}

/// What one path has released, for [`check_reads_after_release`].
#[derive(Clone, Default)]
struct ReleasedSoFar {
    /// Each binder the path released: `None` for one released itself,
    /// `Some(holder)` for a view that went when `holder` was released.
    gone: HashMap<CoreBinderId, Option<CoreBinderId>>,
    /// Each view, by the value it was read out of: a pattern binder of a
    /// match on that value, or `let y = x.i`, when its value is counted.
    parents: HashMap<CoreBinderId, CoreBinderId>,
    /// Views that took a reference of their own on every path here, and so
    /// outlive the value they were read out of, until an owned use or a
    /// release hands that reference over.
    copied: HashSet<CoreBinderId>,
    /// Binders that need no count: an owned use copies the value, so it
    /// gives nothing away.
    unboxed: HashSet<CoreBinderId>,
    /// Binders bound in this definition. A top-level function or value is
    /// not counted here: lowering copies it at each use (0189 F3-2c).
    local: HashSet<CoreBinderId>,
    /// References a `Dup` added on every path here and that nothing gave
    /// away yet: an owned use hands one of these over first.
    extra: HashMap<CoreBinderId, usize>,
    /// The first name each field of a value got, by the value and the field's
    /// index. The cell holds one reference per field, however many times it is
    /// matched.
    fields: HashMap<(CoreBinderId, usize), CoreBinderId>,
    /// Later names of a value, by its first: a field matched again, a whole
    /// value named by its arm, or `let y = x`. They share what the first name
    /// holds.
    same: HashMap<CoreBinderId, CoreBinderId>,
    /// Values on their unique path whose cell is still to be reused or freed.
    /// Each field's reference has gone to its name.
    shells: HashSet<CoreBinderId>,
}

impl ReleasedSoFar {
    /// The first name of the value `binder` names.
    fn first_name(&self, binder: CoreBinderId) -> CoreBinderId {
        self.same.get(&binder).copied().unwrap_or(binder)
    }

    /// `binder` names a value read out of `holder`: its field at `index`, or
    /// one further in.
    fn view(&mut self, binder: &CoreBinder, holder: CoreBinderId, index: Option<usize>) {
        // An unboxed field is a copy of the value, not a view.
        if !binder.rep.needs_rc() {
            return;
        }
        let holder = self.first_name(holder);
        if let Some(index) = index {
            let first = *self.fields.entry((holder, index)).or_insert(binder.id);
            if first != binder.id {
                self.same.insert(binder.id, first);
                return;
            }
        }
        self.parents.insert(binder.id, holder);
    }

    fn read(&self, binder: CoreBinderId, errors: &mut Vec<AetherError>) {
        let binder = self.first_name(binder);
        let message = match self.gone.get(&binder) {
            None => return,
            Some(None) => format!("binder {binder:?} is read after it was released"),
            Some(Some(holder)) => {
                format!("view {binder:?} is read after {holder:?}, which holds it, was released")
            }
        };
        errors.push(AetherError { kind: AetherErrorKind::UsedAfterRelease, message });
    }

    /// Checks that `binder` has a reference to release: not one it gave away,
    /// and not one that the value it was read out of still holds.
    fn owns(&self, binder: CoreBinderId, errors: &mut Vec<AetherError>) {
        let binder = self.first_name(binder);
        if self.extra.contains_key(&binder) {
            return;
        }
        let message = if self.gone.contains_key(&binder) {
            format!("binder {binder:?} is released after its last reference was given away")
        } else if let Some(holder) = self.parents.get(&binder)
            && !self.gone.contains_key(holder)
        {
            format!("view {binder:?} is released without a copy while {holder:?} holds it")
        } else {
            return;
        };
        errors.push(AetherError { kind: AetherErrorKind::DoubleDrop, message });
    }

    /// Releases `binder`, and with it each view read out of it, at any
    /// depth, that has no copy of its own.
    fn release(&mut self, binder: CoreBinderId) {
        // A view that releases its own copy is a view again.
        self.copied.remove(&binder);
        self.release_cell(binder);
        self.release_views(binder);
    }

    fn release_views(&mut self, binder: CoreBinderId) {
        let views: Vec<CoreBinderId> =
            self.parents.keys().copied().filter(|view| self.held_only_by(*view, binder)).collect();
        for view in views {
            self.gone.entry(view).or_insert(Some(binder));
        }
    }

    fn bind(&mut self, binder: &CoreBinder) {
        self.local.insert(binder.id);
        if !binder.rep.needs_rc() {
            self.unboxed.insert(binder.id);
        }
    }

    /// A function body nested in this path: it starts with nothing released,
    /// binding `params`.
    fn function<'a>(&self, params: impl IntoIterator<Item = &'a CoreBinder>) -> Self {
        let mut body =
            Self { unboxed: self.unboxed.clone(), local: self.local.clone(), ..Self::default() };
        for param in params {
            body.bind(param);
        }
        body
    }

    /// `arg` is given to an owned position: a bare binder hands its
    /// reference over, and the receiver may free it, with every view read
    /// out of it that has no copy of its own (audit L9).
    fn give(&mut self, arg: &AetherExpr) {
        if let Some(binder) = self.counted_name(arg) {
            self.hand_over(binder);
        }
    }

    /// Gives each of `args` to one receiver. They were all read before any was
    /// given, so only this can tell that two of them share one reference.
    fn give_all<'a>(
        &mut self,
        args: impl Iterator<Item = &'a AetherExpr> + Clone,
        errors: &mut Vec<AetherError>,
    ) {
        // The read has reported these already.
        let gone_before: HashSet<CoreBinderId> = args
            .clone()
            .filter_map(|arg| self.counted_name(arg))
            .filter(|binder| self.gone.contains_key(binder))
            .collect();
        for arg in args {
            if let Some(binder) = self.counted_name(arg)
                && !self.extra.contains_key(&binder)
                && !gone_before.contains(&binder)
                && let Some(holder) = self.gone.get(&binder)
            {
                let message = match holder {
                    None => format!("binder {binder:?} is given away twice with one reference"),
                    Some(holder) => {
                        format!("view {binder:?} is given away with {holder:?}, which holds it")
                    }
                };
                errors.push(AetherError { kind: AetherErrorKind::DoubleDrop, message });
            }
            self.give(arg);
        }
    }

    /// The first name of the counted local value that `expr` gives, if it is
    /// one. `dup x in x` gives `x`, by the copy the `Dup` made.
    fn counted_name(&self, expr: &AetherExpr) -> Option<CoreBinderId> {
        match expr {
            AetherExpr::Dup { body, .. } => self.counted_name(body),
            AetherExpr::Var { var, .. } => var
                .binder
                .filter(|binder| self.local.contains(binder) && !self.unboxed.contains(binder))
                .map(|binder| self.first_name(binder)),
            _ => None,
        }
    }

    /// `binder` gives one reference away: a copy a `Dup` made on this path
    /// if one is left, else its own.
    fn hand_over(&mut self, binder: CoreBinderId) {
        let binder = self.first_name(binder);
        match self.extra.get_mut(&binder) {
            Some(count) if *count > 1 => *count -= 1,
            Some(_) => {
                // The last copy is gone: a view is a view again, and gone with
                // its holder if that was released while the copy kept it.
                self.extra.remove(&binder);
                self.copied.remove(&binder);
                if let Some(holder) = self.released_holder(binder) {
                    self.gone.entry(binder).or_insert(Some(holder));
                    self.release_views(binder);
                }
            }
            None => self.release(binder),
        }
    }

    /// Releases `binder` alone: a drop-specialized match hands its fields
    /// over, so their views stay.
    fn release_cell(&mut self, binder: CoreBinderId) {
        self.gone.entry(binder).or_insert(None);
    }

    /// Starts the unique path of `cell`: each field it holds gives its
    /// reference to the field's name.
    fn open_shell(&mut self, cell: CoreBinderId) {
        let names: Vec<CoreBinderId> = self
            .fields
            .iter()
            .filter(|((holder, _), _)| *holder == cell)
            .map(|(_, name)| *name)
            .collect();
        for name in names {
            self.copied.insert(name);
            *self.extra.entry(name).or_insert(0) += 1;
        }
        self.shells.insert(cell);
    }

    /// Reuses or frees the cell of a unique path. A field that still has the
    /// reference it was handed owns it from here, as any other binder does.
    fn close_shell(&mut self, cell: CoreBinderId) {
        self.shells.remove(&cell);
        self.release_cell(cell);
        let views: Vec<CoreBinderId> = self
            .parents
            .iter()
            .filter(|(_, holder)| **holder == cell)
            .map(|(view, _)| *view)
            .collect();
        for view in views {
            self.parents.remove(&view);
            match self.extra.get_mut(&view) {
                Some(count) if *count > 1 => *count -= 1,
                Some(_) => {
                    self.extra.remove(&view);
                    self.copied.remove(&view);
                }
                None => {}
            }
        }
    }

    /// The nearest value holding `view`, at any depth, that is released, or
    /// that handed its fields over. A value with a copy of its own keeps what
    /// it holds.
    fn released_holder(&self, view: CoreBinderId) -> Option<CoreBinderId> {
        let mut current = view;
        // A view's parent chain is acyclic; the bound is only a guard.
        for _ in 0..64 {
            let &parent = self.parents.get(&current)?;
            if self.gone.contains_key(&parent) || self.shells.contains(&parent) {
                return Some(parent);
            }
            if self.copied.contains(&parent) {
                return None;
            }
            current = parent;
        }
        None
    }

    fn held_only_by(&self, view: CoreBinderId, holder: CoreBinderId) -> bool {
        let mut current = view;
        // A view's parent chain is acyclic; the bound is only a guard.
        for _ in 0..64 {
            if self.copied.contains(&current) {
                return false;
            }
            match self.parents.get(&current) {
                Some(&parent) if parent == holder => return true,
                Some(&parent) => current = parent,
                None => return false,
            }
        }
        false
    }

    /// Joins two paths: what either released is gone, and a view is copied
    /// only if both copied it.
    fn merge(&mut self, other: Self) {
        for (binder, holder) in other.gone {
            self.gone.entry(binder).or_insert(holder);
        }
        self.parents.extend(other.parents);
        self.copied.retain(|binder| other.copied.contains(binder));
        self.unboxed.extend(other.unboxed);
        self.local.extend(other.local);
        self.extra.retain(|binder, count| match other.extra.get(binder) {
            Some(theirs) => {
                *count = (*count).min(*theirs);
                true
            }
            None => false,
        });
        self.fields.retain(|field, name| other.fields.get(field) == Some(name));
        self.same.extend(other.same);
        self.shells.extend(other.shells);
    }
}

/// Whether some path through `expr` reads a binder after releasing it. The
/// reuse pass asks this of a unique path before keeping it: a plan that fails
/// here would be a use after free in a build that does not run the contract.
pub(super) fn reads_after_release(expr: &AetherExpr) -> bool {
    let mut errors = Vec::new();
    check_reads_after_release(expr, &mut ReleasedSoFar::default(), &mut errors);
    !errors.is_empty()
}

/// Checks that no path reads a binder after releasing it, or reads a view
/// after releasing the value it was read out of without copying the view
/// first (`dup fields; drop xs`). Giving a bare binder to an owned position
/// counts as releasing it. `UnsafeDrop` looks only inside a `Drop`'s
/// own body; this also covers reads after it, in the body of an enclosing
/// `let` or after an enclosing match.
///
/// Checks too that a path releases only references it has: not one it gave
/// away, nor a view's that the value it was read out of still holds.
fn check_reads_after_release(
    expr: &AetherExpr,
    path: &mut ReleasedSoFar,
    errors: &mut Vec<AetherError>,
) {
    match expr {
        AetherExpr::Var { var, .. } => {
            if let Some(binder) = var.binder {
                path.read(binder, errors);
            }
        }
        AetherExpr::Lit(_, _) => {}
        // Making the closure reads what it captures; its body is another
        // function, with paths of its own.
        AetherExpr::Lam { params, body, .. } => {
            for binder in super::free_vars::collect_free_vars_aether(expr) {
                path.read(binder, errors);
            }
            check_reads_after_release(body, &mut path.function(params), errors);
        }
        AetherExpr::Return { value, .. } => check_reads_after_release(value, path, errors),
        AetherExpr::App { func, args, .. } => {
            check_reads_after_release(func, path, errors);
            for arg in args {
                check_reads_after_release(arg, path, errors);
            }
        }
        AetherExpr::AetherCall { func, args, arg_modes, .. } => {
            check_reads_after_release(func, path, errors);
            for arg in args {
                check_reads_after_release(arg, path, errors);
            }
            let taken = args
                .iter()
                .zip(arg_modes)
                .filter(|(_, mode)| **mode == super::borrow_infer::BorrowMode::Owned)
                .map(|(arg, _)| arg);
            path.give_all(taken, errors);
        }
        AetherExpr::Let { var, rhs, body, .. } => {
            path.bind(var);
            check_reads_after_release(rhs, path, errors);
            if let AetherExpr::TupleField { object, index, .. } = rhs.as_ref()
                && let AetherExpr::Var { var: object, .. } = object.as_ref()
                && let Some(parent) = object.binder
            {
                path.view(var, parent, Some(*index));
            }
            if var.rep.needs_rc()
                && let Some(first) = path.counted_name(rhs)
            {
                path.same.insert(var.id, first);
            }
            check_reads_after_release(body, path, errors);
        }
        AetherExpr::LetRec { var, rhs, body, .. } => {
            path.bind(var);
            check_reads_after_release(rhs, path, errors);
            check_reads_after_release(body, path, errors);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            for (var, _) in bindings {
                path.bind(var);
            }
            for (_, rhs) in bindings {
                check_reads_after_release(rhs, path, errors);
            }
            check_reads_after_release(body, path, errors);
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            check_reads_after_release(scrutinee, path, errors);
            let matched = match scrutinee.as_ref() {
                AetherExpr::Var { var, .. } => var.binder,
                _ => None,
            };
            // A failed guard falls through to the next arm with what it
            // released. Its copies are left out: a guard copies only what it
            // gives away.
            let mut fallthrough = path.clone();
            let mut joined: Option<ReleasedSoFar> = None;
            for alt in alts {
                let mut arm = fallthrough.clone();
                let mut binders = Vec::new();
                pattern_binders(&alt.pat, &mut binders);
                for binder in &binders {
                    arm.bind(binder);
                }
                if let Some(parent) = matched {
                    if let CorePat::Var(whole) = &alt.pat {
                        // The matched value itself, under another name.
                        if whole.rep.needs_rc() {
                            arm.same.insert(whole.id, arm.first_name(parent));
                        }
                    } else {
                        let named = pat_field_binder_ids(&alt.pat).unwrap_or_default();
                        for binder in binders {
                            let index = named.iter().position(|id| *id == Some(binder.id));
                            arm.view(binder, parent, index);
                        }
                    }
                }
                if let Some(guard) = &alt.guard {
                    check_reads_after_release(guard, &mut arm, errors);
                    fallthrough.gone.clone_from(&arm.gone);
                }
                check_reads_after_release(&alt.rhs, &mut arm, errors);
                if leaves(&alt.rhs) {
                    continue;
                }
                match &mut joined {
                    Some(joined) => joined.merge(arm),
                    None => joined = Some(arm),
                }
            }
            if let Some(joined) = joined {
                *path = joined;
            }
        }
        AetherExpr::Con { fields, .. } => {
            for field in fields {
                check_reads_after_release(field, path, errors);
            }
            path.give_all(fields.iter(), errors);
        }
        AetherExpr::PrimOp { op, args, .. } => {
            for arg in args {
                check_reads_after_release(arg, path, errors);
            }
            let taken =
                args.iter().enumerate().filter(|(i, _)| op.takes_arg(*i)).map(|(_, arg)| arg);
            path.give_all(taken, errors);
        }
        // The runtime takes an effect's arguments, and releases them after
        // the clause.
        AetherExpr::Perform { args, .. } => {
            for arg in args {
                check_reads_after_release(arg, path, errors);
            }
            path.give_all(args.iter(), errors);
        }
        AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
            check_reads_after_release(object, path, errors)
        }
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            // The handle gives its state to the runtime.
            if let Some(parameter) = parameter {
                check_reads_after_release(parameter, path, errors);
                path.give(parameter);
            }
            // @KI-186: installing a clause reads what it captures, before the
            // body runs. The VM installs after the initial state and native
            // code before it; reading here, after the state, holds for both.
            for handler in handlers {
                let own: Vec<CoreBinderId> = handler
                    .params
                    .iter()
                    .chain(handler.state.iter())
                    .chain(std::iter::once(&handler.resume))
                    .map(|binder| binder.id)
                    .collect();
                for binder in super::free_vars::collect_free_vars_aether(&handler.body) {
                    if !own.contains(&binder) {
                        path.read(binder, errors);
                    }
                }
            }
            check_reads_after_release(body, path, errors);
            // Each clause runs as a function of its own.
            for handler in handlers {
                let params = handler
                    .params
                    .iter()
                    .chain(handler.state.iter())
                    .chain(std::iter::once(&handler.resume));
                check_reads_after_release(&handler.body, &mut path.function(params), errors);
            }
        }
        AetherExpr::Dup { var, body, .. } => {
            if let Some(binder) = var.binder {
                path.read(binder, errors);
                let binder = path.first_name(binder);
                path.copied.insert(binder);
                *path.extra.entry(binder).or_insert(0) += 1;
            }
            check_reads_after_release(body, path, errors);
        }
        AetherExpr::Drop { var, body, .. } => {
            if let Some(binder) = var.binder {
                path.owns(binder, errors);
                path.hand_over(binder);
            }
            check_reads_after_release(body, path, errors);
        }
        // The cell's references to its fields went to the arm's binders, so
        // only the cell is gone, and those binders are no longer views of it.
        AetherExpr::FreeShell { var, body, .. } => {
            if let Some(binder) = var.binder {
                path.close_shell(path.first_name(binder));
            }
            check_reads_after_release(body, path, errors);
        }
        AetherExpr::Reuse { token, fields, .. } => {
            for field in fields {
                check_reads_after_release(field, path, errors);
            }
            path.give_all(fields.iter(), errors);
            // Off a unique path the reuse stands in for a plain release: it
            // releases the cell's old fields before it writes the new ones.
            if let Some(binder) = token.binder {
                let binder = path.first_name(binder);
                if path.shells.contains(&binder) {
                    path.close_shell(binder);
                } else {
                    path.owns(binder, errors);
                    path.hand_over(binder);
                }
            }
        }
        AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, .. } => {
            let cell = scrutinee.binder.map(|binder| path.first_name(binder));
            let mut shared = path.clone();
            if let Some(cell) = cell {
                path.read(cell, errors);
                if !path.gone.contains_key(&cell) {
                    path.owns(cell, errors);
                }
                path.open_shell(cell);
            }
            check_reads_after_release(unique_body, path, errors);
            check_reads_after_release(shared_body, &mut shared, errors);
            path.merge(shared);
            if let Some(cell) = cell {
                path.shells.remove(&cell);
                path.release_cell(cell);
            }
        }
    }
}

/// Checks that a `FreeShell` frees only the cell of a value whose unique path
/// it is on (`unique` holds those values), and that each unique path disposes
/// of its cell exactly once. A function or a handler clause runs later, when
/// the cell may be shared, so it starts with no unique cells.
fn check_shells(expr: &AetherExpr, unique: &mut Vec<CoreBinderId>, errors: &mut Vec<AetherError>) {
    match expr {
        AetherExpr::Var { .. } | AetherExpr::Lit(_, _) => {}
        AetherExpr::Lam { body, .. } => check_shells(body, &mut Vec::new(), errors),
        AetherExpr::Return { value: body, .. }
        | AetherExpr::Dup { body, .. }
        | AetherExpr::Drop { body, .. }
        | AetherExpr::MemberAccess { object: body, .. }
        | AetherExpr::TupleField { object: body, .. } => check_shells(body, unique, errors),
        AetherExpr::FreeShell { var, body, .. } => {
            if !var.binder.is_some_and(|binder| unique.contains(&binder)) {
                errors.push(AetherError {
                    kind: AetherErrorKind::FreeShellOutsideUniquePath,
                    message: format!(
                        "free_shell of {:?} is not on the unique path of a drop_spec on it",
                        var.binder
                    ),
                });
            }
            check_shells(body, unique, errors);
        }
        AetherExpr::App { func, args, .. } | AetherExpr::AetherCall { func, args, .. } => {
            check_shells(func, unique, errors);
            for arg in args {
                check_shells(arg, unique, errors);
            }
        }
        AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
            check_shells(rhs, unique, errors);
            check_shells(body, unique, errors);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                check_shells(rhs, unique, errors);
            }
            check_shells(body, unique, errors);
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            check_shells(scrutinee, unique, errors);
            for alt in alts {
                if let Some(guard) = &alt.guard {
                    check_shells(guard, unique, errors);
                }
                check_shells(&alt.rhs, unique, errors);
            }
        }
        AetherExpr::Con { fields: args, .. }
        | AetherExpr::Reuse { fields: args, .. }
        | AetherExpr::PrimOp { args, .. }
        | AetherExpr::Perform { args, .. } => {
            for arg in args {
                check_shells(arg, unique, errors);
            }
        }
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                check_shells(parameter, unique, errors);
            }
            check_shells(body, unique, errors);
            for handler in handlers {
                check_shells(&handler.body, &mut Vec::new(), errors);
            }
        }
        AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, .. } => {
            // An unresolved scrutinee is reported by `check_contract`.
            if let Some(cell) = scrutinee.binder {
                if !super::analysis::uses_shell_on_every_path(unique_body, cell, true) {
                    errors.push(AetherError {
                        kind: AetherErrorKind::ShellNotDisposed,
                        message: format!(
                            "drop_spec on {cell:?}: a unique path does not reuse or free the cell exactly once"
                        ),
                    });
                }
                unique.push(cell);
                check_shells(unique_body, unique, errors);
                unique.pop();
            } else {
                check_shells(unique_body, unique, errors);
            }
            check_shells(shared_body, unique, errors);
        }
    }
}

/// Checks that each `Reuse` writes into the cell of a value an enclosing arm
/// matched with the same constructor: the cell is written in place with no
/// size check (audit M1). Like the `reuse` pass, it forgets the arms inside a
/// function, a handler clause, a guard and a scrutinee.
fn check_reuse_tokens(
    expr: &AetherExpr,
    arm: Option<&ArmShape<'_>>,
    errors: &mut Vec<AetherError>,
) {
    match expr {
        AetherExpr::Var { .. } | AetherExpr::Lit(_, _) => {}
        AetherExpr::Lam { body, .. } => check_reuse_tokens(body, None, errors),
        AetherExpr::Return { value, .. } => check_reuse_tokens(value, arm, errors),
        AetherExpr::App { func, args, .. } | AetherExpr::AetherCall { func, args, .. } => {
            check_reuse_tokens(func, arm, errors);
            for arg in args {
                check_reuse_tokens(arg, arm, errors);
            }
        }
        AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
            check_reuse_tokens(rhs, arm, errors);
            check_reuse_tokens(body, arm, errors);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                check_reuse_tokens(rhs, arm, errors);
            }
            check_reuse_tokens(body, arm, errors);
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            check_reuse_tokens(scrutinee, None, errors);
            let matched = match scrutinee.as_ref() {
                AetherExpr::Var { var, .. } => var.binder,
                _ => None,
            };
            for alt in alts {
                if let Some(guard) = &alt.guard {
                    check_reuse_tokens(guard, None, errors);
                }
                let shape = match (matched, &alt.pat) {
                    (Some(scrutinee), CorePat::Con { tag, .. }) => {
                        Some(ArmShape { scrutinee, binders: None, tag, outer: arm })
                    }
                    _ => None,
                };
                check_reuse_tokens(&alt.rhs, shape.as_ref().or(arm), errors);
            }
        }
        AetherExpr::Con { fields: args, .. }
        | AetherExpr::PrimOp { args, .. }
        | AetherExpr::Perform { args, .. } => {
            for arg in args {
                check_reuse_tokens(arg, arm, errors);
            }
        }
        AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
            check_reuse_tokens(object, arm, errors);
        }
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                check_reuse_tokens(parameter, arm, errors);
            }
            check_reuse_tokens(body, arm, errors);
            for handler in handlers {
                check_reuse_tokens(&handler.body, None, errors);
            }
        }
        AetherExpr::Dup { body, .. }
        | AetherExpr::Drop { body, .. }
        | AetherExpr::FreeShell { body, .. } => {
            check_reuse_tokens(body, arm, errors);
        }
        AetherExpr::Reuse { token, tag, fields, .. } => {
            // An unresolved token is reported by `check_contract`.
            if let Some(binder) = token.binder
                && ArmShape::matched_by(arm, Some(binder)).1 != Some(tag)
            {
                errors.push(AetherError {
                    kind: AetherErrorKind::ReuseOfUnmatchedToken,
                    message: format!(
                        "reuse token {binder:?} is not the value an enclosing {tag:?} arm matched"
                    ),
                });
            }
            for field in fields {
                check_reuse_tokens(field, arm, errors);
            }
        }
        AetherExpr::DropSpecialized { unique_body, shared_body, .. } => {
            check_reuse_tokens(unique_body, arm, errors);
            check_reuse_tokens(shared_body, arm, errors);
        }
    }
}

fn check_contract(expr: &AetherExpr, errors: &mut Vec<AetherError>) {
    match expr {
        AetherExpr::Var { .. } | AetherExpr::Lit(_, _) => {}
        AetherExpr::Lam { body, .. } | AetherExpr::Return { value: body, .. } => {
            check_contract(body, errors)
        }
        AetherExpr::App { func, args, .. } => {
            check_contract(func, errors);
            for arg in args {
                check_contract(arg, errors);
            }
        }
        AetherExpr::AetherCall { func, args, arg_modes, guarded_borrowed_args, .. } => {
            if args.len() != arg_modes.len() {
                errors.push(AetherError {
                    kind: AetherErrorKind::InvalidAetherCallModes,
                    message: format!(
                        "aether_call argument count {} does not match mode count {}",
                        args.len(),
                        arg_modes.len()
                    ),
                });
            }
            if args.len() != guarded_borrowed_args.len() {
                errors.push(AetherError {
                    kind: AetherErrorKind::InvalidAetherCallGuards,
                    message: format!(
                        "aether_call argument count {} does not match guard count {}",
                        args.len(),
                        guarded_borrowed_args.len()
                    ),
                });
            }
            check_contract(func, errors);
            for arg in args {
                check_contract(arg, errors);
            }
        }
        AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
            check_contract(rhs, errors);
            check_contract(body, errors);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                check_contract(rhs, errors);
            }
            check_contract(body, errors);
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            check_contract(scrutinee, errors);
            for alt in alts {
                if let Some(guard) = &alt.guard {
                    check_contract(guard, errors);
                }
                check_contract(&alt.rhs, errors);
            }
        }
        AetherExpr::Con { fields, .. } => {
            for field in fields {
                check_contract(field, errors);
            }
        }
        AetherExpr::PrimOp { args, .. } | AetherExpr::Perform { args, .. } => {
            for arg in args {
                check_contract(arg, errors);
            }
        }
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                check_contract(parameter, errors);
            }
            check_contract(body, errors);
            for handler in handlers {
                check_contract(&handler.body, errors);
            }
        }
        AetherExpr::Dup { var, body, .. } => {
            if var.binder.is_none() {
                errors.push(AetherError {
                    kind: AetherErrorKind::UnresolvedAetherVar,
                    message: format!("dup uses unresolved variable `{}`", var.name.as_u32()),
                });
            }
            check_contract(body, errors);
        }
        AetherExpr::Drop { var, body, .. } => {
            if let Some(id) = var.binder {
                if let Some(&count) = use_counts_aether(body).get(&id)
                    && count > 0
                {
                    errors.push(AetherError {
                        kind: AetherErrorKind::UnsafeDrop,
                        message: format!(
                            "drop of `{}` is unsafe: variable still has {} use(s) in body",
                            var.name.as_u32(),
                            count
                        ),
                    });
                }
            } else {
                errors.push(AetherError {
                    kind: AetherErrorKind::UnresolvedAetherVar,
                    message: format!("drop uses unresolved variable `{}`", var.name.as_u32()),
                });
            }
            check_contract(body, errors);
        }
        AetherExpr::FreeShell { var, body, .. } => {
            if let Some(id) = var.binder {
                if let Some(&count) = use_counts_aether(body).get(&id)
                    && count > 0
                {
                    errors.push(AetherError {
                        kind: AetherErrorKind::UnsafeDrop,
                        message: format!(
                            "free_shell of `{}` is unsafe: variable still has {} use(s) in body",
                            var.name.as_u32(),
                            count
                        ),
                    });
                }
            } else {
                errors.push(AetherError {
                    kind: AetherErrorKind::UnresolvedAetherVar,
                    message: format!("free_shell uses unresolved variable `{}`", var.name.as_u32()),
                });
            }
            check_contract(body, errors);
        }
        AetherExpr::Reuse { token, tag, fields, field_mask, .. } => {
            if token.binder.is_none() {
                errors.push(AetherError {
                    kind: AetherErrorKind::UnresolvedAetherVar,
                    message: format!("reuse uses unresolved token `{}`", token.name.as_u32()),
                });
            }
            if !is_heap_tag(tag) {
                errors.push(AetherError {
                    kind: AetherErrorKind::InvalidReuseTag,
                    message: format!("reuse uses non-heap constructor tag `{:?}`", tag),
                });
            }
            if let Some(token_id) = token.binder
                && fields.iter().any(|field| use_counts_aether(field).contains_key(&token_id))
            {
                errors.push(AetherError {
                    kind: AetherErrorKind::ReuseTokenEscapesIntoFields,
                    message: format!(
                        "reuse token `{}` escapes into constructor fields",
                        token.name.as_u32()
                    ),
                });
            }
            if let Some(mask) = field_mask
                && !field_mask_fits(*mask, fields.len())
            {
                errors.push(AetherError {
                    kind: AetherErrorKind::InvalidFieldMask,
                    message: format!(
                        "reuse field_mask=0b{:b} exceeds constructor arity {}",
                        mask,
                        fields.len()
                    ),
                });
            }
            for field in fields {
                check_contract(field, errors);
            }
        }
        AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, .. } => {
            let Some(scrutinee_id) = scrutinee.binder else {
                errors.push(AetherError {
                    kind: AetherErrorKind::InvalidDropSpecializedScrutinee,
                    message: format!(
                        "drop_spec uses unresolved scrutinee `{}`",
                        scrutinee.name.as_u32()
                    ),
                });
                check_contract(unique_body, errors);
                check_contract(shared_body, errors);
                return;
            };

            let unique_count =
                invalid_drop_specialized_uses_aether(unique_body, scrutinee_id, false);
            if unique_count > 0 {
                errors.push(AetherError {
                    kind: AetherErrorKind::InvalidDropSpecializedUse,
                    message: format!(
                        "drop_spec unique branch still uses scrutinee `{}` {} time(s)",
                        scrutinee.name.as_u32(),
                        unique_count
                    ),
                });
            }
            let shared_count =
                invalid_drop_specialized_uses_aether(shared_body, scrutinee_id, true);
            if shared_count > 0 {
                errors.push(AetherError {
                    kind: AetherErrorKind::InvalidDropSpecializedUse,
                    message: format!(
                        "drop_spec shared branch still uses scrutinee `{}` {} time(s)",
                        scrutinee.name.as_u32(),
                        shared_count
                    ),
                });
            }
            check_contract(unique_body, errors);
            check_contract(shared_body, errors);
        }
        AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
            check_contract(object, errors);
        }
    }
}

fn check_diagnostics(expr: &AetherExpr, diags: &mut Vec<AetherDiagnostic>) {
    match expr {
        AetherExpr::Case { scrutinee, alts, .. } => {
            check_diagnostics(scrutinee, diags);
            for alt in alts {
                let destr_tag = pat_constructor_tag(&alt.pat);
                if let Some(destr_tag) = destr_tag
                    && let Some(con_tag) = find_con_in_body(&alt.rhs, Some(&destr_tag))
                    && tags_compatible(&destr_tag, &con_tag)
                    && !has_reuse_for_tag(&alt.rhs, &con_tag)
                {
                    let scrutinee_var = match scrutinee.as_ref() {
                        AetherExpr::Var { var, .. } => Some(*var),
                        _ => None,
                    };
                    let reason = scrutinee_var
                        .as_ref()
                        .and_then(|var| {
                            diagnose_drop_body(
                                var,
                                &alt.rhs,
                                pat_field_binder_ids(&alt.pat).as_deref(),
                                Some(&destr_tag),
                                None,
                            )
                        })
                        .map(|reason| reason.as_str());
                    diags.push(AetherDiagnostic {
                        kind: AetherDiagnosticKind::MissedReuse,
                        message: if let Some(reason) = reason {
                            format!(
                                "MISSED REUSE ({reason}): Case arm destructures {:?} and constructs {:?}",
                                destr_tag, con_tag
                            )
                        } else {
                            format!(
                                "MISSED REUSE: Case arm destructures {:?} and constructs {:?} — could reuse allocation",
                                destr_tag, con_tag
                            )
                        },
                    });
                }
                check_diagnostics(&alt.rhs, diags);
                if let Some(g) = &alt.guard {
                    check_diagnostics(g, diags);
                }
            }
        }
        AetherExpr::Dup { body, .. }
        | AetherExpr::Drop { body, .. }
        | AetherExpr::FreeShell { body, .. } => check_diagnostics(body, diags),
        AetherExpr::Reuse { fields, .. } | AetherExpr::Con { fields, .. } => {
            for f in fields {
                check_diagnostics(f, diags);
            }
        }
        AetherExpr::Lam { body, .. } | AetherExpr::Return { value: body, .. } => {
            check_diagnostics(body, diags)
        }
        AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
            check_diagnostics(rhs, diags);
            check_diagnostics(body, diags);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                check_diagnostics(rhs, diags);
            }
            check_diagnostics(body, diags);
        }
        AetherExpr::App { func, args, .. } | AetherExpr::AetherCall { func, args, .. } => {
            check_diagnostics(func, diags);
            for a in args {
                check_diagnostics(a, diags);
            }
        }
        AetherExpr::PrimOp { args, .. } | AetherExpr::Perform { args, .. } => {
            for a in args {
                check_diagnostics(a, diags);
            }
        }
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                check_diagnostics(parameter, diags);
            }
            check_diagnostics(body, diags);
            for h in handlers {
                check_diagnostics(&h.body, diags);
            }
        }
        // The shared path is the unique one with the cell still held: reuse
        // there is blocked for every token (reuse.rs passes the scrutinee as
        // `blocked_outer_token`), so a missed reuse on it can never be fixed,
        // and what else it holds the unique path holds too.
        AetherExpr::DropSpecialized { unique_body, .. } => {
            check_diagnostics(unique_body, diags);
        }
        AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
            check_diagnostics(object, diags);
        }
        AetherExpr::Var { .. } | AetherExpr::Lit(_, _) => {}
    }
}

fn field_mask_fits(mask: u64, arity: usize) -> bool {
    if arity >= u64::BITS as usize {
        true
    } else {
        let valid_bits = if arity == 0 { 0 } else { (1u64 << arity) - 1 };
        mask & !valid_bits == 0
    }
}

fn invalid_drop_specialized_uses_aether(
    expr: &AetherExpr,
    scrutinee_id: crate::core::CoreBinderId,
    count_reuse_token: bool,
) -> usize {
    match expr {
        AetherExpr::Var { var, .. } => usize::from(var.binder == Some(scrutinee_id)),
        AetherExpr::Lit(_, _) => 0,
        AetherExpr::Lam { body, .. } | AetherExpr::Return { value: body, .. } => {
            invalid_drop_specialized_uses_aether(body, scrutinee_id, count_reuse_token)
        }
        // The shared side may lend the cell to a call that only reads it, as a
        // consuming clone does when it walks a shared value with the original
        // (0200 C3). Its count is at least 2 there, so the read is safe until
        // the side's one release, and check_reads_after_release rejects a read
        // after it.
        AetherExpr::AetherCall { func, args, arg_modes, .. } if count_reuse_token => {
            invalid_drop_specialized_uses_aether(func, scrutinee_id, count_reuse_token)
                + args
                    .iter()
                    .zip(arg_modes.iter().map(Some).chain(std::iter::repeat(None)))
                    .map(|(arg, mode)| match (arg, mode) {
                        (
                            AetherExpr::Var { var, .. },
                            Some(super::borrow_infer::BorrowMode::Borrowed),
                        ) if var.binder == Some(scrutinee_id) => 0,
                        _ => invalid_drop_specialized_uses_aether(
                            arg,
                            scrutinee_id,
                            count_reuse_token,
                        ),
                    })
                    .sum::<usize>()
        }
        AetherExpr::App { func, args, .. } | AetherExpr::AetherCall { func, args, .. } => {
            invalid_drop_specialized_uses_aether(func, scrutinee_id, count_reuse_token)
                + args
                    .iter()
                    .map(|arg| {
                        invalid_drop_specialized_uses_aether(arg, scrutinee_id, count_reuse_token)
                    })
                    .sum::<usize>()
        }
        AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
            invalid_drop_specialized_uses_aether(rhs, scrutinee_id, count_reuse_token)
                + invalid_drop_specialized_uses_aether(body, scrutinee_id, count_reuse_token)
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            bindings
                .iter()
                .map(|(_, rhs)| {
                    invalid_drop_specialized_uses_aether(rhs, scrutinee_id, count_reuse_token)
                })
                .sum::<usize>()
                + invalid_drop_specialized_uses_aether(body, scrutinee_id, count_reuse_token)
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            invalid_drop_specialized_uses_aether(scrutinee, scrutinee_id, count_reuse_token)
                + alts
                    .iter()
                    .map(|alt| {
                        invalid_drop_specialized_uses_aether(
                            &alt.rhs,
                            scrutinee_id,
                            count_reuse_token,
                        ) + alt
                            .guard
                            .as_ref()
                            .map(|g| {
                                invalid_drop_specialized_uses_aether(
                                    g,
                                    scrutinee_id,
                                    count_reuse_token,
                                )
                            })
                            .unwrap_or(0)
                    })
                    .sum::<usize>()
        }
        AetherExpr::Con { fields, .. } | AetherExpr::PrimOp { args: fields, .. } => fields
            .iter()
            .map(|field| {
                invalid_drop_specialized_uses_aether(field, scrutinee_id, count_reuse_token)
            })
            .sum(),
        AetherExpr::Perform { args, .. } => args
            .iter()
            .map(|arg| invalid_drop_specialized_uses_aether(arg, scrutinee_id, count_reuse_token))
            .sum(),
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            parameter.as_ref().map_or(0, |parameter| {
                invalid_drop_specialized_uses_aether(parameter, scrutinee_id, count_reuse_token)
            }) + invalid_drop_specialized_uses_aether(body, scrutinee_id, count_reuse_token)
                + handlers
                    .iter()
                    .map(|h| {
                        invalid_drop_specialized_uses_aether(
                            &h.body,
                            scrutinee_id,
                            count_reuse_token,
                        )
                    })
                    .sum::<usize>()
        }
        AetherExpr::Drop { var, body, .. } => {
            usize::from(!count_reuse_token && var.binder == Some(scrutinee_id))
                + invalid_drop_specialized_uses_aether(body, scrutinee_id, count_reuse_token)
        }
        AetherExpr::Dup { var, body, .. } => {
            usize::from(var.binder == Some(scrutinee_id))
                + invalid_drop_specialized_uses_aether(body, scrutinee_id, count_reuse_token)
        }
        // Disposes of the cell as a reuse does: right on the unique side only.
        AetherExpr::FreeShell { var, body, .. } => {
            usize::from(count_reuse_token && var.binder == Some(scrutinee_id))
                + invalid_drop_specialized_uses_aether(body, scrutinee_id, count_reuse_token)
        }
        AetherExpr::Reuse { token, fields, .. } => {
            let token_uses = usize::from(count_reuse_token && token.binder == Some(scrutinee_id));
            token_uses
                + fields
                    .iter()
                    .map(|field| {
                        invalid_drop_specialized_uses_aether(field, scrutinee_id, count_reuse_token)
                    })
                    .sum::<usize>()
        }
        AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
            invalid_drop_specialized_uses_aether(object, scrutinee_id, count_reuse_token)
        }
        AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, .. } => {
            usize::from(scrutinee.binder == Some(scrutinee_id))
                + invalid_drop_specialized_uses_aether(unique_body, scrutinee_id, count_reuse_token)
                + invalid_drop_specialized_uses_aether(shared_body, scrutinee_id, count_reuse_token)
        }
    }
}

fn pat_constructor_tag(pat: &CorePat) -> Option<CoreTag> {
    match pat {
        CorePat::Con { tag, .. } => Some(tag.clone()),
        _ => None,
    }
}

fn pat_field_binder_ids(pat: &CorePat) -> Option<Vec<Option<crate::core::CoreBinderId>>> {
    match pat {
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => Some(
            fields
                .iter()
                .map(|field| match field {
                    CorePat::Var(binder) => Some(binder.id),
                    _ => None,
                })
                .collect(),
        ),
        _ => None,
    }
}

fn find_con_in_body(expr: &AetherExpr, expected_tag: Option<&CoreTag>) -> Option<CoreTag> {
    match expr {
        AetherExpr::Reuse { tag, .. } => Some(tag.clone()),
        _ if constructor_shape_for_tag_aether(expr, expected_tag).is_some() => {
            constructor_shape_for_tag_aether(expr, expected_tag).map(|(tag, _, _)| tag)
        }
        AetherExpr::Let { body, .. }
        | AetherExpr::Drop { body, .. }
        | AetherExpr::Dup { body, .. } => find_con_in_body(body, expected_tag),
        _ => None,
    }
}

fn tags_compatible(a: &CoreTag, b: &CoreTag) -> bool {
    match (a, b) {
        (CoreTag::Cons, CoreTag::Cons) => true,
        (CoreTag::Some, CoreTag::Some) => true,
        (CoreTag::Left, CoreTag::Left) => true,
        (CoreTag::Right, CoreTag::Right) => true,
        (CoreTag::Named(a), CoreTag::Named(b)) => a == b,
        _ => false,
    }
}

fn has_reuse_for_tag(expr: &AetherExpr, tag: &CoreTag) -> bool {
    match expr {
        AetherExpr::Reuse { tag: t, .. } => tags_compatible(t, tag),
        AetherExpr::Let { body, .. }
        | AetherExpr::Drop { body, .. }
        | AetherExpr::Dup { body, .. } => has_reuse_for_tag(body, tag),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use crate::aether::{AetherAlt as CoreAlt, AetherExpr as CoreExpr};
    use crate::core::{CoreBinder, CoreBinderId, CoreLit, CorePat, CoreTag, CoreVarRef};
    use crate::diagnostics::position::Span;
    use crate::syntax::interner::Interner;

    use super::{
        AetherDiagnosticKind, AetherErrorKind, verify_contract_aether as verify_contract,
        verify_diagnostics_aether as verify_diagnostics,
    };
    use std::borrow::Borrow;

    fn binder(raw: u32, name: crate::syntax::Identifier) -> CoreBinder {
        CoreBinder::new(CoreBinderId(raw), name)
    }

    fn s() -> Span {
        Span::default()
    }

    fn v<B: Borrow<CoreBinder>>(binder: B) -> CoreExpr {
        CoreExpr::bound_var(*binder.borrow(), s())
    }

    /// Every build checks the contract, and opting out takes an explicit `0`.
    #[test]
    fn every_build_checks_the_contract_unless_told_not_to() {
        assert!(super::gate_from(None));
        assert!(super::gate_from(Some("1")));
        assert!(super::gate_from(Some("")));
        assert!(!super::gate_from(Some("0")));
    }

    #[test]
    fn contract_rejects_drop_with_remaining_use() {
        let mut interner = Interner::new();
        let x = binder(1, interner.intern("x"));
        let expr = CoreExpr::Drop {
            var: crate::core::CoreVarRef::resolved(&x),
            body: Box::new(v(x)),
            span: s(),
        };
        let err = verify_contract(&expr).expect_err("expected unsafe drop");
        assert!(err.iter().any(|e| e.kind == AetherErrorKind::UnsafeDrop));
    }

    /// `case flag of true -> <then>, _ -> <other>`.
    fn on_flag(flag: CoreBinder, then: CoreExpr, other: CoreExpr) -> CoreExpr {
        CoreExpr::Case {
            scrutinee: Box::new(v(flag)),
            alts: vec![
                CoreAlt {
                    pat: CorePat::Lit(CoreLit::Bool(true)),
                    guard: None,
                    rhs: then,
                    span: s(),
                },
                CoreAlt { pat: CorePat::Wildcard, guard: None, rhs: other, span: s() },
            ],
            join_ty: None,
            span: s(),
        }
    }

    fn drop_in(x: CoreBinder, body: CoreExpr) -> CoreExpr {
        CoreExpr::Drop {
            var: crate::core::CoreVarRef::resolved(&x),
            body: Box::new(body),
            span: s(),
        }
    }

    #[test]
    fn contract_rejects_a_double_drop_on_one_path() {
        let mut interner = Interner::new();
        let x = binder(1, interner.intern("x"));
        let flag = binder(2, interner.intern("flag"));
        let lit = |n| CoreExpr::Lit(CoreLit::Int(n), s());

        // Dropped on entry and again in one arm: twice on that path.
        let twice = drop_in(x, on_flag(flag, drop_in(x, lit(1)), lit(0)));
        let err = verify_contract(&twice).expect_err("expected a double drop");
        assert!(err.iter().any(|e| e.kind == AetherErrorKind::DoubleDrop));

        // Once in each arm: once on every path.
        let once = on_flag(flag, drop_in(x, lit(1)), drop_in(x, lit(0)));
        assert!(verify_contract(&once).is_ok());

        // Once in an arm, again after the case: twice on that arm's path.
        let after = CoreExpr::Let {
            var: binder(3, interner.intern("y")),
            rhs: Box::new(on_flag(flag, drop_in(x, lit(1)), lit(0))),
            body: Box::new(drop_in(x, lit(2))),
            span: s(),
        };
        let err = verify_contract(&after).expect_err("expected a double drop");
        assert!(err.iter().any(|e| e.kind == AetherErrorKind::DoubleDrop));
    }

    #[test]
    fn contract_rejects_a_released_borrowed_param() {
        use crate::aether::borrow_infer::{BorrowMode, BorrowProvenance, BorrowSignature};
        let mut interner = Interner::new();
        let x = binder(1, interner.intern("x"));
        let y = binder(2, interner.intern("y"));
        let lit = CoreExpr::Lit(CoreLit::Int(0), s());
        let f = CoreExpr::Lam {
            params: vec![x, y],
            param_types: vec![],
            result_ty: None,
            body: Box::new(drop_in(y, drop_in(x, lit))),
            span: s(),
        };
        let signature = |modes| BorrowSignature::new(modes, BorrowProvenance::Inferred);

        // `y` owned, `x` lent: dropping `x` releases what the caller holds.
        let err = super::verify_def_contract_aether(
            &f,
            Some(&signature(vec![BorrowMode::Borrowed, BorrowMode::Owned])),
        )
        .expect_err("expected a released borrowed parameter");
        assert_eq!(err.len(), 1);
        assert_eq!(err[0].kind, AetherErrorKind::BorrowedParamReleased);

        assert!(
            super::verify_def_contract_aether(
                &f,
                Some(&signature(vec![BorrowMode::Owned, BorrowMode::Owned]))
            )
            .is_ok()
        );
    }

    /// A call that takes its one argument owned.
    fn give(f: CoreBinder, arg: CoreExpr) -> CoreExpr {
        CoreExpr::AetherCall {
            func: Box::new(v(f)),
            args: vec![arg],
            arg_modes: vec![crate::aether::borrow_infer::BorrowMode::Owned],
            guarded_borrowed_args: vec![false],
            owned_after: Vec::new(),
            span: s(),
        }
    }

    fn lam(params: Vec<CoreBinder>, body: CoreExpr) -> CoreExpr {
        CoreExpr::Lam {
            params,
            param_types: vec![],
            result_ty: None,
            body: Box::new(body),
            span: s(),
        }
    }

    fn dup(x: CoreBinder, body: CoreExpr) -> CoreExpr {
        CoreExpr::Dup {
            var: crate::core::CoreVarRef::resolved(&x),
            body: Box::new(body),
            span: s(),
        }
    }

    /// `case xs of [h | t] -> <rhs>, _ -> 0`.
    fn on_cons(xs: CoreBinder, h: CoreBinder, t: CoreBinder, rhs: CoreExpr) -> CoreExpr {
        CoreExpr::Case {
            scrutinee: Box::new(v(xs)),
            alts: vec![
                CoreAlt {
                    pat: CorePat::Con {
                        tag: CoreTag::Cons,
                        fields: vec![CorePat::Var(h), CorePat::Var(t)],
                    },
                    guard: None,
                    rhs,
                    span: s(),
                },
                CoreAlt {
                    pat: CorePat::Wildcard,
                    guard: None,
                    rhs: CoreExpr::Lit(CoreLit::Int(0), s()),
                    span: s(),
                },
            ],
            join_ty: None,
            span: s(),
        }
    }

    /// `case xs of <tag>(fields) [if guard] -> <rhs>, _ -> <other>`.
    fn on_con(
        xs: CoreBinder,
        tag: CoreTag,
        fields: Vec<CoreBinder>,
        guard: Option<CoreExpr>,
        rhs: CoreExpr,
        other: CoreExpr,
    ) -> CoreExpr {
        CoreExpr::Case {
            scrutinee: Box::new(v(xs)),
            alts: vec![
                CoreAlt {
                    pat: CorePat::Con {
                        tag,
                        fields: fields.into_iter().map(CorePat::Var).collect(),
                    },
                    guard,
                    rhs,
                    span: s(),
                },
                CoreAlt { pat: CorePat::Wildcard, guard: None, rhs: other, span: s() },
            ],
            join_ty: None,
            span: s(),
        }
    }

    fn reuse(token: CoreBinder, tag: CoreTag, fields: Vec<CoreExpr>) -> CoreExpr {
        CoreExpr::Reuse {
            token: CoreVarRef::resolved(&token),
            tag,
            fields,
            field_mask: None,
            span: s(),
        }
    }

    fn contract_errors(expr: &CoreExpr) -> Vec<AetherErrorKind> {
        super::verify_def_contract_aether(expr, None)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|error| error.kind)
            .collect()
    }

    fn free_shell(x: CoreBinder, body: CoreExpr) -> CoreExpr {
        CoreExpr::FreeShell { var: CoreVarRef::resolved(&x), body: Box::new(body), span: s() }
    }

    /// `fn(f, xs) case xs of [h | t] -> drop_spec xs { unique -> <unique>,
    /// shared -> dup h in dup t in drop xs in f(h) + f(t)... }`: the shared
    /// side is the plain Perceus release, so only `unique` varies.
    fn shell_case(names: &mut Interner, unique: impl FnOnce(&Shell) -> CoreExpr) -> CoreExpr {
        let [f, xs, h, t] = ["f", "xs", "h", "t"].map(|name| names.intern(name));
        let shell = Shell { f: binder(1, f), xs: binder(2, xs), h: binder(3, h), t: binder(4, t) };
        let Shell { f, xs, h, t } = shell;
        let shared = dup(
            h,
            dup(
                t,
                drop_in(
                    xs,
                    give(
                        f,
                        CoreExpr::Con { tag: CoreTag::Cons, fields: vec![v(h), v(t)], span: s() },
                    ),
                ),
            ),
        );
        let specialized = CoreExpr::DropSpecialized {
            scrutinee: CoreVarRef::resolved(&xs),
            unique_body: Box::new(unique(&shell)),
            shared_body: Box::new(shared),
            span: s(),
        };
        lam(vec![f, xs], on_cons(xs, h, t, specialized))
    }

    struct Shell {
        f: CoreBinder,
        xs: CoreBinder,
        h: CoreBinder,
        t: CoreBinder,
    }

    /// The unique side frees the cell and hands its fields on.
    fn frees_and_gives(shell: &Shell) -> CoreExpr {
        let Shell { f, xs, h, t } = *shell;
        free_shell(
            xs,
            give(f, CoreExpr::Con { tag: CoreTag::Cons, fields: vec![v(h), v(t)], span: s() }),
        )
    }

    #[test]
    fn a_unique_cell_may_free_its_shell_and_keep_its_fields() {
        let def = shell_case(&mut Interner::new(), frees_and_gives);
        assert_eq!(contract_errors(&def), vec![]);
    }

    #[test]
    fn a_shell_is_freed_only_on_the_unique_path() {
        let mut interner = Interner::new();
        let [xs, h, t] = ["xs", "h", "t"].map(|name| interner.intern(name));
        let (xs, h, t) = (binder(1, xs), binder(2, h), binder(3, t));
        // A plain match: nothing checked that the cell is unique.
        let plain = lam(vec![xs], on_cons(xs, h, t, free_shell(xs, v(h))));
        assert!(contract_errors(&plain).contains(&AetherErrorKind::FreeShellOutsideUniquePath));
        // Inside a closure built on the unique path, which runs later.
        let later = shell_case(&mut Interner::new(), |shell| {
            let xs = shell.xs;
            free_shell(xs, lam(vec![], free_shell(xs, CoreExpr::Lit(CoreLit::Int(0), s()))))
        });
        let outside = |errors: Vec<AetherErrorKind>| {
            errors.into_iter().filter(|e| *e == AetherErrorKind::FreeShellOutsideUniquePath).count()
        };
        assert_eq!(outside(contract_errors(&later)), 1);
    }

    #[test]
    fn a_unique_path_disposes_of_its_cell_exactly_once() {
        // Neither reused nor freed: the cell leaks.
        let kept = shell_case(&mut Interner::new(), |shell| {
            let Shell { f, h, .. } = *shell;
            give(f, v(h))
        });
        assert!(contract_errors(&kept).contains(&AetherErrorKind::ShellNotDisposed));
        // Freed, then reused.
        let twice = shell_case(&mut Interner::new(), |shell| {
            let Shell { xs, h, t, .. } = *shell;
            free_shell(xs, reuse(xs, CoreTag::Cons, vec![v(h), v(t)]))
        });
        let errors = contract_errors(&twice);
        assert!(errors.contains(&AetherErrorKind::DoubleDrop), "{errors:?}");
        assert!(errors.contains(&AetherErrorKind::ShellNotDisposed), "{errors:?}");
        // Freed on one branch only.
        let one_branch = shell_case(&mut Interner::new(), |shell| {
            let Shell { xs, h, t, .. } = *shell;
            on_flag(h, free_shell(xs, v(t)), v(t))
        });
        assert!(contract_errors(&one_branch).contains(&AetherErrorKind::ShellNotDisposed));
    }

    /// `--verify-each` checks the plan after each Aether pass and keeps the
    /// first failure with the pass that made it (0190 §14). Before `reuse`,
    /// a unique path that has not disposed of its cell yet is not a failure.
    #[test]
    fn verify_each_keeps_the_first_aether_pass_that_breaks_the_contract() {
        use crate::aether::{checked, take_pass_failure};
        let kept = shell_case(&mut Interner::new(), |shell| {
            let Shell { f, h, .. } = *shell;
            give(f, v(h))
        });
        let twice = shell_case(&mut Interner::new(), |shell| {
            let Shell { xs, h, t, .. } = *shell;
            free_shell(xs, reuse(xs, CoreTag::Cons, vec![v(h), v(t)]))
        });
        crate::shared::verify_each::with_enabled(|| {
            let _ = take_pass_failure();
            let _ = checked(kept.clone(), "fusion", None);
            assert!(take_pass_failure().is_none());
            let _ = checked(kept.clone(), "reuse", None);
            let (pass, errors) = take_pass_failure().expect("reuse leaves the cell undisposed");
            assert_eq!(pass, "reuse");
            assert!(errors.iter().any(|e| e.kind == AetherErrorKind::ShellNotDisposed));
            // A double release is wrong after any pass, and the first is kept.
            let _ = checked(twice.clone(), "drop_spec", None);
            let _ = checked(kept, "reuse", None);
            assert_eq!(take_pass_failure().map(|(pass, _)| pass), Some("drop_spec"));
        });
        crate::shared::verify_each::with_disabled(|| {
            let _ = checked(twice, "reuse", None);
            assert!(take_pass_failure().is_none(), "nothing is checked without the flag");
        });
    }

    /// `filter`'s unique path: the cell is freed first, then `h`, which the
    /// arm now owns, is copied for each use and released at the end.
    #[test]
    fn a_field_of_a_freed_shell_is_the_arms_own() {
        let def = shell_case(&mut Interner::new(), |shell| {
            let Shell { f, xs, h, t } = *shell;
            let uses = CoreExpr::Con {
                tag: CoreTag::Cons,
                fields: vec![give(f, dup(h, v(h))), give(f, dup(h, v(h)))],
                span: s(),
            };
            free_shell(
                xs,
                CoreExpr::Let {
                    var: binder(9, Interner::new().intern("pair")),
                    rhs: Box::new(uses),
                    body: Box::new(drop_in(h, give(f, v(t)))),
                    span: s(),
                },
            )
        });
        assert_eq!(contract_errors(&def), vec![]);
    }

    #[test]
    fn a_freed_shell_is_not_read_again() {
        let def = shell_case(&mut Interner::new(), |shell| {
            let Shell { f, xs, .. } = *shell;
            free_shell(xs, give(f, v(xs)))
        });
        let errors = contract_errors(&def);
        assert!(errors.contains(&AetherErrorKind::UnsafeDrop), "{errors:?}");
        assert!(errors.contains(&AetherErrorKind::UsedAfterRelease), "{errors:?}");
    }

    #[test]
    fn a_borrowed_parameter_is_never_freed() {
        use crate::aether::borrow_infer::{BorrowMode, BorrowProvenance, BorrowSignature};
        let def = shell_case(&mut Interner::new(), frees_and_gives);
        let signature = BorrowSignature::new(
            vec![BorrowMode::Owned, BorrowMode::Borrowed],
            BorrowProvenance::Inferred,
        );
        let errors = super::verify_def_contract_aether(&def, Some(&signature))
            .expect_err("a borrowed cell is freed");
        assert!(errors.iter().any(|error| error.kind == AetherErrorKind::BorrowedParamReleased));
    }

    #[test]
    fn the_shared_path_never_frees_a_shell() {
        let mut interner = Interner::new();
        let [xs, h, t] = ["xs", "h", "t"].map(|name| interner.intern(name));
        let (xs, h, t) = (binder(1, xs), binder(2, h), binder(3, t));
        let specialized = CoreExpr::DropSpecialized {
            scrutinee: CoreVarRef::resolved(&xs),
            unique_body: Box::new(free_shell(xs, v(h))),
            shared_body: Box::new(free_shell(xs, v(t))),
            span: s(),
        };
        let errors = contract_errors(&lam(vec![xs], on_cons(xs, h, t, specialized)));
        assert!(errors.contains(&AetherErrorKind::InvalidDropSpecializedUse), "{errors:?}");
    }

    /// A call that only reads its one argument.
    fn lend(f: CoreBinder, arg: CoreExpr) -> CoreExpr {
        CoreExpr::AetherCall {
            func: Box::new(v(f)),
            args: vec![arg],
            arg_modes: vec![crate::aether::borrow_infer::BorrowMode::Borrowed],
            guarded_borrowed_args: vec![true],
            owned_after: Vec::new(),
            span: s(),
        }
    }

    /// `shell_case` with a unique side that frees the cell and a shared side
    /// built by `shared`.
    fn shared_case(names: &mut Interner, shared: impl FnOnce(&Shell) -> CoreExpr) -> CoreExpr {
        let [f, xs, h, t] = ["f", "xs", "h", "t"].map(|name| names.intern(name));
        let shell = Shell { f: binder(1, f), xs: binder(2, xs), h: binder(3, h), t: binder(4, t) };
        let specialized = CoreExpr::DropSpecialized {
            scrutinee: CoreVarRef::resolved(&shell.xs),
            unique_body: Box::new(frees_and_gives(&shell)),
            shared_body: Box::new(shared(&shell)),
            span: s(),
        };
        lam(vec![shell.f, shell.xs], on_cons(shell.xs, shell.h, shell.t, specialized))
    }

    /// A consuming clone's shared side may lend the whole cell to a function
    /// that only reads it, then release it once (0200 C3).
    #[test]
    fn a_shared_path_may_lend_the_cell_before_releasing_it() {
        let mut interner = Interner::new();
        let r = binder(5, interner.intern("r"));
        let def = shared_case(&mut interner, |shell| CoreExpr::Let {
            var: r,
            rhs: Box::new(lend(shell.f, v(shell.xs))),
            body: Box::new(drop_in(shell.xs, v(r))),
            span: s(),
        });
        assert_eq!(contract_errors(&def), vec![]);
    }

    /// Lending is the only use allowed, and only while the cell is held.
    #[test]
    fn a_shared_path_may_not_otherwise_use_the_cell() {
        let mut interner = Interner::new();
        let after =
            shared_case(&mut interner, |shell| drop_in(shell.xs, lend(shell.f, v(shell.xs))));
        let errors = contract_errors(&after);
        assert!(errors.contains(&AetherErrorKind::UsedAfterRelease), "{errors:?}");

        let mut interner = Interner::new();
        let given = shared_case(&mut interner, |shell| give(shell.f, v(shell.xs)));
        let errors = contract_errors(&given);
        assert!(errors.contains(&AetherErrorKind::InvalidDropSpecializedUse), "{errors:?}");

        let mut interner = Interner::new();
        let r = binder(5, interner.intern("r"));
        let copied = shared_case(&mut interner, |shell| {
            dup(
                shell.xs,
                CoreExpr::Let {
                    var: r,
                    rhs: Box::new(give(shell.f, v(shell.xs))),
                    body: Box::new(drop_in(shell.xs, v(r))),
                    span: s(),
                },
            )
        });
        let errors = contract_errors(&copied);
        assert!(errors.contains(&AetherErrorKind::InvalidDropSpecializedUse), "{errors:?}");
    }

    #[test]
    fn a_reuse_token_must_be_the_matched_value() {
        let mut interner = Interner::new();
        let xs = binder(1, interner.intern("xs"));
        let h = binder(2, interner.intern("h"));
        let t = binder(3, interner.intern("t"));
        let ys = binder(4, interner.intern("ys"));
        let zero = || CoreExpr::Lit(CoreLit::Int(0), s());
        let in_cons_arm = |rhs| on_con(xs, CoreTag::Cons, vec![h, t], None, rhs, zero());

        // The matched cell becomes the new one.
        let matched = in_cons_arm(dup(h, dup(t, reuse(xs, CoreTag::Cons, vec![v(h), v(t)]))));
        assert!(contract_errors(&matched).is_empty());

        // No arm matched `ys`, so its shape and its release are unknown (M1).
        let other_value = in_cons_arm(reuse(ys, CoreTag::Cons, vec![v(h), v(t)]));
        assert!(contract_errors(&other_value).contains(&AetherErrorKind::ReuseOfUnmatchedToken));

        // The matched cell, built back as another constructor.
        let other_tag = in_cons_arm(reuse(xs, CoreTag::Some, vec![v(h)]));
        assert!(contract_errors(&other_tag).contains(&AetherErrorKind::ReuseOfUnmatchedToken));

        // A closure may run after the arm released the cell, or many times.
        let in_closure = in_cons_arm(lam(vec![], reuse(xs, CoreTag::Cons, vec![v(h), v(t)])));
        assert!(contract_errors(&in_closure).contains(&AetherErrorKind::ReuseOfUnmatchedToken));

        // A guard and a scrutinee run before the arm has matched anything.
        let in_guard = on_con(
            xs,
            CoreTag::Cons,
            vec![h, t],
            Some(reuse(xs, CoreTag::Cons, vec![v(h), v(t)])),
            zero(),
            zero(),
        );
        assert!(contract_errors(&in_guard).contains(&AetherErrorKind::ReuseOfUnmatchedToken));
        let in_scrutinee = in_cons_arm(CoreExpr::Case {
            scrutinee: Box::new(reuse(xs, CoreTag::Cons, vec![v(h), v(t)])),
            alts: vec![CoreAlt { pat: CorePat::Wildcard, guard: None, rhs: zero(), span: s() }],
            join_ty: None,
            span: s(),
        });
        assert!(contract_errors(&in_scrutinee).contains(&AetherErrorKind::ReuseOfUnmatchedToken));
    }

    #[test]
    fn a_guard_gives_away_only_copies() {
        let mut interner = Interner::new();
        let xs = binder(1, interner.intern("xs"));
        let h = binder(2, interner.intern("h"));
        let t = binder(3, interner.intern("t"));
        let f = binder(4, interner.intern("f"));
        // `fn(xs, f) { match xs { [h | t] if <guard> -> 1, _ -> xs } }`
        let guarded = |guard| {
            lam(
                vec![xs, f],
                on_con(
                    xs,
                    CoreTag::Cons,
                    vec![h, t],
                    Some(guard),
                    CoreExpr::Lit(CoreLit::Int(1), s()),
                    v(xs),
                ),
            )
        };

        // A failed guard falls through to the arm that returns `xs` (M2).
        let gives = guarded(give(f, v(xs)));
        assert!(contract_errors(&gives).contains(&AetherErrorKind::GuardConsumes));

        let copies = guarded(dup(xs, give(f, v(xs))));
        assert!(contract_errors(&copies).is_empty());

        // A field matched inside the guard was never lent to it, so it is
        // an ordinary view.
        let a = binder(5, interner.intern("a"));
        let rest = binder(6, interner.intern("rest"));
        let nested = guarded(on_con(
            t,
            CoreTag::Cons,
            vec![a, rest],
            None,
            give(f, v(a)),
            CoreExpr::Lit(CoreLit::Bool(false), s()),
        ));
        assert_eq!(contract_errors(&nested), vec![AetherErrorKind::ViewConsumed]);
    }

    #[test]
    fn a_release_in_a_failed_guard_carries_into_the_later_arms() {
        let mut interner = Interner::new();
        let xs = binder(1, interner.intern("xs"));
        let h = binder(2, interner.intern("h"));
        let t = binder(3, interner.intern("t"));
        let expr = lam(
            vec![xs],
            on_con(
                xs,
                CoreTag::Cons,
                vec![h, t],
                Some(drop_in(xs, CoreExpr::Lit(CoreLit::Bool(false), s()))),
                CoreExpr::Lit(CoreLit::Int(1), s()),
                drop_in(xs, CoreExpr::Lit(CoreLit::Int(0), s())),
            ),
        );
        assert!(contract_errors(&expr).contains(&AetherErrorKind::DoubleDrop));
    }

    fn released_then(x: CoreBinder, y: CoreBinder, body: CoreExpr) -> CoreExpr {
        CoreExpr::Let {
            var: y,
            rhs: Box::new(drop_in(x, CoreExpr::Lit(CoreLit::Int(0), s()))),
            body: Box::new(body),
            span: s(),
        }
    }

    #[test]
    fn a_read_after_a_release_is_rejected() {
        let mut interner = Interner::new();
        let x = binder(1, interner.intern("x"));
        let y = binder(2, interner.intern("y"));
        let flag = binder(3, interner.intern("flag"));
        let lit = |n| CoreExpr::Lit(CoreLit::Int(n), s());

        // Released in a binding's right-hand side, read in its body.
        let read = released_then(x, y, v(x));
        assert!(contract_errors(&read).contains(&AetherErrorKind::UsedAfterRelease));

        // Captured after its release.
        let captured = released_then(x, y, lam(vec![], v(x)));
        assert!(contract_errors(&captured).contains(&AetherErrorKind::UsedAfterRelease));

        // Released in one arm, read in the other: no path does both.
        let apart = on_flag(flag, drop_in(x, lit(1)), v(x));
        assert!(!contract_errors(&apart).contains(&AetherErrorKind::UsedAfterRelease));
    }

    #[test]
    fn a_field_read_after_its_cell_is_released_needs_a_copy_first() {
        let mut interner = Interner::new();
        let xs = binder(1, interner.intern("xs"));
        let h = binder(2, interner.intern("h"));
        let t = binder(3, interner.intern("t"));

        let freed = on_cons(xs, h, t, drop_in(xs, v(h)));
        assert!(contract_errors(&freed).contains(&AetherErrorKind::UsedAfterRelease));

        // `dup h; drop xs`: `h` holds its own reference.
        let copied = on_cons(xs, h, t, dup(h, drop_in(xs, v(h))));
        assert!(!contract_errors(&copied).contains(&AetherErrorKind::UsedAfterRelease));

        // Copied on one path only: on the other, `h` goes with `xs`.
        let flag = binder(4, interner.intern("flag"));
        let lit = |n| CoreExpr::Lit(CoreLit::Int(n), s());
        let one_path = on_cons(
            xs,
            h,
            t,
            CoreExpr::Let {
                var: binder(5, interner.intern("k")),
                rhs: Box::new(on_flag(flag, dup(h, lit(1)), lit(0))),
                body: Box::new(drop_in(xs, v(h))),
                span: s(),
            },
        );
        assert!(contract_errors(&one_path).contains(&AetherErrorKind::UsedAfterRelease));
    }

    /// PA L9: a cell given to an owned parameter may be freed there, and its
    /// fields with it, so a field read after the call needs a copy first.
    #[test]
    fn a_field_read_after_its_cell_is_given_away_is_rejected() {
        let mut interner = Interner::new();
        let [f, xs, h, t, a] = ["f", "xs", "h", "t", "a"].map(|name| interner.intern(name));
        let (f, xs, h, t, a) =
            (binder(1, f), binder(2, xs), binder(3, h), binder(4, t), binder(5, a));
        let given_then_read = CoreExpr::Let {
            var: a,
            rhs: Box::new(give(f, v(xs))),
            body: Box::new(give(f, dup(t, v(t)))),
            span: s(),
        };
        let plan = lam(vec![f, xs], on_cons(xs, h, t, given_then_read));
        assert!(contract_errors(&plan).contains(&AetherErrorKind::UsedAfterRelease));
    }

    #[test]
    fn a_field_copied_before_its_cell_is_given_away_is_accepted() {
        let mut interner = Interner::new();
        let [f, xs, h, t, a] = ["f", "xs", "h", "t", "a"].map(|name| interner.intern(name));
        let (f, xs, h, t, a) =
            (binder(1, f), binder(2, xs), binder(3, h), binder(4, t), binder(5, a));
        let copied_first = dup(
            t,
            CoreExpr::Let {
                var: a,
                rhs: Box::new(give(f, v(xs))),
                body: Box::new(give(f, v(t))),
                span: s(),
            },
        );
        let plan = lam(vec![f, xs], on_cons(xs, h, t, copied_first));
        assert!(!contract_errors(&plan).contains(&AetherErrorKind::UsedAfterRelease));
    }

    /// `dup t; drop xs; drop t; f(t)`: the copy is released, and the cell
    /// that held `t` is gone, so the read has nothing left to read.
    #[test]
    fn a_field_read_after_its_copy_and_its_cell_are_released_is_rejected() {
        let mut interner = Interner::new();
        let [f, xs, h, t] = ["f", "xs", "h", "t"].map(|name| interner.intern(name));
        let (f, xs, h, t) = (binder(1, f), binder(2, xs), binder(3, h), binder(4, t));
        let released_then_read = dup(t, drop_in(xs, drop_in(t, give(f, dup(t, v(t))))));
        let plan = lam(vec![f, xs], on_cons(xs, h, t, released_then_read));
        assert!(contract_errors(&plan).contains(&AetherErrorKind::UsedAfterRelease));
    }

    /// The planner copies an owned argument as `dup xs in xs`; that copy is
    /// what the call takes. A second, bare give then hands over `xs`'s own
    /// reference, so `t` may be gone by the read.
    #[test]
    fn a_field_read_after_a_copy_and_the_cell_are_given_away_is_rejected() {
        let mut interner = Interner::new();
        let [f, xs, h, t, a, b] = ["f", "xs", "h", "t", "a", "b"].map(|name| interner.intern(name));
        let (f, xs, h, t, a, b) =
            (binder(1, f), binder(2, xs), binder(3, h), binder(4, t), binder(5, a), binder(6, b));
        let gives = CoreExpr::Let {
            var: a,
            rhs: Box::new(give(f, dup(xs, v(xs)))),
            body: Box::new(CoreExpr::Let {
                var: b,
                rhs: Box::new(give(f, v(xs))),
                body: Box::new(give(f, dup(t, v(t)))),
                span: s(),
            }),
            span: s(),
        };
        let plan = lam(vec![f, xs], on_cons(xs, h, t, gives));
        assert!(contract_errors(&plan).contains(&AetherErrorKind::UsedAfterRelease));
    }

    /// The cell still holds `h`, so dropping both releases it twice.
    #[test]
    fn a_field_dropped_without_a_copy_is_rejected() {
        let mut interner = Interner::new();
        let [xs, h, t] = ["xs", "h", "t"].map(|name| interner.intern(name));
        let (xs, h, t) = (binder(1, xs), binder(2, h), binder(3, t));
        let zero = || CoreExpr::Lit(CoreLit::Int(0), s());

        let copied = lam(vec![xs], on_cons(xs, h, t, dup(h, drop_in(h, drop_in(xs, zero())))));
        assert_eq!(contract_errors(&copied), vec![]);

        let bare = lam(vec![xs], on_cons(xs, h, t, drop_in(h, drop_in(xs, zero()))));
        assert_ne!(contract_errors(&bare), vec![]);
    }

    /// `f(x)` hands over the only reference `x` has.
    #[test]
    fn a_value_dropped_after_it_was_given_away_is_rejected() {
        let mut interner = Interner::new();
        let [f, x, a] = ["f", "x", "a"].map(|name| interner.intern(name));
        let (f, x, a) = (binder(1, f), binder(2, x), binder(3, a));
        let given_then_dropped = |arg| {
            let body = CoreExpr::Let {
                var: a,
                rhs: Box::new(give(f, arg)),
                body: Box::new(drop_in(x, v(a))),
                span: s(),
            };
            lam(vec![f, x], body)
        };
        assert_eq!(contract_errors(&given_then_dropped(dup(x, v(x)))), vec![]);
        assert_ne!(contract_errors(&given_then_dropped(v(x))), vec![]);
    }

    /// Releasing the cell already released `h`.
    #[test]
    fn a_field_dropped_after_its_cell_needs_a_copy() {
        let mut interner = Interner::new();
        let [xs, h, t] = ["xs", "h", "t"].map(|name| interner.intern(name));
        let (xs, h, t) = (binder(1, xs), binder(2, h), binder(3, t));
        let zero = || CoreExpr::Lit(CoreLit::Int(0), s());

        let copied = lam(vec![xs], on_cons(xs, h, t, dup(h, drop_in(xs, drop_in(h, zero())))));
        assert_eq!(contract_errors(&copied), vec![]);

        let bare = lam(vec![xs], on_cons(xs, h, t, drop_in(xs, drop_in(h, zero()))));
        assert_ne!(contract_errors(&bare), vec![]);
    }

    /// `k` is read out of `t`, whose copy is its last reference once `xs` is
    /// released, so giving `t` away may free `k`.
    #[test]
    fn a_field_of_a_field_is_gone_once_the_last_copy_holding_it_is() {
        let mut interner = Interner::new();
        let [f, xs, h, t] = ["f", "xs", "h", "t"].map(|name| interner.intern(name));
        let [k, rest, a] = ["k", "rest", "a"].map(|name| interner.intern(name));
        let (f, xs, h, t) = (binder(1, f), binder(2, xs), binder(3, h), binder(4, t));
        let (k, rest, a) = (binder(5, k), binder(6, rest), binder(7, a));
        let give_t_then = |read| CoreExpr::Let {
            var: a,
            rhs: Box::new(give(f, v(t))),
            body: Box::new(give(f, read)),
            span: s(),
        };
        // The other arm releases its copy too, so only the first one varies.
        let plan = |arm| {
            let zero = CoreExpr::Lit(CoreLit::Int(0), s());
            let inner = on_con(t, CoreTag::Cons, vec![k, rest], None, arm, drop_in(t, zero));
            lam(vec![f, xs], on_cons(xs, h, t, dup(t, drop_in(xs, inner))))
        };
        assert_eq!(contract_errors(&plan(dup(k, give_t_then(v(k))))), vec![]);
        assert!(
            contract_errors(&plan(give_t_then(dup(k, v(k)))))
                .contains(&AetherErrorKind::UsedAfterRelease)
        );
    }

    /// `f(first, second)`, which takes both.
    fn give_two(f: CoreBinder, first: CoreExpr, second: CoreExpr) -> CoreExpr {
        CoreExpr::AetherCall {
            func: Box::new(v(f)),
            args: vec![first, second],
            arg_modes: vec![crate::aether::borrow_infer::BorrowMode::Owned; 2],
            guarded_borrowed_args: vec![false; 2],
            owned_after: Vec::new(),
            span: s(),
        }
    }

    fn let_in(var: CoreBinder, rhs: CoreExpr, body: CoreExpr) -> CoreExpr {
        CoreExpr::Let { var, rhs: Box::new(rhs), body: Box::new(body), span: s() }
    }

    #[test]
    fn a_value_given_twice_to_one_call_needs_a_copy() {
        let mut interner = Interner::new();
        let [f, x] = ["f", "x"].map(|name| interner.intern(name));
        let (f, x) = (binder(1, f), binder(2, x));
        let copied = lam(vec![f, x], give_two(f, dup(x, v(x)), v(x)));
        assert_eq!(contract_errors(&copied), vec![]);
        let twice = lam(vec![f, x], give_two(f, v(x), v(x)));
        assert!(!contract_errors(&twice).is_empty(), "f(x, x) has one reference to give");
    }

    #[test]
    fn a_value_stored_twice_in_one_cell_needs_a_copy() {
        let mut interner = Interner::new();
        let x = binder(1, interner.intern("x"));
        let cell = |head| {
            let fields = vec![head, v(x)];
            lam(vec![x], CoreExpr::Con { tag: CoreTag::Cons, fields, span: s() })
        };
        assert_eq!(contract_errors(&cell(dup(x, v(x)))), vec![]);
        assert!(!contract_errors(&cell(v(x))).is_empty(), "[x | x] has one reference to store");
    }

    #[test]
    fn a_value_given_away_under_a_second_name_is_gone() {
        let mut interner = Interner::new();
        let [f, x, y, a] = ["f", "x", "y", "a"].map(|name| interner.intern(name));
        let (f, x, y, a) = (binder(1, f), binder(2, x), binder(3, y), binder(4, a));
        let given = let_in(a, give(f, v(y)), drop_in(x, v(a)));
        let plan = lam(vec![f, x], let_in(y, v(x), given));
        assert!(!contract_errors(&plan).is_empty(), "y and x are one reference");
    }

    #[test]
    fn a_value_dropped_under_a_second_name_is_gone() {
        let mut interner = Interner::new();
        let [f, x, y] = ["f", "x", "y"].map(|name| interner.intern(name));
        let (f, x, y) = (binder(1, f), binder(2, x), binder(3, y));
        let plan = lam(vec![f, x], let_in(y, v(x), drop_in(y, give(f, v(x)))));
        assert!(!contract_errors(&plan).is_empty(), "y and x are one reference");
    }

    /// `case xs of other -> ..`: `other` is `xs` itself, not a field of it, so
    /// either name releases it, and only once.
    #[test]
    fn a_name_for_the_whole_matched_value_shares_its_reference() {
        let mut interner = Interner::new();
        let [xs, other] = ["xs", "other"].map(|name| interner.intern(name));
        let (xs, other) = (binder(1, xs), binder(2, other));
        let zero = || CoreExpr::Lit(CoreLit::Int(0), s());
        let named = |rhs| {
            let case = CoreExpr::Case {
                scrutinee: Box::new(v(xs)),
                alts: vec![CoreAlt { pat: CorePat::Var(other), guard: None, rhs, span: s() }],
                join_ty: None,
                span: s(),
            };
            lam(vec![xs], case)
        };
        assert_eq!(contract_errors(&named(drop_in(other, zero()))), vec![]);
        assert_eq!(contract_errors(&named(drop_in(xs, zero()))), vec![]);
        assert_ne!(contract_errors(&named(drop_in(other, drop_in(xs, zero())))), vec![]);
        assert!(
            contract_errors(&named(drop_in(xs, v(other))))
                .contains(&AetherErrorKind::UsedAfterRelease)
        );
    }

    /// Outside a `DropSpecialized`, lowering releases the old fields of a cell
    /// it writes over, so `h` may be gone once `xs` is reused.
    #[test]
    fn a_field_read_after_its_cell_is_reused_needs_a_copy_first() {
        let mut interner = Interner::new();
        let [f, xs, a, b] = ["f", "xs", "a", "b"].map(|name| interner.intern(name));
        let [h, t, ys] = ["h", "t", "ys"].map(|name| interner.intern(name));
        let (f, xs, a, b) = (binder(1, f), binder(2, xs), binder(3, a), binder(4, b));
        let (h, t, ys) = (binder(5, h), binder(6, t), binder(7, ys));
        // `let ys = reuse xs as Cons(a, b) in drop ys in <read>`.
        let reused_then = |read| CoreExpr::Let {
            var: ys,
            rhs: Box::new(reuse(xs, CoreTag::Cons, vec![v(a), v(b)])),
            body: Box::new(drop_in(ys, read)),
            span: s(),
        };
        let plan = |arm| lam(vec![f, xs, a, b], on_cons(xs, h, t, arm));

        let copied = plan(dup(h, reused_then(give(f, v(h)))));
        assert_eq!(contract_errors(&copied), vec![]);

        let bare = plan(reused_then(give(f, dup(h, v(h)))));
        assert!(contract_errors(&bare).contains(&AetherErrorKind::UsedAfterRelease));
    }

    /// `h` and `h2` name one field, and a unique cell holds one reference to
    /// it, so only one of them can release it.
    #[test]
    fn a_unique_cell_matched_twice_hands_each_field_over_once() {
        let mut interner = Interner::new();
        let [xs, h, t, h2, t2] = ["xs", "h", "t", "h2", "t2"].map(|name| interner.intern(name));
        let (xs, h, t) = (binder(1, xs), binder(2, h), binder(3, t));
        let (h2, t2) = (binder(4, h2), binder(5, t2));
        let zero = || CoreExpr::Lit(CoreLit::Int(0), s());
        let plan = |unique| {
            let specialized = CoreExpr::DropSpecialized {
                scrutinee: CoreVarRef::resolved(&xs),
                unique_body: Box::new(free_shell(xs, unique)),
                shared_body: Box::new(drop_in(xs, zero())),
                span: s(),
            };
            lam(vec![xs], on_cons(xs, h, t, on_cons(xs, h2, t2, specialized)))
        };

        let once = plan(drop_in(h2, drop_in(t2, zero())));
        assert_eq!(contract_errors(&once), vec![]);

        let twice = plan(drop_in(h, drop_in(h2, drop_in(t2, zero()))));
        assert_ne!(contract_errors(&twice), vec![]);
    }

    /// A top-level function is copied at each use by lowering, so giving its
    /// name away twice gives nothing of the definition's away.
    #[test]
    fn a_global_given_away_twice_is_accepted() {
        let mut interner = Interner::new();
        let f = binder(1, interner.intern("f"));
        let global = binder(2, interner.intern("inc"));
        let a = binder(3, interner.intern("a"));
        let plan = lam(
            vec![f],
            CoreExpr::Let {
                var: a,
                rhs: Box::new(give(f, v(global))),
                body: Box::new(give(f, v(global))),
                span: s(),
            },
        );
        assert!(!contract_errors(&plan).contains(&AetherErrorKind::UsedAfterRelease));
    }

    /// An unboxed value is copied by value, so giving it away leaves it
    /// readable; the planner never counts it.
    #[test]
    fn an_unboxed_value_given_away_can_be_read_again_is_accepted() {
        let mut interner = Interner::new();
        let f = binder(1, interner.intern("f"));
        let n = CoreBinder::with_rep(
            CoreBinderId(2),
            interner.intern("n"),
            crate::core::FluxRep::IntRep,
        );
        let a = binder(3, interner.intern("a"));
        let plan = lam(
            vec![f, n],
            CoreExpr::Let { var: a, rhs: Box::new(give(f, v(n))), body: Box::new(v(n)), span: s() },
        );
        assert!(!contract_errors(&plan).contains(&AetherErrorKind::UsedAfterRelease));
    }

    /// `handle(parameter) { body } with ask(resume) -> clause`.
    fn handle_ask(
        interner: &mut Interner,
        resume: CoreBinder,
        parameter: Option<CoreExpr>,
        body: CoreExpr,
        clause: CoreExpr,
    ) -> CoreExpr {
        CoreExpr::Handle {
            body: Box::new(body),
            effect: interner.intern("Ask"),
            parameter: parameter.map(Box::new),
            handlers: vec![crate::aether::AetherHandler {
                operation: interner.intern("ask"),
                params: vec![],
                param_types: vec![],
                resume,
                resume_ty: None,
                state: None,
                state_ty: None,
                body: clause,
                span: s(),
            }],
            owned_after: Vec::new(),
            span: s(),
        }
    }

    /// KI-186: a clause's closure takes its captures when the handle is
    /// installed, before the body runs, so the body may give `s` away.
    #[test]
    fn a_clause_reads_its_captures_when_the_handle_is_installed() {
        let mut interner = Interner::new();
        let [f, x, resume] = ["f", "s", "resume"].map(|name| interner.intern(name));
        let (f, x, resume) = (binder(1, f), binder(2, x), binder(3, resume));
        let clause = give(resume, dup(x, v(x)));
        let plan = lam(vec![f, x], handle_ask(&mut interner, resume, None, give(f, v(x)), clause));
        assert!(contract_errors(&plan).is_empty(), "{:?}", contract_errors(&plan));
    }

    /// The handle's initial state is computed before a clause is installed on
    /// the VM, so a capture it releases is gone by then.
    #[test]
    fn a_capture_released_before_the_handle_is_installed_is_rejected() {
        let mut interner = Interner::new();
        let [x, resume] = ["s", "resume"].map(|name| interner.intern(name));
        let (x, resume) = (binder(1, x), binder(2, resume));
        let state = drop_in(x, CoreExpr::Lit(CoreLit::Int(0), s()));
        let clause = give(resume, dup(x, v(x)));
        let body = CoreExpr::Lit(CoreLit::Unit, s());
        let plan = lam(vec![x], handle_ask(&mut interner, resume, Some(state), body, clause));
        assert!(contract_errors(&plan).contains(&AetherErrorKind::UsedAfterRelease));
    }

    /// The closure keeps its reference to a capture for every run of the
    /// clause, so a clause that gives one away without a copy gives away a
    /// reference it does not own.
    #[test]
    fn a_clause_that_gives_a_capture_away_without_a_copy_is_rejected() {
        let mut interner = Interner::new();
        let [x, resume] = ["s", "resume"].map(|name| interner.intern(name));
        let (x, resume) = (binder(1, x), binder(2, resume));
        let body = CoreExpr::Lit(CoreLit::Unit, s());
        let plan = lam(vec![x], handle_ask(&mut interner, resume, None, body, give(resume, v(x))));
        assert!(contract_errors(&plan).contains(&AetherErrorKind::ClauseConsumesCapture));
    }

    fn views_consumed(
        def: &CoreExpr,
        signature: Option<&crate::aether::borrow_infer::BorrowSignature>,
    ) -> usize {
        super::verify_def_views_aether(def, signature)
            .iter()
            .filter(|d| d.kind == AetherDiagnosticKind::ViewConsumed)
            .count()
    }

    #[test]
    fn a_pattern_field_given_away_needs_a_copy() {
        let mut interner = Interner::new();
        let [f, xs, h, t] = ["f", "xs", "h", "t"].map(|name| interner.intern(name));
        let (f, xs, h, t) = (binder(1, f), binder(2, xs), binder(3, h), binder(4, t));
        let bare = lam(vec![f, xs], on_cons(xs, h, t, give(f, v(t))));
        assert_eq!(views_consumed(&bare, None), 1);
        let copied = lam(vec![f, xs], on_cons(xs, h, t, give(f, dup(t, v(t)))));
        assert_eq!(views_consumed(&copied, None), 0);
        // Read, not given away.
        let lent = lam(vec![f, xs], on_cons(xs, h, t, v(f)));
        assert_eq!(views_consumed(&lent, None), 0);
    }

    /// What holds the view still releases it, so giving it away without a
    /// copy frees it twice.
    #[test]
    fn a_view_given_away_without_a_copy_is_rejected() {
        let mut interner = Interner::new();
        let [f, xs, h, t] = ["f", "xs", "h", "t"].map(|name| interner.intern(name));
        let (f, xs, h, t) = (binder(1, f), binder(2, xs), binder(3, h), binder(4, t));
        let field = |given| lam(vec![f, xs], on_cons(xs, h, t, give(f, given)));
        let capture = |given| lam(vec![xs], lam(vec![], given));
        let tuple =
            lam(vec![xs], CoreExpr::TupleField { object: Box::new(v(xs)), index: 0, span: s() });
        for bare in [field(v(t)), capture(v(xs)), tuple] {
            assert_eq!(contract_errors(&bare), vec![AetherErrorKind::ViewConsumed], "{bare:?}");
        }
        for copied in [field(dup(t, v(t))), capture(dup(xs, v(xs)))] {
            assert_eq!(contract_errors(&copied), vec![], "{copied:?}");
        }
    }

    /// `case xs of [h | t] -> dup t in let s = t in ..`: the copy is the
    /// value's, and there is one of it whichever name gives it away.
    #[test]
    fn a_copy_of_a_view_may_be_given_away_under_another_name() {
        let mut interner = Interner::new();
        let [f, xs, h, t, s2, u] =
            ["f", "xs", "h", "t", "s", "u"].map(|name| interner.intern(name));
        let (f, xs, h, t) = (binder(1, f), binder(2, xs), binder(3, h), binder(4, t));
        let (other, unit) = (binder(5, s2), binder(6, u));
        let bind = |var, rhs, body| CoreExpr::Let {
            var,
            rhs: Box::new(rhs),
            body: Box::new(body),
            span: s(),
        };
        let in_arm = |rhs| lam(vec![f, xs], on_cons(xs, h, t, rhs));
        let renamed = |rest| bind(other, v(t), rest);

        let once = in_arm(dup(t, renamed(drop_in(xs, v(other)))));
        assert_eq!(contract_errors(&once), vec![]);
        let copied_after = in_arm(renamed(dup(t, give(f, v(other)))));
        assert_eq!(contract_errors(&copied_after), vec![]);

        let bare = in_arm(renamed(give(f, v(other))));
        assert!(contract_errors(&bare).contains(&AetherErrorKind::ViewConsumed));
        // One copy, given away under each name.
        let twice = in_arm(dup(t, renamed(bind(unit, give(f, v(t)), give(f, v(other))))));
        assert!(!contract_errors(&twice).is_empty());
        // The copy is dropped, so nothing is left to give away.
        let dropped = in_arm(dup(t, renamed(drop_in(t, give(f, v(other))))));
        assert!(!contract_errors(&dropped).is_empty());
        let dropped_same = in_arm(dup(t, drop_in(t, give(f, v(t)))));
        assert!(!contract_errors(&dropped_same).is_empty());
    }

    #[test]
    fn a_field_of_a_unique_cell_is_its_own() {
        let mut interner = Interner::new();
        let [xs, h, t] = ["xs", "h", "t"].map(|name| interner.intern(name));
        let (xs, h, t) = (binder(1, xs), binder(2, h), binder(3, t));
        let rebuild = || CoreExpr::Con { tag: CoreTag::Cons, fields: vec![v(h), v(t)], span: s() };
        let specialized = CoreExpr::DropSpecialized {
            scrutinee: crate::core::CoreVarRef::resolved(&xs),
            unique_body: Box::new(rebuild()),
            shared_body: Box::new(dup(h, dup(t, rebuild()))),
            span: s(),
        };
        let def = lam(vec![xs], on_cons(xs, h, t, specialized));
        assert_eq!(views_consumed(&def, None), 0);
    }

    #[test]
    fn a_capture_returned_from_its_lambda_needs_a_copy() {
        let mut interner = Interner::new();
        let xs = binder(1, interner.intern("xs"));
        let bare = lam(vec![xs], lam(vec![], v(xs)));
        assert_eq!(views_consumed(&bare, None), 1);
        let copied = lam(vec![xs], lam(vec![], dup(xs, v(xs))));
        assert_eq!(views_consumed(&copied, None), 0);
        // The lambda's own parameter is its own.
        let own = lam(vec![xs], v(xs));
        assert_eq!(views_consumed(&own, None), 0);
    }

    #[test]
    fn a_handler_argument_returned_needs_a_copy() {
        let mut interner = Interner::new();
        let x = binder(1, interner.intern("x"));
        let resume = binder(2, interner.intern("resume"));
        let (effect, operation) = (interner.intern("Ask"), interner.intern("ask"));
        let handle = |body| CoreExpr::Handle {
            body: Box::new(CoreExpr::Lit(CoreLit::Int(0), s())),
            effect,
            parameter: None,
            handlers: vec![crate::aether::AetherHandler {
                operation,
                params: vec![x],
                param_types: vec![None],
                state: None,
                state_ty: None,
                resume,
                resume_ty: None,
                body,
                span: s(),
            }],
            owned_after: Vec::new(),
            span: s(),
        };
        assert_eq!(views_consumed(&lam(vec![], handle(v(x))), None), 1);
        assert_eq!(views_consumed(&lam(vec![], handle(dup(x, v(x)))), None), 0);
    }

    #[test]
    fn a_borrowed_parameter_given_away_needs_a_copy() {
        use crate::aether::borrow_infer::{BorrowMode, BorrowProvenance, BorrowSignature};
        let mut interner = Interner::new();
        let f = binder(1, interner.intern("f"));
        let xs = binder(2, interner.intern("xs"));
        let def = lam(vec![f, xs], give(f, v(xs)));
        let signature = |modes| BorrowSignature::new(modes, BorrowProvenance::Inferred);
        let lent = signature(vec![BorrowMode::Borrowed, BorrowMode::Borrowed]);
        assert_eq!(views_consumed(&def, Some(&lent)), 1);
        let owned = signature(vec![BorrowMode::Borrowed, BorrowMode::Owned]);
        assert_eq!(views_consumed(&def, Some(&owned)), 0);
    }

    #[test]
    fn a_tuple_field_given_away_needs_a_copy() {
        let mut interner = Interner::new();
        let f = binder(1, interner.intern("f"));
        let pair = binder(2, interner.intern("pair"));
        let x = binder(3, interner.intern("x"));
        let field = || CoreExpr::TupleField { object: Box::new(v(pair)), index: 0, span: s() };
        // `f(pair.0)`.
        assert_eq!(views_consumed(&lam(vec![f, pair], give(f, field())), None), 1);
        // `let x = pair.0 in f(x)`, and the same with a copy.
        let named = |given| CoreExpr::Let {
            var: x,
            rhs: Box::new(field()),
            body: Box::new(give(f, given)),
            span: s(),
        };
        assert_eq!(views_consumed(&lam(vec![f, pair], named(v(x))), None), 1);
        assert_eq!(views_consumed(&lam(vec![f, pair], named(dup(x, v(x)))), None), 0);
    }

    #[test]
    fn a_copy_used_in_one_arm_is_gone_after_the_match() {
        let mut interner = Interner::new();
        let [f, xs, h, t, c, h2, t2, a] =
            ["f", "xs", "h", "t", "c", "h2", "t2", "a"].map(|name| interner.intern(name));
        let (f, xs, h, t, c) =
            (binder(1, f), binder(2, xs), binder(3, h), binder(4, t), binder(5, c));
        let (h2, t2, a) = (binder(6, h2), binder(7, t2), binder(8, a));
        // `dup t in let a = (case c of [_ | _] -> f(t), _ -> 0) in f(t)`.
        let body = dup(
            t,
            CoreExpr::Let {
                var: a,
                rhs: Box::new(on_cons(c, h2, t2, give(f, v(t)))),
                body: Box::new(give(f, v(t))),
                span: s(),
            },
        );
        assert_eq!(views_consumed(&lam(vec![f, xs, c], on_cons(xs, h, t, body)), None), 1);
    }

    #[test]
    fn a_unique_cell_hands_over_one_reference_per_field_it_holds() {
        let mut interner = Interner::new();
        let [xs, h, t, a] = ["xs", "h", "t", "a"].map(|name| interner.intern(name));
        let (xs, h, t, a) = (binder(1, xs), binder(2, h), binder(3, t), binder(4, a));
        let cons = |fields| CoreExpr::Con { tag: CoreTag::Cons, fields, span: s() };
        let specialized = |unique| CoreExpr::DropSpecialized {
            scrutinee: crate::core::CoreVarRef::resolved(&xs),
            unique_body: Box::new(unique),
            shared_body: Box::new(CoreExpr::Lit(CoreLit::Int(0), s())),
            span: s(),
        };
        // A field used twice needs a copy for the second use.
        let twice = on_cons(xs, h, t, specialized(cons(vec![v(t), v(t)])));
        assert_eq!(views_consumed(&lam(vec![xs], twice), None), 1);
        // `a` belongs to the inner cell, which this path does not own.
        let nested = CoreExpr::Case {
            scrutinee: Box::new(v(xs)),
            alts: vec![CoreAlt {
                pat: CorePat::Con {
                    tag: CoreTag::Cons,
                    fields: vec![
                        CorePat::Con {
                            tag: CoreTag::Cons,
                            fields: vec![CorePat::Var(a), CorePat::Wildcard],
                        },
                        CorePat::Var(t),
                    ],
                },
                guard: None,
                rhs: specialized(cons(vec![v(a), v(t)])),
                span: s(),
            }],
            join_ty: None,
            span: s(),
        };
        assert_eq!(views_consumed(&lam(vec![xs], nested), None), 1);
    }

    #[test]
    fn a_name_for_the_whole_matched_value_is_a_view_only_if_the_value_is() {
        use crate::aether::borrow_infer::{BorrowMode, BorrowProvenance, BorrowSignature};
        let mut interner = Interner::new();
        let [f, xs, ys] = ["f", "xs", "ys"].map(|name| interner.intern(name));
        let (f, xs, ys) = (binder(1, f), binder(2, xs), binder(3, ys));
        let def = lam(
            vec![f, xs],
            CoreExpr::Case {
                scrutinee: Box::new(v(xs)),
                alts: vec![CoreAlt {
                    pat: CorePat::Var(ys),
                    guard: None,
                    rhs: give(f, v(ys)),
                    span: s(),
                }],
                join_ty: None,
                span: s(),
            },
        );
        assert_eq!(views_consumed(&def, None), 0);
        let lent = BorrowSignature::new(
            vec![BorrowMode::Borrowed, BorrowMode::Borrowed],
            BorrowProvenance::Inferred,
        );
        assert_eq!(views_consumed(&def, Some(&lent)), 1);
    }

    #[test]
    fn an_unboxed_field_is_not_a_view() {
        let mut interner = Interner::new();
        let [f, xs, h, t] = ["f", "xs", "h", "t"].map(|name| interner.intern(name));
        let (f, xs, t) = (binder(1, f), binder(2, xs), binder(4, t));
        let h = CoreBinder::with_rep(CoreBinderId(3), h, crate::core::FluxRep::IntRep);
        let def = lam(vec![f, xs], on_cons(xs, h, t, give(f, v(h))));
        assert_eq!(views_consumed(&def, None), 0);
    }

    #[test]
    fn contract_rejects_reuse_when_token_escapes_into_fields() {
        let mut interner = Interner::new();
        let x = binder(1, interner.intern("x"));
        let expr = CoreExpr::Reuse {
            token: crate::core::CoreVarRef::resolved(&x),
            tag: CoreTag::Cons,
            fields: vec![v(x), CoreExpr::Lit(CoreLit::Int(0), s())],
            field_mask: None,
            span: s(),
        };
        let err = verify_contract(&expr).expect_err("expected token-escape error");
        assert!(err.iter().any(|e| e.kind == AetherErrorKind::ReuseTokenEscapesIntoFields));
    }

    #[test]
    fn contract_rejects_reuse_on_non_heap_tag() {
        let mut interner = Interner::new();
        let x = binder(1, interner.intern("x"));
        let expr = CoreExpr::Reuse {
            token: crate::core::CoreVarRef::resolved(&x),
            tag: CoreTag::Nil,
            fields: vec![],
            field_mask: None,
            span: s(),
        };
        let err = verify_contract(&expr).expect_err("expected invalid reuse tag");
        assert!(err.iter().any(|e| e.kind == AetherErrorKind::InvalidReuseTag));
    }

    #[test]
    fn contract_rejects_out_of_range_field_mask() {
        let mut interner = Interner::new();
        let x = binder(1, interner.intern("x"));
        let h = binder(2, interner.intern("h"));
        let t = binder(3, interner.intern("t"));
        let expr = CoreExpr::Reuse {
            token: crate::core::CoreVarRef::resolved(&x),
            tag: CoreTag::Cons,
            fields: vec![v(h), v(t)],
            field_mask: Some(0b100),
            span: s(),
        };
        let err = verify_contract(&expr).expect_err("expected invalid field mask");
        assert!(err.iter().any(|e| e.kind == AetherErrorKind::InvalidFieldMask));
    }

    #[test]
    fn contract_rejects_drop_specialized_with_unresolved_scrutinee() {
        let mut interner = Interner::new();
        let name = interner.intern("xs");
        let expr = CoreExpr::DropSpecialized {
            scrutinee: crate::core::CoreVarRef::unresolved(name),
            unique_body: Box::new(CoreExpr::Lit(CoreLit::Int(1), s())),
            shared_body: Box::new(CoreExpr::Lit(CoreLit::Int(2), s())),
            span: s(),
        };
        let err = verify_contract(&expr).expect_err("expected invalid drop_spec scrutinee");
        assert!(err.iter().any(|e| e.kind == AetherErrorKind::InvalidDropSpecializedScrutinee));
    }

    #[test]
    fn contract_rejects_shared_branch_reusing_drop_specialized_scrutinee() {
        let mut interner = Interner::new();
        let xs = binder(1, interner.intern("xs"));
        let h = binder(2, interner.intern("h"));
        let t = binder(3, interner.intern("t"));

        let expr = CoreExpr::DropSpecialized {
            scrutinee: crate::core::CoreVarRef::resolved(&xs),
            unique_body: Box::new(CoreExpr::Con {
                tag: CoreTag::Cons,
                fields: vec![v(h), v(t)],
                span: s(),
            }),
            shared_body: Box::new(CoreExpr::Reuse {
                token: crate::core::CoreVarRef::resolved(&xs),
                tag: CoreTag::Cons,
                fields: vec![v(h), v(t)],
                field_mask: None,
                span: s(),
            }),
            span: s(),
        };

        let err = verify_contract(&expr).expect_err("expected invalid shared drop_spec reuse");
        assert!(
            err.iter().any(|e| e.kind == AetherErrorKind::InvalidDropSpecializedUse),
            "shared branch must not reuse the drop-specialized scrutinee"
        );
    }

    #[test]
    fn contract_accepts_an_explicit_shared_path_release() {
        let mut interner = Interner::new();
        let xs = binder(1, interner.intern("xs"));
        let h = binder(2, interner.intern("h"));
        let t = binder(3, interner.intern("t"));
        let rebuilt = || CoreExpr::Con { tag: CoreTag::Cons, fields: vec![v(h), v(t)], span: s() };
        let specialized = CoreExpr::DropSpecialized {
            scrutinee: CoreVarRef::resolved(&xs),
            unique_body: Box::new(CoreExpr::Reuse {
                token: CoreVarRef::resolved(&xs),
                tag: CoreTag::Cons,
                fields: vec![v(h), v(t)],
                field_mask: None,
                span: s(),
            }),
            shared_body: Box::new(dup(
                h,
                dup(
                    t,
                    CoreExpr::Drop {
                        var: CoreVarRef::resolved(&xs),
                        body: Box::new(rebuilt()),
                        span: s(),
                    },
                ),
            )),
            span: s(),
        };
        let expr = lam(vec![xs], on_cons(xs, h, t, specialized));
        let result = verify_contract(&expr);
        assert!(result.is_ok(), "{result:?}\n{expr:?}");
    }

    #[test]
    fn contract_rejects_aether_call_with_mismatched_mode_count() {
        let mut interner = Interner::new();
        let f = binder(1, interner.intern("f"));
        let x = binder(2, interner.intern("x"));
        let expr = CoreExpr::AetherCall {
            func: Box::new(v(f)),
            args: vec![v(x)],
            arg_modes: vec![],
            guarded_borrowed_args: vec![false],
            owned_after: Vec::new(),
            span: s(),
        };
        let err = verify_contract(&expr).expect_err("expected invalid aether_call mode count");
        assert!(err.iter().any(|e| e.kind == AetherErrorKind::InvalidAetherCallModes));
    }

    #[test]
    fn contract_accepts_valid_current_shapes() {
        let mut interner = Interner::new();
        let xs = binder(1, interner.intern("xs"));
        let h = binder(2, interner.intern("h"));
        let t = binder(3, interner.intern("t"));
        let color = binder(4, interner.intern("color"));
        let left = binder(5, interner.intern("left"));
        let key = binder(6, interner.intern("key"));
        let right = binder(7, interner.intern("right"));
        let node = CoreTag::Named(interner.intern("Node"));

        let list_reuse = CoreExpr::Reuse {
            token: crate::core::CoreVarRef::resolved(&xs),
            tag: CoreTag::Cons,
            fields: vec![v(h), v(t)],
            field_mask: Some(0),
            span: s(),
        };
        assert!(verify_contract(&list_reuse).is_ok());

        let named_adt_reuse = CoreExpr::Reuse {
            token: crate::core::CoreVarRef::resolved(&xs),
            tag: node.clone(),
            fields: vec![v(color), v(left), v(key), v(right)],
            field_mask: Some(0b1),
            span: s(),
        };
        assert!(verify_contract(&named_adt_reuse).is_ok());

        let list_drop_spec = CoreExpr::DropSpecialized {
            scrutinee: crate::core::CoreVarRef::resolved(&xs),
            unique_body: Box::new(CoreExpr::Reuse {
                token: crate::core::CoreVarRef::resolved(&xs),
                tag: CoreTag::Cons,
                fields: vec![v(h), v(t)],
                field_mask: Some(0b10),
                span: s(),
            }),
            shared_body: Box::new(CoreExpr::Con {
                tag: CoreTag::Cons,
                fields: vec![v(h), v(t)],
                span: s(),
            }),
            span: s(),
        };
        assert!(verify_contract(&list_drop_spec).is_ok());

        let named_adt_drop_spec = CoreExpr::DropSpecialized {
            scrutinee: crate::core::CoreVarRef::resolved(&xs),
            unique_body: Box::new(CoreExpr::Drop {
                var: crate::core::CoreVarRef::resolved(&right),
                body: Box::new(CoreExpr::Reuse {
                    token: crate::core::CoreVarRef::resolved(&xs),
                    tag: node.clone(),
                    fields: vec![v(color), v(left), v(key), v(left)],
                    field_mask: Some(0b1000),
                    span: s(),
                }),
                span: s(),
            }),
            shared_body: Box::new(CoreExpr::Drop {
                var: crate::core::CoreVarRef::resolved(&right),
                body: Box::new(CoreExpr::Con {
                    tag: node.clone(),
                    fields: vec![v(color), v(left), v(key), v(left)],
                    span: s(),
                }),
                span: s(),
            }),
            span: s(),
        };
        assert!(verify_contract(&named_adt_drop_spec).is_ok());

        let keep = binder(8, interner.intern("keep"));
        let branchy_named = CoreExpr::DropSpecialized {
            scrutinee: crate::core::CoreVarRef::resolved(&xs),
            unique_body: Box::new(CoreExpr::Case {
                scrutinee: Box::new(v(keep)),
                alts: vec![
                    CoreAlt {
                        pat: CorePat::Lit(CoreLit::Bool(true)),
                        guard: None,
                        rhs: CoreExpr::Reuse {
                            token: crate::core::CoreVarRef::resolved(&xs),
                            tag: node.clone(),
                            fields: vec![v(color), v(left), v(key), v(right)],
                            field_mask: Some(0),
                            span: s(),
                        },
                        span: s(),
                    },
                    CoreAlt {
                        pat: CorePat::Wildcard,
                        guard: None,
                        rhs: CoreExpr::Reuse {
                            token: crate::core::CoreVarRef::resolved(&xs),
                            tag: node,
                            fields: vec![v(color), v(left), v(key), v(left)],
                            field_mask: Some(0b1000),
                            span: s(),
                        },
                        span: s(),
                    },
                ],
                join_ty: None,
                span: s(),
            }),
            shared_body: Box::new(CoreExpr::Case {
                scrutinee: Box::new(v(keep)),
                alts: vec![
                    CoreAlt {
                        pat: CorePat::Lit(CoreLit::Bool(true)),
                        guard: None,
                        rhs: CoreExpr::Con {
                            tag: CoreTag::Named(interner.intern("Node")),
                            fields: vec![v(color), v(left), v(key), v(right)],
                            span: s(),
                        },
                        span: s(),
                    },
                    CoreAlt {
                        pat: CorePat::Wildcard,
                        guard: None,
                        rhs: CoreExpr::Con {
                            tag: CoreTag::Named(interner.intern("Node")),
                            fields: vec![v(color), v(left), v(key), v(left)],
                            span: s(),
                        },
                        span: s(),
                    },
                ],
                join_ty: None,
                span: s(),
            }),
            span: s(),
        };
        assert!(verify_contract(&branchy_named).is_ok());
    }

    #[test]
    fn diagnostics_report_specific_missed_reuse_reason() {
        let mut interner = Interner::new();
        let xs = binder(1, interner.intern("xs"));
        let left = binder(2, interner.intern("left"));
        let key = binder(3, interner.intern("key"));
        let right = binder(4, interner.intern("right"));
        let tmp = binder(5, interner.intern("tmp"));
        let node = CoreTag::Named(interner.intern("Node"));

        let io = crate::syntax::builtin_effects::io_effect_symbol(&mut interner);
        let print = interner.intern("print");
        let expr = CoreExpr::Case {
            scrutinee: Box::new(v(xs)),
            alts: vec![CoreAlt {
                pat: CorePat::Con {
                    tag: node.clone(),
                    fields: vec![
                        CorePat::Wildcard,
                        CorePat::Var(left),
                        CorePat::Var(key),
                        CorePat::Var(right),
                    ],
                },
                guard: None,
                rhs: CoreExpr::Let {
                    var: tmp,
                    rhs: Box::new(CoreExpr::Perform {
                        effect: io,
                        operation: print,
                        args: vec![v(key)],
                        owned_after: Vec::new(),
                        span: s(),
                    }),
                    body: Box::new(CoreExpr::Con {
                        tag: node,
                        fields: vec![
                            CoreExpr::Lit(CoreLit::Int(0), s()),
                            v(left),
                            v(tmp),
                            v(right),
                        ],
                        span: s(),
                    }),
                    span: s(),
                },
                span: s(),
            }],
            join_ty: None,
            span: s(),
        };

        let diags = verify_diagnostics(&expr);
        assert!(diags.iter().any(|diag| {
            diag.kind == AetherDiagnosticKind::MissedReuse
                && diag.message.contains("EffectfulBoundary")
        }));
    }

    /// `init`'s arm once drop_spec has split it: the unique path reuses `xs`,
    /// and the shared path builds a fresh cell because `xs` is still held.
    /// That fresh cell is the point of the shared path, not a missed reuse.
    #[test]
    fn a_shared_path_building_a_fresh_cell_is_not_a_missed_reuse() {
        let mut interner = Interner::new();
        let [xs, h, t, h2, t2] = [(1, "xs"), (2, "h"), (3, "t"), (4, "h2"), (5, "t2")]
            .map(|(id, name)| binder(id, interner.intern(name)));
        let cons = |a, b| CorePat::Con {
            tag: CoreTag::Cons,
            fields: vec![CorePat::Var(a), CorePat::Var(b)],
        };
        let on_t = |rhs| CoreExpr::Case {
            scrutinee: Box::new(v(t)),
            alts: vec![CoreAlt { pat: cons(h2, t2), guard: None, rhs, span: s() }],
            join_ty: None,
            span: s(),
        };
        let expr = CoreExpr::Case {
            scrutinee: Box::new(v(xs)),
            alts: vec![CoreAlt {
                pat: cons(h, t),
                guard: None,
                rhs: CoreExpr::DropSpecialized {
                    scrutinee: CoreVarRef::resolved(&xs),
                    unique_body: Box::new(on_t(CoreExpr::Reuse {
                        token: CoreVarRef::resolved(&xs),
                        tag: CoreTag::Cons,
                        fields: vec![v(h), v(t)],
                        field_mask: None,
                        span: s(),
                    })),
                    shared_body: Box::new(on_t(CoreExpr::Con {
                        tag: CoreTag::Cons,
                        fields: vec![v(h), v(t)],
                        span: s(),
                    })),
                    span: s(),
                },
                span: s(),
            }],
            join_ty: None,
            span: s(),
        };

        let missed: Vec<_> = verify_diagnostics(&expr)
            .into_iter()
            .filter(|diag| diag.kind == AetherDiagnosticKind::MissedReuse)
            .collect();
        assert!(missed.is_empty(), "{missed:?}");
    }
}
