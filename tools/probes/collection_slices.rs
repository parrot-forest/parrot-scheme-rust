//! Measure public one-unit scheduling calls on a prebuilt input, outside the SDK.
use parrot_scheme_rust::{RunState, Vm};
use std::{fmt::Write, time::Instant};

fn measure(vm: &mut Vm, n: usize, kind: &str, source: &str, round: usize) {
    vm.start(source).unwrap();
    let mut steps = 0;
    let mut peak_exec = 0;
    let mut peak_other = 0;
    let mut calls = 0;
    let mut total = 0;
    loop {
        let before = vm.statistics().instructions;
        let start = Instant::now();
        let state = vm.run_slice(1).unwrap();
        let elapsed = start.elapsed().as_nanos();
        let after = vm.statistics().instructions;
        total += elapsed;
        calls += 1;
        assert!(calls <= 2_000_000);
        if after != before {
            peak_exec = peak_exec.max(elapsed);
            steps += 1;
        } else {
            peak_other = peak_other.max(elapsed);
        }
        match state {
            RunState::Yielded => {}
            RunState::Complete(value) => {
                assert_eq!(value.values, ["#t"], "{kind} at width {n}");
                break;
            }
            _ => panic!("unexpected wait"),
        }
    }
    println!("{kind}\t{n}\t{round}\t{calls}\t{steps}\t{peak_exec}\t{peak_other}\t{total}");
}

fn main() {
    for n in [64, 256, 1024, 2048] {
        let mut vm = Vm::default();
        let mut setup = format!("(define data (make-vector {n} 'item)) (define keys '(");
        for i in 0..n {
            write!(setup, " s{i}").unwrap();
        }
        setup.push_str(
            ")) (define a (make-enumeration keys)) (define b (make-enumeration (reverse keys))) (define build (enum-set-constructor b))",
        );
        vm.eval(&setup).unwrap();
        let strip = format!("(= (vector-length (syntax->datum data)) {n})");
        let list = format!("(= (length (enum-set->list a)) {n})");
        let cases = [
            ("build", "(enum-set-member? 's0 (build keys))"),
            ("strip", strip.as_str()),
            ("list", list.as_str()),
            (
                "complement",
                "(not (enum-set-member? 's0 (enum-set-complement a)))",
            ),
            ("subset", "(enum-set-subset? a b)"),
            (
                "projection",
                "(enum-set-member? 's0 (enum-set-projection a b))",
            ),
        ];
        for round in 0..=5 {
            for (kind, source) in cases {
                vm.try_collect_garbage().unwrap();
                measure(&mut vm, n, kind, source, round);
            }
        }
    }
}
