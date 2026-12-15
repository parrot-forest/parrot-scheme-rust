//! Refuse exactly one allocation or all allocations from a chosen spelling boundary.
use parrot_scheme_rust::{ErrorKind, RunState, Vm};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
struct Deny;
#[global_allocator]
static ALLOCATOR: Deny = Deny;
static ARMED: AtomicBool = AtomicBool::new(false);
static PERSIST: AtomicBool = AtomicBool::new(false);
static SIZE: AtomicUsize = AtomicUsize::new(0);
static HITS: AtomicUsize = AtomicUsize::new(0);
static ENCODED: AtomicBool = AtomicBool::new(false);
static SLOT: AtomicUsize = AtomicUsize::new(0);
fn deny(n: usize) -> bool {
    if !ARMED.load(SeqCst) {
        return false;
    }
    let size = SIZE.load(SeqCst);
    if n == size {
        ENCODED.store(true, SeqCst);
    }
    let selected = if SLOT.load(SeqCst) == 1 {
        n == size
    } else {
        ENCODED.load(SeqCst) && n == 4 * std::mem::size_of::<usize>()
    };
    let blocked = if HITS.load(SeqCst) == 0 {
        selected
    } else {
        PERSIST.load(SeqCst)
    };
    if blocked {
        HITS.fetch_add(1, SeqCst);
    }
    blocked
}
unsafe impl GlobalAlloc for Deny {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if deny(l.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(l) }
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if deny(n) {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(p, l, n) }
        }
    }
}
fn main() {
    let mut vm = Vm::default();
    for (width, ch) in [(1, "#\\a"), (4, "#\\x1f642")] {
        let n = 4097;
        vm.eval(&format!(
            "(define src (make-string {n} {ch})) (define done #f)"
        ))
        .unwrap();
        for slot in [1, 2] {
            for persist in [false, true] {
                vm.start("(begin (string->symbol src) (set! done #t))")
                    .unwrap();
                for _ in 0..10000 {
                    if vm.debug_event().operation == "CALL string->symbol" {
                        break;
                    }
                    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                }
                assert_eq!(vm.debug_event().operation, "CALL string->symbol");
                SIZE.store(n * width, SeqCst);
                HITS.store(0, SeqCst);
                ENCODED.store(false, SeqCst);
                SLOT.store(slot, SeqCst);
                PERSIST.store(persist, SeqCst);
                let mut calls = 0;
                let result = loop {
                    ARMED.store(true, SeqCst);
                    let state = vm.run_slice(1);
                    ARMED.store(false, SeqCst);
                    calls += 1;
                    assert!(calls < 10000);
                    if !matches!(state, Ok(RunState::Yielded)) {
                        break state;
                    }
                };
                let hits = HITS.load(SeqCst);
                assert!(if persist { hits > 1 } else { hits == 1 });
                assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
                vm.try_collect_garbage().unwrap();
                assert_eq!(
                    vm.eval("(list done (string=? src (symbol->string (string->symbol src))))")
                        .unwrap()
                        .values,
                    ["(#f #t)"]
                );
                println!("{width} {slot} {persist} {hits} {calls}");
            }
        }
    }
}
