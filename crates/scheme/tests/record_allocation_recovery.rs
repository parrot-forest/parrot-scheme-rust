#![cfg(all(feature = "std", feature = "test-support"))]

use parrot_scheme_rust::{ErrorKind, test_support::RealmRecordProbe};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const WINDOW: usize = 2_048;
static COUNT: AtomicUsize = AtomicUsize::new(0);
static SIZES: [AtomicUsize; WINDOW] = [const { AtomicUsize::new(0) }; WINDOW];
static ORDINAL: AtomicUsize = AtomicUsize::new(0);
static EXACT: AtomicUsize = AtomicUsize::new(0);
static PERSISTENT: AtomicBool = AtomicBool::new(false);
static DENIALS: AtomicUsize = AtomicUsize::new(0);
static DENIED: AtomicUsize = AtomicUsize::new(0);
thread_local! { static ACTIVE: Cell<bool> = const { Cell::new(false) }; }

fn arm(ordinal: usize, exact: usize, persistent: bool) {
    COUNT.store(0, Ordering::Relaxed);
    ORDINAL.store(ordinal, Ordering::Relaxed);
    EXACT.store(exact, Ordering::Relaxed);
    DENIALS.store(0, Ordering::Relaxed);
    DENIED.store(0, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    ACTIVE.with(|active| active.set(true));
}
fn stop() {
    ACTIVE.with(|active| active.set(false));
}
fn refuse(size: usize) -> bool {
    if !ACTIVE.try_with(Cell::get).unwrap_or(false) {
        return false;
    }
    let index = COUNT.fetch_add(1, Ordering::Relaxed);
    if index < WINDOW {
        SIZES[index].store(size, Ordering::Relaxed);
    }
    let prior = DENIALS.load(Ordering::Relaxed);
    let first = prior == 0
        && ((ORDINAL.load(Ordering::Relaxed) != 0 && index + 1 == ORDINAL.load(Ordering::Relaxed))
            || (EXACT.load(Ordering::Relaxed) != 0 && size == EXACT.load(Ordering::Relaxed)));
    if first || (prior != 0 && PERSISTENT.load(Ordering::Relaxed)) {
        if DENIALS.fetch_add(1, Ordering::Relaxed) == 0 {
            DENIED.store(size, Ordering::Relaxed);
        }
        true
    } else {
        false
    }
}
struct Allocator;
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refuse(layout.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(layout) }
        }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if refuse(layout.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc_zeroed(layout) }
        }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if refuse(size) {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(ptr, layout, size) }
        }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

fn fixture(
    shared: bool,
    replace: bool,
) -> (RealmRecordProbe, Option<RealmRecordProbe>, (String, String)) {
    let mut probe = RealmRecordProbe::try_new().unwrap();
    probe
        .export("kept", &("kept-rtd".into(), "kept-rcd".into()))
        .unwrap();
    if replace {
        probe
            .export("candidate", &("old-rtd".into(), "old-rcd".into()))
            .unwrap();
    }
    let old = shared.then(|| probe.fork());
    (probe, old, ("new-rtd".into(), "new-rcd".into()))
}

fn scenario(mode: &str, persistent: bool) {
    if mode == "initial" {
        arm(0, 0, false);
        let measured = RealmRecordProbe::try_new();
        stop();
        measured.unwrap();
        let count = COUNT.load(Ordering::Relaxed);
        assert!(count > 0);
        // 最后一笔实际申请是记录表共享块，旧版为 Box 之后的第二次分配。
        let bytes = SIZES[count - 1].load(Ordering::Relaxed);
        arm(count, 0, persistent);
        let result = RealmRecordProbe::try_new();
        stop();
        assert_eq!(DENIED.load(Ordering::Relaxed), bytes);
        assert_eq!(result.err().expect("refusal").kind, ErrorKind::Resource);
        RealmRecordProbe::try_new().unwrap();
        println!("record-recovery mode={mode} persistent={persistent} requests=1");
        return;
    }
    let shared = mode.starts_with("shared");
    let replace = mode.ends_with("replace");
    let (mut probe, _old, record) = fixture(shared, replace);
    arm(0, 0, false);
    let measured = probe.export("candidate", &record);
    stop();
    measured.unwrap();
    let count = COUNT.load(Ordering::Relaxed);
    assert!(count > 0);
    for ordinal in 1..=count {
        let (mut probe, old, record) = fixture(shared, replace);
        arm(ordinal, 0, persistent);
        let result = probe.export("candidate", &record);
        stop();
        assert!(DENIALS.load(Ordering::Relaxed) > 0);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(probe.get("kept").unwrap().0, "kept-rtd");
        assert_eq!(
            probe.get("candidate").map(|p| p.0.as_str()),
            replace.then_some("old-rtd")
        );
        if let Some(old) = old.as_ref() {
            assert_eq!(old.get("kept"), probe.get("kept"));
            assert_eq!(old.get("candidate"), probe.get("candidate"));
        }
        probe.export("candidate", &record).unwrap();
        assert_eq!(probe.get("candidate"), Some(&record));
        if let Some(old) = old.as_ref() {
            assert_eq!(
                old.get("candidate").map(|p| p.0.as_str()),
                replace.then_some("old-rtd")
            );
        }
    }
    println!("record-recovery mode={mode} persistent={persistent} requests={count}");
}

fn run(name: &str, mode: &str) {
    const CHILD: &str = "SCHEME_RECORD_ALLOCATION_CHILD";
    if let Ok(child) = std::env::var(CHILD) {
        scenario(mode, child == "persistent");
        return;
    }
    let mut failures = Vec::new();
    for child in ["single", "persistent"] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture", "--test-threads=1"])
            .env(CHILD, child)
            .output()
            .unwrap();
        print!("{}", String::from_utf8_lossy(&output.stdout));
        if !output.status.success() {
            failures.push(format!(
                "{mode}/{child}: {} {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn initial_record_table_recovers() {
    run("initial_record_table_recovers", "initial");
}
#[test]
fn unique_record_insert_is_transactional() {
    run("unique_record_insert_is_transactional", "unique-insert");
}
#[test]
fn unique_record_replace_is_transactional() {
    run("unique_record_replace_is_transactional", "unique-replace");
}
#[test]
fn shared_record_insert_is_transactional() {
    run("shared_record_insert_is_transactional", "shared-insert");
}
#[test]
fn shared_record_replace_is_transactional() {
    run("shared_record_replace_is_transactional", "shared-replace");
}
