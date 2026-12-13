use crate::{ErrorKind, ResourceLimits, RunState, Vm, resources::ResourceBudget};

fn pending(op: &str) -> Vm {
    let mut vm = Vm::default();
    vm.start(&alloc::format!(
        "({op} (- (bitwise-arithmetic-shift-left 1 5000)))"
    ))
    .unwrap();
    for _ in 0..200 {
        if vm.native_work.as_ref().is_some_and(|w| w.name() == op) {
            return vm;
        }
        assert!(
            matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ),
            "{op} completed before its scan could yield"
        );
    }
    panic!("{op} never started");
}

#[test]
fn sparse_integer_queries_keep_the_operand_alive_and_yield_five_timeslices() {
    for op in ["bitwise-length", "bitwise-first-bit-set"] {
        let mut vm = pending(op);
        for slice in 1..=5 {
            vm.try_collect_garbage().unwrap();
            match vm.run_language_slice_for_test(1).unwrap() {
                RunState::Complete(result) => {
                    assert_eq!(slice, 5);
                    assert_eq!(result.values, ["5000"]);
                    break;
                }
                RunState::Yielded => assert!(slice < 5),
                #[cfg(feature = "std")]
                RunState::Waiting { .. } => panic!("unexpected host suspension"),
            }
        }
    }
}

#[test]
fn cancelled_or_exhausted_integer_scan_releases_its_root() {
    for op in ["bitwise-length", "bitwise-first-bit-set"] {
        for cancel in [false, true] {
            let mut vm = pending(op);
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
            let error = if cancel {
                vm.cancel();
                ErrorKind::Cancelled
            } else {
                vm.attach_budget(Some(
                    ResourceBudget::new(ResourceLimits {
                        work_units: 1,
                        ..ResourceLimits::default()
                    })
                    .unwrap(),
                ));
                ErrorKind::Resource
            };
            assert_eq!(vm.run_language_slice_for_test(1).unwrap_err().kind, error);
            assert!(vm.native_work.is_none());
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }
}

#[test]
fn integer_queries_cover_zero_sign_digit_and_timeslice_boundaries() {
    let mut vm = Vm::default();
    assert_eq!(
        vm.eval("(list (bitwise-first-bit-set 0) (bitwise-length 0) (bitwise-length -1))")
            .unwrap()
            .values,
        ["(-1 0 0)"]
    );
    for width in [31, 32, 63, 64, 1023, 1024, 1025, 2048, 5000] {
        let source = alloc::format!(
            "(let ((p (bitwise-arithmetic-shift-left 1 {width}))) (list (bitwise-length p) (bitwise-length (- p)) (bitwise-length (- (+ p 1))) (bitwise-first-bit-set p) (bitwise-first-bit-set (- p)) (bitwise-first-bit-set (- (+ p 4)))))"
        );
        assert_eq!(
            vm.eval(&source).unwrap().values,
            [alloc::format!(
                "({} {width} {} {width} {width} 2)",
                width + 1,
                width + 1
            )]
        );
    }
}
