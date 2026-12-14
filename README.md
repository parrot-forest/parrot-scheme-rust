# parrot-scheme-rust

面向嵌入式设备的 Rust Scheme 实现，提供 R6RS 语言核心、字节码 VM、`no_std + alloc` 运行时和独立 Parrot Actor 适配器。入口见[开始使用](#开始使用)、[语言说明](docs/LANGUAGE.md)和[嵌入接口](#rust-嵌入接口)。

当前 JVM 唯一上游是 `../languages/parrot-scheme-jvm`，兼容配置使用相对路径 `../languages/parrot-scheme-jvm`。VM 的运行入口、编译器和指令集分别位于该仓库 `core/src/main/java/parrot/lang/scheme/` 下的 `Engine.java`、`Compiler.java` 和 `InstructionSet.java`。远端使用的提交和源码归档摘要可从[JVM 来源配置](compat/current-jvm-source.json)指定的快照清单查看。更新时在本机运行 `python3 tools/current_jvm.py 新批次名` 只读采集。命令打印仓库外的快照目录，将其中两份文件同步到远端后更新来源配置。旧提交的审查记录见[历史 JVM 审查](docs/JVM-REVIEW-B6AED90.md)。

交付范围、验收条件和未完成工作的顺序见[项目总目标](docs/DELIVERY-GOALS.md)。查看[任务清单](docs/TASKS.md)、[本机进度页](http://127.0.0.1:8784/PROJECT_TODO.html)或[离线进度页](docs/progress/PROJECT_TODO_OFFLINE.html)。

## 历史验证记录

下列数字均对应各自的候选与验收日期。

2026 年 12 月 1 日，调用工作区、多值绑定和 `case-lambda` 分派修复通过了 1,095 个双 VM 共享程序和 24 项工程检查。Rust 1.85 与 1.93 各通过 `std` 2,846 项、`no_std` 2,342 项。制品、仿真和真机各自记录验收结果。

11 月 26 日的源码已迁移当时 JVM 新增的七个续延与异步测试方法，并修复
19 个字节向量参数错误顺序差异。新版 JVM 原始 JUnit 为 1306/1306，正式
Rust 全部原移植登记点为 4236/4236，双 VM 共享程序为 1081/1081。
各配置的验收状态见[运行时变更说明](docs/JVM-RUNTIME-UPDATE-20261126.md)和[实时进度](http://127.0.0.1:8784/PROJECT_TODO.html)。

历史父版本：[编译与检查器预算](docs/COMPILATION-WORKSPACE-BUDGET.md)和
[长参数算术分片](docs/NATIVE-WORK.md)的八文件父源完整4236迁移、1071差分、
24工程、标准追踪及四平台均通过，ARM64实际5541项、MCU完整1089项、安装32项
及同步异步各900秒成功。两项无设备板测仍外部阻塞，42任务中14项已验证。

随后正式合并[宏定义共享与检查器工作区](docs/TRANSFORMER-SHARING.md)七文件：
不可变Transformer使用Arc共享，检查器临时格式化先预留工作/存储、借用查询绑定。
组合r03隔离std2560/no_std2112、格式及双配置全目标Clippy全部通过；公开VM八进程
测量确认128次指定宏场景累计分配请求减少8894832字节。新主源1071差分、24段专项、
宏十组/库九组/宿主十五组及十组双CLI身份通过，完整迁移/24工程和平台仍须收齐，
不能继承父源通过。实时事实以[任务清单](docs/TASKS.md)和
[进度页面](http://127.0.0.1:8784/PROJECT_TODO.html)为准，页面每15秒镜像指定远端快照。

2026-11-26最新：控制快照扩大修复已合并，补齐续延捕获/恢复的工作与取消检查、
动态wind自有handler存储、动态上下文/激活增长前计费，并移除transfer的两份wind
数组克隆。隔离std2524/no_std2076和双配置七回归通过；合并主源4236迁移、1071差分、
29段专项及语法/宏/库/记录/宿主复审成功，24工程继续。[控制状态合同](docs/CONTROL-STATE-BUDGET.md)
列出具体保证与边界。以下批次均保留自身来源，不相加为总体完成率。

2026-11-26最新：宏输出父主源4236迁移、1071差分、24工程全部成功。宏结果复制
预算及局部语法128绑定上限修复经std2517/no_std2069、17+12项双VM边界和双配置
八项永久回归后已合并。统一主源完整回归进行中，任务及限制见[实时任务](docs/TASKS.md)。

2026-11-26当前主源已合并数值循环分片、Reader位置检查、原生回调分片入口保护和
[显式宿主执行域](docs/NATIVE-EXECUTION-DOMAIN.md)。进一步修复宏输出转换的每次
节点计数与深度政策，新增共享反例后的1071/1071差分通过，完整迁移和24工程继续。
宏/库/条件记录因新反例已退回待复验；独立候选继续补齐展开VM完成后的结果复制预算。
父源ARM5447、MCU全共享1087及安装32项通过，分别保留原候选身份；不继承为当前
新源码的完整平台验收。数值暂停合同见[数值工作状态](docs/NATIVE-WORK.md)。以下
各段为历史批次，最新验收及未完成项以任务清单和进度页为准。

2026-11-25当前实现已增加[标准库配置](docs/LIBRARY-PROFILES.md)：`Vm::with_libraries`、
`Engine::with_libraries`及`SchemeExecutor::with_libraries`。四配置76次验证通过，基础库
启动峰值约597KB（比完整库低86.4%），Cortex-M严格1MiB堆十项通过。默认完整兼容矩阵
正在新候选复验，下面端口候选的通过属于历史，不继承给这次语言改动。

当前端口缓冲候选已通过4236个JVM迁移登记点、1068项共享程序差分、23项工程和ARM64完整5269项验证。同步/异步各900秒、三制品双clean、32安装场景及真实框架8项通过。独立[Cortex-M无OS固件](docs/MCU-EMULATION.md)在显式约19MiB堆配置下全部1086项通过，观察栈159468字节、OOM终止及新进程冷启动通过，尚无真机或小RAM验收。详细当前状态以[总任务清单](docs/TASKS.md)及[本机进度页](http://127.0.0.1:8784/PROJECT_TODO.html)为准；全域OOM、长操作暂停、库裁剪和正式发行仍未完成。23工程对应MCU工具更新前的固定快照，语言来源未改，MCU增量已独立验收。

## 项目范围

面向嵌入式设备的 Rust 原生 Scheme 语言实现，可由独立程序或 Parrot Actor 嵌入。只实现语言层，不包含 Android、设备控制或业务服务。

JVM 原版验收使用当前来源配置中的整库快照。历史提交 `3d52ab36`、`b6aed900` 及针对旧源码的 `assert` 和确定性数学补丁保留各自的审查记录。[JVM 补丁](patches/jvm/README.md)

语言核心和 Parrot 适配器分别记录依赖与许可。MCU、RK3576 板测等待设备，跨阶段资源预算、长操作暂停、低内存恢复和正式发行按对应任务继续验收。[许可方案](docs/PARROT-LICENSE.md) · [总任务清单](docs/TASKS.md)

Rust 与 JVM 分仓维护。当前 Java 源码的归档 SHA-256、工作区路径和清单位置见 `compat/current-jvm-source.json`。远端从校验后的归档构建 Java。私有构建依赖沿用 `compat/java-baseline.json` 中固定的摘要。

## 开始使用

本项目目前按用户要求在专用远端执行全部编译与测试。本机只编辑和同步。环境隔离位置、操作入口见 [远端构建说明](docs/REMOTE_BUILD.md)。以下 Cargo 命令均应在远端经 `tools/env-run.sh` 执行，或使用本机的 `tools/remote.sh run` 转发。

```sh
cargo run --offline --bin parrot-scheme-rust -- examples/tail-sum-display.ss
cargo run --offline --bin parrot-scheme-rust -- -e '(+ 9223372036854775807 1)'
cargo run --offline -p parrot-scheme-rust --example embedded_actor
cargo test --offline --workspace
python3 tools/verify.py
```

首次构建需要依赖缓存；联网机器可先运行 `cargo fetch --locked`。本次开发环境已有依赖缓存。`verify.py` 还要求安装 `thumbv7em-none-eabihf`、`wasm32-unknown-unknown`、`aarch64-unknown-linux-musl` 目标。

## 已实现的语言能力

- R6RS 风格 Reader：Unicode 字符、字符串、列表、点尾列表、向量、字节向量、嵌套注释、datum 注释、数值前缀。
- Rust 字节码、闭包、可变词法单元、显式调用帧、proper tail calls、尾位置 `apply`。
- `if/begin/lambda/define/set!`、`let/let*/letrec/letrec*`、named let、内部定义、短路逻辑。
- `cond/case/case-lambda/when/unless`、多值、`let-values/let*-values`、多次调用续延。
- 任意精度精确整数、有理数、二进制 64 位浮点基础运算与混合精度比较。
- 复数、fixnums/flonums/bitwise、固定 Unicode 数据和标准容器，已通过冻结 Java 基线边界测试。
- 基础列表、字符串、向量、字节向量、不可变字面量与可变构造对象。
- 可回收循环对象的追踪式 GC、资源限制、指令分片、取消、显式宿主函数注册。
- 文本与二进制内存端口、转码器及六类回调端口；回调在同一个 VM 中执行，可保留续延与异常动态上下文。
- `no_std + alloc` 核心；默认 `std` 方便桌面和 Linux 使用。
- 卫生宏、syntax-rules、syntax-case、identifier-syntax、语法对象及 quasisyntax。
- library 导出隔离、版本与组合 import、精确整数 phase、共享展开状态及展开中重入 eval。
- dynamic-wind、异常条件、记录、枚举、稳定排序、哈希表和 R5RS 兼容环境。
- 文件系统与标准流能力注入、UTF-8/16/32 转码、流式 Reader 和准确 UTF-8 字节位置。
- Root 句柄、类型化 NativeLibrary 与 HostReference、异步挂起、Fiber、独占线程 Executor。
- 可复用交互会话、REPL、断点、步进、检查器与有界调试快照。
- 编译后字节码控制流验证；取消贯穿读取、展开、编译、验证和运行阶段。

这些能力的验收针对冻结 Java 基线。它不构成对所有 R6RS 程序的数学证明，也不代替 MCU/RK3576 实机测试。源位置推导、不可达代码回收、内存账本、分配失败恢复和硬实时仍有工程边界，见 [架构](docs/ARCHITECTURE.md)。

## Rust 嵌入接口

需要展示已注册宿主函数的工具可依赖扩展 crate `parrot-scheme-host-metadata`。
将用 `HostFunctionSpec::synchronous` 注册的 `NativeLibrary` 传给
`HostMetadata::document(&library)?`，通过 `as_json()` 读取库名、版本和导出签名。
查询生成独立的只读快照，按 JVM 的 UTF-16 码元顺序排列导出名，等待时间以纳秒表示。
包含未声明签名的原生函数时，查询返回 `ErrorKind::State`，整个库仍可按原方式调用。
设备只需读取签名时可直接用语言核心的 `NativeLibrary::declarations()` 和
`Schema::description()`。JSON 依赖由扩展 crate 引入，两者均支持 `no_std + alloc`。

```rust
use parrot_scheme_rust::{Limits, RunState, Vm};

let mut vm = Vm::new(Limits::default())?;
vm.start("(let loop ((n 10000)) (if (= n 0) 42 (loop (- n 1))))")?;
loop {
    match vm.run_slice(128)? {
        RunState::Yielded => { /* 交还宿主调度器，稍后再次调用 */ }
        RunState::Complete(result) => {
            assert_eq!(result.values, vec!["42"]);
            break;
        }
        RunState::Waiting { .. } => { /* 异步能力由宿主回调发布结果，再继续派发 */ }
    }
}
# Ok::<(), parrot_scheme_rust::Error>(())
```

`run_slice(n)` 的额度包含语言派发和 GC 维护块，`Yielded` 可能只推进 GC。
语言指令统计读取 `Statistics.instructions`；需要结果时继续驱动至 `Complete`。
自动及正常完成GC按片调度；错误即时返回，GC由下一次提交或显式维护接续。
新增collect_garbage_slice供宿主分片回收；原try_collect_garbage仍同步驱动，详见
[GC 调度边界](docs/GC-SCHEDULING.md)。

简单同步扩展可用 `Vm::register` 交换拥有所有权的 `Datum`。正式扩展使用具名 `NativeLibrary`、`NativeFunction` 和受限 `NativeContext`；异步函数用 `PendingToken` 发布结果，取消和清理始终在所有者线程执行。`Root` 保存对象身份，`HostType<T>` 封装外部对象。默认std配置提供OsFileSystem，可替换或移除；no_std不默认注入文件系统，设备驱动由宿主注入。同步回调不应阻塞；完整示例在 `crates/scheme/examples/embedded_actor.rs`。

`no_std`需要`alloc`，默认仍初始化完整语言环境。当前64位主机测得启动allocator请求峰值约4.39 MB，不能据此宣称适合小RAM MCU；库裁剪与目标容量验收尚未完成，详见[启动分配基线](docs/STARTUP-MEMORY.md)。

`Engine` 管理至多四个活动 Fiber，`SchemeExecutor` 提供有界提交与独占工作线程。VM 可以转移所有权，Engine/Fiber 不可跨线程操作。跨线程使用 Cancellation、PendingToken 或 ThreadInterrupt。后者是 Rust 明确的协作中断接口，不会自动接收操作系统线程信号。

类型化结果使用`Evaluation.objects`中的Root，允许返回循环数据。`Evaluation.values`是缓存摘要；输出外部文本时使用`Evaluation::printed_values()`，以保留循环数据的打印错误。打印失败不等于求值失败，详见[发布与接口边界](docs/RELEASE.md)。

## Java 差分

```sh
bash tools/env-run.sh python3 tools/compat.py --java-home .env/jdk --full \
  --report docs/evidence/current-jvm-differential-r01.json
```

完整集合包括当前 JVM 的 R6RS JSON 用例和独立回归程序。工具比较输出、最终值列表、异常码和 Scheme 退出状态。原版 JUnit 使用 `tools/run_jvm_review.py --report docs/evidence/<新批次>-original.json` 在远端隔离环境运行。

远端使用项目私有 JDK，以 `--release 11` 编译。差分所用 ICU4J 74.2 与 commons-numbers-complex 1.2 按清单核对；源码、语料及运行依赖使用项目私有目录。

## 文档与证据

- [架构与嵌入设计](docs/ARCHITECTURE.md)
- [数值原语的可暂停状态机](docs/NATIVE-WORK.md)
- [完整执行计划与验收条件](docs/PLAN.md)
- [语言使用与兼容边界](docs/LANGUAGE.md)
- [测试、目标平台和证据说明](docs/TESTING.md)
- `compat/java-baseline.json`：冻结源码、JAR 与各标准库导出清单。
- `docs/evidence/`：真实运行报告，保留失败项，不能用基础集合替代完整兼容门禁。

MCU 交叉编译通过仅说明语言库可编译。还需要板级 allocator、启动代码、链接、内存测量和硬件运行验收。`no_std` 不等于无堆、固定内存或硬实时。
