use super::*;
use alloc::vec;
use triomphe::Arc;

fn rejected(n: usize, nested: bool) {
    let mut vm = Vm::default();
    vm.start("42").unwrap();
    vm.clear_frames();
    vm.drain_execution_retirement(None).unwrap();
    let marker = Arc::<str>::from("strip-owner");
    let make = || vec![Value::Symbol(marker.clone().into()); n];
    let mut data = make();
    if nested {
        data.push(vm.heap.alloc(Object::Vector(make().into(), true)).unwrap());
    }
    let input = vm.heap.alloc(Object::Vector(data.into(), false)).unwrap();
    let before = Arc::strong_count(&marker);
    let cap = vm.heap.set_test_object_limit(vm.heap.live);
    let err = crate::syntax::call_retained(&mut vm, "syntax->datum", core::slice::from_ref(&input))
        .err()
        .unwrap();
    assert_eq!(err.kind, ErrorKind::Resource);
    let retained = Arc::strong_count(&marker) - before;
    assert_eq!(retained, n * if nested { 2 } else { 1 });
    for _ in 0..1024 {
        let start = Arc::strong_count(&marker);
        let done = vm.advance_execution_retirement(None).unwrap();
        assert!(start - Arc::strong_count(&marker) <= 64);
        if done {
            break;
        }
    }
    assert_eq!(Arc::strong_count(&marker), before);
    vm.heap.set_test_object_limit(cap);
    crate::syntax::call_retained(&mut vm, "syntax->datum", &[input]).unwrap();
    vm.cancel();
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
    vm.try_collect_garbage().unwrap();
    assert_eq!(Arc::strong_count(&marker), 1);
    assert_eq!(vm.eval("(+ 21 21)").unwrap().values, ["42"]);
}

#[test]
fn rejected_vector_ownership_survives_until_retirement() {
    rejected(129, false);
}

#[test]
fn nested_strip_failure_preserves_all_open_frames() {
    rejected(4096, true);
}

#[test]
fn partially_built_list_retires_unpublished_elements_and_preserves_input() {
    let mut vm = Vm::default();
    vm.start("42").unwrap();
    vm.clear_frames();
    vm.drain_execution_retirement(None).unwrap();
    let marker = Arc::<str>::from("list-owner");
    let input = vm
        .list(
            &vec![Value::Symbol(marker.clone().into()); 129],
            Value::Boolean(false),
            true,
        )
        .unwrap();
    let before = Arc::strong_count(&marker);
    let cap = vm.heap.set_test_object_limit(vm.heap.live + 3);
    let failure =
        crate::syntax::call_retained(&mut vm, "syntax->datum", core::slice::from_ref(&input))
            .err()
            .unwrap();
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert_eq!(Arc::strong_count(&marker), before + 128);
    loop {
        let initial = Arc::strong_count(&marker);
        let done = vm.advance_execution_retirement(None).unwrap();
        assert!(initial - Arc::strong_count(&marker) <= 64);
        if done {
            break;
        }
    }
    assert_eq!(Arc::strong_count(&marker), before + 3);
    vm.heap.set_test_object_limit(cap);
    let crate::primitives::Action::Return(output) =
        crate::syntax::call_retained(&mut vm, "syntax->datum", &[input]).unwrap()
    else {
        panic!()
    };
    let mut list = output[0].clone();
    for _ in 0..129 {
        let (value, tail, _) = vm.heap.pair_fields(&list).unwrap();
        assert_eq!(*value, Value::Symbol(marker.clone().into()));
        list = tail;
    }
    assert_eq!(list, Value::Boolean(false));
}
