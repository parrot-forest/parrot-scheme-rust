use parrot_scheme_rust::host_bindings::{BindingFactory, HostBindings};
use parrot_scheme_rust::host_contract::{
    Declaration, Effect, HostFunctionSpec, Kind, Schema, ThreadPolicy,
};
use parrot_scheme_rust::host_execution::HostExecution;
use parrot_scheme_rust::host_registry::{Binding, HostAuthority, HostIdentity, HostRegistry};
use parrot_scheme_rust::{
    AwaitError, Clock, EngineConfig, Error, ErrorKind, Fiber, NativeLibrary, Result, SchemeExecutor,
};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);
const CALL: &str = "(import (rnrs) (test task)) (read-value)";
struct Frozen;
impl Clock for Frozen {
    fn now(&self) -> u64 {
        0
    }
}
struct Factory<F>(F);
impl<F> BindingFactory for Factory<F>
where
    F: Fn(&Fiber) -> Result<Arc<Binding>> + Send + Sync,
{
    fn open(&self, fiber: &Fiber) -> Result<Arc<Binding>> {
        (self.0)(fiber)
    }
}
fn factory(
    open: impl Fn(&Fiber) -> Result<Arc<Binding>> + Send + Sync + 'static,
) -> Arc<dyn BindingFactory> {
    Arc::new(Factory(open))
}
struct Fixture {
    registry: Arc<HostRegistry>,
    binding: Arc<OnceLock<Arc<Binding>>>,
    effects: Arc<AtomicUsize>,
    executor: SchemeExecutor,
}
impl Fixture {
    fn new() -> Self {
        let registry = Arc::new(HostRegistry::with_manual_deadlines(|| false));
        let binding = Arc::new(OnceLock::<Arc<Binding>>::new());
        let effects = Arc::new(AtomicUsize::new(0));
        let (captured, called) = (binding.clone(), effects.clone());
        let spec = HostFunctionSpec::new(Declaration {
            capability: "device.read".into(),
            effect: Effect::DeviceRead,
            thread: ThreadPolicy::OwnerNonMain,
            minimum_arguments: 0,
            arguments: vec![],
            results: vec![Schema::new(Kind::ExactInteger, 64).unwrap()],
            cost_units: 1,
            maximum_wait: WAIT,
        })
        .unwrap();
        let fun = registry
            .synchronous(spec, move |call, cx, _| {
                assert_eq!(call.identity.task(), "task");
                assert_eq!(
                    captured.get().unwrap().execution_identity(),
                    &call.execution
                );
                called.fetch_add(1, SeqCst);
                Ok(vec![cx.integer(42)?])
            })
            .unwrap();
        let lib =
            NativeLibrary::new("test task", vec![1], [("read-value".into(), fun)].into()).unwrap();
        let executor = SchemeExecutor::new(
            EngineConfig {
                native_libraries: vec![lib],
                ..Default::default()
            },
            16,
            4,
            4096,
        )
        .unwrap();
        Self {
            registry,
            binding,
            effects,
            executor,
        }
    }
    fn submit(&self, source: &str, extra: Option<Arc<dyn BindingFactory>>) -> HostExecution {
        let registry = self.registry.clone();
        let captured = self.binding.clone();
        let mut factories = vec![factory(move |fiber| {
            let id = HostIdentity::for_execution(
                &fiber.execution_identity()?,
                "task".into(),
                "attempt".into(),
                1,
            )?;
            let grant = HostAuthority::new(
                id,
                "trace".into(),
                ["device.read".into()].into(),
                10,
                WAIT,
                Arc::new(Frozen),
            )?;
            let binding = Arc::new(registry.bind(fiber, grant)?);
            assert!(registry.poll_deadlines().is_some());
            assert!(captured.set(binding.clone()).is_ok());
            Ok(binding)
        })];
        factories.extend(extra);
        let plan = HostBindings::new(factories).unwrap();
        HostExecution::submit_managed(
            &self.executor,
            source,
            1_000_000,
            vec!["test.ss".into()],
            move |fiber, cancelled| Ok(plan.open(fiber, cancelled)?.try_into_managed()?),
        )
        .unwrap()
    }
    fn assert_closed(&self) {
        assert!(self.binding.get().is_some());
        assert!(self.registry.poll_deadlines().is_none());
    }
    fn stop(&self) {
        self.executor.close();
        assert!(self.executor.await_termination(WAIT).unwrap());
    }
}
fn failure(e: &HostExecution) -> Error {
    match e.wait(WAIT) {
        Err(AwaitError::Failure(error)) => error,
        other => panic!("{other:?}"),
    }
}
#[test]
fn successful_result_observes_retired_binding() {
    let f = Fixture::new();
    let execution = f.submit(CALL, None);
    assert_eq!(execution.wait(WAIT).unwrap().values, ["42"]);
    assert_eq!(f.effects.load(SeqCst), 1);
    assert!(execution.is_finished());
    assert!(!execution.cancel().unwrap());
    assert!(!execution.is_cancellation_requested());
    f.assert_closed();
    f.stop();
}
#[test]
fn language_error_closes_host_admission_and_allows_next_submission() {
    let f = Fixture::new();
    let execution = f.submit("(car 1)", None);
    assert_eq!(failure(&execution).kind, ErrorKind::Type);
    f.assert_closed();
    assert_eq!(
        f.executor.submit("42").unwrap().wait(WAIT).unwrap().values,
        ["42"]
    );
    f.stop();
}
#[test]
fn later_factory_error_rolls_back_the_first_binding() {
    let f = Fixture::new();
    let denied = Error::host(std::io::Error::other("setup denied"));
    let cause = denied.cause.clone().unwrap();
    let execution = f.submit(CALL, Some(factory(move |_| Err(denied.clone()))));
    let error = failure(&execution);
    assert!(parrot_scheme_rust::ErrorCause::ptr_eq(error.cause.as_ref().unwrap(), &cause));
    f.assert_closed();
    assert_eq!(f.effects.load(SeqCst), 0);
    assert_eq!(
        f.executor.submit("42").unwrap().wait(WAIT).unwrap().values,
        ["42"]
    );
    f.stop();
}
#[test]
fn duplicate_binding_is_rejected_and_closed() {
    let f = Fixture::new();
    let captured = f.binding.clone();
    let execution = f.submit(
        "42",
        Some(factory(move |_| Ok(captured.get().unwrap().clone()))),
    );
    assert_eq!(failure(&execution).kind, ErrorKind::Range);
    f.assert_closed();
    f.stop();
}
#[test]
fn fatal_factory_error_preserves_termination_identity() {
    let f = Fixture::new();
    let mut fatal = Error::host(std::io::Error::other("fatal enrollment"));
    fatal.kind = ErrorKind::Fatal;
    let original = fatal.cause.clone().unwrap();
    let execution = f.submit("42", Some(factory(move |_| Err(fatal.clone()))));
    let error = failure(&execution);
    assert!(parrot_scheme_rust::ErrorCause::ptr_eq(error.cause.as_ref().unwrap(), &original));
    assert!(f.executor.await_termination(WAIT).unwrap());
    let stopped = f.executor.termination_failure().unwrap();
    assert!(parrot_scheme_rust::ErrorCause::ptr_eq(stopped.cause.as_ref().unwrap(), &original));
    f.assert_closed();
    f.stop();
}
