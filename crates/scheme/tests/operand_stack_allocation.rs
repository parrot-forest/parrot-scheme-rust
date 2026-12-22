use parrot_scheme_rust::{Datum, ErrorKind, Root, RunState, Vm};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

#[derive(Clone, Copy, Default)]
struct Injection {
    at: usize,
    persistent: bool,
    requests: usize,
    denied: usize,
    first_size: usize,
    first_denied_size: usize,
    last_size: usize,
    watch_size: usize,
    reject_watched_size: bool,
    skip_watched: usize,
    first_match: usize,
    last_match: usize,
    matches: usize,
}

thread_local! {
    static ACTIVE: Cell<Option<Injection>> = const { Cell::new(None) };
}

fn deny(size: usize) -> bool {
    ACTIVE.with(|cell| {
        let Some(mut state) = cell.get() else {
            return false;
        };
        state.requests += 1;
        state.last_size = size;
        if state.requests == 1 {
            state.first_size = size;
        }
        if size == state.watch_size {
            state.matches += 1;
            if state.first_match == 0 {
                state.first_match = state.requests;
            }
            state.last_match = state.requests;
        }
        let mut reject_watched = state.reject_watched_size && size == state.watch_size;
        if reject_watched && state.skip_watched > 0 {
            state.skip_watched -= 1;
            reject_watched = false;
        }
        let reject = state.requests == state.at
            || (reject_watched && state.denied == 0)
            || (state.persistent && state.denied != 0);
        if reject && state.denied == 0 {
            state.first_denied_size = size;
        }
        state.denied += usize::from(reject);
        cell.set(Some(state));
        reject
    })
}

struct Allocator;
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if deny(layout.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(layout) }
        }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if deny(size) {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(ptr, layout, size) }
        }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

const SOURCE: &str = "(set! retained #t)";

#[cfg(feature = "test-support")]
fn check_startup_denials(full: bool) {
    use parrot_scheme_rust::LibrarySet;
    let libs = if full {
        LibrarySet::default()
    } else {
        LibrarySet::only(&[]).unwrap()
    };
    let measure = |at, persistent| {
        ACTIVE.set(Some(Injection {
            at,
            persistent,
            ..Injection::default()
        }));
        let result = Vm::with_libraries(Default::default(), libs.clone());
        (result, ACTIVE.replace(None).unwrap())
    };
    let (initial, base) = measure(0, false);
    drop(initial.unwrap());
    assert!(base.requests >= 32);
    eprintln!("startup full={full} requests={}", base.requests);
    for i in 1..=32 {
        let at = base.requests * i / 32;
        for persistent in [false, true] {
            let (outcome, trace) = measure(at, persistent);
            assert!(trace.denied > 0);
            let failure = outcome.err().expect("denied startup allocation");
            assert_eq!(failure.kind, ErrorKind::Resource, "allocation {at}");
        }
    }
    let mut recovered = Vm::with_libraries(Default::default(), libs).unwrap();
    assert_eq!(
        recovered.eval("(let ((n 21)) (+ n n))").unwrap().values,
        ["42"]
    );
}

#[cfg(feature = "test-support")]
#[test]
fn sampled_startup_denials_full() {
    check_startup_denials(true)
}

#[cfg(feature = "test-support")]
#[test]
fn sampled_startup_denials_selected() {
    check_startup_denials(false)
}

#[cfg(feature = "test-support")]
#[test]
fn construction_prefix_recovers_from_each_allocation_denial() {
    use parrot_scheme_rust::test_support::observe_condition_initialization;
    ACTIVE.set(Some(Injection::default()));
    let mut before = None;
    let initial = observe_condition_initialization(|| before = ACTIVE.replace(None), || {});
    drop(initial.unwrap());
    let count = before.unwrap().requests;
    eprintln!("construction prefix requests = {count}");
    assert!(count > 0);
    for persistent in [false, true] {
        for at in 1..=count {
            eprintln!("prefix denial request {at}");
            ACTIVE.set(Some(Injection {
                at,
                persistent,
                ..Injection::default()
            }));
            let result = Vm::new(Default::default());
            let trace = ACTIVE.replace(None).unwrap();
            assert!(trace.denied > 0);
            assert_eq!(
                result.err().unwrap().kind,
                ErrorKind::Resource,
                "allocation {at}"
            );
        }
        assert_eq!(
            Vm::new(Default::default())
                .unwrap()
                .eval("42")
                .unwrap()
                .values,
            ["42"]
        );
    }
}

#[cfg(feature = "test-support")]
#[test]
fn construction_reader_allocation_boundaries() {
    use parrot_scheme_rust::test_support::BootstrapProbe;
    ACTIVE.set(Some(Injection::default()));
    let initial = BootstrapProbe::prepare();
    let count = ACTIVE.replace(None).unwrap().requests;
    drop(initial.unwrap());
    eprintln!("construction reader requests = {count}");
    assert!(count > 64);
    for persistent in [false, true] {
        for at in 1..=count {
            eprintln!("reader denial request {at}");
            ACTIVE.set(Some(Injection {
                at,
                persistent,
                ..Injection::default()
            }));
            let result = BootstrapProbe::prepare();
            let trace = ACTIVE.replace(None).unwrap();
            assert!(trace.denied > 0);
            assert_eq!(
                result.err().unwrap().kind,
                ErrorKind::Resource,
                "allocation {at}"
            );
        }
        drop(BootstrapProbe::prepare().unwrap());
    }
}

#[cfg(feature = "std")]
#[test]
fn deadline_poll_without_snapshot_storage_rechecks_every_live_binding() {
    use parrot_scheme_rust::{
        Clock, Engine,
        host_registry::{HostAuthority, HostIdentity, HostRegistry},
    };
    use std::{
        collections::BTreeSet,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        },
        time::Duration,
    };
    struct Time(AtomicU64);
    impl Clock for Time {
        fn now(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }
    let registry = HostRegistry::try_with_manual_deadlines(|| false).unwrap();
    let clock = Arc::new(Time(AtomicU64::new(0)));
    let mut entries = Vec::new();
    for i in 0..5 {
        let mut engine = Engine::default();
        let fiber = engine.start("42").unwrap();
        let id = HostIdentity::for_execution(
            &fiber.execution_identity().unwrap(),
            "task".into(),
            "retry".into(),
            1,
        )
        .unwrap();
        let authority = HostAuthority::new(
            id,
            "trace".into(),
            BTreeSet::new(),
            1,
            Duration::from_secs(1 + i % 2),
            clock.clone(),
        )
        .unwrap();
        let binding = registry.bind(&fiber, authority.clone()).unwrap();
        entries.push((engine, fiber, authority, binding));
    }
    entries[1].3.close();
    for seconds in 0..=2 {
        clock.0.store(seconds * 1_000_000_000, Ordering::SeqCst);
        ACTIVE.set(Some(Injection {
            at: 1,
            persistent: true,
            ..Injection::default()
        }));
        let delay = registry.poll_deadlines();
        let trace = ACTIVE.replace(None).unwrap();
        assert_eq!(trace.requests, 0);
        assert_eq!(delay.is_none(), seconds == 2);
        for (i, (_, _, auth, _)) in entries.iter().enumerate() {
            assert_eq!(auth.is_revoked(), i != 1 && seconds > (i % 2) as u64);
        }
    }
    registry.close();
}

#[cfg(feature = "test-support")]
#[test]
fn selected_bootstrap_allocation_denial_is_recoverable() {
    use parrot_scheme_rust::{LibrarySet, test_support::resolve_selected_bootstrap};

    let selection = LibrarySet::only(&["io ports", "records syntactic", "conditions"]).unwrap();
    for persistent in [false, true] {
        ACTIVE.set(Some(Injection {
            at: 1,
            persistent,
            ..Injection::default()
        }));
        let result = resolve_selected_bootstrap(&selection);
        let trace = ACTIVE.replace(None).unwrap();
        assert!(trace.denied > 0);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert!(resolve_selected_bootstrap(&selection).unwrap() > 0);
    }
}

#[cfg(feature = "test-support")]
#[test]
fn selected_bootstrap_recovers_at_every_dependency_allocation() {
    use parrot_scheme_rust::{LibrarySet, test_support::BootstrapProbe};

    let prepared = BootstrapProbe::prepare().unwrap();
    let selection = LibrarySet::only(&["io ports", "records syntactic", "conditions"]).unwrap();
    let resolve = |at, persistent| {
        ACTIVE.set(Some(Injection {
            at,
            persistent,
            ..Injection::default()
        }));
        let result = prepared.resolve(&selection);
        (result, ACTIVE.replace(None).unwrap())
    };
    let (baseline, trace) = resolve(0, false);
    let count = baseline.unwrap();
    assert!(count > 0 && trace.requests > 0);
    eprintln!(
        "bootstrap graph requests = {} forms = {count}",
        trace.requests
    );
    for persistent in [false, true] {
        for at in 1..=trace.requests {
            let (result, denied) = resolve(at, persistent);
            assert!(denied.denied > 0);
            let err = result.unwrap_err();
            assert_eq!(err.kind, ErrorKind::Resource, "allocation {at}");
            assert_eq!(err.message.is_empty(), persistent, "allocation {at}");
        }
        assert_eq!(prepared.resolve(&selection).unwrap(), count);
    }
}

#[cfg(feature = "test-support")]
#[test]
fn condition_initialization_recovers_from_each_allocation_denial() {
    use parrot_scheme_rust::test_support::observe_condition_initialization;

    let construct = |at, persistent| {
        let mut trace = None;
        let result = observe_condition_initialization(
            || {
                ACTIVE.set(Some(Injection {
                    at,
                    persistent,
                    ..Injection::default()
                }))
            },
            || trace = ACTIVE.replace(None),
        );
        (result, trace.unwrap())
    };
    let (initial, baseline) = construct(0, false);
    drop(initial.unwrap());
    assert!(baseline.requests > 0);
    eprintln!("condition initialization requests = {}", baseline.requests);
    for persistent in [false, true] {
        for at in 1..=baseline.requests {
            let (result, trace) = construct(at, persistent);
            assert!(trace.denied > 0, "missed allocation {at}");
            let err = result.err().expect("incomplete VM must not escape");
            assert_eq!(err.kind, ErrorKind::Resource, "allocation {at}");
            assert_eq!(trace.denied > 1, persistent, "allocation {at}");
            assert_eq!(err.message.is_empty(), persistent, "allocation {at}");
        }
        let mut vm = Vm::new(Default::default()).unwrap();
        vm.try_collect_garbage().unwrap();
        assert_eq!(
            vm.eval("(let ((c (make-i/o-file-is-read-only-error \"a\"))) (list (i/o-error? c) (i/o-error-filename c) (record-type-uid (record-rtd c))))")
                .unwrap().values,
            ["(#t \"a\" parrot:r6rs:&i/o-file-is-read-only)"]
        );
    }
}

#[cfg(feature = "test-support")]
#[test]
fn import_resolution_reuses_cancellation_during_persistent_denial() {
    use parrot_scheme_rust::{Cancellation, LibrarySet, Limits, read, test_support};
    use std::sync::{Arc, atomic::AtomicBool, atomic::Ordering};

    let form = read("(only (rnrs base) +)", &Limits::default())
        .unwrap()
        .remove(0);
    let selection = LibrarySet::only(&["base"]).unwrap();
    for selected in [None, Some(&selection)] {
        for persistent in [false, true] {
            let flag = Arc::new(AtomicBool::new(true));
            let token = Cancellation::try_with_shared_flag(flag.clone()).unwrap();
            ACTIVE.set(Some(Injection {
                at: 1,
                persistent,
                ..Injection::default()
            }));
            let result = test_support::resolve_builtin_import(&form, selected, &token);
            let trace = ACTIVE.replace(None).unwrap();
            assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
            assert!(
                trace.denied > 0,
                "cancel diagnostic must exercise real denial"
            );
            assert!(token.is_cancelled());
            flag.store(false, Ordering::Release);
            assert_eq!(
                test_support::resolve_builtin_import(&form, selected, &token).unwrap(),
                1
            );
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn dynamic_compilation_handoff_preserves_cancellation_without_allocating() {
    use parrot_scheme_rust::{Cancellation, test_support};

    for persistent in [false, true] {
        let token = Cancellation::try_new().unwrap();
        let supplied = token.clone();
        ACTIVE.set(Some(Injection {
            at: 1,
            persistent,
            ..Injection::default()
        }));
        let (replacement, taken) = test_support::take_expansion_cancellation(supplied);
        let trace = ACTIVE.replace(None).unwrap();
        assert_eq!(trace.requests, 0, "handoff must reuse existing storage");
        assert!(!replacement.is_cancelled());
        assert!(!taken.is_cancelled());
        token.cancel();
        assert!(replacement.is_cancelled());
        assert!(taken.is_cancelled());
        let flag = token.shared_flag();
        flag.store(false, std::sync::atomic::Ordering::Release);
        assert!(!replacement.is_cancelled());
        assert!(!taken.is_cancelled());
        replacement.cancel();
        assert!(taken.is_cancelled());
        assert!(token.is_cancelled());
    }
}

#[test]
fn standard_failure_diagnostic_allocation_keeps_error_and_vm() {
    const SOURCE: &str = "(open-bytevector-output-port #f #f)";
    const MESSAGE: &str = "Expected at most one transcoder";
    let prepare = || {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define retained (vector 42))").unwrap();
        vm.start(SOURCE).unwrap();
        vm
    };
    let mut vm = prepare();
    let step = (0..512)
        .find(|_| {
            ACTIVE.set(Some(Injection {
                watch_size: MESSAGE.len(),
                ..Injection::default()
            }));
            let result = vm.run_slice(1);
            let trace = ACTIVE.replace(None).unwrap();
            if let Err(error) = result {
                assert_eq!(error.kind, ErrorKind::Assertion);
                assert_eq!(error.message, MESSAGE);
                assert!(trace.matches > 0);
                true
            } else {
                false
            }
        })
        .expect("standard failure was not raised");
    for persistent in [false, true] {
        let mut vm = prepare();
        for _ in 0..step {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        ACTIVE.set(Some(Injection {
            watch_size: MESSAGE.len(),
            reject_watched_size: true,
            persistent,
            ..Injection::default()
        }));
        let outcome = vm.run_slice(1);
        let trace = ACTIVE.replace(None).unwrap();
        let error = outcome.unwrap_err();
        assert_eq!(trace.first_denied_size, MESSAGE.len());
        assert_eq!(error.kind, ErrorKind::Assertion);
        assert!(error.message.is_empty());
        assert!(!vm.is_running());
        vm.collect_garbage();
        assert_eq!(vm.eval("(vector-ref retained 0)").unwrap().values, ["42"]);
        let retry = vm.eval(SOURCE).unwrap_err();
        assert_eq!(retry.kind, ErrorKind::Assertion);
        assert_eq!(retry.message, MESSAGE);
    }
}

#[test]
fn closure_name_allocation_failure_preserves_bindings_and_allows_retry() {
    let name = "p".repeat(277);
    for interactive in [false, true] {
        let import = if interactive { "" } else { "(import (rnrs))" };
        let source = format!("{import} (define {name} (if #t (lambda () 42) #f)) ({name})");
        let prepare = || {
            let mut vm = Vm::default();
            if interactive {
                vm.enable_interaction().unwrap();
            }
            vm.eval("(define retained 'old)").unwrap();
            vm.start(&source).unwrap();
            vm
        };
        let mut vm = prepare();
        let mut definition = None;
        // A program declares its binding before it evaluates the initializer.
        for step in 0..100 {
            ACTIVE.set(Some(Injection {
                watch_size: name.len(),
                ..Injection::default()
            }));
            let result = vm.run_slice(1);
            let trace = ACTIVE.replace(None).unwrap();
            if trace.first_match != 0 {
                definition = Some(step);
            }
            if let RunState::Complete(evaluation) = result.unwrap() {
                assert_eq!(evaluation.values, ["42"]);
                break;
            }
        }
        let definition = definition.expect("definition must store the closure name");
        for persistent in [false, true] {
            let mut vm = prepare();
            for _ in 0..definition {
                assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            }
            ACTIVE.set(Some(Injection {
                watch_size: name.len(),
                reject_watched_size: true,
                persistent,
                ..Injection::default()
            }));
            let result = vm.run_slice(1);
            let trace = ACTIVE.replace(None).unwrap();
            assert_eq!(trace.first_denied_size, name.len());
            let error = result.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            if !persistent {
                assert_eq!(error.message, "Closure name allocation failed");
            }
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
            assert_eq!(vm.eval(&source).unwrap().values, ["42"]);
        }
    }
}

#[test]
fn expansion_vm_allocation_failure_preserves_interaction_and_allows_retry() {
    const MACRO: &str = "(import (for (rnrs) run expand))
        (define-syntax answer (lambda (form) #'42)) (answer)";
    // The verifier may request the same layout before the transformer is boxed.
    // Locate the box by its precise diagnostic, then deny the same request persistently.
    let reject = |skip_watched, persistent| {
        let mut vm = Vm::default();
        vm.eval("(define retained 'old)").unwrap();
        ACTIVE.set(Some(Injection {
            watch_size: size_of::<Vm>(),
            reject_watched_size: true,
            skip_watched,
            persistent,
            ..Injection::default()
        }));
        let result = vm.eval(MACRO);
        let injection = ACTIVE.replace(None).unwrap();
        assert_eq!(injection.first_denied_size, size_of::<Vm>());
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
        assert_eq!(vm.eval(MACRO).unwrap().values, ["42"]);
        (error, injection.denied)
    };
    let mut skip_watched = 0;
    loop {
        let (error, denied) = reject(skip_watched, false);
        assert_eq!(denied, 1);
        if error.message == "Expansion VM allocation failed" {
            break;
        }
        skip_watched += 1;
    }
    let (_, denied) = reject(skip_watched, true);
    assert!(denied > 0);
}

#[cfg(feature = "std")]
#[test]
fn owned_channels_sync_rejection_remains_an_error_under_allocation_failure() {
    use parrot_scheme_rust::{HostIo, HostStream, OwnedChannels};
    use std::time::Duration;

    let host = OwnedChannels::new(
        || panic!("synchronous rejection must not acquire a channel"),
        Duration::from_secs(1),
    )
    .unwrap();
    let invoke = |write: bool| {
        if write {
            host.write(HostStream::Output, b"x")
        } else {
            host.read(&mut [0]).map(|_| ())
        }
    };
    for write in [false, true] {
        ACTIVE.set(Some(Injection::default()));
        let baseline = invoke(write);
        let trace = ACTIVE.replace(None).unwrap();
        let failure = baseline.unwrap_err();
        assert_eq!(
            failure
                .downcast_ref::<parrot_scheme_rust::Error>()
                .unwrap()
                .kind,
            ErrorKind::Io
        );
        assert!(trace.requests > 0);
        for persistent in [false, true] {
            for at in 1..=trace.requests {
                ACTIVE.set(Some(Injection {
                    at,
                    persistent,
                    ..Default::default()
                }));
                let outcome = invoke(write);
                let denied = ACTIVE.replace(None).unwrap();
                assert!(denied.denied > 0);
                let failure = outcome.unwrap_err();
                if let Some(typed) = failure.downcast_ref::<parrot_scheme_rust::Error>() {
                    assert_eq!(typed.kind, ErrorKind::Io);
                } else {
                    assert_eq!(
                        failure.to_string(),
                        "Owned channel requires asynchronous dispatch"
                    );
                }
                let retry = invoke(write).unwrap_err();
                assert_eq!(
                    retry
                        .downcast_ref::<parrot_scheme_rust::Error>()
                        .unwrap()
                        .kind,
                    ErrorKind::Io
                );
            }
        }
        eprintln!(
            "owned_sync write={write} requests={} rejection_modes=2",
            trace.requests
        );
    }
}

#[cfg(feature = "std")]
#[test]
fn dropping_a_vm_releases_owned_channels_without_allocating_discarded_errors() {
    use parrot_scheme_rust::{
        AsyncByteChannel, Channels, HostIoResult, IoCompletion, OwnedChannels, PendingState,
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Duration;

    #[derive(Debug, Default)]
    struct Observations {
        closes: AtomicUsize,
        drops: AtomicUsize,
        requests: AtomicUsize,
    }
    #[derive(Debug)]
    struct Cause(Arc<Observations>);
    impl std::fmt::Display for Cause {
        fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            fmt.write_str("close failure")
        }
    }
    impl std::error::Error for Cause {}
    impl Drop for Cause {
        fn drop(&mut self) {
            if self.0.drops.fetch_add(1, Ordering::SeqCst) == 1 {
                if let Some(window) = ACTIVE.replace(None) {
                    self.0.requests.store(window.requests, Ordering::SeqCst);
                }
            }
        }
    }
    struct Driver {
        position: usize,
        panic: bool,
        seen: Arc<Observations>,
        cause: Mutex<Option<Box<Cause>>>,
    }
    impl AsyncByteChannel for Driver {
        fn is_open(&self) -> bool {
            true
        }
        fn read(&self, _: usize, _: IoCompletion) {}
        fn write(&self, _: parrot_scheme_rust::IoBytes, _: IoCompletion) {
            unreachable!()
        }
        fn close(&self) -> HostIoResult<()> {
            let _ = self
                .seen
                .closes
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |order| {
                    Some(order * 10 + self.position)
                });
            let Some(cause) = self.cause.lock().unwrap().take() else {
                return Ok(());
            };
            if self.panic {
                std::panic::resume_unwind(cause);
            }
            if self.position == 2 {
                ACTIVE.set(Some(Injection::default()));
            }
            Err(cause)
        }
    }
    for waiting in [false, true] {
        for panic in [false, true] {
            let seen = Arc::new(Observations::default());
            seen.requests.store(usize::MAX, Ordering::SeqCst);
            let driver = |position| {
                Arc::new(Driver {
                    position,
                    panic: position == 1 && panic,
                    seen: seen.clone(),
                    cause: Mutex::new(Some(Box::new(Cause(seen.clone())))),
                })
            };
            let output = driver(2);
            let channels = Channels {
                input: driver(1),
                output: output.clone(),
                error: output,
            };
            let host = Arc::new(
                OwnedChannels::new(move || Ok(channels.clone()), Duration::from_secs(60)).unwrap(),
            );
            let mut vm = Vm::default();
            vm.set_host_io(Some(host.clone())).unwrap();
            vm.enable_interaction().unwrap();
            vm.eval("(import (rnrs)) 42").unwrap();
            let token = if waiting {
                vm.start("(get-u8 (standard-input-port))").unwrap();
                loop {
                    match vm.run_slice(4096).unwrap() {
                        RunState::Waiting { .. } => break,
                        RunState::Yielded => continue,
                        RunState::Complete(_) => panic!("expected a pending read"),
                    }
                }
                Some(vm.pending_operation().unwrap())
            } else {
                None
            };
            drop(vm);
            assert_eq!(seen.closes.load(Ordering::SeqCst), 12);
            assert_eq!(seen.drops.load(Ordering::SeqCst), 2);
            assert_eq!(seen.requests.load(Ordering::SeqCst), 0);
            if let Some(token) = token {
                assert!(token.is_retired());
                assert_eq!(token.state(), PendingState::Cancelled);
            }
            let mut next = Vm::default();
            next.set_host_io(Some(host)).unwrap();
            assert_eq!(
                next.eval("(import (rnrs)) (+ 40 2)").unwrap().values,
                ["42"]
            );
            assert_eq!(seen.closes.load(Ordering::SeqCst), 1212);
        }
    }
}

#[test]
fn wide_integer_copy_reports_allocation_failure_and_preserves_the_source() {
    use num_bigint::BigInt;
    use num_rational::BigRational;
    use parrot_scheme_rust::Number;

    let wide = (BigInt::from(1) << 4096usize) + 17u32;
    for expected in [wide.clone(), -wide] {
        let source = Number::Exact(BigRational::from_integer(expected.clone()));
        for persistent in [false, true] {
            ACTIVE.set(Some(Injection {
                at: 1,
                persistent,
                ..Injection::default()
            }));
            let result = source.as_integer();
            let injection = ACTIVE.replace(None).unwrap();
            assert!(injection.denied > 0);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert_eq!(source.as_integer().unwrap(), expected);
        }
    }
}

#[derive(Default)]
struct DropCount(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl Drop for DropCount {
    fn drop(&mut self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

#[test]
fn native_library_growth_preserves_old_dispatch_and_drops_rejected_exports() {
    use parrot_scheme_rust::{NativeFunction, NativeLibrary};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let exports = |drops: &Arc<AtomicUsize>| {
        let guard = DropCount(drops.clone());
        let f = NativeFunction::new(0, 0, move |cx, _| {
            let _hold = &guard;
            Ok(vec![cx.integer(42)?])
        })
        .unwrap();
        [("z".into(), f.clone()), ("a".into(), f)].into()
    };
    let construct = |at: usize, persistent: bool, drops: &Arc<AtomicUsize>| {
        let entries = exports(drops);
        let version = vec![1];
        ACTIVE.set(Some(Injection {
            at,
            persistent,
            ..Injection::default()
        }));
        let library = NativeLibrary::new("host candidate", version, entries);
        let observed = ACTIVE.replace(None).unwrap();
        (library, observed)
    };
    let drops = Arc::new(AtomicUsize::new(0));
    let (library, calibration) = construct(0, false, &drops);
    let library = library.unwrap();
    assert_eq!(
        library
            .declarations()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        ["a", "z"]
    );
    ACTIVE.set(Some(Injection {
        at: 1,
        persistent: true,
        ..Injection::default()
    }));
    let copied = library.clone();
    assert_eq!(ACTIVE.replace(None).unwrap().requests, 0);
    drop((library, copied));
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    for (offset, message) in [
        "Native library name allocation failed",
        "Native export table allocation failed",
        "Native library storage allocation failed",
    ]
    .iter()
    .enumerate()
    {
        for persistent in [false, true] {
            let drops = Arc::new(AtomicUsize::new(0));
            let (failed, observed) =
                construct(calibration.requests - 2 + offset, persistent, &drops);
            let error = failed.err().unwrap();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!(error.message, if persistent { "" } else { *message });
            assert!(observed.denied > 0);
            assert_eq!(drops.load(Ordering::SeqCst), 1);
        }
    }
    let fixture = || {
        let drops = Arc::new(AtomicUsize::new(0));
        let mut vm = Vm::default();
        for name in ["host old", "host b", "host c", "host d"] {
            vm.add_native_library(NativeLibrary::new(name, vec![1], exports(&drops)).unwrap())
                .unwrap();
        }
        (vm, drops)
    };
    let register = |vm: &mut Vm, at: usize, persistent: bool, drops: &Arc<AtomicUsize>| {
        let library = NativeLibrary::new("host candidate", vec![1], exports(drops)).unwrap();
        ACTIVE.set(Some(Injection {
            at,
            persistent,
            ..Injection::default()
        }));
        let result = vm.add_native_library(library);
        let observed = ACTIVE.replace(None).unwrap();
        (result, observed)
    };
    let (mut vm, _old) = fixture();
    let (ok, sizes) = register(&mut vm, 0, false, &drops);
    ok.unwrap();
    assert_eq!(sizes.requests, 2);
    for at in 1..=sizes.requests {
        for persistent in [false, true] {
            let (mut vm, old) = fixture();
            let new = Arc::new(AtomicUsize::new(0));
            let (result, observed) = register(&mut vm, at, persistent, &new);
            let error = result.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert!(observed.denied > 0);
            assert_eq!(new.load(Ordering::SeqCst), 1);
            assert_eq!(old.load(Ordering::SeqCst), 0);
            assert_eq!(vm.eval("(import (host old)) (z)").unwrap().values, ["42"]);
            assert!(vm.eval("(import (host candidate)) (a)").is_err());
            register(&mut vm, 0, false, &new).0.unwrap();
            assert_eq!(
                vm.eval("(import (host candidate)) (a)").unwrap().values,
                ["42"]
            );
            drop(vm);
            assert_eq!(new.load(Ordering::SeqCst), 2);
            assert_eq!(old.load(Ordering::SeqCst), 4);
        }
    }
}

#[cfg(feature = "std")]
#[test]
fn pending_creation_releases_unpublished_hooks_and_retires_published_hooks_once() {
    use parrot_scheme_rust::{HostOutcome, NativeFunction, NativeLibrary, PendingState};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Duration;
    for persistent in [false, true] {
        let mut vm = Vm::default();
        let site = Arc::new(AtomicUsize::new(0));
        let cancels = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let released = Arc::new(AtomicUsize::new(0));
        let callback = {
            let (site, cancels, closes, released) = (
                site.clone(),
                cancels.clone(),
                closes.clone(),
                released.clone(),
            );
            NativeFunction::asynchronous(0, 0, move |cx, _| {
                let cancel = cancels.clone();
                let close = closes.clone();
                let first = DropCount(released.clone());
                let second = DropCount(released.clone());
                let at = site.load(Ordering::SeqCst);
                ACTIVE.set(Some(Injection {
                    at,
                    persistent,
                    ..Injection::default()
                }));
                let token = cx.pending(
                    Duration::from_secs(60),
                    move || {
                        drop(first);
                        cancel.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    },
                    move || {
                        drop(second);
                        close.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    },
                );
                let observed = ACTIVE.replace(None).unwrap();
                if at == 0 {
                    assert_eq!(observed.requests, 3)
                } else {
                    assert!(observed.denied > 0)
                }
                token.map(HostOutcome::Pending)
            })
            .unwrap()
        };
        vm.add_native_library(
            NativeLibrary::new(
                "host delayed",
                vec![1],
                [("await-result".into(), callback)].into(),
            )
            .unwrap(),
        )
        .unwrap();
        const PROGRAM: &str = "(import (host delayed)) (await-result)";
        for (i, message) in [
            "Pending cancel hook allocation failed",
            "Pending close hook allocation failed",
            "Pending shared state allocation failed",
        ]
        .iter()
        .enumerate()
        {
            site.store(i + 1, Ordering::SeqCst);
            let error = vm.eval(PROGRAM).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!(error.message, if persistent { "" } else { *message });
            assert!(vm.pending_operation().is_none());
            assert_eq!(released.load(Ordering::SeqCst), 2 * (i + 1));
            assert_eq!(cancels.load(Ordering::SeqCst), 0);
            assert_eq!(closes.load(Ordering::SeqCst), 0);
        }
        site.store(0, Ordering::SeqCst);
        for cancelled in [false, true] {
            vm.start(PROGRAM).unwrap();
            while vm.pending_operation().is_none() {
                vm.run_slice(64).unwrap();
            }
            let token = vm.pending_operation().unwrap();
            let late = token.clone();
            if cancelled {
                vm.abort().unwrap();
                assert_eq!(token.state(), PendingState::Cancelled);
            } else {
                assert!(token.succeed(vec![Datum::Boolean(true)]).unwrap());
                loop {
                    if let RunState::Complete(result) = vm.run_slice(64).unwrap() {
                        assert_eq!(result.values, ["#t"]);
                        break;
                    }
                }
                assert_eq!(token.state(), PendingState::Succeeded);
            }
            assert!(late.is_retired());
            assert!(!late.succeed(Vec::new()).unwrap());
            assert!(vm.pending_operation().is_none());
        }
        assert_eq!(released.load(Ordering::SeqCst), 10);
        assert_eq!(cancels.load(Ordering::SeqCst), 1);
        assert_eq!(closes.load(Ordering::SeqCst), 2);
    }
}

#[cfg(feature = "std")]
#[test]
fn interaction_close_reports_a_hook_failure_even_if_suppression_storage_is_denied() {
    use parrot_scheme_rust::{
        Engine, EngineConfig, Error, FiberState, HostOutcome, NativeFunction, NativeLibrary,
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Duration;

    let exercise = |deny_at: usize, persistent: bool| {
        let cancels = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let observed_token = Arc::new(Mutex::new(None));
        let releases = Arc::new(AtomicUsize::new(0));
        let callback = {
            let cancels = cancels.clone();
            let closes = closes.clone();
            let releases = releases.clone();
            let observed_token = observed_token.clone();
            NativeFunction::asynchronous(0, 0, move |cx, _| {
                let cancels = cancels.clone();
                let closes = closes.clone();
                let cancel_guard = DropCount(releases.clone());
                let close_guard = DropCount(releases.clone());
                let cancel_error = Error::new(ErrorKind::Host, "probe cancel failed");
                let failure = Error::new(ErrorKind::Io, "probe close failed");
                let token = cx.pending(
                    Duration::from_secs(60),
                    move || {
                        drop(cancel_guard);
                        cancels.fetch_add(1, Ordering::SeqCst);
                        Err(cancel_error)
                    },
                    move || {
                        drop(close_guard);
                        closes.fetch_add(1, Ordering::SeqCst);
                        ACTIVE.set(Some(Injection {
                            at: deny_at,
                            persistent,
                            watch_size: "Pending operation resource cleanup failed".len(),
                            ..Injection::default()
                        }));
                        Err(failure)
                    },
                )?;
                *observed_token.lock().unwrap() = Some(token.clone());
                Ok(HostOutcome::Pending(token))
            })
            .unwrap()
        };
        let library = NativeLibrary::new(
            "host close-probe",
            vec![1],
            [("hold".into(), callback)].into(),
        )
        .unwrap();
        let mut engine = Engine::new(EngineConfig {
            native_libraries: vec![library],
            ..Default::default()
        });
        let session = engine.interaction().unwrap();
        session
            .start("hold.ss", "(import (host close-probe)) (hold)")
            .unwrap();
        for _ in 0..128 {
            match session.pump(64).unwrap() {
                FiberState::Ready => {}
                FiberState::Waiting => break,
                state => panic!("unexpected interaction state: {state:?}"),
            }
        }
        assert_eq!(session.state().unwrap(), FiberState::Waiting);
        let outcome = session.close();
        let injection = ACTIVE.replace(None).unwrap();
        let error = outcome.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        if deny_at == 0 {
            assert_eq!(error.suppressed.len(), 1);
            assert_eq!(error.suppressed[0].kind, ErrorKind::Host);
            let details = &error.suppressed[0].suppressed;
            assert_eq!(details.len(), 2);
            assert_eq!(details[0].message, "probe cancel failed");
            assert_eq!(details[1].message, "probe close failed");
        } else {
            assert!(injection.denied > 0);
            if !persistent {
                assert_eq!(injection.denied, 1);
            }
        }
        let token = observed_token.lock().unwrap().take().unwrap();
        assert!(token.is_retired());
        assert!(!token.succeed(vec![]).unwrap());
        session.close().unwrap();
        drop(session);
        assert_eq!(cancels.load(Ordering::SeqCst), 1);
        assert_eq!(closes.load(Ordering::SeqCst), 1);
        assert_eq!(releases.load(Ordering::SeqCst), 2);
        let replacement = engine.interaction().unwrap();
        assert_eq!(
            replacement.evaluate("fresh.ss", "(+ 40 2)").unwrap().values,
            ["42"]
        );
        (injection, error.suppressed.is_empty())
    };
    let (trace, _) = exercise(0, false);
    // Locate the allocation which appends the wrapper to the cancellation.
    // Reserve sizes and the number of allocations inside the wrapper may vary.
    assert!(trace.first_match > 0 && trace.first_match < trace.requests);
    assert!((trace.first_match + 1..=trace.requests).any(|at| exercise(at, false).1));
    let (persistent, truncated) = exercise(1, true);
    assert!(truncated && persistent.denied > 1);
}

#[cfg(feature = "std")]
#[test]
fn owned_channel_sweep_releases_all_drivers_before_materializing_errors() {
    use parrot_scheme_rust::{
        AsyncByteChannel, Channels, Engine, EngineConfig, HostIoResult, IoCompletion, OwnedChannels,
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Duration;

    struct Driver {
        digit: usize,
        last: usize,
        order: Arc<AtomicUsize>,
        allocations: Arc<AtomicUsize>,
        failure: Mutex<Option<Box<std::io::Error>>>,
    }
    impl AsyncByteChannel for Driver {
        fn is_open(&self) -> bool {
            true
        }
        fn read(&self, _: usize, _: IoCompletion) {
            unreachable!()
        }
        fn write(&self, _: parrot_scheme_rust::IoBytes, _: IoCompletion) {
            unreachable!()
        }
        fn close(&self) -> HostIoResult<()> {
            let _ = self
                .order
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |order| {
                    Some(order * 10 + self.digit)
                });
            let Some(failure) = self.failure.lock().unwrap().take() else {
                return Ok(());
            };
            if self.digit == 1 {
                ACTIVE.set(Some(Injection {
                    at: 1,
                    persistent: true,
                    ..Injection::default()
                }));
            }
            if self.digit == self.last {
                self.allocations
                    .store(ACTIVE.replace(None).unwrap().requests, Ordering::SeqCst);
            }
            Err(failure)
        }
    }

    for shared in [false, true] {
        let last = if shared { 1 } else { 3 };
        let allocations = Arc::new(AtomicUsize::new(usize::MAX));
        let order = Arc::new(AtomicUsize::new(0));
        let driver = |digit| {
            Arc::new(Driver {
                digit,
                last,
                order: order.clone(),
                allocations: allocations.clone(),
                failure: Mutex::new(Some(Box::new(std::io::Error::from_raw_os_error(
                    digit as i32,
                )))),
            })
        };
        let channels = if shared {
            Channels::shared(driver(1))
        } else {
            Channels {
                input: driver(1),
                output: driver(2),
                error: driver(3),
            }
        };
        let host =
            OwnedChannels::new(move || Ok(channels.clone()), Duration::from_secs(10)).unwrap();
        let mut engine = Engine::new(EngineConfig {
            host_io: Some(Arc::new(host)),
            ..Default::default()
        });
        let session = engine.interaction().unwrap();
        assert_eq!(session.evaluate("first.ss", "42").unwrap().values, ["42"]);
        let error = session.close().unwrap_err();
        assert_eq!(allocations.load(Ordering::SeqCst), 0);
        assert_eq!(error.kind, ErrorKind::Io);
        let causes: Vec<_> = std::iter::once(&error)
            .chain(&error.suppressed)
            .map(|failure| {
                failure
                    .cause
                    .as_ref()
                    .unwrap()
                    .downcast_ref::<std::io::Error>()
                    .unwrap()
                    .raw_os_error()
                    .unwrap()
            })
            .collect();
        assert_eq!(causes, (1..=last as i32).collect::<Vec<_>>());
        let expected = if shared { 1 } else { 123 };
        session.close().unwrap();
        assert_eq!(order.swap(0, Ordering::SeqCst), expected);
        let next = engine.interaction().unwrap();
        assert_eq!(next.evaluate("next.ss", "42").unwrap().values, ["42"]);
        next.close().unwrap();
        assert_eq!(order.load(Ordering::SeqCst), expected);
    }
}

#[cfg(feature = "std")]
#[test]
fn owned_channel_close_keeps_its_error_kind_when_the_primary_message_is_denied() {
    check_owned_close_diagnostic_allocation(1);
}

#[cfg(feature = "std")]
#[test]
fn owned_channel_close_keeps_its_message_when_shared_cause_storage_is_denied() {
    check_owned_close_diagnostic_allocation(2);
}

#[cfg(feature = "std")]
fn check_owned_close_diagnostic_allocation(denied_request: usize) {
    use parrot_scheme_rust::{
        AsyncByteChannel, Channels, Engine, EngineConfig, HostIoResult, IoCompletion, OwnedChannels,
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Duration;

    #[derive(Debug)]
    struct Cause(Arc<AtomicUsize>);
    impl std::fmt::Display for Cause {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("driver failed")
        }
    }
    impl std::error::Error for Cause {}
    impl Drop for Cause {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    struct Driver {
        position: usize,
        fatal: bool,
        persistent: bool,
        denied_request: usize,
        cause: Mutex<Option<Box<Cause>>>,
        order: Arc<AtomicUsize>,
    }
    impl AsyncByteChannel for Driver {
        fn is_open(&self) -> bool {
            true
        }
        fn read(&self, _: usize, _: IoCompletion) {
            unreachable!()
        }
        fn write(&self, _: parrot_scheme_rust::IoBytes, _: IoCompletion) {
            unreachable!()
        }
        fn close(&self) -> HostIoResult<()> {
            let _ = self
                .order
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                    Some(n * 10 + self.position)
                });
            let Some(cause) = self.cause.lock().unwrap().take() else {
                return Ok(());
            };
            if self.fatal {
                std::panic::resume_unwind(cause);
            }
            if self.position == 2 {
                ACTIVE.set(Some(Injection {
                    at: self.denied_request,
                    persistent: self.persistent,
                    ..Default::default()
                }));
            }
            Err(cause)
        }
    }

    for fatal in [false, true] {
        for persistent in [false, true] {
            let order = Arc::new(AtomicUsize::new(0));
            let drops = Arc::new(AtomicUsize::new(0));
            let driver = |position| {
                Arc::new(Driver {
                    position,
                    fatal: fatal && position == 1,
                    persistent,
                    denied_request,
                    cause: Mutex::new(Some(Box::new(Cause(drops.clone())))),
                    order: order.clone(),
                })
            };
            let last = driver(2);
            let channels = Channels {
                input: driver(1),
                output: last.clone(),
                error: last,
            };
            let host =
                OwnedChannels::new(move || Ok(channels.clone()), Duration::from_secs(10)).unwrap();
            let mut engine = Engine::new(EngineConfig {
                host_io: Some(Arc::new(host)),
                ..Default::default()
            });
            let session = engine.interaction().unwrap();
            session.evaluate("open.ss", "42").unwrap();
            let outcome = session.close();
            let observed = ACTIVE.replace(None).unwrap();
            let error = outcome.unwrap_err();
            let (kind, text) = if fatal {
                (ErrorKind::Fatal, "Native operation panicked")
            } else {
                (ErrorKind::Io, "Owned channel operation failed")
            };
            assert_eq!(observed.first_size, text.len());
            assert!(observed.first_denied_size > 0);
            assert_eq!(error.kind, kind);
            assert_eq!(error.message, if denied_request == 1 { "" } else { text });
            assert!(error.cause.is_none());
            if persistent {
                assert!(observed.denied >= 2 && error.suppressed.is_empty());
                assert_eq!(drops.load(Ordering::SeqCst), 2);
            } else {
                assert_eq!(observed.denied, 1);
                assert_eq!(error.suppressed.len(), 1);
                assert!(error.suppressed[0].cause.as_ref().unwrap().is::<Cause>());
                assert_eq!(drops.load(Ordering::SeqCst), 1);
            }
            drop(error);
            assert_eq!(drops.load(Ordering::SeqCst), 2);
            session.close().unwrap();
            assert_eq!(order.swap(0, Ordering::SeqCst), 12);
            let next = engine.interaction().unwrap();
            assert_eq!(
                next.evaluate("reused.ss", "(+ 40 2)").unwrap().values,
                ["42"]
            );
            next.close().unwrap();
            assert_eq!(order.load(Ordering::SeqCst), 12);
        }
    }
}

fn before_numeric_call(program: &str, operation: &str) -> Vm {
    let call = format!("CALL {operation}");
    let mut vm = Vm::default();
    vm.eval("(define retained 'old)").unwrap();
    vm.start(program).unwrap();
    for _ in 0..64 {
        if vm.debug_event().operation == call {
            return vm;
        }
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    panic!("{operation} dispatch was not reached");
}

#[test]
fn enumeration_member_text_failure_preserves_bindings_and_retries() {
    let member = "m".repeat(257);
    let setup = format!("(define retained 'old) (define-enumeration shade ({member}) shades)");
    let source = format!("(set! retained (shade {member}))");
    let ready = || {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval(&setup).unwrap();
        vm
    };
    let mut vm = ready();
    ACTIVE.set(Some(Injection {
        watch_size: member.len(),
        ..Default::default()
    }));
    let outcome = vm.start(&source);
    let trace = ACTIVE.replace(None).unwrap();
    outcome.unwrap();
    assert!(trace.matches > 0);
    eprintln!("enumeration member_copies={}", trace.matches);
    for persistent in [false, true] {
        for skip_watched in 0..trace.matches {
            let mut vm = ready();
            eprintln!("enum_reject skip={skip_watched} persistent={persistent}");
            ACTIVE.set(Some(Injection {
                watch_size: member.len(),
                reject_watched_size: true,
                skip_watched,
                persistent,
                ..Default::default()
            }));
            let outcome = vm.start(&source);
            let denied = ACTIVE.replace(None).unwrap();
            assert_eq!(denied.first_denied_size, member.len());
            assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
            vm.eval(&source).unwrap();
            assert_eq!(vm.eval("retained").unwrap().values, [member.as_str()]);
            assert_eq!(
                vm.eval(&format!("(enum-set-member? '{member} (shades {member}))"))
                    .unwrap()
                    .values,
                ["#t"]
            );
        }
    }
}

#[cfg(feature = "test-support")]
fn reject_enumeration_constructor_storage(bytes: usize) {
    const SOURCE: &str = "(set! retained (shades))";
    let ready = || {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define retained 'old) (define-enumeration shade (red green) shades)")
            .unwrap();
        vm
    };
    let mut vm = ready();
    ACTIVE.set(Some(Injection {
        watch_size: bytes,
        ..Default::default()
    }));
    let outcome = vm.start(SOURCE);
    let trace = ACTIVE.replace(None).unwrap();
    outcome.unwrap();
    assert!(trace.matches > 0);
    eprintln!("enum_constructor bytes={bytes} matches={}", trace.matches);
    for persistent in [false, true] {
        for skip_watched in 0..trace.matches {
            let mut vm = ready();
            eprintln!("enum_constructor_reject skip={skip_watched} persistent={persistent}");
            ACTIVE.set(Some(Injection {
                watch_size: bytes,
                reject_watched_size: true,
                skip_watched,
                persistent,
                ..Default::default()
            }));
            let outcome = vm.start(SOURCE);
            let denied = ACTIVE.replace(None).unwrap();
            assert_eq!(denied.first_denied_size, bytes);
            assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
            vm.eval(SOURCE).unwrap();
            assert_eq!(vm.eval("(enum-set->list retained)").unwrap().values, ["()"]);
            assert_eq!(
                vm.eval("(list (shade red) (enum-set->list (shades green red)))")
                    .unwrap()
                    .values,
                ["(red (red green))"]
            );
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn enumeration_constructor_slot_text_failure_preserves_bindings_and_retries() {
    // This fixture's first generated runtime slot is the internal name ending in /0.
    reject_enumeration_constructor_storage("\0generated/0".len());
}

#[cfg(feature = "test-support")]
#[test]
fn enumeration_constructor_identifier_failure_preserves_bindings_and_retries() {
    reject_enumeration_constructor_storage(
        parrot_scheme_rust::test_support::syntax_identifier_storage_bytes(),
    );
    for width in [2, 3] {
        reject_enumeration_template_storage(
            width * parrot_scheme_rust::test_support::syntax_datum_storage_bytes(),
        );
    }
}

#[cfg(feature = "test-support")]
fn reject_enumeration_template_storage(bytes: usize) {
    const SOURCE: &str = "(define-enumeration shade (red green red blue) shades)";
    let ready = || {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define retained 'old)").unwrap();
        vm
    };
    let mut vm = ready();
    ACTIVE.set(Some(Injection {
        watch_size: bytes,
        ..Default::default()
    }));
    let outcome = vm.start(SOURCE);
    let trace = ACTIVE.replace(None).unwrap();
    outcome.unwrap();
    assert!(trace.matches > 0);
    eprintln!("enum_template bytes={bytes} matches={}", trace.matches);
    for persistent in [false, true] {
        for skip_watched in 0..trace.matches {
            let mut vm = ready();
            eprintln!(
                "enum_template_reject bytes={bytes} skip={skip_watched} persistent={persistent}"
            );
            ACTIVE.set(Some(Injection {
                watch_size: bytes,
                reject_watched_size: true,
                skip_watched,
                persistent,
                ..Default::default()
            }));
            let outcome = vm.start(SOURCE);
            let denied = ACTIVE.replace(None).unwrap();
            assert_eq!(denied.first_denied_size, bytes);
            assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
            assert!(
                !vm.syntax_bindings()
                    .iter()
                    .any(|n| n == "shade" || n == "shades")
            );
            vm.eval(SOURCE).unwrap();
            assert_eq!(
                vm.eval("(list (shade red) (enum-set->list (shades blue green red)))")
                    .unwrap()
                    .values,
                ["(red (red green blue))"]
            );
        }
    }
}

#[test]
fn quoted_sequence_storage_failure_preserves_binding_and_retries() {
    const WIDTH: usize = 37;
    let bytes = WIDTH * size_of::<Datum>();
    let elements = "#f ".repeat(WIDTH);
    for (literal, check, expected) in [
        (format!("'({elements})"), "(length retained)", "37"),
        (format!("'#({elements})"), "(vector-length retained)", "37"),
        (
            format!("'({elements}. tail)"),
            "(list-tail retained 37)",
            "tail",
        ),
    ] {
        let source = format!("(set! retained {literal})");
        let ready = || {
            let mut vm = Vm::default();
            vm.eval("(define retained 'old)").unwrap();
            vm
        };
        let mut vm = ready();
        ACTIVE.set(Some(Injection {
            watch_size: bytes,
            ..Default::default()
        }));
        let outcome = vm.start(&source);
        let trace = ACTIVE.replace(None).unwrap();
        outcome.unwrap();
        assert!(trace.matches > 0);
        for persistent in [false, true] {
            for skip_watched in 0..trace.matches {
                let mut vm = ready();
                ACTIVE.set(Some(Injection {
                    watch_size: bytes,
                    reject_watched_size: true,
                    skip_watched,
                    persistent,
                    ..Default::default()
                }));
                let outcome = vm.start(&source);
                let denied = ACTIVE.replace(None).unwrap();
                assert_eq!(denied.first_denied_size, bytes);
                assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
                vm.try_collect_garbage().unwrap();
                assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
                vm.eval(&source).unwrap();
                assert_eq!(vm.eval(check).unwrap().values, [expected]);
            }
        }
        eprintln!(
            "quoted_sequence check={check} bytes={bytes} sites={} rejection_modes=2",
            trace.matches
        );
    }
}

#[test]
fn syntax_compilation_literal_copy_failure_preserves_state_and_retries() {
    let payload = "x".repeat(257);
    let cases = [
        ("delay", r#"(set! retained (force (delay "PAYLOAD")))"#),
        ("when", r#"(when #t (set! retained "PAYLOAD"))"#),
        ("unless", r#"(unless #f (set! retained "PAYLOAD"))"#),
        (
            "do",
            r#"(do ((value "PAYLOAD" value) (i 0 (+ i 1))) ((= i 1) (set! retained value)))"#,
        ),
        (
            "guard",
            r#"(set! retained (guard (c ((string? c) c)) (raise "PAYLOAD")))"#,
        ),
        ("quasiquote", r#"(set! retained (car `(,"PAYLOAD")))"#),
        ("splice", r#"(set! retained (car `(,@(list "PAYLOAD"))))"#),
        (
            "record",
            r#"(define-record-type cell (fields value) (protocol (lambda (new) (lambda () (new "PAYLOAD"))))) (set! retained (cell-value (make-cell)))"#,
        ),
        (
            "syntax-rules",
            r#"(define-syntax m (syntax-rules () ((_) "PAYLOAD"))) (set! retained (m))"#,
        ),
        (
            "derived-transformer",
            r#"(define-syntax m (let () (syntax-rules () ((_) "PAYLOAD")))) (set! retained (m))"#,
        ),
        (
            "identifier-syntax",
            r#"(define-syntax choose (identifier-syntax (lambda (x) x))) (set! retained (choose "PAYLOAD"))"#,
        ),
        (
            "syntax-case",
            r#"(define-syntax m (lambda (form) (syntax-case form () ((_ x) #'x)))) (set! retained (m "PAYLOAD"))"#,
        ),
        (
            "with-syntax",
            r#"(define-syntax m (lambda (form) (with-syntax ((x #'"PAYLOAD")) #'x))) (set! retained (m))"#,
        ),
        (
            "quasisyntax",
            r#"(define-syntax m (lambda (form) #`(quote #,(datum->syntax #'m "PAYLOAD")))) (set! retained (m))"#,
        ),
        (
            "case-relocation",
            r#"(define-syntax m (lambda (form) (case 'PAYLOAD ((PAYLOAD) #'"PAYLOAD") (else #'#f)))) (set! retained (m))"#,
        ),
    ];
    let selected = std::env::var("PARROT_SCHEME_DATUM_CASE").ok();
    let mut checked = 0;
    for (case, template) in cases {
        if selected.as_deref().is_some_and(|selected| selected != case) {
            continue;
        }
        checked += 1;
        let source = template.replace("PAYLOAD", &payload);
        let ready = || {
            let mut vm = Vm::default();
            vm.enable_interaction().unwrap();
            vm.eval("(import (for (rnrs) run expand)) (define retained 'old) (define-syntax stable (syntax-rules () ((_) 41)))")
                .unwrap();
            vm
        };
        let mut vm = ready();
        ACTIVE.set(Some(Injection {
            watch_size: payload.len(),
            ..Default::default()
        }));
        let outcome = vm.start(&source);
        let trace = ACTIVE.replace(None).unwrap();
        outcome.unwrap();
        assert!(trace.matches > 0, "{case}: no literal storage observed");
        eprintln!("syntax-copy case={case} sites={}", trace.matches);
        for persistent in [false, true] {
            for skip_watched in 0..trace.matches {
                let mut vm = ready();
                eprintln!(
                    "syntax-copy reject case={case} site={skip_watched} persistent={persistent}"
                );
                ACTIVE.set(Some(Injection {
                    watch_size: payload.len(),
                    reject_watched_size: true,
                    skip_watched,
                    persistent,
                    ..Default::default()
                }));
                let outcome = vm.start(&source);
                let denied = ACTIVE.replace(None).unwrap();
                assert_eq!(denied.first_denied_size, payload.len());
                assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
                vm.try_collect_garbage().unwrap();
                assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
                assert_eq!(vm.eval("(stable)").unwrap().values, ["41"]);
                vm.eval(&source).unwrap();
                let value = vm.eval("retained").unwrap();
                assert_eq!(value.values, [format!("\"{payload}\"")], "{case}");
            }
        }
    }
    assert!(checked > 0, "unknown syntax copy scenario");
}

#[cfg(feature = "test-support")]
#[test]
fn syntax_compilation_sequence_copy_failure_preserves_state_and_retries() {
    const WIDTH: usize = 37;
    let bytes = WIDTH * parrot_scheme_rust::test_support::syntax_datum_storage_bytes();
    let elements = "#f ".repeat(WIDTH);
    for (name, literal, check, expected) in [
        ("list", format!("({elements})"), "(length retained)", "37"),
        (
            "vector",
            format!("#({elements})"),
            "(vector-length retained)",
            "37",
        ),
        (
            "dotted",
            format!("({elements}. tail)"),
            "(list-tail retained 37)",
            "tail",
        ),
    ] {
        let source = format!("(set! retained (force (delay '{literal})))");
        let ready = || {
            let mut vm = Vm::default();
            vm.eval("(define retained 'old)").unwrap();
            vm
        };
        let mut vm = ready();
        ACTIVE.set(Some(Injection {
            watch_size: bytes,
            ..Default::default()
        }));
        let outcome = vm.start(&source);
        let trace = ACTIVE.replace(None).unwrap();
        outcome.unwrap();
        assert!(trace.matches > 0);
        eprintln!(
            "syntax-sequence case={name} bytes={bytes} sites={}",
            trace.matches
        );
        for persistent in [false, true] {
            for skip_watched in 0..trace.matches {
                let mut vm = ready();
                ACTIVE.set(Some(Injection {
                    watch_size: bytes,
                    reject_watched_size: true,
                    skip_watched,
                    persistent,
                    ..Default::default()
                }));
                let outcome = vm.start(&source);
                let denied = ACTIVE.replace(None).unwrap();
                assert_eq!(denied.first_denied_size, bytes);
                assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
                vm.try_collect_garbage().unwrap();
                assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
                vm.eval(&source).unwrap();
                assert_eq!(vm.eval(check).unwrap().values, [expected]);
            }
        }
    }
}

#[test]
fn syntax_template_constant_storage_failure_keeps_old_binding_and_context() {
    const PROGRAM: &str = "(set! retained (syntax->datum (with-syntax ((x #'41)) #'(x 42))))";
    let ready = || before_numeric_call(PROGRAM, "%syntax-render");
    let (result, trace) = dispatch(&mut ready(), 0, false);
    assert!(matches!(result, Ok(RunState::Yielded)));
    assert!(trace.requests > 0);
    for persistent in [false, true] {
        for at in 1..=trace.requests {
            let mut vm = ready();
            let (outcome, injection) = dispatch(&mut vm, at, persistent);
            assert!(injection.denied > 0);
            assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
            assert!(!vm.is_running());
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
            vm.eval(PROGRAM).unwrap();
            assert_eq!(vm.eval("retained").unwrap().values, ["(41 42)"]);
        }
    }
    eprintln!(
        "template_dispatch_sites={} rejection_modes=2",
        trace.requests
    );
}

#[cfg(feature = "test-support")]
fn reject_shared_instruction_copy(patch: bool) {
    use parrot_scheme_rust::{Cancellation, Limits, read, test_support::SharedInstructionProbe};
    let value = read(r#"#("owned-text" (1 . 2) #vu8(1 2 3))"#, &Limits::default())
        .unwrap()
        .remove(0);
    let expected = value.write();
    let ready = || SharedInstructionProbe::try_new(value.clone()).unwrap();
    let token = Cancellation::try_new().unwrap();
    let mutate = |probe: &mut SharedInstructionProbe| {
        if patch {
            probe.patch(&token)
        } else {
            probe.append(&token)
        }
    };
    let mut probe = ready();
    ACTIVE.set(Some(Injection::default()));
    let result = mutate(&mut probe);
    let trace = ACTIVE.replace(None).unwrap();
    result.unwrap();
    assert!(trace.requests > 0);
    for persistent in [false, true] {
        for at in 1..=trace.requests {
            let mut probe = ready();
            ACTIVE.set(Some(Injection {
                at,
                persistent,
                ..Default::default()
            }));
            let result = mutate(&mut probe);
            let trace = ACTIVE.replace(None).unwrap();
            assert!(trace.denied > 0);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(probe.shares_original());
            assert_eq!(probe.lengths(), (2, 2));
            assert_eq!(probe.jump_targets(), (1, 1));
            assert_eq!(probe.values().0.write(), expected);
            assert_eq!(probe.values().1.write(), expected);
            mutate(&mut probe).unwrap();
            assert!(!probe.shares_original());
            assert_eq!(probe.lengths(), if patch { (2, 2) } else { (2, 3) });
            assert_eq!(probe.jump_targets(), if patch { (1, 0) } else { (1, 1) });
            assert_eq!(probe.values().0.write(), expected);
            assert_eq!(probe.values().1.write(), expected);
        }
    }
    let mut cancelled = ready();
    token.cancel();
    assert_eq!(
        mutate(&mut cancelled).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    assert!(cancelled.shares_original());
    eprintln!("shared-bytecode patch={patch} sites={}", trace.requests);
}

#[cfg(feature = "test-support")]
#[test]
fn shared_instruction_growth_denial_keeps_original_and_retries() {
    reject_shared_instruction_copy(false);
}

#[cfg(feature = "test-support")]
#[test]
fn shared_instruction_patch_denial_keeps_original_and_retries() {
    reject_shared_instruction_copy(true);
}

#[test]
fn environment_result_storage_failure_preserves_binding_and_retries() {
    const PROGRAM: &str = "(set! retained (environment))";
    let ready = || before_numeric_call(PROGRAM, "environment");
    let (result, trace) = dispatch(&mut ready(), 0, false);
    assert!(matches!(result, Ok(RunState::Yielded)));
    assert!(trace.requests >= 2);
    eprintln!(
        "environment_requests={} final_bytes={}",
        trace.requests, trace.last_size
    );
    for persistent in [false, true] {
        for at in trace.requests - 1..=trace.requests {
            let mut vm = ready();
            let (outcome, injection) = dispatch(&mut vm, at, persistent);
            assert!(injection.denied > 0);
            let error = outcome.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            if !persistent {
                assert_eq!(
                    error.message,
                    if at == trace.requests - 1 {
                        "Return values allocation failed"
                    } else {
                        "Control stack allocation failed"
                    }
                );
            }
            assert!(!vm.is_running());
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
            vm.eval(PROGRAM).unwrap();
            assert_eq!(vm.eval("(eval '42 retained)").unwrap().values, ["42"]);
        }
    }
}

fn before_reader_callback_return() -> Vm {
    let mut vm = Vm::default();
    vm.eval(
        r#"
        (define retained 'old)
        (define source "a b ")
        (define cursor 0)
        (define calls 0)
        (define (read-one buffer start count)
          (set! calls (+ calls 1))
          (if (= cursor (string-length source)) 0
            (begin
              (string-set! buffer start (string-ref source cursor))
              (set! cursor (+ cursor 1)) 1)))
        (define p (make-custom-textual-input-port "peek" read-one #f #f #f))
    "#,
    )
    .unwrap();
    vm.start("(set! retained (get-datum p))").unwrap();
    for _ in 0..1000 {
        let event = vm.debug_event();
        if event.procedure == "read-one" && event.operation == "RETURN" {
            return vm;
        }
        assert!(
            matches!(vm.run_slice(1).unwrap(), RunState::Yielded),
            "{event:?}"
        );
    }
    panic!("custom reader callback return was not reached");
}

fn reject_reader_peek_storage(buffered: bool) {
    let (outcome, trace) = dispatch(&mut before_reader_callback_return(), 0, false);
    assert!(matches!(outcome, Ok(RunState::Yielded)));
    assert!(trace.requests >= 2);
    let at = if buffered { trace.requests } else { 1 };
    let bytes = if buffered {
        trace.last_size
    } else {
        trace.first_size
    };
    for persistent in [false, true] {
        let mut vm = before_reader_callback_return();
        let (outcome, denied) = dispatch(&mut vm, at, persistent);
        assert_eq!(denied.first_denied_size, bytes);
        let error = outcome.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        if !persistent {
            assert_eq!(error.message, "Return values allocation failed");
        }
        assert!(!vm.is_running());
        vm.try_collect_garbage().unwrap();
        assert_eq!(
            vm.eval("(list retained cursor calls)").unwrap().values,
            ["(old 1 1)"]
        );
        // The external callback has already consumed 'a'. Before publication its
        // side effect cannot be undone. After publication the port retains 'a'.
        vm.eval("(set! retained (get-datum p))").unwrap();
        let expected = if buffered { "(a 2 2)" } else { "(b 4 4)" };
        assert_eq!(
            vm.eval("(list retained cursor calls)").unwrap().values,
            [expected]
        );
        if buffered {
            assert_eq!(vm.eval("(get-datum p)").unwrap().values, ["b"]);
        }
        assert_eq!(vm.eval("(list cursor calls)").unwrap().values, ["(4 4)"]);
        assert_eq!(
            vm.eval("(eof-object? (get-datum p))").unwrap().values,
            ["#t"]
        );
    }
    eprintln!(
        "reader_peek bytes={bytes} request={} rejection_modes=2 buffered={buffered}",
        at
    );
}

#[test]
fn reader_peek_callback_arguments_failure_preserves_cursor_and_retries() {
    reject_reader_peek_storage(false);
}

#[test]
fn reader_peek_continuation_arguments_failure_retains_buffer_and_retries() {
    reject_reader_peek_storage(true);
}

fn check_port_condition(setup: &str, program: &str, operation: &str, verify: &str) {
    let prepare = || {
        let mut vm = Vm::default();
        vm.eval(setup).unwrap();
        vm.start(program).unwrap();
        let expected = format!("CALL {operation}");
        for _ in 0..2048 {
            if vm.debug_event().operation == expected {
                return vm;
            }
            let state = vm.run_slice(1).unwrap();
            assert!(
                matches!(state, RunState::Yielded),
                "{expected} was not reached: {state:?}"
            );
        }
        panic!("{expected} was not reached");
    };
    let mut probe = prepare();
    let (result, trace) = dispatch(&mut probe, 0, false);
    assert!(matches!(result.unwrap(), RunState::Yielded));
    assert!(trace.requests > 0);
    eprintln!("condition {operation} requests={}", trace.requests);
    for at in 1..=trace.requests {
        for persistent in [false, true] {
            let mut vm = prepare();
            eprintln!("condition {operation} at={at} persistent={persistent}");
            let (result, state) = dispatch(&mut vm, at, persistent);
            assert!(state.denied > 0);
            assert_eq!(
                result.unwrap_err().kind,
                ErrorKind::Resource,
                "{operation} at {at}"
            );
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval(program).unwrap().values, ["#t"]);
            assert_eq!(vm.eval(verify).unwrap().values, ["#t"]);
        }
    }
}

const ENCODING_CONDITION: &str = r#"
    (guard (e ((i/o-encoding-error? e)
                (and (eq? (i/o-error-port e) p)
                     (char=? (i/o-encoding-error-char e) #\x20ac))))
      (put-char p #\x20ac) #f)"#;

#[test]
fn port_condition_direct_encoding() {
    check_port_condition(
        r#"(define tx (make-transcoder (latin-1-codec) (eol-style none) (error-handling-mode raise)))
           (define outputs (call-with-values (lambda () (open-bytevector-output-port tx)) list))
           (define p (car outputs))
           (define extract (cadr outputs))"#,
        ENCODING_CONDITION,
        "put-char",
        r#"(begin (put-char p #\A) (equal? (extract) #vu8(65)))"#,
    );
}

#[test]
fn port_condition_transcoded_encoding() {
    check_port_condition(
        r#"(define tx (make-transcoder (latin-1-codec) (eol-style none) (error-handling-mode raise)))
           (define bytes '())
           (define raw (make-custom-binary-output-port "sink"
             (lambda (b start n) (set! bytes (cons (bytevector-u8-ref b start) bytes)) n)
             #f #f #f))
           (define p (transcoded-port raw tx))"#,
        ENCODING_CONDITION,
        "%transcoded-encode",
        r#"(begin (put-char p #\A) (equal? bytes '(65)))"#,
    );
}

#[test]
fn port_condition_seek_reuses_argument_storage() {
    for at in [1, 2] {
        let mut vm = Vm::default();
        vm.eval(r#"(define p (open-string-input-port "AB"))"#)
            .unwrap();
        vm.start("(set-port-position! p 1)").unwrap();
        for _ in 0..64 {
            if vm.debug_event().operation == "CALL set-port-position!" {
                break;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        assert_eq!(vm.debug_event().operation, "CALL set-port-position!");
        let (result, state) = dispatch(&mut vm, at, true);
        if at == 1 {
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(state.denied > 0);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("(port-position p)").unwrap().values, ["0"]);
            vm.eval("(set-port-position! p 1)").unwrap();
        } else {
            assert!(matches!(result.unwrap(), RunState::Yielded));
            assert_eq!(state.requests, 1);
            assert_eq!(state.denied, 0);
            while matches!(vm.run_slice(16).unwrap(), RunState::Yielded) {}
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("(port-position p)").unwrap().values, ["1"]);
    }
}

#[test]
fn port_condition_invalid_position() {
    check_port_condition(
        r#"(define p (open-string-input-port "AB")) (set-port-position! p 1)"#,
        r#"(guard (e ((i/o-invalid-position-error? e)
                     (and (eq? (i/o-error-port e) p) (= (i/o-error-position e) 42))))
             (set-port-position! p 42) #f)"#,
        "set-port-position!",
        r#"(and (= (port-position p) 1) (char=? (get-char p) #\B))"#,
    );
}

fn before_port_dispatch(program: &str) -> Vm {
    let mut vm = Vm::default();
    vm.eval(
        r#"
        (define calls 0)
        (define (record n) (set! calls (+ calls 1)) n)
        (define input (make-custom-textual-input-port "in"
          (lambda (b start count) (record 0))
          (lambda () (record 7)) (lambda (pos) (record pos)) #f))
        (define (output)
          (make-custom-binary-output-port "out"
            (lambda (b start count) (record count)) #f #f #f))
        (define raw (output))
        (define text (transcoded-port (output) (native-transcoder)))
        (define buf (make-string 1 #\x))
        "#,
    )
    .unwrap();
    let op = program[1..].split_whitespace().next().unwrap();
    let event = format!("CALL {op}");
    vm.start(program).unwrap();
    for _ in 0..64 {
        if vm.debug_event().operation == event {
            return vm;
        }
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    panic!("{event} was not reached");
}

fn check_port_dispatch(program: &str, calls: &str) {
    let (result, trace) = dispatch(&mut before_port_dispatch(program), 0, false);
    assert!(matches!(result.unwrap(), RunState::Yielded));
    assert!(trace.requests > 0, "{program}");
    for at in 1..=trace.requests {
        for persistent in [false, true] {
            let mut vm = before_port_dispatch(program);
            let (result, denied) = dispatch(&mut vm, at, persistent);
            assert!(denied.denied > 0);
            assert_eq!(
                result.unwrap_err().kind,
                ErrorKind::Resource,
                "{program} at {at}"
            );
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("calls").unwrap().values, ["0"]);
            vm.eval(program).unwrap();
            assert_eq!(vm.eval("calls").unwrap().values, [calls], "{program}");
            assert_eq!(
                vm.eval("(char=? #\\x (string-ref buf 0))").unwrap().values,
                ["#t"]
            );
        }
    }
}

#[test]
fn port_dispatch_position() {
    check_port_dispatch("(port-position input)", "1");
}

#[test]
fn port_dispatch_set_position() {
    check_port_dispatch("(set-port-position! input 7)", "1");
}

#[test]
fn port_dispatch_read_line() {
    check_port_dispatch("(get-line input)", "1");
}

#[test]
fn port_dispatch_read_all() {
    check_port_dispatch("(get-string-all input)", "1");
}

#[test]
fn port_dispatch_read_count() {
    check_port_dispatch("(get-string-n input 1)", "1");
}

#[test]
fn port_dispatch_read_into() {
    check_port_dispatch("(get-string-n! input buf 0 1)", "1");
}

#[test]
fn port_dispatch_read_datum() {
    check_port_dispatch("(get-datum input)", "1");
}

#[test]
fn port_dispatch_write() {
    check_port_dispatch("(put-u8 raw 42)", "1");
}

#[test]
fn port_dispatch_transcoded_write() {
    check_port_dispatch("(put-char text #\\A)", "1");
}

#[test]
fn port_dispatch_flush() {
    check_port_dispatch("(flush-output-port text)", "0");
}

fn before_custom_close(transcoded: bool, with_callback: bool) -> Vm {
    let mut vm = Vm::default();
    vm.eval(
        r#"
        (define calls 0)
        (define raw (make-custom-binary-output-port "close"
          (lambda (buf start count) count) #f #f
          (lambda () (set! calls (+ calls 1)))))
    "#,
    )
    .unwrap();
    if !with_callback {
        vm.eval(
            r#"(define p (make-custom-binary-output-port "no-close"
          (lambda (buf start count) (set! calls (+ calls 1)) count) #f #f #f))"#,
        )
        .unwrap();
    } else if transcoded {
        vm.eval("(define p (transcoded-port raw (native-transcoder)))")
            .unwrap();
    } else {
        vm.eval("(define p raw)").unwrap();
    }
    vm.start("(close-port p)").unwrap();
    for _ in 0..64 {
        if vm.debug_event().operation == "CALL close-port" {
            return vm;
        }
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    panic!("close-port dispatch was not reached");
}

fn reject_custom_close(transcoded: bool) {
    let (result, trace) = dispatch(&mut before_custom_close(transcoded, true), 0, false);
    assert!(matches!(result.unwrap(), RunState::Yielded));
    assert!(trace.requests > 0);
    for at in 1..=trace.requests {
        for persistent in [false, true] {
            let mut vm = before_custom_close(transcoded, true);
            eprintln!(
                "close transcoded={transcoded} at={at}/{} persistent={persistent}",
                trace.requests
            );
            let (result, denied) = dispatch(&mut vm, at, persistent);
            assert!(denied.denied > 0);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("calls").unwrap().values, ["0"]);
            vm.eval("(close-port p)").unwrap();
            assert_eq!(vm.eval("calls").unwrap().values, ["1"]);
            vm.eval("(close-port p)").unwrap();
            assert_eq!(vm.eval("calls").unwrap().values, ["1"]);
        }
    }
}

#[test]
fn custom_close_direct_retries_callback_admission() {
    reject_custom_close(false);
}

#[test]
fn custom_close_transcoded_retries_callback_admission() {
    reject_custom_close(true);
}

#[test]
fn custom_close_without_handler_stays_open_on_return_refusal() {
    let (result, trace) = dispatch(&mut before_custom_close(false, false), 0, false);
    result.unwrap();
    assert!(trace.requests > 0);
    for at in 1..=trace.requests {
        for persistent in [false, true] {
            let mut vm = before_custom_close(false, false);
            let (result, denied) = dispatch(&mut vm, at, persistent);
            assert!(denied.denied > 0);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            vm.try_collect_garbage().unwrap();
            vm.eval("(put-u8 p 42)").unwrap();
            assert_eq!(vm.eval("calls").unwrap().values, ["1"]);
            vm.eval("(close-port p)").unwrap();
            assert!(vm.eval("(put-u8 p 42)").is_err());
            assert_eq!(vm.eval("calls").unwrap().values, ["1"]);
        }
    }
}

#[test]
fn pending_numeric_state_recovers_when_its_box_cannot_be_allocated() {
    const PROGRAM: &str = "(set! retained (gcd 121393 196418))";
    let ready = || before_numeric_call(PROGRAM, "gcd");
    // The pending state is allocated after validating and copying the inputs.
    let (ok, trace) = dispatch(&mut ready(), 0, false);
    assert!(matches!(ok, Ok(RunState::Yielded)));
    assert!(trace.requests > 0);
    for persistent in [false, true] {
        let mut vm = ready();
        let (outcome, injection) = dispatch(&mut vm, trace.requests, persistent);
        assert!(injection.denied > 0);
        let error = outcome.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        if persistent {
            assert!(injection.denied > 1 && error.message.is_empty());
        } else {
            assert_eq!(error.message, "Numeric work state allocation failed");
        }
        assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
        vm.try_collect_garbage().unwrap();
        vm.eval(PROGRAM).unwrap();
        assert_eq!(vm.eval("retained").unwrap().values, ["1"]);
    }
}

#[test]
fn numeric_operand_storage_recovers_at_each_growth_boundary() {
    for (op, expected, width) in [
        ("+", "144", size_of::<parrot_scheme_rust::Number>()),
        ("gcd", "16", size_of::<parrot_scheme_rust::Number>()),
        ("bitwise-ior", "16", size_of::<num_bigint::BigInt>()),
    ] {
        let program = format!("(set! retained ({op} 16 16 16 16 16 16 16 16 16))");
        for capacity in [4, 8, 16] {
            let mut vm = before_numeric_call(&program, op);
            ACTIVE.set(Some(Injection {
                watch_size: capacity * width,
                ..Injection::default()
            }));
            let result = vm.run_slice(1);
            let trace = ACTIVE.replace(None).unwrap();
            assert!(matches!(result, Ok(RunState::Yielded)));
            assert!(trace.last_match > 0, "{op}: {capacity}");
            for persistent in [false, true] {
                let mut vm = before_numeric_call(&program, op);
                let (result, denial) = dispatch(&mut vm, trace.last_match, persistent);
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::Resource);
                if persistent {
                    assert!(denial.denied > 1 && error.message.is_empty());
                } else {
                    assert_eq!(error.message, "Numeric operand buffer allocation failed");
                }
                assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
                vm.try_collect_garbage().unwrap();
                vm.eval(&program).unwrap();
                assert_eq!(vm.eval("retained").unwrap().values, [expected]);
            }
        }
    }
}

#[test]
fn two_operand_integer_division_skips_numeric_buffer_allocation() {
    for (name, expected) in [("quotient", "-3"), ("remainder", "-2"), ("modulo", "3")] {
        let source = format!("(set! retained ({name} -17 5))");
        let mut vm = before_numeric_call(&source, name);
        ACTIVE.set(Some(Injection {
            watch_size: 4 * size_of::<parrot_scheme_rust::Number>(),
            ..Injection::default()
        }));
        let result = vm.run_slice(1);
        let trace = ACTIVE.replace(None).unwrap();
        assert!(matches!(result, Ok(RunState::Yielded)));
        assert_eq!(trace.last_match, 0);
        while matches!(vm.run_slice(1).unwrap(), RunState::Yielded) {}
        assert_eq!(vm.eval("retained").unwrap().values, [expected]);
    }
}

#[test]
fn rectangular_number_storage_recovers_after_allocation_failure() {
    use parrot_scheme_rust::Number;
    const SOURCE: &str = "(set! retained (make-rectangular 3.0 4.0))";
    let ready = || before_numeric_call(SOURCE, "make-rectangular");
    let trace_at_size = |size| {
        let mut vm = ready();
        ACTIVE.set(Some(Injection {
            watch_size: size,
            ..Injection::default()
        }));
        let result = vm.run_slice(1);
        let trace = ACTIVE.replace(None).unwrap();
        assert!(matches!(result, Ok(RunState::Yielded)));
        trace
    };
    assert_eq!(trace_at_size(4 * size_of::<Number>()).last_match, 0);
    let boxes = trace_at_size(size_of::<(Number, Number)>());
    assert!(boxes.first_match > 0);
    let mut requests = vec![boxes.first_match, boxes.last_match];
    requests.dedup();
    for request in requests {
        for persistent in [false, true] {
            let mut vm = ready();
            let (result, denial) = dispatch(&mut vm, request, persistent);
            let error = result.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            if persistent {
                assert!(denial.denied > 1 && error.message.is_empty());
            } else {
                assert_eq!(error.message, "Complex number storage allocation failed");
            }
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
            vm.try_collect_garbage().unwrap();
            vm.eval(SOURCE).unwrap();
            assert_eq!(vm.eval("(= retained 3+4i)").unwrap().values, ["#t"]);
        }
    }
}

#[test]
#[ignore = "upstream num-bigint 0.4.8 BigUint::new performs an infallible Vec<u64> allocation on 64-bit targets"]
fn unary_negation_preserves_the_session_at_each_allocation_boundary() {
    for (operand, expected) in [
        (
            "123456789012345678901234567890",
            "-123456789012345678901234567890",
        ),
        (
            "123456789012345678901234567890+3i",
            "-123456789012345678901234567890-3i",
        ),
    ] {
        let source = format!("(set! retained (- {operand}))");
        let mut calibration = before_numeric_call(&source, "-");
        ACTIVE.set(Some(Injection::default()));
        let result = calibration.run_slice(1);
        let trace = ACTIVE.replace(None).unwrap();
        assert!(matches!(result, Ok(RunState::Yielded)));
        assert!(trace.requests > 0, "no allocation boundary for {operand}");
        for at in 1..=trace.requests {
            for persistent in [false, true] {
                let mut vm = before_numeric_call(&source, "-");
                let (result, denial) = dispatch(&mut vm, at, persistent);
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::Resource);
                assert!(denial.denied > 0);
                if persistent {
                    assert!(error.message.is_empty());
                }
                assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
                vm.try_collect_garbage().unwrap();
                vm.eval(&source).unwrap();
                assert_eq!(vm.eval("retained").unwrap().values, [expected]);
            }
        }
    }
}

#[test]
#[ignore = "upstream num-bigint 0.4.8 BigUint::new performs an infallible Vec<u64> allocation on 64-bit targets"]
fn complex_operands_preserve_the_input_and_binding_after_allocation_failure() {
    for input in [
        "3.25-4.5i",
        "3/7-4/9i",
        "1208925819614629174706179/1208925819614629174706177-1208925819614629174706181/1208925819614629174706179i",
    ] {
        for op in ["+", "-"] {
            let program = format!("(set! retained ({op} {input}))");
            let ready = || before_numeric_call(&program, op);
            let (outcome, normal) = dispatch(&mut ready(), 0, false);
            assert!(matches!(outcome, Ok(RunState::Yielded)));
            assert!(normal.requests > 0);
            for request in 1..=normal.requests {
                for persistent in [false, true] {
                    let mut vm = ready();
                    let (outcome, refusal) = dispatch(&mut vm, request, persistent);
                    assert!(refusal.denied > 0);
                    assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
                    assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
                    vm.try_collect_garbage().unwrap();
                    vm.eval(&program).unwrap();
                    let check = format!("(= ({op} retained) {input})");
                    assert_eq!(vm.eval(&check).unwrap().values, ["#t"]);
                }
            }
        }
    }
}

fn fixture() -> Vm {
    let mut vm = Vm::default();
    vm.eval("(define retained 'old)").unwrap();
    vm.start(SOURCE).unwrap();
    vm
}

fn dispatch(
    vm: &mut Vm,
    at: usize,
    persistent: bool,
) -> (parrot_scheme_rust::Result<RunState>, Injection) {
    ACTIVE.set(Some(Injection {
        at,
        persistent,
        ..Injection::default()
    }));
    let result = vm.run_slice(1);
    let state = ACTIVE.replace(None).unwrap();
    (result, state)
}

// Importing a Boolean needs no heap object. While growth is denied this counts
// the exact number of root slots still available in this VM's registry.
fn fill_root_slots(vm: &mut Vm) -> Vec<Root> {
    let mut slots = Vec::new();
    loop {
        ACTIVE.set(Some(Injection {
            at: 1,
            ..Injection::default()
        }));
        let result = vm.import_value(&Datum::Boolean(true), false);
        let attempt = ACTIVE.replace(None).unwrap();
        match result {
            Ok(root) => {
                assert_eq!(attempt.requests, 0);
                slots.push(root);
            }
            Err(error) => {
                assert_eq!(error.message, "Host root registry allocation failed");
                return slots;
            }
        }
    }
}

#[test]
fn uncaught_condition_root_and_snapshot_recover_independently() {
    const PROGRAM: &str = "(set! retained (raise #t))";
    let ready = || {
        let mut vm = before_numeric_call(PROGRAM, "raise");
        let first = vm.import_value(&Datum::Character('x'), false).unwrap();
        let held = fill_root_slots(&mut vm);
        (vm, first, held)
    };
    let (mut calibration, _first, _held) = ready();
    ACTIVE.set(Some(Injection::default()));
    let extra = calibration
        .import_value(&Datum::Boolean(true), false)
        .unwrap();
    let growth = ACTIVE.replace(None).unwrap();
    assert_eq!(growth.requests, 1);
    drop(extra);
    let expanded_free = fill_root_slots(&mut calibration).len();
    let (mut baseline, _first, _held) = ready();
    ACTIVE.set(Some(Injection {
        watch_size: growth.first_size,
        ..Injection::default()
    }));
    let normal = baseline.run_slice(1).unwrap_err();
    let trace = ACTIVE.replace(None).unwrap();
    assert_eq!(normal.kind, ErrorKind::Uncaught);
    assert_eq!(normal.raised.as_deref(), Some(&Datum::Boolean(true)));
    assert!(trace.first_match > 0);
    for (after_growth, diagnostic) in [
        (0, "Host root registry allocation failed"),
        (1, "Condition root storage allocation failed"),
        (2, "#t"),
    ] {
        for persistent in [false, true] {
            let (mut vm, first, held) = ready();
            let (result, trace) = dispatch(&mut vm, trace.first_match + after_growth, persistent);
            let error = result.unwrap_err();
            assert!(trace.denied > 0);
            let expected_free = if after_growth == 0 { 0 } else { expanded_free };
            if after_growth == 2 {
                assert_eq!(error.kind, ErrorKind::Uncaught);
                assert_eq!(error.message, diagnostic);
                assert!(error.raised.is_none());
                assert_eq!(
                    vm.export_value(error.condition.as_ref().unwrap()).unwrap(),
                    Datum::Boolean(true)
                );
                assert_eq!(fill_root_slots(&mut vm).len(), expected_free - 1);
            } else {
                assert_eq!(error.kind, ErrorKind::Resource);
                assert!(error.condition.is_none());
                assert_eq!(error.message, if persistent { "" } else { diagnostic });
                assert_eq!(fill_root_slots(&mut vm).len(), expected_free);
            }
            drop(error);
            assert_eq!(fill_root_slots(&mut vm).len(), expected_free);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.export_value(&first).unwrap(), Datum::Character('x'));
            assert!(
                held.iter()
                    .all(|r| vm.export_value(r).unwrap() == Datum::Boolean(true))
            );
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
            assert_eq!(
                vm.eval(PROGRAM).unwrap_err().raised.as_deref(),
                Some(&Datum::Boolean(true))
            );
        }
    }
}

#[test]
#[ignore = "upstream num-bigint 0.4.8 BigUint::new performs an infallible Vec<u64> allocation on 64-bit targets"]
fn compound_raised_datum_survives_every_snapshot_allocation_failure() {
    let mut vm = Vm::default();
    vm.eval(
        "(define retained 'old)
        (define leaf (vector \"λ🙂\" 'leaf #vu8(10 30 255) 123456789012345678901234567890/7))
        (define graph (cons leaf (cons leaf '(a b c d e f g h i j . tail))))",
    )
    .unwrap();
    let root = vm.eval("graph").unwrap().objects.pop().unwrap();
    let prepare = |vm: &mut Vm| {
        vm.start("(set! retained (raise graph))").unwrap();
        for _ in 0..64 {
            if vm.debug_event().operation == "CALL raise" {
                return;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        panic!("raise dispatch was not reached");
    };
    let expected = vm.export_value(&root).unwrap();
    ACTIVE.set(Some(Injection::default()));
    let exported = vm.export_value(&root);
    let count = ACTIVE.replace(None).unwrap().requests;
    assert_eq!(exported.unwrap(), expected);
    assert!(count > 0);
    for persistent in [false, true] {
        for at in 1..=count {
            ACTIVE.set(Some(Injection {
                at,
                persistent,
                ..Injection::default()
            }));
            let outcome = vm.export_value(&root);
            let attempt = ACTIVE.replace(None).unwrap();
            assert!(attempt.denied > 0);
            let error = outcome.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            if persistent {
                assert!(error.message.is_empty());
            }
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.export_value(&root).unwrap(), expected);
        }
    }
    prepare(&mut vm);
    let raised = vm.run_slice(1).unwrap_err();
    assert_eq!(raised.kind, ErrorKind::Uncaught);
    assert_eq!(raised.raised.as_deref(), Some(&expected));
    assert_eq!(raised.condition.as_deref(), Some(&root));
    assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
    let cycle = vm
        .eval("(let ((p (cons #f '()))) (set-cdr! p p) p)")
        .unwrap();
    assert_eq!(
        vm.export_value(&cycle.objects[0]).unwrap_err().message,
        "Cyclic value cannot cross datum boundary"
    );
    eprintln!("snapshot_sites={count} rejection_modes=2");
}

#[test]
fn uncaught_message_and_payload_allocation_have_distinct_recovery() {
    for (binding, message_copy) in [
        ("(make-bytevector 257 1)", false),
        (
            "(condition (make-warning) (make-message-condition (make-string 257 #\\x)) (make-message-condition \"later\"))",
            true,
        ),
    ] {
        let mut vm = Vm::default();
        vm.eval(&format!(
            "(define payload {binding}) (define retained 'old)"
        ))
        .unwrap();
        let payload = vm.eval("payload").unwrap().objects.pop().unwrap();
        for persistent in [false, true] {
            vm.start("(set! retained (raise payload))").unwrap();
            for _ in 0..64 {
                if vm.debug_event().operation == "CALL raise" {
                    break;
                }
                assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            }
            assert_eq!(vm.debug_event().operation, "CALL raise");
            ACTIVE.set(Some(Injection {
                watch_size: 257,
                reject_watched_size: true,
                persistent,
                ..Injection::default()
            }));
            // 长消息会先让出执行权，分配器须覆盖精确预留 UTF-8 缓冲区的后续分片。
            let mut outcome = vm.run_slice(1);
            while matches!(outcome, Ok(RunState::Yielded)) {
                outcome = vm.run_slice(1);
            }
            let injection = ACTIVE.replace(None).unwrap();
            assert_eq!(injection.first_denied_size, 257);
            let error = outcome.unwrap_err();
            vm.try_collect_garbage().unwrap();
            if message_copy {
                assert_eq!(error.kind, ErrorKind::Resource);
                assert!(error.condition.is_none());
                assert_eq!(error.message.is_empty(), persistent);
            } else {
                assert_eq!(error.kind, ErrorKind::Uncaught);
                assert!(error.raised.is_none());
                assert_eq!(error.condition.as_deref(), Some(&payload));
                assert_eq!(
                    vm.export_value(error.condition.as_ref().unwrap()).unwrap(),
                    Datum::Bytevector(vec![1; 257])
                );
            }
            drop(error);
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
            let retry = vm.eval("(raise payload)").unwrap_err();
            assert_eq!(retry.kind, ErrorKind::Uncaught);
            assert_eq!(retry.condition.as_deref(), Some(&payload));
            if message_copy {
                assert_eq!(retry.message, "x".repeat(257));
                assert!(retry.raised.is_none());
            } else {
                assert_eq!(
                    retry.raised.as_deref(),
                    Some(&Datum::Bytevector(vec![1; 257]))
                );
            }
        }
    }
}

#[test]
fn a_second_single_operand_can_reuse_storage_during_allocator_failure() {
    let mut vm = Vm::default();
    vm.eval("(define flag #t)").unwrap();
    vm.start("(if flag #t #f)").unwrap();
    // Load the condition, then consume it in JumpFalse.
    for _ in 0..2 {
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    let (result, trace) = dispatch(&mut vm, 1, true);
    assert!(matches!(result, Ok(RunState::Yielded)));
    assert_eq!(trace.requests, 0);
    // Completion also advances the incremental GC after the operand dispatch.
    match vm.run_slice(100_000).unwrap() {
        RunState::Complete(result) => assert_eq!(result.values, ["#t"]),
        other => panic!("unexpected result: {other:?}"),
    }
}

#[test]
fn allocation_failures_on_first_operand_leave_vm_reusable() {
    let (result, profile) = dispatch(&mut fixture(), 0, false);
    assert!(matches!(result, Ok(RunState::Yielded)));
    let messages = [
        "Operand value allocation failed",
        "Operand stack allocation failed",
    ];
    assert_eq!(profile.requests, messages.len());
    for (index, message) in messages.iter().enumerate() {
        for persistent in [false, true] {
            let mut vm = fixture();
            let (result, state) = dispatch(&mut vm, index + 1, persistent);
            let error = result.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            if persistent {
                assert!(state.denied > 1 && error.message.is_empty());
            } else {
                assert_eq!(state.denied, 1);
                assert_eq!(&error.message, message);
            }
            assert!(!vm.is_running());
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
            vm.eval(SOURCE).unwrap();
            assert_eq!(vm.eval("retained").unwrap().values, ["#t"]);
        }
    }
    println!(
        "checked {} allocation sites with both rejection policies",
        profile.requests
    );
}

fn assert_return_recovery(
    vm: &mut Vm,
    result: parrot_scheme_rust::Result<RunState>,
    state: Injection,
    source: &str,
) {
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    if state.persistent {
        assert!(state.denied > 1 && error.message.is_empty());
    } else {
        assert_eq!(state.denied, 1);
        assert_eq!(error.message, "Return values allocation failed");
    }
    assert!(!vm.is_running());
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
    vm.eval(source).unwrap();
    assert_eq!(vm.eval("retained").unwrap().values, ["#t"]);
}

#[test]
fn host_callback_result_allocation_leaves_vm_reusable() {
    const HOST_SOURCE: &str = "(set! retained (host-value))";
    for persistent in [false, true] {
        let mut vm = Vm::default();
        let mut inject = true;
        vm.register("host-value", move |_| {
            if inject {
                inject = false;
                ACTIVE.set(Some(Injection {
                    at: 1,
                    persistent,
                    ..Injection::default()
                }));
            }
            Ok(parrot_scheme_rust::Datum::Boolean(true))
        })
        .unwrap();
        vm.eval("(define retained 'old)").unwrap();
        vm.start(HOST_SOURCE).unwrap();
        loop {
            let result = vm.run_slice(1);
            if let Some(state) = ACTIVE.replace(None) {
                assert_return_recovery(&mut vm, result, state, HOST_SOURCE);
                break;
            }
            assert!(matches!(result, Ok(RunState::Yielded)));
        }
    }
}

const COMPARISON: &str = "(set! retained (string=? text text))";

#[test]
fn host_registration_prepares_storage_before_publishing_the_binding() {
    use parrot_scheme_rust::Datum;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Capture([u8; 733], Arc<AtomicUsize>);
    impl Drop for Capture {
        fn drop(&mut self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
    }
    let fixture = || {
        let mut vm = Vm::default();
        for name in ["existing", "first", "second", "third"] {
            vm.register(name, |_| Ok(Datum::Boolean(false))).unwrap();
        }
        vm.eval("(define original existing)").unwrap();
        vm
    };
    let register = |vm: &mut Vm, name: &str, at, persistent, dropped: &Arc<AtomicUsize>| {
        let capture = Capture([17; 733], dropped.clone());
        let callback =
            move |_: &[Datum]| Ok(Datum::Boolean(std::hint::black_box(&capture).0[732] == 17));
        ACTIVE.set(Some(Injection {
            at,
            persistent,
            watch_size: size_of_val(&callback),
            ..Injection::default()
        }));
        let result = vm.register(name, callback);
        (result, ACTIVE.replace(None).unwrap())
    };
    for name in ["fresh", "existing"] {
        let mut control = fixture();
        let count = Arc::new(AtomicUsize::new(0));
        let (ok, trace) = register(&mut control, name, 0, false, &count);
        ok.unwrap();
        let boxed = trace.last_match;
        assert!(boxed > 0 && boxed < trace.requests);
        assert_eq!(count.load(Ordering::SeqCst), 0);
        drop(control);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let mut sites = vec![
            (
                boxed,
                trace.watch_size,
                "Host callback storage allocation failed",
            ),
            (
                boxed + 1,
                8 * size_of::<Box<dyn Fn()>>(),
                "Host callback table allocation failed",
            ),
        ];
        if name == "fresh" {
            sites.push((boxed + 2, name.len(), "Cannot allocate binding name"));
            assert_eq!(trace.requests, boxed + 3);
            sites.push((boxed + 3, trace.last_size, "Cannot allocate binding node"));
        }
        for (at, bytes, message) in sites {
            for persistent in [false, true] {
                let mut vm = fixture();
                let dropped = Arc::new(AtomicUsize::new(0));
                let globals = vm.debug_snapshot(None).globals;
                let allocated = vm.resources().allocation_bytes;
                let (result, injection) = register(&mut vm, name, at, persistent, &dropped);
                assert_eq!(vm.resources().allocation_bytes, allocated);
                assert_eq!(vm.debug_snapshot(None).globals, globals);
                let error = result.unwrap_err();
                assert_eq!(injection.first_denied_size, bytes);
                assert_eq!(error.kind, ErrorKind::Resource);
                if persistent {
                    assert!(injection.denied > 1 && error.message.is_empty());
                } else {
                    assert_eq!(error.message, message);
                }
                assert_eq!(dropped.load(Ordering::SeqCst), 1);
                vm.try_collect_garbage().unwrap();
                assert_eq!(vm.eval("(original)").unwrap().values, ["#f"]);
                if name == "fresh" {
                    assert_eq!(vm.eval("fresh").unwrap_err().kind, ErrorKind::Unbound);
                } else {
                    assert_eq!(vm.eval("(existing)").unwrap().values, ["#f"]);
                }
                register(&mut vm, name, 0, false, &dropped).0.unwrap();
                assert_eq!(vm.eval(&format!("({name})")).unwrap().values, ["#t"]);
                assert_eq!(vm.eval("(original)").unwrap().values, ["#f"]);
                drop(vm);
                assert_eq!(dropped.load(Ordering::SeqCst), 2);
            }
        }
    }
}

#[test]
fn collection_allocation_failures_preserve_roots_code_and_unreleased_payloads() {
    use parrot_scheme_rust::{HostType, LibrarySet, Limits};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let program = format!("(if #t (kept) (vector {}))", "(lambda () 0) ".repeat(640));
    let token = HostType::<DropCount>::new("gc.probe").unwrap();
    let prepare = || {
        let mut vm = Vm::with_libraries(Limits::default(), LibrarySet::only(&[]).unwrap()).unwrap();
        let closure = vm.eval("(define kept (let ((v (vector 40 2))) (lambda () (+ (vector-ref v 0) (vector-ref v 1))))) kept")
            .unwrap().objects.remove(0);
        vm.start(&program).unwrap();
        let live = Arc::new(AtomicUsize::new(0));
        let dead = Arc::new(AtomicUsize::new(0));
        let rooted = vm
            .import_reference(token.wrap(DropCount(live.clone())).unwrap())
            .unwrap();
        drop(
            vm.import_reference(token.wrap(DropCount(dead.clone())).unwrap())
                .unwrap(),
        );
        (vm, closure, rooted, live, dead)
    };
    let collect = |vm: &mut Vm, at: usize, persistent: bool| {
        ACTIVE.set(Some(Injection {
            at,
            persistent,
            ..Injection::default()
        }));
        let result = vm.try_collect_garbage();
        (result, ACTIVE.replace(None).unwrap())
    };
    let (mut control, _closure, _rooted, live, dead) = prepare();
    let (result, baseline) = collect(&mut control, 0, false);
    result.unwrap();
    assert_eq!(dead.load(Ordering::SeqCst), 1);
    assert_eq!(live.load(Ordering::SeqCst), 0);
    assert!(baseline.requests > 2);
    let mut saw_trace = false;
    let mut saw_code_marks = false;
    let mut saw_root_page = false;
    let mut saw_root_cursor = false;
    for at in 1..=baseline.requests {
        for persistent in [false, true] {
            let (mut vm, closure, rooted, live, dead) = prepare();
            let budget = vm.resources().allocation_bytes;
            let (result, observed) = collect(&mut vm, at, persistent);
            let error = result.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource, "request {at}");
            if persistent {
                assert!(observed.denied >= 2 && error.message.is_empty());
            } else {
                assert_eq!(observed.denied, 1);
                if error.message == "GC trace workspace allocation failed" && !saw_trace {
                    // The first failed root queue may allocate its diagnostic only.
                    assert_eq!(observed.requests, at + 1);
                    saw_trace = true;
                }
                saw_root_cursor |= error.message == "Continuation root cursor allocation failed";
                saw_root_page |= error.message == "Continuation root page allocation failed";
                saw_code_marks |= error.message == "GC code marks allocation failed";
                assert!(
                    matches!(
                        error.message.as_str(),
                        "GC trace workspace allocation failed"
                            | "GC collection allocation failed"
                            | "VM collection plan allocation failed"
                            | "GC code marks allocation failed"
                            | "GC code free slots allocation failed"
                            | "Continuation root page allocation failed"
                            | "Continuation root cursor allocation failed"
                            | "Continuation root stack allocation failed"
                    ),
                    "request {at}: {error:?}"
                );
            }
            assert_eq!(vm.resources().allocation_bytes, budget);
            assert_eq!(live.load(Ordering::SeqCst), 0);
            assert_eq!(
                dead.load(Ordering::SeqCst),
                0,
                "incomplete trace must not sweep"
            );
            assert!(token.accepts(&vm.export_reference(&rooted).unwrap()));
            vm.try_collect_garbage().unwrap();
            assert_eq!(dead.load(Ordering::SeqCst), 1);
            let result = loop {
                match vm.run_slice(256).unwrap() {
                    RunState::Yielded => continue,
                    RunState::Complete(result) => break result,
                    #[cfg(feature = "std")]
                    RunState::Waiting { .. } => panic!("unexpected suspension"),
                }
            };
            assert_eq!(result.values, ["42"]);
            assert_eq!(vm.call_value(&closure, &[]).unwrap().values, ["42"]);
            assert_eq!(vm.eval("(kept)").unwrap().values, ["42"]);
            drop(rooted);
            vm.try_collect_garbage().unwrap();
            vm.try_collect_garbage().unwrap();
            assert_eq!(live.load(Ordering::SeqCst), 1);
            assert_eq!(dead.load(Ordering::SeqCst), 1);
        }
    }
    assert!(saw_trace && saw_code_marks && saw_root_page && saw_root_cursor);
}

fn comparison_vm() -> Vm {
    let mut vm = Vm::default();
    vm.eval("(define retained 'old) (define text (make-string 4096 #\\a))")
        .unwrap();
    vm.start(COMPARISON).unwrap();
    vm
}

#[test]
fn sliced_native_result_allocation_leaves_vm_reusable() {
    // Comparison scans many blocks without allocating. Its first allocation
    // after that scan packages the final boolean for the caller.
    let mut calibration = comparison_vm();
    let mut quiet = 0;
    let mut target = None;
    for step in 0..256 {
        let (result, profile) = dispatch(&mut calibration, 0, false);
        assert!(matches!(result, Ok(RunState::Yielded)));
        if profile.requests == 0 {
            quiet += 1;
        } else if quiet >= 32 {
            target = Some(step);
            break;
        } else {
            quiet = 0;
        }
    }
    let step = target.expect("missing return from sliced comparison");
    for persistent in [false, true] {
        let mut vm = comparison_vm();
        for _ in 0..step {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        let (result, state) = dispatch(&mut vm, 1, persistent);
        assert_return_recovery(&mut vm, result, state, COMPARISON);
    }
}

#[test]
fn two_value_result_allocation_preserves_order_on_retry() {
    const SOURCE: &str = "(div-and-mod x y)";
    let at_call = || {
        let mut vm = Vm::default();
        vm.eval("(define x 17) (define y 5)").unwrap();
        vm.start(SOURCE).unwrap();
        for _ in 0..64 {
            if vm.debug_event().operation == "CALL div-and-mod" {
                return vm;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        panic!("div-and-mod dispatch was not reached");
    };
    let mut control = at_call();
    let (_, operand) = dispatch(&mut fixture(), 0, false);
    ACTIVE.set(Some(Injection {
        watch_size: 2 * operand.first_size,
        ..Injection::default()
    }));
    let result = control.run_slice(1);
    let profile = ACTIVE.replace(None).unwrap();
    assert!(matches!(result.unwrap(), RunState::Yielded));
    assert!(profile.last_match > 0);
    match control.run_slice(100_000).unwrap() {
        RunState::Complete(result) => assert_eq!(result.values, ["3", "2"]),
        other => panic!("unexpected result: {other:?}"),
    }
    for persistent in [false, true] {
        let mut vm = at_call();
        let (result, profile) = dispatch(&mut vm, profile.last_match, persistent);
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        if persistent {
            assert!(profile.denied > 1 && error.message.is_empty());
        } else {
            assert_eq!(profile.denied, 1);
            assert_eq!(error.message, "Return values allocation failed");
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval(SOURCE).unwrap().values, ["3", "2"]);
    }
}

#[test]
fn host_argument_storage_failure_skips_callback_and_allows_retry() {
    use parrot_scheme_rust::Datum;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    const N: usize = 256;
    const SOURCE: &str = "(set! retained (apply host-arguments arguments))";
    let start = || {
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = calls.clone();
        let mut vm = Vm::default();
        vm.register("host-arguments", move |args| {
            observed.fetch_add(1, Ordering::Relaxed);
            let ordered = args.len() == N
                && args
                    .iter()
                    .enumerate()
                    .all(|(i, v)| matches!(v, Datum::Boolean(b) if *b == (i % 2 == 1)));
            Ok(Datum::Boolean(ordered))
        })
        .unwrap();
        vm.eval("(define retained 'old) (define arguments (let loop ((n 256) (xs '())) (if (= n 0) xs (loop (- n 1) (cons (even? n) xs)))))").unwrap();
        vm.start(SOURCE).unwrap();
        (vm, calls)
    };
    let (mut vm, calls) = start();
    let mut callback_dispatch = None;
    for step in 0..1024 {
        ACTIVE.set(Some(Injection {
            watch_size: N * size_of::<Datum>(),
            ..Injection::default()
        }));
        let result = vm.run_slice(1);
        let profile = ACTIVE.replace(None).unwrap();
        assert!(matches!(result, Ok(RunState::Yielded)));
        if calls.load(Ordering::Relaxed) == 1 {
            assert!(profile.last_match > 0);
            callback_dispatch = Some((step, profile.last_match));
            break;
        }
    }
    let (step, request) = callback_dispatch.expect("host callback did not run");
    for persistent in [false, true] {
        let (mut vm, calls) = start();
        for _ in 0..step {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        let (result, state) = dispatch(&mut vm, request, persistent);
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        if persistent {
            assert!(state.denied > 1 && error.message.is_empty());
        } else {
            assert_eq!(state.denied, 1);
            assert_eq!(error.message, "Host argument storage allocation failed");
        }
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
        vm.eval(SOURCE).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(vm.eval("retained").unwrap().values, ["#t"]);
    }
}

#[test]
fn host_error_allocation_failures_keep_the_category_and_release_the_payload_once() {
    use parrot_scheme_rust::Error;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug)]
    struct Cause(Arc<AtomicUsize>);
    impl std::fmt::Display for Cause {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("driver")
        }
    }
    impl std::error::Error for Cause {}
    impl Drop for Cause {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let count = Arc::new(AtomicUsize::new(0));
    let make = |at, persistent| {
        let driver = Cause(count.clone());
        ACTIVE.set(Some(Injection {
            at,
            persistent,
            ..Default::default()
        }));
        let error = Error::host(driver);
        let observed = ACTIVE.replace(None).unwrap();
        (error, observed)
    };
    let (error, baseline) = make(0, false);
    assert_eq!(error.message, "Native operation failed");
    assert!(error.cause.as_ref().unwrap().is::<Cause>());
    drop(error);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(baseline.requests > 0);
    for n in 1..=baseline.requests {
        for persistent in [false, true] {
            count.store(0, Ordering::SeqCst);
            let (error, observed) = make(n, persistent);
            assert!(observed.denied > 0);
            assert_eq!(error.kind, ErrorKind::Host);
            assert!(error.cause.is_none());
            drop(error);
            assert_eq!(count.load(Ordering::SeqCst), 1);
        }
    }
}

#[test]
fn native_diagnostic_name_allocation_keeps_host_errors_private_and_vm_reusable() {
    use parrot_scheme_rust::{Error, NativeFunction, NativeLibrary};
    let library_name = "host diagnostics";
    let function_name = "signal";
    for oversized in [false, true] {
        let prefix = if oversized {
            "Invalid native result count: "
        } else {
            "Native operation failed: "
        };
        let public = format!("{prefix}{library_name}/{function_name}");
        for (reject, persistent) in [(false, false), (true, false), (true, true)] {
            let length = public.len();
            let function = NativeFunction::new(0, 0, move |context, _| {
                let outcome = if oversized {
                    Ok(vec![context.integer(4)?; 4097])
                } else {
                    Err(Error::new(ErrorKind::Host, "private driver text"))
                };
                ACTIVE.set(Some(Injection {
                    watch_size: length,
                    reject_watched_size: reject,
                    persistent,
                    ..Injection::default()
                }));
                outcome
            })
            .unwrap();
            let library = NativeLibrary::new(
                library_name,
                vec![1],
                [(function_name.into(), function)].into(),
            )
            .unwrap();
            let mut vm = Vm::default();
            vm.add_native_library(library).unwrap();
            let result = vm.eval("(import (rnrs) (host diagnostics)) (signal)");
            let memory = ACTIVE.replace(None).expect("native callback must run");
            let error = result.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Host);
            assert!(memory.first_match > 0);
            if reject {
                assert_eq!(memory.first_denied_size, length);
                assert!(error.message.is_empty());
            } else {
                assert_eq!(error.message, public);
            }
            vm.collect_garbage();
            assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
        }
    }
}

#[test]
fn native_registration_errors_preserve_categories_when_diagnostic_storage_is_denied() {
    use parrot_scheme_rust::{NativeFunction, NativeLibrary};
    for (case, expected, text) in [
        (
            "arity",
            ErrorKind::Range,
            "Native arity must be between 0 and 4096",
        ),
        (
            "name",
            ErrorKind::Range,
            "Invalid or reserved native library name",
        ),
        (
            "version",
            ErrorKind::Range,
            "Native versions require 1 to 16 nonnegative 63-bit components",
        ),
        (
            "empty",
            ErrorKind::Range,
            "Native library requires 1 to 256 functions",
        ),
        (
            "export",
            ErrorKind::Range,
            "Invalid native export identifier",
        ),
        ("duplicate", ErrorKind::Range, "Duplicate native library"),
        (
            "running",
            ErrorKind::State,
            "Cannot register native library while running",
        ),
    ] {
        let mut diagnostic_index = 0;
        for mode in ["baseline", "single", "persistent"] {
            let new_fn = || NativeFunction::new(0, 0, |cx, _| Ok(vec![cx.integer(42)?])).unwrap();
            let name = if case == "name" { "rnrs" } else { "host new" };
            let version = if case == "version" { vec![] } else { vec![1] };
            let export = if case == "export" {
                "bad name"
            } else {
                "answer"
            };
            let entries = if case == "empty" {
                Default::default()
            } else {
                [(export.into(), new_fn())].into()
            };
            let existing =
                NativeLibrary::new("host base", vec![1], [("answer".into(), new_fn())].into())
                    .unwrap();
            let mut vm = Vm::default();
            vm.add_native_library(existing.clone()).unwrap();
            if case == "running" {
                vm.start("42").unwrap();
            }
            ACTIVE.set(Some(Injection {
                at: diagnostic_index,
                watch_size: text.len(),
                persistent: mode == "persistent",
                ..Injection::default()
            }));
            let result = match case {
                "arity" => NativeFunction::new(2, 1, |_, _| Ok(vec![])).map(drop),
                "duplicate" | "running" => vm.add_native_library(existing),
                _ => NativeLibrary::new(name, version, entries).map(drop),
            };
            let memory = ACTIVE.replace(None).unwrap();
            let error = result.unwrap_err();
            assert_eq!(error.kind, expected, "{case}");
            if mode == "baseline" {
                assert_eq!(memory.last_match, memory.requests, "{case}");
                assert!(memory.last_match > 0);
                diagnostic_index = memory.last_match;
                assert_eq!(error.message, text);
            } else {
                assert_eq!(memory.first_denied_size, text.len());
                assert!(error.message.is_empty());
            }
            if case == "running" {
                loop {
                    if let RunState::Complete(result) = vm.run_slice(64).unwrap() {
                        assert_eq!(result.values, ["42"]);
                        break;
                    }
                }
            }
            vm.collect_garbage();
            assert_eq!(
                vm.eval("(import (host base)) (answer)").unwrap().values,
                ["42"]
            );
        }
    }
}

#[cfg(feature = "std")]
#[test]
fn engine_admission_errors_survive_denied_diagnostic_storage() {
    use parrot_scheme_rust::{Cancellation, Engine, Error};
    use std::time::Duration;

    fn check<T>(
        mode: Option<bool>,
        expected: ErrorKind,
        message: &str,
        operation: impl FnOnce() -> Result<T, Error>,
    ) {
        ACTIVE.set(Some(Injection {
            at: usize::from(mode.is_some()),
            persistent: mode.unwrap_or(false),
            ..Injection::default()
        }));
        let result = operation();
        let trace = ACTIVE.replace(None).unwrap();
        let error = result.err().expect("expected an admission error");
        assert_eq!(trace.requests, 1);
        assert_eq!(trace.denied, usize::from(mode.is_some()));
        assert_eq!(error.kind, expected);
        assert_eq!(error.message, if mode.is_some() { "" } else { message });
    }

    for mode in [None, Some(false), Some(true)] {
        let mut closed = Engine::default();
        closed.close().unwrap();
        let token = Cancellation::default();
        let closed_message = "Engine is closed";
        check(mode, ErrorKind::State, closed_message, || {
            closed.start("42")
        });
        check(mode, ErrorKind::State, closed_message, || {
            closed.start_named("x", "42")
        });
        check(mode, ErrorKind::State, closed_message, || {
            closed.start_with("42", 1, token, Vec::new())
        });
        check(mode, ErrorKind::State, closed_message, || {
            closed.evaluate("42")
        });
        check(mode, ErrorKind::State, closed_message, || {
            closed.evaluate_named("x", "42")
        });
        check(mode, ErrorKind::State, closed_message, || {
            closed.interaction()
        });
        check(mode, ErrorKind::State, closed_message, || {
            closed.await_work(Duration::ZERO)
        });

        let mut engine = Engine::default();
        let mut fibers = Vec::new();
        for _ in 0..4 {
            fibers.push(engine.start("42").unwrap());
        }
        check(
            mode,
            ErrorKind::State,
            "Engine live Fiber limit exceeded",
            || engine.start("42"),
        );
        check(mode, ErrorKind::Range, "Slice must be positive", || {
            fibers[0].run_slice(0)
        });
        check(
            mode,
            ErrorKind::Range,
            "Wait duration exceeds monotonic clock range",
            || engine.await_work(Duration::MAX),
        );
        let interaction = engine.interaction().unwrap();
        check(mode, ErrorKind::Range, "Slice must be positive", || {
            interaction.pump(0)
        });
        interaction.close().unwrap();
        check(mode, ErrorKind::State, "Interaction is closed", || {
            interaction.state()
        });
        while !fibers[0].is_terminal() {
            fibers[0].run_slice(32).unwrap();
        }
        assert_eq!(fibers[0].result().unwrap().values, ["42"]);
        assert_eq!(engine.evaluate("(* 6 7)").unwrap().values, ["42"]);
        engine.close().unwrap();
    }
}

#[test]
fn command_line_string_allocation_failure_preserves_arguments_and_bindings() {
    let ready = || {
        let mut vm = Vm::default();
        vm.set_command_line(vec!["λ🦜".repeat(97), "last".into()])
            .unwrap();
        vm.eval("(define retained 'old)").unwrap();
        vm.start("(set! retained (command-line))").unwrap();
        vm
    };
    let size = 194 * size_of::<char>();
    for persistent in [false, true] {
        let mut vm = ready();
        loop {
            ACTIVE.set(Some(Injection {
                watch_size: size,
                reject_watched_size: true,
                persistent,
                ..Injection::default()
            }));
            let result = vm.run_slice(1);
            let trace = ACTIVE.replace(None).unwrap();
            if trace.denied > 0 {
                assert_eq!(trace.first_denied_size, size);
                assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
                break;
            }
            assert!(matches!(result.unwrap(), RunState::Yielded));
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
        assert_eq!(
            vm.eval("(string-length (car (command-line)))")
                .unwrap()
                .values,
            ["194"]
        );
    }
}

#[cfg(feature = "std")]
#[test]
fn executor_reports_rejected_arguments_and_can_retry_submission_storage() {
    use parrot_scheme_rust::{EngineConfig, Result, SchemeExecutor};
    use std::time::Duration;

    fn inject<T>(
        index: usize,
        persistent: bool,
        operation: impl FnOnce() -> Result<T>,
    ) -> parrot_scheme_rust::Error {
        ACTIVE.set(Some(Injection {
            at: index,
            persistent,
            ..Injection::default()
        }));
        let result = operation();
        let trace = ACTIVE.replace(None).unwrap();
        assert!(trace.denied >= 1);
        result.err().expect("expected a rejected operation")
    }

    let executor = SchemeExecutor::new(EngineConfig::default(), 1, 1, 32).unwrap();
    for persistent in [false, true] {
        let bad = inject(1, persistent, || {
            executor.submit_with("42", 0, Vec::new(), None)
        });
        assert_eq!(bad.kind, ErrorKind::Range);
        assert!(bad.message.is_empty());
        let bad = inject(1, persistent, || {
            executor.submit_with("42", 32, Vec::new(), None)
        });
        assert_eq!(bad.kind, ErrorKind::Range);
        let bad = inject(1, persistent, || executor.await_termination(Duration::MAX));
        assert_eq!(bad.kind, ErrorKind::Range);

        // The default argument vector, its filename and the source are three distinct reservations.
        for index in 1..=3 {
            let bad = inject(index, persistent, || executor.submit("(* 6 7)"));
            assert_eq!(bad.kind, ErrorKind::Resource);
            assert_eq!(bad.message.is_empty(), persistent);
        }
        let task = executor.submit("(* 6 7)").unwrap();
        assert_eq!(task.wait(Duration::from_secs(10)).unwrap().values, ["42"]);
        assert_eq!(
            inject(1, persistent, || task.request_pause()).kind,
            ErrorKind::State
        );
    }
    executor.close();
    for persistent in [false, true] {
        assert_eq!(
            inject(1, persistent, || executor.submit("42")).kind,
            ErrorKind::State
        );
    }
    assert!(executor.await_termination(Duration::from_secs(10)).unwrap());
}

#[test]
fn interaction_import_copy_preserves_the_session_after_key_allocation_failure() {
    let alias = "a".repeat(3079);
    let setup = format!("(import (rename (only (rnrs) +) (+ {alias}))) (define retained 37)");
    let call_alias = format!("({alias} 20 22)");
    for submission in [
        "(import (only (rnrs) +)) (+ 19 23)",
        "(import (rename (only (rnrs) +) (+ other-add))) (other-add 19 23)",
        "(import (rename (only (rnrs) -) (- +))) 0",
    ] {
        for persistent in [false, true] {
            let mut vm = Vm::default();
            vm.enable_interaction().unwrap();
            vm.eval(&setup).unwrap();
            ACTIVE.set(Some(Injection {
                watch_size: alias.len(),
                reject_watched_size: true,
                persistent,
                ..Injection::default()
            }));
            let result = vm.eval(submission);
            let trace = ACTIVE.replace(None).unwrap();
            assert_eq!(trace.first_denied_size, alias.len());
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert_eq!(vm.eval("retained").unwrap().values, ["37"]);
            assert_eq!(vm.eval(&call_alias).unwrap().values, ["42"]);
            if submission.contains("other-add") {
                assert!(vm.eval("(other-add 1 2)").is_err());
            }
            if submission.contains("(- +)") {
                assert_eq!(vm.eval(submission).unwrap_err().kind, ErrorKind::Library);
            } else {
                assert_eq!(vm.eval(submission).unwrap().values, ["42"]);
            }
        }
    }
}

#[test]
fn retaining_a_large_import_phase_does_not_copy_its_integer_on_submission() {
    let hex = "0".repeat(13_488);
    let source = format!(
        "(import (for (rename (only (rnrs base) +) (+ retained-add)) (meta #x1{hex}) (meta -3) run))"
    );
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval(&source).unwrap();
    // One leading bit followed by 53,952 zero bits occupies this many native words.
    let word_bytes = core::mem::size_of::<usize>();
    let magnitude_bytes = 53_953usize.div_ceil(8 * word_bytes) * word_bytes;
    let merge =
        "(import (for (rename (only (rnrs base) +) (+ retained-add)) expand)) (retained-add 20 22)";
    for persistent in [false, true] {
        ACTIVE.set(Some(Injection {
            watch_size: magnitude_bytes,
            reject_watched_size: true,
            persistent,
            ..Injection::default()
        }));
        let result = vm.eval(merge);
        let trace = ACTIVE.replace(None).unwrap();
        assert_eq!(trace.first_denied_size, magnitude_bytes);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(vm.eval("(retained-add 31 11)").unwrap().values, ["42"]);
    }
    assert_eq!(vm.eval(merge).unwrap().values, ["42"]);
    for submission in [
        "(import (only (rnrs) +)) (retained-add 20 22)",
        "(import (rename (only (rnrs) +) (+ add))) (add 19 23)",
    ] {
        ACTIVE.set(Some(Injection {
            watch_size: magnitude_bytes,
            reject_watched_size: true,
            persistent: true,
            ..Injection::default()
        }));
        let result = vm.eval(submission);
        let trace = ACTIVE.replace(None).unwrap();
        assert_eq!(trace.first_match, 0);
        assert_eq!(result.unwrap().values, ["42"]);
        assert_eq!(vm.eval("(retained-add 31 11)").unwrap().values, ["42"]);
    }
}

#[test]
fn signal_handle_first_export_clone_and_request_never_allocate() {
    use parrot_scheme_rust::Cancellation;
    use std::sync::{Arc, atomic::AtomicBool};

    for mode in 0..3 {
        let token = match mode {
            0 => Cancellation::try_new().unwrap(),
            1 => Cancellation::default(),
            _ => Cancellation::try_with_shared_flag(Arc::new(AtomicBool::new(false))).unwrap(),
        };
        ACTIVE.set(Some(Injection {
            at: 1,
            persistent: true,
            ..Injection::default()
        }));
        let signal = token.signal_handle();
        let cloned = signal.clone();
        cloned.request();
        let observed = token.is_cancelled();
        drop(signal);
        drop(cloned);
        let trace = ACTIVE.replace(None).unwrap();
        assert_eq!(trace.requests, 0);
        assert!(observed);
    }
}

#[test]
fn static_source_names_and_positions_survive_continuous_allocation_denial() {
    use parrot_scheme_rust::{SourceName, SourceSpan};
    let expected = SourceSpan::synthetic("<input-port>", 17, 19, 3, 5);
    let dynamic = SourceName::from("<input-port>");
    ACTIVE.set(Some(Injection {
        at: 1,
        persistent: true,
        ..Default::default()
    }));
    let name = SourceName::from_static("<input-port>");
    let copy = name.clone();
    let span = SourceSpan::synthetic_static("<input-port>", 17, 19, 3, 5);
    let clone = span.clone();
    let matches = span == expected && clone == expected && copy == dynamic;
    drop(name);
    drop(copy);
    drop(span);
    drop(clone);
    let trace = ACTIVE.replace(None).unwrap();
    assert!(matches);
    assert_eq!(trace.requests, 0);
    assert_eq!(trace.denied, 0);
}
