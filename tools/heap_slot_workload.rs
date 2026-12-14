//! Measure evaluation and explicit collection separately. Use in a single
//! process per build. Alternate the order of the two builds across rounds.
use parrot_scheme_rust::Vm;
use std::time::Instant;

fn main() {
    let mut vm = Vm::default();
    vm.eval(
        "(define (walk n result)
           (if (= n 0) result (walk (- n 1) (cons n result))))
         (define (reduce xs acc)
           (if (null? xs) acc (reduce (cdr xs) (+ acc (car xs)))))",
    )
    .unwrap();
    for n in [512, 8192, 32768] {
        let source = format!("(reduce (walk {n} '()) 0)");
        for round in 0..7 {
            let start = Instant::now();
            let result = vm.eval(&source).unwrap();
            let elapsed = start.elapsed().as_nanos();
            assert_eq!(result.values, [(n * (n + 1) / 2).to_string()]);
            let start = Instant::now();
            vm.try_collect_garbage().unwrap();
            let gc = start.elapsed().as_nanos();
            println!(
                "{n},{round},{},{elapsed},{gc}",
                result.statistics.instructions
            );
        }
    }
}
