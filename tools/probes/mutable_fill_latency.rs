//! Measure the public VM call that commits an in-place fill, and cancellation
//! immediately before it. The final write and VM dispatch are timed together.
use parrot_scheme_rust::{Cancellation, ErrorKind, RunState, Vm};
use std::time::Instant;

fn sample(kind: &str, len: usize, round: usize, cancel: bool) {
    let (init, value, access, old, new) = match kind {
        "vector" => ("'old", "'new", "vector-ref", "old", "new"),
        "string" => ("#\\a", "#\\z", "string-ref", "97", "122"),
        "bytevector" => ("0", "-1", "bytevector-u8-ref", "0", "255"),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    let token = Cancellation::default();
    vm.set_cancellation(token.clone()).unwrap();
    vm.eval(&format!(
        "(define target (make-{kind} {len} {init})) (define alias target)"
    ))
    .unwrap();
    let op = format!("CALL {kind}-fill!");
    vm.start(&format!("({kind}-fill! target {value})")).unwrap();
    for _ in 0..1024 {
        if vm.debug_event().operation == op {
            break;
        }
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    assert_eq!(vm.debug_event().operation, op);
    let slices = len.div_ceil(256) as u64;
    let baseline = vm.statistics().instructions;
    let mut preceding = 0;
    while vm.statistics().instructions - baseline < slices - 1 {
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        preceding += 1;
        assert!(preceding < 1_000_000);
    }
    assert_eq!(vm.debug_event().operation, op);
    let started = Instant::now();
    if cancel {
        token.cancel();
    }
    let result = vm.run_slice(1);
    let elapsed = started.elapsed().as_nanos();
    if cancel {
        assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
        vm.set_cancellation(Cancellation::default()).unwrap();
    } else {
        assert!(matches!(result.unwrap(), RunState::Yielded));
        assert_eq!(vm.statistics().instructions - baseline, slices);
        assert_ne!(vm.debug_event().operation, op);
        for _ in 0..1_000_000 {
            if matches!(vm.run_slice(256).unwrap(), RunState::Complete(_)) {
                break;
            }
        }
        assert!(!vm.is_running());
    }
    let read = |index| {
        let datum = format!("({access} alias {index})");
        if kind == "string" {
            format!("(char->integer {datum})")
        } else {
            datum
        }
    };
    let check = format!(
        "(list (eq? alias target) {} {} {} (+ 40 2))",
        read(0),
        read(len / 2),
        read(len - 1)
    );
    let expected = if cancel { old } else { new };
    assert_eq!(
        vm.eval(&check).unwrap().values,
        [format!("(#t {expected} {expected} {expected} 42)")]
    );
    let action = if cancel { "cancel" } else { "commit" };
    println!("{kind}\t{len}\t{round}\t{action}\t{elapsed}\t{slices}");
}

// Keep the old payload reachable only via the vector until the fill commits.
fn check_release() {
    let mut vm = Vm::default();
    vm.eval("(define v (make-vector 262144 (make-bytevector 262144 42))) (define alias v)")
        .unwrap();
    vm.try_collect_garbage().unwrap();
    let before = vm.statistics().heap_bytes;
    vm.eval("(vector-fill! v #f)").unwrap();
    vm.try_collect_garbage().unwrap();
    let after = vm.statistics().heap_bytes;
    assert!(before >= after + 262144, "before={before}, after={after}");
    assert_eq!(
        vm.eval("(list (eq? alias v) (vector-ref alias 262143))")
            .unwrap()
            .values,
        ["(#t #f)"]
    );
    eprintln!("released_bytes={}", before - after);
}

fn main() {
    check_release();
    let rounds = std::env::args().nth(1).unwrap().parse::<usize>().unwrap();
    assert!((1..=128).contains(&rounds));
    for round in 0..rounds {
        for len in [4096, 32768, 262144] {
            for kind in ["vector", "string", "bytevector"] {
                for cancel in [false, true] {
                    sample(kind, len, round, cancel);
                }
            }
        }
    }
}
