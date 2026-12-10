//! Which arguments of a CFG function's calls and jumps are the last read of
//! their variable, so the VM can move them out of their slot (KI-261). The AST
//! path's side of this is `last_use`.
//!
//! `can_compile_ir_cfg_function` refuses a back edge, so one backward walk over
//! the blocks finds what is live where.

use std::collections::{HashMap, HashSet};

use crate::{
    cfg::{
        BlockId, IrBinaryOp, IrCallTarget, IrConst, IrExpr, IrFunction, IrInstr, IrTerminator,
        IrType, IrVar,
    },
    core::CoreType,
};

/// For each block, the variables last read by each instruction's arguments,
/// with the terminator's after the last instruction's.
pub(super) type LastReads = HashMap<BlockId, Vec<HashSet<IrVar>>>;

pub(super) fn last_reads(function: &IrFunction) -> LastReads {
    // A clause that doesn't resume goes straight to the block after the
    // handle, which no edge shows, so nothing is moved in such a function.
    let has_handler = function
        .blocks
        .iter()
        .flat_map(|block| &block.instrs)
        .any(|instr| matches!(instr, IrInstr::HandleScope { .. }));
    if has_handler {
        return function
            .blocks
            .iter()
            .map(|block| (block.id, vec![HashSet::new(); block.instrs.len() + 1]))
            .collect();
    }

    let scalars = scalar_vars(function);
    let last = |args: &[IrVar], live: &HashSet<IrVar>| -> HashSet<IrVar> {
        args.iter().filter(|var| !live.contains(var) && !scalars.contains(var)).copied().collect()
    };
    let mut live_in: HashMap<BlockId, HashSet<IrVar>> = HashMap::new();
    let mut reads = LastReads::new();
    for block in function.blocks.iter().rev() {
        let mut live = HashSet::new();
        for successor in successors(&block.terminator) {
            live.extend(live_in.get(&successor).into_iter().flatten().copied());
        }
        let mut block_reads = vec![HashSet::new(); block.instrs.len() + 1];
        match &block.terminator {
            IrTerminator::Jump(_, args, _) => {
                block_reads[block.instrs.len()] = last(args, &live);
                live.extend(args);
            }
            IrTerminator::TailCall { callee, args, .. } => {
                block_reads[block.instrs.len()] = last(args, &live);
                live.extend(args);
                live.extend(callee_var(callee, function));
            }
            IrTerminator::Branch { cond: var, .. } | IrTerminator::Return(var, _) => {
                live.insert(*var);
            }
            IrTerminator::Unreachable(_) => {}
        }
        for (index, instr) in block.instrs.iter().enumerate().rev() {
            match instr {
                IrInstr::Assign { dest, expr, .. } => {
                    live.remove(dest);
                    live.extend(expr.operands());
                    if let IrExpr::LoadName(name) = expr {
                        live.extend(param_named(*name, function));
                    }
                }
                IrInstr::Call { dest, target, args, .. } => {
                    live.remove(dest);
                    block_reads[index] = last(args, &live);
                    live.extend(args);
                    live.extend(callee_var(target, function));
                }
                // The drop clears the slot, whatever is in it.
                IrInstr::AetherDrop { .. } | IrInstr::HandleScope { .. } => {}
            }
        }
        for param in &block.params {
            live.remove(&param.var);
        }
        live_in.insert(block.id, live);
        reads.insert(block.id, block_reads);
    }
    reads
}

fn successors(terminator: &IrTerminator) -> Vec<BlockId> {
    match terminator {
        IrTerminator::Jump(target, ..) => vec![*target],
        IrTerminator::Branch { then_block, else_block, .. } => vec![*then_block, *else_block],
        IrTerminator::Return(..) | IrTerminator::TailCall { .. } | IrTerminator::Unreachable(_) => {
            Vec::new()
        }
    }
}

/// The parameter a name refers to: the emitter looks names up in the symbol
/// table, which holds the parameters too.
fn param_named(name: crate::syntax::Identifier, function: &IrFunction) -> Option<IrVar> {
    function.params.iter().find(|param| param.name == name).map(|param| param.var)
}

fn callee_var(callee: &IrCallTarget, function: &IrFunction) -> Option<IrVar> {
    match callee {
        IrCallTarget::Var(var) => Some(*var),
        IrCallTarget::Named(name) => param_named(*name, function),
        _ => None,
    }
}

/// Variables known to hold an `Int`, `Float` or `Bool`. Moving one saves
/// nothing, and it would undo the peephole pass's fusions of `OpGetLocal`.
fn scalar_vars(function: &IrFunction) -> HashSet<IrVar> {
    let is_scalar = |ty: &IrType, inferred: Option<&CoreType>| {
        matches!(ty, IrType::Int | IrType::Float | IrType::Bool)
            || matches!(inferred, Some(CoreType::Int | CoreType::Float | CoreType::Bool))
    };
    let mut scalars = HashSet::new();
    for (index, param) in function.params.iter().enumerate() {
        let inferred = function.inferred_param_types.get(index).and_then(Option::as_ref);
        if is_scalar(&param.ty, inferred) {
            scalars.insert(param.var);
        }
    }
    for block in &function.blocks {
        for param in &block.params {
            if is_scalar(&param.ty, param.inferred_ty.as_ref()) {
                scalars.insert(param.var);
            }
        }
        for instr in &block.instrs {
            if let IrInstr::Assign { dest, expr, .. } = instr
                && match expr {
                    IrExpr::Const(IrConst::Int(_) | IrConst::Float(_) | IrConst::Bool(_))
                    | IrExpr::Prefix { .. } => true,
                    // The generic `+` also joins strings.
                    IrExpr::Binary(op, ..) => !matches!(op, IrBinaryOp::Add),
                    _ => false,
                }
            {
                scalars.insert(*dest);
            }
        }
    }
    scalars
}
