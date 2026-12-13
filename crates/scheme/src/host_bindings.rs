//! 一次宿主执行的绑定计划。控制线程可撤销权限，所有者线程逆序回收资源。
use crate::error::merge_cleanup;
use crate::host_execution::ManagedScope;
use crate::host_registry::Binding;
use crate::{Error, ErrorKind, Fiber, FiberState, Result};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{ThreadId, current};
use triomphe::Arc as FallibleArc;

pub trait BindingFactory: Send + Sync {
    fn open(&self, fiber: &Fiber) -> Result<Arc<Binding>>;
    fn retire(&self, _binding: &Binding) -> Result<()> {
        Ok(())
    }
}

pub struct HostBindings {
    factories: Vec<Arc<dyn BindingFactory>>,
}

struct Entry {
    factory: Arc<dyn BindingFactory>,
    binding: Arc<Binding>,
}

fn protected<T>(operation: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation))
        .unwrap_or_else(|panic| Err(crate::pending::fatal_panic(panic)))
}

fn revoke_all(entries: &[Entry]) -> Result<()> {
    let mut result = Ok(());
    for entry in entries.iter().rev() {
        result = merge_cleanup(
            result,
            protected(|| {
                entry.binding.close();
                Ok(())
            }),
        );
    }
    result
}

fn retire_all(entries: &[Entry], mut result: Result<()>) -> Result<()> {
    for entry in entries.iter().rev() {
        result = merge_cleanup(result, protected(|| entry.factory.retire(&entry.binding)));
    }
    result
}

impl HostBindings {
    pub fn new(factories: Vec<Arc<dyn BindingFactory>>) -> Result<Self> {
        if !(1..=64).contains(&factories.len()) {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Host enrollment requires 1..64 binding factories",
            ));
        }
        Ok(Self { factories })
    }

    pub fn open(&self, fiber: &Fiber, cancelled: impl Fn() -> bool) -> Result<BindingScope> {
        if fiber.state() != FiberState::Ready {
            return Err(Error::try_message(
                ErrorKind::State,
                "Host enrollment requires a ready Fiber",
            ));
        }
        let execution = fiber.execution_identity()?;
        // Allocate the publication owner before opening any factory.  This makes
        // the final ownership transfer fallible without losing already-opened
        // bindings when the allocator rejects it.
        let mut entries = FallibleArc::try_new(Vec::<Entry>::new())
            .map_err(|_| Error::allocation_failed("Host binding scope allocation failed"))?;
        FallibleArc::get_mut(&mut entries)
            .expect("fresh host binding scope")
            .try_reserve_exact(self.factories.len())
            .map_err(|_| Error::allocation_failed("Cannot reserve host bindings"))?;
        let check = || {
            if cancelled() {
                Err(crate::host_execution::enrollment_cancelled(
                    "Host enrollment cancelled",
                ))
            } else {
                Ok(())
            }
        };
        let enrollment = protected(|| {
            let accepted = FallibleArc::get_mut(&mut entries).expect("fresh host binding scope");
            for factory in &self.factories {
                check()?;
                let binding = factory.open(fiber)?;
                if binding.execution_identity() != &execution {
                    return Err(Error::try_message(
                        ErrorKind::Range,
                        "Foreign Fiber binding",
                    ));
                }
                if accepted
                    .iter()
                    .any(|entry| Arc::ptr_eq(&entry.binding, &binding))
                {
                    return Err(Error::try_message(
                        ErrorKind::Range,
                        "Duplicate Fiber binding",
                    ));
                }
                accepted.push(Entry {
                    factory: factory.clone(),
                    binding,
                });
            }
            check()
        });
        if let Err(failure) = enrollment {
            let accepted = match FallibleArc::try_unwrap(entries) {
                Ok(accepted) => accepted,
                Err(_) => unreachable!("private host binding scope is uniquely owned"),
            };
            return merge_cleanup(Err(failure), retire_all(&accepted, revoke_all(&accepted)));
        }
        Ok(BindingScope {
            owner: current().id(),
            state: Mutex::new(ScopeState {
                entries: Some(entries),
                revoking: None,
                revoked: false,
            }),
            changed: Condvar::new(),
        })
    }
}

struct ScopeState {
    entries: Option<FallibleArc<Vec<Entry>>>,
    revoking: Option<ThreadId>,
    revoked: bool,
}

pub struct BindingScope {
    owner: ThreadId,
    state: Mutex<ScopeState>,
    changed: Condvar,
}

impl BindingScope {
    fn state(&self) -> MutexGuard<'_, ScopeState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn revoke(&self) -> Result<()> {
        let caller = current().id();
        let mut state = self.state();
        while state.revoking.is_some() && state.revoking != Some(caller) {
            state = self.changed.wait(state).unwrap_or_else(|p| p.into_inner());
        }
        if state.revoked {
            return Ok(());
        }
        state.revoked = true;
        state.revoking = Some(caller);
        let entries = state.entries.clone();
        drop(state);
        let result = entries
            .as_ref()
            .map_or(Ok(()), |entries| revoke_all(entries));
        self.state().revoking = None;
        self.changed.notify_all();
        result
    }

    pub fn close(&self) -> Result<()> {
        if current().id() != self.owner {
            return Err(Error::try_message(
                ErrorKind::State,
                "Host resources must retire on their owner",
            ));
        }
        let result = self.revoke();
        let entries = self.state().entries.take();
        match entries {
            Some(entries) => retire_all(&entries, result),
            None => result,
        }
    }

    /// 将已打开的绑定作用域转换为托管作用域。
    ///
    /// 该兼容入口在内存拒绝时无法返回 `Resource`，新代码应使用
    /// [`Self::try_into_managed`]。保留它是为了兼容 0.2.x 宿主调用方。
    #[deprecated(note = "use try_into_managed to preserve Resource errors")]
    pub fn into_managed(self) -> ManagedScope {
        self.try_into_managed()
            .expect("managed binding publication failed")
    }

    /// 将已打开的绑定作用域转换为托管作用域，并返回发布阶段的资源错误。
    pub fn try_into_managed(self) -> Result<ManagedScope> {
        // Reserve an empty owner before moving self. A refused allocation must
        // not discard the opened scope without running factory retirement.
        let mut owner = match FallibleArc::try_new(None::<Self>) {
            Ok(owner) => owner,
            Err(_) => {
                return merge_cleanup(
                    Err(Error::allocation_failed(
                        "Managed host binding owner allocation failed",
                    )),
                    self.close(),
                );
            }
        };
        *FallibleArc::get_mut(&mut owner).expect("new binding owner is unique") = Some(self);
        let control = owner.clone();
        let retirement = owner.clone();
        match ManagedScope::try_new(
            move || {
                control
                    .as_ref()
                    .as_ref()
                    .expect("initialized binding owner")
                    .revoke()
            },
            move |_| {
                retirement
                    .as_ref()
                    .as_ref()
                    .expect("initialized binding owner")
                    .close()
            },
        ) {
            Ok(scope) => Ok(scope),
            Err(error) => merge_cleanup(
                Err(error),
                owner
                    .as_ref()
                    .as_ref()
                    .expect("initialized binding owner")
                    .close(),
            ),
        }
    }
}
