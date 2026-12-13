use crate::{ErrorKind, RunState, Vm};
use alloc::string::ToString;

const INPUTS: [(&str, &str, &str); 2] = [
    ("list->string", "#\\x", "string-length"),
    ("u8-list->bytevector", "23", "bytevector-length"),
];

fn source(len: usize, item: &str) -> alloc::string::String {
    alloc::format!(
        "(let loop ((n {len}) (xs '())) (if (= n 0) xs (loop (- n 1) (cons {item} xs))))"
    )
}

fn active(vm: &Vm, name: &str) -> bool {
    vm.native_work.as_ref().is_some_and(|w| w.name() == name)
}

fn host_rewire(name: &str, item: &str, length: &str, cyclic: bool) {
    for slice in [1, 8] {
        let mut vm = Vm::default();
        let head = vm
            .eval(&alloc::format!("(define xs {}) xs", source(385, item)))
            .unwrap()
            .objects
            .remove(0);
        let nil = vm.eval("'()").unwrap().objects.remove(0);
        vm.start(&alloc::format!("({length} ({name} xs))")).unwrap();
        while !active(&vm, name) {
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
        }
        for _ in 1..slice {
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
            assert!(active(&vm, name));
        }
        vm.set_pair_cdr(&head, if cyclic { &head } else { &nil })
            .unwrap();
        vm.try_collect_garbage().unwrap();
        let mut ended = false;
        for _ in 0..64 {
            match vm.run_language_slice_for_test(1) {
                Ok(RunState::Yielded) => continue,
                Ok(RunState::Complete(done)) => {
                    assert!(!cyclic, "{name} accepted a cycle after slice {slice}");
                    assert_eq!(done.values, ["1"], "{name} after slice {slice}");
                }
                Err(error) => {
                    assert!(cyclic);
                    assert_eq!(
                        error.kind,
                        if name == "list->string" {
                            ErrorKind::Type
                        } else {
                            ErrorKind::Assertion
                        }
                    );
                    assert!(error.message.contains("Cyclic list"));
                }
                #[cfg(feature = "std")]
                Ok(RunState::Waiting { .. }) => panic!("unexpected asynchronous wait"),
            }
            ended = true;
            break;
        }
        assert!(
            ended,
            "{name} still running after cdr write at slice {slice}"
        );
        vm.set_pair_cdr(&head, &nil).unwrap();
        assert_eq!(
            vm.eval(&alloc::format!("({length} ({name} xs))"))
                .unwrap()
                .values,
            ["1"]
        );
    }
}

#[test]
fn host_rewire_rechecks_shortened_list_during_both_passes() {
    for (name, item, len) in INPUTS {
        host_rewire(name, item, len, false);
    }
}

#[test]
fn host_rewire_rejects_cycles_during_both_passes_and_allows_retry() {
    for (name, item, len) in INPUTS {
        host_rewire(name, item, len, true);
    }
}

#[test]
fn long_conversions_yield_during_both_passes_and_survive_gc() {
    for (name, item, length) in INPUTS {
        let mut vm = Vm::default();
        vm.start(&alloc::format!("({length} ({name} {}))", source(385, item)))
            .unwrap();
        let mut slices = 0;
        loop {
            if active(&vm, name) {
                slices += 1;
                vm.try_collect_garbage().unwrap();
            }
            if let RunState::Complete(result) = vm.run_language_slice_for_test(1).unwrap() {
                assert_eq!(result.values, ["385"]);
                break;
            }
        }
        assert!(slices >= 11, "{name}: {slices} conversion slices");
    }
}

#[test]
fn cancel_either_conversion_pass_preserves_previous_result() {
    for (name, item, length) in INPUTS {
        let mut vm = Vm::default();
        vm.eval(&alloc::format!(
            "(define xs {}) (define result 'old)",
            source(385, item)
        ))
        .unwrap();
        let task = alloc::format!("(set! result ({name} xs))");
        for step in [1, 8] {
            vm.start(&task).unwrap();
            while !active(&vm, name) {
                assert!(matches!(
                    vm.run_language_slice_for_test(1).unwrap(),
                    RunState::Yielded
                ));
            }
            for _ in 0..step {
                assert!(matches!(
                    vm.run_language_slice_for_test(1).unwrap(),
                    RunState::Yielded
                ));
                assert!(active(&vm, name));
            }
            vm.cancel();
            assert_eq!(
                vm.run_language_slice_for_test(1).unwrap_err().kind,
                ErrorKind::Cancelled
            );
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("result").unwrap().values, ["old"]);
        }
        vm.eval(&task).unwrap();
        assert_eq!(
            vm.eval(&alloc::format!("({length} result)"))
                .unwrap()
                .values,
            ["385"]
        );
    }
}

#[test]
fn validates_the_spine_before_invalid_elements_and_keeps_small_input_inline() {
    for (name, item, length) in INPUTS {
        let mut vm = Vm::default();
        let shape_error = if name == "list->string" {
            ErrorKind::Type
        } else {
            ErrorKind::Assertion
        };
        for (tail, message) in [("'tail", "Expected proper list"), ("xs", "Cyclic list")] {
            let code =
                alloc::format!("(let ((xs (cons #f '()))) (set-cdr! xs {tail}) ({name} xs))");
            let error = vm.eval(&code).unwrap_err();
            assert_eq!(error.kind, shape_error);
            assert!(error.to_string().contains(message));
        }
        for n in [0, 1, 63, 64] {
            vm.start(&alloc::format!("({length} ({name} {}))", source(n, item)))
                .unwrap();
            loop {
                assert!(!active(&vm, name));
                if let RunState::Complete(result) = vm.run_language_slice_for_test(1).unwrap() {
                    assert_eq!(result.values, [alloc::format!("{n}")]);
                    break;
                }
            }
        }
    }
}
