use crate::{RunState, Vm};
use alloc::{format, string::String};
use core::fmt::Write;

fn reversed() -> Vm {
    let mut keys = String::new();
    for i in 0..97 {
        write!(keys, " s{i}").unwrap();
    }
    let mut vm = Vm::default();
    vm.eval(&format!(
        "(define a (make-enumeration '({keys})))
        (define b (make-enumeration (reverse '({keys}))))"
    ))
    .unwrap();
    vm
}

fn check(vm: &mut Vm, name: &str, program: &str, expected: &str, min: usize) {
    vm.start(program).unwrap();
    let mut seen = 0;
    for _ in 0..50000 {
        if vm.native_work.as_ref().is_some_and(|w| w.name() == name) {
            seen += 1;
            if seen == 1 || seen % 13 == 0 {
                vm.try_collect_garbage().unwrap();
            }
        }
        if let RunState::Complete(v) = vm.run_language_slice_for_test(1).unwrap() {
            assert_eq!(v.values, [expected]);
            assert!(seen >= min, "{name} yielded only {seen} times");
            return;
        }
    }
    panic!("did not finish {name}");
}

#[test]
fn reversed_universes_yield_inside_each_nested_search() {
    let mut vm = reversed();
    for name in ["enum-set-subset?", "enum-set=?", "enum-set-projection"] {
        let expr = if name == "enum-set-projection" {
            "(eq? 's96 (car (enum-set->list (enum-set-projection a b))))".into()
        } else {
            format!("({name} a b)")
        };
        check(&mut vm, name, &expr, "#t", 70);
    }
}

#[test]
fn one_long_symbol_yields_even_with_only_one_candidate() {
    let mut vm = Vm::default();
    let prefix = "z".repeat(4096);
    vm.eval(&format!(
        "(define a (make-enumeration '({prefix}a)))
                       (define b (make-enumeration '({prefix}b)))"
    ))
    .unwrap();
    check(
        &mut vm,
        "enum-set-subset?",
        "(enum-set-subset? a b)",
        "#f",
        2,
    );
}

#[test]
fn cancelling_mid_lookup_preserves_inputs_and_retries_on_same_vm() {
    let mut vm = reversed();
    for name in ["enum-set-subset?", "enum-set=?", "enum-set-projection"] {
        let source = if name == "enum-set-projection" {
            "(enum-set=? (enum-set-projection a b) b)".into()
        } else {
            format!("({name} a b)")
        };
        for pause in [1, 25, 70] {
            vm.start(&source).unwrap();
            let mut seen = 0;
            for _ in 0..5000 {
                assert!(matches!(
                    vm.run_language_slice_for_test(1).unwrap(),
                    RunState::Yielded
                ));
                if vm.native_work.as_ref().is_some_and(|w| w.name() == name) {
                    seen += 1;
                    if seen == pause {
                        break;
                    }
                }
            }
            assert_eq!(seen, pause);
            vm.try_collect_garbage().unwrap();
            vm.cancel();
            assert_eq!(
                vm.run_language_slice_for_test(1).unwrap_err().kind,
                crate::ErrorKind::Cancelled
            );
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval(&source).unwrap().values, ["#t"]);
        }
    }
}

#[test]
fn equality_checks_the_entire_universe_and_projection_preserves_target_order() {
    let mut vm = Vm::default();
    let code = "(define a (make-enumeration '(a b c)))
        (define b (make-enumeration '(c x b a)))
        (define e (make-enumeration '()))
        (define p ((enum-set-constructor a) '(a c)))
        (define q ((enum-set-constructor b) '(c a)))
        (list (enum-set-subset? p q) (enum-set-subset? q p) (enum-set=? p q)
              (enum-set=? e e) (enum-set-subset? e p)
              (enum-set->list (enum-set-projection p b))
              (enum-set->list (enum-set-projection e b))
              (enum-set->list (enum-set-projection p e))
              (enum-set->list (enum-set-projection p p)))";
    assert_eq!(
        vm.eval(code).unwrap().values,
        ["(#t #f #f #t #t (c a) () () (a c))"]
    );
}

#[test]
fn search_resumes_without_recharging_an_outer_slot_or_symbol_header() {
    use crate::{
        ResourceLimits,
        heap::{Object, Value},
        resources::ResourceBudget,
    };
    use alloc::vec;
    let mut vm = Vm::default();
    let mut input = || {
        let names = vec![Value::Symbol("x".repeat(4097).as_str().into())];
        let universe = vm.heap.alloc(Object::Vector(names.into(), false)).unwrap();
        vm.heap
            .alloc(Object::Enumeration {
                universe,
                members: vec![true],
            })
            .unwrap()
    };
    let args = [input(), input()];
    for name in ["enum-set-subset?", "enum-set=?", "enum-set-projection"] {
        for units in [130, 131] {
            vm.attach_budget(Some(
                ResourceBudget::new(ResourceLimits {
                    work_units: units,
                    allocation_bytes: 8192,
                    source_bytes: 0,
                    snapshot_bytes: 0,
                })
                .unwrap(),
            ));
            let mut work = super::Search::new(&vm, name, &args).unwrap();
            for consumed in [66, 130] {
                assert!(work.advance(&mut vm).unwrap().is_none());
                assert_eq!(vm.resources().work_units, consumed);
            }
            let outcome = work.advance(&mut vm);
            if units == 130 {
                assert_eq!(outcome.unwrap_err().kind, crate::ErrorKind::Resource);
            } else {
                let value = outcome.unwrap().unwrap();
                if name == "enum-set-projection" {
                    assert_eq!(super::set(&vm, &value).unwrap().1, [true]);
                } else {
                    assert_eq!(value, Value::Boolean(true));
                }
                assert_eq!(vm.resources().work_units, 131);
            }
        }
    }
}

#[test]
fn constructor_yields_and_preserves_order_during_gc() {
    let mut vm = reversed();
    vm.eval("(define build (enum-set-constructor b)) (define keys (enum-set->list a))")
        .unwrap();
    check(
        &mut vm,
        "%enum-create",
        "(enum-set=? b (build keys))",
        "#t",
        72,
    );
    check(
        &mut vm,
        "%enum-create",
        "(enum-set->list (build '(s0 s96 s0)))",
        "(s96 s0)",
        2,
    );
    assert_eq!(
        vm.eval("(enum-set->list (build '()))").unwrap().values,
        ["()"]
    );
}

#[test]
fn constructor_cancels_before_publish_and_reuses_vm() {
    let mut vm = reversed();
    vm.eval("(define build (enum-set-constructor b)) (define keys (enum-set->list a)) (define saved 'old)").unwrap();
    let source = "(set! saved (build keys))";
    for target in [1, 3, 5, 29, 70] {
        vm.start(source).unwrap();
        let mut count = 0;
        for _ in 0..5000 {
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
            if vm
                .native_work
                .as_ref()
                .is_some_and(|w| w.name() == "%enum-create")
            {
                count += 1;
                if count == target {
                    break;
                }
            }
        }
        assert_eq!(target, count);
        vm.try_collect_garbage().unwrap();
        vm.cancel();
        assert_eq!(
            vm.run_language_slice_for_test(1).unwrap_err().kind,
            crate::ErrorKind::Cancelled
        );
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("saved").unwrap().values, ["old"]);
        vm.eval(source).unwrap();
        assert_eq!(vm.eval("(enum-set=? saved b)").unwrap().values, ["#t"]);
        vm.eval("(set! saved 'old)").unwrap();
    }
}

#[test]
fn constructor_checks_shape_then_type_before_membership() {
    let mut vm = reversed();
    vm.eval("(define build (enum-set-constructor a))").unwrap();
    for (input, message) in [
        ("'(bad 0 . x)", "Expected proper symbol list"),
        ("'(bad 0)", "Expected symbol in enumeration list"),
        ("'(bad)", "Symbol outside enumeration universe"),
        (
            "(let ((xs (list 'bad 0))) (set-cdr! (cdr xs) xs) xs)",
            "Expected proper symbol list",
        ),
    ] {
        let err = vm.eval(&format!("(build {input})")).unwrap_err();
        assert_eq!(err.kind, crate::ErrorKind::Assertion);
        assert_eq!(err.message, message);
    }
}

#[test]
fn constructor_yields_within_long_symbols() {
    let mut vm = Vm::default();
    let prefix = "z".repeat(4096);
    vm.eval(&format!(
        "(define build (enum-set-constructor (make-enumeration '({prefix}a {prefix}b))))"
    ))
    .unwrap();
    check(
        &mut vm,
        "%enum-create",
        &format!("(= 1 (length (enum-set->list (build '({prefix}b)))))"),
        "#t",
        3,
    );
}
