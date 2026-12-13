#![cfg(all(feature = "test-support", feature = "std"))]

use parrot_scheme_rust::{
    Clock, Engine, ErrorKind,
    host_registry::{HostAuthority, HostIdentity, HostRegistry},
};
use std::{collections::BTreeSet, sync::Arc, time::Duration};

struct ZeroClock;
impl Clock for ZeroClock {
    fn now(&self) -> u64 {
        0
    }
}

fn authority(fiber: &parrot_scheme_rust::Fiber) -> parrot_scheme_rust::SharedHandle<HostAuthority> {
    let identity = HostIdentity::for_execution(
        &fiber.execution_identity().unwrap(),
        "allocation".into(),
        "retry".into(),
        1,
    )
    .unwrap();
    HostAuthority::new(
        identity,
        "allocation-trace".into(),
        BTreeSet::new(),
        10,
        Duration::from_secs(1),
        Arc::new(ZeroClock),
    )
    .unwrap()
}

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

#[test]
fn public_host_identity_and_authority_use_fallible_publication() {
    let _lock = parrot_scheme_rust::test_support::lock();
    let engine = Engine::default();
    parrot_scheme_rust::test_support::fail_next_host_identity_arc();
    let error = match HostIdentity::new(&engine, "task".into(), "attempt".into(), 1) {
        Ok(_) => panic!("host identity allocation must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Host identity allocation failed");
    let identity = HostIdentity::new(&engine, "task".into(), "attempt".into(), 1).unwrap();

    parrot_scheme_rust::test_support::fail_next_host_authority_arc();
    let error = match HostAuthority::new(
        identity.clone(),
        "trace".into(),
        BTreeSet::new(),
        10,
        Duration::from_secs(1),
        Arc::new(ZeroClock),
    ) {
        Ok(_) => panic!("host authority allocation must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Host authority allocation failed");
    assert!(
        HostAuthority::new(
            identity,
            "trace".into(),
            BTreeSet::new(),
            10,
            Duration::from_secs(1),
            Arc::new(ZeroClock),
        )
        .is_ok()
    );
}

#[test]
fn fiber_enrollment_publication_failure_preserves_retry() {
    let _lock = parrot_scheme_rust::test_support::lock();
    let mut engine = Engine::default();
    let fiber = engine.start("42").unwrap();
    let registry = HostRegistry::try_with_manual_deadlines(|| false).unwrap();
    let grant = authority(&fiber);
    parrot_scheme_rust::test_support::fail_next_host_enrollment_arc();
    let error = match registry.bind(&fiber, grant.clone()) {
        Ok(_) => panic!("host enrollment allocation must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Host enrollment allocation failed");
    let binding = registry.bind(&fiber, grant).unwrap();
    binding.close();
    registry.close();
    engine.close().unwrap();
}
