use parrot_scheme_rust::{Datum, ErrorKind, HostType, Vm};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct Injected;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static REQUESTS: AtomicUsize = AtomicUsize::new(0);
static REJECT_AT: AtomicUsize = AtomicUsize::new(0);
static REJECTED: AtomicUsize = AtomicUsize::new(0);
static PERSISTENT: AtomicBool = AtomicBool::new(false);

fn reject() -> bool {
    if !ACTIVE.load(Ordering::Relaxed) {
        return false;
    }
    let request = REQUESTS.fetch_add(1, Ordering::Relaxed) + 1;
    let at = REJECT_AT.load(Ordering::Relaxed);
    if at != 0 && request >= at {
        REJECTED.fetch_add(1, Ordering::Relaxed);
        if !PERSISTENT.load(Ordering::Relaxed) {
            ACTIVE.store(false, Ordering::Relaxed);
        }
        return true;
    }
    false
}
unsafe impl GlobalAlloc for Injected {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if reject() { std::ptr::null_mut() } else { unsafe { System.alloc(layout) } }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if reject() { std::ptr::null_mut() } else { unsafe { System.alloc_zeroed(layout) } }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if reject() { std::ptr::null_mut() } else { unsafe { System.realloc(pointer, layout, size) } }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Injected = Injected;

fn main() {
    let reject_at: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    let mode = std::env::args().nth(2).unwrap_or_default();
    let persistent = std::env::args().any(|arg| arg == "--persistent");
    PERSISTENT.store(persistent, Ordering::Relaxed);
    let automatic = mode == "automatic" || mode == "calibrate";
    let mut vm = Vm::default();
    vm.eval("(import (rnrs)) (define chain (let loop ((n 512) (x '())) (if (= n 0) x (loop (- n 1) (cons n x))))) (define wide (make-vector 4096 chain)) (vector-set! wide 4095 wide) (define factory (lambda (x) (lambda () x)))").unwrap();
    let old = vm.eval("(factory 42)").unwrap().objects.remove(0);
    let continuation = vm.eval("(call/cc (lambda (k) k))").unwrap().objects.remove(0);
    let kind = HostType::<usize>::new("gc-failure").unwrap();
    let reference = vm.import_reference(kind.wrap(7).unwrap()).unwrap();
    let held = (0..1024).map(|_| vm.import_value(&Datum::Boolean(true), false).unwrap()).collect::<Vec<_>>();
    // Retain a high slot count and unreachable code before the measured collection.
    drop(vm.eval("(lambda (x) (+ x 1))").unwrap());
    if automatic {
        vm.start("(+ 40 2)").unwrap();
        // Newly unreachable heap slots force the object threshold at the next instruction.
        let marker = kind.wrap(9).unwrap();
        for _ in 0..8192 {
            drop(vm.import_reference(marker.clone()).unwrap());
        }
    }
    let before = vm.resources();
    REJECT_AT.store(reject_at, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    #[cfg(all(gc_fallible, not(gc_compatibility)))]
    let result = if mode == "automatic" {
        vm.run_slice(1).map(|state| assert!(matches!(state, parrot_scheme_rust::RunState::Yielded)))
    } else {
        vm.try_collect_garbage()
    };
    #[cfg(any(not(gc_fallible), gc_compatibility))]
    let result: Result<(), parrot_scheme_rust::Error> = { vm.collect_garbage(); Ok(()) };
    ACTIVE.store(false, Ordering::Relaxed);
    let requests = REQUESTS.load(Ordering::Relaxed);
    let rejected = REJECTED.load(Ordering::Relaxed);
    if reject_at == 0 {
        result.unwrap();
        assert!(requests > 0);
        assert_eq!(rejected, 0);
    } else {
        #[cfg(not(gc_compatibility))]
        {
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        if persistent {
            assert!(error.message.is_empty());
            assert!(error.span.is_none());
            assert!(error.call_trace().frames().is_empty());
            if automatic {
                assert!(!vm.is_running());
            }
        } else if automatic {
            assert!(error.message.starts_with("GC "), "{}", error.message);
            assert!(!vm.is_running());
        }
        }
        #[cfg(gc_compatibility)]
        result.unwrap();
        if persistent {
            assert!(rejected >= 2);
            assert_eq!(rejected, requests - reject_at + 1);
        } else {
            assert_eq!(rejected, 1);
            assert_eq!(requests, reject_at);
        }
    }
    if automatic && reject_at == 0 {
        loop {
            if let parrot_scheme_rust::RunState::Complete(done) = vm.run_slice(64).unwrap() {
                assert_eq!(done.values, ["42"]);
                break;
            }
        }
    } else if !automatic {
        assert_eq!(vm.resources(), before);
    }
    // Drop all but old handles: a partially marked failed collection must not
    // poison the next mark phase or reclaim their descendants and code.
    vm.collect_garbage();
    assert_eq!(vm.call_value(&old, &[]).unwrap().values, ["42"]);
    assert_eq!(*kind.unwrap(&vm.export_reference(&reference).unwrap()).unwrap(), 7);
    assert!(held.iter().all(|root| vm.export_value(root).unwrap() == Datum::Boolean(true)));
    assert_eq!(vm.eval("(list (length chain) (eq? wide (vector-ref wide 4095)) (car (vector-ref wide 0)))").unwrap().values, ["(512 #t 1)"]);
    let argument = vm.import_value(&Datum::Boolean(true), false).unwrap();
    assert_eq!(vm.call_value(&continuation, &[argument]).unwrap().values, ["#t"]);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    println!("{reject_at}\t{requests}\t{rejected}\ttrue");
}
