#![cfg(feature = "std")]

use parrot_scheme_rust::host_contract::{Declaration, Effect, HostFunctionSpec, ThreadPolicy};
use parrot_scheme_rust::host_registry::{
    HostAuthority, HostIdentity, HostRegistry, HostSuspension, RegisteredOutcome,
};
use parrot_scheme_rust::{
    Clock, Engine, EngineConfig, ErrorKind, Fiber, FiberState, NativeFunction, NativeLibrary,
};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);
#[derive(Default)]
struct Manual(AtomicU64);
impl Clock for Manual {
    fn now(&self) -> u64 {
        self.0.load(SeqCst)
    }
}
fn spec() -> HostFunctionSpec {
    HostFunctionSpec::new(Declaration {
        capability: "test.call".into(),
        effect: Effect::Pure,
        thread: ThreadPolicy::Owner,
        minimum_arguments: 0,
        arguments: vec![],
        results: vec![],
        cost_units: 1,
        maximum_wait: WAIT,
    })
    .unwrap()
}
fn setup(
    function: NativeFunction,
    clock: Arc<Manual>,
    guard: impl Fn() -> bool + Send + Sync + 'static,
) -> (
    Engine,
    Fiber,
    parrot_scheme_rust::SharedHandle<HostAuthority>,
) {
    let library = NativeLibrary::new(
        "test session",
        vec![1],
        [("host-call".into(), function)].into(),
    )
    .unwrap();
    let mut engine = Engine::new(EngineConfig {
        native_libraries: vec![library],
        clock: Some(Arc::new(Manual::default())),
        ..Default::default()
    });
    let identity = HostIdentity::new(&engine, "task".into(), "attempt".into(), 1).unwrap();
    let authority = HostAuthority::with_admission_guard(
        identity,
        "trace".into(),
        ["test.call".into()].into(),
        3,
        WAIT,
        clock,
        guard,
    )
    .unwrap();
    let fiber = engine
        .start("(import (rnrs) (test session)) (host-call)")
        .unwrap();
    (engine, fiber, authority)
}
#[test]
fn guard_rejects_final_effect_without_timer_or_clock_advance() {
    let registry = HostRegistry::with_manual_deadlines(|| false);
    let live = Arc::new(AtomicBool::new(true));
    let effects = Arc::new(AtomicUsize::new(0));
    let callback_live = live.clone();
    let body_effects = effects.clone();
    let fun = registry
        .synchronous(spec(), move |call, _, _| {
            call.check_admission()?;
            callback_live.store(false, SeqCst);
            call.check_admission()?;
            body_effects.fetch_add(1, SeqCst);
            Ok(vec![])
        })
        .unwrap();
    let clock = Arc::new(Manual::default());
    let (_engine, fiber, grant) = setup(fun, clock.clone(), move || live.load(SeqCst));
    let _binding = registry.bind(&fiber, grant.clone()).unwrap();
    assert_eq!(
        fiber.run_slice(256).unwrap_err().kind,
        ErrorKind::HostPermission
    );
    assert_eq!(clock.now(), 0);
    assert!(!grant.is_revoked());
    assert_eq!(grant.remaining_units(), 2);
    assert_eq!(effects.load(SeqCst), 0);
}
struct Pending {
    _engine: Engine,
    fiber: Fiber,
    registry: HostRegistry,
    _binding: parrot_scheme_rust::host_registry::Binding,
    authority: parrot_scheme_rust::SharedHandle<HostAuthority>,
    clock: Arc<Manual>,
    live: Arc<AtomicBool>,
    handle: HostSuspension,
    cancels: Arc<AtomicUsize>,
    closes: Arc<AtomicUsize>,
}
fn waiting() -> Pending {
    let registry = HostRegistry::with_manual_deadlines(|| false);
    let clock = Arc::new(Manual::default());
    let live = Arc::new(AtomicBool::new(true));
    let guard = live.clone();
    let cancels = Arc::new(AtomicUsize::new(0));
    let closes = Arc::new(AtomicUsize::new(0));
    let (c, d) = (cancels.clone(), closes.clone());
    let (tx, rx) = mpsc::channel();
    let fun = registry
        .asynchronous(spec(), move |call, _| {
            let (c, d) = (c.clone(), d.clone());
            let handle = call.pending(
                WAIT,
                move || {
                    c.fetch_add(1, SeqCst);
                    Ok(())
                },
                move || {
                    d.fetch_add(1, SeqCst);
                    Ok(())
                },
            )?;
            tx.send(handle.clone()).unwrap();
            Ok(RegisteredOutcome::Pending(handle))
        })
        .unwrap();
    let (engine, fiber, authority) = setup(fun, clock.clone(), move || guard.load(SeqCst));
    let binding = registry.bind(&fiber, authority.clone()).unwrap();
    while fiber.run_slice(256).unwrap() == FiberState::Ready {}
    let handle = rx.recv_timeout(WAIT).unwrap();
    Pending {
        _engine: engine,
        fiber,
        registry,
        _binding: binding,
        authority,
        clock,
        live,
        handle,
        cancels,
        closes,
    }
}
#[test]
fn timer_revokes_sealed_session_while_clock_is_frozen() {
    let p = waiting();
    assert_eq!(p.fiber.state(), FiberState::Waiting);
    p.live.store(false, SeqCst);
    assert!(p.registry.poll_deadlines().is_none());
    assert!(p.authority.is_revoked());
    let error = p.fiber.run_slice(256).unwrap_err();
    assert_eq!(error.kind, ErrorKind::HostPermission);
    assert_eq!(p.clock.now(), 0);
    assert!(!p.handle.succeed(vec![]).unwrap());
    assert!(p.handle.is_retired());
    assert_eq!(p.cancels.load(SeqCst), 1);
    assert_eq!(p.closes.load(SeqCst), 1);
}
#[test]
fn sealed_publication_chooses_permission_even_at_the_deadline() {
    let p = waiting();
    p.live.store(false, SeqCst);
    p.clock.0.store(WAIT.as_nanos() as u64, SeqCst);
    assert!(p.handle.succeed(vec![]).unwrap());
    assert!(!p.authority.is_revoked());
    assert!(p.registry.poll_deadlines().is_none());
    assert!(p.authority.is_revoked());
    assert_eq!(
        p.fiber.run_slice(256).unwrap_err().kind,
        ErrorKind::HostPermission
    );
    assert_eq!(p.cancels.load(SeqCst), 1);
    assert_eq!(p.closes.load(SeqCst), 1);
}
#[test]
fn a_sealed_session_cannot_reserve_a_pending_resource() {
    let registry = HostRegistry::with_manual_deadlines(|| false);
    let live = Arc::new(AtomicBool::new(true));
    let seal = live.clone();
    let fun = registry
        .asynchronous(spec(), move |call, _| {
            seal.store(false, SeqCst);
            Ok(RegisteredOutcome::Pending(call.pending(
                WAIT,
                || panic!("not enrolled"),
                || panic!("not enrolled"),
            )?))
        })
        .unwrap();
    let (_engine, fiber, authority) = setup(fun, Arc::default(), move || live.load(SeqCst));
    let _binding = registry.bind(&fiber, authority.clone()).unwrap();
    assert_eq!(
        fiber.run_slice(256).unwrap_err().kind,
        ErrorKind::HostPermission
    );
    assert!(!authority.is_revoked());
    assert_eq!(authority.remaining_units(), 2);
}
#[test]
fn guard_can_revoke_reentrantly_before_any_charge() {
    let registry = HostRegistry::with_manual_deadlines(|| false);
    let active = Arc::new(OnceLock::<parrot_scheme_rust::WeakHandle<HostAuthority>>::new());
    let observed = active.clone();
    let fun = registry
        .synchronous(spec(), |_, _, _| panic!("revoked body"))
        .unwrap();
    let (_engine, fiber, authority) = setup(fun, Arc::default(), move || {
        observed.get().unwrap().upgrade().unwrap().revoke();
        true
    });
    assert!(
        active
            .set(parrot_scheme_rust::SharedHandle::downgrade(&authority))
            .is_ok()
    );
    let _binding = registry.bind(&fiber, authority.clone()).unwrap();
    assert_eq!(
        fiber.run_slice(256).unwrap_err().kind,
        ErrorKind::HostPermission
    );
    assert!(authority.is_revoked());
    assert_eq!(authority.remaining_units(), 3);
}
