use parrot_scheme_rust::{Datum, HostType, NativeFunction, NativeLibrary, ValueKind, Vm};
use std::collections::BTreeMap;

#[test]
fn type_token_identity() {
    let first = HostType::<String>::new("example.node").unwrap();
    let second = HostType::<String>::new("example.node").unwrap();
    let value = first.wrap("private".into()).unwrap();
    assert!(first.accepts(&value));
    assert!(!second.accepts(&value));
    assert_eq!(first.unwrap(&value).unwrap(), "private");
    second.unwrap(&value).unwrap_err();
    let mut vm = Vm::default();
    let wrong = vm
        .import_value(&Datum::String("private".into()), false)
        .unwrap();
    vm.export_reference(&wrong).unwrap_err();
}
#[test]
fn invalid_names() {
    for name in ["", "Bad", "space name", "x>leak", &"x".repeat(65)] {
        assert!(HostType::<()>::new(name).is_err());
    }
}
#[test]
fn opaque_printing() {
    struct Private;
    impl std::fmt::Debug for Private {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            panic!("payload leaked")
        }
    }
    let reference = HostType::new("example.resource")
        .unwrap()
        .wrap(Private)
        .unwrap();
    let mut vm = Vm::default();
    let value = vm.import_reference(reference.clone()).unwrap();
    assert_eq!(vm.value_kind(&value).unwrap(), ValueKind::HostReference);
    assert_eq!(vm.write_value(&value).unwrap(), "#<host:example.resource>");
    assert_eq!(vm.export_reference(&value).unwrap(), reference);
    parrot_scheme_rust::read(&vm.write_value(&value).unwrap(), &Default::default()).unwrap_err();
}
#[test]
fn reference_equality() {
    let token = HostType::new("example.resource").unwrap();
    let a = token.wrap("same".to_string()).unwrap();
    let b = token.wrap("same".to_string()).unwrap();
    let mut vm = Vm::default();
    let first = vm.import_reference(a.clone()).unwrap();
    let same = vm.import_reference(a).unwrap();
    let second = vm.import_reference(b).unwrap();
    let text = vm
        .import_value(&Datum::String("same".into()), false)
        .unwrap();
    assert!(vm.value_eqv(&first, &first).unwrap());
    assert!(vm.value_eqv(&first, &same).unwrap());
    assert!(!vm.value_eqv(&first, &second).unwrap());
    assert!(!vm.value_eqv(&first, &text).unwrap());
    let compare = vm
        .eval("(lambda (a b) (list (eqv? a b) (equal? a b)))")
        .unwrap();
    assert_eq!(
        vm.call_value(&compare.objects[0], &[first.clone(), same])
            .unwrap()
            .values,
        ["(#t #t)"]
    );
    assert_eq!(
        vm.call_value(&compare.objects[0], &[first.clone(), second])
            .unwrap()
            .values,
        ["(#f #f)"]
    );
    assert_eq!(
        vm.call_value(&compare.objects[0], &[first, text])
            .unwrap()
            .values,
        ["(#f #f)"]
    );
}
#[test]
fn references_cross_vm_calls() {
    let token = HostType::new("example.resource").unwrap();
    let first = token.wrap("same".to_string()).unwrap();
    let second = token.wrap("same".to_string()).unwrap();
    let mut vm = Vm::default();
    vm.add_native_library(
        NativeLibrary::new(
            "probe references",
            vec![1],
            BTreeMap::from([
                (
                    "first".into(),
                    NativeFunction::new(0, 0, move |ctx, _| {
                        Ok(vec![ctx.import_reference(first.clone())?])
                    })
                    .unwrap(),
                ),
                (
                    "second".into(),
                    NativeFunction::new(0, 0, move |ctx, _| {
                        Ok(vec![ctx.import_reference(second.clone())?])
                    })
                    .unwrap(),
                ),
            ]),
        )
        .unwrap(),
    )
    .unwrap();
    let program = "(import (rnrs) (probe references)) (let* ((a (first)) (b (second)) (h (make-eq-hashtable))) (hashtable-set! h a 42) (list (eq? a a) (eqv? a b) (equal? a b) (procedure? a) (record? a) (vector? a) (hashtable-ref h a #f) (hashtable-ref h b #f) (call-with-values (lambda () (values a b)) list)))";
    assert_eq!(
        vm.eval(program).unwrap().values,
        ["(#t #f #f #f #f #f 42 #f (#<host:example.resource> #<host:example.resource>))"]
    );
    assert_eq!(vm.eval("(import (rnrs) (probe references)) (let ((h (make-eq-hashtable))) (hashtable-set! h (first) 42) (hashtable-ref h (first) #f))").unwrap().values,["42"]);
}
