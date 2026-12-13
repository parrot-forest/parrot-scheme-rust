use parrot_scheme_rust::{
    FileError, FileErrorKind, FileHandle, FileOptions, FileResult, FileSystem, Limits, Vm,
};
#[path = "java_archive.rs"]
mod archive;
#[path = "java_duplex_ports.rs"]
mod duplex;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Default)]
struct MemoryFs {
    data: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    live: Arc<AtomicUsize>,
}
struct Handle {
    fs: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    live: Arc<AtomicUsize>,
    path: String,
    position: u64,
    options: FileOptions,
}
fn failure(kind: FileErrorKind) -> FileError {
    FileError {
        kind,
        message: format!("{kind:?}"),
    }
}
impl FileSystem for MemoryFs {
    fn open(&self, path: &str, options: FileOptions) -> FileResult<Box<dyn FileHandle>> {
        let mut data = self.data.lock().unwrap();
        let exists = data.contains_key(path);
        if !exists && (!options.output || options.no_create) {
            return Err(failure(FileErrorKind::NotFound));
        }
        if exists && options.output && !options.no_create && !options.no_fail {
            return Err(failure(FileErrorKind::AlreadyExists));
        }
        let bytes = data.entry(path.into()).or_default();
        if options.output && !options.no_truncate {
            bytes.clear();
        }
        self.live.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Handle {
            fs: self.data.clone(),
            live: self.live.clone(),
            path: path.into(),
            position: 0,
            options,
        }))
    }
    fn exists(&self, path: &str) -> FileResult<bool> {
        Ok(self.data.lock().unwrap().contains_key(path))
    }
    fn delete(&self, path: &str) -> FileResult<()> {
        self.data
            .lock()
            .unwrap()
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| failure(FileErrorKind::NotFound))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::SeqCst);
    }
}
impl FileHandle for Handle {
    fn read(&mut self, buffer: &mut [u8]) -> FileResult<usize> {
        if !self.options.input {
            return Err(failure(FileErrorKind::Read));
        }
        let data = self.fs.lock().unwrap();
        let bytes = &data[&self.path];
        let start = (self.position as usize).min(bytes.len());
        let n = buffer.len().min(bytes.len() - start);
        buffer[..n].copy_from_slice(&bytes[start..start + n]);
        self.position += n as u64;
        Ok(n)
    }
    fn write(&mut self, buffer: &[u8]) -> FileResult<usize> {
        if !self.options.output {
            return Err(failure(FileErrorKind::Write));
        }
        let mut data = self.fs.lock().unwrap();
        let bytes = data.get_mut(&self.path).unwrap();
        let end = self.position as usize + buffer.len();
        bytes.resize(bytes.len().max(end), 0);
        bytes[self.position as usize..end].copy_from_slice(buffer);
        self.position = end as u64;
        Ok(buffer.len())
    }
    fn position(&mut self) -> FileResult<u64> {
        Ok(self.position)
    }
    fn seek(&mut self, position: u64) -> FileResult<()> {
        self.position = position;
        Ok(())
    }
}
struct Fixture(Arc<MemoryFs>, Option<Arc<dyn FileSystem>>);

#[cfg(feature = "std")]
pub(super) struct NativeFs {
    pub(super) root: std::path::PathBuf,
    live: Arc<AtomicUsize>,
}
#[cfg(feature = "std")]
pub(super) fn directory_suffix_fixture(name: &str) -> NativeFs {
    let root = std::env::temp_dir().join(format!("parrot-suffix-{name}-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    NativeFs {
        root,
        live: Arc::default(),
    }
}

#[cfg(feature = "std")]
#[test]
fn directory_suffix_regular_file_and_empty_path() {
    let fixture = directory_suffix_fixture("regular");
    let file = fixture.root.join("data");
    std::fs::write(&file, "keep").unwrap();
    let name = parrot_scheme_rust::Datum::String(format!("{}//", file.display())).write();
    let absent = fixture.root.join("new");
    let missing = parrot_scheme_rust::Datum::String(format!("{}/", absent.display())).write();
    let mut vm = Vm::default();
    assert_eq!(
        vm.eval(&format!("(list (file-exists? {name}) (file-exists? \"\"))"))
            .unwrap()
            .values,
        ["(#f #f)"]
    );
    for (target, form) in [
        (&name, format!("(open-input-file {name})")),
        (
            &name,
            format!("(open-file-output-port {name} (file-options no-fail))"),
        ),
        (
            &name,
            format!("(open-file-input/output-port {name} (file-options no-create))"),
        ),
        (&name, format!("(delete-file {name})")),
        (&missing, format!("(open-output-file {missing})")),
    ] {
        let guarded =
            format!("(guard (c ((i/o-filename-error? c) (i/o-error-filename c))) {form} #f)");
        assert_eq!(vm.eval(&guarded).unwrap().values, [target.as_str()]);
    }
    assert_eq!(std::fs::read_to_string(file).unwrap(), "keep");
    assert!(!absent.exists());
}

#[cfg(all(feature = "std", unix))]
#[test]
fn non_directory_prefix_makes_the_whole_name_absent() {
    let fixture = directory_suffix_fixture("non-directory-prefix");
    let file = fixture.root.join("regular");
    let alias = fixture.root.join("alias");
    std::fs::write(&file, "kept").unwrap();
    std::os::unix::fs::symlink(&file, &alias).unwrap();
    let mut vm = Vm::default();
    for prefix in [&file, &alias] {
        for suffix in ["/child", "/child/grandchild", "/.", "/../", "/../regular"] {
            let name =
                parrot_scheme_rust::Datum::String(format!("{}{suffix}", prefix.display())).write();
            assert_eq!(
                vm.eval(&format!("(file-exists? {name})")).unwrap().values,
                ["#f"],
                "{name}"
            );
        }
    }
    let dir = fixture.root.join("dir");
    let link = fixture.root.join("dirlink");
    std::fs::create_dir(&dir).unwrap();
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    let name = parrot_scheme_rust::Datum::String(format!("{}/../regular", link.display())).write();
    assert_eq!(
        vm.eval(&format!("(file-exists? {name})")).unwrap().values,
        ["#t"]
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");
}

#[cfg(feature = "std")]
#[test]
fn host_working_directory_applies_to_files_eval_and_macro_expansion() {
    use parrot_scheme_rust::{Engine, EngineConfig};
    let fixture = directory_suffix_fixture("engine-directory");
    std::fs::write(fixture.root.join("input"), "42").unwrap();
    std::fs::create_dir(fixture.root.join("sub")).unwrap();
    let config = EngineConfig::default()
        .with_working_directory(&fixture.root)
        .unwrap();
    let mut engine = Engine::new(config);
    let program = r#"(import (rnrs) (rnrs eval) (for (rnrs) expand))
        (define-syntax observed (lambda (s) (if (file-exists? "input") #'#t #'#f)))
        (call-with-output-file "out" (lambda (p) (display 43 p)))
        (let ((n (call-with-input-file "out" read))) (delete-file "out")
          (list n (file-exists? "out") (call-with-input-file "sub/../input" read)
            (file-exists? "input/../input") (file-exists? "input/") (file-exists? "")
            (guard (c ((i/o-filename-error? c) (i/o-error-filename c))) (open-input-file "missing"))
            (eval '(file-exists? "input") (environment '(rnrs))) (observed)))"#;
    assert_eq!(
        engine.evaluate_named("main.ss", program).unwrap().values,
        [r#"(43 #f 42 #f #f #f "missing" #t #t)"#]
    );
    assert!(!fixture.root.join("out").exists());
}

#[cfg(all(feature = "std", unix))]
#[test]
fn blocked_file_operations_report_absence_and_keep_the_callers_filename() {
    use parrot_scheme_rust::{Engine, EngineConfig};
    let fixture = directory_suffix_fixture("blocked-file-operations");
    let file = fixture.root.join("file");
    let alias = fixture.root.join("alias");
    std::fs::write(&file, "keep").unwrap();
    std::os::unix::fs::symlink("file", &alias).unwrap();
    std::os::unix::fs::symlink("cycle", fixture.root.join("cycle")).unwrap();
    let config = EngineConfig::default()
        .with_working_directory(&fixture.root)
        .unwrap();
    let mut engine = Engine::new(config);
    let program = r#"(import (rnrs))
        (define (check op name)
          (guard (c ((i/o-filename-error? c)
                     (list (i/o-file-does-not-exist-error? c) (equal? name (i/o-error-filename c)))))
            (op name) 'opened))
        (define ops (list open-input-file
                     (lambda (n) (open-file-output-port n (file-options no-create)))
                     (lambda (n) (open-file-input/output-port n (file-options no-create))) delete-file))
        (list (for-all (lambda (name) (for-all (lambda (op) (equal? '(#t #t) (check op name))) ops))
                        '("file/child" "file/../file" "alias/child/grandchild"))
              (check open-input-file "cycle/child"))"#;
    assert_eq!(
        engine
            .evaluate_named("blocked-path.ss", program)
            .unwrap()
            .values,
        ["(#t (#f #t))"]
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), "keep");
    assert!(alias.is_symlink());
}

#[cfg(feature = "std")]
#[test]
fn separate_engines_keep_their_directory_and_allow_absolute_names() {
    use parrot_scheme_rust::{Engine, EngineConfig};
    let left = directory_suffix_fixture("engine-left");
    let right = directory_suffix_fixture("engine-right");
    let build = |dir: &std::path::Path| {
        Engine::new(EngineConfig::default().with_working_directory(dir).unwrap())
    };
    let read = "(import (rnrs)) (call-with-input-file \"shared\" read)";
    std::fs::write(left.root.join("shared"), "11").unwrap();
    std::fs::write(right.root.join("shared"), "22").unwrap();
    let mut a = build(&left.root);
    let mut b = build(&right.root);
    for _ in 0..2 {
        assert_eq!(a.evaluate(read).unwrap().values, ["11"]);
        assert_eq!(b.evaluate(read).unwrap().values, ["22"]);
    }
    let absolute =
        parrot_scheme_rust::Datum::String(right.root.join("shared").to_str().unwrap().into())
            .write();
    assert_eq!(
        a.evaluate(&format!(
            "(import (rnrs)) (call-with-input-file {absolute} read)"
        ))
        .unwrap()
        .values,
        ["22"]
    );
}

#[cfg(all(feature = "std", unix))]
#[test]
fn directory_suffix_lookup_and_directory_only_removal() {
    let fixture = directory_suffix_fixture("directory");
    let target = fixture.root.join("target");
    let link = fixture.root.join("link");
    std::fs::create_dir(&target).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let linked = parrot_scheme_rust::Datum::String(format!("{}/", link.display())).write();
    let actual = parrot_scheme_rust::Datum::String(format!("{}/", target.display())).write();
    let mut vm = Vm::default();
    assert_eq!(
        vm.eval(&format!("(file-exists? {linked})")).unwrap().values,
        ["#t"]
    );
    for form in [
        format!("(open-input-file {linked})"),
        format!("(delete-file {linked})"),
    ] {
        assert_eq!(
            vm.eval(&format!(
                "(guard (c ((i/o-filename-error? c) (i/o-error-filename c))) {form} #f)"
            ))
            .unwrap()
            .values,
            [linked.as_str()]
        );
    }
    assert!(link.is_symlink() && target.is_dir());
    assert_eq!(
        vm.eval(&format!("(delete-file {actual}) (file-exists? {actual})"))
            .unwrap()
            .values,
        ["#f"]
    );
    assert!(link.is_symlink() && !target.exists());
}
#[cfg(feature = "std")]
#[test]
fn plain_path_deletes_empty_directory_and_preserves_nonempty_directory() {
    let fixture = directory_suffix_fixture("plain");
    let dir = fixture.root.join("target");
    std::fs::create_dir(&dir).unwrap();
    let child = dir.join("child");
    std::fs::write(&child, b"keep").unwrap();
    let name = parrot_scheme_rust::Datum::String(dir.to_str().unwrap().into()).write();
    let mut vm = Vm::default();
    let delete = format!("(delete-file {name})");
    assert_eq!(
        vm.eval(&format!(
            "(guard (c ((i/o-filename-error? c) (i/o-error-filename c))) {delete} #f)"
        ))
        .unwrap()
        .values,
        [name.as_str()]
    );
    assert_eq!(std::fs::read(&child).unwrap(), b"keep");
    std::fs::remove_file(child).unwrap();
    assert_eq!(
        vm.eval(&format!("{delete} (file-exists? {name})"))
            .unwrap()
            .values,
        ["#f"]
    );
    assert!(!dir.exists());
}

#[cfg(all(feature = "std", unix))]
#[test]
fn plain_path_unlinks_directory_link_without_following_target() {
    let fixture = directory_suffix_fixture("plain-link");
    let dir = fixture.root.join("target");
    std::fs::create_dir(&dir).unwrap();
    let link = fixture.root.join("link");
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    let name = parrot_scheme_rust::Datum::String(link.to_str().unwrap().into()).write();
    assert_eq!(
        Vm::default()
            .eval(&format!("(delete-file {name}) (file-exists? {name})"))
            .unwrap()
            .values,
        ["#f"]
    );
    assert!(!link.is_symlink() && dir.is_dir());
}

#[cfg(feature = "std")]
impl Drop for NativeFs {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).unwrap();
    }
}
#[cfg(feature = "std")]
struct NativeHandle(Box<dyn FileHandle>, Arc<AtomicUsize>);
#[cfg(feature = "std")]
impl Drop for NativeHandle {
    fn drop(&mut self) {
        self.1.fetch_sub(1, Ordering::SeqCst);
    }
}
#[cfg(feature = "std")]
impl FileHandle for NativeHandle {
    fn read(&mut self, data: &mut [u8]) -> FileResult<usize> {
        self.0.read(data)
    }
    fn write(&mut self, data: &[u8]) -> FileResult<usize> {
        self.0.write(data)
    }
    fn position(&mut self) -> FileResult<u64> {
        self.0.position()
    }
    fn seek(&mut self, position: u64) -> FileResult<()> {
        self.0.seek(position)
    }
}
#[cfg(feature = "std")]
impl NativeFs {
    fn path(&self, name: &str) -> String {
        self.root.join(name).to_str().unwrap().into()
    }
}
#[cfg(feature = "std")]
impl FileSystem for NativeFs {
    fn open(&self, name: &str, options: FileOptions) -> FileResult<Box<dyn FileHandle>> {
        let handle = parrot_scheme_rust::OsFileSystem.open(&self.path(name), options)?;
        self.live.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(NativeHandle(handle, self.live.clone())))
    }
    fn exists(&self, name: &str) -> FileResult<bool> {
        parrot_scheme_rust::OsFileSystem.exists(&self.path(name))
    }
    fn delete(&self, name: &str) -> FileResult<()> {
        parrot_scheme_rust::OsFileSystem.delete(&self.path(name))
    }
}
#[cfg(feature = "std")]
#[test]
fn engine_close_releases_active_interaction_files_before_handle_drop() {
    use parrot_scheme_rust::{Engine, EngineConfig, FiberState};
    let fs = Arc::new(MemoryFs::default());
    fs.data
        .lock()
        .unwrap()
        .insert("input".into(), b"data".to_vec());
    let mut engine = Engine::new(EngineConfig {
        filesystem: Some(fs.clone().into()),
        ..Default::default()
    });
    let session = engine.interaction().unwrap();
    session
        .evaluate("open.ss", "(define p (open-file-input-port \"input\"))")
        .unwrap();
    assert_eq!(fs.live.load(Ordering::SeqCst), 1);
    session.start("loop.ss", "(let loop () (loop))").unwrap();
    assert_eq!(session.pump(16).unwrap(), FiberState::Ready);
    engine.close().unwrap();
    assert_eq!(fs.live.load(Ordering::SeqCst), 0);
    assert!(session.result().is_err());
    engine.close().unwrap();
    session.close().unwrap();
    assert_eq!(fs.live.load(Ordering::SeqCst), 0);
}
impl Fixture {
    fn new() -> Self {
        Self(Arc::new(MemoryFs::default()), None)
    }
    fn all() -> Vec<Self> {
        #[allow(unused_mut)]
        let mut fixtures = vec![Self::new()];
        #[cfg(feature = "std")]
        {
            static SERIAL: AtomicUsize = AtomicUsize::new(0);
            let fs = Arc::new(MemoryFs::default());
            let root = std::env::temp_dir().join(format!(
                "parrot-file-contract-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::create_dir(&root).unwrap();
            fixtures.push(Self(
                fs.clone(),
                Some(Arc::new(NativeFs {
                    root,
                    live: fs.live.clone(),
                })),
            ));
        }
        fixtures
    }
    fn filesystem(&self) -> Arc<dyn FileSystem> {
        self.1.clone().unwrap_or_else(|| self.0.clone())
    }
    fn put(&self, name: &str, bytes: &[u8]) {
        let mut file = self
            .filesystem()
            .open(
                name,
                FileOptions {
                    input: false,
                    output: true,
                    no_create: false,
                    no_fail: true,
                    no_truncate: false,
                },
            )
            .unwrap();
        let mut written = 0;
        while written < bytes.len() {
            let count = file.write(&bytes[written..]).unwrap();
            assert!(count > 0);
            written += count;
        }
    }
    fn bytes(&self, name: &str) -> Vec<u8> {
        let mut file = self
            .filesystem()
            .open(
                name,
                FileOptions {
                    input: true,
                    output: false,
                    no_create: true,
                    no_fail: false,
                    no_truncate: true,
                },
            )
            .unwrap();
        let mut result = Vec::new();
        let mut buffer = [0; 1024];
        loop {
            let count = file.read(&mut buffer).unwrap();
            if count == 0 {
                return result;
            }
            result.extend_from_slice(&buffer[..count]);
        }
    }
    fn vm(&self) -> Vm {
        let mut vm = Vm::default();
        vm.set_filesystem(Some(self.filesystem())).unwrap();
        vm
    }
    fn eval(&self, source: &str) -> String {
        self.vm()
            .eval(&format!("(import (rnrs)) {source}"))
            .unwrap()
            .values
            .last()
            .cloned()
            .unwrap_or_default()
    }
}
#[test]
fn file_options_require_the_standard_universe_before_opening_a_handle() {
    for f in Fixture::all() {
        f.put("sample", &[42]);
        let observed = f.eval(
            r#"
            (define foreign (make-enumeration '(no-create no-fail no-truncate)))
            (define (read-with options)
              (guard (c ((assertion-violation? c) 'assertion))
                (call-with-port (open-file-input-port "sample" options) get-u8)))
            (list (read-with (file-options)) (read-with foreign)
                  (read-with ((enum-set-constructor foreign) '()))
                  (read-with (enum-set-projection foreign (file-options)))
                  (read-with (enum-set-projection (file-options) foreign))
                  (guard (c ((assertion-violation? c) 'assertion))
                    (call-with-port
                      (open-file-output-port "sample"
                        ((enum-set-constructor foreign) '(no-fail)))
                      (lambda (p) (put-u8 p 99)))))"#,
        );
        assert_eq!(observed, "(42 assertion assertion 42 assertion assertion)");
        assert_eq!(f.bytes("sample"), [42]);
    }
}

#[test]
fn exclusive_output() {
    for f in Fixture::all() {
        assert_eq!(f.eval("(define p (open-file-output-port \"new\")) (put-u8 p 65) (close-port p) (file-exists? \"new\")"), "#t");
        assert_eq!(f.eval("(guard (c ((i/o-file-already-exists-error? c) (list (i/o-error? c) (string=? (i/o-error-filename c) \"new\")))) (open-output-file \"new\"))"), "(#t #t)");
        assert_eq!(f.bytes("new"), [65]);
    }
}
#[test]
fn all_output_options() {
    for f in Fixture::all() {
        for bits in 0..8 {
            for exists in [false, true] {
                let path = format!("options-{bits}-{exists}");
                if exists {
                    f.put(&path, &[65, 66, 67]);
                }
                let (no_create, no_fail, no_truncate) =
                    (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
                let options = format!(
                    "(file-options{}{}{})",
                    if no_create { " no-create" } else { "" },
                    if no_fail { " no-fail" } else { "" },
                    if no_truncate { " no-truncate" } else { "" }
                );
                let open = format!("(open-file-output-port \"{path}\" {options})");
                if no_create && !exists {
                    assert_eq!(
                        f.eval(&format!(
                            "(guard (c ((i/o-file-does-not-exist-error? c) #t)) {open})"
                        )),
                        "#t"
                    );
                } else if exists && !no_create && !no_fail {
                    assert_eq!(
                        f.eval(&format!(
                            "(guard (c ((i/o-file-already-exists-error? c) #t)) {open})"
                        )),
                        "#t"
                    );
                } else {
                    assert_eq!(
                    f.eval(&format!(
                        "(define p {open}) (put-u8 p 90) (set-port-position! p 0) (port-position p)"
                    )),
                    "0"
                );
                    assert_eq!(
                        f.bytes(&path),
                        if exists && no_truncate {
                            vec![90, 66, 67]
                        } else {
                            vec![90]
                        }
                    );
                }
            }
        }
    }
}
#[test]
fn input_options() {
    for f in Fixture::all() {
        f.put("input", &[1, 2]);
        assert_eq!(
            f.eval("(get-bytevector-all (open-file-input-port \"input\" (file-options no-fail)))"),
            "#vu8(1 2)"
        );
        assert_eq!(f.bytes("input"), [1, 2]);
        assert_eq!(f.eval("(guard (c ((i/o-file-does-not-exist-error? c) (string=? (i/o-error-filename c) \"absent\"))) (open-file-input-port \"absent\" (file-options no-fail)))"), "#t");
        assert!(!f.filesystem().exists("absent").unwrap());
    }
}
#[test]
fn duplex_positions() {
    for f in Fixture::all() {
        f.put("duplex", &[1, 2, 3]);
        assert_eq!(f.eval("(define p (open-file-input/output-port \"duplex\" (file-options no-create no-truncate) (buffer-mode none))) (list (binary-port? p) (input-port? p) (output-port? p) (port-has-set-port-position!? p) (port-position p) (lookahead-u8 p) (get-u8 p) (port-position p) (begin (put-u8 p 9) (set-port-position! p 1) (get-u8 p)) (get-u8 p) (eof-object? (get-u8 p)))"), "(#t #t #t #t 0 1 1 1 9 3 #t)");
        assert_eq!(f.bytes("duplex"), [1, 9, 3]);
    }
}
#[test]
fn long_positions() {
    for f in Fixture::all() {
        assert_eq!(f.eval("(define p (open-file-output-port \"seek\")) (set-port-position! p 2147483648) (list (port-position p) (guard (c ((i/o-invalid-position-error? c) (i/o-error-position c))) (set-port-position! p 1000000000000000000000000000000)) (port-position p))"), "(2147483648 1000000000000000000000000000000 2147483648)");
        assert_eq!(f.bytes("seek").len(), 0);
    }
}
#[test]
fn unicode_transcoding() {
    for f in Fixture::all() {
        assert_eq!(f.eval("(define p (open-file-output-port \"text\" (file-options) (buffer-mode block) (make-transcoder (utf-16-codec) (eol-style crlf)))) (put-string p \"A\\x1f600;\\n\") (put-datum p '(1 2)) (flush-output-port p) (list (textual-port? p) (output-port-buffer-mode p))"), "(#t block)");
        assert_eq!(f.eval("(define p (open-file-input-port \"text\" (file-options no-truncate) (buffer-mode none) (make-transcoder (utf-16-codec)))) (list (get-line p) (read p) (eof-object? (get-char p)))"), "(\"A😀\" (1 2) #t)");
        assert_eq!(
            f.bytes("text"),
            "\u{feff}A😀\r\n(1 2)"
                .encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect::<Vec<_>>()
        );
    }
}
#[test]
fn lazy_decoding() {
    for f in Fixture::all() {
        f.put("invalid", &[65, 255, 66]);
        assert_eq!(f.eval("(define p (open-file-input-port \"invalid\" (file-options) (buffer-mode none) (make-transcoder (utf-8-codec) (eol-style none) (error-handling-mode raise)))) (list (get-char p) (guard (c ((i/o-decoding-error? c) (eq? p (i/o-error-port c)))) (get-char p)) (get-char p))"), "(#\\x41 #t #\\x42)");
    }
}
#[test]
fn transfer_ownership() {
    for f in Fixture::all() {
        assert_eq!(f.eval("(define raw (open-file-output-port \"transfer\")) (define text (transcoded-port raw (native-transcoder))) (close-port raw) (display \"ok\" text) (close-port text) (guard (c ((assertion-violation? c) #t)) (put-u8 raw 1))"), "#t");
        assert_eq!(f.bytes("transfer"), b"ok");
    }
}
#[test]
fn callback_values_and_escape() {
    for f in Fixture::all() {
        assert_eq!(f.eval("(define saved #f) (let-values (((x y) (call-with-output-file \"call\" (lambda (p) (set! saved p) (display \"ok\" p) (values 7 8))))) (list x y (guard (c ((assertion-violation? c) #t)) (display \"bad\" saved))))"), "(7 8 #t)");
        assert_eq!(f.bytes("call"), b"ok");
        assert_eq!(f.eval("(define saved #f) (call/cc (lambda (leave) (call-with-input-file \"call\" (lambda (p) (set! saved p) (leave #f))))) (get-char saved)"), "#\\x6f");
    }
}
#[test]
fn default_ports_restore() {
    for f in Fixture::all() {
        f.put("first", b"1 2");
        f.put("second", b"3");
        assert_eq!(f.eval("(define original (current-input-port)) (define result (with-input-from-file \"first\" (lambda () (list (read) (with-input-from-file \"second\" (lambda () (read))) (read))))) (append result (list (eq? original (current-input-port)) (begin (guard (c (else #t)) (with-input-from-file \"first\" (lambda () (error 'test \"fail\")))) (eq? original (current-input-port))) (begin (call/cc (lambda (escape) (with-input-from-file \"first\" (lambda () (escape #f))))) (eq? original (current-input-port)))))"), "(1 3 2 #t #t #t)");
    }
}
#[test]
fn reenter_escaped_extent() {
    for f in Fixture::all() {
        f.put("resume", b"AB");
        assert_eq!(f.eval("(define original (current-input-port)) (define resume #f) (define first #f) (define second #f) (define phase 0) (let ((done (call/cc (lambda (escape) (with-input-from-file \"resume\" (lambda () (set! first (read-char)) (call/cc (lambda (k) (set! resume k) (escape #f))) (set! second (read-char)))))))) (if (= phase 0) (begin (set! phase 1) (resume #t)) (list first second (eq? original (current-input-port)))))"), "(#\\x41 #\\x42 #t)");
    }
}
#[test]
fn output_redirection() {
    for f in Fixture::all() {
        let result = f.vm().eval("(import (rnrs)) (define original (current-output-port)) (let-values (((x y) (with-output-to-file \"redirect\" (lambda () (display \"file\") (newline) (values 4 5))))) (display \"host\") (list x y (eq? original (current-output-port))))").unwrap();
        assert_eq!(result.values, ["(4 5 #t)"]);
        assert_eq!(result.output, "host");
        assert_eq!(f.bytes("redirect"), b"file\n");
    }
}
#[test]
fn closed_outer_port_preserves_multiple_values_on_output_redirection() {
    for f in Fixture::all() {
        assert_eq!(
            f.eval(
                r#"(with-output-to-file "outer" (lambda ()
          (let* ((outer (current-output-port))
                 (v (call-with-values (lambda () (with-output-to-file "inner"
                   (lambda () (close-port outer) (values 17 42)))) list)))
            (list v (eq? outer (current-output-port))
                  (guard (c ((assertion-violation? c) #t)) (display "closed") #f)))))"#
            ),
            "((17 42) #t #t)"
        );
    }
}

#[test]
fn closed_outer_port_preserves_original_input_exception() {
    for f in Fixture::all() {
        f.put("input", b"A");
        assert_eq!(
            f.eval(
                r#"(with-input-from-file "input" (lambda ()
          (let* ((outer (current-input-port)) (marker (list 'original))
                 (seen (guard (c (else c)) (with-input-from-file "input" (lambda ()
                   (close-port outer) (raise marker))))))
            (list (eq? seen marker) (eq? outer (current-input-port))
                  (guard (c ((assertion-violation? c) #t)) (read-char) #f)))))"#
            ),
            "(#t #t #t)"
        );
    }
}

#[test]
fn validate_before_side_effects() {
    for f in Fixture::all() {
        f.put("safe", b"safe");
        for args in [
            "(file-options no-fail) 'other",
            "(file-options no-fail) 'none #t",
            "(make-enumeration '(no-fail))",
        ] {
            assert_eq!(
            f.eval(&format!(
                "(guard (c ((assertion-violation? c) #t)) (open-file-output-port \"safe\" {args}))"
            )),
            "#t"
        );
            assert_eq!(f.bytes("safe"), b"safe");
        }
        assert_eq!(
        f.eval(
            "(guard (c ((assertion-violation? c) #t)) (call-with-output-file \"not-created\" 1))"
        ),
        "#t"
    );
        assert!(!f.filesystem().exists("not-created").unwrap());
    }
}
#[test]
fn delete_and_exists() {
    for f in Fixture::all() {
        f.put("delete", b"x");
        assert_eq!(f.eval("(list (file-exists? \"delete\") (begin (delete-file \"delete\") (file-exists? \"delete\")) (guard (c ((i/o-file-does-not-exist-error? c) #t)) (delete-file \"delete\")))"), "(#t #f #t)");
        assert_eq!(
            f.eval("(guard (c ((i/o-filename-error? c) #t)) (open-input-file \"bad\\x0;name\"))"),
            "#t"
        );
    }
}
#[test]
fn budget_releases_handles() {
    for f in Fixture::all() {
        let mut vm = Vm::new(Limits {
            instructions: 20000,
            ..Limits::default()
        })
        .unwrap();
        vm.set_filesystem(Some(f.filesystem())).unwrap();
        assert_eq!(vm.eval("(import (rnrs)) (define p (open-file-output-port \"budget\")) (put-u8 p 65) (let loop () (loop))").unwrap_err().kind.code(), "resource");
        assert_eq!(f.bytes("budget"), b"A");
        assert_eq!(f.0.live.load(Ordering::SeqCst), 0);
        f.eval("(delete-file \"budget\")");
    }
}
#[test]
fn returned_file_handle_is_retired() {
    for f in Fixture::all() {
        f.put("owned", b"x");
        let mut vm = f.vm();
        let result = vm
            .eval("(import (rnrs)) (open-file-input-port \"owned\")")
            .unwrap();
        assert_eq!(f.0.live.load(Ordering::SeqCst), 0);
        let reader = vm.eval("(import (rnrs)) (lambda (p) (get-u8 p))").unwrap();
        let error = vm
            .call_value(&reader.objects[0], &result.objects)
            .unwrap_err();
        assert_eq!(error.kind.code(), "i/o");
    }
}
#[test]
fn descriptor_budget_and_explicit_close() {
    for f in Fixture::all() {
        assert_eq!(f.eval("(let loop ((n 0)) (if (= n 300) n (begin (close-port (open-file-output-port \"limit\" (file-options no-fail))) (loop (+ n 1)))))"), "300");
        let failure = f.vm().eval("(import (rnrs)) (let loop () (open-file-output-port \"limit\" (file-options no-fail)) (loop))").unwrap_err();
        assert_eq!(failure.kind.code(), "restriction");
        assert!(failure.message.contains("Open file port limit"));
        assert_eq!(
            f.eval("(delete-file \"limit\") (file-exists? \"limit\")"),
            "#f"
        );
        assert_eq!(f.0.live.load(Ordering::SeqCst), 0);
    }
}

#[cfg(feature = "std")]
#[test]
fn native_filesystem_adapter_roundtrip() {
    let root = std::env::temp_dir().join(format!("parrot-scheme-files-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("native");
    let _ = std::fs::remove_file(&path);
    let literal = parrot_scheme_rust::Datum::String(path.to_str().unwrap().into()).write();
    let result = Vm::default().eval(&format!("(import (rnrs)) (call-with-output-file {literal} (lambda (p) (display \"A\\x1f600;\" p))) (file-exists? {literal})")).unwrap();
    assert_eq!(result.values, ["#t"]);
    assert_eq!(std::fs::read(&path).unwrap(), "A😀".as_bytes());
    assert_eq!(
        Vm::default()
            .eval(&format!(
                "(import (rnrs)) (call-with-input-file {literal} get-string-all)"
            ))
            .unwrap()
            .values,
        ["\"A😀\""]
    );
    assert_eq!(Vm::default().eval(&format!("(import (rnrs)) (guard (c ((i/o-file-already-exists-error? c) #t)) (open-file-output-port {literal}))")).unwrap().values, ["#t"]);
    Vm::default()
        .eval(&format!("(import (rnrs)) (delete-file {literal})"))
        .unwrap();
    assert!(!path.exists());
    std::fs::remove_dir(root).unwrap();
}
