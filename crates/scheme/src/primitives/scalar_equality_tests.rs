use crate::{ErrorKind, RunState, Vm};
use alloc::vec;

#[test]
fn direct_symbol_comparison_preserves_work_charges_and_short_circuit() {
    use crate::{ResourceLimits, heap::Value, resources::ResourceBudget};
    use triomphe::Arc;
    let left: Arc<str> = "x".repeat(96).into();
    for (right, expected, units) in [
        (left.clone(), true, 3),
        (Arc::from("short"), false, 3),
        (Arc::from(left.as_ref()), true, 6),
        (Arc::from("y".repeat(96)), false, 4),
        (Arc::from(alloc::format!("{}y", "x".repeat(95))), false, 6),
    ] {
        let mut vm = Vm::default();
        let budget = ResourceBudget::new(ResourceLimits::default()).unwrap();
        vm.attach_budget(Some(budget.clone()));
        let result = super::call(
            &mut vm,
            "symbol=?",
            vec![
                Value::Symbol(left.clone().into()),
                Value::Symbol(right.into()),
            ],
        )
        .unwrap();
        assert!(
            matches!(result, super::Action::Return(ref xs) if xs == &[Value::Boolean(expected)])
        );
        assert_eq!(budget.usage().work_units, units);
    }
}

fn reach(vm: &mut Vm, name: &str, program: &str) {
    vm.start(program).unwrap();
    for _ in 0..300 {
        if vm
            .native_work
            .as_ref()
            .is_some_and(|work| work.name() == name)
        {
            return;
        }
        assert!(
            matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ),
            "{name} completed without yielding"
        );
    }
    panic!("no pending {name}");
}

#[test]
fn both_predicates_allow_cancellation_during_validation_and_retry() {
    for (name, value) in [("boolean=?", "#t"), ("symbol=?", "'a")] {
        let mut vm = Vm::default();
        vm.eval(&alloc::format!(
            "(define xs (vector->list (make-vector 385 {value}))) (define saved 'old)"
        ))
        .unwrap();
        let program = alloc::format!("(set! saved (apply {name} xs))");
        reach(&mut vm, name, &program);
        vm.run_language_slice_for_test(1).unwrap();
        vm.try_collect_garbage().unwrap();
        vm.cancel();
        assert_eq!(
            vm.run_language_slice_for_test(1).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(vm.eval("saved").unwrap().values, ["old"]);
        vm.eval(&program).unwrap();
        assert_eq!(vm.eval("saved").unwrap().values, ["#t"]);
    }
}

#[test]
fn distinct_long_symbol_spellings_yield_and_keep_utf8_byte_equality() {
    let mut vm = Vm::default();
    vm.eval(r"(define s (make-string 8192 #\x1f642)) (define a (string->symbol s)) (define b (string->symbol s)) (define saved 'old)").unwrap();
    let program = "(set! saved (symbol=? a b))";
    reach(&mut vm, "symbol=?", program);
    for _ in 0..4 {
        vm.try_collect_garbage().unwrap();
        assert!(matches!(
            vm.run_language_slice_for_test(1).unwrap(),
            RunState::Yielded
        ));
        assert!(
            vm.native_work
                .as_ref()
                .is_some_and(|work| work.name() == "symbol=?")
        );
    }
    vm.cancel();
    assert_eq!(
        vm.run_language_slice_for_test(1).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    assert_eq!(vm.eval("saved").unwrap().values, ["old"]);
    assert_eq!(vm.eval(r"(string-set! s 8191 #\x1f643) (list (symbol=? a b) (symbol=? a (string->symbol s)) (symbol=? a a))").unwrap().values, ["(#t #f #t)"]);
}

#[test]
fn late_invalid_argument_after_mismatch_survives_gc() {
    for (name, first, rest) in [("boolean=?", "#f", "#t"), ("symbol=?", "'b", "'a")] {
        let mut vm = Vm::default();
        vm.eval("(define saved 'old)").unwrap();
        let program = alloc::format!(
            "(set! saved (apply {name} {first} (append (vector->list (make-vector 385 {rest})) (list (vector 7)))))"
        );
        reach(&mut vm, name, &program);
        let err = loop {
            vm.try_collect_garbage().unwrap();
            match vm.run_language_slice_for_test(1) {
                Ok(RunState::Yielded) => (),
                Err(err) => break err,
                _ => panic!("invalid final argument accepted"),
            }
        };
        assert_eq!(err.kind, ErrorKind::Type);
        assert_eq!(vm.eval("saved").unwrap().values, ["old"]);
    }
}
