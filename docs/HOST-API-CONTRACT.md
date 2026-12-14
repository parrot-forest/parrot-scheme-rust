# 宿主 API 与版本合同

## 宿主回调期间请求暂停

宿主可以在异步回调返回前发布完成结果。此时若已请求暂停，执行器会在所属线程清理该操作并确认暂停，后续 Scheme 指令等待恢复。调用 <code>resume()</code> 后继续同一计算。

执行器在登记异步操作后回到调度循环，交付完成结果时只运行一个 VM 步骤。公开 Fiber 的 <code>run_slice</code> 继续使用调用者给定的指令预算。确定性测试让宿主控制回调返回时点，在同一任务上依次请求暂停、发布完成、释放回调、等待确认和恢复，最终核对结果为 42。

## 版本与兼容边界

当前工作区版本为`0.3.0`，MSRV为Rust 1.85，使用Rust 2024 edition。此版本尚未
通过全部工业交付条件。标准语言行为按R6RS、冻结JVM提交及已批准独立修正补丁
核对，JVM原树不改。源码兼容、标准程序行为兼容和制品可重现是三个不同合同。

诊断位置持有可克隆的 `SourceRevision`。宿主在保留位置时复制句柄即可，底层源码随最后一个强引用释放。[0.3.0 迁移示例](SOURCE-SDK.md)

当前Rust接口为源码级API，没有稳定的C ABI、序列化VM镜像或跨版本字节码加载
承诺。`INSTRUCTION_SET_VERSION`用于指令描述合同，不表示支持将旧字节码交给
新VM。升级时重新编译宿主与Scheme源码，使用对应Cargo.lock和候选测试矩阵；
正式发行须在变更记录列出API、资源政策和语言行为变化，不静默改变既有参考。

Parrot适配器为独立crate，只依赖语言核心的公开边界。核心不依赖Parrot Actor、
Android或网络协议。不同目标实现可以共享标准Scheme源文件，Rust类型、
线程和I/O接入方式依据Rust及目标平台定制。

## VM、执行与线程

### 等待注册中的执行

当 `SchemeExecutor::close()` 与宿主注册重叠时，执行器先请求取消。已经创建的绑定由拥有者线程回滚。注册取消正常结束后，`HostExecution::wait` 返回 `Err(AwaitError::Cancelled)`，Scheme 正文的宿主副作用次数为零。

如果宿主工厂自行返回 `ErrorKind::Cancelled`，等待者可以通过 `AwaitError::Failure` 读取宿主错误。如果回滚期间还有错误，完整诊断保留在 `Error::suppressed`。对已经开始运行的 Fiber，等待者可得到 `Cancelled` 或 `HostPermission` 类型的语言错误。

冻结 JVM 的 6 个原方法和 Rust 包外消费者覆盖 57 个登记点，其中取消与完成竞争执行 100 轮。[逐点验收记录](evidence/cancel-mixed-cancellation-20261127-r01.json)

### 宿主函数的签名检查

`host_contract::HostFunctionSpec::new` 接收一份 `Declaration`，取得参数和返回签名的所有权。
`minimum_arguments` 到 `arguments.len()` 之间的参数数目合法，可选参数只能出现在末尾。
返回值的数目和类型必须逐项符合 `results`。字符串与符号按 Unicode 码点计长，整数使用
JVM 的有符号位长规则，例如 −1 的位长为 0，−2 的位长为 1。类型化宿主引用按令牌身份检查。

`spec.synchronous(admit, body)` 生成可安装到 `NativeLibrary` 的同步函数。每次调用先检查
参数，再执行宿主提供的 `admit`，随后调用 `body` 并检查结果。宿主负责在 `admit`
中核实执行身份、执行线程和剩余额度。参数与返回签名不匹配时，执行以
`host-contract` 失败。可选参数和零个返回值彼此独立。Scheme 调用方可以用
`(call-with-values (lambda () (read-value 7)) list)` 将零个返回值收集为空表。

启用 `std` 时，`spec.asynchronous(admit, body)` 提供两种返回方式。
`HostOutcome::Done(roots)` 立即返回。`HostOutcome::Pending(token)` 暂停当前调用，
其中令牌必须由本次调用的 `cx.pending(timeout, cancel, close)?` 创建。等待时间必须大于零，
且不超过声明的 `maximum_wait`。每次调用只能注册一次挂起操作。

工作线程持有令牌的克隆即可用 `token.succeed(vec![datum])` 发布已拥有的数据。
第一次有效发布返回 `Ok(true)`，表示令牌接受了这次完成通知。返回数量或类型错误也会
占用这一次通知，随后 Scheme 执行以 `host-contract` 失败。若使用
`succeed_values` 传递根句柄，发布时先检查数量，执行所有者恢复时核对句柄归属及类型。
迟到的重复发布返回 `Ok(false)`。

执行所有者通过 `run_slice` 恢复并清理资源。成功和结果类型错误都调用一次 `close`，
超时或仍在等待时的取消还会先调用 `cancel`。宿主可以用 `is_retired()` 观察令牌是否
已进入清理阶段。签名中的能力名称、费用与线程策略由宿主在 `admit` 中执行；
使用 `std` 同步注册表时，可以将这部分检查交给 `HostRegistry`。

### Fiber 绑定与撤销

`host_registry::HostRegistry::synchronous` 将签名与回调关联。将生成的函数放进
`NativeLibrary`，随后由 `Engine::start_named` 创建 Fiber，再调用
`registry.bind(&fiber, authority)`。绑定针对真实 Engine、Fiber 和执行代次，来自其他
Engine 的授权会在绑定时失败。关闭后的同一 Fiber 无法重新登记。每个注册表最多容纳
128 个活跃绑定和 4096 个仍有 Fiber 存活的登记。

每次进入回调都会重新检查绑定。缺少绑定或能力、关闭绑定、撤销授权都会产生
`host-permission`。违反线程约束会产生 `host-thread`，超时为 `host-timeout`，
余额不足为 `host-budget`。这些拒绝都发生在调用宿主函数和扣费之前。共享授权的
成功调用按 `cost_units` 扣费。已返回的结果和已发生的调用不追溯撤回。

回调可以从 `Invocation` 读取任务身份、追踪标识、执行身份、操作序号和可用的源位置。
执行身份采用不透明快照，通过 `Engine::owns_execution` 和 `Fiber::execution_identity`
比对。工作线程可以保留快照。同步注册表的绑定关闭与授权撤销已覆盖并发扣费边界。
可运行的同步注册示例见 [离线源码 SDK](SOURCE-SDK.md)。

### 宿主空结果

接入允许空值的宿主接口时，可用 `HostSuspension::succeed_nullable` 提交
`Option<Vec<Option<Datum>>>`。外层 `None` 和任何空元素都会以
`host-contract` 结束等待。返回零个 Scheme 值时传入 `Some(vec![])`，
并在签名中声明零个结果。非空结果仍按返回值个数和类型检查，关闭钩子由
Fiber 所有者执行一次。已经退役的挂起操作再次收到结果时返回 `false`。

### 绑定时限与事件循环

宿主可以用 `HostAuthority::with_admission_guard` 传入可信会话的有效性检查。
该函数可能在 Fiber 所有者、定时线程或异步完成线程中运行，宿主应提供线程安全、
能及时返回的检查。普通 `HostAuthority::new` 将会话视为有效。
在回调与实际副作用之间存在额外准备步骤时，可在提交副作用之前调用
`Invocation::check_admission()`，它会复查当前绑定、会话、时限和取消状态，
不会再次扣费。调用者需自行安排外部副作用与其他线程的同步。

守卫返回 `false` 时，新调用、挂起申请和异步结果发布以 `host-permission`
失败。定时检查会撤销共享授权并通知现有等待者；宿主单调时钟可以保持不变。
已由时限检查先取得的终态保留 `host-timeout`。守卫发生 panic 时按会话失效处理。

`HostRegistry::new` 在首次绑定时创建注册表自己的定时线程。时限使用
授权提供的单调纳秒时钟。即使 Fiber 空闲，到期仍会结束授权，通知等待中的
Fiber。对于不前进的时钟，重新安排的等待至少为 1 毫秒。关闭绑定会移除
它的定时票据；同一授权由多个注册表共享时，其他绑定可以继续检查时限。
先发布的成功结果在授权到期后仍可取出。到期与显式撤销竞争时，先取得
终态的一方决定挂起调用的错误类型。取消和关闭钩子仍在 Fiber 所有者线程运行。

已有事件循环的宿主可以使用 `HostRegistry::with_manual_deadlines`。
绑定创建或关闭后应唤醒事件循环，调用 `poll_deadlines()` 读取更新后的
最短等待时间。返回 `Some(duration)` 时在该时限后再次轮询；返回
`None` 时可以等待下一次绑定变化。使用虚拟时钟时，在推进时钟后也可主动轮询。

`registry.close()` 发出关闭请求并清除票据；需要确认后台线程退出时调用
`registry.await_deadline_termination(timeout)`。返回 `false` 表示本次等待
尚未观察到退出，宿主可在释放阻塞时钟的资源后重新等待。

### 执行器上的异步宿主函数

使用 `registry.asynchronous(spec, body)` 注册函数。回调可从
`call.invocation` 读取本次调用的任务、追踪标识和执行身份。立即完成时返回
`RegisteredOutcome::Done(values)`。需要等待外部事件时，调用
`call.pending(timeout, cancel, close)?`，把返回的 `HostSuspension` 克隆交给
工作线程，并把原句柄包装成 `RegisteredOutcome::Pending` 返回。每次调用至多
登记一项等待，同一授权最多保留 128 项尚待完成的登记。等待上限同时受函数声明
和授权剩余时间约束。

工作线程用 `succeed` 发布 Scheme datum，用 `succeed_values` 发布根句柄，
用 `fail` 发布宿主错误。返回 `Ok(true)` 表示该次发布取得完成权。类型或数量
错误也可取得完成权，此时 Fiber 在恢复时收到 `host-contract`。
关闭绑定或撤销授权会拒绝后续发布，迟到回调得到 `Ok(false)`。所有者线程恢复
Fiber 时执行资源钩子。撤销导致等待失败时先执行 `cancel`，随后执行 `close`。
`cancel` 报错时仍会执行 `close`。独立绑定的同级 Fiber 可以继续完成。

通过 `SchemeExecutor::submit_with` 的登记回调取得实际 Fiber，再用
`HostIdentity::for_execution` 构造授权。登记回调返回的作用域在该 Fiber 终态
时回收。若控制线程还需要在取消返回前撤销绑定，可使用
`HostExecution::submit_managed` 和 `HostBindings`。绑定计划按登记顺序打开，
失败时回滚已经接受的资源，所有者按逆序回收。

### 同一 Fiber 的命令授权

`registry.enroll_scoped(&fiber, selector)` 在 Ready 状态为 Fiber 登记选择器。
在所属线程上用 `scope.bind(authority)` 为命令创建子绑定。选择器在每次注册表
调用时收到执行身份，返回 `Ok(Some(binding))` 或 `Ok(None)`。选中本作用域的
活动子绑定后，注册表按该命令的能力、截止时间和剩余额度准入。返回空值、
其他作用域的绑定或已关闭的绑定时，Fiber 得到 `host-permission`。

宿主应保存需要继续选用的子绑定句柄。普通绑定和命令子绑定共用 128 个活动
名额；关闭子绑定可释放活动名额。每个命令作用域在其生命周期内最多签发
4096 个子绑定。切换命令后，已有挂起操作仍由创建它的子绑定控制。关闭旧绑定
会唤醒旧操作，新的命令保有自己的余额。七个对应场景见
[命令授权包外测试](../crates/scheme/tests/command_authority.rs)。

`Vm::new`使用完整库配置，`Vm::with_libraries`选择不可变库集合。
`Vm::with_native_domain`额外绑定原生执行域。构造返回Result，默认VM另有Default。
构造默认VM会初始化标准环境并申请内存，不能把它当作零分配操作。

VM由宿主独占；`start/start_named`解析、展开、编译并启动，`run_slice`执行一个
正调度额度（语言派发或GC维护块），返回Yielded、Complete，std还可能返回Waiting。`eval/eval_named`
循环驱动至结束。运行期间禁止再次提交或变更要求空闲状态的宿主配置。

当前整个VM的所有权可以跨线程转移，静态合同对此有正例；这不表示允许同时使用
一个VM。std的Engine、Fiber及Interaction有执行所有者限制，不能把它们当作任意
跨线程句柄。SchemeExecutor提供专用执行所有者和有界提交队列。取消信号及拥有
数据的完成消息可以跨线程传递，具体Scheme堆操作仍由执行所有者完成。

时间片只承诺已实现的调度点。精确expt、gcd/lcm和rationalize的长循环已有显式
状态；Reader与Compiler已有合作入口，自动/完成GC和错误后维护可分片；同步包装、任意宿主Drop及剩余长操作仍有同步区间。
`start`不是可暂停编译接口，`run_slice(1)`不是固定微秒时延保证。详见
[原生数值工作](NATIVE-WORK.md)及[目标验收](TESTING.md)。

## 数据、Root 与回收

`Datum`用于拥有数据的树形边界。过程、环境、循环图及类型化宿主对象通过Root
或HostReference表达，不试图编码为普通Datum。导出循环datum返回错误；共享无环
子结构可以重复导出，但导出的树不承诺保留共享身份。

Root只属于原VM。交给其他VM必须报错，不能按槽编号碰巧相同而接受。存活Root
参与GC根追踪；克隆及释放句柄不要求执行Scheme。Root不是脱离VM后仍可求值的
永久对象，跨VM传递数据应先在允许的datum边界导出再导入。

`try_collect_garbage`可以返回故障，兼容入口`collect_garbage`不替代它的错误检查。
Root槽表容量内复用和登记扩容有独立分配故障测试。堆对象可回收不表示任意宿主
Arc环、外部资源或所有对象图已证明没有增长。宿主句柄的析构和所有者清理有
各自合同，VM运行错误不自动回滚已经发生的修改或外部I/O。

0.3.0开发版新增`Vm::collect_garbage_slice(NonZeroUsize)`，返回`Poll::Pending/Ready`；
std的Fiber/Interaction提供同名入口。`Vm::has_deferred_collection`查询错误出口尚欠的收集。
错误与取消仍在本次调用返回时终止，文件/挂起操作关闭与原错误合并保持原顺序；GC管理的
对象和HostReference的Drop改在后续维护、下一次提交或VM析构时释放。依赖原错误出口
立即完成GC的宿主需显式调用`try_collect_garbage`，或按片驱动新入口直至Ready。
维护失败不会替换原求值结果；新提交先接续GC再读源码。详见[GC调度合同](GC-SCHEDULING.md)。

清扫宿主引用时，每个 GC 工作单位最多交还一个宿主引用槽。若该槽持有最后一个引用，
同步析构完成后才会进入下一单位。自动收集在单位之间检查取消。预算大于 1 时，
一次调用仍可处理多个槽。交还槽、扣减活对象数与空间计费均在调用宿主析构之前完成。
这项顺序保证只涉及堆槽账目。宿主仍应避免在析构时 panic，VM 不负责捕获任意析构
异常，也不保证异常后的整个会话可继续执行。详见[宿主 GC 分片](HOST-GC-SLICES.md)。

## 原生扩展

NativeLibrary名称为有限长ASCII组件，`rnrs`及其子命名空间保留。版本包含1至16
个非负63位整数组件，每库1至256个函数，全部库合计最多4096个导出。函数最小和
最大参数数均为0至4096且顺序合法；一次结果最多4096个Root。导出名必须是单个
Scheme字面标识符且不以`%`开头，名称长度使用256 UTF16单位合同。

NativeFunction回调收到受限NativeContext及参数快照。结果Root须属于原VM；回调
可以通过context预留工作、分配额度及读取取消信号。回调内部长循环必须主动检查
这些信号；语言核心不能抢占阻塞的任意Rust函数。std捕获类型化原生边界的panic
并按fatal合同传播；no_std的panic策略由固件指定，不承诺捕获abort。

同一串行调度域中的VM可共享NativeExecutionDomain。回调活动期间拒绝域内新的
Scheme执行入口，宏展开VM继承该域。std另有当前线程检查；no_std不能自动识别
未绑定的新VM。域不是调度锁，详见[执行域合同](NATIVE-EXECUTION-DOMAIN.md)。
旧`Vm::register`为datum回调接口，其能力和边界不能直接套用NativeFunction的全部
保证。HostType使用独立令牌身份匹配，不能仅凭显示名称把两个宿主类型视为相同。

## 异步与 I/O

std原生异步调用通过PendingToken交付拥有的数据，单次回调至多登记一个pending。
返回的token必须是该次登记对象。取消、超时、完成与迟到回调由操作身份及状态机
裁定；取消请求不等同于结果已完成。取消及关闭钩子必须终止且不得重入Scheme。

HostIo为借用标准流接口，关闭Scheme端口不关闭宿主借用流。相同channel identity
表示流别名，结束时避免重复最终刷新。std可显式交付OwnedChannels；取得所有权
失败、关闭顺序和错误聚合都有独立测试。同步HostIo::read阻塞仍由宿主控制。

std默认VM提供OsFileSystem，遵守进程权限；需要限制访问时显式撤销或替换能力。
no_std默认没有OS文件系统。FileSystem/FileHandle可接入VFS或端侧驱动；不能把
std默认配置当成文件沙箱。消费式close可以报告关闭失败，不能仅依赖Drop取得
清理成功证明。细节见[端口与清理](PORTS-AND-FILE-CLEANUP.md)。

`FileSystem` 驱动可用 `FileErrorKind::ReadOnly` 报告底层文件系统只读。打开文件时 Scheme 收到 `&i/o-file-is-read-only`，删除文件时收到 `&i/o-file-protection`。两者都保留调用者传入的文件名。宿主代码若穷举匹配 `FileErrorKind`，升级时需增加 `ReadOnly` 分支。标准库文件系统适配器会区分操作系统返回的只读文件系统与权限不足。

归档和其他虚拟文件系统由宿主通过 `EngineConfig::filesystem` 或 `Vm::set_filesystem` 安装。驱动负责相对文件名的工作目录和绝对名的解析，以及显式指定 `no-truncate` 时保留写入区间以外的字节。项目 ZIP 合同测试使用 Python 3 标准库生成和重开测试归档。

## 结果、错误和资源

Evaluation.output是显式标准输出，values为缓存的write摘要，objects保留类型化Root。
取得外部文本时使用printed_values处理每个值的打印失败。类型化结果成功与某个
循环值不可打印分别处理。Scheme的exit返回宿主退出状态，CLI才将其转为进程退出码。

宿主可以调用 `Evaluation::try_clone()` 复制一次求值的类型化根、文本、输出和诊断。复制成功时根仍指向同一批 Scheme 对象。分配失败时返回 `ErrorKind::Resource`，恢复内存后可从原结果重新读取。`Fiber::result()` 和 `Execution::wait()` 在读取成功结果时使用相同的可恢复复制。对已失败执行的重复读取和 `SchemeExecutor::termination_failure()` 在内存不足时仍保留原错误类别和共享 cause。远端逐次拒绝了 12 组读取操作中的 84 次实际分配。[故障注入记录](progress/evidence/jvm-release-e49b54a-r01-host-results-review/report.json)

Error.kind用于类别判断，span及call_trace用于诊断；cause可能含宿主私有信息，
不得直接将其发送到不受信任客户端。suppressed保留额外清理失败。打印消息和
内部指令数量不能替代对标准条件、值束、身份及副作用的兼容验证。

CompilationInspector的展开观测支持标识符的引用与绑定关系；身份编号只在该次结果内
有意义，不是跨VM或跨运行的持久ID。`generate-temporaries`名字拼写未指定，JVM使用
随机UUID，因此对照时须先验证完整结构、重复引用和新鲜性，再比较身份关系。
普通展开文本不作名字归一化。调试器对受管堆对象使用稳定槽身份；立即字符没有JVM
对象分配身份，调试显示编号、内部类型名、Rust字节码文本和宿主Display不是标准
Scheme的可移植表示。Scheme值束、`eq?`/`eqv?`合同、源摘要/位置和不执行用户代码的
检查边界仍须分别验证，不能用上述表示差别解释实际语言值或I/O差异。

ResourceLimits显式约束累计逻辑分配、源码、续延快照和工作量；GC不退款。
Resource是预算失败，Restriction是已公开固定实现上限，取消及fatal也有各自类别。
Resource、取消及fatal不能通过普通Scheme guard绕过；Restriction可按标准条件处理。
预算不是allocator已保留的物理内存，
不表示所有Arc、Box、String或错误构造均可在持续物理OOM后恢复。

已实现部分增长前预留、实际分配失败传播及同VM恢复，完整边界见
[内存失败合同](MEMORY-FAILURE-RECOVERY.md)。MCU仿真的fail-stop是独立终止策略，
不能描述成同VM恢复、硬件复位或watchdog合格。板级预算、长期运行和真实设备验收
继续由对应任务承担，不以API说明或主机测试替代。

错误返回后，VM还保留待退休的帧、动态上下文、诊断帧和参数/结果负载。公开维护入口先
分片释放它们再GC；即时终态和失败调试环境保持。Root调用和内部同步展开入口可能同步
处理旧负载，拒绝时保留负载以便重试；源码提交在read_slice维护完成之前不发布新绑定。
该实现不增加新的宿主公开签名，也不承诺任意Drop、原生回调或全部错误路径的固定时延。

原生完成/失败后仍拥有的中间状态现先交接再退休；后继可继续保有执行身份，旧操作
不会重新执行。维护不增加语言指令计数，分片调用次数可能增加；公开宿主签名不变。
错误中已经交给堆却接纳失败的容器、宿主列表写入后的restart和任意宿主Drop仍有独立
清理边界。当前6313项核心证据不能替代最终完整发行或全域低内存保证。

宿主改写列表后，正在进行的list->vector/append/apply会保留已积累的旧值，在后续
advance片中每次清理至多64项，再按最新列表重启。apply固定参数不会丢失；重复写入
不覆盖旧所有权。清理不申请存储，普通调度片仍计入VM指令数；首次pair页编辑可能需要
独立分配。ListCopy在旧值清空后释放原容量，缩短后的结果不会继承旧大缓冲区。

ListCopy的上述容量释放也覆盖“已完成验证并预留结果缓冲、尚未复制首项”的阶段；
标记按capacity判断，不能仅以len为0跳过旧缓冲退休。新增宿主缩短列表回归已通过。

旧调试快照和索引在原替换时点交接给分片维护；当前失败快照和inspect局部变量继续保留。
新源码提交后可能先返回若干Yielded清理旧调试容器，这些片不计Scheme指令；没有新增公开
方法或改变Root调用原快照可见性。显式同步GC可一次排空，分片GC按64条目推进。
SourceSpan子树、分配器释放时间及宿主主动Drop仍按GC-SCHEDULING中的范围边界解释。

GC失效后，分片维护可先返回若干Pending/Yielded清理旧Plan根队列，每片最多64根，
这些片不计Scheme指令。取消/错误保留余项，后续维护可接续；同步GC经相同循环排空。
公开API不变；堆游标/来源与执行重置仍按GC-SCHEDULING中的开放范围解释。

失效后分片维护也可先清理堆收集游标持有的根队列，每片最多64根；旧根清完后才开始
新扫描，清理不执行Scheme。取消保留所有权，下一次维护可重试；同步GC走相同循环。
共享来源树的析构仍是开放边界，不据此承诺整个GC或错误出口的固定墙钟时延。

续延扫描游标被撤回时，其最后来源也可进入分片维护；初次交接不分配，后续每片最多
64次退休操作。新增退休工作链受Heap剩余配额约束，拒绝/取消可重试。默认公开API
不变；test-support新增真实故障夹具。语法来源和完整账本仍按开放范围解释。

字节码函数退休中的来源位置图已按节点分片，工作链配额拒绝保留所有权，取消后可
重启清扫。默认宿主API不变；test-support新增SourceRetirementProbe。宿主直接
Drop来源图及其它语法树仍按开放的.673/.625合同解释，不能承诺所有析构均有界。

语法游标最后来源、堆语法槽与字节码复杂操作数已纳入分片维护。撤回后可能增加
Pending/Yielded清理片，清理不执行Scheme，不计Scheme指令。工作区拒绝保留所有权，
默认公开API不变；test-support新增SyntaxRetirementProbe/SyntaxCursorProbe。
完整来源账本、执行重置/发布拒绝及宿主直接Drop仍按开放范围解释。

执行重置的宽旧帧、动态上下文和参数结果可产生维护Yielded；维护不执行Scheme。
续延目标的结果交付可跨片，仍保存在现有GC根，不额外计Scheme指令。空/单值旧结果
保持固定成本快路，耗尽的新指令预算先报错。旧重置与错误清理各自保留，不覆盖来源。
默认API不变；test-support增加ResetRetirementProbe。其余返回链、完整账本及墙钟
时延按GC-SCHEDULING中的开放范围解释。

返回控制链可产生额外Yielded：Preserve、HandlerExit与可继续异常返回每个调度单位
处理一个控制帧。交付维护不增加Scheme指令计数，保留多值/钩子顺序与GC保活，
取消仍优先检查。默认宿主API不变；test-support新增DeliveryRetirementProbe。
小栈证据仅覆盖指定返回和销毁路径；全部动态处理器和失败出口的边界仍在验收。

动态处理器替换与非尾部移除也可产生维护Yielded；完成更新及旧风退休后才调用
下一钩子。该维护不增加Scheme指令计数，待追加处理器保持GC根，取消仍优先。
嵌套展开的同步入口先完成外层待定更新。默认API不变；test-support新增
DynamicUpdateProbe。64个操作单位不等于固定墙钟时长，任意分配器和宿主Drop
仍需按目标验证，失败出口优先级的剩余审查由.679跟踪。

## 栈接纳失败后的负载（2026-12-14）

三类内部栈入口在配额或分配拒绝后保留输入至维护，不同步销毁整个负载。错误类型、
入口检查顺序、已收费规则与操作数计数保持原合同。Resource/Cancelled/State直接终止派发，
不会调用Scheme异常处理器；后续维护可再次失败并恢复。无需宿主API迁移。
6文件（含1个新模块）、432项来源同摘要；std1843/no_std1462共3305项相关回归及4门禁通过。新增11方法，std11/no_std10。
这不代表所有返回局部负载或同时失败的动态更新优先级均已验收。

## 返回与跳转局部负载（2026-12-14）

返回与跳转局部所有权（T04-03.681）已验收。deliver用Option保存未消费的frame与values，
所有退出汇合后交给RetiredReset；transfer保留target、values与进入上下文，装箱先分配
空Continuation，成功后才移走真实目标。失败不能在FallibleBox内部同步销毁大目标。
返回只处理一个控制帧；transfer只安排后续钩子或延期返回，不递归调用自身，因此每层
同一次派发最多接纳一组返回局部和一组转移局部。旧钩子结果与目标参数使用不同槽，
可以同时存在。嵌套激活独立；下一派发先清理。捕获非致命错误后先完成退休再调用Scheme
处理器，取消优先。相关工作区可失败并恢复，直接Drop沿用非递归退休。

6文件（含2个测试支持模块）、434项来源同摘要；std3505/no_std3124共6629项相关与语言回归及4门禁通过。新增10方法，双配置各10。
无需宿主API迁移。退休增加维护片，不增加Scheme指令数；底层Vec预留与任意宿主Drop无固定墙钟保证。

## 动态后继接纳与延期诊断（2026-12-14）

动态更新后继接纳（T04-03.682）已经完成限定验收。WindExit与续延退出/进入wind先将
后继目标、参数、进入上下文和钩子移入DynamicUpdate.Successor；Charge、Count、Reserve、
Compact、Trim、Append、Reverse完成后，才进行目标装箱、控制帧接纳及钩子发布。
保留原先Work/Allocation/Dynamic stack优先于目标装箱和Frame错误的顺序。目标仍先装箱
空Continuation，分配成功后才移动真实内容。延后接纳也执行max_frames/max_stack统计和
操作数上限检查，不增加Scheme指令数，不提前执行钩子。

延期负载属于活根：统一Control游标遍历目标代码/环境、参数、进入上下文和钩子。取消、
错误和重置无分配交接完整RetiredUpdate，工作区按现有退休预算核算；每维护片至多推进
64个退休单位。普通返回和tail/native调用的诊断帧保留到延期更新结束，原错误仍有调用
位置与堆栈；成功后的诊断负载也分片退休。直接Drop使用非递归路径。
这不承诺底层Vec预留和任意宿主Drop的硬实时时长，也不替代剩余原生后继与完整资源账本。

12文件（含3个新模块）、437项最终来源；std3514/no_std3132共6646项相关与语言回归及4门禁通过。新增9方法，std9/no_std8。
本批不改变宿主公开API。运行片可能先返回Yielded完成维护，再返回原有错误；调用方应按RunState驱动。

## 调用入口所有权限定验收（2026-12-14）

8文件（含1个新模块）、438项来源已接入正式；std1865/no_std1483共3348项相关回归及4门禁通过。新增6方法，双配置各6；完整语言与发行待后续合批。

调用入口在类型/arity检查、闭包绑定、legacy宿主导出及native根注册期间保留原始参数Bundle。
native::invoke与record Native::call改借用切片，Roots::keep_many接受精确长度迭代器，逐项注册引用，不新增一份参数Vec。
一次invoke最终退出时仍持有的宽参数交给当前activation的固定退休槽；不增加申请，后续维护每片至多64个退休单位。
闭包环境、返回值与挂起宿主继续按原根合同存活；维护不增加Scheme指令数。Rust宿主公开API不变。

本项仅覆盖调用入口原有参数的生命周期，不宣称所有宿主内部临时容器或用户回调析构有硬实时上限。
已转移给primitive接收方的参数、WorkResult发布和Apply循环属.685/.686与.666；物理/累计逻辑账本及完整发行仍保持开放。
最初真实拒绝的SIGABRT来自测试回调vec!；改用try_reserve_exact并保留14类入口后复验通过，r04/r05失败原件保留。
