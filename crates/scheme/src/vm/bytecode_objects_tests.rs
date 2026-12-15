use super::*;

// Use a shared leaf to count exactly how many operand edges the dispatch releases.
#[test]
fn bytecode_objects_case_closure_keeps_operands_on_heap_refusal() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 42)").unwrap();
    vm.start("kept").unwrap();
    let marker = triomphe::Arc::<str>::from("case-clause-operand");
    let width = 4096;
    let function = vm.functions.len();
    vm.functions.push(Function {
        code: vec![Op::CaseLambda(width)].into(),
        ..Function::default()
    });
    vm.replace_frames(vec![Frame::Code {
        function,
        ip: 0,
        env: vm.global.clone(),
        stack: vec![vec![Value::Symbol(marker.clone().into())]; width],
    }]);
    vm.drain_execution_retirement(None).unwrap();
    let limit = vm.heap.set_test_object_limit(vm.heap.live);
    let error = vm.step(&mut None).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(triomphe::Arc::strong_count(&marker), width + 1);
    loop {
        let before = triomphe::Arc::strong_count(&marker);
        let done = vm.advance_execution_retirement(None).unwrap();
        assert!(before - triomphe::Arc::strong_count(&marker) <= 64);
        if done {
            break;
        }
    }
    assert_eq!(triomphe::Arc::strong_count(&marker), 1);
    vm.heap.set_test_object_limit(limit);
    vm.cancel();
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(
        vm.eval("((case-lambda (() kept) ((x) x)))").unwrap().values,
        ["42"]
    );
}

#[test]
fn bytecode_objects_repeated_failed_import_keeps_a_bounded_backlog() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 42)").unwrap();
    vm.start("kept").unwrap();
    let width = 127;
    let row = || vec![Datum::symbol("field"); width];
    let mut inner = row();
    inner.push(Datum::Number(crate::Number::integer(99)));
    let mut outer = row();
    outer.push(Datum::List(
        row(),
        Some(alloc::boxed::Box::new(Datum::Vector(inner))),
    ));
    let datum = Datum::Vector(outer);
    let limit = vm.heap.set_test_object_limit(vm.heap.live);
    let backlog = |vm: &Vm| {
        vm.control
            .import_buffers
            .iter()
            .map(|g| g.len() + 1)
            .sum::<usize>()
    };
    for _ in 0..32 {
        assert_eq!(
            vm.import_value(&datum, true).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert_eq!(backlog(&vm), 3 * (width + 1));
    }
    vm.heap.set_test_object_limit(limit);
    let root = vm.import_value(&datum, true).unwrap();
    assert_eq!(vm.export_value(&root).unwrap(), datum);
    assert_eq!(backlog(&vm), 0);
    vm.cancel();
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
}

#[test]
fn bytecode_objects_case_result_push_refusal_preserves_published_clauses() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 42)").unwrap();
    vm.start("kept").unwrap();
    let marker = triomphe::Arc::<str>::from("published-case-clause");
    let width = 129;
    let function = vm.functions.len();
    vm.functions.push(Function {
        code: vec![Op::CaseLambda(width)].into(),
        ..Function::default()
    });
    let stack = (0..width)
        .map(|_| {
            let mut bundle = Vec::with_capacity(2);
            bundle.push(Value::Symbol(marker.clone().into()));
            bundle
        })
        .collect();
    vm.replace_frames(vec![Frame::Code {
        function,
        ip: 0,
        env: vm.global.clone(),
        stack,
    }]);
    vm.spare_operand_count = 0;
    // Admit the workspace and the heap object, then refuse the result bundle.
    let allocation = (width * core::mem::size_of::<Value>() + 48 + 8 * width) as u64;
    vm.attach_budget(Some(
        crate::resources::ResourceBudget::new(crate::resources::ResourceLimits {
            allocation_bytes: allocation,
            snapshot_bytes: allocation,
            source_bytes: 0,
            work_units: 100_000,
        })
        .unwrap(),
    ));
    let old_live = vm.heap.live;
    assert_eq!(vm.step(&mut None).unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(vm.heap.live, old_live + 1);
    assert_eq!(triomphe::Arc::strong_count(&marker), 1 + width);
    vm.attach_budget(None);
    vm.cancel();
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
    vm.try_collect_garbage().unwrap();
    assert_eq!(triomphe::Arc::strong_count(&marker), 1);
}

#[test]
fn bytecode_objects_compiled_environments_keep_rest_order_and_mutability() {
    for slice in [1, 64] {
        let mut vm = Vm::default();
        let source = "(let-values (((x . more) (values 1 2 3)) ((y) (values 4))) ((case-lambda ((a b . c) (set! x (+ x b)) (list x a c more y))) 5 6 7 8))";
        vm.start(source).unwrap();
        loop {
            if let RunState::Complete(evaluation) = vm.run_slice(slice).unwrap() {
                assert_eq!(evaluation.values, ["(7 5 (7 8) (2 3) 4)"]);
                break;
            }
        }
    }
}
