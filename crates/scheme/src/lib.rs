#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
//! Rust 原生 Scheme 语言运行时。当前实现范围和剩余标准能力见 docs/PLAN.md。
extern crate alloc;

#[cfg(feature = "std")]
mod async_io;

#[cfg(test)]
mod base_numeric_contract_tests;
#[cfg(test)]
mod bitwise_contract_tests;
mod bytevectors;
mod call_trace;
mod cancellation;
mod codecs;
pub use codecs::HOST_LINE_SEPARATOR;
mod angle_work;
mod arithmetic_slice;
mod binary_float;
mod checked_magnitude;
mod compilation_inspector;
mod compiler;
mod complex;
mod conditions;
mod container_fill;
mod custom_join;
mod custom_ports;
#[cfg(test)]
mod datum_roundtrip_tests;
mod decimal;
#[cfg(feature = "std")]
mod engine;
mod enumerations;
mod env_bindings;
mod error;
mod evaluation;
mod exact_complex_trig;
#[cfg(feature = "std")]
mod executor;
mod files;
mod finite_decimal;
mod flonums;
mod gc_work;
mod half_pi;
mod hashtables;
mod heap;
#[cfg(feature = "std")]
pub mod host_bindings;
#[cfg(test)]
mod host_boundary_budget_tests;
pub mod host_contract;
#[cfg(feature = "std")]
pub mod host_execution;
mod host_io;
#[cfg(feature = "std")]
pub mod host_registry;
mod instruction_set;
mod integer_input;
mod integers;
#[cfg(feature = "std")]
mod interrupt;
mod libraries;
mod library_set;
#[cfg(test)]
mod mixed_arithmetic_contract_tests;
mod name_table;
mod native;
#[cfg(test)]
mod native_domain_tests;
mod native_work;
mod num_bigint_ext;
mod number;
#[cfg(test)]
mod number_resource_tests;
mod number_text;
mod numeric;
#[cfg(test)]
mod numeric_budget_tests;
#[cfg(feature = "std")]
mod owner_cell;
#[cfg(feature = "std")]
mod shared_handle;
#[cfg(feature = "std")]
pub use shared_handle::{SharedHandle, WeakHandle};
#[cfg(all(test, feature = "std"))]
mod owner_contract_tests;
#[cfg(test)]
mod ownership_budget_tests;
#[cfg(feature = "std")]
mod pending;
mod port_token;
mod ports;
mod power_work;
#[cfg(test)]
mod primitive_cancellation_tests;
mod primitives;
mod programs;
mod promises;
mod reader;
#[cfg(test)]
mod reader_resource_tests;
mod records;
mod reduced_angle;
mod references;
mod resources;
mod runtime_costs;
mod security;
mod template;

/// 仅供受控资源故障测试使用；默认构建不启用此模块。
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support {
    pub use crate::compiler::SharedInstructionProbe;
    pub use crate::compiler::record_allocation_probe::RealmRecordProbe;
    pub use crate::compiler::syntax_rules::retirement::SyntaxRetirementProbe;
    pub use crate::heap::ContinuationCursorProbe;
    pub use crate::heap::{EnvironmentGcProbe, SyntaxCursorProbe};
    pub use crate::source_retirement::SourceRetirementProbe;
    pub use crate::values::prepare_host_reference_publication;
    pub use crate::vm::admission_retirement::AdmissionRetirementProbe;
    pub use crate::vm::bytecode_objects_probe::BytecodeObjectsProbe;
    pub use crate::vm::collection_snapshot_probe::CollectionSnapshotProbe;
    pub use crate::vm::condition_temporary_probe::ConditionTemporaryProbe;
    pub use crate::vm::dynamic_successor_probe::DynamicSuccessorProbe;
    pub use crate::vm::dynamic_update::DynamicUpdateProbe;
    pub use crate::vm::environment_publication_probe::{
        CompiledEnvironmentProbe, EnvironmentPublicationProbe, ReportEnvironmentProbe,
    };
    pub use crate::vm::environment_temporary_probe::{
        EnvironmentInputProbe, EnvironmentTemporaryProbe,
    };
    pub use crate::vm::invoke_inputs::InvokeInputProbe;
    pub use crate::vm::invoke_successors::InvocationSuccessorProbe;
    pub use crate::vm::library_state_probe::LibraryStateProbe;
    pub use crate::vm::numeric_operand_probe::NumericOperandsProbe;
    pub use crate::vm::record_temporary_probe::RecordTemporaryProbe;
    pub use crate::vm::reset_retirement::{DeliveryRetirementProbe, ResetRetirementProbe};
    pub use crate::vm::return_locals_probe::ReturnLocalsProbe;

    pub use crate::library_set::BootstrapProbe;

    pub fn resolve_selected_bootstrap(selection: &crate::LibrarySet) -> crate::Result<usize> {
        selection.bootstrap().map(|b| b.forms.len())
    }

    /// 在真实 VM 构造中，仅对标准条件类型初始化启用调用方的分配器探针。
    pub fn observe_condition_initialization(
        begin: impl FnOnce(),
        end: impl FnOnce(),
    ) -> crate::Result<crate::Vm> {
        crate::Vm::build_with_conditions(
            Default::default(),
            Default::default(),
            None,
            Default::default(),
            |vm| {
                begin();
                let result = crate::conditions::initialize(vm);
                end();
                result
            },
        )
    }

    /// 直接调用生产导入入口；测试分配器控制真实内存拒绝。
    pub fn resolve_builtin_import(
        form: &crate::Datum,
        selection: Option<&crate::LibrarySet>,
        cancellation: &crate::Cancellation,
    ) -> crate::Result<usize> {
        match selection {
            Some(selection) => selection.import_set(form, cancellation),
            None => crate::libraries::import_set(form, 0, cancellation),
        }
        .map(|imports| imports.len())
    }

    /// 直接调用动态编译上下文交接，返回交接两侧的取消句柄。
    pub fn take_expansion_cancellation(
        cancellation: crate::Cancellation,
    ) -> (crate::Cancellation, crate::Cancellation) {
        let mut expansion = crate::compiler::Expansion::with_token(cancellation);
        let taken = expansion.take_for_compilation();
        (expansion.cancellation, taken.cancellation)
    }

    /// 返回编译器标识符的实际存储大小，供测试分配器执行真实拒绝。
    pub fn syntax_identifier_storage_bytes() -> usize {
        core::mem::size_of::<crate::compiler::Identifier>()
    }

    /// 返回编译器语法节点的实际存储大小，供组合数据拒绝测试使用。
    pub fn syntax_datum_storage_bytes() -> usize {
        core::mem::size_of::<crate::compiler::Datum>()
    }

    /// 直接构造 VM 使用的文件会话；真实分配拒绝由测试分配器执行。
    pub fn try_file_session() -> crate::Result<()> {
        crate::files::Session::try_default().map(drop)
    }
    #[cfg(feature = "std")]
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// 串行化使用一次性故障注入的测试，避免并行用例互相消费故障标志。
    #[cfg(feature = "std")]
    pub fn lock() -> std::sync::MutexGuard<'static, ()> {
        LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[cfg(not(feature = "std"))]
    static CORE_LOCK: spin::Mutex<()> = spin::Mutex::new(());

    /// 无 std 的故障注入同样串行化；只用于显式启用的 test-support。
    #[cfg(not(feature = "std"))]
    pub fn lock() -> spin::MutexGuard<'static, ()> {
        CORE_LOCK.lock()
    }

    /// 让下一次共享编译器指令搬迁发布返回 Resource。
    pub fn fail_next_relocated_instructions_arc() {
        crate::runtime_costs::fail_next_relocated_instructions_arc();
    }

    /// 让下一次宏展开来源事件发布返回 Resource。
    pub fn fail_next_source_expansion_arc() {
        crate::runtime_costs::fail_next_source_expansion_arc();
    }

    /// 让下一次 VM 根句柄注册表共享控制块发布返回 Resource。
    pub fn fail_next_root_registry_arc() {
        crate::runtime_costs::fail_next_root_registry_arc();
    }

    /// 让 VM 编译器 Realm 的共享库表发布返回 Resource。
    pub fn fail_next_realm_arc() {
        crate::runtime_costs::fail_next_realm_arc();
    }

    /// 让下一次 define-enumeration 的共享定义上下文发布返回 Resource。
    pub fn fail_next_enumeration_context_arc() {
        crate::runtime_costs::fail_next_enumeration_context_arc();
    }

    /// 让下一次 NativeExecutionDomain 共享排除标志发布返回 Resource。
    pub fn fail_next_native_domain_arc() {
        crate::runtime_costs::fail_next_native_domain_arc();
    }

    /// 让下一次宿主注册表共享状态发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_host_registry_arc() {
        crate::runtime_costs::fail_next_host_registry_arc();
    }

    /// 让下一次宿主注册表所有者谓词装箱返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_host_registry_owner() {
        crate::runtime_costs::fail_next_host_registry_owner();
    }

    /// 让下一次宿主截止时间计时器发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_host_deadline_timer() {
        crate::runtime_costs::fail_next_host_deadline_timer();
    }

    /// 让下一次 HostIdentity 公开句柄发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_host_identity_arc() {
        crate::runtime_costs::fail_next_host_identity_arc();
    }

    /// 让下一次 HostAuthority 公开句柄发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_host_authority_arc() {
        crate::runtime_costs::fail_next_host_authority_arc();
    }

    /// 让下一次 Fiber 宿主 enrollment 句柄发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_host_enrollment_arc() {
        crate::runtime_costs::fail_next_host_enrollment_arc();
    }

    /// 让下一次 OwnedChannels 工厂句柄发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_owned_channel_factory() {
        crate::runtime_costs::fail_next_owned_channel_factory();
    }

    /// 让下一次 OwnedChannels 身份表预留返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_owned_channel_registry() {
        crate::runtime_costs::fail_next_owned_channel_registry();
    }

    /// 让下一次 Engine/Executor 唤醒信号发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_wake_signal() {
        crate::runtime_costs::fail_next_wake_signal();
    }

    /// 让下一次 ExecutionPause 公开回执控制块发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_execution_pause_arc() {
        crate::runtime_costs::fail_next_execution_pause_arc();
    }

    /// 让下一次 VM 待完成操作唤醒信号发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_pending_wake_signal() {
        crate::runtime_costs::fail_next_pending_wake_signal();
    }

    /// 让下一次 SchemeExecutor 任务共享句柄发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_executor_task_arc() {
        crate::runtime_costs::fail_next_executor_task_arc();
    }

    /// 让 VM 文件系统会话的共享句柄发布返回 Resource。
    #[cfg(feature = "std")]
    pub fn fail_next_filesystem_arc() {
        crate::runtime_costs::fail_next_filesystem_arc();
    }
}
#[cfg(test)]
mod shortest_decimal_tests;
mod source;
mod source_name;
mod source_retirement;
#[cfg(test)]
mod specialized_numeric_tests;
mod standard_libraries;
mod stdlib;
mod strict_math;
mod syntax;
#[cfg(test)]
mod syntax_context_resource_tests;
mod unicode;
mod utf8_capture;
mod values;
mod vm;
#[cfg(feature = "std")]
mod wake;

#[cfg(feature = "std")]
pub use async_io::{AsyncByteChannel, Channels, IoBytes, IoCompletion, IoReply, OwnedChannels};
pub use call_trace::{CallFrame, CallTrace};
pub use cancellation::{Cancellation, CancellationSignal};
pub use compilation_inspector::{
    CompilationInspector, ExpansionStep, Inspection, InspectionIdentifier,
};
#[cfg(feature = "std")]
pub use engine::{Engine, EngineConfig, Fiber, FiberState, Interaction};
pub use error::{Error, ErrorCause, ErrorKind, Result};
#[cfg(feature = "std")]
pub use executor::{
    AwaitError, Enrollment, Execution, ExecutionPause, ExecutionScope, SchemeExecutor,
};
#[cfg(feature = "std")]
pub use files::OsFileSystem;
pub use files::{
    FileError, FileErrorKind, FileHandle, FileOptions, FileResult, FileSystem, FileSystemHandle,
};
pub use host_io::{HostIo, HostIoResult, HostStream};
pub use instruction_set::{INSTRUCTION_SET_VERSION, InstructionEntry, instruction_set};
#[cfg(feature = "std")]
pub use interrupt::ThreadInterrupt;
pub use library_set::LibrarySet;
pub use native::{NativeContext, NativeExecutionDomain, NativeFunction, NativeLibrary};
pub use number::Number;
#[cfg(feature = "std")]
pub use pending::{Clock, ExecutionIdentity, FatalPanic, HostOutcome, PendingState, PendingToken};
pub use reader::{
    Datum, DatumInput, DatumReader, InputStatus, LocatedDatum, StreamDatumReader, read, read_one,
    read_with_cancellation,
};
pub use references::{HostReference, HostType};
pub use resources::{ResourceLimits, ResourceUsage};
pub use security::{
    EngineSecurityPolicy, OpcodeMask, PURE_STANDARD_LIBRARIES, SecurityMode, verify_datum_pure,
};
pub use source::{
    ExpansionTrace, SourceExpansion, SourceIdentity, SourceRevision, SourceSpan, SourceText,
    expansion_trace,
};
pub use source_name::SourceName;
pub use template::{
    CompiledCache, CompiledCacheStats, CompiledProgram, VmMode, VmTemplate, VmTemplateConfig,
};
pub use values::{Root, ValueKind};
pub use vm::{
    DebugBindings, DebugEvent, DebugFrame, DebugMode, DebugSnapshot, DebugTrace, Debugger,
    Evaluation, Limits, RunState, Statistics, Submission, Vm,
};

/// 与导入解析器共用的标准库导出声明，返回只读静态名称。
#[derive(Clone, Copy, Debug)]
pub struct StandardLibrary {
    pub component: &'static str,
    pub values: &'static [&'static str],
    pub syntax: &'static [&'static str],
}
pub fn standard_libraries() -> impl ExactSizeIterator<Item = StandardLibrary> {
    standard_libraries::STANDARD
        .iter()
        .map(|&(component, values, syntax)| StandardLibrary {
            component,
            values,
            syntax,
        })
}
