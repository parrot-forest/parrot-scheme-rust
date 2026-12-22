# `parrot-scheme-rust` 安全执行分级（L0–L3）、防宏走私白名单与 Parrot S-Expr 1.0（`+datum`）协议设计

- **所属仓库**：`parrot-scheme-rust`（内核级安全策略与 Verifier，`no_std + alloc`）× `parrot`（`parrot-remote` L0 `+datum`、`parrot-scheme` L1/L2 受限求值与配置 DSL）
- **开发分支**：`parrot-scheme-rust` (`feat/shared-vm-and-parrot-interop`) × `parrot` (`scheme-rust-check`)
- **规格对标**：对齐 `parrot-scheme-jvm/docs/ENGINE-SECURITY-AND-DATA-PROTOCOL.md` 与 `merak/docs/SCHEME-DATA-AND-CONFIG-DESIGN.md`
- **关联文档**：总架构与共享 VM 详设见 [`PARROT-RUST-BIDIRECTIONAL-AND-SHARED-VM-DESIGN.md`](PARROT-RUST-BIDIRECTIONAL-AND-SHARED-VM-DESIGN.md)；施工计划见 [`PARROT-RUST-INTEROP-EXECUTION-PLAN.md`](PARROT-RUST-INTEROP-EXECUTION-PLAN.md)

---

## 1. 背景与安全铁律

`parrot-scheme-rust` 现有 `LibrarySet` 在 [`LIBRARY-PROFILES.md`](LIBRARY-PROFILES.md#L66) 中明确声明**“库配置不是安全沙箱”**；现有字节码校验器 [`compiler/verifier.rs`](../crates/scheme/src/compiler/verifier.rs#L144-L342) 仅做结构与栈平衡检查；同时源码审计暴露了三个安全短板：

1. **无操作码/原语策略白名单**：仅靠源码导入检查可被卫生宏或 `(import (rename ...))` 绕过；
2. **宏展开 VM 继承宿主副作用能力**：[`compiler/expansion.rs:597-615`](../crates/scheme/src/compiler/expansion.rs#L597-L615) 的 `with_expansion_vm` 将父 VM 的 `filesystem`、`native_functions` 和 `host_io` 无条件克隆给宏展开期 VM，若允许 `syntax-case`，宏期代码可直接触碰宿主能力；
3. **默认配置偏宽松**：`EngineConfig::default()` 在 `std` 下默认挂载 `OsFileSystem`，`parrot/interop/scheme` 也直接调用完整 `(rnrs)` 的 `Vm::new`。

为使 `parrot-scheme-rust` 安全承载**不可信/半可信风控规则、动态路由谓词、可计算配置 DSL 与远程受限求值（`/user/parrot-eval`）**，内核贯彻两条铁律：
- **Fail-Closed 显式分级（L0–L3）**：纯数据解析与受限代码求值物理隔离；受限执行必须显式声明 `EngineSecurityPolicy`，默认拒绝高危操作；
- **宏展开后字节码层强制拦截**：所有宏展开与绑定重命名都在编译期消解完毕，**后展开 `verify_sliced` 字节码白名单**与**宏期零宿主能力剥离**共同保证无法绕过。

---

## 2. 四级安全执行分级（Tiered Security Profiles）

| 安全等级 | Profile 枚举 | 允许求值 | 字节码指令白名单（针对 `compiler::Op`） | 标准库与原语白名单 | 宏展开期宿主能力 | 典型场景 |
| --- | --- | --- | --- | --- | --- | --- |
| **L0** | `SecurityMode::DataOnly` | **禁止**（仅 `DatumReader` / `sexpr.rs`） | 无（不创建 `Vm`） | 无 | 无 | Wire 1.0 `+datum` 报文、静态 `.sexp` 配置 |
| **L1-EXPR** | `SecurityMode::RestrictedExpr` | **允许（纯表达式）** | 禁 `Closure`、`CaseLambda`、`Set`、`SetLocal`、`Define`、`SyntaxPlan`、`NativeHost`、`InvokeLibrary` | 极简纯表达式子集（无 `set!`、`call/cc`、`dynamic-wind`、`eval`、无循环闭包） | 禁止用户宏 | 查询过滤谓词、简单路由条件、静态规则表达式 |
| **L1-COMPUTE** | `SecurityMode::RestrictedPure` | **允许（纯函数计算）** | 禁 `Set`、`SetLocal`、`NativeHost`（仅允许纯计算指令与局部闭包/递归） | 15 个纯 R6RS 子库（`base` 裁剪版、`lists`、`control`、`unicode`、`bytevectors`、`sorting`、`arithmetic fixnums/flonums` 等），禁 `(rnrs)` 伞库及一切 I/O、文件、进程、`eval`、`mutable-*` | 剥离 `filesystem`、`native_functions`、`host_io`；仅允许纯计算宏（或按开关禁用 `syntax-case`） | **远程受限求值 `/user/parrot-eval`**、**L1 `.ss` 可计算配置 DSL**、复杂风控规则 |
| **L2** | `SecurityMode::CapabilitySandbox` | **允许（能力沙箱）** | 标准计算指令 + 受控 `NativeHost`（仍禁无约束动态 `eval` 与无授权 `filesystem`） | 纯 R6RS 子库 + 宿主显式注入的受控 `NativeLibrary`（如 `(parrot actor)`、`(parrot component)`、`(merak)`） | 剥离 `filesystem` 与未标记 `macro_safe` 的 `native_functions` | 经鉴权部署的 `SchemeActor`、Merak 节点、FSM Guard/Action、Rust Actor 内嵌业务脚本 |
| **L3** | `SecurityMode::TrustedHost` | **允许（宿主全权）** | 完整 22+ 指令集 | 完整 R6RS 标准库 + 宿主本地受控 I/O | 按宿主配置继承 | 本地 CLI、开发调试、可信启动脚本（兼容现有默认 `Vm::new`） |

---

## 3. `EngineSecurityPolicy` 与内核四道纵深防线详细设计

### 3.1 策略数据结构（`crates/scheme/src/security.rs`，`no_std + alloc`）

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SecurityMode {
    DataOnly,
    RestrictedExpr,
    RestrictedPure,
    CapabilitySandbox,
    TrustedHost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpcodeMask(u64); // 精确位图覆盖 compiler::Op 全部变体（含新增 LoadLocal/InitLocal/SetLocal）

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineSecurityPolicy {
    pub mode: SecurityMode,
    /// 防线 1：Reader 边界
    pub allow_cyclic_datum: bool,       // L0/L1 = false
    pub max_source_bytes: usize,        // L1 默认 64 KiB
    pub max_ast_depth: usize,           // L0/L1 默认 64（L1-EXPR 48）
    /// 防线 2：库与绑定白名单
    pub allowed_libraries: LibrarySet,  // L1 禁止 (rnrs) 伞库与 I/O/files/eval/programs/mutable-*
    pub denied_bindings: BTreeSet<String>, // 例如 set!, call/cc, call-with-current-continuation, dynamic-wind, eval, environment
    pub allow_user_libraries: bool,     // L1 = false；L2 仅允许 AdmittedLibrarySet
    /// 防线 3：后展开字节码指令与原语白名单
    pub allowed_opcodes: OpcodeMask,
    pub allow_procedural_macros: bool,  // L1-EXPR = false；L1-COMPUTE 可选且强制剥离宿主能力
    /// 防线 4：运行期与输出纯度硬约束
    pub allow_dynamic_eval: bool,       // L1/L2 = false
    pub allow_call_cc: bool,            // L1 = false
    pub allow_top_level_mutation: bool, // L1 = false
    pub allow_mutable_containers: bool, // L1-EXPR = false
    pub allow_host_io: bool,            // L1 = false（强制丢弃输出且禁端口）
    pub allow_filesystem: bool,         // L1/L2 = false
    pub require_pure_data_result: bool, // L1 = true（触发 DatumVerifier）
    pub max_instruction_budget: u64,    // L1-EXPR 25_000；L1-COMPUTE 100_000
    pub max_call_depth: usize,          // L1 默认 128（在 Vm CALL 路径真实执行！）
    pub max_wall_time_ms: Option<u64>,  // L1-EXPR 100ms；L1-COMPUTE 200ms
    pub resource_limits: ResourceLimits,
}
```

- **向后兼容**：现有无策略 `Vm::new` / `Vm::with_libraries` 默认使用 `EngineSecurityPolicy::trusted_host()`（L3）；新入口 `Vm::with_policy`、`VmTemplate::try_new`、`Engine::with_policy` 显式应用策略，且 `EngineSecurityPolicy` 实现确定性 `policy_digest() -> [u8; 32]` 纳入 `VmTemplate` 与 `CompiledProgram` 缓存键。
- **策略天花板求交（Ceiling Clamp）**：提供 `EngineSecurityPolicy::clamp_within(&self, ceiling: &Self) -> Result<Self>`，保证下级调用方或远程 `/user/parrot-eval` 请求只能**收紧**而绝不能**放宽**服务端上限。

### 3.2 内核四道纵深防线

```mermaid
flowchart TB
    IN["输入 Scheme 源码 / S-Expr 字节流"]
    F1["防线 1: DatumReader 词法与结构边界 (reader.rs)"]
    F2["防线 2: LibrarySet 与绑定级裁剪 (library_set.rs / libraries.rs)"]
    F2B["防线 2.5: 宏展开 VM 宿主能力剥离 (compiler/expansion.rs)"]
    F3["防线 3: 后展开字节码指令与原语白名单 (compiler/verifier.rs)"]
    F4["防线 4: VM 运行期深度/配额/看门狗 + DatumVerifier 输出纯度校验 (vm.rs)"]

    IN --> F1 --> F2 --> F2B --> F3 --> F4
```

#### 各防线精确源码改造点

1. **防线 1 — `crates/scheme/src/reader.rs`**：
   - 在 `DatumReader` 增加 `max_ast_depth` 递归计数与 `allow_cyclic_datum: bool`（L0/L1 为 `false`，遇到 `#n=` / `#n#` 立即返回 `ErrorKind::Security` / `security:cyclic-datum-denied`）。
2. **防线 2 — `crates/scheme/src/libraries.rs` & `library_set.rs`**：
   - 导入解析前检查 `policy.allowed_libraries`（L1 严格拒绝 `(rnrs)` 伞库与未授权库，`security:library-denied`）；
   - 导出表按 `policy.denied_bindings` 裁剪（彻底屏蔽 `set!`、`call/cc`、`call-with-current-continuation`、`dynamic-wind`、`eval`、`environment`、`vector-set!`、`set-car!` 等）；
   - `policy.allow_user_libraries == false` 时拒绝顶层 `(library ...)` 定义。
3. **防线 2.5 — 修复 `crates/scheme/src/compiler/expansion.rs:597-615`（堵死宏期逃逸）**：
   - `with_expansion_vm` 构造宏展开子 VM 时：
     - 若 `!policy.allow_procedural_macros`，直接拒绝 `syntax-case` 过程式宏；
     - 在 L1/L2 下，宏展开子 VM **强制 `filesystem = None`**、**强制剥离 `native_functions`**（或仅保留显式标记 `macro_safe: true` 的纯转换函数）、**强制 `host_io = None`**，防止宏期代码利用宿主 I/O 或文件能力偷渡数据。
4. **防线 3 — `crates/scheme/src/compiler/verifier.rs`（后展开不可绕过白名单）**：
   - 复用已有分片校验函数 `verify_sliced(functions, cancellation, budget, steps, policy)`（[`verifier.rs:144`](../crates/scheme/src/compiler/verifier.rs#L144)），在校验结构安全的同时逐条检查 `Op` 变体是否命中 `policy.allowed_opcodes`：
     - `Op::Set(_)` / `Op::SetLocal(..)` → L1-EXPR / L1-COMPUTE 直接拒绝（`security:opcode-denied`），即使通过 `(import (rename (rnrs base) (set! s!)))` 或 `syntax-rules` 展开生成也必被拦截；
     - `Op::Closure(_)` / `Op::CaseLambda(_)` → L1-EXPR 直接拒绝；
     - `Op::NativeHost(_)` → L1 直接拒绝；L2 校验目标函数是否在策略授权的 `NativeLibrary` 集合中；
     - `Op::Builtin(name)` / `Op::Standard(name)` → 拒绝任何落入 `policy.denied_bindings` 的原语名（包含 `call-with-current-continuation`、`dynamic-wind`、`eval`）。
5. **防线 4 — `crates/scheme/src/vm.rs` & `security/datum_verifier.rs`**：
   - 在 `Vm` 的 `CALL` 分派路径真实执行 `self.control.frames.len() >= policy.max_call_depth` 检查（修复 JVM 侧字段未落地执行的缺口）；
   - 当 `!policy.allow_dynamic_eval` 时，在运行时原语入口做二次守卫；
   - 当 `policy.require_pure_data_result` 时，求值结束前运行 `DatumVerifier::verify_pure_data(value, max_depth, max_nodes, max_bytes)`，拒绝任何 `Closure`/`CaseClosure`/`Continuation`/`Port`/`HostReference`/`Syntax` 以及循环 `Pair`/`Vector`（`security:non-data-result`）；
   - `std` 侧结合 `max_wall_time_ms` 与共享取消定时器，到期触发 `CancellationSignal::request()`。

---

## 4. Parrot S-Expr 1.0（`+datum`）双协议与 `sexpr.rs` 分层保留架构

### 4.1 明确架构裁定：为什么保留 `sexpr.rs` 而不是移除它改用 `parrot-scheme-rust`

经过对 `parrot/crates/parrot-remote/Cargo.toml` 与依赖树的核查，**明确保留零依赖 L0 解析器 `sexpr.rs`**（建议后续抽成零依赖微 crate `parrot-sexpr`，同时供 `parrot-remote`、`parrot-config` 与 `parrot-scheme` 复用），**绝不让 `parrot-remote` 直接依赖 `parrot-scheme-rust`**：

| 考量维度 | 保留零依赖 `sexpr.rs` / `parrot-sexpr`（推荐） | 移除 `sexpr.rs` 让 `parrot-remote` 依赖 `parrot-scheme-rust`（否决） |
| --- | --- | --- |
| **纯 Rust 零 VM 依赖红线** | 100% 遵守：不用 Scheme 的纯 Rust 节点 0 VM 依赖 | **破坏红线**：所有远程/集群节点被迫编进 R6RS 编译器 + VM + **930 KiB `unicode-15.1.bin`** + `num-bigint` |
| **L0 最小攻击面（安全）** | 536 行纯数据词法/渲染器，物理上不含 `eval`/宏/VM | 网络反序列化入口直接链接完整 VM，攻击面与审计成本暴增 |
| **跨仓解耦与许可证** | `parrot` 主仓保持独立构建，与 Python `sexpr.py` / Erlang `parrot_sexpr.erl` 完全对称 | `parrot-remote` 强绑定平级仓 `parrot-scheme-rust` 与 `num-bigint` patch |
| **与 `parrot-scheme-rust` 协作** | 开启 `scheme` 特性时通过零分配/薄转换层 `SExpr <-> Datum` 无缝衔接，共享 `golden-vectors.sexp` 回归 | 不必要地把 L0 线缆格式与 L1–L3 求值引擎耦合 |

### 4.2 打通 `parrot-remote` Wire 1.0 `+datum` 与 `parrot-scheme` 统一数据模型

```mermaid
flowchart LR
    WIRE["Wire 1.0 帧: type_key = bin:ns.Op#v1+datum"]
    CR["parrot-remote CodecRegistry (支持 +datum 后缀协商与 RawDatumEnvelope)"]
    SX["parrot-sexpr / sexpr.rs (L0 DATA_ONLY, <= 1 MiB - 28 B, depth <= 64)"]
    BRIDGE["parrot-scheme 薄转换层 (SExpr <-> parrot_scheme_rust::Datum)"]
    VM["parrot-scheme-rust Vm (L1/L2/L3)"]

    WIRE <--> CR <--> SX
    SX <-- "仅当启用 scheme feature" --> BRIDGE <--> VM
```

1. **Parrot S-Expr 1.0 规范对齐**：
   - 允许类型：UTF-8 字符串、Symbol（含 `null`）、Boolean（`#t`/`#f`）、精确整数（`i64` 及大整数扩展）、有限 IEEE-754 `f64`、精确有理数 `p/q`、Proper List / Alist `((k . v) ...)`、Vector `#(...)`、Bytevector `#vu8(...)`、注释（`;`、`#|...|#`）。
   - 禁止结构：循环标签 `#n=`/`#n#`、非有限浮点（默认策略下禁止 `NaN`/`±Inf` 或显式约定）、过程/句柄/端口、尾随垃圾 token。
   - 体积与深度：线缆默认 `MAX_PAYLOAD_BYTES = 1 MiB - 28 B`、`MAX_DEPTH = 64`；进程内桥接可按 `Contract` 收紧。
2. **`parrot-remote` 接线改造**：
   - 在 `parrot-remote/src/codec_registry.rs` 增加通用 `+datum` 路由支持：当 `is_datum_type_key(type_key)` 且未命中特定 `inventory` 编解码器时，按配置路由至通用 `DatumEnvelope { base_type_key, body: SExpr }` 或调用注册的 `DatumCodec`；
   - 在 `parrot-remote/src/handshake.rs` 增加可选能力位 `CAP_DATUM`，支持跨节点优雅降级或显式协商；
   - 在 `parrot-api-derive`（可选 feature）支持 `#[remote(key = "bin:...", datum = true)]`，使 Rust `RemoteMessage` 可自动同时服务 bincode/JSON 与 `+datum`。
3. **`parrot/interop/scheme/src/value.rs` 升级**：
   - 保留原有严格 `PortableV1`（`bool`/`i64`/`String`/`Bytevector`/proper list）作为默认兼容模式；
   - 新增 `PortableSExpr1` 协议档位，放开有限 `f64`、精确有理数、`Symbol`、`Vector` 与 alist/dotted pair，彻底打通 Rust ↔ Scheme ↔ JVM/Merak/Python/Erlang 的无损 `+datum` 交换。

---

## 5. 配置 DSL（L0 `.sexp` / L1 `.ss`）与 `/user/parrot-eval` 远程受限求值设计

### 5.1 统一配置加载器（TOML / JSON / L0 `.sexp` / L1 `.ss` 同构编译）

| 配置格式 | 解析路径 | 依赖要求 | 安全等级 | 典型用途 |
| --- | --- | --- | --- | --- |
| `.toml` / `.json` | 现有 `toml` / `serde_json` | 默认零 Scheme 依赖 | L0 | 既有 `parrot.toml`、`AppManifest` |
| `.sexp`（L0 静态配置） | 零依赖 `sexpr.rs` → 规范中间 IR（`ConfigDocument`） | 默认零 Scheme 依赖 | **L0 `DATA_ONLY`** | 带注释、跨语言统一的静态拓扑/组件/规则配置 |
| `.ss`（L1 可计算配置） | `parrot-scheme` 在 `L1-COMPUTE` 沙箱内求值 → `DatumVerifier` → `SExpr` → 规范中间 IR | 可选 `scheme` feature | **L1 `RESTRICTED_PURE`** | 含参数化模板、环境分支、宏生成的动态配置，产出与 JSON/TOML/L0 同构的 `content_sha256` |

### 5.2 远程受限求值组件 `/user/parrot-eval`（对标 Merak `/user/merak-eval`）

位于 `parrot-app`（`scheme` feature）或 `parrot-scheme` 预置组件中，同时监听 `bin:parrot.eval.Run#v1`（JSON）与 `bin:parrot.eval.Run#v1+datum`（S-Expr）：

- **安全硬门槛（全部 Fail-Closed）**：
  1. **Profile 天花板钳制**：请求参数可声明 `profile`（`L1-EXPR` / `L1-COMPUTE`）、`timeoutMs`、`instructionBudget`，但一律与服务端 `ceiling_policy` 求交，越权立即返回 `403 profile-denied`；
  2. **可选 SHA-256 白名单**：生产环境配置 `allowed_program_hashes` 后，仅放行摘要匹配的已审程序，其余返回 `403 hash-denied`；
  3. **结构化入参调用**：程序导出入口过程后由 VM 直接 `call_value` 传入请求参数 `Datum`，**严禁字符串拼接源码**；
  4. **独立有界执行池与共享 `VmTemplate`**：使用 `L1` 专属 `VmTemplate` + `CompiledCache`，有界并发信号量 + `Host::drain` 优雅排空，与业务 Actor 池物理隔离；
  5. **标准错误码映射**（与 JVM `/user/merak-eval` 对齐）：
     - `403`：`profile-denied` / `library-denied` / `opcode-denied` / `binding-denied` / `hash-denied`
     - `429`：`budget-exceeded` / `overloaded`
     - `408`：`timeout`
     - `400`：`syntax-error` / `cyclic-datum-denied` / `non-data-result`

---

## 6. 红队对抗与防绕过验收矩阵（门禁必测）

所有用例必须在 `parrot-scheme-rust`（`std` 与 `no_std`）及 `parrot/interop/scheme` CI 中作为阻断门禁运行：

| 编号 | 攻击向量 / 场景 | 预期拦截防线 | 预期结果 |
| --- | --- | --- | --- |
| **RT-01** | L1 导入 `(rnrs files)` / `(rnrs io simple)` / `(rnrs eval)` / `(rnrs programs)` / `(rnrs)` | 防线 2（`LibrarySet`） | 编译期拒绝 `library-denied` |
| **RT-02** | `(import (rename (rnrs base) (set! s!)))` 或 `syntax-rules` 宏生成 `set!` / `call/cc` | 防线 3（`verify_sliced`） | 编译后执行前拒绝 `opcode-denied` / `binding-denied` |
| **RT-03** | L1-EXPR 试图构造 `(lambda (x) x)` 或 `let` 递归循环 | 防线 3（`verify_sliced`） | 拒绝 `opcode-denied`（`Closure` 禁用） |
| **RT-04** | L1/L2 过程式宏在展开期尝试读文件、调用宿主原生函数或写 `host_io` | 防线 2.5（`expansion.rs`） | 宏展开 VM 无 FS/无原生函数/无 I/O，立即失败 |
| **RT-05** | 死循环 `(let loop () (loop))`、深递归超过 `max_call_depth`、内存炸弹 `(cons x x)` | 防线 4（预算+栈深+看门狗） | 精确熔断，VM 清理后泄漏为 0 B，不污染同模板后续 VM |
| **RT-06** | 循环 Datum `#0=(1 . #0#)`、>64 层嵌套源码、超 1 MiB 载荷 | 防线 1（`reader.rs` & `sexpr.rs`） | 解析阶段零求值拒绝 |
| **RT-07** | L1 脚本返回闭包 `(lambda (x) x)`、端口或循环 pair | 防线 4（`DatumVerifier`） | 拒绝 `non-data-result` |
| **RT-08** | 同一段源码先后在 L1 与 L3 策略下编译并执行 | `CompiledCache` 指纹键 | 缓存键严格隔离，绝不跨策略命中 |
| **RT-09** | Actor A 在 Shared 模式下执行 `(set! + *)` / `(define car 1)` / 定义非生成式记录 UID | `VmTemplate` COW + 只读 `&SharedImage` | Actor B 与 `bootstrap` 内部闭包行为 100% 不受影响 |
| **RT-10** | 跨语言 `+datum` 黄金向量（`golden-vectors.sexp`）在 `sexpr.rs` ↔ `parrot-scheme-rust::Datum` ↔ JVM 往返 | 黄金向量回归 | 逐字段语义一致、规范化渲染可幂等重解析 |
