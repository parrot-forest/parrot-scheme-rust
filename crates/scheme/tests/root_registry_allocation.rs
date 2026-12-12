#![cfg(feature = "test-support")]

use parrot_scheme_rust::{ErrorKind, Limits, Vm};

#[test]
fn vm_root_registry_publication_reports_resource_and_next_vm_recovers() {
    let _guard = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_root_registry_arc();
    let failure = match Vm::new(Limits::default()) {
        Ok(_) => panic!("root registry publication must be refused"),
        Err(error) => error,
    };
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert_eq!(failure.message, "Host root registry allocation failed");

    let mut vm = Vm::new(Limits::default()).expect("one-shot refusal must be consumed");
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}
