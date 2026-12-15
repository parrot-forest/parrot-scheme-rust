//! Public-API host probe. A pair of unique dynamically allocated symbols
//! identifies two old slots released by a single in-place vector-fill!.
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
static SECOND: AtomicUsize = AtomicUsize::new(0);
static LATE: AtomicBool = AtomicBool::new(false);
static CLOCK: OnceLock<Instant> = OnceLock::new();
static START: AtomicUsize = AtomicUsize::new(0);
const A: usize = 8013;
const B: usize = 12017;

// No allocations, re-entry into the VM or waits in allocator callbacks.
// System handles the original pointer and layout without modification.
unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        if ACTIVE.load(SeqCst) {
            if let (Some(flag), Some(clock)) = (FLAG.get(), CLOCK.get()) {
                let n = layout.size();
                if (A..A + 64).contains(&n) {
                    FIRST.fetch_add(1, SeqCst);
                    START.store(clock.elapsed().as_nanos() as usize, SeqCst);
                    flag.store(true, SeqCst);
                }
                if (B..B + 64).contains(&n) {
                    SECOND.fetch_add(1, SeqCst);
                    LATE.store(flag.load(SeqCst), SeqCst);
                }
            }
        }
        unsafe { System.dealloc(p, layout) }
    }
}

fn run(size: usize, at: usize, round: usize) {
    let flag = FLAG.get().unwrap();
    flag.store(false, SeqCst);
    let mut vm = Vm::default();
    vm.set_cancellation(Cancellation::try_with_shared_flag(flag.clone()).unwrap())
        .unwrap();
    let last = size - 1;
    vm.eval(&format!(
        r"(define target (make-vector {size} 'old))
        (define alias target) (define after #f)
        (vector-set! target {at} (string->symbol (make-string {A} #\a)))
        (vector-set! target {last} (string->symbol (make-string {B} #\b)))"
    ))
    .unwrap();
    vm.try_collect_garbage().unwrap();
    vm.start("(begin (vector-fill! target 'new) (set! after #t))")
        .unwrap();
    for _ in 0..2048 {
        if vm.debug_event().operation == "CALL vector-fill!" {
            break;
        }
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    assert_eq!(vm.debug_event().operation, "CALL vector-fill!");
    let before = vm.statistics().instructions;
    let slices = size.div_ceil(256) as u64;
    for _ in 0..1_000_000 {
        if vm.statistics().instructions - before == slices - 1 {
            break;
        }
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    assert_eq!(vm.statistics().instructions - before, slices - 1);
    FIRST.store(0, SeqCst);
    SECOND.store(0, SeqCst);
    LATE.store(false, SeqCst);
    START.store(0, SeqCst);
    assert!(!flag.load(SeqCst));
    let clock = CLOCK.get().unwrap();
    let mut chunks = 0;
    let mut peak = 0;
    let (sent, returned) = loop {
        let begin = clock.elapsed().as_nanos() as usize;
        ACTIVE.store(true, SeqCst);
        let result = vm.run_slice(1);
        ACTIVE.store(false, SeqCst);
        let returned = clock.elapsed().as_nanos() as usize;
        peak = peak.max(returned - begin);
        chunks += 1;
        assert!(matches!(result.unwrap(), RunState::Yielded));
        assert_eq!(vm.statistics().instructions - before, slices);
        assert!(chunks <= slices);
        if FIRST.load(SeqCst) > 0 {
            assert_eq!(FIRST.load(SeqCst), 1);
            let sent = START.load(SeqCst);
            assert!(begin <= sent && sent <= returned);
            break (sent, returned);
        }
    };
    assert_eq!(chunks, at as u64 / 256 + 1);
    assert_eq!(SECOND.load(SeqCst), usize::from(chunks == slices));
    assert_eq!(LATE.load(SeqCst), chunks == slices);
    let err = vm.run_slice(1).unwrap_err();
    let observed = clock.elapsed().as_nanos() as usize;
    assert_eq!(err.kind, ErrorKind::Cancelled);
    flag.store(false, SeqCst);
    assert_eq!(vm.eval(&format!("(list (eq? alias target) after (vector-ref alias 0) (vector-ref target {at}) (vector-ref alias {}) (vector-ref alias {last}) (+ 20 22))",size/2)).unwrap().values,["(#t #f new new new new 42)"]);
    if round == 0 {
        assert_eq!(
            vm.eval(&format!("(equal? alias (make-vector {size} 'new))"))
                .unwrap()
                .values,
            ["#t"]
        );
    }
    println!(
        "{size}\t{at}\t{round}\t{}\t{}\t{}",
        peak,
        returned - sent,
        observed - sent
    );
}
fn main() {
    let rounds = std::env::args().nth(1).unwrap().parse::<usize>().unwrap();
    assert!((1..=64).contains(&rounds));
    FLAG.set(Arc::new(AtomicBool::new(false))).unwrap();
    CLOCK.set(Instant::now()).unwrap();
    for round in 0..rounds {
        for n in [4096, 32768, 262144] {
            for pos in [1, n / 2, n - 2] {
                run(n, pos, round);
            }
        }
    }
}
