#![cfg(feature = "std")]

use parrot_scheme_rust::{
    Datum, Engine, EngineConfig, ErrorKind, HostOutcome, LibrarySet, Limits, NativeFunction,
    NativeLibrary, PendingToken, ThreadInterrupt, Vm,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

fn finish<T>(result: parrot_scheme_rust::Result<T>, message: &str, persistent: bool) {
    stop();
    let error = match result {
        Ok(_) => panic!("expected allocation refusal"),
        Err(error) => error,
    };
    assert!(DENIALS.load(Ordering::Relaxed) > 0);
    assert_eq!(error.kind, ErrorKind::Resource);
    if !persistent {
        assert_eq!(error.message, message);
    }
    println!(
        "wake-recovery message={message:?} persistent={persistent} bytes={} denials={}",
        DENIED.load(Ordering::Relaxed),
        DENIALS.load(Ordering::Relaxed)
    );
}

fn signal_trace() -> Vec<usize> {
    let config = EngineConfig::try_default().unwrap();
    arm(0, 0, false);
    let result = Engine::try_with_libraries(config, LibrarySet::default());
    stop();
    let count = COUNT.load(Ordering::Relaxed);
    assert!((2..=4).contains(&count));
    let trace = SIZES[..count]
        .iter()
        .map(|s| s.load(Ordering::Relaxed))
        .collect();
    result.unwrap().close().unwrap();
    trace
}

fn engine_signal(persistent: bool) {
    let first = signal_trace();
    assert_eq!(first, signal_trace());
    let (index, &bytes) = first.iter().enumerate().max_by_key(|(_, n)| *n).unwrap();
    assert!(bytes > 2 * std::mem::size_of::<usize>());
    let config = EngineConfig::try_default().unwrap();
    arm(index + 1, 0, persistent);
    let result = Engine::try_with_libraries(config, LibrarySet::default());
    finish(result, "Wake signal allocation failed", persistent);
    assert_eq!(DENIED.load(Ordering::Relaxed), bytes);
    let mut engine = Engine::try_default().unwrap();
    assert_eq!(engine.evaluate("42").unwrap().values, ["42"]);
    engine.close().unwrap();
}

fn pending_signal(persistent: bool) {
    let bytes = *signal_trace().iter().max().unwrap();
    let trace = || {
        let libraries = LibrarySet::only(&[]).unwrap();
        arm(0, 0, false);
        let result = Vm::with_libraries(Limits::default(), libraries);
        stop();
        let count = COUNT.load(Ordering::Relaxed).min(WINDOW);
        let trace: Vec<_> = SIZES[..count]
            .iter()
            .map(|s| s.load(Ordering::Relaxed))
            .collect();
        drop(result.unwrap());
        trace
    };
    let first = trace();
    let second = trace();
    let word = std::mem::size_of::<usize>();
    // operation identity 的三个连续空共享句柄之后发布唤醒状态。
    let locate = |trace: &[usize]| {
        trace
            .windows(3)
            .enumerate()
            .filter_map(|(i, window)| {
                if window != [word, word, word] {
                    return None;
                }
                if trace.get(i + 3) == Some(&bytes) {
                    Some(i + 4)
                } else if trace.get(i + 4) == Some(&bytes) {
                    Some(i + 5)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    let candidates = locate(&first);
    assert_eq!(
        candidates,
        locate(&second),
        "unstable pending signal position"
    );
    assert_eq!(
        candidates.len(),
        1,
        "ambiguous pending signal trace: {first:?}"
    );
    let libraries = LibrarySet::only(&[]).unwrap();
    arm(candidates[0], 0, persistent);
    let result = Vm::with_libraries(Limits::default(), libraries);
    finish(result, "Pending wake signal allocation failed", persistent);
    assert_eq!(DENIED.load(Ordering::Relaxed), bytes);
    let mut vm = Vm::new(Limits::default()).unwrap();
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}

fn await_subscription(persistent: bool, existing: usize) {
    let interrupt = ThreadInterrupt::current();
    assert!(!interrupt.take());
    let mut previous = Vec::new();
    for _ in 0..existing {
        let engine = Engine::try_default().unwrap();
        assert!(!engine.await_work(Duration::ZERO).unwrap());
        previous.push(engine);
    }
    let mut engine = Engine::try_default().unwrap();
    arm(1, 0, persistent);
    let result = engine.await_work(Duration::ZERO);
    finish(result, "Wake subscription allocation failed", persistent);
    assert_eq!(
        DENIED.load(Ordering::Relaxed),
        (if existing == 0 { 4 } else { 8 }) * std::mem::size_of::<usize>()
    );
    assert!(!engine.await_work(Duration::ZERO).unwrap());
    // 重复订阅不申请新槽，即使下一次任何申请都将失败也可正常检查。
    arm(1, 0, true);
    let duplicate = engine.await_work(Duration::ZERO);
    stop();
    assert!(!duplicate.unwrap());
    assert_eq!(DENIALS.load(Ordering::Relaxed), 0);
    interrupt.interrupt();
    assert_eq!(
        engine.await_work(Duration::ZERO).unwrap_err().kind,
        ErrorKind::Interrupted
    );
    assert_eq!(engine.evaluate("42").unwrap().values, ["42"]);
    engine.close().unwrap();
    for mut old in previous {
        old.close().unwrap();
    }
}

#[derive(Default)]
struct Hooks {
    cancels: AtomicUsize,
    closes: AtomicUsize,
    token: Mutex<Option<PendingToken>>,
}
fn pending_configuration(persistent: bool, hooks: Arc<Hooks>) -> EngineConfig {
    let function = NativeFunction::asynchronous(0, 0, move |context, _| {
        let cancel = hooks.clone();
        let close = hooks.clone();
        let token = context.pending(
            Duration::from_secs(2),
            move || {
                cancel.cancels.fetch_add(1, Ordering::Relaxed);
                Ok(())
            },
            move || {
                close.closes.fetch_add(1, Ordering::Relaxed);
                Ok(())
            },
        )?;
        *hooks.token.lock().unwrap() = Some(token.clone());
        // pending 发布之后的首个弱订阅槽申请。只影响当前 owner 线程。
        arm(0, 4 * std::mem::size_of::<usize>(), persistent);
        Ok(HostOutcome::Pending(token))
    })
    .unwrap();
    EngineConfig {
        native_libraries: vec![
            NativeLibrary::new(
                "probe wake",
                vec![1],
                BTreeMap::from([("wait".into(), function)]),
            )
            .unwrap(),
        ],
        ..EngineConfig::try_default().unwrap()
    }
}

fn pending_subscription(persistent: bool, entry: &str) {
    ThreadInterrupt::current(); // 冷初始化是另一个独立入口，本例拒绝订阅扩容。
    let hooks = Arc::new(Hooks::default());
    let config = pending_configuration(persistent, hooks.clone());
    let source = "(import (rnrs) (probe wake)) (wait)";
    match entry {
        "vm" => {
            let mut vm = Vm::new(Limits::default()).unwrap();
            vm.add_native_library(config.native_libraries[0].clone())
                .unwrap();
            vm.enable_interaction().unwrap();
            vm.eval("(define kept 42)").unwrap();
            finish(
                vm.eval(source),
                "Wake subscription allocation failed",
                persistent,
            );
            assert!(!vm.is_running());
            assert!(vm.pending_operation().is_none());
            assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
        }
        "engine" => {
            let mut engine = Engine::try_new(config).unwrap();
            finish(
                engine.evaluate(source),
                "Wake subscription allocation failed",
                persistent,
            );
            assert_eq!(engine.evaluate("42").unwrap().values, ["42"]);
            engine.close().unwrap();
        }
        "interaction" => {
            let mut engine = Engine::try_new(config).unwrap();
            let interaction = engine.interaction().unwrap();
            interaction
                .evaluate("before.ss", "(define kept 42)")
                .unwrap();
            finish(
                interaction.evaluate("wait.ss", source),
                "Wake subscription allocation failed",
                persistent,
            );
            assert!(interaction.is_terminal().unwrap());
            assert_eq!(
                interaction.evaluate("after.ss", "kept").unwrap().values,
                ["42"]
            );
            engine.close().unwrap();
        }
        _ => unreachable!(),
    }
    assert_eq!(hooks.cancels.load(Ordering::Relaxed), 1);
    assert_eq!(hooks.closes.load(Ordering::Relaxed), 1);
    let token = hooks.token.lock().unwrap().take().unwrap();
    assert!(!token.succeed(vec![Datum::Boolean(true)]).unwrap());
}

// Arm on close so the next allocation belongs to the VM importing results,
// not the host publishing the completion or the scheduler waking the VM.
fn pending_result_bundle(persistent: bool, rooted: bool) {
    let hooks = Arc::new(Hooks::default());
    let publish = hooks.clone();
    let function = NativeFunction::asynchronous(0, 0, move |context, _| {
        let cancel = publish.clone();
        let close = publish.clone();
        let token = context.pending(
            Duration::from_secs(5),
            move || {
                cancel.cancels.fetch_add(1, Ordering::Relaxed);
                Ok(())
            },
            move || {
                if close.closes.fetch_add(1, Ordering::Relaxed) == 0 {
                    arm(1, 0, persistent);
                }
                Ok(())
            },
        )?;
        let results = [true, false, true, false, true].map(Datum::Boolean);
        if rooted {
            let mut roots = Vec::new();
            for value in &results {
                roots.push(context.import(value)?);
            }
            assert!(token.succeed_values(roots)?);
        } else {
            assert!(token.succeed(results.into())?);
        }
        *publish.token.lock().unwrap() = Some(token.clone());
        Ok(HostOutcome::Pending(token))
    })
    .unwrap();
    let mut vm = Vm::new(Limits::default()).unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "probe results",
            vec![1],
            [("receive".into(), function)].into(),
        )
        .unwrap(),
    )
    .unwrap();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept (vector 42))").unwrap();
    let source = "(import (rnrs) (probe results)) (receive)";
    let message = if rooted {
        "Host value list allocation failed"
    } else {
        "Pending result allocation failed"
    };
    finish(vm.eval(source), message, persistent);
    assert_eq!(hooks.closes.load(Ordering::Relaxed), 1);
    assert!(!vm.is_running());
    assert!(vm.pending_operation().is_none());
    let old = hooks.token.lock().unwrap().take().unwrap();
    assert!(old.is_retired());
    assert!(!old.succeed(Vec::new()).unwrap());
    vm.collect_garbage();
    assert_eq!(vm.eval("(vector-ref kept 0)").unwrap().values, ["42"]);
    assert_eq!(
        vm.eval(source).unwrap().values,
        ["#t", "#f", "#t", "#f", "#t"]
    );
    assert_eq!(hooks.closes.load(Ordering::Relaxed), 2);
    assert_eq!(hooks.cancels.load(Ordering::Relaxed), 0);
}

#[test]
fn pending_result_bundle_data_recovers() {
    run("pending_result_bundle_data_recovers", |persistent| {
        pending_result_bundle(persistent, false)
    });
}

#[test]
fn pending_result_bundle_roots_recovers() {
    run("pending_result_bundle_roots_recovers", |persistent| {
        pending_result_bundle(persistent, true)
    });
}

fn run(name: &str, scenario: impl Fn(bool)) {
    const CHILD: &str = "SCHEME_WAKE_ALLOCATION_CHILD";
    if let Ok(mode) = std::env::var(CHILD) {
        scenario(mode == "persistent");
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
fn engine_signal_real_allocation_recovers() {
    run("engine_signal_real_allocation_recovers", engine_signal);
}
#[test]
fn pending_signal_real_allocation_recovers() {
    run("pending_signal_real_allocation_recovers", pending_signal);
}
#[test]
fn await_work_subscription_recovers() {
    run("await_work_subscription_recovers", |p| {
        await_subscription(p, 0)
    });
}
#[test]
fn await_work_subscription_growth_recovers() {
    run("await_work_subscription_growth_recovers", |p| {
        await_subscription(p, 4)
    });
}
#[test]
fn vm_pending_subscription_retires_and_recovers() {
    run("vm_pending_subscription_retires_and_recovers", |p| {
        pending_subscription(p, "vm")
    });
}
#[test]
fn engine_pending_subscription_retires_and_recovers() {
    run("engine_pending_subscription_retires_and_recovers", |p| {
        pending_subscription(p, "engine")
    });
}
#[test]
fn interaction_pending_subscription_retires_and_recovers() {
    run(
        "interaction_pending_subscription_retires_and_recovers",
        |p| pending_subscription(p, "interaction"),
    );
}
