//! Measure the impact of synchronous host destructors on explicit GC slices.
use parrot_scheme_rust::{HostType, Vm};
use std::{
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

struct Payload {
    count: Arc<AtomicUsize>,
    delay_us: u64,
}
impl Drop for Payload {
    fn drop(&mut self) {
        if self.delay_us > 0 {
            thread::sleep(Duration::from_micros(self.delay_us));
        }
        self.count.fetch_add(1, Ordering::SeqCst);
    }
}

fn main() {
    let kind = HostType::<Payload>::new("host-reclamation").unwrap();
    println!("count,delay_us,round,steps,max_drops,max_ns,total_ns");
    for n in [1, 16, 64, 129] {
        for delay_us in [0, 1000] {
            for round in 0..5 {
                let mut vm = Vm::default();
                let drops = Arc::new(AtomicUsize::new(0));
                let mut make = || {
                    vm.import_reference(
                        kind.wrap(Payload {
                            count: drops.clone(),
                            delay_us,
                        })
                        .unwrap(),
                    )
                    .unwrap()
                };
                let root = make();
                for _ in 0..n {
                    drop(make());
                }
                let mut steps = 0;
                let mut max_ns = 0;
                let mut max_drops = 0;
                assert_eq!(drops.load(Ordering::SeqCst), 0);
                let start = Instant::now();
                loop {
                    let before = drops.load(Ordering::SeqCst);
                    let tick = Instant::now();
                    let complete = vm
                        .collect_garbage_slice(NonZeroUsize::MIN)
                        .unwrap()
                        .is_ready();
                    let elapsed = tick.elapsed().as_nanos();
                    max_ns = max_ns.max(elapsed);
                    max_drops = max_drops.max(drops.load(Ordering::SeqCst) - before);
                    steps += 1;
                    assert!(steps < 100_000);
                    if complete {
                        break;
                    }
                }
                let total_ns = start.elapsed().as_nanos();
                assert_eq!(drops.load(Ordering::SeqCst), n);
                assert!(kind.accepts(&vm.export_reference(&root).unwrap()));
                drop(root);
                vm.try_collect_garbage().unwrap();
                assert_eq!(drops.load(Ordering::SeqCst), n + 1);
                assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
                println!("{n},{delay_us},{round},{steps},{max_drops},{max_ns},{total_ns}");
            }
        }
    }
}
