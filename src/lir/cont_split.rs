//! Continuation-splitting pre-pass (Proposal 0162 Phase 3 slice 3b).
//!
//! For every `LirTerminator::Call` whose dst may be observed after a yield
//! (enabled by `FLUX_YIELD_CHECKS=1`), synthesize a fresh `LirFunction`
//! representing "the rest of the work after the call completes". That
//! synthesized function is then packaged as a closure and passed to
//! `flux_yield_extend` on the yield path (slice 3b-ii handles the LLVM wiring).
//!
//! Each call gets two functions:
//!
//! - the **body**, `f$cont$N$body(captures.., result)`, called directly. It
//!   copies the blocks from the call's `cont` block up to where the next call
//!   that may suspend returns, and tail calls that call's body there. (SSA ids
//!   stay unique because they were unique in the parent.)
//! - the **entry**, `f$cont$N`, which the closure points at. The resume value
//!   is its one param, and the closure-entry wrapper loads the captures. It
//!   unboxes the raw ones, takes a reference to those the frame owned, and
//!   tail calls the body.
//!
//! The parent keeps its own code, so a run that never suspends calls neither.
//! When every continuation held all the code after its call, n calls in a row
//! wrote the last piece n + 1 times.
//!
//! Scope notes
//! -----------
//! - Only runs when `FLUX_YIELD_CHECKS=1` is set in the environment (same
//!   gate as slice 3a's emission).
//! - Leaves `Call.yield_cont = None` when the cont block only returns the
//!   call's result (a return tail, as `promote_tail_calls` finds them):
//!   there is nothing to continue.
//! - A call copied into a body has the same code after it, the same variables
//!   live and the same plan as the call it copies, so it shares that call's
//!   continuation (KI-132).
//! - A block that two calls reach with no other such call before it is still
//!   copied into both bodies.
//! - LIR has no loops, so a chain of bodies ends.

use std::collections::{HashMap, HashSet};

use crate::core::{FluxRep, RawKind};
use crate::lir::liveness::{self, FunctionLiveness};
use crate::lir::{
    BlockId, CtorArm, HeldAcross, LirBlock, LirConst, LirFnDebug, LirFnKind, LirFuncId,
    LirFunction, LirInstr, LirLoc, LirProgram, LirTerminator, LirVar, YieldCont,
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
    split_continuations_with_options(program, false, true)
}

/// `share` lets a body jump to the next one. Without it each body holds all of
/// the code after its call, as a debugger that steps over a line needs: it
/// would step over the jump and everything behind it.
pub fn split_continuations_with_options(
    mut program: LirProgram,
    force: bool,
    share: bool,
) -> LirProgram {
    if !yield_checks_enabled() {
        return program;
    }

    // Slice 5-gate: programs with no yield sites need no splitting. Scan
    // upfront so we skip the pass entirely for non-effect programs.
    let has_yield = program.functions.iter().any(|f| {
        f.blocks.iter().any(|b| {
            matches!(&b.terminator, LirTerminator::Call { kind, .. }
                if matches!(kind, crate::lir::CallKind::YieldTo))
        })
    });
    if !force && !has_yield {
        return program;
    }

    let async_funcs = crate::lir::direct_async_func_ids(&program);
    let suspending_externs = program.suspending_extern_symbols.clone();

    for func_idx in 0..program.functions.len() {
        let sites =
            collect_call_sites(&program.functions[func_idx], &async_funcs, &suspending_externs);
        if sites.is_empty() {
            continue;
        }

        // Every site's continuation is named first: a body refers to the ones
        // after it.
        let live = liveness::compute(&program.functions[func_idx]);
        let raw = crate::lir::verify::raw_words(&program.functions[func_idx]);
        let floats = crate::lir::verify::float_words(&program.functions[func_idx]);
        let conts: HashMap<BlockId, Continuation> = sites
            .iter()
            .map(|site| {
                let entry = program.alloc_synthetic_func_id();
                let body = program.alloc_synthetic_func_id();
                (site.block_id, plan_continuation(site, &live, &raw, &floats, entry, body))
            })
            .collect();

        for site in &sites {
            let parent = &program.functions[func_idx];
            let cont = &conts[&site.block_id];
            let body = synthesize_body(parent, site, cont, &conts, share);
            let entry = synthesize_entry(parent, site, cont);
            program.push_function(entry);
            program.push_function(body);
        }

        for block in &mut program.functions[func_idx].blocks {
            if let Some(cont) = conts.get(&block.id)
                && let LirTerminator::Call { yield_cont, .. } = &mut block.terminator
            {
                *yield_cont = Some(cont.yield_cont.clone());
            }
        }
    }

    program
}

/// What a call that may suspend continues with.
struct Continuation {
    /// Points at the entry.
    yield_cont: YieldCont,
    body: LirFuncId,
    /// What each resume takes a reference to.
    copies: Vec<LirVar>,
    /// The call's result, the body's last argument after the captures.
    result: LirVar,
}

impl Continuation {
    /// Goes on in the body, with the captures and the result under the
    /// parent's names. The frame's references go with them. A direct call
    /// doesn't read `callee`.
    fn jump(&self, callee: LirVar) -> LirTerminator {
        let args = self.yield_cont.captures.iter().copied().chain([self.result]).collect();
        LirTerminator::TailCall {
            func: callee,
            args,
            kind: crate::lir::CallKind::Direct { func_id: self.body },
        }
    }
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
            sites.push(CallSite {
                block_id: block.id,
                dst: *dst,
                cont: *cont,
                held: held.as_deref().cloned(),
            });
        }
    }
    sites
}

/// Decides what the continuation of `site` captures, and names its entry and
/// its body.
fn plan_continuation(
    site: &CallSite,
    live: &FunctionLiveness,
    raw: &HashSet<LirVar>,
    floats: &HashSet<LirVar>,
    entry: LirFuncId,
    body: LirFuncId,
) -> Continuation {
    // What the code after the call reads, but for the call's result, which
    // only exists once the call returns: it is the resume value.
    let mut captures: Vec<LirVar> =
        live.live_in(site.cont).iter().copied().filter(|var| *var != site.dst).collect();
    // Deterministic order for stable emission + reproducible closure payloads.
    captures.sort_by_key(|v| v.0);

    // A closure holds uniform words, so a raw word reaches it boxed. A raw
    // Float (proposal 0210) is boxed as a Float; every other raw word, a
    // condition or a tag as well as an Int, as an Int.
    let boxed: Vec<(LirVar, RawKind)> = captures
        .iter()
        .copied()
        .filter(|v| raw.contains(v))
        .map(|v| (v, if floats.contains(&v) { RawKind::Float } else { RawKind::Int }))
        .collect();
    let counted: Vec<LirVar> =
        captures.iter().copied().filter(|v| !boxed.iter().any(|(boxed, _)| boxed == v)).collect();
    let (moved, copies) = frame_references(site.held.as_ref(), &counted);
    Continuation {
        yield_cont: YieldCont { func: entry, captures, moved, boxed },
        body,
        copies,
        result: site.dst,
    }
}

/// The function the closure points at: it makes of the closure what the
/// frame held, and goes on in the body.
fn synthesize_entry(parent: &LirFunction, site: &CallSite, cont: &Continuation) -> LirFunction {
    let YieldCont { func, captures, boxed, .. } = &cont.yield_cont;
    let mut next_var = parent.next_var;
    let mut fresh = || {
        let var = LirVar(next_var);
        next_var += 1;
        var
    };

    // A box arrives under a name of its own. The entry unboxes it into the
    // word the body reads; the closure keeps the box, so every resume reads it.
    let mut instrs = Vec::new();
    let capture_vars: Vec<LirVar> = captures
        .iter()
        .map(|&var| {
            let Some(&(_, kind)) = boxed.iter().find(|(boxed, _)| *boxed == var) else {
                return var;
            };
            let slot = fresh();
            instrs.push(match kind {
                RawKind::Int => LirInstr::UnboxInt { dst: var, val: slot, release: false },
                RawKind::Float => LirInstr::UnboxFloat { dst: var, val: slot, release: false },
            });
            slot
        })
        .collect();

    // Take the references the frame held. The body follows the parent's plan
    // for one run, which releases them, and a multi-shot handler runs it once
    // per resume (0189 V4, audit M4). The closure keeps its own references.
    instrs.extend(cont.copies.iter().map(|&val| LirInstr::Dup { val }));
    let callee = fresh();
    instrs.push(LirInstr::Const { dst: callee, value: LirConst::None });

    let name = format!("{}$cont${}", parent.qualified_name, site.block_id.0);
    LirFunction {
        // To a debugger this is still the parent, resumed after the call: it
        // names a suspended frame by its closure. With no line of its own, it
        // isn't shown while the body runs.
        debug: resumed_debug(parent, site),
        name: name.clone(),
        id: *func,
        qualified_name: name,
        is_dict_def: false,
        params: vec![site.dst],
        blocks: vec![LirBlock {
            locs: Vec::new(),
            term_loc: LirLoc::NONE,
            id: BlockId(0),
            params: Vec::new(),
            instrs,
            terminator: cont.jump(callee),
        }],
        next_var,
        capture_vars,
        param_reps: vec![FluxRep::TaggedRep],
        raw_words: HashMap::new(),
        raw_result: None,
        is_worker: false,
        result_rep: parent.result_rep,
    }
}

/// The rest of `parent` after `site`'s call. With `share` it ends where the
/// next call in `conts` returns, and that call's body does the rest.
///
/// What is owned, lent or raw at that point is the same whether the parent or
/// this copy gets there, so the jump passes the captures as they are.
fn synthesize_body(
    parent: &LirFunction,
    site: &CallSite,
    cont: &Continuation,
    conts: &HashMap<BlockId, Continuation>,
    share: bool,
) -> LirFunction {
    let ends_here = |block: &LirBlock| share && conts.contains_key(&block.id);
    let reachable = collect_reachable(parent, site.cont, &ends_here);

    // The native emitter relies on the invariant `blocks[i].id == BlockId(i)`
    // — its per-function reachability walk indexes `blocks` by `BlockId.0`.
    // The slice of the parent has sparse ids, so the copied blocks get dense
    // ones in the parent's order, after the new entry block at id 0.
    let id_remap: HashMap<BlockId, BlockId> = parent
        .blocks
        .iter()
        .filter(|block| reachable.contains(&block.id))
        .zip(1..)
        .map(|(block, id)| (block.id, BlockId(id)))
        .collect();

    let mut next_var = parent.next_var;
    let block = |id: usize, instrs, terminator| LirBlock {
        locs: Vec::new(),
        term_loc: LirLoc::NONE,
        id: BlockId(id as u32),
        params: Vec::new(),
        instrs,
        terminator,
    };
    let mut blocks = vec![block(0, Vec::new(), LirTerminator::Jump(id_remap[&site.cont]))];
    let mut jumps = Vec::new();
    for original in parent.blocks.iter().filter(|block| reachable.contains(&block.id)) {
        let mut copied = original.clone();
        copied.id = id_remap[&original.id];
        remap_terminator(&mut copied.terminator, &id_remap);
        if let Some(next) = conts.get(&original.id)
            && let LirTerminator::Call { cont, yield_cont, .. } = &mut copied.terminator
        {
            // @KI-402: every copied call that can suspend goes on in the
            // parent's continuation, a prompt too: the copy isn't in
            // `async_funcs`, so looking for its calls again misses the prompt.
            *yield_cont = Some(next.yield_cont.clone());
            if share {
                let id = id_remap.len() + 1 + jumps.len();
                *cont = BlockId(id as u32);
                let callee = LirVar(next_var);
                next_var += 1;
                let no_callee = LirInstr::Const { dst: callee, value: LirConst::None };
                jumps.push((id, no_callee, next.jump(callee)));
            }
        }
        blocks.push(copied);
    }
    blocks.extend(jumps.into_iter().map(|(id, instr, jump)| block(id, vec![instr], jump)));

    let YieldCont { captures, boxed, .. } = &cont.yield_cont;
    let raw_kind = |var: &LirVar| boxed.iter().find(|(boxed, _)| boxed == var).map(|b| b.1);
    let mut raw_words = carried_raw_words(parent, &blocks, captures, site.dst);
    raw_words.extend(boxed.iter().copied());
    let name = format!("{}$cont${}$body", parent.qualified_name, site.block_id.0);
    LirFunction {
        debug: resumed_debug(parent, site),
        name: name.clone(),
        id: cont.body,
        qualified_name: name,
        is_dict_def: false,
        params: captures.iter().copied().chain([site.dst]).collect(),
        blocks,
        next_var,
        capture_vars: Vec::new(),
        param_reps: captures
            .iter()
            .map(|var| raw_kind(var).map_or(FluxRep::TaggedRep, RawKind::rep))
            .chain([FluxRep::TaggedRep])
            .collect(),
        raw_words,
        raw_result: None,
        is_worker: true,
        result_rep: parent.result_rep,
    }
}

/// To a debugger a continuation is still `parent`, resumed after the call.
fn resumed_debug(parent: &LirFunction, site: &CallSite) -> Option<LirFnDebug> {
    let debug = parent.debug.as_ref()?;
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
    Some(LirFnDebug {
        kind: LirFnKind::Resumed { parent: parent_name, after },
        loc: debug.loc,
        artificial: debug.artificial,
        // Its blocks keep the parent's variable ids, and their locations its
        // inlined lambdas.
        vars: debug.vars.clone(),
        inline_sites: debug.inline_sites.clone(),
    })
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

/// The blocks reachable from `start` in `func`'s CFG, going no further than a
/// block that `ends_here`.
fn collect_reachable(
    func: &LirFunction,
    start: BlockId,
    ends_here: &impl Fn(&LirBlock) -> bool,
) -> HashSet<BlockId> {
    let mut visited: HashSet<BlockId> = HashSet::new();
    let mut stack = vec![start];
    while let Some(bid) = stack.pop() {
        if !visited.insert(bid) {
            continue;
        }
        let Some(block) = func.blocks.iter().find(|b| b.id == bid) else {
            continue;
        };
        if !ends_here(block) {
            stack.extend(terminator_successors(&block.terminator));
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
/// field a `match` binds. The resume value and the captures are parameters,
/// so they are left out.
fn carried_raw_words(
    parent: &LirFunction,
    blocks: &[LirBlock],
    captures: &[LirVar],
    resume: LirVar,
) -> HashMap<LirVar, RawKind> {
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

    /// What `site`, the only call in `func` that suspends, continues with, and
    /// the entry and the body made for it.
    fn continue_after(
        func: &LirFunction,
        site: &CallSite,
    ) -> (Continuation, LirFunction, LirFunction) {
        let plan = || {
            plan_continuation(
                site,
                &liveness::compute(func),
                &crate::lir::verify::raw_words(func),
                &crate::lir::verify::float_words(func),
                LirFuncId(100),
                LirFuncId(101),
            )
        };
        let cont = plan();
        let conts = HashMap::from([(site.block_id, plan())]);
        let entry = synthesize_entry(func, site, &cont);
        let body = synthesize_body(func, site, &cont, &conts, true);
        (cont, entry, body)
    }

    /// An entry's instructions but for the last, the callee its jump doesn't
    /// read.
    fn entry_work(entry: &LirFunction) -> &[LirInstr] {
        let (last, rest) = entry.blocks[0].instrs.split_last().expect("an entry names a callee");
        assert!(matches!(last, LirInstr::Const { value: LirConst::None, .. }), "{last:?}");
        rest
    }

    /// One function with one call, whose result it returns: the entry goes on
    /// in the body, which starts at the block the call continues in.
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

        let func = &program.functions[0];
        let site = CallSite { block_id: BlockId(0), dst: v_dst, cont: BlockId(1), held: None };
        let (cont, entry, body) = continue_after(func, &site);

        // The result isn't captured: it is the resume value, the one param.
        assert!(cont.yield_cont.captures.is_empty());
        assert!(entry.capture_vars.is_empty());
        assert_eq!(entry.params, vec![v_dst]);
        // The entry has nothing to unbox or copy, and goes on in the body.
        assert!(entry_work(&entry).is_empty());
        assert!(matches!(&entry.blocks[0].terminator,
            LirTerminator::TailCall { args, kind: CallKind::Direct { func_id }, .. }
                if *args == [v_dst] && *func_id == body.id));

        // Two blocks: the body's own first one and the copy of bb1.
        assert_eq!(body.params, vec![v_dst]);
        assert_eq!(body.blocks.len(), 2);
        assert!(body.blocks[0].instrs.is_empty());
        assert!(matches!(body.blocks[0].terminator, LirTerminator::Jump(BlockId(1))));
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

        let func = &program.functions[0];
        let site = CallSite { block_id: BlockId(0), dst: v_dst, cont: BlockId(1), held: None };
        let (cont, entry, body) = continue_after(func, &site);
        // Lowering said nothing about what the frame holds: it keeps it all.
        assert!(cont.yield_cont.moved.is_empty());

        // Only v_arg is live across the call. The closure's wrapper loads it
        // for the entry, which passes it on to the body.
        assert_eq!(cont.yield_cont.captures, vec![v_arg]);
        assert_eq!(entry.params, vec![v_dst]);
        assert_eq!(entry.capture_vars, vec![v_arg]);
        assert_eq!(body.params, vec![v_arg, v_dst]);
        assert!(body.capture_vars.is_empty());
        // Each resume takes its own reference to each capture (0189 V4, audit M4).
        assert!(
            matches!(entry_work(&entry), [LirInstr::Dup { val }] if *val == v_arg),
            "{:?}",
            entry.blocks[0].instrs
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

        let func = &program.functions[0];
        let site = CallSite { block_id: BlockId(0), dst: v_dst, cont: BlockId(1), held: None };
        let (cont, entry, body) = continue_after(func, &site);
        assert_eq!(cont.yield_cont.boxed, vec![(v_arg, RawKind::Int)]);
        assert_eq!(entry.capture_vars, vec![v_func, LirVar(5)]);
        assert_eq!(body.params, vec![v_func, v_arg, v_dst]);
        assert_eq!(
            body.param_reps,
            vec![FluxRep::TaggedRep, RawKind::Int.rep(), FluxRep::TaggedRep]
        );
        let int = |v| (v, RawKind::Int);
        assert_eq!(body.raw_words, [int(v_arg), int(v_raw)].into_iter().collect());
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

        let func = &program.functions[0];
        let site = CallSite { block_id: BlockId(0), dst: v_dst, cont: BlockId(1), held: None };
        let (_, _, body) = continue_after(func, &site);
        assert_eq!(body.raw_words, [(v_field, RawKind::Float)].into_iter().collect());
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

        let func = &program.functions[0];
        let site = CallSite { block_id: BlockId(0), dst: v_dst, cont: BlockId(1), held: None };
        let (cont, entry, _) = continue_after(func, &site);
        // The frame stores the word; the closure's slot is a box of it.
        assert_eq!(cont.yield_cont.captures, vec![v_word]);
        assert!(cont.yield_cont.moved.is_empty());
        let boxed = entry.capture_vars[0];
        assert!(boxed.0 >= 5, "a fresh capture: {:?}", entry.capture_vars);
        assert!(entry.next_var > boxed.0);
        let entry = entry_work(&entry);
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

        let func = &program.functions[0];
        let site = CallSite {
            block_id: BlockId(0),
            dst: v_dst,
            cont: BlockId(1),
            held: Some(HeldAcross { owned: vec![v_own], lent: vec![v_lent], scoped: Vec::new() }),
        };
        let (cont, entry, body) = continue_after(func, &site);

        assert_eq!(cont.yield_cont.captures, vec![v_own, v_lent, v_tmp]);
        assert_eq!(cont.yield_cont.moved, vec![v_own]);
        // Only the entry copies: a body reached from the one before it already
        // holds the frame's references.
        assert!(!body.blocks[0].instrs.iter().any(|i| matches!(i, LirInstr::Dup { .. })));
        let copied: Vec<LirVar> = entry_work(&entry)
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

    /// `f(v) { %1 = s(); %2 = s(); ... %n = s(); ret %n }`, where `s` suspends.
    fn chain_of_suspending_calls(n: u32) -> LirProgram {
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

        program
    }

    /// A copy of a call shares the continuation made for the call it copies:
    /// making new ones for every copy grew a chain of n calls to 2^n functions
    /// (KI-132).
    #[test]
    fn a_chain_of_suspending_calls_makes_one_continuation_per_call() {
        let n = 10u32;
        let program = chain_of_suspending_calls(n);
        let program = split_continuations_with_options(program, true, true);
        assert_eq!(program.functions.len(), 1 + 2 * n as usize, "an entry and a body per call");

        let parent = &program.functions[0];
        for call in 2..=n {
            let own = yield_cont_of(parent, LirVar(call)).expect("every call is split");
            let before = body_after(&program, LirVar(call - 1));
            let copy = yield_cont_of(before, LirVar(call)).expect("a copied call is split");
            assert_eq!(copy.func, own.func);

            // The body before it ends by passing the next one what a closure
            // would hold, in the order its parameters have.
            let next = body_after(&program, LirVar(call));
            let jumps: Vec<&Vec<LirVar>> = before
                .blocks
                .iter()
                .filter_map(|block| match &block.terminator {
                    LirTerminator::TailCall {
                        args, kind: CallKind::Direct { func_id }, ..
                    } if *func_id == next.id => Some(args),
                    _ => None,
                })
                .collect();
            assert_eq!(jumps, [&next.params]);
            let held: Vec<LirVar> = own.captures.iter().copied().chain([LirVar(call)]).collect();
            assert_eq!(next.params, held);
        }
    }

    /// The continuation of the call in `func` whose result is `dst`.
    fn yield_cont_of(func: &LirFunction, dst: LirVar) -> Option<&YieldCont> {
        func.blocks.iter().find_map(|block| match &block.terminator {
            LirTerminator::Call { dst: d, yield_cont, .. } if *d == dst => yield_cont.as_ref(),
            _ => None,
        })
    }

    /// The body that goes on after the call in the first function whose result
    /// is `dst`: its entry's only callee.
    fn body_after(program: &LirProgram, dst: LirVar) -> &LirFunction {
        let cont = yield_cont_of(&program.functions[0], dst).expect("the call is split");
        let entry = program.func_by_id(cont.func).expect("the continuation's entry");
        let LirTerminator::TailCall { kind: CallKind::Direct { func_id }, .. } =
            entry.blocks[0].terminator
        else {
            panic!("an entry goes on in its body: {:?}", entry.blocks[0].terminator);
        };
        program.func_by_id(func_id).expect("the continuation's body")
    }

    /// How often `program` writes the call whose result is `dst`.
    fn copies_of_call(program: &LirProgram, dst: LirVar) -> usize {
        program
            .functions
            .iter()
            .flat_map(|func| &func.blocks)
            .filter(|block| {
                matches!(&block.terminator, LirTerminator::Call { dst: d, .. } if *d == dst)
            })
            .count()
    }

    /// A continuation holds the code up to the next call that suspends, and
    /// jumps to that call's continuation for the rest. When each held all of
    /// the rest, call 10 was written ten times.
    #[test]
    fn a_chain_of_suspending_calls_writes_each_call_twice() {
        let n = 10u32;
        let program = split_continuations_with_options(chain_of_suspending_calls(n), true, true);
        for call in 2..=n {
            let copies = copies_of_call(&program, LirVar(call));
            assert_eq!(copies, 2, "call {call}: once in `f` and once in a continuation");
        }
    }

    /// A debugger that steps over a line would step over a jump to the next
    /// body, and everything behind it. A build for one keeps the rest of the
    /// function in each body.
    #[test]
    fn a_body_that_shares_nothing_holds_all_the_calls_after_its_own() {
        let n = 10u32;
        let program = split_continuations_with_options(chain_of_suspending_calls(n), true, false);
        for call in 1..=n {
            assert_eq!(copies_of_call(&program, LirVar(call)), call as usize, "call {call}");
        }
    }

    /// A handler after a call that suspends is copied into that call's
    /// continuation, where its body can still perform to an outer handler.
    /// Without a continuation there, the function took the suspend marker as
    /// the handler's value.
    #[test]
    fn a_prompt_copied_into_a_body_keeps_its_continuation_ki402() {
        let mut program = chain_of_suspending_calls(3);
        if let LirTerminator::Call { kind, .. } = &mut program.functions[0].blocks[1].terminator {
            *kind = CallKind::Prompt;
        }
        for share in [true, false] {
            let program = split_continuations_with_options(program.clone(), true, share);
            let own = yield_cont_of(&program.functions[0], LirVar(2)).expect("the prompt is split");
            let copy = yield_cont_of(body_after(&program, LirVar(1)), LirVar(2));
            assert_eq!(copy.map(|cont| cont.func), Some(own.func), "share: {share}");
        }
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
