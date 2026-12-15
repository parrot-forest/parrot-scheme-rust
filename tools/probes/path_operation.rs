#![allow(dead_code)]
include!("heap_allocation_probe.rs");
use parrot_scheme_rust::{Engine, EngineConfig};

fn trial(
    root: &std::path::Path,
    op: &str,
    expression: &str,
    steps: u64,
    index: usize,
    persistent: bool,
) -> usize {
    let filename = root.join("path.txt");
    let original = b"retained file content";
    let dir_count = || std::fs::read_dir("/proc/self/fd").unwrap().count();
    let mut engine = Engine::new(
        EngineConfig::default()
            .with_working_directory(root)
            .unwrap(),
    );
    let s = engine.interaction().unwrap();
    std::fs::write(&filename, original).unwrap();
    let before = dir_count();
    s.start("path.ss", expression).unwrap();
    for _ in 0..3000 {
        if s.event().unwrap().operation == op {
            break;
        }
        assert!(!s.pump(1).unwrap().is_terminal());
    }
    assert_eq!(s.event().unwrap().operation, op);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(index, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = s.pump(steps);
    ACTIVE.store(false, Ordering::Relaxed);
    let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed) != 0, index != 0);
    if index == 0 {
        result.unwrap();
        while !s.pump(32).unwrap().is_terminal() {}
        assert_eq!(s.result().unwrap().values, ["#t"]);
        match op {
            "CALL %file-open" => assert!(std::fs::read(&filename).unwrap().is_empty()),
            "CALL delete-file" => assert!(!filename.exists()),
            _ => assert_eq!(std::fs::read(&filename).unwrap(), original),
        }
    } else {
        assert_eq!(
            std::fs::read(&filename).unwrap(),
            original,
            "{op} {index} {persistent}"
        );
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(s.evaluate("resume.ss", "(+ 40 2)").unwrap().values, ["42"]);
    }
    if filename.exists() {
        std::fs::remove_file(filename).unwrap();
    }
    assert_eq!(before, dir_count());
    count
}
fn main() {
    limit_injection_to_current_thread();
    let root = std::env::temp_dir().join(format!("scheme-path-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    for (op, expression, steps) in [
        (
            "CALL %file-open",
            r#"(let ((p (open-file-output-port "path.txt" (file-options no-fail)))) (close-port p) #t)"#,
            5,
        ),
        ("CALL file-exists?", r#"(file-exists? "path.txt")"#, 1),
        (
            "CALL delete-file",
            r#"(begin (delete-file "path.txt") #t)"#,
            1,
        ),
    ] {
        let count = trial(&root, op, expression, steps, 0, false);
        println!("{op} steps={steps} allocations={count}");
        assert!(count >= 2);
        for i in 1..=count {
            for sustained in [false, true] {
                trial(&root, op, expression, steps, i, sustained);
            }
        }
        println!("{op} denials={} preserved=true resume=ok", count * 2);
    }
    std::fs::remove_dir(root).unwrap();
}
