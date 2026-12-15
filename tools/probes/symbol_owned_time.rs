//! Time the two allocations of the buffer-retaining string->symbol implementation.
use parrot_scheme_rust::{Cancellation, ErrorKind, RunState, Vm};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
};
use std::time::Instant;

struct Watch;
#[global_allocator]
static ALLOCATOR: Watch = Watch;
static FLAG: OnceLock<Arc<AtomicBool>> = OnceLock::new();
static ACTIVE: AtomicBool = AtomicBool::new(false);
static FIRST: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicBool = AtomicBool::new(false);
static SECOND: AtomicUsize = AtomicUsize::new(0);
static CLOCK: OnceLock<Instant> = OnceLock::new();
static SIZE: AtomicUsize = AtomicUsize::new(0);
static MODE: AtomicUsize = AtomicUsize::new(0);
static MATCHES: AtomicUsize = AtomicUsize::new(0);
fn observe(n: usize) {
    if !ACTIVE.load(SeqCst) {
        return;
    }
    let bytes = SIZE.load(SeqCst);
    if n != bytes && !(READY.load(SeqCst) && n == 4 * std::mem::size_of::<usize>()) {
        return;
    }
    if let (Some(clock), Some(flag)) = (CLOCK.get(), FLAG.get()) {
        let at = if n == bytes { 1 } else { 2 };
        let t = clock.elapsed().as_nanos() as usize;
        if at == 1 {
            FIRST.store(t, SeqCst)
        } else {
            SECOND.store(t, SeqCst)
        }
        MATCHES.fetch_add(1, SeqCst);
        if MODE.load(SeqCst) == at {
            flag.store(true, SeqCst);
        }
    }
}
unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        observe(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        observe(n);
        unsafe { System.realloc(p, l, n) }
    }
}
fn main() {
    let flag = FLAG.get_or_init(|| Arc::new(AtomicBool::new(false)));
    let clock = CLOCK.get_or_init(Instant::now);
    let mut vm = Vm::default();
    vm.set_cancellation(Cancellation::try_with_shared_flag(flag.clone()).unwrap())
        .unwrap();
    for n in [4097usize, 65537, 262145] {
        for (width, ch) in [(1, "#\\a"), (4, "#\\x1f642")] {
            vm.eval(&format!(
                "(define s (make-string {n} {ch})) (define done #f)"
            ))
            .unwrap();
            for mode in [0, 1, 2] {
                for round in 0..10 {
                    vm.start("(begin (set! done #f) (string->symbol s) (set! done #t))")
                        .unwrap();
                    for _ in 0..10000 {
                        if vm.debug_event().operation == "CALL string->symbol" {
                            break;
                        }
                        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                    }
                    assert_eq!(vm.debug_event().operation, "CALL string->symbol");
                    SIZE.store(width * n, SeqCst);
                    MODE.store(mode, SeqCst);
                    MATCHES.store(0, SeqCst);
                    FIRST.store(0, SeqCst);
                    SECOND.store(0, SeqCst);
                    let start = clock.elapsed().as_nanos() as usize;
                    let mut peak = 0;
                    let mut count = 0;
                    let mut boundary = 0;
                    let mut final_call = 0;
                    let end = loop {
                        READY.store(boundary != 0 && count - boundary >= n.div_ceil(256), SeqCst);
                        let begin = clock.elapsed().as_nanos() as usize;
                        ACTIVE.store(true, SeqCst);
                        let state = vm.run_slice(1);
                        ACTIVE.store(false, SeqCst);
                        let end = clock.elapsed().as_nanos() as usize;
                        assert!(matches!(state.unwrap(), RunState::Yielded));
                        count += 1;
                        assert!(count < 100000);
                        if FIRST.load(SeqCst) != 0 && boundary == 0 {
                            boundary = count;
                        }
                        if SECOND.load(SeqCst) != 0 {
                            final_call = end - begin;
                        } else {
                            peak = peak.max(end - begin);
                        }
                        if flag.load(SeqCst) || SECOND.load(SeqCst) != 0 {
                            break end;
                        }
                    };
                    let first = FIRST.load(SeqCst);
                    let second = SECOND.load(SeqCst);
                    assert!(start <= first && first <= end);
                    assert!(boundary >= n.div_ceil(256));
                    if mode == 1 {
                        assert_eq!(MATCHES.load(SeqCst), 1);
                        assert_eq!(second, 0);
                    } else {
                        assert_eq!(MATCHES.load(SeqCst), 2);
                        assert!(first <= second && second <= end);
                        assert!(count - boundary >= n.div_ceil(256));
                    }
                    let mut reported = 0;
                    if mode != 0 {
                        let err = vm.run_slice(1).unwrap_err();
                        reported = clock.elapsed().as_nanos() as usize
                            - if mode == 1 { first } else { second };
                        assert_eq!(err.kind, ErrorKind::Cancelled);
                        flag.store(false, SeqCst);
                    } else {
                        while vm.is_running() {
                            vm.run_slice(64).unwrap();
                        }
                    }
                    let expected = if mode == 0 { "#t" } else { "#f" };
                    assert_eq!(vm.eval("done").unwrap().values, [expected]);
                    println!(
                        "{n}\t{width}\t{mode}\t{round}\t{peak}\t{final_call}\t{}\t{reported}\t{count}",
                        end - start
                    );
                }
            }
        }
    }
}
