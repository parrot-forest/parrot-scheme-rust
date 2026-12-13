use crate::{ErrorKind, RunState, Vm};
use alloc::{format, string::String};

fn enter(vm: &mut Vm, name: &str, program: &str) {
    vm.start(program).unwrap();
    for _ in 0..12_000 {
        if vm
            .native_work
            .as_ref()
            .is_some_and(|work| work.name() == name)
        {
            return;
        }
        if !matches!(
            vm.run_language_slice_for_test(1).unwrap(),
            RunState::Yielded
        ) {
            break;
        }
    }
    panic!("{name} finished before yielding a string comparison");
}

#[test]
fn long_unicode_prefix_yields_and_retains_both_operands() {
    for (name, expected) in [
        ("string=?", "#f"),
        ("string<?", "#t"),
        ("string>?", "#f"),
        ("string<=?", "#t"),
        ("string>=?", "#f"),
    ] {
        let mut vm = Vm::default();
        let program = format!(
            "({name} (string-append (make-string 385 #\\x1f600) \"a\") (string-append (make-string 385 #\\x1f600) \"b\"))"
        );
        enter(&mut vm, name, &program);
        for _ in 0..3 {
            vm.try_collect_garbage().unwrap();
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
            assert!(vm.native_work.as_ref().is_some_and(|w| w.name() == name));
        }
        vm.try_collect_garbage().unwrap();
        let RunState::Complete(result) = vm.run_language_slice_for_test(128).unwrap() else {
            panic!("comparison did not finish")
        };
        assert_eq!(result.values, [expected]);
    }
}

#[test]
fn cancelled_prefix_leaves_binding_unchanged_and_vm_reusable() {
    let mut vm = Vm::default();
    vm.eval("(define result 'old) (define s (make-string 513 #\\x))")
        .unwrap();
    let program = "(set! result (string=? s s))";
    enter(&mut vm, "string=?", program);
    vm.run_language_slice_for_test(1).unwrap();
    vm.cancel();
    assert_eq!(
        vm.run_language_slice_for_test(1).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("result").unwrap().values, ["old"]);
    assert_eq!(vm.eval("(string=? s s)").unwrap().values, ["#t"]);
}

#[test]
fn wide_empty_strings_yield_and_validate_late_type_errors() {
    let mut vm = Vm::default();
    let args = " \"\"".repeat(385);
    enter(&mut vm, "string<?", &format!("(string<?{args})"));
    let RunState::Complete(result) = vm.run_language_slice_for_test(128).unwrap() else {
        panic!("empty strings did not finish")
    };
    assert_eq!(result.values, ["#f"]);
    assert_eq!(
        vm.eval(&format!("(string<?{args} 0)")).unwrap_err().kind,
        ErrorKind::Type
    );
}

#[test]
fn prefix_boundaries_and_adjacent_pairs() {
    let mut vm = Vm::default();
    for n in [0, 1, 63, 64, 65, 127, 128, 129] {
        let prefix = "z".repeat(n);
        let mut source = String::from("(list ");
        for (name, suffix) in [("string<?", "a"), ("string>=?", ""), ("string=?", "b")] {
            source.push_str(&format!(
                "({name} \"{prefix}\" \"{prefix}{suffix}\" \"{prefix}{suffix}{suffix}\") "
            ));
        }
        source.push(')');
        assert_eq!(vm.eval(&source).unwrap().values, ["(#t #t #f)"]);
    }
}

#[test]
fn false_pair_still_charges_later_prefix_and_exact_budget_suffices() {
    use crate::{
        ResourceLimits,
        heap::{Object, Value},
        resources::ResourceBudget,
    };
    use alloc::vec;
    let mut vm = Vm::default();
    let high = vm.heap.alloc(Object::String(vec!['z'], false)).unwrap();
    let low = vm
        .heap
        .alloc(Object::String(vec!['a'; 193], false))
        .unwrap();
    // Three type checks, the first mismatching character, and a 193-character equal prefix.
    for limit in [196, 197] {
        let budget = ResourceBudget::new(ResourceLimits {
            work_units: limit,
            ..Default::default()
        })
        .unwrap();
        vm.attach_budget(Some(budget.clone()));
        let result = super::call(
            &mut vm,
            "string<?",
            vec![high.clone(), low.clone(), low.clone()],
        );
        if limit == 196 {
            assert!(matches!(result, Err(e) if e.kind == ErrorKind::Resource));
        } else {
            assert!(
                matches!(result, Ok(super::Action::Return(values)) if values == [Value::Boolean(false)])
            );
        }
        assert_eq!(budget.usage().work_units, limit);
        vm.attach_budget(None);
    }
}

#[test]
fn folded_streams_yield_across_expansions_and_keep_operands_alive() {
    for (name, expected) in [
        ("string-ci=?", "#f"),
        ("string-ci<?", "#t"),
        ("string-ci>?", "#f"),
        ("string-ci<=?", "#t"),
        ("string-ci>=?", "#f"),
    ] {
        let mut vm = Vm::default();
        let left = format!("{}a", "ßﬃ".repeat(128));
        let right = format!("{}B", "SSFFI".repeat(128));
        let program = format!("({name} \"{left}\" \"{right}\")");
        enter(&mut vm, name, &program);
        for _ in 0..3 {
            vm.try_collect_garbage().unwrap();
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
            assert!(vm.native_work.as_ref().is_some_and(|w| w.name() == name));
        }
        let RunState::Complete(result) = vm.run_language_slice_for_test(128).unwrap() else {
            panic!("folded comparison did not finish")
        };
        assert_eq!(result.values, [expected]);
    }
}

#[test]
fn folded_streams_cancel_and_resume_new_evaluation() {
    let mut vm = Vm::default();
    vm.eval("(define saved 'old) (define s (make-string 385 #\\x00df))")
        .unwrap();
    enter(&mut vm, "string-ci=?", "(set! saved (string-ci=? s s))");
    vm.cancel();
    assert_eq!(
        vm.run_language_slice_for_test(1).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("saved").unwrap().values, ["old"]);
    assert_eq!(vm.eval("(string-ci=? s s)").unwrap().values, ["#t"]);
}

#[test]
fn folded_streams_validate_late_operands_even_after_a_false_pair() {
    let mut vm = Vm::default();
    let args = " \"\"".repeat(256);
    let program = format!("(string-ci<? \"z\" \"a\"{args} '#())");
    enter(&mut vm, "string-ci<?", &program);
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.run_language_slice_for_test(128).unwrap_err().kind,
        ErrorKind::Assertion
    );
    assert_eq!(vm.eval("(list (string-ci=? \"ﬃßİ\" \"FFISSİ\" \"ffissİ\") (string-ci<? \"\" \"ß\" \"ßa\") (string-ci>? \"ßa\" \"SS\" \"\"))").unwrap().values, ["(#t #t #t)"]);
}

#[test]
fn folded_streams_preserve_per_operand_work_and_allocation_admission() {
    use crate::{
        ResourceLimits,
        heap::{Object, Value},
        resources::ResourceBudget,
    };
    use alloc::vec;
    let mut vm = Vm::default();
    let sharp_s = vm.heap.alloc(Object::String(vec!['ß'], false)).unwrap();
    let ss = vm.heap.alloc(Object::String(vec!['s'; 2], false)).unwrap();
    for (work, bytes, succeeds) in [(25, 704, false), (26, 703, false), (26, 704, true)] {
        let budget = ResourceBudget::new(ResourceLimits {
            work_units: work,
            allocation_bytes: bytes,
            source_bytes: 0,
            snapshot_bytes: 0,
        })
        .unwrap();
        vm.attach_budget(Some(budget.clone()));
        let result =
            crate::unicode::call(&mut vm, "string-ci=?", vec![sharp_s.clone(), ss.clone()]);
        if succeeds {
            assert!(
                matches!(result, Ok(super::Action::Return(values)) if values == [Value::Boolean(true)])
            );
            assert_eq!(budget.usage().work_units, work);
            assert_eq!(budget.usage().allocation_bytes, bytes);
        } else {
            assert!(matches!(result, Err(e) if e.kind == ErrorKind::Resource));
        }
        vm.attach_budget(None);
    }
}
