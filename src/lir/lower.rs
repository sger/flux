//! Core IR → LIR lowering (Proposal 0132 Phases 2–3).
//!
//! Translates the functional Core IR into the flat, pointer-tag-aware LIR CFG.
//! - Phase 2: literals, variables, let/letrec bindings, primop calls, top-level functions.
//! - Phase 3: pattern matching (Case), ADT/cons/tuple construction (Con), tuple field access.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::aether::drop_spec::is_tested_without_binding;
use crate::aether::{AetherAlt, AetherExpr, AetherHandler};
use crate::core::{
    CoreAlt, CoreBinder, CoreBinderId, CoreDef, CoreExpr, CoreHandler, CoreLit, CorePat,
    CorePrimOp, CoreProgram, CoreTag, CoreTopLevelItem, CoreType, FluxRep, RawKind, rep_of,
};
use crate::lir::tags::{
    CONS_TAG, LEFT_TAG, RIGHT_TAG, SOME_TAG, constructor_tag, effect_tag, record_byte_tags,
};
use crate::lir::*;
use crate::syntax::Identifier;
use crate::syntax::interner::Interner;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedNativeSymbol {
    pub symbol: String,
    pub arity: usize,
    pub is_value: bool,
    /// True when calling this imported function can suspend — its declared
    /// effect row carries an effect that yields rather than taking the direct
    /// path.
    ///
    /// A yield unwinds by returning `FLUX_YIELD_SENTINEL` up the stack, so
    /// every caller must test `flux_is_yielding` after the call and propagate
    /// instead of using the result. `cont_split` decides which call sites get
    /// that check, and for a cross-module call it has only the symbol name to
    /// go on — `direct_async_func_ids` reasons over `LirFuncId`s, which are
    /// module-local. Without this bit the only cross-module suspension it
    /// could see was a hardcoded `Flow_Async_*` allowlist, so a user-defined
    /// effect performed in another module miscompiled: the caller ran on with
    /// the sentinel in hand and dereferenced it (KI-034).
    pub can_suspend: bool,
    /// True when a raw worker may call this import: its declared effect row
    /// is empty and closed, and it takes no function. This asks for more than
    /// `can_suspend` being false, since a program can handle `Console` or
    /// `Clock` itself, and a worker has no uniform result to yield through.
    // @KI-256: part b, raw workers for functions that call an import.
    pub is_pure: bool,
    /// The primitive that takes the place of a call, for a function that only
    /// passes its parameters to one native code does in place.
    pub inline_read: Option<CorePrimOp>,
}

#[derive(Debug, Clone)]
struct KnownClosureTarget {
    func_id: LirFuncId,
    captures: Vec<LirVar>,
}

// ── Object layout constants (match runtime/c/flux_rt.h) ──────────────────────

/// ADT header: {i32 ctor_tag, i32 field_count}, then i64 fields[].
const ADT_HEADER_SIZE: i32 = 8;
/// Tuple header: {i32 obj_tag, i32 arity}, then i64 fields[].
/// Used by the LLVM emitter for direct memory access; the bytecode emitter
/// uses TupleGet (→ OpTupleIndex) instead.
#[allow(dead_code)]
const TUPLE_PAYLOAD_OFFSET: i32 = 8;

/// RC runtime object type tags (match runtime/c/rc.c).
/// Used by the reuse path (Alloc instructions) and future LLVM emitter.
#[allow(dead_code)]
const OBJ_TAG_ADT: u8 = 3;
#[allow(dead_code)]
const OBJ_TAG_TUPLE: u8 = 4;
#[allow(dead_code)]
const OBJ_TAG_CLOSURE: u8 = 5;

fn rep_from_semantic_type(ty: Option<&CoreType>) -> FluxRep {
    ty.map(rep_of).unwrap_or(FluxRep::TaggedRep)
}

/// A parameter's rep. Where Ints are raw words, explicit_boxing has made
/// every parameter uniform, and the binder says so; elsewhere the type does.
fn param_rep(
    raw_ints_enabled: bool,
    param: &CoreBinder,
    ty: Option<&crate::core::CoreType>,
) -> crate::core::FluxRep {
    if raw_ints_enabled { param.rep } else { rep_for_typed_binder(param, ty) }
}

fn rep_for_typed_binder(binder: &CoreBinder, ty: Option<&CoreType>) -> FluxRep {
    ty.map(rep_of).unwrap_or(binder.rep)
}

fn result_rep_for_def_expr(expr: &CoreExpr, def_result_ty: Option<&CoreType>) -> FluxRep {
    match expr {
        CoreExpr::Lam { result_ty: Some(result_ty), .. } => rep_of(result_ty),
        _ => match def_result_ty {
            Some(def_result_ty) => def_result_ty
                .peel_function()
                .map(|(_, ret_ty)| rep_of(ret_ty))
                .unwrap_or_else(|| rep_of(def_result_ty)),
            None => FluxRep::TaggedRep,
        },
    }
}

fn result_rep_for_aether_def_expr(expr: &AetherExpr, def_result_ty: Option<&CoreType>) -> FluxRep {
    match expr {
        AetherExpr::Lam { result_ty: Some(result_ty), .. } => rep_of(result_ty),
        _ => match def_result_ty {
            Some(def_result_ty) => def_result_ty
                .peel_function()
                .map(|(_, ret_ty)| rep_of(ret_ty))
                .unwrap_or_else(|| rep_of(def_result_ty)),
            None => FluxRep::TaggedRep,
        },
    }
}

fn lambda_result_rep(result_ty: Option<&CoreType>) -> FluxRep {
    rep_from_semantic_type(result_ty)
}

fn handler_resume_result_rep(handler: &CoreHandler) -> FluxRep {
    match handler.resume_ty.as_ref() {
        Some(CoreType::Function(_, _, ret_ty)) => rep_of(ret_ty),
        Some(other) => rep_of(other),
        None => FluxRep::TaggedRep,
    }
}

fn aether_handler_resume_result_rep(handler: &AetherHandler) -> FluxRep {
    match handler.resume_ty.as_ref() {
        Some(CoreType::Function(_, _, ret_ty)) => rep_of(ret_ty),
        Some(other) => rep_of(other),
        None => FluxRep::TaggedRep,
    }
}

/// A test-only fault, for the debug heap's own tests (0188 S10c, 0190 S15):
/// `FLUX_AETHER_FAULT=skip-dup:<name>` leaves out every Dup of the variable
/// a `let` or parameter named `<name>` is bound to — Aether's own and the
/// call guards' — so the program frees a value it still uses;
/// `skip-drop:<name>` leaves out its plain Drops, so the value leaks. Never
/// set it outside a test: the program it builds is wrong on purpose.
pub fn aether_fault() -> Option<String> {
    std::env::var("FLUX_AETHER_FAULT").ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AetherFault {
    SkipDup,
    SkipDrop,
}

/// What `FLUX_AETHER_FAULT` leaves out, and of which binder name.
fn aether_fault_target() -> Option<(AetherFault, &'static str)> {
    static TARGET: std::sync::OnceLock<Option<(AetherFault, String)>> = std::sync::OnceLock::new();
    TARGET
        .get_or_init(|| {
            let fault = aether_fault()?;
            if let Some(name) = fault.strip_prefix("skip-dup:") {
                Some((AetherFault::SkipDup, name.to_string()))
            } else {
                fault
                    .strip_prefix("skip-drop:")
                    .map(|name| (AetherFault::SkipDrop, name.to_string()))
            }
        })
        .as_ref()
        .map(|(kind, name)| (*kind, name.as_str()))
}

/// Enabled by default; opt out with `FLUX_YIELD_CHECKS=0` to fall back to
/// the legacy direct-perform path.
fn native_yield_checks_enabled() -> bool {
    !matches!(std::env::var("FLUX_YIELD_CHECKS"), Ok(v) if v == "0")
}

fn native_builtin_effect_uses_direct_path(
    interner: Option<&Interner>,
    effect: Identifier,
    parameterized_effects_in_program: &HashSet<Identifier>,
) -> bool {
    let Some(interner) = interner else {
        return false;
    };
    if parameterized_effects_in_program.contains(&effect) {
        return false;
    }
    let Some(name) = interner.try_resolve(effect) else {
        return false;
    };
    let parameterized_name_covers_effect = |parameterized: Identifier| {
        let Some(parameterized_name) = interner.try_resolve(parameterized) else {
            return false;
        };
        match name {
            crate::syntax::builtin_effects::CONSOLE
            | crate::syntax::builtin_effects::STDIN
            | crate::syntax::builtin_effects::ENV
            | crate::syntax::builtin_effects::PROCESS
            | crate::syntax::builtin_effects::IO => {
                parameterized_name == crate::syntax::builtin_effects::IO
            }
            crate::syntax::builtin_effects::CLOCK => {
                parameterized_name == crate::syntax::builtin_effects::TIME
            }
            _ => false,
        }
    };
    if parameterized_effects_in_program
        .iter()
        .any(|effect| parameterized_name_covers_effect(*effect))
    {
        return false;
    }
    matches!(
        name,
        crate::syntax::builtin_effects::CONSOLE
            | crate::syntax::builtin_effects::STDIN
            | crate::syntax::builtin_effects::CLOCK
            | crate::syntax::builtin_effects::ENV
            | crate::syntax::builtin_effects::PROCESS
            | crate::syntax::builtin_effects::IO
            | crate::syntax::builtin_effects::TIME
    )
}

/// True when a function declaring this effect row can suspend, so its indirect
/// call sites must be marked `async_capable` and get yield checks.
///
/// Every effect yields except the six that lower to plain C calls always
/// returning a real value (`native_builtin_effect_uses_direct_path`). This used
/// to test only for `Async`, which meant a user-defined effect left its callers
/// marked `async_capable: false` — so `cont_split` skipped them and the yield
/// sentinel escaped into straight-line code (KI-034).
///
/// Over-reporting only costs a redundant `flux_is_yielding` test;
/// under-reporting corrupts memory, so an unresolvable name counts as
/// suspending.
fn effect_expr_can_suspend(
    effect: &crate::syntax::effect_expr::EffectExpr,
    interner: Option<&Interner>,
) -> bool {
    effect.normalized_concrete_names().into_iter().any(|name| {
        !matches!(
            interner.and_then(|i| i.try_resolve(name)),
            Some(
                crate::syntax::builtin_effects::CONSOLE
                    | crate::syntax::builtin_effects::STDIN
                    | crate::syntax::builtin_effects::CLOCK
                    | crate::syntax::builtin_effects::ENV
                    | crate::syntax::builtin_effects::PROCESS
                    | crate::syntax::builtin_effects::IO
                    | crate::syntax::builtin_effects::TIME
            )
        )
    })
}

fn collect_async_effect_function_names(
    items: &[CoreTopLevelItem],
    interner: Option<&Interner>,
    out: &mut HashSet<Identifier>,
) {
    for item in items {
        match item {
            CoreTopLevelItem::Function { name, effects, .. }
                if effects.iter().any(|effect| effect_expr_can_suspend(effect, interner)) =>
            {
                out.insert(*name);
            }
            CoreTopLevelItem::Module { body, .. } => {
                collect_async_effect_function_names(body, interner, out);
            }
            _ => {}
        }
    }
}

fn collect_async_effect_binders(
    defs: &[CoreDef],
    items: &[CoreTopLevelItem],
    interner: Option<&Interner>,
) -> HashSet<CoreBinderId> {
    let mut names = HashSet::new();
    collect_async_effect_function_names(items, interner, &mut names);
    defs.iter().filter(|def| names.contains(&def.name)).map(|def| def.binder.id).collect()
}

/// Removes the closures in `vars` that nothing in `func` reads. A local
/// function binds its own name, and its siblings', to closures built on
/// entry, but its calls to them are direct and read none of them; nothing
/// releases such a closure, so each entry left one behind.
fn remove_unread_closures(func: &mut LirFunction, vars: &[LirVar]) {
    let read: HashSet<LirVar> = func
        .blocks
        .iter()
        .flat_map(|block| {
            block
                .instrs
                .iter()
                .flat_map(crate::lir::liveness::instr_uses)
                .chain(crate::lir::liveness::terminator_uses(&block.terminator))
        })
        .collect();
    for block in &mut func.blocks {
        block.instrs.retain(|instr| {
            !matches!(instr, LirInstr::MakeClosure { dst, .. }
                if vars.contains(dst) && !read.contains(dst))
        });
    }
}

// ── Qualified name resolution ────────────────────────────────────────────────

/// Walk the `CoreTopLevelItem` tree to build a module-qualified name for each
/// function.  E.g. `Module("Flow") → Module("List") → Function("sort")`
/// produces `"Flow_List_sort"`.
///
/// Returns a mapping from `Identifier` (bare function name) to a list of
/// qualified names.  Since multiple modules may export the same bare name
/// (e.g. Flow.List.sort and Flow.Array.sort), we return Vec to handle duplicates.
fn collect_module_paths(
    item: &CoreTopLevelItem,
    prefix: &[String],
    out: &mut Vec<(crate::syntax::Identifier, String, crate::diagnostics::position::Span)>,
    interner: Option<&Interner>,
    entry_qualifier: Option<&str>,
) {
    match item {
        CoreTopLevelItem::Let { name, span, .. } => {
            let value_name = interner
                .map(|i| i.resolve(*name).to_string())
                .unwrap_or_else(|| format!("sym_{}", name.as_u32()));
            let qualified = if !prefix.is_empty() {
                let mut parts = prefix.to_vec();
                parts.push(value_name);
                parts.join("_")
            } else if let Some(qual) = entry_qualifier {
                format!("{qual}_{value_name}")
            } else {
                value_name
            };
            out.push((*name, qualified.replace('.', "_"), *span));
        }
        CoreTopLevelItem::Function { name, span, .. } => {
            let func_name = interner
                .map(|i| i.resolve(*name).to_string())
                .unwrap_or_else(|| format!("sym_{}", name.as_u32()));
            let qualified = if !prefix.is_empty() {
                let mut parts = prefix.to_vec();
                parts.push(func_name);
                parts.join("_")
            } else if let Some(qual) = entry_qualifier
                && func_name != "main"
            {
                // Entry-file functions get qualified to avoid collisions
                // with C runtime primops (e.g., flux_split in libflux_rt.a).
                // The main function is excluded — it must remain "main" for
                // the C runtime entry point.
                //
                // Generated instance methods are deliberately included: a
                // module compiles its own copy of every built-in instance it
                // uses, so leaving those bare makes two objects define the same
                // symbol. Where this collides with a module prefix instead, the
                // duplicate is resolved when the name is claimed below.
                format!("{qual}_{func_name}")
            } else {
                func_name
            };
            // Sanitize for LLVM symbol names: replace '.' with '_'
            let sanitized = qualified.replace('.', "_");
            out.push((*name, sanitized, *span));
        }
        CoreTopLevelItem::Module { name, body, .. } => {
            let mod_name = interner
                .map(|i| i.resolve(*name).to_string())
                .unwrap_or_else(|| format!("mod_{}", name.as_u32()));
            // Sanitize module name for LLVM symbols
            let mod_name = mod_name.replace('.', "_");
            let mut new_prefix = prefix.to_vec();
            new_prefix.push(mod_name);
            for child in body {
                // Inside a module, no entry qualifier needed — module prefix handles naming.
                collect_module_paths(child, &new_prefix, out, interner, None);
            }
        }
        _ => {} // Import, Data, EffectDecl — skip
    }
}

/// Whether `name` is a compiler-generated global whose spelling is already
/// unique on its own.
///
/// Instance methods and dictionaries carry the owning module in their mangled
/// name, so prefixing them with the entry file's stem adds nothing — and
/// actively collides with the module prefix when a single-segment module shares
/// its file's stem. Both naming paths in this module must agree on this, or one
/// emits a definition the other has already emitted.
fn is_generated_symbol_name(name: &str) -> bool {
    crate::types::class_env::is_generated_instance_method(name)
        || crate::types::class_env::is_dictionary_name(name)
}

/// Whether the C runtime defines `flux_<name>`, the symbol a function called
/// `name` would get. A name that only a comment in the header mentions counts
/// too, which costs that function a suffix and nothing else.
pub(crate) fn is_runtime_symbol(name: &str) -> bool {
    static NAMES: std::sync::OnceLock<HashSet<&'static str>> = std::sync::OnceLock::new();
    // Shared with compiled code only, so the header doesn't declare them.
    const UNDECLARED: [&str; 4] = ["heap", "heap_owner", "program_hash", "user_ctor_name"];
    NAMES
        .get_or_init(|| {
            include_str!("../../runtime/c/flux_rt.h")
                .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                .filter_map(|word| word.strip_prefix("flux_"))
                .chain(UNDECLARED)
                .collect()
        })
        .contains(name)
}

/// Build a map from `CoreBinderId` → module-qualified name by cross-referencing
/// the module tree (`top_level_items`) with the flat def list (`defs`).
///
/// For each module function, finds the first unclaimed `CoreDef` with a matching
/// bare name and assigns it the qualified name.
///
/// `entry_qualifier`: optional prefix for entry-file functions that have no
/// `module` declaration. Prevents LLVM symbol collisions with C runtime primops
/// (e.g., a user's `fn split` would collide with `flux_split` in libflux_rt.a
/// without qualification).
fn build_qualified_names(
    program: &CoreProgram,
    interner: Option<&Interner>,
    entry_qualifier: Option<&str>,
) -> HashMap<CoreBinderId, String> {
    // Step 1: Collect (bare_name, qualified_name, span) triples from the module tree.
    let mut name_qualified_pairs: Vec<(
        crate::syntax::Identifier,
        String,
        crate::diagnostics::position::Span,
    )> = Vec::new();
    for item in &program.top_level_items {
        collect_module_paths(item, &[], &mut name_qualified_pairs, interner, entry_qualifier);
    }

    // Step 2: Match CoreDef entries to qualified names.
    // Prefer exact (name, span) matches so duplicate module members like
    // Flow.Array.sort and Flow.List.sort cannot be crossed by encounter order.
    let mut result = HashMap::new();
    let mut claimed: HashSet<CoreBinderId> = HashSet::new();
    // Two defs can compute the same qualified name: a module-owned function
    // takes its module as prefix, while a file-scope function takes the entry
    // file's stem, and for `module Alpha` in `Alpha.flx` those agree. That is
    // the ordinary shape once a module owns a class, because each generated
    // method is emitted inside the module *and* as a file-scope forwarding
    // alias. LLVM rejects the redefinition outright, so the second claimant is
    // renamed here exactly as the fallback naming below already does. Items are
    // walked in source order and the module precedes its aliases, so the real
    // definition keeps the name callers link against and the alias yields.
    let mut used_names: HashSet<String> = HashSet::new();
    let claim_name = |result: &mut HashMap<CoreBinderId, String>,
                      used_names: &mut HashSet<String>,
                      binder: CoreBinderId,
                      qualified_name: &str| {
        let mut candidate = qualified_name.to_string();
        let mut suffix = 1usize;
        // @KI-383: the file's stem doesn't always keep a function's symbol
        // apart from the runtime's: `concat` in `string.flx` is
        // `flux_string_concat`, and the linker let it replace the runtime's.
        while used_names.contains(&candidate) || is_runtime_symbol(&candidate) {
            candidate = format!("{qualified_name}_{suffix}");
            suffix += 1;
        }
        used_names.insert(candidate.clone());
        result.insert(binder, candidate);
    };

    for (bare_name, qualified_name, span) in &name_qualified_pairs {
        for def in &program.defs {
            if def.name == *bare_name && def.span == *span && !claimed.contains(&def.binder.id) {
                claim_name(&mut result, &mut used_names, def.binder.id, qualified_name);
                claimed.insert(def.binder.id);
                break;
            }
        }
    }

    // Fallback for any top-level functions that didn't get an exact span match.
    for (bare_name, qualified_name, _span) in &name_qualified_pairs {
        for def in &program.defs {
            if def.name == *bare_name && !claimed.contains(&def.binder.id) {
                claim_name(&mut result, &mut used_names, def.binder.id, qualified_name);
                claimed.insert(def.binder.id);
                break;
            }
        }
    }

    // Step 3: Assign fallback names for defs not found in any module
    // (entry-file functions, anonymous lambdas, letrec bindings, etc.)
    // Entry-file functions get qualified with `entry_qualifier` to avoid
    // symbol collisions with C runtime primops like `flux_split`.
    for def in &program.defs {
        if result.contains_key(&def.binder.id) {
            continue;
        }
        let bare = interner
            .map(|i| i.resolve(def.name).to_string())
            .unwrap_or_else(|| format!("def_{}", def.binder.id.0));
        let base = match entry_qualifier {
            Some(_) if is_generated_symbol_name(&bare) => bare,
            Some(qual) if def.is_anonymous => format!("{qual}_expr_{}", def.binder.id.0),
            Some(qual) if !bare.starts_with("lambda_") && !bare.starts_with("letrec_") => {
                format!("{qual}_{bare}")
            }
            _ if def.is_anonymous => format!("expr_{}", def.binder.id.0),
            _ => bare,
        };
        let mut candidate = base.clone();
        let mut suffix = 1usize;
        // @KI-383: as in `claim_name` above.
        while used_names.contains(&candidate) || is_runtime_symbol(&candidate) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        used_names.insert(candidate.clone());
        result.insert(def.binder.id, candidate);
    }

    result
}

/// `name` as the lowered program spells it.
fn constructor_name(name: crate::syntax::Identifier, interner: Option<&Interner>) -> String {
    interner
        .map(|i| i.resolve(name).to_string())
        .unwrap_or_else(|| format!("ctor_{}", name.as_u32()))
}

/// Collects the names of the constructors `items` declare into `constructors`,
/// and whether a match may use the low byte of each one's tag.
fn collect_constructors(
    items: &[CoreTopLevelItem],
    constructors: &mut HashSet<String>,
    byte_tags: &mut HashMap<Identifier, bool>,
    interner: Option<&Interner>,
) {
    for item in items {
        match item {
            CoreTopLevelItem::Data { variants, .. } => {
                let names: Vec<(Identifier, String)> = variants
                    .iter()
                    .map(|variant| (variant.name, constructor_name(variant.name, interner)))
                    .collect();
                let siblings: Vec<(Identifier, &str)> =
                    names.iter().map(|(id, name)| (*id, name.as_str())).collect();
                record_byte_tags(byte_tags, &siblings);
                constructors.extend(names.into_iter().map(|(_, name)| name));
            }
            CoreTopLevelItem::Module { body, .. } => {
                collect_constructors(body, constructors, byte_tags, interner);
            }
            _ => {}
        }
    }
}

/// The names `table` holds as `true`.
fn byte_tag_names(
    table: &HashMap<Identifier, bool>,
    interner: Option<&Interner>,
) -> HashSet<String> {
    table
        .iter()
        .filter(|(_, differ)| **differ)
        .map(|(name, _)| constructor_name(*name, interner))
        .collect()
}

/// Keys a table of raw Float fields by name. A constructor with no raw field
/// is left out.
fn constructor_raw_by_name(
    table: &HashMap<crate::syntax::Identifier, u8>,
    interner: Option<&Interner>,
) -> HashMap<String, u8> {
    table
        .iter()
        .filter(|(_, raw)| **raw > 0)
        .map(|(name, raw)| (constructor_name(*name, interner), *raw))
        .collect()
}

/// Collect the field names of each constructor the program declares.
fn collect_constructor_fields(
    items: &[CoreTopLevelItem],
    fields: &mut HashMap<String, Vec<Option<String>>>,
    interner: &Interner,
) {
    for item in items {
        match item {
            CoreTopLevelItem::Data { variants, .. } => {
                for variant in variants {
                    let names = (0..variant.fields.len())
                        .map(|index| {
                            variant
                                .field_names
                                .as_ref()
                                .and_then(|names| names.get(index))
                                .and_then(|name| interner.try_resolve(*name))
                                .map(str::to_string)
                        })
                        .collect();
                    if let Some(name) = interner.try_resolve(variant.name) {
                        fields.insert(name.to_string(), names);
                    }
                }
            }
            CoreTopLevelItem::Module { body, .. } => {
                collect_constructor_fields(body, fields, interner);
            }
            _ => {}
        }
    }
}

// ── Public entry point ───────────────────────────────────────────────────────

/// Lower a complete `CoreProgram` to `LirProgram`.
pub fn lower_program(program: &CoreProgram) -> LirProgram {
    lower_program_with_interner(program, None, None)
}

/// Lower a backend-only `AetherProgram` to `LirProgram`.
pub fn lower_aether_program(program: &crate::aether::AetherProgram) -> LirProgram {
    lower_aether_program_with_interner(program, None, None)
}

/// Lower a `CoreProgram` to `LirProgram` with symbol resolution support.
///
/// `globals_map` maps `Symbol` → VM global index for imported/prelude functions.
/// When a `CoreExpr::Var` has no binder (external reference), the lowerer checks
/// this map and emits `LirInstr::GetGlobal` instead of a `None` placeholder.
pub fn lower_program_with_interner(
    program: &CoreProgram,
    interner: Option<&Interner>,
    globals_map: Option<&HashMap<String, usize>>,
) -> LirProgram {
    lower_program_with_interner_and_externs(program, interner, globals_map, None, true, None)
}

pub fn lower_aether_program_with_interner(
    program: &crate::aether::AetherProgram,
    interner: Option<&Interner>,
    globals_map: Option<&HashMap<String, usize>>,
) -> LirProgram {
    lower_aether_program_with_interner_and_externs(
        program,
        interner,
        globals_map,
        None,
        None,
        true,
        None,
    )
}

/// Lower a `CoreProgram` to `LirProgram` with optional native external symbol
/// resolution for imported public functions.
pub fn lower_program_with_interner_and_externs(
    program: &CoreProgram,
    interner: Option<&Interner>,
    globals_map: Option<&HashMap<String, usize>>,
    extern_symbols: Option<&HashMap<String, ImportedNativeSymbol>>,
    emit_main: bool,
    entry_qualifier: Option<&str>,
) -> LirProgram {
    let mut lir = LirProgram::new();

    // Record which imported symbols can suspend, from the declared effect row
    // of each import. `cont_split` needs this to decide whether a cross-module
    // call site gets a yield check; `LirFuncId`-based reasoning cannot see past
    // the module boundary (KI-034).
    if let Some(externs) = extern_symbols {
        lir.suspending_extern_symbols =
            externs.values().filter(|sym| sym.can_suspend).map(|sym| sym.symbol.clone()).collect();
    }

    // Build module-qualified names from the CoreTopLevelItem tree.
    let qualified_names = build_qualified_names(program, interner, entry_qualifier);

    let mut byte_tags = HashMap::new();
    collect_constructors(&program.top_level_items, &mut lir.constructors, &mut byte_tags, interner);
    lir.byte_tags = byte_tag_names(&byte_tags, interner);

    // Find the main def — it could be at any position in defs[].
    let main_idx = if emit_main {
        if let Some(interner) = interner {
            program.defs.iter().position(|d| interner.resolve(d.name) == "main")
        } else {
            None
        }
    } else if let Some(interner) = interner {
        program.defs.iter().position(|d| interner.resolve(d.name) == "main")
    } else {
        None
    };

    // Pre-assign LirFuncIds for top-level functions and separately track
    // top-level pure values for native-mode value resolution.
    let mut binder_func_map: HashMap<CoreBinderId, LirFuncId> = HashMap::new();
    let mut top_level_value_map: HashMap<CoreBinderId, TopLevelValue<'_>> = HashMap::new();
    for (i, def) in program.defs.iter().enumerate() {
        if main_idx.is_some_and(|idx| i == idx) {
            continue;
        }
        if matches!(def.expr, CoreExpr::Lam { .. }) {
            binder_func_map.insert(def.binder.id, LirFuncId(def.binder.id.0));
        } else {
            top_level_value_map.insert(def.binder.id, TopLevelValue::Core(&def.expr));
        }
    }

    // Build name → binder map for MemberAccess resolution in the LLVM path
    // (where globals_map is None and we need to resolve qualified member
    // access by looking up the member's binder in the env).
    let mut name_binder_map: HashMap<crate::syntax::Identifier, Vec<CoreBinderId>> = HashMap::new();
    for def in &program.defs {
        name_binder_map.entry(def.name).or_default().push(def.binder.id);
    }

    let parameterized_effects_in_program = collect_parameterized_effects(program);
    let async_effect_binders =
        collect_async_effect_binders(&program.defs, &program.top_level_items, interner);

    // Phase 1: Lower all non-main defs.
    for (i, def) in program.defs.iter().enumerate() {
        if main_idx.is_some_and(|idx| i == idx) {
            continue;
        }
        let ctx = LowerDefCtx {
            program: &mut lir,
            binder_func_map: &binder_func_map,
            qualified_names: &qualified_names,
            name_binder_map: &name_binder_map,
            interner,
            globals_map,
            extern_symbols,
            top_level_value_map: &top_level_value_map,
            raw_ints_enabled: false,
            parameterized_effects_in_program: &parameterized_effects_in_program,
            async_effect_binders: &async_effect_binders,
        };
        let func = lower_def(def, ctx);
        lir.push_function(func);
    }

    // Phase 2: Lower main with knowledge of all sibling functions.
    // Main is always last in LIR (emit_program expects this).
    if let Some(main_idx) = main_idx {
        let main_def = &program.defs[main_idx];
        let ctx = LowerDefCtx {
            program: &mut lir,
            binder_func_map: &binder_func_map,
            qualified_names: &qualified_names,
            name_binder_map: &name_binder_map,
            interner,
            globals_map,
            extern_symbols,
            top_level_value_map: &top_level_value_map,
            raw_ints_enabled: false,
            parameterized_effects_in_program: &parameterized_effects_in_program,
            async_effect_binders: &async_effect_binders,
        };
        let func = lower_def(main_def, ctx);
        lir.push_function(func);
    } else if emit_main {
        let func = lower_synthetic_main_core(
            program,
            &mut lir,
            interner,
            globals_map,
            extern_symbols,
            &name_binder_map,
            &binder_func_map,
            &qualified_names,
            false,
            &parameterized_effects_in_program,
        );
        lir.push_function(func);
    }

    // Post-pass: promote Call → TailCall where the result flows directly
    // to a Return with no intervening side effects.
    super::verify::check_stage(&lir, "lowering");
    crate::shared::pass_times::time("promote_tail_calls", || promote_tail_calls(&mut lir));
    super::verify::check_stage(&lir, "promote_tail_calls");

    lir
}

/// `byte_tags` is the build's table of which constructors a match may tell by
/// the low byte of the tag; without it, only the program's own types are known.
pub fn lower_aether_program_with_interner_and_externs(
    program: &crate::aether::AetherProgram,
    interner: Option<&Interner>,
    globals_map: Option<&HashMap<String, usize>>,
    extern_symbols: Option<&HashMap<String, ImportedNativeSymbol>>,
    byte_tags: Option<&HashMap<Identifier, bool>>,
    emit_main: bool,
    entry_qualifier: Option<&str>,
) -> LirProgram {
    let _timer = crate::shared::pass_times::start("aether to lir");
    with_inline_sites(&program.inline_sites, || {
        lower_aether_program_inner(
            program,
            interner,
            globals_map,
            extern_symbols,
            byte_tags,
            emit_main,
            entry_qualifier,
        )
    })
}

fn lower_aether_program_inner(
    program: &crate::aether::AetherProgram,
    interner: Option<&Interner>,
    globals_map: Option<&HashMap<String, usize>>,
    extern_symbols: Option<&HashMap<String, ImportedNativeSymbol>>,
    byte_tags: Option<&HashMap<Identifier, bool>>,
    emit_main: bool,
    entry_qualifier: Option<&str>,
) -> LirProgram {
    let core = program.as_core();
    let mut lir = LirProgram::new();

    // Record which imported symbols can suspend, from the declared effect row
    // of each import. `cont_split` needs this to decide whether a cross-module
    // call site gets a yield check; `LirFuncId`-based reasoning cannot see past
    // the module boundary (KI-034).
    if let Some(externs) = extern_symbols {
        lir.suspending_extern_symbols =
            externs.values().filter(|sym| sym.can_suspend).map(|sym| sym.symbol.clone()).collect();
    }

    let mut qualified_names = build_qualified_names(core, interner, entry_qualifier);
    // A clone has no `CoreDef` to be named from, and keeps its original's module.
    for def in program.defs() {
        if let Some(name) = def.owned_clone_of.and_then(|original| qualified_names.get(&original)) {
            let name = crate::aether::owned_clone::owned_clone_name(name);
            qualified_names.insert(def.binder.id, name);
        }
        // Two functions of one name, from two modules, can each have a wrapper.
        let name = interner.and_then(|interner| interner.try_resolve(def.name)).unwrap_or("");
        if crate::aether::owned_values::wrapped_function(name).is_some() {
            let name = format!("{}_{}", name.replace('.', "_"), def.binder.id.0);
            qualified_names.insert(def.binder.id, name);
        }
    }
    // The table has every constructor of the build, so one that another module
    // declares is known here too.
    lir.constructors
        .extend(program.constructor_raw.keys().map(|name| constructor_name(*name, interner)));
    let mut own_byte_tags = HashMap::new();
    collect_constructors(
        &core.top_level_items,
        &mut lir.constructors,
        &mut own_byte_tags,
        interner,
    );
    lir.byte_tags = byte_tag_names(byte_tags.unwrap_or(&own_byte_tags), interner);
    lir.constructor_raw = constructor_raw_by_name(&program.constructor_raw, interner);
    if let Some(interner) = interner {
        collect_constructor_fields(&core.top_level_items, &mut lir.constructor_fields, interner);
    }

    let main_idx = if emit_main {
        if let Some(interner) = interner {
            program.defs().iter().position(|d| interner.resolve(d.name) == "main")
        } else {
            None
        }
    } else if let Some(interner) = interner {
        program.defs().iter().position(|d| interner.resolve(d.name) == "main")
    } else {
        None
    };

    let mut binder_func_map: HashMap<CoreBinderId, LirFuncId> = HashMap::new();
    let mut top_level_value_map: HashMap<CoreBinderId, TopLevelValue<'_>> = HashMap::new();
    for (i, def) in program.defs().iter().enumerate() {
        if main_idx.is_some_and(|idx| i == idx) {
            continue;
        }
        if matches!(def.expr, crate::aether::AetherExpr::Lam { .. }) {
            binder_func_map.insert(def.binder.id, LirFuncId(def.binder.id.0));
        } else {
            top_level_value_map.insert(def.binder.id, TopLevelValue::Planned(&def.expr));
        }
    }

    let mut name_binder_map: HashMap<crate::syntax::Identifier, Vec<CoreBinderId>> = HashMap::new();
    for def in program.defs() {
        name_binder_map.entry(def.name).or_default().push(def.binder.id);
    }

    let parameterized_effects_in_program = collect_parameterized_effects_aether(program);
    let async_effect_binders =
        collect_async_effect_binders(&program.core.defs, &program.top_level_items, interner);

    // @KI-256: part b. Every worker has its id before any call to one is
    // lowered.
    lir.workers = program.workers.clone();
    lir.cannot_yield = program.cannot_yield.clone();
    for def in program.defs() {
        if program.workers.contains_key(&def.binder.id) {
            let id = if def.owned_clone_of.is_some() {
                LirFuncId(def.binder.id.0)
            } else {
                lir.alloc_synthetic_func_id()
            };
            lir.worker_ids.insert(def.binder.id, id);
        }
    }

    for (i, def) in program.defs().iter().enumerate() {
        if main_idx.is_some_and(|idx| i == idx) {
            continue;
        }
        macro_rules! ctx {
            () => {
                LowerDefCtx {
                    program: &mut lir,
                    binder_func_map: &binder_func_map,
                    qualified_names: &qualified_names,
                    name_binder_map: &name_binder_map,
                    interner,
                    globals_map,
                    extern_symbols,
                    top_level_value_map: &top_level_value_map,
                    raw_ints_enabled: true,
                    parameterized_effects_in_program: &parameterized_effects_in_program,
                    async_effect_binders: &async_effect_binders,
                }
            };
        }
        let worker = program.workers.get(&def.binder.id).map(|abi| AsWorker {
            id: lir.worker_ids[&def.binder.id],
            abi: abi.clone(),
            wrapped: def.owned_clone_of.is_none(),
        });
        if let Some(worker) = &worker
            && worker.wrapped
        {
            let wrapper = lower_worker_wrapper(def, ctx!(), worker);
            lir.push_function(wrapper);
        }
        let func = lower_aether_def(def, ctx!(), worker.as_ref());
        lir.push_function(func);
    }

    if let Some(main_idx) = main_idx {
        let main_def = &program.defs()[main_idx];
        let ctx = LowerDefCtx {
            program: &mut lir,
            binder_func_map: &binder_func_map,
            qualified_names: &qualified_names,
            name_binder_map: &name_binder_map,
            interner,
            globals_map,
            extern_symbols,
            top_level_value_map: &top_level_value_map,
            raw_ints_enabled: true,
            parameterized_effects_in_program: &parameterized_effects_in_program,
            async_effect_binders: &async_effect_binders,
        };
        let func = lower_aether_def(main_def, ctx, None);
        lir.push_function(func);
    } else if emit_main {
        let func = lower_synthetic_main_aether(
            program,
            &mut lir,
            interner,
            globals_map,
            extern_symbols,
            &name_binder_map,
            &binder_func_map,
            &qualified_names,
            true,
            &parameterized_effects_in_program,
        );
        lir.push_function(func);
    }

    super::verify::check_stage(&lir, "lowering");
    crate::shared::pass_times::time("promote_tail_calls", || promote_tail_calls(&mut lir));
    super::verify::check_stage(&lir, "promote_tail_calls");
    // @KI-256: a worker's result word is never the yield sentinel, so a
    // worker that could yield would hand a yield on as a value. The choice of
    // workers rules that out; a gap in it stops compilation here.
    let async_funcs = super::direct_async_func_ids(&lir);
    if let Some(func) =
        lir.functions.iter().find(|func| func.is_worker && async_funcs.contains(&func.id))
    {
        panic!(
            "internal error: the raw Int worker `{}` can yield (proposal 0209)",
            func.qualified_name
        );
    }
    lir
}

// ── Tail call promotion ─────────────────────────────────────────────────────

/// Promote `Call` terminators to `TailCall` where the continuation block
/// is a trivial return (the call result flows to `Return` with no work).
///
/// Only promotes direct-style calls. Indirect calls through
/// `flux_call_closure` have a different prototype and must not be marked as
/// tail calls (causes Bus errors on Apple clang). A call to a local function
/// that may yield is promoted like any other; one to another module's
/// suspending function is not.
fn promote_tail_calls(program: &mut LirProgram) {
    let async_funcs = direct_async_func_ids(program);

    for func in &mut program.functions {
        let num_blocks = func.blocks.len();
        if num_blocks == 0 {
            continue;
        }

        // Phase 1: the blocks a call's result flows through to `Return`
        // with no work on the way.
        let return_tails = return_tail_blocks(func);

        // Phase 2: promote eligible Call → TailCall.
        for idx in 0..num_blocks {
            let should_promote =
                if let LirTerminator::Call { dst, cont, yield_cont, kind, .. } =
                    &func.blocks[idx].terminator
                {
                    let cont_idx = cont.0 as usize;
                    yield_cont.is_none()
                        && cont_idx < num_blocks
                        && return_tails.contains(cont)
                        && func.blocks[cont_idx].params == [*dst]
                        && matches!(
                            kind,
                            CallKind::Direct { .. }
                                | CallKind::DirectClosure { .. }
                                | CallKind::DirectExtern { .. }
                        )
                        // @KI-232: a local call that may yield is a tail call
                        // too. Its continuation would only return the result,
                        // so on a yield the callee's sentinel is what this
                        // frame returns anyway, and keeping the frame left one
                        // more pending continuation per call: a loop that
                        // performs each turn took time growing with the square
                        // of its turns. Another module's suspending function
                        // is still called from a frame of its own.
                        && !(matches!(kind, CallKind::DirectExtern { .. })
                            && call_kind_is_direct_async(kind, &async_funcs))
                } else {
                    false
                };

            if should_promote {
                let old =
                    std::mem::replace(&mut func.blocks[idx].terminator, LirTerminator::Unreachable);
                if let LirTerminator::Call { func: call_func, args, kind, .. } = old {
                    func.blocks[idx].terminator =
                        LirTerminator::TailCall { func: call_func, args, kind };
                }
            }
        }
    }
}

thread_local! {
    /// The lambdas the program's simplifier inlined (proposal 0188 S9c), for
    /// the lowering in progress on this thread.
    static INLINE_SITES: std::cell::RefCell<Vec<crate::core::InlineSite>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Makes `sites` the inlined lambdas while `lower` runs.
fn with_inline_sites<R>(sites: &[crate::core::InlineSite], lower: impl FnOnce() -> R) -> R {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            INLINE_SITES.with(|slot| slot.borrow_mut().clear());
        }
    }
    INLINE_SITES.with(|slot| *slot.borrow_mut() = sites.to_vec());
    let _reset = Reset;
    lower()
}

fn span_within(
    inner: crate::diagnostics::position::Span,
    outer: crate::diagnostics::position::Span,
) -> bool {
    let at = |p: crate::diagnostics::position::Position| (p.line, p.column);
    at(outer.start) <= at(inner.start) && at(inner.end) <= at(outer.end)
}

/// The innermost inlined lambda holding `span`, for the function being
/// lowered: a lambda inlined into it, not one the function itself is part of
/// (`own`, a closure's lambda, inside an inlined one).
fn inlined_lambda_of(
    span: crate::diagnostics::position::Span,
    own: Option<crate::diagnostics::position::Span>,
) -> Option<crate::core::InlineSite> {
    INLINE_SITES.with(|sites| {
        sites
            .borrow()
            .iter()
            .filter(|site| own.is_none_or(|own| !span_within(own, site.lambda)))
            .filter(|site| span_within(span, site.lambda))
            .fold(None, |innermost: Option<&crate::core::InlineSite>, site| match innermost {
                Some(found) if !span_within(site.lambda, found.lambda) => Some(found),
                _ => Some(site),
            })
            .copied()
    })
}

// ── Per-function lowering context ────────────────────────────────────────────

/// Tracks state while lowering a single function body to LIR.
struct FnLower<'a> {
    /// Mapping from Core binder IDs to LIR variables.
    env: HashMap<CoreBinderId, LirVar>,
    /// Closures created lazily for top-level functions used as values, keyed by
    /// the block that created them.
    ///
    /// These cannot go in `env`: it is function-scoped, so a sibling block —
    /// another match arm — would reuse an SSA value it does not dominate, and
    /// LLVM rejects the module ("Instruction does not dominate all uses").
    /// Keying on the block keeps the dedup within one block, where reuse is
    /// always dominated.
    block_func_closures: HashMap<(usize, CoreBinderId), LirVar>,
    /// The function being built.
    func: LirFunction,
    /// Index of the currently active block.
    current_block: usize,
    /// Reference to the program-level string pool.
    program: &'a mut LirProgram,
    /// Optional interner for resolving Symbol → string names.
    interner: Option<&'a Interner>,
    /// Optional mapping from function name → VM global index for imported functions.
    globals_map: Option<&'a HashMap<String, usize>>,
    /// Optional mapping from imported source-level name to the linked native
    /// symbol to use for cross-module calls/closures.
    extern_symbols: Option<&'a HashMap<String, ImportedNativeSymbol>>,
    /// Tracks LIR variables that were produced by GetGlobal, mapping to their
    /// function name.  Used by the App handler to intercept closure calls to
    /// known library functions and emit PrimCall instead.
    global_var_names: HashMap<LirVar, String>,
    /// Maps bare function Identifier → list of CoreBinderIds.
    /// Used for MemberAccess resolution when globals_map is None (LLVM path).
    name_binder_map: &'a HashMap<crate::syntax::Identifier, Vec<CoreBinderId>>,
    /// Maps LirVar → LirFuncId for variables produced by MakeClosure with
    /// no captures (top-level function references).  Used to detect known
    /// calls and emit CallKind::Direct.
    direct_func_vars: HashMap<LirVar, LirFuncId>,
    /// Maps closure vars produced by MakeClosure to a known nested function id
    /// and the capture vars baked into that closure. Used to bypass closure
    /// dispatch for local recursive calls on the native path.
    direct_closure_vars: HashMap<LirVar, KnownClosureTarget>,
    /// The `resume` of the clause this function is, when its handle runs it
    /// in place. @KI-247: a call of it is lowered as the value it resumes
    /// with, and a write of the state it resumes with.
    in_place_resume: Option<CoreBinderId>,
    /// Maps CoreBinderId → LirFuncId for top-level functions.
    binder_func_id_map: &'a HashMap<CoreBinderId, LirFuncId>,
    /// Maps CoreBinderId → module-qualified name.
    qualified_names: &'a HashMap<CoreBinderId, String>,
    /// Maps CoreBinderId → top-level non-function rhs so native lowering can
    /// use the value directly instead of fabricating a closure placeholder.
    top_level_value_map: &'a HashMap<CoreBinderId, TopLevelValue<'a>>,
    /// Maps a TagBool destination to its raw i1 source.  When UntagBool is
    /// emitted on a variable in this map, we emit Copy instead of the
    /// full untag, eliminating the TagBool→UntagBool round-trip (Phase 6,
    /// Proposal 0140).
    bool_raw_source: HashMap<LirVar, LirVar>,
    /// The value of each Int literal lowered here, so a raw position can
    /// take a raw constant in place of the uniform one.
    lit_ints: HashMap<LirVar, i64>,
    /// The same for Float literals (proposal 0210).
    lit_floats: HashMap<LirVar, f64>,
    /// The raw word the expression being lowered gives, if it gives one: the
    /// right side of an `IntRep` or `FloatRep` let, and the tails it reaches.
    /// Taken on entry by each expression; only tail positions pass it on.
    want_raw: Option<RawKind>,
    /// Whether an `IntRep` binder is a raw word here. Only Aether programs,
    /// which explicit_boxing has made explicit, have them; dictionaries,
    /// which it skips, and the Core-to-LIR path keep every Int tagged.
    raw_ints_enabled: bool,
    /// Effects currently handled by a parameterized handler. Native lowering
    /// must use the yield path for these even when FLUX_YIELD_CHECKS is off,
    /// because the direct identity-resume fallback has no state slot.
    active_parameterized_effects: HashSet<Identifier>,
    /// The evidence of each `handle` whose body is being lowered, innermost
    /// last: a call in the body that unwinds releases them.
    handle_evidence: Vec<LirVar>,
    /// Effects that have any parameterized handler in the whole program.
    /// Helper functions called from those handlers are lowered outside the
    /// handler's lexical body, so they need this broader guard too.
    parameterized_effects_in_program: &'a HashSet<Identifier>,
    /// True when this lowered function's source effect row includes Async.
    async_indirect_calls: bool,
    /// The source position of the expression being lowered, stamped on each
    /// instruction emitted for it (proposal 0188 S5).
    current_loc: LirLoc,
    /// Where a lambda being lowered is made: the place of the code around
    /// it, not the lambda's own, so a breakpoint on the lambda's first line
    /// stops in the lambda only.
    lambda_site: Option<LirLoc>,
    /// For a closure, its lambda's span: an inlined lambda holding it is not
    /// inlined into this function (proposal 0188 S9c).
    scope: Option<crate::diagnostics::position::Span>,
    /// The span of the lambda being lowered, for its function's `scope`.
    lambda_span: Option<crate::diagnostics::position::Span>,
    /// The position of the last expression lowered: where a `return`
    /// happens, once the function's body is done.
    last_loc: LirLoc,
    /// The source name and representation of each binder bound here, so
    /// that a closure made here can name what it captures (0188 S6).
    binder_names: HashMap<CoreBinderId, (String, crate::core::FluxRep)>,
    /// The variables `FLUX_AETHER_FAULT` takes the Dups or Drops of (a test
    /// hook).
    faulted_vars: HashSet<LirVar>,
    /// The cells whose unique path is being lowered. Drop specialization
    /// already released the fields such a cell was not handed, so a reuse of
    /// one writes over the rest.
    unique_cells: Vec<CoreBinderId>,
    /// Whether nothing in this function can yield (Aether's `cannot_yield`).
    // @KI-257: then a cell in `unique_cells` is still unique when its arm
    // reuses it, so the reuse writes in place without testing again.
    cannot_yield: bool,
    /// The fields of each matched cell that its arm only tested against a
    /// nullary constructor, which drop specialization leaves unnamed.
    // @KI-257: the cell still owns them, and such a field can be a counted
    // cell the runtime built, so a unique path releases them.
    tested_fields: HashMap<LirVar, Vec<LirVar>>,
}

struct FnLowerCtx<'a> {
    program: &'a mut LirProgram,
    interner: Option<&'a Interner>,
    globals_map: Option<&'a HashMap<String, usize>>,
    extern_symbols: Option<&'a HashMap<String, ImportedNativeSymbol>>,
    name_binder_map: &'a HashMap<crate::syntax::Identifier, Vec<CoreBinderId>>,
    binder_func_id_map: &'a HashMap<CoreBinderId, LirFuncId>,
    qualified_names: &'a HashMap<CoreBinderId, String>,
    top_level_value_map: &'a HashMap<CoreBinderId, TopLevelValue<'a>>,
    /// See `FnLower::raw_ints_enabled`.
    raw_ints_enabled: bool,
    parameterized_effects_in_program: &'a HashSet<Identifier>,
    async_indirect_calls: bool,
}

impl<'a> FnLower<'a> {
    fn new(name: String, id: LirFuncId, qualified_name: String, ctx: FnLowerCtx<'a>) -> Self {
        let debug = Some(LirFnDebug {
            kind: LirFnKind::Named(qualified_name.clone()),
            loc: LirLoc::NONE,
            artificial: false,
            vars: Vec::new(),
            inline_sites: Vec::new(),
        });
        let entry_block = LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(0),
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Unreachable, // placeholder
        };
        Self {
            env: HashMap::new(),
            block_func_closures: HashMap::new(),
            func: LirFunction {
                debug,
                name,
                id,
                qualified_name,
                is_dict_def: false,
                params: Vec::new(),
                blocks: vec![entry_block],
                next_var: 0,
                capture_vars: Vec::new(),
                param_reps: Vec::new(),
                raw_words: std::collections::HashMap::new(),
                raw_result: None,
                is_worker: false,
                result_rep: crate::core::FluxRep::TaggedRep,
            },
            current_block: 0,
            program: ctx.program,
            interner: ctx.interner,
            global_var_names: HashMap::new(),
            globals_map: ctx.globals_map,
            extern_symbols: ctx.extern_symbols,
            name_binder_map: ctx.name_binder_map,
            direct_func_vars: HashMap::new(),
            direct_closure_vars: HashMap::new(),
            in_place_resume: None,
            binder_func_id_map: ctx.binder_func_id_map,
            qualified_names: ctx.qualified_names,
            top_level_value_map: ctx.top_level_value_map,
            raw_ints_enabled: ctx.raw_ints_enabled,
            lit_ints: HashMap::new(),
            lit_floats: HashMap::new(),
            want_raw: None,
            bool_raw_source: HashMap::new(),
            active_parameterized_effects: HashSet::new(),
            handle_evidence: Vec::new(),
            parameterized_effects_in_program: ctx.parameterized_effects_in_program,
            async_indirect_calls: ctx.async_indirect_calls,
            current_loc: LirLoc::NONE,
            lambda_site: None,
            scope: None,
            lambda_span: None,
            last_loc: LirLoc::NONE,
            binder_names: HashMap::new(),
            faulted_vars: HashSet::new(),
            unique_cells: Vec::new(),
            cannot_yield: false,
            tested_fields: HashMap::new(),
        }
    }

    /// Resolve an Identifier (Symbol) to a string name.
    /// Falls back to the numeric symbol ID if no interner is available or
    /// if the symbol is synthetic (not in the interner's string table).
    fn resolve_name(&self, name: crate::syntax::Identifier) -> String {
        if let Some(interner) = self.interner {
            interner
                .try_resolve(name)
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("sym_{}", name.as_u32()))
        } else {
            format!("ctor_{}", name)
        }
    }

    /// The tag of the effect or operation `name`, as a tagged integer.
    fn effect_tag_const(&self, name: Identifier) -> LirConst {
        LirConst::Tagged(crate::lir::nanbox_tag_int(effect_tag(&self.resolve_name(name))))
    }

    fn resolve_external_symbol(&self, source_name: &str) -> Option<ImportedNativeSymbol> {
        self.extern_symbols.and_then(|symbols| symbols.get(source_name).cloned())
    }

    /// Resolve an explicitly qualified imported member by its source-level
    /// module binding (for example, `Json.as_string`). This lookup is
    /// authoritative: a same-named local binder must not capture a qualified
    /// access before the imported symbol gets a chance to resolve.
    fn resolve_qualified_external_symbol(
        &self,
        object: crate::syntax::Identifier,
        member: crate::syntax::Identifier,
    ) -> Option<ImportedNativeSymbol> {
        let qualified = format!("{}.{}", self.resolve_name(object), self.resolve_name(member));
        self.resolve_external_symbol(&qualified)
    }

    /// Emits the primitive the imported function `callee` is, if a call with
    /// `args` can be replaced by it.
    // @KI-283: the call went through the library's one-line function.
    fn emit_inline_read(
        &mut self,
        callee: &ImportedNativeSymbol,
        args: &[LirVar],
    ) -> Option<LirVar> {
        let op = callee.inline_read.filter(|_| callee.arity == args.len())?;
        let dst = self.fresh_var();
        self.emit(LirInstr::PrimCall { dst: Some(dst), op, args: args.to_vec() });
        Some(dst)
    }

    fn emit_extern_value_getter(&mut self, symbol: String) -> LirVar {
        let cont_idx = self.new_block();
        let cont_id = BlockId(cont_idx as u32);
        let result = self.fresh_var();
        self.func.blocks[cont_idx].params.push(result);

        let dummy = self.fresh_var();
        self.emit(LirInstr::Const { dst: dummy, value: LirConst::None });
        self.set_terminator(LirTerminator::Call {
            dst: result,
            func: dummy,
            args: Vec::new(),
            cont: cont_id,
            kind: CallKind::DirectExtern { symbol },
            suppress_yield_check: false,
            yield_cont: None,
            held: None,
        });
        self.switch_to_block(cont_idx);
        result
    }

    /// In merged native mode, duplicate bare names from different modules can
    /// carry the wrong binder. Prefer a sibling function from the current
    /// module when the qualified name matches exactly.
    fn prefer_same_module_binder(
        &self,
        binder: CoreBinderId,
        name: crate::syntax::Identifier,
    ) -> CoreBinderId {
        let Some(candidates) = self.name_binder_map.get(&name) else {
            return binder;
        };
        if candidates.len() <= 1 {
            return binder;
        }
        candidates
            .iter()
            .find(|bid| self.is_same_module_candidate(**bid, name))
            .copied()
            .unwrap_or(binder)
    }

    fn preferred_top_level_binders(&self, name: crate::syntax::Identifier) -> Vec<CoreBinderId> {
        let Some(candidates) = self.name_binder_map.get(&name) else {
            return Vec::new();
        };
        if candidates.len() <= 1 {
            return candidates.clone();
        }
        let mut ordered = candidates.clone();
        if let Some(pos) = ordered.iter().position(|bid| self.is_same_module_candidate(*bid, name))
        {
            let preferred = ordered.remove(pos);
            ordered.insert(0, preferred);
        }
        ordered
    }

    fn direct_same_module_func_for_name(
        &self,
        name: crate::syntax::Identifier,
    ) -> Option<(LirFuncId, CoreBinderId)> {
        if self.globals_map.is_some() {
            return None;
        }
        for binder in self.preferred_top_level_binders(name) {
            if let Some(&func_id) = self.binder_func_id_map.get(&binder) {
                return Some((func_id, binder));
            }
        }
        None
    }

    fn is_same_module_candidate(
        &self,
        binder: CoreBinderId,
        name: crate::syntax::Identifier,
    ) -> bool {
        let Some(candidate_qname) = self.qualified_names.get(&binder) else {
            return false;
        };
        let expected_name = self.resolve_name(name);
        let expected_suffix = format!("_{expected_name}");
        let Some(candidate_module) = candidate_qname.strip_suffix(&expected_suffix) else {
            return false;
        };
        self.func.qualified_name.starts_with(candidate_module)
    }

    /// Allocate a fresh LIR variable.
    fn fresh_var(&mut self) -> LirVar {
        self.func.fresh_var()
    }

    /// Emit an instruction into the current block.
    fn emit(&mut self, instr: LirInstr) {
        let faulted = match &instr {
            LirInstr::Dup { val } => Some((AetherFault::SkipDup, val)),
            LirInstr::Drop { val } | LirInstr::FreeShell { val } => {
                Some((AetherFault::SkipDrop, val))
            }
            _ => None,
        };
        if let Some((kind, val)) = faulted
            && aether_fault_target().is_some_and(|(target, _)| target == kind)
            && self.faulted_vars.contains(val)
        {
            return;
        }
        // Phase 6 (Proposal 0140): track TagBool producers and elide
        // UntagBool when the source was a TagBool — the raw i1 value
        // can be used directly, avoiding the tag→untag round-trip.
        match &instr {
            LirInstr::TagBool { dst, raw } => {
                self.bool_raw_source.insert(*dst, *raw);
            }
            LirInstr::UntagBool { dst, val } => {
                if let Some(&raw) = self.bool_raw_source.get(val) {
                    self.push_instr(LirInstr::Copy { dst: *dst, src: raw });
                    return;
                }
            }
            _ => {}
        }
        self.push_instr(instr);
    }

    /// Appends `instr` to the current block, with the current location.
    fn push_instr(&mut self, instr: LirInstr) {
        let loc = match instr {
            LirInstr::MakeClosure { .. } => self.lambda_site.take().unwrap_or(self.current_loc),
            _ => self.current_loc,
        };
        let block = &mut self.func.blocks[self.current_block];
        if !loc.is_none() || !block.locs.is_empty() {
            block.locs.resize(block.instrs.len(), LirLoc::NONE);
            block.locs.push(loc);
        }
        block.instrs.push(instr);
    }

    /// Set the terminator of the current block.
    fn set_terminator(&mut self, term: LirTerminator) {
        // A return comes after the body's last expression, not at the
        // function's own line. A return where branches join (after a
        // `match` or an `if`) belongs to no one branch: it is at line 0, or
        // a breakpoint on the last branch would stop for every branch.
        let joined = !self.func.blocks[self.current_block].params.is_empty();
        let loc = match term {
            LirTerminator::Return(_) if joined => LirLoc::NONE,
            LirTerminator::Return(_) if !self.last_loc.is_none() => self.last_loc,
            _ => self.current_loc,
        };
        // A call may yield, and `cont_split` then carries what is live past
        // it in the continuation's closure, as uniform words. A raw i1 must
        // not stand in for its Bool there, so an untag after a call untags.
        if matches!(term, LirTerminator::Call { .. }) {
            self.bool_raw_source.clear();
        }
        let block = &mut self.func.blocks[self.current_block];
        block.terminator = term;
        block.term_loc = loc;
    }

    /// Says what a debugger calls this function and where it is.
    /// A lambda with no source position was made by the compiler, such as a
    /// handle body's own frame, so the debugger hides it.
    fn mark_compiler_made_lambda(&mut self) {
        if self.scope.is_some_and(|span| span.start.line == 0)
            && let Some(debug) = &mut self.func.debug
        {
            debug.artificial = true;
        }
    }

    fn place(&mut self, kind: LirFnKind, loc: LirLoc) {
        self.current_loc = loc;
        let (vars, inline_sites) = self
            .func
            .debug
            .take()
            .map(|debug| (debug.vars, debug.inline_sites))
            .unwrap_or_default();
        self.func.debug = Some(LirFnDebug { kind, loc, artificial: false, vars, inline_sites });
    }

    /// A source name, as written.
    fn name_of(&self, name: Identifier) -> String {
        self.interner
            .and_then(|interner| interner.try_resolve(name))
            .map(str::to_string)
            .unwrap_or_else(|| format!("{name:?}"))
    }

    /// Lowers `body` with `loc` as the current location, then restores it.
    fn at_loc<T>(&mut self, loc: LirLoc, body: impl FnOnce(&mut Self) -> T) -> T {
        let saved = std::mem::replace(&mut self.current_loc, loc);
        if !loc.is_none() {
            self.last_loc = loc;
        }
        let result = body(self);
        self.current_loc = saved;
        result
    }

    fn suppress_yield_check_for_calls_into_block(&mut self, target: BlockId) {
        suppress_yield_check_for_calls_into_block(&mut self.func.blocks, target);
    }

    /// Copy `val` into the first parameter of `target_block` (SSA phi-node bridging).
    fn emit_copy_to_join_param(&mut self, val: LirVar, target_block: BlockId) {
        let target_idx = target_block.0 as usize;
        if let Some(&param) = self.func.blocks[target_idx].params.first() {
            // Every arm gives the join's word: raw for a raw join.
            let val = self.as_rep(val, self.raw_kind(param));
            self.emit(LirInstr::Copy { dst: param, src: val });
        }
    }

    /// Create a new block and return its index.
    fn new_block(&mut self) -> usize {
        let id = BlockId(self.func.blocks.len() as u32);
        self.func.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id,
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Unreachable,
        });
        self.func.blocks.len() - 1
    }

    /// Switch to emitting into a different block.
    fn switch_to_block(&mut self, block_idx: usize) {
        self.current_block = block_idx;
    }

    /// Bind a Core binder to a LIR variable.
    fn bind(&mut self, binder: CoreBinderId, var: LirVar) {
        self.env.insert(binder, var);
    }

    /// Binds a source variable, and records it for a debugger.
    fn bind_source(&mut self, binder: &CoreBinder, var: LirVar, kind: LirVarKind) {
        self.bind(binder.id, var);
        let Some(name) = self
            .interner
            .and_then(|interner| interner.try_resolve(binder.name))
            .map(str::to_string)
        else {
            return;
        };
        let rep = match (self.raw_kind(var), binder.rep.raw_kind()) {
            (Some(kind), _) => kind.rep(),
            (None, Some(kind)) => kind.uniform_rep(),
            (None, None) => binder.rep,
        };
        if aether_fault_target().is_some_and(|(_, target)| target == name) {
            self.faulted_vars.insert(var);
        }
        self.binder_names.insert(binder.id, (name.clone(), rep));
        self.record_var(var, name, kind, rep);
    }

    /// Binds explicit boxing's unboxed copy of a variable, which keeps the
    /// variable's name. The debugger already shows the variable it copies,
    /// so it gets no second entry of that name.
    // @KI-256: a worker takes more Ints raw, so its callers unbox more
    // parameters, and each one showed up twice in a debugger.
    fn bind_unboxed(&mut self, binder: &CoreBinder, var: LirVar) {
        self.bind(binder.id, var);
        if let Some(name) =
            self.interner.and_then(|interner| interner.try_resolve(binder.name)).map(str::to_string)
        {
            let rep = self.raw_kind(var).map_or(binder.rep, RawKind::rep);
            self.binder_names.insert(binder.id, (name, rep));
        }
    }

    /// Binds a parameter. The emitter takes its representation from
    /// `param_reps`.
    fn bind_param(&mut self, binder: &CoreBinder, var: LirVar) {
        self.bind_source(binder, var, LirVarKind::Param);
    }

    /// Binds a variable captured from the enclosing function, named as it
    /// was there.
    fn bind_captured(
        &mut self,
        binder: CoreBinderId,
        var: LirVar,
        outer: &HashMap<CoreBinderId, (String, crate::core::FluxRep)>,
    ) {
        self.bind(binder, var);
        if let Some((name, rep)) = outer.get(&binder).cloned() {
            self.binder_names.insert(binder, (name.clone(), rep));
            self.record_var(var, name, LirVarKind::Captured, rep);
        }
    }

    fn record_var(
        &mut self,
        var: LirVar,
        name: String,
        kind: LirVarKind,
        rep: crate::core::FluxRep,
    ) {
        let loc = self.current_loc;
        if let Some(debug) = self.func.debug.as_mut() {
            debug.vars.push(LirVarBinder { var, name, kind, loc, rep });
        }
    }

    /// The closure for a top-level function used as a value in this block. It
    /// captures nothing, so it is a static object that no use copies or
    /// releases, and the block names it once.
    fn func_closure_in_block(&mut self, binder: CoreBinderId, func_id: LirFuncId) -> LirVar {
        if let Some(&var) = self.block_func_closures.get(&(self.current_block, binder)) {
            return var;
        }
        let var = self.fresh_var();
        self.emit(LirInstr::MakeClosure { dst: var, func_id, captures: Vec::new() });
        self.block_func_closures.insert((self.current_block, binder), var);
        self.direct_func_vars.insert(var, func_id);
        var
    }

    /// Look up a Core binder, returning its LIR variable.
    fn lookup(&self, binder: CoreBinderId) -> LirVar {
        *self
            .env
            .get(&binder)
            .unwrap_or_else(|| panic!("LIR lower: unbound CoreBinderId({})", binder.0))
    }

    // ── Expression lowering ──────────────────────────────────────────

    /// Lower a `CoreExpr` and return the `LirVar` holding the result.
    /// The result is a uniform word unless it is marked raw (`is_raw`).
    /// The location of a node with `span`: its own, with the inlined lambda
    /// it belongs to, if any, or, for a node the compiler made without one,
    /// the enclosing node's.
    fn located(&mut self, span: crate::diagnostics::position::Span, enclosing: LirLoc) -> LirLoc {
        let loc = LirLoc::from_span(span);
        if loc.is_none() {
            return enclosing;
        }
        LirLoc { inlined: self.inline_site(span), ..loc }
    }

    /// A literal is placed where the expression using it is, when that is on
    /// its line: building `true` for `resume(true)` is part of the call, and
    /// a debugger stopping on the line stops at the call, not at `true`.
    fn literal_loc(&mut self, span: crate::diagnostics::position::Span) -> LirLoc {
        let own = self.located(span, self.current_loc);
        let user = self.current_loc;
        if !user.is_none() && user.line == own.line && user.inlined == own.inlined {
            user
        } else {
            own
        }
    }

    /// The function's number for the inlined lambda holding `span`, adding
    /// it, and the lambdas its call is inlined in, to the function's sites.
    fn inline_site(&mut self, span: crate::diagnostics::position::Span) -> u32 {
        let Some(site) = inlined_lambda_of(span, self.scope) else {
            return 0;
        };
        let call = self.located(site.call, LirLoc::NONE);
        let site = LirInlineSite { lambda: LirLoc::from_span(site.lambda), call };
        let Some(debug) = self.func.debug.as_mut() else {
            return 0;
        };
        let index = match debug.inline_sites.iter().position(|known| *known == site) {
            Some(index) => index,
            None => {
                debug.inline_sites.push(site);
                debug.inline_sites.len() - 1
            }
        };
        index as u32 + 1
    }

    fn lower_expr(&mut self, expr: &CoreExpr) -> LirVar {
        if matches!(expr, CoreExpr::Lam { .. }) {
            self.lambda_site = Some(self.current_loc);
            self.lambda_span = Some(expr.span());
        }
        let loc = match expr {
            CoreExpr::Lit(_, span) => self.literal_loc(*span),
            _ => self.located(expr.span(), self.current_loc),
        };
        self.at_loc(loc, |lower| lower.lower_expr_here(expr))
    }

    fn lower_top_level_value(&mut self, value: TopLevelValue<'_>) -> LirVar {
        match value {
            TopLevelValue::Core(expr) => self.lower_expr(expr),
            TopLevelValue::Planned(expr) => self.lower_expr_aether(expr),
        }
    }

    fn lower_expr_here(&mut self, expr: &CoreExpr) -> LirVar {
        match expr {
            CoreExpr::Lit(lit, _span) => self.lower_lit(lit),

            CoreExpr::Var { var, .. } => {
                if let Some(raw_binder) = var.binder {
                    let binder = self.prefer_same_module_binder(raw_binder, var.name);
                    // Top-level pure values should lower as values on the
                    // native path, not as fabricated closure objects.
                    // Prefer them over any cached env entry so repeated uses
                    // of imported dictionaries/constants cannot be polluted by
                    // later local bindings.
                    if let Some(&value) = self.top_level_value_map.get(&binder) {
                        let lowered = self.lower_top_level_value(value);
                        self.bind(binder, lowered);
                        return lowered;
                    }
                    // Check env next (locals, parameters, letrec bindings).
                    if let Some(&v) = self.env.get(&binder) {
                        return v;
                    }
                    // Not in env — check if it's a top-level function.
                    // Create a closure lazily (only when used as a value).
                    if let Some(&func_id) = self.binder_func_id_map.get(&binder) {
                        return self.func_closure_in_block(binder, func_id);
                    }
                    // Fallback: emit None for unknown binders.
                    let dst = self.fresh_var();
                    self.emit(LirInstr::Const { dst, value: LirConst::None });
                    dst
                } else if let Some(globals) = self.globals_map {
                    // External variable — resolve name and check the globals map.
                    let name = self.resolve_name(var.name);
                    for binder in self.preferred_top_level_binders(var.name) {
                        if let Some(&lir_var) = self.env.get(&binder) {
                            return lir_var;
                        }
                        if let Some(&value) = self.top_level_value_map.get(&binder) {
                            let lowered = self.lower_top_level_value(value);
                            self.bind(binder, lowered);
                            return lowered;
                        }
                        if let Some(&func_id) = self.binder_func_id_map.get(&binder) {
                            return self.func_closure_in_block(binder, func_id);
                        }
                    }
                    if let Some(&global_idx) = globals.get(&name) {
                        let dst = self.fresh_var();
                        self.emit(LirInstr::GetGlobal { dst, global_idx });
                        self.global_var_names.insert(dst, name);
                        dst
                    } else {
                        // Unknown external — emit None placeholder.
                        let dst = self.fresh_var();
                        self.emit(LirInstr::Const { dst, value: LirConst::None });
                        dst
                    }
                } else {
                    // No globals map (LLVM native path).
                    // Check if this unbound name is a known ADT constructor
                    // (zero-field constructors like Dir.Up appear as unbound Vars).
                    let name = self.resolve_name(var.name);
                    if let Some(extern_symbol) = self.resolve_external_symbol(&name)
                        && extern_symbol.is_value
                    {
                        return self.emit_extern_value_getter(extern_symbol.symbol);
                    }
                    if self.program.constructors.contains(&name) {
                        let dst = self.fresh_var();
                        self.emit(LirInstr::MakeCtor {
                            dst,
                            ctor_tag: constructor_tag(&name),
                            ctor_name: Some(name),
                            fields: Vec::new(),
                            raw: 0,
                        });
                        dst
                    } else if let Some(binders) = self.name_binder_map.get(&var.name) {
                        // Check if it's a top-level function reference.
                        for &bid in binders {
                            if let Some(&value) = self.top_level_value_map.get(&bid) {
                                let lowered = self.lower_top_level_value(value);
                                self.bind(bid, lowered);
                                return lowered;
                            }
                            if let Some(&lir_var) = self.env.get(&bid) {
                                return lir_var;
                            }
                            if let Some(&func_id) = self.binder_func_id_map.get(&bid) {
                                return self.func_closure_in_block(bid, func_id);
                            }
                        }
                        let dst = self.fresh_var();
                        self.emit(LirInstr::Const { dst, value: LirConst::None });
                        dst
                    } else if let Some(extern_fn) = self.resolve_external_symbol(&name) {
                        let dst = self.fresh_var();
                        self.emit(LirInstr::MakeExternClosure {
                            dst,
                            symbol: extern_fn.symbol,
                            arity: extern_fn.arity,
                        });
                        dst
                    } else {
                        let dst = self.fresh_var();
                        self.emit(LirInstr::Const { dst, value: LirConst::None });
                        dst
                    }
                }
            }

            CoreExpr::Let { var, rhs, body, .. } => {
                let rhs_var = self.lower_expr(rhs);
                self.bind(var.id, rhs_var);
                self.lower_expr(body)
            }

            CoreExpr::LetRecGroup { bindings, body, .. } => {
                // Sibling reconstruction for mutually recursive functions.
                //
                // All functions in the group share the same set of outer captures
                // (free vars that aren't group members). Each function reconstructs
                // siblings via MakeClosure(sibling_func_id, own_captures) — no
                // circular references.

                let group_binder_ids: HashSet<CoreBinderId> =
                    bindings.iter().map(|(b, _)| b.id).collect();

                // Collect per-binding info: (binder, rhs as Lam, free vars minus group)
                struct GroupEntry {
                    binder_id: CoreBinderId,
                    synthetic_id: LirFuncId,
                    func_idx: usize,
                    outer_captures: Vec<(CoreBinderId, LirVar)>,
                }
                let mut entries: Vec<GroupEntry> = Vec::new();

                // Compute shared outer captures (union of all free vars minus group members).
                let mut all_outer_capture_ids: Vec<CoreBinderId> = Vec::new();
                {
                    let mut seen = HashSet::new();
                    for (_, rhs) in bindings {
                        let free = collect_free_vars(rhs);
                        for id in free {
                            if !group_binder_ids.contains(&id) && seen.insert(id) {
                                all_outer_capture_ids.push(id);
                            }
                        }
                    }
                }

                let shared_outer_captures: Vec<(CoreBinderId, LirVar)> = all_outer_capture_ids
                    .iter()
                    .filter_map(|id| self.env.get(id).copied().map(|v| (*id, v)))
                    .collect();

                // Phase 1: Pre-assign synthetic func IDs and placeholder functions.
                let mut temp_program = std::mem::take(&mut *self.program);

                for (var, rhs) in bindings {
                    let synthetic_id = temp_program.alloc_synthetic_func_id();
                    let func_idx = temp_program.functions.len();
                    temp_program.functions.push(LirFunction {
                        debug: None,
                        name: format!("letrec_group_{}_placeholder", func_idx),
                        id: synthetic_id,
                        qualified_name: format!(
                            "{}_letrec_group_{}",
                            self.func.qualified_name, synthetic_id.0
                        ),
                        is_dict_def: false,
                        params: Vec::new(),
                        blocks: Vec::new(),
                        next_var: 0,
                        capture_vars: Vec::new(),
                        param_reps: Vec::new(),
                        raw_words: std::collections::HashMap::new(),
                        raw_result: None,
                        is_worker: false,
                        result_rep: match rhs.as_ref() {
                            CoreExpr::Lam { result_ty, .. } => {
                                lambda_result_rep(result_ty.as_ref())
                            }
                            _ => FluxRep::TaggedRep,
                        },
                    });
                    temp_program.func_index.insert(synthetic_id, func_idx);
                    entries.push(GroupEntry {
                        binder_id: var.id,
                        synthetic_id,
                        func_idx,
                        outer_captures: shared_outer_captures.clone(),
                    });
                }

                // Phase 2: Lower each function body with sibling reconstruction.
                for (i, (var, rhs)) in bindings.iter().enumerate() {
                    if let CoreExpr::Lam {
                        params, param_types, result_ty, body: lam_body, ..
                    } = rhs.as_ref()
                    {
                        let entry = &entries[i];
                        let letrec_qname = format!(
                            "{}_letrec_group_{}",
                            self.func.qualified_name, entry.synthetic_id.0
                        );
                        let func_name = format!("letrec_group_{}", entry.func_idx);

                        let mut inner = FnLower::new(
                            func_name,
                            entry.synthetic_id,
                            letrec_qname,
                            FnLowerCtx {
                                program: &mut temp_program,
                                interner: self.interner,
                                globals_map: self.globals_map,
                                extern_symbols: self.extern_symbols,
                                name_binder_map: self.name_binder_map,
                                binder_func_id_map: self.binder_func_id_map,
                                qualified_names: self.qualified_names,
                                top_level_value_map: self.top_level_value_map,
                                raw_ints_enabled: self.raw_ints_enabled,
                                parameterized_effects_in_program: self
                                    .parameterized_effects_in_program,
                                async_indirect_calls: self.async_indirect_calls,
                            },
                        );
                        inner.place(LirFnKind::Lambda, self.current_loc);
                        inner.scope = self.lambda_span;
                        inner.mark_compiler_made_lambda();

                        // Capture shared outer variables.
                        for &(binder_id, _) in &entry.outer_captures {
                            let inner_var = inner.fresh_var();
                            inner.func.capture_vars.push(inner_var);
                            inner.bind_captured(binder_id, inner_var, &self.binder_names);
                        }

                        // Self-reference via MakeClosure to own func_id.
                        let self_var = inner.fresh_var();
                        inner.emit(LirInstr::MakeClosure {
                            dst: self_var,
                            func_id: entry.synthetic_id,
                            captures: (0..entry.outer_captures.len())
                                .map(|ci| inner.func.capture_vars[ci])
                                .collect(),
                        });
                        inner.bind(var.id, self_var);

                        if entry.outer_captures.is_empty() {
                            inner.direct_func_vars.insert(self_var, entry.synthetic_id);
                        } else {
                            inner.direct_closure_vars.insert(
                                self_var,
                                KnownClosureTarget {
                                    func_id: entry.synthetic_id,
                                    captures: (0..entry.outer_captures.len())
                                        .map(|ci| inner.func.capture_vars[ci])
                                        .collect(),
                                },
                            );
                        }

                        // Sibling references via MakeClosure to sibling func_id.
                        for (j, entry_j) in entries.iter().enumerate() {
                            if j != i {
                                let sibling_var = inner.fresh_var();
                                inner.emit(LirInstr::MakeClosure {
                                    dst: sibling_var,
                                    func_id: entry_j.synthetic_id,
                                    captures: (0..entry.outer_captures.len())
                                        .map(|ci| inner.func.capture_vars[ci])
                                        .collect(),
                                });
                                inner.bind(entry_j.binder_id, sibling_var);
                                if !entry.outer_captures.is_empty() {
                                    inner.direct_closure_vars.insert(
                                        sibling_var,
                                        KnownClosureTarget {
                                            func_id: entry_j.synthetic_id,
                                            captures: (0..entry.outer_captures.len())
                                                .map(|ci| inner.func.capture_vars[ci])
                                                .collect(),
                                        },
                                    );
                                } else {
                                    inner
                                        .direct_func_vars
                                        .insert(sibling_var, entry_j.synthetic_id);
                                }
                            }
                        }

                        // Register parameters.
                        inner.func.result_rep = lambda_result_rep(result_ty.as_ref());

                        for (index, param) in params.iter().enumerate() {
                            let pv = inner.fresh_var();
                            inner.bind_param(param, pv);
                            inner.func.params.push(pv);
                            inner.func.param_reps.push(param_rep(
                                inner.raw_ints_enabled,
                                param,
                                param_types.get(index).and_then(|ty| ty.as_ref()),
                            ));
                        }

                        // Lower the body.
                        let result = inner.lower_expr(lam_body);
                        inner.set_terminator(LirTerminator::Return(result));
                        let inner_func = inner.func;

                        // Replace placeholder with actual function.
                        temp_program.functions[entry.func_idx] = inner_func;
                    } else {
                        // Non-lambda binding in group (rare): simple lower.
                        // Already have placeholder from Phase 1.
                    }
                }

                *self.program = temp_program;

                // Phase 3: Emit MakeClosure in outer context for each group member.
                let outer_capture_vars: Vec<LirVar> =
                    shared_outer_captures.iter().map(|&(_, v)| v).collect();
                for entry in &entries {
                    let dst = self.fresh_var();
                    let captures = outer_capture_vars.clone();
                    self.emit(LirInstr::MakeClosure {
                        dst,
                        func_id: entry.synthetic_id,
                        captures: captures.clone(),
                    });
                    self.bind(entry.binder_id, dst);
                    if !captures.is_empty() {
                        self.direct_closure_vars.insert(
                            dst,
                            KnownClosureTarget { func_id: entry.synthetic_id, captures },
                        );
                    } else {
                        self.direct_func_vars.insert(dst, entry.synthetic_id);
                    }
                }

                self.lower_expr(body)
            }

            CoreExpr::LetRec { var, rhs, body, .. } => {
                // For letrec where the RHS is a lambda (recursive function):
                // 1. Pre-assign a function index in the program
                // 2. Create a MakeClosure that the lambda body can reference
                // 3. The inner lambda sees itself via its own function index
                if let CoreExpr::Lam { params, param_types, result_ty, body: lam_body, .. } =
                    rhs.as_ref()
                {
                    let free = collect_free_vars(rhs);
                    let outer_captures: Vec<(CoreBinderId, LirVar)> = free
                        .iter()
                        .filter(|id| **id != var.id) // exclude self-reference
                        .filter_map(|id| self.env.get(id).copied().map(|v| (*id, v)))
                        .collect();

                    let mut temp_program = std::mem::take(&mut *self.program);

                    // Assign a synthetic LirFuncId for this letrec function.
                    let synthetic_id = temp_program.alloc_synthetic_func_id();
                    let letrec_qname =
                        format!("{}_letrec_{}", self.func.qualified_name, synthetic_id.0);

                    // Pre-assign function slot so self-recursion works.
                    let func_idx = temp_program.functions.len();
                    temp_program.functions.push(LirFunction {
                        debug: None,
                        name: format!("letrec_{}_placeholder", func_idx),
                        id: synthetic_id,
                        qualified_name: letrec_qname.clone(),
                        is_dict_def: false,
                        params: Vec::new(),
                        blocks: Vec::new(),
                        next_var: 0,
                        capture_vars: Vec::new(),
                        param_reps: Vec::new(),
                        raw_words: std::collections::HashMap::new(),
                        raw_result: None,
                        is_worker: false,
                        result_rep: lambda_result_rep(result_ty.as_ref()),
                    });
                    temp_program.func_index.insert(synthetic_id, func_idx);

                    let func_name = format!("letrec_{}", func_idx);
                    let mut inner = FnLower::new(
                        func_name,
                        synthetic_id,
                        letrec_qname,
                        FnLowerCtx {
                            program: &mut temp_program,
                            interner: self.interner,
                            globals_map: self.globals_map,
                            extern_symbols: self.extern_symbols,
                            name_binder_map: self.name_binder_map,
                            binder_func_id_map: self.binder_func_id_map,
                            qualified_names: self.qualified_names,
                            top_level_value_map: self.top_level_value_map,
                            raw_ints_enabled: self.raw_ints_enabled,
                            parameterized_effects_in_program: self.parameterized_effects_in_program,
                            async_indirect_calls: self.async_indirect_calls,
                        },
                    );
                    inner.place(LirFnKind::Lambda, self.current_loc);
                    inner.scope = self.lambda_span;
                    inner.mark_compiler_made_lambda();

                    // Capture outer variables.
                    for &(binder_id, _outer_var) in &outer_captures {
                        let inner_var = inner.fresh_var();
                        inner.func.capture_vars.push(inner_var);
                        inner.bind_captured(binder_id, inner_var, &self.binder_names);
                    }

                    // Self-reference: the letrec variable inside the lambda
                    // creates a MakeClosure to itself (same func_id).
                    let self_var = inner.fresh_var();
                    inner.emit(LirInstr::MakeClosure {
                        dst: self_var,
                        func_id: synthetic_id,
                        captures: (0..outer_captures.len())
                            .map(|i| inner.func.capture_vars[i])
                            .collect(),
                    });
                    inner.bind(var.id, self_var);

                    // Phase 8: For zero-capture LetRec functions, enable
                    // direct self-calls to bypass flux_call_closure overhead.
                    // Functions with captures use closure calling convention,
                    // so CallKind::Direct would be a convention mismatch.
                    if outer_captures.is_empty() {
                        inner.direct_func_vars.insert(self_var, synthetic_id);
                    } else {
                        inner.direct_closure_vars.insert(
                            self_var,
                            KnownClosureTarget {
                                func_id: synthetic_id,
                                captures: (0..outer_captures.len())
                                    .map(|i| inner.func.capture_vars[i])
                                    .collect(),
                            },
                        );
                    }

                    // Register parameters.
                    inner.func.result_rep = lambda_result_rep(result_ty.as_ref());

                    for (index, param) in params.iter().enumerate() {
                        let pv = inner.fresh_var();
                        inner.bind_param(param, pv);
                        inner.func.params.push(pv);
                        inner.func.param_reps.push(param_rep(
                            inner.raw_ints_enabled,
                            param,
                            param_types.get(index).and_then(|ty| ty.as_ref()),
                        ));
                    }

                    // Lower the body.
                    let result = inner.lower_expr(lam_body);
                    inner.set_terminator(LirTerminator::Return(result));
                    let inner_func = inner.func;

                    *self.program = temp_program;
                    // Replace the placeholder with the actual function.
                    self.program.functions[func_idx] = inner_func;

                    // Emit MakeClosure in the outer context.
                    let outer_capture_vars: Vec<LirVar> =
                        outer_captures.iter().map(|&(_, v)| v).collect();
                    let dst = self.fresh_var();
                    let captures = outer_capture_vars;
                    self.emit(LirInstr::MakeClosure {
                        dst,
                        func_id: synthetic_id,
                        captures: captures.clone(),
                    });
                    self.bind(var.id, dst);
                    if !captures.is_empty() {
                        self.direct_closure_vars
                            .insert(dst, KnownClosureTarget { func_id: synthetic_id, captures });
                    } else {
                        self.direct_func_vars.insert(dst, synthetic_id);
                    }
                    self.lower_expr(body)
                } else {
                    // Non-lambda letrec (rare): use placeholder approach.
                    let placeholder = self.fresh_var();
                    self.emit(LirInstr::Const { dst: placeholder, value: LirConst::None });
                    self.bind(var.id, placeholder);
                    let rhs_var = self.lower_expr(rhs);
                    self.bind(var.id, rhs_var);
                    self.lower_expr(body)
                }
            }

            CoreExpr::PrimOp { op, args, span } => self.lower_primop(*op, args, *span),

            CoreExpr::Lam { params, param_types, result_ty, body, .. } => {
                // Always create a nested LirFunction for lambdas.
                // Even non-capturing lambdas need to be callable via OpCall.
                let free = collect_free_vars(expr);
                let outer_captures: Vec<(CoreBinderId, LirVar)> = free
                    .iter()
                    .filter_map(|id| self.env.get(id).copied().map(|v| (*id, v)))
                    .collect();

                {
                    // Temporarily take the program so the inner FnLower can use it
                    // (Rust can't have two &mut borrows of self.program).
                    let mut temp_program = std::mem::take(&mut *self.program);

                    let synthetic_id = temp_program.alloc_synthetic_func_id();
                    let lambda_qname =
                        format!("{}_lambda_{}", self.func.qualified_name, synthetic_id.0);
                    let func_name = format!("closure_{}", temp_program.functions.len());
                    let mut inner = FnLower::new(
                        func_name,
                        synthetic_id,
                        lambda_qname,
                        FnLowerCtx {
                            program: &mut temp_program,
                            interner: self.interner,
                            globals_map: self.globals_map,
                            extern_symbols: self.extern_symbols,
                            name_binder_map: self.name_binder_map,
                            binder_func_id_map: self.binder_func_id_map,
                            qualified_names: self.qualified_names,
                            top_level_value_map: self.top_level_value_map,
                            raw_ints_enabled: self.raw_ints_enabled,
                            parameterized_effects_in_program: self.parameterized_effects_in_program,
                            async_indirect_calls: self.async_indirect_calls,
                        },
                    );
                    inner.place(LirFnKind::Lambda, self.current_loc);
                    inner.scope = self.lambda_span;
                    inner.mark_compiler_made_lambda();

                    // Map captured variables: create fresh LirVars inside the inner
                    // function, mark them as capture_vars (→ OpGetFree in emitter).
                    for &(binder_id, _outer_var) in &outer_captures {
                        let inner_var = inner.fresh_var();
                        inner.func.capture_vars.push(inner_var);
                        inner.bind_captured(binder_id, inner_var, &self.binder_names);
                    }

                    // Register parameters.
                    inner.func.result_rep = lambda_result_rep(result_ty.as_ref());

                    for (index, param) in params.iter().enumerate() {
                        let pv = inner.fresh_var();
                        inner.bind_param(param, pv);
                        inner.func.params.push(pv);
                        inner.func.param_reps.push(param_rep(
                            inner.raw_ints_enabled,
                            param,
                            param_types.get(index).and_then(|ty| ty.as_ref()),
                        ));
                    }

                    // Lower the body in the inner context.
                    let result = inner.lower_expr(body);
                    inner.set_terminator(LirTerminator::Return(result));

                    let inner_func = inner.func;

                    // Restore the program and add the inner function.
                    *self.program = temp_program;
                    self.program.push_function(inner_func);

                    // Emit MakeClosure in the outer context.
                    let outer_capture_vars: Vec<LirVar> =
                        outer_captures.iter().map(|&(_, v)| v).collect();
                    let dst = self.fresh_var();
                    self.emit(LirInstr::MakeClosure {
                        dst,
                        func_id: synthetic_id,
                        captures: outer_capture_vars,
                    });
                    dst
                }
            }

            CoreExpr::App { func, args, .. } => self.lower_call_expr(func, args),

            // ── Pattern matching (Phase 3) ────────────────────────────
            CoreExpr::Case { scrutinee, alts, .. } => self.lower_case(scrutinee, alts),

            // ── ADT / collection construction (Phase 3) ──────────────
            CoreExpr::Con { tag, fields, .. } => self.lower_con(tag, fields),

            CoreExpr::TyLam { expr, .. }
            | CoreExpr::TyApp { expr, .. }
            | CoreExpr::Typed { expr, .. } => self.lower_expr(expr),
            CoreExpr::Return { value, .. } => {
                // Early return from function — emit Return terminator.
                let val = self.lower_expr(value);
                self.set_terminator(LirTerminator::Return(val));
                // Create a new unreachable block for any dead code after the return.
                let dead_idx = self.new_block();
                self.switch_to_block(dead_idx);
                val
            }

            CoreExpr::MemberAccess { object, member, .. } => {
                // Qualified member access (e.g. Array.sort, T.hello).
                //
                // Resolution strategy:
                // 1. If globals_map is available (bytecode VM path), look up
                //    the qualified/unqualified name in the globals table.
                // 2. If no globals_map (LLVM native path), check if the member
                //    has a binder registered in the env (from pre-registered
                //    top-level binders).  This handles cross-module references
                //    in the merged program.
                // 3. Fallback: lower the object expression.

                if let Some(globals) = self.globals_map {
                    let member_str = self.resolve_name(*member);
                    // Try resolving with the object's name as prefix.
                    let qualified = if let CoreExpr::Var { var, .. } = object.as_ref() {
                        let obj_name = self.resolve_name(var.name);
                        Some(format!("{obj_name}.{member_str}"))
                    } else {
                        None
                    };
                    if let Some(ref qname) = qualified
                        && let Some(&global_idx) = globals.get(qname.as_str())
                    {
                        let dst = self.fresh_var();
                        self.emit(LirInstr::GetGlobal { dst, global_idx });
                        self.global_var_names.insert(dst, member_str.clone());
                        return dst;
                    }
                    // Try just the member name (unqualified).
                    if let Some(&global_idx) = globals.get(&member_str) {
                        let dst = self.fresh_var();
                        self.emit(LirInstr::GetGlobal { dst, global_idx });
                        self.global_var_names.insert(dst, member_str.clone());
                        return dst;
                    }
                }

                // An explicitly qualified imported member is authoritative.
                // Resolve it before the bare-name binder map so a local
                // `as_string` cannot capture `Json.as_string` in native mode.
                if let CoreExpr::Var { var, .. } = object.as_ref()
                    && let Some(extern_fn) =
                        self.resolve_qualified_external_symbol(var.name, *member)
                {
                    if extern_fn.is_value {
                        return self.emit_extern_value_getter(extern_fn.symbol);
                    }
                    let dst = self.fresh_var();
                    self.emit(LirInstr::MakeExternClosure {
                        dst,
                        symbol: extern_fn.symbol,
                        arity: extern_fn.arity,
                    });
                    return dst;
                }

                // No globals_map (LLVM native path): resolve via binder env
                // or binder_func_id_map (lazy closure creation). If the object
                // is a module alias like `Array`, prefer a binder whose
                // qualified name ends with `Array_sort` over unrelated bare-name
                // collisions like `Flow_List_sort`.
                if let Some(binders) = self.name_binder_map.get(member) {
                    let member_str = self.resolve_name(*member);
                    let preferred_suffix = if let CoreExpr::Var { var, .. } = object.as_ref() {
                        let obj_name = self.resolve_name(var.name);
                        Some(format!("{obj_name}_{member_str}"))
                    } else {
                        None
                    };

                    let mut ordered_binders = binders.clone();
                    if let Some(ref suffix) = preferred_suffix
                        && let Some(pos) = ordered_binders.iter().position(|bid| {
                            self.qualified_names.get(bid).is_some_and(|q| q.ends_with(suffix))
                        })
                    {
                        let preferred = ordered_binders.remove(pos);
                        ordered_binders.insert(0, preferred);
                    }

                    for bid in ordered_binders {
                        if let Some(&lir_var) = self.env.get(&bid) {
                            return lir_var;
                        }
                        // Not in env — create closure lazily for top-level function.
                        if let Some(&func_id) = self.binder_func_id_map.get(&bid) {
                            return self.func_closure_in_block(bid, func_id);
                        }
                    }
                }

                let member_name = self.resolve_name(*member);
                if let Some(extern_fn) = self.resolve_external_symbol(&member_name)
                    && extern_fn.is_value
                {
                    return self.emit_extern_value_getter(extern_fn.symbol);
                } else if let Some(extern_fn) = self.resolve_external_symbol(&member_name) {
                    let dst = self.fresh_var();
                    self.emit(LirInstr::MakeExternClosure {
                        dst,
                        symbol: extern_fn.symbol,
                        arity: extern_fn.arity,
                    });
                    return dst;
                }

                // Fallback: runtime map member access.
                // Lower the object, create a string key for the member name,
                // and emit flux_hamt_get(object, key) + flux_unwrap(result).
                let obj = self.lower_expr(object);
                let member_str = self.resolve_name(*member);
                let key = self.fresh_var();
                self.emit(LirInstr::Const { dst: key, value: LirConst::String(member_str) });
                let option_result = self.fresh_var();
                self.emit(LirInstr::PrimCall {
                    dst: Some(option_result),
                    op: CorePrimOp::HamtGet,
                    args: vec![obj, key],
                });
                let dst = self.fresh_var();
                self.emit(LirInstr::PrimCall {
                    dst: Some(dst),
                    op: CorePrimOp::Unwrap,
                    args: vec![option_result],
                });
                // @KI-203: `Unwrap` counted the value it returns, so the
                // `Some` the lookup made is released here; it was left live.
                self.emit(LirInstr::Drop { val: option_result });
                dst
            }

            CoreExpr::TupleField { object, index, .. } => {
                let obj = self.lower_expr(object);
                let dst = self.fresh_var();
                self.emit(LirInstr::TupleGet { dst, tuple: obj, index: *index });
                dst
            }

            // ── Effect handlers (Phase 9 — Koka-style yield model) ────
            CoreExpr::Handle { body, effect, parameter, handlers, .. } => {
                self.lower_handle(body, *effect, parameter.as_deref(), handlers)
            }

            CoreExpr::Perform { effect, operation, args, .. } => {
                self.lower_perform(*effect, *operation, args)
            }
        }
    }

    fn lower_expr_aether(&mut self, expr: &AetherExpr) -> LirVar {
        // Reference counting is the compiler's, not the program's: a
        // debugger steps over it. The expressions inside keep their own
        // places.
        let loc = match expr {
            AetherExpr::Dup { .. }
            | AetherExpr::Drop { .. }
            | AetherExpr::FreeShell { .. }
            | AetherExpr::Reuse { .. }
            | AetherExpr::DropSpecialized { .. } => LirLoc::NONE,
            AetherExpr::Lit(_, span) => self.literal_loc(*span),
            _ => self.located(expr.span(), self.current_loc),
        };
        if matches!(expr, AetherExpr::Lam { .. }) {
            self.lambda_site = Some(self.current_loc);
            self.lambda_span = Some(expr.span());
        }
        self.at_loc(loc, |lower| lower.lower_expr_aether_here(expr))
    }

    fn lower_expr_aether_here(&mut self, expr: &AetherExpr) -> LirVar {
        // Only the tail positions below pass the want on.
        let want = std::mem::take(&mut self.want_raw);
        match expr {
            AetherExpr::Lit(lit, _) => self.lower_lit(lit),
            AetherExpr::Var { var, .. } => {
                let core = CoreExpr::Var { var: *var, span: expr.span() };
                self.lower_expr(&core)
            }
            AetherExpr::Lam { params, param_types, result_ty, body, .. } => {
                let free = crate::aether::free_vars::collect_free_vars_aether(expr);
                let outer_captures: Vec<(CoreBinderId, LirVar)> = free
                    .iter()
                    .filter_map(|id| self.env.get(id).copied().map(|v| (*id, v)))
                    .collect();

                {
                    let mut temp_program = std::mem::take(&mut *self.program);
                    let synthetic_id = temp_program.alloc_synthetic_func_id();
                    let lambda_qname =
                        format!("{}_lambda_{}", self.func.qualified_name, synthetic_id.0);
                    let func_name = format!("closure_{}", temp_program.functions.len());
                    let mut inner = FnLower::new(
                        func_name,
                        synthetic_id,
                        lambda_qname,
                        FnLowerCtx {
                            program: &mut temp_program,
                            interner: self.interner,
                            globals_map: self.globals_map,
                            extern_symbols: self.extern_symbols,
                            name_binder_map: self.name_binder_map,
                            binder_func_id_map: self.binder_func_id_map,
                            qualified_names: self.qualified_names,
                            top_level_value_map: self.top_level_value_map,
                            raw_ints_enabled: self.raw_ints_enabled,
                            parameterized_effects_in_program: self.parameterized_effects_in_program,
                            async_indirect_calls: self.async_indirect_calls,
                        },
                    );
                    inner.place(LirFnKind::Lambda, self.current_loc);
                    inner.scope = self.lambda_span;
                    inner.mark_compiler_made_lambda();
                    for &(binder_id, _) in &outer_captures {
                        let inner_var = inner.fresh_var();
                        inner.func.capture_vars.push(inner_var);
                        inner.bind_captured(binder_id, inner_var, &self.binder_names);
                    }
                    inner.func.result_rep = lambda_result_rep(result_ty.as_ref());

                    for (index, param) in params.iter().enumerate() {
                        let pv = inner.fresh_var();
                        inner.bind_param(param, pv);
                        inner.func.params.push(pv);
                        inner.func.param_reps.push(param_rep(
                            inner.raw_ints_enabled,
                            param,
                            param_types.get(index).and_then(|ty| ty.as_ref()),
                        ));
                    }
                    let result = inner.lower_expr_aether(body);
                    inner.set_terminator(LirTerminator::Return(result));
                    let inner_func = inner.func;
                    *self.program = temp_program;
                    self.program.push_function(inner_func);
                    let outer_capture_vars: Vec<LirVar> =
                        outer_captures.iter().map(|&(_, v)| v).collect();
                    let dst = self.fresh_var();
                    self.emit(LirInstr::MakeClosure {
                        dst,
                        func_id: synthetic_id,
                        captures: outer_capture_vars,
                    });
                    dst
                }
            }
            AetherExpr::App { func, args, .. } => {
                self.lower_call_expr_aether(func, args, None, None, None)
            }
            AetherExpr::AetherCall {
                func,
                args,
                arg_modes,
                guarded_borrowed_args,
                owned_after,
                ..
            } => self.lower_call_expr_aether(
                func,
                args,
                Some(arg_modes),
                Some(guarded_borrowed_args),
                Some(owned_after),
            ),
            AetherExpr::Let { var, rhs, body, .. } => {
                let raw = if self.raw_ints_enabled { var.rep.raw_kind() } else { None };
                let rhs_var = self.lower_tail_aether(rhs, raw);
                let rhs_var = self.as_rep(rhs_var, raw);
                if is_unbox_of_same_name(var, rhs) {
                    self.bind_unboxed(var, rhs_var);
                } else {
                    self.bind_source(var, rhs_var, LirVarKind::Let);
                }
                self.lower_tail_aether(body, want)
            }
            AetherExpr::LetRecGroup { bindings, body, .. } => {
                let group_binder_ids: HashSet<CoreBinderId> =
                    bindings.iter().map(|(b, _)| b.id).collect();

                struct GroupEntry {
                    binder_id: CoreBinderId,
                    synthetic_id: LirFuncId,
                    func_idx: usize,
                    outer_captures: Vec<(CoreBinderId, LirVar)>,
                }
                let mut entries: Vec<GroupEntry> = Vec::new();
                let mut all_outer_capture_ids: Vec<CoreBinderId> = Vec::new();
                {
                    let mut seen = HashSet::new();
                    for (_, rhs) in bindings {
                        let free = crate::aether::free_vars::collect_free_vars_aether(rhs);
                        for id in free {
                            if !group_binder_ids.contains(&id) && seen.insert(id) {
                                all_outer_capture_ids.push(id);
                            }
                        }
                    }
                }
                let shared_outer_captures: Vec<(CoreBinderId, LirVar)> = all_outer_capture_ids
                    .iter()
                    .filter_map(|id| self.env.get(id).copied().map(|v| (*id, v)))
                    .collect();

                let mut temp_program = std::mem::take(&mut *self.program);
                for (var, rhs) in bindings {
                    let synthetic_id = temp_program.alloc_synthetic_func_id();
                    let func_idx = temp_program.functions.len();
                    temp_program.functions.push(LirFunction {
                        debug: None,
                        name: format!("letrec_group_{}_placeholder", func_idx),
                        id: synthetic_id,
                        qualified_name: format!(
                            "{}_letrec_group_{}",
                            self.func.qualified_name, synthetic_id.0
                        ),
                        is_dict_def: false,
                        params: Vec::new(),
                        blocks: Vec::new(),
                        next_var: 0,
                        capture_vars: Vec::new(),
                        param_reps: Vec::new(),
                        raw_words: std::collections::HashMap::new(),
                        raw_result: None,
                        is_worker: false,
                        result_rep: match rhs.as_ref() {
                            AetherExpr::Lam { result_ty, .. } => {
                                lambda_result_rep(result_ty.as_ref())
                            }
                            _ => FluxRep::TaggedRep,
                        },
                    });
                    temp_program.func_index.insert(synthetic_id, func_idx);
                    entries.push(GroupEntry {
                        binder_id: var.id,
                        synthetic_id,
                        func_idx,
                        outer_captures: shared_outer_captures.clone(),
                    });
                }
                for (i, (var, rhs)) in bindings.iter().enumerate() {
                    if let AetherExpr::Lam {
                        params, param_types, result_ty, body: lam_body, ..
                    } = rhs.as_ref()
                    {
                        let entry = &entries[i];
                        let letrec_qname = format!(
                            "{}_letrec_group_{}",
                            self.func.qualified_name, entry.synthetic_id.0
                        );
                        let func_name = format!("letrec_group_{}", entry.func_idx);
                        let mut inner = FnLower::new(
                            func_name,
                            entry.synthetic_id,
                            letrec_qname,
                            FnLowerCtx {
                                program: &mut temp_program,
                                interner: self.interner,
                                globals_map: self.globals_map,
                                extern_symbols: self.extern_symbols,
                                name_binder_map: self.name_binder_map,
                                binder_func_id_map: self.binder_func_id_map,
                                qualified_names: self.qualified_names,
                                top_level_value_map: self.top_level_value_map,
                                raw_ints_enabled: self.raw_ints_enabled,
                                parameterized_effects_in_program: self
                                    .parameterized_effects_in_program,
                                async_indirect_calls: self.async_indirect_calls,
                            },
                        );
                        inner.place(LirFnKind::Named(self.name_of(var.name)), self.current_loc);
                        inner.scope = Some(rhs.span());
                        for &(binder_id, _) in &entry.outer_captures {
                            let inner_var = inner.fresh_var();
                            inner.func.capture_vars.push(inner_var);
                            inner.bind_captured(binder_id, inner_var, &self.binder_names);
                        }
                        let self_var = inner.fresh_var();
                        let mut own_closures = vec![self_var];
                        inner.emit(LirInstr::MakeClosure {
                            dst: self_var,
                            func_id: entry.synthetic_id,
                            captures: (0..entry.outer_captures.len())
                                .map(|ci| inner.func.capture_vars[ci])
                                .collect(),
                        });
                        inner.bind(var.id, self_var);
                        if entry.outer_captures.is_empty() {
                            inner.direct_func_vars.insert(self_var, entry.synthetic_id);
                        } else {
                            inner.direct_closure_vars.insert(
                                self_var,
                                KnownClosureTarget {
                                    func_id: entry.synthetic_id,
                                    captures: (0..entry.outer_captures.len())
                                        .map(|ci| inner.func.capture_vars[ci])
                                        .collect(),
                                },
                            );
                        }
                        for (j, entry_j) in entries.iter().enumerate() {
                            if j != i {
                                let sibling_var = inner.fresh_var();
                                own_closures.push(sibling_var);
                                inner.emit(LirInstr::MakeClosure {
                                    dst: sibling_var,
                                    func_id: entry_j.synthetic_id,
                                    captures: (0..entry.outer_captures.len())
                                        .map(|ci| inner.func.capture_vars[ci])
                                        .collect(),
                                });
                                inner.bind(entry_j.binder_id, sibling_var);
                                if !entry.outer_captures.is_empty() {
                                    inner.direct_closure_vars.insert(
                                        sibling_var,
                                        KnownClosureTarget {
                                            func_id: entry_j.synthetic_id,
                                            captures: (0..entry.outer_captures.len())
                                                .map(|ci| inner.func.capture_vars[ci])
                                                .collect(),
                                        },
                                    );
                                } else {
                                    inner
                                        .direct_func_vars
                                        .insert(sibling_var, entry_j.synthetic_id);
                                }
                            }
                        }
                        inner.func.result_rep = lambda_result_rep(result_ty.as_ref());

                        for (index, param) in params.iter().enumerate() {
                            let pv = inner.fresh_var();
                            inner.bind_param(param, pv);
                            inner.func.params.push(pv);
                            inner.func.param_reps.push(param_rep(
                                inner.raw_ints_enabled,
                                param,
                                param_types.get(index).and_then(|ty| ty.as_ref()),
                            ));
                        }
                        let result = inner.lower_expr_aether(lam_body);
                        inner.set_terminator(LirTerminator::Return(result));
                        remove_unread_closures(&mut inner.func, &own_closures);
                        temp_program.functions[entry.func_idx] = inner.func;
                    }
                }
                *self.program = temp_program;
                let outer_capture_vars: Vec<LirVar> =
                    shared_outer_captures.iter().map(|&(_, v)| v).collect();
                for entry in &entries {
                    let dst = self.fresh_var();
                    let captures = outer_capture_vars.clone();
                    self.emit(LirInstr::MakeClosure {
                        dst,
                        func_id: entry.synthetic_id,
                        captures: captures.clone(),
                    });
                    self.bind(entry.binder_id, dst);
                    if !captures.is_empty() {
                        self.direct_closure_vars.insert(
                            dst,
                            KnownClosureTarget { func_id: entry.synthetic_id, captures },
                        );
                    } else {
                        self.direct_func_vars.insert(dst, entry.synthetic_id);
                    }
                }
                self.lower_tail_aether(body, want)
            }
            AetherExpr::LetRec { var, rhs, body, .. } => {
                if let AetherExpr::Lam { params, param_types, result_ty, body: lam_body, .. } =
                    rhs.as_ref()
                {
                    let free = crate::aether::free_vars::collect_free_vars_aether(rhs);
                    let outer_captures: Vec<(CoreBinderId, LirVar)> = free
                        .iter()
                        .filter(|id| **id != var.id)
                        .filter_map(|id| self.env.get(id).copied().map(|v| (*id, v)))
                        .collect();
                    let mut temp_program = std::mem::take(&mut *self.program);
                    let synthetic_id = temp_program.alloc_synthetic_func_id();
                    let letrec_qname =
                        format!("{}_letrec_{}", self.func.qualified_name, synthetic_id.0);
                    let func_idx = temp_program.functions.len();
                    temp_program.functions.push(LirFunction {
                        debug: None,
                        name: format!("letrec_{}_placeholder", func_idx),
                        id: synthetic_id,
                        qualified_name: letrec_qname.clone(),
                        is_dict_def: false,
                        params: Vec::new(),
                        blocks: Vec::new(),
                        next_var: 0,
                        capture_vars: Vec::new(),
                        param_reps: Vec::new(),
                        raw_words: std::collections::HashMap::new(),
                        raw_result: None,
                        is_worker: false,
                        result_rep: lambda_result_rep(result_ty.as_ref()),
                    });
                    temp_program.func_index.insert(synthetic_id, func_idx);
                    let func_name = format!("letrec_{}", func_idx);
                    let mut inner = FnLower::new(
                        func_name,
                        synthetic_id,
                        letrec_qname,
                        FnLowerCtx {
                            program: &mut temp_program,
                            interner: self.interner,
                            globals_map: self.globals_map,
                            extern_symbols: self.extern_symbols,
                            name_binder_map: self.name_binder_map,
                            binder_func_id_map: self.binder_func_id_map,
                            qualified_names: self.qualified_names,
                            top_level_value_map: self.top_level_value_map,
                            raw_ints_enabled: self.raw_ints_enabled,
                            parameterized_effects_in_program: self.parameterized_effects_in_program,
                            async_indirect_calls: self.async_indirect_calls,
                        },
                    );
                    inner.place(LirFnKind::Named(self.name_of(var.name)), self.current_loc);
                    inner.scope = Some(rhs.span());
                    for &(binder_id, _) in &outer_captures {
                        let inner_var = inner.fresh_var();
                        inner.func.capture_vars.push(inner_var);
                        inner.bind_captured(binder_id, inner_var, &self.binder_names);
                    }
                    let self_var = inner.fresh_var();
                    inner.emit(LirInstr::MakeClosure {
                        dst: self_var,
                        func_id: synthetic_id,
                        captures: (0..outer_captures.len())
                            .map(|i| inner.func.capture_vars[i])
                            .collect(),
                    });
                    inner.bind(var.id, self_var);
                    if outer_captures.is_empty() {
                        inner.direct_func_vars.insert(self_var, synthetic_id);
                    } else {
                        inner.direct_closure_vars.insert(
                            self_var,
                            KnownClosureTarget {
                                func_id: synthetic_id,
                                captures: (0..outer_captures.len())
                                    .map(|i| inner.func.capture_vars[i])
                                    .collect(),
                            },
                        );
                    }
                    inner.func.result_rep = lambda_result_rep(result_ty.as_ref());

                    for (index, param) in params.iter().enumerate() {
                        let pv = inner.fresh_var();
                        inner.bind_param(param, pv);
                        inner.func.params.push(pv);
                        inner.func.param_reps.push(param_rep(
                            inner.raw_ints_enabled,
                            param,
                            param_types.get(index).and_then(|ty| ty.as_ref()),
                        ));
                    }
                    let result = inner.lower_expr_aether(lam_body);
                    inner.set_terminator(LirTerminator::Return(result));
                    remove_unread_closures(&mut inner.func, &[self_var]);
                    let inner_func = inner.func;
                    *self.program = temp_program;
                    self.program.functions[func_idx] = inner_func;
                    let outer_capture_vars: Vec<LirVar> =
                        outer_captures.iter().map(|&(_, v)| v).collect();
                    let dst = self.fresh_var();
                    let captures = outer_capture_vars;
                    self.emit(LirInstr::MakeClosure {
                        dst,
                        func_id: synthetic_id,
                        captures: captures.clone(),
                    });
                    self.bind_source(var, dst, LirVarKind::Let);
                    if !captures.is_empty() {
                        self.direct_closure_vars
                            .insert(dst, KnownClosureTarget { func_id: synthetic_id, captures });
                    } else {
                        self.direct_func_vars.insert(dst, synthetic_id);
                    }
                    self.lower_tail_aether(body, want)
                } else {
                    let placeholder = self.fresh_var();
                    self.emit(LirInstr::Const { dst: placeholder, value: LirConst::None });
                    self.bind(var.id, placeholder);
                    let rhs_var = self.lower_expr_aether(rhs);
                    self.bind_source(var, rhs_var, LirVarKind::Let);
                    self.lower_tail_aether(body, want)
                }
            }
            AetherExpr::PrimOp { op, args, span } => self.lower_primop_aether(*op, args, *span),
            AetherExpr::Case { scrutinee, alts, .. } => {
                self.lower_case_aether(scrutinee, alts, want)
            }
            AetherExpr::Con { tag, fields, .. } => self.lower_con_from_aether(tag, fields),
            AetherExpr::Return { value, .. } => {
                // @KI-256: a worker with a raw result returns raw words.
                let val = if let Some(kind) = self.func.raw_result {
                    let val = self.lower_tail_aether(value, Some(kind));
                    self.as_raw(val, kind)
                } else {
                    self.lower_expr_aether(value)
                };
                self.set_terminator(LirTerminator::Return(val));
                let dead_idx = self.new_block();
                self.switch_to_block(dead_idx);
                val
            }
            AetherExpr::Handle { body, effect, parameter, handlers, owned_after, .. } => {
                self.lower_handle_aether(body, *effect, parameter.as_deref(), handlers, owned_after)
            }
            AetherExpr::Perform { effect, operation, args, owned_after, .. } => {
                self.lower_perform_aether(*effect, *operation, args, owned_after)
            }
            AetherExpr::MemberAccess { object, member, .. } => {
                if let Some(globals) = self.globals_map {
                    let member_str = self.resolve_name(*member);
                    let qualified = if let AetherExpr::Var { var, .. } = object.as_ref() {
                        let obj_name = self.resolve_name(var.name);
                        Some(format!("{obj_name}.{member_str}"))
                    } else {
                        None
                    };
                    if let Some(ref qname) = qualified
                        && let Some(&global_idx) = globals.get(qname.as_str())
                    {
                        let dst = self.fresh_var();
                        self.emit(LirInstr::GetGlobal { dst, global_idx });
                        self.global_var_names.insert(dst, member_str.clone());
                        return dst;
                    }
                    if let Some(&global_idx) = globals.get(&member_str) {
                        let dst = self.fresh_var();
                        self.emit(LirInstr::GetGlobal { dst, global_idx });
                        self.global_var_names.insert(dst, member_str.clone());
                        return dst;
                    }
                }

                if let AetherExpr::Var { var, .. } = object.as_ref()
                    && let Some(extern_fn) =
                        self.resolve_qualified_external_symbol(var.name, *member)
                {
                    if extern_fn.is_value {
                        return self.emit_extern_value_getter(extern_fn.symbol);
                    }
                    let dst = self.fresh_var();
                    self.emit(LirInstr::MakeExternClosure {
                        dst,
                        symbol: extern_fn.symbol,
                        arity: extern_fn.arity,
                    });
                    return dst;
                }

                if let Some(binders) = self.name_binder_map.get(member) {
                    let member_str = self.resolve_name(*member);
                    let preferred_suffix = if let AetherExpr::Var { var, .. } = object.as_ref() {
                        let obj_name = self.resolve_name(var.name);
                        Some(format!("{obj_name}_{member_str}"))
                    } else {
                        None
                    };

                    let mut ordered_binders = binders.clone();
                    if let Some(ref suffix) = preferred_suffix
                        && let Some(pos) = ordered_binders.iter().position(|bid| {
                            self.qualified_names.get(bid).is_some_and(|q| q.ends_with(suffix))
                        })
                    {
                        let preferred = ordered_binders.remove(pos);
                        ordered_binders.insert(0, preferred);
                    }

                    for bid in ordered_binders {
                        if let Some(&lir_var) = self.env.get(&bid) {
                            return lir_var;
                        }
                        if let Some(&func_id) = self.binder_func_id_map.get(&bid) {
                            return self.func_closure_in_block(bid, func_id);
                        }
                    }
                }

                let member_name = self.resolve_name(*member);
                if let Some(extern_fn) = self.resolve_external_symbol(&member_name)
                    && extern_fn.is_value
                {
                    return self.emit_extern_value_getter(extern_fn.symbol);
                } else if let Some(extern_fn) = self.resolve_external_symbol(&member_name) {
                    let dst = self.fresh_var();
                    self.emit(LirInstr::MakeExternClosure {
                        dst,
                        symbol: extern_fn.symbol,
                        arity: extern_fn.arity,
                    });
                    return dst;
                }

                let obj = self.lower_expr_aether(object);
                let key = self.fresh_var();
                self.emit(LirInstr::Const { dst: key, value: LirConst::String(member_name) });
                let option_result = self.fresh_var();
                self.emit(LirInstr::PrimCall {
                    dst: Some(option_result),
                    op: CorePrimOp::HamtGet,
                    args: vec![obj, key],
                });
                let dst = self.fresh_var();
                self.emit(LirInstr::PrimCall {
                    dst: Some(dst),
                    op: CorePrimOp::Unwrap,
                    args: vec![option_result],
                });
                // @KI-203: `Unwrap` counted the value it returns, so the
                // `Some` the lookup made is released here; it was left live.
                self.emit(LirInstr::Drop { val: option_result });
                dst
            }
            AetherExpr::TupleField { object, index, .. } => {
                let obj = self.lower_expr_aether(object);
                let dst = self.fresh_var();
                self.emit(LirInstr::TupleGet { dst, tuple: obj, index: *index });
                dst
            }
            AetherExpr::Dup { var, body, .. } => {
                if let Some(binder) = var.binder {
                    let v = self.lookup(binder);
                    // Aether never counts an Int binder: a raw word read as a
                    // pointer would be followed.
                    debug_assert!(!self.is_raw(v), "dup of the raw word {v}");
                    self.emit(LirInstr::Dup { val: v });
                }
                self.lower_tail_aether(body, want)
            }
            AetherExpr::Drop { var, body, .. } => {
                if let Some(binder) = var.binder {
                    let v = self.lookup(binder);
                    // Aether never counts an Int binder: a raw word read as a
                    // pointer would be followed.
                    debug_assert!(!self.is_raw(v), "drop of the raw word {v}");
                    self.emit(LirInstr::Drop { val: v });
                }
                self.lower_tail_aether(body, want)
            }
            AetherExpr::FreeShell { var, body, .. } => {
                if let Some(binder) = var.binder {
                    let v = self.lookup(binder);
                    // Aether never counts an Int binder: a raw word read as a
                    // pointer would be followed.
                    debug_assert!(!self.is_raw(v), "freeshell of the raw word {v}");
                    self.emit(LirInstr::FreeShell { val: v });
                }
                self.lower_tail_aether(body, want)
            }
            AetherExpr::Reuse { token, tag, fields, field_mask, .. } => {
                let field_vars: Vec<LirVar> =
                    fields.iter().map(|f| self.lower_expr_aether(f)).collect();

                let ctor_tag = match tag {
                    CoreTag::Some => SOME_TAG,
                    CoreTag::Left => LEFT_TAG,
                    CoreTag::Right => RIGHT_TAG,
                    CoreTag::Cons => CONS_TAG,
                    CoreTag::Named(name) => constructor_tag(&self.resolve_name(*name)),
                    CoreTag::None | CoreTag::Nil => {
                        return self.lower_con_from_vars(tag, field_vars);
                    }
                };

                let raw = self.tag_raw(tag);
                let field_vars = self.ctor_field_words(raw, field_vars);

                let token_var = if let Some(b) = token.binder {
                    self.lookup(b)
                } else {
                    let v = self.fresh_var();
                    self.emit(LirInstr::Const { dst: v, value: LirConst::None });
                    v
                };

                let in_unique_path =
                    token.binder.is_some_and(|cell| self.unique_cells.contains(&cell));
                if in_unique_path && self.cannot_yield {
                    // Drop specialization already released the fields the
                    // arm was not handed.
                    return self.write_over_cell(
                        token_var,
                        ctor_tag,
                        &field_vars,
                        *field_mask,
                        false,
                        raw,
                    );
                }

                let is_reusable = self.fresh_var();
                self.emit(LirInstr::IsUnique { dst: is_reusable, val: token_var });

                let reuse_idx = self.new_block();
                let fresh_idx = self.new_block();
                let join_idx = self.new_block();
                let reuse_id = BlockId(reuse_idx as u32);
                let fresh_id = BlockId(fresh_idx as u32);
                let join_id = BlockId(join_idx as u32);

                let result = self.fresh_var();
                self.func.blocks[join_idx].params.push(result);

                self.set_terminator(LirTerminator::Branch {
                    cond: is_reusable,
                    then_block: reuse_id,
                    else_block: fresh_id,
                });

                self.switch_to_block(reuse_idx);
                // This reuse replaced a plain release, which would have
                // released each field: the arm copied what it keeps.
                let reuse_tagged = self.write_over_cell(
                    token_var,
                    ctor_tag,
                    &field_vars,
                    *field_mask,
                    !in_unique_path,
                    raw,
                );
                self.emit_copy_to_join_param(reuse_tagged, join_id);
                self.set_terminator(LirTerminator::Jump(join_id));

                self.switch_to_block(fresh_idx);
                self.emit(LirInstr::Drop { val: token_var });
                let ctor_name = match tag {
                    CoreTag::Named(name) => Some(self.resolve_name(*name)),
                    _ => None,
                };
                let fresh_val = self.fresh_var();
                self.emit(LirInstr::MakeCtor {
                    dst: fresh_val,
                    ctor_tag,
                    ctor_name,
                    fields: field_vars.clone(),
                    raw,
                });
                self.emit_copy_to_join_param(fresh_val, join_id);
                self.set_terminator(LirTerminator::Jump(join_id));

                self.switch_to_block(join_idx);
                result
            }
            AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, .. } => {
                let scrut_var = if let Some(b) = scrutinee.binder {
                    self.lookup(b)
                } else {
                    let v = self.fresh_var();
                    self.emit(LirInstr::Const { dst: v, value: LirConst::None });
                    v
                };

                let is_unique = self.fresh_var();
                self.emit(LirInstr::IsUnique { dst: is_unique, val: scrut_var });

                let unique_idx = self.new_block();
                let shared_idx = self.new_block();
                let join_idx = self.new_block();
                let unique_id = BlockId(unique_idx as u32);
                let shared_id = BlockId(shared_idx as u32);
                let join_id = BlockId(join_idx as u32);

                let result = self.fresh_var();
                self.func.blocks[join_idx].params.push(result);
                // @KI-256: in a raw worker's tail both bodies join raw words,
                // so a self-call in a clone's unique body stays a tail call
                // and isn't boxed and unboxed again on the way out.
                if let Some(kind) = want {
                    self.mark_raw(result, kind);
                }

                self.set_terminator(LirTerminator::Branch {
                    cond: is_unique,
                    then_block: unique_id,
                    else_block: shared_id,
                });

                self.switch_to_block(unique_idx);
                // @KI-257: a unique cell owns its unnamed tested fields.
                for field in self.tested_fields.get(&scrut_var).cloned().unwrap_or_default() {
                    self.emit(LirInstr::Drop { val: field });
                }
                self.unique_cells.extend(scrutinee.binder);
                let unique_val = self.lower_arm_aether(unique_body, join_id);
                if scrutinee.binder.is_some() {
                    self.unique_cells.pop();
                }
                self.emit_copy_to_join_param(unique_val, join_id);
                self.set_terminator(LirTerminator::Jump(join_id));

                self.switch_to_block(shared_idx);
                let shared_val = self.lower_arm_aether(shared_body, join_id);
                self.emit_copy_to_join_param(shared_val, join_id);
                self.set_terminator(LirTerminator::Jump(join_id));

                self.switch_to_block(join_idx);
                result
            }
        }
    }

    // ── Literal lowering ─────────────────────────────────────────────

    fn lower_lit(&mut self, lit: &CoreLit) -> LirVar {
        let dst = self.fresh_var();
        match lit {
            CoreLit::Int(n) => {
                self.lit_ints.insert(dst, *n);
            }
            CoreLit::Float(f) => {
                self.lit_floats.insert(dst, *f);
            }
            _ => {}
        }
        let value = match lit {
            CoreLit::Int(n) => {
                let n = *n;
                // @KI-039: every literal in 63 bits is inline natively, not
                // only those the VM's NaN box holds inline.
                if (crate::lir::NATIVE_MIN_INLINE_INT..=crate::lir::NATIVE_MAX_INLINE_INT)
                    .contains(&n)
                {
                    LirConst::Tagged(crate::lir::nanbox_tag_int(n))
                } else {
                    LirConst::BigInt(n)
                }
            }
            CoreLit::Float(f) => LirConst::Float(*f),
            CoreLit::Bool(b) => LirConst::Bool(*b),
            CoreLit::String(s) => {
                self.program.intern_string(s.clone());
                LirConst::String(s.clone())
            }
            CoreLit::Unit => LirConst::Unit,
        };
        self.emit(LirInstr::Const { dst, value });
        dst
    }

    // ── Raw words: Ints (KI-039) and Floats (proposal 0210) ──────────

    /// Whether `var` holds a raw word.
    fn is_raw(&self, var: LirVar) -> bool {
        self.func.raw_words.contains_key(&var)
    }

    /// The raw word `var` holds, if it holds one.
    fn raw_kind(&self, var: LirVar) -> Option<RawKind> {
        self.func.raw_words.get(&var).copied()
    }

    fn mark_raw(&mut self, var: LirVar, kind: RawKind) {
        self.func.raw_words.insert(var, kind);
    }

    /// Whether Floats are raw words here: where Ints are, once explicit
    /// boxing keeps `FloatRep` binders raw. Until then a Float primop is a
    /// runtime call on boxes.
    fn raw_floats(&self) -> bool {
        self.raw_ints_enabled && crate::core::FluxRep::FloatRep.raw_kind().is_some()
    }

    /// `var` as a raw word of `kind`. A literal becomes a raw constant.
    /// Anything else explicit_boxing has already unboxed; a uniform word that
    /// reaches here all the same is unboxed, which is right, if slower.
    fn as_raw(&mut self, var: LirVar, kind: RawKind) -> LirVar {
        if self.is_raw(var) {
            return var;
        }
        let dst = self.fresh_var();
        match kind {
            RawKind::Int => match self.lit_ints.get(&var) {
                Some(&n) => self.emit(LirInstr::Const { dst, value: LirConst::Int(n) }),
                None => self.emit(LirInstr::UnboxInt { dst, val: var, release: false }),
            },
            RawKind::Float => match self.lit_floats.get(&var) {
                Some(&f) => self.emit(LirInstr::Const { dst, value: LirConst::RawFloat(f) }),
                None => self.emit(LirInstr::UnboxFloat { dst, val: var, release: false }),
            },
        }
        self.mark_raw(dst, kind);
        dst
    }

    /// `var` as a raw word of `kind`, or as a uniform word.
    fn as_rep(&mut self, var: LirVar, kind: Option<RawKind>) -> LirVar {
        match kind {
            Some(kind) => self.as_raw(var, kind),
            None => self.as_uniform(var),
        }
    }

    /// The worker a call of `binder` with `nargs` arguments goes to, and its
    /// ABI, decided by the binder as written: a worker's name is defined
    /// once, so resolving it by name could only find the same function.
    fn worker_target(
        &self,
        binder: Option<CoreBinderId>,
        nargs: usize,
    ) -> Option<(LirFuncId, crate::aether::workers::WorkerAbi)> {
        let abi = crate::aether::workers::worker_call(&self.program.workers, binder, nargs)?;
        let id = *self.program.worker_ids.get(&binder?)?;
        Some((id, abi.clone()))
    }

    /// `args` in the words the worker takes: raw at its raw positions.
    fn worker_args(
        &mut self,
        abi: &crate::aether::workers::WorkerAbi,
        args: Vec<LirVar>,
    ) -> Vec<LirVar> {
        args.into_iter().zip(&abi.raw_params).map(|(var, &raw)| self.as_rep(var, raw)).collect()
    }

    fn emit_worker_call(
        &mut self,
        worker_id: LirFuncId,
        abi: &crate::aether::workers::WorkerAbi,
        args: Vec<LirVar>,
        held: Option<Box<HeldAcross>>,
    ) -> LirVar {
        let cont_idx = self.new_block();
        let result = self.fresh_var();
        self.func.blocks[cont_idx].params.push(result);
        let dummy = self.fresh_var();
        self.emit(LirInstr::Const { dst: dummy, value: LirConst::None });
        self.set_terminator(LirTerminator::Call {
            dst: result,
            func: dummy,
            args,
            cont: BlockId(cont_idx as u32),
            kind: CallKind::Direct { func_id: worker_id },
            suppress_yield_check: false,
            yield_cont: None,
            held,
        });
        self.switch_to_block(cont_idx);
        if let Some(kind) = abi.raw_result {
            self.mark_raw(result, kind);
        }
        result
    }

    /// `var` as a uniform word: a raw one is boxed.
    fn as_uniform(&mut self, var: LirVar) -> LirVar {
        let Some(kind) = self.raw_kind(var) else {
            return var;
        };
        let dst = self.fresh_var();
        match kind {
            RawKind::Int => self.emit(LirInstr::BoxInt { dst, raw: var }),
            RawKind::Float => self.emit(LirInstr::BoxFloat { dst, raw: var }),
        }
        dst
    }

    /// Lowers `expr` in a tail position: it gives a raw word if the
    /// expression it ends wanted one.
    fn lower_tail_aether(&mut self, expr: &AetherExpr, want_raw: Option<RawKind>) -> LirVar {
        self.want_raw = want_raw;
        self.lower_expr_aether(expr)
    }

    /// Lowers a `match` arm for the join `join`, which takes raw words if
    /// its parameter is raw.
    fn lower_arm_aether(&mut self, rhs: &AetherExpr, join: BlockId) -> LirVar {
        let want_raw =
            self.func.blocks[join.0 as usize].params.first().and_then(|p| self.raw_kind(*p));
        self.lower_tail_aether(rhs, want_raw)
    }

    // ── Effect handler lowering (Proposal 0134) ─────────────────────

    /// Lower `handle body with Effect { op(resume, params) -> handler_body }`.
    ///
    /// Emits:
    ///   1. Save current evidence vector
    ///   2. Build handler clause closure(s)
    ///   3. Fresh marker + insert evidence
    ///   4. Lower body
    ///   5. Prompt check (yield_prompt)
    fn lower_handle(
        &mut self,
        body: &CoreExpr,
        effect: Identifier,
        parameter: Option<&CoreExpr>,
        handlers: &[CoreHandler],
    ) -> LirVar {
        use crate::core::CorePrimOp;

        // 1. Save current evidence vector.
        let saved_evv = self.fresh_var();
        self.emit(LirInstr::PrimCall {
            dst: Some(saved_evv),
            op: CorePrimOp::EvvGet,
            args: vec![],
        });

        // 2. Build the handler: the clause closure itself for one operation,
        //    fn(resume, param0, ...) -> handler_body; a clause table for more.
        let handler_closure = if handlers.len() == 1 {
            self.lower_handler_clause(effect, &handlers[0])
        } else {
            let clauses: Vec<(Identifier, LirVar)> = handlers
                .iter()
                .map(|h| (h.operation, self.lower_handler_clause(effect, h)))
                .collect();
            self.make_clause_table(clauses)
        };

        // 3. Create fresh marker + insert evidence.
        let marker = self.fresh_var();
        self.emit(LirInstr::PrimCall {
            dst: Some(marker),
            op: CorePrimOp::FreshMarker,
            args: vec![],
        });

        let htag = self.fresh_var();
        self.emit(LirInstr::Const { dst: htag, value: self.effect_tag_const(effect) });

        let state = if let Some(parameter) = parameter {
            self.lower_expr(parameter)
        } else {
            let none = self.fresh_var();
            self.emit(LirInstr::Const { dst: none, value: LirConst::None });
            none
        };

        // Not looked at on this path: every resume is delimited, which is
        // right for any clause.
        let tail_resumptive = self.fresh_var();
        self.emit(LirInstr::Const {
            dst: tail_resumptive,
            value: LirConst::Tagged(crate::lir::nanbox_tag_int(0)),
        });

        let new_evv = self.fresh_var();
        self.emit(LirInstr::PrimCall {
            dst: Some(new_evv),
            op: CorePrimOp::EvvInsert,
            args: vec![saved_evv, htag, marker, handler_closure, state, tail_resumptive],
        });

        self.emit(LirInstr::PrimCall { dst: None, op: CorePrimOp::EvvSet, args: vec![new_evv] });

        // 4. Lower the body expression.
        let inserted_parameterized =
            parameter.is_some() && self.active_parameterized_effects.insert(effect);
        let body_result = self.lower_expr(body);
        if inserted_parameterized {
            self.active_parameterized_effects.remove(&effect);
        }
        self.suppress_yield_check_for_calls_into_block(BlockId(self.current_block as u32));

        // 5. Prompt check: restore evv and check for yields. Nothing is
        // counted on this path, so the evidence is not released.
        let no_evv = self.fresh_var();
        self.emit(LirInstr::Const { dst: no_evv, value: LirConst::Tagged(0) });
        let result = self.fresh_var();
        self.emit(LirInstr::PrimCall {
            dst: Some(result),
            op: CorePrimOp::YieldPrompt,
            args: vec![marker, saved_evv, body_result, no_evv],
        });

        result
    }

    fn lower_handle_aether(
        &mut self,
        body: &AetherExpr,
        effect: Identifier,
        parameter: Option<&AetherExpr>,
        handlers: &[AetherHandler],
        owned_after: &[CoreBinderId],
    ) -> LirVar {
        use crate::core::CorePrimOp;

        let saved_evv = self.fresh_var();
        self.emit(LirInstr::PrimCall {
            dst: Some(saved_evv),
            op: CorePrimOp::EvvGet,
            args: vec![],
        });

        let kind = crate::aether::tail_resumptive::handle_kind(handlers, parameter.is_some());
        let in_place = kind.in_place();
        let handler_closure = if handlers.len() == 1 {
            self.lower_handler_clause_aether(effect, &handlers[0], in_place)
        } else {
            let clauses: Vec<(Identifier, LirVar)> = handlers
                .iter()
                .map(|h| (h.operation, self.lower_handler_clause_aether(effect, h, in_place)))
                .collect();
            self.make_clause_table(clauses)
        };

        let marker = self.fresh_var();
        self.emit(LirInstr::PrimCall {
            dst: Some(marker),
            op: CorePrimOp::FreshMarker,
            args: vec![],
        });

        let htag = self.fresh_var();
        self.emit(LirInstr::Const { dst: htag, value: self.effect_tag_const(effect) });

        let state = if let Some(parameter) = parameter {
            self.lower_expr_aether(parameter)
        } else {
            let none = self.fresh_var();
            self.emit(LirInstr::Const { dst: none, value: LirConst::None });
            none
        };

        // @KI-243, @KI-244: the entry says where the runtime runs its
        // clauses: in place at the perform, or at this handle's prompt.
        // @KI-258: and whether they never resume, so a yield to them
        // captures nothing.
        let final_bit = if crate::aether::tail_resumptive::never_resumes(handlers) {
            crate::aether::tail_resumptive::FINAL_BIT
        } else {
            0
        };
        let tail_resumptive = self.fresh_var();
        self.emit(LirInstr::Const {
            dst: tail_resumptive,
            value: LirConst::Tagged(crate::lir::nanbox_tag_int(kind as i64 | final_bit)),
        });

        let new_evv = self.fresh_var();
        self.emit(LirInstr::PrimCall {
            dst: Some(new_evv),
            op: CorePrimOp::EvvInsert,
            args: vec![saved_evv, htag, marker, handler_closure, state, tail_resumptive],
        });

        self.emit(LirInstr::PrimCall { dst: None, op: CorePrimOp::EvvSet, args: vec![new_evv] });

        let inserted_parameterized =
            parameter.is_some() && self.active_parameterized_effects.insert(effect);
        self.handle_evidence.push(new_evv);
        let body_result = self.lower_expr_aether(body);
        self.handle_evidence.pop();
        if inserted_parameterized {
            self.active_parameterized_effects.remove(&effect);
        }
        self.suppress_yield_check_for_calls_into_block(BlockId(self.current_block as u32));
        // The prompt releases `new_evv` once the body is done; it holds the
        // clause and the state, which the handle gave it. @KI-238: it may
        // pass a yield for an outer handler on, so it ends the block as a
        // call does, whose continuation is the rest of the function. The
        // evidence of the handles around it, which the frame holds across
        // the clause it runs, is released by its landing pad (KI-133).
        let prompted = self.fresh_var();
        self.emit(LirInstr::PrimCall {
            dst: Some(prompted),
            op: CorePrimOp::YieldPrompt,
            args: vec![marker, saved_evv, body_result, new_evv],
        });
        let result = self.fresh_var();
        let cont_idx = self.new_block();
        self.func.blocks[cont_idx].params.push(result);
        self.set_terminator(LirTerminator::Call {
            dst: result,
            func: prompted,
            args: Vec::new(),
            cont: BlockId(cont_idx as u32),
            kind: CallKind::Prompt,
            suppress_yield_check: false,
            yield_cont: None,
            held: Some(self.held_across(owned_after, &[])),
        });
        self.switch_to_block(cont_idx);

        result
    }

    /// The evidence entry of a handler of several operations holds this table,
    /// `(op_tag0, clause0, op_tag1, clause1, ...)`, in place of one clause.
    /// `flux_yield_to` and `flux_perform_direct` pick the clause whose tag is
    /// the performed operation's, which `lower_perform_aether` passes in the
    /// same encoding.
    ///
    /// @KI-185: the entry used to hold the first clause alone, so every
    /// operation of the effect ran it.
    fn make_clause_table(&mut self, clauses: Vec<(Identifier, LirVar)>) -> LirVar {
        let mut elements = Vec::with_capacity(clauses.len() * 2);
        for (operation, clause) in clauses {
            let optag = self.fresh_var();
            self.emit(LirInstr::Const { dst: optag, value: self.effect_tag_const(operation) });
            elements.push(optag);
            elements.push(clause);
        }
        let table = self.fresh_var();
        self.emit(LirInstr::MakeTuple { dst: table, elements });
        table
    }

    fn lower_call_expr(&mut self, func: &CoreExpr, args: &[CoreExpr]) -> LirVar {
        let resolved_name = match func {
            CoreExpr::Var { var, .. } if var.binder.is_none() => Some(self.resolve_name(var.name)),
            _ => None,
        };
        if let Some(ref name) = resolved_name
            && let Some(op) = CorePrimOp::for_unbound_call(name, args.len())
        {
            let arg_vars: Vec<LirVar> = args.iter().map(|a| self.lower_expr(a)).collect();
            let dst = self.fresh_var();
            self.emit(LirInstr::PrimCall { dst: Some(dst), op, args: arg_vars });
            return dst;
        }

        if let Some(ref name) = resolved_name
            && self.program.constructors.contains(name)
        {
            let arg_vars: Vec<LirVar> = args.iter().map(|a| self.lower_expr(a)).collect();
            let raw = self.ctor_raw(name);
            let arg_vars = self.ctor_field_words(raw, arg_vars);
            let dst = self.fresh_var();
            self.emit(LirInstr::MakeCtor {
                dst,
                ctor_tag: constructor_tag(name),
                ctor_name: Some(name.clone()),
                fields: arg_vars,
                raw,
            });
            return dst;
        }

        // @KI-256: a top-level value inlined from its boxed Core passes a
        // worker raw words, as the Aether path does.
        if let CoreExpr::Var { var, .. } = func
            && let Some((worker_id, abi)) = self.worker_target(var.binder, args.len())
        {
            let arg_vars: Vec<LirVar> = args.iter().map(|arg| self.lower_expr(arg)).collect();
            let arg_vars = self.worker_args(&abi, arg_vars);
            return self.emit_worker_call(worker_id, &abi, arg_vars, None);
        }

        let direct_func_id = match func {
            CoreExpr::Var { var, .. } if var.binder.is_some() => {
                let bid = var.binder.unwrap();
                let preferred = self.prefer_same_module_binder(bid, var.name);
                self.binder_func_id_map.get(&preferred).copied()
            }
            CoreExpr::Var { var, .. } if var.binder.is_none() => {
                self.direct_same_module_func_for_name(var.name).map(|(func_id, _)| func_id)
            }
            _ => None,
        };
        let direct_external_symbol = if direct_func_id.is_none() {
            match func {
                CoreExpr::Var { var, .. } if var.binder.is_none() => {
                    self.resolve_external_symbol(&self.resolve_name(var.name))
                }
                CoreExpr::MemberAccess { object, member, .. } => {
                    // Only a member of an imported module is called directly;
                    // anything else is lowered as a value below, as it was when
                    // the callee was a hoisted temporary. By its bare name it
                    // could be another module's function of that name.
                    if let CoreExpr::Var { var, .. } = object.as_ref() {
                        self.resolve_qualified_external_symbol(var.name, *member)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        } else {
            None
        };

        let arg_vars: Vec<LirVar> = args.iter().map(|a| self.lower_expr(a)).collect();

        if let Some(func_id) = direct_func_id {
            let cont_idx = self.new_block();
            let cont_id = BlockId(cont_idx as u32);
            let result = self.fresh_var();
            self.func.blocks[cont_idx].params.push(result);

            let dummy = self.fresh_var();
            self.emit(LirInstr::Const { dst: dummy, value: LirConst::None });

            self.set_terminator(LirTerminator::Call {
                dst: result,
                func: dummy,
                args: arg_vars,
                cont: cont_id,
                kind: CallKind::Direct { func_id },
                suppress_yield_check: false,
                yield_cont: None,
                held: None,
            });
            self.switch_to_block(cont_idx);
            return result;
        }

        if let Some(extern_fn) = direct_external_symbol {
            if let Some(result) = self.emit_inline_read(&extern_fn, &arg_vars) {
                return result;
            }
            let cont_idx = self.new_block();
            let cont_id = BlockId(cont_idx as u32);
            let result = self.fresh_var();
            self.func.blocks[cont_idx].params.push(result);

            let dummy = self.fresh_var();
            self.emit(LirInstr::Const { dst: dummy, value: LirConst::None });

            self.set_terminator(LirTerminator::Call {
                dst: result,
                func: dummy,
                args: arg_vars,
                cont: cont_id,
                kind: CallKind::DirectExtern { symbol: extern_fn.symbol },
                suppress_yield_check: false,
                yield_cont: None,
                held: None,
            });
            self.switch_to_block(cont_idx);
            return result;
        }

        let func_var = self.lower_expr(func);
        if let Some(&func_id) = self.direct_func_vars.get(&func_var) {
            let cont_idx = self.new_block();
            let cont_id = BlockId(cont_idx as u32);
            let result = self.fresh_var();
            self.func.blocks[cont_idx].params.push(result);

            let dummy = self.fresh_var();
            self.emit(LirInstr::Const { dst: dummy, value: LirConst::None });

            self.set_terminator(LirTerminator::Call {
                dst: result,
                func: dummy,
                args: arg_vars,
                cont: cont_id,
                kind: CallKind::Direct { func_id },
                suppress_yield_check: false,
                yield_cont: None,
                held: None,
            });
            self.switch_to_block(cont_idx);
            return result;
        }
        if let Some(target) = self.direct_closure_vars.get(&func_var).cloned() {
            let cont_idx = self.new_block();
            let cont_id = BlockId(cont_idx as u32);
            let result = self.fresh_var();
            self.func.blocks[cont_idx].params.push(result);

            let dummy = self.fresh_var();
            self.emit(LirInstr::Const { dst: dummy, value: LirConst::None });

            self.set_terminator(LirTerminator::Call {
                dst: result,
                func: dummy,
                args: arg_vars,
                cont: cont_id,
                kind: CallKind::DirectClosure {
                    func_id: target.func_id,
                    captures: target.captures,
                },
                suppress_yield_check: false,
                yield_cont: None,
                held: None,
            });
            self.switch_to_block(cont_idx);
            return result;
        }
        if let Some(name) = self.global_var_names.get(&func_var).cloned()
            && let Some(op) = CorePrimOp::for_unbound_call(&name, arg_vars.len())
        {
            let dst = self.fresh_var();
            self.emit(LirInstr::PrimCall { dst: Some(dst), op, args: arg_vars });
            return dst;
        }

        let cont_idx = self.new_block();
        let cont_id = BlockId(cont_idx as u32);
        let result = self.fresh_var();
        self.func.blocks[cont_idx].params.push(result);

        self.set_terminator(LirTerminator::Call {
            dst: result,
            func: func_var,
            args: arg_vars,
            cont: cont_id,
            kind: CallKind::Indirect { async_capable: self.async_indirect_calls },
            suppress_yield_check: false,
            yield_cont: None,
            held: None,
        });

        self.switch_to_block(cont_idx);
        result
    }

    fn lower_call_expr_aether(
        &mut self,
        func: &AetherExpr,
        args: &[AetherExpr],
        arg_modes: Option<&[crate::aether::borrow_infer::BorrowMode]>,
        guarded_borrowed_args: Option<&[bool]>,
        owned_after: Option<&[CoreBinderId]>,
    ) -> LirVar {
        if let AetherExpr::Var { var, .. } = func
            && var.binder.is_some()
            && var.binder == self.in_place_resume
        {
            return self.lower_in_place_resume(args, arg_modes);
        }
        let resolved_name = match func {
            AetherExpr::Var { var, .. } if var.binder.is_none() => {
                Some(self.resolve_name(var.name))
            }
            _ => None,
        };
        if let Some(ref name) = resolved_name
            && let Some(op) = CorePrimOp::for_unbound_call(name, args.len())
        {
            let arg_vars: Vec<LirVar> = args.iter().map(|a| self.lower_expr_aether(a)).collect();
            let dst = self.fresh_var();
            self.emit(LirInstr::PrimCall { dst: Some(dst), op, args: arg_vars });
            return dst;
        }

        if let Some(ref name) = resolved_name
            && self.program.constructors.contains(name)
        {
            let arg_vars: Vec<LirVar> = args.iter().map(|a| self.lower_expr_aether(a)).collect();
            let raw = self.ctor_raw(name);
            let arg_vars = self.ctor_field_words(raw, arg_vars);
            let dst = self.fresh_var();
            self.emit(LirInstr::MakeCtor {
                dst,
                ctor_tag: constructor_tag(name),
                ctor_name: Some(name.clone()),
                fields: arg_vars,
                raw,
            });
            return dst;
        }

        // @KI-256: a known call of a worker's exact arity calls the worker.
        if let AetherExpr::Var { var, .. } = func
            && let Some((worker_id, abi)) = self.worker_target(var.binder, args.len())
        {
            let arg_vars: Vec<LirVar> =
                args.iter().map(|arg| self.lower_expr_aether(arg)).collect();
            let arg_vars = self.worker_args(&abi, arg_vars);
            let protected_borrowed_args =
                self.dup_guarded_borrowed_call_args(&arg_vars, arg_modes, guarded_borrowed_args);
            let held = owned_after.map(|owned| self.held_across(owned, &protected_borrowed_args));
            let result = self.emit_worker_call(worker_id, &abi, arg_vars, held);
            self.drop_protected_borrowed_call_args(&protected_borrowed_args);
            return result;
        }

        let direct_func_id = match func {
            AetherExpr::Var { var, .. } if var.binder.is_some() => {
                let bid = var.binder.unwrap();
                let preferred = self.prefer_same_module_binder(bid, var.name);
                self.binder_func_id_map.get(&preferred).copied()
            }
            AetherExpr::Var { var, .. } if var.binder.is_none() => {
                self.direct_same_module_func_for_name(var.name).map(|(func_id, _)| func_id)
            }
            _ => None,
        };
        let direct_external_symbol = if direct_func_id.is_none() {
            match func {
                AetherExpr::Var { var, .. } if var.binder.is_none() => {
                    self.resolve_external_symbol(&self.resolve_name(var.name))
                }
                AetherExpr::MemberAccess { object, member, .. } => {
                    // Only a member of an imported module is called directly;
                    // anything else is lowered as a value below, as it was when
                    // the callee was a hoisted temporary. By its bare name it
                    // could be another module's function of that name.
                    if let AetherExpr::Var { var, .. } = object.as_ref() {
                        self.resolve_qualified_external_symbol(var.name, *member)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        } else {
            None
        };

        let arg_vars: Vec<LirVar> = args.iter().map(|a| self.lower_expr_aether(a)).collect();
        let protected_borrowed_args =
            self.dup_guarded_borrowed_call_args(&arg_vars, arg_modes, guarded_borrowed_args);
        let held = owned_after.map(|owned| self.held_across(owned, &protected_borrowed_args));

        if let Some(func_id) = direct_func_id {
            let cont_idx = self.new_block();
            let cont_id = BlockId(cont_idx as u32);
            let result = self.fresh_var();
            self.func.blocks[cont_idx].params.push(result);
            let dummy = self.fresh_var();
            self.emit(LirInstr::Const { dst: dummy, value: LirConst::None });
            self.set_terminator(LirTerminator::Call {
                dst: result,
                func: dummy,
                args: arg_vars,
                cont: cont_id,
                kind: CallKind::Direct { func_id },
                suppress_yield_check: false,
                yield_cont: None,
                held: held.clone(),
            });
            self.switch_to_block(cont_idx);
            self.drop_protected_borrowed_call_args(&protected_borrowed_args);
            return result;
        }

        if let Some(extern_fn) = direct_external_symbol {
            if let Some(result) = self.emit_inline_read(&extern_fn, &arg_vars) {
                self.drop_protected_borrowed_call_args(&protected_borrowed_args);
                return result;
            }
            let cont_idx = self.new_block();
            let cont_id = BlockId(cont_idx as u32);
            let result = self.fresh_var();
            self.func.blocks[cont_idx].params.push(result);
            let dummy = self.fresh_var();
            self.emit(LirInstr::Const { dst: dummy, value: LirConst::None });
            self.set_terminator(LirTerminator::Call {
                dst: result,
                func: dummy,
                args: arg_vars,
                cont: cont_id,
                kind: CallKind::DirectExtern { symbol: extern_fn.symbol },
                suppress_yield_check: false,
                yield_cont: None,
                held: held.clone(),
            });
            self.switch_to_block(cont_idx);
            self.drop_protected_borrowed_call_args(&protected_borrowed_args);
            return result;
        }

        let func_var = self.lower_expr_aether(func);
        if let Some(&func_id) = self.direct_func_vars.get(&func_var) {
            let cont_idx = self.new_block();
            let cont_id = BlockId(cont_idx as u32);
            let result = self.fresh_var();
            self.func.blocks[cont_idx].params.push(result);
            let dummy = self.fresh_var();
            self.emit(LirInstr::Const { dst: dummy, value: LirConst::None });
            self.set_terminator(LirTerminator::Call {
                dst: result,
                func: dummy,
                args: arg_vars,
                cont: cont_id,
                kind: CallKind::Direct { func_id },
                suppress_yield_check: false,
                yield_cont: None,
                held: held.clone(),
            });
            self.switch_to_block(cont_idx);
            self.drop_protected_borrowed_call_args(&protected_borrowed_args);
            return result;
        }
        if let Some(target) = self.direct_closure_vars.get(&func_var).cloned() {
            let cont_idx = self.new_block();
            let cont_id = BlockId(cont_idx as u32);
            let result = self.fresh_var();
            self.func.blocks[cont_idx].params.push(result);
            let dummy = self.fresh_var();
            self.emit(LirInstr::Const { dst: dummy, value: LirConst::None });
            self.set_terminator(LirTerminator::Call {
                dst: result,
                func: dummy,
                args: arg_vars,
                cont: cont_id,
                kind: CallKind::DirectClosure {
                    func_id: target.func_id,
                    captures: target.captures,
                },
                suppress_yield_check: false,
                yield_cont: None,
                held: held.clone(),
            });
            self.switch_to_block(cont_idx);
            self.drop_protected_borrowed_call_args(&protected_borrowed_args);
            return result;
        }
        if let Some(name) = self.global_var_names.get(&func_var).cloned()
            && let Some(op) = CorePrimOp::for_unbound_call(&name, arg_vars.len())
        {
            let dst = self.fresh_var();
            self.emit(LirInstr::PrimCall { dst: Some(dst), op, args: arg_vars });
            self.drop_protected_borrowed_call_args(&protected_borrowed_args);
            return dst;
        }

        let cont_idx = self.new_block();
        let cont_id = BlockId(cont_idx as u32);
        let result = self.fresh_var();
        self.func.blocks[cont_idx].params.push(result);
        self.set_terminator(LirTerminator::Call {
            dst: result,
            func: func_var,
            args: arg_vars,
            cont: cont_id,
            kind: CallKind::Indirect { async_capable: self.async_indirect_calls },
            suppress_yield_check: false,
            yield_cont: None,
            held: held.clone(),
        });
        self.switch_to_block(cont_idx);
        self.drop_protected_borrowed_call_args(&protected_borrowed_args);
        result
    }

    /// `resume(v)` or `resume(v, s)` in a clause that runs in place: `v`, and
    /// `s` written as its handler's state, which is what the runtime's
    /// in-place `resume` did when called. @KI-247: the call went through
    /// three generic closure calls natively. The call consumed its
    /// arguments, so `v` and `s` are owned here as there: one the caller
    /// only lent is copied, since its caller still releases it.
    fn lower_in_place_resume(
        &mut self,
        args: &[AetherExpr],
        arg_modes: Option<&[crate::aether::borrow_infer::BorrowMode]>,
    ) -> LirVar {
        use crate::aether::borrow_infer::BorrowMode;
        let arg_vars: Vec<LirVar> = args.iter().map(|a| self.lower_expr_aether(a)).collect();
        for (index, arg_var) in arg_vars.iter().enumerate() {
            if arg_modes.and_then(|modes| modes.get(index)) == Some(&BorrowMode::Borrowed) {
                self.emit(LirInstr::Dup { val: *arg_var });
            }
        }
        if let [value, state] = arg_vars[..] {
            self.emit(LirInstr::PrimCall {
                dst: None,
                op: CorePrimOp::InPlaceSetState,
                args: vec![state],
            });
            value
        } else {
            arg_vars[0]
        }
    }

    /// Keep a temporary owning reference for borrowed arguments whose Aether
    /// provenance says that the caller still retains the value. Linear
    /// borrowed arguments stay unguarded so FBIP reuse remains available.
    fn dup_guarded_borrowed_call_args(
        &mut self,
        arg_vars: &[LirVar],
        arg_modes: Option<&[crate::aether::borrow_infer::BorrowMode]>,
        guard_mask: Option<&[bool]>,
    ) -> Vec<LirVar> {
        use crate::aether::borrow_infer::BorrowMode;

        let (Some(arg_modes), Some(guard_mask)) = (arg_modes, guard_mask) else {
            return Vec::new();
        };

        let mut protected = Vec::new();
        for (index, arg_var) in arg_vars.iter().enumerate() {
            // A worker's raw Float position keeps the wrapper's borrowed
            // mode (proposal 0210), but its word is read already and counted
            // by nobody.
            if arg_modes.get(index) == Some(&BorrowMode::Borrowed)
                && guard_mask.get(index) == Some(&true)
                && !self.is_raw(*arg_var)
            {
                self.emit(LirInstr::Dup { val: *arg_var });
                protected.push(*arg_var);
            }
        }
        protected
    }

    /// What the frame holds across a call Aether planned: the references
    /// `owned_after` names, and the guard copies of borrowed arguments, which
    /// it releases after the call. Every other source variable it only reads.
    fn held_across(&self, owned_after: &[CoreBinderId], guarded: &[LirVar]) -> Box<HeldAcross> {
        let owned: Vec<LirVar> = owned_after
            .iter()
            .filter_map(|binder| self.env.get(binder).copied())
            .chain(guarded.iter().copied())
            .collect();
        // A raw word is not counted, so nothing holds it across the call.
        let mut lent: Vec<LirVar> = self
            .env
            .values()
            .copied()
            .filter(|var| !owned.contains(var) && !self.is_raw(*var))
            .collect();
        lent.sort_by_key(|var| var.0);
        lent.dedup();
        Box::new(HeldAcross { owned, lent, scoped: self.handle_evidence.clone() })
    }

    fn drop_protected_borrowed_call_args(&mut self, arg_vars: &[LirVar]) {
        for arg_var in arg_vars {
            self.emit(LirInstr::Drop { val: *arg_var });
        }
    }

    /// Lower a single handler arm into a synthetic closure function.
    ///
    /// The closure takes (resume, param0, param1, ...) and executes the
    /// handler body. Free variables from the enclosing scope are captured.
    fn lower_handler_clause(&mut self, effect: Identifier, handler: &CoreHandler) -> LirVar {
        // Collect free variables in the handler body, excluding params and resume.
        let free = {
            let mut free = BTreeSet::new();
            let mut bound = HashSet::new();
            bound.insert(handler.resume.id);
            for p in &handler.params {
                bound.insert(p.id);
            }
            if let Some(state) = &handler.state {
                bound.insert(state.id);
            }
            free_vars_rec(&handler.body, &mut bound, &mut free);
            free
        };

        let outer_captures: Vec<(CoreBinderId, LirVar)> =
            free.iter().filter_map(|id| self.env.get(id).copied().map(|v| (*id, v))).collect();

        // Temporarily take the program for the inner FnLower.
        let mut temp_program = std::mem::take(self.program);

        let synthetic_id = temp_program.alloc_synthetic_func_id();
        let func_name = format!("handler_clause_{}", temp_program.functions.len());
        // Prefix handler exports with the enclosing function's qualified name to
        // avoid cross-module symbol collisions. The synthetic-id allocator counts
        // down from u32::MAX per module, so two modules independently producing
        // their N-th handler would otherwise emit identical `handler_<id>` exports
        // and the linker would reject the duplicate.
        let qualified_name = format!("{}_handler_{}", self.func.qualified_name, synthetic_id.0);
        let mut inner = FnLower::new(
            func_name,
            synthetic_id,
            qualified_name,
            FnLowerCtx {
                program: &mut temp_program,
                interner: self.interner,
                globals_map: self.globals_map,
                extern_symbols: self.extern_symbols,
                name_binder_map: self.name_binder_map,
                binder_func_id_map: self.binder_func_id_map,
                qualified_names: self.qualified_names,
                top_level_value_map: self.top_level_value_map,
                raw_ints_enabled: self.raw_ints_enabled,
                parameterized_effects_in_program: self.parameterized_effects_in_program,
                async_indirect_calls: self.async_indirect_calls,
            },
        );
        inner.place(
            LirFnKind::Named(format!(
                "<handler {}.{}>",
                self.name_of(effect),
                self.name_of(handler.operation)
            )),
            LirLoc::from_span(handler.span),
        );

        // Map captured variables.
        for &(binder_id, _outer_var) in &outer_captures {
            let inner_var = inner.fresh_var();
            inner.func.capture_vars.push(inner_var);
            inner.bind_captured(binder_id, inner_var, &self.binder_names);
        }

        // Parameters: resume first, then handler params.
        let resume_var = inner.fresh_var();
        inner.bind_param(&handler.resume, resume_var);
        inner.func.params.push(resume_var);
        inner.func.param_reps.push(rep_from_semantic_type(handler.resume_ty.as_ref()));

        for (index, p) in handler.params.iter().enumerate() {
            let pv = inner.fresh_var();
            inner.bind_param(p, pv);
            inner.func.params.push(pv);
            inner.func.param_reps.push(rep_from_semantic_type(
                handler.param_types.get(index).and_then(|ty| ty.as_ref()),
            ));
        }
        if let Some(state) = &handler.state {
            let pv = inner.fresh_var();
            inner.bind_param(state, pv);
            inner.func.params.push(pv);
            inner.func.param_reps.push(rep_from_semantic_type(handler.state_ty.as_ref()));
        }

        inner.func.result_rep = handler_resume_result_rep(handler);

        // Lower handler body.
        let result = inner.lower_expr(&handler.body);
        inner.set_terminator(LirTerminator::Return(result));

        let inner_func = inner.func;

        // Restore program and add the inner function.
        *self.program = temp_program;
        self.program.push_function(inner_func);

        // Emit MakeClosure in the outer context.
        let outer_capture_vars: Vec<LirVar> = outer_captures.iter().map(|&(_, v)| v).collect();
        let dst = self.fresh_var();
        self.emit(LirInstr::MakeClosure {
            dst,
            func_id: synthetic_id,
            captures: outer_capture_vars,
        });
        dst
    }

    fn lower_handler_clause_aether(
        &mut self,
        effect: Identifier,
        handler: &AetherHandler,
        in_place: bool,
    ) -> LirVar {
        let free = {
            let mut free = BTreeSet::new();
            let mut bound = HashSet::new();
            bound.insert(handler.resume.id);
            for p in &handler.params {
                bound.insert(p.id);
            }
            if let Some(state) = &handler.state {
                bound.insert(state.id);
            }
            crate::aether::free_vars::free_vars_rec_aether(&handler.body, &mut bound, &mut free);
            free
        };

        let outer_captures: Vec<(CoreBinderId, LirVar)> =
            free.iter().filter_map(|id| self.env.get(id).copied().map(|v| (*id, v))).collect();

        let mut temp_program = std::mem::take(self.program);

        let synthetic_id = temp_program.alloc_synthetic_func_id();
        let func_name = format!("handler_clause_{}", temp_program.functions.len());
        // See lower_handler_clause: prefix with the enclosing qualified name so
        // handler exports do not collide across modules.
        let qualified_name = format!("{}_handler_{}", self.func.qualified_name, synthetic_id.0);
        let mut inner = FnLower::new(
            func_name,
            synthetic_id,
            qualified_name,
            FnLowerCtx {
                program: &mut temp_program,
                interner: self.interner,
                globals_map: self.globals_map,
                extern_symbols: self.extern_symbols,
                name_binder_map: self.name_binder_map,
                binder_func_id_map: self.binder_func_id_map,
                qualified_names: self.qualified_names,
                top_level_value_map: self.top_level_value_map,
                raw_ints_enabled: self.raw_ints_enabled,
                parameterized_effects_in_program: self.parameterized_effects_in_program,
                async_indirect_calls: self.async_indirect_calls,
            },
        );
        inner.place(
            LirFnKind::Named(format!(
                "<handler {}.{}>",
                self.name_of(effect),
                self.name_of(handler.operation)
            )),
            LirLoc::from_span(handler.span),
        );

        for &(binder_id, _) in &outer_captures {
            let inner_var = inner.fresh_var();
            inner.func.capture_vars.push(inner_var);
            inner.bind_captured(binder_id, inner_var, &self.binder_names);
        }

        let resume_var = inner.fresh_var();
        inner.bind_param(&handler.resume, resume_var);
        if in_place {
            inner.in_place_resume = Some(handler.resume.id);
        }
        inner.func.params.push(resume_var);
        inner.func.param_reps.push(rep_from_semantic_type(handler.resume_ty.as_ref()));

        for (index, p) in handler.params.iter().enumerate() {
            let pv = inner.fresh_var();
            inner.bind_param(p, pv);
            inner.func.params.push(pv);
            inner.func.param_reps.push(rep_from_semantic_type(
                handler.param_types.get(index).and_then(|ty| ty.as_ref()),
            ));
        }
        if let Some(state) = &handler.state {
            let pv = inner.fresh_var();
            inner.bind_param(state, pv);
            inner.func.params.push(pv);
            inner.func.param_reps.push(rep_from_semantic_type(handler.state_ty.as_ref()));
        }

        inner.func.result_rep = aether_handler_resume_result_rep(handler);

        let result = inner.lower_expr_aether(&handler.body);
        inner.set_terminator(LirTerminator::Return(result));

        let inner_func = inner.func;
        *self.program = temp_program;
        self.program.push_function(inner_func);

        let outer_capture_vars: Vec<LirVar> = outer_captures.iter().map(|&(_, v)| v).collect();
        let dst = self.fresh_var();
        self.emit(LirInstr::MakeClosure {
            dst,
            func_id: synthetic_id,
            captures: outer_capture_vars,
        });
        dst
    }

    /// Lower `perform Effect.operation(args)`.
    ///
    /// Proposal 0162 Phase 3 slice 4: when `FLUX_YIELD_CHECKS=1`, native
    /// handlers enter the yield/prompt path via `flux_yield_to`. The actual
    /// continuation capture still happens in the after-call yield checks
    /// emitted by the LLVM backend, and slice 4-prereq suppresses the
    /// handle-body-final call's check so the yield sentinel reaches
    /// `flux_yield_prompt` instead of escaping past `main`.
    ///
    /// With yield checks disabled we intentionally keep the old
    /// `flux_perform_direct` fallback so default native behavior remains
    /// unchanged until the full Phase 3 path is always-on.
    fn lower_perform(
        &mut self,
        effect: Identifier,
        operation: Identifier,
        args: &[CoreExpr],
    ) -> LirVar {
        use crate::core::CorePrimOp;

        // Lower the argument (currently single-arg effects).
        let arg = if args.is_empty() {
            let none = self.fresh_var();
            self.emit(LirInstr::Const { dst: none, value: LirConst::None });
            none
        } else {
            self.lower_expr(&args[0])
        };

        // Effect tag and operation tag as tagged integers.
        let htag = self.fresh_var();
        self.emit(LirInstr::Const { dst: htag, value: self.effect_tag_const(effect) });

        let optag = self.fresh_var();
        self.emit(LirInstr::Const { dst: optag, value: self.effect_tag_const(operation) });

        let arity = self.fresh_var();
        self.emit(LirInstr::Const {
            dst: arity,
            value: LirConst::Tagged(crate::lir::nanbox_tag_int(args.len() as i64)),
        });

        let result = self.fresh_var();
        let use_yield_path = (native_yield_checks_enabled()
            && !native_builtin_effect_uses_direct_path(
                self.interner,
                effect,
                self.parameterized_effects_in_program,
            ))
            || self.active_parameterized_effects.contains(&effect);
        if use_yield_path {
            // Slice 5-tr-fix: emit the YieldTo PrimCall inline, then close
            // the current block with a Call-shaped terminator, whose `func`
            // is the PrimCall's result, so `cont_split` synthesizes a
            // continuation over "the rest of the work" and the emit
            // pipeline's yield-check branch fires. `result` is bound as a
            // block param of the cont block: the resume value when the
            // continuation is invoked.
            // @KI-244: it is a clause's value when the runtime ran the clause
            // in place.
            let sink = self.fresh_var();
            self.emit(LirInstr::PrimCall {
                dst: Some(sink),
                op: CorePrimOp::YieldTo,
                args: vec![htag, optag, arg, arity],
            });

            let cont_idx = self.new_block();
            let cont_id = BlockId(cont_idx as u32);
            self.func.blocks[cont_idx].params.push(result);
            self.set_terminator(LirTerminator::Call {
                dst: result,
                func: sink,
                args: Vec::new(),
                cont: cont_id,
                kind: CallKind::YieldTo,
                suppress_yield_check: false,
                yield_cont: None,
                held: None,
            });
            self.switch_to_block(cont_idx);
        } else {
            let resume = self.make_identity_closure();
            self.emit(LirInstr::PrimCall {
                dst: Some(result),
                op: CorePrimOp::PerformDirect,
                args: vec![htag, optag, arg, resume, arity],
            });
        }

        result
    }

    fn lower_perform_aether(
        &mut self,
        effect: Identifier,
        operation: Identifier,
        args: &[AetherExpr],
        owned_after: &[CoreBinderId],
    ) -> LirVar {
        use crate::core::CorePrimOp;

        let arg = if args.is_empty() {
            let none = self.fresh_var();
            self.emit(LirInstr::Const { dst: none, value: LirConst::None });
            none
        } else {
            self.lower_expr_aether(&args[0])
        };

        let htag = self.fresh_var();
        self.emit(LirInstr::Const { dst: htag, value: self.effect_tag_const(effect) });

        let optag = self.fresh_var();
        self.emit(LirInstr::Const { dst: optag, value: self.effect_tag_const(operation) });

        let arity = self.fresh_var();
        self.emit(LirInstr::Const {
            dst: arity,
            value: LirConst::Tagged(crate::lir::nanbox_tag_int(args.len() as i64)),
        });

        let result = self.fresh_var();
        let use_yield_path = (native_yield_checks_enabled()
            && !native_builtin_effect_uses_direct_path(
                self.interner,
                effect,
                self.parameterized_effects_in_program,
            ))
            || self.active_parameterized_effects.contains(&effect);
        if use_yield_path {
            // Slice 5-tr-fix: see `lower_perform` above for the shape.
            let sink = self.fresh_var();
            self.emit(LirInstr::PrimCall {
                dst: Some(sink),
                op: CorePrimOp::YieldTo,
                args: vec![htag, optag, arg, arity],
            });

            let cont_idx = self.new_block();
            let cont_id = BlockId(cont_idx as u32);
            self.func.blocks[cont_idx].params.push(result);
            self.set_terminator(LirTerminator::Call {
                dst: result,
                func: sink,
                args: Vec::new(),
                cont: cont_id,
                kind: CallKind::YieldTo,
                suppress_yield_check: false,
                yield_cont: None,
                held: Some(self.held_across(owned_after, &[])),
            });
            self.switch_to_block(cont_idx);
        } else {
            let resume = self.make_identity_closure();
            self.emit(LirInstr::PrimCall {
                dst: Some(result),
                op: CorePrimOp::PerformDirect,
                args: vec![htag, optag, arg, resume, arity],
            });
        }

        result
    }

    /// Create an identity closure: a function that returns its argument.
    /// Retained as the native fallback while `FLUX_YIELD_CHECKS` keeps the
    /// Phase 3 yield path behind an env gate.
    fn make_identity_closure(&mut self) -> LirVar {
        let dst = self.fresh_var();
        self.emit(LirInstr::MakeExternClosure {
            dst,
            symbol: "flux_resume_mark_called".to_string(),
            arity: 1,
        });
        dst
    }

    // ── PrimOp lowering ──────────────────────────────────────────────

    fn lower_primop(
        &mut self,
        op: CorePrimOp,
        args: &[CoreExpr],
        span: crate::diagnostics::position::Span,
    ) -> LirVar {
        let arg_vars: Vec<LirVar> = args.iter().map(|a| self.lower_expr(a)).collect();
        self.lower_primop_from_vars(op, arg_vars, span)
    }

    fn lower_primop_aether(
        &mut self,
        op: CorePrimOp,
        args: &[AetherExpr],
        span: crate::diagnostics::position::Span,
    ) -> LirVar {
        let arg_vars: Vec<LirVar> = args.iter().map(|a| self.lower_expr_aether(a)).collect();
        self.lower_primop_from_vars(op, arg_vars, span)
    }

    fn lower_primop_from_vars(
        &mut self,
        op: CorePrimOp,
        arg_vars: Vec<LirVar>,
        span: crate::diagnostics::position::Span,
    ) -> LirVar {
        match op {
            CorePrimOp::BoxInt if self.raw_ints_enabled => {
                let raw = self.as_raw(arg_vars[0], RawKind::Int);
                let dst = self.fresh_var();
                self.emit(LirInstr::BoxInt { dst, raw });
                dst
            }
            CorePrimOp::UnboxInt | CorePrimOp::UnboxIntMove if self.raw_ints_enabled => {
                let val = self.as_uniform(arg_vars[0]);
                let dst = self.fresh_var();
                let release = op == CorePrimOp::UnboxIntMove;
                self.emit(LirInstr::UnboxInt { dst, val, release });
                self.mark_raw(dst, RawKind::Int);
                dst
            }
            CorePrimOp::BoxFloat if self.raw_floats() => {
                let raw = self.as_raw(arg_vars[0], RawKind::Float);
                let dst = self.fresh_var();
                self.emit(LirInstr::BoxFloat { dst, raw });
                dst
            }
            CorePrimOp::UnboxFloat | CorePrimOp::UnboxFloatMove if self.raw_floats() => {
                let val = self.as_uniform(arg_vars[0]);
                let dst = self.fresh_var();
                let release = op == CorePrimOp::UnboxFloatMove;
                self.emit(LirInstr::UnboxFloat { dst, val, release });
                self.mark_raw(dst, RawKind::Float);
                dst
            }
            // Proposal 0210: Float arithmetic on raw words.
            CorePrimOp::FAdd | CorePrimOp::FSub | CorePrimOp::FMul | CorePrimOp::FDiv
                if self.raw_floats() =>
            {
                let op = match op {
                    CorePrimOp::FAdd => LirFloatOp::Add,
                    CorePrimOp::FSub => LirFloatOp::Sub,
                    CorePrimOp::FMul => LirFloatOp::Mul,
                    _ => LirFloatOp::Div,
                };
                let a = self.as_raw(arg_vars[0], RawKind::Float);
                let b = self.as_raw(arg_vars[1], RawKind::Float);
                let dst = self.fresh_var();
                self.emit(LirInstr::FBin { dst, op, a, b });
                self.mark_raw(dst, RawKind::Float);
                dst
            }
            CorePrimOp::FCmpEq
            | CorePrimOp::FCmpNe
            | CorePrimOp::FCmpLt
            | CorePrimOp::FCmpLe
            | CorePrimOp::FCmpGt
            | CorePrimOp::FCmpGe
                if self.raw_floats() =>
            {
                let op = match op {
                    CorePrimOp::FCmpEq => CmpOp::Eq,
                    CorePrimOp::FCmpNe => CmpOp::Ne,
                    CorePrimOp::FCmpLt => CmpOp::Slt,
                    CorePrimOp::FCmpLe => CmpOp::Sle,
                    CorePrimOp::FCmpGt => CmpOp::Sgt,
                    _ => CmpOp::Sge,
                };
                let a = self.as_raw(arg_vars[0], RawKind::Float);
                let b = self.as_raw(arg_vars[1], RawKind::Float);
                let cmp = self.fresh_var();
                self.emit(LirInstr::FCmp { dst: cmp, op, a, b });
                let dst = self.fresh_var();
                self.emit(LirInstr::TagBool { dst, raw: cmp });
                dst
            }
            // Explicit boxing makes `FNeg` only of a raw Float.
            CorePrimOp::FNeg => {
                let a = self.as_raw(arg_vars[0], RawKind::Float);
                let dst = self.fresh_var();
                self.emit(LirInstr::FNeg { dst, a });
                self.mark_raw(dst, RawKind::Float);
                dst
            }
            CorePrimOp::FSqrt
            | CorePrimOp::FSin
            | CorePrimOp::FCos
            | CorePrimOp::FExp
            | CorePrimOp::FLog
            | CorePrimOp::FFloor
            | CorePrimOp::FCeil
            | CorePrimOp::FRound
            | CorePrimOp::FTan
            | CorePrimOp::FAsin
            | CorePrimOp::FAcos
            | CorePrimOp::FAtan
            | CorePrimOp::FSinh
            | CorePrimOp::FCosh
            | CorePrimOp::FTanh
            | CorePrimOp::FTruncate
                if self.raw_floats() =>
            {
                let a = self.as_raw(arg_vars[0], RawKind::Float);
                let dst = self.fresh_var();
                self.emit(LirInstr::FUnary { dst, op, a });
                self.mark_raw(dst, RawKind::Float);
                dst
            }
            // Where every Int is a tagged word, boxing and unboxing copy it.
            // A Float box is a copy where Floats are not raw words.
            CorePrimOp::BoxInt
            | CorePrimOp::UnboxInt
            | CorePrimOp::UnboxIntMove
            | CorePrimOp::BoxFloat
            | CorePrimOp::UnboxFloat
            | CorePrimOp::UnboxFloatMove => {
                let dst = self.fresh_var();
                self.emit(LirInstr::Copy { dst, src: arg_vars[0] });
                dst
            }
            // Typed integer arithmetic → inline LIR instructions.
            // Untag operands, compute, retag result.
            CorePrimOp::IAdd => self.lower_int_binop(LirIntOp::Add, &arg_vars, span),
            CorePrimOp::ISub => self.lower_int_binop(LirIntOp::Sub, &arg_vars, span),
            CorePrimOp::IMul => self.lower_int_binop(LirIntOp::Mul, &arg_vars, span),
            CorePrimOp::IDiv => self.lower_int_binop(LirIntOp::Div, &arg_vars, span),
            CorePrimOp::IMod => self.lower_int_binop(LirIntOp::Rem, &arg_vars, span),
            CorePrimOp::BitAnd => self.lower_int_binop(LirIntOp::And, &arg_vars, span),
            CorePrimOp::BitOr => self.lower_int_binop(LirIntOp::Or, &arg_vars, span),
            CorePrimOp::BitXor => self.lower_int_binop(LirIntOp::Xor, &arg_vars, span),
            CorePrimOp::BitShl => self.lower_int_binop(LirIntOp::Shl, &arg_vars, span),
            CorePrimOp::BitShr => self.lower_int_binop(LirIntOp::Shr, &arg_vars, span),

            // Typed integer comparisons → inline ICmp.
            CorePrimOp::ICmpEq => self.lower_int_cmp(CmpOp::Eq, &arg_vars),
            CorePrimOp::ICmpNe => self.lower_int_cmp(CmpOp::Ne, &arg_vars),
            CorePrimOp::ICmpLt => self.lower_int_cmp(CmpOp::Slt, &arg_vars),
            CorePrimOp::ICmpLe => self.lower_int_cmp(CmpOp::Sle, &arg_vars),
            CorePrimOp::ICmpGt => self.lower_int_cmp(CmpOp::Sgt, &arg_vars),
            CorePrimOp::ICmpGe => self.lower_int_cmp(CmpOp::Sge, &arg_vars),

            // Boolean logic → control flow (no VM opcode for And/Or).
            CorePrimOp::And => {
                // a && b → if a then b else false
                let a = arg_vars[0];
                let b = arg_vars[1];
                let then_idx = self.new_block();
                let else_idx = self.new_block();
                let join_idx = self.new_block();
                let then_id = BlockId(then_idx as u32);
                let else_id = BlockId(else_idx as u32);
                let join_id = BlockId(join_idx as u32);
                let result = self.fresh_var();
                self.func.blocks[join_idx].params.push(result);

                // Branch on a.
                let a_bool = self.fresh_var();
                self.emit(LirInstr::UntagBool { dst: a_bool, val: a });
                self.set_terminator(LirTerminator::Branch {
                    cond: a_bool,
                    then_block: then_id,
                    else_block: else_id,
                });

                // Then: result = b
                self.switch_to_block(then_idx);
                self.emit_copy_to_join_param(b, join_id);
                self.set_terminator(LirTerminator::Jump(join_id));

                // Else: result = false
                self.switch_to_block(else_idx);
                let false_val = self.fresh_var();
                self.emit(LirInstr::Const { dst: false_val, value: LirConst::Bool(false) });
                self.emit_copy_to_join_param(false_val, join_id);
                self.set_terminator(LirTerminator::Jump(join_id));

                self.switch_to_block(join_idx);
                result
            }
            CorePrimOp::Or => {
                // a || b → if a then true else b
                let a = arg_vars[0];
                let b = arg_vars[1];
                let then_idx = self.new_block();
                let else_idx = self.new_block();
                let join_idx = self.new_block();
                let then_id = BlockId(then_idx as u32);
                let else_id = BlockId(else_idx as u32);
                let join_id = BlockId(join_idx as u32);
                let result = self.fresh_var();
                self.func.blocks[join_idx].params.push(result);

                let a_bool = self.fresh_var();
                self.emit(LirInstr::UntagBool { dst: a_bool, val: a });
                self.set_terminator(LirTerminator::Branch {
                    cond: a_bool,
                    then_block: then_id,
                    else_block: else_id,
                });

                // Then: result = true
                self.switch_to_block(then_idx);
                let true_val = self.fresh_var();
                self.emit(LirInstr::Const { dst: true_val, value: LirConst::Bool(true) });
                self.emit_copy_to_join_param(true_val, join_id);
                self.set_terminator(LirTerminator::Jump(join_id));

                // Else: result = b
                self.switch_to_block(else_idx);
                self.emit_copy_to_join_param(b, join_id);
                self.set_terminator(LirTerminator::Jump(join_id));

                self.switch_to_block(join_idx);
                result
            }

            // Collection constructors → dedicated LIR instructions.
            CorePrimOp::MakeArray => {
                let dst = self.fresh_var();
                self.emit(LirInstr::MakeArray { dst, elements: arg_vars });
                dst
            }
            CorePrimOp::MakeTuple => {
                let dst = self.fresh_var();
                self.emit(LirInstr::MakeTuple { dst, elements: arg_vars });
                dst
            }
            CorePrimOp::MakeHash => {
                let dst = self.fresh_var();
                self.emit(LirInstr::MakeHash { dst, pairs: arg_vars });
                dst
            }
            CorePrimOp::MakeList => {
                let dst = self.fresh_var();
                self.emit(LirInstr::MakeList { dst, elements: arg_vars });
                dst
            }
            CorePrimOp::Interpolate => {
                let dst = self.fresh_var();
                self.emit(LirInstr::Interpolate { dst, parts: arg_vars });
                dst
            }

            CorePrimOp::FiberSleep
            | CorePrimOp::TaskAwait
            | CorePrimOp::FiberBoth
            | CorePrimOp::FiberRace
            | CorePrimOp::FiberFirstOf
            | CorePrimOp::FiberTry
            | CorePrimOp::FiberTimeout
            | CorePrimOp::ChanSend
            | CorePrimOp::ChanSendMove
            | CorePrimOp::ChanRecv
            | CorePrimOp::EventWait
            | CorePrimOp::TcpConnect
            | CorePrimOp::TcpRead
            | CorePrimOp::TcpWriteAll
            | CorePrimOp::TcpListen
            | CorePrimOp::TcpAccept => {
                let result = self.fresh_var();
                let sink = self.fresh_var();
                self.emit(LirInstr::PrimCall { dst: Some(sink), op, args: arg_vars });

                let cont_idx = self.new_block();
                let cont_id = BlockId(cont_idx as u32);
                self.func.blocks[cont_idx].params.push(result);
                self.set_terminator(LirTerminator::Call {
                    dst: result,
                    func: sink,
                    args: Vec::new(),
                    cont: cont_id,
                    kind: CallKind::YieldTo,
                    suppress_yield_check: false,
                    yield_cont: None,
                    held: None,
                });
                self.switch_to_block(cont_idx);
                result
            }

            // Everything else → C runtime call via PrimCall.
            _ => {
                let dst = self.fresh_var();
                self.emit(LirInstr::PrimCall { dst: Some(dst), op, args: arg_vars });
                dst
            }
        }
    }

    /// Lower typed integer binary op. On raw words it is the operation
    /// alone; where Ints are uniform words, unbox → compute → box.
    fn lower_int_binop(
        &mut self,
        int_op: LirIntOp,
        args: &[LirVar],
        span: crate::diagnostics::position::Span,
    ) -> LirVar {
        let (a_raw, b_raw) = if self.raw_ints_enabled {
            (self.as_raw(args[0], RawKind::Int), self.as_raw(args[1], RawKind::Int))
        } else {
            let a_raw = self.fresh_var();
            let b_raw = self.fresh_var();
            // @KI-039: either word may be a box.
            self.emit(LirInstr::UnboxInt { dst: a_raw, val: args[0], release: false });
            self.emit(LirInstr::UnboxInt { dst: b_raw, val: args[1], release: false });
            (a_raw, b_raw)
        };

        let result_raw = self.fresh_var();
        let instr = match int_op {
            LirIntOp::Add => LirInstr::IAdd { dst: result_raw, a: a_raw, b: b_raw },
            LirIntOp::Sub => LirInstr::ISub { dst: result_raw, a: a_raw, b: b_raw },
            LirIntOp::Mul => LirInstr::IMul { dst: result_raw, a: a_raw, b: b_raw },
            LirIntOp::Div => LirInstr::IDiv { dst: result_raw, a: a_raw, b: b_raw, span },
            LirIntOp::Rem => LirInstr::IRem { dst: result_raw, a: a_raw, b: b_raw, span },
            LirIntOp::And => LirInstr::IAnd { dst: result_raw, a: a_raw, b: b_raw },
            LirIntOp::Or => LirInstr::IOr { dst: result_raw, a: a_raw, b: b_raw },
            LirIntOp::Xor => LirInstr::IXor { dst: result_raw, a: a_raw, b: b_raw },
            LirIntOp::Shl => LirInstr::IShl { dst: result_raw, a: a_raw, b: b_raw },
            LirIntOp::Shr => LirInstr::IShr { dst: result_raw, a: a_raw, b: b_raw },
        };
        self.emit(instr);
        if self.raw_ints_enabled {
            self.mark_raw(result_raw, RawKind::Int);
            return result_raw;
        }

        let dst = self.fresh_var();
        self.emit(LirInstr::BoxInt { dst, raw: result_raw });
        dst
    }

    /// Lower typed integer comparison: compare the raw words (unboxing
    /// them first where Ints are uniform), and tag the result as a Bool.
    fn lower_int_cmp(&mut self, cmp_op: CmpOp, args: &[LirVar]) -> LirVar {
        let (a_raw, b_raw) = if self.raw_ints_enabled {
            (self.as_raw(args[0], RawKind::Int), self.as_raw(args[1], RawKind::Int))
        } else {
            let a_raw = self.fresh_var();
            let b_raw = self.fresh_var();
            // @KI-039: either word may be a box.
            self.emit(LirInstr::UnboxInt { dst: a_raw, val: args[0], release: false });
            self.emit(LirInstr::UnboxInt { dst: b_raw, val: args[1], release: false });
            (a_raw, b_raw)
        };

        let cmp_result = self.fresh_var();
        self.emit(LirInstr::ICmp { dst: cmp_result, op: cmp_op, a: a_raw, b: b_raw });

        let dst = self.fresh_var();
        self.emit(LirInstr::TagBool { dst, raw: cmp_result });
        dst
    }

    // ── Phase 3: Pattern matching ────────────────────────────────────

    /// Lower a `Case` expression to LIR blocks with branches/switches.
    fn lower_case(&mut self, scrutinee: &CoreExpr, alts: &[CoreAlt]) -> LirVar {
        let scrut = self.lower_expr(scrutinee);

        // Single wildcard/var alt: no branching needed.
        if alts.len() == 1 {
            return self.lower_single_alt(scrut, &alts[0]);
        }

        if alts.iter().any(|alt| alt.guard.is_some()) {
            let join_idx = self.new_block();
            let join_id = self.func.blocks[join_idx].id;
            let result_var = self.fresh_var();
            self.func.blocks[join_idx].params.push(result_var);
            self.lower_case_chain(scrut, alts, join_id);
            self.switch_to_block(join_idx);
            return result_var;
        }

        // Create a join block where all alt branches merge their results.
        let join_idx = self.new_block();
        let join_id = self.func.blocks[join_idx].id;
        let result_var = self.fresh_var();
        self.func.blocks[join_idx].params.push(result_var);

        // Classify patterns to decide dispatch strategy.
        let has_lit = alts.iter().any(|a| matches!(a.pat, CorePat::Lit(_)));
        let has_con = alts
            .iter()
            .any(|a| matches!(a.pat, CorePat::Con { .. } | CorePat::EmptyList | CorePat::Tuple(_)));

        if has_lit {
            self.lower_case_lit(scrut, alts, join_id);
        } else if has_con {
            self.lower_case_con(scrut, alts, join_id);
        } else {
            // All wildcards/vars — just take the first alt.
            let val = self.lower_single_alt(scrut, &alts[0]);
            self.emit(LirInstr::Copy { dst: result_var, src: val });
            self.set_terminator(LirTerminator::Jump(join_id));
            self.switch_to_block(join_idx);
            return result_var;
        }

        // Switch to join block for subsequent code.
        self.switch_to_block(join_idx);
        result_var
    }

    /// Lowers a `match`. With `want_raw` its arms join raw words.
    fn lower_case_aether(
        &mut self,
        scrutinee: &AetherExpr,
        alts: &[AetherAlt],
        want_raw: Option<RawKind>,
    ) -> LirVar {
        let scrut = self.lower_expr_aether(scrutinee);

        if alts.len() == 1 {
            return self.lower_single_alt_aether(scrut, &alts[0], want_raw);
        }

        if alts.iter().any(|alt| alt.guard.is_some()) {
            let join_idx = self.new_block();
            let join_id = self.func.blocks[join_idx].id;
            let result_var = self.fresh_var();
            self.func.blocks[join_idx].params.push(result_var);
            if let Some(kind) = want_raw {
                self.mark_raw(result_var, kind);
            }
            self.lower_case_chain_aether(scrut, alts, join_id);
            self.switch_to_block(join_idx);
            return result_var;
        }

        let join_idx = self.new_block();
        let join_id = self.func.blocks[join_idx].id;
        let result_var = self.fresh_var();
        self.func.blocks[join_idx].params.push(result_var);
        if let Some(kind) = want_raw {
            self.mark_raw(result_var, kind);
        }

        let has_lit = alts.iter().any(|a| matches!(a.pat, CorePat::Lit(_)));
        let has_con = alts
            .iter()
            .any(|a| matches!(a.pat, CorePat::Con { .. } | CorePat::EmptyList | CorePat::Tuple(_)));

        if has_lit {
            self.lower_case_lit_aether(scrut, alts, join_id);
        } else if has_con {
            self.lower_case_con_aether(scrut, alts, join_id);
        } else {
            let val = self.lower_single_alt_aether(scrut, &alts[0], want_raw);
            self.emit(LirInstr::Copy { dst: result_var, src: val });
            self.set_terminator(LirTerminator::Jump(join_id));
            self.switch_to_block(join_idx);
            return result_var;
        }

        self.switch_to_block(join_idx);
        result_var
    }

    /// Lower a single case alternative (bind pattern vars, evaluate body).
    fn lower_single_alt(&mut self, scrut: LirVar, alt: &CoreAlt) -> LirVar {
        self.bind_pattern(scrut, &alt.pat, true);
        if let Some(guard) = &alt.guard {
            // Guards: evaluate guard, if false fall through.
            // For now, just evaluate guard and ignore it (Phase 3 simplification).
            let _guard_val = self.lower_expr(guard);
        }
        self.lower_expr(&alt.rhs)
    }

    fn lower_single_alt_aether(
        &mut self,
        scrut: LirVar,
        alt: &AetherAlt,
        want_raw: Option<RawKind>,
    ) -> LirVar {
        self.bind_pattern(scrut, &alt.pat, false);
        if let Some(guard) = &alt.guard {
            let _guard_val = self.lower_expr_aether(guard);
        }
        self.lower_tail_aether(&alt.rhs, want_raw)
    }

    fn lower_case_lit_aether(&mut self, scrut: LirVar, alts: &[AetherAlt], join_block: BlockId) {
        for alt in alts {
            match &alt.pat {
                CorePat::Lit(lit) => {
                    let (raw_cmp, negate) = if matches!(lit, CoreLit::Bool(true)) {
                        let raw = self.fresh_var();
                        self.emit(LirInstr::UntagBool { dst: raw, val: scrut });
                        (raw, false)
                    } else if matches!(lit, CoreLit::Bool(false)) {
                        let raw = self.fresh_var();
                        self.emit(LirInstr::UntagBool { dst: raw, val: scrut });
                        (raw, true)
                    } else {
                        (self.literal_test(scrut, lit), false)
                    };

                    let then_idx = self.new_block();
                    let else_idx = self.new_block();
                    let then_id = BlockId(then_idx as u32);
                    let else_id = BlockId(else_idx as u32);

                    self.set_terminator(LirTerminator::Branch {
                        cond: raw_cmp,
                        then_block: if negate { else_id } else { then_id },
                        else_block: if negate { then_id } else { else_id },
                    });

                    self.switch_to_block(then_idx);
                    self.bind_pattern(scrut, &alt.pat, false);
                    let val = self.lower_arm_aether(&alt.rhs, join_block);
                    self.emit_copy_to_join_param(val, join_block);
                    self.set_terminator(LirTerminator::Jump(join_block));

                    self.switch_to_block(else_idx);
                }
                CorePat::Wildcard | CorePat::Var(_) => {
                    self.bind_pattern(scrut, &alt.pat, false);
                    let val = self.lower_arm_aether(&alt.rhs, join_block);
                    self.emit_copy_to_join_param(val, join_block);
                    self.set_terminator(LirTerminator::Jump(join_block));
                    return;
                }
                _ => {
                    let want_raw = self.func.blocks[join_block.0 as usize]
                        .params
                        .first()
                        .and_then(|p| self.raw_kind(*p));
                    let val = self.lower_single_alt_aether(scrut, alt, want_raw);
                    self.emit_copy_to_join_param(val, join_block);
                    self.set_terminator(LirTerminator::Jump(join_block));
                }
            }
        }
        self.set_terminator(LirTerminator::Unreachable);
    }

    /// Lower a Case on literal patterns — chain of if-else comparisons.
    fn lower_case_lit(&mut self, scrut: LirVar, alts: &[CoreAlt], join_block: BlockId) {
        for alt in alts {
            match &alt.pat {
                CorePat::Lit(lit) => {
                    // Phase 6 (Proposal 0140): for boolean scrutinees,
                    // untag directly instead of comparing with a boxed
                    // literal via `flux_rt_eq`.  For `false`, swap the
                    // branch targets to avoid negation.
                    let (raw_cmp, negate) = if matches!(lit, CoreLit::Bool(true)) {
                        let raw = self.fresh_var();
                        self.emit(LirInstr::UntagBool { dst: raw, val: scrut });
                        (raw, false)
                    } else if matches!(lit, CoreLit::Bool(false)) {
                        let raw = self.fresh_var();
                        self.emit(LirInstr::UntagBool { dst: raw, val: scrut });
                        (raw, true)
                    } else {
                        (self.literal_test(scrut, lit), false)
                    };

                    let then_idx = self.new_block();
                    let else_idx = self.new_block();
                    let then_id = BlockId(then_idx as u32);
                    let else_id = BlockId(else_idx as u32);

                    // For `case x of false -> ...`, branch to body when
                    // raw_cmp is 0 by swapping then/else targets.
                    self.set_terminator(LirTerminator::Branch {
                        cond: raw_cmp,
                        then_block: if negate { else_id } else { then_id },
                        else_block: if negate { then_id } else { else_id },
                    });

                    // Then: evaluate body, jump to join.
                    self.switch_to_block(then_idx);
                    self.bind_pattern(scrut, &alt.pat, true);
                    let val = self.lower_expr(&alt.rhs);
                    self.emit_copy_to_join_param(val, join_block);
                    self.set_terminator(LirTerminator::Jump(join_block));

                    // Else: continue chain.
                    self.switch_to_block(else_idx);
                }
                CorePat::Wildcard | CorePat::Var(_) => {
                    self.bind_pattern(scrut, &alt.pat, true);
                    let val = self.lower_expr(&alt.rhs);
                    self.emit_copy_to_join_param(val, join_block);
                    self.set_terminator(LirTerminator::Jump(join_block));
                    return; // default handled, done.
                }
                _ => {
                    let val = self.lower_single_alt(scrut, alt);
                    self.emit_copy_to_join_param(val, join_block);
                    self.set_terminator(LirTerminator::Jump(join_block));
                }
            }
        }
        // No default — unreachable.
        self.set_terminator(LirTerminator::Unreachable);
    }

    /// Lower a Case on constructor patterns (ADT, cons, None, Some, etc.).
    fn lower_case_con(&mut self, scrut: LirVar, alts: &[CoreAlt], join_block: BlockId) {
        if constructor_case_needs_refutable_field_checks(alts) {
            self.lower_case_con_chain(scrut, alts, join_block);
            return;
        }

        // Pre-allocate blocks for all alts.
        let mut alt_block_indices: Vec<usize> = Vec::new();
        for _alt in alts {
            alt_block_indices.push(self.new_block());
        }

        // Build MatchCtor arms from patterns.
        let mut arms: Vec<CtorArm> = Vec::new();
        let mut default_idx: Option<usize> = None;

        for (i, alt) in alts.iter().enumerate() {
            let block_id = BlockId(alt_block_indices[i] as u32);

            let (ctor_tag, field_pats) = match &alt.pat {
                CorePat::EmptyList => (CtorTag::EmptyList, vec![]),
                CorePat::Con { tag: core_tag, fields, .. } => {
                    let ct = match core_tag {
                        CoreTag::None => CtorTag::None,
                        CoreTag::Nil => CtorTag::EmptyList,
                        CoreTag::Some => CtorTag::Some,
                        CoreTag::Left => CtorTag::Left,
                        CoreTag::Right => CtorTag::Right,
                        CoreTag::Cons => CtorTag::Cons,
                        CoreTag::Named(name) => CtorTag::Named(self.resolve_name(*name)),
                    };
                    (ct, fields.clone())
                }
                CorePat::Tuple(fields) => (CtorTag::Tuple, fields.clone()),
                CorePat::Wildcard | CorePat::Var(_) | CorePat::Lit(_) => {
                    default_idx = Some(alt_block_indices[i]);
                    continue;
                }
            };

            // Create field binder LirVars for this arm.
            let field_binders: Vec<LirVar> = field_pats.iter().map(|_| self.fresh_var()).collect();
            self.mark_raw_binders(&ctor_tag, &field_binders);

            arms.push(CtorArm {
                tag: ctor_tag,
                field_binders: field_binders.clone(),
                target: block_id,
            });

            // Pre-bind pattern variables in the target block.
            // We'll bind them when we switch to the block below.
        }

        // Default block.
        let default_block_idx = default_idx.unwrap_or_else(|| {
            let idx = self.new_block();
            let save = self.current_block;
            self.switch_to_block(idx);
            self.set_terminator(LirTerminator::Unreachable);
            self.switch_to_block(save);
            idx
        });
        let default_id = BlockId(default_block_idx as u32);

        // Emit the MatchCtor terminator.
        self.set_terminator(LirTerminator::MatchCtor {
            scrutinee: scrut,
            arms: arms.clone(),
            default: default_id,
        });

        // Lower each alt's body, binding field binders from MatchCtor arms.
        let mut arm_idx = 0;
        for (i, alt) in alts.iter().enumerate() {
            self.switch_to_block(alt_block_indices[i]);

            match &alt.pat {
                CorePat::Wildcard | CorePat::Var(_) | CorePat::Lit(_) => {
                    // Default arm — bind scrutinee to variable if Var pattern.
                    if let CorePat::Var(binder) = &alt.pat {
                        self.bind_source(binder, scrut, LirVarKind::Pattern);
                    }
                }
                CorePat::EmptyList => {
                    // No fields to bind.
                    arm_idx += 1;
                }
                CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
                    // Bind field binders from the MatchCtor arm.
                    if arm_idx < arms.len() {
                        let binders = arms[arm_idx].field_binders.clone();
                        for (j, field_pat) in fields.iter().enumerate() {
                            if let Some(&binder) = binders.get(j) {
                                // A raw Float field reaches Core code as a box.
                                let binder = self.as_uniform(binder);
                                self.bind_pattern(binder, field_pat, true);
                            }
                        }
                    }
                    arm_idx += 1;
                }
            }

            let val = self.lower_expr(&alt.rhs);
            self.emit_copy_to_join_param(val, join_block);
            self.set_terminator(LirTerminator::Jump(join_block));
        }
    }

    fn lower_case_con_aether(&mut self, scrut: LirVar, alts: &[AetherAlt], join_block: BlockId) {
        let core_like_alts = alts
            .iter()
            .map(|alt| CoreAlt {
                pat: alt.pat.clone(),
                guard: None,
                rhs: CoreExpr::Lit(CoreLit::Int(0), alt.span),
                span: alt.span,
            })
            .collect::<Vec<_>>();
        if constructor_case_needs_refutable_field_checks(&core_like_alts) {
            self.lower_case_con_chain_aether(scrut, alts, join_block);
            return;
        }

        let mut alt_block_indices: Vec<usize> = Vec::new();
        for _alt in alts {
            alt_block_indices.push(self.new_block());
        }

        let mut arms: Vec<CtorArm> = Vec::new();
        let mut default_idx: Option<usize> = None;

        for (i, alt) in alts.iter().enumerate() {
            let block_id = BlockId(alt_block_indices[i] as u32);
            let (ctor_tag, field_pats) = match &alt.pat {
                CorePat::EmptyList => (CtorTag::EmptyList, vec![]),
                CorePat::Con { tag: core_tag, fields, .. } => {
                    let ct = match core_tag {
                        CoreTag::None => CtorTag::None,
                        CoreTag::Nil => CtorTag::EmptyList,
                        CoreTag::Some => CtorTag::Some,
                        CoreTag::Left => CtorTag::Left,
                        CoreTag::Right => CtorTag::Right,
                        CoreTag::Cons => CtorTag::Cons,
                        CoreTag::Named(name) => CtorTag::Named(self.resolve_name(*name)),
                    };
                    (ct, fields.clone())
                }
                CorePat::Tuple(fields) => (CtorTag::Tuple, fields.clone()),
                CorePat::Wildcard | CorePat::Var(_) | CorePat::Lit(_) => {
                    default_idx = Some(alt_block_indices[i]);
                    continue;
                }
            };

            let field_binders: Vec<LirVar> = field_pats.iter().map(|_| self.fresh_var()).collect();
            self.mark_raw_binders(&ctor_tag, &field_binders);

            arms.push(CtorArm {
                tag: ctor_tag,
                field_binders: field_binders.clone(),
                target: block_id,
            });
        }

        let default_block_idx = default_idx.unwrap_or_else(|| {
            let idx = self.new_block();
            let save = self.current_block;
            self.switch_to_block(idx);
            self.set_terminator(LirTerminator::Unreachable);
            self.switch_to_block(save);
            idx
        });
        let default_id = BlockId(default_block_idx as u32);

        self.set_terminator(LirTerminator::MatchCtor {
            scrutinee: scrut,
            arms: arms.clone(),
            default: default_id,
        });

        let mut arm_idx = 0;
        for (i, alt) in alts.iter().enumerate() {
            self.switch_to_block(alt_block_indices[i]);

            match &alt.pat {
                CorePat::Wildcard | CorePat::Var(_) | CorePat::Lit(_) => {
                    if let CorePat::Var(binder) = &alt.pat {
                        self.bind_source(binder, scrut, LirVarKind::Pattern);
                    }
                }
                CorePat::EmptyList => {
                    arm_idx += 1;
                }
                CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
                    if arm_idx < arms.len() {
                        let arm = &arms[arm_idx];
                        let mut tested = Vec::new();
                        for (j, field_pat) in fields.iter().enumerate() {
                            if j < arm.field_binders.len() {
                                let binder = arm.field_binders[j];
                                if is_tested_without_binding(field_pat) && !self.is_raw(binder) {
                                    tested.push(binder);
                                }
                                self.bind_pattern(binder, field_pat, false);
                            }
                        }
                        self.note_tested_fields(scrut, tested);
                    }
                    arm_idx += 1;
                }
            }

            let val = self.lower_arm_aether(&alt.rhs, join_block);
            self.emit_copy_to_join_param(val, join_block);
            self.set_terminator(LirTerminator::Jump(join_block));
        }
    }

    fn lower_case_con_chain(&mut self, scrut: LirVar, alts: &[CoreAlt], join_block: BlockId) {
        for alt in alts {
            let success_idx = self.new_block();
            let success_id = BlockId(success_idx as u32);
            let fail_idx = self.new_block();
            let fail_id = BlockId(fail_idx as u32);

            self.emit_pattern_check(scrut, &alt.pat, success_id, fail_id);

            self.switch_to_block(success_idx);
            self.bind_pattern(scrut, &alt.pat, true);
            self.lower_alt_success_with_guard(alt, join_block, fail_id);

            self.switch_to_block(fail_id.0 as usize);
        }

        self.set_terminator(LirTerminator::Unreachable);
    }

    fn lower_case_con_chain_aether(
        &mut self,
        scrut: LirVar,
        alts: &[AetherAlt],
        join_block: BlockId,
    ) {
        for alt in alts {
            let success_idx = self.new_block();
            let success_id = BlockId(success_idx as u32);
            let fail_idx = self.new_block();
            let fail_id = BlockId(fail_idx as u32);

            self.emit_pattern_check(scrut, &alt.pat, success_id, fail_id);

            self.switch_to_block(success_idx);
            self.bind_pattern(scrut, &alt.pat, false);
            self.lower_alt_success_with_guard_aether(alt, join_block, fail_id);

            self.switch_to_block(fail_id.0 as usize);
        }

        self.set_terminator(LirTerminator::Unreachable);
    }

    fn lower_case_chain(&mut self, scrut: LirVar, alts: &[CoreAlt], join_block: BlockId) {
        for alt in alts {
            let success_idx = self.new_block();
            let success_id = BlockId(success_idx as u32);
            let fail_idx = self.new_block();
            let fail_id = BlockId(fail_idx as u32);

            self.emit_pattern_check(scrut, &alt.pat, success_id, fail_id);

            self.switch_to_block(success_idx);
            self.bind_pattern(scrut, &alt.pat, true);
            self.lower_alt_success_with_guard(alt, join_block, fail_id);

            self.switch_to_block(fail_idx);
        }

        self.set_terminator(LirTerminator::Unreachable);
    }

    fn lower_case_chain_aether(&mut self, scrut: LirVar, alts: &[AetherAlt], join_block: BlockId) {
        for alt in alts {
            let success_idx = self.new_block();
            let success_id = BlockId(success_idx as u32);
            let fail_idx = self.new_block();
            let fail_id = BlockId(fail_idx as u32);

            self.emit_pattern_check(scrut, &alt.pat, success_id, fail_id);

            self.switch_to_block(success_idx);
            self.bind_pattern(scrut, &alt.pat, false);
            self.lower_alt_success_with_guard_aether(alt, join_block, fail_id);

            self.switch_to_block(fail_idx);
        }

        self.set_terminator(LirTerminator::Unreachable);
    }

    fn lower_alt_success_with_guard(
        &mut self,
        alt: &CoreAlt,
        join_block: BlockId,
        fail_block: BlockId,
    ) {
        if let Some(guard) = &alt.guard {
            let guard_val = self.lower_expr(guard);
            let guard_raw = self.fresh_var();
            self.emit(LirInstr::UntagBool { dst: guard_raw, val: guard_val });
            let body_idx = self.new_block();
            let body_id = BlockId(body_idx as u32);
            self.set_terminator(LirTerminator::Branch {
                cond: guard_raw,
                then_block: body_id,
                else_block: fail_block,
            });
            self.switch_to_block(body_idx);
        }

        let val = self.lower_expr(&alt.rhs);
        self.emit_copy_to_join_param(val, join_block);
        self.set_terminator(LirTerminator::Jump(join_block));
    }

    fn lower_alt_success_with_guard_aether(
        &mut self,
        alt: &AetherAlt,
        join_block: BlockId,
        fail_block: BlockId,
    ) {
        if let Some(guard) = &alt.guard {
            let guard_val = self.lower_expr_aether(guard);
            let guard_raw = self.fresh_var();
            self.emit(LirInstr::UntagBool { dst: guard_raw, val: guard_val });
            let body_idx = self.new_block();
            let body_id = BlockId(body_idx as u32);
            self.set_terminator(LirTerminator::Branch {
                cond: guard_raw,
                then_block: body_id,
                else_block: fail_block,
            });
            self.switch_to_block(body_idx);
        }

        let val = self.lower_arm_aether(&alt.rhs, join_block);
        self.emit_copy_to_join_param(val, join_block);
        self.set_terminator(LirTerminator::Jump(join_block));
    }

    /// The raw `i1` of `scrut == lit`, for a literal other than a Bool. A raw
    /// Int is compared as a word, and a raw Float as a double; anything else
    /// asks the runtime.
    fn literal_test(&mut self, scrut: LirVar, lit: &CoreLit) -> LirVar {
        match (lit, self.raw_kind(scrut)) {
            (CoreLit::Int(n), Some(RawKind::Int)) => {
                let lit_raw = self.fresh_var();
                self.emit(LirInstr::Const { dst: lit_raw, value: LirConst::Int(*n) });
                self.mark_raw(lit_raw, RawKind::Int);
                let raw = self.fresh_var();
                self.emit(LirInstr::ICmp { dst: raw, op: CmpOp::Eq, a: scrut, b: lit_raw });
                return raw;
            }
            (CoreLit::Float(f), Some(RawKind::Float)) => {
                let lit_raw = self.fresh_var();
                self.emit(LirInstr::Const { dst: lit_raw, value: LirConst::RawFloat(*f) });
                self.mark_raw(lit_raw, RawKind::Float);
                let raw = self.fresh_var();
                self.emit(LirInstr::FCmp { dst: raw, op: CmpOp::Eq, a: scrut, b: lit_raw });
                return raw;
            }
            _ => {}
        }
        let lit_var = self.lower_lit(lit);
        let cmp = self.fresh_var();
        self.emit(LirInstr::PrimCall {
            dst: Some(cmp),
            op: CorePrimOp::CmpEq,
            args: vec![scrut, lit_var],
        });
        let raw = self.fresh_var();
        self.emit(LirInstr::UntagBool { dst: raw, val: cmp });
        raw
    }

    fn emit_pattern_check(
        &mut self,
        scrut: LirVar,
        pat: &CorePat,
        success: BlockId,
        fail: BlockId,
    ) {
        match pat {
            CorePat::Wildcard | CorePat::Var(_) => {
                self.set_terminator(LirTerminator::Jump(success));
            }
            CorePat::Lit(lit) => {
                let raw_cmp = self.literal_test(scrut, lit);
                self.set_terminator(LirTerminator::Branch {
                    cond: raw_cmp,
                    then_block: success,
                    else_block: fail,
                });
            }
            CorePat::EmptyList => {
                let empty = self.fresh_var();
                self.emit(LirInstr::Const { dst: empty, value: LirConst::EmptyList });
                let cmp = self.fresh_var();
                self.emit(LirInstr::PrimCall {
                    dst: Some(cmp),
                    op: CorePrimOp::CmpEq,
                    args: vec![scrut, empty],
                });
                let raw_cmp = self.fresh_var();
                self.emit(LirInstr::UntagBool { dst: raw_cmp, val: cmp });
                self.set_terminator(LirTerminator::Branch {
                    cond: raw_cmp,
                    then_block: success,
                    else_block: fail,
                });
            }
            CorePat::Con { tag, fields } => {
                let next_idx = self.new_block();
                let next_id = BlockId(next_idx as u32);
                let field_binders: Vec<LirVar> = fields.iter().map(|_| self.fresh_var()).collect();
                let ctor_tag = match tag {
                    CoreTag::None => CtorTag::None,
                    CoreTag::Nil => CtorTag::EmptyList,
                    CoreTag::Some => CtorTag::Some,
                    CoreTag::Left => CtorTag::Left,
                    CoreTag::Right => CtorTag::Right,
                    CoreTag::Cons => CtorTag::Cons,
                    CoreTag::Named(name) => CtorTag::Named(self.resolve_name(*name)),
                };
                self.mark_raw_binders(&ctor_tag, &field_binders);
                self.set_terminator(LirTerminator::MatchCtor {
                    scrutinee: scrut,
                    arms: vec![CtorArm {
                        tag: ctor_tag,
                        field_binders: field_binders.clone(),
                        target: next_id,
                    }],
                    default: fail,
                });

                self.switch_to_block(next_idx);
                self.emit_field_pattern_checks(&field_binders, fields, success, fail);
            }
            CorePat::Tuple(fields) => {
                if fields.is_empty() {
                    self.set_terminator(LirTerminator::Jump(success));
                    return;
                }
                let field_vars: Vec<LirVar> = fields
                    .iter()
                    .enumerate()
                    .map(|(index, _)| {
                        let field_val = self.fresh_var();
                        self.emit(LirInstr::TupleGet { dst: field_val, tuple: scrut, index });
                        field_val
                    })
                    .collect();
                self.emit_field_pattern_checks(&field_vars, fields, success, fail);
            }
        }
    }

    fn emit_field_pattern_checks(
        &mut self,
        field_vars: &[LirVar],
        field_pats: &[CorePat],
        success: BlockId,
        fail: BlockId,
    ) {
        if field_vars.is_empty() || field_pats.is_empty() {
            self.set_terminator(LirTerminator::Jump(success));
            return;
        }

        for (index, (field_var, field_pat)) in field_vars.iter().zip(field_pats.iter()).enumerate()
        {
            let next_block = if index + 1 == field_vars.len() {
                success
            } else {
                BlockId(self.new_block() as u32)
            };
            self.emit_pattern_check(*field_var, field_pat, next_block, fail);
            if index + 1 < field_vars.len() {
                self.switch_to_block(next_block.0 as usize);
            }
        }
    }

    /// Writes a constructor over the unique `cell`, the fields `field_mask`
    /// leaves out kept as they are, releasing the old fields first if
    /// `release_old`. The cell held the same constructor, as Aether reuses
    /// a cell for no other, so its header already scans what this one's
    /// would and its last `raw` fields are raw Floats, which own nothing.
    fn write_over_cell(
        &mut self,
        cell: LirVar,
        ctor_tag: i32,
        field_vars: &[LirVar],
        field_mask: Option<u64>,
        release_old: bool,
        raw: u8,
    ) -> LirVar {
        let ptr = self.fresh_var();
        self.emit(LirInstr::UntagPtr { dst: ptr, val: cell });
        if release_old {
            for i in 0..field_vars.len() {
                if is_raw_field(raw, field_vars.len(), i) {
                    continue;
                }
                let old = self.fresh_var();
                self.emit(LirInstr::Load {
                    dst: old,
                    ptr,
                    offset: ADT_HEADER_SIZE + (i as i32) * 8,
                });
                self.emit(LirInstr::Drop { val: old });
            }
        }
        self.emit(LirInstr::StoreI32 { ptr, offset: 0, value: ctor_tag });
        self.emit(LirInstr::StoreI32 { ptr, offset: 4, value: count_word(field_vars.len(), raw) });
        for (i, fv) in field_vars.iter().enumerate() {
            if let Some(mask) = field_mask
                && mask & (1 << i) == 0
            {
                continue;
            }
            self.emit(LirInstr::Store { ptr, offset: ADT_HEADER_SIZE + (i as i32) * 8, val: *fv });
        }
        let tagged = self.fresh_var();
        self.emit(LirInstr::TagPtr { dst: tagged, ptr });
        tagged
    }

    /// Records the fields of `cell` its current arm only tested, for a
    /// unique path of that arm to release; an arm with none clears an
    /// earlier arm's.
    fn note_tested_fields(&mut self, cell: LirVar, tested: Vec<LirVar>) {
        if tested.is_empty() {
            self.tested_fields.remove(&cell);
        } else {
            self.tested_fields.insert(cell, tested);
        }
    }

    /// Binds the variables of `pat` to the parts of `scrut`. A raw Float
    /// field binds a raw word, but under `boxed_core`, a Core expression
    /// no boxing pass has seen, which reads every value as a uniform one,
    /// it binds a box.
    fn bind_pattern(&mut self, scrut: LirVar, pat: &CorePat, boxed_core: bool) {
        match pat {
            CorePat::Wildcard => {}
            CorePat::Var(binder) => {
                self.bind_source(binder, scrut, LirVarKind::Pattern);
            }
            CorePat::Lit(_) => {}
            CorePat::EmptyList => {}
            CorePat::Con { tag, fields, .. } => {
                if fields.is_empty() {
                    return;
                }
                let raw = self.tag_raw(tag);
                // Untag the pointer to access heap fields.
                let ptr = self.fresh_var();
                self.emit(LirInstr::UntagPtr { dst: ptr, val: scrut });
                let mut tested = Vec::new();
                for (i, field_pat) in fields.iter().enumerate() {
                    let mut field_val = self.fresh_var();
                    let offset = ADT_HEADER_SIZE + (i as i32) * 8;
                    self.emit(LirInstr::Load { dst: field_val, ptr, offset });
                    if is_raw_field(raw, fields.len(), i) {
                        self.mark_raw(field_val, RawKind::Float);
                        if boxed_core {
                            field_val = self.as_uniform(field_val);
                        }
                    } else if is_tested_without_binding(field_pat) {
                        tested.push(field_val);
                    }
                    self.bind_pattern(field_val, field_pat, boxed_core);
                }
                self.note_tested_fields(scrut, tested);
            }
            CorePat::Tuple(fields) => {
                if fields.is_empty() {
                    return;
                }
                let mut tested = Vec::new();
                for (i, field_pat) in fields.iter().enumerate() {
                    let field_val = self.fresh_var();
                    self.emit(LirInstr::TupleGet { dst: field_val, tuple: scrut, index: i });
                    if is_tested_without_binding(field_pat) {
                        tested.push(field_val);
                    }
                    self.bind_pattern(field_val, field_pat, boxed_core);
                }
                self.note_tested_fields(scrut, tested);
            }
        }
    }

    // ── Raw Float fields (proposal 0210 S2) ──────────────────────────

    /// How many trailing fields of the constructor `name` its cell stores
    /// as raw Floats.
    fn ctor_raw(&self, name: &str) -> u8 {
        self.program.constructor_raw.get(name).copied().unwrap_or(0)
    }

    /// The same for a constructor tag: a built-in constructor's fields are
    /// typed by a parameter, so none is raw.
    fn tag_raw(&self, tag: &CoreTag) -> u8 {
        match tag {
            CoreTag::Named(name) => self.ctor_raw(&self.resolve_name(*name)),
            _ => 0,
        }
    }

    fn ctor_tag_raw(&self, tag: &CtorTag) -> u8 {
        match tag {
            CtorTag::Named(name) => self.ctor_raw(name),
            _ => 0,
        }
    }

    /// `fields` as a cell stores them: the last `raw` as raw Floats.
    fn ctor_field_words(&mut self, raw: u8, fields: Vec<LirVar>) -> Vec<LirVar> {
        let count = fields.len();
        fields
            .into_iter()
            .enumerate()
            .map(
                |(i, var)| {
                    if is_raw_field(raw, count, i) { self.as_raw(var, RawKind::Float) } else { var }
                },
            )
            .collect()
    }

    /// Marks the binders a match arm of `tag` loads from raw Float fields.
    fn mark_raw_binders(&mut self, tag: &CtorTag, binders: &[LirVar]) {
        let raw = self.ctor_tag_raw(tag);
        for (i, binder) in binders.iter().enumerate() {
            if is_raw_field(raw, binders.len(), i) {
                self.mark_raw(*binder, RawKind::Float);
            }
        }
    }

    // ── Phase 3: Constructor lowering ────────────────────────────────

    /// Lower a `Con` expression (ADT, cons, some, none, etc.).
    fn lower_con(&mut self, tag: &CoreTag, fields: &[CoreExpr]) -> LirVar {
        let field_vars: Vec<LirVar> = fields.iter().map(|f| self.lower_expr(f)).collect();
        self.lower_con_from_vars(tag, field_vars)
    }

    fn lower_con_from_aether(&mut self, tag: &CoreTag, fields: &[AetherExpr]) -> LirVar {
        let field_vars: Vec<LirVar> = fields.iter().map(|f| self.lower_expr_aether(f)).collect();
        self.lower_con_from_vars(tag, field_vars)
    }

    fn lower_con_from_vars(&mut self, tag: &CoreTag, field_vars: Vec<LirVar>) -> LirVar {
        match tag {
            CoreTag::None | CoreTag::Nil => {
                // Immediate values — no heap allocation.
                let dst = self.fresh_var();
                let value =
                    if matches!(tag, CoreTag::Nil) { LirConst::EmptyList } else { LirConst::None };
                self.emit(LirInstr::Const { dst, value });
                dst
            }
            CoreTag::Some | CoreTag::Left | CoreTag::Right | CoreTag::Cons => {
                let ctor_tag = match tag {
                    CoreTag::Some => SOME_TAG,
                    CoreTag::Left => LEFT_TAG,
                    CoreTag::Right => RIGHT_TAG,
                    CoreTag::Cons => CONS_TAG,
                    _ => unreachable!(),
                };
                let dst = self.fresh_var();
                self.emit(LirInstr::MakeCtor {
                    dst,
                    ctor_tag,
                    ctor_name: None, // built-in ctors don't need a name
                    fields: field_vars,
                    raw: 0,
                });
                dst
            }
            CoreTag::Named(name) => {
                let ctor_name = self.resolve_name(*name);
                let ctor_tag = constructor_tag(&ctor_name);
                let raw = self.ctor_raw(&ctor_name);
                let field_vars = self.ctor_field_words(raw, field_vars);
                let dst = self.fresh_var();
                self.emit(LirInstr::MakeCtor {
                    dst,
                    ctor_tag,
                    ctor_name: Some(ctor_name),
                    fields: field_vars,
                    raw,
                });
                dst
            }
        }
    }
}

/// Internal enum for typed integer binary operations.
enum LirIntOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Or,
    Xor,
    Shl,
    Shr,
}

// ── Top-level definition lowering ────────────────────────────────────────────

/// Lower a single `CoreDef` to a `LirFunction`.
///
/// `binder_func_map` maps sibling function binder IDs to their LIR function
/// indices, so cross-function references emit `MakeClosure` instead of
/// `None` placeholders.
struct LowerDefCtx<'a> {
    program: &'a mut LirProgram,
    binder_func_map: &'a HashMap<CoreBinderId, LirFuncId>,
    qualified_names: &'a HashMap<CoreBinderId, String>,
    name_binder_map: &'a HashMap<crate::syntax::Identifier, Vec<CoreBinderId>>,
    interner: Option<&'a Interner>,
    globals_map: Option<&'a HashMap<String, usize>>,
    extern_symbols: Option<&'a HashMap<String, ImportedNativeSymbol>>,
    top_level_value_map: &'a HashMap<CoreBinderId, TopLevelValue<'a>>,
    /// See `FnLower::raw_ints_enabled`.
    raw_ints_enabled: bool,
    parameterized_effects_in_program: &'a HashSet<Identifier>,
    async_effect_binders: &'a HashSet<CoreBinderId>,
}

/// What a top-level `let` binds, built again at each use.
#[derive(Clone, Copy)]
enum TopLevelValue<'a> {
    Core(&'a CoreExpr),
    /// @KI-368: from Aether, so a function inside releases what it borrows.
    Planned(&'a AetherExpr),
}

fn lir_symbol_name_for_def(
    binder_id: CoreBinderId,
    is_anonymous: bool,
    qualified_names: &HashMap<CoreBinderId, String>,
    debug_name: &str,
) -> String {
    if is_anonymous {
        return format!("expr_{}", binder_id.0);
    }
    qualified_names.get(&binder_id).cloned().unwrap_or_else(|| debug_name.to_string())
}

fn lower_def(def: &CoreDef, ctx: LowerDefCtx<'_>) -> LirFunction {
    let func_id = LirFuncId(def.binder.id.0);
    let debug_name = format!("def_{}", def.binder.id.0);
    let qualified_name =
        lir_symbol_name_for_def(def.binder.id, def.is_anonymous, ctx.qualified_names, &debug_name);
    let mut ctx = FnLower::new(
        debug_name,
        func_id,
        qualified_name,
        FnLowerCtx {
            program: ctx.program,
            interner: ctx.interner,
            globals_map: ctx.globals_map,
            extern_symbols: ctx.extern_symbols,
            name_binder_map: ctx.name_binder_map,
            binder_func_id_map: ctx.binder_func_map,
            qualified_names: ctx.qualified_names,
            top_level_value_map: ctx.top_level_value_map,
            raw_ints_enabled: ctx.raw_ints_enabled,
            parameterized_effects_in_program: ctx.parameterized_effects_in_program,
            async_indirect_calls: ctx.async_effect_binders.contains(&def.binder.id),
        },
    );
    ctx.func.is_dict_def =
        def.is_dict_def || crate::types::class_env::is_dictionary_name(&ctx.func.qualified_name);
    let name =
        if def.is_anonymous { ctx.func.qualified_name.clone() } else { ctx.name_of(def.name) };
    ctx.place(LirFnKind::Named(name), LirLoc::from_span(def.span));
    if let Some(debug) = ctx.func.debug.as_mut() {
        debug.artificial = ctx.func.is_dict_def;
    }

    // Register top-level binders for direct call resolution.
    // Unlike the old approach (which created MakeClosure for every sibling),
    // we only record the binder→func_id mapping.  Closures are created lazily
    // in lower_expr(Var) only when a function is used as a higher-order value.
    // Direct calls (CallKind::Direct) don't need closure objects at all.
    // This follows GHC's approach: known calls are free, closures are only
    // created when functions escape as values.

    // Set result representation from HM-inferred return type.
    ctx.func.result_rep = result_rep_for_def_expr(&def.expr, def.result_ty.as_ref());

    // If the def is a lambda, register its parameters.
    let body = match &def.expr {
        CoreExpr::Lam { params, param_types, body, .. } => {
            for (index, param) in params.iter().enumerate() {
                let pv = ctx.fresh_var();
                ctx.bind_param(param, pv);
                ctx.func.params.push(pv);
                ctx.func.param_reps.push(param_rep(
                    ctx.raw_ints_enabled,
                    param,
                    param_types.get(index).and_then(|ty| ty.as_ref()),
                ));
            }
            body.as_ref()
        }
        other => other,
    };

    let result = ctx.lower_expr(body);
    ctx.set_terminator(LirTerminator::Return(result));

    ctx.func
}

/// Whether `rhs` unboxes a variable of `var`'s own name: explicit boxing's
/// `let x = UnboxIntMove(x)`, or its Float twin.
fn is_unbox_of_same_name(var: &CoreBinder, rhs: &AetherExpr) -> bool {
    matches!(
        rhs,
        AetherExpr::PrimOp {
            op: CorePrimOp::UnboxInt
                | CorePrimOp::UnboxIntMove
                | CorePrimOp::UnboxFloat
                | CorePrimOp::UnboxFloatMove,
            args,
            ..
        }
            if matches!(args.as_slice(), [AetherExpr::Var { var: source, .. }] if source.name == var.name)
    )
}

/// How a def is lowered as a raw Int worker (proposal 0209).
struct AsWorker {
    id: LirFuncId,
    abi: crate::aether::workers::WorkerAbi,
    /// Whether the def keeps its own function as a tagged wrapper, which
    /// makes the worker `X$w`. A consuming clone has no wrapper.
    wrapped: bool,
}

fn lower_aether_def(
    def: &crate::aether::AetherDef,
    ctx: LowerDefCtx<'_>,
    worker: Option<&AsWorker>,
) -> LirFunction {
    let func_id = worker.map_or(LirFuncId(def.binder.id.0), |worker| worker.id);
    let debug_name = format!("def_{}", def.binder.id.0);
    let mut qualified_name =
        lir_symbol_name_for_def(def.binder.id, def.is_anonymous, ctx.qualified_names, &debug_name);
    if worker.is_some_and(|worker| worker.wrapped) {
        qualified_name.push_str("$w");
    }
    let is_dict_def =
        def.is_dict_def || crate::types::class_env::is_dictionary_name(&qualified_name);
    let mut ctx = FnLower::new(
        debug_name,
        func_id,
        qualified_name,
        FnLowerCtx {
            program: ctx.program,
            interner: ctx.interner,
            globals_map: ctx.globals_map,
            extern_symbols: ctx.extern_symbols,
            name_binder_map: ctx.name_binder_map,
            binder_func_id_map: ctx.binder_func_map,
            qualified_names: ctx.qualified_names,
            top_level_value_map: ctx.top_level_value_map,
            // explicit_boxing leaves dictionaries alone, so their Ints stay
            // tagged words.
            raw_ints_enabled: ctx.raw_ints_enabled && !is_dict_def,
            parameterized_effects_in_program: ctx.parameterized_effects_in_program,
            async_indirect_calls: ctx.async_effect_binders.contains(&def.binder.id),
        },
    );
    ctx.func.is_dict_def = is_dict_def;
    ctx.cannot_yield = ctx.program.cannot_yield.contains(&def.binder.id);
    let name =
        if def.is_anonymous { ctx.func.qualified_name.clone() } else { ctx.name_of(def.name) };
    ctx.place(LirFnKind::Named(name), LirLoc::from_span(def.span));
    if let Some(debug) = ctx.func.debug.as_mut() {
        debug.artificial = ctx.func.is_dict_def;
    }

    ctx.func.result_rep = result_rep_for_aether_def_expr(&def.expr, def.result_ty.as_ref());
    // @KI-256: part b, raw Int workers for direct calls.
    if let Some(worker) = worker {
        ctx.func.is_worker = true;
        ctx.func.raw_result = worker.abi.raw_result;
    }

    let body = match &def.expr {
        AetherExpr::Lam { params, param_types, body, .. } => {
            for (index, param) in params.iter().enumerate() {
                let pv = ctx.fresh_var();
                if let Some(kind) = worker.and_then(|worker| worker.abi.raw_params[index]) {
                    ctx.mark_raw(pv, kind);
                }
                ctx.bind_param(param, pv);
                ctx.func.params.push(pv);
                ctx.func.param_reps.push(param_rep(
                    ctx.raw_ints_enabled,
                    param,
                    param_types.get(index).and_then(|ty| ty.as_ref()),
                ));
            }
            body.as_ref()
        }
        other => other,
    };

    let result = if let Some(kind) = ctx.func.raw_result {
        let result = ctx.lower_tail_aether(body, Some(kind));
        ctx.as_raw(result, kind)
    } else {
        ctx.lower_expr_aether(body)
    };
    ctx.set_terminator(LirTerminator::Return(result));

    ctx.func
}

/// The tagged function a worker's def keeps (proposal 0209): it unboxes the
/// raw positions, calls the worker and boxes a raw result. Closures, other
/// modules and the runtime call it by the def's id and symbol, as before. It
/// has no debug information, so a debugger stops in the worker only.
// @KI-256: part b, raw Int workers for direct calls.
fn lower_worker_wrapper(
    def: &crate::aether::AetherDef,
    ctx: LowerDefCtx<'_>,
    worker: &AsWorker,
) -> LirFunction {
    let func_id = LirFuncId(def.binder.id.0);
    let debug_name = format!("def_{}", def.binder.id.0);
    let qualified_name =
        lir_symbol_name_for_def(def.binder.id, def.is_anonymous, ctx.qualified_names, &debug_name);
    let mut ctx = FnLower::new(
        debug_name,
        func_id,
        qualified_name,
        FnLowerCtx {
            program: ctx.program,
            interner: ctx.interner,
            globals_map: ctx.globals_map,
            extern_symbols: ctx.extern_symbols,
            name_binder_map: ctx.name_binder_map,
            binder_func_id_map: ctx.binder_func_map,
            qualified_names: ctx.qualified_names,
            top_level_value_map: ctx.top_level_value_map,
            raw_ints_enabled: ctx.raw_ints_enabled,
            parameterized_effects_in_program: ctx.parameterized_effects_in_program,
            async_indirect_calls: false,
        },
    );
    // A closure of the def enters here, and the debugger names a fiber by
    // its entry, so the wrapper keeps the def's name. Artificial, with its
    // code at line 0, it is no place for a breakpoint to bind.
    let name = ctx.name_of(def.name);
    ctx.place(LirFnKind::Named(name), LirLoc::from_span(def.span));
    if let Some(debug) = ctx.func.debug.as_mut() {
        debug.artificial = true;
    }
    ctx.current_loc = LirLoc::NONE;
    ctx.func.result_rep = result_rep_for_aether_def_expr(&def.expr, def.result_ty.as_ref());
    let AetherExpr::Lam { params, .. } = &def.expr else {
        unreachable!("a worker is a function");
    };
    let mut args = Vec::with_capacity(params.len());
    for (index, (param, &raw)) in params.iter().zip(&worker.abi.raw_params).enumerate() {
        let pv = ctx.fresh_var();
        ctx.func.params.push(pv);
        if let Some(kind) = raw {
            ctx.func.param_reps.push(kind.uniform_rep());
            let dst = ctx.fresh_var();
            match kind {
                // Its borrow mode is `Owned`, so the unbox consumes the word.
                RawKind::Int => ctx.emit(LirInstr::UnboxInt { dst, val: pv, release: true }),
                // A Float parameter keeps the mode inference gave it
                // (proposal 0210): an owned box is let go after the read,
                // and a borrowed one is the caller's.
                RawKind::Float => {
                    let owned = def
                        .borrow_signature
                        .as_ref()
                        .and_then(|signature| signature.params.get(index))
                        .is_none_or(|mode| *mode == crate::aether::borrow_infer::BorrowMode::Owned);
                    ctx.emit(LirInstr::UnboxFloat { dst, val: pv, release: owned });
                }
            }
            ctx.mark_raw(dst, kind);
            args.push(dst);
        } else {
            ctx.func.param_reps.push(param.rep);
            args.push(pv);
        }
    }
    let cont_idx = ctx.new_block();
    let result = ctx.fresh_var();
    ctx.func.blocks[cont_idx].params.push(result);
    let dummy = ctx.fresh_var();
    ctx.emit(LirInstr::Const { dst: dummy, value: LirConst::None });
    ctx.set_terminator(LirTerminator::Call {
        dst: result,
        func: dummy,
        args,
        cont: BlockId(cont_idx as u32),
        kind: CallKind::Direct { func_id: worker.id },
        suppress_yield_check: false,
        yield_cont: None,
        held: None,
    });
    ctx.switch_to_block(cont_idx);
    if let Some(kind) = worker.abi.raw_result {
        ctx.mark_raw(result, kind);
    }
    let result = ctx.as_uniform(result);
    ctx.set_terminator(LirTerminator::Return(result));
    ctx.func
}

#[allow(clippy::too_many_arguments)]
fn lower_synthetic_main_core(
    program: &CoreProgram,
    lir: &mut LirProgram,
    interner: Option<&Interner>,
    globals_map: Option<&HashMap<String, usize>>,
    extern_symbols: Option<&HashMap<String, ImportedNativeSymbol>>,
    name_binder_map: &HashMap<crate::syntax::Identifier, Vec<CoreBinderId>>,
    binder_func_map: &HashMap<CoreBinderId, LirFuncId>,
    qualified_names: &HashMap<CoreBinderId, String>,
    raw_ints_enabled: bool,
    parameterized_effects_in_program: &HashSet<Identifier>,
) -> LirFunction {
    let synthetic_id = LirFuncId(
        program.defs.iter().map(|def| def.binder.id.0).max().unwrap_or(0).saturating_add(1),
    );
    let empty_values: HashMap<CoreBinderId, TopLevelValue<'_>> = HashMap::new();
    let mut ctx = FnLower::new(
        "main".to_string(),
        synthetic_id,
        "main".to_string(),
        FnLowerCtx {
            program: lir,
            interner,
            globals_map,
            extern_symbols,
            name_binder_map,
            binder_func_id_map: binder_func_map,
            qualified_names,
            top_level_value_map: &empty_values,
            raw_ints_enabled,
            parameterized_effects_in_program,
            async_indirect_calls: false,
        },
    );

    let mut last_value = None;
    for def in &program.defs {
        if matches!(def.expr, CoreExpr::Lam { .. }) {
            continue;
        }
        let value = ctx.lower_expr(&def.expr);
        ctx.bind(def.binder.id, value);
        if def.is_anonymous {
            last_value = Some(value);
        }
    }

    let result = last_value.unwrap_or_else(|| {
        let dst = ctx.fresh_var();
        ctx.emit(LirInstr::Const { dst, value: LirConst::None });
        dst
    });
    ctx.set_terminator(LirTerminator::Return(result));
    ctx.func
}

#[allow(clippy::too_many_arguments)]
fn lower_synthetic_main_aether(
    program: &crate::aether::AetherProgram,
    lir: &mut LirProgram,
    interner: Option<&Interner>,
    globals_map: Option<&HashMap<String, usize>>,
    extern_symbols: Option<&HashMap<String, ImportedNativeSymbol>>,
    name_binder_map: &HashMap<crate::syntax::Identifier, Vec<CoreBinderId>>,
    binder_func_map: &HashMap<CoreBinderId, LirFuncId>,
    qualified_names: &HashMap<CoreBinderId, String>,
    raw_ints_enabled: bool,
    parameterized_effects_in_program: &HashSet<Identifier>,
) -> LirFunction {
    let synthetic_id = LirFuncId(
        program.defs().iter().map(|def| def.binder.id.0).max().unwrap_or(0).saturating_add(1),
    );
    let empty_values: HashMap<CoreBinderId, TopLevelValue<'_>> = HashMap::new();
    let mut ctx = FnLower::new(
        "main".to_string(),
        synthetic_id,
        "main".to_string(),
        FnLowerCtx {
            program: lir,
            interner,
            globals_map,
            extern_symbols,
            name_binder_map,
            binder_func_id_map: binder_func_map,
            qualified_names,
            top_level_value_map: &empty_values,
            raw_ints_enabled,
            parameterized_effects_in_program,
            async_indirect_calls: false,
        },
    );

    let mut last_value = None;
    for def in program.defs() {
        if matches!(def.expr, AetherExpr::Lam { .. }) {
            continue;
        }
        let value = ctx.lower_expr_aether(&def.expr);
        ctx.bind(def.binder.id, value);
        if def.is_anonymous {
            last_value = Some(value);
        }
    }

    let result = last_value.unwrap_or_else(|| {
        let dst = ctx.fresh_var();
        ctx.emit(LirInstr::Const { dst, value: LirConst::None });
        dst
    });
    ctx.set_terminator(LirTerminator::Return(result));
    ctx.func
}

// ── Display ──────────────────────────────────────────────────────────────────

/// Pretty-print a `LirProgram` for `--dump-lir`.
pub fn display_program(program: &LirProgram) -> String {
    let mut out = String::new();
    for func in &program.functions {
        display_function(func, &mut out);
        out.push('\n');
    }
    out
}

fn display_function(func: &LirFunction, out: &mut String) {
    use std::fmt::Write;
    let params: Vec<String> = func.params.iter().map(|v| format!("{v}")).collect();
    if func.capture_vars.is_empty() {
        writeln!(out, "fn {} [{}] ({}) {{", func.qualified_name, func.id, params.join(", "))
            .unwrap();
    } else {
        let caps: Vec<String> = func.capture_vars.iter().map(|v| format!("{v}")).collect();
        writeln!(
            out,
            "fn {} [{}] ({}) captures [{}] {{",
            func.qualified_name,
            func.id,
            params.join(", "),
            caps.join(", ")
        )
        .unwrap();
    }
    for block in &func.blocks {
        display_block(block, out);
    }
    writeln!(out, "}}").unwrap();
}

fn display_block(block: &LirBlock, out: &mut String) {
    use std::fmt::Write;
    let params: Vec<String> = block.params.iter().map(|v| format!("{v}")).collect();
    if params.is_empty() {
        writeln!(out, "  {}:", block.id).unwrap();
    } else {
        writeln!(out, "  {}({}):", block.id, params.join(", ")).unwrap();
    }
    for instr in &block.instrs {
        writeln!(out, "    {}", display_instr(instr)).unwrap();
    }
    writeln!(out, "    {}", display_terminator(&block.terminator)).unwrap();
}

fn display_instr(instr: &LirInstr) -> String {
    match instr {
        LirInstr::Load { dst, ptr, offset } => format!("{dst} = load {ptr}[{offset}]"),
        LirInstr::Store { ptr, offset, val } => format!("store {ptr}[{offset}] = {val}"),
        LirInstr::StoreI32 { ptr, offset, value } => {
            format!("store_i32 {ptr}[{offset}] = {value}")
        }
        LirInstr::Alloc { dst, size, scan_fields, obj_tag } => {
            format!("{dst} = alloc({size}, scan={scan_fields}, tag={obj_tag})")
        }
        LirInstr::BoxInt { dst, raw } => format!("{dst} = box_int({raw})"),
        LirInstr::UnboxInt { dst, val, release } => {
            let how = if *release { "unbox_int_move" } else { "unbox_int" };
            format!("{dst} = {how}({val})")
        }
        LirInstr::BoxFloat { dst, raw } => format!("{dst} = box_float({raw})"),
        LirInstr::UnboxFloat { dst, val, release } => {
            let how = if *release { "unbox_float_move" } else { "unbox_float" };
            format!("{dst} = {how}({val})")
        }
        LirInstr::FBin { dst, op, a, b } => {
            let name = match op {
                crate::lir::LirFloatOp::Add => "fadd",
                crate::lir::LirFloatOp::Sub => "fsub",
                crate::lir::LirFloatOp::Mul => "fmul",
                crate::lir::LirFloatOp::Div => "fdiv",
            };
            format!("{dst} = {name}({a}, {b})")
        }
        LirInstr::FNeg { dst, a } => format!("{dst} = fneg({a})"),
        LirInstr::FCmp { dst, op, a, b } => format!("{dst} = fcmp {op}({a}, {b})"),
        LirInstr::FUnary { dst, op, a } => format!("{dst} = {op:?}({a})"),
        LirInstr::GetTag { dst, val } => format!("{dst} = get_tag({val})"),
        LirInstr::TagPtr { dst, ptr } => format!("{dst} = tag_ptr({ptr})"),
        LirInstr::UntagPtr { dst, val } => format!("{dst} = untag_ptr({val})"),
        LirInstr::TagBool { dst, raw } => format!("{dst} = tag_bool({raw})"),
        LirInstr::UntagBool { dst, val } => format!("{dst} = untag_bool({val})"),
        LirInstr::IAdd { dst, a, b } => format!("{dst} = iadd {a}, {b}"),
        LirInstr::ISub { dst, a, b } => format!("{dst} = isub {a}, {b}"),
        LirInstr::IMul { dst, a, b } => format!("{dst} = imul {a}, {b}"),
        LirInstr::IDiv { dst, a, b, .. } => format!("{dst} = idiv {a}, {b}"),
        LirInstr::IRem { dst, a, b, .. } => format!("{dst} = irem {a}, {b}"),
        LirInstr::IAnd { dst, a, b } => format!("{dst} = iand {a}, {b}"),
        LirInstr::IOr { dst, a, b } => format!("{dst} = ior {a}, {b}"),
        LirInstr::IXor { dst, a, b } => format!("{dst} = ixor {a}, {b}"),
        LirInstr::IShl { dst, a, b } => format!("{dst} = ishl {a}, {b}"),
        LirInstr::IShr { dst, a, b } => format!("{dst} = ishr {a}, {b}"),
        LirInstr::ICmp { dst, op, a, b } => format!("{dst} = icmp {op} {a}, {b}"),
        LirInstr::PrimCall { dst, op, args } => {
            let args_str: Vec<String> = args.iter().map(|v| format!("{v}")).collect();
            match dst {
                Some(d) => format!("{d} = call {:?}({})", op, args_str.join(", ")),
                None => format!("call {:?}({})", op, args_str.join(", ")),
            }
        }
        LirInstr::Dup { val } => format!("dup {val}"),
        LirInstr::Drop { val } => format!("drop {val}"),
        LirInstr::FreeShell { val } => format!("free_shell {val}"),
        LirInstr::IsUnique { dst, val } => format!("{dst} = is_unique({val})"),
        LirInstr::DropReuse { dst, val, size } => format!("{dst} = drop_reuse({val}, size={size})"),
        LirInstr::MakeClosure { dst, func_id, captures } => {
            let caps: Vec<String> = captures.iter().map(|v| format!("{v}")).collect();
            format!("{dst} = make_closure({func_id}, [{}])", caps.join(", "))
        }
        LirInstr::MakeExternClosure { dst, symbol, arity } => {
            format!("{dst} = make_extern_closure({symbol}, arity={arity})")
        }
        LirInstr::MakeArray { dst, elements } => {
            let es: Vec<String> = elements.iter().map(|v| format!("{v}")).collect();
            format!("{dst} = make_array([{}])", es.join(", "))
        }
        LirInstr::MakeTuple { dst, elements } => {
            let es: Vec<String> = elements.iter().map(|v| format!("{v}")).collect();
            format!("{dst} = make_tuple([{}])", es.join(", "))
        }
        LirInstr::MakeHash { dst, pairs } => {
            let ps: Vec<String> = pairs.iter().map(|v| format!("{v}")).collect();
            format!("{dst} = make_hash([{}])", ps.join(", "))
        }
        LirInstr::MakeList { dst, elements } => {
            let es: Vec<String> = elements.iter().map(|v| format!("{v}")).collect();
            format!("{dst} = make_list([{}])", es.join(", "))
        }
        LirInstr::Interpolate { dst, parts } => {
            let ps: Vec<String> = parts.iter().map(|v| format!("{v}")).collect();
            format!("{dst} = interpolate([{}])", ps.join(", "))
        }
        LirInstr::MakeCtor { dst, ctor_tag, ctor_name, fields, raw } => {
            let fs: Vec<String> = fields.iter().map(|v| format!("{v}")).collect();
            let name = ctor_name.as_deref().unwrap_or("?");
            let raw = if *raw > 0 { format!(", raw={raw}") } else { String::new() };
            format!("{dst} = make_ctor(tag={ctor_tag}, name={name}{raw}, [{}])", fs.join(", "))
        }
        LirInstr::Copy { dst, src } => format!("{dst} = copy {src}"),
        LirInstr::Const { dst, value } => format!("{dst} = const {value:?}"),
        LirInstr::TupleGet { dst, tuple, index } => format!("{dst} = tuple_get({tuple}, {index})"),
        LirInstr::GetGlobal { dst, global_idx } => format!("{dst} = get_global({global_idx})"),
    }
}

fn display_terminator(term: &LirTerminator) -> String {
    match term {
        LirTerminator::Return(v) => format!("ret {v}"),
        LirTerminator::Jump(block) => format!("jmp {block}"),
        LirTerminator::Branch { cond, then_block, else_block } => {
            format!("br {cond}, {then_block}, {else_block}")
        }
        LirTerminator::Switch { scrutinee, cases, default } => {
            let cases_str: Vec<String> =
                cases.iter().map(|(val, block)| format!("{val} -> {block}")).collect();
            format!("switch {scrutinee} [{}, default -> {default}]", cases_str.join(", "))
        }
        LirTerminator::TailCall { func, args, kind } => {
            let args_str: Vec<String> = args.iter().map(|v| format!("{v}")).collect();
            let kind_str = match kind {
                CallKind::Direct { func_id } => format!(" [direct {}]", func_id),
                CallKind::DirectClosure { func_id, captures } => {
                    let caps: Vec<String> = captures.iter().map(|v| format!("{v}")).collect();
                    format!(" [direct-closure {} [{}]]", func_id, caps.join(", "))
                }
                CallKind::DirectExtern { symbol } => format!(" [extern {}]", symbol),
                CallKind::Indirect { .. } => String::new(),
                CallKind::YieldTo => " [yield-to]".to_string(),
                CallKind::Prompt => " [prompt]".to_string(),
            };
            format!("tailcall {func}({}){kind_str}", args_str.join(", "))
        }
        LirTerminator::Call { dst, func, args, cont, kind, suppress_yield_check, .. } => {
            let args_str: Vec<String> = args.iter().map(|v| format!("{v}")).collect();
            let kind_str = match kind {
                CallKind::Direct { func_id } => format!(" [direct {}]", func_id),
                CallKind::DirectClosure { func_id, captures } => {
                    let caps: Vec<String> = captures.iter().map(|v| format!("{v}")).collect();
                    format!(" [direct-closure {} [{}]]", func_id, caps.join(", "))
                }
                CallKind::DirectExtern { symbol } => format!(" [extern {}]", symbol),
                CallKind::Indirect { .. } => String::new(),
                CallKind::YieldTo => " [yield-to]".to_string(),
                CallKind::Prompt => " [prompt]".to_string(),
            };
            let suppress_str = if *suppress_yield_check { " [suppress-yield-check]" } else { "" };
            format!(
                "{dst} = call {func}({}){kind_str}{suppress_str} -> {cont}",
                args_str.join(", "),
            )
        }
        LirTerminator::MatchCtor { scrutinee, arms, default } => {
            let arms_str: Vec<String> = arms
                .iter()
                .map(|arm| {
                    let fs: Vec<String> =
                        arm.field_binders.iter().map(|v| format!("{v}")).collect();
                    format!("{:?}({}) -> {}", arm.tag, fs.join(", "), arm.target)
                })
                .collect();
            format!("match_ctor {scrutinee} [{}, default -> {default}]", arms_str.join(", "))
        }
        LirTerminator::Unreachable => "unreachable".to_string(),
    }
}

/// Whether field `i` of a constructor of `count` fields, the last `raw` of
/// them raw Floats, is one of those.
fn is_raw_field(raw: u8, count: usize, i: usize) -> bool {
    i + usize::from(raw) >= count
}

/// A cell's count word: `{u16 count, u16 raw}`, as `flux_adt_count` and
/// `flux_adt_raw` read it.
pub(crate) fn count_word(count: usize, raw: u8) -> i32 {
    (count as i32 & 0xFFFF) | (i32::from(raw) << 16)
}

fn constructor_case_needs_refutable_field_checks(alts: &[CoreAlt]) -> bool {
    let mut seen_tags = HashSet::new();
    for alt in alts {
        match &alt.pat {
            CorePat::Con { tag, fields } => {
                let tag_key = format!("{tag:?}");
                if !seen_tags.insert(tag_key) {
                    return true;
                }
                if fields.iter().any(pattern_is_refutable) {
                    return true;
                }
            }
            CorePat::Tuple(fields) => {
                if fields.iter().any(pattern_is_refutable) {
                    return true;
                }
            }
            CorePat::EmptyList | CorePat::Wildcard | CorePat::Var(_) | CorePat::Lit(_) => {}
        }
    }
    false
}

fn pattern_is_refutable(pat: &CorePat) -> bool {
    match pat {
        CorePat::Wildcard | CorePat::Var(_) => false,
        CorePat::Lit(_) | CorePat::EmptyList | CorePat::Con { .. } | CorePat::Tuple(_) => true,
    }
}

// ── Free variable collection ─────────────────────────────────────────────────

/// Collect free variable binder IDs in a `CoreExpr`, in binder order: a
/// closure's captures are built from them, and a hash order would make two
/// lowerings of one program differ.
fn collect_free_vars(expr: &CoreExpr) -> BTreeSet<CoreBinderId> {
    let mut free = BTreeSet::new();
    let mut bound = HashSet::new();
    free_vars_rec(expr, &mut bound, &mut free);
    free
}

fn collect_parameterized_effects(program: &CoreProgram) -> HashSet<Identifier> {
    let mut effects = HashSet::new();
    for def in &program.defs {
        collect_parameterized_effects_rec(&def.expr, &mut effects);
    }
    effects
}

fn collect_parameterized_effects_aether(
    program: &crate::aether::AetherProgram,
) -> HashSet<Identifier> {
    let mut effects = HashSet::new();
    for def in program.defs() {
        collect_parameterized_effects_aether_rec(&def.expr, &mut effects);
    }
    effects
}

fn collect_parameterized_effects_rec(expr: &CoreExpr, effects: &mut HashSet<Identifier>) {
    match expr {
        CoreExpr::Var { .. } | CoreExpr::Lit(_, _) => {}
        CoreExpr::Lam { body, .. }
        | CoreExpr::Return { value: body, .. }
        | CoreExpr::TyLam { expr: body, .. }
        | CoreExpr::TyApp { expr: body, .. }
        | CoreExpr::Typed { expr: body, .. } => {
            collect_parameterized_effects_rec(body, effects);
        }
        CoreExpr::App { func, args, .. } => {
            collect_parameterized_effects_rec(func, effects);
            for arg in args {
                collect_parameterized_effects_rec(arg, effects);
            }
        }
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
            collect_parameterized_effects_rec(rhs, effects);
            collect_parameterized_effects_rec(body, effects);
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                collect_parameterized_effects_rec(rhs, effects);
            }
            collect_parameterized_effects_rec(body, effects);
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            collect_parameterized_effects_rec(scrutinee, effects);
            for alt in alts {
                if let Some(guard) = &alt.guard {
                    collect_parameterized_effects_rec(guard, effects);
                }
                collect_parameterized_effects_rec(&alt.rhs, effects);
            }
        }
        CoreExpr::Con { fields, .. } => {
            for field in fields {
                collect_parameterized_effects_rec(field, effects);
            }
        }
        CoreExpr::PrimOp { args, .. } | CoreExpr::Perform { args, .. } => {
            for arg in args {
                collect_parameterized_effects_rec(arg, effects);
            }
        }
        CoreExpr::Handle { body, effect, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                effects.insert(*effect);
                collect_parameterized_effects_rec(parameter, effects);
            }
            collect_parameterized_effects_rec(body, effects);
            for handler in handlers {
                collect_parameterized_effects_rec(&handler.body, effects);
            }
        }
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            collect_parameterized_effects_rec(object, effects);
        }
    }
}

fn collect_parameterized_effects_aether_rec(expr: &AetherExpr, effects: &mut HashSet<Identifier>) {
    match expr {
        AetherExpr::Var { .. } | AetherExpr::Lit(_, _) => {}
        AetherExpr::Lam { body, .. } | AetherExpr::Return { value: body, .. } => {
            collect_parameterized_effects_aether_rec(body, effects);
        }
        AetherExpr::App { func, args, .. } | AetherExpr::AetherCall { func, args, .. } => {
            collect_parameterized_effects_aether_rec(func, effects);
            for arg in args {
                collect_parameterized_effects_aether_rec(arg, effects);
            }
        }
        AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
            collect_parameterized_effects_aether_rec(rhs, effects);
            collect_parameterized_effects_aether_rec(body, effects);
        }
        AetherExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                collect_parameterized_effects_aether_rec(rhs, effects);
            }
            collect_parameterized_effects_aether_rec(body, effects);
        }
        AetherExpr::Case { scrutinee, alts, .. } => {
            collect_parameterized_effects_aether_rec(scrutinee, effects);
            for alt in alts {
                if let Some(guard) = &alt.guard {
                    collect_parameterized_effects_aether_rec(guard, effects);
                }
                collect_parameterized_effects_aether_rec(&alt.rhs, effects);
            }
        }
        AetherExpr::Con { fields, .. } | AetherExpr::PrimOp { args: fields, .. } => {
            for field in fields {
                collect_parameterized_effects_aether_rec(field, effects);
            }
        }
        AetherExpr::Perform { args, .. } => {
            for arg in args {
                collect_parameterized_effects_aether_rec(arg, effects);
            }
        }
        AetherExpr::Handle { body, effect, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                effects.insert(*effect);
                collect_parameterized_effects_aether_rec(parameter, effects);
            }
            collect_parameterized_effects_aether_rec(body, effects);
            for handler in handlers {
                collect_parameterized_effects_aether_rec(&handler.body, effects);
            }
        }
        AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
            collect_parameterized_effects_aether_rec(object, effects);
        }
        AetherExpr::Dup { body, .. }
        | AetherExpr::Drop { body, .. }
        | AetherExpr::FreeShell { body, .. } => {
            collect_parameterized_effects_aether_rec(body, effects);
        }
        AetherExpr::Reuse { fields, .. } => {
            for field in fields {
                collect_parameterized_effects_aether_rec(field, effects);
            }
        }
        AetherExpr::DropSpecialized { unique_body, shared_body, .. } => {
            collect_parameterized_effects_aether_rec(unique_body, effects);
            collect_parameterized_effects_aether_rec(shared_body, effects);
        }
    }
}

fn free_vars_rec(
    expr: &CoreExpr,
    bound: &mut HashSet<CoreBinderId>,
    free: &mut BTreeSet<CoreBinderId>,
) {
    match expr {
        CoreExpr::Var { var, .. } => {
            if let Some(b) = var.binder
                && !bound.contains(&b)
            {
                free.insert(b);
            }
        }
        CoreExpr::Lit(_, _) => {}
        CoreExpr::Lam { params, body, .. } => {
            let added: Vec<_> =
                params.iter().filter(|p| bound.insert(p.id)).map(|p| p.id).collect();
            free_vars_rec(body, bound, free);
            for id in added {
                bound.remove(&id);
            }
        }
        CoreExpr::App { func, args, .. } => {
            free_vars_rec(func, bound, free);
            for a in args {
                free_vars_rec(a, bound, free);
            }
        }
        CoreExpr::Let { var, rhs, body, .. } => {
            free_vars_rec(rhs, bound, free);
            let added = bound.insert(var.id);
            free_vars_rec(body, bound, free);
            if added {
                bound.remove(&var.id);
            }
        }
        CoreExpr::LetRec { var, rhs, body, .. } => {
            let added = bound.insert(var.id);
            free_vars_rec(rhs, bound, free);
            free_vars_rec(body, bound, free);
            if added {
                bound.remove(&var.id);
            }
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            let added: Vec<_> = bindings
                .iter()
                .filter(|(var, _)| bound.insert(var.id))
                .map(|(var, _)| var.id)
                .collect();
            for (_, rhs) in bindings {
                free_vars_rec(rhs, bound, free);
            }
            free_vars_rec(body, bound, free);
            for id in added {
                bound.remove(&id);
            }
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            free_vars_rec(scrutinee, bound, free);
            for alt in alts {
                let added = bind_pat(&alt.pat, bound);
                if let Some(g) = &alt.guard {
                    free_vars_rec(g, bound, free);
                }
                free_vars_rec(&alt.rhs, bound, free);
                for id in added {
                    bound.remove(&id);
                }
            }
        }
        CoreExpr::Con { fields, .. } | CoreExpr::PrimOp { args: fields, .. } => {
            for f in fields {
                free_vars_rec(f, bound, free);
            }
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => free_vars_rec(value, bound, free),
        CoreExpr::Perform { args, .. } => {
            for a in args {
                free_vars_rec(a, bound, free);
            }
        }
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                free_vars_rec(parameter, bound, free);
            }
            free_vars_rec(body, bound, free);
            for h in handlers {
                let mut added = vec![];
                if bound.insert(h.resume.id) {
                    added.push(h.resume.id);
                }
                for p in &h.params {
                    if bound.insert(p.id) {
                        added.push(p.id);
                    }
                }
                if let Some(state) = &h.state
                    && bound.insert(state.id)
                {
                    added.push(state.id);
                }
                free_vars_rec(&h.body, bound, free);
                for id in added {
                    bound.remove(&id);
                }
            }
        }
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            free_vars_rec(object, bound, free);
        }
    }
}

/// Bind pattern variables into the bound set, returning newly added IDs.
fn bind_pat(pat: &CorePat, bound: &mut HashSet<CoreBinderId>) -> Vec<CoreBinderId> {
    let mut added = vec![];
    match pat {
        CorePat::Var(b) => {
            if bound.insert(b.id) {
                added.push(b.id);
            }
        }
        CorePat::Con { fields, .. } => {
            for f in fields {
                added.extend(bind_pat(f, bound));
            }
        }
        CorePat::Tuple(fields) => {
            for f in fields {
                added.extend(bind_pat(f, bound));
            }
        }
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
    }
    added
}

fn suppress_yield_check_for_calls_into_block(blocks: &mut [LirBlock], target: BlockId) {
    for block in blocks {
        if let LirTerminator::Call { cont, kind, suppress_yield_check, .. } = &mut block.terminator
            && *cont == target
            && !matches!(kind, CallKind::YieldTo)
        {
            *suppress_yield_check = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_qualified_names, lir_symbol_name_for_def, result_rep_for_aether_def_expr,
        result_rep_for_def_expr, suppress_yield_check_for_calls_into_block,
    };
    use crate::aether::AetherExpr;
    use crate::aether::tail_resumptive::resumes_only_as_last_act;
    use crate::core::{
        CoreBinder, CoreBinderId, CoreDef, CoreExpr, CoreLit, CoreProgram, CoreTopLevelItem,
        CoreType, FluxRep,
    };
    use crate::diagnostics::position::{Position, Span};
    use crate::lir::{BlockId, CallKind, LirBlock, LirTerminator, LirVar};
    use crate::syntax::Identifier;

    fn mk_binder(id: u32, name: Identifier) -> CoreBinder {
        CoreBinder::new(CoreBinderId(id), name)
    }

    fn resume_call(resume: CoreBinder, arg: CoreBinder) -> AetherExpr {
        AetherExpr::App {
            func: Box::new(AetherExpr::bound_var(resume, Span::default())),
            args: vec![AetherExpr::bound_var(arg, Span::default())],
            span: Span::default(),
        }
    }

    fn add(left: AetherExpr, right: AetherExpr) -> AetherExpr {
        AetherExpr::PrimOp {
            op: crate::core::CorePrimOp::Add,
            args: vec![left, right],
            span: Span::default(),
        }
    }

    /// In an Aether program an Int let is a raw word, so the boxing primops
    /// lower to the instructions that box and unbox one; an unbox that
    /// consumes its word says so.
    #[test]
    fn the_int_boxing_primops_lower_to_the_box_and_unbox_instructions() {
        use crate::aether::{AetherDef, AetherProgram};
        use crate::core::CorePrimOp;
        let span = Span::default();
        for op in [CorePrimOp::BoxInt, CorePrimOp::UnboxInt, CorePrimOp::UnboxIntMove] {
            let [f, x] = [1, 2].map(|id| mk_binder(id, Identifier::new(id)));
            let expr = AetherExpr::Lam {
                params: vec![x],
                param_types: vec![],
                result_ty: None,
                body: Box::new(AetherExpr::PrimOp {
                    op,
                    args: vec![AetherExpr::bound_var(x, span)],
                    span,
                }),
                span,
            };
            let def = AetherDef::from_core(CoreDef::new(
                f,
                CoreExpr::Lit(CoreLit::Int(0), span),
                false,
                span,
            ));
            let program = AetherProgram::new(
                CoreProgram::new(Vec::new(), Vec::new()),
                vec![AetherDef { expr, ..def }],
                Vec::new(),
            );
            let lowered = super::lower_aether_program(&program);
            let function = &lowered.functions[0];
            let param = function.params[0];
            let instrs: Vec<_> = function.blocks.iter().flat_map(|b| b.instrs.iter()).collect();
            let lowered_to = |i: &&crate::lir::LirInstr| match (op, i) {
                (CorePrimOp::BoxInt, crate::lir::LirInstr::BoxInt { .. }) => true,
                (CorePrimOp::UnboxInt, crate::lir::LirInstr::UnboxInt { val, release, .. }) => {
                    *val == param && !*release
                }
                (CorePrimOp::UnboxIntMove, crate::lir::LirInstr::UnboxInt { val, release, .. }) => {
                    *val == param && *release
                }
                _ => false,
            };
            assert!(instrs.iter().any(lowered_to), "{op:?}: {instrs:?}");
            assert!(
                !instrs.iter().any(|i| matches!(i, crate::lir::LirInstr::PrimCall { .. })),
                "{op:?}: {instrs:?}"
            );
        }
    }

    /// KI-039: native code holds an Int inline in 63 bits, so a literal of
    /// 2^50, past the VM's inline range but well inside native's, is an
    /// inline constant.
    #[test]
    fn a_literal_inside_63_bits_is_inline_ki039() {
        use crate::aether::{AetherDef, AetherProgram};
        let span = Span::default();
        let [f, x] = [1, 2].map(|id| mk_binder(id, Identifier::new(id)));
        let value = 1i64 << 50;
        let expr = AetherExpr::Lam {
            params: vec![x],
            param_types: vec![],
            result_ty: None,
            body: Box::new(AetherExpr::Lit(CoreLit::Int(value), span)),
            span,
        };
        let def = AetherDef::from_core(CoreDef::new(
            f,
            CoreExpr::Lit(CoreLit::Int(0), span),
            false,
            span,
        ));
        let def = AetherDef { expr, ..def };
        let program =
            AetherProgram::new(CoreProgram::new(Vec::new(), Vec::new()), vec![def], Vec::new());
        let lowered = super::lower_aether_program(&program);
        let consts: Vec<_> = lowered
            .functions
            .iter()
            .flat_map(|func| func.blocks.iter())
            .flat_map(|block| block.instrs.iter())
            .filter_map(|instr| match instr {
                crate::lir::LirInstr::Const { value, .. } => Some(value.clone()),
                _ => None,
            })
            .collect();
        assert!(
            consts.contains(&crate::lir::LirConst::Tagged(crate::lir::nanbox_tag_int(value))),
            "{consts:?}"
        );
    }

    /// KI-039: a literal outside 63 bits is a `BigInt`, which native code
    /// will box; until then it is truncated, as before.
    #[test]
    fn a_literal_outside_63_bits_is_a_big_int_ki039() {
        use crate::aether::{AetherDef, AetherProgram};
        let span = Span::default();
        let [f, x] = [1, 2].map(|id| mk_binder(id, Identifier::new(id)));
        let value = 1i64 << 62;
        let expr = AetherExpr::Lam {
            params: vec![x],
            param_types: vec![],
            result_ty: None,
            body: Box::new(AetherExpr::Lit(CoreLit::Int(value), span)),
            span,
        };
        let def = AetherDef::from_core(CoreDef::new(
            f,
            CoreExpr::Lit(CoreLit::Int(0), span),
            false,
            span,
        ));
        let def = AetherDef { expr, ..def };
        let program =
            AetherProgram::new(CoreProgram::new(Vec::new(), Vec::new()), vec![def], Vec::new());
        let lowered = super::lower_aether_program(&program);
        let consts: Vec<_> = lowered
            .functions
            .iter()
            .flat_map(|func| func.blocks.iter())
            .flat_map(|block| block.instrs.iter())
            .filter_map(|instr| match instr {
                crate::lir::LirInstr::Const { value, .. } => Some(value.clone()),
                _ => None,
            })
            .collect();
        assert!(consts.contains(&crate::lir::LirConst::BigInt(value)), "{consts:?}");
    }

    /// `case xs of [h | t] -> drop_spec xs { unique -> free_shell xs in h,
    /// shared -> dup h in drop xs in h }`: the cell's block is freed alone,
    /// on the path the uniqueness check takes, and nowhere else.
    #[test]
    fn a_freed_shell_is_freed_on_the_unique_branch_only() {
        use crate::aether::{AetherAlt, AetherDef, AetherProgram};
        use crate::core::{CorePat, CoreTag, CoreVarRef};
        let span = Span::default();
        let [f, xs, h, t] = [1, 2, 3, 4].map(|id| mk_binder(id, Identifier::new(id)));
        let var = |binder| AetherExpr::bound_var(binder, span);
        let specialized = AetherExpr::DropSpecialized {
            scrutinee: CoreVarRef::resolved(&xs),
            unique_body: Box::new(AetherExpr::FreeShell {
                var: CoreVarRef::resolved(&xs),
                body: Box::new(var(h)),
                span,
            }),
            shared_body: Box::new(AetherExpr::Dup {
                var: CoreVarRef::resolved(&h),
                body: Box::new(AetherExpr::Drop {
                    var: CoreVarRef::resolved(&xs),
                    body: Box::new(var(h)),
                    span,
                }),
                span,
            }),
            span,
        };
        let body = AetherExpr::Case {
            scrutinee: Box::new(var(xs)),
            alts: vec![
                AetherAlt {
                    pat: CorePat::Con {
                        tag: CoreTag::Cons,
                        fields: vec![CorePat::Var(h), CorePat::Var(t)],
                    },
                    guard: None,
                    rhs: specialized,
                    span,
                },
                AetherAlt {
                    pat: CorePat::Wildcard,
                    guard: None,
                    rhs: AetherExpr::Lit(CoreLit::Int(0), span),
                    span,
                },
            ],
            join_ty: None,
            span,
        };
        let expr = AetherExpr::Lam {
            params: vec![xs],
            param_types: vec![],
            result_ty: None,
            body: Box::new(body),
            span,
        };
        let def = AetherDef::from_core(CoreDef::new(
            f,
            CoreExpr::Lit(CoreLit::Int(0), span),
            false,
            span,
        ));
        let def = AetherDef { expr, ..def };
        let program =
            AetherProgram::new(CoreProgram::new(Vec::new(), Vec::new()), vec![def], Vec::new());
        let lowered = super::lower_aether_program(&program);
        let func = lowered
            .functions
            .iter()
            .find(|func| {
                func.blocks.iter().any(|block| {
                    block
                        .instrs
                        .iter()
                        .any(|instr| matches!(instr, crate::lir::LirInstr::FreeShell { .. }))
                })
            })
            .unwrap_or_else(|| panic!("no free_shell in {}", super::display_program(&lowered)));
        let unique_block = func
            .blocks
            .iter()
            .find_map(|block| {
                let is_unique = block.instrs.iter().find_map(|instr| match instr {
                    crate::lir::LirInstr::IsUnique { dst, .. } => Some(*dst),
                    _ => None,
                })?;
                match block.terminator {
                    LirTerminator::Branch { cond, then_block, .. } if cond == is_unique => {
                        Some(then_block)
                    }
                    _ => None,
                }
            })
            .expect("a uniqueness check");
        for block in &func.blocks {
            let frees = block
                .instrs
                .iter()
                .filter(|instr| matches!(instr, crate::lir::LirInstr::FreeShell { .. }))
                .count();
            let expected = usize::from(block.id == unique_block);
            assert_eq!(frees, expected, "{}", super::display_program(&lowered));
        }
    }

    /// `resume(v)` ends the clause; `resume(v) + 1` and `resume(v) +
    /// resume(v)` have work left after a resume, so what they resume needs
    /// the handler around it again.
    #[test]
    fn a_clause_that_ends_with_its_resume_is_tail_resumptive() {
        let [resume, v] = [1, 2].map(|id| mk_binder(id, Identifier::new(id)));
        let one = AetherExpr::Lit(CoreLit::Int(1), Span::default());
        assert!(resumes_only_as_last_act(&resume_call(resume, v), resume.id));
        assert!(!resumes_only_as_last_act(&add(resume_call(resume, v), one), resume.id));
        assert!(!resumes_only_as_last_act(
            &add(resume_call(resume, v), resume_call(resume, v)),
            resume.id
        ));
        assert!(resumes_only_as_last_act(&AetherExpr::bound_var(v, Span::default()), resume.id));
    }

    /// A clause runs in place only if each path ends in one call of `resume`
    /// with the handle's arity, and `resume` appears nowhere else: not in a
    /// branch that never resumes, not in a `let` before the call, not in its
    /// arguments (KI-243).
    #[test]
    fn a_clause_runs_in_place_only_if_it_resumes_once_as_its_last_act_ki243() {
        use crate::aether::tail_resumptive::resumes_once_as_last_act;
        let [resume, v, x] = [1, 2, 3].map(|id| mk_binder(id, Identifier::new(id)));
        let span = Span::default();
        let call = |args: Vec<AetherExpr>| AetherExpr::App {
            func: Box::new(AetherExpr::bound_var(resume, span)),
            args,
            span,
        };
        assert!(resumes_once_as_last_act(&resume_call(resume, v), resume.id, 1));
        assert!(!resumes_once_as_last_act(&resume_call(resume, v), resume.id, 2));
        assert!(!resumes_once_as_last_act(&AetherExpr::bound_var(v, span), resume.id, 1));
        assert!(!resumes_once_as_last_act(
            &call(vec![AetherExpr::bound_var(resume, span)]),
            resume.id,
            1
        ));
        let resumed_before = AetherExpr::Let {
            var: x,
            rhs: Box::new(resume_call(resume, v)),
            body: Box::new(resume_call(resume, x)),
            span,
        };
        assert!(!resumes_once_as_last_act(&resumed_before, resume.id, 1));
        assert!(resumes_only_as_last_act(&AetherExpr::bound_var(v, span), resume.id));
    }

    /// A clause that performs its handle's own effect isn't tail-resumptive,
    /// even when it ends with its resume; one that performs another is
    /// (KI-233).
    #[test]
    fn a_clause_that_performs_its_handles_effect_is_not_tail_resumptive_ki233() {
        use crate::aether::tail_resumptive::performs_effect;
        let [resume, v] = [1, 2].map(|id| mk_binder(id, Identifier::new(id)));
        let perform = |effect: u32| AetherExpr::Perform {
            effect: Identifier::new(effect),
            operation: Identifier::new(901),
            args: Vec::new(),
            owned_after: Vec::new(),
            span: Span::default(),
        };
        let forwards = AetherExpr::App {
            func: Box::new(AetherExpr::bound_var(resume, Span::default())),
            args: vec![perform(900)],
            span: Span::default(),
        };
        assert!(performs_effect(&forwards, Identifier::new(900)));
        assert!(!performs_effect(&forwards, Identifier::new(950)));
        assert!(!performs_effect(&resume_call(resume, v), Identifier::new(900)));
    }

    /// `main` puts `inc` in a tuple twice. Both uses share the block's one
    /// closure, a static object, so neither takes a reference (audit M3).
    #[test]
    fn a_top_level_function_used_twice_as_a_value_shares_one_static_closure() {
        let span = Span::default();
        let x = mk_binder(1, Identifier::new(1));
        let inc = mk_binder(2, Identifier::new(2));
        let main = mk_binder(3, Identifier::new(3));
        let both = CoreExpr::PrimOp {
            op: crate::core::CorePrimOp::MakeTuple,
            args: vec![CoreExpr::bound_var(&inc, span), CoreExpr::bound_var(&inc, span)],
            span,
        };
        let program = CoreProgram::new(
            vec![
                CoreDef::new(
                    inc,
                    CoreExpr::lambda(vec![x], CoreExpr::bound_var(&x, span), span),
                    false,
                    span,
                ),
                CoreDef::new(main, CoreExpr::lambda(vec![], both, span), false, span),
            ],
            Vec::new(),
        );

        // `main` is lowered twice (its def and the entry point), so check every
        // function that builds the closure.
        let lowered = super::lower_program(&program);
        let shown = super::display_program(&lowered);
        let mut checked = 0;
        for func in &lowered.functions {
            let instrs: Vec<&crate::lir::LirInstr> =
                func.blocks.iter().flat_map(|b| b.instrs.iter()).collect();
            for closure in instrs.iter().filter_map(|i| match i {
                crate::lir::LirInstr::MakeClosure { dst, captures, .. } if captures.is_empty() => {
                    Some(*dst)
                }
                _ => None,
            }) {
                let dups = instrs
                    .iter()
                    .filter(|i| matches!(i, crate::lir::LirInstr::Dup { val } if *val == closure))
                    .count();
                assert_eq!(dups, 0, "{} in:\n{shown}", func.qualified_name);
                checked += 1;
            }
        }
        assert!(checked > 0, "no closure of `inc`:\n{shown}");
    }

    #[test]
    fn lowering_a_closure_twice_captures_in_the_same_order() {
        // A closure's captures once came out of a HashSet, in its
        // per-instance hash order, so two lowerings of one program differed.
        let span = Span::default();
        let params: Vec<CoreBinder> = (1..=8).map(|i| mk_binder(i, Identifier::new(i))).collect();
        let tuple = CoreExpr::PrimOp {
            op: crate::core::CorePrimOp::MakeTuple,
            args: params.iter().map(|p| CoreExpr::bound_var(p, span)).collect(),
            span,
        };
        let y = mk_binder(50, Identifier::new(50));
        let inner = CoreExpr::lambda(vec![y], tuple, span);
        let f = mk_binder(100, Identifier::new(100));
        let program = CoreProgram::new(
            vec![CoreDef::new(f, CoreExpr::lambda(params, inner, span), false, span)],
            Vec::new(),
        );
        let first = super::display_program(&super::lower_program(&program));
        for _ in 0..8 {
            assert_eq!(super::display_program(&super::lower_program(&program)), first);
        }
    }

    #[test]
    fn anonymous_top_level_defs_get_unique_lir_symbols() {
        let span = Span::new(Position::new(1, 1), Position::new(1, 1));
        let add = Identifier::new(1);
        let program = CoreProgram::new(
            vec![
                CoreDef {
                    name: add,
                    binder: mk_binder(1, add),
                    expr: CoreExpr::lambda(vec![], CoreExpr::Lit(CoreLit::Int(0), span), span),
                    is_dict_def: false,
                    borrow_signature: None,
                    result_ty: None,
                    is_anonymous: false,
                    is_recursive: false,
                    fip: None,
                    span,
                },
                CoreDef {
                    name: add,
                    binder: mk_binder(2, add),
                    expr: CoreExpr::Lit(CoreLit::Int(42), span),
                    is_dict_def: false,
                    borrow_signature: None,
                    result_ty: None,
                    is_anonymous: true,
                    is_recursive: false,
                    fip: None,
                    span,
                },
            ],
            vec![CoreTopLevelItem::Function {
                is_public: false,
                name: add,
                type_params: vec![],
                parameters: vec![],
                parameter_types: vec![],
                return_type: None,
                effects: vec![],
                span,
            }],
        );

        let qualified = build_qualified_names(&program, None, Some("fn_keyword_error"));
        assert_eq!(
            lir_symbol_name_for_def(CoreBinderId(1), false, &qualified, "def_1"),
            "fn_keyword_error_sym_1"
        );
        assert_eq!(lir_symbol_name_for_def(CoreBinderId(2), true, &qualified, "def_2"), "expr_2");
    }

    #[test]
    fn top_level_core_function_result_rep_uses_function_return_type() {
        let span = Span::new(Position::new(1, 1), Position::new(1, 1));
        let binder = mk_binder(1, Identifier::new(1));
        let expr = CoreExpr::Lam {
            params: vec![binder],
            param_types: vec![Some(CoreType::Int)],
            result_ty: None,
            body: Box::new(CoreExpr::Var { var: crate::core::CoreVarRef::resolved(&binder), span }),
            span,
        };

        assert_eq!(
            result_rep_for_def_expr(
                &expr,
                Some(&CoreType::Function(
                    vec![CoreType::Int],
                    crate::core::CoreEffectRow::pure(),
                    Box::new(CoreType::Int)
                ))
            ),
            FluxRep::IntRep
        );
    }

    #[test]
    fn top_level_aether_function_result_rep_peels_forall_function_return() {
        let span = Span::new(Position::new(1, 1), Position::new(1, 1));
        let binder = mk_binder(1, Identifier::new(1));
        let expr = AetherExpr::Lam {
            params: vec![binder],
            param_types: vec![Some(CoreType::Var(7))],
            result_ty: None,
            body: Box::new(AetherExpr::Var {
                var: crate::core::CoreVarRef::resolved(&binder),
                span,
            }),
            span,
        };

        assert_eq!(
            result_rep_for_aether_def_expr(
                &expr,
                Some(&CoreType::Forall(
                    vec![(7, crate::types::kind::Kind::Type)],
                    Box::new(CoreType::Function(
                        vec![CoreType::Var(7)],
                        crate::core::CoreEffectRow::pure(),
                        Box::new(CoreType::Bool)
                    ))
                ))
            ),
            FluxRep::BoolRep
        );
    }

    #[test]
    fn suppress_helper_marks_only_calls_into_target_block() {
        let mut blocks = vec![
            LirBlock {
                locs: Vec::new(),
                term_loc: Default::default(),
                id: BlockId(0),
                params: Vec::new(),
                instrs: Vec::new(),
                terminator: LirTerminator::Call {
                    dst: LirVar(1),
                    func: LirVar(0),
                    args: Vec::new(),
                    cont: BlockId(2),
                    kind: CallKind::Indirect { async_capable: false },
                    suppress_yield_check: false,
                    yield_cont: None,
                    held: None,
                },
            },
            LirBlock {
                locs: Vec::new(),
                term_loc: Default::default(),
                id: BlockId(1),
                params: Vec::new(),
                instrs: Vec::new(),
                terminator: LirTerminator::Call {
                    dst: LirVar(2),
                    func: LirVar(0),
                    args: Vec::new(),
                    cont: BlockId(3),
                    kind: CallKind::Indirect { async_capable: false },
                    suppress_yield_check: false,
                    yield_cont: None,
                    held: None,
                },
            },
        ];

        suppress_yield_check_for_calls_into_block(&mut blocks, BlockId(2));

        match &blocks[0].terminator {
            LirTerminator::Call { suppress_yield_check, .. } => assert!(*suppress_yield_check),
            other => panic!("expected call terminator, got {other:?}"),
        }
        match &blocks[1].terminator {
            LirTerminator::Call { suppress_yield_check, .. } => assert!(!*suppress_yield_check),
            other => panic!("expected call terminator, got {other:?}"),
        }
    }

    /// `fn f(%0) { bb0: call f(%0) -> bb1;  bb1(%2): %3 = copy <forwarded>;
    /// jmp bb2;  bb2(%3): ret %3 }`: the call's result is `%2`, and the join
    /// `bb2` returns whatever `bb1` copies into it (KI-173).
    fn call_then_join(forwarded: LirVar) -> crate::lir::LirProgram {
        use crate::lir::{LirFuncId, LirFunction, LirInstr, LirProgram};
        let block = |id: u32, params: Vec<LirVar>, instrs: Vec<LirInstr>, terminator| LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(id),
            params,
            instrs,
            terminator,
        };
        let (param, callee, result, joined) = (LirVar(0), LirVar(1), LirVar(2), LirVar(3));
        let f = LirFunction {
            debug: None,
            name: "f".into(),
            id: LirFuncId(0),
            qualified_name: "f".into(),
            is_dict_def: false,
            params: vec![param],
            blocks: vec![
                block(
                    0,
                    Vec::new(),
                    Vec::new(),
                    LirTerminator::Call {
                        dst: result,
                        func: callee,
                        args: vec![param],
                        cont: BlockId(1),
                        kind: CallKind::Direct { func_id: LirFuncId(0) },
                        suppress_yield_check: false,
                        yield_cont: None,
                        held: None,
                    },
                ),
                block(
                    1,
                    vec![result],
                    vec![LirInstr::Copy { dst: joined, src: forwarded }],
                    LirTerminator::Jump(BlockId(2)),
                ),
                block(2, vec![joined], Vec::new(), LirTerminator::Return(joined)),
            ],
            next_var: 4,
            capture_vars: Vec::new(),
            param_reps: vec![FluxRep::TaggedRep],
            raw_words: std::collections::HashMap::new(),
            raw_result: None,
            is_worker: false,
            result_rep: FluxRep::TaggedRep,
        };
        let mut program = LirProgram::new();
        program.push_function(f);
        program
    }

    /// The join returns the parameter, not the call's result, so returning
    /// the callee's result in its place is wrong.
    #[test]
    fn a_call_whose_result_is_dropped_before_the_join_stays_a_call() {
        let mut program = call_then_join(LirVar(0));
        super::promote_tail_calls(&mut program);
        let terminator = &program.functions[0].blocks[0].terminator;
        assert!(matches!(terminator, LirTerminator::Call { .. }), "{terminator:?}");
    }

    /// The join returns the call's result, so the call can be a tail call.
    #[test]
    fn a_call_whose_result_reaches_ret_through_a_join_is_a_tail_call() {
        let mut program = call_then_join(LirVar(2));
        super::promote_tail_calls(&mut program);
        let terminator = &program.functions[0].blocks[0].terminator;
        assert!(matches!(terminator, LirTerminator::TailCall { .. }), "{terminator:?}");
    }
}
