include!("managed.rs");

use parrot_scheme_rust::NativeFunction;
use std::sync::{Barrier, OnceLock};
use std::thread;

fn registry() -> Arc<HostRegistry> {
    Arc::new(HostRegistry::with_manual_deadlines(|| false))
}

fn library(name: &str, function: NativeFunction) -> NativeLibrary {
    NativeLibrary::new(name, vec![1], [("read-value".into(), function)].into()).unwrap()
}

fn running(libraries: Vec<NativeLibrary>) -> SchemeExecutor {
    SchemeExecutor::new(config(libraries), 16, 4, 4096).unwrap()
}

fn assert_cancelled(execution: &HostExecution) {
    assert!(matches!(
        failure(execution).kind,
        ErrorKind::Cancelled | ErrorKind::HostPermission
    ));
}

#[test]
fn cancellation_waits_for_owner_cleanup() {
    let r = registry();
    let (send, receive) = mpsc::channel();
    let (retiring, started) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let released = Arc::new(Mutex::new(released));
    let (cancels, closes) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (on_cancel, on_close) = (cancels.clone(), closes.clone());
    let weak = Arc::downgrade(&r);
    let function = r
        .asynchronous(spec(), move |call, _| {
            let owner = thread::current().id();
            let (count_cancel, count_close) = (on_cancel.clone(), on_close.clone());
            let (weak, retiring, released) = (weak.clone(), retiring.clone(), released.clone());
            let pending = call.pending(
                WAIT,
                move || {
                    count_cancel.fetch_add(1, SeqCst);
                    Ok(())
                },
                move || {
                    assert_eq!(thread::current().id(), owner);
                    assert!(weak.upgrade().unwrap().poll_deadlines().is_none());
                    retiring.send(()).unwrap();
                    released.lock().unwrap().recv_timeout(WAIT).unwrap();
                    count_close.fetch_add(1, SeqCst);
                    Ok(())
                },
            )?;
            send.send(pending.clone()).unwrap();
            Ok(RegisteredOutcome::Pending(pending))
        })
        .unwrap();
    let e = running(vec![library("parrot task", function)]);
    let execution = submit(&e, SOURCE, vec![enroll(&r)]).unwrap();
    let pending = receive.recv_timeout(WAIT).unwrap();
    assert!(r.poll_deadlines().is_some());
    assert!(execution.cancel().unwrap());
    assert!(r.poll_deadlines().is_none());
    assert!(execution.is_cancellation_requested());
    assert!(!execution.cancel().unwrap());
    started.recv_timeout(WAIT).unwrap();
    assert!(!execution.is_finished());
    assert!(!pending.succeed(integer(42)).unwrap());
    release.send(()).unwrap();
    assert_cancelled(&execution);
    assert_eq!(closes.load(SeqCst), 1);
    assert_eq!(cancels.load(SeqCst), 1);
    stop(&e);
}

#[test]
fn closing_running_task_retires_pending_registration() {
    let r = registry();
    let (tx, rx) = mpsc::channel();
    let e = running(vec![pending_library(&r, tx)]);
    let execution = submit(&e, SOURCE, vec![enroll(&r)]).unwrap();
    let pending = rx.recv_timeout(WAIT).unwrap();
    assert!(r.poll_deadlines().is_some());
    execution.close().unwrap();
    assert_cancelled(&execution);
    assert!(r.poll_deadlines().is_none());
    assert!(pending.is_retired());
    stop(&e);
}

#[test]
fn cancellation_blocks_until_enrollment_hands_over_the_binding() {
    let r = registry();
    let (pending, _receiver) = mpsc::channel();
    let e = running(vec![pending_library(&r, pending)]);
    let (entered, enrolling) = mpsc::channel();
    let (allow, released) = mpsc::channel();
    let released = Mutex::new(released);
    let target = r.clone();
    let execution = submit(
        &e,
        SOURCE,
        vec![factory(move |fiber| {
            entered.send(()).unwrap();
            released.lock().unwrap().recv_timeout(WAIT).unwrap();
            let binding = target.bind(fiber, authority(fiber)?)?;
            assert!(target.poll_deadlines().is_some());
            Ok(Arc::new(binding))
        })],
    )
    .unwrap();
    enrolling.recv_timeout(WAIT).unwrap();
    let (start, cancelling) = mpsc::channel();
    let (result, cancelled) = mpsc::channel();
    let handle = execution.clone();
    let worker = thread::spawn(move || {
        start.send(()).unwrap();
        result.send(handle.cancel().unwrap()).unwrap();
    });
    cancelling.recv_timeout(WAIT).unwrap();
    assert_eq!(
        cancelled.recv_timeout(Duration::from_millis(50)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    allow.send(()).unwrap();
    assert!(cancelled.recv_timeout(WAIT).unwrap());
    assert!(r.poll_deadlines().is_none());
    assert_cancelled(&execution);
    stop(&e);
    worker.join().unwrap();
}

#[test]
fn executor_shutdown_during_enrollment_prevents_user_effects() {
    let r = registry();
    let effects = Arc::new(AtomicUsize::new(0));
    let observed = effects.clone();
    let f = r
        .synchronous(spec(), move |_, cx, _| {
            observed.fetch_add(1, SeqCst);
            Ok(vec![cx.integer(42)?])
        })
        .unwrap();
    let e = running(vec![library("parrot task", f)]);
    let (entered, enrolled) = mpsc::channel();
    let (allow, released) = mpsc::channel();
    let released = Mutex::new(released);
    let target = r.clone();
    let execution = submit(
        &e,
        SOURCE,
        vec![factory(move |fiber| {
            let binding = Arc::new(target.bind(fiber, authority(fiber)?)?);
            entered.send(()).unwrap();
            released.lock().unwrap().recv_timeout(WAIT).unwrap();
            Ok(binding)
        })],
    )
    .unwrap();
    enrolled.recv_timeout(WAIT).unwrap();
    assert!(r.poll_deadlines().is_some());
    e.close();
    allow.send(()).unwrap();
    assert!(e.await_termination(WAIT).unwrap());
    let result = execution.wait(WAIT);
    assert!(matches!(result, Err(AwaitError::Cancelled)), "{result:?}");
    assert_eq!(effects.load(SeqCst), 0);
    assert!(r.poll_deadlines().is_none());
    stop(&e);
}

#[test]
fn concurrent_cancel_and_complete_retire_each_resource_once() {
    let r = registry();
    let (send, receive) = mpsc::channel();
    let closes = Arc::new(AtomicUsize::new(0));
    let on_close = closes.clone();
    let function = r
        .asynchronous(spec(), move |call, _| {
            let observed = on_close.clone();
            let pending = call.pending(
                WAIT,
                || Ok(()),
                move || {
                    observed.fetch_add(1, SeqCst);
                    Ok(())
                },
            )?;
            send.send(pending.clone()).unwrap();
            Ok(RegisteredOutcome::Pending(pending))
        })
        .unwrap();
    let e = running(vec![library("parrot task", function)]);
    for count in 1..=100 {
        let execution = submit(&e, SOURCE, vec![enroll(&r)]).unwrap();
        let pending = receive.recv_timeout(WAIT).unwrap();
        assert!(r.poll_deadlines().is_some());
        let start = Barrier::new(2);
        thread::scope(|workers| {
            let cancel = workers.spawn(|| {
                start.wait();
                execution.cancel().unwrap()
            });
            let complete = workers.spawn(|| {
                start.wait();
                pending.succeed(integer(42)).unwrap()
            });
            cancel.join().unwrap();
            complete.join().unwrap();
        });
        match execution.wait(WAIT) {
            Ok(done) => assert_eq!(done.values, ["42"]),
            Err(AwaitError::Failure(error)) => {
                assert!(matches!(
                    error.kind,
                    ErrorKind::Cancelled | ErrorKind::HostPermission
                ));
            }
            other => panic!("{other:?}"),
        }
        assert!(r.poll_deadlines().is_none());
        assert_eq!(closes.load(SeqCst), count);
        assert!(!pending.succeed(integer(0)).unwrap());
    }
    stop(&e);
}

#[test]
fn cancellation_retires_two_registries_and_preserves_shared_authority() {
    let (a, b) = (registry(), registry());
    let first_binding = Arc::new(OnceLock::<Arc<Binding>>::new());
    let shared = Arc::new(OnceLock::<parrot_scheme_rust::SharedHandle<HostAuthority>>::new());
    let captured = first_binding.clone();
    let (send, receive) = mpsc::channel();
    let f = b
        .asynchronous(spec(), move |call, _| {
            assert_eq!(
                captured.get().unwrap().execution_identity(),
                &call.invocation.execution
            );
            let pending = call.pending(WAIT, || Ok(()), || Ok(()))?;
            send.send(pending.clone()).unwrap();
            Ok(RegisteredOutcome::Pending(pending))
        })
        .unwrap();
    let e = running(vec![
        constant_library(&a, "parrot task", 1),
        library("parrot other", f),
    ]);
    let (first, second) = (a.clone(), b.clone());
    let (grant_a, grant_b) = (shared.clone(), shared.clone());
    let execution = submit(&e, "(import (rnrs) (parrot task) (rename (parrot other) (read-value other-value))) (read-value) (other-value)", vec![
        factory(move |fiber| {
            let grant = authority(fiber)?;
            let binding = Arc::new(first.bind(fiber, grant.clone())?);
            assert!(grant_a.set(grant).is_ok());
            assert!(first_binding.set(binding.clone()).is_ok());
            Ok(binding)
        }),
        factory(move |fiber| second.bind(fiber, grant_b.get().unwrap().clone()).map(Arc::new)),
    ]).unwrap();
    let pending = receive.recv_timeout(WAIT).unwrap();
    assert!(a.poll_deadlines().is_some() && b.poll_deadlines().is_some());
    assert!(execution.cancel().unwrap());
    assert_cancelled(&execution);
    assert!(a.poll_deadlines().is_none());
    assert!(b.poll_deadlines().is_none());
    assert!(!shared.get().unwrap().is_revoked());
    assert!(!pending.succeed(integer(42)).unwrap());
    stop(&e);
}
