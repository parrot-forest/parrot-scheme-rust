use crate::owner_cell::{Shared, Weak};
use crate::{
    Cancellation, Clock, Error, ErrorKind, Evaluation, FileSystemHandle, HostIo, Limits,
    NativeLibrary, PendingToken, Result, RunState, Statistics, Vm,
};
use alloc::{string::String, sync::Arc, vec::Vec};
use core::{num::NonZeroUsize, task::Poll, time::Duration};
#[cfg(all(test, feature = "std"))]
mod tests;

#[derive(Clone)]
pub struct EngineConfig {
    pub limits: Limits,
    pub library_sources: Vec<String>,
    pub named_library_sources: Vec<(String, String)>,
    pub native_libraries: Vec<NativeLibrary>,
    pub host_io: Option<Arc<dyn HostIo>>,
    pub filesystem: Option<FileSystemHandle>,
    pub clock: Option<Arc<dyn Clock>>,
    pub security: crate::EngineSecurityPolicy,
    /// 可选跨 VM 只读共享模板；提供后 `Engine` 零 bootstrap 启动新纤程。
    pub template: Option<triomphe::Arc<crate::VmTemplate>>,
}
impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            library_sources: Vec::new(),
            named_library_sources: Vec::new(),
            native_libraries: Vec::new(),
            host_io: None,
            #[cfg(feature = "std")]
            filesystem: Some(
                crate::files::OsFileSystem::try_default()
                    .expect("default filesystem allocation failed; use EngineConfig::try_default"),
            ),
            #[cfg(not(feature = "std"))]
            filesystem: None,
            clock: None,
            security: crate::EngineSecurityPolicy::trusted_host(),
            template: None,
        }
    }
}
impl EngineConfig {
    /// 构造带默认文件系统的配置。与兼容性的 `Default` 不同，此入口会把
    /// 默认文件系统共享句柄的资源拒绝作为 `Resource` 返回。
    pub fn try_default() -> Result<Self> {
        Ok(Self {
            limits: Limits::default(),
            library_sources: Vec::new(),
            named_library_sources: Vec::new(),
            native_libraries: Vec::new(),
            host_io: None,
            #[cfg(feature = "std")]
            filesystem: Some(crate::files::OsFileSystem::try_default()?),
            #[cfg(not(feature = "std"))]
            filesystem: None,
            clock: None,
            security: crate::EngineSecurityPolicy::trusted_host(),
            template: None,
        })
    }

    /// 构造无默认文件系统的受控安全沙箱配置（L0–L2 推荐入口）。
    pub fn sandbox(policy: crate::EngineSecurityPolicy) -> Self {
        Self {
            limits: policy.apply_to_limits(&Limits::default()),
            library_sources: Vec::new(),
            named_library_sources: Vec::new(),
            native_libraries: Vec::new(),
            host_io: None,
            filesystem: None,
            clock: None,
            security: policy,
            template: None,
        }
    }

    /// 构造基于不可变 `VmTemplate` 的高性能共享模式引擎配置。
    pub fn with_template(template: triomphe::Arc<crate::VmTemplate>) -> Self {
        let policy = template.security_policy().clone();
        Self {
            limits: policy.apply_to_limits(&Limits::default()),
            library_sources: Vec::new(),
            named_library_sources: Vec::new(),
            native_libraries: Vec::new(),
            host_io: None,
            filesystem: None,
            clock: None,
            security: policy,
            template: Some(template),
        }
    }

    /// 使用宿主指定的文件目录，覆盖当前配置中的文件系统后端。
    #[cfg(feature = "std")]
    pub fn with_working_directory(
        mut self,
        directory: impl AsRef<std::path::Path>,
    ) -> std::io::Result<Self> {
        self.filesystem = Some(crate::OsFileSystem::in_directory(directory)?);
        Ok(self)
    }

    /// 以明确的绝对基准目录配置文件系统，不调用标准库获取 CWD。
    #[cfg(feature = "std")]
    pub fn with_working_directory_from(
        mut self,
        base: impl AsRef<std::path::Path>,
        directory: impl AsRef<std::path::Path>,
    ) -> std::io::Result<Self> {
        self.filesystem = Some(crate::OsFileSystem::in_directory_from(base, directory)?);
        Ok(self)
    }
    fn vm(&self, libraries: crate::LibrarySet, instructions: u64) -> Result<Vm> {
        let separator = self
            .host_io
            .as_ref()
            .map_or(crate::HOST_LINE_SEPARATOR, |host| host.line_separator());
        let limits = Limits {
            instructions,
            ..self.security.apply_to_limits(&self.limits)
        };
        let mut vm = if let Some(template) = &self.template {
            Vm::from_template(template, limits)?
        } else {
            let effective_libraries = if self.security.is_trusted() {
                libraries
            } else {
                self.security.allowed_libraries.clone()
            };
            Vm::with_host_line_separator(limits, effective_libraries, None, separator)?
        };
        if self.security.allow_host_io {
            vm.set_host_io(self.host_io.clone())?;
        }
        if self.security.allow_filesystem {
            vm.set_filesystem_handle(self.filesystem.clone())?;
        } else {
            vm.set_filesystem_handle(None)?;
        }
        if let Some(clock) = &self.clock {
            vm.set_clock(clock.clone())?;
        }
        vm.apply_security_policy(self.security.clone())?;
        Ok(vm)
    }

    fn register_libraries(&self, vm: &mut Vm) -> Result<()> {
        for source in &self.library_sources {
            vm.add_library_source(source)?;
        }
        for (name, source) in &self.named_library_sources {
            vm.add_library_source_named(name, source)?;
        }
        for library in &self.native_libraries {
            vm.add_native_library(library.clone())?;
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FiberState {
    Ready,
    Running,
    Waiting,
    Succeeded,
    Failed,
    Cancelled,
}
impl FiberState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}
struct Execution {
    closed: bool,
    command_admission: Option<triomphe::Arc<core::sync::atomic::AtomicBool>>,
    vm: Vm,
    state: FiberState,
    outcome: Option<Result<Evaluation>>,
}
impl Execution {
    fn set_command_admission(&self, allowed: bool) {
        if let Some(flag) = &self.command_admission {
            flag.store(allowed, core::sync::atomic::Ordering::Release);
        }
    }
    fn fail(&mut self, failure: Error) -> Error {
        self.set_command_admission(false);
        self.state = if failure.kind == ErrorKind::Cancelled {
            FiberState::Cancelled
        } else {
            FiberState::Failed
        };
        self.outcome = Some(Err(failure.diagnostic_copy()));
        failure
    }
    fn result(&self, unavailable: &'static str) -> Result<Evaluation> {
        match &self.outcome {
            Some(Ok(result)) => result.try_clone(),
            Some(Err(failure)) => Err(failure.diagnostic_copy()),
            None => Err(Error::try_message(ErrorKind::State, unavailable)),
        }
    }
    fn close(&mut self) -> Result<()> {
        self.set_command_admission(false);
        self.closed = true;
        if self.state.is_terminal() {
            return self.vm.close_interaction();
        }
        self.vm.cancel();
        let termination = match self.vm.run_slice(1) {
            Err(error) => {
                let clean = error.is_clean_cancellation();
                let error = self.fail(error);
                if clean { Ok(()) } else { Err(error) }
            }
            _ => Err(self.fail(Error::try_message(
                ErrorKind::State,
                "Cancelled Fiber did not terminate",
            ))),
        };
        let cleanup = self.vm.close_interaction();
        crate::error::merge_cleanup(termination, cleanup)
    }
}
/// Fiber 只能由所属调度线程操作；跨线程取消使用 Cancellation。
///
/// ```compile_fail
/// use parrot_scheme_rust::Engine;
/// let mut engine = Engine::default();
/// let fiber = engine.start("42").unwrap();
/// std::thread::spawn(move || fiber.run_slice(1));
/// ```
pub struct Fiber {
    pub(crate) enrollment: core::cell::OnceCell<crate::SharedHandle<()>>,
    execution: Shared<Execution>,
    cancellation: Cancellation,
}
impl Fiber {
    pub(crate) fn command_admission(
        &self,
    ) -> Result<triomphe::Arc<core::sync::atomic::AtomicBool>> {
        let mut execution = self.execution.try_borrow_mut().map_err(|_| {
            Error::try_message(ErrorKind::State, "Cannot prepare Fiber command admission")
        })?;
        if let Some(flag) = &execution.command_admission {
            return Ok(flag.clone());
        }
        let flag = triomphe::Arc::try_new(core::sync::atomic::AtomicBool::new(true))
            .map_err(|_| Error::allocation_failed("Command admission allocation failed"))?;
        execution.command_admission = Some(flag.clone());
        Ok(flag)
    }
    pub fn execution_identity(&self) -> Result<crate::ExecutionIdentity> {
        let execution = self.execution.try_borrow().map_err(|_| {
            Error::try_message(ErrorKind::State, "Cannot inspect Fiber during dispatch")
        })?;
        Ok(execution.vm.execution_identity())
    }
    pub fn resources(&self) -> crate::ResourceUsage {
        self.execution.borrow().vm.resources()
    }
    pub fn state(&self) -> FiberState {
        self.execution.borrow().state
    }
    pub fn is_terminal(&self) -> bool {
        self.state().is_terminal()
    }
    pub fn cancellation(&self) -> Cancellation {
        self.cancellation.clone()
    }
    pub fn cancel(&self) {
        self.cancellation.cancel();
    }
    pub fn statistics(&self) -> Statistics {
        self.execution.borrow().vm.statistics().clone()
    }
    /// 显式分片回收，不改变 Fiber 终态或已保存的求值结果。
    pub fn collect_garbage_slice(&self, steps: NonZeroUsize) -> Result<Poll<()>> {
        crate::native::check_entry()?;
        self.execution
            .try_borrow_mut()
            .map_err(|_| Error::try_message(ErrorKind::State, "Cannot collect running Fiber"))?
            .vm
            .collect_garbage_slice(steps)
    }

    pub fn pending_operation(&self) -> Option<PendingToken> {
        self.execution.borrow().vm.pending_operation()
    }
    pub fn cleanup_failures(&self) -> Vec<Error> {
        self.execution.borrow().vm.cleanup_failures().to_vec()
    }
    /// 复制清理错误。分配失败时返回资源错误，不修改原记录，可释放内存后重试。
    pub fn try_cleanup_failures(&self) -> Result<Vec<Error>> {
        let execution = self.execution.try_borrow().map_err(|_| {
            Error::try_message(ErrorKind::State, "Cannot inspect Fiber during dispatch")
        })?;
        let failures = execution.vm.cleanup_failures();
        let exhausted = || Error::allocation_failed("Cannot copy cleanup failures");
        let mut copy = Vec::new();
        copy.try_reserve_exact(failures.len())
            .map_err(|_| exhausted())?;
        for failure in failures {
            copy.push(failure.try_diagnostic_copy().ok_or_else(exhausted)?);
        }
        Ok(copy)
    }
    pub fn result(&self) -> Result<Evaluation> {
        crate::native::check_entry()?;
        self.execution.borrow().result("Fiber is not terminal")
    }
    pub fn run_slice(&self, budget: u64) -> Result<FiberState> {
        self.dispatch_slice(budget, false)
    }
    pub(crate) fn dispatch_slice(
        &self,
        budget: u64,
        stop_at_host_boundary: bool,
    ) -> Result<FiberState> {
        crate::native::check_entry()?;
        if budget == 0 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Slice must be positive",
            ));
        }
        let mut execution = self
            .execution
            .try_borrow_mut()
            .map_err(|_| Error::try_message(ErrorKind::State, "Recursive Fiber dispatch"))?;
        if execution.state.is_terminal() {
            return Ok(execution.state);
        }
        execution.state = FiberState::Running;
        execution.set_command_admission(true);
        match execution.vm.dispatch_slice(budget, stop_at_host_boundary) {
            Ok(RunState::Yielded) => execution.state = FiberState::Ready,
            Ok(RunState::Waiting { .. }) => execution.state = FiberState::Waiting,
            Ok(RunState::Complete(result)) => {
                execution.state = FiberState::Succeeded;
                execution.outcome = Some(Ok(result));
            }
            Err(error) => return Err(execution.fail(error)),
        }
        execution.set_command_admission(execution.state == FiberState::Ready);
        Ok(execution.state)
    }
    pub fn close(&self) -> Result<()> {
        crate::native::check_entry()?;
        self.execution
            .try_borrow_mut()
            .map_err(|_| Error::try_message(ErrorKind::State, "Cannot close running Fiber"))?
            .close()
    }
}
impl Drop for Fiber {
    fn drop(&mut self) {
        if let Ok(mut execution) = self.execution.try_borrow_mut() {
            let _ = execution.close();
        }
    }
}
/// 独占调度器管理最多四个同时活跃的 Fiber。编译失败不消耗执行槽位。
///
/// ```compile_fail
/// use parrot_scheme_rust::Engine;
/// let engine = Engine::default();
/// std::thread::spawn(move || drop(engine));
/// ```
pub struct Engine {
    libraries: crate::LibrarySet,
    pub(crate) identity: triomphe::Arc<()>,
    wake: crate::wake::Signal,
    config: EngineConfig,
    fibers: Vec<Weak<Execution>>,
    interactions: Vec<Weak<Execution>>,
    closed: bool,
}
impl Default for Engine {
    fn default() -> Self {
        Self::try_default().expect("Engine allocation failed; use Engine::try_default")
    }
}
impl Engine {
    pub fn owns_execution(&self, identity: &crate::ExecutionIdentity) -> bool {
        triomphe::Arc::ptr_eq(&self.identity, &identity.engine)
    }
    pub fn new(config: EngineConfig) -> Self {
        Self::with_libraries(config, crate::LibrarySet::default())
    }
    /// 可失败的 Engine 启动入口。旧的 `new` 保留作为兼容 API；新宿主应
    /// 使用这个入口，让执行身份和唤醒信号的资源拒绝返回 `Resource`。
    pub fn try_new(config: EngineConfig) -> Result<Self> {
        Self::try_with_libraries(config, crate::LibrarySet::default())
    }
    /// 使用默认配置创建可失败 Engine。宿主应优先使用此入口，避免默认
    /// 文件系统共享句柄通过兼容性的 `EngineConfig::default` 不可失败发布。
    pub fn try_default() -> Result<Self> {
        Self::try_new(EngineConfig::try_default()?)
    }
    pub fn with_libraries(config: EngineConfig, libraries: crate::LibrarySet) -> Self {
        Self::try_with_libraries(config, libraries)
            .expect("Engine allocation failed; use Engine::try_with_libraries")
    }
    /// 可失败的 Engine 启动入口，允许共享已创建的唤醒信号。
    pub fn try_with_libraries(config: EngineConfig, libraries: crate::LibrarySet) -> Result<Self> {
        Self::try_with_work_signal(config, crate::wake::Signal::try_engine_new()?, libraries)
    }
    pub(crate) fn try_with_work_signal(
        config: EngineConfig,
        wake: crate::wake::Signal,
        libraries: crate::LibrarySet,
    ) -> Result<Self> {
        Ok(Self {
            libraries,
            config,
            wake,
            identity: triomphe::Arc::try_new(())
                .map_err(|_| Error::allocation_failed("Engine identity allocation failed"))?,
            fibers: Vec::new(),
            interactions: Vec::new(),
            closed: false,
        })
    }
    pub fn is_closed(&self) -> bool {
        self.closed
    }
    pub fn start(&mut self, source: &str) -> Result<Fiber> {
        self.start_named("embedded.ss", source)
    }
    pub fn start_named(&mut self, name: &str, source: &str) -> Result<Fiber> {
        self.start_fiber(source, self.config.limits.instructions, || {
            let arguments = crate::programs::named_arguments(name)?;
            Ok((Cancellation::try_new()?, arguments))
        })
    }
    pub fn start_with(
        &mut self,
        source: &str,
        budget: u64,
        cancellation: Cancellation,
        arguments: Vec<String>,
    ) -> Result<Fiber> {
        self.start_fiber(source, budget, || Ok((cancellation, arguments)))
    }
    fn start_fiber(
        &mut self,
        source: &str,
        budget: u64,
        invocation: impl FnOnce() -> Result<(Cancellation, Vec<String>)>,
    ) -> Result<Fiber> {
        crate::native::check_entry()?;
        if self.closed {
            return Err(Error::try_message(ErrorKind::State, "Engine is closed"));
        }
        self.fibers.retain(|fiber| {
            fiber
                .upgrade()
                .is_some_and(|fiber| !fiber.borrow().state.is_terminal())
        });
        if self.fibers.len() >= 4 {
            return Err(Error::try_message(
                ErrorKind::State,
                "Engine live Fiber limit exceeded",
            ));
        }
        let (cancellation, arguments) = invocation()?;
        let mut vm = self.config.vm(self.libraries.clone(), budget)?;
        let name = crate::programs::copy_argument(
            arguments.first().map_or("embedded.ss", String::as_str),
        )?;
        vm.set_command_line(arguments)?;
        if budget == 0 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Instruction budget must be positive",
            ));
        }
        cancellation
            .check()
            .map_err(|error| error.at_source_start(&name))?;
        vm.set_cancellation(cancellation.clone())?;
        self.config.register_libraries(&mut vm)?;
        vm.operation_identity.engine = self.identity.clone();
        vm.operation_identity.wake = self.wake.clone();
        cancellation.subscribe(&self.wake)?;
        vm.start_named(&name, source)?;
        self.fibers
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Fiber registry allocation failed"))?;
        let execution = Shared::try_new(
            Execution {
                closed: false,
                command_admission: None,
                vm,
                state: FiberState::Ready,
                outcome: None,
            },
            "Execution state allocation failed",
        )?;
        self.fibers.push(Shared::downgrade(&execution));
        Ok(Fiber {
            enrollment: core::cell::OnceCell::new(),
            execution,
            cancellation,
        })
    }
    pub fn evaluate(&mut self, source: &str) -> Result<Evaluation> {
        let fiber = self.start(source)?;
        while !fiber.is_terminal() {
            if crate::ThreadInterrupt::is_current_interrupted() {
                fiber.cancel();
            }
            if fiber.run_slice(4096)? == FiberState::Waiting {
                if let Some(token) = fiber.pending_operation() {
                    token.wait(&fiber.cancellation);
                }
            }
        }
        fiber.result()
    }
    pub fn evaluate_named(&mut self, name: &str, source: &str) -> Result<Evaluation> {
        let fiber = self.start_named(name, source)?;
        while !fiber.is_terminal() {
            if crate::ThreadInterrupt::is_current_interrupted() {
                fiber.cancel();
            }
            if fiber.run_slice(4096)? == FiberState::Waiting {
                if let Some(token) = fiber.pending_operation() {
                    token.wait(&fiber.cancellation);
                }
            }
        }
        fiber.result()
    }
    pub fn interaction(&mut self) -> Result<Interaction> {
        self.create_interaction(None)
    }
    pub fn interaction_with_cancellation(
        &mut self,
        cancellation: Cancellation,
    ) -> Result<Interaction> {
        self.create_interaction(Some(cancellation))
    }
    fn create_interaction(&mut self, cancellation: Option<Cancellation>) -> Result<Interaction> {
        crate::native::check_entry()?;
        if self.closed {
            return Err(Error::try_message(ErrorKind::State, "Engine is closed"));
        }
        let mut vm = self
            .config
            .vm(self.libraries.clone(), self.config.limits.instructions)?;
        if let Some(cancellation) = cancellation {
            cancellation
                .check()
                .map_err(|error| error.at_source_start("<repl-init>"))?;
            vm.set_cancellation(cancellation)?;
        }
        self.config.register_libraries(&mut vm)?;
        vm.enable_interaction()?;
        vm.operation_identity.engine = self.identity.clone();
        vm.operation_identity.wake = self.wake.clone();
        vm.cancellation.subscribe(&self.wake)?;
        self.interactions.retain(|s| s.strong_count() != 0);
        self.interactions
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Interaction registry allocation failed"))?;
        let execution = Shared::try_new(
            Execution {
                closed: false,
                command_admission: None,
                vm,
                state: FiberState::Succeeded,
                outcome: None,
            },
            "Execution state allocation failed",
        )?;
        self.interactions.push(Shared::downgrade(&execution));
        Ok(Interaction { execution })
    }
    /// 只观察就绪状态，不派发语言代码、不运行资源清理。
    pub fn await_work(&self, maximum: Duration) -> Result<bool> {
        crate::native::check_entry()?;
        if self.closed {
            return Err(Error::try_message(ErrorKind::State, "Engine is closed"));
        }
        if maximum.as_nanos() > (i64::MAX / 4) as u128 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Wait duration exceeds monotonic clock range",
            ));
        }
        let started = std::time::Instant::now();
        let interrupt = crate::ThreadInterrupt::try_current()?;
        interrupt.subscribe(&self.wake)?;
        loop {
            let observed = self.wake.generation();
            if interrupt.take() {
                return Err(Error::try_message(
                    ErrorKind::Interrupted,
                    "Owner wait interrupted",
                ));
            }
            let mut active = false;
            let mut nearest = maximum.saturating_sub(started.elapsed());
            for fiber in self.fibers.iter().filter_map(Weak::upgrade) {
                let fiber = fiber.borrow();
                if fiber.state.is_terminal() {
                    continue;
                }
                active = true;
                if fiber.vm.cancellation.needs_poll() {
                    nearest = nearest.min(Duration::from_millis(10));
                }
                if fiber.state == FiberState::Ready || fiber.vm.cancellation.is_cancelled() {
                    return Ok(true);
                }
                if let Some(token) = &fiber.vm.host_wait {
                    if token.ready() {
                        return Ok(true);
                    }
                    nearest = nearest.min(token.remaining());
                }
            }
            if !active || started.elapsed() >= maximum {
                return Ok(false);
            }
            self.wake.wait(observed, Some(nearest));
        }
    }
    pub fn close(&mut self) -> Result<()> {
        crate::native::check_entry()?;
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        let mut failure: Option<Error> = None;
        for fiber in self
            .fibers
            .drain(..)
            .chain(self.interactions.drain(..))
            .filter_map(|fiber| fiber.upgrade())
        {
            if let Err(error) = fiber.borrow_mut().close() {
                failure = Some(match failure {
                    None => error,
                    Some(first) => first.with_cleanup(error),
                });
            }
        }
        failure.map_or(Ok(()), Err)
    }
}
/// 同一 owner 上的持久交互环境；关闭 Engine 同时关闭其全部会话。
pub struct Interaction {
    execution: Shared<Execution>,
}
impl Interaction {
    fn access(&self) -> Result<core::cell::RefMut<'_, Execution>> {
        crate::native::check_entry()?;
        let state = self
            .execution
            .try_borrow_mut()
            .map_err(|_| Error::try_message(ErrorKind::State, "Recursive interaction dispatch"))?;
        if state.closed {
            return Err(Error::try_message(
                ErrorKind::State,
                "Interaction is closed",
            ));
        }
        Ok(state)
    }
    pub fn start(&self, name: &str, source: &str) -> Result<()> {
        let mut state = self.access()?;
        state.vm.check_submission()?;
        state.vm.start_named(name, source)?;
        state.outcome = None;
        state.state = FiberState::Ready;
        Ok(())
    }
    pub fn state(&self) -> Result<FiberState> {
        Ok(self.access()?.state)
    }
    pub fn is_terminal(&self) -> Result<bool> {
        Ok(self.state()?.is_terminal())
    }
    /// 默认交互会话的取消标志在预览及各次提交间保持身份；外部标志不会自动清除。
    pub fn cancellation(&self) -> Result<Cancellation> {
        Ok(self.access()?.vm.cancellation.clone())
    }
    pub fn cancel(&self) -> Result<()> {
        self.access()?.vm.cancel();
        Ok(())
    }
    pub fn budget(&self, budget: u64) -> Result<()> {
        self.access()?.vm.set_instruction_budget(budget)
    }
    pub fn read_line(&self) -> Result<Option<String>> {
        self.access()?.vm.interaction_read_line()
    }
    /// 在交互会话空闲或失败后分片回收，保留原结果和调试快照。
    pub fn collect_garbage_slice(&self, steps: NonZeroUsize) -> Result<Poll<()>> {
        self.access()?.vm.collect_garbage_slice(steps)
    }

    pub fn inspect_input(&self, name: &str, source: &str) -> Result<crate::InputStatus> {
        self.access()?.vm.inspect_input(name, source)
    }
    pub fn syntax_bindings(&self) -> Result<Vec<String>> {
        self.access()?.vm.try_syntax_bindings()
    }
    pub fn resources(&self) -> Result<crate::ResourceUsage> {
        Ok(self.access()?.vm.resources())
    }
    pub fn with_debugger<T>(&self, operation: impl FnOnce(&mut crate::Debugger) -> T) -> Result<T> {
        Ok(operation(&mut self.access()?.vm.debugger))
    }
    pub fn paused(&self) -> Result<bool> {
        Ok(self.access()?.vm.debugger.paused())
    }
    pub fn event(&self) -> Result<crate::DebugEvent> {
        self.access()?.vm.try_debug_event()
    }
    pub fn resume(&self, mode: crate::DebugMode) -> Result<()> {
        let mut state = self.access()?;
        let event = state.vm.try_debug_event()?;
        state.vm.debugger.resume(mode, event);
        Ok(())
    }
    pub fn snapshot(&self) -> Result<crate::DebugSnapshot> {
        let state = self.access()?;
        if let Some(snapshot) = state.vm.debugger.failure_snapshot() {
            return snapshot.try_clone();
        }
        let mut snapshot = state.vm.debug_snapshot(
            state
                .outcome
                .as_ref()
                .and_then(|result| result.as_ref().err()),
        );
        let name = match state.state {
            FiberState::Ready => "READY",
            FiberState::Running => "RUNNING",
            FiberState::Waiting => "WAITING",
            FiberState::Succeeded => "SUCCEEDED",
            FiberState::Failed => "FAILED",
            FiberState::Cancelled => "CANCELLED",
        };
        snapshot.state.clear();
        snapshot
            .state
            .try_reserve_exact(name.len())
            .map_err(|_| Error::allocation_failed("Cannot copy snapshot state"))?;
        snapshot.state.push_str(name);
        Ok(snapshot)
    }
    pub fn inspect(&self, name: &str, frame: usize) -> Result<String> {
        self.access()?.vm.inspect(name, frame)
    }
    pub fn disassemble(&self, name: &str) -> Result<Vec<String>> {
        self.access()?.vm.disassemble(name)
    }
    pub fn result(&self) -> Result<Evaluation> {
        self.access()?.result("Interaction is not terminal")
    }
    pub fn pump(&self, budget: u64) -> Result<FiberState> {
        if budget == 0 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Slice must be positive",
            ));
        }
        let mut state = self.access()?;
        if state.state.is_terminal() {
            return Ok(state.state);
        }
        state.state = FiberState::Running;
        match state.vm.run_slice(budget) {
            Ok(RunState::Yielded) => state.state = FiberState::Ready,
            Ok(RunState::Waiting { .. }) => state.state = FiberState::Waiting,
            Ok(RunState::Complete(result)) => {
                state.state = FiberState::Succeeded;
                state.outcome = Some(Ok(result));
            }
            Err(error) => return Err(state.fail(error)),
        }
        Ok(state.state)
    }
    pub fn evaluate(&self, name: &str, source: &str) -> Result<Evaluation> {
        self.start(name, source)?;
        while !self.is_terminal()? {
            if crate::ThreadInterrupt::is_current_interrupted() {
                self.cancel()?;
            }
            if self.paused()? {
                return Err(Error::try_message(
                    ErrorKind::State,
                    "Interaction is paused",
                ));
            }
            if self.pump(4096)? == FiberState::Waiting {
                let token = self.access()?.vm.pending_operation();
                if let Some(token) = token {
                    token.wait(&self.cancellation()?);
                }
            }
        }
        self.result()
    }
    pub fn close(&self) -> Result<()> {
        crate::native::check_entry()?;
        let mut state = self.execution.try_borrow_mut().map_err(|_| {
            Error::try_message(ErrorKind::State, "Cannot close running interaction")
        })?;
        if state.closed {
            return Ok(());
        }
        state.close()
    }
}
impl Drop for Interaction {
    fn drop(&mut self) {
        let _ = self.close();
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[cfg(test)]
mod library_registration_cancellation_tests {
    use super::*;

    #[test]
    fn cleanup_read_storage_busy_fiber_returns_state_and_can_retry() {
        let mut engine = Engine::default();
        let fiber = engine.start("42").unwrap();
        let active = fiber.execution.try_borrow_mut().unwrap();
        assert_eq!(
            fiber.try_cleanup_failures().unwrap_err().kind,
            ErrorKind::State
        );
        drop(active);
        assert_eq!(
            fiber.try_cleanup_failures().unwrap(),
            fiber.cleanup_failures()
        );
    }

    #[test]
    fn engine_library_registration_observes_the_caller_token() {
        let mut engine = Engine::new(EngineConfig {
            named_library_sources: vec![("broken.sls".into(), "(]".into())],
            ..EngineConfig::default()
        });
        let cancelled = Cancellation::default();
        cancelled.cancel();
        let fiber = engine.start_with("42", 100, cancelled.clone(), vec!["program.ss".into()]);
        assert_eq!(fiber.err().unwrap().kind, ErrorKind::Cancelled);
        let session = engine.interaction_with_cancellation(cancelled.clone());
        assert_eq!(session.err().unwrap().kind, ErrorKind::Cancelled);
        let invalid = engine.start_with("42", 100, cancelled, vec![]);
        assert_eq!(invalid.err().unwrap().kind, ErrorKind::Range);
        let cancelled = Cancellation::default();
        cancelled.cancel();
        let invalid_budget = engine.start_with("42", 0, cancelled, vec!["x".into()]);
        assert_eq!(invalid_budget.err().unwrap().kind, ErrorKind::Range);
        let fresh = engine.start("42");
        assert_eq!(fresh.err().unwrap().kind, ErrorKind::Reader);
    }

    #[test]
    fn precancelled_interaction_rejects_its_initial_submission() {
        let mut engine = Engine::default();
        let cancelled = Cancellation::default();
        cancelled.cancel();
        let session = engine.interaction_with_cancellation(cancelled);
        assert_eq!(session.err().unwrap().kind, ErrorKind::Cancelled);
        assert_eq!(engine.evaluate("42").unwrap().values, ["42"]);
    }
}
