#![cfg(feature = "std")]

use parrot_scheme_rust::host_bindings::{BindingFactory, HostBindings};
use parrot_scheme_rust::host_registry::{Binding, HostAuthority, HostIdentity, HostRegistry};
use parrot_scheme_rust::{Clock, Engine, Error, ErrorKind, Fiber, Result};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

struct Manual;
impl Clock for Manual {
    fn now(&self) -> u64 {
        0
    }
}
type History = Arc<Mutex<Vec<&'static str>>>;
struct Factory {
    registry: HostRegistry,
    grant: parrot_scheme_rust::SharedHandle<HostAuthority>,
    name: &'static str,
    retired: History,
    owner: thread::ThreadId,
    fail: Option<Error>,
}
impl BindingFactory for Factory {
    fn open(&self, fiber: &Fiber) -> Result<Arc<Binding>> {
        self.registry.bind(fiber, self.grant.clone()).map(Arc::new)
    }
    fn retire(&self, _: &Binding) -> Result<()> {
        assert_eq!(self.owner, thread::current().id());
        self.retired.lock().unwrap().push(self.name);
        self.fail.clone().map_or(Ok(()), Err)
    }
}
fn factory(
    engine: &Engine,
    name: &'static str,
    retired: &History,
    fail: Option<Error>,
) -> Arc<dyn BindingFactory> {
    let id = HostIdentity::new(engine, "task".into(), "attempt".into(), 1).unwrap();
    let grant = HostAuthority::new(
        id,
        "trace".into(),
        BTreeSet::new(),
        10,
        Duration::from_secs(5),
        Arc::new(Manual),
    )
    .unwrap();
    Arc::new(Factory {
        registry: HostRegistry::new(|| false),
        grant,
        name,
        retired: retired.clone(),
        owner: thread::current().id(),
        fail,
    })
}
struct Reject;
impl BindingFactory for Reject {
    fn open(&self, _: &Fiber) -> Result<Arc<Binding>> {
        Err(Error::new(ErrorKind::Range, "setup"))
    }
}
struct Known(Arc<Binding>);
impl BindingFactory for Known {
    fn open(&self, _: &Fiber) -> Result<Arc<Binding>> {
        Ok(self.0.clone())
    }
}

struct Access(Arc<HostRegistry>, History);
impl BindingFactory for Access {
    fn open(&self, fiber: &Fiber) -> Result<Arc<Binding>> {
        let id = HostIdentity::for_execution(
            &fiber.execution_identity()?,
            "task".into(),
            "attempt".into(),
            1,
        )?;
        let authority = HostAuthority::new(
            id,
            "trace".into(),
            BTreeSet::from(["device.read".into()]),
            10,
            Duration::from_secs(5),
            Arc::new(Manual),
        )?;
        self.0.bind(fiber, authority).map(Arc::new)
    }
    fn retire(&self, _: &Binding) -> Result<()> {
        self.1.lock().unwrap().push("retire");
        Ok(())
    }
}

#[test]
fn executor_enrollment_and_explicit_revocation_control_real_host_calls() {
    use parrot_scheme_rust::host_contract::{Declaration, Effect, HostFunctionSpec, ThreadPolicy};
    use parrot_scheme_rust::host_execution::HostExecution;
    use parrot_scheme_rust::{EngineConfig, FiberState, NativeLibrary, SchemeExecutor};
    let registry = Arc::new(HostRegistry::new(|| false));
    let history = History::default();
    let called = history.clone();
    let spec = HostFunctionSpec::new(Declaration {
        capability: "device.read".into(),
        effect: Effect::DeviceRead,
        thread: ThreadPolicy::OwnerNonMain,
        minimum_arguments: 0,
        arguments: vec![],
        results: vec![],
        cost_units: 1,
        maximum_wait: Duration::ZERO,
    })
    .unwrap();
    let read = registry
        .synchronous(spec, move |_, _, _| {
            called.lock().unwrap().push("call");
            Ok(vec![])
        })
        .unwrap();
    let lib = NativeLibrary::new(
        "test managed",
        vec![1],
        std::collections::BTreeMap::from([("read!".into(), read)]),
    )
    .unwrap();
    let config = EngineConfig {
        native_libraries: vec![lib],
        ..EngineConfig::default()
    };
    let plan =
        Arc::new(HostBindings::new(vec![Arc::new(Access(registry, history.clone()))]).unwrap());
    let mut engine = Engine::new(config.clone());
    let source = "(import (rnrs) (test managed)) (read!) 42";
    let fiber = engine.start(source).unwrap();
    let scope = plan.open(&fiber, || false).unwrap();
    thread::scope(|s| s.spawn(|| scope.revoke()).join().unwrap()).unwrap();
    loop {
        match fiber.run_slice(31) {
            Ok(FiberState::Ready) => continue,
            Err(error) => {
                assert_eq!(error.kind, ErrorKind::HostPermission);
                break;
            }
            state => panic!("unexpected fiber state {state:?}"),
        }
    }
    assert!(history.lock().unwrap().is_empty());
    scope.close().unwrap();
    let executor = SchemeExecutor::new(config, 4, 1, 31).unwrap();
    let execution = HostExecution::submit_managed(
        &executor,
        source,
        1_000_000,
        vec!["managed.ss".into()],
        move |fiber, cancelled| {
            plan.open(fiber, cancelled)
                .and_then(|scope| scope.try_into_managed())
        },
    )
    .unwrap();
    assert_eq!(
        execution.wait(Duration::from_secs(5)).unwrap().values,
        ["42"]
    );
    assert_eq!(*history.lock().unwrap(), ["retire", "call", "retire"]);
    executor.close();
    assert!(executor.await_termination(Duration::from_secs(5)).unwrap());
}
#[test]
fn control_revocation_does_not_retire_and_foreign_close_is_rejected() {
    let mut engine = Engine::default();
    let history = History::default();
    let plan = HostBindings::new(vec![factory(&engine, "one", &history, None)]).unwrap();
    let fiber = engine.start("42").unwrap();
    let scope = Arc::new(plan.open(&fiber, || false).unwrap());
    let foreign = scope.clone();
    let (done, finished) = std::sync::mpsc::channel();
    let worker = thread::spawn(move || {
        foreign.revoke().unwrap();
        foreign.revoke().unwrap();
        assert_eq!(foreign.close().unwrap_err().kind, ErrorKind::State);
        done.send(()).unwrap();
    });
    finished.recv_timeout(Duration::from_secs(5)).unwrap();
    worker.join().unwrap();
    assert!(history.lock().unwrap().is_empty());
    fiber.close().unwrap();
    scope.close().unwrap();
    scope.close().unwrap();
    assert_eq!(*history.lock().unwrap(), ["one"]);
}
#[test]
fn partial_setup_retires_accepted_resources_in_reverse_order() {
    let mut engine = Engine::default();
    let history = History::default();
    let plan = HostBindings::new(vec![
        factory(&engine, "a", &history, None),
        factory(&engine, "b", &history, None),
        Arc::new(Reject),
    ])
    .unwrap();
    let fiber = engine.start("42").unwrap();
    let failure = plan.open(&fiber, || false).err().unwrap();
    assert_eq!(failure.kind, ErrorKind::Range);
    assert_eq!(failure.message, "setup");
    assert_eq!(*history.lock().unwrap(), ["b", "a"]);
}
#[test]
fn fatal_retirement_preserves_identity_and_runs_other_owners() {
    let mut engine = Engine::default();
    let history = History::default();
    let mut fatal = Error::host(std::io::Error::other("retirement"));
    fatal.kind = ErrorKind::Fatal;
    let cause = fatal.cause.clone().unwrap();
    let plan = HostBindings::new(vec![
        factory(&engine, "a", &history, None),
        factory(&engine, "b", &history, Some(fatal)),
    ])
    .unwrap();
    let fiber = engine.start("42").unwrap();
    let scope = plan.open(&fiber, || false).unwrap();
    fiber.close().unwrap();
    let failure = scope.close().unwrap_err();
    assert_eq!(failure.kind, ErrorKind::Fatal);
    assert!(parrot_scheme_rust::ErrorCause::ptr_eq(
        &cause,
        failure.cause.as_ref().unwrap()
    ));
    assert_eq!(*history.lock().unwrap(), ["b", "a"]);
    scope.close().unwrap();
    assert_eq!(history.lock().unwrap().len(), 2);
}
#[test]
fn cancellation_after_last_open_rolls_back_and_fatal_cleanup_keeps_setup_error() {
    let mut engine = Engine::default();
    let history = History::default();
    let plan = HostBindings::new(vec![factory(
        &engine,
        "last",
        &history,
        Some(Error::new(ErrorKind::Fatal, "fatal cleanup")),
    )])
    .unwrap();
    let fiber = engine.start("42").unwrap();
    let calls = std::cell::Cell::new(0);
    let check = || {
        let n = calls.get();
        calls.set(n + 1);
        n != 0
    };
    let error = plan.open(&fiber, check).err().unwrap();
    assert_eq!(error.kind, ErrorKind::Fatal);
    assert_eq!(error.suppressed.len(), 1);
    assert_eq!(error.suppressed[0].kind, ErrorKind::Cancelled);
    assert_eq!(*history.lock().unwrap(), ["last"]);
}
#[test]
fn duplicate_foreign_and_limit_checks_reject_invalid_plans() {
    assert!(HostBindings::new(vec![]).is_err());
    let reject: Arc<dyn BindingFactory> = Arc::new(Reject);
    assert!(HostBindings::new(vec![reject.clone(); 65]).is_err());
    assert!(HostBindings::new(vec![reject; 64]).is_ok());
    let mut engine = Engine::default();
    let history = History::default();
    let make = factory(&engine, "initial", &history, None);
    let first = engine.start("42").unwrap();
    let other = engine.start("0").unwrap();
    let entry: Arc<dyn BindingFactory> = Arc::new(Known(make.open(&first).unwrap()));
    let plan = HostBindings::new(vec![entry.clone(), entry]).unwrap();
    assert_eq!(
        plan.open(&other, || false).err().unwrap().message,
        "Foreign Fiber binding"
    );
    assert_eq!(
        plan.open(&first, || false).err().unwrap().message,
        "Duplicate Fiber binding"
    );
    first.close().unwrap();
    assert_eq!(
        plan.open(&first, || false).err().unwrap().kind,
        ErrorKind::State
    );
}
