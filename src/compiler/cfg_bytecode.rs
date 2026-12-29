use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use crate::cfg::{
    BlockId, FunctionId, IrBinaryOp, IrCallTarget, IrConst, IrExpr, IrFunction, IrInstr,
    IrListTest, IrProgram, IrTagTest, IrTerminator, IrVar,
};
use crate::{
    aether::tail_resumptive::HandleKind,
    bytecode::{
        debug_info::{FunctionDebugInfo, Location},
        op_code::{MAX_SHORT_LOCAL, OpCode},
    },
    compiler::binding::{Binding, ModuleMember},
    core::{CorePrimOp, to_ir::primop::primop_name},
    diagnostics::{Diagnostic, DiagnosticBuilder, position::Span},
    runtime::{
        compiled_function::CompiledFunction, ctor_id::CtorId,
        handler_descriptor::HandlerDescriptor, perform_descriptor::PerformDescriptor, value::Value,
    },
    syntax::symbol::Symbol,
};

use super::{
    CompileResult, Compiler,
    cfg_stack_code::{self, Callee, Exit, Names, StackOp, Step, Test},
};

impl Compiler {
    /// Whether the CFG path can compile `function`, not counting the functions
    /// inside it. It needs every block to come after its predecessors, as
    /// `order_blocks` leaves them, and can't compile a `return` inside a
    /// handled body, which would leave the handler installed.
    pub(super) fn can_compile_ir_cfg_function(function: &IrFunction) -> bool {
        let Some(entry) = function.blocks.first() else { return false };
        if entry.id != function.entry {
            return false;
        }
        let block_indices: HashMap<_, _> =
            function.blocks.iter().enumerate().map(|(index, block)| (block.id, index)).collect();
        let goes_forward = |from: usize, target: &BlockId, args: usize| {
            block_indices
                .get(target)
                .is_some_and(|&to| to > from && function.blocks[to].params.len() == args)
        };
        function.blocks.iter().enumerate().all(|(index, block)| {
            block.instrs.iter().all(|instr| match instr {
                IrInstr::Assign { expr, .. } => !matches!(expr, IrExpr::Handle { .. }),
                IrInstr::Call { .. } | IrInstr::AetherDrop { .. } => true,
                IrInstr::HandleScope { body_entry, dest, .. } => {
                    Self::handled_body_ends(function, &block_indices, *body_entry, *dest)
                }
            }) && match &block.terminator {
                IrTerminator::Jump(target, args, _) => goes_forward(index, target, args.len()),
                IrTerminator::Branch { then_block, else_block, .. } => {
                    goes_forward(index, then_block, 0) && goes_forward(index, else_block, 0)
                }
                IrTerminator::Return(..)
                | IrTerminator::TailCall { .. }
                | IrTerminator::Unreachable(_) => true,
            }
        })
    }

    /// Whether every way through a handled body comes out at the block that
    /// takes its value, `result`.
    fn handled_body_ends(
        function: &IrFunction,
        block_indices: &HashMap<BlockId, usize>,
        body_entry: BlockId,
        result: IrVar,
    ) -> bool {
        let mut seen = HashSet::new();
        let mut to_visit = vec![body_entry];
        let mut ends = false;
        while let Some(id) = to_visit.pop() {
            let Some(&index) = block_indices.get(&id) else { return false };
            let block = &function.blocks[index];
            if block.params.iter().any(|param| param.var == result) {
                ends = true;
                continue;
            }
            if !seen.insert(id) {
                continue;
            }
            match &block.terminator {
                IrTerminator::Jump(target, ..) => to_visit.push(*target),
                IrTerminator::Branch { then_block, else_block, .. } => {
                    to_visit.extend([*then_block, *else_block]);
                }
                IrTerminator::Return(..) | IrTerminator::TailCall { .. } => return false,
                IrTerminator::Unreachable(_) => {}
            }
        }
        ends
    }

    /// Compiles `function`'s body from its CFG, or returns `None` if the AST
    /// compiler has to.
    pub(super) fn try_compile_ir_cfg_function_body(
        &mut self,
        program: &IrProgram,
        function: &IrFunction,
        current_name: Symbol,
    ) -> Option<CompileResult<()>> {
        if !Self::can_compile_ir_cfg_function(function) {
            return None;
        }
        let mut param_slots = Vec::with_capacity(function.params.len());
        for param in &function.params {
            param_slots.push(self.symbol_table.resolve(param.name)?.index);
        }
        let mut inner = InnerFunctions { program, constants: HashMap::new() };
        Some(self.compile_ir_cfg_function_body(
            function,
            &param_slots,
            Some(current_name),
            &mut inner,
        ))
    }

    /// The constant that holds the lambda or nested function `id`, compiled
    /// the first time it is asked for.
    fn inner_function_constant(
        &mut self,
        id: FunctionId,
        inner: &mut InnerFunctions<'_>,
    ) -> CompileResult<usize> {
        if let Some(&index) = inner.constants.get(&id) {
            return Ok(index);
        }
        let program = inner.program;
        let function =
            program.function(id).filter(|function| Self::can_compile_ir_cfg_function(function));
        let Some(function) = function else {
            return Err(Self::boxed(Diagnostic::warning("the CFG path can't compile a lambda")));
        };
        // Functions that call each other each need the other's constant.
        let index = self.add_constant(Value::None);
        inner.constants.insert(id, index);

        // @KI-279: Core has resolved every local name, so a name left in the
        // body is a global. The enclosing function's own names must not hide
        // it.
        let mut enclosing = std::mem::take(&mut self.symbol_table);
        self.symbol_table = std::mem::take(enclosing.globals_mut());
        self.enter_scope();
        if self.profiling
            && let Some(name) = function.name
        {
            self.emit_enter_cost_centre(name);
        }
        let param_slots: Vec<usize> = function
            .explicit_params()
            .iter()
            .map(|_| self.symbol_table.define_temp().index)
            .collect();
        let result = self.compile_ir_cfg_function_body(function, &param_slots, None, inner);
        let num_locals = self.symbol_table.num_definitions;
        let (instructions, locations, mut files, effect_summary) = self.leave_scope();
        *enclosing.globals_mut() = std::mem::take(&mut self.symbol_table);
        self.symbol_table = enclosing;
        result?;

        let file_id = files.iter().position(|file| *file == self.file_path).unwrap_or_else(|| {
            files.push(self.file_path.clone());
            files.len() - 1
        });
        let boundary = Location { file_id: file_id as u32, span: function.body_span };
        let name = function.name.map(|name| self.sym(name).to_string());
        let debug_info = FunctionDebugInfo::new(name, files, locations)
            .with_boundary_location(Some(boundary))
            .with_effect_summary(effect_summary);
        let arity = param_slots.len();
        let compiled = CompiledFunction::new(instructions, num_locals, arity, Some(debug_info));
        self.constants[index] = Value::Function(Arc::new(compiled));
        Ok(index)
    }

    fn compile_ir_cfg_function_body(
        &mut self,
        function: &IrFunction,
        param_slots: &[usize],
        current_name: Option<Symbol>,
        inner: &mut InnerFunctions<'_>,
    ) -> CompileResult<()> {
        let mut new_slots = 0;
        let first_slot = self.symbol_table.num_definitions;
        let code = cfg_stack_code::plan(
            function,
            param_slots,
            &mut CfgNames {
                compiler: self,
                current_name,
                effects_checked: current_name.is_none() || function.has_inner_functions(),
            },
            &mut || {
                new_slots += 1;
                first_slot + new_slots - 1
            },
        )?;
        for _ in 0..new_slots {
            self.symbol_table.define_temp();
        }

        // Every jump goes forward, so a block's jumps are all known, and
        // patched, where it starts.
        let mut pending: HashMap<BlockId, Vec<PendingJump>> = HashMap::new();
        let mut falls_into = function.blocks.first().map(|block| block.id);
        for (index, block) in code.blocks.iter().enumerate() {
            let jumps = pending.remove(&block.id).unwrap_or_default();
            let (with_value, mut plain): (Vec<_>, Vec<_>) =
                jumps.into_iter().partition(|jump| jump.leaves_value);
            if !with_value.is_empty() {
                // `OpJumpNotTruthy` leaves the value it tested when it jumps.
                // Whatever else reaches this block enters below the pop.
                if falls_into == Some(block.id) {
                    let position = self.emit(OpCode::OpJump, &[9999]);
                    plain.push(PendingJump { position, leaves_value: false });
                }
                self.patch_jumps(&with_value);
                self.emit(OpCode::OpPop, &[]);
            }
            self.patch_jumps(&plain);

            self.encode_steps(&block.steps, &code.slots, inner)?;

            let next = code.blocks.get(index + 1).map(|next| next.id);
            falls_into = None;
            let previous_span = std::mem::replace(&mut self.current_span, block.exit_span);
            match &block.exit {
                Exit::Return => self.emit_cfg_return(&block.steps, &code.slots),
                Exit::TailCall(1) => {
                    self.emit(OpCode::OpTailCall1, &[]);
                }
                Exit::TailCall(arity) => {
                    self.emit(OpCode::OpTailCall, &[*arity]);
                }
                Exit::TailCallSelf(arity) => {
                    self.emit(OpCode::OpTailCallSelf, &[*arity]);
                }
                Exit::Jump(target) => {
                    if next == Some(*target) {
                        falls_into = next;
                    } else {
                        let position = self.emit(OpCode::OpJump, &[9999]);
                        let jump = PendingJump { position, leaves_value: false };
                        pending.entry(*target).or_default().push(jump);
                    }
                }
                Exit::Branch { test, then_block, else_block } => {
                    let jump = self.encode_test(test, &code.slots);
                    pending.entry(*else_block).or_default().push(jump);
                    if next == Some(*then_block) {
                        falls_into = next;
                    } else {
                        let position = self.emit(OpCode::OpJump, &[9999]);
                        let jump = PendingJump { position, leaves_value: false };
                        pending.entry(*then_block).or_default().push(jump);
                    }
                }
                Exit::Unreachable => {
                    self.emit_constant_value(Value::String(Rc::new(
                        "entered unreachable CFG block".to_string(),
                    )));
                    self.emit(OpCode::OpPrimOp, &[CorePrimOp::Panic.id() as usize, 1]);
                    self.emit(OpCode::OpReturnCheck, &[]);
                    self.emit(OpCode::OpReturnValue, &[]);
                }
            }
            self.current_span = previous_span;
        }
        Ok(())
    }

    /// Points `jumps` at the next instruction.
    fn patch_jumps(&mut self, jumps: &[PendingJump]) {
        let target = self.current_instructions().len();
        for jump in jumps {
            // The target is the last operand of every jump.
            let position = jump.position;
            let opcode = OpCode::from(self.current_instructions()[position]);
            let operand = position + if opcode == OpCode::OpIsAdtJumpLocal { 4 } else { 1 };
            let bytes = (target as u16).to_be_bytes();
            self.scopes[self.scope_index].instructions[operand..operand + 2]
                .copy_from_slice(&bytes);
        }
    }

    fn emit_cfg_return(&mut self, steps: &[Step<'_>], slots: &HashMap<IrVar, usize>) {
        // Returning a local takes it from its slot, so undo the push.
        if let Some(Step { op: StackOp::Load { var, .. }, .. }) = steps.last()
            && slots[var] <= MAX_SHORT_LOCAL
            && self.replace_last_local_read_with_return()
        {
            return;
        }
        self.emit(OpCode::OpReturnCheck, &[]);
        self.emit(OpCode::OpReturnValue, &[]);
    }

    /// The jump taken when `test` fails.
    fn encode_test(&mut self, test: &Test, slots: &HashMap<IrVar, usize>) -> PendingJump {
        match test {
            Test::Compare(op) => {
                let position = self.emit_jump_not_truthy_comparison(binary_opcode(*op));
                PendingJump { position, leaves_value: false }
            }
            Test::IsAdt { var, constructor } if slots[var] <= MAX_SHORT_LOCAL => {
                let name = self.add_constructor_name(*constructor);
                let position = self.emit(OpCode::OpIsAdtJumpLocal, &[slots[var], name, 9999]);
                PendingJump { position, leaves_value: false }
            }
            Test::IsAdt { var, constructor } => {
                self.emit(OpCode::OpGetLocal, &[slots[var]]);
                let name = self.add_constructor_name(*constructor);
                self.emit(OpCode::OpIsAdt, &[name]);
                self.encode_test(&Test::Truthy, slots)
            }
            Test::Truthy => {
                let position = self.emit(OpCode::OpJumpNotTruthy, &[9999]);
                PendingJump { position, leaves_value: true }
            }
        }
    }

    fn encode_steps(
        &mut self,
        steps: &[Step<'_>],
        slots: &HashMap<IrVar, usize>,
        inner: &mut InnerFunctions<'_>,
    ) -> CompileResult<()> {
        let mut skips = Vec::new();
        for step in steps {
            let previous_span = std::mem::replace(&mut self.current_span, step.span);
            let result = self.encode_step(&step.op, slots, &mut skips, inner);
            self.current_span = previous_span;
            result?;
        }
        Ok(())
    }

    fn encode_step(
        &mut self,
        op: &StackOp<'_>,
        slots: &HashMap<IrVar, usize>,
        skips: &mut Vec<usize>,
        inner: &mut InnerFunctions<'_>,
    ) -> CompileResult<()> {
        match op {
            StackOp::Load { var, last } => self.emit_cfg_load(slots[var], *last),
            StackOp::Copy(var) => self.emit_cfg_load(slots[var], false),
            StackOp::Push(expr) => return self.encode_expr(expr),
            StackOp::PushBinding(binding) => self.load_symbol(binding),
            StackOp::PushValue(value) => self.emit_constant_value(value.clone()),
            StackOp::PushCapture(index) => {
                self.emit(OpCode::OpGetFree, &[*index]);
            }
            StackOp::PushItself => {
                self.emit(OpCode::OpCurrentClosure, &[]);
            }
            StackOp::Apply(IrExpr::MakeClosure(id, captures)) => {
                let index = self.inner_function_constant(*id, inner)?;
                self.emit_closure_index(index, captures.len());
            }
            StackOp::Clause(id, captures) => {
                let index = self.inner_function_constant(*id, inner)?;
                self.emit_closure_index(index, *captures);
            }
            StackOp::Handle(handler) => self.encode_handle(handler),
            StackOp::EndHandle => {
                self.emit(OpCode::OpEndHandle, &[]);
            }
            StackOp::Apply(expr) => return self.encode_expr(expr),
            StackOp::LoadIndexed { var, last, in_place } => {
                if !*in_place || slots[var] > MAX_SHORT_LOCAL {
                    self.emit_cfg_load(slots[var], *last);
                }
            }
            StackOp::Index { left, in_place } => {
                if *in_place && slots[left] <= MAX_SHORT_LOCAL {
                    self.emit(OpCode::OpGetLocalIndex, &[slots[left]]);
                } else {
                    self.emit(OpCode::OpIndex, &[]);
                }
            }
            StackOp::TwoFields => {
                self.emit(OpCode::OpAdtFields2, &[]);
            }
            StackOp::Text(text) => {
                self.emit_constant_value(Value::String(Rc::new(text.to_string())));
            }
            StackOp::ToText => {
                self.emit(OpCode::OpToString, &[]);
            }
            StackOp::Concat => {
                self.emit(OpCode::OpAdd, &[]);
            }
            StackOp::SkipIf(when) => {
                let opcode = if *when { OpCode::OpJumpTruthy } else { OpCode::OpJumpNotTruthy };
                skips.push(self.emit(opcode, &[9999]));
            }
            StackOp::EndSkip => {
                if let Some(position) = skips.pop() {
                    self.change_operand(position, self.current_instructions().len());
                }
            }
            StackOp::CallPrimop(primop, arity) => {
                self.emit(OpCode::OpPrimOp, &[primop.id() as usize, *arity]);
            }
            StackOp::MakeAdt(constructor, arity) => {
                let name = self.add_constructor_name(*constructor);
                self.emit(OpCode::OpMakeAdt, &[name, *arity]);
            }
            StackOp::CallSelf(arity) => {
                self.emit(OpCode::OpCallSelf, &[*arity]);
            }
            StackOp::Call(arity) => {
                self.emit(OpCode::OpCall, &[*arity]);
            }
            StackOp::Store(var) => {
                self.emit(OpCode::OpSetLocal, &[slots[var]]);
            }
            StackOp::Discard => {
                self.emit(OpCode::OpPop, &[]);
            }
            // It leaves an Int, Float or Bool as it is, as the native backend
            // does.
            StackOp::Drop(var) => {
                self.emit(OpCode::OpAetherDropLocal, &[slots[var]]);
            }
        }
        Ok(())
    }

    fn emit_cfg_load(&mut self, slot: usize, last: bool) {
        // @KI-261: an argument that is its variable's last read is moved, so
        // an array update behind the call finds its array unique.
        match slot {
            _ if last => self.emit_consume_local(slot),
            0 => {
                self.emit(OpCode::OpGetLocal0, &[]);
            }
            1 => {
                self.emit(OpCode::OpGetLocal1, &[]);
            }
            _ => {
                self.emit(OpCode::OpGetLocal, &[slot]);
            }
        }
    }

    fn add_constructor_name(&mut self, constructor: Symbol) -> usize {
        let id = CtorId::new(self.sym(constructor));
        self.add_constant(Value::AdtUnit(id))
    }

    /// Emits `expr`, whose operands are on the stack.
    fn encode_expr(&mut self, expr: &IrExpr) -> CompileResult<()> {
        match expr {
            IrExpr::Const(IrConst::Int(value)) => {
                self.emit_constant_value(Value::Integer(*value));
            }
            IrExpr::Const(IrConst::Float(value)) => self.emit_constant_value(Value::Float(*value)),
            IrExpr::Const(IrConst::Bool(value)) => {
                self.emit_constant_value(Value::Boolean(*value));
            }
            IrExpr::Const(IrConst::String(value)) => {
                self.emit_constant_value(Value::String(value.clone().into()));
            }
            // @KI-307: unit is its own value, not Option's `None`.
            IrExpr::Const(IrConst::Unit) => {
                self.emit(OpCode::OpUnit, &[]);
            }
            IrExpr::None => {
                self.emit(OpCode::OpNone, &[]);
            }
            IrExpr::EmptyList => self.emit_constant_value(Value::EmptyList),
            IrExpr::LoadName(name) => {
                if let Some(binding) = self.resolve_ir_name(*name) {
                    self.load_symbol(&binding);
                } else if let Some(value) = self.current_module_constant(*name) {
                    self.emit_constant_value(value);
                } else if self
                    .lookup_constructor_resolved(*name)
                    .is_some_and(|info| info.arity == 0)
                {
                    let name = self.add_constructor_name(*name);
                    self.emit(OpCode::OpMakeAdt, &[name, 0]);
                } else {
                    return Err(Self::boxed(Diagnostic::warning(
                        "unresolved CFG bytecode LoadName",
                    )));
                }
            }

            IrExpr::TagTest { tag, .. } => {
                match tag {
                    IrTagTest::None => {
                        self.emit(OpCode::OpNone, &[]);
                        self.emit(OpCode::OpEqual, &[])
                    }
                    IrTagTest::Some => self.emit(OpCode::OpIsSome, &[]),
                    IrTagTest::Left => self.emit(OpCode::OpIsLeft, &[]),
                    IrTagTest::Right => self.emit(OpCode::OpIsRight, &[]),
                };
            }
            IrExpr::TagPayload { tag, .. } => {
                match tag {
                    IrTagTest::Some => self.emit(OpCode::OpUnwrapSome, &[]),
                    IrTagTest::Left => self.emit(OpCode::OpUnwrapLeft, &[]),
                    IrTagTest::Right => self.emit(OpCode::OpUnwrapRight, &[]),
                    IrTagTest::None => {
                        return Err(Self::boxed(Diagnostic::warning(
                            "invalid CFG bytecode None payload lowering",
                        )));
                    }
                };
            }
            IrExpr::ListTest { tag, .. } => {
                match tag {
                    IrListTest::Empty => self.emit(OpCode::OpIsEmptyList, &[]),
                    IrListTest::Cons => self.emit(OpCode::OpIsCons, &[]),
                };
            }
            IrExpr::ListHead { .. } => {
                self.emit(OpCode::OpConsHead, &[]);
            }
            IrExpr::ListTail { .. } => {
                self.emit(OpCode::OpConsTail, &[]);
            }
            IrExpr::TupleArityTest { .. } => {
                self.emit(OpCode::OpIsTuple, &[]);
            }
            IrExpr::TupleFieldAccess { index, .. } => {
                self.emit(OpCode::OpTupleIndex, &[*index]);
            }
            IrExpr::AdtTagTest { constructor, .. } => {
                let name = self.add_constructor_name(*constructor);
                self.emit(OpCode::OpIsAdt, &[name]);
            }
            IrExpr::AdtField { index, .. } => {
                self.emit(OpCode::OpAdtField, &[*index]);
            }

            IrExpr::Binary(op, ..) => {
                self.emit(binary_opcode(*op), &[]);
            }
            IrExpr::Prefix { operator, .. } => {
                match operator.as_str() {
                    "-" => self.emit(OpCode::OpMinus, &[]),
                    "!" => self.emit(OpCode::OpBang, &[]),
                    _ => {
                        return Err(Self::boxed(Diagnostic::warning(
                            "unsupported CFG bytecode prefix operator",
                        )));
                    }
                };
            }
            IrExpr::Index { .. } => {
                self.emit(OpCode::OpIndex, &[]);
            }
            // The VM finds a member by its name.
            IrExpr::MemberAccess { member, .. } => {
                let member = self.sym(*member).to_string();
                self.emit_constant_value(Value::String(Rc::new(member)));
                self.emit(OpCode::OpIndex, &[]);
                // @KI-384: a lookup gives an `Option`, and the member is there.
                self.emit(OpCode::OpUnwrapSome, &[]);
            }

            IrExpr::Some(_) => {
                self.emit(OpCode::OpSome, &[]);
            }
            IrExpr::Left(_) => {
                self.emit(OpCode::OpLeft, &[]);
            }
            IrExpr::Right(_) => {
                self.emit(OpCode::OpRight, &[]);
            }
            IrExpr::Cons { .. } => {
                self.emit(OpCode::OpCons, &[]);
            }
            IrExpr::MakeAdt(constructor, fields) => {
                let name = self.add_constructor_name(*constructor);
                self.emit(OpCode::OpMakeAdt, &[name, fields.len()]);
            }
            IrExpr::MakeTuple(fields) => {
                self.emit(OpCode::OpTuple, &[fields.len()]);
            }
            IrExpr::MakeArray(elements) => {
                self.emit_counted(OpCode::OpArray, OpCode::OpArrayLong, elements.len());
            }
            IrExpr::MakeHash(pairs) => {
                self.emit_counted(OpCode::OpHash, OpCode::OpHashLong, pairs.len() * 2);
            }
            // The elements are on the stack, the last on top, and each
            // `OpCons` puts the one below onto the list so far.
            IrExpr::MakeList(elements) => {
                self.emit_constant_value(Value::EmptyList);
                for _ in elements {
                    self.emit(OpCode::OpCons, &[]);
                }
            }

            IrExpr::DropReuse(_) => {
                self.emit(OpCode::OpDropReuse, &[]);
            }
            IrExpr::IsUnique(_) => {
                self.emit(OpCode::OpIsUnique, &[]);
            }
            IrExpr::ReuseCons { field_mask, .. } => {
                self.emit(OpCode::OpReuseCons, &[field_mask.unwrap_or(0xFF) as usize]);
            }
            IrExpr::ReuseAdt { constructor, fields, field_mask, .. } => {
                let name = self.add_constructor_name(*constructor);
                let mask = field_mask.unwrap_or(0xFF) as usize;
                self.emit(OpCode::OpReuseAdt, &[name, fields.len(), mask]);
            }
            IrExpr::ReuseSome { .. } => {
                self.emit(OpCode::OpReuseSome, &[]);
            }
            IrExpr::ReuseLeft { .. } => {
                self.emit(OpCode::OpReuseLeft, &[]);
            }
            IrExpr::ReuseRight { .. } => {
                self.emit(OpCode::OpReuseRight, &[]);
            }

            IrExpr::Perform { effect, operation, args } => {
                let descriptor = PerformDescriptor {
                    effect: *effect,
                    op: *operation,
                    effect_name: self.sym(*effect).to_string().into(),
                    op_name: self.sym(*operation).to_string().into(),
                };
                let descriptor = self.add_constant(Value::PerformDescriptor(Rc::new(descriptor)));
                self.emit(OpCode::OpPerform, &[descriptor, args.len()]);
            }

            IrExpr::Var(_)
            | IrExpr::InterpolatedString(_)
            | IrExpr::MakeClosure(..)
            | IrExpr::Handle { .. } => {
                unreachable!("the plan spells out {expr:?}, or the gate refuses it")
            }
        }
        Ok(())
    }

    fn encode_handle(&mut self, handler: &IrInstr) {
        let IrInstr::HandleScope { effect, arms, initial_state, kind, never_resumes, .. } = handler
        else {
            unreachable!("only a `HandleScope` installs a handler")
        };
        let has_state = initial_state.is_some();
        // @KI-243: a direct clause is called under the perform's evidence, so
        // it must read none.
        let is_direct = !has_state && *kind == HandleKind::InPlacePure;
        let descriptor = HandlerDescriptor {
            effect: *effect,
            effect_name: self.sym(*effect).into(),
            ops: arms.iter().map(|arm| arm.operation_name).collect(),
            op_names: arms.iter().map(|arm| self.sym(arm.operation_name).into()).collect(),
            has_state,
            is_discard: !has_state && *never_resumes,
            kind: *kind,
        };
        let descriptor = self.add_constant(Value::HandlerDescriptor(Rc::new(descriptor)));
        let opcode = if is_direct { OpCode::OpHandleDirect } else { OpCode::OpHandle };
        self.emit(opcode, &[descriptor]);
    }

    fn emit_counted(&mut self, short: OpCode, long: OpCode, count: usize) {
        let opcode = if u16::try_from(count).is_ok() { short } else { long };
        self.emit(opcode, &[count]);
    }

    /// What a bare name in the IR refers to. IR names a module's members bare,
    /// and the VM binds them qualified. Inside a module a sibling member is
    /// the name's referent, ahead of a global of the same name (a dispatch
    /// stub), as on the AST path.
    fn resolve_ir_name(&mut self, name: Symbol) -> Option<Binding> {
        // @KI-250: a name that `import M exposing (..)` brought in is stored
        // under its module's name.
        self.current_module_member(name)
            .or_else(|| self.symbol_table.resolve(name))
            .or_else(|| {
                let qualified = *self.exposed_bindings.get(&name)?;
                self.symbol_table.resolve(qualified)
            })
            .filter(|binding| self.is_callable_copy(binding))
    }

    fn current_module_constant(&mut self, name: Symbol) -> Option<Value> {
        let qualified = self.interner.intern_join(self.current_module_prefix?, name);
        self.module_constants.get(&qualified).cloned()
    }
}

struct PendingJump {
    position: usize,
    /// Whether the jump leaves the value it tested on the stack.
    leaves_value: bool,
}

/// The lambdas and nested functions of one function, at any depth.
struct InnerFunctions<'a> {
    program: &'a IrProgram,
    /// Where each one compiled so far is in the constants.
    constants: HashMap<FunctionId, usize>,
}

struct CfgNames<'a> {
    compiler: &'a mut Compiler,
    /// The name calls to this function use. An inner function is called
    /// through a variable instead.
    current_name: Option<Symbol>,
    /// Whether the AST compiler has checked this function's effects. It knows
    /// which ones a handler provides.
    effects_checked: bool,
}

impl Names for CfgNames<'_> {
    fn is_current_function(&mut self, name: Symbol) -> bool {
        self.current_name == Some(name)
    }

    fn callee(&mut self, target: &IrCallTarget, arity: usize) -> CompileResult<Callee> {
        let (name, text) = match target {
            IrCallTarget::Named(name) => (*name, self.compiler.sym(*name).to_string()),
            IrCallTarget::Primop(op) => {
                self.check_effect(*op, primop_name(op))?;
                return Ok(Callee::Primop(*op));
            }
            IrCallTarget::Direct(id) => {
                let binding = self
                    .compiler
                    .lookup_ir_function_symbol_by_raw_id(id.0)
                    .and_then(|symbol| self.compiler.symbol_table.resolve(symbol))
                    .filter(|binding| self.compiler.is_callable_copy(binding));
                return Self::resolved(binding);
            }
            IrCallTarget::Var(_) => unreachable!("the planner pushes a variable itself"),
        };
        if let Some(primop) = Compiler::resolve_library_primop(&text, arity)
            .or_else(|| CorePrimOp::from_name(&text, arity))
        {
            self.check_effect(primop, &text)?;
            return Ok(Callee::Primop(primop));
        }
        if matches!(target, IrCallTarget::Named(_)) && self.is_current_function(name) {
            return Ok(Callee::Itself);
        }
        // @KI-250: Core leaves a constructor's call an ordinary call. Any other
        // number of arguments is an error, which the AST compiler reports.
        if self.compiler.lookup_constructor_resolved(name).is_some_and(|info| info.arity == arity) {
            return Ok(Callee::Constructor(name));
        }
        Self::resolved(self.compiler.resolve_ir_name(name))
    }

    /// The AST compiler reports why, if `module` doesn't have it.
    fn module_member(&mut self, module: Symbol, member: Symbol) -> Option<ModuleMember> {
        let name = self.compiler.module_called(module)?;
        let found =
            self.compiler.resolve_module_member(Some(module), name, member, Span::default());
        found.ok().flatten().filter(|member| match member {
            ModuleMember::Constant(_) => true,
            ModuleMember::Binding(binding) => self.compiler.is_callable_copy(binding),
        })
    }
}

impl CfgNames<'_> {
    fn resolved(binding: Option<Binding>) -> CompileResult<Callee> {
        binding.map(Callee::Value).ok_or_else(|| {
            Compiler::boxed(Diagnostic::warning("missing CFG bytecode call target binding"))
        })
    }

    /// An effectful base function (`print`, `read_file`) needs its effect in
    /// the surrounding scope.
    fn check_effect(&self, primop: CorePrimOp, name: &str) -> CompileResult<()> {
        let required = crate::syntax::builtin_effects::primop_fine_effect_label(primop)
            .filter(|label| *label != crate::syntax::builtin_effects::PANIC);
        let Some(required) = required else { return Ok(()) };
        if self.effects_checked || self.compiler.is_effect_available_name(required) {
            return Ok(());
        }
        Err(Compiler::boxed(
            Diagnostic::make_error_dynamic(
                "E400",
                "MISSING EFFECT",
                crate::diagnostics::ErrorType::Compiler,
                format!(
                    "Call to `{name}` requires effect `{required}` in this function signature."
                ),
                Some(format!("Add `with {required}` to the enclosing function.")),
                self.compiler.file_path.clone(),
                Span::default(),
            )
            .with_display_title("Missing Ambient Effect"),
        ))
    }
}

/// The opcode for `op`. `Lt` takes its operands swapped.
fn binary_opcode(op: IrBinaryOp) -> OpCode {
    match op {
        IrBinaryOp::Add | IrBinaryOp::IAdd | IrBinaryOp::FAdd => OpCode::OpAdd,
        IrBinaryOp::Sub | IrBinaryOp::ISub | IrBinaryOp::FSub => OpCode::OpSub,
        IrBinaryOp::Mul | IrBinaryOp::IMul | IrBinaryOp::FMul => OpCode::OpMul,
        IrBinaryOp::Div | IrBinaryOp::IDiv | IrBinaryOp::FDiv => OpCode::OpDiv,
        IrBinaryOp::Mod | IrBinaryOp::IMod => OpCode::OpMod,
        IrBinaryOp::Eq => OpCode::OpEqual,
        IrBinaryOp::NotEq => OpCode::OpNotEqual,
        IrBinaryOp::Lt | IrBinaryOp::Gt => OpCode::OpGreaterThan,
        IrBinaryOp::Ge => OpCode::OpGreaterThanOrEqual,
        IrBinaryOp::Le => OpCode::OpLessThanOrEqual,
        IrBinaryOp::And | IrBinaryOp::Or => unreachable!("the plan skips the right side"),
    }
}
