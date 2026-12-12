#![cfg(all(feature = "test-support", feature = "std"))]

use parrot_scheme_rust::{EngineConfig, ErrorKind, SchemeExecutor};
use std::time::Duration;

#[test]
fn task_publication_failure_returns_resource_and_retry_is_clean() {
    let _lock = parrot_scheme_rust::test_support::lock();
    let executor = SchemeExecutor::new(EngineConfig::default(), 1, 1, 128).unwrap();

    parrot_scheme_rust::test_support::fail_next_executor_task_arc();
    let error = match executor.submit("42") {
        Ok(_) => panic!("executor task allocation must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Executor task allocation failed");

    let execution = executor
        .submit("42")
        .expect("the same executor must accept a clean retry");
    assert_eq!(
        execution.wait(Duration::from_secs(2)).unwrap().values,
        ["42"]
    );

    executor.close();
    assert!(executor.await_termination(Duration::from_secs(2)).unwrap());
}
