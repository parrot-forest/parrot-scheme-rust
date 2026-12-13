#![cfg(feature = "std")]
use parrot_scheme_rust::host_registry::{HostAuthority, HostIdentity, HostRegistry};
use parrot_scheme_rust::{Clock, Engine, EngineConfig, ErrorKind, SchemeExecutor, SharedHandle};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

#[derive(Clone, Copy)]
struct Trace {
    at: usize,
    persistent: bool,
    count: usize,
    denied: usize,
    freed: usize,
    sizes: [usize; 32],
}
thread_local! {static ACTIVE:Cell<Option<Trace>>=const{Cell::new(None)};}
fn refuse(size: usize) -> bool {
    ACTIVE.with(|cell| {
        let Some(mut x) = cell.get() else {
            return false;
        };
        if x.count < x.sizes.len() {
            x.sizes[x.count] = size;
        }
        x.count += 1;
        let reject = x.at != 0 && (x.count == x.at || (x.persistent && x.denied > 0));
        x.denied += usize::from(reject);
        cell.set(Some(x));
        reject
    })
}
struct Allocator;
#[global_allocator]
static ALLOC: Allocator = Allocator;
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if refuse(l.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(l) }
        }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if refuse(n) {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(p, l, n) }
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        ACTIVE.with(|cell| {
            if let Some(mut x) = cell.get() {
                x.freed += 1;
                cell.set(Some(x));
            }
        });
        unsafe { System.dealloc(p, l) }
    }
}
fn start(at: usize, persistent: bool) {
    ACTIVE.set(Some(Trace {
        at,
        persistent,
        count: 0,
        denied: 0,
        freed: 0,
        sizes: [0; 32],
    }));
}
fn stop() -> Trace {
    ACTIVE.replace(None).unwrap()
}
fn selected(at: usize) -> bool {
    std::env::var("SCHEME_SHARED_AT").map_or(true, |v| v.parse::<usize>().unwrap() == at)
}
struct Zero;
impl Clock for Zero {
    fn now(&self) -> u64 {
        0
    }
}
struct DropCount(Arc<AtomicUsize>);
impl Drop for DropCount {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
const WAIT: Duration = Duration::from_secs(5);

#[test]
fn identity_publication_recovers_each_allocation() {
    let engine = Engine::default();
    let task = "task".to_owned();
    let attempt = "attempt".to_owned();
    start(0, false);
    let observed = HostIdentity::new(&engine, task, attempt, 7);
    let baseline = stop();
    drop(observed.unwrap());
    eprintln!(
        "identity allocations: {:?}",
        &baseline.sizes[..baseline.count]
    );
    for at in 1..=baseline.count {
        if !selected(at) {
            continue;
        }
        for persistent in [false, true] {
            let task = "task".to_owned();
            let attempt = "attempt".to_owned();
            start(at, persistent);
            let result = HostIdentity::new(&engine, task, attempt, 7);
            let trace = stop();
            assert!(trace.denied > 0);
            assert_eq!(
                result.err().expect("identity refusal").kind,
                ErrorKind::Resource
            );
            let value = HostIdentity::new(&engine, "task".into(), "attempt".into(), 7).unwrap();
            assert_eq!(value.task(), "task");
            assert_eq!(value.attempt(), "attempt");
            assert_eq!(value.epoch(), 7);
        }
    }
}

#[test]
fn authority_publication_recovers_each_allocation_and_drops_guard() {
    let engine = Engine::default();
    let identity = HostIdentity::new(&engine, "task".into(), "attempt".into(), 1).unwrap();
    let dropped = Arc::new(AtomicUsize::new(0));
    let mut baseline_count = 0;
    for phase in 0..=1 {
        let range = if phase == 0 {
            0..=0
        } else {
            1..=baseline_count
        };
        for at in range {
            if at != 0 && !selected(at) {
                continue;
            }
            for persistent in [false, true] {
                if at == 0 && persistent {
                    continue;
                }
                let id = identity.clone();
                let text = "trace-identity-with-distinct-width".to_owned();
                let clock = Arc::new(Zero);
                let guard = DropCount(dropped.clone());
                let before = dropped.load(Ordering::SeqCst);
                start(at, persistent);
                let result = HostAuthority::with_admission_guard(
                    id,
                    text,
                    BTreeSet::new(),
                    10,
                    WAIT,
                    clock,
                    move || {
                        let _ = &guard;
                        true
                    },
                );
                let trace = stop();
                if at == 0 {
                    baseline_count = trace.count;
                    eprintln!("authority allocations: {:?}", &trace.sizes[..trace.count]);
                    drop(result.unwrap());
                } else {
                    assert!(trace.denied > 0);
                    assert_eq!(
                        result.err().expect("authority refusal").kind,
                        ErrorKind::Resource
                    );
                }
                assert_eq!(dropped.load(Ordering::SeqCst), before + 1);
                let retry = HostAuthority::new(
                    identity.clone(),
                    "retry".into(),
                    BTreeSet::new(),
                    10,
                    WAIT,
                    Arc::new(Zero),
                )
                .unwrap();
                assert_eq!(retry.remaining_units(), 10);
                assert!(!retry.is_revoked());
                retry.revoke();
                assert!(retry.is_revoked());
            }
        }
    }
}

#[test]
fn fiber_enrollment_recovers_each_allocation_and_retries_same_fiber() {
    let mut baseline_count = 0;
    for phase in 0..=1 {
        let range = if phase == 0 {
            0..=0
        } else {
            1..=baseline_count
        };
        for at in range {
            if at != 0 && !selected(at) {
                continue;
            }
            for persistent in [false, true] {
                if at == 0 && persistent {
                    continue;
                }
                let mut engine = Engine::default();
                let fiber = engine.start("42").unwrap();
                let registry = HostRegistry::with_manual_deadlines(|| false);
                let id = HostIdentity::for_execution(
                    &fiber.execution_identity().unwrap(),
                    "task".into(),
                    "attempt".into(),
                    1,
                )
                .unwrap();
                let authority = HostAuthority::new(
                    id,
                    "trace".into(),
                    BTreeSet::new(),
                    10,
                    WAIT,
                    Arc::new(Zero),
                )
                .unwrap();
                let input = authority.clone();
                start(at, persistent);
                let result = registry.bind(&fiber, input);
                let trace = stop();
                if at == 0 {
                    baseline_count = trace.count;
                    eprintln!("enrollment allocations: {:?}", &trace.sizes[..trace.count]);
                    result.unwrap().close();
                } else {
                    assert!(trace.denied > 0);
                    assert_eq!(
                        result.err().expect("enrollment refusal").kind,
                        ErrorKind::Resource
                    );
                    registry.bind(&fiber, authority).unwrap().close();
                }
                registry.close();
                engine.close().unwrap();
            }
        }
    }
}

#[test]
fn executor_control_publication_recovers_before_spawning_owner() {
    // The first allocation is the wake state; the next two publish the control.
    // Platform thread creation after this boundary has its own allocator policy.
    for at in 1..=3 {
        if !selected(at) {
            continue;
        }
        for persistent in [false, true] {
            let config = EngineConfig::try_default().unwrap();
            start(at, persistent);
            let result = SchemeExecutor::new(config, 4, 1, 128);
            let trace = stop();
            assert!(trace.denied > 0);
            let error = result.err().expect("executor control refusal");
            assert_eq!(error.kind, ErrorKind::Resource);
            if !persistent {
                assert_eq!(
                    error.message,
                    if at == 1 {
                        "Wake signal allocation failed"
                    } else {
                        "Executor control allocation failed"
                    }
                );
            }
            let retry =
                SchemeExecutor::new(EngineConfig::try_default().unwrap(), 4, 1, 128).unwrap();
            assert_eq!(
                retry.submit("42").unwrap().wait(WAIT).unwrap().values,
                ["42"]
            );
            retry.close();
            assert!(retry.await_termination(WAIT).unwrap());
        }
    }
}

#[test]
fn shared_handle_both_allocations_release_payload_on_refusal() {
    for at in 1..=2 {
        for persistent in [false, true] {
            let drops = Arc::new(AtomicUsize::new(0));
            let payload = DropCount(drops.clone());
            start(at, persistent);
            let result = SharedHandle::try_new(payload);
            let trace = stop();
            assert!(trace.denied > 0);
            assert_eq!(
                result.err().expect("refused shared storage").kind,
                ErrorKind::Resource
            );
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            assert_eq!(trace.freed, at - 1);
            let retry = SharedHandle::try_new(DropCount(drops.clone())).unwrap();
            drop(retry);
            assert_eq!(drops.load(Ordering::SeqCst), 2);
        }
    }
}

#[test]
fn shared_handle_operations_do_not_allocate_and_weak_releases_control() {
    let drops = Arc::new(AtomicUsize::new(0));
    let owner = SharedHandle::try_new(DropCount(drops.clone())).unwrap();
    start(1, true);
    let cloned = owner.clone();
    let weak = SharedHandle::downgrade(&cloned);
    let second = weak.clone();
    let upgraded = weak.upgrade();
    let count = SharedHandle::strong_count(&owner);
    let same = SharedHandle::ptr_eq(&owner, &cloned) && weak.ptr_eq(&second);
    drop(owner);
    drop(cloned);
    drop(upgraded);
    let retired = weak.upgrade().is_none();
    let alive = weak.strong_count();
    let middle = ACTIVE.get().unwrap();
    drop(weak);
    drop(second);
    let trace = stop();
    assert!(same && retired);
    assert_eq!(alive, 0);
    assert_eq!(count, 3);
    assert_eq!(middle.freed, 1);
    assert_eq!(trace.freed, 2);
    assert_eq!(trace.count, 0);
    assert_eq!(trace.denied, 0);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}
