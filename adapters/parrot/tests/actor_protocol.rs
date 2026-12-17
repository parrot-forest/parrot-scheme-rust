use parrot::thread::{ThreadActorRef, ThreadActorSystem};
use parrot_api::{actor::EmptyConfig, address::ActorRefExt};
use parrot_scheme_parrot_adapter::{Command, Failure, Reply, SchemeActor, Status};
use parrot_scheme_rust::{
    Clock, Datum, Error, ErrorKind, HostOutcome, HostType, Limits, NativeFunction, NativeLibrary,
    Number, PendingState, PendingToken, Root, Vm,
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

type Address = ThreadActorRef<SchemeActor>;

async fn request(actor: &Address, command: Command) -> Reply {
    tokio::time::timeout(Duration::from_secs(5), ActorRefExt::ask(actor, command))
        .await
        .unwrap()
        .unwrap()
}
async fn drive(actor: &Address, mut reply: Reply) -> Reply {
    for _ in 0..10_000 {
        if reply.status != Status::Ready {
            return reply;
        }
        reply = request(
            actor,
            Command::Resume {
                generation: reply.generation,
            },
        )
        .await;
    }
    panic!("actor did not finish within the dispatch bound")
}
async fn spawn(vm: Vm) -> (Arc<ThreadActorSystem>, Address) {
    let system = ThreadActorSystem::shared(Default::default());
    let actor = system
        .spawn_root_typed_thread(SchemeActor::from_vm(vm, 128).unwrap(), EmptyConfig)
        .await
        .unwrap();
    (system, actor)
}
fn program(generation: u64, source: &str) -> Command {
    Command::Execute {
        generation,
        name: format!("actor-{generation}.ss"),
        source: source.into(),
    }
}

#[test]
fn bounded_actor_configuration() {
    for slice in [0, 1_000_001] {
        assert!(SchemeActor::from_vm(Vm::default(), slice).is_err());
    }
    let mut active = Vm::default();
    active.start("42").unwrap();
    assert!(SchemeActor::from_vm(active, 128).is_err());
}

struct Resource(Arc<AtomicUsize>);
impl Drop for Resource {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
#[derive(Debug)]
struct RootCause {
    _root: Root,
}
impl std::fmt::Display for RootCause {
    fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        panic!("host error formatter must not execute across the message boundary")
    }
}
impl std::error::Error for RootCause {}

#[test]
fn error_snapshot_releases_roots_and_host_causes_recursively() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let mut vm = Vm::default();
    let kind = HostType::new("test.resource").unwrap();
    let root = vm
        .import_reference(kind.wrap(Resource(dropped.clone())).unwrap())
        .unwrap();
    let mut error = Error::host(RootCause {
        _root: root.clone(),
    });
    error.kind = ErrorKind::Uncaught;
    error.message = "raised resource".into();
    error.condition = Some(Box::new(root.clone()));
    error.raised = Some(Box::new(Datum::symbol("detached")));
    let mut cleanup = Error::new(ErrorKind::Io, "cleanup");
    cleanup.condition = Some(Box::new(root));
    error.suppressed.push(cleanup);
    let snapshot = Failure::from(error);
    vm.collect_garbage();
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    assert_eq!(snapshot.message, "raised resource");
    assert!(snapshot.has_host_cause);
    assert_eq!(snapshot.raised, Some(Datum::symbol("detached")));
    assert_eq!(snapshot.suppressed[0].message, "cleanup");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn held_failure_reply_does_not_keep_the_actor_heap_alive() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let counter = dropped.clone();
    let kind = HostType::new("test.resource").unwrap();
    let mut vm = Vm::new(Limits {
        gc_interval: 1,
        ..Default::default()
    })
    .unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "host resource",
            vec![1],
            BTreeMap::from([(
                "make-object".into(),
                NativeFunction::new(0, 0, move |context, _| {
                    Ok(vec![
                        context.import_reference(kind.wrap(Resource(counter.clone()))?)?,
                    ])
                })
                .unwrap(),
            )]),
        )
        .unwrap(),
    )
    .unwrap();
    let (system, actor) = spawn(vm).await;
    let failure = drive(
        &actor,
        request(
            &actor,
            program(1, "(import (rnrs) (host resource)) (raise (make-object))"),
        )
        .await,
    )
    .await;
    assert_eq!(failure.status, Status::Failed);
    assert_eq!(failure.error.as_ref().unwrap().kind, ErrorKind::Uncaught);
    let next = drive(&actor, request(&actor, program(2, "(cons 1 2) 42")).await).await;
    assert_eq!(next.values, ["42"]);
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    assert!(
        failure
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("test.resource")
    );
    request(&actor, Command::Stop { generation: 2 }).await;
    system.shutdown_internal().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_actor_slices_generation_values_and_source_failures() {
    let (system, actor) = spawn(Vm::default()).await;
    let first = request(
        &actor,
        program(
            1,
            "(let loop ((n 1000) (s 0)) (if (= n 0) (values s 'done) (loop (- n 1) (+ s n))))",
        ),
    )
    .await;
    assert_eq!(first.status, Status::Ready);
    assert_eq!(request(&actor, program(2, "0")).await.status, Status::Busy);
    assert_eq!(
        request(&actor, Command::Resume { generation: 0 })
            .await
            .status,
        Status::Stale
    );
    let result = drive(&actor, first).await;
    assert_eq!(result.status, Status::Succeeded);
    assert_eq!(result.values, ["500500", "done"]);
    let failure = drive(&actor, request(&actor, program(2, "(car 1)")).await).await;
    assert_eq!(failure.status, Status::Failed);
    assert_eq!(failure.error.unwrap().span.unwrap().name, "actor-2.ss");
    let result = drive(
        &actor,
        request(&actor, program(3, "(display \"ok\") (values 41 42)")).await,
    )
    .await;
    assert_eq!(result.values, ["41", "42"]);
    assert_eq!(result.output, "ok");
    assert_eq!(request(&actor, program(3, "0")).await.status, Status::Stale);
    assert_eq!(
        request(&actor, Command::Stop { generation: 3 })
            .await
            .status,
        Status::Stopped
    );
    assert_eq!(
        request(&actor, program(4, "0")).await.status,
        Status::Stopped
    );
    system.shutdown_internal().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_and_queued_old_resume_do_not_touch_next_generation() {
    let (system, actor) = spawn(Vm::default()).await;
    assert_eq!(
        request(&actor, program(1, "(let loop () (loop))"))
            .await
            .status,
        Status::Ready
    );
    assert_eq!(
        request(&actor, Command::Cancel { generation: 1 })
            .await
            .status,
        Status::Cancelled
    );
    let next = request(&actor, program(2, "(+ 40 2)")).await;
    assert_eq!(
        request(&actor, Command::Cancel { generation: 1 })
            .await
            .status,
        Status::Stale
    );
    assert_eq!(
        request(&actor, Command::Resume { generation: 1 })
            .await
            .status,
        Status::Stale
    );
    assert_eq!(drive(&actor, next).await.values, ["42"]);
    request(&actor, Command::Stop { generation: 2 }).await;
    system.shutdown_internal().await.unwrap();
}

fn async_vm(timeout: Duration) -> (Vm, mpsc::Receiver<PendingToken>, Arc<AtomicUsize>) {
    async_vm_with_close(timeout, || Ok(()))
}

fn async_vm_with_close(
    timeout: Duration,
    close: impl Fn() -> parrot_scheme_rust::Result<()> + Clone + Send + Sync + 'static,
) -> (Vm, mpsc::Receiver<PendingToken>, Arc<AtomicUsize>) {
    let (sender, tokens) = mpsc::channel();
    let closes = Arc::new(AtomicUsize::new(0));
    let observed = closes.clone();
    let function = NativeFunction::asynchronous(0, 0, move |context, _| {
        let observed = observed.clone();
        let close = close.clone();
        let token = context.pending(
            timeout,
            || Ok(()),
            move || {
                observed.fetch_add(1, Ordering::SeqCst);
                close()
            },
        )?;
        sender.send(token.clone()).unwrap();
        Ok(HostOutcome::Pending(token))
    })
    .unwrap();
    let mut vm = Vm::default();
    vm.add_native_library(
        NativeLibrary::new(
            "parrot await",
            vec![1],
            BTreeMap::from([("await".into(), function)]),
        )
        .unwrap(),
    )
    .unwrap();
    (vm, tokens, closes)
}
const AWAIT: &str = "(import (rnrs) (parrot await)) (+ 1 (await))";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_completion_and_cancel_agree_on_one_terminal_reply() {
    let (vm, tokens, closes) = async_vm(Duration::from_secs(30));
    let (system, actor) = spawn(vm).await;
    for generation in 1..=128 {
        let waiting = drive(&actor, request(&actor, program(generation, AWAIT)).await).await;
        assert_eq!(waiting.status, Status::Waiting);
        let token = tokens.recv_timeout(Duration::from_secs(1)).unwrap();
        let barrier = Arc::new(tokio::sync::Barrier::new(2));
        let callback = tokio::spawn({
            let actor = actor.clone();
            let barrier = barrier.clone();
            let token = token.clone();
            async move {
                barrier.wait().await;
                let accepted = token
                    .succeed(vec![Datum::Number(Number::integer(41))])
                    .unwrap();
                let reply = drive(
                    &actor,
                    request(&actor, Command::Resume { generation }).await,
                )
                .await;
                (accepted, reply)
            }
        });
        barrier.wait().await;
        let cancelled = request(&actor, Command::Cancel { generation }).await;
        let (accepted, completed) = callback.await.unwrap();
        let repeated = request(&actor, Command::Resume { generation }).await;
        for reply in [&completed, &cancelled, &repeated] {
            assert_eq!(
                (reply.generation, reply.status),
                (generation, repeated.status)
            );
            match reply.status {
                Status::Succeeded => {
                    assert!(accepted);
                    assert_eq!(reply.values, ["42"]);
                }
                Status::Cancelled => {
                    assert_eq!(reply.error.as_ref().unwrap().kind, ErrorKind::Cancelled)
                }
                status => panic!("unexpected terminal status {status:?}"),
            }
        }
        assert_eq!(closes.load(Ordering::SeqCst) as u64, generation);
        assert!(!token.succeed(vec![]).unwrap());
    }
    assert_eq!(
        drive(&actor, request(&actor, program(129, "42")).await)
            .await
            .values,
        ["42"]
    );
    system.shutdown_internal().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cleanup_error_survives_actor_cancel_resume_and_stop() {
    let (vm, tokens, closes) = async_vm_with_close(Duration::from_secs(30), || {
        Err(Error::new(ErrorKind::Io, "driver close failed"))
    });
    let (system, actor) = spawn(vm).await;
    for generation in 1..=3 {
        let waiting = drive(&actor, request(&actor, program(generation, AWAIT)).await).await;
        assert_eq!(waiting.status, Status::Waiting);
        let token = tokens.recv_timeout(Duration::from_secs(1)).unwrap();
        let command = match generation {
            1 => Command::Cancel { generation },
            2 => {
                assert!(
                    token
                        .succeed(vec![Datum::Number(Number::integer(41))])
                        .unwrap()
                );
                Command::Resume { generation }
            }
            _ => Command::Stop { generation },
        };
        let reply = request(&actor, command).await;
        assert_eq!(reply.status, Status::Failed);
        let error = reply.error.unwrap();
        let cleanup = if generation == 2 {
            &error
        } else {
            assert_eq!(error.kind, ErrorKind::Cancelled);
            assert_eq!(error.suppressed.len(), 1);
            &error.suppressed[0]
        };
        assert_eq!(cleanup.kind, ErrorKind::Host);
        assert_eq!(cleanup.suppressed.len(), 1);
        assert_eq!(cleanup.suppressed[0].kind, ErrorKind::Io);
        assert_eq!(cleanup.suppressed[0].message, "driver close failed");
        assert_eq!(closes.load(Ordering::SeqCst) as u64, generation);
        assert!(!token.succeed(vec![]).unwrap());
        assert_eq!(
            request(&actor, Command::Resume { generation }).await.status,
            Status::Failed
        );
    }
    assert_eq!(
        request(&actor, program(4, "42")).await.status,
        Status::Stopped
    );
    system.shutdown_internal().await.unwrap();
    assert_eq!(closes.load(Ordering::SeqCst), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn generations_retire_callbacks_once_across_repeated_cancel_and_success() {
    let duration = std::env::var("PARROT_SCHEME_ACTOR_SOAK_SECONDS")
        .map(|s| Duration::from_secs(s.parse().expect("integer soak duration")))
        .unwrap_or(Duration::ZERO);
    let (vm, tokens, closes) = async_vm(Duration::from_secs(60));
    let (system, actor) = spawn(vm).await;
    let started = std::time::Instant::now();
    let mut generation = 0;
    let mut slowest_cancel = Duration::ZERO;
    let mut last_token: Option<PendingToken> = None;
    while generation < 128 || started.elapsed() < duration {
        generation += 1;
        let waiting = drive(&actor, request(&actor, program(generation, AWAIT)).await).await;
        assert_eq!(
            (waiting.generation, waiting.status),
            (generation, Status::Waiting)
        );
        let token = tokens.recv_timeout(Duration::from_secs(1)).unwrap();
        if let Some(retired) = last_token.take() {
            assert!(!retired.succeed(vec![Datum::Boolean(true)]).unwrap());
            assert_eq!(
                request(
                    &actor,
                    Command::Resume {
                        generation: generation - 1
                    }
                )
                .await
                .status,
                Status::Stale
            );
        }
        if generation % 2 == 1 {
            let cancelling = std::time::Instant::now();
            let cancelled = request(&actor, Command::Cancel { generation }).await;
            slowest_cancel = slowest_cancel.max(cancelling.elapsed());
            assert_eq!(cancelled.status, Status::Cancelled);
            assert_eq!(cancelled.error.unwrap().kind, ErrorKind::Cancelled);
            assert_eq!(token.state(), PendingState::Cancelled);
        } else {
            assert!(
                token
                    .succeed(vec![Datum::Number(Number::integer(41))])
                    .unwrap()
            );
            let done = drive(
                &actor,
                request(&actor, Command::Resume { generation }).await,
            )
            .await;
            assert_eq!(done.status, Status::Succeeded);
            assert_eq!(done.values, ["42"]);
        }
        assert_eq!(closes.load(Ordering::SeqCst) as u64, generation);
        last_token = Some(token);
    }
    assert_eq!(
        request(&actor, Command::Stop { generation }).await.status,
        Status::Stopped
    );
    system.shutdown_internal().await.unwrap();
    assert!(!last_token.unwrap().succeed(vec![]).unwrap());
    assert_eq!(closes.load(Ordering::SeqCst) as u64, generation);
    println!(
        "actor_generations={generation} closed={generation} elapsed_ms={} max_cancel_us={}",
        started.elapsed().as_millis(),
        slowest_cancel.as_micros()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn asynchronous_resume_stop_and_late_callback_use_real_actor() {
    let (vm, tokens, closes) = async_vm(Duration::from_secs(5));
    let (system, actor) = spawn(vm).await;
    let waiting = drive(&actor, request(&actor, program(1, AWAIT)).await).await;
    assert_eq!(waiting.status, Status::Waiting);
    let token = tokens.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(
        token
            .succeed(vec![Datum::Number(Number::integer(41))])
            .unwrap()
    );
    let result = drive(
        &actor,
        request(&actor, Command::Resume { generation: 1 }).await,
    )
    .await;
    assert_eq!(result.values, ["42"]);
    assert_eq!(closes.load(Ordering::SeqCst), 1);
    assert_eq!(
        drive(&actor, request(&actor, program(2, AWAIT)).await)
            .await
            .status,
        Status::Waiting
    );
    let late = tokens.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(
        request(&actor, Command::Stop { generation: 2 })
            .await
            .status,
        Status::Stopped
    );
    assert_eq!(closes.load(Ordering::SeqCst), 2);
    assert!(!late.succeed(vec![Datum::Boolean(true); 4097]).unwrap());
    assert_eq!(late.state(), PendingState::Cancelled);
    assert_eq!(
        request(&actor, Command::Resume { generation: 1 })
            .await
            .status,
        Status::Stale
    );
    assert_eq!(
        request(&actor, Command::Resume { generation: 2 })
            .await
            .status,
        Status::Stopped
    );
    system.shutdown_internal().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn asynchronous_deadline_retires_then_allows_next_generation() {
    struct ManualClock(AtomicU64);
    impl Clock for ManualClock {
        fn now(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }
    let clock = Arc::new(ManualClock(AtomicU64::new(0)));
    let (mut vm, tokens, closes) = async_vm(Duration::from_nanos(100));
    vm.set_clock(clock.clone()).unwrap();
    let (system, actor) = spawn(vm).await;
    assert_eq!(
        drive(&actor, request(&actor, program(1, AWAIT)).await)
            .await
            .status,
        Status::Waiting
    );
    let token = tokens.recv_timeout(Duration::from_secs(1)).unwrap();
    clock.0.store(100, Ordering::SeqCst);
    let failed = drive(
        &actor,
        request(&actor, Command::Resume { generation: 1 }).await,
    )
    .await;
    assert_eq!(failed.status, Status::Failed);
    assert_eq!(token.state(), PendingState::TimedOut);
    assert_eq!(closes.load(Ordering::SeqCst), 1);
    assert!(!token.succeed(vec![Datum::Boolean(true)]).unwrap());
    assert_eq!(
        drive(&actor, request(&actor, program(2, "42")).await)
            .await
            .values,
        ["42"]
    );
    request(&actor, Command::Stop { generation: 2 }).await;
    system.shutdown_internal().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn framework_shutdown_retires_a_waiting_vm_without_a_stop_message() {
    let (vm, tokens, closes) = async_vm(Duration::from_secs(5));
    let (system, actor) = spawn(vm).await;
    assert_eq!(
        drive(&actor, request(&actor, program(1, AWAIT)).await)
            .await
            .status,
        Status::Waiting
    );
    let token = tokens.recv_timeout(Duration::from_secs(1)).unwrap();
    system.shutdown_internal().await.unwrap();
    assert_eq!(closes.load(Ordering::SeqCst), 1);
    assert!(!token.succeed(vec![Datum::Boolean(true)]).unwrap());
    assert_eq!(token.state(), PendingState::Cancelled);
}
