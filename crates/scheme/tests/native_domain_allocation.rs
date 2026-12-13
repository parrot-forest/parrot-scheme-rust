#![cfg(feature = "test-support")]

use parrot_scheme_rust::{ErrorKind, LibrarySet, Limits, NativeExecutionDomain, Vm};

#[test]
fn native_domain_publication_reports_resource_and_next_domain_recovers() {
    let _guard = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_native_domain_arc();
    let failure = match NativeExecutionDomain::try_new() {
        Ok(_) => panic!("native execution domain publication must be refused"),
        Err(error) => error,
    };
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert_eq!(failure.message, "Native execution domain allocation failed");

    let domain = NativeExecutionDomain::try_new().expect("one-shot refusal must be consumed");
    let mut vm = Vm::with_native_domain(Limits::default(), LibrarySet::default(), domain)
        .expect("VM using a recovered domain must build");
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}
