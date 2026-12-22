use super::*;
use crate::vm::{Frame, root_trace};
use crate::{
    Limits, RunState,
    gc_work::RootScan,
    heap::{Object, Value},
};
use alloc::{vec, vec::Vec};
use triomphe::Arc;

fn ready() -> Vm {
    let mut vm = Vm::new(Limits {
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
fn handler(id: u64, value: Value) -> Dynamic {
    Dynamic {
        id,
        kind: DynamicKind::Handler(value),
    }
}
fn wind(value: Value) -> Dynamic {
    Dynamic {
        id: 1,
        kind: DynamicKind::Wind {
            before: value.clone(),
            after: value.clone(),
            handlers: (0..4096).map(|id| handler(id, value.clone())).collect(),
        },
    }
}
fn successor(value: Value) -> Successor {
    Successor::transfer(
        Continuation {
            frames: vec![Frame::Preserve(vec![value.clone(); 4096])],
            dynamic: vec![wind(value.clone())],
            activation: 0,
        },
        vec![value.clone(); 4096],
        Some(wind(value)),
        Value::Primitive("values"),
    )
}
fn recover(vm: &mut Vm) {
    if vm.is_running() {
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
    }
    vm.attach_budget(None);
    vm.limits = Limits::default();
    assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
}
fn drain(vm: &mut Vm, marker: &Arc<str>) {
    let instructions = vm.stats.instructions;
    for n in 0..100000 {
        let before = Arc::strong_count(marker);
        let done = vm.advance_execution_retirement(None).unwrap();
        assert!(before - Arc::strong_count(marker) <= 64);
        assert_eq!(vm.stats.instructions, instructions);
        if done {
            return;
        }
        assert!(n < 99999);
    }
}
fn phase(update: &DynamicUpdate) -> u8 {
    match update.replacement {
        Replace::Charge => 0,
        Replace::Append { .. } => 1,
        Replace::Reverse { .. } => 2,
        _ => 3,
    }
}

#[test]
fn dynamic_successor_gc_traces_target_code_environment_values_entering_and_hook() {
    let mut vm = ready();
    let function = match vm.control.frames[0] {
        Frame::Code { function, .. } => function,
        _ => unreachable!(),
    };
    let roots: Vec<_> = (0..8)
        .map(|_| vm.heap.alloc(Object::String(vec!['g'], false)).unwrap())
        .collect();
    vm.clear_frames();
    vm.control.last_code = None;
    vm.drain_execution_retirement(None).unwrap();
    vm.set_handlers_then(
        (0..4096).map(|id| handler(id, roots[0].clone())).collect(),
        Successor::transfer(
            Continuation {
                frames: vec![Frame::Code {
                    function,
                    ip: 0,
                    env: roots[1].clone(),
                    stack: vec![vec![roots[2].clone(); 4096]],
                }],
                dynamic: vec![handler(2, roots[3].clone())],
                activation: 0,
            },
            vec![roots[4].clone(); 4096],
            Some(Dynamic {
                id: 5,
                kind: DynamicKind::Wind {
                    before: roots[5].clone(),
                    after: roots[6].clone(),
                    handlers: vec![handler(6, roots[0].clone())],
                },
            }),
            roots[7].clone(),
        ),
    );
    let mut values = Vec::new();
    let mut code = Vec::new();
    root_trace::control(&vm, &mut values, &mut code, &mut RootScan::new(None)).unwrap();
    assert!(roots.iter().all(|r| values.contains(r)));
    assert!(code.contains(&function));
    let mut resumed = Vec::new();
    let mut resumed_code = Vec::new();
    vm.control.begin().unwrap();
    let mut slices = 1;
    while !vm
        .control
        .advance(&mut resumed, &mut resumed_code, None)
        .unwrap()
    {
        slices += 1;
    }
    vm.control.discard();
    assert!(slices > 128);
    assert_eq!(values, resumed);
    assert_eq!(code, resumed_code);
    for wanted in [0, 1, 2] {
        while phase(vm.control.dynamic_update.as_ref().unwrap()) != wanted {
            assert!(!vm.advance_dynamic_update().unwrap());
        }
        vm.try_collect_garbage().unwrap();
        assert!(roots.iter().all(|r| vm.heap.get(r).is_ok()));
        assert!(!vm.functions[function].code.is_empty());
    }
    vm.retire_reset_control_values();
    vm.try_collect_garbage().unwrap();
    assert!(roots.iter().all(|r| vm.heap.get(r).is_err()));
    recover(&mut vm);
}

#[test]
fn dynamic_successor_cancel_and_reset_at_charge_append_reverse_retain_all_inputs() {
    for reset in [false, true] {
        for wanted in [0, 1, 2] {
            let mut vm = ready();
            let marker = Arc::<str>::from("post-update-input");
            vm.set_handlers_then(
                (0..4096)
                    .map(|id| handler(id, Value::Symbol(marker.clone().into())))
                    .collect(),
                successor(Value::Symbol(marker.clone().into())),
            );
            while phase(vm.control.dynamic_update.as_ref().unwrap()) != wanted {
                assert!(!vm.advance_dynamic_update().unwrap());
            }
            let before = Arc::strong_count(&marker);
            if reset {
                vm.retire_reset_control_values();
                assert!(vm.has_reset_retirement());
            } else {
                vm.cancel();
                assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
                assert!(vm.control.retirement().unwrap().retired_execution[0].is_some());
            }
            assert_eq!(before, Arc::strong_count(&marker));
            drain(&mut vm, &marker);
            assert_eq!(Arc::strong_count(&marker), 1);
            recover(&mut vm);
        }
    }
}

#[test]
fn dynamic_successor_admits_once_after_update_and_accounts_limits_without_instructions() {
    for stack_limit in [0, 1] {
        let mut vm = ready();
        vm.clear_frames();
        vm.drain_execution_retirement(None).unwrap();
        vm.limits.stack_values = stack_limit;
        vm.stats.max_frames = 0;
        vm.stats.max_stack = 0;
        vm.set_handlers_then(
            (0..4096)
                .map(|id| handler(id, Value::Boolean(false)))
                .collect(),
            Successor::preserve(vec![Value::Boolean(true)], Value::Primitive("values")),
        );
        let instructions = vm.stats.instructions;
        for n in 0..10000 {
            assert!(vm.control.frames.is_empty());
            assert!(vm.control.pending.is_none());
            let result = vm.advance_dynamic_update();
            assert_eq!(vm.stats.instructions, instructions);
            match result {
                Ok(false) => assert!(n < 9999),
                result => {
                    assert_eq!(result.is_err(), stack_limit == 0);
                    if let Err(e) = result {
                        assert_eq!(e.message, "Frame or operand stack limit exceeded");
                    }
                    assert_eq!(vm.control.frames.len(), 1);
                    assert!(vm.control.pending.is_some());
                    assert_eq!(vm.stats.max_frames, 1);
                    assert_eq!(vm.stats.max_stack, 1);
                    break;
                }
            }
        }
        if stack_limit == 0 {
            // A failed admission has already consumed its values. An internal
            // retry must not publish a second successor frame.
            vm.limits.stack_values = 1;
            vm.advance_dynamic_update().unwrap();
            assert_eq!(vm.control.frames.len(), 1);
            recover(&mut vm);
        } else {
            loop {
                if let RunState::Complete(result) = vm.run_slice(100).unwrap() {
                    assert_eq!(result.values, ["#t"]);
                    break;
                }
            }
            assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
        }
    }
}

#[test]
fn dynamic_successor_tail_native_and_direct_calls_keep_error_diagnostics() {
    for body in ["(values 42)", "(list->vector '(1 2 3))"] {
        let mut vm = ready();
        recover(&mut vm);
        vm.start(&alloc::format!(
            "(define (source-body) {body}) (dynamic-wind (lambda () #f) source-body (lambda () #f))"
        ))
        .unwrap();
        let mut observed = false;
        for _ in 0..10000 {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            if vm
                .control
                .dynamic_update
                .as_ref()
                .is_some_and(|u| u.successor.is_some())
            {
                observed = true;
                break;
            }
        }
        assert!(observed);
        let Frame::Code { function, .. } = vm
            .control
            .diagnostic_frame
            .as_ref()
            .expect("original tail caller")
        else {
            panic!("missing code diagnostic");
        };
        let name = vm.functions[*function].name.clone();
        vm.control
            .dynamic
            .extend((0..128).map(|id| handler(id, Value::Boolean(false))));
        vm.attach_budget(Some(
            crate::resources::ResourceBudget::new(crate::ResourceLimits {
                work_units: 1,
                ..Default::default()
            })
            .unwrap(),
        ));
        let mut failure = None;
        for _ in 0..10000 {
            match vm.run_slice(1) {
                Err(e) => {
                    failure = Some(e);
                    break;
                }
                Ok(RunState::Yielded) => {}
                _ => panic!("missing work failure"),
            }
        }
        let error = failure.unwrap();
        assert_eq!(error.message, "Work budget exhausted");
        assert!(error.span.is_some());
        assert!(
            error
                .calls
                .as_ref()
                .unwrap()
                .frames
                .iter()
                .any(|frame| frame.procedure == name)
        );
        recover(&mut vm);
    }
}

#[test]
fn dynamic_successor_success_retires_large_diagnostic_by_slice() {
    let mut vm = ready();
    let marker = Arc::<str>::from("completed-diagnostic");
    vm.control.diagnostic_frame = Some(Frame::Preserve(vec![
        Value::Symbol(marker.clone().into());
        4096
    ]));
    vm.set_handlers_then(
        (0..4096)
            .map(|id| handler(id, Value::Boolean(false)))
            .collect(),
        Successor::preserve(vec![Value::Boolean(true)], Value::Primitive("values")),
    );
    let before = Arc::strong_count(&marker);
    while vm.control.dynamic_update.is_some() {
        vm.advance_dynamic_update().unwrap();
        vm.retire_completed_diagnostic();
        assert_eq!(Arc::strong_count(&marker), before);
    }
    assert!(vm.control.diagnostic_frame.is_none());
    assert!(vm.has_reset_retirement());
    drain(&mut vm, &marker);
    assert_eq!(Arc::strong_count(&marker), 1);
    recover(&mut vm);
}

#[cfg(feature = "std")]
#[test]
fn dynamic_successor_deep_pending_tree_drops_without_recursive_stack_growth() {
    let marker = Arc::<str>::from("deep-successor");
    let mut context = handler(0, Value::Symbol(marker.clone().into()));
    for _ in 0..4096 {
        context = Dynamic {
            id: 1,
            kind: DynamicKind::Wind {
                before: Value::Boolean(false),
                after: Value::Boolean(false),
                handlers: vec![context],
            },
        };
    }
    let next = Successor::transfer(
        Continuation {
            frames: Vec::new(),
            dynamic: Vec::new(),
            activation: 0,
        },
        Vec::new(),
        Some(context),
        Value::Boolean(false),
    );
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || drop(next))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(Arc::strong_count(&marker), 1);
}

#[test]
fn dynamic_successor_enter_and_exit_transfer_preserve_failure_priority() {
    for entering in [false, true] {
        for kind in 0..3 {
            let mut vm = ready();
            vm.clear_frames();
            vm.drain_execution_retirement(None).unwrap();
            let context = wind(Value::Primitive("values"));
            let mut target = Continuation {
                frames: Vec::new(),
                dynamic: Vec::new(),
                activation: 0,
            };
            if entering {
                target.dynamic.push(context);
            } else {
                vm.control.dynamic.push(context);
            }
            vm.transfer(target, vec![Value::Boolean(true)]).unwrap();
            assert!(
                vm.control
                    .dynamic_update
                    .as_ref()
                    .unwrap()
                    .successor
                    .is_some()
            );
            assert!(vm.control.frames.is_empty() && vm.control.pending.is_none());
            vm.limits.frames = 0;
            let mut limits = crate::ResourceLimits::default();
            if kind == 0 {
                limits.work_units = 1;
            }
            if kind == 1 {
                limits.allocation_bytes = 1;
                limits.source_bytes = 0;
                limits.snapshot_bytes = 0;
            }
            vm.attach_budget(Some(crate::resources::ResourceBudget::new(limits).unwrap()));
            let mut failure = None;
            for _ in 0..10000 {
                match vm.run_slice(1) {
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                    Ok(RunState::Yielded) => {}
                    _ => panic!("expected admission failure"),
                }
            }
            assert_eq!(
                failure.unwrap().message,
                [
                    "Work budget exhausted",
                    "Allocation budget exhausted",
                    "Frame limit exceeded"
                ][kind]
            );
            recover(&mut vm);
        }
    }
}
