# 完整执行计划与兼容门禁

> 2026-11-20起当前权威任务状态迁至[TASKS.md](TASKS.md)，完整新执行计划见[EXECUTION-PLAN.md](EXECUTION-PLAN.md)。下文旧候选通过和勾选是历史记录，不适用于最新JVM目标。2026-11-21的r20全部4236原断言通过，r07完整885项差分通过；后续修复候选仍需独立复验，逐文件review、人工映射复审及工业目标尚未全部完成。

目标是完整复刻冻结 Java 实现的标准语言行为，形成适合嵌入 Parrot 的 Rust 语言产品。所有阶段必须保留可复现证据。此计划中“基础完成”与“产品完成”严格区分。

## 当前状态

截至 2026-11-19，已建独立 workspace，实现 Reader、编译器、字节码 VM、受管堆、数值塔、闭包、尾调用、多值、动态控制、条件、记录、容器、宏、库阶段与宿主接口。冻结 Java 基线的 2202 条审计断言、231 例完整差分及补全探针后的工程门禁 11/11 均通过；Rust 1.85 和 1.93 的 workspace、no_std 全测均通过，详见 PROGRESS.md 及证据文件。

本清单的勾选表示已有实现并通过当前基线对应测试，不表示规范全部输入已被穷举证明。规范追踪、性能、硬件和发布工程有各自的未完成条目，不把它们混入语言迁移百分比。

编译和测试可在本机或远端隔离环境 `${SCHEME_REMOTE_HOST}:${SCHEME_SSH_PORT:-22}` 执行。详见 [远端构建说明](REMOTE_BUILD.md)。

最新远端完整差分为 **231/231 通过、0 失败**。Java 语言测试审计包含 **58 个文件、641 个测试方法、2202 条断言**；其中自动生成 **957 条 Rust 测试**，人工映射 **1245 条断言**，未登记迁移 **0 条**。原始循环的全部输入仍由对应 Rust 测试运行，不能把循环轮数当作原始断言数。逐断言最终通过状态以 `java-tests-rust.json` 为准；最新进度见 [PROGRESS.md](PROGRESS.md)。

新增回调 Reader 的标量与复合 datum 对照、Java Random(731) 的 50 轮 Unicode 转码、端口重置、预算和最大帧测试。原生批量端口操作计入执行预算；修复存活堆超过半堆后的逐指令重复 GC。资源收费不等于原生调用已经可暂停或满足硬实时要求。最新原始结果分别见 `docs/evidence/java-tests-rust.json` 与 `differential-full.json`；完整质量门禁另见 `rust-verification.json` 的执行时间和源码哈希，不沿用迁移前的本机报告。

过程式宏、语法对象、库阶段、展开重入、Java 浮点打印、文件及标准流、源跨度和调试工具均已有实现与对应测试。剩余工程目标主要是长期代码对象回收、完整内存账本与分配失败恢复、真实 Parrot 版本适配和设备实测。早期旧 JAR 已发现落后于源码，因此当前基线为冻结源码隔离重编译。

`compat/java-baseline.json` 保存所有基线标准库导出项；每个初始状态均为“待逐项差分验收”。注册了一个过程、允许一个 import 或测试了一个正例，都不能把该过程的完整语义标为完成。

## M0：隔离、基线与工程

- [x] 独立项目名称、目录、Cargo workspace 和构建缓存。
- [x] 核心依赖任意精度数值、libm 和 SHA-256 库，不依赖 Android 或实时 Parrot 源码。
- [x] 冻结 Java core/cli 源文件、资源、测试语料和执行 JAR 的 SHA-256。
- [x] 从权威 libraries.properties 提取每个库的语法和过程清单。
- [x] 同源码探针分别比较 output、values、error code、exit status。
- [x] 差分失败不跳过，完整门禁返回非零退出。
- [x] 把 Java 全部 JUnit 语言断言迁移为自动语料、运行时测试、内部单测、静态合同和独立进程合同；共同覆盖 2202 条审计断言。
- [x] 使用冻结源码、资源和固定依赖在 Rust 目录独立编译 Java 语言核心及探针，保存全部 class 哈希；旧 JAR 不再作为执行基线。
- [ ] 独立 clean 构建两次验证产物逐字节可重现，并补充正式 Java 发布包溯源。
- [ ] 标准规范条目、导出项、实现位置、测试 ID 和证据建立双向追踪。

验收：所有标准导出均有唯一能力记录；Java 更新只触发显式基线审查，不自动改变兼容定义。能力记录必须区分未实现、实现中、局部测试通过、完整验证四态。

## M1：Reader、对象、基本编译与 VM

- [x] 基础外部表示、注释、缩写、UTF-8 字节错误偏移、读取上限。
- [x] 内部核心绑定与普通符号分离，派生语法不受同名变量捕获。
- [x] 环境共享、闭包、递归单元、初始化顺序和未初始化错误。
- [x] 显式帧和尾调用；10 万次求和与尾位置 apply 回归。
- [x] 基础列表、字符串、向量、字节向量及字面量不可变检查。
- [x] 循环对象标记清扫、槽位复用及失败修改原子性测试。
- [x] 固定 Unicode 15.1 分类、大小写及规范化数据；Reader 初始/后续字符分类使用固定表。
- [ ] Reader 全词法规则、数字语法、行结束和字符串续行的规范逐条验收。
- [ ] 源跨度、展开来源和字节码位置映射。
- [x] 编译后字节码控制流验证、操作数栈路径和指令字段静态类型测试。没有对外字节码模块格式，损坏外部模块验收不适用。
- [ ] 代码对象 GC、长期重复编译的稳定内存验收。
- [ ] 全内存域资源账本、可恢复分配失败、GC 分配慢路径和临时 root。

验收：正反例都与 Java 对照；百万级随机 Reader 输入不 panic；活跃堆和帧有界；OOM 不破坏 VM，或按明确的设备故障策略退出。

## M2：全部语法、卫生宏与库阶段

- [x] 基础定义、分支、lambda、let 系列、短路、cond/case/case-lambda。
- [x] 基础多值、let-values/let*-values。
- [x] do、assert、quasiquote/unquote/unquote-splicing，包含多表达式插入和静态字面量折叠。
- [x] syntax object：datum、卫生上下文、source、phase、原始标识符身份。
- [x] syntax-rules：列表/向量/点尾模式、嵌套省略号、维度检查、字面标识符绑定比较、模板构造。
- [x] define-syntax、let-syntax、letrec-syntax、identifier-syntax。
- [x] syntax-case、syntax、with-syntax、quasisyntax、unsyntax；过程式 transformer 与 fender。
- [x] datum->syntax、syntax->datum、identifier?、free/bound-identifier=?、generate-temporaries、syntax-violation。
- [x] 可变 transformer、缓存 syntax 输出、跨宏调用身份、受控捕获和嵌套 transformer。
- [x] 统一定义上下文：展开后定义拼接、前向引用、表达式后定义拒绝。
- [x] library 声明、export/rename、import only/except/prefix/rename/for、版本和 phase/meta 级别。
- [x] 库访问与实例化分离、阶段隔离、共享展开状态、循环依赖、重复导入和库缓存。
- [x] environment/eval 与受控库解析，展开期间重入 eval、续延和异常。

验收：Java SyntaxRules/SyntaxCase/Expansion/LibraryPhase 测试逐条共享；所有基础语法在宏重命名和词法遮蔽下保持绑定语义；宏展开受资源限制且可取消。

## M3：完整数值塔和 Unicode

- [x] 任意精度整数、有理数、基础 f64、精确混合比较。
- [x] 基础符号零与常用浮点打印形式对照。
- [x] 精确/非精确复数及矩形、极坐标解析和构造；精确性传播与身份。
- [x] 数值谓词、整除家族、gcd/lcm、round/floor/ceiling/truncate、rationalize、integer sqrt。
- [x] sqrt/expt/exp/log/三角函数及反三角函数，分支切线、负实轴、无穷、NaN 和 signed zero。
- [x] 超出 f64 范围的精确大数缩放算法，极小值与次正规数边界测试。
- [x] fixnums 全库：位宽合同、边界、溢出条件、carry、多值运算。
- [x] flonums 全库及 no-infinities/no-nans 条件；基线浮点边界测试。
- [x] bitwise 全库：负数无限二补码、位区间、旋转、巨大移位和资源预检。
- [x] number->string/string->number 签名、进制、精度和 Java 显示边界。
- [x] Unicode 大小写、foldcase、分类、规范化及与 Java 相同版本的数据。

验收：全部 Java 数值边界语料；精确结果逐值相同，浮点按照共同合同比较并保留位级证据。标准程序可观察的打印差异不得被测试器容差隐藏。

## M4：完整动态控制、异常、记录及数据标准库

- [x] 基础 call/cc、多次调用、跨 eval 保留、与多值的简单组合。
- [x] dynamic-wind、异常 handler 链、续延公共动态上下文计算与钩子重入。
- [x] raise/raise-continuable/with-exception-handler/guard，非可继续返回时的标准条件。
- [x] 条件类型层次、复合条件、访问器、irritants/who/message、syntax 条件。
- [x] record 过程式描述符、parent/protocol、nongenerative、opaque、sealed 及继承合同。
- [x] define-record-type 和 define-condition-type 卫生展开。
- [x] lists 全库及全部组合访问器；map/for-each/vector-map/string-for-each 的 VM 回调帧。
- [x] sorting 稳定性与用户比较过程的续延/异常交互。
- [x] hashtables 自定义 hash/equivalence、碰撞、可变性、拷贝及回调取消。
- [x] enumeration 全库与 define-enumeration。
- [x] r5rs delay/force 与标准环境兼容接口。

验收：控制转移矩阵覆盖普通返回、异常、退出、取消和多次续延；所有容器回调既能让出调度，也不能遗失 GC 根或动态上下文。

## M5：完整字节向量、端口和程序环境

- [x] 基础 octet 构造、读写、填充、拷贝和列表转换。
- [x] 整数端序、原生端序、IEEE single/double、任意宽有符号和无符号读写。
- [x] UTF-8/16/32、BOM、非字符、错误处理、行结束和 transcoder。
- [x] 文本/二进制内存输入输出端口、当前位置、lookahead、EOF、关闭、flush。
- [x] datum 读取器与端口增量输入、跨块 token、长自定义 datum；流式 Reader 累计缓冲限制另见架构文档。
- [x] 所有 custom input/output/duplex 端口，部分读写与零进展处理。
- [x] 回调端口上的 handler、续延、关闭、取消和 I/O 条件。
- [x] 能力注入的 files/io simple/programs：command-line、文件过程、标准流、exit。
- [x] 无 OS 环境的确定能力缺失条件与可注入内存文件系统。

验收：标准端口签名和副作用与 Java 一致；相同输入字节产生相同文本与异常；MCU 无隐式 OS 依赖。

## M6：宿主扩展和正式 Parrot 适配

- [x] 同步 Rust 函数注册、有状态闭包、拥有所有权的 datum 边界。
- [x] VM Send 合同和 Actor 分片示例，不修改实时 Parrot 仓库。
- [x] NativeLibrary 导出描述、版本与参数合同；能力通过显式注入提供。
- [x] 长期 Root、VM 身份、GC 可达性和销毁机制；私有堆索引不暴露给宿主。
- [x] std 异步 native、类型化外部对象、取消、清理和过期恢复合同。
- [ ] 全原生过程成本审计、可暂停大数/GC/编译阶段、自定义外部对象 trace 接口。
- [ ] 独立 Parrot 适配 crate，固定 Parrot 版本并建立双方独立 CI。
- [ ] Actor Execute/Resume/Cancel/Stop 协议和过期结果丢弃。
- [ ] C ABI/静态库可选适配；所有 unsafe 隔离并审计。

验收：真实 Parrot Actor 内运行、消息并发和停止竞态、宿主 panic 隔离、挂起回调恢复及 VM 销毁无泄漏。当前示例不能代替这一验收。

## M7：嵌入式与工业交付

- [x] no_std + alloc 核心设计和编译入口。
- [ ] MCU 板级 allocator、启动、链接、固件构建和真实运行。
- [ ] RK3576 实际发行版交叉链接与设备运行。
- [ ] 按库裁剪、预编译模块和代码签名；不可悄悄改变语言语义。
- [ ] 编译、GC、大数和 native 的时延预算及可分片实现。
- [ ] 小内存配置、分配失败注入、栈高水位、掉电与任务恢复合同。
- [ ] Reader/编译器/字节码/标准过程 fuzz，最小化失败样本持久化。
- [ ] 多架构、debug/release、MSRV/stable、std/no_std 持续验证。
- [ ] 长时间运行、GC 压力、代码热更新、续延保留和资源耗尽恢复。
- [ ] 性能基线、体积、峰值内存、GC 暂停和取消时延的设备实测报告。
- [x] 调试器、检查器、步进、错误堆栈、REPL 与基线测试；生成代码的精确来源追踪仍列于 M1。
- [ ] 版本策略、变更记录、许可证审查、发布包、API 稳定性和可重复构建。

## 最终交付门禁

全部标准语法和标准库导出有实现与测试；完整 Java 语料和迁移的全部语言 JUnit 通过；未解决标准差异为零。若双方共同确认有 R6RS 限制，必须逐项发布，不能标为未加限定的完整标准实现。

所有 Rust 测试、属性测试、整合测试、Parrot 实际集成、MCU 和 RK3576 硬件验收通过。资源失效路径和长期稳定性同样通过。只有交叉编译通过不能完成 M7，只通过基础差分不能完成 M2 到 M5。

当前语言基线迁移和软件门禁证据已经固定；下一阶段单独开展设备实测、实际 Parrot 适配、内存账本、长期代码回收和发布工程。语言基线迁移、规范全域和工业交付分别记录；M2 到 M5 勾选的依据是当前冻结基线测试，不能代替硬件验收或规范穷举证明。
