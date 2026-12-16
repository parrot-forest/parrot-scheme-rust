#![allow(dead_code)]
include!("heap_allocation_probe.rs");

use parrot_scheme_rust::page_probe;

fn exercise_table(name: &str, role: usize, ordinal: usize, persistent: bool, input: &str) -> usize {
    let mut vm = Vm::default();
    vm.eval("(define saved 41)").unwrap();
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    page_probe::TARGET.store(role, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm.eval(input);
    ACTIVE.store(false, Ordering::Relaxed);
    page_probe::TARGET.store(0, Ordering::Relaxed);
    let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert_eq!(page_probe::SITE.load(Ordering::Relaxed), 0);
    if ordinal == 0 {
        assert!(count > 0, "missing {name}");
        assert_eq!(result.unwrap().values, ["42"]);
        return count;
    }
    assert!(
        FAILED_BYTES.load(Ordering::Relaxed) != 0,
        "{name} {ordinal}"
    );
    assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("saved").unwrap().values, ["41"]);
    assert_eq!(vm.eval(input).unwrap().values, ["42"]);
    count
}

fn main() {
    limit_injection_to_current_thread();
    let words = |prefix: &str| {
        (0..65)
            .rev()
            .map(|n| format!("{prefix}{n:03}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let literals = words("lit");
    let names = words("var");
    let values = words("item");
    let wide = format!(
        "(syntax-case #'({literals} {values}) ({literals})
           (({literals} {names}) (+ saved 1)) (_ #f))"
    );
    let rule = format!(
        "(let-syntax ((m (syntax-rules ({literals})
            ((_ {literals} {names}) (+ saved 1)))))
          (m {literals} {values}))"
    );
    let repeated = "(let-syntax ((m (syntax-rules () ((_ x ...) (+ x ...))))) (m 20 22))";
    let lexical = "(let ((n 40)) (let-syntax ((m (syntax-rules (z)
        ((_ z x) (let ((tmp n)) (+ tmp x)))))) (m z 2)))";
    for (role, name, program) in [
        (1, "dimensions", wide.as_str()),
        (2, "literals", wide.as_str()),
        (
            3,
            "keys",
            "(syntax-case #'(a 1) (a) ((a x) (+ saved 1)) (_ #f))",
        ),
        (4, "rule_dimensions", rule.as_str()),
        (5, "rule_literals", rule.as_str()),
        (6, "definitions", lexical),
        (7, "references", lexical),
        (8, "contexts", lexical),
        (9, "introduced", lexical),
        (10, "single_capture", repeated),
        (11, "repeated_table", repeated),
        (12, "many_capture", repeated),
        (13, "rule_keys", lexical),
    ] {
        let count = exercise_table(name, role, 0, false, program);
        for index in 1..=count {
            exercise_table(name, role, index, false, program);
            exercise_table(name, role, index, true, program);
        }
        println!("{name} calls={count} refusals={} gc=ok retry=ok", count * 2);
    }
}
