#![cfg(feature = "std")]

use parrot_scheme_rust::host_contract::{
    Declaration, Effect, HostFunctionSpec, Kind, Schema, ThreadPolicy,
};
use parrot_scheme_rust::host_registry::{
    Binding, HostAuthority, HostIdentity, HostRegistry, RegisteredOutcome, ScopedEnrollment,
};
use parrot_scheme_rust::{
    Clock, Datum, Engine, EngineConfig, ErrorKind, ExecutionIdentity, Fiber, FiberState,
    NativeFunction, NativeLibrary,
};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const IMPORT: &str = "(import (rnrs) (probe scoped)) ";
const WAIT: Duration = Duration::from_secs(10);
#[derive(Default)]
struct Manual(AtomicU64);
impl Clock for Manual {
    fn now(&self) -> u64 {
        self.0.load(SeqCst)
    }
}
fn grant(
    engine: &Engine,
    task: &str,
    units: u64,
    clock: Arc<Manual>,
) -> parrot_scheme_rust::SharedHandle<HostAuthority> {
    let id = HostIdentity::new(engine, task.into(), "attempt".into(), 1).unwrap();
    HostAuthority::new(
        id,
        task.into(),
        ["device.read".into()].into(),
        units,
        WAIT,
        clock,
    )
    .unwrap()
}
fn spec() -> HostFunctionSpec {
    HostFunctionSpec::new(Declaration {
        capability: "device.read".into(),
        effect: Effect::DeviceRead,
        thread: ThreadPolicy::OwnerNonMain,
        minimum_arguments: 0,
        arguments: vec![],
        results: vec![Schema::new(Kind::String, 64).unwrap()],
        cost_units: 1,
        maximum_wait: WAIT,
    })
    .unwrap()
}
fn library(name: &str, export: &str, function: NativeFunction) -> NativeLibrary {
    NativeLibrary::new(name, vec![1], [(export.into(), function)].into()).unwrap()
}
#[derive(Default)]
struct Log {
    calls: AtomicUsize,
    fibers: Mutex<Vec<ExecutionIdentity>>,
}
fn observed(registry: &HostRegistry, log: Arc<Log>) -> NativeLibrary {
    let f = registry
        .synchronous(spec(), move |call, ctx, _| {
            assert_eq!(&*call.trace, call.identity.task());
            log.calls.fetch_add(1, SeqCst);
            log.fibers.lock().unwrap().push(call.execution.clone());
            Ok(vec![
                ctx.import(&Datum::String(call.identity.task().into()))?,
            ])
        })
        .unwrap();
    library("probe scoped", "read-command", f)
}
fn engine(native_libraries: Vec<NativeLibrary>) -> Engine {
    Engine::new(EngineConfig {
        native_libraries,
        ..EngineConfig::default()
    })
}
fn finish(f: &Fiber) -> parrot_scheme_rust::Result<Vec<String>> {
    for _ in 0..10000 {
        match f.run_slice(256)? {
            FiberState::Ready => (),
            FiberState::Succeeded => return Ok(f.result()?.values),
            other => panic!("unexpected Fiber state: {other:?}"),
        }
    }
    panic!("Fiber did not terminate")
}
type Selection = Arc<Mutex<Option<Arc<Binding>>>>;
fn enroll(registry: &HostRegistry, fiber: &Fiber, selected: &Selection) -> ScopedEnrollment {
    let slot = selected.clone();
    registry
        .enroll_scoped(fiber, move |_| Ok(slot.lock().unwrap().clone()))
        .unwrap()
}
#[test]
fn one_fiber_switches_commands_without_sharing_identity_or_budget() {
    let registry = HostRegistry::new(|| false);
    let log = Arc::new(Log::default());
    let selected = Selection::default();
    let choice = selected.clone();
    let commands: Arc<Mutex<Vec<Arc<Binding>>>> = Arc::default();
    let choices = commands.clone();
    let control = NativeFunction::new(1, 1, move |cx, args| {
        let index: usize = cx.write(&args[0])?.parse().unwrap();
        *choice.lock().unwrap() = Some(choices.lock().unwrap()[index].clone());
        Ok(vec![cx.integer(0)?])
    })
    .unwrap();
    let mut e = engine(vec![
        observed(&registry, log.clone()),
        library("probe select", "select-command!", control),
    ]);
    let f=e.start("(import (rnrs) (probe scoped) (probe select)) (define a #f) (define b #f) (select-command! 0) (set! a (read-command)) (select-command! 1) (set! b (read-command)) (select-command! 0) (list a b (guard (e (else 'exhausted)) (read-command)))").unwrap();
    let scope = enroll(&registry, &f, &selected);
    let first = grant(&e, "first", 1, Arc::default());
    let second = grant(&e, "second", 2, Arc::default());
    for g in [&first, &second] {
        commands
            .lock()
            .unwrap()
            .push(Arc::new(scope.bind(g.clone()).unwrap()));
    }
    assert_eq!(finish(&f).unwrap(), ["(\"first\" \"second\" exhausted)"]);
    let id = f.execution_identity().unwrap();
    assert_eq!(*log.fibers.lock().unwrap(), [id.clone(), id]);
    assert_eq!(first.remaining_units(), 0);
    assert_eq!(second.remaining_units(), 1);
}
#[test]
fn null_foreign_and_closed_selections_never_reach_the_body() {
    for mode in 0..3 {
        let registry = HostRegistry::new(|| false);
        let log = Arc::new(Log::default());
        let mut e = engine(vec![observed(&registry, log.clone())]);
        let f = e.start(&format!("{IMPORT}(read-command)")).unwrap();
        let other = e.start("42").unwrap();
        let selected = Selection::default();
        let scope = enroll(&registry, &f, &selected);
        if mode == 1 {
            *selected.lock().unwrap() = Some(Arc::new(
                registry
                    .bind(&other, grant(&e, "foreign", 1, Arc::default()))
                    .unwrap(),
            ));
        }
        if mode == 2 {
            let b = scope.bind(grant(&e, "closed", 1, Arc::default())).unwrap();
            b.close();
            *selected.lock().unwrap() = Some(Arc::new(b));
        }
        assert_eq!(finish(&f).unwrap_err().kind, ErrorKind::HostPermission);
        assert_eq!(log.calls.load(SeqCst), 0);
    }
}
#[test]
fn enrollment_cannot_be_replaced_forged_or_created_off_owner() {
    let r = HostRegistry::new(|| false);
    let mut e = Engine::default();
    let foreign = Engine::default();
    let f = e.start("42").unwrap();
    let s = r.enroll_scoped(&f, |_| Ok(None)).unwrap();
    let auth = grant(&e, "task", 1, Arc::default());
    assert_eq!(
        r.bind(&f, auth.clone()).err().unwrap().kind,
        ErrorKind::State
    );
    assert_eq!(
        r.enroll_scoped(&f, |_| Ok(None)).err().unwrap().kind,
        ErrorKind::State
    );
    assert_eq!(
        s.bind(grant(&foreign, "task", 1, Arc::default()))
            .err()
            .unwrap()
            .kind,
        ErrorKind::Range
    );
    std::thread::scope(|t| {
        t.spawn(|| assert_eq!(s.bind(auth.clone()).err().unwrap().kind, ErrorKind::State))
            .join()
            .unwrap()
    });
    assert_eq!(finish(&f).unwrap(), ["42"]);
    assert_eq!(s.bind(auth).err().unwrap().kind, ErrorKind::State);
    s.close();
    assert_eq!(
        r.enroll_scoped(&f, |_| Ok(None)).err().unwrap().kind,
        ErrorKind::State
    );
}
#[test]
fn pending_completion_remains_with_its_original_command() {
    let r = HostRegistry::new(|| false);
    let owner = std::thread::current().id();
    let retired = Arc::new(AtomicUsize::new(0));
    let rcount = retired.clone();
    let (tx, rx) = mpsc::channel();
    let fun = r
        .asynchronous(spec(), move |call, _| {
            assert_eq!(call.invocation.identity.task(), "first");
            let count = rcount.clone();
            let pending = call.pending(
                WAIT,
                || Ok(()),
                move || {
                    assert_eq!(owner, std::thread::current().id());
                    count.fetch_add(1, SeqCst);
                    Ok(())
                },
            )?;
            tx.send(pending.clone()).unwrap();
            Ok(RegisteredOutcome::Pending(pending))
        })
        .unwrap();
    let mut e = engine(vec![library("probe scoped", "read-command", fun)]);
    let f = e.start(&format!("{IMPORT}(read-command)")).unwrap();
    let selected = Selection::default();
    let s = enroll(&r, &f, &selected);
    let first = Arc::new(s.bind(grant(&e, "first", 1, Arc::default())).unwrap());
    let sibling = grant(&e, "second", 2, Arc::default());
    let second = Arc::new(s.bind(sibling.clone()).unwrap());
    *selected.lock().unwrap() = Some(first.clone());
    while f.run_slice(256).unwrap() == FiberState::Ready {}
    let pending = rx.recv_timeout(WAIT).unwrap();
    assert_eq!(f.state(), FiberState::Waiting);
    *selected.lock().unwrap() = Some(second);
    first.close();
    assert_eq!(retired.load(SeqCst), 0);
    assert!(!pending.succeed(vec![Datum::String("late".into())]).unwrap());
    assert_eq!(finish(&f).unwrap_err().kind, ErrorKind::HostPermission);
    assert_eq!(retired.load(SeqCst), 1);
    assert_eq!(sibling.remaining_units(), 2);
}
#[test]
fn expired_or_revoked_command_preserves_sibling_budget() {
    for expired in [false, true] {
        let r = HostRegistry::new(|| false);
        let log = Arc::new(Log::default());
        let mut e = engine(vec![observed(&r, log.clone())]);
        let f = e.start(&format!("{IMPORT}(read-command)")).unwrap();
        let selected = Selection::default();
        let scope = enroll(&r, &f, &selected);
        let clock = Arc::new(Manual::default());
        let first = grant(&e, "first", 3, clock.clone());
        let second = grant(&e, "second", 2, Arc::default());
        let _sibling = scope.bind(second.clone()).unwrap();
        *selected.lock().unwrap() = Some(Arc::new(scope.bind(first.clone()).unwrap()));
        let expected = if expired {
            clock.0.store(WAIT.as_nanos() as u64, SeqCst);
            ErrorKind::HostTimeout
        } else {
            first.revoke();
            ErrorKind::HostPermission
        };
        assert_eq!(finish(&f).unwrap_err().kind, expected);
        assert_eq!(log.calls.load(SeqCst), 0);
        assert_eq!(first.remaining_units(), 3);
        assert_eq!(second.remaining_units(), 2);
    }
}
#[test]
fn ordinary_and_command_bindings_share_live_capacity() {
    let r = HostRegistry::new(|| false);
    let mut e = Engine::default();
    let f = e.start("42").unwrap();
    let scope = r.enroll_scoped(&f, |_| Ok(None)).unwrap();
    let g = grant(&e, "task", 1, Arc::default());
    let children: Vec<_> = (0..128).map(|_| scope.bind(g.clone()).unwrap()).collect();
    assert_eq!(scope.bind(g.clone()).err().unwrap().kind, ErrorKind::State);
    let other = e.start("42").unwrap();
    assert_eq!(
        r.bind(&other, g.clone()).err().unwrap().kind,
        ErrorKind::State
    );
    children[0].close();
    r.bind(&other, g.clone()).unwrap().close();
    let replacement = scope.bind(g.clone()).unwrap();
    assert!(scope.owns(&replacement));
    scope.close();
    assert_eq!(scope.bind(g).err().unwrap().kind, ErrorKind::State);
}
#[test]
fn closing_children_does_not_reset_lifetime_capacity() {
    let r = HostRegistry::new(|| false);
    let mut e = Engine::default();
    let f = e.start("42").unwrap();
    let scope = r.enroll_scoped(&f, |_| Ok(None)).unwrap();
    let g = grant(&e, "task", 1, Arc::default());
    for _ in 0..4096 {
        scope.bind(g.clone()).unwrap().close();
    }
    assert_eq!(scope.bind(g).err().unwrap().kind, ErrorKind::State);
}
