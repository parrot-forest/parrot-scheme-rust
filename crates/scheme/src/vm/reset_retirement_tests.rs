use super::*;
use crate::Cancellation;
use triomphe::Arc;

#[test]
fn reset_retirement_clear_frames_keeps_wide_old_stack() {
    let mut vm = Vm::default();
    vm.start("42").unwrap();
    let marker = Arc::<str>::from("reset-old-stack");
    vm.replace_frames(vec![Frame::Preserve(vec![
        Value::Symbol(
            marker.clone().into()
        );
        4096
    ])]);
    vm.clear_frames();
    assert!(vm.control.frames.is_empty());
    assert_eq!(vm.operand_values, 0);
    assert_eq!(
        Arc::strong_count(&marker),
        4097,
        "reset synchronously released the old frame payload"
    );
}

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
fn complete(vm: &mut Vm) -> crate::Evaluation {
    for _ in 0..200_000 {
        if let RunState::Complete(value) = vm.run_slice(1).unwrap() {
            return value;
        }
    }
    panic!("reset execution stalled")
}
fn marker_values(marker: &Arc<str>, n: usize) -> Bundle {
    vec![Value::Symbol(marker.clone().into()); n]
}
fn wind(marker: &Arc<str>, n: usize) -> Dynamic {
    Dynamic {
        id: 0,
        kind: DynamicKind::Wind {
            before: Value::Boolean(false),
            after: Value::Boolean(false),
            handlers: (0..n)
                .map(|i| Dynamic {
                    id: i as u64 + 1,
                    kind: DynamicKind::Handler(Value::Symbol(marker.clone().into())),
                })
                .collect(),
        },
    }
}

#[test]
fn reset_retirement_all_groups_share_slices_and_cancel_preserves_ownership() {
    let mut vm = ready();
    let marker = Arc::<str>::from("reset-groups");
    vm.replace_frames(vec![Frame::Preserve(marker_values(&marker, 4096))]);
    vm.control.dynamic = vec![wind(&marker, 1024)];
    vm.control.pending = Some((
        Value::Symbol(marker.clone().into()),
        marker_values(&marker, 512),
    ));
    vm.control.result = Some(marker_values(&marker, 512));
    let count = Arc::strong_count(&marker);
    vm.clear_frames();
    vm.retire_reset_control_values();
    assert_eq!(Arc::strong_count(&marker), count);
    assert!(vm.control.frames.is_empty() && vm.control.dynamic.is_empty());
    assert!(vm.control.pending.is_none() && vm.control.result.is_none());
    let token = Cancellation::try_new().unwrap();
    token.cancel();
    assert_eq!(
        vm.advance_reset_retirement(Some(&token)).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    assert_eq!(Arc::strong_count(&marker), count);
    let instructions = vm.stats.instructions;
    let mut rounds = 0;
    while vm.has_reset_retirement() {
        let before = Arc::strong_count(&marker);
        vm.advance_reset_retirement(None).unwrap();
        assert!(before - Arc::strong_count(&marker) <= 256);
        assert_eq!(vm.stats.instructions, instructions);
        rounds += 1;
        assert!(rounds < 10000);
    }
    assert!(rounds > 64);
    assert_eq!(Arc::strong_count(&marker), 1);
}

#[test]
fn reset_retirement_transfer_chains_yield_and_keep_pending_result_rooted() {
    let mut vm = ready();
    let object = vm.heap.alloc(Object::String(vec!['k'], false)).unwrap();
    let mut target = Continuation {
        frames: Vec::new(),
        dynamic: Vec::new(),
        activation: 0,
    };
    for _ in 0..128 {
        target = Continuation {
            frames: vec![Frame::Transfer {
                target: Box::new(target),
                values: vec![object.clone()],
                entering: None,
            }],
            dynamic: Vec::new(),
            activation: 0,
        };
    }
    let marker = Arc::<str>::from("transfer-old");
    vm.replace_frames(vec![Frame::Preserve(marker_values(&marker, 4096))]);
    vm.transfer(target, vec![object.clone()]).unwrap();
    assert_eq!(Arc::strong_count(&marker), 4097);
    assert!(vm.control.delivery_pending);
    vm.try_collect_garbage().unwrap();
    assert!(vm.heap.get(&object).is_ok());
    let instructions = vm.stats.instructions;
    let mut rounds = 0;
    loop {
        rounds += 1;
        match vm.run_slice(1).unwrap() {
            RunState::Complete(v) => {
                assert_eq!(v.values, ["\"k\""]);
                break;
            }
            RunState::Yielded => {}
            #[cfg(feature = "std")]
            _ => panic!("unexpected wait"),
        }
        assert!(rounds < 10000);
    }
    assert!(rounds >= 128);
    assert_eq!(vm.stats.instructions, instructions);
    assert_eq!(Arc::strong_count(&marker), 1);
}

#[test]
fn reset_retirement_error_during_maintenance_keeps_separate_owners() {
    let mut vm = ready();
    let old = Arc::<str>::from("old-reset");
    vm.replace_frames(vec![Frame::Preserve(marker_values(&old, 4096))]);
    vm.clear_frames();
    let live = Arc::<str>::from("failed-live");
    vm.replace_frames(vec![Frame::Preserve(marker_values(&live, 1024))]);
    let size = vm.limits.heap_bytes - vm.heap.bytes - core::mem::size_of::<Object>();
    let fill = vm
        .heap
        .alloc(Object::Bytevector(vec![0; size], true))
        .unwrap();
    // First maintenance unit accepts the group, next one needs a work link.
    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Resource);
    assert!(vm.control.retirement().unwrap().retired_reset[0].is_some());
    assert!(vm.control.retirement().unwrap().retired_execution[0].is_some());
    assert_eq!(Arc::strong_count(&old), 4097);
    assert_eq!(Arc::strong_count(&live), 1025);
    vm.heap
        .replace(&fill, Object::Bytevector(vec![], true))
        .unwrap();
    vm.try_collect_garbage().unwrap();
    assert_eq!(Arc::strong_count(&old), 1);
    assert_eq!(Arc::strong_count(&live), 1);
    assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
}

#[test]
fn reset_retirement_root_source_and_expansion_admissions_retire_old_values() {
    for entry in 0..3 {
        let mut vm = ready();
        vm.running = false;
        let marker = Arc::<str>::from("old-admission");
        vm.replace_frames(vec![Frame::Preserve(marker_values(&marker, 1024))]);
        vm.control.dynamic = vec![wind(&marker, 512)];
        vm.control.result = Some(marker_values(&marker, 512));
        let before = Arc::strong_count(&marker);
        match entry {
            0 => {
                vm.start_call(Value::Primitive("+"), vec![]).unwrap();
                assert_eq!(Arc::strong_count(&marker), before);
                assert_eq!(complete(&mut vm).values, ["0"]);
            }
            1 => {
                vm.start("kept").unwrap();
                assert_eq!(Arc::strong_count(&marker), before);
                assert_eq!(complete(&mut vm).values, ["42"]);
            }
            _ => {
                assert_eq!(
                    vm.call_expansion(Value::Primitive("+"), vec![], 100000)
                        .unwrap()
                        .len(),
                    1
                );
                vm.drain_execution_retirement(None).unwrap();
            }
        }
        assert_eq!(Arc::strong_count(&marker), 1);
    }
}

#[test]
fn reset_retirement_nested_expansion_preserves_deferred_outer_delivery() {
    let mut vm = ready();
    vm.transfer(
        Continuation {
            frames: Vec::new(),
            dynamic: Vec::new(),
            activation: 0,
        },
        vec![Value::Boolean(true)],
    )
    .unwrap();
    assert!(vm.control.delivery_pending);
    let instructions = vm.stats.instructions;
    assert_eq!(
        vm.call_expansion(Value::Primitive("+"), vec![], 10000)
            .unwrap()
            .len(),
        1
    );
    assert!(vm.control.delivery_pending && vm.running);
    assert_eq!(complete(&mut vm).values, ["#t"]);
    assert!(vm.stats.instructions >= instructions);
}

#[test]
fn reset_retirement_frame_admission_refusal_preserves_live_stack() {
    let mut vm = ready();
    let marker = Arc::<str>::from("old-live");
    vm.replace_frames(vec![Frame::Preserve(marker_values(&marker, 1024))]);
    vm.limits.frames = 0;
    assert_eq!(
        vm.start_frames(Frame::Preserve(vec![])).unwrap_err().kind,
        ErrorKind::Resource
    );
    assert!(!vm.control.frames.is_empty());
    assert_eq!(Arc::strong_count(&marker), 1025);
}

#[test]
fn reset_retirement_dynamic_wind_reentry_and_exit_behaviour_is_preserved() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define trail '()) (define saved #f)").unwrap();
    vm.eval("(dynamic-wind (lambda () (set! trail (cons 'in trail))) (lambda () (call/cc (lambda (k) (set! saved k)))) (lambda () (set! trail (cons 'out trail))))").unwrap();
    vm.eval("(saved #f)").unwrap();
    assert_eq!(
        vm.eval("(reverse trail)").unwrap().values,
        ["(in out in out)"]
    );
    vm.eval("(set! trail '())").unwrap();
    vm.start("(dynamic-wind (lambda () (set! trail (cons 'in trail))) (lambda () (exit 7)) (lambda () (set! trail (cons 'out trail))))").unwrap();
    let result = complete(&mut vm);
    assert_eq!(result.exit_status, Some(7));
    assert_eq!(vm.eval("(reverse trail)").unwrap().values, ["(in)"]);
}

#[cfg(feature = "std")]
#[test]
fn reset_retirement_small_stack_drops_queued_and_partly_retired_owners() {
    for rounds in [0, 1, 16, 80] {
        let mut probe = super::reset_retirement::ResetRetirementProbe::new().unwrap();
        let marker = probe.marker();
        let count = probe.references();
        probe.handoff();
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

#[test]
fn reset_retirement_exhausted_budget_precedes_wide_reset_maintenance() {
    let mut vm = ready();
    let marker = Arc::<str>::from("budget-before-reset");
    vm.control.result = Some(marker_values(&marker, 4096));
    vm.retire_reset_control_values();
    vm.limits.instructions = vm.stats.instructions;
    let collections = vm.heap.collections;
    assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(vm.heap.collections, collections);
    assert_eq!(Arc::strong_count(&marker), 4097);
    assert!(vm.has_reset_retirement());
    vm.try_collect_garbage().unwrap();
    assert_eq!(Arc::strong_count(&marker), 1);
}
