#![cfg(feature = "std")]

use parrot_scheme_rust::{Engine, ErrorKind, Fiber, FiberState, Interaction};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

// 只记录当前调用线程；分配器回调不申请内存。末尾窗口保存真正发给 System 的请求。
const WINDOW: usize = 16;
static COUNT: AtomicUsize = AtomicUsize::new(0);
static SIZES: [AtomicUsize; WINDOW] = [const { AtomicUsize::new(0) }; WINDOW];
static DENY_AT: AtomicUsize = AtomicUsize::new(0);
static DENIED_BYTES: AtomicUsize = AtomicUsize::new(0);
static DENIALS: AtomicUsize = AtomicUsize::new(0);
static PERSISTENT: AtomicBool = AtomicBool::new(false);
thread_local! {
    static OBSERVE: Cell<bool> = const { Cell::new(false) };
}

fn refuse(size: usize) -> bool {
    if !OBSERVE.try_with(Cell::get).unwrap_or(false) {
        return false;
    }
    let index = COUNT.fetch_add(1, Ordering::Relaxed);
    SIZES[index % WINDOW].store(size, Ordering::Relaxed);
    if index + 1 == DENY_AT.load(Ordering::Relaxed)
        || (PERSISTENT.load(Ordering::Relaxed) && DENIALS.load(Ordering::Relaxed) != 0)
    {
        if DENIALS.fetch_add(1, Ordering::Relaxed) == 0 {
            DENIED_BYTES.store(size, Ordering::Relaxed);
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
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if refuse(size) {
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
static ALLOCATOR: Allocator = Allocator;

enum Execution {
    Fiber(Fiber),
    Interaction(Interaction),
}
impl Execution {
    fn verify(&self) {
        match self {
            Self::Fiber(fiber) => {
                while !fiber.is_terminal() {
                    assert_ne!(fiber.run_slice(4096).unwrap(), FiberState::Waiting);
                }
                assert_eq!(fiber.result().unwrap().values, ["42"]);
            }
            Self::Interaction(interaction) => {
                assert_eq!(
                    interaction
                        .evaluate("retry.ss", "(+ 20 22)")
                        .unwrap()
                        .values,
                    ["42"]
                );
            }
        }
    }
}

fn create(engine: &mut Engine, fiber: bool) -> parrot_scheme_rust::Result<Execution> {
    if fiber {
        engine.start("(+ 20 22)").map(Execution::Fiber)
    } else {
        engine.interaction().map(Execution::Interaction)
    }
}

fn prepare(fiber: bool, existing: usize) -> (Engine, Vec<Execution>) {
    let mut engine = Engine::try_default().unwrap();
    // 相反种类的旧句柄让待测登记表仍为空，同时可检查失败未破坏原 Engine。
    let mut survivors = vec![create(&mut engine, !fiber).unwrap()];
    for _ in 0..existing {
        survivors.push(create(&mut engine, fiber).unwrap());
    }
    (engine, survivors)
}

fn measure(fiber: bool, existing: usize) -> (usize, [(usize, usize); 2]) {
    let (mut engine, survivor) = prepare(fiber, existing);
    COUNT.store(0, Ordering::Relaxed);
    OBSERVE.with(|active| active.set(true));
    let result = create(&mut engine, fiber);
    OBSERVE.with(|active| active.set(false));
    let count = COUNT.load(Ordering::Relaxed);
    assert!(count >= 2);
    let tail = [count - 1, count].map(|ordinal| {
        (
            ordinal,
            SIZES[(ordinal - 1) % WINDOW].load(Ordering::Relaxed),
        )
    });
    result.unwrap().verify();
    for old in &survivor {
        old.verify();
    }
    engine.close().unwrap();
    (count, tail)
}

fn scenario(fiber: bool, registry: bool, persistent: bool, existing: usize) {
    let first = measure(fiber, existing);
    let second = measure(fiber, existing);
    assert_eq!(first, second, "拒绝前两次校准必须一致");
    let mut tail = first.1;
    tail.sort_by_key(|(_, bytes)| *bytes);
    let (ordinal, bytes) = tail[usize::from(!registry)];
    assert_eq!(
        tail[0].1,
        (if existing == 0 { 4 } else { 8 }) * std::mem::size_of::<usize>()
    );
    assert!(
        tail[1].1 > 1024,
        "执行状态是末尾的大对象，不能误拒绝其它申请"
    );
    let (mut engine, survivor) = prepare(fiber, existing);
    COUNT.store(0, Ordering::Relaxed);
    DENY_AT.store(ordinal, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    OBSERVE.with(|active| active.set(true));
    let result = create(&mut engine, fiber);
    OBSERVE.with(|active| active.set(false));
    let denied = DENIED_BYTES.load(Ordering::Relaxed);
    let denials = DENIALS.load(Ordering::Relaxed);
    DENY_AT.store(0, Ordering::Relaxed);
    PERSISTENT.store(false, Ordering::Relaxed);
    let error = match result {
        Ok(_) => panic!("目标分配必须返回资源错误"),
        Err(error) => error,
    };
    assert_eq!(denied, bytes);
    assert!(denials >= 1);
    assert_eq!(error.kind, ErrorKind::Resource);
    if !persistent {
        let expected = if registry {
            if fiber {
                "Fiber registry allocation failed"
            } else {
                "Interaction registry allocation failed"
            }
        } else {
            "Execution state allocation failed"
        };
        assert_eq!(error.message, expected);
    }
    for old in &survivor {
        old.verify();
    }
    create(&mut engine, fiber).unwrap().verify();
    engine.close().unwrap();
    engine.close().unwrap();
    println!(
        "publication-recovery fiber={fiber} registry={registry} persistent={persistent} ordinal={ordinal} bytes={bytes} denials={denials} old_handle=true retry=true"
    );
}

fn run_case(name: &str, fiber: bool, registry: bool, existing: usize) {
    const CHILD: &str = "SCHEME_ENGINE_PUBLICATION_CHILD";
    if let Ok(mode) = std::env::var(CHILD) {
        scenario(fiber, registry, mode == "persistent", existing);
        return;
    }
    let mut failures = Vec::new();
    for mode in ["single", "persistent"] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture", "--test-threads=1"])
            .env(CHILD, mode)
            .output()
            .unwrap();
        print!("{}", String::from_utf8_lossy(&output.stdout));
        if !output.status.success() {
            failures.push(format!(
                "{mode}: {} {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn fiber_state_publication_recovers() {
    run_case("fiber_state_publication_recovers", true, false, 0);
}
#[test]
fn fiber_registry_publication_recovers() {
    run_case("fiber_registry_publication_recovers", true, true, 0);
}
#[test]
fn interaction_state_publication_recovers() {
    run_case("interaction_state_publication_recovers", false, false, 0);
}
#[test]
fn interaction_registry_publication_recovers() {
    run_case("interaction_registry_publication_recovers", false, true, 0);
}

#[test]
fn interaction_registry_growth_preserves_live_sessions() {
    run_case(
        "interaction_registry_growth_preserves_live_sessions",
        false,
        true,
        4,
    );
}
