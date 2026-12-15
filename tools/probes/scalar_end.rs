use parrot_scheme_rust::{RunState, Vm};
use std::time::Instant;
fn main() {
    let mut vm = Vm::default();
    for kind in ["string", "bytevector"] {
        let (initial, new, check) = if kind == "string" {
            ("#\\a", "#\\z", "(char=? (string-ref target 262143) #\\z)")
        } else {
            ("0", "-1", "(= 255 (bytevector-u8-ref target 262143))")
        };
        let call = format!("CALL {kind}-fill!");
        for quota in [1, 256] {
            for round in 0..22 {
                vm.eval(&format!("(define target (make-{kind} 262144 {initial}))"))
                    .unwrap();
                vm.try_collect_garbage().unwrap();
                vm.start(&format!("({kind}-fill! target {new})")).unwrap();
                for _ in 0..2048 {
                    if vm.debug_event().operation == call {
                        break;
                    }
                    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                }
                assert_eq!(vm.debug_event().operation, call);
                let before = vm.statistics().instructions;
                let start = Instant::now();
                let mut calls = 0;
                loop {
                    calls += 1;
                    assert!(calls < 1000000);
                    if matches!(vm.run_slice(quota).unwrap(), RunState::Complete(_)) {
                        break;
                    }
                }
                let ns = start.elapsed().as_nanos();
                let instructions = vm.statistics().instructions - before;
                assert_eq!(vm.eval(check).unwrap().values, ["#t"]);
                if round >= 2 {
                    println!("{kind}\t{quota}\t{round}\t{calls}\t{instructions}\t{ns}");
                }
            }
        }
    }
}
