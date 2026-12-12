#![cfg(all(feature = "test-support", feature = "std"))]

use parrot_scheme_rust::{ErrorKind, Limits, Vm};

#[test]
fn pending_wake_signal_failure_returns_resource_and_next_vm_recovers() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_pending_wake_signal();
    let error = match Vm::new(Limits::default()) {
        Ok(_) => panic!("pending wake signal allocation must fail"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Pending wake signal allocation failed");

    let mut vm = Vm::new(Limits::default()).expect("next VM must recover");
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}
