use crate::{
    ErrorKind, Number, ResourceLimits, Vm,
    heap::{Object, Value},
    resources::ResourceBudget,
};
use alloc::{boxed::Box, vec};
use num_bigint::BigInt;
use num_rational::BigRational;

fn wide() -> Number {
    Number::Exact(BigRational::new((BigInt::from(1u8) << 10000) + 1, 3.into()))
}

#[test]
fn fixnum_folds_need_only_the_result_allocation() {
    let mut vm = Vm::default();
    let input = vm.num(Number::integer(-3)).unwrap();
    let mut failed = vec![];
    for op in [
        "fx=?", "fx<?", "fx>?", "fx<=?", "fx>=?", "fxmin", "fxmax", "fxand", "fxior", "fxxor",
    ] {
        let args = vec![input.clone(); 4096];
        attach(&mut vm, 512, 100_000);
        if crate::integers::call(&mut vm, op, args).is_err() {
            failed.push(op);
        }
        vm.attach_budget(None);
        let args = vec![input.clone(); 4096];
        attach(&mut vm, 512, 64);
        assert!(
            matches!(crate::integers::call(&mut vm, op, args), Err(e) if e.kind == ErrorKind::Resource)
        );
        vm.attach_budget(None);
    }
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    assert!(
        failed.is_empty(),
        "fixnum operand copies exceed allowance: {failed:?}"
    );
}

#[test]
fn wide_flonum_calls_observe_work_limits_and_check_the_last_operand() {
    let mut vm = Vm::default();
    let a = vm.num(Number::Inexact(1.0)).unwrap();
    let b = vm.num(Number::Inexact(2.0)).unwrap();
    let mut bypassed = vec![];
    for name in [
        "fl+", "fl-", "fl*", "fl/", "flmin", "flmax", "fl=?", "fl<?", "fl>?", "fl<=?", "fl>=?",
    ] {
        let args = vec![a.clone(); 4096];
        attach(&mut vm, 1 << 20, 64);
        let result = crate::flonums::call(&mut vm, name, args);
        if !matches!(result, Err(e) if e.kind == ErrorKind::Resource && e.message.contains("Work"))
        {
            bypassed.push(name);
        }
        vm.attach_budget(None);
        let args = vec![a.clone(), b.clone(), a.clone(), Value::Boolean(false)];
        assert!(
            matches!(crate::flonums::call(&mut vm, name, args), Err(e) if e.kind == ErrorKind::Assertion)
        );
    }
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    assert!(bypassed.is_empty(), "unmetered wide calls: {bypassed:?}");
}

#[test]
fn variadic_comparisons_validate_every_operand_within_the_work_limit() {
    let mut vm = Vm::default();
    let one = vm.num(Number::integer(1)).unwrap();
    let two = vm.num(Number::integer(2)).unwrap();
    let mut unbounded = vec![];
    for name in [
        "char=?", "char<?", "char>?", "char<=?", "char>=?", "=", "<", ">", "<=", ">=",
    ] {
        let (lo, hi) = if name.starts_with("char") {
            (Value::Character('a'), Value::Character('z'))
        } else {
            (one.clone(), two.clone())
        };
        let mut args = vec![lo.clone(); 4096];
        // Make the first comparison false so only full operand validation can exhaust work.
        if name.contains('<') {
            args[0] = hi;
        } else {
            args[1] = hi;
        }
        attach(&mut vm, 1 << 20, 64);
        let result = crate::primitives::call(&mut vm, name, args);
        if !matches!(result, Err(e) if e.kind == ErrorKind::Resource && e.message.contains("Work"))
        {
            unbounded.push(name);
        }
        vm.attach_budget(None);
        let args = vec![lo.clone(), lo, Value::Boolean(false)];
        let expected = if name == "=" {
            ErrorKind::Assertion
        } else {
            ErrorKind::Type
        };
        assert!(matches!(crate::primitives::call(&mut vm, name, args), Err(e) if e.kind==expected));
    }
    assert!(
        unbounded.is_empty(),
        "work budget was bypassed by {unbounded:?}"
    );
}

#[test]
fn constructing_character_and_octet_sequences_charges_conversion_work() {
    let mut vm = Vm::default();
    let chars = vec![Value::Character('中'); 512];
    let octet = vm.num(Number::integer(255)).unwrap();
    let char_list = vm.list(&chars, Value::Nil, true).unwrap();
    let byte_list = vm.list(&vec![octet; 512], Value::Nil, true).unwrap();
    for (name, args, limit) in [
        ("string", chars, 8),
        ("list->string", vec![char_list], 520),
        ("u8-list->bytevector", vec![byte_list], 520),
    ] {
        attach(&mut vm, 1 << 20, limit);
        let live = vm.heap.live;
        let result = crate::primitives::call(&mut vm, name, args);
        assert!(
            matches!(result, Err(e) if e.kind == ErrorKind::Resource && e.message.contains("Work")),
            "{name}"
        );
        assert_eq!(vm.heap.live, live);
        vm.attach_budget(None);
    }
}
fn attach(vm: &mut Vm, allocation: u64, work: u64) {
    vm.attach_budget(Some(
        ResourceBudget::new(ResourceLimits {
            allocation_bytes: allocation,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: work,
        })
        .unwrap(),
    ));
}

#[test]
fn apply_reuses_the_owned_operand_buffer_and_preserves_argument_order() {
    let mut vm = Vm::default();
    let tail = vm.list(&[Value::Character('z')], Value::Nil, true).unwrap();
    let mut operands = vec![
        Value::Primitive("list"),
        Value::Character('a'),
        Value::Character('b'),
        tail,
    ];
    operands.reserve(4);
    let input = operands.as_ptr();
    let Ok(crate::primitives::Action::Apply(proc, args)) =
        crate::primitives::call(&mut vm, "apply", operands)
    else {
        panic!("expected a tail transfer");
    };
    assert_eq!(proc, Value::Primitive("list"));
    assert_eq!(
        args,
        [
            Value::Character('a'),
            Value::Character('b'),
            Value::Character('z')
        ]
    );
    assert_eq!(args.as_ptr(), input);
}

#[test]
fn apply_fixed_operands_and_append_empty_inputs_use_the_work_budget() {
    let mut vm = Vm::default();
    let mut apply = vec![Value::Boolean(true); 4096];
    apply[0] = Value::Primitive("list");
    apply.push(Value::Nil);
    for (name, args) in [("apply", apply), ("append", vec![Value::Nil; 4096])] {
        attach(&mut vm, 65536, 8);
        let live = vm.heap.live;
        assert!(
            matches!(crate::primitives::call(&mut vm, name, args), Err(e) if e.kind==ErrorKind::Resource),
            "{name}"
        );
        assert_eq!(vm.heap.live, live);
        vm.attach_budget(None);
    }
}

#[test]
fn string_workspace_copies_charge_only_the_requested_range_and_return_mutable_text() {
    let mut vm = Vm::default();
    let src = vm
        .heap
        .alloc(Object::String(vec!['中'; 4096], false))
        .unwrap();
    let zero = vm.num(Number::integer(0)).unwrap();
    let one = vm.num(Number::integer(1)).unwrap();
    let end = vm.num(Number::integer(4096)).unwrap();
    for (name, args) in [
        ("substring", vec![src.clone(), zero.clone(), end]),
        ("string-copy", vec![src.clone()]),
    ] {
        attach(&mut vm, 65536, 8);
        let live = vm.heap.live;
        let result = crate::primitives::call(&mut vm, name, args);
        assert!(
            matches!(result,Err(e) if e.kind==ErrorKind::Resource),
            "{name}"
        );
        assert_eq!(vm.heap.live, live);
    }
    attach(&mut vm, 256, 8);
    let Ok(crate::primitives::Action::Return(values)) =
        crate::primitives::call(&mut vm, "substring", vec![src, zero, one])
    else {
        panic!("substring failed")
    };
    assert!(matches!(vm.heap.get(&values[0]),Ok(Object::String(s,true)) if s.as_slice()==['中']));
}

#[test]
fn string_workspace_empty_arguments_use_work_and_all_comparison_operands_are_checked() {
    let mut vm = Vm::default();
    let empty = vm.heap.alloc(Object::String(vec![], false)).unwrap();
    for name in [
        "string-append",
        "string=?",
        "string<?",
        "string<=?",
        "string>?",
        "string>=?",
    ] {
        attach(&mut vm, 65536, 8);
        let result = crate::primitives::call(&mut vm, name, vec![empty.clone(); 256]);
        assert!(
            matches!(result,Err(e) if e.kind==ErrorKind::Resource),
            "{name}"
        );
    }
    attach(&mut vm, 65536, 65536);
    let result =
        crate::primitives::call(&mut vm, "string<?", vec![empty.clone(), empty, Value::Nil]);
    assert!(matches!(result,Err(e) if e.kind==ErrorKind::Type));
}

#[test]
fn numeric_input_text_charges_work_for_long_nonnumeric_strings() {
    let mut vm = Vm::default();
    let text = vm
        .heap
        .alloc(Object::String(vec!['中'; 4096], true))
        .unwrap();
    let live = vm.heap.live;
    attach(&mut vm, 1 << 20, 8);
    let result = crate::primitives::call(&mut vm, "string->number", vec![text.clone()]);
    assert!(
        matches!(result, Err(e) if e.kind == ErrorKind::Resource && e.message.contains("Work"))
    );
    assert_eq!(vm.heap.live, live);
    attach(&mut vm, 1 << 20, 1 << 20);
    let result = crate::primitives::call(&mut vm, "string->number", vec![text]);
    assert!(
        matches!(result, Ok(crate::primitives::Action::Return(v)) if v == [Value::Boolean(false)])
    );
}

#[test]
fn numeric_input_text_reserves_the_utf8_buffer_separately_from_the_parser() {
    for c in ['x', '中', '𐀀'] {
        let mut vm = Vm::default();
        let text = vm.heap.alloc(Object::String(vec![c; 256], false)).unwrap();
        let bytes = (256 * c.len_utf8()) as u64;
        let parser_bytes = 64 + 6 * bytes;
        attach(&mut vm, parser_bytes, 1 << 20);
        let result = crate::primitives::call(&mut vm, "string->number", vec![text.clone()]);
        assert!(
            matches!(result, Err(e) if e.kind == ErrorKind::Resource && e.message.contains("Allocation"))
        );
        attach(&mut vm, parser_bytes + 16 + bytes, 1 << 20);
        let result = crate::primitives::call(&mut vm, "string->number", vec![text]);
        assert!(
            matches!(result, Ok(crate::primitives::Action::Return(v)) if v == [Value::Boolean(false)])
        );
    }
}

#[test]
fn symbol_conversion_to_string_rejects_work_before_allocating_and_keeps_text_immutable() {
    let mut vm = Vm::default();
    let text = "a中𐀀".repeat(512);
    let input = Value::Symbol(text.as_str().into());
    let live = vm.heap.live;
    let convert = |vm: &mut Vm| crate::primitives::call(vm, "symbol->string", vec![input.clone()]);
    for (bytes, work) in [(65536, 8), (64, 65536)] {
        attach(&mut vm, bytes, work);
        assert!(matches!(convert(&mut vm), Err(e) if e.kind == ErrorKind::Resource));
        assert_eq!(vm.heap.live, live);
    }
    attach(&mut vm, 65536, 65536);
    let Ok(crate::primitives::Action::Return(v)) = convert(&mut vm) else {
        panic!("expected string")
    };
    assert!(
        matches!(vm.heap.get(&v[0]), Ok(Object::String(chars,false)) if chars.iter().copied().eq(text.chars()))
    );
}

#[test]
fn symbol_conversion_from_string_checks_both_budgets_and_owns_its_utf8_spelling() {
    let mut vm = Vm::default();
    let text = "a中𐀀".repeat(512);
    let input = vm
        .heap
        .alloc(Object::String(text.chars().collect(), true))
        .unwrap();
    let live = vm.heap.live;
    let convert = |vm: &mut Vm| crate::primitives::call(vm, "string->symbol", vec![input.clone()]);
    for (bytes, work) in [(64, 65536), (65536, 8)] {
        attach(&mut vm, bytes, work);
        assert!(matches!(convert(&mut vm), Err(e) if e.kind == ErrorKind::Resource));
        assert_eq!(vm.heap.live, live);
    }
    attach(&mut vm, 65536, 65536);
    let Ok(crate::primitives::Action::Return(v)) = convert(&mut vm) else {
        panic!("expected symbol")
    };
    let zero = vm.num(Number::integer(0)).unwrap();
    crate::primitives::call(
        &mut vm,
        "string-set!",
        vec![input, zero, Value::Character('z')],
    )
    .unwrap();
    assert!(matches!(&v[0], Value::Symbol(name) if name.as_ref()==text));
}

#[test]
fn symbol_comparisons_meter_separately_owned_long_names() {
    let mut vm = Vm::default();
    let make = || Value::Symbol("z".repeat(8192).as_str().into());
    let (a, b) = (make(), make());
    for name in ["eq?", "eqv?", "equal?", "symbol=?"] {
        let compare = |vm: &mut Vm| crate::primitives::call(vm, name, vec![a.clone(), b.clone()]);
        attach(&mut vm, 65536, 24);
        assert!(
            matches!(compare(&mut vm), Err(e) if e.kind==ErrorKind::Resource),
            "{name}"
        );
        attach(&mut vm, 65536, 4096);
        assert!(
            matches!(compare(&mut vm), Ok(crate::primitives::Action::Return(v)) if v==[Value::Boolean(true)]),
            "{name}"
        );
    }
}

#[test]
fn symbol_comparisons_stop_at_identity_length_or_first_different_chunk() {
    let mut vm = Vm::default();
    let a = Value::Symbol("a".repeat(8192).as_str().into());
    let short = Value::Symbol("a".into());
    let other = Value::Symbol(alloc::format!("b{}", "a".repeat(8191)).as_str().into());
    for name in ["eq?", "eqv?", "equal?", "symbol=?"] {
        for (v, expected) in [(&a, true), (&short, false), (&other, false)] {
            attach(&mut vm, 65536, 16);
            let result = crate::primitives::call(&mut vm, name, vec![a.clone(), v.clone()]);
            assert!(
                matches!(result, Ok(crate::primitives::Action::Return(v)) if v==[Value::Boolean(expected)]),
                "{name}"
            );
        }
    }
}

#[test]
fn symbol_comparisons_charge_even_when_all_variadic_arguments_share_one_name() {
    let mut vm = Vm::default();
    let value = Value::Symbol("x".into());
    attach(&mut vm, 65536, 32);
    let result = crate::primitives::call(&mut vm, "symbol=?", vec![value.clone(); 256]);
    assert!(matches!(result, Err(e) if e.kind==ErrorKind::Resource));
    attach(&mut vm, 65536, 4096);
    let result = crate::primitives::call(
        &mut vm,
        "symbol=?",
        vec![Value::Symbol("a".into()), value, Value::Nil],
    );
    assert!(matches!(result, Err(e) if e.kind==ErrorKind::Type));
}

#[test]
fn number_copy_reserves_allocation_before_cloning_bigint_storage() {
    let mut vm = Vm::default();
    let value = vm.num(wide()).unwrap();
    attach(&mut vm, 128, 1_000_000);
    let error = vm.number(&value).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(error.message.contains("Allocation"));
    assert_eq!(vm.resources().allocation_bytes, 0);
}

#[test]
fn number_copy_checks_work_before_cloning_bigint_storage() {
    let mut vm = Vm::default();
    let value = vm.num(wide()).unwrap();
    attach(&mut vm, 1 << 20, 1);
    let error = vm.number(&value).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(error.message.contains("Work"));
    assert_eq!(vm.resources(), Default::default());
}

#[test]
fn number_copy_checks_cancellation_without_consuming_budget() {
    let mut vm = Vm::default();
    let value = vm.num(wide()).unwrap();
    attach(&mut vm, 1 << 20, 1_000_000);
    vm.cancellation.cancel();
    assert_eq!(vm.number(&value).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(vm.resources(), Default::default());
}

#[test]
fn eqv_compares_distinct_large_numbers_under_the_work_budget() {
    let mut vm = Vm::default();
    let args = vec![vm.num(wide()).unwrap(), vm.num(wide()).unwrap()];
    attach(&mut vm, 1 << 20, 4);
    let error = crate::primitives::call(&mut vm, "eqv?", args)
        .err()
        .unwrap();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(error.message.contains("Work"));
}

#[test]
fn equal_nested_large_numbers_cannot_bypass_the_work_budget() {
    let mut vm = Vm::default();
    let a = vm.num(wide()).unwrap();
    let b = vm.num(wide()).unwrap();
    let args = vec![
        vm.heap.alloc(Object::Vector(vec![a].into(), true)).unwrap(),
        vm.heap.alloc(Object::Vector(vec![b].into(), true)).unwrap(),
    ];
    attach(&mut vm, 1 << 20, 16);
    let error = crate::primitives::call(&mut vm, "equal?", args)
        .err()
        .unwrap();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(error.message.contains("Work"));
}

#[test]
fn eqv_and_equal_observe_cancellation_even_for_identical_values() {
    for name in ["eqv?", "equal?"] {
        let mut vm = Vm::default();
        attach(&mut vm, 1 << 20, 1_000_000);
        vm.cancellation.cancel();
        let error = crate::primitives::call(&mut vm, name, vec![Value::Boolean(true); 2])
            .err()
            .unwrap();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(vm.resources(), Default::default());
    }
}

#[test]
fn numeric_predicates_borrow_storage_without_spending_allocation() {
    for name in [
        "number?",
        "complex?",
        "real?",
        "rational?",
        "integer?",
        "exact?",
        "inexact?",
        "fixnum?",
        "flonum?",
        "real-valued?",
        "rational-valued?",
        "integer-valued?",
    ] {
        let mut vm = Vm::default();
        let value = vm.num(wide()).unwrap();
        attach(&mut vm, 1, 1_000_000);
        vm.heap.budget.as_ref().unwrap().allocate(1).unwrap();
        crate::primitives::call(&mut vm, name, vec![value])
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(vm.resources().allocation_bytes, 1, "{name}");
    }
}

#[test]
fn predicates_keep_non_numeric_values_false_without_allocation() {
    for name in [
        "number?",
        "complex?",
        "real?",
        "rational?",
        "integer?",
        "fixnum?",
        "flonum?",
        "real-valued?",
        "rational-valued?",
        "integer-valued?",
    ] {
        let mut vm = Vm::default();
        attach(&mut vm, 1, 1_000_000);
        let result = crate::primitives::call(&mut vm, name, vec![Value::Boolean(true)]).unwrap();
        assert!(
            matches!(result, crate::primitives::Action::Return(values) if values == [Value::Boolean(false)]),
            "{name}"
        );
        assert_eq!(vm.resources().allocation_bytes, 0);
    }
}

#[test]
fn complex_predicates_do_not_copy_their_real_or_imaginary_parts() {
    let mut vm = Vm::default();
    let n = Number::Complex(Box::new((wide(), Number::Inexact(0.0))));
    let value = vm.num(n).unwrap();
    attach(&mut vm, 1, 1_000_000);
    for name in ["real-valued?", "rational-valued?", "integer-valued?"] {
        crate::primitives::call(&mut vm, name, vec![value.clone()]).unwrap();
    }
    assert_eq!(vm.resources().allocation_bytes, 0);
}

#[test]
fn owned_number_copies_accumulate_and_gc_does_not_refund_them() {
    let mut vm = Vm::default();
    let value = vm.num(wide()).unwrap();
    let root = vm.roots.keep(value.clone()).unwrap();
    attach(&mut vm, 32768, 1_000_000);
    let mut copies = 0;
    loop {
        match vm.number(&value) {
            Ok(_) => copies += 1,
            Err(error) => {
                assert_eq!(error.kind, ErrorKind::Resource);
                break;
            }
        }
        assert!(copies < 128, "number copies bypassed cumulative allocation");
        vm.collect_garbage();
    }
    assert!(copies > 0);
    assert_eq!(vm.roots.get(&root).unwrap(), value);
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}

#[test]
fn eqv_preserves_exactness_signed_zero_and_complex_semantics() {
    for (source, expected) in [
        (
            "(list (eqv? 1 1.0) (eqv? 0.0 -0.0) (eqv? 1/2 2/4) (eqv? 1+2i 1+2i))",
            "(#f #f #t #t)",
        ),
        (
            "(list (memv 2 '(1 2 3)) (assv 2 '((1 . a) (2 . b))))",
            "((2 3) (2 . b))",
        ),
        ("(case 2 ((1) 'a) ((2 3) 'b) (else 'c))", "b"),
        (
            "(let ((t (make-eqv-hashtable))) (hashtable-set! t 1 'exact) (hashtable-set! t 1.0 'inexact) (list (hashtable-ref t 1 #f) (hashtable-ref t 1.0 #f)))",
            "(exact inexact)",
        ),
    ] {
        assert_eq!(Vm::default().eval(source).unwrap().values, [expected]);
    }
}

#[test]
fn fixnum_parameter_validation_does_not_hide_budget_or_cancellation() {
    for cancelled in [false, true] {
        let mut vm = Vm::default();
        let args = vec![
            vm.num(Number::integer(1)).unwrap(),
            vm.num(Number::integer(2)).unwrap(),
        ];
        attach(&mut vm, 1, 1_000_000);
        if cancelled {
            vm.cancellation.cancel();
        }
        let error = crate::primitives::call(&mut vm, "fx+", args).err().unwrap();
        assert_eq!(
            error.kind,
            if cancelled {
                ErrorKind::Cancelled
            } else {
                ErrorKind::Resource
            }
        );
    }
}

#[test]
fn parameter_error_remapping_preserves_runtime_exit_kinds() {
    for kind in [
        ErrorKind::Resource,
        ErrorKind::Cancelled,
        ErrorKind::Fatal,
        ErrorKind::State,
        ErrorKind::Uncaught,
        ErrorKind::Verify,
        ErrorKind::Interrupted,
    ] {
        let error = crate::Error::new(kind, "original")
            .parameter_error(|| panic!("must retain runtime failure"));
        assert_eq!(error.kind, kind);
        assert_eq!(error.message, "original");
    }
    let error = crate::Error::new(ErrorKind::Type, "wrong kind")
        .parameter_error(|| crate::Error::new(ErrorKind::Io, "callback count"));
    assert_eq!(error.kind, ErrorKind::Io);
}

#[test]
fn eqv_of_distinct_exact_numbers_does_not_allocate_foreign_workspace() {
    let mut vm = Vm::default();
    let args = vec![vm.num(wide()).unwrap(), vm.num(wide()).unwrap()];
    attach(&mut vm, 1, 1_000_000);
    vm.heap.budget.as_ref().unwrap().allocate(1).unwrap();
    let result = crate::primitives::call(&mut vm, "eqv?", args).unwrap();
    assert!(
        matches!(result, crate::primitives::Action::Return(values) if values == [Value::Boolean(true)])
    );
    assert_eq!(vm.resources().allocation_bytes, 1);
}
