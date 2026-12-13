use super::*;
use crate::{FileHandle, FileOptions, FileResult, FileSystem, HostOutcome, NativeFunction, Root};
use alloc::{boxed::Box, collections::BTreeMap, vec};
use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[test]
fn interaction_cancellation_identity_survives_preview_start_and_recovery() {
    let mut engine = Engine::default();
    let session = engine.interaction().unwrap();
    let token = session.cancellation().unwrap();
    let flag = token.shared_flag();
    token.cancel();
    assert_eq!(
        session.inspect_input("preview", "42").unwrap(),
        crate::InputStatus::Complete
    );
    assert!(!token.is_cancelled());
    assert!(Arc::ptr_eq(
        &flag,
        &session.cancellation().unwrap().shared_flag()
    ));
    session.start("loop", "(let loop () (loop))").unwrap();
    assert!(Arc::ptr_eq(
        &flag,
        &session.cancellation().unwrap().shared_flag()
    ));
    token.cancel();
    assert_eq!(session.pump(4096).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(session.evaluate("recovery", "42").unwrap().values, ["42"]);
    assert!(!token.is_cancelled());
    assert!(Arc::ptr_eq(
        &flag,
        &session.cancellation().unwrap().shared_flag()
    ));
    engine.close().unwrap();
}

struct Files(Arc<AtomicUsize>);
struct Handle(Arc<AtomicUsize>);
impl Drop for Handle {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
impl FileHandle for Handle {
    fn read(&mut self, _: &mut [u8]) -> FileResult<usize> {
        Ok(0)
    }
    fn write(&mut self, bytes: &[u8]) -> FileResult<usize> {
        Ok(bytes.len())
    }
    fn position(&mut self) -> FileResult<u64> {
        Ok(0)
    }
    fn seek(&mut self, _: u64) -> FileResult<()> {
        Ok(())
    }
}
impl FileSystem for Files {
    fn open(&self, _: &str, _: FileOptions) -> FileResult<Box<dyn FileHandle>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Handle(self.0.clone())))
    }
    fn exists(&self, _: &str) -> FileResult<bool> {
        Ok(false)
    }
    fn delete(&self, _: &str) -> FileResult<()> {
        Ok(())
    }
}
#[test]
fn engine_close_and_fatal_cleanup_retire_owned_files_and_operations() {
    for fatal in [false, true] {
        let live = Arc::<AtomicUsize>::default();
        let cancels = Arc::<AtomicUsize>::default();
        let closes = Arc::<AtomicUsize>::default();
        let captured: Arc<Mutex<Option<Root>>> = Arc::default();
        let pending: Arc<Mutex<Option<PendingToken>>> = Arc::default();
        let payload = Arc::new(String::from("fatal cleanup"));
        let (c, d, port, operation, original) = (
            cancels.clone(),
            closes.clone(),
            captured.clone(),
            pending.clone(),
            payload.clone(),
        );
        let function = NativeFunction::asynchronous(1, 1, move |context, arguments| {
            *port.lock().unwrap() = Some(arguments[0].clone());
            let (c, d, original) = (c.clone(), d.clone(), original.clone());
            let token = context.pending(
                Duration::from_secs(5),
                move || {
                    c.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
                move || {
                    d.fetch_add(1, Ordering::SeqCst);
                    if fatal {
                        std::panic::panic_any(original);
                    }
                    Ok(())
                },
            )?;
            *operation.lock().unwrap() = Some(token.clone());
            Ok(HostOutcome::Pending(token))
        })
        .unwrap();
        let library = NativeLibrary::new(
            "parrot async",
            vec![1],
            BTreeMap::from([("wait-value".into(), function)]),
        )
        .unwrap();
        let mut engine = Engine::new(EngineConfig {
            filesystem: Some(Arc::new(Files(live.clone())).into()),
            native_libraries: vec![library],
            ..Default::default()
        });
        let fiber = engine.start("(import (rnrs) (parrot async)) (define p (open-file-output-port \"owned.bin\")) (put-u8 p 7) (guard (e (else 'caught)) (wait-value p))").unwrap();
        for _ in 0..10_000 {
            if fiber.run_slice(128).unwrap() == FiberState::Waiting {
                break;
            }
            assert!(!fiber.is_terminal());
        }
        assert_eq!(fiber.state(), FiberState::Waiting);
        assert_eq!(live.load(Ordering::SeqCst), 1);
        let token = pending.lock().unwrap().clone().unwrap();
        if fatal {
            assert!(token.succeed(vec![crate::Datum::Boolean(true)]).unwrap());
            let failure = fiber.run_slice(10000).unwrap_err();
            assert_eq!(failure.kind, ErrorKind::Fatal);
            assert_eq!(fiber.state(), FiberState::Failed);
            assert!(crate::ErrorCause::ptr_eq(
                failure.cause.as_ref().unwrap(),
                fiber.result().unwrap_err().cause.as_ref().unwrap()
            ));
            let cleanup = fiber.cleanup_failures();
            assert_eq!(cleanup.len(), 1);
            assert!(crate::ErrorCause::ptr_eq(
                failure.cause.as_ref().unwrap(),
                cleanup[0].cause.as_ref().unwrap()
            ));
            failure
                .cause
                .as_ref()
                .unwrap()
                .downcast_ref::<crate::FatalPanic>()
                .unwrap()
                .with_payload::<Arc<String>, _>(|found| {
                    assert!(Arc::ptr_eq(found.unwrap(), &payload))
                });
            assert_eq!(cancels.load(Ordering::SeqCst), 0);
        } else {
            engine.close().unwrap();
            engine.close().unwrap();
            assert_eq!(fiber.state(), FiberState::Cancelled);
            assert_eq!(cancels.load(Ordering::SeqCst), 1);
            assert_eq!(engine.start("42").err().unwrap().kind, ErrorKind::State);
        }
        assert_eq!(closes.load(Ordering::SeqCst), 1);
        assert_eq!(live.load(Ordering::SeqCst), 0);
        let mut state = fiber.execution.borrow_mut();
        state.vm.cancellation = Cancellation::default();
        let root = captured.lock().unwrap().clone().unwrap();
        let procedure = state.vm.standard_procedure("put-u8").unwrap();
        let procedure = state.vm.roots.keep(procedure).unwrap();
        let byte = state
            .vm
            .import_value(&crate::Datum::Number(crate::Number::integer(8)), false)
            .unwrap();
        let error = state.vm.call_value(&procedure, &[root, byte]).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Io);
    }
}

fn waiting_engine() -> (Engine, Fiber, PendingToken) {
    let (sent, received) = std::sync::mpsc::sync_channel(1);
    let function = NativeFunction::asynchronous(0, 0, move |context, _| {
        let token = context.pending(Duration::from_secs(30), || Ok(()), || Ok(()))?;
        sent.send(token.clone()).unwrap();
        Ok(HostOutcome::Pending(token))
    })
    .unwrap();
    let mut engine = Engine::new(EngineConfig {
        native_libraries: vec![
            NativeLibrary::new(
                "test wake",
                vec![1],
                BTreeMap::from([("wait".into(), function)]),
            )
            .unwrap(),
        ],
        ..Default::default()
    });
    let fiber = engine.start("(import (rnrs) (test wake)) (wait)").unwrap();
    for _ in 0..10_000 {
        if fiber.run_slice(128).unwrap() == FiberState::Waiting {
            break;
        }
        assert!(!fiber.is_terminal());
    }
    assert_eq!(fiber.state(), FiberState::Waiting);
    let token = received.recv_timeout(Duration::from_secs(5)).unwrap();
    (engine, fiber, token)
}

#[test]
fn event_wake_observes_completion_without_periodic_polling() {
    let (mut engine, fiber, token) = waiting_engine();
    let before = engine.wake.waits();
    let callback = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        assert!(token.succeed(vec![crate::Datum::Boolean(true)]).unwrap());
    });
    assert!(engine.await_work(Duration::from_secs(2)).unwrap());
    assert!(engine.wake.waits() - before <= 1);
    assert_eq!(fiber.state(), FiberState::Waiting);
    callback.join().unwrap();
    engine.close().unwrap();
}

#[test]
fn event_wake_observes_cancellation_interrupt_and_late_raw_flag_exposure() {
    for mode in 0..4 {
        let (mut engine, fiber, token) = waiting_engine();
        let cancellation = fiber.cancellation();
        let interrupt = crate::ThreadInterrupt::current();
        let signal = interrupt.clone();
        let before = engine.wake.waits();
        let callback = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            match mode {
                0 => cancellation.cancel(),
                1 => signal.interrupt(),
                2 => cancellation.shared_flag().store(true, Ordering::Release),
                _ => cancellation.signal_handle().request(),
            }
        });
        let outcome = engine.await_work(Duration::from_secs(2));
        if mode == 1 {
            assert_eq!(outcome.unwrap_err().kind, ErrorKind::Interrupted);
            assert!(!interrupt.is_interrupted());
            assert!(!fiber.cancellation().is_cancelled());
        } else {
            assert!(outcome.unwrap());
            assert!(fiber.cancellation().is_cancelled());
        }
        if mode < 2 {
            assert!(engine.wake.waits() - before <= 1);
        }
        assert_eq!(token.state(), crate::PendingState::Pending);
        callback.join().unwrap();
        engine.close().unwrap();
    }
}

#[test]
fn interaction_signal_handle_survives_owner_submission_reset() {
    let mut engine = Engine::default();
    let session = engine.interaction().unwrap();
    let cancellation = session.cancellation().unwrap();
    let signal = cancellation.signal_handle();
    for _ in 0..3 {
        signal.request();
        assert_eq!(
            session.inspect_input("preview", "42").unwrap(),
            crate::InputStatus::Complete
        );
        assert!(!cancellation.is_cancelled());
        session.start("loop", "(let loop () (loop))").unwrap();
        signal.request();
        let error = session.pump(128).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
    }
    engine.close().unwrap();
}
