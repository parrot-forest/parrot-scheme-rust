#![cfg(feature = "test-support")]

use parrot_scheme_rust::{ErrorKind, Limits, Vm};

#[test]
fn define_enumeration_context_failure_is_resource_and_same_vm_retries_cleanly() {
    let _guard = parrot_scheme_rust::test_support::lock();
    let mut vm = Vm::new(Limits::default()).expect("VM setup must succeed");
    let source = "(import (rnrs)) (define-enumeration color (red green) colors) 42";

    parrot_scheme_rust::test_support::fail_next_enumeration_context_arc();
    let failure = vm
        .eval(source)
        .expect_err("define-enumeration context publication must be refused");
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert_eq!(
        failure.message,
        "Enumeration definition context allocation failed"
    );

    let retry = vm
        .eval(source)
        .expect("the same VM must retry after one-shot publication refusal");
    assert_eq!(retry.values, ["42"]);
}
