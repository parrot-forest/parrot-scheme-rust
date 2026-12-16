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

use parrot_scheme_rust::RunState;

fn exercise(index: usize, persistent: bool) -> usize {
    let mut vm = Vm::default();
    vm.eval(
        "(define leaf
            (let loop ((n 128) (parent #f))
              (if (= n 0) parent
                  (loop (- n 1)
                        (make-record-type-descriptor 'layer parent #f #f #f '#())))))
         (define out 'unchanged)",
    )
    .unwrap();
    let program = "(set! out (make-record-constructor-descriptor leaf #f #f))";
    vm.start(program).unwrap();
    let op = "CALL make-record-constructor-descriptor";
    for _ in 0..64 {
        if vm.debug_event().operation == op {
            break;
        }
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    assert_eq!(vm.debug_event().operation, op);
    let result = inject(index, persistent, || vm.run_slice(1));
    let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
    if index == 0 {
        assert!(matches!(result.unwrap(), RunState::Yielded));
        while matches!(vm.run_slice(16).unwrap(), RunState::Yielded) {}
    } else {
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(vm.eval("(eq? out 'unchanged)").unwrap().values, ["#t"]);
        vm.try_collect_garbage().unwrap();
        vm.eval(program).unwrap();
    }
    assert_eq!(
        vm.eval("(procedure? (record-constructor out))")
            .unwrap()
            .values,
        ["#t"]
    );
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    count
}

fn main() {
    limit_injection_to_current_thread();
    let n = exercise(0, false);
    assert!(n > 0);
    for i in 1..=n {
        exercise(i, false);
        exercise(i, true);
    }
    println!(
        "depth=128 allocations={n} refusals={} binding=ok gc=ok retry=ok",
        2 * n
    );
}
