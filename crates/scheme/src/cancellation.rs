use crate::{Error, ErrorKind, Result};
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

const CLEAR: u8 = 0;
const REQUESTED: u8 = 1;
const EXTERNAL: u8 = 2;
const PREALLOCATED: u8 = 3;

#[derive(Debug, Default)]
struct CancellationState {
    state: AtomicU8,
    raw: spin::Once<Arc<AtomicBool>>,
    #[cfg(feature = "std")]
    listeners: crate::wake::Listeners,
}

/// 跨线程只发布取消信号，Scheme 派发和资源回收仍由 VM 所有者执行。
#[derive(Clone, Debug)]
pub struct Cancellation {
    shared: triomphe::Arc<CancellationState>,
    #[cfg(test)]
    probe: Option<Arc<(core::sync::atomic::AtomicUsize, usize)>>,
}

impl Default for Cancellation {
    fn default() -> Self {
        let state = CancellationState {
            state: AtomicU8::new(PREALLOCATED),
            raw: spin::Once::initialized(Arc::new(AtomicBool::new(false))),
            #[cfg(feature = "std")]
            listeners: Default::default(),
        };
        Self::from_state(triomphe::Arc::new(state))
    }
}

impl Cancellation {
    fn from_state(shared: triomphe::Arc<CancellationState>) -> Self {
        Self {
            shared,
            #[cfg(test)]
            probe: None,
        }
    }

    /// 创建可跨线程传递的取消令牌。分配失败时返回资源错误。
    pub fn try_new() -> Result<Self> {
        Self::allocate(CancellationState::default())
    }

    /// 复用平台提供的原子标志，保留现有值。所有克隆立即观察原始标志的写入。
    pub fn try_with_shared_flag(flag: Arc<AtomicBool>) -> Result<Self> {
        Self::allocate(CancellationState {
            state: AtomicU8::new(EXTERNAL),
            raw: spin::Once::initialized(flag),
            #[cfg(feature = "std")]
            listeners: Default::default(),
        })
    }

    fn allocate(state: CancellationState) -> Result<Self> {
        triomphe::Arc::try_new(state)
            .map(Self::from_state)
            .map_err(|_| Error::allocation_failed("Cancellation token allocation failed"))
    }

    fn store(&self, requested: bool) {
        let value = if requested { REQUESTED } else { CLEAR };
        if self
            .shared
            .state
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                (old < EXTERNAL).then_some(value)
            })
            .is_err()
        {
            self.shared.raw.wait().store(requested, Ordering::Release);
        }
    }
    pub(crate) fn reset_owned(&self) {
        self.store(false);
    }
    /// 返回同一原子标志的标准 Arc。try_new 创建的令牌仅在首次导出时分配该 Arc。
    /// Default 和 try_with_shared_flag 创建的令牌在导出时仅增加引用计数。
    /// 平台信号处理器只设置标志，禁止运行中清除此标志。
    pub fn shared_flag(&self) -> Arc<AtomicBool> {
        let flag = self.shared.raw.call_once(|| {
            let flag = Arc::new(AtomicBool::new(false));
            // 此交换之后的读写等待 Once 发布，交换之前的最后一次写入在这里传递。
            let previous = self.shared.state.swap(EXTERNAL, Ordering::AcqRel);
            flag.store(previous == REQUESTED, Ordering::Release);
            flag
        });
        self.shared.state.store(EXTERNAL, Ordering::Release);
        #[cfg(feature = "std")]
        self.shared.listeners.notify();
        flag.clone()
    }
    pub fn cancel(&self) {
        self.store(true);
        #[cfg(feature = "std")]
        self.shared.listeners.notify();
    }
    pub fn is_cancelled(&self) -> bool {
        match self.shared.state.load(Ordering::Acquire) {
            CLEAR => false,
            REQUESTED => true,
            _ => self.shared.raw.wait().load(Ordering::Acquire),
        }
    }
    #[cfg(feature = "std")]
    pub(crate) fn subscribe(&self, signal: &crate::wake::Signal) -> crate::Result<()> {
        self.shared.listeners.subscribe(signal)
    }
    #[cfg(feature = "std")]
    pub(crate) fn needs_poll(&self) -> bool {
        self.shared.state.load(Ordering::Acquire) == EXTERNAL
    }
    pub(crate) fn check(&self) -> Result<()> {
        #[cfg(test)]
        if !self.is_cancelled()
            && self
                .probe
                .as_ref()
                .is_some_and(|probe| probe.0.fetch_add(1, Ordering::SeqCst) + 1 >= probe.1)
        {
            self.cancel();
        }
        if self.is_cancelled() {
            Err(Error::try_message(
                ErrorKind::Cancelled,
                "Evaluation cancelled",
            ))
        } else {
            Ok(())
        }
    }
    #[cfg(test)]
    pub(crate) fn after_polls(
        count: usize,
    ) -> (Self, Arc<(core::sync::atomic::AtomicUsize, usize)>) {
        let probe = Arc::new((core::sync::atomic::AtomicUsize::new(0), count));
        (
            Self {
                probe: Some(probe.clone()),
                ..Self::default()
            },
            probe,
        )
    }
}

#[cfg(all(test, feature = "std"))]
mod flag_tests {
    use super::*;
    use std::sync::Barrier;

    #[test]
    fn exposing_the_signal_flag_cannot_lose_a_concurrent_request() {
        for _ in 0..64 {
            let token = Cancellation::try_new().unwrap();
            let start = Barrier::new(3);
            std::thread::scope(|scope| {
                let request = scope.spawn(|| {
                    start.wait();
                    token.cancel();
                });
                let expose = scope.spawn(|| {
                    start.wait();
                    token.shared_flag()
                });
                start.wait();
                request.join().unwrap();
                let flag = expose.join().unwrap();
                assert!(flag.load(Ordering::Acquire));
                assert!(token.is_cancelled());
                assert!(Arc::ptr_eq(&flag, &token.shared_flag()));
                token.reset_owned();
                assert!(!flag.load(Ordering::Acquire));
                flag.store(true, Ordering::Release);
                assert!(token.is_cancelled());
            });
        }
    }
}
