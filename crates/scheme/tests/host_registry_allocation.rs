#![cfg(all(feature = "test-support", feature = "std"))]

use parrot_scheme_rust::{ErrorKind, host_registry::HostRegistry};

#[test]
fn registry_storage_failure_returns_resource_and_retry_is_clean() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_host_registry_arc();
    let error = match HostRegistry::try_new(|| false) {
        Ok(_) => panic!("host registry storage allocation must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Host registry storage allocation failed");

    let registry = HostRegistry::try_new(|| false).expect("retry must publish a clean registry");
    assert_eq!(registry.poll_deadlines(), None);
    registry.close();
}

#[test]
fn manual_deadline_registry_storage_failure_does_not_poison_retry() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_host_registry_arc();
    let error = match HostRegistry::try_with_manual_deadlines(|| false) {
        Ok(_) => panic!("manual host registry storage allocation must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Host registry storage allocation failed");

    let registry = HostRegistry::try_with_manual_deadlines(|| false)
        .expect("manual deadline retry must publish a clean registry");
    assert_eq!(registry.poll_deadlines(), None);
    registry.close();
}

#[test]
fn owner_predicate_failure_returns_resource_and_retry_is_clean() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_host_registry_owner();
    let error = match HostRegistry::try_new(|| false) {
        Ok(_) => panic!("owner predicate must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(
        error.message,
        "Host registry owner predicate allocation failed"
    );

    let registry = HostRegistry::try_new(|| false).expect("retry must publish a clean registry");
    registry.close();
}

#[test]
fn deadline_timer_failure_returns_resource_and_retry_is_clean() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_host_deadline_timer();
    let error = match HostRegistry::try_new(|| false) {
        Ok(_) => panic!("deadline timer must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Host deadline timer allocation failed");

    let registry = HostRegistry::try_new(|| false).expect("retry must publish a clean registry");
    registry.close();
}
