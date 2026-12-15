use crate::{
    Cancellation, Datum, ErrorKind, Number, Result, Vm,
    heap::{Object, Value},
};
use alloc::{vec, vec::Vec};
use core::sync::atomic::Ordering;

fn interrupted<T>(vm: &mut Vm, operation: impl FnOnce(&mut Vm) -> Result<T>) {
    let (token, polls) = Cancellation::after_polls(40);
    vm.cancellation = token;
    let error = match operation(vm) {
        Err(error) => error,
        Ok(_) => panic!("operation completed before cancellation"),
    };
    assert_eq!(error.kind, ErrorKind::Cancelled, "{error:?}");
    assert_eq!(polls.0.load(Ordering::SeqCst), 40);
    vm.cancellation = Cancellation::default();
    vm.charge_work(0).unwrap();
}

fn list(vm: &mut Vm) -> Value {
    let one = vm.num(Number::integer(1)).unwrap();
    vm.list(&vec![one; 1000], Value::Nil, true).unwrap()
}

#[test]
fn list_construction_and_traversal_cancel_inside_loops_preserving_existing_cells() {
    let mut vm = Vm::default();
    let data = list(&mut vm);
    interrupted(&mut vm, |vm| vm.elements(&data));
    interrupted(&mut vm, |vm| {
        vm.list(&vec![Value::Boolean(true); 1000], Value::Nil, true)
    });
    assert_eq!(vm.elements(&data).unwrap().len(), 1000);
}

#[test]
fn list_predicate_preserves_cancellation_and_recovers() {
    let mut vm = Vm::default();
    let data = list(&mut vm);
    interrupted(&mut vm, |vm| {
        crate::primitives::call(vm, "list?", vec![data.clone()])
    });
    assert_eq!(
        vm.eval("(import (rnrs) (rnrs mutable-pairs)) (let ((x (list 1 2))) (list (list? x) (list? '(1 . 2)) (list? 1) (begin (set-cdr! (cdr x) x) (list? x))))")
            .unwrap().values,
        ["(#t #f #f #f)"]
    );
}

#[test]
fn list_predicate_preserves_work_budget_failure_without_modifying_cells() {
    let mut vm = Vm::default();
    let data = list(&mut vm);
    let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
        allocation_bytes: 1_000_000,
        source_bytes: 0,
        snapshot_bytes: 0,
        work_units: 40,
    })
    .unwrap();
    vm.attach_budget(Some(budget.clone()));
    let error = match crate::primitives::call(&mut vm, "list?", vec![data.clone()]) {
        Err(error) => error,
        Ok(_) => panic!("list? swallowed the work budget error"),
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(budget.usage().work_units, 40);
    vm.attach_budget(None);
    assert_eq!(vm.elements(&data).unwrap().len(), 1000);
    assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
}

#[test]
fn list_and_equality_workspaces_obey_allocation_budget_and_recover() {
    let mut vm = Vm::default();
    let data = list(&mut vm);
    let other = list(&mut vm);
    let vector = vm
        .heap
        .alloc(Object::Vector(
            vec![Value::Boolean(true); 1000].into(),
            true,
        ))
        .unwrap();
    let other_vector = vm
        .heap
        .alloc(Object::Vector(
            vec![Value::Boolean(true); 1000].into(),
            true,
        ))
        .unwrap();
    for name in ["elements", "equal-list", "equal-vector"] {
        let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 512,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: 100_000,
        })
        .unwrap();
        vm.attach_budget(Some(budget.clone()));
        let result = match name {
            "elements" => vm.elements(&data).map(|_| ()),
            "equal-list" => crate::primitives::equal(&vm, &data, &other).map(|_| ()),
            _ => crate::primitives::equal(&vm, &vector, &other_vector).map(|_| ()),
        };
        let error = result.expect_err(name);
        assert_eq!(error.kind, ErrorKind::Resource, "{name}: {error:?}");
        assert!(budget.usage().allocation_bytes <= 512);
        vm.attach_budget(None);
        assert_eq!(vm.elements(&data).unwrap().len(), 1000);
        assert!(crate::primitives::equal(&vm, &data, &other).unwrap());
        assert!(crate::primitives::equal(&vm, &vector, &other_vector).unwrap());
    }
}

#[test]
fn proper_list_intrinsic_limit_is_distinct_from_configurable_heap_capacity() {
    let mut vm = Vm::default();
    let data = vm
        .list(&vec![Value::Boolean(true); 1_048_577], Value::Nil, true)
        .unwrap();
    let error = match vm.elements(&data) {
        Err(error) => error,
        Ok(_) => panic!("proper-list accepted more than 1048576 elements"),
    };
    assert_eq!(error.kind, ErrorKind::Restriction);
    let predicate = crate::primitives::call(&mut vm, "list?", vec![data.clone()]).unwrap();
    let crate::primitives::Action::Return(result) = predicate else {
        panic!("list? did not return normally");
    };
    assert_eq!(result, [Value::Boolean(true)]);
    let Object::Pair(_, tail, _) = vm.heap.get(&data).unwrap() else {
        panic!("list traversal modified the original pair");
    };
    assert_eq!(vm.elements(tail).unwrap().len(), 1_048_576);
    let dotted = vm
        .list(&[Value::Boolean(true)], Value::Boolean(false), true)
        .unwrap();
    assert_eq!(vm.elements(&dotted).unwrap_err().kind, ErrorKind::Type);
}

#[test]
fn host_heap_capacity_remains_a_resource_error_with_a_scheme_handler() {
    let mut vm = Vm::new(crate::Limits {
        heap_bytes: 4 << 20,
        ..Default::default()
    })
    .unwrap();
    let program = "(import (rnrs)) (guard (c (else 'swallowed)) (make-vector 1048575 #f))";
    assert_eq!(vm.eval(program).unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(vm.eval("(import (rnrs)) (+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn printer_cancels_list_vector_bytes_string_and_escaped_symbol_loops() {
    let mut vm = Vm::default();
    let list = list(&mut vm);
    let vector = vm
        .heap
        .alloc(Object::Vector(
            vec![Value::Boolean(true); 1000].into(),
            true,
        ))
        .unwrap();
    let bytes = vm
        .heap
        .alloc(Object::Bytevector(vec![0; 1000], true))
        .unwrap();
    let string = vm
        .heap
        .alloc(Object::String(
            "\u{1f600}".repeat(1000).chars().collect(),
            true,
        ))
        .unwrap();
    let symbol = Value::Symbol("a b".repeat(1000).into());
    for value in [list, vector, bytes, string, symbol] {
        interrupted(&mut vm, |vm| vm.render(&value, false));
        assert!(!vm.render(&value, false).unwrap().is_empty());
    }
}

#[test]
fn equality_cancels_flat_and_nested_sequences_without_changing_results() {
    let mut vm = Vm::default();
    for datum in [
        Datum::list(vec![Datum::Number(Number::integer(1)); 1000]),
        Datum::Vector(vec![Datum::Boolean(true); 1000]),
        Datum::Bytevector(vec![0; 1000]),
        Datum::String("\u{1f600}".repeat(1000)),
    ] {
        let a = vm.import(&datum, true, 0).unwrap();
        let b = vm.import(&datum, true, 0).unwrap();
        interrupted(&mut vm, |vm| crate::primitives::equal(vm, &a, &b));
        assert!(crate::primitives::equal(&vm, &a, &b).unwrap());
    }
}

#[test]
fn string_vector_and_bytevector_conversion_mutation_and_comparison_cancel() {
    let mut vm = Vm::default();
    let text = vm
        .heap
        .alloc(Object::String(vec!['a'; 1000], true))
        .unwrap();
    let vector = vm
        .heap
        .alloc(Object::Vector(
            vec![Value::Boolean(true); 1000].into(),
            true,
        ))
        .unwrap();
    let bytes = vm
        .heap
        .alloc(Object::Bytevector(vec![0; 1000], true))
        .unwrap();
    let three = vm.num(Number::integer(3)).unwrap();
    for (name, args) in [
        ("string->list", vec![text.clone()]),
        ("string-fill!", vec![text.clone(), Value::Character('z')]),
        ("vector->list", vec![vector.clone()]),
        ("vector-fill!", vec![vector.clone(), Value::Boolean(false)]),
        ("bytevector-copy", vec![bytes.clone()]),
        ("bytevector-fill!", vec![bytes.clone(), three]),
        ("string=?", vec![text.clone(), text.clone()]),
    ] {
        interrupted(&mut vm, |vm| crate::primitives::call(vm, name, args));
    }
    assert!(
        matches!(vm.heap.get(&text).unwrap(), Object::String(chars, _) if chars.iter().all(|c| *c == 'a'))
    );
    assert!(
        matches!(vm.heap.get(&vector).unwrap(), Object::Vector(values, _) if values.iter().all(|v| *v == Value::Boolean(true)))
    );
    assert!(
        matches!(vm.heap.get(&bytes).unwrap(), Object::Bytevector(values, _) if values.iter().all(|b| *b == 0))
    );
}

#[test]
fn codec_ignore_utf16_utf32_and_encoding_cancel_inside_loops() {
    let mut vm = Vm::default();
    let malformed = vec![255; 1000];
    let tx = crate::codecs::Transcoder {
        codec: vm.codecs[1].clone(),
        kind: crate::codecs::Codec::Utf8,
        eol: crate::codecs::Eol::None,
        mode: crate::codecs::Mode::Ignore,
    };
    let mut at = 0;
    interrupted(&mut vm, |vm| {
        crate::codecs::next(vm, &malformed, &mut at, &tx, &mut Default::default())
    });
    assert_eq!(at, 39);
    let bytes = vm
        .heap
        .alloc(Object::Bytevector(vec![0; 4000], true))
        .unwrap();
    for name in ["utf16->string", "utf32->string"] {
        interrupted(&mut vm, |vm| {
            crate::bytevectors::call(vm, name, vec![bytes.clone(), Value::Symbol("big".into())])
        });
    }
    let text = vm
        .heap
        .alloc(Object::String(vec!['a'; 1000], true))
        .unwrap();
    let tx = vm.native_transcoder.clone();
    interrupted(&mut vm, |vm| {
        crate::codecs::call(vm, "string->bytevector", vec![text, tx])
    });
}

#[test]
fn hashtable_copy_keys_and_structural_hash_cancel_preserving_original_table() {
    let mut vm = Vm::default();
    let zero = vm.num(Number::integer(0)).unwrap();
    let table = crate::hashtables::call(
        &mut vm,
        "%make-table",
        vec![Value::Boolean(false), Value::Primitive("eq?"), zero],
    )
    .unwrap();
    for i in 0..200 {
        let version = vm.num(Number::integer(i)).unwrap();
        let index = vm.num(Number::integer(-1)).unwrap();
        let key = vm.num(Number::integer(i)).unwrap();
        crate::hashtables::call(
            &mut vm,
            "%table-set",
            vec![
                table.clone(),
                version,
                index,
                key.clone(),
                key,
                Value::Boolean(true),
            ],
        )
        .unwrap();
    }
    for name in ["hashtable-copy", "hashtable-keys"] {
        interrupted(&mut vm, |vm| {
            crate::hashtables::call(vm, name, vec![table.clone()])
        });
    }
    let bytes = vm
        .heap
        .alloc(Object::Bytevector(vec![0; 1000], true))
        .unwrap();
    interrupted(&mut vm, |vm| {
        crate::hashtables::call(vm, "equal-hash", vec![bytes])
    });
    let size = crate::hashtables::call(&mut vm, "hashtable-size", vec![table]).unwrap();
    assert_eq!(vm.number(&size).unwrap(), Number::integer(200));
}

#[test]
fn bit_field_reverse_polls_before_completing_the_field_and_cycles_keep_semantics() {
    let mut vm = Vm::default();
    let args = [3, 0, 65536]
        .into_iter()
        .map(|n| vm.num(Number::integer(n)).unwrap())
        .collect::<Vec<_>>();
    interrupted(&mut vm, |vm| {
        crate::integers::call(vm, "bitwise-reverse-bit-field", args)
    });
    assert_eq!(vm.eval("(import (rnrs)) (list (bitwise-reverse-bit-field 3 0 4) (bitwise-reverse-bit-field 63 0 7))").unwrap().values, ["(12 126)"]);
    let cycle = vm
        .heap
        .alloc(Object::Pair(Value::Boolean(true), Value::Nil, true))
        .unwrap();
    vm.heap
        .replace(
            &cycle,
            Object::Pair(Value::Boolean(true), cycle.clone(), true),
        )
        .unwrap();
    assert!(vm.elements(&cycle).is_err());
    assert!(crate::primitives::equal(&vm, &cycle, &cycle).unwrap());
}
