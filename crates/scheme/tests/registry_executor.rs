#![cfg(feature = "std")]

use parrot_scheme_rust::host_contract::{
    Declaration, Effect, HostFunctionSpec, Kind, Schema, ThreadPolicy,
};
use parrot_scheme_rust::host_registry::{
    HostAuthority, HostIdentity, HostRegistry, HostSuspension, RegisteredOutcome,
};
use parrot_scheme_rust::{
    AwaitError, Clock, Datum, Engine, EngineConfig, Enrollment, ErrorKind, Execution, Fiber,
    FiberState, NativeFunction, NativeLibrary, SchemeExecutor,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Barrier, mpsc};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);
const SOURCE: &str = "(import (rnrs) (parrot executor registry)) (read-value)";
struct Manual;
impl Clock for Manual {
    fn now(&self) -> u64 {
        0
    }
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
fn config(function: NativeFunction) -> EngineConfig {
    let lib = NativeLibrary::new(
        "parrot executor registry",
        vec![1],
        BTreeMap::from([("read-value".into(), function)]),
    )
    .unwrap();
    EngineConfig {
        native_libraries: vec![lib],
        ..EngineConfig::default()
    }
}
fn authority(
    fiber: &Fiber,
    task: &str,
    allowed: bool,
) -> parrot_scheme_rust::SharedHandle<HostAuthority> {
    let id = HostIdentity::for_execution(
        &fiber.execution_identity().unwrap(),
        task.into(),
        "attempt".into(),
        1,
    )
    .unwrap();
    let caps = if allowed {
        BTreeSet::from(["device.read".into()])
    } else {
        BTreeSet::new()
    };
    HostAuthority::new(
        id,
        format!("trace-{task}"),
        caps,
        3,
        Duration::from_secs(60),
        Arc::new(Manual),
    )
    .unwrap()
}
fn submit(
    executor: &SchemeExecutor,
    registry: &Arc<HostRegistry>,
    task: &'static str,
    allowed: bool,
    closes: &Arc<AtomicUsize>,
) -> Execution {
    let (registry, closes) = (registry.clone(), closes.clone());
    let enrollment: Enrollment = Box::new(move |fiber| {
        let binding = registry.bind(fiber, authority(fiber, task, allowed))?;
        Ok(Box::new(move |_| {
            binding.close();
            closes.fetch_add(1, SeqCst);
            Ok(())
        }))
    });
    executor
        .submit_with(
            SOURCE,
            1_000_000,
            vec![format!("{task}.ss")],
            Some(enrollment),
        )
        .unwrap()
}
fn failure(execution: &Execution) -> ErrorKind {
    match execution.wait(WAIT) {
        Err(AwaitError::Failure(e)) => e.kind,
        result => panic!("{result:?}"),
    }
}
fn stop(executor: &SchemeExecutor) {
    executor.close();
    assert!(executor.await_termination(WAIT).unwrap());
}
#[test]
fn enrolls_actual_identity_without_leaking_capabilities() {
    let registry = Arc::new(HostRegistry::new(|| false));
    let (send, observed) = mpsc::channel();
    let calls = Arc::new(AtomicUsize::new(0));
    let closes = Arc::new(AtomicUsize::new(0));
    let invoked = calls.clone();
    let fun = registry
        .synchronous(spec(), move |call, cx, _| {
            send.send((
                call.trace.clone(),
                call.identity.clone(),
                call.execution.clone(),
            ))
            .unwrap();
            invoked.fetch_add(1, SeqCst);
            Ok(vec![
                cx.import(&Datum::String(call.identity.task().into()))?,
            ])
        })
        .unwrap();
    let executor = SchemeExecutor::new(config(fun), 16, 4, 4096).unwrap();
    let allowed = submit(&executor, &registry, "allowed", true, &closes);
    let denied = submit(&executor, &registry, "denied", false, &closes);
    assert_eq!(allowed.wait(WAIT).unwrap().values, ["\"allowed\""]);
    assert_eq!(failure(&denied), ErrorKind::HostPermission);
    let (trace, identity, execution) = observed.recv_timeout(WAIT).unwrap();
    assert_eq!(&*trace, "trace-allowed");
    assert!(identity.matches_engine(&execution));
    assert_eq!(
        failure(&executor.submit(SOURCE).unwrap()),
        ErrorKind::HostPermission
    );
    assert_eq!(calls.load(SeqCst), 1);
    assert_eq!(closes.load(SeqCst), 2);
    stop(&executor);
}
fn pending_function(
    registry: &HostRegistry,
    tx: mpsc::Sender<HostSuspension>,
    cancels: Arc<AtomicUsize>,
    closes: Arc<AtomicUsize>,
) -> NativeFunction {
    registry
        .asynchronous(spec(), move |cx, _| {
            let owner = std::thread::current().id();
            let (cancels, closes) = (cancels.clone(), closes.clone());
            let pending = cx.pending(
                WAIT,
                move || {
                    assert_eq!(owner, std::thread::current().id());
                    cancels.fetch_add(1, SeqCst);
                    Ok(())
                },
                move || {
                    assert_eq!(owner, std::thread::current().id());
                    closes.fetch_add(1, SeqCst);
                    Ok(())
                },
            )?;
            tx.send(pending.clone()).unwrap();
            Ok(RegisteredOutcome::Pending(pending))
        })
        .unwrap()
}
fn value(text: &str) -> Vec<Datum> {
    vec![Datum::String(text.into())]
}
#[test]
fn cancelling_one_bound_execution_preserves_its_sibling() {
    let registry = Arc::new(HostRegistry::new(|| false));
    let (tx, pending) = mpsc::channel();
    let scopes = Arc::new(AtomicUsize::new(0));
    let resources = Arc::new(AtomicUsize::new(0));
    let fun = pending_function(&registry, tx, Arc::default(), resources.clone());
    let executor = SchemeExecutor::new(config(fun), 16, 4, 4096).unwrap();
    let a = submit(&executor, &registry, "a", true, &scopes);
    let first = pending.recv_timeout(WAIT).unwrap();
    let b = submit(&executor, &registry, "b", true, &scopes);
    let second = pending.recv_timeout(WAIT).unwrap();
    a.cancel();
    assert_eq!(failure(&a), ErrorKind::Cancelled);
    assert!(!first.succeed(value("late")).unwrap());
    assert!(!b.is_finished());
    assert!(second.succeed(value("sibling")).unwrap());
    assert_eq!(b.wait(WAIT).unwrap().values, ["\"sibling\""]);
    assert_eq!(resources.load(SeqCst), 2);
    assert_eq!(scopes.load(SeqCst), 2);
    stop(&executor);
}
fn wait_for_host(fiber: &Fiber) {
    loop {
        match fiber.run_slice(31).unwrap() {
            FiberState::Ready => (),
            FiberState::Waiting => break,
            other => panic!("{other:?}"),
        }
    }
}
#[test]
fn revocation_and_binding_close_wake_pending_calls() {
    for revoke in [true, false] {
        let registry = HostRegistry::new(|| false);
        let (tx, pending) = mpsc::channel();
        let cancels = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let fun = pending_function(&registry, tx, cancels.clone(), closes.clone());
        let mut engine = Engine::new(config(fun));
        let fiber = engine.start(SOURCE).unwrap();
        let grant = authority(&fiber, "revoke", true);
        let binding = registry.bind(&fiber, grant.clone()).unwrap();
        wait_for_host(&fiber);
        let handle = pending.recv_timeout(WAIT).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| {
                if revoke {
                    grant.revoke()
                } else {
                    binding.close()
                }
            })
            .join()
            .unwrap()
        });
        assert_eq!(cancels.load(SeqCst), 0);
        assert!(!handle.succeed(value("late")).unwrap());
        assert_eq!(
            fiber.run_slice(31).unwrap_err().kind,
            ErrorKind::HostPermission
        );
        assert_eq!(closes.load(SeqCst), 1);
        assert_eq!(cancels.load(SeqCst), 1);
    }
}
#[test]
fn revocation_and_completion_races_retire_once() {
    let registry = HostRegistry::new(|| false);
    let (tx, pending) = mpsc::channel();
    let closes = Arc::new(AtomicUsize::new(0));
    let fun = pending_function(&registry, tx, Arc::default(), closes.clone());
    let mut engine = Engine::new(config(fun));
    for count in 1..=100 {
        let fiber = engine.start(SOURCE).unwrap();
        let grant = authority(&fiber, "race", true);
        let _binding = registry.bind(&fiber, grant.clone()).unwrap();
        wait_for_host(&fiber);
        let suspension = pending.recv_timeout(WAIT).unwrap();
        let barrier = Barrier::new(2);
        std::thread::scope(|s| {
            s.spawn(|| {
                barrier.wait();
                suspension.succeed(value("ok")).unwrap()
            });
            barrier.wait();
            grant.revoke();
        });
        loop {
            match fiber.run_slice(31) {
                Ok(FiberState::Ready) => (),
                Ok(FiberState::Succeeded) => {
                    assert_eq!(fiber.result().unwrap().values, ["\"ok\""]);
                    break;
                }
                Err(error) => {
                    assert_eq!(error.kind, ErrorKind::HostPermission);
                    break;
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(!suspension.succeed(value("late")).unwrap());
        assert!(suspension.is_retired());
        assert_eq!(closes.load(SeqCst), count);
    }
}

#[test]
fn fatal_cancellation_preserves_identity_and_closes_resource() {
    let registry = HostRegistry::new(|| false);
    let closes = Arc::new(AtomicUsize::new(0));
    let retired = closes.clone();
    let mut fatal =
        parrot_scheme_rust::Error::host(std::io::Error::other("driver cancellation failure"));
    fatal.kind = ErrorKind::Fatal;
    let cause = fatal.cause.clone().unwrap();
    let fun = registry
        .asynchronous(spec(), move |cx, _| {
            let (problem, closed) = (fatal.clone(), retired.clone());
            cx.pending(
                WAIT,
                move || Err(problem),
                move || {
                    closed.fetch_add(1, SeqCst);
                    Ok(())
                },
            )
            .map(RegisteredOutcome::Pending)
        })
        .unwrap();
    let mut engine = Engine::new(config(fun));
    let fiber = engine.start(SOURCE).unwrap();
    let grant = authority(&fiber, "fatal", true);
    let _binding = registry.bind(&fiber, grant.clone()).unwrap();
    wait_for_host(&fiber);
    grant.revoke();
    let error = fiber.run_slice(31).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Fatal);
    assert!(parrot_scheme_rust::ErrorCause::ptr_eq(
        error.cause.as_ref().unwrap(),
        &cause
    ));
    assert_eq!(closes.load(SeqCst), 1);
    assert!(fiber.cleanup_failures().iter().any(|e| {
        e.cause
            .as_ref()
            .is_some_and(|saved| parrot_scheme_rust::ErrorCause::ptr_eq(saved, &cause))
    }));
}
