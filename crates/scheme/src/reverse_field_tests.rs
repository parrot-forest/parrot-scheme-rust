#[cfg(test)]
mod reverse_field_tests {
    use crate::{ErrorKind, ResourceLimits, RunState, Vm, resources::ResourceBudget};

    fn pending() -> Vm {
        let mut vm = Vm::default();
        vm.start("(bitwise-bit-set? (bitwise-reverse-bit-field 1 0 1024) 1023)")
            .unwrap();
        for _ in 0..1000 {
            if !matches!(vm.run_slice(1).unwrap(), RunState::Yielded) {
                break;
            }
            if vm
                .native_work
                .as_ref()
                .is_some_and(|w| w.name() == "bitwise-reverse-bit-field")
            {
                return vm;
            }
        }
        panic!("long bit reversal completed without yielding inside the primitive");
    }

    #[test]
    fn reverse_field_yields_with_live_state_and_gc() {
        let mut vm = pending();
        let mut polls = 0;
        while vm.native_work.is_some() {
            vm.try_collect_garbage().unwrap();
            vm.run_slice(1).unwrap();
            polls += 1;
            assert!(polls <= 16);
        }
        assert_eq!(polls, 16);
        loop {
            if let RunState::Complete(r) = vm.run_slice(1).unwrap() {
                assert_eq!(r.values, ["#t"]);
                break;
            }
        }
    }

    #[test]
    fn reverse_field_cancellation_and_work_failure_retire_the_operation() {
        for cancel in [true, false] {
            let mut vm = pending();
            if cancel {
                vm.cancellation.cancel();
            } else {
                vm.attach_budget(Some(
                    ResourceBudget::new(ResourceLimits {
                        allocation_bytes: 1 << 20,
                        source_bytes: 0,
                        snapshot_bytes: 0,
                        work_units: 39,
                    })
                    .unwrap(),
                ));
            }
            let failure = if cancel {
                // Cancellation must still be immediate, including during retirement.
                vm.run_slice(1).unwrap_err()
            } else {
                (0..1000).find_map(|_| match vm.run_slice(1) {
                    Err(error) => Some(error),
                    Ok(RunState::Yielded) => None,
                    _ => panic!("bit reversal exceeded the fixed work budget"),
                }).expect("bit reversal must reach its budget boundary")
            };
            assert_eq!(failure.kind, if cancel { ErrorKind::Cancelled } else { ErrorKind::Resource });
            assert!(vm.native_work.is_none());
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }

    #[test]
    fn reverse_field_signed_and_offset_bounds_preserve_other_bits() {
        let mut vm = Vm::default();
        for width in [63usize, 64, 65, 129, 1024] {
            for original in [9i64, -7, 0, -1] {
                let source = alloc::format!(
                    "(let* ((n {original}) (r (bitwise-reverse-bit-field n 2 {}))) (list (= n (bitwise-reverse-bit-field r 2 {})) (= (bitwise-and n 3) (bitwise-and r 3)) (= (bitwise-arithmetic-shift-right n {}) (bitwise-arithmetic-shift-right r {}))))",
                    width + 2,
                    width + 2,
                    width + 2,
                    width + 2
                );
                assert_eq!(vm.eval(&source).unwrap().values, ["(#t #t #t)"]);
            }
        }
    }
}
