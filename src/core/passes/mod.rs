mod algebraic;
/// Core IR optimization passes.
///
/// These passes operate on `CoreExpr` / `CoreProgram` before backend lowering.
/// Passes run after `lower_ast::lower_program_ast` produces a `CoreProgram`.
mod anf;
mod beta;
mod canonicalize;
mod case_of_case;
mod cokc;
mod const_fold;
mod dead_let;
pub mod dict_elaborate;
mod disciplined_inline;
mod evidence;
mod handle_frame;
mod helpers;
mod inline;
mod inliner;
mod keep;
mod known_dictionaries;
mod limits;
pub mod lint;
mod primop_promote;
mod purity;
pub(crate) mod spec_args;
mod spec_dicts;
mod specialize;
pub mod static_contract;
mod tail_resumptive;
mod type_beta;
mod type_layers;
mod type_unify;

pub(crate) use helpers::is_primop_pure;

pub use algebraic::algebraic_simplify;
pub use anf::{anf_normalize, def_result_rep, primop_result_rep};
pub use beta::beta_reduce;
pub use canonicalize::call_and_case_canonicalize;
pub use case_of_case::case_of_case;
pub use cokc::case_of_known_constructor;
pub use const_fold::constant_fold;
pub use dead_let::elim_dead_let;
use dict_elaborate::build_referenced_dictionaries;
pub(crate) use dict_elaborate::reachable_methods;
pub use disciplined_inline::disciplined_inline;
pub use evidence::evidence_pass;
pub use handle_frame::handle_body_frames;
pub(crate) use helpers::expr_size;
pub use inline::inline_trivial_lets;
pub use inliner::inline_lets;
pub use primop_promote::promote_builtins;
pub use specialize::specialize_known_shapes;
pub use tail_resumptive::performs_effect;

use std::collections::HashSet;

use crate::core::{CoreExpr, CorePat, CoreProgram, erase_types, type_of::TypeOf};
use crate::diagnostics::compiler_errors::CORE_LINT_FAILURE;
use crate::diagnostics::position::Span;
use crate::diagnostics::{
    Diagnostic, DiagnosticBuilder, DiagnosticCategory, DiagnosticPhase, ErrorType, diagnostic_for,
};
use crate::shared::{
    opt_bisect,
    pass_times::{self, time},
};
use crate::syntax::interner::Interner;
use crate::types::class_env::ClassEnv;

// ── Pass pipeline ─────────────────────────────────────────────────────────────

/// Run all Core IR passes in order.
///
/// Simplification passes (iterated when `optimize` is true):
/// 1. `beta_reduce`              — eliminate `App(Lam(x, body), arg)` redexes
/// 2. `case_of_case`             — push outer case into inner case arms
/// 3. `case_of_known_constructor` — reduce `Case(Con/Lit, alts)` statically
/// 4. `inline_lets`              — inline dead, single-use, and small let-bindings
///    (subsumes `inline_trivial_lets`; uses occurrence analysis)
/// 5. `elim_dead_let`            — drop unused pure bindings left over
///
/// Normalization passes (run once after simplification):
/// 6. `evidence_pass`            — rewrite TR Handle/Perform into evidence passing
/// 7. `handle_body_frames`       — run a handle's body in a frame of its own
/// 8. `anf_normalize`            — flatten nested subexpressions into let-chains
///
/// When `optimize` is true, simplification passes run up to 3 rounds (fixed-
/// point iteration inspired by GHC's Core simplifier).  Each additional round
/// can discover opportunities exposed by the previous round (e.g. beta
/// reduction exposing a known constructor for COKC).
#[allow(clippy::result_large_err)]
pub fn run_core_passes(program: &mut CoreProgram) -> Result<(), Diagnostic> {
    run_semantic_core_passes_with_optional_interner(program, None, false).map(|_| ())
}

#[allow(clippy::result_large_err)]
pub fn run_core_passes_with_interner(
    program: &mut CoreProgram,
    interner: &Interner,
    optimize: bool,
) -> Result<(), Diagnostic> {
    run_core_passes_with_interner_and_warnings(program, interner, optimize).map(|_| ())
}

#[allow(clippy::result_large_err)]
pub fn run_core_passes_with_interner_and_registry(
    program: &mut CoreProgram,
    interner: &Interner,
    optimize: bool,
    preloaded_registry: crate::aether::borrow_infer::BorrowRegistry,
) -> Result<(), Diagnostic> {
    run_semantic_core_passes_with_optional_interner(program, Some(interner), optimize)
        .map(|_| ())?;
    run_aether_passes_with_optional_interner(program, Some(interner), preloaded_registry)
        .map(|_| ())
}

/// As [`run_core_passes_with_interner`], for a debug build (proposal 0188
/// S6, S9c): every pass runs, but no binder the program wrote is substituted
/// away — a `let`, a lambda's parameter or a pattern variable it named stays,
/// bound by a `let` where a pass would have inlined it — so that a native
/// debugger shows each variable and stops on each line, as the VM debugger
/// does. Returns the lambdas the simplifier inlined, for debug information.
#[allow(clippy::result_large_err)]
pub fn run_core_passes_keeping_variables(
    program: &mut CoreProgram,
    interner: &Interner,
    optimize: bool,
) -> Result<Vec<crate::core::InlineSite>, Diagnostic> {
    let kept = keep::source_binders(program, interner);
    let (result, sites) = keep::keeping(kept, || {
        run_semantic_core_passes_with_optional_interner(program, Some(interner), optimize)
    });
    result.map(|_| sites)
}

#[allow(clippy::result_large_err)]
pub fn run_core_passes_with_interner_and_warnings(
    program: &mut CoreProgram,
    interner: &Interner,
    optimize: bool,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    run_semantic_core_passes_with_optional_interner(program, Some(interner), optimize)
}

/// What becomes of a call that does nothing when nothing uses its result. A
/// debug build keeps it, so that a debugger can step into it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum UnusedCalls {
    Kept,
    Dropped,
}

/// Maximum number of simplification rounds when `-O` is enabled.
const MAX_SIMPLIFIER_ROUNDS: usize = 3;

#[allow(clippy::result_large_err)]
fn run_semantic_core_passes_with_optional_interner(
    program: &mut CoreProgram,
    interner: Option<&Interner>,
    optimize: bool,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    // Find the maximum binder ID so passes can allocate fresh IDs above it.
    let _timer = pass_times::start("core passes");
    let mut next_id = next_fresh_binder_id(program);
    simplify(program, interner, optimize, UnusedCalls::Kept)?;
    normalize(program, interner, &mut next_id)
}

/// As [`run_core_passes_with_interner_and_warnings`], for a build without
/// `-g`: an unused call that does nothing is dropped, and `optimize` also
/// copies a recursive function for a lambda or a function a call gives it
/// (proposal 0212). The copies are new definitions, whose names the
/// interner takes.
#[allow(clippy::result_large_err)]
pub fn run_core_passes_making_copies(
    program: &mut CoreProgram,
    interner: &mut Interner,
    optimize: bool,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    let _timer = pass_times::start("core passes");
    let mut next_id = next_fresh_binder_id(program);
    if time("spec_dicts", || {
        spec_dicts::specialise_overloaded(program, interner, &mut next_id, optimize)
    }) {
        core_lint_stage(program, "spec_dicts", pass_flags(program), Some(interner))?;
    }
    simplify(program, Some(interner), optimize, UnusedCalls::Dropped)?;
    // A debug build keeps the functions the program wrote.
    if optimize
        && !keep::is_keeping()
        && time("spec_args", || spec_args::specialise_arguments(program, interner, &mut next_id))
    {
        core_lint_stage(program, "spec_args", pass_flags(program), Some(interner))?;
        // Reduces each call of the argument in a copy.
        simplify_round(program, Some(interner), UnusedCalls::Dropped)?;
    }
    normalize(program, Some(interner), &mut next_id)
}

#[allow(clippy::result_large_err)]
fn simplify(
    program: &mut CoreProgram,
    interner: Option<&Interner>,
    optimize: bool,
    unused_calls: UnusedCalls,
) -> Result<(), Diagnostic> {
    // ── Stage 0: Promote known builtin calls to PrimOp ─────────────────
    // Must run after binder resolution (so `binder: None` is reliable) and
    // before simplification (so Core passes see PrimOp, not App).
    if let Some(interner) = interner {
        time("promote_builtins", || promote_builtins(program, interner));
        if crate::shared::verify_each::is_active() {
            core_lint_stage(program, "promote_builtins", program.lint, Some(interner))?;
        }
    }

    // ── Stage 1: Simplification passes (iterated when optimize=true) ─────
    let max_rounds = if optimize { MAX_SIMPLIFIER_ROUNDS } else { 1 };

    for round in 0..max_rounds {
        // Measure total program size before this round to detect changes.
        //
        // Limitation: `expr_size` counts nodes. A pass that rewrites without
        // changing node count (e.g. `call_and_case_canonicalize` normalising
        // the shape of a call without adding or removing subterms) will look
        // like a no-op to this fixed-point detector and may prevent a later
        // round from running even when one would still make progress. In
        // practice every simplification pass today either shrinks the tree
        // or exposes a reduction that does. If that ever stops being true,
        // replace this heuristic with a per-pass `changed: bool` flag.
        let size_before: usize = program.defs.iter().map(|d| helpers::expr_size(&d.expr)).sum();

        simplify_round(program, interner, unused_calls)?;

        // After the first round, check whether anything changed.
        // If the total node count is the same, no pass fired — stop early.
        if round > 0 {
            let size_after: usize = program.defs.iter().map(|d| helpers::expr_size(&d.expr)).sum();
            if size_after == size_before {
                break;
            }
        }
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn simplify_round(
    program: &mut CoreProgram,
    interner: Option<&Interner>,
    unused_calls: UnusedCalls,
) -> Result<(), Diagnostic> {
    let scope = lint_scope(program);
    let _known = (unused_calls == UnusedCalls::Dropped)
        .then(|| time("purity", || purity::know_functions_of(program)));
    // Definitions are simplified one at a time, so their order must not
    // matter; `--shuffle-seed` varies it to check (0190 §9).
    for index in crate::shared::shuffle::visit_order(program.defs.len(), "core-simplify") {
        let def = &mut program.defs[index];
        opt_bisect::set_def(|| opt_bisect::def_name(def.name, interner));
        let mut e = std::mem::replace(&mut def.expr, CoreExpr::placeholder());
        time("type_beta", || type_beta::apply_type_lambdas(&mut e, &mut program.types));
        let check =
            |e: &CoreExpr, pass| check_pass(program, index, e, pass, scope.as_ref(), interner);
        check(&e, "type_beta")?;
        let e = time("beta_reduce", || beta_reduce(e));
        check(&e, "beta_reduce")?;
        let e = time("case_of_case", || case_of_case(e));
        check(&e, "case_of_case")?;
        let e = time("case_of_known_constructor", || case_of_known_constructor(e));
        check(&e, "case_of_known_constructor")?;
        let e = time("call_and_case_canonicalize", || call_and_case_canonicalize(e));
        check(&e, "call_and_case_canonicalize")?;
        let e = time("specialize_known_shapes", || specialize_known_shapes(e));
        check(&e, "specialize_known_shapes")?;
        let e = time("algebraic_simplify", || algebraic_simplify(e));
        check(&e, "algebraic_simplify")?;
        let e = time("constant_fold", || constant_fold(e));
        check(&e, "constant_fold")?;
        let e = time("disciplined_inline", || disciplined_inline(e));
        check(&e, "disciplined_inline")?;
        let e = time("inline_lets", || inline_lets(e));
        check(&e, "inline_lets")?;
        let e = time("elim_dead_let", || elim_dead_let(e));
        check(&e, "elim_dead_let")?;
        program.defs[index].expr = e;
    }

    normalize_lam_param_type_lengths(program, interner);

    // Verify Core invariants after each simplification round.
    core_lint_stage(program, "simplification", program.lint, interner)?;
    Ok(())
}

#[allow(clippy::result_large_err)]
fn normalize(
    program: &mut CoreProgram,
    interner: Option<&Interner>,
    next_id: &mut u32,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    let mut warnings: Vec<Diagnostic> = Vec::new();

    // `cargo xtask bisect-opt` diffs one definition between two limits
    // (0190 §13).
    if let Some(interner) = interner
        && opt_bisect::is_active()
    {
        for def in &program.defs {
            if opt_bisect::shows(&opt_bisect::def_name(def.name, Some(interner))) {
                eprintln!(
                    "opt-bisect-show: core {}\n{}\nopt-bisect-show: end",
                    opt_bisect::def_name(def.name, Some(interner)),
                    crate::core::display::display_expr_readable(&def.expr, interner)
                );
            }
        }
    }

    // ── Stage 1b: Static typing contract validation (Proposal 0167 Part 7) ─
    //
    // Spot-check each Core definition's HM-resolved result type for illegal
    // unresolved residue *before* normalization settles representations.
    //
    // Violations emit at `Severity::Error` (see `build_violation` in
    // `static_contract.rs`). The AST-level strict validator is the primary
    // gate; this pass catches residue the AST pass missed — by definition
    // a real contract violation.
    //
    // The diagnostics still travel through the `warnings` return channel
    // because the surrounding pass infrastructure uses that channel as a
    // general "non-fatal diagnostics" bag. Callers (the type-inference
    // pass) treat Error-severity entries as fatal via `has_hm_diagnostics`.
    //
    // `FLUX_CORE_CONTRACT_SILENT` exists as a temporary escape hatch in
    // case a real user program trips a false-positive during rollout. It
    // can be removed once we have confidence in the pass.
    if let Some(interner) = interner
        && std::env::var_os("FLUX_CORE_CONTRACT_SILENT").is_none()
    {
        let report = time("static_contract", || {
            static_contract::validate_core_static_contract(program, interner)
        });
        warnings.extend(report.violations);
    }

    // ── Stage 2: Normalization passes (run once) ─────────────────────────
    let scope = lint_scope(program);
    let pure_calls: std::collections::HashSet<_> = interner
        .map(|interner| {
            crate::ast::route_effectful_primops::routed_intrinsic_names()
                .filter_map(|name| interner.lookup(name))
                .collect()
        })
        .unwrap_or_default();
    let globals = lint::types::Globals::of(&program.defs);
    // The order may change the fresh binders `next_id` hands out, never the
    // program (0190 §9).
    for index in crate::shared::shuffle::visit_order(program.defs.len(), "core-normalize") {
        let e = std::mem::replace(&mut program.defs[index].expr, CoreExpr::placeholder());
        let check = |program: &CoreProgram, e: &CoreExpr, pass| {
            check_pass(program, index, e, pass, scope.as_ref(), interner)
        };
        let e = time("evidence_pass", || {
            evidence_pass(e, next_id, &pure_calls, &program.operations, &mut program.types)
        });
        check(program, &e, "evidence_pass")?;
        let e = time("handle_body_frames", || {
            handle_body_frames(e, &mut TypeOf::new(program, &globals))
        });
        check(program, &e, "handle_body_frames")?;
        let e = time("anf_normalize", || {
            anf_normalize(e, next_id, &mut TypeOf::new(program, &globals))
        });
        check(program, &e, "anf_normalize")?;
        program.defs[index].expr = e;
    }

    // Verify Core invariants after normalization.
    core_lint_stage(program, "normalization", program.lint, interner)?;
    time("erase_types", || erase_types(program));

    limits::check_field_counts(program)?;

    Ok(warnings)
}

fn normalize_lam_param_type_lengths(program: &mut CoreProgram, _interner: Option<&Interner>) {
    for def in &mut program.defs {
        normalize_lam_param_type_lengths_expr(&mut def.expr);
    }
}

fn normalize_lam_param_type_lengths_expr(expr: &mut CoreExpr) {
    match expr {
        CoreExpr::Lam { params, param_types, body, .. } => {
            if !param_types.is_empty() && param_types.len() < params.len() {
                let missing = params.len() - param_types.len();
                let mut normalized = vec![None; missing];
                normalized.append(param_types);
                *param_types = normalized;
            }
            normalize_lam_param_type_lengths_expr(body);
        }
        CoreExpr::App { func, args, .. } => {
            normalize_lam_param_type_lengths_expr(func);
            for arg in args {
                normalize_lam_param_type_lengths_expr(arg);
            }
        }
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
            normalize_lam_param_type_lengths_expr(rhs);
            normalize_lam_param_type_lengths_expr(body);
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                normalize_lam_param_type_lengths_expr(rhs);
            }
            normalize_lam_param_type_lengths_expr(body);
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            normalize_lam_param_type_lengths_expr(scrutinee);
            for alt in alts {
                if let Some(guard) = &mut alt.guard {
                    normalize_lam_param_type_lengths_expr(guard);
                }
                normalize_lam_param_type_lengths_expr(&mut alt.rhs);
            }
        }
        CoreExpr::Con { fields, .. } | CoreExpr::PrimOp { args: fields, .. } => {
            for field in fields {
                normalize_lam_param_type_lengths_expr(field);
            }
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. }
        | CoreExpr::MemberAccess { object: value, .. }
        | CoreExpr::TupleField { object: value, .. } => {
            normalize_lam_param_type_lengths_expr(value);
        }
        CoreExpr::Perform { args, .. } => {
            for arg in args {
                normalize_lam_param_type_lengths_expr(arg);
            }
        }
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            normalize_lam_param_type_lengths_expr(body);
            if let Some(parameter) = parameter {
                normalize_lam_param_type_lengths_expr(parameter);
            }
            for handler in handlers {
                normalize_lam_param_type_lengths_expr(&mut handler.body);
            }
        }
        CoreExpr::Var { .. } | CoreExpr::Lit(_, _) => {}
    }
}

#[allow(clippy::result_large_err)]
pub fn run_aether_passes_with_interner_and_registry(
    program: &mut CoreProgram,
    interner: &Interner,
    preloaded_registry: crate::aether::borrow_infer::BorrowRegistry,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    run_aether_passes_with_optional_interner(program, Some(interner), preloaded_registry)
}

#[allow(clippy::result_large_err)]
pub fn run_aether_passes(program: &mut CoreProgram) -> Result<Vec<Diagnostic>, Diagnostic> {
    run_aether_passes_with_optional_interner(
        program,
        None,
        crate::aether::borrow_infer::BorrowRegistry::default(),
    )
}

#[allow(clippy::result_large_err)]
fn run_aether_passes_with_optional_interner(
    program: &mut CoreProgram,
    interner: Option<&Interner>,
    preloaded_registry: crate::aether::borrow_infer::BorrowRegistry,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    let (aether_program, warnings) =
        crate::aether::lower_core_to_aether_program(program, interner, preloaded_registry)?;
    verify_aether_program_contract(&aether_program, interner)?;
    *program = aether_program.into_core();
    Ok(warnings)
}

/// Checks every definition of a lowered program against the fatal Aether
/// contract.
#[allow(clippy::result_large_err)]
pub(crate) fn verify_aether_program_contract(
    program: &crate::aether::AetherProgram,
    interner: Option<&Interner>,
) -> Result<(), Diagnostic> {
    let _timer = pass_times::start("verify_contract");
    for def in program.defs() {
        verify_aether_contract_stage_aether(
            def,
            &def.expr,
            "lower_core_to_aether_program",
            interner,
        )?;
    }
    Ok(())
}

/// Run semantic FBIP checking on annotated functions after Aether passes.
pub fn check_fbip_annotations(
    program: &CoreProgram,
    interner: &crate::syntax::interner::Interner,
) -> crate::aether::check_fbip::FbipCheckResult {
    crate::aether::check_fbip::check_fbip(program, interner)
}

/// Walk an expression tree to find the maximum `CoreBinderId` in use.
pub(crate) fn next_fresh_binder_id(program: &CoreProgram) -> u32 {
    let mut max_binder_id: u32 = 0;
    for def in &program.defs {
        max_binder_id = max_binder_id.max(def.binder.id.0);
        collect_max_binder_id(&def.expr, &mut max_binder_id);
    }
    max_binder_id + 1
}

fn collect_max_binder_id(expr: &CoreExpr, max: &mut u32) {
    use crate::core::CoreExpr::*;
    match expr {
        Var { .. } | Lit(_, _) => {}
        Lam { params, body, .. } => {
            for p in params {
                *max = (*max).max(p.id.0);
            }
            collect_max_binder_id(body, max);
        }
        App { func, args, .. } => {
            collect_max_binder_id(func, max);
            for a in args {
                collect_max_binder_id(a, max);
            }
        }
        Let { var, rhs, body, .. } | LetRec { var, rhs, body, .. } => {
            *max = (*max).max(var.id.0);
            collect_max_binder_id(rhs, max);
            collect_max_binder_id(body, max);
        }
        LetRecGroup { bindings, body, .. } => {
            for (b, rhs) in bindings {
                *max = (*max).max(b.id.0);
                collect_max_binder_id(rhs, max);
            }
            collect_max_binder_id(body, max);
        }
        Case { scrutinee, alts, .. } => {
            collect_max_binder_id(scrutinee, max);
            for alt in alts {
                collect_max_pattern_binder_id(&alt.pat, max);
                collect_max_binder_id(&alt.rhs, max);
                if let Some(g) = &alt.guard {
                    collect_max_binder_id(g, max);
                }
            }
        }
        Con { fields, .. } => {
            for f in fields {
                collect_max_binder_id(f, max);
            }
        }
        PrimOp { args, .. } => {
            for a in args {
                collect_max_binder_id(a, max);
            }
        }
        Return { value, .. }
        | TyLam { expr: value, .. }
        | TyApp { expr: value, .. }
        | Typed { expr: value, .. } => collect_max_binder_id(value, max),
        Perform { args, .. } => {
            for a in args {
                collect_max_binder_id(a, max);
            }
        }
        Handle { body, handlers, .. } => {
            collect_max_binder_id(body, max);
            for h in handlers {
                *max = (*max).max(h.resume.id.0);
                for p in &h.params {
                    *max = (*max).max(p.id.0);
                }
                collect_max_binder_id(&h.body, max);
            }
        }
        MemberAccess { object, .. } | TupleField { object, .. } => {
            collect_max_binder_id(object, max);
        }
    }
}

fn collect_max_pattern_binder_id(pat: &CorePat, max: &mut u32) {
    match pat {
        CorePat::Var(binder) => *max = (*max).max(binder.id.0),
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            for field in fields {
                collect_max_pattern_binder_id(field, max);
            }
        }
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
    }
}

/// Completes lowering's output: defines the dictionaries `program` names,
/// when `class_env` is given, and lints the whole.
#[allow(clippy::result_large_err)]
pub(crate) fn finish_lowering(
    program: &mut CoreProgram,
    class_env: Option<&ClassEnv>,
    interner: Option<&Interner>,
    flags: lint::LintFlags,
) -> Result<(), Diagnostic> {
    if let (Some(class_env), Some(interner)) = (class_env, interner) {
        // Seeded from every binder in the program, bodies included, so a
        // dictionary's binder can't collide with one inside a definition.
        let mut next_id = next_fresh_binder_id(program);
        time("dictionaries", || {
            build_referenced_dictionaries(program, class_env, interner, &mut next_id)
        });
    }
    program.lint = flags;
    core_lint_stage(program, "lowering", flags, interner)?;
    mark_accepted_mismatches(program);
    Ok(())
}

/// Moves what [`CoreProgram::accepted_mismatches`] says of a place in the
/// source onto the expressions there, which the passes move and copy.
fn mark_accepted_mismatches(program: &mut CoreProgram) {
    let accepted = std::mem::take(&mut program.accepted_mismatches);
    if !accepted.is_empty() {
        for def in &mut program.defs {
            mark_unchecked(&mut def.expr, &accepted);
        }
    }
}

fn mark_unchecked(expr: &mut CoreExpr, accepted: &HashSet<Span>) {
    let is_accepted = accepted.contains(&expr.span());
    let mark = |expr: &mut CoreExpr| {
        *expr = std::mem::replace(expr, CoreExpr::placeholder()).unchecked();
    };
    for child in expr.untyped_mut().children_mut() {
        mark_unchecked(child, accepted);
        // A pass that takes `expr` apart leaves its parts to disagree.
        if is_accepted {
            mark(child);
        }
    }
    if is_accepted {
        mark(expr);
    }
}

/// Verify Core IR structural invariants for the entire program.
///
/// Fatal: any lint violation produces an `E998 CORE_LINT_FAILURE` diagnostic
/// and aborts compilation. Called after every simplification round and after
/// normalization; see [`compiler_errors::CORE_LINT_FAILURE`]. The previous
/// warning-only (`W998`) mode was promoted to an error under Proposal 0155 so
/// malformed Core produced by a Core pass cannot silently flow into the
/// backend. Compare with GHC's `-dcore-lint`, which is opt-in but also fatal
/// when enabled.
#[allow(clippy::result_large_err)]
pub(crate) fn core_lint_stage(
    program: &CoreProgram,
    stage: &'static str,
    flags: lint::LintFlags,
    interner: Option<&Interner>,
) -> Result<(), Diagnostic> {
    let _timer = pass_times::start("lint");
    if let Err(errors) = lint::lint_core_program(program, flags) {
        return Err(core_lint_failure(&errors, &format!("`{stage}`"), interner));
    }
    // Only once the structure is sound: the rules look binders up by id.
    if flags.check_types && lint::types::gate() {
        let errors = lint::types::check_types(program, interner).errors;
        if !errors.is_empty() {
            return Err(core_type_failure(&errors, stage, interner));
        }
    }
    Ok(())
}

fn core_lint_failure(
    errors: &[lint::CoreLintError],
    after: &str,
    interner: Option<&Interner>,
) -> Diagnostic {
    diagnostic_for(&CORE_LINT_FAILURE)
        .with_message(format!(
            "Core IR has {} structural violation(s) after {after}:\n{}",
            errors.len(),
            lint_details(errors, interner)
        ))
        .with_phase(DiagnosticPhase::Validation)
}

/// What the typed lint found after `after`, a pass or a stage.
fn core_type_failure(
    errors: &[lint::CoreLintError],
    after: &str,
    interner: Option<&Interner>,
) -> Diagnostic {
    diagnostic_for(&CORE_LINT_FAILURE)
        .with_message(format!(
            "This is a compiler bug, not a problem in your code: the types of the program disagree \
             in {} place(s) after {after}, so it was not compiled.\n\nFor the bug report:\n{}",
            errors.len(),
            lint_details(errors, interner)
        ))
        .with_hint_text(
            "Please report this at: https://github.com/flux-lang/flux/issues\nSetting \
             FLUX_CORE_TYPES=0 builds it anyway, but the program may then crash or print wrong \
             results.",
        )
        .with_phase(DiagnosticPhase::Validation)
}

fn lint_details(errors: &[lint::CoreLintError], interner: Option<&Interner>) -> String {
    let line = |error: &lint::CoreLintError| {
        let def = error.def_name.map(|name| {
            let resolved = interner.and_then(|i| i.try_resolve(name)).unwrap_or("?");
            format!(" in `{resolved}`")
        });
        format!("  [{:?}]{} {}", error.kind, def.unwrap_or_default(), error.message)
    };
    errors.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// What the lint checks after a pass on the whole program. The type rules wait
/// for the end of the stage, unless `--verify-each` asks which pass broke them.
fn pass_flags(program: &CoreProgram) -> lint::LintFlags {
    let check_types = program.lint.check_types && crate::shared::verify_each::is_active();
    lint::LintFlags { check_types, ..program.lint }
}

/// What every definition can use of the others: their binders, all in scope,
/// and their types.
struct PassScope {
    binders: HashSet<crate::core::CoreBinderId>,
    globals: lint::types::Globals,
    /// The type variables each definition names only in scope.
    quantified: Vec<lint::type_scope::Quantified>,
}

impl PassScope {
    fn of(program: &CoreProgram) -> Self {
        Self {
            binders: program.defs.iter().map(|def| def.binder.id).collect(),
            globals: lint::types::Globals::of(&program.defs),
            quantified: program
                .defs
                .iter()
                .map(|def| lint::type_scope::kept_in_scope(&def.expr, &program.types))
                .collect(),
        }
    }
}

/// The scope to lint each definition in after each pass, under
/// `--verify-each` (0190 §14).
fn lint_scope(program: &CoreProgram) -> Option<PassScope> {
    crate::shared::verify_each::is_active().then(|| PassScope::of(program))
}

/// After each Core pass on one definition, whose body `expr` is out of
/// `program`: Aether's contract, and under `--verify-each` (`scope` is
/// `Some`) Core lint as well, naming the pass.
#[allow(clippy::result_large_err)]
fn check_pass(
    program: &CoreProgram,
    index: usize,
    expr: &CoreExpr,
    pass: &'static str,
    scope: Option<&PassScope>,
    interner: Option<&Interner>,
) -> Result<(), Diagnostic> {
    let _timer = pass_times::start("check");
    let def = &program.defs[index];
    verify_aether_contract_stage(def, expr, pass)?;
    let Some(scope) = scope else {
        return Ok(());
    };
    let after = || {
        let name = interner.and_then(|i| i.try_resolve(def.name)).unwrap_or("?");
        format!("`{pass}` in `{name}`")
    };
    if let Err(errors) = lint::lint_core_expr(expr, &scope.binders, program.lint) {
        return Err(core_lint_failure(&errors, &after(), interner));
    }
    if program.lint.check_types && lint::types::gate() {
        let context = lint::types::TypeContext::of(program);
        let quantified = &scope.quantified[index];
        let errors =
            lint::types::check_definition(def, expr, context, &scope.globals, quantified, interner);
        if !errors.is_empty() {
            return Err(core_type_failure(&errors, &after(), interner));
        }
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn verify_aether_contract_stage(
    def: &crate::core::CoreDef,
    expr: &CoreExpr,
    stage: &'static str,
) -> Result<(), Diagnostic> {
    if let Err(errors) = crate::aether::verify::verify_contract(expr) {
        return Err(aether_contract_error_core(def, stage, &errors));
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn verify_aether_contract_stage_aether(
    def: &crate::aether::AetherDef,
    expr: &crate::aether::AetherExpr,
    stage: &'static str,
    interner: Option<&Interner>,
) -> Result<(), Diagnostic> {
    if let Err(errors) =
        crate::aether::verify::verify_def_contract_aether(expr, def.borrow_signature.as_ref())
    {
        return Err(aether_contract_error_aether(def, stage, &errors, interner));
    }
    Ok(())
}

fn aether_contract_error_core(
    def: &crate::core::CoreDef,
    stage: &'static str,
    errors: &[crate::aether::verify::AetherError],
) -> Diagnostic {
    aether_contract_error_common("this definition", def.span, stage, errors)
}

pub(crate) fn aether_contract_error_aether(
    def: &crate::aether::AetherDef,
    stage: &'static str,
    errors: &[crate::aether::verify::AetherError],
    interner: Option<&Interner>,
) -> Diagnostic {
    // A top-level expression's `name` is a placeholder symbol, which resolves to
    // whatever was interned first.
    let subject = if def.is_anonymous {
        "a top-level expression".to_string()
    } else {
        interner
            .and_then(|interner| interner.try_resolve(def.name))
            .map_or_else(|| "this definition".to_string(), |name| format!("`{name}`"))
    };
    aether_contract_error_common(&subject, def.span, stage, errors)
}

pub(crate) fn aether_contract_error_common(
    subject: &str,
    def_span: crate::diagnostics::position::Span,
    stage: &'static str,
    errors: &[crate::aether::verify::AetherError],
) -> Diagnostic {
    let bullet_lines =
        errors.iter().map(|error| format!("- {:?}", error.kind)).collect::<Vec<_>>().join("\n");
    let details =
        errors.iter().map(|error| format!("- {}", error.message)).collect::<Vec<_>>().join("\n");
    Diagnostic::make_error_dynamic(
        "E999",
        "AETHER VERIFICATION FAILED",
        ErrorType::Compiler,
        format!(
            "This is a compiler bug, not a problem in your code: the ownership plan for {} is \
             unsound, so it was not compiled.\n\nFor the bug report, after `{}`:\n{}\n\n{}",
            subject, stage, bullet_lines, details
        ),
        Some(
            "Please report this at: https://github.com/flux-lang/flux/issues\nSetting \
             FLUX_AETHER_VERIFY=0 builds it anyway, but the program may then crash or print \
             wrong results."
                .to_string(),
        ),
        "",
        def_span,
    )
    .with_display_title("Aether Verification Failed")
    .with_category(DiagnosticCategory::Internal)
    .with_phase(DiagnosticPhase::Validation)
    .with_primary_label(def_span, "the plan for this definition was rejected")
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod spec_args_tests;
#[cfg(test)]
mod spec_dicts_tests;

#[cfg(test)]
mod typed_tests;
