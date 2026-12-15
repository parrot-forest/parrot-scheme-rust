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

fn trial(root: &std::path::Path, index: usize, persistent: bool, existing: bool) -> usize {
    let mut engine = Engine::new(EngineConfig::default());
    let s = engine.interaction().unwrap();
    let file = root.join("sentinel.txt");
    let sentinel = b"keep this data";
    let file = if existing {
        file
    } else {
        file.with_extension(format!("create-{index}-{persistent}"))
    };
    if existing {
        std::fs::write(&file, sentinel).unwrap();
    } else {
        assert!(!file.exists());
    }
    let filename = file
        .to_str()
        .unwrap()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let source = format!(
        "(let ((p (open-file-output-port \"{filename}\" (file-options no-fail)))) (close-port p) #t)"
    );
    let before = descriptors();
    s.start("open.ss", &source).unwrap();
    for _ in 0..3000 {
        if s.event().unwrap().operation == "CALL %file-open" {
            break;
        }
        assert!(!s.pump(1).unwrap().is_terminal());
    }
    assert_eq!(s.event().unwrap().operation, "CALL %file-open");
    let result = inject(index, persistent, || s.pump(5));
    let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
    if index == 0 {
        result.unwrap();
        while !s.pump(32).unwrap().is_terminal() {}
        assert_eq!(s.result().unwrap().values, ["#t"]);
        assert!(std::fs::read(&file).unwrap().is_empty());
    } else {
        let e = result.unwrap_err();
        assert_eq!(e.kind, ErrorKind::Resource);
        if existing {
            assert_eq!(std::fs::read(&file).unwrap(), sentinel);
        } else {
            assert!(!file.exists());
        }
        assert_eq!(s.evaluate("next.ss", "42").unwrap().values, ["42"]);
    }
    assert_eq!(descriptors(), before);
    if file.exists() {
        std::fs::remove_file(file).unwrap();
    }
    count
}
fn main() {
    limit_injection_to_current_thread();
    let root = std::env::temp_dir().join(format!("scheme-open-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    for existing in [true, false] {
        let n = trial(&root, 0, false, existing);
        assert!(n >= 5);
        for i in 1..=n {
            for p in [false, true] {
                trial(&root, i, p, existing);
            }
        }
        println!(
            "existing={existing} allocations={n} refusals={} preserved=true retry=ok",
            2 * n
        );
    }
    std::fs::remove_dir(root).unwrap();
}
