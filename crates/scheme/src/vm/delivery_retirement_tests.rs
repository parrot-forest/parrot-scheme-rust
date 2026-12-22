use super::*;
use triomphe::Arc;

fn ready() -> Vm {
    let mut vm = Vm::new(crate::Limits {
        heap_bytes: 16 << 20,
        ..Default::default()
    })
    .unwrap();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 42)").unwrap();
    vm.start("kept").unwrap();
    vm.drain_execution_retirement(None).unwrap();
    vm
}

#[test]
fn delivery_retirement_preserve_keeps_old_values_and_yields_between_frames() {
    let mut vm = ready();
    let marker = Arc::<str>::from("delivery-old-values");
    vm.replace_frames(
        (0..128)
            .map(|_| Frame::Preserve(vec![Value::Boolean(true)]))
            .collect(),
    );
    vm.deliver(vec![Value::Symbol(marker.clone().into()); 4096])
        .unwrap();
    assert_eq!(
        Arc::strong_count(&marker),
        4097,
        "return synchronously released a wide old bundle"
    );
    assert_eq!(
        vm.control.frames.len(),
        127,
        "return traversed more than one control frame"
    );
    assert!(vm.control.delivery_pending);
    let instructions = vm.stats.instructions;
    let mut rounds = 0;
    loop {
        let before = Arc::strong_count(&marker);
        let frames = vm.control.frames.len();
        let outcome = vm.run_slice(1).unwrap();
        assert!(before - Arc::strong_count(&marker) <= 64);
        assert!(frames - vm.control.frames.len() <= 1);
        assert_eq!(vm.stats.instructions, instructions);
        rounds += 1;
        if let RunState::Complete(value) = outcome {
            assert_eq!(value.values, ["#t"]);
            break;
        }
        assert!(rounds < 10000);
    }
    assert!(rounds >= 128);
    assert_eq!(Arc::strong_count(&marker), 1);
}

fn wind(marker: &Arc<str>, count: usize) -> Dynamic {
    Dynamic {
        id: 0,
        kind: DynamicKind::Wind {
            before: Value::Boolean(false),
            after: Value::Boolean(false),
            handlers: (0..count)
                .map(|id| Dynamic {
                    id: id as u64 + 1,
                    kind: DynamicKind::Handler(Value::Symbol(marker.clone().into())),
                })
                .collect(),
        },
    }
}

#[test]
fn delivery_retirement_handler_chain_preserves_multiple_gc_roots_and_instruction_count() {
    let mut vm = ready();
    let marker = Arc::<str>::from("handler-chain");
    let value = vm.heap.alloc(Object::String(vec!['r'], false)).unwrap();
    vm.control.dynamic = (0..256)
        .map(|id| Dynamic {
            id,
            kind: DynamicKind::Handler(Value::Symbol(marker.clone().into())),
        })
        .collect();
    vm.replace_frames((0..256).map(Frame::HandlerExit).collect());
    vm.deliver(vec![value.clone(), Value::Boolean(true)])
        .unwrap();
    assert_eq!(vm.control.frames.len(), 255);
    assert_eq!(Arc::strong_count(&marker), 256);
    let instructions = vm.stats.instructions;
    vm.limits.instructions = instructions;
    let mut rounds = 0;
    loop {
        let before = vm.control.frames.len();
        let outcome = vm.run_slice(1).unwrap();
        assert!(before - vm.control.frames.len() <= 1);
        assert_eq!(vm.stats.instructions, instructions);
        rounds += 1;
        if let RunState::Complete(result) = outcome {
            assert_eq!(result.values, ["\"r\"", "#t"]);
            break;
        }
        if rounds % 23 == 0 {
            vm.try_collect_garbage().unwrap();
            assert!(vm.heap.get(&value).is_ok());
        }
        assert!(rounds < 10000);
    }
    assert!(rounds >= 256);
    assert_eq!(Arc::strong_count(&marker), 1);
    vm.limits.instructions += 100000;
    assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
}

#[test]
fn delivery_retirement_raised_chain_retains_old_dynamic_until_each_slice() {
    let mut vm = ready();
    let marker = Arc::<str>::from("raised-chain");
    vm.control.dynamic = vec![wind(&marker, 1024)];
    vm.replace_frames(
        (0..96)
            .map(|index| Frame::Raised {
                dynamic: if index == 0 {
                    vec![]
                } else {
                    vec![wind(&marker, 64)]
                },
                continuable: true,
            })
            .collect(),
    );
    let count = Arc::strong_count(&marker);
    vm.deliver(vec![Value::Boolean(true)]).unwrap();
    assert_eq!(Arc::strong_count(&marker), count);
    assert_eq!(vm.control.frames.len(), 95);
    let instructions = vm.stats.instructions;
    let mut rounds = 0;
    loop {
        let refs = Arc::strong_count(&marker);
        let before = vm.control.frames.len();
        let outcome = vm.run_slice(1).unwrap();
        assert!(refs - Arc::strong_count(&marker) <= 64);
        assert!(before - vm.control.frames.len() <= 1);
        assert_eq!(vm.stats.instructions, instructions);
        rounds += 1;
        if let RunState::Complete(result) = outcome {
            assert_eq!(result.values, ["#t"]);
            break;
        }
        assert!(rounds < 10000);
    }
    assert!(rounds >= 96);
    assert_eq!(Arc::strong_count(&marker), 1);
}

#[test]
fn delivery_retirement_quota_failure_keeps_pending_delivery_and_old_dynamic_owned() {
    let mut vm = ready();
    let marker = Arc::<str>::from("return-before-quota");
    vm.control.dynamic = vec![wind(&marker, 1024)];
    vm.replace_frames(vec![Frame::Raised {
        dynamic: vec![],
        continuable: true,
    }]);
    vm.deliver(vec![Value::Boolean(true)]).unwrap();
    let size = vm.limits.heap_bytes - vm.heap.bytes - core::mem::size_of::<Object>();
    let fill = vm
        .heap
        .alloc(Object::Bytevector(vec![0; size], true))
        .unwrap();
    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(Arc::strong_count(&marker), 1025);
    assert!(vm.control.retirement().unwrap().retired_reset[0].is_some());
    assert!(vm.control.retirement().unwrap().retired_execution[0].is_some());
    vm.heap
        .replace(&fill, Object::Bytevector(vec![], true))
        .unwrap();
    vm.try_collect_garbage().unwrap();
    assert_eq!(Arc::strong_count(&marker), 1);
    assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
}

#[test]
fn delivery_retirement_cancel_precedes_cleanup_and_same_vm_restarts() {
    let mut vm = ready();
    let marker = Arc::<str>::from("return-before-cancel");
    vm.replace_frames(vec![Frame::Preserve(vec![Value::Boolean(true)])]);
    vm.deliver(vec![Value::Symbol(marker.clone().into()); 4096])
        .unwrap();
    vm.cancellation.cancel();
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(Arc::strong_count(&marker), 4097);
    vm.cancellation = crate::Cancellation::try_new().unwrap();
    vm.try_collect_garbage().unwrap();
    assert_eq!(Arc::strong_count(&marker), 1);
    assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
}

#[test]
fn delivery_retirement_scheme_handlers_and_wind_keep_multi_value_order() {
    let mut vm = Vm::default();
    assert_eq!(vm.eval("(import (rnrs)) (let ((trail '())) (let ((result (call-with-values (lambda () (with-exception-handler (lambda (c) (set! trail (cons 'handler trail)) (values 20 22)) (lambda () (dynamic-wind (lambda () (set! trail (cons 'before trail))) (lambda () (raise-continuable 'request)) (lambda () (set! trail (cons 'after trail)) (values 7 8 9)))))) list))) (list result (reverse trail))))").unwrap().values, ["((20 22) (before handler after))"]);
}

#[cfg(feature = "std")]
#[test]
fn delivery_retirement_small_stack_drop_releases_queued_and_partial_owners() {
    for rounds in [0, 1, 16, 80] {
        let mut probe = super::reset_retirement::DeliveryRetirementProbe::new().unwrap();
        let marker = probe.marker();
        let count = probe.references();
        probe.handoff().unwrap();
        assert_eq!(probe.references(), count);
        std::thread::Builder::new()
            .stack_size(96 * 1024)
            .spawn(move || {
                for _ in 0..rounds {
                    if probe.advance().unwrap() {
                        break;
                    }
                }
                drop(probe);
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(Arc::strong_count(&marker), 1);
    }
}
