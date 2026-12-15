use parrot_scheme_rust::{ErrorKind, RunState, Vm};
fn main() {
    let mut count = 0;
    for n in [0usize, 1, 255, 256, 257, 511, 512, 513, 1025] {
        for kind in ["string", "bytevector"] {
            let (initial, new) = if kind == "string" {
                ("#\\a", "#\\x1f642")
            } else {
                ("0", "-1")
            };
            let op = format!("CALL {kind}-fill!");
            for cancel in [false, true] {
                let mut vm = Vm::default();
                let output=vm.eval(&format!("(define target (make-{kind} {n} {initial})) (define alias target) (define after #f) (vector target alias)")).unwrap();
                let root = &output.objects[0];
                let expected = vm
                    .eval(&format!("(let ((v (make-{kind} {n} {new}))) (vector v v))"))
                    .unwrap();
                let expected_debug = vm.debug_preview(&expected.objects[0]).unwrap();
                vm.start(&format!(
                    "(begin ({kind}-fill! target {new}) (set! after #t))"
                ))
                .unwrap();
                for _ in 0..4096 {
                    if vm.debug_event().operation == op {
                        break;
                    }
                    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                }
                assert_eq!(vm.debug_event().operation, op);
                for _ in 0..4096 {
                    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                    if vm.debug_event().operation != op {
                        break;
                    }
                }
                assert_ne!(vm.debug_event().operation, op);
                vm.try_collect_garbage().unwrap();
                assert_eq!(vm.write_value(root).unwrap(), expected.values[0]);
                assert_eq!(vm.debug_preview(root).unwrap(), expected_debug);
                assert_eq!(vm.export_value(root).unwrap().write(), expected.values[0]);
                if cancel {
                    vm.cancel();
                    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
                } else {
                    while vm.is_running() {
                        vm.run_slice(256).unwrap();
                    }
                }
                let query = format!(
                    "(and (eq? target alias) (eq? after {}) (equal? target (make-{kind} {n} {new})))",
                    if cancel { "#f" } else { "#t" }
                );
                assert_eq!(vm.eval(&query).unwrap().values, ["#t"]);
                count += 1;
            }
        }
    }
    println!("cases={count}");
}
