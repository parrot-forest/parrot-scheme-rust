use crate::{ErrorKind, RunState, Vm};

fn pending() -> Vm {
    let mut vm = Vm::default();
    vm.start("(bitwise-bit-count (- (bitwise-arithmetic-shift-left 1 5000)))")
        .unwrap();
    for _ in 0..200 {
        if vm
            .native_work
            .as_ref()
            .is_some_and(|work| work.name() == "bitwise-bit-count")
        {
            return vm;
        }
        assert!(
            matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ),
            "bit count never yielded"
        );
    }
    panic!("bit count never started");
}

#[test]
fn long_negative_bit_count_preserves_borrow_across_slices_and_gc() {
    let mut vm = pending();
    let mut slices = 0;
    loop {
        assert!(vm.native_work.is_some());
        vm.try_collect_garbage().unwrap();
        slices += 1;
        assert!(slices <= 5);
        if let RunState::Complete(result) = vm.run_language_slice_for_test(1).unwrap() {
            assert_eq!(slices, 5);
            assert_eq!(result.values, ["-5001"]);
            break;
        }
    }
}

#[test]
fn bit_count_cancellation_retires_the_partial_sum() {
    let mut vm = pending();
    vm.run_language_slice_for_test(1).unwrap();
    vm.cancellation.cancel();
    assert_eq!(
        vm.run_language_slice_for_test(1).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    assert!(vm.native_work.is_none());
    assert_eq!(vm.eval("(bitwise-bit-count 7)").unwrap().values, ["3"]);
}

#[test]
fn bit_count_handles_word_and_slice_boundaries_with_mixed_signs() {
    let mut vm = Vm::default();
    for width in [1, 31, 32, 63, 64, 65, 1023, 1024, 1025, 2049] {
        let source = alloc::format!(
            "(let ((p (bitwise-arithmetic-shift-left 1 {width}))) (list (bitwise-bit-count (- p 1)) (bitwise-bit-count (- p)) (bitwise-bit-count (+ 1 p)) (bitwise-bit-count (- (+ 1 p)))))"
        );
        assert_eq!(
            vm.eval(&source).unwrap().values,
            [alloc::format!("({width} {} 2 -2)", -1 - width)]
        );
    }
}
