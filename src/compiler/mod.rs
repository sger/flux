use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::aether::borrow_infer::{BorrowRegistry, BorrowSignature};
use crate::ast::type_infer::InferProgramConfig;
use crate::cfg::{FunctionId, IrFunction, IrInstr, IrProgram, IrTerminator};
use crate::compiler::constructor_info::ConstructorInfo;
use crate::compiler::effect_rows::EffectRow;
use crate::compiler::hm_expr_typer::HmExprTypeResult;
use crate::core::passes::lint::LintFlags;
use crate::syntax::expression::ExprId;
use crate::types::infer_effect_row::InferEffectRow;
use crate::types::{TypeVarId, infer_type::InferType, scheme::Scheme};
use crate::{
    ast::{
        TailCall, collect_free_vars_in_program,
        type_infer::{InferProgramResult, infer_program},
        type_informed_fold::type_informed_fold,
    },
    bytecode::{
        bytecode::Bytecode,
        bytecode_cache::module_cache::{CachedModuleBinding, CachedModuleBytecode},
        debug_info::{EffectSummary, FunctionDebugInfo, InstructionLocation},
        emitted_instruction::EmittedInstruction,
        op_code::{Instructions, MAX_SHORT_LOCAL, OpCode, make},
    },
    compiler::{
        adt_registry::AdtRegistry,
        binding::Binding,
        compilation_scope::CompilationScope,
        contracts::{
            AdtConstructorContractSpec, AdtContractSpec, ContractKey, FnContract,
            ModuleContractTable, to_runtime_contract, to_runtime_contract_checked,
        },
        field_registry::FieldRegistry,
        symbol_table::SymbolTable,
    },
    diagnostics::{
        CIRCULAR_DEPENDENCY, Diagnostic, DiagnosticBuilder, DiagnosticCategory, DiagnosticPhase,
        ErrorType, diagnostic_for, lookup_error_code,
        position::{Position, Span},
    },
    runtime::{function_contract::FunctionContract, runtime_type::RuntimeType, value::Value},
    syntax::{
        Identifier,
        block::Block,
        effect_expr::EffectExpr,
        expression::{ExprIdGen, Expression, StringPart},
        interner::Interner,
        module_graph::ModuleKind,
        program::Program,
        statement::{Statement, TypeAliasDecl},
        symbol::Symbol,
        type_expr::TypeExpr,
    },
    types::type_env::TypeEnv,
};

mod adt_definition;
mod adt_registry;
pub mod binding;
mod builder;
mod cfg_bytecode;
mod cfg_stack_code;
pub mod compilation_scope;
mod constrained_value;
mod constructor_info;
mod contracts;
mod debug_sites;
mod effect_rows;
mod errors;
mod expression;
pub(crate) mod field_registry;
mod hm_expr_typer;
mod last_use;
pub mod module_constants;
pub mod module_interface;
pub mod module_linker;
mod own_code;
mod passes;
pub(crate) mod pipeline;
mod spec_copies;
mod statement;
pub mod suggestions;
pub mod symbol_scope;
pub mod symbol_table;
pub(crate) mod tail_resumptive;

type CompileResult<T> = Result<T, Box<Diagnostic>>;

fn tag_diagnostics(diags: &mut [Diagnostic], phase: DiagnosticPhase) {
    for diag in diags {
        if diag.phase().is_none() {
            diag.set_phase(phase);
        }
    }
}

fn merge_effect_summary(current: EffectSummary, observed: EffectSummary) -> EffectSummary {
    match (current, observed) {
        (EffectSummary::HasEffects, _) | (_, EffectSummary::HasEffects) => {
            EffectSummary::HasEffects
        }
        (EffectSummary::Unknown, _) | (_, EffectSummary::Unknown) => EffectSummary::Unknown,
        _ => EffectSummary::Pure,
    }
}

fn remap_identifier(id: Identifier, remap: &HashMap<Symbol, Symbol>) -> Identifier {
    remap.get(&id).copied().unwrap_or(id)
}

fn remap_effect_expr(effect: &EffectExpr, remap: &HashMap<Symbol, Symbol>) -> EffectExpr {
    match effect {
        EffectExpr::Named { name, span } => {
            EffectExpr::Named { name: remap_identifier(*name, remap), span: *span }
        }
        EffectExpr::RowVar { name, span } => {
            EffectExpr::RowVar { name: remap_identifier(*name, remap), span: *span }
        }
        EffectExpr::Add { left, right, span } => EffectExpr::Add {
            left: Box::new(remap_effect_expr(left, remap)),
            right: Box::new(remap_effect_expr(right, remap)),
            span: *span,
        },
        EffectExpr::Subtract { left, right, span } => EffectExpr::Subtract {
            left: Box::new(remap_effect_expr(left, remap)),
            right: Box::new(remap_effect_expr(right, remap)),
            span: *span,
        },
    }
}

fn remap_type_expr(ty: &TypeExpr, remap: &HashMap<Symbol, Symbol>) -> TypeExpr {
    match ty {
        TypeExpr::Named { name, args, span } => TypeExpr::Named {
            name: remap_identifier(*name, remap),
            args: args.iter().map(|arg| remap_type_expr(arg, remap)).collect(),
            span: *span,
        },
        TypeExpr::Tuple { elements, span } => TypeExpr::Tuple {
            elements: elements.iter().map(|elem| remap_type_expr(elem, remap)).collect(),
            span: *span,
        },
        TypeExpr::Function { params, ret, effects, span } => TypeExpr::Function {
            params: params.iter().map(|param| remap_type_expr(param, remap)).collect(),
            ret: Box::new(remap_type_expr(ret, remap)),
            effects: effects.iter().map(|effect| remap_effect_expr(effect, remap)).collect(),
            span: *span,
        },
    }
}

fn remap_class_constraint(
    constraint: &crate::syntax::type_class::ClassConstraint,
    remap: &HashMap<Symbol, Symbol>,
) -> crate::syntax::type_class::ClassConstraint {
    crate::syntax::type_class::ClassConstraint {
        class_name: remap_identifier(constraint.class_name, remap),
        type_args: constraint.type_args.iter().map(|arg| remap_type_expr(arg, remap)).collect(),
        span: constraint.span,
    }
}

fn remap_associated_type_decl(
    declaration: &crate::syntax::type_class::AssociatedTypeDecl,
    remap: &HashMap<Symbol, Symbol>,
) -> crate::syntax::type_class::AssociatedTypeDecl {
    crate::syntax::type_class::AssociatedTypeDecl {
        name: remap_identifier(declaration.name, remap),
        params: declaration.params.iter().map(|param| remap_type_expr(param, remap)).collect(),
        span: declaration.span,
    }
}

fn remap_associated_type_equation(
    equation: &crate::syntax::type_class::AssociatedTypeEquation,
    remap: &HashMap<Symbol, Symbol>,
) -> crate::syntax::type_class::AssociatedTypeEquation {
    crate::syntax::type_class::AssociatedTypeEquation {
        name: remap_identifier(equation.name, remap),
        head: equation.head.iter().map(|arg| remap_type_expr(arg, remap)).collect(),
        body: remap_type_expr(&equation.body, remap),
        span: equation.span,
    }
}

/// Report every imported instance whose associated-type equations do not match
/// its class declaration count.
///
/// An instance defines one equation per associated type the class declares, and
/// the two lists travel through the interface separately. A short list does not
/// fail loudly on its own — the missing equation simply leaves an application
/// stuck that the defining module reduced — so the counts are compared here
/// rather than trusted, and a mismatch is reported as a stale interface. The
/// same invariant is checked for in-tree code by
/// [`ClassEnv::validate_associated_types`], which never sees imported instances
/// because they are merged after collection.
fn validate_imported_associated_types(
    imported_classes: &HashMap<crate::types::class_id::ClassId, crate::types::class_env::ClassDef>,
    imported_instances: &[crate::types::class_env::InstanceDef],
    interner: &Interner,
) -> Vec<Diagnostic> {
    imported_instances
        .iter()
        .filter_map(|instance| {
            let class_def = imported_classes.get(&instance.class_id)?;
            let declared = class_def.associated_types.len();
            let recorded = instance.associated_types.len();
            (declared != recorded).then(|| {
                let head = instance
                    .type_args
                    .iter()
                    .map(|arg| arg.display_with(interner))
                    .collect::<Vec<_>>()
                    .join(", ");
                diagnostic_for(&crate::diagnostics::compiler_errors::STALE_CLASS_INTERFACE)
                    .with_message(format!(
                        "Cached interface describes instance `{}<{}>` incompletely: class `{}` \
                         declares {declared} associated type(s) but {recorded} equation(s) were \
                         recorded.",
                        interner.resolve(instance.class_name),
                        head,
                        interner.resolve(class_def.name),
                    ))
            })
        })
        .collect()
}

/// Why a cached `public class` entry could not be rebuilt.
///
/// Carried rather than collapsed into `None` so the caller can say which part
/// of the interface was unusable — an entry that is silently dropped surfaces
/// later as an unrelated error about the instances that referenced the class.
enum StaleClassEntry {
    /// Method signatures were recorded by name but could not be rebuilt.
    Methods { recorded: usize },
    /// `superclasses` and `superclass_class_modules` disagree in length, so
    /// the superclass identities cannot be recovered.
    SuperclassIdentities { declared: usize, recorded: usize },
}

impl StaleClassEntry {
    /// What is missing, phrased for the end of "describes class `C`
    /// incompletely".
    fn detail(&self) -> String {
        match self {
            Self::Methods { recorded } => {
                format!("{recorded} method signature(s) are named but not described")
            }
            Self::SuperclassIdentities { declared, recorded } => format!(
                "{declared} superclass(es) are declared but only {recorded} \
                 owning module(s) recorded, so their identities cannot be rebuilt"
            ),
        }
    }
}

fn imported_class_def_from_entry(
    entry: &crate::types::module_interface::PublicClassEntry,
    remap: &HashMap<Symbol, Symbol>,
    interner: &mut Interner,
) -> Result<crate::types::class_env::ClassDef, StaleClassEntry> {
    let module_sym = interner.intern(&entry.class_module);
    let class_sym = interner.intern(&entry.name);
    let module = crate::types::class_id::ModulePath::from_identifier(module_sym);
    let class_type_params: Vec<_> =
        entry.type_params.iter().map(|tp| remap_identifier(*tp, remap)).collect();
    let methods = entry
        .methods
        .iter()
        .map(|method| crate::types::class_env::MethodSig {
            name: remap_identifier(method.name, remap),
            type_params: method.type_params.iter().map(|tp| remap_identifier(*tp, remap)).collect(),
            param_names: (0..method.param_types.len())
                .map(|idx| interner.intern(&format!("__x{idx}")))
                .collect(),
            param_types: method.param_types.iter().map(|ty| remap_type_expr(ty, remap)).collect(),
            return_type: remap_type_expr(&method.return_type, remap),
            arity: method.param_types.len(),
            effects: method.effects.iter().map(|effect| remap_effect_expr(effect, remap)).collect(),
            infer_type: {
                let params: Vec<_> =
                    method.param_types.iter().map(|ty| remap_type_expr(ty, remap)).collect();
                let ret = remap_type_expr(&method.return_type, remap);
                let effects: Vec<_> =
                    method.effects.iter().map(|effect| remap_effect_expr(effect, remap)).collect();
                let method_tps: Vec<_> =
                    method.type_params.iter().map(|tp| remap_identifier(*tp, remap)).collect();
                crate::types::class_env::method_infer_type(
                    &class_type_params,
                    &method_tps,
                    &params,
                    &ret,
                    &effects,
                    interner,
                )
            },
        })
        .collect::<Vec<_>>();

    if methods.is_empty() && !entry.method_names.is_empty() {
        return Err(StaleClassEntry::Methods { recorded: entry.method_names.len() });
    }

    // The owning module of each superclass is recorded in parallel with the
    // constraints themselves. Without one per constraint the identities cannot
    // be rebuilt, and a class whose superclass list is short is worse than no
    // class at all: its dictionary layout would have fewer evidence slots than
    // the module that defined it emitted, so every method slot would be read at
    // the wrong index. Refuse the entry instead, as the method check above does.
    if entry.superclass_class_modules.len() != entry.superclasses.len() {
        return Err(StaleClassEntry::SuperclassIdentities {
            declared: entry.superclasses.len(),
            recorded: entry.superclass_class_modules.len(),
        });
    }

    Ok(crate::types::class_env::ClassDef {
        name: class_sym,
        associated_types: entry
            .associated_types
            .iter()
            .map(|declaration| remap_associated_type_decl(declaration, remap))
            .collect(),
        module,
        is_public: true,
        // A class rebuilt from an interface keeps the standard library's
        // built-in status. Losing it here would silently disable the solver's
        // structural evidence for `Eq`/`Ord` over tuples, `Either` and
        // `Array`, since the prelude classes always arrive through an
        // interface rather than through the importing program's own
        // declarations (Proposal 0179 Stage 8).
        is_builtin: crate::types::class_env::ClassEnv::is_stdlib_module(module, interner),
        type_params: entry.type_params.iter().map(|tp| remap_identifier(*tp, remap)).collect(),
        superclasses: entry
            .superclasses
            .iter()
            .map(|constraint| remap_class_constraint(constraint, remap))
            .collect(),
        superclass_class_ids: entry
            .superclass_class_modules
            .iter()
            .zip(entry.superclasses.iter())
            .map(|(module, constraint)| {
                crate::types::class_id::ClassId::new(
                    crate::types::class_id::ModulePath::from_identifier(interner.intern(module)),
                    remap_identifier(constraint.class_name, remap),
                )
            })
            .collect(),
        methods,
        default_methods: entry
            .default_methods
            .iter()
            .map(|name| remap_identifier(*name, remap))
            .collect(),
        span: Span::default(),
    })
}

fn imported_instance_def_from_entry(
    entry: &crate::types::module_interface::PublicInstanceEntry,
    remap: &HashMap<Symbol, Symbol>,
    interner: &mut Interner,
    imported_classes: &HashMap<crate::types::class_id::ClassId, crate::types::class_env::ClassDef>,
) -> Option<crate::types::class_env::InstanceDef> {
    let class_module =
        crate::types::class_id::ModulePath::from_identifier(interner.intern(&entry.class_module));
    let class_name = interner.intern(&entry.class_name);
    let class_id = crate::types::class_id::ClassId::new(class_module, class_name);
    imported_classes.get(&class_id)?;
    let context: Vec<_> =
        entry.context.iter().map(|constraint| remap_class_constraint(constraint, remap)).collect();
    let context_class_ids = if entry.context_class_modules.len() == context.len() {
        entry
            .context_class_modules
            .iter()
            .zip(context.iter())
            .map(|(module, constraint)| {
                crate::types::class_id::ClassId::new(
                    crate::types::class_id::ModulePath::from_identifier(interner.intern(module)),
                    constraint.class_name,
                )
            })
            .collect()
    } else {
        context
            .iter()
            .filter_map(|constraint| {
                unique_imported_class_id(imported_classes, constraint.class_name)
            })
            .collect()
    };
    let remapped_type_args: Vec<_> =
        entry.type_args.iter().map(|ty| remap_type_expr(ty, remap)).collect();
    let head_modules: Vec<_> = entry
        .head_modules
        .iter()
        .map(|module| {
            if module.is_empty() {
                crate::types::class_id::ModulePath::EMPTY
            } else {
                crate::types::class_id::ModulePath::from_identifier(interner.intern(module))
            }
        })
        .collect();
    Some(crate::types::class_env::InstanceDef {
        origin: crate::types::class_env::InstanceOrigin::Declared,
        own_comparison: entry.own_comparison,
        class_name,
        associated_types: entry
            .associated_types
            .iter()
            .map(|equation| remap_associated_type_equation(equation, remap))
            .collect(),
        class_id,
        instance_module: crate::types::class_id::ModulePath::from_identifier(
            interner.intern(&entry.instance_module),
        ),
        is_public: true,
        type_key: crate::types::class_env::instance_type_key(
            &remapped_type_args,
            &head_modules,
            interner,
        ),
        head_modules,
        type_args: remapped_type_args,
        context,
        context_class_ids,
        method_names: entry
            .methods
            .iter()
            .map(|method| remap_identifier(method.name, remap))
            .collect(),
        method_effects: entry
            .methods
            .iter()
            .map(|method| {
                (
                    remap_identifier(method.name, remap),
                    method.effects.iter().map(|effect| remap_effect_expr(effect, remap)).collect(),
                )
            })
            .collect(),
        span: Span::default(),
    })
}

/// Resolve legacy interface metadata only when its short class name is
/// unambiguous. New interfaces carry the owning module explicitly; silently
/// selecting the first same-named class here would reintroduce declaration
/// order as a semantic identity rule for old artifacts.
fn unique_imported_class_id(
    imported_classes: &HashMap<crate::types::class_id::ClassId, crate::types::class_env::ClassDef>,
    name: Identifier,
) -> Option<crate::types::class_id::ClassId> {
    let mut matches = imported_classes
        .values()
        .filter(|class| class.name == name)
        .map(crate::types::class_env::ClassDef::class_id);
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn remap_public_instance_entry(
    entry: &crate::types::module_interface::PublicInstanceEntry,
    remap: &HashMap<Symbol, Symbol>,
) -> crate::types::module_interface::PublicInstanceEntry {
    crate::types::module_interface::PublicInstanceEntry {
        class_module: entry.class_module.clone(),
        class_name: entry.class_name.clone(),
        instance_module: entry.instance_module.clone(),
        head_type_repr: entry.head_type_repr.clone(),
        head_kinds: entry.head_kinds.clone(),
        own_comparison: entry.own_comparison,
        type_args: entry.type_args.iter().map(|ty| remap_type_expr(ty, remap)).collect(),
        context: entry
            .context
            .iter()
            .map(|constraint| remap_class_constraint(constraint, remap))
            .collect(),
        context_class_modules: entry.context_class_modules.clone(),
        head_modules: entry.head_modules.clone(),
        associated_types: entry
            .associated_types
            .iter()
            .map(|equation| remap_associated_type_equation(equation, remap))
            .collect(),
        methods: entry
            .methods
            .iter()
            .map(|method| crate::types::module_interface::PublicInstanceMethodEntry {
                name: remap_identifier(method.name, remap),
                effects: method
                    .effects
                    .iter()
                    .map(|effect| remap_effect_expr(effect, remap))
                    .collect(),
            })
            .collect(),
        pinned_row_placeholder: entry.pinned_row_placeholder.clone(),
    }
}

fn collect_implicit_type_params(ty: &TypeExpr, interner: &Interner, out: &mut HashSet<Identifier>) {
    match ty {
        TypeExpr::Named { name, args, .. } => {
            if interner.resolve(*name).chars().next().is_some_and(|ch| ch.is_ascii_lowercase()) {
                out.insert(*name);
            }
            for arg in args {
                collect_implicit_type_params(arg, interner, out);
            }
        }
        TypeExpr::Tuple { elements, .. } => {
            for element in elements {
                collect_implicit_type_params(element, interner, out);
            }
        }
        TypeExpr::Function { params, ret, .. } => {
            for param in params {
                collect_implicit_type_params(param, interner, out);
            }
            collect_implicit_type_params(ret, interner, out);
        }
    }
}

fn build_effect_op_scheme(interner: &Interner, ty: &TypeExpr) -> Scheme {
    let TypeExpr::Function { params, ret, effects, .. } = ty else {
        panic!("effect operation signature must be function-shaped");
    };
    let mut implicit_type_params = HashSet::new();
    collect_implicit_type_params(ty, interner, &mut implicit_type_params);
    let mut sorted_type_params = implicit_type_params.into_iter().collect::<Vec<_>>();
    sorted_type_params.sort_by_key(|sym| sym.as_u32());
    let type_params = sorted_type_params
        .into_iter()
        .enumerate()
        .map(|(idx, sym)| (sym, idx as TypeVarId))
        .collect::<HashMap<_, _>>();
    let mut row_var_env = HashMap::new();
    let mut next_var: TypeVarId = type_params.len() as TypeVarId;
    let param_tys: Vec<InferType> = params
        .iter()
        .map(|param| {
            TypeEnv::convert_type_expr_rec(
                param,
                &type_params,
                interner,
                &mut row_var_env,
                &mut next_var,
            )
            .expect("effect op param type should convert")
        })
        .collect();
    let ret_ty = TypeEnv::convert_type_expr_rec(
        ret,
        &type_params,
        interner,
        &mut row_var_env,
        &mut next_var,
    )
    .expect("effect op return type should convert");
    let effect_row = InferEffectRow::from_effect_exprs(effects, &mut row_var_env, &mut next_var)
        .expect("effect op effect row should convert");
    crate::types::scheme::generalize(
        &InferType::Fun(param_tys, Box::new(ret_ty), effect_row),
        &HashSet::new(),
    )
}

fn substitute_type_expr_for_instance(
    ty: &TypeExpr,
    subst: &HashMap<Identifier, TypeExpr>,
) -> TypeExpr {
    match ty {
        TypeExpr::Named { name, args, span } => {
            let substituted_args: Vec<TypeExpr> =
                args.iter().map(|arg| substitute_type_expr_for_instance(arg, subst)).collect();
            if let Some(replacement) = subst.get(name) {
                if let TypeExpr::Named { name: replacement_name, args: replacement_args, .. } =
                    replacement
                {
                    let mut merged_args = replacement_args.clone();
                    merged_args.extend(substituted_args);
                    TypeExpr::Named { name: *replacement_name, args: merged_args, span: *span }
                } else {
                    replacement.clone()
                }
            } else {
                TypeExpr::Named { name: *name, args: substituted_args, span: *span }
            }
        }
        TypeExpr::Tuple { elements, span } => TypeExpr::Tuple {
            elements: elements
                .iter()
                .map(|elem| substitute_type_expr_for_instance(elem, subst))
                .collect(),
            span: *span,
        },
        TypeExpr::Function { params, ret, effects, span } => TypeExpr::Function {
            params: params
                .iter()
                .map(|param| substitute_type_expr_for_instance(param, subst))
                .collect(),
            ret: Box::new(substitute_type_expr_for_instance(ret, subst)),
            effects: effects.clone(),
            span: *span,
        },
    }
}

fn type_expr_named_symbols(ty: &TypeExpr) -> HashSet<Identifier> {
    let mut symbols = HashSet::new();
    collect_type_expr_named_symbols(ty, &mut symbols);
    symbols
}

fn collect_type_expr_named_symbols(ty: &TypeExpr, symbols: &mut HashSet<Identifier>) {
    match ty {
        TypeExpr::Named { name, args, .. } => {
            symbols.insert(*name);
            for arg in args {
                collect_type_expr_named_symbols(arg, symbols);
            }
        }
        TypeExpr::Tuple { elements, .. } => {
            for elem in elements {
                collect_type_expr_named_symbols(elem, symbols);
            }
        }
        TypeExpr::Function { params, ret, effects, .. } => {
            for param in params {
                collect_type_expr_named_symbols(param, symbols);
            }
            collect_type_expr_named_symbols(ret, symbols);
            // The effect row is part of the type. A parameter used only there —
            // the `e` in `alias Handler<a, e> = (a) -> a with <Async | e>` — is
            // used, and skipping the row reported it as phantom.
            // See KI-092.
            for effect in effects {
                collect_effect_expr_named_symbols(effect, symbols);
            }
        }
    }
}

/// The names an effect row mentions: effect atoms and open row variables.
fn collect_effect_expr_named_symbols(effect: &EffectExpr, symbols: &mut HashSet<Identifier>) {
    match effect {
        EffectExpr::Named { name, .. } | EffectExpr::RowVar { name, .. } => {
            symbols.insert(*name);
        }
        EffectExpr::Add { left, right, .. } | EffectExpr::Subtract { left, right, .. } => {
            collect_effect_expr_named_symbols(left, symbols);
            collect_effect_expr_named_symbols(right, symbols);
        }
    }
}

fn specialize_type_expr_for_instance(
    ty: &TypeExpr,
    class_type_params: &[Identifier],
    instance_type_args: &[TypeExpr],
) -> TypeExpr {
    let subst: HashMap<Identifier, TypeExpr> =
        class_type_params.iter().copied().zip(instance_type_args.iter().cloned()).collect();
    substitute_type_expr_for_instance(ty, &subst)
}

/// The module whose *qualified* name an imported instance's generated methods
/// are defined under, when there is one.
///
/// `inject_generated_dispatch_functions` keeps generated `__tc_*` methods in
/// the module that owns the instance, so every module-scoped instance exports
/// its method under a qualified name (for example,
/// `Flow.Json.__tc_Encode_Int_encode`). An importer must ask the linker for
/// that qualified symbol while retaining the bare name locally for the VM
/// alias (see KI-051).
///
/// Returns `None` for a built-in or legacy top-level instance (empty module
/// path).
fn qualifying_instance_module(
    instance_def: &crate::types::class_env::InstanceDef,
    interner: &Interner,
) -> Option<Symbol> {
    let module = instance_def.instance_module.as_identifier()?;
    interner.try_resolve(module).filter(|name| !name.is_empty())?;
    Some(module)
}

/// A `data` declaration, borrowed from the program that makes it.
struct DataDeclaration<'a> {
    name: Symbol,
    is_public: bool,
    variants: &'a [crate::syntax::data_variant::DataVariant],
}

impl DataDeclaration<'_> {
    /// The type's name and its constructors', each once: a type often shares
    /// its name with its only constructor.
    fn type_and_constructor_names(&self) -> HashSet<Symbol> {
        std::iter::once(self.name).chain(self.variants.iter().map(|v| v.name)).collect()
    }
}

/// Every `data` declaration in `statements`, inside modules too.
fn data_declarations(statements: &[Statement]) -> Vec<DataDeclaration<'_>> {
    let mut found = Vec::new();
    for statement in statements {
        match statement {
            Statement::Data { name, is_public, variants, .. } => {
                found.push(DataDeclaration { name: *name, is_public: *is_public, variants });
            }
            Statement::Module { body, .. } => found.extend(data_declarations(&body.statements)),
            _ => {}
        }
    }
    found
}

fn preload_imported_instance_schemes(
    symbol_table: &mut SymbolTable,
    preloaded_imported_globals: &mut HashSet<Symbol>,
    out: &mut HashMap<Symbol, Scheme>,
    native_symbols: &mut HashMap<Symbol, String>,
    instance_def: &crate::types::class_env::InstanceDef,
    class_def: &crate::types::class_env::ClassDef,
    interner: &mut Interner,
) {
    let type_key = instance_def.type_key.clone();
    let module_qualifier = instance_def
        .instance_module
        .as_identifier()
        .map(|sym| interner.resolve(sym).replace('.', "_"))
        .filter(|module| !module.is_empty())
        .unwrap_or_else(|| "module".to_string());
    let method_effects: HashMap<Identifier, Vec<EffectExpr>> =
        instance_def.method_effects.iter().cloned().collect();

    for method in &class_def.methods {
        let method_str = interner.resolve(method.name).to_string();
        let mangled = crate::types::class_env::mangled_method_name(
            instance_def.class_id,
            &type_key,
            &method_str,
            interner,
        );
        let mangled_sym = interner.intern(&mangled);
        if !symbol_table.exists_in_current_scope(mangled_sym) {
            symbol_table.define(mangled_sym, Span::default());
        }

        // A module body defines its generated instance methods under the
        // module-qualified name (`Flow.Json.__tc_Encode_Int_encode`), while
        // typed dispatch refers to the canonical bare name. Import the
        // qualified symbol — the one the defining module actually exports —
        // and leave the bare name a local definition for
        // `emit_instance_method_aliases` to fill at load time. Marking the
        // bare name imported instead asks the linker for a global that no
        // module defines (see KI-051).
        match qualifying_instance_module(instance_def, interner) {
            Some(module) => {
                let qualified = interner.intern_join(module, mangled_sym);
                if !symbol_table.exists_in_current_scope(qualified) {
                    symbol_table.define(qualified, Span::default());
                }
                preloaded_imported_globals.insert(qualified);
            }
            None => {
                preloaded_imported_globals.insert(mangled_sym);
            }
        }
        let native_mangled = mangled
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' { ch } else { '_' })
            .collect::<String>();
        native_symbols.insert(mangled_sym, format!("flux_{module_qualifier}_{native_mangled}"));
        let specialized_param_types = method
            .param_types
            .iter()
            .map(|ty| {
                specialize_type_expr_for_instance(
                    ty,
                    &class_def.type_params,
                    &instance_def.type_args,
                )
            })
            .collect::<Vec<_>>();
        let specialized_return_type = specialize_type_expr_for_instance(
            &method.return_type,
            &class_def.type_params,
            &instance_def.type_args,
        );
        let effects = method_effects
            .get(&method.name)
            .cloned()
            .filter(|effects| !effects.is_empty())
            .unwrap_or_else(|| method.effects.clone());
        let specialized_infer_type = crate::types::class_env::method_infer_type(
            &[],
            &method.type_params,
            &specialized_param_types,
            &specialized_return_type,
            &effects,
            interner,
        );
        let specialized_method = crate::types::class_env::MethodSig {
            name: method.name,
            type_params: method.type_params.clone(),
            param_names: method.param_names.clone(),
            param_types: specialized_param_types,
            return_type: specialized_return_type,
            arity: method.arity,
            infer_type: specialized_infer_type,
            effects,
        };
        out.insert(
            mangled_sym,
            crate::types::class_env::ClassDef {
                type_params: vec![],
                methods: vec![],
                default_methods: vec![],
                ..class_def.clone()
            }
            .method_scheme(&specialized_method, interner),
        );
    }
}

/// Declare the functions an imported class's defaults compile to, as
/// [`preload_imported_instance_schemes`] does an instance's methods: an
/// instance here that leaves a method out calls the default.
fn preload_imported_default_methods(
    symbol_table: &mut SymbolTable,
    preloaded_imported_globals: &mut HashSet<Symbol>,
    out: &mut HashMap<Symbol, Scheme>,
    native_symbols: &mut HashMap<Symbol, String>,
    class_def: &crate::types::class_env::ClassDef,
    interner: &mut Interner,
) {
    let Some(module) = class_def.module.as_identifier() else {
        return;
    };
    for method in class_def.methods.iter().filter(|m| class_def.default_methods.contains(&m.name)) {
        let name = crate::types::class_env::default_method_name(
            class_def.class_id(),
            interner.resolve(method.name),
            interner,
        );
        let native_module = interner.resolve(module).replace('.', "_");
        let bare = interner.intern(&name);
        let qualified = interner.intern_join(module, bare);
        for symbol in [bare, qualified] {
            if !symbol_table.exists_in_current_scope(symbol) {
                symbol_table.define(symbol, Span::default());
            }
        }
        preloaded_imported_globals.insert(qualified);
        native_symbols.insert(bare, format!("flux_{native_module}_{name}"));
        out.insert(bare, class_def.default_method_scheme(method, interner));
    }
}

fn merge_imported_public_instances(
    env: &mut crate::types::class_env::ClassEnv,
    imported_instances: &[crate::types::class_env::InstanceDef],
    diagnostics: &mut Vec<Diagnostic>,
    interner: &Interner,
) {
    for imported in imported_instances {
        let duplicate = env.instances.iter().find(|existing| {
            existing.class_id == imported.class_id
                && existing.has_same_head(&imported.type_args, &imported.head_modules)
        });
        if let Some(existing) = duplicate {
            let display_class = interner.resolve(imported.class_name);
            let display_type: Vec<String> =
                imported.type_args.iter().map(|t| t.display_with(interner)).collect();
            let existing_module = existing
                .instance_module
                .as_identifier()
                .map(|id| interner.resolve(id).to_string())
                .unwrap_or_else(|| "<prelude>".to_string());
            let imported_module = imported
                .instance_module
                .as_identifier()
                .map(|id| interner.resolve(id).to_string())
                .unwrap_or_else(|| "<prelude>".to_string());
            diagnostics.push(
                diagnostic_for(&crate::diagnostics::compiler_errors::DUPLICATE_INSTANCE)
                    .with_span(imported.span)
                    .with_message(format!(
                        "Duplicate instance for `{display_class}<{}>`.",
                        display_type.join(", ")
                    ))
                    .with_hint_text(format!(
                        "Another instance of `{display_class}<{}>` already lives in module \
                         `{existing_module}`; imported public instance came from `{imported_module}`.",
                        display_type.join(", ")
                    )),
            );
            continue;
        }
        env.instances.push(imported.clone());
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_pending_imported_public_instances(
    imported_public_classes: &HashMap<
        crate::types::class_id::ClassId,
        crate::types::class_env::ClassDef,
    >,
    pending_entries: &mut Vec<crate::types::module_interface::PublicInstanceEntry>,
    imported_public_instances: &mut Vec<crate::types::class_env::InstanceDef>,
    imported_instance_method_schemes: &mut HashMap<Symbol, Scheme>,
    imported_instance_method_native_symbols: &mut HashMap<Symbol, String>,
    symbol_table: &mut SymbolTable,
    preloaded_imported_globals: &mut HashSet<Symbol>,
    interner: &mut Interner,
) {
    let mut still_pending = Vec::new();
    for entry in pending_entries.drain(..) {
        if let Some(instance_def) = imported_instance_def_from_entry(
            &entry,
            &HashMap::new(),
            interner,
            imported_public_classes,
        ) {
            if let Some(class_def) = imported_public_classes.get(&instance_def.class_id) {
                preload_imported_instance_schemes(
                    symbol_table,
                    preloaded_imported_globals,
                    imported_instance_method_schemes,
                    imported_instance_method_native_symbols,
                    &instance_def,
                    class_def,
                    interner,
                );
            }
            imported_public_instances.push(instance_def);
        } else {
            still_pending.push(entry);
        }
    }
    *pending_entries = still_pending;
}

#[derive(Default)]
struct AetherDebugDetails {
    call_sites: Vec<String>,
    guarded_borrowed_call_sites: Vec<String>,
    dups: Vec<String>,
    drops: Vec<String>,
    reuses: Vec<String>,
}

fn collect_aether_debug_details(
    expr: &crate::aether::AetherExpr,
    interner: &Interner,
) -> AetherDebugDetails {
    fn walk(
        expr: &crate::aether::AetherExpr,
        interner: &Interner,
        details: &mut AetherDebugDetails,
    ) {
        use crate::aether::AetherExpr;

        match expr {
            AetherExpr::Var { .. } | AetherExpr::Lit(_, _) => {}
            AetherExpr::Lam { body, .. } | AetherExpr::Return { value: body, .. } => {
                walk(body, interner, details);
            }
            AetherExpr::App { func, args, .. } => {
                walk(func, interner, details);
                for arg in args {
                    walk(arg, interner, details);
                }
            }
            AetherExpr::AetherCall {
                func, args, arg_modes, guarded_borrowed_args, span, ..
            } => {
                let callee = crate::aether::display::single_line_expr(func, interner);
                details.call_sites.push(format!(
                    "line {}: {} [{}]",
                    span.start.line,
                    callee,
                    arg_modes.iter().map(format_borrow_mode).collect::<Vec<_>>().join(", ")
                ));
                let guarded = guarded_borrowed_args
                    .iter()
                    .enumerate()
                    .filter_map(|(index, guarded)| guarded.then_some(index))
                    .collect::<Vec<_>>();
                if !guarded.is_empty() {
                    details
                        .guarded_borrowed_call_sites
                        .push(format!("line {}: {} args {:?}", span.start.line, callee, guarded));
                }
                walk(func, interner, details);
                for arg in args {
                    walk(arg, interner, details);
                }
            }
            AetherExpr::Let { rhs, body, .. } | AetherExpr::LetRec { rhs, body, .. } => {
                walk(rhs, interner, details);
                walk(body, interner, details);
            }
            AetherExpr::LetRecGroup { bindings, body, .. } => {
                for (_, rhs) in bindings {
                    walk(rhs, interner, details);
                }
                walk(body, interner, details);
            }
            AetherExpr::Case { scrutinee, alts, .. } => {
                walk(scrutinee, interner, details);
                for alt in alts {
                    if let Some(guard) = &alt.guard {
                        walk(guard, interner, details);
                    }
                    walk(&alt.rhs, interner, details);
                }
            }
            AetherExpr::Con { fields, .. } | AetherExpr::PrimOp { args: fields, .. } => {
                for field in fields {
                    walk(field, interner, details);
                }
            }
            AetherExpr::MemberAccess { object, .. } | AetherExpr::TupleField { object, .. } => {
                walk(object, interner, details);
            }
            AetherExpr::Perform { args, .. } => {
                for arg in args {
                    walk(arg, interner, details);
                }
            }
            AetherExpr::Handle { body, parameter, handlers, .. } => {
                if let Some(parameter) = parameter {
                    walk(parameter, interner, details);
                }
                walk(body, interner, details);
                for handler in handlers {
                    walk(&handler.body, interner, details);
                }
            }
            AetherExpr::Dup { var, body, span } => {
                details.dups.push(format!(
                    "line {}: dup {}",
                    span.start.line,
                    crate::aether::display::format_var_ref(var, interner)
                ));
                walk(body, interner, details);
            }
            AetherExpr::Drop { var, body, span } => {
                details.drops.push(format!(
                    "line {}: drop {}",
                    span.start.line,
                    crate::aether::display::format_var_ref(var, interner)
                ));
                walk(body, interner, details);
            }
            AetherExpr::FreeShell { var, body, span } => {
                details.drops.push(format!(
                    "line {}: free_shell {}",
                    span.start.line,
                    crate::aether::display::format_var_ref(var, interner)
                ));
                walk(body, interner, details);
            }
            AetherExpr::Reuse { token, tag, fields, field_mask, span } => {
                details.reuses.push(format!(
                    "line {}: reuse {} as {}{}",
                    span.start.line,
                    crate::aether::display::format_var_ref(token, interner),
                    crate::aether::display::tag_label(tag, interner),
                    field_mask.map(|mask| format!(" mask=0x{mask:x}")).unwrap_or_default()
                ));
                for field in fields {
                    walk(field, interner, details);
                }
            }
            AetherExpr::DropSpecialized { scrutinee, unique_body, shared_body, span } => {
                details.reuses.push(format!(
                    "line {}: drop-specialized {}",
                    span.start.line,
                    crate::aether::display::format_var_ref(scrutinee, interner)
                ));
                walk(unique_body, interner, details);
                walk(shared_body, interner, details);
            }
        }
    }

    let mut details = AetherDebugDetails::default();
    walk(expr, interner, &mut details);
    details
}

fn render_debug_lines(label: &str, lines: &[String]) -> String {
    let mut out = String::new();
    if lines.is_empty() {
        out.push_str(&format!("  {}: none\n", label));
    } else {
        out.push_str(&format!("  {}:\n", label));
        for line in lines {
            out.push_str(&format!("    - {}\n", line));
        }
    }
    out
}

fn format_borrow_mode(mode: &crate::aether::borrow_infer::BorrowMode) -> &'static str {
    match mode {
        crate::aether::borrow_infer::BorrowMode::Owned => "Owned",
        crate::aether::borrow_infer::BorrowMode::Borrowed => "Borrowed",
    }
}

fn format_borrow_signature(
    signature: Option<&crate::aether::borrow_infer::BorrowSignature>,
) -> String {
    match signature {
        Some(signature) => format!(
            "[{}] ({})",
            signature.params.iter().map(format_borrow_mode).collect::<Vec<_>>().join(", "),
            match signature.provenance {
                crate::aether::borrow_infer::BorrowProvenance::Inferred => "Inferred",
                crate::aether::borrow_infer::BorrowProvenance::BaseRuntime => "BaseRuntime",
                crate::aether::borrow_infer::BorrowProvenance::Imported => "Imported",
                crate::aether::borrow_infer::BorrowProvenance::Unknown => "Unknown",
            }
        ),
        None => "<none>".to_string(),
    }
}

#[derive(Debug, Clone)]
struct FunctionEffectSeed {
    key: ContractKey,
    module_name: Option<Symbol>,
    type_params: Vec<Symbol>,
    parameter_types: Vec<Option<TypeExpr>>,
    return_type: Option<TypeExpr>,
    declared_effects: HashSet<Symbol>,
    body: Block,
    span: Span,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct MainValidationState {
    pub(super) has_main: bool,
    pub(super) is_unique_main: bool,
    pub(super) is_valid_signature: bool,
}

/// Flow library modules whose public members are auto-exposed (no explicit
/// `import ... exposing` required). Mirrors the set injected by the driver's
/// `inject_flow_prelude`. Notably excludes `Flow.Array` and `Flow.Map`, which
/// must be imported explicitly. Explicit user imports always take priority
/// over this prelude when resolving unqualified names.
pub(super) const FLOW_PRELUDE_MODULE_NAMES: &[&str] = &[
    "Flow.Eq",
    "Flow.Ord",
    "Flow.Num",
    "Flow.Show",
    "Flow.Option",
    "Flow.List",
    "Flow.String",
    "Flow.Semigroup",
    "Flow.Numeric",
    "Flow.Primops",
    "Flow.IO",
    "Flow.Assert",
];

/// Compile-time handler scope entry for static handler resolution.
///
/// Tracks an active `handle` block's effect, operations, and whether it's
/// tail-resumptive, enabling `OpPerformDirectIndexed` emission.
#[derive(Clone)]
pub(super) struct HandlerScope {
    pub effect: Symbol,
    pub is_direct: bool,
    pub ops: Vec<Symbol>,
    /// Named symbols holding the arm closures for evidence-passing. Each
    /// `evidence_symbols[i]` is the interned `__ev_<Effect>_<Op>` symbol
    /// bound to a local in the enclosing scope. Performs resolve through
    /// the symbol table so nested closures capture the evidence binding via
    /// the normal free-variable promotion path (`SymbolTable::resolve`
    /// → `SymbolScope::Free`). `None` when evidence-passing is not applicable
    /// (non-TR handler).
    pub evidence_symbols: Option<Vec<Symbol>>,
}

/// Public and private member schemes, keyed by `(module, member)`.
type LoweringMemberSchemes = (HashMap<(Symbol, Symbol), Scheme>, HashMap<(Symbol, Symbol), Scheme>);

/// The Core a compile leaves for [`Compiler::core_for_interface`]. Shared,
/// because the REPL clones the compiler for every line.
#[derive(Clone)]
pub(super) enum KeptCore {
    /// As the Core passes left it.
    // The VM's own Aether won't do: it is planned without what imported
    // functions borrow, so its signatures are not those a native importer needs.
    Simplified(Rc<crate::core::CoreProgram>),
    /// With the borrow signatures a native build planned with.
    #[cfg(feature = "llvm")]
    WithSignatures(Rc<crate::core::CoreProgram>),
}

#[derive(Clone)]
pub struct Compiler {
    constants: Vec<Value>,
    pub symbol_table: SymbolTable,
    pub(super) scopes: Vec<CompilationScope>,
    pub(super) scope_index: usize,
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
    pub(super) file_path: String,
    pub(super) current_module_kind: ModuleKind,
    imported_files: HashSet<String>,
    pub(super) file_scope_symbols: HashSet<Symbol>,
    pub(super) imported_modules: HashSet<Symbol>,
    /// Every function this compilation unit defines itself, at top level or in
    /// a `module` block.
    ///
    /// A unit's own definition shadows an import of the same name, so this is
    /// what stops an imported contract being applied to it — see
    /// `lookup_unqualified_runtime_contract` and
    /// KI-091.
    pub(super) unit_function_names: HashSet<Symbol>,
    pub(super) import_aliases: HashMap<Symbol, Symbol>,
    pub(super) imported_module_exclusions: HashMap<Symbol, HashSet<Symbol>>,
    /// Maps unqualified member name → qualified "Module.member" symbol
    /// for `import Module exposing (member)` or `exposing (..)`.
    pub(super) exposed_bindings: HashMap<Symbol, Symbol>,
    pub(super) current_module_prefix: Option<Symbol>,
    pub(super) current_span: Option<Span>,
    // Module Constants - stores compile-time evaluated module constants
    pub(super) module_constants: HashMap<Symbol, Value>,
    pub interner: Interner,
    // Tail call optimization - tracks if we are compiling in tail position.
    pub(super) in_tail_position: bool,
    // Function parameter counts for active function scopes innermost last.
    pub(super) function_param_counts: Vec<usize>,
    // The function currently being compiled, used by AST fallback dispatch to
    // associate repeated contextual class binders with their inferred types.
    pub(super) current_function_name: Option<Symbol>,
    // Declared ambient effects for active function scopes innermost last.
    pub(super) function_effects: Vec<Vec<Symbol>>,
    // Annotated function-typed parameter effect rows for active function scopes.
    pub(super) function_param_effect_rows: Vec<HashMap<Symbol, effect_rows::EffectRow>>,
    // Effects currently handled by enclosing `handle ...` scopes.
    pub(super) handled_effects: Vec<Symbol>,
    // The effect of each handler clause being compiled, with the length of
    // `handled_effects` where the clause starts (KI-233).
    pub(super) clause_effects: Vec<(Symbol, usize)>,
    // Compile-time handler scope stack for static handler resolution.
    // Tracks active handle blocks and their operations for OpPerformDirectIndexed.
    pub(super) handler_scopes: Vec<HandlerScope>,
    // Numbers each direct handle's evidence locals (KI-249).
    pub(super) next_evidence_id: usize,
    // For each active function scope track local indexes captured by nested closures.
    pub(super) captured_local_indices: Vec<HashSet<usize>>,
    // Program-level free-variable analysis result for the latest compile pass.
    pub free_vars: HashSet<Symbol>,
    // Program-level tail-position analysis result for the latest optimized compile pass.
    pub tail_calls: Vec<TailCall>,
    analyze_enabled: bool,
    // Conservative per-block local-use counts used to emit consume-style local reads.
    pub(super) consumable_local_use_counts: Vec<HashMap<Symbol, usize>>,
    // For each function body being compiled from the AST, the reads that hand
    // a local on for the last time (`last_use`).
    last_uses: Vec<HashSet<ExprId>>,
    pub module_contracts: ModuleContractTable,
    pub module_function_visibility: HashMap<(Symbol, Symbol), bool>,
    pub module_member_is_value: HashMap<(Symbol, Symbol), bool>,
    /// Imported functions whose calls native code replaces with a primitive.
    pub(super) module_inline_reads: HashMap<(Symbol, Symbol), crate::core::CorePrimOp>,
    pub(super) module_adt_constructors: HashMap<(Symbol, Symbol), Symbol>,
    /// Visibility of ADT type declarations within each module, keyed by
    /// `(module_name, adt_type_name)`. Mirrors `module_function_visibility`
    /// so `import M exposing (..)` can pull public ADT type names (and their
    /// constructors) into scope alongside functions.
    pub(super) module_adt_visibility: HashMap<(Symbol, Symbol), bool>,
    /// The private types of the other modules, for inference to name.
    pub(super) private_types: crate::ast::type_infer::PrivateTypes,
    /// How many trailing Float fields each constructor's native cell stores
    /// raw (proposal 0210 S2). It has every constructor of the build, which is
    /// also how native lowering knows a constructor's name.
    pub(super) native_constructor_raw: HashMap<Symbol, u8>,
    /// Whether a native match may tell each constructor of the build by the
    /// low byte of its tag (`lir::tags::record_byte_tags`).
    pub(super) native_byte_tags: HashMap<Symbol, bool>,
    pub(super) preloaded_ctor_field_names: HashMap<Symbol, Vec<Symbol>>,
    /// Constructor type metadata from imported interfaces, keyed by
    /// constructor name. Seeds HM inference so imported constructor
    /// applications infer as their ADT rather than a fresh type variable.
    pub(super) preloaded_ctor_types:
        HashMap<Symbol, crate::types::module_interface::PublicCtorTypeEntry>,
    pub(super) preloaded_adt_variants: HashMap<Symbol, Vec<Symbol>>,
    pub(super) adt_contract_specs: HashMap<Symbol, AdtContractSpec>,
    pub(crate) preloaded_imported_globals: HashSet<Symbol>,
    pub(super) static_type_scopes: Vec<HashMap<Symbol, RuntimeType>>,
    pub(super) effect_alias_scopes: Vec<HashMap<Symbol, Symbol>>,
    pub(super) adt_registry: AdtRegistry,
    pub(super) preloaded_adt_registry: AdtRegistry,
    pub(super) field_registry: FieldRegistry,
    pub(super) effect_ops_registry: HashMap<Symbol, HashSet<Symbol>>,
    pub(super) effect_op_signatures: HashMap<(Symbol, Symbol), Scheme>,
    /// Effect-row aliases declared via `alias Name = <E1 | E2 | ...>`
    /// (Proposal 0161 B1). Populated during statement collection and
    /// consumed by the pre-inference alias-expansion pass.
    pub(super) effect_row_aliases: HashMap<Symbol, crate::syntax::effect_expr::EffectExpr>,
    /// Transparent type aliases declared via `alias Name<a> = TypeExpr`.
    /// Populated during collection and expanded before HM inference.
    pub(super) transparent_type_aliases: HashMap<Symbol, TypeAliasDecl>,
    preloaded_effect_ops_registry: HashMap<Symbol, HashSet<Symbol>>,
    preloaded_effect_op_signatures: HashMap<(Symbol, Symbol), Scheme>,
    /// Effect names that have at least one user-written `effect E { ... }`
    /// declaration anywhere in the compilation set (this module or one of its
    /// transitive dependencies). When a name in this set collides with one of
    /// the builtin fine-grained effects (`Console`, `FileSystem`, ...),
    /// `seed_builtin_effect_operations` skips that builtin so the user's
    /// declaration is the sole source of truth for the effect's op set.
    user_declared_effect_names: HashSet<Symbol>,
    /// HM-inferred type environment, populated before PASS 2 by `infer_program`.
    pub(super) type_env: TypeEnv,
    pub(super) hm_expr_types: HashMap<ExprId, InferType>,
    /// What inference recorded beside expression types, for lowering
    /// (proposal 0213).
    pub(super) type_records: crate::ast::type_infer::TypeRecords,
    /// The solver's answer for every predicate a call site raised, keyed by
    /// that site (proposal 0186 stage 5). Populated by the whole-program solve;
    /// consumed where a dictionary argument has to be produced, so that
    /// deciding which instance a call uses happens once rather than at six
    /// independent sites.
    pub(super) evidence_map: crate::types::evidence::EvidenceMap,
    /// The function of the call being compiled, which isn't used as a value.
    pub(super) compiling_callee: Option<ExprId>,
    /// The names of each nested function's dictionary parameters, by its id in
    /// the file being compiled.
    pub(super) nested_dictionaries: HashMap<ExprId, Vec<Symbol>>,
    pub(super) contextual_function_contracts: HashMap<ExprId, FunctionContract>,
    /// The current unit's private module members' schemes, by (module,
    /// member). Never exported: a private member is in no interface.
    pub(super) private_member_schemes: HashMap<(Symbol, Symbol), Scheme>,
    /// Accumulated HM-inferred type schemes for public module members.
    ///
    /// Persists across `set_file_path()` calls so that downstream modules
    /// can use type schemes from previously-compiled modules. Keyed by
    /// `(module_name, member_name)`.
    pub(super) cached_member_schemes: HashMap<(Symbol, Symbol), Scheme>,
    /// @KI-217: Core lowering types a module function by the member schemes
    /// of the inference whose types the program carries, never by the bare
    /// name. A unit's own inference leaves them in `cached_member_schemes`
    /// and `private_member_schemes`, so this is `None` and nothing is copied.
    /// Lowering a program prepared by another inference sets it to that
    /// inference's (public, private) maps, kept apart because other passes
    /// read the maps above.
    pub(super) lowering_member_schemes_override: Option<LoweringMemberSchemes>,
    pub(super) cached_member_borrow_signatures: HashMap<(Symbol, Symbol), BorrowSignature>,
    pub(super) cached_member_runtime_contracts: HashMap<(Symbol, Symbol), FunctionContract>,
    /// True when HM type inference produced diagnostics. Used to block CFG path
    /// for functions in files with type errors (the Core IR may be degenerate).
    pub(super) has_hm_diagnostics: bool,
    /// The calls inference refused for their argument count (E056).
    pub(super) miscounted_calls: HashSet<Span>,
    /// A unit's IR lowering error, held back until codegen has reported what
    /// the unit's own errors are. Lowering from evidence fails on a site an
    /// error left without an answer; that error is the one to report.
    pub(super) deferred_lowering_error: Option<Diagnostic>,
    /// The Core of the unit just compiled, until its interface is built.
    pub(super) kept_core: Option<KeptCore>,
    pub(super) ir_function_symbols: HashMap<FunctionId, Symbol>,
    pub(super) inferred_function_effects: HashMap<ContractKey, HashSet<Symbol>>,
    strict_mode: bool,
    /// How much debug information to build (proposal 0188, `-g`).
    debug_level: crate::debuginfo::DebugLevel,
    /// Each top-level function's name and its consuming clone's. Lowering to Aether
    /// can't intern, and which functions get a clone is only known once it has run
    /// (0200 C1).
    pub owned_clone_names: HashMap<Identifier, Identifier>,
    /// Whether plans give functions raw Int workers (proposal 0209). Only a
    /// native plan does: the VM's unboxes are copies.
    raw_int_workers: bool,
    /// The imported functions a raw worker may call, for a module compiled by
    /// itself. Empty for a merged program, which has no imports left.
    native_pure_imports: crate::aether::workers::PureImports,
    /// One entry per module this compiler lowered while `debug_level` was
    /// enabled, in lowering order.
    debug_infos: Vec<crate::debuginfo::ProgramDebugInfo>,
    /// The debugger tables of the scope `leave_scope` last closed, for the
    /// function being finished to take (`-g` only).
    left_debug_tables: Option<debug_sites::DebugTables>,
    /// The program's `|>` calls and the stage sites waiting for their call
    /// instruction (`-g` only).
    pipe_sites: debug_sites::PipeSites,
    strict_require_main: bool,
    /// When true, run two-phase inference with type-informed optimization
    /// between Phase 1 and Phase 2 (proposal 0077).
    type_optimize: bool,
    /// The copies Core made of this unit's functions, and where each is
    /// compiled (proposal 0212).
    planned_copies: Vec<spec_copies::PlannedCopy>,
    /// The copies the CFG compiler couldn't compile. Their callers fall back
    /// to the AST compiler, which calls the function they were copied from.
    uncompiled_copies: HashSet<Symbol>,
    /// The copies of overloaded functions, by the function and the dictionaries
    /// each is for.
    dictionary_copies: HashMap<(Symbol, String), Symbol>,
    /// The dictionaries of built-in types, which a key in `dictionary_copies`
    /// writes by name only.
    builtin_dictionaries: crate::core::operators::BuiltinDictionaries,
    /// When true, emit OpEnterCC at function entry for profiling.
    profiling: bool,
    /// Cost centre metadata accumulated during compilation.
    pub cost_centre_infos: Vec<crate::bytecode::debug_info::CostCentreInfo>,
    /// Type class environment — populated during collection phase.
    pub(super) class_env: crate::types::class_env::ClassEnv,
    /// Imported `public class` entries reconstructed from preloaded module interfaces.
    imported_public_classes:
        HashMap<crate::types::class_id::ClassId, crate::types::class_env::ClassDef>,
    /// Imported `public instance` entries reconstructed from preloaded module interfaces.
    imported_public_instances: Vec<crate::types::class_env::InstanceDef>,
    /// The public classes and instances of the modules this one reaches only
    /// through its imports.
    reached_classes: Vec<crate::types::class_env::ClassDef>,
    reached_instances: Vec<crate::types::class_env::InstanceDef>,
    /// Imported `public instance` entries waiting for their class interface to load.
    pending_imported_public_instance_entries:
        Vec<crate::types::module_interface::PublicInstanceEntry>,
    /// Imported monomorphic `__tc_*` schemes rebuilt from public instance metadata.
    imported_instance_method_schemes: HashMap<Symbol, Scheme>,
    imported_instance_method_native_symbols: HashMap<Symbol, String>,
    /// Borrow signatures of imported `__tc_*` methods, keyed by mangled name.
    imported_instance_method_borrow_signatures: HashMap<Symbol, BorrowSignature>,
    /// `ExprId`s of `Perform` nodes that were synthesized from direct user
    /// calls via the 0165 routing pass. Used by E400 / other effect
    /// diagnostics to render the user's call shape instead of the lowered
    /// `perform` shape.
    pub(super) routed_call_perform_ids: HashSet<ExprId>,
    /// REPL-only (proposal 0176). When set, each compiled line's top-level
    /// binding schemes are accumulated into `repl_session_schemes` so a later
    /// line's HM inference can resolve the *types* of earlier session globals.
    /// Name resolution already works through the persistent symbol table; this
    /// closes the gap for inference, which otherwise sees a bare reference to a
    /// session global (not present in the line's own source) as an unbound `_`.
    /// Names of the polymorphic class-method dispatch stubs this compiler has
    /// generated, across every module it has compiled.
    ///
    /// A stub is a per-compilation-unit artifact: each module that has a class
    /// in scope generates one for each of its methods, under the bare method
    /// name. One `Compiler` compiles every module of a program, so a stub
    /// generated while compiling `Flow.Num` is still defined when a later
    /// module declares `fn add` — and that declaration is not a redeclaration
    /// of anything the user wrote.
    pub(super) generated_dispatch_stub_names: HashSet<Symbol>,
    /// The names this unit binds to a *user-written* function.
    ///
    /// Excludes what dispatch generation synthesises — instance bodies and the
    /// per-method stub carry `Span::default()`, a parsed declaration does not.
    /// The mirror of `LowerCtx::user_function_names`; the two must agree or the
    /// VM and the Core-driven backends dispatch a bare call differently.
    /// See KI-085.
    pub(super) user_function_names: HashSet<Symbol>,
    repl_mode: bool,
    /// Accumulated top-level binding schemes from previously-compiled REPL
    /// lines, merged into `build_infer_config`'s base schemes. Empty (and inert)
    /// outside the REPL.
    repl_session_schemes: HashMap<Symbol, Scheme>,
    /// `data` declarations committed by earlier REPL lines, replayed into HM
    /// inference and the named-field desugar so a later line can construct,
    /// access, or spread a record type declared earlier (proposal 0176). A
    /// passive store: the REPL engine appends to it after each successful line
    /// via [`Compiler::accumulate_repl_session_data`]; it rides the engine's
    /// per-line compiler clone, so a failed line rolls it back. Empty (and
    /// inert) outside the REPL.
    repl_session_adt_data: Vec<Statement>,
    #[cfg(test)]
    pub(super) hm_infer_runs: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct ModuleCacheSnapshot {
    constants_len: usize,
    instructions_len: usize,
    global_definitions_len: usize,
}

/// What `Compiler::program_metrics` counts for `--metrics`.
#[derive(Debug, Default)]
pub struct ProgramMetrics {
    pub aether: crate::aether::AetherStats,
    /// Core nodes after optimization, counted as the optimizer's size
    /// guards count them.
    pub core_size: usize,
    /// Binders with no recorded type in the Core Aether is given.
    pub core_untyped_binders: usize,
    /// Comparisons the typed lint let pass because it doesn't know a type
    /// (proposal 0213, task 2.5).
    pub core_unsolved_types: usize,
}

struct FinalInferenceResult<'a> {
    effective_program: Cow<'a, Program>,
    hm_final: InferProgramResult,
}

#[derive(Clone, Copy)]
enum LoweringPreparationMode {
    Fresh,
    WithPreloaded,
}

#[cfg(test)]
mod cfg_types_tests;
#[cfg(test)]
mod compiler_test;
#[cfg(test)]
mod spec_copies_tests;

/// The instruction that makes a closure of the function in constant `idx`,
/// with `num_free` captures: the shortest whose operands hold both.
fn closure_op(idx: usize, num_free: usize) -> OpCode {
    if num_free > MAX_SHORT_LOCAL {
        OpCode::OpClosureWide
    } else if u16::try_from(idx).is_ok() {
        OpCode::OpClosure
    } else {
        OpCode::OpClosureLong
    }
}

/// The instruction that makes a tuple of `count` values.
fn tuple_op(count: usize) -> OpCode {
    if u16::try_from(count).is_ok() { OpCode::OpTuple } else { OpCode::OpTupleLong }
}

impl Compiler {
    /// The solver's evidence for every predicate a call site raised.
    ///
    /// Empty until the whole-program solve has run, which `compile` does.
    pub fn evidence_map(&self) -> &crate::types::evidence::EvidenceMap {
        &self.evidence_map
    }

    pub(super) fn injected_dictionary_count(&self, function: &Expression) -> usize {
        let scheme = match function {
            Expression::Identifier { name, .. } => self.type_env.lookup(*name),
            Expression::MemberAccess { object, member, .. } => self
                .resolve_module_name_from_expr(object)
                .and_then(|module_name| self.cached_member_schemes.get(&(module_name, *member))),
            _ => None,
        };

        scheme
            .into_iter()
            .flat_map(|scheme| scheme.constraints.iter())
            .filter(|constraint| self.class_env.constraint_needs_dictionary(constraint))
            .count()
    }

    fn is_flow_library_file(&self) -> bool {
        self.current_module_kind == ModuleKind::FlowStdlib
    }

    /// Return the generated instance-method symbols owned by `module_name`.
    ///
    /// Generated `__tc_*` functions normally start at file scope, but a
    /// module-scoped instance must be emitted inside its module so the native
    /// backend gives it the same qualified symbol that importers reference.
    /// Built-in and legacy top-level instances have an empty module path and
    /// remain file-scoped.
    pub(super) fn generated_instance_methods_for_module(
        &self,
        module_name: Symbol,
    ) -> HashSet<Symbol> {
        let mut names = HashSet::new();
        for class_def in self.class_env.classes.values() {
            if class_def.module.as_identifier() != Some(module_name) {
                continue;
            }
            for method in &class_def.default_methods {
                let method = self.interner.resolve(*method);
                let class_id = class_def.class_id();
                names.extend(self.interner.lookup(&crate::types::class_env::default_method_name(
                    class_id,
                    method,
                    &self.interner,
                )));
            }
        }
        for instance in &self.class_env.instances {
            if instance.instance_module.as_identifier() != Some(module_name) {
                continue;
            }
            let Some(class_def) = self.class_env.lookup_class_by_id(instance.class_id) else {
                continue;
            };
            let type_key = instance.type_key.clone();
            for method in &class_def.methods {
                let method_name = self.interner.resolve(method.name);
                let mangled = crate::types::class_env::mangled_method_name(
                    class_def.class_id(),
                    &type_key,
                    method_name,
                    &self.interner,
                );
                match self.interner.lookup(&mangled) {
                    Some(symbol) => {
                        names.insert(symbol);
                    }
                    // Dispatch generation interns every name it builds, so a
                    // miss means this set disagrees with what was generated.
                    // Left silent, the method is treated as file-scoped while
                    // its siblings stay in the module, and an importer's
                    // qualified reference dangles until the linker reports it
                    // (KI-051).
                    None => debug_assert!(
                        false,
                        "generated instance method `{mangled}` was never interned"
                    ),
                }
            }
        }
        names
    }

    /// Keep a bare alias declaration for module-owned generated methods.
    ///
    /// The implementation lives in the module so native lowering emits the
    /// qualified symbol.  The AST still needs a bare function declaration:
    /// HM predeclaration and VM dispatch resolve calls by that canonical name.
    /// Codegen's final alias assignment replaces this forwarding wrapper with
    /// the module function at runtime; native code retains the forwarding call
    /// and therefore still reaches the qualified symbol.
    fn generated_instance_method_alias(
        &self,
        module_name: Symbol,
        generated: &Statement,
        id_gen: &mut ExprIdGen,
    ) -> Option<Statement> {
        let Statement::Function {
            is_public,
            fip,
            intrinsic,
            name,
            type_params,
            parameters,
            parameter_types,
            return_type,
            effects,
            span,
            ..
        } = generated
        else {
            return None;
        };

        let arguments = parameters
            .iter()
            .map(|parameter| Expression::Identifier {
                name: *parameter,
                span: *span,
                id: id_gen.next_id(),
            })
            .collect();
        let qualified_call = Expression::Call {
            function: Box::new(Expression::MemberAccess {
                object: Box::new(Expression::Identifier {
                    name: module_name,
                    span: *span,
                    id: id_gen.next_id(),
                }),
                member: *name,
                span: *span,
                id: id_gen.next_id(),
            }),
            arguments,
            span: *span,
            id: id_gen.next_id(),
        };
        Some(Statement::Function {
            is_public: *is_public,
            fip: *fip,
            intrinsic: *intrinsic,
            name: *name,
            type_params: type_params.clone(),
            parameters: parameters.clone(),
            parameter_types: parameter_types.clone(),
            return_type: return_type.clone(),
            effects: effects.clone(),
            body: Block {
                statements: vec![Statement::Expression {
                    expression: qualified_call,
                    has_semicolon: false,
                    span: *span,
                }],
                span: *span,
            },
            span: *span,
            id: id_gen.next_id(),
        })
    }

    pub(super) fn inject_generated_dispatch_functions(
        &mut self,
        program: &Program,
        generated: Vec<Statement>,
    ) -> Program {
        // Remember which of these are dispatch stubs — the bare-method-name
        // functions, as opposed to the `__tc_*` instance methods — so a later
        // module compiled by this same `Compiler` may declare a function of
        // that name without it reading as a redeclaration.
        for statement in &generated {
            if let Statement::Function { name, .. } = statement
                && !crate::types::class_env::is_generated_instance_method(self.sym(*name))
            {
                self.generated_dispatch_stub_names.insert(*name);
            }
        }
        let module_count = program
            .statements
            .iter()
            .filter(|stmt| matches!(stmt, Statement::Module { .. }))
            .count();

        if module_count > 1 {
            // Keep each generated method with the module that owns its
            // instance. A flat list is harmless for the VM but makes LLVM
            // emit all same-named methods at file scope, where their symbols
            // collide. The canonical ClassId-aware names are still used for
            // the methods themselves; this placement supplies the native
            // module ownership independently.
            let mut module_methods: HashMap<Symbol, HashSet<Symbol>> = HashMap::new();
            for stmt in &program.statements {
                if let Statement::Module { name, .. } = stmt {
                    module_methods.insert(*name, self.generated_instance_methods_for_module(*name));
                }
            }
            let mut alias_seed_statements = program.statements.clone();
            alias_seed_statements.extend(generated.iter().cloned());
            let mut alias_ids = ExprIdGen::resuming_past_statements(&alias_seed_statements);
            let belongs_to_module =
                |name: Symbol| module_methods.values().any(|names| names.contains(&name));
            let top_level_generated: Vec<_> = generated
                .iter()
                .filter(|stmt| match stmt {
                    Statement::Function { name, .. } => !belongs_to_module(*name),
                    _ => true,
                })
                .cloned()
                .collect();
            let first_non_import = program
                .statements
                .iter()
                .position(|stmt| !matches!(stmt, Statement::Import { .. }))
                .unwrap_or(program.statements.len());
            let statements = program
                .statements
                .iter()
                .cloned()
                .enumerate()
                .flat_map(|(idx, stmt)| {
                    let mut emitted = Vec::new();
                    if idx == first_non_import {
                        emitted.extend(top_level_generated.clone());
                    }
                    match stmt {
                        Statement::Module { name, body, span } => {
                            let owned = module_methods.get(&name);
                            let mut module_statements: Vec<_> = generated
                                .iter()
                                .filter(|generated| match generated {
                                    Statement::Function { name, .. } => {
                                        owned.is_some_and(|names| names.contains(name))
                                    }
                                    _ => false,
                                })
                                .cloned()
                                .collect();
                            module_statements.extend(body.statements.iter().cloned());
                            emitted.push(Statement::Module {
                                name,
                                body: crate::syntax::block::Block {
                                    statements: module_statements,
                                    span: body.span,
                                },
                                span,
                            });
                            for generated in generated.iter().filter(|generated| match generated {
                                Statement::Function { name, .. } => {
                                    owned.is_some_and(|names| names.contains(name))
                                }
                                _ => false,
                            }) {
                                if let Some(alias) = self.generated_instance_method_alias(
                                    name,
                                    generated,
                                    &mut alias_ids,
                                ) {
                                    emitted.push(alias);
                                }
                            }
                        }
                        other => emitted.push(other),
                    }
                    emitted
                })
                .collect();
            return Program {
                statements,
                span: program.span,
                doc_comments: program.doc_comments.clone(),
                pipe_calls: program.pipe_calls.clone(),
            };
        }

        if module_count == 1 {
            let module_name = program.statements.iter().find_map(|stmt| match stmt {
                Statement::Module { name, .. } => Some(*name),
                _ => None,
            });
            let module_instance_methods = module_name
                .map(|name| self.generated_instance_methods_for_module(name))
                .unwrap_or_default();
            // `generate_dispatch_functions` has already allocated IDs across
            // everything it produced, so the aliases must resume past the
            // parsed program *and* all of it. Seeding from only one partition
            // would be correct only for as long as that partition happened to
            // hold the highest ID, and getting it wrong reuses an ID — which
            // is how the element call in a contextual instance picked up
            // another expression's inferred type (KI-051).
            let mut alias_seed_statements = program.statements.clone();
            alias_seed_statements.extend(generated.iter().cloned());
            let mut alias_ids = ExprIdGen::resuming_past_statements(&alias_seed_statements);
            let (top_level_generated, module_generated): (Vec<_>, Vec<_>) =
                generated.into_iter().partition(|stmt| match stmt {
                    Statement::Function { name, .. } => {
                        crate::types::class_env::is_generated_instance_method(self.sym(*name))
                            && !module_instance_methods.contains(name)
                    }
                    _ => false,
                });
            let mut module_aliases = Vec::new();
            if let Some(name) = module_name {
                for stmt in &module_generated {
                    if let Some(alias) =
                        self.generated_instance_method_alias(name, stmt, &mut alias_ids)
                    {
                        module_aliases.push(alias);
                    }
                }
            }
            let first_non_import = program
                .statements
                .iter()
                .position(|stmt| !matches!(stmt, Statement::Import { .. }))
                .unwrap_or(program.statements.len());
            let statements = program
                .statements
                .iter()
                .cloned()
                .enumerate()
                .flat_map(|(idx, stmt)| {
                    let mut emitted = Vec::new();
                    if idx == first_non_import {
                        emitted.extend(top_level_generated.clone());
                    }
                    match stmt {
                        Statement::Module { name, body, span } => {
                            let mut module_statements = module_generated.clone();
                            module_statements.extend(body.statements.iter().cloned());
                            emitted.push(Statement::Module {
                                name,
                                body: crate::syntax::block::Block {
                                    statements: module_statements,
                                    span: body.span,
                                },
                                span,
                            });
                            // The alias declaration must follow the module so
                            // its qualified target is visible during compiler
                            // lowering. Top-level HM predeclaration still sees
                            // it before any function body is inferred.
                            emitted.extend(module_aliases.clone());
                        }
                        other => emitted.push(other),
                    }
                    emitted
                })
                .collect();
            Program {
                statements,
                span: program.span,
                doc_comments: program.doc_comments.clone(),
                pipe_calls: program.pipe_calls.clone(),
            }
        } else {
            let first_non_import = program
                .statements
                .iter()
                .position(|stmt| !matches!(stmt, Statement::Import { .. }))
                .unwrap_or(program.statements.len());
            let mut statements = Vec::new();
            for (idx, stmt) in program.statements.iter().cloned().enumerate() {
                if idx == first_non_import {
                    statements.extend(generated.clone());
                }
                statements.push(stmt);
            }
            if first_non_import == program.statements.len() {
                statements.extend(generated);
            }
            Program {
                statements,
                span: program.span,
                doc_comments: program.doc_comments.clone(),
                pipe_calls: program.pipe_calls.clone(),
            }
        }
    }

    pub fn new() -> Self {
        Self::new_with_file_path("<unknown>")
    }

    pub fn new_with_file_path(file_path: impl Into<String>) -> Self {
        Self::new_with_interner(file_path, Interner::new())
    }

    pub fn new_with_interner(file_path: impl Into<String>, interner: Interner) -> Self {
        let symbol_table = SymbolTable::new();

        Self {
            constants: Vec::new(),
            symbol_table,
            scopes: vec![CompilationScope::new()],
            scope_index: 0,
            errors: Vec::new(),
            warnings: Vec::new(),
            file_path: file_path.into(),
            current_module_kind: ModuleKind::User,
            imported_files: HashSet::new(),
            file_scope_symbols: HashSet::new(),
            imported_modules: HashSet::new(),
            unit_function_names: HashSet::new(),
            import_aliases: HashMap::new(),
            imported_module_exclusions: HashMap::new(),
            exposed_bindings: HashMap::new(),
            current_module_prefix: None,
            current_span: None,
            // Module Constants
            module_constants: HashMap::new(),
            interner,
            in_tail_position: false,
            function_param_counts: Vec::new(),
            current_function_name: None,
            function_effects: Vec::new(),
            function_param_effect_rows: Vec::new(),
            handled_effects: Vec::new(),
            clause_effects: Vec::new(),
            handler_scopes: Vec::new(),
            next_evidence_id: 0,
            captured_local_indices: Vec::new(),
            free_vars: HashSet::new(),
            tail_calls: Vec::new(),
            analyze_enabled: false,
            consumable_local_use_counts: Vec::new(),
            last_uses: Vec::new(),
            module_contracts: HashMap::new(),
            module_function_visibility: HashMap::new(),
            module_member_is_value: HashMap::new(),
            module_inline_reads: HashMap::new(),
            module_adt_constructors: HashMap::new(),
            module_adt_visibility: HashMap::new(),
            private_types: Default::default(),
            native_constructor_raw: HashMap::new(),
            native_byte_tags: HashMap::new(),
            preloaded_ctor_field_names: HashMap::new(),
            preloaded_ctor_types: HashMap::new(),
            preloaded_adt_variants: HashMap::new(),
            adt_contract_specs: HashMap::new(),
            preloaded_imported_globals: HashSet::new(),
            static_type_scopes: vec![HashMap::new()],
            effect_alias_scopes: vec![HashMap::new()],
            adt_registry: AdtRegistry::new(),
            preloaded_adt_registry: AdtRegistry::new(),
            field_registry: FieldRegistry::new(),
            effect_ops_registry: HashMap::new(),
            effect_op_signatures: HashMap::new(),
            effect_row_aliases: HashMap::new(),
            transparent_type_aliases: HashMap::new(),
            preloaded_effect_ops_registry: HashMap::new(),
            user_declared_effect_names: HashSet::new(),
            preloaded_effect_op_signatures: HashMap::new(),
            type_env: TypeEnv::new(),
            hm_expr_types: HashMap::new(),
            type_records: Default::default(),
            evidence_map: crate::types::evidence::EvidenceMap::new(),
            compiling_callee: None,
            nested_dictionaries: HashMap::new(),
            contextual_function_contracts: HashMap::new(),
            private_member_schemes: HashMap::new(),
            cached_member_schemes: HashMap::new(),
            lowering_member_schemes_override: None,
            cached_member_borrow_signatures: HashMap::new(),
            cached_member_runtime_contracts: HashMap::new(),
            has_hm_diagnostics: false,
            miscounted_calls: HashSet::new(),
            deferred_lowering_error: None,
            kept_core: None,
            ir_function_symbols: HashMap::new(),
            inferred_function_effects: HashMap::new(),
            strict_mode: false,
            debug_level: crate::debuginfo::DebugLevel::None,
            owned_clone_names: HashMap::new(),
            raw_int_workers: false,
            native_pure_imports: Default::default(),
            debug_infos: Vec::new(),
            left_debug_tables: None,
            pipe_sites: debug_sites::PipeSites::default(),
            strict_require_main: true,
            type_optimize: false,
            planned_copies: Vec::new(),
            uncompiled_copies: HashSet::new(),
            dictionary_copies: HashMap::new(),
            builtin_dictionaries: Default::default(),
            profiling: false,
            cost_centre_infos: Vec::new(),
            class_env: crate::types::class_env::ClassEnv::new(),
            imported_public_classes: HashMap::new(),
            generated_dispatch_stub_names: HashSet::new(),
            user_function_names: HashSet::new(),
            imported_public_instances: Vec::new(),
            reached_classes: Vec::new(),
            reached_instances: Vec::new(),
            pending_imported_public_instance_entries: Vec::new(),
            imported_instance_method_schemes: HashMap::new(),
            imported_instance_method_native_symbols: HashMap::new(),
            imported_instance_method_borrow_signatures: HashMap::new(),
            routed_call_perform_ids: HashSet::new(),
            repl_mode: false,
            repl_session_schemes: HashMap::new(),
            repl_session_adt_data: Vec::new(),
            #[cfg(test)]
            hm_infer_runs: 0,
        }
    }

    pub fn new_with_state(
        symbol_table: SymbolTable,
        constants: Vec<Value>,
        interner: Interner,
    ) -> Self {
        let mut compiler = Self::new();
        compiler.symbol_table = symbol_table;
        compiler.constants = constants;
        compiler.interner = interner;
        compiler
    }

    /// Consumes the compiler and returns persistent state for incremental reuse.
    /// Pairs with `new_with_state()` to bootstrap the next compile iteration.
    pub fn take_state(self) -> (SymbolTable, Vec<Value>, Interner) {
        (self.symbol_table, self.constants, self.interner)
    }

    pub fn set_file_path(&mut self, file_path: impl Into<String>) {
        // Keep diagnostics anchored to the module currently being compiled.
        self.file_path = file_path.into();
        // Reset per-file name tracking for import collision checks.
        self.file_scope_symbols.clear();
        self.imported_modules.clear();
        self.import_aliases.clear();
        self.imported_module_exclusions.clear();
        self.exposed_bindings.clear();
        // Auto-expose all Flow library module members (Proposal 0120).
        // This ensures every compilation unit has access to the Flux stdlib
        // without explicit imports, replacing the old base function registry.
        self.auto_expose_flow_modules();
        self.current_module_prefix = None;
        self.current_span = None;
        self.static_type_scopes.clear();
        self.static_type_scopes.push(HashMap::new());
        self.effect_alias_scopes.clear();
        self.effect_alias_scopes.push(HashMap::new());
        self.type_env = TypeEnv::new();
        self.hm_expr_types.clear();
        self.type_records = Default::default();
        self.nested_dictionaries.clear();
        self.contextual_function_contracts.clear();
        self.function_effects.clear();
        self.function_param_effect_rows.clear();
        self.handled_effects.clear();
        self.clause_effects.clear();
        self.effect_ops_registry.clear();
        self.effect_op_signatures.clear();
        self.effect_row_aliases.clear();
        self.transparent_type_aliases.clear();
        self.seed_builtin_effect_aliases();
        self.seed_builtin_effect_operations();
    }

    pub fn set_current_module_kind(&mut self, kind: ModuleKind) {
        self.current_module_kind = kind;
    }

    fn run_hm_infer(&mut self, program: &Program) -> InferProgramResult {
        #[cfg(test)]
        {
            self.hm_infer_runs += 1;
        }
        let hm_config = self.build_infer_config(program);
        infer_program(program, &self.interner, hm_config)
    }

    fn infer_final_program<'a>(&mut self, program: &'a Program) -> FinalInferenceResult<'a> {
        let hm = self.run_hm_infer(program);
        let (effective_program, hm_final) = if self.type_optimize {
            let folded = type_informed_fold(program, &hm.type_env, &self.interner);
            let hm = self.run_hm_infer(&folded);
            (Cow::Owned(folded), hm)
        } else {
            (Cow::Borrowed(program), hm)
        };
        FinalInferenceResult { effective_program, hm_final }
    }

    fn apply_hm_final(&mut self, hm_final: &InferProgramResult) {
        self.type_env = hm_final.type_env.clone();
        self.hm_expr_types = hm_final.expr_types.clone();
        self.type_records = hm_final.records.clone();
        self.lowering_member_schemes_override =
            Some((hm_final.module_member_schemes.clone(), hm_final.private_member_schemes.clone()));
        // The program being lowered may not be the one the unit's inference
        // solved (a merged program has its ids shifted), so its evidence is
        // solved again with the types above. The diagnostics are dropped: each
        // unit's compile already reported them for the same source.
        let _ = self.solve_class_constraints(
            &hm_final.class_constraints,
            &hm_final.class_method_calls,
            false,
        );
    }

    #[allow(clippy::result_large_err)]
    fn lower_core_from_program(
        &mut self,
        program_to_lower: &Program,
        optimize: bool,
        define_dictionaries: bool,
    ) -> Result<crate::core::CoreProgram, Diagnostic> {
        self.lower_core_from_program_capturing(
            program_to_lower,
            optimize,
            define_dictionaries,
            None,
            LintFlags::LOWERED,
        )
        .map(|(core, _)| core)
    }

    /// [`Self::lower_core_from_program`], also storing the Core program as
    /// lowered, before any Core pass, in `pre_pass_core` when given: the
    /// debug-info model describes the program as the user wrote it. Returns
    /// with it the lambdas a debug build's simplifier inlined.
    /// The schemes inference recorded for each module member, public (with
    /// those of imported modules) and private, for lowering module functions
    /// by their own types (KI-217).
    pub(super) fn module_member_schemes(&self) -> crate::core::lower_ast::ModuleMemberSchemes<'_> {
        let (public, private) = match &self.lowering_member_schemes_override {
            Some((public, private)) => (public, private),
            None => (&self.cached_member_schemes, &self.private_member_schemes),
        };
        crate::core::lower_ast::ModuleMemberSchemes { public, private }
    }

    /// `program_to_lower` in typed Core, linted as `flags` says, with the
    /// dictionaries it names when `define_dictionaries` is set.
    #[allow(clippy::result_large_err)]
    fn lower_typed_core_from_program(
        &self,
        program_to_lower: &Program,
        define_dictionaries: bool,
        flags: LintFlags,
    ) -> Result<crate::core::CoreProgram, Diagnostic> {
        let _timer = crate::shared::pass_times::start("ast to core");
        let class_env_ref =
            if self.class_env.classes.is_empty() { None } else { Some(&self.class_env) };
        // 0.0.8 plan step 1e: dictionary parameters, arguments and method
        // calls come from evidence, so elaboration only defines the
        // dictionaries the program names.
        let (mut core, errors) = crate::core::lower_ast::lower_program_ast_with_evidence(
            program_to_lower,
            &self.hm_expr_types,
            Some(&self.interner),
            Some(&self.type_env),
            Some(&self.type_records),
            class_env_ref,
            Some(&self.evidence_map),
            Some(self.module_member_schemes()),
        );
        if let Some(mut error) = errors.into_iter().next() {
            error.set_file(self.file_path.clone());
            return Err(error);
        }
        crate::core::passes::finish_lowering(
            &mut core,
            define_dictionaries.then_some(&self.class_env),
            Some(&self.interner),
            flags,
        )?;
        Ok(core)
    }

    #[allow(clippy::result_large_err)]
    fn lower_core_from_program_capturing(
        &mut self,
        program_to_lower: &Program,
        optimize: bool,
        define_dictionaries: bool,
        pre_pass_core: Option<&mut Option<crate::core::CoreProgram>>,
        flags: LintFlags,
    ) -> Result<(crate::core::CoreProgram, Vec<crate::core::InlineSite>), Diagnostic> {
        crate::shared::opt_bisect::set_module(&self.file_path);
        let mut core =
            self.lower_typed_core_from_program(program_to_lower, define_dictionaries, flags)?;
        if let Some(slot) = pre_pass_core {
            *slot = Some(core.erased());
        }

        let preloaded_registry = self.build_preloaded_borrow_registry(program_to_lower);
        let _ = preloaded_registry;
        let inline_sites = if self.debug_level.is_enabled() {
            crate::core::passes::run_core_passes_keeping_variables(
                &mut core,
                &self.interner,
                optimize,
            )?
        } else {
            crate::core::passes::run_core_passes_making_copies(
                &mut core,
                &mut self.interner,
                optimize,
            )?;
            Vec::new()
        };
        Ok((core, inline_sites))
    }

    #[allow(clippy::result_large_err)]
    fn lower_aether_from_program(
        &mut self,
        program_to_lower: &Program,
        optimize: bool,
        define_dictionaries: bool,
        pre_pass_core: Option<&mut Option<crate::core::CoreProgram>>,
        flags: LintFlags,
    ) -> Result<crate::aether::AetherProgram, Diagnostic> {
        let (core, inline_sites) = self.lower_core_from_program_capturing(
            program_to_lower,
            optimize,
            define_dictionaries,
            pre_pass_core,
            flags,
        )?;
        self.aether_from_core(program_to_lower, &core, inline_sites)
    }

    /// `program_to_lower` in Aether, from `core`, the Core the passes made of
    /// it.
    #[allow(clippy::result_large_err)]
    fn aether_from_core(
        &mut self,
        program_to_lower: &Program,
        core: &crate::core::CoreProgram,
        inline_sites: Vec<crate::core::InlineSite>,
    ) -> Result<crate::aether::AetherProgram, Diagnostic> {
        let preloaded_registry = self.build_preloaded_borrow_registry(program_to_lower);
        let value_names = crate::aether::owned_values::intern_names(core, &mut self.interner);
        let (mut aether, _) = crate::aether::lower_core_to_native_aether_program(
            core,
            Some(&self.interner),
            preloaded_registry,
            &self.owned_clone_names,
            &value_names,
            self.raw_int_workers.then_some(&self.native_pure_imports),
            Some(&self.native_constructor_raw),
        )?;
        if crate::aether::verify::contract_gate() {
            crate::core::passes::verify_aether_program_contract(&aether, Some(&self.interner))?;
        }
        aether.inline_sites = inline_sites;
        Ok(aether)
    }

    #[allow(clippy::result_large_err)]
    fn prepare_core_program(
        &mut self,
        program: &Program,
        optimize: bool,
        define_dictionaries: bool,
    ) -> Result<crate::core::CoreProgram, Diagnostic> {
        let program_to_lower = self.program_to_lower(program, optimize);
        self.lower_core_from_program(&program_to_lower, optimize, define_dictionaries)
    }

    /// `program` as lowering takes it, once the compiler holds its types.
    fn program_to_lower(&mut self, program: &Program, optimize: bool) -> Program {
        let optimized = self.optimize_for_lowering(program.clone(), optimize);
        let prepared = self.prepare_program_for_lowering(&optimized);
        self.apply_hm_final(&prepared.hm_final);
        let mut program_to_lower = prepared.effective_program.into_owned();
        self.apply_named_field_desugar(&mut program_to_lower);
        program_to_lower
    }

    /// With `optimize`, the syntactic optimizations a lowering path applies.
    ///
    /// They run *before* the final inference, as in `compile_with_opts`, so
    /// the types and evidence lowering reads are those of the program it
    /// lowers. Run after it, a folded expression kept its predicate at a site
    /// lowering never reaches.
    fn optimize_for_lowering(&self, program: Program, optimize: bool) -> Program {
        if !optimize {
            return program;
        }
        use crate::ast::{constant_fold_with_interner, desugar, rename};
        let optimized = constant_fold_with_interner(desugar(program), &self.interner);
        rename(optimized, HashMap::new())
    }

    /// run the named-field AST desugar in place. No-op when
    /// the program declares no named-field variants.
    fn apply_named_field_desugar(&self, program: &mut Program) {
        use crate::ast::desugar_named_fields::{
            NamedFieldDesugarCtx, collect_named_field_metadata, desugar_named_fields_in_program,
        };
        let (local_ctor_field_names, local_adt_variants) = collect_named_field_metadata(program);
        let mut ctor_field_names = self.preloaded_ctor_field_names.clone();
        ctor_field_names.extend(local_ctor_field_names);
        let mut adt_variants = self.preloaded_adt_variants.clone();
        adt_variants.extend(local_adt_variants);
        let mut ctx = NamedFieldDesugarCtx {
            ctor_field_names: &ctor_field_names,
            adt_variants: &adt_variants,
            hm_expr_types: &self.hm_expr_types,
        };
        desugar_named_fields_in_program(program, &mut ctx);
    }

    /// Plans from here on make consuming clones for `program`'s functions (proposal
    /// 0200). Only a native plan wants them: the VM's values are `Rc`s, so its plans and
    /// traces have none.
    pub fn enable_owned_clones(&mut self, program: &Program) {
        self.intern_owned_clone_names(&program.statements);
        // @KI-256: part b. A native plan gives functions raw Int workers too.
        self.raw_int_workers = true;
    }

    /// Plans from here on give functions raw Int workers (proposal 0209). Only a
    /// native plan wants them: the VM's unboxes are copies.
    pub fn enable_raw_int_workers(&mut self) {
        self.raw_int_workers = true;
    }

    fn intern_owned_clone_names(&mut self, statements: &[Statement]) {
        for statement in statements {
            match statement {
                Statement::Function { name, .. } if !self.owned_clone_names.contains_key(name) => {
                    let clone =
                        crate::aether::owned_clone::owned_clone_name(self.interner.resolve(*name));
                    let clone = self.interner.intern(&clone);
                    self.owned_clone_names.insert(*name, clone);
                }
                Statement::Module { body, .. } => {
                    self.intern_owned_clone_names(&body.statements);
                }
                _ => {}
            }
        }
    }

    #[allow(clippy::result_large_err)]
    fn prepare_backend_core_program_with_preloaded(
        &mut self,
        program: &Program,
        optimize: bool,
    ) -> Result<crate::aether::AetherProgram, Diagnostic> {
        let program_to_lower = self.program_to_lower_with_preloaded(program, optimize);
        self.lower_aether_from_program(&program_to_lower, optimize, true, None, LintFlags::LOWERED)
    }

    /// [`Self::program_to_lower`] for a program that is one module of several.
    fn program_to_lower_with_preloaded(&mut self, program: &Program, optimize: bool) -> Program {
        let optimized = self.optimize_for_lowering(program.clone(), optimize);
        let prepared = self.prepare_program_for_lowering_with_preloaded(&optimized);
        self.apply_hm_final(&prepared.hm_final);
        let mut program_to_lower = prepared.effective_program.into_owned();
        self.apply_named_field_desugar(&mut program_to_lower);
        program_to_lower
    }

    fn prepare_program_for_lowering_internal<'a>(
        &mut self,
        program: &'a Program,
        mode: LoweringPreparationMode,
    ) -> FinalInferenceResult<'a> {
        let _timer = crate::shared::pass_times::start("prepare for lowering");
        #[cfg(test)]
        {
            self.hm_infer_runs = 0;
        }
        let (
            preloaded_contracts,
            preloaded_visibility,
            preloaded_member_kinds,
            preloaded_adt_ctors,
            preloaded_adt_visibility,
            preloaded_ctor_raw,
            preloaded_byte_tags,
            preloaded_ctor_field_names,
            preloaded_adt_variants,
            preloaded_effect_ops,
            preloaded_effect_sigs,
        ) = match mode {
            LoweringPreparationMode::Fresh => (
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
            ),
            LoweringPreparationMode::WithPreloaded => (
                self.module_contracts.clone(),
                self.module_function_visibility.clone(),
                self.module_member_is_value.clone(),
                self.module_adt_constructors.clone(),
                self.module_adt_visibility.clone(),
                self.native_constructor_raw.clone(),
                self.native_byte_tags.clone(),
                self.preloaded_ctor_field_names.clone(),
                self.preloaded_adt_variants.clone(),
                self.effect_ops_registry.clone(),
                self.effect_op_signatures.clone(),
            ),
        };

        self.file_scope_symbols.clear();
        self.imported_modules.clear();
        self.import_aliases.clear();
        self.imported_module_exclusions.clear();
        self.exposed_bindings.clear();
        self.current_module_prefix = None;
        self.current_span = None;
        self.static_type_scopes.clear();
        self.static_type_scopes.push(HashMap::new());
        self.effect_alias_scopes.clear();
        self.effect_alias_scopes.push(HashMap::new());
        self.module_contracts = preloaded_contracts;
        self.module_function_visibility = preloaded_visibility;
        self.module_member_is_value = preloaded_member_kinds;
        self.module_adt_constructors = preloaded_adt_ctors;
        self.module_adt_visibility = preloaded_adt_visibility;
        self.native_constructor_raw = preloaded_ctor_raw;
        self.native_byte_tags = preloaded_byte_tags;
        self.preloaded_ctor_field_names = preloaded_ctor_field_names;
        self.preloaded_adt_variants = preloaded_adt_variants;
        self.type_env = TypeEnv::new();
        self.hm_expr_types.clear();
        self.type_records = Default::default();
        self.contextual_function_contracts.clear();
        self.effect_ops_registry = preloaded_effect_ops;
        self.effect_op_signatures = preloaded_effect_sigs;
        self.seed_builtin_effect_operations();

        self.validate_reserved_primop_names(program);
        let imported_effects = self.imported_default_effects();
        let routing =
            crate::ast::route_effectful_primops::route_effectful_primops_and_synthesize_handlers(
                program,
                &mut self.interner,
                &self.user_declared_effect_names,
                &imported_effects,
            );
        self.routed_call_perform_ids = routing.routed_call_perform_ids;
        let routed_program = routing.program;
        let program = if routing.changed { &routed_program } else { program };

        self.collect_effect_aliases_for_contracts(program);
        self.collect_transparent_type_aliases(program);
        self.collect_module_function_visibility(program);
        if matches!(mode, LoweringPreparationMode::WithPreloaded) {
            self.collect_module_adt_constructors(program);
        }
        self.collect_native_constructor_layouts(program);
        self.collect_module_contracts(program);
        self.collect_effect_declarations(program);
        self.auto_expose_flow_modules();

        let class_augmented = if self.class_env.classes.is_empty() {
            Cow::Borrowed(program)
        } else {
            let additional_reserved_names = self
                .preloaded_imported_globals
                .iter()
                .copied()
                .filter(|name| {
                    // An imported instance method must not reserve its name:
                    // dispatch generation re-creates it locally. The symbol
                    // may be module-qualified (`Flow.Json.__tc_Encode_Int_encode`)
                    // since that is the form the defining module exports, so
                    // test the last path segment rather than the whole name
                    // (see KI-051).
                    !self.interner.try_resolve(*name).is_some_and(|resolved| {
                        let last_segment =
                            resolved.rsplit_once('.').map_or(resolved, |(_, suffix)| suffix);
                        crate::types::class_env::is_generated_instance_method(last_segment)
                    })
                })
                .collect::<HashSet<_>>();
            let dispatch_options = crate::types::class_dispatch::DispatchGenerationOptions {
                include_builtin_instances: !self.is_flow_library_file(),
            };
            let extra = crate::types::class_dispatch::generate_dispatch_functions(
                &program.statements,
                &self.class_env,
                &mut self.interner,
                &additional_reserved_names,
                dispatch_options,
            );
            if extra.is_empty() {
                Cow::Borrowed(program)
            } else {
                Cow::Owned(self.inject_generated_dispatch_functions(program, extra))
            }
        };

        // @KI-324: this inference saw aliases that the first one had expanded.
        let expanded = self.expand_aliases(&class_augmented);
        let final_inference = self.infer_final_program(&expanded);
        FinalInferenceResult {
            effective_program: Cow::Owned(final_inference.effective_program.into_owned()),
            hm_final: final_inference.hm_final,
        }
    }

    fn prepare_program_for_lowering<'a>(
        &mut self,
        program: &'a Program,
    ) -> FinalInferenceResult<'a> {
        self.prepare_program_for_lowering_internal(program, LoweringPreparationMode::Fresh)
    }

    fn prepare_program_for_lowering_with_preloaded<'a>(
        &mut self,
        program: &'a Program,
    ) -> FinalInferenceResult<'a> {
        self.prepare_program_for_lowering_internal(program, LoweringPreparationMode::WithPreloaded)
    }

    /// Auto-expose all public members of Flow library modules.
    ///
    /// Replaces the old base function registry — every compilation unit
    /// gets unqualified access to `map`, `filter`, `assert_eq`, etc.
    /// from `lib/Flow/*.flx` without needing explicit `import ... exposing`.
    fn auto_expose_flow_modules(&mut self) {
        let flow_prefixes: &[&str] = FLOW_PRELUDE_MODULE_NAMES;
        let skip_flow_auto_expose: Vec<(&str, &str)> = vec![];
        // Collect all public members for Flow modules.
        let entries: Vec<(Symbol, Symbol)> = self
            .module_function_visibility
            .iter()
            .filter(|((mod_name, member), is_public)| {
                **is_public && {
                    let module_name = self.interner.try_resolve(*mod_name).unwrap_or("");
                    let member_name = self.interner.try_resolve(*member).unwrap_or("");
                    flow_prefixes.contains(&module_name)
                        && !skip_flow_auto_expose.contains(&(module_name, member_name))
                }
            })
            .map(|((mod_name, member), _)| (*mod_name, *member))
            .collect();
        for (mod_name, member) in entries {
            let qualified = self.interner.intern_join(mod_name, member);
            self.exposed_bindings.insert(member, qualified);
        }
    }

    pub fn set_strict_mode(&mut self, strict_mode: bool) {
        self.strict_mode = strict_mode;
    }

    pub fn set_debug_level(&mut self, level: crate::debuginfo::DebugLevel) {
        self.debug_level = level;
    }

    pub fn debug_level(&self) -> crate::debuginfo::DebugLevel {
        self.debug_level
    }

    /// The debug information built for each module this compiler lowered,
    /// in lowering order. Empty unless a debug level is set.
    pub fn debug_infos(&self) -> &[crate::debuginfo::ProgramDebugInfo] {
        &self.debug_infos
    }

    /// Builds and keeps the debug information for the module being compiled,
    /// from the Core program a backend lowers. Does nothing without `-g`.
    pub(crate) fn record_debug_info(&mut self, core: &crate::core::CoreProgram) {
        if !self.debug_level.is_enabled() {
            return;
        }
        let info =
            crate::debuginfo::build_program_debug_info(core, &self.file_path, &self.interner);
        self.debug_infos.push(info);
    }

    pub fn set_profiling(&mut self, enabled: bool) {
        self.profiling = enabled;
    }

    fn register_cost_centre(&mut self, name: &str, module: &str) -> u16 {
        let idx = self.cost_centre_infos.len() as u16;
        self.cost_centre_infos.push(crate::bytecode::debug_info::CostCentreInfo {
            name: name.to_string(),
            module: module.to_string(),
        });
        idx
    }

    /// Counts a function's calls and time under `name` (`--prof`).
    pub(super) fn emit_enter_cost_centre(&mut self, name: Symbol) {
        let module = self
            .current_module_prefix
            .map(|module| self.sym(module).to_string())
            .unwrap_or_else(|| "<main>".to_string());
        let name = self.sym(name).to_string();
        let index = self.register_cost_centre(&name, &module);
        self.emit(OpCode::OpEnterCC, &[index as usize]);
    }

    pub fn set_strict_require_main(&mut self, strict_require_main: bool) {
        self.strict_require_main = strict_require_main;
    }

    /// Run HM inference for the provided program and return the final expression type map.
    ///
    /// This is intended for non-bytecode backends that still need the same HM
    /// view of the final AST allocation used during code generation.
    pub fn infer_expr_types_for_program(
        &mut self,
        program: &Program,
    ) -> HashMap<ExprId, InferType> {
        let prepared = self.prepare_program_for_lowering(program);
        self.apply_hm_final(&prepared.hm_final);
        self.hm_expr_types.clone()
    }

    pub fn infer_expr_types_for_module_with_preloaded(
        &mut self,
        program: &Program,
    ) -> HashMap<ExprId, InferType> {
        let prepared = self.prepare_program_for_lowering_with_preloaded(program);
        self.apply_hm_final(&prepared.hm_final);
        self.hm_expr_types.clone()
    }

    pub fn take_warnings(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.warnings)
    }

    pub fn cached_member_schemes(&self) -> &HashMap<(Symbol, Symbol), Scheme> {
        &self.cached_member_schemes
    }

    pub fn exported_runtime_contracts(&self) -> HashMap<(Symbol, Symbol), FunctionContract> {
        self.module_contracts
            .iter()
            .filter_map(|(key, contract)| {
                let module_name = key.module_name?;
                let runtime =
                    to_runtime_contract_checked(contract, &self.interner, &self.adt_contract_specs)
                        .ok()
                        .flatten()?;
                Some(((module_name, key.function_name), runtime))
            })
            .collect()
    }

    /// Proposal 0151, Phase 2: read-only access to the collected class
    /// environment so that `build_interface` can extract `public class`
    /// and `public instance` entries owned by the current module.
    pub fn class_env(&self) -> &crate::types::class_env::ClassEnv {
        &self.class_env
    }

    pub fn preload_module_interface(
        &mut self,
        interface: &crate::types::module_interface::ModuleInterface,
    ) {
        // Build symbol remap: translate serialized Symbol IDs to this session's
        // interner IDs. This is necessary because Symbol is a u32 index into an
        // interner that is session-specific.
        let symbol_remap = interface.build_symbol_remap(&mut self.interner);
        let module_name = self.interner.intern(&interface.module_name);

        // preload declared field order for this interface's
        // record-style constructors so named-field syntax naming an imported
        // constructor can be desugared to its positional form. Without this the
        // desugaring finds no field order and silently emits a zero-field
        // constructor, surfacing as a bogus arity mismatch (E082 / E085).
        for (ctor_name, field_names) in &interface.ctor_field_names {
            let ctor = self.interner.intern(ctor_name);
            let fields = field_names.iter().map(|name| self.interner.intern(name)).collect();
            self.preloaded_ctor_field_names.entry(ctor).or_insert(fields);
        }
        // Each loop below interns names and defines globals as it goes, so
        // it visits members in name order: a hash order would give the same
        // program different symbols and global slots on each run.
        for (member_name, scheme) in in_name_order(&interface.schemes) {
            let member = self.interner.intern(member_name);
            let qualified = self.interner.intern_join(module_name, member);
            if !self.symbol_table.exists_in_current_scope(qualified) {
                self.symbol_table.define(qualified, Span::default());
            }
            self.preloaded_imported_globals.insert(qualified);
            self.module_function_visibility.insert((module_name, member), true);
            let remapped = if symbol_remap.is_empty() {
                scheme.clone()
            } else {
                scheme.remap_symbols(&symbol_remap)
            };
            self.cached_member_schemes.insert((module_name, member), remapped);
            self.module_member_is_value.insert(
                (module_name, member),
                interface.member_is_value.get(member_name).copied().unwrap_or(false),
            );
        }
        for (member_name, helper) in &interface.inline_reads {
            let member = self.interner.intern(member_name);
            if let Some(op) = crate::core::CorePrimOp::from_intrinsic_name(helper) {
                self.module_inline_reads.insert((module_name, member), op);
            }
        }
        for (member_name, signature) in in_name_order(&interface.borrow_signatures) {
            let member = self.interner.intern(member_name);
            // @KI-194: an instance method is not a member an importer can
            // name; only its signature is wanted, for calls dispatch makes.
            if crate::types::class_env::is_generated_instance_method(member_name) {
                self.imported_instance_method_borrow_signatures.insert(member, signature.clone());
                continue;
            }
            let qualified = self.interner.intern_join(module_name, member);
            if !self.symbol_table.exists_in_current_scope(qualified) {
                self.symbol_table.define(qualified, Span::default());
            }
            self.preloaded_imported_globals.insert(qualified);
            self.module_function_visibility.insert((module_name, member), true);
            self.cached_member_borrow_signatures.insert((module_name, member), signature.clone());
        }
        for (ctor_name, entry) in &interface.public_ctor_types {
            let ctor = self.interner.intern(ctor_name);
            self.preloaded_ctor_types.insert(
                ctor,
                crate::types::module_interface::PublicCtorTypeEntry {
                    adt_name: remap_identifier(entry.adt_name, &symbol_remap),
                    type_params: entry
                        .type_params
                        .iter()
                        .map(|tp| remap_identifier(*tp, &symbol_remap))
                        .collect(),
                    fields: entry
                        .fields
                        .iter()
                        .map(|ty| remap_type_expr(ty, &symbol_remap))
                        .collect(),
                    field_names: entry.field_names.as_ref().map(|names| {
                        names.iter().map(|n| remap_identifier(*n, &symbol_remap)).collect()
                    }),
                },
            );
        }

        for (member_name, runtime_contract) in in_name_order(&interface.runtime_contracts) {
            let member = self.interner.intern(member_name);
            let qualified = self.interner.intern_join(module_name, member);
            if !self.symbol_table.exists_in_current_scope(qualified) {
                self.symbol_table.define(qualified, Span::default());
            }
            self.preloaded_imported_globals.insert(qualified);
            self.module_function_visibility.insert((module_name, member), true);
            let remapped = if symbol_remap.is_empty() {
                runtime_contract.clone()
            } else {
                runtime_contract.remap_symbols(&symbol_remap)
            };
            self.cached_member_runtime_contracts.insert((module_name, member), remapped);
        }

        for class_entry in &interface.public_classes {
            match imported_class_def_from_entry(class_entry, &symbol_remap, &mut self.interner) {
                Err(stale) => {
                    // Reported, not skipped: dropping the class silently
                    // resurfaces as an unrelated error about the instances
                    // that referenced it.
                    self.errors.push(
                        diagnostic_for(&crate::diagnostics::compiler_errors::STALE_CLASS_INTERFACE)
                            .with_message(format!(
                                "Cached interface for `{}` describes class `{}` incompletely: {}.",
                                interface.module_name,
                                class_entry.name,
                                stale.detail()
                            )),
                    );
                }
                Ok(class_def) => {
                    let class_id = class_def.class_id();
                    for method in &class_def.methods {
                        let qualified = self.interner.intern_join(module_name, method.name);
                        if !self.symbol_table.exists_in_current_scope(qualified) {
                            self.symbol_table.define(qualified, Span::default());
                        }
                        self.preloaded_imported_globals.insert(qualified);
                        let mut scheme = class_def.method_scheme(method, &self.interner);
                        self.expand_scheme_effect_aliases(&mut scheme);
                        self.cached_member_schemes.insert((module_name, method.name), scheme);
                        self.module_function_visibility.insert((module_name, method.name), true);
                    }
                    preload_imported_default_methods(
                        &mut self.symbol_table,
                        &mut self.preloaded_imported_globals,
                        &mut self.imported_instance_method_schemes,
                        &mut self.imported_instance_method_native_symbols,
                        &class_def,
                        &mut self.interner,
                    );
                    self.imported_public_classes.insert(class_id, class_def);
                }
            }
        }

        for instance_entry in &interface.public_instances {
            let remapped_entry = remap_public_instance_entry(instance_entry, &symbol_remap);
            if let Some(instance_def) = imported_instance_def_from_entry(
                &remapped_entry,
                &HashMap::new(),
                &mut self.interner,
                &self.imported_public_classes,
            ) {
                if let Some(class_def) = self.imported_public_classes.get(&instance_def.class_id) {
                    preload_imported_instance_schemes(
                        &mut self.symbol_table,
                        &mut self.preloaded_imported_globals,
                        &mut self.imported_instance_method_schemes,
                        &mut self.imported_instance_method_native_symbols,
                        &instance_def,
                        class_def,
                        &mut self.interner,
                    );
                }
                self.imported_public_instances.push(instance_def);
            } else {
                self.pending_imported_public_instance_entries.push(remapped_entry);
            }
        }
        resolve_pending_imported_public_instances(
            &self.imported_public_classes,
            &mut self.pending_imported_public_instance_entries,
            &mut self.imported_public_instances,
            &mut self.imported_instance_method_schemes,
            &mut self.imported_instance_method_native_symbols,
            &mut self.symbol_table,
            &mut self.preloaded_imported_globals,
            &mut self.interner,
        );
    }

    /// record record-style constructor field order from
    /// `program` without the rest of the dependency preload.
    ///
    /// `preload_dependency_program` does this too, but it also collects
    /// visibility, contracts, effects, and constructor tags — work the test
    /// runner does not want, since it compiles every module itself. Field
    /// order alone is what named-field desugaring needs from a module it does
    /// not own.
    /// Promote the effects this module declared into the preloaded set, so a
    /// later module's `with <Effect>` annotations and `handle` blocks resolve.
    ///
    /// A `.flxi` interface records the effect *rows* on signatures but not the
    /// effect *declarations* themselves, so an interface preload alone leaves
    /// an imported effect unknown. The run drivers avoid this by also calling
    /// `preload_dependency_program`, which walks the dependency AST; the test
    /// runner instead compiles every module through one `Compiler`, and
    /// `collect_effect_declarations` resets the registry from the preloaded set
    /// at the start of each compile. Without this promotion an effect declared
    /// in one module and used in another fails under `flux --test` with
    /// E405/E407 while compiling and running correctly — see
    /// KI-028.
    ///
    /// This is the same promotion the REPL performs between lines, for the same
    /// reason; call it *after* compiling each module.
    pub fn promote_effect_declarations(&mut self) {
        self.preloaded_effect_ops_registry = self.effect_ops_registry.clone();
        self.preloaded_effect_op_signatures = self.effect_op_signatures.clone();
    }

    pub fn preload_ctor_field_names_from_program(&mut self, program: &Program) {
        let (ctor_field_names, adt_variants) =
            crate::ast::desugar_named_fields::collect_named_field_metadata(program);
        for (ctor, fields) in ctor_field_names {
            self.preloaded_ctor_field_names.entry(ctor).or_insert(fields);
        }
        for (adt, variants) in adt_variants {
            self.preloaded_adt_variants.entry(adt).or_insert(variants);
        }
        self.preload_ctor_types_from_program(program);
    }

    /// Record the constructor field types of `program`'s public ADTs so a
    /// module compiled later in this run infers an application of one of its
    /// constructors as the ADT rather than as an unresolved type variable.
    ///
    /// [`Self::preload_module_interface`] does this from a cached `.flxi`, but
    /// a dependency compiled in the same run has no interface to read back —
    /// and the test runner compiles the whole graph through one `Compiler`
    /// with no interface step at all. Without this the KI-014 metadata reaches
    /// an importer only through a warm cache, so a payload bound by an
    /// imported constructor's pattern stays unresolved and forwarding it
    /// unchanged fails strict types with E430 (KI-022).
    fn preload_ctor_types_from_program(&mut self, program: &Program) {
        for (ctor, entry) in crate::compiler::module_interface::collect_dependency_ctor_types(
            program,
            &self.interner,
        ) {
            self.preloaded_ctor_types.entry(ctor).or_insert(entry);
        }
    }

    pub fn preload_dependency_program(&mut self, program: &Program) {
        let (ctor_field_names, adt_variants) =
            crate::ast::desugar_named_fields::collect_named_field_metadata(program);
        self.preloaded_ctor_field_names.extend(ctor_field_names);
        self.preloaded_adt_variants.extend(adt_variants);
        // Constructor field types, so an imported constructor infers as its ADT
        // rather than an unresolved variable. `preload_module_interface` does
        // this from a cached `.flxi`; a dependency compiled in this same run has
        // no interface to read back, so it seeds from the AST instead (KI-022).
        self.preload_ctor_types_from_program(program);
        self.collect_module_function_visibility(program);
        self.collect_module_adt_constructors(program);
        self.note_private_types(program);
        // Register dep ADT types so cross-module type references in function
        // signatures (e.g. `s: Flow.Async.Scope`) pass the unknown-type check.
        for statement in &program.statements {
            self.collect_dep_adt_definitions_from_stmt(statement);
        }
        self.collect_native_constructor_layouts(program);
        // Proposal 0161 B1: populate alias table before contract collection.
        self.collect_effect_aliases_for_contracts(program);
        self.collect_module_contracts(program);
        for statement in &program.statements {
            self.collect_effect_declarations_from_stmt(statement);
        }
        self.preloaded_effect_ops_registry = self.effect_ops_registry.clone();
        self.preloaded_effect_op_signatures = self.effect_op_signatures.clone();

        self.preload_dependency_class_metadata(program);
    }

    /// Learn the public types of `reachable`, the modules that `own` reaches
    /// only through its imports.
    ///
    /// @KI-344: `Mid.point()` can return a type of `Lib` that `own` never
    /// imports. A compiler that sees one module at a time then knows the
    /// type's name but not its fields.
    ///
    /// Call this after the imports are preloaded. Only types are taken, so no
    /// function comes into scope. Types are matched by name alone (KI-099), so
    /// one whose name or constructor also belongs to another type is left
    /// out: guessing could read the wrong field.
    pub fn preload_reachable_types(&mut self, own: &Program, reachable: &[&Program]) {
        let mut uses: HashMap<Symbol, usize> = HashMap::new();
        for program in std::iter::once(&own).chain(reachable) {
            for declared in data_declarations(&program.statements) {
                for name in declared.type_and_constructor_names() {
                    *uses.entry(name).or_default() += 1;
                }
            }
        }
        for program in reachable {
            let mut ctor_types = crate::compiler::module_interface::collect_dependency_ctor_types(
                program,
                &self.interner,
            );
            for declared in data_declarations(&program.statements) {
                let ambiguous = declared.type_and_constructor_names().iter().any(|name| {
                    uses[name] > 1
                        || self.preloaded_adt_registry.lookup_adt(*name).is_some()
                        || self.preloaded_adt_registry.lookup_constructor(*name).is_some()
                });
                if ambiguous || !declared.is_public {
                    continue;
                }
                let DataDeclaration { name, variants, .. } = declared;
                self.preloaded_adt_registry.register_adt(name, variants, &self.interner);
                self.preloaded_adt_variants
                    .insert(name, variants.iter().map(|variant| variant.name).collect());
                for variant in variants {
                    if let Some(fields) = &variant.field_names {
                        self.preloaded_ctor_field_names.insert(variant.name, fields.clone());
                    }
                    if let Some(entry) = ctor_types.remove(&variant.name) {
                        self.preloaded_ctor_types.insert(variant.name, entry);
                    }
                }
            }
        }
    }

    /// Learn the public classes and instances of `reachable`, the modules this
    /// one reaches only through its imports.
    ///
    /// @KI-353: `Mid.point()` can return a type of `Lib`, and `Mid.measure`
    /// can ask for a class of `Lib`, that this module never imports. The
    /// instances are found; the classes get no name here.
    ///
    /// Call this after the imports are preloaded.
    pub fn preload_reachable_instances(
        &mut self,
        reachable: &[&crate::types::module_interface::ModuleInterface],
    ) {
        let mut known = self.imported_public_classes.clone();
        let mut entries = std::mem::take(&mut self.pending_imported_public_instance_entries);
        for interface in reachable {
            let remap = interface.build_symbol_remap(&mut self.interner);
            for entry in &interface.public_classes {
                // An incomplete entry is reported where the class is imported.
                if let Ok(class) = imported_class_def_from_entry(entry, &remap, &mut self.interner)
                    && !known.contains_key(&class.class_id())
                {
                    known.insert(class.class_id(), class.clone());
                    self.reached_classes.push(class);
                }
            }
            entries.extend(
                interface
                    .public_instances
                    .iter()
                    .map(|entry| remap_public_instance_entry(entry, &remap)),
            );
            for (name, signature) in in_name_order(&interface.borrow_signatures) {
                if crate::types::class_env::is_generated_instance_method(name) {
                    let name = self.interner.intern(name);
                    self.imported_instance_method_borrow_signatures.insert(name, signature.clone());
                }
            }
        }
        for entry in entries {
            let Some(instance) = imported_instance_def_from_entry(
                &entry,
                &HashMap::new(),
                &mut self.interner,
                &known,
            ) else {
                self.pending_imported_public_instance_entries.push(entry);
                continue;
            };
            preload_imported_instance_schemes(
                &mut self.symbol_table,
                &mut self.preloaded_imported_globals,
                &mut self.imported_instance_method_schemes,
                &mut self.imported_instance_method_native_symbols,
                &instance,
                &known[&instance.class_id],
                &mut self.interner,
            );
            self.reached_instances.push(instance);
        }
    }

    /// Recover a dependency's public classes and instances from its AST.
    ///
    /// A no-cache build has no module interface to carry that metadata across
    /// the shared sequential compiler the runner uses, so downstream
    /// dictionary construction would otherwise see none of it.
    fn preload_dependency_class_metadata(&mut self, program: &Program) {
        // class/instance metadata across the shared sequential compiler used
        // by the runner. Recover that metadata from the dependency AST so
        // downstream dictionary construction remains available in the same
        // way as it is when an interface cache hit is present.
        let mut dependency_classes = crate::types::class_env::ClassEnv::new();
        dependency_classes.register_builtins(&mut self.interner);
        // Seed the classes already in scope. An instance context or superclass
        // names a class that may live in a *third* module — `Flow.Ord`'s
        // instances are `Eq<Int> => Ord<Int>`, and `Eq` is `Flow.Eq`'s. Without
        // this, resolution falls back to a module-less `ClassId` that matches
        // no instance, and the reconstructed instance can never be discharged.
        dependency_classes.classes.extend(self.imported_public_classes.clone());
        let _ = dependency_classes.collect_from_statements(&program.statements, &self.interner);
        dependency_classes.mark_own_comparisons(
            &program.statements,
            &self.imported_public_instances,
            &self.interner,
        );
        for (class_id, class_def) in dependency_classes.classes {
            if class_def.is_public {
                self.imported_public_classes.entry(class_id).or_insert(class_def);
            }
        }
        for instance in dependency_classes.instances {
            if instance.is_public
                && !self.imported_public_instances.iter().any(|existing| {
                    existing.class_id == instance.class_id
                        && existing.type_args.len() == instance.type_args.len()
                        && existing.type_args.iter().zip(instance.type_args.iter()).enumerate().all(
                            |(idx, (left, right))| {
                                // A same-named head from another module is a
                                // different type, so its instance is kept.
                                existing.head_module(idx) == instance.head_module(idx)
                                    && (left.structural_eq(right)
                                        || left.display_with(&self.interner)
                                            == right.display_with(&self.interner))
                            },
                        )
                })
            {
                self.imported_public_instances.push(instance);
            }
        }
        self.resolve_dangling_dependency_class_ids();
    }

    /// Re-resolve the class a preloaded instance context or superclass names,
    /// where it was resolved before that class had been preloaded.
    ///
    /// A dependency's statements are collected against the classes preloaded
    /// so far. One it reaches only through the class prelude, as `Flow.Monoid`
    /// reaches `Semigroup`, may not be among them yet, and resolution then
    /// falls back to a module-less `ClassId` that names no class: an instance
    /// with that context can never be used. Once the class is known, and only
    /// one class has the name, the reference is pointed at it. Every
    /// dependency is preloaded before a unit compiles, so the result does not
    /// depend on preload order.
    fn resolve_dangling_dependency_class_ids(&mut self) {
        let classes = &self.imported_public_classes;
        let resolve = |id: &mut crate::types::class_id::ClassId| {
            if !id.module.is_empty() || classes.contains_key(id) {
                return;
            }
            let mut named = classes.keys().filter(|candidate| candidate.name == id.name);
            if let (Some(found), None) = (named.next(), named.next()) {
                *id = *found;
            }
        };
        for instance in &mut self.imported_public_instances {
            instance.context_class_ids.iter_mut().for_each(resolve);
        }
        let mut superclass_fixes = Vec::new();
        for (class_id, class) in &self.imported_public_classes {
            let mut ids = class.superclass_class_ids.clone();
            ids.iter_mut().for_each(resolve);
            if ids != class.superclass_class_ids {
                superclass_fixes.push((*class_id, ids));
            }
        }
        for (class_id, ids) in superclass_fixes {
            if let Some(class) = self.imported_public_classes.get_mut(&class_id) {
                class.superclass_class_ids = ids;
            }
        }
    }

    /// The methods of the built-in classes' instances, by mangled name, each
    /// with its type and its native symbol, for the classes this unit doesn't
    /// import.
    ///
    /// A library module has those classes without an import, and a dictionary
    /// it passes names their methods. One whose symbol isn't known is compiled
    /// as `None`, so `List.sum` called `None` instead of `add`.
    fn unimported_instance_methods(
        &mut self,
    ) -> (HashMap<Symbol, Scheme>, HashMap<Symbol, String>) {
        let mut schemes = HashMap::new();
        let mut native_symbols = HashMap::new();
        for instance in &self.class_env.instances {
            let module = instance.instance_module.as_identifier();
            let is_prelude = module
                .and_then(|module| self.interner.try_resolve(module))
                .is_some_and(crate::shared::class_prelude::is_class_prelude_module);
            if !is_prelude || self.imported_public_classes.contains_key(&instance.class_id) {
                continue;
            }
            let Some(class) = self.class_env.lookup_class_by_id(instance.class_id) else {
                continue;
            };
            // Only the native table needs these: the VM declares a dictionary's
            // global by itself.
            preload_imported_instance_schemes(
                &mut SymbolTable::new(),
                &mut HashSet::new(),
                &mut schemes,
                &mut native_symbols,
                instance,
                class,
                &mut self.interner,
            );
        }
        (schemes, native_symbols)
    }

    pub fn build_native_extern_symbols(
        &mut self,
        program: &Program,
    ) -> HashMap<String, crate::lir::lower::ImportedNativeSymbol> {
        use crate::syntax::statement::{ImportExposing, Statement};

        fn collect_local_function_names(
            statements: &[Statement],
            out: &mut HashSet<String>,
            interner: &Interner,
        ) {
            for statement in statements {
                match statement {
                    Statement::Function { name, .. } => {
                        out.insert(interner.resolve(*name).to_string());
                    }
                    Statement::Module { body, .. } => {
                        collect_local_function_names(&body.statements, out, interner);
                    }
                    _ => {}
                }
            }
        }

        let mut import_bindings = self.collect_import_module_bindings(program);
        for (&alias, &target) in &self.import_aliases {
            import_bindings.insert(alias, target);
        }
        for &module in &self.imported_modules {
            import_bindings.entry(module).or_insert(module);
        }
        let mut symbols = HashMap::new();
        let flow_prefixes: &[&str] = FLOW_PRELUDE_MODULE_NAMES;
        let skip_flow_auto_expose: [(&str, &str); 0] = [];
        let mut local_function_names = HashSet::new();
        collect_local_function_names(
            &program.statements,
            &mut local_function_names,
            &self.interner,
        );

        for ((module_name, member_name), scheme) in &self.cached_member_schemes {
            let module = self.sym(*module_name);
            let member = self.sym(*member_name);
            if !flow_prefixes.contains(&module) || skip_flow_auto_expose.contains(&(module, member))
            {
                continue;
            }
            symbols.entry(member.to_string()).or_insert_with(|| {
                crate::lir::lower::ImportedNativeSymbol {
                    symbol: format!("flux_{}_{}", module.replace('.', "_"), member),
                    arity: self.native_function_arity(scheme),
                    is_value: self
                        .module_member_is_value
                        .get(&(*module_name, *member_name))
                        .copied()
                        .unwrap_or(false),
                    can_suspend: self.native_scheme_can_suspend(scheme),
                    is_pure: self.native_scheme_is_pure(scheme),
                    inline_read: self
                        .module_inline_reads
                        .get(&(*module_name, *member_name))
                        .copied(),
                }
            });
        }

        for (binding, target_module) in import_bindings {
            let binding_name = self.sym(binding);
            let target_name = self.sym(target_module);
            for ((module_name, member_name), scheme) in &self.cached_member_schemes {
                if *module_name != target_module {
                    continue;
                }
                let member = self.sym(*member_name);
                symbols.insert(
                    format!("{binding_name}.{member}"),
                    crate::lir::lower::ImportedNativeSymbol {
                        symbol: format!("flux_{}_{}", target_name.replace('.', "_"), member),
                        arity: self.native_function_arity(scheme),
                        is_value: self
                            .module_member_is_value
                            .get(&(*module_name, *member_name))
                            .copied()
                            .unwrap_or(false),
                        can_suspend: self.native_scheme_can_suspend(scheme),
                        is_pure: self.native_scheme_is_pure(scheme),
                        inline_read: self
                            .module_inline_reads
                            .get(&(*module_name, *member_name))
                            .copied(),
                    },
                );
            }

            for class_def in self.imported_public_classes.values() {
                if class_def.module.as_identifier() != Some(target_module) {
                    continue;
                }
                for method in &class_def.methods {
                    let member = self.sym(method.name);
                    symbols.entry(format!("{binding_name}.{member}")).or_insert_with(|| {
                        crate::lir::lower::ImportedNativeSymbol {
                            symbol: format!("flux_{}_{}", target_name.replace('.', "_"), member),
                            arity: method.arity,
                            is_value: false,
                            can_suspend: true,
                            is_pure: false,
                            inline_read: None,
                        }
                    });
                }
            }
        }

        for statement in &program.statements {
            let Statement::Import { name: module_name, except, exposing, .. } = statement else {
                continue;
            };

            if !except.is_empty() {
                for ((mod_name, member_name), scheme) in &self.cached_member_schemes {
                    if *mod_name != *module_name || except.contains(member_name) {
                        continue;
                    }
                    let member = self.sym(*member_name);
                    symbols.insert(
                        member.to_string(),
                        crate::lir::lower::ImportedNativeSymbol {
                            symbol: format!(
                                "flux_{}_{}",
                                self.sym(*module_name).replace('.', "_"),
                                member
                            ),
                            arity: self.native_function_arity(scheme),
                            is_value: self
                                .module_member_is_value
                                .get(&(*mod_name, *member_name))
                                .copied()
                                .unwrap_or(false),
                            can_suspend: self.native_scheme_can_suspend(scheme),
                            is_pure: self.native_scheme_is_pure(scheme),
                            inline_read: self
                                .module_inline_reads
                                .get(&(*mod_name, *member_name))
                                .copied(),
                        },
                    );
                }
                continue;
            }

            match exposing {
                ImportExposing::None => {}
                ImportExposing::All => {
                    for ((mod_name, member_name), scheme) in &self.cached_member_schemes {
                        if *mod_name == *module_name {
                            let member = self.sym(*member_name);
                            symbols.insert(
                                member.to_string(),
                                crate::lir::lower::ImportedNativeSymbol {
                                    symbol: format!(
                                        "flux_{}_{}",
                                        self.sym(*module_name).replace('.', "_"),
                                        member
                                    ),
                                    arity: self.native_function_arity(scheme),
                                    is_value: self
                                        .module_member_is_value
                                        .get(&(*mod_name, *member_name))
                                        .copied()
                                        .unwrap_or(false),
                                    can_suspend: self.native_scheme_can_suspend(scheme),
                                    is_pure: self.native_scheme_is_pure(scheme),
                                    inline_read: self
                                        .module_inline_reads
                                        .get(&(*mod_name, *member_name))
                                        .copied(),
                                },
                            );
                        }
                    }
                    for class_def in self.imported_public_classes.values() {
                        if class_def.module.as_identifier() != Some(*module_name) {
                            continue;
                        }
                        for method in &class_def.methods {
                            let member = self.sym(method.name);
                            symbols.entry(member.to_string()).or_insert_with(|| {
                                crate::lir::lower::ImportedNativeSymbol {
                                    symbol: format!(
                                        "flux_{}_{}",
                                        self.sym(*module_name).replace('.', "_"),
                                        member
                                    ),
                                    arity: method.arity,
                                    is_value: false,
                                    can_suspend: true,
                                    is_pure: false,
                                    inline_read: None,
                                }
                            });
                        }
                    }
                }
                ImportExposing::Names(names) => {
                    for member_name in names {
                        let member = self.sym(*member_name);
                        if let Some(scheme) =
                            self.cached_member_schemes.get(&(*module_name, *member_name))
                        {
                            symbols.insert(
                                member.to_string(),
                                crate::lir::lower::ImportedNativeSymbol {
                                    symbol: format!(
                                        "flux_{}_{}",
                                        self.sym(*module_name).replace('.', "_"),
                                        member
                                    ),
                                    arity: self.native_function_arity(scheme),
                                    is_value: self
                                        .module_member_is_value
                                        .get(&(*module_name, *member_name))
                                        .copied()
                                        .unwrap_or(false),
                                    can_suspend: self.native_scheme_can_suspend(scheme),
                                    is_pure: self.native_scheme_is_pure(scheme),
                                    inline_read: self
                                        .module_inline_reads
                                        .get(&(*module_name, *member_name))
                                        .copied(),
                                },
                            );
                        }
                        for class_def in self.imported_public_classes.values() {
                            if class_def.module.as_identifier() != Some(*module_name) {
                                continue;
                            }
                            for method in &class_def.methods {
                                if method.name != *member_name {
                                    continue;
                                }
                                symbols.entry(member.to_string()).or_insert_with(|| {
                                    crate::lir::lower::ImportedNativeSymbol {
                                        symbol: format!(
                                            "flux_{}_{}",
                                            self.sym(*module_name).replace('.', "_"),
                                            member
                                        ),
                                        arity: method.arity,
                                        is_value: false,
                                        can_suspend: true,
                                        is_pure: false,
                                        inline_read: None,
                                    }
                                });
                            }
                        }
                    }
                }
            }
        }

        let (class_schemes, class_symbols) = self.unimported_instance_methods();
        for (&name, scheme) in self.imported_instance_method_schemes.iter().chain(&class_schemes) {
            let mangled = self.sym(name);
            if local_function_names.contains(mangled) {
                continue;
            }
            let native_symbol = self
                .imported_instance_method_native_symbols
                .get(&name)
                .or_else(|| class_symbols.get(&name))
                .cloned()
                .unwrap_or_else(|| format!("flux_{mangled}"));
            symbols.entry(mangled.to_string()).or_insert_with(|| {
                crate::lir::lower::ImportedNativeSymbol {
                    symbol: native_symbol,
                    arity: self.native_function_arity(scheme),
                    is_value: false,
                    can_suspend: self.native_scheme_can_suspend(scheme),
                    is_pure: self.native_scheme_is_pure(scheme),
                    inline_read: None,
                }
            });
        }

        symbols
    }

    pub fn build_preloaded_borrow_registry(&self, program: &Program) -> BorrowRegistry {
        use crate::syntax::statement::ImportExposing;

        let import_bindings = self.collect_import_module_bindings(program);
        let mut registry = BorrowRegistry::default();

        // @KI-194: dispatch calls an imported instance method by its mangled
        // name whatever the import exposes, and the name carries its module.
        for (&name, signature) in &self.imported_instance_method_borrow_signatures {
            registry.by_name.insert(name, signature.clone());
        }

        for (binding, target_module) in import_bindings {
            for ((mod_name, member), signature) in &self.cached_member_borrow_signatures {
                if *mod_name != target_module {
                    continue;
                }
                registry.by_member_access.insert((binding, *member), signature.clone());
            }
        }

        for stmt in &program.statements {
            let Statement::Import { name: module_name, except, exposing, .. } = stmt else {
                continue;
            };

            if !except.is_empty() {
                for ((mod_name, member), signature) in &self.cached_member_borrow_signatures {
                    if *mod_name == *module_name && !except.contains(member) {
                        registry.by_name.insert(*member, signature.clone());
                    }
                }
                continue;
            }

            match exposing {
                ImportExposing::None => {}
                ImportExposing::All => {
                    for ((mod_name, member), signature) in &self.cached_member_borrow_signatures {
                        if *mod_name == *module_name {
                            registry.by_name.insert(*member, signature.clone());
                        }
                    }
                }
                ImportExposing::Names(names) => {
                    for member in names {
                        if let Some(signature) =
                            self.cached_member_borrow_signatures.get(&(*module_name, *member))
                        {
                            registry.by_name.insert(*member, signature.clone());
                        }
                    }
                }
            }
        }

        registry
    }

    pub(super) fn boxed(diag: Diagnostic) -> Box<Diagnostic> {
        Box::new(diag)
    }

    fn collect_adt_definitions(&mut self, program: &Program) {
        self.adt_registry = AdtRegistry::new();
        self.field_registry = FieldRegistry::new();
        self.adt_contract_specs.clear();
        for statement in &program.statements {
            self.collect_adt_definitions_from_stmt(statement, None);
        }
        // Accumulate this module's ADT types into the preloaded registry so
        // that later compilations in the same Compiler session (e.g. snapshot
        // test loops that call `compile` per module) can reference them in
        // function-signature type checks.
        for statement in &program.statements {
            self.collect_dep_adt_definitions_from_stmt(statement);
        }
    }

    fn collect_dep_adt_definitions_from_stmt(&mut self, statement: &Statement) {
        match statement {
            Statement::Data { name, variants, .. } => {
                self.preloaded_adt_registry.register_adt(*name, variants, &self.interner);
            }
            Statement::Module { body, .. } => {
                for stmt in &body.statements {
                    self.collect_dep_adt_definitions_from_stmt(stmt);
                }
            }
            _ => {}
        }
    }

    fn collect_adt_definitions_from_stmt(
        &mut self,
        statement: &Statement,
        module_name: Option<Symbol>,
    ) {
        match statement {
            Statement::Data { name, type_params, variants, .. } => {
                self.adt_registry.register_adt(*name, variants, &self.interner);
                self.field_registry.register_adt(*name, variants);
                self.adt_contract_specs.insert(
                    *name,
                    AdtContractSpec {
                        module_name,
                        type_name: *name,
                        type_params: type_params.clone(),
                        constructors: variants
                            .iter()
                            .map(|variant| AdtConstructorContractSpec {
                                name: variant.name,
                                fields: variant.fields.clone(),
                            })
                            .collect(),
                    },
                );
            }
            Statement::Module { name, body, .. } => {
                for statement in &body.statements {
                    self.collect_adt_definitions_from_stmt(statement, Some(*name));
                }
            }
            _ => {}
        }
    }

    fn collect_effect_declarations(&mut self, program: &Program) {
        self.effect_ops_registry = self.preloaded_effect_ops_registry.clone();
        self.effect_op_signatures = self.preloaded_effect_op_signatures.clone();
        self.seed_builtin_effect_operations();
        for statement in &program.statements {
            self.collect_effect_declarations_from_stmt(statement);
        }
        // REPL (0176): promote this line's user effects into the preloaded set so
        // a later line's `with` / `perform` / `handle` resolves them, instead of
        // resetting back to the prelude-only set each compile (E407 across lines).
        // A failed line is rolled back wholesale by the engine (a pre-line clone
        // of the compiler), which discards these promotions too.
        if self.repl_mode {
            self.preloaded_effect_ops_registry = self.effect_ops_registry.clone();
            self.preloaded_effect_op_signatures = self.effect_op_signatures.clone();
        }
    }

    /// Proposal 0161 B1: scan only for `Statement::EffectAlias` and populate
    /// `effect_row_aliases`. Runs early in `phase_collection` (before
    /// contract collection) so downstream contract consumers see the same
    /// expanded rows as the later AST-level expansion pass will produce.
    pub(in crate::compiler) fn collect_effect_aliases_for_contracts(&mut self, program: &Program) {
        self.effect_row_aliases.clear();
        self.seed_builtin_effect_aliases();
        for statement in &program.statements {
            self.collect_effect_aliases_for_contracts_from_stmt(statement);
        }
    }

    fn collect_effect_aliases_for_contracts_from_stmt(&mut self, statement: &Statement) {
        match statement {
            Statement::EffectAlias { name, expansion, .. } => {
                // Expand the RHS against already-collected aliases (including
                // the builtin `IO`/`Time` seeds) so transitive references are
                // fully decomposed at insert time. The AST expansion pass is
                // single-pass, so aliases must already be closed when stored.
                let expanded = expansion.expand_aliases(&self.effect_row_aliases);
                self.effect_row_aliases.insert(*name, expanded);
            }
            Statement::Module { body, .. } => {
                for nested in &body.statements {
                    self.collect_effect_aliases_for_contracts_from_stmt(nested);
                }
            }
            _ => {}
        }
    }

    pub(in crate::compiler) fn collect_transparent_type_aliases(&mut self, program: &Program) {
        self.transparent_type_aliases.clear();
        for statement in &program.statements {
            self.collect_transparent_type_aliases_from_stmt(statement);
        }
    }

    fn collect_transparent_type_aliases_from_stmt(&mut self, statement: &Statement) {
        match statement {
            Statement::TypeAlias(alias) => {
                self.validate_transparent_type_alias(alias);
                self.transparent_type_aliases.insert(alias.name, alias.clone());
            }
            Statement::Module { body, .. } => {
                for nested in &body.statements {
                    self.collect_transparent_type_aliases_from_stmt(nested);
                }
            }
            _ => {}
        }
    }

    fn validate_transparent_type_alias(&mut self, alias: &TypeAliasDecl) {
        let mut seen = HashSet::new();
        for param in &alias.params {
            if !seen.insert(*param) {
                self.errors.push(Diagnostic::make_error_dynamic(
                    "E308",
                    "Duplicate Type Alias Parameter",
                    ErrorType::Compiler,
                    "Type alias parameters must be unique.",
                    None,
                    self.file_path.clone(),
                    alias.span,
                ));
            }
        }

        let used = type_expr_named_symbols(&alias.body);
        for param in &alias.params {
            if !used.contains(param) {
                self.errors.push(Diagnostic::make_error_dynamic(
                    "E308",
                    "Phantom Type Alias Parameter",
                    ErrorType::Compiler,
                    "Transparent type aliases cannot declare unused type parameters.",
                    Some("Remove the parameter or use a nominal `data` type.".to_string()),
                    self.file_path.clone(),
                    alias.span,
                ));
            }
        }
    }

    fn collect_effect_declarations_from_stmt(&mut self, statement: &Statement) {
        match statement {
            Statement::EffectDecl { name, ops, .. } => {
                self.user_declared_effect_names.insert(*name);
                let entry = self.effect_ops_registry.entry(*name).or_default();
                entry.clear();
                self.effect_op_signatures.retain(|(effect, _), _| *effect != *name);
                for op in ops {
                    entry.insert(op.name);
                    self.effect_op_signatures.insert(
                        (*name, op.name),
                        build_effect_op_scheme(&self.interner, &op.type_expr),
                    );
                }
            }
            // Proposal 0161 B1/B3: capture `alias Name = <E1 | E2 | ...>` and
            // pre-expand its RHS against existing aliases (including builtin
            // `IO`/`Time` seeds) so later references see a fully decomposed row.
            Statement::EffectAlias { name, expansion, .. } => {
                let expanded = expansion.expand_aliases(&self.effect_row_aliases);
                self.effect_row_aliases.insert(*name, expanded);
            }
            Statement::Module { body, .. } => {
                for nested in &body.statements {
                    self.collect_effect_declarations_from_stmt(nested);
                }
            }
            _ => {}
        }
    }

    /// Proposal 0161 Phase 1: seed `effect_row_aliases` with the builtin
    /// `IO = <Console | FileSystem | Stdin>` and `Time = <Clock>` aliases so
    /// every module — entry file or library — sees the same decomposition
    /// without needing to write the alias explicitly. User-written aliases
    /// with the same name (processed afterward) will override these seeds.
    ///
    /// The canonical user-facing spec for these labels and aliases lives in
    /// `lib/Flow/Effects.flx`. That file is documentation only — the seed
    /// here is the operational source of truth. A future phase may flip the
    /// authority by parsing `Effects.flx` and deriving the seed from it.
    ///
    /// Called after every `effect_row_aliases.clear()` so that user code that
    /// writes `with IO` (and `with Time`) is uniformly expanded before
    /// downstream phases see it.
    pub(in crate::compiler) fn seed_builtin_effect_aliases(&mut self) {
        use crate::diagnostics::position::Span;
        use crate::syntax::builtin_effects as be;
        use crate::syntax::effect_expr::EffectExpr;

        let span = Span::default();
        let console_sym = self.interner.intern(be::CONSOLE);
        let filesystem_sym = self.interner.intern(be::FILESYSTEM);
        let stdin_sym = self.interner.intern(be::STDIN);
        let env_sym = self.interner.intern(be::ENV);
        let process_sym = self.interner.intern(be::PROCESS);
        let clock_sym = self.interner.intern(be::CLOCK);
        let io_sym = self.interner.intern(be::IO);
        let time_sym = self.interner.intern(be::TIME);

        let named = |name| EffectExpr::Named { name, span };
        let add = |l, r| EffectExpr::Add { left: Box::new(l), right: Box::new(r), span };

        // IO = <Console | FileSystem | Stdin | Env | Process>
        let io_expansion = add(
            add(
                add(add(named(console_sym), named(filesystem_sym)), named(stdin_sym)),
                named(env_sym),
            ),
            named(process_sym),
        );
        self.effect_row_aliases.entry(io_sym).or_insert(io_expansion);
        self.effect_row_aliases.entry(time_sym).or_insert(named(clock_sym));

        // Async alias (Proposal 0174 Phase 1b):
        //   Async = <Suspend | Fork | GetContext | AsyncFail>
        let suspend_sym = self.interner.intern(be::SUSPEND);
        let fork_sym = self.interner.intern(be::FORK);
        let get_context_sym = self.interner.intern(be::GET_CONTEXT);
        let async_fail_sym = self.interner.intern(be::ASYNC_FAIL);
        let async_sym = self.interner.intern(be::ASYNC);

        let async_expansion = add(
            add(add(named(suspend_sym), named(fork_sym)), named(get_context_sym)),
            named(async_fail_sym),
        );
        self.effect_row_aliases.entry(async_sym).or_insert(async_expansion);
    }

    pub(in crate::compiler) fn seed_builtin_effect_operations(&mut self) {
        use crate::syntax::builtin_effects as be;
        use crate::types::type_constructor::TypeConstructor as TC;

        let user_declared: HashSet<Symbol> = self.user_declared_effect_names.clone();
        let mut add_op = |effect: &str, op: &str, scheme: Scheme| {
            let effect = self.interner.intern(effect);
            // If a user `effect E { ... }` declaration shares this builtin's
            // name, the user's declaration is authoritative — don't merge our
            // builtin op set into theirs (it would falsely require the user's
            // `handle` blocks to cover ops the user never declared).
            if user_declared.contains(&effect) {
                return;
            }
            let op = self.interner.intern(op);
            self.effect_ops_registry.entry(effect).or_default().insert(op);
            self.effect_op_signatures.entry((effect, op)).or_insert(scheme);
        };

        let unit = || InferType::Con(TC::Unit);
        let string = || InferType::Con(TC::String);
        let int = || InferType::Con(TC::Int);
        let array_string = || InferType::App(TC::Array, vec![InferType::Con(TC::String)]);
        let pure = InferEffectRow::closed_empty();
        let poly_print = || Scheme {
            forall: vec![9000],
            constraints: vec![],
            infer_type: InferType::Fun(vec![InferType::Var(9000)], Box::new(unit()), pure.clone()),
        };
        let mono = |params: Vec<InferType>, ret: InferType| Scheme {
            forall: vec![],
            constraints: vec![],
            infer_type: InferType::Fun(params, Box::new(ret), pure.clone()),
        };

        add_op(be::CONSOLE, "print", poly_print());
        add_op(be::CONSOLE, "println", poly_print());
        add_op(be::FILESYSTEM, "read_file", mono(vec![string()], string()));
        add_op(be::FILESYSTEM, "read_lines", mono(vec![string()], array_string()));
        add_op(be::FILESYSTEM, "write_file", mono(vec![string(), string()], unit()));
        add_op(be::STDIN, "read_stdin", mono(vec![], string()));
        add_op(be::ENV, "env_var", mono(vec![string()], string()));
        add_op(be::ENV, "env_args", mono(vec![], array_string()));
        add_op(be::ENV, "env_cwd", mono(vec![], string()));
        add_op(be::ENV, "env_home_dir", mono(vec![], string()));
        add_op(be::PROCESS, "proc_run", mono(vec![string(), array_string()], string()));
        add_op(be::CLOCK, "clock_now", mono(vec![], int()));
        add_op(be::CLOCK, "now_ms", mono(vec![], int()));
        // Debug effect: single low-level `trace` operation takes a
        // pre-formatted String and returns Unit. User-facing `debug`,
        // `debug_labeled`, and `debug_with` wrappers in `Flow.Debug`
        // apply `show()` / label formatting / user formatters before
        // performing this operation. Output goes to stderr via the
        // DebugTrace primop.
        add_op(be::DEBUG, "trace", mono(vec![string()], unit()));

        // Async seam labels (Proposal 0174 Phase 1b).
        // Registered as phantom labels so the type-checker accepts `with Async`
        // annotations. Operations are seeded in later slices once the fiber
        // scheduler implementation lands.
        // Registering with an empty op set is sufficient for the row alias to
        // expand correctly and for drift tests to pass.
        let _ = &add_op; // suppress unused-variable hint if no ops are added below
        // (The add_op closure registers into effect_ops_registry on first call;
        //  we touch each label to ensure it appears in the registry even with
        //  zero operations, matching the phantom-label pattern used by Random/NonDet.)
        for label in [be::SUSPEND, be::FORK, be::GET_CONTEXT, be::ASYNC_FAIL] {
            let label_sym = self.interner.intern(label);
            if !user_declared.contains(&label_sym) {
                self.effect_ops_registry.entry(label_sym).or_default();
            }
        }
    }

    pub(in crate::compiler) fn collect_class_declarations(&mut self, program: &Program) {
        let diagnostics = self.collect_class_declarations_diagnostics(program);
        // E453 (sealed-instance violation) and the Proposal 0179 Stage 1 kind
        // codes are hard errors.
        //
        // Every diagnostic the class environment reports is now an error.
        // E440-E443 and E446-E451 were routed here as warnings; several were
        // *also* reported by a later pipeline stage, so those programs did
        // exit 1, but anything reading this partition's own answer — the LSP
        // path, and the fixture snapshots, which stop after
        // `Compiler::compile` — saw a program that had merely warned.
        //
        // Promoting them was once blocked on built-in shadowing (a user
        // `class Eq<a>` declaring only `eq` failed E440 and E442 against the
        // Rust-registered built-in), which Stage 8 removed by moving the
        // standard classes into `lib/Flow/*.flx`.
        //
        // E449 (orphan instance) is the exception and stays a warning. Its
        // rule — an instance is legal only where its class or its head type is
        // local — makes `public instance Tagger<Int>` in a module that merely
        // imports `Tagger` an orphan, and
        // `imported_public_class_with_downstream_public_instance_runs_end_to_end`
        // asserts that exact program runs. Whether Flux forbids orphans
        // outright is a language decision, not a demotion to undo here.
        //
        // Proposal 0179 Stage 5 adds E445 (missing superclass instance) and
        // E477 (superclass cycle). Neither is caught by the built-in-shadowing
        // problem above: the built-in classes declare no superclasses, so both
        // can only fire on a hierarchy the user wrote.
        //
        // Stage 6 adds E479-E483 for associated types, which are new syntax:
        // no built-in class declares one, so none of them can fire on a class
        // the user did not write either.
        //
        // Stage 7 adds E486 (underivable class). It fires on a `deriving`
        // clause, which is always written by the user, so the built-in
        // shadowing problem cannot reach it.
        let (errors, warnings): (Vec<_>, Vec<_>) = diagnostics.into_iter().partition(|diag| {
            matches!(
                diag.code(),
                Some(
                    "E440"
                        | "E441"
                        | "E442"
                        | "E443"
                        | "E445"
                        | "E446"
                        | "E447"
                        | "E448"
                        | "E450"
                        | "E451"
                        | "E455"
                        | "E453"
                        | "E472"
                        | "E473"
                        | "E474"
                        | "E475"
                        | "E477"
                        | "E479"
                        | "E480"
                        | "E481"
                        | "E482"
                        | "E483"
                        | "E484"
                        | "E486"
                )
            )
        });
        self.errors.extend(errors);
        self.warnings.extend(warnings);
    }

    /// Build `class_env` from the program and return the class/instance
    /// validation diagnostics, *without* routing them into `self.errors` /
    /// `self.warnings`. The pipeline path ([`collect_class_declarations`])
    /// wraps this and does the routing; the LSP path
    /// ([`collect_classes_for_lsp`](Self::collect_classes_for_lsp)) wants the
    /// diagnostics back so it can publish a chosen subset as squiggles.
    /// Whether `program` is one of the modules that declares the standard
    /// class hierarchy, and so must not have it registered underneath.
    fn is_class_prelude_module(&self, program: &Program) -> bool {
        program.statements.iter().any(|stmt| {
            matches!(stmt, Statement::Module { name, .. }
                if self
                    .interner
                    .try_resolve(*name)
                    .is_some_and(crate::shared::class_prelude::is_class_prelude_module))
        })
    }

    pub(in crate::compiler) fn collect_class_declarations_diagnostics(
        &mut self,
        program: &Program,
    ) -> Vec<Diagnostic> {
        // Register the built-in classes first so that `deriving` clauses in
        // the program can reference them (`Sendable`).
        let mut env = crate::types::class_env::ClassEnv::new();
        env.register_builtins(&mut self.interner);
        env.classes.extend(self.imported_public_classes.clone());
        // The standard hierarchy is Flux source since Proposal 0179 Stage 8,
        // and every module needs it: `==` emits an `Eq` obligation only when a
        // class named `Eq` is in the environment, and emits nothing otherwise
        // (E487 now reports that rather than letting it pass).
        //
        // A program compiled through the driver imports the class modules and
        // has them here already; a dependency module, the REPL's seed, the LSP
        // and unit tests that build a `Compiler` directly have no import step.
        // The call is idempotent per class, so a module holding some of them
        // keeps those and gains the rest rather than declaring one twice
        // (E440 / E443). The class modules themselves are skipped entirely,
        // since a module cannot re-declare what it is defining.
        if !self.is_class_prelude_module(program) {
            let prelude_diagnostics = env.register_prelude_classes(&mut self.interner);
            debug_assert!(
                prelude_diagnostics.is_empty(),
                "the class prelude must collect cleanly: {prelude_diagnostics:?}"
            );
        }
        for class in &self.reached_classes {
            env.add_reached_class(class.clone());
        }
        // REPL (0176): snapshot what's already in scope (builtins + earlier
        // session/imported classes, and the imported instances about to be
        // merged) so we can capture *only* this line's new declarations below.
        let classes_before: Option<HashSet<crate::types::class_id::ClassId>> =
            self.repl_mode.then(|| env.classes.keys().copied().collect());
        let instances_before = env.instances.len();
        // Superclass evidence is checked after the imported instances are
        // merged below: `Ord`'s `Eq` evidence lives in `Flow.Eq`, and a
        // check run here would not yet see it (E445 on every edge).
        let mut diagnostics = env.collect_from_statements_with(
            &program.statements,
            &self.interner,
            crate::types::class_env::SuperclassCheck::Deferred,
        );
        // This module's own instances, before the imported ones are appended.
        let local_instances = instances_before..env.instances.len();
        // REPL: promote this line's own `class` / `instance` declarations into the
        // imported set so a later line resolves them, instead of rebuilding from
        // the prelude/import set each compile (E004 across lines). Captured before
        // the imported-instance merge so earlier lines' state isn't re-captured;
        // a failed line is rolled back wholesale by the engine.
        if let Some(classes_before) = classes_before {
            for (id, def) in &env.classes {
                if !classes_before.contains(id) {
                    self.imported_public_classes.insert(*id, def.clone());
                }
            }
            for instance in &env.instances[instances_before..] {
                self.imported_public_instances.push(instance.clone());
            }
        }
        merge_imported_public_instances(
            &mut env,
            &self.imported_public_instances,
            &mut self.warnings,
            &self.interner,
        );
        // The class prelude is registered from its source, so its instances
        // may be here already.
        let reached: Vec<_> = self
            .reached_instances
            .iter()
            .filter(|instance| {
                !env.instances.iter().any(|existing| {
                    existing.class_id == instance.class_id
                        && existing.instance_module == instance.instance_module
                        && existing.has_same_head(&instance.type_args, &instance.head_modules)
                })
            })
            .cloned()
            .collect();
        merge_imported_public_instances(&mut env, &reached, &mut self.warnings, &self.interner);
        env.mark_own_comparisons(&program.statements, &[], &self.interner);
        diagnostics.extend(validate_imported_associated_types(
            &self.imported_public_classes,
            &self.imported_public_instances,
            &self.interner,
        ));
        // Deferred from `collect_from_statements_with` above: the instance set
        // is complete only now that the imported ones are in. Only this
        // module's instances are judged — an imported one was checked in the
        // module that declared it, where its evidence was in scope.
        diagnostics
            .extend(env.validate_superclass_obligations_for(local_instances, &self.interner));
        self.class_env = env;
        let kind_env = crate::types::kind_check::KindEnv::from_program(
            program,
            &self.class_env,
            &mut self.interner,
        );
        diagnostics.extend(kind_env.validate_program(program, &self.class_env, &self.interner));
        diagnostics
    }

    /// The default effects that functions of already-compiled modules
    /// declare, so the entry-handler wrap sees through a call to one
    /// (KI-139).
    fn imported_default_effects(&self) -> HashMap<Identifier, HashSet<&'static str>> {
        crate::ast::route_effectful_primops::default_effects_of_functions(
            self.module_contracts
                .iter()
                .map(|(key, contract)| (key.function_name, contract.effects.as_slice())),
            &self.interner,
        )
    }

    fn collect_module_contracts(&mut self, program: &Program) {
        for statement in &program.statements {
            self.collect_contracts_from_statement(statement, None);
        }
    }

    fn collect_module_function_visibility(&mut self, program: &Program) {
        for statement in &program.statements {
            self.collect_module_function_visibility_from_statement(statement, None);
        }
    }

    /// Record `program`'s private types, so that a read of one's field from
    /// another module is reported as that.
    ///
    /// @KI-342: a value can come through a module in between, so this takes
    /// every module of the build, not only the ones imported by name.
    pub fn note_private_types(&mut self, program: &Program) {
        self.private_types.record(program, &self.interner);
    }

    fn collect_module_adt_constructors(&mut self, program: &Program) {
        for statement in &program.statements {
            self.collect_module_adt_constructors_from_statement(statement, None);
        }
    }

    /// Records the constructors `program` declares, before anything compiles.
    /// A native build calls it for every module, since a module compiled on its
    /// own sees only the constructors it preloads.
    pub fn note_native_constructors(&mut self, program: &Program) {
        self.collect_native_constructor_layouts(program);
    }

    fn collect_native_constructor_layouts(&mut self, program: &Program) {
        for statement in &program.statements {
            self.collect_native_constructor_layouts_from_statement(statement);
        }
    }

    fn collect_module_adt_constructors_from_statement(
        &mut self,
        statement: &Statement,
        module_name: Option<Symbol>,
    ) {
        match statement {
            Statement::Data { name, is_public, variants, .. } => {
                if let Some(module_name) = module_name {
                    self.module_adt_visibility.insert((module_name, *name), *is_public);
                    for variant in variants {
                        self.module_adt_constructors.insert((module_name, variant.name), *name);
                        if let Some(short) =
                            self.sym(variant.name).rsplit('.').next().map(ToOwned::to_owned)
                        {
                            let short_sym = self.interner.intern(short.as_str());
                            self.module_adt_constructors.insert((module_name, short_sym), *name);
                        }
                    }
                }
            }
            Statement::Module { name, body, .. } => {
                for nested in &body.statements {
                    self.collect_module_adt_constructors_from_statement(nested, Some(*name));
                }
            }
            _ => {}
        }
    }

    fn collect_native_constructor_layouts_from_statement(&mut self, statement: &Statement) {
        match statement {
            Statement::Data { type_params, variants, .. } => {
                let siblings: Vec<(Symbol, &str)> = variants
                    .iter()
                    .map(|variant| (variant.name, self.interner.resolve(variant.name)))
                    .collect();
                crate::lir::tags::record_byte_tags(&mut self.native_byte_tags, &siblings);
                for variant in variants {
                    let raw =
                        crate::core::raw_float_fields(&variant.fields, type_params, &self.interner);
                    crate::core::record_raw_float_fields(
                        &mut self.native_constructor_raw,
                        variant.name,
                        raw,
                    );
                }
            }
            Statement::Module { body, .. } => {
                for nested in &body.statements {
                    self.collect_native_constructor_layouts_from_statement(nested);
                }
            }
            _ => {}
        }
    }

    fn collect_module_function_visibility_from_statement(
        &mut self,
        statement: &Statement,
        module_name: Option<Symbol>,
    ) {
        match statement {
            Statement::Function { is_public, name, .. } => {
                if let Some(module_name) = module_name {
                    self.module_function_visibility.insert((module_name, *name), *is_public);
                    self.module_member_is_value.insert((module_name, *name), false);
                }
            }
            Statement::Let { is_public, name, .. } => {
                if let Some(module_name) = module_name {
                    self.module_function_visibility.insert((module_name, *name), *is_public);
                    self.module_member_is_value.insert((module_name, *name), true);
                }
            }
            Statement::Module { name, body, .. } => {
                for nested in &body.statements {
                    self.collect_module_function_visibility_from_statement(nested, Some(*name));
                }
            }
            _ => {}
        }
    }

    fn collect_contracts_from_statement(
        &mut self,
        statement: &Statement,
        module_name: Option<Symbol>,
    ) {
        match statement {
            Statement::Function {
                is_public: _,
                name,
                type_params,
                parameters,
                parameter_types,
                return_type,
                effects,
                ..
            } => {
                let has_annotations = parameter_types.iter().any(Option::is_some)
                    || return_type.is_some()
                    || !effects.is_empty();

                if has_annotations {
                    // Proposal 0161 B1: contracts live past the AST expansion
                    // pass, so eagerly resolve effect-row aliases on the
                    // captured effect list. This keeps contract consumers
                    // (E400, E406) seeing the same decomposed row the AST
                    // gets rewritten to post-expansion.
                    let expanded_effects: Vec<crate::syntax::effect_expr::EffectExpr> = effects
                        .iter()
                        .map(|e| e.expand_aliases(&self.effect_row_aliases))
                        .collect();
                    // The same reasoning covers a row nested inside an
                    // annotation: `fn consume(s: () -> Int with Async)` keeps
                    // `Async` as a single atom otherwise, while the argument's
                    // own contract is decomposed, and the row solver reports
                    // the two as disjoint (E422). See KI-094.
                    //
                    // @KI-407: type aliases first, as one may stand for a
                    // function type. The expansion pass reports a bad one.
                    let expand = |ty: &TypeExpr| {
                        let mut ty = ty.clone();
                        crate::ast::expand_type_aliases::expand_type(
                            &mut ty,
                            &self.transparent_type_aliases,
                            "",
                            &mut Vec::new(),
                        );
                        crate::ast::expand_effect_aliases::expand_type_effect_aliases(
                            &mut ty,
                            &self.effect_row_aliases,
                        );
                        ty
                    };
                    let expanded_params: Vec<Option<TypeExpr>> =
                        parameter_types.iter().map(|ty| ty.as_ref().map(expand)).collect();
                    let expanded_ret = return_type.as_ref().map(expand);
                    self.module_contracts.insert(
                        ContractKey { module_name, function_name: *name, arity: parameters.len() },
                        FnContract {
                            type_params: Statement::function_type_param_names(type_params),
                            params: expanded_params,
                            ret: expanded_ret,
                            effects: expanded_effects,
                        },
                    );
                }
            }
            Statement::Module { name, body, .. } => {
                for nested in &body.statements {
                    self.collect_contracts_from_statement(nested, Some(*name));
                }
            }
            _ => {}
        }
    }

    fn collect_import_module_bindings(&self, program: &Program) -> HashMap<Symbol, Symbol> {
        let mut bindings = HashMap::new();
        for statement in &program.statements {
            let Statement::Import { name, alias, .. } = statement else {
                continue;
            };
            let binding = alias.unwrap_or(*name);
            bindings.insert(binding, *name);
        }
        bindings
    }

    fn task_spawn_import_metadata(&mut self, program: &Program) -> (HashSet<Symbol>, bool) {
        use crate::syntax::statement::ImportExposing;

        let flow_task = self.interner.intern("Flow.Task");
        let spawn = self.interner.intern("spawn");
        let mut task_module_bindings = HashSet::new();
        let mut task_spawn_exposed = false;

        for statement in &program.statements {
            let Statement::Import { name, alias, exposing, except, .. } = statement else {
                continue;
            };
            if *name != flow_task {
                continue;
            }

            task_module_bindings.insert(alias.unwrap_or(*name));
            task_spawn_exposed = match exposing {
                ImportExposing::All => !except.contains(&spawn),
                ImportExposing::Names(names) => names.contains(&spawn),
                ImportExposing::None => !except.is_empty() && !except.contains(&spawn),
            };
        }

        (task_module_bindings, task_spawn_exposed)
    }

    fn scheme_from_contract(contract: &FnContract, interner: &Interner) -> Option<Scheme> {
        // For HM member lookup we require a complete typed signature.
        if contract.params.iter().any(|p| p.is_none()) || contract.ret.is_none() {
            return None;
        }

        let mut next_var: TypeVarId = 0;
        let mut tp_map = HashMap::new();
        let mut row_var_env: HashMap<Symbol, TypeVarId> = HashMap::new();
        for type_param in &contract.type_params {
            tp_map.insert(*type_param, next_var);
            next_var = next_var.saturating_add(1);
        }

        let mut param_tys = Vec::with_capacity(contract.params.len());
        for param in &contract.params {
            let ty_expr = param.as_ref()?;
            let inferred = TypeEnv::convert_type_expr_rec(
                ty_expr,
                &tp_map,
                interner,
                &mut row_var_env,
                &mut next_var,
            )?;
            param_tys.push(inferred);
        }

        let ret_expr = contract.ret.as_ref()?;
        let ret_ty = TypeEnv::convert_type_expr_rec(
            ret_expr,
            &tp_map,
            interner,
            &mut row_var_env,
            &mut next_var,
        )?;
        let effects =
            InferEffectRow::from_effect_exprs(&contract.effects, &mut row_var_env, &mut next_var)
                .ok()?;

        let infer_type = InferType::Fun(param_tys, Box::new(ret_ty), effects);
        let mut forall = infer_type.free_vars().into_iter().collect::<Vec<_>>();
        forall.sort_unstable();
        forall.dedup();
        Some(Scheme { forall, constraints: Vec::new(), infer_type })
    }

    /// The parameter count a natively-compiled function is called with.
    ///
    /// Dictionary parameters are counted alongside the declared ones, using the
    /// same marker-class filter as dictionary elaboration: a class with no
    /// methods contributes no dictionary, so counting it here would make the
    /// native call site expect one more argument than the callee takes
    /// (Proposal 0179 Stage 2).
    fn native_function_arity(&self, scheme: &Scheme) -> usize {
        match &scheme.infer_type {
            InferType::Fun(params, _, _) => {
                let dictionaries = scheme
                    .constraints
                    .iter()
                    .filter(|constraint| self.class_env.constraint_needs_dictionary(constraint))
                    .count();
                params.len() + dictionaries
            }
            _ => 0,
        }
    }

    /// Whether calling a function with this scheme can suspend natively.
    ///
    /// True when the declared effect row is anything other than provably
    /// direct-path. The synchronous built-in effects (`Console`,
    /// `FileSystem`, `Stdin`, `Env`, `Process`, and `Clock`, plus their `IO` /
    /// `Time` aliases) lower to straight C calls that always return a real value
    /// (`native_builtin_effect_uses_direct_path` in `lir::lower`); every other
    /// effect — user-defined ones included — lowers to a `YieldTo` that
    /// unwinds by returning the yield sentinel.
    ///
    /// An open row (one with a tail variable) counts as suspending: the caller
    /// may instantiate it with anything, so the conservative answer is the
    /// only sound one. Over-reporting costs a redundant `flux_is_yielding`
    /// test; under-reporting corrupts memory (KI-034).
    fn native_scheme_can_suspend(&self, scheme: &Scheme) -> bool {
        let InferType::Fun(_, _, effects) = &scheme.infer_type else {
            return false;
        };
        if effects.tail().is_some() {
            return true;
        }
        effects.concrete().iter().any(|effect| {
            !matches!(
                self.interner.try_resolve(*effect),
                Some(
                    crate::syntax::builtin_effects::CONSOLE
                        | crate::syntax::builtin_effects::STDIN
                        | crate::syntax::builtin_effects::CLOCK
                        | crate::syntax::builtin_effects::ENV
                        | crate::syntax::builtin_effects::PROCESS
                        | crate::syntax::builtin_effects::IO
                        | crate::syntax::builtin_effects::TIME
                )
            )
        })
    }

    /// Whether a function with this scheme performs nothing, whatever it is
    /// given: see [`crate::lir::lower::ImportedNativeSymbol::is_pure`].
    fn native_scheme_is_pure(&self, scheme: &Scheme) -> bool {
        let InferType::Fun(params, _, effects) = &scheme.infer_type else {
            return false;
        };
        effects.tail().is_none()
            && effects.concrete().is_empty()
            && !params.iter().any(|param| matches!(param, InferType::Fun(..)))
    }

    fn build_preloaded_hm_member_schemes(
        &self,
        program: &Program,
    ) -> HashMap<(Symbol, Symbol), Scheme> {
        let import_bindings = self.collect_import_module_bindings(program);
        if import_bindings.is_empty() {
            return HashMap::new();
        }

        let mut preloaded = HashMap::new();
        for (binding, target_module) in import_bindings {
            // First populate from cached HM-inferred schemes.
            for ((mod_name, member), scheme) in &self.cached_member_schemes {
                if *mod_name != target_module {
                    continue;
                }
                preloaded.insert((binding, *member), scheme.clone());
            }
            // Then supplement with contract-based schemes (for annotated functions).
            for (key, contract) in &self.module_contracts {
                if key.module_name != Some(target_module) {
                    continue;
                }
                if self.module_function_visibility.get(&(target_module, key.function_name))
                    != Some(&true)
                {
                    continue;
                }
                // Don't override cached scheme if already present.
                if preloaded.contains_key(&(binding, key.function_name)) {
                    continue;
                }
                if let Some(scheme) = Self::scheme_from_contract(contract, &self.interner) {
                    preloaded.insert((binding, key.function_name), scheme);
                }
            }
        }

        preloaded
    }

    /// Build unqualified type schemes for `exposing` imports.
    ///
    /// Returns a map from unqualified member name → Scheme so HM inference
    /// can resolve exposed names without module qualification.
    fn build_exposed_hm_schemes(&self, program: &Program) -> HashMap<Symbol, Scheme> {
        use crate::syntax::statement::ImportExposing;

        let mut exposed = HashMap::new();

        for stmt in &program.statements {
            let Statement::Import { name: module_name, except, exposing, .. } = stmt else {
                continue;
            };

            let members_to_expose: Vec<Symbol> = if !except.is_empty() {
                self.module_function_visibility
                    .iter()
                    .filter(|((mod_name, member), is_public)| {
                        *mod_name == *module_name && **is_public && !except.contains(member)
                    })
                    .map(|((_, member), _)| *member)
                    .collect()
            } else {
                match exposing {
                    ImportExposing::None => continue,
                    ImportExposing::All => self
                        .module_function_visibility
                        .iter()
                        .filter(|((mod_name, _), is_public)| {
                            *mod_name == *module_name && **is_public
                        })
                        .map(|((_, member), _)| *member)
                        .collect(),
                    ImportExposing::Names(names) => names.clone(),
                }
            };

            for member in members_to_expose {
                // Only expose if public
                // First try cached HM-inferred schemes (direct, no roundtrip).
                if let Some(scheme) = self.cached_member_schemes.get(&(*module_name, member)) {
                    exposed.insert(member, scheme.clone());
                    continue;
                }

                if self.module_function_visibility.get(&(*module_name, member)) != Some(&true) {
                    continue;
                }

                // Fallback to contract-based schemes (for annotated functions).
                for (key, contract) in &self.module_contracts {
                    if key.module_name != Some(*module_name) || key.function_name != member {
                        continue;
                    }
                    if let Some(scheme) = Self::scheme_from_contract(contract, &self.interner) {
                        exposed.insert(member, scheme);
                    }
                }
            }
        }
        exposed
    }

    /// Build the `InferProgramConfig` needed by `infer_program`.
    ///
    /// Collects module member schemes and effect signatures.
    /// Can be called multiple times (e.g. for two-phase inference).
    /// Enable REPL mode (proposal 0176): accumulate each compiled line's
    /// top-level binding schemes so subsequent lines' inference can resolve the
    /// types of earlier session globals. Inert outside the persistent REPL.
    pub fn set_repl_mode(&mut self, on: bool) {
        self.repl_mode = on;
    }

    /// REPL redefinition (proposal 0176): forget a session binding so a new
    /// definition of `name` starts fresh — it gets a new global slot (the old
    /// value lingers, unreachable, in the VM) and its stale inference scheme is
    /// dropped. Returns whether a symbol-table binding was present. Used by the
    /// engine before compiling a line that rebinds an existing name.
    pub fn forget_session_binding(&mut self, name: Symbol) -> bool {
        self.repl_session_schemes.remove(&name);
        self.symbol_table.forget(name)
    }

    /// REPL session `data` accumulation (proposal 0176): record the top-level
    /// `data` declarations from a just-committed line so later lines can use
    /// their constructors — including named-field construction / spread / field
    /// access, whose metadata only a real `Statement::Data` carries. A line that
    /// redefines an existing ADT replaces the earlier entry (matching the engine's
    /// `forget_redefined` rebind model). The REPL engine extracts the statements
    /// and calls this after a successful line; inert otherwise.
    pub fn accumulate_repl_session_data(&mut self, data_decls: Vec<Statement>) {
        for decl in data_decls {
            let Statement::Data { name, .. } = &decl else {
                continue;
            };
            let name = *name;
            self.repl_session_adt_data.retain(
                |existing| !matches!(existing, Statement::Data { name: n, .. } if *n == name),
            );
            self.repl_session_adt_data.push(decl);
        }
    }

    /// `data` statements to predeclare before inferring this program: the REPL
    /// session's own declarations plus imported public ADTs.
    ///
    /// Imported constructors are grouped back into one statement per ADT so
    /// inference registers each ADT's full variant set.
    fn preloaded_adt_data_statements(&self) -> Vec<Statement> {
        use crate::syntax::data_variant::DataVariant;

        struct AdtGroup {
            name: Symbol,
            type_params: Vec<Symbol>,
            variants: Vec<DataVariant>,
        }

        // Keyed by symbol id rather than Symbol, which is not Ord.
        let mut by_adt: std::collections::BTreeMap<u32, AdtGroup> =
            std::collections::BTreeMap::new();
        for (ctor, entry) in &self.preloaded_ctor_types {
            by_adt
                .entry(entry.adt_name.as_u32())
                .or_insert_with(|| AdtGroup {
                    name: entry.adt_name,
                    type_params: entry.type_params.clone(),
                    variants: Vec::new(),
                })
                .variants
                .push(DataVariant {
                    name: *ctor,
                    fields: entry.fields.clone(),
                    field_names: entry.field_names.clone(),
                    span: Span::default(),
                });
        }

        let mut statements = self.repl_session_adt_data.clone();
        for (_, mut group) in by_adt {
            // Symbol ids vary with interning order; sort for determinism.
            group.variants.sort_by_key(|variant| variant.name.as_u32());
            statements.push(Statement::Data {
                is_public: true,
                name: group.name,
                type_params: group.type_params,
                variants: group.variants,
                deriving: Vec::new(),
                span: Span::default(),
            });
        }
        statements
    }

    pub fn build_infer_config(&mut self, program: &Program) -> InferProgramConfig {
        let preloaded_member_schemes = self.build_preloaded_hm_member_schemes(program);
        let (task_module_bindings, task_spawn_exposed) = self.task_spawn_import_metadata(program);
        let flow_module_symbol = self.interner.intern("Flow");

        // Exposed import schemes are used as unqualified identifiers by HM inference.
        let mut exposed_schemes = self.build_exposed_hm_schemes(program);

        // Auto-inject only the selected Flow prelude module schemes so that
        // every module has access to the intended implicit Prelude surface
        // without leaking non-prelude namespaces like Flow.Array/Flow.Map
        // into unqualified HM resolution.
        let flow_prelude_modules: &[&str] = FLOW_PRELUDE_MODULE_NAMES;
        for ((mod_name, member), scheme) in &self.cached_member_schemes {
            let mod_str = self.interner.resolve(*mod_name);
            if flow_prelude_modules.contains(&mod_str) {
                // Only inject if not already present (explicit imports take priority).
                exposed_schemes.entry(*member).or_insert_with(|| scheme.clone());
            }
        }

        let flow_primops_loaded = self.flow_primops_schemes_loaded();
        if flow_primops_loaded {
            self.validate_flow_primops_covered_schemes(&exposed_schemes);
        }
        // Inject primop type schemes only after Flow prelude schemes have had
        // first refusal. When `Flow.Primops` has been preloaded, names covered
        // by that module are not supplied by the Rust fallback table.
        self.inject_primop_hm_schemes(&mut exposed_schemes, flow_primops_loaded);
        self.inject_imported_class_method_schemes(&mut exposed_schemes);

        // Imported instance method schemes are hidden implementation details,
        // but HM needs them in scope so resolved class-call effect propagation
        // can look up the instantiated `__tc_*` row in downstream modules.
        for (&name, scheme) in &self.imported_instance_method_schemes {
            exposed_schemes.entry(name).or_insert_with(|| scheme.clone());
        }

        // REPL session globals (proposal 0176): inject the inferred schemes of
        // bindings from earlier lines so a reference to one resolves to its real
        // type. These override prelude/import schemes of the same name so a user
        // who shadows a prelude name in the session sees their own binding.
        for (name, scheme) in &self.repl_session_schemes {
            exposed_schemes.insert(*name, scheme.clone());
        }

        // An imported class's methods are typed from its declaration, where
        // `with IO` is still written so.
        for (name, scheme) in &mut exposed_schemes {
            if crate::types::class_env::is_generated_instance_method(self.interner.resolve(*name)) {
                self.expand_scheme_effect_aliases(scheme);
            }
        }

        let class_env =
            if self.class_env.classes.is_empty() { None } else { Some(self.class_env.clone()) };

        InferProgramConfig {
            file_path: Some(self.file_path.as_str().into()),
            preloaded_base_schemes: exposed_schemes,
            preloaded_module_member_schemes: preloaded_member_schemes,
            task_module_bindings,
            task_spawn_exposed,
            known_flow_names: HashSet::new(),
            flow_module_symbol,
            class_env,
            preloaded_effect_op_signatures: self.effect_op_signatures.clone(),
            effect_row_aliases: self.effect_row_aliases.clone(),
            preloaded_adt_data: self.preloaded_adt_data_statements(),
            private_types: self.private_types.clone(),
        }
    }

    /// Type the bare name of each imported class's method as that method.
    ///
    /// Lowering already dispatches a bare call to such a method, but unless
    /// the name was exposed or is in the prelude, inference left it unbound:
    /// the call took the untyped path and raised no predicate, so evidence
    /// had nothing to dispatch it with. A name taken by anything else keeps
    /// that binding, and a name two classes declare stays unbound, so a bare
    /// call to it is still the ambiguity `E456` reports.
    fn inject_imported_class_method_schemes(&self, schemes: &mut HashMap<Identifier, Scheme>) {
        let mut classes: Vec<_> = self.imported_public_classes.values().collect();
        classes.sort_by_key(|class| {
            (
                self.interner.resolve(class.name).to_string(),
                class
                    .module
                    .as_identifier()
                    .map(|module| self.interner.resolve(module).to_string()),
            )
        });
        for class in classes {
            for method in &class.methods {
                let unique = self.class_env.resolve_method_class_id(
                    crate::types::class_id::ModulePath::EMPTY,
                    method.name,
                ) == Some(class.class_id());
                if unique {
                    schemes.entry(method.name).or_insert_with(|| {
                        let mut scheme = class.method_scheme(method, &self.interner);
                        self.expand_scheme_effect_aliases(&mut scheme);
                        scheme
                    });
                }
            }
        }
    }

    fn expand_scheme_effect_aliases(&self, scheme: &mut Scheme) {
        // Few name one, and this runs for every method each module can see.
        let is_alias = |effect| self.effect_row_aliases.contains_key(&effect);
        if scheme.infer_type.has_effect(&is_alias) {
            scheme.infer_type = crate::ast::type_infer::expand_type_effect_aliases(
                &scheme.infer_type,
                &self.effect_row_aliases,
            );
        }
    }

    /// Inject HM type schemes for primops so that HM inference can resolve
    /// types in modules that call primops directly (e.g., `lib/Flow/*.flx`).
    ///
    /// Only injects schemes for names not already present in the map
    /// (module-defined functions take priority over primops).
    fn flow_primops_schemes_loaded(&mut self) -> bool {
        let module = self.interner.intern("Flow.Primops");
        self.cached_member_schemes.keys().any(|(mod_name, _)| *mod_name == module)
    }

    fn flow_primops_covers_hm_name(name: &str) -> bool {
        matches!(
            name,
            "print"
                | "println"
                | "read_file"
                | "read_lines"
                | "write_file"
                | "read_stdin"
                | "clock_now"
                | "now_ms"
                | "idiv"
                | "imod"
                | "index"
                | "array_get"
                | "panic"
                | "__primop_print"
                | "__primop_println"
                | "__primop_read_file"
                | "__primop_read_lines"
                | "__primop_write_file"
                | "__primop_read_stdin"
                | "__primop_clock_now"
                | "__primop_now_ms"
                | "__primop_debug_trace"
        )
    }

    fn flow_primops_covered_hm_names() -> &'static [&'static str] {
        &[
            "print",
            "println",
            "read_file",
            "read_lines",
            "write_file",
            "read_stdin",
            "clock_now",
            "now_ms",
            "idiv",
            "imod",
            "index",
            "array_get",
            "panic",
            "__primop_print",
            "__primop_println",
            "__primop_read_file",
            "__primop_read_lines",
            "__primop_write_file",
            "__primop_read_stdin",
            "__primop_clock_now",
            "__primop_now_ms",
            "__primop_debug_trace",
        ]
    }

    fn validate_flow_primops_covered_schemes(&mut self, schemes: &HashMap<Symbol, Scheme>) {
        for name in Self::flow_primops_covered_hm_names() {
            let sym = self.interner.intern(name);
            if schemes.contains_key(&sym) {
                continue;
            }
            let already_reported = self.errors.iter().any(|diag| {
                diag.title() == "MISSING FLOW PRIMOPS DECLARATION"
                    && diag.message().is_some_and(|msg| msg.contains(name))
            });
            if already_reported {
                continue;
            }
            self.errors.push(
                Diagnostic::make_error_dynamic(
                    "E034",
                    "MISSING FLOW PRIMOPS DECLARATION",
                    ErrorType::Compiler,
                    format!(
                        "`Flow.Primops` is preloaded but does not expose required primop `{name}`."
                    ),
                    Some(
                        "Restore the matching `public intrinsic fn ... = primop ...` declaration in `lib/Flow/Primops.flx`."
                            .to_string(),
                    ),
                    self.file_path.clone(),
                    Span::default(),
                )
                .with_category(DiagnosticCategory::TypeInference),
            );
        }
    }

    /// Bare names of the built-in primop functions (`len`, `abs`, `map_get`, …)
    /// available to every program. They resolve by name+arity via
    /// [`resolve_library_primop`](Self::resolve_library_primop), NOT through the
    /// symbol table, so name-enumerating callers (REPL tab completion) need this
    /// list. KEEP IN SYNC with the `primop_sigs` table in
    /// [`inject_primop_hm_schemes`](Self::inject_primop_hm_schemes); the internal
    /// `__primop_*` aliases are intentionally excluded.
    pub(crate) const BUILTIN_PRIMOP_NAMES: &[&str] = &[
        "print",
        "println",
        "read_file",
        "read_stdin",
        "read_lines",
        "write_file",
        "clock_now",
        "now_ms",
        "panic",
        "split",
        "trim",
        "upper",
        "lower",
        "replace",
        "substring",
        "to_string",
        "abs",
        "sqrt",
        "sin",
        "cos",
        "exp",
        "log",
        "floor",
        "ceil",
        "round",
        "fsqrt",
        "fsin",
        "fcos",
        "fexp",
        "flog",
        "ffloor",
        "fceil",
        "fround",
        "tan",
        "asin",
        "acos",
        "atan",
        "sinh",
        "cosh",
        "tanh",
        "truncate",
        "ftan",
        "fasin",
        "facos",
        "fatan",
        "fsinh",
        "fcosh",
        "ftanh",
        "ftruncate",
        "bit_and",
        "bit_or",
        "bit_xor",
        "bit_shl",
        "bit_shr",
        "min",
        "max",
        "parse_int",
        "len",
        "array_push",
        "array_concat",
        "array_slice",
        "type_of",
        "is_int",
        "is_float",
        "is_string",
        "is_bool",
        "is_array",
        "is_none",
        "is_some",
        "is_list",
        "is_hash",
        "is_map",
        "map_keys",
        "map_values",
        "map_has",
        "map_merge",
        "map_delete",
        "map_set",
        "map_get",
        "map_size",
        "time",
        "sum",
        "product",
        "safe_div",
        "safe_mod",
    ];

    /// Bare value-level names a REPL user can type unqualified, for tab completion:
    /// auto-exposed / imported library members (`map`, `length`, …), the builtin
    /// primops, and ADT constructors (`Some`, `Red`, …). `__`-prefixed internals
    /// are excluded. The library members come from `exposed_bindings` (bare →
    /// qualified) — the names that actually resolve unqualified — NOT the
    /// module-qualified symbol table.
    pub(crate) fn repl_bare_names(&self) -> Vec<String> {
        let keep = |name: &str| !name.starts_with("__");
        let mut names: Vec<String> = self
            .exposed_bindings
            .keys()
            .map(|member| self.interner.resolve(*member))
            .filter(|name| keep(name))
            .map(str::to_string)
            .collect();
        names.extend(Self::BUILTIN_PRIMOP_NAMES.iter().map(|name| name.to_string()));
        for registry in [&self.adt_registry, &self.preloaded_adt_registry] {
            names.extend(
                registry
                    .constructors
                    .keys()
                    .map(|ctor| self.interner.resolve(*ctor))
                    .filter(|name| keep(name))
                    .map(str::to_string),
            );
        }
        names
    }

    /// Fully-qualified names (`Flow.Array.map`) for `.`-prefixed REPL completion —
    /// the only way to reach modules that aren't auto-exposed (Flow.Array, Flow.Map).
    pub(crate) fn repl_qualified_names(&self) -> Vec<String> {
        self.symbol_table
            .all_symbol_names()
            .into_iter()
            .map(|sym| self.interner.resolve(sym).to_string())
            .filter(|name| name.contains('.') && !name.contains("__"))
            .collect()
    }

    /// REPL `:info`: if `name` is a registered ADT (a user `data`/`type` or a
    /// prelude ADT like `Result`), its constructors as `(name, arity)` pairs in
    /// declaration order; `None` otherwise. The arity lets the REPL eta-expand each
    /// constructor to a saturated form for signature inference (Flux constructors
    /// aren't first-class unapplied). Built-in `TypeConstructor`s (`Option`,
    /// `List`, …) are not in the registry — the REPL handles those from a table.
    pub(crate) fn repl_adt_constructors(&self, name: &str) -> Option<Vec<(String, usize)>> {
        let sym = self.interner.lookup(name)?;
        for registry in [&self.adt_registry, &self.preloaded_adt_registry] {
            if let Some(def) = registry.lookup_adt(sym) {
                return Some(
                    def.constructors
                        .iter()
                        .map(|(ctor, arity, _)| (self.interner.resolve(*ctor).to_string(), *arity))
                        .collect(),
                );
            }
        }
        None
    }

    /// REPL `:info`: if `name` is a declared effect (user `effect` or a seeded
    /// built-in like `Console`), its operations as `(op_name, rendered_signature)`
    /// pairs sorted by op name; `None` if the name is not a known effect. Empty
    /// `Vec` means a known effect with no recorded operations.
    pub(crate) fn repl_effect_op_signatures(&self, name: &str) -> Option<Vec<(String, String)>> {
        use crate::ast::type_infer::render_scheme_canonical;
        let sym = self.interner.lookup(name)?;
        let ops = self
            .effect_ops_registry
            .get(&sym)
            .or_else(|| self.preloaded_effect_ops_registry.get(&sym))?;
        let mut out: Vec<(String, String)> = ops
            .iter()
            .map(|op| {
                let sig = self
                    .effect_op_signatures
                    .get(&(sym, *op))
                    .or_else(|| self.preloaded_effect_op_signatures.get(&(sym, *op)))
                    .map(|scheme| render_scheme_canonical(&self.interner, scheme))
                    .unwrap_or_else(|| "?".to_string());
                (self.interner.resolve(*op).to_string(), sig)
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Some(out)
    }

    /// REPL `:info`: if `name` is a data constructor, the name of the ADT it
    /// belongs to; `None` otherwise.
    pub(crate) fn repl_constructor_parent(&self, name: &str) -> Option<String> {
        let sym = self.interner.lookup(name)?;
        for registry in [&self.adt_registry, &self.preloaded_adt_registry] {
            if let Some(info) = registry.lookup_constructor(sym) {
                return Some(self.interner.resolve(info.adt_name).to_string());
            }
        }
        None
    }

    /// REPL `:info`: a human-readable origin for a value-level `name` — the
    /// defining module for an exposed/imported library member (`map` →
    /// `"module Flow.List"`), or `"a builtin primitive"` for a primop. `None` when
    /// the origin isn't one of these (e.g. a session binding, handled by the REPL).
    pub(crate) fn repl_value_origin(&self, name: &str) -> Option<String> {
        if let Some(sym) = self.interner.lookup(name)
            && let Some(qualified) = self.exposed_bindings.get(&sym)
        {
            let qualified = self.interner.resolve(*qualified);
            if let Some((module, _)) = qualified.rsplit_once('.') {
                return Some(format!("module {module}"));
            }
        }
        if Self::BUILTIN_PRIMOP_NAMES.contains(&name) {
            return Some("the builtin primitives".to_string());
        }
        None
    }

    /// REPL `:browse`: the accumulated top-level binding schemes as
    /// `(name, rendered_type)` pairs sorted by name. This is `repl_session_schemes`,
    /// which (because the prelude is compiled in REPL mode) also carries prelude
    /// bindings — the engine narrows it to the user's own `committed` names for the
    /// session group. `__`-prefixed internals excluded.
    pub(crate) fn repl_inferred_binding_types(&self) -> Vec<(String, String)> {
        use crate::ast::type_infer::render_scheme_canonical;
        let mut out: Vec<(String, String)> = self
            .repl_session_schemes
            .iter()
            .map(|(sym, scheme)| (self.interner.resolve(*sym), scheme))
            .filter(|(name, _)| !name.starts_with("__"))
            .map(|(name, scheme)| {
                (name.to_string(), render_scheme_canonical(&self.interner, scheme))
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// REPL `:browse`: the auto-exposed prelude library members (the names that
    /// resolve unqualified) as `(name, rendered_type)` pairs sorted by name.
    /// Sourced from `cached_member_schemes`, restricted to the auto-exposed Flow
    /// prelude modules; `__`-prefixed internals excluded. A member defined in more
    /// than one prelude module is listed once (first scheme by name order wins).
    pub(crate) fn repl_prelude_value_types(&self) -> Vec<(String, String)> {
        use crate::ast::type_infer::render_scheme_canonical;
        let mut by_name: HashMap<String, String> = HashMap::new();
        for ((module, member), scheme) in &self.cached_member_schemes {
            if !FLOW_PRELUDE_MODULE_NAMES.contains(&self.interner.resolve(*module)) {
                continue;
            }
            let name = self.interner.resolve(*member);
            if name.starts_with("__") {
                continue;
            }
            by_name
                .entry(name.to_string())
                .or_insert_with(|| render_scheme_canonical(&self.interner, scheme));
        }
        let mut out: Vec<(String, String)> = by_name.into_iter().collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn inject_primop_hm_schemes(
        &mut self,
        schemes: &mut HashMap<Symbol, Scheme>,
        flow_primops_loaded: bool,
    ) {
        use crate::types::infer_effect_row::InferEffectRow;
        use crate::types::type_constructor::TypeConstructor as TC;

        use crate::syntax::builtin_effects as be;

        // Fine-grained effect labels (Proposal 0161 Phase 1). Primop schemes
        // emit the decomposed row directly; user-written `with IO` / `with Time`
        // is expanded to the same row by the alias-seeding pass so row
        // unification succeeds without coarse↔fine mismatches.
        let console_sym = self.interner.intern(be::CONSOLE);
        let filesystem_sym = self.interner.intern(be::FILESYSTEM);
        let stdin_sym = self.interner.intern(be::STDIN);
        let clock_sym = self.interner.intern(be::CLOCK);

        // Helper closures for common type patterns.
        let con = |tc: TC| InferType::Con(tc);
        let app = |tc: TC, args: Vec<InferType>| InferType::App(tc, args);
        let fun = |params: Vec<InferType>, ret: InferType, eff: InferEffectRow| -> InferType {
            InferType::Fun(params, Box::new(ret), eff)
        };
        let pure = || InferEffectRow::closed_empty();
        let console = || InferEffectRow::closed_from_symbols(vec![console_sym]);
        let filesystem = || InferEffectRow::closed_from_symbols(vec![filesystem_sym]);
        let stdin = || InferEffectRow::closed_from_symbols(vec![stdin_sym]);
        let clock = || InferEffectRow::closed_from_symbols(vec![clock_sym]);
        // Type variables for polymorphic primop signatures.
        // IDs are arbitrary — schemes are instantiated with fresh vars at each use.
        let var_a = || InferType::Var(9000);
        let var_b = || InferType::Var(9001);
        let var_c = || InferType::Var(9002);

        // (name, params, ret, effects, forall_count)
        let primop_sigs: Vec<(&str, Vec<InferType>, InferType, InferEffectRow, usize)> = vec![
            // I/O — decomposed (Proposal 0161 Phase 1)
            ("print", vec![var_a()], con(TC::Unit), console(), 1),
            ("println", vec![var_a()], con(TC::Unit), console(), 1),
            ("read_file", vec![con(TC::String)], con(TC::String), filesystem(), 0),
            ("read_stdin", vec![], con(TC::String), stdin(), 0),
            (
                "read_lines",
                vec![con(TC::String)],
                app(TC::Array, vec![con(TC::String)]),
                filesystem(),
                0,
            ),
            ("write_file", vec![con(TC::String), con(TC::String)], con(TC::Unit), filesystem(), 0),
            ("clock_now", vec![], con(TC::Int), clock(), 0),
            ("now_ms", vec![], con(TC::Int), clock(), 0),
            ("__primop_print", vec![var_a()], con(TC::Unit), pure(), 1),
            ("__primop_println", vec![var_a()], con(TC::Unit), pure(), 1),
            ("__primop_read_file", vec![con(TC::String)], con(TC::String), pure(), 0),
            (
                "__primop_read_lines",
                vec![con(TC::String)],
                app(TC::Array, vec![con(TC::String)]),
                pure(),
                0,
            ),
            (
                "__primop_write_file",
                vec![con(TC::String), con(TC::String)],
                con(TC::Unit),
                pure(),
                0,
            ),
            ("__primop_read_stdin", vec![], con(TC::String), pure(), 0),
            ("__primop_clock_now", vec![], con(TC::Int), pure(), 0),
            ("__primop_now_ms", vec![], con(TC::Int), pure(), 0),
            // Debug trace intrinsic — takes a pre-formatted String, writes
            // it to stderr. Pure at the HM level (the Debug effect is
            // tracked via the `perform Debug.trace(...)` call shape, not
            // the intrinsic signature itself).
            ("__primop_debug_trace", vec![con(TC::String)], con(TC::Unit), pure(), 0),
            // `panic` stays pure at the HM level — it diverges rather than
            // returning, so no `with Panic` annotation is required today.
            // The registry still classifies it as `Panic` for the optimizer.
            ("panic", vec![var_a()], var_b(), pure(), 2),
            // String ops
            (
                "split",
                vec![con(TC::String), con(TC::String)],
                app(TC::Array, vec![con(TC::String)]),
                pure(),
                0,
            ),
            ("trim", vec![con(TC::String)], con(TC::String), pure(), 0),
            ("upper", vec![con(TC::String)], con(TC::String), pure(), 0),
            ("lower", vec![con(TC::String)], con(TC::String), pure(), 0),
            (
                "replace",
                vec![con(TC::String), con(TC::String), con(TC::String)],
                con(TC::String),
                pure(),
                0,
            ),
            (
                "substring",
                vec![con(TC::String), con(TC::Int), con(TC::Int)],
                con(TC::String),
                pure(),
                0,
            ),
            ("to_string", vec![var_a()], con(TC::String), pure(), 0),
            // Numeric
            ("abs", vec![var_a()], var_a(), pure(), 0),
            ("sqrt", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("sin", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("cos", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("exp", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("log", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("floor", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("ceil", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("round", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("fsqrt", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("fsin", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("fcos", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("fexp", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("flog", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("ffloor", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("fceil", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("fround", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("tan", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("asin", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("acos", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("atan", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("sinh", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("cosh", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("tanh", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("truncate", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("ftan", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("fasin", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("facos", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("fatan", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("fsinh", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("fcosh", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("ftanh", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("ftruncate", vec![con(TC::Float)], con(TC::Float), pure(), 0),
            ("bit_and", vec![con(TC::Int), con(TC::Int)], con(TC::Int), pure(), 0),
            ("bit_or", vec![con(TC::Int), con(TC::Int)], con(TC::Int), pure(), 0),
            ("bit_xor", vec![con(TC::Int), con(TC::Int)], con(TC::Int), pure(), 0),
            ("bit_shl", vec![con(TC::Int), con(TC::Int)], con(TC::Int), pure(), 0),
            ("bit_shr", vec![con(TC::Int), con(TC::Int)], con(TC::Int), pure(), 0),
            ("min", vec![var_a(), var_a()], var_a(), pure(), 0),
            ("max", vec![var_a(), var_a()], var_a(), pure(), 0),
            ("parse_int", vec![con(TC::String)], con(TC::Int), pure(), 0),
            // Collection ops
            ("len", vec![var_a()], con(TC::Int), pure(), 0),
            ("array_push", vec![var_a(), var_b()], var_a(), pure(), 0),
            ("array_concat", vec![var_a(), var_a()], var_a(), pure(), 0),
            ("array_slice", vec![var_a(), con(TC::Int), con(TC::Int)], var_a(), pure(), 0),
            // Type checks
            ("type_of", vec![var_a()], con(TC::String), pure(), 0),
            ("is_int", vec![var_a()], con(TC::Bool), pure(), 0),
            ("is_float", vec![var_a()], con(TC::Bool), pure(), 0),
            ("is_string", vec![var_a()], con(TC::Bool), pure(), 0),
            ("is_bool", vec![var_a()], con(TC::Bool), pure(), 0),
            ("is_array", vec![var_a()], con(TC::Bool), pure(), 0),
            ("is_none", vec![var_a()], con(TC::Bool), pure(), 0),
            ("is_some", vec![var_a()], con(TC::Bool), pure(), 0),
            ("is_list", vec![var_a()], con(TC::Bool), pure(), 0),
            ("is_hash", vec![var_a()], con(TC::Bool), pure(), 0),
            ("is_map", vec![var_a()], con(TC::Bool), pure(), 0),
            // List ops
            // Map ops
            ("map_keys", vec![var_a()], var_b(), pure(), 0),
            ("map_values", vec![var_a()], var_b(), pure(), 0),
            ("map_has", vec![var_a(), var_b()], con(TC::Bool), pure(), 0),
            ("map_merge", vec![var_a(), var_a()], var_a(), pure(), 0),
            ("map_delete", vec![var_a(), var_b()], var_a(), pure(), 0),
            ("map_set", vec![var_a(), var_b(), var_c()], var_a(), pure(), 0),
            ("map_get", vec![var_a(), var_b()], var_c(), pure(), 0),
            ("map_size", vec![var_a()], con(TC::Int), pure(), 0),
            // Time
            ("now_ms", vec![], con(TC::Int), pure(), 0),
            ("time", vec![fun(vec![], var_a(), pure())], con(TC::Int), pure(), 0),
            // Sum/Product
            ("sum", vec![var_a()], var_b(), pure(), 0),
            ("product", vec![var_a()], var_b(), pure(), 0),
            // Safe arithmetic (Proposal 0135)
            ("safe_div", vec![var_a(), var_a()], app(TC::Option, vec![var_a()]), pure(), 0),
            ("safe_mod", vec![var_a(), var_a()], app(TC::Option, vec![var_a()]), pure(), 0),
        ];

        for (name, params, ret, effects, _forall) in primop_sigs {
            if flow_primops_loaded && Self::flow_primops_covers_hm_name(name) {
                continue;
            }
            let sym = self.interner.intern(name);
            // Don't override module-defined functions.
            if schemes.contains_key(&sym) {
                continue;
            }
            let infer_type = fun(params, ret, effects);
            let mut forall = infer_type.free_vars().into_iter().collect::<Vec<_>>();
            forall.sort_unstable();
            forall.dedup();
            schemes.insert(sym, Scheme { forall, constraints: Vec::new(), infer_type });
        }
    }

    fn collect_function_effect_seeds(&self, program: &Program) -> Vec<FunctionEffectSeed> {
        let mut out = Vec::new();
        for statement in &program.statements {
            self.collect_function_effect_seeds_from_stmt(statement, None, &mut out);
        }
        out
    }

    fn collect_function_effect_seeds_from_stmt(
        &self,
        statement: &Statement,
        module_name: Option<Symbol>,
        out: &mut Vec<FunctionEffectSeed>,
    ) {
        match statement {
            Statement::Function {
                is_public: _,
                name,
                type_params,
                parameters,
                parameter_types,
                return_type,
                effects,
                body,
                span,
                ..
            } => {
                let declared_effects =
                    effects.iter().flat_map(EffectExpr::normalized_names).collect();
                out.push(FunctionEffectSeed {
                    key: ContractKey { module_name, function_name: *name, arity: parameters.len() },
                    module_name,
                    type_params: Statement::function_type_param_names(type_params),
                    parameter_types: parameter_types.clone(),
                    return_type: return_type.clone(),
                    declared_effects,
                    body: body.clone(),
                    span: *span,
                });
            }
            Statement::Module { name, body, .. } => {
                for nested in &body.statements {
                    self.collect_function_effect_seeds_from_stmt(nested, Some(*name), out);
                }
            }
            _ => {}
        }
    }

    fn infer_unannotated_function_effects(&mut self, program: &Program) {
        let io_effect = crate::syntax::builtin_effects::io_effect_symbol(&mut self.interner);
        let time_effect = crate::syntax::builtin_effects::time_effect_symbol(&mut self.interner);

        let seeds = self.collect_function_effect_seeds(program);
        if seeds.is_empty() {
            self.inferred_function_effects.clear();
            return;
        }

        let mut inferred: HashMap<ContractKey, HashSet<Symbol>> =
            seeds.iter().map(|seed| (seed.key.clone(), seed.declared_effects.clone())).collect();

        let mut changed = true;
        while changed {
            changed = false;
            for seed in &seeds {
                let effects = self.infer_effects_from_block(
                    &seed.body,
                    seed.module_name,
                    &inferred,
                    io_effect,
                    time_effect,
                );
                let mut combined_effects = seed.declared_effects.clone();
                combined_effects.extend(effects);
                let entry = inferred.entry(seed.key.clone()).or_default();
                if *entry != combined_effects {
                    *entry = combined_effects;
                    changed = true;
                }
            }
        }

        self.inferred_function_effects = inferred.clone();

        for seed in &seeds {
            let is_fully_unannotated =
                !seed.parameter_types.iter().any(Option::is_some) && seed.return_type.is_none();
            if !is_fully_unannotated {
                continue;
            }
            let Some(effects) = inferred.get(&seed.key) else {
                continue;
            };
            if effects.is_empty() {
                continue;
            }

            let mut sorted_effects: Vec<Symbol> = effects.iter().copied().collect();
            sorted_effects.sort_by_key(|sym| self.sym(*sym).to_string());
            let effect_exprs: Vec<EffectExpr> = sorted_effects
                .into_iter()
                .map(|name| EffectExpr::Named { name, span: seed.span })
                .collect();

            if let Some(contract) = self.module_contracts.get_mut(&seed.key) {
                if contract.effects.is_empty() {
                    contract.effects = effect_exprs;
                }
            } else {
                self.module_contracts.insert(
                    seed.key.clone(),
                    FnContract {
                        type_params: seed.type_params.clone(),
                        params: seed.parameter_types.clone(),
                        ret: seed.return_type.clone(),
                        effects: effect_exprs,
                    },
                );
            }
        }
    }

    fn infer_effects_from_block(
        &mut self,
        block: &Block,
        current_module: Option<Symbol>,
        inferred: &HashMap<ContractKey, HashSet<Symbol>>,
        io_effect: Symbol,
        time_effect: Symbol,
    ) -> HashSet<Symbol> {
        let mut effects = HashSet::new();
        for statement in &block.statements {
            effects.extend(self.infer_effects_from_statement(
                statement,
                current_module,
                inferred,
                io_effect,
                time_effect,
            ));
        }
        effects
    }

    fn infer_effects_from_statement(
        &mut self,
        statement: &Statement,
        current_module: Option<Symbol>,
        inferred: &HashMap<ContractKey, HashSet<Symbol>>,
        io_effect: Symbol,
        time_effect: Symbol,
    ) -> HashSet<Symbol> {
        match statement {
            Statement::Let { value, .. }
            | Statement::LetDestructure { value, .. }
            | Statement::Assign { value, .. } => self.infer_effects_from_expr(
                value,
                current_module,
                inferred,
                io_effect,
                time_effect,
            ),
            Statement::Return { value: Some(value), .. } => self.infer_effects_from_expr(
                value,
                current_module,
                inferred,
                io_effect,
                time_effect,
            ),
            Statement::Expression { expression, .. } => self.infer_effects_from_expr(
                expression,
                current_module,
                inferred,
                io_effect,
                time_effect,
            ),
            _ => HashSet::new(),
        }
    }

    fn infer_effects_from_expr(
        &mut self,
        expr: &Expression,
        current_module: Option<Symbol>,
        inferred: &HashMap<ContractKey, HashSet<Symbol>>,
        io_effect: Symbol,
        time_effect: Symbol,
    ) -> HashSet<Symbol> {
        match expr {
            Expression::Identifier { .. }
            | Expression::Integer { .. }
            | Expression::Float { .. }
            | Expression::String { .. }
            | Expression::Boolean { .. }
            | Expression::None { .. }
            | Expression::EmptyList { .. } => HashSet::new(),

            Expression::InterpolatedString { parts, .. } => {
                let mut effects = HashSet::new();
                for part in parts {
                    if let StringPart::Interpolation(inner) = part {
                        effects.extend(self.infer_effects_from_expr(
                            inner,
                            current_module,
                            inferred,
                            io_effect,
                            time_effect,
                        ));
                    }
                }
                effects
            }

            Expression::Prefix { right, .. } => self.infer_effects_from_expr(
                right,
                current_module,
                inferred,
                io_effect,
                time_effect,
            ),
            Expression::Infix { left, right, .. } => {
                let mut effects = self.infer_effects_from_expr(
                    left,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                );
                effects.extend(self.infer_effects_from_expr(
                    right,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                ));
                effects
            }
            Expression::If { condition, consequence, alternative, .. } => {
                let mut effects = self.infer_effects_from_expr(
                    condition,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                );
                effects.extend(self.infer_effects_from_block(
                    consequence,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                ));
                if let Some(alt) = alternative {
                    effects.extend(self.infer_effects_from_block(
                        alt,
                        current_module,
                        inferred,
                        io_effect,
                        time_effect,
                    ));
                }
                effects
            }
            Expression::DoBlock { block, .. } => self.infer_effects_from_block(
                block,
                current_module,
                inferred,
                io_effect,
                time_effect,
            ),
            Expression::Function { .. } => HashSet::new(),
            Expression::Call { function, arguments, .. } => {
                let mut effects = self.infer_effects_from_expr(
                    function,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                );
                for arg in arguments {
                    effects.extend(self.infer_effects_from_expr(
                        arg,
                        current_module,
                        inferred,
                        io_effect,
                        time_effect,
                    ));
                }
                effects.extend(self.infer_call_effects(
                    function,
                    arguments,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                ));
                effects
            }
            Expression::ListLiteral { elements, .. }
            | Expression::ArrayLiteral { elements, .. }
            | Expression::TupleLiteral { elements, .. } => {
                let mut effects = HashSet::new();
                for element in elements {
                    effects.extend(self.infer_effects_from_expr(
                        element,
                        current_module,
                        inferred,
                        io_effect,
                        time_effect,
                    ));
                }
                effects
            }
            Expression::Index { left, index, .. } => {
                let mut effects = self.infer_effects_from_expr(
                    left,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                );
                effects.extend(self.infer_effects_from_expr(
                    index,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                ));
                effects
            }
            Expression::Hash { pairs, .. } => {
                let mut effects = HashSet::new();
                for (k, v) in pairs {
                    effects.extend(self.infer_effects_from_expr(
                        k,
                        current_module,
                        inferred,
                        io_effect,
                        time_effect,
                    ));
                    effects.extend(self.infer_effects_from_expr(
                        v,
                        current_module,
                        inferred,
                        io_effect,
                        time_effect,
                    ));
                }
                effects
            }
            Expression::MemberAccess { object, .. }
            | Expression::TupleFieldAccess { object, .. } => self.infer_effects_from_expr(
                object,
                current_module,
                inferred,
                io_effect,
                time_effect,
            ),
            Expression::Match { scrutinee, arms, .. } => {
                let mut effects = self.infer_effects_from_expr(
                    scrutinee,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                );
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        effects.extend(self.infer_effects_from_expr(
                            guard,
                            current_module,
                            inferred,
                            io_effect,
                            time_effect,
                        ));
                    }
                    effects.extend(self.infer_effects_from_expr(
                        &arm.body,
                        current_module,
                        inferred,
                        io_effect,
                        time_effect,
                    ));
                }
                effects
            }
            Expression::Some { value, .. }
            | Expression::Left { value, .. }
            | Expression::Right { value, .. } => self.infer_effects_from_expr(
                value,
                current_module,
                inferred,
                io_effect,
                time_effect,
            ),
            Expression::Cons { head, tail, .. } => {
                let mut effects = self.infer_effects_from_expr(
                    head,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                );
                effects.extend(self.infer_effects_from_expr(
                    tail,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                ));
                effects
            }
            Expression::Perform { effect, args, .. } => {
                let mut effects = HashSet::new();
                for arg in args {
                    effects.extend(self.infer_effects_from_expr(
                        arg,
                        current_module,
                        inferred,
                        io_effect,
                        time_effect,
                    ));
                }
                effects.insert(*effect);
                effects
            }
            Expression::Handle { expr, effect, parameter, arms, .. } => {
                let mut effects = self.infer_effects_from_expr(
                    expr,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                );
                if let Some(parameter) = parameter {
                    effects.extend(self.infer_effects_from_expr(
                        parameter,
                        current_module,
                        inferred,
                        io_effect,
                        time_effect,
                    ));
                }
                effects.remove(effect);
                for arm in arms {
                    effects.extend(self.infer_effects_from_expr(
                        &arm.body,
                        current_module,
                        inferred,
                        io_effect,
                        time_effect,
                    ));
                }
                effects
            }
            Expression::Sealing { expr, .. } => {
                self.infer_effects_from_expr(expr, current_module, inferred, io_effect, time_effect)
            }

            Expression::NamedConstructor { fields, .. } => {
                let mut effects = HashSet::new();
                for field in fields {
                    if let Some(value) = &field.value {
                        effects.extend(self.infer_effects_from_expr(
                            value,
                            current_module,
                            inferred,
                            io_effect,
                            time_effect,
                        ));
                    }
                }
                effects
            }
            Expression::Spread { base, overrides, .. } => {
                let mut effects = self.infer_effects_from_expr(
                    base,
                    current_module,
                    inferred,
                    io_effect,
                    time_effect,
                );
                for field in overrides {
                    if let Some(value) = &field.value {
                        effects.extend(self.infer_effects_from_expr(
                            value,
                            current_module,
                            inferred,
                            io_effect,
                            time_effect,
                        ));
                    }
                }
                effects
            }
        }
    }

    fn infer_call_effects(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
        current_module: Option<Symbol>,
        inferred: &HashMap<ContractKey, HashSet<Symbol>>,
        _io_effect: Symbol,
        _time_effect: Symbol,
    ) -> HashSet<Symbol> {
        let mut effects = HashSet::new();
        let arity = arguments.len();
        match function {
            Expression::Identifier { name, .. } => {
                let mut resolved = false;
                if let Some(module_name) = current_module {
                    let key =
                        ContractKey { module_name: Some(module_name), function_name: *name, arity };
                    if let Some(found) = inferred.get(&key) {
                        effects.extend(self.resolve_call_effect_row_with_args(
                            found,
                            self.lookup_contract(Some(module_name), *name, arity).cloned(),
                            arguments,
                        ));
                        resolved = true;
                    }
                }
                if !resolved {
                    let key = ContractKey { module_name: None, function_name: *name, arity };
                    if let Some(found) = inferred.get(&key) {
                        effects.extend(self.resolve_call_effect_row_with_args(
                            found,
                            self.lookup_unqualified_contract(*name, arity).cloned(),
                            arguments,
                        ));
                        resolved = true;
                    }
                }
                if !resolved {
                    let name = self.sym(*name);
                    if let Some(primop) = Self::resolve_library_primop(name, arity)
                        .or_else(|| crate::core::CorePrimOp::from_name(name, arity))
                        && let Some(label) =
                            crate::syntax::builtin_effects::primop_fine_effect_label(primop)
                        && label != crate::syntax::builtin_effects::PANIC
                    {
                        effects.insert(self.interner.intern(label));
                    }
                }
            }
            Expression::MemberAccess { object, member, .. } => {
                if let Some(module_name) = self.resolve_module_name_from_expr(object) {
                    let key = ContractKey {
                        module_name: Some(module_name),
                        function_name: *member,
                        arity,
                    };
                    if let Some(found) = inferred.get(&key) {
                        effects.extend(self.resolve_call_effect_row_with_args(
                            found,
                            self.lookup_contract(Some(module_name), *member, arity).cloned(),
                            arguments,
                        ));
                    }
                }
            }
            _ => {}
        }
        effects
    }

    fn resolve_call_effect_row_with_args(
        &mut self,
        raw_effects: &HashSet<Symbol>,
        contract: Option<FnContract>,
        arguments: &[Expression],
    ) -> HashSet<Symbol> {
        use crate::compiler::effect_rows::{EffectRow, RowConstraint, solve_row_constraints};

        let mut effects_as_expr = Vec::new();
        for effect in raw_effects {
            effects_as_expr.push(EffectExpr::Named { name: *effect, span: Span::default() });
        }
        let required = EffectRow::from_effect_exprs(&effects_as_expr);

        let mut constraints = Vec::new();
        if let Some(contract) = contract {
            for (idx, argument) in arguments.iter().enumerate() {
                let Some(Some(TypeExpr::Function { params, effects: param_effects, .. })) =
                    contract.params.get(idx)
                else {
                    continue;
                };

                let expected = EffectRow::from_effect_exprs(param_effects);
                let Some(actual) = self.infer_argument_effect_row_for_inference(
                    argument,
                    params.len(),
                    raw_effects,
                    arguments,
                ) else {
                    continue;
                };
                constraints.push(RowConstraint::Eq(expected.clone(), actual.clone()));
                constraints.push(RowConstraint::Subset(expected, actual.clone()));
                for effect in param_effects {
                    self.collect_effect_expr_absence_constraints(effect, &actual, &mut constraints);
                }
            }
        }

        let solved = solve_row_constraints(&constraints);
        required.concrete_effects(&solved)
    }

    fn infer_argument_effect_row_for_inference(
        &mut self,
        argument: &Expression,
        expected_arity: usize,
        inferred_effects: &HashSet<Symbol>,
        call_arguments: &[Expression],
    ) -> Option<crate::compiler::effect_rows::EffectRow> {
        use crate::compiler::effect_rows::EffectRow;

        match argument {
            Expression::Function { effects, .. } => {
                Some(self.effect_row_from_function_effects(effects))
            }
            Expression::Identifier { name, .. } => {
                if let Some(local) = self.current_function_param_effect_row(*name) {
                    return Some(local);
                }

                self.lookup_unqualified_contract(*name, expected_arity)
                    .map(|contract| {
                        let mut set: HashSet<Symbol> = contract
                            .effects
                            .iter()
                            .flat_map(EffectExpr::normalized_names)
                            .collect();
                        if set.is_empty() {
                            set.extend(inferred_effects.iter().copied());
                        }
                        let effect_exprs: Vec<EffectExpr> = set
                            .into_iter()
                            .map(|name| EffectExpr::Named { name, span: Span::default() })
                            .collect();
                        EffectRow::from_effect_exprs(&effect_exprs)
                    })
                    .or_else(|| self.infer_argument_effect_row_from_hm(argument))
            }
            Expression::MemberAccess { object, member, .. } => self
                .resolve_module_name_from_expr(object)
                .and_then(|module| self.lookup_contract(Some(module), *member, expected_arity))
                .map(|contract| EffectRow::from_effect_exprs(&contract.effects))
                .or_else(|| self.infer_argument_effect_row_from_hm(argument)),
            _ => {
                let _ = call_arguments;
                self.infer_argument_effect_row_from_hm(argument)
            }
        }
    }

    fn infer_argument_effect_row_from_hm(&mut self, argument: &Expression) -> Option<EffectRow> {
        let HmExprTypeResult::Known(_) = self.hm_expr_type_strict_path(argument) else {
            return None;
        };
        self.inferred_function_row(argument)
    }

    /// The effects of the function `argument` is, as inferred.
    ///
    /// @KI-406: a parameter's declared row is found by name, and a `let` or a
    /// pattern may have given the name to another function since. The inferred
    /// type is that of the one in scope.
    pub(super) fn inferred_function_row(&mut self, argument: &Expression) -> Option<EffectRow> {
        let Some(InferType::Fun(_, _, effects)) = self.hm_expr_types.get(&argument.expr_id())
        else {
            return None;
        };
        let effects = effects.clone();

        let mut row = EffectRow::default();
        row.atoms.extend(effects.concrete().iter().copied());
        if let Some(tail) = effects.tail() {
            let synthetic = self.interner.intern(&format!("__hm_row_{tail}"));
            row.vars.insert(synthetic);
        }
        Some(row)
    }

    fn validate_main_entrypoint(&mut self, program: &Program) -> MainValidationState {
        let main_symbol = self.interner.intern("main");
        let mut mains: Vec<(Span, usize, Option<TypeExpr>)> = Vec::new();

        for statement in &program.statements {
            if let Statement::Function { name, parameters, return_type, span, .. } = statement
                && *name == main_symbol
            {
                mains.push((*span, parameters.len(), return_type.clone()));
            }
        }

        if mains.len() > 1 {
            let (first_span, _, _) = mains[0].clone();
            for (span, _, _) in mains.iter().skip(1) {
                self.errors.push(
                    Diagnostic::make_error_dynamic(
                        "E410",
                        "DUPLICATE MAIN FUNCTION",
                        ErrorType::Compiler,
                        "Program can contain only one top-level `fn main`.",
                        Some("Keep a single `fn main` entry point.".to_string()),
                        self.file_path.clone(),
                        *span,
                    )
                    .with_category(DiagnosticCategory::ModuleSystem)
                    .with_primary_label(*span, "duplicate `main` declaration")
                    .with_note_label(first_span, "first `main` declared here"),
                );
            }
        }

        let mut is_valid_signature = true;
        if let Some((main_span, param_count, return_type)) = mains.first() {
            if *param_count != 0 {
                is_valid_signature = false;
                self.errors.push(
                    Diagnostic::make_error_dynamic(
                        "E411",
                        "INVALID MAIN SIGNATURE",
                        ErrorType::Compiler,
                        "`fn main` cannot take parameters.",
                        Some("Define `fn main()` with zero parameters.".to_string()),
                        self.file_path.clone(),
                        *main_span,
                    )
                    .with_category(DiagnosticCategory::ModuleSystem)
                    .with_primary_label(*main_span, "`main` declared with parameters"),
                );
            }

            if let Some(ret) = return_type
                && !Self::is_unit_type_annotation(ret, &self.interner)
            {
                is_valid_signature = false;
                self.errors.push(
                    Diagnostic::make_error_dynamic(
                        "E412",
                        "INVALID MAIN RETURN TYPE",
                        ErrorType::Compiler,
                        "`fn main` must return `Unit` (or omit return type).",
                        Some("Change signature to `fn main() { ... }` or `-> Unit`.".to_string()),
                        self.file_path.clone(),
                        ret.span(),
                    )
                    .with_category(DiagnosticCategory::ModuleSystem)
                    .with_primary_label(ret.span(), "invalid `main` return type"),
                );
            }
        }

        MainValidationState {
            has_main: !mains.is_empty(),
            is_unique_main: mains.len() <= 1,
            is_valid_signature,
        }
    }

    fn contract_effect_sets(&self) -> HashMap<ContractKey, HashSet<Symbol>> {
        self.module_contracts
            .iter()
            .map(|(key, contract)| {
                let effects = contract
                    .effects
                    .iter()
                    .flat_map(EffectExpr::normalized_names)
                    .collect::<HashSet<_>>();
                (key.clone(), effects)
            })
            .collect()
    }

    fn validate_top_level_effectful_code(&mut self, program: &Program, has_main: bool) {
        let inferred = self.contract_effect_sets();
        let io_effect = crate::syntax::builtin_effects::io_effect_symbol(&mut self.interner);
        let time_effect = crate::syntax::builtin_effects::time_effect_symbol(&mut self.interner);
        let mut missing_root_reported = false;

        for statement in &program.statements {
            let (effects, span) = match statement {
                Statement::Expression { expression, span, .. } => (
                    self.infer_effects_from_expr(
                        expression,
                        None,
                        &inferred,
                        io_effect,
                        time_effect,
                    ),
                    *span,
                ),
                Statement::Let { value, span, .. }
                | Statement::LetDestructure { value, span, .. }
                | Statement::Assign { value, span, .. } => (
                    self.infer_effects_from_expr(value, None, &inferred, io_effect, time_effect),
                    *span,
                ),
                Statement::Return { value: Some(value), span } => (
                    self.infer_effects_from_expr(value, None, &inferred, io_effect, time_effect),
                    *span,
                ),
                _ => continue,
            };

            if effects.is_empty() {
                continue;
            }

            let mut effect_names: Vec<_> =
                effects.iter().map(|effect| self.sym(*effect).to_string()).collect();
            effect_names.sort();
            let effect_names = effect_names.join(", ");

            self.errors.push(
                Diagnostic::make_error_dynamic(
                    "E413",
                    "TOP-LEVEL EFFECT",
                    ErrorType::Compiler,
                    format!(
                        "Effectful operation is not allowed at top level (requires: {}).",
                        effect_names
                    ),
                    Some("Move this code into `fn main() with ... { ... }`.".to_string()),
                    self.file_path.clone(),
                    span,
                )
                .with_category(DiagnosticCategory::ModuleSystem)
                .with_primary_label(span, "top-level effectful expression"),
            );

            if !has_main && !missing_root_reported {
                self.errors.push(
                    Diagnostic::make_error_dynamic(
                        "E414",
                        "MISSING MAIN FUNCTION",
                        ErrorType::Compiler,
                        "Effectful program is missing `fn main` root effect handler.",
                        Some(
                            "Define `fn main() with ... { ... }` and move execution there."
                                .to_string(),
                        ),
                        self.file_path.clone(),
                        span,
                    )
                    .with_category(DiagnosticCategory::ModuleSystem)
                    .with_primary_label(span, "effectful top-level execution"),
                );
                missing_root_reported = true;
            }
        }
    }

    fn validate_main_root_effect_discharge(
        &mut self,
        program: &Program,
        main_state: MainValidationState,
    ) {
        if !(main_state.has_main && main_state.is_unique_main && main_state.is_valid_signature) {
            return;
        }
        let main_symbol = self.interner.intern("main");
        let io_effect = crate::syntax::builtin_effects::io_effect_symbol(&mut self.interner);
        let time_effect = crate::syntax::builtin_effects::time_effect_symbol(&mut self.interner);
        // Proposal 0161 B3: the decomposed labels are also root-dischargeable,
        // since they are exactly what `IO` / `Time` expand to.
        let console_effect = self.interner.intern(crate::syntax::builtin_effects::CONSOLE);
        let filesystem_effect = self.interner.intern(crate::syntax::builtin_effects::FILESYSTEM);
        let stdin_effect = self.interner.intern(crate::syntax::builtin_effects::STDIN);
        let env_effect = self.interner.intern(crate::syntax::builtin_effects::ENV);
        let process_effect = self.interner.intern(crate::syntax::builtin_effects::PROCESS);
        let clock_effect = self.interner.intern(crate::syntax::builtin_effects::CLOCK);
        let inferred = self.contract_effect_sets();

        let mut main_body = None;
        for statement in &program.statements {
            if let Statement::Function { name, body, .. } = statement
                && *name == main_symbol
            {
                main_body = Some(body);
                break;
            }
        }
        let Some(main_body) = main_body else {
            return;
        };

        let residual =
            self.infer_effects_from_block(main_body, None, &inferred, io_effect, time_effect);
        let debug_effect = self.interner.intern(crate::syntax::builtin_effects::DEBUG);
        let mut disallowed: Vec<Symbol> = residual
            .into_iter()
            .filter(|effect| {
                *effect != io_effect
                    && *effect != time_effect
                    && *effect != console_effect
                    && *effect != filesystem_effect
                    && *effect != stdin_effect
                    && *effect != env_effect
                    && *effect != process_effect
                    && *effect != clock_effect
                    && *effect != debug_effect
            })
            .collect();
        if disallowed.is_empty() {
            return;
        }

        disallowed.sort_by_key(|sym| self.sym(*sym).to_string());
        let effects_text = disallowed
            .iter()
            .map(|effect| self.sym(*effect).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        self.errors.push(
            Diagnostic::make_error_dynamic(
                "E406",
                "UNHANDLED ROOT EFFECT",
                ErrorType::Compiler,
                format!("`fn main` has undischarged effects: {}.", effects_text),
                Some(
                    "Handle these effects explicitly with `... handle Effect { ... }` before returning from `main`."
                        .to_string(),
                ),
                self.file_path.clone(),
                main_body.span,
            )
            .with_category(DiagnosticCategory::Effects)
            .with_primary_label(main_body.span, "undischarged effects at root boundary"),
        );
    }

    fn validate_strict_mode(&mut self, program: &Program, has_main: bool) {
        if self.strict_mode && self.strict_require_main && !has_main {
            self.errors.push(
                Diagnostic::make_error_dynamic(
                    "E415",
                    "MISSING MAIN FUNCTION (STRICT)",
                    ErrorType::Compiler,
                    "Strict mode requires `fn main()` for all programs.",
                    Some("Add `fn main() { ... }` as the program entrypoint.".to_string()),
                    self.file_path.clone(),
                    program.span,
                )
                .with_category(DiagnosticCategory::ModuleSystem)
                .with_primary_label(program.span, "no `main` entrypoint found"),
            );
        }

        for statement in &program.statements {
            self.validate_strict_mode_statement(statement, None);
        }
    }

    fn validate_strict_mode_statement(
        &mut self,
        statement: &Statement,
        module_name: Option<Symbol>,
    ) {
        match statement {
            Statement::Function {
                is_public,
                name,
                type_params,
                parameters,
                parameter_types,
                return_type,
                effects,
                span,
                ..
            } => {
                if self.strict_mode && *is_public {
                    if parameter_types.iter().any(Option::is_none) {
                        self.errors.push(
                            Diagnostic::make_error_dynamic(
                                "E416",
                                "STRICT FUNCTION ANNOTATION REQUIRED",
                                ErrorType::Compiler,
                                format!(
                                    "Public function `{}` must annotate all parameters in strict mode.",
                                    self.sym(*name)
                                ),
                                Some("Add explicit parameter types to the function signature.".to_string()),
                                self.file_path.clone(),
                                *span,
                            )
                            .with_category(DiagnosticCategory::ModuleSystem)
                            .with_primary_label(*span, "missing parameter type annotations"),
                        );
                    }

                    if return_type.is_none() {
                        self.errors.push(
                            Diagnostic::make_error_dynamic(
                                "E417",
                                "STRICT RETURN ANNOTATION REQUIRED",
                                ErrorType::Compiler,
                                format!(
                                    "Public function `{}` must declare a return type in strict mode.",
                                    self.sym(*name)
                                ),
                                Some("Add `-> Type` to the function signature.".to_string()),
                                self.file_path.clone(),
                                *span,
                            )
                            .with_category(DiagnosticCategory::ModuleSystem)
                            .with_primary_label(*span, "missing return type annotation"),
                        );
                    }
                }

                if self.strict_mode {
                    let missing_effects = self.strict_missing_ambient_effects(
                        module_name,
                        *name,
                        parameters.len(),
                        effects,
                    );
                    for effect_name in missing_effects {
                        let effect_text = self.sym(effect_name).to_string();
                        self.errors.push(
                            Diagnostic::make_error_dynamic(
                                "E418",
                                "STRICT EFFECT ANNOTATION REQUIRED",
                                ErrorType::Compiler,
                                format!(
                                    "Effectful function `{}` must declare `with {}` in strict mode.",
                                    self.sym(*name),
                                    effect_text,
                                ),
                                Some(format!(
                                    "Add explicit `with {}` to the function signature.",
                                    effect_text
                                )),
                                self.file_path.clone(),
                                *span,
                            )
                            .with_category(DiagnosticCategory::ModuleSystem)
                            .with_primary_label(*span, "missing explicit effect annotation"),
                        );
                    }
                }

                let allowed_type_params: HashSet<Symbol> =
                    type_params.iter().map(|param| param.name).collect();
                for ty in parameter_types.iter().flatten() {
                    self.error_on_unknown_type_expr(ty, &allowed_type_params);
                }
                if let Some(ret) = return_type {
                    self.error_on_unknown_type_expr(ret, &allowed_type_params);
                }
            }
            Statement::Let { type_annotation: Some(annotation), .. } => {
                self.error_on_unknown_type_expr(annotation, &HashSet::new());
            }
            Statement::Module { name, body, .. } => {
                for nested in &body.statements {
                    self.validate_strict_mode_statement(nested, Some(*name));
                }
            }
            _ => {}
        }
    }

    fn error_on_unknown_type_expr(&mut self, ty: &TypeExpr, allowed_type_params: &HashSet<Symbol>) {
        match ty {
            TypeExpr::Named { name, args, span } => {
                for arg in args {
                    self.error_on_unknown_type_expr(arg, allowed_type_params);
                }

                if self.is_known_annotation_type(*name, allowed_type_params) {
                    return;
                }

                let type_name = self.sym(*name).to_string();
                self.errors.push(
                    Diagnostic::make_error_dynamic(
                        "E423",
                        "UNKNOWN TYPE",
                        ErrorType::Compiler,
                        format!("I can't find a type named `{type_name}`."),
                        Some(
                            "Use a built-in type, an in-scope type parameter, or a declared ADT."
                                .to_string(),
                        ),
                        self.file_path.clone(),
                        *span,
                    )
                    .with_display_title("Unknown Type")
                    .with_category(DiagnosticCategory::TypeInference)
                    .with_primary_label(*span, "unknown type used here"),
                );
            }
            TypeExpr::Tuple { elements, .. } => {
                for element in elements {
                    self.error_on_unknown_type_expr(element, allowed_type_params);
                }
            }
            TypeExpr::Function { params, ret, .. } => {
                for param in params {
                    self.error_on_unknown_type_expr(param, allowed_type_params);
                }
                self.error_on_unknown_type_expr(ret, allowed_type_params);
            }
        }
    }

    fn is_known_annotation_type(
        &self,
        name: Symbol,
        allowed_type_params: &HashSet<Symbol>,
    ) -> bool {
        if allowed_type_params.contains(&name) {
            return true;
        }

        matches!(
            self.sym(name),
            "Int"
                | "Float"
                | "Bool"
                | "String"
                | "Unit"
                | "None"
                | "Never"
                | "List"
                | "Array"
                | "Map"
                | "Option"
                | "Either"
        ) || self.adt_registry.lookup_adt(name).is_some()
            || self.preloaded_adt_registry.lookup_adt(name).is_some()
            // Proposal 0179 Stage 6: an associated type is a real type name,
            // even though no ADT declares it. `Element<c>` in a signature is
            // an application of a class's type-level declaration, and whether
            // it reduces is inference's business, not name resolution's.
            || self.class_env.associated_type_class(name).is_some()
            // A transparent type alias is a real type name here. It is
            // rewritten to its expansion in Phase 1d, but this validation runs
            // during collection — before that — so without this the alias is
            // reported unknown and the expansion never gets the chance.
            // See KI-094.
            || self.transparent_type_aliases.contains_key(&name)
    }

    /// Resolve a constructor name to its `ConstructorInfo` across both the
    /// current compilation unit's ADT registry and the preloaded dependency
    /// registry, with an `exposed_bindings` fallback for short names that
    /// were brought into scope by `import M exposing (..)` / `exposing
    /// (Ctor, ...)`. Used by pattern-compile and ADT-arm sites that
    /// previously consulted only `self.adt_registry`.
    pub(super) fn lookup_constructor_resolved(&self, name: Symbol) -> Option<&ConstructorInfo> {
        if let Some(info) = self.adt_registry.lookup_constructor(name) {
            return Some(info);
        }
        if let Some(info) = self.preloaded_adt_registry.lookup_constructor(name) {
            return Some(info);
        }
        if let Some(&qualified) = self.exposed_bindings.get(&name) {
            if let Some(info) = self.adt_registry.lookup_constructor(qualified) {
                return Some(info);
            }
            if let Some(info) = self.preloaded_adt_registry.lookup_constructor(qualified) {
                return Some(info);
            }
        }
        None
    }

    fn strict_missing_ambient_effects(
        &self,
        module_name: Option<Symbol>,
        function_name: Symbol,
        arity: usize,
        declared_effects: &[EffectExpr],
    ) -> Vec<Symbol> {
        let key = ContractKey { module_name, function_name, arity };
        if self.sym(function_name).starts_with("__primop_") {
            return Vec::new();
        }
        let inferred = self.inferred_function_effects.get(&key).cloned().unwrap_or_default();
        if inferred.is_empty() {
            return Vec::new();
        }

        let mut declared: HashSet<Symbol> = HashSet::new();
        for effect in declared_effects {
            for name in effect.normalized_names() {
                declared.insert(name);
                if let Some(expanded) = self.effect_row_aliases.get(&name) {
                    declared.extend(expanded.normalized_names());
                }
            }
        }
        let mut missing = Vec::new();

        for effect in inferred {
            let effect_name = self.sym(effect);
            if effect_name == crate::syntax::builtin_effects::PANIC {
                continue;
            }
            let function_display = self.sym(function_name);
            if (function_display == "main" || function_display.starts_with("test_"))
                && matches!(
                    effect_name,
                    crate::syntax::builtin_effects::CONSOLE
                        | crate::syntax::builtin_effects::FILESYSTEM
                        | crate::syntax::builtin_effects::STDIN
                        | crate::syntax::builtin_effects::ENV
                        | crate::syntax::builtin_effects::PROCESS
                        | crate::syntax::builtin_effects::CLOCK
                )
            {
                continue;
            }
            if !declared.contains(&effect) {
                missing.push(effect);
            }
        }

        missing.sort_by_key(|effect| self.sym(*effect).to_string());
        missing
    }

    fn has_explicit_top_level_main_call(&self, program: &Program, main_symbol: Symbol) -> bool {
        program.statements.iter().any(|statement| {
            matches!(
                statement,
                Statement::Expression {
                    expression: Expression::Call { function, arguments, .. },
                    ..
                } if matches!(function.as_ref(), Expression::Identifier { name, .. } if *name == main_symbol)
                    && arguments.is_empty()
            )
        })
    }

    fn emit_main_entry_call(&mut self) {
        let main_symbol = self.interner.intern("main");
        let Some(main_binding) = self.symbol_table.resolve(main_symbol) else {
            return;
        };
        self.load_symbol(&main_binding);
        self.emit(OpCode::OpCall, &[0]);
        self.emit(OpCode::OpPop, &[]);
    }

    fn is_unit_type_annotation(ty: &TypeExpr, interner: &Interner) -> bool {
        match ty {
            TypeExpr::Named { name, args, .. } if args.is_empty() => {
                matches!(interner.resolve(*name), "Unit" | "None")
            }
            TypeExpr::Tuple { elements, .. } => elements.is_empty(),
            _ => false,
        }
    }

    #[inline]
    pub(super) fn sym(&self, s: Symbol) -> &str {
        self.interner.resolve(s)
    }

    pub(super) fn lookup_contract(
        &self,
        module_name: Option<Symbol>,
        function_name: Symbol,
        arity: usize,
    ) -> Option<&FnContract> {
        self.module_contracts.get(&ContractKey { module_name, function_name, arity })
    }

    pub(super) fn lookup_unqualified_contract(
        &self,
        function_name: Symbol,
        arity: usize,
    ) -> Option<&FnContract> {
        // A local definition shadows a top-level one, so a top-level function's
        // contract does not describe this call. Without this, `fn helper` inside
        // a function is checked against the top-level `helper`'s signature — an
        // `E300` whose two halves disagree, or an `E1000` at run time.
        // See KI-088.
        if self.symbol_table.is_bound_in_inner_scope(function_name) {
            return None;
        }
        if let Some(module_name) = self.current_module_prefix
            && let Some(contract) = self.lookup_contract(Some(module_name), function_name, arity)
        {
            return Some(contract);
        }

        self.lookup_contract(None, function_name, arity)
    }

    pub(super) fn lookup_runtime_contract(
        &self,
        module_name: Symbol,
        function_name: Symbol,
    ) -> Option<&FunctionContract> {
        self.cached_member_runtime_contracts.get(&(module_name, function_name))
    }

    pub(super) fn lookup_unqualified_runtime_contract(
        &self,
        function_name: Symbol,
    ) -> Option<&FunctionContract> {
        // A name this unit defines is not an imported one, whatever a module it
        // imports happens to call its own function. Without this, `fn sum(a, b)`
        // is checked against `Flow.List.sum`'s `List<Int> -> Int` contract and
        // every call to it is an `E300` — see KI-091.
        if self.unit_function_names.contains(&function_name) {
            return None;
        }
        if let Some(module_name) = self.current_module_prefix
            && let Some(contract) = self.lookup_runtime_contract(module_name, function_name)
        {
            return Some(contract);
        }

        // Resolve unqualified names with "explicit imports beat prelude" semantics:
        // a user-written `import Flow.Array exposing (..)` shadows the auto-injected
        // `Flow.List` for ambiguous names like `sum` (defined in both modules).
        // Without this, HashMap iteration order would non-deterministically pick
        // either module's contract.
        let mut prelude_match: Option<&FunctionContract> = None;
        for ((module, member), contract) in &self.cached_member_runtime_contracts {
            if *member != function_name || !self.imported_modules.contains(module) {
                continue;
            }
            let module_str = self.interner.try_resolve(*module).unwrap_or("");
            if FLOW_PRELUDE_MODULE_NAMES.contains(&module_str) {
                prelude_match = Some(contract);
            } else {
                return Some(contract);
            }
        }
        prelude_match
    }

    pub(super) fn module_member_function_is_public(
        &self,
        module_name: Symbol,
        member_name: Symbol,
    ) -> Option<bool> {
        self.module_function_visibility.get(&(module_name, member_name)).copied()
    }

    pub(super) fn module_member_adt_constructor_owner(
        &self,
        module_name: Symbol,
        member_name: Symbol,
    ) -> Option<Symbol> {
        if let Some(owner) = self.module_adt_constructors.get(&(module_name, member_name)).copied()
        {
            return Some(owner);
        }

        let member_text = self.sym(member_name);
        self.module_adt_constructors.iter().find_map(|((owner, ctor), adt)| {
            if *owner != module_name {
                return None;
            }
            let ctor_text = self.sym(*ctor);
            (ctor_text == member_text || ctor_text.rsplit('.').next() == Some(member_text))
                .then_some(*adt)
        })
    }

    pub(super) fn module_qualifier_text(&self, expr: &Expression) -> Option<String> {
        match expr {
            Expression::Identifier { name, .. } => Some(self.sym(*name).to_string()),
            Expression::MemberAccess { object, member, .. } => {
                Some(format!("{}.{}", self.module_qualifier_text(object)?, self.sym(*member)))
            }
            _ => None,
        }
    }

    /// The module that `name`, in front of a `.`, refers to.
    pub(super) fn module_called(&self, name: Symbol) -> Option<Symbol> {
        // A name the program binds is a value, not a module qualifier —
        // `let Math = { .. }` then `Math.square(5)` means the binding, not
        // `Flow.Math`. Modules are not entered in the symbol table, so a hit
        // here is always a real binding. See KI-093.
        if self.symbol_table.is_bound(name) {
            return None;
        }
        if let Some(target) = self.import_aliases.get(&name) {
            return Some(*target);
        }
        if self.imported_modules.contains(&name) || self.current_module_prefix == Some(name) {
            return Some(name);
        }
        let short = self.sym(name);
        if let Some(found) = self
            .imported_modules
            .iter()
            .copied()
            .find(|module| self.sym(*module).rsplit('.').next() == Some(short))
        {
            return Some(found);
        }
        if let Some(current) = self.current_module_prefix
            && self.sym(current).rsplit('.').next() == Some(short)
        {
            return Some(current);
        }
        None
    }

    pub(super) fn resolve_module_name_from_expr(&self, expr: &Expression) -> Option<Symbol> {
        if let Expression::Identifier { name, .. } = expr {
            return self.module_called(*name);
        }

        let qualifier = self.module_qualifier_text(expr)?;

        if let Some(found) =
            self.imported_modules.iter().copied().find(|module| self.sym(*module) == qualifier)
        {
            return Some(found);
        }

        if let Some(current) = self.current_module_prefix
            && self.sym(current) == qualifier
        {
            return Some(current);
        }

        self.module_contracts.keys().find_map(|key| {
            let module = key.module_name?;
            (self.sym(module) == qualifier).then_some(module)
        })
    }

    pub(super) fn effect_declared_ops(&self, effect: Symbol) -> Option<&HashSet<Symbol>> {
        self.effect_ops_registry.get(&effect)
    }

    pub(super) fn effect_op_signature(&self, effect: Symbol, op: Symbol) -> Option<&Scheme> {
        self.effect_op_signatures.get(&(effect, op))
    }

    pub(super) fn to_runtime_contract(&self, contract: &FnContract) -> Option<FunctionContract> {
        fn type_has_row_var(ty: &TypeExpr) -> bool {
            match ty {
                TypeExpr::Named { args, .. } => args.iter().any(type_has_row_var),
                TypeExpr::Tuple { elements, .. } => elements.iter().any(type_has_row_var),
                TypeExpr::Function { params, ret, effects, .. } => {
                    params.iter().any(type_has_row_var)
                        || type_has_row_var(ret)
                        || effects.iter().any(|effect| effect.row_var().is_some())
                }
            }
        }

        let has_row_var = contract.params.iter().flatten().any(type_has_row_var)
            || contract.ret.as_ref().is_some_and(type_has_row_var)
            || contract.effects.iter().any(|effect| effect.row_var().is_some());

        to_runtime_contract_checked(contract, &self.interner, &self.adt_contract_specs)
            .ok()
            .flatten()
            .or_else(|| {
                if contract.type_params.is_empty() && !has_row_var {
                    to_runtime_contract(contract, &self.interner)
                } else {
                    None
                }
            })
    }

    #[inline]
    pub(super) fn bind_static_type(&mut self, name: Symbol, ty: RuntimeType) {
        if let Some(scope) = self.static_type_scopes.last_mut() {
            scope.insert(name, ty);
        }
    }

    #[inline]
    pub(super) fn bind_effect_alias(&mut self, name: Symbol, effect: Symbol) {
        if let Some(scope) = self.effect_alias_scopes.last_mut() {
            scope.insert(name, effect);
        }
    }

    #[inline]
    pub(super) fn lookup_effect_alias(&self, name: Symbol) -> Option<Symbol> {
        self.effect_alias_scopes.iter().rev().find_map(|scope| scope.get(&name).copied())
    }

    pub(super) fn track_effect_alias_for_binding(&mut self, binding: Symbol, value: &Expression) {
        let Expression::Identifier { name, .. } = value else {
            return;
        };

        if let Some(effect) = self.lookup_effect_alias(*name) {
            self.bind_effect_alias(binding, effect);
        }
    }

    /// Compile with optional optimization and analysis passes.
    ///
    /// # Parameters
    /// - `optimize`: If true, applies AST transformations (desugar, constant fold, rename)
    /// - `analyze`: If true, collects analysis data (free vars, tail calls)
    ///
    /// # Transformations (when optimize=true)
    /// 1. Desugaring: Eliminates syntactic sugar (!!x → x, !(a==b) → a!=b)
    /// 2. Constant folding: Evaluates compile-time constants (2+3 → 5)
    /// 3. Rename pass: Applies identifier renaming map (currently identity/no-op)
    ///
    /// # Analysis (when analyze=true)
    /// 4. Free-variable analysis: Collects free symbols in the AST
    /// 5. Tail-position analysis: Collects call expressions in tail position
    ///
    pub fn compile_with_opts(
        &mut self,
        program: &Program,
        optimize: bool,
        analyze: bool,
    ) -> Result<(), Vec<Diagnostic>> {
        crate::shared::opt_bisect::set_module(&self.file_path);
        // Pointer-identity invariant for HM ExprTypeMap:
        // HM expression IDs are keyed by expression allocation addresses from the
        // Program passed to `compile`. All AST rewrites must happen before this call.
        // `program_to_compile` is therefore the single transformed Program consumed by
        // both HM inference and PASS 2 codegen validation in one invocation.
        // Apply optimizations only when requested.
        if optimize {
            use crate::ast::{constant_fold_with_interner, desugar, rename};
            let folding = crate::shared::pass_times::start("ast passes");
            let desugared = desugar(program.clone());
            let optimized = constant_fold_with_interner(desugared, &self.interner);
            // Rename pass (currently no-op, reserved for future alpha-conversion)
            let program_to_compile = rename(optimized, HashMap::new());
            drop(folding);

            // Collect analysis data if requested.
            if analyze {
                self.free_vars = collect_free_vars_in_program(&program_to_compile);
                self.analyze_enabled = true;
                self.tail_calls.clear();
            } else {
                self.free_vars.clear();
                self.tail_calls.clear();
                self.analyze_enabled = false;
            }

            // Enable two-phase inference with type-informed optimization (proposal 0077).
            self.type_optimize = true;
            self.compile(&program_to_compile)
        } else {
            // Borrow the original program directly for non-optimized paths.
            if analyze {
                self.free_vars = collect_free_vars_in_program(program);
                self.analyze_enabled = true;
                self.tail_calls.clear();
            } else {
                self.free_vars.clear();
                self.tail_calls.clear();
                self.analyze_enabled = false;
            }
            self.compile(program)
        }
    }

    /// Render the Core IR for the same AST shape consumed by the current
    /// compile configuration. Call this after a successful `compile_with_opts`.
    #[allow(clippy::result_large_err)]
    pub fn dump_core_with_opts(
        &mut self,
        program: &Program,
        optimize: bool,
        mode: crate::core::display::CoreDisplayMode,
    ) -> Result<String, Diagnostic> {
        let core = self.prepare_core_program(program, optimize, true)?;

        let ir_text = match mode {
            crate::core::display::CoreDisplayMode::Readable => {
                crate::core::display::display_program_readable(&core, &self.interner)
            }
            crate::core::display::CoreDisplayMode::Debug => {
                crate::core::display::display_program_debug(&core, &self.interner)
            }
        };
        Ok(ir_text)
    }

    /// Core as lowering leaves it, before any pass, with the types the lint
    /// checks.
    #[allow(clippy::result_large_err)]
    pub fn dump_lowered_core(
        &mut self,
        program: &Program,
        optimize: bool,
    ) -> Result<String, Diagnostic> {
        let program = self.program_to_lower(program, optimize);
        let core = self.lower_typed_core_from_program(&program, true, LintFlags::LOWERED)?;
        Ok(crate::core::display::display_program_debug(&core, &self.interner))
    }

    /// Lower to Core IR, then to LIR, and return a human-readable dump.
    #[allow(clippy::result_large_err)]
    pub fn dump_lir(&mut self, program: &Program, optimize: bool) -> Result<String, Diagnostic> {
        self.enable_owned_clones(program);
        let aether = self.prepare_backend_core_program_with_preloaded(program, optimize)?;
        let globals_map = self.build_globals_map();
        let lir = crate::lir::lower::lower_aether_program_with_interner(
            &aether,
            Some(&self.interner),
            Some(&globals_map),
        );
        Ok(crate::lir::lower::display_program(&lir))
    }

    /// Lower to Core IR, then to CFG IR, and return a human-readable dump.
    #[allow(clippy::result_large_err)]
    pub fn dump_cfg(&mut self, program: &Program, optimize: bool) -> Result<String, Diagnostic> {
        let prepared = self.prepare_program_for_lowering(program);
        self.apply_hm_final(&prepared.hm_final);
        let class_env_ref =
            if self.class_env.classes.is_empty() { None } else { Some(&self.class_env) };
        let (mut ir_program, _) = crate::cfg::lower_program_to_ir_typed(
            prepared.effective_program.as_ref(),
            &self.hm_expr_types,
            Some(&self.interner),
            optimize,
            Some(&self.type_env),
            Some(&self.type_records),
            class_env_ref,
            Some(&self.evidence_map),
            Some(self.module_member_schemes()),
            None,
        )?;
        crate::cfg::run_ir_pass_pipeline(&mut ir_program, &crate::cfg::IrPassContext)?;
        Ok(ir_program.to_string())
    }

    /// Lower program through LIR to an LLVM IR module (Proposal 0132 Phase 7).
    /// Returns the `LlvmModule` struct so the caller can inject target triple
    /// and data layout before rendering.
    #[cfg(feature = "llvm")]
    #[allow(clippy::result_large_err)]
    pub fn lower_to_lir_llvm_module(
        &mut self,
        program: &Program,
        optimize: bool,
    ) -> Result<crate::llvm::LlvmModule, Diagnostic> {
        self.enable_owned_clones(program);
        let aether = self.prepare_backend_core_program_with_preloaded(program, optimize)?;

        // Pass None for globals_map so ALL functions are lowered to LIR
        // functions (no GetGlobal). In native mode there's no VM globals
        // table, so every function must be compiled into the LLVM module.
        let _ = crate::lir::verify::take_stage_failure();
        let lir = crate::lir::lower::lower_aether_program_with_interner(
            &aether,
            Some(&self.interner),
            None,
        );
        // `--verify-each` (0190 §14): stop before emitting from a broken LIR.
        if let Some(error) = crate::lir::verify::take_stage_failure() {
            return Err(error);
        }
        let module = crate::lir::emit_llvm::emit_llvm_module(&lir);
        match crate::lir::verify::take_stage_failure() {
            Some(error) => Err(error),
            None => Ok(module),
        }
    }

    /// Lower a single module through LIR to an LLVM IR module while resolving
    /// imported public functions as external symbols rather than merged-program
    /// local binders.
    #[cfg(feature = "llvm")]
    #[allow(clippy::result_large_err)]
    pub fn lower_to_lir_llvm_module_per_module(
        &mut self,
        program: &Program,
        optimize: bool,
        emit_entry_main: bool,
    ) -> Result<crate::llvm::LlvmModule, Diagnostic> {
        let _ = crate::shared::pass_times::time("collection", || self.phase_collection(program));
        let effective_program = self.program_to_lower_with_preloaded(program, optimize);
        let mut pre_pass_core = None;
        let capture = self.debug_level.is_enabled().then_some(&mut pre_pass_core);
        self.intern_owned_clone_names(&effective_program.statements);
        // @KI-256: part b. A native module gives functions raw Int workers.
        self.raw_int_workers = true;
        let extern_symbols = self.build_native_extern_symbols(&effective_program);
        self.native_pure_imports = crate::aether::workers::pure_imports(&extern_symbols);
        let aether = self.lower_aether_from_program(
            &effective_program,
            optimize,
            true,
            capture,
            LintFlags::COMPILED,
        )?;
        if let Some(core) = &pre_pass_core {
            self.record_debug_info(core);
        }

        let has_named_main = effective_program.statements.iter().any(|statement| {
            matches!(
                statement,
                Statement::Function { name, .. } if self.sym(*name) == "main"
            )
        });
        let emit_main = emit_entry_main || has_named_main;
        // Derive an entry qualifier from the file path to prevent symbol
        // collisions with C runtime primops. E.g. "examples/day06.flx"
        // yields qualifier "day06", so user's `fn split` becomes `flux_day06_split`
        // instead of `flux_split` (which clashes with libflux_rt.a).
        let entry_qualifier = std::path::Path::new(&self.file_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.replace(['-', '.', ' '], "_"));
        let _ = crate::lir::verify::take_stage_failure();
        let lir = crate::lir::lower::lower_aether_program_with_interner_and_externs(
            &aether,
            Some(&self.interner),
            None,
            Some(&extern_symbols),
            Some(&self.native_byte_tags),
            emit_main,
            entry_qualifier.as_deref(),
        );
        // `--verify-each` (0190 §14): stop before emitting from a broken LIR.
        if let Some(error) = crate::lir::verify::take_stage_failure() {
            return Err(error);
        }
        // `-g`: lines, variables and types, as DWARF and, on MSVC targets,
        // CodeView for the PDB (0188 S11). Without it, lines alone, so a
        // panic can name the Flux frames it crossed (0188 S10a).
        let debug = Some(crate::lir::emit_debug::NativeDebug {
            file: self.file_path.clone(),
            codeview: cfg!(target_env = "msvc") && self.debug_level.is_enabled(),
            lines_only: !self.debug_level.is_enabled(),
        });
        let mut module = crate::lir::emit_llvm::emit_llvm_module_with_debug(
            &lir,
            false,
            false,
            false,
            debug.as_ref(),
        );
        if let Some(error) = crate::lir::verify::take_stage_failure() {
            return Err(error);
        }
        self.kept_core = Some(KeptCore::WithSignatures(Rc::new(aether.into_core())));
        // Name the module after its source, which the object file records.
        module.source_filename = Some(self.file_path.clone());
        Ok(module)
    }

    /// Dump LIR as LLVM IR text (Proposal 0132 Phase 7).
    #[cfg(feature = "llvm")]
    #[allow(clippy::result_large_err)]
    pub fn dump_lir_llvm(
        &mut self,
        program: &Program,
        optimize: bool,
    ) -> Result<String, Diagnostic> {
        let module = self.lower_to_lir_llvm_module(program, optimize)?;
        Ok(crate::llvm::render_module(&module))
    }

    fn build_globals_map(&self) -> HashMap<String, usize> {
        self.build_globals_map_with_aliases(&[])
    }

    /// Build a string-name → global index map from the compiler's symbol table.
    /// Maps both qualified ("Flow.List.map") and unqualified ("map") names so
    /// the LIR lowerer can resolve external variables regardless of naming.
    /// `extra_aliases` are (alias, module) pairs from the entry module's imports
    /// that weren't processed via CFG compilation.
    fn build_globals_map_with_aliases(
        &self,
        extra_aliases: &[(String, String)],
    ) -> HashMap<String, usize> {
        // Build reverse alias map: "Flow.Array" → ["Array"]
        let mut module_aliases: HashMap<String, Vec<String>> = HashMap::new();
        for (alias_sym, target_sym) in &self.import_aliases {
            let alias =
                self.interner.resolve(crate::syntax::Identifier::from(*alias_sym)).to_string();
            let target =
                self.interner.resolve(crate::syntax::Identifier::from(*target_sym)).to_string();
            module_aliases.entry(target).or_default().push(alias);
        }
        for (alias, target) in extra_aliases {
            module_aliases.entry(target.clone()).or_default().push(alias.clone());
        }

        let mut map = HashMap::new();
        // Sort by global index so later-defined globals overwrite earlier
        // unqualified names. Module members from non-prelude modules remain
        // qualified/alias-qualified only.
        let mut globals = self.symbol_table.global_definitions();
        globals.sort_by_key(|&(_, idx)| idx);
        let flow_prelude_modules: &[&str] = FLOW_PRELUDE_MODULE_NAMES;
        for (sym, idx) in globals {
            let name = self.interner.resolve(crate::syntax::Identifier::from(sym)).to_string();
            // Add qualified name (e.g. "Flow.Array.sort")
            map.insert(name.clone(), idx);
            if let Some((module, short)) = name.rsplit_once('.')
                && flow_prelude_modules.contains(&module)
            {
                map.insert(short.to_string(), idx);
            }
            // Add alias-qualified names (e.g. "Array.sort" for "Flow.Array.sort"
            // when "import Flow.Array as Array" is in effect).
            for (module_prefix, aliases) in &module_aliases {
                if let Some(suffix) = name.strip_prefix(module_prefix)
                    && let Some(suffix) = suffix.strip_prefix('.')
                {
                    for alias in aliases {
                        map.entry(format!("{alias}.{suffix}")).or_insert(idx);
                    }
                }
            }
        }
        map
    }

    /// The Core of `program`, the unit just compiled, with the borrow
    /// signatures its interface exports. It is there to take once, after a
    /// compile that succeeded.
    #[allow(clippy::result_large_err)]
    pub(crate) fn core_for_interface(
        &mut self,
        program: &Program,
    ) -> Result<Rc<crate::core::CoreProgram>, Diagnostic> {
        let _timer = crate::shared::pass_times::start("interface core");
        let kept = self.kept_core.take().expect("a compile that succeeds keeps its Core");
        let core = match kept {
            #[cfg(feature = "llvm")]
            KeptCore::WithSignatures(core) => return Ok(core),
            KeptCore::Simplified(core) => core,
        };
        // A field stored raw is only read, so the signatures depend on it.
        // Modules compiled one by one haven't noted their own constructors.
        self.collect_native_constructor_layouts(program);
        let preloaded_registry = self.build_preloaded_borrow_registry(program);
        let value_names = crate::aether::owned_values::intern_names(&core, &mut self.interner);
        crate::aether::core_with_borrow_signatures(
            &core,
            &self.interner,
            preloaded_registry,
            &value_names,
            &self.native_constructor_raw,
        )
        .map(Rc::new)
    }

    #[allow(clippy::result_large_err)]
    pub fn lower_aether_report_program(
        &mut self,
        program: &Program,
        optimize: bool,
    ) -> Result<crate::aether::AetherProgram, Diagnostic> {
        self.prepare_backend_core_program_with_preloaded(program, optimize)
    }

    /// The compile-time counts of `--metrics` over the program's own
    /// top-level functions (0190 S15, S11): Aether's counts, the same numbers
    /// `--dump-aether` shows per function, and the size of the Core they were
    /// planned from. The library's functions are left out, so a fixture's
    /// counts move only when its own code is compiled differently.
    #[allow(clippy::result_large_err)]
    pub fn program_metrics(
        &mut self,
        program: &Program,
        optimize: bool,
    ) -> Result<ProgramMetrics, Diagnostic> {
        let own: std::collections::HashSet<_> = program
            .statements
            .iter()
            .filter_map(|statement| match statement {
                Statement::Function { name, .. } => Some(*name),
                _ => None,
            })
            .collect();
        let program = self.program_to_lower_with_preloaded(program, optimize);
        let typed = self.lower_typed_core_from_program(&program, true, LintFlags::LOWERED)?;
        let unsolved =
            crate::core::passes::lint::types::check_types(&typed, Some(&self.interner)).unsolved;
        let (core, inline_sites) = self.lower_core_from_program_capturing(
            &program,
            optimize,
            true,
            None,
            LintFlags::LOWERED,
        )?;
        let aether = self.aether_from_core(&program, &core, inline_sites)?;
        let mut metrics = ProgramMetrics {
            core_unsolved_types: own.iter().filter_map(|name| unsolved.get(name)).sum(),
            ..Default::default()
        };
        for def in aether.defs().iter().filter(|def| own.contains(&def.name)) {
            metrics.aether.add(&crate::aether::collect_stats(&def.expr));
        }
        let own_defs = || aether.core.defs.iter().filter(|def| own.contains(&def.name));
        metrics.core_size = own_defs().map(|def| crate::core::passes::expr_size(&def.expr)).sum();
        // Aether's own binders have a representation and no type, so the count
        // is of the Core it was given.
        metrics.core_untyped_binders = core
            .defs
            .iter()
            .filter(|def| own.contains(&def.name))
            .map(crate::core::passes::lint::untyped_binders)
            .sum();
        Ok(metrics)
    }

    /// Render an Aether-native ownership report showing per-function lowering decisions.
    #[allow(clippy::result_large_err)]
    pub fn render_aether_report(
        &mut self,
        program: &Program,
        optimize: bool,
        debug: bool,
    ) -> Result<String, Diagnostic> {
        let aether = self.lower_aether_report_program(program, optimize)?;
        let fbip_diags = crate::aether::check_fbip::check_fbip_aether(&aether, &self.interner);
        let fbip_by_name = fbip_diags
            .diagnostics
            .iter()
            .map(|diag| (diag.function_name.as_str(), diag))
            .collect::<HashMap<_, _>>();

        let mut out = String::new();
        out.push_str("Aether Ownership Report\n");
        out.push_str("=======================\n\n");
        out.push_str("Note: Reuses and FBIP describe the Aether planner. BorrowedCallGuards are native call-site Dup/Drop safeguards; guarded calls may suppress a callee's reuse for those arguments.\n\n");

        let mut total = crate::aether::AetherStats::default();

        for def in aether.defs() {
            let stats = crate::aether::collect_stats(&def.expr);
            let verify_errors = crate::aether::verify::verify_def_contract_aether(
                &def.expr,
                def.borrow_signature.as_ref(),
            )
            .err()
            .unwrap_or_default();
            if stats.dups == 0
                && stats.drops == 0
                && stats.reuses == 0
                && stats.drop_specs == 0
                && stats.performs == 0
                && stats.handles == 0
                && stats.guarded_borrowed_args == 0
                && def.fip.is_none()
                && verify_errors.is_empty()
            {
                continue;
            }
            let name = self.interner.resolve(def.name);
            let fip_label = match def.fip {
                Some(crate::syntax::statement::FipAnnotation::Fip) => " @fip",
                Some(crate::syntax::statement::FipAnnotation::Fbip) => " @fbip",
                None => "",
            };
            let effect_label = if stats.performs > 0 || stats.handles > 0 {
                let mut tag = String::from(" [");
                let mut parts = Vec::new();
                if stats.performs > 0 {
                    parts.push(format!("yield×{}", stats.performs));
                }
                if stats.handles > 0 {
                    parts.push(format!("handle×{}", stats.handles));
                }
                tag.push_str(&parts.join(" "));
                tag.push(']');
                tag
            } else {
                String::new()
            };
            out.push_str(&format!("── fn {}{}{} ──\n", name, fip_label, effect_label));
            out.push_str(&format!("  {}\n", stats));
            out.push_str(&format!("  FreshAllocs: {}\n", stats.allocs));

            let verify_diags = crate::aether::verify::verify_diagnostics_aether(&def.expr);
            if verify_errors.is_empty() && verify_diags.is_empty() {
                out.push_str("  verifier: ok\n");
            } else {
                out.push_str("  verifier:\n");
                for err in verify_errors {
                    out.push_str(&format!("    - {:?}: {}\n", err.kind, err.message));
                }
                for diag in verify_diags {
                    out.push_str(&format!("    - {:?}: {}\n", diag.kind, diag.message));
                }
            }

            if let Some(fbip_diag) = fbip_by_name.get(name) {
                let fbip_status = if fbip_diag
                    .reasons
                    .contains(&crate::aether::fbip_analysis::FbipFailureReason::NoConstructors)
                    && !matches!(
                        fbip_diag.outcome,
                        crate::aether::fbip_analysis::FbipOutcome::NotProvable
                    ) {
                    "vacuous".to_string()
                } else {
                    match &fbip_diag.outcome {
                        crate::aether::fbip_analysis::FbipOutcome::Fip => "proved (fip)".into(),
                        crate::aether::fbip_analysis::FbipOutcome::Fbip { bound } => {
                            format!("proved (fbip({bound}))")
                        }
                        crate::aether::fbip_analysis::FbipOutcome::NotProvable => {
                            "NotProvable".into()
                        }
                    }
                };
                out.push_str(&format!("  fbip: {}\n", fbip_status));
                for detail in &fbip_diag.details {
                    out.push_str(&format!("    - {}\n", detail));
                }
            }

            if debug {
                out.push_str(&format!(
                    "  borrow signature: {}\n",
                    format_borrow_signature(def.borrow_signature.as_ref())
                ));

                let debug_details = collect_aether_debug_details(&def.expr, &self.interner);
                out.push_str(&render_debug_lines("call sites", &debug_details.call_sites));
                out.push_str(&render_debug_lines(
                    "guarded borrowed-call arguments",
                    &debug_details.guarded_borrowed_call_sites,
                ));
                out.push_str(&render_debug_lines("dups", &debug_details.dups));
                out.push_str(&render_debug_lines("drops", &debug_details.drops));
                out.push_str(&render_debug_lines("reuse", &debug_details.reuses));
            }

            let displayed =
                crate::aether::display::display_expr_readable(&def.expr, &self.interner);
            out.push_str(&displayed);
            out.push('\n');

            total.add(&stats);
        }

        out.push_str(&format!("\n── Total ──\n  {}\n  FreshAllocs: {}\n", total, total.allocs));
        Ok(out)
    }

    /// Every function's ownership plan, for the Lean checker (`aether::export`).
    #[allow(clippy::result_large_err)]
    pub fn dump_aether_plans(
        &mut self,
        program: &Program,
        optimize: bool,
    ) -> Result<String, Diagnostic> {
        let aether = self.lower_aether_report_program(program, optimize)?;
        Ok(crate::aether::export::export_program(&aether, &self.interner))
    }

    /// Dump an Aether-native ownership report showing per-function lowering decisions.
    #[allow(clippy::result_large_err)]
    pub fn dump_aether_report(
        &mut self,
        program: &Program,
        optimize: bool,
        debug: bool,
    ) -> Result<String, Diagnostic> {
        self.render_aether_report(program, optimize, debug)
    }

    pub fn compile(&mut self, program: &Program) -> Result<(), Vec<Diagnostic>> {
        if self.debug_tables_enabled() {
            self.pipe_sites.calls = program.pipe_calls.clone();
        }
        self.run_pipeline(program)
    }

    fn register_ir_function_symbols_from_backend(&mut self, functions: &[IrFunction]) {
        for function in functions {
            if let Some(name) = function.name {
                self.ir_function_symbols.insert(function.id, name);
            }
        }
    }

    pub(super) fn lookup_ir_function_symbol_by_raw_id(&self, raw_id: u32) -> Option<Symbol> {
        self.ir_function_symbols
            .iter()
            .find_map(|(function_id, symbol)| (function_id.0 == raw_id).then_some(*symbol))
    }

    /// Drop HM diagnostics that are redundant with a compiler boundary error.
    ///
    /// An HM diagnostic is considered redundant when an existing compiler error
    /// has the same error code, the same severity, and overlapping spans.
    /// The message text may differ (HM emits generic "Cannot unify X with Y"
    /// while the compiler emits more specific messages like "matching '+'
    /// operands"), but if code + severity + span overlap they describe the
    /// same semantic issue and the compiler's version is preferred.
    fn suppress_overlapping_hm_diagnostics(&self, hm_diagnostics: &mut Vec<Diagnostic>) {
        if self.errors.is_empty() || hm_diagnostics.is_empty() {
            let has_specific_hm_errors = hm_diagnostics.iter().any(|diag| {
                diag.severity() == crate::diagnostics::Severity::Error
                    && diag.code() != Some("E430")
            });
            if has_specific_hm_errors {
                hm_diagnostics.retain(|hm| !Self::is_expression_level_e430(hm));
            }
            return;
        }
        let has_specific_compiler_errors = self.errors.iter().any(|existing| {
            existing.severity() == crate::diagnostics::Severity::Error
                && existing.code() != Some("E430")
        });
        let has_specific_hm_errors = hm_diagnostics.iter().any(|diag| {
            diag.severity() == crate::diagnostics::Severity::Error && diag.code() != Some("E430")
        });
        let default_file = &self.file_path;
        hm_diagnostics.retain(|hm| {
            if (has_specific_compiler_errors || has_specific_hm_errors)
                && Self::is_expression_level_e430(hm)
            {
                return false;
            }
            // Suppress an HM diagnostic only when its span is equal to or
            // broader than a same-code compiler boundary error. A narrower
            // HM span refines the compiler's diagnostic — keep it so per-
            // element / per-arm precision from check mode (Proposal 0159)
            // is not eaten by the whole-value boundary check.
            !self.errors.iter().any(|existing| {
                existing.code() == hm.code()
                    && existing.severity() == hm.severity()
                    && Self::diagnostic_spans_overlap(existing, hm, default_file)
                    && !Self::hm_span_strictly_narrower(existing, hm)
            })
        });
    }

    fn is_expression_level_e430(diag: &Diagnostic) -> bool {
        // The message prefix distinguishes expression-level E430 (recursive
        // walker emission) from binding-level E430 (scheme-level emission).
        // Proposal 0167 Part 1 added "at the {boundary}" to the message, so
        // both "this expression." (legacy) and "this expression at" (new)
        // must match.
        diag.code() == Some("E430")
            && diag.message().is_some_and(|msg| {
                msg.starts_with("Could not determine a concrete type for this expression")
            })
    }

    fn hm_span_strictly_narrower(compiler: &Diagnostic, hm: &Diagnostic) -> bool {
        let (Some(c), Some(h)) = (compiler.span(), hm.span()) else {
            return false;
        };
        // hm span is strictly narrower (refines) when contained in compiler
        // span and not equal to it.
        Self::position_leq(c.start, h.start)
            && Self::position_leq(h.end, c.end)
            && (c.start != h.start || c.end != h.end)
    }

    fn diagnostic_spans_overlap(a: &Diagnostic, b: &Diagnostic, default_file: &str) -> bool {
        let (Some(a_span), Some(b_span)) = (a.span(), b.span()) else {
            return false;
        };
        let a_file = a.file().unwrap_or(default_file);
        let b_file = b.file().unwrap_or(default_file);
        if a_file != b_file {
            return false;
        }
        Self::spans_overlap(a_span, b_span)
    }

    fn spans_overlap(left: Span, right: Span) -> bool {
        Self::position_leq(left.start, right.end) && Self::position_leq(right.start, left.end)
    }

    fn position_leq(left: Position, right: Position) -> bool {
        left.line < right.line || (left.line == right.line && left.column <= right.column)
    }

    // Module Constants helper to emit any Value as a constant
    pub(super) fn emit_constant_value(&mut self, obj: Value) {
        match obj {
            Value::Boolean(true) => {
                self.emit(OpCode::OpTrue, &[]);
            }
            Value::Boolean(false) => {
                self.emit(OpCode::OpFalse, &[]);
            }
            Value::None => {
                self.emit(OpCode::OpNone, &[]);
            }
            Value::Unit => {
                self.emit(OpCode::OpUnit, &[]);
            }
            _ => {
                let idx = self.add_constant(obj);
                self.emit_constant_index(idx);
            }
        }
    }

    pub(super) fn emit_constant_index(&mut self, idx: usize) {
        if u16::try_from(idx).is_ok() {
            self.emit(OpCode::OpConstant, &[idx]);
        } else {
            self.emit(OpCode::OpConstantLong, &[idx]);
        }
    }

    pub(super) fn emit_closure_index(&mut self, idx: usize, num_free: usize) {
        self.emit(closure_op(idx, num_free), &[idx, num_free]);
    }

    pub(super) fn emit_array_count(&mut self, count: usize) {
        if u16::try_from(count).is_ok() {
            self.emit(OpCode::OpArray, &[count]);
        } else {
            self.emit(OpCode::OpArrayLong, &[count]);
        }
    }

    pub(super) fn emit_tuple_count(&mut self, count: usize) {
        self.emit(tuple_op(count), &[count]);
    }

    pub(super) fn emit_hash_count(&mut self, count: usize) {
        if u16::try_from(count).is_ok() {
            self.emit(OpCode::OpHash, &[count]);
        } else {
            self.emit(OpCode::OpHashLong, &[count]);
        }
    }

    pub(super) fn enter_scope(&mut self) {
        self.drain_def_log();
        self.scopes.push(CompilationScope::new());
        self.scope_index += 1;
        self.symbol_table = SymbolTable::new_enclosed(std::mem::take(&mut self.symbol_table));
        self.start_def_log();
        if let Some(span) = self.current_span {
            self.emit_site(crate::bytecode::debug_info::SiteKind::FnEntry, span);
        }
        self.static_type_scopes.push(HashMap::new());
        self.effect_alias_scopes.push(HashMap::new());
    }

    pub(super) fn leave_scope(
        &mut self,
    ) -> (Instructions, Vec<InstructionLocation>, Vec<String>, EffectSummary) {
        self.finish_scope_debug_tables();
        let scope = self.scopes.pop().unwrap();
        self.scope_index -= 1;
        if let Some(outer) = self.symbol_table.outer.take() {
            self.symbol_table = *outer;
        }
        let _ = self.static_type_scopes.pop();
        let _ = self.effect_alias_scopes.pop();

        (scope.instructions, scope.locations, scope.files, scope.effect_summary)
    }

    pub(super) fn enter_block_scope(&mut self) {
        self.drain_def_log();
        let mark = self.scopes[self.scope_index].locals.len();
        self.scopes[self.scope_index].block_marks.push(mark);
        let num_definitions = self.symbol_table.num_definitions;
        self.symbol_table = SymbolTable::new_block(std::mem::take(&mut self.symbol_table));
        self.symbol_table.num_definitions = num_definitions;
        self.start_def_log();
        self.static_type_scopes.push(HashMap::new());
        self.effect_alias_scopes.push(HashMap::new());
    }

    pub(super) fn leave_block_scope(&mut self) {
        self.drain_def_log();
        if let Some(mark) = self.scopes[self.scope_index].block_marks.pop() {
            self.close_locals_from(mark);
        }
        let num_definitions = self.symbol_table.num_definitions;
        if let Some(outer) = self.symbol_table.outer.take() {
            let mut outer = *outer;
            outer.num_definitions = num_definitions;
            self.symbol_table = outer;
        }
        let _ = self.static_type_scopes.pop();
        let _ = self.effect_alias_scopes.pop();
    }

    /// Compiles with `f` in a block scope, left again whether or not `f`
    /// finds an error.
    ///
    /// @KI-275: every nested block is compiled in one, so a name it binds can
    /// be one the block around it or another branch binds too.
    pub(super) fn in_block_scope<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.enter_block_scope();
        let result = f(self);
        self.leave_block_scope();
        result
    }

    pub fn bytecode(&self) -> Bytecode {
        Bytecode {
            instructions: self.scopes[self.scope_index].instructions.clone(),
            constants: self.constants.clone(),
            debug_info: Some(
                FunctionDebugInfo::new(
                    Some("<main>".to_string()),
                    self.scopes[self.scope_index].files.clone(),
                    self.scopes[self.scope_index].locations.clone(),
                )
                .with_effect_summary(self.scopes[self.scope_index].effect_summary),
            ),
        }
    }

    /// The current length of the top-level instruction stream — the offset at
    /// which the next compiled line's code will begin. The REPL captures this
    /// before compiling a line, then runs the full buffer from this offset so the
    /// new tail executes with correct (absolute) jump targets while earlier code
    /// is skipped (proposal 0176).
    pub fn top_level_instruction_len(&self) -> usize {
        self.scopes[self.scope_index].instructions.len()
    }

    pub fn module_cache_snapshot(&self) -> ModuleCacheSnapshot {
        ModuleCacheSnapshot {
            constants_len: self.constants.len(),
            instructions_len: self.scopes[self.scope_index].instructions.len(),
            global_definitions_len: self.symbol_table.global_bindings().len(),
        }
    }

    pub fn build_cached_module_bytecode(
        &self,
        snapshot: ModuleCacheSnapshot,
    ) -> CachedModuleBytecode {
        let scope = &self.scopes[self.scope_index];
        let constants = self.constants[snapshot.constants_len..].to_vec();
        let instructions = scope.instructions[snapshot.instructions_len..].to_vec();
        let referenced_globals =
            self.referenced_global_indices_in_artifact(&instructions, &constants);
        let mut globals: Vec<CachedModuleBinding> = self
            .symbol_table
            .global_bindings()
            .into_iter()
            .skip(snapshot.global_definitions_len)
            .map(|binding| CachedModuleBinding {
                name: self.sym(binding.name).to_string(),
                index: binding.index,
                span: binding.span,
                is_assigned: binding.is_assigned,
                kind: if self.preloaded_imported_globals.contains(&binding.name) {
                    crate::bytecode::bytecode_cache::module_cache::CachedModuleBindingKind::Imported
                } else {
                    crate::bytecode::bytecode_cache::module_cache::CachedModuleBindingKind::Defined
                },
            })
            .filter(|binding| {
                matches!(
                    binding.kind,
                    crate::bytecode::bytecode_cache::module_cache::CachedModuleBindingKind::Defined
                ) || referenced_globals.contains(&binding.index)
            })
            .collect();
        let named_indices: HashSet<usize> = globals.iter().map(|binding| binding.index).collect();
        globals.extend(self.synthetic_top_level_temp_bindings(
            &referenced_globals,
            &named_indices,
            snapshot.global_definitions_len,
        ));

        let relative_locations = scope
            .locations
            .iter()
            .filter(|location| location.offset >= snapshot.instructions_len)
            .map(|location| InstructionLocation {
                offset: location.offset - snapshot.instructions_len,
                location: location.location.clone(),
            })
            .collect();

        CachedModuleBytecode {
            globals,
            constants,
            instructions,
            debug_info: FunctionDebugInfo::new(None, scope.files.clone(), relative_locations)
                .with_effect_summary(scope.effect_summary),
        }
    }

    pub fn build_relocatable_module_bytecode(&self) -> CachedModuleBytecode {
        let _timer = crate::shared::pass_times::start("relocatable bytecode");
        let scope = &self.scopes[self.scope_index];
        let constants = self.constants.clone();
        let instructions = scope.instructions.clone();
        let referenced_globals =
            self.referenced_global_indices_in_artifact(&instructions, &constants);
        let mut globals: Vec<CachedModuleBinding> = self
            .symbol_table
            .global_bindings()
            .into_iter()
            .map(|binding| CachedModuleBinding {
                name: self.sym(binding.name).to_string(),
                index: binding.index,
                span: binding.span,
                is_assigned: binding.is_assigned,
                kind: if self.preloaded_imported_globals.contains(&binding.name) {
                    crate::bytecode::bytecode_cache::module_cache::CachedModuleBindingKind::Imported
                } else {
                    crate::bytecode::bytecode_cache::module_cache::CachedModuleBindingKind::Defined
                },
            })
            .filter(|binding| {
                matches!(
                    binding.kind,
                    crate::bytecode::bytecode_cache::module_cache::CachedModuleBindingKind::Defined
                ) || referenced_globals.contains(&binding.index)
            })
            .collect();
        let named_indices: HashSet<usize> = globals.iter().map(|binding| binding.index).collect();
        globals.extend(self.synthetic_top_level_temp_bindings(
            &referenced_globals,
            &named_indices,
            0,
        ));

        CachedModuleBytecode {
            globals,
            constants,
            instructions,
            debug_info: FunctionDebugInfo::new(None, scope.files.clone(), scope.locations.clone())
                .with_effect_summary(scope.effect_summary),
        }
    }

    /// Synthetic cache bindings for top-level transient global slots — anonymous
    /// `define_temp` results (e.g. a tuple-destructure scrutinee at file scope) —
    /// that this module's instructions reference but no named binding covers.
    /// The module linker remaps globals by name; without an entry it fails with
    /// "missing global mapping for local index N". The synthetic name embeds the
    /// module path so it stays unique across modules (each gets a distinct slot).
    fn synthetic_top_level_temp_bindings(
        &self,
        referenced_globals: &HashSet<usize>,
        named_indices: &HashSet<usize>,
        min_index: usize,
    ) -> Vec<CachedModuleBinding> {
        let mut indices: Vec<usize> = referenced_globals
            .iter()
            .copied()
            .filter(|index| *index >= min_index && !named_indices.contains(index))
            .collect();
        indices.sort_unstable();
        indices
            .into_iter()
            .map(|index| CachedModuleBinding {
                name: format!("__flux_top_temp_{}_{index}", self.file_path),
                index,
                span: crate::diagnostics::position::Span::default(),
                is_assigned: true,
                kind:
                    crate::bytecode::bytecode_cache::module_cache::CachedModuleBindingKind::Defined,
            })
            .collect()
    }

    fn referenced_global_indices_in_artifact(
        &self,
        instructions: &[u8],
        constants: &[Value],
    ) -> HashSet<usize> {
        let mut referenced = HashSet::new();
        self.collect_referenced_global_indices(instructions, constants, &mut referenced);
        referenced
    }

    fn collect_referenced_global_indices(
        &self,
        instructions: &[u8],
        constants: &[Value],
        referenced: &mut HashSet<usize>,
    ) {
        let mut ip = 0usize;
        while ip < instructions.len() {
            let op = crate::bytecode::op_code::OpCode::from(instructions[ip]);
            match op {
                crate::bytecode::op_code::OpCode::OpGetGlobal
                | crate::bytecode::op_code::OpCode::OpSetGlobal => {
                    referenced
                        .insert(crate::bytecode::op_code::read_u16(instructions, ip + 1) as usize);
                }
                _ => {}
            }
            ip += 1 + crate::bytecode::op_code::operand_widths(op).iter().sum::<usize>();
        }

        for constant in constants {
            if let Value::Function(function) = constant {
                self.collect_referenced_global_indices(&function.instructions, &[], referenced);
            }
        }
    }

    fn remap_cached_constant_symbols(&mut self, value: &Value) -> Value {
        match value {
            Value::HandlerDescriptor(desc) => Value::HandlerDescriptor(std::rc::Rc::new(
                crate::runtime::handler_descriptor::HandlerDescriptor {
                    effect: self.interner.intern(&desc.effect_name),
                    effect_name: desc.effect_name.clone(),
                    ops: desc.op_names.iter().map(|name| self.interner.intern(name)).collect(),
                    op_names: desc.op_names.clone(),
                    has_state: desc.has_state,
                    is_discard: desc.is_discard,
                    kind: desc.kind,
                },
            )),
            Value::PerformDescriptor(desc) => Value::PerformDescriptor(std::rc::Rc::new(
                crate::runtime::perform_descriptor::PerformDescriptor {
                    effect: self.interner.intern(&desc.effect_name),
                    op: self.interner.intern(&desc.op_name),
                    effect_name: desc.effect_name.clone(),
                    op_name: desc.op_name.clone(),
                },
            )),
            Value::Array(values) => Value::Array(std::rc::Rc::new(
                values.iter().map(|value| self.remap_cached_constant_symbols(value)).collect(),
            )),
            Value::Tuple(values) => Value::Tuple(std::rc::Rc::new(
                values.iter().map(|value| self.remap_cached_constant_symbols(value)).collect(),
            )),
            Value::Some(value) => {
                Value::Some(std::rc::Rc::new(self.remap_cached_constant_symbols(value)))
            }
            Value::Left(value) => {
                Value::Left(std::rc::Rc::new(self.remap_cached_constant_symbols(value)))
            }
            Value::Right(value) => {
                Value::Right(std::rc::Rc::new(self.remap_cached_constant_symbols(value)))
            }
            Value::Cons(cell) => crate::runtime::cons_cell::ConsCell::cons(
                self.remap_cached_constant_symbols(&cell.head),
                self.remap_cached_constant_symbols(&cell.tail),
            ),
            Value::Adt(adt) => Value::Adt(std::rc::Rc::new(crate::runtime::value::AdtValue {
                constructor: adt.constructor,
                fields: crate::runtime::value::AdtFields::from_vec(
                    adt.fields
                        .iter()
                        .map(|value| self.remap_cached_constant_symbols(value))
                        .collect(),
                ),
            })),
            _ => value.clone(),
        }
    }

    pub fn hydrate_cached_module_bytecode(&mut self, cached: &CachedModuleBytecode) {
        for binding in &cached.globals {
            let symbol = self.interner.intern(&binding.name);
            self.symbol_table.define_global_with_index(
                symbol,
                binding.index,
                binding.span,
                binding.is_assigned,
            );
            if matches!(
                binding.kind,
                crate::bytecode::bytecode_cache::module_cache::CachedModuleBindingKind::Imported
            ) {
                self.preloaded_imported_globals.insert(symbol);
            }
            self.file_scope_symbols.insert(symbol);
        }

        let remapped_constants = cached
            .constants
            .iter()
            .map(|value| self.remap_cached_constant_symbols(value))
            .collect::<Vec<_>>();
        self.constants.extend(remapped_constants);

        let base_offset = self.scopes[self.scope_index].instructions.len();
        self.scopes[self.scope_index].instructions.extend_from_slice(&cached.instructions);

        let mut file_id_map = HashMap::new();
        for (source_id, file) in cached.debug_info.files.iter().enumerate() {
            let target_id = self.ensure_scope_file(file) as u32;
            file_id_map.insert(source_id as u32, target_id);
        }

        for location in &cached.debug_info.locations {
            let remapped =
                location.location.as_ref().map(|entry| crate::bytecode::debug_info::Location {
                    file_id: file_id_map.get(&entry.file_id).copied().unwrap_or(entry.file_id),
                    span: entry.span,
                });
            self.scopes[self.scope_index].locations.push(InstructionLocation {
                offset: base_offset + location.offset,
                location: remapped,
            });
        }

        self.scopes[self.scope_index].effect_summary = merge_effect_summary(
            self.scopes[self.scope_index].effect_summary,
            cached.debug_info.effect_summary,
        );
        self.recompute_last_instructions();
    }

    pub fn imported_files(&self) -> Vec<String> {
        let mut files: Vec<String> = self.imported_files.iter().cloned().collect();
        files.sort();
        files
    }

    pub(super) fn current_instructions(&self) -> &Instructions {
        &self.scopes[self.scope_index].instructions
    }

    fn ensure_scope_file(&mut self, file: &str) -> usize {
        let files = &mut self.scopes[self.scope_index].files;
        if let Some((index, _)) = files.iter().enumerate().find(|(_, existing)| existing == &file) {
            index
        } else {
            files.push(file.to_string());
            files.len() - 1
        }
    }

    fn recompute_last_instructions(&mut self) {
        let instructions = &self.scopes[self.scope_index].instructions;
        let mut previous = EmittedInstruction::default();
        let mut last = EmittedInstruction::default();
        let mut ip = 0;

        while ip < instructions.len() {
            previous = last.clone();
            let op = OpCode::from(instructions[ip]);
            last = EmittedInstruction { opcode: Some(op), position: ip };
            ip += 1 + crate::bytecode::op_code::operand_widths(op).iter().sum::<usize>();
        }

        self.scopes[self.scope_index].previous_instruction = previous;
        self.scopes[self.scope_index].last_instruction = last;
    }

    fn instruction_len(op: OpCode) -> usize {
        1 + crate::bytecode::op_code::operand_widths(op).iter().sum::<usize>()
    }

    fn previous_instruction_before(&self, target_pos: usize) -> Option<(usize, OpCode)> {
        let instructions = &self.scopes[self.scope_index].instructions;
        let mut ip = 0;
        let mut previous = None;

        while ip < instructions.len() {
            let op = OpCode::from(instructions[ip]);
            if ip == target_pos {
                return previous;
            }
            previous = Some((ip, op));
            ip += Self::instruction_len(op);
        }

        None
    }

    fn decode_local_read_at(&self, pos: usize) -> Option<(usize, usize)> {
        let instructions = &self.scopes[self.scope_index].instructions;
        let op = OpCode::from(instructions[pos]);
        match op {
            OpCode::OpGetLocal => Some((instructions[pos + 1] as usize, 2)),
            OpCode::OpGetLocal0 => Some((0, 1)),
            OpCode::OpGetLocal1 => Some((1, 1)),
            _ => None,
        }
    }

    fn decode_get_local_get_local_at(&self, pos: usize) -> Option<(usize, usize)> {
        let instructions = &self.scopes[self.scope_index].instructions;
        if OpCode::from(instructions[pos]) == OpCode::OpGetLocalGetLocal {
            Some((instructions[pos + 1] as usize, instructions[pos + 2] as usize))
        } else {
            None
        }
    }

    fn can_fuse_trailing_region(&self, start: usize, new_len: usize) -> bool {
        let old_len = self.scopes[self.scope_index].instructions.len() - start;
        if new_len > old_len {
            return false;
        }
        // Check all interior positions: both operand bytes of the fused instruction
        // AND removed bytes. A jump target that previously pointed to the start of
        // a constituent instruction would land on an operand byte after fusion.
        for pos in start + 1..start + old_len {
            if self.has_jump_target_at(pos) {
                return false;
            }
        }
        true
    }

    fn rewrite_trailing_region(&mut self, start: usize, new_instruction: Instructions) {
        let first_location = self.scopes[self.scope_index]
            .locations
            .iter()
            .find(|location| location.offset == start)
            .and_then(|location| location.location.clone());

        self.scopes[self.scope_index].instructions.truncate(start);
        self.scopes[self.scope_index].instructions.extend_from_slice(&new_instruction);
        self.scopes[self.scope_index].locations.retain(|location| location.offset < start);
        self.scopes[self.scope_index]
            .locations
            .push(InstructionLocation { offset: start, location: first_location });
        self.recompute_last_instructions();
    }

    fn try_fuse_trailing_superinstructions(&mut self) {
        while self.try_fuse_trailing_superinstruction_once() {}
    }

    fn try_fuse_trailing_superinstruction_once(&mut self) -> bool {
        self.try_fuse_trailing_add_sub_locals()
            || self.try_fuse_trailing_constant_add()
            || self.try_fuse_trailing_local_is_adt()
            || self.try_fuse_trailing_set_local_pop()
            || self.try_fuse_trailing_call_arity()
            || self.try_fuse_trailing_tail_call1()
            || self.try_fuse_trailing_get_local_get_local()
    }

    fn try_fuse_trailing_add_sub_locals(&mut self) -> bool {
        let scope = &self.scopes[self.scope_index];
        let last = scope.last_instruction.clone();
        let fused_op = match last.opcode {
            Some(OpCode::OpAdd) => OpCode::OpAddLocals,
            Some(OpCode::OpSub) => OpCode::OpSubLocals,
            _ => return false,
        };
        let last_pos = last.position;

        if let Some((prev_pos, _)) = self.previous_instruction_before(last_pos) {
            if let Some((a, b)) = self.decode_get_local_get_local_at(prev_pos) {
                let new_instruction = make(fused_op, &[a, b]);
                if self.can_fuse_trailing_region(prev_pos, new_instruction.len()) {
                    self.rewrite_trailing_region(prev_pos, new_instruction);
                    return true;
                }
            }

            if let Some((b, len_b)) = self.decode_local_read_at(prev_pos)
                && let Some((prev_prev_pos, _)) = self.previous_instruction_before(prev_pos)
                && let Some((a, len_a)) = self.decode_local_read_at(prev_prev_pos)
                && prev_prev_pos + len_a == prev_pos
                && prev_pos + len_b == last_pos
            {
                let new_instruction = make(fused_op, &[a, b]);
                if self.can_fuse_trailing_region(prev_prev_pos, new_instruction.len()) {
                    self.rewrite_trailing_region(prev_prev_pos, new_instruction);
                    return true;
                }
            }
        }

        false
    }

    fn try_fuse_trailing_constant_add(&mut self) -> bool {
        let scope = &self.scopes[self.scope_index];
        let last = scope.last_instruction.clone();
        if last.opcode != Some(OpCode::OpAdd) {
            return false;
        }
        let Some((prev_pos, prev_op)) = self.previous_instruction_before(last.position) else {
            return false;
        };
        if prev_op != OpCode::OpConstant {
            return false;
        }
        let const_idx =
            crate::bytecode::op_code::read_u16(&scope.instructions, prev_pos + 1) as usize;
        let new_instruction = make(OpCode::OpConstantAdd, &[const_idx]);
        if !self.can_fuse_trailing_region(prev_pos, new_instruction.len()) {
            return false;
        }
        self.rewrite_trailing_region(prev_pos, new_instruction);
        true
    }

    fn try_fuse_trailing_local_is_adt(&mut self) -> bool {
        let scope = &self.scopes[self.scope_index];
        let last = scope.last_instruction.clone();
        if last.opcode != Some(OpCode::OpIsAdt) {
            return false;
        }
        let Some((prev_pos, _)) = self.previous_instruction_before(last.position) else {
            return false;
        };
        let Some((local_idx, _)) = self.decode_local_read_at(prev_pos) else {
            return false;
        };
        let const_idx =
            crate::bytecode::op_code::read_u16(&scope.instructions, last.position + 1) as usize;
        let new_instruction = make(OpCode::OpGetLocalIsAdt, &[local_idx, const_idx]);
        if !self.can_fuse_trailing_region(prev_pos, new_instruction.len()) {
            return false;
        }
        self.rewrite_trailing_region(prev_pos, new_instruction);
        true
    }

    fn try_fuse_trailing_set_local_pop(&mut self) -> bool {
        let scope = &self.scopes[self.scope_index];
        let last = scope.last_instruction.clone();
        if last.opcode != Some(OpCode::OpPop) {
            return false;
        }
        let Some((prev_pos, prev_op)) = self.previous_instruction_before(last.position) else {
            return false;
        };
        if prev_op != OpCode::OpSetLocal {
            return false;
        }
        let local_idx = scope.instructions[prev_pos + 1] as usize;
        let new_instruction = make(OpCode::OpSetLocalPop, &[local_idx]);
        if !self.can_fuse_trailing_region(prev_pos, new_instruction.len()) {
            return false;
        }
        self.rewrite_trailing_region(prev_pos, new_instruction);
        true
    }

    fn try_fuse_trailing_call_arity(&mut self) -> bool {
        let scope = &self.scopes[self.scope_index];
        let last = scope.last_instruction.clone();
        if last.opcode != Some(OpCode::OpCall) {
            return false;
        }
        let fused_op = match scope.instructions[last.position + 1] {
            0 => OpCode::OpCall0,
            1 => OpCode::OpCall1,
            2 => OpCode::OpCall2,
            _ => return false,
        };
        let new_instruction = make(fused_op, &[]);
        if !self.can_fuse_trailing_region(last.position, new_instruction.len()) {
            return false;
        }
        self.rewrite_trailing_region(last.position, new_instruction);
        true
    }

    fn try_fuse_trailing_tail_call1(&mut self) -> bool {
        let scope = &self.scopes[self.scope_index];
        let last = scope.last_instruction.clone();
        if last.opcode != Some(OpCode::OpTailCall) || scope.instructions[last.position + 1] != 1 {
            return false;
        }
        let new_instruction = make(OpCode::OpTailCall1, &[]);
        if !self.can_fuse_trailing_region(last.position, new_instruction.len()) {
            return false;
        }
        self.rewrite_trailing_region(last.position, new_instruction);
        true
    }

    fn try_fuse_trailing_get_local_get_local(&mut self) -> bool {
        let scope = &self.scopes[self.scope_index];
        let last = scope.last_instruction.clone();
        let Some((b, len_b)) = self.decode_local_read_at(last.position) else {
            return false;
        };
        let Some((prev_pos, _)) = self.previous_instruction_before(last.position) else {
            return false;
        };
        let Some((a, len_a)) = self.decode_local_read_at(prev_pos) else {
            return false;
        };
        if prev_pos + len_a != last.position {
            return false;
        }
        let new_instruction = make(OpCode::OpGetLocalGetLocal, &[a, b]);
        if !self.can_fuse_trailing_region(prev_pos, new_instruction.len()) {
            return false;
        }
        if len_a + len_b < new_instruction.len() {
            return false;
        }
        self.rewrite_trailing_region(prev_pos, new_instruction);
        true
    }

    pub(super) fn replace_last_pop_with_return(&mut self) {
        let scope = &self.scopes[self.scope_index];
        let pop_pos = scope.last_instruction.position;
        self.scopes[self.scope_index].instructions.truncate(pop_pos);
        self.scopes[self.scope_index]
            .instructions
            .extend_from_slice(&make(OpCode::OpReturnCheck, &[]));
        self.scopes[self.scope_index]
            .instructions
            .extend_from_slice(&make(OpCode::OpReturnValue, &[]));
        self.scopes[self.scope_index].locations.retain(|location| location.offset < pop_pos);
        self.scopes[self.scope_index].last_instruction.opcode = Some(OpCode::OpReturnValue);
        self.scopes[self.scope_index].last_instruction.position = pop_pos + 1;
    }

    pub(super) fn replace_last_local_read_with_return(&mut self) -> bool {
        let last = self.scopes[self.scope_index].last_instruction.clone();
        let pos = last.position;

        match last.opcode {
            Some(OpCode::OpGetLocal | OpCode::OpConsumeLocal) => {
                let local_idx = self.scopes[self.scope_index].instructions[pos + 1] as usize;
                self.replace_instruction(pos, make(OpCode::OpReturnLocal, &[local_idx]));
                self.scopes[self.scope_index].last_instruction.opcode = Some(OpCode::OpReturnLocal);
                true
            }
            Some(OpCode::OpGetLocal0 | OpCode::OpConsumeLocal0) => {
                // Expanding a 1-byte opcode to 2 bytes shifts all subsequent
                // positions.  If any jump targets the byte right after this
                // instruction it would land on the new operand byte instead of
                // a valid opcode.  Bail out and let the caller emit
                // OpReturnValue instead.
                if self.scopes[self.scope_index].instructions.len() == pos + 1
                    && self.has_jump_target_at(pos + 1)
                {
                    return false;
                }
                self.scopes[self.scope_index].instructions[pos] = OpCode::OpReturnLocal as u8;
                if self.scopes[self.scope_index].instructions.len() == pos + 1 {
                    self.scopes[self.scope_index].instructions.push(0u8);
                } else {
                    self.scopes[self.scope_index].instructions[pos + 1] = 0u8;
                }
                self.scopes[self.scope_index].last_instruction.opcode = Some(OpCode::OpReturnLocal);
                true
            }
            Some(OpCode::OpGetLocal1 | OpCode::OpConsumeLocal1) => {
                // Same guard as OpGetLocal0 — avoid corrupting jump targets.
                if self.scopes[self.scope_index].instructions.len() == pos + 1
                    && self.has_jump_target_at(pos + 1)
                {
                    return false;
                }
                self.scopes[self.scope_index].instructions[pos] = OpCode::OpReturnLocal as u8;
                if self.scopes[self.scope_index].instructions.len() == pos + 1 {
                    self.scopes[self.scope_index].instructions.push(1u8);
                } else {
                    self.scopes[self.scope_index].instructions[pos + 1] = 1u8;
                }
                self.scopes[self.scope_index].last_instruction.opcode = Some(OpCode::OpReturnLocal);
                true
            }
            _ => false,
        }
    }

    /// Scans the current scope's instruction stream for jump instructions
    /// targeting `target_pos`. Used by the superinstruction peephole to verify
    /// that fusing instructions at a position won't break jump targets.
    fn has_jump_target_at(&self, target_pos: usize) -> bool {
        use crate::bytecode::op_code::{operand_widths, read_u16};
        let instructions = &self.scopes[self.scope_index].instructions;
        let mut ip = 0;
        while ip < instructions.len() {
            let op = OpCode::from(instructions[ip]);
            match op {
                OpCode::OpJump
                | OpCode::OpJumpNotTruthy
                | OpCode::OpJumpTruthy
                | OpCode::OpCmpEqJumpNotTruthy
                | OpCode::OpCmpNeJumpNotTruthy
                | OpCode::OpCmpGtJumpNotTruthy
                | OpCode::OpCmpLeJumpNotTruthy
                | OpCode::OpCmpGeJumpNotTruthy => {
                    let target = read_u16(instructions, ip + 1) as usize;
                    if target == target_pos {
                        return true;
                    }
                    ip += 3;
                }
                _ => {
                    let widths = operand_widths(op);
                    ip += 1 + widths.iter().sum::<usize>();
                }
            }
        }
        false
    }

    pub(super) fn find_duplicate_name(names: &[Symbol]) -> Option<Symbol> {
        let mut seen = HashSet::new();
        for name in names {
            if !seen.insert(*name) {
                return Some(*name);
            }
        }
        None
    }

    /// Converts a `ConstCompileError` to a `Diagnostic`.
    pub(super) fn convert_const_compile_error(
        &self,
        err: module_constants::ConstCompileError,
        position: Position,
    ) -> Diagnostic {
        match err {
            module_constants::ConstCompileError::CircularDependency(cycle) => {
                let cycle_str = cycle.join(" -> ");
                Diagnostic::make_error(
                    &CIRCULAR_DEPENDENCY,
                    &[&cycle_str],
                    self.file_path.clone(),
                    Span::new(position, position),
                )
            }
            module_constants::ConstCompileError::EvalError { position: pos, error, .. } => {
                // Try to look up the error code in the registry to get proper title and type
                let (title, error_type) = lookup_error_code(error.code)
                    .map(|ec| (ec.title, ec.error_type))
                    .unwrap_or(("CONSTANT EVALUATION ERROR", ErrorType::Compiler));

                Diagnostic::make_error_dynamic(
                    error.code,
                    title,
                    error_type,
                    error.message,
                    error.hint,
                    self.file_path.clone(),
                    Span::new(pos, pos),
                )
            }
        }
    }

    pub(super) fn with_tail_position<F, R>(&mut self, in_tail: bool, f: F) -> R
    where
        F: FnOnce(&mut Self) -> R,
    {
        let saved = self.in_tail_position;
        self.in_tail_position = in_tail;
        let result = f(self);
        self.in_tail_position = saved;
        result
    }

    pub(super) fn with_consumable_local_use_counts<F, R>(
        &mut self,
        counts: HashMap<Symbol, usize>,
        f: F,
    ) -> R
    where
        F: FnOnce(&mut Self) -> R,
    {
        self.consumable_local_use_counts.push(counts);
        let result = f(self);
        self.consumable_local_use_counts.pop();
        result
    }

    /// Compiles a function's body with the last uses of its locals known.
    pub(super) fn with_last_uses<F, R>(&mut self, body: &Block, f: F) -> R
    where
        F: FnOnce(&mut Self) -> R,
    {
        self.last_uses.push(last_use::last_uses(body));
        let result = f(self);
        self.last_uses.pop();
        result
    }

    /// Whether `read` hands its local on for the last time in the body being
    /// compiled.
    pub(super) fn is_last_use(&self, read: ExprId) -> bool {
        self.last_uses.last().is_some_and(|reads| reads.contains(&read))
    }

    pub(super) fn current_consumable_local_use_counts(&self) -> Option<&HashMap<Symbol, usize>> {
        self.consumable_local_use_counts.last()
    }

    pub(super) fn with_function_context_with_param_effect_rows<F, R>(
        &mut self,
        num_params: usize,
        effects: &[EffectExpr],
        param_effect_rows: HashMap<Symbol, effect_rows::EffectRow>,
        f: F,
    ) -> R
    where
        F: FnOnce(&mut Self) -> R,
    {
        self.function_param_counts.push(num_params);
        let mut normalized_effects = Vec::new();
        for effect in effects {
            match effect {
                EffectExpr::RowVar { name, .. } if self.sym(*name) == "ambient" => {
                    if let Some(current) = self.current_function_effects() {
                        normalized_effects.extend(current.iter().copied());
                    }
                    normalized_effects.extend(self.handled_effects.iter().copied());
                }
                EffectExpr::RowVar { name, .. }
                    if self.sym(*name) == crate::syntax::select_desugar::SELECT_AMBIENT_ROW_VAR =>
                {
                    let enclosing = self
                        .function_effects
                        .iter()
                        .rev()
                        .nth(1)
                        .or_else(|| self.function_effects.last());
                    if let Some(effects) = enclosing {
                        normalized_effects.extend(effects.iter().copied());
                    }
                    normalized_effects.extend(self.handled_effects.iter().copied());
                }
                _ => normalized_effects.extend(effect.normalized_names()),
            }
        }
        self.function_effects.push(normalized_effects);
        self.function_param_effect_rows.push(param_effect_rows);
        self.captured_local_indices.push(HashSet::new());
        let result = f(self);
        self.captured_local_indices.pop();
        self.function_param_effect_rows.pop();
        self.function_effects.pop();
        self.function_param_counts.pop();
        result
    }

    pub(super) fn effect_row_from_function_effects(
        &self,
        effects: &[EffectExpr],
    ) -> effect_rows::EffectRow {
        let mut row = effect_rows::EffectRow::default();
        for effect in effects {
            match effect {
                EffectExpr::RowVar { name, .. }
                    if self.sym(*name) == crate::syntax::select_desugar::SELECT_AMBIENT_ROW_VAR =>
                {
                    let enclosing = self
                        .function_effects
                        .iter()
                        .rev()
                        .nth(1)
                        .or_else(|| self.function_effects.last());
                    if let Some(effects) = enclosing {
                        row.atoms.extend(effects.iter().copied());
                    }
                    row.atoms.extend(self.handled_effects.iter().copied());
                }
                _ => {
                    let piece = effect_rows::EffectRow::from_effect_expr(effect);
                    row.atoms.extend(piece.atoms);
                    row.vars.extend(piece.vars);
                }
            }
        }
        row
    }

    pub(super) fn current_function_effects(&self) -> Option<&[Symbol]> {
        self.function_effects.last().map(Vec::as_slice)
    }

    pub(super) fn current_function_param_effect_row(
        &self,
        name: Symbol,
    ) -> Option<effect_rows::EffectRow> {
        self.function_param_effect_rows.last().and_then(|rows| rows.get(&name).cloned())
    }

    /// The effect rows of the function-typed names a function's body can hand
    /// on: its own parameters, and those of the functions around it.
    ///
    /// @KI-406: without the outer ones, a nested function that handed on an
    /// outer callback was refused (E419), whatever it declared.
    pub(super) fn build_param_effect_rows(
        &self,
        parameters: &[Symbol],
        parameter_types: &[Option<TypeExpr>],
    ) -> HashMap<Symbol, effect_rows::EffectRow> {
        let mut rows = self.function_param_effect_rows.last().cloned().unwrap_or_default();
        for (index, param) in parameters.iter().enumerate() {
            let Some(Some(TypeExpr::Function { effects, .. })) = parameter_types.get(index) else {
                // It may shadow an outer callback.
                rows.remove(param);
                continue;
            };
            rows.insert(*param, effect_rows::EffectRow::from_effect_exprs(effects));
        }
        rows
    }

    /// Whether a call that performs `effect` here would reach the handler of
    /// a clause being compiled: the effect is the clause's own, and no
    /// `handle` inside the clause provides it.
    ///
    /// @KI-233: a clause runs outside its own handler, which the backends
    /// arrange by keeping such a handler off their tail-resumptive paths.
    /// They find it from a `perform` written in the clause; a call that
    /// performs the effect they can't see, as Core carries no effect rows,
    /// so such a call is still rejected here.
    pub(super) fn reaches_own_clause_handler(&self, effect: Symbol) -> bool {
        self.clause_effects.iter().any(|&(own, depth)| {
            own == effect
                && self.handled_effects.get(depth..).is_none_or(|inner| !inner.contains(&effect))
        })
    }

    /// The error for `what` (a perform, or a call that performs) reaching its
    /// own clause's handler; see [`Self::reaches_own_clause_handler`].
    pub(super) fn own_clause_handler_error(
        &self,
        effect: Symbol,
        what: String,
        span: Span,
    ) -> Box<Diagnostic> {
        let effect_name = self.sym(effect).to_string();
        Self::boxed(
            Diagnostic::make_error_dynamic(
                "E400",
                "CLAUSE PERFORMS ITS OWN EFFECT",
                ErrorType::Compiler,
                format!(
                    "{what} inside a clause of the `{effect_name}` handler would reach that same handler, which isn't supported yet."
                ),
                Some(format!(
                    "Perform `{effect_name}` in the handled code instead, or handle it again inside the clause."
                )),
                self.file_path.clone(),
                span,
            )
            .with_display_title("Clause Performs Its Own Effect")
            .with_category(DiagnosticCategory::Effects)
            .with_phase(crate::diagnostics::DiagnosticPhase::Effect)
            .with_primary_label(span, "reaches its own handler"),
        )
    }

    pub(super) fn with_handled_effect<F, R>(&mut self, effect: Symbol, f: F) -> R
    where
        F: FnOnce(&mut Self) -> R,
    {
        self.handled_effects.push(effect);
        let result = f(self);
        self.handled_effects.pop();
        result
    }

    /// Try to resolve a perform target at compile time.
    ///
    /// Searches the handler scope stack (innermost first) for a tail-resumptive
    /// handler matching the given effect and operation. Returns
    /// `Some((depth, arm_index))` if found, where depth is the distance from
    /// the top of the runtime handler stack (0 = innermost).
    pub(super) fn resolve_handler_statically(
        &self,
        effect: Symbol,
        op: Symbol,
    ) -> Option<(usize, usize)> {
        // Search from innermost handler outward.
        for (i, scope) in self.handler_scopes.iter().rev().enumerate() {
            if scope.effect == effect {
                if !scope.is_direct {
                    // Found the handler but it's not tail-resumptive —
                    // can't use indexed direct dispatch.
                    return None;
                }
                if let Some(arm_idx) = scope.ops.iter().position(|&o| o == op) {
                    return Some((i, arm_idx));
                }
                // Effect matches but operation not found — shouldn't happen
                // (validated earlier), fall through to runtime dispatch.
                return None;
            }
        }
        None
    }

    /// Try to resolve a perform target to an evidence binding.
    ///
    /// Returns the resolved binding for the synthetic `__ev_<Effect>_<Op>`
    /// symbol that holds the arm closure. When the matching handler scope sits
    /// in an enclosing function frame, `SymbolTable::resolve` promotes the
    /// binding to `SymbolScope::Free` so the nested closure captures it via
    /// the normal free-variable mechanism instead of trying to read an outer
    /// frame's local index directly.
    pub(super) fn resolve_evidence_binding(
        &mut self,
        effect: Symbol,
        op: Symbol,
    ) -> Option<crate::compiler::binding::Binding> {
        let ev_symbol = {
            let scope = self.handler_scopes.iter().rev().find(|s| s.effect == effect)?;
            let arm_idx = scope.ops.iter().position(|&o| o == op)?;
            scope.evidence_symbols.as_ref()?.get(arm_idx).copied()?
        };
        self.symbol_table.resolve(ev_symbol)
    }

    /// Emit bytecode that pushes an identity closure `fn(x) -> x` onto the stack.
    ///
    /// Used as the `resume` parameter for evidence-passing performs. The closure
    /// is compiled as a constant `OpReturnLocal(0)` function, shared across all
    /// evidence performs in the same compilation unit.
    pub(super) fn emit_identity_closure(&mut self) {
        use crate::bytecode::op_code::OpCode;
        use crate::runtime::value::Value;
        use std::sync::Arc;

        let instructions = vec![OpCode::OpReturnLocal as u8, 0];
        let func = Arc::new(crate::runtime::compiled_function::CompiledFunction::new(
            instructions,
            1,    // arity = 1
            1,    // num_locals = 1 (the parameter)
            None, // no name
        ));
        let fn_idx = self.add_constant(Value::Function(func));
        self.emit_closure_index(fn_idx, 0);
    }

    /// Effect-availability predicate consulted during the AST → bytecode
    /// pipeline (expression lowering, CFG primop emission, etc).
    ///
    /// **Three-way invariant** (proposal 0171, Track 4). Three passes ask
    /// "is effect E available here?" against three distinct data shapes:
    ///
    /// 1. **HM inference** — row algebra over `InferEffectRow`, source of
    ///    truth during type checking. Lives in
    ///    [`crate::ast::type_infer::effects`].
    /// 2. **CFG pre-validator** — `CompilerPhase::is_effect_in_declared`
    ///    in `statement.rs`, declared-only static check that intentionally
    ///    ignores synthesized handlers. Pre-pass safety gate.
    /// 3. **This predicate** — runtime view that walks
    ///    `current_function_effects()` *and* `handled_effects`. Used by
    ///    the lowering / bytecode emission paths.
    ///
    /// The directional contract: if HM unification succeeds for a fixture
    /// **and** the pre-validator accepts it, this predicate must accept
    /// the same effect. The pre-validator may reject earlier than HM /
    /// lowering would (it is conservative on declared-only state); it
    /// must never accept what this predicate later rejects. The 0165 bug
    /// where CFG pre-validation accepted a routed `perform` that lowering
    /// then rejected with E400 was a violation of this contract; it was
    /// closed by routing `Expression::Perform` through the same
    /// pre-validator entry that direct builtin calls use (see
    /// `block_has_effect_row_error` in `statement.rs`).
    ///
    /// `current_function_effects()` returning `None` means we are at
    /// top-level / not inside a tracked function; the predicate returns
    /// `true` so module-level effectful expressions are not policed by
    /// this gate. `Some(&[])` means a function explicitly declared zero
    /// effects, which correctly returns `false` for any required effect.
    pub(super) fn is_effect_available(&self, required: Symbol) -> bool {
        if self.current_function_effects().is_none() && self.handled_effects.is_empty() {
            return true;
        }
        self.current_function_effects().is_some_and(|effects| effects.contains(&required))
            || self.handled_effects.contains(&required)
    }

    /// Name-keyed view onto [`Self::is_effect_available`].
    ///
    /// Resolves the name to a `Symbol` via the read-only interner lookup
    /// and delegates. If the name has never been interned, no declared
    /// effect or handler could match it, so the predicate returns
    /// `false` directly. Keeping a single source-of-truth implementation
    /// avoids the drift this track was created to prevent.
    pub(super) fn is_effect_available_name(&self, required_name: &str) -> bool {
        if self.current_function_effects().is_none() && self.handled_effects.is_empty() {
            return true;
        }
        match self.interner.lookup(required_name) {
            Some(symbol) => self.is_effect_available(symbol),
            None => false,
        }
    }

    pub(super) fn current_function_captured_locals(&self) -> Option<&HashSet<usize>> {
        self.captured_local_indices.last()
    }

    pub(super) fn mark_captured_in_current_function(&mut self, local_index: usize) {
        if self.captured_local_indices.is_empty() {
            return;
        }

        let current_idx = self.captured_local_indices.len() - 1;
        self.captured_local_indices[current_idx].insert(local_index);
    }

    pub(super) fn is_flow_module_symbol(&self, name: Symbol) -> bool {
        self.sym(name) == "Flow"
    }

    pub(super) fn resolve_visible_symbol(&mut self, name: Symbol) -> Option<Binding> {
        self.symbol_table.resolve(name)
    }

    /// Resolve a bare `name` to a sibling member of the enclosing module.
    ///
    /// Module members live in the symbol table under the qualified key
    /// (`M.name`), so a bare-name lookup misses them. Callers use this to give
    /// a local definition priority over a same-named builtin, which resolves
    /// through a separate name+arity channel that never consults scope.
    ///
    /// Forward references are covered because `compile_module_statement`
    /// predeclares every member under its qualified name (PASS 1) before any
    /// body is compiled, so a call appearing above its definition still finds
    /// the member here.
    pub(super) fn current_module_member(&mut self, name: Symbol) -> Option<Binding> {
        let prefix = self.current_module_prefix?;
        let qualified = self.interner.intern_join(prefix, name);
        self.resolve_visible_symbol(qualified)
    }

    /// Whether a bare `name` inside the current module names a sibling member,
    /// and therefore shadows any same-named builtin. See
    /// [`current_module_member`](Self::current_module_member).
    pub(super) fn module_member_shadows_builtin(&mut self, name: Symbol) -> bool {
        self.current_module_member(name).is_some()
    }

    pub(super) fn resolve_library_primop(
        _name: &str,
        _arity: usize,
    ) -> Option<crate::core::CorePrimOp> {
        // No library-shaped functions currently lower to a primop. Kept as a
        // stable hook so future `Flow.*` → primop shortcuts can be added
        // without changing call sites.
        None
    }
}

pub(super) fn collect_tail_calls_from_ir(program: &IrProgram) -> Vec<TailCall> {
    let mut tail_calls = Vec::new();
    for function in program.functions() {
        // Build a map from BlockId to block for fast lookup.
        let block_map: std::collections::HashMap<_, _> =
            function.blocks.iter().map(|b| (b.id, b)).collect();

        for block in &function.blocks {
            match &block.terminator {
                // Explicit tail-call terminator emitted by the IR lowering for
                // self-tail-calls or direct tail-position calls at the statement level.
                IrTerminator::TailCall { metadata, .. } => {
                    if let Some(span) = metadata.span {
                        tail_calls.push(TailCall { span });
                    }
                }
                // Pattern produced by `lower_if_expression` for tail calls inside
                // if-branches: the call result is the last instruction and is passed
                // directly as the sole arg to a jump whose target block immediately
                // returns it (merge block with one param and no instructions).
                IrTerminator::Jump(target_id, jump_args, _) => {
                    let Some(last_instr) = block.instrs.last() else {
                        continue;
                    };
                    let IrInstr::Call { dest: call_dest, metadata, .. } = last_instr else {
                        continue;
                    };
                    if jump_args != &[*call_dest] {
                        continue;
                    }
                    let Some(target_block) = block_map.get(target_id) else {
                        continue;
                    };
                    if !target_block.instrs.is_empty() || target_block.params.len() != 1 {
                        continue;
                    }
                    let merge_param = target_block.params[0].var;
                    if matches!(
                        &target_block.terminator,
                        IrTerminator::Return(ret_var, _) if *ret_var == merge_param
                    ) && let Some(span) = metadata.span
                    {
                        tail_calls.push(TailCall { span });
                    }
                }
                _ => {}
            }
        }
    }
    tail_calls
}

impl Default for Compiler {
    fn default() -> Self {
        Self::new()
    }
}

/// `members` sorted by name, for loops whose side effects depend on order.
fn in_name_order<V>(members: &HashMap<String, V>) -> Vec<(&String, &V)> {
    let mut sorted: Vec<(&String, &V)> = members.iter().collect();
    sorted.sort_unstable_by_key(|&(name, _)| name);
    sorted
}
