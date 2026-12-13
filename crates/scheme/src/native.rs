use crate::{Cancellation, Datum, Error, ErrorKind, Limits, Number, Result, Root, Vm};
use alloc::{boxed::Box, collections::BTreeMap, string::String, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};

/// A host-selected execution domain shared by VMs on one scheduler or OS thread.
/// Native callbacks exclude Scheme entry into every VM sharing this identity.
/// Independent schedulers should use separate domains.
#[derive(Clone)]
pub struct NativeExecutionDomain {
    active: triomphe::Arc<AtomicBool>,
}

impl NativeExecutionDomain {
    /// Fallibly creates a host execution domain shared by one or more VMs.
    ///
    /// The domain owns a single exclusion flag.  Publishing that flag is part
    /// of the public host setup path, so allocation failure must be returned to
    /// the caller instead of aborting the process.
    pub fn try_new() -> Result<Self> {
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_native_domain_arc_failure() {
            return Err(Error::allocation_failed(
                "Native execution domain allocation failed",
            ));
        }
        triomphe::Arc::try_new(AtomicBool::new(false))
            .map(|active| Self { active })
            .map_err(|_| Error::allocation_failed("Native execution domain allocation failed"))
    }

    pub fn new() -> Self {
        Self::try_new().expect("Native execution domain allocation failed; use try_new")
    }

    pub(crate) fn check_entry(&self) -> Result<()> {
        if self.active.load(Ordering::Acquire) {
            return Err(Error::try_message(
                ErrorKind::State,
                "Native callbacks cannot recursively evaluate Scheme",
            ));
        }
        Ok(())
    }
}

impl Default for NativeExecutionDomain {
    fn default() -> Self {
        Self::new()
    }
}

type Body = dyn for<'a> Fn(&mut NativeContext<'a>, &[Root]) -> Result<Vec<Root>> + Send + Sync;
#[cfg(feature = "std")]
type AsyncBody =
    dyn for<'a> Fn(&mut NativeContext<'a>, &[Root]) -> Result<crate::HostOutcome> + Send + Sync;
type Declaration = triomphe::Arc<crate::host_contract::HostFunctionSpec>;
type BodyStorage = triomphe::Arc<Box<Body>>;
#[cfg(feature = "std")]
type AsyncBodyStorage = triomphe::Arc<Box<AsyncBody>>;

#[derive(Clone)]
pub struct NativeFunction {
    pub(crate) minimum: usize,
    pub(crate) maximum: usize,
    pub(crate) declaration: Option<Declaration>,
    body: BodyStorage,
    #[cfg(feature = "std")]
    async_body: Option<AsyncBodyStorage>,
    #[cfg(feature = "std")]
    pub(crate) registry: Option<triomphe::Arc<crate::host_registry::Registry>>,
}
impl NativeFunction {
    pub fn new<F>(minimum: usize, maximum: usize, body: F) -> Result<Self>
    where
        F: for<'a> Fn(&mut NativeContext<'a>, &[Root]) -> Result<Vec<Root>> + Send + Sync + 'static,
    {
        if minimum > maximum || maximum > 4096 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Native arity must be between 0 and 4096",
            ));
        }
        let body: Box<Body> = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(body)
            .map_err(|_| Error::allocation_failed("Native callback allocation failed"))?;
        let body = triomphe::Arc::try_new(body)
            .map_err(|_| Error::allocation_failed("Native callback storage allocation failed"))?;
        Ok(Self {
            minimum,
            maximum,
            declaration: None,
            body,
            #[cfg(feature = "std")]
            async_body: None,
            #[cfg(feature = "std")]
            registry: None,
        })
    }
    #[cfg(feature = "std")]
    pub fn asynchronous<F>(minimum: usize, maximum: usize, body: F) -> Result<Self>
    where
        F: for<'a> Fn(&mut NativeContext<'a>, &[Root]) -> Result<crate::HostOutcome>
            + Send
            + Sync
            + 'static,
    {
        let mut function = Self::new(minimum, maximum, |_, _| {
            Err(Error::try_message(
                ErrorKind::State,
                "Missing asynchronous dispatch",
            ))
        })?;
        let body: Box<AsyncBody> = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(body)
            .map_err(|_| {
                Error::allocation_failed("Native asynchronous callback allocation failed")
            })?;
        let body = triomphe::Arc::try_new(body).map_err(|_| {
            Error::allocation_failed("Native asynchronous callback storage allocation failed")
        })?;
        function.async_body = Some(body);
        Ok(function)
    }
}

#[derive(Clone)]
pub struct NativeLibrary(triomphe::Arc<LibraryData>);
struct LibraryData {
    name: String,
    version: Vec<i64>,
    exports: Vec<(String, NativeFunction)>,
}
impl NativeLibrary {
    pub fn name(&self) -> &str {
        &self.0.name
    }

    pub fn version(&self) -> &[i64] {
        &self.0.version
    }

    /// 枚举导出名称及注册时验证过的契约。普通原生函数的契约为 None。
    pub fn declarations(
        &self,
    ) -> impl ExactSizeIterator<Item = (&str, Option<&crate::host_contract::Declaration>)> {
        self.0.exports.iter().map(|(name, function)| {
            (
                name.as_str(),
                function.declaration.as_ref().map(|spec| spec.declaration()),
            )
        })
    }

    pub fn new(
        name: &str,
        version: Vec<i64>,
        functions: BTreeMap<String, NativeFunction>,
    ) -> Result<Self> {
        if name.len() > 256
            || name.split(' ').any(|part| {
                let mut chars = part.chars();
                !chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                    || !chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
            })
            || name == "rnrs"
            || name.starts_with("rnrs ")
        {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Invalid or reserved native library name",
            ));
        }
        if version.is_empty() || version.len() > 16 || version.iter().any(|v| *v < 0) {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Native versions require 1 to 16 nonnegative 63-bit components",
            ));
        }
        if functions.is_empty() || functions.len() > 256 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Native library requires 1 to 256 functions",
            ));
        }
        for name in functions.keys() {
            if name.encode_utf16().count() > 256
                || name.starts_with('%')
                || !matches!(crate::read(name, &Limits::default())?.as_slice(), [Datum::Symbol(parsed)] if parsed == name)
            {
                return Err(Error::try_message(
                    ErrorKind::Range,
                    "Invalid native export identifier",
                ));
            }
        }
        let mut owned_name = String::new();
        owned_name
            .try_reserve_exact(name.len())
            .map_err(|_| Error::allocation_failed("Native library name allocation failed"))?;
        owned_name.push_str(name);
        let mut exports = Vec::new();
        exports
            .try_reserve_exact(functions.len())
            .map_err(|_| Error::allocation_failed("Native export table allocation failed"))?;
        exports.extend(functions);
        triomphe::Arc::try_new(LibraryData {
            name: owned_name,
            version,
            exports,
        })
        .map(Self)
        .map_err(|_| Error::allocation_failed("Native library storage allocation failed"))
    }
}

/// 受限宿主上下文不暴露 eval 或调度入口。参数列表为不可修改快照。
pub struct NativeContext<'a> {
    pub(crate) vm: &'a mut Vm,
    #[cfg(feature = "std")]
    pending: Option<crate::PendingToken>,
    #[cfg(feature = "std")]
    asynchronous: bool,
    #[cfg(feature = "std")]
    declaration: Option<&'a Declaration>,
    #[cfg(feature = "std")]
    pub(crate) operation: Option<u64>,
    #[cfg(feature = "std")]
    pub(crate) host_grant: Option<crate::host_registry::Grant>,
}
impl NativeContext<'_> {
    #[cfg(feature = "std")]
    pub fn execution_identity(&self) -> crate::ExecutionIdentity {
        self.vm.execution_identity()
    }
    pub fn resources(&self) -> crate::ResourceUsage {
        self.vm.resources()
    }
    /// 宿主内部循环应分段调用；取消优先于工作量耗尽，不增加VM指令计数。
    pub fn charge_work(&self, units: u64) -> Result<()> {
        self.vm.charge_work(units)
    }
    /// 在创建宿主工作区之前预留累计分配额度；回调结束和GC不会退还。
    pub fn reserve_allocation(&self, bytes: u64) -> Result<()> {
        self.vm.charge_work(0)?;
        if let Some(budget) = &self.vm.heap.budget {
            budget.allocate(bytes)?;
        }
        Ok(())
    }
    pub fn import(&mut self, datum: &Datum) -> Result<Root> {
        self.vm.import_value(datum, true)
    }
    pub fn export(&self, root: &Root) -> Result<Datum> {
        self.vm.export_value(root)
    }
    pub fn write(&self, root: &Root) -> Result<String> {
        self.vm.write_value(root)
    }
    pub fn cancellation(&self) -> Cancellation {
        self.vm.cancellation.clone()
    }
    pub fn integer(&mut self, value: i64) -> Result<Root> {
        self.import(&Datum::Number(Number::integer(value)))
    }
    #[cfg(feature = "std")]
    pub fn pending(
        &mut self,
        timeout: core::time::Duration,
        cancel: impl FnOnce() -> Result<()> + Send + 'static,
        close: impl FnOnce() -> Result<()> + Send + 'static,
    ) -> Result<crate::PendingToken> {
        if self
            .declaration
            .is_some_and(|spec| timeout.is_zero() || timeout > spec.declaration().maximum_wait)
        {
            return Err(Error::try_message(
                ErrorKind::HostContract,
                "Host wait exceeds the function contract",
            ));
        }
        if !self.asynchronous || self.pending.is_some() {
            return Err(Error::try_message(
                ErrorKind::Host,
                "Only one pending registration per asynchronous invocation",
            ));
        }
        self.vm.cancellation.check()?;
        let operation = match self.operation {
            Some(operation) => operation,
            None => {
                self.vm.operation_serial =
                    self.vm.operation_serial.checked_add(1).ok_or_else(|| {
                        Error::try_message(ErrorKind::Resource, "Operation identity exhausted")
                    })?;
                self.operation = Some(self.vm.operation_serial);
                self.vm.operation_serial
            }
        };
        let token = crate::PendingToken::new(
            timeout,
            self.vm.clock.clone(),
            operation,
            self.vm.operation_identity.clone(),
            self.declaration.cloned(),
            cancel,
            close,
        )?;
        self.pending = Some(token.clone());
        Ok(token)
    }
}

/// Compilation and expansion keep read-only snapshots of the dispatch table.
#[derive(Clone, Default)]
pub(crate) struct Registrations(Option<triomphe::Arc<Vec<Registration>>>);

impl core::ops::Deref for Registrations {
    type Target = [Registration];

    fn deref(&self) -> &[Registration] {
        self.0.as_deref().map_or(&[], Vec::as_slice)
    }
}

impl Registrations {
    fn add(&mut self, library: &NativeLibrary) -> Result<()> {
        let count = library.0.exports.len();
        if count == 0 {
            return Ok(());
        }
        let allocation_error =
            || Error::allocation_failed("Native dispatch table allocation failed");
        if self.0.as_ref().is_none_or(|entries| !entries.is_unique()) {
            let mut snapshot = Vec::new();
            snapshot
                .try_reserve_exact(self.len() + count)
                .map_err(|_| allocation_error())?;
            snapshot.extend_from_slice(self);
            self.0 = Some(triomphe::Arc::try_new(snapshot).map_err(|_| allocation_error())?);
        }
        let entries = self
            .0
            .as_mut()
            .and_then(triomphe::Arc::get_mut)
            .expect("exclusive registration table");
        entries.try_reserve(count).map_err(|_| allocation_error())?;
        entries.extend((0..count).map(|export| Registration {
            library: library.clone(),
            export,
        }));
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Registration {
    library: NativeLibrary,
    export: usize,
}

#[cfg(feature = "std")]
std::thread_local! { static IN_NATIVE: core::cell::Cell<bool> = const { core::cell::Cell::new(false) }; }
pub(crate) fn check_entry() -> Result<()> {
    #[cfg(feature = "std")]
    if IN_NATIVE.with(|active| active.get()) {
        return Err(Error::try_message(
            ErrorKind::State,
            "Native callbacks cannot recursively evaluate Scheme",
        ));
    }
    Ok(())
}
pub(crate) struct Boundary {
    domain: Option<NativeExecutionDomain>,
}
impl Boundary {
    #[cfg(feature = "std")]
    pub(crate) fn enter() -> Result<Self> {
        Self::enter_in(None)
    }

    pub(crate) fn enter_in(domain: Option<&NativeExecutionDomain>) -> Result<Self> {
        check_entry()?;
        if let Some(domain) = domain {
            domain
                .active
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .map_err(|_| {
                    Error::try_message(
                        ErrorKind::State,
                        "Native callbacks cannot recursively evaluate Scheme",
                    )
                })?;
        }
        #[cfg(feature = "std")]
        IN_NATIVE.with(|active| active.set(true));
        Ok(Self {
            domain: domain.cloned(),
        })
    }
}
impl Drop for Boundary {
    fn drop(&mut self) {
        if let Some(domain) = &self.domain {
            domain.active.store(false, Ordering::Release);
        }
        #[cfg(feature = "std")]
        IN_NATIVE.with(|active| active.set(false));
    }
}

pub(crate) fn reserve_results(vm: &Vm, count: usize) -> Result<()> {
    vm.cancellation.check()?;
    if let Some(budget) = &vm.heap.budget {
        budget.allocate(16u64.saturating_add((count as u64).saturating_mul(8)))?;
    }
    Ok(())
}

fn name_native_error(failure: &mut Error, prefix: &str, library: &str, name: &str) {
    // 宿主消息可能含私有数据，即使无法构造公开名称也先清空。
    failure.message.clear();
    let length = prefix.len() + library.len() + 1 + name.len();
    if failure.message.try_reserve_exact(length).is_err() {
        failure.diagnostic_allocation_failed = true;
        return;
    }
    failure.message.push_str(prefix);
    failure.message.push_str(library);
    failure.message.push('/');
    failure.message.push_str(name);
}

pub(crate) fn invoke(
    vm: &mut Vm,
    index: usize,
    arguments: &[crate::heap::Value],
) -> Result<Option<Vec<crate::heap::Value>>> {
    let registration = vm
        .native_functions
        .get(index)
        .cloned()
        .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid native function"))?;
    let (name, function) = &registration.library.0.exports[registration.export];
    let boundary = Boundary::enter_in(vm.native_domain.as_ref())?;
    #[cfg(feature = "std")]
    let host_grant = function
        .registry
        .as_ref()
        .map(|registry| registry.select(vm))
        .transpose()?;
    if !(function.minimum..=function.maximum).contains(&arguments.len()) {
        let kind = if function.declaration.is_some() {
            ErrorKind::HostContract
        } else {
            ErrorKind::Arity
        };
        return Err(Error::try_message(kind, "Host argument count mismatch"));
    }
    vm.cancellation.check()?;
    let arguments = vm.roots.keep_many(arguments.iter().cloned())?;
    #[cfg(feature = "std")]
    let operation = if function.async_body.is_some() || function.registry.is_some() {
        vm.operation_serial = vm.operation_serial.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Operation identity exhausted")
        })?;
        Some(vm.operation_serial)
    } else {
        None
    };
    if let Some(spec) = &function.declaration {
        if !spec.accepts_arguments(vm, &arguments)? {
            return Err(Error::try_message(
                ErrorKind::HostContract,
                "Host argument contract mismatch",
            ));
        }
    }
    let mut context = NativeContext {
        vm,
        #[cfg(feature = "std")]
        pending: None,
        #[cfg(feature = "std")]
        asynchronous: function.async_body.is_some(),
        #[cfg(feature = "std")]
        declaration: function.declaration.as_ref(),
        #[cfg(feature = "std")]
        operation,
        #[cfg(feature = "std")]
        host_grant,
    };
    #[cfg(feature = "std")]
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Some(body) = &function.async_body {
            body(&mut context, &arguments)
        } else {
            (function.body)(&mut context, &arguments).map(crate::HostOutcome::Done)
        }
    }))
    .unwrap_or_else(|payload| Err(crate::pending::fatal_panic(payload)));
    #[cfg(not(feature = "std"))]
    let result = (function.body)(&mut context, &arguments);
    #[cfg(feature = "std")]
    let registered = context.pending.take();
    drop(boundary);
    #[cfg(feature = "std")]
    let result = result.map_err(|error| {
        let interrupted = error.kind == ErrorKind::Interrupted
            || error
                .cause
                .as_ref()
                .and_then(|cause| cause.downcast_ref::<std::io::Error>())
                .is_some_and(|cause| cause.kind() == std::io::ErrorKind::Interrupted);
        if interrupted {
            crate::ThreadInterrupt::interrupt_current();
            vm.cancellation.cancel();
            Error::try_message(ErrorKind::Cancelled, "Native callback interrupted")
        } else {
            error
        }
    });
    #[cfg(feature = "std")]
    let result = match (result, registered) {
        (Ok(crate::HostOutcome::Pending(token)), Some(registered)) if token.same(&registered) => {
            if let Err(error) = vm.cancellation.check() {
                return Err(vm.abandon_operation(
                    registered,
                    crate::PendingState::Cancelled,
                    error,
                ));
            }
            if vm.in_expansion() {
                let error = Error::try_message(
                    ErrorKind::Unsupported,
                    "Asynchronous suspension during expansion is unsupported",
                );
                return Err(vm.abandon_operation(
                    registered,
                    crate::PendingState::Abandoned,
                    error,
                ));
            }
            vm.host_wait = Some(registered);
            return Ok(None);
        }
        (result, Some(registered)) => {
            let kind = if function.declaration.is_some() {
                ErrorKind::HostContract
            } else {
                ErrorKind::Host
            };
            let error = result
                .err()
                .unwrap_or_else(|| Error::try_message(kind, "Abandoned pending registration"));
            return Err(vm.abandon_operation(registered, crate::PendingState::Abandoned, error));
        }
        (Ok(crate::HostOutcome::Pending(_)), None) => {
            let kind = if function.declaration.is_some() {
                ErrorKind::HostContract
            } else {
                ErrorKind::Host
            };
            Err(Error::try_message(kind, "Foreign pending token"))
        }
        (Ok(crate::HostOutcome::Done(values)), None) => Ok(values),
        (Err(error), None) => Err(error),
    };
    vm.cancellation.check()?;
    let output = result.map_err(|mut error| {
        if error.kind == ErrorKind::State {
            error = Error::host(error);
        }
        if matches!(error.kind, ErrorKind::Host | ErrorKind::State) {
            error.kind = ErrorKind::Host;
            name_native_error(
                &mut error,
                "Native operation failed: ",
                registration.library.name(),
                name,
            );
        }
        error
    })?;
    if let Some(spec) = &function.declaration {
        if !spec.accepts_results(vm, &output)? {
            return Err(Error::try_message(
                ErrorKind::HostContract,
                "Host result contract mismatch",
            ));
        }
    }
    if output.len() > 4096 {
        let mut error = Error::from_message(ErrorKind::Host, String::new());
        name_native_error(
            &mut error,
            "Invalid native result count: ",
            registration.library.name(),
            name,
        );
        return Err(error);
    }
    reserve_results(vm, output.len())?;
    vm.roots.get_many(&output).map(Some).map_err(|error| {
        if error.kind == ErrorKind::State {
            Error::try_message(ErrorKind::Host, "Foreign native result")
        } else {
            error
        }
    })
}

impl Vm {
    pub fn add_native_library(&mut self, library: NativeLibrary) -> Result<()> {
        if self.is_running() {
            return Err(Error::try_message(
                ErrorKind::State,
                "Cannot register native library while running",
            ));
        }
        if self.native_libraries.len() >= 256
            || self.native_functions.len() + library.0.exports.len() > 4096
        {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Native registration limit exceeded",
            ));
        }
        if self
            .native_libraries
            .iter()
            .any(|item| item.name() == library.name())
        {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Duplicate native library",
            ));
        }
        self.native_libraries
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Native library table allocation failed"))?;
        self.native_functions.add(&library)?;
        self.native_libraries.push(library);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "std")]
    use alloc::sync::Arc;

    #[test]
    fn native_export_name_limit_counts_utf16_units() {
        for (name, accepted) in [
            ("x".repeat(256), true),
            ("x".repeat(257), false),
            ("\u{4e2d}".repeat(256), true),
            ("\u{4e2d}".repeat(257), false),
            ("\u{1d400}".repeat(128), true),
            ("\u{1d400}".repeat(129), false),
        ] {
            let function =
                NativeFunction::new(0, 0, |context, _| Ok(alloc::vec![context.integer(42)?]))
                    .unwrap();
            let library = NativeLibrary::new(
                "host names",
                alloc::vec![1],
                BTreeMap::from([(name.clone(), function)]),
            );
            assert_eq!(library.is_ok(), accepted, "{}", name.chars().count());
            if let Ok(library) = library {
                let mut vm = Vm::default();
                vm.add_native_library(library).unwrap();
                let source = alloc::format!("(import (host names)) ({name})");
                assert_eq!(vm.eval(&source).unwrap().values, ["42"]);
            }
        }
    }

    #[cfg(feature = "std")]
    #[test]
    fn cancelled_pending_registration_does_not_allocate_identity_or_run_cleanup() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        let mut vm = Vm::default();
        let before = vm.operation_serial;
        let calls = Arc::new(AtomicUsize::new(0));
        let mut context = NativeContext {
            vm: &mut vm,
            pending: None,
            asynchronous: true,
            declaration: None,
            operation: None,
            host_grant: None,
        };
        context.vm.cancellation.cancel();
        let cancel = calls.clone();
        let close = calls.clone();
        let error = context
            .pending(
                core::time::Duration::from_secs(1),
                move || {
                    cancel.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
                move || {
                    close.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            )
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert!(context.pending.is_none());
        assert_eq!(context.vm.operation_serial, before);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        context.vm.cancellation = Cancellation::default();
        let token = context
            .pending(core::time::Duration::from_secs(1), || Ok(()), || Ok(()))
            .unwrap();
        assert_eq!(context.vm.operation_serial, before + 1);
        assert!(context.pending.as_ref().unwrap().same(&token));
        assert!(
            token
                .retire(Some(crate::PendingState::Abandoned))
                .1
                .iter()
                .all(Option::is_none)
        );
    }
}
