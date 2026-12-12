#![cfg(all(feature = "test-support", feature = "std"))]

use parrot_scheme_rust::{EngineConfig, ErrorKind, SchemeExecutor};
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn execution_pause_public_receipt_failure_returns_resource_and_retries() {
    let _lock = parrot_scheme_rust::test_support::lock();
    let executor = SchemeExecutor::new(EngineConfig::default(), 1, 1, 128).unwrap();
    let (entered_send, entered_recv) = mpsc::sync_channel(1);
    let (release_send, release_recv) = mpsc::sync_channel(1);
    let execution = executor
        .submit_with(
            "42",
            1000,
            vec!["pause.ss".into()],
            Some(Box::new(move |_| {
                entered_send.send(()).unwrap();
                release_recv.recv_timeout(Duration::from_secs(2)).unwrap();
                Ok(Box::new(|_| Ok(())))
            })),
        )
        .unwrap();
    entered_recv.recv_timeout(Duration::from_secs(2)).unwrap();

    parrot_scheme_rust::test_support::fail_next_execution_pause_arc();
    let error = match execution.request_pause() {
        Ok(_) => panic!("pause receipt allocation must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Execution pause allocation failed");

    let receipt = execution
        .request_pause()
        .expect("the same execution must accept a clean retry");
    release_send.send(()).unwrap();
    assert!(receipt.await_paused(Duration::from_secs(2)).unwrap());
    assert!(receipt.resume());
    assert_eq!(
        execution.wait(Duration::from_secs(2)).unwrap().values,
        ["42"]
    );

    executor.close();
    assert!(executor.await_termination(Duration::from_secs(2)).unwrap());
}
