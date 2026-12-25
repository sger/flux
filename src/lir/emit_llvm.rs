//! LIR → LLVM IR emitter (Proposal 0132 Phase 7).
//!
//! Walks a `LirProgram` and produces LLVM IR text by building an `LlvmModule`
//! (reusing the existing IR representation from `llvm/ir/`) and
//! rendering it via `render_module`.
//!
//! Since LIR is already a flat CFG with SSA variables, the translation is
//! nearly 1:1: each `LirInstr` → one or more `LlvmInstr`, each
//! `LirTerminator` → an `LlvmTerminator`, each `LirBlock` → an `LlvmBlock`.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::core::CorePrimOp;
use crate::lir::*;
use crate::llvm::codegen::builtins;
use crate::llvm::ir::{
    CallConv, GlobalId, LabelId, Linkage, LlvmBlock, LlvmCmpOp, LlvmConst, LlvmDecl, LlvmFunction,
    LlvmFunctionSig, LlvmGlobal, LlvmInstr, LlvmLocal, LlvmModule, LlvmOperand, LlvmTerminator,
    LlvmType, LlvmValueKind, render_module,
};

// ── Pointer-tag constants (must match runtime/c/flux_rt.h and prelude.rs) ───

const FLUX_NONE: i64 = 0;
const FLUX_FALSE: i64 = 2;
const FLUX_TRUE: i64 = 4;
const FLUX_EMPTY_LIST: i64 = 6;
/// @KI-307: unit's own word, so it isn't Option's `None`.
const FLUX_UNIT: i64 = 12;
const FLUX_MIN_PTR: i64 = 16;
#[allow(dead_code)]
const FLUX_UNINIT: i64 = 8;
#[allow(dead_code)]
const FLUX_YIELD_SENTINEL: i64 = 10;
/// What a final yield unwinds with in place of the sentinel
/// (`FLUX_YIELD_FINAL` in `runtime/c/flux_rt.h`, KI-258).
const FLUX_YIELD_FINAL: i64 = 26;

/// Object tag for floats in the heap header (must match FLUX_OBJ_FLOAT in flux_rt.h).
#[allow(dead_code)]
const FLUX_OBJ_FLOAT: i64 = 0xF8;
/// Object tag of an Int's box (must match FLUX_OBJ_BIGINT in flux_rt.h).
const FLUX_OBJ_BIGINT: i64 = 0xF6;

// ADT constructor tag IDs (must match lir/lower.rs and llvm/codegen/adt.rs)
const SOME_TAG: i32 = 1;
const LEFT_TAG: i32 = 2;

/// True when the yield-based algebraic-effect runtime is active (Proposal
/// 0162 Phase 3). Enabled by default since the program-level gate in
/// `program_has_yield_sites` skips emission for programs with no perform
/// sites, so non-effect programs pay zero overhead. Opt out to the legacy
/// direct-perform path with `FLUX_YIELD_CHECKS=0`.
fn yield_checks_enabled() -> bool {
    !matches!(std::env::var("FLUX_YIELD_CHECKS"), Ok(v) if v == "0")
}

/// True when the LIR program contains at least one `CallKind::YieldTo`
/// terminator — i.e. the program has a `perform` somewhere. Used to gate
/// the yield-check emission so non-effect programs pay zero overhead even
/// when the env var is set (Proposal 0162 Phase 3 slice 5-gate).
fn program_has_yield_sites(program: &LirProgram) -> bool {
    for func in &program.functions {
        for block in &func.blocks {
            if let crate::lir::LirTerminator::Call { kind, .. } = &block.terminator {
                // A local `perform`.
                if matches!(kind, crate::lir::CallKind::YieldTo) {
                    return true;
                }
                // A call into another module that can suspend. This module has
                // no `perform` of its own, but the sentinel still unwinds
                // through it, so its call sites need yield checks too — this
                // test used to be `YieldTo`-only, which is why a `perform` in a
                // dependency miscompiled every caller (KI-034).
                if let crate::lir::CallKind::DirectExtern { symbol } = kind
                    && program.suspending_extern_symbols.contains(symbol)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn program_has_direct_async_calls(program: &LirProgram) -> bool {
    !crate::lir::direct_async_func_ids(program).is_empty()
}

/// A caught panic unwinds to its catch point through landing pads that
/// release what each frame held (KI-126). Windows catches a panic with SEH
/// instead and keeps its frames `nounwind`.
const UNWIND_CLEANUP: bool = !cfg!(windows);

/// The attributes of a Flux function and of anything a Flux call reaches:
/// not `nounwind` where a panic unwinds through them, or LLVM would turn
/// the `invoke`s that call them back into calls and drop their landing pads.
fn flux_fn_attrs() -> Vec<String> {
    if UNWIND_CLEANUP { Vec::new() } else { vec!["nounwind".to_string()] }
}

fn sanitize_llvm_symbol_fragment(name: &str) -> String {
    name.chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' { ch } else { '_' })
        .collect()
}

fn is_dict_lir_function(func: &LirFunction) -> bool {
    func.is_dict_def || crate::types::class_env::is_dictionary_name(&func.qualified_name)
}

/// Only its own module calls a copy (proposal 0212), and two modules whose
/// files share a stem would give their copies the same name.
fn is_module_local_copy(func: &LirFunction) -> bool {
    crate::core::passes::spec_args::is_copy_name(&func.qualified_name)
}
const RIGHT_TAG: i32 = 3;
const CONS_TAG: i32 = 4;

// ── Public entry point ──────────────────────────────────────────────────────

/// Emit an `LlvmModule` from a `LirProgram`.
/// The caller can inject target triple / data layout before rendering.
pub fn emit_llvm_module(program: &LirProgram) -> LlvmModule {
    emit_llvm_module_with_options(program, true, true)
}

/// Emit an `LlvmModule` from a `LirProgram` with configurable export of the
/// runtime-facing closure trampoline and user constructor-name helper.
pub fn emit_llvm_module_with_options(
    program: &LirProgram,
    export_runtime_trampoline: bool,
    export_user_ctor_name_helper: bool,
) -> LlvmModule {
    emit_llvm_module_with_yield_options(
        program,
        export_runtime_trampoline,
        export_user_ctor_name_helper,
        false,
    )
}

/// Emit an `LlvmModule` with an optional forced yield-check mode.
///
/// Per-module native compilation needs forced checks because the module being
/// emitted may call an imported function that suspends even when this module
/// contains no local `YieldTo` site.
pub fn emit_llvm_module_with_yield_options(
    program: &LirProgram,
    export_runtime_trampoline: bool,
    export_user_ctor_name_helper: bool,
    force_yield_checks: bool,
) -> LlvmModule {
    emit_llvm_module_with_debug(
        program,
        export_runtime_trampoline,
        export_user_ctor_name_helper,
        force_yield_checks,
        None,
    )
}

/// As [`emit_llvm_module_with_yield_options`], with DWARF when `debug` is
/// given (proposal 0188 S5 and S6).
pub fn emit_llvm_module_with_debug(
    program: &LirProgram,
    export_runtime_trampoline: bool,
    export_user_ctor_name_helper: bool,
    force_yield_checks: bool,
    debug: Option<&super::emit_debug::NativeDebug>,
) -> LlvmModule {
    let mut debug_builder = debug.map(super::emit_debug::DebugBuilder::new);
    if let Some(builder) = debug_builder.as_mut() {
        builder.add_constructors(program);
    }
    // Work around an LLVM optimizer hang triggered by many
    // flux_fiber_run_async_with call sites in one generated function.
    // Run before continuation splitting so subsequent native emission sees an
    // ordinary LIR program with small noinline helper functions.
    let outlined_program =
        crate::lir::run_async_outline::outline_excess_run_async_with_sites(program.clone());
    let program = &outlined_program;
    crate::lir::verify::check_stage(program, "run_async_outline");

    // Proposal 0162 Phase 3 slice 3b-ii: when `FLUX_YIELD_CHECKS=1`, run
    // the continuation-splitting pre-pass to synthesize per-call-site
    // continuation functions and populate `Call.yield_cont`. The yield-check
    // stub then builds a real closure from the synthesized function and
    // passes it to `flux_yield_extend`.
    //
    // Slice 5-gate: also require the program to have at least one yield
    // site (CallKind::YieldTo terminator). Programs with no performs pay
    // zero overhead regardless of the env var.
    //
    // Accepts `&LirProgram` but must produce owned output to run the pass.
    // Clone is a cheap DAG copy — only happens when the feature flag is on,
    // so the default path pays nothing.
    let owned_program: LirProgram;
    let force_yield_checks = force_yield_checks || program_has_direct_async_calls(program);
    let yield_active =
        yield_checks_enabled() && (force_yield_checks || program_has_yield_sites(program));
    let program: &LirProgram = if yield_active {
        owned_program = crate::lir::cont_split::split_continuations_with_options(
            program.clone(),
            force_yield_checks,
        );
        crate::lir::verify::check_stage(&owned_program, "cont_split");
        &owned_program
    } else {
        program
    };
    let mut module = LlvmModule {
        debug: None,
        source_filename: Some("flux_lir".to_string()),
        target_triple: None,
        data_layout: None,
        type_defs: Vec::new(),
        globals: Vec::new(),
        declarations: Vec::new(),
        functions: Vec::new(),
    };

    // Emit prelude (pointer-tag helpers, dup/drop declarations, arithmetic).
    crate::llvm::codegen::emit_prelude_and_arith(&mut module);
    // Emit ADT/tuple/closure support types and helpers.
    let empty_metadata = crate::llvm::codegen::AdtMetadata::default();
    crate::llvm::codegen::emit_adt_support(&mut module, &empty_metadata);
    crate::llvm::codegen::emit_closure_support(&mut module);
    let support_function_count = module.functions.len();

    // Track which C runtime functions need external declarations.
    let mut needed_decls: HashSet<String> = HashSet::new();
    let mut needed_user_fastcc_decls: HashSet<(String, usize)> = HashSet::new();
    let mut needed_closure_entry_decls: HashSet<String> = HashSet::new();
    let mut statics = StaticObjects::default();

    // Proposal 0162 Phase 3 (slice 3a + slice 5-gate). Yield-check emission
    // activates only when the env flag is on AND the program has at least
    // one yield site. Non-effect programs emit byte-identical IR to the
    // pre-slice-3a baseline even with FLUX_YIELD_CHECKS=1 set.
    let emit_yield_checks = yield_active;
    let keep_frames = debug.is_some_and(|debug| !debug.lines_only);

    // Emit each LIR function.
    let mut closure_wrappers_needed: HashSet<LirFuncId> = HashSet::new();
    for func in &program.functions {
        let is_main = func.qualified_name == "main";
        let mut emitter = FnEmitter {
            program,
            func,
            is_main,
            next_tmp: 0,
            needed_decls: &mut needed_decls,
            needed_user_fastcc_decls: &mut needed_user_fastcc_decls,
            needed_closure_entry_decls: &mut needed_closure_entry_decls,
            statics: &mut statics,
            current_instrs: Vec::new(),
            extra_blocks: Vec::new(),
            closure_wrappers_needed: &mut closure_wrappers_needed,
            direct_capture_mode: false,
            emit_yield_checks,
            track_locs: debug_builder.is_some(),
            keep_frames,
            lir_marks: Vec::new(),
            block_locs: Vec::new(),
            invoke_at: None,
            unwinds: false,
            static_words: HashMap::new(),
            int_words: int_words(func),
        };
        let llvm_func = emitter.emit_function();
        let block_locs = std::mem::take(&mut emitter.block_locs);
        push_function(&mut module, debug_builder.as_mut(), llvm_func, func, &block_locs);
    }

    for func in &program.functions {
        if !func.capture_vars.is_empty() && func.qualified_name != "main" {
            let mut emitter = FnEmitter {
                program,
                func,
                is_main: false,
                next_tmp: 0,
                needed_decls: &mut needed_decls,
                needed_user_fastcc_decls: &mut needed_user_fastcc_decls,
                needed_closure_entry_decls: &mut needed_closure_entry_decls,
                statics: &mut statics,
                current_instrs: Vec::new(),
                extra_blocks: Vec::new(),
                closure_wrappers_needed: &mut closure_wrappers_needed,
                direct_capture_mode: true,
                emit_yield_checks,
                track_locs: debug_builder.is_some(),
                keep_frames,
                lir_marks: Vec::new(),
                block_locs: Vec::new(),
                invoke_at: None,
                unwinds: false,
                static_words: HashMap::new(),
                int_words: int_words(func),
            };
            let direct_capture_func = emitter.emit_function();
            let block_locs = std::mem::take(&mut emitter.block_locs);
            push_function(
                &mut module,
                debug_builder.as_mut(),
                direct_capture_func,
                func,
                &block_locs,
            );
        }
    }

    // Emit closure entry wrappers for direct functions used as higher-order values.
    // These thin wrappers convert (i64 closure_raw, ptr args, i32 nargs) → direct call.
    for func in &program.functions {
        // @KI-256: a raw Int worker is never a closure; its tagged wrapper is.
        if func.capture_vars.is_empty()
            && func.qualified_name != "main"
            && !func.is_worker
            && !crate::lir::run_async_outline::is_run_async_with_outline_helper(func)
        {
            let linkage = if is_dict_lir_function(func) || is_module_local_copy(func) {
                Linkage::Internal
            } else {
                Linkage::External
            };
            let wrapper = emit_closure_wrapper(func, linkage);
            module.functions.push(wrapper);
        }
    }
    for &func_id in &closure_wrappers_needed {
        if let Some(target) = program.func_by_id(func_id)
            && !target.capture_vars.is_empty()
        {
            let wrapper = emit_closure_wrapper(target, Linkage::Internal);
            module.functions.push(wrapper);
        }
    }

    statics.emit(&mut module);

    if export_user_ctor_name_helper {
        emit_user_ctor_name_helper(&mut module, program);
    }

    if INLINE_SHELL_FREE && needed_decls.contains("flux_free_shell") {
        crate::llvm::codegen::emit_free_shell_inline(&mut module);
    }

    // Add external declarations for C runtime functions.
    for name in &needed_decls {
        if module.declarations.iter().any(|d| d.name.0 == *name)
            || module.functions.iter().any(|f| f.name.0 == *name)
        {
            continue;
        }
        // Known C runtime functions with fixed signatures (checked first
        // because builtins table may map to a different function name).
        if let Some(decl) = known_c_decl(name) {
            module.declarations.push(decl);
            continue;
        }
        // Try builtins table.
        let flux_name = name.strip_prefix("flux_").unwrap_or(name);
        if let Some(mapping) = builtins::find_builtin(flux_name) {
            builtins::ensure_builtin_declared(&mut module, mapping);
            continue;
        }
        // Generic fallback: all-i64 params based on common arities.
        let arity = guess_arity(name);
        module.declarations.push(LlvmDecl {
            linkage: Linkage::External,
            name: GlobalId(name.clone()),
            sig: LlvmFunctionSig {
                ret: LlvmType::i64(),
                params: (0..arity).map(|_| LlvmType::i64()).collect(),
                varargs: false,
                call_conv: CallConv::Ccc,
            },
            attrs: flux_fn_attrs(),
        });
    }

    for (name, arity) in &needed_user_fastcc_decls {
        if module.declarations.iter().any(|d| d.name.0 == *name)
            || module.functions.iter().any(|f| f.name.0 == *name)
        {
            continue;
        }
        module.declarations.push(LlvmDecl {
            linkage: Linkage::External,
            name: GlobalId(name.clone()),
            sig: LlvmFunctionSig {
                ret: LlvmType::i64(),
                params: (0..*arity).map(|_| LlvmType::i64()).collect(),
                varargs: false,
                call_conv: CallConv::Fastcc,
            },
            attrs: flux_fn_attrs(),
        });
    }

    for name in &needed_closure_entry_decls {
        if module.declarations.iter().any(|d| d.name.0 == *name)
            || module.functions.iter().any(|f| f.name.0 == *name)
        {
            continue;
        }
        module.declarations.push(LlvmDecl {
            linkage: Linkage::External,
            name: GlobalId(name.clone()),
            sig: LlvmFunctionSig {
                ret: LlvmType::i64(),
                params: vec![LlvmType::i64(), LlvmType::Ptr, LlvmType::i32()],
                varargs: false,
                call_conv: CallConv::Ccc,
            },
            attrs: flux_fn_attrs(),
        });
    }

    if !export_runtime_trampoline {
        for func in module.functions.iter_mut().take(support_function_count) {
            func.linkage = Linkage::Internal;
        }
    }

    if let Some(debug) = debug_builder {
        if debug.declares() {
            module.declarations.push(super::emit_debug::dbg_declare());
        }
        if let Some(global) = debug.types_global() {
            module.globals.push(global);
        }
        module.debug = Some(debug.finish());
    }
    module
}

fn emit_user_ctor_name_helper(module: &mut LlvmModule, program: &LirProgram) {
    let mut ctor_entries: Vec<(i32, String)> = program
        .constructor_tags
        .iter()
        .filter_map(|(name, &tag)| (tag > CONS_TAG).then_some((tag, name.clone())))
        .collect();
    ctor_entries.sort_by_key(|(tag, _)| *tag);

    if ctor_entries.is_empty() {
        return;
    }

    let helper_name = GlobalId("flux_user_ctor_name".to_string());
    if module.functions.iter().any(|func| func.name == helper_name) {
        return;
    }

    let tag_param = LlvmLocal("ctor_tag".to_string());
    let default_label = LabelId("ctor_name.default".to_string());
    let mut cases: Vec<(LlvmConst, LabelId)> = Vec::new();
    let mut blocks: Vec<LlvmBlock> = Vec::new();

    for (index, (tag, name)) in ctor_entries.iter().enumerate() {
        let bytes = {
            let mut raw = name.clone().into_bytes();
            raw.push(0);
            raw
        };
        let global = GlobalId(format!("flux_ctor_name.{index}"));
        module.globals.push(LlvmGlobal {
            linkage: Linkage::Private,
            name: global.clone(),
            ty: LlvmType::Array { len: bytes.len() as u64, element: Box::new(LlvmType::i8()) },
            is_constant: true,
            thread_local: None,
            value: Some(LlvmConst::Array {
                element_ty: LlvmType::i8(),
                elements: bytes
                    .into_iter()
                    .map(|byte| LlvmConst::Int { bits: 8, value: byte as i128 })
                    .collect(),
            }),
            attrs: Vec::new(),
        });

        let case_label = LabelId(format!("ctor_name.case.{index}"));
        let ptr_local = LlvmLocal(format!("ctor_name.ptr.{index}"));
        blocks.push(LlvmBlock {
            label: case_label.clone(),
            instrs: vec![LlvmInstr::GetElementPtr {
                dst: ptr_local.clone(),
                inbounds: true,
                element_ty: LlvmType::Array {
                    len: (name.len() + 1) as u64,
                    element: Box::new(LlvmType::i8()),
                },
                base: LlvmOperand::Global(global),
                indices: vec![
                    (LlvmType::i32(), LlvmOperand::Const(LlvmConst::Int { bits: 32, value: 0 })),
                    (LlvmType::i32(), LlvmOperand::Const(LlvmConst::Int { bits: 32, value: 0 })),
                ],
            }],
            term: LlvmTerminator::Ret { ty: LlvmType::Ptr, value: LlvmOperand::Local(ptr_local) },
        });
        cases.push((LlvmConst::Int { bits: 32, value: *tag as i128 }, case_label));
    }

    let entry_label = LabelId("ctor_name.entry".to_string());
    blocks.insert(
        0,
        LlvmBlock {
            label: entry_label,
            instrs: Vec::new(),
            term: LlvmTerminator::Switch {
                ty: LlvmType::i32(),
                scrutinee: LlvmOperand::Local(tag_param.clone()),
                default: default_label.clone(),
                cases,
            },
        },
    );
    blocks.push(LlvmBlock {
        label: default_label,
        instrs: Vec::new(),
        term: LlvmTerminator::Ret { ty: LlvmType::Ptr, value: LlvmOperand::Const(LlvmConst::Null) },
    });

    module.functions.push(LlvmFunction {
        linkage: Linkage::External,
        name: helper_name,
        sig: LlvmFunctionSig {
            ret: LlvmType::Ptr,
            params: vec![LlvmType::i32()],
            varargs: false,
            call_conv: CallConv::Ccc,
        },
        params: vec![tag_param],
        attrs: vec!["nounwind".to_string()],
        blocks,
    });
}

/// Emit LLVM IR text from a `LirProgram`.
pub fn emit_llvm_ir(program: &LirProgram) -> String {
    render_module(&emit_llvm_module(program))
}

/// Emit a thin closure-convention wrapper for a direct-convention function.
/// The wrapper has signature `(i64, ptr, i32) → i64` and unpacks args from
/// the args array, then calls the direct function with individual params.
fn emit_closure_wrapper(func: &LirFunction, linkage: Linkage) -> LlvmFunction {
    let sanitized = sanitize_llvm_symbol_fragment(&func.qualified_name);
    let direct_name = format!("flux_{sanitized}");
    let wrapper_name = format!("flux_{sanitized}.closure_entry");

    let closure_param = LlvmLocal("closure_raw".into());
    let args_param = LlvmLocal("args_ptr".into());
    let nargs_param = LlvmLocal("nargs".into());

    let mut instrs = Vec::new();

    // Unpack parameters from args array.
    let mut call_args = Vec::new();
    for (i, _param) in func.params.iter().enumerate() {
        let gep = LlvmLocal(format!("arg.{i}.ptr"));
        instrs.push(LlvmInstr::GetElementPtr {
            dst: gep.clone(),
            inbounds: true,
            element_ty: LlvmType::i64(),
            base: LlvmOperand::Local(args_param.clone()),
            indices: vec![(
                LlvmType::i32(),
                LlvmOperand::Const(LlvmConst::Int { bits: 32, value: i as i128 }),
            )],
        });
        let val = LlvmLocal(format!("arg.{i}"));
        instrs.push(LlvmInstr::Load {
            dst: val.clone(),
            ty: LlvmType::i64(),
            ptr: LlvmOperand::Local(gep),
            align: Some(8),
        });
        call_args.push((LlvmType::i64(), LlvmOperand::Local(val)));
    }

    // Call the direct function.
    let result = LlvmLocal("result".into());
    instrs.push(LlvmInstr::Call {
        dst: Some(result.clone()),
        tail: false,
        call_conv: Some(CallConv::Fastcc),
        ret_ty: LlvmType::i64(),
        callee: LlvmOperand::Global(GlobalId(direct_name)),
        args: call_args,
        attrs: Vec::new(),
    });

    LlvmFunction {
        linkage,
        name: GlobalId(wrapper_name),
        sig: LlvmFunctionSig {
            ret: LlvmType::i64(),
            params: vec![LlvmType::i64(), LlvmType::Ptr, LlvmType::i32()],
            varargs: false,
            call_conv: CallConv::Ccc,
        },
        params: vec![closure_param, args_param, nargs_param],
        attrs: vec!["nounwind".to_string()],
        blocks: vec![LlvmBlock {
            label: LabelId("entry".into()),
            instrs,
            term: LlvmTerminator::Ret { ty: LlvmType::i64(), value: LlvmOperand::Local(result) },
        }],
    }
}

// ── Per-function emitter ────────────────────────────────────────────────────

/// The runtime's sticky count (`FLUX_RC_STICKY` in `runtime/c/rc.c`): a
/// block whose count is there is never copied, released or freed.
const STATIC_RC: i128 = 0x4000_0000;
const STATIC_HEADER_SIZE: i64 = 8;
/// A heap object counts the fields its release walks in one byte; the Core
/// passes reject anything larger (E087).
const MAX_SCANNED_FIELDS: usize = 255;
const FLUX_OBJ_STRING_TAG: i128 = 0xF1;

/// Values that are the same every time they are made: string and Float
/// literals, Int literals outside 63 bits, the closures of functions that capture nothing, and constructors and tuples
/// whose fields are all such values or immediates. Each is one read-only object outside
/// the heap, with a sticky count, so making one allocates nothing and copying
/// or releasing it does nothing. Reuse needs a count of one, so a static
/// object is never written.
#[derive(Default)]
struct StaticObjects {
    strings: BTreeMap<String, GlobalId>,
    /// Keyed by the double's bits, so 0.0 and -0.0 are two objects.
    floats: BTreeMap<u64, GlobalId>,
    ints: BTreeMap<i64, GlobalId>,
    /// Keyed by the function pointer the closure calls, with its arity.
    closures: BTreeMap<String, (GlobalId, usize)>,
    /// Keyed by constructor tag and fields.
    ctors: BTreeMap<(i32, Vec<StaticWord>), GlobalId>,
    /// Keyed by fields.
    tuples: BTreeMap<Vec<StaticWord>, GlobalId>,
}

/// A word a static object can hold.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum StaticWord {
    /// A tagged immediate: an Int, a Bool, None, the empty list.
    Imm(i64),
    /// Another static object.
    Object(GlobalId),
    /// A raw Float's bits, which only a constructor's raw field holds.
    Raw(u64),
}

impl StaticObjects {
    fn string(&mut self, text: &str) -> GlobalId {
        let next = self.strings.len();
        self.strings
            .entry(text.to_string())
            .or_insert_with(|| GlobalId(format!("flux.str.{next}")))
            .clone()
    }

    fn float(&mut self, bits: u64) -> GlobalId {
        let next = self.floats.len();
        self.floats.entry(bits).or_insert_with(|| GlobalId(format!("flux.float.{next}"))).clone()
    }

    /// An Int outside 63 bits: one inside is an immediate.
    fn int(&mut self, value: i64) -> GlobalId {
        let next = self.ints.len();
        self.ints.entry(value).or_insert_with(|| GlobalId(format!("flux.int.{next}"))).clone()
    }

    fn closure(&mut self, fn_ptr: String, arity: usize) -> GlobalId {
        let next = self.closures.len();
        self.closures
            .entry(fn_ptr)
            .or_insert_with(|| (GlobalId(format!("flux.closure.{next}")), arity))
            .0
            .clone()
    }

    fn ctor(&mut self, tag: i32, fields: Vec<StaticWord>) -> GlobalId {
        let next = self.ctors.len();
        self.ctors
            .entry((tag, fields))
            .or_insert_with(|| GlobalId(format!("flux.ctor.{next}")))
            .clone()
    }

    fn tuple(&mut self, fields: Vec<StaticWord>) -> GlobalId {
        let next = self.tuples.len();
        self.tuples.entry(fields).or_insert_with(|| GlobalId(format!("flux.tuple.{next}"))).clone()
    }

    fn emit(self, module: &mut LlvmModule) {
        let int =
            |bits: u32, value: i128| (LlvmType::Integer(bits), LlvmConst::Int { bits, value });
        let bytes =
            |len: usize| LlvmType::Array { len: len as u64, element: Box::new(LlvmType::i8()) };
        let header = |tag: i128, scan: usize| {
            vec![int(32, STATIC_RC), int(8, scan as i128), int(8, tag), int(16, 0)]
        };
        let object = |name: GlobalId, fields: Vec<(LlvmType, LlvmConst)>| LlvmGlobal {
            linkage: Linkage::Private,
            name,
            ty: LlvmType::Struct {
                packed: false,
                fields: fields.iter().map(|(ty, _)| ty.clone()).collect(),
            },
            is_constant: true,
            thread_local: None,
            value: Some(LlvmConst::Struct { packed: false, fields }),
            attrs: vec![", align 8".to_string()],
        };
        let word = |word: StaticWord| match word {
            StaticWord::Imm(value) => int(64, value as i128),
            StaticWord::Raw(bits) => int(64, bits as i64 as i128),
            StaticWord::Object(global) => {
                (LlvmType::Ptr, LlvmConst::GlobalOffset { global, offset: STATIC_HEADER_SIZE })
            }
        };
        for (text, name) in self.strings {
            // FluxString: its own tag byte, three pad bytes, the length,
            // then the bytes.
            let mut fields = header(FLUX_OBJ_STRING_TAG, 0);
            fields.extend([
                int(8, FLUX_OBJ_STRING_TAG),
                (bytes(3), LlvmConst::ZeroInit),
                int(32, text.len() as i128),
                (
                    bytes(text.len()),
                    LlvmConst::Array {
                        element_ty: LlvmType::i8(),
                        elements: text
                            .bytes()
                            .map(|b| LlvmConst::Int { bits: 8, value: b as i128 })
                            .collect(),
                    },
                ),
            ]);
            module.globals.push(object(name, fields));
        }
        for (bits, name) in self.floats {
            // The `{header, double}` `flux_box_float` builds; the double is
            // written as its bits, which need no decimal form.
            let mut fields = header(FLUX_OBJ_FLOAT as i128, 0);
            fields.push(int(64, bits as i64 as i128));
            module.globals.push(object(name, fields));
        }
        for (value, name) in self.ints {
            // The `{header, int64_t}` `flux_make_int` builds.
            let mut fields = header(FLUX_OBJ_BIGINT as i128, 0);
            fields.push(int(64, value as i128));
            module.globals.push(object(name, fields));
        }
        for (fn_ptr, (name, arity)) in self.closures {
            // FluxClosure: the function, its remaining arity, no captures,
            // nothing applied, padding.
            let mut fields = header(crate::llvm::codegen::FLUX_OBJ_CLOSURE_TAG as i128, 0);
            fields.extend([
                (LlvmType::Ptr, LlvmConst::GlobalRef(GlobalId(fn_ptr))),
                int(32, arity as i128),
                int(32, 0),
                int(32, 0),
                int(32, 0),
            ]);
            module.globals.push(object(name, fields));
        }
        for ((tag, words), name) in self.ctors {
            // FluxAdt: the constructor tag, the count word, the fields. The
            // raw Float fields are last and go unscanned.
            let raw = words.iter().filter(|word| matches!(word, StaticWord::Raw(_))).count();
            let mut fields = header(crate::llvm::codegen::FLUX_OBJ_ADT as i128, words.len() - raw);
            let count = super::lower::count_word(words.len(), raw as u8);
            fields.extend([int(32, tag as i128), int(32, count as i128)]);
            fields.extend(words.into_iter().map(word));
            module.globals.push(object(name, fields));
        }
        for (words, name) in self.tuples {
            // FluxTuple: its own tag byte, three pad bytes, the arity, the
            // fields; the layout `emit_make_tuple` builds on the heap.
            let tag = crate::llvm::codegen::FLUX_OBJ_TUPLE as i128;
            let mut fields = header(tag, words.len());
            fields.extend([int(8, tag), (bytes(3), LlvmConst::ZeroInit)]);
            fields.push(int(32, words.len() as i128));
            fields.extend(words.into_iter().map(word));
            module.globals.push(object(name, fields));
        }
    }
}

/// A block split at an `invoke`: the call, what follows it, and the
/// landing pad.
struct InvokeSplit {
    head: LlvmBlock,
    after: LlvmBlock,
    pad: LlvmBlock,
}

struct FnEmitter<'a> {
    program: &'a LirProgram,
    func: &'a LirFunction,
    is_main: bool,
    next_tmp: u32,
    needed_decls: &'a mut HashSet<String>,
    needed_user_fastcc_decls: &'a mut HashSet<(String, usize)>,
    needed_closure_entry_decls: &'a mut HashSet<String>,
    statics: &'a mut StaticObjects,
    current_instrs: Vec<LlvmInstr>,
    /// Extra blocks emitted by MatchCtor for field extraction.
    extra_blocks: Vec<LlvmBlock>,
    /// Set of LirFuncIds that need closure entry wrappers
    /// (top-level direct functions used as higher-order values via MakeClosure).
    closure_wrappers_needed: &'a mut HashSet<LirFuncId>,
    direct_capture_mode: bool,
    /// Proposal 0162 Phase 3. When true, emit `flux_is_yielding` checks
    /// after each `Call` terminator, consuming the `yield_cont` populated by
    /// the `cont_split` pre-pass to build a real continuation closure on the
    /// yield path.
    ///
    /// Controlled by the `FLUX_YIELD_CHECKS=1` environment variable. Off by
    /// default so existing output is byte-identical.
    emit_yield_checks: bool,
    /// Note where each instruction came from, for a debug build.
    track_locs: bool,
    /// A `-g` build: its handles never get the final bit, so a yield to one
    /// that never resumes still captures the frames it unwinds, and a
    /// debugger stopped in the clause shows them.
    keep_frames: bool,
    /// For the LLVM block being built: (first instruction, LIR location).
    lir_marks: Vec<(usize, LirLoc)>,
    /// For each LLVM block emitted, in order: its marks and the
    /// terminator's location.
    block_locs: Vec<super::emit_debug::BlockLocs>,
    /// The call the terminator just emitted, or a nested handle's prompt,
    /// when its frame holds references across it: its index in
    /// `current_instrs` and what the frame holds, for the landing pad that
    /// releases them (KI-126, KI-133).
    invoke_at: Option<(usize, Vec<LirVar>)>,
    /// Whether the function has an `invoke`, and so needs a personality.
    unwinds: bool,
    /// The variables known to hold a constant a static object can hold.
    static_words: HashMap<LirVar, StaticWord>,
    /// The variables something boxes or unboxes as an Int. Which release they
    /// get is only a matter of speed, as both free any word.
    int_words: HashSet<LirVar>,
}

fn int_words(func: &LirFunction) -> HashSet<LirVar> {
    func.blocks
        .iter()
        .flat_map(|block| &block.instrs)
        .filter_map(|instr| match instr {
            LirInstr::BoxInt { dst: word, .. } | LirInstr::UnboxInt { val: word, .. } => {
                Some(*word)
            }
            _ => None,
        })
        .collect()
}

/// Adds `function` to `module`, with its debug information in a debug build.
fn push_function(
    module: &mut LlvmModule,
    debug: Option<&mut super::emit_debug::DebugBuilder>,
    mut function: LlvmFunction,
    func: &LirFunction,
    block_locs: &[super::emit_debug::BlockLocs],
) {
    if let Some(debug) = debug
        && func.debug.is_some()
    {
        // Debuggers and profilers walk frames by their frame pointers; a
        // plain build's line table leaves the code as it is (0188 S10a).
        if debug.is_full() {
            function.attrs.push("\"frame-pointer\"=\"all\"".to_string());
        }
        debug.add_function(&mut function, func, block_locs);
    }
    module.functions.push(function);
}

impl<'a> FnEmitter<'a> {
    // ── Naming helpers ──────────────────────────────────────────────

    fn var(&self, v: LirVar) -> LlvmOperand {
        LlvmOperand::Local(LlvmLocal(format!("v{}", v.0)))
    }

    fn var_local(&self, v: LirVar) -> LlvmLocal {
        LlvmLocal(format!("v{}", v.0))
    }

    fn label(&self, b: BlockId) -> LabelId {
        LabelId(format!("bb{}", b.0))
    }

    fn tmp(&mut self) -> LlvmLocal {
        let t = LlvmLocal(format!("t{}", self.next_tmp));
        self.next_tmp += 1;
        t
    }

    fn func_name(&self) -> GlobalId {
        let sanitized = sanitize_llvm_symbol_fragment(&self.func.qualified_name);
        if self.is_main {
            GlobalId("flux_main".to_string())
        } else if self.direct_capture_mode {
            GlobalId(format!("flux_{sanitized}$dc"))
        } else {
            GlobalId(format!("flux_{sanitized}"))
        }
    }

    fn emit(&mut self, instr: LlvmInstr) {
        self.current_instrs.push(instr);
    }

    /// The instructions emitted from here on come from `loc`.
    fn mark_loc(&mut self, loc: LirLoc) {
        if !self.track_locs || self.lir_marks.last().is_some_and(|(_, last)| *last == loc) {
            return;
        }
        self.lir_marks.push((self.current_instrs.len(), loc));
    }

    fn i64_const(&self, value: i64) -> LlvmOperand {
        LlvmOperand::Const(LlvmConst::Int { bits: 64, value: value as i128 })
    }

    /// Constructor tags for `Result` / `IoError`, in the order the C runtime's
    /// recoverable-I/O functions expect them.
    ///
    /// Tags are assigned per compilation from the program's data
    /// declarations, so they cannot be fixed in the runtime. The fallbacks
    /// only apply when a program never declares the constructor, in which case
    /// the value is unreachable anyway.
    fn io_result_tag_args(&self) -> Vec<(LlvmType, LlvmOperand)> {
        let tag = |name: &str, fallback: i32| {
            self.program.constructor_tags.get(name).copied().unwrap_or(fallback)
        };
        // Every IoErrorKind variant declared in Flow.IoError must appear here.
        // A kind that is missing is one the native backend can never report,
        // which surfaces as a VM/native parity divergence rather than a build
        // error. Order must match FLUX_IO_TAGS_DECL in flux_rt.h.
        vec![
            (LlvmType::i32(), self.i32_const(tag("Ok", 16))),
            (LlvmType::i32(), self.i32_const(tag("Err", 17))),
            (LlvmType::i32(), self.i32_const(tag("IoError", 18))),
            (LlvmType::i32(), self.i32_const(tag("NotFound", 19))),
            (LlvmType::i32(), self.i32_const(tag("PermissionDenied", 20))),
            (LlvmType::i32(), self.i32_const(tag("AlreadyExists", 21))),
            (LlvmType::i32(), self.i32_const(tag("NotADirectory", 22))),
            (LlvmType::i32(), self.i32_const(tag("IsADirectory", 23))),
            (LlvmType::i32(), self.i32_const(tag("DirectoryNotEmpty", 24))),
            (LlvmType::i32(), self.i32_const(tag("Interrupted", 25))),
            (LlvmType::i32(), self.i32_const(tag("Other", 26))),
        ]
    }

    fn i32_const(&self, value: i32) -> LlvmOperand {
        LlvmOperand::Const(LlvmConst::Int { bits: 32, value: value as i128 })
    }

    /// Emit a call to a C runtime function.
    /// Automatically uses `fastcc` for LLVM prelude helpers (arithmetic, tagging,
    /// ADT constructors) and `ccc` for actual C runtime functions.
    fn call_c(
        &mut self,
        dst: Option<LlvmLocal>,
        name: &str,
        args: Vec<(LlvmType, LlvmOperand)>,
        ret: LlvmType,
    ) {
        let conv = if is_fastcc_prelude_helper(name) {
            CallConv::Fastcc
        } else {
            self.needed_decls.insert(name.to_string());
            CallConv::Ccc
        };
        self.emit(LlvmInstr::Call {
            dst,
            tail: false,
            call_conv: Some(conv),
            ret_ty: ret,
            callee: LlvmOperand::Global(GlobalId(name.to_string())),
            args,
            attrs: Vec::new(),
        });
    }

    /// Emit a call to a prelude helper (fastcc convention).
    /// A Flux function's attributes after `extra`. One with an `invoke` has
    /// a personality, which the unwinder asks about its landing pads; it
    /// follows `uwtable`, as LLVM wants it after the attributes.
    fn function_attrs(&mut self, extra: &[&str]) -> Vec<String> {
        let mut attrs: Vec<String> = extra.iter().map(|attr| attr.to_string()).collect();
        attrs.extend(flux_fn_attrs());
        if self.unwinds {
            self.needed_decls.insert("__gcc_personality_v0".to_string());
            attrs.push("uwtable".to_string());
            attrs.push("personality ptr @__gcc_personality_v0".to_string());
        }
        attrs
    }

    /// Splits the block being finished at its call `at`, which becomes an
    /// `invoke`. The block after it takes the call's result and the rest of
    /// the block; the landing pad releases what the frame held, once per
    /// reference, and goes on unwinding.
    fn split_at_invoke(
        &mut self,
        label: &LabelId,
        at: usize,
        owned: &[LirVar],
        term: LlvmTerminator,
    ) -> InvokeSplit {
        let mut instrs = std::mem::take(&mut self.current_instrs);
        let rest = instrs.split_off(at + 1);
        let Some(LlvmInstr::Call { dst, call_conv, ret_ty, callee, args, .. }) = instrs.pop()
        else {
            unreachable!("invoke_at names a call");
        };
        let after = LabelId(format!("{}.ret", label.0));
        let pad = LabelId(format!("{}.unwind", label.0));
        // The result is defined in the block after the call, where the
        // debug information expects a variable's definition.
        let result = dst.as_ref().map(|dst| LlvmLocal(format!("{}.inv", dst.0)));
        let mut after_instrs = Vec::with_capacity(rest.len() + 1);
        if let (Some(dst), Some(result)) = (dst, result.clone()) {
            // A raw Float worker's `double` (proposal 0210) is copied by a
            // bitcast to its own type: `add` takes integers only.
            after_instrs.push(if ret_ty == LlvmType::i64() {
                LlvmInstr::Binary {
                    dst,
                    op: LlvmValueKind::Add,
                    ty: ret_ty.clone(),
                    lhs: LlvmOperand::Local(result),
                    rhs: self.i64_const(0),
                }
            } else {
                LlvmInstr::Cast {
                    dst,
                    op: LlvmValueKind::Bitcast,
                    from_ty: ret_ty.clone(),
                    operand: LlvmOperand::Local(result),
                    to_ty: ret_ty.clone(),
                }
            });
        }
        after_instrs.extend(rest);

        let caught = LlvmLocal(format!("{}.lp", label.0));
        self.needed_decls.insert("flux_drop".to_string());
        let pad_instrs = std::iter::once(LlvmInstr::LandingPad { dst: caught.clone() })
            .chain(owned.iter().map(|var| LlvmInstr::Call {
                dst: None,
                tail: false,
                call_conv: Some(CallConv::Ccc),
                ret_ty: LlvmType::Void,
                callee: LlvmOperand::Global(GlobalId("flux_drop".to_string())),
                args: vec![(LlvmType::i64(), self.var(*var))],
                attrs: Vec::new(),
            }))
            .collect();
        self.unwinds = true;

        InvokeSplit {
            head: LlvmBlock {
                label: label.clone(),
                instrs,
                term: LlvmTerminator::Invoke {
                    dst: result,
                    call_conv,
                    ret_ty,
                    callee,
                    args,
                    normal: after.clone(),
                    unwind: pad.clone(),
                },
            },
            after: LlvmBlock { label: after, instrs: after_instrs, term },
            pad: LlvmBlock {
                label: pad,
                instrs: pad_instrs,
                term: LlvmTerminator::Resume { value: caught },
            },
        }
    }

    fn call_fastcc(
        &mut self,
        dst: Option<LlvmLocal>,
        name: &str,
        args: Vec<(LlvmType, LlvmOperand)>,
        ret: LlvmType,
    ) {
        if !is_fastcc_prelude_helper(name) {
            self.needed_user_fastcc_decls.insert((name.to_string(), args.len()));
        }
        self.emit(LlvmInstr::Call {
            dst,
            tail: false,
            call_conv: Some(CallConv::Fastcc),
            ret_ty: ret,
            callee: LlvmOperand::Global(GlobalId(name.to_string())),
            args,
            attrs: Vec::new(),
        });
    }

    fn call_extern_fastcc_user(
        &mut self,
        dst: Option<LlvmLocal>,
        name: &str,
        args: Vec<(LlvmType, LlvmOperand)>,
        ret: LlvmType,
    ) {
        // An imported symbol is built from the member's source name, which
        // for a class method holds a type (`List<a>`); its definition was
        // named from the sanitized form.
        let name = sanitize_llvm_symbol_fragment(name);
        self.needed_user_fastcc_decls.insert((name.clone(), args.len()));
        self.emit(LlvmInstr::Call {
            dst,
            tail: false,
            call_conv: Some(CallConv::Fastcc),
            ret_ty: ret,
            callee: LlvmOperand::Global(GlobalId(name)),
            args,
            attrs: Vec::new(),
        });
    }

    // ── Function emission ───────────────────────────────────────────

    fn emit_function(&mut self) -> LlvmFunction {
        // Pre-pass: compute reachable blocks. After tail call promotion,
        // some continuation blocks become orphaned. Emitting them would
        // produce invalid LLVM SSA (undefined phi values).
        let reachable = {
            let mut visited = HashSet::new();
            let mut worklist = vec![0u32]; // entry block
            while let Some(idx) = worklist.pop() {
                if !visited.insert(idx) {
                    continue;
                }
                let Some(block) = self.func.blocks.get(idx as usize) else {
                    continue;
                };
                let successors: Vec<u32> = match &block.terminator {
                    LirTerminator::Jump(t) => vec![t.0],
                    LirTerminator::Branch { then_block, else_block, .. } => {
                        vec![then_block.0, else_block.0]
                    }
                    LirTerminator::Switch { cases, default, .. } => {
                        let mut v: Vec<_> = cases.iter().map(|(_, t)| t.0).collect();
                        v.push(default.0);
                        v
                    }
                    LirTerminator::Call { cont, .. } => vec![cont.0],
                    LirTerminator::MatchCtor { arms, default, .. } => {
                        let mut v: Vec<_> = arms.iter().map(|a| a.target.0).collect();
                        v.push(default.0);
                        v
                    }
                    // Return, TailCall, Unreachable have no successors.
                    _ => vec![],
                };
                worklist.extend(successors);
            }
            visited
        };

        // Pre-pass: collect phi-node information.
        // Block params in LIR are written via Copy instructions in predecessor
        // blocks.  In LLVM SSA, these become phi nodes at the target block.
        let mut phi_info: std::collections::HashMap<u32, Vec<(LirVar, BlockId)>> =
            std::collections::HashMap::new();
        // Collect: for each block param variable, find (source_value, source_block).
        let block_param_vars: HashSet<u32> =
            self.func.blocks.iter().flat_map(|b| b.params.iter().map(|v| v.0)).collect();

        for block in &self.func.blocks {
            // Skip unreachable blocks — their Copy instructions must not
            // contribute phi edges (orphaned by tail call promotion).
            if !reachable.contains(&block.id.0) {
                continue;
            }
            for instr in &block.instrs {
                if let LirInstr::Copy { dst, src } = instr
                    && block_param_vars.contains(&dst.0)
                {
                    phi_info.entry(dst.0).or_default().push((*src, block.id));
                }
            }
        }

        let mut blocks = Vec::new();
        // A block split at an `invoke`: its successors are now reached from
        // the block after the call, so their phis must name that one.
        let mut renamed: std::collections::HashMap<LabelId, LabelId> =
            std::collections::HashMap::new();

        for block in &self.func.blocks {
            // Skip unreachable blocks entirely.
            if !reachable.contains(&block.id.0) {
                continue;
            }

            self.current_instrs.clear();
            self.lir_marks.clear();

            // Emit phi nodes for block parameters.
            for param in &block.params {
                if let Some(incoming) = phi_info.get(&param.0) {
                    self.emit(LlvmInstr::Phi {
                        dst: self.var_local(*param),
                        ty: LlvmType::i64(),
                        incoming: incoming
                            .iter()
                            .map(|(src, blk)| (self.var(*src), self.label(*blk)))
                            .collect(),
                    });
                }
            }

            // A worker's Float parameters arrive as doubles (proposal 0210);
            // the body reads each as the raw word of its bits.
            if block.id.0 == 0 {
                for &param in &self.func.params {
                    if is_float_param(self.func, param) {
                        let local = self.var_local(param);
                        let arrived = float_param_local(&local);
                        self.emit(LlvmInstr::Cast {
                            dst: local,
                            op: LlvmValueKind::Bitcast,
                            from_ty: LlvmType::Double,
                            operand: LlvmOperand::Local(arrived),
                            to_ty: LlvmType::i64(),
                        });
                    }
                }
            }

            // Emit instructions (skip Copy to block params — handled by phi).
            for (index, instr) in block.instrs.iter().enumerate() {
                if let LirInstr::Copy { dst, .. } = instr
                    && block_param_vars.contains(&dst.0)
                {
                    continue; // Skip — this is a phi-bridge Copy.
                }
                self.mark_loc(block.loc(index));
                self.emit_instr(instr);
            }

            // Emit terminator. A call terminator's call instruction is the
            // terminator's, not the last instruction's.
            self.mark_loc(block.term_loc);
            let term = self.emit_terminator(&block.terminator);

            if let Some((at, owned)) = self.invoke_at.take() {
                let label = self.label(block.id);
                let split = self.split_at_invoke(&label, at, &owned, term);
                renamed.insert(label, split.after.label.clone());
                blocks.push(split.head);
                blocks.push(split.after);
                blocks.push(split.pad);
                if self.track_locs {
                    let marks = std::mem::take(&mut self.lir_marks);
                    // The head keeps the marks before the call; the after
                    // block starts with the result's copy, at the call's
                    // location, then the instructions that followed it.
                    let head: Vec<_> =
                        marks.iter().copied().filter(|(from, _)| *from < at).collect();
                    let after: Vec<_> = std::iter::once((0, block.term_loc))
                        .chain(
                            marks
                                .iter()
                                .copied()
                                .filter(|(from, _)| *from > at)
                                .map(|(from, loc)| (from - at, loc)),
                        )
                        .collect();
                    self.block_locs.push((head, block.term_loc));
                    self.block_locs.push((after, block.term_loc));
                    self.block_locs.push((Vec::new(), LirLoc::NONE));
                    for _ in &self.extra_blocks {
                        self.block_locs.push((Vec::new(), LirLoc::NONE));
                    }
                }
                blocks.append(&mut self.extra_blocks);
                continue;
            }

            blocks.push(LlvmBlock {
                label: self.label(block.id),
                instrs: std::mem::take(&mut self.current_instrs),
                term,
            });
            if self.track_locs {
                self.block_locs.push((std::mem::take(&mut self.lir_marks), block.term_loc));
                // Blocks the emitter adds itself are its own glue: line 0.
                for _ in &self.extra_blocks {
                    self.block_locs.push((Vec::new(), LirLoc::NONE));
                }
            }
            // Append any extra blocks emitted by MatchCtor.
            blocks.append(&mut self.extra_blocks);
        }

        for block in &mut blocks {
            for instr in &mut block.instrs {
                if let LlvmInstr::Phi { incoming, .. } = instr {
                    for (_, label) in incoming.iter_mut() {
                        if let Some(after) = renamed.get(label) {
                            *label = after.clone();
                        }
                    }
                }
            }
        }

        if self.is_main {
            // Main: no params, returns i64, ccc (called from C main()).
            LlvmFunction {
                linkage: if is_dict_lir_function(self.func) {
                    Linkage::Internal
                } else {
                    Linkage::External
                },
                name: self.func_name(),
                sig: LlvmFunctionSig {
                    ret: LlvmType::i64(),
                    params: Vec::new(),
                    varargs: false,
                    call_conv: CallConv::Ccc,
                },
                params: Vec::new(),
                attrs: self.function_attrs(&[]),
                blocks,
            }
        } else if self.direct_capture_mode {
            let param_locals: Vec<LlvmLocal> = self
                .func
                .capture_vars
                .iter()
                .chain(self.func.params.iter())
                .map(|p| self.var_local(*p))
                .collect();
            let param_types: Vec<LlvmType> = param_locals.iter().map(|_| LlvmType::i64()).collect();

            LlvmFunction {
                linkage: Linkage::Internal,
                name: self.func_name(),
                sig: LlvmFunctionSig {
                    ret: LlvmType::i64(),
                    params: param_types,
                    varargs: false,
                    call_conv: CallConv::Fastcc,
                },
                params: param_locals,
                attrs: self.function_attrs(&[]),
                blocks,
            }
        } else if self.func.capture_vars.is_empty() {
            // ── Direct calling convention (GHC-style known calls) ──────
            // Top-level function with no captures: takes individual i64 params.
            // No closure preamble needed — params are used directly.
            let param_locals: Vec<LlvmLocal> = self
                .func
                .params
                .iter()
                .map(|&p| {
                    let local = self.var_local(p);
                    if is_float_param(self.func, p) { float_param_local(&local) } else { local }
                })
                .collect();
            let param_types: Vec<LlvmType> =
                self.func.params.iter().map(|&p| param_llvm_type(self.func, p)).collect();

            let is_outline_helper =
                crate::lir::run_async_outline::is_run_async_with_outline_helper(self.func);
            LlvmFunction {
                // @KI-256: only its own module's known calls reach a worker.
                linkage: if is_outline_helper
                    || is_dict_lir_function(self.func)
                    || is_module_local_copy(self.func)
                    || self.func.is_worker
                {
                    Linkage::Internal
                } else {
                    Linkage::External
                },
                name: self.func_name(),
                sig: LlvmFunctionSig {
                    ret: result_llvm_type(self.func),
                    params: param_types,
                    varargs: false,
                    call_conv: CallConv::Fastcc,
                },
                params: param_locals,
                attrs: if is_outline_helper {
                    self.function_attrs(&["noinline"])
                } else {
                    self.function_attrs(&[])
                },
                blocks,
            }
        } else {
            // ── Closure calling convention ─────────────────────────────
            // Function with captures: signature (i64 closure_raw, ptr args_ptr, i32 nargs).
            // Insert an entry preamble that unpacks captures and args.
            let mut entry_instrs = Vec::new();
            let closure_param = LlvmLocal("closure_raw".into());
            let args_param = LlvmLocal("args_ptr".into());
            let _nargs_param = LlvmLocal("nargs".into());

            // Unpack captures from closure payload.
            if !self.func.capture_vars.is_empty() {
                let clo_ptr = LlvmLocal("clo.ptr".into());
                entry_instrs.push(LlvmInstr::Call {
                    dst: Some(clo_ptr.clone()),
                    tail: false,
                    call_conv: Some(CallConv::Fastcc),
                    ret_ty: LlvmType::Ptr,
                    callee: LlvmOperand::Global(GlobalId("flux_untag_boxed_ptr".into())),
                    args: vec![(LlvmType::i64(), LlvmOperand::Local(closure_param.clone()))],
                    attrs: Vec::new(),
                });
                // Captures start at FluxClosure payload field.
                // FluxClosure = {ptr, i32, i32, i32, i32(pad), [0 x i64]}
                // field 5 is the payload (after padding for i64 alignment).
                let cap_base = LlvmLocal("cap.base".into());
                entry_instrs.push(LlvmInstr::GetElementPtr {
                    dst: cap_base.clone(),
                    inbounds: true,
                    element_ty: LlvmType::Named("FluxClosure".into()),
                    base: LlvmOperand::Local(clo_ptr),
                    indices: vec![
                        (
                            LlvmType::i32(),
                            LlvmOperand::Const(LlvmConst::Int { bits: 32, value: 0 }),
                        ),
                        (
                            LlvmType::i32(),
                            LlvmOperand::Const(LlvmConst::Int { bits: 32, value: 5 }),
                        ),
                        (
                            LlvmType::i32(),
                            LlvmOperand::Const(LlvmConst::Int { bits: 32, value: 0 }),
                        ),
                    ],
                });
                for (i, cap_var) in self.func.capture_vars.iter().enumerate() {
                    let cap_gep = LlvmLocal(format!("cap.{i}.ptr"));
                    entry_instrs.push(LlvmInstr::GetElementPtr {
                        dst: cap_gep.clone(),
                        inbounds: true,
                        element_ty: LlvmType::i64(),
                        base: LlvmOperand::Local(cap_base.clone()),
                        indices: vec![(
                            LlvmType::i32(),
                            LlvmOperand::Const(LlvmConst::Int { bits: 32, value: i as i128 }),
                        )],
                    });
                    entry_instrs.push(LlvmInstr::Load {
                        dst: self.var_local(*cap_var),
                        ty: LlvmType::i64(),
                        ptr: LlvmOperand::Local(cap_gep),
                        align: Some(8),
                    });
                }
            }

            // Unpack parameters from args array.
            for (i, param) in self.func.params.iter().enumerate() {
                let arg_gep = LlvmLocal(format!("arg.{i}.ptr"));
                entry_instrs.push(LlvmInstr::GetElementPtr {
                    dst: arg_gep.clone(),
                    inbounds: true,
                    element_ty: LlvmType::i64(),
                    base: LlvmOperand::Local(args_param.clone()),
                    indices: vec![(
                        LlvmType::i32(),
                        LlvmOperand::Const(LlvmConst::Int { bits: 32, value: i as i128 }),
                    )],
                });
                entry_instrs.push(LlvmInstr::Load {
                    dst: self.var_local(*param),
                    ty: LlvmType::i64(),
                    ptr: LlvmOperand::Local(arg_gep),
                    align: Some(8),
                });
            }

            // Prepend entry instructions to the first block. They unpack the
            // closure, so they are at line 0: the first block's marks move
            // down past them.
            if let Some((marks, _)) = self.block_locs.first_mut() {
                for (from, _) in marks.iter_mut() {
                    *from += entry_instrs.len();
                }
            }
            if !blocks.is_empty() {
                let first = &mut blocks[0];
                let mut merged = entry_instrs;
                merged.append(&mut first.instrs);
                first.instrs = merged;
            }

            // Closure entry functions use ccc (C calling convention) so
            // they're compatible with the C runtime's flux_call_closure_c
            // trampoline and safe under opt -O1 (no fastcc register
            // mismatches across indirect calls).
            LlvmFunction {
                linkage: Linkage::Internal,
                name: self.func_name(),
                sig: LlvmFunctionSig {
                    ret: LlvmType::i64(),
                    params: vec![LlvmType::i64(), LlvmType::Ptr, LlvmType::i32()],
                    varargs: false,
                    call_conv: CallConv::Ccc,
                },
                params: vec![closure_param, args_param, _nargs_param],
                attrs: self.function_attrs(&[]),
                blocks,
            }
        }
    }

    // ── Instruction emission ────────────────────────────────────────

    fn emit_instr(&mut self, instr: &LirInstr) {
        match instr {
            LirInstr::Const { dst, value } => self.emit_const(*dst, value),
            LirInstr::Copy { dst, src } => {
                if let Some(word) = self.static_words.get(src).cloned() {
                    self.note_static(*dst, word);
                }
                // SSA identity: %dst = add i64 %src, 0
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: self.var(*src),
                    rhs: self.i64_const(0),
                });
            }

            LirInstr::GetGlobal { dst, global_idx } => {
                // Call C runtime to load from globals table.
                self.call_c(
                    Some(self.var_local(*dst)),
                    "flux_get_global",
                    vec![(LlvmType::i64(), self.i64_const(*global_idx as i64))],
                    LlvmType::i64(),
                );
            }

            LirInstr::TupleGet { dst, tuple, index } => {
                // Inline tuple field access (Phase 4, Proposal 0140):
                // inttoptr → GEP %FluxTuple field 5 (payload) → GEP [i64] index → load i64
                let ptr_tmp = self.tmp();
                self.emit(LlvmInstr::Cast {
                    dst: ptr_tmp.clone(),
                    op: LlvmValueKind::IntToPtr,
                    from_ty: LlvmType::i64(),
                    operand: self.var(*tuple),
                    to_ty: LlvmType::Ptr,
                });
                let payload_ptr = self.tmp();
                self.emit(LlvmInstr::GetElementPtr {
                    dst: payload_ptr.clone(),
                    inbounds: true,
                    element_ty: LlvmType::Named("FluxTuple".into()),
                    base: LlvmOperand::Local(ptr_tmp),
                    indices: vec![
                        (LlvmType::i32(), self.i32_const(0)),
                        (LlvmType::i32(), self.i32_const(5)), // payload field
                        (LlvmType::i32(), self.i32_const(0)),
                    ],
                });
                let field_ptr = self.tmp();
                self.emit(LlvmInstr::GetElementPtr {
                    dst: field_ptr.clone(),
                    inbounds: true,
                    element_ty: LlvmType::i64(),
                    base: LlvmOperand::Local(payload_ptr),
                    indices: vec![(LlvmType::i32(), self.i32_const(*index as i32))],
                });
                self.emit(LlvmInstr::Load {
                    dst: self.var_local(*dst),
                    ty: LlvmType::i64(),
                    ptr: LlvmOperand::Local(field_ptr),
                    align: Some(8),
                });
            }

            // ── Integer arithmetic (raw, untagged) ──────────────────
            LirInstr::IAdd { dst, a, b } => self.emit_binop(*dst, LlvmValueKind::Add, *a, *b),
            LirInstr::ISub { dst, a, b } => self.emit_binop(*dst, LlvmValueKind::Sub, *a, *b),
            LirInstr::IMul { dst, a, b } => self.emit_binop(*dst, LlvmValueKind::Mul, *a, *b),
            LirInstr::IDiv { dst, a, b, span } => self.emit_idiv_call(*dst, *a, *b, *span),
            LirInstr::IRem { dst, a, b, span } => self.emit_irem_call(*dst, *a, *b, *span),
            LirInstr::IAnd { dst, a, b } => self.emit_binop(*dst, LlvmValueKind::And, *a, *b),
            LirInstr::IOr { dst, a, b } => self.emit_binop(*dst, LlvmValueKind::Or, *a, *b),
            LirInstr::IXor { dst, a, b } => self.emit_binop(*dst, LlvmValueKind::Xor, *a, *b),
            LirInstr::IShl { dst, a, b } => self.emit_shift(*dst, LlvmValueKind::Shl, *a, *b),
            LirInstr::IShr { dst, a, b } => self.emit_shift(*dst, LlvmValueKind::AShr, *a, *b),

            LirInstr::ICmp { dst, op, a, b } => {
                let cmp_op = match op {
                    CmpOp::Eq => LlvmCmpOp::Eq,
                    CmpOp::Ne => LlvmCmpOp::Ne,
                    CmpOp::Slt => LlvmCmpOp::Slt,
                    CmpOp::Sle => LlvmCmpOp::Sle,
                    CmpOp::Sgt => LlvmCmpOp::Sgt,
                    CmpOp::Sge => LlvmCmpOp::Sge,
                };
                let cmp_tmp = self.tmp();
                self.emit(LlvmInstr::Icmp {
                    dst: cmp_tmp.clone(),
                    op: cmp_op,
                    ty: LlvmType::i64(),
                    lhs: self.var(*a),
                    rhs: self.var(*b),
                });
                self.emit(LlvmInstr::Cast {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::ZExt,
                    from_ty: LlvmType::i1(),
                    operand: LlvmOperand::Local(cmp_tmp),
                    to_ty: LlvmType::i64(),
                });
            }

            // ── Pointer-tag tag/untag ──────────────────────────────
            // @KI-039: an Int that does not fit inline gets a heap box.
            LirInstr::BoxInt { dst, raw } => {
                self.call_fastcc(
                    Some(self.var_local(*dst)),
                    "flux_box_int",
                    vec![(LlvmType::i64(), self.var(*raw))],
                    LlvmType::i64(),
                );
            }
            LirInstr::TagInt { dst, raw } => {
                // Pointer-tag int: (raw << 1) | 1
                let shifted = self.tmp();
                self.emit(LlvmInstr::Binary {
                    dst: shifted.clone(),
                    op: LlvmValueKind::Shl,
                    ty: LlvmType::i64(),
                    lhs: self.var(*raw),
                    rhs: self.i64_const(1),
                });
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::Or,
                    ty: LlvmType::i64(),
                    lhs: LlvmOperand::Local(shifted),
                    rhs: self.i64_const(1),
                });
            }
            // @KI-039: a word that is not inline is a box.
            LirInstr::UnboxInt { dst, val, release } => {
                let helper = if *release { "flux_unbox_int_move" } else { "flux_unbox_int" };
                self.call_fastcc(
                    Some(self.var_local(*dst)),
                    helper,
                    vec![(LlvmType::i64(), self.var(*val))],
                    LlvmType::i64(),
                );
            }
            LirInstr::UntagInt { dst, val } => {
                // Pointer-tag untag int: val >> 1 (arithmetic shift)
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::AShr,
                    ty: LlvmType::i64(),
                    lhs: self.var(*val),
                    rhs: self.i64_const(1),
                });
            }
            // Proposal 0210: a Float box is an inline allocation and a
            // store, and its unbox a load, where `flux_box_float_rt` and
            // `flux_unbox_float_rt` were calls.
            LirInstr::BoxFloat { dst, raw } => {
                let mem = self.tmp();
                self.call_fastcc(
                    Some(mem.clone()),
                    "flux_bump_alloc_filled",
                    vec![
                        (LlvmType::i32(), self.i32_const(8)),
                        (LlvmType::i32(), self.i32_const(0)),
                        (LlvmType::i32(), self.i32_const(FLUX_OBJ_FLOAT as i32)),
                    ],
                    LlvmType::Ptr,
                );
                self.emit_store_at(LlvmType::i64(), self.var(*raw), &mem, 0);
                self.emit_tag_block(self.var_local(*dst), mem);
            }
            LirInstr::UnboxFloat { dst, val, release } => {
                let ptr = self.tmp();
                self.emit(LlvmInstr::Cast {
                    dst: ptr.clone(),
                    op: LlvmValueKind::IntToPtr,
                    from_ty: LlvmType::i64(),
                    operand: self.var(*val),
                    to_ty: LlvmType::Ptr,
                });
                self.emit(LlvmInstr::Load {
                    dst: self.var_local(*dst),
                    ty: LlvmType::i64(),
                    ptr: LlvmOperand::Local(ptr),
                    align: Some(8),
                });
                if *release {
                    self.call_c(
                        None,
                        "flux_drop_inline",
                        vec![(LlvmType::i64(), self.var(*val))],
                        LlvmType::Void,
                    );
                }
            }
            LirInstr::FBin { dst, op, a, b } => {
                let kind = match op {
                    LirFloatOp::Add => LlvmValueKind::FAdd,
                    LirFloatOp::Sub => LlvmValueKind::FSub,
                    LirFloatOp::Mul => LlvmValueKind::FMul,
                    LirFloatOp::Div => LlvmValueKind::FDiv,
                };
                let (lhs, rhs) = (self.as_double(*a), self.as_double(*b));
                let result = self.tmp();
                self.emit(LlvmInstr::Binary {
                    dst: result.clone(),
                    op: kind,
                    ty: LlvmType::Double,
                    lhs,
                    rhs,
                });
                self.store_double(*dst, LlvmOperand::Local(result));
            }
            // `fsub -0.0, x` flips the sign, as `fneg` does, so `-0.0` is not
            // `0.0` (`fsub 0.0, x` would give `0.0` for both).
            LirInstr::FNeg { dst, a } => {
                let operand = self.as_double(*a);
                let result = self.tmp();
                self.emit(LlvmInstr::Binary {
                    dst: result.clone(),
                    op: LlvmValueKind::FSub,
                    ty: LlvmType::Double,
                    lhs: LlvmOperand::Const(LlvmConst::Float(-0.0)),
                    rhs: operand,
                });
                self.store_double(*dst, LlvmOperand::Local(result));
            }
            LirInstr::FCmp { dst, op, a, b } => {
                let cmp_op = match op {
                    CmpOp::Eq => LlvmCmpOp::Oeq,
                    CmpOp::Ne => LlvmCmpOp::Une,
                    CmpOp::Slt => LlvmCmpOp::Olt,
                    CmpOp::Sle => LlvmCmpOp::Ole,
                    CmpOp::Sgt => LlvmCmpOp::Ogt,
                    CmpOp::Sge => LlvmCmpOp::Oge,
                };
                let (lhs, rhs) = (self.as_double(*a), self.as_double(*b));
                let cmp_tmp = self.tmp();
                self.emit(LlvmInstr::Fcmp {
                    dst: cmp_tmp.clone(),
                    op: cmp_op,
                    ty: LlvmType::Double,
                    lhs,
                    rhs,
                });
                self.emit(LlvmInstr::Cast {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::ZExt,
                    from_ty: LlvmType::i1(),
                    operand: LlvmOperand::Local(cmp_tmp),
                    to_ty: LlvmType::i64(),
                });
            }
            LirInstr::FUnary { dst, op, a } => {
                let operand = self.as_double(*a);
                let result = self.tmp();
                self.call_c(
                    Some(result.clone()),
                    float_math_symbol(*op),
                    vec![(LlvmType::Double, operand)],
                    LlvmType::Double,
                );
                self.store_double(*dst, LlvmOperand::Local(result));
            }
            LirInstr::TagBool { dst, raw } => {
                // Pointer-tag bool: false=2, true=4.
                // raw is i64 0 or 1: result = raw * 2 + 2 = (raw << 1) + 2
                let shifted = self.tmp();
                self.emit(LlvmInstr::Binary {
                    dst: shifted.clone(),
                    op: LlvmValueKind::Shl,
                    ty: LlvmType::i64(),
                    lhs: self.var(*raw),
                    rhs: self.i64_const(1),
                });
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: LlvmOperand::Local(shifted),
                    rhs: self.i64_const(FLUX_FALSE),
                });
            }
            LirInstr::UntagBool { dst, val } => {
                // Pointer-tag untag bool: compare with FLUX_TRUE (4)
                let cmp_tmp = self.tmp();
                self.emit(LlvmInstr::Icmp {
                    dst: cmp_tmp.clone(),
                    op: LlvmCmpOp::Eq,
                    ty: LlvmType::i64(),
                    lhs: self.var(*val),
                    rhs: self.i64_const(FLUX_TRUE),
                });
                self.emit(LlvmInstr::Cast {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::ZExt,
                    from_ty: LlvmType::i1(),
                    operand: LlvmOperand::Local(cmp_tmp),
                    to_ty: LlvmType::i64(),
                });
            }
            LirInstr::TagPtr { dst, ptr } => {
                // Pointer-tag: raw pointer value IS the tagged value (even, >= 12).
                // Just copy the i64 directly.
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: self.var(*ptr),
                    rhs: self.i64_const(0),
                });
            }
            LirInstr::UntagPtr { dst, val } => {
                // Pointer-tag: the tagged value IS the raw pointer.
                // Just copy the i64 directly.
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: self.var(*val),
                    rhs: self.i64_const(0),
                });
            }
            LirInstr::GetTag { dst, val } => {
                // With pointer tagging, GetTag extracts the ADT constructor tag
                // from the heap object. The value is a pointer; load the i32
                // ctor_tag from offset 0 of the pointed-to struct.
                let ptr_tmp = self.tmp();
                self.emit(LlvmInstr::Cast {
                    dst: ptr_tmp.clone(),
                    op: LlvmValueKind::IntToPtr,
                    from_ty: LlvmType::i64(),
                    operand: self.var(*val),
                    to_ty: LlvmType::Ptr,
                });
                let i32_tmp = self.tmp();
                self.emit(LlvmInstr::Load {
                    dst: i32_tmp.clone(),
                    ty: LlvmType::i32(),
                    ptr: LlvmOperand::Local(ptr_tmp),
                    align: Some(4),
                });
                self.emit(LlvmInstr::Cast {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::ZExt,
                    from_ty: LlvmType::i32(),
                    operand: LlvmOperand::Local(i32_tmp),
                    to_ty: LlvmType::i64(),
                });
            }

            // ── Memory operations ───────────────────────────────────
            LirInstr::Load { dst, ptr, offset } => {
                let raw_ptr = self.tmp();
                self.emit(LlvmInstr::Cast {
                    dst: raw_ptr.clone(),
                    op: LlvmValueKind::IntToPtr,
                    from_ty: LlvmType::i64(),
                    operand: self.var(*ptr),
                    to_ty: LlvmType::Ptr,
                });
                if *offset != 0 {
                    let gep = self.tmp();
                    self.emit(LlvmInstr::GetElementPtr {
                        dst: gep.clone(),
                        inbounds: true,
                        element_ty: LlvmType::i8(),
                        base: LlvmOperand::Local(raw_ptr),
                        indices: vec![(LlvmType::i32(), self.i32_const(*offset))],
                    });
                    self.emit(LlvmInstr::Load {
                        dst: self.var_local(*dst),
                        ty: LlvmType::i64(),
                        ptr: LlvmOperand::Local(gep),
                        align: Some(8),
                    });
                } else {
                    self.emit(LlvmInstr::Load {
                        dst: self.var_local(*dst),
                        ty: LlvmType::i64(),
                        ptr: LlvmOperand::Local(raw_ptr),
                        align: Some(8),
                    });
                }
            }
            LirInstr::Store { ptr, offset, val } => {
                let raw_ptr = self.tmp();
                self.emit(LlvmInstr::Cast {
                    dst: raw_ptr.clone(),
                    op: LlvmValueKind::IntToPtr,
                    from_ty: LlvmType::i64(),
                    operand: self.var(*ptr),
                    to_ty: LlvmType::Ptr,
                });
                // ADT header fields (ctor_tag at offset 0, field_count at offset 4)
                // are i32; payload fields (offset >= 8) are i64.
                let (store_ty, align) =
                    if *offset < 8 { (LlvmType::i32(), 4) } else { (LlvmType::i64(), 8) };
                // For i32 stores, truncate the i64 value.
                let store_val = if *offset < 8 {
                    let trunc = self.tmp();
                    self.emit(LlvmInstr::Cast {
                        dst: trunc.clone(),
                        op: LlvmValueKind::Trunc,
                        from_ty: LlvmType::i64(),
                        operand: self.var(*val),
                        to_ty: LlvmType::i32(),
                    });
                    LlvmOperand::Local(trunc)
                } else {
                    self.var(*val)
                };
                if *offset != 0 {
                    let gep = self.tmp();
                    self.emit(LlvmInstr::GetElementPtr {
                        dst: gep.clone(),
                        inbounds: true,
                        element_ty: LlvmType::i8(),
                        base: LlvmOperand::Local(raw_ptr),
                        indices: vec![(LlvmType::i32(), self.i32_const(*offset))],
                    });
                    self.emit(LlvmInstr::Store {
                        ty: store_ty,
                        value: store_val,
                        ptr: LlvmOperand::Local(gep),
                        align: Some(align),
                    });
                } else {
                    self.emit(LlvmInstr::Store {
                        ty: store_ty,
                        value: store_val,
                        ptr: LlvmOperand::Local(raw_ptr),
                        align: Some(align),
                    });
                }
            }
            LirInstr::StoreI32 { ptr, offset, value } => {
                let raw_ptr = self.tmp();
                self.emit(LlvmInstr::Cast {
                    dst: raw_ptr.clone(),
                    op: LlvmValueKind::IntToPtr,
                    from_ty: LlvmType::i64(),
                    operand: self.var(*ptr),
                    to_ty: LlvmType::Ptr,
                });
                let store_val =
                    LlvmOperand::Const(LlvmConst::Int { bits: 32, value: (*value) as i128 });
                if *offset != 0 {
                    let gep = self.tmp();
                    self.emit(LlvmInstr::GetElementPtr {
                        dst: gep.clone(),
                        inbounds: true,
                        element_ty: LlvmType::i8(),
                        base: LlvmOperand::Local(raw_ptr),
                        indices: vec![(LlvmType::i32(), self.i32_const(*offset))],
                    });
                    self.emit(LlvmInstr::Store {
                        ty: LlvmType::i32(),
                        value: store_val,
                        ptr: LlvmOperand::Local(gep),
                        align: Some(4),
                    });
                } else {
                    self.emit(LlvmInstr::Store {
                        ty: LlvmType::i32(),
                        value: store_val,
                        ptr: LlvmOperand::Local(raw_ptr),
                        align: Some(4),
                    });
                }
            }
            LirInstr::Alloc { dst, size, .. } => {
                let ptr_tmp = self.tmp();
                self.call_fastcc(
                    Some(ptr_tmp.clone()),
                    "flux_bump_alloc_inline",
                    vec![
                        (LlvmType::i32(), self.i32_const(*size as i32)),
                        (LlvmType::i32(), self.i32_const(instr.scan_fields_val() as i32)),
                        (LlvmType::i32(), self.i32_const(instr.obj_tag_val() as i32)),
                    ],
                    LlvmType::Ptr,
                );
                self.emit(LlvmInstr::Cast {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::PtrToInt,
                    from_ty: LlvmType::Ptr,
                    operand: LlvmOperand::Local(ptr_tmp),
                    to_ty: LlvmType::i64(),
                });
            }

            // ── PrimCall (CorePrimOp → C runtime) ───────────────────
            LirInstr::PrimCall { dst, op, args } => self.emit_primcall(dst, op, args),

            // ── Aether RC ───────────────────────────────────────────
            LirInstr::Dup { val } => {
                self.call_c(
                    None,
                    "flux_dup_inline",
                    vec![(LlvmType::i64(), self.var(*val))],
                    LlvmType::Void,
                );
            }
            LirInstr::Drop { val } => {
                self.call_c(
                    None,
                    if self.int_words.contains(val) { "flux_drop_int" } else { "flux_drop_inline" },
                    vec![(LlvmType::i64(), self.var(*val))],
                    LlvmType::Void,
                );
            }
            LirInstr::FreeShell { val } => {
                // The helper calls the runtime for every case it does not
                // handle; `needed_decls` holding it adds the helper.
                self.needed_decls.insert("flux_free_shell".to_string());
                let callee =
                    if INLINE_SHELL_FREE { "flux_free_shell_inline" } else { "flux_free_shell" };
                self.call_c(None, callee, vec![(LlvmType::i64(), self.var(*val))], LlvmType::Void);
            }
            LirInstr::IsUnique { dst, val } => {
                let bool_tmp = self.tmp();
                self.call_c(
                    Some(bool_tmp.clone()),
                    "flux_rc_is_unique",
                    vec![(LlvmType::i64(), self.var(*val))],
                    LlvmType::i1(),
                );
                self.emit(LlvmInstr::Cast {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::ZExt,
                    from_ty: LlvmType::i1(),
                    operand: LlvmOperand::Local(bool_tmp),
                    to_ty: LlvmType::i64(),
                });
            }
            LirInstr::DropReuse { dst, val, size } => {
                let ptr_tmp = self.tmp();
                self.call_c(
                    Some(ptr_tmp.clone()),
                    "flux_drop_reuse",
                    vec![
                        (LlvmType::i64(), self.var(*val)),
                        (LlvmType::i32(), self.i32_const(*size as i32)),
                    ],
                    LlvmType::Ptr,
                );
                self.emit(LlvmInstr::Cast {
                    dst: self.var_local(*dst),
                    op: LlvmValueKind::PtrToInt,
                    from_ty: LlvmType::Ptr,
                    operand: LlvmOperand::Local(ptr_tmp),
                    to_ty: LlvmType::i64(),
                });
            }

            // ── Closures ────────────────────────────────────────────
            LirInstr::MakeClosure { dst, func_id, captures } => {
                self.emit_make_closure(*dst, *func_id, captures);
            }
            LirInstr::MakeExternClosure { dst, symbol, arity } => {
                self.emit_make_extern_closure(*dst, symbol, *arity);
            }

            // ── Collections ─────────────────────────────────────────
            LirInstr::MakeArray { dst, elements } => {
                self.emit_make_collection(*dst, elements, "flux_array_new");
            }
            LirInstr::MakeTuple { dst, elements } => {
                debug_assert!(elements.len() <= MAX_SCANNED_FIELDS, "E087 missed a tuple");
                self.emit_make_tuple(*dst, elements);
            }
            LirInstr::MakeHash { dst, pairs } => {
                self.emit_make_hash(*dst, pairs);
            }
            LirInstr::MakeList { dst, elements } => {
                self.emit_make_list(*dst, elements);
            }
            LirInstr::Interpolate { dst, parts } => {
                self.emit_interpolate(*dst, parts);
            }

            // ── Constructor creation ────────────────────────────────
            LirInstr::MakeCtor { dst, ctor_tag, fields, raw, .. } => {
                self.emit_make_ctor(*dst, *ctor_tag, fields, *raw);
            }
        }
    }

    // ── Instruction helpers ─────────────────────────────────────────

    /// The arguments of a known call to `target`: a word each, and a double
    /// at a worker's raw Float position (proposal 0210).
    fn direct_call_args(
        &mut self,
        target: &LirFunction,
        args: &[LirVar],
    ) -> Vec<(LlvmType, LlvmOperand)> {
        args.iter()
            .zip(target.params.iter().map(Some).chain(std::iter::repeat(None)))
            .map(|(&arg, param)| {
                if param.is_some_and(|&param| is_float_param(target, param)) {
                    (LlvmType::Double, self.as_double(arg))
                } else {
                    (LlvmType::i64(), self.var(arg))
                }
            })
            .collect()
    }

    /// A raw Float word as a `double`.
    fn as_double(&mut self, var: LirVar) -> LlvmOperand {
        let dbl = self.tmp();
        self.emit(LlvmInstr::Cast {
            dst: dbl.clone(),
            op: LlvmValueKind::Bitcast,
            from_ty: LlvmType::i64(),
            operand: self.var(var),
            to_ty: LlvmType::Double,
        });
        LlvmOperand::Local(dbl)
    }

    /// Defines `dst` as the raw word of the `double` `value`.
    fn store_double(&mut self, dst: LirVar, value: LlvmOperand) {
        self.emit(LlvmInstr::Cast {
            dst: self.var_local(dst),
            op: LlvmValueKind::Bitcast,
            from_ty: LlvmType::Double,
            operand: value,
            to_ty: LlvmType::i64(),
        });
    }

    fn emit_binop(&mut self, dst: LirVar, op: LlvmValueKind, a: LirVar, b: LirVar) {
        self.emit(LlvmInstr::Binary {
            dst: self.var_local(dst),
            op,
            ty: LlvmType::i64(),
            lhs: self.var(a),
            rhs: self.var(b),
        });
    }

    // @KI-218: LLVM makes a shift by 64 or more, or by a negative amount,
    // poison. The VM and the constant folders take the amount modulo 64, so
    // native code masks it too; x86-64 folds the `and` into the shift.
    fn emit_shift(&mut self, dst: LirVar, op: LlvmValueKind, a: LirVar, b: LirVar) {
        let amount = self.tmp();
        self.emit(LlvmInstr::Binary {
            dst: amount.clone(),
            op: LlvmValueKind::And,
            ty: LlvmType::i64(),
            lhs: self.var(b),
            rhs: self.i64_const(63),
        });
        self.emit(LlvmInstr::Binary {
            dst: self.var_local(dst),
            op,
            ty: LlvmType::i64(),
            lhs: self.var(a),
            rhs: LlvmOperand::Local(amount),
        });
    }

    /// Integer division of raw Ints, through the inlined `flux_idiv_at`
    /// prelude helper: a zero check that panics with the position, and no
    /// runtime call on the common path.
    fn emit_idiv_call(
        &mut self,
        dst: LirVar,
        a: LirVar,
        b: LirVar,
        span: crate::diagnostics::position::Span,
    ) {
        self.emit_int_div_at(dst, a, b, span, "flux_idiv_at");
    }

    /// Integer remainder of raw Ints, through `flux_imod_at`.
    fn emit_irem_call(
        &mut self,
        dst: LirVar,
        a: LirVar,
        b: LirVar,
        span: crate::diagnostics::position::Span,
    ) {
        self.emit_int_div_at(dst, a, b, span, "flux_imod_at");
    }

    fn emit_int_div_at(
        &mut self,
        dst: LirVar,
        a: LirVar,
        b: LirVar,
        span: crate::diagnostics::position::Span,
        helper: &str,
    ) {
        let result = self.var_local(dst);
        self.call_c(
            Some(result),
            helper,
            vec![
                (LlvmType::i64(), self.var(a)),
                (LlvmType::i64(), self.var(b)),
                (LlvmType::i64(), self.i64_const(span.start.line as i64)),
                (LlvmType::i64(), self.i64_const((span.start.column + 1) as i64)),
            ],
            LlvmType::i64(),
        );
    }

    fn emit_const(&mut self, dst: LirVar, value: &LirConst) {
        let word = match value {
            // A raw word is never a uniform one, so no static object holds it.
            LirConst::Int(_) | LirConst::RawFloat(_) => None,
            LirConst::Bool(b) => Some(if *b { FLUX_TRUE } else { FLUX_FALSE }),
            LirConst::None => Some(FLUX_NONE),
            LirConst::Unit => Some(FLUX_UNIT),
            LirConst::EmptyList => Some(FLUX_EMPTY_LIST),
            LirConst::Tagged(n) => Some(*n),
            LirConst::BigInt(_) | LirConst::Float(_) | LirConst::String(_) => None,
        };
        if let Some(word) = word {
            self.note_static(dst, StaticWord::Imm(word));
        }
        if let LirConst::RawFloat(f) = value {
            self.note_static(dst, StaticWord::Raw(f.to_bits()));
        }
        match value {
            LirConst::Int(n) => {
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: self.i64_const(*n),
                    rhs: self.i64_const(0),
                });
            }
            LirConst::RawFloat(f) => {
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: self.i64_const(f.to_bits() as i64),
                    rhs: self.i64_const(0),
                });
            }
            LirConst::BigInt(n) => {
                // @KI-039: a static box, as a Float literal is, so a literal
                // operand no binder drops leaks nothing.
                let gid = self.statics.int(*n);
                self.emit_static_ref(dst, gid);
            }
            LirConst::Float(f) => {
                // @KI-161: a literal operand has no binder to drop it, so a
                // box made at each use leaked; a static object needs no drop.
                let gid = self.statics.float(f.to_bits());
                self.emit_static_ref(dst, gid);
            }
            LirConst::Bool(b) => {
                let value = if *b { FLUX_TRUE } else { FLUX_FALSE };
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: self.i64_const(value),
                    rhs: self.i64_const(0),
                });
            }
            LirConst::String(s) => {
                let gid = self.statics.string(s);
                self.emit_static_ref(dst, gid);
            }
            LirConst::None => {
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: self.i64_const(FLUX_NONE),
                    rhs: self.i64_const(0),
                });
            }
            LirConst::Unit => {
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: self.i64_const(FLUX_UNIT),
                    rhs: self.i64_const(0),
                });
            }
            LirConst::EmptyList => {
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: self.i64_const(FLUX_EMPTY_LIST),
                    rhs: self.i64_const(0),
                });
            }
            LirConst::Tagged(n) => {
                self.emit(LlvmInstr::Binary {
                    dst: self.var_local(dst),
                    op: LlvmValueKind::Add,
                    ty: LlvmType::i64(),
                    lhs: self.i64_const(*n),
                    rhs: self.i64_const(0),
                });
            }
        }
    }

    fn emit_primcall(&mut self, dst: &Option<LirVar>, op: &CorePrimOp, args: &[LirVar]) {
        // A nested handle's prompt names the enclosing handles' evidence
        // after its own arguments. The frame holds that across the clause the
        // prompt runs, so the prompt is an `invoke` whose landing pad
        // releases it; lowering ended the block after it (KI-133).
        if let CorePrimOp::YieldPrompt = op
            && args.len() > 4
        {
            self.emit_primcall(dst, op, &args[..4]);
            if UNWIND_CLEANUP && matches!(self.current_instrs.last(), Some(LlvmInstr::Call { .. }))
            {
                self.invoke_at = Some((self.current_instrs.len() - 1, args[4..].to_vec()));
            }
            return;
        }
        // Some fiber shims need program-specific constructor tags. The LLVM
        // emitter supplies them because the C runtime cannot know those tags.
        if let CorePrimOp::FiberNewScope = op {
            let tag = self.program.constructor_tags.get("Scope").copied().unwrap_or(5); // 5 = first user ADT tag (matches lir/lower.rs)
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            self.call_c(
                dst_local,
                "flux_fiber_new_scope",
                vec![(LlvmType::i32(), self.i32_const(tag))],
                ret_ty,
            );
            return;
        }

        if let CorePrimOp::FiberTry = op {
            let ok_tag = self.program.constructor_tags.get("Ok").copied().unwrap_or(5);
            let err_tag = self.program.constructor_tags.get("Err").copied().unwrap_or(6);
            let panicked_tag = self.program.constructor_tags.get("Panicked").copied().unwrap_or(7);
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            self.call_c(
                dst_local,
                "flux_fiber_try",
                vec![
                    (LlvmType::i32(), self.i32_const(ok_tag)),
                    (LlvmType::i32(), self.i32_const(err_tag)),
                    (LlvmType::i32(), self.i32_const(panicked_tag)),
                    (LlvmType::i64(), self.var(args[0])),
                ],
                ret_ty,
            );
            return;
        }

        if let CorePrimOp::EventPoll = op {
            let ready_tag = self.program.constructor_tags.get("Ready").copied().unwrap_or(5);
            let pending_tag = self.program.constructor_tags.get("Pending").copied().unwrap_or(6);
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            self.call_c(
                dst_local,
                "flux_event_poll",
                vec![
                    (LlvmType::i32(), self.i32_const(ready_tag)),
                    (LlvmType::i32(), self.i32_const(pending_tag)),
                    (LlvmType::i64(), self.var(args[0])),
                ],
                ret_ty,
            );
            return;
        }

        if let CorePrimOp::HttpParseRequest = op {
            let tag = |name: &str, fallback: i32| {
                self.program.constructor_tags.get(name).copied().unwrap_or(fallback)
            };
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            self.call_c(
                dst_local,
                "flux_http_parse_request",
                vec![
                    (LlvmType::i32(), self.i32_const(tag("HttpNeedMore", 5))),
                    (LlvmType::i32(), self.i32_const(tag("HttpParsed", 6))),
                    (LlvmType::i32(), self.i32_const(tag("HttpParseFailure", 7))),
                    (LlvmType::i32(), self.i32_const(tag("Request", 8))),
                    (LlvmType::i32(), self.i32_const(tag("Get", 9))),
                    (LlvmType::i32(), self.i32_const(tag("Post", 10))),
                    (LlvmType::i32(), self.i32_const(tag("Put", 11))),
                    (LlvmType::i32(), self.i32_const(tag("Delete", 12))),
                    (LlvmType::i32(), self.i32_const(tag("Patch", 13))),
                    (LlvmType::i32(), self.i32_const(tag("Head", 14))),
                    (LlvmType::i32(), self.i32_const(tag("Options", 15))),
                    (LlvmType::i64(), self.var(args[0])),
                    (LlvmType::i64(), self.var(args[1])),
                ],
                ret_ty,
            );
            return;
        }

        if let CorePrimOp::HttpParseUrl = op {
            let tag = |name: &str, fallback: i32| {
                self.program.constructor_tags.get(name).copied().unwrap_or(fallback)
            };
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            self.call_c(
                dst_local,
                "flux_http_parse_url",
                vec![
                    (LlvmType::i32(), self.i32_const(tag("HttpUrlParsed", 5))),
                    (LlvmType::i32(), self.i32_const(tag("HttpUrlFailure", 6))),
                    (LlvmType::i64(), self.var(args[0])),
                ],
                ret_ty,
            );
            return;
        }

        if let CorePrimOp::HttpWriteRequest = op {
            let tag = |name: &str, fallback: i32| {
                self.program.constructor_tags.get(name).copied().unwrap_or(fallback)
            };
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            self.call_c(
                dst_local,
                "flux_http_write_request",
                vec![
                    (LlvmType::i32(), self.i32_const(tag("Get", 5))),
                    (LlvmType::i32(), self.i32_const(tag("Post", 6))),
                    (LlvmType::i32(), self.i32_const(tag("Put", 7))),
                    (LlvmType::i32(), self.i32_const(tag("Delete", 8))),
                    (LlvmType::i32(), self.i32_const(tag("Patch", 9))),
                    (LlvmType::i32(), self.i32_const(tag("Head", 10))),
                    (LlvmType::i32(), self.i32_const(tag("Options", 11))),
                    (LlvmType::i64(), self.var(args[0])),
                    (LlvmType::i64(), self.var(args[1])),
                    (LlvmType::i64(), self.var(args[2])),
                    (LlvmType::i64(), self.var(args[3])),
                    (LlvmType::i64(), self.var(args[4])),
                ],
                ret_ty,
            );
            return;
        }

        if let CorePrimOp::HttpParseResponse = op {
            let tag = |name: &str, fallback: i32| {
                self.program.constructor_tags.get(name).copied().unwrap_or(fallback)
            };
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            self.call_c(
                dst_local,
                "flux_http_parse_response",
                vec![
                    (LlvmType::i32(), self.i32_const(tag("HttpResponseNeedMore", 5))),
                    (LlvmType::i32(), self.i32_const(tag("HttpResponseParsed", 6))),
                    (LlvmType::i32(), self.i32_const(tag("HttpResponseFailure", 7))),
                    (LlvmType::i32(), self.i32_const(tag("Response", 8))),
                    (LlvmType::i64(), self.var(args[0])),
                ],
                ret_ty,
            );
            return;
        }

        // TryReadFile builds Ok/Err/IoError values, so the C runtime needs
        // this program's constructor tags. Tags are assigned per compilation.
        // Fs mutations return Result<Unit, IoError>, so the C runtime needs
        // this program's constructor tags. Predicates return Bool and are
        // plain calls handled by the generic path.
        if matches!(
            op,
            CorePrimOp::FsWriteFile
                | CorePrimOp::FsCreateDirAll
                | CorePrimOp::FsRemoveFile
                | CorePrimOp::FsRemoveDirAll
                | CorePrimOp::FsRename
                | CorePrimOp::FsListDir
                | CorePrimOp::Sha256File
                | CorePrimOp::EnvCwd
        ) {
            let c_name = match op {
                CorePrimOp::FsWriteFile => "flux_fs_write_file",
                CorePrimOp::FsCreateDirAll => "flux_fs_create_dir_all",
                CorePrimOp::FsRemoveFile => "flux_fs_remove_file",
                CorePrimOp::FsRemoveDirAll => "flux_fs_remove_dir_all",
                CorePrimOp::FsListDir => "flux_fs_list_dir",
                CorePrimOp::Sha256File => "flux_sha256_file",
                CorePrimOp::EnvCwd => "flux_env_cwd",
                _ => "flux_fs_rename",
            };
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            let mut call_args = self.io_result_tag_args();
            for arg in args {
                call_args.push((LlvmType::i64(), self.var(*arg)));
            }
            self.call_c(dst_local, c_name, call_args, ret_ty);
            return;
        }

        // FsMetadata builds a FileMeta record, so it needs that constructor's
        // tag in addition to the shared Result/IoError ones.
        if let CorePrimOp::FsMetadata = op {
            let file_meta_tag =
                self.program.constructor_tags.get("FileMeta").copied().unwrap_or(27);
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            let mut call_args = self.io_result_tag_args();
            call_args.push((LlvmType::i32(), self.i32_const(file_meta_tag)));
            call_args.push((LlvmType::i64(), self.var(args[0])));
            self.call_c(dst_local, "flux_fs_metadata", call_args, ret_ty);
            return;
        }

        // ProcRun builds a ProcOutput record, so like FsMetadata it needs that
        // constructor's tag alongside the shared Result/IoError ones.
        if let CorePrimOp::ProcRun = op {
            let proc_output_tag =
                self.program.constructor_tags.get("ProcOutput").copied().unwrap_or(28);
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            let mut call_args = self.io_result_tag_args();
            call_args.push((LlvmType::i32(), self.i32_const(proc_output_tag)));
            call_args.push((LlvmType::i64(), self.var(args[0])));
            call_args.push((LlvmType::i64(), self.var(args[1])));
            self.call_c(dst_local, "flux_proc_run", call_args, ret_ty);
            return;
        }

        if let CorePrimOp::TryReadFile = op {
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            let mut call_args = self.io_result_tag_args();
            call_args.push((LlvmType::i64(), self.var(args[0])));
            self.call_c(dst_local, "flux_try_read_file", call_args, ret_ty);
            return;
        }

        if let CorePrimOp::JsonParse = op {
            let tag = |name: &str, fallback: i32| {
                self.program.constructor_tags.get(name).copied().unwrap_or(fallback)
            };
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            self.call_c(
                dst_local,
                "flux_json_parse",
                vec![
                    (LlvmType::i32(), self.i32_const(tag("JsonNull", 5))),
                    (LlvmType::i32(), self.i32_const(tag("JsonBool", 6))),
                    (LlvmType::i32(), self.i32_const(tag("JsonNumber", 7))),
                    (LlvmType::i32(), self.i32_const(tag("JsonInt", 8))),
                    (LlvmType::i32(), self.i32_const(tag("JsonFloat", 9))),
                    (LlvmType::i32(), self.i32_const(tag("JsonString", 10))),
                    (LlvmType::i32(), self.i32_const(tag("JsonArray", 11))),
                    (LlvmType::i32(), self.i32_const(tag("JsonObject", 12))),
                    (LlvmType::i32(), self.i32_const(tag("JsonError", 13))),
                    (LlvmType::i32(), self.i32_const(tag("JsonOk", 14))),
                    (LlvmType::i32(), self.i32_const(tag("JsonErr", 15))),
                    (LlvmType::i64(), self.var(args[0])),
                ],
                ret_ty,
            );
            return;
        }

        if let CorePrimOp::JsonStringify = op {
            let tag = |name: &str, fallback: i32| {
                self.program.constructor_tags.get(name).copied().unwrap_or(fallback)
            };
            let dst_local = dst.map(|d| self.var_local(d));
            let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };
            self.call_c(
                dst_local,
                "flux_json_stringify",
                vec![
                    (LlvmType::i32(), self.i32_const(tag("JsonNull", 5))),
                    (LlvmType::i32(), self.i32_const(tag("JsonBool", 6))),
                    (LlvmType::i32(), self.i32_const(tag("JsonNumber", 7))),
                    (LlvmType::i32(), self.i32_const(tag("JsonInt", 8))),
                    (LlvmType::i32(), self.i32_const(tag("JsonFloat", 9))),
                    (LlvmType::i32(), self.i32_const(tag("JsonString", 10))),
                    (LlvmType::i32(), self.i32_const(tag("JsonArray", 11))),
                    (LlvmType::i32(), self.i32_const(tag("JsonObject", 12))),
                    (LlvmType::i64(), self.var(args[0])),
                ],
                ret_ty,
            );
            return;
        }

        let mut llvm_args: Vec<(LlvmType, LlvmOperand)> =
            args.iter().map(|a| (LlvmType::i64(), self.var(*a))).collect();
        // @KI-258: a `-g` build gives no handle the final bit, so its frames
        // are captured as before (`tests/parity_debug/effect_discard.flx`).
        // The kind is a tagged Int: the bit is shifted once.
        if let CorePrimOp::EvvInsert = op
            && self.keep_frames
            && let Some((_, kind)) = llvm_args.get_mut(5)
        {
            let masked = self.tmp();
            self.emit(LlvmInstr::Binary {
                dst: masked.clone(),
                op: LlvmValueKind::And,
                ty: LlvmType::i64(),
                lhs: kind.clone(),
                rhs: self.i64_const(!(crate::aether::tail_resumptive::FINAL_BIT << 1)),
            });
            *kind = LlvmOperand::Local(masked);
        }
        // `flux_assert_throws` always takes the expected message; without
        // one, the runtime would read whatever the second argument register
        // holds as a string.
        if matches!(op, CorePrimOp::AssertThrows) && args.len() == 1 {
            llvm_args.push((LlvmType::i64(), self.i64_const(0)));
        }
        let dst_local = dst.map(|d| self.var_local(d));

        // Map CorePrimOp to C runtime function name.
        let c_name = primop_c_name(op);
        let ret_ty = if dst.is_some() { LlvmType::i64() } else { LlvmType::Void };

        self.call_c(dst_local, &c_name, llvm_args, ret_ty);
    }

    fn emit_make_closure(&mut self, dst: LirVar, func_id: LirFuncId, captures: &[LirVar]) {
        debug_assert!(captures.len() <= MAX_SCANNED_FIELDS, "E087 missed a closure");
        let target =
            self.program.func_by_id(func_id).expect("MakeClosure references unknown LirFuncId");
        let arity = target.params.len();
        let sanitized_target = sanitize_llvm_symbol_fragment(&target.qualified_name);

        // For direct-convention functions (no captures), the closure must
        // reference the closure-convention WRAPPER, not the direct function.
        // The wrapper unpacks args and calls the direct function.
        let fn_ptr_name = if target.capture_vars.is_empty() && target.qualified_name != "main" {
            self.closure_wrappers_needed.insert(func_id);
            format!("flux_{sanitized_target}.closure_entry")
        } else if target.qualified_name == "main" {
            "flux_main".to_string()
        } else {
            format!("flux_{sanitized_target}")
        };

        // flux_make_closure(ptr fn_ptr, i32 arity, ptr captures, i32 cap_count,
        //                   ptr applied, i32 applied_count) → i64
        // Called with fastcc (it's an LLVM IR helper from emit_closure_support).
        if captures.is_empty() {
            let gid = self.statics.closure(fn_ptr_name, arity);
            self.emit_static_ref(dst, gid);
        } else {
            let arr = self.tmp();
            self.emit(LlvmInstr::Alloca {
                dst: arr.clone(),
                ty: LlvmType::Array {
                    len: captures.len() as u64,
                    element: Box::new(LlvmType::i64()),
                },
                count: None,
                align: Some(8),
            });
            for (i, cap) in captures.iter().enumerate() {
                let gep = self.tmp();
                self.emit(LlvmInstr::GetElementPtr {
                    dst: gep.clone(),
                    inbounds: true,
                    element_ty: LlvmType::i64(),
                    base: LlvmOperand::Local(arr.clone()),
                    indices: vec![(LlvmType::i32(), self.i32_const(i as i32))],
                });
                self.emit(LlvmInstr::Store {
                    ty: LlvmType::i64(),
                    value: self.var(*cap),
                    ptr: LlvmOperand::Local(gep),
                    align: Some(8),
                });
            }
            self.call_fastcc(
                Some(self.var_local(dst)),
                "flux_make_closure",
                vec![
                    (
                        LlvmType::Ptr,
                        LlvmOperand::Global(GlobalId(format!("flux_{sanitized_target}"))),
                    ),
                    (LlvmType::i32(), self.i32_const(arity as i32)),
                    (LlvmType::Ptr, LlvmOperand::Local(arr)),
                    (LlvmType::i32(), self.i32_const(captures.len() as i32)),
                    (LlvmType::Ptr, LlvmOperand::Const(LlvmConst::Null)),
                    (LlvmType::i32(), self.i32_const(0)),
                ],
                LlvmType::i64(),
            );
        }
    }

    fn emit_make_extern_closure(&mut self, dst: LirVar, symbol: &str, arity: usize) {
        let wrapper_name = format!("{symbol}.closure_entry");
        self.needed_closure_entry_decls.insert(wrapper_name.clone());
        let gid = self.statics.closure(wrapper_name, arity);
        self.emit_static_ref(dst, gid);
    }

    /// The value of a static object: the address just past its header.
    fn emit_static_ref(&mut self, dst: LirVar, gid: GlobalId) {
        self.note_static(dst, StaticWord::Object(gid.clone()));
        self.emit_static_ref_into(self.var_local(dst), gid);
    }

    fn emit_static_ref_into(&mut self, dst: LlvmLocal, gid: GlobalId) {
        let payload = self.tmp();
        self.emit(LlvmInstr::GetElementPtr {
            dst: payload.clone(),
            inbounds: true,
            element_ty: LlvmType::i8(),
            base: LlvmOperand::Global(gid),
            indices: vec![(LlvmType::i64(), self.i64_const(STATIC_HEADER_SIZE))],
        });
        self.emit(LlvmInstr::Cast {
            dst,
            op: LlvmValueKind::PtrToInt,
            from_ty: LlvmType::Ptr,
            operand: LlvmOperand::Local(payload),
            to_ty: LlvmType::i64(),
        });
    }

    fn emit_make_collection(&mut self, dst: LirVar, elements: &[LirVar], c_func: &str) {
        if elements.is_empty() {
            self.call_c(
                Some(self.var_local(dst)),
                c_func,
                vec![
                    (LlvmType::Ptr, LlvmOperand::Const(LlvmConst::Null)),
                    (LlvmType::i32(), self.i32_const(0)),
                ],
                LlvmType::i64(),
            );
        } else {
            let arr = self.tmp();
            self.emit(LlvmInstr::Alloca {
                dst: arr.clone(),
                ty: LlvmType::Array {
                    len: elements.len() as u64,
                    element: Box::new(LlvmType::i64()),
                },
                count: None,
                align: Some(8),
            });
            for (i, elem) in elements.iter().enumerate() {
                let gep = self.tmp();
                self.emit(LlvmInstr::GetElementPtr {
                    dst: gep.clone(),
                    inbounds: true,
                    element_ty: LlvmType::i64(),
                    base: LlvmOperand::Local(arr.clone()),
                    indices: vec![(LlvmType::i32(), self.i32_const(i as i32))],
                });
                self.emit(LlvmInstr::Store {
                    ty: LlvmType::i64(),
                    value: self.var(*elem),
                    ptr: LlvmOperand::Local(gep),
                    align: Some(8),
                });
            }
            self.call_c(
                Some(self.var_local(dst)),
                c_func,
                vec![
                    (LlvmType::Ptr, LlvmOperand::Local(arr)),
                    (LlvmType::i32(), self.i32_const(elements.len() as i32)),
                ],
                LlvmType::i64(),
            );
        }
    }

    fn emit_interpolate(&mut self, dst: LirVar, parts: &[LirVar]) {
        // String interpolation: use interpolation-friendly formatting for each part.
        if parts.is_empty() {
            self.call_c(
                Some(self.var_local(dst)),
                "flux_string_new",
                vec![
                    (LlvmType::Ptr, LlvmOperand::Const(LlvmConst::Null)),
                    (LlvmType::i32(), self.i32_const(0)),
                ],
                LlvmType::i64(),
            );
            return;
        }
        let mut current = self.tmp();
        self.call_c(
            Some(current.clone()),
            "flux_to_string_value",
            vec![(LlvmType::i64(), self.var(parts[0]))],
            LlvmType::i64(),
        );
        for &part in &parts[1..] {
            let part_str = self.tmp();
            self.call_c(
                Some(part_str.clone()),
                "flux_to_string_value",
                vec![(LlvmType::i64(), self.var(part))],
                LlvmType::i64(),
            );
            let next = self.tmp();
            self.call_c(
                Some(next.clone()),
                "flux_string_concat",
                vec![
                    (LlvmType::i64(), LlvmOperand::Local(current.clone())),
                    (LlvmType::i64(), LlvmOperand::Local(part_str.clone())),
                ],
                LlvmType::i64(),
            );
            // The concat only borrows both strings, so only the last join
            // has an owner; this join's inputs are let go (KI-160).
            for val in [current, part_str] {
                self.call_c(
                    None,
                    "flux_drop",
                    vec![(LlvmType::i64(), LlvmOperand::Local(val))],
                    LlvmType::Void,
                );
            }
            current = next;
        }
        self.emit(LlvmInstr::Binary {
            dst: self.var_local(dst),
            op: LlvmValueKind::Add,
            ty: LlvmType::i64(),
            lhs: LlvmOperand::Local(current),
            rhs: self.i64_const(0),
        });
    }

    fn emit_make_hash(&mut self, dst: LirVar, pairs: &[LirVar]) {
        // Build HAMT from interleaved key-value pairs.
        // Start with flux_hamt_empty(), then flux_hamt_set_literal(map, key, val) for each pair.
        let mut current = self.tmp();
        self.call_c(Some(current.clone()), "flux_hamt_empty", Vec::new(), LlvmType::i64());
        for chunk in pairs.chunks(2) {
            if chunk.len() == 2 {
                let next = self.tmp();
                self.call_c(
                    Some(next.clone()),
                    "flux_hamt_set_literal",
                    vec![
                        (LlvmType::i64(), LlvmOperand::Local(current.clone())),
                        (LlvmType::i64(), self.var(chunk[0])),
                        (LlvmType::i64(), self.var(chunk[1])),
                    ],
                    LlvmType::i64(),
                );
                // The literal was given its keys and values, and each map
                // counts its own references, so the previous map and the
                // pair are let go.
                for val in [LlvmOperand::Local(current), self.var(chunk[0]), self.var(chunk[1])] {
                    self.call_c(None, "flux_drop", vec![(LlvmType::i64(), val)], LlvmType::Void);
                }
                current = next;
            }
        }
        // Copy result to dst.
        self.emit(LlvmInstr::Binary {
            dst: self.var_local(dst),
            op: LlvmValueKind::Add,
            ty: LlvmType::i64(),
            lhs: LlvmOperand::Local(current),
            rhs: self.i64_const(0),
        });
    }

    fn emit_make_list(&mut self, dst: LirVar, elements: &[LirVar]) {
        if elements.is_empty() {
            self.emit(LlvmInstr::Binary {
                dst: self.var_local(dst),
                op: LlvmValueKind::Add,
                ty: LlvmType::i64(),
                lhs: self.i64_const(FLUX_EMPTY_LIST),
                rhs: self.i64_const(0),
            });
            self.note_static(dst, StaticWord::Imm(FLUX_EMPTY_LIST));
            return;
        }
        // Built right to left, so each cell's tail already exists. The cells
        // after the last element that is not a constant are static.
        let mut tail = self.i64_const(FLUX_EMPTY_LIST);
        let mut static_tail = Some(StaticWord::Imm(FLUX_EMPTY_LIST));
        for (i, elem) in elements.iter().enumerate().rev() {
            let cell = if i == 0 { self.var_local(dst) } else { self.tmp() };
            let words = static_tail.and_then(|tail| Some(vec![self.static_word(*elem)?, tail]));
            if let Some(words) = words {
                let gid = self.statics.ctor(CONS_TAG, words);
                self.emit_static_ref_into(cell.clone(), gid.clone());
                static_tail = Some(StaticWord::Object(gid));
            } else {
                let fields = [self.var(*elem), tail];
                self.emit_adt_object(cell.clone(), CONS_TAG, &fields, 0);
                static_tail = None;
            }
            tail = LlvmOperand::Local(cell);
        }
        if let Some(word) = static_tail {
            self.note_static(dst, word);
        }
    }

    fn emit_make_ctor(&mut self, dst: LirVar, ctor_tag: i32, fields: &[LirVar], raw: u8) {
        debug_assert!(fields.len() <= MAX_SCANNED_FIELDS, "E087 missed a constructor");
        let first_raw = fields.len().saturating_sub(usize::from(raw));
        let words: Option<Vec<StaticWord>> = fields
            .iter()
            .enumerate()
            .map(|(i, field)| {
                if i < first_raw { self.static_word(*field) } else { self.static_raw_word(*field) }
            })
            .collect();
        if let Some(words) = words {
            let gid = self.statics.ctor(ctor_tag, words);
            self.emit_static_ref(dst, gid);
            return;
        }
        // Some, Left, Right and Cons share the user constructors' layout.
        let fields: Vec<LlvmOperand> = fields.iter().map(|field| self.var(*field)).collect();
        self.emit_adt_object(self.var_local(dst), ctor_tag, &fields, raw);
    }

    /// What the uniform `var` holds when it is the same constant on every
    /// run.
    fn static_word(&self, var: LirVar) -> Option<StaticWord> {
        self.static_words.get(&var).filter(|word| !matches!(word, StaticWord::Raw(_))).cloned()
    }

    /// The same for the raw Float `var`.
    fn static_raw_word(&self, var: LirVar) -> Option<StaticWord> {
        self.static_words.get(&var).filter(|word| matches!(word, StaticWord::Raw(_))).cloned()
    }

    fn note_static(&mut self, var: LirVar, word: StaticWord) {
        self.static_words.insert(var, word);
    }

    /// Builds `{i32 tag, u16 count, u16 raw, fields}` in a new block,
    /// storing each field into the block itself. A field array handed to a
    /// helper stayed on the stack after optimization, with a copy, whenever
    /// the constructor was not in the function's first block. The header
    /// scans all but the last `raw` fields, which are raw Floats.
    fn emit_adt_object(&mut self, dst: LlvmLocal, ctor_tag: i32, fields: &[LlvmOperand], raw: u8) {
        let scan = fields.len().saturating_sub(usize::from(raw));
        let mem = self.emit_filled_block(fields.len(), scan, crate::llvm::codegen::FLUX_OBJ_ADT);
        self.emit_store_at(LlvmType::i32(), self.i32_const(ctor_tag), &mem, 0);
        let count = super::lower::count_word(fields.len(), raw);
        self.emit_store_at(LlvmType::i32(), self.i32_const(count), &mem, 1);
        for (i, field) in fields.iter().enumerate() {
            self.emit_store_at(LlvmType::i64(), field.clone(), &mem, 1 + i as i32);
        }
        self.emit_tag_block(dst, mem);
    }

    /// Builds `{i8 0xF3, pad, i32 arity, fields}` the same way.
    fn emit_make_tuple(&mut self, dst: LirVar, elements: &[LirVar]) {
        // @KI-185: the clause table of a handler of several operations is a
        // tuple of operation tags and clauses; when no clause captures
        // anything it is static, so the default handlers around `main` don't
        // allocate one each.
        let words: Option<Vec<StaticWord>> = if elements.len() <= MAX_SCANNED_FIELDS {
            elements.iter().map(|element| self.static_word(*element)).collect()
        } else {
            None
        };
        if let Some(words) = words {
            let gid = self.statics.tuple(words);
            self.emit_static_ref(dst, gid);
            return;
        }
        let obj_tag = crate::llvm::codegen::FLUX_OBJ_TUPLE;
        let mem = self.emit_filled_block(elements.len(), elements.len(), obj_tag);
        self.emit_store_at(
            LlvmType::i8(),
            LlvmOperand::Const(LlvmConst::Int { bits: 8, value: obj_tag as i128 }),
            &mem,
            0,
        );
        self.emit_store_at(LlvmType::i32(), self.i32_const(elements.len() as i32), &mem, 1);
        for (i, elem) in elements.iter().enumerate() {
            self.emit_store_at(LlvmType::i64(), self.var(*elem), &mem, 1 + i as i32);
        }
        self.emit_tag_block(self.var_local(dst), mem);
    }

    /// A block with an 8-byte object header and `fields` words after it,
    /// the first `scan` of them counted; none is zeroed: the caller stores
    /// every one.
    fn emit_filled_block(&mut self, fields: usize, scan: usize, obj_tag: i32) -> LlvmLocal {
        let mem = self.tmp();
        self.call_fastcc(
            Some(mem.clone()),
            "flux_bump_alloc_filled",
            vec![
                (LlvmType::i32(), self.i32_const(8 + 8 * fields as i32)),
                (LlvmType::i32(), self.i32_const(scan as i32)),
                (LlvmType::i32(), self.i32_const(obj_tag)),
            ],
            LlvmType::Ptr,
        );
        mem
    }

    /// Stores `value` at element `index` of `mem`, counted in `ty`s.
    fn emit_store_at(&mut self, ty: LlvmType, value: LlvmOperand, mem: &LlvmLocal, index: i32) {
        let align = match &ty {
            t if *t == LlvmType::i64() => 8,
            t if *t == LlvmType::i32() => 4,
            _ => 1,
        };
        let ptr = if index == 0 {
            mem.clone()
        } else {
            let gep = self.tmp();
            self.emit(LlvmInstr::GetElementPtr {
                dst: gep.clone(),
                inbounds: true,
                element_ty: ty.clone(),
                base: LlvmOperand::Local(mem.clone()),
                indices: vec![(LlvmType::i32(), self.i32_const(index))],
            });
            gep
        };
        self.emit(LlvmInstr::Store { ty, value, ptr: LlvmOperand::Local(ptr), align: Some(align) });
    }

    fn emit_tag_block(&mut self, dst: LlvmLocal, mem: LlvmLocal) {
        self.emit(LlvmInstr::Cast {
            dst,
            op: LlvmValueKind::PtrToInt,
            from_ty: LlvmType::Ptr,
            operand: LlvmOperand::Local(mem),
            to_ty: LlvmType::i64(),
        });
    }

    // ── Yield-check emission (Proposal 0162 Phase 3 slice 3a) ────────

    // Slice 3b moved live-at-cont computation into the `cont_split` pre-pass
    // (which populates `Call.yield_cont` with the capture set). The emitter
    // no longer needs per-call liveness — it reads the canonical set from
    // `yield_cont`. The `FunctionLiveness` / `liveness()` helpers remain on
    // the struct for potential use by later slices (e.g. debug dumps or IR
    // validation passes), but are no longer exercised in the default path.

    /// After a `Call` has emitted its actual call instruction (result bound to
    /// `dst`), insert the yield-check shape:
    ///
    /// ```llvm
    ///   %y_nz = icmp eq i64 (or %dst, 16), 26 ; either sentinel (KI-258)
    ///   br i1 %y_nz, label %yield.N, label %yield.cont.N
    /// yield.N:
    ///   ; when Call.yield_cont is Some (slice 3b-ii):
    ///   %captures = alloca [M x i64]
    ///   ; store each capture into the array...
    ///   %closure = call @flux_make_closure(ptr @<synth>$dc, i32 1, ptr %captures, i32 M, null, 0)
    ///   ; release the captures the frame owned
    ///   %sentinel = call @flux_yield_extend(i64 %closure)
    ///   ret i64 %sentinel
    /// yield.cont.N:
    ///   br label %<cont>
    /// ```
    ///
    /// When `yield_cont` is `None` the yield block falls back to the slice-3a
    /// stub (`ret i64 FLUX_YIELD_SENTINEL`), which silently drops the
    /// continuation. The pre-pass runs whenever `FLUX_YIELD_CHECKS=1`, so in
    /// that configuration `yield_cont` is populated for every normal Call.
    /// `sentinel_result`: the call's result, when the callee gives back
    /// `FLUX_YIELD_SENTINEL` exactly when it yields, so the check compares it
    /// instead of calling `flux_is_yielding`. Every call but an async
    /// primop's passes it (@KI-259).
    fn emit_yield_check_after_call(
        &mut self,
        cont: BlockId,
        yield_cont: Option<&YieldCont>,
        sentinel_result: Option<LlvmOperand>,
    ) -> LlvmTerminator {
        // Label ids unique per call site.
        let slot = self.next_tmp;
        self.next_tmp += 1;
        let yield_label = LabelId(format!("yield.{slot}"));
        let cont_label = LabelId(format!("yield.cont.{slot}"));

        let y_nz = self.tmp();
        if let Some(result) = sentinel_result.clone() {
            // @KI-258: FLUX_YIELD_SENTINEL and FLUX_YIELD_FINAL differ in
            // one bit, so one test takes either:
            // %y_nz = icmp eq i64 (or i64 %result, 16), FLUX_YIELD_FINAL
            let merged = self.tmp();
            self.emit(LlvmInstr::Binary {
                dst: merged.clone(),
                op: LlvmValueKind::Or,
                ty: LlvmType::i64(),
                lhs: result,
                rhs: self.i64_const(FLUX_YIELD_FINAL ^ FLUX_YIELD_SENTINEL),
            });
            self.emit(LlvmInstr::Icmp {
                dst: y_nz.clone(),
                op: LlvmCmpOp::Eq,
                ty: LlvmType::i64(),
                lhs: LlvmOperand::Local(merged),
                rhs: self.i64_const(FLUX_YIELD_FINAL),
            });
        } else {
            self.needed_decls.insert("flux_is_yielding".to_string());

            // %y = call i32 @flux_is_yielding()
            let y = self.tmp();
            self.emit(LlvmInstr::Call {
                dst: Some(y.clone()),
                tail: false,
                call_conv: Some(CallConv::Ccc),
                ret_ty: LlvmType::i32(),
                callee: LlvmOperand::Global(GlobalId("flux_is_yielding".to_string())),
                args: Vec::new(),
                attrs: Vec::new(),
            });

            // %y_nz = icmp ne i32 %y, 0
            self.emit(LlvmInstr::Icmp {
                dst: y_nz.clone(),
                op: LlvmCmpOp::Ne,
                ty: LlvmType::i32(),
                lhs: LlvmOperand::Local(y),
                rhs: LlvmOperand::Const(LlvmConst::Int { bits: 32, value: 0 }),
            });
        }

        // The yield block: build continuation closure + flux_yield_extend.
        let yield_block_instrs = self.build_yield_block_instrs(yield_cont, sentinel_result);
        self.extra_blocks.push(LlvmBlock {
            label: yield_label.clone(),
            instrs: yield_block_instrs.0,
            term: yield_block_instrs.1,
        });

        // The cont-path block: forward to the actual `cont` in a new block so
        // the cond-br has a clean target (and phi nodes in `cont` will see a
        // single predecessor label rather than the original call block's).
        self.extra_blocks.push(LlvmBlock {
            label: cont_label.clone(),
            instrs: Vec::new(),
            term: LlvmTerminator::Br { target: self.label(cont) },
        });

        LlvmTerminator::CondBr {
            cond_ty: LlvmType::i1(),
            cond: LlvmOperand::Local(y_nz),
            then_label: yield_label,
            else_label: cont_label,
        }
    }

    /// Emit the body of the yield-path block.
    ///
    /// - `Some((func_id, captures))`: allocate a captures array, store each
    ///   live var into it, build a closure over the synthesized continuation
    ///   function, call `flux_yield_extend`, return the sentinel. A final
    ///   yield (`FLUX_YIELD_FINAL`) branches to a block that only releases
    ///   the captures the frame owned (KI-258).
    /// - `None`: emit the slice-3a stub — just return the sentinel. This path
    ///   is only reached if the pre-pass didn't synthesize a continuation
    ///   (e.g. the cont subgraph was trivially empty).
    fn build_yield_block_instrs(
        &mut self,
        yield_cont: Option<&YieldCont>,
        sentinel_result: Option<LlvmOperand>,
    ) -> (Vec<LlvmInstr>, LlvmTerminator) {
        let Some(YieldCont { func: func_id, captures, moved, boxed }) = yield_cont else {
            // The sentinel the call gave back, final or not, goes on as it is.
            let value = sentinel_result.unwrap_or(LlvmOperand::Const(LlvmConst::Int {
                bits: 64,
                value: FLUX_YIELD_SENTINEL as i128,
            }));
            return (Vec::new(), LlvmTerminator::Ret { ty: LlvmType::i64(), value });
        };

        let func_id = *func_id;
        let target = self
            .program
            .func_by_id(func_id)
            .expect("yield_cont references unknown synthesized LirFuncId");
        let sanitized_target = sanitize_llvm_symbol_fragment(&target.qualified_name);
        // The synthesized function's user-visible arity is its own params
        // (`[dst]`, so 1). Captures are separate.
        let user_arity = target.params.len() as i32;

        // Select the correct ccc-convention entry point to pack into the
        // closure. `flux_make_closure`'s fn_ptr must be a ccc function
        // `(i64 closure, ptr args_ptr, i32 nargs) -> i64` since the closure
        // is later dispatched through `flux_call_closure_c`. Two cases:
        //
        //  - Synthesized fn has captures (`capture_vars` non-empty): the
        //    `else` branch of emit_function emits a ccc-entry with that same
        //    name (flux_{name}), which unpacks both captures from the
        //    closure payload and args from args_ptr.
        //
        //  - Synthesized fn has NO captures (live_in(cont) = {dst} only):
        //    the `else if capture_vars.is_empty()` branch emits a fastcc
        //    direct function. We can't point the closure at it — instead we
        //    use the auto-generated `.closure_entry` wrapper, which is ccc
        //    and unpacks args only. Register it so `emit_closure_wrapper`
        //    produces the wrapper.
        let fn_ptr_name = if target.capture_vars.is_empty() {
            self.closure_wrappers_needed.insert(func_id);
            format!("flux_{sanitized_target}.closure_entry")
        } else {
            format!("flux_{sanitized_target}")
        };

        // Build the closure. For non-empty captures, allocate an i64 array
        // on the stack, store each capture, and pass the array pointer to
        // flux_make_closure. For empty captures, pass a null pointer.
        let mut instrs: Vec<LlvmInstr> = Vec::new();
        let mut boxes: Vec<LlvmOperand> = Vec::new();
        let (cap_ptr, cap_count) = if captures.is_empty() {
            (LlvmOperand::Const(LlvmConst::Null), 0i32)
        } else {
            let cap_arr = self.tmp();
            instrs.push(LlvmInstr::Alloca {
                dst: cap_arr.clone(),
                ty: LlvmType::Array {
                    len: captures.len() as u64,
                    element: Box::new(LlvmType::i64()),
                },
                count: None,
                align: Some(8),
            });
            for (i, cap) in captures.iter().enumerate() {
                let gep = self.tmp();
                instrs.push(LlvmInstr::GetElementPtr {
                    dst: gep.clone(),
                    inbounds: true,
                    element_ty: LlvmType::i64(),
                    base: LlvmOperand::Local(cap_arr.clone()),
                    indices: vec![(LlvmType::i32(), self.i32_const(i as i32))],
                });
                // A raw word goes into the closure as its box, which the
                // continuation unboxes at its entry. A raw Float (proposal
                // 0210) gets a heap box: a yield is rare enough for the
                // runtime's call.
                let value = match boxed.iter().find(|(boxed, _)| boxed == cap) {
                    // @KI-039: a box of its own when it does not fit inline.
                    Some((_, crate::core::RawKind::Int)) => {
                        let box_word = self.tmp();
                        instrs.push(LlvmInstr::Call {
                            dst: Some(box_word.clone()),
                            tail: false,
                            call_conv: Some(CallConv::Fastcc),
                            ret_ty: LlvmType::i64(),
                            callee: LlvmOperand::Global(GlobalId("flux_box_int".into())),
                            args: vec![(LlvmType::i64(), self.var(*cap))],
                            attrs: Vec::new(),
                        });
                        boxes.push(LlvmOperand::Local(box_word.clone()));
                        LlvmOperand::Local(box_word)
                    }
                    Some((_, crate::core::RawKind::Float)) => {
                        let dbl = self.tmp();
                        instrs.push(LlvmInstr::Cast {
                            dst: dbl.clone(),
                            op: LlvmValueKind::Bitcast,
                            from_ty: LlvmType::i64(),
                            operand: self.var(*cap),
                            to_ty: LlvmType::Double,
                        });
                        let box_word = self.tmp();
                        self.needed_decls.insert("flux_box_float_rt".to_string());
                        instrs.push(LlvmInstr::Call {
                            dst: Some(box_word.clone()),
                            tail: false,
                            call_conv: Some(CallConv::Ccc),
                            ret_ty: LlvmType::i64(),
                            callee: LlvmOperand::Global(GlobalId("flux_box_float_rt".into())),
                            args: vec![(LlvmType::Double, LlvmOperand::Local(dbl))],
                            attrs: Vec::new(),
                        });
                        boxes.push(LlvmOperand::Local(box_word.clone()));
                        LlvmOperand::Local(box_word)
                    }
                    None => self.var(*cap),
                };
                instrs.push(LlvmInstr::Store {
                    ty: LlvmType::i64(),
                    value,
                    ptr: LlvmOperand::Local(gep),
                    align: Some(8),
                });
            }
            (LlvmOperand::Local(cap_arr), captures.len() as i32)
        };

        // %closure = flux_make_closure(fn_ptr, arity, captures_ptr,
        //                              cap_count, null, 0)
        let closure = self.tmp();
        instrs.push(LlvmInstr::Call {
            dst: Some(closure.clone()),
            tail: false,
            call_conv: Some(CallConv::Fastcc),
            ret_ty: LlvmType::i64(),
            callee: LlvmOperand::Global(GlobalId("flux_make_closure".to_string())),
            args: vec![
                (LlvmType::Ptr, LlvmOperand::Global(GlobalId(fn_ptr_name))),
                (LlvmType::i32(), self.i32_const(user_arity)),
                (LlvmType::Ptr, cap_ptr),
                (LlvmType::i32(), self.i32_const(cap_count)),
                (LlvmType::Ptr, LlvmOperand::Const(LlvmConst::Null)),
                (LlvmType::i32(), self.i32_const(0)),
            ],
            attrs: Vec::new(),
        });

        // The closure holds its own reference to each capture now: the frame
        // lets go of its own, which the continuation copies on each resume.
        let drop_of = |value| LlvmInstr::Call {
            dst: None,
            tail: false,
            call_conv: Some(CallConv::Ccc),
            ret_ty: LlvmType::Void,
            callee: LlvmOperand::Global(GlobalId("flux_drop".to_string())),
            args: vec![(LlvmType::i64(), value)],
            attrs: Vec::new(),
        };
        let drops: Vec<LlvmInstr> = moved.iter().map(|var| drop_of(self.var(*var))).collect();
        if !drops.is_empty() {
            self.needed_decls.insert("flux_drop".to_string());
        }
        instrs.extend(drops.iter().cloned());
        // A raw word's box was made for the closure alone, which retained it.
        // A final yield builds no closure, so its frame has no box to drop.
        // Dropped in place, since an Int's is most often inline.
        instrs.extend(boxes.into_iter().map(|value| LlvmInstr::Call {
            dst: None,
            tail: false,
            call_conv: Some(CallConv::Fastcc),
            ret_ty: LlvmType::Void,
            callee: LlvmOperand::Global(GlobalId("flux_drop_inline".to_string())),
            args: vec![(LlvmType::i64(), value)],
            attrs: Vec::new(),
        }));

        // %sentinel = call i64 @flux_yield_extend(i64 %closure)
        self.needed_decls.insert("flux_yield_extend".to_string());
        let sentinel = self.tmp();
        instrs.push(LlvmInstr::Call {
            dst: Some(sentinel.clone()),
            tail: false,
            call_conv: Some(CallConv::Ccc),
            ret_ty: LlvmType::i64(),
            callee: LlvmOperand::Global(GlobalId("flux_yield_extend".to_string())),
            args: vec![(LlvmType::i64(), LlvmOperand::Local(closure))],
            attrs: Vec::new(),
        });
        let capture_term =
            LlvmTerminator::Ret { ty: LlvmType::i64(), value: LlvmOperand::Local(sentinel) };

        // @KI-258: a final yield comes back as FLUX_YIELD_FINAL. Nothing will
        // run this frame again, so it lets go of what it owns and passes the
        // yield on, with no closure built. A `-g` build captures every frame
        // (`keep_frames`).
        let Some(result) = sentinel_result.filter(|_| !self.keep_frames) else {
            return (instrs, capture_term);
        };
        let slot = self.next_tmp;
        self.next_tmp += 1;
        let final_label = LabelId(format!("yield.final.{slot}"));
        let capture_label = LabelId(format!("yield.capture.{slot}"));
        self.extra_blocks.push(LlvmBlock {
            label: capture_label.clone(),
            instrs,
            term: capture_term,
        });
        self.extra_blocks.push(LlvmBlock {
            label: final_label.clone(),
            instrs: drops,
            term: LlvmTerminator::Ret {
                ty: LlvmType::i64(),
                value: self.i64_const(FLUX_YIELD_FINAL),
            },
        });
        let is_final = self.tmp();
        (
            vec![LlvmInstr::Icmp {
                dst: is_final.clone(),
                op: LlvmCmpOp::Eq,
                ty: LlvmType::i64(),
                lhs: result,
                rhs: self.i64_const(FLUX_YIELD_FINAL),
            }],
            LlvmTerminator::CondBr {
                cond_ty: LlvmType::i1(),
                cond: LlvmOperand::Local(is_final),
                then_label: final_label,
                else_label: capture_label,
            },
        )
    }

    // ── Terminator emission ─────────────────────────────────────────

    fn emit_terminator(&mut self, term: &LirTerminator) -> LlvmTerminator {
        match term {
            LirTerminator::Return(val) => {
                if self.func.raw_result == Some(crate::core::RawKind::Float) {
                    let value = self.as_double(*val);
                    return LlvmTerminator::Ret { ty: LlvmType::Double, value };
                }
                LlvmTerminator::Ret { ty: LlvmType::i64(), value: self.var(*val) }
            }

            LirTerminator::Jump(target) => LlvmTerminator::Br { target: self.label(*target) },

            LirTerminator::Branch { cond, then_block, else_block } => {
                let cond_i1 = self.tmp();
                self.emit(LlvmInstr::Cast {
                    dst: cond_i1.clone(),
                    op: LlvmValueKind::Trunc,
                    from_ty: LlvmType::i64(),
                    operand: self.var(*cond),
                    to_ty: LlvmType::i1(),
                });
                LlvmTerminator::CondBr {
                    cond_ty: LlvmType::i1(),
                    cond: LlvmOperand::Local(cond_i1),
                    then_label: self.label(*then_block),
                    else_label: self.label(*else_block),
                }
            }

            LirTerminator::Switch { scrutinee, cases, default } => LlvmTerminator::Switch {
                ty: LlvmType::i64(),
                scrutinee: self.var(*scrutinee),
                default: self.label(*default),
                cases: cases
                    .iter()
                    .map(|(val, target)| {
                        (LlvmConst::Int { bits: 64, value: *val as i128 }, self.label(*target))
                    })
                    .collect(),
            },

            LirTerminator::Call {
                dst,
                func,
                args,
                cont,
                kind,
                suppress_yield_check,
                yield_cont,
                held,
            } => {
                let mut sentinel_result = None;
                let mut result_cast = false;
                match kind {
                    CallKind::Direct { func_id } => {
                        // Direct call: call @flux_<name>(i64 %a0, i64 %a1, ...)
                        let target = self
                            .program
                            .func_by_id(*func_id)
                            .expect("Direct call references unknown LirFuncId");
                        let sanitized_target =
                            sanitize_llvm_symbol_fragment(&target.qualified_name);
                        let target_name = format!("flux_{sanitized_target}");
                        let call_args = self.direct_call_args(target, args);
                        let ret = result_llvm_type(target);
                        if ret == LlvmType::i64() {
                            self.call_fastcc(
                                Some(self.var_local(*dst)),
                                &target_name,
                                call_args,
                                ret,
                            );
                        } else {
                            // A raw Float result (proposal 0210) comes back a
                            // double, made the raw word after the call.
                            let local = self.var_local(*dst);
                            let returned = float_param_local(&local);
                            self.call_fastcc(Some(returned.clone()), &target_name, call_args, ret);
                            self.emit(LlvmInstr::Cast {
                                dst: local,
                                op: LlvmValueKind::Bitcast,
                                from_ty: LlvmType::Double,
                                operand: LlvmOperand::Local(returned),
                                to_ty: LlvmType::i64(),
                            });
                            result_cast = true;
                        }
                    }
                    CallKind::DirectClosure { func_id, captures } => {
                        let target = self
                            .program
                            .func_by_id(*func_id)
                            .expect("Direct closure call references unknown LirFuncId");
                        let sanitized_target =
                            sanitize_llvm_symbol_fragment(&target.qualified_name);
                        let target_name = format!("flux_{sanitized_target}$dc");
                        let call_args: Vec<(LlvmType, LlvmOperand)> = captures
                            .iter()
                            .chain(args.iter())
                            .map(|a| (LlvmType::i64(), self.var(*a)))
                            .collect();
                        self.call_fastcc(
                            Some(self.var_local(*dst)),
                            &target_name,
                            call_args,
                            LlvmType::i64(),
                        );
                    }
                    CallKind::DirectExtern { symbol } => {
                        let call_args: Vec<(LlvmType, LlvmOperand)> =
                            args.iter().map(|a| (LlvmType::i64(), self.var(*a))).collect();
                        self.call_extern_fastcc_user(
                            Some(self.var_local(*dst)),
                            symbol,
                            call_args,
                            LlvmType::i64(),
                        );
                    }
                    CallKind::Indirect { .. } => {
                        // User-visible indirect calls must validate target kind and exact arity.
                        // @KI-262: in place, and then straight to the closure's entry.
                        let llvm_args = self.build_call_args(args);
                        self.call_fastcc(
                            Some(self.var_local(*dst)),
                            "flux_call_closure_inline",
                            vec![
                                (LlvmType::i64(), self.var(*func)),
                                (LlvmType::Ptr, LlvmOperand::Local(llvm_args.0)),
                                (LlvmType::i32(), self.i32_const(args.len() as i32)),
                            ],
                            LlvmType::i64(),
                        );
                    }
                    CallKind::YieldTo => {
                        // Proposal 0162 Phase 3 slice 5-tr-fix: the PrimCall
                        // that performs or suspends is already the last
                        // instruction of this block, and `func` is its
                        // result. @KI-244: a perform whose clause runs in
                        // place gives back the clause's value, which is the
                        // perform's; otherwise it yields, and the check below
                        // takes the yield path. `flux_perform` gives back the
                        // sentinel exactly when it yields, which a call to
                        // `flux_is_yielding` after every perform cost more
                        // than the perform itself saved; the async primops
                        // may yield without giving it back.
                        let performed = self.var(*func);
                        if matches!(
                            self.current_instrs.last(),
                            Some(LlvmInstr::Call {
                                dst: Some(called),
                                callee: LlvmOperand::Global(GlobalId(name)),
                                ..
                            }) if name == "flux_perform"
                                && performed == LlvmOperand::Local(called.clone())
                        ) {
                            sentinel_result = Some(performed);
                        }
                        self.emit(LlvmInstr::Binary {
                            dst: self.var_local(*dst),
                            op: LlvmValueKind::Add,
                            ty: LlvmType::i64(),
                            lhs: self.var(*func),
                            rhs: self.i64_const(0),
                        });
                    }
                    CallKind::Prompt => {
                        // @KI-238: the `flux_yield_prompt` call is the last
                        // instruction of this block and `func` its result,
                        // which is the sentinel exactly when the prompt
                        // passed a yield on.
                        sentinel_result = Some(self.var(*func));
                        self.emit(LlvmInstr::Binary {
                            dst: self.var_local(*dst),
                            op: LlvmValueKind::Add,
                            ty: LlvmType::i64(),
                            lhs: self.var(*func),
                            rhs: self.i64_const(0),
                        });
                    }
                }
                // A frame that holds references across the call releases
                // them if the call unwinds: `emit_function` makes the call an
                // `invoke` whose landing pad does (KI-126). So do the scopes
                // around it, whose ends the unwind skips (KI-133).
                // A prompt's call comes before the copy of its result.
                // So does a raw Float result's bitcast.
                let call_at = match kind {
                    CallKind::Prompt => self.current_instrs.len().checked_sub(2),
                    _ if result_cast => self.current_instrs.len().checked_sub(2),
                    _ => self.current_instrs.len().checked_sub(1),
                };
                if let Some(held) = held
                    && !(held.owned.is_empty() && held.scoped.is_empty())
                    && UNWIND_CLEANUP
                    && !matches!(kind, CallKind::YieldTo)
                    && let Some(at) = call_at
                    && matches!(self.current_instrs.get(at), Some(LlvmInstr::Call { .. }))
                {
                    let released = held.owned.iter().chain(&held.scoped).copied().collect();
                    self.invoke_at = Some((at, released));
                }
                if matches!(kind, CallKind::YieldTo) {
                    // @KI-244: a perform may give back a value now, so it
                    // checks for a yield as a call does, even with yield
                    // checks off: a parameterized effect's perform takes this
                    // path regardless.
                    self.emit_yield_check_after_call(*cont, yield_cont.as_ref(), sentinel_result)
                } else if matches!(kind, CallKind::Prompt) {
                    // @KI-238: only a prompt with a continuation checks; one
                    // whose continuation returns its result hands the
                    // sentinel back as it is.
                    if !suppress_yield_check && yield_cont.is_some() {
                        self.emit_yield_check_after_call(
                            *cont,
                            yield_cont.as_ref(),
                            sentinel_result,
                        )
                    } else {
                        LlvmTerminator::Br { target: self.label(*cont) }
                    }
                } else if self.emit_yield_checks && !suppress_yield_check && yield_cont.is_some() {
                    // Slice 3b-ii: test for a yield and cond-br. On the
                    // yield path, build a closure over the synthesized
                    // continuation function (populated in Call.yield_cont by
                    // the `cont_split` pre-pass) and hand it to
                    // `flux_yield_extend`. Calls without a populated
                    // continuation are known non-suspending call sites after
                    // cont_split filtering, so they must not observe a stale
                    // yielding flag and return a bare sentinel.
                    // @KI-259: a Flux function, and `flux_call_closure_inline`,
                    // gives back the sentinel exactly when it yields, and no
                    // value is 10, so the test compares the call's result
                    // instead of calling `flux_is_yielding`.
                    let result = self.var(*dst);
                    self.emit_yield_check_after_call(*cont, yield_cont.as_ref(), Some(result))
                } else {
                    // Default output (yield checks disabled): branch straight
                    // to `cont`. Byte-identical to pre-slice-3a IR.
                    LlvmTerminator::Br { target: self.label(*cont) }
                }
            }

            LirTerminator::TailCall { func, args, kind } => {
                let result = self.tmp();
                match kind {
                    CallKind::Direct { func_id } => {
                        let target = self
                            .program
                            .func_by_id(*func_id)
                            .expect("Direct tail call references unknown LirFuncId");
                        let sanitized_target =
                            sanitize_llvm_symbol_fragment(&target.qualified_name);
                        let target_name = format!("flux_{sanitized_target}");
                        let call_args = self.direct_call_args(target, args);
                        if !is_fastcc_prelude_helper(&target_name) {
                            self.needed_user_fastcc_decls
                                .insert((target_name.clone(), call_args.len()));
                        }
                        // The verifier keeps a tail call's result rep the
                        // caller's, so a raw Float worker returns its
                        // callee's double as it is (proposal 0210).
                        let ret = result_llvm_type(target);
                        if ret != LlvmType::i64() {
                            self.emit(LlvmInstr::Call {
                                dst: Some(result.clone()),
                                tail: true,
                                call_conv: Some(CallConv::Fastcc),
                                ret_ty: ret.clone(),
                                callee: LlvmOperand::Global(GlobalId(target_name)),
                                args: call_args,
                                attrs: Vec::new(),
                            });
                            return LlvmTerminator::Ret {
                                ty: ret,
                                value: LlvmOperand::Local(result),
                            };
                        }
                        self.emit(LlvmInstr::Call {
                            dst: Some(result.clone()),
                            tail: true,
                            call_conv: Some(CallConv::Fastcc),
                            ret_ty: LlvmType::i64(),
                            callee: LlvmOperand::Global(GlobalId(target_name)),
                            args: call_args,
                            attrs: Vec::new(),
                        });
                    }
                    CallKind::DirectClosure { func_id, captures } => {
                        let target = self
                            .program
                            .func_by_id(*func_id)
                            .expect("Direct closure tail call references unknown LirFuncId");
                        let sanitized_target =
                            sanitize_llvm_symbol_fragment(&target.qualified_name);
                        let target_name = format!("flux_{sanitized_target}$dc");
                        let call_args: Vec<(LlvmType, LlvmOperand)> = captures
                            .iter()
                            .chain(args.iter())
                            .map(|a| (LlvmType::i64(), self.var(*a)))
                            .collect();
                        self.emit(LlvmInstr::Call {
                            dst: Some(result.clone()),
                            tail: true,
                            call_conv: Some(CallConv::Fastcc),
                            ret_ty: LlvmType::i64(),
                            callee: LlvmOperand::Global(GlobalId(target_name)),
                            args: call_args,
                            attrs: Vec::new(),
                        });
                    }
                    CallKind::DirectExtern { symbol } => {
                        let call_args: Vec<(LlvmType, LlvmOperand)> =
                            args.iter().map(|a| (LlvmType::i64(), self.var(*a))).collect();
                        self.needed_user_fastcc_decls.insert((symbol.clone(), call_args.len()));
                        self.emit(LlvmInstr::Call {
                            dst: Some(result.clone()),
                            tail: true,
                            call_conv: Some(CallConv::Fastcc),
                            ret_ty: LlvmType::i64(),
                            callee: LlvmOperand::Global(GlobalId(symbol.clone())),
                            args: call_args,
                            attrs: Vec::new(),
                        });
                    }
                    CallKind::Indirect { .. } => {
                        // User-visible indirect calls must validate target kind and exact arity.
                        // @KI-262: in place, and then straight to the closure's entry.
                        let llvm_args = self.build_call_args(args);
                        self.call_fastcc(
                            Some(result.clone()),
                            "flux_call_closure_inline",
                            vec![
                                (LlvmType::i64(), self.var(*func)),
                                (LlvmType::Ptr, LlvmOperand::Local(llvm_args.0)),
                                (LlvmType::i32(), self.i32_const(args.len() as i32)),
                            ],
                            LlvmType::i64(),
                        );
                    }
                    CallKind::YieldTo | CallKind::Prompt => {
                        unreachable!("CallKind::YieldTo only appears on non-tail Call terminators")
                    }
                }
                LlvmTerminator::Ret { ty: LlvmType::i64(), value: LlvmOperand::Local(result) }
            }

            LirTerminator::MatchCtor { scrutinee, arms, default } => {
                self.emit_match_ctor(*scrutinee, arms, *default)
            }

            LirTerminator::Unreachable => LlvmTerminator::Unreachable,
        }
    }

    fn build_call_args(&mut self, args: &[LirVar]) -> (LlvmLocal, usize) {
        let arr = self.tmp();
        if args.is_empty() {
            self.emit(LlvmInstr::Alloca {
                dst: arr.clone(),
                ty: LlvmType::i64(),
                count: None,
                align: Some(8),
            });
        } else {
            self.emit(LlvmInstr::Alloca {
                dst: arr.clone(),
                ty: LlvmType::Array { len: args.len() as u64, element: Box::new(LlvmType::i64()) },
                count: None,
                align: Some(8),
            });
            for (i, arg) in args.iter().enumerate() {
                let gep = self.tmp();
                self.emit(LlvmInstr::GetElementPtr {
                    dst: gep.clone(),
                    inbounds: true,
                    element_ty: LlvmType::i64(),
                    base: LlvmOperand::Local(arr.clone()),
                    indices: vec![(LlvmType::i32(), self.i32_const(i as i32))],
                });
                self.emit(LlvmInstr::Store {
                    ty: LlvmType::i64(),
                    value: self.var(*arg),
                    ptr: LlvmOperand::Local(gep),
                    align: Some(8),
                });
            }
        }
        (arr, args.len())
    }

    fn emit_match_ctor(
        &mut self,
        scrutinee: LirVar,
        arms: &[CtorArm],
        default: BlockId,
    ) -> LlvmTerminator {
        let mut none_arm: Option<&CtorArm> = None;
        let mut empty_list_arm: Option<&CtorArm> = None;
        let mut boxed_arms: Vec<&CtorArm> = Vec::new();

        for arm in arms {
            match &arm.tag {
                CtorTag::None => none_arm = Some(arm),
                CtorTag::EmptyList => empty_list_arm = Some(arm),
                _ => boxed_arms.push(arm),
            }
        }

        // With pointer tagging, sentinels are small even integers:
        //   None=0, false=2, true=4, EmptyList=6, Uninit=8, Yield=10, Unit=12
        // Pointers are even values >= 16.
        // We switch directly on the i64 value for sentinel arms,
        // then fall through to boxed dispatch for heap pointers.

        let mut switch_cases: Vec<(LlvmConst, LabelId)> = Vec::new();

        // For None/EmptyList: compare against sentinel values directly.
        if let Some(arm) = none_arm {
            switch_cases.push((
                LlvmConst::Int { bits: 64, value: FLUX_NONE as i128 },
                self.label(arm.target),
            ));
        }
        if let Some(arm) = empty_list_arm {
            switch_cases.push((
                LlvmConst::Int { bits: 64, value: FLUX_EMPTY_LIST as i128 },
                self.label(arm.target),
            ));
        }

        if boxed_arms.is_empty() {
            // Only sentinel arms — switch directly on the scrutinee value.
            return LlvmTerminator::Switch {
                ty: LlvmType::i64(),
                scrutinee: self.var(scrutinee),
                default: self.label(default),
                cases: switch_cases,
            };
        }

        // Separate tuple arms from ADT arms — they use different memory layouts.
        let mut tuple_arm: Option<&CtorArm> = None;
        let mut adt_arms: Vec<&CtorArm> = Vec::new();
        for arm in &boxed_arms {
            if matches!(&arm.tag, CtorTag::Tuple) {
                tuple_arm = Some(arm);
            } else {
                adt_arms.push(arm);
            }
        }

        // ADT tag extraction is deferred to the adt_dispatch block
        // (only reached when we've confirmed the value is a heap pointer).
        let adt_tag = self.tmp();

        // Boxed dispatch block label.
        let boxed_label = LabelId(format!("match.boxed.{}", self.next_tmp));
        self.next_tmp += 1;

        // Helper: emit an extraction block for field binders.
        // Inline field access (Phase 4, Proposal 0140): inttoptr → GEP payload → GEP index → load.
        let emit_extract_block = |this: &mut Self, arm: &CtorArm, is_tuple: bool| -> LabelId {
            if arm.field_binders.is_empty() {
                return this.label(arm.target);
            }
            let extract_label =
                LabelId(format!("match.extract.{}.{}", arm.target.0, this.next_tmp));
            this.next_tmp += 1;

            let mut extract_instrs = Vec::new();

            // Convert scrutinee i64 to ptr once per extraction block.
            let base_ptr = LlvmLocal(format!("ext.ptr.{}", arm.target.0));
            extract_instrs.push(LlvmInstr::Cast {
                dst: base_ptr.clone(),
                op: LlvmValueKind::IntToPtr,
                from_ty: LlvmType::i64(),
                operand: this.var(scrutinee),
                to_ty: LlvmType::Ptr,
            });

            // GEP to payload base once.
            let (struct_ty, payload_field) = if is_tuple {
                (LlvmType::Named("FluxTuple".into()), 5)
            } else {
                (LlvmType::Named("FluxAdt".into()), 2)
            };
            let payload_ptr = LlvmLocal(format!("ext.payload.{}", arm.target.0));
            extract_instrs.push(LlvmInstr::GetElementPtr {
                dst: payload_ptr.clone(),
                inbounds: true,
                element_ty: struct_ty,
                base: LlvmOperand::Local(base_ptr),
                indices: vec![
                    (LlvmType::i32(), LlvmOperand::Const(LlvmConst::Int { bits: 32, value: 0 })),
                    (
                        LlvmType::i32(),
                        LlvmOperand::Const(LlvmConst::Int { bits: 32, value: payload_field }),
                    ),
                    (LlvmType::i32(), LlvmOperand::Const(LlvmConst::Int { bits: 32, value: 0 })),
                ],
            });

            for (i, binder) in arm.field_binders.iter().enumerate() {
                // GEP to field[i].
                let field_ptr = LlvmLocal(format!("ext.{}.{}", arm.target.0, i));
                extract_instrs.push(LlvmInstr::GetElementPtr {
                    dst: field_ptr.clone(),
                    inbounds: true,
                    element_ty: LlvmType::i64(),
                    base: LlvmOperand::Local(payload_ptr.clone()),
                    indices: vec![(
                        LlvmType::i32(),
                        LlvmOperand::Const(LlvmConst::Int { bits: 32, value: i as i128 }),
                    )],
                });
                // No copy: a field is a view of the cell, and Aether's plan
                // copies it before any use that needs its own reference
                // (0189 F3-4).
                extract_instrs.push(LlvmInstr::Load {
                    dst: this.var_local(*binder),
                    ty: LlvmType::i64(),
                    ptr: LlvmOperand::Local(field_ptr),
                    align: Some(8),
                });
            }

            this.extra_blocks.push(LlvmBlock {
                label: extract_label.clone(),
                instrs: extract_instrs,
                term: LlvmTerminator::Br { target: this.label(arm.target) },
            });
            extract_label
        };

        // Build ADT dispatch cases.
        let mut adt_cases: Vec<(LlvmConst, LabelId)> = Vec::new();
        for arm in &adt_arms {
            let tag_val = match &arm.tag {
                CtorTag::Some => SOME_TAG,
                CtorTag::Left => LEFT_TAG,
                CtorTag::Right => RIGHT_TAG,
                CtorTag::Cons => CONS_TAG,
                CtorTag::Named(name) => {
                    self.program.constructor_tags.get(name.as_str()).copied().unwrap_or(5)
                }
                _ => continue,
            };
            let target = emit_extract_block(self, arm, false);
            adt_cases.push((LlvmConst::Int { bits: 32, value: tag_val as i128 }, target));
        }

        // The ADT dispatch block: extract ctor_tag THEN switch.
        // Inline ADT tag extraction (Phase 4, Proposal 0140):
        // inttoptr → GEP %FluxAdt field 0 → load i32
        let adt_dispatch_label = LabelId(format!("match.adt.{}", self.next_tmp));
        self.next_tmp += 1;
        let adt_ptr = LlvmLocal(format!("match.adtptr.{}", self.next_tmp));
        self.next_tmp += 1;
        let adt_tag_ptr = LlvmLocal(format!("match.adttagptr.{}", self.next_tmp));
        self.next_tmp += 1;
        let adt_tag_instrs = vec![
            LlvmInstr::Cast {
                dst: adt_ptr.clone(),
                op: LlvmValueKind::IntToPtr,
                from_ty: LlvmType::i64(),
                operand: self.var(scrutinee),
                to_ty: LlvmType::Ptr,
            },
            LlvmInstr::GetElementPtr {
                dst: adt_tag_ptr.clone(),
                inbounds: true,
                element_ty: LlvmType::Named("FluxAdt".into()),
                base: LlvmOperand::Local(adt_ptr),
                indices: vec![
                    (LlvmType::i32(), LlvmOperand::Const(LlvmConst::Int { bits: 32, value: 0 })),
                    (LlvmType::i32(), LlvmOperand::Const(LlvmConst::Int { bits: 32, value: 0 })),
                ],
            },
            LlvmInstr::Load {
                dst: adt_tag.clone(),
                ty: LlvmType::i32(),
                ptr: LlvmOperand::Local(adt_tag_ptr),
                align: Some(4),
            },
        ];
        self.extra_blocks.push(LlvmBlock {
            label: adt_dispatch_label.clone(),
            instrs: adt_tag_instrs,
            term: LlvmTerminator::Switch {
                ty: LlvmType::i32(),
                scrutinee: LlvmOperand::Local(adt_tag),
                default: self.label(default),
                cases: adt_cases,
            },
        });

        // Boxed dispatch must check the heap object's obj_tag before trying to
        // decode ADT constructor tags. Otherwise non-ADT boxed values like
        // arrays can be misread as FluxAdt payloads and spuriously match `Cons`.
        let ptr_tmp = LlvmLocal(format!("match.ptr.{}", self.next_tmp));
        self.next_tmp += 1;
        let obj_tag_ptr = LlvmLocal(format!("match.otptr.{}", self.next_tmp));
        self.next_tmp += 1;
        let obj_tag_tmp = LlvmLocal(format!("match.ot.{}", self.next_tmp));
        self.next_tmp += 1;

        let boxed_instrs = vec![
            // Convert i64 to ptr (pointer IS the tagged value).
            LlvmInstr::Cast {
                dst: ptr_tmp.clone(),
                op: LlvmValueKind::IntToPtr,
                from_ty: LlvmType::i64(),
                operand: self.var(scrutinee),
                to_ty: LlvmType::Ptr,
            },
            // GEP to ptr - 3 (obj_tag field in FluxHeader).
            LlvmInstr::GetElementPtr {
                dst: obj_tag_ptr.clone(),
                inbounds: false,
                element_ty: LlvmType::i8(),
                base: LlvmOperand::Local(ptr_tmp),
                indices: vec![(
                    LlvmType::i32(),
                    LlvmOperand::Const(LlvmConst::Int { bits: 32, value: -3_i32 as i128 }),
                )],
            },
            // Load obj_tag byte.
            LlvmInstr::Load {
                dst: obj_tag_tmp.clone(),
                ty: LlvmType::i8(),
                ptr: LlvmOperand::Local(obj_tag_ptr),
                align: Some(1),
            },
        ];

        if let Some(t_arm) = tuple_arm {
            let tuple_target = emit_extract_block(self, t_arm, true);
            let is_tuple = LlvmLocal(format!("match.istup.{}", self.next_tmp));
            self.next_tmp += 1;

            let mut boxed_instrs = boxed_instrs;
            boxed_instrs.push(LlvmInstr::Icmp {
                dst: is_tuple.clone(),
                op: LlvmCmpOp::Eq,
                ty: LlvmType::i8(),
                lhs: LlvmOperand::Local(obj_tag_tmp.clone()),
                rhs: LlvmOperand::Const(LlvmConst::Int { bits: 8, value: 0xF3 }),
            });

            if adt_arms.is_empty() {
                self.extra_blocks.push(LlvmBlock {
                    label: boxed_label.clone(),
                    instrs: boxed_instrs,
                    term: LlvmTerminator::CondBr {
                        cond_ty: LlvmType::i1(),
                        cond: LlvmOperand::Local(is_tuple),
                        then_label: tuple_target,
                        else_label: self.label(default),
                    },
                });
            } else {
                let adt_check_label = LabelId(format!("match.adtcheck.{}", self.next_tmp));
                self.next_tmp += 1;
                let is_adt = LlvmLocal(format!("match.isadt.{}", self.next_tmp));
                self.next_tmp += 1;

                self.extra_blocks.push(LlvmBlock {
                    label: boxed_label.clone(),
                    instrs: boxed_instrs,
                    term: LlvmTerminator::CondBr {
                        cond_ty: LlvmType::i1(),
                        cond: LlvmOperand::Local(is_tuple),
                        then_label: tuple_target,
                        else_label: adt_check_label.clone(),
                    },
                });

                self.extra_blocks.push(LlvmBlock {
                    label: adt_check_label,
                    instrs: vec![LlvmInstr::Icmp {
                        dst: is_adt.clone(),
                        op: LlvmCmpOp::Eq,
                        ty: LlvmType::i8(),
                        lhs: LlvmOperand::Local(obj_tag_tmp),
                        rhs: LlvmOperand::Const(LlvmConst::Int { bits: 8, value: 0xF2 }),
                    }],
                    term: LlvmTerminator::CondBr {
                        cond_ty: LlvmType::i1(),
                        cond: LlvmOperand::Local(is_adt),
                        then_label: adt_dispatch_label,
                        else_label: self.label(default),
                    },
                });
            }
        } else {
            let is_adt = LlvmLocal(format!("match.isadt.{}", self.next_tmp));
            self.next_tmp += 1;
            let mut boxed_instrs = boxed_instrs;
            boxed_instrs.push(LlvmInstr::Icmp {
                dst: is_adt.clone(),
                op: LlvmCmpOp::Eq,
                ty: LlvmType::i8(),
                lhs: LlvmOperand::Local(obj_tag_tmp),
                rhs: LlvmOperand::Const(LlvmConst::Int { bits: 8, value: 0xF2 }),
            });

            self.extra_blocks.push(LlvmBlock {
                label: boxed_label.clone(),
                instrs: boxed_instrs,
                term: LlvmTerminator::CondBr {
                    cond_ty: LlvmType::i1(),
                    cond: LlvmOperand::Local(is_adt),
                    then_label: adt_dispatch_label,
                    else_label: self.label(default),
                },
            });
        }

        // If there are sentinel arms, we need a two-level dispatch:
        // switch on the value for sentinels, then guard the fall-through
        // before entering boxed dispatch.  The fall-through may still be a
        // non-pointer sentinel (for example 0, 6, 8, or 10).
        if !switch_cases.is_empty() {
            let guard_label = LabelId(format!("match.ptrguard.{}", self.next_tmp));
            self.next_tmp += 1;
            let guard_ok = LlvmLocal(format!("match.ptrck.{}", self.next_tmp));
            self.next_tmp += 1;

            self.extra_blocks.push(LlvmBlock {
                label: guard_label.clone(),
                instrs: vec![LlvmInstr::Icmp {
                    dst: guard_ok.clone(),
                    op: LlvmCmpOp::Ule,
                    ty: LlvmType::i64(),
                    lhs: LlvmOperand::Const(LlvmConst::Int {
                        bits: 64,
                        value: FLUX_MIN_PTR as i128,
                    }),
                    rhs: self.var(scrutinee),
                }],
                term: LlvmTerminator::CondBr {
                    cond_ty: LlvmType::i1(),
                    cond: LlvmOperand::Local(guard_ok),
                    then_label: boxed_label.clone(),
                    else_label: self.label(default),
                },
            });

            LlvmTerminator::Switch {
                ty: LlvmType::i64(),
                scrutinee: self.var(scrutinee),
                default: guard_label,
                cases: switch_cases,
            }
        } else {
            // No explicit sentinel arms, but with pointer tagging the
            // scrutinee could be a sentinel (None=0, EmptyList=6, etc.)
            // handled by the default arm.  Guard: if scrutinee < 16
            // (i.e. it's a sentinel, not a heap pointer), jump to default.
            let guard_ok = LlvmLocal(format!("match.ptrck.{}", self.next_tmp));
            self.next_tmp += 1;

            self.emit(LlvmInstr::Icmp {
                dst: guard_ok.clone(),
                op: LlvmCmpOp::Ule,
                ty: LlvmType::i64(),
                lhs: LlvmOperand::Const(LlvmConst::Int { bits: 64, value: FLUX_MIN_PTR as i128 }),
                rhs: self.var(scrutinee),
            });

            LlvmTerminator::CondBr {
                cond_ty: LlvmType::i1(),
                cond: LlvmOperand::Local(guard_ok),
                then_label: boxed_label,
                else_label: self.label(default),
            }
        }
    }
}

// ── Helpers ─────────────────────────────────────────────────────────────────

/// Helper to extract scan_fields from an Alloc instruction.
impl LirInstr {
    fn scan_fields_val(&self) -> u8 {
        if let LirInstr::Alloc { scan_fields, .. } = self { *scan_fields } else { 0 }
    }

    fn obj_tag_val(&self) -> u8 {
        if let LirInstr::Alloc { obj_tag, .. } = self { *obj_tag } else { 0 }
    }
}

/// A shell free pushes in place only on macOS arm64, where it recognises the
/// heap's owner by TPIDRRO_EL0 (`emit_free_shell_inline`). Native code is
/// always built for the host, so this follows the compiler's own target.
const INLINE_SHELL_FREE: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

/// Returns true if the function is a fastcc LLVM prelude helper (emitted by
/// `llvm/codegen/prelude.rs` or `adt.rs`), as opposed to a true C
/// runtime function that uses the C calling convention.
fn is_fastcc_prelude_helper(name: &str) -> bool {
    matches!(
        name,
        // Pointer-tag tag/untag
        "flux_tag_int" | "flux_untag_int" | "flux_is_ptr"
        | "flux_box_int" | "flux_unbox_int" | "flux_unbox_int_move"
        | "flux_tag_thunk" | "flux_untag_thunk_ptr" | "flux_is_thunk"
        | "flux_tag_boxed_ptr" | "flux_untag_boxed_ptr"
        // Integer arithmetic
        | "flux_iadd" | "flux_isub" | "flux_imul" | "flux_idiv" | "flux_imod" | "flux_ineg"
        | "flux_idiv_at" | "flux_imod_at"
        // Float arithmetic
        | "flux_fadd" | "flux_fsub" | "flux_fmul" | "flux_fdiv" | "flux_fmod" | "flux_fneg"
        // Polymorphic arithmetic (mixed int/float)
        | "flux_add" | "flux_sub" | "flux_mul" | "flux_div" | "flux_mod" | "flux_neg"
        // Logic
        | "flux_not" | "flux_and" | "flux_or"
        // RC helpers
        | "flux_dup_inline" | "flux_drop_inline" | "flux_drop_int" | "flux_drop_reuse" | "flux_rc_is_unique"
        | "flux_free_shell_inline"
        // Bump allocator
        | "flux_bump_alloc_inline" | "flux_bump_alloc_filled"
        // Tuple/Closure helpers
        | "flux_tuple_len"
        | "flux_copy_i64s"
        | "flux_make_closure" | "flux_call_closure" | "flux_call_closure_inline"
    )
}

/// Map a `CorePrimOp` to its C runtime function name.
fn primop_c_name(op: &CorePrimOp) -> String {
    // First try the promoted primop name → builtin mapping.
    let flux_name = match op {
        CorePrimOp::BoxInt
        | CorePrimOp::UnboxInt
        | CorePrimOp::UnboxIntMove
        | CorePrimOp::BoxFloat
        | CorePrimOp::UnboxFloat
        | CorePrimOp::UnboxFloatMove
        | CorePrimOp::FNeg => {
            unreachable!("LIR lowers {op:?} itself; it is never a runtime call")
        }
        CorePrimOp::Print => "print",
        CorePrimOp::Println => "println",
        // Emit the unprefixed Flux name; the lower loop prepends `flux_`.
        // Keeps the C symbol as `flux_debug_trace` to match `flux_print` /
        // `flux_println` rather than carrying the internal `__primop_` mangling.
        CorePrimOp::DebugTrace => "debug_trace",
        CorePrimOp::ToString => "to_string",
        CorePrimOp::ReadFile => "read_file",
        CorePrimOp::TryReadFile => "try_read_file",
        CorePrimOp::FsExists => "fs_exists",
        CorePrimOp::FsIsDir => "fs_is_dir",
        CorePrimOp::FsIsFile => "fs_is_file",
        CorePrimOp::FsWriteFile => "fs_write_file",
        CorePrimOp::FsCreateDirAll => "fs_create_dir_all",
        CorePrimOp::FsRemoveFile => "fs_remove_file",
        CorePrimOp::FsRemoveDirAll => "fs_remove_dir_all",
        CorePrimOp::FsRename => "fs_rename",
        CorePrimOp::FsListDir => "fs_list_dir",
        CorePrimOp::FsMetadata => "fs_metadata",
        CorePrimOp::Sha256 => "sha256",
        CorePrimOp::Sha256File => "sha256_file",
        CorePrimOp::EnvVar => "env_var",
        CorePrimOp::EnvArgs => "env_args",
        CorePrimOp::EnvCwd => "env_cwd",
        CorePrimOp::EnvHomeDir => "env_home_dir",
        CorePrimOp::ProcRun => "proc_run",
        CorePrimOp::WriteFile => "write_file",
        CorePrimOp::ReadStdin => "read_stdin",
        CorePrimOp::ReadLines => "read_lines",
        CorePrimOp::StringLength => "string_length",
        CorePrimOp::StringConcat => "string_concat",
        CorePrimOp::StringSlice => "string_slice",
        CorePrimOp::Split => "split",
        CorePrimOp::Trim => "trim",
        CorePrimOp::Upper => "upper",
        CorePrimOp::Lower => "lower",
        CorePrimOp::Replace => "replace",
        CorePrimOp::Substring => "substring",
        CorePrimOp::ArrayLen => "array_len",
        CorePrimOp::ArrayGet => "array_get",
        CorePrimOp::ArrayGetOr => "array_get_or",
        CorePrimOp::ArraySet => "array_set",
        CorePrimOp::ArrayPush => "push",
        CorePrimOp::ArrayConcat => "concat",
        CorePrimOp::ArraySlice => "slice",
        CorePrimOp::HamtGet => "get",
        CorePrimOp::HamtSet => "put",
        CorePrimOp::HamtDelete => "delete",
        CorePrimOp::HamtKeys => "keys",
        CorePrimOp::HamtValues => "values",
        CorePrimOp::HamtMerge => "merge",
        CorePrimOp::HamtSize => "size",
        CorePrimOp::HamtContains => "has_key",
        CorePrimOp::TypeOf => "type_of",
        CorePrimOp::IsInt => "is_int_val",
        CorePrimOp::IsFloat => "is_float_val",
        CorePrimOp::IsString => "is_string_val",
        CorePrimOp::IsBool => "is_bool_val",
        CorePrimOp::IsArray => "is_array",
        CorePrimOp::IsNone => "is_none_val",
        CorePrimOp::IsSome => "is_some",
        CorePrimOp::IsList => "is_list",
        CorePrimOp::IsMap => "is_map",
        CorePrimOp::CmpEq => "cmp_eq",
        CorePrimOp::CmpNe => "cmp_ne",
        CorePrimOp::Panic => "panic",
        CorePrimOp::ClockNow => "now_ms",
        CorePrimOp::Time => "time",
        CorePrimOp::Try => return "flux_try".to_string(),
        CorePrimOp::AssertThrows => "assert_throws",
        CorePrimOp::ParseInt => "parse_int",
        CorePrimOp::Abs => "abs",
        CorePrimOp::FSqrt => "sqrt",
        CorePrimOp::FSin => "sin",
        CorePrimOp::FCos => "cos",
        CorePrimOp::FExp => "exp",
        CorePrimOp::FLog => "log",
        CorePrimOp::FFloor => "floor",
        CorePrimOp::FCeil => "ceil",
        CorePrimOp::FRound => "round",
        CorePrimOp::FTan => "tan",
        CorePrimOp::FAsin => "asin",
        CorePrimOp::FAcos => "acos",
        CorePrimOp::FAtan => "atan",
        CorePrimOp::FSinh => "sinh",
        CorePrimOp::FCosh => "cosh",
        CorePrimOp::FTanh => "tanh",
        CorePrimOp::FTruncate => "truncate",
        CorePrimOp::BitAnd => "bit_and",
        CorePrimOp::BitOr => "bit_or",
        CorePrimOp::BitXor => "bit_xor",
        CorePrimOp::BitShl => "bit_shl",
        CorePrimOp::BitShr => "bit_shr",
        CorePrimOp::Min => "min",
        CorePrimOp::Max => "max",
        CorePrimOp::Len => "len",
        // Arithmetic — dispatch to runtime
        CorePrimOp::Add | CorePrimOp::Concat => return "flux_rt_add".to_string(),
        CorePrimOp::Sub => return "flux_rt_sub".to_string(),
        CorePrimOp::Mul => return "flux_rt_mul".to_string(),
        CorePrimOp::Div => return "flux_rt_div".to_string(),
        CorePrimOp::Mod => return "flux_rt_mod".to_string(),
        CorePrimOp::Neg => return "flux_rt_neg".to_string(),
        CorePrimOp::Eq => return "flux_rt_eq".to_string(),
        CorePrimOp::NEq => return "flux_rt_neq".to_string(),
        CorePrimOp::Lt => return "flux_rt_lt".to_string(),
        CorePrimOp::Le => return "flux_rt_le".to_string(),
        CorePrimOp::Gt => return "flux_rt_gt".to_string(),
        CorePrimOp::Ge => return "flux_rt_ge".to_string(),
        CorePrimOp::Not => return "flux_not".to_string(),
        CorePrimOp::And => return "flux_and".to_string(),
        CorePrimOp::Or => return "flux_or".to_string(),
        // Typed int ops (already untagged by LIR lowerer)
        CorePrimOp::IAdd => return "flux_iadd".to_string(),
        CorePrimOp::ISub => return "flux_isub".to_string(),
        CorePrimOp::IMul => return "flux_imul".to_string(),
        CorePrimOp::IDiv => return "flux_idiv".to_string(),
        CorePrimOp::IMod => return "flux_imod".to_string(),
        CorePrimOp::ICmpEq => return "flux_rt_eq".to_string(),
        CorePrimOp::ICmpNe => return "flux_rt_neq".to_string(),
        CorePrimOp::ICmpLt => return "flux_rt_lt".to_string(),
        CorePrimOp::ICmpLe => return "flux_rt_le".to_string(),
        CorePrimOp::ICmpGt => return "flux_rt_gt".to_string(),
        CorePrimOp::ICmpGe => return "flux_rt_ge".to_string(),
        // Float ops
        CorePrimOp::FAdd => return "flux_fadd".to_string(),
        CorePrimOp::FSub => return "flux_fsub".to_string(),
        CorePrimOp::FMul => return "flux_fmul".to_string(),
        CorePrimOp::FDiv => return "flux_fdiv".to_string(),
        CorePrimOp::FCmpEq => return "flux_rt_eq".to_string(),
        CorePrimOp::FCmpNe => return "flux_rt_neq".to_string(),
        CorePrimOp::FCmpLt => return "flux_rt_lt".to_string(),
        CorePrimOp::FCmpLe => return "flux_rt_le".to_string(),
        CorePrimOp::FCmpGt => return "flux_rt_gt".to_string(),
        CorePrimOp::FCmpGe => return "flux_rt_ge".to_string(),
        // Collection construction
        CorePrimOp::MakeArray => return "flux_make_array".to_string(),
        CorePrimOp::MakeTuple => return "flux_make_tuple".to_string(),
        CorePrimOp::MakeHash => return "flux_make_hash".to_string(),
        CorePrimOp::MakeList => return "flux_make_list".to_string(),
        CorePrimOp::Interpolate => return "flux_to_string".to_string(), // simplified: single-arg toString
        CorePrimOp::Index => return "flux_rt_index".to_string(),
        // Effect handlers (Koka-style yield model)
        CorePrimOp::EvvGet => return "flux_evv_get".to_string(),
        CorePrimOp::EvvSet => return "flux_evv_set".to_string(),
        CorePrimOp::FreshMarker => return "flux_fresh_marker".to_string(),
        CorePrimOp::EvvInsert => return "flux_evv_insert".to_string(),
        CorePrimOp::YieldTo => return "flux_perform".to_string(),
        CorePrimOp::YieldExtend => return "flux_yield_extend".to_string(),
        CorePrimOp::YieldPrompt => return "flux_yield_prompt".to_string(),
        CorePrimOp::IsYielding => return "flux_is_yielding".to_string(),
        CorePrimOp::PerformDirect => return "flux_perform_direct".to_string(),
        CorePrimOp::InPlaceSetState => return "flux_in_place_set_state".to_string(),
        CorePrimOp::Unwrap => return "flux_unwrap".to_string(),
        CorePrimOp::SafeDiv => return "flux_safe_div".to_string(),
        CorePrimOp::SafeMod => return "flux_safe_mod".to_string(),
        // Concurrency (proposal 0174 D5-a). The LLVM/native side
        // currently links against C stubs in `runtime/c/tasks.c` that
        // abort at runtime. The full FFI bridge to the Rust scheduler
        // lands in D5-b/c.
        CorePrimOp::TaskSpawn => return "flux_task_spawn".to_string(),
        CorePrimOp::TaskSpawnMove => return "flux_task_spawn_move".to_string(),
        CorePrimOp::TaskSpawnScoped => return "flux_async_task_spawn_scoped".to_string(),
        CorePrimOp::TaskSpawnScopedMove => {
            return "flux_async_task_spawn_scoped_move".to_string();
        }
        CorePrimOp::TaskBlockingJoin => return "flux_task_blocking_join".to_string(),
        CorePrimOp::TaskCancel => return "flux_task_cancel".to_string(),
        // Fiber primops (proposal 0174 Phase 1b).
        CorePrimOp::FiberSuspend => return "flux_fiber_suspend".to_string(),
        CorePrimOp::FiberFork => return "flux_fiber_fork".to_string(),
        CorePrimOp::FiberGetContext => return "flux_fiber_get_context".to_string(),
        CorePrimOp::FiberFail => return "flux_fiber_fail".to_string(),
        CorePrimOp::TaskAwait => return "flux_task_await".to_string(),
        CorePrimOp::FiberRunAsync => return "flux_fiber_run_async".to_string(),
        CorePrimOp::FiberYieldNow => return "flux_fiber_yield_now".to_string(),
        CorePrimOp::FiberSleep => return "flux_fiber_sleep".to_string(),
        CorePrimOp::TcpConnect => return "flux_tcp_connect".to_string(),
        CorePrimOp::TcpRead => return "flux_tcp_read".to_string(),
        CorePrimOp::TcpWriteAll => return "flux_tcp_write_all".to_string(),
        CorePrimOp::TcpClose => return "flux_tcp_close".to_string(),
        CorePrimOp::TcpListen => return "flux_tcp_listen".to_string(),
        CorePrimOp::TcpAccept => return "flux_tcp_accept".to_string(),
        // FiberBoth/FiberRace (proposal 0174 Phase 1b-vi-b₂.2). Native
        // implementation lands in 1b-vi-d; until then any program that
        // reaches these primops on the native backend will fail to link
        // against `flux_fiber_both` / `flux_fiber_race`, which is the
        // intended behaviour (loud failure, not silent fallback).
        CorePrimOp::FiberBoth => return "flux_fiber_both".to_string(),
        CorePrimOp::FiberRace => return "flux_fiber_race".to_string(),
        CorePrimOp::FiberFirstOf => return "flux_fiber_first_of".to_string(),
        CorePrimOp::FiberTry => return "flux_fiber_try".to_string(),
        CorePrimOp::FiberTimeout => return "flux_fiber_timeout".to_string(),
        // 1b-vi-c scope/fork/cancel: native implementation deferred to 1b-vi-d.
        CorePrimOp::FiberNewScope => return "flux_fiber_new_scope".to_string(),
        CorePrimOp::FiberForkScoped => return "flux_fiber_fork_scoped".to_string(),
        CorePrimOp::FiberCancelScope => return "flux_fiber_cancel_scope".to_string(),
        // Phase 2 slice 2-iv: poll the current fiber's scope cancel flag.
        CorePrimOp::FiberCheckCancelled => return "flux_fiber_check_cancelled".to_string(),
        // Slice 2-vii follow-up: report active scheduler's worker count.
        CorePrimOp::FiberCurrentWorkerCount => {
            return "flux_fiber_current_worker_count".to_string();
        }
        // Phase 2 slice 2-vii: run an async action with explicit RuntimeConfig.
        CorePrimOp::FiberRunAsyncWith => return "flux_fiber_run_async_with".to_string(),
        CorePrimOp::ChanMake => return "flux_chan_make".to_string(),
        CorePrimOp::ChanSend => return "flux_chan_send".to_string(),
        CorePrimOp::ChanSendMove => return "flux_chan_send_move".to_string(),
        CorePrimOp::ChanRecv => return "flux_chan_recv".to_string(),
        CorePrimOp::ChanTrySend => return "flux_chan_try_send".to_string(),
        CorePrimOp::ChanTrySendMove => return "flux_chan_try_send_move".to_string(),
        CorePrimOp::ChanTryRecv => return "flux_chan_try_recv".to_string(),
        CorePrimOp::ChanClose => return "flux_chan_close".to_string(),
        CorePrimOp::ChanLen => return "flux_chan_len".to_string(),
        CorePrimOp::ChanCap => return "flux_chan_cap".to_string(),
        CorePrimOp::ChanIsClosed => return "flux_chan_is_closed".to_string(),
        CorePrimOp::EventRecv => return "flux_event_recv".to_string(),
        CorePrimOp::EventSend => return "flux_event_send".to_string(),
        CorePrimOp::EventSendMove => return "flux_event_send_move".to_string(),
        CorePrimOp::EventAfter => return "flux_event_after".to_string(),
        CorePrimOp::EventAlways => return "flux_event_always".to_string(),
        CorePrimOp::EventNever => return "flux_event_never".to_string(),
        CorePrimOp::EventChoose => return "flux_event_choose".to_string(),
        CorePrimOp::EventWrap => return "flux_event_wrap".to_string(),
        CorePrimOp::EventSync => return "flux_event_sync".to_string(),
        CorePrimOp::EventPoll => return "flux_event_poll".to_string(),
        CorePrimOp::EventWait => return "flux_event_wait".to_string(),
        // HTTP/1.1 server manager reserved hooks (proposal 0174 Phase 3a).
        CorePrimOp::HttpServeConfig => return "flux_http_serve_config".to_string(),
        CorePrimOp::HttpShutdown => return "flux_http_shutdown".to_string(),
        CorePrimOp::HttpShutdownNow => return "flux_http_shutdown_now".to_string(),
        CorePrimOp::HttpParseRequest => return "flux_http_parse_request".to_string(),
        CorePrimOp::HttpWriteResponse => return "flux_http_write_response".to_string(),
        CorePrimOp::HttpWriteChunkedHead => return "flux_http_write_chunked_head".to_string(),
        CorePrimOp::HttpWriteChunk => return "flux_http_write_chunk".to_string(),
        CorePrimOp::HttpWriteChunkedEnd => return "flux_http_write_chunked_end".to_string(),
        CorePrimOp::HttpParseUrl => return "flux_http_parse_url".to_string(),
        CorePrimOp::HttpWriteRequest => return "flux_http_write_request".to_string(),
        CorePrimOp::HttpParseResponse => return "flux_http_parse_response".to_string(),
        CorePrimOp::HttpRegisterConnection => return "flux_http_register_connection".to_string(),
        CorePrimOp::HttpUnregisterConnection => {
            return "flux_http_unregister_connection".to_string();
        }
        CorePrimOp::HttpActiveConnectionCount => {
            return "flux_http_active_connection_count".to_string();
        }
        CorePrimOp::HttpIsShuttingDown => return "flux_http_is_shutting_down".to_string(),
        CorePrimOp::HttpServerStopped => return "flux_http_server_stopped".to_string(),
        CorePrimOp::HttpIsServerStopped => return "flux_http_is_server_stopped".to_string(),
        CorePrimOp::JsonParse => return "flux_json_parse".to_string(),
        CorePrimOp::JsonStringify => return "flux_json_stringify".to_string(),
    };

    // Look up in builtins table for the C name.
    if let Some(mapping) = builtins::find_builtin(flux_name) {
        mapping.c_name.to_string()
    } else {
        format!("flux_{flux_name}")
    }
}

/// Whether `param` of `function` is a worker's raw Float position, which
/// LLVM passes as a `double` (proposal 0210).
fn is_float_param(function: &LirFunction, param: LirVar) -> bool {
    function.is_worker && function.raw_words.get(&param) == Some(&crate::core::RawKind::Float)
}

fn param_llvm_type(function: &LirFunction, param: LirVar) -> LlvmType {
    if is_float_param(function, param) { LlvmType::Double } else { LlvmType::i64() }
}

fn result_llvm_type(function: &LirFunction) -> LlvmType {
    if function.raw_result == Some(crate::core::RawKind::Float) {
        LlvmType::Double
    } else {
        LlvmType::i64()
    }
}

/// The name a double arrives under, beside the raw word `local` it becomes.
fn float_param_local(local: &LlvmLocal) -> LlvmLocal {
    LlvmLocal(format!("{}.d", local.0))
}

/// The function a raw Float math primop calls: an LLVM intrinsic where one
/// exists, so LLVM can fold and vectorise it, and the C library's otherwise.
/// Each rounds as the VM's `f64` methods do (`llvm.round` and C's `round`
/// round half away from zero).
fn float_math_symbol(op: CorePrimOp) -> &'static str {
    match op {
        CorePrimOp::FSqrt => "llvm.sqrt.f64",
        CorePrimOp::FFloor => "llvm.floor.f64",
        CorePrimOp::FCeil => "llvm.ceil.f64",
        CorePrimOp::FRound => "llvm.round.f64",
        CorePrimOp::FTruncate => "llvm.trunc.f64",
        CorePrimOp::FSin => "sin",
        CorePrimOp::FCos => "cos",
        CorePrimOp::FTan => "tan",
        CorePrimOp::FExp => "exp",
        CorePrimOp::FLog => "log",
        CorePrimOp::FAsin => "asin",
        CorePrimOp::FAcos => "acos",
        CorePrimOp::FAtan => "atan",
        CorePrimOp::FSinh => "sinh",
        CorePrimOp::FCosh => "cosh",
        CorePrimOp::FTanh => "tanh",
        other => unreachable!("{other:?} is not a one-argument float primop"),
    }
}

/// Return a proper declaration for known C runtime functions.
fn known_c_decl(name: &str) -> Option<LlvmDecl> {
    let (ret, params) = match name {
        "llvm.sqrt.f64" | "llvm.floor.f64" | "llvm.ceil.f64" | "llvm.round.f64"
        | "llvm.trunc.f64" | "sin" | "cos" | "tan" | "exp" | "log" | "asin" | "acos" | "atan"
        | "sinh" | "cosh" | "tanh" => (LlvmType::Double, vec![LlvmType::Double]),
        "flux_string_new" => (LlvmType::i64(), vec![LlvmType::Ptr, LlvmType::i32()]),
        "flux_gc_alloc_header" => {
            (LlvmType::Ptr, vec![LlvmType::i32(), LlvmType::i32(), LlvmType::i32()])
        }
        "flux_get_global" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_wrap_some" | "flux_make_left" | "flux_make_right" => {
            (LlvmType::i64(), vec![LlvmType::i64()])
        }
        "flux_panic" => (LlvmType::Void, vec![LlvmType::i64()]),
        "flux_hamt_set_literal" => {
            (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64(), LlvmType::i64()])
        }
        "flux_make_array" | "flux_make_hash" | "flux_interpolate" => {
            (LlvmType::i64(), vec![LlvmType::Ptr, LlvmType::i32()])
        }
        "flux_rc_is_unique" => (LlvmType::i1(), vec![LlvmType::i64()]),
        "flux_free_shell" => (LlvmType::Void, vec![LlvmType::i64()]),
        "flux_drop_reuse" => (LlvmType::Ptr, vec![LlvmType::i64(), LlvmType::i32()]),
        // Collection helpers
        "flux_try" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_rt_div_loc" | "flux_rt_mod_loc" => (
            LlvmType::i64(),
            vec![LlvmType::i64(), LlvmType::i64(), LlvmType::i64(), LlvmType::i64()],
        ),
        "flux_safe_div" | "flux_safe_mod" => {
            (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()])
        }
        // Effect handlers (Koka-style yield model)
        "flux_evv_get" => (LlvmType::i64(), vec![]),
        "flux_evv_set" => (LlvmType::Void, vec![LlvmType::i64()]),
        "flux_fresh_marker" => (LlvmType::i64(), vec![]),
        "flux_evv_insert" => (
            LlvmType::i64(),
            vec![
                LlvmType::i64(),
                LlvmType::i64(),
                LlvmType::i64(),
                LlvmType::i64(),
                LlvmType::i64(),
                LlvmType::i64(),
            ],
        ),
        "flux_yield_to" | "flux_perform" => (
            LlvmType::i64(),
            vec![LlvmType::i64(), LlvmType::i64(), LlvmType::i64(), LlvmType::i64()],
        ),
        "flux_yield_extend" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_yield_prompt" => (
            LlvmType::i64(),
            vec![LlvmType::i64(), LlvmType::i64(), LlvmType::i64(), LlvmType::i64()],
        ),
        "flux_is_yielding" => (LlvmType::i32(), vec![]),
        "flux_in_place_set_state" => (LlvmType::Void, vec![LlvmType::i64()]),
        "flux_perform_direct" => (
            LlvmType::i64(),
            vec![
                LlvmType::i64(),
                LlvmType::i64(),
                LlvmType::i64(),
                LlvmType::i64(),
                LlvmType::i64(),
            ],
        ),
        // Float boxing/unboxing wrappers (Phase 9 pointer tagging)
        "flux_box_float_rt" => (LlvmType::i64(), vec![LlvmType::Double]),
        "flux_unbox_float_rt" => (LlvmType::Double, vec![LlvmType::i64()]),
        // Concurrency (proposal 0174 D5-a). C stubs in `runtime/c/tasks.c`
        // abort at runtime; the full Rust-scheduler bridge lands in D5-b/c.
        "flux_task_spawn" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_task_spawn_move" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_async_task_spawn_scoped" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_async_task_spawn_scoped_move" => {
            (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()])
        }
        "flux_task_blocking_join" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_task_cancel" => (LlvmType::i64(), vec![LlvmType::i64()]),
        // Fiber primops (proposal 0174 Phase 1b).
        "flux_fiber_suspend" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_fiber_fork" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_fiber_get_context" => (LlvmType::i64(), vec![]),
        "flux_fiber_fail" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_task_await" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_fiber_run_async" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_fiber_yield_now" => (LlvmType::i64(), vec![]),
        "flux_fiber_sleep" => (LlvmType::i64(), vec![LlvmType::i64()]),
        // Fiber combinators (proposal 0174 Phase 1b-vi-d — sequential-equivalent).
        "flux_fiber_both" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_fiber_race" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_fiber_first_of" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_fiber_try" => (
            LlvmType::i64(),
            vec![LlvmType::i32(), LlvmType::i32(), LlvmType::i32(), LlvmType::i64()],
        ),
        "flux_fiber_timeout" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        // flux_fiber_new_scope takes i32 (ctor_tag injected by emitter), not i64.
        "flux_fiber_new_scope" => (LlvmType::i64(), vec![LlvmType::i32()]),
        "flux_fiber_fork_scoped" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_fiber_cancel_scope" => (LlvmType::i64(), vec![LlvmType::i64()]),
        // Phase 2 slice 2-iv: zero-arg, returns tagged Flux Bool.
        "flux_fiber_check_cancelled" => (LlvmType::i64(), vec![]),
        // Slice 2-vii follow-up: zero-arg, returns tagged Flux Int.
        "flux_fiber_current_worker_count" => (LlvmType::i64(), vec![]),
        // Phase 2 slice 2-vii: 4-arg run_async_with (workers, fs, dns, closure).
        "flux_fiber_run_async_with" => (
            LlvmType::i64(),
            vec![LlvmType::i64(), LlvmType::i64(), LlvmType::i64(), LlvmType::i64()],
        ),
        "flux_chan_make" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_chan_send" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_chan_send_move" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_chan_recv" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_chan_try_send" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_chan_try_send_move" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_chan_try_recv" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_chan_close" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_chan_len" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_chan_cap" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_chan_is_closed" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_event_recv" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_event_send" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_event_send_move" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_event_after" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_event_always" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_event_never" => (LlvmType::i64(), vec![]),
        "flux_event_choose" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_event_wrap" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_event_sync" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_event_poll" => {
            (LlvmType::i64(), vec![LlvmType::i32(), LlvmType::i32(), LlvmType::i64()])
        }
        "flux_event_wait" => (LlvmType::i64(), vec![LlvmType::i64()]),
        // TCP primops (proposal 0174 Phase 1b-vii).
        // Args are tagged i64 values matching the Flow.Tcp primop arity.
        "flux_tcp_connect" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_tcp_read" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_tcp_write_all" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_tcp_close" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_tcp_listen" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_tcp_accept" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_http_serve_config" => {
            (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64(), LlvmType::i64()])
        }
        "flux_http_shutdown" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_http_shutdown_now" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_http_parse_request" => (
            LlvmType::i64(),
            vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i64(),
                LlvmType::i64(),
            ],
        ),
        "flux_http_write_response" => (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()]),
        "flux_http_write_chunked_head" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_http_write_chunk" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_http_write_chunked_end" => (LlvmType::i64(), vec![]),
        "flux_http_parse_url" => {
            (LlvmType::i64(), vec![LlvmType::i32(), LlvmType::i32(), LlvmType::i64()])
        }
        "flux_http_write_request" => (
            LlvmType::i64(),
            vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i64(),
                LlvmType::i64(),
                LlvmType::i64(),
                LlvmType::i64(),
                LlvmType::i64(),
            ],
        ),
        "flux_http_parse_response" => (
            LlvmType::i64(),
            vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i64(),
            ],
        ),
        "flux_http_register_connection" => {
            (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()])
        }
        "flux_http_unregister_connection" => {
            (LlvmType::i64(), vec![LlvmType::i64(), LlvmType::i64()])
        }
        "flux_http_active_connection_count" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_http_is_shutting_down" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_http_server_stopped" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_http_is_server_stopped" => (LlvmType::i64(), vec![LlvmType::i64()]),
        // Recoverable I/O: eight leading i32 constructor tags, then the
        // i64 arguments. Must match the C declarations in flux_rt.h.
        "flux_try_read_file"
        | "flux_fs_create_dir_all"
        | "flux_fs_remove_file"
        | "flux_fs_remove_dir_all"
        | "flux_fs_list_dir"
        | "flux_sha256_file" => (
            LlvmType::i64(),
            vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i64(),
            ],
        ),
        "flux_fs_write_file" | "flux_fs_rename" => (
            LlvmType::i64(),
            vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i64(),
                LlvmType::i64(),
            ],
        ),
        "flux_fs_metadata" => (
            LlvmType::i64(),
            vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i64(),
            ],
        ),
        // 11 shared Result/IoError tags, then the ProcOutput tag, then
        // (cmd, argv).
        "flux_proc_run" => (
            LlvmType::i64(),
            vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i64(),
                LlvmType::i64(),
            ],
        ),
        "flux_sha256" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_env_var" => (LlvmType::i64(), vec![LlvmType::i64()]),
        "flux_env_args" | "flux_env_home_dir" => (LlvmType::i64(), vec![]),
        // env_cwd takes the eleven leading constructor tags, like the other
        // Result-returning runtime calls, and no further arguments.
        "flux_env_cwd" => (
            LlvmType::i64(),
            vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
            ],
        ),
        "flux_fs_exists" | "flux_fs_is_dir" | "flux_fs_is_file" => {
            (LlvmType::i64(), vec![LlvmType::i64()])
        }
        "flux_json_parse" => (
            LlvmType::i64(),
            vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i64(),
            ],
        ),
        "flux_json_stringify" => (
            LlvmType::i64(),
            vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::i64(),
            ],
        ),
        _ => return None,
    };
    // @KI-244: `flux_perform` runs a clause in place, Flux code a panic can
    // unwind through.
    let attrs = if name == "flux_perform" { flux_fn_attrs() } else { vec!["nounwind".to_string()] };
    Some(LlvmDecl {
        linkage: Linkage::External,
        name: GlobalId(name.to_string()),
        sig: LlvmFunctionSig { ret, params, varargs: false, call_conv: CallConv::Ccc },
        attrs,
    })
}

/// Guess the arity of a C runtime function by name pattern.
fn guess_arity(name: &str) -> usize {
    if name.contains("print")
        || name.contains("neg")
        || name.contains("not")
        || name.contains("is_")
        || name.contains("type_of")
        || name.contains("to_string")
        || name.contains("trim")
        || name.contains("upper")
        || name.contains("lower")
        || name.contains("chars")
        || name.contains("to_list")
        || name.contains("to_array")
        || name.contains("abs")
        || name.contains("len")
        || name.contains("panic")
        || name.contains("read_stdin")
        || name.contains("now_ms")
        || name.contains("time")
    {
        1
    } else if name.contains("add")
        || name.contains("sub")
        || name.contains("mul")
        || name.contains("div")
        || name.contains("mod")
        || name.contains("eq")
        || name.contains("neq")
        || name.contains("lt")
        || name.contains("le")
        || name.contains("gt")
        || name.contains("ge")
        || name.contains("and")
        || name.contains("or")
        || name.contains("concat")
        || name.contains("split")
        || name.contains("join")
        || name.contains("index")
        || name.contains("contains")
        || name.contains("push")
        || name.contains("min")
        || name.contains("max")
    {
        2
    } else if name.contains("slice") || name.contains("replace") || name.contains("substring") {
        3
    } else {
        1 // default fallback
    }
}

/// Generate an empty `flux_main` stub function: `define i64 @flux_main() { ret i64 0 }`.
/// Used when compiling module-only .flx files with `--native` that have no `fn main()`.
pub fn flux_main_stub() -> LlvmFunction {
    LlvmFunction {
        linkage: Linkage::External,
        name: GlobalId("flux_main".to_string()),
        sig: LlvmFunctionSig {
            ret: LlvmType::i64(),
            params: vec![],
            varargs: false,
            call_conv: CallConv::Ccc,
        },
        params: vec![],
        attrs: vec![],
        blocks: vec![LlvmBlock {
            label: LabelId("entry".to_string()),
            instrs: vec![],
            term: LlvmTerminator::Ret {
                ty: LlvmType::i64(),
                value: LlvmOperand::Const(LlvmConst::Int { bits: 64, value: 0 }),
            },
        }],
    }
}

#[cfg(test)]
mod tests {
    use crate::core::FluxRep;
    use crate::lir::{
        BlockId, LirBlock, LirConst, LirFuncId, LirFunction, LirInstr, LirProgram, LirTerminator,
        LirVar,
    };

    /// `f(v0)` builds `Pair(v0, 1.5)`, whose last field is raw, and
    /// returns `Two(1.5, 2.5)`, which is all raw and constant.
    fn raw_fields_program() -> LirProgram {
        let v = LirVar;
        let make = |dst, fields: Vec<u32>, raw| LirInstr::MakeCtor {
            dst: v(dst),
            ctor_tag: 5,
            ctor_name: None,
            fields: fields.into_iter().map(v).collect(),
            raw,
        };
        let instrs = vec![
            LirInstr::Const { dst: v(1), value: LirConst::RawFloat(1.5) },
            LirInstr::Const { dst: v(2), value: LirConst::RawFloat(2.5) },
            make(3, vec![0, 1], 1),
            LirInstr::Drop { val: v(3) },
            make(4, vec![1, 2], 2),
        ];
        let mut raw_words = std::collections::HashMap::new();
        for var in [1, 2] {
            raw_words.insert(v(var), crate::core::RawKind::Float);
        }
        let mut program = LirProgram::new();
        program.push_function(LirFunction {
            debug: None,
            name: "f".to_string(),
            id: LirFuncId(1),
            qualified_name: "f".to_string(),
            is_dict_def: false,
            params: vec![v(0)],
            blocks: vec![LirBlock {
                id: BlockId(0),
                params: Vec::new(),
                instrs,
                terminator: LirTerminator::Return(v(4)),
                locs: Vec::new(),
                term_loc: Default::default(),
            }],
            next_var: 10,
            capture_vars: Vec::new(),
            param_reps: Vec::new(),
            raw_words,
            raw_result: None,
            is_worker: false,
            result_rep: FluxRep::TaggedRep,
        });
        program
    }

    /// A cell's header scans only the fields before its raw Floats, and its
    /// count word is `{u16 count, u16 raw}` (proposal 0210 S2).
    #[test]
    fn a_cell_scans_none_of_its_raw_float_fields() {
        let ir = super::emit_llvm_ir(&raw_fields_program());
        assert!(ir.contains("@flux_bump_alloc_filled(i32 24, i32 1, i32 242)"), "{ir}");
        assert!(ir.contains(&format!("store i32 {},", 2 | (1 << 16))), "{ir}");
    }

    /// A constructor of constant raw Floats is a static object holding
    /// their bits, which its header does not scan.
    #[test]
    fn a_constant_constructor_stores_its_raw_floats_static() {
        let ir = super::emit_llvm_ir(&raw_fields_program());
        let line = ir
            .lines()
            .find(|line| line.starts_with("@flux.ctor."))
            .unwrap_or_else(|| panic!("no static constructor:\n{ir}"));
        let words = format!(
            "i8 0, i8 242, i16 0, i32 5, i32 {}, i64 {}, i64 {}",
            2 | (2 << 16),
            1.5f64.to_bits() as i64,
            2.5f64.to_bits() as i64
        );
        assert!(line.contains(&words), "{line}");
        assert!(!ir.contains("@flux.float"), "{ir}");
    }
}
