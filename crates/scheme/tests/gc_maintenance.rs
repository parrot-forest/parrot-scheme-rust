use core::num::NonZeroUsize;
#[cfg(feature = "std")]
use parrot_scheme_rust::{Engine, FiberState};
use parrot_scheme_rust::{ErrorKind, Vm};

#[cfg(feature = "std")]
#[test]
fn terminal_fiber_maintenance_preserves_failure_and_cancellation() {
    for cancelled in [false, true] {
        let mut engine = Engine::default();
        let fiber = engine
            .start(if cancelled {
                "(let loop () (loop))"
            } else {
                "(error 'fault \"expected\")"
            })
            .unwrap();
        if cancelled {
            fiber.cancel();
        }
        let error = loop {
            match fiber.run_slice(1) {
                Err(error) => break error,
                Ok(state) => assert!(!state.is_terminal()),
            }
        };
        let state = if cancelled {
            FiberState::Cancelled
        } else {
            FiberState::Failed
        };
        assert_eq!(fiber.state(), state);
        let instructions = fiber.statistics().instructions;
        let mut done = false;
        for _ in 0..100_000 {
            if fiber
                .collect_garbage_slice(NonZeroUsize::MIN)
                .unwrap()
                .is_ready()
            {
                done = true;
                break;
            }
            assert_eq!(fiber.state(), state);
        }
        assert!(done);
        assert_eq!(fiber.result().unwrap_err().kind, error.kind);
        assert_eq!(fiber.result().unwrap_err().message, error.message);
        assert_eq!(fiber.statistics().instructions, instructions);
        fiber.close().unwrap();
    }
}

#[cfg(feature = "std")]
#[test]
fn interaction_maintenance_preserves_result_then_allows_next_submission() {
    let mut engine = Engine::default();
    let session = engine.interaction().unwrap();
    session.evaluate("setup.ss", "(define kept 42)").unwrap();
    let error = session
        .evaluate("error.ss", "(error 'fault \"expected\")")
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Uncaught);
    let mut done = false;
    for _ in 0..100_000 {
        if session
            .collect_garbage_slice(NonZeroUsize::MIN)
            .unwrap()
            .is_ready()
        {
            done = true;
            break;
        }
        assert_eq!(session.state().unwrap(), FiberState::Failed);
    }
    assert!(done);
    assert_eq!(session.result().unwrap_err().message, error.message);
    assert_eq!(session.evaluate("retry.ss", "kept").unwrap().values, ["42"]);
    session.close().unwrap();
}

#[test]
fn vm_maintenance_after_cancellation_runs_without_an_executor() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept (vector 42))").unwrap();
    vm.start("(let loop () (loop))").unwrap();
    vm.cancel();
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
    assert!(vm.has_deferred_collection());
    let instructions = vm.statistics().instructions;
    let mut done = false;
    for _ in 0..100_000 {
        if vm
            .collect_garbage_slice(NonZeroUsize::MIN)
            .unwrap()
            .is_ready()
        {
            done = true;
            break;
        }
    }
    assert!(done);
    assert!(!vm.has_deferred_collection());
    assert!(!vm.is_running());
    assert_eq!(vm.statistics().instructions, instructions);
    assert_eq!(vm.eval("(vector-ref kept 0)").unwrap().values, ["42"]);
}
