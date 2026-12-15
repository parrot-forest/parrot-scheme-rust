#![allow(dead_code)]
// Build beside the SDK's tests/fixtures/heap_allocation_probe.rs.
include!("heap_allocation_probe.rs");

fn inject<T>(index: usize, persistent: bool, op: impl FnOnce() -> T) -> T {
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(index, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = op();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed) != 0, index != 0);
    result
}

use parrot_scheme_rust::{Engine, EngineConfig, Error, ErrorCause, FiberState, HostOutcome};
use std::time::Duration;
fn main() {
    limit_injection_to_current_thread();
    let wait = NativeFunction::asynchronous(0, 0, move |cx, _| {
        let token = cx.pending(
            Duration::from_secs(60),
            || Err(Error::host(std::io::Error::other("cancel failure"))),
            || Err(Error::host(std::io::Error::other("close failure"))),
        )?;
        Ok(HostOutcome::Pending(token))
    })
    .unwrap();
    let mut engine = Engine::new(EngineConfig {
        native_libraries: vec![
            NativeLibrary::new(
                "parrot async",
                vec![1],
                BTreeMap::from([("wait-value".into(), wait)]),
            )
            .unwrap(),
        ],
        ..EngineConfig::default()
    });
    let fiber = engine
        .start("(import (rnrs) (parrot async)) (wait-value)")
        .unwrap();
    for _ in 0..100 {
        if fiber.run_slice(128).unwrap() == FiberState::Waiting {
            break;
        }
    }
    assert_eq!(fiber.state(), FiberState::Waiting);
    let _ = engine.close();
    let original = fiber.cleanup_failures();
    assert_eq!(original.len(), 2);
    let sample = inject(0, false, || fiber.try_cleanup_failures()).unwrap();
    let n = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert_eq!(sample, original);
    assert!(n >= 3);
    for persistent in [false, true] {
        for i in 1..=n {
            let err = inject(i, persistent, || fiber.try_cleanup_failures()).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Resource);
            let copy = fiber.try_cleanup_failures().unwrap();
            assert_eq!(copy, original);
            for (x, y) in copy.iter().zip(&original) {
                assert!(ErrorCause::ptr_eq(
                    x.cause.as_ref().unwrap(),
                    y.cause.as_ref().unwrap()
                ));
            }
        }
    }
    println!("errors=2 allocations={n} refusals={} retry=ok", 2 * n);
}
