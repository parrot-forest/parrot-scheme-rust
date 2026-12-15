#![allow(dead_code)]
// Build beside the SDK's tests/fixtures/heap_allocation_probe.rs.
include!("heap_allocation_probe.rs");

fn inject<T>(index: usize, persistent: bool, op: impl FnOnce() -> T) -> T {
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(index, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = op();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed) != 0, index != 0);
    result
}

fn main() {
    limit_injection_to_current_thread();
    let mut vm = Vm::default();
    vm.eval("(define kept 42) (define name (string->symbol (make-string 1025 #\\x1f642))) (define (explode local) (+ kept (car local)))").unwrap();
    let err = vm.eval_named("failure.ss", "(explode name)").unwrap_err();
    assert!(err.span.is_some());
    for paused in [false, true] {
        if paused {
            vm.start("(+ 0 (explode name))").unwrap();
            for _ in 0..4096 {
                if vm
                    .debug_snapshot(None)
                    .frames
                    .iter()
                    .any(|f| f.environments.iter().any(|e| e.contains_key("local")))
                {
                    break;
                }
                assert!(matches!(
                    vm.run_slice(1).unwrap(),
                    parrot_scheme_rust::RunState::Yielded
                ));
            }
        }
        let initial = vm.statistics().instructions;
        for full in [false, true] {
            let snapshot = || {
                if full {
                    vm.debug_snapshot(Some(&err))
                } else {
                    vm.debug_snapshot_header(Some(&err))
                }
            };
            let baseline = inject(0, false, snapshot);
            let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
            assert!(count > 0);
            assert!(!baseline.truncated);
            assert_eq!(baseline.event.operation, "ERROR");
            assert_eq!(baseline.event.source, *err.span.as_ref().unwrap().as_ref());
            assert!(!baseline.failure.is_empty());
            if full {
                assert!(baseline.globals.contains_key("name"));
                if paused {
                    assert!(
                        baseline
                            .frames
                            .iter()
                            .any(|f| f.environments.iter().any(|e| e.contains_key("local")))
                    );
                } else {
                    assert!(baseline.frames.is_empty());
                }
            }
            let expected = format!("{baseline:?}");
            for persistent in [false, true] {
                for i in 1..=count {
                    let partial = inject(i, persistent, snapshot);
                    assert!(partial.truncated, "{full} {persistent} {i}/{count}");
                    assert_eq!(partial.event.source, baseline.event.source);
                    for (key, value) in &partial.globals {
                        assert_eq!(Some(value), baseline.globals.get(key));
                    }
                    assert_eq!(expected, format!("{:?}", snapshot()));
                    assert_eq!(initial, vm.statistics().instructions);
                }
            }
            println!(
                "paused={paused} full={full} allocations={count} denials={} frames={} globals={}",
                count * 2,
                baseline.frames.len(),
                baseline.globals.len()
            );
        }
    }
    assert_eq!(vm.run_slice(4096).unwrap_err().kind, err.kind);
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.eval("(list kept (string-length (symbol->string name)))")
            .unwrap()
            .values,
        ["(42 1025)"]
    );
    println!("retry=ok");
}
