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
    assert!(
        (1..=64).contains(&retired),
        "retired {retired} before returning"
    );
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
    assert!((1..=64).contains(&at_return));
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
