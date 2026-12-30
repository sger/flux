use std::collections::{HashMap, HashSet};

use crate::{
    diagnostics::position::Span,
    diagnostics::{Diagnostic, DiagnosticBuilder, ErrorType},
};

use super::{
    BlockId, FunctionId, IrCallTarget, IrExpr, IrInstr, IrProgram, IrTerminator, IrType, IrVar,
};

#[cfg(test)]
thread_local! {
    /// How many times this test thread has run [`validate_ir`].
    static VALIDATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times `f` runs [`validate_ir`].
#[cfg(test)]
pub(crate) fn count_validations(f: impl FnOnce()) -> usize {
    let before = VALIDATIONS.with(std::cell::Cell::get);
    f();
    VALIDATIONS.with(std::cell::Cell::get) - before
}

#[allow(clippy::result_large_err)]
pub fn validate_ir(program: &IrProgram) -> Result<(), Diagnostic> {
    #[cfg(test)]
    VALIDATIONS.with(|count| count.set(count.get() + 1));
    let function_ids: HashSet<FunctionId> =
        program.functions.iter().map(|function| function.id).collect();
    for function in &program.functions {
        let block_ids: HashSet<_> = function.blocks.iter().map(|block| block.id).collect();
        if !block_ids.contains(&function.entry) {
            return Err(invalid_ir(None, "function entry block does not exist"));
        }
        validate_function_rep_metadata(function)?;
        let reachable_defs = compute_reachable_defs(function, &block_ids)?;
        for block in &function.blocks {
            validate_block_param_rep_metadata(block)?;
            let mut defined = reachable_defs.get(&block.id).cloned().unwrap_or_default();
            defined.extend(block.params.iter().map(|param| param.var));
            for param in &function.params {
                defined.insert(param.var);
            }
            for instr in &block.instrs {
                match instr {
                    IrInstr::Assign { dest, expr, .. } => {
                        ensure_expr_vars_defined(expr, &defined)?;
                        defined.insert(*dest);
                    }
                    IrInstr::Call { dest, args, .. } => {
                        for arg in args {
                            ensure_defined(*arg, &defined)?;
                        }
                        defined.insert(*dest);
                    }
                    IrInstr::HandleScope { dest, body_entry, arms, initial_state, .. } => {
                        if let Some(initial_state) = initial_state {
                            ensure_defined(*initial_state, &defined)?;
                        }
                        ensure_block_exists(*body_entry, &block_ids)?;
                        for arm in arms {
                            ensure_function_exists(arm.function_id, &function_ids)?;
                            for capture in &arm.capture_vars {
                                ensure_defined(*capture, &defined)?;
                            }
                        }
                        defined.insert(*dest);
                    }
                    IrInstr::AetherDrop { var, .. } => {
                        ensure_defined(*var, &defined)?;
                    }
                }
            }
            validate_terminator(&block.terminator, &defined, &block_ids, &function_ids)?;
        }

        let mut incoming: HashMap<BlockId, Option<usize>> = HashMap::new();
        for block in &function.blocks {
            match &block.terminator {
                IrTerminator::Jump(target, args, _) => {
                    check_block_params(function, *target, args.len())?;
                    incoming.insert(*target, Some(args.len()));
                }
                IrTerminator::Branch { then_block, else_block, .. } => {
                    incoming.entry(*then_block).or_insert(Some(0));
                    incoming.entry(*else_block).or_insert(Some(0));
                }
                IrTerminator::Return(_, _)
                | IrTerminator::TailCall { .. }
                | IrTerminator::Unreachable(_) => {}
            }
        }
        for block in &function.blocks {
            if let Some(Some(arg_count)) = incoming.get(&block.id)
                && *arg_count != block.params.len()
            {
                return Err(invalid_ir(
                    None,
                    "block parameter arity does not match predecessor jump arguments",
                ));
            }
        }
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn validate_function_rep_metadata(function: &super::IrFunction) -> Result<(), Diagnostic> {
    if !function.inferred_param_types.is_empty()
        && function.inferred_param_types.len() != function.params.len()
    {
        return Err(invalid_ir(
            None,
            &format!(
                "function inferred parameter metadata must align with runtime params (function={}, id={}, origin={:?}, runtime_params={}, inferred_params={})",
                function
                    .name
                    .map(|name| name.to_string())
                    .unwrap_or_else(|| format!("#{}", function.id.0)),
                function.id.0,
                function.origin,
                function.params.len(),
                function.inferred_param_types.len()
            ),
        ));
    }

    for (param, inferred_ty) in function.params.iter().zip(function.inferred_param_types.iter()) {
        if let Some(inferred_ty) = inferred_ty {
            let expected = IrType::from_core_type(inferred_ty);
            if param.ty != expected {
                return Err(invalid_ir(
                    None,
                    "function param runtime representation does not match inferred semantic type",
                ));
            }
        }
    }

    if let Some(inferred_return_type) = function.inferred_return_type.as_ref() {
        let expected = IrType::from_core_type(inferred_return_type);
        if function.ret_type != expected {
            return Err(invalid_ir(
                None,
                "function return runtime representation does not match inferred semantic type",
            ));
        }
    }

    Ok(())
}

#[allow(clippy::result_large_err)]
fn validate_block_param_rep_metadata(block: &super::IrBlock) -> Result<(), Diagnostic> {
    for param in &block.params {
        if let Some(inferred_ty) = param.inferred_ty.as_ref() {
            let expected = IrType::from_core_type(inferred_ty);
            if param.ty != expected {
                return Err(invalid_ir(
                    None,
                    "block param runtime representation does not match inferred semantic type",
                ));
            }
        }
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn compute_reachable_defs(
    function: &super::IrFunction,
    block_ids: &HashSet<BlockId>,
) -> Result<HashMap<BlockId, HashSet<IrVar>>, Diagnostic> {
    let mut incoming: HashMap<BlockId, HashSet<IrVar>> = HashMap::new();
    for block in &function.blocks {
        incoming.entry(block.id).or_default();
    }
    if let Some(entry) = incoming.get_mut(&function.entry) {
        for param in &function.params {
            entry.insert(param.var);
        }
        if let Some(block) = function.blocks.iter().find(|block| block.id == function.entry) {
            for param in &block.params {
                entry.insert(param.var);
            }
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for block in &function.blocks {
            let mut defined = incoming.get(&block.id).cloned().unwrap_or_default();
            defined.extend(block.params.iter().map(|param| param.var));
            for param in &function.params {
                defined.insert(param.var);
            }
            for instr in &block.instrs {
                match instr {
                    IrInstr::Assign { dest, .. }
                    | IrInstr::Call { dest, .. }
                    | IrInstr::HandleScope { dest, .. } => {
                        defined.insert(*dest);
                    }
                    IrInstr::AetherDrop { .. } => {
                        // Drop does not define a new variable.
                    }
                }
            }

            match &block.terminator {
                IrTerminator::Jump(target, args, _) => {
                    ensure_block_exists(*target, block_ids)?;
                    let target_defs = incoming.entry(*target).or_default();
                    let before = target_defs.len();
                    target_defs.extend(defined.iter().copied());
                    target_defs.extend(args.iter().copied());
                    if let Some(target_block) = function.blocks.iter().find(|b| b.id == *target) {
                        target_defs.extend(target_block.params.iter().map(|param| param.var));
                    }
                    if target_defs.len() != before {
                        changed = true;
                    }
                }
                IrTerminator::Branch { then_block, else_block, .. } => {
                    ensure_block_exists(*then_block, block_ids)?;
                    ensure_block_exists(*else_block, block_ids)?;
                    for target in [then_block, else_block] {
                        let target_defs = incoming.entry(*target).or_default();
                        let before = target_defs.len();
                        target_defs.extend(defined.iter().copied());
                        if target_defs.len() != before {
                            changed = true;
                        }
                    }
                }
                IrTerminator::Return(_, _)
                | IrTerminator::TailCall { .. }
                | IrTerminator::Unreachable(_) => {}
            }
        }
    }

    Ok(incoming)
}

#[allow(clippy::result_large_err)]
fn ensure_expr_vars_defined(expr: &IrExpr, defined: &HashSet<IrVar>) -> Result<(), Diagnostic> {
    expr.operands().into_iter().try_for_each(|var| ensure_defined(var, defined))
}

#[allow(clippy::result_large_err)]
fn validate_terminator(
    terminator: &IrTerminator,
    defined: &HashSet<IrVar>,
    block_ids: &HashSet<BlockId>,
    function_ids: &HashSet<FunctionId>,
) -> Result<(), Diagnostic> {
    match terminator {
        IrTerminator::Jump(target, args, _) => {
            ensure_block_exists(*target, block_ids)?;
            for arg in args {
                ensure_defined(*arg, defined)?;
            }
        }
        IrTerminator::Branch { cond, then_block, else_block, .. } => {
            ensure_defined(*cond, defined)?;
            ensure_block_exists(*then_block, block_ids)?;
            ensure_block_exists(*else_block, block_ids)?;
        }
        IrTerminator::Return(var, _) => ensure_defined(*var, defined)?,
        IrTerminator::TailCall { callee, args, .. } => {
            validate_call_target(callee, function_ids)?;
            for arg in args {
                ensure_defined(*arg, defined)?;
            }
        }
        IrTerminator::Unreachable(_) => {}
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn validate_call_target(
    target: &IrCallTarget,
    function_ids: &HashSet<FunctionId>,
) -> Result<(), Diagnostic> {
    if let IrCallTarget::Direct(function_id) = target
        && !function_ids.contains(function_id)
    {
        return Err(invalid_ir(None, "tail call targets unknown function id"));
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn check_block_params(
    function: &super::IrFunction,
    block_id: BlockId,
    arg_count: usize,
) -> Result<(), Diagnostic> {
    let Some(block) = function.blocks.iter().find(|block| block.id == block_id) else {
        return Err(invalid_ir(None, "jump target block does not exist"));
    };
    if block.params.len() != arg_count {
        return Err(invalid_ir(None, "jump argument count does not match target block params"));
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn ensure_defined(var: IrVar, defined: &HashSet<IrVar>) -> Result<(), Diagnostic> {
    if defined.contains(&var) {
        Ok(())
    } else {
        Err(invalid_ir(None, "IR uses a variable before it is defined"))
    }
}

#[allow(clippy::result_large_err)]
fn ensure_block_exists(block_id: BlockId, block_ids: &HashSet<BlockId>) -> Result<(), Diagnostic> {
    if block_ids.contains(&block_id) {
        Ok(())
    } else {
        Err(invalid_ir(None, "IR references a block that does not exist"))
    }
}

#[allow(clippy::result_large_err)]
fn ensure_function_exists(
    function_id: FunctionId,
    function_ids: &HashSet<FunctionId>,
) -> Result<(), Diagnostic> {
    if function_ids.contains(&function_id) {
        Ok(())
    } else {
        Err(invalid_ir(None, "IR references a function that does not exist"))
    }
}

fn invalid_ir(span: Option<Span>, message: &str) -> Diagnostic {
    let diagnostic = Diagnostic::warning("Invalid Flux IR")
        .with_error_type(ErrorType::Compiler)
        .with_message(message);
    if let Some(span) = span { diagnostic.with_span(span) } else { diagnostic }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::aether::tail_resumptive::HandleKind;
    use crate::cfg::{
        BlockId, FunctionId, IrBlock, IrBlockParam, IrCallTarget, IrConst, IrExpr, IrFunction,
        IrFunctionOrigin, IrInstr, IrMetadata, IrProgram, IrTerminator, IrType, IrVar,
    };

    use crate::shared::verify_each;

    use super::validate_ir;

    #[test]
    fn rejects_undefined_value_use() {
        let program = IrProgram {
            top_level_items: Vec::new(),
            functions: vec![IrFunction {
                id: FunctionId(0),
                name: None,
                params: Vec::new(),
                parameter_types: Vec::new(),
                return_type_annotation: None,
                effects: Vec::new(),
                captures: Vec::new(),
                body_span: crate::diagnostics::position::Span::default(),
                ret_type: IrType::Tagged,
                blocks: vec![IrBlock {
                    id: BlockId(0),
                    params: Vec::new(),
                    instrs: Vec::new(),
                    terminator: IrTerminator::Return(IrVar(42), IrMetadata::empty()),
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
        };

        assert!(validate_ir(&program).is_err());
    }

    /// An invalid CFG is the compiler's bug: an error with an internal code,
    /// so parity counts it as a crash (0190 §14). Only `--verify-each` can name
    /// the pass, since an ordinary compile checks once, at the end.
    #[test]
    fn an_invalid_cfg_is_an_internal_error_naming_the_pass() {
        let invalid = || IrProgram {
            top_level_items: Vec::new(),
            functions: vec![IrFunction {
                id: FunctionId(0),
                name: None,
                params: Vec::new(),
                parameter_types: Vec::new(),
                return_type_annotation: None,
                effects: Vec::new(),
                captures: Vec::new(),
                body_span: crate::diagnostics::position::Span::default(),
                ret_type: IrType::Tagged,
                blocks: vec![IrBlock {
                    id: BlockId(0),
                    params: Vec::new(),
                    instrs: Vec::new(),
                    terminator: IrTerminator::Return(IrVar(42), IrMetadata::empty()),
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
        };

        let assert_fails_after = |after: &str| {
            let error = crate::cfg::passes::run_ir_pass_pipeline(
                &mut invalid(),
                &crate::cfg::passes::IrPassContext,
            )
            .unwrap_err();
            assert_eq!(error.code(), Some("E997"));
            assert_eq!(error.severity(), crate::diagnostics::types::Severity::Error);
            assert!(error.message().is_some_and(|m| m.contains(after)), "{:?}", error.message());
        };
        verify_each::with_enabled(|| assert_fails_after("after `dead_block_elimination`"));
        verify_each::with_disabled(|| assert_fails_after("after the last pass"));
    }

    #[test]
    fn rejects_param_rep_mismatch_against_inferred_semantic_type() {
        let program = IrProgram {
            top_level_items: Vec::new(),
            functions: vec![IrFunction {
                id: FunctionId(0),
                name: None,
                params: vec![super::super::IrParam {
                    name: crate::syntax::interner::Interner::new().intern("x"),
                    var: IrVar(0),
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
                    params: Vec::new(),
                    instrs: Vec::new(),
                    terminator: IrTerminator::Return(IrVar(0), IrMetadata::empty()),
                }],
                entry: BlockId(0),
                origin: IrFunctionOrigin::ModuleTopLevel,
                metadata: IrMetadata::empty(),
                inferred_param_types: vec![Some(crate::core::CoreType::Int)],
                inferred_return_type: None,
            }],
            entry: FunctionId(0),
            globals: Vec::new(),
            global_bindings: Vec::new(),
            hm_expr_types: HashMap::new(),
            core: None,
        };

        assert!(validate_ir(&program).is_err());
    }

    #[test]
    fn rejects_block_param_rep_mismatch_against_inferred_semantic_type() {
        let program = IrProgram {
            top_level_items: Vec::new(),
            functions: vec![IrFunction {
                id: FunctionId(0),
                name: None,
                params: Vec::new(),
                parameter_types: Vec::new(),
                return_type_annotation: None,
                effects: Vec::new(),
                captures: Vec::new(),
                body_span: crate::diagnostics::position::Span::default(),
                ret_type: IrType::Tagged,
                blocks: vec![
                    IrBlock {
                        id: BlockId(0),
                        params: Vec::new(),
                        instrs: Vec::new(),
                        terminator: IrTerminator::Jump(
                            BlockId(1),
                            vec![IrVar(0)],
                            IrMetadata::empty(),
                        ),
                    },
                    IrBlock {
                        id: BlockId(1),
                        params: vec![super::super::IrBlockParam {
                            var: IrVar(0),
                            ty: IrType::Tagged,
                            inferred_ty: Some(crate::core::CoreType::Int),
                        }],
                        instrs: Vec::new(),
                        terminator: IrTerminator::Return(IrVar(0), IrMetadata::empty()),
                    },
                ],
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
        };

        assert!(validate_ir(&program).is_err());
    }

    #[test]
    fn rejects_return_rep_mismatch_against_inferred_semantic_type() {
        let program = IrProgram {
            top_level_items: Vec::new(),
            functions: vec![IrFunction {
                id: FunctionId(0),
                name: None,
                params: Vec::new(),
                parameter_types: Vec::new(),
                return_type_annotation: None,
                effects: Vec::new(),
                captures: Vec::new(),
                body_span: crate::diagnostics::position::Span::default(),
                ret_type: IrType::Tagged,
                blocks: vec![IrBlock {
                    id: BlockId(0),
                    params: Vec::new(),
                    instrs: Vec::new(),
                    terminator: IrTerminator::Return(IrVar(0), IrMetadata::empty()),
                }],
                entry: BlockId(0),
                origin: IrFunctionOrigin::ModuleTopLevel,
                metadata: IrMetadata::empty(),
                inferred_param_types: Vec::new(),
                inferred_return_type: Some(crate::core::CoreType::Bool),
            }],
            entry: FunctionId(0),
            globals: Vec::new(),
            global_bindings: Vec::new(),
            hm_expr_types: HashMap::new(),
            core: None,
        };

        assert!(validate_ir(&program).is_err());
    }

    fn block(id: u32, params: &[u32], instrs: Vec<IrInstr>, terminator: IrTerminator) -> IrBlock {
        IrBlock {
            id: BlockId(id),
            params: params
                .iter()
                .map(|&var| IrBlockParam { var: IrVar(var), ty: IrType::Tagged, inferred_ty: None })
                .collect(),
            instrs,
            terminator,
        }
    }

    /// `var = 7`.
    fn define(var: u32) -> IrInstr {
        IrInstr::Assign {
            dest: IrVar(var),
            expr: IrExpr::Const(IrConst::Int(7)),
            metadata: IrMetadata::empty(),
        }
    }

    /// A handler with no clauses, whose body starts in block `body`.
    fn handle(result: u32, body: u32) -> IrInstr {
        IrInstr::HandleScope {
            effect: crate::syntax::interner::Interner::new().intern("E"),
            arms: Vec::new(),
            initial_state: None,
            kind: HandleKind::default(),
            never_resumes: true,
            body_entry: BlockId(body),
            body_result: IrVar(result),
            dest: IrVar(result),
            metadata: IrMetadata::empty(),
        }
    }

    fn jump(target: u32, args: &[u32]) -> IrTerminator {
        IrTerminator::Jump(
            BlockId(target),
            args.iter().copied().map(IrVar).collect(),
            IrMetadata::empty(),
        )
    }

    fn branch(cond: u32, then_block: u32, else_block: u32) -> IrTerminator {
        IrTerminator::Branch {
            cond: IrVar(cond),
            then_block: BlockId(then_block),
            else_block: BlockId(else_block),
            metadata: IrMetadata::empty(),
        }
    }

    fn ret(var: u32) -> IrTerminator {
        IrTerminator::Return(IrVar(var), IrMetadata::empty())
    }

    /// Checks one function that has no parameters and starts at the first of
    /// `blocks`. The error is the message.
    fn check(blocks: Vec<IrBlock>) -> Result<(), String> {
        let program = IrProgram {
            top_level_items: Vec::new(),
            functions: vec![IrFunction {
                id: FunctionId(0),
                name: None,
                params: Vec::new(),
                parameter_types: Vec::new(),
                return_type_annotation: None,
                effects: Vec::new(),
                captures: Vec::new(),
                body_span: crate::diagnostics::position::Span::default(),
                ret_type: IrType::Tagged,
                entry: blocks[0].id,
                blocks,
                origin: IrFunctionOrigin::NamedFunction,
                metadata: IrMetadata::empty(),
                inferred_param_types: Vec::new(),
                inferred_return_type: None,
            }],
            entry: FunctionId(0),
            globals: Vec::new(),
            global_bindings: Vec::new(),
            hm_expr_types: HashMap::new(),
            core: None,
        };
        validate_ir(&program).map_err(|error| error.message().unwrap_or_default().to_string())
    }

    #[track_caller]
    fn assert_undefined(blocks: Vec<IrBlock>, var: u32, read_in: u32) {
        let expected =
            format!("v{var} is read in block {read_in} on a path where nothing defined it");
        assert_eq!(check(blocks), Err(expected));
    }

    #[test]
    fn a_variable_defined_on_one_side_of_a_branch_is_undefined_after_it() {
        assert_undefined(
            vec![
                block(0, &[], vec![define(1)], branch(1, 1, 2)),
                block(1, &[], vec![define(2)], jump(3, &[])),
                block(2, &[], vec![], jump(3, &[])),
                block(3, &[], vec![], ret(2)),
            ],
            2,
            3,
        );
    }

    /// A clause that never resumes leaves the body where it performed, so what
    /// the body defines after that may not exist.
    #[test]
    fn a_variable_of_a_handled_body_is_undefined_after_the_handle() {
        assert_undefined(
            vec![
                block(0, &[], vec![handle(9, 1)], jump(1, &[])),
                block(1, &[], vec![define(2)], jump(2, &[2])),
                block(2, &[9], vec![], ret(2)),
            ],
            2,
            2,
        );
    }

    #[test]
    fn the_result_of_a_handle_is_undefined_in_its_body() {
        assert_undefined(
            vec![
                block(0, &[], vec![handle(9, 1)], jump(1, &[])),
                block(1, &[], vec![], jump(2, &[9])),
                block(2, &[9], vec![], ret(9)),
            ],
            9,
            1,
        );
    }

    #[test]
    fn a_callee_nothing_defines_is_undefined() {
        let call = IrInstr::Call {
            dest: IrVar(1),
            target: IrCallTarget::Var(IrVar(5)),
            args: Vec::new(),
            metadata: IrMetadata::empty(),
        };
        assert_undefined(vec![block(0, &[], vec![call], ret(1))], 5, 0);
    }

    #[test]
    fn a_tail_callee_nothing_defines_is_undefined() {
        let tail_call = IrTerminator::TailCall {
            callee: IrCallTarget::Var(IrVar(5)),
            args: Vec::new(),
            metadata: IrMetadata::empty(),
        };
        assert_undefined(vec![block(0, &[], vec![], tail_call)], 5, 0);
    }

    #[test]
    fn a_variable_defined_on_every_path_is_accepted() {
        // v1 is defined before the branch, and v4 joins what each side made.
        let joined = vec![
            block(0, &[], vec![define(1)], branch(1, 1, 2)),
            block(1, &[], vec![define(2)], jump(3, &[2])),
            block(2, &[], vec![define(3)], jump(3, &[3])),
            block(3, &[4], vec![], branch(4, 4, 5)),
            block(4, &[], vec![], ret(1)),
            block(5, &[], vec![], ret(4)),
        ];
        assert_eq!(check(joined), Ok(()));

        // Block 1 is a loop that reads v1 from before it.
        let looped = vec![
            block(0, &[], vec![define(1)], jump(1, &[1])),
            block(1, &[2], vec![define(3)], branch(1, 2, 3)),
            block(2, &[], vec![], jump(1, &[3])),
            block(3, &[], vec![], ret(2)),
        ];
        assert_eq!(check(looped), Ok(()));

        // The body and what follows it both read v1 from before the handle.
        let handled = vec![
            block(0, &[], vec![define(1), handle(9, 1)], jump(1, &[])),
            block(1, &[], vec![], jump(2, &[1])),
            block(2, &[9], vec![], branch(1, 3, 4)),
            block(3, &[], vec![], ret(1)),
            block(4, &[], vec![], ret(9)),
        ];
        assert_eq!(check(handled), Ok(()));
    }
}
