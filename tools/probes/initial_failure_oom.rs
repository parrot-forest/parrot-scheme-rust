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
fn trial(index: usize, persistent: bool) -> (usize, u8) {
    let mut engine = Engine::new(EngineConfig::default());
    let s = engine.interaction().unwrap();
    s.evaluate("setup.ss", "(define keep 42) (define (f x) (+ 1 x))")
        .unwrap();
    s.start("cancel.ss", "(+ 1 (f 41))").unwrap();
    s.cancel().unwrap();
    let outcome = inject(index, persistent, || s.pump(1));
    let n = PRINT_ALLOCATION.load(Ordering::Relaxed);
    let failure = outcome.unwrap_err();
    assert_eq!(failure.kind, ErrorKind::Cancelled, "{index} {persistent}");
    assert_eq!(s.state().unwrap(), FiberState::Cancelled);
    assert_eq!(s.result().unwrap_err().kind, ErrorKind::Cancelled);
    let captured = s
        .with_debugger(|d| match d.failure_snapshot() {
            None => 0,
            Some(snapshot) if snapshot.truncated => 1,
            Some(snapshot) => {
                assert_eq!(snapshot.event.operation, "ERROR");
                assert!(snapshot.globals.contains_key("keep"));
                2
            }
        })
        .unwrap();
    let recovered = s.evaluate("next.ss", "(f keep)").unwrap();
    assert_eq!(recovered.values, ["43"]);
    assert!(s.with_debugger(|d| d.failure_snapshot().is_none()).unwrap());
    (n, captured)
}
fn main() {
    limit_injection_to_current_thread();
    let (count, full) = trial(0, false);
    assert_eq!(full, 2);
    println!("requests={count}");
    for persistent in [false, true] {
        let mut buckets = [0usize; 3];
        for index in 1..=count {
            let (_, state) = trial(index, persistent);
            buckets[state as usize] += 1;
        }
        println!(
            "persistent={persistent} absent={} truncated={} complete={} retries={count}",
            buckets[0], buckets[1], buckets[2]
        );
    }
}
