use parrot_scheme_rust::host_bindings::{BindingFactory, HostBindings};
use parrot_scheme_rust::host_contract::{
    Declaration, Effect, HostFunctionSpec, Kind, Schema, ThreadPolicy,
};
use parrot_scheme_rust::host_execution::HostExecution;
use parrot_scheme_rust::host_registry::{
    Binding, HostAuthority, HostIdentity, HostRegistry, HostSuspension, RegisteredOutcome,
};
use parrot_scheme_rust::{
    AwaitError, Clock, Datum, Engine, EngineConfig, Error, ErrorKind, Fiber, FiberState,
    NativeLibrary, Number, Result, SchemeExecutor,
};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);
const SOURCE: &str = "(import (rnrs) (parrot task)) (read-value)";
struct Manual;
impl Clock for Manual {
    fn now(&self) -> u64 {
        0
    }
}
fn authority(f: &Fiber) -> Result<parrot_scheme_rust::SharedHandle<HostAuthority>> {
    let id =
        HostIdentity::for_execution(&f.execution_identity()?, "test".into(), "attempt".into(), 1)?;
    HostAuthority::new(
        id,
        "trace".into(),
        ["device.read".into()].into(),
        10,
        WAIT,
        Arc::new(Manual),
    )
}
fn spec() -> HostFunctionSpec {
    HostFunctionSpec::new(Declaration {
        capability: "device.read".into(),
        effect: Effect::DeviceRead,
        thread: ThreadPolicy::OwnerNonMain,
        minimum_arguments: 0,
        arguments: vec![],
        results: vec![Schema::new(Kind::ExactInteger, 64).unwrap()],
        cost_units: 1,
        maximum_wait: WAIT,
    })
    .unwrap()
}
fn config(libraries: Vec<NativeLibrary>) -> EngineConfig {
    EngineConfig {
        native_libraries: libraries,
        ..EngineConfig::default()
    }
}
fn pending_library(r: &HostRegistry, tx: mpsc::Sender<HostSuspension>) -> NativeLibrary {
    let func = r
        .asynchronous(spec(), move |call, _| {
            let p = call.pending(WAIT, || Ok(()), || Ok(()))?;
            tx.send(p.clone()).unwrap();
            Ok(RegisteredOutcome::Pending(p))
        })
        .unwrap();
    NativeLibrary::new("parrot task", vec![1], [("read-value".into(), func)].into()).unwrap()
}
fn constant_library(r: &HostRegistry, name: &str, n: i64) -> NativeLibrary {
    let f = r
        .synchronous(spec(), move |_, cx, _| Ok(vec![cx.integer(n)?]))
        .unwrap();
    NativeLibrary::new(name, vec![1], [("read-value".into(), f)].into()).unwrap()
}
struct Factory<F>(F);
impl<F> BindingFactory for Factory<F>
where
    F: Fn(&Fiber) -> Result<Arc<Binding>> + Send + Sync,
{
    fn open(&self, f: &Fiber) -> Result<Arc<Binding>> {
        (self.0)(f)
    }
}
fn factory(
    f: impl Fn(&Fiber) -> Result<Arc<Binding>> + Send + Sync + 'static,
) -> Arc<dyn BindingFactory> {
    Arc::new(Factory(f))
}
fn enroll(r: &Arc<HostRegistry>) -> Arc<dyn BindingFactory> {
    let r = r.clone();
    factory(move |f| r.bind(f, authority(f)?).map(Arc::new))
}
fn submit(
    e: &SchemeExecutor,
    source: &str,
    factories: Vec<Arc<dyn BindingFactory>>,
) -> Result<HostExecution> {
    let plan = HostBindings::new(factories)?;
    HostExecution::submit_managed(
        e,
        source,
        1_000_000,
        vec!["scope.ss".into()],
        move |f, c| Ok(plan.open(f, c)?.try_into_managed()?),
    )
}
fn failure(e: &HostExecution) -> Error {
    match e.wait(WAIT) {
        Err(AwaitError::Failure(error)) => error,
        other => panic!("{other:?}"),
    }
}
fn stop(e: &SchemeExecutor) {
    e.close();
    assert!(e.await_termination(WAIT).unwrap());
}
fn integer(n: i64) -> Vec<Datum> {
    vec![Datum::Number(Number::integer(n))]
}

#[test]
fn cancellation_preserves_siblings_shared_authority_and_pending_call() {
    let r = Arc::new(HostRegistry::new(|| false));
    let (tx, rx) = mpsc::channel();
    let e = SchemeExecutor::new(config(vec![pending_library(&r, tx)]), 16, 4, 4096).unwrap();
    let (send, receive) = mpsc::channel();
    let first = r.clone();
    let a = submit(
        &e,
        SOURCE,
        vec![factory(move |f| {
            let shared = authority(f)?;
            let binding = first.bind(f, shared.clone())?;
            send.send(shared).unwrap();
            Ok(Arc::new(binding))
        })],
    )
    .unwrap();
    let ap = rx.recv_timeout(WAIT).unwrap();
    let shared = receive.recv_timeout(WAIT).unwrap();
    let sibling = shared.clone();
    let second = r.clone();
    let b = submit(
        &e,
        SOURCE,
        vec![factory(move |f| {
            second.bind(f, sibling.clone()).map(Arc::new)
        })],
    )
    .unwrap();
    let bp = rx.recv_timeout(WAIT).unwrap();
    a.close().unwrap();
    assert!(matches!(
        failure(&a).kind,
        ErrorKind::Cancelled | ErrorKind::HostPermission
    ));
    assert!(!shared.is_revoked());
    assert!(!b.is_finished());
    assert!(!ap.succeed(integer(0)).unwrap());
    assert!(bp.succeed(integer(42)).unwrap());
    assert_eq!(b.wait(WAIT).unwrap().values, ["42"]);
    stop(&e);
}
#[test]
fn another_fibers_binding_cannot_be_adopted_or_revoked() {
    let r = Arc::new(HostRegistry::new(|| false));
    let (tx, rx) = mpsc::channel();
    let e = SchemeExecutor::new(config(vec![pending_library(&r, tx)]), 16, 4, 4096).unwrap();
    let (capture, captured) = mpsc::channel();
    let original = submit(
        &e,
        SOURCE,
        vec![factory(move |f| {
            let binding = Arc::new(r.bind(f, authority(f)?)?);
            capture.send(binding.clone()).unwrap();
            Ok(binding)
        })],
    )
    .unwrap();
    let pending = rx.recv_timeout(WAIT).unwrap();
    let binding = captured.recv_timeout(WAIT).unwrap();
    let wrong = submit(&e, "42", vec![factory(move |_| Ok(binding.clone()))]).unwrap();
    assert_eq!(failure(&wrong).kind, ErrorKind::Range);
    assert!(!original.is_finished());
    assert!(pending.succeed(integer(42)).unwrap());
    assert_eq!(original.wait(WAIT).unwrap().values, ["42"]);
    stop(&e);
}
#[test]
fn foreign_engine_binding_remains_usable_by_its_legitimate_owner() {
    let r = Arc::new(HostRegistry::new(|| false));
    let cfg = config(vec![constant_library(&r, "parrot task", 42)]);
    let mut foreign = Engine::new(cfg.clone());
    let f = foreign.start(SOURCE).unwrap();
    let binding = Arc::new(r.bind(&f, authority(&f).unwrap()).unwrap());
    let keep = binding.clone();
    let e = SchemeExecutor::new(cfg, 16, 4, 4096).unwrap();
    let wrong = submit(&e, "42", vec![factory(move |_| Ok(keep.clone()))]).unwrap();
    assert_eq!(failure(&wrong).kind, ErrorKind::Range);
    while f.run_slice(128).unwrap() == FiberState::Ready {}
    assert_eq!(f.result().unwrap().values, ["42"]);
    stop(&e);
}
#[test]
fn queued_cancellation_does_not_compile_or_enroll() {
    let r = Arc::new(HostRegistry::new(|| false));
    let (tx, rx) = mpsc::channel();
    let e = SchemeExecutor::new(config(vec![pending_library(&r, tx)]), 2, 1, 128).unwrap();
    let first = submit(&e, SOURCE, vec![enroll(&r)]).unwrap();
    let pending = rx.recv_timeout(WAIT).unwrap();
    let opens = Arc::new(AtomicUsize::new(0));
    let observed = opens.clone();
    let queued = submit(
        &e,
        "(",
        vec![factory(move |_| {
            observed.fetch_add(1, SeqCst);
            panic!("unexpected enrollment")
        })],
    )
    .unwrap();
    assert!(queued.cancel().unwrap());
    assert!(matches!(queued.wait(WAIT), Err(AwaitError::Cancelled)));
    assert_eq!(opens.load(SeqCst), 0);
    assert!(queued.is_finished());
    pending.succeed(integer(42)).unwrap();
    assert_eq!(first.wait(WAIT).unwrap().values, ["42"]);
    stop(&e);
}
#[test]
fn reentrant_cancel_prevents_user_code_from_running() {
    let r = Arc::new(HostRegistry::new(|| false));
    let effects = Arc::new(AtomicUsize::new(0));
    let seen = effects.clone();
    let fun = r
        .synchronous(spec(), move |_, cx, _| {
            seen.fetch_add(1, SeqCst);
            Ok(vec![cx.integer(1)?])
        })
        .unwrap();
    let lib =
        NativeLibrary::new("parrot task", vec![1], [("read-value".into(), fun)].into()).unwrap();
    let e = SchemeExecutor::new(config(vec![lib]), 16, 4, 4096).unwrap();
    let (tx, rx) = mpsc::channel::<HostExecution>();
    let handle = HostExecution::submit_managed(
        &e,
        SOURCE,
        1_000_000,
        vec!["reentrant.ss".into()],
        move |f, _| {
            let recursive = rx.recv_timeout(WAIT).unwrap();
            recursive.cancel()?;
            let b = r.bind(f, authority(f)?)?;
            Ok(parrot_scheme_rust::host_execution::ManagedScope::new(
                || Ok(()),
                move |_| {
                    b.close();
                    Ok(())
                },
            ))
        },
    )
    .unwrap();
    tx.send(handle.clone()).unwrap();
    assert_eq!(failure(&handle).kind, ErrorKind::State);
    assert_eq!(effects.load(SeqCst), 0);
    stop(&e);
}
#[test]
fn failed_compile_and_setup_release_capacity() {
    let r = Arc::new(HostRegistry::new(|| false));
    let e = SchemeExecutor::new(
        config(vec![constant_library(&r, "parrot task", 42)]),
        1,
        1,
        128,
    )
    .unwrap();
    let opens = Arc::new(AtomicUsize::new(0));
    let observed = opens.clone();
    let invalid = submit(
        &e,
        "(",
        vec![factory(move |_| {
            observed.fetch_add(1, SeqCst);
            panic!("unexpected enrollment")
        })],
    )
    .unwrap();
    assert_eq!(failure(&invalid).kind, ErrorKind::Reader);
    assert_eq!(opens.load(SeqCst), 0);
    let denied = Error::host(std::io::Error::other("setup denied"));
    let cause = denied.cause.clone().unwrap();
    for _ in 0..8 {
        let error = denied.clone();
        let denied = submit(&e, "42", vec![factory(move |_| Err(error.clone()))]).unwrap();
        assert!(parrot_scheme_rust::ErrorCause::ptr_eq(
            failure(&denied).cause.as_ref().unwrap(),
            &cause
        ));
    }
    assert_eq!(e.submit("42").unwrap().wait(WAIT).unwrap().values, ["42"]);
    stop(&e);
    assert_eq!(
        submit(&e, "42", vec![enroll(&r)]).err().unwrap().kind,
        ErrorKind::State
    );
}
#[test]
fn binding_factory_bounds_and_snapshot_are_observable() {
    let a = Arc::new(HostRegistry::new(|| false));
    let b = Arc::new(HostRegistry::new(|| false));
    let e = SchemeExecutor::new(
        config(vec![
            constant_library(&a, "parrot task", 1),
            constant_library(&b, "parrot other", 2),
        ]),
        16,
        4,
        4096,
    )
    .unwrap();
    assert_eq!(
        submit(&e, "42", vec![]).err().unwrap().kind,
        ErrorKind::Range
    );
    assert_eq!(
        submit(&e, "42", vec![enroll(&a); 65]).err().unwrap().kind,
        ErrorKind::Range
    );
    let (entered, owner) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    let shared: Arc<Mutex<Option<parrot_scheme_rust::SharedHandle<HostAuthority>>>> = Arc::default();
    let copy = shared.clone();
    let mut factories = vec![
        factory(move |f| {
            entered.send(()).unwrap();
            wait.lock().unwrap().recv_timeout(WAIT).unwrap();
            let auth = authority(f)?;
            *copy.lock().unwrap() = Some(auth.clone());
            a.bind(f, auth).map(Arc::new)
        }),
        factory(move |f| {
            b.bind(f, shared.lock().unwrap().clone().unwrap())
                .map(Arc::new)
        }),
    ];
    let execution = submit(
        &e,
        "(import (rnrs) (parrot other)) (read-value)",
        factories.clone(),
    )
    .unwrap();
    owner.recv_timeout(WAIT).unwrap();
    factories[1] = factory(|_| panic!("mutated caller factory"));
    release.send(()).unwrap();
    assert_eq!(execution.wait(WAIT).unwrap().values, ["2"]);
    stop(&e);
}
