#![allow(dead_code)]
include!(concat!(
    env!("SCHEME_PROBE_ROOT"),
    "/crates/scheme/tests/fixtures/heap_allocation_probe.rs"
));
use parrot_scheme_rust::RunState;

fn main() {
    limit_injection_to_current_thread();
    for persistent in [false, true] {
        let mut vm = Vm::default();
        let root = vm
            .eval("(define x (make-vector 32771 'old)) (define alias x) x")
            .unwrap()
            .objects[0]
            .clone();
        let changed = vm.import_value(&Datum::Boolean(true), false).unwrap();
        vm.start("(begin (vector-fill! x 'new) (vector-ref x 16385))")
            .unwrap();
        for _ in 0..2048 {
            if vm.debug_event().operation == "CALL vector-fill!" {
                break;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        assert_eq!(vm.debug_event().operation, "CALL vector-fill!");
        let before = vm.statistics().instructions;
        let slices = 32771usize.div_ceil(256) as u64;
        for _ in 0..1000000 {
            if vm.statistics().instructions - before == slices {
                break;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        assert_eq!(vm.statistics().instructions - before, slices);
        EXACT_BYTES.store(24, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        PERSISTENT.store(persistent, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = vm.set_vector_ref(&root, 16385, &changed);
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 24);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(vm.statistics().instructions - before, slices);
        for i in [0, 255, 256, 16384, 16385, 16386, 32770] {
            let slot = vm.vector_ref(&root, i).unwrap();
            assert_eq!(vm.write_value(&slot).unwrap(), "new");
        }
        vm.set_vector_ref(&root, 16385, &changed).unwrap();
        vm.try_collect_garbage().unwrap();
        let mut completed = false;
        for _ in 0..4096 {
            if let RunState::Complete(result) = vm.run_slice(64).unwrap() {
                assert_eq!(result.values, ["#t"]);
                completed = true;
                break;
            }
        }
        assert!(completed);
        assert_eq!(vm.eval("(list (eq? alias x) (vector-ref alias 16385) (vector-ref alias 16386) (vector-ref alias 32770))").unwrap().values,["(#t #t new new)"]);
        println!("persistent={persistent} rejected=24 unchanged=7 retry=true gc=true alias=true");
    }
}
