//! Continuation-splitting pre-pass (Proposal 0162 Phase 3 slice 3b).
//!
//! For every `LirTerminator::Call` whose dst may be observed after a yield
//! (enabled by `FLUX_YIELD_CHECKS=1`), synthesize a fresh `LirFunction`
//! representing "the rest of the work after the call completes". That
//! synthesized function is then packaged as a closure and passed to
//! `flux_yield_extend` on the yield path (slice 3b-ii handles the LLVM wiring).
//!
//! The synthesized function's body is a slice of the parent. The resume
//! value arrives as its one param, named after the call's dst, and the
//! closure-entry wrapper loads the captures under their parent names. The
//! entry block takes a reference to each capture, then jumps to the `cont`
//! block. All CFG-reachable blocks from `cont` are copied in verbatim (SSA
//! ids stay unique because they were unique in the parent).
//!
//! Scope notes
//! -----------
//! - Only runs when `FLUX_YIELD_CHECKS=1` is set in the environment (same
//!   gate as slice 3a's emission).
//! - Leaves `Call.yield_cont = None` when the cont block has no successors
//!   reachable from entry, or only returns the call's result (a return
//!   tail, as `promote_tail_calls` finds them) — nothing to continue.
//! - Synthesized functions are queued again, so the calls copied into them
//!   are pointed at a continuation too: the one made for the call they copy.

use std::collections::{HashMap, HashSet};

use crate::core::FluxRep;
use crate::lir::liveness::{self, FunctionLiveness};
use crate::lir::{
    BlockId, CtorArm, HeldAcross, LirBlock, LirFnDebug, LirFnKind, LirFuncId, LirFunction,
    LirInstr, LirLoc, LirProgram, LirTerminator, LirVar, YieldCont,
};

/// The parent a lambda's continuation names: the debug information writes
/// it `<lambda file:line:col>`, from the continuation's `loc`.
pub(crate) const LAMBDA_PARENT: &str = "<lambda>";

/// Run the continuation-splitting pass, producing a new program with
/// synthesized continuation functions and `Call.yield_cont` populated.
///
/// No-op when `FLUX_YIELD_CHECKS` is unset (or set to `"0"`/empty) — matches
/// slice 3a's gating so default output is unchanged.
pub fn split_continuations(program: LirProgram) -> LirProgram {
    split_continuations_with_options(program, false)
}

pub fn split_continuations_with_options(mut program: LirProgram, force: bool) -> LirProgram {
    if !yield_checks_enabled() {
        return program;
    }

    // Slice 5-gate: programs with no yield sites need no splitting. Scan
    // upfront so we skip the worklist entirely for non-effect programs.
    let has_yield = program.functions.iter().any(|f| {
        f.blocks.iter().any(|b| {
            matches!(&b.terminator, LirTerminator::Call { kind, .. }
                if matches!(kind, crate::lir::CallKind::YieldTo))
        })
    });
    if !force && !has_yield {
        return program;
    }

    // Worklist over function indices so newly-synthesized continuation
    // functions get their own yield sites split recursively. Each iteration
    // processes one function's call sites and may append more functions to
    // the program; those new indices are added to the queue.
    let async_funcs = crate::lir::direct_async_func_ids(&program);
    let suspending_externs = program.suspending_extern_symbols.clone();
    let mut queue: std::collections::VecDeque<usize> = (0..program.functions.len()).collect();

    // A continuation is a copy of the blocks after its call, with the same
    // variables and the same plan, so a call copied into another continuation
    // continues exactly as the call it copies. Each call site of a function
    // the pass started with gets one continuation, shared by all its copies:
    // making new ones for every copy grew a chain of n calls to 2^n
    // functions (KI-132). A copy's blocks map back to that site by `origins`.
    let mut origins: HashMap<usize, Origin> = HashMap::new();
    let mut made: HashMap<(usize, BlockId), Option<YieldCont>> = HashMap::new();

    while let Some(func_idx) = queue.pop_front() {
        let sites =
            collect_call_sites(&program.functions[func_idx], &async_funcs, &suspending_externs);
        if sites.is_empty() {
            continue;
        }

        // Pre-compute liveness once per function; all call sites share it.
        let live = liveness::compute(&program.functions[func_idx]);

        for mut site in sites {
            let key = match origins.get(&func_idx) {
                Some(origin) => (origin.func, origin.blocks[&site.block_id]),
                None => (func_idx, site.block_id),
            };
            let cont = match made.get(&key) {
                Some(cont) => cont.clone(),
                None => {
                    // Attempt synthesis first so we only burn a synthetic id
                    // when the synthesis actually produces a function.
                    let cont = synthesize_continuation(&program, func_idx, &site, &live).map(
                        |(mut synthesized, captures, moved, boxed, blocks)| {
                            let synth_id = program.alloc_synthetic_func_id();
                            site.synth_id = synth_id;
                            synthesized.id = synth_id;

                            // Its own call sites are copies: queue it, so
                            // they are pointed at the continuations above.
                            let new_idx = program.functions.len();
                            program.push_function(synthesized);
                            queue.push_back(new_idx);
                            let blocks = blocks
                                .into_iter()
                                .map(|(new, old)| {
                                    let old = match origins.get(&func_idx) {
                                        Some(origin) => origin.blocks[&old],
                                        None => old,
                                    };
                                    (new, old)
                                })
                                .collect();
                            origins.insert(new_idx, Origin { func: key.0, blocks });
                            YieldCont { func: synth_id, captures, moved, boxed }
                        },
                    );
                    made.insert(key, cont.clone());
                    cont
                }
            };
            let Some(cont) = cont else {
                continue;
            };

            // Populate the Call's yield_cont pointer.
            let func = &mut program.functions[func_idx];
            let block = func
                .blocks
                .iter_mut()
                .find(|b| b.id == site.block_id)
                .expect("call site block disappeared");
            if let LirTerminator::Call { yield_cont, .. } = &mut block.terminator {
                *yield_cont = Some(cont);
            }
        }
    }

    program
}

/// Where a synthesized continuation's blocks came from: the function the
/// pass started with, and each copied block's id there.
struct Origin {
    func: usize,
    blocks: HashMap<BlockId, BlockId>,
}

/// True when the yield-based runtime is active (default). Mirrors
/// `emit_llvm::yield_checks_enabled` — intentionally duplicated so this
/// module stays feature-flag-agnostic at the type level. Opt out with
/// `FLUX_YIELD_CHECKS=0`.
fn yield_checks_enabled() -> bool {
    !matches!(std::env::var("FLUX_YIELD_CHECKS"), Ok(v) if v == "0")
}

/// A call site that needs a continuation function synthesized for it.
struct CallSite {
    block_id: BlockId,
    /// The `dst` var defined by the Call (bound in the cont block).
    dst: LirVar,
    /// The `cont` block id the Call branches to on normal completion.
    cont: BlockId,
    /// Fresh LirFuncId reserved for the synthesized continuation.
    synth_id: LirFuncId,
    /// What the frame holds across the call, when Aether planned it.
    held: Option<HeldAcross>,
}

fn collect_call_sites(
    func: &LirFunction,
    async_funcs: &std::collections::HashSet<LirFuncId>,
    suspending_externs: &std::collections::HashSet<String>,
) -> Vec<CallSite> {
    let mut sites = Vec::new();
    let return_tails = crate::lir::return_tail_blocks(func);
    for block in &func.blocks {
        if let LirTerminator::Call {
            dst, cont, kind, suppress_yield_check, yield_cont, held, ..
        } = &block.terminator
        {
            if *suppress_yield_check || yield_cont.is_some() {
                // Already populated (e.g., by a previous pass run) — skip.
                continue;
            }
            let may_yield = match kind {
                // @KI-238: a prompt passes on a yield its body can make,
                // and only a function a yield can reach has one.
                crate::lir::CallKind::Prompt => async_funcs.contains(&func.id),
                _ => {
                    crate::lir::call_kind_is_direct_async_in(kind, async_funcs, suspending_externs)
                }
            };
            if !may_yield {
                continue;
            }
            // @KI-241: a continuation that only returns the call's result
            // does nothing: on a yield the frame returns the callee's
            // sentinel, which is what it would return. Extended anyway, it
            // was one more pending frame per yield; a clause resuming as its
            // last act kept one per perform, so a loop of performs walked
            // all the earlier ones each turn. Only a call into Flux code is
            // skipped. A perform starts the chain and keeps its continuation,
            // even an empty one: a clause's `resume` is built from the chain,
            // and from an empty one there is none. A call to a C function
            // that suspends keeps its own too. A suspension in Flux code
            // reached only through skipped calls (a primop's, as
            // `Flow.Fs.read_file` makes) leaves a fiber no continuation,
            // which `flux_async_resume1` takes as the value itself.
            if matches!(
                kind,
                crate::lir::CallKind::Direct { .. }
                    | crate::lir::CallKind::DirectClosure { .. }
                    | crate::lir::CallKind::Indirect { .. }
                    | crate::lir::CallKind::Prompt
            ) && return_tails.contains(cont)
                && func.blocks.iter().any(|b| b.id == *cont && b.params == [*dst])
            {
                continue;
            }
            // We can't allocate the synth id here without &mut program; defer
            // to synthesize_continuation.
            sites.push(CallSite {
                block_id: block.id,
                dst: *dst,
                cont: *cont,
                synth_id: LirFuncId(u32::MAX), // placeholder, filled in below
                held: held.as_deref().cloned(),
            });
        }
    }
    sites
}

/// A synthesized continuation: `(function, live_capture_vars, moved, boxed,
/// blocks)`.
type Synthesized = (
    LirFunction,
    Vec<LirVar>,
    Vec<LirVar>,
    Vec<(LirVar, crate::core::RawKind)>,
    HashMap<BlockId, BlockId>,
);

/// Synthesize a continuation LirFunction for one call site. Returns
/// `(function, live_capture_vars, moved, boxed, blocks)`, where `moved` are
/// the frame's own references among the captures, `boxed` the raw words among
/// them, and `blocks` maps each copied
/// block's new id to its id in the parent, or `None` if the cont subgraph is
/// trivial enough that no synthesis is required.
fn synthesize_continuation(
    program: &LirProgram,
    func_idx: usize,
    site: &CallSite,
    live: &FunctionLiveness,
) -> Option<Synthesized> {
    let parent = &program.functions[func_idx];

    // The closure's capture set: live_in(cont) ∪ {dst}. `dst` is the Call's
    // result, which the cont block expects to have been bound. It becomes the
    // synthesized function's param, so the resume value arrives under its
    // name.
    let mut live_capture_set: Vec<LirVar> = live.live_in(site.cont).iter().copied().collect();
    if !live_capture_set.contains(&site.dst) {
        live_capture_set.push(site.dst);
    }
    // Deterministic order for stable emission + reproducible closure payloads.
    live_capture_set.sort_by_key(|v| v.0);

    // Collect all blocks CFG-reachable from `cont`. This is the "rest of the
    // function" we need to materialize inside the synthesized fn.
    let reachable = collect_reachable(parent, site.cont);
    // Trivial case: `cont` has no successors and contains no instrs — no work
    // to synthesize. Skip. (Also catches unreachable-code scenarios.)
    if reachable.is_empty() {
        return None;
    }

    // The synthesized function's layout follows the existing direct-capture
    // convention used by `emit_llvm` for nested closures with captures:
    //
    //   params       = [dst]                         (user-visible resume arg)
    //   capture_vars = [live_1, live_2, ...]          (sans dst; loaded from
    //                                                  the closure payload at
    //                                                  entry by the wrapper)
    //
    // By naming the resume parameter `dst` itself, the cont block's existing
    // uses of `dst` refer to the param directly — no Copy needed. Captures
    // retain their original LirVar ids, and the closure-entry wrapper
    // auto-loads them from the payload into those names.
    let capture_vars: Vec<LirVar> =
        live_capture_set.iter().copied().filter(|v| *v != site.dst).collect();

    // A closure holds uniform words, so a raw word reaches it boxed, under a
    // capture of its own. The entry unboxes it into the word the copied
    // blocks read; the closure keeps the box, so every resume reads it.
    // A raw Float (proposal 0210) is boxed as a Float; every other raw word,
    // a condition or a tag as well as an Int, as an Int.
    let raw = crate::lir::verify::raw_words(parent);
    let floats = crate::lir::verify::float_words(parent);
    let boxed: Vec<(LirVar, crate::core::RawKind)> = capture_vars
        .iter()
        .copied()
        .filter(|v| raw.contains(v))
        .map(|v| {
            let kind = if floats.contains(&v) {
                crate::core::RawKind::Float
            } else {
                crate::core::RawKind::Int
            };
            (v, kind)
        })
        .collect();
    let mut next_var = parent.next_var;
    let mut unboxes = Vec::new();
    let closure_vars: Vec<LirVar> = capture_vars
        .iter()
        .map(|&var| {
            let Some(&(_, kind)) = boxed.iter().find(|(boxed, _)| *boxed == var) else {
                return var;
            };
            let slot = LirVar(next_var);
            next_var += 1;
            unboxes.push(match kind {
                crate::core::RawKind::Int => {
                    LirInstr::UnboxInt { dst: var, val: slot, release: false }
                }
                crate::core::RawKind::Float => {
                    LirInstr::UnboxFloat { dst: var, val: slot, release: false }
                }
            });
            slot
        })
        .collect();
    let counted: Vec<LirVar> = capture_vars
        .iter()
        .copied()
        .filter(|v| !boxed.iter().any(|(boxed, _)| boxed == v))
        .collect();

    // The native emitter relies on the invariant `blocks[i].id == BlockId(i)`
    // — its per-function reachability walk indexes `blocks` by `BlockId.0`.
    // The reachable slice from the parent has sparse/non-zero ids (cont may
    // be BlockId(5), its successors might be BlockId(8), etc.). Remap every
    // copied block to a dense 0..N range, with the synthesized entry at id 0.
    //
    // Block-id remap: parent_id → new_dense_id.
    let mut id_remap: std::collections::HashMap<BlockId, BlockId> = Default::default();
    // Entry block gets id 0.
    id_remap.insert(BlockId(u32::MAX), BlockId(0)); // sentinel for entry
    let mut next_id = 1u32;
    // Copy the reachable blocks in a deterministic order (parent order),
    // assigning fresh dense ids.
    for block in &parent.blocks {
        if reachable.contains(&block.id) {
            id_remap.insert(block.id, BlockId(next_id));
            next_id += 1;
        }
    }

    // Entry block (id=0): take the references the frame held, then jump to
    // the remapped cont. The copied blocks follow the parent's plan for one
    // run, which releases them, and a multi-shot handler runs them once per
    // resume (0189 V4, audit M4). The closure keeps its own references.
    let (moved, copies) = frame_references(site.held.as_ref(), &counted);
    let entry_instrs: Vec<LirInstr> =
        unboxes.into_iter().chain(copies.into_iter().map(|val| LirInstr::Dup { val })).collect();
    let entry_block = LirBlock {
        locs: Vec::new(),
        term_loc: Default::default(),
        id: BlockId(0),
        params: Vec::new(),
        instrs: entry_instrs,
        terminator: LirTerminator::Jump(id_remap[&site.cont]),
    };

    let mut synth_blocks: Vec<LirBlock> = Vec::with_capacity(reachable.len() + 1);
    synth_blocks.push(entry_block);
    for block in &parent.blocks {
        if reachable.contains(&block.id) {
            let mut copied = block.clone();
            copied.id = id_remap[&block.id];
            remap_terminator(&mut copied.terminator, &id_remap);
            synth_blocks.push(copied);
        }
    }

    // `next_var` must stay above every LirVar used inside the slice so that
    // the synthesized function can allocate fresh vars if a later pass needs
    // to: the parent's own next_var, past the box slots taken above.

    let qualified_name = format!("{}$cont${}", parent.qualified_name, site.block_id.0);
    // To a debugger this is still the parent, resumed after the call.
    let debug = parent.debug.as_ref().map(|debug| {
        let parent_name = match &debug.kind {
            LirFnKind::Named(name) => name.clone(),
            // Named by its place, which the continuation keeps as `loc`.
            LirFnKind::Lambda => LAMBDA_PARENT.to_string(),
            LirFnKind::Resumed { parent, .. } => parent.clone(),
        };
        let after = parent
            .blocks
            .iter()
            .find(|block| block.id == site.block_id)
            .map_or(LirLoc::NONE, |block| block.term_loc);
        LirFnDebug {
            kind: LirFnKind::Resumed { parent: parent_name, after },
            loc: debug.loc,
            artificial: debug.artificial,
            // Its blocks keep the parent's variable ids, and their
            // locations its inlined lambdas.
            vars: debug.vars.clone(),
            inline_sites: debug.inline_sites.clone(),
        }
    });
    let raw_words = carried_raw_words(parent, &synth_blocks, &closure_vars, site.dst);
    let synthesized = LirFunction {
        debug,
        name: qualified_name.clone(),
        id: site.synth_id, // caller replaces with a real id after synthesis
        qualified_name,
        is_dict_def: false,
        params: vec![site.dst],
        blocks: synth_blocks,
        next_var,
        capture_vars: closure_vars,
        param_reps: vec![FluxRep::TaggedRep; 1],
        raw_words,
        raw_result: None,
        is_worker: false,
        result_rep: parent.result_rep,
    };

    // The captures stored in the closure payload must match `capture_vars`
    // (i.e. live vars minus `dst`). `dst` reaches the synth fn via its
    // `params[0]` slot, supplied by the closure-entry wrapper from args_ptr —
    // storing it into the payload would also require it to be live at the
    // call site, which isn't guaranteed (dst is only bound on the non-yield
    // return path).
    let blocks = id_remap
        .into_iter()
        .filter(|(old, _)| *old != BlockId(u32::MAX))
        .map(|(old, new)| (new, old))
        .collect();
    Some((synthesized, capture_vars, moved, boxed, blocks))
}

/// The frame's own references among `captures`, once per reference, and
/// what each resume copies: those again, as the rest of the frame releases
/// them. A value the frame only reads is read from the closure. Without
/// Aether's word on a capture, a resume copies it and the frame keeps its
/// own, which may leak but never releases a reference nobody holds.
fn frame_references(held: Option<&HeldAcross>, captures: &[LirVar]) -> (Vec<LirVar>, Vec<LirVar>) {
    let Some(held) = held else {
        return (Vec::new(), captures.to_vec());
    };
    let moved: Vec<LirVar> =
        held.owned.iter().copied().filter(|var| captures.contains(var)).collect();
    let unknown = captures
        .iter()
        .copied()
        .filter(|var| !held.owned.contains(var) && !held.lent.contains(var));
    let copies = moved.iter().copied().chain(unknown).collect();
    (moved, copies)
}

/// Rewrite a terminator's block-id references using `id_remap`. All
/// successor ids the parent referenced must appear in the map (they were
/// added when their respective blocks were emitted into the synthesized fn).
fn remap_terminator(
    term: &mut LirTerminator,
    id_remap: &std::collections::HashMap<BlockId, BlockId>,
) {
    let remap = |b: BlockId| *id_remap.get(&b).unwrap_or(&b);
    match term {
        LirTerminator::Return(_) | LirTerminator::TailCall { .. } | LirTerminator::Unreachable => {}
        LirTerminator::Jump(b) => *b = remap(*b),
        LirTerminator::Branch { then_block, else_block, .. } => {
            *then_block = remap(*then_block);
            *else_block = remap(*else_block);
        }
        LirTerminator::Switch { cases, default, .. } => {
            for (_, t) in cases.iter_mut() {
                *t = remap(*t);
            }
            *default = remap(*default);
        }
        LirTerminator::Call { cont, .. } => *cont = remap(*cont),
        LirTerminator::MatchCtor { arms, default, .. } => {
            for arm in arms.iter_mut() {
                arm.target = remap(arm.target);
            }
            *default = remap(*default);
        }
    }
}

/// Collect the set of BlockIds reachable from `start` by following successors
/// in `func`'s CFG.
fn collect_reachable(func: &LirFunction, start: BlockId) -> HashSet<BlockId> {
    let mut visited: HashSet<BlockId> = HashSet::new();
    let mut stack = vec![start];
    while let Some(bid) = stack.pop() {
        if !visited.insert(bid) {
            continue;
        }
        let Some(block) = func.blocks.iter().find(|b| b.id == bid) else {
            continue;
        };
        for succ in terminator_successors(&block.terminator) {
            stack.push(succ);
        }
    }
    visited
}

fn terminator_successors(term: &LirTerminator) -> Vec<BlockId> {
    match term {
        LirTerminator::Return(_) | LirTerminator::TailCall { .. } | LirTerminator::Unreachable => {
            Vec::new()
        }
        LirTerminator::Jump(b) => vec![*b],
        LirTerminator::Branch { then_block, else_block, .. } => vec![*then_block, *else_block],
        LirTerminator::Switch { cases, default, .. } => {
            let mut v: Vec<BlockId> = cases.iter().map(|(_, b)| *b).collect();
            v.push(*default);
            v
        }
        LirTerminator::Call { cont, .. } => vec![*cont],
        LirTerminator::MatchCtor { arms, default, .. } => {
            let mut v: Vec<BlockId> = arms.iter().map(|a: &CtorArm| a.target).collect();
            v.push(*default);
            v
        }
    }
}

/// The parent's raw words that the continuation's copied blocks define
/// themselves: a block parameter, an instruction's result, a call's, or a
/// field a `match` binds. The resume value and the captures reach the continuation through the closure,
/// as uniform words, so they are left out.
fn carried_raw_words(
    parent: &LirFunction,
    blocks: &[LirBlock],
    captures: &[LirVar],
    resume: LirVar,
) -> std::collections::HashMap<LirVar, crate::core::RawKind> {
    if parent.raw_words.is_empty() {
        return std::collections::HashMap::new();
    }
    let mut defined: std::collections::HashSet<LirVar> = std::collections::HashSet::new();
    for block in blocks {
        defined.extend(block.params.iter().copied());
        defined.extend(block.instrs.iter().filter_map(liveness::instr_def));
        match &block.terminator {
            LirTerminator::Call { dst, .. } => {
                defined.insert(*dst);
            }
            // @KI-337: a constructor's Float fields are raw in its cell.
            LirTerminator::MatchCtor { arms, .. } => {
                defined.extend(arms.iter().flat_map(|arm| arm.field_binders.iter().copied()));
            }
            _ => {}
        }
    }
    parent
        .raw_words
        .iter()
        .map(|(&var, &kind)| (var, kind))
        .filter(|(var, _)| defined.contains(var) && *var != resume && !captures.contains(var))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::RawKind;
    use crate::lir::{CallKind, CtorTag, LirBlock, LirFuncId, LirInstr, LirProgram};

    fn empty_function(id: u32, name: &str) -> LirFunction {
        LirFunction {
            debug: None,
            name: name.to_string(),
            id: LirFuncId(id),
            qualified_name: name.to_string(),
            is_dict_def: false,
            params: Vec::new(),
            blocks: Vec::new(),
            next_var: 0,
            capture_vars: Vec::new(),
            param_reps: Vec::new(),
            raw_words: std::collections::HashMap::new(),
            raw_result: None,
            is_worker: false,
            result_rep: FluxRep::TaggedRep,
        }
    }

    /// Build a trivial program: one function with one Call whose cont returns
    /// the call's dst. Verify that synthesize_continuation produces a fn
    /// whose entry block copies resume→dst and jumps to cont.
    #[test]
    fn synthesize_basic_continuation() {
        let mut program = LirProgram::new();
        let mut f = empty_function(0, "f");
        let v_func = LirVar(0);
        let v_dst = LirVar(1);
        f.params = vec![v_func];
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(0),
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Call {
                dst: v_dst,
                func: v_func,
                args: Vec::new(),
                cont: BlockId(1),
                kind: CallKind::Indirect { async_capable: false },
                suppress_yield_check: false,
                yield_cont: None,
                held: None,
            },
        });
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(1),
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Return(v_dst),
        });
        f.next_var = 2;
        program.push_function(f);

        // Simulate the public API by hand (yield_checks_enabled gates it, but
        // we call synthesize_continuation directly for test determinism).
        let func = &program.functions[0];
        let live = liveness::compute(func);
        let site = CallSite {
            block_id: BlockId(0),
            dst: v_dst,
            cont: BlockId(1),
            synth_id: LirFuncId(100),
            held: None,
        };
        let (synth, captures, _, _, _) = synthesize_continuation(&program, 0, &site, &live)
            .expect("synthesize should produce a function");

        // Capture set excludes dst (dst reaches the synth fn via its resume
        // param, not the closure payload). bb1 has no other live vars, so
        // the closure captures nothing.
        assert!(captures.is_empty());

        // Params = [dst] (the resume value arrives in the dst var directly).
        assert_eq!(synth.params, vec![v_dst]);
        // No extra captures since the only live var is dst.
        assert!(synth.capture_vars.is_empty());

        // Two blocks: synthesized entry + cloned bb1.
        assert_eq!(synth.blocks.len(), 2);
        let entry = &synth.blocks[0];
        assert!(matches!(entry.terminator, LirTerminator::Jump(BlockId(1))));
        // Entry instrs are empty — the resume value arrives via the param.
        assert!(entry.instrs.is_empty());
    }

    /// Program with no Call terminators: pass is a no-op.
    #[test]
    fn no_calls_no_synthesis() {
        let mut program = LirProgram::new();
        let mut f = empty_function(0, "f");
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(0),
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Return(LirVar(0)),
        });
        f.params = vec![LirVar(0)];
        f.next_var = 1;
        program.push_function(f);
        let before = program.functions.len();

        // Manually drive (skipping env gate).
        // Run the synthesis directly — no sites found → no changes.
        let sites = collect_call_sites(&program.functions[0], &HashSet::new(), &HashSet::new());
        assert!(sites.is_empty());
        assert_eq!(program.functions.len(), before);
    }

    /// A var other than dst that is live at cont becomes a capture, and the
    /// entry block takes a reference to it.
    #[test]
    fn extra_live_var_becomes_capture() {
        let mut program = LirProgram::new();
        let mut f = empty_function(0, "f");
        let v_func = LirVar(0);
        let v_arg = LirVar(1);
        let v_dst = LirVar(2);
        f.params = vec![v_func, v_arg];
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(0),
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Call {
                dst: v_dst,
                func: v_func,
                args: Vec::new(),
                cont: BlockId(1),
                kind: CallKind::Indirect { async_capable: false },
                suppress_yield_check: false,
                yield_cont: None,
                held: None,
            },
        });
        // bb1: uses v_arg (keeping it live through the call) + v_dst.
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(1),
            params: Vec::new(),
            instrs: vec![LirInstr::IAdd { dst: LirVar(3), a: v_arg, b: v_dst }],
            terminator: LirTerminator::Return(LirVar(3)),
        });
        f.next_var = 4;
        program.push_function(f);

        let live = liveness::compute(&program.functions[0]);
        let site = CallSite {
            block_id: BlockId(0),
            dst: v_dst,
            cont: BlockId(1),
            synth_id: LirFuncId(100),
            held: None,
        };
        let (synth, captures, moved, _, _) =
            synthesize_continuation(&program, 0, &site, &live).unwrap();
        // Lowering said nothing about what the frame holds: it keeps it all.
        assert!(moved.is_empty());

        // Closure captures exclude dst — only v_arg is live at the call site
        // (dst is defined by the Call, not used across it).
        assert_eq!(captures, vec![v_arg]);
        // Params = [dst] (resume value). Captures = [v_arg] (loaded from
        // closure payload at entry by the wrapper).
        assert_eq!(synth.params, vec![v_dst]);
        assert_eq!(synth.capture_vars, vec![v_arg]);
        // Each resume takes its own reference to each capture (0189 V4, audit M4).
        let entry = &synth.blocks[0];
        assert!(
            matches!(entry.instrs.as_slice(), [LirInstr::Dup { val }] if *val == v_arg),
            "{:?}",
            entry.instrs
        );
    }

    /// A raw Int the continuation's own blocks define stays raw there, and so
    /// does a captured one, which its entry unboxes. The resume value reaches
    /// it through the closure as a uniform word, so it is not carried.
    #[test]
    fn a_continuation_keeps_the_raw_words_its_blocks_define() {
        let mut program = LirProgram::new();
        let mut f = empty_function(0, "f");
        let [v_func, v_arg, v_dst, v_raw] = [0, 1, 2, 3].map(LirVar);
        f.params = vec![v_func, v_arg];
        let call = |dst, cont| LirTerminator::Call {
            dst,
            func: v_func,
            args: Vec::new(),
            cont: BlockId(cont),
            kind: CallKind::Indirect { async_capable: false },
            suppress_yield_check: false,
            yield_cont: None,
            held: None,
        };
        // A call's continuation block takes its result as its parameter.
        for (id, params, instrs, terminator) in [
            (0, Vec::new(), Vec::new(), call(v_dst, 1)),
            (1, vec![v_dst], Vec::new(), call(v_raw, 2)),
            (
                2,
                vec![v_raw],
                vec![LirInstr::IAdd { dst: LirVar(4), a: v_arg, b: v_raw }],
                LirTerminator::Return(v_dst),
            ),
        ] {
            f.blocks.push(LirBlock {
                locs: Vec::new(),
                term_loc: Default::default(),
                id: BlockId(id),
                params,
                instrs,
                terminator,
            });
        }
        f.raw_words = [v_arg, v_dst, v_raw].into_iter().map(|v| (v, RawKind::Int)).collect();
        f.next_var = 5;
        program.push_function(f);

        let live = liveness::compute(&program.functions[0]);
        let site = CallSite {
            block_id: BlockId(0),
            dst: v_dst,
            cont: BlockId(1),
            synth_id: LirFuncId(100),
            held: None,
        };
        let (synth, _, _, boxed, _) = synthesize_continuation(&program, 0, &site, &live).unwrap();
        assert_eq!(boxed, vec![(v_arg, RawKind::Int)]);
        assert_eq!(synth.capture_vars, vec![v_func, LirVar(5)]);
        let int = |v| (v, RawKind::Int);
        assert_eq!(synth.raw_words, [int(v_arg), int(v_raw)].into_iter().collect());
    }

    #[test]
    fn a_continuation_keeps_the_raw_fields_its_match_binds_ki337() {
        let mut program = LirProgram::new();
        let mut f = empty_function(0, "f");
        let [v_func, v_dst, v_name, v_field] = [0, 1, 2, 3].map(LirVar);
        f.params = vec![v_func];
        let call = LirTerminator::Call {
            dst: v_dst,
            func: v_func,
            args: Vec::new(),
            cont: BlockId(1),
            kind: CallKind::Indirect { async_capable: false },
            suppress_yield_check: false,
            yield_cont: None,
            held: None,
        };
        let matched = LirTerminator::MatchCtor {
            scrutinee: v_dst,
            arms: vec![CtorArm {
                tag: CtorTag::Named("Named".to_string()),
                field_binders: vec![v_name, v_field],
                target: BlockId(2),
            }],
            default: BlockId(2),
        };
        for (id, params, terminator) in [
            (0, Vec::new(), call),
            (1, vec![v_dst], matched),
            (2, Vec::new(), LirTerminator::Return(v_dst)),
        ] {
            f.blocks.push(LirBlock {
                locs: Vec::new(),
                term_loc: Default::default(),
                id: BlockId(id),
                params,
                instrs: Vec::new(),
                terminator,
            });
        }
        f.raw_words = [(v_field, RawKind::Float)].into_iter().collect();
        f.next_var = 4;
        program.push_function(f);

        let live = liveness::compute(&program.functions[0]);
        let site = CallSite {
            block_id: BlockId(0),
            dst: v_dst,
            cont: BlockId(1),
            synth_id: LirFuncId(100),
            held: None,
        };
        let (synth, ..) = synthesize_continuation(&program, 0, &site, &live).unwrap();
        assert_eq!(synth.raw_words, [(v_field, RawKind::Float)].into_iter().collect());
    }

    /// A raw word live across the call reaches the continuation boxed: the
    /// closure holds the box under a capture of its own, and the entry
    /// unboxes it into the word the copied blocks read. Nothing counts it.
    #[test]
    fn a_raw_capture_is_unboxed_at_the_continuations_entry() {
        let mut program = LirProgram::new();
        let mut f = empty_function(0, "f");
        let [v_func, v_word, v_dst, v_sum] = [0, 1, 2, 3].map(LirVar);
        f.params = vec![v_func, v_word];
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(0),
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Call {
                dst: v_dst,
                func: v_func,
                args: Vec::new(),
                cont: BlockId(1),
                kind: CallKind::Indirect { async_capable: true },
                suppress_yield_check: false,
                yield_cont: None,
                held: None,
            },
        });
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(1),
            params: Vec::new(),
            instrs: vec![
                LirInstr::IAdd { dst: v_sum, a: v_word, b: v_word },
                LirInstr::BoxInt { dst: LirVar(4), raw: v_sum },
            ],
            terminator: LirTerminator::Return(LirVar(4)),
        });
        f.raw_words = [(v_word, RawKind::Int)].into_iter().collect();
        f.next_var = 5;
        program.push_function(f);

        let live = liveness::compute(&program.functions[0]);
        let site = CallSite {
            block_id: BlockId(0),
            dst: v_dst,
            cont: BlockId(1),
            synth_id: LirFuncId(100),
            held: None,
        };
        let (synth, captures, moved, _, _) =
            synthesize_continuation(&program, 0, &site, &live).unwrap();
        // The frame stores the word; the closure's slot is a box of it.
        assert_eq!(captures, vec![v_word]);
        assert!(moved.is_empty());
        let boxed = synth.capture_vars[0];
        assert!(boxed.0 >= 5, "a fresh capture: {:?}", synth.capture_vars);
        assert!(synth.next_var > boxed.0);
        let entry = &synth.blocks[0].instrs;
        assert!(
            entry.iter().any(|instr| matches!(
                instr,
                LirInstr::UnboxInt { dst, val, release: false } if *dst == v_word && *val == boxed
            )),
            "{entry:?}"
        );
        assert!(
            !entry.iter().any(
                |instr| matches!(instr, LirInstr::Dup { val } if *val == v_word || *val == boxed)
            ),
            "{entry:?}"
        );
    }

    /// A capture the frame owns moves into the continuation, and each resume
    /// copies it; one it only reads is read from the closure. A capture
    /// lowering made on its own is copied and kept, as before.
    #[test]
    fn a_resume_copies_what_the_frame_owned() {
        let mut program = LirProgram::new();
        let mut f = empty_function(0, "f");
        let [v_func, v_own, v_lent, v_tmp, v_dst] = [0, 1, 2, 3, 4].map(LirVar);
        f.params = vec![v_func, v_own, v_lent, v_tmp];
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(0),
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Call {
                dst: v_dst,
                func: v_func,
                args: Vec::new(),
                cont: BlockId(1),
                kind: CallKind::Indirect { async_capable: true },
                suppress_yield_check: false,
                yield_cont: None,
                held: None,
            },
        });
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(1),
            params: Vec::new(),
            instrs: vec![
                LirInstr::IAdd { dst: LirVar(5), a: v_own, b: v_lent },
                LirInstr::IAdd { dst: LirVar(6), a: v_tmp, b: v_dst },
            ],
            terminator: LirTerminator::Return(LirVar(6)),
        });
        f.next_var = 7;
        program.push_function(f);

        let live = liveness::compute(&program.functions[0]);
        let site = CallSite {
            block_id: BlockId(0),
            dst: v_dst,
            cont: BlockId(1),
            synth_id: LirFuncId(100),
            held: Some(HeldAcross { owned: vec![v_own], lent: vec![v_lent], scoped: Vec::new() }),
        };
        let (synth, captures, moved, _, _) =
            synthesize_continuation(&program, 0, &site, &live).unwrap();

        assert_eq!(captures, vec![v_own, v_lent, v_tmp]);
        assert_eq!(moved, vec![v_own]);
        let copied: Vec<LirVar> = synth.blocks[0]
            .instrs
            .iter()
            .map(|instr| match instr {
                LirInstr::Dup { val } => *val,
                other => panic!("entry block: {other:?}"),
            })
            .collect();
        assert_eq!(copied, vec![v_own, v_tmp]);
    }

    #[test]
    fn suppressed_calls_are_not_split() {
        let mut f = empty_function(0, "f");
        let v_func = LirVar(0);
        let v_dst = LirVar(1);
        f.params = vec![v_func];
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(0),
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Call {
                dst: v_dst,
                func: v_func,
                args: Vec::new(),
                cont: BlockId(1),
                kind: CallKind::Indirect { async_capable: false },
                suppress_yield_check: true,
                yield_cont: None,
                held: None,
            },
        });
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(1),
            params: vec![v_dst],
            instrs: Vec::new(),
            terminator: LirTerminator::Return(v_dst),
        });

        assert!(collect_call_sites(&f, &HashSet::new(), &HashSet::new()).is_empty());
    }

    /// Each call's continuation copies the calls after it. A copy of a call
    /// site shares the continuation made for the site it copies: making new
    /// ones for every copy grew a chain of n calls to 2^n functions (KI-132).
    #[test]
    fn a_chain_of_suspending_calls_makes_one_continuation_per_call() {
        let n = 10u32;
        let mut program = LirProgram::new();
        program.suspending_extern_symbols.insert("s".to_string());
        let mut f = empty_function(0, "f");
        let v_func = LirVar(0);
        f.params = vec![v_func];
        for i in 0..n {
            f.blocks.push(LirBlock {
                locs: Vec::new(),
                term_loc: Default::default(),
                id: BlockId(i),
                params: Vec::new(),
                instrs: Vec::new(),
                terminator: LirTerminator::Call {
                    dst: LirVar(i + 1),
                    func: v_func,
                    args: Vec::new(),
                    cont: BlockId(i + 1),
                    kind: CallKind::DirectExtern { symbol: "s".to_string() },
                    suppress_yield_check: false,
                    yield_cont: None,
                    held: None,
                },
            });
        }
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(n),
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Return(LirVar(n)),
        });
        f.next_var = n + 1;
        program.push_function(f);

        let program = split_continuations_with_options(program, true);
        assert_eq!(program.functions.len(), 1 + n as usize);

        let cont_of = |func: &LirFunction, dst: LirVar| {
            func.blocks.iter().find_map(|block| match &block.terminator {
                LirTerminator::Call { dst: d, yield_cont, .. } if *d == dst => {
                    yield_cont.as_ref().map(|cont| cont.func)
                }
                _ => None,
            })
        };
        let parent = &program.functions[0];
        let after_first = cont_of(parent, LirVar(1)).expect("first call is split");
        let first_cont = program
            .functions
            .iter()
            .find(|func| func.id == after_first)
            .expect("first call's continuation");
        assert_eq!(cont_of(first_cont, LirVar(2)), cont_of(parent, LirVar(2)));
    }

    #[test]
    fn non_async_calls_are_not_split() {
        let mut f = empty_function(0, "f");
        let v_func = LirVar(0);
        let v_dst = LirVar(1);
        f.params = vec![v_func];
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(0),
            params: Vec::new(),
            instrs: Vec::new(),
            terminator: LirTerminator::Call {
                dst: v_dst,
                func: v_func,
                args: Vec::new(),
                cont: BlockId(1),
                kind: CallKind::Indirect { async_capable: false },
                suppress_yield_check: false,
                yield_cont: None,
                held: None,
            },
        });
        f.blocks.push(LirBlock {
            locs: Vec::new(),
            term_loc: Default::default(),
            id: BlockId(1),
            params: vec![v_dst],
            instrs: Vec::new(),
            terminator: LirTerminator::Return(v_dst),
        });

        assert!(collect_call_sites(&f, &HashSet::new(), &HashSet::new()).is_empty());
    }

    /// `clause(resume) { %1 = call(kind) resume(); bb1(%1): <cont_instrs>; ret %1 }`.
    fn call_then_return(kind: CallKind, cont_instrs: Vec<LirInstr>) -> LirFunction {
        let mut f = empty_function(0, "clause");
        let [v_resume, v_dst] = [0, 1].map(LirVar);
        f.params = vec![v_resume];
        for (id, params, instrs, terminator) in [
            (
                0,
                Vec::new(),
                Vec::new(),
                LirTerminator::Call {
                    dst: v_dst,
                    func: v_resume,
                    args: Vec::new(),
                    cont: BlockId(1),
                    kind,
                    suppress_yield_check: false,
                    yield_cont: None,
                    held: None,
                },
            ),
            (1, vec![v_dst], cont_instrs, LirTerminator::Return(v_dst)),
        ] {
            f.blocks.push(LirBlock {
                locs: Vec::new(),
                term_loc: Default::default(),
                id: BlockId(id),
                params,
                instrs,
                terminator,
            });
        }
        f.next_var = 2;
        f
    }

    /// A call that may yield, whose continuation only returns its result,
    /// needs no continuation: on a yield the frame returns the callee's
    /// sentinel, which is what the continuation would return. A clause that
    /// resumes as its last act is such a call, and its continuation, kept
    /// once per perform, made a loop of performs quadratic (KI-241). One
    /// whose continuation does work still gets one.
    #[test]
    fn a_call_whose_continuation_only_returns_its_result_gets_none_ki241() {
        let sites_with = |cont_instrs: Vec<LirInstr>| {
            let f = call_then_return(CallKind::Indirect { async_capable: true }, cont_instrs);
            collect_call_sites(&f, &HashSet::new(), &HashSet::new()).len()
        };
        assert_eq!(sites_with(Vec::new()), 0);
        assert_eq!(sites_with(vec![LirInstr::Drop { val: LirVar(0) }]), 1);
    }

    /// A perform starts the chain of continuations, so it keeps its own even
    /// when that only returns: a clause's `resume` is built from the chain,
    /// and from an empty one there is none. A call to a C function that
    /// suspends keeps its own too (KI-241).
    #[test]
    fn a_call_that_starts_the_chain_keeps_a_continuation_that_only_returns_ki241() {
        let perform = call_then_return(CallKind::YieldTo, Vec::new());
        assert_eq!(collect_call_sites(&perform, &HashSet::new(), &HashSet::new()).len(), 1);

        let symbol = "flux_suspends".to_string();
        let suspending =
            call_then_return(CallKind::DirectExtern { symbol: symbol.clone() }, Vec::new());
        let externs: HashSet<String> = [symbol].into_iter().collect();
        assert_eq!(collect_call_sites(&suspending, &HashSet::new(), &externs).len(), 1);
    }
}
