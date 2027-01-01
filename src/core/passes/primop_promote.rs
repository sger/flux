/// Primop promotion pass — rewrites `App(Var { binder: None, name }, args)`
/// into `PrimOp(SpecificVariant, args)` for known primitive function names.
///
/// Runs after binder resolution so that `binder: None` reliably identifies
/// names that were never bound to a local/global definition (i.e. true
/// primitives that need hardware access, memory layout knowledge, or OS
/// syscalls).
///
/// Only direct calls with matching arity are promoted; higher-order usage
/// (`let f = println; f(x)`) falls through to the existing `App(Var …)` path.
///
/// Functions NOT promoted here (map, filter, fold, sort, bare list-facing
/// collection helpers, assert_*, etc.) will be rewritten in Flux
/// (`lib/Flow/*.flx`) using explicit builtin names where needed.
use std::collections::HashMap;

use super::type_layers::part_of;
use crate::core::{
    AssocTable, CoreBinderId, CoreExpr, CorePrimOp, CoreProgram, CoreTopLevelItem, CoreType,
    TypeComparison, TypeId, TypeTable,
};
use crate::syntax::interner::Interner;

/// Map from (function name, arity) → CorePrimOp variant.
///
/// Only true primitives are listed.  Higher-order functions and algorithms
/// that can be written in Flux are intentionally excluded.
fn builtin_primop_table() -> HashMap<(&'static str, usize), CorePrimOp> {
    let entries: &[(&str, usize, CorePrimOp)] = &[
        // I/O
        ("print", 1, CorePrimOp::Print),
        ("println", 1, CorePrimOp::Println),
        ("read_file", 1, CorePrimOp::ReadFile),
        ("try_read_file", 1, CorePrimOp::TryReadFile),
        ("fs_exists", 1, CorePrimOp::FsExists),
        ("fs_is_dir", 1, CorePrimOp::FsIsDir),
        ("fs_is_file", 1, CorePrimOp::FsIsFile),
        ("fs_write_file", 2, CorePrimOp::FsWriteFile),
        ("fs_create_dir_all", 1, CorePrimOp::FsCreateDirAll),
        ("fs_remove_file", 1, CorePrimOp::FsRemoveFile),
        ("fs_remove_dir_all", 1, CorePrimOp::FsRemoveDirAll),
        ("fs_rename", 2, CorePrimOp::FsRename),
        ("fs_list_dir", 1, CorePrimOp::FsListDir),
        ("fs_metadata", 1, CorePrimOp::FsMetadata),
        ("sha256", 1, CorePrimOp::Sha256),
        ("sha256_file", 1, CorePrimOp::Sha256File),
        ("write_file", 2, CorePrimOp::WriteFile),
        ("read_stdin", 0, CorePrimOp::ReadStdin),
        ("read_lines", 1, CorePrimOp::ReadLines),
        ("__primop_print", 1, CorePrimOp::Print),
        ("__primop_println", 1, CorePrimOp::Println),
        ("__primop_read_file", 1, CorePrimOp::ReadFile),
        ("__primop_try_read_file", 1, CorePrimOp::TryReadFile),
        ("__primop_fs_exists", 1, CorePrimOp::FsExists),
        ("__primop_fs_is_dir", 1, CorePrimOp::FsIsDir),
        ("__primop_fs_is_file", 1, CorePrimOp::FsIsFile),
        ("__primop_fs_write_file", 2, CorePrimOp::FsWriteFile),
        ("__primop_fs_create_dir_all", 1, CorePrimOp::FsCreateDirAll),
        ("__primop_fs_remove_file", 1, CorePrimOp::FsRemoveFile),
        ("__primop_fs_remove_dir_all", 1, CorePrimOp::FsRemoveDirAll),
        ("__primop_fs_rename", 2, CorePrimOp::FsRename),
        ("__primop_fs_list_dir", 1, CorePrimOp::FsListDir),
        ("__primop_fs_metadata", 1, CorePrimOp::FsMetadata),
        ("__primop_sha256", 1, CorePrimOp::Sha256),
        ("__primop_sha256_file", 1, CorePrimOp::Sha256File),
        ("__primop_env_var", 1, CorePrimOp::EnvVar),
        ("__primop_env_args", 0, CorePrimOp::EnvArgs),
        ("__primop_env_cwd", 0, CorePrimOp::EnvCwd),
        ("__primop_env_home_dir", 0, CorePrimOp::EnvHomeDir),
        ("__primop_proc_run", 2, CorePrimOp::ProcRun),
        ("__primop_write_file", 2, CorePrimOp::WriteFile),
        ("__primop_read_stdin", 0, CorePrimOp::ReadStdin),
        ("__primop_read_lines", 1, CorePrimOp::ReadLines),
        ("__primop_clock_now", 0, CorePrimOp::ClockNow),
        ("__primop_debug_trace", 1, CorePrimOp::DebugTrace),
        ("__primop_now_ms", 0, CorePrimOp::ClockNow),
        // String memory operations
        ("to_string", 1, CorePrimOp::ToString),
        ("split", 2, CorePrimOp::Split),
        ("trim", 1, CorePrimOp::Trim),
        ("substring", 3, CorePrimOp::Substring),
        ("upper", 1, CorePrimOp::Upper),
        ("lower", 1, CorePrimOp::Lower),
        ("replace", 3, CorePrimOp::Replace),
        // Array memory operations
        ("array_push", 2, CorePrimOp::ArrayPush),
        ("array_concat", 2, CorePrimOp::ArrayConcat),
        ("array_slice", 3, CorePrimOp::ArraySlice),
        // HAMT operations
        ("map_set", 3, CorePrimOp::HamtSet),
        ("map_get", 2, CorePrimOp::HamtGet),
        ("map_has", 2, CorePrimOp::HamtContains),
        ("map_delete", 2, CorePrimOp::HamtDelete),
        ("map_merge", 2, CorePrimOp::HamtMerge),
        ("map_keys", 1, CorePrimOp::HamtKeys),
        ("map_values", 1, CorePrimOp::HamtValues),
        ("map_size", 1, CorePrimOp::HamtSize),
        // Type tag inspection
        ("type_of", 1, CorePrimOp::TypeOf),
        ("is_int", 1, CorePrimOp::IsInt),
        ("is_float", 1, CorePrimOp::IsFloat),
        ("is_string", 1, CorePrimOp::IsString),
        ("is_bool", 1, CorePrimOp::IsBool),
        ("is_array", 1, CorePrimOp::IsArray),
        ("is_none", 1, CorePrimOp::IsNone),
        ("is_some", 1, CorePrimOp::IsSome),
        ("is_list", 1, CorePrimOp::IsList),
        ("is_map", 1, CorePrimOp::IsMap),
        ("is_hash", 1, CorePrimOp::IsMap),
        // Deep structural comparison
        ("cmp_eq", 2, CorePrimOp::CmpEq),
        ("cmp_ne", 2, CorePrimOp::CmpNe),
        // Control
        ("panic", 1, CorePrimOp::Panic),
        // Concurrency (proposal 0174 D5-a)
        ("task_spawn", 1, CorePrimOp::TaskSpawn),
        ("task_blocking_join", 1, CorePrimOp::TaskBlockingJoin),
        ("task_cancel", 1, CorePrimOp::TaskCancel),
        ("now_ms", 0, CorePrimOp::ClockNow),
        ("try_catch_prim", 1, CorePrimOp::Try),
        ("assert_throws", 1, CorePrimOp::AssertThrows),
        ("assert_throws", 2, CorePrimOp::AssertThrows),
        // Math
        ("abs", 1, CorePrimOp::Abs),
        ("sqrt", 1, CorePrimOp::FSqrt),
        ("sin", 1, CorePrimOp::FSin),
        ("fsqrt", 1, CorePrimOp::FSqrt),
        ("fsin", 1, CorePrimOp::FSin),
        ("cos", 1, CorePrimOp::FCos),
        ("fcos", 1, CorePrimOp::FCos),
        ("exp", 1, CorePrimOp::FExp),
        ("fexp", 1, CorePrimOp::FExp),
        ("log", 1, CorePrimOp::FLog),
        ("flog", 1, CorePrimOp::FLog),
        ("floor", 1, CorePrimOp::FFloor),
        ("ffloor", 1, CorePrimOp::FFloor),
        ("ceil", 1, CorePrimOp::FCeil),
        ("fceil", 1, CorePrimOp::FCeil),
        ("round", 1, CorePrimOp::FRound),
        ("fround", 1, CorePrimOp::FRound),
        ("tan", 1, CorePrimOp::FTan),
        ("ftan", 1, CorePrimOp::FTan),
        ("asin", 1, CorePrimOp::FAsin),
        ("fasin", 1, CorePrimOp::FAsin),
        ("acos", 1, CorePrimOp::FAcos),
        ("facos", 1, CorePrimOp::FAcos),
        ("atan", 1, CorePrimOp::FAtan),
        ("fatan", 1, CorePrimOp::FAtan),
        ("sinh", 1, CorePrimOp::FSinh),
        ("fsinh", 1, CorePrimOp::FSinh),
        ("cosh", 1, CorePrimOp::FCosh),
        ("fcosh", 1, CorePrimOp::FCosh),
        ("tanh", 1, CorePrimOp::FTanh),
        ("ftanh", 1, CorePrimOp::FTanh),
        ("truncate", 1, CorePrimOp::FTruncate),
        ("ftruncate", 1, CorePrimOp::FTruncate),
        ("bit_and", 2, CorePrimOp::BitAnd),
        ("bit_or", 2, CorePrimOp::BitOr),
        ("bit_xor", 2, CorePrimOp::BitXor),
        ("bit_shl", 2, CorePrimOp::BitShl),
        ("bit_shr", 2, CorePrimOp::BitShr),
        ("min", 2, CorePrimOp::Min),
        ("max", 2, CorePrimOp::Max),
        // Time
        ("time", 0, CorePrimOp::Time),
        // Parsing
        ("parse_int", 1, CorePrimOp::ParseInt),
        // Polymorphic length
        ("len", 1, CorePrimOp::Len),
        // Collection helpers (C runtime implementations).
        // map/filter/sort/sort_by are NOT promoted — they take closures
        // which the VM dispatch can't call (needs prelude closure path).
        // `array_reverse` / `array_contains` removed: `Flow.Array.reverse` and
        // `Flow.Array.contains` are the canonical stdlib implementations.
    ];
    entries.iter().map(|&(n, a, op)| ((n, a), op)).collect()
}

/// Run the primop promotion pass on a `CoreProgram`.
pub fn promote_builtins(program: &mut CoreProgram, interner: &Interner) {
    // Build a map from binder ID → def arity so we can detect arity
    // mismatches (e.g., call to `concat(a, b)` with binder pointing to
    // `Flow.List.concat` which has arity 1). In such cases the call can't
    // be to that def, so primop promotion is safe.
    let def_arities: HashMap<CoreBinderId, usize> = program
        .defs
        .iter()
        .filter_map(|def| match def.expr.untyped() {
            CoreExpr::Lam { params, .. } => Some((def.binder.id, params.len())),
            _ => None,
        })
        .collect();
    let mut promoter = Promoter {
        table: builtin_primop_table(),
        interner,
        def_arities,
        binder_qualified_names: build_qualified_names(program, interner),
        types: &mut program.types,
        assocs: &program.assocs,
        primitives: &mut program.primitives,
    };
    for def in &mut program.defs {
        promoter.promote(&mut def.expr);
    }
}

fn collect_module_paths(
    item: &CoreTopLevelItem,
    prefix: &[String],
    out: &mut Vec<(crate::syntax::Identifier, String)>,
    interner: &Interner,
) {
    match item {
        CoreTopLevelItem::Let { .. } => {}
        CoreTopLevelItem::Function { name, .. } => {
            let func_name = interner.resolve(*name).to_string();
            let qualified = if prefix.is_empty() {
                func_name
            } else {
                let mut parts = prefix.to_vec();
                parts.push(func_name);
                parts.join("_")
            };
            out.push((*name, qualified.replace('.', "_")));
        }
        CoreTopLevelItem::Module { name, body, .. } => {
            let mut new_prefix = prefix.to_vec();
            new_prefix.push(interner.resolve(*name).replace('.', "_"));
            for child in body {
                collect_module_paths(child, &new_prefix, out, interner);
            }
        }
        _ => {}
    }
}

fn build_qualified_names(
    program: &CoreProgram,
    interner: &Interner,
) -> HashMap<CoreBinderId, String> {
    let mut name_qualified_pairs = Vec::new();
    for item in &program.top_level_items {
        collect_module_paths(item, &[], &mut name_qualified_pairs, interner);
    }

    let mut result = HashMap::new();
    let mut claimed = std::collections::HashSet::new();
    for (bare_name, qualified_name) in name_qualified_pairs {
        if let Some(def) = program
            .defs
            .iter()
            .find(|def| def.name == bare_name && !claimed.contains(&def.binder.id))
        {
            claimed.insert(def.binder.id);
            result.insert(def.binder.id, qualified_name);
        }
    }
    result
}

fn is_conflicting_prelude_binding(
    _name: &str,
    _arity: usize,
    _qualified_name: Option<&str>,
) -> bool {
    false
}

struct Promoter<'a> {
    table: HashMap<(&'static str, usize), CorePrimOp>,
    interner: &'a Interner,
    def_arities: HashMap<CoreBinderId, usize>,
    binder_qualified_names: HashMap<CoreBinderId, String>,
    types: &'a mut TypeTable,
    assocs: &'a AssocTable,
    primitives: &'a mut HashMap<CorePrimOp, Option<CoreType>>,
}

impl Promoter<'_> {
    /// Recursively walk a `CoreExpr`, promoting eligible `App` nodes.
    fn promote(&mut self, expr: &mut CoreExpr) {
        for child in expr.children_mut() {
            self.promote(child);
        }
        let CoreExpr::App { func, args, span } = expr else {
            return;
        };
        let Some(op) = self.primitive(func, args.len()) else {
            return;
        };
        let args = std::mem::take(args).into_iter().map(|arg| part_of(func, arg)).collect();
        let promoted = CoreExpr::PrimOp { op, args, span: *span };
        // The callee's type goes with it, so what the call returns is
        // recorded on the operation.
        let result = self.called_type(func).and_then(|ty| match self.types.get(ty) {
            CoreType::Function(_, _, result) => Some(result.as_ref().clone()),
            _ => None,
        });
        let (func, span) = (std::mem::replace(func.as_mut(), CoreExpr::placeholder()), *span);
        *expr = match result {
            Some(result) => {
                self.record_signature(op, &func);
                let ty = self.types.intern(result);
                CoreExpr::Typed { expr: Box::new(promoted), ty, span }
            }
            None => promoted,
        };
    }

    /// The primitive a call of `func` with `arity` arguments is.
    fn primitive(&self, func: &CoreExpr, arity: usize) -> Option<CorePrimOp> {
        let CoreExpr::Var { var, .. } = func.untyped() else {
            return None;
        };
        let name = self.interner.try_resolve(var.name)?;
        if name == "list" && var.binder.is_none() {
            return Some(CorePrimOp::MakeList);
        }
        let op = self.table.get(&(name, arity))?;
        // Promote if:
        // 1. No binder (truly unbound — classic case), OR
        // 2. Binder exists but points to a top-level def with a
        //    *different* arity than the call site. This happens in
        //    merged programs (--native) where `except` prevents
        //    unqualified access but binder resolution still assigns
        //    the module function's binder. E.g., `concat(a, b)`
        //    with arity 2 gets binder for `Flow.List.concat` (arity 1).
        // 3. Binder exists but is a known conflicting prelude symbol.
        //    `delete/2` is the current same-arity case: merged native
        //    programs may bind bare `delete` to `Flow.List.delete`,
        //    but the surface builtin should still promote to HamtDelete.
        let is_promotable = var.binder.is_none_or(|id| {
            self.def_arities.get(&id).is_some_and(|&def_arity| def_arity != arity)
                || is_conflicting_prelude_binding(
                    name,
                    arity,
                    self.binder_qualified_names.get(&id).map(String::as_str),
                )
        });
        is_promotable.then_some(*op)
    }

    /// The type `func` is called at, when Core records it.
    fn called_type(&self, func: &CoreExpr) -> Option<TypeId> {
        match func {
            CoreExpr::Typed { ty, .. } => Some(*ty),
            _ => None,
        }
    }

    /// Remembers the type `func`, now the primitive `op`, was declared with,
    /// so the lint can still check the operation's arguments. Two functions
    /// of one name may be this primitive, and then their types must agree. Only
    /// one of them may list an effect: a default handler calls the primitive as
    /// `__primop_read_file`, and performing it again there would be wrong.
    fn record_signature(&mut self, op: CorePrimOp, func: &CoreExpr) {
        let declared = match func {
            CoreExpr::Typed { expr, .. } => match expr.as_ref() {
                CoreExpr::TyApp { expr, .. } => self.called_type(expr),
                _ => self.called_type(func),
            },
            _ => None,
        };
        let Some(declared) = declared.map(|ty| self.types.get(ty)) else {
            return;
        };
        let known = self.primitives.entry(op).or_insert_with(|| Some(declared.clone()));
        let agrees = known
            .as_ref()
            .is_some_and(|known| TypeComparison::new(self.assocs, &|_| true).same(known, declared));
        if !agrees {
            *known = None;
        } else if known.as_ref().is_some_and(|known| declared.lists_fewer_effects(known)) {
            *known = Some(declared.clone());
        }
    }
}
