//! 将带签名的宿主调用绑定到一次真实的 Fiber 执行。单调时钟由宿主提供。
use crate::host_contract::{Declaration, HostFunctionSpec, ThreadPolicy, valid_capability};
use crate::{
    Clock, Engine, Error, ErrorKind, ExecutionIdentity, Fiber, FiberState, NativeContext,
    NativeFunction, Result, Root, SourceSpan, Vm,
};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

/// 绑定关闭标志使用可失败的引用计数分配。
/// 它只在注册表内部共享；宿主公开 API 仍然使用标准 `Arc`。
pub(crate) type ClosedFlag = triomphe::Arc<AtomicBool>;

mod deadlines;
mod scoped;
mod suspension;
pub use scoped::ScopedEnrollment;
pub use suspension::{HostSuspension, RegisteredCall, RegisteredOutcome};

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn check_identifier(text: &str) -> Result<()> {
    if text.is_empty()
        || text.len() > 2048
        || text.encode_utf16().count() > 512
        || text.chars().any(char::is_control)
    {
        return Err(Error::try_message(
            ErrorKind::Range,
            "Invalid host identity",
        ));
    }
    Ok(())
}

/// 身份对象由调度方创建，可供同一任务的多个绑定共享。
pub struct HostIdentity {
    task: String,
    attempt: String,
    epoch: u64,
    engine: triomphe::Arc<()>,
}
impl HostIdentity {
    pub fn matches_engine(&self, execution: &ExecutionIdentity) -> bool {
        triomphe::Arc::ptr_eq(&self.engine, &execution.engine)
    }
    pub fn task(&self) -> &str {
        &self.task
    }
    pub fn attempt(&self) -> &str {
        &self.attempt
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn new(engine: &Engine, task: String, attempt: String, epoch: u64) -> Result<Arc<Self>> {
        Self::with_engine_identity(engine.identity.clone(), task, attempt, epoch)
    }
    /// 执行器的注册回调可从当前 Fiber 建立同一引擎的授权身份。
    pub fn for_execution(
        execution: &ExecutionIdentity,
        task: String,
        attempt: String,
        epoch: u64,
    ) -> Result<Arc<Self>> {
        Self::with_engine_identity(execution.engine.clone(), task, attempt, epoch)
    }
    fn with_engine_identity(
        engine: triomphe::Arc<()>,
        task: String,
        attempt: String,
        epoch: u64,
    ) -> Result<Arc<Self>> {
        check_identifier(&task)?;
        check_identifier(&attempt)?;
        if epoch > i64::MAX as u64 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Invalid execution epoch",
            ));
        }
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_host_identity_arc_failure() {
            return Err(Error::allocation_failed("Host identity allocation failed"));
        }
        let value = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(Self {
            task,
            attempt,
            epoch,
            engine,
        })
        .map_err(|_| Error::allocation_failed("Host identity allocation failed"))?;
        // `Arc::from(Box<T>)` takes ownership of the already allocated box; it
        // does not perform a second fallible heap allocation on stable Rust.
        Ok(Arc::from(value))
    }
}

struct Budget {
    remaining: u64,
    revoked: bool,
    expired: bool,
    pending: Vec<suspension::Slot>,
}

pub struct HostAuthority {
    identity: Arc<HostIdentity>,
    trace: Arc<str>,
    capabilities: BTreeSet<String>,
    clock: Arc<dyn Clock>,
    admission_guard: Box<dyn Fn() -> bool + Send + Sync>,
    started: u64,
    lifetime_ns: u64,
    budget: Mutex<Budget>,
}
impl HostAuthority {
    pub fn new(
        identity: Arc<HostIdentity>,
        trace: String,
        capabilities: BTreeSet<String>,
        units: u64,
        lifetime: Duration,
        clock: Arc<dyn Clock>,
    ) -> Result<Arc<Self>> {
        Self::with_admission_guard(
            identity,
            trace,
            capabilities,
            units,
            lifetime,
            clock,
            || true,
        )
    }
    /// 会话守卫可从宿主所有者、定时线程或异步完成线程调用。
    pub fn with_admission_guard(
        identity: Arc<HostIdentity>,
        trace: String,
        capabilities: BTreeSet<String>,
        units: u64,
        lifetime: Duration,
        clock: Arc<dyn Clock>,
        admission_guard: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Arc<Self>> {
        check_identifier(&trace)?;
        if !(1..=i64::MAX as u64).contains(&units)
            || lifetime.is_zero()
            || lifetime > Duration::from_secs(7 * 86_400)
            || capabilities.len() > 256
            || capabilities.iter().any(|name| !valid_capability(name))
        {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Invalid host authority",
            ));
        }
        let started = clock.now();
        let admission_guard =
            <Box<_> as fallible_collections::FallibleBox<_>>::try_new(admission_guard)
                .map_err(|_| Error::allocation_failed("Host admission guard allocation failed"))?;
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_host_authority_arc_failure() {
            return Err(Error::allocation_failed("Host authority allocation failed"));
        }
        let value = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(Self {
            identity,
            trace: trace.into(),
            capabilities,
            clock,
            admission_guard,
            started,
            lifetime_ns: lifetime.as_nanos() as u64,
            budget: Mutex::new(Budget {
                remaining: units,
                revoked: false,
                expired: false,
                pending: Vec::new(),
            }),
        })
        .map_err(|_| Error::allocation_failed("Host authority allocation failed"))?;
        // Move the fallibly allocated box into the public std Arc without a
        // second allocation.
        Ok(Arc::from(value))
    }
    pub fn remaining_units(&self) -> u64 {
        locked(&self.budget).remaining
    }
    pub fn is_revoked(&self) -> bool {
        locked(&self.budget).revoked
    }
    pub fn revoke(&self) {
        self.terminate(false, None);
    }
}

pub struct Invocation {
    pub identity: Arc<HostIdentity>,
    pub trace: Arc<str>,
    pub execution: ExecutionIdentity,
    pub operation_id: u64,
    pub source: Option<SourceSpan>,
    grant: Grant,
    cancellation: crate::Cancellation,
}
impl Invocation {
    /// 在最后一次宿主副作用之前重新检查会话、时限和取消状态，不再次扣费。
    pub fn check_admission(&self) -> Result<()> {
        let window = self.grant.admission_window();
        let budget = locked(&self.grant.authority.budget);
        self.grant
            .check(&budget, window, &self.cancellation)
            .map(|_| ())
    }
}

#[derive(Clone)]
pub(crate) struct Grant {
    authority: Arc<HostAuthority>,
    closed: ClosedFlag,
}

#[derive(Default)]
struct Registrations {
    closed: bool,
    bindings: Vec<(ExecutionIdentity, Grant)>,
    enrolled: Vec<Weak<()>>,
    scopes: Vec<(ExecutionIdentity, triomphe::Arc<scoped::Route>)>,
    children: Vec<(triomphe::Arc<()>, Grant)>,
}
impl Registrations {
    fn authority(&self, execution: &ExecutionIdentity) -> Result<&Grant> {
        self.bindings
            .iter()
            .find(|(id, _)| id == execution)
            .map(|(_, a)| a)
            .ok_or_else(|| {
                Error::try_message(ErrorKind::HostPermission, "No matching Fiber binding")
            })
    }
}

pub(crate) struct Registry {
    state: Mutex<Registrations>,
    deadlines: deadlines::Deadlines,
    main_thread: Box<dyn Fn() -> bool + Send + Sync>,
}

/// Retain the Fiber enrollment identity through a fallible box before it is
/// converted into the public std `Arc`. The `OnceCell` is owned by the
/// Fiber's owner thread, so an already initialized identity can be reused
/// without allocating again.
pub(super) fn fiber_enrollment_life(fiber: &Fiber) -> Result<Weak<()>> {
    if let Some(enrollment) = fiber.enrollment.get() {
        return Ok(Arc::downgrade(enrollment));
    }
    #[cfg(feature = "test-support")]
    if crate::runtime_costs::consume_host_enrollment_arc_failure() {
        return Err(Error::allocation_failed(
            "Host enrollment allocation failed",
        ));
    }
    let value = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(())
        .map_err(|_| Error::allocation_failed("Host enrollment allocation failed"))?;
    let enrollment = fiber.enrollment.get_or_init(|| Arc::from(value));
    Ok(Arc::downgrade(enrollment))
}
impl Registry {
    pub(crate) fn select(&self, vm: &Vm) -> Result<Grant> {
        if vm.in_expansion() {
            return Err(Error::try_message(
                ErrorKind::HostPermission,
                "Expansion has no host binding",
            ));
        }
        let execution = vm.execution_identity();
        let route = {
            let state = locked(&self.state);
            if let Ok(grant) = state.authority(&execution) {
                return Ok(grant.clone());
            }
            state
                .scopes
                .iter()
                .find(|(id, _)| id == &execution)
                .map(|(_, route)| route.clone())
        }
        .ok_or_else(scoped::denied)?;
        route.select(self, &execution)
    }
    fn admit(&self, spec: &Declaration, context: &NativeContext<'_>) -> Result<Invocation> {
        let execution = context.execution_identity();
        let grant = context.host_grant.as_ref().ok_or_else(scoped::denied)?;
        let authority = &grant.authority;
        if spec.thread == ThreadPolicy::OwnerNonMain && (self.main_thread)() {
            return Err(Error::try_message(
                ErrorKind::HostThread,
                "Host function requires a non-main owner",
            ));
        }
        let window = grant.admission_window();
        let cancellation = context.cancellation();
        // 时钟和线程检测均可调用外部代码。返回后在绑定锁内复核，再原子地从共享授权扣费。
        let registrations = locked(&self.state);
        if registrations.closed || grant.closed.load(Ordering::Acquire) {
            return Err(scoped::denied());
        }
        let mut budget = locked(&authority.budget);
        grant.check(&budget, window, &cancellation)?;
        if !authority.capabilities.contains(&spec.capability) {
            return Err(Error::try_message(
                ErrorKind::HostPermission,
                "Host capability absent",
            ));
        }
        let operation_id = context.operation.ok_or_else(|| {
            Error::try_message(ErrorKind::State, "Missing host operation identity")
        })?;
        budget.remaining = budget
            .remaining
            .checked_sub(spec.cost_units)
            .ok_or_else(|| Error::try_message(ErrorKind::HostBudget, "Host budget exhausted"))?;
        Ok(Invocation {
            identity: authority.identity.clone(),
            trace: authority.trace.clone(),
            execution,
            operation_id,
            source: context.vm.last_span.clone(),
            grant: grant.clone(),
            cancellation,
        })
    }
}

pub struct Binding {
    registry: triomphe::Arc<Registry>,
    execution: ExecutionIdentity,
    child: Option<ClosedFlag>,
    command_route: Option<triomphe::Arc<()>>,
}
impl Binding {
    pub fn execution_identity(&self) -> &ExecutionIdentity {
        &self.execution
    }

    pub fn close(&self) {
        if let Some(key) = &self.child {
            self.registry.close_child(key);
            return;
        }
        let removed = {
            let mut state = locked(&self.registry.state);
            state
                .bindings
                .iter()
                .position(|(key, _)| key == &self.execution)
                .map(|i| {
                    let entry = state.bindings.swap_remove(i);
                    entry.1.closed.store(true, Ordering::Release);
                    entry
                })
        };
        if let Some((_, grant)) = removed {
            self.registry.deadlines.cancel(&grant);
            grant.close();
        }
    }
}
impl Drop for Binding {
    fn drop(&mut self) {
        self.close();
    }
}

pub struct HostRegistry(triomphe::Arc<Registry>);
impl HostRegistry {
    /// 创建宿主注册表；内存不足时返回 `Resource`，不会发布半成品状态。
    pub fn try_new(main_thread: impl Fn() -> bool + Send + Sync + 'static) -> Result<Self> {
        Self::try_with_timer(main_thread, true)
    }

    pub fn new(main_thread: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self::try_new(main_thread).expect("HostRegistry allocation failed")
    }
    /// 由宿主事件循环驱动时限检查。每次唤醒后应再次调用 poll_deadlines。
    pub fn try_with_manual_deadlines(
        main_thread: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Self> {
        Self::try_with_timer(main_thread, false)
    }

    pub fn with_manual_deadlines(main_thread: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self::try_with_manual_deadlines(main_thread).expect("HostRegistry allocation failed")
    }

    fn try_with_timer(
        main_thread: impl Fn() -> bool + Send + Sync + 'static,
        threaded: bool,
    ) -> Result<Self> {
        if crate::runtime_costs::consume_host_registry_owner_failure() {
            return Err(Error::allocation_failed(
                "Host registry owner predicate allocation failed",
            ));
        }
        let main_thread = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(main_thread)
            .map_err(|_| {
                Error::allocation_failed("Host registry owner predicate allocation failed")
            })?;
        let deadlines = deadlines::Deadlines::try_new(threaded)?;
        if crate::runtime_costs::consume_host_registry_arc_failure() {
            return Err(Error::allocation_failed(
                "Host registry storage allocation failed",
            ));
        }
        let registry = triomphe::Arc::try_new(Registry {
            state: Mutex::new(Registrations::default()),
            deadlines,
            main_thread,
        })
        .map_err(|_| Error::allocation_failed("Host registry storage allocation failed"))?;
        Ok(Self(registry))
    }

    #[cfg(test)]
    fn with_timer(main_thread: impl Fn() -> bool + Send + Sync + 'static, threaded: bool) -> Self {
        Self::try_with_timer(main_thread, threaded).expect("HostRegistry allocation failed")
    }
    /// 检查当前绑定的宿主时钟，返回下一次所需的最短等待时间。
    pub fn poll_deadlines(&self) -> Option<Duration> {
        self.0.deadlines.poll()
    }
    /// 等待关闭后的定时线程退出。超过时限返回 false。
    pub fn await_deadline_termination(&self, timeout: Duration) -> bool {
        self.0.deadlines.await_termination(timeout)
    }
    pub fn bind(&self, fiber: &Fiber, authority: Arc<HostAuthority>) -> Result<Binding> {
        let execution = fiber.execution_identity()?;
        if fiber.state() != FiberState::Ready {
            return Err(Error::try_message(ErrorKind::State, "Fiber must be ready"));
        }
        let grant = Grant {
            authority,
            closed: triomphe::Arc::try_new(AtomicBool::new(false)).map_err(|_| {
                Error::allocation_failed("Host binding close flag allocation failed")
            })?,
        };
        let delay = grant.remaining();
        let mut state = locked(&self.0.state);
        if state.closed {
            return Err(Error::try_message(ErrorKind::State, "Registry is closed"));
        }
        let life = fiber_enrollment_life(fiber)?;
        state.enrolled.retain(|weak| weak.strong_count() != 0);
        if state.enrolled.iter().any(|weak| weak.ptr_eq(&life)) {
            return Err(Error::try_message(
                ErrorKind::State,
                "Fiber was previously enrolled",
            ));
        }
        if state.bindings.len() + state.scopes.len() >= 128
            || state.bindings.len() + state.children.len() >= 128
            || state.enrolled.len() >= 4096
        {
            return Err(Error::try_message(
                ErrorKind::State,
                "Binding capacity exhausted",
            ));
        }
        if !triomphe::Arc::ptr_eq(&execution.engine, &grant.authority.identity.engine) {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Authority belongs to another Engine",
            ));
        }
        state
            .bindings
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Host binding allocation failed"))?;
        state
            .enrolled
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Host enrollment allocation failed"))?;
        self.0.deadlines.add(&grant, delay)?;
        state.bindings.push((execution.clone(), grant));
        state.enrolled.push(life);
        Ok(Binding {
            registry: self.0.clone(),
            execution,
            child: None,
            command_route: None,
        })
    }
    pub fn synchronous<F>(&self, spec: HostFunctionSpec, body: F) -> Result<NativeFunction>
    where
        F: Fn(&Invocation, &mut NativeContext<'_>, &[Root]) -> Result<Vec<Root>>
            + Send
            + Sync
            + 'static,
    {
        let spec = triomphe::Arc::try_new(spec).map_err(|_| {
            Error::allocation_failed("Host function specification allocation failed")
        })?;
        let checked = spec.clone();
        let state = self.0.clone();
        let mut function = NativeFunction::new(
            spec.declaration().minimum_arguments,
            spec.declaration().arguments.len(),
            move |context, args| {
                let call = state.admit(checked.declaration(), context)?;
                body(&call, context, args)
            },
        )?;
        function.registry = Some(self.0.clone());
        function.declaration = Some(spec);
        Ok(function)
    }
    pub fn close(&self) {
        let (previous, children, scopes) = {
            let mut state = locked(&self.0.state);
            state.closed = true;
            state.enrolled.clear();
            (
                core::mem::take(&mut state.bindings),
                core::mem::take(&mut state.children),
                core::mem::take(&mut state.scopes),
            )
        };
        for (_, grant) in previous {
            grant.close();
        }
        for (_, grant) in children {
            grant.close();
        }
        self.0.deadlines.shutdown();
        drop(scopes);
    }
}
impl Drop for HostRegistry {
    fn drop(&mut self) {
        self.close();
    }
}
