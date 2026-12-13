#![cfg(all(feature = "test-support", feature = "std"))]

use parrot_scheme_rust::{Engine, EngineConfig, ErrorKind, SchemeExecutor};
use std::time::Duration;

#[test]
fn engine_startup_signal_failure_returns_resource_and_retry_is_clean() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_wake_signal();
    let error = match Engine::try_new(EngineConfig::default()) {
        Ok(_) => panic!("signal allocation must fail"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Wake signal allocation failed");

    let mut engine = Engine::try_new(EngineConfig::default()).expect("retry must succeed");
    assert_eq!(engine.evaluate("42").unwrap().values, ["42"]);
    engine.close().unwrap();
}

#[test]
fn executor_startup_signal_failure_returns_resource_and_retry_is_clean() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_wake_signal();
    let error = match SchemeExecutor::new(EngineConfig::default(), 1, 1, 128) {
        Ok(_) => panic!("signal allocation must fail"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Wake signal allocation failed");

    let executor =
        SchemeExecutor::new(EngineConfig::default(), 1, 1, 128).expect("retry must start executor");
    let execution = executor.submit("42").unwrap();
    assert_eq!(
        execution.wait(Duration::from_secs(2)).unwrap().values,
        ["42"]
    );
    executor.close();
    assert!(executor.await_termination(Duration::from_secs(2)).unwrap());
}

#[test]
fn default_engine_filesystem_failure_returns_resource_and_retry_is_clean() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_filesystem_arc();
    let error = match Engine::try_default() {
        Ok(_) => panic!("default file system allocation must fail"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "File system handle allocation failed");

    let mut engine = Engine::try_default().expect("default engine retry must succeed");
    assert_eq!(engine.evaluate("42").unwrap().values, ["42"]);
    engine.close().unwrap();
}
