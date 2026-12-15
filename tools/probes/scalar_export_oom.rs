#![allow(dead_code)]
include!(concat!(
    env!("SCHEME_PROBE_ROOT"),
    "/crates/scheme/tests/fixtures/heap_allocation_probe.rs"
));
use parrot_scheme_rust::RunState;

fn main() {
    limit_injection_to_current_thread();
    for (kind, old, new, bytes) in [
        ("string", "#\\a", "#\\x1f642", 4100),
        ("bytevector", "0", "-1", 1025),
    ] {
        for persistent in [false, true] {
            let mut vm = Vm::default();
            let root = vm
                .eval(&format!(
                    "(define x (make-{kind} 1025 {old})) (define alias x) x"
                ))
                .unwrap()
                .objects[0]
                .clone();
            let expected = vm
                .eval(&format!("(make-{kind} 1025 {new})"))
                .unwrap()
                .values[0]
                .clone();
            vm.start(&format!("(begin ({kind}-fill! x {new}) (+ 20 22))"))
                .unwrap();
            let call = format!("CALL {kind}-fill!");
            for _ in 0..2048 {
                if vm.debug_event().operation == call {
                    break;
                }
                assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            }
            assert_eq!(vm.debug_event().operation, call);
            let before = vm.statistics().instructions;
            for _ in 0..2048 {
                if vm.statistics().instructions - before == 5 {
                    break;
                }
                assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            }
            assert_eq!(vm.statistics().instructions - before, 5);
            assert_eq!(vm.write_value(&root).unwrap(), expected);
            EXACT_BYTES.store(bytes, Ordering::Relaxed);
            FAILED_BYTES.store(0, Ordering::Relaxed);
            PERSISTENT.store(persistent, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = vm.export_value(&root);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.export_value(&root).unwrap().write(), expected);
            assert_eq!(vm.statistics().instructions - before, 5);
            let mut done = false;
            for _ in 0..2048 {
                if let RunState::Complete(out) = vm.run_slice(32).unwrap() {
                    assert_eq!(out.values, ["42"]);
                    done = true;
                    break;
                }
            }
            assert!(done);
            assert_eq!(
                vm.eval(&format!(
                    "(and (eq? x alias) (equal? alias (make-{kind} 1025 {new})))"
                ))
                .unwrap()
                .values,
                ["#t"]
            );
            println!(
                "{kind} bytes={bytes} persistent={persistent} retry=true alias=true result=42"
            );
        }
    }
}
