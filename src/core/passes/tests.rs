use super::*;
use crate::{
    core::{
        CoreAlt, CoreBinder, CoreBinderId, CoreDef, CoreExpr, CoreHandler, CoreLit, CorePat,
        CorePrimOp, CoreProgram, CoreTag, CoreTopLevelItem, CoreVarRef,
    },
    diagnostics::position::Span,
    syntax::interner::Interner,
};
use std::borrow::Borrow;

fn s() -> Span {
    Span::default()
}

fn binder(raw: u32, name: crate::syntax::Identifier) -> CoreBinder {
    CoreBinder::new(CoreBinderId(raw), name)
}

fn var_ref<B: Borrow<CoreBinder>>(binder: B) -> CoreExpr {
    CoreExpr::bound_var(binder.borrow(), s())
}

// ── case_of_known_constructor ─────────────────────────────────────────────

#[test]
fn cokc_reduces_some_constructor() {
    // Case(Con(Some, [Lit(42)]), [Con(Some, [Var(x)]) → Var(x), Wildcard → Lit(0)])
    //   → Lit(42)
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let expr = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Con {
            tag: CoreTag::Some,
            fields: vec![CoreExpr::Lit(CoreLit::Int(42), s())],
            span: s(),
        }),
        alts: vec![
            CoreAlt {
                pat: CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Var(x_binder)] },
                guard: None,
                rhs: var_ref(x_binder),
                span: s(),
            },
            CoreAlt {
                pat: CorePat::Wildcard,
                guard: None,
                rhs: CoreExpr::Lit(CoreLit::Int(0), s()),
                span: s(),
            },
        ],
        join_ty: None,
        span: s(),
    };

    let result = case_of_known_constructor(expr);
    assert!(
        matches!(result, CoreExpr::Lit(CoreLit::Int(42), _)),
        "expected Lit(42), got {result:?}"
    );
}

#[test]
fn cokc_reduces_bool_literal() {
    // Case(Lit(true), [Lit(true) → Lit(1), Wildcard → Lit(0)])  →  Lit(1)
    let expr = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Lit(CoreLit::Bool(true), s())),
        alts: vec![
            CoreAlt {
                pat: CorePat::Lit(CoreLit::Bool(true)),
                guard: None,
                rhs: CoreExpr::Lit(CoreLit::Int(1), s()),
                span: s(),
            },
            CoreAlt {
                pat: CorePat::Wildcard,
                guard: None,
                rhs: CoreExpr::Lit(CoreLit::Int(0), s()),
                span: s(),
            },
        ],
        join_ty: None,
        span: s(),
    };

    let result = case_of_known_constructor(expr);
    assert!(matches!(result, CoreExpr::Lit(CoreLit::Int(1), _)), "expected Lit(1), got {result:?}");
}

#[test]
fn cokc_skips_guarded_arm() {
    // A guarded arm must not be selected even if the tag matches.
    // The wildcard fallthrough should be chosen instead.
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let guard = CoreExpr::Lit(CoreLit::Bool(false), s()); // always-false guard
    let expr = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Con {
            tag: CoreTag::Some,
            fields: vec![CoreExpr::Lit(CoreLit::Int(1), s())],
            span: s(),
        }),
        alts: vec![
            CoreAlt {
                pat: CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Var(x_binder)] },
                guard: Some(guard),
                rhs: CoreExpr::Lit(CoreLit::Int(99), s()),
                span: s(),
            },
            CoreAlt {
                pat: CorePat::Wildcard,
                guard: None,
                rhs: CoreExpr::Lit(CoreLit::Int(0), s()),
                span: s(),
            },
        ],
        join_ty: None,
        span: s(),
    };

    let result = case_of_known_constructor(expr);
    // Guarded arm is skipped → wildcard arm is selected → Lit(0)
    assert!(
        matches!(result, CoreExpr::Lit(CoreLit::Int(0), _)),
        "expected Lit(0) (guarded arm skipped), got {result:?}"
    );
}

/// `match <scrutinee> { <pat> -> 1, _ -> 2 }`.
fn known_match(scrutinee: CoreExpr, pat: CorePat) -> CoreExpr {
    CoreExpr::Case {
        scrutinee: Box::new(scrutinee),
        alts: vec![
            CoreAlt { pat, guard: None, rhs: int(1), span: s() },
            CoreAlt { pat: CorePat::Wildcard, guard: None, rhs: int(2), span: s() },
        ],
        join_ty: None,
        span: s(),
    }
}

fn some_of(field: CoreExpr) -> CoreExpr {
    CoreExpr::Con { tag: CoreTag::Some, fields: vec![field], span: s() }
}

/// The two passes that select an arm of a known value.
const SELECTING_PASSES: [fn(CoreExpr) -> CoreExpr; 2] = [case_of_known_constructor, constant_fold];

/// A field pattern these passes don't look into says nothing about whether the
/// arm matches, so the arm after it can't be chosen in its place (KI-106).
#[test]
fn a_known_value_keeps_the_case_when_it_cannot_decide_an_arm_ki106() {
    let undecided = [
        (
            some_of(int(1)),
            CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Lit(CoreLit::Int(1))] },
        ),
        (
            some_of(some_of(int(7))),
            CorePat::Con {
                tag: CoreTag::Some,
                fields: vec![CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Wildcard] }],
            },
        ),
    ];
    for pass in SELECTING_PASSES {
        for (scrutinee, pat) in &undecided {
            let result = pass(known_match(scrutinee.clone(), pat.clone()));
            assert!(matches!(result, CoreExpr::Case { .. }), "{pat:?} became {result:?}");
        }
    }
}

/// An arm of another constructor really can't match, so the search goes on.
#[test]
fn a_known_value_moves_past_an_arm_of_another_constructor_ki106() {
    let none = CorePat::Con { tag: CoreTag::None, fields: Vec::new() };
    let nested_in_another_constructor =
        CorePat::Con { tag: CoreTag::Left, fields: vec![CorePat::Lit(CoreLit::Int(1))] };
    for pass in SELECTING_PASSES {
        for pat in [&none, &nested_in_another_constructor] {
            let result = pass(known_match(some_of(int(1)), pat.clone()));
            assert!(
                matches!(result, CoreExpr::Lit(CoreLit::Int(2), _)),
                "{pat:?} became {result:?}"
            );
        }
    }
}

/// A different literal can't match, but a pattern that isn't a literal is not
/// the same answer.
#[test]
fn a_known_literal_only_moves_past_a_different_literal_ki106() {
    for pass in SELECTING_PASSES {
        let other = pass(known_match(int(1), CorePat::Lit(CoreLit::Int(2))));
        assert!(matches!(other, CoreExpr::Lit(CoreLit::Int(2), _)), "{other:?}");
        let not_a_literal = pass(known_match(int(1), CorePat::Tuple(vec![CorePat::Wildcard])));
        assert!(matches!(not_a_literal, CoreExpr::Case { .. }), "{not_a_literal:?}");
    }
}

/// A call that may print, fail or never return.
fn impure_call(function: CoreBinder) -> CoreExpr {
    CoreExpr::App { func: Box::new(var_ref(function)), args: Vec::new(), span: s() }
}

/// A field that isn't pure runs where the value was built and once, however
/// often the arm uses it. Substituting it ran it at each use (KI-168).
#[test]
fn a_known_value_binds_a_field_that_is_not_pure_ki168() {
    let mut interner = Interner::new();
    let noisy = binder(0, interner.intern("noisy"));
    let x = binder(1, interner.intern("x"));
    let doubled =
        CoreExpr::PrimOp { op: CorePrimOp::IAdd, args: vec![var_ref(x), var_ref(x)], span: s() };
    let expr = CoreExpr::Case {
        scrutinee: Box::new(some_of(impure_call(noisy))),
        alts: vec![CoreAlt {
            pat: CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Var(x)] },
            guard: None,
            rhs: doubled,
            span: s(),
        }],
        join_ty: None,
        span: s(),
    };
    for pass in SELECTING_PASSES {
        let result = pass(expr.clone());
        let CoreExpr::Let { var, rhs, body, .. } = &result else {
            panic!("expected a let: {result:?}");
        };
        assert_eq!(var.id, x.id);
        assert!(matches!(rhs.as_ref(), CoreExpr::App { .. }), "{rhs:?}");
        assert!(!format!("{body:?}").contains("App"), "the call was copied: {body:?}");
    }
}

/// Nothing binds a field under `_`, and these passes can't make a binder, so
/// the only way to keep its effect is to keep the `case` (KI-168).
#[test]
fn a_known_value_keeps_the_case_rather_than_drop_a_field_that_is_not_pure_ki168() {
    let mut interner = Interner::new();
    let noisy = binder(0, interner.intern("noisy"));
    let unbound =
        [CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Wildcard] }, CorePat::Wildcard];
    for pass in SELECTING_PASSES {
        for pat in &unbound {
            let result = pass(known_match(some_of(impure_call(noisy)), pat.clone()));
            assert!(matches!(result, CoreExpr::Case { .. }), "{pat:?} became {result:?}");
        }
    }
}

/// A variable bound to the whole value holds its fields' effects (KI-168).
#[test]
fn a_known_value_binds_a_whole_value_that_is_not_pure_ki168() {
    let mut interner = Interner::new();
    let noisy = binder(0, interner.intern("noisy"));
    let whole = binder(1, interner.intern("whole"));
    for pass in SELECTING_PASSES {
        let result = pass(known_match(some_of(impure_call(noisy)), CorePat::Var(whole)));
        assert!(matches!(&result, CoreExpr::Let { var, .. } if var.id == whole.id), "{result:?}");
    }
}

/// A pure field is still free to copy or drop, so these still reduce fully.
#[test]
fn a_known_value_still_substitutes_or_drops_a_pure_field_ki168() {
    let mut interner = Interner::new();
    let y = binder(0, interner.intern("y"));
    let x = binder(1, interner.intern("x"));
    for pass in SELECTING_PASSES {
        let used = CoreExpr::Case {
            scrutinee: Box::new(some_of(var_ref(y))),
            alts: vec![CoreAlt {
                pat: CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Var(x)] },
                guard: None,
                rhs: var_ref(x),
                span: s(),
            }],
            join_ty: None,
            span: s(),
        };
        let substituted = pass(used);
        assert!(matches!(substituted, CoreExpr::Var { .. }), "{substituted:?}");
        let dropped = pass(known_match(
            some_of(var_ref(y)),
            CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Wildcard] },
        ));
        assert!(matches!(dropped, CoreExpr::Lit(CoreLit::Int(1), _)), "{dropped:?}");
    }
}

#[test]
fn cokc_leaves_unknown_scrutinee_alone() {
    // Case(Var(x), [...]) — scrutinee not statically known; must not be reduced.
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let expr = CoreExpr::Case {
        scrutinee: Box::new(var_ref(x_binder)),
        alts: vec![CoreAlt {
            pat: CorePat::Wildcard,
            guard: None,
            rhs: CoreExpr::Lit(CoreLit::Int(0), s()),
            span: s(),
        }],
        join_ty: None,
        span: s(),
    };

    let result = case_of_known_constructor(expr);
    assert!(matches!(result, CoreExpr::Case { .. }), "should remain a Case");
}

// ── inline_trivial_lets ───────────────────────────────────────────────────

#[test]
fn inline_trivial_substitutes_literal() {
    // let x = 5; x  →  5
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let expr = CoreExpr::Let {
        var: x_binder,
        rhs: Box::new(CoreExpr::Lit(CoreLit::Int(5), s())),
        body: Box::new(var_ref(x_binder)),
        span: s(),
    };

    let result = inline_trivial_lets(expr);
    assert!(matches!(result, CoreExpr::Lit(CoreLit::Int(5), _)), "expected Lit(5), got {result:?}");
}

#[test]
fn inline_trivial_copy_propagation() {
    // let x = y; x  →  y
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let y = interner.intern("y");
    let x_binder = binder(0, x);
    let y_binder = binder(1, y);

    let expr = CoreExpr::Let {
        var: x_binder,
        rhs: Box::new(var_ref(y_binder)),
        body: Box::new(var_ref(x_binder)),
        span: s(),
    };

    let result = inline_trivial_lets(expr);
    assert!(
        matches!(result, CoreExpr::Var { var, .. } if var.binder == Some(y_binder.id)),
        "expected Var(y), got {result:?}"
    );
}

#[test]
fn inline_trivial_multiple_uses() {
    // let x = 3; PrimOp(Add, [x, x])  →  PrimOp(Add, [3, 3])
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let expr = CoreExpr::Let {
        var: x_binder,
        rhs: Box::new(CoreExpr::Lit(CoreLit::Int(3), s())),
        body: Box::new(CoreExpr::PrimOp {
            op: CorePrimOp::IAdd,
            args: vec![var_ref(x_binder), var_ref(x_binder)],
            span: s(),
        }),
        span: s(),
    };

    let result = inline_trivial_lets(expr);
    match result {
        CoreExpr::PrimOp { args, .. } => {
            assert!(matches!(args[0], CoreExpr::Lit(CoreLit::Int(3), _)));
            assert!(matches!(args[1], CoreExpr::Lit(CoreLit::Int(3), _)));
        }
        other => panic!("expected PrimOp, got {other:?}"),
    }
}

#[test]
fn run_core_passes_reports_aether_contract_stage() {
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);
    let mut program = CoreProgram::new(
        vec![CoreDef {
            name: x,
            binder: x_binder,
            expr: var_ref(x_binder),
            is_dict_def: false,
            borrow_signature: None,
            result_ty: None,
            is_anonymous: false,
            is_recursive: false,
            fip: None,
            span: s(),
        }],
        Vec::new(),
    );

    run_core_passes_with_interner(&mut program, &interner, false)
        .expect("semantic core passes should succeed without Aether validation");
}

#[test]
fn primop_promote_keeps_bare_delete_bound_to_flow_list_delete() {
    let mut interner = Interner::new();
    let flow = interner.intern("Flow");
    let list = interner.intern("List");
    let delete = interner.intern("delete");
    let main = interner.intern("main");
    let xs = interner.intern("xs");
    let x = interner.intern("x");

    let delete_binder = binder(0, delete);
    let xs_binder = binder(1, xs);
    let x_binder = binder(2, x);
    let main_binder = binder(3, main);

    let delete_def = CoreDef {
        name: delete,
        binder: delete_binder,
        expr: CoreExpr::Lam {
            params: vec![xs_binder, x_binder],
            param_types: vec![],
            result_ty: None,
            body: Box::new(CoreExpr::Lit(CoreLit::Unit, s())),
            span: s(),
        },
        is_dict_def: false,
        borrow_signature: None,
        result_ty: None,
        is_anonymous: false,
        is_recursive: false,
        fip: None,
        span: s(),
    };

    let main_def = CoreDef {
        name: main,
        binder: main_binder,
        expr: CoreExpr::App {
            func: Box::new(CoreExpr::Var {
                var: CoreVarRef { name: delete, binder: Some(delete_binder.id) },
                span: s(),
            }),
            args: vec![CoreExpr::Lit(CoreLit::Int(1), s()), CoreExpr::Lit(CoreLit::Int(2), s())],
            span: s(),
        },
        is_dict_def: false,
        borrow_signature: None,
        result_ty: None,
        is_anonymous: false,
        is_recursive: false,
        fip: None,
        span: s(),
    };

    let mut program = CoreProgram::new(
        vec![delete_def, main_def],
        vec![
            CoreTopLevelItem::Module {
                name: flow,
                body: vec![CoreTopLevelItem::Module {
                    name: list,
                    body: vec![CoreTopLevelItem::Function {
                        is_public: true,
                        name: delete,
                        type_params: Vec::new(),
                        parameters: vec![xs, x],
                        parameter_types: Vec::new(),
                        return_type: None,
                        effects: Vec::new(),
                        span: s(),
                    }],
                    span: s(),
                }],
                span: s(),
            },
            CoreTopLevelItem::Function {
                is_public: true,
                name: main,
                type_params: Vec::new(),
                parameters: Vec::new(),
                parameter_types: Vec::new(),
                return_type: None,
                effects: Vec::new(),
                span: s(),
            },
        ],
    );

    promote_builtins(&mut program, &interner);

    match &program.defs[1].expr {
        CoreExpr::App { .. } => {}
        other => panic!("expected bare delete to remain a stdlib call, got {other:?}"),
    }
}

#[test]
fn primop_promote_promotes_explicit_map_delete_name() {
    let mut interner = Interner::new();
    let map_delete = interner.intern("map_delete");
    let main = interner.intern("main");
    let main_binder = binder(0, main);

    let main_def = CoreDef {
        name: main,
        binder: main_binder,
        expr: CoreExpr::App {
            func: Box::new(CoreExpr::Var {
                var: CoreVarRef { name: map_delete, binder: None },
                span: s(),
            }),
            args: vec![CoreExpr::Lit(CoreLit::Int(1), s()), CoreExpr::Lit(CoreLit::Int(2), s())],
            span: s(),
        },
        is_dict_def: false,
        borrow_signature: None,
        result_ty: None,
        is_anonymous: false,
        is_recursive: false,
        fip: None,
        span: s(),
    };

    let mut program = CoreProgram::new(
        vec![main_def],
        vec![CoreTopLevelItem::Function {
            is_public: true,
            name: main,
            type_params: Vec::new(),
            parameters: Vec::new(),
            parameter_types: Vec::new(),
            return_type: None,
            effects: Vec::new(),
            span: s(),
        }],
    );

    promote_builtins(&mut program, &interner);

    match &program.defs[0].expr {
        CoreExpr::PrimOp { op, .. } => assert_eq!(*op, CorePrimOp::HamtDelete),
        other => panic!("expected explicit map_delete promotion, got {other:?}"),
    }
}

#[test]
fn inline_trivial_does_not_inline_non_trivial() {
    // let x = PrimOp(Add, ...); x  — must keep the let.
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let a = interner.intern("a");
    let b = interner.intern("b");
    let x_binder = binder(0, x);
    let a_binder = binder(1, a);
    let b_binder = binder(2, b);

    let expr = CoreExpr::Let {
        var: x_binder,
        rhs: Box::new(CoreExpr::PrimOp {
            op: CorePrimOp::IAdd,
            args: vec![var_ref(a_binder), var_ref(b_binder)],
            span: s(),
        }),
        body: Box::new(var_ref(x_binder)),
        span: s(),
    };

    let result = inline_trivial_lets(expr);
    assert!(matches!(result, CoreExpr::Let { .. }), "non-trivial rhs must keep the Let");
}

#[test]
fn inline_trivial_substitutes_inside_handler_body() {
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let resume = interner.intern("resume");
    let op = interner.intern("print");
    let effect = interner.intern("Console");
    let x_binder = binder(0, x);
    let resume_binder = binder(1, resume);

    let expr = CoreExpr::Let {
        var: x_binder,
        rhs: Box::new(CoreExpr::Lit(CoreLit::Int(5), s())),
        body: Box::new(CoreExpr::Handle {
            body: Box::new(CoreExpr::Lit(CoreLit::Unit, s())),
            effect,
            parameter: None,
            handlers: vec![CoreHandler {
                operation: op,
                params: vec![],
                param_types: vec![],
                resume: resume_binder,
                resume_ty: None,
                state: None,
                state_ty: None,
                body: var_ref(x_binder),
                span: s(),
            }],
            span: s(),
        }),
        span: s(),
    };

    let result = inline_trivial_lets(expr);
    match result {
        CoreExpr::Handle { handlers, .. } => {
            assert!(matches!(handlers[0].body, CoreExpr::Lit(CoreLit::Int(5), _)));
        }
        other => panic!("expected Handle, got {other:?}"),
    }
}

#[test]
fn inline_trivial_respects_handler_shadowing() {
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let resume = interner.intern("resume");
    let op = interner.intern("print");
    let effect = interner.intern("Console");
    let outer_x = binder(0, x);
    let handler_x = binder(1, x);
    let resume_binder = binder(2, resume);

    let expr = CoreExpr::Let {
        var: outer_x,
        rhs: Box::new(CoreExpr::Lit(CoreLit::Int(5), s())),
        body: Box::new(CoreExpr::Handle {
            body: Box::new(CoreExpr::Lit(CoreLit::Unit, s())),
            effect,
            parameter: None,
            handlers: vec![CoreHandler {
                operation: op,
                params: vec![handler_x],
                param_types: vec![],
                resume: resume_binder,
                resume_ty: None,
                state: None,
                state_ty: None,
                body: var_ref(handler_x),
                span: s(),
            }],
            span: s(),
        }),
        span: s(),
    };

    let result = inline_trivial_lets(expr);
    match result {
        CoreExpr::Handle { handlers, .. } => {
            assert!(matches!(
                handlers[0].body,
                CoreExpr::Var { ref var, .. } if var.binder == Some(handler_x.id)
            ));
        }
        other => panic!("expected Handle, got {other:?}"),
    }
}

// ── combined: COKC + inline_trivial ──────────────────────────────────────

#[test]
fn cokc_then_inline_collapses_field_binding() {
    // COKC creates `let x = Lit(7)` from a field binding; inline_trivial then
    // substitutes it so the final result is just Lit(7).
    //
    // Case(Con(Some, [Lit(7)]), [Con(Some, [Var(x)]) → x])
    //   --COKC→  let x = Lit(7); Var(x)   (field binding)
    //   --inline→  Lit(7)
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let expr = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Con {
            tag: CoreTag::Some,
            fields: vec![CoreExpr::Lit(CoreLit::Int(7), s())],
            span: s(),
        }),
        alts: vec![CoreAlt {
            pat: CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Var(x_binder)] },
            guard: None,
            rhs: var_ref(x_binder),
            span: s(),
        }],
        join_ty: None,
        span: s(),
    };

    // COKC substitutes x := Lit(7) directly (no intermediate let needed
    // since the field count is one and the pattern is Var).
    let result = case_of_known_constructor(expr);
    let result = inline_trivial_lets(result);
    assert!(matches!(result, CoreExpr::Lit(CoreLit::Int(7), _)), "expected Lit(7), got {result:?}");
}

// ── case_of_case ─────────────────────────────────────────────────────────

#[test]
fn case_of_case_pushes_outer_into_inner_arms() {
    // case (case x of { True -> Some(1); False -> None }) of
    //   { Some(y) -> y; None -> 0 }
    // →
    // case x of { True -> case Some(1) of { Some(y) -> y; None -> 0 };
    //             False -> case None of { Some(y) -> y; None -> 0 } }
    //
    // After COKC the inner cases reduce:
    //   True arm → 1,  False arm → 0
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let y = interner.intern("y");
    let x_binder = binder(0, x);
    let y_binder = binder(1, y);

    let inner_case = CoreExpr::Case {
        scrutinee: Box::new(var_ref(x_binder)),
        alts: vec![
            CoreAlt {
                pat: CorePat::Lit(CoreLit::Bool(true)),
                guard: None,
                rhs: CoreExpr::Con {
                    tag: CoreTag::Some,
                    fields: vec![CoreExpr::Lit(CoreLit::Int(1), s())],
                    span: s(),
                },
                span: s(),
            },
            CoreAlt {
                pat: CorePat::Lit(CoreLit::Bool(false)),
                guard: None,
                rhs: CoreExpr::Con { tag: CoreTag::None, fields: vec![], span: s() },
                span: s(),
            },
        ],
        join_ty: None,
        span: s(),
    };

    let outer_case = CoreExpr::Case {
        scrutinee: Box::new(inner_case),
        alts: vec![
            CoreAlt {
                pat: CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Var(y_binder)] },
                guard: None,
                rhs: var_ref(y_binder),
                span: s(),
            },
            CoreAlt {
                pat: CorePat::Con { tag: CoreTag::None, fields: vec![] },
                guard: None,
                rhs: CoreExpr::Lit(CoreLit::Int(0), s()),
                span: s(),
            },
        ],
        join_ty: None,
        span: s(),
    };

    let result = case_of_case(outer_case);

    // The result should be: case x of { True -> ...; False -> ... }
    // where the inner cases have been pushed down.
    match &result {
        CoreExpr::Case { scrutinee, alts, .. } => {
            // Scrutinee should be Var(x), not another Case.
            assert!(
                matches!(**scrutinee, CoreExpr::Var { .. }),
                "scrutinee should be Var(x) after case-of-case, got {scrutinee:?}"
            );
            assert_eq!(alts.len(), 2, "expected 2 alternatives");
            // Each arm's RHS should now be a nested Case (outer pushed in).
            for alt in alts {
                assert!(
                    matches!(alt.rhs, CoreExpr::Case { .. }),
                    "inner arm RHS should be a Case, got {:?}",
                    alt.rhs
                );
            }
        }
        other => panic!("expected Case, got {other:?}"),
    }

    // After COKC, the pushed-down cases should reduce fully.
    let result = case_of_known_constructor(result);
    match &result {
        CoreExpr::Case { alts, .. } => {
            // True arm: case Some(1) of { Some(y) -> y; ... } → 1
            assert!(
                matches!(alts[0].rhs, CoreExpr::Lit(CoreLit::Int(1), _)),
                "True arm should reduce to Lit(1), got {:?}",
                alts[0].rhs
            );
            // False arm: case None of { ...; None -> 0 } → 0
            assert!(
                matches!(alts[1].rhs, CoreExpr::Lit(CoreLit::Int(0), _)),
                "False arm should reduce to Lit(0), got {:?}",
                alts[1].rhs
            );
        }
        other => panic!("expected Case after COKC, got {other:?}"),
    }
}

#[test]
fn case_of_case_leaves_non_case_scrutinee_alone() {
    // case Var(x) of { ... } — scrutinee is not a Case, no transformation.
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let expr = CoreExpr::Case {
        scrutinee: Box::new(var_ref(x_binder)),
        alts: vec![CoreAlt {
            pat: CorePat::Wildcard,
            guard: None,
            rhs: CoreExpr::Lit(CoreLit::Int(0), s()),
            span: s(),
        }],
        join_ty: None,
        span: s(),
    };

    let result = case_of_case(expr);
    match &result {
        CoreExpr::Case { scrutinee, .. } => {
            assert!(matches!(**scrutinee, CoreExpr::Var { .. }), "scrutinee should remain Var");
        }
        other => panic!("expected Case, got {other:?}"),
    }
}

#[test]
fn case_of_case_preserves_inner_guards() {
    // case (case x of { True if g -> A; _ -> B }) of { ... }
    // Guards on inner arms must be preserved after transformation.
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let g = interner.intern("g");
    let x_binder = binder(0, x);
    let g_binder = binder(1, g);

    let inner = CoreExpr::Case {
        scrutinee: Box::new(var_ref(x_binder)),
        alts: vec![
            CoreAlt {
                pat: CorePat::Lit(CoreLit::Bool(true)),
                guard: Some(var_ref(g_binder)),
                rhs: CoreExpr::Lit(CoreLit::Int(1), s()),
                span: s(),
            },
            CoreAlt {
                pat: CorePat::Wildcard,
                guard: None,
                rhs: CoreExpr::Lit(CoreLit::Int(2), s()),
                span: s(),
            },
        ],
        join_ty: None,
        span: s(),
    };

    let outer = CoreExpr::Case {
        scrutinee: Box::new(inner),
        alts: vec![CoreAlt {
            pat: CorePat::Wildcard,
            guard: None,
            rhs: CoreExpr::Lit(CoreLit::Int(99), s()),
            span: s(),
        }],
        join_ty: None,
        span: s(),
    };

    let result = case_of_case(outer);
    match &result {
        CoreExpr::Case { alts, .. } => {
            // First inner alt should still have its guard.
            assert!(alts[0].guard.is_some(), "guard on first inner alt must be preserved");
        }
        other => panic!("expected Case, got {other:?}"),
    }
}

// ── inline_lets (occurrence-based inliner) ────────────────────────────────

#[test]
fn inliner_eliminates_dead_binding() {
    // let x = 5; 42  →  42  (x is unused)
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let expr = CoreExpr::Let {
        var: x_binder,
        rhs: Box::new(CoreExpr::Lit(CoreLit::Int(5), s())),
        body: Box::new(CoreExpr::Lit(CoreLit::Int(42), s())),
        span: s(),
    };

    let result = inline_lets(expr);
    assert!(
        matches!(result, CoreExpr::Lit(CoreLit::Int(42), _)),
        "dead binding should be eliminated, got {result:?}"
    );
}

#[test]
fn inliner_inlines_single_use() {
    // let x = PrimOp(IAdd, [1, 2]); PrimOp(IMul, [x, 3])
    //   → PrimOp(IMul, [PrimOp(IAdd, [1, 2]), 3])
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let rhs = CoreExpr::PrimOp {
        op: CorePrimOp::IAdd,
        args: vec![CoreExpr::Lit(CoreLit::Int(1), s()), CoreExpr::Lit(CoreLit::Int(2), s())],
        span: s(),
    };
    let body = CoreExpr::PrimOp {
        op: CorePrimOp::IMul,
        args: vec![var_ref(x_binder), CoreExpr::Lit(CoreLit::Int(3), s())],
        span: s(),
    };
    let expr = CoreExpr::Let { var: x_binder, rhs: Box::new(rhs), body: Box::new(body), span: s() };

    let result = inline_lets(expr);
    // Should be a PrimOp(IMul, ...) not a Let.
    assert!(
        matches!(result, CoreExpr::PrimOp { op: CorePrimOp::IMul, .. }),
        "single-use binding should be inlined, got {result:?}"
    );
}

#[test]
fn inliner_inlines_small_multi_use() {
    // let x = 3; PrimOp(IAdd, [x, x])  →  PrimOp(IAdd, [3, 3])
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let expr = CoreExpr::Let {
        var: x_binder,
        rhs: Box::new(CoreExpr::Lit(CoreLit::Int(3), s())),
        body: Box::new(CoreExpr::PrimOp {
            op: CorePrimOp::IAdd,
            args: vec![var_ref(x_binder), var_ref(x_binder)],
            span: s(),
        }),
        span: s(),
    };

    let result = inline_lets(expr);
    match result {
        CoreExpr::PrimOp { args, .. } => {
            assert!(matches!(args[0], CoreExpr::Lit(CoreLit::Int(3), _)));
            assert!(matches!(args[1], CoreExpr::Lit(CoreLit::Int(3), _)));
        }
        other => panic!("expected PrimOp, got {other:?}"),
    }
}

#[test]
fn inliner_preserves_letrec() {
    // letrec f = Lam(...); f(1)  — recursive bindings must NOT be inlined.
    let mut interner = Interner::new();
    let f = interner.intern("f");
    let f_binder = binder(0, f);

    let expr = CoreExpr::LetRec {
        var: f_binder,
        rhs: Box::new(CoreExpr::Lam {
            params: vec![binder(1, interner.intern("n"))],
            param_types: vec![],
            result_ty: None,
            body: Box::new(CoreExpr::Lit(CoreLit::Int(0), s())),
            span: s(),
        }),
        body: Box::new(CoreExpr::App {
            func: Box::new(var_ref(f_binder)),
            args: vec![CoreExpr::Lit(CoreLit::Int(1), s())],
            span: s(),
        }),
        span: s(),
    };

    let result = inline_lets(expr);
    assert!(matches!(result, CoreExpr::LetRec { .. }), "letrec must be preserved, got {result:?}");
}

/// [`anf_normalize`] in a program with no definitions.
fn normalized(expr: CoreExpr, next_id: &mut u32) -> CoreExpr {
    let mut program = CoreProgram::new(Vec::new(), Vec::new());
    let globals = lint::types::Globals::default();
    anf_normalize(expr, next_id, &mut TypeOf::new(&mut program, &globals))
}

// ── anf_normalize ─────────────────────────────────────────────────────────

#[test]
fn anf_flattens_nested_primop_args() {
    // PrimOp(IAdd, [PrimOp(IMul, [2, 3]), Lit(1)])
    //   → Let(t0, PrimOp(IMul, [2, 3]),
    //       PrimOp(IAdd, [Var(t0), 1]))
    let nested = CoreExpr::PrimOp {
        op: CorePrimOp::IAdd,
        args: vec![
            CoreExpr::PrimOp {
                op: CorePrimOp::IMul,
                args: vec![
                    CoreExpr::Lit(CoreLit::Int(2), s()),
                    CoreExpr::Lit(CoreLit::Int(3), s()),
                ],
                span: s(),
            },
            CoreExpr::Lit(CoreLit::Int(1), s()),
        ],
        span: s(),
    };

    let mut next_id = 100;
    let result = normalized(nested, &mut next_id);

    // Should be Let(_, PrimOp(IMul, ...), PrimOp(IAdd, [Var, Lit]))
    match &result {
        CoreExpr::Let { rhs, body, .. } => {
            assert!(
                matches!(**rhs, CoreExpr::PrimOp { op: CorePrimOp::IMul, .. }),
                "rhs should be IMul, got {rhs:?}"
            );
            assert!(
                matches!(**body, CoreExpr::PrimOp { op: CorePrimOp::IAdd, .. }),
                "body should be IAdd, got {body:?}"
            );
            // The IAdd args should be trivial (Var, Lit).
            if let CoreExpr::PrimOp { args, .. } = &**body {
                assert!(
                    matches!(args[0], CoreExpr::Var { .. }),
                    "first arg should be Var, got {:?}",
                    args[0]
                );
                assert!(
                    matches!(args[1], CoreExpr::Lit(CoreLit::Int(1), _)),
                    "second arg should be Lit(1), got {:?}",
                    args[1]
                );
            }
        }
        other => panic!("expected Let, got {other:?}"),
    }
}

#[test]
fn anf_leaves_trivial_expressions_alone() {
    // Var and Lit are already trivial — no let-binding needed.
    let mut interner = Interner::new();
    let x = interner.intern("x");
    let x_binder = binder(0, x);

    let var_expr = var_ref(x_binder);
    let lit_expr = CoreExpr::Lit(CoreLit::Int(42), s());

    let mut next_id = 100;
    let r1 = normalized(var_expr.clone(), &mut next_id);
    let r2 = normalized(lit_expr.clone(), &mut next_id);

    assert!(matches!(r1, CoreExpr::Var { .. }));
    assert!(matches!(r2, CoreExpr::Lit(CoreLit::Int(42), _)));
    // No fresh binders should have been allocated.
    assert_eq!(next_id, 100);
}

#[test]
fn anf_normalizes_app_func_and_args() {
    // App(PrimOp(IAdd, [1, 2]), [PrimOp(IMul, [3, 4])])
    // Both func and arg should be let-bound.
    let expr = CoreExpr::App {
        func: Box::new(CoreExpr::PrimOp {
            op: CorePrimOp::IAdd,
            args: vec![CoreExpr::Lit(CoreLit::Int(1), s()), CoreExpr::Lit(CoreLit::Int(2), s())],
            span: s(),
        }),
        args: vec![CoreExpr::PrimOp {
            op: CorePrimOp::IMul,
            args: vec![CoreExpr::Lit(CoreLit::Int(3), s()), CoreExpr::Lit(CoreLit::Int(4), s())],
            span: s(),
        }],
        span: s(),
    };

    let mut next_id = 100;
    let result = normalized(expr, &mut next_id);

    // Should produce two Let bindings wrapping an App of trivial operands.
    // Let(t0, PrimOp(IAdd,...), Let(t1, PrimOp(IMul,...), App(Var(t0), [Var(t1)])))
    match &result {
        CoreExpr::Let { body, .. } => match &**body {
            CoreExpr::Let { body: inner, .. } => {
                assert!(
                    matches!(**inner, CoreExpr::App { .. }),
                    "innermost should be App, got {inner:?}"
                );
            }
            other => panic!("expected inner Let, got {other:?}"),
        },
        other => panic!("expected outer Let, got {other:?}"),
    }
    assert_eq!(next_id, 102, "should have allocated 2 fresh binders");
}

#[test]
fn run_core_passes_rejects_malformed_aether_before_lowering() {
    let mut interner = Interner::new();
    let xs = binder(1, interner.intern("xs"));

    let expr = crate::aether::AetherExpr::Drop {
        var: crate::core::CoreVarRef::resolved(&xs),
        body: Box::new(crate::aether::AetherExpr::bound_var(xs, s())),
        span: s(),
    };
    let err = crate::aether::verify::verify_contract_aether(&expr)
        .expect_err("expected malformed Aether to fail");
    assert!(
        err.iter().any(|e| matches!(e.kind, crate::aether::verify::AetherErrorKind::UnsafeDrop)),
        "unexpected Aether verification errors: {err:?}"
    );
}

/// Any build can show this, so it reads as a compiler bug, names the function
/// and says how to get past it.
#[test]
fn a_rejected_plan_reads_as_a_compiler_bug_and_names_its_function() {
    let mut interner = Interner::new();
    let peel = binder(0, interner.intern("peel"));
    let xs = binder(1, interner.intern("xs"));
    let expr = crate::aether::AetherExpr::Drop {
        var: crate::core::CoreVarRef::resolved(&xs),
        body: Box::new(crate::aether::AetherExpr::bound_var(xs, s())),
        span: s(),
    };
    let def = crate::aether::AetherDef::from_core(CoreDef::new(
        peel,
        CoreExpr::Lit(crate::core::CoreLit::Int(0), s()),
        false,
        s(),
    ));
    let program = crate::aether::AetherProgram::new(
        CoreProgram::new(Vec::new(), Vec::new()),
        vec![crate::aether::AetherDef { expr, ..def }],
        Vec::new(),
    );
    let error = verify_aether_program_contract(&program, Some(&interner))
        .expect_err("a drop read afterwards is rejected");
    let message = error.message().expect("a message");
    assert!(message.contains("compiler bug"), "{message}");
    assert!(message.contains("`peel`"), "{message}");
    assert!(!message.contains("definition `"), "{message}");
    assert!(message.contains("UnsafeDrop") || message.contains("UsedAfterRelease"), "{message}");
    let rendered = format!("{error:?}");
    assert!(rendered.contains("issues"), "{rendered}");
    assert!(rendered.contains("FLUX_AETHER_VERIFY=0"), "{rendered}");
}

/// A top-level expression has no name of its own: its `name` is a placeholder
/// symbol that belongs to whatever was interned first (KI-167).
#[test]
fn a_rejected_top_level_expression_is_not_named_after_another_symbol_ki167() {
    let mut interner = Interner::new();
    let placeholder = binder(0, interner.intern("unrelated"));
    let xs = binder(1, interner.intern("xs"));
    let expr = crate::aether::AetherExpr::Drop {
        var: crate::core::CoreVarRef::resolved(&xs),
        body: Box::new(crate::aether::AetherExpr::bound_var(xs, s())),
        span: s(),
    };
    let def = crate::aether::AetherDef::from_core(CoreDef::new_anonymous(
        placeholder,
        CoreExpr::Lit(crate::core::CoreLit::Int(0), s()),
        false,
        s(),
    ));
    let program = crate::aether::AetherProgram::new(
        CoreProgram::new(Vec::new(), Vec::new()),
        vec![crate::aether::AetherDef { expr, ..def }],
        Vec::new(),
    );
    let error = verify_aether_program_contract(&program, Some(&interner))
        .expect_err("a drop read afterwards is rejected");
    let message = error.message().expect("a message");
    assert!(!message.contains("unrelated"), "{message}");
    assert!(message.contains("a top-level expression"), "{message}");
}

/// A pattern binds its variables as surely as a `let` does. An id given out
/// again makes a temporary and an arm's field one variable, and the temporary's
/// drop then cancels the field's dup (KI-167).
#[test]
fn a_fresh_binder_id_is_above_every_id_a_pattern_binds_ki167() {
    let mut interner = Interner::new();
    let f = binder(0, interner.intern("f"));
    let nested = binder(5, interner.intern("nested"));
    let last = binder(9, interner.intern("last"));
    let expr = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Lit(CoreLit::Int(0), s())),
        alts: vec![CoreAlt {
            pat: CorePat::Con {
                tag: CoreTag::Some,
                fields: vec![CorePat::Tuple(vec![CorePat::Var(nested), CorePat::Var(last)])],
            },
            guard: None,
            rhs: CoreExpr::Lit(CoreLit::Int(0), s()),
            span: s(),
        }],
        join_ty: None,
        span: s(),
    };
    let program = CoreProgram::new(vec![CoreDef::new(f, expr, false, s())], Vec::new());
    assert_eq!(next_fresh_binder_id(&program), 10);
}

#[test]
fn core_lint_is_fatal_with_e998() {
    let mut interner = Interner::new();
    let f = interner.intern("f");
    let x = interner.intern("x");
    let x_binder = binder(0, x);
    let mut program = CoreProgram::new(
        vec![CoreDef {
            name: f,
            binder: binder(1, f),
            expr: CoreExpr::Lam {
                params: vec![x_binder],
                param_types: vec![None, None],
                result_ty: None,
                body: Box::new(var_ref(x_binder)),
                span: s(),
            },
            is_dict_def: false,
            borrow_signature: None,
            result_ty: None,
            is_anonymous: false,
            is_recursive: false,
            fip: None,
            span: s(),
        }],
        Vec::new(),
    );

    let err = run_core_passes_with_interner(&mut program, &interner, false)
        .expect_err("malformed Core should fail");
    assert_eq!(err.code(), Some("E998"));
}

#[test]
fn algebraic_simplify_removes_int_identity() {
    let expr = CoreExpr::PrimOp {
        op: CorePrimOp::IAdd,
        args: vec![
            var_ref(binder(0, Interner::new().intern("x"))),
            CoreExpr::Lit(CoreLit::Int(0), s()),
        ],
        span: s(),
    };

    let result = algebraic_simplify(expr);
    assert!(matches!(result, CoreExpr::Var { .. }));
}

fn binary(op: CorePrimOp, lhs: CoreExpr, rhs: CoreExpr) -> CoreExpr {
    CoreExpr::PrimOp { op, args: vec![lhs, rhs], span: s() }
}

fn float(f: f64) -> CoreExpr {
    CoreExpr::Lit(CoreLit::Float(f), s())
}

/// `!(a == b)` is `a != b` only where both are the built-in comparison.
#[test]
fn algebraic_simplify_turns_a_negated_equality_around_ki362() {
    let negated = |inner| CoreExpr::PrimOp { op: CorePrimOp::Not, args: vec![inner], span: s() };
    for (op, opposite) in [
        (CorePrimOp::Eq, CorePrimOp::NEq),
        (CorePrimOp::ICmpNe, CorePrimOp::ICmpEq),
        (CorePrimOp::FCmpEq, CorePrimOp::FCmpNe),
    ] {
        let result = algebraic_simplify(negated(binary(op, int(1), int(2))));
        assert!(matches!(result, CoreExpr::PrimOp { op, .. } if op == opposite), "{result:?}");
    }
    let less = algebraic_simplify(negated(binary(CorePrimOp::ICmpLt, int(1), int(2))));
    assert!(matches!(less, CoreExpr::PrimOp { op: CorePrimOp::Not, .. }), "{less:?}");
}

#[test]
fn algebraic_simplify_keeps_ieee_float_results_ki200() {
    let x = binder(0, Interner::new().intern("x"));
    let kept = [
        ("x + 0.0", binary(CorePrimOp::FAdd, var_ref(x), float(0.0))),
        ("0.0 + x", binary(CorePrimOp::FAdd, float(0.0), var_ref(x))),
        ("x - (-0.0)", binary(CorePrimOp::FSub, var_ref(x), float(-0.0))),
        ("x * 0.0", binary(CorePrimOp::FMul, var_ref(x), float(0.0))),
        ("0.0 * x", binary(CorePrimOp::FMul, float(0.0), var_ref(x))),
    ];
    for (name, expr) in kept {
        let result = algebraic_simplify(expr);
        assert!(matches!(result, CoreExpr::PrimOp { .. }), "{name} became {result:?}");
    }
    let simplified = [
        ("x + (-0.0)", binary(CorePrimOp::FAdd, var_ref(x), float(-0.0))),
        ("(-0.0) + x", binary(CorePrimOp::FAdd, float(-0.0), var_ref(x))),
        ("x - 0.0", binary(CorePrimOp::FSub, var_ref(x), float(0.0))),
        ("x * 1.0", binary(CorePrimOp::FMul, var_ref(x), float(1.0))),
        ("x / 1.0", binary(CorePrimOp::FDiv, var_ref(x), float(1.0))),
    ];
    for (name, expr) in simplified {
        let result = algebraic_simplify(expr);
        assert!(matches!(result, CoreExpr::Var { .. }), "{name} became {result:?}");
    }
}

/// KI-200: an identity that discards an operand applies only when the
/// operand is pure. The pass runs before ANF, so an operand can be a call
/// whose effects the program still has to run.
#[test]
fn algebraic_simplify_evaluates_a_dropped_operand_with_effects_ki200() {
    let mut interner = Interner::new();
    let f = binder(0, interner.intern("f"));
    let y = binder(1, interner.intern("y"));
    let call = || CoreExpr::App { func: Box::new(var_ref(f)), args: Vec::new(), span: s() };
    let kept = [
        ("f() * 0", binary(CorePrimOp::IMul, call(), int(0))),
        ("0 * f()", binary(CorePrimOp::IMul, int(0), call())),
        ("f() mod 1", binary(CorePrimOp::IMod, call(), int(1))),
    ];
    for (name, expr) in kept {
        let result = algebraic_simplify(expr);
        assert!(matches!(result, CoreExpr::PrimOp { .. }), "{name} became {result:?}");
    }
    let result = algebraic_simplify(binary(CorePrimOp::IMul, var_ref(y), int(0)));
    assert!(matches!(result, CoreExpr::Lit(CoreLit::Int(0), _)), "y * 0 became {result:?}");
}

#[test]
fn primop_effect_class_distinguishes_pure_can_fail_and_has_effect() {
    assert_eq!(helpers::primop_effect_class(&CorePrimOp::IAdd), helpers::PrimOpEffectClass::Pure);
    assert_eq!(
        helpers::primop_effect_class(&CorePrimOp::IDiv),
        helpers::PrimOpEffectClass::CanFail
    );
    assert_eq!(
        helpers::primop_effect_class(&CorePrimOp::Println),
        helpers::PrimOpEffectClass::HasEffect
    );
    assert_eq!(
        helpers::primop_effect_class(&CorePrimOp::Panic),
        helpers::PrimOpEffectClass::HasEffect
    );
}

/// No effect label says what these do, and deleting one loses it.
#[test]
fn a_primitive_is_dropped_only_if_it_just_computes_ki410() {
    use CorePrimOp::*;
    let kept = [
        AssertThrows,
        Try,
        TaskSpawn,
        TaskCancel,
        TaskBlockingJoin,
        TaskAwait,
        FiberRunAsync,
        FiberForkScoped,
        FiberCancelScope,
        FiberSleep,
        FiberFail,
        ChanMake,
        ChanSend,
        ChanTrySend,
        ChanTryRecv,
        ChanClose,
        EventSend,
        EventPoll,
        EventWait,
        TcpConnect,
        TcpWriteAll,
        TcpClose,
        HttpServeConfig,
        HttpRegisterConnection,
        HttpServerStopped,
        HttpShutdown,
        YieldTo,
        EvvSet,
        PerformDirect,
        InPlaceSetState,
    ];
    for op in kept {
        let class = helpers::primop_effect_class(&op);
        assert_eq!(class, helpers::PrimOpEffectClass::HasEffect, "{op:?}");
    }
    let dropped = [
        Add, Lt, CmpEq, Unwrap, Len, ArrayGet, ArraySet, HamtGet, HamtSet, ToString, Split,
        ParseInt, TypeOf, FSqrt, BitAnd, Sha256,
    ];
    for op in dropped {
        let class = helpers::primop_effect_class(&op);
        assert_eq!(class, helpers::PrimOpEffectClass::CanFail, "{op:?}");
    }
}

#[test]
fn constant_fold_reduces_literal_arithmetic_and_branch() {
    let expr = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::PrimOp {
            op: CorePrimOp::ICmpEq,
            args: vec![
                CoreExpr::PrimOp {
                    op: CorePrimOp::IAdd,
                    args: vec![
                        CoreExpr::Lit(CoreLit::Int(2), s()),
                        CoreExpr::Lit(CoreLit::Int(3), s()),
                    ],
                    span: s(),
                },
                CoreExpr::Lit(CoreLit::Int(5), s()),
            ],
            span: s(),
        }),
        alts: vec![
            CoreAlt {
                pat: CorePat::Lit(CoreLit::Bool(true)),
                guard: None,
                rhs: CoreExpr::Lit(CoreLit::Int(1), s()),
                span: s(),
            },
            CoreAlt {
                pat: CorePat::Wildcard,
                guard: None,
                rhs: CoreExpr::Lit(CoreLit::Int(0), s()),
                span: s(),
            },
        ],
        join_ty: None,
        span: s(),
    };

    let result = constant_fold(expr);
    assert!(matches!(result, CoreExpr::Lit(CoreLit::Int(1), _)));
}

/// Flux has no partial application, so `f(1)` in `f(1)(2)` is a whole call:
/// its result is the function that takes `2`.
#[test]
fn call_and_case_canonicalize_keeps_a_call_of_a_calls_result_ki183() {
    let mut interner = Interner::new();
    let f = binder(0, interner.intern("f"));
    let expr = CoreExpr::App {
        func: Box::new(CoreExpr::App {
            func: Box::new(var_ref(f)),
            args: vec![CoreExpr::Lit(CoreLit::Int(1), s())],
            span: s(),
        }),
        args: vec![CoreExpr::Lit(CoreLit::Int(2), s())],
        span: s(),
    };

    let result = call_and_case_canonicalize(expr);
    let CoreExpr::App { func, args, .. } = result else {
        panic!("expected the outer call, got {result:?}");
    };
    assert_eq!(args.len(), 1);
    assert!(matches!(*func, CoreExpr::App { ref args, .. } if args.len() == 1), "{func:?}");
}

#[test]
fn specialize_known_shapes_inlines_single_use_wrapper_callee() {
    let mut interner = Interner::new();
    let wrap = binder(0, interner.intern("wrap"));
    let x = binder(1, interner.intern("x"));
    let expr = CoreExpr::Let {
        var: wrap,
        rhs: Box::new(CoreExpr::Lam {
            params: vec![x],
            param_types: vec![None],
            result_ty: None,
            body: Box::new(CoreExpr::PrimOp {
                op: CorePrimOp::IAdd,
                args: vec![var_ref(x), CoreExpr::Lit(CoreLit::Int(1), s())],
                span: s(),
            }),
            span: s(),
        }),
        body: Box::new(CoreExpr::App {
            func: Box::new(var_ref(wrap)),
            args: vec![CoreExpr::Lit(CoreLit::Int(41), s())],
            span: s(),
        }),
        span: s(),
    };

    let result = specialize_known_shapes(expr);
    match result {
        CoreExpr::App { func, .. } => assert!(matches!(*func, CoreExpr::Lam { .. })),
        other => panic!("expected specialized direct App, got {other:?}"),
    }
}

#[test]
fn disciplined_inline_skips_recursive_binding() {
    let mut interner = Interner::new();
    let f = binder(0, interner.intern("f"));
    let expr = CoreExpr::LetRec {
        var: f,
        rhs: Box::new(CoreExpr::Lam {
            params: vec![],
            param_types: vec![],
            result_ty: None,
            body: Box::new(var_ref(f)),
            span: s(),
        }),
        body: Box::new(var_ref(f)),
        span: s(),
    };

    let result = disciplined_inline(expr);
    assert!(matches!(result, CoreExpr::LetRec { .. }));
}

// ── Debug builds keep source binders (0188 S9c) ───────────────────────────

fn at(line: usize, from: usize, to: usize) -> Span {
    use crate::diagnostics::position::Position;
    Span::new(Position::new(line, from), Position::new(line, to))
}

fn int(n: i64) -> CoreExpr {
    CoreExpr::Lit(CoreLit::Int(n), s())
}

fn add_one(x: CoreBinder) -> CoreExpr {
    CoreExpr::PrimOp { op: CorePrimOp::IAdd, args: vec![var_ref(x), int(1)], span: s() }
}

/// Runs `pass` on `expr` keeping `kept`, as a debug build does.
fn keeping(
    kept: &[CoreBinder],
    pass: fn(CoreExpr) -> CoreExpr,
    expr: CoreExpr,
) -> (CoreExpr, Vec<crate::core::InlineSite>) {
    let ids = kept.iter().map(|binder| binder.id).collect();
    keep::keeping(ids, || pass(expr))
}

#[test]
fn beta_keeps_a_lambda_with_a_kept_parameter_as_a_call() {
    let mut interner = Interner::new();
    let x = binder(0, interner.intern("x"));
    let applied = || CoreExpr::App {
        func: Box::new(CoreExpr::Lam {
            params: vec![x],
            param_types: vec![None],
            result_ty: None,
            body: Box::new(add_one(x)),
            span: at(2, 13, 40),
        }),
        args: vec![int(20)],
        span: at(2, 13, 44),
    };
    let (kept, sites) = keeping(&[x], beta_reduce, applied());
    assert!(matches!(kept, CoreExpr::App { .. }), "{kept:?}");
    assert!(sites.is_empty());
    // A plain build inlines it, and keeps no record.
    let plain = beta_reduce(applied());
    assert!(matches!(plain, CoreExpr::PrimOp { .. }), "{plain:?}");
}

#[test]
fn beta_records_a_lambda_it_inlines_in_a_debug_build() {
    let lambda = at(4, 13, 40);
    let call = at(4, 13, 43);
    let applied = CoreExpr::App {
        func: Box::new(CoreExpr::Lam {
            params: Vec::new(),
            param_types: Vec::new(),
            result_ty: None,
            body: Box::new(int(41)),
            span: lambda,
        }),
        args: Vec::new(),
        span: call,
    };
    let (inlined, sites) = keeping(&[], beta_reduce, applied);
    assert!(matches!(inlined, CoreExpr::Lit(CoreLit::Int(41), _)), "{inlined:?}");
    assert_eq!(sites, vec![crate::core::InlineSite { lambda, call }]);
}

#[test]
fn a_known_constructor_binds_a_kept_pattern_variable() {
    let mut interner = Interner::new();
    let x = binder(0, interner.intern("x"));
    let expr = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Con { tag: CoreTag::Some, fields: vec![int(42)], span: s() }),
        alts: vec![CoreAlt {
            pat: CorePat::Con { tag: CoreTag::Some, fields: vec![CorePat::Var(x)] },
            guard: None,
            rhs: var_ref(x),
            span: at(3, 8, 20),
        }],
        join_ty: None,
        span: s(),
    };
    let (kept, _) = keeping(&[x], case_of_known_constructor, expr);
    assert!(matches!(&kept, CoreExpr::Let { var, .. } if var.id == x.id), "{kept:?}");
}

#[test]
fn the_inliners_keep_a_kept_let_even_when_dead() {
    let mut interner = Interner::new();
    let y = binder(0, interner.intern("y"));
    let t = binder(1, interner.intern("__t"));
    // let y = 1 + 1 in (let __t = 2 in __t), y dead.
    let expr = || CoreExpr::Let {
        var: y,
        rhs: Box::new(CoreExpr::PrimOp {
            op: CorePrimOp::IAdd,
            args: vec![int(1), int(1)],
            span: s(),
        }),
        body: Box::new(CoreExpr::Let {
            var: t,
            rhs: Box::new(int(2)),
            body: Box::new(var_ref(t)),
            span: s(),
        }),
        span: at(2, 4, 13),
    };
    for pass in [inline_lets, disciplined_inline, elim_dead_let] {
        let (kept, _) = keeping(&[y], pass, expr());
        assert!(matches!(&kept, CoreExpr::Let { var, .. } if var.id == y.id), "{kept:?}");
    }
    // `__t` is the compiler's: it goes.
    let (kept, _) = keeping(&[y], inline_lets, expr());
    let CoreExpr::Let { body, .. } = &kept else { unreachable!() };
    assert!(matches!(**body, CoreExpr::Lit(CoreLit::Int(2), _)), "{body:?}");
    // A plain build drops `y` too.
    let plain = inline_lets(expr());
    assert!(matches!(plain, CoreExpr::Lit(CoreLit::Int(2), _)), "{plain:?}");
}

#[test]
fn the_program_s_own_binders_are_kept_not_the_compiler_s() {
    let mut interner = Interner::new();
    let y = binder(0, interner.intern("y"));
    let t = binder(1, interner.intern("__t"));
    let z = binder(2, interner.intern("z"));
    let main = interner.intern("main");
    // `y` at a place; `__t` named by the compiler; `z` made up, at no place.
    let body = CoreExpr::Let {
        var: y,
        rhs: Box::new(int(1)),
        body: Box::new(CoreExpr::Let {
            var: t,
            rhs: Box::new(int(2)),
            body: Box::new(CoreExpr::Let {
                var: z,
                rhs: Box::new(int(3)),
                body: Box::new(var_ref(z)),
                span: s(),
            }),
            span: at(3, 4, 10),
        }),
        span: at(2, 4, 13),
    };
    let program =
        CoreProgram::new(vec![CoreDef::new(binder(9, main), body, false, s())], Vec::new());
    let kept = keep::source_binders(&program, &interner);
    assert_eq!(kept, [y.id].into_iter().collect());
}

// ── Optimization bisection (0190 §13) ─────────────────────────────────────

/// Whether `pass` leaves `expr` exactly as it was with every rewrite skipped,
/// and changes it with every rewrite allowed.
fn bisect_gates(pass: fn(CoreExpr) -> CoreExpr, expr: &CoreExpr) {
    use crate::shared::opt_bisect::with_test_limit;
    let before = format!("{expr:?}");
    let skipped = with_test_limit(0, || pass(expr.clone()));
    assert_eq!(format!("{skipped:?}"), before, "limit 0 rewrote it");
    let allowed = with_test_limit(-1, || pass(expr.clone()));
    assert_ne!(format!("{allowed:?}"), before, "limit -1 left it alone");
}

fn let_one_in(var: CoreBinder, body: CoreExpr) -> CoreExpr {
    CoreExpr::Let { var, rhs: Box::new(int(1)), body: Box::new(body), span: s() }
}

#[test]
fn bisect_gates_beta() {
    let mut interner = Interner::new();
    let x = binder(0, interner.intern("x"));
    let applied = CoreExpr::App {
        func: Box::new(CoreExpr::Lam {
            params: vec![x],
            param_types: vec![None],
            result_ty: None,
            body: Box::new(add_one(x)),
            span: s(),
        }),
        args: vec![int(20)],
        span: s(),
    };
    bisect_gates(beta_reduce, &applied);
}

#[test]
fn bisect_gates_case_of_known_constructor_and_constant_fold() {
    let known = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Lit(CoreLit::Bool(true), s())),
        alts: vec![
            CoreAlt { pat: CorePat::Lit(CoreLit::Bool(true)), guard: None, rhs: int(1), span: s() },
            CoreAlt { pat: CorePat::Wildcard, guard: None, rhs: int(0), span: s() },
        ],
        join_ty: None,
        span: s(),
    };
    bisect_gates(case_of_known_constructor, &known);
    bisect_gates(constant_fold, &known);
    let sum = CoreExpr::PrimOp { op: CorePrimOp::IAdd, args: vec![int(1), int(2)], span: s() };
    bisect_gates(constant_fold, &sum);
}

#[test]
fn bisect_gates_algebraic_simplify() {
    let mut interner = Interner::new();
    let y = binder(0, interner.intern("y"));
    let plus_zero =
        CoreExpr::PrimOp { op: CorePrimOp::IAdd, args: vec![var_ref(y), int(0)], span: s() };
    bisect_gates(algebraic_simplify, &plus_zero);
}

#[test]
fn bisect_gates_the_let_inliners() {
    let mut interner = Interner::new();
    let x = binder(0, interner.intern("x"));
    let used_once = let_one_in(x, add_one(x));
    bisect_gates(inline_lets, &used_once);
    bisect_gates(disciplined_inline, &used_once);
    let unused = let_one_in(x, int(2));
    bisect_gates(inline_lets, &unused);
    bisect_gates(disciplined_inline, &unused);
    bisect_gates(elim_dead_let, &unused);
}

/// `--verify-each` lints a definition after each Core pass, naming the pass
/// and the definition (0190 §14). Without it only Aether's contract runs.
#[test]
fn verify_each_names_the_core_pass_after_which_lint_fails() {
    let mut interner = Interner::new();
    let f = interner.intern("f");
    let ghost = interner.intern("ghost");
    let f_binder = binder(1, f);
    let def = CoreDef {
        name: f,
        binder: f_binder,
        expr: CoreExpr::Lit(CoreLit::Unit, s()),
        is_dict_def: false,
        borrow_signature: None,
        result_ty: None,
        is_anonymous: false,
        is_recursive: false,
        fip: None,
        span: s(),
    };
    // A variable bound nowhere, as a pass that lost a binding would leave.
    let broken = var_ref(binder(99, ghost));
    let program = CoreProgram::new(vec![def], Vec::new());
    let scope = PassScope::of(&program);
    let check = |scope| {
        check_pass(&program, 0, &broken, "inline_lets", scope, Some(&interner)).map_err(Box::new)
    };

    let error = check(Some(&scope)).unwrap_err();
    assert_eq!(error.code(), Some("E998"));
    let message = error.message().unwrap_or_default();
    assert!(message.contains("after `inline_lets` in `f`"), "{message}");
    assert!(check(None).is_ok());

    let empty = CoreProgram::new(Vec::new(), Vec::new());
    crate::shared::verify_each::with_disabled(|| assert!(lint_scope(&empty).is_none()));
    crate::shared::verify_each::with_enabled(|| assert!(lint_scope(&empty).is_some()));
}

/// A call to a function beta knows nothing about, so it may have an effect.
fn unknown_call(f: CoreBinder, arg: i64) -> CoreExpr {
    CoreExpr::App { func: Box::new(var_ref(f)), args: vec![int(arg)], span: s() }
}

fn apply_lambda(params: Vec<CoreBinder>, body: CoreExpr, args: Vec<CoreExpr>) -> CoreExpr {
    let param_types = vec![None; params.len()];
    CoreExpr::App {
        func: Box::new(CoreExpr::Lam {
            params,
            param_types,
            result_ty: None,
            body: Box::new(body),
            span: s(),
        }),
        args,
        span: s(),
    }
}

/// The binders of the `let`s around `expr`, outermost first, and what is
/// inside them.
fn peel_lets(mut expr: CoreExpr) -> (Vec<CoreBinderId>, CoreExpr) {
    let mut binders = Vec::new();
    while let CoreExpr::Let { var, body, .. } = expr {
        binders.push(var.id);
        expr = *body;
    }
    (binders, expr)
}

#[test]
fn beta_binds_an_argument_that_may_have_an_effect_ki285() {
    let mut interner = Interner::new();
    let f = binder(0, interner.intern("f"));
    let x = binder(1, interner.intern("x"));
    let y = binder(2, interner.intern("y"));
    let subtract =
        || CoreExpr::PrimOp { op: CorePrimOp::ISub, args: vec![var_ref(y), var_ref(x)], span: s() };

    // Both run once, in the arguments' order, though the body reads y first.
    let both = apply_lambda(vec![x, y], subtract(), vec![unknown_call(f, 1), unknown_call(f, 2)]);
    let (binders, body) = peel_lets(beta_reduce(both));
    assert_eq!(binders, vec![x.id, y.id]);
    assert!(matches!(body, CoreExpr::PrimOp { op: CorePrimOp::ISub, .. }), "{body:?}");

    // One nothing reads still runs.
    let unread = apply_lambda(vec![x], int(7), vec![unknown_call(f, 1)]);
    let (binders, body) = peel_lets(beta_reduce(unread));
    assert_eq!(binders, vec![x.id]);
    assert!(matches!(body, CoreExpr::Lit(CoreLit::Int(7), _)), "{body:?}");

    // With an argument short, the one given runs now, not at each later call.
    let partial = apply_lambda(vec![x, y], subtract(), vec![unknown_call(f, 1)]);
    let (binders, body) = peel_lets(beta_reduce(partial));
    assert_eq!(binders, vec![x.id]);
    assert!(matches!(body, CoreExpr::Lam { ref params, .. } if params == &vec![y]), "{body:?}");
}

#[test]
fn beta_substitutes_a_pure_argument() {
    let mut interner = Interner::new();
    let x = binder(0, interner.intern("x"));
    let reduced = beta_reduce(apply_lambda(vec![x], add_one(x), vec![int(20)]));
    let (binders, body) = peel_lets(reduced);
    assert!(binders.is_empty());
    let CoreExpr::PrimOp { args, .. } = &body else { panic!("{body:?}") };
    assert!(matches!(args[0], CoreExpr::Lit(CoreLit::Int(20), _)), "{body:?}");
}
