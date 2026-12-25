//! Each value rule of the typed lint, on Core that keeps it and Core that
//! breaks it.

use super::{
    CoreLintErrorKind::{self, *},
    LintFlags,
    types::check_types,
};
use std::collections::HashMap;

use crate::{
    core::{passes::finish_lowering, *},
    diagnostics::position::{Position, Span},
    syntax::{
        interner::Interner, lexer::Lexer, parser::Parser, statement::Statement, symbol::Symbol,
    },
    types::{TypeVarId, infer_type::InferType, kind::Kind, type_env::TypeEnv},
};

pub(in crate::core::passes) const A: TypeVarId = 1;

pub(in crate::core::passes) fn s() -> Span {
    Span::default()
}

pub(in crate::core::passes) fn int(value: i64) -> CoreExpr {
    CoreExpr::Lit(CoreLit::Int(value), s())
}

pub(in crate::core::passes) fn boolean() -> CoreExpr {
    CoreExpr::Lit(CoreLit::Bool(true), s())
}

pub(in crate::core::passes) fn string() -> CoreExpr {
    CoreExpr::Lit(CoreLit::String("s".to_string()), s())
}

pub(in crate::core::passes) fn function(params: &[CoreType], result: CoreType) -> CoreType {
    CoreType::Function(params.to_vec(), CoreEffectRow::pure(), Box::new(result))
}

pub(in crate::core::passes) fn option(ty: CoreType) -> CoreType {
    CoreType::Option(Box::new(ty))
}

pub(in crate::core::passes) fn list(ty: CoreType) -> CoreType {
    CoreType::List(Box::new(ty))
}

pub(in crate::core::passes) fn primop(op: CorePrimOp, args: Vec<CoreExpr>) -> CoreExpr {
    CoreExpr::PrimOp { op, args, span: s() }
}

pub(in crate::core::passes) fn call(func: CoreExpr, args: Vec<CoreExpr>) -> CoreExpr {
    CoreExpr::App { func: Box::new(func), args, span: s() }
}

pub(in crate::core::passes) fn var(binder: CoreBinder) -> CoreExpr {
    CoreExpr::bound_var(&binder, s())
}

pub(in crate::core::passes) fn some(value: CoreExpr) -> CoreExpr {
    CoreExpr::Con { tag: CoreTag::Some, fields: vec![value], span: s() }
}

pub(in crate::core::passes) fn returning(value: CoreExpr) -> CoreExpr {
    CoreExpr::Return { value: Box::new(value), span: s() }
}

/// `match scrutinee { pat if guard -> rhs, ... }`
pub(in crate::core::passes) fn case(
    scrutinee: CoreExpr,
    alts: Vec<(CorePat, Option<CoreExpr>, CoreExpr)>,
) -> CoreExpr {
    let alts =
        alts.into_iter().map(|(pat, guard, rhs)| CoreAlt { pat, guard, rhs, span: s() }).collect();
    CoreExpr::Case { scrutinee: Box::new(scrutinee), alts, join_ty: None, span: s() }
}

/// A program being written, one definition's expression at a time.
pub(in crate::core::passes) struct Core(pub(in crate::core::passes) CoreProgram);

impl Core {
    pub(in crate::core::passes) fn new() -> Self {
        Self(CoreProgram::new(Vec::new(), Vec::new()))
    }

    /// The variable `id`, of type `ty`.
    pub(in crate::core::passes) fn binder(&mut self, id: u32, ty: CoreType) -> CoreBinder {
        let ty = self.0.types.intern(ty);
        CoreBinder::typed(CoreBinderId(id), Symbol::new(id), ty, &self.0.types)
    }

    pub(in crate::core::passes) fn typed(&mut self, expr: CoreExpr, ty: CoreType) -> CoreExpr {
        CoreExpr::Typed { expr: Box::new(expr), ty: self.0.types.intern(ty), span: s() }
    }

    pub(in crate::core::passes) fn lambda(
        params: Vec<CoreBinder>,
        result_ty: CoreType,
        body: CoreExpr,
    ) -> CoreExpr {
        CoreExpr::Lam {
            params,
            param_types: Vec::new(),
            result_ty: Some(result_ty),
            body: Box::new(body),
            span: s(),
        }
    }

    pub(in crate::core::passes) fn bind(
        var: CoreBinder,
        rhs: CoreExpr,
        body: CoreExpr,
    ) -> CoreExpr {
        CoreExpr::Let { var, rhs: Box::new(rhs), body: Box::new(body), span: s() }
    }

    /// Adds the definition `id`, of type `ty`.
    pub(in crate::core::passes) fn define(
        &mut self,
        id: u32,
        ty: CoreType,
        expr: CoreExpr,
    ) -> CoreBinder {
        let binder = self.binder(id, ty);
        self.0.defs.push(CoreDef {
            name: binder.name,
            binder,
            expr,
            is_dict_def: false,
            borrow_signature: None,
            result_ty: None,
            is_anonymous: false,
            is_recursive: false,
            fip: None,
            span: s(),
        });
        binder
    }

    /// The rules broken by the program with `expr` added as a definition of
    /// type `ty`.
    fn broken(mut self, ty: CoreType, expr: CoreExpr) -> Vec<CoreLintErrorKind> {
        self.define(0, ty, expr);
        check_types(&self.0, None).errors.iter().map(|error| error.kind).collect()
    }
}

/// `Λa. λx: a. x`
fn identity(core: &mut Core) -> CoreBinder {
    let x = core.binder(101, CoreType::Var(A));
    let vars = vec![(A, Kind::Type)];
    let lambda = Core::lambda(vec![x], CoreType::Var(A), var(x));
    let expr = CoreExpr::TyLam { vars: vars.clone(), expr: Box::new(lambda), span: s() };
    let ty = function(&[CoreType::Var(A)], CoreType::Var(A));
    core.define(100, CoreType::Forall(vars, Box::new(ty)), expr)
}

fn at(polymorphic: CoreBinder, tys: Vec<CoreType>) -> CoreExpr {
    CoreExpr::TyApp { expr: Box::new(var(polymorphic)), tys, span: s() }
}

#[test]
fn rule_1_a_name_has_the_type_recorded_for_its_use() {
    let use_at = |ty: CoreType| {
        let mut core = Core::new();
        let x = core.binder(1, CoreType::Int);
        let body = core.typed(var(x), ty.clone());
        core.broken(ty, Core::bind(x, int(1), body))
    };
    assert_eq!(use_at(CoreType::Int), []);
    assert_eq!(use_at(CoreType::Bool), [RecordedTypeMismatch]);
}

#[test]
fn rule_2_a_call_gives_each_parameter_an_argument_of_its_type() {
    let call_with = |args| {
        let mut core = Core::new();
        let x = core.binder(11, CoreType::Int);
        let lambda = Core::lambda(vec![x], CoreType::Int, var(x));
        let f = core.define(10, function(&[CoreType::Int], CoreType::Int), lambda);
        core.broken(CoreType::Int, call(var(f), args))
    };
    assert_eq!(call_with(vec![int(1)]), []);
    assert_eq!(call_with(vec![boolean()]), [CallMismatch]);
    assert_eq!(call_with(vec![int(1), int(2)]), [CallMismatch]);
}

#[test]
fn rule_2_only_a_function_is_called() {
    let mut core = Core::new();
    let x = core.binder(1, CoreType::Int);
    let body = call(var(x), vec![int(2)]);
    assert_eq!(core.broken(CoreType::Int, Core::bind(x, int(1), body)), [CallMismatch]);
}

#[test]
fn rule_3_a_type_argument_for_each_variable_of_its_kind() {
    let apply = |tys: Vec<CoreType>, arg, result| {
        let mut core = Core::new();
        let f = identity(&mut core);
        core.broken(result, call(at(f, tys), vec![arg]))
    };
    assert_eq!(apply(vec![CoreType::Int], int(1), CoreType::Int), []);
    assert_eq!(apply(vec![CoreType::Int], boolean(), CoreType::Int), [CallMismatch]);
    let two = vec![CoreType::Int, CoreType::Int];
    assert_eq!(apply(two, int(1), CoreType::Int), [TypeArgMismatch]);
    let row = vec![CoreType::Row(CoreEffectRow::pure())];
    assert!(apply(row, int(1), CoreType::Int).contains(&TypeArgMismatch));
}

#[test]
fn rule_3_only_a_polymorphic_value_takes_type_arguments() {
    let mut core = Core::new();
    let x = core.binder(1, CoreType::Int);
    let body = at(x, vec![CoreType::Int]);
    assert_eq!(core.broken(CoreType::Int, Core::bind(x, int(1), body)), [TypeArgMismatch]);
}

#[test]
fn rule_4_a_variable_has_the_type_of_what_it_is_bound_to() {
    let bound_to = |rhs| {
        let mut core = Core::new();
        let x = core.binder(1, CoreType::Int);
        core.broken(CoreType::Int, Core::bind(x, rhs, var(x)))
    };
    assert_eq!(bound_to(int(1)), []);
    assert_eq!(bound_to(string()), [BindingMismatch]);
}

#[test]
fn rule_4_a_function_gives_its_result_type() {
    let body = |body| {
        let lambda = Core::lambda(Vec::new(), CoreType::Int, body);
        Core::new().broken(function(&[], CoreType::Int), lambda)
    };
    assert_eq!(body(int(1)), []);
    assert_eq!(body(boolean()), [BindingMismatch]);
    assert_eq!(body(returning(int(1))), []);
    assert_eq!(body(returning(boolean())), [BindingMismatch]);
}

#[test]
fn rule_5_a_pattern_s_variable_has_the_type_of_its_part() {
    let matched = |part: CoreType| {
        let mut core = Core::new();
        let x = core.binder(1, part.clone());
        let scrutinee = core.typed(some(int(1)), option(CoreType::Int));
        let pat = CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Var(x)] };
        core.broken(CoreType::Bool, case(scrutinee, vec![(pat, None, boolean())]))
    };
    assert_eq!(matched(CoreType::Int), []);
    assert_eq!(matched(CoreType::String), [AlternativeMismatch]);
}

#[test]
fn rule_5_guards_are_bools_and_alternatives_agree() {
    let alts = |guard, second| {
        let alts =
            vec![(CorePat::Wildcard, Some(guard), int(1)), (CorePat::Wildcard, None, second)];
        Core::new().broken(CoreType::Int, case(int(0), alts))
    };
    assert_eq!(alts(boolean(), int(2)), []);
    assert_eq!(alts(int(1), int(2)), [AlternativeMismatch]);
    assert_eq!(alts(boolean(), string()), [AlternativeMismatch]);
}

/// Inference accepts `[h | t]` on an array: the arm never matches.
#[test]
fn a_pattern_its_value_cannot_match_is_allowed() {
    let mut core = Core::new();
    let head = core.binder(1, CoreType::Int);
    let pat =
        CorePat::Con { tag: CoreTag::Cons, fields: vec![CorePat::Var(head), CorePat::Wildcard] };
    assert_eq!(core.broken(CoreType::Int, case(boolean(), vec![(pat, None, var(head))])), []);
}

/// The type recorded for a `match` that always returns is of a value nobody
/// gets.
#[test]
fn a_match_that_always_returns_has_no_type() {
    let body = |rhs| {
        let mut matched = case(int(0), vec![(CorePat::Wildcard, None, rhs)]);
        let CoreExpr::Case { join_ty, .. } = &mut matched else { unreachable!() };
        *join_ty = Some(CoreType::String);
        let lambda = Core::lambda(Vec::new(), CoreType::Int, matched);
        Core::new().broken(function(&[], CoreType::Int), lambda)
    };
    assert_eq!(body(returning(int(1))), []);
    assert_eq!(body(string()), [BindingMismatch]);
}

#[test]
fn rule_6_operands_have_the_primitive_s_types() {
    let add = |op, left, right, ty| Core::new().broken(ty, primop(op, vec![left, right]));
    assert_eq!(add(CorePrimOp::IAdd, int(1), int(2), CoreType::Int), []);
    assert_eq!(add(CorePrimOp::IAdd, int(1), boolean(), CoreType::Int), [PrimOpMismatch]);
    // `Add` takes any one type, and gives it.
    assert_eq!(add(CorePrimOp::Add, string(), string(), CoreType::String), []);
    assert_eq!(add(CorePrimOp::Add, string(), int(1), CoreType::String), [PrimOpMismatch]);
    assert_eq!(add(CorePrimOp::Lt, int(1), int(2), CoreType::Bool), []);
    assert_eq!(add(CorePrimOp::Lt, int(1), int(2), CoreType::Int), [BindingMismatch]);
}

#[test]
fn rule_6_a_collection_s_elements_have_its_element_type() {
    let elements = |second| {
        let mut core = Core::new();
        let literal =
            core.typed(primop(CorePrimOp::MakeList, vec![int(1), second]), list(CoreType::Int));
        core.broken(list(CoreType::Int), literal)
    };
    assert_eq!(elements(int(2)), []);
    assert_eq!(elements(string()), [PrimOpMismatch]);
}

#[test]
fn rule_6_a_constructor_s_fields_have_their_declared_types() {
    let built = |value, ty: CoreType| {
        let mut core = Core::new();
        let value = core.typed(some(value), ty.clone());
        core.broken(ty, value)
    };
    assert_eq!(built(int(1), option(CoreType::Int)), []);
    assert_eq!(built(string(), option(CoreType::Int)), [ConstructorMismatch]);
    assert_eq!(built(int(1), list(CoreType::Int)), [ConstructorMismatch]);
}

#[test]
fn rule_6_a_tuple_has_the_field_read_from_it() {
    let field = |index| {
        let object = Box::new(primop(CorePrimOp::MakeTuple, vec![int(1), string()]));
        let read = CoreExpr::TupleField { object, index, span: s() };
        Core::new().broken(CoreType::String, read)
    };
    assert_eq!(field(1), []);
    assert_eq!(field(0), [BindingMismatch]);
    assert_eq!(field(2), [PrimOpMismatch]);
}

const EFFECT: u32 = 900;
const OPERATION: u32 = 901;

/// A program with the operation `(Int) -> Bool`.
fn with_operation() -> Core {
    let mut core = Core::new();
    let ty = function(&[CoreType::Int], CoreType::Bool);
    core.0.operations.insert((Symbol::new(EFFECT), Symbol::new(OPERATION)), ty);
    core
}

fn perform(args: Vec<CoreExpr>) -> CoreExpr {
    let (effect, operation) = (Symbol::new(EFFECT), Symbol::new(OPERATION));
    CoreExpr::Perform { effect, operation, args, span: s() }
}

#[test]
fn rule_7_an_operation_s_arguments_match_its_signature() {
    assert_eq!(with_operation().broken(CoreType::Bool, perform(vec![int(1)])), []);
    let wrong = with_operation().broken(CoreType::Bool, perform(vec![string()]));
    assert_eq!(wrong, [OperationMismatch]);
    let missing = with_operation().broken(CoreType::Bool, perform(Vec::new()));
    assert_eq!(missing, [OperationMismatch]);
}

#[test]
fn rule_7_a_clause_matches_its_operation_and_its_handler() {
    let handled = |param: CoreType, resumed: CoreType, result: CoreExpr| {
        let mut core = with_operation();
        let clause = CoreHandler {
            operation: Symbol::new(OPERATION),
            params: vec![core.binder(1, param)],
            param_types: Vec::new(),
            state: None,
            state_ty: None,
            resume: core.binder(2, function(&[resumed], CoreType::Bool)),
            resume_ty: None,
            body: result,
            span: s(),
        };
        let handle = CoreExpr::Handle {
            body: Box::new(perform(vec![int(1)])),
            effect: Symbol::new(EFFECT),
            parameter: None,
            handlers: vec![clause],
            span: s(),
        };
        core.broken(CoreType::Bool, handle)
    };
    assert_eq!(handled(CoreType::Int, CoreType::Bool, boolean()), []);
    assert_eq!(handled(CoreType::String, CoreType::Bool, boolean()), [OperationMismatch]);
    assert_eq!(handled(CoreType::Int, CoreType::Int, boolean()), [OperationMismatch]);
    assert_eq!(handled(CoreType::Int, CoreType::Bool, int(1)), [OperationMismatch]);
}

/// A type inference left unsolved stands for any type, and each time it does
/// is counted.
#[test]
fn an_unsolved_type_matches_anything_and_is_counted() {
    let mut core = Core::new();
    let x = core.binder(1, CoreType::Var(A));
    core.define(0, CoreType::Int, Core::bind(x, string(), var(x)));
    let check = check_types(&core.0, None);
    assert_eq!(check.errors.len(), 0);
    assert_eq!(check.unsolved[&Symbol::new(0)], 2);

    // Bound by a `TyLam`, it is a type of its own.
    let mut core = Core::new();
    let x = core.binder(1, CoreType::Var(A));
    let vars = vec![(A, Kind::Type)];
    let expr = Box::new(Core::bind(x, string(), var(x)));
    let expr = CoreExpr::TyLam { vars: vars.clone(), expr, span: s() };
    let ty = CoreType::Forall(vars, Box::new(CoreType::Var(A)));
    assert_eq!(core.broken(ty, expr), [BindingMismatch]);
}

/// Where inference let two types disagree, the lint does too, but only at
/// that expression.
#[test]
fn a_mismatch_inference_accepted_is_allowed_where_it_is() {
    let accepted = Span::new(Position::new(3, 1), Position::new(3, 4));
    let wrong = |span| CoreExpr::Lit(CoreLit::String("s".to_string()), span);
    let program = |second| {
        let mut core = Core::new();
        core.0.accepted_mismatches.insert(accepted);
        let (x, y) = (core.binder(1, CoreType::Int), core.binder(2, CoreType::Int));
        core.broken(CoreType::Int, Core::bind(x, wrong(accepted), Core::bind(y, second, var(x))))
    };
    assert_eq!(program(int(1)), []);
    assert_eq!(program(wrong(s())), [BindingMismatch]);
}

/// What the rules find stops the compile that asked for them, and says how to
/// go on without them.
#[test]
fn a_broken_rule_is_a_compiler_bug_with_a_way_past_it() {
    let program = |value| {
        let mut core = Core::new();
        core.define(0, CoreType::Int, value);
        core.0
    };
    let finish =
        |mut program, flags| finish_lowering(&mut program, None, None, flags).map_err(Box::new);
    assert!(finish(program(int(1)), LintFlags::COMPILED).is_ok());
    assert!(finish(program(string()), LintFlags::LOWERED).is_ok());

    let error = finish(program(string()), LintFlags::COMPILED).unwrap_err();
    assert_eq!(error.code(), Some("E998"));
    assert!(error.message().is_some_and(|message| message.contains("compiler bug")));
    assert!(error.hints().iter().any(|hint| hint.text.contains("FLUX_CORE_TYPES=0")));
}

/// The rules trust an `intrinsic fn`'s declaration, so two of one primitive
/// must declare the same type, their effects aside.
#[test]
fn intrinsics_of_one_primitive_declare_one_type() {
    let library = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("lib/Flow");
    let mut interner = Interner::new();
    let mut declared: HashMap<CorePrimOp, Vec<(String, Vec<InferType>)>> = HashMap::new();
    for entry in std::fs::read_dir(library).expect("the library is there") {
        let source = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let mut parser = Parser::new(Lexer::new_with_interner(source, interner));
        let program = parser.parse_program();
        interner = parser.take_interner();
        for_each_intrinsic(&program.statements, &interner, &mut |op, name, ty| {
            declared.entry(op).or_default().push((name, ty));
        });
    }
    assert!(declared.len() > 100, "only {} primitives were read", declared.len());

    let mut differ: Vec<_> = declared
        .into_iter()
        .filter(|(_, uses)| uses.iter().any(|(_, ty)| *ty != uses[0].1))
        .map(|(op, _)| op)
        .collect();
    // @KI-147: `array_get` is declared to give an element and gives an
    // `Option`, as `Flow.Array.get` says.
    differ.retain(|op| *op != CorePrimOp::ArrayGet);
    assert_eq!(differ, []);
}

/// Calls `found` with the primitive, the name, and the parameters' and
/// result's types of each `intrinsic fn` in `statements`.
fn for_each_intrinsic(
    statements: &[Statement],
    interner: &Interner,
    found: &mut impl FnMut(CorePrimOp, String, Vec<InferType>),
) {
    for statement in statements {
        match statement {
            Statement::Module { body, .. } => for_each_intrinsic(&body.statements, interner, found),
            Statement::Function {
                name,
                type_params,
                parameter_types,
                return_type,
                intrinsic: Some(op),
                ..
            } => {
                let vars = type_params.iter().map(|param| param.name).zip(0..).collect();
                let (mut rows, mut next) = (HashMap::new(), type_params.len() as TypeVarId);
                let types = parameter_types.iter().chain([return_type]).flatten();
                let types = types
                    .map(|ty| {
                        TypeEnv::convert_type_expr_rec(ty, &vars, interner, &mut rows, &mut next)
                            .expect("an intrinsic's types are written in full")
                    })
                    .collect();
                found(*op, interner.resolve(*name).to_string(), types);
            }
            _ => {}
        }
    }
}
