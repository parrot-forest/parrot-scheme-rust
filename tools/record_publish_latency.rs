//! 在独立消费方测量每次 run_slice(1)，调试事件读取和输入准备均在计时区间之外。
use parrot_scheme_rust::{RunState, Vm};
use std::time::Instant;

const PROCEDURE: &str = "make-record-type-descriptor";

fn measure(width: usize, length: usize, mode: &str, round: usize) {
    let mut vm = Vm::default();
    vm.eval(&format!(
        r#"
        (define (field ch) (list 'mutable (string->symbol (make-string {length} ch))))
        (define fields (make-vector {width} (field #\x)))
        (define (build v) (make-record-type-descriptor 'point #f 'uid #f #f v))
        (define original (build fields))
        (define distinct (make-vector {width} (field #\x)))
    "#
    ))
    .unwrap();
    let input = match mode {
        "new" => {
            "(record-type-descriptor? (make-record-type-descriptor 'point #f 'other #f #f fields))"
        }
        "same" => "(eq? original (build fields))",
        "equal" => "(eq? original (build distinct))",
        "last" => {
            vm.eval(&format!(
                "(vector-set! distinct {} (field #\\y))",
                width - 1
            ))
            .unwrap();
            "(guard (e ((assertion-violation? e) #t)) (build distinct) #f)"
        }
        _ => unreachable!(),
    };
    vm.start(input).unwrap();
    let mut times = Vec::new();
    let mut steps = 0;
    loop {
        steps += 1;
        assert!(steps < 1_000_000);
        let step = vm.debug_event().procedure == PROCEDURE;
        let started = Instant::now();
        let result = vm.run_slice(1).unwrap();
        let ns = started.elapsed().as_nanos();
        if step {
            times.push(ns);
        }
        match result {
            RunState::Complete(value) => {
                assert_eq!(value.values, ["#t"]);
                break;
            }
            RunState::Yielded => (),
            #[allow(unreachable_patterns)]
            _ => panic!("unexpected wait"),
        }
    }
    let calls = times.len();
    assert!(
        calls >= width.div_ceil(32),
        "{mode} {width} {length} {calls}"
    );
    let last = times.pop().unwrap();
    times.sort_unstable();
    let largest = times.last().unwrap();
    let median = times[times.len() / 2];
    println!("{mode},{width},{length},{round},{calls},{median},{largest},{last}");
}

fn main() {
    println!("mode,width,name_bytes,round,calls,middle_median_ns,middle_max_ns,last_ns");
    for (width, length) in [
        (1024, 8),
        (16384, 8),
        (65536, 8),
        (65536, 1024),
        (4096, 16384),
    ] {
        for mode in ["new", "same", "equal", "last"] {
            for round in 0..=7 {
                measure(width, length, mode, round);
            }
        }
    }
}
