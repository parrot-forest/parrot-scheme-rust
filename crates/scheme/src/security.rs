use crate::compiler::{Function, Op};
use crate::heap::{Object, Value};
use crate::vm::{Limits, Vm};
use crate::{Datum, Error, ErrorKind, LibrarySet, ResourceLimits, Result};
use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;
use sha2::{Digest, Sha256};

/// 四级可配置安全执行模式（对标 parrot-scheme-jvm EngineSecurityPolicy）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SecurityMode {
    /// L0：仅允许纯数据解析，禁止任何求值与 VM 执行。
    DataOnly = 0,
    /// L1-EXPR：超严格纯表达式（禁止闭包、递归、变异、宏与宿主调用）。
    RestrictedExpr = 1,
    /// L1-COMPUTE：受限纯函数计算（允许局部闭包与纯标准库，禁止变异、续体、I/O、eval 与宿主调用）。
    RestrictedPure = 2,
    /// L2：能力沙箱（纯标准库 + 宿主显式注入的受控 NativeLibrary，禁止无授权文件/eval/宿主 I/O）。
    CapabilitySandbox = 3,
    /// L3：可信宿主全权模式（保持既有默认 Vm::new 行为）。
    TrustedHost = 4,
}

/// 精确映射 `compiler::Op` 全部指令变体的位图白名单。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpcodeMask(u64);

impl OpcodeMask {
    pub const NATIVE_HOST: u64 = 1 << 0;
    pub const CONSTANT: u64 = 1 << 1;
    pub const SYNTAX_PLAN: u64 = 1 << 2;
    pub const BUILTIN: u64 = 1 << 3;
    pub const INVOKE_LIBRARY: u64 = 1 << 4;
    pub const LOAD: u64 = 1 << 5;
    pub const STANDARD: u64 = 1 << 6;
    pub const DECLARE: u64 = 1 << 7;
    pub const DEFINE: u64 = 1 << 8;
    pub const INITIALIZE: u64 = 1 << 9;
    pub const SET: u64 = 1 << 10;
    pub const POP: u64 = 1 << 11;
    pub const DUP: u64 = 1 << 12;
    pub const SWAP: u64 = 1 << 13;
    pub const CASE_LAMBDA: u64 = 1 << 14;
    pub const CASE_MATCH: u64 = 1 << 15;
    pub const BIND_VALUES: u64 = 1 << 16;
    pub const JUMP: u64 = 1 << 17;
    pub const JUMP_FALSE: u64 = 1 << 18;
    pub const CLOSURE: u64 = 1 << 19;
    pub const CALL: u64 = 1 << 20;
    pub const RETURN: u64 = 1 << 21;
    // 预留给 Phase 3 词法槽寻址指令
    pub const LOAD_LOCAL: u64 = 1 << 22;
    pub const INIT_LOCAL: u64 = 1 << 23;
    pub const SET_LOCAL: u64 = 1 << 24;

    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self((1 << 25) - 1);

    /// L1-EXPR：仅常量、纯读、条件跳转、纯原语调用与返回；禁止 Closure/CaseLambda/Set/Define/NativeHost/SyntaxPlan。
    pub const RESTRICTED_EXPR: Self = Self(
        Self::CONSTANT
            | Self::BUILTIN
            | Self::LOAD
            | Self::STANDARD
            | Self::LOAD_LOCAL
            | Self::POP
            | Self::DUP
            | Self::SWAP
            | Self::CASE_MATCH
            | Self::JUMP
            | Self::JUMP_FALSE
            | Self::CALL
            | Self::RETURN,
    );

    /// L1-COMPUTE：在 L1-EXPR 基础上允许局部闭包/递归与绑定，仍禁止 Set/SetLocal/NativeHost/SyntaxPlan。
    pub const RESTRICTED_PURE: Self = Self(
        Self::RESTRICTED_EXPR.0
            | Self::DECLARE
            | Self::DEFINE
            | Self::INITIALIZE
            | Self::INIT_LOCAL
            | Self::CLOSURE
            | Self::CASE_LAMBDA
            | Self::BIND_VALUES,
    );

    /// L2 能力沙箱：允许标准计算、库调用与受控 NativeHost；默认包含完整计算指令（由策略字段控制 eval/宏）。
    pub const CAPABILITY_SANDBOX: Self = Self(Self::ALL.0);

    pub const fn bits(self) -> u64 {
        self.0
    }

    pub const fn from_bits(bits: u64) -> Self {
        Self(bits & Self::ALL.0)
    }

    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub const fn contains(self, bit: u64) -> bool {
        (self.0 & bit) == bit
    }

    pub const fn is_subset_of(self, ceiling: Self) -> bool {
        (self.0 & !ceiling.0) == 0
    }

    pub(crate) fn bit_for_op(op: &Op) -> u64 {
        match op {
            Op::NativeHost(_) => Self::NATIVE_HOST,
            Op::Constant(_) => Self::CONSTANT,
            Op::SyntaxPlan(_) => Self::SYNTAX_PLAN,
            Op::Builtin(_) => Self::BUILTIN,
            Op::InvokeLibrary { .. } => Self::INVOKE_LIBRARY,
            Op::Load(_) => Self::LOAD,
            Op::LoadLocal(_, _) => Self::LOAD_LOCAL,
            Op::Standard(_) => Self::STANDARD,
            Op::Declare(_) => Self::DECLARE,
            Op::Define(_) => Self::DEFINE,
            Op::Initialize(_) => Self::INITIALIZE,
            Op::Set(_) => Self::SET,
            Op::SetLocal(_, _) => Self::SET_LOCAL,
            Op::Pop => Self::POP,
            Op::Dup => Self::DUP,
            Op::Swap => Self::SWAP,
            Op::CaseLambda(_) => Self::CASE_LAMBDA,
            Op::CaseMatch(_) => Self::CASE_MATCH,
            Op::BindValues { .. } => Self::BIND_VALUES,
            Op::Jump(_) => Self::JUMP,
            Op::JumpFalse(_) => Self::JUMP_FALSE,
            Op::Closure(_) => Self::CLOSURE,
            Op::Call(_, _) => Self::CALL,
            Op::Return => Self::RETURN,
        }
    }
}

/// 15 个纯计算 R6RS 标准子库（对应 parrot-scheme-jvm `PURE_STANDARD_LIBRARIES`）。
pub const PURE_STANDARD_LIBRARIES: &[&str] = &[
    "base",
    "lists",
    "control",
    "unicode",
    "bytevectors",
    "sorting",
    "arithmetic bitwise",
    "arithmetic fixnums",
    "arithmetic flonums",
    "conditions",
    "exceptions",
    "enums",
    "records inspection",
    "records procedural",
    "records syntactic",
];

/// L1 默认禁用的高危/变异/续体原语名称（canonical）。
const L1_DENIED_BINDINGS: &[&str] = &[
    "set!",
    "call/cc",
    "call-with-current-continuation",
    "dynamic-wind",
    "eval",
    "environment",
    "scheme-report-environment",
    "null-environment",
    "exit",
    "set-car!",
    "set-cdr!",
    "string-set!",
    "string-fill!",
    "vector-set!",
    "vector-fill!",
    "bytevector-u8-set!",
    "bytevector-s8-set!",
    "bytevector-uint-set!",
    "bytevector-sint-set!",
    "bytevector-u16-set!",
    "bytevector-s16-set!",
    "bytevector-u16-native-set!",
    "bytevector-s16-native-set!",
    "bytevector-u32-set!",
    "bytevector-s32-set!",
    "bytevector-u32-native-set!",
    "bytevector-s32-native-set!",
    "bytevector-u64-set!",
    "bytevector-s64-set!",
    "bytevector-u64-native-set!",
    "bytevector-s64-native-set!",
    "bytevector-ieee-single-set!",
    "bytevector-ieee-single-native-set!",
    "bytevector-ieee-double-set!",
    "bytevector-ieee-double-native-set!",
    "bytevector-fill!",
    "bytevector-copy!",
    "hashtable-set!",
    "hashtable-delete!",
    "hashtable-update!",
    "hashtable-clear!",
];

/// 内核级不可变安全执行策略（`no_std + alloc` 可用）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineSecurityPolicy {
    pub mode: SecurityMode,
    /// 防线 1：Reader 边界
    pub allow_cyclic_datum: bool,
    pub max_source_bytes: usize,
    pub max_ast_depth: usize,
    /// 防线 2：库与绑定白名单
    pub allowed_libraries: LibrarySet,
    pub allow_rnrs_umbrella: bool,
    pub denied_bindings: BTreeSet<String>,
    pub allow_user_libraries: bool,
    /// 防线 3：后展开字节码指令与宏控制
    pub allowed_opcodes: OpcodeMask,
    pub allow_procedural_macros: bool,
    /// 防线 4：运行期与输出纯度约束
    pub allow_dynamic_eval: bool,
    pub allow_call_cc: bool,
    pub allow_top_level_mutation: bool,
    pub allow_mutable_containers: bool,
    pub allow_host_io: bool,
    pub allow_filesystem: bool,
    pub allow_exit: bool,
    pub require_pure_data_result: bool,
    pub max_instruction_budget: u64,
    pub max_call_depth: usize,
    pub max_wall_time_ms: Option<u64>,
    pub max_result_depth: usize,
    pub max_result_nodes: usize,
    pub max_result_bytes: usize,
    pub resource_limits: ResourceLimits,
}

static TRUSTED_HOST_SHARED: spin::Once<triomphe::Arc<EngineSecurityPolicy>> = spin::Once::new();

pub(crate) fn trusted_host_shared() -> triomphe::Arc<EngineSecurityPolicy> {
    TRUSTED_HOST_SHARED
        .call_once(|| triomphe::Arc::new(EngineSecurityPolicy::trusted_host()))
        .clone()
}

impl Default for EngineSecurityPolicy {
    fn default() -> Self {
        Self::trusted_host()
    }
}

fn denied_set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| String::from(*s)).collect()
}

impl EngineSecurityPolicy {
    /// L0：纯数据模式，禁止任何求值。
    pub fn data_only() -> Self {
        let base = LibrarySet::only(&[]).expect("base library set");
        Self {
            mode: SecurityMode::DataOnly,
            allow_cyclic_datum: false,
            max_source_bytes: 64 << 10,
            max_ast_depth: 64,
            allowed_libraries: base,
            allow_rnrs_umbrella: false,
            denied_bindings: denied_set(L1_DENIED_BINDINGS),
            allow_user_libraries: false,
            allowed_opcodes: OpcodeMask::NONE,
            allow_procedural_macros: false,
            allow_dynamic_eval: false,
            allow_call_cc: false,
            allow_top_level_mutation: false,
            allow_mutable_containers: false,
            allow_host_io: false,
            allow_filesystem: false,
            allow_exit: false,
            require_pure_data_result: true,
            max_instruction_budget: 0,
            max_call_depth: 0,
            max_wall_time_ms: Some(0),
            max_result_depth: 64,
            max_result_nodes: 8192,
            max_result_bytes: (1 << 20) - 28,
            resource_limits: ResourceLimits {
                allocation_bytes: 4 << 20,
                source_bytes: 64 << 10,
                snapshot_bytes: 0,
                work_units: 100_000,
            },
        }
    }

    /// L1-EXPR：超严格纯表达式（禁止闭包、循环、变异、宏与宿主调用）。
    pub fn restricted_expr() -> Self {
        let libs = LibrarySet::only(&[
            "lists",
            "unicode",
            "bytevectors",
            "sorting",
            "arithmetic bitwise",
            "arithmetic fixnums",
            "arithmetic flonums",
        ])
        .expect("restricted expr library set");
        Self {
            mode: SecurityMode::RestrictedExpr,
            allow_cyclic_datum: false,
            max_source_bytes: 32 << 10,
            max_ast_depth: 48,
            allowed_libraries: libs,
            allow_rnrs_umbrella: false,
            denied_bindings: denied_set(L1_DENIED_BINDINGS),
            allow_user_libraries: false,
            allowed_opcodes: OpcodeMask::RESTRICTED_EXPR,
            allow_procedural_macros: false,
            allow_dynamic_eval: false,
            allow_call_cc: false,
            allow_top_level_mutation: false,
            allow_mutable_containers: false,
            allow_host_io: false,
            allow_filesystem: false,
            allow_exit: false,
            require_pure_data_result: true,
            max_instruction_budget: 25_000,
            max_call_depth: 64,
            max_wall_time_ms: Some(100),
            max_result_depth: 64,
            max_result_nodes: 4096,
            max_result_bytes: 256 << 10,
            resource_limits: ResourceLimits {
                allocation_bytes: 4 << 20,
                source_bytes: 32 << 10,
                snapshot_bytes: 0,
                work_units: 200_000,
            },
        }
    }

    /// L1-COMPUTE：受限纯函数计算（适合远程求值 `/user/parrot-eval` 与 L1 `.ss` 配置 DSL）。
    pub fn restricted_pure() -> Self {
        let libs = LibrarySet::only(PURE_STANDARD_LIBRARIES).expect("pure library set");
        Self {
            mode: SecurityMode::RestrictedPure,
            allow_cyclic_datum: false,
            max_source_bytes: 64 << 10,
            max_ast_depth: 64,
            allowed_libraries: libs,
            allow_rnrs_umbrella: false,
            denied_bindings: denied_set(L1_DENIED_BINDINGS),
            allow_user_libraries: false,
            allowed_opcodes: OpcodeMask::RESTRICTED_PURE,
            allow_procedural_macros: false,
            allow_dynamic_eval: false,
            allow_call_cc: false,
            allow_top_level_mutation: false,
            allow_mutable_containers: false,
            allow_host_io: false,
            allow_filesystem: false,
            allow_exit: false,
            require_pure_data_result: true,
            max_instruction_budget: 100_000,
            max_call_depth: 128,
            max_wall_time_ms: Some(200),
            max_result_depth: 64,
            max_result_nodes: 8192,
            max_result_bytes: (1 << 20) - 28,
            resource_limits: ResourceLimits {
                allocation_bytes: 8 << 20,
                source_bytes: 64 << 10,
                snapshot_bytes: 0,
                work_units: 1_000_000,
            },
        }
    }

    /// L2：能力沙箱（纯标准库 + 宿主显式注册的受控 NativeLibrary，适合受鉴权 SchemeActor 与扩展组件）。
    pub fn capability_sandbox() -> Self {
        let libs = LibrarySet::only(PURE_STANDARD_LIBRARIES).expect("capability library set");
        Self {
            mode: SecurityMode::CapabilitySandbox,
            allow_cyclic_datum: false,
            max_source_bytes: 128 << 10,
            max_ast_depth: 96,
            allowed_libraries: libs,
            allow_rnrs_umbrella: false,
            denied_bindings: denied_set(&[
                "eval",
                "environment",
                "scheme-report-environment",
                "null-environment",
                "exit",
            ]),
            allow_user_libraries: true,
            allowed_opcodes: OpcodeMask::CAPABILITY_SANDBOX,
            allow_procedural_macros: true,
            allow_dynamic_eval: false,
            allow_call_cc: true,
            allow_top_level_mutation: true,
            allow_mutable_containers: true,
            allow_host_io: false,
            allow_filesystem: false,
            allow_exit: false,
            require_pure_data_result: false,
            max_instruction_budget: 500_000,
            max_call_depth: 256,
            max_wall_time_ms: Some(5_000),
            max_result_depth: 64,
            max_result_nodes: 8192,
            max_result_bytes: (1 << 20) - 28,
            resource_limits: ResourceLimits {
                allocation_bytes: 32 << 20,
                source_bytes: 256 << 10,
                snapshot_bytes: 4 << 20,
                work_units: 10_000_000,
            },
        }
    }

    /// L3：可信宿主全权模式（与现有 `Vm::new` 默认行为 100% 兼容）。
    pub fn trusted_host() -> Self {
        Self {
            mode: SecurityMode::TrustedHost,
            allow_cyclic_datum: true,
            max_source_bytes: Limits::default().source_bytes,
            max_ast_depth: Limits::default().syntax_depth,
            allowed_libraries: LibrarySet::default(),
            allow_rnrs_umbrella: true,
            denied_bindings: BTreeSet::new(),
            allow_user_libraries: true,
            allowed_opcodes: OpcodeMask::ALL,
            allow_procedural_macros: true,
            allow_dynamic_eval: true,
            allow_call_cc: true,
            allow_top_level_mutation: true,
            allow_mutable_containers: true,
            allow_host_io: true,
            allow_filesystem: true,
            allow_exit: true,
            require_pure_data_result: false,
            max_instruction_budget: Limits::default().instructions,
            max_call_depth: Limits::default().frames,
            max_wall_time_ms: None,
            max_result_depth: usize::MAX,
            max_result_nodes: usize::MAX,
            max_result_bytes: usize::MAX,
            resource_limits: ResourceLimits::default(),
        }
    }

    pub fn is_trusted(&self) -> bool {
        self.mode == SecurityMode::TrustedHost
            && self.allowed_opcodes == OpcodeMask::ALL
            && self.denied_bindings.is_empty()
            && self.allow_rnrs_umbrella
            && self.allow_user_libraries
            && self.allow_procedural_macros
            && self.allow_dynamic_eval
            && self.allow_call_cc
            && self.allow_top_level_mutation
            && self.allow_mutable_containers
            && self.allow_host_io
            && self.allow_filesystem
            && self.allow_exit
            && !self.require_pure_data_result
    }

    /// 计算策略确定性 SHA-256 指纹，用于隔离不同安全策略的 `VmTemplate` 与 `CompiledProgram` 缓存。
    pub fn policy_digest(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update([self.mode as u8]);
        let flags: u16 = (u16::from(self.allow_cyclic_datum))
            | (u16::from(self.allow_rnrs_umbrella) << 1)
            | (u16::from(self.allow_user_libraries) << 2)
            | (u16::from(self.allow_procedural_macros) << 3)
            | (u16::from(self.allow_dynamic_eval) << 4)
            | (u16::from(self.allow_call_cc) << 5)
            | (u16::from(self.allow_top_level_mutation) << 6)
            | (u16::from(self.allow_mutable_containers) << 7)
            | (u16::from(self.allow_host_io) << 8)
            | (u16::from(self.allow_filesystem) << 9)
            | (u16::from(self.allow_exit) << 10)
            | (u16::from(self.require_pure_data_result) << 11);
        h.update(flags.to_le_bytes());
        h.update(self.allowed_opcodes.bits().to_le_bytes());
        h.update((self.max_source_bytes as u64).to_le_bytes());
        h.update((self.max_ast_depth as u64).to_le_bytes());
        h.update(self.max_instruction_budget.to_le_bytes());
        h.update((self.max_call_depth as u64).to_le_bytes());
        h.update(self.max_wall_time_ms.unwrap_or(u64::MAX).to_le_bytes());
        h.update((self.max_result_depth as u64).to_le_bytes());
        h.update((self.max_result_nodes as u64).to_le_bytes());
        h.update((self.max_result_bytes as u64).to_le_bytes());
        h.update(self.resource_limits.allocation_bytes.to_le_bytes());
        h.update(self.resource_limits.source_bytes.to_le_bytes());
        h.update(self.resource_limits.snapshot_bytes.to_le_bytes());
        h.update(self.resource_limits.work_units.to_le_bytes());
        for name in self.allowed_libraries.try_names().unwrap_or_default() {
            h.update((name.len() as u32).to_le_bytes());
            h.update(name.as_bytes());
        }
        h.update([0xff]);
        for name in &self.denied_bindings {
            h.update((name.len() as u32).to_le_bytes());
            h.update(name.as_bytes());
        }
        h.finalize().into()
    }

    /// Fail-Closed 天花板求交：请求策略不得突破 `ceiling` 的任何安全边界。
    pub fn clamp_within(&self, ceiling: &Self) -> Result<Self> {
        if self.mode > ceiling.mode {
            return Err(security_error(
                "security:profile-denied: requested security mode exceeds server ceiling",
            ));
        }
        if !self.allowed_opcodes.is_subset_of(ceiling.allowed_opcodes) {
            return Err(security_error(
                "security:profile-denied: requested opcodes exceed server ceiling",
            ));
        }
        if let Ok(req_libs) = self.allowed_libraries.try_names() {
            for lib in req_libs {
                if !ceiling.allowed_libraries.contains(lib) {
                    return Err(security_error(
                        "security:library-denied: requested library exceeds server ceiling",
                    ));
                }
            }
        }
        let mut denied = ceiling.denied_bindings.clone();
        denied.extend(self.denied_bindings.iter().cloned());
        let wall = match (self.max_wall_time_ms, ceiling.max_wall_time_ms) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        Ok(Self {
            mode: self.mode,
            allow_cyclic_datum: self.allow_cyclic_datum && ceiling.allow_cyclic_datum,
            max_source_bytes: self.max_source_bytes.min(ceiling.max_source_bytes),
            max_ast_depth: self.max_ast_depth.min(ceiling.max_ast_depth),
            allowed_libraries: self.allowed_libraries.clone(),
            allow_rnrs_umbrella: self.allow_rnrs_umbrella && ceiling.allow_rnrs_umbrella,
            denied_bindings: denied,
            allow_user_libraries: self.allow_user_libraries && ceiling.allow_user_libraries,
            allowed_opcodes: self.allowed_opcodes.intersection(ceiling.allowed_opcodes),
            allow_procedural_macros: self.allow_procedural_macros
                && ceiling.allow_procedural_macros,
            allow_dynamic_eval: self.allow_dynamic_eval && ceiling.allow_dynamic_eval,
            allow_call_cc: self.allow_call_cc && ceiling.allow_call_cc,
            allow_top_level_mutation: self.allow_top_level_mutation
                && ceiling.allow_top_level_mutation,
            allow_mutable_containers: self.allow_mutable_containers
                && ceiling.allow_mutable_containers,
            allow_host_io: self.allow_host_io && ceiling.allow_host_io,
            allow_filesystem: self.allow_filesystem && ceiling.allow_filesystem,
            allow_exit: self.allow_exit && ceiling.allow_exit,
            require_pure_data_result: self.require_pure_data_result
                || ceiling.require_pure_data_result,
            max_instruction_budget: self
                .max_instruction_budget
                .min(ceiling.max_instruction_budget),
            max_call_depth: self.max_call_depth.min(ceiling.max_call_depth),
            max_wall_time_ms: wall,
            max_result_depth: self.max_result_depth.min(ceiling.max_result_depth),
            max_result_nodes: self.max_result_nodes.min(ceiling.max_result_nodes),
            max_result_bytes: self.max_result_bytes.min(ceiling.max_result_bytes),
            resource_limits: ResourceLimits {
                allocation_bytes: self
                    .resource_limits
                    .allocation_bytes
                    .min(ceiling.resource_limits.allocation_bytes),
                source_bytes: self
                    .resource_limits
                    .source_bytes
                    .min(ceiling.resource_limits.source_bytes),
                snapshot_bytes: self
                    .resource_limits
                    .snapshot_bytes
                    .min(ceiling.resource_limits.snapshot_bytes),
                work_units: self
                    .resource_limits
                    .work_units
                    .min(ceiling.resource_limits.work_units),
            },
        })
    }

    /// 将安全策略硬上限收紧到 `Limits`。
    pub fn apply_to_limits(&self, base: &Limits) -> Limits {
        Limits {
            resources: ResourceLimits {
                allocation_bytes: base
                    .resources
                    .allocation_bytes
                    .min(self.resource_limits.allocation_bytes),
                source_bytes: base
                    .resources
                    .source_bytes
                    .min(self.resource_limits.source_bytes),
                snapshot_bytes: base
                    .resources
                    .snapshot_bytes
                    .min(self.resource_limits.snapshot_bytes),
                work_units: base
                    .resources
                    .work_units
                    .min(self.resource_limits.work_units),
            },
            source_bytes: base.source_bytes.min(self.max_source_bytes),
            syntax_depth: base.syntax_depth.min(self.max_ast_depth).min(512),
            frames: base.frames.min(self.max_call_depth),
            instructions: base.instructions.min(self.max_instruction_budget),
            ..base.clone()
        }
    }

    pub(crate) fn is_binding_denied(&self, name: &str) -> bool {
        self.denied_bindings.contains(name)
    }

    pub(crate) fn allows_native_host(&self) -> bool {
        matches!(
            self.mode,
            SecurityMode::CapabilitySandbox | SecurityMode::TrustedHost
        ) && self.allowed_opcodes.contains(OpcodeMask::NATIVE_HOST)
    }
}

pub(crate) fn security_error(message: &str) -> Error {
    Error::try_message(ErrorKind::Restriction, message)
}

pub(crate) fn is_security_error(error: &Error) -> bool {
    error.kind == ErrorKind::Restriction && error.message.starts_with("security:")
}

/// 防线 3：宏展开并编译后、执行第 1 条指令前的字节码指令与绑定白名单全量扫描。
pub(crate) fn verify_function_policy(
    function: &Function,
    policy: &EngineSecurityPolicy,
) -> Result<()> {
    if policy.is_trusted() {
        return Ok(());
    }
    if policy.mode == SecurityMode::DataOnly {
        return Err(security_error(
            "security:profile-denied: evaluation is forbidden in L0 DATA_ONLY mode",
        ));
    }
    for (ip, op) in function.code.iter().enumerate() {
        let bit = OpcodeMask::bit_for_op(op);
        let attach = |error: Error| match function.locations.get(ip).and_then(Option::as_ref) {
            Some(span) => error.with_span(span.clone()),
            None => error,
        };
        if !policy.allowed_opcodes.contains(bit) {
            return Err(attach(Error::try_formatted_message(
                ErrorKind::Restriction,
                format_args!(
                    "security:opcode-denied: opcode '{}' is forbidden by {:?} policy",
                    op.descriptor().opcode,
                    policy.mode
                ),
            )));
        }
        match op {
            Op::NativeHost(_) if !policy.allows_native_host() => {
                return Err(attach(security_error(
                    "security:opcode-denied: native host invocation is forbidden by policy",
                )));
            }
            Op::SyntaxPlan(_) if !policy.allow_procedural_macros => {
                return Err(attach(security_error(
                    "security:macro-denied: procedural macro plan is forbidden by policy",
                )));
            }
            Op::Set(name) if !policy.allow_top_level_mutation => {
                return Err(attach(Error::try_formatted_message(
                    ErrorKind::Restriction,
                    format_args!(
                        "security:opcode-denied: mutation of '{name}' is forbidden by policy"
                    ),
                )));
            }
            Op::Builtin(name) if policy.is_binding_denied(name) => {
                return Err(attach(Error::try_formatted_message(
                    ErrorKind::Restriction,
                    format_args!(
                        "security:binding-denied: builtin '{name}' is forbidden by policy"
                    ),
                )));
            }
            Op::Standard(name) | Op::Load(name) if policy.is_binding_denied(name) => {
                return Err(attach(Error::try_formatted_message(
                    ErrorKind::Restriction,
                    format_args!(
                        "security:binding-denied: binding '{name}' is forbidden by policy"
                    ),
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

/// 防线 4：输出纯度校验（`DatumVerifier`）——拒绝闭包、端口、宿主句柄、续体及循环结构。
pub(crate) fn verify_value_pure_data(
    vm: &Vm,
    value: &Value,
    max_depth: usize,
    max_nodes: usize,
    max_bytes: usize,
) -> Result<()> {
    let mut active = Vec::new();
    let mut nodes = 0usize;
    let mut bytes = 0usize;
    verify_value_inner(
        vm, value, 0, max_depth, max_nodes, max_bytes, &mut active, &mut nodes, &mut bytes,
    )
}

#[allow(clippy::too_many_arguments)]
fn verify_value_inner(
    vm: &Vm,
    value: &Value,
    depth: usize,
    max_depth: usize,
    max_nodes: usize,
    max_bytes: usize,
    active: &mut Vec<usize>,
    nodes: &mut usize,
    bytes: &mut usize,
) -> Result<()> {
    if depth > max_depth {
        return Err(security_error(
            "security:non-data-result: result nesting depth exceeded",
        ));
    }
    *nodes = nodes.saturating_add(1);
    if *nodes > max_nodes {
        return Err(security_error(
            "security:non-data-result: result node count exceeded",
        ));
    }
    match value {
        Value::Unspecified | Value::Nil | Value::Boolean(_) | Value::Character(_) => {
            *bytes = bytes.saturating_add(8);
            check_bytes(*bytes, max_bytes)
        }
        Value::Symbol(name) => {
            *bytes = bytes.saturating_add(name.len().max(1));
            check_bytes(*bytes, max_bytes)
        }
        Value::Primitive(_) | Value::Host(_) | Value::NativeHost(_) => Err(security_error(
            "security:non-data-result: procedure value cannot leave pure-data sandbox",
        )),
        Value::Object(slot) => {
            if active.contains(slot) {
                return Err(security_error(
                    "security:non-data-result: cyclic datum cannot leave pure-data sandbox",
                ));
            }
            match vm.heap.get(value)? {
                Object::Number(n) => {
                    *bytes = bytes.saturating_add(n.bytes().max(8));
                    check_bytes(*bytes, max_bytes)
                }
                Object::String(chars, _) => {
                    *bytes = bytes.saturating_add(chars.len().saturating_mul(4));
                    check_bytes(*bytes, max_bytes)
                }
                Object::Bytevector(data, _) => {
                    *bytes = bytes.saturating_add(data.len());
                    check_bytes(*bytes, max_bytes)
                }
                Object::Pair(car, cdr, _) => {
                    let car = car.clone();
                    let cdr = cdr.clone();
                    active
                        .try_reserve(1)
                        .map_err(|_| Error::allocation_failed("Datum verifier stack failed"))?;
                    active.push(*slot);
                    let res = (|| {
                        verify_value_inner(
                            vm,
                            &car,
                            depth + 1,
                            max_depth,
                            max_nodes,
                            max_bytes,
                            active,
                            nodes,
                            bytes,
                        )?;
                        verify_value_inner(
                            vm,
                            &cdr,
                            depth + 1,
                            max_depth,
                            max_nodes,
                            max_bytes,
                            active,
                            nodes,
                            bytes,
                        )
                    })();
                    active.pop();
                    res
                }
                Object::PagedPair => {
                    let (car_ref, cdr, _) = vm
                        .heap
                        .pair_fields(value)
                        .ok_or_else(|| security_error("security:non-data-result: invalid pair"))?;
                    let car = car_ref.clone();
                    active
                        .try_reserve(1)
                        .map_err(|_| Error::allocation_failed("Datum verifier stack failed"))?;
                    active.push(*slot);
                    let res = (|| {
                        verify_value_inner(
                            vm,
                            &car,
                            depth + 1,
                            max_depth,
                            max_nodes,
                            max_bytes,
                            active,
                            nodes,
                            bytes,
                        )?;
                        verify_value_inner(
                            vm,
                            &cdr,
                            depth + 1,
                            max_depth,
                            max_nodes,
                            max_bytes,
                            active,
                            nodes,
                            bytes,
                        )
                    })();
                    active.pop();
                    res
                }
                Object::Vector(slots, _) => {
                    let items: Vec<Value> = slots.iter().cloned().collect();
                    active
                        .try_reserve(1)
                        .map_err(|_| Error::allocation_failed("Datum verifier stack failed"))?;
                    active.push(*slot);
                    let res = (|| {
                        for item in &items {
                            verify_value_inner(
                                vm,
                                item,
                                depth + 1,
                                max_depth,
                                max_nodes,
                                max_bytes,
                                active,
                                nodes,
                                bytes,
                            )?;
                        }
                        Ok(())
                    })();
                    active.pop();
                    res
                }
                Object::Closure { .. }
                | Object::CaseClosure(_)
                | Object::Continuation(_)
                | Object::Port(_)
                | Object::HostReference(_)
                | Object::Env { .. }
                | Object::LexicalEnv { .. }
                | Object::EvaluationEnvironment(_)
                | Object::RecordType(_)
                | Object::Record(_, _)
                | Object::ConstructorDescriptor { .. }
                | Object::Native(_)
                | Object::Condition(_)
                | Object::Hashtable(_)
                | Object::ReaderToken(_)
                | Object::Eof
                | Object::Codec(_)
                | Object::Transcoder(_)
                | Object::Syntax(_)
                | Object::SyntaxPlan(_)
                | Object::VariableTransformer(_)
                | Object::PortPosition { .. }
                | Object::Promise { .. }
                | Object::Enumeration { .. } => Err(security_error(
                    "security:non-data-result: non-serializable runtime object cannot leave pure-data sandbox",
                )),
            }
        }
    }
}

fn check_bytes(bytes: usize, max_bytes: usize) -> Result<()> {
    if bytes > max_bytes {
        return Err(security_error(
            "security:non-data-result: result byte size exceeded",
        ));
    }
    Ok(())
}

/// 公开的 L0 纯数据 Datum 结构校验器（支持 `no_std + alloc`）。
pub fn verify_datum_pure(
    datum: &Datum,
    max_depth: usize,
    max_nodes: usize,
    max_bytes: usize,
) -> Result<()> {
    fn visit(
        datum: &Datum,
        depth: usize,
        max_depth: usize,
        nodes: &mut usize,
        max_nodes: usize,
        bytes: &mut usize,
        max_bytes: usize,
    ) -> Result<()> {
        if depth > max_depth {
            return Err(security_error(
                "security:non-data-result: datum nesting depth exceeded",
            ));
        }
        *nodes = nodes.saturating_add(1);
        if *nodes > max_nodes {
            return Err(security_error(
                "security:non-data-result: datum node count exceeded",
            ));
        }
        match datum {
            Datum::Unspecified | Datum::Boolean(_) | Datum::Character(_) => {
                *bytes = bytes.saturating_add(8);
                check_bytes(*bytes, max_bytes)
            }
            Datum::Number(n) => {
                *bytes = bytes.saturating_add(n.bytes().max(8));
                check_bytes(*bytes, max_bytes)
            }
            Datum::Symbol(s) | Datum::String(s) => {
                *bytes = bytes.saturating_add(s.len().max(1));
                check_bytes(*bytes, max_bytes)
            }
            Datum::Bytevector(b) => {
                *bytes = bytes.saturating_add(b.len());
                check_bytes(*bytes, max_bytes)
            }
            Datum::List(items, tail) => {
                for item in items {
                    visit(item, depth + 1, max_depth, nodes, max_nodes, bytes, max_bytes)?;
                }
                if let Some(t) = tail {
                    visit(t, depth + 1, max_depth, nodes, max_nodes, bytes, max_bytes)?;
                }
                Ok(())
            }
            Datum::Vector(items) => {
                for item in items {
                    visit(item, depth + 1, max_depth, nodes, max_nodes, bytes, max_bytes)?;
                }
                Ok(())
            }
        }
    }
    let mut nodes = 0usize;
    let mut bytes = 0usize;
    visit(datum, 0, max_depth, &mut nodes, max_nodes, &mut bytes, max_bytes)
}
