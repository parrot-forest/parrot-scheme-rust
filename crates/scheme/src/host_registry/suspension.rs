use super::*;
use crate::{Cancellation, Datum, HostOutcome, PendingToken};

pub(super) struct Slot {
    key: triomphe::Arc<()>,
    binding: ClosedFlag,
    token: Option<PendingToken>,
}

impl HostAuthority {
    pub(super) fn terminate(&self, expired: bool, binding: Option<&AtomicBool>) {
        let slots = {
            let mut budget = locked(&self.budget);
            if budget.revoked || binding.is_some_and(|b| b.load(Ordering::Acquire)) {
                return;
            }
            budget.revoked = true;
            budget.expired = expired;
            core::mem::take(&mut budget.pending)
        };
        for slot in slots {
            if let Some(token) = slot.token {
                token.abort_host(if expired {
                    expired_error()
                } else {
                    permission()
                });
            }
        }
    }
    fn remove_slot(&self, key: &triomphe::Arc<()>) -> Option<Slot> {
        let mut budget = locked(&self.budget);
        let index = budget
            .pending
            .iter()
            .position(|s| triomphe::Arc::ptr_eq(&s.key, key))?;
        Some(budget.pending.swap_remove(index))
    }

    pub(super) fn abort_pending(&self, binding: Option<&ClosedFlag>) {
        loop {
            let slot = {
                let mut budget = locked(&self.budget);
                let index = budget
                    .pending
                    .iter()
                    .position(|s| binding.is_none_or(|b| triomphe::Arc::ptr_eq(b, &s.binding)));
                index.map(|i| budget.pending.swap_remove(i))
            };
            let Some(slot) = slot else { break };
            if let Some(token) = slot.token {
                token.abort_host(permission());
            }
        }
    }
}

fn permission() -> Error {
    Error::try_message(ErrorKind::HostPermission, "Host authority revoked")
}
fn expired_error() -> Error {
    Error::try_message(ErrorKind::HostTimeout, "Host authority expired")
}

impl Grant {
    pub(super) fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.authority.abort_pending(Some(&self.closed));
    }
    pub(super) fn remaining(&self) -> Duration {
        let a = &self.authority;
        Duration::from_nanos(
            a.lifetime_ns
                .saturating_sub(a.clock.now().wrapping_sub(a.started)),
        )
    }
    pub(super) fn admission_window(&self) -> Result<Duration> {
        if self.closed.load(Ordering::Acquire) || self.authority.is_revoked() {
            return Err(permission());
        }
        let live = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.authority.admission_guard)()
        }))
        .unwrap_or(false);
        if !live {
            return Err(Error::try_message(
                ErrorKind::HostPermission,
                "Trusted session admission is sealed",
            ));
        }
        Ok(self.remaining())
    }
    pub(super) fn check(
        &self,
        budget: &Budget,
        window: Result<Duration>,
        cancellation: &Cancellation,
    ) -> Result<Duration> {
        if budget.expired {
            return Err(expired_error());
        }
        if self.closed.load(Ordering::Acquire) || budget.revoked {
            return Err(permission());
        }
        let time = window?;
        if time.is_zero() {
            return Err(Error::try_message(
                ErrorKind::HostTimeout,
                "Host authority expired",
            ));
        }
        cancellation.check()?;
        Ok(time)
    }
}

/// 注册表回调可以返回多个即时值，或交还本次调用创建的挂起操作。
pub enum RegisteredOutcome {
    Done(Vec<Root>),
    Pending(HostSuspension),
}

pub struct RegisteredCall<'a, 'vm> {
    pub invocation: &'a Invocation,
    context: &'a mut NativeContext<'vm>,
    maximum_wait: Duration,
}

impl RegisteredCall<'_, '_> {
    pub fn import(&mut self, datum: &Datum) -> Result<Root> {
        self.context.import(datum)
    }
    pub fn export(&self, value: &Root) -> Result<Datum> {
        self.context.export(value)
    }
    pub fn is_cancelled(&self) -> bool {
        self.context.cancellation().is_cancelled()
    }

    pub fn pending(
        &mut self,
        timeout: Duration,
        cancel: impl FnOnce() -> Result<()> + Send + 'static,
        close: impl FnOnce() -> Result<()> + Send + 'static,
    ) -> Result<HostSuspension> {
        if timeout.is_zero() || timeout > self.maximum_wait {
            return Err(Error::try_message(
                ErrorKind::HostContract,
                "Host wait exceeds the function contract",
            ));
        }
        let grant = &self.invocation.grant;
        let authority = &grant.authority;
        let window = grant.admission_window();
        let cancellation = self.context.cancellation();
        let key = triomphe::Arc::try_new(())
            .map_err(|_| Error::allocation_failed("Host suspension identity allocation failed"))?;
        let remaining = {
            let mut budget = locked(&authority.budget);
            let remaining = grant.check(&budget, window, &cancellation)?;
            if budget.pending.len() >= 128 {
                return Err(Error::try_message(
                    ErrorKind::HostBudget,
                    "Host pending capacity exhausted",
                ));
            }
            budget
                .pending
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Cannot reserve host suspension"))?;
            budget.pending.push(Slot {
                key: key.clone(),
                binding: grant.closed.clone(),
                token: None,
            });
            remaining
        };
        // VM 时钟与清理钩子属于宿主。创建 token 和执行钩子时均释放授权锁。
        let reservation = Reservation {
            authority: SharedHandle::downgrade(authority),
            key: key.clone(),
        };
        let token = self
            .context
            .pending(timeout.min(remaining), cancel, move || {
                drop(reservation);
                close()
            })?;
        let mut budget = locked(&authority.budget);
        let missing = if budget.expired {
            expired_error
        } else {
            permission
        };
        let slot = budget
            .pending
            .iter_mut()
            .find(|s| triomphe::Arc::ptr_eq(&s.key, &key))
            .ok_or_else(missing)?;
        slot.token = Some(token.clone());
        Ok(HostSuspension {
            grant: grant.clone(),
            cancellation,
            key,
            token,
        })
    }
}

struct Reservation {
    authority: WeakHandle<HostAuthority>,
    key: triomphe::Arc<()>,
}
impl Drop for Reservation {
    fn drop(&mut self) {
        if let Some(authority) = self.authority.upgrade() {
            authority.remove_slot(&self.key);
        }
    }
}

#[derive(Clone)]
pub struct HostSuspension {
    grant: Grant,
    cancellation: Cancellation,
    key: triomphe::Arc<()>,
    token: PendingToken,
}
impl HostSuspension {
    pub fn is_retired(&self) -> bool {
        self.token.is_retired()
    }
    fn publish(&self, complete: impl FnOnce(&PendingToken) -> Result<bool>) -> Result<bool> {
        if self.grant.closed.load(Ordering::Acquire) || self.grant.authority.is_revoked() {
            return Ok(false);
        }
        let remaining = self.grant.admission_window();
        let check = {
            let mut budget = locked(&self.grant.authority.budget);
            // 撤销方已经取得所有尚未认领的结果。由它唤醒 VM 并安排所有者清理。
            if budget.revoked || self.grant.closed.load(Ordering::Acquire) {
                return Ok(false);
            }
            let Some(index) = budget
                .pending
                .iter()
                .position(|s| triomphe::Arc::ptr_eq(&s.key, &self.key))
            else {
                return Ok(false);
            };
            budget.pending.swap_remove(index);
            self.grant.check(&budget, remaining, &self.cancellation)
        };
        match check {
            Ok(_) => complete(&self.token),
            Err(error) => Ok(self.token.abort_host(error)),
        }
    }
    pub fn succeed(&self, values: Vec<Datum>) -> Result<bool> {
        self.publish(|t| t.succeed(values))
    }
    /// 接收可空宿主接口的结果。空容器或空元素会结束该次等待并向 Scheme 报告签名错误。
    pub fn succeed_nullable(&self, values: Option<Vec<Option<Datum>>>) -> Result<bool> {
        self.publish(|token| {
            let invalid = || {
                token.fail(Error::try_message(
                    ErrorKind::HostContract,
                    "Invalid nullable host result",
                ))
            };
            let Some(values) = values else {
                return Ok(invalid());
            };
            if token.wrong_result_count(values.len()) || values.iter().any(Option::is_none) {
                return Ok(invalid());
            }
            let mut owned = Vec::new();
            if owned.try_reserve_exact(values.len()).is_err() {
                return Ok(token.fail(Error::try_message(
                    ErrorKind::Resource,
                    "Cannot reserve nullable host result",
                )));
            }
            owned.extend(values.into_iter().flatten());
            token.succeed(owned)
        })
    }
    pub fn succeed_values(&self, values: Vec<Root>) -> Result<bool> {
        self.publish(|t| t.succeed_values(values))
    }
    pub fn fail(&self, error: Error) -> Result<bool> {
        self.publish(|t| Ok(t.fail(error)))
    }
}

impl HostRegistry {
    pub fn asynchronous<F>(&self, spec: HostFunctionSpec, body: F) -> Result<NativeFunction>
    where
        F: Fn(&mut RegisteredCall<'_, '_>, &[Root]) -> Result<RegisteredOutcome>
            + Send
            + Sync
            + 'static,
    {
        let spec = triomphe::Arc::try_new(spec).map_err(|_| {
            Error::allocation_failed("Host function specification allocation failed")
        })?;
        let checked = spec.clone();
        let registry = self.0.clone();
        let mut function = NativeFunction::asynchronous(
            spec.declaration().minimum_arguments,
            spec.declaration().arguments.len(),
            move |context, args| {
                let declaration = checked.declaration();
                let invocation = registry.admit(declaration, context)?;
                let mut call = RegisteredCall {
                    invocation: &invocation,
                    context,
                    maximum_wait: declaration.maximum_wait,
                };
                Ok(match body(&mut call, args)? {
                    RegisteredOutcome::Done(values) => HostOutcome::Done(values),
                    RegisteredOutcome::Pending(suspension) => {
                        HostOutcome::Pending(suspension.token)
                    }
                })
            },
        )?;
        function.registry = Some(self.0.clone());
        function.declaration = Some(spec);
        Ok(function)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_contract::{Effect, ThreadPolicy};
    use crate::{EngineConfig, NativeLibrary};
    use std::sync::mpsc;

    // 人为停在 revoke/close 标记终态后、开始通知 token 之前。
    #[test]
    fn marked_revocation_owns_the_slot_before_notification() {
        for shared in [true, false] {
            let registry = HostRegistry::new(|| false);
            let (tx, rx) = mpsc::channel();
            let wait = Duration::from_secs(10);
            let spec = HostFunctionSpec::new(Declaration {
                capability: "test.call".into(),
                effect: Effect::Pure,
                thread: ThreadPolicy::OwnerNonMain,
                minimum_arguments: 0,
                arguments: vec![],
                results: vec![],
                cost_units: 1,
                maximum_wait: wait,
            })
            .unwrap();
            let function = registry
                .asynchronous(spec, move |call, _| {
                    let suspension = call.pending(wait, || Ok(()), || Ok(()))?;
                    tx.send(suspension.clone()).unwrap();
                    Ok(RegisteredOutcome::Pending(suspension))
                })
                .unwrap();
            let library =
                NativeLibrary::new("test revoke", vec![1], [("wait".into(), function)].into())
                    .unwrap();
            let mut engine = Engine::new(EngineConfig {
                native_libraries: vec![library],
                ..EngineConfig::default()
            });
            let id = HostIdentity::new(&engine, "t".into(), "a".into(), 1).unwrap();
            let authority = HostAuthority::new(
                id,
                "trace".into(),
                ["test.call".into()].into(),
                1,
                wait,
                Arc::new(crate::pending::SystemClock::default()),
            )
            .unwrap();
            let fiber = engine
                .start("(import (rnrs) (test revoke)) (wait)")
                .unwrap();
            let _binding = registry.bind(&fiber, authority.clone()).unwrap();
            while fiber.run_slice(64).unwrap() == FiberState::Ready {}
            let suspension = rx.recv_timeout(wait).unwrap();
            if shared {
                locked(&authority.budget).revoked = true;
            } else {
                suspension.grant.closed.store(true, Ordering::Release);
            }
            assert!(!suspension.succeed(vec![]).unwrap());
            assert!(
                !suspension
                    .fail(Error::new(ErrorKind::Host, "late"))
                    .unwrap()
            );
            assert_eq!(locked(&authority.budget).pending.len(), 1);
            authority.abort_pending(if shared {
                None
            } else {
                Some(&suspension.grant.closed)
            });
            assert_eq!(
                fiber.run_slice(64).unwrap_err().kind,
                ErrorKind::HostPermission
            );
            assert!(suspension.is_retired());
        }
    }
}
