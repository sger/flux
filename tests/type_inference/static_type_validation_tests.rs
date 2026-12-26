//! Unit tests for the post-inference static type validation infrastructure.
//!
//! Covers:
//! - `validate_static_types()` — E430 rejection of unresolved fallback residue
//! - `ClassEnv` validation — E440 (duplicate class), E441 (unknown class),
//!   E442 (missing method), E443 (duplicate instance)
//! - `solve_class_constraints()` — E444 (no instance for concrete type)
//! - `generate_dispatch_functions()` — mangled instance method generation

use std::collections::{HashMap, HashSet};

use flux::{
    ast::type_infer::{InferProgramConfig, InferProgramResult, TypeArg, infer_program},
    ast::visit::{Visitor, walk_expr},
    diagnostics::{DiagnosticBuilder, compiler_errors::UNDEFINED_VARIABLE, diagnostic_for},
    syntax::{
        block::Block, expression::Expression, interner::Interner, lexer::Lexer, parser::Parser,
        program::Program, statement::Statement,
    },
    types::{
        class_env::ClassEnv,
        class_solver::{solve_class_constraint_tree, solve_class_constraints},
        infer_effect_row::InferEffectRow,
        infer_type::InferType,
        scheme::{Scheme, generalize},
        type_constructor::TypeConstructor,
        type_env::TypeEnv,
    },
};

// ─────────────────────────────────────────────────────────────────────────────
// Helpers
// ─────────────────────────────────────────────────────────────────────────────

fn parse(source: &str) -> (Program, Interner) {
    let mut parser = Parser::new(Lexer::new(source));
    let program = parser.parse_program();
    assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
    let interner = parser.take_interner();
    (program, interner)
}

fn expression_ids(block: &Block) -> HashSet<flux::syntax::expression::ExprId> {
    struct Collector {
        ids: HashSet<flux::syntax::expression::ExprId>,
    }

    impl<'ast> Visitor<'ast> for Collector {
        fn visit_expr(&mut self, expr: &'ast Expression) {
            self.ids.insert(expr.expr_id());
            walk_expr(self, expr);
        }
    }

    let mut collector = Collector { ids: HashSet::new() };
    collector.visit_block(block);
    collector.ids
}

fn infer(source: &str) -> (InferProgramResult, Program, Interner) {
    let mut parser = Parser::new(Lexer::new(source));
    let program = parser.parse_program();
    assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
    let mut interner = parser.take_interner();
    let flow_sym = interner.intern("Flow");
    let mut effect_op_sigs = HashMap::new();

    fn effect_op_scheme(
        interner: &flux::syntax::interner::Interner,
        type_expr: &flux::syntax::type_expr::TypeExpr,
    ) -> Scheme {
        fn collect_implicit_type_params(
            interner: &flux::syntax::interner::Interner,
            ty: &flux::syntax::type_expr::TypeExpr,
            out: &mut HashSet<flux::syntax::Identifier>,
        ) {
            match ty {
                flux::syntax::type_expr::TypeExpr::Named { name, args, .. } => {
                    if interner
                        .resolve(*name)
                        .chars()
                        .next()
                        .is_some_and(|ch| ch.is_ascii_lowercase())
                    {
                        out.insert(*name);
                    }
                    for arg in args {
                        collect_implicit_type_params(interner, arg, out);
                    }
                }
                flux::syntax::type_expr::TypeExpr::Tuple { elements, .. } => {
                    for element in elements {
                        collect_implicit_type_params(interner, element, out);
                    }
                }
                flux::syntax::type_expr::TypeExpr::Function { params, ret, .. } => {
                    for param in params {
                        collect_implicit_type_params(interner, param, out);
                    }
                    collect_implicit_type_params(interner, ret, out);
                }
            }
        }
        let flux::syntax::type_expr::TypeExpr::Function { params, ret, effects, .. } = type_expr
        else {
            panic!("effect operation signature must be function-shaped");
        };
        let mut implicit_type_params = HashSet::new();
        collect_implicit_type_params(interner, type_expr, &mut implicit_type_params);
        let mut sorted_type_params = implicit_type_params.into_iter().collect::<Vec<_>>();
        sorted_type_params.sort_by_key(|sym| sym.as_u32());
        let type_params = sorted_type_params
            .into_iter()
            .enumerate()
            .map(|(idx, sym)| (sym, idx as u32))
            .collect::<HashMap<_, _>>();
        let mut row_var_env = HashMap::new();
        let mut next_var = type_params.len() as u32;
        let param_tys = params
            .iter()
            .map(|param| {
                TypeEnv::convert_type_expr_rec(
                    param,
                    &type_params,
                    interner,
                    &mut row_var_env,
                    &mut next_var,
                )
                .expect("effect op param should lower")
            })
            .collect();
        let ret_ty = TypeEnv::convert_type_expr_rec(
            ret,
            &type_params,
            interner,
            &mut row_var_env,
            &mut next_var,
        )
        .expect("effect op return should lower");
        let effect_row =
            InferEffectRow::from_effect_exprs(effects, &mut row_var_env, &mut next_var)
                .expect("effect op effect row should lower");
        generalize(&InferType::Fun(param_tys, Box::new(ret_ty), effect_row), &HashSet::new())
    }

    fn collect_effect_sigs(
        statements: &[Statement],
        out: &mut HashMap<(flux::syntax::Identifier, flux::syntax::Identifier), Scheme>,
        interner: &flux::syntax::interner::Interner,
    ) {
        for statement in statements {
            match statement {
                Statement::EffectDecl { name, ops, .. } => {
                    for op in ops {
                        out.insert((*name, op.name), effect_op_scheme(interner, &op.type_expr));
                    }
                }
                Statement::Module { body, .. } => {
                    collect_effect_sigs(&body.statements, out, interner)
                }
                _ => {}
            }
        }
    }
    collect_effect_sigs(&program.statements, &mut effect_op_sigs, &interner);

    // Build ClassEnv from program statements (using same interner)
    let mut class_env = ClassEnv::new();
    class_env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    class_env.register_prelude_classes(&mut class_surface, &mut interner);
    class_env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let result = infer_program(
        &program,
        &interner,
        InferProgramConfig {
            file_path: Some("<test>".into()),

            preloaded_base_schemes: HashMap::new(),
            preloaded_module_member_schemes: HashMap::new(),
            task_module_bindings: HashSet::new(),
            task_spawn_exposed: false,
            known_flow_names: HashSet::new(),
            flow_module_symbol: flow_sym,
            preloaded_effect_op_signatures: effect_op_sigs,
            effect_row_aliases: HashMap::new(),
            class_env: Some(class_env),
            preloaded_adt_data: Vec::new(),
            private_types: Default::default(),
        },
    );
    (result, program, interner)
}

fn build_class_env(source: &str) -> (ClassEnv, Vec<flux::diagnostics::Diagnostic>, Interner) {
    let mut parser = Parser::new(Lexer::new(source));
    let program = parser.parse_program();
    assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
    let mut interner = parser.take_interner();
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    let diagnostics =
        env.collect_from_statements(&program.statements, &mut class_surface, &interner);
    (env, diagnostics, interner)
}

fn infer_with_dispatch(source: &str) -> (InferProgramResult, Program, Interner) {
    let (program, mut interner) = parse(source);
    let flow_sym = interner.intern("Flow");

    let mut class_env = ClassEnv::new();
    class_env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    class_env.register_prelude_classes(&mut class_surface, &mut interner);
    class_env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let generated = flux::types::class_dispatch::generate_dispatch_functions(
        &program.statements,
        flux::types::class_dispatch::DispatchClasses { env: &class_env, surface: &class_surface },
        &mut interner,
        &std::collections::HashSet::new(),
        flux::types::class_dispatch::DispatchGenerationOptions { include_builtin_instances: true },
    );
    let mut statements = generated;
    statements.extend(program.statements.iter().cloned());
    let augmented = Program { statements, span: program.span, ..Default::default() };

    let result = infer_program(
        &augmented,
        &interner,
        InferProgramConfig {
            file_path: Some("<test>".into()),

            preloaded_base_schemes: HashMap::new(),
            preloaded_module_member_schemes: HashMap::new(),
            task_module_bindings: HashSet::new(),
            task_spawn_exposed: false,
            known_flow_names: HashSet::new(),
            flow_module_symbol: flow_sym,
            preloaded_effect_op_signatures: HashMap::new(),
            effect_row_aliases: HashMap::new(),
            class_env: Some(class_env),
            preloaded_adt_data: Vec::new(),
            private_types: Default::default(),
        },
    );
    (result, augmented, interner)
}

// ─────────────────────────────────────────────────────────────────────────────
// validate_static_types — E430
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn static_type_validation_accepts_fully_typed_function() {
    let (result, program, interner) = infer("fn add(x: Int, y: Int) -> Int { x + y }");
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &[],
            interner: &interner,
        },
    );
    assert!(diags.is_empty(), "expected no strict-type errors, got: {diags:?}");
}

#[test]
fn static_type_validation_accepts_polymorphic_identity() {
    let (result, program, interner) = infer("fn identity(x) { x }");
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &[],
            interner: &interner,
        },
    );
    assert!(diags.is_empty(), "identity should infer as a -> a with no fallback residue");
}

#[test]
fn static_type_validation_accepts_polymorphic_arithmetic() {
    let (result, program, interner) = infer("fn add(x, y) { x + y }");
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &[],
            interner: &interner,
        },
    );
    assert!(diags.is_empty(), "add should infer as a -> a -> a with no fallback residue");
}

#[test]
fn static_type_validation_flags_mono_scheme_with_fallback_var() {
    // `mystery` is an unresolved identifier — its type variable is a fallback.
    // The validation pass should flag `f` even though it has a mono scheme.
    let (result, program, interner) = infer("fn f(x) { mystery }");
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &[],
            interner: &interner,
        },
    );
    assert!(!diags.is_empty(), "mono scheme containing unresolved identifier should emit E430");
    assert!(
        diags.iter().any(|d| d.code() == Some("E430")),
        "expected E430 diagnostic, got: {diags:?}"
    );
}

#[test]
fn static_type_validation_accepts_concrete_annotated_function() {
    let (result, program, interner) = infer("fn double(x: Int) -> Int { x + x }");
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &[],
            interner: &interner,
        },
    );
    assert!(diags.is_empty(), "concrete annotated function should have no fallback vars");
}

#[test]
fn static_type_validation_no_false_positive_for_recursive_function() {
    let (result, program, interner) = infer("fn f(n) { if n == 0 { 0 } else { f(n - 1) } }");
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &[],
            interner: &interner,
        },
    );
    assert!(
        diags.is_empty(),
        "recursive function with concrete inference should not trigger E430, got: {diags:?}"
    );
}

#[test]
fn static_type_validation_flags_unresolved_leaf_expression() {
    let (result, program, interner) = infer("fn f(x) { mystery }");
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &[],
            interner: &interner,
        },
    );
    let e430_count = diags.iter().filter(|diag| diag.code() == Some("E430")).count();
    assert!(
        e430_count >= 2,
        "expected both binding and leaf expression E430 diagnostics, got: {diags:?}"
    );
}

#[test]
fn static_type_validation_suppresses_expression_e430_when_primary_error_exists() {
    let (result, program, interner) = infer("fn f(x) { mystery }");
    let mystery_span = match &program.statements[0] {
        Statement::Function { body, .. } => match &body.statements[0] {
            Statement::Expression { expression, .. } => expression.span(),
            other => panic!("expected expression statement, got: {other:?}"),
        },
        other => panic!("expected function statement, got: {other:?}"),
    };
    let existing_diags = vec![diagnostic_for(&UNDEFINED_VARIABLE).with_span(mystery_span)];
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &existing_diags,
            interner: &interner,
        },
    );
    let e430_count = diags.iter().filter(|diag| diag.code() == Some("E430")).count();
    assert_eq!(
        e430_count, 1,
        "expected only the binding-level E430 after suppressing the leaf noise, got: {diags:?}"
    );
}

#[test]
fn static_type_validation_accepts_bare_instantiated_identifier() {
    let (result, program, interner) = infer(
        r#"
fn id(x) { x }
fn main() {
    let f = id
    f
}
"#,
    );
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &[],
            interner: &interner,
        },
    );
    assert!(diags.is_empty(), "bare instantiated identifier should not trigger E430: {diags:?}");
}

#[test]
fn static_type_validation_accepts_partially_applied_polymorphic_call() {
    let (result, program, interner) = infer(
        r#"
fn id(x) { x }
fn apply(f, x) { f(x) }
fn main() {
    let keep = apply(id)
    keep(1)
}
"#,
    );
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &[],
            interner: &interner,
        },
    );
    assert!(
        diags.is_empty(),
        "partially applied polymorphic call should not trigger E430: {diags:?}"
    );
}

#[test]
fn static_type_validation_accepts_local_function_tuple_projection() {
    let (result, program, interner) = infer(
        r#"
fn outer(x) {
    fn fst(pair) { pair.0 }
    fst((x, 1))
}
"#,
    );
    let diags = flux::ast::type_infer::static_type_validation::validate_static_types(
        &program,
        &flux::ast::type_infer::static_type_validation::StaticTypeValidationCtx {
            resolved_schemes: &result.resolved_binding_schemes,
            binding_schemes: &result.records.binding_schemes,
            expr_types: &result.expr_types,
            module_member_schemes: &result.module_member_schemes,
            fallback_vars: &result.fallback_vars,
            instantiated_expr_vars: &result.instantiated_expr_vars,
            existing_diagnostics: &[],
            interner: &interner,
        },
    );
    assert!(
        diags.is_empty(),
        "local generalized tuple projection should not trigger E430: {diags:?}"
    );
}

#[test]
fn fallback_vars_populated_for_unresolved_identifier() {
    let (result, _program, _interner) = infer("fn f(x) { unknown_thing }");
    assert!(!result.fallback_vars.is_empty(), "unresolved identifier should produce fallback vars");
}

#[test]
fn fallback_vars_empty_for_valid_program() {
    let (result, _program, _interner) = infer("fn id(x) { x }");
    assert!(
        result.fallback_vars.is_empty(),
        "valid polymorphic program should have no fallback vars, got: {:?}",
        result.fallback_vars
    );
}

#[test]
fn typed_hole_reports_e469_with_the_inferred_type() {
    // A `_` in expression position is a typed hole: inference reports its expected
    // type (here `Int`, fixed by the declared return type) as E469.
    let (result, _program, _interner) = infer(
        r#"
fn f() -> Int { _ }
"#,
    );
    let hole =
        result.diagnostics.iter().find(|diag| diag.code() == Some("E469")).unwrap_or_else(|| {
            panic!("expected an E469 typed-hole diagnostic, got: {:#?}", result.diagnostics)
        });
    let message = hole.message().unwrap_or("");
    assert!(
        message.contains("found hole") && message.contains("Int"),
        "unexpected hole message: {message:?}"
    );
}

#[test]
fn named_hole_reports_e469() {
    // `_name` with no binding in scope is a named typed hole.
    let (result, _program, _interner) = infer(
        r#"
fn f() -> Int { _missing + 1 }
"#,
    );
    assert!(
        result.diagnostics.iter().any(|diag| {
            diag.code() == Some("E469") && diag.message().is_some_and(|m| m.contains("_missing"))
        }),
        "expected a named typed-hole diagnostic for `_missing`, got: {:#?}",
        result.diagnostics
    );
}

#[test]
fn bound_underscore_name_is_not_a_hole() {
    // A `_`-prefixed name that *is* in scope resolves normally — no typed hole.
    let (result, _program, _interner) = infer(
        r#"
fn f() -> Int {
    let _x = 5
    _x
}
"#,
    );
    assert!(
        !result.diagnostics.iter().any(|diag| diag.code() == Some("E469")),
        "a bound `_x` must not be a hole, got: {:#?}",
        result.diagnostics
    );
}

#[test]
fn hm_inference_does_not_eagerly_emit_member_access_residue_diagnostic() {
    let (result, _program, _interner) = infer(
        r#"
fn main() {
    let value = 1.value
    value
}
"#,
    );
    assert!(
        !result.diagnostics.iter().any(|diag| diag.code() == Some("E430")),
        "did not expect eager E430 from HM inference, got: {:#?}",
        result.diagnostics
    );
}

#[test]
fn hm_inference_does_not_eagerly_emit_handler_arm_residue_diagnostic() {
    let (result, _program, _interner) = infer(
        r#"
effect Console {
    print: String -> Int
}
fn main() {
    let _ = (perform Console.print("x")) handle Console {
        print(resume, msg) -> msg.value
    }
}
"#,
    );
    assert!(
        !result.diagnostics.iter().any(|diag| diag.code() == Some("E430")),
        "did not expect eager E430 from HM inference, got: {:#?}",
        result.diagnostics
    );
}

#[test]
fn explicit_type_param_constraint_is_recorded_in_scheme() {
    let (result, _program, interner) = infer(
        r#"
fn contains<A: Eq>(x: A, y: A) -> Bool { eq(x, y) }
"#,
    );
    let contains = interner.lookup("contains").expect("contains interned");
    let scheme = result.type_env.lookup(contains).expect("contains scheme should exist");
    let eq = interner.lookup("Eq").expect("Eq interned");
    assert_eq!(scheme.constraints.len(), 1, "expected one explicit scheme constraint");
    assert_eq!(scheme.constraints[0].class_name, eq);
}

#[test]
fn explicit_and_inferred_constraints_deduplicate() {
    let (result, _program, interner) = infer(
        r#"
fn same<A: Eq>(x: A, y: A) -> Bool { x == y }
"#,
    );
    let same = interner.lookup("same").expect("same interned");
    let scheme = result.type_env.lookup(same).expect("same scheme should exist");
    assert_eq!(
        scheme.constraints.len(),
        1,
        "explicit and inferred Eq constraints should deduplicate"
    );
}

#[test]
fn explicit_constraint_produces_concrete_obligation_at_call_site() {
    let (result, program, mut interner) = infer(
        r#"
fn same<A: Eq>(x: A, y: A) -> Bool { eq(x, y) }
fn main() { same(1, 2) }
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);
    let diags = solve_class_constraint_tree(&result.class_constraints, &env, &interner);
    assert!(diags.is_empty(), "Int call should satisfy explicit Eq constraint: {diags:?}");
}

#[test]
fn explicit_constraint_missing_instance_reports_e444() {
    let (result, program, mut interner) = infer(
        r#"
data Color { Red, Blue }
fn same<A: Eq>(x: A, y: A) -> Bool { eq(x, y) }
fn main() { same(Red, Blue) }
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);
    let diags = solve_class_constraint_tree(&result.class_constraints, &env, &interner);
    assert!(
        diags.iter().any(|d| d.code() == Some("E444")),
        "expected missing Eq<Color> to produce E444, got: {diags:?}"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// ClassEnv validation — E440–E443
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn class_env_accepts_valid_class_and_instance() {
    let (env, diags, _) = build_class_env(
        r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}
instance Sizeable<Int> {
    fn size(x) { x }
}
"#,
    );
    assert!(diags.is_empty(), "valid class+instance should produce no errors: {diags:?}");
    assert!(!env.instances.is_empty());
}

#[test]
fn class_env_rejects_duplicate_class_e440() {
    let (_, diags, _) = build_class_env(
        r#"
class Foo<a> {
    fn bar(x: a) -> Int
}
class Foo<a> {
    fn bar(x: a) -> Int
}
"#,
    );
    assert!(
        diags.iter().any(|d| d.code() == Some("E440")),
        "expected E440 Duplicate Type Class, got: {diags:?}"
    );
}

#[test]
fn class_env_rejects_unknown_class_in_instance_e441() {
    let (_, diags, _) = build_class_env(
        r#"
instance NonExistent<Int> {
    fn foo(x) { x }
}
"#,
    );
    assert!(
        diags.iter().any(|d| d.code() == Some("E441")),
        "expected E441 Unknown Type Class, got: {diags:?}"
    );
}

#[test]
fn class_env_rejects_missing_method_e442() {
    let (_, diags, _) = build_class_env(
        r#"
class Describable<a> {
    fn name(x: a) -> Int
    fn value(x: a) -> Int
}
instance Describable<Int> {
    fn name(x) { x }
}
"#,
    );
    assert!(
        diags.iter().any(|d| d.code() == Some("E442")),
        "expected E442 Missing Instance Method, got: {diags:?}"
    );
}

#[test]
fn class_env_accepts_default_method_not_overridden() {
    let (_, diags, _) = build_class_env(
        r#"
class MyEq<a> {
    fn my_eq(x: a, y: a) -> Int
    fn my_neq(x: a, y: a) -> Int { 0 }
}
instance MyEq<Int> {
    fn my_eq(x, y) { 0 }
}
"#,
    );
    // my_neq has a default — so not implementing it is fine
    let method_errors: Vec<_> = diags.iter().filter(|d| d.code() == Some("E442")).collect();
    assert!(method_errors.is_empty(), "default method should not trigger E442: {method_errors:?}");
}

#[test]
fn class_env_duplicate_instance_detection_is_structural() {
    let (_, diags, _) = build_class_env(
        r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}
instance Sizeable<Int> {
    fn size(x) { x }
}
instance Sizeable<Int> {
    fn size(x) { x + 1 }
}
"#,
    );
    let e443: Vec<_> = diags.iter().filter(|d| d.code() == Some("E443")).collect();
    assert_eq!(e443.len(), 1, "expected structural duplicate instance detection: {diags:?}");
}

#[test]
fn class_env_accepts_different_type_instances() {
    let (env, diags, interner) = build_class_env(
        r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}
instance Sizeable<Int> {
    fn size(x) { x }
}
instance Sizeable<String> {
    fn size(x) { 0 }
}
"#,
    );
    let e443: Vec<_> = diags.iter().filter(|d| d.code() == Some("E443")).collect();
    assert!(e443.is_empty(), "different type instances should not conflict: {e443:?}");
    // Should have instances for both Int and String
    let sizeable_sym = interner.lookup("Sizeable").expect("Sizeable interned");
    assert!(
        env.resolve_instance_for_type(sizeable_sym, "Int", &interner).is_some(),
        "should have Sizeable<Int>"
    );
    assert!(
        env.resolve_instance_for_type(sizeable_sym, "String", &interner).is_some(),
        "should have Sizeable<String>"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// ClassEnv — lookup and resolution
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn class_env_method_to_class_lookup() {
    let (env, _, interner) = build_class_env(
        r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}
"#,
    );
    let size_sym = interner.lookup("size").expect("size should be interned");
    let result = env.method_to_class(size_sym);
    assert!(result.is_some(), "size should be found in Sizeable class");
}

#[test]
fn class_env_resolve_instance_for_type() {
    let (env, _, interner) = build_class_env(
        r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}
instance Sizeable<Int> {
    fn size(x) { x }
}
"#,
    );
    let sizeable_sym = interner.lookup("Sizeable").expect("Sizeable should be interned");
    let result = env.resolve_instance_for_type(sizeable_sym, "Int", &interner);
    assert!(result.is_some(), "should resolve Sizeable<Int>");
    let no_result = env.resolve_instance_for_type(sizeable_sym, "String", &interner);
    assert!(no_result.is_none(), "should not resolve Sizeable<String>");
}

// ─────────────────────────────────────────────────────────────────────────────
// solve_class_constraints — E444
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn class_solver_accepts_satisfied_constraint() {
    let src = r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}
instance Sizeable<Int> {
    fn size(x) { x }
}
fn main() { size(42) }
"#;
    let (result, program, mut interner) = infer(src);

    // Rebuild ClassEnv from same interner for the solver
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let diags = solve_class_constraint_tree(&result.class_constraints, &env, &interner);
    let e444: Vec<_> = diags.iter().filter(|d| d.code() == Some("E444")).collect();
    assert!(e444.is_empty(), "satisfied constraint should not produce E444: {e444:?}");
}

#[test]
fn class_solver_rejects_missing_instance_e444() {
    // Build class env with Sizeable class but NO instance for String
    let (program, mut interner) = parse(
        r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}
instance Sizeable<Int> {
    fn size(x) { x }
}
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let sizeable_sym = interner.lookup("Sizeable").expect("Sizeable interned");

    // Fabricate a constraint for Sizeable<String> which has no instance
    let string_type = flux::types::infer_type::InferType::Con(
        flux::types::type_constructor::TypeConstructor::String,
    );
    let constraint = flux::ast::type_infer::constraint::WantedClassConstraint {
        class_name: sizeable_sym,
        class_id: flux::types::class_id::ClassId::from_local_name(sizeable_sym),
        type_args: vec![string_type],
        span: flux::diagnostics::position::Span {
            start: flux::diagnostics::position::Position { line: 1, column: 0 },
            end: flux::diagnostics::position::Position { line: 1, column: 10 },
        },
        expr: None,
        origin: flux::ast::type_infer::constraint::WantedClassConstraintOrigin::ExplicitBound,
    };

    let diags = solve_class_constraints(&[constraint], &env, &interner);
    assert!(
        diags.iter().any(|d| d.code() == Some("E444")),
        "expected E444 No Type Class Instance, got: {diags:?}"
    );
}

#[test]
fn class_solver_skips_type_variables() {
    let (program, mut interner) = parse(
        r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let sizeable_sym = interner.lookup("Sizeable").expect("Sizeable interned");

    // Constraint with a type variable — should be skipped (not solved)
    let var_type = flux::types::infer_type::InferType::Var(9999u32);
    let constraint = flux::ast::type_infer::constraint::WantedClassConstraint {
        class_name: sizeable_sym,
        class_id: flux::types::class_id::ClassId::from_local_name(sizeable_sym),
        type_args: vec![var_type],
        span: flux::diagnostics::position::Span {
            start: flux::diagnostics::position::Position { line: 1, column: 0 },
            end: flux::diagnostics::position::Position { line: 1, column: 10 },
        },
        expr: None,
        origin: flux::ast::type_infer::constraint::WantedClassConstraintOrigin::ExplicitBound,
    };

    let diags = solve_class_constraints(&[constraint], &env, &interner);
    assert!(diags.is_empty(), "type variable constraints should be skipped: {diags:?}");
}

// ─────────────────────────────────────────────────────────────────────────────
// generate_dispatch_functions
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn dispatch_generates_mangled_functions() {
    let (program, mut interner) = parse(
        r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}

instance Sizeable<Int> {
    fn size(x) { x }
}
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let generated = flux::types::class_dispatch::generate_dispatch_functions(
        &program.statements,
        flux::types::class_dispatch::DispatchClasses { env: &env, surface: &class_surface },
        &mut interner,
        &std::collections::HashSet::new(),
        flux::types::class_dispatch::DispatchGenerationOptions { include_builtin_instances: true },
    );

    // Should generate at least the mangled instance function
    let has_mangled = generated.iter().any(|stmt| {
        if let Statement::Function { name, .. } = stmt {
            interner.resolve(*name).contains("__tc_Sizeable_Int_size")
        } else {
            false
        }
    });
    assert!(has_mangled, "expected __tc_Sizeable_Int_size in generated functions");
}

#[test]
fn dispatch_refreshes_explicit_instance_body_expression_ids() {
    let (program, mut interner) = parse(
        r#"
class Enc<a> {
    fn enc(x: a) -> String
}
instance Enc<a> => Enc<List<a>> {
    fn enc(xs) {
        match xs {
            [h | t] -> enc(h),
            _ -> "empty"
        }
    }
}
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let source_ids = program
        .statements
        .iter()
        .find_map(|stmt| match stmt {
            Statement::Instance { methods, .. } => {
                methods.first().map(|method| expression_ids(&method.body))
            }
            _ => None,
        })
        .expect("contextual instance body");

    let generated = flux::types::class_dispatch::generate_dispatch_functions(
        &program.statements,
        flux::types::class_dispatch::DispatchClasses { env: &env, surface: &class_surface },
        &mut interner,
        &HashSet::new(),
        flux::types::class_dispatch::DispatchGenerationOptions { include_builtin_instances: true },
    );
    let generated_body = generated
        .iter()
        .find_map(|stmt| match stmt {
            Statement::Function { name, body, .. }
                if interner.resolve(*name).starts_with("__tc_Enc_List") =>
            {
                Some(body)
            }
            _ => None,
        })
        .expect("generated contextual instance method");

    let generated_ids = expression_ids(generated_body);
    assert!(
        source_ids.is_disjoint(&generated_ids),
        "cloned explicit instance body reused expression IDs: source={source_ids:?}, generated={generated_ids:?}"
    );
}

#[test]
fn dispatch_generates_polymorphic_stub() {
    let (program, mut interner) = parse(
        r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}
instance Sizeable<Int> {
    fn size(x) { x }
}
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let generated = flux::types::class_dispatch::generate_dispatch_functions(
        &program.statements,
        flux::types::class_dispatch::DispatchClasses { env: &env, surface: &class_surface },
        &mut interner,
        &std::collections::HashSet::new(),
        flux::types::class_dispatch::DispatchGenerationOptions { include_builtin_instances: true },
    );

    // Should generate a polymorphic stub named `size` (the class method name)
    let has_stub = generated.iter().any(|stmt| {
        if let Statement::Function { name, .. } = stmt {
            interner.resolve(*name) == "size"
        } else {
            false
        }
    });
    assert!(has_stub, "expected polymorphic stub function `size` in generated functions");
}

#[test]
fn dispatch_generates_multiple_instance_functions() {
    let (program, mut interner) = parse(
        r#"
class Sizeable<a> {
    fn size(x: a) -> Int
}
instance Sizeable<Int> {
    fn size(x) { x }
}
instance Sizeable<String> {
    fn size(x) { 0 }
}
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let generated = flux::types::class_dispatch::generate_dispatch_functions(
        &program.statements,
        flux::types::class_dispatch::DispatchClasses { env: &env, surface: &class_surface },
        &mut interner,
        &std::collections::HashSet::new(),
        flux::types::class_dispatch::DispatchGenerationOptions { include_builtin_instances: true },
    );

    let mangled_names: Vec<String> = generated
        .iter()
        .filter_map(|stmt| {
            if let Statement::Function { name, .. } = stmt {
                let n = interner.resolve(*name).to_string();
                if n.starts_with("__tc_") { Some(n) } else { None }
            } else {
                None
            }
        })
        .collect();

    assert!(
        mangled_names.iter().any(|n| n.contains("Int")),
        "expected __tc_Sizeable_Int_size, got: {mangled_names:?}"
    );
    assert!(
        mangled_names.iter().any(|n| n.contains("String")),
        "expected __tc_Sizeable_String_size, got: {mangled_names:?}"
    );
}

#[test]
fn dispatch_generates_mangled_function_for_local_instance_of_imported_class() {
    let (program, mut interner) = parse(
        r#"
module Local {
    public data StdoutHandle { Stdout }

    public instance Logger<StdoutHandle> {
        fn log(hnd, msg) { () }
    }
}
"#,
    );
    let logger = interner.intern("Logger");
    let log = interner.intern("log");
    let h = interner.intern("h");
    let handle = interner.intern("handle");
    let message = interner.intern("message");
    let string = interner.intern("String");
    let unit = interner.intern("Unit");
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.classes.insert(
        flux::types::class_id::ClassId::new(
            flux::types::class_id::ModulePath::from_identifier(interner.intern("Example.Logger")),
            logger,
        ),
        flux::types::class_env::ClassDef {
            name: logger,
            module: flux::types::class_id::ModulePath::from_identifier(
                interner.intern("Example.Logger"),
            ),
            is_public: true,
            is_builtin: false,
            type_params: vec![h],
            superclasses: vec![],
            superclass_class_ids: vec![],
            associated_types: vec![],
            methods: vec![flux::types::class_env::MethodSig {
                name: log,
                type_params: vec![],
                param_names: vec![handle, message],
                param_types: vec![
                    flux::syntax::type_expr::TypeExpr::Named {
                        name: h,
                        args: vec![],
                        span: Default::default(),
                    },
                    flux::syntax::type_expr::TypeExpr::Named {
                        name: string,
                        args: vec![],
                        span: Default::default(),
                    },
                ],
                return_type: flux::syntax::type_expr::TypeExpr::Named {
                    name: unit,
                    args: vec![],
                    span: Default::default(),
                },
                arity: 2,
                effects: vec![],
                infer_type: None,
            }],
            default_methods: vec![],
            span: Default::default(),
        },
    );
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let generated = flux::types::class_dispatch::generate_dispatch_functions(
        &program.statements,
        flux::types::class_dispatch::DispatchClasses { env: &env, surface: &class_surface },
        &mut interner,
        &HashSet::new(),
        flux::types::class_dispatch::DispatchGenerationOptions { include_builtin_instances: true },
    );

    let generated_names: Vec<String> = generated
        .iter()
        .filter_map(|stmt| match stmt {
            Statement::Function { name, .. } => Some(interner.resolve(*name).to_string()),
            _ => None,
        })
        .collect();

    // Build the expected name through the one constructor that makes it, so
    // this test pins *which class* the instance dispatches to rather than the
    // spelling of the mangling. A module-owned class encodes its module, so
    // hardcoding the string here would have to be re-pasted every time that
    // encoding changes — and would not notice if the encoding stopped
    // distinguishing two same-named classes, which is the property that
    // matters.
    let expected = flux::types::class_env::mangled_method_name(
        flux::types::class_id::ClassId::new(
            flux::types::class_id::ModulePath::from_identifier(interner.intern("Example.Logger")),
            logger,
        ),
        // `StdoutHandle` is `Local`'s, so its key carries the module too.
        &flux::types::class_env::instance_type_key(
            &[flux::syntax::type_expr::TypeExpr::Named {
                name: interner.intern("StdoutHandle"),
                args: Vec::new(),
                span: Default::default(),
            }],
            &[flux::types::class_id::ModulePath::from_identifier(interner.intern("Local"))],
            &interner,
        ),
        "log",
        &interner,
    );
    assert!(
        generated_names.contains(&expected),
        "expected local imported-class instance dispatch to `{expected}`, got: {generated_names:?}"
    );
    assert!(
        generated_names.iter().any(|name| name == "log"),
        "expected polymorphic stub for imported class method, got: {generated_names:?}"
    );
}

#[test]
fn dispatch_generates_default_method_function() {
    let (program, mut interner) = parse(
        r#"
class MyEq<a> {
    fn my_eq(x: a, y: a) -> Int
    fn my_neq(x: a, y: a) -> Int { 0 }
}

instance MyEq<Int> {
    fn my_eq(x, y) { x }
}
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let generated = flux::types::class_dispatch::generate_dispatch_functions(
        &program.statements,
        flux::types::class_dispatch::DispatchClasses { env: &env, surface: &class_surface },
        &mut interner,
        &std::collections::HashSet::new(),
        flux::types::class_dispatch::DispatchGenerationOptions { include_builtin_instances: true },
    );

    // Default method `my_neq` should be generated both as a top-level helper
    // and as an instance-specific mangled function for omitted methods.
    let has_default_helper = generated.iter().any(|stmt| {
        if let Statement::Function { name, .. } = stmt {
            interner.resolve(*name) == "my_neq"
        } else {
            false
        }
    });
    assert!(has_default_helper, "expected default method function `my_neq` in generated functions");
    let has_instance_default = generated.iter().any(|stmt| {
        if let Statement::Function { name, .. } = stmt {
            interner.resolve(*name) == "__tc_MyEq_Int_my_neq"
        } else {
            false
        }
    });
    assert!(
        has_instance_default,
        "expected omitted instance method to synthesize `__tc_MyEq_Int_my_neq`"
    );
}

#[test]
fn prelude_instance_methods_come_from_source_not_the_generator() {
    let (program, mut interner) = parse(
        r#"
fn needs<A: Eq + Ord + Num>(x: A, y: A) -> A {
    x
}
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);

    let generated = flux::types::class_dispatch::generate_dispatch_functions(
        &program.statements,
        flux::types::class_dispatch::DispatchClasses { env: &env, surface: &class_surface },
        &mut interner,
        &std::collections::HashSet::new(),
        flux::types::class_dispatch::DispatchGenerationOptions { include_builtin_instances: true },
    );

    let generated_names: Vec<String> = generated
        .iter()
        .filter_map(|stmt| match stmt {
            Statement::Function { name, .. } => Some(interner.resolve(*name).to_string()),
            _ => None,
        })
        .collect();

    // Before Proposal 0179 Stage 8 the built-in instances were phantom
    // registrations with no bodies, and this generator synthesized
    // `__tc_Eq_Int_eq` and friends from a match on class and method names.
    // They are ordinary Flux instances now, so their methods are compiled from
    // `lib/Flow/Eq.flx` like any other function and the generator has nothing
    // to add. `builtin_method_body` still exists, but only `deriving` reaches
    // it (see `can_derive_method`).
    assert!(
        !generated_names.iter().any(|name| name.contains("_Eq_Int_") || name.contains("_Num_Int_")),
        "prelude instance methods must come from source, not the generator: {generated_names:?}"
    );
}

#[test]
fn contextual_instance_generated_method_is_specialized() {
    let (program, mut interner) = parse(
        r#"
class MyEq<a> {
    fn my_eq(x: a, y: a) -> Bool
}
instance Eq<a> => MyEq<List<a>> {
    fn my_eq(xs, ys) { false }
}
"#,
    );
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);
    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    env.collect_from_statements(&program.statements, &mut class_surface, &interner);

    let generated = flux::types::class_dispatch::generate_dispatch_functions(
        &program.statements,
        flux::types::class_dispatch::DispatchClasses { env: &env, surface: &class_surface },
        &mut interner,
        &std::collections::HashSet::new(),
        flux::types::class_dispatch::DispatchGenerationOptions { include_builtin_instances: true },
    );

    let mangled = generated.iter().find_map(|stmt| match stmt {
        Statement::Function {
            name, type_params, parameters, parameter_types, return_type, ..
        } if interner.resolve(*name).contains("__tc_MyEq_List<a>_my_eq") => Some((
            type_params.clone(),
            parameters.clone(),
            parameter_types.clone(),
            return_type.clone(),
        )),
        _ => None,
    });

    let (type_params, parameters, parameter_types, return_type) =
        mangled.expect("expected contextual mangled function");
    assert_eq!(type_params.len(), 1, "expected one quantified instance type param");
    assert_eq!(interner.resolve(type_params[0].name), "a");
    let eq_sym = interner.lookup("Eq").expect("Eq should be interned");
    let eq_id =
        env.classes.keys().find(|id| id.name == eq_sym).copied().expect("Eq should be registered");
    assert_eq!(
        interner.resolve(parameters[0]),
        flux::types::class_env::dictionary_prefix(eq_id, &interner),
        "expected contextual mangled method to take the instance context dictionary first"
    );
    assert!(
        parameter_types[0].is_none(),
        "context dictionary params are implicit runtime values, not source type annotations"
    );
    assert_eq!(parameter_types[0].as_ref(), None,);
    assert_eq!(
        parameter_types[1].as_ref().expect("first value param type").display_with(&interner),
        "List<a>"
    );
    assert_eq!(
        parameter_types[2].as_ref().expect("second value param type").display_with(&interner),
        "List<a>"
    );
    assert_eq!(return_type.as_ref().expect("return type").display_with(&interner), "Bool");
}

#[test]
fn contextual_instance_method_generalizes_body_constraint() {
    let (result, _program, interner) = infer_with_dispatch(
        r#"
class MyEq<a> {
    fn my_eq(x: a, y: a) -> Bool
}
instance Eq<a> => MyEq<List<a>> {
    fn my_eq(xs, ys) {
        match xs {
            [h1 | _] -> match ys {
                [h2 | _] -> h1 == h2,
                _ -> false
            },
            _ -> false
        }
    }
}
"#,
    );

    let mangled = interner
        .lookup("__tc_MyEq_List<a>_my_eq")
        .expect("contextual mangled method should be interned");
    let scheme =
        result.type_env.lookup(mangled).expect("contextual mangled method should have a scheme");
    let eq = interner.lookup("Eq").expect("Eq interned");

    assert!(
        scheme.constraints.iter().any(|constraint| constraint.class_name == eq),
        "expected contextual mangled method to carry Eq<a> scheme constraint, got: {:?}",
        scheme.constraints
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Built-in classes
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn builtin_classes_registered() {
    let mut interner = Interner::new();
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);

    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    let eq = interner.lookup("Eq").expect("Eq should be interned");
    let ord = interner.lookup("Ord").expect("Ord should be interned");
    let num = interner.lookup("Num").expect("Num should be interned");
    let show = interner.lookup("Show").expect("Show should be interned");
    let semigroup = interner.lookup("Semigroup").expect("Semigroup should be interned");

    assert!(env.lookup_class(eq).is_some(), "Eq class should be registered");
    assert!(env.lookup_class(ord).is_some(), "Ord class should be registered");
    assert!(env.lookup_class(num).is_some(), "Num class should be registered");
    assert!(env.lookup_class(show).is_some(), "Show class should be registered");
    assert!(env.lookup_class(semigroup).is_some(), "Semigroup class should be registered");

    for class_name in [eq, ord, num, show, semigroup] {
        let class_def = env.lookup_class(class_name).expect("class should exist");
        for method in &class_def.methods {
            assert_eq!(
                method.param_types.len(),
                method.arity,
                "builtin method {} should have one param type per parameter",
                interner.resolve(method.name)
            );
        }
    }
}

#[test]
fn builtin_instances_registered() {
    let mut interner = Interner::new();
    let mut env = ClassEnv::new();
    env.register_builtins(&mut interner);

    let mut class_surface = flux::types::class_surface::ClassSurface::new();
    env.register_prelude_classes(&mut class_surface, &mut interner);
    let eq = interner.lookup("Eq").expect("Eq interned");
    let num = interner.lookup("Num").expect("Num interned");

    // Eq should have instances for Int, Float, String, Bool
    assert!(env.resolve_instance_for_type(eq, "Int", &interner).is_some());
    assert!(env.resolve_instance_for_type(eq, "Float", &interner).is_some());
    assert!(env.resolve_instance_for_type(eq, "String", &interner).is_some());
    assert!(env.resolve_instance_for_type(eq, "Bool", &interner).is_some());

    // Num should have instances for Int, Float but not String
    assert!(env.resolve_instance_for_type(num, "Int", &interner).is_some());
    assert!(env.resolve_instance_for_type(num, "Float", &interner).is_some());
    assert!(env.resolve_instance_for_type(num, "String", &interner).is_none());
}

/// Proposal 0179 Stage 8 moved `Eq` into `lib/Flow/Eq.flx`, so a program's own
/// top-level `class Eq` no longer collides with a Rust registration — the two
/// are different classes in different modules and both are registered.
///
/// It does shadow the prelude's for the operators, which resolve by short
/// name: `1 == 2` then asks the user's `Eq` for an `Int` instance and is told
/// there is none. That is a loud, deterministic error rather than a silent
/// change of meaning, which is what matters here; `E444` naming the class is
/// the diagnosis a reader needs.
#[test]
fn a_user_class_named_eq_shadows_the_prelude_for_operators() {
    let (env, diags, interner) = build_class_env(
        r#"
class Eq<a> {
    fn eq(x: a, y: a) -> Int
}
"#,
    );
    assert!(
        !diags.iter().any(|d| d.code() == Some("E440")),
        "a user `class Eq` is no longer a duplicate of the prelude's: {diags:?}"
    );

    let eq = interner.lookup("Eq").expect("Eq interned");
    let owners: Vec<_> =
        env.classes.keys().filter(|id| id.name == eq).map(|id| id.module).collect();
    assert_eq!(owners.len(), 2, "expected the prelude's `Eq` and the program's own to coexist");
    assert!(
        owners.iter().any(|module| ClassEnv::is_stdlib_module(*module, &interner)),
        "the prelude's `Eq` must survive the program declaring one"
    );
}

#[test]
fn instance_type_arg_arity_mismatch_reports_e447() {
    let (_env, diags, _interner) = build_class_env(
        r#"
class Eq<a> {
    fn eq(x: a, y: a) -> Bool
}
instance Eq<Int, String> {
    fn eq(x, y) { true }
}
"#,
    );

    assert!(
        diags.iter().any(|diag| diag.code() == Some("E447")),
        "expected E447 for mismatched instance head arity, got: {diags:?}"
    );
}

#[test]
fn heterogeneous_array_now_reports_type_mismatch_without_eager_e430() {
    let (result, _program, _interner) = infer(
        r#"
fn main() {
    let xs = [|1, "x"|]
    xs
}
"#,
    );
    assert!(
        result.diagnostics.iter().any(|diag| diag.code() == Some("E300")),
        "expected heterogeneous array mismatch diagnostic, got: {:#?}",
        result.diagnostics
    );
    assert!(
        !result.diagnostics.iter().any(|diag| diag.code() == Some("E430")),
        "did not expect eager E430 from HM inference, got: {:#?}",
        result.diagnostics
    );
}

#[test]
fn hm_inference_does_not_eagerly_emit_member_access_site_diagnostic() {
    let (result, _program, _interner) = infer(
        r#"
fn main() {
    let x = 1
    x.value
}
"#,
    );
    assert!(
        !result.diagnostics.iter().any(|diag| diag.code() == Some("E430")),
        "did not expect eager E430 from HM inference, got: {:#?}",
        result.diagnostics
    );
}

#[test]
fn hm_inference_does_not_eagerly_emit_effect_signature_site_diagnostic() {
    let (result, _program, _interner) = infer(
        r#"
fn main() {
    perform Console.print("hi")
}
"#,
    );
    assert!(
        !result.diagnostics.iter().any(|diag| diag.code() == Some("E430")),
        "did not expect eager E430 from HM inference, got: {:#?}",
        result.diagnostics
    );
}

#[test]
fn hm_inference_does_not_eagerly_emit_constructor_pattern_site_diagnostic() {
    let (result, _program, _interner) = infer(
        r#"
data Pair<a, b> { Pair(a, b) }
fn main() {
    match Pair(1, 2) {
        Pair(x) -> x
    }
}
"#,
    );
    assert!(
        !result.diagnostics.iter().any(|diag| diag.code() == Some("E430")),
        "did not expect eager E430 from HM inference, got: {:#?}",
        result.diagnostics
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// What inference records for lowering (proposal 0213)
// ─────────────────────────────────────────────────────────────────────────────

/// The ids of the function statements named `name`, outermost first.
fn function_ids(
    statements: &[Statement],
    name: flux::syntax::Identifier,
) -> Vec<flux::syntax::expression::ExprId> {
    let mut ids = Vec::new();
    for statement in statements {
        if let Statement::Function { name: found, id, body, .. } = statement {
            if *found == name {
                ids.push(*id);
            }
            ids.extend(function_ids(&body.statements, name));
        }
    }
    ids
}

/// The parameter and result types of a recorded function scheme.
fn signature(scheme: &Scheme) -> (&[InferType], &InferType) {
    let InferType::Fun(params, ret, _) = &scheme.infer_type else {
        panic!("a function scheme, got {:?}", scheme.infer_type);
    };
    (params, ret)
}

/// Two functions share a name, and each scheme is found by the function's
/// own id: a lookup by name finds only the one bound last (KI-295).
#[test]
fn a_nested_function_s_scheme_is_recorded_under_its_own_id() {
    let (result, program, mut interner) = infer(
        r#"
fn helper(x: Int) -> Int { x }

fn outer() -> String {
    fn helper(s: String) -> String { s + "!" }
    helper("hi")
}
"#,
    );
    let ids = function_ids(&program.statements, interner.intern("helper"));
    assert_eq!(ids.len(), 2);
    let int = InferType::Con(flux::types::type_constructor::TypeConstructor::Int);
    let string = InferType::Con(flux::types::type_constructor::TypeConstructor::String);
    let schemes = &result.records.binding_schemes;
    assert_eq!(signature(&schemes[&ids[0]]), (&[int.clone()][..], &int));
    assert_eq!(signature(&schemes[&ids[1]]), (&[string.clone()][..], &string));
}

/// A nested function is quantified over its own type variables only. One it
/// captures belongs to the enclosing function: `get` returns the `a` that
/// `outer` was called at, so a type of `forall a. (Int) -> a` would be wrong.
#[test]
fn a_nested_function_s_recorded_scheme_leaves_a_captured_type_variable_free() {
    let (result, program, mut interner) = infer(
        r#"
fn outer<a>(x: a) -> a {
    fn get(n: Int) { x }
    fn same(y) { y }
    same(get(0))
}
"#,
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let mut scheme = |name: &str| {
        let ids = function_ids(&program.statements, interner.intern(name));
        &result.records.binding_schemes[&ids[0]]
    };
    let (outer, get, same) = (scheme("outer"), scheme("get"), scheme("same"));

    let (_, captured) = signature(get);
    assert_eq!(signature(outer).0, std::slice::from_ref(captured));
    assert!(get.forall.is_empty(), "get is quantified over {:?}", get.forall);

    let (_, own) = signature(same);
    assert_eq!(own, &InferType::Var(same.forall[0]));
}

/// A type parameter is in scope in the whole body of its function, so a
/// nested function's signature may name it. It is the enclosing function's
/// variable there, and the nested function isn't quantified over it, even
/// where no value of the type is in scope, as in `none`.
#[test]
fn a_nested_function_s_signature_sees_the_enclosing_type_parameters_ki304() {
    let (result, program, mut interner) = infer(
        r#"
fn outer<a>(x: a) -> a {
    fn get(n: Int) -> a { x }
    fn own<a>(y: a) -> a { y }
    own(get(0))
}

fn none<b>(n: Int) -> Option<b> {
    fn empty(m: Int) -> Option<b> { None }
    empty(n)
}
"#,
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let mut scheme = |name: &str| {
        let ids = function_ids(&program.statements, interner.intern(name));
        &result.records.binding_schemes[&ids[0]]
    };
    let (outer, get, own) = (scheme("outer"), scheme("get"), scheme("own"));
    let (none, empty) = (scheme("none"), scheme("empty"));

    assert_eq!(signature(get).1, signature(outer).1);
    assert!(get.forall.is_empty(), "get is quantified over {:?}", get.forall);

    assert_eq!(signature(own).1, &InferType::Var(own.forall[0]));
    assert_ne!(signature(own).1, signature(outer).1);

    assert_eq!(signature(empty).1, signature(none).1);
    assert!(empty.forall.is_empty(), "empty is quantified over {:?}", empty.forall);
}

/// The same for a lambda's annotations: `a` was read as a nominal type of that
/// name.
#[test]
fn a_lambda_s_annotations_see_the_enclosing_type_parameters_ki304() {
    let (result, _, mut interner) = infer(
        r#"
fn outer<a>(x: a) -> a {
    let same = \(y: a) -> y
    same(x)
}

fn apply(f: (Int) -> Int) -> Int { f(1) }

fn checked<b>(x: b) -> (b) -> b { \(y: b) -> x }
"#,
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    for name in ["a", "b"] {
        let nominal = InferType::Con(TypeConstructor::Adt(interner.intern(name)));
        let named = |ty: &InferType| format!("{ty:?}").contains(&format!("{nominal:?}"));
        let wrong: Vec<_> = result.expr_types.values().filter(|ty| named(ty)).collect();
        assert!(wrong.is_empty(), "{name} is a nominal type in {wrong:?}");
    }
}

/// A body whose type has another head than the declared return type is
/// refused, though its type still holds a variable: no solution for it makes
/// an `Option` an `Int`, or a function a `List`.
#[test]
fn a_return_type_with_another_head_is_refused_while_the_body_has_a_variable_ki308() {
    let (result, _, _) = infer(
        r#"
fn none_as_int() -> Int { None }
fn options_as_ints() -> List<Int> { [None] }
fn lambda_as_list() -> List<Int> { \x -> x }
"#,
    );
    let refused: Vec<_> =
        result.diagnostics.iter().filter(|diag| diag.code() == Some("E300")).collect();
    assert_eq!(refused.len(), 3, "{:#?}", result.diagnostics);
}

/// `list(..)` builds a list of its arguments, so it has the type a list
/// literal of them has. Its call was accepted at any type.
#[test]
fn a_call_of_list_is_a_list_of_its_arguments_ki340() {
    let (result, _, _) = infer(
        r#"
fn ints() -> List<Int> { list(1, 2) }
fn none() -> List<String> { list() }
"#,
    );
    assert!(result.diagnostics.is_empty(), "{:#?}", result.diagnostics);

    let (result, _, _) = infer(
        r#"
fn as_int() -> Int { list(1, 2) }
fn as_strings() -> List<String> { list(1, 2) }
fn mixed() { list(1, "a") }
"#,
    );
    let refused: Vec<_> =
        result.diagnostics.iter().filter(|diag| diag.code() == Some("E300")).collect();
    assert_eq!(refused.len(), 3, "{:#?}", result.diagnostics);
}

/// A handler arm's parameter and `resume` are recorded under the arm body's
/// id: the parameter at the operation's signature, and `resume` from the
/// operation's result to the handled expression's type.
#[test]
fn a_handler_arm_s_types_are_recorded_under_its_body_id() {
    let (result, program, _) = infer(
        r#"
effect Ask { ask : (Int) -> String }

fn main() -> String {
    perform Ask.ask(1) handle Ask { ask(resume, x) -> resume("n") }
}
"#,
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    struct Arms(Vec<flux::syntax::expression::ExprId>);
    impl<'ast> Visitor<'ast> for Arms {
        fn visit_expr(&mut self, expr: &'ast Expression) {
            if let Expression::Handle { arms, .. } = expr {
                self.0.extend(arms.iter().map(|arm| arm.body.expr_id()));
            }
            walk_expr(self, expr);
        }
    }
    let mut arms = Arms(Vec::new());
    arms.visit_program(&program);
    let [body] = arms.0[..] else { panic!("one handler arm, got {:?}", arms.0) };

    let int = InferType::Con(flux::types::type_constructor::TypeConstructor::Int);
    let string = InferType::Con(flux::types::type_constructor::TypeConstructor::String);
    let arm = &result.records.handle_arms[&body];
    assert_eq!(arm.params, vec![int.clone()]);
    assert_eq!(arm.state, None);
    let InferType::Fun(resume_params, resume_result, _) = &arm.resume else {
        panic!("resume is a function, got {:?}", arm.resume);
    };
    assert_eq!(resume_params, &vec![string.clone()]);
    assert_eq!(resume_result.as_ref(), &string);
}

/// Each polymorphic use is recorded under its expression's id with one
/// argument per quantifier, an effect row included. A monomorphic name has no
/// entry, nor has a recursive call, unless the function's signature is written
/// in full: then the call instantiates it, at the function's own variables.
#[test]
fn a_polymorphic_use_records_its_type_arguments() {
    let (result, program, interner) = infer(
        r#"
effect Ask { ask : (Int) -> String }

fn each<a, b>(n: Int, x: a, f: (a) -> b with |e) -> b with |e {
    if n > 0 { each(n - 1, x, f) } else { f(x) }
}

fn repeat(n, f) { if n > 0 { repeat(n - 1, f) } else { f(n) } }

fn once(n: Int) -> String with Ask { perform Ask.ask(n) }

fn asks() -> String with Ask { each(1, 2, once) }
"#,
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    struct Names(Vec<(flux::syntax::Identifier, flux::syntax::expression::ExprId)>);
    impl<'ast> Visitor<'ast> for Names {
        fn visit_expr(&mut self, expr: &'ast Expression) {
            if let Expression::Identifier { name, id, .. } = expr {
                self.0.push((*name, *id));
            }
            walk_expr(self, expr);
        }
    }
    let mut names = Names(Vec::new());
    names.visit_program(&program);
    let uses_of = |wanted: &str| -> Vec<_> {
        names
            .0
            .iter()
            .filter(|(name, _)| interner.resolve(*name) == wanted)
            .map(|(_, id)| result.records.uses.get(id))
            .collect()
    };

    assert_eq!(uses_of("once"), [None]);
    assert_eq!(uses_of("repeat"), [None]);
    let [Some(recursive), Some(outer)] = uses_of("each")[..] else {
        panic!("both calls instantiate a written signature: {:?}", uses_of("each"));
    };
    assert_eq!(recursive.args.len(), recursive.scheme.forall.len());
    assert_eq!(outer.args.len(), outer.scheme.forall.len());
    let types: Vec<_> = outer
        .args
        .iter()
        .filter_map(|arg| match arg {
            TypeArg::Type(ty) => Some(ty.clone()),
            TypeArg::Row(_) => None,
        })
        .collect();
    let con = |con| InferType::Con(con);
    assert!(types.contains(&con(TypeConstructor::Int)), "{types:?}");
    assert!(types.contains(&con(TypeConstructor::String)), "{types:?}");
    let rows: Vec<_> = outer
        .args
        .iter()
        .filter_map(|arg| match arg {
            TypeArg::Row(row) => {
                Some(row.concrete().iter().map(|e| interner.resolve(*e)).collect())
            }
            TypeArg::Type(_) => None,
        })
        .collect::<Vec<Vec<_>>>();
    assert_eq!(rows, [["Ask"]]);
}
