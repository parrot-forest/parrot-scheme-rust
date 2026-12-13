use core::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicBool, Ordering},
};
use triomphe::Arc;

/// Rust 标准库没有线程中断 API；宿主保留此句柄向所属线程发布协作中断。
#[derive(Clone)]
pub struct ThreadInterrupt(Arc<State>);
#[derive(Default)]
struct State {
    flag: AtomicBool,
    listeners: crate::wake::Listeners,
}
struct Current {
    // 尚未导出共享句柄时，中断标志直接存在线程本地，不需要堆分配。
    recorded: Cell<bool>,
    shared: RefCell<Option<ThreadInterrupt>>,
}
std::thread_local! {
    static CURRENT: Current = const { Current { recorded: Cell::new(false), shared: RefCell::new(None) } };
}
impl Default for ThreadInterrupt {
    fn default() -> Self {
        Self::try_new().expect("Thread interrupt allocation failed; use ThreadInterrupt::try_new")
    }
}
impl ThreadInterrupt {
    /// 新建独立中断句柄，不自动绑定到当前线程。内存不足返回 Resource。
    pub fn try_new() -> crate::Result<Self> {
        Self::try_with_flag(false)
    }
    fn try_with_flag(interrupted: bool) -> crate::Result<Self> {
        Arc::try_new(State {
            flag: AtomicBool::new(interrupted),
            listeners: Default::default(),
        })
        .map(Self)
        .map_err(|_| crate::Error::allocation_failed("Thread interrupt allocation failed"))
    }
    /// 兼容入口；需要处理内存不足的宿主应使用 try_current。
    pub fn current() -> Self {
        Self::try_current()
            .expect("Thread interrupt allocation failed; use ThreadInterrupt::try_current")
    }
    /// 首次可失败地导出当前线程共享句柄；重试保留之前记录的中断，重复调用不分配。
    pub fn try_current() -> crate::Result<Self> {
        CURRENT.with(|current| {
            let mut shared = current.shared.borrow_mut();
            if let Some(handle) = shared.as_ref() {
                return Ok(handle.clone());
            }
            let handle = Self::try_with_flag(current.recorded.get())?;
            *shared = Some(handle.clone());
            Ok(handle)
        })
    }
    pub(crate) fn is_current_interrupted() -> bool {
        CURRENT.with(|current| {
            current
                .shared
                .borrow()
                .as_ref()
                .map_or_else(|| current.recorded.get(), Self::is_interrupted)
        })
    }
    pub(crate) fn interrupt_current() {
        CURRENT.with(|current| {
            if let Some(handle) = current.shared.borrow().as_ref() {
                handle.interrupt();
            } else {
                current.recorded.set(true);
            }
        });
    }
    pub fn interrupt(&self) {
        self.0.flag.store(true, Ordering::Release);
        self.0.listeners.notify();
    }
    pub fn is_interrupted(&self) -> bool {
        self.0.flag.load(Ordering::Acquire)
    }
    /// 等待事件时消费中断；阻塞求值和宿主回调取消则保留中断信号。
    pub fn take(&self) -> bool {
        self.0.flag.swap(false, Ordering::AcqRel)
    }
    pub(crate) fn subscribe(&self, signal: &crate::wake::Signal) -> crate::Result<()> {
        self.0.listeners.subscribe(signal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cold_flag_survives_export_and_consumption() {
        std::thread::spawn(|| {
            assert!(!ThreadInterrupt::is_current_interrupted());
            ThreadInterrupt::interrupt_current();
            assert!(ThreadInterrupt::is_current_interrupted());
            let first = ThreadInterrupt::try_current().unwrap();
            let same = ThreadInterrupt::try_current().unwrap();
            assert!(Arc::ptr_eq(&first.0, &same.0));
            assert!(first.take());
            assert!(!ThreadInterrupt::is_current_interrupted());
            ThreadInterrupt::interrupt_current();
            assert!(same.take());
        })
        .join()
        .unwrap();
    }
    #[test]
    fn exported_flag_is_cross_thread_and_thread_local_owners_are_isolated() {
        let owner = ThreadInterrupt::try_current().unwrap();
        assert!(!owner.take());
        let remote = owner.clone();
        let other = std::thread::spawn(move || {
            let own = ThreadInterrupt::try_current().unwrap();
            assert!(!own.is_interrupted());
            remote.interrupt();
            assert!(!own.is_interrupted());
            own
        })
        .join()
        .unwrap();
        assert!(owner.take());
        assert!(!other.is_interrupted());
        other.interrupt();
        assert!(!owner.is_interrupted());
    }
    #[test]
    fn independent_default_and_fallible_handles_do_not_alias() {
        let first = ThreadInterrupt::default();
        let second = ThreadInterrupt::try_new().unwrap();
        first.interrupt();
        assert!(first.take());
        assert!(!second.take());
    }
}
