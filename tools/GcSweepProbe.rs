use parrot_scheme_rust::{Datum, HostType, Root, Vm};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct Injected;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static REJECT: AtomicBool = AtomicBool::new(false);
static MAXIMUM: AtomicUsize = AtomicUsize::new(0);
static TOTAL: AtomicUsize = AtomicUsize::new(0);
static FAILURES: AtomicUsize = AtomicUsize::new(0);
fn observe(size: usize) -> bool {
    if !ACTIVE.load(Ordering::Relaxed) {
        return false;
    }
    MAXIMUM.fetch_max(size, Ordering::Relaxed);
    TOTAL.fetch_add(size, Ordering::Relaxed);
    if size >= 65536 && REJECT.load(Ordering::Relaxed) {
        FAILURES.fetch_add(1, Ordering::Relaxed);
        true
    } else {
        false
    }
}
unsafe impl GlobalAlloc for Injected {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if observe(layout.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(layout) }
        }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if observe(layout.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc_zeroed(layout) }
        }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if observe(size) {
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
    let args: Vec<String> = std::env::args().collect();
    let objects: usize = args[1].parse().unwrap();
    let reject = args[2] == "reject";
    let mut vm = Vm::default();
    let kind = HostType::<usize>::new("sweep-probe").unwrap();
    let reference = kind.wrap(42).unwrap();
    let survivor = vm.import_reference(reference.clone()).unwrap();
    let pair = vm
        .import_value(&Datum::list(vec![Datum::Boolean(true)]), true)
        .unwrap();
    let mut held = Vec::<Root>::with_capacity(objects);
    for _ in 0..objects {
        held.push(vm.import_reference(reference.clone()).unwrap());
    }
    // 仅测清扫大量已失去根的槽，不让编译或导入阶段混入窗口。
    drop(held);
    REJECT.store(reject, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    vm.collect_garbage();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(
        *kind
            .unwrap(&vm.export_reference(&survivor).unwrap())
            .unwrap(),
        42
    );
    assert_eq!(vm.write_value(&pair).unwrap(), "(#t)");
    assert!(vm.statistics().heap_objects < 1024);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    let next = vm.import_reference(reference).unwrap();
    assert_eq!(
        *kind.unwrap(&vm.export_reference(&next).unwrap()).unwrap(),
        42
    );
    println!(
        "{objects}\t{}\t{}\t{}\t{}",
        MAXIMUM.load(Ordering::Relaxed),
        TOTAL.load(Ordering::Relaxed),
        FAILURES.load(Ordering::Relaxed),
        vm.statistics().heap_objects
    );
}
