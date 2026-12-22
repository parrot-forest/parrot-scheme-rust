pub(crate) mod admission_retirement;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod bytecode_objects_probe;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod collection_snapshot_probe;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod condition_temporary_probe;
pub(crate) mod construction;
pub(crate) mod dynamic_successor;
#[cfg(feature = "test-support")]
pub(crate) mod dynamic_successor_probe;
pub(crate) mod dynamic_update;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod environment_publication_probe;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod environment_temporary_probe;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod invoke_inputs;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod invoke_successors;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod library_state_probe;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod numeric_operand_probe;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod record_temporary_probe;
#[cfg(test)]
mod dynamic_priority_baseline {
    use super::*;
    #[test]
    fn dynamic_priority_preserves_handler_update_error_before_frame_rejection() {
        for kind in 0..3 {
            let mut vm = Vm::new(Limits {
                heap_bytes: 16 << 20,
                ..Default::default()
            })
            .unwrap();
            vm.start("42").unwrap();
            vm.drain_execution_retirement(None).unwrap();
            vm.control.frames = vec![Frame::WindExit(Dynamic {
                id: 10,
                kind: DynamicKind::Wind {
                    before: Value::Primitive("values"),
                    after: Value::Primitive("values"),
                    handlers: (0..4096)
                        .map(|id| Dynamic {
                            id,
                            kind: DynamicKind::Handler(Value::Primitive("values")),
                        })
                        .collect(),
                },
            })];
            vm.control.dynamic = vec![Dynamic {
                id: 10,
                kind: DynamicKind::Wind {
                    before: Value::Primitive("values"),
                    after: Value::Primitive("values"),
                    handlers: Vec::new(),
                },
            }];
            vm.control.result = Some(vec![Value::Boolean(true)]);
            vm.control.delivery_pending = true;
            vm.limits.frames = 0;
            let mut limits = crate::ResourceLimits::default();
            if kind == 0 {
                limits.work_units = 1;
            }
            if kind == 1 {
                limits.allocation_bytes = 1;
                limits.source_bytes = 0;
                limits.snapshot_bytes = 0;
            }
            vm.attach_budget(Some(crate::resources::ResourceBudget::new(limits).unwrap()));
            let mut failure = None;
            for _ in 0..10000 {
                match vm.run_slice(1) {
                    Err(error) => {
                        failure = Some(error);
                        break;
                    }
                    Ok(RunState::Yielded) => {}
                    _ => panic!("expected a resource failure"),
                }
            }
            let error = failure.expect("error was never delivered");
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!(
                error.message,
                [
                    "Work budget exhausted",
                    "Allocation budget exhausted",
                    "Frame limit exceeded"
                ][kind]
            );
            vm.attach_budget(None);
            vm.limits.frames = Limits::default().frames;
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }
}
#[cfg(test)]
mod probe_contract_tests;
#[cfg(feature = "test-support")]
pub(crate) mod return_locals_probe;
#[cfg(test)]
mod return_locals_tests;
#[cfg(test)]
mod admission_baseline {
    use super::*;
    #[test]
    fn admission_rejection_keeps_large_frame_until_maintenance() {
        let mut vm = Vm::new(Default::default()).unwrap();
        vm.drain_execution_retirement(None).unwrap();
        let marker = triomphe::Arc::<str>::from("rejected-frame");
        let frame = Frame::Preserve(vec![Value::Symbol(marker.clone().into()); 4096]);
        vm.limits.frames = 0;
        let refs = triomphe::Arc::strong_count(&marker);
        let error = vm.push_frame(frame).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(error.message, "Frame limit exceeded");
        assert_eq!(triomphe::Arc::strong_count(&marker), refs);
        vm.drain_execution_retirement(None).unwrap();
        assert_eq!(triomphe::Arc::strong_count(&marker), 1);
    }
}
use crate::{
    Datum, Error, ErrorKind, Number, Result,
    compiler::{self, Function, Op},
    env_bindings::EnvBindings,
    heap::{Heap, Object, Value},
    primitives, read,
};
#[cfg(test)]
use alloc::format;
#[cfg(any(test, feature = "test-support"))]
use alloc::vec;
use alloc::{boxed::Box, collections::BTreeMap, string::String, vec::Vec};
#[path = "code_gc.rs"]
mod code_gc;
#[path = "debug.rs"]
mod debug;
#[path = "export_datum.rs"]
mod export_datum;
pub(crate) use export_datum::UncaughtMessage;
mod collection;
mod control_state;
mod debug_retirement;
mod execution_retirement;
pub(crate) mod list_spine;
#[path = "printer.rs"]
mod printer;
pub(crate) mod reset_retirement;
pub(crate) mod retirement;
pub(crate) mod root_trace;
mod snapshot;
#[cfg(test)]
mod strip_retire_tests;
use core::{num::NonZeroUsize, task::Poll};
pub use debug::{
    DebugBindings, DebugEvent, DebugFrame, DebugMode, DebugSnapshot, DebugTrace, Debugger,
};

/// 按步读取一次提交。宿主持有此对象时独占 VM，丢弃对象即可放弃尚未编译的输入。
#[must_use]
pub struct Submission<'a> {
    vm: &'a mut Vm,
    reader: crate::DatumReader,
    forms: Vec<crate::LocatedDatum>,
    state: SubmissionState,
}

enum SubmissionState {
    Reading,
    Ready,
    Failed,
}

impl Submission<'_> {
    /// 在所有顶层表达式之间共享语法循环预算。Ready 表示输入已读完。
    pub fn read_slice(&mut self, steps: NonZeroUsize) -> Result<Poll<()>> {
        match self.state {
            SubmissionState::Ready => return Ok(Poll::Ready(())),
            SubmissionState::Failed => {
                return Err(Error::try_message(ErrorKind::State, "Submission failed"));
            }
            SubmissionState::Reading => {}
        }
        if self.vm.deferred_collection {
            let token = self.vm.cancellation.clone();
            if let Err(error) = self.vm.collection_slice(steps, Some(&token)) {
                self.state = SubmissionState::Failed;
                return Err(self.vm.locate_error(error));
            }
            // 本次额度已用于维护；源码读取从下一次调用开始。
            return Ok(Poll::Pending);
        }
        match self.reader.read_forms(&mut self.forms, steps, true) {
            Ok(Poll::Pending) => Ok(Poll::Pending),
            Ok(Poll::Ready(())) => {
                self.state = SubmissionState::Ready;
                Ok(Poll::Ready(()))
            }
            Err(error) => {
                self.state = SubmissionState::Failed;
                Err(self.vm.locate_error(error))
            }
        }
    }

    /// 放弃本次提交，按节点释放已读取的表达式和解析工作区。Pending 后继续调用。
    /// 第一次调用即终止读取与启动；Ready 后可丢弃句柄并重用 VM。
    /// 直接丢弃句柄仍会同步释放剩余内容。每次定位待释放的叶子取决于当前树深度。
    pub fn discard_slice(&mut self, steps: NonZeroUsize) -> Poll<()> {
        self.state = SubmissionState::Failed;
        self.reader.retire_forms(&mut self.forms, steps)
    }

    /// 读完剩余输入，同步编译并启动 VM。随后由宿主调用 Vm::run_slice 执行。
    pub fn start(self) -> Result<()> {
        // Pass a pinned reference so the synchronous driver does not take
        // another stack-sized copy of the compiler future during bootstrap.
        let submission = core::pin::pin!(self.start_cooperatively(NonZeroUsize::MAX));
        crate::arithmetic_slice::finish(submission)
    }

    /// 在驱动 future 的线程读取源码并启动 VM。每批读取步骤和编译输入遍历
    /// 达到 steps 时唤醒调用方并让出。顶层 body 展开与生成按表单分片，单个宏调用、
    /// 嵌套表达式和单条复杂指令的处理仍可同步执行。验证和安装按步让出。
    /// 等待期间可以丢弃 future 并重用 VM，已计入的资源费用保留。
    pub async fn start_cooperatively(mut self, steps: NonZeroUsize) -> Result<()> {
        while self.read_slice(steps)?.is_pending() {
            compiler::yield_to_host().await;
        }
        let result = match self.vm.cancellation.check() {
            Ok(()) => self.vm.start_forms(self.forms, steps).await,
            Err(error) => Err(error),
        };
        result.map_err(|error| self.vm.locate_error(error))
    }
}

// 无论宿主轮询完成还是中途释放 future，已发生的展开输出都归还原 VM。
struct CompilationCapture<'a> {
    expansion: &'a mut compiler::Expansion,
    output: &'a mut String,
    error_output: &'a mut String,
    limit: usize,
    close_on_drop: bool,
}
impl Drop for CompilationCapture<'_> {
    fn drop(&mut self) {
        core::mem::swap(self.output, &mut self.expansion.output);
        core::mem::swap(self.error_output, &mut self.expansion.error_output);
        if self.close_on_drop {
            let _ = self
                .expansion
                .close_into(self.output, self.error_output, self.limit);
        }
    }
}

/// 资源上限不改变语言数值或控制语义；超限返回 resource。
#[derive(Clone, Debug)]
pub struct Limits {
    pub resources: crate::ResourceLimits,
    pub source_bytes: usize,
    pub syntax_depth: usize,
    pub syntax_nodes: usize,
    pub number_bits: u64,
    pub code_instructions: usize,
    pub heap_objects: usize,
    pub heap_bytes: usize,
    pub frames: usize,
    pub stack_values: usize,
    pub instructions: u64,
    pub output_bytes: usize,
    pub gc_interval: usize,
}
impl Limits {
    pub(crate) fn exact_bits(&self) -> u64 {
        self.number_bits
            .min((self.resources.allocation_bytes.min(i32::MAX as u64 / 8)) * 8)
    }
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            resources: crate::ResourceLimits::default(),
            source_bytes: 1 << 20,
            syntax_depth: 128,
            syntax_nodes: 100_000,
            number_bits: (i32::MAX as u64 / 8) * 8,
            code_instructions: 1_000_000,
            // Leave space for a million-pair list, its input vector and its handler.
            heap_objects: 1_100_000,
            heap_bytes: 512 << 20,
            frames: usize::MAX,
            stack_values: usize::MAX,
            instructions: 100_000_000,
            output_bytes: 1 << 20,
            gc_interval: 1024,
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Statistics {
    pub instructions: u64,
    pub max_frames: usize,
    pub max_stack: usize,
    pub collections: usize,
    pub heap_objects: usize,
    pub heap_bytes: usize,
    pub code_functions: usize,
    pub code_instructions: usize,
    pub code_slots: usize,
}
#[derive(Clone, Debug)]
pub struct Evaluation {
    pub resources: crate::ResourceUsage,
    /// 缓存的结果摘要；无法外部表示的循环对象使用调试预览。
    /// 文本输出应使用 printed_values，以保留对应的打印错误。
    pub values: Vec<String>,
    // 只在打印失败时分配头部，保持公开RunState的栈内尺寸。
    #[allow(clippy::box_collection)]
    print_failures: Option<Box<Vec<(usize, Error)>>>,
    /// 包括 unspecified 在内的原始多值结果，持有期间自动保活。
    pub objects: Vec<crate::Root>,
    pub output: String,
    pub error_output: String,
    pub exit_status: Option<i32>,
    pub statistics: Statistics,
}
impl Evaluation {
    /// 尝试复制宿主可见的完整结果。已导出的对象保持身份。
    /// 存储不足时返回资源错误，调用方可在释放内存后重试。
    pub fn try_clone(&self) -> Result<Self> {
        let storage = || Error::allocation_failed("Result snapshot allocation failed");
        let mut values = Vec::new();
        values
            .try_reserve_exact(self.values.len())
            .map_err(|_| storage())?;
        for value in &self.values {
            values.push(Vm::copy_result_output(value)?);
        }
        let print_failures = match &self.print_failures {
            Some(errors) => {
                let mut copy = Vec::new();
                copy.try_reserve_exact(errors.len())
                    .map_err(|_| storage())?;
                for (index, error) in errors.iter() {
                    copy.push((*index, error.try_diagnostic_copy().ok_or_else(storage)?));
                }
                Some(
                    <Box<_> as fallible_collections::FallibleBox<_>>::try_new(copy)
                        .map_err(|_| storage())?,
                )
            }
            None => None,
        };
        let mut objects = Vec::new();
        objects
            .try_reserve_exact(self.objects.len())
            .map_err(|_| storage())?;
        objects.extend_from_slice(&self.objects);
        Ok(Self {
            values,
            print_failures,
            objects,
            resources: self.resources,
            output: Vm::copy_result_output(&self.output)?,
            error_output: Vm::copy_result_output(&self.error_output)?,
            exit_status: self.exit_status,
            statistics: self.statistics.clone(),
        })
    }

    /// 依次请求结果的外部表示，不将打印失败变成求值失败。
    pub fn printed_values(&self) -> impl Iterator<Item = Result<&str>> {
        self.values.iter().enumerate().map(|(index, value)| {
            if let Some(errors) = &self.print_failures {
                if let Ok(i) = errors.binary_search_by_key(&index, |(failed, _)| *failed) {
                    return Err(errors[i].1.diagnostic_copy());
                }
            }
            Ok(value.as_str())
        })
    }
}
#[derive(Clone, Debug)]
// 裸机完成结果保留内联，避免每次返回都必须再申请一个Box。
#[cfg_attr(
    not(feature = "std"),
    allow(
        clippy::large_enum_variant,
        reason = "Keep completion inline without a mandatory heap allocation"
    )
)]
pub enum RunState {
    Yielded,
    #[cfg(feature = "std")]
    Waiting {
        remaining: core::time::Duration,
    },
    Complete(Evaluation),
}

pub(crate) type Bundle = Vec<Value>;

pub(crate) fn return_bundle<const N: usize>(values: [Value; N]) -> Result<Bundle> {
    let mut result = Bundle::new();
    result
        .try_reserve_exact(N)
        .map_err(|_| Error::allocation_failed("Return values allocation failed"))?;
    result.extend(values);
    Ok(result)
}
#[derive(Clone, Debug)]
pub(crate) enum DynamicKind {
    Wind {
        before: Value,
        after: Value,
        handlers: Vec<Dynamic>,
    },
    Handler(Value),
}
#[derive(Clone, Debug)]
pub(crate) struct Dynamic {
    id: u64,
    kind: DynamicKind,
}
impl Dynamic {
    fn logical_bytes(&self) -> usize {
        48usize.saturating_add(match &self.kind {
            DynamicKind::Wind { handlers, .. } => handlers.iter().fold(0usize, |bytes, handler| {
                bytes.saturating_add(handler.logical_bytes())
            }),
            DynamicKind::Handler(_) => 0,
        })
    }
    fn owned_bytes(&self) -> usize {
        match &self.kind {
            DynamicKind::Wind { handlers, .. } => handlers.iter().fold(
                handlers
                    .capacity()
                    .saturating_mul(core::mem::size_of::<Dynamic>()),
                |bytes, handler| bytes.saturating_add(handler.owned_bytes()),
            ),
            DynamicKind::Handler(_) => 0,
        }
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Continuation {
    frames: Vec<Frame>,
    dynamic: Vec<Dynamic>,
    activation: u64,
}
#[derive(Debug)]
enum Callable {
    Closure { function: usize, env: Value },
    Native(crate::records::Native),
    Continuation(Continuation),
}
struct Activation {
    continuation: Continuation,
    pending: Option<(Value, Bundle)>,
    pending_successor: bool,
    result: Option<Bundle>,
    delivery_pending: bool,
    exit_status: Option<i32>,
    statistics: Statistics,
    cancelled: bool,
}
impl Continuation {
    #[cfg(test)]
    pub(crate) fn code_roots(
        &self,
        out: &mut impl crate::gc_work::TraceSink<usize>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        root_trace::continuation_code(self, out, scan)
    }
    pub fn logical_bytes(&self) -> usize {
        Self::snapshot_bytes(&self.frames, &self.dynamic)
    }
    fn snapshot_bytes(frames: &[Frame], dynamic: &[Dynamic]) -> usize {
        let bytes = frames.iter().fold(48usize, |bytes, frame| {
            bytes.saturating_add(frame.logical_bytes())
        });
        dynamic.iter().fold(bytes, |bytes, context| {
            bytes.saturating_add(context.logical_bytes())
        })
    }
    pub fn roots(
        &self,
        out: &mut impl crate::gc_work::TraceSink<Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        root_trace::continuation(self, out, scan)
    }
    pub fn bytes(&self) -> usize {
        let bytes = self
            .frames
            .iter()
            .fold(0usize, |bytes, frame| bytes.saturating_add(frame.bytes()));
        self.dynamic.iter().fold(
            bytes.saturating_add(
                self.dynamic
                    .capacity()
                    .saturating_mul(core::mem::size_of::<Dynamic>()),
            ),
            |bytes, context| bytes.saturating_add(context.owned_bytes()),
        )
    }
}
#[derive(Clone, Debug)]
pub(crate) enum Frame {
    Code {
        function: usize,
        ip: usize,
        env: Value,
        stack: Vec<Bundle>,
    },
    Receiver(Value),
    ReaderPeek {
        owner: Value,
        offset: usize,
        token: Value,
        buffer: Value,
    },
    WindEnter(Dynamic, Value),
    WindExit(Dynamic),
    Preserve(Bundle),
    LibraryInitialized(usize),
    HandlerExit(u64),
    Raised {
        dynamic: Vec<Dynamic>,
        continuable: bool,
    },
    Transfer {
        target: Box<Continuation>,
        values: Bundle,
        entering: Option<Dynamic>,
    },
}
impl Frame {
    fn operand_values(&self) -> usize {
        match self {
            Self::Code { stack, .. } => stack.iter().map(Vec::len).sum(),
            _ => 0,
        }
    }
    fn logical_bytes(&self) -> usize {
        48usize.saturating_add(match self {
            Self::Code { stack, .. } => stack.iter().fold(0usize, |bytes, values| {
                bytes
                    .saturating_add(16)
                    .saturating_add(values.len().saturating_mul(8))
            }),
            Self::Preserve(values) => 16usize.saturating_add(values.len().saturating_mul(8)),
            Self::WindEnter(context, _) | Self::WindExit(context) => context.logical_bytes(),
            Self::Raised { dynamic, .. } => dynamic.iter().fold(0usize, |bytes, context| {
                bytes.saturating_add(context.logical_bytes())
            }),
            Self::Transfer {
                target,
                values,
                entering,
            } => target
                .logical_bytes()
                .saturating_add(16)
                .saturating_add(values.len().saturating_mul(8))
                .saturating_add(entering.as_ref().map_or(0, Dynamic::logical_bytes)),
            _ => 0,
        })
    }
    #[cfg(test)]
    pub fn roots(
        &self,
        out: &mut impl crate::gc_work::TraceSink<Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        root_trace::frame(self, out, scan)
    }
    pub fn bytes(&self) -> usize {
        core::mem::size_of::<Self>().saturating_add(match self {
            Self::Code { stack, .. } => stack.iter().fold(
                stack
                    .capacity()
                    .saturating_mul(core::mem::size_of::<Bundle>()),
                |bytes, bundle| {
                    bytes.saturating_add(
                        bundle
                            .capacity()
                            .saturating_mul(core::mem::size_of::<Value>()),
                    )
                },
            ),
            Self::Preserve(values) => values
                .capacity()
                .saturating_mul(core::mem::size_of::<Value>()),
            Self::WindEnter(context, _) | Self::WindExit(context) => context.owned_bytes(),
            Self::Raised { dynamic, .. } => dynamic.iter().fold(
                dynamic
                    .capacity()
                    .saturating_mul(core::mem::size_of::<Dynamic>()),
                |bytes, context| bytes.saturating_add(context.owned_bytes()),
            ),
            Self::Transfer {
                target,
                values,
                entering,
            } => target
                .bytes()
                .saturating_add(core::mem::size_of::<Continuation>())
                .saturating_add(
                    values
                        .capacity()
                        .saturating_mul(core::mem::size_of::<Value>()),
                )
                .saturating_add(entering.as_ref().map_or(0, Dynamic::owned_bytes)),
            _ => 0,
        })
    }
}
type Host = Box<dyn FnMut(&[Datum]) -> Result<Datum> + Send>;

/// 一个 VM 由一个线程/Actor 独占；通过 run_slice 主动让出调度。
pub struct Vm {
    pub(crate) control: control_state::Storage,
    collection: Option<Box<collection::Plan>>,
    collection_dirty: bool,
    deferred_collection: bool,
    finishing: bool,
    pub(crate) native_domain: Option<crate::NativeExecutionDomain>,
    pub(crate) expansion_binding_uses: Option<Vec<triomphe::Arc<crate::syntax::Wrapped>>>,
    bootstrapping: bool,
    pub(crate) expansion_retired: bool,
    pub(crate) raised_span: Option<crate::SourceSpan>,
    pub(crate) last_span: Option<crate::SourceSpan>,
    pub(crate) debugger: Debugger,
    pub(crate) interactive: bool,
    source: Option<crate::SourceText>,
    #[cfg(feature = "std")]
    pub(crate) host_wait: Option<crate::PendingToken>,
    #[cfg(feature = "std")]
    pub(crate) owned_channels: Option<crate::async_io::Session>,
    #[cfg(feature = "std")]
    pub(crate) owned_requested: Option<crate::Root>,
    #[cfg(feature = "std")]
    pub(crate) owned_operation: Option<crate::async_io::Operation>,
    #[cfg(feature = "std")]
    pub(crate) clock: crate::pending::ClockHandle,
    #[cfg(feature = "std")]
    pub(crate) operation_serial: u64,
    #[cfg(feature = "std")]
    pub(crate) operation_identity: crate::pending::Identity,
    #[cfg(feature = "std")]
    pub(crate) cleanup_failures: Vec<Error>,
    #[cfg(feature = "std")]
    pub(crate) cleanup_failure_count: usize,
    pub(crate) host_io: Option<crate::host_io::HostStreams>,
    pub(crate) host_input: crate::host_io::HostInput,
    pub(crate) interaction_input: Option<crate::ports::InteractionInput>,
    pub(crate) capture_bytes: [crate::host_io::CaptureTail; 2],
    pub(crate) error_output: String,
    library_locations: Vec<crate::LocatedDatum>,
    library_source_shapes: Vec<(crate::SourceName, usize, usize)>,
    charged_library_sources: usize,
    pub(crate) host_output_bytes: usize,
    pub(crate) host_finished: bool,
    pub(crate) last_expansion_cost: u64,
    pub(crate) cancellation: crate::Cancellation,
    external_cancellation: bool,
    pub(crate) native_libraries: Vec<crate::NativeLibrary>,
    pub(crate) native_functions: crate::native::Registrations,
    pub(crate) roots: crate::values::Roots,
    pub(crate) files: crate::files::Session,
    pub(crate) current_ports: Vec<Value>,
    pub(crate) standard_ports: Vec<Value>,
    pub(crate) command_line: Vec<String>,
    pub(crate) eof: Value,
    pub(crate) codecs: [Value; 3],
    pub(crate) native_transcoder: Value,
    pub(crate) realm: compiler::Realm,
    pub(crate) expansion: compiler::Expansion,
    library_states: control_state::SparseTable<bool>,
    pub(crate) limits: Limits,
    pub(crate) security: triomphe::Arc<crate::EngineSecurityPolicy>,
    pub(crate) shared: Option<triomphe::Arc<crate::template::SharedImage>>,
    pub(crate) compiled_code: Option<triomphe::Arc<[Function]>>,
    pub(crate) heap: Heap,
    pub(crate) global: Value,
    pub(crate) standard: Value,
    pub(crate) functions: Vec<Function>,
    installed_instructions: usize,
    free_functions: code_gc::FreeCodeSlots,
    retiring_function: Option<Box<Option<code_gc::RetiredFunction>>>,
    code_sweep: Option<code_gc::CodeSweep>,
    code_sweep_dirty: bool,
    code_epoch: usize,
    hosts: Vec<Host>,
    pub(crate) output: String,
    pub(crate) native_work: Option<crate::native_work::PendingWork>,
    exit_status: Option<i32>,
    running: bool,
    cancelled: bool,
    stats: Statistics,
    since_gc: usize,
    operand_values: usize,
    // Reuse empty single-value buffers within the current submission.
    spare_operands: [Bundle; 8],
    spare_operand_count: usize,
    gc_objects: usize,
    gc_bytes: usize,
    pub(crate) syntax_temporary: u64,
    dynamic_id: u64,
    activation: u64,
    activation_serial: u64,
}
impl Default for Vm {
    fn default() -> Self {
        Self::new(Limits::default()).expect("default VM limits")
    }
}
impl Vm {
    #[inline]
    pub(crate) fn function(&self, id: usize) -> &Function {
        if id & crate::heap::SHARED_FN_TAG != 0 {
            let idx = id & !crate::heap::SHARED_FN_TAG;
            &self
                .shared
                .as_deref()
                .expect("shared function referenced without SharedImage")
                .functions[idx]
        } else if id & crate::heap::COMPILED_FN_TAG != 0 {
            let idx = id & !crate::heap::COMPILED_FN_TAG;
            &self
                .compiled_code
                .as_deref()
                .expect("compiled function referenced without CompiledProgram")
                [idx]
        } else {
            &self.functions[id]
        }
    }

    #[inline]
    pub(crate) fn function_optional(&self, id: usize) -> Option<&Function> {
        if id & crate::heap::SHARED_FN_TAG != 0 {
            let idx = id & !crate::heap::SHARED_FN_TAG;
            self.shared.as_deref().and_then(|s| s.functions.get(idx))
        } else if id & crate::heap::COMPILED_FN_TAG != 0 {
            let idx = id & !crate::heap::COMPILED_FN_TAG;
            self.compiled_code.as_deref().and_then(|c| c.get(idx))
        } else {
            self.functions.get(id)
        }
    }

    pub fn resources(&self) -> crate::ResourceUsage {
        self.heap
            .budget
            .as_ref()
            .map_or_else(Default::default, |b| b.usage())
    }
    pub(crate) fn attach_budget(&mut self, budget: Option<crate::resources::ResourceBudget>) {
        self.heap.budget = budget.clone();
        self.expansion.budget = budget.clone();
        self.expansion.attach_budget(budget);
    }
    pub(crate) fn check_allocation(&self, count: usize, width: usize) -> Result<()> {
        self.check_allocation_shape(count, width, width)
    }
    pub(crate) fn check_vector_allocation(&self, count: usize) -> Result<()> {
        self.check_allocation_shape(count, core::mem::size_of::<Value>(), 8)
    }
    fn check_allocation_shape(
        &self,
        count: usize,
        width: usize,
        logical_width: usize,
    ) -> Result<()> {
        if self.running {
            self.charge_work(0)?;
        }
        let bytes = (count as u64)
            .checked_mul(width as u64)
            .and_then(|bytes| bytes.checked_add(core::mem::size_of::<Object>() as u64))
            .ok_or_else(|| Error::try_message(ErrorKind::Resource, "Allocation shape overflow"))?;
        let logical = (count as u64)
            .checked_mul(logical_width as u64)
            .and_then(|n| n.checked_add(48))
            .ok_or_else(|| {
                Error::try_message(ErrorKind::Resource, "Logical allocation shape overflow")
            })?;
        if let Some(budget) = &self.heap.budget {
            budget.check_allocation(logical)?;
        }
        if bytes > self.limits.heap_bytes.saturating_sub(self.heap.bytes) as u64 {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Managed heap byte limit exceeded",
            ));
        }
        Ok(())
    }
    fn charge_snapshot(&self, bytes: usize) -> Result<()> {
        self.charge_work(0)?;
        if let Some(budget) = &self.heap.budget {
            budget.snapshot(bytes as u64, (bytes as u64).div_ceil(8))?;
        }
        Ok(())
    }
    fn copy_dynamic(&self, contexts: &[Dynamic]) -> Result<Vec<Dynamic>> {
        let bytes = contexts.iter().fold(16usize, |bytes, context| {
            bytes.saturating_add(context.logical_bytes())
        });
        self.charge_work(0)?;
        if let Some(budget) = &self.heap.budget {
            budget.reserve(bytes as u64, 0, 0, (bytes as u64).div_ceil(8))?;
        }
        snapshot::dynamics(self, contexts)
    }
    fn push_dynamic(&mut self, context: Dynamic) -> Result<()> {
        let prepared = (|| {
            self.charge_work(0)?;
            if let Some(budget) = &self.heap.budget {
                budget.allocate(48)?;
            }
            self.control
                .dynamic
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Dynamic stack allocation failed"))
        })();
        if let Err(error) = prepared {
            return Err(
                self.reject_admission(retirement::RetiredContinuation::dynamic(context), error)
            );
        }
        self.control.dynamic.push(context);
        Ok(())
    }
    pub(crate) fn push_frame(&mut self, frame: Frame) -> Result<()> {
        let prepared = (|| {
            if self.control.frames.len() >= self.limits.frames {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Frame limit exceeded",
                ));
            }
            if let Some(budget) = &self.heap.budget {
                budget.allocate(frame.logical_bytes() as u64)?;
            }
            self.control
                .frames
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Control stack allocation failed"))
        })();
        if let Err(error) = prepared {
            return Err(self.reject_admission(retirement::RetiredContinuation::frame(frame), error));
        }
        self.control.frames.push(frame);
        self.operand_values += self.control.frames.last().unwrap().operand_values();
        Ok(())
    }
    fn pop_frame(&mut self) -> Option<Frame> {
        let frame = self.control.frames.pop()?;
        self.operand_values -= frame.operand_values();
        Some(frame)
    }
    fn clear_frames(&mut self) {
        self.discard_vm_collection();
        self.finishing = false;
        self.retire_reset_frames();
        self.operand_values = 0;
    }
    fn replace_frames(&mut self, frames: Vec<Frame>) {
        self.operand_values = frames.iter().map(Frame::operand_values).sum();
        self.control.frames = frames;
    }
    /// 新提交的入口帧是唯一的执行起点。控制栈容量先可失败准备，
    /// 被拒绝时保留旧帧与操作数计数，调用方可以在同一 VM 内重试。
    fn start_frames(&mut self, frame: Frame) -> Result<()> {
        self.drain_execution_retirement(None)?;
        if self.limits.frames == 0 {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Frame limit exceeded",
            ));
        }
        if let Some(budget) = &self.heap.budget {
            budget.allocate(frame.logical_bytes() as u64)?;
        }
        let mut frames = Vec::new();
        frames
            .try_reserve_exact(1)
            .map_err(|_| Error::allocation_failed("Control stack allocation failed"))?;
        frames.push(frame);
        self.clear_frames();
        self.replace_frames(frames);
        Ok(())
    }
    pub fn captured_output(&self) -> &str {
        &self.output
    }
    #[cfg(test)]
    pub(crate) fn install_compiler_code(
        &mut self,
        functions: &[Function],
        initializers: &BTreeMap<usize, usize>,
    ) -> Result<usize> {
        self.install_compiler_entry(functions, initializers, 0)
    }

    pub(crate) fn install_compiler_entry(
        &mut self,
        functions: &[Function],
        initializers: &BTreeMap<usize, usize>,
        entry: usize,
    ) -> Result<usize> {
        let mut first = entry;
        for (library, &function) in initializers {
            self.charge_work(1)?;
            if !self.control.library_initializers.contains_key(library) {
                first = first.min(function);
            }
        }
        // Each earlier target expands the contiguous range. A backward scan visits each function once.
        for (index, f) in functions.iter().enumerate().rev() {
            if index < first || first == 0 {
                break;
            }
            self.charge_work(1)?;
            for chunk in f.code.chunks(64) {
                self.charge_work(chunk.len() as u64)?;
                for op in chunk {
                    match op {
                        Op::Closure(id)
                        | Op::BindValues { function: id, .. }
                        | Op::InvokeLibrary {
                            function: Some(id), ..
                        } => first = first.min(*id),
                        _ => {}
                    }
                }
            }
        }
        let functions = &functions[first..];
        let mut total = self.installed_instructions;
        for chunk in functions.chunks(64) {
            self.cancellation.check()?;
            total = chunk
                .iter()
                .fold(total, |n, f| n.saturating_add(f.code.len()));
        }
        if total > self.limits.code_instructions {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Expansion bytecode limit exceeded",
            ));
        }
        let base = self.code_base(functions.len())?;
        let epoch = self.next_code_epoch()?;
        let mut functions = Function::copy_for_install(self, functions)?;
        self.relocate_functions(&mut functions, base, epoch, first)?;
        self.reserve_install_slots(base, functions.len())?;
        self.install_library_initializers(initializers, base, first)?;
        self.insert_code(base, functions);
        Ok(base + (entry - first))
    }

    fn relocate_functions(
        &self,
        functions: &mut [Function],
        base: usize,
        epoch: usize,
        source_start: usize,
    ) -> Result<()> {
        crate::arithmetic_slice::finish(self.relocate_functions_sliced(
            functions,
            base,
            epoch,
            source_start,
            &mut compiler::CompileSlice::new(NonZeroUsize::MAX),
        ))
    }
    async fn relocate_functions_sliced(
        &self,
        functions: &mut [Function],
        base: usize,
        epoch: usize,
        source_start: usize,
        slice: &mut compiler::CompileSlice,
    ) -> Result<()> {
        for function in functions {
            slice.step(&self.cancellation).await?;
            // Retain the shared instruction array until a relocation needs to write.
            let mut first = 0;
            'scan: for chunk in function.code.chunks(64) {
                self.charge_work(chunk.len() as u64)?;
                for op in chunk {
                    slice.step(&self.cancellation).await?;
                    if match op {
                        Op::SyntaxPlan(_) => true,
                        Op::Closure(_)
                        | Op::BindValues { .. }
                        | Op::InvokeLibrary {
                            function: Some(_), ..
                        } => base != source_start,
                        _ => false,
                    } {
                        break 'scan;
                    }
                    first += 1;
                }
            }
            if first == function.code.len() {
                continue;
            }
            for chunk in function
                .code
                .relocation_slice_scheduled(self, slice)
                .await?[first..]
                .chunks_mut(64)
            {
                self.charge_work(chunk.len() as u64)?;
                for op in chunk {
                    slice.step(&self.cancellation).await?;
                    match op {
                        Op::Closure(id)
                        | Op::BindValues { function: id, .. }
                        | Op::InvokeLibrary {
                            function: Some(id), ..
                        } => *id = base + (*id - source_start),
                        Op::SyntaxPlan(plan) => plan.stamp(epoch, self.heap.budget.as_ref())?,
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }
    fn reserve_install_slots(&mut self, base: usize, count: usize) -> Result<()> {
        let growth = count.saturating_sub(self.functions.len() - base);
        if growth > 0 {
            let bytes = growth.saturating_mul(core::mem::size_of::<Function>());
            crate::runtime_costs::reserve(self, growth as u64, bytes as u64)?;
            self.functions
                .try_reserve(growth)
                .map_err(|_| Error::allocation_failed("Cannot grow installed function table"))?;
        }
        Ok(())
    }

    fn install_library_initializers(
        &mut self,
        initializers: &BTreeMap<usize, usize>,
        base: usize,
        source_start: usize,
    ) -> Result<()> {
        let staged = crate::arithmetic_slice::finish(self.stage_library_initializers(
            initializers,
            base,
            source_start,
            &mut compiler::CompileSlice::new(NonZeroUsize::MAX),
        ))?;
        self.control
            .library_initializers
            .try_reserve(staged.len())?;
        for (library, value) in staged {
            self.control
                .library_initializers
                .insert_reserved(library, value);
        }
        Ok(())
    }
    async fn stage_library_initializers(
        &mut self,
        initializers: &BTreeMap<usize, usize>,
        base: usize,
        source_start: usize,
        slice: &mut compiler::CompileSlice,
    ) -> Result<Vec<(usize, Value)>> {
        // Heap allocation cannot run Scheme or collect between staging and publication.
        let mut staged = Vec::new();
        for (&library, &function) in initializers {
            slice.step(&self.cancellation).await?;
            self.charge_work(1)?;
            if self.control.library_initializers.contains_key(&library) {
                continue;
            }
            let entry = core::mem::size_of::<(usize, Value)>() as u64;
            crate::runtime_costs::reserve(self, 1, 2 * entry)?;
            staged
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Cannot stage library initializers"))?;
            let closure = self.heap.alloc(Object::Closure {
                function: base + (function - source_start),
                env: self.global.clone(),
            })?;
            staged.push((library, closure));
        }
        Ok(staged)
    }
    pub(crate) fn library_initialized(&self, library: usize) -> bool {
        self.library_states.get(&library) == Some(&true)
    }

    // 编译器把运行期导入放在每个入口的指令前缀。提交新 realm 前核对这些依赖，
    // 包括先前编译并缓存、但还没有执行过的库。
    async fn check_interaction_imports(
        &self,
        program: &compiler::Program,
        slice: &mut compiler::CompileSlice,
    ) -> Result<()> {
        if self.library_states.is_empty() {
            return Ok(());
        }
        let mut function = &program.functions[0];
        let mut pending = Vec::new();
        let mut visited = Vec::new();
        loop {
            for instruction in function.code.iter() {
                let Op::InvokeLibrary { library, .. } = instruction else {
                    break;
                };
                slice.step(&self.cancellation).await?;
                self.charge_work(1)?;
                match self.library_states.get(library) {
                    Some(true) => continue,
                    Some(false) => {
                        return Err(Error::try_message(
                            ErrorKind::Assertion,
                            "Library initialization did not complete",
                        ));
                    }
                    None => {}
                }
                if visited.get(*library) == Some(&true) {
                    continue;
                }
                let initializer = if let Some(index) = program.initializers.get(library) {
                    &program.functions[*index]
                } else if let Some(closure) = self.control.library_initializers.get(library) {
                    let Object::Closure { function, .. } = self.heap.get(closure)? else {
                        return Err(Error::try_message(
                            ErrorKind::State,
                            "Invalid library initializer",
                        ));
                    };
                    self.function(*function)
                } else {
                    continue;
                };
                if !matches!(initializer.code.first(), Some(Op::InvokeLibrary { .. })) {
                    continue;
                }
                if *library >= visited.len() {
                    let growth = library + 1 - visited.len();
                    crate::runtime_costs::reserve(self, growth as u64, growth as u64)?;
                    visited.try_reserve(growth).map_err(|_| {
                        Error::allocation_failed("Cannot check library dependencies")
                    })?;
                    visited.resize(library + 1, false);
                }
                visited[*library] = true;
                crate::runtime_costs::reserve(self, 1, core::mem::size_of::<&Function>() as u64)?;
                pending
                    .try_reserve(1)
                    .map_err(|_| Error::allocation_failed("Cannot stage library dependencies"))?;
                pending.push(initializer);
            }
            let Some(next) = pending.pop() else {
                return Ok(());
            };
            function = next;
        }
    }

    fn invoke_library(&mut self, library: usize, function: Option<usize>) -> Result<bool> {
        match self.library_states.get(&library) {
            Some(true) => return Ok(false),
            Some(false) => {
                return Err(Error::try_message(
                    ErrorKind::Assertion,
                    "Incomplete library initialization",
                ));
            }
            None => {}
        }
        let procedure = match self.control.library_initializers.get(&library) {
            Some(procedure) => procedure.clone(),
            None => match function {
                Some(function) => self.heap.alloc(Object::Closure {
                    function,
                    env: self.global.clone(),
                })?,
                None => return Ok(false),
            },
        };
        crate::runtime_costs::reserve(self, 1, core::mem::size_of::<(usize, bool)>() as u64)?;
        self.library_states.try_reserve(1)?;
        self.push_frame(Frame::LibraryInitialized(library))?;
        self.library_states.insert_reserved(library, false);
        self.control.pending = Some((procedure, Vec::new()));
        Ok(true)
    }
    fn complete_library_initialization(&mut self, library: usize) -> Result<()> {
        if self.library_states.get(&library) == Some(&true) {
            return Err(Error::try_message(
                ErrorKind::Assertion,
                "Library initialization continuation reentered",
            ));
        }
        // Usually the entry was committed by invoke_library. A retained
        // continuation can also encounter a freshly cleared state table.
        if !self.library_states.contains_key(&library) {
            crate::runtime_costs::reserve(self, 1, core::mem::size_of::<(usize, bool)>() as u64)?;
            self.library_states.try_reserve(1)?;
        }
        self.library_states.insert_reserved(library, true);
        Ok(())
    }
    pub(crate) fn call_expansion(
        &mut self,
        procedure: Value,
        args: Bundle,
        budget: u64,
    ) -> Result<Bundle> {
        if self.expansion_retired {
            return Err(Error::try_message(
                ErrorKind::State,
                "Expansion VM is closed",
            ));
        }
        self.last_expansion_cost = 0;
        // 每个重入层还包含编译器的 Rust 调用帧；在嵌入式栈耗尽前拒绝递归展开。
        if self.control.activations.len() >= execution_retirement::MAX_EXPANSION_DEPTH {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Expansion activation depth limit exceeded",
            ));
        }
        let next_activation = self.activation_serial.checked_add(1).ok_or_else(|| {
            Error::try_message(
                ErrorKind::Resource,
                "Expansion activation identity exhausted",
            )
        })?;
        // This synchronous entry must free its admission slot before saving
        // another activation. Refusal leaves the outer execution untouched.
        self.drain_execution_retirement(None)?;
        self.drain_dynamic_update()?;
        let nested = self.running;
        if nested {
            let dynamic = self.copy_dynamic(&self.control.dynamic)?;
            if let Some(budget) = &self.heap.budget {
                budget.allocate(96)?;
            }
            self.control
                .activations
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Expansion activation allocation failed"))?;
            let activation = Activation {
                continuation: Continuation {
                    frames: {
                        self.operand_values = 0;
                        core::mem::take(&mut self.control.frames)
                    },
                    dynamic,
                    activation: self.activation,
                },
                pending: self.control.pending.take(),
                pending_successor: core::mem::take(&mut self.control.pending_successor),
                result: self.control.result.take(),
                delivery_pending: core::mem::take(&mut self.control.delivery_pending),
                exit_status: self.exit_status,
                statistics: self.stats.clone(),
                cancelled: self.cancelled,
            };
            self.control.activations.push(activation);
        } else {
            self.output.clear();
            self.error_output.clear();
            self.clear_frames();
            self.retire_reset_control_values();
            crate::ports::reset(self)?;
        }
        self.activation_serial = next_activation;
        self.activation = self.activation_serial;
        self.control.result = None;
        self.exit_status = None;
        self.control.pending = Some((procedure, args));
        self.cancelled = false;
        self.stats = Statistics::default();
        self.running = true;
        let previous = self.limits.instructions;
        self.limits.instructions = budget;
        let result = (|| {
            loop {
                if let RunState::Complete(_) = self.run_slice(4096)? {
                    break;
                }
            }
            if self.exit_status.is_some() {
                return Err(Error::try_message(
                    ErrorKind::Syntax,
                    "Cannot exit while evaluating a transformer",
                ));
            }
            self.control
                .result
                .clone()
                .ok_or_else(|| Error::try_message(ErrorKind::State, "Missing transformer result"))
        })();
        self.limits.instructions = previous;
        self.last_expansion_cost = self.stats.instructions;
        if nested {
            // Retire the inner result/dynamics at the inner depth before restoring
            // the outer activation. Error ownership uses a different slot.
            self.clear_frames();
            self.retire_reset_control_values();
            let mut saved = self.control.activations.pop().unwrap();
            let inner = self.stats.clone();
            self.replace_frames(core::mem::take(&mut saved.continuation.frames));
            self.control.dynamic = core::mem::take(&mut saved.continuation.dynamic);
            self.activation = saved.continuation.activation;
            self.control.pending = saved.pending;
            self.control.pending_successor = saved.pending_successor;
            self.control.result = saved.result;
            self.control.delivery_pending = saved.delivery_pending;
            self.exit_status = saved.exit_status;
            self.cancelled = saved.cancelled;
            self.running = true;
            self.stats = saved.statistics;
            self.stats.instructions = self.stats.instructions.saturating_add(inner.instructions);
            self.stats.max_frames = self.stats.max_frames.max(inner.max_frames);
            self.stats.max_stack = self.stats.max_stack.max(inner.max_stack);
            self.stats.collections += inner.collections;
        } else {
            self.activation = 0;
        }
        result
    }
    pub fn new(limits: Limits) -> Result<Self> {
        Self::with_libraries(limits, crate::LibrarySet::default())
    }
    /// Creates a VM with an immutable standard library selection.
    pub fn with_libraries(limits: Limits, libraries: crate::LibrarySet) -> Result<Self> {
        Self::build(limits, libraries, None, Default::default())
    }
    /// Shares native callback exclusion with other VMs in the selected host domain.
    pub fn with_native_domain(
        limits: Limits,
        libraries: crate::LibrarySet,
        domain: crate::NativeExecutionDomain,
    ) -> Result<Self> {
        Self::build(limits, libraries, Some(domain), Default::default())
    }
    /// 按安全策略（L0–L3）构造独立 VM，自动应用库裁剪、资源上限与文件系统隔离。
    pub fn with_policy(limits: Limits, policy: crate::EngineSecurityPolicy) -> Result<Self> {
        let libraries = policy.allowed_libraries.clone();
        // Bootstrap runs trusted stdlib source; apply tight policy limits immediately after bootstrap.
        let mut vm = Self::build(limits.clone(), libraries, None, Default::default())?;
        vm.limits = limits;
        vm.apply_security_policy(policy)?;
        Ok(vm)
    }

    pub fn security_policy(&self) -> &crate::EngineSecurityPolicy {
        &self.security
    }

    pub fn apply_security_policy(
        &mut self,
        policy: crate::EngineSecurityPolicy,
    ) -> Result<()> {
        if !policy.allow_filesystem {
            self.set_filesystem_handle(None)?;
        }
        if !policy.allow_host_io {
            self.replace_host_streams(None);
        }
        self.limits = policy.apply_to_limits(&self.limits);
        let policy = triomphe::Arc::try_new(policy)
            .map_err(|_| Error::allocation_failed("Security policy allocation failed"))?;
        self.expansion.security = Some(policy.clone());
        self.security = policy;
        Ok(())
    }

    /// 创建使用指定宿主行尾的 VM。空字符串和未知行尾采用 LF。
    pub fn with_host_line_separator(
        limits: Limits,
        libraries: crate::LibrarySet,
        domain: Option<crate::NativeExecutionDomain>,
        separator: &str,
    ) -> Result<Self> {
        Self::build(
            limits,
            libraries,
            domain,
            crate::codecs::Eol::from_separator(separator),
        )
    }
    fn check_native_entry(&self) -> Result<()> {
        crate::native::check_entry()?;
        if let Some(domain) = &self.native_domain {
            domain.check_entry()?;
        }
        Ok(())
    }
    pub(crate) fn build(
        limits: Limits,
        libraries: crate::LibrarySet,
        native_domain: Option<crate::NativeExecutionDomain>,
        native_eol: crate::codecs::Eol,
    ) -> Result<Self> {
        Self::build_with_conditions(
            limits,
            libraries,
            native_domain,
            native_eol,
            crate::conditions::initialize,
        )
    }

    // Drop the constructor's temporaries before the compiler loads the library.
    #[inline(never)]
    fn assemble(
        limits: Limits,
        native_domain: Option<crate::NativeExecutionDomain>,
        native_eol: crate::codecs::Eol,
    ) -> Result<Self> {
        crate::native::check_entry()?;
        if let Some(domain) = &native_domain {
            domain.check_entry()?;
        }
        limits.resources.validate()?;
        if limits.gc_interval == 0 || limits.syntax_depth > 512 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Invalid GC interval or syntax depth (maximum 512)",
            ));
        }
        let control = control_state::Storage::new()?;
        let mut heap = Heap::new(limits.heap_objects, limits.heap_bytes);
        let mut bindings = EnvBindings::default();
        for name in primitives::NAMES
            .iter()
            .copied()
            .chain(crate::conditions::names())
            .chain(crate::records::NAMES.iter().copied())
            .chain(crate::bytevectors::NAMES.iter().copied())
            .chain(crate::records::INTERNAL.iter().copied())
            .chain(crate::enumerations::NAMES.iter().copied())
            .chain(crate::enumerations::INTERNAL.iter().copied())
            .chain(crate::integers::NAMES.iter().copied())
            .chain(crate::numeric::NAMES.iter().copied())
            .chain(crate::flonums::NAMES.iter().copied())
            .chain(crate::complex::NAMES.iter().copied())
            .chain(crate::promises::INTERNAL.iter().copied())
            .chain(crate::hashtables::INTERNAL.iter().copied())
            .chain(crate::hashtables::NAMES.iter().copied())
            .chain(crate::unicode::NAMES.iter().copied())
            .chain(crate::evaluation::NAMES.iter().copied())
            .chain(crate::ports::NAMES.iter().copied())
            .chain(crate::ports::INTERNAL.iter().copied())
            .chain(crate::codecs::NAMES.iter().copied())
            .chain(crate::custom_ports::INTERNAL.iter().copied())
            .chain(crate::syntax::NAMES.iter().copied())
            .chain(crate::programs::NAMES.iter().copied())
            .chain(crate::files::NAMES.iter().copied())
            .chain(crate::files::INTERNAL.iter().copied())
        {
            let canonical = match name {
                "call/cc" => "call-with-current-continuation",
                "exact->inexact" => "inexact",
                "inexact->exact" => "exact",
                _ => name,
            };
            bindings.insert(name, Some(Value::Primitive(canonical)))?;
        }
        let global = heap.alloc(Object::Env {
            parent: None,
            bindings,
        })?;
        let cancellation = crate::Cancellation::try_new()?;
        Ok(Self {
            control,
            collection: None,
            collection_dirty: false,
            deferred_collection: false,
            finishing: false,
            native_domain: native_domain.clone(),
            expansion_binding_uses: None,
            bootstrapping: true,
            raised_span: None,
            last_span: None,
            debugger: Debugger::default(),
            interactive: false,
            source: None,
            #[cfg(feature = "std")]
            host_wait: None,
            #[cfg(feature = "std")]
            owned_channels: None,
            #[cfg(feature = "std")]
            owned_requested: None,
            #[cfg(feature = "std")]
            owned_operation: None,
            #[cfg(feature = "std")]
            clock: crate::pending::ClockHandle::system(),
            #[cfg(feature = "std")]
            operation_serial: 0,
            #[cfg(feature = "std")]
            operation_identity: crate::pending::Identity::new()?,
            #[cfg(feature = "std")]
            cleanup_failures: Vec::new(),
            #[cfg(feature = "std")]
            cleanup_failure_count: 0,
            host_io: None,
            host_input: crate::host_io::HostInput::default(),
            interaction_input: None,
            capture_bytes: Default::default(),
            error_output: String::new(),
            library_locations: Vec::new(),
            library_source_shapes: Vec::new(),
            charged_library_sources: 0,
            host_output_bytes: 0,
            host_finished: false,
            last_expansion_cost: 0,
            cancellation: cancellation.clone(),
            external_cancellation: false,
            native_libraries: Vec::new(),
            native_functions: crate::native::Registrations::default(),
            roots: crate::values::Roots::try_new()?,
            files: crate::files::Session::try_default()?,
            codecs: [const { Value::Unspecified }; 3],
            native_transcoder: Value::Unspecified,
            eof: heap.alloc(Object::Eof)?,
            current_ports: Vec::new(),
            standard_ports: Vec::new(),
            command_line: crate::programs::named_arguments("embedded.ss")?,
            realm: compiler::Realm::try_default()?,
            expansion: {
                let mut expansion = compiler::Expansion::with_token(cancellation);
                expansion.native_domain = native_domain;
                expansion.native_eol = native_eol;
                expansion
            },
            library_states: control_state::SparseTable::default(),
            limits,
            security: crate::security::trusted_host_shared(),
            shared: None,
            compiled_code: None,
            heap,
            standard: global.clone(),
            global,
            functions: Vec::new(),
            installed_instructions: 0,
            free_functions: code_gc::FreeCodeSlots::default(),
            retiring_function: None,
            code_sweep: None,
            code_sweep_dirty: false,
            code_epoch: 0,
            hosts: Vec::new(),
            output: String::new(),
            native_work: None,
            exit_status: None,
            running: false,
            cancelled: false,
            stats: Statistics::default(),
            since_gc: 0,
            operand_values: 0,
            spare_operands: [const { Bundle::new() }; 8],
            spare_operand_count: 0,
            gc_objects: 0,
            gc_bytes: 0,
            syntax_temporary: 0,
            dynamic_id: 0,
            expansion_retired: false,
            activation: 0,
            activation_serial: 0,
        })
    }

    pub(crate) fn assemble_from_shared(
        image: triomphe::Arc<crate::template::SharedImage>,
        limits: Limits,
        native_domain: Option<crate::NativeExecutionDomain>,
    ) -> Result<Self> {
        let mut heap = Heap::new(limits.heap_objects, limits.heap_bytes);
        heap.shared = Some(image.heap.clone());
        let global = heap.alloc_single_initial(Object::Env {
            parent: Some(image.user_root_env.clone()),
            bindings: EnvBindings::default(),
        })?;
        let control = control_state::Storage::new_lazy()?;
        let cancellation = crate::Cancellation::try_new()?;
        let files = if image.policy.allow_filesystem {
            crate::files::Session::try_default()?
        } else {
            crate::files::Session::empty()
        };
        let mut expansion = compiler::Expansion::with_token(cancellation.clone());
        expansion.native_domain = native_domain.clone();
        expansion.native_eol = image.native_eol;
        expansion.library_set = image.libraries.clone();
        expansion.security = Some(image.policy.clone());
        if image.policy.allows_native_host() {
            expansion.native_functions = image.native_functions.clone();
        }
        Ok(Self {
            control,
            collection: None,
            collection_dirty: false,
            deferred_collection: false,
            finishing: false,
            native_domain,
            expansion_binding_uses: None,
            bootstrapping: false,
            raised_span: None,
            last_span: None,
            debugger: Debugger::default(),
            interactive: false,
            source: None,
            #[cfg(feature = "std")]
            host_wait: None,
            #[cfg(feature = "std")]
            owned_channels: None,
            #[cfg(feature = "std")]
            owned_requested: None,
            #[cfg(feature = "std")]
            owned_operation: None,
            #[cfg(feature = "std")]
            clock: crate::pending::ClockHandle::system(),
            #[cfg(feature = "std")]
            operation_serial: 0,
            #[cfg(feature = "std")]
            operation_identity: crate::pending::Identity::new()?,
            #[cfg(feature = "std")]
            cleanup_failures: Vec::new(),
            #[cfg(feature = "std")]
            cleanup_failure_count: 0,
            host_io: None,
            host_input: crate::host_io::HostInput::default(),
            interaction_input: None,
            capture_bytes: Default::default(),
            error_output: String::new(),
            library_locations: Vec::new(),
            library_source_shapes: Vec::new(),
            charged_library_sources: 0,
            host_output_bytes: 0,
            host_finished: false,
            last_expansion_cost: 0,
            cancellation,
            external_cancellation: false,
            native_libraries: image.native_libraries.clone(),
            native_functions: image.native_functions.clone(),
            roots: crate::values::Roots::try_new()?,
            files,
            codecs: image.codecs.clone(),
            native_transcoder: image.native_transcoder.clone(),
            eof: image.eof.clone(),
            current_ports: Vec::new(),
            standard_ports: Vec::new(),
            command_line: crate::programs::named_arguments("embedded.ss")?,
            realm: image.realm.clone(),
            expansion,
            library_states: control_state::SparseTable::default(),
            limits,
            security: image.policy.clone(),
            standard: image.standard_env.clone(),
            shared: Some(image),
            compiled_code: None,
            heap,
            global,
            functions: Vec::new(),
            installed_instructions: 0,
            free_functions: code_gc::FreeCodeSlots::default(),
            retiring_function: None,
            code_sweep: None,
            code_sweep_dirty: false,
            code_epoch: 0,
            hosts: Vec::new(),
            output: String::new(),
            native_work: None,
            exit_status: None,
            running: false,
            cancelled: false,
            stats: Statistics::default(),
            since_gc: 0,
            operand_values: 0,
            spare_operands: [const { Bundle::new() }; 8],
            spare_operand_count: 0,
            gc_objects: 0,
            gc_bytes: 0,
            syntax_temporary: 0,
            dynamic_id: 0,
            expansion_retired: false,
            activation: 0,
            activation_serial: 0,
        })
    }

    pub(crate) fn start_prebuilt_program(&mut self, program: compiler::Program) -> Result<()> {
        let base = self.retain_program(program, true)?;
        if !self.interactive && !self.current_ports.is_empty() {
            self.current_ports.clear();
            self.standard_ports.clear();
            self.interaction_input = None;
        }
        self.start_frames(Frame::Code {
            function: base,
            ip: 0,
            env: self.global.clone(),
            stack: Vec::new(),
        })?;
        self.retire_reset_control_values();
        self.exit_status = None;
        if self.interactive {
            self.debugger.advance_submission(self.stats.instructions)?;
            self.debugger.max_frames = self.debugger.max_frames.max(self.stats.max_frames);
        }
        self.stats = Statistics::default();
        self.retire_debug_failure();
        self.debugger.submitted();
        self.running = true;
        Ok(())
    }

    /// 零拷贝直连执行只读共享 `CompiledProgram`（免克隆函数表、免重定位扫描、惰性端口）。
    pub(crate) fn start_direct_compiled(
        &mut self,
        functions: triomphe::Arc<[Function]>,
    ) -> Result<()> {
        if functions.is_empty() {
            return Err(Error::try_message(ErrorKind::State, "Empty compiled program"));
        }
        self.compiled_code = Some(functions);
        if !self.interactive && !self.current_ports.is_empty() {
            self.current_ports.clear();
            self.standard_ports.clear();
            self.interaction_input = None;
        }
        self.start_frames(Frame::Code {
            function: crate::heap::COMPILED_FN_TAG,
            ip: 0,
            env: self.global.clone(),
            stack: Vec::new(),
        })?;
        self.retire_reset_control_values();
        self.exit_status = None;
        if self.interactive {
            self.debugger.advance_submission(self.stats.instructions)?;
            self.debugger.max_frames = self.debugger.max_frames.max(self.stats.max_frames);
        }
        self.stats = Statistics::default();
        self.retire_debug_failure();
        self.debugger.submitted();
        self.running = true;
        Ok(())
    }

    pub(crate) fn build_with_conditions(
        limits: Limits,
        libraries: crate::LibrarySet,
        native_domain: Option<crate::NativeExecutionDomain>,
        native_eol: crate::codecs::Eol,
        initialize: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<Self> {
        let mut result = Self::assemble(limits, native_domain, native_eol);
        let Ok(vm) = &mut result else {
            return result;
        };
        initialize(vm)?;
        crate::codecs::initialize(vm)?;
        let old_source = vm.limits.source_bytes;
        let old_instructions = vm.limits.instructions;
        let old_depth = vm.limits.syntax_depth;
        let old_nodes = vm.limits.syntax_nodes;
        let trusted = Limits::default();
        vm.limits.source_bytes = old_source
            .max(crate::stdlib::SOURCE.len())
            .max(crate::stdlib::PORT_READER.len());
        vm.limits.instructions = 100_000_000;
        vm.limits.syntax_depth = old_depth.max(trusted.syntax_depth);
        vm.limits.syntax_nodes = old_nodes.max(trusted.syntax_nodes);
        let bootstrap = if libraries.is_full() {
            None
        } else {
            Some(libraries.bootstrap()?)
        };
        if let Some(bootstrap) = &bootstrap {
            for definition in &bootstrap.forms {
                vm.limits.source_bytes = vm.limits.source_bytes.max(definition.len());
                vm.eval(definition)?;
            }
            let Object::Env { parent, bindings } = vm.heap.get(&vm.standard)? else {
                unreachable!()
            };
            let parent = parent.clone();
            let mut selected = EnvBindings::default();
            for (name, value) in bindings.iter() {
                if bootstrap.needs(name) || name.starts_with('%') {
                    selected.insert(name, value.clone())?;
                }
            }
            let bindings = selected;
            vm.heap
                .replace(&vm.standard, Object::Env { parent, bindings })?;
        } else {
            vm.eval(crate::stdlib::SOURCE)?;
            vm.eval(crate::stdlib::PORT_READER)?;
            vm.eval(crate::stdlib::FILES)?;
        }
        vm.limits.source_bytes = old_source;
        vm.limits.instructions = old_instructions;
        vm.limits.syntax_depth = old_depth;
        vm.limits.syntax_nodes = old_nodes;
        let mut bindings = EnvBindings::default();
        let exported = |name: &str| bootstrap.as_ref().is_none_or(|b| b.exports(name));
        for name in primitives::NAMES
            .iter()
            .copied()
            .chain(crate::conditions::names())
            .chain(crate::records::NAMES.iter().copied())
            .chain(crate::bytevectors::NAMES.iter().copied())
            .chain(crate::enumerations::NAMES.iter().copied())
            .chain(crate::integers::NAMES.iter().copied())
            .chain(crate::numeric::NAMES.iter().copied())
            .chain(crate::flonums::NAMES.iter().copied())
            .chain(crate::complex::NAMES.iter().copied())
            .chain(crate::hashtables::NAMES.iter().copied())
            .chain(crate::unicode::NAMES.iter().copied())
            .chain(crate::evaluation::NAMES.iter().copied())
            .chain(crate::programs::NAMES.iter().copied())
            .chain(crate::files::NAMES.iter().copied())
            .chain(crate::ports::NAMES.iter().copied())
            .chain(crate::codecs::NAMES.iter().copied())
            .chain(crate::syntax::NAMES.iter().copied())
            .filter(|name| exported(name))
        {
            bindings.insert(name, Some(Value::Primitive(name)))?;
        }
        for (name, value) in vm.control.condition_types.iter() {
            if exported(name) {
                bindings.insert(name, Some(value.clone()))?;
            }
        }
        if exported("call/cc") {
            bindings.insert(
                "call/cc",
                Some(Value::Primitive("call-with-current-continuation")),
            )?;
        }
        for name in crate::stdlib::EXPORTS {
            if exported(name) {
                bindings.insert(name, Some(vm.lookup(&vm.global, name)?))?;
            }
        }
        vm.global = vm.heap.alloc(Object::Env {
            parent: None,
            bindings,
        })?;
        vm.control.result = None;
        vm.output.clear();
        // The embedding host is configured after bootstrap. The first user
        // submission must acquire its own ports, including in an interaction.
        vm.current_ports.clear();
        vm.standard_ports.clear();
        vm.stats = Statistics::default();
        vm.try_collect_garbage()?;
        vm.bootstrapping = false;
        vm.realm.library_set = libraries.clone();
        vm.expansion.library_set = libraries;
        result
    }
    pub fn register<F>(&mut self, name: &str, callback: F) -> Result<()>
    where
        F: FnMut(&[Datum]) -> Result<Datum> + Send + 'static,
    {
        if self.running {
            return Err(Error::try_message(
                ErrorKind::State,
                "Cannot register while running",
            ));
        }
        if !matches!(read(name, &self.limits)?.as_slice(), [Datum::Symbol(symbol)] if symbol == name)
        {
            return Err(Error::try_message(
                ErrorKind::Reader,
                "Host name must be an identifier",
            ));
        }
        let index = self.hosts.len();
        // Once the binding is visible, appending its callback must not allocate.
        let callback: Host = <Box<F> as fallible_collections::FallibleBox<F>>::try_new(callback)
            .map_err(|_| Error::allocation_failed("Host callback storage allocation failed"))?;
        self.hosts
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Host callback table allocation failed"))?;
        self.heap
            .set_binding(&self.global, name, Some(Value::Host(index)))?;
        self.hosts.push(callback);
        Ok(())
    }
    pub fn start(&mut self, source: &str) -> Result<()> {
        self.start_named("embedded.ss", source)
    }
    /// 交互会话保留库实例、宏环境与端口；普通文件入口仍使用严格的 R6RS body。
    pub fn enable_interaction(&mut self) -> Result<()> {
        if self.running {
            return Err(Error::try_message(ErrorKind::State, "VM already running"));
        }
        if !self.interactive {
            self.debugger.units += 1;
        }
        self.interactive = true;
        Ok(())
    }
    pub fn set_instruction_budget(&mut self, budget: u64) -> Result<()> {
        if !(1..=1_000_000_000).contains(&budget) {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Budget must be between 1 and 1000000000",
            ));
        }
        if self.running {
            return Err(Error::try_message(ErrorKind::State, "VM already running"));
        }
        self.limits.instructions = budget;
        Ok(())
    }
    /// 兼容旧宿主。若无法分配结果将 panic，受限环境请用 [Self::try_syntax_bindings]。
    pub fn syntax_bindings(&self) -> Vec<String> {
        self.try_syntax_bindings()
            .expect("Cannot allocate syntax binding names")
    }
    /// 返回交互宏名称的独立副本，分配失败后可以在原实例上重试。
    pub fn try_syntax_bindings(&self) -> Result<Vec<String>> {
        self.realm.try_syntax_bindings()
    }
    /// 读取交互命令，保留原执行的取消信号、指令预算和计数。
    /// 缓冲分配或宿主读取失败时保留已提交前缀；恢复资源后可重试。
    /// 更换宿主/当前输入端口或其他读取者改变端口位置会放弃旧前缀。
    /// 非法 UTF-8 和超出 source_bytes 的字符仍被消费，并结束本次前缀。
    pub fn interaction_read_line(&mut self) -> Result<Option<String>> {
        self.invalidate_vm_collection();
        if !self.interactive {
            return Err(Error::try_message(ErrorKind::State, "Not an interaction"));
        }
        let fresh = crate::Cancellation::try_new()?;
        let cancellation = core::mem::replace(&mut self.cancellation, fresh);
        let cancelled = core::mem::replace(&mut self.cancelled, false);
        let budget = core::mem::replace(&mut self.limits.instructions, u64::MAX);
        let instructions = core::mem::replace(&mut self.stats.instructions, 0);
        let result = crate::ports::interaction_line(self);
        self.stats.instructions = instructions;
        self.limits.instructions = budget;
        self.cancelled = cancelled;
        self.cancellation = cancellation;
        result
    }
    pub fn close_interaction(&mut self) -> Result<()> {
        self.interaction_input = None;
        let termination = if self.running {
            self.cancel();
            match self.run_slice(1) {
                Err(e) if e.is_clean_cancellation() => Ok(()),
                Err(e) => Err(e),
                _ => Err(Error::try_message(
                    ErrorKind::State,
                    "Cancelled interaction did not terminate",
                )),
            }
        } else {
            Ok(())
        };
        let termination = crate::error::merge_cleanup(termination, self.close_files());
        let termination = crate::error::merge_cleanup(termination, self.close_expansions());
        #[cfg(feature = "std")]
        {
            let cleanup = self.close_owned_channels();
            crate::error::merge_cleanup(termination, cleanup)
        }
        #[cfg(not(feature = "std"))]
        termination
    }
    fn charge_pending_library_sources(
        &mut self,
        budget: &crate::resources::ResourceBudget,
    ) -> Result<()> {
        // 库按登记顺序计费。某个库超额时，下一次提交继续检查该库。
        for (name, utf8, utf16) in &self.library_source_shapes[self.charged_library_sources..] {
            budget
                .source_shape(name, *utf8, *utf16, &self.cancellation)
                .map_err(|e| e.at_source_start(name))?;
            self.charged_library_sources += 1;
        }
        Ok(())
    }
    fn admit_input_source(&mut self, name: &str, source: &str) -> Result<()> {
        self.begin_submission_cancellation()
            .map_err(|e| e.at_source_start(name))?;
        if !self.bootstrapping {
            if !self.interactive || self.heap.budget.is_none() {
                let budget = crate::resources::ResourceBudget::new(self.limits.resources)?;
                self.attach_budget(Some(budget));
                self.charged_library_sources = 0;
            }
            if let Some(budget) = self.heap.budget.clone() {
                self.charge_pending_library_sources(&budget)?;
                budget
                    .source(name, source, &self.cancellation)
                    .map_err(|e| e.at_source_start(name))?;
            }
        }
        crate::reader::check_source_limit(
            name,
            source,
            self.limits.source_bytes,
            Some(&self.cancellation),
        )
    }
    /// 预览与执行共享交互会话账本；不改变绑定、执行结果或调试状态。
    pub fn inspect_input(&mut self, name: &str, source: &str) -> Result<crate::InputStatus> {
        self.check_native_entry()?;
        if self.running {
            return Err(Error::try_message(ErrorKind::State, "VM already running"));
        }
        self.admit_input_source(name, source)?;
        let mut reader = crate::DatumReader::from_text(
            crate::source_name::copy_name_text(name)?,
            source,
            self.limits.clone(),
            self.cancellation.clone(),
        )?;
        reader.budget = self.heap.budget.clone();
        match reader.read_all() {
            Ok(forms) if forms.is_empty() => Ok(crate::InputStatus::Empty),
            Ok(_) => Ok(crate::InputStatus::Complete),
            Err(error) if error.incomplete => Ok(crate::InputStatus::Incomplete),
            Err(error) => Err(error),
        }
    }
    pub fn start_named(&mut self, name: &str, source: &str) -> Result<()> {
        self.prepare_named(name, source)?.start()
    }

    /// 接受源码并建立位置索引，返回可在当前线程分片读取的提交。
    pub fn prepare_named(&mut self, name: &str, source: &str) -> Result<Submission<'_>> {
        self.check_submission()?;
        self.admit_input_source(name, source)?;
        let source = crate::SourceText::with_cancellation(
            crate::source_name::copy_name_text(name)?,
            source,
            &self.cancellation,
        )?;
        self.source = Some(source.clone());
        self.last_span = None;
        let reader = self
            .submission_reader(source)
            .map_err(|error| self.locate_error(error))?;
        Ok(Submission {
            vm: self,
            reader,
            forms: Vec::new(),
            state: SubmissionState::Reading,
        })
    }
    pub(crate) fn condition_error_text(&self, failure: Error) -> Result<Vec<char>> {
        use core::fmt::{self, Write};
        struct Characters(Vec<char>);
        impl Write for Characters {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                self.0
                    .try_reserve(text.chars().count())
                    .map_err(|_| fmt::Error)?;
                self.0.extend(text.chars());
                Ok(())
            }
        }
        let failure = self.locate_error(failure);
        let mut output = Characters(Vec::new());
        if let Some(span) = &failure.span {
            write!(output, "{span} [{}] ", failure.kind.code())
                .map_err(|_| Error::allocation_failed("Condition location allocation failed"))?;
        }
        output
            .write_str(&failure.message)
            .map_err(|_| Error::allocation_failed("Condition message allocation failed"))?;
        Ok(output.0)
    }
    fn locate_error(&self, mut failure: Error) -> Error {
        if failure.span.is_some() {
            return failure;
        }
        if failure.diagnostic_allocation_failed {
            // 诊断分配已失败，只借用当前指令的位置，不再申请空间或覆盖已有偏移。
            if self.running && failure.offset.is_none() {
                failure.offset = self.last_span.as_ref().map(|span| span.start_byte);
            }
            return failure;
        }
        if self.running {
            return failure.with_span(
                self.last_span
                    .clone()
                    .unwrap_or_else(|| self.debug_event().source),
            );
        }
        let Some(source) = &self.source else {
            return failure;
        };
        let offset = failure.offset.unwrap_or(0);
        failure.with_span(source.span(offset, offset))
    }
    pub(crate) fn check_submission(&self) -> Result<()> {
        self.check_native_entry()?;
        if self.security.mode == crate::SecurityMode::DataOnly {
            return Err(crate::security::security_error(
                "security:profile-denied: evaluation is forbidden in L0 DATA_ONLY mode",
            ));
        }
        if self.running {
            return Err(Error::try_message(ErrorKind::State, "VM already running"));
        }
        if self.interactive && self.debugger.units >= 10000 {
            return Err(Error::try_message(
                ErrorKind::State,
                "Interaction unit limit exceeded; reset the session",
            ));
        }
        #[cfg(feature = "std")]
        if self.interactive && self.cleanup_failure_count != 0 {
            return Err(Error::try_message(
                ErrorKind::State,
                "Resource cleanup failed; reset the session",
            ));
        }
        Ok(())
    }
    fn submission_reader(&mut self, source: crate::SourceText) -> Result<crate::DatumReader> {
        #[cfg(feature = "std")]
        {
            self.operation_identity.advance_generation()?;
        }
        self.cancellation.check()?;
        self.output.clear();
        self.error_output.clear();
        self.capture_bytes = Default::default();
        self.host_output_bytes = 0;
        self.host_finished = false;
        if !self.interactive {
            self.close_files()?;
        }
        crate::reader::check_source_limit(
            &source.identity().name,
            source.text(),
            self.limits.source_bytes,
            Some(&self.cancellation),
        )?;
        let mut reader =
            crate::DatumReader::from_source(source, self.limits.clone(), self.cancellation.clone());
        reader.budget = self.heap.budget.clone();
        Ok(reader)
    }

    async fn start_forms(
        &mut self,
        locations: Vec<crate::LocatedDatum>,
        steps: NonZeroUsize,
    ) -> Result<()> {
        if !self.interactive {
            self.control.library_initializers.clear();
            self.library_states.clear();
        }
        let expansion = &mut self.expansion;
        expansion.locations = locations;
        expansion.used = 0;
        expansion.security = if self.security.is_trusted() {
            None
        } else {
            Some(self.security.clone())
        };
        expansion.filesystem = if self.security.allow_filesystem {
            self.files.filesystem.clone()
        } else {
            None
        };
        expansion.cancellation = self.cancellation.clone();
        expansion.native_functions = if self.security.allows_native_host() {
            self.native_functions.clone()
        } else {
            Default::default()
        };
        expansion.native_domain = self.native_domain.clone();
        expansion.host_io = if self.security.allow_host_io {
            self.host_io.clone()
        } else {
            None
        };
        expansion.budget = self.heap.budget.clone();
        debug_assert!(self.output.is_empty() && self.error_output.is_empty());
        let mut capture = CompilationCapture {
            expansion,
            output: &mut self.output,
            error_output: &mut self.error_output,
            limit: self.limits.output_bytes,
            close_on_drop: !self.interactive,
        };
        let program = if self.interactive {
            compiler::compile_interaction_sliced(
                &self.limits,
                self.realm.clone(),
                &self.library_locations,
                &self.native_libraries,
                capture.expansion,
                steps,
            )
            .await
        } else {
            compiler::compile_libraries_sliced(
                &self.limits,
                &self.library_locations,
                capture.expansion,
                &self.native_libraries,
                steps,
            )
            .await
        };
        capture.close_on_drop = false;
        drop(capture);
        let program = match program {
            Ok(program) => program,
            Err(error) => {
                if !self.interactive {
                    return crate::error::merge_cleanup(Err(error), self.close_expansions());
                }
                return Err(error);
            }
        };
        if self.interactive {
            self.check_interaction_imports(&program, &mut compiler::CompileSlice::new(steps))
                .await?;
        }
        let base = self.retain_program_sliced(program, true, steps).await?;
        if !self.interactive || self.current_ports.is_empty() {
            crate::ports::reset(self)?;
        }
        self.start_frames(Frame::Code {
            function: base,
            ip: 0,
            env: self.global.clone(),
            stack: Vec::new(),
        })?;
        self.retire_reset_control_values();
        self.exit_status = None;
        if self.interactive {
            self.debugger.advance_submission(self.stats.instructions)?;
            self.debugger.max_frames = self.debugger.max_frames.max(self.stats.max_frames);
        }
        self.stats = Statistics::default();
        self.stats.instructions = self.expansion.used;
        self.retire_debug_failure();
        self.debugger.submitted();
        self.running = true;
        Ok(())
    }
    /// 指定程序参数。每次 command-line 调用都返回独立、可变的快照。
    pub fn set_command_line(&mut self, arguments: Vec<String>) -> Result<()> {
        if self.running {
            return Err(Error::try_message(ErrorKind::State, "VM already running"));
        }
        crate::programs::validate(&arguments)?;
        self.command_line = arguments;
        Ok(())
    }
    /// 为无 OS 的设备注入文件系统；None 显式撤销文件能力。
    pub fn set_filesystem(
        &mut self,
        filesystem: Option<alloc::sync::Arc<dyn crate::files::FileSystem>>,
    ) -> Result<()> {
        self.set_filesystem_handle(filesystem.map(Into::into))
    }

    /// 接入内建或宿主文件系统句柄；None 撤销能力。替换前关闭旧文件。
    pub fn set_filesystem_handle(
        &mut self,
        filesystem: Option<crate::FileSystemHandle>,
    ) -> Result<()> {
        if self.running {
            return Err(Error::try_message(ErrorKind::State, "VM already running"));
        }
        self.close_files()?;
        self.files.filesystem = filesystem;
        Ok(())
    }
    pub(crate) fn retain_program(
        &mut self,
        program: compiler::Program,
        unit: bool,
    ) -> Result<usize> {
        crate::arithmetic_slice::finish(self.retain_program_sliced(
            program,
            unit,
            NonZeroUsize::MAX,
        ))
    }

    async fn retain_program_sliced(
        &mut self,
        mut program: compiler::Program,
        unit: bool,
        steps: NonZeroUsize,
    ) -> Result<usize> {
        let mut slice = compiler::CompileSlice::new(steps);
        if self
            .installed_instructions
            .saturating_add(program.instructions)
            > self.limits.code_instructions
        {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Retained bytecode limit exceeded",
            ));
        }
        let base = self
            .code_base_sliced(program.functions.len(), &mut slice)
            .await?;
        let epoch = self.next_code_epoch()?;
        self.relocate_functions_sliced(&mut program.functions, base, epoch, 0, &mut slice)
            .await?;
        self.reserve_install_slots(base, program.functions.len())?;
        let initializers = self
            .stage_library_initializers(&program.initializers, base, 0, &mut slice)
            .await?;
        let last_code = program
            .functions
            .len()
            .checked_sub(1)
            .map(|last| base + last);
        let library_count = initializers.len();
        self.publish_code_sliced(base, program.functions, initializers, &mut slice)
            .await?;
        self.control.last_code = last_code;
        if !self.bootstrapping {
            self.debugger.units += usize::from(unit) + library_count;
        }
        self.realm = program.realm;
        Ok(base)
    }
    /// 注册独立库源码；库依赖仅在程序或 environment 显式导入时初始化。
    pub fn add_library_source(&mut self, source: &str) -> Result<()> {
        self.add_library_source_named("library.ss", source)
    }
    pub fn add_library_source_named(&mut self, name: &str, source: &str) -> Result<()> {
        if !self.security.allow_user_libraries {
            return Err(crate::security::security_error(
                "security:library-denied: user libraries are disabled by security policy",
            ));
        }
        if self.running {
            return Err(Error::try_message(
                ErrorKind::State,
                "Cannot register library during execution",
            ));
        }
        let session_budget = self.heap.budget.clone().filter(|_| self.interactive);
        self.cancellation
            .check()
            .map_err(|e| e.at_source_start(name))?;
        let utf16 = crate::source::utf16_length(source, &self.cancellation)
            .map_err(|e| e.at_source_start(name))?;
        if let Some(budget) = &session_budget {
            self.charge_pending_library_sources(budget)?;
            budget
                .source_shape(name, source.len(), utf16, &self.cancellation)
                .map_err(|e| e.at_source_start(name))?;
        }
        let reader_name = crate::source_name::copy_name_text(name)?;
        let mut reader = crate::DatumReader::with_cancellation(
            reader_name,
            source,
            self.limits.clone(),
            self.cancellation.clone(),
        )?;
        reader.budget = session_budget.clone();
        let forms = reader.read_all()?;
        if let Some(budget) = &session_budget {
            let bytes = core::mem::size_of_val(forms.as_slice())
                .saturating_add(core::mem::size_of::<(String, usize, usize)>())
                .saturating_add(name.len());
            budget.reserve(bytes as u64, 0, 0, forms.len() as u64)?;
        }
        self.library_locations
            .try_reserve(forms.len())
            .map_err(|_| Error::allocation_failed("Library location allocation failed"))?;
        self.library_source_shapes
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Library source metadata allocation failed"))?;
        self.cancellation
            .check()
            .map_err(|e| e.at_source_start(name))?;
        self.library_source_shapes.push((
            reader.source().identity().name.clone(),
            source.len(),
            utf16,
        ));
        self.library_locations.extend(forms);
        if session_budget.is_some() {
            self.charged_library_sources += 1;
        }
        Ok(())
    }
    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.cancellation.cancel();
    }
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Zero-allocation check whether `name` is bound to a callable procedure in
    /// the VM's top-level environment (avoids compiling a probe expression per actor).
    pub fn is_global_procedure(&self, name: &str) -> bool {
        let Ok(value) = self.lookup(&self.global, name) else {
            return false;
        };
        match value {
            Value::Primitive(_) | Value::Host(_) | Value::NativeHost(_) => true,
            Value::Object(_) => matches!(
                self.heap.get(&value),
                Ok(Object::Closure { .. } | Object::CaseClosure(_) | Object::Native(_))
            ),
            _ => false,
        }
    }
    pub fn statistics(&self) -> &Statistics {
        &self.stats
    }
    pub(crate) fn in_expansion(&self) -> bool {
        self.activation != 0
    }
    fn begin_submission_cancellation(&mut self) -> Result<()> {
        self.spare_operands = [const { Bundle::new() }; 8];
        self.spare_operand_count = 0;
        self.cancelled = false;
        if !self.external_cancellation {
            if self.interactive {
                // 交互信号处理器持有同一标志，预览和编译不能更换其身份。
                self.cancellation.reset_owned();
            } else {
                self.cancellation = crate::Cancellation::try_new()?;
            }
        }
        self.cancellation.check()
    }
    pub fn set_cancellation(&mut self, token: crate::Cancellation) -> Result<()> {
        if self.running {
            return Err(Error::try_message(
                ErrorKind::State,
                "Cannot change cancellation while running",
            ));
        }
        self.cancellation = token;
        self.external_cancellation = true;
        Ok(())
    }
    pub(crate) fn start_call(&mut self, procedure: Value, arguments: Bundle) -> Result<()> {
        self.check_native_entry()?;
        if self.running {
            return Err(Error::try_message(ErrorKind::State, "VM already running"));
        }
        #[cfg(feature = "std")]
        {
            self.operation_identity.advance_generation()?;
        }
        if arguments.len() > 4096 {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Too many host arguments",
            ));
        }
        self.drain_execution_retirement(None)?;
        self.begin_submission_cancellation()?;
        self.clear_frames();
        self.retire_reset_control_values();
        self.output.clear();
        self.error_output.clear();
        self.capture_bytes = Default::default();
        self.host_output_bytes = 0;
        self.host_finished = false;
        self.control.result = None;
        self.exit_status = None;
        if self.interactive {
            self.debugger.advance_submission(self.stats.instructions)?;
            self.debugger.max_frames = self.debugger.max_frames.max(self.stats.max_frames);
        }
        self.stats = Statistics::default();
        self.control.pending = Some((procedure, arguments));
        self.running = true;
        Ok(())
    }
    pub(crate) fn charge_work(&self, work: u64) -> Result<()> {
        self.cancellation.check()?;
        if self.cancelled {
            return Err(Error::try_message(
                ErrorKind::Cancelled,
                "Evaluation cancelled",
            ));
        }
        if let Some(budget) = &self.heap.budget {
            budget.work(work)?;
        }
        Ok(())
    }
    pub(crate) fn charge(&mut self, work: u64) -> Result<()> {
        self.charge_work(work)?;
        let total = self
            .stats
            .instructions
            .checked_add(work)
            .filter(|n| *n <= self.limits.instructions)
            .ok_or_else(|| {
                Error::try_message(ErrorKind::Resource, "Instruction budget exhausted")
            })?;
        self.stats.instructions = total;
        Ok(())
    }
    pub fn eval(&mut self, source: &str) -> Result<Evaluation> {
        self.eval_named("embedded.ss", source)
    }
    pub fn eval_named(&mut self, name: &str, source: &str) -> Result<Evaluation> {
        self.start_named(name, source)?;
        loop {
            #[cfg(feature = "std")]
            if crate::ThreadInterrupt::is_current_interrupted() {
                self.cancel();
            }
            match self.run_slice(4096)? {
                RunState::Complete(result) => return Ok(result),
                #[cfg(feature = "std")]
                RunState::Waiting { .. } => self.wait_for_host(),
                RunState::Yielded => {}
            }
        }
    }
    pub fn run_slice(&mut self, budget: u64) -> Result<RunState> {
        self.dispatch_slice(budget, false)
    }
    /// Primitive unit tests count mutator dispatches, separately from GC pages.
    /// Keep the public scheduler in the loop; drain maintenance (including final
    /// GC) without treating a maintenance-only Yielded as a primitive step.
    #[cfg(test)]
    pub(crate) fn run_language_slice_for_test(&mut self, budget: u64) -> Result<RunState> {
        assert!(budget > 0);
        for _ in 0..budget {
            let instructions = self.stats.instructions;
            let mut advanced = false;
            for _ in 0..100_000 {
                let state = self.run_slice(1)?;
                if !matches!(state, RunState::Yielded) || self.debugger.paused() {
                    return Ok(state);
                }
                if self.stats.instructions != instructions && self.control.result.is_none() {
                    advanced = true;
                    break;
                }
            }
            assert!(advanced, "GC maintenance prevented primitive progress");
        }
        Ok(RunState::Yielded)
    }
    pub(crate) fn dispatch_slice(
        &mut self,
        budget: u64,
        stop_at_host_boundary: bool,
    ) -> Result<RunState> {
        self.check_native_entry()?;
        if budget == 0 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Slice must be positive",
            ));
        }
        if !self.running {
            return Err(Error::try_message(ErrorKind::State, "VM is not running"));
        }
        let mut prepared_failure = None;
        let mut outcome = self.run_inner(budget, stop_at_host_boundary, &mut prepared_failure);
        if let Err(failure) = outcome {
            let failure = self.abort_opening(failure);
            let mut failure = self.locate_error(failure);
            if !failure.diagnostic_allocation_failed && failure.calls.is_none() {
                self.attach_call_trace(&mut failure);
            }
            self.retire_debug_failure();
            if !failure.diagnostic_allocation_failed {
                let snapshot = if let Some(mut text) = prepared_failure {
                    // 错误位置在返回时确定。正文和位置所需空间已按片预留。
                    failure
                        .write_location(&mut text)
                        .expect("formatting into String");
                    self.snapshot_with_failure(Some(&failure), text)
                } else {
                    self.debug_snapshot(Some(&failure))
                };
                match <Box<_> as fallible_collections::FallibleBox<_>>::try_new(snapshot) {
                    Ok(snapshot) => self.debugger.failure = Some(snapshot),
                    Err(_) => failure.diagnostic_allocation_failed = true,
                }
            }
            self.debugger.failed();
            if self.interactive && !failure.diagnostic_allocation_failed {
                let control = &mut *self.control;
                for frame in control
                    .diagnostic_frame
                    .iter()
                    .chain(control.frames.iter().rev())
                {
                    if let Frame::Code { function, env, .. } = frame {
                        if control.debug_failure_frames.try_reserve(1).is_err() {
                            failure.diagnostic_allocation_failed = true;
                            break;
                        }
                        control.debug_failure_frames.push((*function, env.clone()));
                    }
                }
            }
            let retired = execution_retirement::RetiredExecution::diagnostic(
                self.control.diagnostic_frame.take(),
            );
            outcome = Err(failure);
            #[cfg(feature = "std")]
            if let Some(token) = self.host_wait.take() {
                let failure = outcome.err().unwrap();
                outcome =
                    Err(self.abandon_operation(token, crate::PendingState::Cancelled, failure));
            }
            if self.activation == 0 && !self.interactive {
                outcome = crate::error::merge_cleanup(outcome, self.close_files());
                outcome = crate::error::merge_cleanup(outcome, self.close_expansions());
            }
            self.retire_error_execution(retired);
            self.running = false;
            // 先交付原错误和终止状态；堆回收由显式维护或下一次提交接续。
            // 此处不申请工作区，也不改变关闭/刷新失败合并的顺序。
            self.deferred_collection = true;
            self.stats.collections = self.heap.collections;
            self.stats.heap_objects = self.heap.live;
            self.stats.heap_bytes = self.heap.bytes;
            if let Err(flush) = self.finish_host_io() {
                outcome = crate::error::merge_cleanup(outcome, Err(flush));
            }
        }
        outcome.map_err(|failure| self.locate_error(failure))
    }
    fn run_inner(
        &mut self,
        budget: u64,
        _stop_at_host_boundary: bool,
        prepared_failure: &mut Option<String>,
    ) -> Result<RunState> {
        #[cfg(feature = "std")]
        let budget = if _stop_at_host_boundary && self.host_wait.is_some() {
            1
        } else {
            budget
        };
        let cancellation = self.cancellation.clone();
        for _ in 0..budget {
            self.cancellation.check()?;
            if self.cancelled {
                return Err(Error::try_message(
                    ErrorKind::Cancelled,
                    "Evaluation cancelled",
                ));
            }
            if self.heap.advance_vector_fill() || self.heap.advance_scalar_fill() {
                continue;
            }
            if self.deferred_collection {
                self.poll_vm_collection(Some(&cancellation))?;
                continue;
            }
            if self.has_debug_retirement() {
                self.advance_debug_retirement();
                continue;
            }
            if self.has_native_retirement() {
                self.advance_native_retirement();
                continue;
            }
            if self.has_reset_retirement() {
                // Retirement must not postpone an already exhausted instruction
                // budget for a new step; finishing an earlier transfer is free.
                if !self.control.delivery_pending
                    && !self.control.pending_successor
                    && self.control.dynamic_update.is_none()
                    && self.control.result.is_none()
                    && self.stats.instructions >= self.limits.instructions
                {
                    self.charge(1)?;
                }
                self.advance_reset_retirement(Some(&cancellation))?;
                continue;
            }
            if self.control.dynamic_update.is_some() {
                self.advance_dynamic_update()?;
                self.retire_completed_diagnostic();
                continue;
            }
            if self.has_admission_retirement() {
                self.advance_admission_retirement(Some(&cancellation))?;
                continue;
            }
            if self.control.result.is_some() && !self.control.delivery_pending {
                if !self.finishing {
                    self.prepare_finish()?;
                    self.finishing = true;
                    self.begin_vm_collection(Some(&cancellation))?;
                }
                if self.poll_vm_collection(Some(&cancellation))? {
                    return self.finish();
                }
                continue;
            }
            if self.interactive
                && self.native_work.is_none()
                && self.debugger.active()
                && self.debugger.paused()
            {
                return Ok(RunState::Yielded);
            }
            if !self.control.delivery_pending
                && !self.control.pending_successor
                && self.stats.instructions >= self.limits.instructions
            {
                self.charge(1)?;
            }
            #[cfg(feature = "std")]
            if let Some(token) = &self.host_wait {
                if !token.ready() {
                    return Ok(RunState::Waiting {
                        remaining: token.remaining(),
                    });
                }
            }
            if (self.collection.is_some()
                || self.since_gc >= self.limits.gc_interval
                || self.heap.live >= self.gc_objects
                || self.heap.bytes >= self.gc_bytes)
                && !self.poll_vm_collection(Some(&cancellation))?
            {
                continue;
            }
            if self.interactive
                && !self.control.delivery_pending
                && !self.control.pending_successor
                && self.native_work.is_none()
                && self.debugger.active()
            {
                let event = self.try_debug_event()?;
                let breakpoint = self.debug_alias_breakpoint();
                if self.debugger.before(event, breakpoint)? {
                    return Ok(RunState::Yielded);
                }
            }
            if !self.control.delivery_pending && !self.control.pending_successor {
                self.charge(1)?;
                self.since_gc += 1;
            }
            if let Err(error) = self.step(prepared_failure) {
                let error = self.abort_opening(error);
                if let Some((target, _, _)) = &self.control.expansion_escape {
                    if target.activation == self.activation {
                        *prepared_failure = None;
                        let (target, values, dynamic) =
                            self.control.expansion_escape.take().unwrap();
                        self.replace_reset_dynamic(dynamic);
                        self.transfer(target, values)?;
                        continue;
                    }
                    return Err(error);
                }
                if matches!(
                    error.kind,
                    ErrorKind::Resource
                        | ErrorKind::Cancelled
                        | ErrorKind::Uncaught
                        | ErrorKind::State
                        | ErrorKind::Fatal
                ) || crate::security::is_security_error(&error)
                    || !self
                        .control
                        .dynamic
                        .iter()
                        .any(|c| matches!(c.kind, DynamicKind::Handler(_)))
                {
                    return Err(error);
                }
                *prepared_failure = None;
                let kind = match error.kind {
                    ErrorKind::Unbound => "&undefined",
                    ErrorKind::Reader => "&lexical",
                    ErrorKind::Compile | ErrorKind::Syntax => "&syntax",
                    ErrorKind::Unsupported | ErrorKind::Restriction => {
                        "&implementation-restriction"
                    }
                    _ => "&assertion",
                };
                let condition = if let Some(condition) = &error.condition {
                    self.roots.get(condition)?
                } else {
                    let chars = self.condition_error_text(error)?;
                    self.failure_condition_chars(kind, chars, None, &[])?
                };
                self.raise(condition, false)?;
                self.control.diagnostic_frame = None;
            }
            self.record_control_usage()?;
            self.files.commit_opening();
            self.retire_completed_diagnostic();
            // A host can publish completion before its callback returns. Give the
            // executor a chance to observe a pause before retiring that operation.
            #[cfg(feature = "std")]
            if _stop_at_host_boundary && self.host_wait.is_some() {
                break;
            }
        }
        if self.control.result.is_some() {
            Ok(RunState::Yielded)
        } else {
            #[cfg(feature = "std")]
            if self.host_wait.is_some() && self.stats.instructions >= self.limits.instructions {
                self.charge(1)?;
            }
            #[cfg(feature = "std")]
            if let Some(token) = &self.host_wait {
                if _stop_at_host_boundary && token.ready() {
                    return Ok(RunState::Yielded);
                }
                return Ok(RunState::Waiting {
                    remaining: token.remaining(),
                });
            }
            Ok(RunState::Yielded)
        }
    }
    pub(crate) fn close_expansions(&mut self) -> Result<()> {
        self.expansion.close_into(
            &mut self.output,
            &mut self.error_output,
            self.limits.output_bytes,
        )
    }
    fn record_control_usage(&mut self) -> Result<()> {
        let stack = self.operand_values
            + self
                .control
                .pending
                .as_ref()
                .map_or(0, |(_, values)| values.len() + 1);
        self.stats.max_frames = self.stats.max_frames.max(self.control.frames.len());
        self.stats.max_stack = self.stats.max_stack.max(stack);
        if self.control.frames.len() > self.limits.frames || stack > self.limits.stack_values {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Frame or operand stack limit exceeded",
            ));
        }
        Ok(())
    }
    fn prepare_finish(&mut self) -> Result<()> {
        self.finish_host_io()?;
        if self.activation == 0 && !self.interactive {
            let files = self.close_files();
            crate::error::merge_cleanup(files, self.close_expansions())?;
        }
        Ok(())
    }
    fn finish(&mut self) -> Result<RunState> {
        self.discard_vm_collection();
        self.finishing = false;
        if self.security.require_pure_data_result {
            let max_depth = self.security.max_result_depth;
            let max_nodes = self.security.max_result_nodes;
            let max_bytes = self.security.max_result_bytes;
            let results: Vec<Value> = self.control.result.as_ref().unwrap().clone();
            for value in &results {
                crate::security::verify_value_pure_data(
                    self, value, max_depth, max_nodes, max_bytes,
                )?;
            }
        }
        let mut values = Vec::new();
        let mut print_failures: Option<Box<Vec<(usize, Error)>>> = None;
        for value in self.control.result.as_ref().unwrap() {
            if *value != Value::Unspecified {
                values
                    .try_reserve(1)
                    .map_err(|_| Error::allocation_failed("Result text list allocation failed"))?;
                match self.render_internal(value, false, false) {
                    Ok(text) => values.push(text),
                    Err(error) if error.kind == ErrorKind::Assertion => {
                        let errors = match &mut print_failures {
                            Some(errors) => errors,
                            None => print_failures.insert(
                                <Box<_> as fallible_collections::FallibleBox<_>>::try_new(
                                    Vec::new(),
                                )
                                .map_err(|_| {
                                    Error::allocation_failed(
                                        "Result print error storage allocation failed",
                                    )
                                })?,
                            ),
                        };
                        errors.try_reserve(1).map_err(|_| {
                            Error::allocation_failed("Result print error storage allocation failed")
                        })?;
                        errors.push((values.len(), error));
                        let root = self.roots.keep(value.clone())?;
                        values.push(self.debug_preview(&root)?);
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        self.stats.collections = self.heap.collections;
        self.stats.heap_objects = self.heap.live;
        self.stats.heap_bytes = self.heap.bytes;
        self.running = false;
        let result = self.control.result.as_ref().unwrap();
        let mut objects = Vec::new();
        objects
            .try_reserve_exact(result.len())
            .map_err(|_| Error::allocation_failed("Result handle list allocation failed"))?;
        for value in result {
            objects.push(self.roots.keep(value.clone())?);
        }
        Ok(RunState::Complete(Evaluation {
            resources: self.resources(),
            values,
            print_failures,
            objects,
            output: Self::copy_result_output(&self.output)?,
            error_output: Self::copy_result_output(&self.error_output)?,
            exit_status: self.exit_status,
            statistics: self.stats.clone(),
        }))
    }
    fn copy_result_output(text: &str) -> Result<String> {
        let mut copy = String::new();
        copy.try_reserve_exact(text.len())
            .map_err(|_| Error::allocation_failed("Result output allocation failed"))?;
        copy.push_str(text);
        Ok(copy)
    }
    /// 错误出口是否还有待执行的堆回收；查询不驱动维护。
    pub fn has_deferred_collection(&self) -> bool {
        self.deferred_collection
    }
    /// 最多推进 steps 个 GC 维护块。Pending 后继续调用；Ready 表示收集完成。
    /// 可在空闲、失败、取消或运行中的 VM 上显式驱动；不执行 Scheme、不刷新宿主流。
    /// 与同步显式 GC 一样，不受已取消的执行令牌阻止。中途写入会撤销旧扫描并重启。
    /// 失败保留待回收标记和活跃对象，解除资源拒绝后可重试。
    pub fn collect_garbage_slice(&mut self, steps: NonZeroUsize) -> Result<Poll<()>> {
        self.check_native_entry()?;
        self.collection_slice(steps, None)
    }
    fn collection_slice(
        &mut self,
        steps: NonZeroUsize,
        token: Option<&crate::Cancellation>,
    ) -> Result<Poll<()>> {
        for _ in 0..steps.get() {
            if self.poll_vm_collection(token)? {
                return Ok(Poll::Ready(()));
            }
        }
        Ok(Poll::Pending)
    }
    pub fn collect_garbage(&mut self) {
        self.collect();
    }
    fn collect(&mut self) {
        // Compatibility entry point: an incomplete trace never sweeps. Callers
        // requiring the allocation error use try_collect_garbage instead.
        let _ = self.try_collect_garbage();
    }
    /// Collect unreachable objects and code, reporting workspace allocation failure.
    /// An incomplete trace preserves all objects. A retry starts a fresh mark epoch.
    pub fn try_collect_garbage(&mut self) -> Result<()> {
        self.collect_with_cancellation(None)
    }
    fn collect_with_cancellation(
        &mut self,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<()> {
        self.drain_execution_retirement(cancellation)?;
        self.discard_vm_collection();
        while !self.poll_vm_collection(cancellation)? {}
        Ok(())
    }
    fn stack(&mut self) -> Result<&mut Vec<Bundle>> {
        match self.control.frames.last_mut() {
            Some(Frame::Code { stack, .. }) => Ok(stack),
            _ => Err(Error::try_message(ErrorKind::State, "Missing code frame")),
        }
    }
    fn pop_bundle(&mut self) -> Result<Bundle> {
        let values = self
            .stack()?
            .pop()
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Empty operand stack"))?;
        self.operand_values -= values.len();
        Ok(values)
    }
    fn pop(&mut self) -> Result<Value> {
        let mut values = self.pop_bundle()?;
        let value = Self::single_operand(&mut values)?;
        self.recycle_operand(values);
        Ok(value)
    }

    fn single_operand(values: &mut Bundle) -> Result<Value> {
        if values.len() != 1 {
            return Err(Error::try_formatted_message(
                ErrorKind::Values,
                format_args!("Expected one value, got {}", values.len()),
            ));
        }
        Ok(values.pop().unwrap())
    }
    fn recycle_operand(&mut self, mut values: Bundle) {
        if values.capacity() == 1 && self.spare_operand_count < self.spare_operands.len() {
            values.clear();
            self.spare_operands[self.spare_operand_count] = values;
            self.spare_operand_count += 1;
        }
    }
    fn operand_workspace<T>(&self, count: usize) -> Result<Vec<T>> {
        self.charge_work(0)?;
        let bytes = count
            .checked_mul(core::mem::size_of::<T>())
            .ok_or_else(|| {
                Error::try_message(ErrorKind::Resource, "Operand workspace size overflow")
            })?;
        if let Some(budget) = &self.heap.budget {
            budget.reserve(bytes as u64, 0, 0, (count / 16) as u64)?;
        }
        let mut buffer = Vec::new();
        buffer
            .try_reserve_exact(count)
            .map_err(|_| Error::allocation_failed("Operand workspace allocation failed"))?;
        Ok(buffer)
    }
    fn push(&mut self, value: Value) -> Result<()> {
        let mut values = if self.spare_operand_count > 0 {
            self.spare_operand_count -= 1;
            core::mem::take(&mut self.spare_operands[self.spare_operand_count])
        } else {
            let mut values = Bundle::new();
            if let Some(budget) = &self.heap.budget {
                budget.allocate(24)?;
            }
            values
                .try_reserve_exact(1)
                .map_err(|_| Error::allocation_failed("Operand value allocation failed"))?;
            values
        };
        values.push(value);
        self.push_bundle(values)
    }
    fn push_bundle(&mut self, values: Bundle) -> Result<()> {
        let count = values.len();
        let prepared = self.stack().and_then(|stack| {
            stack
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Operand stack allocation failed"))
        });
        if let Err(error) = prepared {
            return Err(
                self.reject_admission(retirement::RetiredContinuation::values(values), error)
            );
        }
        // The preceding preparation checked the frame and cannot mutate it.
        self.stack().expect("prepared operand stack").push(values);
        self.operand_values += count;
        Ok(())
    }
    fn defer_delivery(&mut self, values: Bundle) {
        // One return control frame per dispatch. The existing result slot is
        // traced across GC and nested expansion, but is not yet a final result.
        debug_assert!(self.control.result.is_none());
        self.control.result = Some(values);
        self.control.delivery_pending = true;
    }
    fn resume_delivery(&mut self) -> Result<()> {
        self.control.delivery_pending = false;
        let values = self.control.result.take().expect("pending delivery values");
        self.deliver(values)
    }
    fn deliver(&mut self, values: Bundle) -> Result<()> {
        // Keep every unconsumed local owned until the outcome is known. Only
        // leaf metadata may fall out of scope on an error; large inputs retire.
        let mut values = Some(values);
        let mut frame = None;
        let outcome = (|| {
            match self.control.frames.last() {
                Some(Frame::Code { .. }) => self.push_bundle(values.take().unwrap())?,
                Some(Frame::Receiver(_)) => {
                    let Some(Frame::Receiver(consumer)) = self.pop_frame() else {
                        unreachable!()
                    };
                    self.control.pending = Some((consumer, values.take().unwrap()));
                }
                Some(_) => {
                    frame = self.pop_frame();
                    match frame.as_mut().unwrap() {
                        Frame::WindEnter(context, thunk) => {
                            primitives::check_procedure(self, thunk)?;
                            let mut copied = self.copy_dynamic(core::slice::from_ref(context))?;
                            self.push_dynamic(copied.pop().unwrap())?;
                            let Frame::WindEnter(context, thunk) = frame.take().unwrap() else {
                                unreachable!()
                            };
                            self.push_frame(Frame::WindExit(context))?;
                            self.control.pending = Some((thunk, Vec::new()));
                        }
                        Frame::WindExit(_) => {
                            let Frame::WindExit(context) = frame.take().unwrap() else {
                                unreachable!()
                            };
                            self.remove_dynamic(context.id);
                            let DynamicKind::Wind {
                                after, handlers, ..
                            } = context.kind
                            else {
                                unreachable!()
                            };
                            self.set_handlers_then(
                                handlers,
                                dynamic_successor::Successor::preserve(
                                    values.take().unwrap(),
                                    after,
                                ),
                            );
                        }
                        Frame::Preserve(_) => {
                            let Frame::Preserve(saved) = frame.take().unwrap() else {
                                unreachable!()
                            };
                            self.defer_delivery(saved);
                        }
                        Frame::ReaderPeek { .. } => {
                            let Frame::ReaderPeek {
                                owner,
                                offset,
                                token,
                                buffer,
                            } = frame.take().unwrap()
                            else {
                                unreachable!()
                            };
                            let results = self.list(values.as_ref().unwrap(), Value::Nil, true)?;
                            crate::custom_ports::call(
                                self,
                                "%custom-read-result",
                                return_bundle([owner.clone(), token, buffer, results])?,
                            )?;
                            let offset = self.num(Number::Exact(
                                num_rational::BigRational::from_integer(offset.into()),
                            ))?;
                            self.control.pending = Some((
                                Value::Primitive("%port-custom-peek"),
                                return_bundle([owner, offset])?,
                            ));
                        }
                        Frame::LibraryInitialized(_) => {
                            let Frame::LibraryInitialized(library) = frame.take().unwrap() else {
                                unreachable!()
                            };
                            self.complete_library_initialization(library)?;
                        }
                        Frame::HandlerExit(_) => {
                            let Frame::HandlerExit(id) = frame.take().unwrap() else {
                                unreachable!()
                            };
                            self.remove_dynamic(id);
                            self.defer_delivery(values.take().unwrap());
                        }
                        Frame::Raised { continuable, .. } => {
                            if *continuable {
                                let Frame::Raised { dynamic, .. } = frame.take().unwrap() else {
                                    unreachable!()
                                };
                                self.replace_reset_dynamic(dynamic);
                                self.defer_delivery(values.take().unwrap());
                            } else {
                                let condition = self.failure_condition(
                                    "&non-continuable",
                                    "Non-continuable exception handler returned",
                                    None,
                                    values.as_ref().unwrap(),
                                )?;
                                self.raise(condition, false)?;
                            }
                        }
                        Frame::Transfer { entering, .. } => {
                            if let Some(context) = entering.take() {
                                self.push_dynamic(context)?;
                            }
                            let Frame::Transfer { target, values, .. } = frame.take().unwrap()
                            else {
                                unreachable!()
                            };
                            self.transfer(*target, values)?;
                        }
                        _ => unreachable!(),
                    }
                }
                None => self.control.result = values.take(),
            }
            Ok(())
        })();
        if let Some(frame) = frame {
            self.retire_return_frame(frame);
        }
        if let Some(values) = values {
            self.retire_delivery_values(values);
        }
        outcome
    }
    fn handlers(&self) -> Result<Vec<Dynamic>> {
        self.charge_work(self.control.dynamic.len() as u64)?;
        let count = self
            .control
            .dynamic
            .iter()
            .filter(|context| matches!(context.kind, DynamicKind::Handler(_)))
            .count();
        if let Some(budget) = &self.heap.budget {
            budget.allocate(16u64.saturating_add((count as u64).saturating_mul(48)))?;
        }
        let mut handlers = Vec::new();
        handlers
            .try_reserve_exact(count)
            .map_err(|_| Error::allocation_failed("Handler snapshot allocation failed"))?;
        handlers.extend(
            self.control
                .dynamic
                .iter()
                .filter(|context| matches!(context.kind, DynamicKind::Handler(_)))
                .cloned(),
        );
        Ok(handlers)
    }
    fn context(&mut self, kind: DynamicKind) -> Result<Dynamic> {
        self.dynamic_id = self.dynamic_id.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Dynamic extent identity exhausted")
        })?;
        Ok(Dynamic {
            id: self.dynamic_id,
            kind,
        })
    }
    // 钩子也由派发循环调用；钩子中的续延跳转可以直接替换整个传递过程。
    fn transfer(&mut self, target: Continuation, values: Bundle) -> Result<()> {
        let mut target = Some(target);
        let mut values = Some(values);
        let mut entering = None;
        let outcome = (|| {
            let destination = target.as_ref().unwrap();
            let bytes = self
                .control
                .dynamic
                .iter()
                .chain(&destination.dynamic)
                .fold(48usize, |bytes, context| {
                    bytes.saturating_add(context.logical_bytes())
                });
            self.charge_work((bytes as u64).div_ceil(48))?;
            let winds = self
                .control
                .dynamic
                .iter()
                .filter(|context| matches!(context.kind, DynamicKind::Wind { .. }));
            let destination = destination
                .dynamic
                .iter()
                .filter(|context| matches!(context.kind, DynamicKind::Wind { .. }));
            let current_count = winds.clone().count();
            let destination_count = destination.clone().count();
            let common = winds
                .zip(destination)
                .take_while(|(a, b)| a.id == b.id)
                .count();
            self.clear_frames();
            if current_count > common {
                let index = self
                    .control
                    .dynamic
                    .iter()
                    .rposition(|context| matches!(context.kind, DynamicKind::Wind { .. }))
                    .unwrap();
                let context = self.take_dynamic(index);
                if let DynamicKind::Wind {
                    after, handlers, ..
                } = context.kind
                {
                    self.set_handlers_then(
                        handlers,
                        dynamic_successor::Successor::transfer(
                            target.take().unwrap(),
                            values.take().unwrap(),
                            None,
                            after,
                        ),
                    );
                    return Ok(());
                }
            }
            if current_count < destination_count {
                let context = target
                    .as_ref()
                    .unwrap()
                    .dynamic
                    .iter()
                    .filter(|context| matches!(context.kind, DynamicKind::Wind { .. }))
                    .nth(current_count)
                    .unwrap();
                let mut copied = self.copy_dynamic(core::slice::from_ref(context))?;
                entering = copied.pop();
                if let DynamicKind::Wind {
                    before, handlers, ..
                } = &entering.as_ref().unwrap().kind
                {
                    let handlers = self.copy_dynamic(handlers)?;
                    let before = before.clone();
                    self.set_handlers_then(
                        handlers,
                        dynamic_successor::Successor::transfer(
                            target.take().unwrap(),
                            values.take().unwrap(),
                            entering.take(),
                            before,
                        ),
                    );
                    return Ok(());
                }
            }
            let mut destination = target.take().unwrap();
            self.replace_reset_dynamic(core::mem::take(&mut destination.dynamic));
            self.replace_frames(core::mem::take(&mut destination.frames));
            self.defer_delivery(values.take().unwrap());
            Ok(())
        })();
        self.retire_transfer_inputs(target, values, entering);
        outcome
    }
    fn box_transfer_input(target: &mut Option<Continuation>) -> Result<Box<Continuation>> {
        // Allocate an empty destination first: FallibleBox consumes its input
        // on refusal, so passing the real continuation would drop it inline.
        let mut boxed = snapshot::boxed(Continuation {
            frames: Vec::new(),
            dynamic: Vec::new(),
            activation: 0,
        })?;
        *boxed = target.take().expect("owned transfer target");
        Ok(boxed)
    }
    fn raise(&mut self, condition: Value, continuable: bool) -> Result<()> {
        self.raise_from(condition, continuable, ErrorKind::Uncaught, None)
    }

    fn raise_from(
        &mut self,
        condition: Value,
        continuable: bool,
        kind: ErrorKind,
        span: Option<&crate::SourceSpan>,
    ) -> Result<()> {
        let Some(index) = self
            .control
            .dynamic
            .iter()
            .rposition(|context| matches!(context.kind, DynamicKind::Handler(_)))
        else {
            let message = match crate::conditions::message_string(self, &condition) {
                Some((source, chars)) if chars.len() > UncaughtMessage::CHUNK && self.running => {
                    let work =
                        UncaughtMessage::new(condition, source.clone(), kind, span.cloned())?;
                    self.native_work = Some(crate::native_work::PendingWork::Uncaught(work));
                    return Ok(());
                }
                Some((_, chars)) => export_datum::copy_chars(chars)?,
                None => self.render(&condition, false)?,
            };
            return Err(self.export_uncaught(condition, message)?);
        };
        let DynamicKind::Handler(handler) = self.control.dynamic[index].kind.clone() else {
            unreachable!()
        };
        let args = return_bundle([condition])?;
        let saved = self.copy_dynamic(&self.control.dynamic)?;
        self.push_frame(Frame::Raised {
            dynamic: saved,
            continuable,
        })?;
        drop(self.take_dynamic(index));
        self.control.pending = Some((handler, args));
        Ok(())
    }
    fn export_uncaught(&mut self, condition: Value, message: String) -> Result<Error> {
        let mut failure = Error::from_message(ErrorKind::Uncaught, message);
        // 条件可能包含语法对象或过程，无法导出成普通 datum；保留其原始身份。
        failure.condition = Some(self.roots.keep_condition(condition.clone())?);
        match self.export(&condition) {
            Ok(datum) => match <Box<_> as fallible_collections::FallibleBox<_>>::try_new(datum) {
                Ok(snapshot) => failure.raised = Some(snapshot),
                Err(_) => failure.diagnostic_allocation_failed = true,
            },
            Err(export_failure) => {
                failure.diagnostic_allocation_failed = export_failure.diagnostic_allocation_failed;
            }
        }
        Ok(failure)
    }

    fn raise_coded(&mut self, condition: Value, kind: ErrorKind) -> Result<()> {
        let span = self.raised_span.take();
        self.raise_from(condition, false, kind, span.as_ref())
            .map_err(|mut error| {
                if error.kind == ErrorKind::Uncaught {
                    error.kind = kind;
                }
                if let Some(span) = span {
                    error = error.with_span(span);
                }
                error
            })
    }

    /// Start a native operation without losing its owned inputs on a first-slice error.
    /// `yield_after_slice` preserves the operation's existing scheduling boundary.
    pub(crate) fn start_native_work(
        &mut self,
        mut work: crate::native_work::PendingWork,
        yield_after_slice: bool,
    ) -> Result<primitives::Action> {
        loop {
            let result = work.advance(self, &mut None);
            if matches!(result, Ok(None)) {
                if yield_after_slice && self.is_running() {
                    return Ok(primitives::Action::Work(work));
                }
                continue;
            }
            if self.is_running() {
                self.retire_completed_native(work);
            }
            return result?.expect("completed native operation").into_action();
        }
    }

    fn step(&mut self, prepared_failure: &mut Option<String>) -> Result<()> {
        self.invalidate_vm_collection();
        if self.control.delivery_pending {
            return self.resume_delivery();
        }
        if let Some(mut work) = self.native_work.take() {
            let result = work.advance(self, prepared_failure);
            if matches!(result, Ok(None)) {
                self.native_work = Some(work);
                return Ok(());
            }
            // Preserve ownership before propagating an error or invoking a
            // successor, which may itself install native work or fail.
            self.retire_completed_native(work);
            if let Some(result) = result? {
                use crate::native_work::WorkResult;
                match result {
                    WorkResult::Value(value) => self.deliver(return_bundle([value])?)?,
                    WorkResult::Values(values) => self.deliver(values)?,
                    WorkResult::Invoke(proc, args) => self.defer_invocation(proc, args)?,
                    WorkResult::Raise(condition) => self.raise(condition, false)?,
                    WorkResult::RaiseCoded(condition, kind) => self.raise_coded(condition, kind)?,
                }
            }
            return Ok(());
        }
        #[cfg(feature = "std")]
        if self.host_wait.is_some() {
            if self.owned_operation.is_some() {
                return match self.resume_owned()? {
                    Some(values) => self.deliver(values),
                    None => Ok(()),
                };
            }
            let values = self.resume_host()?;
            return self.deliver(values);
        }
        // 多值接收器也经指令循环派发，避免返回链递归耗尽 Rust 栈。
        if let Some((proc, args)) = self.control.pending.take() {
            self.control.pending_successor = false;
            return self.invoke(proc, args);
        }
        let (code, pc, env) = match self.control.frames.last_mut() {
            Some(Frame::Code {
                function, ip, env, ..
            }) => {
                let func_id = *function;
                let pc = *ip;
                *ip += 1;
                let env_cloned = env.clone();
                let func = self.function(func_id);
                let code = func.code.clone();
                if pc >= code.len() {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "Invalid instruction pointer",
                    ));
                }
                if let Some(span) = func.locations.get(pc).cloned().flatten() {
                    self.last_span = Some(span);
                }
                (code, pc, env_cloned)
            }
            _ => return Err(Error::try_message(ErrorKind::State, "Missing frame")),
        };
        match &code[pc] {
            Op::InvokeLibrary { library, function } => {
                self.invoke_library(*library, *function)?;
            }
            Op::Builtin(name) => self.push(Value::Primitive(name))?,
            Op::NativeHost(index) => self.push(Value::NativeHost(*index))?,
            Op::SyntaxPlan(plan) => {
                self.reserve_syntax_plan_copy(plan)?;
                let plan = crate::syntax::share(plan.try_copy(&self.cancellation)?)?;
                let value = self.heap.alloc(Object::SyntaxPlan(plan))?;
                self.push(value)?;
            }
            Op::Constant(d) => {
                let v = self.import(d, false, 0)?;
                self.push(v)?;
            }
            Op::Load(name) => {
                if let Some(library) = crate::libraries::library_slot(name) {
                    if !self.library_states.contains_key(&library)
                        && self.invoke_library(library, None)?
                    {
                        if let Some(Frame::Code { ip, .. }) = self
                            .control
                            .frames
                            .iter_mut()
                            .rev()
                            .find(|frame| matches!(frame, Frame::Code { .. }))
                        {
                            *ip -= 1;
                        }
                        return Ok(());
                    }
                }
                let value = self.lookup(
                    if name.starts_with("\0library:") {
                        &self.global
                    } else {
                        &env
                    },
                    name,
                )?;
                self.push(value)?;
            }
            Op::LoadLocal(depth, slot) => {
                let value = self.heap.get_lexical_slot(&env, *depth, *slot)?;
                self.push(value)?;
            }
            Op::Standard(name) => {
                let value = self.standard_procedure(name)?;
                self.push(value)?;
            }
            Op::Declare(name) => {
                let target = if name.starts_with("\0library:") {
                    self.global.clone()
                } else {
                    env.clone()
                };
                self.heap.set_binding(&target, name, None)?;
            }
            Op::Define(name) => {
                let value = self.pop()?;
                let target = if name.starts_with("\0library:") {
                    self.global.clone()
                } else {
                    env.clone()
                };
                self.bind_definition(&target, name, value, true)?;
                self.push(Value::Unspecified)?;
            }
            Op::Initialize(name) => {
                let value = self.pop()?;
                let target = if name.starts_with("\0library:") {
                    self.global.clone()
                } else {
                    env.clone()
                };
                let Object::Env { bindings, .. } = self.heap.get(&target)? else {
                    unreachable!()
                };
                if bindings.get(name) != Some(&None) {
                    return Err(Error::try_message(
                        ErrorKind::Assertion,
                        if target == self.global {
                            "Library or program initializer invoked more than once"
                        } else {
                            "Initializer continuation invoked more than once"
                        },
                    ));
                }
                self.bind_definition(&target, name, value, target == self.global)?;
                self.push(Value::Unspecified)?;
            }
            Op::Set(name) => {
                let target = if name.starts_with("\0library:") {
                    &self.global
                } else {
                    &env
                };
                let owner = self.assignment_environment(target, name)?;
                if !self.security.allow_top_level_mutation
                    && (owner == self.global || crate::heap::is_shared_object(&owner))
                {
                    return Err(crate::security::security_error(
                        "security:mutation-denied: top-level set! is forbidden by security policy",
                    ));
                }
                let owner = if crate::heap::is_shared_object(&owner) {
                    self.global.clone()
                } else {
                    owner
                };
                let value = self.pop()?;
                self.heap.set_binding(&owner, name, Some(value))?;
                self.push(Value::Unspecified)?;
            }
            Op::SetLocal(depth, slot) => {
                let value = self.pop()?;
                self.heap.set_lexical_slot(&env, *depth, *slot, value)?;
                self.push(Value::Unspecified)?;
            }
            Op::Pop => {
                let values = self.pop_bundle()?;
                self.recycle_operand(values);
            }
            Op::Dup => {
                let v = self.pop()?;
                self.push(v.clone())?;
                self.push(v)?;
            }
            Op::Swap => {
                let b = self.pop_bundle()?;
                let a = self.pop_bundle()?;
                self.operand_values += a.len() + b.len();
                self.stack()?.push(b);
                self.stack()?.push(a);
            }
            Op::CaseLambda(n) => {
                let value = self.case_closure(*n)?;
                self.push(value)?;
            }
            Op::CaseMatch(datums) => {
                let key = self.pop()?;
                let mut found = false;
                for d in datums {
                    let value = self.import(d, false, 0)?;
                    if primitives::eqv(self, &key, &value)? {
                        found = true;
                        break;
                    }
                }
                self.push(Value::Boolean(found))?;
            }
            Op::BindValues {
                function,
                groups,
                tail,
            } => {
                let env = self.bind_values_environment(groups, env)?;
                if *tail {
                    if let Some(frame @ Frame::Code { .. }) = self.pop_frame() {
                        if matches!(&frame, Frame::Code { stack, .. } if !stack.is_empty()) {
                            self.retire_return_frame(frame);
                        }
                    }
                }
                self.push_frame(Frame::Code {
                    function: *function,
                    ip: 0,
                    env,
                    stack: Vec::new(),
                })?;
            }
            Op::Jump(to) => self.jump(*to)?,
            Op::JumpFalse(to) => {
                if !self.pop()?.truth() {
                    self.jump(*to)?;
                }
            }
            Op::Closure(function) => {
                let v = self.heap.alloc(Object::Closure {
                    function: *function,
                    env,
                })?;
                self.push(v)?;
            }
            Op::Call(n, tail) => {
                let (n, tail) = (*n, *tail);
                let args = if n == 1 {
                    let values = self.pop_bundle()?;
                    if values.len() != 1 {
                        return Err(Error::try_formatted_message(
                            ErrorKind::Values,
                            format_args!("Expected one value, got {}", values.len()),
                        ));
                    }
                    values
                } else {
                    let mut args = self.operand_workspace(n)?;
                    for _ in 0..n {
                        args.push(self.pop()?);
                    }
                    args.reverse();
                    args
                };
                let proc = self.pop()?;
                let retired = if tail { self.pop_frame() } else { None };
                if let Err(error) = self.invoke(proc, args) {
                    self.control.diagnostic_frame = retired;
                    return Err(error);
                }
                if self.native_work.is_some()
                    || self.control.delivery_pending
                    || self.control.pending_successor
                    || self.control.dynamic_update.is_some()
                {
                    self.control.diagnostic_frame = retired;
                }
            }
            Op::Return => {
                let values = self.pop_bundle()?;
                self.pop_frame();
                self.deliver(values)?;
            }
        }
        Ok(())
    }
    fn jump(&mut self, to: usize) -> Result<()> {
        if let Some(Frame::Code { ip, .. }) = self.control.frames.last_mut() {
            *ip = to;
            Ok(())
        } else {
            Err(Error::try_message(ErrorKind::State, "Missing jump frame"))
        }
    }
    fn defer_invocation(&mut self, procedure: Value, arguments: Bundle) -> Result<()> {
        assert!(
            self.control.pending.is_none(),
            "one invocation successor per dispatch"
        );
        self.control.pending = Some((procedure, arguments));
        self.control.pending_successor = true;
        Ok(())
    }
    fn invoke(&mut self, proc: Value, args: Bundle) -> Result<()> {
        let mut args = Some(args);
        let outcome = (|| match proc {
            Value::Primitive(name) => {
                match primitives::call_retained(self, name, args.as_mut().unwrap())? {
                    primitives::Action::Work(work) => {
                        self.native_work = Some(work);
                        Ok(())
                    }
                    primitives::Action::Return(values) => self.deliver(values),
                    primitives::Action::Apply(p, a) => self.defer_invocation(p, a),
                    primitives::Action::Initialize(producer, result) => {
                        self.push_frame(Frame::Preserve(result))?;
                        self.defer_invocation(producer, Vec::new())
                    }
                    primitives::Action::Values(producer, consumer) => {
                        self.push_frame(Frame::Receiver(consumer))?;
                        self.defer_invocation(producer, Vec::new())
                    }
                    primitives::Action::Capture(p) => {
                        if !self.security.allow_call_cc {
                            return Err(crate::security::security_error(
                                "security:call-cc-denied: call/cc is disabled by security policy",
                            ));
                        }
                        let bytes = Continuation::snapshot_bytes(
                            &self.control.frames,
                            &self.control.dynamic,
                        );
                        self.charge_snapshot(bytes)?;
                        let target = snapshot::copy(
                            self,
                            &self.control.frames,
                            &self.control.dynamic,
                            self.activation,
                        )?;
                        let k = self
                            .heap
                            .alloc(Object::Continuation(snapshot::shared(target)?))?;
                        self.defer_invocation(p, return_bundle([k])?)
                    }
                    primitives::Action::Wind(before, thunk, after) => {
                        if !self.security.allow_call_cc {
                            return Err(crate::security::security_error(
                                "security:dynamic-wind-denied: dynamic-wind is disabled by security policy",
                            ));
                        }
                        let handlers = self.handlers()?;
                        let context = self.context(DynamicKind::Wind {
                            before: before.clone(),
                            after,
                            handlers,
                        })?;
                        self.push_frame(Frame::WindEnter(context, thunk))?;
                        self.defer_invocation(before, Vec::new())
                    }
                    primitives::Action::WithHandler(handler, thunk) => {
                        let context = self.context(DynamicKind::Handler(handler))?;
                        self.push_frame(Frame::HandlerExit(context.id))?;
                        self.push_dynamic(context)?;
                        self.defer_invocation(thunk, Vec::new())
                    }
                    primitives::Action::Raise(condition, continuable) => {
                        self.raise(condition, continuable)
                    }
                    primitives::Action::RaiseCoded(condition, kind) => {
                        self.raise_coded(condition, kind)
                    }
                    #[cfg(feature = "std")]
                    primitives::Action::Suspend => Ok(()),
                    primitives::Action::Exit(code) => {
                        if !self.security.allow_exit {
                            return Err(crate::security::security_error(
                                "security:exit-denied: exit is disabled by security policy",
                            ));
                        }
                        let result = return_bundle([Value::Unspecified])?;
                        self.clear_frames();
                        self.retire_reset_control_values();
                        self.exit_status = Some(code);
                        self.control.result = Some(result);
                        Ok(())
                    }
                }
            }
            Value::NativeHost(index) => {
                match crate::native::invoke(self, index, args.as_ref().unwrap())? {
                    Some(values) => self.deliver(values),
                    None => Ok(()),
                }
            }
            Value::Host(index) => {
                let args = args.as_ref().unwrap();
                let mut input = Vec::new();
                input.try_reserve_exact(args.len()).map_err(|_| {
                    Error::allocation_failed("Host argument storage allocation failed")
                })?;
                for value in args {
                    input.push(self.export(value)?);
                }
                let output = (self.hosts[index])(&input)?;
                let value = self.import(&output, true, 0)?;
                self.deliver(return_bundle([value])?)
            }
            _ => match self.callable_object(&proc, args.as_ref().unwrap().len())? {
                Callable::Native(native) => match native.call(self, args.as_ref().unwrap())? {
                    primitives::Action::Return(values) => self.deliver(values),
                    primitives::Action::Apply(p, a) => self.defer_invocation(p, a),
                    _ => Err(Error::try_message(
                        ErrorKind::State,
                        "Invalid record native action",
                    )),
                },
                Callable::Closure { function, env } => {
                    let args = args.as_ref().unwrap();
                    let env = self.call_environment(function, env, args)?;
                    self.push_frame(Frame::Code {
                        function,
                        ip: 0,
                        env,
                        stack: Vec::new(),
                    })?;
                    Ok(())
                }
                Callable::Continuation(target) => {
                    if target.activation != self.activation
                        && self
                            .control
                            .activations
                            .iter()
                            .any(|saved| saved.continuation.activation == target.activation)
                    {
                        let dynamic = self.copy_dynamic(&self.control.dynamic)?;
                        self.control.expansion_escape =
                            Some((target, args.take().unwrap(), dynamic));
                        return Err(Error::try_message(
                            ErrorKind::State,
                            "Expansion continuation transfer",
                        ));
                    }
                    self.transfer(target, args.take().unwrap())
                }
            },
        })();
        if let Some(args) = args {
            self.retire_invocation_arguments(args);
        }
        outcome
    }
    pub(crate) fn lookup(&self, env: &Value, name: &str) -> Result<Value> {
        let mut env = env.clone();
        loop {
            match self.heap.get(&env)? {
                Object::Env { parent, bindings } => {
                    if let Some(value) = bindings.get(name) {
                        return value.clone().ok_or_else(|| {
                            Error::try_formatted_message(
                                ErrorKind::Uninitialized,
                                format_args!("Uninitialized binding: {name}"),
                            )
                        });
                    }
                    if let Some(p) = parent {
                        env = p.clone();
                    } else {
                        return Err(Error::try_formatted_message(
                            ErrorKind::Unbound,
                            format_args!("Unbound identifier: {name}"),
                        ));
                    }
                }
                Object::LexicalEnv {
                    parent,
                    slots,
                    names,
                } => {
                    if let Some(idx) = names.iter().position(|n| n == name) {
                        return slots[idx].clone().ok_or_else(|| {
                            Error::try_formatted_message(
                                ErrorKind::Uninitialized,
                                format_args!("Uninitialized binding: {name}"),
                            )
                        });
                    }
                    env = parent.clone();
                }
                _ => {
                    return Err(Error::try_message(ErrorKind::State, "Expected environment"));
                }
            }
        }
    }
    fn bind_definition(
        &mut self,
        env: &Value,
        name: &str,
        value: Value,
        name_closure: bool,
    ) -> Result<()> {
        let unnamed = if name_closure && matches!(value, Value::Object(_)) {
            match self.heap.get(&value) {
                Ok(Object::Closure { function, .. })
                    if !crate::heap::is_shared_function(*function)
                        && self.function(*function).name.is_empty() =>
                {
                    Some(*function)
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some(id) = unnamed {
            self.functions[id]
                .name
                .try_reserve_exact(name.len())
                .map_err(|_| Error::allocation_failed("Closure name allocation failed"))?;
        }
        self.heap.set_binding(env, name, Some(value))?;
        if let Some(id) = unnamed {
            self.functions[id].name.push_str(name);
        }
        Ok(())
    }

    fn assignment_environment(&self, env: &Value, name: &str) -> Result<Value> {
        let mut env = env.clone();
        loop {
            match self.heap.get(&env)? {
                Object::Env { parent, bindings } => {
                    if let Some(slot) = bindings.get(name) {
                        if slot.is_none() {
                            return Err(Error::try_message(
                                ErrorKind::Uninitialized,
                                "Binding used before initialization",
                            ));
                        }
                        return Ok(env);
                    }
                    if let Some(p) = parent {
                        env = p.clone();
                    } else {
                        return Err(Error::try_formatted_message(
                            ErrorKind::Unbound,
                            format_args!("Unbound identifier: {name}"),
                        ));
                    }
                }
                Object::LexicalEnv {
                    parent,
                    slots,
                    names,
                } => {
                    if let Some(idx) = names.iter().position(|n| n == name) {
                        if slots[idx].is_none() {
                            return Err(Error::try_message(
                                ErrorKind::Uninitialized,
                                "Binding used before initialization",
                            ));
                        }
                        return Ok(env);
                    }
                    env = parent.clone();
                }
                _ => {
                    return Err(Error::try_message(ErrorKind::State, "Expected environment"));
                }
            }
        }
    }
    pub(crate) fn number(&self, value: &Value) -> Result<Number> {
        crate::runtime_costs::copy_number(self, self.number_ref(value)?)
    }
    pub(crate) fn number_ref(&self, value: &Value) -> Result<&Number> {
        match self.heap.get(value)? {
            Object::Number(n) => Ok(n),
            _ => Err(Error::try_message(ErrorKind::Type, "Expected number")),
        }
    }
    pub(crate) fn number_optional(&self, value: &Value) -> Option<&Number> {
        match self.heap.get_optional(value)? {
            Object::Number(number) => Some(number),
            _ => None,
        }
    }
    fn callable_object(&self, value: &Value, arity: usize) -> Result<Callable> {
        let object = self.heap.get(value)?;
        match object {
            Object::CaseClosure(clauses) => {
                self.charge_work(0)?;
                for (index, clause) in clauses.iter().enumerate() {
                    if index % 16 == 15 {
                        self.charge_work(1)?;
                    }
                    let closure = self.heap.get(clause)?;
                    let Object::Closure { function, env } = closure else {
                        return Err(Error::try_message(
                            ErrorKind::State,
                            "Invalid case-lambda clause",
                        ));
                    };
                    let f = self.function(*function);
                    if arity >= f.params.len() && (f.rest.is_some() || arity == f.params.len()) {
                        return Ok(Callable::Closure {
                            function: *function,
                            env: env.clone(),
                        });
                    }
                }
                Err(Error::try_message(
                    ErrorKind::Arity,
                    "No matching case-lambda clause",
                ))
            }
            Object::Continuation(target) => {
                self.charge_snapshot(target.logical_bytes())?;
                Ok(Callable::Continuation(snapshot::copy(
                    self,
                    &target.frames,
                    &target.dynamic,
                    target.activation,
                )?))
            }
            Object::Native(native) => Ok(Callable::Native(native.clone())),
            Object::Closure { function, env } => Ok(Callable::Closure {
                function: *function,
                env: env.clone(),
            }),
            _ => Err(Error::try_message(ErrorKind::Type, "Expected procedure")),
        }
    }
    pub(crate) fn standard_procedure(&self, name: &str) -> Result<Value> {
        self.lookup(&self.standard, name)
    }
    pub(crate) fn num(&mut self, number: Number) -> Result<Value> {
        let n = number.bounded(self.limits.exact_bits())?;
        self.heap.alloc(Object::Number(n))
    }
    pub(crate) fn list(
        &mut self,
        values: &[Value],
        mut tail: Value,
        mutable: bool,
    ) -> Result<Value> {
        for value in values.iter().rev() {
            self.charge_work(1)?;
            tail = self
                .heap
                .alloc(Object::Pair(value.clone(), tail, mutable))?;
        }
        Ok(tail)
    }
    pub(crate) fn elements(&self, value: &Value) -> Result<Bundle> {
        let mut result = Vec::new();
        self.append_elements(value, &mut result)?;
        Ok(result)
    }
    pub(crate) fn import_symbol(&self, name: &str) -> Result<Value> {
        self.charge_work(name.chars().count() as u64)?;
        self.reserve_symbol_storage(name.encode_utf16().count(), 0)?;
        Value::symbol(name)
    }
    pub(crate) fn reserve_symbol_storage(
        &self,
        utf16_units: usize,
        workspace: usize,
    ) -> Result<()> {
        if let Some(budget) = &self.heap.budget {
            budget.allocate(
                48u64
                    .saturating_add((utf16_units as u64).saturating_mul(2))
                    .saturating_add(workspace as u64),
            )?;
        }
        Ok(())
    }

    fn datum_buffer<T>(length: usize) -> Result<Vec<T>> {
        let mut values = Vec::new();
        values
            .try_reserve_exact(length)
            .map_err(|_| Error::allocation_failed("Datum import buffer allocation failed"))?;
        Ok(values)
    }

    pub(crate) fn import(&mut self, d: &Datum, mutable: bool, depth: usize) -> Result<Value> {
        // A host may submit several imports between slices. Preserve any failed
        // groups below this operation's stack and never traverse them to retry.
        let mut buffers =
            construction::ImportWorkspace::new(core::mem::take(&mut self.control.import_buffers));
        let result = self.import_datum(d, mutable, depth, &mut buffers);
        self.control.import_buffers = buffers.finish();
        result
    }

    fn import_datum(
        &mut self,
        d: &Datum,
        mutable: bool,
        depth: usize,
        buffers: &mut construction::ImportWorkspace,
    ) -> Result<Value> {
        if self.running {
            self.cancellation.check()?;
        }
        if depth > self.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Host datum depth exceeded",
            ));
        }
        Ok(match d {
            Datum::Unspecified => Value::Unspecified,
            Datum::Boolean(b) => Value::Boolean(*b),
            Datum::Character(c) => Value::Character(*c),
            Datum::Symbol(n) => self.import_symbol(n)?,
            Datum::Number(n) => {
                self.check_allocation(n.bytes(), 1)?;
                return self.num(n.try_copy()?);
            }
            Datum::String(s) => {
                let length = s.chars().count();
                self.charge_work(length as u64)?;
                self.check_allocation(length, 4)?;
                let mut chars = Self::datum_buffer(length)?;
                chars.extend(s.chars());
                self.heap.alloc(Object::String(chars, mutable))?
            }
            Datum::Bytevector(v) => {
                self.check_allocation(v.len(), 1)?;
                let mut bytes = Self::datum_buffer(v.len())?;
                for chunk in v.chunks(256) {
                    self.charge_work(chunk.len() as u64)?;
                    bytes.extend_from_slice(chunk);
                }
                self.heap.alloc(Object::Bytevector(bytes, mutable))?
            }
            Datum::Vector(items) => {
                self.check_vector_allocation(items.len())?;
                self.import_group(items, mutable, depth, buffers)?;
                let vector = self
                    .heap
                    .alloc_vector(buffers.active.last_mut().unwrap(), mutable)?;
                buffers.active.pop();
                vector
            }
            Datum::List(items, tail) => {
                self.check_allocation(items.len(), 32)?;
                self.import_group(items, mutable, depth, buffers)?;
                let mut result = match tail.as_deref() {
                    Some(tail) => self.import_datum(tail, mutable, depth + 1, buffers)?,
                    None => Value::Nil,
                };
                let values = buffers.active.last_mut().unwrap();
                while let Some(value) = values.pop() {
                    self.charge_work(1)?;
                    result = self.heap.alloc(Object::Pair(value, result, mutable))?;
                }
                buffers.active.pop();
                result
            }
        })
    }

    fn import_group(
        &mut self,
        items: &[Datum],
        mutable: bool,
        depth: usize,
        buffers: &mut construction::ImportWorkspace,
    ) -> Result<()> {
        let values = Self::datum_buffer(items.len())?;
        let index = buffers.active.len();
        buffers.open(values)?;
        for item in items {
            let value = self.import_datum(item, mutable, depth + 1, buffers)?;
            buffers.push(index, value);
        }
        Ok(())
    }
    pub(crate) fn export(&self, value: &Value) -> Result<Datum> {
        export_datum::export(self, value, false)
    }
    pub(crate) fn export_eval(&mut self, value: &Value) -> Result<Datum> {
        export_datum::export_eval(self, value)
    }
    fn export_workspace(&self, work: usize, bytes: usize) -> Result<()> {
        if self.running {
            crate::runtime_costs::reserve(self, work as u64, bytes as u64)?;
        }
        Ok(())
    }
    pub(crate) fn render(&self, value: &Value, display: bool) -> Result<String> {
        self.render_internal(value, display, true)
    }
    pub(crate) fn render_for_port(&self, value: &Value, display: bool) -> Result<String> {
        printer::render_with_limit_kind(self, value, display, true, ErrorKind::Restriction)
    }
    fn render_internal(
        &self,
        value: &Value,
        display: bool,
        budget_numbers: bool,
    ) -> Result<String> {
        printer::render(self, value, display, budget_numbers)
    }
}
pub(crate) fn object_id(v: &Value) -> Result<usize> {
    if let Value::Object(id) = v {
        Ok(*id)
    } else {
        Err(Error::try_message(ErrorKind::Type, "Expected pair"))
    }
}
fn copy_formal(name: &str) -> Result<String> {
    let mut owned = String::new();
    owned
        .try_reserve_exact(name.len())
        .map_err(|_| Error::allocation_failed("Cannot allocate formal parameter name"))?;
    owned.push_str(name);
    Ok(owned)
}

#[cfg(test)]
mod interaction_library_budget_tests {
    use super::*;

    fn interaction(source_bytes: usize) -> Vm {
        let mut vm = Vm::new(Limits {
            resources: crate::ResourceLimits {
                source_bytes: source_bytes as u64,
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
        vm.enable_interaction().unwrap();
        vm
    }

    #[test]
    fn library_registration_respects_cancellation_before_charging_source() {
        let mut vm = interaction(8192);
        vm.eval("(define kept 41)").unwrap();
        let before = vm.resources();
        let text = alloc::format!(";{}", "界".repeat(8192));
        vm.set_cancellation(crate::Cancellation::after_polls(3).0)
            .unwrap();
        let error = vm
            .add_library_source_named("cancel.sls", &text)
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(vm.resources(), before);
        assert!(vm.library_source_shapes.is_empty());
        vm.set_cancellation(crate::Cancellation::default()).unwrap();
        assert_eq!(vm.eval("(+ kept 1)").unwrap().values, ["42"]);
    }

    #[test]
    fn library_registration_discards_forms_cancelled_during_reading() {
        let mut vm = interaction(1_000_000);
        vm.eval("(define kept 41)").unwrap();
        let before = vm.resources().source_bytes;
        let library = alloc::format!(
            "(library (retry) (export answer) (import (rnrs)) (define answer (begin {} 42)))",
            "#t ".repeat(900),
        );
        vm.set_cancellation(crate::Cancellation::after_polls(24).0)
            .unwrap();
        let error = vm
            .add_library_source_named("retry.sls", &library)
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(vm.resources().source_bytes - before, library.len() as u64);
        assert!(vm.library_locations.is_empty() && vm.library_source_shapes.is_empty());
        vm.set_cancellation(crate::Cancellation::default()).unwrap();
        assert_eq!(vm.eval("(+ kept 1)").unwrap().values, ["42"]);
        vm.add_library_source_named("retry.sls", &library).unwrap();
        assert_eq!(
            vm.eval("(import (rnrs) (retry)) answer").unwrap().values,
            ["42"]
        );
    }

    #[test]
    fn late_library_registration_preserves_prior_instances_across_failed_submission() {
        let mut vm = interaction(1_000_000);
        vm.add_library_source("(library (counter) (export inc) (import (rnrs)) (define n 0) (define (inc) (set! n (+ n 1)) n))").unwrap();
        assert_eq!(vm.eval("(import (counter)) (inc)").unwrap().values, ["1"]);
        vm.add_library_source(
            "(library (extra) (export again) (import (rnrs) (counter)) (define again inc))",
        )
        .unwrap();
        assert!(vm.eval("(import (extra)) (if)").is_err());
        assert_eq!(vm.eval("(import (extra)) (again)").unwrap().values, ["2"]);
        assert_eq!(vm.eval("(inc)").unwrap().values, ["3"]);
    }

    #[test]
    fn pending_library_charges_resume_at_the_first_unpaid_library() {
        let mut vm = interaction(13);
        vm.add_library_source_named("first.sls", ";first").unwrap();
        vm.add_library_source_named("second.sls", ";too-large")
            .unwrap();
        for _ in 0..2 {
            let error = vm.inspect_input("preview.ss", "1").unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!(error.span.as_ref().unwrap().name.as_ref(), "second.sls");
            assert_eq!(vm.resources().source_bytes, 6);
        }
        assert_eq!(vm.eval("1").unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(vm.resources().source_bytes, 6);
    }

    #[test]
    fn interactive_library_registration_uses_the_preview_ledger_once() {
        let library = "(library (late) (export answer) (import (rnrs)) (define answer \"雪\"))";
        let program = "(import (rnrs) (late)) answer";
        let mut vm = interaction(1 + library.len() + program.len());
        vm.inspect_input("preview.ss", "1").unwrap();
        vm.add_library_source_named("late.sls", library).unwrap();
        assert_eq!(vm.resources().source_bytes, (1 + library.len()) as u64);
        let result = vm.eval(program).unwrap();
        assert_eq!(result.values, ["\"雪\""]);
        assert_eq!(
            result.resources.source_bytes,
            (1 + library.len() + program.len()) as u64
        );
    }

    #[test]
    fn rejected_late_registration_preserves_the_library_set_and_session() {
        let mut vm = interaction(8);
        vm.eval("1").unwrap();
        let before = vm.resources();
        let shapes = vm.library_source_shapes.len();
        let forms = vm.library_locations.len();
        let error = vm
            .add_library_source_named("big.sls", ";12345678")
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(error.span.as_ref().unwrap().name.as_ref(), "big.sls");
        assert_eq!(vm.resources(), before);
        assert_eq!(
            (vm.library_source_shapes.len(), vm.library_locations.len()),
            (shapes, forms)
        );
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }

    #[test]
    fn malformed_late_library_charges_reader_work_without_publishing_forms() {
        let mut vm = interaction(128);
        vm.eval("1").unwrap();
        let before = vm.resources();
        let error = vm
            .add_library_source_named("broken.sls", "(foo ]")
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Reader);
        let after = vm.resources();
        assert_eq!(after.source_bytes - before.source_bytes, 6);
        assert!(after.work_units - before.work_units > 6);
        assert!(vm.library_locations.is_empty());
        assert!(vm.library_source_shapes.is_empty());
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }
}

#[cfg(test)]
mod submitted_source_tests {
    use super::*;

    #[test]
    fn submission_slices_share_the_budget_across_top_level_forms() {
        let mut vm = Vm::default();
        let source = "1 2 3 4 5 (+ 40 2)";
        let mut submit = vm.prepare_named("forms.ss", source).unwrap();
        assert!(
            submit
                .read_slice(NonZeroUsize::new(3).unwrap())
                .unwrap()
                .is_pending()
        );
        assert_eq!(submit.forms.len(), 3);
        assert!(
            submit
                .read_slice(NonZeroUsize::new(3).unwrap())
                .unwrap()
                .is_pending()
        );
        assert_eq!(submit.forms.len(), 5);
        while submit.read_slice(NonZeroUsize::MIN).unwrap().is_pending() {}
        assert!(submit.read_slice(NonZeroUsize::MIN).unwrap().is_ready());
        submit.start().unwrap();
        let RunState::Complete(result) = vm.run_slice(2000).unwrap() else {
            panic!("incomplete evaluation")
        };
        let reference = Vm::default().eval_named("forms.ss", source).unwrap();
        assert_eq!(result.values, ["42"]);
        assert_eq!(result.resources, reference.resources);
    }

    #[test]
    fn submission_slices_preserve_bindings_on_drop_and_late_reader_error() {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define retained 41)").unwrap();
        let head = "(set! retained 0) ";
        let source = format!("{head}'({})", "#t ".repeat(4096));
        let mut submit = vm.prepare_named("drop.ss", &source).unwrap();
        for _ in 0..3 {
            assert!(
                submit
                    .read_slice(NonZeroUsize::new(256).unwrap())
                    .unwrap()
                    .is_pending()
            );
        }
        drop(submit);
        assert_eq!(vm.eval("(+ retained 1)").unwrap().values, ["42"]);
        let source = format!("{head}\n'(a b c]");
        let mut submit = vm.prepare_named("diagnostic.ss", &source).unwrap();
        let error = loop {
            match submit.read_slice(NonZeroUsize::MIN) {
                Ok(Poll::Pending) => continue,
                Err(e) => break e,
                Ok(Poll::Ready(())) => panic!("expected a reader error"),
            }
        };
        assert_eq!(error.kind, ErrorKind::Reader);
        let span = error.span.unwrap();
        assert_eq!(span.name, "diagnostic.ss");
        assert_eq!((span.line, span.start_byte), (2, source.len() - 1));
        assert_eq!(submit.start().unwrap_err().kind, ErrorKind::State);
        assert_eq!(vm.eval("(+ retained 1)").unwrap().values, ["42"]);
    }

    #[test]
    fn submission_slices_honor_cancellation_before_and_after_eof() {
        for ready in [false, true] {
            let mut vm = Vm::default();
            vm.enable_interaction().unwrap();
            vm.eval("(define retained 41)").unwrap();
            let token = crate::Cancellation::default();
            vm.set_cancellation(token.clone()).unwrap();
            let mut submit = vm.prepare_named("cancel.ss", "(set! retained -1)").unwrap();
            assert!(submit.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            if ready {
                assert!(submit.read_slice(NonZeroUsize::MAX).unwrap().is_ready());
            }
            token.cancel();
            let error = if ready {
                submit.start().unwrap_err()
            } else {
                let error = submit.read_slice(NonZeroUsize::MIN).unwrap_err();
                drop(submit);
                error
            };
            assert_eq!(error.kind, ErrorKind::Cancelled);
            assert_eq!(error.span.unwrap().name, "cancel.ss");
            vm.set_cancellation(crate::Cancellation::default()).unwrap();
            assert_eq!(vm.eval("(+ retained 1)").unwrap().values, ["42"]);
        }
    }

    #[test]
    fn cancelled_inputs_keep_the_source_quota_and_report_the_requested_name() {
        for interactive in [false, true] {
            let mut vm = Vm::new(Limits {
                resources: crate::ResourceLimits {
                    source_bytes: 8,
                    ..Default::default()
                },
                ..Default::default()
            })
            .unwrap();
            if interactive {
                vm.enable_interaction().unwrap();
            }
            let token = crate::Cancellation::default();
            vm.set_cancellation(token.clone()).unwrap();
            token.cancel();
            let before = vm.resources();
            for source in ["42", "\"猫\"", "123456789"] {
                for error in [
                    vm.inspect_input("request.ss", source).unwrap_err(),
                    vm.start_named("request.ss", source).unwrap_err(),
                ] {
                    assert_eq!(error.kind, ErrorKind::Cancelled);
                    let span = error.span.unwrap();
                    assert_eq!(span.name, "request.ss");
                    assert_eq!((span.line, span.column, span.start_byte), (1, 1, 0));
                    assert!(span.source.is_none());
                }
                assert_eq!(vm.resources(), before);
            }
            vm.set_cancellation(crate::Cancellation::default()).unwrap();
            assert_eq!(vm.eval_named("retry.ss", "42").unwrap().values, ["42"]);
        }
    }

    #[test]
    fn reader_diagnostics_share_the_submitted_source_revision() {
        let mut vm = Vm::default();
        let error = vm.start_named("unicode.ss", ";汉字\r\n(1 ]").unwrap_err();
        let span = error.span.as_ref().unwrap();
        assert_eq!(span.line, 2);
        assert!(crate::SourceRevision::ptr_eq(
            span.source.as_ref().unwrap(),
            vm.source.as_ref().unwrap().identity()
        ));
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }
}

#[cfg(test)]
mod operand_accounting_tests {
    use super::*;

    #[test]
    fn single_operand_buffers_are_bounded_empty_and_local_to_one_submission() {
        use crate::{ResourceLimits, resources::ResourceBudget};
        let mut vm = Vm::default();
        vm.begin_submission_cancellation().unwrap();
        vm.replace_frames(vec![Frame::Code {
            function: 0,
            ip: 0,
            env: vm.global.clone(),
            stack: vec![],
        }]);
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits::default()).unwrap(),
        ));
        let limit = vm.spare_operands.len();
        for _ in 0..limit + 1 {
            vm.push(Value::Boolean(true)).unwrap();
        }
        for _ in 0..limit + 1 {
            assert_eq!(vm.pop().unwrap(), Value::Boolean(true));
        }
        let used = vm.resources().allocation_bytes;
        assert_eq!(vm.spare_operand_count, limit);
        assert!(vm.spare_operands.iter().all(Vec::is_empty));
        for _ in 0..limit {
            vm.push(Value::Nil).unwrap();
        }
        assert_eq!(vm.resources().allocation_bytes, used);
        assert_eq!(vm.spare_operand_count, 0);
        vm.recycle_operand(vec![Value::Nil, Value::Nil]);
        assert_eq!(vm.spare_operand_count, 0);
        for _ in 0..limit {
            assert_eq!(vm.pop().unwrap(), Value::Nil);
        }
        vm.begin_submission_cancellation().unwrap();
        assert_eq!(vm.spare_operand_count, 0);
        assert!(vm.spare_operands.iter().all(|v| v.capacity() == 0));
        vm.push(Value::Nil).unwrap();
        assert!(vm.resources().allocation_bytes > used);
    }

    #[test]
    fn cached_operands_match_frames_across_swap_and_continuation_restore() {
        let mut vm = Vm::new(Limits::default()).unwrap();
        vm.enable_interaction().unwrap();
        for source in [
            "(cond (42 => (lambda (x) (values x 1))))",
            "(guard (c ((number? c) => (lambda (_) c))) (raise 42))",
            "(define k #f) (+ 10 (call/cc (lambda (c) (set! k c) 1)))",
            "(k 5)",
            "(k 9)",
            "(call-with-values (lambda () (values 1 2 3)) +)",
        ] {
            vm.start(source).unwrap();
            loop {
                assert_eq!(
                    vm.operand_values,
                    vm.control
                        .frames
                        .iter()
                        .map(Frame::operand_values)
                        .sum::<usize>(),
                    "{source}"
                );
                let result = vm.run_slice(1).unwrap();
                assert_eq!(
                    vm.operand_values,
                    vm.control
                        .frames
                        .iter()
                        .map(Frame::operand_values)
                        .sum::<usize>(),
                    "{source}"
                );
                if matches!(result, RunState::Complete(_)) {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod bootstrap_limit_tests {
    use super::*;

    #[test]
    fn trusted_bootstrap_does_not_consume_or_relax_user_syntax_limits() {
        for (depth, nodes) in [(1, 8), (32, 2048)] {
            let mut vm = Vm::new(Limits {
                syntax_depth: depth,
                syntax_nodes: nodes,
                source_bytes: 32,
                instructions: 20000,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(vm.limits.syntax_depth, depth);
            assert_eq!(vm.limits.syntax_nodes, nodes);
            assert_eq!(vm.limits.source_bytes, 32);
            assert_eq!(vm.limits.instructions, 20000);
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
            assert_eq!(
                vm.eval(&" ".repeat(33)).unwrap_err().kind,
                ErrorKind::Restriction
            );
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
        let mut depth_limited = Vm::new(Limits {
            syntax_depth: 1,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            depth_limited.eval("'(((1)))").unwrap_err().kind,
            ErrorKind::Restriction
        );
        assert_eq!(depth_limited.eval("42").unwrap().values, ["42"]);
        let mut node_limited = Vm::new(Limits {
            syntax_nodes: 8,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            node_limited.eval(&"0 ".repeat(9)).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert_eq!(node_limited.eval("42").unwrap().values, ["42"]);
    }
}

#[cfg(all(test, feature = "std"))]
mod native_slice_entry_tests {
    use super::*;
    use crate::{HostOutcome, NativeFunction, NativeLibrary, RunState};
    use std::sync::{Arc, Mutex};

    fn check_prestarted_slice(budget: u64, asynchronous: bool) {
        let mut inner = Vm::default();
        inner.start("(begin (display \"inner\") 42)").unwrap();
        let inner = Arc::new(Mutex::new(inner));
        let observed = Arc::new(Mutex::new(None));
        let target = inner.clone();
        let observation = observed.clone();
        let callback = move |context: &mut crate::NativeContext<'_>, _: &[crate::Root]| {
            let mut target = target.lock().unwrap();
            let before = target.statistics().instructions;
            let result = target.run_slice(budget);
            let rejected = matches!(result, Err(ref error) if error.kind == ErrorKind::State);
            *observation.lock().unwrap() = Some((
                rejected,
                before == target.statistics().instructions,
                target.is_running(),
                target.captured_output().is_empty(),
            ));
            Ok(alloc::vec![context.integer(7)?])
        };
        let function = if asynchronous {
            NativeFunction::asynchronous(0, 0, move |context, arguments| {
                callback(context, arguments).map(HostOutcome::Done)
            })
            .unwrap()
        } else {
            NativeFunction::new(0, 0, callback).unwrap()
        };
        let mut outer = Vm::default();
        outer
            .add_native_library(
                NativeLibrary::new(
                    "host slice",
                    alloc::vec![1],
                    BTreeMap::from([("probe".into(), function)]),
                )
                .unwrap(),
            )
            .unwrap();
        assert_eq!(
            outer.eval("(import (host slice)) (probe)").unwrap().values,
            ["7"]
        );
        assert_eq!(*observed.lock().unwrap(), Some((true, true, true, true)));
        let mut inner = inner.lock().unwrap();
        loop {
            match inner.run_slice(4096).unwrap() {
                RunState::Complete(result) => {
                    assert_eq!(result.values, ["42"]);
                    assert_eq!(result.output, "inner");
                    break;
                }
                RunState::Yielded => {}
                RunState::Waiting { .. } => panic!("No asynchronous operation expected"),
            }
        }
        assert_eq!(outer.eval("42").unwrap().values, ["42"]);
    }

    #[test]
    fn prestarted_vm_cannot_run_from_native_callback() {
        check_prestarted_slice(4096, false);
    }

    #[test]
    fn native_entry_rejection_precedes_zero_slice_validation() {
        check_prestarted_slice(0, false);
    }

    #[test]
    fn prestarted_vm_cannot_run_from_async_native_callback() {
        check_prestarted_slice(4096, true);
    }

    #[test]
    fn independent_thread_can_execute_during_native_callback() {
        let function = NativeFunction::new(0, 0, |context, _| {
            let values = std::thread::spawn(|| Vm::default().eval("42").unwrap().values)
                .join()
                .unwrap();
            assert_eq!(values, ["42"]);
            Ok(alloc::vec![context.integer(42)?])
        })
        .unwrap();
        let mut vm = Vm::default();
        vm.add_native_library(
            NativeLibrary::new(
                "host slice",
                alloc::vec![1],
                BTreeMap::from([("probe".into(), function)]),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            vm.eval("(import (host slice)) (probe)").unwrap().values,
            ["42"]
        );
    }
}

#[cfg(test)]
mod control_snapshot_budget_tests {
    use super::*;
    use crate::{ResourceLimits, resources::ResourceBudget};

    fn budget(vm: &mut Vm, allocation: u64, work: u64) {
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: allocation,
                source_bytes: 0,
                snapshot_bytes: allocation,
                work_units: work,
            })
            .unwrap(),
        ));
    }

    fn contexts() -> Vec<Dynamic> {
        let handlers = (0..64)
            .map(|id| Dynamic {
                id,
                kind: DynamicKind::Handler(Value::Boolean(true)),
            })
            .collect::<Vec<_>>();
        vec![Dynamic {
            id: 100,
            kind: DynamicKind::Wind {
                before: Value::Boolean(true),
                after: Value::Boolean(false),
                handlers,
            },
        }]
    }

    #[test]
    fn binding_metadata_limits_precede_environment_construction() {
        let mut failures = Vec::new();
        for closure in [false, true] {
            for (width, length, allocation, work) in [
                (1, 4096, 1024, 100_000),
                (1, 4096, 1 << 20, 1),
                (128, 8, 1 << 20, 1),
            ] {
                let mut vm = Vm::default();
                let names: Vec<_> = (0..width)
                    .map(|i| format!("{i}{}", "x".repeat(length)))
                    .collect();
                let values = vec![Value::Boolean(true); width];
                let function = vm.functions.len();
                let procedure = if closure {
                    vm.functions.push(Function {
                        params: names,
                        ..Function::default()
                    });
                    Some(
                        vm.heap
                            .alloc(Object::Closure {
                                function,
                                env: vm.global.clone(),
                            })
                            .unwrap(),
                    )
                } else {
                    vm.functions.push(Function {
                        code: vec![Op::BindValues {
                            function: 0,
                            groups: vec![(names, None)].into(),
                            tail: false,
                        }]
                        .into(),
                        ..Function::default()
                    });
                    vm.replace_frames(vec![Frame::Code {
                        function,
                        ip: 0,
                        env: vm.global.clone(),
                        stack: vec![values.clone()],
                    }]);
                    None
                };
                let live = vm.heap.live;
                budget(&mut vm, allocation, work);
                vm.running = true;
                let result = match procedure {
                    Some(proc) => vm.invoke(proc, values.clone()),
                    None => vm.step(&mut None),
                };
                if !result.is_err_and(|e| e.kind == ErrorKind::Resource)
                    || vm.heap.live != live
                    || (!closure && vm.stack().unwrap().as_slice() != [values])
                {
                    failures.push((closure, width, length, allocation, work));
                }
                vm.running = false;
                vm.clear_frames();
                vm.attach_budget(None);
                assert_eq!(vm.eval("42").unwrap().values, ["42"]);
            }
        }
        assert!(
            failures.is_empty(),
            "binding metadata preflight failed: {failures:?}"
        );
    }

    #[test]
    fn case_dispatch_charges_only_the_clauses_examined() {
        let mut vm = Vm::default();
        let zero = vm.functions.len();
        vm.functions.push(Function::default());
        vm.functions.push(Function {
            params: vec!["x".into()],
            ..Function::default()
        });
        let make_clause = |vm: &mut Vm, function| {
            vm.heap
                .alloc(Object::Closure {
                    function,
                    env: vm.global.clone(),
                })
                .unwrap()
        };
        let accepts_zero = make_clause(&mut vm, zero);
        let accepts_one = make_clause(&mut vm, zero + 1);
        let mut clauses = vec![accepts_one; 128];
        clauses.push(accepts_zero);
        let procedure = vm.heap.alloc(Object::CaseClosure(clauses)).unwrap();
        budget(&mut vm, 1 << 20, 1);
        vm.running = true;
        let first = vm.invoke(procedure.clone(), vec![Value::Boolean(true)]);
        assert!(first.is_ok());
        vm.clear_frames();
        let last = vm.invoke(procedure, vec![]);
        assert!(
            matches!(last, Err(ref e) if e.kind == ErrorKind::Resource),
            "{last:?}"
        );
        vm.running = false;
        vm.attach_budget(None);
        assert_eq!(
            vm.eval("((case-lambda ((x) 1) (() 2)))").unwrap().values,
            ["2"]
        );
        let bad = vm
            .heap
            .alloc(Object::Bytevector(vec![0; 65_536], false))
            .unwrap();
        assert_eq!(vm.invoke(bad, vec![]).unwrap_err().kind, ErrorKind::Type);
    }

    #[test]
    fn operand_workspace_rejection_leaves_the_input_stack_intact() {
        const WIDTH: usize = 128;
        let mut failures = Vec::new();
        for opcode in ["call", "tail-call", "case-lambda", "let-values"] {
            for (allocation, work) in [(1, 100_000), (1 << 20, 1)] {
                let mut vm = Vm::default();
                let mut stack = vec![vec![Value::Boolean(true)]; WIDTH];
                let op = match opcode {
                    "call" | "tail-call" => {
                        stack.insert(0, vec![Value::Primitive("values")]);
                        Op::Call(WIDTH, opcode == "tail-call")
                    }
                    "case-lambda" => Op::CaseLambda(WIDTH),
                    _ => Op::BindValues {
                        function: 0,
                        groups: (0..WIDTH)
                            .map(|i| (vec![format!("x{i}")], None))
                            .collect::<Vec<_>>()
                            .into(),
                        tail: false,
                    },
                };
                let n = stack.len();
                let function = vm.functions.len();
                vm.functions.push(Function {
                    code: vec![op].into(),
                    ..Function::default()
                });
                vm.replace_frames(vec![Frame::Code {
                    function,
                    ip: 0,
                    env: vm.global.clone(),
                    stack: stack.clone(),
                }]);
                budget(&mut vm, allocation, work);
                vm.running = true;
                let error = vm.step(&mut None).err();
                if !error.is_some_and(|e| e.kind == ErrorKind::Resource)
                    || vm.operand_values != n
                    || vm.stack().ok() != Some(&mut stack)
                {
                    failures.push((opcode, allocation, work));
                }
                vm.running = false;
                vm.clear_frames();
                vm.attach_budget(None);
                assert_eq!(vm.eval("42").unwrap().values, ["42"]);
            }
        }
        assert!(
            failures.is_empty(),
            "operand workspace preflight failed: {failures:?}"
        );
    }

    #[test]
    fn capture_checks_work_before_copying_operand_bundles() {
        let mut vm = Vm::default();
        vm.control.frames = vec![Frame::Code {
            function: 0,
            ip: 0,
            env: vm.global.clone(),
            stack: vec![vec![Value::Boolean(true); 4096]],
        }];
        budget(&mut vm, 1 << 20, 1);
        vm.running = true;
        let error = vm
            .invoke(
                Value::Primitive("call-with-current-continuation"),
                vec![Value::Primitive("values")],
            )
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Work"), "{error:?}");
        assert_eq!(vm.resources(), Default::default());
    }

    #[test]
    fn capture_checks_cancellation_before_spending_snapshot_budget() {
        let mut vm = Vm::default();
        budget(&mut vm, 1 << 20, 1_000_000);
        vm.running = true;
        vm.cancellation.cancel();
        let error = vm
            .invoke(
                Value::Primitive("call-with-current-continuation"),
                vec![Value::Primitive("values")],
            )
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(vm.resources(), Default::default());
    }

    #[test]
    fn restore_checks_work_before_cloning_the_saved_continuation() {
        let mut vm = Vm::default();
        let value = vm
            .heap
            .alloc(Object::Continuation(triomphe::Arc::new(Continuation {
                frames: vec![Frame::Preserve(vec![Value::Boolean(true); 4096])],
                dynamic: Vec::new(),
                activation: vm.activation,
            })))
            .unwrap();
        budget(&mut vm, 1 << 20, 1);
        vm.running = true;
        let error = vm.callable_object(&value, 0).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Work"), "{error:?}");
        assert_eq!(vm.resources(), Default::default());
    }

    #[test]
    fn capture_accounts_for_handlers_owned_by_dynamic_winds() {
        let mut vm = Vm::default();
        vm.control.dynamic.extend(contexts());
        budget(&mut vm, 1024, 1_000_000);
        vm.running = true;
        let error = vm
            .invoke(
                Value::Primitive("call-with-current-continuation"),
                vec![Value::Primitive("values")],
            )
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Allocation"), "{error:?}");
        assert_eq!(vm.resources(), Default::default());
    }

    #[test]
    fn continuation_shape_includes_nested_handler_storage() {
        let continuation = Continuation {
            frames: vec![Frame::WindExit(contexts().remove(0))],
            dynamic: contexts(),
            activation: 0,
        };
        assert!(continuation.logical_bytes() >= 2 * 64 * 48);
        assert!(continuation.bytes() >= 2 * 64 * core::mem::size_of::<Dynamic>());
    }

    #[test]
    fn wind_handler_collection_checks_work_before_copying() {
        let mut vm = Vm::default();
        vm.control.dynamic.extend((0..64).map(|id| Dynamic {
            id,
            kind: DynamicKind::Handler(Value::Boolean(true)),
        }));
        budget(&mut vm, 1 << 20, 1);
        vm.running = true;
        let error = vm
            .invoke(
                Value::Primitive("dynamic-wind"),
                vec![Value::Primitive("values"); 3],
            )
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Work"), "{error:?}");
        assert_eq!(vm.control.dynamic.len(), 64);
        assert_eq!(vm.resources(), Default::default());
    }

    #[test]
    fn transfer_checks_scan_work_before_mutating_control_state() {
        let mut vm = Vm::default();
        vm.control.dynamic.extend(contexts());
        vm.control
            .frames
            .push(Frame::Preserve(vec![Value::Boolean(true)]));
        budget(&mut vm, 1 << 20, 1);
        vm.running = true;
        let error = vm
            .transfer(
                Continuation {
                    frames: Vec::new(),
                    dynamic: Vec::new(),
                    activation: vm.activation,
                },
                Vec::new(),
            )
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Work"), "{error:?}");
        assert_eq!(vm.control.dynamic.len(), 1);
        assert_eq!(vm.control.frames.len(), 1);
        assert_eq!(vm.resources(), Default::default());
    }
}

#[cfg(test)]
mod cooperative_submission_tests {
    use crate::{Cancellation, ErrorKind, RunState, Vm};
    use alloc::task::Wake;
    use alloc::{format, sync::Arc};
    use core::{
        future::Future,
        num::NonZeroUsize,
        pin::pin,
        sync::atomic::{AtomicUsize, Ordering},
        task::{Context, Poll, Waker},
    };

    #[derive(Default)]
    struct Notifications(AtomicUsize);
    impl Wake for Notifications {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    #[test]
    fn cooperative_compiler_resumes_after_reading_with_equal_resource_charges() {
        let program = format!("(begin {} 42)", "1 ".repeat(257));
        for interactive in [false, true] {
            let mut reference = Vm::default();
            let mut vm = Vm::default();
            if interactive {
                reference.enable_interaction().unwrap();
                vm.enable_interaction().unwrap();
            }
            reference.start(&program).unwrap();
            let mut sub = vm.prepare_named("embedded.ss", &program).unwrap();
            assert!(sub.read_slice(NonZeroUsize::MAX).unwrap().is_ready());
            {
                let mut future = pin!(sub.start_cooperatively(NonZeroUsize::new(16).unwrap()));
                let wakes = Arc::new(Notifications::default());
                let waker = Waker::from(wakes.clone());
                let mut polls = 0;
                loop {
                    match future.as_mut().poll(&mut Context::from_waker(&waker)) {
                        Poll::Ready(result) => {
                            result.unwrap();
                            break;
                        }
                        Poll::Pending => {
                            polls += 1;
                            assert_eq!(wakes.0.load(Ordering::Relaxed), polls);
                        }
                    }
                }
                assert!(polls >= 16);
            }
            assert_eq!(vm.resources(), reference.resources());
            let RunState::Complete(value) = vm.run_slice(10000).unwrap() else {
                panic!("expected 42")
            };
            assert_eq!(value.values, ["42"]);
        }
    }
    #[test]
    fn abandoning_or_cancelling_compiler_input_preserves_the_interaction() {
        let source = format!("(set! kept (begin {} 0))", "1 ".repeat(257));
        for cancel in [false, true] {
            let mut vm = Vm::default();
            vm.enable_interaction().unwrap();
            vm.eval("(define kept 42)").unwrap();
            let token = Cancellation::default();
            vm.set_cancellation(token.clone()).unwrap();
            let mut sub = vm.prepare_named("cancel.ss", &source).unwrap();
            assert!(sub.read_slice(NonZeroUsize::MAX).unwrap().is_ready());
            {
                let mut future = pin!(sub.start_cooperatively(NonZeroUsize::MIN));
                let mut context = Context::from_waker(Waker::noop());
                assert!(future.as_mut().poll(&mut context).is_pending());
                if cancel {
                    token.cancel();
                    let Poll::Ready(Err(error)) = future.as_mut().poll(&mut context) else {
                        panic!("expected cancellation")
                    };
                    assert_eq!(error.kind, ErrorKind::Cancelled);
                }
            }
            assert!(!vm.is_running());
            vm.set_cancellation(Cancellation::default()).unwrap();
            assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
        }
    }
}

#[cfg(test)]
#[path = "vm/reset_retirement_tests.rs"]
mod reset_retirement_tests;

#[cfg(test)]
#[path = "vm/delivery_retirement_tests.rs"]
mod delivery_retirement_tests;

#[cfg(test)]
mod dynamic_update_baseline {
    use super::*;
    #[test]
    fn dynamic_update_removed_wind_keeps_nested_owners() {
        let mut vm = Vm::default();
        vm.drain_execution_retirement(None).unwrap();
        let marker = triomphe::Arc::<str>::from("removed-wind");
        vm.control.dynamic.push(Dynamic {
            id: 7,
            kind: DynamicKind::Wind {
                before: Value::Boolean(false),
                after: Value::Boolean(false),
                handlers: (0..4096)
                    .map(|id| Dynamic {
                        id,
                        kind: DynamicKind::Handler(Value::Symbol(marker.clone().into())),
                    })
                    .collect(),
            },
        });
        vm.remove_dynamic(7);
        assert_eq!(
            triomphe::Arc::strong_count(&marker),
            4097,
            "removal synchronously destroyed nested handlers"
        );
    }
}

#[cfg(test)]
mod invoke_successor_baseline {
    use super::*;
    #[test]
    fn invoke_successor_type_rejection_keeps_wide_input_until_maintenance() {
        let mut vm = Vm::new(Limits {
            heap_bytes: 16 << 20,
            ..Default::default()
        })
        .unwrap();
        vm.start("42").unwrap();
        vm.drain_execution_retirement(None).unwrap();
        let marker = triomphe::Arc::<str>::from("rejected-call-arguments");
        let args = vec![Value::Symbol(marker.clone().into()); 4096];
        let before = triomphe::Arc::strong_count(&marker);
        assert_eq!(
            vm.invoke(Value::Boolean(false), args).unwrap_err().kind,
            ErrorKind::Type
        );
        assert_eq!(triomphe::Arc::strong_count(&marker), before);
        vm.drain_execution_retirement(None).unwrap();
        assert_eq!(triomphe::Arc::strong_count(&marker), 1);
    }
}

#[cfg(test)]
mod diagnostic_offset_tests {
    use super::*;

    fn degraded() -> Error {
        let mut failure = Error::from_message(ErrorKind::Type, String::new());
        failure.diagnostic_allocation_failed = true;
        failure
    }

    #[test]
    fn diagnostic_offset_keeps_current_instruction_without_span_storage() {
        let mut vm = Vm::default();
        vm.start("42").unwrap();
        vm.last_span = Some(crate::SourceSpan::synthetic_static("test.ss", 5, 13, 1, 6));
        let failure = vm.locate_error(degraded());
        assert_eq!(failure.offset, Some(5));
        assert!(failure.span.is_none() && failure.diagnostic_allocation_failed);
        assert_eq!(alloc::format!("{failure}"), "type:  (byte 5)");
        assert_eq!(vm.locate_error(degraded().at(0)).offset, Some(0));
    }

    #[test]
    fn diagnostic_offset_does_not_invent_a_location_or_reuse_a_finished_unit() {
        let mut vm = Vm::default();
        vm.eval("(+ 1 2)").unwrap();
        assert!(vm.last_span.is_some());
        assert_eq!(vm.locate_error(degraded()).offset, None);
        vm.start("42").unwrap();
        assert!(vm.last_span.is_none());
        assert_eq!(vm.locate_error(degraded()).offset, None);
    }
}

#[cfg(test)]
mod bytecode_objects_tests;

#[cfg(test)]
mod size_audit_tests {
    use super::*;

    #[test]
    fn vm_and_control_state_sizes_stay_bounded() {
        use core::mem::size_of;
        assert!(
            size_of::<control_state::State>() <= 1024,
            "control_state::State regressed above 1 KiB: {}",
            size_of::<control_state::State>()
        );
        assert!(
            size_of::<Heap>() <= 384,
            "Heap regressed above 384 B: {}",
            size_of::<Heap>()
        );
        assert!(
            size_of::<Vm>() <= 3584,
            "Vm regressed above 3.5 KiB: {}",
            size_of::<Vm>()
        );
    }
}
