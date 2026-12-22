use super::*;
use alloc::vec;
use triomphe::Arc;

#[test]
fn new_submission_retains_old_debug_indices_until_maintenance() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 42)").unwrap();
    let symbol = Arc::<str>::from("old-debug-index");
    vm.debugger.failure = Some(Box::new(vm.debug_snapshot(None)));
    vm.control.debug_failure_frames = vec![(0, Value::Symbol(symbol.clone().into())); 4096];
    vm.start("kept").unwrap();
    assert!(vm.debugger.failure_snapshot().is_none());
    assert!(vm.control.debug_failure_frames.is_empty());
    assert_eq!(
        Arc::strong_count(&symbol),
        4097,
        "submission synchronously released old indices"
    );
}

fn units(retired: &RetiredDebug) -> usize {
    retired.indices.len()
        + retired.snapshot.as_ref().map_or(0, |s| {
            1 + s.globals.len()
                + s.arguments.len()
                + s.frames
                    .iter()
                    .map(|f| {
                        1 + f.operands.len()
                            + f.environments.iter().map(|e| 1 + e.len()).sum::<usize>()
                    })
                    .sum::<usize>()
        })
}
fn wide_snapshot(vm: &Vm, width: usize) -> Box<DebugSnapshot> {
    use crate::DebugBindings;
    use alloc::{format, string::ToString};
    let mut snapshot = vm.debug_snapshot(None);
    snapshot.frames.clear();
    let mut bindings = DebugBindings::new();
    for i in 0..width {
        bindings
            .try_insert(format!("key{i}"), format!("value{i}"))
            .unwrap();
    }
    snapshot.frames.push(super::super::DebugFrame {
        index: 0,
        pc: 0,
        procedure: "old".to_string(),
        source: snapshot.event.source.clone(),
        environments: vec![bindings.clone(), DebugBindings::new()],
        operands: vec!["old-operand".to_string(); width],
    });
    snapshot.frames.push(super::super::DebugFrame {
        index: 1,
        pc: 1,
        procedure: "empty".to_string(),
        source: snapshot.event.source.clone(),
        environments: vec![DebugBindings::new(); width],
        operands: vec![],
    });
    snapshot.globals = bindings;
    snapshot.arguments = vec!["argument".to_string(); width];
    Box::new(snapshot)
}
fn drain(vm: &mut Vm) {
    for _ in 0..100_000 {
        if vm
            .collect_garbage_slice(core::num::NonZeroUsize::MIN)
            .unwrap()
            .is_ready()
        {
            return;
        }
    }
    panic!("debug retirement stalled");
}

#[test]
fn old_snapshot_all_containers_retire_in_bounded_units_and_cancellation_is_retryable() {
    for width in [65, 4096] {
        let mut vm = Vm::default();
        let symbol = Arc::<str>::from("old-index");
        vm.debugger.failure = Some(wide_snapshot(&vm, width));
        vm.control.debug_failure_frames = vec![(0, Value::Symbol(symbol.clone().into())); width];
        vm.retire_debug_failure();
        let before = units(vm.control.retirement().unwrap().retired_debug[0].as_ref().unwrap());
        let token = crate::Cancellation::default();
        token.cancel();
        assert_eq!(
            vm.advance_execution_retirement(Some(&token))
                .unwrap_err()
                .kind,
            crate::ErrorKind::Cancelled
        );
        assert_eq!(units(vm.control.retirement().unwrap().retired_debug[0].as_ref().unwrap()), before);
        let instructions = vm.statistics().instructions;
        let mut total = 0;
        let mut rounds = 0;
        while vm.has_debug_retirement() {
            let before = units(vm.control.retirement().unwrap().retired_debug[0].as_ref().unwrap());
            vm.advance_execution_retirement(None).unwrap();
            let after = vm.control.retirement().and_then(|r| r.retired_debug[0].as_ref()).map_or(0, units);
            assert!((1..=64).contains(&(before - after)));
            total += before - after;
            rounds += 1;
            assert!(rounds < 1000);
        }
        assert_eq!(total, before);
        assert_eq!(rounds, before.div_ceil(64));
        assert_eq!(vm.statistics().instructions, instructions);
        assert_eq!(Arc::strong_count(&symbol), 1);
    }
}

#[test]
fn new_submission_then_immediate_failure_preserves_old_slot_and_new_diagnostics() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 42)").unwrap();
    vm.debugger.failure = Some(wide_snapshot(&vm, 4096));
    let symbol = Arc::<str>::from("old-index");
    vm.control.debug_failure_frames = vec![(0, Value::Symbol(symbol.clone().into())); 4096];
    vm.start("kept").unwrap();
    assert!(vm.has_debug_retirement());
    let ptr = vm.control.retirement().unwrap().retired_debug[0]
        .as_ref()
        .unwrap()
        .snapshot
        .as_deref()
        .unwrap() as *const _;
    vm.cancel();
    assert_eq!(
        vm.run_slice(1).unwrap_err().kind,
        crate::ErrorKind::Cancelled
    );
    assert_eq!(Arc::strong_count(&symbol), 4097);
    assert_eq!(
        vm.control.retirement().unwrap().retired_debug[0]
            .as_ref()
            .unwrap()
            .snapshot
            .as_deref()
            .unwrap() as *const _,
        ptr
    );
    assert!(vm.debugger.failure_snapshot().is_some());
    let current = vm.debugger.failure_snapshot().unwrap() as *const _;
    drain(&mut vm);
    assert_eq!(Arc::strong_count(&symbol), 1);
    assert_eq!(vm.debugger.failure_snapshot().unwrap() as *const _, current);
    assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
}

#[test]
fn scheduling_debug_retirement_does_not_execute_or_charge_scheme_instructions() {
    let mut vm = Vm::default();
    vm.debugger.failure = Some(wide_snapshot(&vm, 4096));
    vm.start("42").unwrap();
    let instructions = vm.statistics().instructions;
    let mut rounds = 0;
    while vm.has_debug_retirement() {
        assert!(matches!(vm.run_slice(1).unwrap(), crate::RunState::Yielded));
        assert_eq!(vm.statistics().instructions, instructions);
        rounds += 1;
        assert!(rounds < 1000);
    }
    assert!(rounds > 300);
    loop {
        if let crate::RunState::Complete(result) = vm.run_slice(1000).unwrap() {
            assert_eq!(result.values, ["42"]);
            break;
        }
    }
}

#[test]
fn nested_errors_preserve_both_debug_slots_and_restore_outer_frames() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.start("42").unwrap();
    let frames = vm.control.frames.as_ptr();
    let symbol = Arc::<str>::from("inner-debug");
    for _ in 0..3 {
        vm.debugger.failure = Some(wide_snapshot(&vm, 65));
        vm.control.debug_failure_frames = vec![(0, Value::Symbol(symbol.clone().into())); 4096];
        vm.call_expansion(Value::Boolean(false), vec![], 10000)
            .unwrap_err();
        assert!(vm.control.retirement().unwrap().retired_debug[1].is_some());
        assert!(vm.control.retirement().unwrap().retired_debug[0].is_none());
        assert_eq!(vm.control.frames.as_ptr(), frames);
        assert!(vm.is_running() && vm.control.activations.is_empty());
        assert_eq!(Arc::strong_count(&symbol), 4097);
    }
    vm.cancel();
    vm.run_slice(1).unwrap_err();
    assert!(
        vm.control.retirement().unwrap().retired_debug[0].is_some()
            && vm.control.retirement().unwrap().retired_debug[1].is_some()
    );
    drain(&mut vm);
    assert_eq!(Arc::strong_count(&symbol), 1);
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
}

#[test]
fn current_failure_local_bindings_survive_maintenance_and_repeated_submissions() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    for n in [17, 42, 65] {
        let failure = vm
            .eval(&alloc::format!(
                "((lambda (secret) (+ 1 (car secret))) {n})"
            ))
            .unwrap_err();
        assert_eq!(failure.kind, crate::ErrorKind::Type);
        assert!(vm.debugger.failure_snapshot().is_some());
        let local = vm.inspect("secret", 0).unwrap();
        assert!(local.contains(&alloc::format!("{n}")));
        drain(&mut vm);
        assert_eq!(vm.inspect("secret", 0).unwrap(), local);
        assert!(vm.debugger.failure_snapshot().is_some());
    }
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    assert!(vm.debugger.failure_snapshot().is_none());
}
