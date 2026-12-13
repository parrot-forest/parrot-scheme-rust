use parrot_scheme_rust::{
    ErrorKind, FileError, FileErrorKind, FileHandle, FileOptions, FileResult, FileSystem, Vm,
};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct FaultFs(Arc<Mutex<Vec<String>>>);
struct Handle {
    events: Arc<Mutex<Vec<String>>>,
    name: String,
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.events
            .lock()
            .unwrap()
            .push(format!("drop:{}", self.name));
    }
}
impl FileHandle for Handle {
    fn read(&mut self, _: &mut [u8]) -> FileResult<usize> {
        Ok(0)
    }
    fn write(&mut self, bytes: &[u8]) -> FileResult<usize> {
        Ok(bytes.len())
    }
    fn position(&mut self) -> FileResult<u64> {
        Ok(0)
    }
    fn seek(&mut self, _: u64) -> FileResult<()> {
        Ok(())
    }
    fn close(self: Box<Self>) -> FileResult<()> {
        self.events
            .lock()
            .unwrap()
            .push(format!("close:{}", self.name));
        if self.name.starts_with("fail") {
            Err(FileError {
                kind: FileErrorKind::Write,
                message: format!("injected close failure: {}", self.name),
            })
        } else {
            Ok(())
        }
    }
}
impl FileSystem for FaultFs {
    fn open(&self, name: &str, _: FileOptions) -> FileResult<Box<dyn FileHandle>> {
        self.0.lock().unwrap().push(format!("open:{name}"));
        Ok(Box::new(Handle {
            events: self.0.clone(),
            name: name.into(),
        }))
    }
    fn exists(&self, _: &str) -> FileResult<bool> {
        Ok(true)
    }
    fn delete(&self, _: &str) -> FileResult<()> {
        Ok(())
    }
}
fn fixture() -> (Vm, Arc<FaultFs>) {
    let fs = Arc::new(FaultFs::default());
    let mut vm = Vm::default();
    vm.set_filesystem(Some(fs.clone())).unwrap();
    (vm, fs)
}
fn closed(fs: &FaultFs) -> Vec<String> {
    fs.0.lock()
        .unwrap()
        .iter()
        .filter(|s| s.starts_with("close:"))
        .cloned()
        .collect()
}
fn dropped(fs: &FaultFs) -> usize {
    fs.0.lock()
        .unwrap()
        .iter()
        .filter(|s| s.starts_with("drop:"))
        .count()
}

#[test]
fn explicit_close_failure_retains_direction_port_message_and_idempotence() {
    for direction in ["input", "output", "input/output"] {
        let (mut vm, fs) = fixture();
        let (predicate, use_closed) = if direction == "input" {
            ("i/o-read-error?", "(get-u8 p)")
        } else {
            ("i/o-write-error?", "(put-u8 p 42)")
        };
        let source = format!(
            "(import (rnrs))
             (let ((p (open-file-{direction}-port \"fail-one\")))
               (list
                 (guard (c ((and ({predicate} c) (i/o-port-error? c))
                            (and (eq? p (i/o-error-port c))
                                 (string=? (condition-message c) \"injected close failure: fail-one\"))))
                   (close-port p) #f)
                 (guard (c ((assertion-violation? c) 'closed)) {use_closed})
                 (begin (close-port p) #t)))"
        );
        assert_eq!(
            vm.eval(&source).unwrap().values,
            ["(#t closed #t)"],
            "{direction}"
        );
        assert_eq!(closed(&fs), ["close:fail-one"]);
        assert_eq!(dropped(&fs), 1);
        assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    }
}

#[test]
fn evaluation_cleanup_attempts_every_handle_and_aggregates_failures() {
    let (mut vm, fs) = fixture();
    let source = "(import (rnrs)) (open-file-input-port \"fail-input\")
                  (open-file-output-port \"ok\") (open-file-output-port \"fail-output\") 42";
    let error = vm.eval(source).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Io);
    assert_eq!(error.message, "injected close failure: fail-input");
    assert!(error.condition.is_some());
    assert!(error.cause.is_some());
    assert_eq!(error.suppressed.len(), 1);
    assert_eq!(
        error.suppressed[0].message,
        "injected close failure: fail-output"
    );
    assert_eq!(
        closed(&fs),
        ["close:fail-input", "close:ok", "close:fail-output"]
    );
    assert_eq!(dropped(&fs), 3);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn primary_failure_is_preserved_when_file_cleanup_also_fails() {
    let (mut vm, fs) = fixture();
    let error = vm
        .eval(
            "(import (rnrs)) (open-file-output-port \"fail-one\")
                         (open-file-output-port \"fail-two\") (error 'main \"primary\")",
        )
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Uncaught);
    assert_eq!(error.suppressed.len(), 1);
    assert_eq!(error.suppressed[0].kind, ErrorKind::Io);
    assert_eq!(error.suppressed[0].suppressed.len(), 1);
    assert_eq!(closed(&fs).len(), 2);
    assert_eq!(dropped(&fs), 2);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn cancellation_and_vm_drop_each_close_owned_handles_once() {
    let (mut vm, fs) = fixture();
    vm.start("(open-file-output-port \"fail-cancel\") (let loop () (loop))")
        .unwrap();
    while fs.0.lock().unwrap().is_empty() {
        vm.run_slice(64).unwrap();
    }
    vm.cancel();
    let error = vm.run_slice(1).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.suppressed.len(), 1);
    assert_eq!(error.suppressed[0].kind, ErrorKind::Io);
    drop(vm);
    assert_eq!(closed(&fs), ["close:fail-cancel"]);
    assert_eq!(dropped(&fs), 1);

    let (mut vm, fs) = fixture();
    vm.start("(open-file-output-port \"fail-drop\") (let loop () (loop))")
        .unwrap();
    while fs.0.lock().unwrap().is_empty() {
        vm.run_slice(64).unwrap();
    }
    drop(vm);
    assert_eq!(closed(&fs), ["close:fail-drop"]);
    assert_eq!(dropped(&fs), 1);
}

#[cfg(feature = "std")]
#[test]
fn interaction_close_propagates_file_failures_and_releases_every_handle() {
    use parrot_scheme_rust::{Engine, EngineConfig};
    let fs = Arc::new(FaultFs::default());
    let mut engine = Engine::new(EngineConfig {
        filesystem: Some(fs.clone().into()),
        ..Default::default()
    });
    let interaction = engine.interaction().unwrap();
    interaction
        .evaluate(
            "files.ss",
            "(open-file-input-port \"fail-one\")
                          (open-file-output-port \"fail-two\") 42",
        )
        .unwrap();
    assert!(closed(&fs).is_empty());
    let error = engine.close().unwrap_err();
    assert_eq!(error.kind, ErrorKind::Io);
    assert_eq!(error.suppressed.len(), 1);
    assert_eq!(closed(&fs), ["close:fail-one", "close:fail-two"]);
    assert_eq!(dropped(&fs), 2);
}

#[test]
fn expansion_cleanup_propagates_file_failure_and_vm_recovers() {
    let (mut vm, fs) = fixture();
    let source = "(import (for (rnrs) run expand))
                  (define-syntax m (lambda (s)
                    (open-file-output-port \"fail-expansion\") #'42)) (m)";
    assert_eq!(vm.eval(source).unwrap_err().kind, ErrorKind::Io);
    assert_eq!(closed(&fs), ["close:fail-expansion"]);
    assert_eq!(dropped(&fs), 1);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn capability_replacement_reports_close_failure_then_allows_retry() {
    let (mut vm, fs) = fixture();
    vm.enable_interaction().unwrap();
    vm.eval("(define p (open-file-input-port \"fail-replace\"))")
        .unwrap();
    assert_eq!(vm.set_filesystem(None).unwrap_err().kind, ErrorKind::Io);
    assert_eq!(closed(&fs), ["close:fail-replace"]);
    assert_eq!(dropped(&fs), 1);
    assert_eq!(
        vm.eval("(guard (c ((i/o-read-error? c) (and (i/o-port-error? c) (eq? p (i/o-error-port c))))) (get-u8 p))")
            .unwrap()
            .values,
        ["#t"]
    );
    vm.set_filesystem(None).unwrap();
    assert_eq!(
        vm.eval("(open-file-input-port \"absent\")")
            .unwrap_err()
            .kind,
        ErrorKind::Unsupported
    );
    assert_eq!(closed(&fs), ["close:fail-replace"]);
}

#[test]
fn exhausted_allocation_budget_does_not_skip_any_file_close() {
    use parrot_scheme_rust::{Limits, ResourceLimits};
    let fs = Arc::new(FaultFs::default());
    let mut vm = Vm::new(Limits {
        resources: ResourceLimits {
            allocation_bytes: 4 << 20,
            source_bytes: 1 << 20,
            snapshot_bytes: 1 << 20,
            ..ResourceLimits::default()
        },
        ..Limits::default()
    })
    .unwrap();
    vm.set_filesystem(Some(fs.clone())).unwrap();
    let error = vm
        .eval(
            "(open-file-output-port \"fail-resource-one\")
                         (open-file-output-port \"fail-resource-two\")
                         (let loop () (make-string 65536) (loop))",
        )
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(
        closed(&fs),
        ["close:fail-resource-one", "close:fail-resource-two"]
    );
    assert_eq!(dropped(&fs), 2);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[cfg(feature = "std")]
#[test]
fn default_engine_and_interaction_share_vm_os_files_but_none_revokes_access() {
    use parrot_scheme_rust::{Engine, EngineConfig};
    struct Fixture(std::path::PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let path = std::env::temp_dir().join(format!(
        "scheme-engine-file-policy-{}.txt",
        std::process::id()
    ));
    let fixture = Fixture(path);
    std::fs::write(&fixture.0, b"fixture\n").unwrap();
    let filename = fixture
        .0
        .to_str()
        .unwrap()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let source = format!(
        "(import (rnrs)) (list (file-exists? \"{filename}\") (call-with-input-file \"{filename}\" get-line))"
    );
    let mut engine = Engine::default();
    assert_eq!(
        engine.evaluate_named("files.ss", &source).unwrap().values,
        ["(#t \"fixture\")"]
    );
    let session = engine.interaction().unwrap();
    assert_eq!(
        session.evaluate("files.ss", &source).unwrap().values,
        ["(#t \"fixture\")"]
    );
    engine.close().unwrap();

    let mut disabled = Engine::new(EngineConfig {
        filesystem: None,
        ..Default::default()
    });
    assert_eq!(
        disabled
            .evaluate_named("files.ss", &source)
            .unwrap_err()
            .kind,
        ErrorKind::Unsupported
    );
    assert_eq!(
        disabled
            .evaluate_named("recovery.ss", "(+ 40 2)")
            .unwrap()
            .values,
        ["42"]
    );
    let session = disabled.interaction().unwrap();
    assert_eq!(
        session.evaluate("files.ss", &source).unwrap_err().kind,
        ErrorKind::Unsupported
    );
    assert_eq!(
        session.evaluate("recovery.ss", "(+ 40 2)").unwrap().values,
        ["42"]
    );
    disabled.close().unwrap();
}

#[cfg(not(feature = "std"))]
#[test]
fn default_nostd_vm_has_no_os_filesystem_and_recovers() {
    let mut vm = Vm::default();
    assert_eq!(
        vm.eval("(file-exists? \"not-an-os-path\")")
            .unwrap_err()
            .kind,
        ErrorKind::Unsupported
    );
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}
