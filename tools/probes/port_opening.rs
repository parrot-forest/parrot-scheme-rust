#![allow(dead_code)]
// Build beside the SDK's tests/fixtures/heap_allocation_probe.rs.
include!("heap_allocation_probe.rs");

fn inject<T>(index: usize, persistent: bool, op: impl FnOnce() -> T) -> T {
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(index, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = op();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed) != 0, index != 0);
    result
}

use parrot_scheme_rust::{Engine, EngineConfig};
fn descriptors() -> usize {
    std::fs::read_dir("/proc/self/fd").unwrap().count()
}

fn exercise(
    action: &str,
    mode: &str,
    transcode: bool,
    index: usize,
    persist: bool,
    cancel: bool,
) -> usize {
    let mut engine = Engine::new(EngineConfig::default());
    let s = engine.interaction().unwrap();
    let directory = std::env::current_dir().unwrap();
    let baseline = descriptors();
    let keep = directory.join("kept.bin");
    s.evaluate(
        "keep.ss",
        &format!(
            "(define kept (open-file-output-port \"{}\" (file-options no-fail)))",
            keep.display()
        ),
    )
    .unwrap();
    assert_eq!(descriptors(), baseline + 1);
    let file = directory.join("trial.bin");
    let tx = if transcode {
        "(native-transcoder)"
    } else {
        "#f"
    };
    let source = format!(
        "(let ((p (open-file-output-port \"{}\" (file-options no-fail) (buffer-mode {mode}) {tx}))) (let ((m (output-port-buffer-mode p))) (close-port p) m))",
        file.display()
    );
    s.start("trial.ss", &source).unwrap();
    for _ in 0..5000 {
        if s.event().unwrap().operation == action {
            break;
        }
        assert!(!s.pump(1).unwrap().is_terminal());
    }
    assert_eq!(s.event().unwrap().operation, action);
    assert_eq!(descriptors(), baseline + 2);
    let mut n = 0;
    if cancel {
        s.cancel().unwrap();
        assert_eq!(s.pump(1).unwrap_err().kind, ErrorKind::Cancelled);
    } else {
        let result = inject(index, persist, || s.pump(1));
        n = PRINT_ALLOCATION.load(Ordering::Relaxed);
        if index == 0 {
            result.unwrap();
            while !s.pump(32).unwrap().is_terminal() {}
            assert_eq!(s.result().unwrap().values, [mode]);
        } else {
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            if action == "CALL %file-buffer-mode!" && index == 3 {
                assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), mode.len());
            }
        }
    }
    assert_eq!(descriptors(), baseline + 1);
    assert_eq!(
        s.evaluate("next.ss", "(put-u8 kept 43) (close-port kept) 43")
            .unwrap()
            .values,
        ["43"]
    );
    assert_eq!(std::fs::read(keep).unwrap(), [43]);
    assert_eq!(descriptors(), baseline);
    n
}
fn main() {
    limit_injection_to_current_thread();
    let mut denied = 0;
    let mut cancelled = 0;
    for mode in ["line", "block", "none"] {
        for tx in [false, true] {
            for action in [
                "CALL %file-associate",
                "CALL %file-buffer-mode!",
                "CALL transcoded-port",
            ] {
                if action == "CALL transcoded-port" && !tx {
                    continue;
                }
                let n = exercise(action, mode, tx, 0, false, false);
                println!("mode={mode} tx={tx} action={action} allocations={n}");
                exercise(action, mode, tx, 0, false, true);
                cancelled += 1;
                for i in 1..=n {
                    for persist in [false, true] {
                        exercise(action, mode, tx, i, persist, false);
                        denied += 1;
                    }
                }
            }
        }
    }
    println!("refusals={denied} cancellations={cancelled} old_port_preserved=true");
}
