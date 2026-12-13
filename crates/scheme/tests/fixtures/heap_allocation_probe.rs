use parrot_scheme_rust::{Datum, ErrorKind, HostType, NativeFunction, NativeLibrary, Root, Vm};
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct Injected;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static THRESHOLD: AtomicUsize = AtomicUsize::new(0);
static PAYLOAD_MULTIPLE: AtomicUsize = AtomicUsize::new(0);
static PAYLOAD_ALIGNMENT: AtomicUsize = AtomicUsize::new(0);
// 可先让特定大小的前置申请通过，再精确拒绝后续的目标申请。
static PRELUDE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PRELUDE_ALIGNMENT: AtomicUsize = AtomicUsize::new(0);
static PRELUDE_REMAINING: AtomicUsize = AtomicUsize::new(0);
static SKIP_EXACT_MATCHES: AtomicUsize = AtomicUsize::new(0);
static EXACT_BYTES: AtomicUsize = AtomicUsize::new(0);
static EXACT_SEEN: AtomicUsize = AtomicUsize::new(0);
static FAILED_BYTES: AtomicUsize = AtomicUsize::new(0);
static IMPORTS: AtomicUsize = AtomicUsize::new(0);
static PERSISTENT: AtomicBool = AtomicBool::new(false);
static INDEX_BYTES: AtomicUsize = AtomicUsize::new(0);
static SLOT_GROWN: AtomicBool = AtomicBool::new(false);
static LATER_DENIALS: AtomicUsize = AtomicUsize::new(0);
static COUNT_PRINT_ALLOCATIONS: AtomicBool = AtomicBool::new(false);
static PRINT_ALLOCATION: AtomicUsize = AtomicUsize::new(0);
static DENY_PRINT_ALLOCATION: AtomicUsize = AtomicUsize::new(0);
static RECORD_NUMERIC_DROPS: AtomicBool = AtomicBool::new(false);
static NUMERIC_DROPS: AtomicUsize = AtomicUsize::new(0);
// 观测模式：只记录不小于阈值的申请尺寸，不拒绝任何申请。
static RECORD_ACTIVE: AtomicBool = AtomicBool::new(false);
static RECORD_THRESHOLD: AtomicUsize = AtomicUsize::new(0);
static RECORD_COUNT: AtomicUsize = AtomicUsize::new(0);
static RECORD_LAST: AtomicUsize = AtomicUsize::new(0);
static RECORD_FIRST: AtomicUsize = AtomicUsize::new(0);
// 精确尺寸直方图：只记录 2 的幂及已知的少量固定尺寸，避免回调内分配。
static RECORD_HISTOGRAM: [AtomicUsize; 32] = [const { AtomicUsize::new(0) }; 32];
// Ordinal comparisons for synchronous host calls must exclude the test harness thread.
thread_local! {
    static INJECTION_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
static THREAD_FILTER_ENABLED: AtomicBool = AtomicBool::new(false);

fn limit_injection_to_current_thread() {
    INJECTION_THREAD.with(|enabled| enabled.set(true));
    THREAD_FILTER_ENABLED.store(true, Ordering::Release);
}

fn reject(size: usize, alignment: usize) -> bool {
    if RECORD_ACTIVE.load(Ordering::Relaxed)
        && size >= RECORD_THRESHOLD.load(Ordering::Relaxed)
    {
        if RECORD_COUNT.fetch_add(1, Ordering::Relaxed) == 0 {
            RECORD_FIRST.store(size, Ordering::Relaxed);
        }
        RECORD_LAST.store(size, Ordering::Relaxed);
        // Bucket exact request sizes by trailing-zero count so the histogram
        // distinguishes growth steps without allocating inside the allocator.
        let alignment = size.trailing_zeros() as usize;
        RECORD_HISTOGRAM[alignment.min(31)].fetch_add(1, Ordering::Relaxed);
    }
    if !ACTIVE.load(Ordering::Relaxed) {
        return false;
    }
    if THREAD_FILTER_ENABLED.load(Ordering::Acquire)
        && !INJECTION_THREAD.try_with(|enabled| enabled.get()).unwrap_or(false)
    {
        return false;
    }
    if PRELUDE_REMAINING.load(Ordering::Relaxed) != 0 {
        let required_alignment = PRELUDE_ALIGNMENT.load(Ordering::Relaxed);
        if size == PRELUDE_BYTES.load(Ordering::Relaxed)
            && (required_alignment == 0 || required_alignment == alignment)
        {
            let _ = PRELUDE_REMAINING.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(1)
            });
        }
        return false;
    }
    let persistent = PERSISTENT.load(Ordering::Relaxed);
    if persistent && FAILED_BYTES.load(Ordering::Relaxed) != 0 {
        LATER_DENIALS.fetch_add(1, Ordering::Relaxed);
        return true;
    }
    if COUNT_PRINT_ALLOCATIONS.load(Ordering::Relaxed)
        && PRINT_ALLOCATION.fetch_add(1, Ordering::Relaxed) + 1
            != DENY_PRINT_ALLOCATION.load(Ordering::Relaxed)
    {
        return false;
    }
    let index = INDEX_BYTES.load(Ordering::Relaxed);
    if index != 0 {
        if size >= index * 32 {
            SLOT_GROWN.store(true, Ordering::Relaxed);
        }
        if size != index || !SLOT_GROWN.load(Ordering::Relaxed) {
            return false;
        }
    }
    let unit = PAYLOAD_MULTIPLE.load(Ordering::Relaxed);
    let expected_alignment = PAYLOAD_ALIGNMENT.load(Ordering::Relaxed);
    let exact = EXACT_BYTES.load(Ordering::Relaxed);
    if exact != 0 && size == exact {
        EXACT_SEEN.fetch_add(1, Ordering::Relaxed);
    }
    if (exact == 0 || size == exact) && size >= THRESHOLD.load(Ordering::Relaxed)
        && (expected_alignment == 0 || alignment == expected_alignment)
        && (unit == 0 || size % unit == 0)
    {
        if exact != 0 && SKIP_EXACT_MATCHES.fetch_update(
            Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(1),
        ).is_ok() {
            return false;
        }
        if !persistent && !ACTIVE.swap(false, Ordering::Relaxed) {
            return false;
        }
        FAILED_BYTES.store(size, Ordering::Relaxed);
        true
    } else {
        false
    }
}
unsafe impl GlobalAlloc for Injected {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if reject(layout.size(), layout.align()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(layout) }
        }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if reject(layout.size(), layout.align()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc_zeroed(layout) }
        }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if reject(size, layout.align()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(ptr, layout, size) }
        }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if RECORD_NUMERIC_DROPS.load(Ordering::Relaxed) && layout.size() == 128
            && INJECTION_THREAD.try_with(|enabled| enabled.get()).unwrap_or(false)
        {
            NUMERIC_DROPS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Injected = Injected;

fn run(threshold: usize) {
    run_growth(threshold, false, false);
}

fn run_growth(threshold: usize, index: bool, persistent: bool) {
    PERSISTENT.store(persistent, Ordering::Relaxed);
    if index {
        INDEX_BYTES.store(threshold, Ordering::Relaxed);
    }
    THRESHOLD.store(threshold, Ordering::Relaxed);
    let mut vm = Vm::default();
    let host_type = HostType::<usize>::new("allocation-probe").unwrap();
    let reference = host_type.wrap(42).unwrap();
    let original = vm.import_reference(reference.clone()).unwrap();
    let survivor = vm
        .import_value(&Datum::list(vec![Datum::Boolean(true)]), true)
        .unwrap();
    let function = NativeFunction::new(0, 0, move |context, _| {
        let mut held: Vec<Root> = Vec::with_capacity(8192);
        ACTIVE.store(true, Ordering::Relaxed);
        for _ in 0..8192 {
            let before = context.resources();
            match context.import_reference(reference.clone()) {
                Ok(value) => {
                    held.push(value);
                    IMPORTS.fetch_add(1, Ordering::Relaxed);
                }
                Err(error) => {
                    assert_eq!(
                        context.resources(),
                        before,
                        "failed slot growth charged the ledger"
                    );
                    assert_eq!(error.kind, ErrorKind::Resource);
                    if persistent {
                        assert!(error.message.is_empty());
                    } else if index {
                        assert_eq!(error.message, "Managed heap slot bookkeeping allocation failed");
                    } else {
                        assert!(error.message.contains("heap slot"), "{error:?}");
                    }
                    return Err(error);
                }
            }
        }
        ACTIVE.store(false, Ordering::Relaxed);
        panic!("did not reach a heap growth allocation");
    })
    .unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "allocation probe",
            vec![1],
            BTreeMap::from([("inject".into(), function)]),
        )
        .unwrap(),
    )
    .unwrap();
    let outcome = vm.eval("(import (rnrs) (allocation probe)) (guard (c (else 'swallowed)) (inject))");
    ACTIVE.store(false, Ordering::Relaxed);
    let failure = outcome.unwrap_err();
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert_eq!(persistent, LATER_DENIALS.load(Ordering::Relaxed) > 0);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) >= threshold);
    vm.collect_garbage();
    assert_eq!(
        *host_type
            .unwrap(&vm.export_reference(&original).unwrap())
            .unwrap(),
        42
    );
    assert_eq!(vm.write_value(&survivor).unwrap(), "(#t)");
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    assert_eq!(vm.eval("(list 1 2 3)").unwrap().values, ["(1 2 3)"]);
    println!(
        "{}\t{}\t{}\ttrue",
        threshold,
        FAILED_BYTES.load(Ordering::Relaxed),
        IMPORTS.load(Ordering::Relaxed)
    );
}
