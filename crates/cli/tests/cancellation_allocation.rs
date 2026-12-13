use parrot_scheme_rust::{Cancellation, ErrorKind};
use parrot_scheme_rust_cli::{formatter::format_source, language_document::LanguageDocument};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    process::Command,
};

#[derive(Clone, Copy, Default)]
struct Injection {
    bytes: usize,
    alignment: usize,
    reject: bool,
    persistent: bool,
    requests: usize,
    denied: usize,
    first_bytes: usize,
    first_alignment: usize,
    skip: usize,
    matches: usize,
}

thread_local! {
    static ACTIVE: Cell<Option<Injection>> = const { Cell::new(None) };
}

fn deny(layout: Layout) -> bool {
    ACTIVE.with(|active| {
        let Some(mut state) = active.get() else {
            return false;
        };
        state.requests += 1;
        if state.requests == 1 {
            state.first_bytes = layout.size();
            state.first_alignment = layout.align();
        }
        let matching = layout.size() == state.bytes && layout.align() == state.alignment;
        state.matches += usize::from(matching);
        let reject = state.reject
            && ((state.denied == 0 && matching && state.matches > state.skip)
                || (state.denied > 0 && state.persistent));
        state.denied += usize::from(reject);
        active.set(Some(state));
        reject
    })
}

struct Allocator;

unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if deny(layout) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(layout) }
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if deny(layout) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc_zeroed(layout) }
        }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if deny(Layout::from_size_align(size, layout.align()).unwrap()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(pointer, layout, size) }
        }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

fn mode(name: &str) -> Option<bool> {
    match std::env::var("PARROT_SCHEME_CLI_CANCEL_DENIAL") {
        Ok(value) => Some(match value.as_str() {
            "once" => false,
            "persistent" => true,
            _ => panic!("unknown allocation denial mode"),
        }),
        Err(_) => {
            for value in ["once", "persistent"] {
                let result = Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", name, "--nocapture"])
                    .env("PARROT_SCHEME_CLI_CANCEL_DENIAL", value)
                    .output()
                    .unwrap();
                assert!(
                    result.status.success(),
                    "{value}: {:?}\n{}\n{}",
                    result.status,
                    String::from_utf8_lossy(&result.stdout),
                    String::from_utf8_lossy(&result.stderr)
                );
            }
            None
        }
    }
}

fn reject_token(persistent: bool) {
    ACTIVE.set(Some(Injection::default()));
    let token = Cancellation::try_new();
    let trace = ACTIVE.replace(None).unwrap();
    drop(token.unwrap());
    assert_eq!(trace.requests, 1);
    assert!(trace.first_bytes > 0);
    // 同时核对大小与对齐，避免把同长度 SHA 文本当成令牌控制块。
    ACTIVE.set(Some(Injection {
        bytes: trace.first_bytes,
        alignment: trace.first_alignment,
        reject: true,
        persistent,
        ..Default::default()
    }));
}

#[test]
fn formatting_reports_token_denial_and_retries() {
    let Some(persistent) = mode("formatting_reports_token_denial_and_retries") else {
        return;
    };
    const SOURCE: &str = "(define (f x)\n(+ x 1))\n";
    reject_token(persistent);
    let result = format_source("memory.ss", SOURCE);
    let trace = ACTIVE.replace(None).unwrap();
    assert!(trace.denied > 0);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(
        error.message,
        if persistent {
            ""
        } else {
            "Cancellation token allocation failed"
        }
    );
    assert_eq!(
        format_source("memory.ss", SOURCE).unwrap(),
        "(define (f x)\n  (+ x 1))\n"
    );
}

#[test]
fn document_retains_source_and_diagnostic_during_token_denial() {
    let Some(persistent) = mode("document_retains_source_and_diagnostic_during_token_denial")
    else {
        return;
    };
    const URI: &str = "file:///memory.ss";
    const SOURCE: &str = "(define preserved-value 17)\npreserved-value\n; keep the source payload distinct from token storage\n";
    let retained = LanguageDocument::new(URI, 9, SOURCE);
    assert!(retained.diagnostics.is_empty());
    reject_token(persistent);
    let failed = LanguageDocument::new(URI, 10, SOURCE);
    let trace = ACTIVE.replace(None).unwrap();
    assert!(trace.denied > 0);
    assert_eq!(failed.uri, URI);
    assert_eq!(failed.text, SOURCE);
    assert_eq!(failed.sha256, retained.sha256);
    assert_eq!(failed.version, 10);
    assert_eq!(failed.indexed_nodes, 0);
    assert!(failed.declarations.is_empty());
    assert_eq!(failed.diagnostics.len(), 1);
    let diagnostic = &failed.diagnostics[0];
    assert_eq!(diagnostic.code, "resource");
    assert_eq!(diagnostic.version, 10);
    assert_eq!(diagnostic.source_sha256, failed.sha256);
    assert_eq!(diagnostic.start.line, 0);
    assert_eq!(diagnostic.start.character, 0);
    assert_eq!(diagnostic.end, diagnostic.start);
    assert!(!diagnostic.source_encoding_invalid);
    assert_eq!(
        diagnostic.message,
        if persistent {
            ""
        } else {
            "Cancellation token allocation failed"
        }
    );
    assert_eq!(retained.declarations.len(), 1);
    assert!(retained.diagnostics.is_empty());
    let retried = LanguageDocument::new(URI, 11, SOURCE);
    assert!(retried.diagnostics.is_empty());
    assert_eq!(retried.declarations.len(), 1);
    assert_eq!(retried.declarations[0].name, "preserved-value");
    assert_eq!(retried.references.len(), retained.references.len());
}

#[test]
fn document_digest_failure_keeps_metadata_and_reports_resource() {
    let Some(persistent) = mode("document_digest_failure_keeps_metadata_and_reports_resource")
    else {
        return;
    };
    const URI: &str = "file:///digest.ss";
    const SOURCE: &str = "(define 摘要 17)\r\n摘要\n";
    let expected = parrot_scheme_rust::SourceIdentity::text(URI, SOURCE).sha256;
    for skip in 0..2 {
        ACTIVE.set(Some(Injection {
            bytes: 64,
            alignment: 1,
            reject: true,
            persistent,
            skip,
            ..Default::default()
        }));
        let failed = LanguageDocument::new(URI, 12, SOURCE);
        let trace = ACTIVE.replace(None).unwrap();
        assert!(trace.denied > 0);
        assert_eq!(failed.uri, URI);
        assert_eq!(failed.text, SOURCE);
        assert_eq!(failed.version, 12);
        assert_eq!(failed.indexed_nodes, 0);
        assert_eq!(
            failed.sha256.as_deref(),
            (skip != 0).then_some(expected.as_str())
        );
        assert_eq!(failed.diagnostics.len(), 1);
        let diagnostic = &failed.diagnostics[0];
        assert_eq!(diagnostic.code, "resource");
        assert_eq!(diagnostic.version, 12);
        assert_eq!(diagnostic.source_sha256, None);
        assert!(!diagnostic.source_encoding_invalid);
        assert_eq!(diagnostic.start.line, 0);
        assert_eq!(diagnostic.start.character, 0);
        assert_eq!(diagnostic.start, diagnostic.end);
        assert_eq!(failed.position(SOURCE.encode_utf16().count()).line, 2);
        assert_eq!(
            diagnostic.message,
            if persistent {
                ""
            } else if skip == 0 {
                "Cannot allocate source digest"
            } else {
                "Cannot allocate document diagnostic digest"
            }
        );
        let retried = LanguageDocument::new(URI, 13, SOURCE);
        assert!(retried.diagnostics.is_empty());
        assert_eq!(retried.sha256.as_deref(), Some(expected.as_str()));
        assert_eq!(retried.declarations[0].name, "摘要");
    }
}

#[test]
fn document_does_not_allocate_a_redundant_shared_source_copy() {
    let source = format!(";{}\n(define retained 17)\nretained\n", "x".repeat(50_297));
    ACTIVE.set(Some(Injection::default()));
    let old_copy = std::sync::Arc::<str>::from(source.as_str());
    let layout = ACTIVE.replace(None).unwrap();
    drop(old_copy);
    assert_eq!(layout.requests, 1);
    ACTIVE.set(Some(Injection {
        bytes: layout.first_bytes,
        alignment: layout.first_alignment,
        reject: true,
        persistent: true,
        ..Default::default()
    }));
    let document = LanguageDocument::new("file:///source.ss", 14, &source);
    let trace = ACTIVE.replace(None).unwrap();
    assert_eq!(trace.matches, 0);
    assert_eq!(trace.denied, 0);
    assert!(document.diagnostics.is_empty());
    assert_eq!(document.text, source);
    assert_eq!(document.declarations[0].name, "retained");
    assert_eq!(
        document.sha256.unwrap(),
        parrot_scheme_rust::SourceIdentity::text("source.ss", &source).sha256
    );
}
