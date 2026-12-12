use super::*;
use std::sync::atomic::AtomicUsize;
use std::thread::{ThreadId, current};

type Selector = dyn Fn(&ExecutionIdentity) -> Result<Option<Arc<Binding>>> + Send + Sync;

pub(super) struct Route {
    key: triomphe::Arc<()>,
    owner: ThreadId,
    selector: Box<Selector>,
    admission: triomphe::Arc<AtomicBool>,
    issued: AtomicUsize,
}
pub(super) fn denied() -> Error {
    Error::try_message(ErrorKind::HostPermission, "No matching command binding")
}
impl Route {
    pub(super) fn select(&self, registry: &Registry, exec: &ExecutionIdentity) -> Result<Grant> {
        if self.owner != current().id() {
            return Err(denied());
        }
        let selected =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.selector)(exec)))
                .map_err(crate::pending::fatal_panic)??
                .ok_or_else(denied)?;
        let key = selected.child.as_ref().ok_or_else(denied)?;
        let state = locked(&registry.state);
        if state.closed
            || !state
                .scopes
                .iter()
                .any(|(id, r)| id == exec && triomphe::Arc::ptr_eq(&self.key, &r.key))
        {
            return Err(denied());
        }
        state
            .children
            .iter()
            .find(|(route, g)| {
                triomphe::Arc::ptr_eq(route, &self.key) && triomphe::Arc::ptr_eq(&g.closed, key)
            })
            .map(|(_, g)| g.clone())
            .ok_or_else(denied)
    }
}

/// 由宿主为单个 Fiber 注册选择器，每次调用独立选择一个仍有效的子绑定。
pub struct ScopedEnrollment {
    registry: triomphe::Arc<Registry>,
    execution: ExecutionIdentity,
    route: triomphe::Arc<Route>,
}
impl HostRegistry {
    pub fn enroll_scoped<F>(&self, fiber: &Fiber, select: F) -> Result<ScopedEnrollment>
    where
        F: Fn(&ExecutionIdentity) -> Result<Option<Arc<Binding>>> + Send + Sync + 'static,
    {
        let execution = fiber.execution_identity()?;
        if fiber.state() != FiberState::Ready {
            return Err(Error::try_message(ErrorKind::State, "Fiber must be ready"));
        }
        let life = Arc::downgrade(fiber.enrollment.get_or_init(|| Arc::new(())));
        let mut state = locked(&self.0.state);
        state.enrolled.retain(|weak| weak.strong_count() != 0);
        if state.closed
            || state.enrolled.iter().any(|other| other.ptr_eq(&life))
            || state.bindings.len() + state.scopes.len() >= 128
            || state.enrolled.len() >= 4096
        {
            return Err(Error::try_message(
                ErrorKind::State,
                "Cannot enroll this Fiber",
            ));
        }
        state
            .scopes
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot reserve command enrollment"))?;
        state
            .enrolled
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot reserve Fiber enrollment"))?;
        let key = triomphe::Arc::try_new(())
            .map_err(|_| Error::allocation_failed("Command enrollment key allocation failed"))?;
        let selector =
            <Box<_> as fallible_collections::FallibleBox<_>>::try_new(select).map_err(|_| {
                Error::allocation_failed("Command enrollment selector allocation failed")
            })?;
        let route = triomphe::Arc::try_new(Route {
            key,
            owner: current().id(),
            selector,
            admission: fiber.command_admission()?,
            issued: AtomicUsize::new(0),
        })
        .map_err(|_| Error::allocation_failed("Command enrollment route allocation failed"))?;
        state.scopes.push((execution.clone(), route.clone()));
        state.enrolled.push(life);
        Ok(ScopedEnrollment {
            registry: self.0.clone(),
            execution,
            route,
        })
    }
}
impl ScopedEnrollment {
    pub fn owns(&self, binding: &Binding) -> bool {
        binding
            .command_route
            .as_ref()
            .is_some_and(|r| triomphe::Arc::ptr_eq(r, &self.route.key))
    }
    pub fn bind(&self, authority: Arc<HostAuthority>) -> Result<Binding> {
        if self.route.owner != current().id() || !self.route.admission.load(Ordering::Acquire) {
            return Err(Error::try_message(
                ErrorKind::State,
                "Command binding requires its active owner",
            ));
        }
        let grant = Grant {
            authority,
            closed: triomphe::Arc::try_new(AtomicBool::new(false)).map_err(|_| {
                Error::allocation_failed("Command binding close flag allocation failed")
            })?,
        };
        let delay = grant.remaining();
        let mut state = locked(&self.registry.state);
        if state.closed
            || !state
                .scopes
                .iter()
                .any(|(_, r)| triomphe::Arc::ptr_eq(r, &self.route))
        {
            return Err(Error::try_message(
                ErrorKind::State,
                "Command enrollment is closed",
            ));
        }
        if self.route.issued.load(Ordering::Relaxed) >= 4096
            || state.children.len() + state.bindings.len() >= 128
        {
            return Err(Error::try_message(
                ErrorKind::State,
                "Command binding capacity exhausted",
            ));
        }
        if !grant.authority.identity.matches_engine(&self.execution) {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Authority belongs to another Engine",
            ));
        }
        state
            .children
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot reserve command binding"))?;
        self.registry.deadlines.add(&grant, delay)?;
        let closed = grant.closed.clone();
        state.children.push((self.route.key.clone(), grant));
        self.route.issued.fetch_add(1, Ordering::Relaxed);
        Ok(Binding {
            registry: self.registry.clone(),
            execution: self.execution.clone(),
            child: Some(closed),
            command_route: Some(self.route.key.clone()),
        })
    }
    pub fn close(&self) {
        let removed = {
            let mut state = locked(&self.registry.state);
            let pos = state
                .scopes
                .iter()
                .position(|(_, r)| triomphe::Arc::ptr_eq(r, &self.route));
            pos.map(|p| state.scopes.swap_remove(p))
        };
        if removed.is_none() {
            return;
        }
        loop {
            let removed = self
                .registry
                .remove_child(|r, _| triomphe::Arc::ptr_eq(r, &self.route.key));
            match removed {
                Some(g) => g.close(),
                None => return,
            }
        }
    }
}
impl Drop for ScopedEnrollment {
    fn drop(&mut self) {
        self.close();
    }
}
impl Registry {
    fn remove_child(&self, matches: impl Fn(&triomphe::Arc<()>, &Grant) -> bool) -> Option<Grant> {
        let mut state = locked(&self.state);
        let index = state.children.iter().position(|(r, g)| matches(r, g))?;
        let (_, grant) = state.children.swap_remove(index);
        grant.closed.store(true, Ordering::Release);
        self.deadlines.cancel(&grant);
        Some(grant)
    }
    pub(super) fn close_child(&self, key: &ClosedFlag) {
        if let Some(grant) = self.remove_child(|_, g| triomphe::Arc::ptr_eq(&g.closed, key)) {
            grant.close();
        }
    }
}
