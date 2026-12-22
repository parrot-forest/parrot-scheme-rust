<p align="center">
  <img src="assets/logo.jpg" alt="parrot-scheme-rust Logo" width="220" />
</p>

<h1 align="center">parrot-scheme-rust</h1>

<p align="center">
  <strong>面向嵌入式与边缘计算的可分片调度 Rust R6RS Scheme 字节码虚拟机（<code>no_std + alloc</code>）</strong>
</p>

<p align="center">
  <a href="LICENSE-APACHE"><img src="https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-green.svg" alt="License: MIT OR Apache-2.0" /></a>
  <img src="https://img.shields.io/badge/Rust-1.85%2B%20(Edition%202024)-dea584.svg" alt="Rust 1.85+" />
  <img src="https://img.shields.io/badge/no__std-alloc-blue.svg" alt="no_std + alloc" />
  <a href="CHANGELOG.md"><img src="https://img.shields.io/badge/Version-0.3.0-informational.svg" alt="Version 0.3.0" /></a>
</p>

<p align="center">
  <a href="README.md">English</a> | <strong>简体中文</strong>
</p>

---

## 简介

**parrot-scheme-rust** 是面向嵌入式设备、边缘网关与受限运行环境的 Rust 原生 R6RS Scheme 实现。核心虚拟机支持 `no_std + alloc`、可按指令片协作调度（`run_slice`）、可分片追踪式 GC、标准库按需裁剪以及全阶段资源预算与取消控制，并可作为独立语言引擎或通过适配器嵌入 [Parrot](https://github.com/parrot-forest/parrot) Actor 系统。

### 核心特性

- **完整 R6RS 语言子系统**：支持词法闭包、显式调用帧与尾调用优化（TCO）、多值返回与多次调用续延（`call/cc`）、`dynamic-wind`、卫生宏（`syntax-rules` / `syntax-case` / `quasisyntax`）、模块化库系统、记录、枚举、异常条件、哈希表、流式 UTF-8/16/32 端口与完整数值塔（大整数、有理数、浮点、复数、位运算）。
- **`no_std + alloc` 与可裁剪标准库**：默认启用 `std` 方便桌面与 Linux 使用，关闭默认特性即可在 `no_std + alloc` 环境运行；通过 `Vm::with_libraries` 按需裁剪标准库，基础配置启动分配峰值可降低 ~86%（详见[标准库配置](docs/LIBRARY-PROFILES.md)）。
- **确定性分片执行与增量 GC**：`vm.run_slice(budget)` 与 `collect_garbage_slice` 允许宿主调度器在单线程或事件循环中精确控制每次执行的指令额度与 GC 维护开销，贯穿读取、展开、编译、字节码验证与求值全流程的协作式取消。
- **类型安全的 Rust 嵌入接口**：通过 `NativeLibrary`、`HostType<T>`、`Root` 句柄与 `PendingToken` 注入同步/异步宿主能力；支持 `Engine` 多 Fiber 调度、`SchemeExecutor` 独占工作线程，以及 `parrot-scheme-host-metadata` 导出只读 JSON 宿主函数签名文档。
- **跨目标交叉编译验证**：覆盖 Linux (`x86_64` / `aarch64-unknown-linux-musl`)、WebAssembly (`wasm32-unknown-unknown`) 与 Cortex-M 裸机仿真 (`thumbv7em-none-eabihf`)，并与 `parrot-scheme-jvm` 持续开展双 VM 差分测试。

---

## Workspace 结构

| Crate / 目录 | 说明 |
|---|---|
| `crates/scheme` (`parrot-scheme-rust`) | R6RS 字节码 VM 核心（`no_std + alloc` / `std`）、GC、库系统与嵌入 API |
| `crates/host-metadata` (`parrot-scheme-host-metadata`) | 导出已注册 `NativeLibrary` 签名的只读 JSON 元数据（支持 `no_std + alloc`） |
| `crates/cli` (`parrot-scheme-rust-cli`) | 命令行脚本运行器（`parrot-scheme-rust`）、REPL 与调试探针（`scheme-probe`） |
| `examples/` | 共享 Scheme 示例、Rust 嵌入/安全示例与 Cortex-M QEMU 仿真样例（`examples/mcu-qemu/`） |

> **Parrot Actor 集成**：历史独立目录 `adapters/parrot` 已移除并统一收口至 Parrot 仓库的 `parrot/interop/scheme`（`parrot-scheme`），详见 [docs/actor-guide/README.md](docs/actor-guide/README.md)。

---

## 快速开始

### 环境要求

- **Rust 1.85+**（Edition 2024）

### 引入依赖（`crates.io`）

```sh
cargo add parrot-scheme-rust
# 嵌入式 no_std + alloc 环境：
cargo add parrot-scheme-rust --no-default-features
```

### 运行 CLI 与内置示例

```sh
# 运行 Scheme 示例脚本
cargo run --bin parrot-scheme-rust -- examples/tail-sum-display.ss

# 单行表达式求值（任意精度大整数）
cargo run --bin parrot-scheme-rust -- -e '(+ 9223372036854775807 1)'

# 运行嵌入式 Actor 分片调度示例
cargo run -p parrot-scheme-rust --example embedded_actor
```

### 在 Rust 中分片嵌入 VM

```rust
use parrot_scheme_rust::{Limits, RunState, Vm};

fn main() -> Result<(), parrot_scheme_rust::Error> {
    let mut vm = Vm::new(Limits::default())?;
    vm.start("(let loop ((n 10000)) (if (= n 0) 42 (loop (- n 1))))")?;

    loop {
        match vm.run_slice(128)? {
            RunState::Yielded => {
                // 交还宿主调度器或继续下一分片
            }
            RunState::Complete(result) => {
                assert_eq!(result.values, vec!["42"]);
                break;
            }
            RunState::Waiting { .. } => {
                // 异步宿主能力通过 PendingToken 回填结果后继续派发
            }
        }
    }
    Ok(())
}
```

### 嵌入与资源边界说明

- **宿主扩展**：轻量同步扩展可使用 `Vm::register`；正式扩展推荐使用具名 `NativeLibrary` + `HostFunctionSpec`（异步能力使用 `PendingToken`，取消与清理始终在所有者线程执行）。需要导出工具文档时可使用 `parrot-scheme-host-metadata::HostMetadata::document(&library)`。
- **GC 与结果打印**：`run_slice(n)` 预算涵盖字节码派发与增量 GC 维护块；对外打印可能含循环引用的结果时请使用 `Evaluation::printed_values()`，详见 [GC 调度边界](docs/GC-SCHEDULING.md) 与 [发布与接口边界](docs/RELEASE.md)。
- **嵌入式定位**：`no_std` 仍依赖 `alloc`，交叉编译通过不代表无堆或硬实时保证；小 RAM MCU 场景请启用裁剪库配置并结合板级内存测量验收（详见 [MCU 仿真说明](docs/MCU-EMULATION.md)）。

---

## 构建与测试

```sh
# 运行 workspace 全部测试（std）
cargo test --workspace

# 验证 no_std + alloc 核心编译与测试
cargo test -p parrot-scheme-rust --no-default-features

# 完整工程验证（需安装 thumbv7em-none-eabihf / wasm32-unknown-unknown / aarch64-unknown-linux-musl 目标）
python3 tools/verify.py
```

---

## 文档导航

- **架构与语言**：[架构与嵌入设计](docs/ARCHITECTURE.md) · [语言使用与兼容边界](docs/LANGUAGE.md) · [宿主 API 契约](docs/HOST-API-CONTRACT.md)
- **资源预算与嵌入式**：[标准库裁剪配置](docs/LIBRARY-PROFILES.md) · [GC 调度边界](docs/GC-SCHEDULING.md) · [控制状态预算](docs/CONTROL-STATE-BUDGET.md) · [可暂停数值状态机](docs/NATIVE-WORK.md) · [MCU 仿真说明](docs/MCU-EMULATION.md)
- **测试、发布与许可**：[测试与目标平台](docs/TESTING.md) · [发布与接口边界](docs/RELEASE.md) · [Parrot 适配器许可边界](docs/PARROT-LICENSE.md)
- **嵌入代码范例**：[`crates/scheme/examples/embedded_actor.rs`](crates/scheme/examples/embedded_actor.rs)

---

## Parrot Forest 生态

| 项目 | 定位 |
|---|---|
| **[parrot](https://github.com/parrot-forest/parrot)** | 多引擎 Rust Actor 框架与 Wire 1.0 多语言联邦运行时 |
| **[merak](https://github.com/parrot-forest/merak)** | 进程内与集群化的 Java 任务图、持久工作流与 AI Agent 运行时 |
| **[merak-fsm](https://github.com/parrot-forest/merak-fsm)** | 确定性 Java 17 有限状态机库（含 Spring / Scheme / Parrot 适配） |
| **[parrot-scheme-jvm](https://github.com/parrot-forest/parrot-scheme-jvm)** | 面向 JVM 的 R6RS Scheme 解释器、分层字节码沙箱与百万级 Actor 运行时 |
| **[parrot-scheme-rust](https://github.com/parrot-forest/parrot-scheme-rust)** | 面向嵌入式的 `no_std + alloc` Rust R6RS Scheme 字节码虚拟机 *（本仓库）* |

---

## 更新日志与许可证

- **更新日志**：版本演进与双 VM 差分验收摘要见 [CHANGELOG.md](CHANGELOG.md)。
- **许可证**：语言核心采用 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双重许可（第三方声明见 [NOTICE](NOTICE)）。
