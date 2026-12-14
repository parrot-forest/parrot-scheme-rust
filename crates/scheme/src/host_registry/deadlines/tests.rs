use super::*;
use crate::host_contract::{Effect, Kind, Schema};
use crate::{Datum, EngineConfig, NativeLibrary};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Barrier, mpsc};

#[derive(Default)]
struct Manual(AtomicU64);
impl Clock for Manual {
    fn now(&self) -> u64 {
        self.0.load(SeqCst)
    }
}
const LIFE: Duration = Duration::from_secs(1);
const SOURCE: &str = "(import (rnrs) (test deadline)) (wait-value)";

struct Fixture {
    registry: HostRegistry,
    engine: Engine,
    clock: Arc<Manual>,
    pending: mpsc::Receiver<HostSuspension>,
    cancels: Arc<AtomicUsize>,
    closes: Arc<AtomicUsize>,
}
impl Fixture {
    fn new(threaded: bool) -> Self {
        let registry = HostRegistry::with_timer(|| false, threaded);
        let cancels = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let (tx, pending) = mpsc::channel();
        let spec = HostFunctionSpec::new(Declaration {
            capability: "test.read".into(),
            effect: Effect::Pure,
            thread: ThreadPolicy::Owner,
            arguments: vec![],
            minimum_arguments: 0,
            results: vec![Schema::new(Kind::Boolean, 0).unwrap()],
            cost_units: 1,
            maximum_wait: LIFE,
        })
        .unwrap();
        let cancel = cancels.clone();
        let close = closes.clone();
        let fun = registry
            .asynchronous(spec, move |call, _| {
                let cancel = cancel.clone();
                let close = close.clone();
                let owner = thread::current().id();
                let handle = call.pending(
                    LIFE,
                    move || {
                        assert_eq!(thread::current().id(), owner);
                        cancel.fetch_add(1, SeqCst);
                        Ok(())
                    },
                    move || {
                        assert_eq!(thread::current().id(), owner);
                        close.fetch_add(1, SeqCst);
                        Ok(())
                    },
                )?;
                tx.send(handle.clone()).unwrap();
                Ok(RegisteredOutcome::Pending(handle))
            })
            .unwrap();
        let library = NativeLibrary::new(
            "test deadline",
            vec![1],
            [("wait-value".into(), fun)].into(),
        )
        .unwrap();
        let engine = Engine::new(EngineConfig {
            native_libraries: vec![library],
            clock: Some(Arc::new(Manual::default())),
            ..EngineConfig::default()
        });
        Self {
            registry,
            engine,
            clock: Arc::default(),
            pending,
            cancels,
            closes,
        }
    }
    fn bind(&mut self, lifetime: Duration) -> (Fiber, Binding, crate::SharedHandle<HostAuthority>) {
        let id = HostIdentity::new(&self.engine, "task".into(), "attempt".into(), 1).unwrap();
        let authority = HostAuthority::new(
            id,
            "trace".into(),
            ["test.read".into()].into(),
            1,
            lifetime,
            self.clock.clone(),
        )
        .unwrap();
        let fiber = self.engine.start(SOURCE).unwrap();
        let binding = self.registry.bind(&fiber, authority.clone()).unwrap();
        (fiber, binding, authority)
    }
    fn waiting(&self, fiber: &Fiber) -> HostSuspension {
        while fiber.run_slice(256).unwrap() == FiberState::Ready {}
        assert_eq!(fiber.state(), FiberState::Waiting);
        self.pending.recv_timeout(LIFE).unwrap()
    }
    fn advance(&self) {
        self.clock.0.fetch_add(LIFE.as_nanos() as u64, SeqCst);
    }
    fn tickets(&self) -> usize {
        locked(&self.registry.0.deadlines.timer.queue).tickets.len()
    }
}
#[test]
fn exhausted_poll_serial_does_not_publish_a_binding() {
    let mut f = Fixture::new(false);
    let id = HostIdentity::new(&f.engine, "task".into(), "attempt".into(), 1).unwrap();
    let authority = HostAuthority::new(
        id,
        "trace".into(),
        BTreeSet::new(),
        1,
        LIFE,
        f.clock.clone(),
    )
    .unwrap();
    let fiber = f.engine.start("42").unwrap();
    locked(&f.registry.0.deadlines.timer.queue).last_serial = u64::MAX;
    assert_eq!(
        f.registry
            .bind(&fiber, authority.clone())
            .err()
            .unwrap()
            .kind,
        ErrorKind::Resource
    );
    assert_eq!(f.tickets(), 0);
    assert!(locked(&f.registry.0.state).bindings.is_empty());
    assert!(!authority.is_revoked());
}

#[test]
fn clock_can_close_its_binding_while_the_poll_advances() {
    #[derive(Default)]
    struct ClosingClock(Mutex<Option<Binding>>);
    impl Clock for ClosingClock {
        fn now(&self) -> u64 {
            if let Some(binding) = locked(&self.0).take() {
                binding.close();
            }
            0
        }
    }
    let mut f = Fixture::new(false);
    let clock = Arc::new(ClosingClock::default());
    let id = HostIdentity::new(&f.engine, "task".into(), "attempt".into(), 1).unwrap();
    let authority =
        HostAuthority::new(id, "trace".into(), BTreeSet::new(), 1, LIFE, clock.clone()).unwrap();
    let fiber = f.engine.start("42").unwrap();
    *locked(&clock.0) = Some(f.registry.bind(&fiber, authority.clone()).unwrap());
    let mut other = Fixture::new(false);
    let other_fiber = other.engine.start("42").unwrap();
    let other_id = HostIdentity::new(&other.engine, "other".into(), "attempt".into(), 1).unwrap();
    let other_authority = HostAuthority::new(
        other_id,
        "trace".into(),
        BTreeSet::new(),
        1,
        LIFE,
        other.clock.clone(),
    )
    .unwrap();
    let _second = f
        .registry
        .bind(&other_fiber, other_authority.clone())
        .unwrap();
    other.advance();
    assert_eq!(f.registry.poll_deadlines(), None);
    assert!(locked(&clock.0).is_none());
    assert!(!authority.is_revoked());
    assert!(other_authority.is_revoked());
    assert_eq!(f.tickets(), 0);
}

#[test]
fn first_termination_owns_the_pending_error() {
    for expire_first in [false, true] {
        let mut f = Fixture::new(false);
        let (fiber, binding, authority) = f.bind(LIFE);
        let pending = f.waiting(&fiber);
        if !expire_first {
            authority.revoke();
        }
        f.advance();
        f.registry.poll_deadlines();
        authority.revoke();
        binding.close();
        assert!(!pending.succeed(vec![Datum::Boolean(true)]).unwrap());
        let error = fiber.run_slice(256).unwrap_err();
        assert_eq!(
            error.kind,
            if expire_first {
                ErrorKind::HostTimeout
            } else {
                ErrorKind::HostPermission
            }
        );
    }
}
#[test]
fn published_success_survives_expiry() {
    let mut f = Fixture::new(false);
    let (fiber, _binding, authority) = f.bind(LIFE);
    let pending = f.waiting(&fiber);
    assert!(pending.succeed(vec![Datum::Boolean(true)]).unwrap());
    f.advance();
    f.registry.poll_deadlines();
    assert!(authority.is_revoked());
    while fiber.run_slice(256).unwrap() == FiberState::Ready {}
    assert_eq!(fiber.result().unwrap().values, ["#t"]);
    assert_eq!(f.cancels.load(SeqCst), 0);
}
#[test]
fn frozen_clock_rearms_at_one_millisecond() {
    let mut f = Fixture::new(false);
    f.clock.0.store(u64::MAX, SeqCst);
    let (_fiber, _binding, authority) = f.bind(Duration::from_nanos(10));
    for _ in 0..100 {
        let prior = Instant::now();
        let delay = f.registry.poll_deadlines().unwrap();
        let due = locked(&f.registry.0.deadlines.timer.queue).tickets[0].due;
        assert!(due >= prior + Duration::from_millis(1));
        assert!(delay <= Duration::from_millis(1));
        assert!(!authority.is_revoked());
        assert_eq!(f.tickets(), 1);
    }
    f.clock.0.fetch_add(10, SeqCst);
    assert_eq!(f.registry.poll_deadlines(), None);
    assert!(authority.is_revoked());
}
#[test]
fn binding_and_registry_close_remove_tickets() {
    let mut f = Fixture::new(true);
    assert!(locked(&f.registry.0.deadlines.timer.queue).worker.is_none());
    for _ in 0..140 {
        let (_fiber, binding, _authority) = f.bind(LIFE);
        assert_eq!(f.tickets(), 1);
        binding.close();
        assert_eq!(f.tickets(), 0);
    }
    f.registry.close();
    assert!(
        f.registry
            .await_deadline_termination(Duration::from_secs(5))
    );
    let q = locked(&f.registry.0.deadlines.timer.queue);
    assert!(q.stopped);
    assert!(q.worker.is_none());
    assert!(q.tickets.is_empty());
}
#[test]
fn stale_timer_after_final_close_cannot_expire_authority() {
    let mut f = Fixture::new(false);
    let (_fiber, binding, authority) = f.bind(LIFE);
    let timer = &f.registry.0.deadlines.timer;
    let stale = locked(&timer.queue).tickets[0].grant.clone();
    binding.close();
    f.advance();
    timer.check(&stale);
    assert!(!authority.is_revoked());
    assert_eq!(f.tickets(), 0);
}
fn race(close_binding: bool) {
    let mut f = Fixture::new(false);
    for completed in 1..=100 {
        let (fiber, binding, _) = f.bind(LIFE);
        let handle = f.waiting(&fiber);
        let start = Barrier::new(2);
        f.advance();
        thread::scope(|s| {
            s.spawn(|| {
                start.wait();
                f.registry.poll_deadlines();
            });
            s.spawn(|| {
                start.wait();
                if close_binding {
                    binding.close();
                } else {
                    handle.succeed(vec![Datum::Boolean(true)]).unwrap();
                }
            });
        });
        assert_eq!(f.cancels.load(SeqCst), completed - 1);
        let error = fiber.run_slice(256).unwrap_err();
        assert!(
            error.kind == ErrorKind::HostTimeout
                || close_binding && error.kind == ErrorKind::HostPermission
        );
        assert!(handle.is_retired());
        assert!(!handle.succeed(vec![Datum::Boolean(true)]).unwrap());
        assert_eq!(f.cancels.load(SeqCst), completed);
        assert_eq!(f.closes.load(SeqCst), completed);
        assert_eq!(f.tickets(), 0);
    }
}
#[test]
fn expiry_races_the_callback() {
    race(false);
}
#[test]
fn expiry_races_binding_close() {
    race(true);
}
#[test]
fn worker_expires_idle_binding_without_polling() {
    let mut f = Fixture::new(true);
    // 冻结宿主时钟，绑定后越过时限。此处只读取已经发布的状态。
    let (_fiber, _binding, authority) = f.bind(Duration::from_millis(2));
    f.advance();
    let stop = Instant::now() + Duration::from_secs(5);
    while !authority.is_revoked() && Instant::now() < stop {
        thread::sleep(Duration::from_millis(1));
    }
    assert!(authority.is_revoked());
}

#[test]
fn close_does_not_join_a_blocked_host_clock() {
    struct BlockingClock {
        owner: thread::ThreadId,
        entered: mpsc::SyncSender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }
    impl Clock for BlockingClock {
        fn now(&self) -> u64 {
            if thread::current().id() != self.owner {
                self.entered.send(()).unwrap();
                locked(&self.release)
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
            }
            0
        }
    }
    let registry = HostRegistry::new(|| false);
    let mut engine = Engine::new(EngineConfig::default());
    let id = HostIdentity::new(&engine, "task".into(), "attempt".into(), 1).unwrap();
    let (entered, notice) = mpsc::sync_channel(1);
    let (signal, release) = mpsc::channel();
    let clock = BlockingClock {
        owner: thread::current().id(),
        entered,
        release: Mutex::new(release),
    };
    let a = HostAuthority::new(
        id,
        "trace".into(),
        BTreeSet::new(),
        1,
        Duration::from_millis(1),
        Arc::new(clock),
    )
    .unwrap();
    let fiber = engine.start("42").unwrap();
    let _binding = registry.bind(&fiber, a.clone()).unwrap();
    notice.recv_timeout(Duration::from_secs(5)).unwrap();
    registry.close();
    assert!(!registry.await_deadline_termination(Duration::from_millis(1)));
    signal.send(()).unwrap();
    assert!(registry.await_deadline_termination(Duration::from_secs(5)));
    assert!(!a.is_revoked());
}
