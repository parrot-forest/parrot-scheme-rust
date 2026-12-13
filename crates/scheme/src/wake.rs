use core::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use std::sync::{Condvar, Mutex};
use triomphe::Arc;

/// Capture the generation before inspecting work so publication cannot be lost
/// between the readiness check and the condition-variable wait.
// 弱订阅只保留唤醒存储，不保留 Engine、VM 或其资源。逻辑 owner 计数
// 与存储引用计数独立；最后 owner 退出后升级必须失败，禁止复活旧订阅。
#[derive(Debug)]
pub(crate) struct Signal(Arc<SignalState>);
#[derive(Debug)]
struct WeakSignal(Arc<SignalState>);
#[derive(Debug, Default)]
struct SignalState {
    owners: AtomicUsize,
    generation: Mutex<u64>,
    changed: Condvar,
    #[cfg(test)]
    waits: core::sync::atomic::AtomicUsize,
}
impl Signal {
    fn try_new() -> crate::Result<Self> {
        Arc::try_new(SignalState {
            owners: AtomicUsize::new(1),
            ..SignalState::default()
        })
        .map(Self)
        .map_err(|_| crate::Error::allocation_failed("Wake signal allocation failed"))
    }
    fn downgrade(&self) -> WeakSignal {
        WeakSignal(self.0.clone())
    }

    /// Engine/Executor 启动专用入口，测试支持可精确拒绝这一共享句柄，
    /// 不影响 VM 内部的待完成操作身份初始化。
    pub(crate) fn try_engine_new() -> crate::Result<Self> {
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_wake_signal_failure() {
            return Err(crate::Error::allocation_failed(
                "Wake signal allocation failed",
            ));
        }
        Self::try_new()
    }

    /// VM 内部待完成操作使用的唤醒句柄。
    pub(crate) fn try_pending_new() -> crate::Result<Self> {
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
        *self.0.generation.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub(crate) fn notify(&self) {
        let mut generation = self.0.generation.lock().unwrap_or_else(|p| p.into_inner());
        *generation = generation.wrapping_add(1);
        self.0.changed.notify_all();
    }
    pub(crate) fn wait(&self, observed: u64, maximum: Option<Duration>) {
        let generation = self.0.generation.lock().unwrap_or_else(|p| p.into_inner());
        if *generation != observed {
            return;
        }
        #[cfg(test)]
        self.0
            .waits
            .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        match maximum {
            Some(duration) => drop(
                self.0
                    .changed
                    .wait_timeout_while(generation, duration, |current| *current == observed)
                    .unwrap_or_else(|p| p.into_inner()),
            ),
            None => drop(
                self.0
                    .changed
                    .wait_while(generation, |current| *current == observed)
                    .unwrap_or_else(|p| p.into_inner()),
            ),
        }
    }
    #[cfg(test)]
    pub(crate) fn waits(&self) -> usize {
        self.0.waits.load(core::sync::atomic::Ordering::SeqCst)
    }
}

impl Clone for Signal {
    fn clone(&self) -> Self {
        self.0
            .owners
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                count.checked_add(1)
            })
            .expect("wake owner count overflow");
        Self(self.0.clone())
    }
}
impl Drop for Signal {
    fn drop(&mut self) {
        self.0.owners.fetch_sub(1, Ordering::Release);
    }
}
impl WeakSignal {
    fn is_live(&self) -> bool {
        self.0.owners.load(Ordering::Acquire) != 0
    }
    fn upgrade(&self) -> Option<Signal> {
        // 与最后 owner 的退出在同一原子修改序列上线性化；零永不递增。
        self.0
            .owners
            .fetch_update(Ordering::Acquire, Ordering::Relaxed, |count| {
                if count == 0 {
                    None
                } else {
                    Some(count.checked_add(1).expect("wake owner count overflow"))
                }
            })
            .ok()
            .map(|_| Signal(self.0.clone()))
    }
    fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Cancellation and interruption may be shared by several independent owners.
/// Weak subscriptions do not retain engines, threads or completed evaluations.
#[derive(Debug, Default)]
pub(crate) struct Listeners(Mutex<alloc::vec::Vec<WeakSignal>>);
impl Listeners {
    pub(crate) fn subscribe(&self, signal: &Signal) -> crate::Result<()> {
        let weak = signal.downgrade();
        let mut listeners = self.0.lock().unwrap_or_else(|p| p.into_inner());
        listeners.retain(|listener| listener.is_live());
        if !listeners.iter().any(|listener| listener.ptr_eq(&weak)) {
            listeners.try_reserve(1).map_err(|_| {
                crate::Error::allocation_failed("Wake subscription allocation failed")
            })?;
            listeners.push(weak);
        }
        Ok(())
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
        let signal = Signal::try_new().unwrap();
        let before = signal.generation();
        signal.notify();
        signal.wait(before, None);
        assert_eq!(signal.waits(), 0);
    }
    #[test]
    fn event_wake_subscriptions_are_deduplicated_and_do_not_retain_owners() {
        let listeners = Listeners::default();
        let signal = Signal::try_new().unwrap();
        for _ in 0..1000 {
            listeners.subscribe(&signal).unwrap();
        }
        assert_eq!(listeners.0.lock().unwrap().len(), 1);
        listeners.notify();
        assert_eq!(signal.generation(), 1);
        let weak = signal.downgrade();
        drop(signal);
        listeners.notify();
        assert!(weak.upgrade().is_none());
        assert!(listeners.0.lock().unwrap().is_empty());
    }
    #[test]
    fn event_wake_upgrade_races_last_owner_without_resurrection() {
        for _ in 0..128 {
            let signal = Signal::try_new().unwrap();
            let weak = signal.downgrade();
            let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
            let other = gate.clone();
            let thread = std::thread::spawn(move || {
                other.wait();
                drop(signal);
            });
            gate.wait();
            if let Some(owner) = weak.upgrade() {
                owner.notify();
            }
            thread.join().unwrap();
            for _ in 0..8 {
                assert!(weak.upgrade().is_none());
            }
            assert_eq!(Arc::count(&weak.0), 1);
        }
    }
    #[test]
    fn event_wake_cross_thread_notifications_reach_waiter() {
        let signal = Signal::try_new().unwrap();
        let other = signal.clone();
        let before = signal.generation();
        let thread = std::thread::spawn(move || other.notify());
        signal.wait(before, Some(Duration::from_secs(2)));
        // 在 join 之前检查，避免把等待超时后的通知误判为及时唤醒。
        assert_ne!(signal.generation(), before);
        thread.join().unwrap();
        assert_eq!(signal.0.owners.load(Ordering::Acquire), 1);
    }
}
