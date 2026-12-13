use crate::{Error, ErrorKind, Result};
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

const CLEAR: u8 = 0;
const REQUESTED: u8 = 1;
const EXTERNAL: u8 = 2;
const PREALLOCATED: u8 = 3;
const MODE_MASK: u8 = 3;
const SIGNAL_ENABLED: u8 = 4;
const SIGNAL_REQUESTED: u8 = 8;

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

/// 不分配、不加锁的取消请求句柄。只在普通上下文创建、克隆和销毁它。
///
/// 平台信号回调可借用已经创建的句柄并调用 [`Self::request`]。
/// 请求由所有者在下一个安全点处理；等待中的 std 执行器最多每 10ms 检查一次。
/// 该句柄不把信号请求镜像到兼容的 `shared_flag`；总状态由
/// [`Cancellation::is_cancelled`] 返回。
#[derive(Clone, Debug)]
pub struct CancellationSignal {
    shared: triomphe::Arc<CancellationState>,
}

impl CancellationSignal {
    /// 仅执行一次原子位写，不分配、不加锁、不调用宿主回调。
    pub fn request(&self) {
        self.shared
            .state
            .fetch_or(SIGNAL_REQUESTED, Ordering::Release);
    }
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
                ((old & MODE_MASK) < EXTERNAL).then_some(
                    (old & !(MODE_MASK | if requested { 0 } else { SIGNAL_REQUESTED })) | value,
                )
            })
            .is_err()
        {
            self.shared.raw.wait().store(requested, Ordering::Release);
            if !requested {
                self.shared
                    .state
                    .fetch_and(!SIGNAL_REQUESTED, Ordering::AcqRel);
            }
        }
    }
    pub(crate) fn reset_owned(&self) {
        self.store(false);
    }
    /// 在普通上下文导出信号句柄；首次导出和后续克隆都不申请存储。
    /// 已在等待的 std 所有者会被通知，以切换到信号请求的定期检查。
    pub fn signal_handle(&self) -> CancellationSignal {
        let previous = self.shared.state.fetch_or(SIGNAL_ENABLED, Ordering::AcqRel);
        #[cfg(feature = "std")]
        if previous & SIGNAL_ENABLED == 0 {
            self.shared.listeners.notify();
        }
        #[cfg(not(feature = "std"))]
        let _ = previous;
        CancellationSignal {
            shared: self.shared.clone(),
        }
    }

    fn expose_raw(&self) -> u8 {
        self.shared
            .state
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                Some((old & !MODE_MASK) | EXTERNAL)
            })
            .expect("external mode update is unconditional")
    }

    /// 返回同一原子标志的标准 Arc。try_new 创建的令牌仅在首次导出时分配该 Arc。
    /// 首次申请失败遵循标准 Arc 的进程终止策略；新信号接入优先使用 signal_handle。
    /// Default 和 try_with_shared_flag 创建的令牌在导出时仅增加引用计数。
    /// 平台信号处理器只设置标志，禁止运行中清除此标志。
    pub fn shared_flag(&self) -> Arc<AtomicBool> {
        let flag = self.shared.raw.call_once(|| {
            let flag = Arc::new(AtomicBool::new(false));
            // 此交换之后的读写等待 Once 发布，交换之前的最后一次写入在这里传递。
            let previous = self.expose_raw();
            flag.store(previous & MODE_MASK == REQUESTED, Ordering::Release);
            flag
        });
        self.expose_raw();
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
        let state = self.shared.state.load(Ordering::Acquire);
        if state & SIGNAL_REQUESTED != 0 {
            return true;
        }
        match state & MODE_MASK {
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
        let state = self.shared.state.load(Ordering::Acquire);
        state & MODE_MASK == EXTERNAL || state & SIGNAL_ENABLED != 0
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

#[cfg(test)]
mod signal_tests {
    use super::*;

    #[test]
    fn signal_requests_survive_mode_changes_and_owner_reset() {
        for mode in 0..3 {
            let token = match mode {
                0 => Cancellation::try_new().unwrap(),
                1 => Cancellation::default(),
                _ => Cancellation::try_with_shared_flag(Arc::new(AtomicBool::new(false))).unwrap(),
            };
            let signal = token.signal_handle();
            assert!(!token.is_cancelled());
            signal.request();
            assert!(token.clone().is_cancelled());
            let flag = token.shared_flag();
            assert!(!flag.load(Ordering::Acquire));
            assert!(token.is_cancelled());
            token.reset_owned();
            assert!(!token.is_cancelled());
            token.cancel();
            assert!(flag.load(Ordering::Acquire));
            token.reset_owned();
            signal.clone().request();
            flag.store(false, Ordering::Release);
            assert!(token.is_cancelled());
            token.reset_owned();
            flag.store(true, Ordering::Release);
            assert!(token.is_cancelled());
            token.reset_owned();
            assert!(!token.is_cancelled());
            signal.request();
            assert!(token.is_cancelled());
        }
    }

    #[test]
    fn signal_only_mode_preserves_inline_cancel_and_reset() {
        let token = Cancellation::try_new().unwrap();
        let signal = token.signal_handle();
        signal.request();
        token.cancel();
        assert!(token.is_cancelled());
        token.reset_owned();
        assert!(!token.is_cancelled());
        assert!(token.shared.raw.get().is_none());
        token.cancel();
        assert!(token.is_cancelled());
        token.reset_owned();
        signal.request();
        assert!(token.is_cancelled());
        assert!(token.shared.raw.get().is_none());
    }

    #[cfg(feature = "std")]
    #[test]
    fn concurrent_signal_and_legacy_export_do_not_lose_requests() {
        for _ in 0..128 {
            let token = Cancellation::try_new().unwrap();
            let signal = token.signal_handle();
            let start = std::sync::Barrier::new(4);
            std::thread::scope(|scope| {
                let requested = scope.spawn(|| {
                    start.wait();
                    signal.request();
                });
                let cancelled = scope.spawn(|| {
                    start.wait();
                    token.cancel();
                });
                let exported = scope.spawn(|| {
                    start.wait();
                    token.shared_flag()
                });
                start.wait();
                requested.join().unwrap();
                cancelled.join().unwrap();
                let flag = exported.join().unwrap();
                assert!(flag.load(Ordering::Acquire));
                // Clearing the compatibility source cannot clear the signal source.
                flag.store(false, Ordering::Release);
                assert!(token.is_cancelled());
                token.reset_owned();
                assert!(!token.is_cancelled());
                signal.request();
                assert!(token.is_cancelled());
                assert!(token.needs_poll());
            });
        }
    }
}
