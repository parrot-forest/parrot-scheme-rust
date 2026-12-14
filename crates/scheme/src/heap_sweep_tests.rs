use super::*;
use alloc::{sync::Arc, vec};
use core::sync::atomic::{AtomicUsize, Ordering};

struct Retire {
    count: Arc<AtomicUsize>,
    cancel: crate::Cancellation,
}

impl Drop for Retire {
    fn drop(&mut self) {
        if self.count.fetch_add(1, Ordering::SeqCst) == 0 {
            self.cancel.cancel();
        }
    }
}

#[test]
fn cancellation_during_sweep_keeps_roots_and_allows_reuse_and_retry() {
    let mut heap = Heap::new(9000, 64 << 20);
    let token = crate::Cancellation::default();
    let count = Arc::new(AtomicUsize::new(0));
    let kind = crate::HostType::new("retire").unwrap();
    let keep = heap
        .alloc(Object::Pair(Value::Nil, Value::Nil, true))
        .unwrap();
    for _ in 0..8192 {
        heap.alloc(Object::HostReference(
            kind.wrap(Retire {
                count: count.clone(),
                cancel: token.clone(),
            })
            .unwrap(),
        ))
        .unwrap();
    }
    let before = heap.bytes;
    let stopped = heap.collect_with_code(
        vec![keep.clone()].into(),
        Worklist::new(),
        &[],
        Some(&token),
    );
    let retired = count.load(Ordering::SeqCst);
    assert_eq!(retired, 1, "cancellation must precede the next host drop");
    assert_eq!(stopped.unwrap_err().kind, crate::ErrorKind::Cancelled);
    assert_eq!(heap.collections, 0);
    assert_eq!(heap.free.len(), retired);
    assert_eq!(heap.live, 8193 - retired);
    assert_eq!(
        heap.bytes,
        heap.slots.iter().map(|s| s.bytes).sum::<usize>()
    );
    assert!(heap.bytes < before);
    let prior_slots = heap.slots.len();
    let new = heap
        .alloc(Object::Pair(keep.clone(), Value::Nil, false))
        .unwrap();
    assert_eq!(heap.slots.len(), prior_slots);
    heap.collect(vec![new.clone()]);
    assert_eq!(count.load(Ordering::SeqCst), 8192);
    assert!(heap.get(&new).is_ok() && heap.get(&keep).is_ok());
    assert_eq!(heap.live, 2);
    heap.free.sort_unstable();
    assert_eq!(heap.free.len(), prior_slots - 2);
    assert!(heap.free.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn explicit_single_gc_units_separate_host_drops_and_preserve_live_references() {
    use core::num::NonZeroUsize;
    let mut vm = crate::Vm::default();
    let token = crate::Cancellation::default();
    let count = Arc::new(AtomicUsize::new(0));
    let kind = crate::HostType::new("owned").unwrap();
    let make = || {
        kind.wrap(Retire {
            count: count.clone(),
            cancel: token.clone(),
        })
        .unwrap()
    };
    let keep = vm.import_reference(make()).unwrap();
    for _ in 0..129 {
        drop(vm.import_reference(make()).unwrap());
    }
    let mut done = false;
    for _ in 0..10000 {
        let before = count.load(Ordering::SeqCst);
        let ready = vm
            .collect_garbage_slice(NonZeroUsize::MIN)
            .unwrap()
            .is_ready();
        assert!(count.load(Ordering::SeqCst) - before <= 1);
        if ready {
            done = true;
            break;
        }
    }
    assert!(done);
    assert_eq!(count.load(Ordering::SeqCst), 129);
    let external = vm.export_reference(&keep).unwrap();
    drop(keep);
    vm.try_collect_garbage().unwrap();
    assert!(kind.accepts(&external));
    assert_eq!(count.load(Ordering::SeqCst), 129);
    drop(external);
    assert_eq!(count.load(Ordering::SeqCst), 130);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn cancellation_during_automatic_sweep_preserves_owner_cleanup_and_closure() {
    let mut vm = crate::Vm::default();
    let closure = vm
        .eval("(let ((n 39)) (lambda () (set! n (+ n 3)) n))")
        .unwrap()
        .objects
        .remove(0);
    vm.start("(+ 100 1)").unwrap();
    vm.limits.gc_interval = 0;
    let count = Arc::new(AtomicUsize::new(0));
    let kind = crate::HostType::new("retire").unwrap();
    for _ in 0..512 {
        vm.heap
            .alloc(Object::HostReference(
                kind.wrap(Retire {
                    count: count.clone(),
                    cancel: vm.cancellation.clone(),
                })
                .unwrap(),
            ))
            .unwrap();
    }
    let instructions = vm.statistics().instructions;
    let error = (0..10_000)
        .find_map(|_| {
            let result = vm.run_slice(1);
            assert_eq!(vm.statistics().instructions, instructions);
            match result {
                Err(error) => Some(error),
                Ok(crate::RunState::Yielded) => None,
                Ok(_) => panic!("sweep did not observe cancellation before execution"),
            }
        })
        .expect("automatic sweep did not reach the cancelling destructor");
    assert_eq!(error.kind, crate::ErrorKind::Cancelled);
    assert!(!vm.is_running());
    let at_return = count.load(Ordering::SeqCst);
    assert_eq!(at_return, 1);
    assert!(vm.has_deferred_collection());
    let mut completed = false;
    for _ in 0..10_000 {
        if vm
            .collect_garbage_slice(core::num::NonZeroUsize::MIN)
            .unwrap()
            .is_ready()
        {
            completed = true;
            break;
        }
        assert_eq!(vm.statistics().instructions, instructions);
    }
    assert!(completed);
    assert!(!vm.has_deferred_collection());
    assert_eq!(count.load(Ordering::SeqCst), 512);
    vm.set_cancellation(crate::Cancellation::default()).unwrap();
    assert_eq!(vm.call_value(&closure, &[]).unwrap().values, ["42"]);
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.call_value(&closure, &[]).unwrap().values, ["45"]);
}

#[cfg(panic = "unwind")]
#[test]
fn unwinding_host_drop_releases_the_slot_and_its_charge_once() {
    extern crate std;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    struct Failing(Arc<AtomicUsize>);
    impl Drop for Failing {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
            panic!("host drop");
        }
    }

    let count = Arc::new(AtomicUsize::new(0));
    let kind = crate::HostType::new("unwind").unwrap();
    let mut heap = Heap::new(2, 1 << 20);
    let keep = heap
        .alloc(Object::Pair(Value::Nil, Value::Nil, true))
        .unwrap();
    let initial = heap.bytes;
    heap.alloc(Object::HostReference(
        kind.wrap(Failing(count.clone())).unwrap(),
    ))
    .unwrap();
    let slots = heap.slots.len();
    let result = catch_unwind(AssertUnwindSafe(|| heap.collect(vec![keep.clone()])));
    assert!(result.is_err());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(heap.live, 1);
    assert_eq!(heap.bytes, initial);
    assert_eq!(heap.free.len(), 1);
    let replacement = heap
        .alloc(Object::Pair(keep.clone(), Value::Nil, true))
        .unwrap();
    assert_eq!(heap.slots.len(), slots);
    heap.collect(vec![replacement.clone()]);
    assert!(heap.get(&keep).is_ok() && heap.get(&replacement).is_ok());
    heap.collect(vec![]);
    assert_eq!(heap.live, 0);
    assert_eq!(heap.bytes, 0);
    assert_eq!(heap.free.len(), slots);
    assert_eq!(count.load(Ordering::SeqCst), 1);
}
