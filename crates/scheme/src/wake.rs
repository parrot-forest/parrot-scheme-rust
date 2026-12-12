use alloc::{
    boxed::Box,
    sync::{Arc, Weak},
};
use core::time::Duration;
use std::sync::{Condvar, Mutex};

/// Capture the generation before inspecting work so publication cannot be lost
/// between the readiness check and the condition-variable wait.
#[derive(Debug, Default)]
pub(crate) struct Signal {
    generation: Mutex<u64>,
    changed: Condvar,
    #[cfg(test)]
    waits: core::sync::atomic::AtomicUsize,
}
impl Signal {
    fn try_new() -> crate::Result<Arc<Self>> {
        let boxed = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(Self::default())
            .map_err(|_| crate::Error::allocation_failed("Wake signal allocation failed"))?;
        Ok(Arc::from(boxed))
    }

    /// Engine/Executor 启动专用入口，测试支持可精确拒绝这一共享句柄，
    /// 不影响 VM 内部的待完成操作身份初始化。
    pub(crate) fn try_engine_new() -> crate::Result<Arc<Self>> {
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_wake_signal_failure() {
            return Err(crate::Error::allocation_failed(
                "Wake signal allocation failed",
            ));
        }
        Self::try_new()
    }

    /// VM 内部待完成操作使用的唤醒句柄。
    pub(crate) fn try_pending_new() -> crate::Result<Arc<Self>> {
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_pending_wake_signal_failure() {
            return Err(crate::Error::allocation_failed(
                "Pending wake signal allocation failed",
            ));
        }
        Self::try_new()
            .map_err(|_| crate::Error::allocation_failed("Pending wake signal allocation failed"))
    }

    pub(crate) fn generation(&self) -> u64 {
        *self.generation.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub(crate) fn notify(&self) {
        let mut generation = self.generation.lock().unwrap_or_else(|p| p.into_inner());
        *generation = generation.wrapping_add(1);
        self.changed.notify_all();
    }
    pub(crate) fn wait(&self, observed: u64, maximum: Option<Duration>) {
        let generation = self.generation.lock().unwrap_or_else(|p| p.into_inner());
        if *generation != observed {
            return;
        }
        #[cfg(test)]
        self.waits
            .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        match maximum {
            Some(duration) => drop(
                self.changed
                    .wait_timeout_while(generation, duration, |current| *current == observed)
                    .unwrap_or_else(|p| p.into_inner()),
            ),
            None => drop(
                self.changed
                    .wait_while(generation, |current| *current == observed)
                    .unwrap_or_else(|p| p.into_inner()),
            ),
        }
    }
    #[cfg(test)]
    pub(crate) fn waits(&self) -> usize {
        self.waits.load(core::sync::atomic::Ordering::SeqCst)
    }
}

/// Cancellation and interruption may be shared by several independent owners.
/// Weak subscriptions do not retain engines, threads or completed evaluations.
#[derive(Debug, Default)]
pub(crate) struct Listeners(Mutex<alloc::vec::Vec<Weak<Signal>>>);
impl Listeners {
    pub(crate) fn subscribe(&self, signal: &Arc<Signal>) {
        let weak = Arc::downgrade(signal);
        let mut listeners = self.0.lock().unwrap_or_else(|p| p.into_inner());
        listeners.retain(|listener| listener.strong_count() != 0);
        if !listeners.iter().any(|listener| listener.ptr_eq(&weak)) {
            listeners.push(weak);
        }
    }
    pub(crate) fn notify(&self) {
        let mut listeners = self.0.lock().unwrap_or_else(|p| p.into_inner());
        listeners.retain(|listener| {
            if let Some(signal) = listener.upgrade() {
                signal.notify();
                true
            } else {
                false
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn event_wake_between_inspection_and_wait_is_not_lost() {
        let signal = Signal::default();
        let before = signal.generation();
        signal.notify();
        signal.wait(before, None);
        assert_eq!(signal.waits(), 0);
    }
    #[test]
    fn event_wake_subscriptions_are_deduplicated_and_do_not_retain_owners() {
        let listeners = Listeners::default();
        let signal = Arc::new(Signal::default());
        for _ in 0..1000 {
            listeners.subscribe(&signal);
        }
        assert_eq!(listeners.0.lock().unwrap().len(), 1);
        listeners.notify();
        assert_eq!(signal.generation(), 1);
        let weak = Arc::downgrade(&signal);
        drop(signal);
        listeners.notify();
        assert!(weak.upgrade().is_none());
        assert!(listeners.0.lock().unwrap().is_empty());
    }
}
