use crate::{ErrorKind, RunState, Vm};

fn pending(vm: &Vm) -> bool {
    vm.native_work
        .as_ref()
        .is_some_and(|work| work.name() == "equal?")
}

fn reach(vm: &mut Vm, program: &str) {
    vm.start(program).unwrap();
    for _ in 0..10000 {
        if pending(vm) {
            return;
        }
        assert!(
            matches!(vm.run_slice(1).unwrap(), RunState::Yielded),
            "equal? finished without yielding"
        );
    }
    panic!("equal? never reached");
}

#[test]
fn long_sequences_and_symbol_spellings_remain_live_between_slices() {
    let mut vm = Vm::default();
    for value in [
        "(make-vector 385 (list #t))",
        "(make-string 385 #\\x1f642)",
        "(make-bytevector 385 17)",
        "(string->symbol (make-string 8192 #\\a))",
    ] {
        reach(&mut vm, &alloc::format!("(equal? {value} {value})"));
        let mut slices = 0;
        loop {
            if pending(&vm) {
                vm.try_collect_garbage().unwrap();
                slices += 1;
            }
            if let RunState::Complete(v) = vm.run_slice(1).unwrap() {
                assert_eq!(v.values, ["#t"]);
                assert!(slices >= 2, "{value}");
                break;
            }
        }
    }
}

#[test]
fn cancellation_of_distinct_cycles_preserves_bindings_and_the_next_result() {
    let mut vm = Vm::default();
    vm.eval("(define (ring) (let ((v (make-vector 385 #t))) (vector-set! v 384 v) v)) (define left (ring)) (define right (ring)) (define answer 'old)").unwrap();
    let program = "(set! answer (equal? left right))";
    reach(&mut vm, program);
    vm.run_slice(1).unwrap();
    assert!(pending(&vm));
    vm.try_collect_garbage().unwrap();
    vm.cancel();
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(vm.eval("answer").unwrap().values, ["old"]);
    assert_eq!(vm.eval("(equal? left right)").unwrap().values, ["#t"]);
    assert_eq!(
        vm.eval("(vector-set! right 0 #f) (equal? left right)")
            .unwrap()
            .values,
        ["#f"]
    );
}

#[test]
fn vector_comparison_charges_pushes_before_visiting_in_reverse_order() {
    use crate::{
        ResourceLimits,
        heap::{Object, Value},
        resources::ResourceBudget,
    };
    use alloc::vec;
    let mut vm = Vm::default();
    let left = vm
        .heap
        .alloc(Object::Vector(vec![Value::Boolean(true); 3].into(), true))
        .unwrap();
    for (values, expected, work, allocation) in [
        ([true, true, true], true, 11, 352),
        ([true, true, false], false, 7, 224),
        ([false, true, true], false, 11, 352),
    ] {
        let right = vm
            .heap
            .alloc(Object::Vector(
                values
                    .into_iter()
                    .map(Value::Boolean)
                    .collect::<alloc::vec::Vec<_>>()
                    .into(),
                true,
            ))
            .unwrap();
        let budget = ResourceBudget::new(ResourceLimits::default()).unwrap();
        vm.attach_budget(Some(budget.clone()));
        assert_eq!(super::equal(&vm, &left, &right).unwrap(), expected);
        assert_eq!(
            (budget.usage().work_units, budget.usage().allocation_bytes),
            (work, allocation + 2 * 64)
        );
        vm.attach_budget(None);
    }
}
