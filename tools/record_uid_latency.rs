//! Compare record UID search and publication in the public run_slice API.
use parrot_scheme_rust::{RunState, Vm};
use std::time::Instant;

fn measure(count: usize, width: usize, round: usize) {
    let mut vm = Vm::default();
    vm.eval(&format!(
        r#"
        (define prefix (make-string {width} #\x))
        (define (key n) (string->symbol (string-append prefix (number->string n))))
        (define (register k) (make-record-type-descriptor 'entry #f k #f #f '#()))
        (define original (register (key 10000)))

        (define match-key (key 10000))
        (define first-key (key 0))
        (define last-key (key 99999))
        (define overflow-key (key 99998))
        (do ((i 1 (+ i 1))) ((= i {count})) (register (key (+ i 10000))))
    "#
    ))
    .unwrap();
    vm.try_collect_garbage().unwrap();
    let front = round % 2 == 0;
    for (mode, expr) in [
        ("reuse", "(eq? original (register match-key))"),
        if front {
            ("front", "(record-type-descriptor? (register first-key))")
        } else {
            ("back", "(record-type-descriptor? (register last-key))")
        },
        ("again", "(eq? original (register match-key))"),
    ] {
        vm.start(expr).unwrap();
        let mut max_ns = 0;
        let mut steps = 0;
        let mut calls = 0;
        loop {
            steps += 1;
            assert!(steps < 500_000);
            let measured = vm.debug_event().procedure == "make-record-type-descriptor";
            let start = Instant::now();
            let state = vm.run_slice(1).unwrap();
            let ns = start.elapsed().as_nanos();
            if measured {
                calls += 1;
                max_ns = max_ns.max(ns);
            }
            match state {
                RunState::Complete(r) => {
                    assert_eq!(r.values, ["#t"]);
                    break;
                }
                RunState::Yielded => (),
                #[allow(unreachable_patterns)]
                _ => panic!("unexpected wait"),
            }
        }
        assert!(calls > 0);
        println!("{count},{width},{round},{mode},{calls},{max_ns}");
    }
    if count == 4095 {
        assert!(vm.eval("(register overflow-key)").is_err());
        assert_eq!(
            vm.eval("(eq? original (register match-key))")
                .unwrap()
                .values,
            ["#t"]
        );
    }
}

fn main() {
    println!("count,width,round,mode,calls,max_ns");
    for (count, width) in [(63, 65536), (4095, 8), (4095, 1024)] {
        for round in 0..12 {
            measure(count, width, round);
        }
    }
}
