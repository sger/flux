use crate::{
    bytecode::bytecode::Bytecode,
    runtime::{hamt as rc_hamt, hash_key::HashKey, value::Value},
    vm::VM,
};

fn new_vm() -> VM {
    VM::new(Bytecode { instructions: vec![], constants: vec![], debug_info: None })
}

#[test]
fn array_index_in_bounds() {
    let mut vm = new_vm();
    let array = Value::Array(vec![Value::Integer(1), Value::Integer(2)].into());
    let index = Value::Integer(1);

    vm.execute_index_expression(array, index).unwrap();

    let result = vm.pop().unwrap();
    assert_eq!(result, Value::Some(std::rc::Rc::new(Value::Integer(2))));
}

#[test]
fn array_index_out_of_bounds() {
    let mut vm = new_vm();
    let array = Value::Array(vec![Value::Integer(1)].into());
    let index = Value::Integer(5);

    vm.execute_index_expression(array, index).unwrap();

    let result = vm.pop().unwrap();
    assert_eq!(result, Value::None);
}

#[test]
fn array_index_negative() {
    let mut vm = new_vm();
    let array = Value::Array(vec![Value::Integer(1)].into());
    let index = Value::Integer(-1);

    vm.execute_index_expression(array, index).unwrap();

    let result = vm.pop().unwrap();
    assert_eq!(result, Value::None);
}

#[test]
fn tuple_index_in_bounds() {
    let mut vm = new_vm();
    let tuple = Value::Tuple(vec![Value::Integer(1), Value::Integer(2)].into());
    let index = Value::Integer(0);

    vm.execute_index_expression(tuple, index).unwrap();

    let result = vm.pop().unwrap();
    assert_eq!(result, Value::Some(std::rc::Rc::new(Value::Integer(1))));
}

#[test]
fn hash_index_missing_key() {
    let mut vm = new_vm();
    let mut root = rc_hamt::hamt_empty();
    root = rc_hamt::hamt_insert(&root, HashKey::String("k".to_string()), Value::Integer(1));
    let hash = Value::HashMap(root);

    vm.execute_index_expression(hash, Value::String("missing".to_string().into())).unwrap();

    let result = vm.pop().unwrap();
    assert_eq!(result, Value::None);
}

#[test]
fn invalid_index_errors() {
    let mut vm = new_vm();
    let left = Value::Integer(1);
    let index = Value::Integer(0);

    assert!(vm.execute_index_expression(left, index).is_err());
}

fn array_op(op: crate::core::CorePrimOp, args: Vec<Value>) -> Value {
    let mut vm = new_vm();
    super::core_dispatch::execute_core_primop(&mut vm, op, args).unwrap()
}

fn ints(values: &[i64]) -> std::rc::Rc<Vec<Value>> {
    std::rc::Rc::new(values.iter().copied().map(Value::Integer).collect())
}

fn array_ptr(value: &Value) -> *const Vec<Value> {
    match value {
        Value::Array(items) => std::rc::Rc::as_ptr(items),
        other => panic!("expected an array, got {other:?}"),
    }
}

/// An update, push or concat handed the only reference to an array writes
/// into it, as natively.
#[test]
fn a_unique_array_is_changed_in_place_ki261() {
    use crate::core::CorePrimOp::*;
    let cases = [
        (ArraySet, vec![Value::Integer(0), Value::Integer(9)]),
        (ArrayPush, vec![Value::Integer(9)]),
        (ArrayConcat, vec![Value::Array(ints(&[9]))]),
    ];
    for (op, rest) in cases {
        let mut items = ints(&[1, 2, 3]);
        std::rc::Rc::make_mut(&mut items).reserve(4);
        let before = std::rc::Rc::as_ptr(&items);
        let mut args = vec![Value::Array(items)];
        args.extend(rest);
        let after = array_op(op, args);
        assert_eq!(array_ptr(&after), before, "{op:?} copied a unique array");
    }
}

/// An array with another reference is copied, and the other reference still
/// sees the old elements.
#[test]
fn a_shared_array_is_copied_ki261() {
    use crate::core::CorePrimOp::*;
    let cases = [
        (ArraySet, vec![Value::Integer(0), Value::Integer(9)]),
        (ArrayPush, vec![Value::Integer(9)]),
        (ArrayConcat, vec![Value::Array(ints(&[9]))]),
    ];
    for (op, rest) in cases {
        let items = ints(&[1, 2, 3]);
        let mut args = vec![Value::Array(items.clone())];
        args.extend(rest);
        let after = array_op(op, args);
        assert_ne!(array_ptr(&after), std::rc::Rc::as_ptr(&items), "{op:?} wrote a shared array");
        assert_eq!(items, ints(&[1, 2, 3]), "{op:?} changed the other reference");
    }
}
