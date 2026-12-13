#![cfg(feature = "std")]
use parrot_scheme_rust::host_bindings::{BindingFactory, HostBindings};
use parrot_scheme_rust::host_registry::{Binding, HostAuthority, HostIdentity, HostRegistry};
use parrot_scheme_rust::{Clock, Engine, Error, ErrorKind, Fiber, Result};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::thread::{ThreadId, current};
use std::time::Duration;

#[derive(Clone, Copy)]
struct Injection {
    at: usize,
    count: usize,
    denied: usize,
    persistent: bool,
}
thread_local! { static ACTIVE:Cell<Option<Injection>>=const{Cell::new(None)}; }
fn deny() -> bool {
    ACTIVE.with(|c| {
        let Some(mut x) = c.get() else {
            return false;
        };
        x.count += 1;
        let refuse = x.count == x.at || (x.persistent && x.denied != 0);
        x.denied += usize::from(refuse);
        c.set(Some(x));
        refuse
    })
}
struct Allocator;
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if deny() {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(l) }
        }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if deny() {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(p, l, n) }
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
struct Zero;
impl Clock for Zero {
    fn now(&self) -> u64 {
        0
    }
}
struct Factory {
    binding: Arc<Binding>,
    owner: ThreadId,
    retired: Mutex<usize>,
    fail: bool,
}
impl BindingFactory for Factory {
    fn open(&self, _: &Fiber) -> Result<Arc<Binding>> {
        Ok(self.binding.clone())
    }
    fn retire(&self, _: &Binding) -> Result<()> {
        assert_eq!(current().id(), self.owner);
        *self.retired.lock().unwrap() += 1;
        if self.fail {
            Err(Error::try_message(ErrorKind::Host, "retire rejected"))
        } else {
            Ok(())
        }
    }
}

#[test]
fn binding_scope_publication_denial_retires_on_owner_exactly_once() {
    for at in 1..=3 {
        for persistent in [false, true] {
            for fail in [false, true] {
                if let Ok(only) = std::env::var("SCHEME_MANAGED_PROBE_AT") {
                    if only.parse::<usize>().unwrap() != at {
                        continue;
                    }
                }
                use parrot_scheme_rust::host_contract::{
                    Declaration, Effect, HostFunctionSpec, ThreadPolicy,
                };
                use parrot_scheme_rust::{EngineConfig, NativeLibrary};
                let registry = HostRegistry::with_manual_deadlines(|| false);
                let spec = HostFunctionSpec::new(Declaration {
                    capability: "probe.call".into(),
                    effect: Effect::Pure,
                    thread: ThreadPolicy::Owner,
                    minimum_arguments: 0,
                    arguments: vec![],
                    results: vec![],
                    cost_units: 1,
                    maximum_wait: Duration::ZERO,
                })
                .unwrap();
                let call = registry.synchronous(spec, |_, _, _| Ok(vec![])).unwrap();
                let library = NativeLibrary::new(
                    "test cleanup",
                    vec![1],
                    std::collections::BTreeMap::from([("call".into(), call)]),
                )
                .unwrap();
                let mut engine = Engine::new(EngineConfig {
                    native_libraries: vec![library],
                    ..Default::default()
                });
                let fiber = engine
                    .start("(import (rnrs) (test cleanup)) (call) 42")
                    .unwrap();
                let identity = HostIdentity::for_execution(
                    &fiber.execution_identity().unwrap(),
                    "task".into(),
                    "attempt".into(),
                    1,
                )
                .unwrap();
                let authority = HostAuthority::new(
                    identity,
                    "trace".into(),
                    BTreeSet::from(["probe.call".into()]),
                    10,
                    Duration::from_secs(5),
                    Arc::new(Zero),
                )
                .unwrap();
                let binding = Arc::new(registry.bind(&fiber, authority.clone()).unwrap());
                let factory = Arc::new(Factory {
                    binding,
                    owner: current().id(),
                    retired: Mutex::new(0),
                    fail,
                });
                let plan = HostBindings::new(vec![factory.clone()]).unwrap();
                let scope = plan.open(&fiber, || false).unwrap();
                ACTIVE.set(Some(Injection {
                    at,
                    count: 0,
                    denied: 0,
                    persistent,
                }));
                let result = scope.try_into_managed();
                let injection = ACTIVE.replace(None).unwrap();
                let error = result.err().expect("publication must be denied");
                assert_eq!(error.kind, ErrorKind::Resource);
                assert!(injection.denied > 0);
                assert_eq!(
                    *factory.retired.lock().unwrap(),
                    1,
                    "site {at}, persistent={persistent}"
                );
                assert_eq!(
                    fiber.run_slice(10000).unwrap_err().kind,
                    ErrorKind::HostPermission
                );
                // Close only this binding, not a possibly shared host authority.
                assert!(!authority.is_revoked());
                if fail {
                    if persistent {
                        assert!(error.suppressed.is_empty());
                    } else {
                        assert_eq!(error.suppressed.len(), 1);
                        assert_eq!(error.suppressed[0].kind, ErrorKind::Host);
                    }
                }
                drop(plan);
                drop(factory);
                engine.close().unwrap();
            }
        }
    }
}

#[test]
fn execution_handoff_denial_does_not_lose_opened_scope() {
    use parrot_scheme_rust::host_execution::{HostExecution, ManagedScope};
    use parrot_scheme_rust::{AwaitError, EngineConfig, SchemeExecutor};
    for persistent in [false, true] {
        let executor = SchemeExecutor::new(EngineConfig::default(), 4, 1, 128).unwrap();
        let retired = Arc::new(Mutex::new(0));
        let owner = Arc::new(Mutex::new(None));
        let captured = retired.clone();
        let observed = owner.clone();
        let task = HostExecution::submit_managed(
            &executor,
            "42",
            10000,
            vec!["scope.ss".into()],
            move |_, _| {
                *observed.lock().unwrap() = Some(current().id());
                let scope = ManagedScope::try_new(
                    || Ok(()),
                    move |_| {
                        ACTIVE.set(None);
                        assert_eq!(*observed.lock().unwrap(), Some(current().id()));
                        *captured.lock().unwrap() += 1;
                        Ok(())
                    },
                )?;
                ACTIVE.set(Some(Injection {
                    at: 1,
                    count: 0,
                    denied: 0,
                    persistent,
                }));
                Ok(scope)
            },
        )
        .unwrap();
        let result = task.wait(Duration::from_secs(5));
        assert!(
            matches!(
                result,
                Ok(_)
                    | Err(AwaitError::Failure(Error {
                        kind: ErrorKind::Resource,
                        ..
                    }))
            ),
            "{result:?}"
        );
        assert_eq!(
            *retired.lock().unwrap(),
            1,
            "opened scope lost its retirement"
        );
        assert_eq!(
            executor
                .submit("42")
                .unwrap()
                .wait(Duration::from_secs(5))
                .unwrap()
                .values,
            ["42"]
        );
        executor.close();
        assert!(executor.await_termination(Duration::from_secs(5)).unwrap());
    }
}
