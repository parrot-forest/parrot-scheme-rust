use parrot_scheme_rust::{Limits, RunState, Vm};

const CASES: &[(&str, &str, u64)] = &[
    ("(length (apply append (copies 100 '(1 2))))", "200", 1541),
    ("(apply string=? (copies 100 \"same\"))", "#t", 1538),
    ("(apply symbol=? (copies 100 'same))", "#t", 1532),
    (
        "(guard (e (else 42)) (apply append (copies 100 'bad)))",
        "42",
        1554,
    ),
    ("(string-append \"a\" \"\" \"b\")", "\"ab\"", 5),
    ("(string-ci=? \"Straße\" \"STRASSE\")", "#t", 4),
    ("(apply string-append (copies 100 \"\"))", "\"\"", 1529),
    (
        "(begin (define (invoke . xs) (apply append xs)) (guard (e (else 42)) (apply invoke (copies 100 'bad))))",
        "42",
        1563,
    ),
    ("(eval 'x (environment '(receiver-init)))", "42", 16),
];

#[test]
fn primitive_receiver_keeps_reference_costs_and_results() {
    for (index, (source, expected, cost)) in CASES.iter().enumerate() {
        for slice in [1, 64] {
            let mut vm = Vm::new(Limits::default()).unwrap();
            vm.add_library_source_named(
                "receiver-init.sls",
                "(library (receiver-init) (export x) (import (rnrs)) (define x 42))",
            )
            .unwrap();
            vm.eval("(define (copies n x) (let loop ((n n) (xs '())) (if (= n 0) xs (loop (- n 1) (cons x xs)))))").unwrap();
            vm.start(source).unwrap();
            let result = loop {
                match vm.run_slice(slice).unwrap() {
                    RunState::Complete(result) => break result,
                    RunState::Yielded => (),
                    #[cfg(feature = "std")]
                    _ => panic!("unexpected asynchronous wait"),
                }
            };
            assert_eq!(result.values, [*expected], "case {index}, slice {slice}");
            assert_eq!(
                result.statistics.instructions, *cost,
                "case {index}, slice {slice}"
            );
        }
    }
}
