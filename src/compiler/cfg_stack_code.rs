//! Plans the VM's stack code for a CFG function: which values stay on the
//! operand stack, which locals hold the others, and where a local is read for
//! the last time, so the VM can move it out of its slot (KI-261).
//!
//! `cfg_bytecode` encodes the plan. The CFG names every intermediate value.
//! Giving each one a local made this path's code several times slower than the
//! AST compiler's (KI-250), so here:
//!
//! - a constant or a top-level name is pushed again at each use;
//! - a value used once, by what comes right after it, stays on the stack;
//! - the rest share slots, each free again after its last read.
//!
//! Instructions keep their order. Only the reads of locals move, to where
//! their consumer needs them on the stack.
//!
//! `can_compile_ir_cfg_function` requires every block to come after its
//! predecessors, so one walk over the blocks sees a value's definition before
//! its uses, and one backward walk finds what is live where.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::{
    cfg::{
        BlockId, FunctionId, HandleScopeArm, IrBinaryOp, IrBlock, IrCallTarget, IrConst, IrExpr,
        IrFunction, IrInstr, IrMetadata, IrStringPart, IrTagTest, IrTerminator, IrType, IrVar,
    },
    core::{CorePrimOp, CoreType},
    diagnostics::position::Span,
    runtime::value::Value,
    syntax::Identifier,
};

use super::{
    CompileResult,
    binding::{Binding, ModuleMember},
};

/// What a call's target turned out to be.
pub(super) enum Callee {
    Primop(CorePrimOp),
    /// The function being compiled, whose closure the frame already has.
    Itself,
    /// An ADT's constructor, called with all its fields.
    Constructor(Identifier),
    Value(Binding),
}

/// How the planner asks the compiler about names.
pub(super) trait Names {
    fn is_current_function(&mut self, name: Identifier) -> bool;
    fn callee(&mut self, target: &IrCallTarget, arity: usize) -> CompileResult<Callee>;
    /// What `module.member` refers to, if `module` names a module that has it.
    fn module_member(&mut self, module: Identifier, member: Identifier) -> Option<ModuleMember>;
}

/// A value with no code of its own, pushed again at each use.
#[derive(Debug, Clone)]
enum Pushed<'a> {
    /// A constant or a top-level name.
    Expr(&'a IrExpr),
    // @KI-279: a module has no value on the VM, so its member is looked up
    // here, and the module is never read.
    Member(ModuleMember),
    // @KI-279: the closure owns what it captured, so a capture is copied from
    // it at each use, and never moved or released.
    Capture(usize),
    /// The function being compiled.
    Itself,
}

impl<'a> Pushed<'a> {
    fn op(&self) -> StackOp<'a> {
        match self {
            Pushed::Expr(expr) => StackOp::Push(expr),
            Pushed::Member(ModuleMember::Constant(value)) => StackOp::PushValue(value.clone()),
            Pushed::Member(ModuleMember::Binding(binding)) => StackOp::PushBinding(binding.clone()),
            Pushed::Capture(index) => StackOp::PushCapture(*index),
            Pushed::Itself => StackOp::PushItself,
        }
    }
}

#[derive(Debug)]
pub(super) enum StackOp<'a> {
    /// Push a local, moving it out of its slot if this is its last read.
    Load {
        var: IrVar,
        last: bool,
    },
    /// Push a local and leave its slot as it is.
    Copy(IrVar),
    /// Push a constant or a top-level name.
    Push(&'a IrExpr),
    PushBinding(Binding),
    PushValue(Value),
    PushCapture(usize),
    /// Push the closure being run.
    PushItself,
    /// Replace an expression's operands, which are on the stack, with its
    /// value.
    Apply(&'a IrExpr),
    /// Replace a handler clause's captures with its closure.
    Clause(FunctionId, usize),
    /// Install a `HandleScope`'s clauses, which are on the stack, with its
    /// state above them.
    Handle(&'a IrInstr),
    EndHandle,
    /// Push the array an `Index` reads, or nothing if `Index` can read it in
    /// place.
    LoadIndexed {
        var: IrVar,
        last: bool,
        in_place: bool,
    },
    Index {
        left: IrVar,
        in_place: bool,
    },
    /// Replace an ADT with its first two fields.
    TwoFields,
    Text(&'a str),
    ToText,
    Concat,
    /// Skip to `EndSkip`, keeping the value on the stack, if it is `when`.
    SkipIf(bool),
    EndSkip,
    CallPrimop(CorePrimOp, usize),
    MakeAdt(Identifier, usize),
    CallSelf(usize),
    Call(usize),
    Store(IrVar),
    Discard,
    /// Release a local that isn't read again.
    Drop(IrVar),
}

#[derive(Debug)]
pub(super) struct Step<'a> {
    pub(super) op: StackOp<'a>,
    pub(super) span: Option<Span>,
}

#[derive(Debug)]
pub(super) enum Test {
    /// The value on the stack.
    Truthy,
    /// The two values on the stack.
    Compare(IrBinaryOp),
    /// A local, read in place.
    IsAdt { var: IrVar, constructor: Identifier },
}

#[derive(Debug)]
pub(super) enum Exit {
    Return,
    /// To the callee below the arguments.
    TailCall(usize),
    /// Back to the start of this function, with the arguments as its
    /// parameters.
    TailCallSelf(usize),
    Jump(BlockId),
    Branch {
        test: Test,
        then_block: BlockId,
        else_block: BlockId,
    },
    Unreachable,
}

#[derive(Debug)]
pub(super) struct StackBlock<'a> {
    pub(super) id: BlockId,
    pub(super) steps: Vec<Step<'a>>,
    pub(super) exit: Exit,
    pub(super) exit_span: Option<Span>,
}

pub(super) struct StackCode<'a> {
    pub(super) blocks: Vec<StackBlock<'a>>,
    pub(super) slots: HashMap<IrVar, usize>,
}

/// Plans `function`, whose explicit parameters are in `param_slots`. `new_slot` adds a
/// local to its frame.
pub(super) fn plan<'a>(
    function: &'a IrFunction,
    param_slots: &[usize],
    names: &mut dyn Names,
    new_slot: &mut dyn FnMut() -> usize,
) -> CompileResult<StackCode<'a>> {
    let mut planner = Planner::new(function, names);
    planner.count_uses();
    let mut blocks = function
        .blocks
        .iter()
        .map(|block| planner.plan_block(block, names))
        .collect::<CompileResult<Vec<_>>>()?;
    return_at_once(&mut blocks);
    find_last_reads(&mut blocks, function);
    add_tail_calls(&mut blocks);
    let slots = assign_slots(&blocks, function, param_slots, new_slot);
    Ok(StackCode { blocks, slots })
}

struct Planner<'a> {
    function: &'a IrFunction,
    /// The variable each copy stands for.
    copies: HashMap<IrVar, IrVar>,
    pushed_again: HashMap<IrVar, Pushed<'a>>,
    uses: HashMap<IrVar, usize>,
    /// The parameters of the blocks that end a `HandleScope`.
    handle_results: HashSet<IrVar>,
    /// The block being planned, whose instructions before `cursor` aren't
    /// planned yet.
    instrs: &'a [IrInstr],
    cursor: usize,
    /// The block's parameter, while it can stay on the stack where the jump
    /// left it.
    stack_param: Option<IrVar>,
    param_taken: bool,
}

impl<'a> Planner<'a> {
    fn new(function: &'a IrFunction, names: &mut dyn Names) -> Self {
        let mut planner = Planner {
            function,
            copies: HashMap::new(),
            pushed_again: HashMap::new(),
            uses: HashMap::new(),
            handle_results: function.handle_results().collect(),
            instrs: &[],
            cursor: 0,
            stack_param: None,
            param_taken: false,
        };
        for (index, param) in function.captured_params().iter().enumerate() {
            planner.pushed_again.insert(param.var, Pushed::Capture(index));
        }
        for instr in function.blocks.iter().flat_map(|block| &block.instrs) {
            let IrInstr::Assign { dest, expr, .. } = instr else { continue };
            match expr {
                IrExpr::Var(source) => {
                    let source = planner.original(*source);
                    planner.copies.insert(*dest, source);
                }
                // The compiler looks a name up in the symbol table, which
                // holds the parameters too.
                IrExpr::LoadName(name) => match planner.param_named(*name) {
                    Some(param) => {
                        planner.copies.insert(*dest, param);
                    }
                    None => {
                        planner.pushed_again.insert(*dest, Pushed::Expr(expr));
                    }
                },
                IrExpr::Const(_) | IrExpr::None | IrExpr::EmptyList => {
                    planner.pushed_again.insert(*dest, Pushed::Expr(expr));
                }
                IrExpr::MakeClosure(id, _) if *id == function.id => {
                    planner.pushed_again.insert(*dest, Pushed::Itself);
                }
                IrExpr::MemberAccess { object, member, .. } => {
                    if let Some(Pushed::Expr(IrExpr::LoadName(module))) =
                        planner.pushed_again.get(object)
                        && let Some(member) = names.module_member(*module, *member)
                    {
                        planner.pushed_again.insert(*dest, Pushed::Member(member));
                    }
                }
                _ => {}
            }
        }
        planner
    }

    fn param_named(&self, name: Identifier) -> Option<IrVar> {
        self.function.params.iter().rfind(|param| param.name == name).map(|param| param.var)
    }

    fn original(&self, var: IrVar) -> IrVar {
        self.copies.get(&var).copied().unwrap_or(var)
    }

    fn uses(&self, var: IrVar) -> usize {
        self.uses.get(&var).copied().unwrap_or(0)
    }

    /// Counts each variable's reads, leaving out those of unused field reads,
    /// tests and closures, which aren't compiled.
    fn count_uses(&mut self) {
        for block in self.function.blocks.iter().rev() {
            match &block.terminator {
                IrTerminator::Jump(_, args, _) => self.add_uses(args),
                IrTerminator::TailCall { callee, args, .. } => self.add_call_uses(callee, args),
                IrTerminator::Branch { cond: var, .. } | IrTerminator::Return(var, _) => {
                    self.add_uses(&[*var]);
                }
                IrTerminator::Unreachable(_) => {}
            }
            for instr in block.instrs.iter().rev() {
                match instr {
                    IrInstr::Assign { expr, .. } if !self.is_skipped(instr) => {
                        self.add_uses(&expr.operands());
                    }
                    IrInstr::Call { target, args, .. } => self.add_call_uses(target, args),
                    IrInstr::HandleScope { arms, initial_state, .. } => {
                        for arm in arms {
                            self.add_uses(&arm.capture_vars);
                        }
                        self.add_uses(initial_state.as_slice());
                    }
                    _ => {}
                }
            }
        }
    }

    fn add_uses(&mut self, vars: &[IrVar]) {
        for &var in vars {
            *self.uses.entry(self.original(var)).or_default() += 1;
        }
    }

    fn add_call_uses(&mut self, target: &IrCallTarget, args: &[IrVar]) {
        self.add_uses(args);
        if let Some(callee) = self.callee_var(target) {
            self.add_uses(&[callee]);
        }
    }

    fn callee_var(&self, target: &IrCallTarget) -> Option<IrVar> {
        match target {
            IrCallTarget::Var(var) => Some(*var),
            IrCallTarget::Named(name) => self.param_named(*name),
            _ => None,
        }
    }

    /// Whether `instr` needs no code of its own.
    fn is_skipped(&self, instr: &IrInstr) -> bool {
        let IrInstr::Assign { dest, expr, .. } = instr else { return false };
        self.copies.contains_key(dest)
            || self.pushed_again.contains_key(dest)
            || self.uses(*dest) == 0
                && matches!(
                    expr,
                    IrExpr::MakeClosure(..)
                        | IrExpr::TagTest { .. }
                        | IrExpr::ListTest { .. }
                        | IrExpr::AdtTagTest { .. }
                        | IrExpr::TupleArityTest { .. }
                        | IrExpr::TagPayload { .. }
                        | IrExpr::ListHead { .. }
                        | IrExpr::ListTail { .. }
                        | IrExpr::AdtField { .. }
                        | IrExpr::TupleFieldAccess { .. }
                )
    }

    /// Plans a block from its end to its start, so each value's consumer is
    /// known before the value.
    fn plan_block(
        &mut self,
        block: &'a IrBlock,
        names: &mut dyn Names,
    ) -> CompileResult<StackBlock<'a>> {
        self.instrs = &block.instrs;
        self.cursor = block.instrs.len();
        self.param_taken = false;
        self.stack_param = match block.params[..] {
            [ref param] if self.uses(param.var) == 1 => Some(param.var),
            _ => None,
        };

        let exit_span = terminator_metadata(&block.terminator).span;
        let (last, exit) = self.plan_exit(&block.terminator, exit_span, names)?;
        let mut pieces = vec![last];
        while let Some(piece) = self.plan_statement(names)? {
            pieces.push(piece);
        }
        // The jumps here left the arguments on the stack, the last on top.
        if !self.param_taken {
            let stores = block.params.iter().rev().map(|param| Step {
                op: if self.uses(param.var) == 0 {
                    StackOp::Discard
                } else {
                    StackOp::Store(param.var)
                },
                span: None,
            });
            pieces.push(stores.collect());
        }
        // The handled body jumps here with its value, which stays on the stack.
        if block.params.iter().any(|param| self.handle_results.contains(&param.var)) {
            pieces.push(vec![Step { op: StackOp::EndHandle, span: None }]);
        }
        let steps = pieces.into_iter().rev().flatten().collect();
        Ok(StackBlock { id: block.id, steps, exit, exit_span })
    }

    fn plan_exit(
        &mut self,
        terminator: &'a IrTerminator,
        span: Option<Span>,
        names: &mut dyn Names,
    ) -> CompileResult<(Vec<Step<'a>>, Exit)> {
        Ok(match terminator {
            IrTerminator::Return(var, _) => (self.operand(*var, true, span, names)?, Exit::Return),
            IrTerminator::Jump(target, args, _) => {
                (self.operands(args, true, span, names)?, Exit::Jump(*target))
            }
            IrTerminator::TailCall { callee, args, .. } => {
                let (mut steps, call) = self.call(callee, args, true, span, names)?;
                match call {
                    StackOp::CallPrimop(..) | StackOp::MakeAdt(..) => {
                        steps.push(Step { op: call, span });
                        (steps, Exit::Return)
                    }
                    StackOp::CallSelf(arity) => (steps, Exit::TailCallSelf(arity)),
                    _ => (steps, Exit::TailCall(args.len())),
                }
            }
            IrTerminator::Branch { cond, then_block, else_block, .. } => {
                let (steps, test) = self.test(*cond, span, names)?;
                let (then_block, else_block) = (*then_block, *else_block);
                (steps, Exit::Branch { test, then_block, else_block })
            }
            IrTerminator::Unreachable(_) => (Vec::new(), Exit::Unreachable),
        })
    }

    /// A branch's condition. A test made only for it needs no Bool.
    fn test(
        &mut self,
        cond: IrVar,
        span: Option<Span>,
        names: &mut dyn Names,
    ) -> CompileResult<(Vec<Step<'a>>, Test)> {
        let Some((instr, drops)) = self.take_if_last(self.original(cond)) else {
            return Ok((self.operand(cond, true, span, names)?, Test::Truthy));
        };
        let span = instr_metadata(instr).span.or(span);
        let (mut steps, test) = match instr {
            IrInstr::Assign { expr: IrExpr::Binary(op, left, right), .. } if is_comparison(*op) => {
                (self.compared(*op, *left, *right, true, span, names)?, Test::Compare(*op))
            }
            IrInstr::Assign { expr: IrExpr::TagTest { value, tag: IrTagTest::None }, .. } => {
                let mut steps = self.operand(*value, true, span, names)?;
                steps.push(Step { op: StackOp::Push(&IrExpr::None), span });
                (steps, Test::Compare(IrBinaryOp::Eq))
            }
            IrInstr::Assign { expr: expr @ IrExpr::AdtTagTest { value, constructor }, .. } => {
                let mut steps = self.operand(*value, true, span, names)?;
                if let [Step { op: StackOp::Load { var, .. }, .. }] = steps[..] {
                    (Vec::new(), Test::IsAdt { var, constructor: *constructor })
                } else {
                    steps.push(Step { op: StackOp::Apply(expr), span });
                    (steps, Test::Truthy)
                }
            }
            _ => (self.result(instr, true, names)?, Test::Truthy),
        };
        steps.extend(drops);
        Ok((steps, test))
    }

    /// The last unplanned instruction, with what it leaves stored or
    /// discarded, or `None` at the block's start.
    fn plan_statement(&mut self, names: &mut dyn Names) -> CompileResult<Option<Vec<Step<'a>>>> {
        let Some(instr) = self.step_back() else { return Ok(None) };
        let span = instr_metadata(instr).span;
        let dest = match instr {
            IrInstr::AetherDrop { var, .. } => {
                let op = StackOp::Drop(self.original(*var));
                return Ok(Some(vec![Step { op, span }]));
            }
            IrInstr::Assign { dest, expr, .. } => {
                if let Some(steps) = self.two_fields(*dest, expr, span) {
                    return Ok(Some(steps));
                }
                *dest
            }
            IrInstr::Call { dest, .. } => *dest,
            IrInstr::HandleScope { arms, initial_state, .. } => {
                return Ok(Some(self.handle(instr, arms, *initial_state, span, names)?));
            }
        };
        let mut steps = self.result(instr, true, names)?;
        let op = if self.uses(dest) == 0 { StackOp::Discard } else { StackOp::Store(dest) };
        steps.push(Step { op, span });
        Ok(Some(steps))
    }

    /// A handler's clauses and state, and its installation.
    fn handle(
        &mut self,
        instr: &'a IrInstr,
        arms: &[HandleScopeArm],
        state: Option<IrVar>,
        span: Option<Span>,
        names: &mut dyn Names,
    ) -> CompileResult<Vec<Step<'a>>> {
        let mut pieces = vec![vec![Step { op: StackOp::Handle(instr), span }]];
        if let Some(state) = state {
            pieces.push(self.operand(state, false, span, names)?);
        }
        for (index, arm) in arms.iter().enumerate().rev() {
            let captures = &arm.capture_vars;
            pieces.push(vec![Step { op: StackOp::Clause(arm.function_id, captures.len()), span }]);
            pieces.push(self.operands(captures, index == 0, span, names)?);
        }
        Ok(pieces.into_iter().rev().flatten().collect())
    }

    /// Fields 0 and 1 of an ADT, read one after the other, in one step.
    fn two_fields(
        &mut self,
        second: IrVar,
        expr: &IrExpr,
        span: Option<Span>,
    ) -> Option<Vec<Step<'a>>> {
        let IrExpr::AdtField { value, index: 1 } = expr else { return None };
        let adt = self.original(*value);
        let before = self.cursor;
        let first =
            match self.step_back() {
                Some(IrInstr::Assign {
                    dest, expr: IrExpr::AdtField { value, index: 0 }, ..
                }) if self.original(*value) == adt => *dest,
                _ => {
                    self.cursor = before;
                    return None;
                }
            };
        let ops = [
            self.read_only(adt, span).op,
            StackOp::TwoFields,
            StackOp::Store(second),
            StackOp::Store(first),
        ];
        Some(ops.into_iter().map(|op| Step { op, span }).collect())
    }

    /// Takes the last unplanned instruction that needs code.
    fn step_back(&mut self) -> Option<&'a IrInstr> {
        while self.cursor > 0 {
            self.cursor -= 1;
            let instr = &self.instrs[self.cursor];
            if !self.is_skipped(instr) {
                return Some(instr);
            }
        }
        None
    }

    /// Takes the instruction defining `var`, if it is the last unplanned one
    /// and nothing else reads it. Drops after it leave the stack as it is, so
    /// they are returned to run once the value is on it.
    fn take_if_last(&mut self, var: IrVar) -> Option<(&'a IrInstr, Vec<Step<'a>>)> {
        if self.uses(var) != 1 {
            return None;
        }
        let before = self.cursor;
        let mut drops = Vec::new();
        while let Some(instr) = self.step_back() {
            match instr {
                IrInstr::AetherDrop { var, metadata } => {
                    let op = StackOp::Drop(self.original(*var));
                    drops.push(Step { op, span: metadata.span });
                }
                IrInstr::Assign { dest, .. } | IrInstr::Call { dest, .. } if *dest == var => {
                    drops.reverse();
                    return Some((instr, drops));
                }
                _ => break,
            }
        }
        self.cursor = before;
        None
    }

    /// Pushes `vars` in order. `bottom` says that nothing else is below them.
    fn operands(
        &mut self,
        vars: &[IrVar],
        bottom: bool,
        span: Option<Span>,
        names: &mut dyn Names,
    ) -> CompileResult<Vec<Step<'a>>> {
        let mut pieces = Vec::with_capacity(vars.len());
        for (index, var) in vars.iter().enumerate().rev() {
            pieces.push(self.operand(*var, bottom && index == 0, span, names)?);
        }
        Ok(pieces.into_iter().rev().flatten().collect())
    }

    fn operand(
        &mut self,
        var: IrVar,
        bottom: bool,
        span: Option<Span>,
        names: &mut dyn Names,
    ) -> CompileResult<Vec<Step<'a>>> {
        let var = self.original(var);
        if let Some(pushed) = self.pushed_again.get(&var) {
            return Ok(vec![Step { op: pushed.op(), span }]);
        }
        if let Some((instr, drops)) = self.take_if_last(var) {
            let mut steps = self.result(instr, bottom, names)?;
            steps.extend(drops);
            return Ok(steps);
        }
        // The jump here left the block's parameter at the bottom. It can stay
        // if the first thing the block does is read it.
        if bottom && self.stack_param == Some(var) {
            let before = self.cursor;
            if self.step_back().is_none() {
                self.param_taken = true;
                return Ok(Vec::new());
            }
            self.cursor = before;
        }
        Ok(vec![Step { op: StackOp::Load { var, last: false }, span }])
    }

    /// The steps that leave `instr`'s result on the stack.
    fn result(
        &mut self,
        instr: &'a IrInstr,
        bottom: bool,
        names: &mut dyn Names,
    ) -> CompileResult<Vec<Step<'a>>> {
        let span = instr_metadata(instr).span;
        match instr {
            IrInstr::Assign { expr, .. } => self.value(expr, bottom, span, names),
            IrInstr::Call { target, args, .. } => {
                let (mut steps, call) = self.call(target, args, bottom, span, names)?;
                steps.push(Step { op: call, span });
                Ok(steps)
            }
            IrInstr::HandleScope { .. } | IrInstr::AetherDrop { .. } => {
                unreachable!("neither a handler nor a drop has a result of its own")
            }
        }
    }

    fn value(
        &mut self,
        expr: &'a IrExpr,
        bottom: bool,
        span: Option<Span>,
        names: &mut dyn Names,
    ) -> CompileResult<Vec<Step<'a>>> {
        let mut steps = match expr {
            IrExpr::InterpolatedString(parts) => {
                return self.interpolated(parts, bottom, span, names);
            }
            IrExpr::Binary(op @ (IrBinaryOp::And | IrBinaryOp::Or), left, right) => {
                // The right side may be skipped, so it can't be worked out
                // here.
                let right = self.read_only(*right, span);
                let mut steps = self.operand(*left, bottom, span, names)?;
                steps.push(Step { op: StackOp::SkipIf(matches!(op, IrBinaryOp::Or)), span });
                steps.push(right);
                steps.push(Step { op: StackOp::EndSkip, span });
                return Ok(steps);
            }
            IrExpr::Binary(op, left, right) => {
                let mut steps = self.compared(*op, *left, *right, bottom, span, names)?;
                // Numbers and strings gain nothing from a move, and two copies
                // can be fused with the operator.
                if !is_comparison(*op) {
                    copy_operands(&mut steps);
                }
                steps
            }
            IrExpr::Index { left, index } => {
                let index = self.operand(*index, false, span, names)?;
                let mut steps = self.operand(*left, bottom, span, names)?;
                if let [Step { op, .. }] = &mut steps[..]
                    && let StackOp::Load { var, .. } = *op
                {
                    *op = StackOp::LoadIndexed { var, last: false, in_place: false };
                    steps.extend(index);
                    steps.push(Step { op: StackOp::Index { left: var, in_place: false }, span });
                    return Ok(steps);
                }
                steps.extend(index);
                steps
            }
            _ => self.operands(&expr.operands(), bottom, span, names)?,
        };
        steps.push(Step { op: StackOp::Apply(expr), span });
        Ok(steps)
    }

    /// A binary operator's operands, in the order its opcode takes them.
    fn compared(
        &mut self,
        op: IrBinaryOp,
        left: IrVar,
        right: IrVar,
        bottom: bool,
        span: Option<Span>,
        names: &mut dyn Names,
    ) -> CompileResult<Vec<Step<'a>>> {
        // `a < b` is `b > a`.
        let operands = if matches!(op, IrBinaryOp::Lt) { [right, left] } else { [left, right] };
        self.operands(&operands, bottom, span, names)
    }

    fn read_only(&self, var: IrVar, span: Option<Span>) -> Step<'a> {
        let var = self.original(var);
        let op = match self.pushed_again.get(&var) {
            Some(pushed) => pushed.op(),
            None => StackOp::Load { var, last: false },
        };
        Step { op, span }
    }

    fn interpolated(
        &mut self,
        parts: &'a [IrStringPart],
        bottom: bool,
        span: Option<Span>,
        names: &mut dyn Names,
    ) -> CompileResult<Vec<Step<'a>>> {
        if parts.is_empty() {
            return Ok(vec![Step { op: StackOp::Text(""), span }]);
        }
        let mut pieces = Vec::with_capacity(parts.len());
        for (index, part) in parts.iter().enumerate().rev() {
            let mut steps = match part {
                IrStringPart::Literal(text) => vec![Step { op: StackOp::Text(text), span }],
                IrStringPart::Interpolation(var) => {
                    let mut steps = self.operand(*var, bottom && index == 0, span, names)?;
                    steps.push(Step { op: StackOp::ToText, span });
                    steps
                }
            };
            if index > 0 {
                steps.push(Step { op: StackOp::Concat, span });
            }
            pieces.push(steps);
        }
        Ok(pieces.into_iter().rev().flatten().collect())
    }

    /// A call's operands and the call itself.
    fn call(
        &mut self,
        target: &'a IrCallTarget,
        args: &[IrVar],
        bottom: bool,
        span: Option<Span>,
        names: &mut dyn Names,
    ) -> CompileResult<(Vec<Step<'a>>, StackOp<'a>)> {
        if let Some(callee) = self.callee_var(target) {
            let callee = self.original(callee);
            let calls_itself = match self.pushed_again.get(&callee) {
                Some(Pushed::Itself) => true,
                Some(Pushed::Expr(IrExpr::LoadName(name))) => names.is_current_function(*name),
                _ => false,
            };
            if calls_itself {
                let steps = self.operands(args, bottom, span, names)?;
                return Ok((steps, StackOp::CallSelf(args.len())));
            }
            let vars: Vec<IrVar> = std::iter::once(callee).chain(args.iter().copied()).collect();
            let steps = self.operands(&vars, bottom, span, names)?;
            return Ok((steps, StackOp::Call(args.len())));
        }
        Ok(match names.callee(target, args.len())? {
            Callee::Primop(op) => {
                (self.operands(args, bottom, span, names)?, StackOp::CallPrimop(op, args.len()))
            }
            Callee::Constructor(name) => {
                (self.operands(args, bottom, span, names)?, StackOp::MakeAdt(name, args.len()))
            }
            Callee::Itself => {
                (self.operands(args, bottom, span, names)?, StackOp::CallSelf(args.len()))
            }
            Callee::Value(binding) => {
                let mut steps = self.operands(args, false, span, names)?;
                steps.insert(0, Step { op: StackOp::PushBinding(binding), span });
                (steps, StackOp::Call(args.len()))
            }
        })
    }
}

/// Makes an operator's operands copies, when both are locals.
fn copy_operands(steps: &mut [Step<'_>]) {
    if let [Step { op: left, .. }, Step { op: right, .. }] = steps
        && let (StackOp::Load { var: a, .. }, StackOp::Load { var: b, .. }) = (&*left, &*right)
    {
        (*left, *right) = (StackOp::Copy(*a), StackOp::Copy(*b));
    }
}

fn is_comparison(op: IrBinaryOp) -> bool {
    matches!(
        op,
        IrBinaryOp::Eq
            | IrBinaryOp::NotEq
            | IrBinaryOp::Lt
            | IrBinaryOp::Le
            | IrBinaryOp::Gt
            | IrBinaryOp::Ge
    )
}

fn instr_metadata(instr: &IrInstr) -> &IrMetadata {
    match instr {
        IrInstr::Assign { metadata, .. }
        | IrInstr::Call { metadata, .. }
        | IrInstr::HandleScope { metadata, .. }
        | IrInstr::AetherDrop { metadata, .. } => metadata,
    }
}

fn terminator_metadata(terminator: &IrTerminator) -> &IrMetadata {
    match terminator {
        IrTerminator::Jump(_, _, metadata)
        | IrTerminator::Return(_, metadata)
        | IrTerminator::TailCall { metadata, .. }
        | IrTerminator::Unreachable(metadata)
        | IrTerminator::Branch { metadata, .. } => metadata,
    }
}

/// Turns a jump to a block that only returns the value left on the stack into
/// that return, and removes such blocks.
fn return_at_once(blocks: &mut Vec<StackBlock<'_>>) {
    let only_return: HashMap<BlockId, Option<Span>> = blocks
        .iter()
        .skip(1)
        .filter(|block| block.steps.is_empty() && matches!(block.exit, Exit::Return))
        .map(|block| (block.id, block.exit_span))
        .collect();
    for block in blocks.iter_mut() {
        if let Exit::Jump(target) = &block.exit
            && let Some(span) = only_return.get(target)
        {
            block.exit_span = *span;
            block.exit = Exit::Return;
        }
    }
    blocks.retain(|block| !only_return.contains_key(&block.id));
}

/// Makes a call whose value is returned a tail call.
///
/// @KI-279: `tail_call_introduction` leaves out a call with drops after it,
/// such as one that was lent a closure. The return releases those locals, so
/// by now their drops are gone, and the call is the last step.
fn add_tail_calls(blocks: &mut [StackBlock<'_>]) {
    for block in blocks.iter_mut().filter(|block| matches!(block.exit, Exit::Return)) {
        let exit = match block.steps.last().map(|step| &step.op) {
            Some(StackOp::Call(arity)) => Exit::TailCall(*arity),
            Some(StackOp::CallSelf(arity)) => Exit::TailCallSelf(*arity),
            _ => continue,
        };
        block.exit = exit;
        block.exit_span = block.steps.pop().and_then(|step| step.span);
    }
}

/// Marks each local's last reads, and removes the drops of locals that are
/// still read or already moved.
fn find_last_reads(blocks: &mut [StackBlock<'_>], function: &IrFunction) {
    let scalars = scalar_vars(function);
    let mut locals: HashSet<IrVar> =
        function.explicit_params().iter().map(|param| param.var).collect();
    for step in blocks.iter().flat_map(|block| &block.steps) {
        if let StackOp::Store(var) = &step.op {
            locals.insert(*var);
        }
    }
    let mut live_in: HashMap<BlockId, HashSet<IrVar>> = HashMap::new();
    for block in blocks.iter_mut().rev() {
        let mut live: HashSet<IrVar> = HashSet::new();
        let mut live_after = |target: &BlockId| {
            live.extend(live_in.get(target).into_iter().flatten().copied());
        };
        match &block.exit {
            Exit::Jump(target) => live_after(target),
            Exit::Branch { test, then_block, else_block } => {
                live_after(then_block);
                live_after(else_block);
                if let Test::IsAdt { var, .. } = test {
                    live.insert(*var);
                }
            }
            Exit::Return | Exit::TailCall(_) | Exit::TailCallSelf(_) | Exit::Unreachable => {}
        }

        // Until a step that could see a released value, the return that
        // follows releases everything anyway.
        let mut only_returns = matches!(block.exit, Exit::Return);
        let mut drops: HashMap<IrVar, usize> = HashMap::new();
        let mut useless = HashSet::new();
        let mut indexed = Vec::new();
        for (position, step) in block.steps.iter_mut().enumerate().rev() {
            let mut read = |var: IrVar, last: &mut bool, live: &mut HashSet<IrVar>| {
                let is_last = live.insert(var);
                *last = is_last && !scalars.contains(&var);
                if is_last {
                    useless.extend(drops.remove(&var));
                }
            };
            match &mut step.op {
                StackOp::Load { var, last } => read(*var, last, &mut live),
                // Reading the array in place leaves it in its slot, so an
                // update after its last read would find it shared.
                StackOp::Index { left, in_place } => {
                    *in_place = only_returns || live.contains(left);
                    if *in_place {
                        live.insert(*left);
                    }
                    indexed.push(*in_place);
                }
                StackOp::Copy(var) => {
                    live.insert(*var);
                }
                StackOp::LoadIndexed { var, last, in_place } => {
                    *in_place = indexed.pop().unwrap_or(false);
                    if !*in_place {
                        read(*var, last, &mut live);
                    }
                }
                StackOp::Store(var) => {
                    live.remove(var);
                }
                StackOp::Drop(var) => {
                    if only_returns
                        || live.contains(var)
                        || scalars.contains(var)
                        || !locals.contains(var)
                    {
                        useless.insert(position);
                    } else if let Some(earlier) = drops.insert(*var, position) {
                        useless.insert(earlier);
                    }
                }
                StackOp::Call(_)
                | StackOp::CallSelf(_)
                | StackOp::CallPrimop(..)
                | StackOp::Apply(
                    IrExpr::Perform { .. } | IrExpr::DropReuse(_) | IrExpr::IsUnique(_),
                ) => only_returns = false,
                _ => {}
            }
        }
        let mut position = 0;
        block.steps.retain(|_| {
            position += 1;
            !useless.contains(&(position - 1))
        });
        live_in.insert(block.id, live);
    }
}

/// Gives each local a slot, free for another one after its last read. The
/// blocks are in an order where nothing reads a local before its store or after
/// the last read in the order, so the reads in between can be ignored.
fn assign_slots(
    blocks: &[StackBlock<'_>],
    function: &IrFunction,
    param_slots: &[usize],
    new_slot: &mut dyn FnMut() -> usize,
) -> HashMap<IrVar, usize> {
    let mut last_position: HashMap<IrVar, usize> = HashMap::new();
    let mut position = 0;
    for block in blocks {
        for step in &block.steps {
            position += 1;
            match &step.op {
                StackOp::Load { var, .. }
                | StackOp::Copy(var)
                | StackOp::LoadIndexed { var, .. }
                | StackOp::Index { left: var, .. }
                | StackOp::Store(var)
                | StackOp::Drop(var) => {
                    last_position.insert(*var, position);
                }
                _ => {}
            }
        }
        position += 1;
        if let Exit::Branch { test: Test::IsAdt { var, .. }, .. } = &block.exit {
            last_position.insert(*var, position);
        }
    }

    let mut slots: HashMap<IrVar, usize> = HashMap::new();
    // The slots in use, by the position after which each is free.
    let mut busy: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut free: BTreeSet<usize> = BTreeSet::new();
    for (param, &slot) in function.explicit_params().iter().zip(param_slots) {
        slots.insert(param.var, slot);
        busy.insert((last_position.get(&param.var).copied().unwrap_or(0), slot));
    }
    position = 0;
    for block in blocks {
        for step in &block.steps {
            position += 1;
            let StackOp::Store(var) = &step.op else { continue };
            while let Some(&(end, slot)) = busy.first()
                && end < position
            {
                busy.pop_first();
                free.insert(slot);
            }
            let slot = free.pop_first().unwrap_or_else(&mut *new_slot);
            slots.insert(*var, slot);
            busy.insert((last_position[var], slot));
        }
        position += 1;
    }
    slots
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
