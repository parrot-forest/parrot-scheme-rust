use crate::{Datum, Error, ErrorKind, Result, Root};
use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::time::Duration;
use std::sync::{Mutex, MutexGuard};

/// 单调时钟的纳秒计数允许 u64 回绕；同一操作只能使用同一个时钟。
pub trait Clock: Send + Sync {
    fn now(&self) -> u64;
}
#[derive(Clone)]
pub(crate) struct SystemClock(std::time::Instant);
impl Default for SystemClock {
    fn default() -> Self {
        Self(std::time::Instant::now())
    }
}
impl Clock for SystemClock {
    fn now(&self) -> u64 {
        self.0.elapsed().as_nanos() as u64
    }
}

/// VM 内部持有的时钟句柄。
///
/// 默认单调时钟是每个 VM 独有的 `Instant`，不需要为共享引用计数控制块
/// 申请堆内存；宿主注入的时钟仍通过公开的 `Arc<dyn Clock>` 保持跨线程共享。
/// 这使 VM 启动少一个无法返回 `Resource` 的标准 `Arc::new` 入口，同时不改变
/// `Clock`、`EngineConfig` 或宿主 API 的类型。
#[derive(Clone)]
pub(crate) enum ClockHandle {
    System(SystemClock),
    Shared(Arc<dyn Clock>),
}

impl ClockHandle {
    pub(crate) fn system() -> Self {
        Self::System(SystemClock::default())
    }

    pub(crate) fn now(&self) -> u64 {
        match self {
            Self::System(clock) => clock.now(),
            Self::Shared(clock) => clock.now(),
        }
    }
}

impl<T: Clock + 'static> From<Arc<T>> for ClockHandle {
    fn from(clock: Arc<T>) -> Self {
        let clock: Arc<dyn Clock> = clock;
        Self::Shared(clock)
    }
}

impl From<Arc<dyn Clock>> for ClockHandle {
    fn from(clock: Arc<dyn Clock>) -> Self {
        Self::Shared(clock)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingState {
    Pending,
    Succeeded,
    Failed,
    TimedOut,
    Cancelled,
    Abandoned,
}

pub enum HostOutcome {
    Done(Vec<Root>),
    Pending(PendingToken),
}

/// 清理 panic 的原始载荷仅向宿主开放，Scheme 无法捕获或检查它。
pub struct FatalPanic(Mutex<Box<dyn core::any::Any + Send>>);
impl core::fmt::Debug for FatalPanic {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("FatalPanic { .. }")
    }
}
impl core::fmt::Display for FatalPanic {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Native cleanup panicked")
    }
}
impl core::error::Error for FatalPanic {}
impl FatalPanic {
    pub fn with_payload<T: 'static, R>(&self, inspect: impl FnOnce(Option<&T>) -> R) -> R {
        let payload = self.0.lock().unwrap_or_else(|p| p.into_inner());
        inspect(payload.downcast_ref::<T>())
    }
}
pub(crate) fn fatal_panic(payload: Box<dyn core::any::Any + Send>) -> Error {
    let mut error = Error::try_message(ErrorKind::Fatal, "Native operation panicked");
    error.set_panic_cause(FatalPanic(Mutex::new(payload)));
    error
}

pub(crate) enum Completion {
    Data(Vec<Datum>),
    Values(Vec<Root>),
}
type Hook = Box<dyn FnOnce() -> Result<()> + Send>;
struct State {
    state: PendingState,
    completion: Option<Result<Completion>>,
    retired: bool,
    rejected: u64,
    cancel: Option<Hook>,
    close: Option<Hook>,
}
struct Shared {
    declaration: Option<triomphe::Arc<crate::host_contract::HostFunctionSpec>>,
    state: Mutex<State>,
    clock: ClockHandle,
    started: u64,
    duration: u64,
    operation: u64,
    identity: Identity,
}
#[derive(Clone)]
pub(crate) struct Identity {
    pub engine: triomphe::Arc<()>,
    pub fiber: triomphe::Arc<()>,
    generation: triomphe::Arc<()>,
    pub wake: crate::wake::Signal,
}

/// 可跨线程保存的不透明执行身份。比较使用 VM 已分配的标识，并不持有 VM 或调度器。
#[derive(Clone, Debug)]
pub struct ExecutionIdentity {
    pub(crate) engine: triomphe::Arc<()>,
    fiber: triomphe::Arc<()>,
    generation: triomphe::Arc<()>,
}

impl Identity {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            generation: Self::new_generation()?,
            engine: triomphe::Arc::try_new(()).map_err(|_| {
                Error::allocation_failed("Execution engine identity allocation failed")
            })?,
            fiber: triomphe::Arc::try_new(()).map_err(|_| {
                Error::allocation_failed("Execution fiber identity allocation failed")
            })?,
            // VM 内部唤醒信号也以可失败控制块发布。
            wake: crate::wake::Signal::try_pending_new()?,
        })
    }

    fn new_generation() -> Result<triomphe::Arc<()>> {
        triomphe::Arc::try_new(())
            .map_err(|_| Error::allocation_failed("Execution generation allocation failed"))
    }

    pub(crate) fn advance_generation(&mut self) -> Result<()> {
        // 快照与待完成操作持有各自的引用。独占时已没有可比较的旧代号。
        if !self.generation.is_unique() {
            self.generation = Self::new_generation()?;
        }
        Ok(())
    }

    fn snapshot(&self) -> ExecutionIdentity {
        ExecutionIdentity {
            engine: self.engine.clone(),
            fiber: self.fiber.clone(),
            generation: self.generation.clone(),
        }
    }
}

impl ExecutionIdentity {
    pub fn same_engine(&self, other: &Self) -> bool {
        triomphe::Arc::ptr_eq(&self.engine, &other.engine)
    }
    pub fn same_fiber(&self, other: &Self) -> bool {
        triomphe::Arc::ptr_eq(&self.fiber, &other.fiber)
    }
    pub fn same_generation(&self, other: &Self) -> bool {
        triomphe::Arc::ptr_eq(&self.generation, &other.generation)
    }
}

impl PartialEq for ExecutionIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.same_engine(other) && self.same_fiber(other) && self.same_generation(other)
    }
}
impl Eq for ExecutionIdentity {}
/// 回调线程只发布一次完成消息。取消/关闭钩子始终由 VM 所在线程执行。
#[derive(Clone)]
pub struct PendingToken(triomphe::Arc<Shared>);
impl core::fmt::Debug for PendingToken {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PendingToken")
            .field("operation", &self.operation_id())
            .field("state", &self.state())
            .finish()
    }
}
impl PendingToken {
    pub(crate) fn new(
        duration: Duration,
        clock: impl Into<ClockHandle>,
        operation: u64,
        identity: Identity,
        declaration: Option<triomphe::Arc<crate::host_contract::HostFunctionSpec>>,
        cancel: impl FnOnce() -> Result<()> + Send + 'static,
        close: impl FnOnce() -> Result<()> + Send + 'static,
    ) -> Result<Self> {
        let clock = clock.into();
        let duration = u64::try_from(duration.as_nanos())
            .ok()
            .filter(|n| *n <= i64::MAX as u64 / 4)
            .ok_or_else(|| {
                Error::try_message(
                    ErrorKind::Host,
                    "Pending duration exceeds monotonic clock range",
                )
            })?;
        let started = clock.now();
        let cancel: Hook = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(cancel)
            .map_err(|_| Error::allocation_failed("Pending cancel hook allocation failed"))?;
        let close: Hook = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(close)
            .map_err(|_| Error::allocation_failed("Pending close hook allocation failed"))?;
        triomphe::Arc::try_new(Shared {
            declaration,
            state: Mutex::new(State {
                state: PendingState::Pending,
                completion: None,
                retired: false,
                rejected: 0,
                cancel: Some(cancel),
                close: Some(close),
            }),
            clock,
            started,
            duration,
            operation,
            identity,
        })
        .map(Self)
        .map_err(|_| Error::allocation_failed("Pending shared state allocation failed"))
    }
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
    pub fn operation_id(&self) -> u64 {
        self.0.operation
    }
    pub fn execution_identity(&self) -> ExecutionIdentity {
        self.0.identity.snapshot()
    }
    pub fn same_engine(&self, other: &Self) -> bool {
        triomphe::Arc::ptr_eq(&self.0.identity.engine, &other.0.identity.engine)
    }
    pub fn same_fiber(&self, other: &Self) -> bool {
        triomphe::Arc::ptr_eq(&self.0.identity.fiber, &other.0.identity.fiber)
    }
    pub fn same_generation(&self, other: &Self) -> bool {
        triomphe::Arc::ptr_eq(&self.0.identity.generation, &other.0.identity.generation)
    }
    pub fn state(&self) -> PendingState {
        self.lock().state
    }
    pub fn is_retired(&self) -> bool {
        self.lock().retired
    }
    pub fn rejected_completions(&self) -> u64 {
        self.lock().rejected
    }
    pub fn remaining(&self) -> Duration {
        Duration::from_nanos(
            self.0
                .duration
                .saturating_sub(self.0.clock.now().wrapping_sub(self.0.started)),
        )
    }
    fn expire(&self, state: &mut State) {
        if state.state == PendingState::Pending && self.remaining().is_zero() {
            state.state = PendingState::TimedOut;
            state.completion = Some(Err(Error::try_message(
                ErrorKind::HostTimeout,
                "Native operation timed out",
            )));
            self.0.identity.wake.notify();
        }
    }
    pub(crate) fn ready(&self) -> bool {
        let mut state = self.lock();
        self.expire(&mut state);
        state.state != PendingState::Pending
    }
    fn publish(&self, result: Result<Completion>) -> bool {
        let mut state = self.lock();
        self.expire(&mut state);
        if state.retired || state.state != PendingState::Pending {
            state.rejected = state.rejected.saturating_add(1);
            return false;
        }
        state.state = if result.is_ok() {
            PendingState::Succeeded
        } else {
            PendingState::Failed
        };
        state.completion = Some(result);
        self.0.identity.wake.notify();
        true
    }
    /// 拥有所有权的 datum 可从设备驱动/网络回调线程发布，无需进入 VM。
    pub fn succeed(&self, values: Vec<Datum>) -> Result<bool> {
        if !self.accepting() {
            return Ok(false);
        }
        if let Some(spec) = &self.0.declaration {
            let expected = &spec.declaration().results;
            if values.len() != expected.len()
                || !expected
                    .iter()
                    .zip(&values)
                    .all(|(schema, datum)| schema.accepts_datum(datum))
            {
                return Ok(self.fail(Error::try_message(
                    ErrorKind::HostContract,
                    "Host result contract mismatch",
                )));
            }
        }
        Self::check_count(values.len())?;
        Ok(self.publish(Ok(Completion::Data(values))))
    }
    /// 保留对象身份；所属 VM 会在恢复时验证所有句柄。
    pub fn succeed_values(&self, values: Vec<Root>) -> Result<bool> {
        if !self.accepting() {
            return Ok(false);
        }
        if self.wrong_result_count(values.len()) {
            return Ok(self.fail(Error::try_message(
                ErrorKind::HostContract,
                "Host result count mismatch",
            )));
        }
        Self::check_count(values.len())?;
        Ok(self.publish(Ok(Completion::Values(values))))
    }
    pub(crate) fn wrong_result_count(&self, count: usize) -> bool {
        self.0
            .declaration
            .as_ref()
            .is_some_and(|spec| spec.declaration().results.len() != count)
    }
    fn accepting(&self) -> bool {
        let mut state = self.lock();
        self.expire(&mut state);
        if state.retired || state.state != PendingState::Pending {
            state.rejected = state.rejected.saturating_add(1);
            return false;
        }
        true
    }
    fn check_count(count: usize) -> Result<()> {
        if count > 4096 {
            Err(Error::try_message(
                ErrorKind::Range,
                "Pending result count exceeds 4096",
            ))
        } else {
            Ok(())
        }
    }
    pub fn fail(&self, failure: Error) -> bool {
        self.publish(Err(failure))
    }
    /// 宿主撤销已取得发布权。VM 所在的线程稍后执行取消与关闭钩子。
    pub(crate) fn abort_host(&self, failure: Error) -> bool {
        let mut state = self.lock();
        if state.retired || state.state != PendingState::Pending {
            return false;
        }
        state.state = PendingState::Cancelled;
        state.completion = Some(Err(failure));
        drop(state);
        self.0.identity.wake.notify();
        true
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        triomphe::Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn wait(&self, cancellation: &crate::Cancellation) {
        let wake = &self.0.identity.wake;
        let interrupt = match crate::ThreadInterrupt::try_current() {
            Ok(interrupt) => interrupt,
            Err(failure) => {
                self.abort_host(failure);
                return;
            }
        };
        if let Err(failure) = cancellation
            .subscribe(wake)
            .and_then(|()| interrupt.subscribe(wake))
        {
            // 由下一次 resume_host/dispatch_slice 退役，确保取消/关闭 hook 各一次。
            // 已经完成的宿主操作保留其发布权，不被迟到的订阅失败覆盖。
            self.abort_host(failure);
            return;
        }
        let observed = wake.generation();
        let mut state = self.lock();
        self.expire(&mut state);
        let pending = state.state == PendingState::Pending;
        drop(state);
        if pending && !cancellation.is_cancelled() && !interrupt.is_interrupted() {
            let mut duration = self.remaining();
            if cancellation.needs_poll() {
                duration = duration.min(Duration::from_millis(10));
            }
            wake.wait(observed, Some(duration));
        }
    }
    pub(crate) fn retire(
        &self,
        reason: Option<PendingState>,
    ) -> (Option<Result<Completion>>, [Option<Error>; 2]) {
        let (result, cancel, close) = {
            let mut state = self.lock();
            if state.retired {
                return (None, [None, None]);
            }
            self.expire(&mut state);
            if state.state == PendingState::Pending {
                state.state = reason.unwrap_or(PendingState::Abandoned);
            }
            state.retired = true;
            let cancelled = matches!(
                state.state,
                PendingState::Cancelled | PendingState::TimedOut | PendingState::Abandoned
            );
            let cancel = if cancelled {
                state.cancel.take()
            } else {
                state.cancel = None;
                None
            };
            (state.completion.take(), cancel, state.close.take())
        };
        self.0.identity.wake.notify();
        let failures = [cancel, close].map(|hook| {
            let hook = hook?;
            (|| {
                let _boundary = crate::native::Boundary::enter()?;
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(hook))
                    .unwrap_or_else(|payload| Err(fatal_panic(payload)))
            })()
            .err()
        });
        (result, failures)
    }
}

impl crate::Vm {
    /// 每次启动新执行后重新取得，先前取得的快照始终指向原代次。
    pub fn execution_identity(&self) -> ExecutionIdentity {
        self.operation_identity.snapshot()
    }
    pub fn set_clock(&mut self, clock: Arc<dyn Clock>) -> Result<()> {
        if self.is_running() {
            return Err(Error::try_message(
                ErrorKind::State,
                "Cannot change a running VM clock",
            ));
        }
        self.clock = clock.into();
        Ok(())
    }
    pub fn pending_operation(&self) -> Option<PendingToken> {
        self.host_wait.clone()
    }
    pub fn cleanup_failures(&self) -> &[Error] {
        &self.cleanup_failures
    }
    pub(crate) fn wait_for_host(&self) {
        if let Some(token) = &self.host_wait {
            token.wait(&self.cancellation);
        }
    }
    pub(crate) fn retire_operation(
        &mut self,
        token: &PendingToken,
        reason: Option<PendingState>,
    ) -> (Option<Result<Completion>>, Option<Error>) {
        let (completion, [cancel, close]) = token.retire(reason);
        let io = self
            .cancelled_io_session(token)
            .and_then(|session| session.close().err());
        let mut failures = [cancel, close, io];
        if failures.iter().all(Option::is_none) {
            return (completion, None);
        }
        for failure in failures.iter().flatten() {
            self.cleanup_failure_count = (self.cleanup_failure_count + 1).min(64);
            if self.cleanup_failures.len() < 64 && self.cleanup_failures.try_reserve(1).is_ok() {
                self.cleanup_failures.push(failure.diagnostic_copy());
            }
        }
        let mut error = failures
            .iter_mut()
            .find(|slot| {
                slot.as_ref()
                    .is_some_and(|error| error.kind == ErrorKind::Fatal)
            })
            .and_then(Option::take)
            .unwrap_or_else(|| {
                Error::try_message(ErrorKind::Host, "Pending operation resource cleanup failed")
            });
        for secondary in failures.into_iter().flatten() {
            error.suppress(secondary);
        }
        (completion, Some(error))
    }
    pub(crate) fn abandon_operation(
        &mut self,
        token: PendingToken,
        reason: PendingState,
        mut error: Error,
    ) -> Error {
        let (_, cleanup) = self.retire_operation(&token, Some(reason));
        if let Some(mut cleanup) = cleanup {
            if cleanup.kind == ErrorKind::Fatal {
                cleanup.suppress(error);
                return cleanup;
            }
            error.suppress(cleanup);
        }
        error
    }
    pub(crate) fn resume_host(&mut self) -> Result<Vec<crate::heap::Value>> {
        let token = self
            .host_wait
            .take()
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Missing host operation"))?;
        let (completion, cleanup) = self.retire_operation(&token, None);
        if let Some(cleanup) = cleanup {
            return Err(cleanup);
        }
        let values: Vec<crate::heap::Value> = match completion
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Host operation was not ready"))??
        {
            Completion::Data(values) => {
                crate::native::reserve_results(self, values.len())?;
                let mut imported = Vec::new();
                imported
                    .try_reserve_exact(values.len())
                    .map_err(|_| Error::allocation_failed("Pending result allocation failed"))?;
                for value in &values {
                    imported.push(self.import(value, true, 0)?);
                }
                imported
            }
            Completion::Values(values) => {
                crate::native::reserve_results(self, values.len())?;
                self.roots.get_many(&values).map_err(|error| {
                    if error.kind == ErrorKind::State {
                        Error::try_message(ErrorKind::Host, "Foreign pending result")
                    } else {
                        error
                    }
                })?
            }
        };
        if let Some(spec) = &token.0.declaration {
            for (schema, value) in spec.declaration().results.iter().zip(&values) {
                if !schema.accepts_value(self, value)? {
                    return Err(Error::try_message(
                        ErrorKind::HostContract,
                        "Host result contract mismatch",
                    ));
                }
            }
        }
        Ok(values)
    }
    /// 主动释放当前执行拥有的资源；可以再次 start。Drop 也执行相同清理。
    pub fn abort(&mut self) -> Result<()> {
        if !self.is_running() {
            return Ok(());
        }
        self.cancel();
        match self.run_slice(1) {
            Err(error) if error.is_clean_cancellation() => Ok(()),
            Err(error) => Err(error),
            _ => Err(Error::try_message(
                ErrorKind::State,
                "Cancelled execution did not terminate",
            )),
        }
    }
}

impl Drop for crate::Vm {
    fn drop(&mut self) {
        if let Some(token) = self.host_wait.take() {
            let retired = token.retire(Some(PendingState::Cancelled));
            if self.cancelled_io_session(&token).is_some() {
                drop(self.owned_channels.take());
            }
            drop(retired);
        }
        let _ = self.close_files();
        self.owned_requested = None;
        self.owned_operation = None;
        drop(self.owned_channels.take());
        let _ = self.close_expansions();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicU64, Ordering};
    #[derive(Default)]
    struct ManualClock(AtomicU64);
    impl Clock for ManualClock {
        fn now(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }
    fn token(clock: Arc<ManualClock>) -> PendingToken {
        PendingToken::new(
            Duration::from_nanos(100),
            clock,
            1,
            Identity::new().unwrap(),
            None,
            || Ok(()),
            || Ok(()),
        )
        .unwrap()
    }
    #[test]
    fn late_signal_handle_interrupts_pending_wait() {
        let pending = PendingToken::new(
            Duration::from_secs(30),
            Arc::new(ManualClock::default()),
            1,
            Identity::new().unwrap(),
            None,
            || Ok(()),
            || Ok(()),
        )
        .unwrap();
        let token = crate::Cancellation::try_new().unwrap();
        let (done, observed) = std::sync::mpsc::sync_channel(1);
        let waiting = pending.clone();
        let cancellation = token.clone();
        let worker = std::thread::spawn(move || {
            while waiting.state() == PendingState::Pending && !cancellation.is_cancelled() {
                waiting.wait(&cancellation);
            }
            done.send(cancellation.is_cancelled()).unwrap();
        });
        std::thread::sleep(Duration::from_millis(20));
        let signal = token.signal_handle();
        std::thread::sleep(Duration::from_millis(20));
        signal.request();
        let result = observed.recv_timeout(Duration::from_secs(2));
        // Unblock the worker even if the notification/periodic check regresses.
        pending.succeed(Vec::new()).unwrap();
        worker.join().unwrap();
        assert!(result.unwrap());
    }

    #[test]
    fn late_completions_are_rejected_before_result_shape_validation() {
        let clock = Arc::new(ManualClock::default());
        for terminal in [
            PendingState::Succeeded,
            PendingState::Failed,
            PendingState::TimedOut,
            PendingState::Cancelled,
            PendingState::Abandoned,
        ] {
            clock.0.store(0, Ordering::SeqCst);
            let token = token(clock.clone());
            match terminal {
                PendingState::Succeeded => assert!(token.succeed(Vec::new()).unwrap()),
                PendingState::Failed => assert!(token.fail(Error::new(ErrorKind::Host, "failure"))),
                PendingState::TimedOut => clock.0.store(100, Ordering::SeqCst),
                _ => {
                    token.retire(Some(terminal));
                }
            }
            assert!(
                !token
                    .succeed(alloc::vec![Datum::Boolean(true); 4097])
                    .unwrap()
            );
            let mut vm = crate::Vm::default();
            let root = vm.import_value(&Datum::Boolean(true), false).unwrap();
            assert!(!token.succeed_values(alloc::vec![root; 4097]).unwrap());
            assert_eq!(token.rejected_completions(), 2, "{terminal:?}");
            assert_eq!(token.state(), terminal);
        }
    }
    #[test]
    fn invalid_active_completion_does_not_terminate_the_operation() {
        let clock = Arc::new(ManualClock::default());
        let token = token(clock);
        assert_eq!(
            token
                .succeed(alloc::vec![Datum::Boolean(true); 4097])
                .unwrap_err()
                .kind,
            ErrorKind::Range
        );
        assert_eq!(token.state(), PendingState::Pending);
        assert_eq!(token.rejected_completions(), 0);
        assert!(token.succeed(Vec::new()).unwrap());
        assert_eq!(token.state(), PendingState::Succeeded);
    }
}
