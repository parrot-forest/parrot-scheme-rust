# Parrot Scheme Rust — Shared VM 与高密度 SchemeActor 性能压测报告

> 本报告记录 `VmTemplate` / `SharedImage` 跨 VM 只读共享、零拷贝 `CompiledProgram`（`COMPILED_FN_TAG`）、有界 LRU `CompiledCache` 与惰性端口初始化在 Apple Silicon macOS（`--release`）上的实测性能与内存密度数据，并与历史独立堆基线（`adapters/parrot` 2026-12-02 报告）对比。

---

## 1. 核心实测结果总览

### 1.1 语言核心：新 VM 启动 + 执行（`parrot-scheme-rust` `--release`）

测试脚本：`(import (rnrs base)) (+ 10 32)`（`cargo test -p parrot-scheme-rust --test shared_template --release`）

| 模式 | 单次启动 + 求值耗时 | 相对提速 | 说明 |
| :--- | ---: | ---: | :--- |
| `VmMode::Isolated` (`Vm::new` + `eval`) | `8.290 ms / vm` | 1.0× | 完整独立堆 + 每次重跑 R6RS bootstrap + 重新编译 |
| **`VmMode::Shared` (`Vm::from_template` + `eval_compiled`)** | **`5.616 µs / vm`** | **1,476.1×** | 零 bootstrap 求值、零 `Function` 克隆、惰性端口 |

### 1.2 Parrot 统一桥接层：端到端请求吞吐（`parrot/interop/scheme` `--release`）

测试入口：`Context::run` 全链路（含能力鉴权、租户配额、因果追踪、deadline、VM 启动、字节码执行、Datum 导出、VM 关闭），测试程序：`parrot/interop/scheme/examples/actor_scale.rs`

| 模式 | 单次端到端耗时 | 单线程吞吐 | 相对提速 | 缓存命中 |
| :--- | ---: | ---: | ---: | :--- |
| `VmExecutionMode::Isolated` | `6.47 – 8.95 ms / req` | ~112 – 155 req/s | 1.0× | 无缓存 |
| **`VmExecutionMode::Shared`（Parrot 默认）** | **`8.02 – 8.04 µs / req`** | **~124,747 req/s** | **807× – 1,113×** | `hits=2000, misses=1` |

### 1.3 常驻有状态 `SchemeActor` 高密度内存与创建时间（100,000 & 1,000,000 存活实例）

测试命令：`/usr/bin/time -l` 分别采集 `SCALE_ACTORS=100000` 与 `SCALE_ACTORS=1000000` 的 `maximum resident set size`（均保持全部 Actor 存活并抽检首尾实例执行 `(handle-message ...)`）：

| 指标 | 历史基线 `adapters/parrot`（独立堆） | `parrot-scheme-jvm` T04（JDK 21） | 本次 `parrot/interop/scheme`（Shared + 惰性 `RetirementStorage` + 精简 `Heap`/`Vm`） | 改善倍数（vs 历史基线） |
| :--- | ---: | ---: | ---: | ---: |
| 存活 Actor 规模 | 128 个（Linux x86_64） | 1,000,000 个 | **100,000 / 1,000,000 个**（macOS ARM64） | **7,812× 测试规模** |
| 单 Actor 创建耗时 | ~11,758 µs / actor | ~51 – 61 µs / actor | **`0.63 – 0.71 µs / actor`**（100 万个仅耗时 `712.80 ms`，~140 万 actors/s） | **16,560× 创建提速**（75× 快于 JVM） |
| 100,000 Actor 峰值 RSS | — | — | `504.32 MB`（`504,315,904 B`，~`4.75 KiB / actor`） | — |
| 1,000,000 Actor 峰值 RSS | — | ~7.01 GiB | **`4,920.31 MB`**（`4.58 GiB`，**`4.68 KiB / actor`**） | **453× 内存压缩**（较 JVM 低 35%） |

> **关键优化项**：
> 1. **P3-3 空闲控制面瘦身**：将 5 组退休槽数组（`~24.5 KiB`）提取为 `RetirementStorage`，`Isolated` 模式预分配（维持 OOM 拒绝路径零分配），`Shared` 模式惰性装箱（空闲仅 8 B，`control_state::State` 从 `25,216 B` 压降至 **`784 B`**）；将 `Heap` GC 状态与 `Vm` 回收状态改为可失败惰性装箱（`Heap` `1,216 B -> 216 B`，`Vm` `4,640 B -> 3,024 B`），初始环境槽使用精确容量 1。
> 2. **P3-4 词法槽位寻址**：新增 `Op::LoadLocal(depth, slot)`、`Op::SetLocal(depth, slot)` 与 `Object::LexicalEnv` 连续数组帧，纯词法参数调用与读写实现 `O(1)` 无字符串拷贝访问，同时保持 `instruction_set()` 24 条合同零破坏。

---

## 2. 零退化与双模式兼容性验证

- **`no_std + alloc` 与 `#![forbid(unsafe_code)]`**：`parrot-scheme-rust` 核心 crate 继续保持零 `unsafe`、`no_std` 可编译、`Value` 尺寸零增长（复用最高两位 `SHARED_TAG`/`SHARED_FN_TAG`/`COMPILED_FN_TAG`）。
- **嵌入式 `Isolated` 模式 100% 保留**：MCU 与受限设备可继续使用 `Vm::new` / `Vm::with_libraries` 或 `VmMode::Isolated`，不强迫引入任何服务端并发结构。
- **纯 Rust Parrot 零 VM 依赖**：`parrot-actor`、`parrot-remote`（保留零依赖 L0 `sexpr.rs`）与默认 `parrot-app` 的依赖树完全不包含 `parrot-scheme-rust`。

---

## 3. 复现命令

```bash
# 1. 核心 SharedImage + CompiledProgram 对比测试
cd parrot-scheme-rust
cargo test -p parrot-scheme-rust --test shared_template --release --offline -- --nocapture

# 2. Parrot 桥接层吞吐与 10 万常驻 SchemeActor 密度压测
cd ../parrot/interop/scheme
SCALE_ACTORS=100000 /usr/bin/time -l cargo run --release --example actor_scale --offline
```
