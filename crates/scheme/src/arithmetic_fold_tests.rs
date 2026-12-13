use super::*;
use crate::{ResourceLimits, RunState, resources::ResourceBudget};
use alloc::{format, string::String};

fn pending(source: &str, name: &str) -> Vm {
    let mut vm = Vm::default();
    vm.start(source).unwrap();
    for _ in 0..20000 {
        match vm.run_slice(1).unwrap() {
            RunState::Yielded => (),
            RunState::Complete(_) => {
                panic!("Long arithmetic completed without a yieldable state: {name}")
            }
            #[cfg(feature = "std")]
            RunState::Waiting { .. } => panic!("Unexpected waiting arithmetic"),
        }
        if vm
            .native_work
            .as_ref()
            .is_some_and(|work| work.name() == name)
        {
            return vm;
        }
    }
    panic!("Arithmetic state was never scheduled: {name}");
}
// Maintenance consumes scheduler slices without resetting or spending the work budget.
fn resource_failure(vm: &mut Vm) -> crate::Error {
    for _ in 0..1000 {
        match vm.run_slice(1) {
            Err(error) => return error,
            Ok(RunState::Yielded) => (),
            _ => panic!("arithmetic exceeded its cumulative work budget"),
        }
    }
    panic!("arithmetic did not reach its resource boundary");
}

fn finish(vm: &mut Vm) -> (String, usize) {
    for polls in 1..1000 {
        if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
            assert_eq!(result.values.len(), 1);
            return (result.values[0].clone(), polls);
        }
    }
    panic!("Arithmetic work did not complete");
}

#[test]
fn long_arithmetic_folds_yield_and_preserve_left_to_right_results() {
    for (op, expected) in [("+", "128"), ("-", "-126"), ("*", "1"), ("/", "1")] {
        let source = format!("(apply {op} (vector->list (make-vector 128 1)))");
        let mut vm = pending(&source, op);
        let (result, polls) = finish(&mut vm);
        assert_eq!(result, expected);
        assert!(polls >= 127, "{op}: {polls}");
    }
}

#[test]
fn cancellation_retires_long_arithmetic_and_preserves_owner_recovery() {
    for op in ["+", "-", "*", "/"] {
        let mut vm = pending(
            &format!("(apply {op} (vector->list (make-vector 128 1)))"),
            op,
        );
        assert!(matches!(vm.run_slice(3).unwrap(), RunState::Yielded));
        vm.cancellation.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        assert!(vm.native_work.is_none());
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }
}

#[test]
fn gc_between_arithmetic_polls_keeps_owned_operands() {
    let mut vm = pending("(apply + (vector->list (make-vector 128 1/3)))", "+");
    loop {
        vm.try_collect_garbage().unwrap();
        if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
            assert_eq!(result.values, ["128/3"]);
            break;
        }
    }
}

#[test]
fn folded_arithmetic_cannot_reset_the_cumulative_budget() {
    let mut vm = pending("(apply + (vector->list (make-vector 128 1)))", "+");
    vm.attach_budget(Some(
        ResourceBudget::new(ResourceLimits {
            allocation_bytes: 1 << 20,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: 1,
        })
        .unwrap(),
    ));
    assert_eq!(resource_failure(&mut vm).kind, ErrorKind::Resource);
    assert!(vm.native_work.is_none());
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}

#[test]
fn folded_arithmetic_matches_direct_calls_for_mixed_and_complex_numbers() {
    for (op, literal) in [("+", "1/3"), ("-", "0.1"), ("*", "1.0"), ("/", "1+1i")] {
        let mut scheduled = pending(
            &format!("(apply {op} (vector->list (make-vector 128 {literal})))"),
            op,
        );
        let actual = finish(&mut scheduled).0;
        let mut direct = Vm::default();
        let number = crate::read(literal, &crate::Limits::default())
            .unwrap()
            .remove(0);
        let root = direct.import_value(&number, true).unwrap();
        let value = direct.roots.get(&root).unwrap();
        let result = crate::primitives::call(&mut direct, op, alloc::vec![value; 128]).unwrap();
        let crate::primitives::Action::Return(values) = result else {
            panic!("Inactive direct call did not finish")
        };
        let expected = direct.export(&values[0]).unwrap();
        assert_eq!(actual, expected.write());
    }
}

#[test]
fn arithmetic_tail_diagnostics_keep_actual_operator_and_source() {
    let mut vm = pending(
        "(define (sum xs) (apply + xs)) (sum (vector->list (make-vector 128 1)))",
        "+",
    );
    vm.try_collect_garbage().unwrap();
    let event = vm.debug_event();
    assert!(event.operation.contains("CALL +"), "{}", event.operation);
    assert!(!event.source.name.is_empty());
    assert_eq!(finish(&mut vm).0, "128");
}

fn wide_division_program(negative_numerator: bool, negative_denominator: bool) -> String {
    use num_bigint::BigInt;
    let (mut a, mut b) = (BigInt::from(1), BigInt::from(1));
    for _ in 0..3200 {
        let next = &a + &b;
        a = b;
        b = next;
    }
    let n = &a * if negative_numerator { -84i32 } else { 84 };
    let d = &b * if negative_denominator { -84i32 } else { 84 };
    let sign = if negative_numerator == negative_denominator {
        ""
    } else {
        "-"
    };
    format!(
        "(let ((q (/ #x{} #x{}))) (and (= (numerator q) #x{sign}{}) (= (denominator q) #x{})))",
        n.to_str_radix(16),
        d.to_str_radix(16),
        a.to_str_radix(16),
        b.to_str_radix(16)
    )
}

#[test]
fn wide_integer_division_yields_inside_reduction_and_normalizes_signs() {
    for n in [false, true] {
        for d in [false, true] {
            let mut vm = pending(&wide_division_program(n, d), "/");
            assert!(matches!(vm.run_slice(4).unwrap(), RunState::Yielded));
            assert!(vm.native_work.as_ref().is_some_and(|w| w.name() == "/"));
            assert_eq!(finish(&mut vm).0, "#t");
        }
    }
}

#[test]
fn wide_integer_division_gc_cancellation_and_budget_recover_on_same_vm() {
    let source = wide_division_program(false, true);
    let mut vm = pending(&source, "/");
    assert!(matches!(vm.run_slice(4).unwrap(), RunState::Yielded));
    vm.try_collect_garbage().unwrap();
    assert_eq!(finish(&mut vm).0, "#t");
    let mut vm = pending(&source, "/");
    assert!(matches!(vm.run_slice(4).unwrap(), RunState::Yielded));
    vm.cancellation.cancel();
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
    assert!(vm.native_work.is_none());
    assert_eq!(vm.eval(&source).unwrap().values, ["#t"]);
    let mut vm = pending(&source, "/");
    vm.attach_budget(Some(
        ResourceBudget::new(ResourceLimits {
            allocation_bytes: 1 << 20,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: 1,
        })
        .unwrap(),
    ));
    assert_eq!(resource_failure(&mut vm).kind, ErrorKind::Resource);
    assert!(vm.native_work.is_none());
    assert_eq!(vm.eval(&source).unwrap().values, ["#t"]);
}

#[test]
fn small_calls_and_unary_identity_keep_the_existing_fast_path() {
    let mut vm = Vm::default();
    for (source, expected) in [
        ("(list (+) (*) (- 2) (/ 2))", "(0 1 -2 1/2)"),
        (
            "(let ((x 1.0)) (list (eq? x (+ x)) (eq? x (* x))))",
            "(#t #t)",
        ),
    ] {
        assert_eq!(vm.eval(source).unwrap().values, [expected]);
    }
    assert_eq!(
        vm.eval("(apply + (append (vector->list (make-vector 127 1)) (list #f)))")
            .unwrap_err()
            .kind,
        ErrorKind::Type
    );
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}
