use super::*;
use crate::{Datum, HostOutcome, NativeLibrary, PendingToken, RunState};
use alloc::{collections::BTreeMap, vec};
use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const WAIT: Duration = Duration::from_secs(10);

fn signature() -> HostFunctionSpec {
    let integer = Schema::new(Kind::ExactInteger, 64).unwrap();
    HostFunctionSpec::new(Declaration {
        capability: "device.read".into(),
        effect: Effect::DeviceRead,
        thread: ThreadPolicy::OwnerNonMain,
        minimum_arguments: 0,
        arguments: vec![integer.clone()],
        results: vec![integer],
        cost_units: 1,
        maximum_wait: WAIT,
    })
    .unwrap()
}

fn with_function(f: NativeFunction) -> Vm {
    let mut vm = Vm::default();
    vm.add_native_library(
        NativeLibrary::new(
            "parrot async",
            vec![1],
            BTreeMap::from([("read-value".into(), f)]),
        )
        .unwrap(),
    )
    .unwrap();
    vm
}

fn start(vm: &mut Vm, expression: &str) {
    vm.start_named(
        "host.ss",
        &alloc::format!("(import (rnrs) (parrot async)) {expression}"),
    )
    .unwrap();
}

fn wait(vm: &mut Vm) -> PendingToken {
    loop {
        match vm.run_slice(128).unwrap() {
            RunState::Yielded => (),
            RunState::Waiting { .. } => return vm.pending_operation().unwrap(),
            RunState::Complete(_) => panic!("operation completed before the callback"),
        }
    }
}

fn finish(vm: &mut Vm) -> Result<Vec<String>> {
    loop {
        match vm.run_slice(128)? {
            RunState::Yielded => (),
            RunState::Complete(out) => return Ok(out.values),
            RunState::Waiting { .. } => panic!("operation unexpectedly remained pending"),
        }
    }
}

#[test]
fn callback_completion_is_typed_and_resources_retire_only_on_the_owner() {
    let owner = std::thread::current().id();
    let closed = Arc::new(Mutex::new(Vec::new()));
    let log = closed.clone();
    let fun = signature()
        .asynchronous(
            |_, _| Ok(()),
            move |cx, _| {
                let closed = log.clone();
                Ok(HostOutcome::Pending(cx.pending(
                    WAIT,
                    || Ok(()),
                    move || {
                        closed.lock().unwrap().push(std::thread::current().id());
                        Ok(())
                    },
                )?))
            },
        )
        .unwrap();
    let mut vm = with_function(fun);
    start(&mut vm, "(+ 1 (read-value))");
    let token = wait(&mut vm);
    let worker = token.clone();
    assert!(
        std::thread::spawn(move || worker
            .succeed(vec![Datum::Number(Number::integer(41))])
            .unwrap())
        .join()
        .unwrap()
    );
    assert!(closed.lock().unwrap().is_empty());
    assert_eq!(finish(&mut vm).unwrap(), ["42"]);
    assert_eq!(*closed.lock().unwrap(), [owner]);
    assert!(token.is_retired());
    assert!(
        !token
            .succeed(vec![Datum::Number(Number::integer(9))])
            .unwrap()
    );
}

#[test]
fn invalid_async_values_fail_the_fiber_and_close_its_resource() {
    for handles in [false, true] {
        let closes = Arc::new(AtomicUsize::new(0));
        let observed = closes.clone();
        let fun = signature()
            .asynchronous(
                |_, _| Ok(()),
                move |cx, _| {
                    let c = observed.clone();
                    Ok(HostOutcome::Pending(cx.pending(
                        WAIT,
                        || Ok(()),
                        move || {
                            c.fetch_add(1, Ordering::SeqCst);
                            Ok(())
                        },
                    )?))
                },
            )
            .unwrap();
        let mut vm = with_function(fun);
        let bad = Datum::String("invalid".into());
        let root = vm.import_value(&bad, true).unwrap();
        start(&mut vm, "(read-value)");
        let token = wait(&mut vm);
        assert!(
            if handles {
                token.succeed_values(vec![root])
            } else {
                token.succeed(vec![bad])
            }
            .unwrap()
        );
        if !handles {
            assert_eq!(token.state(), crate::PendingState::Failed);
        }
        assert_eq!(finish(&mut vm).unwrap_err().kind.code(), "host-contract");
        assert_eq!(closes.load(Ordering::SeqCst), 1);
        assert!(token.is_retired());
    }
}

#[test]
fn checked_pending_enforces_wait_and_done_enforces_result_arity() {
    for timeout in [Duration::ZERO, WAIT + Duration::from_nanos(1)] {
        let fun = signature()
            .asynchronous(
                |_, _| Ok(()),
                move |cx, _| {
                    Ok(HostOutcome::Pending(cx.pending(
                        timeout,
                        || Ok(()),
                        || Ok(()),
                    )?))
                },
            )
            .unwrap();
        let mut vm = with_function(fun);
        start(&mut vm, "(read-value)");
        assert_eq!(finish(&mut vm).unwrap_err().kind.code(), "host-contract");
        assert!(vm.pending_operation().is_none());
    }
    let admitted = Arc::new(AtomicUsize::new(0));
    let counter = admitted.clone();
    let fun = signature()
        .asynchronous(
            move |_, _| {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            |_, _| Ok(HostOutcome::Done(vec![])),
        )
        .unwrap();
    let mut vm = with_function(fun);
    for (expr, expected) in [
        ("(read-value #f)", 0),
        ("(read-value 1 2)", 0),
        ("(read-value 1)", 1),
    ] {
        start(&mut vm, expr);
        assert_eq!(finish(&mut vm).unwrap_err().kind.code(), "host-contract");
        assert_eq!(admitted.load(Ordering::SeqCst), expected);
    }
}

#[test]
fn wrong_pending_result_count_terminates_even_above_the_raw_token_limit() {
    for count in [0, 2, 4097] {
        let fun = signature()
            .asynchronous(
                |_, _| Ok(()),
                |cx, _| {
                    Ok(HostOutcome::Pending(cx.pending(
                        WAIT,
                        || Ok(()),
                        || Ok(()),
                    )?))
                },
            )
            .unwrap();
        let mut vm = with_function(fun);
        start(&mut vm, "(read-value)");
        let token = wait(&mut vm);
        assert!(token.succeed(vec![Datum::Boolean(true); count]).unwrap());
        assert_eq!(finish(&mut vm).unwrap_err().kind.code(), "host-contract");
        assert!(token.is_retired());
        assert!(!token.succeed(vec![]).unwrap());
    }
}

#[test]
fn foreign_pending_results_cannot_be_reused_by_a_later_invocation() {
    let saved = Mutex::new(None);
    let fun = signature()
        .asynchronous(
            |_, _| Ok(()),
            move |cx, _| {
                let mut slot = saved.lock().unwrap();
                if slot.is_none() {
                    *slot = Some(cx.pending(WAIT, || Ok(()), || Ok(()))?);
                }
                Ok(HostOutcome::Pending(slot.as_ref().unwrap().clone()))
            },
        )
        .unwrap();
    let mut vm = with_function(fun);
    start(&mut vm, "(read-value)");
    let token = wait(&mut vm);
    assert!(
        token
            .succeed(vec![Datum::Number(Number::integer(1))])
            .unwrap()
    );
    assert_eq!(finish(&mut vm).unwrap(), ["1"]);
    start(&mut vm, "(read-value)");
    assert_eq!(finish(&mut vm).unwrap_err().kind.code(), "host-contract");
}

#[test]
fn optional_arguments_and_zero_results_keep_their_separate_value_arity() {
    let empty = HostFunctionSpec::new(Declaration {
        results: vec![],
        ..signature().0
    })
    .unwrap();
    let fun = empty
        .asynchronous(|_, _| Ok(()), |_, _| Ok(HostOutcome::Done(vec![])))
        .unwrap();
    let mut vm = with_function(fun);
    start(
        &mut vm,
        "(list (call-with-values (lambda () (read-value)) list) (call-with-values (lambda () (read-value 7)) list))",
    );
    assert_eq!(finish(&mut vm).unwrap(), ["(() ())"]);
}

#[test]
fn invalid_large_datum_is_rejected_before_import_and_consumes_no_device_heap() {
    let fun = signature()
        .asynchronous(
            |_, _| Ok(()),
            |cx, _| {
                Ok(HostOutcome::Pending(cx.pending(
                    WAIT,
                    || Ok(()),
                    || Ok(()),
                )?))
            },
        )
        .unwrap();
    let mut vm = with_function(fun);
    start(&mut vm, "(read-value)");
    let token = wait(&mut vm);
    let before = vm.resources();
    assert!(
        token
            .succeed(vec![Datum::Bytevector(vec![0; 1_048_576])])
            .unwrap()
    );
    assert_eq!(token.state(), crate::PendingState::Failed);
    assert_eq!(vm.resources(), before);
    assert_eq!(finish(&mut vm).unwrap_err().kind.code(), "host-contract");
    assert!(token.is_retired());
}
