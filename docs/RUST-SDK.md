# Parrot Scheme Rust — Rust 嵌入与宿主开发 SDK（RUST-SDK）

> 对应 `parrot-scheme-jvm/docs/JAVA-SDK.md` 的 Rust 侧完整指南。覆盖嵌入式 `no_std + alloc`（默认 `Isolated`）与服务端/Parrot 高性能共享模式（默认 `Shared` `VmTemplate` + `CompiledCache`）。

---

## 1. 快速选型：Isolated 模式 vs Shared 模式

| 维度 | `VmMode::Isolated`（嵌入式 / MCU 默认） | `VmMode::Shared`（Parrot / 服务端默认） |
| :--- | :--- | :--- |
| 启动路径 | `Vm::new(limits)` / `Vm::with_libraries(limits, set)` | `Vm::from_template(&template, limits)` |
| Bootstrap 开销 | 每 VM 独立求值 `stdlib.ss` + `port_reader.ss` + `files.ss` | **零 bootstrap 求值**，跨 VM 共享只读 `SharedImage` |
| 编译复用 | 单 VM 内编译 | `CompiledCache` 进程级 LRU 复用 `CompiledProgram`（零克隆直连执行） |
| 端口初始化 | 随启动初始化 | **惰性初始化**（未做端口 I/O 零分配） |
| 隔离与安全 | 独立物理堆 | Share-Nothing COW（只读共享堆 + 私有可变顶层环境，跨 VM 零污染） |
| `no_std + alloc` & 零 `unsafe` | 完全支持 | 完全支持 |

---

## 2. 嵌入式 / 最小内存（`Isolated` 模式）

```rust
use parrot_scheme_rust::{LibrarySet, Limits, Vm};

let mut vm = Vm::with_libraries(
    Limits {
        heap_bytes: 256 * 1024,
        heap_objects: 2048,
        instructions: 100_000,
        ..Default::default()
    },
    LibrarySet::only(&["base", "control"]),
)?;
let eval = vm.eval("(import (rnrs base)) (+ 20 22)")?;
assert_eq!(eval.values, vec!["42"]);
```

---

## 3. 高性能共享模板与编译缓存（`Shared` 模式）

```rust
use parrot_scheme_rust::{
    CompiledCache, EngineSecurityPolicy, Limits, Vm, VmTemplate, VmTemplateConfig,
};

// 1. 进程启动时构造一次不可变 VmTemplate（Send + Sync，可跨任意线程共享）
let template = VmTemplate::try_new(VmTemplateConfig::with_policy(
    EngineSecurityPolicy::restricted_pure(),
))?;
let cache = CompiledCache::new(256);

// 2. 编译一次，LRU 缓存（强制绑定 template_fingerprint + source_sha256）
let prog = cache.get_or_compile(
    &template,
    "price.ss",
    "(import (rnrs base)) (* 6 7)",
)?;

// 3. 每个请求 / Actor 在数微秒内创建隔离 VM 并零拷贝执行
let mut vm = Vm::from_template(&template, Limits::default())?;
let eval = vm.eval_compiled(&prog)?;
assert_eq!(eval.values, vec!["42"]);
```

---

## 4. 向 Scheme 注入 Rust 原生库（`NativeLibrary`）

```rust
use parrot_scheme_rust::{NativeFunction, NativeLibrary, VmTemplate, VmTemplateConfig};
use std::collections::BTreeMap;

let mut fns = BTreeMap::new();
fns.insert(
    "rust-double".to_string(),
    NativeFunction::new(1, 1, |ctx, args| {
        let x: i64 = ctx.write(&args[0])?.parse().unwrap();
        Ok(vec![ctx.integer(x * 2)?])
    })?,
);
let lib = NativeLibrary::new("my domain", vec![1], fns)?;

let mut cfg = VmTemplateConfig::default();
cfg.native_libraries.push(lib);
let tpl = VmTemplate::try_new(cfg)?;
```

---

## 5. L0–L3 安全执行分级（`EngineSecurityPolicy`）

| 级别 | 预设构造方法 | 适用场景 | 核心约束 |
| :--- | :--- | :--- | :--- |
| **L0** | `EngineSecurityPolicy::data_only()` | 静态 `.sexp` / `+datum` Wire 载荷 | 零求值、零编译，仅允许 `verify_datum_pure` |
| **L1-EXPR** | `EngineSecurityPolicy::restricted_expr()` | 规则/路由条件表达式 | 禁止 `Closure`/`Define`/`Set`/`Call/CC`，仅纯值求值 |
| **L1-COMPUTE** | `EngineSecurityPolicy::restricted_pure()` | L1 `.ss` 配置 DSL、`/user/parrot-eval` | 仅纯 R6RS 库、禁止 I/O 与宿主动效、强制纯数据输出 |
| **L2** | `EngineSecurityPolicy::capability_sandbox()` | 受控业务 Actor | 经由白名单能力句柄访问宿主，宏展开剥离宿主能力 |
| **L3** | `EngineSecurityPolicy::trusted_host()` | 受信编排/宿主管家 | 完整能力集（可按需关闭 `allow_filesystem`） |

所有安全违规错误（`security:*`）均为不可被 Scheme `(guard ...)` 吞掉的硬边界错误，且支持 `policy.clamp_within(&ceiling)` 向下钳制。

---

## 6. 与 `parrot` 双向集成

详见同目录 [actor-guide/README.md](actor-guide/README.md) 与总设计文档 [PARROT-RUST-BIDIRECTIONAL-AND-SHARED-VM-DESIGN.md](PARROT-RUST-BIDIRECTIONAL-AND-SHARED-VM-DESIGN.md)。
