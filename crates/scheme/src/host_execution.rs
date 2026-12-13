//! 执行级宿主管理。撤销可以来自控制线程，回收固定在终态 Fiber 的所有者线程。
use crate::{
    AwaitError, Enrollment, Evaluation, Execution, ExecutionScope, Fiber, Result, SchemeExecutor,
};
use crate::{Error, ErrorKind};
use fallible_collections::FallibleBox;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread::{ThreadId, current};
use std::time::Duration;
use triomphe::Arc as FallibleArc;

type Revoke = Box<dyn FnOnce() -> Result<()> + Send>;

#[derive(Debug)]
struct EnrollmentCancelled(&'static str);

impl std::fmt::Display for EnrollmentCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for EnrollmentCancelled {}

pub(crate) fn enrollment_cancelled(message: &'static str) -> Error {
    let mut error = Error::try_message(ErrorKind::Cancelled, message);
    error.set_owned_cause(EnrollmentCancelled(message));
    error
}

pub struct ManagedScope {
    revoke: Revoke,
    retire: ExecutionScope,
}

impl ManagedScope {
    /// 创建托管作用域，并把两个宿主回调的装箱分配错误返回给调用方。
    pub fn try_new(
        revoke: impl FnOnce() -> Result<()> + Send + 'static,
        retire: impl FnOnce(&Fiber) -> Result<()> + Send + 'static,
    ) -> Result<Self> {
        let revoke: Revoke = <Box<_> as FallibleBox<_>>::try_new(revoke)
            .map_err(|_| Error::allocation_failed("Managed scope revoke allocation failed"))?;
        let retire: ExecutionScope = <Box<_> as FallibleBox<_>>::try_new(retire)
            .map_err(|_| Error::allocation_failed("Managed scope retire allocation failed"))?;
        Ok(Self { revoke, retire })
    }

    /// 兼容旧版的不可失败构造器；新宿主代码应优先使用 [`Self::try_new`]。
    pub fn new(
        revoke: impl FnOnce() -> Result<()> + Send + 'static,
        retire: impl FnOnce(&Fiber) -> Result<()> + Send + 'static,
    ) -> Self {
        Self::try_new(revoke, retire).expect("managed scope callback allocation failed")
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[derive(Default)]
struct Gate {
    owner: Mutex<Option<ThreadId>>,
    released: Condvar,
    cancelled: AtomicBool,
    revoke: Mutex<Option<Revoke>>,
    // Published under the gate; only the execution owner invokes this callback.
    retire: Mutex<Option<ExecutionScope>>,
}

struct Permit<'a>(&'a Gate);

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        *lock(&self.0.owner) = None;
        self.0.released.notify_all();
    }
}

impl Gate {
    fn enter(&self) -> Result<Permit<'_>> {
        let caller = current().id();
        let mut owner = lock(&self.owner);
        while let Some(active) = *owner {
            if active == caller {
                return Err(Error::try_message(
                    ErrorKind::State,
                    "Host scope cannot cancel its own execution",
                ));
            }
            owner = self
                .released
                .wait(owner)
                .unwrap_or_else(|error| error.into_inner());
        }
        *owner = Some(caller);
        Ok(Permit(self))
    }
}

#[derive(Clone)]
pub struct HostExecution {
    execution: Execution,
    gate: FallibleArc<Gate>,
}

impl HostExecution {
    /// 编译成功后调用 open。它负责撤回本次尚未返回给执行器的部分资源。
    /// 成功的计划必须交付实际作用域。
    ///
    /// ```compile_fail
    /// use parrot_scheme_rust::{SchemeExecutor, host_execution::HostExecution};
    /// fn missing_scope(executor: &SchemeExecutor) {
    ///     HostExecution::submit_managed(executor, "42", 1000, vec!["empty.ss".into()],
    ///         |_, _| Ok(None)).unwrap();
    /// }
    /// ```
    pub fn submit_managed<F>(
        executor: &SchemeExecutor,
        source: &str,
        budget: u64,
        arguments: Vec<String>,
        open: F,
    ) -> Result<Self>
    where
        F: FnOnce(&Fiber, &dyn Fn() -> bool) -> Result<ManagedScope> + Send + 'static,
    {
        let gate = FallibleArc::try_new(Gate::default())
            .map_err(|_| Error::allocation_failed("Managed host gate allocation failed"))?;
        let enrollment = gate.clone();
        let enrollment_callback: Enrollment =
            <Box<_> as fallible_collections::FallibleBox<_>>::try_new(move |fiber: &Fiber| {
                let _opening = enrollment.enter()?;
                let token = fiber.cancellation();
                if enrollment.cancelled.load(Ordering::Acquire) || token.is_cancelled() {
                    return Err(enrollment_cancelled(
                        "Host execution cancelled before enrollment",
                    ));
                }
                // Reserve the final wrapper before opening resources. After open
                // succeeds, publishing its callbacks only writes existing slots.
                let retirement = enrollment.clone();
                let retirement_scope: ExecutionScope =
                    <Box<_> as FallibleBox<_>>::try_new(move |fiber: &Fiber| {
                        let _closing = retirement.enter()?;
                        lock(&retirement.revoke).take();
                        let retire = lock(&retirement.retire)
                            .take()
                            .expect("successful enrollment publishes retirement");
                        retire(fiber)
                    })
                    .map_err(|_| {
                        Error::allocation_failed("Host retirement callback allocation failed")
                    })?;
                let scope = open(fiber, &|| token.is_cancelled())?;
                *lock(&enrollment.revoke) = Some(scope.revoke);
                *lock(&enrollment.retire) = Some(scope.retire);
                Ok(retirement_scope)
            })
            .map_err(|_| Error::allocation_failed("Host enrollment callback allocation failed"))?;
        let execution =
            executor.submit_with(source, budget, arguments, Some(enrollment_callback))?;
        Ok(Self { execution, gate })
    }

    pub fn is_finished(&self) -> bool {
        self.execution.is_finished()
    }
    pub fn request_pause(&self) -> Result<triomphe::Arc<crate::ExecutionPause>> {
        self.execution.request_pause()
    }

    pub fn is_cancellation_requested(&self) -> bool {
        self.gate.cancelled.load(Ordering::Acquire) || self.execution.is_cancellation_requested()
    }

    pub fn wait(&self, timeout: Duration) -> core::result::Result<Evaluation, AwaitError> {
        match self.execution.wait(timeout) {
            // 注册阶段的取消直接传给等待者。回滚失败时保留完整的错误链。
            Err(AwaitError::Failure(error))
                if error.is_clean_cancellation()
                    && error
                        .cause
                        .as_ref()
                        .is_some_and(|e| e.is::<EnrollmentCancelled>()) =>
            {
                Err(AwaitError::Cancelled)
            }
            other => other,
        }
    }

    pub fn cancel(&self) -> Result<bool> {
        let _permit = self.gate.enter()?;
        if self.execution.is_finished() || self.gate.cancelled.swap(true, Ordering::AcqRel) {
            return Ok(false);
        }
        let revoke = lock(&self.gate.revoke).take();
        let result = if let Some(revoke) = revoke {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(revoke))
                .unwrap_or_else(|panic| Err(crate::pending::fatal_panic(panic)))
        } else {
            Ok(())
        };
        self.execution.cancel();
        result.map(|()| true)
    }

    pub fn close(&self) -> Result<()> {
        self.cancel().map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EngineConfig;

    #[test]
    fn only_plain_enrollment_cancellation_maps_to_cancelled() {
        let executor = SchemeExecutor::new(EngineConfig::default(), 4, 1, 128).unwrap();
        let wait = Duration::from_secs(5);
        let submit = |error: Error| {
            HostExecution::submit_managed(
                &executor,
                "42",
                1000,
                vec!["cancel.ss".into()],
                move |_, _| Err(error),
            )
            .unwrap()
            .wait(wait)
        };
        let message = "Host enrollment cancelled";
        assert!(matches!(
            submit(enrollment_cancelled(message)),
            Err(AwaitError::Cancelled)
        ));
        let from_host = Error::new(ErrorKind::Cancelled, message);
        assert!(
            matches!(submit(from_host.clone()), Err(AwaitError::Failure(error)) if error == from_host)
        );
        let mut rollback = enrollment_cancelled(message);
        rollback
            .suppressed
            .push(Error::new(ErrorKind::Io, "close failed"));
        assert!(
            matches!(submit(rollback.clone()), Err(AwaitError::Failure(error)) if error == rollback)
        );
        executor.close();
        assert!(executor.await_termination(wait).unwrap());
    }
}
