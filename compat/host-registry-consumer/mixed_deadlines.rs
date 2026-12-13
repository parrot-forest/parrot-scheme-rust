use parrot_scheme_rust::host_contract::{
    Declaration, Effect, HostFunctionSpec, Kind, Schema, ThreadPolicy,
};
use parrot_scheme_rust::host_registry::{
    HostAuthority, HostIdentity, HostRegistry, RegisteredOutcome,
};
use parrot_scheme_rust::{
    Clock, Datum, Engine, EngineConfig, ErrorKind, FiberState, NativeLibrary,
};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(5);
const LIFE: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Manual(AtomicU64);
impl Clock for Manual {
    fn now(&self) -> u64 {
        self.0.load(SeqCst)
    }
}
fn authority(engine: &Engine, clock: Arc<Manual>, lifetime: Duration) -> parrot_scheme_rust::SharedHandle<HostAuthority> {
    let id = HostIdentity::new(engine, "task".into(), "attempt".into(), 1).unwrap();
    HostAuthority::new(
        id,
        "trace".into(),
        ["device.read".into()].into(),
        1,
        lifetime,
        clock,
    )
    .unwrap()
}

#[test]
fn wrapped_clock_expires_idle_binding_and_releases_its_ticket() {
    let registry = HostRegistry::with_manual_deadlines(|| false);
    let mut engine = Engine::new(EngineConfig::default());
    let clock = Arc::new(Manual(AtomicU64::new(u64::MAX - 5)));
    let grant = authority(&engine, clock.clone(), Duration::from_nanos(10));
    let fiber = engine.start("42").unwrap();
    let _binding = registry.bind(&fiber, grant.clone()).unwrap();
    assert!(registry.poll_deadlines().is_some());
    clock.0.fetch_add(10, SeqCst);
    let next = registry.poll_deadlines();
    assert!(grant.is_revoked());
    assert!(next.is_none());
}

#[test]
fn closing_one_registry_preserves_the_sibling_timer() {
    let first = HostRegistry::with_manual_deadlines(|| false);
    let sibling = HostRegistry::with_manual_deadlines(|| false);
    let mut engine = Engine::new(EngineConfig::default());
    let clock = Arc::new(Manual::default());
    let grant = authority(&engine, clock.clone(), LIFE);
    let one = engine.start("42").unwrap();
    let two = engine.start("42").unwrap();
    let _one = first.bind(&one, grant.clone()).unwrap();
    let _two = sibling.bind(&two, grant.clone()).unwrap();
    first.close();
    assert!(!grant.is_revoked());
    assert!(first.await_deadline_termination(WAIT));
    assert!(first.poll_deadlines().is_none());
    assert!(sibling.poll_deadlines().is_some());
    clock.0.store(LIFE.as_nanos() as u64, SeqCst);
    assert!(sibling.poll_deadlines().is_none());
    assert!(grant.is_revoked());
}

#[test]
fn expiry_of_an_unrelated_authority_leaves_the_owner_live() {
    let registry = HostRegistry::with_manual_deadlines(|| false);
    let mut engine = Engine::new(EngineConfig::default());
    let clock = Arc::new(Manual::default());
    let other = authority(&engine, clock.clone(), LIFE);
    let owner = authority(&engine, Arc::default(), LIFE);
    let a = engine.start("42").unwrap();
    let b = engine.start("42").unwrap();
    let _a = registry.bind(&a, other.clone()).unwrap();
    let _b = registry.bind(&b, owner.clone()).unwrap();
    clock.0.store(LIFE.as_nanos() as u64, SeqCst);
    assert!(registry.poll_deadlines().is_some());
    assert!(other.is_revoked());
    assert!(!owner.is_revoked());
}

#[test]
fn production_worker_expires_an_idle_authority() {
    let registry = HostRegistry::new(|| false);
    let mut engine = Engine::new(EngineConfig::default());
    let clock = Arc::new(Manual(AtomicU64::new(u64::MAX - 5)));
    let grant = authority(&engine, clock.clone(), Duration::from_nanos(10));
    let fiber = engine.start("42").unwrap();
    let _binding = registry.bind(&fiber, grant.clone()).unwrap();
    clock.0.fetch_add(10, SeqCst);
    let limit = Instant::now() + WAIT;
    while !grant.is_revoked() && Instant::now() < limit {
        thread::sleep(Duration::from_millis(1));
    }
    assert!(grant.is_revoked());
}

#[test]
fn timer_publishes_timeout_owner_reenters_and_retires_once() {
    let registry = Arc::new(HostRegistry::with_manual_deadlines(|| false));
    let clock = Arc::new(Manual::default());
    let owner = thread::current().id();
    let cancels = Arc::new(AtomicUsize::new(0));
    let closes = Arc::new(AtomicUsize::new(0));
    let active = Arc::new(OnceLock::<parrot_scheme_rust::SharedHandle<HostAuthority>>::new());
    let (send, receive) = mpsc::channel();
    let spec = HostFunctionSpec::new(Declaration {
        capability: "device.read".into(),
        effect: Effect::DeviceRead,
        thread: ThreadPolicy::OwnerNonMain,
        minimum_arguments: 0,
        arguments: vec![],
        results: vec![Schema::new(Kind::Boolean, 0).unwrap()],
        cost_units: 1,
        maximum_wait: WAIT,
    })
    .unwrap();
    let (cancel, close) = (cancels.clone(), closes.clone());
    let weak = Arc::downgrade(&registry);
    let observed = active.clone();
    let fun = registry
        .asynchronous(spec, move |call, _| {
            let (cancel, close) = (cancel.clone(), close.clone());
            let (on_cancel, on_close) = (weak.clone(), weak.clone());
            let (a, b) = (observed.clone(), observed.clone());
            let handle = call.pending(
                WAIT,
                move || {
                    assert_eq!(thread::current().id(), owner);
                    assert!(on_cancel.upgrade().unwrap().poll_deadlines().is_none());
                    assert_eq!(a.get().unwrap().remaining_units(), 0);
                    cancel.fetch_add(1, SeqCst);
                    Ok(())
                },
                move || {
                    assert_eq!(owner, thread::current().id());
                    assert!(on_close.upgrade().unwrap().poll_deadlines().is_none());
                    assert_eq!(b.get().unwrap().remaining_units(), 0);
                    close.fetch_add(1, SeqCst);
                    Ok(())
                },
            )?;
            send.send(handle.clone()).unwrap();
            Ok(RegisteredOutcome::Pending(handle))
        })
        .unwrap();
    let library =
        NativeLibrary::new("test timer", vec![1], [("wait-value".into(), fun)].into()).unwrap();
    let mut engine = Engine::new(EngineConfig {
        native_libraries: vec![library],
        clock: Some(Arc::new(Manual::default())),
        ..Default::default()
    });
    let grant = authority(&engine, clock.clone(), LIFE);
    assert!(active.set(grant.clone()).is_ok());
    let fiber = engine
        .start("(import (rnrs) (test timer)) (wait-value)")
        .unwrap();
    let _binding = registry.bind(&fiber, grant).unwrap();
    while fiber.run_slice(256).unwrap() == FiberState::Ready {}
    assert_eq!(fiber.state(), FiberState::Waiting);
    let pending = receive.recv_timeout(WAIT).unwrap();
    clock.0.store(LIFE.as_nanos() as u64, SeqCst);
    let timer = registry.clone();
    let (done, retired) = mpsc::channel();
    let worker = thread::spawn(move || {
        assert!(timer.poll_deadlines().is_none());
        done.send(()).unwrap();
    });
    retired.recv_timeout(WAIT).unwrap();
    assert_eq!(cancels.load(SeqCst), 0);
    assert_eq!(closes.load(SeqCst), 0);
    assert!(!pending.succeed(vec![Datum::Boolean(true)]).unwrap());
    let error = fiber.run_slice(256).unwrap_err();
    assert_eq!(error.kind, ErrorKind::HostTimeout);
    assert_eq!(cancels.load(SeqCst), 1);
    assert_eq!(closes.load(SeqCst), 1);
    assert!(pending.is_retired());
    worker.join().unwrap();
}
