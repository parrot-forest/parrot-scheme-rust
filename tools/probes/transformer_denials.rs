include!("fixtures/heap_allocation_probe.rs");
fn enable() {
    ACTIVE.store(true, Ordering::Relaxed);
}
fn disable() {
    ACTIVE.store(false, Ordering::Relaxed);
}
#[test]
fn refuse() {
    limit_injection_to_current_thread();
    let kind = std::env::var("SHAPE").unwrap().parse::<usize>().unwrap();
    let reject = std::env::var("DENY").unwrap().parse::<usize>().unwrap();
    let persistent = std::env::var("PERSIST").unwrap() == "1";
    PERSISTENT.store(persistent, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(reject, Ordering::Relaxed);
    let out = parrot_scheme_rust::check_output_probe(kind, enable, disable);
    if reject == 0 {
        out.unwrap();
    } else {
        assert_eq!(out.unwrap_err().kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    }
    println!(
        "REQUESTS={} FAILED={}",
        PRINT_ALLOCATION.load(Ordering::Relaxed),
        FAILED_BYTES.load(Ordering::Relaxed)
    );
}
