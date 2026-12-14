use super::{Edit, call_retained, snapshot_fixture, table_ref};
use crate::{ErrorKind, RunState, Vm};
use crate::{Number, ResourceLimits, heap::Value, resources::ResourceBudget};

fn prepare(vm: &mut Vm, width: usize, index: i64, delete: bool) -> Edit {
    let input = snapshot_fixture(vm, width, Value::Boolean(true)).unwrap();
    let zero = vm.num(Number::integer(0)).unwrap();
    let index = vm.num(Number::integer(index)).unwrap();
    let args = [
        input,
        zero.clone(),
        index,
        zero,
        Value::Nil,
        Value::Boolean(false),
    ];
    vm.attach_budget(Some(
        ResourceBudget::new(ResourceLimits {
            work_units: 1 << 22,
            allocation_bytes: 1 << 26,
            source_bytes: 0,
            snapshot_bytes: 0,
        })
        .unwrap(),
    ));
    if delete {
        Edit::new(vm, "%table-delete", &args[..3]).unwrap()
    } else {
        Edit::new(vm, "%table-set", &args).unwrap()
    }
}

#[test]
fn edits_bound_copy_scan_and_shift_without_recharging() {
    for n in [1usize, 31, 32, 33, 63, 64, 65, 97, 65535, 65536] {
        for (index, delete) in [(0, true), (0, false), (-1, false), (-1, true)] {
            if n == 65536 && index == -1 && !delete {
                continue;
            }
            let mut vm = Vm::default();
            let mut work = prepare(&mut vm, n, index, delete);
            let copied = n.div_ceil(32);
            let insert = index == -1 && !delete;
            let missing = index == -1 && delete;
            let steps = copied
                + if insert {
                    copied
                } else if delete && !missing {
                    (n - 1).div_ceil(32).max(1)
                } else {
                    0
                };
            for _ in 1..steps {
                assert!(work.advance(&mut vm).unwrap().is_none());
                let table = table_ref(&vm, &work.args[0]).unwrap();
                assert_eq!((table.version, table.entries.len()), (0, n));
            }
            assert_eq!(
                work.advance(&mut vm).unwrap().unwrap(),
                [Value::Unspecified]
            );
            let table = table_ref(&vm, &work.args[0]).unwrap();
            assert_eq!(table.version, u64::from(!missing));
            assert_eq!(
                table.entries.len(),
                n + usize::from(insert) - usize::from(delete && !missing)
            );
            assert_eq!(
                vm.resources().work_units,
                n as u64 * if insert { 4 } else { 1 }
            );
            let growth = u64::from(insert) * core::mem::size_of::<(Value, Value, Value)>() as u64;
            assert_eq!(
                vm.resources().allocation_bytes,
                16 + 24 * (n as u64 + u64::from(insert)) + growth
            );
        }
    }
}

#[test]
fn failed_commit_one_byte_short_is_atomic_and_retryable() {
    let mut vm = Vm::default();
    let work = prepare(&mut vm, 97, -1, false);
    let args = work.args.clone();
    drop(work);
    let total = 16 + 24 * 98 + core::mem::size_of::<(Value, Value, Value)>() as u64;
    for allocation_bytes in [total - 1, total] {
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits {
                work_units: 388,
                allocation_bytes,
                source_bytes: 0,
                snapshot_bytes: 0,
            })
            .unwrap(),
        ));
        let outcome = call_retained(&mut vm, "%table-set", &args);
        let table = table_ref(&vm, &args[0]).unwrap();
        if allocation_bytes < total {
            assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
            assert_eq!((table.version, table.entries.len()), (0, 97));
        } else {
            assert_eq!(outcome.unwrap(), Value::Unspecified);
            assert_eq!((table.version, table.entries.len()), (1, 98));
            assert_eq!(vm.resources().allocation_bytes, total);
        }
    }
}

#[test]
fn changed_source_invalidates_partial_copy_scan_and_deletion() {
    for (index, delete, pause) in [(0, false, 1), (-1, false, 6), (0, true, 5)] {
        let mut vm = Vm::default();
        let mut work = prepare(&mut vm, 97, index, delete);
        for _ in 0..pause {
            assert!(work.advance(&mut vm).unwrap().is_none());
        }
        call_retained(&mut vm, "hashtable-clear!", &work.args[..1]).unwrap();
        assert_eq!(
            work.advance(&mut vm).unwrap_err().kind,
            ErrorKind::Assertion
        );
        let table = table_ref(&vm, &work.args[0]).unwrap();
        assert_eq!((table.version, table.entries.len()), (1, 0));
    }
}

fn populated() -> Vm {
    let mut vm = Vm::default();
    vm.eval(
        "(define t (make-hashtable (lambda (k) (mod k 97)) =))
        (do ((i 0 (+ i 1))) ((= i 97)) (hashtable-set! t i (cons i 'old)))",
    )
    .unwrap();
    vm
}

fn edit(name: &str, expr: &str, expected: &str, minimum: usize) {
    let mut vm = populated();
    vm.start(expr).unwrap();
    let mut pauses = 0;
    for _ in 0..100_000 {
        if vm
            .native_work
            .as_ref()
            .is_some_and(|work| work.name() == name)
        {
            pauses += 1;
            vm.try_collect_garbage().unwrap();
        }
        if let RunState::Complete(result) = vm.run_language_slice_for_test(1).unwrap() {
            assert_eq!(result.values, [expected]);
            assert!(pauses >= minimum, "{name} only yielded {pauses} times");
            return;
        }
    }
    panic!("edit did not finish");
}

#[test]
fn insert_yields_and_preserves_the_first_bucket_and_tail_order() {
    edit(
        "%table-set",
        "(begin (hashtable-set! t (+ 90 7) (cons 97 'new))
          (let ((k (hashtable-keys t)))
            (list (vector-length k) (vector-ref k 0) (vector-ref k 1)
                  (vector-ref k 2) (vector-ref k 97) (hashtable-ref t 97 #f))))",
        "(98 0 97 1 96 (97 . new))",
        9,
    );
}

#[test]
fn replacement_yields_and_roots_new_value() {
    edit(
        "%table-set",
        "(begin (hashtable-set! t 1 (cons 1 'new))
              (list (hashtable-size t) (hashtable-ref t 1 #f)))",
        "(97 (1 . new))",
        3,
    );
}

#[test]
fn delete_yields_and_keeps_key_value_associations() {
    edit(
        "%table-delete",
        "(begin (hashtable-delete! t 0)
           (list (hashtable-size t) (hashtable-contains? t 0)
                 (vector-ref (hashtable-keys t) 0) (hashtable-ref t 96 #f)))",
        "(96 #f 1 (96 . old))",
        6,
    );
}

#[test]
fn cancelling_each_edit_phase_keeps_the_old_table_and_permits_retry() {
    for (name, expr, last) in [
        ("%table-set", "(hashtable-set! t 97 'new)", 9),
        ("%table-set", "(hashtable-set! t 0 'new)", 3),
        ("%table-delete", "(hashtable-delete! t 0)", 6),
    ] {
        let mut vm = populated();
        for pause in 1..=last {
            vm.start(expr).unwrap();
            let mut seen = 0;
            for _ in 0..100_000 {
                assert!(matches!(
                    vm.run_language_slice_for_test(1).unwrap(),
                    RunState::Yielded
                ));
                if vm.native_work.as_ref().is_some_and(|w| w.name() == name) {
                    seen += 1;
                    if seen == pause {
                        break;
                    }
                }
            }
            assert_eq!(seen, pause);
            vm.cancel();
            assert_eq!(
                vm.run_language_slice_for_test(1).unwrap_err().kind,
                ErrorKind::Cancelled
            );
            vm.try_collect_garbage().unwrap();
            assert_eq!(
                vm.eval(
                    "(list (hashtable-size t) (hashtable-ref t 0 #f)
                    (hashtable-contains? t 97))"
                )
                .unwrap()
                .values,
                ["(97 (0 . old) #f)"]
            );
        }
        vm.eval(expr).unwrap();
    }
}
