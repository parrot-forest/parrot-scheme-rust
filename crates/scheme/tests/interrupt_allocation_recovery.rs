#![cfg(feature = "std")]

use parrot_scheme_rust::{
    Cancellation, Datum, Engine, Error, ErrorKind, HostOutcome, Limits, NativeFunction,
    NativeLibrary, PendingToken, RunState, ThreadInterrupt, Vm,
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
        "interrupt-recovery message={message:?} persistent={persistent} bytes={} denials={}",
        DENIED.load(Ordering::Relaxed),
        DENIALS.load(Ordering::Relaxed)
    );
}

fn cold_owner_wait(persistent: bool) {
    let mut engine = Engine::try_default().unwrap();
    arm(1, 0, persistent);
    finish(
        engine.await_work(Duration::ZERO),
        "Thread interrupt allocation failed",
        persistent,
    );
    let interrupt = ThreadInterrupt::current();
    assert!(!interrupt.take());
    // 克隆与已初始化线程的读取不得再申请共享状态。
    arm(1, 0, true);
    let same = ThreadInterrupt::current();
    stop();
    assert_eq!(DENIALS.load(Ordering::Relaxed), 0);
    same.interrupt();
    assert!(interrupt.take());
    assert!(!same.is_interrupted());
    assert!(!engine.await_work(Duration::ZERO).unwrap());
    assert_eq!(engine.evaluate("42").unwrap().values, ["42"]);
    engine.close().unwrap();
}

#[derive(Default)]
struct Hooks {
    cancels: AtomicUsize,
    closes: AtomicUsize,
    token: Mutex<Option<PendingToken>>,
}
fn cold_pending_call(persistent: bool) {
    let hooks = Arc::new(Hooks::default());
    let state = hooks.clone();
    let function = NativeFunction::asynchronous(0, 0, move |context, _| {
        let cancel = state.clone();
        let close = state.clone();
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
        *state.token.lock().unwrap() = Some(token.clone());
        arm(1, 0, persistent);
        Ok(HostOutcome::Pending(token))
    })
    .unwrap();
    let mut vm = Vm::new(Limits::default()).unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "probe cold",
            vec![1],
            BTreeMap::from([("wait".into(), function)]),
        )
        .unwrap(),
    )
    .unwrap();
    // 手工分片取得过程，保持当前线程的中断共享状态未初始化。
    vm.start("(import (rnrs) (probe cold)) (lambda () (wait))")
        .unwrap();
    let prepared = loop {
        if let RunState::Complete(value) = vm.run_slice(4096).unwrap() {
            break value;
        }
    };
    finish(
        vm.call_value(&prepared.objects[0], &[]),
        "Thread interrupt allocation failed",
        persistent,
    );
    assert!(!vm.is_running());
    assert!(vm.pending_operation().is_none());
    assert_eq!(hooks.cancels.load(Ordering::Relaxed), 1);
    assert_eq!(hooks.closes.load(Ordering::Relaxed), 1);
    assert!(
        !hooks
            .token
            .lock()
            .unwrap()
            .take()
            .unwrap()
            .succeed(vec![Datum::Boolean(true)])
            .unwrap()
    );
    assert!(!ThreadInterrupt::current().take());
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}

fn cold_native_interrupt(persistent: bool) {
    let function = NativeFunction::asynchronous(0, 0, move |_, _| {
        let error = Error::try_message(ErrorKind::Interrupted, "probe interrupted");
        arm(1, 0, persistent);
        Err(error)
    })
    .unwrap();
    let mut vm = Vm::new(Limits::default()).unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "probe cold",
            vec![1],
            BTreeMap::from([("interrupt".into(), function)]),
        )
        .unwrap(),
    )
    .unwrap();
    vm.start("(import (rnrs) (probe cold)) (interrupt)")
        .unwrap();
    let result = loop {
        match vm.run_slice(4096) {
            Err(e) => break e,
            Ok(RunState::Yielded) => (),
            _ => panic!("expected interrupt failure"),
        }
    };
    stop();
    assert!(DENIALS.load(Ordering::Relaxed) > 0);
    assert_eq!(result.kind, ErrorKind::Cancelled);
    assert!(!vm.is_running());
    // 无内存时的宿主中断必须保留，之后第一次导出共享句柄仍可读出。
    assert!(ThreadInterrupt::current().take());
    assert!(!ThreadInterrupt::current().is_interrupted());
    vm.set_cancellation(Cancellation::try_new().unwrap())
        .unwrap();
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    println!("interrupt-conversion persistent={persistent} cancelled=true retry=true");
}
fn run(name: &str, scenario: impl Fn(bool)) {
    const CHILD: &str = "SCHEME_INTERRUPT_ALLOCATION_CHILD";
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
fn cold_owner_wait_recovers() {
    run("cold_owner_wait_recovers", cold_owner_wait);
}
#[test]
fn cold_pending_call_retires_and_recovers() {
    run("cold_pending_call_retires_and_recovers", cold_pending_call);
}
#[test]
fn cold_native_interrupt_preserves_flag_and_recovers() {
    run(
        "cold_native_interrupt_preserves_flag_and_recovers",
        cold_native_interrupt,
    );
}

fn interrupted_export(persistent: bool) {
    let function = NativeFunction::asynchronous(0, 0, |_, _| {
        Err(Error::try_message(
            ErrorKind::Interrupted,
            "probe interrupted",
        ))
    })
    .unwrap();
    let mut vm = Vm::new(Limits::default()).unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "probe export",
            vec![1],
            BTreeMap::from([("interrupt".into(), function)]),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        vm.eval("(import (rnrs) (probe export)) (interrupt)")
            .unwrap_err()
            .kind,
        ErrorKind::Cancelled
    );
    arm(1, 0, persistent);
    finish(
        ThreadInterrupt::try_current(),
        "Thread interrupt allocation failed",
        persistent,
    );
    let handle = ThreadInterrupt::try_current().unwrap();
    assert!(handle.take());
    assert!(!ThreadInterrupt::try_current().unwrap().take());
    vm.set_cancellation(Cancellation::try_new().unwrap())
        .unwrap();
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}
#[test]
fn failed_export_preserves_recorded_interrupt() {
    run(
        "failed_export_preserves_recorded_interrupt",
        interrupted_export,
    );
}
