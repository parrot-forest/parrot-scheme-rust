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

use parrot_scheme_rust::{Engine, EngineConfig, FiberState};

fn main() {
    limit_injection_to_current_thread();
    let mut engine = Engine::new(EngineConfig::default());
    let session = engine.interaction().unwrap();
    session.evaluate("setup.ss","(define answer 42) (define payload (string->symbol (make-string 1025 #\\x1f642))) (define (bad local) (+ answer (car local)))").unwrap();
    let breakpoint = session
        .with_debugger(|d| d.break_at("unused.ss", 42))
        .unwrap()
        .unwrap();
    let err = session
        .evaluate("failure.ss", "(+ 1 (bad payload))")
        .unwrap_err();
    assert_eq!(session.state().unwrap(), FiberState::Failed);
    let snapshot = inject(0, false, || session.snapshot()).unwrap();
    let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(count > 100);
    assert_eq!(snapshot.event.operation, "ERROR");
    assert!(!snapshot.failure.is_empty());
    assert!(snapshot.globals.contains_key("payload"));
    assert!(
        snapshot
            .frames
            .iter()
            .any(|f| f.environments.iter().any(|s| s.contains_key("local")))
    );
    let expected = format!("{snapshot:?}");
    for persistent in [false, true] {
        for index in 1..=count {
            let rejected = inject(index, persistent, || session.snapshot()).unwrap_err();
            assert_eq!(rejected.kind, ErrorKind::Resource);
            assert_eq!(session.state().unwrap(), FiberState::Failed);
            assert_eq!(session.result().unwrap_err().kind, err.kind);
            assert_eq!(
                session.snapshot().map(|copy| format!("{copy:?}")).unwrap(),
                expected
            );
            session
                .with_debugger(|d| {
                    assert!(d.failure_snapshot().is_some());
                    assert_eq!(d.breakpoints().len(), 1);
                    assert_eq!(d.breakpoints()[0].id, breakpoint);
                })
                .unwrap();
        }
    }
    let mut gc_steps = 0;
    loop {
        gc_steps += 1;
        if session
            .collect_garbage_slice(std::num::NonZeroUsize::new(64).unwrap())
            .unwrap()
            .is_ready()
        {
            break;
        }
        assert!(gc_steps < 100000);
    }
    assert_eq!(format!("{:?}", session.snapshot().unwrap()), expected);
    let retry = session
        .evaluate(
            "retry.ss",
            "(list answer (string-length (symbol->string payload)))",
        )
        .unwrap();
    assert_eq!(retry.values, ["(42 1025)"]);
    session
        .with_debugger(|d| assert!(d.failure_snapshot().is_none()))
        .unwrap();
    println!(
        "allocations={count} denials={} frames={} globals={} gc_steps={gc_steps} retry=ok",
        count * 2,
        snapshot.frames.len(),
        snapshot.globals.len()
    );
}
