//! Aether borrow metadata infrastructure.
//!
//! Phase C replaces the old name-only registry with explicit compiler-owned
//! borrow metadata that survives past inference and is available at every
//! Aether call site. Borrow facts come from three sources:
//! - inferred signatures for user-defined Core definitions
//! - explicit Flow/runtime metadata
//! - conservative imported/unknown fallbacks

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::core::{
    CoreBinder, CoreBinderId, CoreDef, CoreExpr, CoreProgram, CoreTopLevelItem, CoreVarRef,
};
use crate::diagnostics::position::Span;
use crate::syntax::Identifier;
use crate::syntax::interner::Interner;

use super::callee::{AetherCalleeClassification, classify_direct_var_ref};

/// How a function parameter is used — does it need ownership or just a reference?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BorrowMode {
    /// Parameter is consumed (stored in ADT, returned, captured by closure).
    Owned,
    /// Parameter is only read (PrimOp operand, Case scrutinee, passed to
    /// another borrowed param). Caller can skip Rc::clone.
    Borrowed,
}

/// Where a borrow signature came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BorrowProvenance {
    Inferred,
    BaseRuntime,
    Imported,
    Unknown,
}

/// Ordered parameter borrow metadata for a callee.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BorrowSignature {
    pub params: Vec<BorrowMode>,
    pub provenance: BorrowProvenance,
}

impl BorrowSignature {
    pub fn new(params: Vec<BorrowMode>, provenance: BorrowProvenance) -> Self {
        Self { params, provenance }
    }

    pub fn all(mode: BorrowMode, arity: usize, provenance: BorrowProvenance) -> Self {
        Self { params: vec![mode; arity], provenance }
    }

    pub fn is_borrowed(&self, param_index: usize) -> bool {
        self.params.get(param_index).cloned() == Some(BorrowMode::Borrowed)
    }
}

/// Stable callee identity for borrow lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BorrowCallee {
    Local(CoreBinderId),
    Global(Identifier),
    BaseRuntime(Identifier),
    Imported(Identifier),
    ImportedMember { module_binding: Identifier, member: Identifier },
    Unknown,
}

/// Registry of borrow signatures available to the Aether pass.
#[derive(Debug, Clone)]
pub struct BorrowRegistry {
    pub by_binder: HashMap<CoreBinderId, BorrowSignature>,
    pub by_name: HashMap<Identifier, BorrowSignature>,
    pub by_member_access: HashMap<(Identifier, Identifier), BorrowSignature>,
    /// The functions of the program's own modules, by module and name.
    own_members: HashMap<(Identifier, Identifier), CoreBinderId>,
    pub unknown_callee_signature: BorrowSignature,
    /// Each function's consuming clone (proposal 0200), for call sites to choose.
    pub owned_clones: HashMap<CoreBinderId, OwnedClone>,
    /// The primop each unbound library function called by name becomes
    /// natively (`CorePrimOp::for_unbound_call`), so Aether knows what such
    /// a call returns.
    pub library_primops: HashMap<Identifier, crate::core::CorePrimOp>,
    /// Each worker that gives a raw result (proposals 0209, 0210), with its
    /// arity, so a temporary that names a full call's result is raw too.
    pub raw_results: HashMap<CoreBinderId, (usize, crate::core::FluxRep)>,
}

/// A consuming copy of a function, and the parameters it owns that the original
/// borrows.
#[derive(Debug, Clone)]
pub struct OwnedClone {
    pub binder: CoreBinder,
    pub positions: std::collections::BTreeSet<usize>,
}

impl Default for BorrowRegistry {
    fn default() -> Self {
        Self {
            by_binder: HashMap::new(),
            by_name: HashMap::new(),
            by_member_access: HashMap::new(),
            own_members: HashMap::new(),
            owned_clones: HashMap::new(),
            library_primops: HashMap::new(),
            raw_results: HashMap::new(),
            unknown_callee_signature: BorrowSignature::new(Vec::new(), BorrowProvenance::Unknown),
        }
    }
}

impl BorrowRegistry {
    /// Registers a clone by binder only. `upsert_user_signature` also writes the name,
    /// and LIR resolves names, so a shared one could swap the two functions.
    pub fn add_owned_clone(
        &mut self,
        original: CoreBinderId,
        clone: OwnedClone,
        signature: BorrowSignature,
    ) {
        self.by_binder.insert(clone.binder.id, signature);
        self.owned_clones.insert(original, clone);
    }

    pub fn remove_owned_clone(&mut self, original: CoreBinderId) {
        if let Some(clone) = self.owned_clones.remove(&original) {
            self.by_binder.remove(&clone.binder.id);
        }
    }

    pub fn lookup_binder(&self, binder: CoreBinderId) -> Option<&BorrowSignature> {
        self.by_binder.get(&binder)
    }

    pub fn lookup_name(&self, name: Identifier) -> Option<&BorrowSignature> {
        self.by_name.get(&name)
    }

    pub fn lookup_member_access(
        &self,
        module_binding: Identifier,
        member: Identifier,
    ) -> Option<&BorrowSignature> {
        self.by_member_access.get(&(module_binding, member))
    }

    pub fn signature_for_callee(&self, callee: BorrowCallee) -> &BorrowSignature {
        match callee {
            BorrowCallee::Local(binder) => {
                self.lookup_binder(binder).unwrap_or(&self.unknown_callee_signature)
            }
            BorrowCallee::Global(name)
            | BorrowCallee::BaseRuntime(name)
            | BorrowCallee::Imported(name) => {
                self.lookup_name(name).unwrap_or(&self.unknown_callee_signature)
            }
            BorrowCallee::ImportedMember { module_binding, member } => self
                .lookup_member_access(module_binding, member)
                .unwrap_or(&self.unknown_callee_signature),
            BorrowCallee::Unknown => &self.unknown_callee_signature,
        }
    }

    pub fn is_borrowed(&self, callee: BorrowCallee, param_index: usize) -> bool {
        self.signature_for_callee(callee).is_borrowed(param_index)
    }

    pub fn resolve_var_ref(&self, var: &CoreVarRef) -> BorrowCallee {
        self.classify_var_ref(var).borrow_callee
    }

    pub fn resolve_member_access_callee(
        &self,
        module_binding: Identifier,
        member: Identifier,
    ) -> BorrowCallee {
        if self.lookup_member_access(module_binding, member).is_some() {
            BorrowCallee::ImportedMember { module_binding, member }
        } else if let Some(binder) = self.own_members.get(&(module_binding, member)) {
            BorrowCallee::Local(*binder)
        } else {
            BorrowCallee::Unknown
        }
    }

    pub fn classify_var_ref(&self, var: &CoreVarRef) -> AetherCalleeClassification {
        classify_direct_var_ref(
            var,
            |binder| self.by_binder.contains_key(&binder),
            |name| self.lookup_name(name).map(|sig| sig.provenance),
        )
    }

    fn insert_named_if_absent(&mut self, name: Identifier, signature: BorrowSignature) {
        self.by_name.entry(name).or_insert(signature);
    }

    pub(super) fn upsert_user_signature(
        &mut self,
        binder: CoreBinder,
        signature: BorrowSignature,
    ) -> bool {
        let binder_changed = self.by_binder.get(&binder.id) != Some(&signature);
        let name_changed = self.by_name.get(&binder.name) != Some(&signature);
        self.by_binder.insert(binder.id, signature.clone());
        self.by_name.insert(binder.name, signature);
        binder_changed || name_changed
    }
}

/// Infer and persist borrow metadata for all Core definitions.
pub fn infer_borrow_modes(
    program: &mut CoreProgram,
    interner: Option<&Interner>,
) -> BorrowRegistry {
    infer_borrow_modes_with_preloaded(program, interner, BorrowRegistry::default())
}

pub fn infer_borrow_modes_with_preloaded(
    program: &mut CoreProgram,
    interner: Option<&Interner>,
    mut registry: BorrowRegistry,
) -> BorrowRegistry {
    register_explicit_named_fallbacks(program, &mut registry, interner);
    registry.own_members = own_members(program);

    for def in &program.defs {
        if let Some((params, _)) = extract_lam(&def.expr) {
            registry.upsert_user_signature(
                def.binder,
                BorrowSignature::all(BorrowMode::Owned, params.len(), BorrowProvenance::Inferred),
            );
        }
    }

    let defs_by_binder: HashMap<CoreBinderId, &CoreDef> =
        program.defs.iter().map(|def| (def.binder.id, def)).collect();
    let recursive_groups = compute_recursive_groups(program);

    const MAX_BORROW_INFERENCE_ROUNDS: usize = 10;
    for _round in 0..MAX_BORROW_INFERENCE_ROUNDS {
        let mut changed_any = false;
        for group in &recursive_groups {
            let group_set: HashSet<_> = group.iter().cloned().collect();
            let constraints =
                infer_group_constraints(group, &defs_by_binder, &registry, &group_set);
            let solved = solve_group_modes(group, &constraints);

            let mut group_changed = false;
            for binder in group {
                let Some(def) = defs_by_binder.get(binder) else {
                    continue;
                };
                let Some((params, _)) = extract_lam(&def.expr) else {
                    continue;
                };
                let params = solved
                    .get(binder)
                    .cloned()
                    .unwrap_or_else(|| vec![BorrowMode::Owned; params.len()]);
                let signature = BorrowSignature::new(params, BorrowProvenance::Inferred);
                if registry.upsert_user_signature(def.binder, signature) {
                    group_changed = true;
                }
            }

            if group_changed {
                changed_any = true;
            }
        }

        if !changed_any {
            break;
        }
    }

    for def in &mut program.defs {
        def.borrow_signature = registry.lookup_binder(def.binder.id).cloned();
    }

    registry
}

/// The functions declared in the modules of `program`, by module and name.
///
/// A module's instance method and its alias at file scope have one name and one
/// place. As for their native symbols, the first definition is the first item's.
// @KI-211: the alias calls the method as a member of its own module.
fn own_members(program: &CoreProgram) -> HashMap<(Identifier, Identifier), CoreBinderId> {
    fn visit(
        items: &[CoreTopLevelItem],
        module: Option<Identifier>,
        defs: &mut HashMap<(Identifier, Span), VecDeque<CoreBinderId>>,
        members: &mut HashMap<(Identifier, Identifier), CoreBinderId>,
    ) {
        for item in items {
            match item {
                CoreTopLevelItem::Module { name, body, .. } => {
                    visit(body, Some(*name), defs, members);
                }
                CoreTopLevelItem::Function { name, span, .. } => {
                    let binder = defs.get_mut(&(*name, *span)).and_then(VecDeque::pop_front);
                    if let (Some(module), Some(binder)) = (module, binder) {
                        members.insert((module, *name), binder);
                    }
                }
                _ => {}
            }
        }
    }
    let mut defs: HashMap<(Identifier, Span), VecDeque<CoreBinderId>> = HashMap::new();
    for def in &program.defs {
        defs.entry((def.name, def.span)).or_default().push_back(def.binder.id);
    }
    let mut members = HashMap::new();
    visit(&program.top_level_items, None, &mut defs, &mut members);
    members
}

fn extract_lam(expr: &CoreExpr) -> Option<(&[CoreBinder], &CoreExpr)> {
    match expr {
        CoreExpr::Lam { params, body, .. } => Some((params, body)),
        _ => None,
    }
}

fn register_explicit_named_fallbacks(
    program: &CoreProgram,
    registry: &mut BorrowRegistry,
    interner: Option<&Interner>,
) {
    let mut unresolved_callees = HashMap::<Identifier, usize>::new();
    for def in &program.defs {
        collect_unresolved_callees(&def.expr, &mut unresolved_callees);
    }

    for (name, arity) in unresolved_callees {
        if let Some(op) = interner.and_then(|interner| {
            crate::core::CorePrimOp::for_unbound_call(interner.resolve(name), arity)
        }) {
            registry.library_primops.insert(name, op);
        }
        if let Some(interner) = interner
            && let Some(borrows) =
                crate::core::CorePrimOp::resolve_borrow_info(interner.resolve(name))
        {
            let modes = borrows
                .into_iter()
                .map(|borrowed| if borrowed { BorrowMode::Borrowed } else { BorrowMode::Owned })
                .collect();
            registry.insert_named_if_absent(
                name,
                BorrowSignature::new(modes, BorrowProvenance::BaseRuntime),
            );
            continue;
        }

        registry.insert_named_if_absent(
            name,
            BorrowSignature::all(BorrowMode::Owned, arity, BorrowProvenance::Imported),
        );
    }

    // Invariant B (Proposal 0151 Phase 5): Register __dict_* dictionary globals
    // as zero-arity Inferred so they don't fall through to Unknown.
    // Dictionaries are MakeTuple values (not callees), but registering them
    // prevents the Unknown classification when their Var appears in Core IR.
    if let Some(interner) = interner {
        for def in &program.defs {
            if let Some(name_str) = interner.try_resolve(def.name)
                && name_str.starts_with("__dict_")
            {
                registry.insert_named_if_absent(
                    def.name,
                    BorrowSignature::new(Vec::new(), BorrowProvenance::Inferred),
                );
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ParamConstraint {
    force_owned: bool,
    deps: Vec<(CoreBinderId, usize)>,
}

fn compute_recursive_groups(program: &CoreProgram) -> Vec<Vec<CoreBinderId>> {
    let def_ids: HashSet<_> = program.defs.iter().map(|def| def.binder.id).collect();
    let adjacency: HashMap<CoreBinderId, HashSet<CoreBinderId>> = program
        .defs
        .iter()
        .map(|def| {
            let mut callees = HashSet::new();
            collect_local_callees(&def.expr, &def_ids, &mut callees);
            (def.binder.id, callees)
        })
        .collect();

    let nodes: Vec<CoreBinderId> = program.defs.iter().map(|def| def.binder.id).collect();
    crate::shared::scc::strongly_connected_components(&nodes, |id| {
        adjacency.get(&id).into_iter().flatten().copied().collect::<Vec<_>>()
    })
}

fn collect_local_callees(
    expr: &CoreExpr,
    def_ids: &HashSet<CoreBinderId>,
    out: &mut HashSet<CoreBinderId>,
) {
    match expr {
        CoreExpr::Var { .. } | CoreExpr::Lit(_, _) => {}
        CoreExpr::Lam { body, .. } => collect_local_callees(body, def_ids, out),
        CoreExpr::App { func, args, .. } => {
            if let CoreExpr::Var { var, .. } = func.as_ref()
                && let Some(binder) = var.binder
                && def_ids.contains(&binder)
            {
                out.insert(binder);
            }
            collect_local_callees(func, def_ids, out);
            for arg in args {
                collect_local_callees(arg, def_ids, out);
            }
        }
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
            collect_local_callees(rhs, def_ids, out);
            collect_local_callees(body, def_ids, out);
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                collect_local_callees(rhs, def_ids, out);
            }
            collect_local_callees(body, def_ids, out);
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            collect_local_callees(scrutinee, def_ids, out);
            for alt in alts {
                if let Some(guard) = &alt.guard {
                    collect_local_callees(guard, def_ids, out);
                }
                collect_local_callees(&alt.rhs, def_ids, out);
            }
        }
        CoreExpr::Con { fields, .. } | CoreExpr::PrimOp { args: fields, .. } => {
            for field in fields {
                collect_local_callees(field, def_ids, out);
            }
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => collect_local_callees(value, def_ids, out),
        CoreExpr::Perform { args, .. } => {
            for arg in args {
                collect_local_callees(arg, def_ids, out);
            }
        }
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                collect_local_callees(parameter, def_ids, out);
            }
            collect_local_callees(body, def_ids, out);
            for handler in handlers {
                collect_local_callees(&handler.body, def_ids, out);
            }
        }
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            collect_local_callees(object, def_ids, out)
        }
    }
}

fn infer_group_constraints(
    group: &[CoreBinderId],
    defs_by_binder: &HashMap<CoreBinderId, &CoreDef>,
    registry: &BorrowRegistry,
    group_set: &HashSet<CoreBinderId>,
) -> HashMap<(CoreBinderId, usize), ParamConstraint> {
    let mut constraints = HashMap::new();

    for binder in group {
        let Some(def) = defs_by_binder.get(binder) else {
            continue;
        };
        let Some((params, body)) = extract_lam(&def.expr) else {
            continue;
        };
        for (param_index, param) in params.iter().enumerate() {
            let mut constraint = ParamConstraint::default();
            collect_param_constraints(param.id, body, registry, group_set, &mut constraint);
            constraints.insert((*binder, param_index), constraint);
        }
    }

    for binder in group {
        let Some((params, body)) =
            defs_by_binder.get(binder).and_then(|def| extract_lam(&def.expr))
        else {
            continue;
        };
        let caller = TailCaller { binder: *binder, params, defs_by_binder, registry, group_set };
        caller.collect(body, &mut TailScope::default(), &mut constraints);
    }

    constraints
}

/// A function of the group whose tail calls to the group are being read.
///
/// A tail call that lends a value its caller owns leaves the caller holding
/// it across a call it never comes back from, so the value is released only
/// if the call stops being a tail call. As in Lean's borrow inference, a
/// parameter a recursive tail call passes an owned value to is owned
/// instead: the call gives the value away and stays a jump. A fresh value
/// makes it owned, and a parameter of the caller makes it owned when that
/// parameter is. A pattern variable is a view of what it was matched out of,
/// which holds it until released, so it counts as that value does: a field of
/// a borrowed parameter changes nothing, and a field of an owned one makes the
/// target owned (KI-163).
struct TailCaller<'a> {
    binder: CoreBinderId,
    params: &'a [CoreBinder],
    defs_by_binder: &'a HashMap<CoreBinderId, &'a CoreDef>,
    registry: &'a BorrowRegistry,
    group_set: &'a HashSet<CoreBinderId>,
}

/// What holds a pattern variable, at the tail call that passes it on.
#[derive(Clone, Copy)]
enum HeldBy {
    /// The caller's parameter at this position.
    Param(usize),
    /// A value the caller made, and so has to release.
    Fresh,
}

/// What a tail call's reading has in scope.
#[derive(Default)]
struct TailScope {
    /// The `let`s whose value is fresh.
    fresh: HashSet<CoreBinderId>,
    /// The pattern variables, and what holds each.
    views: HashMap<CoreBinderId, HeldBy>,
}

impl TailCaller<'_> {
    /// Reads the tail calls of `expr`, an expression in tail position.
    fn collect(
        &self,
        expr: &CoreExpr,
        scope: &mut TailScope,
        constraints: &mut HashMap<(CoreBinderId, usize), ParamConstraint>,
    ) {
        match expr {
            CoreExpr::Let { var, rhs, body, .. } => {
                let inserted = makes_fresh_value(rhs, self.registry) && scope.fresh.insert(var.id);
                self.collect(body, scope, constraints);
                if inserted {
                    scope.fresh.remove(&var.id);
                }
            }
            CoreExpr::LetRec { body, .. } | CoreExpr::LetRecGroup { body, .. } => {
                self.collect(body, scope, constraints);
            }
            CoreExpr::Case { scrutinee, alts, .. } => {
                let held_by = self.held_by(scrutinee, scope);
                for alt in alts {
                    let mut bound = Vec::new();
                    pattern_variables(&alt.pat, &mut bound);
                    if let Some(held_by) = held_by {
                        for id in &bound {
                            scope.views.insert(*id, held_by);
                        }
                    }
                    self.collect(&alt.rhs, scope, constraints);
                    for id in &bound {
                        scope.views.remove(id);
                    }
                }
            }
            CoreExpr::Return { value, .. } => self.collect(value, scope, constraints),
            CoreExpr::App { func, args, .. } => {
                let CoreExpr::Var { var, .. } = func.as_ref() else {
                    return;
                };
                let Some(callee) = var.binder.filter(|id| self.group_set.contains(id)) else {
                    return;
                };
                let Some((callee_params, _)) =
                    self.defs_by_binder.get(&callee).and_then(|def| extract_lam(&def.expr))
                else {
                    return;
                };
                for (index, (arg, param)) in args.iter().zip(callee_params).enumerate() {
                    if !param.rep().needs_rc() {
                        continue;
                    }
                    let Some(constraint) = constraints.get_mut(&(callee, index)) else {
                        continue;
                    };
                    match self.held_by(arg, scope) {
                        Some(HeldBy::Param(position)) => {
                            constraint.deps.push((self.binder, position));
                        }
                        Some(HeldBy::Fresh) => constraint.force_owned = true,
                        None => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// What holds the value of `expr`, if the caller's tail call has to answer
    /// for it. A parameter holds itself.
    fn held_by(&self, expr: &CoreExpr, scope: &TailScope) -> Option<HeldBy> {
        if let CoreExpr::Var { var, .. } = expr
            && let Some(id) = var.binder
        {
            if let Some(position) = self.params.iter().position(|p| p.id == id) {
                return Some(HeldBy::Param(position));
            }
            if scope.fresh.contains(&id) {
                return Some(HeldBy::Fresh);
            }
            return scope.views.get(&id).copied();
        }
        makes_fresh_value(expr, self.registry).then_some(HeldBy::Fresh)
    }
}

fn pattern_variables(pat: &crate::core::CorePat, out: &mut Vec<CoreBinderId>) {
    use crate::core::CorePat;
    match pat {
        CorePat::Var(binder) => out.push(binder.id),
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            for field in fields {
                pattern_variables(field, out);
            }
        }
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
    }
}

/// Whether evaluating `expr` makes a value with a reference of its own: a
/// constructor, a closure, a collection literal, an Int box, or what a Flux
/// function or a closure returns: a closure's body is Flux, and returns an
/// owned value even when it ends in a runtime call. A runtime function called
/// by name can return a view of an argument.
/// A `let` chain gives what its tail gives, as when explicit boxing binds a
/// call's boxed arguments around the call.
fn makes_fresh_value(expr: &CoreExpr, registry: &BorrowRegistry) -> bool {
    match expr {
        CoreExpr::Let { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::LetRecGroup { body, .. } => makes_fresh_value(body, registry),
        CoreExpr::Con { .. } | CoreExpr::Lam { .. } => true,
        CoreExpr::PrimOp { op, .. } => matches!(
            op,
            crate::core::CorePrimOp::MakeList
                | crate::core::CorePrimOp::MakeArray
                | crate::core::CorePrimOp::MakeTuple
                | crate::core::CorePrimOp::MakeHash
                | crate::core::CorePrimOp::Interpolate
                | crate::core::CorePrimOp::BoxInt
                | crate::core::CorePrimOp::BoxFloat
        ),
        // @KI-234: a closure's result is the caller's too, as RC insertion
        // already plans it (`calls_flux`, `insert.rs`), so a stream pulled by
        // `sum(a, f())` gives each cell away and the call stays a jump.
        CoreExpr::App { func, .. } => match func.as_ref() {
            CoreExpr::Var { var, .. } => match registry.resolve_var_ref(var) {
                BorrowCallee::BaseRuntime(_) => false,
                BorrowCallee::Unknown => var.binder.is_some(),
                _ => true,
            },
            CoreExpr::MemberAccess { object, member, .. } => match object.as_ref() {
                CoreExpr::Var { var, .. } => !matches!(
                    registry.resolve_member_access_callee(var.name, *member),
                    BorrowCallee::BaseRuntime(_) | BorrowCallee::Unknown
                ),
                _ => false,
            },
            _ => true,
        },
        _ => false,
    }
}

fn solve_group_modes(
    group: &[CoreBinderId],
    constraints: &HashMap<(CoreBinderId, usize), ParamConstraint>,
) -> HashMap<CoreBinderId, Vec<BorrowMode>> {
    let mut solved = HashMap::<CoreBinderId, Vec<BorrowMode>>::new();
    for binder in group {
        let mut arity = 0usize;
        while constraints.contains_key(&(*binder, arity)) {
            arity += 1;
        }
        solved.insert(*binder, vec![BorrowMode::Borrowed; arity]);
    }

    loop {
        let mut changed = false;
        for binder in group {
            let Some(current_modes) = solved.get(binder).cloned() else {
                continue;
            };
            let mut next_modes = current_modes.clone();
            for (param_index, mode) in next_modes.iter_mut().enumerate() {
                let Some(constraint) = constraints.get(&(*binder, param_index)) else {
                    continue;
                };
                let next = if constraint.force_owned
                    || constraint.deps.iter().any(|(callee, arg_index)| {
                        solved
                            .get(callee)
                            .and_then(|callee_modes| callee_modes.get(*arg_index))
                            .cloned()
                            .unwrap_or(BorrowMode::Owned)
                            == BorrowMode::Owned
                    }) {
                    BorrowMode::Owned
                } else {
                    BorrowMode::Borrowed
                };
                if *mode != next {
                    *mode = next;
                    changed = true;
                }
            }
            solved.insert(*binder, next_modes);
        }
        if !changed {
            break;
        }
    }

    solved
}

fn collect_param_constraints(
    target: CoreBinderId,
    expr: &CoreExpr,
    registry: &BorrowRegistry,
    group_set: &HashSet<CoreBinderId>,
    constraint: &mut ParamConstraint,
) {
    if constraint.force_owned {
        return;
    }

    match expr {
        CoreExpr::Var { var, .. } => {
            if var.binder == Some(target) {
                constraint.force_owned = true;
            }
        }
        CoreExpr::Lit(_, _) => {}
        CoreExpr::PrimOp { op, args, .. } => {
            // An argument the primop keeps is handed over by the planner
            // (`insert.rs`), so a parameter given there is owned.
            for (index, arg) in args.iter().enumerate() {
                if op.takes_arg(index) {
                    collect_param_constraints(target, arg, registry, group_set, constraint);
                } else {
                    collect_param_constraints_skip_direct(
                        target, arg, registry, group_set, constraint,
                    );
                }
            }
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            // A parameter matched by an arm that rebuilds its shape may be
            // reused in place, which releases it: it is owned. (Over-
            // approximating: whether the reuse happens is decided later.)
            if matches!(scrutinee.as_ref(), CoreExpr::Var { var, .. } if var.binder == Some(target))
                && alts.iter().any(|alt| match &alt.pat {
                    crate::core::CorePat::Con { tag, .. } => rebuilds_shape(&alt.rhs, tag),
                    _ => false,
                })
            {
                constraint.force_owned = true;
                return;
            }
            collect_param_constraints_skip_direct(
                target, scrutinee, registry, group_set, constraint,
            );
            for alt in alts {
                if !pat_binds(target, &alt.pat) {
                    if let Some(guard) = &alt.guard {
                        collect_param_constraints(target, guard, registry, group_set, constraint);
                    }
                    collect_param_constraints(target, &alt.rhs, registry, group_set, constraint);
                }
            }
        }
        CoreExpr::App { func, args, .. } => {
            collect_call_param_constraints(
                target, func, args, None, registry, group_set, constraint,
            );
        }
        CoreExpr::Con { fields, .. } | CoreExpr::Perform { args: fields, .. } => {
            for field in fields {
                collect_param_constraints(target, field, registry, group_set, constraint);
            }
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => {
            collect_param_constraints(target, value, registry, group_set, constraint);
        }
        CoreExpr::Lam { params, body, .. } => {
            if !params.iter().any(|p| p.id == target)
                && super::analysis::owned_use_count_with_registry(target, body, registry) > 0
            {
                constraint.force_owned = true;
            }
        }
        CoreExpr::Let { var, rhs, body, .. } => {
            collect_param_constraints(target, rhs, registry, group_set, constraint);
            if var.id != target {
                collect_param_constraints(target, body, registry, group_set, constraint);
            }
        }
        CoreExpr::LetRec { var, rhs, body, .. } => {
            if var.id != target {
                collect_param_constraints(target, rhs, registry, group_set, constraint);
                collect_param_constraints(target, body, registry, group_set, constraint);
            }
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            if !bindings.iter().any(|(b, _)| b.id == target) {
                for (_, rhs) in bindings {
                    collect_param_constraints(target, rhs, registry, group_set, constraint);
                }
                collect_param_constraints(target, body, registry, group_set, constraint);
            }
        }
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                collect_param_constraints(target, parameter, registry, group_set, constraint);
            }
            collect_param_constraints(target, body, registry, group_set, constraint);
            for handler in handlers {
                if handler.resume.id == target
                    || handler.params.iter().any(|p| p.id == target)
                    || handler.state.as_ref().is_some_and(|s| s.id == target)
                {
                    continue;
                }
                collect_param_constraints(target, &handler.body, registry, group_set, constraint);
            }
        }
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            collect_param_constraints(target, object, registry, group_set, constraint);
        }
    }
}

fn collect_call_param_constraints(
    target: CoreBinderId,
    func: &CoreExpr,
    args: &[CoreExpr],
    explicit_modes: Option<&[BorrowMode]>,
    registry: &BorrowRegistry,
    group_set: &HashSet<CoreBinderId>,
    constraint: &mut ParamConstraint,
) {
    collect_param_constraints_skip_direct(target, func, registry, group_set, constraint);

    let local_callee = match func {
        CoreExpr::Var { var, .. } => var.binder.filter(|binder| group_set.contains(binder)),
        _ => None,
    };

    for (index, arg) in args.iter().enumerate() {
        if let Some(callee) = local_callee
            && matches!(arg, CoreExpr::Var { var, .. } if var.binder == Some(target))
        {
            constraint.deps.push((callee, index));
            continue;
        }

        let borrowed = if let Some(modes) = explicit_modes {
            modes.get(index).cloned() == Some(BorrowMode::Borrowed)
        } else if let CoreExpr::Var { var: callee_var, .. } = func {
            registry.is_borrowed(registry.resolve_var_ref(callee_var), index)
        } else if let CoreExpr::MemberAccess { object, member, .. } = func {
            if let CoreExpr::Var { var, .. } = object.as_ref() {
                registry
                    .is_borrowed(registry.resolve_member_access_callee(var.name, *member), index)
            } else {
                false
            }
        } else {
            false
        };

        if borrowed {
            collect_param_constraints_skip_direct(target, arg, registry, group_set, constraint);
        } else {
            collect_param_constraints(target, arg, registry, group_set, constraint);
        }
    }
}

fn collect_param_constraints_skip_direct(
    target: CoreBinderId,
    expr: &CoreExpr,
    registry: &BorrowRegistry,
    group_set: &HashSet<CoreBinderId>,
    constraint: &mut ParamConstraint,
) {
    if matches!(expr, CoreExpr::Var { var, .. } if var.binder == Some(target)) {
        return;
    }
    collect_param_constraints(target, expr, registry, group_set, constraint);
}

/// Whether `expr` builds a constructor of `tag`'s shape along its spine:
/// through `let` bodies and case arms, where the reuse pass looks for one.
fn rebuilds_shape(expr: &CoreExpr, tag: &crate::core::CoreTag) -> bool {
    use crate::core::CoreTag;
    if let Some((built, _, _)) = super::constructor_shape_for_tag(expr, Some(tag)) {
        return match (tag, &built) {
            (CoreTag::Named(a), CoreTag::Named(b)) => a == b,
            (CoreTag::Cons, CoreTag::Cons)
            | (CoreTag::Some, CoreTag::Some)
            | (CoreTag::Left, CoreTag::Left)
            | (CoreTag::Right, CoreTag::Right) => true,
            _ => false,
        };
    }
    match expr {
        CoreExpr::Let { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::LetRecGroup { body, .. } => rebuilds_shape(body, tag),
        CoreExpr::Case { alts, .. } => alts.iter().any(|alt| rebuilds_shape(&alt.rhs, tag)),
        _ => false,
    }
}

fn pat_binds(var: CoreBinderId, pat: &crate::core::CorePat) -> bool {
    match pat {
        crate::core::CorePat::Var(binder) => binder.id == var,
        crate::core::CorePat::Con { fields, .. } | crate::core::CorePat::Tuple(fields) => {
            fields.iter().any(|field| pat_binds(var, field))
        }
        crate::core::CorePat::Lit(_)
        | crate::core::CorePat::Wildcard
        | crate::core::CorePat::EmptyList => false,
    }
}

fn collect_unresolved_callees(expr: &CoreExpr, unresolved: &mut HashMap<Identifier, usize>) {
    match expr {
        CoreExpr::Var { .. } | CoreExpr::Lit(_, _) => {}
        CoreExpr::Lam { body, .. } => collect_unresolved_callees(body, unresolved),
        CoreExpr::App { func, args, .. } => {
            if let CoreExpr::Var { var, .. } = func.as_ref()
                && var.binder.is_none()
            {
                unresolved
                    .entry(var.name)
                    .and_modify(|arity| *arity = (*arity).max(args.len()))
                    .or_insert(args.len());
            }
            collect_unresolved_callees(func, unresolved);
            for arg in args {
                collect_unresolved_callees(arg, unresolved);
            }
        }
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
            collect_unresolved_callees(rhs, unresolved);
            collect_unresolved_callees(body, unresolved);
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                collect_unresolved_callees(rhs, unresolved);
            }
            collect_unresolved_callees(body, unresolved);
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            collect_unresolved_callees(scrutinee, unresolved);
            for alt in alts {
                if let Some(guard) = &alt.guard {
                    collect_unresolved_callees(guard, unresolved);
                }
                collect_unresolved_callees(&alt.rhs, unresolved);
            }
        }
        CoreExpr::Con { fields, .. } | CoreExpr::PrimOp { args: fields, .. } => {
            for field in fields {
                collect_unresolved_callees(field, unresolved);
            }
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => collect_unresolved_callees(value, unresolved),
        CoreExpr::Perform { args, .. } => {
            for arg in args {
                collect_unresolved_callees(arg, unresolved);
            }
        }
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                collect_unresolved_callees(parameter, unresolved);
            }
            collect_unresolved_callees(body, unresolved);
            for handler in handlers {
                collect_unresolved_callees(&handler.body, unresolved);
            }
        }
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            collect_unresolved_callees(object, unresolved)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BorrowCallee, BorrowMode, BorrowProvenance, BorrowRegistry, BorrowSignature,
        infer_borrow_modes, infer_borrow_modes_with_preloaded,
    };
    use crate::core::{CoreBinder, CoreBinderId, CoreDef, CoreExpr, CoreProgram, CoreVarRef};
    use crate::diagnostics::position::Span;
    use crate::syntax::interner::Interner;
    use std::borrow::Borrow;

    fn span() -> Span {
        Span::default()
    }

    fn binder(id: u32, name: crate::syntax::Identifier) -> CoreBinder {
        CoreBinder::new(CoreBinderId(id), name)
    }

    fn var_ref<B: Borrow<CoreBinder>>(binder: B) -> CoreExpr {
        CoreExpr::Var { var: CoreVarRef::resolved(binder.borrow()), span: span() }
    }

    fn ext_var(name: crate::syntax::Identifier) -> CoreExpr {
        CoreExpr::Var { var: CoreVarRef::unresolved(name), span: span() }
    }

    fn def(
        binder: CoreBinder,
        params: Vec<CoreBinder>,
        body: CoreExpr,
        is_recursive: bool,
    ) -> CoreDef {
        CoreDef::new(binder, CoreExpr::lambda(params, body, span()), is_recursive, span())
    }

    #[test]
    fn direct_local_call_uses_inferred_borrow_signature() {
        let mut interner = Interner::new();
        let read_name = interner.intern("read");
        let main_name = interner.intern("main");
        let read_binder = binder(1, read_name);
        let main_binder = binder(2, main_name);
        let x = binder(3, interner.intern("x"));
        let xs = binder(4, interner.intern("xs"));

        let read_def = def(
            read_binder,
            vec![x],
            CoreExpr::Case {
                scrutinee: Box::new(var_ref(x)),
                alts: Vec::new(),
                join_ty: None,
                span: span(),
            },
            false,
        );
        let main_def = def(
            main_binder,
            vec![xs],
            CoreExpr::App {
                func: Box::new(var_ref(read_binder)),
                args: vec![var_ref(xs)],
                span: span(),
            },
            false,
        );

        let mut program = CoreProgram::new(vec![read_def, main_def], Vec::new());

        let registry = infer_borrow_modes(&mut program, Some(&interner));
        let sig = registry.lookup_binder(read_binder.id).expect("read signature should exist");
        assert_eq!(sig.params, vec![BorrowMode::Borrowed]);
        assert_eq!(program.defs[0].borrow_signature.as_ref(), Some(sig));
    }

    #[test]
    fn recursive_defs_converge_to_deterministic_signature() {
        let mut interner = Interner::new();
        let loop_name = interner.intern("loop");
        let loop_binder = binder(1, loop_name);
        let xs = binder(2, interner.intern("xs"));

        let loop_def = def(
            loop_binder,
            vec![xs],
            CoreExpr::App {
                func: Box::new(var_ref(loop_binder)),
                args: vec![var_ref(xs)],
                span: span(),
            },
            true,
        );

        let mut program = CoreProgram::new(vec![loop_def], Vec::new());
        let registry = infer_borrow_modes(&mut program, Some(&interner));
        assert_eq!(
            registry.lookup_binder(loop_binder.id).expect("loop signature").params,
            vec![BorrowMode::Borrowed]
        );
    }

    #[test]
    fn self_recursive_borrowed_parameter_stays_borrowed() {
        let mut interner = Interner::new();
        let loop_name = interner.intern("loop");
        let loop_binder = binder(1, loop_name);
        let xs = binder(2, interner.intern("xs"));
        let n = binder(3, interner.intern("n"));
        let len = interner.intern("len");

        let loop_def = def(
            loop_binder,
            vec![xs, n],
            CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::PrimOp {
                    op: crate::core::CorePrimOp::Eq,
                    args: vec![var_ref(n), CoreExpr::Lit(crate::core::CoreLit::Int(0), span())],
                    span: span(),
                }),
                alts: vec![
                    crate::core::CoreAlt {
                        pat: crate::core::CorePat::Lit(crate::core::CoreLit::Bool(true)),
                        guard: None,
                        rhs: CoreExpr::App {
                            func: Box::new(ext_var(len)),
                            args: vec![var_ref(xs)],
                            span: span(),
                        },
                        span: span(),
                    },
                    crate::core::CoreAlt {
                        pat: crate::core::CorePat::Wildcard,
                        guard: None,
                        rhs: CoreExpr::App {
                            func: Box::new(var_ref(loop_binder)),
                            args: vec![
                                var_ref(xs),
                                CoreExpr::PrimOp {
                                    op: crate::core::CorePrimOp::Sub,
                                    args: vec![
                                        var_ref(n),
                                        CoreExpr::Lit(crate::core::CoreLit::Int(1), span()),
                                    ],
                                    span: span(),
                                },
                            ],
                            span: span(),
                        },
                        span: span(),
                    },
                ],
                join_ty: None,
                span: span(),
            },
            true,
        );

        let mut program = CoreProgram::new(vec![loop_def], Vec::new());
        let registry = infer_borrow_modes(&mut program, Some(&interner));
        assert_eq!(
            registry.lookup_binder(loop_binder.id).expect("loop signature").params,
            vec![BorrowMode::Borrowed, BorrowMode::Borrowed]
        );
    }

    #[test]
    fn self_recursive_higher_order_forwarding_parameter_stays_borrowed() {
        let mut interner = Interner::new();
        let loop_binder = binder(1, interner.intern("loop"));
        let f = binder(2, interner.intern("f"));
        let n = binder(3, interner.intern("n"));

        let loop_def = def(
            loop_binder,
            vec![f, n],
            CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::PrimOp {
                    op: crate::core::CorePrimOp::Eq,
                    args: vec![var_ref(n), CoreExpr::Lit(crate::core::CoreLit::Int(0), span())],
                    span: span(),
                }),
                alts: vec![
                    crate::core::CoreAlt {
                        pat: crate::core::CorePat::Lit(crate::core::CoreLit::Bool(true)),
                        guard: None,
                        rhs: CoreExpr::Lit(crate::core::CoreLit::Int(0), span()),
                        span: span(),
                    },
                    crate::core::CoreAlt {
                        pat: crate::core::CorePat::Wildcard,
                        guard: None,
                        rhs: CoreExpr::App {
                            func: Box::new(var_ref(loop_binder)),
                            args: vec![
                                var_ref(f),
                                CoreExpr::PrimOp {
                                    op: crate::core::CorePrimOp::Sub,
                                    args: vec![
                                        var_ref(n),
                                        CoreExpr::Lit(crate::core::CoreLit::Int(1), span()),
                                    ],
                                    span: span(),
                                },
                            ],
                            span: span(),
                        },
                        span: span(),
                    },
                ],
                join_ty: None,
                span: span(),
            },
            true,
        );

        let mut program = CoreProgram::new(vec![loop_def], Vec::new());
        let registry = infer_borrow_modes(&mut program, Some(&interner));
        assert_eq!(
            registry.lookup_binder(loop_binder.id).expect("loop signature").params,
            vec![BorrowMode::Borrowed, BorrowMode::Borrowed]
        );
    }

    #[test]
    fn mutually_recursive_borrowed_parameter_converges() {
        let mut interner = Interner::new();
        let even_binder = binder(1, interner.intern("even"));
        let odd_binder = binder(2, interner.intern("odd"));
        let xs_even = binder(3, interner.intern("xs"));
        let n_even = binder(4, interner.intern("n"));
        let xs_odd = binder(5, interner.intern("ys"));
        let n_odd = binder(6, interner.intern("m"));
        let len = interner.intern("len");

        let even_def = def(
            even_binder,
            vec![xs_even, n_even],
            CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::PrimOp {
                    op: crate::core::CorePrimOp::Eq,
                    args: vec![
                        var_ref(n_even),
                        CoreExpr::Lit(crate::core::CoreLit::Int(0), span()),
                    ],
                    span: span(),
                }),
                alts: vec![
                    crate::core::CoreAlt {
                        pat: crate::core::CorePat::Lit(crate::core::CoreLit::Bool(true)),
                        guard: None,
                        rhs: CoreExpr::App {
                            func: Box::new(ext_var(len)),
                            args: vec![var_ref(xs_even)],
                            span: span(),
                        },
                        span: span(),
                    },
                    crate::core::CoreAlt {
                        pat: crate::core::CorePat::Wildcard,
                        guard: None,
                        rhs: CoreExpr::App {
                            func: Box::new(var_ref(odd_binder)),
                            args: vec![
                                var_ref(xs_even),
                                CoreExpr::PrimOp {
                                    op: crate::core::CorePrimOp::Sub,
                                    args: vec![
                                        var_ref(n_even),
                                        CoreExpr::Lit(crate::core::CoreLit::Int(1), span()),
                                    ],
                                    span: span(),
                                },
                            ],
                            span: span(),
                        },
                        span: span(),
                    },
                ],
                join_ty: None,
                span: span(),
            },
            true,
        );

        let odd_def = def(
            odd_binder,
            vec![xs_odd, n_odd],
            CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::PrimOp {
                    op: crate::core::CorePrimOp::Eq,
                    args: vec![var_ref(n_odd), CoreExpr::Lit(crate::core::CoreLit::Int(0), span())],
                    span: span(),
                }),
                alts: vec![
                    crate::core::CoreAlt {
                        pat: crate::core::CorePat::Lit(crate::core::CoreLit::Bool(true)),
                        guard: None,
                        rhs: CoreExpr::App {
                            func: Box::new(ext_var(len)),
                            args: vec![var_ref(xs_odd)],
                            span: span(),
                        },
                        span: span(),
                    },
                    crate::core::CoreAlt {
                        pat: crate::core::CorePat::Wildcard,
                        guard: None,
                        rhs: CoreExpr::App {
                            func: Box::new(var_ref(even_binder)),
                            args: vec![
                                var_ref(xs_odd),
                                CoreExpr::PrimOp {
                                    op: crate::core::CorePrimOp::Sub,
                                    args: vec![
                                        var_ref(n_odd),
                                        CoreExpr::Lit(crate::core::CoreLit::Int(1), span()),
                                    ],
                                    span: span(),
                                },
                            ],
                            span: span(),
                        },
                        span: span(),
                    },
                ],
                join_ty: None,
                span: span(),
            },
            true,
        );

        let mut program = CoreProgram::new(vec![even_def, odd_def], Vec::new());
        let registry = infer_borrow_modes(&mut program, Some(&interner));
        assert_eq!(
            registry.lookup_binder(even_binder.id).expect("even signature").params,
            vec![BorrowMode::Borrowed, BorrowMode::Borrowed]
        );
        assert_eq!(
            registry.lookup_binder(odd_binder.id).expect("odd signature").params,
            vec![BorrowMode::Borrowed, BorrowMode::Borrowed]
        );
    }

    #[test]
    fn read_only_closure_capture_keeps_parameter_borrowed() {
        let mut interner = Interner::new();
        let outer_binder = binder(1, interner.intern("outer"));
        let xs = binder(2, interner.intern("xs"));
        let thunk = binder(3, interner.intern("thunk"));
        let len = interner.intern("len");

        let outer_def = def(
            outer_binder,
            vec![xs],
            CoreExpr::Let {
                var: thunk,
                rhs: Box::new(CoreExpr::Lam {
                    params: vec![],
                    param_types: vec![],
                    result_ty: None,
                    body: Box::new(CoreExpr::App {
                        func: Box::new(ext_var(len)),
                        args: vec![var_ref(xs)],
                        span: span(),
                    }),
                    span: span(),
                }),
                body: Box::new(CoreExpr::App {
                    func: Box::new(var_ref(thunk)),
                    args: vec![],
                    span: span(),
                }),
                span: span(),
            },
            false,
        );

        let mut program = CoreProgram::new(vec![outer_def], Vec::new());
        let registry = infer_borrow_modes(&mut program, Some(&interner));
        assert_eq!(
            registry.lookup_binder(outer_binder.id).expect("outer signature").params,
            vec![BorrowMode::Borrowed]
        );
    }

    #[test]
    fn escaping_closure_capture_forces_parameter_owned() {
        let mut interner = Interner::new();
        let make_binder = binder(1, interner.intern("make"));
        let xs = binder(2, interner.intern("xs"));

        let make_def = def(
            make_binder,
            vec![xs],
            CoreExpr::Lam {
                params: vec![],
                param_types: vec![],
                result_ty: None,
                body: Box::new(var_ref(xs)),
                span: span(),
            },
            false,
        );

        let mut program = CoreProgram::new(vec![make_def], Vec::new());
        let registry = infer_borrow_modes(&mut program, Some(&interner));
        assert_eq!(
            registry.lookup_binder(make_binder.id).expect("make signature").params,
            vec![BorrowMode::Owned]
        );
    }

    /// The modes inferred for the one definition `f(params) = body`.
    fn modes_of(
        interner: &mut Interner,
        params: Vec<CoreBinder>,
        body: CoreExpr,
    ) -> Vec<BorrowMode> {
        let f = binder(100, interner.intern("f"));
        let mut program = CoreProgram::new(vec![def(f, params, body, false)], Vec::new());
        let registry = infer_borrow_modes(&mut program, Some(interner));
        registry.lookup_binder(f.id).expect("f's signature").params.clone()
    }

    /// `walk(n, prev) = if n == 0 { len(prev) } else { walk(n - 1, next) }`,
    /// where `next` is built from `prev`, and `prev`'s mode.
    fn lending_loop_mode(
        next: impl Fn(CoreBinder, CoreBinder, CoreBinder) -> CoreExpr,
    ) -> BorrowMode {
        let mut interner = Interner::new();
        let walk = binder(1, interner.intern("walk"));
        let n = binder(2, interner.intern("n"));
        let prev = binder(3, interner.intern("prev"));
        let t = binder(4, interner.intern("t"));
        let len = interner.intern("len");
        let recurse = CoreExpr::App {
            func: Box::new(var_ref(walk)),
            args: vec![
                CoreExpr::PrimOp {
                    op: crate::core::CorePrimOp::Sub,
                    args: vec![var_ref(n), CoreExpr::Lit(crate::core::CoreLit::Int(1), span())],
                    span: span(),
                },
                next(n, prev, t),
            ],
            span: span(),
        };
        let body = CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::PrimOp {
                op: crate::core::CorePrimOp::Eq,
                args: vec![var_ref(n), CoreExpr::Lit(crate::core::CoreLit::Int(0), span())],
                span: span(),
            }),
            alts: vec![
                crate::core::CoreAlt {
                    pat: crate::core::CorePat::Lit(crate::core::CoreLit::Bool(true)),
                    guard: None,
                    rhs: CoreExpr::App {
                        func: Box::new(ext_var(len)),
                        args: vec![var_ref(prev)],
                        span: span(),
                    },
                    span: span(),
                },
                crate::core::CoreAlt {
                    pat: crate::core::CorePat::Wildcard,
                    guard: None,
                    rhs: CoreExpr::Case {
                        scrutinee: Box::new(var_ref(prev)),
                        alts: vec![crate::core::CoreAlt {
                            pat: crate::core::CorePat::Con {
                                tag: crate::core::CoreTag::Cons,
                                fields: vec![
                                    crate::core::CorePat::Wildcard,
                                    crate::core::CorePat::Var(t),
                                ],
                            },
                            guard: None,
                            rhs: recurse,
                            span: span(),
                        }],
                        join_ty: None,
                        span: span(),
                    },
                    span: span(),
                },
            ],
            join_ty: None,
            span: span(),
        };
        let mut program = CoreProgram::new(vec![def(walk, vec![n, prev], body, true)], Vec::new());
        let registry = infer_borrow_modes(&mut program, Some(&interner));
        registry.lookup_binder(walk.id).expect("walk's signature").params[1]
    }

    /// KI-128: a recursive tail call that lends a fresh value to a borrowed
    /// parameter leaves the caller holding it across a call it never comes
    /// back from. The parameter is owned instead, so the call gives the value
    /// away. The parameter passed back, or a pattern variable taken from it,
    /// is a value the caller does not own, and changes nothing.
    #[test]
    fn a_recursive_tail_call_lending_a_fresh_value_makes_the_parameter_owned() {
        let fresh = lending_loop_mode(|n, _, _| CoreExpr::PrimOp {
            op: crate::core::CorePrimOp::MakeList,
            args: vec![var_ref(n)],
            span: span(),
        });
        assert_eq!(fresh, BorrowMode::Owned);
        let boxed = lending_loop_mode(|n, _, _| CoreExpr::PrimOp {
            op: crate::core::CorePrimOp::BoxInt,
            args: vec![var_ref(n)],
            span: span(),
        });
        assert_eq!(boxed, BorrowMode::Owned, "a BoxInt result is a fresh value");
        // `let t = BoxInt(n); [t]`, as explicit boxing writes a call's boxed
        // argument: the chain's value is its tail's.
        let chained = lending_loop_mode(|n, _, t| CoreExpr::Let {
            var: t,
            rhs: Box::new(CoreExpr::PrimOp {
                op: crate::core::CorePrimOp::BoxInt,
                args: vec![var_ref(n)],
                span: span(),
            }),
            body: Box::new(CoreExpr::PrimOp {
                op: crate::core::CorePrimOp::MakeList,
                args: vec![var_ref(t)],
                span: span(),
            }),
            span: span(),
        });
        assert_eq!(chained, BorrowMode::Owned, "a let chain gives what its tail gives");
        assert_eq!(lending_loop_mode(|_, prev, _| var_ref(prev)), BorrowMode::Borrowed);
        assert_eq!(lending_loop_mode(|_, _, t| var_ref(t)), BorrowMode::Borrowed);
    }

    /// KI-234: what a closure returns is the caller's, as what a Flux function
    /// returns is, so passing it on in a recursive tail call makes the
    /// parameter owned, as a stream pulled by `sum(a, f())` needs.
    #[test]
    fn a_recursive_tail_call_passing_a_closure_calls_result_makes_the_parameter_owned_ki234() {
        let called = lending_loop_mode(|_, _, t| CoreExpr::App {
            func: Box::new(var_ref(t)),
            args: Vec::new(),
            span: span(),
        });
        assert_eq!(called, BorrowMode::Owned, "a closure call's result is a fresh value");
    }

    fn cons_alt(fields: Vec<crate::core::CorePat>, rhs: CoreExpr) -> crate::core::CoreAlt {
        crate::core::CoreAlt {
            pat: crate::core::CorePat::Con { tag: crate::core::CoreTag::Cons, fields },
            guard: None,
            rhs,
            span: span(),
        }
    }

    fn otherwise(rhs: CoreExpr) -> crate::core::CoreAlt {
        crate::core::CoreAlt { pat: crate::core::CorePat::Wildcard, guard: None, rhs, span: span() }
    }

    fn case_of(scrutinee: CoreExpr, alts: Vec<crate::core::CoreAlt>) -> CoreExpr {
        CoreExpr::Case { scrutinee: Box::new(scrutinee), alts, join_ty: None, span: span() }
    }

    fn call_of(function: CoreBinder, args: Vec<CoreExpr>) -> CoreExpr {
        CoreExpr::App { func: Box::new(var_ref(function)), args, span: span() }
    }

    fn cons_of(head: CoreExpr, tail: CoreExpr) -> CoreExpr {
        CoreExpr::Con { tag: crate::core::CoreTag::Cons, fields: vec![head, tail], span: span() }
    }

    fn zero() -> CoreExpr {
        CoreExpr::Lit(crate::core::CoreLit::Int(0), span())
    }

    fn pat_var(binder: CoreBinder) -> crate::core::CorePat {
        crate::core::CorePat::Var(binder)
    }

    /// The modes of `function(params) = body`, which calls itself.
    fn recursive_modes(
        interner: &Interner,
        function: CoreBinder,
        params: Vec<CoreBinder>,
        body: CoreExpr,
    ) -> Vec<BorrowMode> {
        let mut program = CoreProgram::new(vec![def(function, params, body, true)], Vec::new());
        let registry = infer_borrow_modes(&mut program, Some(interner));
        registry.lookup_binder(function.id).expect("the signature").params.clone()
    }

    /// `walk(tree, stack)` with `stack` owned, because a tail call hands it a
    /// fresh value: the `Tip` arm is `tip_arm(walk, stack)`.
    fn walking_modes(
        tip_arm: impl Fn(&mut Interner, CoreBinder, CoreBinder) -> CoreExpr,
    ) -> Vec<BorrowMode> {
        let mut interner = Interner::new();
        let walk = binder(1, interner.intern("walk"));
        let tree = binder(2, interner.intern("tree"));
        let stack = binder(3, interner.intern("stack"));
        let left = binder(4, interner.intern("left"));
        let right = binder(5, interner.intern("right"));
        let tip = tip_arm(&mut interner, walk, stack);
        let body = case_of(
            var_ref(tree),
            vec![
                cons_alt(
                    vec![pat_var(left), pat_var(right)],
                    call_of(walk, vec![var_ref(left), cons_of(var_ref(right), var_ref(stack))]),
                ),
                otherwise(tip),
            ],
        );
        recursive_modes(&interner, walk, vec![tree, stack], body)
    }

    /// KI-163: a field of an owned parameter is held by something the caller
    /// has to release, so lending it keeps the call from being a jump.
    #[test]
    fn a_tail_call_passing_a_field_of_an_owned_parameter_makes_its_target_owned_ki163() {
        let modes = walking_modes(|interner, walk, stack| {
            let next = binder(10, interner.intern("next"));
            let rest = binder(11, interner.intern("rest"));
            case_of(
                var_ref(stack),
                vec![
                    cons_alt(
                        vec![pat_var(next), pat_var(rest)],
                        call_of(walk, vec![var_ref(next), var_ref(rest)]),
                    ),
                    otherwise(zero()),
                ],
            )
        });
        assert_eq!(modes, vec![BorrowMode::Owned, BorrowMode::Owned]);
    }

    #[test]
    fn a_field_of_a_field_of_an_owned_parameter_counts_the_same_ki163() {
        let through_a_second_match = walking_modes(|interner, walk, stack| {
            let first = binder(10, interner.intern("first"));
            let rest = binder(11, interner.intern("rest"));
            let deep = binder(12, interner.intern("deep"));
            case_of(
                var_ref(stack),
                vec![
                    cons_alt(
                        vec![pat_var(first), pat_var(rest)],
                        case_of(
                            var_ref(first),
                            vec![
                                cons_alt(
                                    vec![pat_var(deep), crate::core::CorePat::Wildcard],
                                    call_of(walk, vec![var_ref(deep), var_ref(rest)]),
                                ),
                                otherwise(zero()),
                            ],
                        ),
                    ),
                    otherwise(zero()),
                ],
            )
        });
        assert_eq!(through_a_second_match, vec![BorrowMode::Owned, BorrowMode::Owned]);

        let through_a_nested_pattern = walking_modes(|interner, walk, stack| {
            let deep = binder(10, interner.intern("deep"));
            let rest = binder(11, interner.intern("rest"));
            let nested = crate::core::CorePat::Con {
                tag: crate::core::CoreTag::Cons,
                fields: vec![pat_var(deep), crate::core::CorePat::Wildcard],
            };
            case_of(
                var_ref(stack),
                vec![
                    cons_alt(
                        vec![nested, pat_var(rest)],
                        call_of(walk, vec![var_ref(deep), var_ref(rest)]),
                    ),
                    otherwise(zero()),
                ],
            )
        });
        assert_eq!(through_a_nested_pattern, vec![BorrowMode::Owned, BorrowMode::Owned]);
    }

    /// The function made the value, so it has to release it, whatever else its
    /// parameters do. `walk(xs) = case <fresh> of Cons(ys, _) -> walk(ys); _ -> 0`.
    #[test]
    fn a_field_of_a_fresh_value_makes_its_target_owned_ki163() {
        let mut interner = Interner::new();
        let walk = binder(1, interner.intern("walk"));
        let xs = binder(2, interner.intern("xs"));
        let ys = binder(3, interner.intern("ys"));
        let matched = binder(4, interner.intern("matched"));
        let fresh = || cons_of(zero(), zero());
        let arms = || {
            vec![
                cons_alt(
                    vec![pat_var(ys), crate::core::CorePat::Wildcard],
                    call_of(walk, vec![var_ref(ys)]),
                ),
                otherwise(zero()),
            ]
        };
        let in_place = case_of(fresh(), arms());
        assert_eq!(recursive_modes(&interner, walk, vec![xs], in_place), vec![BorrowMode::Owned]);
        let through_a_let = CoreExpr::Let {
            var: matched,
            rhs: Box::new(fresh()),
            body: Box::new(case_of(var_ref(matched), arms())),
            span: span(),
        };
        assert_eq!(
            recursive_modes(&interner, walk, vec![xs], through_a_let),
            vec![BorrowMode::Owned]
        );
    }

    #[test]
    fn a_field_of_an_owned_parameter_reaches_across_mutual_recursion_ki163() {
        let mut interner = Interner::new();
        let down = binder(1, interner.intern("down"));
        let up = binder(2, interner.intern("up"));
        let tree = binder(3, interner.intern("tree"));
        let stack = binder(4, interner.intern("stack"));
        let left = binder(5, interner.intern("left"));
        let right = binder(6, interner.intern("right"));
        let up_stack = binder(7, interner.intern("up_stack"));
        let next = binder(8, interner.intern("next"));
        let rest = binder(9, interner.intern("rest"));
        let down_body = case_of(
            var_ref(tree),
            vec![
                cons_alt(
                    vec![pat_var(left), pat_var(right)],
                    call_of(down, vec![var_ref(left), cons_of(var_ref(right), var_ref(stack))]),
                ),
                otherwise(call_of(up, vec![var_ref(stack)])),
            ],
        );
        let up_body = case_of(
            var_ref(up_stack),
            vec![
                cons_alt(
                    vec![pat_var(next), pat_var(rest)],
                    call_of(down, vec![var_ref(next), var_ref(rest)]),
                ),
                otherwise(zero()),
            ],
        );
        let mut program = CoreProgram::new(
            vec![
                def(down, vec![tree, stack], down_body, true),
                def(up, vec![up_stack], up_body, true),
            ],
            Vec::new(),
        );
        let registry = infer_borrow_modes(&mut program, Some(&interner));
        assert_eq!(
            registry.lookup_binder(down.id).expect("down").params,
            vec![BorrowMode::Owned, BorrowMode::Owned]
        );
    }

    /// A field of a borrowed parameter is held by the caller's caller, so a
    /// lookup down a tree the caller keeps stays borrowed, and stays a jump.
    #[test]
    fn a_field_of_a_borrowed_parameter_changes_nothing() {
        let mut interner = Interner::new();
        let lookup = binder(1, interner.intern("lookup"));
        let tree = binder(2, interner.intern("tree"));
        let key = binder(3, interner.intern("key"));
        let left = binder(4, interner.intern("left"));
        let body = case_of(
            var_ref(tree),
            vec![
                cons_alt(
                    vec![pat_var(left), crate::core::CorePat::Wildcard],
                    call_of(lookup, vec![var_ref(left), var_ref(key)]),
                ),
                otherwise(zero()),
            ],
        );
        let modes = recursive_modes(&interner, lookup, vec![tree, key], body);
        assert_eq!(modes[0], BorrowMode::Borrowed);
    }

    #[test]
    fn a_parameter_rebuilt_in_its_own_shape_is_owned() {
        // f(xs) = case xs of Cons(h, t) -> Cons(h, t); _ -> Nil
        let mut interner = Interner::new();
        let xs = binder(1, interner.intern("xs"));
        let h = binder(2, interner.intern("h"));
        let t = binder(3, interner.intern("t"));
        let body = CoreExpr::Case {
            scrutinee: Box::new(var_ref(xs)),
            alts: vec![
                crate::core::CoreAlt {
                    pat: crate::core::CorePat::Con {
                        tag: crate::core::CoreTag::Cons,
                        fields: vec![crate::core::CorePat::Var(h), crate::core::CorePat::Var(t)],
                    },
                    guard: None,
                    rhs: CoreExpr::Con {
                        tag: crate::core::CoreTag::Cons,
                        fields: vec![var_ref(h), var_ref(t)],
                        span: span(),
                    },
                    span: span(),
                },
                crate::core::CoreAlt {
                    pat: crate::core::CorePat::Wildcard,
                    guard: None,
                    rhs: CoreExpr::Con {
                        tag: crate::core::CoreTag::Nil,
                        fields: vec![],
                        span: span(),
                    },
                    span: span(),
                },
            ],
            join_ty: None,
            span: span(),
        };
        // Reusing `xs`'s cell releases it, so its caller cannot lend it.
        assert_eq!(modes_of(&mut interner, vec![xs], body), vec![BorrowMode::Owned]);
    }

    #[test]
    fn a_parameter_kept_in_a_tuple_is_owned_and_an_unused_one_borrowed() {
        // f(x, y) = MakeTuple(x, 1)
        let mut interner = Interner::new();
        let x = binder(1, interner.intern("x"));
        let y = binder(2, interner.intern("y"));
        let body = CoreExpr::PrimOp {
            op: crate::core::CorePrimOp::MakeTuple,
            args: vec![var_ref(x), CoreExpr::Lit(crate::core::CoreLit::Int(1), span())],
            span: span(),
        };
        assert_eq!(
            modes_of(&mut interner, vec![x, y], body),
            vec![BorrowMode::Owned, BorrowMode::Borrowed]
        );
    }

    #[test]
    fn reuse_token_forces_parameter_owned() {
        let mut interner = Interner::new();
        let push_binder = binder(1, interner.intern("push"));
        let q = binder(2, interner.intern("q"));
        let value = binder(3, interner.intern("value"));
        let array_push = interner.intern("array_push");

        let push_def = def(
            push_binder,
            vec![q, value],
            CoreExpr::App {
                func: Box::new(ext_var(array_push)),
                args: vec![var_ref(q), var_ref(value)],
                span: span(),
            },
            false,
        );

        let mut program = CoreProgram::new(vec![push_def], Vec::new());
        let registry = infer_borrow_modes(&mut program, Some(&interner));
        assert_eq!(
            registry.lookup_binder(push_binder.id).expect("push signature").params,
            vec![BorrowMode::Owned, BorrowMode::Owned]
        );
    }

    /// The move primops take over the value they send (`transfer_value`,
    /// `runtime/c/channel.c`), so a parameter given to one is owned (PA L3).
    #[test]
    fn a_parameter_given_to_a_move_primop_is_owned() {
        let mut interner = Interner::new();
        let ch = binder(1, interner.intern("ch"));
        let value = binder(2, interner.intern("value"));
        let body = CoreExpr::PrimOp {
            op: crate::core::CorePrimOp::ChanTrySendMove,
            args: vec![var_ref(ch), var_ref(value)],
            span: span(),
        };
        assert_eq!(
            modes_of(&mut interner, vec![ch, value], body),
            vec![BorrowMode::Borrowed, BorrowMode::Owned]
        );
    }

    /// A move primop called by name takes its value too (PA L3).
    #[test]
    fn a_move_primop_called_by_name_owns_its_value() {
        let mut interner = Interner::new();
        let send = interner.intern("chan_try_send_move");
        let main = binder(1, interner.intern("main"));
        let ch = binder(2, interner.intern("ch"));
        let value = binder(3, interner.intern("value"));
        let mut program = CoreProgram::new(
            vec![def(
                main,
                vec![ch, value],
                CoreExpr::App {
                    func: Box::new(ext_var(send)),
                    args: vec![var_ref(ch), var_ref(value)],
                    span: span(),
                },
                false,
            )],
            Vec::new(),
        );
        let registry = infer_borrow_modes(&mut program, Some(&interner));
        assert_eq!(
            registry.lookup_name(send).expect("send signature").params,
            vec![BorrowMode::Borrowed, BorrowMode::Owned]
        );
    }

    #[test]
    fn base_runtime_entries_use_explicit_metadata() {
        let mut interner = Interner::new();
        let len = interner.intern("len");
        let array_push = interner.intern("array_push");
        let main = binder(1, interner.intern("main"));
        let xs = binder(2, interner.intern("xs"));
        let push_main = binder(3, interner.intern("push_main"));
        let ys = binder(4, interner.intern("ys"));
        let value = binder(5, interner.intern("value"));
        let mut program = CoreProgram::new(
            vec![
                def(
                    main,
                    vec![xs],
                    CoreExpr::App {
                        func: Box::new(ext_var(len)),
                        args: vec![var_ref(xs)],
                        span: span(),
                    },
                    false,
                ),
                def(
                    push_main,
                    vec![ys, value],
                    CoreExpr::App {
                        func: Box::new(ext_var(array_push)),
                        args: vec![var_ref(ys), var_ref(value)],
                        span: span(),
                    },
                    false,
                ),
            ],
            Vec::new(),
        );
        let registry = infer_borrow_modes(&mut program, Some(&interner));

        assert_eq!(
            registry.lookup_name(len).expect("len signature").provenance,
            BorrowProvenance::BaseRuntime
        );
        assert_eq!(
            registry.lookup_name(array_push).expect("array_push signature").provenance,
            BorrowProvenance::BaseRuntime
        );
        assert!(
            registry.is_borrowed(BorrowCallee::BaseRuntime(len), 0),
            "len should borrow its argument"
        );
        assert!(
            !registry.is_borrowed(BorrowCallee::BaseRuntime(array_push), 0),
            "array_push should own at least its array argument"
        );
    }

    #[test]
    fn unresolved_direct_callee_gets_explicit_owned_fallback() {
        let mut interner = Interner::new();
        let ext_name = interner.intern("foreign_fn");
        let main_name = interner.intern("main");
        let main_binder = binder(1, main_name);
        let xs = binder(2, interner.intern("xs"));

        let mut program = CoreProgram::new(
            vec![def(
                main_binder,
                vec![xs],
                CoreExpr::App {
                    func: Box::new(ext_var(ext_name)),
                    args: vec![var_ref(xs)],
                    span: span(),
                },
                false,
            )],
            Vec::new(),
        );

        let registry = infer_borrow_modes(&mut program, Some(&interner));
        let sig =
            registry.lookup_name(ext_name).expect("explicit imported fallback should be recorded");
        assert_eq!(sig.provenance, BorrowProvenance::Imported);
        assert_eq!(sig.params, vec![BorrowMode::Owned]);
        let classified = registry.classify_var_ref(&CoreVarRef::unresolved(ext_name));
        assert_eq!(classified.provenance, BorrowProvenance::Imported);
        assert_eq!(classified.borrow_callee, BorrowCallee::Imported(ext_name));
    }

    #[test]
    fn indirect_calls_use_unknown_owned_fallback() {
        let mut interner = Interner::new();
        let registry = BorrowRegistry::default();
        assert!(
            !registry.is_borrowed(BorrowCallee::Unknown, 0),
            "unknown callees must default to owned arguments"
        );
        assert_eq!(
            registry.signature_for_callee(BorrowCallee::Unknown).provenance,
            BorrowProvenance::Unknown
        );
        let unknown_name = interner.intern("totally_unknown");
        let classified = registry.classify_var_ref(&CoreVarRef::unresolved(unknown_name));
        assert_eq!(classified.provenance, BorrowProvenance::Unknown);
        assert_eq!(classified.borrow_callee, BorrowCallee::Unknown);
    }

    #[test]
    fn preloaded_member_access_signature_marks_param_borrowed() {
        let mut interner = Interner::new();
        let module = interner.intern("Math");
        let member = interner.intern("double");
        let fn_binder = binder(0, interner.intern("f"));
        let x = binder(1, interner.intern("x"));

        let mut program = CoreProgram::new(
            vec![CoreDef::new(
                fn_binder,
                CoreExpr::Lam {
                    params: vec![x],
                    param_types: vec![],
                    result_ty: None,
                    body: Box::new(CoreExpr::App {
                        func: Box::new(CoreExpr::MemberAccess {
                            object: Box::new(CoreExpr::Var {
                                var: CoreVarRef::unresolved(module),
                                span: span(),
                            }),
                            member,
                            span: span(),
                        }),
                        args: vec![var_ref(x)],
                        span: span(),
                    }),
                    span: span(),
                },
                false,
                span(),
            )],
            Vec::new(),
        );
        let mut preloaded = BorrowRegistry::default();
        preloaded.by_member_access.insert(
            (module, member),
            BorrowSignature::new(vec![BorrowMode::Borrowed], BorrowProvenance::Imported),
        );

        let registry = infer_borrow_modes_with_preloaded(&mut program, Some(&interner), preloaded);
        assert_eq!(
            registry.lookup_binder(fn_binder.id).unwrap().params,
            vec![BorrowMode::Borrowed]
        );
    }
}
