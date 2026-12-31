//! Aether — Flux's compile-time reference counting optimization.
//!
//! Implements Perceus-style dup/drop insertion for Core IR, enabling:
//! - Phase 5: explicit `Dup` (Rc::clone) and `Drop` (early release) in Core IR
//! - Phase 6: borrowing analysis to elide dup/drop for read-only params
//! - Phase 7: reuse tokens for zero-allocation functional updates
//!
//! Aether contract:
//! - `Dup` / `Drop` operate only on resolved Core binders.
//! - `Reuse` may target only heap-allocating constructor tags and the reuse
//!   token must not appear free in any field expression.
//! - `DropSpecialized` must use a resolved scrutinee and both branches must
//!   remain valid Aether expressions. The unique branch disposes of the shell
//!   exactly once on every path, through reuse or `FreeShell`; the shared
//!   branch drops its reference after copying the fields it keeps.
//! - `FreeShell` appears only on the unique branch of a `DropSpecialized` on
//!   the same binder, outside any lambda or handler clause.
//!
//! The pass runs as the final Core IR transformation (after ANF normalization).
//! Existing passes (1-7) never see Dup/Drop nodes.

pub mod analysis;
pub mod borrow_infer;
pub mod callee;
pub mod check_fbip;
pub mod display;
pub mod drop_spec;
pub mod explicit_boxing;
pub mod export;
pub mod fbip_analysis;
pub mod free_vars;
pub mod fusion;
pub mod held;
pub mod insert;
pub mod owned_clone;
pub mod owned_values;
pub mod reuse;
pub mod reuse_analysis;
pub mod reuse_spec;
pub mod tail_resumptive;
pub mod verify;
pub mod workers;

use crate::core::{
    CoreAlt, CoreBinder, CoreBinderId, CoreDef, CoreExpr, CoreHandler, CoreLit, CorePat,
    CorePrimOp, CoreProgram, CoreTag, CoreTopLevelItem, CoreType, CoreVarRef,
};
use crate::diagnostics::position::Span;
use crate::shared::{
    opt_bisect,
    pass_times::{self, time},
};
use crate::syntax::{Identifier, interner::Interner, statement::FipAnnotation};

// Aether's builtin-effect classifier was retired as part of Proposal 0161.
// The registry at `crate::syntax::builtin_effects::primop_coarse_effect_label`
// is now the single source of truth. Callers that previously matched on
// `AetherBuiltinEffect::{Io, Time}` now hold the interned label string
// (`"IO"` / `"Time"` / fine-grained) directly.

/// Backend-only Aether lowering product.
///
/// This is not a second semantic IR: it is clean Core plus RC/ownership
/// planning materialized for RC backends and debugging surfaces.
#[derive(Debug, Clone)]
pub struct AetherAlt {
    pub pat: CorePat,
    pub guard: Option<AetherExpr>,
    pub rhs: AetherExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AetherHandler {
    pub operation: Identifier,
    pub params: Vec<CoreBinder>,
    pub param_types: Vec<Option<CoreType>>,
    pub state: Option<CoreBinder>,
    pub state_ty: Option<CoreType>,
    pub resume: CoreBinder,
    pub resume_ty: Option<CoreType>,
    pub body: AetherExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum AetherExpr {
    Var {
        var: CoreVarRef,
        span: Span,
    },
    Lit(CoreLit, Span),
    Lam {
        params: Vec<CoreBinder>,
        param_types: Vec<Option<CoreType>>,
        result_ty: Option<CoreType>,
        body: Box<AetherExpr>,
        span: Span,
    },
    App {
        func: Box<AetherExpr>,
        args: Vec<AetherExpr>,
        span: Span,
    },
    AetherCall {
        func: Box<AetherExpr>,
        args: Vec<AetherExpr>,
        arg_modes: Vec<crate::aether::borrow_infer::BorrowMode>,
        /// Native lowering must retain an owning reference for these
        /// borrowed arguments across the call.  The mask is computed from
        /// Aether provenance/liveness and is deliberately separate from the
        /// callee's borrow mode.
        guarded_borrowed_args: Vec<bool>,
        /// The binders this function holds a reference to right after the
        /// call, once per reference (`held`). A call that suspends turns the
        /// frame into a continuation, which takes these over.
        owned_after: Vec<CoreBinderId>,
        span: Span,
    },
    Let {
        var: CoreBinder,
        rhs: Box<AetherExpr>,
        body: Box<AetherExpr>,
        span: Span,
    },
    LetRec {
        var: CoreBinder,
        rhs: Box<AetherExpr>,
        body: Box<AetherExpr>,
        span: Span,
    },
    LetRecGroup {
        bindings: Vec<(CoreBinder, Box<AetherExpr>)>,
        body: Box<AetherExpr>,
        span: Span,
    },
    Case {
        scrutinee: Box<AetherExpr>,
        alts: Vec<AetherAlt>,
        join_ty: Option<CoreType>,
        span: Span,
    },
    Con {
        tag: CoreTag,
        fields: Vec<AetherExpr>,
        span: Span,
    },
    PrimOp {
        op: CorePrimOp,
        args: Vec<AetherExpr>,
        span: Span,
    },
    MemberAccess {
        object: Box<AetherExpr>,
        member: Identifier,
        span: Span,
    },
    TupleField {
        object: Box<AetherExpr>,
        index: usize,
        span: Span,
    },
    Return {
        value: Box<AetherExpr>,
        span: Span,
    },
    Perform {
        effect: Identifier,
        operation: Identifier,
        args: Vec<AetherExpr>,
        /// As for `AetherCall`: what the continuation of the effect takes over.
        owned_after: Vec<CoreBinderId>,
        span: Span,
    },
    Handle {
        body: Box<AetherExpr>,
        effect: Identifier,
        parameter: Option<Box<AetherExpr>>,
        handlers: Vec<AetherHandler>,
        /// @KI-238: native code's prompt may pass a yield on to an outer
        /// handler, and as for `AetherCall` the frame's continuation takes
        /// these over.
        owned_after: Vec<CoreBinderId>,
        span: Span,
    },
    Dup {
        var: CoreVarRef,
        body: Box<AetherExpr>,
        span: Span,
    },
    Drop {
        var: CoreVarRef,
        body: Box<AetherExpr>,
        span: Span,
    },
    /// Frees `var`'s cell without releasing its fields. Only the unique path
    /// of a `DropSpecialized` on `var` may hold one: there the cell is the
    /// arm's alone and its fields were handed to the arm's binders, so a
    /// plain `Drop` would release them a second time (KI-164).
    FreeShell {
        var: CoreVarRef,
        body: Box<AetherExpr>,
        span: Span,
    },
    Reuse {
        token: CoreVarRef,
        tag: CoreTag,
        fields: Vec<AetherExpr>,
        field_mask: Option<u64>,
        span: Span,
    },
    DropSpecialized {
        scrutinee: CoreVarRef,
        unique_body: Box<AetherExpr>,
        shared_body: Box<AetherExpr>,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub struct AetherDef {
    pub name: Identifier,
    pub binder: CoreBinder,
    pub expr: AetherExpr,
    pub is_dict_def: bool,
    pub borrow_signature: Option<crate::aether::borrow_infer::BorrowSignature>,
    pub result_ty: Option<CoreType>,
    pub is_anonymous: bool,
    pub is_recursive: bool,
    pub fip: Option<FipAnnotation>,
    pub span: Span,
    /// The function this is a consuming copy of (proposal 0200). It has no `CoreDef`,
    /// so module interfaces never see it.
    pub owned_clone_of: Option<CoreBinderId>,
}

#[derive(Debug, Clone)]
pub struct AetherProgram {
    pub core: CoreProgram,
    pub defs: Vec<AetherDef>,
    pub top_level_items: Vec<CoreTopLevelItem>,
    /// The lambdas a debug build's simplifier inlined (proposal 0188 S9c),
    /// for debug information.
    pub inline_sites: Vec<crate::core::InlineSite>,
    /// The functions with a raw Int worker, consuming clones included
    /// (proposal 0209). Empty but for a native build.
    pub workers: workers::WorkerMap,
    /// The functions nothing in which can yield, consuming clones included
    /// (`workers::returning_functions`). Empty but for a native build.
    // @KI-257: inside one, a cell found unique at its match is still unique
    // when its arm reuses it; a yield could resume a continuation twice.
    pub cannot_yield: std::collections::HashSet<CoreBinderId>,
    /// How many trailing Float fields each constructor's cell stores raw
    /// (proposal 0210 S2). Empty but for a native build.
    pub constructor_raw: std::collections::HashMap<crate::syntax::Identifier, u8>,
}

impl AetherProgram {
    pub fn from_core(core: CoreProgram) -> Self {
        let defs = core.defs.iter().cloned().map(AetherDef::from_core).collect();
        let top_level_items = core.top_level_items.clone();
        Self {
            core,
            defs,
            top_level_items,
            inline_sites: Vec::new(),
            workers: Default::default(),
            cannot_yield: Default::default(),
            constructor_raw: Default::default(),
        }
    }

    pub fn as_core(&self) -> &CoreProgram {
        &self.core
    }

    pub fn defs(&self) -> &[AetherDef] {
        &self.defs
    }

    pub fn top_level_items(&self) -> &[CoreTopLevelItem] {
        &self.top_level_items
    }

    pub fn into_core(self) -> CoreProgram {
        self.core
    }

    pub fn new(
        core: CoreProgram,
        defs: Vec<AetherDef>,
        top_level_items: Vec<CoreTopLevelItem>,
    ) -> Self {
        Self {
            core,
            defs,
            top_level_items,
            inline_sites: Vec::new(),
            workers: Default::default(),
            cannot_yield: Default::default(),
            constructor_raw: Default::default(),
        }
    }
}

impl AetherDef {
    pub fn from_core(def: CoreDef) -> Self {
        Self {
            name: def.name,
            binder: def.binder,
            expr: AetherExpr::from_core(def.expr),
            is_dict_def: def.is_dict_def,
            borrow_signature: def.borrow_signature,
            result_ty: def.result_ty,
            is_anonymous: def.is_anonymous,
            is_recursive: def.is_recursive,
            fip: def.fip,
            span: def.span,
            owned_clone_of: None,
        }
    }
}

impl AetherExpr {
    pub fn bound_var(binder: CoreBinder, span: Span) -> Self {
        Self::Var { var: CoreVarRef::resolved(&binder), span }
    }

    pub fn unresolved_var(name: Identifier, span: Span) -> Self {
        Self::Var { var: CoreVarRef::unresolved(name), span }
    }

    pub fn from_core(expr: CoreExpr) -> Self {
        match expr {
            CoreExpr::Var { var, span } => Self::Var { var, span },
            CoreExpr::Lit(lit, span) => Self::Lit(lit, span),
            CoreExpr::Lam { params, param_types, result_ty, body, span } => Self::Lam {
                params,
                param_types,
                result_ty,
                body: Box::new(Self::from_core(*body)),
                span,
            },
            CoreExpr::App { func, args, span } => Self::App {
                func: Box::new(Self::from_core(*func)),
                args: args.into_iter().map(Self::from_core).collect(),
                span,
            },
            CoreExpr::Let { var, rhs, body, span } => Self::Let {
                var,
                rhs: Box::new(Self::from_core(*rhs)),
                body: Box::new(Self::from_core(*body)),
                span,
            },
            CoreExpr::LetRec { var, rhs, body, span } => Self::LetRec {
                var,
                rhs: Box::new(Self::from_core(*rhs)),
                body: Box::new(Self::from_core(*body)),
                span,
            },
            CoreExpr::LetRecGroup { bindings, body, span } => Self::LetRecGroup {
                bindings: bindings
                    .into_iter()
                    .map(|(binder, rhs)| (binder, Box::new(Self::from_core(*rhs))))
                    .collect(),
                body: Box::new(Self::from_core(*body)),
                span,
            },
            CoreExpr::Case { scrutinee, alts, join_ty, span } => Self::Case {
                scrutinee: Box::new(Self::from_core(*scrutinee)),
                alts: alts.into_iter().map(AetherAlt::from_core).collect(),
                join_ty,
                span,
            },
            CoreExpr::Con { tag, fields, span } => {
                Self::Con { tag, fields: fields.into_iter().map(Self::from_core).collect(), span }
            }
            CoreExpr::PrimOp { op, args, span } => {
                Self::PrimOp { op, args: args.into_iter().map(Self::from_core).collect(), span }
            }
            CoreExpr::MemberAccess { object, member, span } => {
                Self::MemberAccess { object: Box::new(Self::from_core(*object)), member, span }
            }
            CoreExpr::TupleField { object, index, span } => {
                Self::TupleField { object: Box::new(Self::from_core(*object)), index, span }
            }
            CoreExpr::TyLam { expr, .. }
            | CoreExpr::TyApp { expr, .. }
            | CoreExpr::Typed { expr, .. } => Self::from_core(*expr),
            CoreExpr::Return { value, span } => {
                Self::Return { value: Box::new(Self::from_core(*value)), span }
            }
            CoreExpr::Perform { effect, operation, args, span } => Self::Perform {
                effect,
                operation,
                args: args.into_iter().map(Self::from_core).collect(),
                owned_after: Vec::new(),
                span,
            },
            CoreExpr::Handle { body, effect, parameter, handlers, span } => Self::Handle {
                body: Box::new(Self::from_core(*body)),
                effect,
                parameter: parameter.map(|p| Box::new(Self::from_core(*p))),
                handlers: handlers.into_iter().map(AetherHandler::from_core).collect(),
                owned_after: Vec::new(),
                span,
            },
        }
    }

    pub fn into_core(self) -> CoreExpr {
        match self {
            Self::Var { var, span } => CoreExpr::Var { var, span },
            Self::Lit(lit, span) => CoreExpr::Lit(lit, span),
            Self::Lam { params, param_types, result_ty, body, span } => CoreExpr::Lam {
                params,
                param_types,
                result_ty,
                body: Box::new(body.into_core()),
                span,
            },
            Self::App { func, args, span } => CoreExpr::App {
                func: Box::new(func.into_core()),
                args: args.into_iter().map(Self::into_core).collect(),
                span,
            },
            Self::Let { var, rhs, body, span } => CoreExpr::Let {
                var,
                rhs: Box::new(rhs.into_core()),
                body: Box::new(body.into_core()),
                span,
            },
            Self::LetRec { var, rhs, body, span } => CoreExpr::LetRec {
                var,
                rhs: Box::new(rhs.into_core()),
                body: Box::new(body.into_core()),
                span,
            },
            Self::LetRecGroup { bindings, body, span } => CoreExpr::LetRecGroup {
                bindings: bindings
                    .into_iter()
                    .map(|(binder, rhs)| (binder, Box::new(rhs.into_core())))
                    .collect(),
                body: Box::new(body.into_core()),
                span,
            },
            Self::Case { scrutinee, alts, join_ty, span } => CoreExpr::Case {
                scrutinee: Box::new(scrutinee.into_core()),
                alts: alts.into_iter().map(AetherAlt::into_core).collect(),
                join_ty,
                span,
            },
            Self::Con { tag, fields, span } => CoreExpr::Con {
                tag,
                fields: fields.into_iter().map(Self::into_core).collect(),
                span,
            },
            Self::PrimOp { op, args, span } => {
                CoreExpr::PrimOp { op, args: args.into_iter().map(Self::into_core).collect(), span }
            }
            Self::MemberAccess { object, member, span } => {
                CoreExpr::MemberAccess { object: Box::new(object.into_core()), member, span }
            }
            Self::TupleField { object, index, span } => {
                CoreExpr::TupleField { object: Box::new(object.into_core()), index, span }
            }
            Self::Return { value, span } => {
                CoreExpr::Return { value: Box::new(value.into_core()), span }
            }
            Self::Perform { effect, operation, args, span, .. } => CoreExpr::Perform {
                effect,
                operation,
                args: args.into_iter().map(Self::into_core).collect(),
                span,
            },
            Self::Handle { body, effect, parameter, handlers, span, .. } => CoreExpr::Handle {
                body: Box::new(body.into_core()),
                effect,
                parameter: parameter.map(|p| Box::new(p.into_core())),
                handlers: handlers.into_iter().map(AetherHandler::into_core).collect(),
                span,
            },
            Self::AetherCall { .. }
            | Self::Dup { .. }
            | Self::Drop { .. }
            | Self::FreeShell { .. }
            | Self::Reuse { .. }
            | Self::DropSpecialized { .. } => {
                panic!("Aether-only expressions cannot be projected back into semantic Core")
            }
        }
    }

    pub fn span(&self) -> Span {
        match self {
            Self::Var { span, .. }
            | Self::Lit(_, span)
            | Self::Lam { span, .. }
            | Self::App { span, .. }
            | Self::AetherCall { span, .. }
            | Self::Let { span, .. }
            | Self::LetRec { span, .. }
            | Self::LetRecGroup { span, .. }
            | Self::Case { span, .. }
            | Self::Con { span, .. }
            | Self::PrimOp { span, .. }
            | Self::MemberAccess { span, .. }
            | Self::TupleField { span, .. }
            | Self::Return { span, .. }
            | Self::Perform { span, .. }
            | Self::Handle { span, .. }
            | Self::Dup { span, .. }
            | Self::Drop { span, .. }
            | Self::FreeShell { span, .. }
            | Self::Reuse { span, .. }
            | Self::DropSpecialized { span, .. } => *span,
        }
    }
}

impl AetherAlt {
    fn from_core(alt: CoreAlt) -> Self {
        Self {
            pat: alt.pat,
            guard: alt.guard.map(AetherExpr::from_core),
            rhs: AetherExpr::from_core(alt.rhs),
            span: alt.span,
        }
    }

    fn into_core(self) -> CoreAlt {
        CoreAlt {
            pat: self.pat,
            guard: self.guard.map(AetherExpr::into_core),
            rhs: self.rhs.into_core(),
            span: self.span,
        }
    }
}

impl AetherHandler {
    fn from_core(handler: CoreHandler) -> Self {
        Self {
            operation: handler.operation,
            params: handler.params,
            param_types: handler.param_types,
            state: handler.state,
            state_ty: handler.state_ty,
            resume: handler.resume,
            resume_ty: handler.resume_ty,
            body: AetherExpr::from_core(handler.body),
            span: handler.span,
        }
    }

    fn into_core(self) -> CoreHandler {
        CoreHandler {
            operation: self.operation,
            params: self.params,
            param_types: self.param_types,
            state: self.state,
            state_ty: self.state_ty,
            resume: self.resume,
            resume_ty: self.resume_ty,
            body: self.body.into_core(),
            span: self.span,
        }
    }
}

/// Look up the coarse effect label (`"IO"`, `"Time"`, `"Panic"`) a builtin
/// function carries, if any. The result routes through the
/// shared builtin-effect registry so Aether stays aligned with the optimizer's
/// Phase 3 classification.
///
/// Returns `None` when the name does not refer to a known builtin primop
/// or the primop has no effect (arithmetic, collection access, etc.).
pub fn builtin_effect_for_name(name: &str) -> Option<&'static str> {
    crate::syntax::builtin_effects::builtin_effect_for_name(name)
}

/// Statistics collected from an Aether-transformed Core IR expression.
#[derive(Debug, Clone, Default)]
pub struct AetherStats {
    pub dups: usize,
    pub drops: usize,
    pub reuses: usize,
    pub drop_specs: usize,
    /// Cells freed without their fields on a unique path (KI-164).
    pub free_shells: usize,
    /// Number of heap constructor allocations (Con nodes with heap tags).
    pub allocs: usize,
    /// Proposal 0162 Phase 3: perform sites (lower to `flux_yield_to`).
    pub performs: usize,
    /// Proposal 0162 Phase 3: handle sites (lower to evv insert + yield prompt).
    pub handles: usize,
    /// Proposal 0162 Phase 3: handler clauses across all `handle`s (shape
    /// of the prompt's dispatch table).
    pub handler_arms: usize,
    /// Borrowed call arguments protected by a native call-site Dup/Drop pair.
    pub guarded_borrowed_args: usize,
}

/// FBIP status auto-detected from Aether stats (Perceus Section 2.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FbipStatus {
    /// Zero unreused allocations — functional but fully in-place on the unique path.
    Fip,
    /// N unreused allocations — functional but partially in-place.
    Fbip(usize),
    /// No constructors in the function — FBIP classification not applicable.
    NotApplicable,
}

impl AetherStats {
    /// Adds `other`'s counts to these.
    pub fn add(&mut self, other: &Self) {
        self.dups += other.dups;
        self.drops += other.drops;
        self.reuses += other.reuses;
        self.drop_specs += other.drop_specs;
        self.free_shells += other.free_shells;
        self.allocs += other.allocs;
        self.performs += other.performs;
        self.handles += other.handles;
        self.handler_arms += other.handler_arms;
        self.guarded_borrowed_args += other.guarded_borrowed_args;
    }

    /// Total constructor sites (both fresh allocations and reused ones).
    pub fn total_constructors(&self) -> usize {
        self.allocs + self.reuses
    }

    /// Auto-detect FBIP status from allocation and reuse counts.
    /// - `fip`: all constructor sites are reused (zero fresh allocations)
    /// - `fbip(N)`: N fresh allocations (not reused)
    /// - `NotApplicable`: no constructor sites at all
    pub fn fbip_status(&self) -> FbipStatus {
        if self.total_constructors() == 0 {
            FbipStatus::NotApplicable
        } else if self.allocs == 0 {
            FbipStatus::Fip
        } else {
            FbipStatus::Fbip(self.allocs)
        }
    }
}

impl std::fmt::Display for AetherStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Dups: {}  Drops: {}  Reuses: {}  DropSpecs: {}  BorrowedCallGuards: {}",
            self.dups, self.drops, self.reuses, self.drop_specs, self.guarded_borrowed_args
        )?;
        match self.fbip_status() {
            FbipStatus::Fip => write!(f, "  FBIP: fip")?,
            FbipStatus::Fbip(n) => write!(f, "  FBIP: fbip({})", n)?,
            FbipStatus::NotApplicable => {}
        }
        if self.free_shells > 0 {
            write!(f, "  FreeShells: {}", self.free_shells)?;
        }
        if self.performs > 0 || self.handles > 0 {
            write!(
                f,
                "  Yields: {}  Handles: {}  HandlerArms: {}",
                self.performs, self.handles, self.handler_arms
            )?;
        }
        Ok(())
    }
}

/// Walk an Aether expression and count Dup/Drop/Reuse nodes.
pub fn collect_stats(expr: &AetherExpr) -> AetherStats {
    let mut stats = AetherStats::default();
    count_nodes(expr, &mut stats);
    stats
}

fn count_nodes(expr: &AetherExpr, stats: &mut AetherStats) {
    match expr {
        AetherExpr::Dup { body, .. } => {
            stats.dups += 1;
            count_nodes(body, stats);
        }
        AetherExpr::Drop { body, .. } => {
            stats.drops += 1;
            count_nodes(body, stats);
        }
        AetherExpr::FreeShell { body, .. } => {
            stats.free_shells += 1;
            count_nodes(body, stats);
        }
        AetherExpr::Reuse { fields, .. } => {
            stats.reuses += 1;
            for f in fields {
                count_nodes(f, stats);
            }
        }
        AetherExpr::Var { .. } | AetherExpr::Lit(_, _) => {}
        AetherExpr::Lam { body, .. } => count_nodes(body, stats),
        AetherExpr::App { func, args, .. } => {
            count_nodes(func, stats);
            for a in args {
                count_nodes(a, stats);
            }
        }
        AetherExpr::AetherCall { func, args, guarded_borrowed_args, .. } => {
            stats.guarded_borrowed_args +=
                guarded_borrowed_args.iter().filter(|guarded| **guarded).count();
            count_nodes(func, stats);
            for a in args {
                count_nodes(a, stats);
            }
        }
        AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
            count_nodes(rhs, stats);
            count_nodes(body, stats);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                count_nodes(rhs, stats);
            }
            count_nodes(body, stats);
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            count_nodes(scrutinee, stats);
            for alt in alts {
                count_nodes(&alt.rhs, stats);
                if let Some(g) = &alt.guard {
                    count_nodes(g, stats);
                }
            }
        }
        AetherExpr::Con { tag, fields, .. } => {
            // Count heap-allocating constructors (not Nil/None which are value types)
            if is_heap_tag(tag) {
                stats.allocs += 1;
            }
            for f in fields {
                count_nodes(f, stats);
            }
        }
        AetherExpr::PrimOp { args, .. } => {
            for a in args {
                count_nodes(a, stats);
            }
        }
        AetherExpr::Return { value, .. } => count_nodes(value, stats),
        AetherExpr::Perform { args, .. } => {
            stats.performs += 1;
            for a in args {
                count_nodes(a, stats);
            }
        }
        AetherExpr::Handle { body, parameter, handlers, .. } => {
            stats.handles += 1;
            stats.handler_arms += handlers.len();
            if let Some(parameter) = parameter {
                count_nodes(parameter, stats);
            }
            count_nodes(body, stats);
            for h in handlers {
                count_nodes(&h.body, stats);
            }
        }
        AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
            count_nodes(object, stats);
        }
        AetherExpr::DropSpecialized { unique_body, shared_body, .. } => {
            stats.drop_specs += 1;
            count_nodes(unique_body, stats);
            count_nodes(shared_body, stats);
        }
    }
}

/// Returns true for constructor tags that allocate on the heap.
/// Nil and None are value types (no heap allocation).
pub(crate) fn is_heap_tag(tag: &CoreTag) -> bool {
    match tag {
        CoreTag::Cons | CoreTag::Some | CoreTag::Left | CoreTag::Right | CoreTag::Named(_) => true,
        CoreTag::Nil | CoreTag::None => false,
    }
}

/// View an expression as a constructor allocation shape for Aether passes.
///
/// Named ADT constructors can still appear as external constructor applications
/// in Core; those require an expected tag from the enclosing pattern to
/// disambiguate them from ordinary external calls.
pub fn constructor_shape_for_tag<'a>(
    expr: &'a CoreExpr,
    expected_tag: Option<&CoreTag>,
) -> Option<(CoreTag, &'a [CoreExpr], Span)> {
    match expr {
        CoreExpr::Con { tag, fields, span } => Some((tag.clone(), fields.as_slice(), *span)),
        CoreExpr::App { func, args, span } => {
            constructor_app_shape_for_tag(func.as_ref(), args, *span, expected_tag)
        }
        _ => None,
    }
}

pub fn constructor_shape_for_tag_aether<'a>(
    expr: &'a AetherExpr,
    expected_tag: Option<&CoreTag>,
) -> Option<(CoreTag, &'a [AetherExpr], Span)> {
    match expr {
        AetherExpr::Con { tag, fields, span } => Some((tag.clone(), fields.as_slice(), *span)),
        AetherExpr::App { func, args, span } => {
            constructor_app_shape_for_tag_aether(func.as_ref(), args, *span, expected_tag)
        }
        AetherExpr::AetherCall { func, args, span, .. } => {
            constructor_app_shape_for_tag_aether(func.as_ref(), args, *span, expected_tag)
        }
        _ => None,
    }
}

/// Consume an expression if it is constructor-shaped.
pub fn into_constructor_shape_for_tag(
    expr: CoreExpr,
    expected_tag: Option<&CoreTag>,
) -> Option<(CoreTag, Vec<CoreExpr>, Span)> {
    match expr {
        CoreExpr::Con { tag, fields, span } => Some((tag, fields, span)),
        CoreExpr::App { func, args, span } => {
            into_constructor_app_shape_for_tag(*func, args, span, expected_tag)
        }
        _ => None,
    }
}

pub fn into_constructor_shape_for_tag_aether(
    expr: AetherExpr,
    expected_tag: Option<&CoreTag>,
) -> Option<(CoreTag, Vec<AetherExpr>, Span)> {
    match expr {
        AetherExpr::Con { tag, fields, span } => Some((tag, fields, span)),
        AetherExpr::App { func, args, span } => {
            into_constructor_app_shape_for_tag_aether(*func, args, span, expected_tag)
        }
        AetherExpr::AetherCall { func, args, span, .. } => {
            into_constructor_app_shape_for_tag_aether(*func, args, span, expected_tag)
        }
        _ => None,
    }
}

fn constructor_app_shape_for_tag<'a>(
    func: &'a CoreExpr,
    args: &'a [CoreExpr],
    span: Span,
    expected_tag: Option<&CoreTag>,
) -> Option<(CoreTag, &'a [CoreExpr], Span)> {
    let CoreExpr::Var { var, .. } = func else {
        return None;
    };
    let tag = core_tag_from_constructor_var(var, expected_tag)?;
    Some((tag, args, span))
}

fn constructor_app_shape_for_tag_aether<'a>(
    func: &'a AetherExpr,
    args: &'a [AetherExpr],
    span: Span,
    expected_tag: Option<&CoreTag>,
) -> Option<(CoreTag, &'a [AetherExpr], Span)> {
    let AetherExpr::Var { var, .. } = func else {
        return None;
    };
    let tag = core_tag_from_constructor_var(var, expected_tag)?;
    Some((tag, args, span))
}

fn into_constructor_app_shape_for_tag(
    func: CoreExpr,
    args: Vec<CoreExpr>,
    span: Span,
    expected_tag: Option<&CoreTag>,
) -> Option<(CoreTag, Vec<CoreExpr>, Span)> {
    let CoreExpr::Var { var, .. } = func else {
        return None;
    };
    let tag = core_tag_from_constructor_var(&var, expected_tag)?;
    Some((tag, args, span))
}

fn into_constructor_app_shape_for_tag_aether(
    func: AetherExpr,
    args: Vec<AetherExpr>,
    span: Span,
    expected_tag: Option<&CoreTag>,
) -> Option<(CoreTag, Vec<AetherExpr>, Span)> {
    let AetherExpr::Var { var, .. } = func else {
        return None;
    };
    let tag = core_tag_from_constructor_var(&var, expected_tag)?;
    Some((tag, args, span))
}

fn core_tag_from_constructor_var(
    var: &CoreVarRef,
    expected_tag: Option<&CoreTag>,
) -> Option<CoreTag> {
    if var.binder.is_some() {
        return None;
    }
    match expected_tag {
        Some(CoreTag::Named(name)) if var.name == *name => Some(CoreTag::Named(*name)),
        _ => None,
    }
}

/// Run the full Aether optimization pipeline on a Core IR expression.
///
/// Pipeline order:
/// 1. Dup/drop insertion (Phase 5) — insert explicit Rc operations
/// 2. Drop specialization (Phase 8) — split into unique/shared paths
/// 3. Dup/drop fusion (Phase 9) — cancel adjacent dup/drop pairs
/// 4. Baseline reuse insertion (Phase 7) — emit legal plain `Reuse` sites
/// 5. Reuse specialization (Phase 7b) — add profitable selective-write masks
///
/// This is the public entry point called from `run_core_passes`.
pub fn run_aether_pass(expr: CoreExpr) -> AetherExpr {
    run_aether_expr(AetherExpr::from_core(expr))
}

/// Run the full Aether pipeline on a backend-only Aether expression.
pub fn run_aether_expr(expr: AetherExpr) -> AetherExpr {
    let expr = checked(
        time("insert_dup_drop", || insert::insert_dup_drop_aether(expr)),
        "insert_dup_drop",
        None,
    );
    let expr =
        checked(time("drop_spec", || drop_spec::specialize_drops_aether(expr)), "drop_spec", None);
    let expr = checked(time("fusion", || fusion::fuse_dup_drop_aether(expr)), "fusion", None);
    let expr = checked(time("reuse", || reuse::insert_reuse_aether(expr)), "reuse", None);
    let expr = checked(
        time("reuse_spec", || reuse_spec::specialize_reuse_aether(expr)),
        "reuse_spec",
        None,
    );
    checked(time("held", || held::annotate_owned_after(expr)), "held", None)
}

thread_local! {
    /// The first Aether pass whose result broke the contract, and how, under
    /// `--verify-each` (0190 §14).
    static PASS_FAILURE: std::cell::RefCell<Option<(&'static str, Vec<verify::AetherError>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Under `--verify-each`, checks `expr` against Aether's contract after `pass`
/// and keeps the first failure. The passes return plain expressions, so the
/// caller that can return an error reports it ([`take_pass_failure`]).
fn checked(
    expr: AetherExpr,
    pass: &'static str,
    signature: Option<&borrow_infer::BorrowSignature>,
) -> AetherExpr {
    if crate::shared::verify_each::is_active() {
        PASS_FAILURE.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none()
                && let Err(mut errors) = verify::verify_def_contract_aether(&expr, signature)
            {
                // `drop_spec` opens a unique path whose cell `reuse` then
                // reuses or frees, so before `reuse` a path that has not
                // disposed of its cell yet is not a broken plan.
                if matches!(pass, "insert_dup_drop" | "drop_spec" | "fusion") {
                    errors.retain(|error| error.kind != verify::AetherErrorKind::ShellNotDisposed);
                }
                if !errors.is_empty() {
                    *slot = Some((pass, errors));
                }
            }
        });
    }
    expr
}

/// The first failure [`checked`] kept since the last call, if any.
pub(crate) fn take_pass_failure() -> Option<(&'static str, Vec<verify::AetherError>)> {
    PASS_FAILURE.with(|slot| slot.borrow_mut().take())
}

/// Run the Aether pipeline with a borrow registry for cross-function
/// optimization. Arguments to borrowed parameters skip planner-level
/// `Rc::clone`; provenance-sensitive native call guards are recorded on each
/// `AetherCall` for the backend to materialize when needed.
pub fn run_aether_pass_with_registry(
    expr: CoreExpr,
    registry: &borrow_infer::BorrowRegistry,
) -> AetherExpr {
    run_aether_expr_with_registry(AetherExpr::from_core(expr), registry)
}

/// Run the Aether pipeline with a borrow registry on a backend-only Aether expression.
pub fn run_aether_expr_with_registry(
    expr: AetherExpr,
    registry: &borrow_infer::BorrowRegistry,
) -> AetherExpr {
    run_aether_def_with_registry(expr, registry, None)
}

/// [`run_aether_expr_with_registry`] for a definition with its borrow
/// signature: the parameters it marks Borrowed are never released.
pub fn run_aether_def_with_registry(
    expr: AetherExpr,
    registry: &borrow_infer::BorrowRegistry,
    signature: Option<&borrow_infer::BorrowSignature>,
) -> AetherExpr {
    let planned = plan_def_until_held(expr, registry, signature);
    checked(time("held", || held::annotate_owned_after(planned)), "held", signature)
}

/// [`run_aether_def_with_registry`] for the consuming clone of `original`: its
/// shared paths walk a shared value with the original (0200 C3). That runs
/// before `held`, which has to see the call it adds.
pub(super) fn run_aether_clone_def(
    expr: AetherExpr,
    registry: &borrow_infer::BorrowRegistry,
    signature: &borrow_infer::BorrowSignature,
    original: &CoreBinder,
) -> AetherExpr {
    let expr = plan_def_until_held(expr, registry, Some(signature));
    let expr = checked(
        time("share_with_original", || {
            owned_clone::share_with_original(expr, original, registry, signature)
        }),
        "share_with_original",
        Some(signature),
    );
    checked(time("held", || held::annotate_owned_after(expr)), "held", Some(signature))
}

fn plan_def_until_held(
    expr: AetherExpr,
    registry: &borrow_infer::BorrowRegistry,
    signature: Option<&borrow_infer::BorrowSignature>,
) -> AetherExpr {
    let borrowed_params = match (&expr, signature) {
        (AetherExpr::Lam { params, .. }, Some(signature)) => params
            .iter()
            .zip(&signature.params)
            .filter(|(_, mode)| **mode == borrow_infer::BorrowMode::Borrowed)
            .map(|(param, _)| param.id)
            .collect(),
        _ => Default::default(),
    };
    let expr = checked(
        time("insert_dup_drop", || {
            insert::insert_dup_drop_for_def(expr, registry, borrowed_params)
        }),
        "insert_dup_drop",
        signature,
    );
    let expr = checked(
        time("drop_spec", || drop_spec::specialize_drops_aether(expr)),
        "drop_spec",
        signature,
    );
    let expr = checked(time("fusion", || fusion::fuse_dup_drop_aether(expr)), "fusion", signature);
    let expr = checked(time("reuse", || reuse::insert_reuse_aether(expr)), "reuse", signature);
    checked(
        time("reuse_spec", || reuse_spec::specialize_reuse_aether(expr)),
        "reuse_spec",
        signature,
    )
}

/// [`lower_core_to_aether_program`] for a native build, which also makes consuming
/// clones (proposal 0200). `clone_names` holds each function's clone name. The VM's
/// values are `Rc`s, so a clone gains nothing there.
///
/// `value_names` holds the names of the wrappers for functions used as values.
///
/// `constructor_raw` is the program-wide table of raw Float fields; without
/// one, the constructors `core` declares are the only ones known.
#[allow(clippy::result_large_err)]
pub fn lower_core_to_native_aether_program(
    core: &CoreProgram,
    interner: Option<&Interner>,
    preloaded_registry: borrow_infer::BorrowRegistry,
    clone_names: &std::collections::HashMap<crate::syntax::Identifier, crate::syntax::Identifier>,
    value_names: &owned_values::WrapperNames,
    workers: Option<&workers::PureImports>,
    constructor_raw: Option<&std::collections::HashMap<crate::syntax::Identifier, u8>>,
) -> Result<(AetherProgram, Vec<crate::diagnostics::Diagnostic>), crate::diagnostics::Diagnostic> {
    let constructor_raw = match (constructor_raw, interner) {
        (Some(table), _) => table.clone(),
        (None, Some(interner)) => {
            crate::core::raw_float_fields_of_items(&core.top_level_items, interner)
        }
        (None, None) => Default::default(),
    };
    lower_with_clone_names(
        core,
        interner,
        preloaded_registry,
        Some((clone_names, value_names)),
        workers,
        constructor_raw,
    )
}

#[allow(clippy::result_large_err)]
pub fn lower_core_to_aether_program(
    core: &CoreProgram,
    interner: Option<&Interner>,
    preloaded_registry: borrow_infer::BorrowRegistry,
) -> Result<(AetherProgram, Vec<crate::diagnostics::Diagnostic>), crate::diagnostics::Diagnostic> {
    lower_with_clone_names(core, interner, preloaded_registry, None, None, Default::default())
}

/// Core with its boxing explicit and what each function borrows inferred: all
/// that the planning of a definition reads.
struct BoxedCore {
    core: CoreProgram,
    borrow_registry: borrow_infer::BorrowRegistry,
    worker_map: workers::WorkerMap,
    cannot_yield: std::collections::HashSet<CoreBinderId>,
}

#[allow(clippy::result_large_err)]
fn box_and_infer_borrows(
    core: &CoreProgram,
    interner: Option<&Interner>,
    preloaded_registry: borrow_infer::BorrowRegistry,
    value_names: Option<&owned_values::WrapperNames>,
    workers: Option<&workers::PureImports>,
    constructor_raw: &std::collections::HashMap<crate::syntax::Identifier, u8>,
) -> Result<BoxedCore, crate::diagnostics::Diagnostic> {
    // A failure kept by an earlier pipeline run that nobody reported must
    // not be blamed on this program.
    let _ = take_pass_failure();
    let mut semantic_core = core.clone();
    // @KI-256: part b. Chosen before boxing, which lowers worker calls from it.
    let worker_map = match (workers, interner) {
        (Some(imports), Some(interner)) => time("choose_workers", || {
            workers::choose(&semantic_core, interner, imports, constructor_raw)
        }),
        _ => workers::WorkerMap::new(),
    };
    let mut cannot_yield = match (workers, interner) {
        (Some(imports), Some(interner)) => time("returning_functions", || {
            workers::returning_functions(&semantic_core, interner, imports)
        }),
        _ => std::collections::HashSet::new(),
    };
    time("explicit_boxing", || {
        explicit_boxing::run(&mut semantic_core, interner, &worker_map, constructor_raw)
    })?;
    let mut borrow_registry = time("borrow_infer", || {
        borrow_infer::infer_borrow_modes_with_preloaded(
            &mut semantic_core,
            interner,
            preloaded_registry,
        )
    });
    workers::own_raw_params(&mut semantic_core, &mut borrow_registry, &worker_map);
    // The VM's values are `Rc`s, which release themselves.
    if let Some(value_names) = value_names {
        let wrappers = time("wrap_borrowing_values", || {
            owned_values::wrap_borrowing_values(
                &mut semantic_core,
                &mut borrow_registry,
                &worker_map,
                value_names,
            )
        });
        for (wrapper, function) in wrappers {
            if cannot_yield.contains(&function) {
                cannot_yield.insert(wrapper);
            }
        }
    }
    Ok(BoxedCore { core: semantic_core, borrow_registry, worker_map, cannot_yield })
}

/// `core` as [`lower_core_to_native_aether_program`] returns it without raw Int
/// workers, but with no definition planned: enough for a module's interface.
#[allow(clippy::result_large_err)]
pub fn core_with_borrow_signatures(
    core: &CoreProgram,
    interner: &Interner,
    preloaded_registry: borrow_infer::BorrowRegistry,
    value_names: &owned_values::WrapperNames,
    constructor_raw: &std::collections::HashMap<crate::syntax::Identifier, u8>,
) -> Result<CoreProgram, crate::diagnostics::Diagnostic> {
    let _timer = pass_times::start("aether passes");
    box_and_infer_borrows(
        core,
        Some(interner),
        preloaded_registry,
        Some(value_names),
        None,
        constructor_raw,
    )
    .map(|boxed| boxed.core)
}

#[allow(clippy::result_large_err)]
fn lower_with_clone_names(
    core: &CoreProgram,
    interner: Option<&Interner>,
    preloaded_registry: borrow_infer::BorrowRegistry,
    native_names: Option<(
        &std::collections::HashMap<crate::syntax::Identifier, crate::syntax::Identifier>,
        &owned_values::WrapperNames,
    )>,
    workers: Option<&workers::PureImports>,
    constructor_raw: std::collections::HashMap<crate::syntax::Identifier, u8>,
) -> Result<(AetherProgram, Vec<crate::diagnostics::Diagnostic>), crate::diagnostics::Diagnostic> {
    let _timer = pass_times::start("aether passes");
    let mut warnings = Vec::new();
    let BoxedCore { core: semantic_core, mut borrow_registry, mut worker_map, mut cannot_yield } =
        box_and_infer_borrows(
            core,
            interner,
            preloaded_registry,
            native_names.map(|(_, value_names)| value_names),
            workers,
            &constructor_raw,
        )?;
    // A raw result boxed into a uniform temporary would be unboxed again
    // and the box never released: a Float's is a heap cell.
    // @KI-346: known before the clones are planned, since a clone's shared
    // path holds its original's result.
    for (binder, abi) in &worker_map {
        if let Some(kind) = abi.raw_result {
            borrow_registry.raw_results.insert(*binder, (abi.raw_params.len(), kind.rep()));
        }
    }
    // Clones first: planning the originals chooses among them.
    let mut clones = match (native_names, interner) {
        (Some((names, _)), Some(interner)) => time("plan_clones", || {
            owned_clone::plan_clones(&semantic_core, interner, names, &mut borrow_registry)
        }),
        _ => Vec::new(),
    };
    // A clone gives what its original gives.
    for clone in &clones {
        if let Some(&result) =
            clone.owned_clone_of.and_then(|of| borrow_registry.raw_results.get(&of))
        {
            borrow_registry.raw_results.insert(clone.binder.id, result);
        }
    }
    if let Some((pass, errors)) = take_pass_failure() {
        return Err(crate::core::passes::aether_contract_error_common(
            "a consuming clone",
            Default::default(),
            pass,
            &errors,
        ));
    }

    let lower = |def: crate::core::CoreDef| {
        // Only a bisected run (0190 §13) names its definitions.
        let bisected = opt_bisect::is_active().then(|| opt_bisect::def_name(def.name, interner));
        if let Some(name) = &bisected {
            opt_bisect::set_def(|| name.clone());
        }
        let expr = run_aether_def_with_registry(
            AetherExpr::from_core(def.expr),
            &borrow_registry,
            def.borrow_signature.as_ref(),
        );
        // `cargo xtask bisect-opt` diffs one definition between two
        // limits.
        if let (Some(interner), Some(name)) = (interner, &bisected)
            && opt_bisect::shows(name)
        {
            eprintln!(
                "opt-bisect-show: aether {name}\n{}\nopt-bisect-show: end",
                display::display_expr_readable(&expr, interner)
            );
        }
        AetherDef {
            name: def.name,
            binder: def.binder,
            expr,
            is_dict_def: def.is_dict_def,
            borrow_signature: def.borrow_signature,
            result_ty: def.result_ty,
            is_anonymous: def.is_anonymous,
            is_recursive: def.is_recursive,
            fip: def.fip,
            span: def.span,
            owned_clone_of: None,
        }
    };
    // Each definition is planned against the same registry, so their order
    // must not matter; `--shuffle-seed` varies it, and each result goes back
    // in its own place (0190 §9).
    let mut lowered: Vec<Option<AetherDef>> = (0..semantic_core.defs.len()).map(|_| None).collect();
    for index in crate::shared::shuffle::visit_order(semantic_core.defs.len(), "aether-lower") {
        let def = lower(semantic_core.defs[index].clone());
        if let Some((pass, errors)) = take_pass_failure() {
            return Err(crate::core::passes::aether_contract_error_aether(
                &def, pass, &errors, interner,
            ));
        }
        lowered[index] = Some(def);
    }
    let mut defs: Vec<AetherDef> = lowered.into_iter().flatten().collect();

    owned_clone::keep_reached(&defs, &mut clones);
    // A clone copies its original's boxed body, raw positions and all.
    for clone in &clones {
        if let Some(abi) = clone.owned_clone_of.and_then(|of| worker_map.get(&of)).cloned() {
            worker_map.insert(clone.binder.id, abi);
        }
    }
    defs.append(&mut clones);

    if let Some(interner) = interner {
        let fbip_result = time("check_fbip", || check_fbip::check_fbip(&semantic_core, interner));
        warnings.extend(fbip_result.warnings);
        if let Some(error) = fbip_result.error {
            return Err(error);
        }
    }

    let top_level_items = semantic_core.top_level_items.clone();
    let clones_that_cannot_yield: Vec<CoreBinderId> = defs
        .iter()
        .filter(|def| def.owned_clone_of.is_some_and(|original| cannot_yield.contains(&original)))
        .map(|def| def.binder.id)
        .collect();
    cannot_yield.extend(clones_that_cannot_yield);
    let mut program = AetherProgram::new(semantic_core, defs, top_level_items);
    program.workers = worker_map;
    program.cannot_yield = cannot_yield;
    program.constructor_raw = constructor_raw;
    Ok((program, warnings))
}
