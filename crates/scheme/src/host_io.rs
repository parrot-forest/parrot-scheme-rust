use crate::{
    Error, ErrorKind, Result, Vm,
    heap::{Object, Value},
};
use alloc::{boxed::Box, sync::Arc, vec::Vec};

#[derive(Clone, Copy, Default)]
pub(crate) struct CaptureTail {
    bytes: [u8; 3],
    len: usize,
}

#[derive(Clone, Copy)]
struct CaptureInput<'a> {
    prefix: &'a [u8],
    incoming: &'a [u8],
}

impl CaptureInput<'_> {
    fn next_scalar(&mut self, finish: bool) -> Option<char> {
        if self.prefix.is_empty() {
            let (scalar, used) = crate::utf8_capture::next(self.incoming, finish)?;
            self.incoming = &self.incoming[used..];
            return Some(scalar);
        }
        // 跨写入边界的一个标量最多需要四字节。
        let mut joined = [0; 4];
        let prefix = self.prefix.len();
        let extra = self.incoming.len().min(4 - prefix);
        joined[..prefix].copy_from_slice(self.prefix);
        joined[prefix..prefix + extra].copy_from_slice(&self.incoming[..extra]);
        let (scalar, used) = crate::utf8_capture::next(&joined[..prefix + extra], finish)?;
        self.prefix = &self.prefix[used.min(prefix)..];
        self.incoming = &self.incoming[used.saturating_sub(prefix)..];
        Some(scalar)
    }

    fn tail(self) -> CaptureTail {
        let len = self.prefix.len() + self.incoming.len();
        let mut tail = CaptureTail {
            len,
            ..Default::default()
        };
        tail.bytes[..self.prefix.len()].copy_from_slice(self.prefix);
        tail.bytes[self.prefix.len()..len].copy_from_slice(self.incoming);
        tail
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostStream {
    Output,
    Error,
}
pub type HostIoResult<T> = core::result::Result<T, Box<dyn core::error::Error + Send + Sync>>;

/// 标准端口借用这些流。关闭 Scheme 端口不会关闭宿主流。
pub trait HostIo: Send + Sync {
    /// 宿主创建执行环境时选用的默认文本行尾。
    fn line_separator(&self) -> &str {
        crate::HOST_LINE_SEPARATOR
    }
    #[cfg(feature = "std")]
    fn owned_channels(&self) -> Option<&crate::OwnedChannels> {
        None
    }
    fn read(&self, buffer: &mut [u8]) -> HostIoResult<usize>;
    fn write(&self, stream: HostStream, bytes: &[u8]) -> HostIoResult<()>;
    fn flush(&self, stream: HostStream) -> HostIoResult<()>;
    /// 同一宿主对象内相同标识表示输出流别名，求值结束时只刷新一次。
    fn channel_identity(&self, stream: HostStream) -> u64 {
        match stream {
            HostStream::Output => 0,
            HostStream::Error => 1,
        }
    }
}
#[derive(Clone)]
pub(crate) enum HostStreams {
    External(Arc<dyn HostIo>),
    Inspection(triomphe::Arc<crate::compilation_inspector::Collector>),
}

impl core::ops::Deref for HostStreams {
    type Target = dyn HostIo;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::External(host) => &**host,
            Self::Inspection(collector) => &**collector,
        }
    }
}

/// 宿主输入只能读取一次。在端口及解码器更新成功前保留已读取的字节和临时 EOF。
#[derive(Default)]
pub(crate) struct HostInput {
    pub(crate) bytes: alloc::collections::VecDeque<u8>,
    pub(crate) eof: bool,
}

impl HostInput {
    pub(crate) fn commit(&mut self, consumed: usize) {
        let bytes = consumed.min(self.bytes.len());
        self.bytes.drain(..bytes);
        if consumed > bytes {
            self.eof = false;
        }
        if self.bytes.is_empty() && self.bytes.capacity() > 4096 {
            self.bytes = alloc::collections::VecDeque::new();
        }
    }
}

impl Vm {
    pub fn set_host_io(&mut self, host: Option<Arc<dyn HostIo>>) -> Result<()> {
        if self.is_running() {
            return Err(Error::try_message(
                ErrorKind::State,
                "Cannot change host streams while running",
            ));
        }
        self.replace_host_streams(host.map(HostStreams::External));
        Ok(())
    }
    pub(crate) fn replace_host_streams(&mut self, host: Option<HostStreams>) {
        let same = match (&self.host_io, &host) {
            (Some(HostStreams::External(a)), Some(HostStreams::External(b))) => Arc::ptr_eq(a, b),
            (Some(HostStreams::Inspection(a)), Some(HostStreams::Inspection(b))) => {
                triomphe::Arc::ptr_eq(a, b)
            }
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.host_input = HostInput::default();
            self.interaction_input = None;
        }
        self.host_io = host;
    }

    pub(crate) fn host_failure(
        &mut self,
        port: Value,
        read: bool,
        cause: Box<dyn core::error::Error + Send + Sync>,
    ) -> Error {
        if cause.is::<crate::compilation_inspector::OutputCancelled>() {
            return Error::try_message(ErrorKind::Cancelled, "Evaluation cancelled");
        }
        if cause.is::<crate::compilation_inspector::OutputAllocationFailure>() {
            // CompilationInspector returns the original error stored by its collector.
            return Error::allocation_failed("Inspection output allocation failed");
        }
        let mut error = Error::try_message(ErrorKind::Io, "Host stream operation failed");
        error.set_boxed_cause(cause);
        self.attach_io_condition(port, read, error)
    }

    pub(crate) fn attach_io_condition(
        &mut self,
        port: Value,
        read: bool,
        mut error: Error,
    ) -> Error {
        let condition = (|| {
            let port = self.condition("&i/o-port", crate::vm::return_bundle([port])?)?;
            let operation =
                self.condition(if read { "&i/o-read" } else { "&i/o-write" }, Vec::new())?;
            self.heap.alloc(Object::Condition(crate::vm::return_bundle([
                port, operation,
            ])?))
        })();
        if let Ok(condition) = condition {
            match self.roots.keep_condition(condition) {
                Ok(condition) => error.condition = Some(condition),
                Err(cleanup) => return cleanup.with_cleanup(error),
            }
        }
        error
    }
    pub(crate) fn host_write(
        &mut self,
        port: Value,
        stream: HostStream,
        bytes: &[u8],
    ) -> Result<()> {
        self.cancellation.check()?;
        let total = self.host_output_bytes.saturating_add(bytes.len());
        if total > self.limits.output_bytes {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Output limit exceeded",
            ));
        }
        if let Some(host) = self.host_io.clone() {
            self.host_output_bytes = total;
            for byte in bytes {
                self.cancellation.check()?;
                if let Err(cause) = host.write(stream, core::slice::from_ref(byte)) {
                    return Err(self.host_failure(port, false, cause));
                }
                if let Err(cause) = host.flush(stream) {
                    return Err(self.host_failure(port, false, cause));
                }
            }
        } else {
            let index = usize::from(stream == HostStream::Error);
            self.decode_capture(index, bytes, false)?;
            self.host_output_bytes = total;
            return Ok(());
        }
        self.cancellation.check()
    }
    fn decode_capture(&mut self, index: usize, bytes: &[u8], finish: bool) -> Result<()> {
        let old = self.capture_bytes[index];
        if bytes.is_empty() && old.len == 0 {
            return Ok(());
        }
        if !finish {
            self.charge_work(bytes.len() as u64)?;
        }
        let input = CaptureInput {
            prefix: &old.bytes[..old.len],
            incoming: bytes,
        };
        let mut scan = input;
        let mut decoded = 0usize;
        let mut scalars = 0usize;
        while let Some(ch) = scan.next_scalar(finish) {
            if !finish && scalars % 256 == 0 {
                self.cancellation.check()?;
            }
            decoded = decoded
                .checked_add(ch.len_utf8())
                .ok_or_else(|| Error::try_message(ErrorKind::Resource, "Output limit exceeded"))?;
            scalars += 1;
        }
        let tail = scan.tail();
        let output = if index == 0 {
            &mut self.output
        } else {
            &mut self.error_output
        };
        if index == 0 && decoded > self.limits.output_bytes.saturating_sub(output.len()) {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Output limit exceeded",
            ));
        }
        // 未完成的前缀预留替换字符空间，结束流时即使额度耗尽也可刷新。
        let reserve = decoded
            .checked_add(if tail.len == 0 { 0 } else { 3 })
            .ok_or_else(|| Error::try_message(ErrorKind::Resource, "Capture size overflow"))?;
        if let Some(budget) = &self.heap.budget {
            let charge = reserve.saturating_sub(if old.len == 0 { 0 } else { 3 });
            if charge != 0 {
                budget.allocate(charge as u64)?;
            }
        }
        output
            .try_reserve(reserve)
            .map_err(|_| Error::allocation_failed("Capture output allocation failed"))?;
        let start = output.len();
        let mut cursor = input;
        let mut n = 0usize;
        while let Some(ch) = cursor.next_scalar(finish) {
            if !finish && n % 256 == 0 {
                if let Err(error) = self.cancellation.check() {
                    output.truncate(start);
                    return Err(error);
                }
            }
            output.push(ch);
            n += 1;
        }
        self.capture_bytes[index] = tail;
        Ok(())
    }
    pub(crate) fn finish_host_io(&mut self) -> Result<()> {
        if self.in_expansion() && !self.expansion_retired {
            return Ok(());
        }
        if self.host_finished {
            return Ok(());
        }
        self.host_finished = true;
        #[cfg(feature = "std")]
        if self.owned_channels.is_some() {
            return if !self.in_expansion() && !self.interactive {
                self.close_owned_channels()
            } else {
                Ok(())
            };
        }
        self.decode_capture(0, &[], true)?;
        self.decode_capture(1, &[], true)?;
        let Some(host) = self.host_io.clone() else {
            return Ok(());
        };
        let mut first: Option<Error> = None;
        let mut flushed = None;
        for stream in [HostStream::Output, HostStream::Error] {
            let identity = host.channel_identity(stream);
            if flushed == Some(identity) {
                continue;
            }
            flushed = Some(identity);
            if let Err(cause) = host.flush(stream) {
                let index = if stream == HostStream::Output { 1 } else { 2 };
                let port = self
                    .current_ports
                    .get(index)
                    .cloned()
                    .unwrap_or(Value::Unspecified);
                let error = self.host_failure(port, false, cause);
                match &mut first {
                    Some(first) => first.suppress(error),
                    None => first = Some(error),
                }
            }
        }
        first.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod capture_admission_tests {
    use super::*;
    use crate::{Cancellation, ResourceLimits, resources::ResourceBudget};

    fn limit(vm: &mut Vm, bytes: u64, work: u64) {
        vm.heap.budget = Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: bytes,
                source_bytes: 0,
                snapshot_bytes: 0,
                work_units: work,
            })
            .unwrap(),
        );
    }

    #[test]
    fn capture_rejects_work_and_allocation_before_publishing_bytes() {
        for stream in [HostStream::Output, HostStream::Error] {
            for (allocation, work) in [(8, 1 << 20), (1 << 20, 8)] {
                let mut vm = Vm::default();
                limit(&mut vm, allocation, work);
                let result = vm.host_write(Value::Nil, stream, &[b'x'; 512]);
                assert!(matches!(result,Err(e) if e.kind==ErrorKind::Resource));
                assert_eq!(vm.host_output_bytes, 0);
                assert!(vm.captured_output().is_empty() && vm.error_output.is_empty());
                vm.heap.budget = None;
                vm.host_write(Value::Nil, stream, b"ok").unwrap();
                assert_eq!(vm.host_output_bytes, 2);
            }
        }
    }

    #[test]
    fn decoded_size_failure_preserves_pending_scalar_and_raw_quota() {
        let mut vm = Vm::default();
        vm.limits.output_bytes = 3;
        vm.host_write(Value::Nil, HostStream::Output, &[0xe2])
            .unwrap();
        let err = vm
            .host_write(Value::Nil, HostStream::Output, &[0xff])
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Resource);
        assert_eq!(vm.host_output_bytes, 1);
        assert!(vm.captured_output().is_empty());
        vm.host_write(Value::Nil, HostStream::Output, &[0x82, 0xac])
            .unwrap();
        assert_eq!(vm.captured_output(), "€");
        assert_eq!(vm.host_output_bytes, 3);
    }

    #[test]
    fn cancelled_capture_keeps_both_channels_and_pending_input() {
        let mut vm = Vm::default();
        vm.host_write(Value::Nil, HostStream::Output, b"old")
            .unwrap();
        vm.host_write(Value::Nil, HostStream::Error, &[0xf0, 0x9f])
            .unwrap();
        vm.cancellation = Cancellation::after_polls(4).0;
        let result = vm.host_write(Value::Nil, HostStream::Error, &[b'a'; 8192]);
        assert!(matches!(result,Err(e) if e.kind==ErrorKind::Cancelled));
        assert_eq!(vm.host_output_bytes, 5);
        assert_eq!(vm.captured_output(), "old");
        assert!(vm.error_output.is_empty());
        vm.cancellation = Cancellation::default();
        vm.host_write(Value::Nil, HostStream::Error, &[0x98, 0x80])
            .unwrap();
        assert_eq!(vm.error_output, "😀");
    }

    #[test]
    fn cancelled_copy_rolls_back_appended_text_and_resumes_both_channels() {
        use core::sync::atomic::Ordering;

        let bytes = [b'x'; 1024];
        for stream in [HostStream::Output, HostStream::Error] {
            let prepared = || {
                let mut vm = Vm::default();
                vm.host_write(Value::Nil, HostStream::Output, b"out")
                    .unwrap();
                vm.host_write(Value::Nil, HostStream::Error, b"err")
                    .unwrap();
                vm.host_write(Value::Nil, stream, &[0xf0, 0x9f]).unwrap();
                vm
            };
            let mut control = prepared();
            let (cancel, polls) = Cancellation::after_polls(usize::MAX);
            control.cancellation = cancel;
            control.host_write(Value::Nil, stream, &bytes).unwrap();
            // 最后一个轮询发生在复制阶段，先前批次的字符已经追加。
            let last = polls.0.load(Ordering::SeqCst);
            assert!(last > 4);
            let mut vm = prepared();
            vm.cancellation = Cancellation::after_polls(last).0;
            let error = vm.host_write(Value::Nil, stream, &bytes).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Cancelled);
            assert_eq!(vm.captured_output(), "out");
            assert_eq!(vm.error_output, "err");
            assert_eq!(vm.host_output_bytes, 8);
            vm.cancellation = Cancellation::default();
            vm.host_write(Value::Nil, stream, &[0x98, 0x80]).unwrap();
            let (out, err) = match stream {
                HostStream::Output => ("out😀", "err"),
                HostStream::Error => ("out", "err😀"),
            };
            assert_eq!(vm.captured_output(), out);
            assert_eq!(vm.error_output, err);
            assert_eq!(vm.host_output_bytes, 10);
        }
    }

    #[test]
    fn finishing_pending_utf8_needs_no_further_language_quota() {
        let mut vm = Vm::default();
        vm.host_finished = false;
        vm.host_write(Value::Nil, HostStream::Output, &[0xe2])
            .unwrap();
        vm.host_write(Value::Nil, HostStream::Error, &[0xf0, 0x9f])
            .unwrap();
        limit(&mut vm, 1, 1);
        let budget = vm.heap.budget.as_ref().unwrap();
        budget.reserve(1, 0, 0, 1).unwrap();
        vm.finish_host_io().unwrap();
        vm.finish_host_io().unwrap();
        assert_eq!(vm.captured_output(), "�");
        assert_eq!(vm.error_output, "�");
    }
}
