use parrot_scheme_rust::{Datum, HostType, Root, Vm};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

struct Tracked {
    drops: Arc<AtomicUsize>,
    owner: std::thread::ThreadId,
}
impl Drop for Tracked {
    fn drop(&mut self) {
        assert_eq!(std::thread::current().id(), self.owner);
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

fn main() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Root>();
    let mut vm = Vm::default();
    let kind = HostType::<Tracked>::new("root-concurrency").unwrap();
    let drops = Arc::new(AtomicUsize::new(0));
    let owner = std::thread::current().id();
    let rounds = 32;
    for round in 0..rounds {
        let root = vm
            .import_reference(kind.wrap(Tracked {
                drops: drops.clone(),
                owner,
            }).unwrap())
            .unwrap();
        let start = Arc::new(Barrier::new(3));
        let release = Arc::new(Barrier::new(3));
        let mut workers = Vec::new();
        for _ in 0..2 {
            let retained = root.clone();
            let begin = start.clone();
            let end = release.clone();
            workers.push(std::thread::spawn(move || {
                begin.wait();
                for _ in 0..2048 {
                    let first = retained.clone();
                    let second = first.clone();
                    assert_eq!(first, second);
                    drop((first, second));
                }
                end.wait();
                // Both remaining owners retire on worker threads while GC runs.
                drop(retained);
            }));
        }
        drop(root);
        start.wait();
        for _ in 0..32 {
            let temporary = vm.import_value(&Datum::Boolean(true), false).unwrap();
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.export_value(&temporary).unwrap(), Datum::Boolean(true));
            drop(temporary);
            assert_eq!(drops.load(Ordering::SeqCst), round);
        }
        release.wait();
        for _ in 0..32 {
            let temporary = vm.import_value(&Datum::Boolean(false), false).unwrap();
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.export_value(&temporary).unwrap(), Datum::Boolean(false));
            drop(temporary);
        }
        for worker in workers {
            worker.join().unwrap();
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(drops.load(Ordering::SeqCst), round + 1);
        assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    }
    let late = vm.import_value(&Datum::Boolean(true), false).unwrap();
    drop(vm);
    let copy = late.clone();
    assert_eq!(late, copy);
    drop((late, copy));
    println!("{rounds}\t{}\ttrue", drops.load(Ordering::SeqCst));
}
