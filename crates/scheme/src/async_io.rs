//! 拥有通道的异步标准端口。回调只发布数据，所有 Scheme 对象由执行所有者修改。
use crate::{
    Datum, Error, ErrorKind, HostIo, HostIoResult, HostStream, Number, PendingToken, Result, Root,
    Vm,
    heap::{Object, Value},
    primitives::Action,
    vm::Bundle,
};
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::time::Duration;
use fallible_collections::FallibleBox;
use std::sync::{Mutex, OnceLock};

/// 异步输出的不可变共享字节。一次可失败申请同时保存引用计数、长度和内容。
/// 克隆不分配；驱动可跨线程保留该句柄，VM 不会再修改其中字节。
#[derive(Clone)]
pub struct IoBytes(triomphe::ThinArc<(), u8>);
impl IoBytes {
    pub fn try_from_slice(bytes: &[u8]) -> Result<Self> {
        triomphe::ThinArc::try_from_header_and_slice((), bytes)
            .map(Self)
            .map_err(|_| Error::allocation_failed("Owned output buffer allocation failed"))
    }
    pub fn ptr_eq(left: &Self, right: &Self) -> bool {
        left.0.ptr() == right.0.ptr()
    }
}
impl core::ops::Deref for IoBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0.slice
    }
}
impl AsRef<[u8]> for IoBytes {
    fn as_ref(&self) -> &[u8] {
        self
    }
}
impl core::fmt::Debug for IoBytes {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&**self, f)
    }
}

pub enum IoReply {
    /// None 表示 EOF，空字节表示本次没有进展，需要让出后重试。
    Read(Option<Vec<u8>>),
    Written(usize),
}

/// 驱动必须将缓冲区所有权移交给完成回调；不得捕获 VM 或端口句柄。
pub type IoCompletion = Box<dyn FnOnce(HostIoResult<IoReply>) + Send>;
pub trait AsyncByteChannel: Send + Sync {
    fn is_open(&self) -> bool;
    fn read(&self, maximum: usize, completion: IoCompletion);
    fn write(&self, bytes: IoBytes, completion: IoCompletion);
    fn close(&self) -> HostIoResult<()>;
}
#[derive(Clone)]
pub struct Channels {
    pub input: Arc<dyn AsyncByteChannel>,
    pub output: Arc<dyn AsyncByteChannel>,
    pub error: Arc<dyn AsyncByteChannel>,
}
impl Channels {
    fn drivers(&self) -> [&Arc<dyn AsyncByteChannel>; 3] {
        [&self.input, &self.output, &self.error]
    }

    pub fn shared(channel: Arc<dyn AsyncByteChannel>) -> Self {
        Self {
            input: channel.clone(),
            output: channel.clone(),
            error: channel,
        }
    }
}
type Factory = dyn Fn() -> HostIoResult<Channels> + Send + Sync;
/// 工厂及活动身份登记共享；每个运行时和展开器分别获取自己的会话。
pub struct OwnedChannels {
    factory: Box<Factory>,
    timeout: Duration,
}
fn active_channels() -> &'static Mutex<Vec<usize>> {
    static ACTIVE: OnceLock<Mutex<Vec<usize>>> = OnceLock::new();
    ACTIVE.get_or_init(Mutex::default)
}
fn identity(channel: &Arc<dyn AsyncByteChannel>) -> usize {
    Arc::as_ptr(channel) as *const () as usize
}
fn io_error(message: &str) -> Error {
    Error::try_message(ErrorKind::Io, message)
}
enum ChannelFailure {
    Entry(Error),
    Driver(Box<dyn core::error::Error + Send + Sync>),
    Panic(Box<dyn core::any::Any + Send>),
}
impl ChannelFailure {
    fn is_fatal(&self) -> bool {
        match self {
            Self::Entry(error) => error.kind == ErrorKind::Fatal,
            Self::Driver(_) => false,
            Self::Panic(_) => true,
        }
    }
    fn into_error(self) -> Error {
        match self {
            Self::Entry(error) => error,
            Self::Driver(cause) => {
                let mut error = Error::try_message(ErrorKind::Io, "Owned channel operation failed");
                error.set_boxed_cause(cause);
                error
            }
            Self::Panic(payload) => crate::pending::fatal_panic(payload),
        }
    }
}
fn invoke_channel<T>(
    call: impl FnOnce() -> HostIoResult<T>,
) -> core::result::Result<T, ChannelFailure> {
    let _boundary = crate::native::Boundary::enter().map_err(ChannelFailure::Entry)?;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call))
        .map_err(ChannelFailure::Panic)?
        .map_err(ChannelFailure::Driver)
}
fn channel_call<T>(call: impl FnOnce() -> HostIoResult<T>) -> Result<T> {
    invoke_channel(call).map_err(ChannelFailure::into_error)
}
fn combine(mut failures: [Option<ChannelFailure>; 3]) -> Result<()> {
    let first = failures
        .iter_mut()
        .find(|slot| slot.as_ref().is_some_and(ChannelFailure::is_fatal))
        .and_then(Option::take)
        .or_else(|| failures.iter_mut().find_map(Option::take));
    let Some(first) = first else {
        return Ok(());
    };
    let mut error = first.into_error();
    for secondary in failures.into_iter().flatten() {
        error.suppress_with(|| secondary.into_error());
    }
    Err(error)
}
impl OwnedChannels {
    pub fn new(
        factory: impl Fn() -> HostIoResult<Channels> + Send + Sync + 'static,
        timeout: Duration,
    ) -> Result<Self> {
        if timeout.is_zero() || timeout.as_nanos() > i64::MAX as u128 / 4 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Invalid owned channel timeout",
            ));
        }
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_owned_channel_factory_failure() {
            return Err(Error::allocation_failed(
                "Owned channel factory allocation failed",
            ));
        }
        let factory = <Box<_> as FallibleBox<_>>::try_new(factory)
            .map_err(|_| Error::allocation_failed("Owned channel factory allocation failed"))?;
        let factory: Box<Factory> = factory;
        Ok(Self { factory, timeout })
    }
    fn acquire(&self) -> Result<Session> {
        let channels = channel_call(|| (self.factory)())?;
        let drivers = channels.drivers();
        let mut owned = [false; 3];
        let mut duplicate = false;
        let mut active = active_channels().lock().unwrap_or_else(|p| p.into_inner());
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_owned_channel_registry_failure() {
            return Err(Error::allocation_failed(
                "Owned channel identity registry allocation failed",
            ));
        }
        active.try_reserve(drivers.len()).map_err(|_| {
            Error::allocation_failed("Owned channel identity registry allocation failed")
        })?;
        for (index, &driver) in drivers.iter().enumerate() {
            if drivers[..index]
                .iter()
                .any(|earlier| Arc::ptr_eq(earlier, driver))
            {
                continue;
            }
            let key = identity(driver);
            owned[index] = !active.contains(&key);
            if owned[index] {
                active.push(key);
            }
            duplicate |= !owned[index];
        }
        drop(active);
        let mut session = Session {
            channels,
            owned,
            timeout: self.timeout,
        };
        let opened = channel_call(|| {
            let mut opened = true;
            for (driver, owned) in session.channels.drivers().into_iter().zip(session.owned) {
                // A later host failure must still be observed after a closed channel.
                if owned && !driver.is_open() {
                    opened = false;
                }
            }
            Ok(opened)
        });
        if duplicate || !matches!(opened, Ok(true)) {
            let mut failure = opened.err().unwrap_or_else(|| {
                io_error(if duplicate {
                    "Channel is already owned by another session"
                } else {
                    "Channel is closed"
                })
            });
            if let Err(cleanup) = session.close() {
                failure = failure.with_cleanup(cleanup);
            }
            return Err(failure);
        }
        Ok(session)
    }
}

#[cfg(all(test, feature = "test-support"))]
mod allocation_tests {
    use super::*;
    use std::sync::Arc;

    #[derive(Default)]
    struct Probe;

    impl AsyncByteChannel for Probe {
        fn is_open(&self) -> bool {
            true
        }
        fn read(&self, _: usize, _: IoCompletion) {
            unreachable!()
        }
        fn write(&self, _: IoBytes, _: IoCompletion) {
            unreachable!()
        }
        fn close(&self) -> HostIoResult<()> {
            Ok(())
        }
    }

    #[test]
    fn identity_registry_failure_does_not_poison_retry() {
        let _lock = crate::test_support::lock();
        let driver = Arc::new(Probe);
        let channels = Channels::shared(driver);
        let host = OwnedChannels::new(move || Ok(channels.clone()), Duration::from_secs(1))
            .expect("factory must be allocated");

        crate::test_support::fail_next_owned_channel_registry();
        let error = match host.acquire() {
            Ok(_) => panic!("identity registry must be refused"),
            Err(error) => error,
        };
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(
            error.message,
            "Owned channel identity registry allocation failed"
        );

        let mut session = host.acquire().expect("retry must acquire cleanly");
        session.close().expect("retry session must close cleanly");
    }
}
#[derive(Debug)]
struct RequiresAsyncDispatch;

const _: () = assert!(core::mem::size_of::<RequiresAsyncDispatch>() == 0);

impl core::fmt::Display for RequiresAsyncDispatch {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("Owned channel requires asynchronous dispatch")
    }
}

impl core::error::Error for RequiresAsyncDispatch {}

fn reject_synchronous_dispatch<T>() -> HostIoResult<T> {
    let error = io_error("Owned channel requires asynchronous dispatch");
    match <Box<Error> as FallibleBox<Error>>::try_new(error) {
        Ok(error) => Err(error),
        // The fallback is zero-sized: boxing it does not request storage.
        Err(_) => Err(Box::new(RequiresAsyncDispatch)),
    }
}

impl HostIo for OwnedChannels {
    fn read(&self, _: &mut [u8]) -> HostIoResult<usize> {
        reject_synchronous_dispatch()
    }
    fn write(&self, _: HostStream, _: &[u8]) -> HostIoResult<()> {
        reject_synchronous_dispatch()
    }
    fn flush(&self, _: HostStream) -> HostIoResult<()> {
        Ok(())
    }
    fn owned_channels(&self) -> Option<&OwnedChannels> {
        Some(self)
    }
}
pub(crate) struct Session {
    channels: Channels,
    owned: [bool; 3],
    timeout: Duration,
}
impl Session {
    fn close_drivers(&mut self) -> [Option<ChannelFailure>; 3] {
        let owned = core::mem::take(&mut self.owned);
        // The three standard streams can have at most three distinct drivers.
        // Release every identity before allocating diagnostics for a driver failure.
        let mut failures = [None, None, None];
        for (index, channel) in self.channels.drivers().into_iter().enumerate() {
            if !owned[index] {
                continue;
            }
            failures[index] = invoke_channel(|| channel.close()).err();
            let mut active = active_channels().lock().unwrap_or_else(|p| p.into_inner());
            if let Some(index) = active.iter().position(|key| *key == identity(channel)) {
                active.swap_remove(index);
            }
        }
        failures
    }
    pub(crate) fn close(&mut self) -> Result<()> {
        combine(self.close_drivers())
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        drop(self.close_drivers());
    }
}
pub(crate) struct Operation {
    serial: u64,
    read: bool,
    requested: Root,
    args: Vec<Root>,
}
impl Vm {
    pub(crate) fn cancelled_io_session(&mut self, token: &PendingToken) -> Option<&mut Session> {
        if self.owned_operation.as_ref()?.serial == token.operation_id()
            && matches!(
                token.state(),
                crate::PendingState::TimedOut
                    | crate::PendingState::Cancelled
                    | crate::PendingState::Abandoned
            )
        {
            self.owned_channels.as_mut()
        } else {
            None
        }
    }
    pub(crate) fn acquire_owned_channels(&mut self) -> Result<()> {
        if self.owned_channels.is_none() {
            if let Some(host) = &self.host_io {
                if let Some(owned) = host.owned_channels() {
                    self.owned_channels = Some(owned.acquire()?);
                }
            }
        }
        Ok(())
    }
    pub(crate) fn close_owned_channels(&mut self) -> Result<()> {
        self.owned_requested = None;
        self.owned_operation = None;
        self.owned_channels
            .take()
            .map_or(Ok(()), |mut session| session.close())
    }
    pub(crate) fn note_owned_port(&mut self, requested: &Value) -> Result<()> {
        if self.owned_channels.is_some() {
            let same_backing = self.owned_requested.as_ref().is_some_and(|previous| {
                self.roots
                    .get(previous)
                    .ok()
                    .and_then(|value| crate::ports::port(self, &value).ok())
                    .is_some_and(|port| port.backing.as_ref() == Some(requested))
            });
            if !same_backing {
                self.owned_requested = Some(self.roots.keep(requested.clone())?);
            }
        }
        Ok(())
    }
    pub(crate) fn owned_call(&mut self, name: &str, args: &[Value]) -> Result<Action> {
        if args.len() != 3 {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Owned stream callback arity",
            ));
        }
        self.cancellation.check()?;
        self.charge(1)?;
        let read = name == "%owned-read";
        let requested = self
            .owned_requested
            .clone()
            .ok_or_else(|| io_error("Missing requested port"))?;
        let value = self.roots.get(&requested)?;
        let port = crate::ports::port(self, &value)?;
        let raw = port
            .backing
            .as_ref()
            .map(|raw| crate::ports::port(self, raw))
            .transpose()?
            .unwrap_or(port);
        let session = self
            .owned_channels
            .as_ref()
            .ok_or_else(|| io_error("Owned session is closed"))?;
        let channel = match raw.host {
            Some(0) => session.channels.input.clone(),
            Some(1) => session.channels.output.clone(),
            Some(2) => session.channels.error.clone(),
            _ => return Err(io_error("Missing stream channel")),
        };
        let timeout = session.timeout;
        let start = self.number(&args[1])?.as_index(1024)?;
        let count = self.number(&args[2])?.as_index(1024)?;
        if let Some(budget) = &self.heap.budget {
            budget.allocate(count as u64)?;
        }
        let buffer = match self.heap.get(&args[0])? {
            Object::Bytevector(bytes, true)
                if start <= bytes.len() && count <= bytes.len() - start =>
            {
                &bytes[start..start + count]
            }
            _ => return Err(io_error("Invalid owned stream buffer")),
        };
        if !read
            && count
                > self
                    .limits
                    .output_bytes
                    .saturating_sub(self.host_output_bytes)
        {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Output limit exceeded",
            ));
        }
        let output: Option<IoBytes> = if read {
            None
        } else {
            Some(IoBytes::try_from_slice(buffer)?)
        };
        self.operation_serial = self.operation_serial.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Operation identity exhausted")
        })?;
        let token = PendingToken::new(
            timeout,
            self.clock.clone(),
            self.operation_serial,
            self.operation_identity.clone(),
            None,
            || Ok(()),
            || Ok(()),
        )?;
        let completion_token = token.clone();
        let completion: IoCompletion = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(
            move |reply: HostIoResult<IoReply>| {
                let result = reply
                    .map_err(|cause| {
                        let mut error = io_error("Owned channel callback failed");
                        error.set_boxed_cause(cause);
                        error
                    })
                    .and_then(|reply| match reply {
                        IoReply::Read(None) if read => Ok(Datum::Boolean(false)),
                        IoReply::Read(Some(bytes)) if read && bytes.len() <= 1 => {
                            Ok(Datum::Bytevector(bytes))
                        }
                        IoReply::Written(n) if !read && n <= count => {
                            Ok(Datum::Number(Number::integer(n as i64)))
                        }
                        _ => Err(io_error("Invalid channel completion count or direction")),
                    });
                match result {
                    Ok(datum) => {
                        let _ = completion_token.succeed(vec![datum]);
                    }
                    Err(error) => {
                        completion_token.fail(error);
                    }
                }
            },
        )
        .map_err(|_| Error::allocation_failed("Owned channel completion allocation failed"))?;
        self.owned_operation = Some(Operation {
            serial: token.operation_id(),
            read,
            requested,
            args: self.roots.keep_many(args.iter().cloned())?,
        });
        self.host_wait = Some(token.clone());
        let _boundary = crate::native::Boundary::enter()?;
        let dispatched = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match output {
            Some(bytes) => channel.write(bytes, completion),
            None => channel.read(1, completion),
        }))
        .map_err(crate::pending::fatal_panic);
        dispatched?;
        if self.in_expansion() {
            return Err(Error::try_message(
                ErrorKind::Unsupported,
                "Asynchronous suspension during expansion is unsupported",
            ));
        }
        Ok(Action::Suspend)
    }
    pub(crate) fn resume_owned(&mut self) -> Result<Option<Bundle>> {
        // Retirement uses the operation identity to close its channels on timeout.
        let result = self.resume_host();
        let operation = self
            .owned_operation
            .take()
            .ok_or_else(|| io_error("Missing owned stream operation"))?;
        let values = match result {
            Ok(values) => values,
            Err(error) if error.kind == ErrorKind::Fatal || error.kind == ErrorKind::Resource => {
                return Err(error);
            }
            Err(mut error) => {
                let port = self.roots.get(&operation.requested)?;
                let mut failure = io_error("Host stream operation failed");
                if let Some(cause) = error.cause.take() {
                    failure.cause = Some(cause);
                } else {
                    failure.set_owned_cause(error);
                }
                // Keep the driver visible even when rooting its condition fails.
                let cause = failure.cause.clone();
                let mut failure = self.attach_io_condition(port, operation.read, failure);
                failure.cause = cause;
                return Err(failure);
            }
        };
        let args = self.roots.get_many(&operation.args)?;
        let value = values
            .first()
            .ok_or_else(|| io_error("Missing channel completion"))?;
        let count = if operation.read {
            if *value == Value::Boolean(false) {
                return Ok(Some(crate::vm::return_bundle([
                    self.num(Number::integer(0))?
                ])?));
            }
            let byte = match self.heap.get(value)? {
                Object::Bytevector(bytes, _) => bytes.first().copied(),
                _ => return Err(io_error("Invalid channel read completion")),
            };
            if let Some(byte) = byte {
                let start = self.number(&args[1])?.as_index(1024)?;
                match self.heap.get(&args[0])? {
                    Object::Bytevector(bytes, true) if start >= bytes.len() => {
                        return Err(io_error("Invalid read buffer offset"));
                    }
                    Object::Bytevector(_, true) => {}
                    _ => return Err(io_error("Retired read buffer")),
                }
                let result = crate::vm::return_bundle([self.num(Number::integer(1))?])?;
                self.heap.set_bytevector_octet(&args[0], start, byte)?;
                return Ok(Some(result));
            }
            None
        } else {
            let n = self.number(value)?.as_index(1024)?;
            self.host_output_bytes = self.host_output_bytes.saturating_add(n);
            Some(n)
        };
        if count.is_none() || count == Some(0) {
            self.owned_requested = Some(operation.requested);
            self.control.pending = Some((
                Value::Primitive(if operation.read {
                    "%owned-read"
                } else {
                    "%owned-write"
                }),
                args,
            ));
            return Ok(None);
        }
        Ok(Some(crate::vm::return_bundle([
            self.num(Number::integer(count.unwrap() as i64))?
        ])?))
    }
}
#[cfg(test)]
mod read_completion_tests {
    use super::*;

    fn queue(vm: &mut Vm, target: Value, offset: usize, reply: Datum) -> Result<()> {
        let token = PendingToken::new(
            Duration::from_secs(10),
            vm.clock.clone(),
            1,
            vm.operation_identity.clone(),
            None,
            || Ok(()),
            || Ok(()),
        )?;
        let offset = vm.num(Number::integer(offset as i64))?;
        let count = vm.num(Number::integer(1))?;
        vm.owned_operation = Some(Operation {
            serial: token.operation_id(),
            read: true,
            requested: vm.roots.keep(Value::Boolean(false))?,
            args: vm.roots.keep_many(vec![target, offset, count])?,
        });
        assert!(token.succeed(vec![reply])?);
        vm.host_wait = Some(token);
        Ok(())
    }

    fn complete(vm: &mut Vm, target: Value, offset: usize, reply: Datum) -> Result<Option<Bundle>> {
        queue(vm, target, offset, reply)?;
        vm.resume_owned()
    }

    #[test]
    fn failed_read_count_allocation_leaves_the_destination_untouched() {
        let limit = Vm::default().heap.live + 64;
        let mut vm = Vm::new(crate::Limits {
            heap_objects: limit,
            ..crate::Limits::default()
        })
        .unwrap();
        let target = vm.heap.alloc(Object::Bytevector(vec![31], true)).unwrap();
        queue(&mut vm, target.clone(), 0, Datum::Bytevector(vec![42])).unwrap();
        // Importing the callback byte consumes the last slot. Returning 1 requires another.
        while vm.heap.live + 1 < limit {
            vm.heap.alloc(Object::Bytevector(Vec::new(), true)).unwrap();
        }
        assert_eq!(vm.resume_owned().unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(vm.heap.live, limit);
        assert_eq!(vm.heap.writable_bytes(&target).unwrap(), &[31]);
    }

    #[test]
    fn received_octet_updates_the_original_storage_at_the_requested_offset() {
        let mut vm = Vm::default();
        let target = vm
            .heap
            .alloc(Object::Bytevector(vec![19; 8192], true))
            .unwrap();
        let alias = target.clone();
        let ptr = vm.heap.writable_bytes(&alias).unwrap().as_ptr();
        let result = complete(&mut vm, target, 1023, Datum::Bytevector(vec![217]))
            .unwrap()
            .unwrap();
        assert_eq!(vm.number_ref(&result[0]).unwrap(), &Number::integer(1));
        let bytes = vm.heap.writable_bytes(&alias).unwrap();
        assert_eq!(bytes.as_ptr(), ptr);
        assert_eq!(bytes[1023], 217);
        assert!(bytes[..1023].iter().chain(&bytes[1024..]).all(|&b| b == 19));
    }

    #[test]
    fn rejected_read_offsets_and_immutable_targets_keep_the_io_error_and_allow_retry() {
        let mut vm = Vm::default();
        let target = vm.heap.alloc(Object::Bytevector(vec![31], true)).unwrap();
        let immutable = vm.heap.alloc(Object::Bytevector(vec![31], false)).unwrap();
        for (value, offset, message) in [
            (target.clone(), 1, "Invalid read buffer offset"),
            (immutable, 0, "Retired read buffer"),
        ] {
            let err = complete(&mut vm, value, offset, Datum::Bytevector(vec![42])).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Io);
            assert_eq!(err.message, message);
            assert_eq!(vm.heap.writable_bytes(&target).unwrap(), &[31]);
        }
        let eof = complete(&mut vm, target.clone(), 0, Datum::Boolean(false))
            .unwrap()
            .unwrap();
        assert_eq!(vm.number_ref(&eof[0]).unwrap(), &Number::integer(0));
        complete(&mut vm, target.clone(), 0, Datum::Bytevector(vec![42]))
            .unwrap()
            .unwrap();
        assert_eq!(vm.heap.writable_bytes(&target).unwrap(), &[42]);
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;

    type CloseHook = Box<dyn FnOnce() -> HostIoResult<()> + Send>;

    #[derive(Default)]
    struct Probe {
        closed: AtomicBool,
        fatal: AtomicBool,
        checks: AtomicUsize,
        closes: AtomicUsize,
        close_hook: Mutex<Option<CloseHook>>,
    }
    impl AsyncByteChannel for Probe {
        fn is_open(&self) -> bool {
            self.checks.fetch_add(1, Ordering::SeqCst);
            assert!(!self.fatal.load(Ordering::SeqCst), "open probe failed");
            !self.closed.load(Ordering::SeqCst)
        }
        fn read(&self, _: usize, _: IoCompletion) {
            unreachable!()
        }
        fn write(&self, _: IoBytes, _: IoCompletion) {
            unreachable!()
        }
        fn close(&self) -> HostIoResult<()> {
            self.closes.fetch_add(1, Ordering::SeqCst);
            let hook = self.close_hook.lock().unwrap().take();
            if let Some(hook) = hook {
                hook()?;
            }
            self.closed.store(true, Ordering::SeqCst);
            Ok(())
        }
    }
    fn factory(input: &Arc<Probe>, output: &Arc<Probe>, error: &Arc<Probe>) -> OwnedChannels {
        let channels = Channels {
            input: input.clone(),
            output: output.clone(),
            error: error.clone(),
        };
        OwnedChannels::new(move || Ok(channels.clone()), Duration::from_secs(2)).unwrap()
    }
    #[test]
    fn aliased_streams_are_closed_once_in_first_appearance_order() {
        for layout in [[0, 0, 0], [0, 0, 1], [0, 1, 0], [0, 1, 1], [0, 1, 2]] {
            let drivers = [Arc::new(Probe::default()), Arc::default(), Arc::default()];
            let host = factory(
                &drivers[layout[0]],
                &drivers[layout[1]],
                &drivers[layout[2]],
            );
            let count = *layout.iter().max().unwrap() + 1;
            for _ in 0..2 {
                let order = Arc::new(Mutex::new(Vec::new()));
                for (id, driver) in drivers.iter().enumerate().take(count) {
                    driver.closed.store(false, Ordering::SeqCst);
                    let order = order.clone();
                    *driver.close_hook.lock().unwrap() = Some(Box::new(move || {
                        order.lock().unwrap().push(id);
                        Ok(())
                    }));
                }
                let mut session = host.acquire().unwrap();
                session.close().unwrap();
                drop(session);
                assert_eq!(*order.lock().unwrap(), (0..count).collect::<Vec<_>>());
            }
            for (id, driver) in drivers.iter().enumerate() {
                let uses = if id < count { 2 } else { 0 };
                assert_eq!(driver.checks.load(Ordering::SeqCst), uses);
                assert_eq!(driver.closes.load(Ordering::SeqCst), uses);
            }
        }
    }
    #[test]
    fn overlapping_session_does_not_probe_or_close_a_foreign_channel() {
        let shared = Arc::new(Probe::default());
        let mut owner = factory(&shared, &shared, &shared).acquire().unwrap();
        shared.fatal.store(true, Ordering::SeqCst);
        let fresh = Arc::new(Probe::default());
        let error = factory(&shared, &fresh, &fresh).acquire().err().unwrap();
        assert_eq!(error.kind, ErrorKind::Io);
        assert_eq!(shared.checks.load(Ordering::SeqCst), 1);
        assert_eq!(shared.closes.load(Ordering::SeqCst), 0);
        assert_eq!(fresh.checks.load(Ordering::SeqCst), 1);
        assert_eq!(fresh.closes.load(Ordering::SeqCst), 1);
        owner.close().unwrap();
        assert_eq!(shared.closes.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn closed_channel_does_not_hide_a_later_host_failure() {
        let closed = Arc::new(Probe::default());
        closed.closed.store(true, Ordering::SeqCst);
        let broken = Arc::new(Probe::default());
        broken.fatal.store(true, Ordering::SeqCst);
        let error = factory(&closed, &broken, &closed).acquire().err().unwrap();
        assert_eq!(error.kind, ErrorKind::Fatal);
        for channel in [closed, broken] {
            assert_eq!(channel.checks.load(Ordering::SeqCst), 1);
            assert_eq!(channel.closes.load(Ordering::SeqCst), 1);
        }
    }

    #[test]
    fn closing_channel_stays_owned_until_its_host_callback_returns() {
        const WAIT: Duration = Duration::from_secs(5);
        for failure in [None, Some(ErrorKind::Io), Some(ErrorKind::Fatal)] {
            let shared = Arc::new(Probe::default());
            let (entered, closing) = mpsc::channel();
            let (release, held) = mpsc::channel();
            *shared.close_hook.lock().unwrap() = Some(Box::new(move || {
                entered.send(()).unwrap();
                held.recv_timeout(WAIT).unwrap();
                match failure {
                    Some(ErrorKind::Io) => Err(std::io::Error::other("close failed").into()),
                    Some(ErrorKind::Fatal) => panic!("fatal close"),
                    _ => Ok(()),
                }
            }));
            let first = factory(&shared, &shared, &shared);
            let owner = std::thread::spawn(move || first.acquire().unwrap().close());
            closing.recv_timeout(WAIT).unwrap();

            let fresh = Arc::new(Probe::default());
            let second = factory(&shared, &fresh, &fresh);
            assert_eq!(second.acquire().err().unwrap().kind, ErrorKind::Io);
            assert_eq!(shared.checks.load(Ordering::SeqCst), 1);
            assert_eq!(shared.closes.load(Ordering::SeqCst), 1);
            assert_eq!(fresh.checks.load(Ordering::SeqCst), 1);
            assert_eq!(fresh.closes.load(Ordering::SeqCst), 1);

            release.send(()).unwrap();
            assert_eq!(owner.join().unwrap().err().map(|e| e.kind), failure);
            let next = factory(&shared, &shared, &shared).acquire();
            if failure.is_some() {
                next.unwrap().close().unwrap();
            } else {
                assert_eq!(next.err().unwrap().kind, ErrorKind::Io);
            }
            assert_eq!(shared.checks.load(Ordering::SeqCst), 2);
            assert_eq!(shared.closes.load(Ordering::SeqCst), 2);
        }
    }
}
