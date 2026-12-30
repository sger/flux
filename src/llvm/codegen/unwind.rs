//! Which calls a panic can unwind through.
//!
//! A caught panic unwinds to its catch point through landing pads that
//! release what each frame held (KI-126). LLVM deletes the landing pad of a
//! call to anything declared `nounwind`, so a wrong `nounwind` is a leak.

/// Whether a caught panic runs landing pads. Windows catches a panic with SEH
/// instead and keeps its frames `nounwind`.
pub(crate) const UNWIND_CLEANUP: bool = !cfg!(windows);

/// @KI-394: the C runtime functions that can neither panic nor run Flux code,
/// sorted. Any other counts as one that can, because a name missing here costs
/// an unused landing pad, and a wrong one leaks. A test checks the list against
/// the C code.
const NEVER_RAISES: &[&str] = &[
    "flux_abs",
    "flux_acos",
    "flux_array_concat",
    "flux_array_get",
    "flux_array_get_or",
    "flux_array_push",
    "flux_array_slice",
    "flux_asin",
    "flux_atan",
    "flux_box_big_int",
    "flux_box_float_rt",
    "flux_bump_alloc_slow",
    "flux_bump_alloc_slow_filled",
    "flux_ceil",
    "flux_chan_cap",
    "flux_chan_is_closed",
    "flux_chan_len",
    "flux_chan_make",
    "flux_chars",
    "flux_cos",
    "flux_cosh",
    "flux_drop",
    "flux_dup",
    "flux_ends_with",
    "flux_event_always",
    "flux_event_choose",
    "flux_event_never",
    "flux_event_recv",
    "flux_event_send",
    "flux_event_send_move",
    "flux_event_sync",
    "flux_event_wrap",
    "flux_evv_get",
    "flux_evv_insert",
    "flux_evv_set",
    "flux_exp",
    "flux_fiber_fork",
    "flux_fiber_get_context",
    "flux_fiber_suspend",
    "flux_floor",
    "flux_free_shell",
    "flux_fresh_marker",
    "flux_gc_alloc",
    "flux_gc_alloc_filled",
    "flux_gc_alloc_header",
    "flux_gc_free",
    "flux_get_global",
    "flux_hamt_empty",
    "flux_hamt_keys",
    "flux_hamt_size",
    "flux_hamt_values",
    "flux_http_active_connection_count",
    "flux_http_is_server_stopped",
    "flux_http_is_shutting_down",
    "flux_http_parse_request",
    "flux_http_parse_url",
    "flux_http_register_connection",
    "flux_http_serve_config",
    "flux_http_server_stopped",
    "flux_http_unregister_connection",
    "flux_http_write_chunk",
    "flux_http_write_chunked_end",
    "flux_http_write_response",
    "flux_in_place_set_state",
    "flux_int_to_string",
    "flux_is_array",
    "flux_is_int",
    "flux_is_list",
    "flux_is_map",
    "flux_is_ptr",
    "flux_is_some",
    "flux_is_yielding",
    "flux_log",
    "flux_lower",
    "flux_make_left",
    "flux_make_right",
    "flux_max",
    "flux_min",
    "flux_print",
    "flux_println",
    "flux_rc_is_unique",
    "flux_replace",
    "flux_round",
    "flux_rt_eq",
    "flux_rt_len",
    "flux_rt_neq",
    "flux_safe_div",
    "flux_safe_mod",
    "flux_sha256",
    "flux_sin",
    "flux_sinh",
    "flux_split",
    "flux_sqrt",
    "flux_starts_with",
    "flux_str_contains",
    "flux_string_concat",
    "flux_string_length",
    "flux_string_new",
    "flux_string_slice",
    "flux_substring",
    "flux_tan",
    "flux_tanh",
    "flux_to_array",
    "flux_to_list",
    "flux_to_string",
    "flux_trim",
    "flux_truncate",
    "flux_type_of",
    "flux_unbox_float_rt",
    "flux_unwrap_or",
    "flux_upper",
    "flux_wrap_some",
    "flux_yield_extend",
];

const NOUNWIND: &str = "nounwind";

/// The attributes of a Flux function and of anything a Flux call reaches:
/// not `nounwind` where a panic unwinds through them, or LLVM would turn
/// the `invoke`s that call them back into calls and drop their landing pads.
pub(crate) fn flux_fn_attrs() -> Vec<String> {
    if UNWIND_CLEANUP { Vec::new() } else { vec![NOUNWIND.to_string()] }
}

/// The attributes that declare the C function or LLVM intrinsic `name`.
/// Without the runtime's `flux_` prefix it is libm's or LLVM's own, which
/// know nothing of Flux.
pub(crate) fn runtime_decl_attrs(name: &str) -> Vec<String> {
    if !name.starts_with("flux_") || NEVER_RAISES.binary_search(&name).is_ok() {
        vec![NOUNWIND.to_string()]
    } else {
        flux_fn_attrs()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::path::Path;
    use std::process::Command;

    use super::{NEVER_RAISES, NOUNWIND};
    use crate::llvm::LlvmModule;

    /// The C runtime as clang's unoptimized IR, or `None` without clang.
    fn runtime_ir() -> Option<String> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime/c");
        ["cc", "clang"].into_iter().find_map(|cc| {
            let version = Command::new(cc).arg("--version").output().ok()?;
            if !String::from_utf8_lossy(&version.stdout).contains("clang") {
                return None;
            }
            let output = Command::new(cc)
                .args(["-O0", "-std=c11", "-fexceptions", "-w", "-S", "-emit-llvm", "-o", "-"])
                .arg(dir.join("runtime.c"))
                .output()
                .expect("clang runs");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            Some(String::from_utf8(output.stdout).expect("IR is UTF-8"))
        })
    }

    /// The function a line of IR calls, `INDIRECT` through a pointer, or `None`
    /// if it calls none. The callee is the first `@name` or `%name` with its
    /// arguments right after it: a type, such as `%struct.tm`, has none.
    fn callee(line: &str) -> Option<&str> {
        let line = line.trim_start();
        let call = match line.split_once(" = ") {
            Some((dst, rest)) if dst.starts_with('%') => rest,
            _ => line,
        };
        if !call.split(' ').take(2).any(|word| word == "call" || word == "invoke") {
            return None;
        }
        call.match_indices(['@', '%']).find_map(|(at, sigil)| {
            let name = &call[at + 1..];
            let end = name.find(|c: char| !(c.is_alphanumeric() || "_.$".contains(c)))?;
            name[end..].starts_with('(').then(|| if sigil == "@" { &name[..end] } else { INDIRECT })
        })
    }

    /// The functions each function of the IR calls. A call through a pointer
    /// is one to `INDIRECT`.
    fn calls(ir: &str) -> HashMap<&str, HashSet<&str>> {
        let mut calls: HashMap<&str, HashSet<&str>> = HashMap::new();
        let mut current = None;
        for line in ir.lines() {
            if line.starts_with("define ") {
                let name = line.split_once('@').and_then(|(_, rest)| rest.split('(').next());
                current = name;
                calls.entry(name.expect("a definition has a name")).or_default();
            } else if line == "}" {
                current = None;
            } else if let (Some(name), Some(target)) = (current, callee(line)) {
                calls.entry(name).or_default().insert(target);
            }
        }
        calls
    }

    const INDIRECT: &str = "a function pointer";

    /// Whether a call to a function the runtime doesn't define can come back as
    /// a panic: the unwinder's and `longjmp` do, and the Rust scheduler runs
    /// Flux code. The rest are libc's, and the replay tape's, which run none.
    fn raises_outside(name: &str) -> bool {
        name == INDIRECT
            || name == "_Unwind_ForcedUnwind"
            || name == "longjmp"
            || (name.starts_with("flux_") && !name.starts_with("flux_tape_"))
    }

    /// The calls from `name` down to one that raises.
    fn path_to_a_raise<'a>(
        name: &'a str,
        calls: &HashMap<&'a str, HashSet<&'a str>>,
        seen: &mut HashSet<&'a str>,
    ) -> Option<Vec<&'a str>> {
        let Some(callees) = calls.get(name) else {
            return raises_outside(name).then(|| vec![name]);
        };
        if !seen.insert(name) {
            return None;
        }
        callees.iter().find_map(|callee| {
            let mut path = path_to_a_raise(callee, calls, seen)?;
            path.insert(0, name);
            Some(path)
        })
    }

    /// @KI-394: a function that starts to panic, or to call one that does,
    /// has to leave the list.
    #[test]
    #[cfg_attr(windows, ignore = "Windows catches a panic with SEH, which runs no landing pads")]
    fn nothing_listed_as_never_raising_reaches_a_panic_ki394() {
        let Some(ir) = runtime_ir() else {
            eprintln!("skipped: no clang to read the runtime with");
            return;
        };
        let calls = calls(&ir);
        // The check is worth nothing if it can't see a panic.
        for name in ["flux_panic", "flux_parse_int", "flux_try", "flux_perform_direct"] {
            assert!(path_to_a_raise(name, &calls, &mut HashSet::new()).is_some(), "{name}");
        }
        let wrong: Vec<String> = NEVER_RAISES
            .iter()
            .filter_map(|&name| {
                if !calls.contains_key(name) {
                    return Some(format!("{name}: not in the runtime"));
                }
                path_to_a_raise(name, &calls, &mut HashSet::new()).map(|path| path.join(" > "))
            })
            .collect();
        assert!(wrong.is_empty(), "these can raise:\n{}", wrong.join("\n"));
    }

    #[test]
    fn the_list_is_sorted() {
        assert!(NEVER_RAISES.is_sorted());
    }

    /// The prelude writes its own declarations, so it could contradict the list.
    #[test]
    #[cfg_attr(windows, ignore = "every declaration is `nounwind` on Windows")]
    fn the_prelude_declares_nothing_else_nounwind_ki394() {
        let mut module = LlvmModule::new();
        crate::llvm::codegen::emit_prelude_and_arith(&mut module);
        crate::llvm::codegen::emit_closure_support(&mut module);
        crate::llvm::codegen::emit_free_shell_inline(&mut module);
        let wrong: Vec<&str> = module
            .declarations
            .iter()
            .filter(|decl| decl.attrs.iter().any(|attr| attr == NOUNWIND))
            .map(|decl| decl.name.0.as_str())
            .filter(|name| name.starts_with("flux_") && NEVER_RAISES.binary_search(name).is_err())
            .collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }
}
