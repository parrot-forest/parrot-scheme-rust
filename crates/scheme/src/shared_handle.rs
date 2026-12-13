//! 可失败创建、支持弱引用的共享句柄。核心不使用 unsafe 或标准 Arc 的私有布局。
//!
//! 强句柄直接持有载荷；弱句柄仅保留控制块。逻辑强计数降为零时先撤销升级权限，
//! 再清空控制块中的载荷引用，因此载荷即使包含自己的弱引用也能及时释放。
use core::fmt;
use core::ops::Deref;
use core::sync::atomic::{AtomicUsize, Ordering, fence};
use std::sync::{Mutex, MutexGuard};
use triomphe::Arc;

struct State<T> {
    owners: AtomicUsize,
    value: Mutex<Option<Arc<T>>>,
}

/// 可克隆、可跨线程传递的共享所有者。创建可失败，克隆和降级不分配。
/// 跨线程能力由 T 的 Send/Sync 约束决定；载荷在最后一个强句柄释放时销毁。
pub struct SharedHandle<T> {
    value: Arc<T>,
    state: Arc<State<T>>,
}

/// 不延长载荷生命周期的弱句柄。升级与克隆不分配；最后一个强句柄消失后不能复活。
pub struct WeakHandle<T> {
    state: Arc<State<T>>,
}

fn lock<T>(state: &State<T>) -> MutexGuard<'_, Option<Arc<T>>> {
    state
        .value
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}
fn increment(count: usize) -> Option<usize> {
    (count < isize::MAX as usize).then(|| count + 1)
}

impl<T> SharedHandle<T> {
    /// 两个共享块均通过可失败分配器申请；任一失败都释放传入的载荷。
    pub fn try_new(value: T) -> crate::Result<Self> {
        Self::allocate(value, "Shared handle allocation failed")
    }
    pub(crate) fn allocate(value: T, message: &'static str) -> crate::Result<Self> {
        let value = Arc::try_new(value).map_err(|_| crate::Error::allocation_failed(message))?;
        let state = Arc::try_new(State {
            owners: AtomicUsize::new(1),
            value: Mutex::new(Some(value.clone())),
        })
        .map_err(|_| crate::Error::allocation_failed(message))?;
        Ok(Self { value, state })
    }
    pub fn downgrade(this: &Self) -> WeakHandle<T> {
        WeakHandle {
            state: this.state.clone(),
        }
    }
    pub fn ptr_eq(left: &Self, right: &Self) -> bool {
        Arc::ptr_eq(&left.state, &right.state)
    }
    pub fn strong_count(this: &Self) -> usize {
        this.state.owners.load(Ordering::Acquire)
    }
}
impl<T> Clone for SharedHandle<T> {
    fn clone(&self) -> Self {
        // A live &Self already owns a strong count, so zero cannot be observed here.
        self.state
            .owners
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, increment)
            .expect("shared owner count overflow");
        Self {
            value: self.value.clone(),
            state: self.state.clone(),
        }
    }
}
impl<T> Deref for SharedHandle<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
impl<T> AsRef<T> for SharedHandle<T> {
    fn as_ref(&self) -> &T {
        self
    }
}
impl<T: fmt::Debug> fmt::Debug for SharedHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}
impl<T> Drop for SharedHandle<T> {
    fn drop(&mut self) {
        if self.state.owners.fetch_sub(1, Ordering::Release) == 1 {
            fence(Ordering::Acquire);
            // Upgrade cannot change zero back to a live count. Take the stored
            // Arc and release the lock before destructors may execute. self.value
            // still keeps the payload alive until this Drop implementation exits.
            let value = lock(&self.state).take();
            drop(value);
        }
    }
}
impl<T> WeakHandle<T> {
    pub fn upgrade(&self) -> Option<SharedHandle<T>> {
        let stored = lock(&self.state);
        match self
            .state
            .owners
            .fetch_update(Ordering::Acquire, Ordering::Relaxed, |count| {
                if count == 0 { None } else { increment(count) }
            }) {
            Ok(_) => Some(SharedHandle {
                value: stored.as_ref().expect("live owner retains payload").clone(),
                state: self.state.clone(),
            }),
            Err(0) => None,
            Err(_) => panic!("shared owner count overflow"),
        }
    }
    pub fn strong_count(&self) -> usize {
        self.state.owners.load(Ordering::Acquire)
    }
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }
}
impl<T> Clone for WeakHandle<T> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
        }
    }
}
impl<T> fmt::Debug for WeakHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WeakHandle")
            .field("strong_count", &self.strong_count())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc as StdArc, Barrier, mpsc};
    use std::time::Duration;

    struct Payload {
        drops: StdArc<AtomicUsize>,
        own_weak: Mutex<Option<WeakHandle<Payload>>>,
    }
    impl Drop for Payload {
        fn drop(&mut self) {
            if let Some(weak) = self.own_weak.lock().unwrap().as_ref() {
                assert!(weak.upgrade().is_none());
            }
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }
    #[test]
    fn last_owner_retires_self_weak_payload_exactly_once() {
        let drops = StdArc::new(AtomicUsize::new(0));
        let first = SharedHandle::try_new(Payload {
            drops: drops.clone(),
            own_weak: Mutex::new(None),
        })
        .unwrap();
        let weak = SharedHandle::downgrade(&first);
        *first.own_weak.lock().unwrap() = Some(weak.clone());
        let clone = first.clone();
        assert_eq!(SharedHandle::strong_count(&first), 2);
        assert!(SharedHandle::ptr_eq(&first, &clone));
        assert!(weak.ptr_eq(&SharedHandle::downgrade(&clone)));
        drop(first);
        let upgraded = weak.upgrade().unwrap();
        drop(clone);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(upgraded);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(weak.strong_count(), 0);
        assert!(weak.upgrade().is_none());
        drop(weak);
    }
    #[test]
    fn weak_upgrade_races_last_owner_without_resurrection() {
        for _ in 0..64 {
            let drops = StdArc::new(AtomicUsize::new(0));
            let value = SharedHandle::try_new(Payload {
                drops: drops.clone(),
                own_weak: Mutex::new(None),
            })
            .unwrap();
            let weak = SharedHandle::downgrade(&value);
            let barrier = Barrier::new(4);
            std::thread::scope(|scope| {
                for _ in 0..3 {
                    let weak = weak.clone();
                    let barrier = &barrier;
                    scope.spawn(move || {
                        barrier.wait();
                        for _ in 0..128 {
                            if let Some(owner) = weak.upgrade() {
                                assert_eq!(owner.drops.load(Ordering::SeqCst), 0);
                            }
                        }
                    });
                }
                barrier.wait();
                drop(value);
            });
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            assert!(weak.upgrade().is_none());
        }
    }
    #[test]
    fn blocked_destructor_cannot_be_upgraded_or_deadlock_the_weak_handle() {
        struct Blocked {
            entered: mpsc::SyncSender<()>,
            released: Mutex<mpsc::Receiver<()>>,
        }
        impl Drop for Blocked {
            fn drop(&mut self) {
                self.entered.send(()).unwrap();
                self.released
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
            }
        }
        let (entered, seen) = mpsc::sync_channel(1);
        let (release, released) = mpsc::sync_channel(1);
        let value = SharedHandle::try_new(Blocked {
            entered,
            released: Mutex::new(released),
        })
        .unwrap();
        let weak = SharedHandle::downgrade(&value);
        let worker = std::thread::spawn(move || drop(value));
        seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(weak.upgrade().is_none());
        assert_eq!(weak.strong_count(), 0);
        release.send(()).unwrap();
        worker.join().unwrap();
    }
    #[test]
    fn panicking_destructor_retires_weak_state_before_unwinding() {
        struct Fails(StdArc<AtomicUsize>);
        impl Drop for Fails {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
                panic!("payload destructor");
            }
        }
        let drops = StdArc::new(AtomicUsize::new(0));
        let value = SharedHandle::try_new(Fails(drops.clone())).unwrap();
        let weak = SharedHandle::downgrade(&value);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(value))).is_err());
        assert!(weak.upgrade().is_none());
        drop(weak);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}
