#![cfg(all(feature = "std", feature = "test-support"))]
use parrot_scheme_rust::{EngineConfig, ErrorKind, OsFileSystem, test_support};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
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

fn scenario(mode: &str, persistent: bool) {
    let directory = std::env::temp_dir();
    assert!(directory.is_absolute());
    let attempt = || -> Result<(), ErrorKind> {
        match mode {
            "engine" => EngineConfig::try_default().map(drop).map_err(|e| e.kind),
            "session" => test_support::try_file_session().map_err(|e| e.kind),
            "relative" => OsFileSystem::in_directory_from(&directory, ".")
                .map(drop)
                .map_err(|e| {
                    assert_eq!(e.kind(), std::io::ErrorKind::OutOfMemory);
                    ErrorKind::Resource
                }),
            "directory" => OsFileSystem::in_directory(&directory)
                .map(drop)
                .map_err(|e| {
                    assert_eq!(e.kind(), std::io::ErrorKind::OutOfMemory);
                    ErrorKind::Resource
                }),
            _ => unreachable!(),
        }
    };
    arm(0, 0, false);
    let measured = attempt();
    stop();
    measured.unwrap();
    let count = COUNT.load(Ordering::Relaxed);
    assert!(count > 0);
    for ordinal in 1..=count {
        arm(ordinal, 0, persistent);
        let result = attempt();
        stop();
        assert!(DENIALS.load(Ordering::Relaxed) > 0);
        assert_eq!(result.unwrap_err(), ErrorKind::Resource);
        attempt().unwrap();
    }
    println!("filesystem-recovery mode={mode} persistent={persistent} requests={count}");
}
fn run(name: &str, mode: &str) {
    const CHILD: &str = "SCHEME_FILESYSTEM_ALLOCATION_CHILD";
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
fn engine_default_filesystem_recovers() {
    run("engine_default_filesystem_recovers", "engine");
}
#[test]
fn vm_filesystem_session_recovers() {
    run("vm_filesystem_session_recovers", "session");
}
#[test]
fn absolute_directory_storage_recovers() {
    run("absolute_directory_storage_recovers", "directory");
}

#[test]
fn host_conversion_and_handle_cloning_need_no_allocation() {
    let _serial = SERIAL.lock().unwrap();
    let host = std::sync::Arc::new(OsFileSystem);
    let builtin = OsFileSystem::in_directory(std::env::temp_dir()).unwrap();
    arm(1, 0, true);
    let converted: parrot_scheme_rust::FileSystemHandle = host.into();
    let copy = builtin.clone();
    let host_copy = converted.clone();
    stop();
    assert_eq!(DENIALS.load(Ordering::Relaxed), 0);
    let mut vm = parrot_scheme_rust::Vm::new(parrot_scheme_rust::Limits::default()).unwrap();
    vm.set_filesystem_handle(Some(copy)).unwrap();
    assert_eq!(vm.eval("(file-exists? \".\")").unwrap().values, ["#t"]);
    vm.set_filesystem_handle(Some(host_copy)).unwrap();
    assert_eq!(vm.eval("(file-exists? \".\")").unwrap().values, ["#t"]);
    vm.set_filesystem_handle(None).unwrap();
    assert_eq!(
        vm.eval("(file-exists? \".\")").unwrap_err().kind,
        ErrorKind::Unsupported
    );
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}

#[test]
fn explicit_base_relative_directory_recovers() {
    run("explicit_base_relative_directory_recovers", "relative");
}

#[test]
fn explicit_base_directory_policy_and_engine_adapter() {
    let _serial = SERIAL.lock().unwrap();
    let absolute = std::env::temp_dir();
    arm(1, 0, true);
    let invalid = OsFileSystem::in_directory_from("relative", ".");
    stop();
    assert_eq!(DENIALS.load(Ordering::Relaxed), 0);
    assert_eq!(
        invalid.err().unwrap().kind(),
        std::io::ErrorKind::InvalidInput
    );
    // 绝对目录忽略基准；相对目录始终从显式基准解析。
    assert!(
        OsFileSystem::in_directory_from("unused", &absolute)
            .unwrap()
            .exists(".")
            .unwrap()
    );
    let config = EngineConfig::try_default()
        .unwrap()
        .with_working_directory_from(&absolute, ".")
        .unwrap();
    let mut engine = parrot_scheme_rust::Engine::try_new(config).unwrap();
    assert_eq!(
        engine.evaluate("(file-exists? \".\")").unwrap().values,
        ["#t"]
    );
    engine.close().unwrap();
}
