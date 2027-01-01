use std::{collections::HashMap, fmt};

use crate::{
    core::{
        CorePrimOp, CoreType, FluxRep,
        passes::run_core_passes,
        to_ir::{lower_aether_to_ir, primop::primop_name},
    },
    diagnostics::{Diagnostic, position::Span},
    syntax::{
        Identifier,
        block::Block,
        data_variant::DataVariant,
        effect_expr::EffectExpr,
        effect_ops::EffectOp,
        expression::{ExprId, Expression, Pattern},
        interner::Interner,
        program::Program,
        type_expr::TypeExpr,
    },
    types::infer_type::InferType,
};

pub mod lower;
pub mod metadata;
pub mod passes;
pub mod validate;

pub use passes::{IrPassContext, run_ir_pass_pipeline};
pub use validate::validate_ir;

/// Lower a parsed program to the CFG-based backend IR.
///
/// Orchestrates: AST → Core IR → Core passes → CFG IR.
#[allow(clippy::result_large_err)]
pub fn lower_program_to_ir(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
) -> Result<IrProgram, Diagnostic> {
    lower_program_to_ir_with_interner(program, hm_expr_types, None)
}

#[allow(clippy::result_large_err)]
pub fn lower_program_to_ir_with_interner(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&Interner>,
) -> Result<IrProgram, Diagnostic> {
    lower_program_to_ir_with_interner_and_warnings(program, hm_expr_types, interner)
        .map(|(ir, _)| ir)
}

#[allow(clippy::result_large_err)]
pub fn lower_program_to_ir_with_interner_and_warnings(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&Interner>,
) -> Result<(IrProgram, Vec<Diagnostic>), Diagnostic> {
    lower_program_to_ir_impl(
        program,
        hm_expr_types,
        interner,
        false,
        None,
        None,
        None,
        None,
        None,
        None,
    )
}

#[allow(clippy::result_large_err)]
pub fn lower_program_to_ir_with_optimize(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&Interner>,
    optimize: bool,
) -> Result<(IrProgram, Vec<Diagnostic>), Diagnostic> {
    lower_program_to_ir_impl(
        program,
        hm_expr_types,
        interner,
        optimize,
        None,
        None,
        None,
        None,
        None,
        None,
    )
}

/// Lower with TypeEnv for typed parameter binders (Phase 7).
///
/// `evidence` is the unit's own evidence map, and the source of every
/// dictionary parameter and argument (0.0.8 plan, step 1e).
///
/// With `pre_pass_core`, the Core program as lowered, before any Core pass
/// rewrites it, is stored there: the debug-info model describes the program
/// the way the user wrote it (proposal 0188).
#[allow(clippy::result_large_err, clippy::too_many_arguments)]
pub fn lower_program_to_ir_typed(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&Interner>,
    optimize: bool,
    type_env: Option<&crate::types::type_env::TypeEnv>,
    records: Option<&crate::ast::type_infer::TypeRecords>,
    class_env: Option<&crate::types::class_env::ClassEnv>,
    evidence: Option<&crate::types::evidence::EvidenceMap>,
    member_schemes: Option<crate::core::lower_ast::ModuleMemberSchemes<'_>>,
    pre_pass_core: Option<&mut Option<crate::core::CoreProgram>>,
) -> Result<(IrProgram, Vec<Diagnostic>), Diagnostic> {
    lower_program_to_ir_impl(
        program,
        hm_expr_types,
        interner,
        optimize,
        type_env,
        records,
        class_env,
        evidence,
        member_schemes,
        pre_pass_core,
    )
}

#[allow(clippy::result_large_err, clippy::too_many_arguments)]
fn lower_program_to_ir_impl(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&Interner>,
    optimize: bool,
    type_env: Option<&crate::types::type_env::TypeEnv>,
    records: Option<&crate::ast::type_infer::TypeRecords>,
    class_env: Option<&crate::types::class_env::ClassEnv>,
    evidence: Option<&crate::types::evidence::EvidenceMap>,
    member_schemes: Option<crate::core::lower_ast::ModuleMemberSchemes<'_>>,
    pre_pass_core: Option<&mut Option<crate::core::CoreProgram>>,
) -> Result<(IrProgram, Vec<Diagnostic>), Diagnostic> {
    // Only a caller with inference's records can have every binder typed.
    let flags = match records {
        Some(_) => crate::core::passes::lint::LintFlags::LOWERED,
        None => crate::core::passes::lint::LintFlags::default(),
    };
    let mut core = lower_program_to_core_typed(
        program,
        hm_expr_types,
        interner,
        type_env,
        records,
        class_env,
        evidence,
        member_schemes,
        pre_pass_core,
        flags,
    )?;
    let warnings = if let Some(interner) = interner {
        crate::core::passes::run_core_passes_with_interner_and_warnings(
            &mut core, interner, optimize,
        )?
    } else {
        run_core_passes(&mut core)?;
        Vec::new()
    };
    lower_core_to_ir(&core, hm_expr_types, interner, warnings)
}

/// The first half of [`lower_program_to_ir_typed`]: the program in Core, with
/// the dictionaries it names, before any Core pass. A caller that runs the
/// passes itself goes on with [`lower_core_to_ir`]. `flags` says how to lint it.
#[allow(clippy::result_large_err, clippy::too_many_arguments)]
pub fn lower_program_to_core_typed(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&Interner>,
    type_env: Option<&crate::types::type_env::TypeEnv>,
    records: Option<&crate::ast::type_infer::TypeRecords>,
    class_env: Option<&crate::types::class_env::ClassEnv>,
    evidence: Option<&crate::types::evidence::EvidenceMap>,
    member_schemes: Option<crate::core::lower_ast::ModuleMemberSchemes<'_>>,
    pre_pass_core: Option<&mut Option<crate::core::CoreProgram>>,
    flags: crate::core::passes::lint::LintFlags,
) -> Result<crate::core::CoreProgram, Diagnostic> {
    let _timer = crate::shared::pass_times::start("ast to core");
    // 0.0.8 plan step 1e: dictionary parameters, arguments and method calls
    // come from evidence, and elaboration only defines the dictionaries the
    // program names.
    let (mut core, errors) = crate::core::lower_ast::lower_program_ast_with_evidence(
        program,
        hm_expr_types,
        interner,
        type_env,
        records,
        class_env,
        evidence,
        member_schemes,
    );
    if let Some(error) = errors.into_iter().next() {
        return Err(error);
    }

    crate::core::passes::finish_lowering(&mut core, class_env, interner, flags)?;
    if let Some(slot) = pre_pass_core {
        *slot = Some(core.erased());
    }
    Ok(core)
}

/// The second half of [`lower_program_to_ir_typed`]: Core, after its passes,
/// through Aether to the CFG. `warnings` are the passes' own.
#[allow(clippy::result_large_err)]
pub fn lower_core_to_ir(
    core: &crate::core::CoreProgram,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&Interner>,
    mut warnings: Vec<Diagnostic>,
) -> Result<(IrProgram, Vec<Diagnostic>), Diagnostic> {
    let (aether, mut aether_warnings) = if let Some(interner) = interner {
        crate::aether::lower_core_to_aether_program(
            core,
            Some(interner),
            crate::aether::borrow_infer::BorrowRegistry::default(),
        )?
    } else {
        crate::aether::lower_core_to_aether_program(
            core,
            None,
            crate::aether::borrow_infer::BorrowRegistry::default(),
        )?
    };
    warnings.append(&mut aether_warnings);
    if crate::aether::verify::contract_gate() {
        crate::core::passes::verify_aether_program_contract(&aether, interner)?;
    }

    // Aether diagnostics (works for all backends: VM, JIT, LLVM).
    // Uses a static flag to print only once even if called multiple times.
    {
        use std::sync::atomic::{AtomicBool, Ordering};
        static PRINTED: AtomicBool = AtomicBool::new(false);

        let aether_stats = std::env::var("FLUX_AETHER_STATS").is_ok_and(|v| v == "1");
        let aether_verify = std::env::var("FLUX_AETHER_VERIFY").is_ok_and(|v| v == "1");

        if (aether_stats || aether_verify) && !PRINTED.swap(true, Ordering::SeqCst) {
            let mut total = crate::aether::AetherStats::default();
            let mut all_diags = Vec::new();

            for def in aether.defs() {
                let s = crate::aether::collect_stats(&def.expr);
                total.dups += s.dups;
                total.drops += s.drops;
                total.reuses += s.reuses;
                total.drop_specs += s.drop_specs;
                total.allocs += s.allocs;

                if aether_verify {
                    all_diags.extend(crate::aether::verify::verify_diagnostics_aether(&def.expr));
                }
            }

            if aether_stats {
                eprintln!("── Aether stats ──");
                eprintln!("{total}");
            }

            if aether_verify {
                if all_diags.is_empty() {
                    eprintln!("── Aether verify ── OK (no issues found)");
                } else {
                    eprintln!("── Aether verify ── {} issue(s) found:", all_diags.len());
                    for d in &all_diags {
                        eprintln!("  {:?}: {}", d.kind, d.message);
                    }
                }
            }
        }
    }

    let mut ir = crate::shared::pass_times::time("aether to cfg", || lower_aether_to_ir(&aether));
    ir.hm_expr_types = hm_expr_types.clone();
    ir.core = Some(aether.into_core());
    Ok((ir, warnings))
}

/// Update `function_id` in each `IrTopLevelItem::Function` of `items` to
/// reference the Core IR-derived CFG function instead of the old structured-IR
/// function.  Matching is done by function name.  Items whose name is not
/// present in `core_items` are left unchanged (e.g. module-nested functions
/// that the Core IR pipeline does not yet lower).
///
/// Returns the set of old `FunctionId`s that were NOT replaced (i.e. functions
/// the Core IR doesn't cover).  The caller must preserve the corresponding
/// `IrFunction` entries from the old function list for these IDs.
pub fn patch_function_ids_from_core(
    items: &mut [IrTopLevelItem],
    core_items: &[IrTopLevelItem],
) -> Vec<FunctionId> {
    let name_to_id: HashMap<Identifier, FunctionId> = core_items
        .iter()
        .filter_map(|item| {
            if let IrTopLevelItem::Function { name, function_id: Some(id), .. } = item {
                Some((*name, *id))
            } else {
                None
            }
        })
        .collect();
    let mut kept_old_ids = Vec::new();
    patch_function_ids_recursive(items, &name_to_id, &mut kept_old_ids);
    kept_old_ids
}

fn patch_function_ids_recursive(
    items: &mut [IrTopLevelItem],
    name_to_id: &HashMap<Identifier, FunctionId>,
    kept_old_ids: &mut Vec<FunctionId>,
) {
    for item in items {
        match item {
            IrTopLevelItem::Function { name, function_id, .. } => {
                if let Some(&core_id) = name_to_id.get(name) {
                    // Replace with the Core IR function_id.
                    *function_id = Some(core_id);
                } else {
                    // No Core IR match — keep the original function_id so the
                    // old IrFunction can still be looked up.  The caller must
                    // merge the old function into the new function list.
                    if let Some(old_id) = *function_id {
                        kept_old_ids.push(old_id);
                    }
                }
            }
            IrTopLevelItem::Module { body, .. } => {
                patch_function_ids_recursive(body, name_to_id, kept_old_ids);
            }
            _ => {}
        }
    }
}

macro_rules! id_type {
    ($name:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u32);
    };
}

id_type!(IrVar);
id_type!(BlockId);
id_type!(FunctionId);
id_type!(GlobalId);
id_type!(LiteralId);
id_type!(AdtId);
id_type!(EffectId);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IrType {
    Tagged,
    Int,
    Float,
    Bool,
    String,
    List,
    Array,
    Tuple(usize),
    Hash,
    Adt(AdtId),
    Function(usize),
    Unit,
    Never,
}

impl IrType {
    pub fn from_core_type(core_type: &CoreType) -> Self {
        match core_type {
            CoreType::Int => Self::Int,
            CoreType::Float => Self::Float,
            CoreType::Bool => Self::Bool,
            CoreType::String => Self::String,
            CoreType::Unit => Self::Unit,
            CoreType::Never => Self::Never,
            CoreType::List(_) => Self::List,
            CoreType::Array(_) => Self::Array,
            CoreType::Map(_, _) => Self::Hash,
            CoreType::Tuple(elems) => Self::Tuple(elems.len()),
            CoreType::Function(params, _, _) => Self::Function(params.len()),
            _ => Self::Tagged,
        }
    }

    /// What a value held as `rep` is, as far as `rep` says.
    pub fn from_rep(rep: FluxRep) -> Self {
        match rep {
            FluxRep::IntRep => Self::Int,
            FluxRep::FloatRep => Self::Float,
            FluxRep::BoolRep => Self::Bool,
            FluxRep::UnitRep => Self::Unit,
            FluxRep::BoxedRep | FluxRep::TaggedRep => Self::Tagged,
        }
    }

    pub fn is_generic_rep(&self) -> bool {
        matches!(self, Self::Tagged)
    }
}

#[derive(Debug, Clone)]
pub struct IrMetadata {
    pub span: Option<Span>,
    pub inferred_type: Option<InferType>,
    pub expr_id: Option<ExprId>,
}

impl IrMetadata {
    pub fn empty() -> Self {
        Self { span: None, inferred_type: None, expr_id: None }
    }

    /// Create metadata carrying only a source span.
    pub fn from_span(span: Span) -> Self {
        Self { span: Some(span), inferred_type: None, expr_id: None }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum IrConst {
    Int(i64),
    Float(f64),
    Bool(bool),
    String(String),
    Unit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    IAdd,
    ISub,
    IMul,
    IDiv,
    IMod,
    FAdd,
    FSub,
    FMul,
    FDiv,
}

#[derive(Debug, Clone)]
pub enum IrStringPart {
    Literal(String),
    Interpolation(IrVar),
}

#[derive(Debug, Clone)]
pub struct IrHandleArm {
    pub operation_name: Identifier,
    pub resume_param: Identifier,
    pub params: Vec<Identifier>,
    pub body: Box<Expression>,
    pub metadata: IrMetadata,
}

/// A handler arm in a `HandleScope` instruction.
/// Each arm is compiled as a separate function (closure) referenced by `FunctionId`.
#[derive(Debug, Clone)]
pub struct HandleScopeArm {
    pub operation_name: Identifier,
    pub function_id: FunctionId,
    pub capture_vars: Vec<IrVar>,
    pub parameterized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrTagTest {
    None,
    Some,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrListTest {
    Empty,
    Cons,
}

#[derive(Debug, Clone)]
pub enum IrExpr {
    Const(IrConst),
    Var(IrVar),
    LoadName(Identifier),
    InterpolatedString(Vec<IrStringPart>),
    Prefix {
        operator: String,
        right: IrVar,
    },
    Binary(IrBinaryOp, IrVar, IrVar),
    MakeTuple(Vec<IrVar>),
    MakeArray(Vec<IrVar>),
    MakeHash(Vec<(IrVar, IrVar)>),
    MakeList(Vec<IrVar>),
    MakeAdt(Identifier, Vec<IrVar>),
    MakeClosure(FunctionId, Vec<IrVar>),
    EmptyList,
    Index {
        left: IrVar,
        index: IrVar,
    },
    MemberAccess {
        object: IrVar,
        member: Identifier,
        /// Original module name (e.g. `Base`, `MyModule`) when known from
        /// the source.  Carried through so the bytecode CFG path can resolve
        /// the qualified binding without tracing back through IrVars.
        module_name: Option<Identifier>,
    },
    TupleFieldAccess {
        object: IrVar,
        index: usize,
    },
    TupleArityTest {
        value: IrVar,
        arity: usize,
    },
    TagTest {
        value: IrVar,
        tag: IrTagTest,
    },
    TagPayload {
        value: IrVar,
        tag: IrTagTest,
    },
    ListTest {
        value: IrVar,
        tag: IrListTest,
    },
    ListHead {
        value: IrVar,
    },
    ListTail {
        value: IrVar,
    },
    AdtTagTest {
        value: IrVar,
        constructor: Identifier,
    },
    AdtField {
        value: IrVar,
        index: usize,
    },
    None,
    Some(IrVar),
    Left(IrVar),
    Right(IrVar),
    Cons {
        head: IrVar,
        tail: IrVar,
    },
    Perform {
        effect: Identifier,
        operation: Identifier,
        args: Vec<IrVar>,
    },
    Handle {
        expr: IrVar,
        effect: Identifier,
        arms: Vec<IrHandleArm>,
    },
    /// Aether Phase 7 (Perceus): try to reuse token's allocation.
    /// Returns non-null if uniquely owned, null if shared.
    DropReuse(IrVar),
    /// Aether Phase 7 (Perceus): construct Cons, reusing token if non-null.
    ReuseCons {
        token: IrVar,
        head: IrVar,
        tail: IrVar,
        /// Reuse specialization: bit 0 = head changed, bit 1 = tail changed.
        /// `None` = write all fields.
        field_mask: Option<u64>,
    },
    /// Aether Phase 7 (Perceus): construct Some, reusing token if non-null.
    ReuseSome {
        token: IrVar,
        inner: IrVar,
    },
    /// Aether Phase 7 (Perceus): construct Left, reusing token if non-null.
    ReuseLeft {
        token: IrVar,
        inner: IrVar,
    },
    /// Aether Phase 7 (Perceus): construct Right, reusing token if non-null.
    ReuseRight {
        token: IrVar,
        inner: IrVar,
    },
    /// Aether Phase 7 (Perceus): construct ADT, reusing token if non-null.
    ReuseAdt {
        token: IrVar,
        constructor: Identifier,
        fields: Vec<IrVar>,
        /// Reuse specialization: bit `i` set = field `i` changed.
        /// `None` = write all fields.
        field_mask: Option<u64>,
    },
    /// Aether: test if a value's Rc is uniquely owned (strong_count == 1).
    /// Returns a boolean (true = unique, false = shared).
    IsUnique(IrVar),
}

impl IrExpr {
    /// Every variable this expression reads, in field order.
    ///
    /// The clauses of a `Handle` are AST expressions, which name identifiers
    /// and not variables, so they add nothing here.
    pub fn operands(&self) -> Vec<IrVar> {
        match self {
            IrExpr::Const(_) | IrExpr::LoadName(_) | IrExpr::EmptyList | IrExpr::None => Vec::new(),
            IrExpr::InterpolatedString(parts) => parts
                .iter()
                .filter_map(|part| match part {
                    IrStringPart::Interpolation(var) => Some(*var),
                    IrStringPart::Literal(_) => None,
                })
                .collect(),
            IrExpr::MakeTuple(vars)
            | IrExpr::MakeArray(vars)
            | IrExpr::MakeList(vars)
            | IrExpr::MakeAdt(_, vars)
            | IrExpr::MakeClosure(_, vars)
            | IrExpr::Perform { args: vars, .. } => vars.clone(),
            IrExpr::MakeHash(pairs) => {
                pairs.iter().flat_map(|(key, value)| [*key, *value]).collect()
            }
            IrExpr::Var(var)
            | IrExpr::Prefix { right: var, .. }
            | IrExpr::MemberAccess { object: var, .. }
            | IrExpr::TupleFieldAccess { object: var, .. }
            | IrExpr::TupleArityTest { value: var, .. }
            | IrExpr::TagTest { value: var, .. }
            | IrExpr::TagPayload { value: var, .. }
            | IrExpr::ListTest { value: var, .. }
            | IrExpr::ListHead { value: var }
            | IrExpr::ListTail { value: var }
            | IrExpr::AdtTagTest { value: var, .. }
            | IrExpr::AdtField { value: var, .. }
            | IrExpr::Some(var)
            | IrExpr::Left(var)
            | IrExpr::Right(var)
            | IrExpr::Handle { expr: var, .. }
            | IrExpr::DropReuse(var)
            | IrExpr::IsUnique(var) => vec![*var],
            IrExpr::Binary(_, left, right)
            | IrExpr::Index { left, index: right }
            | IrExpr::Cons { head: left, tail: right }
            | IrExpr::ReuseSome { token: left, inner: right }
            | IrExpr::ReuseLeft { token: left, inner: right }
            | IrExpr::ReuseRight { token: left, inner: right } => vec![*left, *right],
            IrExpr::ReuseCons { token, head, tail, .. } => vec![*token, *head, *tail],
            IrExpr::ReuseAdt { token, fields, .. } => {
                std::iter::once(*token).chain(fields.iter().copied()).collect()
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum IrCallTarget {
    Direct(FunctionId),
    Named(Identifier),
    Var(IrVar),
    Primop(CorePrimOp),
}

impl IrCallTarget {
    /// The variable that holds the function, when a variable does.
    pub fn var(&self) -> Option<IrVar> {
        match self {
            IrCallTarget::Var(var) => Some(*var),
            IrCallTarget::Direct(_) | IrCallTarget::Named(_) | IrCallTarget::Primop(_) => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum IrInstr {
    Assign {
        dest: IrVar,
        expr: IrExpr,
        metadata: IrMetadata,
    },
    Call {
        dest: IrVar,
        target: IrCallTarget,
        args: Vec<IrVar>,
        metadata: IrMetadata,
    },
    /// Scoped effect handler: installs a handler before executing the body
    /// blocks, then removes it after. Solves the ordering issue where
    /// `IrExpr::Handle` emits body instructions before the handler install.
    ///
    /// Bytecode emission order:
    ///   arm closures → OpHandle → body blocks → OpEndHandle
    HandleScope {
        effect: Identifier,
        arms: Vec<HandleScopeArm>,
        initial_state: Option<IrVar>,
        /// Where the clauses run, as the native backend decides it
        /// (`aether::tail_resumptive::handle_kind`): in place at the perform,
        /// or at the handle under its own evidence (KI-233, KI-243).
        kind: crate::aether::tail_resumptive::HandleKind,
        /// Whether no clause names its `resume`, so a perform needs no
        /// continuation.
        never_resumes: bool,
        /// Entry block for the handled body.
        body_entry: BlockId,
        /// Var holding the body's result (set in the body blocks).
        body_result: IrVar,
        dest: IrVar,
        metadata: IrMetadata,
    },
    /// Aether: early release of a variable — signals that this variable's
    /// last use has passed and its Rc refcount can be decremented now rather
    /// than waiting for scope exit. In the VM this is a no-op (Rc drop is
    /// automatic), but it enables future backends to reclaim memory sooner.
    AetherDrop {
        var: IrVar,
        metadata: IrMetadata,
    },
}

impl IrInstr {
    /// Every variable this instruction reads.
    pub fn operands(&self) -> Vec<IrVar> {
        match self {
            IrInstr::Assign { expr, .. } => expr.operands(),
            IrInstr::Call { target, args, .. } => {
                target.var().into_iter().chain(args.iter().copied()).collect()
            }
            IrInstr::HandleScope { arms, initial_state, .. } => {
                let captures = arms.iter().flat_map(|arm| arm.capture_vars.iter().copied());
                initial_state.iter().copied().chain(captures).collect()
            }
            IrInstr::AetherDrop { var, .. } => vec![*var],
        }
    }
}

#[derive(Debug, Clone)]
pub enum IrTerminator {
    Jump(BlockId, Vec<IrVar>, IrMetadata),
    Branch { cond: IrVar, then_block: BlockId, else_block: BlockId, metadata: IrMetadata },
    Return(IrVar, IrMetadata),
    TailCall { callee: IrCallTarget, args: Vec<IrVar>, metadata: IrMetadata },
    Unreachable(IrMetadata),
}

impl IrTerminator {
    /// Every variable this terminator reads.
    pub fn operands(&self) -> Vec<IrVar> {
        match self {
            IrTerminator::Jump(_, args, _) => args.clone(),
            IrTerminator::Branch { cond, .. } => vec![*cond],
            IrTerminator::Return(var, _) => vec![*var],
            IrTerminator::TailCall { callee, args, .. } => {
                callee.var().into_iter().chain(args.iter().copied()).collect()
            }
            IrTerminator::Unreachable(_) => Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct IrBlockParam {
    pub var: IrVar,
    pub ty: IrType,
}

#[derive(Debug, Clone)]
pub struct IrBlock {
    pub id: BlockId,
    pub params: Vec<IrBlockParam>,
    pub instrs: Vec<IrInstr>,
    pub terminator: IrTerminator,
}

#[derive(Debug, Clone)]
pub struct IrParam {
    pub name: Identifier,
    pub var: IrVar,
    pub ty: IrType,
}

#[derive(Debug, Clone)]
pub enum IrFunctionOrigin {
    ModuleTopLevel,
    NamedFunction,
    FunctionLiteral,
}

#[derive(Debug, Clone)]
pub struct IrFunction {
    pub id: FunctionId,
    pub name: Option<Identifier>,
    pub params: Vec<IrParam>,
    pub parameter_types: Vec<Option<TypeExpr>>,
    pub return_type_annotation: Option<TypeExpr>,
    pub effects: Vec<EffectExpr>,
    pub captures: Vec<Identifier>,
    pub body_span: Span,
    pub ret_type: IrType,
    pub blocks: Vec<IrBlock>,
    pub entry: BlockId,
    pub origin: IrFunctionOrigin,
    pub metadata: IrMetadata,
    /// HM-inferred parameter types (from Core IR, not source annotations).
    pub inferred_param_types: Vec<Option<CoreType>>,
    /// HM-inferred return type (from Core IR, not source annotations).
    pub inferred_return_type: Option<CoreType>,
}

impl IrFunction {
    /// The parameters a caller passes. A lifted function's captures come
    /// before them.
    pub fn explicit_params(&self) -> &[IrParam] {
        &self.params[self.captured_params().len()..]
    }

    /// The parameters that stand for what the function's closure captured.
    pub fn captured_params(&self) -> &[IrParam] {
        match self.origin {
            IrFunctionOrigin::FunctionLiteral => &self.params[..self.captures.len()],
            _ => &[],
        }
    }

    /// Whether it has a lambda, a nested function or a handler, whose clauses
    /// are functions too.
    pub fn has_inner_functions(&self) -> bool {
        self.blocks.iter().flat_map(|block| &block.instrs).any(|instr| {
            matches!(
                instr,
                IrInstr::Assign { expr: IrExpr::MakeClosure(..), .. } | IrInstr::HandleScope { .. }
            )
        })
    }

    /// What each `HandleScope` leaves: the parameter of the block after it.
    pub fn handle_results(&self) -> impl Iterator<Item = IrVar> + '_ {
        self.blocks.iter().flat_map(|block| &block.instrs).filter_map(|instr| match instr {
            IrInstr::HandleScope { dest, .. } => Some(*dest),
            _ => None,
        })
    }

    pub fn reads_members(&self) -> bool {
        self.blocks
            .iter()
            .flat_map(|block| &block.instrs)
            .any(|instr| matches!(instr, IrInstr::Assign { expr: IrExpr::MemberAccess { .. }, .. }))
    }
}

#[derive(Debug, Clone)]
pub enum IrTopLevelItem {
    Let {
        is_public: bool,
        name: Identifier,
        type_annotation: Option<TypeExpr>,
        value: Expression,
        span: Span,
    },
    LetDestructure {
        is_public: bool,
        pattern: Pattern,
        value: Expression,
        span: Span,
    },
    Return {
        value: Option<Expression>,
        span: Span,
    },
    Expression {
        expression: Expression,
        has_semicolon: bool,
        span: Span,
    },
    Function {
        is_public: bool,
        name: Identifier,
        type_params: Vec<Identifier>,
        function_id: Option<FunctionId>,
        parameters: Vec<Identifier>,
        parameter_types: Vec<Option<TypeExpr>>,
        return_type: Option<TypeExpr>,
        effects: Vec<EffectExpr>,
        body: Block,
        span: Span,
    },
    Assign {
        name: Identifier,
        value: Expression,
        span: Span,
    },
    Module {
        name: Identifier,
        body: Vec<IrTopLevelItem>,
        span: Span,
    },
    Import {
        name: Identifier,
        alias: Option<Identifier>,
        except: Vec<Identifier>,
        exposing: crate::syntax::statement::ImportExposing,
        span: Span,
    },
    Data {
        name: Identifier,
        type_params: Vec<Identifier>,
        variants: Vec<DataVariant>,
        span: Span,
    },
    EffectDecl {
        name: Identifier,
        ops: Vec<EffectOp>,
        span: Span,
    },
    /// `alias Name = <E1 | E2 | ...>` (Proposal 0161 B1).
    EffectAlias {
        name: Identifier,
        expansion: EffectExpr,
        span: Span,
    },
    TypeAlias(crate::syntax::statement::TypeAliasDecl),
    Class {
        name: Identifier,
        type_params: Vec<Identifier>,
        superclasses: Vec<crate::syntax::type_class::ClassConstraint>,
        methods: Vec<crate::syntax::type_class::ClassMethod>,
        span: Span,
    },
    Instance {
        class_name: Identifier,
        type_args: Vec<TypeExpr>,
        context: Vec<crate::syntax::type_class::ClassConstraint>,
        methods: Vec<crate::syntax::type_class::InstanceMethod>,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub struct IrGlobalBinding {
    pub name: Identifier,
    pub var: IrVar,
}

#[derive(Debug, Clone)]
pub struct IrProgram {
    pub top_level_items: Vec<IrTopLevelItem>,
    pub functions: Vec<IrFunction>,
    pub entry: FunctionId,
    pub globals: Vec<Identifier>,
    pub global_bindings: Vec<IrGlobalBinding>,
    pub hm_expr_types: HashMap<ExprId, InferType>,
    /// Core IR representation — populated by `lower_program_to_ir`.
    /// `None` when the Core IR lowering pass has not been run.
    pub core: Option<crate::core::CoreProgram>,
}

impl IrProgram {
    pub fn top_level_items(&self) -> &[IrTopLevelItem] {
        &self.top_level_items
    }

    pub fn hm_expr_types(&self) -> &HashMap<ExprId, InferType> {
        &self.hm_expr_types
    }

    pub fn top_level_items_mut(&mut self) -> &mut Vec<IrTopLevelItem> {
        &mut self.top_level_items
    }

    pub fn hm_expr_types_mut(&mut self) -> &mut HashMap<ExprId, InferType> {
        &mut self.hm_expr_types
    }

    pub fn functions(&self) -> &[IrFunction] {
        &self.functions
    }

    pub fn functions_mut(&mut self) -> &mut Vec<IrFunction> {
        &mut self.functions
    }

    pub fn entry(&self) -> FunctionId {
        self.entry
    }

    pub fn set_entry(&mut self, entry: FunctionId) {
        self.entry = entry;
    }

    pub fn globals(&self) -> &[Identifier] {
        &self.globals
    }

    pub fn globals_mut(&mut self) -> &mut Vec<Identifier> {
        &mut self.globals
    }

    pub fn global_bindings(&self) -> &[IrGlobalBinding] {
        &self.global_bindings
    }

    pub fn global_bindings_mut(&mut self) -> &mut Vec<IrGlobalBinding> {
        &mut self.global_bindings
    }

    pub fn function_mut(&mut self, id: FunctionId) -> Option<&mut IrFunction> {
        self.functions.iter_mut().find(|function| function.id == id)
    }
}

fn ir_fmt_var(v: IrVar) -> String {
    format!("v{}", v.0)
}

fn ir_fmt_block(b: BlockId) -> String {
    format!("b{}", b.0)
}

fn ir_fmt_call_target(target: &IrCallTarget) -> String {
    match target {
        IrCallTarget::Direct(fid) => format!("fn{}", fid.0),
        IrCallTarget::Named(name) => format!("#{}", name.as_u32()),
        IrCallTarget::Var(v) => ir_fmt_var(*v),
        IrCallTarget::Primop(op) => format!("@{}", primop_name(op)),
    }
}

fn ir_fmt_terminator(t: &IrTerminator) -> String {
    match t {
        IrTerminator::Return(v, _) => format!("Return {}", ir_fmt_var(*v)),
        IrTerminator::Jump(b, args, _) => {
            let args_s: Vec<_> = args.iter().map(|v| ir_fmt_var(*v)).collect();
            format!("Jump {}({})", ir_fmt_block(*b), args_s.join(", "))
        }
        IrTerminator::Branch { cond, then_block, else_block, .. } => format!(
            "Branch {} ? {} : {}",
            ir_fmt_var(*cond),
            ir_fmt_block(*then_block),
            ir_fmt_block(*else_block)
        ),
        IrTerminator::TailCall { callee, args, .. } => {
            let args_s: Vec<_> = args.iter().map(|v| ir_fmt_var(*v)).collect();
            format!("TailCall {}({})", ir_fmt_call_target(callee), args_s.join(", "))
        }
        IrTerminator::Unreachable(_) => "Unreachable".to_string(),
    }
}

fn ir_fmt_expr(expr: &IrExpr) -> String {
    match expr {
        IrExpr::Const(c) => match c {
            IrConst::Int(n) => format!("Const({})", n),
            IrConst::Float(f) => format!("Const({}f)", f),
            IrConst::Bool(b) => format!("Const({})", b),
            IrConst::String(s) => format!("Const({:?})", s),
            IrConst::Unit => "Const(())".to_string(),
        },
        IrExpr::Var(v) => ir_fmt_var(*v),
        IrExpr::LoadName(n) => format!("LoadName(#{})", n.as_u32()),
        IrExpr::InterpolatedString(parts) => {
            let inner: Vec<_> = parts
                .iter()
                .map(|p| match p {
                    IrStringPart::Literal(s) => format!("{:?}", s),
                    IrStringPart::Interpolation(v) => ir_fmt_var(*v),
                })
                .collect();
            format!("InterpolatedString[{}]", inner.join(", "))
        }
        IrExpr::Prefix { operator, right } => {
            format!("Prefix({}, {})", operator, ir_fmt_var(*right))
        }
        IrExpr::Binary(op, lhs, rhs) => {
            format!("Binary({:?}, {}, {})", op, ir_fmt_var(*lhs), ir_fmt_var(*rhs))
        }
        IrExpr::MakeTuple(vars) => {
            let s: Vec<_> = vars.iter().map(|v| ir_fmt_var(*v)).collect();
            format!("MakeTuple({})", s.join(", "))
        }
        IrExpr::MakeArray(vars) => {
            let s: Vec<_> = vars.iter().map(|v| ir_fmt_var(*v)).collect();
            format!("MakeArray({})", s.join(", "))
        }
        IrExpr::MakeList(vars) => {
            let s: Vec<_> = vars.iter().map(|v| ir_fmt_var(*v)).collect();
            format!("MakeList({})", s.join(", "))
        }
        IrExpr::MakeHash(pairs) => {
            let s: Vec<_> = pairs
                .iter()
                .map(|(k, v)| format!("{}: {}", ir_fmt_var(*k), ir_fmt_var(*v)))
                .collect();
            format!("MakeHash({})", s.join(", "))
        }
        IrExpr::MakeAdt(name, fields) => {
            let s: Vec<_> = fields.iter().map(|v| ir_fmt_var(*v)).collect();
            format!("MakeAdt(#{}, [{}])", name.as_u32(), s.join(", "))
        }
        IrExpr::MakeClosure(fid, captures) => {
            let s: Vec<_> = captures.iter().map(|v| ir_fmt_var(*v)).collect();
            format!("MakeClosure(fn{}, [{}])", fid.0, s.join(", "))
        }
        IrExpr::EmptyList => "EmptyList".to_string(),
        IrExpr::Index { left, index } => {
            format!("Index({}, {})", ir_fmt_var(*left), ir_fmt_var(*index))
        }
        IrExpr::MemberAccess { object, member, .. } => {
            format!("MemberAccess({}, #{})", ir_fmt_var(*object), member.as_u32())
        }
        IrExpr::TupleFieldAccess { object, index } => {
            format!("TupleFieldAccess({}, {})", ir_fmt_var(*object), index)
        }
        IrExpr::TupleArityTest { value, arity } => {
            format!("TupleArityTest({}, {})", ir_fmt_var(*value), arity)
        }
        IrExpr::TagTest { value, tag } => {
            format!("TagTest({}, {:?})", ir_fmt_var(*value), tag)
        }
        IrExpr::TagPayload { value, tag } => {
            format!("TagPayload({}, {:?})", ir_fmt_var(*value), tag)
        }
        IrExpr::ListTest { value, tag } => {
            format!("ListTest({}, {:?})", ir_fmt_var(*value), tag)
        }
        IrExpr::ListHead { value } => format!("ListHead({})", ir_fmt_var(*value)),
        IrExpr::ListTail { value } => format!("ListTail({})", ir_fmt_var(*value)),
        IrExpr::AdtTagTest { value, constructor } => {
            format!("AdtTagTest({}, #{})", ir_fmt_var(*value), constructor.as_u32())
        }
        IrExpr::AdtField { value, index } => {
            format!("AdtField({}, {})", ir_fmt_var(*value), index)
        }
        IrExpr::None => "None".to_string(),
        IrExpr::Some(v) => format!("Some({})", ir_fmt_var(*v)),
        IrExpr::Left(v) => format!("Left({})", ir_fmt_var(*v)),
        IrExpr::Right(v) => format!("Right({})", ir_fmt_var(*v)),
        IrExpr::Cons { head, tail } => {
            format!("Cons({}, {})", ir_fmt_var(*head), ir_fmt_var(*tail))
        }
        IrExpr::Perform { effect, operation, args } => {
            let s: Vec<_> = args.iter().map(|v| ir_fmt_var(*v)).collect();
            format!("Perform(#{}.#{}, [{}])", effect.as_u32(), operation.as_u32(), s.join(", "))
        }
        IrExpr::Handle { expr, effect, arms } => {
            format!("Handle(v{}, #{}, {} arms)", expr.0, effect.as_u32(), arms.len())
        }
        IrExpr::DropReuse(var) => format!("DropReuse({})", ir_fmt_var(*var)),
        IrExpr::ReuseCons { token, head, tail, field_mask } => {
            let base = format!(
                "ReuseCons({}, {}, {})",
                ir_fmt_var(*token),
                ir_fmt_var(*head),
                ir_fmt_var(*tail)
            );
            if let Some(mask) = field_mask { format!("{} @mask=0b{:b}", base, mask) } else { base }
        }
        IrExpr::ReuseSome { token, inner } => {
            format!("ReuseSome({}, {})", ir_fmt_var(*token), ir_fmt_var(*inner))
        }
        IrExpr::ReuseLeft { token, inner } => {
            format!("ReuseLeft({}, {})", ir_fmt_var(*token), ir_fmt_var(*inner))
        }
        IrExpr::ReuseRight { token, inner } => {
            format!("ReuseRight({}, {})", ir_fmt_var(*token), ir_fmt_var(*inner))
        }
        IrExpr::ReuseAdt { token, constructor, fields, field_mask } => {
            let s: Vec<_> = fields.iter().map(|v| ir_fmt_var(*v)).collect();
            let base = format!(
                "ReuseAdt({}, #{}, [{}])",
                ir_fmt_var(*token),
                constructor.as_u32(),
                s.join(", ")
            );
            if let Some(mask) = field_mask { format!("{} @mask=0b{:b}", base, mask) } else { base }
        }
        IrExpr::IsUnique(var) => format!("IsUnique({})", ir_fmt_var(*var)),
    }
}

impl IrProgram {
    pub fn function(&self, id: FunctionId) -> Option<&IrFunction> {
        self.functions.iter().find(|function| function.id == id)
    }

    pub fn dump_text(&self) -> String {
        let mut out = String::new();
        for function in &self.functions {
            let origin = match function.origin {
                IrFunctionOrigin::ModuleTopLevel => "ModuleTopLevel",
                IrFunctionOrigin::NamedFunction => "NamedFunction",
                IrFunctionOrigin::FunctionLiteral => "FunctionLiteral",
            };
            let name = function
                .name
                .map(|n| format!("#{}", n.as_u32()))
                .unwrap_or_else(|| "<anon>".to_string());
            out.push_str(&format!("fn {} [{}]\n", name, origin));
            for block in &function.blocks {
                out.push_str(&format!("  b{}(", block.id.0));
                for (i, param) in block.params.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&format!("v{}: {:?}", param.var.0, param.ty));
                }
                out.push_str("):\n");
                for instr in &block.instrs {
                    match instr {
                        IrInstr::Assign { dest, expr, .. } => {
                            out.push_str(&format!("    v{} = {}\n", dest.0, ir_fmt_expr(expr)));
                        }
                        IrInstr::Call { dest, target, args, .. } => {
                            let args_s: Vec<_> = args.iter().map(|v| format!("v{}", v.0)).collect();
                            out.push_str(&format!(
                                "    v{} = call {}({})\n",
                                dest.0,
                                ir_fmt_call_target(target),
                                args_s.join(", ")
                            ));
                        }
                        IrInstr::HandleScope { effect, arms, body_entry, dest, .. } => {
                            let arm_s: Vec<_> = arms
                                .iter()
                                .map(|a| {
                                    format!(
                                        "#{} -> fn{} [{}]",
                                        a.operation_name.as_u32(),
                                        a.function_id.0,
                                        a.capture_vars
                                            .iter()
                                            .map(|v| format!("v{}", v.0))
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    )
                                })
                                .collect();
                            out.push_str(&format!(
                                "    v{} = HandleScope(#{}, body=B{}, arms=[{}])\n",
                                dest.0,
                                effect.as_u32(),
                                body_entry.0,
                                arm_s.join(", ")
                            ));
                        }
                        IrInstr::AetherDrop { var, .. } => {
                            out.push_str(&format!("    drop v{}\n", var.0));
                        }
                    }
                }
                out.push_str(&format!("    {}\n", ir_fmt_terminator(&block.terminator)));
            }
            out.push('\n');
        }
        out
    }

    /// Like `dump_text` but resolves symbol IDs to human-readable names via `interner`.
    pub fn dump_text_with_interner(&self, interner: &crate::syntax::interner::Interner) -> String {
        let sym = |s: Identifier| interner.resolve(s).to_string();
        let fmt_name = |n: Option<Identifier>| n.map(sym).unwrap_or_else(|| "<anon>".to_string());
        let fmt_target = |t: &IrCallTarget| match t {
            IrCallTarget::Direct(fid) => format!("fn{}", fid.0),
            IrCallTarget::Named(name) => sym(*name),
            IrCallTarget::Var(v) => format!("v{}", v.0),
            IrCallTarget::Primop(op) => format!("@{}", primop_name(op)),
        };
        let fmt_term = |t: &IrTerminator| {
            let fv = |v: IrVar| format!("v{}", v.0);
            let fb = |b: BlockId| format!("b{}", b.0);
            match t {
                IrTerminator::Return(v, _) => format!("Return {}", fv(*v)),
                IrTerminator::Jump(b, args, _) => {
                    let a: Vec<_> = args.iter().map(|v| fv(*v)).collect();
                    format!("Jump {}({})", fb(*b), a.join(", "))
                }
                IrTerminator::Branch { cond, then_block, else_block, .. } => {
                    format!("Branch {} ? {} : {}", fv(*cond), fb(*then_block), fb(*else_block))
                }
                IrTerminator::TailCall { callee, args, .. } => {
                    let a: Vec<_> = args.iter().map(|v| fv(*v)).collect();
                    format!("TailCall {}({})", fmt_target(callee), a.join(", "))
                }
                IrTerminator::Unreachable(_) => "Unreachable".to_string(),
            }
        };

        let mut out = String::new();
        for function in &self.functions {
            let origin = match function.origin {
                IrFunctionOrigin::ModuleTopLevel => "ModuleTopLevel",
                IrFunctionOrigin::NamedFunction => "NamedFunction",
                IrFunctionOrigin::FunctionLiteral => "FunctionLiteral",
            };
            out.push_str(&format!("fn {} [{}]\n", fmt_name(function.name), origin));
            for block in &function.blocks {
                out.push_str(&format!("  b{}(", block.id.0));
                for (i, param) in block.params.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&format!("v{}: {:?}", param.var.0, param.ty));
                }
                out.push_str("):\n");
                for instr in &block.instrs {
                    match instr {
                        IrInstr::Assign { dest, expr, .. } => {
                            out.push_str(&format!("    v{} = {}\n", dest.0, ir_fmt_expr(expr)));
                        }
                        IrInstr::Call { dest, target, args, .. } => {
                            let a: Vec<_> = args.iter().map(|v| format!("v{}", v.0)).collect();
                            out.push_str(&format!(
                                "    v{} = call {}({})\n",
                                dest.0,
                                fmt_target(target),
                                a.join(", ")
                            ));
                        }
                        IrInstr::HandleScope { effect, arms, body_entry, dest, .. } => {
                            let arm_s: Vec<_> = arms
                                .iter()
                                .map(|a| {
                                    let op_name = interner.resolve(a.operation_name);
                                    format!("{} -> fn{}", op_name, a.function_id.0)
                                })
                                .collect();
                            let eff_name = interner.resolve(*effect);
                            out.push_str(&format!(
                                "    v{} = HandleScope({}, body=B{}, arms=[{}])\n",
                                dest.0,
                                eff_name,
                                body_entry.0,
                                arm_s.join(", ")
                            ));
                        }
                        IrInstr::AetherDrop { var, .. } => {
                            out.push_str(&format!("    drop v{}\n", var.0));
                        }
                    }
                }
                out.push_str(&format!("    {}\n", fmt_term(&block.terminator)));
            }
            out.push('\n');
        }
        out
    }
}

impl fmt::Display for IrProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.dump_text())
    }
}
