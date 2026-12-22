# `parrot-scheme-rust` 高性能共享 VM 与 Parrot（Rust 侧）双向互操作技术架构与详细设计

- **所属仓库**：`parrot-scheme-rust`（开发分支 `feat/shared-vm-and-parrot-interop`，基线 `b71848a2`）× `parrot`（对接分支 `scheme-rust-check`，基线 `20129dfe`）
- **目标版本**：`parrot-scheme-rust 0.4.0+`（`no_std + alloc` / `std`，`#![forbid(unsafe_code)]`，MSRV 1.85）× `parrot-scheme 0.2.0+`
- **规格对标**：对齐 `parrot-scheme-jvm` 的 `AKKA-BIDIRECTIONAL-INTEGRATION-DESIGN.md`、`PERFORMANCE-REPORT-T04-SCHEME-ACTOR-SCALE.md`、`ENGINE-SECURITY-AND-DATA-PROTOCOL.md` 及 `merak` 的 `PARROT-POLYGLOT-INTEGRATION-DESIGN.md`
- **关联文档**：
  - 安全沙箱（L0–L3 / 字节码白名单）、Parrot S-Expr 1.0（`+datum`）协议、配置 DSL 与远程受限求值详设见 [`ENGINE-SECURITY-AND-DATUM-PROTOCOL.md`](ENGINE-SECURITY-AND-DATUM-PROTOCOL.md)
  - 分阶段施工计划、里程碑门禁与量化验收见 [`PARROT-RUST-INTEROP-EXECUTION-PLAN.md`](PARROT-RUST-INTEROP-EXECUTION-PLAN.md)
- **范围声明**：本文专注 `parrot-scheme-rust` VM 内核共享优化、安全与数据协议及 Rust 侧 Parrot 双向互操作与生态扩展，**不涉及** Parrot 通用 Rust Actor API 治理。

---

## 1. 背景、现状技术分析与核心目标

### 1.1 现状深度诊断（源码与实测基线对照）

对 `parrot-scheme-jvm`（T04 Phase 3）、`parrot-scheme-rust`（`crates/scheme` + `adapters/parrot`）与 `parrot/interop/scheme` 的全链路源码与实测数据进行横向对标，现状呈现极强的**能力互补**与**工程断层**：

| 维度 | `parrot-scheme-jvm`（T04 Phase 3 实测） | `parrot-scheme-rust`（内核 + `adapters/parrot`） | `parrot/interop/scheme`（现行 Rust 双向桥） | 关键技术根因 |
| --- | --- | --- | --- | --- |
| **单实例空闲内存** | **7.18 KB/actor**（100 万规模；VM 本身仅 ~0.9 KB，虚拟线程栈 ~4.5 KB，Akka ~1.8 KB） | 完整 R6RS：**1.82 MiB** init / **1.58 MiB** post-GC；`adapters/parrot` 边际 RSS **~2.07 MiB/actor**<br/>Base 裁剪：**297 KiB** init / **159 KiB** post-GC | 每次调用瞬时峰值 **4.19 MiB**（4,393,566 B），返回即销毁 | Rust 跨 VM 零共享：每次 `Vm::new()` 从头重建堆、AVL 环境表并重跑 ~30 KiB bootstrap 源码（`stdlib.ss` + `port_reader.ss` + `files.ss`） |
| **创建 / 冷启开销** | 温创建 **51–61 µs/actor**（16,257–19,608 actors/s；100 万创建 61.51 s） | 完整 R6RS `Vm::new`：**~11.76 ms/VM**（498,823 次分配）<br/>Base 裁剪：65,885 次分配（-86.8%） | 每次 `ctx.invoke` / `ctx.run` 重复付一次完整 `Vm::new` + 模块重解析 | 缺只读跨 VM `VmTemplate` 与 `CompiledProgram` 字节码缓存 |
| **运行吞吐与延迟** | 100 万规模 / 10 万活跃 ASK：**227,376 msg/s**，**p50 0.10 ms / p99 0.84 ms** | 16 个预热常驻 `SchemeActor`：**14,979–48,370 req/s**，**P95 108–540 µs** | 4 路并发 release：单层 **446 ops/s（P99 10.57 ms）**；嵌套 **221 ops/s（P99 21.15 ms）** | Rust 常驻执行本身很快，瓶颈几乎完全来自一次性冷启 VM + 热路径字符串环境查找 |
| **内核热路径寻址** | `LOCAL` / `INIT_LOCAL` / `STORE_LOCAL` 槽位索引 | `Op::Load(String)` / `Op::Set(String)` 沿堆 `Object::Env` 链做 AVL 树字符串查找 | 继承内核 | 缺编译期词法 `(depth, slot)` 寻址降级 |
| **安全与内存底线** | 依赖 JVM 堆与 GC；支持 L0–L3 与后展开字节码白名单 | **`#![forbid(unsafe_code)]`**、`no_std + alloc`、Cortex-M7 1 MiB 堆、64 KiB 线程栈、全域 fallible OOM 恢复、64 项分片 GC；**但缺 L0–L3 与字节码策略白名单** | 能力交集、代次撤权、环检测、`OutcomeUnknown`、排空归零极严谨；**仅限可信代码** | 双方各占一半优势，急需融合 |
| **适配器与宿主形态** | 三层统一；零 Java 启动壳；常驻有状态 Actor；23 个 `(parrot actor)` 原语；`SchemeComponentSpi` 动态部署 | `adapters/parrot` 锁在 **3,102 提交前的旧 Parrot `cd964df8`**，有常驻 `SchemeActor` 与 `Failure` 安全快照，无出站桥 | 紧跟最新 `parrot-api`，有严格出站桥，无常驻 Actor，仅 3+1 原语，无独立启动壳，未接入 `parrot-app` | 双适配器分裂；未复用 `parrot-scheme-rust` 已有 `HostType<T>` 与 `host-metadata` |
| **生态扩展与文档** | Mode A（Wire 服务）+ Mode B（`(merak)` / `(merak fsm)`）；9 篇 `actor-guide` + 11 张图 + 全套示例 | 50 篇内部审计报告；仅基础 R6RS 示例 + `mcu-qemu` | `AdmittedModule` 写死导入白名单无法多库组合；全手工编解码；缺实战教程 | 面向规模化 Rust 组件生态存在高摩擦 |

### 1.2 核心设计原则（不可突破的红线）

1. **双模式零破坏共存（嵌入式兼容红线）**：
   - `parrot-scheme-rust` 保留现有独立冷启模式（`Vm::new` / `Vm::with_libraries`，每 VM 独立堆与独立求值），不破坏 `no_std + alloc`、Cortex-M7 1 MiB 堆、64 KiB 线程栈、全域 fallible OOM 恢复、64 项增量分片 GC 与 `#![forbid(unsafe_code)]`。
   - 新增**显式开关的高性能共享模式**（`VmTemplate` + `Vm::from_template` + `CompiledProgram` 共享字节码缓存），在 Parrot 服务端运行时**默认开启**，在嵌入式/单实例严格隔离环境继续沿用原有独立模式。
2. **依赖单向收敛与许可证清晰**：
   - `parrot-scheme-rust`（`MIT OR Apache-2.0`）对 `parrot` 保持**零依赖**；
   - `parrot-actor` / `parrot-api` / `parrot-remote` 默认特性对 `parrot-scheme-rust` 保持**零依赖**（纯 Rust 用户绝不拉入 Scheme VM）；
   - 统一适配器收口于 `parrot/interop/scheme`（`AGPL-3.0-only`），合并 `adapters/parrot` 精华并同步退役旧适配器。
3. **编译期不可变隔离（Share-Nothing）**：
   - 跨 VM 共享数据只包含纯只读不可变结构（通过 `&SharedImage` / `triomphe::Arc` 由 Rust 类型系统静态禁止写穿），任何租户/Actor 的 `define`、`set!`、记录 UID、端口、句柄与异常绝不跨实例泄漏。
4. **融合 JVM 生态开放性与 Rust 故障确定性**：
   - 完整对标 JVM 侧的常驻 Actor、零 Rust 启动器、23 原语、Mode A/Mode B 多库组合、`+datum` 双协议与 L0–L3 安全防线；
   - 同时保留 Rust 侧独有的能力交集、代次撤权、环检测、`OutcomeUnknown` 写幂等语义、父子取消树与排空归零保证。

### 1.3 量化演进目标

| 指标 | Rust 现状基线 | 目标值（Shared 模式） | 说明 |
| --- | --- | --- | --- |
| 单空闲常驻 Scheme Actor 内存 | ~2.07 MiB RSS（`adapters/parrot`） | **≤ 4 KiB**（VM 私有堆 ≤ 1.5 KiB，冲击反超 JVM 7.18 KB） | Rust 无虚拟线程 4.5 KB 停放栈开销 |
| 温创建单个 Scheme Actor 耗时 | ~11.76 ms（Full R6RS `Vm::new`） | **≤ 50 µs**（≥ 20,000 actors/s） | 零 bootstrap 求值 + 命中 `CompiledProgram` 缓存 |
| 单机 10 万 / 100 万存活 Actor（10% 活跃 ASK） | 不可达（10 万需 >200 GB 内存） | **100 万存活 / 10 万活跃，空闲 RSS ≤ 4 GiB，吞吐 ≥ 250,000 msg/s，p99 ≤ 1.0 ms** | 对标并力争超越 JVM T04 Phase 3 |
| 一次性短脚本调用（`parrot-scheme` Ephemeral + Template） | P99 10.57 ms / 446 ops/s | **P99 ≤ 0.8 ms / ≥ 15,000 ops/s**（4 路并发） | 复用 `VmTemplate` + `CompiledProgram` + 共享 `NativeLibrary` |
| 嵌入式 `no_std` Base 模式峰值与栈 | 322 KiB 堆 / 64 KiB 栈 / 0 B 销毁增量 | **零回归**（保持原模式与原预算全通过） | 双模式开关严格隔离 |

---

## 2. 总体架构与双仓分层

### 2.1 全景架构图

```mermaid
flowchart LR
    subgraph PARROT_NET["Parrot 联邦与网络层"]
        W["Parrot Wire 1.0 (TCP / QUIC / mTLS)"]
        SX["parrot-remote::sexpr (L0 零依赖 +datum)"]
        AD["admin-v2 控制面 / AppManifest"]
    end

    subgraph PARROT_HOST["parrot-app 与统一 Scheme 适配层 (parrot/interop/scheme)"]
        APP["parrot-app (optional feature = scheme)"]
        LAUNCH["parrot-scheme-host CLI / SchemeActorLauncher"]
        RT["Unified SchemeRuntime (Ephemeral / Pool / Resident SchemeActor)"]
        CAP["Rust CapabilityRegistry (HostType 句柄 + Grant 能力交集)"]
        CODEC["DatumCodec / Schema / ToDatum / FromDatum"]
        EVAL["/user/parrot-eval (L0/L1 受限求值组件)"]
    end

    subgraph PARROT_NATIVE["Parrot 原生运行时"]
        ACT["ThreadActorSystem / ActixActorSystem"]
        EXT["Dylib / Wasm / Rust 原生服务与未来 Merak-Rust / FSM-Rust"]
    end

    subgraph SCHEME_CORE["parrot-scheme-rust 内核 (零 Parrot 依赖, no_std + alloc)"]
        TPL["VmTemplate / SharedImage (只读原语 + 冻结 Bootstrap + 字节码共享)"]
        CACHE["CompiledProgram 缓存 (LRU + 安全策略指纹)"]
        SEC["EngineSecurityPolicy (L0-L3 + 后展开 Verifier + 宏期隔离)"]
        VM["Vm (Isolated 模式 / Shared 模式, run_slice + PendingToken + 分片 GC)"]
        META["parrot-scheme-host-metadata (JSON 目录导出)"]
    end

    W <--> SX
    AD --> APP
    APP --> RT
    LAUNCH --> RT
    RT <--> CAP
    RT <--> CODEC
    CODEC <--> SX
    EVAL --> RT
    CAP <--> ACT
    CAP <--> EXT
    RT --> TPL
    RT --> CACHE
    RT --> SEC
    TPL --> VM
    CACHE --> VM
    SEC --> VM
    VM --> META
```

### 2.2 仓库与 Crate 单向依赖分层

```mermaid
flowchart TB
    subgraph R_SCHEME["仓库 A: parrot-scheme-rust (MIT OR Apache-2.0)"]
        C_SCHEME["crates/scheme (核心 VM, VmTemplate, EngineSecurityPolicy, CompiledProgram, no_std)"]
        C_META["crates/host-metadata (只读 JSON 契约导出, no_std)"]
        C_CLI["crates/cli (独立 R6RS CLI / REPL / LSP)"]
    end

    subgraph R_PARROT["仓库 B: parrot (AGPL-3.0-only)"]
        P_API["crates/parrot-api & parrot-api-derive"]
        P_ACTOR["crates/parrot (parrot-actor: Thread / Actix)"]
        P_REMOTE["crates/parrot-remote (Wire 1.0 + 零依赖 sexpr.rs L0)"]
        P_SCHEME["interop/scheme (统一 parrot-scheme: Resident/Ephemeral + CapabilityRegistry + Codec + Launcher)"]
        P_APP["crates/parrot-app (optional feature = scheme: AppManifest + admin-v2)"]
    end

    C_META --> C_SCHEME
    C_CLI --> C_SCHEME
    P_ACTOR --> P_API
    P_REMOTE --> P_API
    P_SCHEME --> P_API
    P_SCHEME --> P_REMOTE
    P_SCHEME --> C_SCHEME
    P_SCHEME --> C_META
    P_APP -. optional scheme .-> P_SCHEME
    P_APP --> P_ACTOR
    P_APP --> P_REMOTE
```

**关键分层约束**：
1. `parrot-scheme-rust/adapters/parrot` 不再作为独立 Parrot 适配器演进，其 `SchemeActor` 分片驱动与 `Failure` 快照机制完整并入 `parrot/interop/scheme`，旧目录在迁移验收后归档退役（或在 `parrot-scheme-rust` 内仅保留无 Parrot 依赖的轻量协议自测）。
2. `parrot-scheme-rust` 内部所有共享优化与安全分级均在 `no_std + alloc` 下可编译通过（除 `std` 专有的异步 `PendingToken` / 墙钟看门狗外）。
3. `parrot-app` 通过可选 feature `scheme` 接入 `parrot-scheme`，不开启 `scheme` 时默认依赖树中 **0 个 Scheme crate**。

### 2.3 双运行模式开关设计（Isolated vs Shared）

为同时满足嵌入式极简驻留与 Parrot 高并发/高密度服务需求，在 `parrot-scheme-rust` 中提供显式构造模式，并在 `parrot-scheme` 中默认选用高性能共享模式：

| 模式 | 构造入口 | 默认使用环境 | 行为与资源特征 |
| --- | --- | --- | --- |
| **Isolated（独立冷启模式）** | `Vm::new(limits)` / `Vm::with_libraries(limits, set)` / `VmMode::Isolated` | 嵌入式 MCU（Cortex-M7）、单次独立 CLI、极端隔离审计 | 100% 保持现有行为：不创建进程级常驻 `VmTemplate`，单 VM 独占堆与代码，销毁后全局分配增量为 0 B |
| **Shared（共享高性能模式）** | `VmTemplate::try_new(cfg)` → `Vm::from_template(&tpl, limits)` / `VmMode::Shared(Arc<VmTemplate>)` | **Parrot 服务端默认模式**（`HostConfig::default()` 自动开启） | 跨 VM 零拷贝共享静态原语表、冻结 Bootstrap 闭包/代码、共享 `NativeLibrary` 与 LRU `CompiledProgram` 缓存；每 VM 仅分配私有 COW 覆写层 |

```rust
// parrot-scheme-rust/crates/scheme/src/lib.rs（新增公开配置，完全向后兼容）
#[derive(Clone)]
pub enum VmMode {
    /// 保留原有行为：每个 VM 独立构建堆与 bootstrap（嵌入式/MCU 默认）
    Isolated(LibrarySet),
    /// 高性能共享模式：基于不可变共享模板零 bootstrap 求值启动（Parrot 默认）
    Shared(triomphe::Arc<VmTemplate>),
}
```

---

## 3. VM 跨实例零拷贝共享与高性能内核详细设计

本节逐项对齐并改进 `parrot-scheme-jvm` T04 Phase 1–3，并全部映射至 `parrot-scheme-rust/crates/scheme/src/` 的真实模块与数据结构。

### 3.1 静态原语表与冻结 Bootstrap 镜像（`VmTemplate` / `SharedImage`）

#### 当前瓶颈分析
当前 [`vm.rs:1380-1419`](../crates/scheme/src/vm.rs#L1380-L1419) 在每次 `Vm::assemble` 中：
1. 遍历 20+ 个原语名称列表，将 500+ 个 `(&str, Value::Primitive)` 逐个插入堆上的 AVL 树 `EnvBindings`；
2. 在 [`vm.rs:1527-1624`](../crates/scheme/src/vm.rs#L1527-L1624) 中重新初始化 `conditions`、`codecs`，并重新词法解析、宏展开、编译、校验、求值 `stdlib.ss`（19.4 KiB）+ `port_reader.ss`（8.8 KiB）+ `files.ss`（2.6 KiB）。

#### 目标设计：双区寻址 + 不可变 `SharedImage`

1. **只读共享区标记（零 `unsafe`、零位宽膨胀）**：
   - 在 [`heap.rs:80-90`](../crates/scheme/src/heap.rs#L80-L90) 中扩展 `Value` 或利用最高位区分对象区：
     - `Value::Object(usize)`：保持不变，表示当前 VM 私有 `Heap` 槽位（参与本 VM GC）；
     - `Value::SharedObject(usize)`（或 `SHARED_BIT = 1usize << (usize::BITS - 1)` 编码在 `Object(usize)` 内，不增加 `enum Value` 尺寸，保持 ARM32 下 `Value` = **12 B**！）：指向 `Vm.shared: Option<triomphe::Arc<SharedImage>>` 中的只读对象表 `SharedImage.objects: Box<[SharedObject]>`。
   - 同理，`Function` 索引使用 `SHARED_FN_BIT` 区分：低位索引命中 `SharedImage.functions: Box<[Function]>`，普通索引命中每 VM 私有 `Vm.functions: Vec<Function>`。
   - **关键收益**：
     - `SharedImage` 中的所有对象（冻结的 bootstrap `Closure` / `CaseClosure`、标准 `&condition` `RecordType`、标准 `Codec`/`Transcoder`、不可变常量向量/字面量、标准只读 `EnvBindings`）**天生不可变且 `Send + Sync`**；
     - **GC 零扫描只读共享区**：[`heap/collection.rs`](../crates/scheme/src/heap/collection.rs) 遇到 `SHARED_BIT` 直接跳过（因共享对象绝不可能指向私有堆对象），每 Actor 的增量 GC 只扫描其自身少量私有对象！

2. **静态原语只读查表**：
   - 将 `primitives::NAMES` 及各标准模块原语汇总为编译期有序静态数组 `STATIC_PRIMITIVES: &[(&'static str, &'static str)]`（`(external_name, canonical_name)`），`binary_search_by_key` 查找时间 O(log N) 且 **0 堆分配**。
   - 在 `Shared` 模式下，标准根环境不再往 AVL 树插入 500+ 条原语记录，原语查表直接回落至 `STATIC_PRIMITIVES`。

3. **`VmTemplate` 一次构建、无限复用**：

```rust
// crates/scheme/src/template.rs（新增模块，no_std + alloc 兼容）
pub struct VmTemplateConfig {
    pub libraries: LibrarySet,
    pub policy: EngineSecurityPolicy,
    pub native_libraries: Vec<NativeLibrary>,
    pub native_eol: Eol,
}

pub struct VmTemplate {
    pub(crate) image: triomphe::Arc<SharedImage>,
    pub(crate) fingerprint: TemplateFingerprint, // SHA-256(libraries, policy, native_exports, eol)
}

pub(crate) struct SharedImage {
    pub(crate) libraries: LibrarySet,
    pub(crate) policy: EngineSecurityPolicy,
    /// 冻结的只读对象表（仅含不可变 Closure/CaseClosure/RecordType/Codec/Env/常量）
    pub(crate) objects: Box<[Object]>,
    /// 冻结的只读函数表（内含 triomphe::Arc<Vec<Op>>）
    pub(crate) functions: Box<[Function]>,
    /// 冻结的标准库绑定索引（排序切片/只读哈希表，供 COW 回落查询）
    pub(crate) standard_env: SharedEnvTable,
    /// 冻结的编译器 Realm 快照（MacroSlots / StandardLibraries / Record 声明均 Arc 共享）
    pub(crate) realm: compiler::Realm,
    /// 预校验并冻结的原生库绑定表（对应 JVM NativeLibrary.cachedBindings/cachedCells）
    pub(crate) native_libraries: Box<[NativeLibrary]>,
    pub(crate) native_bindings: SharedNativeBindings,
    /// 预构建条件类型 UID 索引（对应 JVM Conditions.TYPES_BY_UID）
    pub(crate) condition_types: Box<[(triomphe::Arc<str>, Value)]>,
    /// 共享只读常量（EOF / 3 种 Codec / native_transcoder）
    pub(crate) eof: Value,
    pub(crate) codecs: [Value; 3],
    pub(crate) native_transcoder: Value,
}
```

**模板冻结流程（`VmTemplate::try_new`）**：
1. 在临时构建 `Vm` 上按 `libraries` 执行一次完整的 bootstrap + `conditions::initialize` + `codecs::initialize` + `native_libraries` 绑定校验；
2. 执行一次完整 GC（压缩掉所有 bootstrap 临时垃圾）；
3. **冻结校验（Freeze Audit）**：遍历存活对象图，断言所有冻结对象均无可变共享状态（例如 `Port`、`Hashtable`、`Promise`、`Mutable Pair/String/Vector/Bytevector` 禁止进入 `SharedImage`，若存在则剥离至每 VM 懒初始化表），将对象与函数槽重排并打上 `SHARED_BIT` / `SHARED_FN_BIT` 封装进 `triomphe::Arc<SharedImage>`；
4. 后续每次 `Vm::from_template(&template, limits)`：
   - **0 条 bootstrap 指令执行**；
   - 直接克隆 `triomphe::Arc<SharedImage>`（1 次原子加一）；
   - `Vm.realm` 直接浅克隆 `template.image.realm`（内部 `MacroSlots`、`libraries`、`records` 全部已是 `triomphe::Arc` CoW）；
   - `Vm.heap` 初始化为空（0 个初始对象槽）；
   - `Vm.functions` 初始化为空 `Vec::new()`；
   - `Vm.global` 初始化为空 COW 覆写环境，回落指向 `SharedImage.standard_env`。

### 3.2 两层 COW `EnvBindings` 与编译期隔离保证

对齐 JVM Phase 1 的 `Engine.Globals` COW 语义，并利用 Rust 类型系统提供更强的编译期保护：

```mermaid
flowchart LR
    LOOKUP["变量查找 lookup(name)"] --> LOCAL["1. 私有 local EnvBindings (初始为空)"]
    LOCAL -- 命中 --> RET["返回私有槽值"]
    LOCAL -- 未命中 --> NATIVE["2. SharedImage.native_bindings (只读原生库)"]
    NATIVE -- 命中 --> RET2["返回 Value::NativeHost"]
    NATIVE -- 未命中 --> STD["3. SharedImage.standard_env (只读冻结 Bootstrap + 静态原语)"]
    STD -- "strict=false 且非 % 内部名" --> RET3["返回只读值"]
    STD -- "strict=true 或 % 隐藏" --> ERR["Err(UnboundVariable)"]
```

- **读取规则**：
  - 严格 R6RS 程序（`strict == true`）按 `ImportScope` 显式解析，不穿透回落至未导入的标准绑定；
  - 非严格交互/脚本程序回落查 `SharedImage.standard_env`，但对 `%` 前缀内部辅助绑定（如 `%record-create`、`%hashtable-find`）执行 `hide_internal` 屏蔽，与 JVM `SharedGlobalsIsolationTest` V1–V9 语义完全一致。
- **写入规则（强制 COW）**：
  - `Op::Define(name)`：直接写入当前 VM 私有 `local`（绝不接触 `SharedImage`）；
  - `Op::Set(name)`：若 `local` 已有绑定则原地修改；若仅存在于 `SharedImage.standard_env`（且安全策略允许顶层变异），则在私有 `local` 中插入新条目覆盖；因为 `SharedImage` 仅暴露 `&SharedImage` 不可变引用，**写穿共享区在 Rust 编译期即为类型错误**。
- **无需 `ThreadLocal` 的每 VM 私有状态路由**：
  - `current-input-port` / `current-output-port` / `current-error-port`、`command-line`、非生成式 `Records` UID 注册表在 `SharedImage` 中以普通无状态原语存在；调用时 VM 传入 `&mut self`，直接存取本 VM 的私有字段，彻底消除跨 Fiber/线程串台与 `ThreadLocal` 清理遗漏风险。

### 3.3 跨 VM 共享只读 `CompiledProgram` 与多维键 LRU 缓存

对齐并改进 JVM Phase 3 的 `Engine.CompiledProgram` + `COMPILED_CACHE`：

```rust
// crates/scheme/src/compiled.rs（新增模块）
#[derive(Clone)]
pub struct CompiledProgram {
    pub(crate) template_fingerprint: TemplateFingerprint,
    pub(crate) source_sha256: [u8; 32],
    pub(crate) shareable: bool,
    /// 编译产出的只读函数切片（已通过 verify_sliced + EngineSecurityPolicy 校验）
    pub(crate) functions: triomphe::Arc<[Function]>,
    /// 入口函数索引及依赖库初始化顺序
    pub(crate) entry: usize,
    pub(crate) unit_entries: triomphe::Arc<[usize]>,
    /// 编译期统计的词法槽与指令数（供新 VM 启动前做预算预扣）
    pub(crate) instruction_count: usize,
}
```

- **可共享性判定（`is_shareable`）**：
  - 仅当编译过程未捕获可变宏展开 VM 状态且不包含依赖当前会话的动态 `eval` 快照时返回 `true`（与 JVM `CompiledProgram.isShareable()` 一致）；不满足时自动退化为每 VM 独立编译。
- **彻底规避 JVM 侧两处已知缺陷**：
  1. **完整缓存键**：`CacheKey = (source_sha256, template_fingerprint)`，其中 `template_fingerprint` 涵盖 `LibrarySet`、`EngineSecurityPolicy`（含 L0–L3 与全量白名单指纹）、`NativeLibrary` 导出签名集合与行尾模式；**不依赖对象指针相等**，杜绝 JVM `ResourceLimits.equals()` 缺失导致的静默失效，也杜绝 L1 与 L3 串用同一份缓存；
  2. **有界 LRU 淘汰**：在宿主侧（`parrot-scheme`）提供 `CompiledCache`（默认容量 512 份唯一源码，可配置，LRU 淘汰 + 命中/未命中指标），避免 JVM 超过 256 份后永久退化。
- **加载执行**：`vm.start_compiled(&program)` 直接挂接 `program.functions`（`Arc` 克隆，O(1)，不拷贝任何字节码指令），仅向 `Vm` 私有环境运行用户脚本的顶层初始化指令，耗时降至 **微秒级**。

### 3.4 单 VM 懒初始化与词法 `(depth, slot)` 静态寻址

1. **懒初始化裁剪（面向百万 Actor 空闲驻留）**：
   - 将 [`vm.rs:641-686`](../crates/scheme/src/vm.rs#L641-L686) 中非必选结构改为 `Option<Box<T>>` 懒初始化：
     - `debugger: Option<Box<Debugger>>`（仅附着调试器时分配）
     - `files: Option<Box<files::Session>>`（L1/L2 禁文件系统时为 `None`）
     - `roots: Option<values::Roots>`（仅宿主调用 `import_value`/`keep` 时分配）
     - `current_ports` / `standard_ports` / `command_line`（首次访问时分配）
     - `spare_operands`（空闲归零，仅执行期按需借用）
   - **单空闲 Actor 私有内存目标拆解**：
     - `Vm` 瘦身壳体 + `Arc<SharedImage>` + `Arc<CompiledProgram>` + 空 `Heap` / 空 `local` Env：**~0.8–1.2 KiB**；
     - Parrot `TypedActor` 邮箱 + 路由注册 + `CapabilityRegistry`：**~1.0–1.5 KiB**；
     - **合计单空闲常驻 Scheme Actor 内存：~2.0–3.0 KiB**（相比 JVM 7.18 KB 省去 4.5 KB 虚拟线程停放栈，100 万空闲 Actor 仅需 ~2.5–3.0 GiB 内存）。

2. **词法 `(depth, slot)` 静态寻址**：
   - 当前 [`compiler.rs:878-883`](../crates/scheme/src/compiler.rs#L878-L883) 所有变量读写均为 `Op::Load(String)` / `Op::Set(String)`，运行时每次都遍历堆 `Object::Env` 链做 AVL 树字符串查找。
   - 在编译期对词法静态可解析的局部变量（`lambda`、`let`、`let*`、`letrec`、`case-lambda`）编号为 `(depth: u16, slot: u16)`：
     - 新增 `Op::LoadLocal(u16, u16)`、`Op::InitLocal(u16)`、`Op::SetLocal(u16, u16)`；
     - 对应帧环境改用定长 `Vec<Value>` / 槽位数组 `Object::LexicalEnv { parent, slots }`，O(depth) 指针跳转 + O(1) 下标读写，彻底消除热路径字符串比较与 AVL 树遍历；
     - 顶层全局与 `eval` 动态绑定仍保留 `Op::Load(String)` / `Op::Set(String)`，保持 100% R6RS 语义兼容。
   - 同步为 `Value::Symbol` 引入针对 R6RS 标准符号的静态表（`SymbolName::Static(&'static str)`），消除高频标准符号的 `triomphe::Arc<str>` 堆分配。

### 3.5 OOM 恢复、账本记账与 `no_std` 嵌入式兼容证明

- **零 `unsafe`**：`SharedImage`、`CompiledProgram`、双区位掩码索引、静态原语二分表与词法槽数组全部使用安全 Rust 实现，继续通过 `#![forbid(unsafe_code)]`。
- **OOM Fallible 语义**：`VmTemplate::try_new`、`Vm::from_template`、`CompiledProgram::try_compile` 均返回 `Result<_, Error>`（底层 `try_reserve` + `triomphe::Arc::try_new`）；失败零残留。
- **账本独立性**：每个 VM 的 `ResourceLimits` / `Limits` 仅计量该 VM 自身私有堆分配与执行指令，不把只读 `SharedImage` 重复摊派到每个 Actor 上限，也不允许共享缓存绕过单 VM 的指令/工作配额。
- **嵌入式兼容性**：`no_std` 构建默认仍支持 `Vm::with_libraries(limits, LibrarySet::only(&[]))`，且 `VmTemplate` 不依赖任何 `std` 类型（纯 `core` + `alloc` + `triomphe`），端侧多脚本引擎亦可按需启用。

---

## 4. 统一双向互操作与双宿主模式详细设计（合并 `interop/scheme` + `adapters/parrot`）

### 4.1 统一适配器架构与双运行形态

将 `parrot/interop/scheme` 与 `parrot-scheme-rust/adapters/parrot` 合并为统一 crate **`parrot-scheme`**（位于 `parrot/interop/scheme`），在同一套安全/能力/追踪/排空底座上支持**两种互补的 VM 生命周期形态**：

| 形态 | 适用场景 | VM 生命周期与状态 | 吞吐/隔离特征 |
| --- | --- | --- | --- |
| **形态 A：Ephemeral / Pooled（无状态过程与脚本调用）** | Rust Actor/服务内嵌风控规则、策略计算、Merak 节点、FSM Guard/Action、`/user/parrot-eval` | 基于共享 `VmTemplate` + `CompiledProgram` 每次秒级创建干净私有 VM（或从只读干净池取出、返回即丢弃私有状态） | 极高隔离（调用间零状态残留）、高吞吐（≥ 15k ops/s） |
| **形态 B：Resident `SchemeActor`（常驻有状态 Actor）** | 用 Scheme 直接编写完整 Parrot Actor、状态机载体、聚合编排器、零 Rust 启动器 Actor 树 | 单个 Parrot Thread/Actix Actor 独占一个基于 `VmTemplate` 的常驻 `Vm` 会话，跨消息保留顶层 `(define ...)` 状态，支持 `actor-started!` / `handle-message` / `actor-stopped!` / `actor-reply` | 百万级内存密度（≤ 4 KiB/actor）、极高吞吐（≥ 250k msg/s） |

#### 常驻 `SchemeActor` 状态机与调度模型

```mermaid
stateDiagram-v2
    [*] --> Starting: spawn_scheme_actor(source/compiled, grants, policy)
    Starting --> Running: actor-started! 成功 (或未定义)
    Starting --> Failed: 编译/安全校验/actor-started! 失败 (不发布引用)
    Running --> Processing: 邮箱收到 Inbound 消息
    Processing --> WaitingHost: 异步原语返回 PendingToken (释放工作线程)
    WaitingHost --> Processing: PendingToken 收到回复/超时/取消
    Processing --> Running: handle-message 返回 (#t / #f / Reply)
    Running --> Draining: 收到 drain / stop
    Processing --> Draining: 等待当前轮次结束
    WaitingHost --> Draining: 取消或等待在途 token 终态
    Draining --> Stopped: actor-stopped! 执行完成 + CapabilityRegistry 撤销 + Vm 关闭
    Failed --> [*]
    Stopped --> [*]
```

**与 `adapters/parrot` 的关键融合点**：
1. **无阻塞异步驱动**：不同于旧 `adapters/parrot` 需要外部手动循环发 `Resume` 消息，新版 `SchemeActor` 内部在 Parrot Actor 的 `async` 处理器（或专用有界调度轮次）中通过 `vm.run_slice(slice_budget)` + `tokio::task::yield_now()` + `PendingToken` 完成通知自动推进，既不阻塞 Thread/Actix 工作线程，也支持 `Cancel`/`Drain`/`Stop` 信号打断；
2. **吸收 `Failure` 安全错误快照**：任何传出 `SchemeActor` 边界的错误均构造纯数据 `SchemeFailureSnapshot { kind, code, message, span, has_host_cause }`，彻底剥离 `Root` 与非 `Send` 宿主对象，杜绝跨 Actor 引用泄漏堆内存。

### 4.2 Rust 版 `CapabilityRegistry`（基于 `HostType<T>` 不透明句柄）

充分利用 `parrot-scheme-rust` 已经实现的 `HostType<T>` / `HostReference`（[`references.rs:6-129`](../crates/scheme/src/references.rs#L6-L129)），在 `parrot-scheme` 中建立对标 JVM `CapabilityRegistry` 的不透明句柄体系，并与 Rust 原有的代次/租户 `Generation` 模型融合：

```rust
// parrot/interop/scheme/src/capability.rs（新增模块）
pub struct CapabilityTypes {
    pub actor: HostType<ActorHandleEntry>,
    pub timer: HostType<TimerHandleEntry>,
    pub message: HostType<SchemeMessage>,
    pub reply: HostType<ReplyHandleEntry>,
    pub resource: HostType<OpaqueResourceEntry>, // 供未来 Rust 组件/流游标扩展
}

pub struct ActorHandleEntry {
    pub generation: Arc<authority::Generation>,
    pub owner_id: ActorOwnerId,
    pub path: String,
    pub local: bool,
    pub target: HandleTarget, // Typed / Dynamic / Remote(RemoteActorRef) / SchemeActor
    pub live: AtomicBool,
}
```

- **双重安全检验**：每次 Scheme 传入句柄，必须同时通过：
  1. `HostType<T>::unwrap` 的指针身份类型校验（防伪造句柄）；
  2. `Arc::ptr_eq(&entry.generation, &ctx.generation)` 代次校验 + `entry.owner_id == current_owner` 所有权校验 + `entry.live.load(Acquire)` 存活校验；
- 任一不满足即拒绝为 `Error::Capability`（或映射为 `err:scheme.actor#v1`），在 Actor `stop` / `drain` / 租户撤销时调用 `retire_all()` 瞬间失效全部句柄。
- **保留静态别名白名单兼容**：原有 `Host::issue(tenant, aliases, deadline)` 与字符串别名调用（`(actor-ask "alias" payload)`）100% 保留；句柄模式与别名模式按策略并存（L1 禁止句柄，L2 按 `ActorCapabilities` 精细授权）。

### 4.3 `(parrot actor)` 完整原语体系与 `(parrot component)` 扩展

对标 JVM 侧 23 个 `(parrot actor)` 原语，按最小权限原则分级开放（L2 宿主通过 `ActorCapabilityMask` 选择启用子集，默认仅开基础消息组）：

| 原语分组 | Scheme 过程名 | 执行模式 | 权限控制与底层映射 |
| --- | --- | --- | --- |
| **消息与因果追踪（6）** | `request`、`current-message`、`message`、`message-type-key`、`message-payload`、`message-trace-id` / `message-trace-span-id` | 同步 | 读取当前 `SchemeMessage` 与 `parrot_api::trace::TraceContext`（填补 `TECH_DESIGN_10` §3 缺口） |
| **身份与寻址（4）** | `actor-self`、`actor-path`、`actor-local?`、`actor-lookup` | 同步 | `actor-lookup` 受路径白名单前缀约束，返回不透明 `ACTOR` 句柄 |
| **动态生命周期（2）** | `actor-spawn`、`actor-stop` | 异步 `PendingToken` | 需显式授权 `allow_spawn`；子 Actor 继承缩减后的策略天花板、预算与 `CancellationToken` |
| **本地通信与回复（3）** | `actor-tell`、`actor-ask`、`actor-reply` | `ask` 异步 / `tell`,`reply` 同步或异步 | 同时兼容旧版字符串别名与新版不透明 `ACTOR` 句柄；`actor-reply` 单次终态，在 TELL 上安全返回 `#f` |
| **定时调度（2）** | `actor-schedule`、`actor-cancel` | 同步 | 基于 Tokio timer，绑定父取消令牌与 Actor 排空生命周期，返回 `TIMER` 句柄 |
| **服务发现（2）** | `actor-register`、`actor-find` | `find` 异步 | 对接 Parrot Receptionist，受 key 前缀权限约束 |
| **远端联邦（4）** | `parrot-lookup`、`parrot-tell`、`parrot-ask`、`parrot-deliver` | 异步 `PendingToken` | 走 `parrot-remote` Wire 1.0（支持 `parrot://node/user/...`、`TraceParent` 与 `+datum` / `TELL_ACK`） |
| **原生组件与扩展（1+）** | `(parrot component)` 的 `component-call` + 领域原生库（如 `(merak)` / `(merak fsm)`） | 异步 / 同步 | 保留 `Registry::function`/`blocking_function`/`service`/`service_with`/`ask`/`tell`/`dynamic_ask`/`dynamic_tell` |

**两项关键行为补强**：
1. **结构化错误回传给 Scheme `guard`**：修正现行 `parrot/interop/scheme/src/runtime.rs:153` 出站失败直接 `??` 杀掉 VM 的做法——当配置 `propagate_recoverable_errors = true` 时，可恢复的下游失败（`Denied`、`Busy`、`Timeout`、`ActorNotFound`、`Component`、`OutcomeUnknown`）通过 `pending.token.fail(structured_condition)` 注入 VM，允许 Scheme 脚本用 R6RS `guard` 捕获做优雅降级；不可恢复错误（`Revoked`、`Deadline` 整体到期、`Resource`、`Cancelled`、`Fatal`）仍不可被 `guard` 吞掉，立即中止 VM。
2. **多槽并发出站支持（可选 `actor-ask-all` / 并发通道）**：将 VM 内部单槽 `mpsc::channel(1)` 升级为可配置有界并发槽（受 `Contract::max_concurrent` 与共享原子配额约束），同时保留 `service_with` 扇出方式。

### 4.4 异步挂起、嵌套重入与故障确定性时序

```mermaid
sequenceDiagram
    participant Caller as Rust 调用方 / Wire 入站
    participant Actor as SchemeActor / Context
    participant VM as parrot-scheme-rust Vm (Shared Template)
    participant Down as 下游 Rust Actor / Service / Remote

    Caller->>Actor: ask / invoke (deadline, trace_ctx, budget)
    Actor->>VM: start_compiled / apply(handler, msg_handle)
    loop Cooperative Slicing
        Actor->>VM: run_slice(512)
        VM-->>Actor: Yielded (tokio::task::yield_now)
    end
    VM->>Actor: actor-ask / component-call -> PendingToken (释放执行槽)
    Actor->>Actor: 校验权限交集 + 环检测 + Schema + Semaphore + 期限
    Actor->>Down: 派发请求 (携带子 CancellationToken + TraceContext)
    alt 正常返回且未超时
        Down-->>Actor: Reply / Datum
        Actor->>VM: pending.token.succeed(reply)
        VM-->>Actor: Complete(result) -> DatumVerifier / Schema 校验
        Actor-->>Caller: Ok(result)
    else 可恢复下游拒绝 (策略允许 guard)
        Down-->>Actor: Recoverable Error
        Actor->>VM: pending.token.fail(condition) -> Scheme guard 处理或上抛
    else 派发后超时 / 撤权 / 取消
        Actor->>Actor: 标记 OutcomeUnknown (禁止自动重试写入)
        Actor->>VM: vm.cancel() + close_interaction()
        Actor-->>Caller: Err(Error::OutcomeUnknown)
    end
```

### 4.5 零 Rust 启动壳（`parrot-scheme-host` CLI / `SchemeActorLauncher`）

对标 JVM `bin/parrot-scheme-actor` 与 `SchemeActorLauncher`，在 `parrot/interop/scheme` 中新增可选 binary target **`parrot-scheme-host`**（及公开 Rust 构建器 `SchemeActorLauncher`）：

```sh
# 纯 Scheme 直接启动 Parrot 节点与 Actor 树（零手写 Rust main）
parrot-scheme-host \
  --entry ./app/main.ss \
  --manifest ./app/scheme-host.toml \
  --system order-node \
  --name /user/main \
  --mode shared \
  --security L2 \
  --max-actors 100000 \
  --mailbox-capacity 1024 \
  --shutdown-timeout-ms 10000
```

- **混合装配能力**：
  - 支持通过 `--manifest` 声明式加载本地 `parrot-abi` `dylib` / `wasm` 原生组件或远程 `parrot://` 路由表，并自动将它们的受权能力注入 Scheme 环境；
  - Rust 程序亦可调用 `SchemeActorLauncher::builder().rust_actor("/user/db", db_ref).native_library(my_lib).entry_file("main.ss").run().await`，实现与 JVM `SchemeActorLauncher.Builder#javaActor` 对等的 **Rust ↔ Scheme 双向启动闭环**；
  - 捕获 `SIGINT`/`SIGTERM`，自动执行 `Host::drain` → `actor-stopped!` → `ActorSystem::shutdown` 有序退场。

---

## 5. 多模块组合、生态接入（Mode A / Mode B）与未来 Rust 组件扩展性

### 5.1 Mode B：封闭多库组合与领域原生库注入

解决现行 `parrot/interop/scheme/src/library.rs:94-104` 导入白名单写死、无法模块化的瓶颈：

1. **`AdmittedLibrarySet`（封闭多库图）**：
   - 支持按拓扑序准入多份 R6RS `.sls` 库（每份独立核验 SHA-256 摘要、主版本与导出签名），校验无循环导入且所有导入均落在该封闭集合 + `EngineSecurityPolicy.allowed_libraries` + 宿主注册的领域原生库内；
   - 整套 `AdmittedLibrarySet` 可一次性编译并冻结进 `VmTemplate` / `CompiledProgram`，消除每次调用的重复解析；
   - `Registry::procedure` 支持多参数调用（不仅限单参数 `(request)`）。
2. **领域原生库即插即用（为未来 Rust 版 Merak / Merak-FSM / Agent 铺路）**：
   - `HostBuilder::with_native_library(lib: NativeLibrary)` 与 `VmTemplateConfig::native_libraries` 允许任意 Rust 组件以版本化 R6RS 库形式暴露能力（例如未来 Rust 实现 `(merak (1))`、`(merak fsm (1))`），脚本直接 `(import (rnrs base) (parrot actor) (merak) (merak fsm))`；
   - 组件内嵌的子 VM（类似 Merak `SchemeTask`、FSM `SchemeConditionEvaluator`）可通过独立的 `VmTemplate`（配 L1/L2 策略且剔除重入变异原语）安全运行，共享宿主进程内的核心状态注册表。

### 5.2 Mode A：接入 `parrot-app`、`AppManifest` 与 `admin-v2` 动态部署

1. **`parrot-app` 可选 `scheme` feature**：
   - 在 `parrot/crates/parrot-app/Cargo.toml` 新增 `scheme = ["host", "dep:parrot-scheme"]`（默认关闭，纯 Rust 零 VM 依赖不变）。
   - 在 `AppManifest`（`parrot-app/src/manifest.rs`）与 `AdminArtifactRef`（`parrot-remote/src/admin_v2.rs`）新增 `Scheme` 制品变体：
     ```toml
     [[components]]
     path = "/user/risk-evaluator"
     engine = "parrot"
     [components.artifact]
     kind = "scheme"
     mode = "resident"            # "resident" | "ephemeral"
     security = "L2"              # "L0" | "L1-expr" | "L1-compute" | "L2" | "L3"
     entry = "risk.evaluate/v1"
     uri = "file:///opt/app/risk.sls"
     digest = "sha256:..."
     grants = ["db.query/v1", "audit.emit/v1"]
     ```
   - `ThreadPropsSpawner::spawn_owned_artifact` 接管 `ArtifactRef::Scheme`，自动复用节点级 `VmTemplate` + `CompiledCache`，绑定 `ComponentHooks::on_drain` → `Host::drain`，实现与 `Dylib`/`Wasm` 同等的滚动升级、回退与可观测性。
2. **Scheme ↔ `Dylib` / `Wasm` / 远端异构联邦通用桥接**：
   - 在 `parrot-scheme::Registry` 新增 `bytes_actor(binding, actor_ref, type_key, format)`（`format` 支持 `Datum` / `Json` / `RawBytes`），自动封装 `DylibAsk`/`WasmAsk`/Wire `ASK`，无需为每个 `dylib` 或 `wasm` 组件手写 `Datum <-> Vec<u8>` 胶水代码。

### 5.3 自动编解码（`ToDatum`/`FromDatum`/`HasSchema`）与元数据导出

消除当前每接入一个 Rust 组件就要手写无捕获函数指针和双份 `Schema::Record` 的高摩擦：

1. **Trait 与 Derive / Serde 桥**：
   - 在 `parrot-scheme` 提供核心 trait：
     ```rust
     pub trait ToDatum { fn to_datum(&self) -> Result<Datum>; }
     pub trait FromDatum: Sized { fn from_datum(datum: &Datum) -> Result<Self>; }
     pub trait HasSchema { fn schema() -> Schema; }
     ```
   - 提供 `#[derive(SchemeValue)]`（或可选 `serde` 适配器 `to_datum_serde` / `from_datum_serde`），同时将 `Schema` 扩展支持 `F64`（仅有限数）、`Rational`、`Symbol`、`Vector`、`Optional(Box<Schema>)`、`OneOf(Vec<(String, Schema)>)`；
   - 提供泛型一键注册：`registry.typed_ask::<A, M>(key, actor_ref)`（当 `M: FromDatum + HasSchema` 且 `M::Result: ToDatum + HasSchema` 时自动推导 `Contract` 与编解码，并放宽手动注册闭包为 `impl Fn + Send + Sync + 'static`）。
2. **打通 `parrot-scheme-host-metadata`**：
   - 为 `parrot-scheme` 内置的 `(parrot actor)`、`(parrot component)` 及所有通过 `Registry` 注册的组件生成规范 `host_contract::Declaration`，调用 `parrot_scheme_host_metadata::HostMetadata::document` 输出确定性 JSON 契约清单（供 CLI 检查、Agent 工具 Schema 发现与静态连线校验）。

---

## 6. 开发者文档、架构图集与实战示例体系规划（对标 `parrot-scheme-jvm`）

为补齐 `parrot-scheme-rust` 相对 `parrot-scheme-jvm` 在开发者上手资料上的明显短板，规划同步交付以下文档与可运行示例：

| 交付类别 | 目标路径 | 对标 `parrot-scheme-jvm` 参考 |
| --- | --- | --- |
| **Rust Actor 实战指南（8 篇）** | `parrot-scheme-rust/docs/actor-guide/01..08.md` | `parrot-scheme-jvm/docs/actor-guide/`（原理、方法论、Actor 处理语言、23 原语、Parrot 联邦与 `parrot-app` 部署、FAQ 避坑、零 Rust 启动器与 Rust↔Scheme 互调、L0–L3 安全与 `+datum`/配置 DSL） |
| **Rust 嵌入 SDK 指南** | `parrot-scheme-rust/docs/RUST-SDK.md` | `parrot-scheme-jvm/docs/JAVA-SDK.md` |
| **可运行多场景示例集** | `parrot-scheme-rust/examples/{embedding,security}/` + `parrot/interop/scheme/examples/{pure_scheme_app,rust_scheme_bidirectional,dylib_bridge,restricted_eval}/` | `parrot-scheme-jvm/examples/{actor,embedding,security}/` |
| **性能与规模压测报告** | `parrot-scheme-rust/docs/PERFORMANCE-REPORT-SHARED-VM-SCALE.md` | `parrot-scheme-jvm/docs/PERFORMANCE-REPORT-T04-SCHEME-ACTOR-SCALE.md` |
