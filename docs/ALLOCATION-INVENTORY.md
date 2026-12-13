# 语言核心的分配入口与恢复验证

本次索引对应低内存修复 SDK，SHA-256 为 `af20790df1512be35b105fd4b6d2cc4135b815a8873a0fc396bca794ada21120`。远端从归档解包，使用固定 Rust 1.93.0，分别编译默认配置和关闭默认特性的语言核心。索引保留文件、行列、函数、调用目标、分类和配置。重复出现在两种配置的记录各自保留。[原始索引](evidence/allocation-inventory-20261203-r02-calls.jsonl.gz) · [候选身份、类别计数和 12 个定位检查](evidence/allocation-inventory-20261203-r02.json)

| 配置 | 有调用记录的文件 | 调用记录 | 装箱或共享对象 | 间接装箱 | 可失败预留或构造 | 容器增长候选 | 迭代器收集 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| std | 103 | 30,733 | 136 | 11 | 179 | 705 | 80 |
| no_std | 91 | 27,756 | 87 | 11 | 166 | 682 | 77 |

记录的单位是 MIR 中带核心源码位置、赋值结果和参数列表的调用。容器已有容量时，增长操作可以完全不申请；`clone` 的代价取决于值的实际类型。编译器生成的调用可能共享同一源码位置。原件保留“其他调用”，供继续追查包装函数、间接调用以及依赖内部的大整数和共享对象分配。该索引不能独立证明分配次数或错误恢复。

在指定远端项目根目录，可用下面的命令查看某个源文件对应的调用及准确位置。替换文件名或类别即可检查其他入口。

```sh
gzip -cd docs/evidence/allocation-inventory-20261203-r02-calls.jsonl.gz |
  jq -c 'select(.profile == "std" and (.file | endswith("/number.rs")) and .category == "装箱或共享对象") | {line,column,callee}'
```

## 已复核的位置

以下行号对应冻结的 SDK。开发树调整行号后仍可用函数名和索引中的源码摘要定位。

| 入口 | 失败可能影响的状态 | 同输入验证或下一项 |
| --- | --- | --- |
| `numeric.rs:110`，`collect_operands` | 部分转换的操作数及目标绑定 | 已发布 SDK 的三条变长路径分别在三次扩容边界拒绝分配，单次、持续拒绝与同 VM 重试已过。[包外报告](evidence/numeric-operands-20261203-r01-outside.json) |
| `numeric.rs:124`，`run_work` 中的暂停状态 | 当前原语是否能在出错后释放暂停状态，旧绑定能否保留 | 同一归档包外检查真实分配拒绝、GC 及再次执行。[包外报告](evidence/numeric-operands-20261203-r01-outside.json) |
| `complex.rs:1024`，`complex::call` | 两个固定参数被收集到可扩容向量，失败发生在结果写入前 | 旧版 256 字节拒绝使进程终止。开发版按原顺序取固定参数，定向测试核对该容量的请求消失。[旧版反例](evidence/complex-storage-20261203-r01-before.json) |
| `number.rs:629`，`Number::rectangular` | 首次装箱和结果经过 `bounded` 时的再次装箱，在 `set!` 完成前都可失败 | 旧版两次 128 字节申请各有单次及持续拒绝反例。开发版两配置均检查返回 Resource、原绑定、GC 和原 VM 重试。[源码复验证据](evidence/complex-storage-20261203-r01-fixed.json) |
| `number.rs:647`，`Number::negated`；`runtime_costs.rs:102`，`copy_number` | 复数复制或取负内部仍可能装箱，精确分量还会复制大整数 | 取负已在当前源码 std/no_std 逐申请拒绝实数与复数 2/2 通过；原位符号翻转不产生不可失败分配。`copy_number` 已由未捕获快照、宽整数复制定点回归覆盖，其他调用点及大整数内部依赖仍需继续逐点核对。[取负报告](evidence/current-source-20261211-r03-negation/report.json) · [构造与复制报告](evidence/current-source-20261211-r02-allocation-focused/report.json) |
| `vm.rs:1190`，`Vm::register` | 冻结版先修改名称绑定再装箱和扩容，新增或替换回调时均可能终止 | 当前源码 std/no_std 已覆盖空表、唯一快照和共享快照，逐个拒绝 dispatch table 的已观测扩容；旧注册保持可调用，失败后同一 VM 重新注册并执行过程与宏。名称所在 B 树节点的内部增长及其它注册入口仍单独审查。[旧版 8 次终止](evidence/host-register-20261203-r01-before.json) · [当前双配置报告](evidence/current-source-20261211-r04-registration/report.json) |
| `vm.rs:2347`，未捕获条件的根与装箱 | 在生成异常期间再次申请失败，可能影响宿主根和错误类型 | 当前源码 std/no_std 已逐点拒绝条件根、快照和诊断消息；Resource/Uncaught 分类、条件根、旧绑定、GC 与同 VM 重试均通过 11 项定点回归。未覆盖的异常构造依赖仍保留审查。[std报告](evidence/current-source-20261211-r02-allocation-focused/report.json) · [no_std报告](evidence/current-source-20261211-r02-allocation-focused-nostd/report.json) |
| `pending.rs:160` 附近，`PendingToken::new` 的共享状态和两个回调 | 取消或关闭回调的所有权可能在构造中途转移 | 当前源码 std 已逐项拒绝 cancel hook、close hook、shared state 三个构造分配；未发布钩子释放、发布后取消/关闭次数、重复发布与同 VM 重试均通过。其他异步 I/O 构造入口仍单独追踪。[std报告](evidence/current-source-20261211-r02-allocation-focused/report.json) |

## 当前源码的逐行对应

已对照旧 SDK 的 58,489 条 MIR 调用。4,717 条分配候选中，1,026 条直接复制无需分配，4 条有同版故障测试，3,687 条待核。另有 53,772 条其他调用保留追查。与当前源码比较，27 个文件变化、新增 1 个，1,000 条旧记录需重新定位。当前候选的 18 组专项、两份 JUnit、三套运行时对照及新版 SDK 索引仍待指定远端。

候选数量按配置和 MIR 调用分别计数。四条同版记录对应两个数值入口在两种配置下的测试。索引文件保留原始记录编号，可按编号回查原始函数和列号。直接复制的判定限于已核对的 Value 成员和标准库强引用复制；外层容器仍可能申请内存。对当前候选的故障恢复需另有执行报告。[逐行清单](evidence/allocation-reconciliation-20261203-r01-calls.jsonl.gz) · [源码摘要与分类计数](evidence/allocation-reconciliation-20261203-r01-summary.json)

后续源码已分别取得条件根和挂起令牌专项结果，环境绑定新增节点与会话关闭仍等待本轮远端测试。[条件根报告](evidence/condition-roots-20261203-r01-focused.json) · [原生库和挂起令牌报告](evidence/native-pending-20261203-r01-focused.json)

新 SDK 归档完成后，在指定远端用 `tools/audit_allocation_calls.py --batch <新批次> --sdk-report <该归档报告> --probes .runtime/allocation-reconciliation-20261203-r01/current-probes.json` 生成双配置索引。7 个定位检查覆盖两种配置，含 std 专有挂起钩子在 no_std 中的排除。旧版复现命令继续使用原定位检查。


## 2026-12-11 宿主绑定作用域发布

`HostBindings::open` 已打开工厂绑定后原先通过不可失败的 `Arc::new(accepted)` 发布作用域。当前实现先用可失败 `triomphe::Arc::try_new` 建立唯一 owner，再对 Entry 向量执行 `try_reserve_exact`；工厂阶段失败或发布前失败时取回唯一向量，按逆序撤销并退役已打开绑定。远端 std 探针分别拒绝 owner 和 Entry 预留，均返回 `Resource`，未遗留绑定；同一批 `host_bindings` 6/6、fmt 和 no_std `cargo check` 通过。证据：[current-source-20261211-r08-host-binding-scope](evidence/current-source-20261211-r08-host-binding-scope/report.json)。

## 复数复制与取负的定点验收

冻结归档的 72 项中有 42 次进程终止。开发树改用可失败装箱与原位取负，小分数和浮点复数 28/28 恢复，宽分数的四个大整数复制仍留下 16 次失败。隔离候选通过可失败的多字长复制，在两配置各 58 项中恢复并保留原绑定。正式源码接入见 T04-04.25，发行验收见 .26。[开发树原始结果](evidence/complex-copy-20261203-r01-after.json) · [候选结果](evidence/wide-exact-copy-20261203-r01.json) · [搬迁证据](evidence/wide-exact-copy-20261203-r01-relocation.json)


## 2026-12-11 当前源码构造与取负增量

当前源码与远端构建工作区摘要一致。std 定点回归 6/6、no_std 定点回归 5/5，覆盖 `PendingToken::new` 的三个 `FallibleBox`/共享状态入口、`Vm::export_uncaught` 的条件根和快照、诊断消息、复数装箱及宽整数复制；取负路径在 std/no_std 各通过 1 项逐申请拒绝与同 VM 重试。

这些报告证明指定入口的错误分类、旧状态保留和恢复行为，不能把 12 项测试相加为全域 OOM 证明。剩余工作是清单中尚未逐点注入的容器增长、间接构造、错误对象内部存储以及端侧真实设备和发布退出条件。

## 2026-12-12 共享宿主错误原因句柄

`ErrorCause::from_shared` 原先用不可失败的 `triomphe::Arc::new` 保存宿主已经共享的错误。当前实现改为可失败路径，并返回 `Option<ErrorCause>`；`try_from_shared` 保留为同义显式名称。指定远端在 std 和 no_std 下分别执行单次、持续拒绝及解除拒绝后的同一 VM 重试，均返回 `None` 或成功句柄，不发生 panic，恢复求值为 42。std `allocator_recovery` 全量 141/141、no_std 132/132，格式检查通过。[共享原因证据](progress/evidence/shared-error-cause-20261212-r01/report.json)

该批只关闭共享原因句柄这一入口；错误对象内部的其它容器、剩余 MIR 分配候选、设备分配器和持续全域 OOM 仍需独立证据。


## 2026-12-12 SourceSpan 来源链可失败发布

`SourceSpan::expanded` 原先通过不可失败的 `alloc::sync::Arc::new` 发布宏展开前的 `origin`。本次将 `origin` 改为 `triomphe::Arc`，来源树附加改为传播 `Result`，诊断路径在来源链分配失败时标记资源错误并保留主错误。

指定远端的来源共享路径测试 1/1、宏展开分配恢复 1/1、no_std `cargo check` 与 `cargo fmt --check` 全部通过；源码提交为 `355b69c2`，证据见 `docs/progress/evidence/source-origin-20261212-r01/report.json`。该批只关闭来源链入口，剩余容器增长、间接构造、设备分配器和全域持续 OOM 继续追踪。


## 2026-12-12 原生回调与宿主合同发布增量

本轮在指定远端覆盖 NativeFunction 回调存储、HostFunctionSpec 合同对象、HostRegistry 同步/异步发布以及 PendingToken 合同持有。生产路径统一使用可失败 `Box` 与 `triomphe::Arc::try_new`；注入拒绝时返回 `ErrorKind::Resource`，不发布半成品，解除拒绝后同一 VM 可注册 NativeLibrary 并继续求值。

证据批次 `native-publication-20261212-r01`：std `allocator_recovery` 142/142、no_std 133/133；`host_execution_identity` 4/4、`host_registry` 12/12、`managed_host_execution` 6/6、`registry_executor` 5/5；no_std `cargo check` 和 `cargo fmt --all -- --check` 通过。该入口增量不等于 T04-04 全域 OOM 关闭，错误对象内部容器、剩余 MIR 候选、设备分配器仍按清单追踪。


## 2026-12-12 ManagedScope 托管发布增量

`ManagedScope::try_new` 对 revoke/retire 回调使用 `FallibleBox::try_new`；`BindingScope::try_into_managed` 对 owner 使用 `triomphe::Arc::try_new`，均在公开的可失败入口返回 `Resource`。兼容的 `new`/`into_managed` 为保留旧 API 的适配路径，暂不宣称在注入拒绝时无 panic。

证据批次 `managed-scope-publication-20261212-r02`：std `allocator_recovery` 143/143、no_std 133/133；`managed_host_execution` 6/6、`host_bindings` 6/6；no_std `cargo check` 和 `cargo fmt --all -- --check` 通过。该入口增量仍不等于 T04-04 全域 OOM 关闭。

## 2026-12-12 Managed Host Gate 发布

`HostExecution::submit_managed` 原先用不可失败的 `Arc::new(Gate::default())` 发布执行门。当前实现先用 `triomphe::Arc::try_new` 建立 Gate；失败立即返回 `ErrorKind::Resource`，不注册 enrollment、不创建半成品执行状态。解除拒绝后，同一 `SchemeExecutor` 可以再次提交 ManagedScope，求值结果为 `42`，并正常关闭和等待终止。

证据批次 `managed-host-gate-20261212-r01`：指定远端 std `allocator_recovery` 144/144、no_std 133/133，Gate 定点 1/1，`managed_host_execution` 6/6，no_std `cargo check` 与 `cargo fmt --all -- --check` 通过。该批只覆盖 Gate 发布入口，T04-04 全域 OOM、错误对象其它容器、设备分配器和发布签名仍按清单追踪。

## 2026-12-12 编译器共享指令搬迁发布

`Instructions::relocation_slice_scheduled` 在共享指令数组需要搬迁时，复制完成后原先用不可失败 `Arc::new(copy)` 发布新的存储。当前改用 `triomphe::Arc::try_new(copy)`，失败传播 `Cannot allocate installed bytecode` 的 `Resource`，原共享数组仍保持可读。远端 code_install 单元 2/2、std/no_std allocator_recovery 144/144、133/133、no_std `cargo check` 和 fmt 通过。

该项现已登记为 `T04-04.1186 已验证`。现有全局分配器按字节或序号拒绝会先命中其它编译器对象，不能隔离控制块；因此新增仅在 `test-support` 特性下编译的受控分配后端，在 `Arc::try_new` 前精确拒绝一次。std/no_std 专门测试各 1/1 均返回 `Resource`，没有进入运行态，旧绑定仍可读，解除拒绝后同一 VM 重试求值为 42。默认生产构建不包含该后端。完整 std/no_std `allocator_recovery` 144/144、133/133，code_install 单元 2/2、no_std check、test-support no_std check 和 fmt 均通过；该证据只关闭共享指令搬迁入口，不能替代 T04-04 全域 OOM、设备或生产签名验收。

## 2026-12-12 宏展开来源事件共享控制块

`SourceSpan.expansion` 和 `ExpansionTrace.events` 原先使用不可失败的 `alloc::sync::Arc`；编译器在每次宏展开时通过 `Arc::new(SourceExpansion)` 发布来源事件。当前候选统一改用 `triomphe::Arc`，并在发布前传播 `Cannot retain source expansion` 的 `Resource`。来源链、诊断 cause 和宏展开结果在事件发布失败时不提交半成品，解除拒绝后原 VM 可以继续求值。

证据批次 `source-expansion-event-20261212-r01`：远端 `compiler_relocation` 的 test-support 专门测试 2/2（含来源事件控制块拒绝和既有搬迁拒绝），JVM 宏来源回归 1/1，no_std `cargo check` 与格式检查通过。默认生产构建不启用故障注入；公开 `SourceSpan.expansion` 和 `ExpansionTrace::events` 的共享句柄类型变更属于 SDK 兼容迁移，调用方应使用 `triomphe::Arc`。该批只关闭宏来源事件这一入口，错误对象内部容器、剩余 MIR 候选、设备分配器和全域持续 OOM 仍需独立证据。

## 2026-12-12 宿主绑定调用方迁移

仓库内 `compat/host-registry-consumer` 的 `managed` 与 `mixed_execution` 两个包外示例，以及托管执行回归，已从兼容的 `BindingScope::into_managed()` 迁移到 `try_into_managed()`。旧入口保留并标注为 0.2.x 兼容 API，但在分配拒绝时不能返回 `Resource`；新入口将 owner 与托管回调的发布故障完整传播给宿主。

证据批次 `managed-binding-consumer-20261212-r01`：远端 `host_bindings` 6/6、`managed_scope_publication_reports_resource` 1/1、no_std `cargo check` 与 `cargo fmt --all -- --check` 均通过。此项只证明已知仓库消费者完成迁移，不代表其它外部 SDK 消费者或 T04-04 全域 OOM 已关闭。


## 2026-12-12 HostRegistry 初始化共享状态

`HostRegistry` 原先通过不可失败的标准 `Arc`、`Box` 和默认计时器发布注册表。当前正式入口新增 `try_new` 与 `try_with_manual_deadlines`：所有初始化对象先使用可失败分配，最后以 `triomphe::Arc::try_new` 发布；任何一步失败都返回 `ErrorKind::Resource`，不发布半成品。旧构造器保留为兼容入口。

指定远端定点测试 2/2、`host_registry` 12/12、`host_bindings` 6/6、`registry_executor` 5/5、std `allocator_recovery` 144/144、no_std 133/133、no_std check 和 fmt 全部通过。证据：[host-registry-construction-20261212-r01](evidence/host-registry-construction-20261212-r01/report.json)。该项只关闭注册表初始化入口；HostIdentity、HostAuthority、SchemeExecutor Control/Task 及错误对象内部存储等剩余构造仍在逐点清单中。
## 2026-12-12 HostRegistry 初始化故障点

`HostRegistry::try_new` 与 `try_with_manual_deadlines` 的初始化路径现已覆盖两个容易被普通全局分配拒绝掩盖的共享状态入口：owner predicate 的闭包装箱和 deadline timer 的共享计时器发布。`test-support` 在对应可失败发布前精确注入一次拒绝，验证返回 `ErrorKind::Resource`、不发布半成品；解除拒绝后同一进程重新创建并关闭注册表成功。

证据批次 `host-registry-initialization-failures-20261212-r01`：定点 4/4、`host_registry` 12/12、`host_bindings` 6/6、`registry_executor` 5/5、std/no_std `allocator_recovery` 144/144 与 133/133、no_std `cargo check`、`cargo fmt --check` 全部通过。该批只关闭两个初始化故障点，不宣称 T04-04 全域 OOM 已关闭；其余宿主句柄、执行器控制块、错误对象内部容器、设备分配器和真实设备验收继续追踪。
## 2026-12-12 OwnedChannels 工厂句柄

`OwnedChannels::new` 原先以不可失败的 `Arc::new` 保存工厂闭包。当前实现改用 `FallibleBox::try_new`，在闭包发布前传播 `ErrorKind::Resource`；test-support 精确拒绝后不创建半成品，解除拒绝后同一进程可重新创建。

证据批次 `owned-channel-factory-20261212-r01`：工厂定点 1/1、HostRegistry 故障点 4/4、std/no_std `allocator_recovery` 144/144 与 133/133、`host_registry` 12/12、`host_bindings` 6/6、`registry_executor` 5/5、no_std check、fmt 全部通过。故障注入测试使用共享锁串行化，避免并行用例消费彼此的一次性标志。该批只关闭工厂句柄入口，不宣称 acquire/completion 或 T04-04 全域 OOM 已关闭。
## 2026-12-12 OwnedChannels 活动身份表

`OwnedChannels::acquire` 原先把活动通道身份直接插入全局 `BTreeSet`，集合增长可能在宿主通道登记阶段触发不可恢复分配。当前改用有界三路身份向量，并在登记前通过 `Vec::try_reserve` 预留；预留或 test-support 精确拒绝时返回 `ErrorKind::Resource`，不写入占用记录。关闭路径按身份移除，解除拒绝后同一宿主可重新获取并关闭。

证据批次 `owned-channel-registry-20261212-r01`：身份表定点 1/1、async_io 8/8、工厂 1/1、HostRegistry 4/4、`host_registry` 12/12、`host_bindings` 6/6、`registry_executor` 5/5、std/no_std `allocator_recovery` 144/144 与 133/133、no_std check、fmt 全部通过。该批只关闭活动身份表入口，不宣称异步 completion 或 T04-04 全域 OOM 已关闭。



## 2026-12-12 VM 默认时钟句柄

`Vm` 原先在每次启动时用标准 `Arc::new(SystemClock)` 创建一个控制块；该入口没有可失败构造，低内存时可能在运行时错误路径之外终止。当前改为内部 `ClockHandle`：默认时钟直接保存 `Instant`，宿主通过 `set_clock` 注入的公开 `Arc<dyn Clock>` 仍保持跨线程共享；`PendingToken` 统一读取句柄的单调时间。

远端 PendingToken 单元 2/2、std `allocator_recovery` 144/144、no_std `allocator_recovery` 133/133、no_std `cargo check` 与 fmt 全部通过，源码提交为 `f4f38692`，证据见 `progress/evidence/vm-clock-handle-20261212-r01/report.json`。该项只移除一个默认启动堆分配入口，不能替代宿主标准 Arc、错误对象内部容器、剩余 MIR 候选、设备分配器或全域持续 OOM 验收。

## 2026-12-13 VM 根句柄注册表启动共享控制块

`Vm::build` 原先以 `Roots::default()` 创建标准 `Arc<Mutex<Registry>>`。当前根注册表改为 `triomphe::Arc`，正式构造使用 `Roots::try_new()` 并传播 `Host root registry allocation failed` 的 `Resource`。`test-support` 定点拒绝验证 VM 不发布半成品；解除拒绝后同一进程下一次 VM 创建并求值 42。

证据批次 `root-registry-publication-20261213-r01`：根入口 1/1、`allocator_recovery` 与 `operand_stack_allocation` 共 179/179、no_std check 和 fmt 通过。该项只关闭启动根注册表控制块入口，剩余 MIR 分配候选、设备分配器和全域持续 OOM 仍需独立证据。


## 2026-12-13 Engine 与执行器启动共享句柄

`Engine`、`SchemeExecutor` 和执行身份原先在启动路径中使用不可失败的标准 `Arc`。当前新增 `Engine::try_new`、`Engine::try_with_libraries`，并将 Engine identity、ExecutionIdentity engine/fiber、Executor Control、共享唤醒 Signal 改为可失败发布；旧构造器保留为兼容入口。执行器 owner 线程的 Engine 创建失败会停止执行器、唤醒等待者并发布原始 `Resource`。

指定远端证据批次 `engine-startup-publication-20261213-r01`：启动拒绝 2/2、执行身份 4/4、宿主注册 6/6、注册执行器 5/5、std `allocator_recovery` 144/144、`operand_stack_allocation` 35/35、no_std `cargo check` 和 `cargo fmt --check` 均通过。该批只关闭启动共享句柄入口，不裁定全域 OOM；VM 内部身份唤醒对象保持既有分配顺序，后续仍需按清单覆盖。

## 2026-12-13 模板常量共享存储

当前SDK的std MIR仍包含13处不可失败装箱或共享构造，其中`syntax::matching::render`的常量分支在24字节真实分配拒绝时终止进程。独立候选改为现有`syntax::share`可失败构造；两处实际申请分别注入单次和持续拒绝，4场景均返回Resource，旧绑定、垃圾回收和同VM重试保持正常。默认配置76项、无默认特性64项以及两项工程检查通过。其余12处仍需按是否可达、是否仅供测试、宿主兼容API边界与实际故障逐项审查，不能以本次修复关闭全域OOM。证据见`syntax-template-storage-20261213-related`；最终制品覆盖由T06-04.1562跟踪。


## 2026-12-13 ReaderPeek与剩余装箱调用

ReaderPeek交付回调结果时的两个向量申请分别为96和48字节，旧版真实拒绝均导致SIGABRT。修复后返回Resource；单次/持续拒绝、旧绑定、GC、端口游标和回调计数、同VM重试在双配置148项相关回归中通过。回调外部副作用不回滚：第一次向量失败时回调已消耗的字符尚未发布；续读向量失败时字符已进入端口缓冲，重试保留该字符。证据为reader-peek-storage-20261213-before及related。

原12处剩余装箱/共享构造目前完成以下6处的有限裁定：

- async_io中两处同步错误装箱：旧版112字节拒绝终止，改为可失败装箱；失败时使用零大小错误标记，正常错误类型保留。
- compilation_inspector中三处检查输出错误装箱：均为零大小标记；增加编译期大小断言避免后续增加字段破坏无分配兜底，双配置inspection故障测试通过。
- Instructions::from的共享构造：显式加入cfg(test)，std/no_std生产库编译通过，测试构造仍由各29项code_gc测试覆盖。

剩余6处（Cancellation三处、内部Datum克隆、枚举标识符、into_managed兼容入口）继续审查。枚举展开还包含三个字符串复制。不能把兼容入口、计费或仅有注释当成可恢复证明。相关验收owned-sync-storage-20261213-related-r02为std97/no_std63共160项及双配置Clippy、fmt；前轮因缺少test-support导致工厂测试执行为0已被拒绝并保留。以上尚未进入最终发行制品。

最终测试源码的局部变量名称调整后，owned-sync-storage-20261213-related-r03再次执行160项相关测试及双配置Clippy、fmt，全部通过；生产代码与r02相同，旧报告继续保留。


## 2026-12-13 枚举与运行时引用数据

枚举展开三类真实拒绝旧版均终止：257字节成员文本、12字节生成槽名、216字节标识符盒子。前一轮只修复枚举分支后仍发现后续故障，分别由GDB定位到通用绑定解析和Datum::runtime常量复制，原件以enumeration-storage-20261213的before、binding-before、runtime-before保留。最终related批次130项通过，成员7点/槽名5点/盒子1点及引用序列每形态4点均完成单次与持续拒绝恢复。

标识符盒子真实布局由仅在test-support启用的查询函数提供；生产构建不导出该辅助函数。通用绑定复制返回Result，字节码接管字符串；syntax-rules的literal比较借用绑定，避免额外复制。运行时数据转换改用可失败文本、深复制和序列预留，原值与同VM重试保持正常。最终制品仍待合批覆盖。

原12个MIR调用中枚举盒子现已核验，累计处理7处，剩余5处保持开放。取消令牌审查还发现三条实际生产路径，详见T04-04.1229，不能把默认构造统称为仅供外部兼容使用。


## 2026-12-13 生产取消令牌复用

T04-04.1229消除了标准与裁剪库导入、CompilationInspector和动态eval交接中的冗余默认令牌。旧版标准导入和交接在24字节拒绝时SIGABRT；修复后的交接没有内存申请，两侧共享原取消状态。完整和裁剪库选择的单次与持续拒绝均返回Cancelled，同一令牌可在清除取消后重试。Expansion::default仅在cfg(test)存在，test-support探针采用可失败创建或复用。

最终相关收据为std1053/no_std904共1957项、双配置Clippy和fmt通过，407项来源与本机一致。首轮no_std误选仅std模块，0项被拒绝；复验复用完全相同源码的17个通过阶段并补完检查器。Cancellation公开兼容构造、内部Datum复制与托管兼容入口继续开放；本次不裁定全域OOM。


## 2026-12-13 内部语法与共享字节码深复制

T04-04.1230/.1231迁移44个内部Datum深复制候选并禁止生产Datum/Op实现Clone。普通不可变转换器复用已有Arc；组合语法、字节码常量及共享数组独占化均先可失败准备，成功后发布。共享追加及跳转修补的失败不会修改原数组；取消也在修改前返回。

旧版13类场景在257字节拒绝时终止。局部修复仍暴露quasisyntax重定位Op克隆终止，两个测试夹具的Clone依赖及一处Clippy告警也分别保留失败批次。最终r03：std3699/no_std3062共6761项逐名通过、无缺失，双配置Clippy/fmt、生产MIR通过，407项来源不变。15类语言场景、37元素列表/向量/点尾以及共享追加/修补均有真实单次与持续拒绝、状态保持和重试证据。

原12个装箱/共享入口累计处理8处，当前std MIR仍有8个构造表达式，其中4个既有零大小标记的Box不申请内存并由编译期大小断言约束；另外4处待审查：Cancellation默认构造两次、首次shared_flag导出一次、弃用into_managed一次。no_std不包含托管宿主入口。CLI格式化/文档分析仍有Default消费者，REPL仍首次导出标志，分别由.1232/.1233继续；不能把它们当成已验证可恢复或仅外部兼容。其他MIR容器增长候选及设备退出策略仍依原合同审查，本批不裁定全域OOM。


## 2026-12-13 CLI初始化与摘要

T04-04.1232/.1234在同一候选通过396项相关验收：全部CLI171、标准配置源码115、无默认特性源码110；格式及两项Clippy通过。408项来源与主仓和正式根一致。格式化及文档分析不再调用Cancellation::default，文档初始化诊断在拒绝点前准备；八个令牌/摘要的单次及持续拒绝场景均返回可读错误并可重试。

最初文档故障实际是SourceIdentity::text的64字节Arc源码副本，已保留GDB和原件；修正注入载荷后，旧默认令牌四个反例仍终止。文档现在直接调用可失败try_text_digest，不再为摘要额外复制完整原文；长源码分配观测、UTF-16/CRLF位置、未知摘要与编码标志均有测试。预备字段和一般索引/诊断的完整物理OOM边界仍开放，不能把该局部保证扩大为整个CLI。

原12个装箱/共享位置累计处理8个的口径不变；另外4个兼容构造仍由.1221/.1233审查。REPL首次shared_flag仍是实际消费者，尚未改动。新版全工作区与制品覆盖由T06-04.1566/.1562继续，不重复此前旧SDK长稳。


## 2026-12-13 取消信号与托管交接合批

新CancellationSignal复用已有控制块，首次导出、克隆、原子请求和销毁均不分配；信号处理器只调用request。普通上下文的首次导出通知等待者切换至10ms检查间隔。外部布尔标志和信号位独立，状态切换保留信号，所有者提交边界重置；旧SharedFlag身份和直接令牌取消的结果映射保留。CLI空闲、展开、运行及连续reset后的真实SIGINT均通过。

BindingScope转换先分配空共享槽，失败保留原作用域执行close；两回调装箱失败也由保留的所有者进行清理。HostExecution预留退休包装后再调用open，并将回调交入现有Gate槽位；不需要unsafe或提升Rust1.85最低版本。随后真实拒绝暴露Active向量扩容的SIGABRT，GDB定位192字节申请；try_reserve失败现在关闭Fiber并退休作用域。测试验证3处绑定发布的单次/持续拒绝、回收次数/线程、关闭本绑定且不撤销共享授权、次要错误合并及执行器重试。

相关验收209项与4组子进程拒绝通过；最终同一409项来源通过std3713/no_std3065共6778项、双配置Clippy/fmt与生产MIR。原4个构造终止、4个漏回收、MSRV检查失败、测试结果映射误判和后续Active终止均保留。

原12处显式构造归因完成：现有std7/no_std6个构造表达式中，std4/no_std3个为零大小标记；两配置共有的另外3个是Cancellation::default两次申请和shared_flag首次申请，旧签名仍可能终止，生产REPL已改用无申请句柄。into_managed转调清理正确的可失败实现，但旧签名失败仍可能panic。这个结论不覆盖Arc::from(Box)、字符串转Arc或其他表示转换，T04-04.1237已显式记录其真实分配核验；也不等于最终制品或设备验收通过。


## 2026-12-13 共享表示转换与静态来源

原先可失败Box之后再转标准Arc仍会申请，旧注释不成立。身份、授权trace及最终共享块、Fiber登记生命期、执行器控制共5个真实拒绝均SIGABRT，异步输出另有928字节SIGABRT，由GDB定位owned_call；原件全部保留。SharedHandle使用两次可失败申请并维护真正弱生命周期，IoBytes使用ThinArc安全接口单次申请；库核心没有新增unsafe。

强弱克隆与升级零申请，最后所有者与弱升级竞争、自弱引用析构、阻塞及panic析构、失败载荷恰好一次回收、同Fiber/同执行器重试均通过。共享111项、端口与来源125项相关验收完成。首轮全回归发现旧登记探针按std Arc布局跳过申请，修正为逐申请单次/持续拒绝；输出探针也改为按目标动态测量申请大小，4项复验通过。

6处生产虚拟位置采用静态名称；CLI声明索引只生成摘要。生产MIR标准配置39159次调用、no_std35626次调用；两配置各4个直接标准Arc表示转换只位于SourceName/SourceIdentity兼容构造，旧synthetic没有生产直接调用。SourceText::new等泛型兼容入口也保留不可失败签名，文档列出边界。显式构造仍为std7/no_std6，原取消兼容构造的终止边界未被改写；这些审查均不是全域OOM保证。

同一412项来源合批通过std3727/no_std3066共6793项，逐名缺失0，双配置Clippy、CLI Clippy、fmt与MIR通过；27份源码与3份夹具通过独占锁接入正式根。源码SDK已记录0.3.0候选的SharedHandle/WeakHandle、Invocation.trace和IoBytes签名迁移、存储代价及弱生命周期。最终制品、完整软件裁定和设备策略仍按原退出条件验收。
