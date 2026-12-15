# Parrot Scheme Rust 离线源码 SDK

源码包内的中文 R6RS 手册位于 `docs/R6RS-LANGUAGE-REFERENCE.md`。声明索引、标准库用例、多库版本选择和端口示例均可离线查阅。先在包根目录运行 `cargo build --offline --locked --release --workspace`，再执行手册中的多库示例。使用自定义 `CARGO_TARGET_DIR` 时，按实际输出目录替换命令中的 `./target`。

## 0.3.0 开发版调试快照迁移

`DebugSnapshot::globals` 的类型由 `BTreeMap<String, String>` 改为 `DebugBindings`，`DebugFrame::environments` 改为 `Vec<DebugBindings>`。Scheme 代码不受影响。宿主若显式标注旧类型，需要修改签名并重新编译。

`get` 处理可能缺失的键。索引只适用于已知存在的键，缺失时仍会 panic。`keys`、`values`、`iter`、借用和消费式遍历均按键升序。插入请用 `try_insert(key, value)?`，返回原值或 `None`。扩容失败时原表保持不变。构造参数字符串的开销由调用者承担。

`Vm::debug_snapshot` 在捕获不完整时置位 `truncated`。低内存下用 `DebugSnapshot::try_clone()` 复制已捕获的内容，复制失败会返回 `ErrorKind::Resource`，释放内存后可重试。普通 `Clone` 不提供此保证。`Fiber::snapshot()` 复制历史失败记录时同样可以返回资源错误。

```rust
use parrot_scheme_rust::{DebugBindings, Result, Vm};

fn main() -> Result<()> {
    let mut vm = Vm::default();
    vm.eval("(define answer 42)")?;
    vm.start("(+ answer 1)")?;
    let snapshot = vm.debug_snapshot(None);
    let globals: &DebugBindings = &snapshot.globals;
    assert_eq!(globals["answer"], "42");
    assert!(globals.contains_key("answer"));
    assert_eq!(globals.get("missing"), None);
    for frame in &snapshot.frames {
        let locals: &[DebugBindings] = &frame.environments;
        for scope in locals {
            for (name, value) in scope {
                assert_eq!(scope.get(name), Some(value));
            }
        }
    }
    let mut copy = snapshot.try_clone()?;
    copy.globals.clear();
    copy.globals.try_insert("z".into(), "1".into())?;
    copy.globals.try_insert("a".into(), "2".into())?;
    let mut ordered = copy.globals.into_iter();
    assert_eq!(ordered.next().unwrap().0, "a");
    assert_eq!(ordered.next().unwrap().0, "z");
    assert_eq!(ordered.next(), None);
    assert_eq!(globals["answer"], "42");
    Ok(())
}
```

### 低内存时读取错误位置

宿主先读取 `Error::span`。如果完整位置不可用，再读取 `Error::offset`，它是从 0 开始的 UTF-8 字节偏移。执行期间若诊断分配失败，VM 优先保留错误自带的偏移，缺少偏移时从当前指令读取。没有可用指令位置时可能两者都为空。错误正文和调试快照也可能缺失，请按 `Error::kind` 识别错误。

例如，执行 `(+ 1 (car #t))` 时，类型错误指向字节 5。即使分配错误正文或保存完整位置失败，宿主仍可用这个偏移标出调用的开头。

### 读取 Fiber 清理错误

低内存宿主可以调用 `fiber.try_cleanup_failures()?` 取得清理错误列表。复制失败返回 `ErrorKind::Resource`，释放内存后可以重试，原始记录与原因句柄保持不变。调度期间无法借用执行状态时返回 `ErrorKind::State`。原有的 `cleanup_failures()` 仍返回普通向量，复制时需要足够内存。

交互会话打开文件时，如果在文件关联、缓冲模式设置或转码期间出错或取消，VM 会尝试关闭本次尚未交付的文件句柄。此前已打开的文件仍由调用方正常关闭。关闭句柄不会撤销文件系统已经完成的创建或截断。

### 文件打开前的内存预留

VM 在调用文件系统打开方法前，先为句柄表和返回值预留空间。内建文件系统还会预留系统文件对象的存储。上述预留失败时返回资源错误，已有文件的内容保持不变，新文件也不会创建。

这项保证只覆盖打开之前的预留。自定义 `FileSystem::open` 需要自行处理分配和副作用。若宿主需要原子替换，请先写入同一文件系统上的临时文件，完成写入并检查关闭结果后，再按平台规则替换目标文件。

### 工作目录和错误消息

在内建文件系统上，VM 为相对文件名和工作目录预留拼接空间。预留失败会返回资源错误。调用 `delete-file` 时也会先准备返回值，避免因返回值申请失败而在删除成功后报错。

系统错误正文采用错误类别和系统编号，例如 `entity not found (os error 2)`。正文申请失败时可以为空。Scheme 代码应检查文件条件，Rust 宿主应检查 `FileError.kind`，请勿依赖本地化消息。直接调用 `FileSystem` 时仍使用 `FileResult`，路径存储失败归入 `FileErrorKind::Filename`。

Linux 内建后端在调用系统前把文件名转换为以零结尾的字节串。短于 256 字节的路径使用 256 字节缓冲区，更长的路径使用 `PATH_MAX` 字节缓冲区。完整文件名需包含工作目录和分隔符，另留一个字节给结尾的零。长度超限由文件接口报告错误。Linux 以外的平台仍使用各自的标准库路径转换。

在本次 Linux x86-64 优化构建中，路径转换函数的最大栈帧约为 440 字节（短路径）和 4280 字节（长路径）。该数值仅包括函数入口保存的寄存器与局部栈空间。线程栈还需覆盖宿主和 VM 调用链。具体值随目标、工具链和优化设置变化。无默认特性的核心不编译这段 Linux 文件后端。自定义文件系统需自行管理路径分配和栈预算。

## 从 0.2 迁移源码位置句柄

0.3.0 将 `SourceSpan::source` 改为 `Option<SourceRevision>`，`SourceText::identity()` 返回 `&SourceRevision`。读取名称、摘要、行和切片的代码可继续使用原表达式。显式声明 `Arc<SourceIdentity>` 的宿主改用 `SourceRevision`，构造修订时用 `SourceRevision::try_new(identity)?` 处理内存不足。

`Execution::request_pause` 和 `HostExecution::request_pause` 现在返回 `triomphe::Arc<ExecutionPause>`。暂停回执控制块的发布可以返回 `Resource`，不会在内存拒绝时由 `std::sync::Arc::new` 终止进程。宿主若通过通道或结构体保存回执，应把类型从 `std::sync::Arc<ExecutionPause>` 改为 `triomphe::Arc<ExecutionPause>`，`clone`、`ptr_eq`、`await_paused` 和 `resume` 的使用方式不变。

```rust
use parrot_scheme_rust::{DatumReader, Limits, Result, SourceRevision};

fn read_span() -> Result<()> {
    let mut reader = DatumReader::from_utf8("example.ss", b"42", Limits::default())?;
    let datum = reader.read_next()?.unwrap();
    let revision = reader.source().identity().clone();
    assert!(SourceRevision::ptr_eq(&revision, datum.span.source.as_ref().unwrap()));
    drop(reader);
    assert_eq!(revision.slice(&datum.span)?, "42");
    Ok(())
}
```

`SourceRevision::ptr_eq` 判断两个句柄是否共享同一个修订对象。`==` 按源码名称和内容摘要比较，相同文本读入两次也可相等。使用 `revision.strong_count()` 获取当前强引用数。并发持有者可以随时改变该值。

## 文件系统与线程中断句柄迁移

`EngineConfig.filesystem` 现在保存 `Option<FileSystemHandle>`。原宿主驱动使用 `Some(driver_arc.into())`，转换和句柄克隆均不分配。`Vm::set_filesystem` 仍接受 `Option<Arc<dyn FileSystem>>`；`OsFileSystem::in_directory` 返回的内建句柄通过 `Vm::set_filesystem_handle` 传入，传入 `None` 撤销文件能力。

需要内存失败恢复的宿主应先用 `EngineConfig::try_default()` 创建配置。已知绝对基准目录时，用 `with_working_directory_from(base, relative)` 或 `OsFileSystem::in_directory_from(base, relative)`：路径存储与共享块拒绝会返回 `io::ErrorKind::OutOfMemory`，不查询进程 CWD。兼容的相对路径入口仍使用标准库 `current_dir`，不承诺其内部系统分配可恢复。

首次取得当前线程中断句柄使用 `ThreadInterrupt::try_current()`，独立句柄使用 `try_new()`，它们将共享状态申请失败返回为 `Resource`。旧 `current()` 和 `Default` 保留为可能 panic 的兼容入口。未导出句柄时，VM 查询及记录线程中断不需要堆空间。

## 每个 VM 的堆上限

当前 `Limits::default()` 允许最多 1,100,000 个 Scheme 堆对象、512 MiB 的堆计量字节。先前默认值分别为 1,000,000 和 256 MiB。增加上限是为了让默认 VM 能在同一次求值中保存百万元素向量、由它生成的正规表及异常处理器，达到 JVM 的语言边界。VM 按需分配。两个数值都不能用来估算进程 RSS 或板上实际可用内存。

板级宿主可在 `Vm::new(Limits { .. })` 中显式配置 `heap_objects` 和 `heap_bytes`。宿主配额耗尽时，求值返回 `ErrorKind::Resource`。宿主配额充足时，将超过 1,048,576 个元素的正规表物化为向量会触发 Scheme 可用 `guard` 捕获的 `&implementation-restriction`。该表仍可用于 `length` 和 `list?`。[上游原样程序的双端结果](evidence/jvm-intrinsic-limits-7edc610-r01-after.json)

## 精确数和读取预算

VM 使用宿主的累计分配额度计算单个精确数的位数上限，最多接受 2,147,483,640 位。宿主可以用 Limits::number_bits 再设置更低的上限，例如 65,536。分配额度和运算额度分别计量。精确位移会在产生结果前预留工作量及存储，超过运行额度时返回资源错误。普通标识符最多 65,536 个 UTF-16 单元，数字词元最多 1,048,576 个单元，源文件和端口还须满足配置的字节上限。

独立 DatumReader 的 read_next 按单个 datum 计量，read_all 的多项输入共享本次读取额度。使用 with_resources 创建的读取器在连续调用间累计计量。在 VM 的输入端口读取数字时使用当前求值的资源账本。

## 从解包目录复建

在具有 Python 3、锁定 Rust 工具链及本机链接器的机器上，从解包目录运行以下命令。第二个参数指向从同版 Linux 安装包解出的可执行文件；省略 `--published-cli` 可单独运行源码复建。

```sh
python3 rebuild.py ../scheme-build --published-cli ../release/bin/parrot-scheme-rust
```

脚本在新的输出目录中建立空 Cargo 缓存及目标目录，逐文件核验 SDK，离线编译并执行完整 std 与核心加宿主元数据的 no_std 回归。制包时从锁定的 Cargo 元数据记录依赖来源目录。复建时将解包目录、vendor 和编译输出映射到发布构建使用的逻辑路径。解包和输出路径均可包含空格。尾递归示例依次输出 `Hello World` 和 `5000050000`。输出目录中的 `rebuild.json` 记录各命令、退出码、日志摘要和重建 CLI 的 SHA-256。提供 `--published-cli` 时，脚本还记录发布摘要和 `byte_identical`。摘要不同会返回失败。字节对照使用与发布方一致的目标、工具链、链接器和编译选项。

## 从 0.1 升级到 0.2

0.2.0 更改了 Rust 宿主诊断接口。`Error::cause` 的类型为 `Option<ErrorCause>`。Scheme 源程序可以直接复用。宿主读取原因时仍可使用 `as_ref()`、`downcast_ref::<T>()` 和标准错误的 `source()`。比较两个错误句柄的身份时，将 `Arc::ptr_eq(a, b)` 改为 `ErrorCause::ptr_eq(a, b)`。

宿主已经持有共享错误时，用 `error.cause = ErrorCause::from_shared(cause)`；该函数返回 `Option<ErrorCause>`，分配失败时为 `None`。`try_from_shared` 作为同义的显式可失败名称保留。持有装箱错误时，用 `error.set_boxed_cause(cause)`。内存紧张时，具体原因可能为 `None`，调用者应先读取 `error.kind`。正常关闭、重复关闭和错误后的会话复用沿用现有接口。

归档包含语言核心、命令行、宿主元数据扩展、Scheme 示例、锁定的 Cargo 依赖源码和许可材料。解包后在 `parrot-scheme-sdk` 目录运行以下命令。构建机需要预装 Rust 工具链、相应目标和系统链接器。锁定的依赖从包内 `vendor` 目录读取。

```sh
cargo build --locked --offline --release --workspace
cargo run --locked --offline -p parrot-scheme-rust-cli --bin parrot-scheme-rust -- -e '(+ 40 2)'
cargo test --locked --offline -p parrot-scheme-host-metadata --no-default-features
```

设备程序通过路径依赖引入 `crates/scheme`。关闭默认特性得到 `no_std + alloc` 配置，设备固件负责提供分配器。只需读取注册声明时，使用 `NativeLibrary::declarations()`。需要与 JVM 工具交换 JSON 文档时，引入 `crates/host-metadata`，调用 `HostMetadata::document(&library)?.as_json()`。

在包外创建宿主程序时，两个依赖均可通过解包后的本地路径引用。Cargo 从当前工作目录查找配置，因此在宿主目录运行时要显式指定包内配置。

```sh
cargo --config /绝对路径/parrot-scheme-sdk/.cargo/config.toml build --offline
```

源码仓库中的外部宿主使用同一套公开数值类型。在宿主工作区运行 `cargo --config /绝对路径/parrot-scheme-rust/.cargo/scheme-dependencies.toml build`，让宿主、Scheme 和 `num-rational` 统一解析到项目随附的 `num-bigint 0.4.8`。仓库自带的语言、Parrot 和 MCU 工作区已在各自清单中声明这项依赖。分配失败时，多字长整数复制会返回 Scheme 资源错误。锁定的上游摘要和修订来源位于 `third_party/num-bigint-origin.json`。

工具链版本在 `rust-toolchain.toml`，依赖版本在 `Cargo.lock`，SPDX 清单在 `licenses/sbom.spdx.json`。SDK 只携带语言工作区的依赖。Parrot 框架适配和真实板卡验收分别记录在项目进度页。

## 设置每个 VM 的原生行尾

在支持宿主行尾的源码版本中，Windows 默认使用 CRLF，Linux 和裸机默认使用 LF。宿主可通过 `Vm::with_host_line_separator(limits, libraries, domain, separator)` 在创建 VM 时显式指定行尾。Engine 及其交互会话从配置的 `HostIo::line_separator()` 获取该值。运行时、过程式宏、原生文本端口和省略行尾参数的 `make-transcoder` 使用同一个设置。显式指定的 `(eol-style ...)` 始终优先。

行尾可取 LF、CR、CRLF、NEL、CR+NEL 或 Unicode 行分隔符 U+2028，空值和未知字符串回退到 LF。CLI 通过环境变量 `PARROT_SCHEME_LINE_SEPARATOR` 接受实际字符。在 Bash 或 Zsh 中可以用 `PARROT_SCHEME_LINE_SEPARATOR=$'\r\n' parrot-scheme-rust script.ss` 模拟 CRLF。Java 参考运行时的对应参数是 `-Dline.separator`。Linux 上的协议程序如需固定输出行尾，可直接构造使用显式行尾的转码器。

## 设置每个 Engine 的文件工作目录

启用默认 `std` 功能后，宿主可在创建 Engine 时指定相对文件名的起点。下面的程序接收一个目录参数并查询该目录中的 `input` 文件。两个 Engine 可以为同一段 Scheme 程序指定不同目录。

```rust
use parrot_scheme_rust::{Engine, EngineConfig};

fn main() {
    let directory = std::env::args_os().nth(1).expect("需要目录参数");
    let config = EngineConfig::default()
        .with_working_directory(directory)
        .expect("无法解析工作目录");
    let mut engine = Engine::new(config);
    let result = engine.evaluate("(import (rnrs)) (file-exists? \"input\")").unwrap();
    println!("{}", result.values[0]);
}
```

目录配置同时作用于普通求值、`eval` 和宏展开。绝对文件名仍直接访问宿主路径，`..` 和符号链接遵循操作系统的查找规则。工作目录设置不会切换进程当前目录。直接嵌入 `Vm` 时，可将 `OsFileSystem::in_directory(path)?` 返回的后端传给 `vm.set_filesystem_handle(Some(backend))`。

## 运行共享 Scheme 示例

### 在宿主线程上分片编译

`Submission::start_cooperatively` 返回一个 future。宿主可在本线程的异步执行器中等待它，也可以把它固定在内存中，每次调度时轮询一次。读取源码、遍历编译输入、展开顶层语法和生成顶层表单指令都能让出。下例使用 64 步作为每批预算。

```rust
use core::num::NonZeroUsize;
use parrot_scheme_rust::{Result, Vm};

async fn start_script(vm: &mut Vm, source: &str) -> Result<()> {
    let steps = NonZeroUsize::new(64).unwrap();
    vm.prepare_named("control.ss", source)?
        .start_cooperatively(steps)
        .await
}
```

当 future 返回 `Ok(())` 时，字节码已安装到 VM。此时用 `Vm::run_slice` 驱动运行。未来需要取消时，可在启动前通过 `Vm::set_cancellation` 设置令牌，取消后继续轮询以取得错误。宿主也可直接丢弃 future，独立程序会关闭展开阶段取得的端口。已发生的展开输出和已计入的资源费用会保留。

宿主可按步骤数轮询字节码验证与安装。放弃或取消尚未完成的安装时，VM 会撤回本次已写入的代码槽和库入口。单个宏转换、嵌套表达式、复杂指令和大型数据的销毁仍可能在一次轮询内完成，设备上的最长耗时须实测。

### 在宿主线程上分片读取脚本

`Vm::prepare_named` 接受源码并同步建立位置索引。返回的 `Submission` 独占借用这个 VM。每次 `read_slice` 在所有顶层表达式间共享本次解析步数。返回 `Pending` 时，宿主可以处理其他工作，再在原线程继续。读完后调用 `start` 同步展开、编译，再用 `Vm::run_slice` 执行。下面的例子用一个解析步演示让出。

```rust
use core::num::NonZeroUsize;
use parrot_scheme_rust::{RunState, Vm};

fn main() {
    let mut vm = Vm::default();
    let mut submission = vm.prepare_named("batch.ss", "(+ 40 2)").unwrap();
    let mut yields = 0;
    while submission.read_slice(NonZeroUsize::MIN).unwrap().is_pending() {
        yields += 1;
    }
    assert!(yields > 0);
    submission.start().unwrap();
    loop {
        if let RunState::Complete(result) = vm.run_slice(8).unwrap() {
            assert_eq!(result.values, ["42"]);
            break;
        }
    }
}
```

在启动前丢弃提交，会释放已读表达式。要响应外部取消，可在准备前用 `Vm::set_cancellation` 注入令牌；该令牌在读取和启动时生效。读取和复制容器位置值共享本片步数，每复制一个子节点消耗一步。恢复会沿用已复制的元素和累计资源额度。词法扫描、单个标量值复制、编译与释放仍可能产生同步耗时，实际时延取决于输入和设备。

当前开发树提供 `Submission::discard_slice`。宿主决定放弃提交，或 `read_slice` 已返回错误时，可在同一线程分次释放解析工作区。第一次调用即终止这次提交。返回 `Pending` 时保留句柄，到下一次调度再调用。返回 `Ready(())` 后丢弃句柄，即可重用 VM。未启动的顶层表达式不会产生副作用。

```rust
use std::num::NonZeroUsize;
use std::task::Poll;
use parrot_scheme_rust::Submission;

fn retire_on_tick(submission: &mut Submission<'_>) -> Poll<()> {
    submission.discard_slice(NonZeroUsize::new(64).unwrap())
}
```

步数计量按释放的语法节点和解析帧计算。找下一个叶子的成本还取决于树深度，回收一块内存的时间取决于目标分配器。直接 `drop(submission)` 会在调用线程同步释放剩余数据。Linux 的单片测量、目标板时延和完整回收耗时应分别记录。

### 在宿主线程上分片读取流式输入

串口、文件或其它按字符交付数据的输入可以实现 `DatumInput`。在宿主调度器中保存同一个 `StreamDatumReader`，每次轮到它时调用一次 `read_slice`。下面的函数每次提供 32 个解析步骤。

```rust
use core::{num::NonZeroUsize, task::Poll};
use parrot_scheme_rust::{DatumInput, LocatedDatum, Result, StreamDatumReader};

fn read_on_tick<I: DatumInput>(
    reader: &mut StreamDatumReader<I>,
) -> Result<Poll<Option<LocatedDatum>>> {
    reader.read_slice(NonZeroUsize::new(32).unwrap())
}
```

收到 `Pending` 时把控制权交还宿主。下次调用会继续处理当前 datum，并沿用它的资源账本。`Ready(Some(form))` 包含读出的值和各子项的源位置，`Ready(None)` 表示到达输入末尾。需要同步读完当前 datum 时可以调用 `read_next()`。

宽列表和向量可以在搬移过程中暂停，搬移期间新旧缓冲区同时占用堆。按步数推进适合有调度时延要求的宿主。堆空间紧张并允许阻塞读取时可直接使用同步入口。输入回调、系统分配和释放都在调用线程执行，实际耗时取决于设备和输入实现。

### 运行包内示例

在 SDK 根目录构建 release CLI 后，运行 `python3 examples/check.py` 即可验证 12 个场景，包括尾调用、宏展开期读文件和多库账本。使用独立输出目录构建时，通过环境变量 `PARROT_SCHEME_CLI` 指定可执行文件路径。

在解包目录执行以下命令。相同的 Scheme 文件也可以直接作为 JVM CLI 的参数运行。

```sh
target/release/parrot-scheme-rust examples/language-foundation.ss
target/release/parrot-scheme-rust --library examples/libraries/counter.sls examples/library-records.ss
target/release/parrot-scheme-rust examples/tail-sum.scm
target/release/parrot-scheme-rust examples/tail-sum-display.ss
target/release/parrot-scheme-rust examples/closure-and-values.ss
target/release/parrot-scheme-rust examples/small/hygienic-macro.ss
target/release/parrot-scheme-rust examples/medium/word-count.ss
target/release/parrot-scheme-rust --library examples/large/runge-kutta/runge-kutta.sls examples/large/runge-kutta/main.ss
target/release/parrot-scheme-rust --repl --no-prompt
```

库示例的两行输出为 `(1 2 2)` 和 `(limit 2)`，展示库状态、记录、卫生宏和条件处理。两个尾递归程序都算出 `5000050000`。闭包与多值示例返回 `(41 42)`。

`examples/medium/include/main.ss` 从工作目录读取两个辅助文件。在 `examples/medium/include` 中运行 `../../../target/release/parrot-scheme-rust main.ss`，结果为 `50`。账本程序位于 `examples/large/ledger`，在该目录运行 `../../../target/release/parrot-scheme-rust --library demo/entry.sls --library demo/ledger.sls main.ss` 会读取随包的 `entries.dat`；在命令末尾附上文件路径可改为读取自己的数据。

在上述 REPL 输入 `:load examples/repl-debug.ss`，再输入
`(list (add-ten 32) (add-one 41) effects)`，结果为 `(42 42 1)`。输入 `:quit` 退出。

## 在指定 Fiber 上调用宿主函数

下面是一个依赖 `parrot-scheme-rust` 并启用默认 `std` 功能的完整 Rust 程序。宿主注册一个纯函数，给一个 Fiber 授予一次调用额度。运行结果为 42，调用后余额为零。

```rust
use parrot_scheme_rust::host_contract::{Declaration, Effect, HostFunctionSpec, Kind, Schema, ThreadPolicy};
use parrot_scheme_rust::host_registry::{HostAuthority, HostIdentity, HostRegistry};
use parrot_scheme_rust::{Clock, Engine, EngineConfig, FiberState, NativeLibrary, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Monotonic(Instant);
impl Clock for Monotonic {
    fn now(&self) -> u64 { self.0.elapsed().as_nanos() as u64 }
}

fn main() -> Result<()> {
    let owner = std::thread::current().id();
    let registry = HostRegistry::new(move || std::thread::current().id() == owner);
    let spec = HostFunctionSpec::new(Declaration {
        capability: "math.answer".into(),
        effect: Effect::Pure,
        thread: ThreadPolicy::Owner,
        minimum_arguments: 0,
        arguments: vec![],
        results: vec![Schema::new(Kind::ExactInteger, 64)?],
        cost_units: 1,
        maximum_wait: Duration::ZERO,
    })?;
    let answer = registry.synchronous(spec, |call, cx, _| {
        assert_eq!(call.trace.as_ref(), "example");
        Ok(vec![cx.integer(42)?])
    })?;
    let library = NativeLibrary::new("demo math", vec![1], BTreeMap::from([("answer".into(), answer)]))?;
    let mut engine = Engine::new(EngineConfig { native_libraries: vec![library], ..Default::default() });
    let task = HostIdentity::new(&engine, "job".into(), "first".into(), 1)?;
    let grant = HostAuthority::new(task, "example".into(), BTreeSet::from(["math.answer".into()]),
        1, Duration::from_secs(60), Arc::new(Monotonic(Instant::now())))?;
    let fiber = engine.start_named("demo.ss", "(import (rnrs) (demo math)) (answer)")?;
    let binding = registry.bind(&fiber, grant.clone())?;
    while fiber.run_slice(128)? == FiberState::Ready {}
    let result = fiber.result()?;
    assert_eq!(result.values, ["42"]);
    assert_eq!(grant.remaining_units(), 0);
    println!("{}", result.values[0]);
    binding.close();
    Ok(())
}
```

`Binding` 的作用域覆盖 Fiber 执行。提前关闭后，该 Fiber 的后续注册表调用会得到 `host-permission`。
共用授权的其他绑定仍可以调用。使用 `grant.revoke()` 可以阻止同一授权上的后续同步调用。
设备读取等有副作用的函数使用 `OwnerNonMain`，注册方提供主线程检测函数。

## 宿主执行器与异步完成

包内的 `crates/scheme/tests/registry_executor.rs` 包含可直接运行的执行器示例。
其中 `cancelling_one_bound_execution_preserves_its_sibling` 提交两个 Scheme
任务。两个任务分别进入等待状态后，示例取消第一个，再由另一个工作线程可持有的
`HostSuspension` 发布第二个结果。第二个任务返回字符串 `"sibling"`，两个资源
和两个执行作用域均各自回收一次。

`crates/scheme/tests/command_authority.rs` 展示了同一个 Fiber 执行多个命令的
注册方式。宿主调用 `enroll_scoped` 安装选择器，在所有者线程用 `scope.bind`
创建命令绑定。需要继续选择的绑定用 `Arc<Binding>` 保存。示例中第一个命令
拥有一次调用额度，第二个命令拥有两次。切换两次后，Scheme 返回
`("first" "second" exhausted)`，第二个命令仍有一次额度可用。

从解包后的 SDK 根目录运行这两个测试程序。

```sh
cargo test --offline --locked -p parrot-scheme-rust --test registry_executor --test command_authority
```

## 暂停与恢复执行

启用 `std` 的宿主可以在调度线程以外，通过 `Execution::request_pause` 或
`HostExecution::request_pause` 暂停一项提交。下面的函数至多等待 100 毫秒。
收到确认时，调用方可以在恢复前观察自己的宿主状态。超时时也调用
`resume()` 撤回请求，防止任务稍后停在安全点。

```rust
use parrot_scheme_rust::{Execution, Result};
use std::time::Duration;

fn inspect_at_pause(task: &Execution, observe: impl FnOnce()) -> Result<bool> {
    let pause = task.request_pause()?;
    let confirmed = pause.await_paused(Duration::from_millis(100))?;
    if confirmed {
        observe();
    }
    pause.resume();
    Ok(confirmed)
}
```

排队中的提交可以立即确认，其后的可运行提交仍可被调度。活动任务在当前分片或同步宿主调用结束后检查请求。
已挂起的异步操作先完成、超时或取消，并在所有者线程上清理。执行器随后确认暂停，或发布终止结果。
已获确认的活动任务保留执行槽、语言状态和已注册的宿主作用域。配置一个运行槽时，它会占住该槽直到恢复或终止。

重复请求返回同一个 `Arc<ExecutionPause>`。一次成功的 `resume()` 使该回执失效。后续暂停有自己的回执。
取消、关闭和执行完成也会使回执失效并唤醒等待者。等待失效的回执返回 `Ok(false)`。
在执行器所有者线程上等待会返回状态错误。通过普通 `wait()` 可取得执行结果或终止原因。

## 宿主分片执行超大精确角度

运行中的 VM 对宽精确角度按大整数运算进度让出。使用 run_slice 的宿主可在两片之间取消或执行其他工作，角度约简由同一线程在下次派发时恢复。该路径覆盖实数 sin、cos、tan、make-polar 及涉及精确复数角度的三角运算和 exp。独立 datum 读取器仍以同步方式返回结果。具体时延取决于输入、处理器、分配器和宿主调度。[测量记录](progress/evidence/jvm-wide-angle-625bafa-r01-slice-prototype/report.json)


## 只计算源码摘要

`SourceIdentity::try_text_digest(text: &str) -> Result<String>` 对原始 UTF-8 字节计算小写 SHA-256，不复制或持有整份原文；换行、空白和注释均参与摘要。结果字符串申请失败时返回 `Resource`，诊断正文在持续内存拒绝下可为空。需要完整名称、内容和切片关系的调用方继续使用源码修订接口。该方法可用于 `std` 和 `no_std`。

CLI 静态文档只需要摘要的初始化阶段使用此接口，随后仍由 Reader 建立位置和语法树。摘要或初始化取消令牌失败时，返回保存原文、URI、版本和 `resource` 诊断的文档；若摘要尚未生成，摘要字段为空，但不会标记为无效编码。诊断所需存储在这些故障点之前准备。文档初始字段、索引与一般诊断的全部内存申请不在这项局部保证内。

## 取消信号与托管资源交接

需要内存失败恢复时，用 `Cancellation::try_new()?` 创建取消令牌。在普通线程调用 `token.signal_handle()` 得到 `CancellationSignal`；首次导出、克隆和 `request()` 均复用已有控制块，不申请堆空间。操作系统信号回调只借用已创建的句柄调用 `request()`，其实现仅做一次原子位写。不要在信号回调里调用会通知监听器的 `cancel()`，也不要在回调里创建或销毁句柄。

`signal_handle()` 会通知已订阅的 std 等待者，从此采用最长 10ms 的检查间隔；这是等待策略，不是包含系统调度在内的最坏响应时间保证。裸机宿主继续在自己的运行片之间检查取消。REPL 的 SIGINT 已使用这个句柄；平台信号注册库自身的分配不属于 VM 可失败存储保证。

兼容的 `shared_flag()` 仍返回同一个标准 `Arc<AtomicBool>`。`Default` 和已有外部标志的导出不再分配，但 `Default` 初始化本身有两次不可失败申请；`try_new()` 令牌首次调用 `shared_flag()` 还有一次不可失败申请。这三处在内存拒绝时可能终止进程。新信号来源与外部布尔标志互相独立：清空外部布尔值不能抹掉信号请求，总状态应读取 `is_cancelled()`。仅 VM 所有者在新提交边界清除请求；在运行中不支持外部清除。直接令牌取消沿用执行器原来的 `Failure(Cancelled)` 结果；任务级 `Execution::cancel()` 保留自己的结果映射。

`BindingScope::try_into_managed()` 应在资源所有者线程上调用。它在移动作用域之前预留共享槽；共享槽或任一回调发布失败时，先关闭本作用域的绑定，再恰好一次调用工厂 `retire`，并合并清理错误。关闭绑定不会撤销其它绑定可能共享的整份宿主授权。持续内存拒绝时诊断可能无法保留全部次要错误，主错误类别和资源清理仍保留。

`HostExecution::submit_managed()` 在调用宿主 `open` 前预留最终退休回调；成功打开后只向已存在的槽位转交回调。通用 `ManagedScope::try_new` 仅负责装箱，无法代替用户定义资源的回滚，调用者仍须处理构造失败和部分打开。已弃用的 `BindingScope::into_managed()` 转调可失败实现，但其签名不能返回错误，失败仍可能 panic；新调用方应使用 `try_into_managed()`。

## 0.3.0 候选的共享身份与授权迁移

`HostIdentity::new/for_execution`、`HostAuthority::new/with_admission_guard` 返回 `SharedHandle<T>`；绑定与授权参数也使用它。`Invocation.identity` 使用 `SharedHandle<HostIdentity>`，`Invocation.trace` 使用 `triomphe::Arc<String>`。这是 Rust 宿主的源码接口变更，Scheme 语法、调用结果和授权规则不变。显式类型从 `Arc<HostIdentity/HostAuthority>` 改成 `SharedHandle<...>`；`Weak<HostAuthority>` 改成 `WeakHandle<HostAuthority>`，指针比较与降级分别用 `SharedHandle::ptr_eq`、`SharedHandle::downgrade`。读取 trace 可用 `as_str()`，克隆仍共享同一字符串。外部驱动、时钟和绑定本身使用的标准 Arc 不需改动。

`SharedHandle::try_new(value)?` 分别为载荷和弱控制状态申请两块存储，任何一步拒绝都释放已取得的资源并返回 Resource。强句柄占两个指针宽度，弱句柄占一个；控制状态含逻辑计数、互斥锁和一个载荷引用，实际堆大小与目标和 T 的对齐有关。强克隆只增加原子计数，不锁定；弱升级短暂锁定该实例控制状态。克隆、降级、升级不申请堆空间。它没有跨 VM 的全局锁，也不是无锁算法。

最后一个强句柄撤销升级权限后清空控制状态中的载荷引用，释放锁后才允许载荷析构。载荷包含自己的弱句柄、析构重入或 panic 时，弱句柄仍不能复活它。仍存在的弱句柄只保留控制状态，最终弱句柄释放时释放该控制状态。`strong_count` 只适合观察，不能用于并发决策；强引用自环仍需宿主自行避免。

本修复覆盖身份、授权、Fiber 登记和执行器内部控制的共享发布。平台线程创建、宿主提供的分配及其它旧兼容入口不因此获得全域内存失败恢复保证。

## 异步输出字节与静态来源名称

`AsyncByteChannel::write` 的参数从标准 `Arc<[u8]>` 改为 `IoBytes`。驱动改动显式参数类型后，仍可使用 `len()`、下标、`as_ref()` 和 `clone()`。驱动需要另行构造字节时用 `IoBytes::try_from_slice(bytes)?`；它一次可失败申请同时保存引用计数、长度和内容，克隆不分配，驱动可跨线程保留数据。`IoBytes::ptr_eq` 判断是否共享同一存储。字节不可变，不借用 VM 堆，也不公开依赖库的内部表示。

VM 在发布异步操作前建立输出字节；申请拒绝返回 Resource，不调用驱动。宿主应继续遵守完成回调、取消和关闭合同。驱动自行复制数据或申请队列的失败策略仍由驱动负责。

`SourceName::from_static` 和 `SourceSpan::synthetic_static` 接受 `&'static str`，构造与克隆均零申请。VM 的 `<input-port>`、`<generated>`、`<synthetic>` 位置已使用静态名称。动态来源继续通过可失败 Reader 入口读入。旧 `SourceName::from(String/str/Box)`、`SourceIdentity::text`、`SourceText::new` 和 `SourceSpan::synthetic` 仍是不可失败签名的兼容入口，可能分配或 panic，不能当作 OOM 恢复接口。仅需要摘要时使用 `SourceIdentity::try_text_digest`；CLI 声明目录也使用该接口，不再构造整份源码身份。
