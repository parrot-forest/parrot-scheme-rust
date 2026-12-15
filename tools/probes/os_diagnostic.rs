#![allow(dead_code)]
include!("heap_allocation_probe.rs");
use parrot_scheme_rust::{FileErrorKind, FileOptions, FileSystem, OsFileSystem};

fn probe(path: &str, exists: bool, seq: usize, persistent: bool) -> usize {
    let options = FileOptions {
        input: !exists,
        output: exists,
        no_create: !exists,
        no_fail: false,
        no_truncate: false,
    };
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(seq, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let error = OsFileSystem.open(path, options).err();
    ACTIVE.store(false, Ordering::Relaxed);
    let error = error.unwrap();
    let n = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed) != 0, seq != 0);
    if seq == 1 {
        assert!(matches!(error.kind, FileErrorKind::Read));
    } else {
        if exists {
            assert!(matches!(error.kind, FileErrorKind::AlreadyExists));
        } else {
            assert!(matches!(error.kind, FileErrorKind::NotFound));
        }
        if seq == 0 {
            assert!(error.message.contains("(os error "));
        } else {
            assert!(error.message.is_empty());
        }
    }
    n
}
fn main() {
    limit_injection_to_current_thread();
    let root = std::env::temp_dir().join(format!("scheme-os-report-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("check");
    for exists in [false, true] {
        if exists {
            std::fs::write(&path, b"safe").unwrap();
        }
        let n = probe(path.to_str().unwrap(), exists, 0, false);
        assert!(n >= 2);
        for i in 1..=n {
            for persistent in [false, true] {
                probe(path.to_str().unwrap(), exists, i, persistent);
                if exists {
                    assert_eq!(std::fs::read(&path).unwrap(), b"safe");
                } else {
                    assert!(!path.exists());
                }
            }
        }
        println!(
            "exists={exists} allocations={n} refusals={} typed_diagnostics={}",
            n * 2,
            (n - 1) * 2
        );
    }
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(root).unwrap();
}
