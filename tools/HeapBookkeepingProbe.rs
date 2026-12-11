use parrot_scheme_rust::{Datum, ErrorKind, HostType, NativeFunction, NativeLibrary, Root, Vm};
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct Injected;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static SLOT_MINIMUM: AtomicUsize = AtomicUsize::new(0);
static INDEX_BYTES: AtomicUsize = AtomicUsize::new(0);
static SAW_SLOT_GROWTH: AtomicBool = AtomicBool::new(false);
static FAILED_BYTES: AtomicUsize = AtomicUsize::new(0);
static IMPORTS: AtomicUsize = AtomicUsize::new(0);
static DIAGNOSE: AtomicBool = AtomicBool::new(false);
static ROOT_REGISTRY: AtomicBool = AtomicBool::new(false);
static IMPORT_DATUM: AtomicBool = AtomicBool::new(false);

fn reject(size: usize) -> bool {
    if !ACTIVE.load(Ordering::Relaxed) {
        return false;
    }
    if size >= SLOT_MINIMUM.load(Ordering::Relaxed) {
        SAW_SLOT_GROWTH.store(true, Ordering::Relaxed);
    }
    if SAW_SLOT_GROWTH.load(Ordering::Relaxed)
        && size == INDEX_BYTES.load(Ordering::Relaxed)
        && ACTIVE.swap(false, Ordering::Relaxed)
    {
        FAILED_BYTES.store(size, Ordering::Relaxed);
        if DIAGNOSE.load(Ordering::Relaxed) {
            eprintln!("{}", std::backtrace::Backtrace::force_capture());
        }
        return true;
    }
    false
}

unsafe impl GlobalAlloc for Injected {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if reject(layout.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(layout) }
        }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if reject(layout.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc_zeroed(layout) }
        }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if reject(size) {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(pointer, layout, size) }
        }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Injected = Injected;

fn main() {
    let index_bytes: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    DIAGNOSE.store(std::env::args().nth(2).as_deref() == Some("diagnose"), Ordering::Relaxed);
    ROOT_REGISTRY.store(std::env::args().nth(3).as_deref() == Some("root-registry"), Ordering::Relaxed);
    IMPORT_DATUM.store(std::env::args().nth(4).as_deref() == Some("datum"), Ordering::Relaxed);
    INDEX_BYTES.store(index_bytes, Ordering::Relaxed);
    // Slot growth precedes its index reservation. The error message below
    // verifies that the rejected request belongs to heap bookkeeping.
    SLOT_MINIMUM.store(index_bytes * 32, Ordering::Relaxed);
    let mut vm = Vm::default();
    let kind = HostType::<usize>::new("bookkeeping-probe").unwrap();
    let reference = kind.wrap(42).unwrap();
    let survivor = vm.import_reference(reference.clone()).unwrap();
    let pair = vm
        .import_value(&Datum::list(vec![Datum::Boolean(true)]), true)
        .unwrap();
    let function = NativeFunction::new(0, 0, move |context, _| {
        let mut held = Vec::<Root>::with_capacity(8192);
        SAW_SLOT_GROWTH.store(ROOT_REGISTRY.load(Ordering::Relaxed), Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        for _ in 0..8192 {
            let before = context.resources();
            let imported = if IMPORT_DATUM.load(Ordering::Relaxed) {
                context.import(&Datum::Boolean(true))
            } else {
                context.import_reference(reference.clone())
            };
            match imported {
                Ok(value) => {
                    held.push(value);
                    IMPORTS.fetch_add(1, Ordering::Relaxed);
                }
                Err(error) => {
                    ACTIVE.store(false, Ordering::Relaxed);
                    assert_eq!(context.resources(), before);
                    assert_eq!(error.kind, ErrorKind::Resource);
                    assert_eq!(
                        error.message,
                        if ROOT_REGISTRY.load(Ordering::Relaxed) {
                            "Host root registry allocation failed"
                        } else {
                            "Managed heap slot bookkeeping allocation failed"
                        }
                    );
                    return Err(error);
                }
            }
        }
        ACTIVE.store(false, Ordering::Relaxed);
        panic!("did not reject a heap bookkeeping allocation");
    })
    .unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "bookkeeping probe",
            vec![1],
            BTreeMap::from([("inject".into(), function)]),
        )
        .unwrap(),
    )
    .unwrap();
    let failure = vm
        .eval("(import (rnrs) (bookkeeping probe)) (guard (c (else 'swallowed)) (inject))")
        .unwrap_err();
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), index_bytes);
    vm.collect_garbage();
    assert_eq!(
        *kind.unwrap(&vm.export_reference(&survivor).unwrap()).unwrap(),
        42
    );
    assert_eq!(vm.write_value(&pair).unwrap(), "(#t)");
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    let next = vm.import_reference(kind.wrap(7).unwrap()).unwrap();
    assert_eq!(*kind.unwrap(&vm.export_reference(&next).unwrap()).unwrap(), 7);
    println!(
        "{index_bytes}\t{}\t{}\ttrue",
        FAILED_BYTES.load(Ordering::Relaxed),
        IMPORTS.load(Ordering::Relaxed)
    );
}
