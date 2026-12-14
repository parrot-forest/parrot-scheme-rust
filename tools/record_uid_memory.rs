//! Linux/glibc 单线程探针。以真实的描述符发布调用为窗口，分别计量
//! 请求、可用容量和失败后销毁。默认 realloc 故意采用先分配后释放。
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
compile_error!("requires Linux with glibc");
use parrot_scheme_rust::{ErrorKind, test_support::RecordTemporaryProbe};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    ffi::c_void,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

unsafe extern "C" {
    fn malloc_usable_size(ptr: *mut c_void) -> usize;
}

struct Gauge {
    live: AtomicUsize,
    peak: AtomicUsize,
}
impl Gauge {
    const fn new() -> Self {
        Self {
            live: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }
    fn add(&self, n: usize) {
        let next = self.live.fetch_add(n, Relaxed) + n;
        self.peak.fetch_max(next, Relaxed);
    }
    fn reset(&self) -> usize {
        let live = self.live.load(Relaxed);
        self.peak.store(live, Relaxed);
        live
    }
}

struct Meter;
#[global_allocator]
static METER: Meter = Meter;
static REQUEST: Gauge = Gauge::new();
static USABLE: Gauge = Gauge::new();
static COUNT: AtomicUsize = AtomicUsize::new(0);
static DENY: AtomicUsize = AtomicUsize::new(0);
static DENIED: AtomicUsize = AtomicUsize::new(0);

// System on GNU/Linux returns pointers from the malloc family. Inspect only
// successful live allocations, before releasing ownership back to System.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNT.fetch_add(1, Relaxed) + 1 == DENY.load(Relaxed) {
            DENIED.store(layout.size(), Relaxed);
            return std::ptr::null_mut();
        }
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            REQUEST.add(layout.size());
            USABLE.add(unsafe { malloc_usable_size(p.cast()) });
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        REQUEST.live.fetch_sub(layout.size(), Relaxed);
        USABLE
            .live
            .fetch_sub(unsafe { malloc_usable_size(p.cast()) }, Relaxed);
        unsafe { System.dealloc(p, layout) };
    }
}

fn run(seed: usize, deny: usize) -> usize {
    let baseline = (REQUEST.reset(), USABLE.reset());
    let mut p = RecordTemporaryProbe::new(9, 17).unwrap();
    p.seed_uids(seed).unwrap();
    p.check_uids(seed);
    let previous = p.heap_usage();
    let (body, capacity) = (REQUEST.reset(), USABLE.reset());
    COUNT.store(0, Relaxed);
    DENIED.store(0, Relaxed);
    DENY.store(deny, Relaxed);
    let result = p.perform();
    DENY.store(0, Relaxed);
    let count = COUNT.load(Relaxed);
    let failed = DENIED.load(Relaxed);
    let peak = REQUEST.peak.load(Relaxed) - body;
    let usable = USABLE.peak.load(Relaxed) - capacity;
    let retained = REQUEST.live.load(Relaxed) as isize - body as isize;
    if deny == 0 {
        result.unwrap();
        assert!(count > 0 && count < 256);
        assert_eq!(failed, 0);
    } else {
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert_ne!(failed, 0);
        p.assert_unpublished(previous);
        p.check_uids(seed);
        p.recover().unwrap();
        p.retry_uid(seed).unwrap();
    }
    drop(p);
    let after = (REQUEST.reset(), USABLE.reset());
    assert_eq!(after, baseline, "seed={seed} deny={deny}");
    println!("{seed},{deny},{count},{failed},{peak},{usable},{retained},0,0");
    count
}

fn main() {
    // Initialize lazy per-thread state before recording the first baseline.
    drop(RecordTemporaryProbe::new(9, 17).unwrap());
    println!(
        "seed,deny,calls,denied_bytes,requested_peak,usable_peak,requested_delta,dropped_requested,dropped_usable"
    );
    for seed in [0, 63, 64, 256, 4095] {
        for deny in 1..=run(seed, 0) {
            run(seed, deny);
        }
    }
}
