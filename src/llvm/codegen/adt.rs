use crate::llvm::{
    CallConv, GlobalId, LabelId, Linkage, LlvmBlock, LlvmFunction, LlvmFunctionSig, LlvmInstr,
    LlvmLocal, LlvmModule, LlvmOperand, LlvmTerminator, LlvmType, LlvmTypeDef,
};

use super::{
    closure::{const_i32_operand, flux_closure_symbol, local as local_operand},
    prelude::{has_function, helper_attrs},
};

pub const FLUX_ADT_TYPE_NAME: &str = "FluxAdt";
pub const FLUX_TUPLE_TYPE_NAME: &str = "FluxTuple";
// FluxAdt = {i32 tag, i32 field_count, [0 x i64]} → 8 bytes before payload (no padding needed).
// FluxTuple = {i32 arity, [0 x i64]} → 4 bytes data, but LLVM pads to 8 for i64 alignment.

// C runtime obj_tag values (must match flux_rt.h)
pub const FLUX_OBJ_ADT: i32 = 0xF2;
pub const FLUX_OBJ_TUPLE: i32 = 0xF3;

pub const FLUX_TUPLE_ARITY_FIELD: i32 = 4;

pub fn flux_adt_symbol(name: &str) -> GlobalId {
    GlobalId(name.to_string())
}

/// Emit ADT/tuple type definitions and helper functions into the module.
pub fn emit_adt_support(module: &mut LlvmModule) {
    emit_adt_type(module);
    emit_tuple_type(module);
    emit_tuple_len(module);
}

pub fn tuple_type() -> LlvmType {
    LlvmType::Named(FLUX_TUPLE_TYPE_NAME.into())
}

fn emit_adt_type(module: &mut LlvmModule) {
    if module.type_defs.iter().any(|def| def.name == FLUX_ADT_TYPE_NAME) {
        return;
    }
    module.type_defs.push(LlvmTypeDef {
        name: FLUX_ADT_TYPE_NAME.into(),
        ty: LlvmType::Struct {
            packed: false,
            fields: vec![
                LlvmType::i32(),
                LlvmType::i32(),
                LlvmType::Array { len: 0, element: Box::new(LlvmType::i64()) },
            ],
        },
    });
}

fn emit_tuple_type(module: &mut LlvmModule) {
    if module.type_defs.iter().any(|def| def.name == FLUX_TUPLE_TYPE_NAME) {
        return;
    }
    module.type_defs.push(LlvmTypeDef {
        name: FLUX_TUPLE_TYPE_NAME.into(),
        ty: LlvmType::Struct {
            packed: false,
            fields: vec![
                LlvmType::i8(),  // obj_tag (FLUX_OBJ_TUPLE = 0xF3)
                LlvmType::i8(),  // _pad[0]
                LlvmType::i8(),  // _pad[1]
                LlvmType::i8(),  // _pad[2]
                LlvmType::i32(), // arity
                LlvmType::Array { len: 0, element: Box::new(LlvmType::i64()) },
            ],
        },
    });
}

fn emit_tuple_len(module: &mut LlvmModule) {
    let name = "flux_tuple_len";
    if has_function(module, name) {
        return;
    }
    module.functions.push(LlvmFunction {
        linkage: Linkage::Internal,
        name: flux_adt_symbol(name),
        sig: LlvmFunctionSig {
            ret: LlvmType::i32(),
            params: vec![LlvmType::i64()],
            varargs: false,
            call_conv: CallConv::Fastcc,
        },
        params: vec![LlvmLocal("value".into())],
        attrs: helper_attrs(),
        blocks: vec![LlvmBlock {
            label: LabelId("entry".into()),
            instrs: vec![
                untag_boxed_ptr_call("ptr", local_operand("value")),
                gep_struct_field(
                    "arity.ptr",
                    tuple_type(),
                    local_operand("ptr"),
                    FLUX_TUPLE_ARITY_FIELD,
                ),
                LlvmInstr::Load {
                    dst: LlvmLocal("arity".into()),
                    ty: LlvmType::i32(),
                    ptr: local_operand("arity.ptr"),
                    align: Some(4),
                },
            ],
            term: LlvmTerminator::Ret { ty: LlvmType::i32(), value: local_operand("arity") },
        }],
    });
}

fn gep_struct_field(dst: &str, ty: LlvmType, base: LlvmOperand, field: i32) -> LlvmInstr {
    LlvmInstr::GetElementPtr {
        dst: LlvmLocal(dst.into()),
        inbounds: true,
        element_ty: ty,
        base,
        indices: vec![
            (LlvmType::i32(), const_i32_operand(0)),
            (LlvmType::i32(), const_i32_operand(field)),
        ],
    }
}

fn untag_boxed_ptr_call(dst: &str, value: LlvmOperand) -> LlvmInstr {
    LlvmInstr::Call {
        dst: Some(LlvmLocal(dst.into())),
        tail: false,
        call_conv: Some(CallConv::Fastcc),
        ret_ty: LlvmType::ptr(),
        callee: LlvmOperand::Global(flux_closure_symbol("flux_untag_boxed_ptr")),
        args: vec![(LlvmType::i64(), value)],
        attrs: vec![],
    }
}
