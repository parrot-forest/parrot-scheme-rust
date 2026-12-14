use crate::{ErrorKind, RunState, Vm};
use alloc::format;

fn populated() -> Vm {
    let mut vm = Vm::default();
    vm.eval(
        "(define kept 'old)
             (define t (make-eqv-hashtable))
             (do ((i 0 (+ 1 i))) ((= i 97))
               (hashtable-set! t i (cons i 42)))",
    )
    .unwrap();
    vm
}

fn snapshot(name: &str, expr: &str) {
    let mut vm = populated();
    vm.start(expr).unwrap();
    let mut pauses = 0;
    for _ in 0..50_000 {
        if vm.native_work.as_ref().is_some_and(|w| w.name() == name) {
            pauses += 1;
            vm.try_collect_garbage().unwrap();
        }
        if let RunState::Complete(result) = vm.run_language_slice_for_test(1).unwrap() {
            assert_eq!(result.values, ["#t"], "{name}");
            assert_eq!(
                pauses, 3,
                "{name} must yield after each full block of 32 entries"
            );
            return;
        }
    }
    panic!("snapshot did not finish: {name}");
}

#[test]
fn table_copy_yields_and_shares_values_without_aliasing_the_table() {
    snapshot(
        "hashtable-copy",
        "(let ((c (hashtable-copy t #t)))
          (and (= (hashtable-size c) 97)
               (eq? (hashtable-ref t 93 #f) (hashtable-ref c 93 #f))
               (begin (hashtable-delete! c 93)
                      (and (= (hashtable-size c) 96) (hashtable-contains? t 93)))))",
    );
}

#[test]
fn table_keys_yield_and_keep_the_enumerated_keys() {
    snapshot(
        "hashtable-keys",
        "(let ((v (hashtable-keys t)))
          (and (= (vector-length v) 97)
               (= (apply + (vector->list v)) 4656)))",
    );
}

#[test]
fn table_entries_yield_and_preserve_column_association() {
    snapshot(
        "%table-entries",
        "(call-with-values (lambda () (hashtable-entries t))
          (lambda (ks vs)
            (and (= (vector-length ks) 97) (= (vector-length vs) 97)
                 (for-all (lambda (k v) (and (= k (car v)) (= 42 (cdr v))))
                          (vector->list ks) (vector->list vs)))))",
    );
}

#[test]
fn table_snapshots_cancel_before_publication_and_retry_on_the_same_vm() {
    for (name, expr) in [
        ("hashtable-copy", "(hashtable-size (hashtable-copy t))"),
        ("hashtable-keys", "(vector-length (hashtable-keys t))"),
        (
            "%table-entries",
            "(call-with-values (lambda () (hashtable-entries t)) (lambda (k v) (vector-length v)))",
        ),
    ] {
        let mut vm = populated();
        for pause in 1..=3 {
            vm.start(&format!("(set! kept {expr})")).unwrap();
            let mut seen = 0;
            for _ in 0..8192 {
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
                vm.eval("(list kept (hashtable-size t))").unwrap().values,
                ["(old 97)"]
            );
            assert_eq!(vm.eval(expr).unwrap().values, ["97"]);
        }
    }
}

#[test]
fn table_snapshot_boundaries_charge_once_and_finish_in_exact_blocks() {
    use super::{Snapshot, snapshot_fixture, table_ref};
    use crate::{
        ResourceLimits,
        heap::{Object, Value},
        resources::ResourceBudget,
    };
    for width in [0usize, 1, 31, 32, 33, 63, 64, 65, 97, 65536] {
        for name in ["hashtable-keys", "%table-entries", "hashtable-copy"] {
            let mut vm = Vm::default();
            let table = snapshot_fixture(&mut vm, width, Value::Boolean(true)).unwrap();
            vm.attach_budget(Some(
                ResourceBudget::new(ResourceLimits {
                    work_units: width.max(1) as u64,
                    allocation_bytes: 1 << 26,
                    source_bytes: 0,
                    snapshot_bytes: 0,
                })
                .unwrap(),
            ));
            let mut work = Snapshot::new(&vm, name, core::slice::from_ref(&table)).unwrap();
            let charged = vm.resources();
            assert_eq!(charged.work_units, width as u64);
            assert_eq!(charged.allocation_bytes, 16 + 24 * width as u64);
            let steps = width.div_ceil(32).max(1);
            for _ in 1..steps {
                assert!(work.advance(&mut vm).unwrap().is_none());
                assert_eq!(vm.resources().work_units, charged.work_units);
                assert_eq!(vm.resources().allocation_bytes, charged.allocation_bytes);
            }
            let result = work.advance(&mut vm).unwrap().unwrap();
            assert_eq!(vm.resources().work_units, charged.work_units);
            match name {
                "hashtable-copy" => {
                    let copied = table_ref(&vm, &result).unwrap();
                    assert_eq!(copied.entries.len(), width);
                    assert!(!copied.mutable);
                }
                "hashtable-keys" => assert!(
                    matches!(vm.heap.get(&result),Ok(Object::Vector(v,true)) if v.len()==width)
                ),
                _ => {
                    let Object::Vector(columns, true) = vm.heap.get(&result).unwrap() else {
                        panic!()
                    };
                    assert_eq!(columns.len(), 2);
                    for col in columns {
                        assert!(
                            matches!(vm.heap.get(col),Ok(Object::Vector(v,true)) if v.len()==width)
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn table_snapshot_rejects_revision_changes_before_publication() {
    use super::{Snapshot, snapshot_fixture};
    use crate::heap::Value;
    for name in ["hashtable-keys", "%table-entries", "hashtable-copy"] {
        let mut vm = Vm::default();
        let input = snapshot_fixture(&mut vm, 33, Value::Boolean(true)).unwrap();
        let args = core::slice::from_ref(&input);
        let mut work = Snapshot::new(&vm, name, args).unwrap();
        assert!(work.advance(&mut vm).unwrap().is_none());
        super::call_retained(&mut vm, "hashtable-clear!", args).unwrap();
        assert_eq!(
            work.advance(&mut vm).unwrap_err().kind,
            ErrorKind::Assertion
        );
        assert!(super::table_ref(&vm, &input).unwrap().entries.is_empty());
    }
}
