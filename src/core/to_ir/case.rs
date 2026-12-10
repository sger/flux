use std::collections::HashMap;

use crate::{
    aether::AetherAlt,
    cfg::{
        BlockId, IrBinaryOp, IrBlockParam, IrExpr, IrInstr, IrListTest, IrMetadata, IrTagTest,
        IrTerminator, IrType, IrVar,
    },
    core::{CoreAlt, CoreExpr, CoreLit, CorePat, CoreTag},
    diagnostics::position::Span,
};

use super::primop::lower_lit;

impl<'a> super::fn_ctx::FnCtx<'a> {
    pub(super) fn lower_case_aether(
        &mut self,
        scrutinee: &crate::aether::AetherExpr,
        alts: &[AetherAlt],
        join_ty: Option<&crate::core::CoreType>,
        span: Span,
    ) -> IrVar {
        let scrut_var = self.lower_expr_aether(scrutinee);
        let saved_env = self.env.clone();
        let saved_binder_names = self.binder_names.clone();

        let join_idx = self.new_block();
        let result_var = self.ctx.alloc_var();
        self.blocks[join_idx].params.push(IrBlockParam {
            var: result_var,
            ty: join_ty.map(super::core_type_to_ir_type).unwrap_or(IrType::Tagged),
            inferred_ty: join_ty.cloned(),
        });
        let join_block_id = self.blocks[join_idx].id;

        for alt in alts {
            self.env = saved_env.clone();
            self.binder_names = saved_binder_names.clone();

            let mut next_block_idx = self.enter_arm(scrut_var, &alt.pat, span);

            if let Some(guard) = &alt.guard {
                let guard_var = self.lower_expr_aether(guard);
                let body_idx = self.new_block();
                let body_block_id = self.blocks[body_idx].id;
                let fail_idx = next_block_idx.unwrap_or_else(|| self.new_block());
                let fail_block_id = self.blocks[fail_idx].id;
                next_block_idx = Some(fail_idx);
                self.set_terminator(IrTerminator::Branch {
                    cond: guard_var,
                    then_block: body_block_id,
                    else_block: fail_block_id,
                    metadata: IrMetadata::from_span(span),
                });
                self.current_block = body_idx;
            }

            let arm_result = self.lower_expr_aether(&alt.rhs);
            if self.current_block_is_open() {
                self.set_terminator(IrTerminator::Jump(
                    join_block_id,
                    vec![arm_result],
                    IrMetadata::from_span(span),
                ));
            }

            let Some(idx) = next_block_idx else { break };
            self.current_block = idx;
        }

        self.current_block = join_idx;
        self.env = saved_env;
        self.binder_names = saved_binder_names;
        result_var
    }

    /// Lower a `Case` expression into branching IR blocks.
    pub(super) fn lower_case(
        &mut self,
        scrutinee: &CoreExpr,
        alts: &[CoreAlt],
        join_ty: Option<&crate::core::CoreType>,
        span: Span,
    ) -> IrVar {
        let scrut_var = self.lower_expr(scrutinee);
        let saved_env = self.env.clone();
        let saved_binder_names = self.binder_names.clone();

        // Allocate a "join" block where all arms converge via a block param.
        let join_idx = self.new_block();
        let result_var = self.ctx.alloc_var();
        self.blocks[join_idx].params.push(IrBlockParam {
            var: result_var,
            ty: join_ty.map(super::core_type_to_ir_type).unwrap_or(IrType::Tagged),
            inferred_ty: join_ty.cloned(),
        });
        let join_block_id = self.blocks[join_idx].id;

        for alt in alts {
            self.env = saved_env.clone();
            self.binder_names = saved_binder_names.clone();

            // The block the next alt starts from.
            let mut next_block_idx = self.enter_arm(scrut_var, &alt.pat, span);

            // Evaluate optional guard.
            if let Some(guard) = &alt.guard {
                let guard_var = self.lower_expr(guard);
                let body_idx = self.new_block();
                let body_block_id = self.blocks[body_idx].id;
                let fail_idx = next_block_idx.unwrap_or_else(|| self.new_block());
                let fail_block_id = self.blocks[fail_idx].id;
                next_block_idx = Some(fail_idx);
                self.set_terminator(IrTerminator::Branch {
                    cond: guard_var,
                    then_block: body_block_id,
                    else_block: fail_block_id,
                    metadata: IrMetadata::from_span(span),
                });
                self.current_block = body_idx;
            }

            // Lower the arm body and jump to the join block.
            let arm_result = self.lower_expr(&alt.rhs);
            if self.current_block_is_open() {
                self.set_terminator(IrTerminator::Jump(
                    join_block_id,
                    vec![arm_result],
                    IrMetadata::from_span(span),
                ));
            }

            // Switch to the fail block so the next alt starts from it. An arm
            // without one always matches, so nothing reaches a later alt.
            let Some(idx) = next_block_idx else { break };
            self.current_block = idx;
        }

        self.current_block = join_idx;
        self.env = saved_env;
        self.binder_names = saved_binder_names;
        result_var
    }

    /// Tests `pat` and binds its names, ending in the block where it matched.
    /// Returns the block where it didn't, or `None` if it always matches.
    fn enter_arm(&mut self, scrutinee: IrVar, pat: &CorePat, span: Span) -> Option<usize> {
        let mut reads = FieldReads::new();
        let fail_idx = (!is_irrefutable(pat)).then(|| {
            let fail_idx = self.new_block();
            let fail = self.blocks[fail_idx].id;
            self.test_pattern(scrutinee, pat, fail, span, &mut reads);
            fail_idx
        });
        self.bind_pattern(scrutinee, pat, &mut reads);
        fail_idx
    }

    /// Branches to `fail` unless `var` matches `pat`, and goes on in the block
    /// where it did.
    // @KI-250: a field is read only where the constructor around it matched.
    // Reading it first and combining the tests with `And` read a field of a
    // constructor that has none.
    fn test_pattern(
        &mut self,
        var: IrVar,
        pat: &CorePat,
        fail: BlockId,
        span: Span,
        reads: &mut FieldReads,
    ) {
        match pat {
            CorePat::Wildcard | CorePat::Var(_) => {}
            // A Bool is its own condition.
            CorePat::Lit(CoreLit::Bool(expected)) => self.branch_on(var, *expected, fail, span),
            CorePat::Lit(lit) => {
                let lit_var = self.assign(IrExpr::Const(lower_lit(lit)));
                let test = self.assign(IrExpr::Binary(IrBinaryOp::Eq, var, lit_var));
                self.branch_on(test, true, fail, span);
            }
            CorePat::EmptyList => {
                let test = self.assign(IrExpr::ListTest { value: var, tag: IrListTest::Empty });
                self.branch_on(test, true, fail, span);
            }
            CorePat::Con { tag, fields } => {
                let test = self.assign(match tag {
                    CoreTag::None => IrExpr::TagTest { value: var, tag: IrTagTest::None },
                    CoreTag::Some => IrExpr::TagTest { value: var, tag: IrTagTest::Some },
                    CoreTag::Left => IrExpr::TagTest { value: var, tag: IrTagTest::Left },
                    CoreTag::Right => IrExpr::TagTest { value: var, tag: IrTagTest::Right },
                    CoreTag::Nil => IrExpr::ListTest { value: var, tag: IrListTest::Empty },
                    CoreTag::Cons => IrExpr::ListTest { value: var, tag: IrListTest::Cons },
                    CoreTag::Named(name) => IrExpr::AdtTagTest { value: var, constructor: *name },
                });
                self.branch_on(test, true, fail, span);
                self.test_fields(var, pat, fields, fail, span, reads);
            }
            CorePat::Tuple(fields) => {
                let test = self.assign(IrExpr::TupleArityTest { value: var, arity: fields.len() });
                self.branch_on(test, true, fail, span);
                self.test_fields(var, pat, fields, fail, span, reads);
            }
        }
    }

    fn test_fields(
        &mut self,
        var: IrVar,
        pat: &CorePat,
        fields: &[CorePat],
        fail: BlockId,
        span: Span,
        reads: &mut FieldReads,
    ) {
        for (index, field) in fields.iter().enumerate() {
            if !is_irrefutable(field)
                && let Some(field_var) = self.read_field(var, pat, index, reads)
            {
                self.test_pattern(field_var, field, fail, span, reads);
            }
        }
    }

    /// Goes to `fail` unless `cond` is `expected`, and on to a new block if so.
    fn branch_on(&mut self, cond: IrVar, expected: bool, fail: BlockId, span: Span) {
        let matched_idx = self.new_block();
        let matched = self.blocks[matched_idx].id;
        let (then_block, else_block) = if expected { (matched, fail) } else { (fail, matched) };
        self.set_terminator(IrTerminator::Branch {
            cond,
            then_block,
            else_block,
            metadata: IrMetadata::from_span(span),
        });
        self.current_block = matched_idx;
    }

    /// Bind pattern variables from `var` into `self.env`.
    fn bind_pattern(&mut self, var: IrVar, pat: &CorePat, reads: &mut FieldReads) {
        match pat {
            CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
            CorePat::Var(binder) => {
                self.env.insert(binder.id, var);
                self.binder_names.insert(binder.id, binder.name);
            }
            CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
                for (index, field) in fields.iter().enumerate() {
                    if binds_a_name(field)
                        && let Some(field_var) = self.read_field(var, pat, index, reads)
                    {
                        self.bind_pattern(field_var, field, reads);
                    }
                }
            }
        }
    }

    /// Field `index` of `var`, which matched `pat`'s constructor. Testing and
    /// binding a pattern share one read of it.
    fn read_field(
        &mut self,
        var: IrVar,
        pat: &CorePat,
        index: usize,
        reads: &mut FieldReads,
    ) -> Option<IrVar> {
        if let Some(&read) = reads.get(&(var, index)) {
            return Some(read);
        }
        let expr = match pat {
            CorePat::Tuple(_) => IrExpr::TupleFieldAccess { object: var, index },
            CorePat::Con { tag, .. } => match tag {
                CoreTag::Some => IrExpr::TagPayload { value: var, tag: IrTagTest::Some },
                CoreTag::Left => IrExpr::TagPayload { value: var, tag: IrTagTest::Left },
                CoreTag::Right => IrExpr::TagPayload { value: var, tag: IrTagTest::Right },
                CoreTag::Cons if index == 0 => IrExpr::ListHead { value: var },
                CoreTag::Cons => IrExpr::ListTail { value: var },
                CoreTag::Named(_) => IrExpr::AdtField { value: var, index },
                CoreTag::None | CoreTag::Nil => return None,
            },
            _ => return None,
        };
        let field = self.assign(expr);
        reads.insert((var, index), field);
        Some(field)
    }

    fn assign(&mut self, expr: IrExpr) -> IrVar {
        let dest = self.ctx.alloc_var();
        self.emit(IrInstr::Assign { dest, expr, metadata: IrMetadata::empty() });
        dest
    }
}

/// The fields one arm has read, by the variable and index they were read from.
type FieldReads = HashMap<(IrVar, usize), IrVar>;

fn is_irrefutable(pat: &CorePat) -> bool {
    matches!(pat, CorePat::Wildcard | CorePat::Var(_))
}

fn binds_a_name(pat: &CorePat) -> bool {
    match pat {
        CorePat::Var(_) => true,
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => false,
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => fields.iter().any(binds_a_name),
    }
}
