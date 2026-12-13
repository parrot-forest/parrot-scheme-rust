#![cfg(feature = "std")]

use parrot_scheme_rust::host_contract::{
    Declaration, Effect, HostFunctionSpec, Kind, Schema, ThreadPolicy,
};
use parrot_scheme_rust::host_registry::{HostAuthority, HostIdentity, HostRegistry, Invocation};
use parrot_scheme_rust::{
    Clock, Engine, EngineConfig, ErrorKind, Fiber, FiberState, HostOutcome, NativeFunction,
    NativeLibrary, Result,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const IMPORT: &str = "(import (rnrs) (parrot test host))";
#[derive(Default)]
struct ManualClock(AtomicU64);
impl Clock for ManualClock {
    fn now(&self) -> u64 {
        self.0.load(SeqCst)
    }
}
fn integer() -> Schema {
    Schema::new(Kind::ExactInteger, 64).unwrap()
}
fn spec(args: Vec<Schema>, results: Vec<Schema>) -> HostFunctionSpec {
    HostFunctionSpec::new(Declaration {
        capability: "device.read".into(),
        effect: Effect::DeviceRead,
        thread: ThreadPolicy::OwnerNonMain,
        minimum_arguments: args.len(),
        arguments: args,
        results,
        cost_units: 1,
        maximum_wait: Duration::ZERO,
    })
    .unwrap()
}
fn library(read: NativeFunction) -> NativeLibrary {
    NativeLibrary::new(
        "parrot test host",
        vec![1],
        BTreeMap::from([("read-value".into(), read)]),
    )
    .unwrap()
}
fn engine(lib: NativeLibrary) -> Engine {
    Engine::new(EngineConfig {
        native_libraries: vec![lib],
        ..Default::default()
    })
}
fn counting(registry: &HostRegistry, args: Vec<Schema>, calls: &Arc<AtomicUsize>) -> NativeLibrary {
    let count = calls.clone();
    library(
        registry
            .synchronous(spec(args, vec![integer()]), move |_, cx, _| {
                count.fetch_add(1, SeqCst);
                Ok(vec![cx.integer(42)?])
            })
            .unwrap(),
    )
}
fn grant(
    engine: &Engine,
    cap: bool,
    units: u64,
    clock: Arc<dyn Clock>,
    lifetime: Duration,
) -> parrot_scheme_rust::SharedHandle<HostAuthority> {
    let id = HostIdentity::new(engine, "task".into(), "attempt".into(), 7).unwrap();
    let capabilities = if cap {
        BTreeSet::from(["device.read".into()])
    } else {
        BTreeSet::new()
    };
    HostAuthority::new(id, "trace".into(), capabilities, units, lifetime, clock).unwrap()
}
fn normal(engine: &Engine) -> parrot_scheme_rust::SharedHandle<HostAuthority> {
    grant(
        engine,
        true,
        10,
        Arc::new(ManualClock::default()),
        Duration::from_secs(60),
    )
}
fn start(engine: &mut Engine, body: &str) -> Fiber {
    engine
        .start_named("registry.ss", &format!("{IMPORT} {body}"))
        .unwrap()
}
fn finish(fiber: &Fiber) -> Result<Vec<String>> {
    for _ in 0..10000 {
        match fiber.run_slice(256)? {
            FiberState::Ready => (),
            FiberState::Succeeded => return Ok(fiber.result()?.values),
            other => panic!("unexpected Fiber state {other:?}"),
        }
    }
    panic!("Fiber failed to finish")
}

#[test]
fn unbound_calls_are_denied_before_the_host_body_runs() {
    let registry = HostRegistry::new(|| false);
    let calls = Arc::new(AtomicUsize::new(0));
    let mut engine = engine(counting(&registry, vec![], &calls));
    let fiber = start(&mut engine, "(read-value)");
    assert_eq!(finish(&fiber).unwrap_err().kind.code(), "host-permission");
    assert_eq!(calls.load(SeqCst), 0);
}

#[test]
fn actual_invocation_identity_and_typed_multiple_values() {
    let registry = HostRegistry::new(|| false);
    let saved = Arc::new(Mutex::new(None));
    let observed = saved.clone();
    let text = Schema::new(Kind::String, 32).unwrap();
    let read = registry
        .synchronous(
            spec(vec![integer()], vec![integer(), text]),
            move |call: &Invocation, cx, args| {
                *observed.lock().unwrap() = Some((
                    call.execution.clone(),
                    call.identity.clone(),
                    call.trace.clone(),
                    call.operation_id,
                    call.source.clone(),
                ));
                Ok(vec![
                    args[0].clone(),
                    cx.import(&parrot_scheme_rust::Datum::String("value".into()))?,
                ])
            },
        )
        .unwrap();
    let lib = library(read);
    assert_eq!(lib.declarations().count(), 1);
    let mut engine = engine(lib);
    let fiber = engine
        .start_named(
            "identity.ss",
            &format!("{IMPORT} (call-with-values (lambda () (read-value 42)) list)"),
        )
        .unwrap();
    let id = HostIdentity::new(&engine, "task".into(), "attempt".into(), 7).unwrap();
    let grant = HostAuthority::new(
        id.clone(),
        "trace".into(),
        BTreeSet::from(["device.read".into()]),
        10,
        Duration::from_secs(60),
        Arc::new(ManualClock::default()),
    )
    .unwrap();
    let _binding = registry.bind(&fiber, grant.clone()).unwrap();
    assert_eq!(finish(&fiber).unwrap(), ["(42 \"value\")"]);
    let (execution, identity, trace, operation, source) = saved.lock().unwrap().take().unwrap();
    assert!(engine.owns_execution(&execution));
    assert!(fiber.execution_identity().unwrap().same_fiber(&execution));
    assert!(
        fiber
            .execution_identity()
            .unwrap()
            .same_generation(&execution)
    );
    assert!(parrot_scheme_rust::SharedHandle::ptr_eq(&id, &identity));
    assert_eq!(trace.as_ref(), "trace");
    assert!(operation > 0);
    assert_eq!(source.unwrap().name.to_string(), "identity.ss");
    assert_eq!(grant.remaining_units(), 9);
}

#[test]
fn missing_capability_and_exhausted_budget_do_not_invoke_the_body() {
    let registry = HostRegistry::new(|| false);
    let calls = Arc::new(AtomicUsize::new(0));
    let mut engine = engine(counting(&registry, vec![], &calls));
    for (cap, expr, code, count) in [
        (false, "(read-value)", "host-permission", 0),
        (true, "(read-value) (read-value)", "host-budget", 1),
    ] {
        let fiber = start(&mut engine, expr);
        let grant = grant(
            &engine,
            cap,
            1,
            Arc::new(ManualClock::default()),
            Duration::from_secs(60),
        );
        let _binding = registry.bind(&fiber, grant).unwrap();
        assert_eq!(finish(&fiber).unwrap_err().kind.code(), code);
        assert_eq!(calls.load(SeqCst), count);
    }
}

#[test]
fn bad_argument_types_and_sizes_do_not_charge() {
    let registry = HostRegistry::new(|| false);
    let calls = Arc::new(AtomicUsize::new(0));
    let mut engine = engine(counting(
        &registry,
        vec![Schema::new(Kind::String, 3).unwrap()],
        &calls,
    ));
    for arg in ["42", "\"four\""] {
        let fiber = start(&mut engine, &format!("(read-value {arg})"));
        let grant = normal(&engine);
        let _binding = registry.bind(&fiber, grant.clone()).unwrap();
        assert_eq!(finish(&fiber).unwrap_err().kind.code(), "host-contract");
        assert_eq!(grant.remaining_units(), 10);
    }
    assert_eq!(calls.load(SeqCst), 0);
}

#[test]
fn closed_binding_cannot_be_reenrolled_or_adopted() {
    let registry = HostRegistry::new(|| false);
    let mut engine = engine(counting(&registry, vec![], &Arc::new(AtomicUsize::new(0))));
    let fiber = start(&mut engine, "(read-value)");
    assert_eq!(
        registry
            .bind(&fiber, normal(&Engine::default()))
            .err()
            .unwrap()
            .kind,
        ErrorKind::Range
    );
    let binding = registry.bind(&fiber, normal(&engine)).unwrap();
    assert_eq!(
        registry.bind(&fiber, normal(&engine)).err().unwrap().kind,
        ErrorKind::State
    );
    binding.close();
    binding.close();
    assert_eq!(
        registry.bind(&fiber, normal(&engine)).err().unwrap().kind,
        ErrorKind::State
    );
    assert_eq!(finish(&fiber).unwrap_err().kind.code(), "host-permission");
}

#[test]
fn authority_expiry_uses_wrapping_monotonic_time_without_spending() {
    let registry = HostRegistry::new(|| false);
    let mut engine = engine(counting(&registry, vec![], &Arc::new(AtomicUsize::new(0))));
    for initial in [i64::MAX as u64 - 5, u64::MAX - 5] {
        let clock = Arc::new(ManualClock(AtomicU64::new(initial)));
        let fiber = start(&mut engine, "(read-value)");
        let grant = grant(&engine, true, 3, clock.clone(), Duration::from_nanos(10));
        let _binding = registry.bind(&fiber, grant.clone()).unwrap();
        clock.0.fetch_add(10, SeqCst);
        assert_eq!(finish(&fiber).unwrap_err().kind.code(), "host-timeout");
        assert_eq!(grant.remaining_units(), 3);
    }
}

#[test]
fn main_thread_is_rejected_before_spending_or_calling() {
    let registry = HostRegistry::new(|| true);
    let calls = Arc::new(AtomicUsize::new(0));
    let mut engine = engine(counting(&registry, vec![], &calls));
    let fiber = start(&mut engine, "(read-value)");
    let grant = normal(&engine);
    let _binding = registry.bind(&fiber, grant.clone()).unwrap();
    assert_eq!(finish(&fiber).unwrap_err().kind.code(), "host-thread");
    assert_eq!(grant.remaining_units(), 10);
    assert_eq!(calls.load(SeqCst), 0);
}

#[test]
fn closures_do_not_cache_revoked_authority() {
    let registry = HostRegistry::new(|| false);
    let calls = Arc::new(AtomicUsize::new(0));
    let lib = counting(&registry, vec![], &calls);
    let wait = NativeFunction::asynchronous(0, 0, |cx, _| {
        Ok(HostOutcome::Pending(cx.pending(
            Duration::from_secs(10),
            || Ok(()),
            || Ok(()),
        )?))
    })
    .unwrap();
    let barrier = NativeLibrary::new(
        "parrot barrier",
        vec![1],
        BTreeMap::from([("pause".into(), wait)]),
    )
    .unwrap();
    let mut engine = Engine::new(EngineConfig {
        native_libraries: vec![lib, barrier],
        ..Default::default()
    });
    let fiber=engine.start("(import (rnrs) (parrot test host) (parrot barrier)) (let ((saved (lambda () (read-value)))) (pause) (guard (c (else 'revoked)) (saved)))").unwrap();
    let grant = normal(&engine);
    let _binding = registry.bind(&fiber, grant.clone()).unwrap();
    for _ in 0..10000 {
        if fiber.run_slice(256).unwrap() == FiberState::Waiting {
            break;
        }
    }
    assert_eq!(fiber.state(), FiberState::Waiting);
    grant.revoke();
    assert!(
        fiber
            .pending_operation()
            .unwrap()
            .succeed(vec![parrot_scheme_rust::Datum::Boolean(true)])
            .unwrap()
    );
    assert_eq!(finish(&fiber).unwrap(), ["revoked"]);
    assert_eq!(calls.load(SeqCst), 0);
}

#[test]
fn synchronous_cannot_suspend_and_closed_registry_denies_calls() {
    let registry = HostRegistry::new(|| false);
    let read = registry
        .synchronous(spec(vec![], vec![integer()]), |_, cx, _| {
            cx.pending(Duration::from_secs(1), || Ok(()), || Ok(()))?;
            Ok(vec![])
        })
        .unwrap();
    let mut engine = engine(library(read));
    let fiber = start(&mut engine, "(read-value)");
    let _binding = registry.bind(&fiber, normal(&engine)).unwrap();
    assert_eq!(finish(&fiber).unwrap_err().kind.code(), "host-contract");
    registry.close();
    let denied = start(&mut engine, "(read-value)");
    assert_eq!(
        registry.bind(&denied, normal(&engine)).err().unwrap().kind,
        ErrorKind::State
    );
    assert_eq!(finish(&denied).unwrap_err().kind.code(), "host-permission");
}

#[test]
fn expansion_fibers_have_no_implicit_binding() {
    let registry = HostRegistry::new(|| false);
    let calls = Arc::new(AtomicUsize::new(0));
    let mut engine = engine(counting(&registry, vec![], &calls));
    let result=engine.start_named("expand.ss","(import (rnrs) (for (parrot test host) expand)) (define-syntax m (lambda (stx) (read-value) #'42)) (m)");
    assert!(result.is_err());
    assert_eq!(calls.load(SeqCst), 0);
}

#[test]
fn concurrent_close_or_revocation_precedes_late_charge() {
    use std::sync::mpsc::{channel, sync_channel};
    for close_binding in [false, true] {
        let (entered, control) = sync_channel(0);
        let (released, proceed) = channel();
        let resume = Mutex::new(proceed);
        let registry = HostRegistry::new(move || {
            entered.send(()).unwrap();
            resume
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            false
        });
        let calls = Arc::new(AtomicUsize::new(0));
        let mut engine = engine(counting(&registry, vec![], &calls));
        let fiber = start(&mut engine, "(read-value)");
        let grant = normal(&engine);
        let binding = registry.bind(&fiber, grant.clone()).unwrap();
        let other = grant.clone();
        let owner = std::thread::spawn(move || {
            control.recv_timeout(Duration::from_secs(5)).unwrap();
            if close_binding {
                binding.close()
            } else {
                other.revoke()
            }
            released.send(()).unwrap();
            binding
        });
        assert_eq!(finish(&fiber).unwrap_err().kind.code(), "host-permission");
        drop(owner.join().unwrap());
        assert_eq!(grant.is_revoked(), !close_binding);
        assert_eq!(grant.remaining_units(), 10);
        assert_eq!(calls.load(SeqCst), 0);
    }
}

#[test]
fn closing_one_binding_keeps_sibling_grant_live() {
    let registry = HostRegistry::new(|| false);
    let calls = Arc::new(AtomicUsize::new(0));
    let mut engine = engine(counting(&registry, vec![], &calls));
    let first = start(&mut engine, "(read-value)");
    let second = start(&mut engine, "(read-value)");
    let grant = normal(&engine);
    let first_binding = registry.bind(&first, grant.clone()).unwrap();
    let _second_binding = registry.bind(&second, grant.clone()).unwrap();
    first_binding.close();
    assert_eq!(finish(&first).unwrap_err().kind.code(), "host-permission");
    assert_eq!(finish(&second).unwrap(), ["42"]);
    assert_eq!(grant.remaining_units(), 9);
    assert_eq!(calls.load(SeqCst), 1);
}
