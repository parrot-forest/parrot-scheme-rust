use parrot_scheme_rust::{Limits, RunState, Vm};

const PROGRAMS: &[(&str, &str, u64)] = &[
    ("(+ 1 2)", "3", 4),
    ("(apply + '(1 2 3))", "6", 4),
    ("(call-with-values (lambda () (values 1 2 3)) +)", "6", 10),
    ("(call/cc (lambda (k) (k 42)))", "42", 6),
    (
        "(begin (define n 0) (dynamic-wind (lambda () (set! n (+ n 1))) (lambda () (set! n (+ n 10))) (lambda () (set! n (+ n 100)))) n)",
        "111",
        32,
    ),
    (
        "(with-exception-handler (lambda (e) 7) (lambda () (raise-continuable 42)))",
        "7",
        10,
    ),
    ("(guard (e (else 42)) (car 1))", "42", 28),
    (
        "(let loop ((n 1000)) (if (= n 0) 42 (apply loop (list (- n 1)))))",
        "42",
        14020,
    ),
    (
        "(begin (define p (condition-accessor (record-type-descriptor &message) condition-message)) (p (make-message-condition \"kept\")))",
        "\"kept\"",
        12,
    ),
];

#[test]
fn invocation_successor_keeps_reference_costs_and_results() {
    for (index, (program, expected, instructions)) in PROGRAMS.iter().enumerate() {
        for slice in [1, 64] {
            let mut vm = Vm::new(Limits::default()).unwrap();
            vm.start(program).unwrap();
            let result = loop {
                match vm.run_slice(slice).unwrap() {
                    RunState::Complete(result) => break result,
                    RunState::Yielded => (),
                    #[cfg(feature = "std")]
                    _ => panic!("unexpected asynchronous wait"),
                }
            };
            assert_eq!(result.values, [*expected], "program {index}, slice {slice}");
            assert_eq!(
                result.statistics.instructions, *instructions,
                "program {index}, slice {slice}"
            );
        }
    }
}
