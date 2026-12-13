#![cfg(all(feature = "test-support", feature = "std"))]

use parrot_scheme_rust::{ErrorKind, Limits, Vm};

#[test]
fn compiler_realm_failure_returns_resource_and_retry_is_clean() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_realm_arc();
    let error = match Vm::new(Limits::default()) {
        Ok(_) => panic!("compiler realm allocation must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Compiler realm allocation failed");

    let mut vm = Vm::new(Limits::default()).expect("compiler realm retry must succeed");
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}
