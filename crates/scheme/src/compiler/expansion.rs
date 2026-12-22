use super::*;
use crate::{
    heap::{Object, Value},
    syntax::{ActiveObjects, Context, Wrapped},
    vm::Vm,
};

// Grow only after validating the next element. A late syntax error must
// not trigger a reservation for the entire unvisited suffix.
fn output_items<'a, T: 'a>(
    input: impl IntoIterator<Item = &'a T>,
    mut convert: impl FnMut(&T) -> Result<Datum>,
) -> Result<Vec<Datum>> {
    let mut result = Vec::new();
    for item in input {
        let value = convert(item)?;
        result
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Transformer output allocation failed"))?;
        result.push(value);
    }
    Ok(result)
}

type OutputMarks = OrderedBindings<(usize, String), String>;

pub(crate) struct Expansion {
    pub native_eol: crate::codecs::Eol,
    pub native_domain: Option<crate::NativeExecutionDomain>,
    pub library_set: crate::LibrarySet,
    pub budget: Option<crate::resources::ResourceBudget>,
    pub locations: Vec<crate::LocatedDatum>,
    vm: Option<Box<Vm>>,
    pub epoch: usize,
    pub used: u64,
    pub output: String,
    pub error_output: String,
    pub filesystem: Option<crate::FileSystemHandle>,
    pub cancellation: crate::Cancellation,
    pub native_functions: crate::native::Registrations,
    pub host_io: Option<crate::host_io::HostStreams>,
    pub inspector: Option<triomphe::Arc<crate::compilation_inspector::Collector>>,
    /// `None` means default L3 `TrustedHost` (zero heap allocation).
    pub security: Option<triomphe::Arc<crate::EngineSecurityPolicy>>,
}

fn append_capture(
    channels: (&mut String, &mut String),
    incoming: (&str, &str),
    limit: usize,
    budget: Option<&crate::resources::ResourceBudget>,
) -> Result<()> {
    let (out, err) = channels;
    let (text, error_text) = incoming;
    let room = limit.saturating_sub(out.len()).saturating_sub(err.len());
    let added = text
        .len()
        .checked_add(error_text.len())
        .filter(|&n| n <= room)
        .ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Expansion output limit exceeded")
        })?;
    if added == 0 {
        return Ok(());
    }
    if let Some(budget) = budget {
        budget.reserve(added as u64, 0, 0, added as u64)?;
    }
    out.try_reserve(text.len())
        .and_then(|_| err.try_reserve(error_text.len()))
        .map_err(|_| Error::allocation_failed("Expansion output allocation failed"))?;
    out.push_str(text);
    err.push_str(error_text);
    Ok(())
}
// Production callers must carry the owner's token, including temporary contexts.
#[cfg(test)]
impl Default for Expansion {
    fn default() -> Self {
        Self::with_token(crate::Cancellation::default())
    }
}

impl Expansion {
    pub(crate) fn with_token(cancellation: crate::Cancellation) -> Self {
        Self {
            native_eol: Default::default(),
            native_domain: None,
            library_set: Default::default(),
            budget: None,
            locations: Vec::new(),
            vm: None,
            epoch: 0,
            used: 0,
            output: String::new(),
            error_output: String::new(),
            filesystem: None,
            cancellation,
            native_functions: Default::default(),
            host_io: None,
            inspector: None,
            security: None,
        }
    }
    /// 动态 eval 编译期间原 VM 仍可执行变换器。
    pub(crate) fn take_for_compilation(&mut self) -> Self {
        let native_eol = self.native_eol;
        let cancellation = self.cancellation.clone();
        let security = self.security.clone();
        core::mem::replace(
            self,
            Self {
                native_eol,
                security,
                ..Self::with_token(cancellation)
            },
        )
    }
    pub fn attach_budget(&mut self, budget: Option<crate::resources::ResourceBudget>) {
        self.budget = budget.clone();
        if let Some(vm) = &mut self.vm {
            vm.attach_budget(budget);
        }
    }
    pub fn close_files(&mut self) -> Result<()> {
        if let Some(vm) = &mut self.vm {
            let output_start = vm.captured_output().len();
            let error_start = vm.error_output.len();
            vm.expansion_retired = true;
            let files = vm.close_files();
            let host = crate::error::merge_cleanup(files, vm.finish_host_io());
            #[cfg(feature = "std")]
            let owned = vm.close_owned_channels();
            let nested = vm.close_expansions();
            // 每次应用的输出已转交编译器；关闭时只补交解码器和嵌套会话新增的尾部。
            let capture = append_capture(
                (&mut self.output, &mut self.error_output),
                (
                    &vm.captured_output()[output_start..],
                    &vm.error_output[error_start..],
                ),
                vm.limits.output_bytes,
                None,
            );
            #[cfg(feature = "std")]
            let host = crate::error::merge_cleanup(host, owned);
            return crate::error::merge_cleanup(crate::error::merge_cleanup(host, nested), capture);
        }
        Ok(())
    }

    pub(crate) fn close_into(
        &mut self,
        output: &mut String,
        error_output: &mut String,
        limit: usize,
    ) -> Result<()> {
        let cleanup = self.close_files();
        let tail = core::mem::take(&mut self.output);
        let error_tail = core::mem::take(&mut self.error_output);
        let capture = append_capture((output, error_output), (&tail, &error_tail), limit, None);
        crate::error::merge_cleanup(cleanup, capture)
    }
}
#[cfg(test)]
mod output_admission_tests {
    use super::*;

    const TAIL: &str = "(import (for (rnrs) run expand))
        (define-syntax m (lambda (s) (put-u8 (standard-error-port) 228) #'0)) (m)";

    fn vm_with_capture_limit(limit: usize) -> Vm {
        Vm::new(Limits {
            output_bytes: limit,
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn expansion_close_checks_the_combined_capture_limit() {
        let source = alloc::format!("{TAIL} (display \"ABC\") 42");
        for limit in [5, 6] {
            let mut vm = vm_with_capture_limit(limit);
            let result = vm.eval(&source);
            if limit == 5 {
                assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
                assert_eq!(vm.captured_output(), "ABC");
                assert!(vm.error_output.is_empty());
            } else {
                let result = result.unwrap();
                assert_eq!(result.values, ["42"]);
                assert_eq!(result.output, "ABC");
                assert_eq!(result.error_output, "�");
            }
            assert_eq!(vm.eval("42").unwrap().error_output, "");
        }
    }

    #[test]
    fn expansion_close_preserves_compile_error_and_admitted_prefix() {
        let source = "(import (for (rnrs) run expand))
            (define-syntax m (lambda (s) (display \"ABC\")
                (put-u8 (standard-error-port) 228) #'0)) (m) (if)";
        for limit in [5, 6] {
            let mut vm = vm_with_capture_limit(limit);
            let error = vm.eval(source).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Compile);
            assert_eq!(vm.captured_output(), "ABC");
            if limit == 5 {
                assert!(vm.error_output.is_empty());
                assert_eq!(error.suppressed.len(), 1);
                assert_eq!(error.suppressed[0].kind, ErrorKind::Resource);
            } else {
                assert_eq!(vm.error_output, "�");
                assert!(error.suppressed.is_empty());
            }
        }
    }

    #[test]
    fn expansion_close_interaction_retires_the_tail_once() {
        for limit in [5, 6] {
            let mut vm = vm_with_capture_limit(limit);
            vm.enable_interaction().unwrap();
            let before = vm
                .eval(&alloc::format!("{TAIL} (display \"ABC\") 42"))
                .unwrap();
            assert_eq!(before.output, "ABC");
            assert!(before.error_output.is_empty());
            let closed = vm.close_interaction();
            if limit == 5 {
                assert_eq!(closed.unwrap_err().kind, ErrorKind::Resource);
            } else {
                closed.unwrap();
            }
            vm.close_interaction().unwrap();
            assert_eq!(vm.captured_output(), "ABC");
            assert_eq!(vm.error_output, if limit == 5 { "" } else { "�" });
        }
    }

    #[test]
    fn macro_capture_limit_checks_both_channels_and_the_requested_budget() {
        let mut out = String::from("A");
        let mut err = String::from("B");
        let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 3,
            work_units: 32,
            source_bytes: 0,
            snapshot_bytes: 0,
        })
        .unwrap();
        for limit in [5, 6] {
            let error = append_capture((&mut out, &mut err), ("xy", "zz"), limit, Some(&budget))
                .unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!((&*out, &*err), ("A", "B"));
        }
        append_capture((&mut out, &mut err), ("x", "yz"), 5, Some(&budget)).unwrap();
        assert_eq!((&*out, &*err), ("Ax", "Byz"));
    }

    #[test]
    fn macro_capture_limit_preserves_previously_admitted_output() {
        let mut vm = Vm::new(Limits {
            output_bytes: 6,
            ..Default::default()
        })
        .unwrap();
        let err = vm
            .eval(
                "(import (for (rnrs) run expand))
            (define-syntax noisy
              (lambda (stx) (put-bytevector (standard-output-port) #vu8(255 255)) #'0))
            (list (noisy) (noisy))",
            )
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Resource);
        assert_eq!(vm.captured_output(), "��");
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use crate::{FileHandle, FileOptions, FileResult, FileSystem};
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};

    struct Files(Arc<AtomicUsize>, &'static [u8]);
    struct Handle(Arc<AtomicUsize>, usize, &'static [u8]);
    impl Drop for Handle {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    impl FileHandle for Handle {
        fn read(&mut self, buffer: &mut [u8]) -> FileResult<usize> {
            let remaining = &self.2[self.1..];
            let count = remaining.len().min(buffer.len());
            buffer[..count].copy_from_slice(&remaining[..count]);
            self.1 += count;
            Ok(count)
        }
        fn write(&mut self, bytes: &[u8]) -> FileResult<usize> {
            Ok(bytes.len())
        }
        fn position(&mut self) -> FileResult<u64> {
            Ok(self.1 as u64)
        }
        fn seek(&mut self, position: u64) -> FileResult<()> {
            self.1 = (position as usize).min(self.2.len());
            Ok(())
        }
    }
    impl FileSystem for Files {
        fn open(&self, _: &str, _: FileOptions) -> FileResult<Box<dyn FileHandle>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Handle(self.0.clone(), 0, self.1)))
        }
        fn exists(&self, _: &str) -> FileResult<bool> {
            Ok(true)
        }
        fn delete(&self, _: &str) -> FileResult<()> {
            Ok(())
        }
    }
    fn owner(source: &str, bytes: &'static [u8]) -> (Expansion, Arc<Files>, Value) {
        let fs = Arc::new(Files(Arc::default(), bytes));
        let mut vm = Vm::default();
        vm.set_filesystem(Some(fs.clone())).unwrap();
        let mut expansion = Expansion {
            locations: crate::DatumReader::new("test.ss", source, Limits::default())
                .unwrap()
                .read_all()
                .unwrap(),
            ..Default::default()
        };
        let program = compile_libraries(&Limits::default(), &[], &mut expansion, &[]).unwrap();
        let function = vm.retain_program(program, true).unwrap();
        let closure = vm
            .heap
            .alloc(Object::Closure {
                function,
                env: vm.global.clone(),
            })
            .unwrap();
        let values = vm.call_expansion(closure, vec![], 100000).unwrap();
        let result = values[0].clone();
        (
            Expansion {
                vm: Some(Box::new(vm)),
                ..Default::default()
            },
            fs,
            result,
        )
    }
    fn octet(vm: &mut Vm, port: Value) -> Result<i64> {
        let procedure = vm.standard_procedure("get-u8")?;
        if !vm.expansion_retired {
            let values = vm.call_expansion(procedure, vec![port], 100000)?;
            return Ok(vm.number(&values[0])?.as_integer()?.try_into().unwrap());
        }
        let procedure = vm.roots.keep(procedure)?;
        let port = vm.roots.keep(port)?;
        let result = vm.call_value(&procedure, &[port])?;
        Ok(result.values[0].parse().unwrap())
    }
    #[test]
    fn macro_capture_limit_closes_the_expansion_file_on_failed_submission() {
        let mut vm = Vm::new(Limits {
            output_bytes: 6,
            ..Default::default()
        })
        .unwrap();
        let files = Arc::new(Files(Arc::default(), b""));
        vm.set_filesystem(Some(files.clone())).unwrap();
        let err = vm
            .eval(
                "(import (for (rnrs) run expand))
            (define-syntax noisy
              (let ((p (open-file-input-port \"input\")))
                (lambda (stx)
                  (put-bytevector (standard-output-port) #vu8(255 255)) #'0)))
            (list (noisy) (noisy))",
            )
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Resource);
        assert_eq!(files.0.load(Ordering::SeqCst), 0);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }
    #[test]
    fn expansion_port_identity_persists_and_owner_close_retires_handle() {
        let (mut expansion, files, procedure) = owner(
            "(let ((p (open-file-input-port \"input\"))) (lambda (input) p))",
            b"abc",
        );
        let vm = expansion.vm.as_mut().unwrap();
        let _procedure_root = vm.roots.keep(procedure.clone()).unwrap();
        let port = vm
            .call_expansion(procedure.clone(), vec![Value::Boolean(false)], 100000)
            .unwrap()[0]
            .clone();
        assert_eq!(octet(vm, port.clone()).unwrap(), 97);
        assert_eq!(
            port,
            vm.call_expansion(procedure.clone(), vec![Value::Boolean(false)], 100000)
                .unwrap()[0]
        );
        assert_eq!(files.0.load(Ordering::SeqCst), 1);
        expansion.close_files().unwrap();
        assert_eq!(files.0.load(Ordering::SeqCst), 0);
        assert_eq!(
            octet(expansion.vm.as_mut().unwrap(), port)
                .unwrap_err()
                .kind,
            ErrorKind::Io
        );
        assert_eq!(
            expansion
                .vm
                .as_mut()
                .unwrap()
                .call_expansion(procedure, vec![Value::Boolean(false)], 100000)
                .unwrap_err()
                .kind,
            ErrorKind::State
        );
        expansion.close_files().unwrap();
        assert_eq!(files.0.load(Ordering::SeqCst), 0);
    }
    #[test]
    fn compiled_owner_closes_registered_expansion_resources() {
        let (mut expansion, files, port) = owner("(open-file-input-port \"input\")", b"data");
        assert_eq!(
            octet(expansion.vm.as_mut().unwrap(), port.clone()).unwrap(),
            100
        );
        expansion.close_files().unwrap();
        assert_eq!(files.0.load(Ordering::SeqCst), 0);
        assert_eq!(
            octet(expansion.vm.as_mut().unwrap(), port)
                .unwrap_err()
                .kind,
            ErrorKind::Io
        );
        expansion.close_files().unwrap();
    }
    fn monitored(
        bytes: &'static [u8],
    ) -> (Vm, Arc<Files>, Arc<std::sync::Mutex<Option<crate::Root>>>) {
        let captured = Arc::new(std::sync::Mutex::new(None));
        let observed = captured.clone();
        let function = crate::NativeFunction::new(1, 1, move |context, arguments| {
            *observed.lock().unwrap() = Some(arguments[0].clone());
            context
                .import(&crate::Datum::Boolean(true))
                .map(|value| vec![value])
        })
        .unwrap();
        let library = crate::NativeLibrary::new(
            "parrot capture",
            vec![1],
            BTreeMap::from([("remember".into(), function)]),
        )
        .unwrap();
        let files = Arc::new(Files(Arc::default(), bytes));
        let mut vm = Vm::default();
        vm.set_filesystem(Some(files.clone())).unwrap();
        vm.add_native_library(library).unwrap();
        (vm, files, captured)
    }
    fn captured_port_is_retired(vm: &mut Vm, root: &crate::Root) {
        let expansion = vm.expansion.vm.as_mut().unwrap();
        let port = expansion.roots.get(root).unwrap();
        assert!(matches!(
            expansion.heap.get(&port).unwrap(),
            Object::Port(_)
        ));
        expansion.cancellation = crate::Cancellation::default();
        assert_eq!(octet(expansion, port).unwrap_err().kind, ErrorKind::Io);
    }

    #[test]
    fn dropped_or_cancelled_body_compilation_retires_expansion_ports() {
        use core::{
            future::Future,
            num::NonZeroUsize,
            pin::pin,
            task::{Context, Poll, Waker},
        };
        for cancel in [false, true] {
            let (mut vm, files, captured) = monitored(b"data");
            let token = crate::Cancellation::default();
            vm.set_cancellation(token.clone()).unwrap();
            let source = "(import (for (rnrs) run expand) (parrot capture))
                (define-syntax m (let ((p (open-file-input-port \"input\")))
                    (remember p) (display \"opened\") (lambda (s) #'41)))
                (m) 2 3 4 5 6 7 8 9 42";
            let mut sub = vm.prepare_named("abandon.ss", source).unwrap();
            assert!(sub.read_slice(NonZeroUsize::MAX).unwrap().is_ready());
            {
                let mut running = pin!(sub.start_cooperatively(NonZeroUsize::MIN));
                let mut cx = Context::from_waker(Waker::noop());
                while captured.lock().unwrap().is_none() {
                    assert!(running.as_mut().poll(&mut cx).is_pending());
                }
                assert_eq!(files.0.load(Ordering::SeqCst), 1);
                if cancel {
                    token.cancel();
                    let Poll::Ready(Err(error)) = running.as_mut().poll(&mut cx) else {
                        panic!("expected cancellation")
                    };
                    assert_eq!(error.kind, ErrorKind::Cancelled);
                }
            }
            assert_eq!(files.0.load(Ordering::SeqCst), 0);
            assert_eq!(vm.captured_output(), "opened");
            let port = captured.lock().unwrap().clone().unwrap();
            captured_port_is_retired(&mut vm, &port);
            vm.set_cancellation(crate::Cancellation::default()).unwrap();
            assert_eq!(vm.eval("(+ 41 1)").unwrap().values, ["42"]);
        }
    }
    #[test]
    fn cancelled_transformer_retires_captured_port_before_start_returns() {
        struct Cancel(crate::Cancellation);
        impl crate::HostIo for Cancel {
            fn read(&self, _: &mut [u8]) -> crate::HostIoResult<usize> {
                Ok(0)
            }
            fn write(&self, _: crate::HostStream, _: &[u8]) -> crate::HostIoResult<()> {
                self.0.cancel();
                Ok(())
            }
            fn flush(&self, _: crate::HostStream) -> crate::HostIoResult<()> {
                Ok(())
            }
        }
        let (mut vm, files, captured) = monitored(b"data");
        let token = crate::Cancellation::default();
        vm.set_cancellation(token.clone()).unwrap();
        vm.set_host_io(Some(Arc::new(Cancel(token)))).unwrap();
        let source = "(import (rnrs) (parrot capture)) (define-syntax m (let ((p (open-file-input-port \"input\"))) (remember p) (display \"cancel\") (let loop () (loop)))) (m)";
        assert_eq!(
            vm.start_named("port.ss", source).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(files.0.load(Ordering::SeqCst), 0);
        let port = captured.lock().unwrap().clone().unwrap();
        captured_port_is_retired(&mut vm, &port);
    }
    #[test]
    fn helper_ports_are_closed_on_success_and_compilation_failure() {
        let helper = "(library (helper) (export read-next) (import (rnrs) (parrot capture)) (define p (open-file-input-port \"input\")) (define (read-next) (get-u8 p)) (remember p)) ";
        let source = format!(
            "{helper}(import (rnrs) (for (helper) expand)) (define-syntax a (lambda (stx) (datum->syntax #'a (read-next)))) (define-syntax b (lambda (stx) (datum->syntax #'b (read-next)))) "
        );
        for fails in [false, true] {
            let (mut vm, files, captured) = monitored(b"AB");
            let tail = if fails {
                "(define-syntax bad (begin (a) 1)) 0"
            } else {
                "(list (a) (b))"
            };
            let result = vm.eval_named(
                if fails { "bad.ss" } else { "ports.ss" },
                &format!("{source}{tail}"),
            );
            if fails {
                assert!(result.is_err());
            } else {
                assert_eq!(result.unwrap().values, ["(65 66)"]);
            }
            assert_eq!(files.0.load(Ordering::SeqCst), 0);
            let port = captured.lock().unwrap().clone().unwrap();
            captured_port_is_retired(&mut vm, &port);
        }
    }
}
impl Compiler<'_> {
    fn with_expansion_vm<T>(
        &mut self,
        slot: Option<&str>,
        call: impl FnOnce(&mut Self, &mut Vm) -> Result<T>,
    ) -> Result<T> {
        if let Some(vm) = self.executor.take() {
            if slot.is_none_or(|slot| vm.lookup(&vm.global, slot).is_ok()) {
                let result = call(self, vm);
                self.executor = Some(vm);
                return result;
            }
            self.executor = Some(vm);
        }
        if self
            .expansion
            .security
            .as_deref()
            .is_some_and(|p| !p.allow_procedural_macros)
        {
            return Err(crate::security::security_error(
                "security:macro-denied: procedural macros are disabled by security policy",
            ));
        }
        {
            let trusted_macro_host = self
                .expansion
                .security
                .as_deref()
                .is_none_or(|p| p.is_trusted());
            let mut vm = match self.expansion.vm.take() {
                Some(vm) if !vm.expansion_retired => vm,
                _ => {
                    let mut vm = Vm::build(
                        self.limits.clone(),
                        self.realm.library_set.clone(),
                        self.expansion.native_domain.clone(),
                        self.expansion.native_eol,
                    )?;
                    if trusted_macro_host {
                        vm.set_filesystem_handle(self.expansion.filesystem.clone())?;
                    } else {
                        vm.set_filesystem_handle(None)?;
                    }
                    if let Some(policy) = &self.expansion.security {
                        vm.security = policy.clone();
                        vm.expansion.security = Some(policy.clone());
                    }
                    vm.host_finished = false;
                    <Box<_> as fallible_collections::FallibleBox<_>>::try_new(vm)
                        .map_err(|_| Error::allocation_failed("Expansion VM allocation failed"))?
                }
            };
            vm.cancellation = self.expansion.cancellation.clone();
            vm.attach_budget(self.expansion.budget.clone());
            if trusted_macro_host {
                vm.native_functions = self.expansion.native_functions.clone();
                vm.replace_host_streams(self.expansion.host_io.clone());
            } else {
                vm.native_functions = Default::default();
                vm.replace_host_streams(None);
                vm.set_filesystem_handle(None)?;
            }
            vm.native_domain = self.expansion.native_domain.clone();
            vm.expansion.native_domain = vm.native_domain.clone();
            vm.expansion.inspector = self.expansion.inspector.clone();
            fn owner<'a>(vm: &'a mut Vm, slot: &str) -> Option<&'a mut Vm> {
                if vm.lookup(&vm.global, slot).is_ok() {
                    return Some(vm);
                }
                vm.expansion
                    .vm
                    .as_deref_mut()
                    .and_then(|vm| owner(vm, slot))
            }
            let result = if let Some(slot) = slot {
                match owner(&mut vm, slot) {
                    Some(vm) => call(self, vm),
                    None => Err(Error::try_message(
                        ErrorKind::State,
                        "Procedural transformer owner is unavailable",
                    )),
                }
            } else {
                call(self, &mut vm)
            };
            self.expansion.vm = Some(vm);
            result
        }
    }
    fn phase_call(
        &mut self,
        vm: &mut Vm,
        procedure: Value,
        args: Vec<Value>,
    ) -> Result<Vec<Value>> {
        vm.realm = self.realm.clone();
        vm.realm.macros = self.macros.clone();
        vm.expansion.epoch = vm.expansion.epoch.max(self.expansion.epoch);
        let remaining = self.limits.instructions.saturating_sub(self.expansion.used);
        let tracking = (!self.binding_uses.is_empty()).then(Vec::new);
        let outer = core::mem::replace(&mut vm.expansion_binding_uses, tracking);
        let result = vm.call_expansion(procedure, args, remaining);
        let uses = core::mem::replace(&mut vm.expansion_binding_uses, outer);
        self.expansion.used = self.expansion.used.saturating_add(vm.last_expansion_cost);
        self.realm = vm.realm.clone();
        self.macros = vm.realm.macros.clone();
        for used in uses.into_iter().flatten() {
            self.remember_expansion_use(&used.datum)?;
        }
        self.expansion.epoch = self.expansion.epoch.max(vm.expansion.epoch);
        if !self.reentrant {
            append_capture(
                (&mut self.expansion.output, &mut self.expansion.error_output),
                (vm.captured_output(), &vm.error_output),
                self.limits.output_bytes,
                self.expansion.budget.as_ref(),
            )?;
        }
        result
    }
    pub(super) fn procedural_transformer(
        &mut self,
        source: &Datum,
    ) -> Result<triomphe::Arc<syntax_rules::Transformer>> {
        let function = self.push_function_slot()?;
        self.transformer_depth += 1;
        let compiled = self.expr(function, source, true, 0);
        self.transformer_depth -= 1;
        compiled?;
        self.emit(function, Op::Return)?;
        self.with_expansion_vm(None, |c, vm| {
            let entry = vm.install_compiler_entry(&c.functions, &c.initializers, function)?;
            let closure = vm.heap.alloc(Object::Closure {
                function: entry,
                env: vm.global.clone(),
            })?;
            let values = c.phase_call(vm, closure, Vec::new())?;
            if values.len() != 1 {
                return Err(Error::try_message(
                    ErrorKind::Syntax,
                    "Transformer initializer must return one value",
                ));
            }
            if let Ok(Object::SyntaxPlan(plan)) = vm.heap.get(&values[0]) {
                if let crate::syntax::Plan::Derived(transformer) = &**plan {
                    // Derived transformers are immutable: retain the existing definition
                    // instead of duplicating patterns, templates, and their storage.
                    return Ok(transformer.clone());
                }
            }
            let (mut procedure, mut variable) = (values[0].clone(), false);
            if let Ok(Object::VariableTransformer(p)) = vm.heap.get(&procedure) {
                procedure = p.clone();
                variable = true;
            }
            crate::primitives::check_procedure(vm, &procedure).map_err(|_| {
                Error::try_message(
                    ErrorKind::Syntax,
                    "Transformer initializer must return a procedure",
                )
            })?;
            vm.syntax_temporary = vm.syntax_temporary.checked_add(1).ok_or_else(|| {
                Error::try_message(ErrorKind::Resource, "Transformer identity exhausted")
            })?;
            let slot = alloc::format!(
                "\0transformer/{}/{}",
                vm.roots.identity(),
                vm.syntax_temporary
            );
            vm.heap.set_binding(&vm.global, &slot, Some(procedure))?;
            syntax_rules::Transformer::procedural(c, source, slot, variable)?.into_shared()
        })
    }
    pub(super) fn apply_transformer(
        &mut self,
        slot: &str,
        variable: bool,
        datum: &Datum,
    ) -> Result<Datum> {
        if !variable {
            if let Datum::List(items, _, _) = datum {
                if items.first().and_then(|d| self.keyword_ref(d)) == Some("set!") {
                    return Err(error("Cannot assign an ordinary transformer"));
                }
            }
        }
        let mut context = self.syntax_context()?;
        context.input = true;
        let origin = self.fresh_syntax_key()?;
        context.input_origin = Some(origin.clone());
        let mut input_datum = self.syntax_datum(datum, 0)?;
        self.preserve_introduced_input(&mut input_datum, &origin)?;
        let input = Wrapped {
            datum: crate::syntax::share(input_datum)?,
            context: context.shared(self.expansion.budget.as_ref())?,
        };
        let previous = self.transformer_input.replace(origin);
        let result = self.with_expansion_vm(Some(slot), |c, vm| {
            let argument = vm.heap.alloc(Object::Syntax(input.into()))?;
            let procedure = vm.lookup(&vm.global, slot)?;
            let values = c.phase_call(vm, procedure, vec![argument])?;
            if values.len() != 1 {
                return Err(Error::try_message(
                    ErrorKind::Syntax,
                    "Transformer must return exactly one syntax value",
                ));
            }
            let mut marks = OutputMarks::default();
            c.transformer_output(
                vm,
                &values[0],
                &mut marks,
                &mut ActiveObjects::default(),
                &mut 0,
                0,
            )
        });
        self.transformer_input = previous;
        result
    }
    fn preserve_introduced_input(&mut self, datum: &mut Datum, origin: &str) -> Result<()> {
        self.expansion_tick()?;
        match datum {
            Datum::Identifier(id)
                if id.reference.is_none() && self.introductions.get(&id.key).is_some() =>
            {
                let mut context = self.syntax_context_for(datum)?;
                context.input = true;
                syntax_rules::copy_work::text(self, origin)?;
                context.input_origin = Some(origin.into());
                let Datum::Identifier(id) = datum else {
                    unreachable!()
                };
                id.reference = Some(self.reference_boundary(context)?);
            }
            Datum::List(items, tail, _) => {
                for item in items {
                    self.preserve_introduced_input(item, origin)?;
                }
                if let Some(tail) = tail {
                    self.preserve_introduced_input(tail, origin)?;
                }
            }
            Datum::Vector(items, _) => {
                for item in items {
                    self.preserve_introduced_input(item, origin)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn reference_boundary(&self, context: Context) -> Result<triomphe::Arc<ReferenceBoundary>> {
        use syntax_rules::copy_work::{charge, entry, text};
        // The boundary owns one shared context and the three visibility sets.
        let bytes = core::mem::size_of::<ReferenceBoundary>()
            + core::mem::size_of::<Context>()
            + 2 * core::mem::size_of::<usize>();
        charge(self, bytes as u64, 1)?;
        let mut runtime = BTreeSet::new();
        for scope in &self.scopes {
            charge(self, 0, 1)?;
            for slot in scope.values() {
                entry(self, slot)?;
                runtime.insert(slot.clone());
            }
        }
        let mut macros = BTreeSet::new();
        for scope in &self.macro_scopes {
            charge(self, 0, 1)?;
            for &binding in scope.bindings.values() {
                charge(self, 64, 1)?;
                macros.insert(binding);
            }
        }
        let mut records = BTreeSet::new();
        for scope in &self.record_scopes {
            charge(self, 0, 1)?;
            for (_, binding) in scope.iter() {
                entry(self, &binding.0)?;
                text(self, &binding.1)?;
                records.insert(binding.clone());
            }
        }
        triomphe::Arc::try_new(ReferenceBoundary {
            runtime,
            macros,
            records,
            context: crate::syntax::share(context)?,
        })
        .map_err(|_| Error::allocation_failed("Cannot retain reference boundary"))
    }
    fn transformer_output_tick(&self, work: &mut usize, depth: usize) -> Result<()> {
        self.expansion.cancellation.check()?;
        if let Some(budget) = &self.expansion.budget {
            budget.reserve(96, 0, 0, 1)?;
        }
        *work += 1;
        if *work > 100_000 || depth > 128 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Transformer output structural limit exceeded",
            ));
        }
        Ok(())
    }
    fn output_copy_budget(&self, work: u64, bytes: u64) -> Result<()> {
        self.expansion.cancellation.check()?;
        if let Some(budget) = &self.expansion.budget {
            budget.reserve(bytes, 0, 0, work)?;
        }
        Ok(())
    }
    fn reserve_output_datum(&self, datum: &crate::Datum, depth: usize) -> Result<()> {
        if depth > 128 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Transformer literal depth exceeded",
            ));
        }
        let (work, bytes) = match datum {
            crate::Datum::Number(number) => {
                let bytes = number.bytes() as u64;
                (1 + bytes.div_ceil(4), 32 + 2 * bytes)
            }
            crate::Datum::String(text) | crate::Datum::Symbol(text) => {
                (text.len() as u64, 64 + 4 * text.len() as u64)
            }
            crate::Datum::Bytevector(bytes) => (bytes.len() as u64, 64 + bytes.len() as u64),
            crate::Datum::List(items, _) | crate::Datum::Vector(items) => (
                items.len() as u64,
                64 + items.len() as u64 * core::mem::size_of::<crate::Datum>() as u64,
            ),
            _ => (1, 32),
        };
        self.output_copy_budget(work, bytes)?;
        if let crate::Datum::List(items, tail) = datum {
            for item in items {
                self.reserve_output_datum(item, depth + 1)?;
            }
            if let Some(tail) = tail {
                self.reserve_output_datum(tail, depth + 1)?;
            }
        } else if let crate::Datum::Vector(items) = datum {
            for item in items {
                self.reserve_output_datum(item, depth + 1)?;
            }
        }
        Ok(())
    }
    fn output_leaf(&self, vm: &Vm, value: &Value) -> Result<Datum> {
        vm.cancellation.check()?;
        Ok(match value {
            Value::Unspecified => Datum::Unspecified,
            Value::Nil => Datum::List(Vec::new(), None, None),
            Value::Boolean(value) => Datum::Boolean(*value, None),
            Value::Character(value) => Datum::Literal(crate::Datum::Character(*value), None),
            Value::Primitive(_) | Value::Host(_) | Value::NativeHost(_) | Value::Symbol(_) => {
                return Err(Error::try_message(
                    ErrorKind::Syntax,
                    "Invalid transformer output",
                ));
            }
            _ => match vm.heap.get(value)? {
                Object::Number(number) => {
                    let bytes = number.bytes() as u64;
                    self.output_copy_budget(1 + bytes.div_ceil(4), 32 + 2 * bytes)?;
                    Datum::Literal(crate::Datum::Number(number.clone()), None)
                }
                Object::String(chars, _) => {
                    self.output_copy_budget(chars.len() as u64, 64 + 4 * chars.len() as u64)?;
                    let mut len = 0;
                    for chunk in chars.chunks(256) {
                        self.expansion.cancellation.check()?;
                        len += chunk.iter().map(|c| c.len_utf8()).sum::<usize>();
                    }
                    let mut text = String::new();
                    text.try_reserve_exact(len).map_err(|_| {
                        Error::allocation_failed("Transformer string allocation failed")
                    })?;
                    for chunk in chars.chunks(256) {
                        self.expansion.cancellation.check()?;
                        text.extend(chunk.iter().copied());
                    }
                    Datum::Literal(crate::Datum::String(text), None)
                }
                Object::Bytevector(bytes, _) => {
                    self.output_copy_budget(bytes.len() as u64, 64 + bytes.len() as u64)?;
                    let mut copy = Vec::new();
                    copy.try_reserve_exact(bytes.len()).map_err(|_| {
                        Error::allocation_failed("Transformer bytevector copy allocation failed")
                    })?;
                    copy.extend_from_slice(bytes);
                    Datum::Literal(crate::Datum::Bytevector(copy), None)
                }
                _ => {
                    return Err(Error::try_message(
                        ErrorKind::Syntax,
                        "Invalid transformer output",
                    ));
                }
            },
        })
    }
    fn transformer_output(
        &mut self,
        vm: &Vm,
        v: &Value,
        marks: &mut OutputMarks,
        active: &mut ActiveObjects,
        work: &mut usize,
        depth: usize,
    ) -> Result<Datum> {
        self.transformer_output_tick(work, depth)?;
        Ok(match vm.heap.get_optional(v) {
            Some(Object::Syntax(s)) => {
                self.output_datum(vm, &s.datum, &s.context, marks, active, work, depth)?
            }
            Some(Object::Pair(..) | Object::PagedPair) => {
                let mut items = Vec::new();
                let mut spine = Vec::new();
                let mut tail = v.clone();
                while let Some((car, cdr, _)) = vm.heap.pair_fields(&tail) {
                    self.transformer_output_tick(work, depth)?;
                    let Value::Object(id) = &tail else {
                        unreachable!()
                    };
                    active.enter_checked(
                        *id,
                        ErrorKind::Syntax,
                        "Cyclic transformer output",
                        || Ok(()),
                    )?;
                    spine.try_reserve(1).map_err(|_| {
                        Error::allocation_failed("Transformer spine allocation failed")
                    })?;
                    items.try_reserve(1).map_err(|_| {
                        Error::allocation_failed("Transformer list allocation failed")
                    })?;
                    spine.push(*id);
                    items.push(self.transformer_output(vm, car, marks, active, work, depth + 1)?);
                    tail = cdr;
                }
                let end = if tail == Value::Nil {
                    None
                } else {
                    Some(self.transformer_output(vm, &tail, marks, active, work, depth + 1)?)
                };
                for id in spine {
                    active.remove(&id);
                }
                self.output_list(items, end, vm.heap.source(v).cloned())?
            }
            Some(Object::Vector(items, _)) => {
                let Value::Object(id) = v else { unreachable!() };
                active.enter_checked(
                    *id,
                    ErrorKind::Syntax,
                    "Cyclic transformer vector",
                    || Ok(()),
                )?;
                let items = output_items(items, |v| {
                    self.transformer_output(vm, v, marks, active, work, depth + 1)
                })?;
                active.remove(id);
                Datum::Vector(items, vm.heap.source(v).cloned())
            }
            _ if matches!(v, Value::Symbol(_)) => {
                return Err(Error::try_message(
                    ErrorKind::Syntax,
                    "Transformer output contains an unwrapped symbol",
                ));
            }
            _ => self.output_leaf(vm, v)?,
        })
    }
    fn output_list(
        &self,
        mut items: Vec<Datum>,
        end: Option<Datum>,
        source: Option<crate::SourceSpan>,
    ) -> Result<Datum> {
        // 编译器以平坦的列表脊表示应用。先按每个语法对象自身的上下文转换，再接合列表尾部。
        let tail = match end {
            Some(Datum::List(suffix, tail, _)) => {
                syntax_rules::copy_work::reserve_slots(self, &mut items, suffix.len())?;
                items.extend(suffix);
                tail
            }
            Some(datum) => Some(
                <Box<_> as fallible_collections::FallibleBox<_>>::try_new(datum).map_err(|_| {
                    Error::allocation_failed("Transformer output tail allocation failed")
                })?,
            ),
            None => None,
        };
        Ok(Datum::List(items, tail, source))
    }
    fn output_mark(
        &mut self,
        marks: &mut OutputMarks,
        epoch: usize,
        key: &str,
        spelling: &str,
    ) -> Result<String> {
        use syntax_rules::copy_work::{entry, text};

        text(self, key)?;
        let lookup = (epoch, Self::copy_mark_text(key)?);
        if let Some(mark) = marks.get(&lookup) {
            text(self, mark)?;
            let result = Self::copy_mark_text(mark)?;
            if self.introductions[mark].0 != spelling {
                text(self, spelling)?;
                self.introductions.get_mut(mark).expect("existing mark").0 =
                    Self::copy_mark_text(spelling)?;
            }
            return Ok(result);
        }

        let mut cursor = self.fresh;
        let mark = self.reserve_generated_key(&mut cursor)?;
        // Each mark in this conversion belongs to the same application group.
        let group = marks
            .iter()
            .next()
            .map_or(&mark, |(_, first)| &self.introductions[first].1);
        entry(self, key)?;
        entry(self, &mark)?;
        text(self, &mark)?;
        text(self, spelling)?;
        text(self, group)?;
        let group = Self::copy_mark_text(group)?;
        let introduced_name = Self::copy_mark_text(spelling)?;
        let identifier_key = Self::copy_mark_text(&mark)?;
        let introduction_key = Self::copy_mark_text(&mark)?;
        let lookup_value = Self::copy_mark_text(&mark)?;

        let identifier = Node::new(identifier_key, ())?;
        let introduction = Node::new(introduction_key, (introduced_name, group))?;
        let output = Node::new(lookup, lookup_value)?;

        self.identifiers.publish(identifier);
        self.introductions.publish(introduction);
        marks.publish(output);
        self.fresh = cursor;
        Ok(mark)
    }

    #[allow(clippy::too_many_arguments)]
    fn output_datum(
        &mut self,
        vm: &Vm,
        d: &Datum,
        context: &Context,
        marks: &mut OutputMarks,
        active: &mut ActiveObjects,
        work: &mut usize,
        depth: usize,
    ) -> Result<Datum> {
        self.transformer_output_tick(work, depth)?;
        Ok(match d {
            Datum::Embedded(v) if matches!(vm.heap.get(v), Ok(Object::Syntax(_))) => {
                self.transformer_output(vm, v, marks, active, work, depth + 1)?
            }
            Datum::Embedded(v) => self.output_leaf(vm, v)?,
            Datum::Literal(value, _) | Datum::Constant(value) => {
                self.reserve_output_datum(value, 0)?;
                d.try_copy(&self.expansion.cancellation)?
            }
            Datum::Identifier(id) => {
                syntax_rules::copy_work::datum(self, d)?;
                // Introduced identifiers receive a new key after all output storage is ready.
                let key = if context.input { id.key.as_str() } else { "" };
                let mut output = crate::syntax::copy_output_identifier(id, key)?;
                if !context.input {
                    output.key = self.output_mark(marks, context.epoch, &id.key, &id.name)?;
                } else if context.input_origin != self.transformer_input {
                    context.reserve_copy(self.expansion.budget.as_ref())?;
                    output.reference = Some(self.reference_boundary(context.clone())?);
                }
                Datum::Identifier(output)
            }
            Datum::List(items, tail, source) => {
                let items = output_items(items, |d| {
                    self.output_datum(vm, d, context, marks, active, work, depth + 1)
                })?;
                let end = tail
                    .as_deref()
                    .map(|d| self.output_datum(vm, d, context, marks, active, work, depth + 1))
                    .transpose()?;
                self.output_list(items, end, source.clone())?
            }
            Datum::Vector(items, source) => Datum::Vector(
                output_items(items, |d| {
                    self.output_datum(vm, d, context, marks, active, work, depth + 1)
                })?,
                source.clone(),
            ),
            _ => d.try_copy(&self.expansion.cancellation)?,
        })
    }
}

#[cfg(test)]
mod transformer_export_budget_tests {
    use super::*;
    use crate::resources::ResourceBudget;
    use crate::{Number, ResourceLimits};

    use crate::compiler::tests::compiler;

    #[test]
    fn transformer_exports_shared_vectors_twice_with_utf8_and_order_intact() {
        let mut vm = Vm::default();
        let limits = Limits::default();
        let mut expansion = Expansion::default();
        let mut c = compiler(&limits, &mut expansion);
        let text = "λ中😀".repeat(513);
        let leaf = vm
            .heap
            .alloc(Object::String(text.chars().collect(), true))
            .unwrap();
        let shared = vm
            .heap
            .alloc(Object::Vector(
                vec![leaf, Value::Boolean(false)].into(),
                true,
            ))
            .unwrap();
        let list = vm
            .list(&[shared.clone(), shared], Value::Nil, true)
            .unwrap();
        let mut active = ActiveObjects::default();
        let output = c
            .transformer_output(
                &vm,
                &list,
                &mut OutputMarks::default(),
                &mut active,
                &mut 0,
                0,
            )
            .unwrap();
        assert!(active.is_empty());
        let Datum::List(items, None, _) = output else {
            panic!("list expected")
        };
        assert_eq!(items.len(), 2);
        for item in items {
            let Datum::Vector(v, _) = item else {
                panic!("vector expected")
            };
            assert!(
                matches!(&v[..],[Datum::Literal(crate::Datum::String(x),_),Datum::Boolean(false,_)] if x==&text)
            );
        }
    }

    #[test]
    fn transformer_cycles_are_syntax_errors_and_siblings_can_retry() {
        let mut vm = Vm::default();
        let limits = Limits::default();
        let mut expansion = Expansion::default();
        let mut c = compiler(&limits, &mut expansion);
        for (setup, msg) in [
            (
                "(let ((x (list 1))) (set-cdr! x x) x)",
                "Cyclic transformer output",
            ),
            (
                "(let ((v (vector #f))) (vector-set! v 0 v) v)",
                "Cyclic transformer vector",
            ),
        ] {
            let result = vm.eval(setup).unwrap();
            let obj = vm.roots.get(&result.objects[0]).unwrap();
            let result = c.transformer_output(
                &vm,
                &obj,
                &mut OutputMarks::default(),
                &mut ActiveObjects::default(),
                &mut 0,
                0,
            );
            let Err(err) = result else {
                panic!("expected cycle")
            };
            assert_eq!(err.kind, ErrorKind::Syntax);
            assert_eq!(err.message, msg);
            assert!(
                c.transformer_output(
                    &vm,
                    &Value::Boolean(true),
                    &mut OutputMarks::default(),
                    &mut ActiveObjects::default(),
                    &mut 0,
                    0
                )
                .is_ok()
            );
        }
    }

    #[test]
    fn phase_call_restores_outer_identifier_uses_on_success_and_error() {
        let mut vm = Vm::default();
        let limits = Limits::default();
        let mut expansion = Expansion::default();
        let mut c = compiler(&limits, &mut expansion);
        let syntax_id = |name: &str| {
            triomphe::Arc::new(Wrapped {
                datum: (Datum::Identifier(Box::new(Identifier {
                    name: name.into(),
                    key: name.into(),
                    binding: IdentifierBinding::Unbound(name.into()),
                    source: None,
                    reference: None,
                    definition: None,
                })))
                .into(),
                context: triomphe::Arc::new(Context::default()),
            })
        };
        let outer = syntax_id("outer");
        let inner = vm.heap.alloc(Object::Syntax(syntax_id("inner"))).unwrap();
        vm.expansion_binding_uses = Some(vec![outer.clone()]);
        c.binding_uses.push(ExpansionUses {
            runtime_depth: 0,
            macro_depth: 0,
            names: crate::name_table::NameTable::new(),
        });
        let compare = Value::Primitive("free-identifier=?");
        let result = c.phase_call(&mut vm, compare.clone(), vec![inner.clone(), inner]);
        assert_eq!(result.unwrap(), [Value::Boolean(true)]);
        assert_eq!(
            c.binding_uses[0]
                .names
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["inner"]
        );
        assert!(c.phase_call(&mut vm, compare, vec![]).is_err());
        let uses = vm.expansion_binding_uses.as_ref().unwrap();
        assert_eq!(uses.len(), 1);
        assert!(triomphe::Arc::ptr_eq(&uses[0], &outer));
    }

    #[test]
    fn immutable_scope_child_preserves_the_reference_snapshot_without_recopying_it() {
        let limits = Limits::default();
        let mut expansion = Expansion::default();
        let c = compiler(&limits, &mut expansion);
        let mut context = Context::default();
        context.local_slots.insert("s".repeat(65536));
        let reference = c.reference_boundary(context).unwrap();
        let retained_text = reference
            .context
            .local_slots
            .iter()
            .next()
            .unwrap()
            .as_ptr();
        let mut datum = output_identifier("x", "x");
        let Datum::Identifier(id) = &mut datum else {
            unreachable!()
        };
        id.reference = Some(reference);
        let mut vm = Vm::default();
        let input = vm
            .heap
            .alloc(Object::Syntax(triomphe::Arc::new(Wrapped {
                datum: Datum::List(vec![datum], None, None).into(),
                context: triomphe::Arc::new(Context::default()),
            })))
            .unwrap();
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: 8192,
                work_units: 8192,
                source_bytes: 0,
                snapshot_bytes: 0,
            })
            .unwrap(),
        ));
        let elements = crate::syntax::list_elements(&mut vm, &input).unwrap();
        let Object::Syntax(s) = vm.heap.get(&elements[0]).unwrap() else {
            unreachable!()
        };
        assert_eq!(
            s.context.local_slots.iter().next().unwrap().as_ptr(),
            retained_text
        );
    }

    #[test]
    fn immutable_scope_publication_charges_local_slots_and_records_before_sizing() {
        for records in [false, true] {
            let mut context = Context::default();
            for i in 0..64 {
                let name = alloc::format!("name-{i}");
                if records {
                    context.records.insert(name, ("rtd".into(), "rcd".into()));
                } else {
                    context.local_slots.insert(name);
                }
            }
            let budget = ResourceBudget::new(ResourceLimits {
                allocation_bytes: 65536,
                work_units: 8,
                source_bytes: 0,
                snapshot_bytes: 0,
            })
            .unwrap();
            assert!(
                matches!(context.shared(Some(&budget)), Err(e) if e.kind == ErrorKind::Resource)
            );
            assert_eq!(budget.usage().allocation_bytes, 0);
        }
    }

    #[test]
    fn explicit_import_context_excludes_unbound_names_from_other_scopes() {
        let limits = Limits::default();
        let mut expansion = Expansion {
            budget: Some(
                ResourceBudget::new(ResourceLimits {
                    allocation_bytes: 4096,
                    work_units: 4096,
                    snapshot_bytes: 0,
                    source_bytes: 0,
                })
                .unwrap(),
            ),
            ..Expansion::default()
        };
        let mut c = compiler(&limits, &mut expansion);
        c.imports = Some(Default::default());
        for i in 0..2048 {
            c.identifiers
                .insert_owned(alloc::format!("unused-{i}"), ())
                .unwrap();
        }
        c.globals
            .set("bound", (), &crate::Cancellation::default())
            .unwrap();
        c.macro_scopes[0].region = Some(7);
        let ctx = c.syntax_context().unwrap();
        assert_eq!(ctx.bindings.len(), 1);
        assert!(
            matches!(ctx.bindings.get("bound"), Some(IdentifierBinding::Runtime(s)) if s == "bound")
        );
        assert!(ctx.definition_references.is_empty());
        assert_eq!(ctx.definition_regions, [7]);
    }

    #[test]
    fn context_region_indices_are_budgeted_even_without_identifier_names() {
        let limits = Limits::default();
        let mut expansion = Expansion {
            budget: Some(
                ResourceBudget::new(ResourceLimits {
                    allocation_bytes: 128,
                    work_units: 65536,
                    snapshot_bytes: 0,
                    source_bytes: 0,
                })
                .unwrap(),
            ),
            ..Expansion::default()
        };
        let mut c = compiler(&limits, &mut expansion);
        for i in 0..128 {
            c.macro_scopes.push(SyntaxScope {
                region: Some(i),
                ..Default::default()
            });
        }
        assert!(matches!(c.syntax_context(), Err(e) if e.kind == ErrorKind::Resource));
        c.expansion.budget = None;
        assert_eq!(
            c.syntax_context().unwrap().definition_regions,
            (0..128).rev().collect::<Vec<_>>()
        );
    }

    #[test]
    fn context_region_restoration_charges_the_introduced_display_name() {
        let limits = Limits::default();
        let mut expansion = Expansion {
            budget: Some(
                ResourceBudget::new(ResourceLimits {
                    allocation_bytes: 4096,
                    work_units: 1_000_000,
                    snapshot_bytes: 0,
                    source_bytes: 0,
                })
                .unwrap(),
            ),
            ..Expansion::default()
        };
        let mut c = compiler(&limits, &mut expansion);
        let name = "x".repeat(65536);
        c.globals
            .set("bound", (), &crate::Cancellation::default())
            .unwrap();
        c.introductions
            .insert_owned("bound".into(), (name.clone(), "group".into()))
            .unwrap();
        c.introduction_contexts
            .try_set(
                "group".into(),
                triomphe::Arc::new(Context::default()),
                "context",
            )
            .unwrap();
        let d = output_identifier("bound", &name);
        assert!(matches!(c.syntax_context_for(&d), Err(e) if e.kind == ErrorKind::Resource));
        c.expansion.budget = None;
        let ctx = c.syntax_context_for(&d).unwrap();
        assert!(
            matches!(ctx.bindings.get(&name), Some(IdentifierBinding::Runtime(key)) if key=="bound")
        );
        assert_eq!(ctx.definition_references[&name].key, "bound");
    }

    #[test]
    fn context_region_search_counts_visits_and_stops_at_the_first_introduction() {
        let limits = Limits::default();
        let mut expansion = Expansion::default();
        let mut c = compiler(&limits, &mut expansion);
        c.introductions
            .insert_owned("k".into(), ("k".into(), "g".into()))
            .unwrap();
        c.introduction_contexts
            .try_set(
                "g".into(),
                triomphe::Arc::new(Context::default()),
                "context",
            )
            .unwrap();
        let budget = || {
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: 65536,
                work_units: 64,
                snapshot_bytes: 0,
                source_bytes: 0,
            })
            .unwrap()
        };
        let prefix = Datum::Vector(vec![Datum::Boolean(false, None); 1024], None);
        let id = output_identifier("k", "k");
        c.expansion.budget = Some(budget());
        assert!(
            matches!(c.syntax_context_for(&Datum::List(vec![prefix.clone(), id.clone()], None, None)),
                        Err(e) if e.kind == ErrorKind::Resource)
        );
        c.expansion.budget = Some(budget());
        assert!(
            c.syntax_context_for(&Datum::List(vec![id, prefix], None, None))
                .is_ok()
        );
    }

    #[test]
    fn context_payload_checks_slot_value_before_retaining_it() {
        let limits = Limits::default();
        let mut expansion = Expansion {
            budget: Some(
                ResourceBudget::new(ResourceLimits {
                    allocation_bytes: 4096,
                    work_units: 1_000_000,
                    source_bytes: 0,
                    snapshot_bytes: 0,
                })
                .unwrap(),
            ),
            ..Expansion::default()
        };
        let mut c = compiler(&limits, &mut expansion);
        c.scopes
            .push(ScopeBindings::from([("a".into(), "s".repeat(64 * 1024))]));
        assert!(matches!(c.syntax_context(), Err(e) if e.kind == ErrorKind::Resource));
        c.expansion.budget = None;
        assert_eq!(
            c.syntax_context()
                .unwrap()
                .local_slots
                .iter()
                .next()
                .unwrap()
                .len(),
            65536
        );
    }

    #[test]
    fn context_payload_checks_both_record_names_and_preserves_inner_shadowing() {
        for large_rtd in [false, true] {
            let limits = Limits::default();
            let mut expansion = Expansion {
                budget: Some(
                    ResourceBudget::new(ResourceLimits {
                        allocation_bytes: 4096,
                        work_units: 1_000_000,
                        source_bytes: 0,
                        snapshot_bytes: 0,
                    })
                    .unwrap(),
                ),
                ..Expansion::default()
            };
            let mut c = compiler(&limits, &mut expansion);
            c.record_scopes[0]
                .set("key", "outer", "outer", &c.expansion.cancellation)
                .unwrap();
            let fields = if large_rtd {
                ("t".repeat(65536), "inner".into())
            } else {
                ("inner".into(), "c".repeat(65536))
            };
            let mut inner = RecordScope::default();
            inner
                .set("key", &fields.0, &fields.1, &c.expansion.cancellation)
                .unwrap();
            c.record_scopes.push(inner);
            assert!(matches!(c.syntax_context(), Err(e) if e.kind == ErrorKind::Resource));
            c.expansion.budget = None;
            assert_eq!(c.syntax_context().unwrap().records["key"], fields);
        }
    }

    fn check(domain: &str, wrapped: bool) {
        let data = [
            crate::Datum::Bytevector(vec![1; 8192]),
            crate::Datum::String("A".repeat(8192)),
            crate::Datum::Number(Number::Exact(num_rational::BigRational::from_integer(
                num_bigint::BigInt::from(1u8) << 32768,
            ))),
        ];
        for datum in data {
            let mut vm = Vm::default();
            let root = vm.import_value(&datum, true).unwrap();
            let value = vm.roots.get(&root).unwrap();
            assert!(!vm.is_running());
            let limits = Limits::default();
            let budget = ResourceBudget::new(ResourceLimits {
                allocation_bytes: if domain == "Allocation" {
                    2048
                } else {
                    1 << 20
                },
                source_bytes: 0,
                snapshot_bytes: 0,
                work_units: if domain == "Work" { 64 } else { 1_000_000 },
            })
            .unwrap();
            vm.attach_budget(Some(budget.clone()));
            let mut expansion = Expansion {
                budget: Some(budget.clone()),
                ..Default::default()
            };
            let mut compiler = compiler(&limits, &mut expansion);
            let result = if wrapped {
                compiler.output_datum(
                    &vm,
                    &Datum::Literal(datum, None),
                    &Context::default(),
                    &mut OutputMarks::default(),
                    &mut ActiveObjects::default(),
                    &mut 0,
                    0,
                )
            } else {
                compiler.transformer_output(
                    &vm,
                    &value,
                    &mut OutputMarks::default(),
                    &mut ActiveObjects::default(),
                    &mut 0,
                    0,
                )
            };
            let error = match result {
                Err(error) => error,
                Ok(_) => panic!("Transformer copy must reject insufficient budget"),
            };
            assert_eq!(error.kind, ErrorKind::Resource, "{error:?}");
            assert!(error.message.contains(domain), "{error:?}");
            vm.attach_budget(None);
            assert!(vm.export_value(&root).unwrap().write().len() > 8000);
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }

    #[test]
    fn transformer_boundary_rejects_long_owned_identifier_before_copy() {
        let context = Context {
            input: true,
            ..Context::default()
        };
        check_boundary("x".repeat(65536), context, None);
    }

    #[test]
    fn transformer_boundary_reserves_foreign_input_context() {
        let mut context = Context {
            input: true,
            input_origin: Some("earlier".into()),
            ..Context::default()
        };
        context.local_slots.insert("x".repeat(65536));
        check_boundary("short".into(), context, None);
    }

    #[test]
    fn transformer_boundary_reserves_outer_runtime_slots() {
        let context = Context {
            input: true,
            input_origin: Some("earlier".into()),
            ..Context::default()
        };
        check_boundary("short".into(), context, Some("x".repeat(65536)));
    }

    fn check_boundary(name: String, context: Context, outer_slot: Option<String>) {
        let vm = Vm::default();
        let limits = Limits::default();
        let mut expansion = Expansion {
            budget: Some(
                ResourceBudget::new(ResourceLimits {
                    allocation_bytes: 4096,
                    source_bytes: 0,
                    snapshot_bytes: 0,
                    work_units: 1_000_000,
                })
                .unwrap(),
            ),
            ..Expansion::default()
        };
        let mut compiler = compiler(&limits, &mut expansion);
        if let Some(slot) = outer_slot {
            compiler
                .scopes
                .push(ScopeBindings::from([("outer".into(), slot)]));
        }
        let datum = Datum::Identifier(Box::new(Identifier {
            name,
            key: "x".into(),
            binding: IdentifierBinding::Runtime("slot".into()),
            source: None,
            reference: None,
            definition: None,
        }));
        let mut marks = OutputMarks::default();
        let mut active = ActiveObjects::default();
        let result =
            compiler.output_datum(&vm, &datum, &context, &mut marks, &mut active, &mut 0, 0);
        assert!(matches!(result, Err(error) if error.kind == ErrorKind::Resource));
        assert!(marks.is_empty() && active.is_empty());
        assert!(matches!(
            compiler.output_datum(
                &vm,
                &Datum::Boolean(true, None),
                &context,
                &mut marks,
                &mut active,
                &mut 0,
                0
            ),
            Ok(Datum::Boolean(true, None))
        ));
    }

    #[test]
    fn output_mark_budget_covers_its_retained_spelling() {
        let vm = Vm::default();
        let limits = Limits::default();
        let mut expansion = Expansion {
            budget: Some(
                ResourceBudget::new(ResourceLimits {
                    allocation_bytes: 10_000,
                    source_bytes: 0,
                    snapshot_bytes: 0,
                    ..Default::default()
                })
                .unwrap(),
            ),
            ..Expansion::default()
        };
        let mut compiler = compiler(&limits, &mut expansion);
        let mut marks = OutputMarks::default();
        let datum = output_identifier("x", &"x".repeat(6000));
        let result = compiler.output_datum(
            &vm,
            &datum,
            &Context::default(),
            &mut marks,
            &mut ActiveObjects::default(),
            &mut 0,
            0,
        );
        assert!(matches!(result, Err(ref e) if e.kind == ErrorKind::Resource));
        assert!(marks.is_empty() && compiler.introductions.is_empty());
    }

    fn output_identifier(key: &str, name: &str) -> Datum {
        Datum::Identifier(Box::new(Identifier {
            name: name.into(),
            key: key.into(),
            binding: IdentifierBinding::Runtime("slot".into()),
            source: None,
            reference: None,
            definition: None,
        }))
    }

    #[test]
    fn output_marks_preserve_epochs_spelling_and_per_application_groups() {
        let vm = Vm::default();
        let limits = Limits::default();
        let mut expansion = Expansion::default();
        let mut compiler = compiler(&limits, &mut expansion);
        let mut marks = OutputMarks::default();
        let mut emit = |marks: &mut OutputMarks, key, name, epoch| {
            let context = Context {
                epoch,
                ..Context::default()
            };
            let datum = output_identifier(key, name);
            let Datum::Identifier(id) = compiler
                .output_datum(
                    &vm,
                    &datum,
                    &context,
                    marks,
                    &mut ActiveObjects::default(),
                    &mut 0,
                    0,
                )
                .unwrap()
            else {
                panic!("expected identifier")
            };
            id.key
        };
        let first = emit(&mut marks, "z", "original", 1);
        let other = emit(&mut marks, "a", "second", 1);
        let later = emit(&mut marks, "z", "original", 2);
        assert_eq!(first, emit(&mut marks, "z", "renamed", 1));
        let separate = emit(&mut OutputMarks::default(), "z", "outer", 1);
        assert_ne!(first, later);
        assert_ne!(first, separate);
        assert_eq!(
            compiler.introductions[&first],
            ("renamed".into(), first.clone())
        );
        for key in [&other, &later] {
            assert_eq!(compiler.introductions[key].1, first);
        }
        assert_eq!(compiler.introductions[&separate].1, separate);
    }

    #[test]
    fn idle_transformer_values_do_not_bypass_allocation_budget() {
        check("Allocation", false);
    }
    #[test]
    fn idle_transformer_values_do_not_bypass_work_budget() {
        check("Work", false);
    }
    #[test]
    fn wrapped_literal_copies_do_not_bypass_allocation_budget() {
        check("Allocation", true);
    }
    #[test]
    fn wrapped_literal_copies_do_not_bypass_work_budget() {
        check("Work", true);
    }

    #[test]
    fn invalid_immediate_outputs_keep_the_existing_syntax_error_domain() {
        let vm = Vm::default();
        let limits = Limits::default();
        let mut expansion = Expansion::default();
        let mut compiler = compiler(&limits, &mut expansion);
        for value in [Value::Primitive("+"), Value::Host(0), Value::NativeHost(0)] {
            let error = compiler
                .transformer_output(
                    &vm,
                    &value,
                    &mut OutputMarks::default(),
                    &mut ActiveObjects::default(),
                    &mut 0,
                    0,
                )
                .unwrap_err();
            assert_eq!(error.kind, ErrorKind::Syntax);
        }
    }

    #[test]
    fn cancelled_output_conversion_does_not_spend_copy_budget() {
        let mut vm = Vm::default();
        let root = vm
            .import_value(&crate::Datum::Bytevector(vec![1; 8192]), true)
            .unwrap();
        let value = vm.roots.get(&root).unwrap();
        let limits = Limits::default();
        let budget = ResourceBudget::new(ResourceLimits::default()).unwrap();
        let mut expansion = Expansion {
            budget: Some(budget.clone()),
            ..Default::default()
        };
        expansion.cancellation.cancel();
        let mut compiler = compiler(&limits, &mut expansion);
        let before = budget.usage();
        let error = compiler
            .transformer_output(
                &vm,
                &value,
                &mut OutputMarks::default(),
                &mut ActiveObjects::default(),
                &mut 0,
                0,
            )
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(budget.usage(), before);
    }
}
