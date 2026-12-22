# `parrot-scheme-rust` 高性能共享 VM 与 Parrot 双向互操作详细执行计划

- **适用分支**：`parrot-scheme-rust`（`feat/shared-vm-and-parrot-interop`）× `parrot`（`scheme-rust-check`）
- **依据设计**：
  - [`PARROT-RUST-BIDIRECTIONAL-AND-SHARED-VM-DESIGN.md`](PARROT-RUST-BIDIRECTIONAL-AND-SHARED-VM-DESIGN.md)
  - [`ENGINE-SECURITY-AND-DATUM-PROTOCOL.md`](ENGINE-SECURITY-AND-DATUM-PROTOCOL.md)
- **执行红线**：
  1. 严格保持 `#![forbid(unsafe_code)]` 与 `no_std + alloc` 可编译/可测试；
  2. 原有 `Vm::new` / `Vm::with_libraries` 独立模式与嵌入式 MCU 1 MiB 堆 / 64 KiB 栈验收零回归；
  3. 不在 `parrot-actor` / `parrot-api` / `parrot-remote` 默认特性中引入任何 Scheme VM 依赖；
  4. 每个阶段完成必须产出可复现命令、回归测试结果与量化指标收据，禁止未验证跨阶段合并。

---

## 1. 阶段总览与依赖拓扑

```mermaid
flowchart LR
    P0["P0: 基线冻结与双仓对齐"] --> P1["P1: 安全内核 L0-L3 与防宏走私"]
    P0 --> P2["P2: VmTemplate 只读共享与 COW 内核"]
    P1 --> P3["P3: CompiledProgram 缓存 + 词法寻址 + 懒初始化"]
    P2 --> P3
    P3 --> P4["P4: 统一 parrot-scheme 适配器合并与常驻 SchemeActor"]
    P1 --> P5["P5: +datum Wire 协议 + 自动编解码 + 配置 DSL / parrot-eval"]
    P4 --> P6["P6: Mode A/B 生态接入 + parrot-app + 零 Rust 启动器"]
    P5 --> P6
    P6 --> P7["P7: 百万级规模压测 + 教程示例体系 + 最终门禁验收"]
```

| 阶段 | 核心目标 | 主要涉及仓库 | 预估工作量 | 里程碑退出门槛 |
| --- | --- | --- | --- | --- |
| **P0** | 基线冻结、清理旧依赖与压测探针准备 | `parrot-scheme-rust`、`parrot` | 1–2 人日 | 既有全量测试与当前基准探针全部复现归档 |
| **P1** | 内核安全分级 `EngineSecurityPolicy`（L0–L3）+ 后展开白名单 + 宏期剥离 | `parrot-scheme-rust` | 4–6 人日 | RT-01~RT-08 红队用例在 `std` 与 `no_std` 全通过 |
| **P2** | `VmTemplate` / `SharedImage` 跨 VM 零拷贝共享 + 双区寻址 + COW 环境 | `parrot-scheme-rust` | 6–9 人日 | `Vm::from_template` 零 bootstrap 求值；`SharedGlobalsIsolation` V1–V9 全通过；`no_std` & OOM 零回归 |
| **P3** | `CompiledProgram` 多维键 LRU 缓存 + 懒初始化 + 词法 `(depth, slot)` 寻址 | `parrot-scheme-rust` | 5–8 人日 | 温创建 ≤ 50 µs；空闲私有 VM ≤ 1.5 KiB；计算微基准提速 ≥ 2× |
| **P4** | 合并 `adapters/parrot` 与 `interop/scheme`：常驻 `SchemeActor`、`CapabilityRegistry`、23 原语与结构化 `guard` 错误 | `parrot`（`interop/scheme`）、`parrot-scheme-rust` | 6–10 人日 | 15+ 现有集成测试零回归 + 常驻 Actor/23 原语/并发出站全绿；旧 `adapters/parrot` 归档 |
| **P5** | `+datum` 接入 `parrot-remote` + `ToDatum`/`FromDatum`/`HasSchema` + L0/L1 配置 DSL + `/user/parrot-eval` | `parrot`（`parrot-remote`、`interop/scheme`、`parrot-config`） | 5–8 人日 | `golden-vectors.sexp` 跨 Rust/Scheme/JVM 一致；`/user/parrot-eval` 红队全通过；纯 Rust 零 VM 依赖不变 |
| **P6** | Mode B `AdmittedLibrarySet` 多库组合 + Mode A `parrot-app` `ArtifactRef::Scheme` + `parrot-scheme-host` 启动壳 | `parrot`（`interop/scheme`、`parrot-app`） | 5–8 人日 | 零 Rust 启动 `.ss` Actor 树跑通；`parrot-app --features scheme` 动态部署/排空/回退跑通；Scheme ↔ Dylib/Wasm 互调跑通 |
| **P7** | 10 万/100 万规模压测报告 + `actor-guide` 8 篇教程 + `RUST-SDK.md` + 多场景可运行示例 + 双平台回归 | `parrot-scheme-rust`、`parrot` | 4–6 人日 | 100 万存活 Actor 达标；文档/示例自动校验全绿；Linux + Darwin 双平台回归归档 |

---

## 2. 分阶段详细任务拆解（WBS）

### Phase 0：基线冻结与工具链准备

| 编号 | 任务说明 | 产出文件 / 目标 | 验收标准 |
| --- | --- | --- | --- |
| **P0-1** | 固定双仓分支基线与离线构建基线（`parrot-scheme-rust` `feat/shared-vm-and-parrot-interop` 与 `parrot` `scheme-rust-check`） | 基准记录脚本与基线 JSON | `cargo test` 在 `parrot-scheme-rust`（`std` 与 `--no-default-features`）及 `parrot/interop/scheme` 全部通过 |
| **P0-2** | 清理 `parrot-scheme-rust` 上游 10 条 `unused_imports` Clippy 告警（`checked_magnitude.rs`、`decimal.rs`、`half_pi.rs`、`reduced_angle.rs` 等） | 对应源码修复 | `cargo clippy --all-targets -- -D warnings`（`std` 与 `no_std`）0 告警 |
| **P0-3** | 建立单 VM 冷启/温启、1k/10k/100k/1M Actor 内存与吞吐基准探针（对齐 JVM `SchemeActivePopulationProbe` 口径） | `parrot/interop/scheme/benches/actor_scale.rs` | 可稳定采集空闲 RSS、单 Actor 堆增量、创建耗时、p50/p95/p99 与吞吐 |

---

### Phase 1：安全内核 `EngineSecurityPolicy`（L0–L3）与防宏走私

| 编号 | 任务说明 | 精确改造位置 | 验收标准 |
| --- | --- | --- | --- |
| **P1-1** | 新增 `SecurityMode`、`OpcodeMask`、`EngineSecurityPolicy`、`policy_digest()` 及 `clamp_within()`，预置 L0 / L1-EXPR / L1-COMPUTE / L2 / L3 档位 | `parrot-scheme-rust/crates/scheme/src/security.rs`、`lib.rs` | `std` 与 `no_std + alloc` 编译通过；`clamp_within` 严防提权 |
| **P1-2** | `DatumReader` 补齐 `max_ast_depth` 与 `allow_cyclic_datum` 开关（L0/L1 默认 `false`） | `crates/scheme/src/reader.rs` | 循环 Datum `#0=(1 . #0#)` 与超深嵌套在 Reader 阶段拒绝 |
| **P1-3** | 库解析层按 `allowed_libraries`、`denied_bindings`、`allow_user_libraries` 强制拦截 | `crates/scheme/src/libraries.rs`、`library_set.rs` | L1 拦截 `(rnrs)` 伞库、I/O、files、eval、programs、`mutable-*` |
| **P1-4** | 修复宏展开 VM 继承副作用能力漏洞：按策略在 `with_expansion_vm` 中剥离 `filesystem`、`native_functions`、`host_io` 并尊重 `allow_procedural_macros` | `crates/scheme/src/compiler/expansion.rs:597-615` | 红队用例 RT-04（宏期读文件/调原生函数/写 I/O）100% 拦截 |
| **P1-5** | 扩展后展开分片校验器 `verify_sliced`，逐条检查 `compiler::Op` 指令白名单与禁用原语名 | `crates/scheme/src/compiler/verifier.rs:144-230` | 红队用例 RT-02/RT-03（`rename` 改名与宏展开走私 `set!`/`call/cc`/`lambda`）100% 在第 1 条指令执行前拦截 |
| **P1-6** | 在 `Vm` `CALL` 路径真实强制 `max_call_depth`，实现 `DatumVerifier` 纯数据输出校验，并补充 `EngineConfig::sandbox_default()`（默认无 `OsFileSystem`） | `crates/scheme/src/vm.rs`、`security/datum_verifier.rs`、`engine.rs` | RT-01~RT-08 红队测试套件在 `std` & `no_std` 全通过；`Vm::new` 默认 L3 行为零破坏 |

---

### Phase 2：`VmTemplate` 跨 VM 零拷贝共享与 COW 内核（对标 JVM T04 Phase 1–2）

| 编号 | 任务说明 | 精确改造位置 | 验收标准 |
| --- | --- | --- | --- |
| **P2-1** | 实现编译期有序静态原语表 `STATIC_PRIMITIVES`，移除每次 `Vm::assemble` 向堆 AVL 树插入 500+ 原语的逻辑（`Shared` 模式下零堆分配回落查表） | `crates/scheme/src/primitives.rs`、`vm.rs:1380-1419` | 原语查找语义与顺序 100% 一致；`Isolated` 模式同步受益或保持零回归 |
| **P2-2** | 设计双区对象/函数索引（`SHARED_BIT` / `SHARED_FN_BIT`，保持 `Value` 尺寸不变），改造 `Heap::get` 与 `heap/collection.rs` GC 标记自动跳过只读共享区 | `crates/scheme/src/heap.rs`、`heap/collection.rs`、`vm.rs` | ARM32 `size_of::<Value>()` 不增长；共享对象永不被每 VM GC 扫描或误回收 |
| **P2-3** | 实现 `VmTemplate` / `SharedImage` 冻结构建器（含 Freeze Audit 断言无任何可变对象进入共享区）、`Vm::from_template(&template, limits)` 与 `VmMode::{Isolated, Shared}` | `crates/scheme/src/template.rs`、`vm.rs`、`engine.rs`、`lib.rs` | `Vm::from_template` 执行 **0 条 bootstrap 指令**；`Engine::with_template` 与 `SchemeExecutor::with_template` 可复用同一模板 |
| **P2-4** | 实现两层 COW `EnvBindings`（私有 `local` 初始为空 + 只读 `SharedStandardEnv` 回落 + 严格 R6RS 与 `%` 内部符号 `hide_internal` 屏蔽） | `crates/scheme/src/env_bindings.rs`、`vm.rs` | 移植 JVM `SharedGlobalsIsolationTest` V1–V9 全部 9 项隔离契约并 100% 通过 |
| **P2-5** | 全量 OOM fallible 与 `no_std` 嵌入式双模式回归 | `crates/scheme/tests/`、`examples/mcu-qemu/` | `Vm::from_template` 逐申请 OOM 注入零泄漏；Cortex-M7 1 MiB 堆与 64 KiB 栈测试全部保持通过 |

---

### Phase 3：`CompiledProgram` 字节码共享缓存、懒初始化与词法 `(depth, slot)` 寻址（对标 JVM T04 Phase 3）

| 编号 | 任务说明 | 精确改造位置 | 验收标准 |
| --- | --- | --- | --- |
| **P3-1** | 暴露只读可跨 VM 共享的 `CompiledProgram`、`VmTemplate::compile(&self, name, source)` 与 `Vm::start_compiled(&mut self, &CompiledProgram)`，带 `is_shareable()` 与完整指纹校验 | `crates/scheme/src/compiled.rs`、`compiler.rs`、`vm.rs` | 同一 `CompiledProgram` 可并发供多个 VM 只读执行；不同 `LibrarySet` / `EngineSecurityPolicy` 严格不串缓存（RT-08） |
| **P3-2** | 补齐 `NativeLibrary` 只读绑定预校验缓存（避免每次挂接重跑导出名词法检查） | `crates/scheme/src/native.rs`、`template.rs` | 预绑定到 `VmTemplate` 后，每 VM 启动免除重复 `add_native_library` 校验与复制 |
| **P3-3** | `Vm` 私有结构懒初始化瘦身（`debugger`、`files`、`roots`、`ports`、`command_line`、`spare_operands` 按需分配） | `crates/scheme/src/vm.rs:629-715` | 测量 `from_template` 后空 VM 私有活跃分配 **≤ 1.5 KiB** |
| **P3-4** | 编译器词法环境静态槽编号 + 新增 `Op::LoadLocal(u16, u16)`、`Op::InitLocal(u16)`、`Op::SetLocal(u16, u16)` 与定长槽数组 `Object::LexicalEnv`；高频标准符号静态驻留 | `crates/scheme/src/compiler.rs`、`compiler/verifier.rs`、`heap.rs`、`vm.rs` | R6RS 4,000+ 全量语言与闭包/续延/宏测试 100% 通过；密集循环/闭包微基准提速 ≥ 2× |
| **P3-5** | 宿主侧有界 LRU `CompiledCache`（默认容量 512，带命中/淘汰计数指标） | `parrot/interop/scheme/src/cache.rs` | 超过上限正常 LRU 淘汰，无内存无限增长 |

---

### Phase 4：合并 `adapters/parrot` 与 `interop/scheme` — 统一双向互操作底座

| 编号 | 任务说明 | 精确改造位置 | 验收标准 |
| --- | --- | --- | --- |
| **P4-1** | `parrot/interop/scheme` 默认启用 `VmMode::Shared(Arc<VmTemplate>)` + `CompiledCache` + 共享 `NativeLibrary`（并保留显式切换 `VmMode::Isolated` 选项） | `parrot/interop/scheme/src/runtime.rs`、`lib.rs` | 既有 15 个测试文件 42 项测试零回归；单层短脚本调用 P99 从 10.57 ms 降至 **≤ 0.8 ms** |
| **P4-2** | 融合 `adapters/parrot` 的常驻 `SchemeActor` 模式与 `Failure` 安全错误快照到 `parrot/interop/scheme`，支持 `actor-started!` / `handle-message` / `actor-stopped!` / `actor-reply` 与无阻塞自动切片调度 | `parrot/interop/scheme/src/resident.rs`、`failure.rs` | Thread 与 Actix 双引擎常驻 `SchemeActor` 跑通；跨 Actor 传错不保活 Scheme 堆 |
| **P4-3** | 基于 `HostType<T>`/`HostReference` 实现 Rust 版 `CapabilityRegistry`（`ACTOR`/`TIMER`/`MESSAGE`/`REPLY`/`RESOURCE` 不透明句柄 + 代次/所有权/存活校验 + 瞬间撤权） | `parrot/interop/scheme/src/capability.rs` | 伪造句柄、跨 Actor 偷传句柄、停机后旧句柄均被拒绝 |
| **P4-4** | 补齐 `(parrot actor)` 完整 23 原语（分级 `ActorCapabilityMask` 授权：含消息/Trace 读取、受控 `actor-spawn`/`stop`、定时器、Receptionist 与远端 `parrot://`） | `parrot/interop/scheme/src/actor_lib.rs` | 23 原语逐项具备正例与越权反例测试 |
| **P4-5** | 支持可配置出站错误转 `pending.token.fail(condition)` 供 Scheme `guard` 捕获，升级有界并发出站槽位，同时严守不可恢复错误不可吞、环检测与 `OutcomeUnknown` 写幂等 | `parrot/interop/scheme/src/runtime.rs`、`chain.rs` | Scheme `guard` 降级测试、并发出站测试与原有故障/排空回归全通过 |
| **P4-6** | 归档/退役滞后的 `parrot-scheme-rust/adapters/parrot`（README 明确指向统一 `parrot/interop/scheme`，消除双适配器混淆） | `parrot-scheme-rust/adapters/parrot/` | 两仓不再维护两套不兼容的 Parrot 适配器 |

---

### Phase 5：`+datum` 协议贯通、自动编解码、配置 DSL 与 `/user/parrot-eval`

| 编号 | 任务说明 | 精确改造位置 | 验收标准 |
| --- | --- | --- | --- |
| **P5-1** | 保留零依赖 L0 `sexpr.rs`（或抽离独立微 crate `parrot-sexpr`），将其接入 `parrot-remote` `CodecRegistry`（支持 `+datum` 后缀协商与通用 `DatumEnvelope`）与握手能力位 `CAP_DATUM` | `parrot/crates/parrot-remote/src/{sexpr.rs,codec.rs,codec_registry.rs,handshake.rs}` | 纯 Rust 默认依赖树仍为 **0 Scheme VM**；Rust ↔ JVM / Python / Erlang `+datum` 联调跑通 |
| **P5-2** | 升级 `parrot/interop/scheme/src/value.rs` 支持 `PortableSExpr1`（有限 `f64`、有理数、`Symbol`、`Vector`、alist），提供 `SExpr <-> Datum` 薄转换层 | `parrot/interop/scheme/src/value.rs`、`datum_bridge.rs` | `interop/golden-vectors.sexp` 经 `sexpr.rs` → `Datum` → `Vm` → `Datum` → `sexpr.rs` 无损往返 |
| **P5-3** | 实现 `ToDatum` / `FromDatum` / `HasSchema` trait、扩展 `Schema`（`F64`/`Rational`/`Symbol`/`Vector`/`Optional`/`OneOf`）、提供 `#[derive(SchemeValue)]` 或 `serde` 桥与泛型 `registry.typed_ask`/`typed_tell`，并打通 `parrot-scheme-host-metadata` JSON 契约导出 | `parrot/interop/scheme/src/{codec.rs,contract.rs,metadata.rs}` | 新接入 Rust 结构体/枚举组件无需手写编解码函数与双份 `Schema`；可导出规范 JSON 目录 |
| **P5-4** | 实现统一配置加载器（L0 `.sexp` 零 VM 依赖 + 可选 L1 `.ss` 可计算配置，产出与 TOML/JSON 同构的 `content_sha256`）与 `/user/parrot-eval` 远程受限求值组件（Profile 天花板钳制 + SHA-256 白名单 + 标准错误码） | `parrot/crates/parrot-config/`、`parrot/interop/scheme/src/eval_service.rs` | L0/L1/JSON 同构哈希测试通过；`/user/parrot-eval` 全套红队反例通过 |

---

### Phase 6：多模块组合（Mode B）、`parrot-app` 动态部署（Mode A）与零 Rust 启动壳

| 编号 | 任务说明 | 精确改造位置 | 验收标准 |
| --- | --- | --- | --- |
| **P6-1** | 实现 `AdmittedLibrarySet` 封闭多库图与宿主领域原生库注入（`HostBuilder::with_native_library`），支持多参数 `Registry::procedure` | `parrot/interop/scheme/src/library.rs`、`lib.rs` | 多 `.sls` 辅助库互相 `import` + 组合两个模拟领域原生库（如 `(demo graph)` + `(demo fsm)`）跑通 |
| **P6-2** | `parrot-app` 新增可选 `scheme` feature，在 `AppManifest` 与 `admin-v2` 增加 `ArtifactRef::Scheme`（`resident`/`ephemeral` + `security` + `digest` + `grants`），接线 `ThreadPropsSpawner` 与 `on_drain` | `parrot/crates/parrot-app/{Cargo.toml,src/manifest.rs,src/host.rs}`、`parrot/crates/parrot-remote/src/admin_v2.rs` | 不开 `scheme` 时纯 Rust 依赖树 0 变化；开启后支持 `admin-v2` 动态部署、热换代、排空与回退 |
| **P6-3** | 新增 `Registry::bytes_actor` 通用桥接，打通 Scheme ↔ `Dylib` / `Wasm` / 远端异构 Actor | `parrot/interop/scheme/src/bytes_bridge.rs` | Scheme 分别调用一个真实 `dylib` 组件和一个真实 `wasm` 组件（含超时/取消/排空）跑通 |
| **P6-4** | 交付零 Rust 启动壳 `parrot-scheme-host` CLI 与 `SchemeActorLauncher` 构建器（支持 `--entry`、`--manifest`、`--mode shared|isolated`、`--security`、`SIGINT`/`SIGTERM` 优雅排空及 Rust↔Scheme 混合装配） | `parrot/interop/scheme/src/bin/parrot_scheme_host.rs`、`launcher.rs` | 零手写 Rust 代码直接运行 `.ss` 拉起多 Actor 树并与预挂 Rust Actor 双向通信 |

---

### Phase 7：大规模性能验收、完整教程/示例体系与最终发布门禁

| 编号 | 任务说明 | 产出文件 | 验收标准 |
| --- | --- | --- | --- |
| **P7-1** | 执行全规模性能矩阵压测（1k / 10k / 100k / 500k / 1M 存活 Scheme Actor，10% 活跃 ASK；Ephemeral 单层/嵌套 5 轮 × 10 万次；10 万取消 + 1 万启停资源归零） | `parrot-scheme-rust/docs/PERFORMANCE-REPORT-SHARED-VM-SCALE.md` | 达成第 1.3 节目标（单空闲 Actor ≤ 4 KiB，温创建 ≤ 50 µs，1M 规模吞吐 ≥ 250k msg/s，p99 ≤ 1.0 ms，资源泄漏 = 0） |
| **P7-2** | 编写 Rust 版全套教程与指南（对标 `parrot-scheme-jvm/docs/actor-guide/` 与 `JAVA-SDK.md`） | `parrot-scheme-rust/docs/actor-guide/01..08.md`、`docs/RUST-SDK.md` | 每篇配套可复制运行代码，全部示例经自动化脚本校验通过 |
| **P7-3** | 补充多场景可运行示例工程 | `parrot-scheme-rust/examples/{embedding,security}/`、`parrot/interop/scheme/examples/{pure_scheme_app,rust_scheme_bidirectional,dylib_bridge,restricted_eval}/` | 离线环境下全部示例一键 `cargo run` / `cargo test` 通过 |
| **P7-4** | 双平台（Linux + Darwin）完整兼容与回归验收（含 `std`、`no_std`、MCU 1 MiB 堆、64 KiB 栈、纯 Rust 无 VM 依赖、升级/回退） | 最终验收报告 | 全部门禁 0 失败、0 未解释跳过、0 Clippy 告警 |

---

## 3. 核心验证命令清单

```sh
# 1. parrot-scheme-rust 双模式与双特性回归（std + no_std + Clippy）
cd parrot-scheme-rust
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p parrot-scheme-rust --no-default-features --all-targets -- -D warnings
cargo test --workspace
cargo test -p parrot-scheme-rust --no-default-features

# 2. parrot-scheme 统一适配器与安全/多库/常驻 Actor 回归
cd ../parrot
cargo clippy --manifest-path interop/scheme/Cargo.toml --all-targets --no-deps -- -D warnings
cargo test --manifest-path interop/scheme/Cargo.toml --all-targets

# 3. 验证纯 Rust 依赖树零 Scheme VM 污染
cargo tree -p parrot-actor -p parrot-remote -p parrot-app | grep -i scheme && exit 1 || echo "OK: zero scheme dep"

# 4. parrot-app 开启 scheme 可选特性集成验证
cargo test -p parrot-app --features "host,scheme,dylib,wasm"

# 5. 规模与性能探针（Release）
cargo run --release --manifest-path interop/scheme/Cargo.toml --example actor_scale -- 100000 10 10 64
cargo run --release --manifest-path interop/scheme/Cargo.toml --example actor_scale -- 1000000 10 10 64
```

---

## 4. 关键风险与缓解措施

| 风险项 | 影响 | 缓解策略 |
| --- | --- | --- |
| **冻结 `SharedImage` 误入可变对象** | 导致跨 Actor / 跨租户状态污染（零容忍红线） | 在 `VmTemplate::try_new` 中编写严格的递归 Freeze Audit，遇 `Port`/`Hashtable`/`Promise`/可变容器直接报错拒绝冻结；引入 V1–V9 共享隔离自动化回归 |
| **双区对象索引影响 GC 或 ARM32 `Value` 大小** | 破坏嵌入式 1 MiB 堆或 64 项分片 GC 契约 | 将共享标志编码在 `Object(usize)` 高位（零字节增量），为 `size_of::<Value>()` 添加编译期 `const_assert!`，每阶段跑 `no_std` 与 MCU 回归 |
| **词法 `(depth, slot)` 寻址与 `eval`/卫生宏交互出错** | 破坏 R6RS 4,000+ 兼容性 | 仅对编译期静态确定的非逃逸/闭合法词法绑定启用槽位寻址；`eval` 与顶层动态绑定继续走按名查找，并用现有 4,000+ 全量测试 + 1,069 JVM 共享差分语料兜底 |
| **双仓版本与 `num-bigint` patch 同步摩擦** | 构建断裂或外部消费者难以复现 | 明确两仓协同分支与发布版本配对（`parrot-scheme-rust 0.4.0` ↔ `parrot-scheme 0.2.0`），移除上游已不需要的 `num-bigint` 过期 patch 依赖，沿用离线 bundle 校验脚本 |
| **宏展开期剥离宿主能力影响现有测试** | 个别 L3 测试依赖宏期调用自定义宿主函数 | 仅在 L1/L2 策略下剥离宏期宿主能力；L3 `TrustedHost` 默认保留既有行为，做到 100% 向后兼容 |
