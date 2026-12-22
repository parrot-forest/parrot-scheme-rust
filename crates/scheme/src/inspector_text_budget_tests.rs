use super::*;
use crate::{ErrorKind, ResourceLimits};
use alloc::vec;

fn collector(work: u64) -> Collector {
    Collector {
        state: Mutex::new(State::default()),
        budget: ResourceBudget::new(ResourceLimits {
            allocation_bytes: 1 << 20,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: work,
        })
        .unwrap(),
        cancellation: Cancellation::default(),
    }
}

#[test]
fn append_reserves_proportional_scan_work_before_copying() {
    let collector = collector(100);
    let text = "a".repeat(65536);
    let mut output = Rendered::default();
    let error = collector.append(&mut output, &text).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(output.text.is_empty());
    assert_eq!(output.units, 0);
    assert_eq!(collector.budget.usage().allocation_bytes, 0);
}

#[test]
fn append_observes_cancellation_before_text_scan() {
    let collector = collector(100_000);
    collector.cancellation.cancel();
    let mut output = Rendered::default();
    assert_eq!(
        collector.append(&mut output, "unchanged").unwrap_err().kind,
        ErrorKind::Cancelled
    );
    assert!(output.text.is_empty());
}

#[test]
fn diagnostic_output_reserves_input_work_before_mutating_decoder() {
    let collector = collector(100);
    let bytes = vec![b'a'; 65536];
    let failure = collector.write(HostStream::Output, &bytes).unwrap_err();
    assert_eq!(
        failure.downcast_ref::<Error>().unwrap().kind,
        ErrorKind::Resource
    );
    let state = collector.state.lock();
    assert!(state.printed.is_empty());
    assert!(state.pending.is_empty());
    assert_eq!(state.printed_units, 0);
    assert_eq!(state.failure.as_ref().unwrap().kind, ErrorKind::Resource);
}

#[test]
fn diagnostic_empty_write_still_observes_cancellation() {
    let collector = collector(100);
    collector.cancellation.cancel();
    let failure = collector.write(HostStream::Output, &[]).unwrap_err();
    assert_eq!(
        failure.downcast_ref::<Error>().unwrap().kind,
        ErrorKind::Cancelled
    );
}

#[test]
fn text_budget_success_keeps_utf16_and_incremental_utf8_contracts() {
    let collector = collector(1000);
    let mut output = Rendered::default();
    assert!(collector.append(&mut output, "a\u{1f600}").unwrap());
    assert_eq!(output.text, "a\u{1f600}");
    assert_eq!(output.units, 3);
    for bytes in [&[0xf0, 0x9f][..], &[0x98, 0x80][..], &b"a"[..]] {
        collector.write(HostStream::Output, bytes).unwrap();
    }
    let state = collector.state.lock();
    assert_eq!(state.printed, "\u{1f600}a");
    assert_eq!(state.printed_units, 3);
    assert!(state.pending.is_empty());
}

#[test]
fn empty_diagnostic_write_does_not_allocate_or_consume_exhausted_space() {
    let collector = collector(100);
    collector.budget.allocate(1 << 20).unwrap();
    collector.write(HostStream::Output, &[]).unwrap();
    let state = collector.state.lock();
    assert_eq!(state.pending.capacity(), 0);
    assert!(state.failure.is_none());
    assert_eq!(collector.budget.usage().allocation_bytes, 1 << 20);
}

#[test]
fn diagnostic_cancellation_during_decode_preserves_the_primary_error() {
    // The write checks once at entry, then once before decoding each byte.
    for (poll, prefix) in [(2, ""), (3, "x")] {
        let mut collector = collector(100);
        let (token, _) = Cancellation::after_polls(poll);
        collector.cancellation = token;
        let failure = collector.write(HostStream::Output, b"xy").unwrap_err();
        assert_eq!(
            failure.downcast_ref::<Error>().unwrap().kind,
            ErrorKind::Cancelled
        );
        let state = collector.state.lock();
        assert_eq!(state.failure.as_ref().unwrap().kind, ErrorKind::Cancelled);
        assert_eq!(state.printed, prefix);
    }
}

#[test]
fn output_transport_fallback_keeps_the_reason_for_stopping() {
    use alloc::boxed::Box;
    let mut vm = crate::Vm::default();
    let port = crate::heap::Value::Nil;
    assert_eq!(
        vm.host_failure(port.clone(), false, Box::new(OutputCancelled))
            .kind,
        ErrorKind::Cancelled
    );
    assert_eq!(
        vm.host_failure(port, false, Box::new(OutputAllocationFailure))
            .kind,
        ErrorKind::Resource
    );
}
