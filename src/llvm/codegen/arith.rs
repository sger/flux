use crate::llvm::{
    CallConv, GlobalId, LabelId, Linkage, LlvmBlock, LlvmCmpOp, LlvmConst, LlvmDecl, LlvmFunction,
    LlvmFunctionSig, LlvmInstr, LlvmLocal, LlvmModule, LlvmOperand, LlvmTerminator, LlvmType,
    LlvmValueKind,
};

use super::prelude::{
    FluxPtrTagLayout, emit_prelude, flux_prelude_symbol, has_function, helper_attrs,
    linkage_internal, unary_i64_sig,
};

pub fn flux_arith_symbol(name: &str) -> GlobalId {
    flux_prelude_symbol(name)
}

pub fn emit_arith(module: &mut LlvmModule) {
    emit_prelude(module);
    emit_int_div_at(module, "flux_idiv_at", LlvmValueKind::SDiv);
    emit_int_div_at(module, "flux_imod_at", LlvmValueKind::SRem);
    emit_fadd(module);
    emit_fsub(module);
    emit_fmul(module);
    emit_fdiv(module);
    emit_not(module);
    emit_and(module);
    emit_or(module);
}

/// The C runtime's panic for a zero divisor, with the source position in
/// its message. It never returns, but it unwinds to an enclosing `try`, so
/// it is not `nounwind`.
const DIVISION_BY_ZERO_PANIC: &str = "flux_panic_division_by_zero_at";

/// Emit `name(a, b, line, column)`, division (`SDiv`) or remainder (`SRem`)
/// of two raw Ints, inlined into each caller so the common path makes no
/// call. A zero divisor panics out of line with the position. A divisor of
/// -1 is replaced by 1, because `sdiv` and `srem` of the minimum by -1 are
/// undefined in LLVM: the remainder by 1 is the 0 that Int's wrapping gives,
/// and the quotient is `0 - a`, which wraps the minimum to itself (KI-040).
fn emit_int_div_at(module: &mut LlvmModule, name: &str, op: LlvmValueKind) {
    if has_function(module, name) {
        return;
    }
    if !module.declarations.iter().any(|d| d.name.0 == DIVISION_BY_ZERO_PANIC) {
        module.declarations.push(LlvmDecl {
            linkage: Linkage::External,
            name: GlobalId(DIVISION_BY_ZERO_PANIC.into()),
            sig: LlvmFunctionSig {
                ret: LlvmType::Void,
                params: vec![LlvmType::i64(), LlvmType::i64()],
                varargs: false,
                call_conv: CallConv::Ccc,
            },
            attrs: vec!["noreturn".into(), "cold".into()],
        });
    }
    let i64_const = |value: i128| LlvmOperand::Const(LlvmConst::Int { bits: 64, value });
    let is_div = matches!(op, LlvmValueKind::SDiv);
    let mut safe = vec![
        LlvmInstr::Icmp {
            dst: LlvmLocal("is_minus_one".into()),
            op: LlvmCmpOp::Eq,
            ty: LlvmType::i64(),
            lhs: local("b"),
            rhs: i64_const(-1),
        },
        LlvmInstr::Select {
            dst: LlvmLocal("divisor".into()),
            cond_ty: LlvmType::i1(),
            cond: local("is_minus_one"),
            value_ty: LlvmType::i64(),
            then_value: i64_const(1),
            else_value: local("b"),
        },
        LlvmInstr::Binary {
            dst: LlvmLocal(if is_div { "quotient" } else { "result" }.into()),
            op,
            ty: LlvmType::i64(),
            lhs: local("a"),
            rhs: local("divisor"),
        },
    ];
    if is_div {
        safe.push(LlvmInstr::Binary {
            dst: LlvmLocal("negated".into()),
            op: LlvmValueKind::Sub,
            ty: LlvmType::i64(),
            lhs: i64_const(0),
            rhs: local("a"),
        });
        safe.push(LlvmInstr::Select {
            dst: LlvmLocal("result".into()),
            cond_ty: LlvmType::i1(),
            cond: local("is_minus_one"),
            value_ty: LlvmType::i64(),
            then_value: local("negated"),
            else_value: local("quotient"),
        });
    }
    module.functions.push(LlvmFunction {
        linkage: linkage_internal(),
        name: flux_arith_symbol(name),
        sig: LlvmFunctionSig {
            ret: LlvmType::i64(),
            params: vec![LlvmType::i64(); 4],
            varargs: false,
            call_conv: CallConv::Fastcc,
        },
        params: ["a", "b", "line", "column"].map(|p| LlvmLocal(p.into())).to_vec(),
        attrs: helper_attrs(),
        blocks: vec![
            LlvmBlock {
                label: LabelId("entry".into()),
                instrs: vec![LlvmInstr::Icmp {
                    dst: LlvmLocal("is_zero".into()),
                    op: LlvmCmpOp::Eq,
                    ty: LlvmType::i64(),
                    lhs: local("b"),
                    rhs: i64_const(0),
                }],
                term: LlvmTerminator::CondBr {
                    cond_ty: LlvmType::i1(),
                    cond: local("is_zero"),
                    then_label: LabelId("zero".into()),
                    else_label: LabelId("safe".into()),
                },
            },
            LlvmBlock {
                label: LabelId("zero".into()),
                instrs: vec![LlvmInstr::Call {
                    dst: None,
                    tail: false,
                    call_conv: Some(CallConv::Ccc),
                    ret_ty: LlvmType::Void,
                    callee: LlvmOperand::Global(GlobalId(DIVISION_BY_ZERO_PANIC.into())),
                    args: vec![
                        (LlvmType::i64(), local("line")),
                        (LlvmType::i64(), local("column")),
                    ],
                    attrs: vec![],
                }],
                term: LlvmTerminator::Unreachable,
            },
            LlvmBlock {
                label: LabelId("safe".into()),
                instrs: safe,
                term: LlvmTerminator::Ret { ty: LlvmType::i64(), value: local("result") },
            },
        ],
    });
}

fn emit_fadd(module: &mut LlvmModule) {
    emit_float_binary_helper(module, "flux_fadd", LlvmValueKind::FAdd);
}

fn emit_fsub(module: &mut LlvmModule) {
    emit_float_binary_helper(module, "flux_fsub", LlvmValueKind::FSub);
}

fn emit_fmul(module: &mut LlvmModule) {
    emit_float_binary_helper(module, "flux_fmul", LlvmValueKind::FMul);
}

fn emit_fdiv(module: &mut LlvmModule) {
    emit_float_binary_helper(module, "flux_fdiv", LlvmValueKind::FDiv);
}

fn emit_float_binary_helper(module: &mut LlvmModule, name: &str, op: LlvmValueKind) {
    if has_function(module, name) {
        return;
    }
    // Floats are heap-boxed: unbox → compute → box.
    emit_float_box_decls(module);
    module.functions.push(LlvmFunction {
        linkage: linkage_internal(),
        name: flux_arith_symbol(name),
        sig: binary_i64_sig(),
        params: vec![LlvmLocal("a".into()), LlvmLocal("b".into())],
        attrs: helper_attrs(),
        blocks: vec![LlvmBlock {
            label: LabelId("entry".into()),
            instrs: vec![
                // Unbox both operands
                LlvmInstr::Call {
                    dst: Some(LlvmLocal("a_f".into())),
                    tail: false,
                    call_conv: Some(CallConv::Ccc),
                    ret_ty: LlvmType::Double,
                    callee: LlvmOperand::Global(GlobalId("flux_unbox_float_rt".into())),
                    args: vec![(LlvmType::i64(), local("a"))],
                    attrs: vec![],
                },
                LlvmInstr::Call {
                    dst: Some(LlvmLocal("b_f".into())),
                    tail: false,
                    call_conv: Some(CallConv::Ccc),
                    ret_ty: LlvmType::Double,
                    callee: LlvmOperand::Global(GlobalId("flux_unbox_float_rt".into())),
                    args: vec![(LlvmType::i64(), local("b"))],
                    attrs: vec![],
                },
                LlvmInstr::Binary {
                    dst: LlvmLocal("result_f".into()),
                    op,
                    ty: LlvmType::Double,
                    lhs: local("a_f"),
                    rhs: local("b_f"),
                },
                // Box the result
                LlvmInstr::Call {
                    dst: Some(LlvmLocal("result".into())),
                    tail: false,
                    call_conv: Some(CallConv::Ccc),
                    ret_ty: LlvmType::i64(),
                    callee: LlvmOperand::Global(GlobalId("flux_box_float_rt".into())),
                    args: vec![(LlvmType::Double, local("result_f"))],
                    attrs: vec![],
                },
            ],
            term: LlvmTerminator::Ret { ty: LlvmType::i64(), value: local("result") },
        }],
    });
}

pub fn emit_not(module: &mut LlvmModule) {
    // Flux truthiness: false, None, EmptyList, and Uninit are falsy.
    // Everything else is truthy. Not(x) returns true if x is falsy.
    let name = "flux_not";
    if has_function(module, name) {
        return;
    }
    let true_bits = tagged_bool_bits(true);
    let false_bits = tagged_bool_bits(false);
    let none_bits = FluxPtrTagLayout::FLUX_NONE;
    let empty_list_bits = FluxPtrTagLayout::FLUX_EMPTY_LIST;
    let uninit_bits = FluxPtrTagLayout::FLUX_UNINIT;

    module.functions.push(LlvmFunction {
        linkage: linkage_internal(),
        name: flux_arith_symbol(name),
        sig: unary_i64_sig(),
        params: vec![LlvmLocal("a".into())],
        attrs: helper_attrs(),
        blocks: vec![LlvmBlock {
            label: LabelId("entry".into()),
            instrs: vec![
                // Check if value is one of the falsy values
                LlvmInstr::Icmp {
                    dst: LlvmLocal("is_false".into()),
                    op: LlvmCmpOp::Eq,
                    ty: LlvmType::i64(),
                    lhs: local("a"),
                    rhs: LlvmOperand::Const(LlvmConst::Int { bits: 64, value: false_bits.into() }),
                },
                LlvmInstr::Icmp {
                    dst: LlvmLocal("is_none".into()),
                    op: LlvmCmpOp::Eq,
                    ty: LlvmType::i64(),
                    lhs: local("a"),
                    rhs: LlvmOperand::Const(LlvmConst::Int { bits: 64, value: none_bits.into() }),
                },
                LlvmInstr::Icmp {
                    dst: LlvmLocal("is_empty".into()),
                    op: LlvmCmpOp::Eq,
                    ty: LlvmType::i64(),
                    lhs: local("a"),
                    rhs: LlvmOperand::Const(LlvmConst::Int {
                        bits: 64,
                        value: empty_list_bits.into(),
                    }),
                },
                LlvmInstr::Icmp {
                    dst: LlvmLocal("is_uninit".into()),
                    op: LlvmCmpOp::Eq,
                    ty: LlvmType::i64(),
                    lhs: local("a"),
                    rhs: LlvmOperand::Const(LlvmConst::Int { bits: 64, value: uninit_bits.into() }),
                },
                // falsy = is_false || is_none || is_empty || is_uninit
                LlvmInstr::Binary {
                    dst: LlvmLocal("f1".into()),
                    op: LlvmValueKind::Or,
                    ty: LlvmType::i1(),
                    lhs: local("is_false"),
                    rhs: local("is_none"),
                },
                LlvmInstr::Binary {
                    dst: LlvmLocal("f2".into()),
                    op: LlvmValueKind::Or,
                    ty: LlvmType::i1(),
                    lhs: local("is_empty"),
                    rhs: local("is_uninit"),
                },
                LlvmInstr::Binary {
                    dst: LlvmLocal("is_falsy".into()),
                    op: LlvmValueKind::Or,
                    ty: LlvmType::i1(),
                    lhs: local("f1"),
                    rhs: local("f2"),
                },
                // Not(falsy_value) = true, Not(truthy_value) = false
                LlvmInstr::Select {
                    dst: LlvmLocal("result".into()),
                    cond_ty: LlvmType::i1(),
                    cond: local("is_falsy"),
                    value_ty: LlvmType::i64(),
                    then_value: LlvmOperand::Const(LlvmConst::Int {
                        bits: 64,
                        value: true_bits.into(),
                    }),
                    else_value: LlvmOperand::Const(LlvmConst::Int {
                        bits: 64,
                        value: false_bits.into(),
                    }),
                },
            ],
            term: LlvmTerminator::Ret { ty: LlvmType::i64(), value: local("result") },
        }],
    });
}

pub fn emit_and(module: &mut LlvmModule) {
    emit_bool_binary_helper(module, "flux_and", true);
}

pub fn emit_or(module: &mut LlvmModule) {
    emit_bool_binary_helper(module, "flux_or", false);
}

fn emit_bool_binary_helper(module: &mut LlvmModule, name: &str, is_and: bool) {
    if has_function(module, name) {
        return;
    }
    let true_bits = tagged_bool_bits(true);
    let false_bits = tagged_bool_bits(false);
    let true_const = LlvmOperand::Const(LlvmConst::Int { bits: 64, value: true_bits.into() });
    let false_const = LlvmOperand::Const(LlvmConst::Int { bits: 64, value: false_bits.into() });
    // and: both must be true  => a == true_bits && b == true_bits
    // or:  either can be true => a == true_bits || b == true_bits
    let (combine_op, identity) = if is_and {
        (LlvmValueKind::And, true_const.clone())
    } else {
        (LlvmValueKind::Or, false_const.clone())
    };
    let _ = identity; // suppress unused warning
    module.functions.push(LlvmFunction {
        linkage: linkage_internal(),
        name: flux_arith_symbol(name),
        sig: binary_i64_sig(),
        params: vec![LlvmLocal("a".into()), LlvmLocal("b".into())],
        attrs: helper_attrs(),
        blocks: vec![LlvmBlock {
            label: LabelId("entry".into()),
            instrs: vec![
                LlvmInstr::Icmp {
                    dst: LlvmLocal("a_is_true".into()),
                    op: LlvmCmpOp::Eq,
                    ty: LlvmType::i64(),
                    lhs: local("a"),
                    rhs: true_const.clone(),
                },
                LlvmInstr::Icmp {
                    dst: LlvmLocal("b_is_true".into()),
                    op: LlvmCmpOp::Eq,
                    ty: LlvmType::i64(),
                    lhs: local("b"),
                    rhs: true_const,
                },
                LlvmInstr::Binary {
                    dst: LlvmLocal("combined".into()),
                    op: combine_op,
                    ty: LlvmType::i1(),
                    lhs: local("a_is_true"),
                    rhs: local("b_is_true"),
                },
                LlvmInstr::Select {
                    dst: LlvmLocal("result".into()),
                    cond_ty: LlvmType::i1(),
                    cond: local("combined"),
                    value_ty: LlvmType::i64(),
                    then_value: LlvmOperand::Const(LlvmConst::Int {
                        bits: 64,
                        value: true_bits.into(),
                    }),
                    else_value: LlvmOperand::Const(LlvmConst::Int {
                        bits: 64,
                        value: false_bits.into(),
                    }),
                },
            ],
            term: LlvmTerminator::Ret { ty: LlvmType::i64(), value: local("result") },
        }],
    });
}

/// Ensure `flux_box_float_rt(double) -> i64` and `flux_unbox_float_rt(i64) -> double`
/// are declared as external C functions.
fn emit_float_box_decls(module: &mut LlvmModule) {
    let box_name = "flux_box_float_rt";
    if !module.declarations.iter().any(|d| d.name.0 == box_name) && !has_function(module, box_name)
    {
        module.declarations.push(LlvmDecl {
            linkage: Linkage::External,
            name: GlobalId(box_name.into()),
            sig: LlvmFunctionSig {
                ret: LlvmType::i64(),
                params: vec![LlvmType::Double],
                varargs: false,
                call_conv: CallConv::Ccc,
            },
            attrs: vec!["nounwind".into()],
        });
    }
    let unbox_name = "flux_unbox_float_rt";
    if !module.declarations.iter().any(|d| d.name.0 == unbox_name)
        && !has_function(module, unbox_name)
    {
        module.declarations.push(LlvmDecl {
            linkage: Linkage::External,
            name: GlobalId(unbox_name.into()),
            sig: LlvmFunctionSig {
                ret: LlvmType::Double,
                params: vec![LlvmType::i64()],
                varargs: false,
                call_conv: CallConv::Ccc,
            },
            attrs: vec!["nounwind".into()],
        });
    }
}

fn binary_i64_sig() -> LlvmFunctionSig {
    LlvmFunctionSig {
        ret: LlvmType::i64(),
        params: vec![LlvmType::i64(), LlvmType::i64()],
        varargs: false,
        call_conv: CallConv::Fastcc,
    }
}

fn local(name: &str) -> LlvmOperand {
    LlvmOperand::Local(LlvmLocal(name.into()))
}

fn tagged_bool_bits(value: bool) -> i64 {
    if value { FluxPtrTagLayout::FLUX_TRUE } else { FluxPtrTagLayout::FLUX_FALSE }
}

#[cfg(test)]
mod tests {
    use crate::llvm::{LlvmModule, render_module};

    use super::*;

    #[test]
    fn emits_float_add_via_heap_boxed_roundtrip() {
        let mut module = LlvmModule::new();
        emit_arith(&mut module);
        let rendered = render_module(&module);
        assert!(
            rendered.contains("define internal fastcc i64 @flux_fadd(i64 %a, i64 %b) alwaysinline")
        );
        // Floats are heap-boxed: unbox → fadd → box
        assert!(rendered.contains("@flux_unbox_float_rt(i64 %a)"));
        assert!(rendered.contains("%result_f = fadd double %a_f, %b_f"));
        assert!(rendered.contains("@flux_box_float_rt(double %result_f)"));
    }
}
