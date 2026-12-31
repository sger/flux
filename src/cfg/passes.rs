use std::collections::{HashMap, HashSet};

use crate::shared::{
    int_arith,
    pass_times::{self, time},
    verify_each,
};
use crate::types::{infer_type::InferType, type_constructor::TypeConstructor};

use super::{
    BlockId, IrBinaryOp, IrCallTarget, IrConst, IrExpr, IrFunction, IrInstr, IrMetadata, IrProgram,
    IrTerminator, IrVar, validate::validate_ir,
};

#[derive(Debug, Clone, Default)]
pub struct IrPassContext;

#[allow(clippy::result_large_err)]
pub fn run_ir_pass_pipeline(
    program: &mut IrProgram,
    _context: &IrPassContext,
) -> Result<(), crate::diagnostics::Diagnostic> {
    let _timer = pass_times::start("cfg passes");
    // Remove unreachable blocks first so the validator does not reject dead
    // code that references variables defined in predecessor blocks that are
    // no longer reachable (e.g. the fail-block of a wildcard match arm).
    time("dead_block_elimination", || dead_block_elimination(program));
    validate_after(program, "dead_block_elimination")?;
    time("canonicalize_cfg", || canonicalize_cfg(program));
    validate_after(program, "canonicalize_cfg")?;
    time("constant_fold", || constant_fold(program));
    // constant_fold can fold conditional branches into unconditional jumps,
    // leaving the dead branch target unreachable.  Eliminate those blocks
    // before the validator runs so it does not reject dead code that
    // references variables defined only in the (now-removed) predecessor.
    time("dead_block_elimination", || dead_block_elimination(program));
    validate_after(program, "constant_fold")?;
    time("local_cse", || local_cse(program));
    validate_after(program, "local_cse")?;
    time("thread_branches", || thread_branches(program));
    time("dead_block_elimination", || dead_block_elimination(program));
    validate_after(program, "thread_branches")?;
    time("tail_call_introduction", || tail_call_introduction(program));
    time("return_forwarding", || return_forwarding(program));
    // A join that every arm now leaves without has no predecessor.
    time("dead_block_elimination", || dead_block_elimination(program));
    time("order_blocks", || order_blocks(program));
    validate_after(program, "tail_call_introduction")?;
    time("intern_unit_adts", || intern_unit_adts(program));
    validate_after(program, "intern_unit_adts")?;
    time("type_directed_unboxing", || type_directed_unboxing(program));
    // Without the checks above, any of the passes could be the broken one.
    let last = if verify_each::is_active() { "`type_directed_unboxing`" } else { "the last pass" };
    validate(program, last)
}

/// Under `--verify-each`, checks the CFG after `pass`. The check costs more
/// than most of the passes on a large function, so an ordinary compile makes
/// it only once, at the end.
#[allow(clippy::result_large_err)]
fn validate_after(
    program: &IrProgram,
    pass: &'static str,
) -> Result<(), crate::diagnostics::Diagnostic> {
    if !verify_each::is_active() {
        return Ok(());
    }
    validate(program, &format!("`{pass}`"))
}

/// [`validate_ir`], where `after` says what ran before it. An invalid CFG is
/// the compiler's bug, so it is an internal error (0190 §14); parity counts
/// its code as a crash.
#[allow(clippy::result_large_err)]
fn validate(program: &IrProgram, after: &str) -> Result<(), crate::diagnostics::Diagnostic> {
    use crate::diagnostics::{
        DiagnosticBuilder, DiagnosticPhase, compiler_errors::IR_VERIFY_FAILURE, diagnostic_for,
    };
    time("validate", || validate_ir(program)).map_err(|invalid| {
        let detail = invalid.message().unwrap_or(invalid.title()).to_string();
        let error = diagnostic_for(&IR_VERIFY_FAILURE)
            .with_message(format!("The CFG IR is invalid after {after}: {detail}"))
            .with_phase(DiagnosticPhase::Validation);
        match invalid.span() {
            Some(span) => error.with_span(span),
            None => error,
        }
    })
}

fn canonicalize_cfg(program: &mut IrProgram) {
    for function in &mut program.functions {
        for block in &mut function.blocks {
            if matches!(block.terminator, IrTerminator::Unreachable(_))
                && let Some(last) = block.instrs.last()
                && let IrInstr::Assign { dest, metadata, .. } = last
            {
                block.terminator = IrTerminator::Return(*dest, metadata.clone());
            }
        }
    }
}

/// Sends each arm that ends in a Bool straight to where a branch on that Bool
/// goes, so `if a && b { … }` tests `a` and `b` once each and makes no Bool.
fn thread_branches(program: &mut IrProgram) {
    for function in &mut program.functions {
        let bools: HashMap<IrVar, bool> = function
            .blocks
            .iter()
            .flat_map(|block| &block.instrs)
            .filter_map(|instr| match instr {
                IrInstr::Assign { dest, expr: IrExpr::Const(IrConst::Bool(value)), .. } => {
                    Some((*dest, *value))
                }
                _ => None,
            })
            .collect();
        let joins: HashMap<BlockId, (BlockId, BlockId)> = function
            .blocks
            .iter()
            .filter_map(|block| match (&block.params[..], &block.terminator) {
                ([param], IrTerminator::Branch { cond, then_block, else_block, .. })
                    if block.instrs.is_empty()
                        && *cond == param.var
                        && !is_read_elsewhere(function, param.var, block.id) =>
                {
                    Some((block.id, (*then_block, *else_block)))
                }
                _ => None,
            })
            .collect();
        if joins.is_empty() {
            continue;
        }
        for block in &mut function.blocks {
            if let IrTerminator::Jump(target, args, metadata) = &block.terminator
                && let [arg] = args[..]
                && let Some(&(then_block, else_block)) = joins.get(target)
            {
                let metadata = metadata.clone();
                block.terminator = match bools.get(&arg) {
                    Some(true) => IrTerminator::Jump(then_block, Vec::new(), metadata),
                    Some(false) => IrTerminator::Jump(else_block, Vec::new(), metadata),
                    None => IrTerminator::Branch { cond: arg, then_block, else_block, metadata },
                };
            }
        }
    }
}

/// Whether anything but the branch that ends `block` reads `var`.
fn is_read_elsewhere(function: &IrFunction, var: IrVar, block: BlockId) -> bool {
    let callee_is = |target: &IrCallTarget| matches!(target, IrCallTarget::Var(v) if *v == var);
    function.blocks.iter().any(|other| {
        other.instrs.iter().any(|instr| match instr {
            IrInstr::Assign { expr, .. } => expr.operands().contains(&var),
            IrInstr::Call { target, args, .. } => args.contains(&var) || callee_is(target),
            IrInstr::AetherDrop { var: dropped, .. } => *dropped == var,
            IrInstr::HandleScope { dest, arms, initial_state, .. } => {
                *dest == var
                    || *initial_state == Some(var)
                    || arms.iter().any(|arm| arm.capture_vars.contains(&var))
            }
        }) || match &other.terminator {
            IrTerminator::Jump(_, args, _) => args.contains(&var),
            IrTerminator::TailCall { callee, args, .. } => args.contains(&var) || callee_is(callee),
            IrTerminator::Return(returned, _) => *returned == var,
            IrTerminator::Branch { cond, .. } => *cond == var && other.id != block,
            IrTerminator::Unreachable(_) => false,
        }
    })
}

/// Convert tail-position calls into `TailCall` terminators.
///
/// Recognises two patterns:
///   1. `Call { dest: v }; Return(v)` — direct tail call.
///   2. `Call { dest: v }; Jump(target, [v])` where the target block is a
///      single-param return block (`params: [p], instrs: [], Return(p)`).
///      This pattern arises from `if`/`match` merge blocks.
///
/// This pass enables the bytecode compiler to emit `OpTailCall` for
/// self-recursive tail calls, avoiding stack overflow.
fn tail_call_introduction(program: &mut IrProgram) {
    for function in &mut program.functions {
        let block_map = tail_return_summaries(function);

        for block in &mut function.blocks {
            // Pattern 1: Call; Return(v)
            if let IrTerminator::Return(return_var, _) = &block.terminator
                && let return_var = *return_var
                && let Some(IrInstr::Call { dest, target, args, metadata }) = block.instrs.last()
                && *dest == return_var
            {
                let tc = IrTerminator::TailCall {
                    callee: target.clone(),
                    args: args.clone(),
                    metadata: metadata.clone(),
                };
                block.instrs.pop();
                block.terminator = tc;
                continue;
            }
            // Pattern 2: Call; Jump(return_block, [v])
            if let IrTerminator::Jump(target, jump_args, _) = &block.terminator
                && jump_args.len() == 1
                && resolves_to_single_param_return_block(&block_map, *target)
                && let Some(IrInstr::Call { dest, target, args, metadata }) = block.instrs.last()
                && *dest == jump_args[0]
            {
                let tc = IrTerminator::TailCall {
                    callee: target.clone(),
                    args: args.clone(),
                    metadata: metadata.clone(),
                };
                block.instrs.pop();
                block.terminator = tc;
            }
        }
    }
}

fn tail_return_summaries(function: &IrFunction) -> HashMap<BlockId, TailReturnSummary> {
    // The block after a `handle` ends it, so it does more than return, and a
    // call before it isn't in tail position.
    let handle_results: HashSet<IrVar> = function.handle_results().collect();
    function
        .blocks
        .iter()
        .map(|block| {
            (
                block.id,
                TailReturnSummary {
                    first_param: block.params.first().map(|param| param.var),
                    params_len: block.params.len(),
                    is_empty: block.instrs.is_empty()
                        && !block.params.iter().any(|param| handle_results.contains(&param.var)),
                    terminator: block.terminator.clone(),
                },
            )
        })
        .collect()
}

/// Turns a jump to a block that only returns its argument into a return, so an
/// arm in tail position doesn't go through the join after it.
fn return_forwarding(program: &mut IrProgram) {
    for function in &mut program.functions {
        let summaries = tail_return_summaries(function);
        for block in &mut function.blocks {
            if let IrTerminator::Jump(target, args, metadata) = &block.terminator
                && let [arg] = args[..]
                && resolves_to_single_param_return_block(&summaries, *target)
            {
                block.terminator = IrTerminator::Return(arg, metadata.clone());
            }
        }
    }
}

/// Orders each function's blocks so that every block comes after its
/// predecessors, with a branch's `then` side right after it and a join after
/// all its arms.
// @KI-250: lowering makes a join before its arms, so the arms' jumps to it
// looked like loops and the VM's CFG path refused the function.
fn order_blocks(program: &mut IrProgram) {
    for function in &mut program.functions {
        let index_of: HashMap<BlockId, usize> =
            function.blocks.iter().enumerate().map(|(index, block)| (block.id, index)).collect();
        let Some(&entry) = index_of.get(&function.entry) else { continue };

        // The reverse of a depth-first walk's finishing order. The walk takes
        // a branch's `else` side first, so `then` ends up nearer the branch.
        let mut finished = Vec::with_capacity(function.blocks.len());
        let mut seen = HashSet::from([entry]);
        let mut stack = vec![(entry, 0)];
        while let Some((index, next)) = stack.pop() {
            let successor = match (&function.blocks[index].terminator, next) {
                (IrTerminator::Jump(target, ..), 0) => Some(*target),
                (IrTerminator::Branch { else_block, .. }, 0) => Some(*else_block),
                (IrTerminator::Branch { then_block, .. }, 1) => Some(*then_block),
                _ => None,
            };
            let Some(successor) = successor else {
                finished.push(index);
                continue;
            };
            stack.push((index, next + 1));
            if let Some(&successor) = index_of.get(&successor)
                && seen.insert(successor)
            {
                stack.push((successor, 0));
            }
        }

        let mut blocks: Vec<_> =
            std::mem::take(&mut function.blocks).into_iter().map(Some).collect();
        let reached = finished.iter().rev().filter_map(|&index| blocks[index].take()).collect();
        function.blocks = reached;
    }
}

fn resolves_to_single_param_return_block(
    block_map: &HashMap<BlockId, TailReturnSummary>,
    mut block_id: BlockId,
) -> bool {
    let mut seen = HashSet::new();
    while seen.insert(block_id) {
        let Some(block) = block_map.get(&block_id) else {
            return false;
        };
        if block.params_len == 1
            && block.is_empty
            && matches!((&block.terminator, block.first_param), (IrTerminator::Return(v, _), Some(param)) if *v == param)
        {
            return true;
        }
        if block.params_len == 1
            && block.is_empty
            && let IrTerminator::Jump(next, jump_args, _) = &block.terminator
            && jump_args.len() == 1
            && Some(jump_args[0]) == block.first_param
        {
            block_id = *next;
            continue;
        }
        return false;
    }
    false
}

#[derive(Clone)]
struct TailReturnSummary {
    first_param: Option<IrVar>,
    params_len: usize,
    is_empty: bool,
    terminator: IrTerminator,
}

fn constant_fold(program: &mut IrProgram) {
    for function in &mut program.functions {
        let mut consts: HashMap<IrVar, IrConst> = HashMap::new();
        for block in &mut function.blocks {
            for instr in &mut block.instrs {
                if let IrInstr::Assign { dest, expr, .. } = instr {
                    if let Some(value) = fold_expr(expr, &consts) {
                        *expr = IrExpr::Const(value.clone());
                        consts.insert(*dest, value);
                    } else if let IrExpr::Const(value) = expr {
                        consts.insert(*dest, value.clone());
                    } else {
                        consts.remove(dest);
                    }
                }
            }
            if let IrTerminator::Branch { cond, then_block, else_block, metadata } =
                &block.terminator
                && let Some(IrConst::Bool(value)) = consts.get(cond)
            {
                block.terminator = IrTerminator::Jump(
                    if *value { *then_block } else { *else_block },
                    Vec::new(),
                    metadata.clone(),
                );
            }
        }
    }
}

fn fold_expr(expr: &IrExpr, consts: &HashMap<IrVar, IrConst>) -> Option<IrConst> {
    match expr {
        IrExpr::Binary(op, lhs, rhs) => match (consts.get(lhs), consts.get(rhs)) {
            (Some(IrConst::Int(lhs)), Some(IrConst::Int(rhs))) => match op {
                // @KI-040: MIN / -1 is MIN and MIN % -1 is 0.
                IrBinaryOp::Add | IrBinaryOp::IAdd => {
                    Some(IrConst::Int(int_arith::add(*lhs, *rhs)))
                }
                IrBinaryOp::Sub | IrBinaryOp::ISub => {
                    Some(IrConst::Int(int_arith::sub(*lhs, *rhs)))
                }
                IrBinaryOp::Mul | IrBinaryOp::IMul => {
                    Some(IrConst::Int(int_arith::mul(*lhs, *rhs)))
                }
                IrBinaryOp::Div | IrBinaryOp::IDiv if *rhs != 0 => {
                    Some(IrConst::Int(int_arith::div(*lhs, *rhs)))
                }
                IrBinaryOp::Mod | IrBinaryOp::IMod if *rhs != 0 => {
                    Some(IrConst::Int(int_arith::rem(*lhs, *rhs)))
                }
                IrBinaryOp::Eq => Some(IrConst::Bool(lhs == rhs)),
                IrBinaryOp::NotEq => Some(IrConst::Bool(lhs != rhs)),
                IrBinaryOp::Lt => Some(IrConst::Bool(lhs < rhs)),
                IrBinaryOp::Le => Some(IrConst::Bool(lhs <= rhs)),
                IrBinaryOp::Gt => Some(IrConst::Bool(lhs > rhs)),
                IrBinaryOp::Ge => Some(IrConst::Bool(lhs >= rhs)),
                _ => None,
            },
            (Some(IrConst::Float(lhs)), Some(IrConst::Float(rhs))) => match op {
                IrBinaryOp::Add | IrBinaryOp::FAdd => Some(IrConst::Float(lhs + rhs)),
                IrBinaryOp::Sub | IrBinaryOp::FSub => Some(IrConst::Float(lhs - rhs)),
                IrBinaryOp::Mul | IrBinaryOp::FMul => Some(IrConst::Float(lhs * rhs)),
                IrBinaryOp::Div | IrBinaryOp::FDiv => Some(IrConst::Float(lhs / rhs)),
                _ => None,
            },
            (Some(IrConst::Bool(lhs)), Some(IrConst::Bool(rhs))) => match op {
                IrBinaryOp::And => Some(IrConst::Bool(*lhs && *rhs)),
                IrBinaryOp::Or => Some(IrConst::Bool(*lhs || *rhs)),
                IrBinaryOp::Eq => Some(IrConst::Bool(lhs == rhs)),
                IrBinaryOp::NotEq => Some(IrConst::Bool(lhs != rhs)),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

fn dead_block_elimination(program: &mut IrProgram) {
    for function in &mut program.functions {
        let mut reachable = HashSet::new();
        mark_reachable(function.entry, function, &mut reachable);
        function.blocks.retain(|block| reachable.contains(&block.id));
    }
}

fn mark_reachable(block_id: BlockId, function: &IrFunction, reachable: &mut HashSet<BlockId>) {
    if !reachable.insert(block_id) {
        return;
    }
    let Some(block) = function.blocks.iter().find(|block| block.id == block_id) else {
        return;
    };
    match &block.terminator {
        IrTerminator::Jump(target, _, _) => mark_reachable(*target, function, reachable),
        IrTerminator::Branch { then_block, else_block, .. } => {
            mark_reachable(*then_block, function, reachable);
            mark_reachable(*else_block, function, reachable);
        }
        IrTerminator::Return(_, _)
        | IrTerminator::TailCall { .. }
        | IrTerminator::Unreachable(_) => {}
    }
}

fn local_cse(program: &mut IrProgram) {
    for function in &mut program.functions {
        for block in &mut function.blocks {
            let mut seen: HashMap<String, IrVar> = HashMap::new();
            for instr in &mut block.instrs {
                if let IrInstr::Assign { dest, expr, metadata } = instr {
                    let key = cse_key(expr);
                    if let Some(existing) = key.as_ref().and_then(|key| seen.get(key)).copied() {
                        *expr = IrExpr::Var(existing);
                    } else if let Some(key) = key {
                        seen.insert(key, *dest);
                    }
                    if matches!(expr, IrExpr::Var(_)) {
                        *metadata = IrMetadata::empty();
                    }
                }
            }
        }
    }
}

fn cse_key(expr: &IrExpr) -> Option<String> {
    match expr {
        IrExpr::Const(value) => Some(format!("const:{:?}", value)),
        IrExpr::Binary(op, lhs, rhs) => Some(format!("bin:{:?}:{:?}:{:?}", op, lhs, rhs)),
        IrExpr::TupleArityTest { value, arity } => {
            Some(format!("tuple_arity:{:?}:{}", value, arity))
        }
        IrExpr::TagTest { value, tag } => Some(format!("tag:{:?}:{:?}", value, tag)),
        IrExpr::TagPayload { value, tag } => Some(format!("payload:{:?}:{:?}", value, tag)),
        IrExpr::ListTest { value, tag } => Some(format!("list:{:?}:{:?}", value, tag)),
        IrExpr::ListHead { value } => Some(format!("list_head:{:?}", value)),
        IrExpr::ListTail { value } => Some(format!("list_tail:{:?}", value)),
        IrExpr::AdtTagTest { value, constructor } => {
            Some(format!("adt_tag:{:?}:{:?}", value, constructor))
        }
        IrExpr::AdtField { value, index } => Some(format!("adt_field:{:?}:{}", value, index)),
        _ => None,
    }
}

fn intern_unit_adts(program: &mut IrProgram) {
    for function in &mut program.functions {
        for block in &mut function.blocks {
            for instr in &mut block.instrs {
                if let IrInstr::Assign { expr, .. } = instr
                    && let IrExpr::MakeAdt(name, fields) = expr
                    && fields.is_empty()
                {
                    *expr = IrExpr::LoadName(*name);
                }
            }
        }
    }
}

fn type_directed_unboxing(program: &mut IrProgram) {
    for function in &mut program.functions {
        for block in &mut function.blocks {
            for instr in &mut block.instrs {
                if let IrInstr::Assign { expr, metadata, .. } = instr
                    && let IrExpr::Binary(op, ..) = expr
                    && let Some(inferred) = metadata.inferred_type.as_ref()
                {
                    *op = rewrite_binary_op(*op, inferred);
                }
            }
        }
    }
}

fn rewrite_binary_op(op: IrBinaryOp, inferred: &InferType) -> IrBinaryOp {
    match inferred {
        InferType::Con(TypeConstructor::Int) => match op {
            IrBinaryOp::Add => IrBinaryOp::IAdd,
            IrBinaryOp::Sub => IrBinaryOp::ISub,
            IrBinaryOp::Mul => IrBinaryOp::IMul,
            IrBinaryOp::Div => IrBinaryOp::IDiv,
            IrBinaryOp::Mod => IrBinaryOp::IMod,
            _ => op,
        },
        InferType::Con(TypeConstructor::Float) => match op {
            IrBinaryOp::Add => IrBinaryOp::FAdd,
            IrBinaryOp::Sub => IrBinaryOp::FSub,
            IrBinaryOp::Mul => IrBinaryOp::FMul,
            IrBinaryOp::Div => IrBinaryOp::FDiv,
            _ => op,
        },
        _ => op,
    }
}

#[cfg(test)]
mod tests {
    use crate::cfg::{
        FunctionId, IrBlock, IrBlockParam, IrFunction, IrFunctionOrigin, IrMetadata, IrParam,
        IrProgram, IrTerminator, IrType,
    };
    use crate::syntax::interner::Interner;

    use super::*;

    fn single_block_program(instrs: Vec<IrInstr>) -> IrProgram {
        let mut interner = Interner::new();
        IrProgram {
            top_level_items: Vec::new(),
            functions: vec![IrFunction {
                id: FunctionId(0),
                name: None,
                params: vec![IrParam {
                    name: interner.intern("param"),
                    var: IrVar(99),
                    ty: IrType::Tagged,
                }],
                parameter_types: vec![None],
                return_type_annotation: None,
                effects: Vec::new(),
                captures: Vec::new(),
                body_span: crate::diagnostics::position::Span::default(),
                ret_type: IrType::Tagged,
                blocks: vec![IrBlock {
                    id: BlockId(0),
                    params: vec![IrBlockParam {
                        var: IrVar(2),
                        ty: IrType::Int,
                        inferred_ty: None,
                    }],
                    instrs,
                    terminator: IrTerminator::Return(IrVar(2), IrMetadata::empty()),
                }],
                entry: BlockId(0),
                origin: IrFunctionOrigin::ModuleTopLevel,
                metadata: IrMetadata::empty(),
                inferred_param_types: Vec::new(),
                inferred_return_type: None,
            }],
            entry: FunctionId(0),
            globals: Vec::new(),
            global_bindings: Vec::new(),
            hm_expr_types: HashMap::new(),
            core: None,
        }
    }

    #[test]
    fn the_cfg_is_checked_once_unless_every_pass_is() {
        use crate::cfg::validate::count_validations;
        let compile = || {
            let mut program = single_block_program(Vec::new());
            run_ir_pass_pipeline(&mut program, &IrPassContext).unwrap();
        };
        assert_eq!(verify_each::with_enabled(|| count_validations(compile)), 8);
        assert_eq!(verify_each::with_disabled(|| count_validations(compile)), 1);
    }

    #[test]
    fn folds_integer_addition_constants() {
        let mut program = single_block_program(vec![
            IrInstr::Assign {
                dest: IrVar(0),
                expr: IrExpr::Const(IrConst::Int(2)),
                metadata: IrMetadata::empty(),
            },
            IrInstr::Assign {
                dest: IrVar(1),
                expr: IrExpr::Const(IrConst::Int(3)),
                metadata: IrMetadata::empty(),
            },
            IrInstr::Assign {
                dest: IrVar(2),
                expr: IrExpr::Binary(IrBinaryOp::Add, IrVar(0), IrVar(1)),
                metadata: IrMetadata::empty(),
            },
        ]);

        run_ir_pass_pipeline(&mut program, &IrPassContext).unwrap();
        let instrs = &program.functions[0].blocks[0].instrs;
        assert!(matches!(instrs[2], IrInstr::Assign { expr: IrExpr::Const(IrConst::Int(5)), .. }));
    }

    #[test]
    fn folds_min_divided_by_minus_one_ki040() {
        let mut program = single_block_program(vec![
            IrInstr::Assign {
                dest: IrVar(0),
                expr: IrExpr::Const(IrConst::Int(i64::MIN)),
                metadata: IrMetadata::empty(),
            },
            IrInstr::Assign {
                dest: IrVar(1),
                expr: IrExpr::Const(IrConst::Int(-1)),
                metadata: IrMetadata::empty(),
            },
            IrInstr::Assign {
                dest: IrVar(2),
                expr: IrExpr::Binary(IrBinaryOp::IDiv, IrVar(0), IrVar(1)),
                metadata: IrMetadata::empty(),
            },
            IrInstr::Assign {
                dest: IrVar(3),
                expr: IrExpr::Binary(IrBinaryOp::IMod, IrVar(0), IrVar(1)),
                metadata: IrMetadata::empty(),
            },
        ]);

        run_ir_pass_pipeline(&mut program, &IrPassContext).unwrap();
        let instrs = &program.functions[0].blocks[0].instrs;
        // MIN / -1 folds to MIN, which a later pass may spell as the
        // variable already holding that constant.
        assert!(matches!(
            instrs[2],
            IrInstr::Assign { expr: IrExpr::Const(IrConst::Int(i64::MIN)), .. }
                | IrInstr::Assign { expr: IrExpr::Var(IrVar(0)), .. }
        ));
        assert!(matches!(instrs[3], IrInstr::Assign { expr: IrExpr::Const(IrConst::Int(0)), .. }));
    }

    #[test]
    fn interns_nullary_adt_constructors() {
        let mut interner = Interner::new();
        let mut program = single_block_program(vec![IrInstr::Assign {
            dest: IrVar(2),
            expr: IrExpr::MakeAdt(interner.intern("None_"), Vec::new()),
            metadata: IrMetadata::empty(),
        }]);

        run_ir_pass_pipeline(&mut program, &IrPassContext).unwrap();
        assert!(matches!(
            program.functions[0].blocks[0].instrs[0],
            IrInstr::Assign { expr: IrExpr::LoadName(_), .. }
        ));
    }

    #[test]
    fn orders_a_join_after_the_arms_that_jump_to_it_ki250() {
        let empty = IrMetadata::empty;
        let assign = |var, value| IrInstr::Assign {
            dest: IrVar(var),
            expr: IrExpr::Const(IrConst::Int(value)),
            metadata: empty(),
        };
        let block = |id, params: Vec<u32>, instrs, terminator| IrBlock {
            id: BlockId(id),
            params: params
                .into_iter()
                .map(|var| IrBlockParam { var: IrVar(var), ty: IrType::Tagged, inferred_ty: None })
                .collect(),
            instrs,
            terminator,
        };
        let mut program = single_block_program(Vec::new());
        // The entry branches on its parameter. The join, block 1, adds one to
        // what the arms pass it.
        program.functions[0].blocks = vec![
            block(
                0,
                vec![],
                vec![],
                IrTerminator::Branch {
                    cond: IrVar(99),
                    then_block: BlockId(3),
                    else_block: BlockId(2),
                    metadata: empty(),
                },
            ),
            block(
                1,
                vec![2],
                vec![
                    assign(3, 1),
                    IrInstr::Assign {
                        dest: IrVar(4),
                        expr: IrExpr::Binary(IrBinaryOp::IAdd, IrVar(2), IrVar(3)),
                        metadata: empty(),
                    },
                ],
                IrTerminator::Return(IrVar(4), empty()),
            ),
            block(
                2,
                vec![],
                vec![assign(5, 10)],
                IrTerminator::Jump(BlockId(1), vec![IrVar(5)], empty()),
            ),
            block(
                3,
                vec![],
                vec![assign(6, 20)],
                IrTerminator::Jump(BlockId(1), vec![IrVar(6)], empty()),
            ),
        ];

        run_ir_pass_pipeline(&mut program, &IrPassContext).unwrap();
        let order: Vec<u32> = program.functions[0].blocks.iter().map(|block| block.id.0).collect();
        assert_eq!(order, [0, 3, 2, 1]);
    }

    #[test]
    fn introduces_tailcall_through_trivial_return_forwarder_chain() {
        let mut interner = Interner::new();
        let call_metadata = IrMetadata::empty();
        let function = IrFunction {
            id: FunctionId(0),
            name: Some(interner.intern("loop_")),
            params: vec![IrParam { name: interner.intern("n"), var: IrVar(0), ty: IrType::Int }],
            parameter_types: vec![None],
            return_type_annotation: None,
            effects: Vec::new(),
            captures: Vec::new(),
            body_span: crate::diagnostics::position::Span::default(),
            ret_type: IrType::Tagged,
            blocks: vec![
                IrBlock {
                    id: BlockId(0),
                    params: vec![],
                    instrs: vec![IrInstr::Call {
                        dest: IrVar(1),
                        target: IrCallTarget::Direct(FunctionId(0)),
                        args: vec![IrVar(0)],
                        metadata: call_metadata.clone(),
                    }],
                    terminator: IrTerminator::Jump(BlockId(1), vec![IrVar(1)], IrMetadata::empty()),
                },
                IrBlock {
                    id: BlockId(1),
                    params: vec![IrBlockParam {
                        var: IrVar(2),
                        ty: IrType::Tagged,
                        inferred_ty: None,
                    }],
                    instrs: vec![],
                    terminator: IrTerminator::Jump(BlockId(2), vec![IrVar(2)], IrMetadata::empty()),
                },
                IrBlock {
                    id: BlockId(2),
                    params: vec![IrBlockParam {
                        var: IrVar(3),
                        ty: IrType::Tagged,
                        inferred_ty: None,
                    }],
                    instrs: vec![],
                    terminator: IrTerminator::Return(IrVar(3), IrMetadata::empty()),
                },
            ],
            entry: BlockId(0),
            origin: IrFunctionOrigin::ModuleTopLevel,
            metadata: IrMetadata::empty(),
            inferred_param_types: Vec::new(),
            inferred_return_type: None,
        };
        let mut program = IrProgram {
            top_level_items: Vec::new(),
            functions: vec![function],
            entry: FunctionId(0),
            globals: Vec::new(),
            global_bindings: Vec::new(),
            hm_expr_types: HashMap::new(),
            core: None,
        };

        run_ir_pass_pipeline(&mut program, &IrPassContext).unwrap();

        assert!(matches!(program.functions[0].blocks[0].terminator, IrTerminator::TailCall { .. }));
        assert!(program.functions[0].blocks[0].instrs.is_empty());
    }
}
