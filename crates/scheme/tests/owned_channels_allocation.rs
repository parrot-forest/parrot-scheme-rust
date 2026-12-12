#![cfg(all(feature = "test-support", feature = "std"))]

use parrot_scheme_rust::{Channels, ErrorKind, HostIoResult, OwnedChannels};
use std::time::Duration;

fn failing_factory() -> impl Fn() -> HostIoResult<Channels> + Send + Sync + 'static {
    || Err(Box::new(std::io::Error::other("probe")))
}

#[test]
fn factory_storage_failure_returns_resource_and_retry_is_clean() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_owned_channel_factory();
    let error = match OwnedChannels::new(failing_factory(), Duration::from_secs(1)) {
        Ok(_) => panic!("owned channel factory allocation must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Owned channel factory allocation failed");

    let retry = OwnedChannels::new(failing_factory(), Duration::from_secs(1));
    assert!(
        retry.is_ok(),
        "retry must publish a clean owned channel factory"
    );
}
