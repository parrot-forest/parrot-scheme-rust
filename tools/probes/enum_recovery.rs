//! SDK 消费者。使用 SDK 自带的拒绝分配器，VM 只在创建线程上运行。
#![allow(dead_code)]
include!("../../parrot-scheme-sdk/crates/scheme/tests/fixtures/heap_allocation_probe.rs");
use parrot_scheme_rust::{Cancellation, RunState};
use std::{
    fmt::Write,
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};

fn setup(n: usize) -> Vm {
    let mut vm = Vm::default();
    let mut input = String::from("(define keys '(");
    for i in 0..n {
        write!(input, " s{i}").unwrap();
    }
    input.push_str(")) (define a (make-enumeration keys)) (define b (make-enumeration (reverse keys))) (define saved 'old)");
    vm.eval(&input).unwrap();
    vm.try_collect_garbage().unwrap();
    vm
}

const PROJECT: &str = "(set! saved (enum-set-projection a b))";
fn verify(vm: &mut Vm, code: &str) {
    assert!(!vm.is_running());
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("saved").unwrap().values, ["old"]);
    vm.eval(code).unwrap();
    let check = if code == PROJECT {
        "(enum-set=? saved b)"
    } else {
        "saved"
    };
    assert_eq!(vm.eval(check).unwrap().values, ["#t"]);
    vm.eval("(set! saved 'old)").unwrap();
}

fn deny(width: usize, persistent: bool, destroy: bool) {
    let mut vm = setup(width);
    vm.start(PROJECT).unwrap();
    EXACT_BYTES.store(width, Ordering::Relaxed);
    EXACT_SEEN.store(0, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    LATER_DENIALS.store(0, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm.run_slice(u64::MAX);
    let mut retained = Some(vm);
    if destroy {
        drop(retained.take());
    }
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), width);
    assert_eq!(EXACT_SEEN.load(Ordering::Relaxed), 1);
    let later = LATER_DENIALS.load(Ordering::Relaxed);
    assert_eq!(persistent, later > 0);
    if let Some(mut vm) = retained {
        verify(&mut vm, PROJECT);
    }
    println!("denial\t{width}\t{persistent}\t{destroy}\t{later}");
}

fn cancel(vm: &mut Vm, name: &str, code: &str, round: usize) {
    let token = Cancellation::try_new().unwrap();
    vm.set_cancellation(token.clone()).unwrap();
    vm.start(code).unwrap();
    // 等待多个指令步，避免只测到读取或编译阶段。
    let mut steps = 0;
    for _ in 0..100_000 {
        let before = vm.statistics().instructions;
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        if vm.statistics().instructions != before {
            steps += 1;
        }
        if steps == 128 {
            break;
        }
    }
    assert_eq!(steps, 128);
    let gate = Barrier::new(2);
    let delay = [250, 1000, 4000][round % 3];
    let elapsed = thread::scope(|s| {
        let worker = s.spawn(|| {
            gate.wait();
            thread::sleep(Duration::from_micros(delay));
            let request = Instant::now();
            token.cancel();
            request
        });
        gate.wait();
        let start = Instant::now();
        let result = vm.run_slice(u64::MAX);
        let returned = Instant::now();
        let request = worker.join().unwrap();
        assert!(start <= request && request <= returned);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
        returned.duration_since(request).as_nanos()
    });
    vm.set_cancellation(Cancellation::try_new().unwrap())
        .unwrap();
    verify(vm, code);
    println!("cancel\t{name}\t{round}\t{delay}\t{elapsed}");
}

fn main() {
    limit_injection_to_current_thread();
    for width in [257, 1031, 2053] {
        for persistent in [false, true] {
            for destroy in [false, true] {
                deny(width, persistent, destroy);
            }
        }
    }
    let mut vm = setup(2053);
    for round in 0..24 {
        for (name, code) in [
            ("projection", PROJECT),
            ("subset", "(set! saved (enum-set-subset? a b))"),
            ("equality", "(set! saved (enum-set=? a b))"),
        ] {
            cancel(&mut vm, name, code, round);
        }
    }
}
