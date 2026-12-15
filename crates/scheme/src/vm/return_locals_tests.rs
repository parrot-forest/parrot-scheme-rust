use super::*;
use triomphe::Arc;

fn ready() -> Vm {
    let mut vm = Vm::new(Limits {
        heap_bytes: 16 << 20,
        ..Default::default()
    })
    .unwrap();
    vm.start("42").unwrap();
    vm.drain_execution_retirement(None).unwrap();
    vm
}
fn wind(marker: &Arc<str>) -> Dynamic {
    Dynamic {
        id: 10,
        kind: DynamicKind::Wind {
            before: Value::Primitive("values"),
            after: Value::Primitive("values"),
            handlers: (0..4096)
                .map(|id| Dynamic {
                    id,
                    kind: DynamicKind::Handler(Value::Symbol(marker.clone().into())),
                })
                .collect(),
        },
    }
}
fn target(marker: &Arc<str>) -> Continuation {
    Continuation {
        frames: vec![Frame::Preserve(vec![
            Value::Symbol(marker.clone().into());
            4096
        ])],
        dynamic: Vec::new(),
        activation: 0,
    }
}
fn drain(vm: &mut Vm, marker: &Arc<str>) {
    let instructions = vm.stats.instructions;
    for _ in 0..100000 {
        let before = Arc::strong_count(marker);
        let done = vm.advance_execution_retirement(None).unwrap();
        assert!(before - Arc::strong_count(marker) <= 64);
        assert_eq!(instructions, vm.stats.instructions);
        if done {
            return;
        }
    }
    panic!("return retirement stalled");
}
fn recover(vm: &mut Vm) {
    vm.drain_execution_retirement(None).unwrap();
    vm.attach_budget(None);
    vm.limits = Limits::default();
    vm.cancellation = crate::Cancellation::default();
    vm.clear_frames();
    vm.retire_reset_control_values();
    vm.drain_execution_retirement(None).unwrap();
    // Direct internal calls do not end the public running session themselves.
    // Finish that session through the real cancellation/error boundary.
    vm.cancel();
    assert_eq!(vm.run_slice(1).err().unwrap().kind, ErrorKind::Cancelled);
    assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
}
fn exhausted() -> crate::resources::ResourceBudget {
    let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
        allocation_bytes: 1,
        source_bytes: 0,
        snapshot_bytes: 0,
        ..Default::default()
    })
    .unwrap();
    budget.allocate(1).unwrap();
    budget
}

#[test]
fn return_locals_ignored_transfer_hook_values_are_retired() {
    let mut vm = ready();
    let marker = Arc::<str>::from("ignored-hook-values");
    vm.control.frames = vec![Frame::Transfer {
        target: Box::new(Continuation {
            frames: Vec::new(),
            dynamic: Vec::new(),
            activation: 0,
        }),
        values: vec![Value::Boolean(true)],
        entering: None,
    }];
    let values = vec![Value::Symbol(marker.clone().into()); 4096];
    let before = Arc::strong_count(&marker);
    vm.deliver(values).unwrap();
    assert_eq!(Arc::strong_count(&marker), before);
    assert!(vm.control.delivery_pending);
    assert_eq!(vm.control.result.as_ref().unwrap(), &[Value::Boolean(true)]);
    drain(&mut vm, &marker);
    assert_eq!(Arc::strong_count(&marker), 1);
    recover(&mut vm);
}

#[test]
fn return_locals_wind_enter_type_and_copy_budget_failures_keep_both_inputs() {
    for valid in [false, true] {
        let mut vm = ready();
        let marker = Arc::<str>::from("wind-enter-locals");
        vm.control.frames = vec![Frame::WindEnter(
            wind(&marker),
            if valid {
                Value::Primitive("values")
            } else {
                Value::Boolean(false)
            },
        )];
        let values = vec![Value::Symbol(marker.clone().into()); 4096];
        if valid {
            vm.attach_budget(Some(exhausted()));
        }
        let before = Arc::strong_count(&marker);
        let error = vm.deliver(values).unwrap_err();
        assert_eq!(
            error.kind,
            if valid {
                ErrorKind::Resource
            } else {
                ErrorKind::Type
            }
        );
        assert_eq!(Arc::strong_count(&marker), before);
        drain(&mut vm, &marker);
        assert_eq!(Arc::strong_count(&marker), 1);
        recover(&mut vm);
    }
}

#[test]
fn return_locals_noncontinuable_condition_failure_keeps_dynamic_and_values() {
    let mut vm = ready();
    let marker = Arc::<str>::from("non-continuable-locals");
    vm.control.frames = vec![Frame::Raised {
        dynamic: vec![wind(&marker)],
        continuable: false,
    }];
    vm.attach_budget(Some(exhausted()));
    let values = vec![Value::Symbol(marker.clone().into()); 4096];
    let before = Arc::strong_count(&marker);
    assert_eq!(vm.deliver(values).unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(Arc::strong_count(&marker), before);
    drain(&mut vm, &marker);
    assert_eq!(Arc::strong_count(&marker), 1);
    recover(&mut vm);
}

#[test]
fn return_locals_transfer_dynamic_rejection_preserves_target_saved_and_hook_values() {
    let mut vm = ready();
    let marker = Arc::<str>::from("transfer-dynamic-locals");
    vm.control.frames = vec![Frame::Transfer {
        target: Box::new(target(&marker)),
        values: vec![Value::Symbol(marker.clone().into()); 4096],
        entering: Some(wind(&marker)),
    }];
    let values = vec![Value::Symbol(marker.clone().into()); 4096];
    vm.attach_budget(Some(exhausted()));
    let before = Arc::strong_count(&marker);
    assert_eq!(vm.deliver(values).unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(Arc::strong_count(&marker), before);
    drain(&mut vm, &marker);
    assert_eq!(Arc::strong_count(&marker), 1);
    recover(&mut vm);
}

#[test]
fn return_locals_transfer_cancelled_before_mutation_retires_target_and_values() {
    let mut vm = ready();
    let marker = Arc::<str>::from("cancelled-transfer-locals");
    let target = target(&marker);
    let values = vec![Value::Symbol(marker.clone().into()); 4096];
    let old_frames = vm.control.frames.len();
    vm.cancellation.cancel();
    let before = Arc::strong_count(&marker);
    assert_eq!(
        vm.transfer(target, values).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    assert_eq!(vm.control.frames.len(), old_frames);
    assert_eq!(Arc::strong_count(&marker), before);
    let token = vm.cancellation.clone();
    assert_eq!(
        vm.advance_execution_retirement(Some(&token))
            .unwrap_err()
            .kind,
        ErrorKind::Cancelled
    );
    assert_eq!(Arc::strong_count(&marker), before);
    drain(&mut vm, &marker);
    assert_eq!(Arc::strong_count(&marker), 1);
    recover(&mut vm);
}

#[test]
fn return_locals_reader_and_library_failures_keep_discarded_values() {
    for reader in [false, true] {
        let mut vm = ready();
        let marker = Arc::<str>::from("discarded-results");
        let frame = if reader {
            vm.attach_budget(Some(exhausted()));
            Frame::ReaderPeek {
                owner: Value::Nil,
                offset: 0,
                token: Value::Nil,
                buffer: Value::Nil,
            }
        } else {
            vm.library_states.insert(usize::MAX, true);
            Frame::LibraryInitialized(usize::MAX)
        };
        vm.control.frames = vec![frame];
        let values = vec![Value::Symbol(marker.clone().into()); 4096];
        let before = Arc::strong_count(&marker);
        let error = vm.deliver(values).unwrap_err();
        assert_eq!(
            error.kind,
            if reader {
                ErrorKind::Resource
            } else {
                ErrorKind::Assertion
            }
        );
        assert_eq!(Arc::strong_count(&marker), before);
        drain(&mut vm, &marker);
        assert_eq!(Arc::strong_count(&marker), 1);
        recover(&mut vm);
    }
}

#[test]
fn return_locals_entering_transfer_copy_failure_keeps_original_target() {
    let mut vm = ready();
    let marker = Arc::<str>::from("entering-transfer-copy");
    let mut target = target(&marker);
    target.dynamic.push(wind(&marker));
    let values = vec![Value::Symbol(marker.clone().into()); 4096];
    vm.attach_budget(Some(exhausted()));
    let before = Arc::strong_count(&marker);
    let error = vm.transfer(target, values).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Allocation budget exhausted");
    assert_eq!(Arc::strong_count(&marker), before);
    drain(&mut vm, &marker);
    assert_eq!(Arc::strong_count(&marker), 1);
    recover(&mut vm);
}

#[test]
fn return_locals_noncontinuable_reraise_error_keeps_saved_dynamic_until_cleanup() {
    let mut vm = ready();
    let marker = Arc::<str>::from("noncontinuable-reraise");
    vm.control.frames = vec![Frame::Raised {
        dynamic: vec![wind(&marker)],
        continuable: false,
    }];
    let values = vec![Value::Symbol(marker.clone().into()); 4096];
    let before = Arc::strong_count(&marker);
    let error = vm.deliver(values).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Uncaught);
    assert!(Arc::strong_count(&marker) >= before);
    drop(error);
    drain(&mut vm, &marker);
    vm.try_collect_garbage().unwrap();
    assert_eq!(Arc::strong_count(&marker), 1);
    recover(&mut vm);
}

#[test]
fn return_locals_caught_type_error_retires_locals_before_invoking_scheme_handler() {
    let mut vm = ready();
    let marker = Arc::<str>::from("caught-type-locals");
    vm.control.frames = vec![Frame::WindEnter(wind(&marker), Value::Boolean(false))];
    vm.control.dynamic = vec![Dynamic {
        id: 20,
        kind: DynamicKind::Handler(Value::Primitive("values")),
    }];
    vm.control.result = Some(vec![Value::Symbol(marker.clone().into()); 4096]);
    vm.control.delivery_pending = true;
    let before = Arc::strong_count(&marker);
    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    assert_eq!(Arc::strong_count(&marker), before);
    assert!(vm.control.pending.is_some());
    let instructions = vm.stats.instructions;
    for round in 0..100000 {
        if Arc::strong_count(&marker) == 1 {
            break;
        }
        let before = Arc::strong_count(&marker);
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        assert!(before - Arc::strong_count(&marker) <= 64);
        assert_eq!(vm.stats.instructions, instructions);
        assert!(vm.control.pending.is_some());
        assert!(round < 99999);
    }
    // Returning from a non-continuable handler raises the specified condition.
    let error = loop {
        match vm.run_slice(64) {
            Err(error) => break error,
            Ok(RunState::Yielded) => {}
            _ => panic!("handler unexpectedly completed"),
        }
    };
    assert_eq!(error.kind, ErrorKind::Uncaught);
    assert_eq!(error.message, "Non-continuable exception handler returned");
    assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
}
