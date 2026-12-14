//! Run with the isolated heap storage fixture and no other threads.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

struct Meter;
#[global_allocator]
static SYSTEM: Meter = Meter;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static CALLS: AtomicUsize = AtomicUsize::new(0);
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static SIZES: [AtomicUsize; 8192] = [const { AtomicUsize::new(0) }; 8192];

// The default realloc uses allocate-copy-release. Measure the peak of
// moving growth even on systems whose malloc might extend in place.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() && ACTIVE.load(Relaxed) {
            let size = layout.size();
            let n = CALLS.fetch_add(1, Relaxed);
            if let Some(slot) = SIZES.get(n) {
                slot.store(size, Relaxed);
            }
            PEAK.fetch_max(LIVE.fetch_add(size, Relaxed) + size, Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        if ACTIVE.load(Relaxed) {
            LIVE.fetch_sub(layout.size(), Relaxed);
        }
        unsafe { System.dealloc(p, layout) }
    }
}

fn main() {
    for n in [
        1, 32, 33, 64, 65, 192, 256, 257, 1024, 1025, 4096, 4097, 32768, 32769, 65537, 100000,
    ] {
        let mut shots = [(0, 0, 0); 7];
        LIVE.store(0, Relaxed);
        PEAK.store(0, Relaxed);
        CALLS.store(0, Relaxed);
        parrot_scheme_rust::exercise_slot_storage(n, |index| {
            ACTIVE.store(index != 6, Relaxed);
            shots[index] = (CALLS.load(Relaxed), LIVE.load(Relaxed), PEAK.load(Relaxed));
        });
        assert_eq!(shots[0], (0, 0, 0));
        assert_eq!(shots[2].0, shots[3].0, "sweep allocated");
        assert_eq!(shots[4].0, shots[5].0, "reuse allocated");
        assert_eq!(shots[1].1, shots[5].1, "unexpected retained bytes");
        assert_eq!(shots[6].1, 0, "heap did not drop all allocations");
        let (calls, live, peak) = shots[1];
        assert!(calls <= SIZES.len());
        let mut sizes = std::collections::BTreeMap::new();
        for s in &SIZES[..calls] {
            *sizes.entry(s.load(Relaxed)).or_insert(0) += 1;
        }
        println!("{n}\t{calls}\t{live}\t{peak}\t{sizes:?}");
    }
}
