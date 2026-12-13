use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};

/// Rust 标准库没有线程中断 API；宿主保留此句柄向所属线程发布协作中断。
#[derive(Clone, Default)]
pub struct ThreadInterrupt(Arc<State>);
#[derive(Default)]
struct State {
    flag: AtomicBool,
    listeners: crate::wake::Listeners,
}
std::thread_local! {
    static CURRENT: ThreadInterrupt = ThreadInterrupt::default();
}
impl ThreadInterrupt {
    pub fn current() -> Self {
        CURRENT.with(Clone::clone)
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
