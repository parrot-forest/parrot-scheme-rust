# R6RS 声明与 Rust 测试双向索引

## 当前 JVM

当前 JVM 快照为 `be9e30cb`。本轮非业务测试有 1,450 个 JVM 方法、4,638 条迁移断言。Rust 双配置 7,515 项通过，1,380 个共享程序的结果与独立修正后的 JVM 一致。见[本轮语言回归](../progress/evidence/workspace-table-snapshot-20261215-r01/report.json)和[索引复验](../progress/evidence/standard-index-table-snapshot-20261215-r01/report.json)。

[当前双向索引](r6rs-current-index.json)覆盖 748 个声明和 493 条义务。义务中有 468 条要求、9 条建议、16 条实现政策。此索引证明测试映射及本轮执行结果，仍需另行裁定完整 R6RS 符合性。

- 查过程或语法时，在 `declarations` 中搜索签名，沿 `evidence` 查找正反例方法。
- 查条款时，在 `obligations` 中搜索编号。例如 `CORE-ASSERT-TRUE-VALUE` 给出断言成功时的返回值规则。沿 `methods` 和 `method_assertions` 可找到对应的 Rust 测试。
- 反查测试时，在 `rust_test_entries` 搜索测试名。本轮共核对 8,426 条关联，涵盖 1,220 个标准工作区测试和 4 个独立探针。探针合计运行 18 个进程。

## 历史快照 e97107c

当时的 JVM 提交为 `e97107c`。索引覆盖 748 个声明、493 条规范义务和 1,224 个 Rust 反向测试入口。原版与确定性 JVM 各通过 1,450 个方法。Rust 通过 4,637 项迁移断言，1,380 个共享程序在当时的 Rust 上重放，结果与同一 JVM 的已验记录一致。[规范义务](../progress/evidence/power-strict-e97107c-r01-memory-line-standard/report.json) · [共享程序](../progress/evidence/power-strict-e97107c-r01-memory-line-replay/report.json)

针对 R6RS §4.1 和 §4.2.1，JVM 和 Rust 均以 Unicode 15.1 官方数据核对每个标量的空白、分隔符、字符串续行空白和行尾规则，并实际读取标识符及相邻整数。逐标量分类 4,448,256 项，源码边界 19,098 项。[Rust 探针](../../tools/official_unicode_reader_probe.rs) · [验收记录](../progress/evidence/jvm-reader-lexical-8968ea3-r01-rust-ucd/report.json)

判环表扩容失败后，三个公开语法过程返回资源错误，同一 VM 可回收垃圾并重新求值。双配置实测 60 次分配拒绝。完整工作区通过 std 3,497 项、no_std 2,929 项。[内存恢复](../progress/evidence/jvm-reader-lexical-8968ea3-r01-syntax-cycle-recovery/report.json) · [Cortex-M7 仿真](../progress/evidence/jvm-reader-lexical-8968ea3-r01-syntax-cycle-m7/report.json)

生成临时标识符时，普通列表和语法列表均通过逐次分配拒绝测试。失败保留原绑定，回收后可在同一 VM 重试。两种配置共验证 112 次拒绝。修订后完整工作区通过 std 3,499 项、no_std 2,931 项。[恢复记录](../progress/evidence/jvm-reader-lexical-8968ea3-r01-temporary-storage-accept/report.json) · [七组同源码验收](../progress/evidence/jvm-reader-lexical-8968ea3-r01-temporary-storage-verified-source/report.json)

## 标准库总则与跨阶段示例

30f0904 相对 1c99966 变更八份规范清单和一个核验脚本，新增 11 个规范义务，移除 0 个。可以按条文查看正反例、JVM 方法和 Rust 测试入口。[新增条款及测试](r6rs-library-delta-30f0904.json) · [变更核对](../progress/evidence/jvm-library-obligations-30f0904-r01-standard-delta/report.json)

**SN-07** 的 `fxbit-set?` 按符号扩展读取任意非负 fixnum 位号，包括 `(greatest-fixnum)`。`fxcopy-bit` 的位号满足 `0 ≤ 位号 < (fixnum-width) − 1`，写入值为 0 或 1。写符号位会引发断言条件。

**SN-08** 的 `fxrotate-bit-field` 在半开区间内向高位旋转，次数可以从零取到位域宽度，含两个端点。空域旋转零次和旋转整域宽都返回原值。例如 `(fxrotate-bit-field 42 1 5 4)` 返回 `42`。原版 JVM、确定性 JVM、原生 Rust 与 AArch64 仿真运行了同一份 20 例边界程序。[官方勘误](https://www.r6rs.org/r6rs-errata.html) · [边界验收](../progress/evidence/jvm-fixnum-70823a5-r01-boundary-programs/report.json)

`(assert 42)` 返回 `42`。表达式只求值一次，可变对象保留身份，假值触发 assertion 条件。义务 `CORE-ASSERT-TRUE-VALUE` 关联两个上游方法的十处断言。[Rust 用例](../../crates/scheme/tests/support/java_core_control.rs)

远端复验时，将同一批次登记的标准报告与迁移报告传给导出工具。工具会核对两份原件、JVM 快照和源码身份，并要求写入新文件。[索引导出工具](../../tools/export_current_standard_index.py)

## 历史逐项复审

本文件在指定远端由冻结规范资料生成。关联测试已在固定迁移报告执行，
但继承的 JVM 映射仍需逐条语义复审，不能由索引数量推导实现完成率。

参考提交：`3d52ab363387b18415b5e49b2401c0f810ca2ea2`。固定迁移报告：`docs/progress/evidence/reader-located-review-20261201-r01-migration/raw.json`。

完整实现、正反例方法、Rust测试名称和反向索引见同目录JSON。

403项义务中的逐项复审记录：403/403；其余仍待复审。
声明逐项复审记录：748/748；有限条目通过不裁定完整标准符合性。

## 已发现缺陷

### LOCAL-SYNTAX-BINDING-LIMIT-AND-VALIDATION-ORDER

已修复并专项复验。逐分支核对JVM localSyntax：let-syntax/letrec-syntax先检查绑定列表长度，超过128应报告Restriction，再验证各绑定元素。Rust install_local_syntax漏检，12项双VM基线只有6项通过，129/256绑定错误接受且非法首元素的错误优先级不同。独立r04候选添加解析元素前的128限制，12项复验通过并增加两项永久回归；本记录先保持开放，合并后须同源完整迁移、差分、工程及专项退出，再关联正式修复证据。128是公开实现限制，不是R6RS要求的固定数值。

复现批次：`local-syntax-limit-20261126-r01-baseline-failed`；修复批次：`standard-local-syntax-library-install-recovery-20261201-r01`。

### TRANSFORMER-OUTPUT-PER-CONVERSION-WORK-LIMIT

已修复并专项复验。逐分支审查Compiler.ExpansionSources及SyntaxObjects.Output发现Rust输出转换沿用编译器累计expansion_work，而JVM每次转换单独限制100000节点。动态生成99995元素向量时JVM成功返回长度，Rust提前Restriction；旧r01夹具多右括号，两端Reader失败的相互一致不能作目标验收，原件和范围更正均保留。r02独立阈值假设的99997边界仍需按Output.value与Output.datum双入口实际计数核对，但99995成功/失败是独立真实差异。后续修复必须分离每次输出和来源复制的固定节点限额，保留共享ResourceBudget累计收费、取消、循环检测、深度政策及错误后同VM恢复，不能简单提高全局限额或删除反例。此处登记开放，未将独立候选或旧宏任务裁定作为新缺陷修复证据。

复现批次：`expansion-source-boundary-20261126-r02-failed`；修复批次：`standard-expansion-output-expansion-capture-20261201-r01`。

### EVAL-DATUM-EXPORT-NATIVE-STACK

已修复并专项复验。宿主导出增加计费后，递归转换函数的原生栈帧扩大；原人工迁移的150层运行时begin数据在eval转换中，尚未正常报告固定128层限制就发生线程栈溢出，510项运行时套件及intrinsic独立探针均中止，完整失败源码和报告保留。转换改为显式Vector/List构造帧，car和点尾增加深度，cdr链保持同层；维持从左到右遍历、活跃路径循环检查和共享无环重复导出的规则。原深层eval及宏递归两个限制场景以当前来源单独复跑成功，限制仍由调用处处理器捕获；标准九项另包含256KiB原生栈下128层向量导出，原预算和Unicode/循环/GC恢复保持。此处仅裁定导出遍历栈回归，不证明任意输入、Reader/Compiler或所有物理OOM已可恢复，完整迁移与工程另行验收。

复现批次：`java-migration-host-boundary-20261126-r01-stack-failed`；修复批次：`standard-deep-eval-mcu-reader-slices-20261201-r01`。

### COMPLEX-EXP-NONFINITE-AND-SIGNED-ZERO

已修复并专项复验。公共复数exp非有限51组初轮41通过，扩大至含负NaN和实轴指数溢出的80组后旧Rust62通过。十六处差异为负无穷配非有限虚部应返回有符号零、正无穷或NaN实部配零虚部应保留零，以及有限实部溢出时虚部零不能乘无穷成为NaN。公开入口按同版Apache特殊分支适配，内部幂内核独立保留；修复后78/80，剩exp(1±0i)两处有限实部末位差异另立开放发现。直接公开VM测试23个显式预期组合、拒绝非数和逐次同VM恢复，std/no_std分别执行，不以78/80失败报告当作完整修复通过。NaN仅比较类别；编码输入负NaN以避免词法NaN符号政策混同。

复现批次：`complex-exp-special-20261124-r01-failed`；修复批次：`deterministic-exp-direct-ownership-20261126-r02`。

### GENERAL-EXP-MATH-LIBM-BITS

已修复并专项复验。原普通Math.exp与Rust libm在exp(1±0i)及实数exp(1.0)相差1ULP，扩大8218输入保留六处失败。2026-11-24用户选择独立修正补丁并统一确定性行为；正式JVM合并补丁让普通exp及复数有限路径使用StrictMath，Rust保留确定性libm。正式三端数值复验普通8218、复数338和特殊80分别逐位通过，固定500位mpmath预期按原健康界限复核，不放宽正式差分。共享exp(1)预期显式由0x4005bf0a8b145769改为0x4005bf0a8b14576a，旧程序及失败仍在固定批次。std/no_std直接回归及1299项JUnit通过；完整迁移与工程另记，不将此有限专项提升为全域正确舍入或工业交付。

复现批次：`complex-exp-special-20261124-r02-failed`；修复批次：`standard-general-math-mcu-reader-slices-20261201-r01`。

### LIBRARY-RESOLUTION-CUMULATIVE-LIMITS

已修复并专项复验。Libraries逐分支审查确认固定128层依赖、1024声明检查及10000解析工作共用计数器。修正首轮数字库名和声明计数夹具后，十组仅六通过；扩大为十三组又确认外层for不额外计数，以及动态environment克隆编译状态时遗漏累计上限。六处差异包括依赖超限误作Resource、三种声明/导入组合超限仍接受、1025声明被接受和动态环境无法在4999次成功后拒绝。动态循环首轮每次嵌套guard导致双方先耗尽资源，改为单个外层guard及高逻辑预算后JVM返回4999，Rust缺上限而超时，原件均保留。Rust用Realm共享Arc原子计数、饱和递增、外层for不占步骤、固定深度Restriction和声明Library修复，主目录十三组双VM正式复验、std/no_std各三项计数单元及同VM失败恢复通过，完整迁移r18六阶段4236登记点通过。版本约束78组另验直接Reader与动态datum转换的深度优先级；首轮夹具错误原件保留。固定阈值属于冻结实现政策，不推导R6RS统一容量、全域OOM、低栈安全或版本约束全输入已验收。

复现批次：`library-limits-20261124-r06-failed`；修复批次：`standard-library-expanded-library-install-recovery-20261201-r01`。

### DEFAULT-ENGINE-FILESYSTEM-CAPABILITY

已修复并专项复验。冻结JVM默认Engine提供操作系统文件能力，Rust默认Vm也提供，但EngineConfig派生Default后filesystem为None，导致Engine和Interaction的三种只读文件操作均错误返回Unsupported，共六处差异。std专用EngineConfig改为显式Default注入OsFileSystem，三组十八项观察全部通过；显式filesystem=None继续撤销能力，显式OS能力及Vm行为保持一致。新增直接回归验证Engine、Interaction、撤销能力及失败后同VM计算42；no_std不编译Engine模块，独立测试只检查默认Vm拒绝OS文件并恢复。默认注入是冻结宿主兼容合同，不表示R6RS强制所有嵌入设备有OS、文件沙箱或任意路径访问授权；真机及全域OOM仍独立验收。

复现批次：`engine-file-policy-20261124-r01-failed`；修复批次：`standard-engine-file-policy-reader-inline-scalar-20261201-r02`。

### PORT-READ-ALL-CAPACITY-AND-LOOKAHEAD

已修复并专项复验。PortOperations逐分支审查确认冻结全量读取只消费1048576单元，再以前瞻检查是否超限。生成式二进制和文本自定义输入避免夹具先触发容器构造上限，八组中六个边界通过，两个1048577超限输入在Rust错误返回更长结果并消费最后单元，JVM抛可捕获限制且保留该单元。修复原生计数、限额后前瞻和Scheme回调收集包装后八组通过，直接回归核对异常捕获、后续字符及同VM恢复。原生解码优先及长行容量另有专项；固定容量和超限消费位置属于冻结兼容政策，不把它提升为R6RS统一容量或全部资源失败保证。修复候选仍需完整迁移和工程复验，本条待最终证据绑定。

复现批次：`port-read-limit-20261124-r03-failed`；修复批次：`standard-reads-ports-hashtable-demand-20261130-r01`。

### COMPLEX-INVERSE-LOG-DIVISION-RANGE

已修复并专项复验。ComplexNumbers独立极值十四场景仅二通过，其中十一处为Rust独有：极大虚部asin/acos溢出或错符号，极大和极小虚部atan丢非零分量，双极大分量log先hypot溢出，极小除数的有限商在中间相加溢出。按Apache Commons Numbers Complex1.2移植指数缩放除法、补偿平方和log1p、Hull反三角和分区atanh，十三数学场景通过。直接测试另外核对近轴小分量、解析常量相对误差、非数拒绝与同VM恢复；源码移植附Apache和Boost许可，远端语言五十包及来源摘要验收通过。完整十四组仍因双方共有exp溢出失败，另设开放发现；本条仅裁定十一处Rust差异，不宣称所有复数输入逐位等价或共享缺陷已修复。

复现批次：`complex-extreme-20261124-r01-failed`；修复批次：`complex-extreme-direct-ownership-20261126-r02`。

### COMPLEX-EXP-FINITE-COMPONENT-OVERFLOW

已修复并专项复验。exp(710.0+0.7853981633974483i)数学上两分量均有限，原冻结JVM及Rust先形成无穷半径，旧失败保留。2026-11-24用户明确选择共同修正数学参考；独立JVM合并补丁及Rust公开exp先按ln2高低位规约，将三角因子尾数与指数拆开后恢复尺度，避免中间溢出，内部幂算法保持原路径。正式三端338复数组逐位一致且通过固定500位mpmath原4ULP健康预期，另8218普通及80特殊值通过，未放宽正式差分。std/no_std直接测试核对正负共轭分量精确位值、零符号、无穷、拒绝非数及逐次同VM恢复。冻结348文件只读，补丁来源、摘要与用户政策独立记录；有限专项不宣称全部复杂输入正确舍入或设备验收完成。

复现批次：`complex-extreme-20261124-r03-failed`；修复批次：`deterministic-math-ownership-20261126-r02`。

### UNARY-ARITHMETIC-IDENTITY-AND-ABS-SIGNED-ZERO

已修复并专项复验。Primitives审查用整数、浮点与负零逐项确认单参数+/*和非负abs都丢失冻结JVM保留的输入对象身份，abs另把-0.0变为+0.0；核心十四组仅三通过，十处算术差异为真实失败。数值域校验后直接返回单参+/*的原Value，abs只对严格小于零的数取负，其余保留原Value，修复十四组全部通过。直接回归增加有理数、复数、无穷、NaN及非数域错误后同VM恢复，负数abs仍产生正确绝对值。数值eq身份及abs负零符号作为冻结行为政策，不提升为R6RS对任意实现的普遍身份承诺；全域资源与普通Math兼容仍另行验收。

复现批次：`core-boundary-20261124-r01-failed`；修复批次：`standard-core-boundary-mcu-reader-slices-20261201-r01`。

### STRICT-PROGRAM-INITIALIZER-CONTINUATION-REENTRY

已修复并专项复验。Engine DEFINE审查确认显式import程序的定义初始化续延重入应在覆盖槽位前Assertion拒绝，Rust原用可重复Define并返回2。核心专项保留局部和库拒绝、合法set!对照；严格程序/库及记录隐藏定义统一复用Initialize，库在交互编译上下文也先声明槽位，VM按库canonical定位global并在写入前校验未初始化状态。十四组修复全部通过，直接测试核对严格拒绝、零输出及同VM恢复、无import宿主宽松程序仍可重入、严格程序set!合法、持久Interaction可重定义。指令诊断合同同时如实区分Define与Initialize，不由单项重入测试推导所有库初始化失败都具事务性或跨激活续延都已穷尽。

复现批次：`core-boundary-20261124-r01-failed`；修复批次：`standard-core-boundary-mcu-reader-slices-20261201-r01`。

### LIBRARY-PHASE-WRAPPER-MUST-BE-OUTERMOST

已修复并专项复验。Libraries文件审查确认for只能位于import spec最外层，不能作为only/except/prefix/rename的内部import set或另一个for的参数。独立22场景原16/22，六非法嵌套在Rust被接受或延迟为compile错误；递归解析在depth非零时直接Library拒绝，修复22/22，再扩展六种动态environment拒绝及两个合法环境求值，共30/30。直接回归六种非法形状核对拒绝前零输出与每次同VM恢复，保留合法外层for、prefix、空阶段不初始化及版本选择对照。runs仅解释已验证最外层阶段，同时对缺失参数和畸形meta作防御性Library错误，单元回归不发生panic。此修复不推导所有库深度、解析工作上限、动态environment诊断文本或多版本错误优先级都已验收。

复现批次：`library-resolution-20261124-r01-scope-corrected-failed`；修复批次：`library-resolution-20261124-r04`。

### SYNTAX-OBJECT-DEPTH-CONDITION

已修复并专项复验。SyntaxObjects逐分支审查发现动态syntax->datum/datum->syntax深度超过128时，冻结JVM为可捕获restriction，Rust为不可捕获Resource。两过程乘列表/vector乘126/128/129/256深度共十六组，旧8/16，八处真实差异；tick仅将该结构深度限制归Restriction，保留宿主分配与工作预算Resource，修复16/16。直接回归另在异常处理器遍历原输入验证叶值和结构仍在，并逐次同VM执行42恢复；固有深度是冻结兼容政策，不宣称R6RS统一深度，也不据此关闭节点数、系统OOM及来源位置任务。

复现批次：`syntax-object-depth-20261124-r01-failed`；修复批次：`standard-syntax-object-depth-syntax-reference-context-20261130-r02`。

### HASHTABLE-STORAGE-VERSION-ORDER-AND-DOMAIN

已修复并专项复验。Hashtables审查首轮夹具误用eq数字键并遗漏JVM诊断位置前缀，原件保留；改用eqv和明确消息后缀后十三组2/13，十一差异均由Rust产生。缺键delete不改变版本，真实写仍失效回调；自定义hash新entry插到已有桶尾，空桶删除后重建排末；六个公开过程即时值域改Assertion，不可变clear先于容量检查且统一message，修复13/13。直接回归五项含既有模型，新增三项核对更新/等价回调、真实写99保留、桶枚举浅身份、独立copy与snapshot、不可变内容及同VM恢复。桶次序、消息和违规回调防御是冻结兼容政策，不提升为R6RS额外要求；线性存储和全域OOM继续单独验收。

复现批次：`hashtable-storage-20261124-r02-failed`；修复批次：`standard-hashtable-storage-reader-inline-scalar-20261201-r02`。

### PORT-COUNTS-OUTPUT-LIMIT-AND-NEGATIVE-POSITION

已修复并专项复验。Ports/PortOperations审查发现内存输出只受heap_bytes限制，get-n复用最大1048575的容器长度，以及负set-port-position!误作i/o-invalid-position。首轮有一处括号夹具错误，修正后十六组仅五通过，十一处真实差异包括文本/字节输出超限、部分前缀、两种读取的合法1048576与更大数量、负位置。改为端口独立含端点1048576计数，超限Restriction，负位置Assertion；内存写入在固有限额处保留已成功前缀并先提交存储，转码底层也保留部分字节和encoder状态。专项16/16，直接回归另检查最后成功字符/字节、extract后重新写入、转码输出、负位置和超限读取不移动位置、每次同VM恢复。固定容量属冻结兼容政策，get-all/custom-line与可失败close仍需进一步专项，不用本结果关闭所有端口资源保证。

复现批次：`port-capacity-20261124-r02-failed`；修复批次：`standard-port-capacity-syntax-output-group-20261130-r01`。

### SYNTAX-RULES-SEQUENCE-REPETITION

已修复并专项复验。SyntaxRules.collect与SyntaxPattern同样限制每序列最多一段重复，Rust独立规则模式编译器也遗漏。直接和计算生成的rules两路径各七个未调用非法模式及三个合法对照，基线6/20，十四处静态拒绝差异。每序列登记repeat并拒绝第二次，修复20/20，根模式、嵌套、vector、点尾及通配均覆盖；合法独立子序列重复、嵌套维度、后缀继续允许。直接回归核对两路径七模式乘调用与未调用、拒绝前零输出、来源及同VM恢复。该检查不限制模板合法连续省略号的展平语义，identifier-syntax使用相同模式编译路径，完整宏与库阶段仍按完整候选验收。

复现批次：`rules-pattern-repetition-20261124-r01-failed`；修复批次：`standard-capture-public-library-install-recovery-20261201-r01`。

### SYNTAX-CASE-SEQUENCE-REPETITION

已修复并专项复验。SyntaxPattern.collect逐序列只允许一个重复子模式，Rust pattern_sequence原先没有该静态检查。首轮十组6/10中部分运行时无匹配掩盖静态接受，改用未调用lambda隔离后为3/10，七个列表/vector/点尾/通配/嵌套和未调用表达式都被错误接受，三个合法独立嵌套及后缀对照通过。编译期每个sequence单独记录是否已有repeat，第二次直接Syntax拒绝，合法子序列各自重复不受影响；修复十组全部通过。直接回归核对六模式乘调用与未调用、编译拒绝前无输出、来源位置、每次同VM恢复和三个正例。具体诊断文字属于冻结兼容策略，不能以运行时无匹配抛syntax替代静态拒绝。

复现批次：`syntax-pattern-repetition-20261124-r02-failed`；修复批次：`syntax-repetition-syntax-wrapper-20261127-r01`。

### SYNTAX-CASE-CYCLIC-DECOMPOSITION

已修复并专项复验。JVM在匹配列表模式前先分解整个spine并拒绝环，Rust增量匹配会提前不匹配或捕获循环尾。修正模式变量必须经syntax引用的五个夹具错误后，九组基线6/9，点尾捕获、proper长度不符及首常量不符三组真实差异固定。列表模式入口用迭代cursor遍历并检测重复堆槽，双VM九组修复通过；通配与单变量不分解输入，仍可接受循环，合法共享无环尾部和vector保持原身份。直接测试覆盖六循环模式、三个合法结构及每次同VM恢复。环输入具体拒绝与检查顺序是冻结JVM兼容策略，不扩大为R6RS对全部循环语法对象的统一强制行为。

复现批次：`syntax-pattern-cycle-20261124-r02-failed`；修复批次：`standard-syntax-cycle-syntax-subtree-copy-20261130-r01`。

### TRANSCODER-ENCODED-BYTEVECTOR-LIMIT

已修复并专项复验。TextCodecs逐分支审查发现string->bytevector只检查宿主heap_bytes，缺少冻结JVM编码完成后的1048576字节固有限额。八组双VM独立预期仅五通过，UTF8三字节字符、UTF16 BOM及CRLF扩展三组产生1048578字节时Rust错误返回结果，JVM可捕获implementation-restriction。合法边界、Latin1及空UTF16通过。编码完成后检查输出字节长度，九组修复专项及直接回归通过；达到上限后续字符不可编码时仍先抛i/o-encoding，避免提前大小检查改变错误顺序，并逐项核对同VM恢复。固定容量为冻结实现政策，不宣称所有标准实现必须同容量。

复现批次：`transcoder-limit-20261124-r01-failed`；修复批次：`standard-transcoder-limit-transcoded-retry-20261130-r01`。

### PRINTER-DYNAMIC-DEPTH-AND-UTF16

已修复并专项复验。文件审查发现Rust运行时打印递归并误用源码128深度及UTF8字节额度，动态构造256层列表被不可捕获Resource拒绝，空符号还被输出为空串。修正两处夹具后的46组双CLI旧基线仅13通过，三打印入口/三容器形态及UTF16上限共有33处差异；初轮共享长度和make-string自身上限错误分别保留，不计产品缺陷。使用显式工作栈和vector游标、活动路径检测环但允许共享无环、固定1048576 UTF16单元以及空符号Assertion；先完整render再写内存端口。修复专项46/46，直接回归覆盖20000层混合容器、128KiB线程栈16384层、typed不可打印结果、错误不改端口、取消及同VM恢复。固有限额和具体错误属于冻结兼容政策，try_reserve不等于全域系统OOM保证。

复现批次：`printer-boundary-20261124-r03-failed`；修复批次：`standard-printer-boundary-reader-located-review-20261201-r01`。

### CONDITION-PARENT-VALIDATION-ORDER

已修复并专项复验。RecordSyntax审查发现条件定义缺少JVM在创建新RTD之前的%condition-type验证，Rust直到生成predicate才检查。五组双VM中合法继承通过，普通、sealed、opaque及带同名字段的非条件父类型四组诊断不符；JVM全部符合独立预期。编译时将父RTD包装为私有条件类型检查，并统一condition-predicate/accessor的RTD域消息；错误先于新类型和构造器初始化，直接回归核对四类坏父类型及每次同VM恢复和合法字段继承。R6RS规定父为condition子类型，具体message及多错误先后顺序另属冻结JVM兼容政策，完整候选须另行验收。

复现批次：`condition-parent-20261124-r01-failed`；修复批次：`standard-record-parent-library-install-recovery-20261201-r01`。

### EVAL-UNSPECIFIED-DATUM-DOMAIN

已修复并专项复验。DynamicEval逐分支审查发现Rust把Value::Unspecified直接转换为编译器可接受的Datum::Unspecified，冻结JVM拒绝无datum表示的值。实际双CLI七类输入6/7，未指定值被错误接受，失败原件保留。仅在export_datum的eval模式拒绝该值为可捕获assertion，普通宿主export继续保留未指定值；扩展18组双CLI独立预期全部通过，包括quote/点尾/vector/嵌套/未执行分支、执行前无副作用及共享无环正例。直接回归核对九个位置和每次同VM恢复，并核对正常未指定结果仍可通过Root导出。具体错误文字属于冻结兼容策略，不宣称R6RS规定未指定值的统一表示。

复现批次：`eval-datum-domain-20261124-r01-failed`；修复批次：`standard-eval-datum-domain-mcu-reader-slices-20261201-r01`。

### UTF8-BYTEVECTOR-MALFORMED-CONSUMPTION

已修复并专项复验。标准utf8->string误用Rust from_utf8_lossy；完整或部分UTF8 surrogate编码被拆成二至三个U+FFFD，JVM将一个畸形前缀合并消费。三种UTF的35组独立预期中28通过，七处真实差异均在UTF8，UTF16/32十六对照通过。复用已由冻结JDK增量语料验证的utf8_capture::next，在有界EOF循环中逐标量计工作量，保留UTF8 BOM为数据；R6RS端口转码器的消费规则独立，不随该修复改变。后续直接回归另核对十九个字节样例、字符结果可变及输入/多结果存储独立，完整候选需重新验收。

复现批次：`encoding-boundary-20261124-r01-scope-corrected-failed`；修复批次：`standard-encoding-mcu-reader-slices-20261201-r01`。

### LIST-UTILITY-PAYLOAD-ORDER-AND-PREFLIGHT

已修复并专项复验。扩展遍历专项54组仅25通过，新增二十九处真实差异：私有%check-procedure丢who和原proc载荷，for-all/exists缺列表时丢who，fold固定first造成提前arity且先查回调，filter/partition/remp对点尾先调用两次用户回调再拒绝，JVM在回调前length校验。具体诊断载荷和错误优先级属于冻结兼容合同，不提升为R6RS强制文字；修复为直接assertion-violation、fold复用列表预检查、三个全列表筛选预检，保留find/memp/assp及谓词短路的前缀访问。直接回归补原对象身份、点尾/环上零副作用及同VM恢复，完整候选另验收。

复现批次：`list-utility-boundary-20261124-r01-failed`；修复批次：`standard-list-utility-boundary-hashtable-demand-20261130-r01`。

### BYTEVECTOR-INTRINSIC-LIMIT-CONDITION

已修复并专项复验。十四组双VM独立预期中四个上限内正例通过，十处超限错误不同：字段宽度超过8192字节或整数列表编码结果超过1048576字节时，JVM抛可捕获implementation-restriction，Rust使用不可捕获Resource直接终止。两处固有限制改为Restriction，保留宿主heap_bytes不足仍为Resource；r02专项14/14通过。直接回归检查十类超限、可变目标仍为原字节7、成功边界和每次同VM恢复。数值上限属于冻结实现政策，不声称R6RS规定统一容量，局部修复不代表全域OOM已可恢复。

复现批次：`bytevector-limit-20261124-r01-failed`；修复批次：`standard-bytevector-mcu-reader-slices-20261201-r01`。

### TRAVERSAL-ERROR-ORDER-AND-PAYLOAD

已修复并专项复验。五个遍历入口的十九组独立预期中JVM全部符合而Rust全部不同：缺输入提前产生Closure arity诊断，map/for-each先查proc而不是先查列表长度，私有%fail丢who及irritants，长度诊断文字也不同。具体条件内容和错误优先级属于冻结JVM可观察兼容合同，不声称R6RS规定全部文字。局部恢复variadic输入、先列表验证、直接assertion-violation原对象载荷及三种聚合包装的JVM调用结构，专项19/19通过；直接测试另检查vector坏回调的irritant原身份和每次同VM恢复。首次直接测试有多余闭括号，修正后通过，该夹具错误不算产品缺陷。完整迁移、差分和工程另按新候选验收。

复现批次：`traversal-boundary-20261124-r01-failed`；修复批次：`standard-list-utility-boundary-hashtable-demand-20261130-r01`。

### DEFAULT-SYNTAX-PROCEDURES-MISSING

已修复并专项复验。这是JVM默认宿主环境的兼容缺口，不声称R6RS强制无import程序。Rust bootstrap最初安装语法过程，随后重建公开global却遗漏syntax::NAMES，导致八个公开过程未绑定，十三个无import场景失败而对应显式import十三场景通过。双VM26组独立预期r01为13/26，修复最终global安装及默认标识符绑定后r02为26/26；新增直接单元核对八过程、临时身份、宏内默认引用及异常后同VM恢复。原缺import共享用例作为反例保留，另增显式R6RS程序，不删除默认环境兼容要求。

复现批次：`temporary-implicit-20261124-r01-scope-corrected-failed`；修复批次：`standard-temporary-implicit-mcu-reader-slices-20261201-r01`。

### TEMPORARY-USER-IDENTITY-COLLISION

已修复并专项复验。生成临时标识符原用temporary-N同时作为显示名、内部key和Unbound绑定，用户同名标识符会被bound/free判等。双实现八组独立预期中五通过，三处真实差异；JVM用fresh标识符符合预期。首轮以VM所有者与计数器隔离身份后8/8，但扩展上下文往返发现datum->syntax会丢掉新的身份，r03为10/11。修复同名模板转换直接保留原Identifier，r04为11/11，独立单元检查多种长度、用户符号上下文、同VM多次求值、一次求值宏和失败后恢复。完整候选另行验收，旧失败与首轮成功均保留。

复现批次：`temporary-identity-20261123-r01-failed`；修复批次：`standard-temporary-implicit-syntax-reference-context-20261130-r02`。

### INTEGER-VALUED-EXACT-RATIONAL

已修复并专项复验。integer-valued?对精确有理数先试as_integer，失败后仍尝试as_f64，导致极小正负分数下溢为零、接近1的非整数分数舍入为1后错误返回真。修正夹具后的25组双VM独立预期为21/25，四处真实差异均由Rust误判，JVM符合原对象分类。首轮还有六条复数预期遗漏make-rectangular非精确化而失败，作为夹具错误保留，不能计入产品差异。修复按Exact/Inexact分类，精确分数只检查约分分母，浮点才做有限和整值检查；r03双VM25/25通过，直接回归覆盖四组指数、五类精确分数、两种精确零虚部形态及九种合法边界，每次同VM恢复。完整候选另行验收。

复现批次：`numeric-predicate-20261123-r02-failed`；修复批次：`numeric-predicate-ownership-20261126-r02`。

### TEMPLATE-VECTOR-ELLIPSIS-ESCAPE

已修复并专项复验。R6RS的省略号转义形式是列表(<ellipsis> <template>)，向量没有这一转义形式。Rust两条模板编译路径把列表和向量合并后仅按首项检测转义，接受未使用宏中的#(... x)和嵌套形式；三路径十五组对照r02仅九通过，六处静态错误均被Rust接受而JVM报告syntax。首轮r01还有六条合法向量缺quote的夹具失败，两端compile不算产品缺陷。修复将校验及渲染的转义识别限定为列表，r03的15/15独立预期通过；直接回归另核对使用与未使用、静态错误前无输出、eval可捕获及失败后同VM恢复。完整候选验收另行裁定。

复现批次：`template-boundary-20261123-r02-failed`；修复批次：`standard-capture-public-library-install-recovery-20261201-r01`。

### TRIGONOMETRIC-STRICTMATH-BITS

已修复并专项复验。早期专用flcos四处末位差异由Rust按fdlibm求值顺序及参数规约修复；普通JVM Math硬件内建另有292处末位差异，旧失败保留。2026-11-24用户批准独立确定性数学补丁，JVM普通sin/cos使用StrictMath，与Rust固定栈、无OS的fdlibm内核统一。正式修正版sin/cos/exp各8218个固定binary64输入共24654项逐字节通过，NaN只按类别。原两条巨大cos反例继续保留在共享差分，不关闭HotSpot内建来伪装原参考通过。JVM1299项JUnit和Rust直接测试另有证据；标准允许误差与项目逐位兼容分开裁定，该有限输入矩阵不证明全部binary64正确舍入、全部复数函数或最终工业交付。

复现批次：`transcendental-20261123-r01-failed`；修复批次：`standard-trigonometric-mcu-reader-slices-20261201-r01`。

### RECORD-ANONYMOUS-EVAL-IDENTITY

已修复并专项复验。匿名nongenerative的UID使用每次编译重新从零开始的fresh字符串，在同一VM的独立eval间重合。八组独立预期r02中六通过，两处真实差异：相同字段声明错误eq?真，不同字段声明错误assertion，JVM分别得到独立类型和两个字段vector；显式构建重放r03仍确认两处差异。首轮r01漏导入(rnrs eval)的三个compile失败属于夹具错误，不算产品缺陷。修复使用已有展开epoch加声明编号，专项r04的8/8双VM预期通过，保证同展开重复运行共享、不同eval独立；新增直接测试覆盖六类场景及每次同VM恢复，完整候选回归另行裁定。

复现批次：`record-identity-20261123-r02-failed`；修复批次：`standard-record-identity-library-install-recovery-20261201-r01`。

### RECORD-CONSTRUCTOR-DESCRIPTOR-AND-PROTOCOL

已修复并专项复验。公开record-constructor经私有%rcd-rtd取描述符时，五种即时值错误泄漏heap.get的type而JVM为assertion；协议返回非过程时Rust的%fail还遗漏原返回对象irritant、具体message及JVM未捕获uncaught分类。十三组独立预期修正向量字面量漏quote后5/13通过，八处真实差异固定；早期r01/r02含一条两端都compile失败的探针错误，不算产品差异。显式描述符域与Scheme assertion-violation载荷修复后13/13双VM通过，直接测试核对每种坏域、原vector身份、未捕获分类及同VM恢复，完整回归另行裁定。

复现批次：`record-constructor-20261123-r03-failed`；修复批次：`standard-record-constructor-hashtable-demand-20261130-r01`。

### RECORD-BOUNDARY-OBSERVATIONS

已修复并专项复验。逐分支核对记录过程发现即时值实例、字段vector及父构造描述符错误因heap.get提前返回type，JVM为assertion；k在20位范围内但超出本级字段数时Rust提前返回range，JVM为assertion；rtd名称与protocol的验证又晚于后续坏参数。固定二十五组双VM独立预期确认十三处差异。首轮两个message预期未剥离JVM来源前缀，修正为匹配诊断后缀后重跑仍有相同十三处差异，两个原件均保留。修复有界索引分层检查和参数顺序后专项25/25通过，直接测试另核对每次失败后同VM恢复；完整回归单独裁定。

复现批次：`record-boundary-20261123-r02-failed`；修复批次：`record-boundary-gc-20261124-r01`。

### NONCONTINUABLE-RETURN-PAYLOAD

已修复并专项复验。逐项比较非继续处理器返回分支，JVM把返回值束放进新&non-continuable条件的irritants，并附message；Rust原先只建立裸记录。三组零/一/多值独立预期均失败，原始记录与固定工具重放分别保留。R6RS只强制&non-continuable和处理器动态环境，额外message/irritants属于JVM可观察兼容合同。通过failure_condition保留返回值束后专项3/3通过，直接测试还核对vector载荷原身份和同VM恢复；完整回归按新候选另行裁定。

复现批次：`noncontinuable-payload-20261123-r02-failed`；修复批次：`standard-noncontinuable-payload-mcu-reader-slices-20261201-r01`。

### CONDITION-FACTORY-ERROR-OBSERVATIONS

已修复并专项复验。JVM bootstrap用assertion-violation构造坏accessor过程错误，包含who=condition-accessor与原实参irritant，未捕获码为uncaught；Rust原生check_procedure丢失载荷并返回type。即时值rtd及condition错误又因heap.get提前返回type而与JVM assertion不同，公共和生成过程arity错误被统称assertion。十五组独立预期基线仅三项通过，十二组真实差异固定。Rust改为显式Scheme非继续异常、按接口转换即时值域错误，并将记录公共arity检查归为Arity；两项直接回归含32种记录arity形状和每次失败后同VM恢复，专项十五组全部通过。标准要求的assertion条件与项目额外的具体错误码/载荷兼容合同分别记录，不声称标准规定全部诊断文字。

复现批次：`condition-boundary-20261123-r01-failed`；修复批次：`condition-boundary-gc-20261124-r01`。

### ASSERT-RETURN-AND-WHO

已修复并专项复验。官方11.14规定assert在表达式为真时返回该原值；旧冻结JVM和Rust都返回Unspecified，独立专项九个规范场景仅三项通过，共六项失败，另who条件不同。用户选择共同修正：Rust保留原真值并改为JVM原有无who条件，JVM生成独立补丁且只在私有副本应用。修复专项九规范场景、十跨实现观察全部通过，原1297加新增1个JUnit均通过。旧冻结树和失败原件保留，修正版明确标注补丁，不能把旧基线称为已修正。

复现批次：`assert-standard-20261123-r01-failed`；修复批次：`standard-assert-standard-library-install-recovery-20261201-r01`。

### HASH-PUBLIC-FALSE-PROCEDURE

已修复并专项复验。官方13.1要求make-hashtable的hash-function与equiv为过程。Rust公开包装直接调用内部%make-table，而内部为eq/eqv构造器允许#f，导致两参及三参公开#f形式错误接受；JVM两形式均抛可捕获assertion条件，六组双VM专项只有四组通过。修复为公开构造器使用单独私有%make-custom-table入口并沿用native过程检查，保留eq/eqv内部#f策略及原type错误码。新增18种坏域/容量组合及同VM恢复、四种内部构造器和两个未捕获错误码回归；迁移r60的4236登记点、差分r45的938程序及工程r40的14门禁全部通过。专项固定为6/6，旧失败及首次登记误关联任务的记录保留，更正批次仅复用相同原件不重复计数。

复现批次：`hashtable-constructor-20261123-r01-scope-corrected-failed`；修复批次：`standard-hashtable-constructor-reader-inline-scalar-20261201-r02`。

### UTF16-BORROWED-PORT-RETRY-BOM

已修复并专项复验。在相同 UTF-16 转码端口写入两个字符，在六个字节位置分别注入一次宿主失败。原 Rust 在 guard 确认写条件及端口身份后继续写入时重复发送 BOM。修正版在生成首个字符字节后、调用宿主之前记录状态。独立 JVM 和两种 Rust 配置观察到相同的已写前缀及重试字节。部分写入后的恢复顺序按项目 JVM 兼容合同裁定。

复现批次：`transcoded-retry-20261130-r01-before`；修复批次：`standard-utf16-retry-gc-root-scan-20261201-r01`。

## 义务复审记录

### BN-01

Number::Exact使用约分的BigRational，精确四则先在有理数域计算，公开结果再检查number_bits；复数通过笛卡尔分量运算并在结果阶段限制。独立i128约分与交叉乘法oracle核对400组分数四则、160组复数四则，97乘12舍入/部件矩阵避免复制实现本身。零除数单独产生语言条件，精确数位数限制与宿主累计预算分别处理，不能为了有限浮点兼容把全精确结果强转为f64。

关联Rust测试：`unit::base_numeric_contract_tests::exact_fraction_arithmetic_matches_independent_equations`、`unit::base_numeric_contract_tests::exact_complex_arithmetic_matches_cartesian_equations`、`unit::base_numeric_contract_tests::rounding_and_rational_parts_match_small_integer_models`。

### BN-02

基础number/complex为总谓词，real/rational/integer按实际对象表示区分零虚部复数；带-valued后缀则允许虚部数值为零。逐分支复审发现integer-valued?对精确非整数错误回退浮点判定，四处反例固定后按Exact/Inexact分支修复。专项25/25、新候选迁移r69的4236登记点及工程r48的14门禁通过；有限反例不能代表全部输入证明，普通三角函数的开放兼容发现另行保留。

关联Rust测试：`java_0000_basenumericcontracttest_numerictowerpredicatesdistinguishrealobjectsfromzeroimaginaryvalues_1`、`unit::base_numeric_contract_tests::all_numeric_call_shapes_and_operand_domains`。

### BN-03

exact?/inexact?先用vm.number验证数对象，再递归检查两个复数分量的精确性，二者互补；与number?总谓词不同，非数必须产生assertion条件。rectangular在非精确分量存在时转换两分量，零精确虚部才折叠到实对象。迁移核对精确复数、非精确零虚部、无穷和NaN，调用形状矩阵检查单参要求和非数域，不能用打印有无小数点代替精确性判断。

关联Rust测试：`java_0000_basenumericcontracttest_numerictowerpredicatesdistinguishrealobjectsfromzeroimaginaryvalues_1`、`unit::base_numeric_contract_tests::all_numeric_call_shapes_and_operand_domains`、`unit::base_numeric_contract_tests::domain_errors_and_every_late_comparison_operand`。

### BN-04

converted(true)通过BigRational::from_float展开实际binary64位模式，精确负零变为数学零；非有限输入无法转换并报assertion。converted(false)逐分量舍入，重新由rectangular维护实数/复数规范表示。迁移保留原Java随机序列的有限值往返位检查及复数两分量预期，负例涵盖无穷与复数NaN，不能通过十进制显示文本重读来伪造二进制精确值。

关联Rust测试：`java_numeric::exact_binary_roundtrips_original_java_random_sequence`、`java_0005_basenumericcontracttest_conversionsandrationalpartspreserveexactbinaryvaluesandcomplexcomponents_1`、`unit::base_numeric_contract_tests::domain_errors_and_every_late_comparison_operand`。

### BN-05

compare在精确/浮点混合时把有限浮点展开为精确分数后比较，真无穷单独排序、NaN返回无序；numeric_equal按两复数分量比较。过程分派先收集并验证全部实参，再检查相邻关系，因此前项为假或NaN不能掩盖后续非数或非实对象。正例覆盖超过2^53的整数次序和复数相等，反例逐槽检查全部比较过程及错误值数，不把浮点先转换的近似关系当精确关系。

关联Rust测试：`java_0001_basenumericcontracttest_comparisonskeepexactorderingnansandvalidateafteranearlyfalse_1`、`unit::base_numeric_contract_tests::domain_errors_and_every_late_comparison_operand`、`unit::base_numeric_contract_tests::all_numeric_call_shapes_and_operand_domains`。

### BN-06

zero?递归检查原分量，正负用Number::compare精确排序；finite?对Exact直接为真，infinite?/nan?只认Inexact特殊值。奇偶对精确整数取BigInt模2，对有限整值浮点先精确展开，非整值和非实对象拒绝。迁移正例含巨大/极小精确值以防overflow/underflow误分类，反例覆盖分数、无穷、NaN及非精确零虚部复数。此处与integer-valued?独立分支区分，不能把该谓词的已知缺陷隐去。

关联Rust测试：`java_0002_basenumericcontracttest_signsparityextremaandabsolutevalueskeepexactnessandfiniteclassification_1`、`java_0003_basenumericcontracttest_signsparityextremaandabsolutevalueskeepexactnessandfiniteclassification_2`、`unit::base_numeric_contract_tests::domain_errors_and_every_late_comparison_operand`。

### BN-07

min/max先检查全部实数域，再以精确混合比较选值；出现任何非精确输入后把最终结果转成非精确，NaN传播不豁免后续实参检查。abs保留精确分数或使用浮点绝对值，复数按实数域拒绝。正例核验超大精确极值、混合精确性和特殊值，负例核验空min/max、每个非数槽及NaN后的坏参数。相同极值对象和零符号的允许选择不扩写为额外标准必需身份规则。

关联Rust测试：`java_0002_basenumericcontracttest_signsparityextremaandabsolutevalueskeepexactnessandfiniteclassification_1`、`java_0003_basenumericcontracttest_signsparityextremaandabsolutevalueskeepexactnessandfiniteclassification_2`、`unit::base_numeric_contract_tests::all_numeric_call_shapes_and_operand_domains`。

### BN-08

加乘的空参数单位元分别为精确0和1，减除至少一参；单参直接保留该数或计算取负/倒数，避免意外以非精确累积器污染精确性。Number::calculate处理实数精确四则，complex::calculate处理两分量及结果位数约束。独立分数和笛卡尔模型覆盖正负、零、分数及多种操作，arity和逐槽非数矩阵覆盖全部公开形式；除零语言条件由单独分支核验。

关联Rust测试：`unit::base_numeric_contract_tests::exact_fraction_arithmetic_matches_independent_equations`、`unit::base_numeric_contract_tests::exact_complex_arithmetic_matches_cartesian_equations`、`unit::base_numeric_contract_tests::all_numeric_call_shapes_and_operand_domains`。

### BN-09

六种div/mod过程先检查两参及实数域，再对非有限被除数、精确或非精确正负零除数抛assertion，不能让底层有理数除零panic。有限被除数搭配非有限除数按公开近似政策产生NaN，与必须拒绝的被除数域区别。独立负矩阵遍历六过程乘三非有限被除数、三种零除数及非实复数，guard必须捕获正确语言条件，完整数值调用形状另检非数和参数个数。

关联Rust测试：`unit::base_numeric_contract_tests::domain_errors_and_every_late_comparison_operand`。

### BN-10

numeric::call按除数符号选择floor或ceiling得到欧几里得余数，再在两倍余数大于等于除数绝对值时平移到平衡区间；商同步按除数符号加一，平局落在负半区。测试独立使用i128约分、非负除数区间及等式x=yq+r建模，500组随机分数同时检查六入口，二值入口要求顺序和数量均准确。混合非精确结果另遵循传播规则，不以截断除法替代规范区间。

关联Rust测试：`unit::base_numeric_contract_tests::rational_division_matches_independent_interval_model`。

### BN-11

gcd/lcm以0和1初始化，使用BigInt欧几里得算法及绝对值；全部输入先验证数域并逐个验证整数性，零lcm或gcd达到1不跳过坏后续参数。整值浮点经精确分数转换后参与整数计算，出现非精确输入则结果转为非精确。300组有符号小整数用独立宿主Euclid验证，零参和多参由调用矩阵覆盖；后续#f、非整数、无穷、NaN及非实复数均有可捕获条件预期。

关联Rust测试：`unit::base_numeric_contract_tests::gcd_lcm_match_euclid_and_validate_after_short_circuit`、`unit::base_numeric_contract_tests::all_numeric_call_shapes_and_operand_domains`、`unit::base_numeric_contract_tests::domain_errors_and_every_late_comparison_operand`。

### BN-12

numerator/denominator直接读取BigRational规范约分分量，分母恒正且数学零的分母为1；浮点先转实际二进制有理数，返回分量再非精确化。独立97乘12分数模型核对正负与公因子，迁移核对有限浮点二进制分量。基础过程对无穷/NaN拒绝，与flnumerator/fldenominator专用过程的特殊值合同分开；零值符号可能丢失的允许政策不误写为额外规范要求。

关联Rust测试：`unit::base_numeric_contract_tests::rounding_and_rational_parts_match_small_integer_models`、`java_0005_basenumericcontracttest_conversionsandrationalpartspreserveexactbinaryvaluesandcomplexcomponents_1`、`unit::base_numeric_contract_tests::domain_errors_and_every_late_comparison_operand`。

### BN-13

精确floor/ceiling/truncate以整数商余数修正，round比较两倍余数绝对值与正分母，相等时按商最低位选择偶数，负值修正方向取原分子符号。浮点用libm对应函数并保留非精确性和特殊值。独立小整数模型覆盖-48至48与分母1至12，含正负平局及整数输入；迁移补充非有限传播及负零。该记录只裁定舍入语义和已执行矩阵，不能推断所有libm初等函数逐位兼容。

关联Rust测试：`unit::base_numeric_contract_tests::rounding_and_rational_parts_match_small_integer_models`、`java_0008_basenumericcontracttest_roundingandrationalpartsmatchindependentsmallintegermodels_7`。

### BN-14

rationalize先按原Number对象区分真正无穷/NaN与有限精确值，再以容差绝对值建立闭区间；负区间镜像、含零返回零，其他使用连分数前缀寻找最简单有理数。独立测试200组小分数穷举分母1至40和最小绝对分子，正负容差都检查；迁移覆盖巨大/极小精确数和特殊值，并有仓库外打包预期。16384连分数限制属于公开实现限制，工作区和可暂停性继续由资源任务审查。

关联Rust测试：`unit::base_numeric_contract_tests::rationalize_matches_smallest_denominator_search`、`java_0009_basenumericcontracttest_rationalizeclassifiesoriginalexactobjectsbeforeanybinary64conversion_1`、`cli::packaged::java_packaged_04`。

### BN-15

numeric按log/atan一至二参检查域，负实数及复数分派complex主分支。精确根先检平方完全数，大数根用偶数二进制缩放保留有限主/次分量，log对近1用log1p、其它精确数缩放，atan2同步缩放两实数以保留象限。迁移覆盖主分支、超大/极小根与精确norm。用户批准的独立数学补丁将普通exp/sin/cos参考改为StrictMath，复数exp分量尺度拆分；正式24654输入及1068共享程序逐位通过，旧Math差异保留在历史失败报告。有限样本与逐项复审不证明全输入正确舍入。

关联Rust测试：`java_0012_basenumericcontracttest_elementaryfunctionsandcomplexgeometrykeepprincipalbranchesandoptionalshapes_1`、`java_0013_basenumericcontracttest_elementaryfunctionsandcomplexgeometrykeepprincipalbranchesandoptionalshapes_2`、`java_0451_exactcomplexrangetest_hugeandtinycomplexrootskeepbothfinitecomponents_1`、`java_0461_exactcomplexrangetest_logarithmsusetheexactnormandprincipalargument_1`、`java_0466_exactcomplexrangetest_exactangleandtwoargumentatanretainallquadrants_1`。

### BN-16

实数精确平方根分别计算分子分母整数根，平方可重建才返回精确值；负精确实数转正虚轴主根，极大/极小值按偶数二进制指数缩放，复数小分量由原精确虚部分式恢复。exact-integer-sqrt只接受非负精确整数并返回根与余数。150个512位输入检查两个返回值非负、s²+r=n及n<(s+1)²，负例覆盖负数、非精确、分数和复数；主分支迁移另有巨大/极小两分量预期。

关联Rust测试：`unit::base_numeric_contract_tests::exact_powers_and_integer_roots_retain_both_values`、`java_0451_exactcomplexrangetest_hugeandtinycomplexrootskeepbothfinitecomponents_1`、`java_0452_exactcomplexrangetest_hugeandtinycomplexrootskeepbothfinitecomponents_2`、`unit::base_numeric_contract_tests::domain_errors_and_every_late_comparison_operand`。

### BN-17

精确底数及精确整数指数走平方求幂，负指数最后取倒数，每次公开大小约束防止无界结果；零底先处理零指数与正实部指数，再按已有未定义政策拒绝其余值。小整数-5至5与指数-8至8由独立i128幂和有理数oracle验证；迁移零幂专项另核验参数类型、语言实现限制、源位置及同Engine恢复。65536指数上限是实现政策，非整数复幂近似及其三角末位差异另列，不能由本项通过推定。

关联Rust测试：`unit::base_numeric_contract_tests::exact_powers_and_integer_roots_retain_both_values`、`unit::base_numeric_contract_tests::all_numeric_call_shapes_and_operand_domains`、`java_1484_zeroexponentiationtest_typefailuresandunhandledrestrictionskeeptheirsourceandenginereuse_1`、`java_1485_zeroexponentiationtest_typefailuresandunhandledrestrictionskeeptheirsourceandenginereuse_5`。

### BN-18

make-rectangular只接受两个实对象，精确零虚部折叠，任一分量非精确则两个分量都非精确化；实部/虚部选择保留规范对象。magnitude对精确数先计算精确范数再开根，浮点使用hypot避免中间平方溢出；angle经两分量共同缩放保留象限和零符号。迁移检查四象限、无穷模长和复数部件，arity/域矩阵检查所有入口。make-polar精确零角保持半径，其他三角末位兼容受开放Math发现约束。

关联Rust测试：`java_0012_basenumericcontracttest_elementaryfunctionsandcomplexgeometrykeepprincipalbranchesandoptionalshapes_1`、`java_0013_basenumericcontracttest_elementaryfunctionsandcomplexgeometrykeepprincipalbranchesandoptionalshapes_2`、`java_0466_exactcomplexrangetest_exactangleandtwoargumentatanretainallquadrants_1`、`java_0467_exactcomplexrangetest_exactangleandtwoargumentatanretainallquadrants_2`、`unit::base_numeric_contract_tests::all_numeric_call_shapes_and_operand_domains`。

### BN-19

数值文本允许2/8/10/16四种基数，number->string第三参只接受非精确数、十进制及正精确整数；非法域抛assertion，合法超实现精度为restriction。string->number把非法数值语法转换#f，资源及固有限制不吞成#f。测试覆盖四基数、复数非有限分量、precision形态及类型/arity；NaN比较按类别而非身份。

关联Rust测试：`unit::shortest_decimal_tests::seeded_binary64_round_trips_across_radices_and_explicit_widths`、`java_1050_numericrepresentationtest_allradicesroundtripnonfinitecomponentswithoutananidentityassumption_1`、`java_1048_numericrepresentationtest_precisionrequiresaninexactnumberadecimalradixandapositiveexactinteger_1`、`unit::base_numeric_contract_tests::all_numeric_call_shapes_and_operand_domains`。

### BN-20

decimal格式宽度取请求精度与原有效二进制尾数位数的最大值，候选十进制网格以精确有理数比较并取最近偶数，保留负零和subnormal显式宽度。Reader的|p只允许十进制合法数值，按请求尾数位舍入；过大p为restriction。固定种子跨基数往返及独立中点模型验证位模式和最小精度，不以格式字符串看似相近替代值往返。

关联Rust测试：`unit::shortest_decimal_tests::seeded_binary64_round_trips_across_radices_and_explicit_widths`、`java_1048_numericrepresentationtest_precisionrequiresaninexactnumberadecimalradixandapositiveexactinteger_1`、`java_reader_grammar::requested_mantissa_bits_round_to_even_midpoints`。

### BN-21

混合有限运算把浮点精确展开后与原精确数完成整次四则，最后一次舍入，避免先把大数变无穷或小分数变零。53位内整数可直接表示，纯浮点对则保持实际IEEE四则，不强制有理数中间语义。独立1800位十进制fixture有180样本乘八方向/操作共1440预期，另有中点、次正规舍入反例及十类IEEE值的400组合。此延迟舍入是项目公开精度策略，规范允许近似自由度与严格JVM行为兼容分别说明。

关联Rust测试：`unit::mixed_arithmetic_contract_tests::finite_scaling_and_halfway_results_round_only_after_the_whole_operation`、`unit::mixed_arithmetic_contract_tests::all_180_seeded_samples_match_independent_1800_digit_decimal_oracle`、`unit::mixed_arithmetic_contract_tests::two_flonums_keep_all_original_ieee_combinations`。

### BN-22

Number::calculate先区分原始非精确特殊值和有限精确数，遇真无穷/NaN或零除数时用精确数符号代理计算IEEE特殊结果，防止精确数转换溢出或下溢改变分类。独立回归用10^400及其倒数、正负号和正负零核验乘除符号及无穷关系，迁移覆盖两操作方向和所有真特殊值。有限非零结果仍走整次精确运算后舍入，不能把符号代理用于一般数值结果；NaN payload不作为标准语义。

关联Rust测试：`java_1003_mixedarithmeticcontracttest_trueinfinitiesremaindifferentfromeveryfiniteexactoperand_1`、`unit::mixed_arithmetic_contract_tests::mixed_zeros_preserve_ieee_signs_without_exact_overflow_nan`。

### BN-23

混合复数乘除先检查两操作数各分量有限性和精确分量转浮点是否丢值，必要时把非精确数展开到有理数域完成笛卡尔运算，最后转换结果，避免两个原始有限分量先变成inf或0。一般浮点复除先按分母最大绝对值缩放，保留有限商。迁移原输入包含huge/tiny实虚分量与两个操作方向，逐分量检查预期而非只比较模长；无穷/NaN混合复数的全部可能组合及性能不由这些有限正例覆盖。

关联Rust测试：`java_1005_mixedarithmeticcontracttest_mixedcomplexproductsandquotientskeepfinitescaledcomponents_1`、`java_1006_mixedarithmeticcontracttest_mixedcomplexproductsandquotientskeepfinitescaledcomponents_2`。

### BN-24

精确复除的范数、交叉积及相消都以临时u64::MAX数位上限计算，约分后的实虚公开结果才执行bounded(number_bits)，因此中间平方超过公开上限而最终结果小的合法除法仍成功。迁移正例覆盖分量接近上限的同值相除和可消因子，反例保留真正公开结果超限的语言实现限制及恢复。临时不套公开数位上限并不等于无限内存授权：累计分配预算、工作区和真实OOM继续在资源任务验收。

关联Rust测试：`java_1007_mixedarithmeticcontracttest_exactcomplexdivisionboundsthepublicresultafterintermediatecancellation_1`、`java_1008_mixedarithmeticcontracttest_exactcomplexdivisionboundsthepublicresultafterintermediatecancellation_2`、`java_1009_mixedarithmeticcontracttest_exactcomplexdivisionboundsthepublicresultafterintermediatecancellation_3`。

### BO-01

核对Value的布尔/字符/符号值比较、Object槽位身份以及Number::equivalent的精确性和浮点原始位比较。eq?现独立使用identity，修复原先调用eqv导致两个新分配精确数或浮点数相等的本地政策差异；同一变量保存的数值仍保持身份。循环pair及vector的新存储位置、精确2与2/1、2与2.0、带符号零及字节向量内容均有明确预期。数值eq?身份只作冻结实现兼容政策，不提升为R6RS必需约束。

关联Rust测试：`java_0018_baseobjectcontracttest_equivalencedistinguishesstorelocationsandcomparesinfiniteunfoldings_1`、`java_0020_baseobjectcontracttest_equivalencedistinguishesstorelocationsandcomparesinfiniteunfoldings_3`。

### BO-02

`equal?` 先检查 `eqv?`，再用显式工作栈核对 pair、等长向量、字符串和字节向量。每次调用建立临时并查集。首次合并两个结构节点时，运行时安排比较对应子节点；已归入同一类的节点可以跳过重复展开。比较 pair 时先处理 car。运行时按弹出的比较项及首次登记的节点各收取 64 个逻辑分配字节，对向量的每条待处理边收取 32 个。调用方配置的资源上限、取消和内存拒绝仍然有效。周期 1009 与 1013 的两个环覆盖相等、突变不等、还原后对称相等以及哈希表查询。[共享程序](../../crates/scheme/tests/fixtures/equality/different-periods.ss)

关联Rust测试：`java_0018_baseobjectcontracttest_equivalencedistinguishesstorelocationsandcomparesinfiniteunfoldings_1`、`java_0019_baseobjectcontracttest_equivalencedistinguishesstorelocationsandcomparesinfiniteunfoldings_2`、`java_0020_baseobjectcontracttest_equivalencedistinguishesstorelocationsandcomparesinfiniteunfoldings_3`。

### BO-03

procedure?先检查Primitive/Host/NativeHost立即值，再识别Closure/CaseClosure/Continuation与记录构造等Native过程，其他对象及失配heap查询返回false。测试以闭包为真、符号car为假，并对十一类代表对象验证所有类型谓词均返回布尔；公开arity矩阵另外验证procedure?恰一个参数。这里只裁定类型识别，不把procedure?为真等同任意参数调用成功。

关联Rust测试：`java_0014_baseobjectcontracttest_predicatesaretotalandonlyfalseisfalse_1`、`java_0015_baseobjectcontracttest_predicatesaretotalandonlyfalseisfalse_2`、`java_base_objects::every_public_object_arity_is_checked`。

### BO-04

Value::truth只排除Boolean(false)，not直接取其反值；条件跳转同样使用truth，不按空值、数值零或容器长度推断真假。boolean=?先全量验证至少两个实参均为布尔，再进行相邻比较，所以前两项已经不等也不能掩盖第三项类型错误。十一类对象的map not结果及布尔谓词结果使用独立字面列表，另包含后置非布尔参数反例。

关联Rust测试：`java_0014_baseobjectcontracttest_predicatesaretotalandonlyfalseisfalse_1`、`java_0015_baseobjectcontracttest_predicatesaretotalandonlyfalseisfalse_2`、`java_0016_baseobjectcontracttest_predicatesaretotalandonlyfalseisfalse_3`。

### BO-05

cons单次分配新Object::Pair；list调用Vm::list从右向左分配spine，元素与tail只clone Value句柄而不递归复制对象。set-car!/set-cdr!以原槽位replace保持所有别名，且修改前检查mutable标记。测试比较两个新spine不等、元素vector句柄相同，并通过共享pair的car/cdr变更在两个向量槽中观察同一新值。空list返回Nil，不要求为空表新建身份。

关联Rust测试：`java_0021_baseobjectcontracttest_listconstructioncopiesspinesbutretainselementandtailidentity_1`、`java_0043_baseobjectcontracttest_pairandvectormutationsrejectimmutableobjectsandpreservealiases_1`。

### BO-06

组合访问器只接受c、二至四个a/d及r的完整名字，逐字符从右到左调用pair，保留中间对象句柄；任一步不是pair立即产生类型assertion。测试独立构造深度五的二叉树，对2、3、4层全部4+8+16条路径从右向左选取子树，再比较Scheme结果；每条路径另以空表验证拒绝，不由生产访问器生成预期路径。

关联Rust测试：`java_base_objects::all_composed_accessors_match_an_independent_tree`。

### BO-07

list?复用elements逐cdr遍历，Nil结束为true，非pair尾或seen对象重复为Type并转换false；其他宿主取消和预算错误必须传播，已修复原is_ok吞错。elements现在保留JVM的1048576元素固定上限，按每元素48逻辑字节计临时工作区，Vec扩容失败转resource。内部独立构建1048577元素验证超限false，去掉首pair后1048576元素仍可读；另验证取消、40工作预算和512分配预算失败后同对象可再次遍历。

关联Rust测试：`java_0022_baseobjectcontracttest_listconstructioncopiesspinesbutretainselementandtailidentity_2`、`java_0015_baseobjectcontracttest_predicatesaretotalandonlyfalseisfalse_2`。

### BO-08

append仅把最后参数之前的各proper list展开为元素句柄，最终以最后参数原Value作tail；零参数返回Nil，只有最后参数或空前缀时Vm::list不会分配pair。reverse先验证完整proper list，再逆序新建spine。测试以可变vector元素、dotted最后尾及修改out的car同时核对新spine、元素共享和最后尾复用，非法前缀及非列表reverse由assertion拒绝。

关联Rust测试：`java_0021_baseobjectcontracttest_listconstructioncopiesspinesbutretainselementandtailidentity_1`、`java_0023_baseobjectcontracttest_listconstructioncopiesspinesbutretainselementandtailidentity_3`。

### BO-09

list-tail/ref先验证精确非负下标，现同时保留冻结JVM的20位上限，再仅遍历要求的n个cdr；ref额外读取当前pair的car，tail不检查返回尾。迁移覆盖非列表tail在n=0、dotted尾和环中有限下标，并拒绝非精确、负数与遍历超过pair链。独立双CLI边界验证1048575可读、1048576及2147483648在进入遍历前产生assertion，避免不同资源失败掩盖下标差异。

关联Rust测试：`java_0024_baseobjectcontracttest_listindexesinspectonlythenecessaryprefix_1`、`java_0025_baseobjectcontracttest_listindexesinspectonlythenecessaryprefix_2`、`java_0026_baseobjectcontracttest_listindexesinspectonlythenecessaryprefix_3`。

### BO-10

map把回调结果cons到私有反向spine，完成后reverse再分配结果spine，没有把已经返回的结果缓存成可修改工作向量。回调捕获续延后恢复时可以共享旧反向前缀，但再次reverse生成新的返回列表，因此first保持(#t #t)，恢复result成为(#f #t)。回调在cons实参的单值上下文运行，零/多值或调用arity错误由VM常规检查拒绝，不绕过动态控制栈。

关联Rust测试：`java_0959_listutilitycontracttest_capturedcallbacksdonotmutatepreviouslyreturnedmapfilterpartitionorremovalresults_1`、`java_0941_listutilitycontracttest_callbackarityandsinglevaluecontextsarecheckedoninvocation_1`。

### BO-11

for-each先确认输入列表等长，每轮按当前heads调用用户过程，调用位于begin的非末尾表达式，允许零个或多个返回值全部丢弃；然后尾调用下一轮。map只保证按输入位置保存输出，采用反向积累和最终reverse。迁移对两个列表相加的结果顺序和副作用逆向日志有独立预期，for-each/vector-for-each/string-for-each的多值回调均验证可执行。

关联Rust测试：`java_0948_listutilitycontracttest_traversalorderaccumulatorslotsandmultipleinputlistsmatchindependentmodel_3`、`java_0945_listutilitycontracttest_callbackarityandsinglevaluecontextsarecheckedoninvocation_5`。

### BO-12

string->symbol把Vec<char>复制到独立Arc<str>，symbol->string重新建立mutable=false的String；符号比较依名字原标量内容，不调用Unicode大小写或正规化。测试创建含补充平面字符的可变字符串后修改原串，确认已建符号和名字不变；A/a与组合/分解重音序列均不相等，修改symbol->string结果被assertion拒绝。Arc共享只共享不可变符号名字，不共享可变字符存储。

关联Rust测试：`java_0029_baseobjectcontracttest_symbolnamesarecasesensitiveunnormalizedanddetachedfrommutableinput_1`、`java_0032_baseobjectcontracttest_symbolnamesarecasesensitiveunnormalizedanddetachedfrommutableinput_4`。

### BO-13

integer->char先由Number::as_index要求精确非负整数且不超过10FFFF，再由char::from_u32排除代理项；char->integer以标量u32建立精确数。独立十个标量预期覆盖0、7F/80、D7FF/E000、FFFF/10000、表情与10FFFF，明确允许非字符码位。负数、D800/DFFF、110000、巨大整数、非精确整数及分数/非数均拒绝，未把UTF16 code unit当字符。

关联Rust测试：`java_base_objects::character_conversion_matches_independent_scalar_values`、`java_0033_baseobjectcontracttest_characterconversioncheckstheentirescalardomainandallcomparands_2`。

### BO-14

char比较先把全部实参收集为char且至少两个参数，后以Rust char::cmp的Unicode标量全序比较每对相邻值；不通过UTF16字节或locale比较。明确E000小于10000小于10FFFF的正例能区分UTF16顺序，五个比较过程的末位非字符参数均验证assertion，即便前两项已经确定比较为假也不能跳过后续参数检查。

关联Rust测试：`java_0034_baseobjectcontracttest_characterconversioncheckstheentirescalardomainandallcomparands_3`、`java_0035_baseobjectcontracttest_characterconversioncheckstheentirescalardomainandallcomparands_4`。

### BO-15

String以Vec<char>存储，length/ref/set都按标量索引，替换单槽不会随UTF8或UTF16宽度改变逻辑长度。copy/substring及list转换新建可变字符存储，输入的char值无可变别名。测试同时修改含表情的原串、副本和子串，按独立abc/zc及65536标量预期确认互不影响。额外修复string-append本地UTF16累计上限；它与标准字符串标量长度语义分别核对，不能混为同一种长度。

关联Rust测试：`java_0036_baseobjectcontracttest_everysubstringmatchesanindependentscalarsliceandismutable_2`、`java_0038_baseobjectcontracttest_stringconstructionconversionfillandcomparisonpreservescalars_1`。

### BO-16

string比较先验证全部实参为字符串，再逐char比较首个不同标量；公共前缀相同时按标量长度比较，保留原正规化序列。E000/10000、a/aa、升降序与相等前缀、预组合/分解重音测试均给出独立布尔期望。五个比较过程都对末尾数值参数报assertion，不利用已经为假的前一比较短路参数类型检查。

关联Rust测试：`java_0038_baseobjectcontracttest_stringconstructionconversionfillandcomparisonpreservescalars_1`、`java_0040_baseobjectcontracttest_stringconstructionconversionfillandcomparisonpreservescalars_3`。

### BO-17

substring分别验证start/end为精确非负整数，Vec::get(start..end)同时拒绝反向和超范围，再to_vec建立新可变字符串。独立模型固定A、NUL、补充字符、组合标记、10FFFF五个标量，穷举全部21个合法闭开区间，包括空串及末尾空区间；另验证副本可变、原串隔离和非法区间、越界ref/set及错误list元素。未用UTF8字节切片作为预期。

关联Rust测试：`java_base_objects::every_substring_matches_an_independent_scalar_slice`、`java_0036_baseobjectcontracttest_everysubstringmatchesanindependentscalarsliceandismutable_2`、`java_0037_baseobjectcontracttest_everysubstringmatchesanindependentscalarsliceandismutable_3`。

### BO-18

string-for-each先按标量string->list，再复用for-each的等长检查和从头到尾回调；不按UTF16码元分拆补充字符。A及表情与BC并行遍历，副作用日志明确给出(128512 67)和(65 66)，而长度不等直接assertion。调用保留当前handler/wind环境，回调零/多值按for-each非末表达式规则忽略，未将回调放入宿主同步递归调用栈。

关联Rust测试：`java_0956_listutilitycontracttest_vectorandstringtraversalsrespectorderscalarlengthandcallbackdynamiccontext_1`、`java_0958_listutilitycontracttest_vectorandstringtraversalsrespectorderscalarlengthandcallbackdynamiccontext_3`、`java_0945_listutilitycontracttest_callbackarityandsinglevaluecontextsarecheckedoninvocation_5`。

### BO-19

make-vector以同一fill句柄复制各槽而非复制对象，vector/list转换新建容器或spine、元素仍保留原Value身份；vector-fill!只替换槽内容。测试修改共享pair后，原向量和转换回来的向量均看到新car，再分别修改原向量槽及中间list的car，确认三个容器互不共享spine；fill以整个back向量作值，所有槽需保留back身份。默认fill内容未指定，只检查长度。

关联Rust测试：`java_0041_baseobjectcontracttest_vectorconstructionandconversionscopyspinesandretainelementaliases_1`、`java_0042_baseobjectcontracttest_vectorconstructionandconversionscopyspinesandretainelementaliases_2`。

### BO-20

pair、vector和string的修改分支在写入前核对对象mutable标记，vector-set!随后检查下标再replace原槽位，vector-fill!逐槽赋值并保持别名。测试独立验证可变pair经两个向量槽观察的更新，以及quoted pair/vector和字符串字面量的修改均为assertion。空不可变fill的标准行为未规定，未把它纳入必需拒绝测试；当前Rust更早检查mutable的政策不用于反推标准义务。

关联Rust测试：`java_0043_baseobjectcontracttest_pairandvectormutationsrejectimmutableobjectsandpreservealiases_1`、`java_0044_baseobjectcontracttest_pairandvectormutationsrejectimmutableobjectsandpreservealiases_2`。

### BO-21

vector-map先把每个输入向量转换为新列表，通过map按输入位置生成新结果列表，再list->vector分配新向量；输入和已返回结果都不作为工作存储修改。续延在首个callback中捕获并第二次返回#f，测试明确先前向量仍为#(#t #t)、新向量为#(#f #t)，两输入相加结果为#(11 22)。结果顺序受保证，未把实现当前的回调应用顺序提升为map标准承诺。

关联Rust测试：`java_0959_listutilitycontracttest_capturedcallbacksdonotmutatepreviouslyreturnedmapfilterpartitionorremovalresults_1`、`java_0956_listutilitycontracttest_vectorandstringtraversalsrespectorderscalarlengthandcallbackdynamiccontext_1`。

### BO-22

vector-for-each转换各向量为列表后复用for-each，先验证各输入长度相同，逐位置在当前动态上下文调用用户过程，再尾调用下一位置。双向量副作用日志明确为(22 11)，长度不等报assertion；回调的多值返回允许被丢弃。公开过程由固定首参数和rest捕获保证至少一个向量，向量类型由转换原语检查；未将内部copy分配过程视为用户回调。

关联Rust测试：`java_0956_listutilitycontracttest_vectorandstringtraversalsrespectorderscalarlengthandcallbackdynamiccontext_1`、`java_0957_listutilitycontracttest_vectorandstringtraversalsrespectorderscalarlengthandcallbackdynamiccontext_2`、`java_0945_listutilitycontracttest_callbackarityandsinglevaluecontextsarecheckedoninvocation_5`。

### BW-01

统一call先按操作确定arity，再对全部操作数调用number/as_integer并收集为Result<Vec<BigInt>>，全部成功后才进入零宽、短路或位运算分支；不会因第一个数已决定结果而漏查后参。独立测试枚举全部17个公开过程，逐参数替换为布尔、非精确数、分数及非实复数，并核对少参和多参；零宽位域仍检查被操作数、源字段及旋转次数。

关联Rust测试：`unit::bitwise_contract_tests::all_seventeen_call_shapes_validate_each_operand`、`unit::bitwise_contract_tests::malformed_ranges_and_zero_width_still_validate_all_operands`。

### BW-02

not直接使用任意精度BigInt按无限二补码求反，没有截为Rust机器字或fixnum宽度；与fixnum分支共享入口但非fixed分支不应用61位wrapped。独立测试对160组三个257位有符号整数以逐位布尔真值表建立预期，覆盖零、负数符号扩展及超过机器字的高位，比较完整精确整数结果而非只比低64位。

关联Rust测试：`unit::bitwise_contract_tests::arbitrary_precision_logic_matches_boolean_truth_tables`。

### BW-03

and以-1为fold初值，ior/xor以0为初值，空实参直接返回对应单位元，单参经过相同无限二补码运算保持数值。独立真值表覆盖任意精度正负操作数和三个零参调用，公开语言断言补充三个单参负数调用均为-7。每个操作数仍在fold前完成精确整数域检查，不将单位元或零吸收值当作跳过后参检查的理由。

关联Rust测试：`unit::bitwise_contract_tests::arbitrary_precision_logic_matches_boolean_truth_tables`、`java_0071_bitwisecontracttest_arbitraryprecisionlogicagreeswithindependentbooleantruthtables_5`。

### BW-04

bitwise-if执行(mask & yes) | (!mask & no)，三项都是BigInt，掩码高位按符号无限扩展；入口强制恰三个精确整数。独立truth模型逐位根据mask选择两分支的布尔值，再按符号恢复整数，160组257位带符号数据比较完整结果；调用域测试在三个位置分别放非法对象，因此没有把三个输入误当Scheme真值条件或机器位宽掩码。

关联Rust测试：`unit::bitwise_contract_tests::arbitrary_precision_logic_matches_boolean_truth_tables`、`unit::bitwise_contract_tests::all_seventeen_call_shapes_validate_each_operand`。

### BW-05

bit-count对负数先!n计算有限部分的1数，再返回-count-1；length对负数同样采用!n的有效位长，first-bit-set用trailing_zeros且零显式返回-1。独立模型以二进制文本建立计数/长度，first-bit-set通过逐位查询寻找首个1，对400个1至257位正负数及零核对；避免误把负数当无穷多个1而报错或按绝对值统计。

关联Rust测试：`unit::bitwise_contract_tests::population_length_and_first_bit_match_text_model`。

### BW-06

非fixed的bit-set?先检查下标非负，再在BigInt域比较下标与实际bit_length；超过有效位长时high_bits直接返回0或-1，不把任意精度下标提前转换usize。测试以下标65537、2^100及2^4096分别查询0、1、42、-1、-42，验证有限高位与无限符号扩展，另明确拒绝负下标；不因宿主地址位宽而拒绝常量布尔结果。

关联Rust测试：`unit::bitwise_contract_tests::huge_indexes_and_all_signed_shift_counts`、`unit::bitwise_contract_tests::malformed_ranges_and_zero_width_still_validate_all_operands`。

### BW-07

copy-bit首先要求bit为精确0或1；high_bits取原位，若与目标相等立即返回原整数值，否则才将下标转为受限分配大小并set_bit。独立位数组覆盖700组正负输入及两种目标位，语言断言对2^4096高位进行正数写0和负数写1，均保持原数；非法bit和负下标单独拒绝，没有为不改变结果的操作分配巨大mask。

关联Rust测试：`unit::bitwise_contract_tests::fields_copies_rotations_and_reversals_match_bit_arrays`、`java_0072_bitwisecontracttest_hugenoopupdatesandemptyfieldsneverallocatetheirindex_1`、`unit::bitwise_contract_tests::malformed_ranges_and_zero_width_still_validate_all_operands`。

### BW-08

起止均在BigInt域检查非负及end>=start，宽度为end-start，取位使用high_bits再限制低width位；copy_field计算实际差异并仅在需要修改时构造受限移位。700组独立逐位模型核对半开区间及域外位不变，公开断言补充巨大空域、远高于存储的有限切片和负数符号扩展；即使宽度为0仍先完成全部操作数类型和次数域检查。

关联Rust测试：`unit::bitwise_contract_tests::fields_copies_rotations_and_reversals_match_bit_arrays`、`java_0074_bitwisecontracttest_fieldslicesbeyondstoredbitsretainfiniteandsignextendedresults_1`、`java_0072_bitwisecontracttest_hugenoopupdatesandemptyfieldsneverallocatetheirindex_1`、`unit::bitwise_contract_tests::malformed_ranges_and_zero_width_still_validate_all_operands`。

### BW-09

一般shift允许有符号次数，专用left/right要求非负，right把次数取负后统一执行；足够大的右移直接返回符号扩展0/-1，零的任意方向移位保持0，其余BigInt右移按负数向下取整。测试以五个有符号整数和-20至20次数对照独立机器范围内预期，另覆盖2^4096次数的常量结果及专用入口负次数拒绝；真正增长超限另归实现限制。

关联Rust测试：`unit::bitwise_contract_tests::huge_indexes_and_all_signed_shift_counts`、`java_0075_bitwisecontracttest_allshiftdirectionssupporthugecountsforconstantresults_1`、`unit::bitwise_contract_tests::malformed_ranges_and_zero_width_still_validate_all_operands`。

### BW-10

旋转先检查非负次数，在BigInt域以次数%width约简，结果0或整个高位为常量时直接返回；仅真正需要字段存储才检查width并转换约简次数usize。组合左移count与右移width-count实现向高位旋转，域外位通过copy_field保留。独立位数组700组验证方向和模约简，固定断言覆盖2^4096及其±1、巨大宽度和全0/全1字段，未套用fx要求次数小于宽度的不同规则。

关联Rust测试：`unit::bitwise_contract_tests::fields_copies_rotations_and_reversals_match_bit_arrays`、`java_0073_bitwisecontracttest_rotationcountsarereducedasexactintegersbeforeresourcechecks_1`。

### BW-11

反转以size位有限字段为输入，将第i位映射到size-1-i，再经copy_field合回，不改变起止区间之外的位；循环每步charge_work(1)，预算和取消错误直接传播。独立700组有符号位数组核对字段反转，巨大空字段固定断言保持原值；工程矩阵另执行内部取消与同VM恢复回归。这里只裁定该逐位循环的轮询与语义，不推导其他任意精度库操作的最坏时延已验证。

关联Rust测试：`unit::bitwise_contract_tests::fields_copies_rotations_and_reversals_match_bit_arrays`、`java_0072_bitwisecontracttest_hugenoopupdatesandemptyfieldsneverallocatetheirindex_1`。

### BW-12

真正需要高位存储时bounded_index及左移结果位宽检查产生Restriction，VM将它转换为可由Scheme处理器捕获的implementation-restriction条件；错误下标、次数、bit域仍为Assertion。公开guard反例分别触发正负数copy-bit、field、rotate、reverse及移位的实际增长，均要求返回restriction而非wrong；常量高位结果由其他义务独立证明未被该限制误拒绝，不将全域OOM恢复等同于此结果容量政策。

关联Rust测试：`java_0076_bitwisecontracttest_actualgrowingresultsraisecatchableimplementationrestrictions_1`。

### BOD-001

body_region在local上下文完成展开后要求body.expression，空正文或只有定义不能建立合法闭包；expand_body_forms在出现表达式后拒绝后续定义，宏展开和记录setup也走该共同路径。非local库或顶层保留自身规则，不将函数的最终表达式要求强加给空库。普通内部定义正例、表达式后define和空表达式拼接反例分别执行，不能仅以最终结果判断编译前拒绝时点。

关联Rust测试：`java_0088_bodybindingregiontest_duplicateswithineachregionstillfail_1`、`java_1335_syntaxbodytest_emptydefinitionsplicesandemptyexpressionshavedistinctrules_2`、`java_0077_bodybindingregiontest_internalvariablesandproceduresshadowfixedandrestformals_1`。

### BOD-002

body(local=true)在形参或绑定环境之内再push_scope，reserve_name为内部定义分配新slot，因此同名固定/rest形参和let绑定不是本区域重复定义。set!用slot定位最近绑定，已捕获外层形参的闭包继续引用原单元。变量、过程、语法和case-lambda/多值正文有独立正例，单一内部区域重复仍由definitions及syntax_definitions拒绝，不能通过放宽全部重复检查来实现遮蔽。

关联Rust测试：`java_0077_bodybindingregiontest_internalvariablesandproceduresshadowfixedandrestformals_1`、`java_0078_bodybindingregiontest_internalsyntaxshadowsformalsandretainstheoutertransformerenvironment_1`、`java_0082_bodybindingregiontest_assigninganinternalbindingdoesnotmodifyacapturedformal_1`、`java_0083_bodybindingregiontest_caselambdaandmultiplevaluebodieshaveindependentdefinitionregions_1`。

### BOD-003

先完整expand_body并reserve全部内部名字，再统一emit Declare，最后才按顺序编译执行每个初始化式；闭包向前引用解析到同区域最终slot，不回退到外层同名绑定。VM对尚未初始化单元返回uninitialized。get闭包在后续x初始化后读取42和立即(define x x)在外层x=7时仍拒绝是正反对照，error_any不代替明确uninitialized断言。

关联Rust测试：`java_0079_bodybindingregiontest_bodydefinitionshavethewholebodyregionandsequentialinitialization_1`、`java_0081_bodybindingregiontest_bodydefinitionshavethewholebodyregionandsequentialinitialization_3`、`java_0082_bodybindingregiontest_assigninganinternalbindingdoesnotmodifyacapturedformal_1`。

### BOD-004

expand_body以显式切片栈拼接begin，let-syntax/letrec-syntax建立临时SyntaxScope后将生成定义加入同一个BodyExpansion。退出时只把非本地关键字的生成宏绑定并回外层，本地关键字本身不泄漏；普通变量定义保留在同一个body slot区域。官方局部宏生成define的后续可见性与相邻表达式不能调用私有宏分别验证，拼接不等于把所有语法绑定提升为全局。

关联Rust测试：`java_1320_syntaxbodytest_officiallocalsyntaxdefinitionsplicesintoitscontainingbody_1`、`java_1321_syntaxbodytest_officiallocalsyntaxdefinitionsplicesintoitscontainingbody_2`、`java_1323_syntaxbodytest_alocalmacrobindingdoesnotescapethesplicedbody_1`、`java_0078_bodybindingregiontest_internalsyntaxshadowsformalsandretainstheoutertransformerenvironment_1`。

### BOD-005

body_region预声明全部变量，再按body.forms原顺序初始化，内部定义采用letrec*的相互可见与顺序赋值。letrec和letrec*自身绑定由外一层scope保存，用户正文再创建内部区域，同名内部x因此合法；同一区域两个define x仍拒绝。先get后x后y的结果(42 43)、四种单值绑定和两种多值正文各自遮蔽的正例，以及同区重复反例区分了区域与初始化顺序，不能将二者合并为一个槽。

关联Rust测试：`java_0079_bodybindingregiontest_bodydefinitionshavethewholebodyregionandsequentialinitialization_1`、`java_0084_bodybindingregiontest_allsevenstandardbodyformshaveregionsinsidetheirbindings_1`、`java_0086_bodybindingregiontest_allsevenstandardbodyformshaveregionsinsidetheirbindings_3`、`java_0088_bodybindingregiontest_duplicateswithineachregionstillfail_1`。

### BV-01

字节向量由独立Object::Bytevector存储，谓词按枚举分支区分vector/string/pair；Vec<u8>固定长度，替换和写入均保留长度，长度及ref通过Number::integer返回精确整数。general正例同时检查四种对象互斥及空字节向量长度，invalid组检查错误对象、非精确下标、边界及不可变存储。只读长度和u8-ref改为借用存储，避免为查询复制整容器，返回类型和拒绝条件不变。

关联Rust测试：`java_0090_bytevectorcontracttest_generaloperationspreservedisjointnessfreshstorageandsignedfills_1`、`java_bytevector_contract::invalid_domains_and_immutable_mutations_are_assertions`。

### BV-02

编译器endianness语法检查恰好两个形式，再仅按操作数symbol名字匹配big/little并生成常量，不求值同名局部变量；其他名字或非标识符报syntax。过程little入口另接受big/little符号并验证类型，不能混同语法与过程实参的责任。迁移测试保留同名变量遮蔽、非法名字和操作数形状，另独立枚举60个标准过程的合法/非法arity，不以某一端序读写示例替代整个语法合同。

关联Rust测试：`java_0104_bytevectorcontracttest_everystandardprocedurechecksitsarityandendiannessusesonlythesymbolname_3`、`java_0105_bytevectorcontracttest_everystandardprocedurechecksitsarityandendiannessusesonlythesymbolname_4`、`java_bytevector_contract::all_sixty_standard_arities_are_checked_before_domains`。

### BV-03

make-bytevector先验证精确非负长度及可选fill，允许-128至255并按u8存储；未指定fill使用本地零值，不将零值声明为标准要求。copy新建可变字节存储而非共享源Vec；fill和set验证可变性，拒绝literal。独立模型逐一执行384种fill并检查可变性和字节值，general/invalid另核对copy原值不受修改、fill越界及错误精确性，不对未指定返回值固定断言。

关联Rust测试：`java_bytevector_contract::every_signed_fill_returns_mutable_independent_bytes`、`java_0091_bytevectorcontracttest_generaloperationspreservedisjointnessfreshstorageandsignedfills_6`、`java_bytevector_contract::invalid_domains_and_immutable_mutations_are_assertions`。

### BV-04

copy!在读取两个容器及下标后先验证source和target范围；用独立source快照复制到独立target，最后通过write_bytes校验可变并提交，因此重叠两方向都使用复制前内容，任何范围错误不会部分修改原对象。独立小数组模型穷举所有合法from/to/count和同对象重叠，并包含零长度及末尾边界；非法范围、不可变目标的回读验证存储未变。这里的全快照成本仍待资源优化，不把语义正确当作最佳内存复杂度。

关联Rust测试：`java_bytevector_contract::overlapping_copies_match_every_small_array_range`、`java_0103_bytevectorcontracttest_invalidtypesrangeslistsandmutationfailuresdonotmodifydestinations_2`、`java_bytevector_contract::invalid_domains_and_immutable_mutations_are_assertions`。

### BV-05

u8-ref读取u8后构造精确数，s8-ref通过signed整数读取解释最高位；set分别要求精确整数及0..255或-128..127，低8位写入，拒绝非数/非精确值和越界下标。独立补码数组模型包含一字节有符号/无符号、两端序控制及边界数；invalid组逐宽度检查负下标、不精确下标、末尾、值上下界和短容器。借用读取消除整容器复制，但不改变补码结果或错误条件。

关联Rust测试：`java_bytevector_contract::all_integer_fields_match_independent_twos_complement_arrays`、`java_bytevector_contract::invalid_domains_and_immutable_mutations_are_assertions`。

### BV-06

generic size由精确下标转换并要求大于0；integer按指定端序和符号从字段切片创建BigInt，put_integer验证补码界限后写入。列表转换按正向字段顺序构建，读要求字节长度可被size整除，写要求proper-list且每项在字段范围内。模型覆盖1/2/3/4/8/16/32字节、两符号/两端序及非对齐offset，另验证4096位数与-3的同字段解释。8192字节宽度及结果大小上限是明确实现资源政策，不由这些有限样本推断无界字段。

关联Rust测试：`java_bytevector_contract::generic_lists_preserve_all_wide_numbers_and_orders`、`java_bytevector_contract::all_integer_fields_match_independent_twos_complement_arrays`、`java_bytevector_contract::invalid_domains_and_immutable_mutations_are_assertions`。

### BV-07

native分支使用cfg!(target_endian)选择目标端序，并在offset%count非零时拒绝，count为2/4/8；显式端序读取不施加该对齐约束。独立模型以宿主to_ne_bytes与所有宽度比较，区分offset=1显式可读和native拒绝，同时覆盖写入、符号和不对齐失败后的内容。当前实测宿主是x86_64小端，代码目标端序分支可交叉编译但不能冒充已在大端硬件执行。

关联Rust测试：`java_bytevector_contract::native_fields_match_host_order_and_only_native_access_requires_alignment`、`java_0092_bytevectorcontracttest_nativeintegerfieldsusehostbyteorderandrejectonlyunalignednativeaccess_7`、`java_bytevector_contract::invalid_domains_and_immutable_mutations_are_assertions`。

### BV-08

IEEE字段先以无符号整数读取原位，再用f32/f64::from_bits构造非精确数；single按f32到f64精确提升，double保留binary64位。写入反向使用to_bits，并按字段端序输出；native遵循目标端序。独立宿主字节模型覆盖负零、次正规、有限极值、无穷和NaN，使用位检查区分-0.0与0.0；NaN只对规定性质断言，不把宿主浮点转换中未规定的payload政策增加为标准合同。

关联Rust测试：`java_bytevector_contract::ieee_fields_match_host_byte_buffers_and_exact_float_bits`、`java_0095_bytevectorcontracttest_ieeerepresentationsmatchindependentbytebuffersincludingsignedzeroandsubnormals_6`。

### BV-09

IEEE读取与写入按4或8字节计算有效范围，native先检查宽度对齐，显式入口验证big/little端序；写数值必须可转换为实数，非实复数和非数拒绝。所有检查和字段修改发生于临时目标，最终write_bytes才替换原对象，因此失败不部分提交。独立invalid_ieee测试逐单双精度、native/显式、错误类型/范围/对齐/端序及literal场景回读原存储验证不变，成功场景另核对独立原始位。

关联Rust测试：`java_bytevector_contract::invalid_ieee_domains_leave_storage_unchanged`、`java_0106_bytevectorcontracttest_ieeefieldsrejectinvaliddomainsbeforechangingstorage_1`、`java_bytevector_contract::ieee_fields_match_host_byte_buffers_and_exact_float_bits`。

### BV-10

utf8解码改为复用冻结JDK兼容的next，以finish=true消费畸形前缀，不能用Rust from_utf8_lossy逐字节替换surrogate编码；utf16用decode_utf16替换孤立代理且保留后继合法单元，utf32替换代理及越界码点，16/32残缺尾追加一个U+FFFD。原五反例不足以发现UTF8消费分组差异，新35场景基线确认七处差异并保留；十九项公开入口回归覆盖过长、截断、代理、后继ASCII、BOM保留及结果可变与独立存储。该修复按JVM兼容政策处理，不替代R6RS端口转码器状态机审查。

关联Rust测试：`java_0098_bytevectorcontracttest_malformedencodingreplacementpreservesfollowingvalidcharacters_1`、`java_0099_bytevectorcontracttest_malformedencodingreplacementpreservesfollowingvalidcharacters_2`、`java_0100_bytevectorcontracttest_malformedencodingreplacementpreservesfollowingvalidcharacters_3`、`java_0101_bytevectorcontracttest_malformedencodingreplacementpreservesfollowingvalidcharacters_4`、`java_0102_bytevectorcontracttest_malformedencodingreplacementpreservesfollowingvalidcharacters_5`、`java_bytevector_contract::utf8_replacement_consumes_jdk_malformed_groups_and_returns_mutable_independent_text`。

### BV-11

编码入口缺省le=false，UTF16逐标量encode_utf16后按指定字节序写单元，UTF32直接写u32标量，UTF8调用标量encode_utf8；所有路径都不额外插入BOM。独立宿主UTF8/UTF16和标量u32字模型覆盖NUL、BMP边界、surrogate两侧、补充平面及10FFFF，双端序逐字节比较；输入FEFF作为真实字符保留，不能把不插入BOM误解为删除输入FEFF。

关联Rust测试：`java_bytevector_contract::unicode_encoding_matches_host_utf8_utf16_and_scalar_words`、`java_0096_bytevectorcontracttest_unicodeencodingsmatchindependentcharsetsandutf32scalarwordswithoutaddingbom_7`、`java_0097_bytevectorcontracttest_unicodeencodingsmatchindependentcharsetsandutf32scalarwordswithoutaddingbom_8`。

### BV-12

mandatory通过args.get(2).is_some_and且仅Value::Boolean(false)为假，不调用布尔类型提取，不将Nil、0或空字符串当假。独立测试对16/32两种宽度分别使用#t、符号、0、空表、空字符串、空向量及过程，全部保留BOM字符；省略与#f另验证自动识别相反端序并消除一个BOM。该可选参数的真值语义与其余端序参数的符号检查分别执行，不能混淆。

关联Rust测试：`java_bytevector_contract::mandatory_endianness_uses_scheme_truth_and_optional_bom_detection`。

### BV-13

非mandatory且至少有一个完整单元时，按大端读取首单元识别FEFF或反转BOM；识别后更新le并跳过恰一个单元，随后FEFF按真实字符解码。mandatory真值不进入识别分支，使用调用方端序并保留FEFF字符。独立测试覆盖UTF16/32、big/little及与传入端序相反的BOM，分别验证省略/#f去BOM与符号mandatory保留；不能用只检查big输入的例子代表所有端序。

关联Rust测试：`java_bytevector_contract::mandatory_endianness_uses_scheme_truth_and_optional_bom_detection`、`java_bytevector_contract::encoding_results_are_independent_mutable_and_bom_orders_are_respected`。

### BV-14

编码将字符标量写入新Vec<u8>并alloc可变Bytevector，解码将新字符Vec分配为可变String，未让结果与输入或前一结果共享可写槽。独立测试对三种UTF、两种端序的非空结果分别修改并检查输入及其他结果不变，同时核对公开可变性与原字节/字符值。空结果身份未被强化为标准要求，错误类型/端序及BOM的检查仍由各自合同覆盖，不从存储独立推断所有资源失败都可恢复。

关联Rust测试：`java_bytevector_contract::encoding_results_are_independent_mutable_and_bom_orders_are_respected`、`java_bytevector_contract::unicode_encoding_matches_host_utf8_utf16_and_scalar_words`。

### CND-001

复核官方7.2.1的扁平化顺序与对象身份：condition依实参次序复制组件句柄，重复简单条件不重新构造；simple-conditions构造不可变列表，保留每个record对象。空及多组件均用独立Condition类型表示，单组件采用复合表示是规范允许的选择。正例逐个eq?核对a/b/a及空组合，非条件反例现在保持assertion错误码。65536组件及stack_values另属实现限制，容器复制与全域OOM仍未验收。

关联Rust测试：`java_0163_conditioncontracttest_componentsflattenwithoutcopyingorreorderingsimpleconditions_1`、`java_0164_conditioncontracttest_componentsflattenwithoutcopyingorreorderingsimpleconditions_2`、`java_descriptors::compound_conditions_and_generated_operations_check_all_call_shapes`、`java_descriptors::condition_errors_keep_payload_codes_and_vm_recovery`。

### CND-002

condition_parts对Record按&condition祖先关系识别，不复用record?的opaque过滤；生成ConditionPredicate和ConditionAccessor同样按描述符身份沿父链匹配。opaque子条件正例验证record?为假而condition?、自有访问器及复合条件专用谓词仍有效，simple-conditions保留原对象。任意非条件对象矩阵均返回假，避免把普通record或描述符误当简单条件；本条没有承诺任意深继承，128层上限仍公开。

关联Rust测试：`java_0165_conditioncontracttest_opaqueconditionsubtypesremainconditionsandcanbeinspectedbytheirownoperations_1`、`java_descriptors::all_standard_condition_predicates_are_total_and_check_arity`。

### CND-003

工厂先检查rtd确为RecordType，再要求其沿父链属于&condition；只有随后才检查accessor过程域。标准及自定义条件描述符均接受，普通记录描述符、数值及#f拒绝。复审发现即时值被heap.get转成type，与JVM assertion不同，已修复descriptor域转换并增加未捕获码及同VM恢复反例。工厂严格域与生成谓词接受任意对象的总性是不同合同，不能混用。

关联Rust测试：`java_0167_conditioncontracttest_conditionoperationdomainsraiseassertionswithoutcallinganaccessoronmissingcomponents_1`、`java_0165_conditioncontracttest_opaqueconditionsubtypesremainconditionsandcanbeinspectedbytheirownoperations_1`、`java_descriptors::condition_errors_keep_payload_codes_and_vm_recovery`。

### CND-004

component按组件原顺序选择第一个与rtd匹配的后代；ConditionAccessor将回调交给Action::Apply及当前VM，而非嵌套同步求值，因而保留零/多值和捕获续延。三层重复字段例分别取1/2/5，两次续延恢复与可继续异常值束均有独立预期；缺组件先拒绝且回调计数不增加。坏proc新增who/message/irritants及uncaught直接检查，规范中proc单参属should，具体诊断载荷属于项目兼容政策。

关联Rust测试：`java_0166_conditioncontracttest_inheritedduplicatefieldsremainimmutableandselectthefirstmatchingcomponent_1`、`java_0168_conditioncontracttest_conditionoperationdomainsraiseassertionswithoutcallinganaccessoronmissingcomponents_2`、`java_0173_conditioncontracttest_accessorsresumemultipletimesthroughcapturedcontinuations_1`、`java_0174_conditioncontracttest_accessorcallbackhandlerspreservezeroandmultiplevalues_1`、`java_descriptors::condition_errors_keep_payload_codes_and_vm_recovery`。

### CND-005

record_form的condition分支将每个(field accessor)展开为immutable字段，省略sealed/opaque保持假，使用默认构造协议；父字段偏移来自parent.total，构造顺序为祖先字段在先。三层同名字段各自具有独立访问器并读取正确偏移，检查子字段不可变、未封闭且非opaque；重复字段名本身合法，重复生成绑定和非法field形状才是语法反例。继承的opaque规则仍遵循记录规范，不将局部默认值覆盖父类型的有效opacity。

关联Rust测试：`java_0166_conditioncontracttest_inheritedduplicatefieldsremainimmutableandselectthefirstmatchingcomponent_1`、`java_0169_conditioncontracttest_conditionsyntaxrequiresidentifiersanddistinctgeneratedbindings_1`、`java_0170_conditioncontracttest_conditionsyntaxrequiresidentifiersanddistinctgeneratedbindings_2`。

### CND-006

define-condition-type逐个检查类型名、父名、constructor、predicate及field/accessor为标识符，字段严格为两元素proper list；生成绑定在普通body定义展开中做重复与词法身份校验。十个坏语法经eval得到syntax条件，跨库导出宏、rename导入、同名局部数值遮蔽及再次eval均产生原宏绑定的正确条件。这里复审条件宏这一路径，不把它推广为所有记录隐式名称或所有phase卫生已经审完。

关联Rust测试：`java_0169_conditioncontracttest_conditionsyntaxrequiresidentifiersanddistinctgeneratedbindings_1`、`java_0185_conditioncontracttest_exportedconditionmacroskeephygieneacrossrenamingandeval_1`。

### CND-007

WithHandler将handler加入动态上下文并以HandlerExit保存退出责任；raise只移除当前最后一个handler，保留wind与先前handler，因此处理器内部再次raise调用先前处理器。可继续返回通过Raised帧恢复原动态上下文，正常thunk退出移除其安装身份。独立事件序列核对inner/outer各两次和返回111/112，处理器内续延再入得到13/102；这里核对动态区间与重新安装，不把同步回调或外部线程当作VM处理器执行。

关联Rust测试：`java_0175_conditioncontracttest_continuablehandlersusetheprevioushandlerthenreinstallthemselves_1`、`java_0177_conditioncontracttest_reenteringahandlercontinuationreinstallsitsoriginalhandleronreturn_1`、`java_0174_conditioncontracttest_accessorcallbackhandlerspreservezeroandmultiplevalues_1`。

### CND-008

非继续Raised帧无论收到零、一或多值都不能把结果当作raise返回；它构造&non-continuable后在当前也就是先前处理器链再次raise。原三种返回值数反例核对分类，但漏查JVM额外message与irritants；续审已固定三组载荷失败。专项直接回归同时核对精确message、完整返回值束、vector载荷身份和后续VM恢复。分类是规范must，附加载荷是兼容政策；资源失败仍按受控资源合同单列。

关联Rust测试：`java_0176_conditioncontracttest_noncontinuablehandlerreturnraisesforeveryreturnvaluecount_1`、`java_0182_conditioncontracttest_handlerandthunkarityfailuresreachtheinstalledorprevioushandler_2`、`java_descriptors::noncontinuable_return_conditions_keep_message_and_original_values`。

### CND-009

raise-continuable的Action::Raise携带continuable=true，Raised帧返回后恢复捕获的dynamic并让原Bundle继续deliver，不把零值替换为Unspecified，也不折叠多值。零及三值通过call-with-values传给list，回调与处理器内捕获续延多次恢复保留原handler身份；独立13/102结果区分返回位置和第二次raise。正常返回恢复自身而处理器内raise用先前handler，两种时刻分别验证。

关联Rust测试：`java_0174_conditioncontracttest_accessorcallbackhandlerspreservezeroandmultiplevalues_1`、`java_0177_conditioncontracttest_reenteringahandlercontinuationreinstallsitsoriginalhandleronreturn_1`、`java_0175_conditioncontracttest_continuablehandlersusetheprevioushandlerthenreinstallthemselves_1`。

### CND-010

lower_guard用外层escape续延承载子句dispatch thunk，处理器遇异常时先跳到guard外部再执行隐式cond，因此正文dynamic-wind的after先于测试及=>接收器，子句中raise使用外层handler。事件例严格得到before/after/test/outer并返回42；坏变量、空绑定、缺body、非末else和畸形=>经eval得到syntax条件。新鲜内部名字及Core/Builtin标记不依赖调用方同名变量，不能用直接在handler内运行cond替代。

关联Rust测试：`java_0178_conditioncontracttest_guardtestsandreceiversusetheouterdynamicenvironment_1`、`java_descriptors::guard_rejects_malformed_binding_and_cond_clauses`。

### CND-011

无else时lower_guard补fallback，通过handler内捕获的resume回到原raise动态位置再调用raise-continuable；当前handler已移除，所以交给guard外层处理器。这个中间可继续调用用于保留原raise自身的继续或非继续协议，不能据辅助调用名字推导外部语义改变。事件顺序before/after/before/outer/after验证先退出再重新进入正文wind及最终清理，原对象42经外部escape返回，匹配子句测试也有独立外层环境对照。

关联Rust测试：`java_0179_conditioncontracttest_guardreraisescontinuableobjectsintheoriginalwindenvironment_1`、`java_0178_conditioncontracttest_guardtestsandreceiversusetheouterdynamicenvironment_1`。

### CND-012

guard展开的最终thunk调用继承原tail位置，cond最后子句经正常尾上下文编译；成功正文用call-with-values收集Bundle并以apply values透明重放。独立例将零值送给list得到空表，并在处理器子句中尾递归20000次返回42，排除丢值或不断增长普通返回帧。七类坏guard形状独立拒绝，不把长深调用通过等同于所有编译深度、资源或硬实时边界已完成。

关联Rust测试：`java_0180_conditioncontracttest_guardsupportszerovaluesandtailrecursioninhandlerclauses_1`、`java_descriptors::guard_rejects_malformed_binding_and_cond_clauses`。

### CND-013

with-exception-handler先验证handler与thunk均为过程但不提前调用或推断形参数量；thunk实际零参invoke时已安装新handler，错误handler实际接收单参时当前handler已撤下，arity失败由先前handler处理。四类坏域及arity例和values处理器返回后non-continuable例区分此顺序；公开with/raise/raise-continuable少多参另核对。标准允许更早检查handler适用性，本实现选择与JVM相同的实际应用时检查。

关联Rust测试：`java_0181_conditioncontracttest_handlerandthunkarityfailuresreachtheinstalledorprevioushandler_1`、`java_0182_conditioncontracttest_handlerandthunkarityfailuresreachtheinstalledorprevioushandler_2`、`java_descriptors::exceptions_and_sorting_check_all_public_arities`。

### CND-014

逐行对照官方7.3及端口条件标准父图与两端声明表：error/violation属于serious，no-nans/no-infinities属于implementation-restriction，文件保护与只读及编码/解码的继承和字段均匹配。独立27类型父链模型检查全部729个谓词关系，构造器按继承字段总数拒绝少/多参，载荷保持原对象。标准条件没有为message构造器发明额外字符串must检查；error过程自己的message严格域是另一接口，不混同。

关联Rust测试：`java_boundary_models::condition_hierarchy_matches_every_independent_parent_chain`、`java_0171_conditioncontracttest_standardconditionconstructorscheckallrequiredfieldcounts_1`、`java_0172_conditioncontracttest_conditionfieldsretainpayloadidentitywithoutinventingextramessagedomains_1`、`java_descriptors::standard_fields_select_first_subtype_and_retain_arbitrary_payloads`。

### CND-015

error与assertion-violation至少两参，who必须为#f、symbol或string，message必须string；failure_condition分别放入&error或&assertion、&message、完整irritants列表，仅who非#f才增加&who，随后非继续raise。正例精确核对两种主类型、message、irritants及who有无，四个非法域和所有公开arity反例拒绝。条件构造器本身允许更宽载荷不取消此过程的严格域；具体原生错误码属于兼容合同，不能以同一Scheme条件替代观察。

关联Rust测试：`java_0183_conditioncontracttest_errorandassertionconstructexpectedcompoundfieldsandvalidatedomains_1`、`java_0184_conditioncontracttest_errorandassertionconstructexpectedcompoundfieldsandvalidatedomains_2`、`java_descriptors::exceptions_and_sorting_check_all_public_arities`。

### CND-016

隐式访问器和修改器在record_form内通过contextual_name(type_name, generated_name)生成，字段名称只提供拼接文本，不提供其引入mark。直接四种宏形态分别捕获field或type并在syntax-rules及syntax-case执行，外层同名setter数值不能截获引用。显式名称仍保留调用者给定标识符上下文，不将全部名称粗略改为记录上下文；同名不同标记字段和类型分别验证。

关联Rust测试：`java_1196_recordcontracttest_implicitmutablenameskeeptherecordcontextinbothmacroengines_1`、`java_alignment_contracts::mixed_context_mutable_record_names_follow_type_not_field`。

### CC-PREDICATE-TOTAL

标准谓词只在条件组件中按类型身份查祖先，非条件对象均返回#f；condition?对空复合条件为真，而condition-predicate对&condition生成的谓词在空复合条件上为假，因为没有匹配组件。任意对象矩阵覆盖布尔、空表、数值、符号、字符串、向量、字节向量、过程、端口及普通描述符；全部公开谓词都验证少/多参数失败。具体错误码另由新增工厂与生成过程测试验证，不能只用guard的真值隐去不同码。

关联Rust测试：`java_descriptors::all_standard_condition_predicates_are_total_and_check_arity`、`java_descriptors::compound_conditions_and_generated_operations_check_all_call_shapes`、`java_boundary_models::condition_hierarchy_matches_every_independent_parent_chain`。

### CC-FIELD-DOMAINS

标准accessor在首个匹配后代组件上按祖先字段偏移读取Value句柄，不重建载荷；15种构造/字段组合用vector载荷及eq?核对身份，复合条件首部放不匹配warning以排除错误取首项。零/多参、#f即时值、空复合条件与仅warning条件分别拒绝，修复后的即时值错误码为assertion。字段表中的message、irritants、who、syntax与各I/O载荷遵循各自标准域说明，不额外发明构造器限制或宣称所有I/O运行路径完成。

关联Rust测试：`java_descriptors::standard_fields_select_first_subtype_and_retain_arbitrary_payloads`、`java_0166_conditioncontracttest_inheritedduplicatefieldsremainimmutableandselectthefirstmatchingcomponent_1`、`java_descriptors::condition_errors_keep_payload_codes_and_vm_recovery`。

### RCD-001

合法非尾调用不再因旧的4096固定帧阈值提前终止；控制增长改由显式资源预算裁定，超过预算返回Resource并可在同一VM继续求值。深调用迁移测试及边界模型均检查结果、错误分类和恢复，未把宿主政策称作标准语言异常。

关联Rust测试：`java_0186_controldepthtest_nontailcallscanexceedtheformerfixedcontrollimit_1`、`java_boundary_models::deep_control_limits_and_call_trace_truncation_preserve_recovery`。

### RCD-002

深层值接收器仍将多个返回值完整传递给表达式continuation；执行栈扩展和恢复不会丢失第二个及后续值。对应迁移场景比较最终值束与错误状态，覆盖超过旧控制深度的接收路径，而不是只检查单值结果。

关联Rust测试：`java_0189_controldepthtest_deepvaluereceiverskeepbothvalues_1`。

### RCD-003

尾调用路径复用活动调用者状态，不保留无界历史帧；固定深度场景连续递归后返回精确结果，并由边界模型检查调用轨迹截断和恢复。显式累计资源仍可限制总执行量，但不改变尾位置的语义恒定深度。

关联Rust测试：`java_0192_controldepthtest_propertailcallskeepconstantactivecallerdepth_1`、`java_boundary_models::deep_control_limits_and_call_trace_truncation_preserve_recovery`。

### RCD-004

深续延恢复保存的调用者、handler和dynamic-wind环境；before/after按进入和退出各执行一次，continuation重新进入后仍能继续到原调用点。独立迁移测试覆盖续延、嵌套handler、wind与资源边界，失败后恢复检查保留动态环境而非只比较最终整数。

关联Rust测试：`java_0190_controldepthtest_adeepcontinuationcanrestoreallsavedcallers_1`、`java_0187_controldepthtest_deeplynestedhandlersrestoretheirparentsandpermitcontinuablereturn_1`、`java_0188_controldepthtest_deepwindscopesexecuteeverybeforeandafterexactlyonce_1`、`java_boundary_models::deep_control_limits_and_call_trace_truncation_preserve_recovery`。

### CORE-DEFINE

definition分别将变量初始化、无初值、固定/点形参和整rest形参过程定义化为名字及RHS；body_region在求值前Declare全部局部定义，随后按正文顺序Initialize。无初值使用Unspecified作为已完成初始化的值，不等于仍为None的递归未初始化单元。测试确认顶层和内部无初值定义可set!，点形参空rest正确，内部定义拥有整个正文区域且顺序赋初值；不将顶层交互重定义的宽松政策扩展到库。

关联Rust测试：`java_0240_derivedsyntaxtest_definitionswithoutinitializerscreateanassignablelocation_1`、`java_0241_derivedsyntaxtest_definitionswithoutinitializerscreateanassignablelocation_2`、`java_0748_languagefoundationtest_fixedrestanddottedproceduredefinitions_3`、`java_0079_bodybindingregiontest_bodydefinitionshavethewholebodyregionandsequentialinitialization_1`。

### CORE-CLOSURE

Closure捕获Env句柄而非复制变量值，invoke每次为固定和rest实参分配新Env并链接捕获环境，因此赋值与续体重入观察相同位置，不同调用仍有独立形参位置。正文最后一项以tail编译并由Return转交完整Bundle。固定与rest例、共享n的multi-shot例及33种尾上下文的零一多值/3000次有界帧检查共同覆盖，不把有界测试当作所有程序终止或无限内存承诺。

关联Rust测试：`java_0746_languagefoundationtest_fixedrestanddottedproceduredefinitions_1`、`java_0747_languagefoundationtest_fixedrestanddottedproceduredefinitions_2`、`java_0766_languagefoundationtest_continuationsaremultishotandpreservesharedcells_1`、`java_core_control::all_tail_contexts_preserve_zero_one_and_many_values`、`java_core_control::every_tail_context_keeps_bounded_frames_for_3000_calls`。

### CORE-IF

compile_if恰接受二或三个操作数，先以非尾单值上下文计算test，再JumpFalse选择一个分支；VM仅把Boolean(false)当假。两个分支继承外部tail，缺少alternate时合成Unspecified，不对分支结果做单值压缩。尾矩阵覆盖真/假分支和省略alternate的选中consequent，畸形arity反例在eval成为syntax条件，零值test按明确的本地单值政策拒绝。

关联Rust测试：`java_core_control::all_tail_contexts_preserve_zero_one_and_many_values`、`java_0203_coresyntaxcontrolcontracttest_missingbodiesandmalformedcoreformsaresyntaxconditions_1`、`java_0761_languagefoundationtest_multiplevaluesarenotsilentlycoercedtolists_7`。

### CORE-ASSIGN

set!先验证目标为标识符及两个操作数，通过identifier_binding得到实际Runtime slot，Op::Set沿Env链更新已有单元，不新建同名遮蔽。内部定义与形参位于不同区域，故内部赋值不会改外层捕获形参。固定绑定身份和遮蔽测试核对同一单元与独立单元，数字目标及缺RHS为syntax反例；导入赋值普通编译为syntax、eval上下文为assertion，保留标准专项的责任区别。

关联Rust测试：`java_0051_bindingcontextidentitytest_referencesassignmentandfreeidentityuseoneactualcell_1`、`java_0052_bindingcontextidentitytest_referencesassignmentandfreeidentityuseoneactualcell_2`、`java_0082_bodybindingregiontest_assigninganinternalbindingdoesnotmodifyacapturedformal_1`、`java_0203_coresyntaxcontrolcontracttest_missingbodiesandmalformedcoreformsaresyntaxconditions_1`。

### CORE-COND

cond以Dup保留唯一test结果，test-only直接返回它，=>仅在真时求接收器并Call一个原值；else必须最后且有正文。case先求key一次，CaseMatch对常量逐项eqv；and/or保留短路原值且仅最后操作数继承tail。副作用计数、receiver、未选未绑定分支、空and/or和多值例配合33尾上下文检查，错误else次序/receiver形状拒绝；未强制规范没有指定的普通过程实参求值顺序。

关联Rust测试：`java_0245_derivedsyntaxtest_condevaluatestestonceandsupportsreceiverandmultiplevalues_1`、`java_0246_derivedsyntaxtest_condevaluatestestonceandsupportsreceiverandmultiplevalues_2`、`java_0248_derivedsyntaxtest_condevaluatestestonceandsupportsreceiverandmultiplevalues_4`、`java_0249_derivedsyntaxtest_condevaluatestestonceandsupportsreceiverandmultiplevalues_5`、`java_0266_derivedsyntaxtest_caseuseseqvandevaluateskeyonce_1`、`java_0242_derivedsyntaxtest_logicalformsshortcircuitpreservevaluesandtailcalls_1`、`java_core_control::all_tail_contexts_preserve_zero_one_and_many_values`。

### CORE-BIND

parallel let的实参在外部区域编译；let*逐层新建区域；letrec先Declare所有名字并完成全部RHS后逆序取栈Initialize，letrec*则逐项求值赋值。多值并行形式先保存各Bundle再建共同Env，顺序形式每组建新区域，支持空、全rest与点形参。固定反例覆盖未初始化读取/赋值、值数和并行重名，正例区分外层9与新1。选择左至右求RHS是允许的实现选择，不能据此让letrec初始化提前可见。

关联Rust测试：`java_0254_derivedsyntaxtest_recursiveinitializationdistinguishesparallelandsequential_1`、`java_0255_derivedsyntaxtest_recursiveinitializationdistinguishesparallelandsequential_2`、`java_0256_derivedsyntaxtest_recursiveinitializationdistinguishesparallelandsequential_3`、`java_0258_derivedsyntaxtest_multiplevaluebindingsrespectscopeandrestarity_1`、`java_0259_derivedsyntaxtest_multiplevaluebindingsrespectscopeandrestarity_2`、`java_0260_derivedsyntaxtest_multiplevaluebindingsrespectscopeandrestarity_3`、`java_0262_derivedsyntaxtest_multiplevaluebindingsrespectscopeandrestarity_5`、`java_0264_derivedsyntaxtest_multiplevaluebindingsrespectscopeandrestarity_7`、`java_0265_derivedsyntaxtest_multiplevaluebindingsrespectscopeandrestarity_8`。

### CORE-BEGIN

expand_body用显式pending栈拼接定义区begin，所有定义仍进入同一个BodyExpansion与定义区域；compile_begin用于表达式时拒绝零项，仅末项继承tail。Op::Pop调用pop_bundle而非pop，故非末项可丢弃零个或任意多个值，不误触单值限制。正文拼接与空表达式反例配合14种非末序列上下文及33种尾上下文验证，顶层宽松空拼接和内部必须有末表达式分别处理。

关联Rust测试：`java_1322_syntaxbodytest_spliceddefinitionssharethecompletebodyregionandinitializeinorder_1`、`java_1334_syntaxbodytest_emptydefinitionsplicesandemptyexpressionshavedistinctrules_1`、`java_1335_syntaxbodytest_emptydefinitionsplicesandemptyexpressionshavedistinctrules_2`、`java_core_control::nonfinal_sequence_contexts_discard_every_value_count`、`java_core_control::all_tail_contexts_preserve_zero_one_and_many_values`。

### CORE-ASSERT

按官方11.14纠正两端共同缺陷：先求表达式一次，Dup及JumpFalse消耗副本判断，仅#f进入失败；真路径保留原Value，故数字、空表及可变pair/vector身份都保留，失败路径清理原值再产生assertion与message条件。原表达式作为irritant保留，who按JVM既有策略不提供。九项规范及十项跨实现专项、直接身份/求值次数/错误值数/遮蔽回归共同验证；JVM以显式独立补丁版为参考，未重写原冻结提交。

关联Rust测试：`java_core_control::assert_preserves_the_original_true_value_once_and_matches_jvm_conditions`、`java_0203_coresyntaxcontrolcontracttest_missingbodiesandmalformedcoreformsaresyntaxconditions_1`。

### CORE-APPLY

apply至少要求过程和尾列表，复制中间固定实参后通过elements验证并展开最后proper list；返回Action::Apply让invoke循环直接更换待调过程和实参，未添加Rust递归或多余Scheme返回帧。正例含固定前缀、点形参和10000次递归，反例含少参、非过程及不正规尾列表。实际过程域和arity由最终invoke检查，elements的资源/取消错误不作为普通类型错误吞掉；循环尾列表同样不可能无限遍历。

关联Rust测试：`java_0751_languagefoundationtest_applyisatailtransferandchecksproperlists_1`、`java_0752_languagefoundationtest_applyisatailtransferandchecksproperlists_2`、`java_0753_languagefoundationtest_applyisatailtransferandchecksproperlists_3`、`java_0754_languagefoundationtest_applyisatailtransferandchecksproperlists_5`、`java_core_control::control_arity_and_actual_callback_domains_match_original_matrix`、`java_core_control::every_tail_context_keeps_bounded_frames_for_3000_calls`。

### CORE-CONTINUATION

standard_procedure把call/cc规范化到call-with-current-continuation，Capture复制帧和动态上下文但保留Env/Value句柄；Continuation可多次使用，恢复时共享赋值位置而非历史值。实参Bundle按调用个数交给目标续体，值数由恢复后的上下文决定。待求操作数求和、两值逃逸和三次重入共享n的结果为独立可观察证据；实际回调非过程或错误arity另拒绝，快照的内存收费与公开资源上限仍适用。

关联Rust测试：`java_0763_languagefoundationtest_continuationsescapeandrestorependingoperandstacks_1`、`java_0764_languagefoundationtest_continuationsescapeandrestorependingoperandstacks_2`、`java_0765_languagefoundationtest_continuationsescapeandrestorependingoperandstacks_3`、`java_0766_languagefoundationtest_continuationsaremultishotandpreservesharedcells_1`、`java_core_control::control_arity_and_actual_callback_domains_match_original_matrix`。

### CORE-VALUES

values直接Return原实参Bundle；call-with-values安装Receiver，producer返回后以完整Bundle调用consumer，未先转换列表或单值。33尾上下文逐一传递零/一/三值，14种非末序列丢弃零/多值；单值加法实参和if测试拒绝多/零值，consumer固定一参拒绝两值。单值上下文的确定拒绝为本项目明确政策，不把规范允许未指定的所有值数情形统一说成强制assertion。

关联Rust测试：`java_core_control::all_tail_contexts_preserve_zero_one_and_many_values`、`java_core_control::nonfinal_sequence_contexts_discard_every_value_count`、`java_0757_languagefoundationtest_multiplevaluesarenotsilentlycoercedtolists_3`、`java_0760_languagefoundationtest_multiplevaluesarenotsilentlycoercedtolists_6`、`java_0761_languagefoundationtest_multiplevaluesarenotsilentlycoercedtolists_7`、`java_0762_languagefoundationtest_multiplevaluesarenotsilentlycoercedtolists_8`。

### CORE-WIND-LAZY

dynamic-wind入口仅检查三个实参，Wind action先调用before；只有before正常返回后WindEnter才检查thunk并激活动态区域。after由WindExit或transfer真正调用时验证，before逃逸时不预先检查未执行回调。钩子返回Bundle由帧派发丢弃，thunk结果经Preserve越过after完整返回。固定矩阵覆盖before逃逸绕过坏thunk/after、延迟错误及多值hook，防止提前域检查改变可观察控制流。

关联Rust测试：`java_0193_coresyntaxcontrolcontracttest_dynamicwinddoesnotinspectthunkorafterwhenbeforeescapes_1`、`java_0194_coresyntaxcontrolcontracttest_dynamicwindchecksdelayedcallsanddoesnotenteranonexistentthunk_1`、`java_0195_coresyntaxcontrolcontracttest_dynamicwindchecksdelayedcallsanddoesnotenteranonexistentthunk_2`、`java_0196_coresyntaxcontrolcontracttest_dynamicwindchecksdelayedcallsanddoesnotenteranonexistentthunk_3`。

### CORE-WIND-TRANSFER

transfer以动态区域唯一id求当前与目标wind共同前缀，先逐层离开非共同后缀，再逐层进入目标；离开时先移除区域再after，进入时before正常返回后才push区域。Transfer帧承载未完成切换，hook里的续体调用可clear_frames并替换整个过程，因而放弃原跳转；共同父wind不重新运行钩子。兄弟切换和before再次逃逸的固定日志验证顺序与激活时点，handler集合另随钩子所属上下文恢复。

关联Rust测试：`java_0197_coresyntaxcontrolcontracttest_siblingcontinuationtransfersleavethecommonwindextentinplace_1`、`java_0198_coresyntaxcontrolcontracttest_beforecanabandonareentrywithoutactivatingthatwind_1`、`java_0199_coresyntaxcontrolcontracttest_beforecanabandonareentrywithoutactivatingthatwind_2`。

### CORE-NAMED-LET

compile_named_bindings先在独立thunk作用域Declare并Initialize循环闭包，取得该闭包后pop_scope，再在调用方原作用域编译全部初始化表达式；故初始化中的loop仍引用外层10，而正文可递归引用新loop。闭包参数通过prepare_closure检查重复，外层Call继承tail。10000步求和和33尾上下文帧上界验证递归路径，重复形参反例拒绝；循环名不错误地扩张到初始化器区域。

关联Rust测试：`java_0251_derivedsyntaxtest_namedletdoesnotexposeloopnametoinitializers_1`、`java_0252_derivedsyntaxtest_namedletdoesnotexposeloopnametoinitializers_2`、`java_0253_derivedsyntaxtest_namedletdoesnotexposeloopnametoinitializers_3`、`java_core_control::every_tail_context_keeps_bounded_frames_for_3000_calls`。

### CORE-QUASIQUOTE

qq按keyword绑定身份识别marker并递增/递减嵌套层数，仅最外活跃unquote执行；sequence上下文允许多操作数unquote/splice，经私有cons/append构造，点尾单独展开，向量最终list->vector。qq_cons只折叠两侧Constant，静态部分导入为不可变，插入的运行时对象保持原身份与可变性。嵌套、点尾、向量、裸splice及静态折叠不隐藏坏marker反例共同核对；折叠工作和深度上限为实现限制。

关联Rust测试：`java_0272_derivedsyntaxtest_quasiquotehandlesnestedmarkersdottedtailssplicesandvectors_1`、`java_0273_derivedsyntaxtest_quasiquotehandlesnestedmarkersdottedtailssplicesandvectors_2`、`java_0274_derivedsyntaxtest_quasiquotehandlesnestedmarkersdottedtailssplicesandvectors_3`、`java_0276_derivedsyntaxtest_quasiquotehandlesnestedmarkersdottedtailssplicesandvectors_5`、`java_1172_quasiquoteliteraltest_insertedmutableobjectsretainidentityandmutability_1`、`java_1173_quasiquoteliteraltest_literalfoldingdoesnothidemalformedmarkersormultiplevalues_1`。

### CORE-CONTROL-BODY

when/unless至少一个正文表达式，经核心if/begin保留选中分支tail。do降低为私有named-let，所有step作为同次调用实参在旧环境计算，无step复用原变量，终止无结果合法返回未指定值；case-lambda按源序保存闭包并选择第一条匹配arity，空集合合法但任何调用失败。同步Fibonacci步骤、10000轮累加、重叠子句与空集合正反例验证，缺正文、重复do变量和坏step形状均syntax拒绝。

关联Rust测试：`java_0269_derivedsyntaxtest_whenunlessanddopreservesimultaneousupdates_1`、`java_0270_derivedsyntaxtest_whenunlessanddopreservesimultaneousupdates_2`、`java_0271_derivedsyntaxtest_whenunlessanddopreservesimultaneousupdates_3`、`java_0285_derivedsyntaxtest_caselambdaselectsthefirstmatchingclauseandcaptureslexicalcells_1`、`java_0290_derivedsyntaxtest_caselambdaselectsthefirstmatchingclauseandcaptureslexicalcells_6`、`java_0203_coresyntaxcontrolcontracttest_missingbodiesandmalformedcoreformsaresyntaxconditions_1`。

### ENS-001

make-enumeration先要求有限正规符号列表，BTreeSet仅判断是否已见，输出names仍按原输入首次出现顺序push；每次alloc新的不可变Vector作为类型身份，空全集也独立。测试(c a c b a)得到(c a b)，同符号内容两次构造不能做同类型union，空类型也保持这一规则；不同符号超过65536是已公开实现限制，不误将有序集合的排序当规范全集顺序。

关联Rust测试：`java_0366_enumerationcontracttest_indexersandconstructorsusethewholeuniverseandcanonicalfirstoccurrenceorder_1`、`java_0369_enumerationcontracttest_invalidsymbollistsanddifferenttypealgebraraiseassertions_2`、`java_0371_enumerationcontracttest_emptyuniversesarefreshtypesbutequalassetsandprojectionkeepsthetargettype_1`。

### ENS-002

enum-set-universe复用输入的universe Value并建立全true成员位，不受输入子集当前成员限制；结果分配新Enumeration但类型仍由相同全集存储身份表示。测试从空子集提取完整(c a b)，并对投影后的全集与目标集合做相等及同类型运算；空全集同样返回空成员集合，不借机重新创建类型或泄露其他全集。

关联Rust测试：`java_0366_enumerationcontracttest_indexersandconstructorsusethewholeuniverseandcanonicalfirstoccurrenceorder_1`、`java_0371_enumerationcontracttest_emptyuniversesarefreshtypesbutequalassetsandprojectionkeepsthetargettype_1`。

### ENS-003

enum-set-indexer先检查输入set，再返回恰一个形参的Scheme闭包，闭包捕获整个类型来源；%enum-index搜索全集names并返回精确零基下标，非符号或未找到统一为#f。固定测试从只有b的子集取得c/a/b的0/1/2，下标不随成员改变；数值、#f、字符串及列表均返回#f，生成闭包的零参与多参另检查assertion，遵循value域而非仅symbol域。

关联Rust测试：`java_0366_enumerationcontracttest_indexersandconstructorsusethewholeuniverseandcanonicalfirstoccurrenceorder_1`、`java_0367_enumerationcontracttest_everyprocedurerejectswrongarityandnonsetarguments_3`。

### ENS-004

constructor同样先检查set并捕获原universe；%enum-create创建全false位，再按每个输入符号在全集的位置设true，允许重复并保持类型。测试以空子集生成constructor后仍能构造b/c，重复不增加成员；非符号、域外名字及不正规列表均assertion，闭包arity也与公开过程分别验证。elements的取消、资源及实现限制错误原样传播，不作为坏列表统一吞掉。

关联Rust测试：`java_0366_enumerationcontracttest_indexersandconstructorsusethewholeuniverseandcanonicalfirstoccurrenceorder_1`、`java_0368_enumerationcontracttest_invalidsymbollistsanddifferenttypealgebraraiseassertions_1`、`java_0367_enumerationcontracttest_everyprocedurerejectswrongarityandnonsetarguments_3`。

### ENS-005

enum-set->list将全集names与成员位按相同位置zip，过滤未选位后建立新列表，输出次序由全集而非构造参数决定。固定(c a c b a)全集及(b c b)构造结果得到(c b)；独立三元素位集合的64对子集运算同时回读两输入，验证输出顺序及输入成员未改变。符号本身保留身份，返回列表可写不代表枚举集合可变。

关联Rust测试：`java_0366_enumerationcontracttest_indexersandconstructorsusethewholeuniverseandcanonicalfirstoccurrenceorder_1`、`java_collection_models::every_subset_pair_matches_independent_bit_sets`。

### ENS-006

member?从第二参数提取set，对第一参数要求symbol后按全集名字定位，再读取该位置的成员位；全集内但未选、域外名字均返回#f，实际选中返回#t。固定测试分别验证a与x，非法组含非符号成员，独立过程合同遍历少参、多参及非set输入。该入口的symbol域与indexer的任意value域分开，未为方便而采用同一个域拒绝规则。

关联Rust测试：`java_0377_enumerationtest_constructorsremoveduplicatesandkeepuniverseorder_2`、`java_0368_enumerationcontracttest_invalidsymbollistsanddifferenttypealgebraraiseassertions_1`、`java_collection_models::every_enumeration_procedure_checks_arity_and_set_domains`。

### ENS-007

subset?先要求左全集的每个名字存在于右全集，再逐个已选成员检查右集合实际选中，两条件以逻辑与组合，完全不要求类型存储身份相同。独立三符号域遍历全部729种合法全集/成员配对，以整数掩码分别计算全集包含和成员包含；同类型64对另核验。即使两边都是空成员，左全集未包含于右全集也不能误返回真。

关联Rust测试：`java_collection_models::every_small_cross_type_universe_and_subset_matches_projection_model`、`java_collection_models::every_subset_pair_matches_independent_bit_sets`。

### ENS-008

enum-set=?检查全集长度、名字集合相等及两方向成员包含，不比较universe存储Value，故不同创建次序或不同类型的相同全集与成员可以相等。729组独立掩码预期同时检查成员与全集；固定反序(a b)/(b a)返回真，两个不同空类型也相等，而相同空成员配不同全集不能相等。此语义与union等要求相同类型的域检查有意区分。

关联Rust测试：`java_collection_models::every_small_cross_type_universe_and_subset_matches_projection_model`、`java_0365_enumerationcontracttest_crosstypeprojectionusesthetargetuniverseandpreservesitstype_2`、`java_0371_enumerationcontracttest_emptyuniversesarefreshtypesbutequalassetsandprojectionkeepsthetargettype_1`。

### ENS-009

union先以universe Value身份要求两集合属于同一枚举类型，之后按同位置成员位计算a||b并分配新Enumeration；原members是只读快照，不修改输入。独立三元素全集64对子集以x|y为预期，并在每次运算后回读x/y验证不变；不同创建实例即使名字与顺序完全相同仍assertion，不能用enum-set=?替代同类型域检查。

关联Rust测试：`java_collection_models::every_subset_pair_matches_independent_bit_sets`、`java_0369_enumerationcontracttest_invalidsymbollistsanddifferenttypealgebraraiseassertions_2`。

### ENS-010

intersection通过相同universe身份检查后，逐成员位置计算a&&b，返回同类型新集合，未修改两来源位数组。独立模型遍历固定三元素全集全部64对子集并用x&y建立预期，空交集和全集均包含；固定错误组明确对内容相同却新创建的两个类型要求assertion。因此跨类型符号交集必须使用projection，不能被intersection悄悄接受。

关联Rust测试：`java_collection_models::every_subset_pair_matches_independent_bit_sets`、`java_0369_enumerationcontracttest_invalidsymbollistsanddifferenttypealgebraraiseassertions_2`。

### ENS-011

difference的默认代数分支在已校验公开操作名、arity及同一universe后计算a&&!b，方向保持第一集合减第二集合。64对子集独立位模型使用x&!y核对全部结果，并回读来源以确认非破坏语义；固定错误组含两个同内容不同类型的difference，要求assertion。返回集合复用左类型，不重新创建全集，空差集同样保留原类型。

关联Rust测试：`java_collection_models::every_subset_pair_matches_independent_bit_sets`、`java_0369_enumerationcontracttest_invalidsymbollistsanddifferenttypealgebraraiseassertions_2`。

### ENS-012

complement仅对members已有位取反，并复用原universe，不对整个符号空间求补，也不会新增域外名字。固定三元素独立模型对全部八个子集以7 xor x为预期，重复对子集组合回读原集合确认不变；空全集固定测试结果仍空，类型可继续参与同类型运算。长度为全集大小的位数组提供边界，不依赖机器字掩码宽度。

关联Rust测试：`java_collection_models::every_subset_pair_matches_independent_bit_sets`、`java_0371_enumerationcontracttest_emptyuniversesarefreshtypesbutequalassetsandprojectionkeepsthetargettype_1`。

### ENS-013

projection按other_names即目标全集的顺序遍历，每个目标名字仅从来源members判断是否选中；不读取目标的成员位来限制结果，最后将other_universe作为结果类型。729组独立集合模型以x&目标全集为预期并把结果与目标子集union验证类型；固定(a b c)投向(d c a)的空子集仍得到(c a)，防止误用目标成员或保留来源顺序和类型。

关联Rust测试：`java_collection_models::every_small_cross_type_universe_and_subset_matches_projection_model`、`java_0364_enumerationcontracttest_crosstypeprojectionusesthetargetuniverseandpreservesitstype_1`。

### ENS-014

正文展开阶段为成员宏和集合宏登记当前定义区域绑定，保留重复/导入冲突检查，并生成fresh私有runtime变量承载make-enumeration；集合宏引用具体Runtime binding，避免使用位置捕获。测试覆盖局部嵌套同名、宏生成定义、每次函数调用的新类型，以及库导出和前缀别名共享原全集；局部定义不会泄漏到外部区域，生成类型只在执行对应定义时创建。

关联Rust测试：`java_0374_enumerationcontracttest_enumerationdefinitionsarehygienicinnestedbodiesandusesymbolnamesonly_1`、`java_0375_enumerationcontracttest_enumerationdefinitionsarehygienicinnestedbodiesandusesymbolnamesonly_2`、`java_0387_enumerationtest_localenumshavefreshidentitiesandlibrarymacroskeepthedefininguniverse_1`、`java_0388_enumerationtest_localenumshavefreshidentitiesandlibrarymacroskeepthedefininguniverse_2`。

### ENS-015

枚举Transformer先要求正规应用，成员宏恰有一个成员，集合宏允许零个及重复成员；每个参数只取标识符原始name并在已声明名字表内检查，不求值或使用其词法值绑定。编译扫描展开未执行分支和未调用lambda，因此其中坏成员仍拒绝；测试覆盖死分支、未调用体、点尾、裸宏、eval错误条件和局部同名值遮蔽，保留syntax错误而非等到运行时assertion。

关联Rust测试：`java_0372_enumerationcontracttest_enumerationmacroscheckunusedbranchesanduncalledbodiesatexpansion_1`、`java_0373_enumerationcontracttest_enumerationmacroscheckunusedbranchesanduncalledbodiesatexpansion_3`、`java_final_language::enumeration_error_codes_cover_every_unused_form`、`java_0374_enumerationcontracttest_enumerationdefinitionsarehygienicinnestedbodiesandusesymbolnamesonly_1`。

### SRT-001

%sort按n/2拆为保留原次序的两半，%merge仅在right严格小于left时先取右，否则取左，因此相等键保持原输入先后；vector-sort经列表相同实现再新建向量。独立测试遍历四元素三键全部81个输入，元素附原位置标签并以宿主稳定排序作预期，三个入口均核对完整标签顺序；固定重复键例补充直接语言结果，不以单纯数值升序代替稳定性检查。

关联Rust测试：`java_collection_models::all_short_sort_sequences_match_independent_stable_ordering`、`java_1312_standardlisttest_sortingisstableanddoesnotmutatethesource_1`。

### SRT-002

非破坏列表排序只用cons/reverse/append生成spine，允许基例或剩余尾共享，未set-car!/set-cdr!；向量入口先vector->list再list->vector，返回可变新向量。81组模型每次回读原列表及原向量；边界测试含空、单元素、已排序、不可变输入及eq?元素身份，另修改结果验证来源不变。标准允许的列表尾共享没有被额外收紧成所有节点都必须新分配。

关联Rust测试：`java_collection_models::all_short_sort_sequences_match_independent_stable_ordering`、`java_1272_sortingcontracttest_emptysingletonandalreadysortedinputspreserveelementsandinput_1`、`java_1274_sortingcontracttest_resultvectorsaremutableanddonotaliasunsortedinputs_1`。

### SRT-003

源码递归划分floor(n/2)与ceil(n/2)，合并每次比较至少移除一方一个节点，故比较次数满足C(n)<=C(floor(n/2))+C(ceil(n/2))+n-1；两边传入比较器的car均来自输入。计数探针对8/32/128/512置换在三个入口检查n*log2(n)上界，81组标签测试补充参数来源。渐近结论来自实现结构，有限计数仅回归，不规定未指定比较顺序或推荐依赖副作用的比较器。

关联Rust测试：`java_collection_models::sort_comparison_counts_stay_within_n_log_n`、`java_collection_models::all_short_sort_sequences_match_independent_stable_ordering`。

### SRT-004

比较器在原VM中执行，捕获的续体恢复Scheme局部状态；非破坏合并的out只经新cons累计并reverse/append返回，重入不对先前已返回节点写入，向量结果每次经list->vector独立分配。固定续体测试保存首个比较调用的k，首次返回后把结果第一槽改99，再重入并要求先前对象仍保留99及原后缀。该要求仅保护旧返回值，不强行固定再次返回的排序结果或身份。

关联Rust测试：`java_1277_sortingcontracttest_continuationreentrydoesnotmutateanearliernondestructiveresult_1`。

### SRT-005

vector-sort!先完成列表排序，再以vector-set!按索引写回原向量，返回未指定值；当前实现稳定且O(n log n)比较，比标准最低要求更强但不提升可移植承诺。81种输入同时检查目标完整内容，空向量无写入合法，非空不可变向量在实际写入时报assertion；固定域反例同时检查非向量与arity，测试不依赖过程返回值。比较器异常发生于写回前，不在此推导所有后续资源失败的事务性。

关联Rust测试：`java_collection_models::all_short_sort_sequences_match_independent_stable_ordering`、`java_1272_sortingcontracttest_emptysingletonandalreadysortedinputspreserveelementsandinput_1`、`java_1273_sortingcontracttest_invalidcallsraiseassertionswithoutskippinglateargumentchecks_1`。

### SRT-006

less?通过普通Scheme调用进入当前VM，保持调用方handler、wind及continuation，不另建解释器；if使用单值测试上下文，实际回调零/多值由VM值数检查。固定反例覆盖公开arity、错误列表/向量、非过程比较器、比较器一参lambda及零值返回；三入口都验证raise由外层guard捕获且call/cc逃逸返回42。空输入仍先执行procedure?，但不人为调用比较器来检查未实际应用时未规定的域。

关联Rust测试：`java_1273_sortingcontracttest_invalidcallsraiseassertionswithoutskippinglateargumentchecks_1`、`java_1275_sortingcontracttest_comparatorfailuresandescapesusethecallersdynamicenvironment_1`、`java_1276_sortingcontracttest_comparatorfailuresandescapesusethecallersdynamicenvironment_2`。

### EVA-001

对照官方第16章eval正文：evaluation::call复制环境的Imports交给compile_expression，返回Action::Apply在调用方VM继续执行，不创建旁路VM。导入外secret不可见，两个值7/8、原始sentinel异常及续延跨eval重入dynamic-wind均有具体迁移测试；返回值路径为Vec，保留多值协议。本条有限测试不等于穷举所有表达式和动态环境。

关联Rust测试：`java_0397_evaltest_evalusesonlyexplicitimportsandrespectsimporttransformations_1`、`java_0399_evaltest_evalusesonlyexplicitimportsandrespectsimporttransformations_3`、`java_0407_evaltest_evalpropagatesmultiplevaluesandexceptionsthroughthecallingvm_1`、`java_0408_evaltest_evalpropagatesmultiplevaluesandexceptionsthroughthecallingvm_2`、`java_0412_evaltest_continuationscapturedinsideevalreenterthecallingframesandwindchain_1`。

### EVA-002

eval先核对环境对象，再由export_eval转换datum；当前路径集合发现循环pair/vector，evaluation::datum将循环转换错误改为Syntax，端口等无datum表示的运行对象仍为assertion域。空environment可求值数字2。转换的1048576工作量、128结构深度是公开restriction政策，不能解释为标准规定的最大表达式；不把宿主Root跨VM限制当语言datum规则。

关联Rust测试：`java_0401_evaltest_evalusesonlyexplicitimportsandrespectsimporttransformations_5`、`java_0414_evaltest_cyclicdatumsandruntimeobjectsarerejectedwithoutjavarecursion_1`、`java_0415_evaltest_cyclicdatumsandruntimeobjectsarerejectedwithoutjavarecursion_2`、`java_0416_evaltest_cyclicdatumsandruntimeobjectsarerejectedwithoutjavarecursion_3`。

### EVA-003

compile_expression使用独立Expression模式直接调用expr，顶层define及拼接begin中的define被拒绝，lambda内部定义仍合法。evaluation仅将Compile/Syntax包装为含原始Value的&syntax，不吞资源或取消；原始表达式eq?身份测试为真。transformer_depth排除变换器自身编译，使其对导入赋值仍为语法责任，而eval程序对环境变量赋值另按assertion处理。

关联Rust测试：`java_eval_conditions::syntax_errors_keep_syntax_conditions`、`java_eval_conditions::transformer_compilation_has_an_independent_syntax_context`、`java_0392_evalconditiontest_syntaxerrorskeepsyntaxconditionsandoriginalforms_2`、`java_0404_evaltest_evalcompilesexpressionsandrejectsdefinitionsandassignmentstoimports_3`、`java_0406_evaltest_evalcompilesexpressionsandrejectsdefinitionsandassignmentstoimports_5`。

### EVA-004

environment把参数datum构造成import表单，经相同库解析和初始化图生成EvaluationEnvironment；Action::Initialize在返回环境前执行初始化。两个环境共享库cell使next得到1/2/3且init只输出一次，别名sum能调用，导出宏保留私有n且不受调用处n/+捕获。反例确认表达式内private不泄漏到复用环境，未知库为assertion；一次新evaluate重建状态是宿主会话政策。

关联Rust测试：`java_0398_evaltest_evalusesonlyexplicitimportsandrespectsimporttransformations_2`、`java_control::eval_initializes_once_and_shares_library_cells`、`java_0411_evaltest_exportedmacrosworkindynamicenvironmentswithprivatestate_1`、`java_0417_evaltest_repeatedcompilationdoesnotmutateenvironmentbindings_1`、`java_0418_evaltest_repeatedcompilationdoesnotmutateenvironmentbindings_2`。

### EVA-005

官方must要求凡确定含环境变量赋值即抛&assertion。编译器检查导入身份而非执行到set!才判断，因此未调用lambda和死分支同样拒绝；only/rename/prefix、syntax-rules、syntax-case及identifier-syntax setter保留此责任。词法遮蔽后的局部变量与导入向量内容仍可修改，库过程可改私有cell，失败后同environment求值42成功；引号数据不误当赋值。

关联Rust测试：`java_eval_conditions::immutable_environment_assignments_are_assertions_even_in_uncalled_code`、`java_eval_conditions::transformed_imports_preserve_assertion_responsibility`、`java_eval_conditions::macro_expansion_and_identifier_setters_preserve_condition_classification`、`java_eval_conditions::local_assignments_and_quoted_forms_remain_legal`、`java_eval_conditions::nested_eval_preserves_assertion_classification`、`java_0390_evalconditiontest_exportedvariablesandmacrosarecheckedintheevalcontext_1`、`java_0391_evalconditiontest_localassignmentsandmutationthroughimportedobjectsremainlegal_5`、`java_0396_evalconditiontest_nestedevalandreportenvironmentsuseassertionsandremainreusable_3`。

### EVAL-ENV-DOMAIN

eval恰收两个参数并要求第二项为EvaluationEnvironment；environment自身可零参数，但每个非空参数必须为导入规格datum。迁移循环核对0/1/3实参、布尔或端口环境、非法导入项均为assertion，并以空环境求值42、only导入lambda后返回恒等过程并调用7作为正例。新文件审查另发现未指定值错误接受，eval转换现在在所有datum位置拒绝它，普通宿主Root导出能力保留；18组独立专项及九位置恢复回归通过。空环境不被误认为错误，宿主Arity与Type经Scheme条件层统一为assertion。

关联Rust测试：`java_0303_descriptorcontracttest_evalchecksitsarityandenvironmentdomainwhileallowingemptyenvironments_1`、`java_0304_descriptorcontracttest_evalchecksitsarityandenvironmentdomainwhileallowingemptyenvironments_2`、`java_eval_conditions::eval_rejects_unspecified_in_every_datum_position_and_recovers`。

### EXP-001

body_region在扫描定义前创建使用观察域，关键字分派、实际自由引用和绑定比较调用remember_expansion_use，reserve_name及语法/记录等生成定义再检查当前定义域的已用身份。局部变换器变量通过runtime_depth和macro_depth排除，已装饰的卫生标识符键避免仅凭原拼写碰撞。独立反例覆盖定义自身、先前宏、拼接begin、record/enum及free-identifier比较，正例允许首次使用前遮蔽和不同卫生引入。

关联Rust测试：`java_expansion_bindings::definitions_cannot_rebind_their_own_undeferred_keywords`、`java_expansion_bindings::used_definition_macros_keep_their_binding`、`java_expansion_bindings::comparisons_during_definition_expansion_are_undeferred`、`java_expansion_bindings::record_and_enumeration_bindings_cannot_replace_used_keywords`、`java_0565_expansionbindingrestrictiontest_hygienicintroductionsdonotcollidebyspelling_1`。

### EXP-002

项目采纳标准should建议：检测到定义修改已经参与展开的绑定时立即生成ErrorKind::Syntax，普通编译在执行前返回该错误，动态eval桥接为可捕获的&syntax条件。body_region先保存expand_body结果再弹出观察器，错误路径也不会把已用名称留给下次求值；同一VM失败后42的独立回归通过。此错误检测是公开实现政策，不把某些其他实现不检测should建议错误当作标准反证。

关联Rust测试：`java_expansion_bindings::rejected_compilation_does_not_pollute_later_evaluations`、`java_expansion_bindings::definitions_cannot_rebind_their_own_undeferred_keywords`、`java_0988_macrotemplatevalidationtest_evalconvertsdefinitiontimeerrorstocatchablesyntaxconditions_1`。

### EXP-003

定义扫描先登记整个区域并保留待编译形式，结束后恢复完整区域映射再编译初始化和过程正文，因此先出现的初始化可用后定义关键字。syntax-rules及syntax模板只捕获定义引用，不把每个模板标识符提前算为普通表达式使用；模板真正进入代码展开时才记录依赖。正例包含后定义宏、后定义过程及模板引用、使用前遮蔽，不能用粗暴扫描所有同名符号替代延迟展开。

关联Rust测试：`java_0560_expansionbindingrestrictiontest_deferredvariableinitializersmayusenewbindings_1`、`java_0561_expansionbindingrestrictiontest_deferredvariableinitializersmayusenewbindings_2`、`java_0564_expansionbindingrestrictiontest_templateskeepreferencesdeferreduntiltheiruse_1`、`java_0562_expansionbindingrestrictiontest_shadowingbeforemacrouseislegal_1`。

### EXP-004

define-syntax的变换器在扫描阶段立即编译并于展开VM求值，phase_call把变换器实际观察的绑定使用带回当前编译器；其内部let及局部宏拥有自己的作用域，不应保护同拼写的外层名称。源码按最近运行与宏作用域判定是否局部，自由+使用后再定义+拒绝，而变换器内部局部+绑定到-后外部重定义+合法。绑定比较和模板延迟分别保留，错误后释放观察域避免跨求值污染。

关联Rust测试：`java_expansion_bindings::transformer_free_references_protect_the_definition_region`、`java_0563_expansionbindingrestrictiontest_transformerlocalshadowdoesnotprotecttheoutername_1`、`java_0567_expansionbindingrestrictiontest_freeidentifiercomparisonusesthenearestvariableorkeywordbinding_1`。

### FP-FILE

文件名先检查字符串及NUL，实际存在和删除经FileSystem能力调用；std默认OsFileSystem，NotFound与Protection映射为对应&i/o-filename子类型，条件保存原filename值。真实临时文件测试对照宿主文件状态并验证重复删除的原名条件；非法arity和域由固定正反例覆盖。该义务仅在注入文件能力的配置成立，no_std默认没有OS能力且明确报不支持，未从接口存在推定MCU闪存或RK文件系统已验收。

关联Rust测试：`java_boundary_models::actual_file_deletion_keeps_filename_condition_and_removes_the_file`、`java_0623_fileprogramcontracttest_fileandprogramprocedurescheckeverypubliccallshape_1`、`java_0622_fileporttest_existencedeletionandinvalidnamesproduceschemeconditions_2`。

### FP-CONTEXT

command-line从VM私有上下文建立非空字符串列表，每次重新分配字符串及spine；宿主设置时拒绝空上下文及超限长度，默认包含源名。正例保留中文、空字符串及--library，并修改首次返回列表/字符串后核对新快照不变；嵌套eval仍读同一上下文，额外参数反例检查arity。长度和UTF16累计上限为实现政策，未把操作系统参数解析、平台编码或可变快照选择当作标准必须行为。

关联Rust测试：`java_program_context_arguments`、`java_program_context_snapshots`、`java_program_context_dynamic_eval`、`java_program_context_invalid_sizes`、`java_1171_programcontexttest_defaultcommandlinecontainsthesourcename_1`、`java_0623_fileprogramcontracttest_fileandprogramprocedurescheckeverypubliccallshape_1`。

### FP-EXIT

按冻结实现政策审查exit：零参/#t为0、#f为1、范围内精确整数原值、其他对象0；Action::Exit清理当前帧并记录结果，终止当前求值而不退出嵌入宿主。六组同VM测试验证退出后display不可达且下一求值42成功，两个实参由反例拒绝。只把正常/异常责任与本地状态翻译分别记录，CLI进程退出及OS截断由进程合同负责，不将此本地政策推广为R6RS对所有平台的固定整数编码。

关联Rust测试：`java_boundary_models::exit_status_translation_is_local_to_each_evaluation`、`java_0623_fileprogramcontracttest_fileandprogramprocedurescheckeverypubliccallshape_1`。

### GEN-01

显式import用标准库导出表建立可见Binding，不把bootstrap内所有过程自动暴露；rnrs复合库排除r5rs/eval及可变pair/string专库。自定义库按export给出外部名、冻结槽与宏引用，依赖先初始化，未导入库不运行。导出边界正反例及执行顺序专项核对程序/库划分，扩展宿主入口不据此宣称属于标准库。

关联Rust测试：`java_0857_librarytest_standardlibrarieshaverealexportboundaries_1`、`java_0858_librarytest_standardlibrarieshaverealexportboundaries_2`、`java_0865_librarytest_standardlibrarieshaverealexportboundaries_10`、`java_control::dependencies_initialize_once_in_order_and_unimported_libraries_stay_idle`。

### GEN-02

编译完整正文后统一Declare再顺序初始化，闭包保存创建时env，invoke为参数创建以该env为parent的新环境；lookup沿实际parent链查找slot。调用点同名变量不会重定向闭包自由引用，后定义变量初始化后可被先前闭包访问，初始化前读取仍uninitialized。这里复审正文词法区域，不将库phase、动态eval环境或交互重定义的独立规则混入同一范围。

关联Rust测试：`java_0079_bodybindingregiontest_bodydefinitionshavethewholebodyregionandsequentialinitialization_1`、`java_0081_bodybindingregiontest_bodydefinitionshavethewholebodyregionandsequentialinitialization_3`、`java_0344_enginetest_closureusesdefinitionenvironmentratherthancallingenvironment_1`。

### GEN-03

raise从dynamic末端选当前handler，调用前移除它并保存原dynamic；Frame::Raised在continuable返回时恢复原环境并传递整束值，非继续返回则构造新&non-continuable交外层处理器。零一多返回均有独立预期，嵌套handler日志验证内层调用期间使用前一个处理器，保存的续延重入又恢复原处理器。额外message和irritants按JVM兼容合同保留，不当作标准强制文字。

关联Rust测试：`java_0175_conditioncontracttest_continuablehandlersusetheprevioushandlerthenreinstallthemselves_1`、`java_0176_conditioncontracttest_noncontinuablehandlerreturnraisesforeveryreturnvaluecount_1`、`java_0177_conditioncontracttest_reenteringahandlercontinuationreinstallsitsoriginalhandleronreturn_1`、`java_descriptors::noncontinuable_return_conditions_keep_message_and_original_values`。

### GEN-04

过程arity和实际触及的参数域通过VM错误转当前动态&assertion，回调按check-procedure验证。for-all/exists及搜索逐个访问前缀，结果确定即返回，不预先把每个参数遍历成完整列表；未访问点尾和循环后缀不阻止成功。迁移覆盖官方短路点尾示例及控制过程完整arity/回调域，不能把全部后缀都是proper-list作为提前检查条件。

关联Rust测试：`java_0913_listprefixtraversaltest_officialforallexampleandexistsdonotinspectunuseddottedsuffixes_1`、`java_0914_listprefixtraversaltest_officialforallexampleandexistsdonotinspectunuseddottedsuffixes_2`、`java_core_control::control_arity_and_actual_callback_domains_match_original_matrix`。

### GEN-05

编译完整程序和所有实际导入库后才交VM运行，所有rules模板定义期检查；validate_frozen扫描全部函数Set，所以即使非法赋值在未调用lambda或后续区域也在正文运行前拒绝。专项用输出副作用证明顶层/库body未执行，另覆盖定义库内部导出赋值；展开器自身可发生的合法展开期副作用不混同运行正文副作用。

关联Rust测试：`java_macro_validation::malformed_templates_prevent_all_top_level_and_library_execution`、`java_0883_librarytest_exportedvariablesareimmutableeveninsidethedefininglibrary_1`、`java_0884_librarytest_exportedvariablesareimmutableeveninsidethedefininglibrary_2`。

### GEN-06

VM step把Unsupported/Restriction映射&implementation-restriction并调用当前handler，精确幂、指数转换和尾数宽度等合法但超实现能力请求可由guard捕获。显式宿主allocation/work/instruction配额与取消仍作为宿主Resource/Cancelled退出，不能让脚本handler吞掉。测试检查两种分类、当前handler和同会话恢复，保留固有限制与配置预算的区别。

关联Rust测试：`java_intrinsic_limits::exact_magnitude_exponent_conversion_limits_are_catchable`、`java_intrinsic_limits::explicit_allocation_work_and_instruction_limits_remain_host_failures`、`java_intrinsic_limits::uncaught_restriction_does_not_poison_interaction`。

### GEN-07

Value::truth仅将Boolean(false)判假，Nil、数值零、空字符串和其他对象均真；if编译为条件跳转并只执行选中分支。两个显式unbound未选分支测试证明惰性，基础对象矩阵补齐多种真值类别。条件本身仍必须产生一个值，零或多值不会被强制转换成真值或列表，最终尾分支则保留它自己的值数。

关联Rust测试：`java_0341_enginetest_onlyfalseisfalseandbranchesarelazy_1`、`java_0342_enginetest_onlyfalseisfalseandbranchesarelazy_2`、`java_0014_baseobjectcontracttest_predicatesaretotalandonlyfalseisfalse_1`。

### GEN-08

VM操作数栈按Bundle保存结果，deliver不把多值折成普通list；Receiver把原整束作为consumer实参，Return与尾上下文继续传递原束。非末序列emit Pop调用pop_bundle丢弃任意值数，条件和单值实参才通过single验证。33种尾上下文各检查零一多值，14种非末序列分别丢弃零和三值；因此没有用只验证最终单值的样例代替值数合同。

关联Rust测试：`java_core_control::all_tail_contexts_preserve_zero_one_and_many_values`、`java_core_control::nonfinal_sequence_contexts_discard_every_value_count`。

### GEN-09

合法修改、输出和关闭操作可返回内部Unspecified，但规范未指定的结果不作为用户可依赖值。迁移原测试通过call-with-values接收rest参数并丢弃整束，只核对set!、pair/vector/string/bytevector/record/hashtable修改、删除清空、输出刷新关闭的实际效果。标准成功义务与实现调试器打印#<unspecified>的政策分开，测试没有把当前单个占位对象当作标准必需返回数或真值。

关联Rust测试：`java_0648_generalsemanticstest_unspecifiedresultssucceedwithoutdependingontheirvalueorcount_1`。

### GEN-10

容器存储Value句柄，pair/vector/record/hashtable保存同一list对象后eqv?仍相同；修改通过heap.replace写回原slot，别名读取同一存储位置。literal导入保留不可变标志，修改入口先mutable检查再替换，向量、字节向量及symbol->string反例得到assertion且原对象不变。浅存储身份不等于所有聚合操作无复制，工作区与真实OOM继续独立审查。

关联Rust测试：`java_0715_implementationrestrictiontest_storedobjectskeeptheirlocationsandimmutableobjectsrejectmutation_1`、`java_0716_implementationrestrictiontest_storedobjectskeeptheirlocationsandimmutableobjectsrejectmutation_2`、`java_0043_baseobjectcontracttest_pairandvectormutationsrejectimmutableobjectsandpreservealiases_1`。

### GEN-11

Compiler将尾位置沿选中分支、正文末式和宏结果传递到Call/BindValues；VM在尾调用invoke之前pop当前代码帧，apply经同一分发循环继续调用，不保留旧caller历史。33上下文分别执行3000步并检查帧数上界，直接和互尾递归100000步仍单代码帧，调用追踪测试排除丢弃caller被恢复为历史。活动wind/handler帧按动态范围保留，不用单帧口号否认真实动态上下文。

关联Rust测试：`java_core_control::every_tail_context_keeps_bounded_frames_for_3000_calls`、`java_control::direct_and_mutual_tail_calls_keep_one_frame`、`java_0128_calltracetest_tailrecursiondoesnotinventdiscardedcallhistory_1`。

### GEN-12

transfer按wind身份计算源/目标共同前缀，先逐层执行源after，再按目标顺序执行before，只有before正常返回后才把新wind加入dynamic。钩子经pending与Frame::Transfer派发，钩子中的续延可直接替换转移，不在Rust原生栈中递归执行。兄弟wind完整日志只有一次outer-in/out，before逃逸不激活目标wind，handler续延重入后恢复原动态处理器，三者分别验证共同范围、未完成进入和处理器恢复。

关联Rust测试：`java_0197_coresyntaxcontrolcontracttest_siblingcontinuationtransfersleavethecommonwindextentinplace_1`、`java_0198_coresyntaxcontrolcontracttest_beforecanabandonareentrywithoutactivatingthatwind_1`、`java_0177_conditioncontracttest_reenteringahandlercontinuationreinstallsitsoriginalhandleronreturn_1`。

### HASH-01

按官方库13章参数约定逐个核对：hashtable?接受任意对象并给布尔值，其他table形参经table_ref或table验证堆类型。直接操作和Scheme包装均检查arity；非table的ref/set/delete/update/copy/clear/keys/entries/三种元数据查询均有assertion反例，谓词在#f、空表、向量和真实table上的结果另行验证，不能让谓词也强制要求table。

关联Rust测试：`java_0652_hashtablecontracttest_tableparametersconstructorsandhashfunctiondomainsarechecked_1`、`java_0653_hashtablecontracttest_tableparametersconstructorsandhashfunctiondomainsarechecked_2`、`java_collection_models::hashtable_public_arities_are_checked`。

### HASH-02

三类构造器通过case-lambda覆盖无容量和可选容量，%make-table每次分配独立可变空表并保存等价过程。eq?身份和eqv?数值含有符号零的测试区分不同key语义；容量经bounded_length检查精确非负整数及实现上限。容量目前只作为验证过的提示，Rust与JVM均不按k预留存储，不能据此宣称容量性能或小内存验收完成；可观察集合与元数据合同逐项成立。

关联Rust测试：`java_0649_hashtablecontracttest_everycapacityandmutabilitycallshapehasthespecifiedmetadata_1`、`java_0659_hashtabletest_identitytablespreservekeysanddistinguishfreshobjects_1`、`java_0661_hashtabletest_eqvtableshandlenumbersandinexactsignedzero_1`、`java_0652_hashtablecontracttest_tableparametersconstructorsandhashfunctiondomainsarechecked_1`。

### HASH-03

复审发现公开构造器误用内部#f hash入口并以两组双VM反例固定；修复后make-hashtable通过私有%make-custom-table验证hash为过程，不预调用用户代码，%make-table仍为eq/eqv内部构造保留#f。新增18种坏域组合、同VM恢复及未捕获type错误码直接检查公开边界。%table-find实际调用验证单参hash及双参equiv，hash必须为任意精度非负精确整数；equiv单值按Scheme真值判断。原有负hash、非整数及错误callback arity反例继续保留。

关联Rust测试：`java_0652_hashtablecontracttest_tableparametersconstructorsandhashfunctiondomainsarechecked_1`、`java_0654_hashtablecontracttest_unboundedhashvaluestruthresultsandfalsedefaultsdonotloseentries_1`、`java_0668_hashtabletest_invalidhashresultsandcallbackaritybecomeschemeconditions_1`、`java_0669_hashtabletest_invalidhashresultsandcallbackaritybecomeschemeconditions_2`、`java_collection_models::public_hashtable_hash_requires_a_procedure_without_rejecting_internal_eq_tables`。

### HASH-04

官方13.1将hash与equiv的纯性、等价key同hash及key内容不变交给调用方，并允许缓存或多次调用。%table-find只在hash相等时比较equiv，和独立关联模型的180步全碰撞操作一致；revision检查拒绝回调中修改同表。该检测属于额外实现政策，不能将违规程序的确定异常推广为规范强制责任，也不通过精确callback次数或迭代顺序限定所有合法实现。

关联Rust测试：`java_collection_models::hashtable_collisions_and_updates_match_an_association_model`、`java_0671_hashtabletest_modifyingthetableinanycallbackisdetected_1`。

### HASH-05

查询以index=-1判不存在，不能以entry值真假判存在，所以保存#f后contains?仍为真、ref仍返回#f。default直接作为对象返回且保持过程身份，不作为thunk调用。size来自实际entry数量并转换精确整数；独立模型核对17个key的所有值、成员及总数，任意精度hash碰撞与非table反例另覆盖，未依赖存储排列。

关联Rust测试：`java_collection_models::hashtable_collisions_and_updates_match_an_association_model`、`java_0654_hashtablecontracttest_unboundedhashvaluestruthresultsandfalsedefaultsdonotloseentries_1`、`java_0652_hashtablecontracttest_tableparametersconstructorsandhashfunctiondomainsarechecked_1`。

### HASH-06

%table-set依据查找index插入或仅更新原entry的value，保留旧key对象；%table-delete只移除存在的entry，缺失删除不改变集合。hash相同但equiv为假的key各自保留，180步独立模型覆盖碰撞、替换、删除和默认update。所有写操作先验证可变性及revision，在复制状态上完成后replace；本条裁定集合效果，不声称全域OOM原子性或与JVM所有非法callback日志相同。

关联Rust测试：`java_collection_models::hashtable_collisions_and_updates_match_an_association_model`、`java_0662_hashtabletest_customcallbackshandlecollisionsreplacementanddeletion_1`、`java_0651_hashtablecontracttest_allmutationshapesrejectimmutabletableswithoutchangingtheoriginal_1`。

### HASH-07

hashtable-update!先验证proc，再查找并将旧值或原default传给proc，let单值绑定完成后才提交%table-set。计数例验证proc运行一次、default为值；raise-continuable经调用方动态处理器恢复，逃逸或异常时不提交新关联。不可变表反例包含缺失和已有key。回调再次修改表属于调用方违规，revision拒绝是项目政策，不把此顺序当作规范唯一的hash调用次数。

关联Rust测试：`java_0663_hashtabletest_updaterunsonceandmissingdefaultisavalue_1`、`java_0658_hashtablecontracttest_hashequivalenceandupdatecallbacksresumethroughcontinuableexceptions_1`、`java_0670_hashtabletest_exceptionsandescapingcallbacksdonotpartiallycommittheoperation_1`、`java_0651_hashtablecontracttest_allmutationshapesrejectimmutabletableswithoutchangingtheoriginal_1`。

### HASH-08

table复制entries容器但clone其中Value句柄，hash/equivalence过程也保持身份。copy缺省或#f不可变，任意其他Scheme对象均为真而产生可变副本；revision重置为独立表状态。元数据矩阵和共享vector值例验证修改原表不改副本集合、修改共享对象双方可见；八种不可变写操作拒绝且源表未变，不能将浅复制说成递归对象复制。

关联Rust测试：`java_0649_hashtablecontracttest_everycapacityandmutabilitycallshapehasthespecifiedmetadata_1`、`java_0655_hashtablecontracttest_entrieskeysandshallowcopieskeepcorrespondencewithoutstoragealiasing_1`、`java_0664_hashtabletest_copyisshallowindependentandimmutablebydefault_1`、`java_0651_hashtablecontracttest_allmutationshapesrejectimmutabletableswithoutchangingtheoriginal_1`。

### HASH-09

clear支持一或两个实参，先验证table及可选容量域，再write更新revision并清空entries，最后一次replace提交。两种形式均在元数据矩阵中使size归零，不可变表及负容量分别拒绝。set/delete/clear实现返回Unspecified，但规范只要求未指定值，测试比较后续集合效果而不固定其打印或值数；容量提示不承诺实际重分配到k。

关联Rust测试：`java_0649_hashtablecontracttest_everycapacityandmutabilitycallshapehasthespecifiedmetadata_1`、`java_collection_models::hashtable_collisions_and_updates_match_an_association_model`、`java_0651_hashtablecontracttest_allmutationshapesrejectimmutabletableswithoutchangingtheoriginal_1`、`java_0652_hashtablecontracttest_tableparametersconstructorsandhashfunctiondomainsarechecked_1`。

### HASH-10

keys从entries生成新vector；%table-entries在同一entry顺序分别生成keys和values，Scheme包装通过values返回恰两个值。测试用每个key查表核对对应value，不将未指定排列固定为插入序；修改返回vector再clear原表仍不影响独立副本，元素对象保持浅共享。错误arity为反例，本条不以snapshot测试证明所有分配失败路径已恢复。

关联Rust测试：`java_0655_hashtablecontracttest_entrieskeysandshallowcopieskeepcorrespondencewithoutstoragealiasing_1`、`java_0665_hashtabletest_entriesandkeysaresnapshotswithcorrespondingpositions_1`、`java_collection_models::hashtable_public_arities_are_checked`。

### HASH-11

三个元数据查询通过table_ref直接返回保存的equivalence、hash或mutable。eq表及eqv表保存规范eq?/eqv?过程并以#f标记内部hash，自定义表及其copy返回原hash/equiv过程身份。六项eq?观察和六种构造器可变性矩阵对应官方13.3，非table和arity反例另验证；查询不执行用户callback，也不把内部线性存储策略暴露为标准要求。

关联Rust测试：`java_0650_hashtablecontracttest_everycapacityandmutabilitycallshapehasthespecifiedmetadata_2`、`java_0649_hashtablecontracttest_everycapacityandmutabilitycallshapehasthespecifiedmetadata_1`、`java_0652_hashtablecontracttest_tableparametersconstructorsandhashfunctiondomainsarechecked_1`。

### HASH-12

string和symbol内容按UTF16单元累积hash，与JVM既有数值政策对齐；string-ci先用固定Unicode full fold再走相同函数，因此与string-ci=?共享折叠。equal-hash按有界结构展开及数值精确性类别计算。空串、sharp-s/sigma和补充平面字符对照相等对象，错误类型反例拒绝；规范只要求等价对象一致，不要求散列无碰撞或某个固定数值。

关联Rust测试：`java_0656_hashtablecontracttest_standardhashesagreewiththeirequivalencepredicatesandterminateoncycles_1`、`java_0657_hashtablecontracttest_standardhashesagreewiththeirequivalencepredicatesandterminateoncycles_2`、`java_0666_hashtabletest_structuralhashignoressharingandterminatesforbisimilarcycles_1`、`java_0652_hashtablecontracttest_tableparametersconstructorsandhashfunctiondomainsarechecked_1`。

### HASH-13

structural以对象身份加剩余深度缓存，深度从32降到0时使用固定哨兵，不使用访问过便返回不同cycle标记的做法，所以共享图与展开副本、长度不同的双模拟环有相同hash。两个循环结构正例验证equal?和hash一致且正常终止。262144工作上限仍可能产生restriction，这是公开实现限制；不把有限环测试宣称任意大小结构都能在有限内存成功返回。

关联Rust测试：`java_0657_hashtablecontracttest_standardhashesagreewiththeirequivalencepredicatesandterminateoncycles_2`、`java_0666_hashtabletest_structuralhashignoressharingandterminatesforbisimilarcycles_1`、`java_0667_hashtabletest_structuralhashignoressharingandterminatesforbisimilarcycles_2`。

### HASH-14

%table-find在读取快照时保存version，hash及equiv每次正常返回后检查；提交set/delete时再次检查，防止回调捕获的旧continuation在真实写入之后使用过期index。既有场景覆盖三类callback写同表、续延重入及逃逸不部分提交。该规则明确属于本项目的防御政策；Rust采用u64 revision并检查溢出，JVM任意精度revision，无限次数更新不属于已证明等价范围。

关联Rust测试：`java_0671_hashtabletest_modifyingthetableinanycallbackisdetected_1`、`java_0672_hashtabletest_continuationreentrycannotusestaleentryafterawrite_1`、`java_0673_hashtabletest_continuationreentrycannotusestaleentryafterawrite_2`、`java_0670_hashtabletest_exceptionsandescapingcallbacksdonotpartiallycommittheoperation_1`。

### ITP-001

identifier-syntax第二形式先检查getter二元素及标识符名称，setter恰两个子项且set!模式恰三元素、目标为标识符；值位置通过通用pattern编译而非强制标识符。直接Transformer和经表达式产生的过程路径均测试vector、点尾及嵌套重复值模式，模板沿用syntax-rules维度与卫生规则。非法getter/target结构编译前拒绝，不因合法结构模式复杂而缩小规范范围。

关联Rust测试：`java_alignment_contracts::identifier_setters_accept_vector_dotted_and_nested_patterns_in_both_paths`、`java_0700_identifiersyntaxtest_malformedclausespatternsandnonvariablesyntaxassignmentfailatcompiletime_1`、`java_0701_identifiersyntaxtest_malformedclausespatternsandnonvariablesyntaxassignmentfailatcompiletime_2`。

### ITP-002

getter名称以Pattern::Variable进入getter独立dimensions，在标识符引用时对实际使用处keyword匹配并保存原Datum上下文，再由模板替换。它不只是占位名，模板引用或quote该变量可观察到使用处名称。迁移分别覆盖直接和计算transformer、导出rename以及eval中别名，打包CLI复验仓库外行为；未把宏定义时的拼写固定复制为每次使用处标识符。

关联Rust测试：`java_0676_identifiersyntaxprotocoltest_getternameisboundtotheactualkeywordinbothtransformerpaths_1`、`java_0677_identifiersyntaxprotocoltest_getternameisboundtotheactualkeywordinbothtransformerpaths_2`、`java_0684_identifiersyntaxprotocoltest_exportedandrenamedmacrosexposetheusesitenamethrougheval_1`、`cli::packaged::java_packaged_48`。

### ITP-003

当变量宏处于过程位置，expand先用原xs[0]匹配getter，再把生成operator放回原实参序列，保留原tail及source；实参既不提前求值也不丢失使用处绑定。迁移核对两种transformer路径的getter名称与多个实参，setter尾位置另执行10000步并检查max_frames小于20。展开后仍由普通调用编译决定求值和值数，不能把仅替换operator变成提前执行整次应用。

关联Rust测试：`java_0678_identifiersyntaxprotocoltest_operatorgetterbindsitsnameandkeepseveryargument_1`、`java_0679_identifiersyntaxprotocoltest_operatorgetterbindsitsnameandkeepseveryargument_2`、`java_alignment_contracts::identifier_setters_keep_multiple_values_and_constant_tail_depth`。

### ITP-004

setter模式匹配完整set!列表：首项Any，目标与值两个模式共同生成捕获；使用处表达式原样保留上下文。独立用例覆盖重复列表、vector、点尾、多层重复及目标名称在模板中出现，副作用值表达式只执行一次；多值setter返回整束，尾递归保持常量帧深。getter与setter分别持有维度表，setter内部则共享变量域，不用普通赋值对值位置施加单一标识符限制。

关联Rust测试：`java_0680_identifiersyntaxprotocoltest_settertargetandrepeatedlistpatternsharetheinputcontext_1`、`java_alignment_contracts::identifier_setters_accept_vector_dotted_and_nested_patterns_in_both_paths`、`java_0683_identifiersyntaxprotocoltest_setterskeepusesiteexpressionsandevaluatethemonce_1`、`java_alignment_contracts::identifier_setters_keep_multiple_values_and_constant_tail_depth`。

### ITP-005

直接setter先编译target再使用同一dimensions编译value，通用pattern在重复插入变量时抛syntax；过程式路径使用对应共享模式域。因此目标名称与结构值中的同名变量即使不同重复深度也不能各自声明。两条迁移反例分别通过直接和计算transformer确认未使用宏也静态拒绝，其他坏赋值与非变量宏赋值同样拒绝；不把合法重复literal列表规则误用于模式变量唯一性。

关联Rust测试：`java_0681_identifiersyntaxprotocoltest_targetandvaluecannotintroducethesamepatternvariabletwice_1`、`java_0682_identifiersyntaxprotocoltest_targetandvaluecannotintroducethesamepatternvariabletwice_2`、`java_0702_identifiersyntaxtest_malformedclausespatternsandnonvariablesyntaxassignmentfailatcompiletime_3`。

### LIMIT-01

合法但超过本实现容量的长度、哈希表容量和精度请求统一产生restriction，最大支持边界仍能构造并返回正确值。迁移场景同时比较边界成功与超限失败，记录的是本地实现政策而非R6RS规定的固定数值。

关联Rust测试：`java_0704_implementationrestrictiontest_legalunsupportedconstructorlengthsraiseimplementationrestriction_1`、`java_0705_implementationrestrictiontest_largestsupportedconstructorlengthsstillallocatecorrectly_1`、`java_0706_implementationrestrictiontest_largestsupportedconstructorlengthsstillallocatecorrectly_2`、`java_0707_implementationrestrictiontest_largestsupportedconstructorlengthsstillallocatecorrectly_3`、`java_0708_implementationrestrictiontest_legalunsupportedhashtablecapacitieshavethesamecondition_1`、`java_0709_implementationrestrictiontest_legalunsupportedformattingprecisionisnotanassertion_1`、`java_0710_implementationrestrictiontest_legalunsupportedformattingprecisionisnotanassertion_2`。

### LIMIT-02

负数、非精确数、错误类型及对象越界索引仍返回assertion；整数很大但索引超出实际对象不会被误报为容量restriction。边界模型覆盖长度、容量、precision和不可变存储的参数域，失败后对象与交互仍可复用。

关联Rust测试：`java_0711_implementationrestrictiontest_invalidlengthcapacityandprecisiondomainsremainassertions_1`、`java_boundary_models::huge_indices_and_immutable_symbol_storage_keep_assertion_domains`。

### LIMIT-03

长度和容量要求非负精确整数，格式化precision要求正精确整数；非法参数在过程责任域内抛assertion，合法但超出实现能力才抛restriction。迁移测试覆盖零值、负值、分数、非精确数及高精度格式化分类。

关联Rust测试：`java_0711_implementationrestrictiontest_invalidlengthcapacityandprecisiondomainsremainassertions_1`、`java_0709_implementationrestrictiontest_legalunsupportedformattingprecisionisnotanassertion_1`。

### LIMIT-04

拒绝容量不会清空已有哈希表，交互随后仍能读取和更新；从位置读取pair、vector和record保留eqv身份，不可变对象写入仍抛assertion。两项测试同时检查失败前后状态，未把表遍历或GC性质外推到本条。

关联Rust测试：`java_0714_implementationrestrictiontest_rejectedcapacitydoesnotclearthetableandtheinteractionremainsusable_1`、`java_0715_implementationrestrictiontest_storedobjectskeeptheirlocationsandimmutableobjectsrejectmutation_1`。

### IL-01

固有数值、文本和Reader容量在正确程序触及实现边界时返回restriction，并通过当前动态handler传播；三个公开迁移测试分别覆盖精确数值、Unicode扩展和普通/回调Reader。失败后继续求值的结果与错误类别均已执行核对，不能把宿主allocation或取消混入本条。

关联Rust测试：`java_intrinsic_limits::exact_magnitude_exponent_conversion_limits_are_catchable`、`java_intrinsic_limits::string_and_unicode_expansion_limits_are_catchable`、`java_intrinsic_limits::ordinary_and_callback_readers_raise_restrictions_for_legal_deep_data`。

### IL-02

动态eval、编译器和Transformer的固有限制保持Scheme条件；显式allocation/work/instruction配额仍标记为宿主Resource，不会被guard伪装成implementation restriction。已有双VM迁移场景覆盖调用方handler、Transformer自处理和宿主失败分类，保留两类政策边界。

关联Rust测试：`java_intrinsic_limits::eval_datum_and_compiler_limits_use_calling_handler`、`java_0718_intrinsiclimittest_atransformermayhandleitsownimplementationrestriction_1`、`java_intrinsic_limits::explicit_allocation_work_and_instruction_limits_remain_host_failures`。

### IL-03

限制离开dynamic-wind时先执行after并恢复外层动态环境；未捕获restriction不会污染交互会话，下一次求值可正常完成。Cancellation保持宿主失败，即使安装了语言handler也不会被吞掉。三项迁移测试覆盖wind恢复、会话复用和取消分类。

关联Rust测试：`java_0720_intrinsiclimittest_restrictionunwindsdynamicwindbeforereturningtotheguard_1`、`java_intrinsic_limits::uncaught_restriction_does_not_poison_interaction`、`java_intrinsic_limits::cancellation_remains_host_failure_with_a_language_handler`。

### LEX-001

核对scalar仅对完整布尔token作ASCII大小写比较，identifier保留原标量，不统一折叠源码。数值前缀与非有限值在Number解析中单独处理；character名字和字符串/标识符小写x前缀保持敏感。三入口迁移以独立Foo/FOO不相等、大小写布尔及字符整数预期覆盖正反分支。

关联Rust测试：`java_reader_grammar::identifiers_preserve_case_and_unicode_categories`、`java_reader_grammar::official_booleans_and_escaped_identifiers`、`java_reader_grammar::characters_have_case_sensitive_names_and_scalar_boundaries`、`java_reader_grammar::official_string_rejections_keep_lexical_and_port_conditions`、`java_reader_grammar::nonfinite_numbers_in_every_radix_and_exactness`。

### LEX-002

已核对token_with_escapes、character及点尾识别，缩写前缀不属于分隔符，字符首标量本身是分隔符时仍检查后续边界。迁移测试对五类token与四类缩写的全笛卡尔积逐项拒绝，覆盖源码、普通端口、逐标量回调端口；独立探针另验证相邻井号的数字前缀状态。

关联Rust测试：`java_reader_grammar::abbreviation_prefixes_never_terminate_atomic_tokens_or_dots`。

### LEX-003

源码delimiter与回调%reader-delimiter?采用空白及括号、方括号、引号、分号、井号；独立于缩写前缀。迁移测试连续读取两个datum并确认第三次EOF，源码检查两元素结果，验证不吞下一datum。原子后井号分隔反例已修复。

关联Rust测试：`java_reader_grammar::actual_delimiters_and_compound_boundaries_separate_datums`。

### LEX-004

datum分发精确列出括号、#(、小写#vu8(、缩写、字符串和字符，剩余必须通过number或identifier。ASCII initial/subsequent不包含花括号及竖线，#标签不能落入标识符；三入口拒绝{}、|x|、#1=及#u8，同时显式hex转义花括号仍形成合法符号。未将非法扩展当作普通符号接受。

关联Rust测试：`java_reader_grammar::official_booleans_and_escaped_identifiers`、`java_reader_grammar::compound_grammar_and_eight_abbreviations`、`java_reader_grammar::identifiers_preserve_case_and_unicode_categories`。

### LEX-005

skip和回调char-whitespace?使用同一冻结Unicode表；词法分隔与字符串值分支独立。迁移测试覆盖六控制及多种Zs/Zl/Zp，并在三入口确认a/b各自成为datum。独立ICU15.1命名类别oracle对全部1112064标量的括号上下文逐个验证，实际仅25标量为空白，零额外错误及分类差异。

关联Rust测试：`java_reader_grammar::unicode_whitespace_and_all_line_comment_separators`。

### LEX-006

Reader字符串归一化与Source/StreamPosition位置状态都区分CRLF、CRNEL及孤立CR，双字符行尾只计一次；U+2029不归一化。迁移测试使用六种物理行尾的独立值预期，来源专项覆盖重复表达式及六类行尾；不由字符串值测试单独推断位置正确。

关联Rust测试：`java_reader_grammar::strings_normalize_physical_endings_and_preserve_escapes`。

### LEX-007

string对原始CR、CRLF、CRNEL、NEL、LS归一化为一个LF，显式命名及hex转义直接写入值。回调read-string收集完整原文后交给同一原子Reader，保留处理顺序。六种行尾及显式CR等独立标量预期通过，U+2029单独验证不归一化。

关联Rust测试：`java_reader_grammar::strings_normalize_physical_endings_and_preserve_escapes`、`java_reader_grammar::official_string_table_uses_independent_scalar_values`。

### LEX-008

注释仅由skip在datum边界处理，token遇分号或井号先结束而不拼接两边文本。datum注释调用完整datum解析并丢弃值，位置节点也截回保留长度；块注释独立计层。三入口迁移验证列表内删除和紧接42、嵌套注释及不完整被注释datum的拒绝，读取不将注释返回为值。

关联Rust测试：`java_reader_grammar::unicode_whitespace_and_all_line_comment_separators`、`java_reader_grammar::official_comments_require_datums_and_abbreviations_require_operands`、`java_reader_grammar::actual_delimiters_and_compound_boundaries_separate_datums`。

### LEX-009

两条skip路径的行注释均在LF、CR、NEL、LS或PS之前停止，外层skip再消费空白，EOF正常结束最后注释。迁移测试逐一验证七种结束文本并读取42，保留CRLF及CRNEL组合；段落分隔的注释终止与物理行号规则分开实现。

关联Rust测试：`java_reader_grammar::unicode_whitespace_and_all_line_comment_separators`。

### LEX-010

#;先消费固定前缀，再调用可自行跳过interlexeme space的datum读取一次，完成后外层skip继续；内层#;消费的datum不能充当外层所需datum。迁移保留#;#;a b 42返回42与#;#;a b返回EOF两个独立预期，并拒绝#;、#;#;a、非法点尾和括号内缺datum，覆盖普通及回调端口。

关联Rust测试：`java_reader_grammar::unicode_whitespace_and_all_line_comment_separators`、`java_reader_grammar::official_comments_require_datums_and_abbreviations_require_operands`。

### LEX-011

skip及block-comment只匹配#|与|#，块内双引号和分号没有字符串或行注释意义。结束前EOF拒绝；128层资源限额独立于外层datum深度。新增边界探针保留四处真实差异并验证修复，资源上限不作为标准语法要求。

关联Rust测试：`java_reader_grammar::official_comments_require_datums_and_abbreviations_require_operands`。

### LEX-012

两条注释分发均只消费固定六字符#!r6rs，不附加token分隔约束。迁移测试保留紧接数字、符号、缩写及连续旗标的全部输入，并覆盖普通及回调端口；非匹配前缀转交常规token校验。

关联Rust测试：`java_reader_grammar::r6rs_comments_need_no_following_delimiter`。

### LEX-013

核对initial的ASCII特殊集及固定类别Lu/Ll/Lt/Lm/Lo/Mn/Nl/No/Pd/Pc/Po/Sc/Sm/Sk/So/Co，subsequent额外加入Nd/Mc/Me及+- .@。独立ICU15.1按命名类别计算全部标量预期，在cabc与acz两上下文共2224128次公开Reader解析零差异；迁移另外检查三入口类别样本、转义及箭头组合，未由源码穷举推断所有端口输入均穷举。

关联Rust测试：`java_reader_grammar::identifiers_preserve_case_and_unicode_categories`。

### LEX-014

identifier先允许完整+/-/...，其他token只有以->开头才豁免首字符initial，其后仍逐字符验证subsequent或hex转义。Number候选规则先排除普通符号，避免a1+-.@被误判成极坐标。三入口独立符号名字预期覆盖->、->-、->0、箭头转义空格，拒绝.、..、+name、-name和@name。

关联Rust测试：`java_reader_grammar::identifiers_preserve_case_and_unicode_categories`。

### LEX-015

identifier对已转义标量不再应用initial/subsequent分类，scalar排除代理区及10FFFF以上。扫描与解码分离，Unicode数字仅兼容扫描时点，最终hex限定ASCII。UTF16额度不按UTF8字节累计，回调先验证hex再检查长度；初始转义在源码JVM没有独立长度检查，保留其与回调的既有政策差别，未用统一上限改变标准标量规则。新增消费位置、EOF及超长转义反例均复验。

关联Rust测试：`java_reader_grammar::official_booleans_and_escaped_identifiers`。

### LEX-016

字符和字符串解码只接受ASCII hex且最终经过char::from_u32，标识符扫描可兼容Character.digit但最终u32解析同样拒绝Unicode数字；代理区和超过10FFFF不能构造char。独立预期涵盖0、1、10FFFF、多前导零、D800/DFFF与110000。Rust源API以str排除孤立UTF16代理，宿主构造差异已有类型合同；不把token资源上限说成标准scalar限制。

关联Rust测试：`java_reader_grammar::identifiers_preserve_case_and_unicode_categories`、`java_reader_grammar::official_character_table_uses_independent_scalar_values`、`java_reader_grammar::official_character_rejections_and_following_datums`、`java_reader_grammar::official_string_table_uses_independent_scalar_values`、`java_reader_grammar::official_string_rejections_keep_lexical_and_port_conditions`。

### LEX-017

scalar在完成有界token后只对#t和#f做ASCII大小写比较，其他井号token不能落入标识符；四个独立布尔值预期及#true/#false等拒绝输入覆盖三入口。token边界仍由LEX-002单独核验，未用前缀匹配接受长写法。

关联Rust测试：`java_reader_grammar::official_booleans_and_escaped_identifiers`、`java_reader_grammar::compound_grammar_and_eight_abbreviations`。

### LEX-018

character按单标量、大小写敏感名字及小写x十六进制分支处理，linefeed/newline同为LF。十六进制只接受ASCII数字且拒绝前导正号；迁移的完整官方表使用独立u32预期，新增长token边界复验不把65536码元固有限制当标准文法。

关联Rust测试：`java_reader_grammar::official_character_table_uses_independent_scalar_values`、`java_reader_grammar::characters_have_case_sensitive_names_and_scalar_boundaries`。

### LEX-019

character首标量本身为分隔符时仍要求其后是分隔符或EOF，否则拒绝。两类端口连续读取字符、后续datum及EOF，使用独立整数和列表期望；非法字符后缀核对lexical/read及实际端口身份。源码同样拒绝前缀截断，避免先返回一个合法字符再掩盖剩余非法字符。

关联Rust测试：`java_reader_grammar::official_character_rejections_and_following_datums`、`java_reader_grammar::abbreviation_prefixes_never_terminate_atomic_tokens_or_dots`。

### LEX-020

string转义分支精确列出a/b/t/n/v/f/r/双引号/反斜线，小写x另行扫描到分号再解码ASCII hex和Unicode scalar。独立字符串标量预期覆盖完整命名表和hex，大写X、q及非法scalar均拒绝；EOF未完成分类另由固定输入状态反例核验。

关联Rust测试：`java_reader_grammar::official_string_table_uses_independent_scalar_values`、`java_reader_grammar::strings_normalize_physical_endings_and_preserve_escapes`。

### LEX-021

字符串续行只删除TAB/Zs、一个物理行尾和TAB/Zs；CRLF与CRNEL各作为一个行尾。额外LF保留为字符串值，VT/FF/段落分隔不能冒充行内空白或续行行尾。独立整数标量预期覆盖六类行尾及禁止字符，三入口复验全部通过。

关联Rust测试：`java_reader_grammar::strings_normalize_physical_endings_and_preserve_escapes`。

### LEX-022

逐分支核对四基数integer的ASCII位值验证，仅十进制进入小数/指数/宽度文法；带宽度必须先通过完整decimal_syntax，不能剥后缀后接受分数或nonfinite。修复了底层BigInt允许下划线及宽度分类顺序的差异。三入口迁移覆盖#b2/#o8/#xg/#x1.0/#b1e2，naninf按独立产生式在四基数允许。

关联Rust测试：`java_reader_grammar::numeric_productions_exactness_radix_exponent_and_complex`、`java_reader_grammar::nonfinite_numbers_in_every_radix_and_exactness`。

### LEX-023

parse_radix以两个独立状态保存exact与seen_radix，每种最多一次，前缀顺序可互换且ASCII大小写不敏感。复数分量继承外部前缀与基数，但不能在极坐标角度重新开启前缀文法；新增1@#x1等12组先确认差异后修复。迁移保留#e#b、#O#I、#x#e正例和重复exact/radix反例，token扫描的井号交替边界单独核验。

关联Rust测试：`java_reader_grammar::numeric_productions_exactness_radix_exponent_and_complex`、`java_reader_grammar::nonfinite_numbers_in_every_radix_and_exactness`。

### LEX-024

无显式exact前缀时整数/分数保留BigRational，小数点、指数或非空width进入Inexact；#e则以精确十进制分数构造并保留指定宽度舍入后的精确值。complex的rectangular再统一分量精确性。独立文本和有理数预期区分1、1.、1e0、1|p及#e1.1的原十进制与p位结果，未按结果是否整数推断exactness。

关联Rust测试：`java_reader_grammar::numeric_productions_exactness_radix_exponent_and_complex`、`java_reader_grammar::exact_prefix_uses_rounded_binary_value`、`java_reader_grammar::complex_components_each_honor_width_and_share_exactness`。

### LEX-025

先判数值候选再识别@与i，极坐标必须恰一个@且两侧均为实数；矩形分割在十进制跳过指数符号，十六进制e为普通数字。纯虚数要求符号并把单独+/-补成1。迁移核对1e+2-3i、#x1e+fi、-i及非法2i/1+-2i/重复@；精确极坐标另验证零与零角保精确、不能精确表示则拒绝。

关联Rust测试：`java_reader_grammar::numeric_productions_exactness_radix_exponent_and_complex`、`java_reader_grammar::nonfinite_numbers_in_every_radix_and_exactness`、`java_numeric_representation::exact_polar_syntax_rejects_inexact_results_and_preserves_exact_zero`。

### LEX-026

十进制语法允许e/s/f/d/l及其大写形式，并在验证后把s/f/d/l标准化为e，最终Inexact只使用f64。精确#e路径由十进制有理数构造，不因指数字母选择额外浮点存储。迁移的1S-2与#e1.25L1有独立预期，极端指数与超过53位的非精确请求选择binary64；这是明确实现政策，未宣称四种独立精度。

关联Rust测试：`java_reader_grammar::numeric_productions_exactness_radix_exponent_and_complex`、`java_reader_grammar::mantissa_exponent_extremes_and_large_available_precision`。

### LEX-027

有p位请求时先构造精确十进制分子/分母，再由位长与比较确定二进制指数，用整数商余数及偶数中点规则舍入一次；最初nearest仅决定符号和非精确极值快捷路径。1.25000000000000001|2等四个独立反例排除先double舍入，#e结果直接保留舍入后的分数，1e±400精确请求不经double溢出/下溢丢值。预算和资源政策另审。

关联Rust测试：`java_reader_grammar::requested_mantissa_bits_round_to_even_midpoints`、`java_reader_grammar::decimal_mantissa_input_is_not_prerounded_to_double`、`java_reader_grammar::exact_prefix_uses_rounded_binary_value`、`java_reader_grammar::exact_mantissa_rounding_avoids_double_overflow_and_underflow`。

### LEX-028

非精确p>=53返回最大binary64近似，精确#e允许更宽有理数结果；p=0在进入昂贵分数构造前按政策返回带符号非精确零或精确零。width语法先确认十进制与纯数字后再检查20位资源上限，避免非法分数宽度触发错误restriction。迁移覆盖p=0/54/1000、极端指数和1048576拒绝，政策不作为标准保证无限精度。

关联Rust测试：`java_reader_grammar::mantissa_exponent_extremes_and_large_available_precision`、`java_reader_grammar::mantissa_zero_width_and_underflow_keep_signed_zero`、`java_reader_grammar::exact_prefix_uses_rounded_binary_value`、`java_reader_grammar::mantissa_width_and_exact_exponent_restrictions`。

### LEX-029

naninf识别在普通整数与十进制解析之前，完整token必须为带符号inf.0/nan.0，大小写不敏感且不依赖radix；#e明确拒绝。矩形/极坐标分量复用实数分支，不能携带非法width后缀。迁移保留四基数、显式#i和多种复数组合，打印以±inf.0及+nan.0政策输出，未检查NaN payload或身份相等。

关联Rust测试：`java_reader_grammar::nonfinite_numbers_in_every_radix_and_exactness`、`unit::shortest_decimal_tests::default_decimal_representations_cover_finite_and_nonfinite_boundaries`。

### LEX-030

默认非正规数以fraction的bitLength记录实际网格位宽，不能去掉尾零；显式精度另取不低于请求且保值的最小宽度。精读独立oracle从原始binary64位和十进制整数构造分数，不调用生产舍入函数，先p位偶数舍入再非正规网格舍入，并拒绝少一位的两个邻近十进制候选。312边界及512固定种子样本、四个标准打印入口与带符号复分量均保留。

关联Rust测试：`unit::shortest_decimal_tests::default_subnormal_widths_describe_the_actual_grid`、`unit::shortest_decimal_tests::seeded_subnormal_samples_match_independent_double_rounding`、`unit::shortest_decimal_tests::every_scheme_printer_preserves_subnormal_widths_and_signed_components`。

### DAT-001

datum状态机分别构造Boolean/Number/Character/String/Symbol以及List/Vector/Bytevector，完成后仅导入运行时对象，不执行列表。回调分发最终交atom或sequence构造同类对象，错误保留实际端口条件。官方五类原子及三类复合正例有独立预期，#标签、竖线扩展和错配括号由三入口反例拒绝，表达式求值语义另审。

关联Rust测试：`java_reader_grammar::official_booleans_and_escaped_identifiers`、`java_reader_grammar::official_character_table_uses_independent_scalar_values`、`java_reader_grammar::official_string_table_uses_independent_scalar_values`、`java_reader_grammar::numeric_productions_exactness_radix_exponent_and_complex`、`java_reader_grammar::official_datum_examples_and_matching_delimiters`。

### DAT-002

每个Sequence帧保存自己的closing，只有相同括号可出栈；回调sequence同样区分闭合与错配，不把方括号词法替换为小括号。混合嵌套和点尾正例给出独立datum文本，单层[)与(]均在三入口拒绝。

关联Rust测试：`java_reader_grammar::compound_grammar_and_eight_abbreviations`。

### DAT-003

源码帧以dotted的0/1/2状态约束点前非空、点后恰一datum和立即闭合；回调分支先读取一个tail再skip并要求原closing。点只在后随真正分隔符或EOF时成立，不把小数或省略号截断。三入口拒绝无前项、多tail及向量点尾，并保留合法非proper tail。

关联Rust测试：`java_reader_grammar::compound_grammar_and_eight_abbreviations`、`java_reader_grammar::abbreviation_prefixes_never_terminate_atomic_tokens_or_dots`。

### DAT-004

源码datum只构造数据节点；端口read-datum中的sequence将元素递归读取后交%port-sequence，未进入Compiler或eval。官方例表的(+ 2 6)在源码、普通文本端口和逐标量回调端口均返回三个元素列表，测试使用明确(+ 2 6)预期而非另一入口计算结果；此处不推导列表在表达式位置的合法性。

关联Rust测试：`java_reader_grammar::official_datum_examples_and_matching_delimiters`。

### DAT-005

源码仅#(建立vector kind=1，复用datum递归及匹配右小括号，点尾入口拒绝非list。回调dispatch与sequence采用同样kind约束，最终%port-sequence构造向量。嵌套向量/字节向量正例和向量点尾反例通过，不从读取语法推断求值自引用规则。

关联Rust测试：`java_reader_grammar::compound_grammar_and_eight_abbreviations`。

### DAT-006

仅小写#vu8(分发bytevector，先按标准数字解析每项再要求精确0..255，允许#xFF、#e1.0和2/1归一化。源码Number::as_index与端口sequence验证拒绝负值、256、不精确整数、非数和点尾。三入口使用独立255/1/2字节预期，未以字符串外观判断整数。

关联Rust测试：`java_reader_grammar::compound_grammar_and_eight_abbreviations`。

### DAT-007

源码Abbreviation帧及回调abbreviation分别区分普通/语法前缀与逗号后@，构造恰好两个元素的列表。迁移测试以八组明确关键字期望验证[a . b]操作数，并逐前缀验证EOF及闭括号前缺操作数错误。该项只裁定datum展开，不据此裁定准引用编译语义。

关联Rust测试：`java_reader_grammar::compound_grammar_and_eight_abbreviations`、`java_reader_grammar::official_comments_require_datums_and_abbreviations_require_operands`。

### POL-001

Reader逐节点、深度、token及数值形状计费，在递归耗尽宿主栈前拒绝；140层列表、长Unicode token与重复精确前缀测试在限定时间返回Restriction。运行时普通/回调Reader把合法深datum超限交语言handler；显式源字节和累计工作预算独立返回Resource。此处限额为公开实现政策，不改变R6RS词法产生式或宣称深输入本身语法非法。

关联Rust测试：`java_source::reader_limits_before_stack_overflow_and_linear_token_work`、`java_intrinsic_limits::ordinary_and_callback_readers_raise_restrictions_for_legal_deep_data`。

### LIM-001

parts把每个符号作为Vec<String>的一个组件，选择时比较整个向量；标准与原生库也按完整组件序列匹配。转义空格、Unicode与原生正反例确保一个含空格组件不冒充多个组件；rnrs保留名只按首个完整组件检查。

关联Rust测试：`java_0804_libraryimportidentitytest_componentboundariesarepartoflibraryidentity_1`、`java_0805_libraryimportidentitytest_escapedwhitespaceandunicodecomponentsremaindistinct_1`、`java_0807_libraryimportidentitytest_standardlibrarylookuprequirestheexactcomponentsequence_2`、`java_final_language::native_library_lookup_respects_component_boundaries`。

### LIM-002

缺省声明版本和显式空版本均归一为空Vec<BigInt>，注册按组件与版本拒绝重复；省略引用约束则在同组件候选内选版本。测试核对不同组件各自选版本、空版本重复声明拒绝及动态环境同一对象身份，不把无约束引用限制成仅匹配空版本。

关联Rust测试：`java_0809_libraryimportidentitytest_versionselectionisindependentforeachcomponentsequence_1`、`java_0810_libraryimportidentitytest_versionselectionisindependentforeachcomponentsequence_2`、`java_0838_libraryinvocationtest_versionintegersareunboundedandemptyversionsshareoneidentity_2`。

### LIM-003

insert要求同本地名的canonical和syntax类别均一致，一致时合并phases，否则报library。再导出沿用Binding而不新分配槽，初始化按库索引去重。别名身份、阶段并集和冲突反例共同验证，不因level不同就把不同canonical合并。

关联Rust测试：`java_0881_librarytest_aliasesandreexportsshareonelibraryinstance_1`、`java_0902_librarytest_malformedexportscyclesandimportconflictsarerejectedbeforeexecution_1`、`unit::compiler::tests::standard_alias_phase_sets_preserve_binding_identity`、`unit::compiler::tests::repeated_reexports_union_levels_without_changing_canonical_identity`。

### LIM-004

only先在原始表查找全部名称并收集集合，再retain子集，重复名称幂等，未知源在筛选前拒绝。测试确认重复+保持过程身份、missing重复仍拒绝和打包组合执行。Binding原样保留，阶段及语法类别不因子集选择丢失。

关联Rust测试：`java_0811_libraryimportidentitytest_onlyandexceptaresetoperationswithrepeatedsourcenames_1`、`java_0812_libraryimportidentitytest_onlyandexceptaresetoperationswithrepeatedsourcenames_2`、`cli::packaged::java_packaged_40`。

### LIM-005

except先验证原集合所有名称再retain取反，不边验证边删除，所以重复排除合法，原本不存在的名称仍拒绝。成功用例组合only/prefix后实际调用保留过程，反例检查missing，避免仅靠集合大小推定语义。

关联Rust测试：`java_0811_libraryimportidentitytest_onlyandexceptaresetoperationswithrepeatedsourcenames_1`、`java_0813_libraryimportidentitytest_onlyandexceptaresetoperationswithrepeatedsourcenames_3`。

### LIM-006

prefix只把Imports本地key改为prefix+name，原样移动Binding，不改变库组件、canonical或phases。递归先处理内层变换；先检查UTF16名称工作和分配额度。组合调用、过程身份及阶段集合测试覆盖，不用前缀字符串重建库身份。

关联Rust测试：`java_0804_libraryimportidentitytest_componentboundariesarepartoflibraryidentity_1`、`java_0866_librarytest_importtransformationscomposeandpreserveidentity_1`、`unit::compiler::tests::standard_alias_phase_sets_preserve_binding_identity`。

### LIM-007

rename先取原集合中全部源，统一删除全部源，再加入目标并检查重复及未移动名称冲突。允许交换+-和同一源拆成add/sum；if双别名保持短路。反例覆盖未知源、重复目标和原名称冲突，不让顺序重命名的中间态影响结果。

关联Rust测试：`java_0814_libraryimportidentitytest_simultaneousrenamecansplitonesourceintotwodifferentaliases_1`、`java_0815_libraryimportidentitytest_simultaneousrenamecansplitonesourceintotwodifferentaliases_2`、`java_0816_libraryimportidentitytest_renamestillrejectsduplicatetargetsandintermediatenameconflicts_1`、`java_0818_libraryimportidentitytest_renamestillrejectsduplicatetargetsandintermediatenameconflicts_3`、`java_0820_libraryimportidentitytest_renamestillrejectsduplicatetargetsandintermediatenameconflicts_5`。

### LIM-008

export列表允许重复，resolve_library最终用insert按外部名合并相同Binding，不同canonical导出同名则失败。vector的n/value身份和再导出阶段单元断言验证幂等，a/b到v冲突反例排除最后写覆盖错误。

关联Rust测试：`java_0821_libraryimportidentitytest_repeatedexportsofthesamebindingareidempotentandremainimmutable_1`、`java_0824_libraryimportidentitytest_repeatedexportsofthesamebindingareidempotentandremainimmutable_4`、`unit::compiler::tests::repeated_reexports_union_levels_without_changing_canonical_identity`。

### LIM-009

freeze_binding冻结canonical槽，validate_frozen在完整编译后检查所有函数Set，覆盖定义库及导入别名。冻结变量槽不冻结其对象，vector-set!等修改仍合法。测试观察导入对象修改、定义库内set!和重复导出赋值；非法赋值须在正文运行前拒绝。

关联Rust测试：`java_0822_libraryimportidentitytest_repeatedexportsofthesamebindingareidempotentandremainimmutable_2`、`java_0883_librarytest_exportedvariablesareimmutableeveninsidethedefininglibrary_1`、`java_0876_librarytest_importedbindingsarereadonlybutmutableobjectscanbechanged_1`。

### LIM-010

导入集合首项才解释变换关键字，library包装严格两个元素并直接交内项给reference，不再解释其首项。声明parts只要求符号组件。测试为for/library/only/except/prefix/rename六库分别prefix导入并读取1至6，确保这些名字在库名位置合法。

关联Rust测试：`java_0826_libraryimportidentitytest_wrapperscontinuetodisambiguatelibrarieswhosenamesareimportsyntax_1`。

### LIM-011

宏保留定义引用，freeze_macro递归追踪私有变量与宏，展开结果用canonical库槽。VM加载该槽补初始化，eval复用realm解析环境。结构名、私有引用与调用方同名遮蔽测试核对卫生；导出宏引用的私有变量也冻结，不能把名称不在export表视作可随意赋值。

关联Rust测试：`java_0825_libraryimportidentitytest_explicitevalandexportedmacrosusestructurallibraryidentity_1`、`java_0888_librarytest_exportedmacrosretainprivatevariablesandtransformers_1`、`java_0889_librarytest_exportedmacrosretainprivatevariablesandtransformers_2`、`java_0890_librarytest_exportedmacrosretainprivatevariablesandtransformers_3`。

### LIM-012

for逐原phase和shift求两两和，insert只对相同绑定取阶段并集，再导出克隆全部Binding。BigInt支持负数和巨大阶段，空level集合保留为空。单元测试直接检查集合及原canonical，避免只用运行中碰巧访问的阶段掩盖其他level丢失。

关联Rust测试：`unit::compiler::tests::repeated_reexports_union_levels_without_changing_canonical_identity`、`unit::compiler::tests::standard_alias_phase_sets_preserve_binding_identity`、`unit::compiler::tests::reexports_add_huge_exact_integer_phase_levels`。

### LIM-013

Expansion持有专用VM，phase_call共享realm与宏元数据但不替换运行VM的堆/global，同owner保留展开闭包及库状态。测试(1 1 2 2)区分展开、运行首次及运行别名再次，alias测试核对同realm实例。这是允许的实例分离政策，不声称标准强制所有实现采用。

关联Rust测试：`java_0845_libraryphasetest_runtimeandexpansionhaveseparatecellsandbothreusealiases_1`、`java_0881_librarytest_aliasesandreexportsshareonelibraryinstance_1`。

### LIM-014

编译依赖初始化调用在当前库body之前，library_states区分未开始/未完成/完成，完成后invoke跳过。仅注册声明不执行正文，导入或实际私有槽访问才触发。专项记录依赖顺序、一次执行与未导入库无输出；库正文仍强制定义先于表达式。

关联Rust测试：`java_control::dependencies_initialize_once_in_order_and_unimported_libraries_stay_idle`、`java_0881_librarytest_aliasesandreexportsshareonelibraryinstance_1`。

### LIV-001

body按源序展开定义区域，依次编译RHS及后续正文，不以export表排序重排初始化。迁移用私有entries记录两个定义副作用及两个正文副作用，结果(a b body-1 body-2)，验证实际执行顺序。

关联Rust测试：`java_0827_libraryinvocationtest_definitionrighthandsidesandbodyexpressionsrunlefttoright_1`。

### LIV-002

resolve_import_forms递归resolve依赖并先emit InvokeLibrary，library_states让菱形根只完成一次。测试观察共享cell身份、left/right各递增一次及ready均真；私有传递引用另覆盖实际运行依赖。循环由loading集合拒绝，不依赖读未初始化槽碰运气。

关联Rust测试：`java_0828_libraryinvocationtest_referenceddiamondlibrariesshareonerootinstanceandruneachrequiredbodyonce_1`、`java_0834_libraryinvocationtest_macrosintroduceprivatetransitiveruntimedependenciesfromexpandonlyimports_1`。

### LIV-003

安装代码时注册各initializer，Load遇到未开始的canonical库槽先invoke并回退ip，完成后重试Load。expand-only宏产生的私有传递变量能在运行首次访问时初始化，动态eval同样保留依赖。测试同时执行直接与eval宏，打包程序验证仓库外加载，不把expand-only全部提前当run执行。

关联Rust测试：`java_0834_libraryinvocationtest_macrosintroduceprivatetransitiveruntimedependenciesfromexpandonlyimports_1`、`cli::packaged::java_packaged_08`。

### LIV-004

procedural_transformer编译RHS递增transformer_depth，嵌套RHS继续进入展开环境，meta3以精确阶段保存。展开VM安装函数和initializer，结果须为一个合法transformer。inner/middle/outer三层测试在最内层用meta3纯辅助生成42，核对执行及展开结果回传。

关联Rust测试：`java_0835_libraryinvocationtest_thirdphasetransformersuseexplicitpurehelpers_1`。

### LIV-005

meta接受负BigInt，定义引用随再导出保留上下文，外层导入叠加各已导出level。测试把+置meta-1，经relay再meta-1，由使用方meta2导入辅助过程生成(+ x 2)得42；不能把负阶段归零，也不以固定机器位宽截断。

关联Rust测试：`java_0836_libraryinvocationtest_negativereexportlevelsshiftbacktoanexpansionhelperreference_1`。

### LIV-006

各层for对原phase与shift取笛卡尔和，再导出insert取并集且保留canonical。单元直接检查三层产生全部八个和及最初绑定身份，与标准alias并验，排除仅取首项shift或误做交集。

关联Rust测试：`unit::compiler::tests::nested_reexports_retain_all_eight_phase_sums_and_original_binding`、`unit::compiler::tests::standard_alias_phase_sets_preserve_binding_identity`。

### LIV-007

environment沿用当前realm的canonical导出，global槽与初始化状态按库索引复用，prefix只改环境局部key。两个动态环境分别调用next后均见私有n=2，且next/r:next过程eq?；不为每次environment重建已运行实例。

关联Rust测试：`java_0833_libraryinvocationtest_environmentaliasesandreexportsretainthesameruntimelocations_1`。

### LIV-008

缺省声明unwrap_or_default与空版本均为空向量，重复组件/版本注册失败。空引用约束匹配前缀而不新建身份。测试确认两种引用取得同一vector以及重复声明静态拒绝，不把引用写法不同误作实例不同。

关联Rust测试：`java_0838_libraryinvocationtest_versionintegersareunboundedandemptyversionsshareoneidentity_2`、`java_0839_libraryinvocationtest_versionintegersareunboundedandemptyversionsshareoneidentity_3`、`java_0840_libraryinvocationtest_versionintegersareunboundedandemptyversionsshareoneidentity_4`。

### LIV-009

声明与约束通过as_integer取得BigInt并检查非负，不降为机器整数。超u64版本分别以>=/<=/not匹配或拒绝；负数、1.0及分数为非法版本，迁移逐项覆盖。无界数值语义仍受公开物理资源限额约束。

关联Rust测试：`java_0837_libraryinvocationtest_versionintegersareunboundedandemptyversionsshareoneidentity_1`、`java_0842_libraryinvocationtest_invalidversionconstraintsarerejectedeveninbranchesthatcannotmatch_2`。

### LIV-010

组件列表先检查指定长度不超过实际版本，再逐组件匹配；短约束匹配前缀，空约束真，即使长度不足也验证全部项语法。模型核对零、短、全长和过长引用，不要求向量等长，也不会忽略约束中位于实际版本长度之后的非法项。

关联Rust测试：`java_boundary_models::version_matching_preserves_every_boolean_grammar_shape`。

### LIV-011

版本与分量两层分别实现and/or/not，零元and真、or假，not严格一个参数；循环累积结果不短路，未匹配分支的坏约束仍报library。模型与两组各14项反例覆盖形状、非精确数、未知操作及不可达分支；128递归限额属于资源政策。

关联Rust测试：`java_boundary_models::version_matching_preserves_every_boolean_grammar_shape`、`java_0841_libraryinvocationtest_invalidversionconstraintsarerejectedeveninbranchesthatcannotmatch_1`、`java_0842_libraryinvocationtest_invalidversionconstraintsarerejectedeveninbranchesthatcannotmatch_2`。

### LIV-012

resolve_library在相同组件且约束匹配的候选中以Vec<BigInt>字典序保留最高版本，无候选报library，不以声明顺序定优先级。多版本正反例覆盖无约束及布尔选择；最高版本为公开实现政策，不称R6RS强制政策。

关联Rust测试：`java_0891_librarytest_versionreferencesselectthenewestcompatibleversion_1`、`java_0892_librarytest_versionreferencesselectthenewestcompatibleversion_2`、`java_0893_librarytest_versionreferencesselectthenewestcompatibleversion_3`、`java_0897_librarytest_versionreferencesselectthenewestcompatibleversion_7`。

### LIV-013

invoke先置未完成并压LibraryInitialized帧，续体保留该帧，逃逸不伪造完成；再次请求未完成库抛assertion。恢复原续体可完成并置true。测试先见escaped/incomplete再恢复42且二次读取42；动态初始化另验证当前continuable handler，不在清理时重置状态破坏续体。

关联Rust测试：`java_0830_libraryinvocationtest_anescapedincompleteinitializercanresumeandbecomecomplete_1`、`java_0829_libraryinvocationtest_dynamicallyinvokedlibraryinitializersusethecurrentcontinuablehandler_1`。

### LIV-014

Initialize要求槽仍为None，LibraryInitialized要求状态未完成，两层防止重返初始化覆盖已发布值。Assertion通过恢复后的动态handler处理。测试完成environment后调用保存的RHS续体，捕获环境内handler得到rejected；检测政策不能退化为忽略重复返回。

关联Rust测试：`java_0831_libraryinvocationtest_repeateddefinitioninitializationisrejectedwiththecapturedhandlerenvironment_1`。

### LIV-015

单值初始化pop检查值束，失败不经过完成帧；再次environment先查未完成状态而不暴露已写的first。测试结果(bad incomplete 42)核对多值失败、部分导出隔离及其他库正常。静态visit失败通过新编译上下文重试，两个bad不污染good；运行未完成状态与编译失败分开处理。

关联Rust测试：`java_0832_libraryinvocationtest_initializervaluecountfailuredoesnotexposepartialexportsorpoisonotherlibraries_1`、`java_0843_libraryinvocationtest_afailedlibraryvisitcanberetriedfordiagnosticswithoutpoisoningothervisits_1`。

### LSP-001

find/memp/assp逐步访问当前pair，for-all/exists用%prefix-empty?仅检查当前各列表头，再%tails计算一层cdr；没有先调用%lengths或proper-list扫描整个输入。四条官方及双列表dotted例确认短路返回#f/2/#f/42；循环未访问尾部的find、memp、assp和谓词遍历也可立即返回。这里明确采纳should前缀建议，未把不必遍历的坏尾报错当合规要求，也未以Chez分歧改变冻结政策。

关联Rust测试：`java_0913_listprefixtraversaltest_officialforallexampleandexistsdonotinspectunuseddottedsuffixes_1`、`java_0916_listprefixtraversaltest_officialforallexampleandexistsdonotinspectunuseddottedsuffixes_4`、`java_0922_listprefixtraversaltest_circularunvisitedsuffixesdonotpreventsuccessfulsearches_1`。

### LSP-002

去掉预扫描后仍由car/cdr或%prefix-empty?验证实际访问链，assp还必须读取entry的car，因此原子entry不能被跳过；只有全部列表同时空才是成功终止。八个非法尾/entry/继续路径长度失配场景逐项assertion，五个空输入有明确标准结果。始终未命中的环不返回假成功，独立10000指令预算必须resource，并在同VM再次求值得到42；此终止策略独立于标准assertion责任。

关联Rust测试：`java_0923_listprefixtraversaltest_reachedmalformedtailsandentriesraiseassertions_1`、`java_0924_listprefixtraversaltest_emptylistsandargumentchecksremainconsistent_1`、`java_boundary_models::prefix_search_budget_and_body_scope_keep_tail_frames_and_values`。

### LSP-003

find在条件为真时返回元素，memp返回当前子链，assp返回当前entry；这三条命中分支没有递归或读取下一tail。exists使用or直接保留首个非#f值，for-all使用and保留首个#f或最后回调值，不把42强制转成布尔。测试分别给出4、(4 . bad)、(2 . b)明确值和两个eq?原对象检查，双列表exists返回42时不能继续校验未访问尾长度。

关联Rust测试：`java_0917_listprefixtraversaltest_searchingstopsatthefoundelementandretainsoriginalidentity_1`、`java_0920_listprefixtraversaltest_searchingstopsatthefoundelementandretainsoriginalidentity_4`、`java_0921_listprefixtraversaltest_searchingstopsatthefoundelementandretainsoriginalidentity_5`、`java_0916_listprefixtraversaltest_officialforallexampleandexistsdonotinspectunuseddottedsuffixes_4`。

### LSP-004

当前各列表头部均pair时只判断一层tails是否全部Nil；全部为空直接尾apply proc，不包装成and/or单值判断，也不在调用返回后追加校验。原10000次交替for-all/exists递归独立要求最大帧数小于20且返回42，最后单元素的2值/0值传播另有明确值束计数。不是最后一轮时仍需结果决定继续，因此只在标准尾位置消除帧，不把所有回调统一当尾调用。

关联Rust测试：`java_0926_listprefixtraversaltest_finalpredicatecallsremainpropertailcallsandpropagatevalues_1`、`java_0927_listprefixtraversaltest_finalpredicatecallsremainpropertailcallsandpropagatevalues_3`、`java_0928_listprefixtraversaltest_finalpredicatecallsremainpropertailcallsandpropagatevalues_4`、`java_boundary_models::prefix_search_budget_and_body_scope_keep_tail_frames_and_values`。

### LSP-005

私有Scheme遍历代码通过原VM调用用户过程，保留当前handler和continuation；find回调raise的sentinel由调用点guard接住，assp回调call/cc可在未访问坏尾前直接逃逸42。eval通过environment重命名find为choose后仍执行同一私有过程，返回dotted列表的首个偶数4。没有创建隔离宿主执行器，也没有为了数据完整性预检查阻止用户过程的动态逃逸或尾调用。

关联Rust测试：`java_0929_listprefixtraversaltest_handlersandcontinuationescapesareintheoriginaldynamicenvironment_1`、`java_0930_listprefixtraversaltest_handlersandcontinuationescapesareintheoriginaldynamicenvironment_2`、`java_0931_listprefixtraversaltest_handlersandcontinuationescapesareintheoriginaldynamicenvironment_3`、`java_boundary_models::prefix_search_budget_and_body_scope_keep_tail_frames_and_values`。

### LU-01

find先检查proc是过程，然后逐步检查xs是否为空；每轮以car调用proc，真值时直接返回当前car，不读取未访问cdr，不预先length全链。官方(2 4 3 5)返回3，dotted(1 4 . bad)返回4均有明确预期；非过程、错误arity及实际访问到原子尾由原语assertion拒绝。返回的是元素原Value句柄，非布尔真值仅作判断，不作为find结果替代元素。

关联Rust测试：`java_1300_standardlisttest_predicatetraversalsshortcircuitandreturnlastvaluesintailposition_6`、`java_0933_listutilitycontracttest_everylistutilitychecksarityandtraversedargumenttypes_1`、`java_0917_listprefixtraversaltest_searchingstopsatthefoundelementandretainsoriginalidentity_1`。

### LU-02

for-all/exists每轮只验证当前各列表头部，并计算各cdr是否全空；最后一轮直接尾apply用户过程，不保留事后长度检查帧，其他轮次按and/or决定是否继续。独立10000次交替尾递归要求42且max_frames<20，单元素最后回调的2值和0值作为本地控制合同原样传播；空表返回#t/#f。非末轮仍是单值布尔上下文，未把最后多值扩展误作所有谓词调用的标准合法域。

关联Rust测试：`java_1295_standardlisttest_predicatetraversalsshortcircuitandreturnlastvaluesintailposition_1`、`java_1296_standardlisttest_predicatetraversalsshortcircuitandreturnlastvaluesintailposition_2`、`java_1297_standardlisttest_predicatetraversalsshortcircuitandreturnlastvaluesintailposition_3`、`java_boundary_models::prefix_search_budget_and_body_scope_keep_tail_frames_and_values`。

### LU-03

filter/remp和partition以新反向spine积累元素句柄，完成时reverse恢复原顺序；partition分别积累yes/no并恰好values两结果，空输入返回两个空表。测试使用不同可变list元素a/b，检查选中结果car/cadr仍eq?原元素、删除结果保留b及原xs不变，并以call-with-values显式核对空partition为(() ())。未深复制可变元素，也未把两个结果包装成一个列表返回。

关联Rust测试：`java_0950_listutilitycontracttest_selectionpartitionandremovalretainorderandelementidentity_1`、`java_0951_listutilitycontracttest_selectionpartitionandremovalretainorderandelementidentity_2`。

### LU-04

filter/remp/partition没有就地修改已建spine或之前返回的结果；续延只保存不可变控制状态中的out头，下一次cons和最终reverse建立新spine。原测试五种form中三种覆盖筛选、反筛选和分区，首回调捕获续延后改为#f重新返回，明确期望first仍(1 2)、空表或((1 2) ())，新result分别成为(2)、(1)、((2) (1))。返回值快照并非复制后比较，直接由Scheme保存原结果对象观察。

关联Rust测试：`java_0959_listutilitycontracttest_capturedcallbacksdonotmutatepreviouslyreturnedmapfilterpartitionorremovalresults_1`。

### LU-05

fold-left先验证所有列表等长，循环acc从init开始，apply参数排列为proc、acc、各列表当前head，再尾调用下一轮；空列表不调用proc并返回init。独立嵌套list模型区分累加器第一槽与最后槽，双列表数值/计数模型给出(21 10)，副作用日志(3 2 1)证明左到右调用。等长检查、错误proc及callback arity由原路径校验，不使用Rust折叠代替Scheme动态调用。

关联Rust测试：`java_0946_listutilitycontracttest_traversalorderaccumulatorslotsandmultipleinputlistsmatchindependentmodel_1`、`java_0947_listutilitycontracttest_traversalorderaccumulatorslotsandmultipleinputlistsmatchindependentmodel_2`、`java_1301_standardlisttest_foldsrespectaccumulatororder_1`。

### LU-06

fold-right先递归处理各tail，返回后把当前heads放在前面、内层结果作为最后一个实参apply，因此用户回调从右向左执行且acc在末槽。独立嵌套list模型及双列表append模型明确区分顺序，副作用日志(10 20 30)验证右序。递归结果在list构造的单值上下文，回调多值或不匹配arity在真实调用时拒绝；空列表直接init，不额外调用combine。

关联Rust测试：`java_0946_listutilitycontracttest_traversalorderaccumulatorslotsandmultipleinputlistsmatchindependentmodel_1`、`java_0947_listutilitycontracttest_traversalorderaccumulatorslotsandmultipleinputlistsmatchindependentmodel_2`、`java_0942_listutilitycontracttest_callbackarityandsinglevaluecontextsarecheckedoninvocation_2`、`java_1302_standardlisttest_foldsrespectaccumulatororder_2`。

### LU-07

remq/remv/remove以私有闭包分别调用eq?/eqv?/equal?并复用remp，命中时跳过当前元素，未命中时cons元素原句柄到out，最终reverse恢复顺序。测试以同一a对象、结构相等不同对象及b区分身份与结构关系，并用(1 2 3 2 1)删2得到(1 3 1)证明重复位置和顺序保持。eq?数值本地政策修复同样作用于remq，不更改eqv?的精确性及浮点位比较。

关联Rust测试：`java_0950_listutilitycontracttest_selectionpartitionandremovalretainorderandelementidentity_1`、`java_1306_standardlisttest_searchingretainsoriginalidentityandremovalpreservesorder_3`。

### LU-08

memp命中返回当前xs句柄，member/memv/memq只包装指定比较谓词，不重新构造结果list；遍历至Nil统一返回#f。测试让不同但结构相等的key匹配member，memq只匹配同身份key，所有命中结果必须eq?原tail；dotted尾命中立即返回原(a . ignored)，未命中非法尾才报错。此项只核对实际前缀语义，不把无限失败搜索的资源终止策略当标准成功返回。

关联Rust测试：`java_0952_listutilitycontracttest_membershipandassociationsusetheirspecifiedequalityandreturnoriginalcells_1`、`java_0953_listutilitycontracttest_membershipandassociationsusetheirspecifiedequalityandreturnoriginalcells_2`、`java_1304_standardlisttest_searchingretainsoriginalidentityandremovalpreservesorder_1`。

### LU-09

assp逐项先car当前链，再car关联entry获取key，谓词真时返回该entry原Value；assoc/assv/assq分别包装equal?/eqv?/eq?。明确身份模型检查结构相等但不同key仅assoc命中、其余按原句柄匹配；((a . 1) bad . ignored)在首项命中返回原entry，搜索missing时访问bad必须assertion。没有预先遍历或检查未访问的entry和尾部。

关联Rust测试：`java_0952_listutilitycontracttest_membershipandassociationsusetheirspecifiedequalityandreturnoriginalcells_1`、`java_0954_listutilitycontracttest_membershipandassociationsusetheirspecifiedequalityandreturnoriginalcells_3`、`java_0955_listutilitycontracttest_membershipandassociationsusetheirspecifiedequalityandreturnoriginalcells_4`。

### LU-10

cons*由固定first与rest参数保证至少一个实参；循环到rest为空直接返回first，不为最后参数建立pair，其他层在返回时只cons当前前缀元素。测试cons*单一tail必须eq?原tail，两个不同调用的前缀不相等但cddr都eq?同一tail，修改一份前缀不影响另一份；三个数值构成(1 2 . 3)证明最后参数未强制proper list。零实参由真实过程arity检查拒绝。

关联Rust测试：`java_0960_listutilitycontracttest_consstarallocatesonlytherequiredprefixandpreservesthefinaltail_1`、`java_0934_listutilitycontracttest_everylistutilitychecksarityandtraversedargumenttypes_2`。

### LU-11

所有列表工具由私有Scheme引导代码调用用户proc，沿用原VM的handler、wind和续延，不创建独立求值器。迁移测试在with-exception-handler中让map回调raise-continuable并返回42，捕获续延后重复返回仍正确；map/find/filter/partition/remp/memp/assp的多值回调由单值参数或条件上下文拒绝，而for-each系列以非末表达式调用允许丢弃多值。实际调用arity也逐form验证。

关联Rust测试：`java_0956_listutilitycontracttest_vectorandstringtraversalsrespectorderscalarlengthandcallbackdynamiccontext_1`、`java_0941_listutilitycontracttest_callbackarityandsinglevaluecontextsarecheckedoninvocation_1`、`java_0945_listutilitycontracttest_callbackarityandsinglevaluecontextsarecheckedoninvocation_5`、`java_0959_listutilitycontracttest_capturedcallbacksdonotmutatepreviouslyreturnedmapfilterpartitionorremovalresults_1`。

### MAC-001

两套literal列表先要求proper list及标识符，再插入以内部syntax key为键的映射，不额外拒绝同一key重复条目。Identifier的as_symbol返回带上下文区分的key，因此同名不同mark可同时保留，普通重复同一literal幂等覆盖。正例覆盖direct/computed syntax-rules、syntax-case空clauses与不同mark并存；重复模式变量仍按另一规则拒绝，不能误把literal列表加上规范没有的distinct要求。

关联Rust测试：`java_final_language::macro_literals_in_direct_and_computed_rules`、`java_0971_macroliteralidentitytest_repeatedliteralentriesarelegalinsyntaxcaseandemptyclauses_1`、`java_0972_macroliteralidentitytest_repeatedliteralentriesarelegalinsyntaxcaseandemptyclauses_2`、`java_0974_macroliteralidentitytest_samenamedliteralswithdifferentmarkscancoexist_1`。

### MAC-002

literal成员查找使用展开Datum内部key，保留输入与引入同名符号的mark区别；只有在已确定是literal后才按绑定判断匹配。语法分类_与省略号另经keyword解析，不把任意同名别名当普通变量。迁移用生成syntax-case、同名异mark及同绑定不同导入alias区分两个步骤，直接与计算rules均覆盖；如果只用最终绑定身份判断literal成员，会错误吞并本应作为变量的模式位置。

关联Rust测试：`java_0973_macroliteralidentitytest_generatedsyntaxcaseusesmarkstorecognizeliteralmembership_1`、`java_0974_macroliteralidentitytest_samenamedliteralswithdifferentmarkscancoexist_1`、`java_0975_macroliteralidentitytest_literalmembershipdoesnotuseimportaliasbindingequality_1`、`java_final_language::macro_literals_in_direct_and_computed_rules`。

### MAC-003

直接Pattern::Literal要求输入为标识符并比较identifier_binding，运行时模式通过syntax free比较保留的上下文；不以外部拼写相同直接视为匹配。未绑定标识符由上下文模型按同名处理，局部遮蔽或不同绑定则不匹配。迁移正反例包括同名无绑定、使用处局部同名绑定及导入alias，直接与间接rules保持；捕获的定义引用允许后续区域绑定解析，不提前丢失该引用以追求简单名字比较。

关联Rust测试：`java_0976_macroliteralidentitytest_matchedliteralsstillcomparetheusesitelexicalbinding_1`、`java_0977_macroliteralidentitytest_matchedliteralsstillcomparetheusesitelexicalbinding_2`、`java_final_language::macro_literals_in_direct_and_computed_rules`。

### MAC-004

literal列表proper解析后逐项要求as_symbol成功，keyword识别为辅助下划线或省略号则拒绝；syntax-rules与syntax-case两路径采用同样检查。四条迁移反例覆盖辅助及非标识符，确保允许重复条目并未放宽非法literal。模式内下划线仍是通配、合法位置省略号仍控制维度，这些语义与把它们放入literal列表属于不同上下文，不以名字表一刀切禁止全部使用。

关联Rust测试：`java_0978_macroliteralidentitytest_auxiliaryandnonidentifierliteralsremainsyntaxviolations_1`、`java_0979_macroliteralidentitytest_auxiliaryandnonidentifierliteralsremainsyntaxviolations_2`、`java_0980_macroliteralidentitytest_auxiliaryandnonidentifierliteralsremainsyntaxviolations_3`、`java_0981_macroliteralidentitytest_auxiliaryandnonidentifierliteralsremainsyntaxviolations_4`。

### OBI-001

卫生identifier的名字及mark身份在新区域转换为可统一查找的key，push_assigned_scope为每个声明分配新slot，syntax_context与definition_reference保留区域而非只保留旧替换结果。固定测试把两个来自不同旧let-syntax替换、同名同mark的p/q重新置入lambda、let族、值绑定、定义、record和enum，要求引用捕获新绑定42。不同引入mark另有独立性测试，未把旧key不同误当新声明互不相关。

关联Rust测试：`java_0045_bindingcontextidentitytest_lambdafixedrestandcaselambdaformalscaptureequivalentreferences_1`、`java_0046_bindingcontextidentitytest_allordinarybindingformsandnamedletusethenewregion_1`、`java_0049_bindingcontextidentitytest_multiplevaluebindingscapturefixedandrestreferences_1`、`java_0053_bindingcontextidentitytest_internalvariableprocedureandsyntaxdefinitionscaptureequivalentreferences_1`、`java_0065_bindingcontextidentitytest_recordsandenumerationnamesusethesamedefinitionregion_1`。

### OBI-002

identifier_binding按macro_scopes由近到远同时搜索语法替换和对应runtime区域，新的局部宏可遮蔽外变量，新的普通变量也能遮蔽旧宏；保留输入引用仅在当前没有更新区域绑定时回退原环境。set!使用同一Runtime slot，free-identifier比较最终绑定身份。固定观察含赋值后闭包、局部宏返回42后兄弟仍7，以及反方向遮蔽；不同mark的p/x仍分别为1/2，不把就近规则变成按裸名字捕获。

关联Rust测试：`java_0051_bindingcontextidentitytest_referencesassignmentandfreeidentityuseoneactualcell_1`、`java_0052_bindingcontextidentitytest_referencesassignmentandfreeidentityuseoneactualcell_2`、`java_0058_bindingcontextidentitytest_localsyntaxusesboundidentityanddoesnotleaktosiblingforms_3`、`java_0059_bindingcontextidentitytest_localsyntaxusesboundidentityanddoesnotleaktosiblingforms_4`、`java_0063_bindingcontextidentitytest_differentintroductionmarksretainindependentbindingsandhygiene_1`。

### OBI-003

prepare_closure和并行值绑定将解析后的声明key放入同一区域唯一集合，固定及rest共享去重集合；普通let/letrec/do/局部宏和内部定义也各自检查重复。14种带不同旧替换的p/q形状必须报syntax，不能因旧绑定不同绕过同名同mark重复检查。顺序let*及let*-values每组建立独立区域，因此跨组合法重绑定返回42；不同引入mark的同名文本保持两个独立变量。

关联Rust测试：`java_0060_bindingcontextidentitytest_duplicatedeclarationsusenamesandmarksacrossallbindingshapes_1`、`java_0061_bindingcontextidentitytest_duplicatedeclarationsusenamesandmarksacrossallbindingshapes_2`、`java_0062_bindingcontextidentitytest_duplicatedeclarationsusenamesandmarksacrossallbindingshapes_3`、`java_0063_bindingcontextidentitytest_differentintroductionmarksretainindependentbindingsandhygiene_1`。

### OBI-004

local_syntax创建独立macro scope并在正文后弹出；install_local_syntax递归形式先登记所有宏id再解析RHS，非递归形式暂时移除新区域并解析所有RHS后统一安装。定义区拼接仅把生成定义转交包含区域，私有局部宏仍随每个form保存作用域，不泄漏给兄弟表达式。固定兄弟结果42/43、递归q调用及官方递归/非递归模板差异检查作用域；跨阶段宽松引用属于另列项目政策，不由本义务提升为规范许可。

关联Rust测试：`java_0056_bindingcontextidentitytest_localsyntaxusesboundidentityanddoesnotleaktosiblingforms_1`、`java_0057_bindingcontextidentitytest_localsyntaxusesboundidentityanddoesnotleaktosiblingforms_2`、`java_1325_syntaxbodytest_officialrecursiveandnonrecursivetemplatesusedifferentenvironments_1`、`java_1326_syntaxbodytest_officialrecursiveandnonrecursivetemplatesusedifferentenvironments_2`、`java_1323_syntaxbodytest_alocalmacrobindingdoesnotescapethesplicedbody_1`。

### OBI-005

reserve_name和reserve_macro把变量、过程及语法定义统一登记当前definition region；正文展开结束后编译各form时保留其私有宏上下文，并合并最终包含区域，允许合法前向定义。导出宏与eval环境通过Realm、DefinitionReference和Context传递必要绑定元数据，不重置为使用处裸名字。内部与顶层p/q捕获例、完整正文顺序初始化及跨库/跨eval阶段的固定例确认；导入不可重新定义和改变已用展开关键字另保持拒绝。

关联Rust测试：`java_0053_bindingcontextidentitytest_internalvariableprocedureandsyntaxdefinitionscaptureequivalentreferences_1`、`java_0054_bindingcontextidentitytest_toplevelvariableandsyntaxdefinitionsusethewholeprogramregion_1`、`java_0055_bindingcontextidentitytest_toplevelvariableandsyntaxdefinitionsusethewholeprogramregion_2`、`java_0070_bindingcontextidentitytest_librarymacrosandevalkeepbindingmetadataacrossphases_1`、`java_1322_syntaxbodytest_spliceddefinitionssharethecompletebodyregionandinitializeinorder_1`。

### PBI-001

宏模式在此引入新绑定，重复变量应按名称及引入mark链识别，不能沿用旧词法替换后的自由引用地址。Rust的Datum::as_symbol对Identifier返回独立卫生键，两套pattern收集器用该键建立维度域并拒绝重复，列表、向量及嵌套使用相同路径。反例将同名同mark对象置于不同旧词法上下文仍须拒绝，正例同名异mark保持独立；重复限制不施加到可多次出现的下划线或字面量列表。

关联Rust测试：`java_1057_patternbindingidentitytest_duplicatepatternvariablesarerejectedacrosslexicalsyntaxsubstitutions_1`、`java_1058_patternbindingidentitytest_duplicatepatternvariablesarerejectedacrosslexicalsyntaxsubstitutions_2`、`java_1067_patternbindingidentitytest_samenamedvariableswithdifferentmarksremainindependent_1`。

### PBI-002

Identifier把卫生key与解析到的IdentifierBinding分别存储，模式及bound比较使用名称和完整引入链，free比较继续查询实际运行或宏绑定。单元测试直接构造同key不同Runtime/Unbound对象验证绑定身份变化不改变bound键，并区分不同名字、不同mark及链深度。公开宏正例补充别名和嵌套模式，不能为了修复重复检查把两种比较合成同一规则或丢失上下文中的词法绑定。

关联Rust测试：`unit::compiler::tests::binding_keys_ignore_resolution_but_retain_every_introduction_component`、`java_1067_patternbindingidentitytest_samenamedvariableswithdifferentmarksremainindependent_1`、`java_1068_patternbindingidentitytest_aliasbindingsandnestedpatternskeeptheirowndepths_1`。

### PBI-003

收集模式、维度登记、模板变量查找和渲染捕获使用同一卫生键，所以同名同mark但旧解析上下文不同的模板引用仍替换为输入对象。直接syntax-rules、表达式产生的rules、syntax-case及with-syntax的迁移正例都逐值检查返回42，嵌套重复保持结构与空维度。引用携带原使用处语法上下文，不因查找不到旧自由地址而输出字面x，也不把输入任意重新引入为定义处标识符。

关联Rust测试：`java_1059_patternbindingidentitytest_patternbindingscaptureequivalenttemplatereferencesineverytransformerpath_1`、`java_1060_patternbindingidentitytest_patternbindingscaptureequivalenttemplatereferencesineverytransformerpath_2`、`java_1061_patternbindingidentitytest_repeatedequivalentreferencesretainemptyandnesteddimensions_1`。

### PBI-004

模式变量和变量/关键字共享名字空间，但只能在syntax模板中作为模式捕获使用。pattern_binding按最近词法区域顺序搜索，内层普通变量或局部宏可以先遮蔽模式变量；在走到更外层旧宏前必须先认出当前模式域。独立正例内层变量7和宏8及模板标识符保持，反例将等价模式引用当普通表达式时syntax拒绝，不能错误回退到原有宏的值或代码。

关联Rust测试：`java_1063_patternbindingidentitytest_ordinaryandsyntaxbindingscanshadowthepatternregion_1`、`java_1064_patternbindingidentitytest_ordinaryandsyntaxbindingscanshadowthepatternregion_2`、`java_1065_patternbindingidentitytest_equivalentpatternreferencescannotbeusedasordinaryvariables_1`、`java_1066_patternbindingidentitytest_equivalentpatternreferencescannotbeusedasordinaryvariables_2`。

### PBI-005

同一卫生模式变量只保留一个绑定及其维度，模板引用不得因旧词法替换差异重新分配维度；两套收集/查找/重复计数沿用同一键。公开预期包含空列表、向量及嵌套重复的空内维度和别名深度，负例同一变量在不同重复深度再次声明仍拒绝。模板静态维度不足及无控制变量由定义期验证，捕获长度不等由使用期验证，二者不通过空重复而失效。

关联Rust测试：`java_1061_patternbindingidentitytest_repeatedequivalentreferencesretainemptyandnesteddimensions_1`、`java_1062_patternbindingidentitytest_repeatedequivalentreferencesretainemptyandnesteddimensions_2`、`java_1068_patternbindingidentitytest_aliasbindingsandnestedpatternskeeptheirowndepths_1`、`java_macro_validation::unused_rule_templates_are_checked_in_direct_and_procedural_transformers`。

### PT-01

file-options由同一枚举universe构造不可变集合，文件入口核对该universe的完整三个名字再读取选项位。OsFileSystem按no-create/no-fail决定创建与排他，按no-truncate决定截断；输入方向不创建缺失文件。独立表驱动遍历八选项与存在/缺失两状态，并在内存和真实临时目录执行，错误参数在open副作用前拒绝。宿主VFS仍须履行FileOptions合同，不能仅由VM参数验证推断任意第三方实现正确。

关联Rust测试：`java_files::all_output_options`、`java_files::input_options`、`java_files::exclusive_output`、`java_files::validate_before_side_effects`。

### PT-02

buffer-mode语法只接受none/line/block名字，buffer-mode?是单参总谓词；文件open在副作用前验证模式，输出查询返回端口保存的配置。标准binary端口与current文本端口分别创建，输入输出方向保持。迁移核对标准端口类别及默认模式、文件block转码输出、none双向读写和非法模式无截断；此模式元数据不意味着当前无缓冲VFS适配器具有硬实时或物理落盘保证。

关联Rust测试：`java_1079_portcontracttest_standardandcurrentportshavetherequiredkindsandmodes_1`、`java_files::unicode_transcoding`、`java_files::duplex_positions`、`java_files::validate_before_side_effects`。

### PT-03

EOF用VM专有对象表示，与空串、空字节向量和精确0区分。n=0返回空结果或写入0，正数请求且无数据才返回EOF；部分读取返回已有前缀。内存游标到尾后重复EOF不前进，自定义回调0表示EOF事件，后续是否再次调用依冻结策略。some允许任意正分块，本实现取1字节，测试按拼接内容和最终EOF判断，不能强制与JVM完全相同的分块长度。

关联Rust测试：`java_1078_portcontracttest_eofandnoprogressreadsreturnthespecifieddistinctresults_1`、`java_boundary_models::output_slices_and_partial_input_counts_match_independent_ranges`、`java_1101_porttest_stringbuffersandlineshandleemptyandpartialreads_1`。

### PT-04

close先置closed并store后才调用自定义close，因此处理器异常、返回多值或重入也不会再次关闭。重复关闭原方向端口返回未指定；input/output及文本/二进制类别查询不以closed为否，实际I/O统一check拒绝。port?/方向谓词对非端口为假，文本/二进制查询按要求接受端口域。迁移同时核对关闭后类别与读写失败，提取输出缓冲的关闭后例外由PT-15单独记录。

关联Rust测试：`java_1071_portcontracttest_identityanddirectionpredicatesacceptclosedportsandarbitraryobjects_1`、`java_0223_customporttest_closerunsonceevenwhenthehandlerfailsandacceptsmultiplevalues_1`、`java_0224_customporttest_closerunsonceevenwhenthehandlerfailsandacceptsmultiplevalues_2`、`java_1072_portcontracttest_nonportsandwrongkindsarerejectedbyallreadwritefamilies_1`。

### PT-05

两个位置能力查询分别检查get/set回调是否存在；普通内存端口可定位，标准流和转码包装按实现政策不可定位。自定义文本位置使用带owner、cookie及ahead的私有对象，不强制整数；二进制位置须精确非负，文件使用有界64位位置。测试检查不可用操作assertion、跨端口cookie及大位置失败后旧位置保留。能力存在不保证每一个用户提供的位置都有效，非法可定位位置的i/o条件另保留。

关联Rust测试：`java_1087_porttest_stringportscountscalarsandlookaheaddoesnotconsume_1`、`java_0215_customporttest_textualpositioncookiespreservelookaheadandareopaque_1`、`java_0216_customporttest_textualpositioncookiespreservelookaheadandareopaque_2`、`java_files::long_positions`、`java_1073_portcontracttest_nonportsandwrongkindsarerejectedbyallreadwritefamilies_2`。

### PT-06

call-with-port用call-with-values捕获proc返回整束结果，正常返回路径close后apply values恢复零/一/多值；它没有用dynamic-wind无条件关闭，所以续延逃逸或异常不会在该包装层强制关闭。迁移逐一检查值数和保存端口后续可用性，文件版本同样核对多值及逃逸。VM整个求值会话的资源回收是宿主生命周期边界，与Scheme动态范围内的正常返回关闭规则分别处理。

关联Rust测试：`java_1077_portcontracttest_callwithportkeepszeromanyvaluesandclosesonlyonnormalreturn_1`、`java_1125_porttest_callwithportpreservesmultiplevaluesandclosesonlyonnormalreturn_1`、`java_1127_porttest_callwithportpreservesmultiplevaluesandclosesonlyonnormalreturn_3`、`java_files::callback_values_and_escape`、`cli::packaged::java_packaged_03`。

### PT-07

transcode先验证开放binary端口及transcoder，建立文本包装后将旧句柄标closed；自定义或宿主流克隆内部backing以转移处理器所有权，内存保留内部原数据引用。外部旧句柄不能再I/O，但重复close因closed短路不会破坏新包装；原提取过程仍读原输出缓冲。测试核对先读一字节后移交、转码多次写入、关闭文本及提取字节顺序，文件路径另核对底层句柄继续可用。

关联Rust测试：`java_1123_porttest_transcodingtransfersbinaryownershipbutpreservesoutputextraction_1`、`java_1124_porttest_transcodingtransfersbinaryownershipbutpreservesoutputextraction_2`、`java_files::transfer_ownership`。

### PT-08

六构造器都先要求字符串id，按方向要求read/write为过程，get/set/close可为过程或#f，初始化不执行任何回调。实际read/write返回必须单值且计数为请求范围内精确整数，get-position二进制结果此时才校验非负。表驱动反例遍历每一槽、arity和坏范围并计回调次数为零；延迟验证用例确认错误返回只有实际调用时才抛出，不能在构造时试运行用户代码来检查。

关联Rust测试：`java_0211_customporttest_allsixconstructorscheckargumentswithoutcallingcallbacks_1`、`java_0212_customporttest_allsixconstructorscheckargumentswithoutcallingcallbacks_2`、`java_boundary_models::every_port_arity_and_custom_callback_slot_is_checked_before_io`、`java_0218_customporttest_callbacksvalidatecountsandpositiononlywhenrequested_1`、`java_1085_portrangecontracttest_invalidrangesneverinvokecustomcallbacks_1`。

### PT-09

普通内存预读不增加position；自定义输入可能已物理拉取，binary port-position从宿主位置减去缓冲未消费字节，文本则用opaque cookie同时保存ahead。set恢复文本cookie的ahead或清空普通位置缓冲，并检查owner。迁移反复lookahead、读取、取位置、seek及再读核对不丢失或重放，Unicode位置按标量。宿主物理游标与逻辑可观察位置分别处理，不能把前瞻已经执行回调误说成没有任何宿主副作用。

关联Rust测试：`java_1087_porttest_stringportscountscalarsandlookaheaddoesnotconsume_1`、`java_1088_porttest_stringportscountscalarsandlookaheaddoesnotconsume_2`、`java_0214_customporttest_binarylookaheadpositionsandseekdonotlosebufferedbytes_1`、`java_0215_customporttest_textualpositioncookiespreservelookaheadandareopaque_1`。

### PT-10

请求数量使用非负精确整数。读入已有缓冲区时先核对可变性和起始位置，再按剩余空间校验数量；校验失败时输入位置与目标数据保持原值。返回新缓冲区时，数量可以超过 1048576，首次 EOF 返回已有字节，实际结果超限时保留下一个字节并报告 restriction。

关联Rust测试：`java_1083_portrangecontracttest_invalidbinaryreadslicespreserveinputandtarget_1`、`java_1086_portrangecontracttest_oversizedcountsreturnavailabledataoreof_1`、`java_boundary_models::output_slices_and_partial_input_counts_match_independent_ranges`、`cli::packaged::java_packaged_03`。

### PT-11

get-bytevector-some本实现至少读一个字节再返回新可变bytevector，get-bytevector-all持续读到EOF后拼接已有块，开始已EOF才返回EOF对象。result_data重新分配结果，返回结果变更不改变后续输入。测试核对some/尾段/all/重复EOF及部分缓冲，按拼接内容而非固定块长判断；custom join按预算合并并保留原顺序，合法受限大流仍可能因明确配额失败，不能称无界读取。

关联Rust测试：`java_1078_portcontracttest_eofandnoprogressreadsreturnthespecifieddistinctresults_1`、`java_1099_porttest_bytevectorportsreadwriteslicesandpartialbuffers_1`、`java_1100_porttest_bytevectorportsreadwriteslicesandpartialbuffers_2`。

### PT-12

文本存储使用u32标量及Vec<char>，n与目标start/count按字符位置计算，补充平面字符不拆成两个UTF16单元。零count返回空串或0，部分EOF返回已有字符，get-line去掉单个已归一化LF，空行与EOF不同。反例检查错误范围在回调与目标变更前拒绝，独立range模型核对每个起点和长度，custom路径逐块填目标且保持原偏移；解码错误可能在有效前缀之后出现，其条件与恢复另由TC专项约束。

关联Rust测试：`java_boundary_models::output_slices_and_partial_input_counts_match_independent_ranges`、`java_1084_portrangecontracttest_invalidtextreadslicespreserveinputandtarget_1`、`java_1101_porttest_stringbuffersandlineshandleemptyandpartialreads_1`、`java_1102_porttest_stringbuffersandlineshandleemptyandpartialreads_2`、`java_0213_customporttest_textualreadlookaheadandslicesuseunicodescalars_1`。

### PT-13

内存get-datum通过read_one返回已消费UTF8字节，再转换为端口标量偏移；宿主与回调端口走共享增量Scheme Reader，与字符读共享同一流及ahead。语法错误由io_failure组合实际端口、i/o-read及lexical条件，字符解码错误仍是i/o-decoding而非伪造词法错误。迁移混合read/get-char核对恰一datum，非法列表和token可在VM内guard捕获；Reader全部位置与token预算的专项证据不由本条少量例子替代。

关联Rust测试：`java_1089_porttest_datumreadsconsumeexactlyonedatumandsharecharacterposition_1`、`java_1090_porttest_datumreadsconsumeexactlyonedatumandsharecharacterposition_2`、`java_1094_porttest_malformeddatumraiseslexicalconditionwithinthevm_1`、`java_1095_porttest_malformeddatumraiseslexicalconditionwithinthevm_2`、`java_1096_porttest_malformeddatumraiseslexicalconditionwithinthevm_3`。

### PT-14

文件包装先完成选项、buffer mode、transcoder及回调域验证才open，避免参数错误先截断文件；缺省输出排他创建，八选项按标准表处理。二进制文件端口以custom处理器包装宿主FileHandle，文本输出再共享转码器，双向端口共用物理位置。测试在内存和真实文件两适配器验证已存内容不变、UTF16原字节、写后seek与读回；session结束回收句柄是宿主边界，不推断所有文件持久化及掉电恢复已经验证。

关联Rust测试：`java_files::exclusive_output`、`java_files::all_output_options`、`java_files::validate_before_side_effects`、`java_files::unicode_transcoding`、`java_files::duplex_positions`。

### PT-15

输出构造器返回端口及捕获原缓冲的零参提取过程；extract通过result_data建立新可变对象，再清空数据并将position归零，允许端口已closed。文本转码器的提取捕获binary原端口，移交后仍能获取正确编码字节。call-with-string/bytevector-output-port仅取生成输出而忽略proc的值束，普通call-with-port另保留值束。迁移检查重复提取、修改提取结果、再次写入及关闭后提取，不能复用原内部可变缓冲。

关联Rust测试：`java_1075_portcontracttest_extractionreturnsfreshmutableobjectsandresetstheport_1`、`java_1076_portcontracttest_extractionreturnsfreshmutableobjectsandresetstheport_2`、`java_1097_porttest_extractionclearscontentsandresetspositionincludingafterclose_1`、`java_1098_porttest_extractionclearscontentsandresetspositionincludingafterclose_2`、`java_1126_porttest_callwithportpreservesmultiplevaluesandclosesonlyonnormalreturn_2`。

### PT-16

put-u8先经Number::as_index(255)验证精确整数及闭区间，再创建单元素data并进入write_data。负值、256、0.0、非数及超大精确整数都必须在输出前产生assertion，不以as u8截断合法化。迁移覆盖普通和回调输出、保存前后字节以及调用次数，打包CLI另确认异常可捕获；宿主写入失败属于i/o或宿主错误，不能混入字符/整数参数域错误。

关联Rust测试：`java_1080_portrangecontracttest_allinvalidoctetsraiseanassertionwithoutwriting_1`、`java_1085_portrangecontracttest_invalidrangesneverinvokecustomcallbacks_1`、`cli::packaged::java_packaged_03`。

### PT-17

put-bytevector接受port/bv、增加start、增加count三种形状，缺省count为len-start；所有域及start/count边界在write_data之前验证。独立range模型遍历全小范围组合，非法巨大和非精确索引不产生输出，自定义partial write按实际返回n推进start且顺序不变。返回0按冻结策略继续并由指令或资源预算防止无限独占，不将其无条件转为EOF；取消与实际调度时延仍由资源专项验收。

关联Rust测试：`java_boundary_models::output_slices_and_partial_input_counts_match_independent_ranges`、`java_1081_portrangecontracttest_invalidbinarywriteslicesarerejectedbeforeoutput_1`、`java_1099_porttest_bytevectorportsreadwriteslicesandpartialbuffers_1`、`java_0222_customporttest_customoutputhandleszeroprogressandretainsthesliceorder_1`。

### PT-18

put-string三形状使用字符标量切片，count表示长度而非结束索引；put-char要求真实Character，put-datum先产生外部表示后通过同一文本写路径。自定义write按start与剩余count处理部分进展，补充平面不会拆成UTF16片段。正例核对混合文本切片、datum writer和line reader组合，负例确保坏起点/长度和错误方向先于任何回调，源字符串对象可不可变不影响只读输出。

关联Rust测试：`java_boundary_models::output_slices_and_partial_input_counts_match_independent_ranges`、`java_1082_portrangecontracttest_invalidtextwriteslicesarerejectedbeforeoutput_1`、`java_0222_customporttest_customoutputhandleszeroprogressandretainsthesliceorder_1`、`java_0236_customporttest_dualdirectionportscomposewithdatumwriterandlinereader_1`、`unit::vm::printer::tests::dynamic_nesting_is_independent_of_source_depth_and_host_output_limit`、`unit::vm::printer::tests::unicode_limit_counts_utf16_and_retains_catchable_size_errors`、`unit::vm::printer::tests::unprintable_values_keep_typed_results_and_failed_prints_leave_ports_unchanged`。

### PT-19

双向custom端口是同一Port对象同时设置input/output并保存两个处理器，不创建两个独立逻辑位置；文件双向处理器共用FileHandle。迁移以lookahead、read、write、seek和read串联核对共享位置及实际文件字节，文本版本组合datum输出与行读取。close先提交closed再调用一次close处理器，异常及多值也不重复关闭；buffered ahead与宿主写后状态通过token规则约束，不能据此推断多线程同时访问合法。

关联Rust测试：`java_files::duplex_positions`、`java_0236_customporttest_dualdirectionportscomposewithdatumwriterandlinereader_1`、`java_0223_customporttest_closerunsonceevenwhenthehandlerfailsandacceptsmultiplevalues_1`、`java_0224_customporttest_closerunsonceevenwhenthehandlerfailsandacceptsmultiplevalues_2`。

### PT-20

with-input/output-from/to-file使用dynamic-wind设置与恢复先前current端口，因此正常返回、异常和续延逃逸都恢复外层，重入保存续延时重新安装同一有效动态端口。call-with-file则正常返回关闭并保留结果束，逃逸不强制关闭，与call-with-port一致。迁移验证嵌套输入顺序、异常后eq?、逃逸及重入后续读取、输出重定向后宿主输出和文件内容；包装先检查过程避免错误调用创建文件。

关联Rust测试：`java_files::default_ports_restore`、`java_files::output_redirection`、`java_files::callback_values_and_escape`、`java_files::reenter_escaped_extent`、`java_boundary_models::every_port_arity_and_custom_callback_slot_is_checked_before_io`。

### R5M-01

两个旧名通过绑定canonical映射及共同primitive分支复用exact/inexact，恰一实参且必须number；Number::converted对复数递归处理两分量，精确化由二进制浮点精确有理表示产生。正例验证3/2+5/4i往返、幂等、无穷非精确化和别名身份；非数及arity反例保持assertion。标准要求转换语义一致，绑定eq?相等另作为当前VM合同，不能推广为所有标准实现必须采用相同对象。

关联Rust测试：`java_1180_r5rscompatibilitycontracttest_conversionaliasespreserveidentitycomplexcomponentsandidempotence_1`、`java_1182_r5rscompatibilitycontracttest_conversionaliasespreserveidentitycomplexcomponentsandidempotence_3`、`java_1192_r5rscompatibilitycontracttest_everycompatibilityprocedureanddelaychecksitscallshape_1`。

### R5M-02

quotient/remainder/modulo要求两个整数对象且除数非零；有限、无小数部分的非精确对象先准确转BigInt，其余由as_integer校验，零除数统一assertion。10^400量级精确输入用整数路径计算而不先转换double，结果保持精确；2240组模型同时核对精确/非精确结果类型。零含-0.0、分数、无穷、NaN和非数由18组反例拒绝；非精确结果超有限范围使用已公开restriction策略，并非宣称无资源上限任意精度。

关联Rust测试：`java_r5rs_model::signed_division_matches_all_2240_integer_oracle_rows_and_number_types`、`java_1177_r5rscompatibilitycontracttest_exactdivisionkeepspracticallyunboundedintegersinsteadofpassingthroughdouble_1`、`java_1181_r5rscompatibilitycontracttest_conversionaliasespreserveidentitycomplexcomponentsandidempotence_2`、`java_1178_r5rscompatibilitycontracttest_outofrangeinexactintegerresultsusetheexplicitrestrictionpolicy_1`。

### R5M-03

BigInt除法按趋零计算quotient，余数x%y随被除数；modulo在余数非零且与除数异号时加y，保持n1=n2*q+r对应规范定义。独立i32模型枚举n=-17..17、d=-8..8且非零、四种精确组合共2240行，逐个比较三结果及非精确二进制位，不借用被测Scheme过程决定预期。超大精确输入另核对商10^200-3和余22，有限非精确边界另有1023次幂场景。

关联Rust测试：`java_r5rs_model::signed_division_matches_all_2240_integer_oracle_rows_and_number_types`、`java_1177_r5rscompatibilitycontracttest_exactdivisionkeepspracticallyunboundedintegersinsteadofpassingthroughdouble_1`、`java_1179_r5rscompatibilitycontracttest_outofrangeinexactintegerresultsusetheexplicitrestrictionpolicy_2`。

### R5M-04

官方兼容库delay为单表达式语法，编译器用core_form(lambda)与私有%make-promise构造词法闭包，不解析用户同名lambda或私有过程。测试证明创建时不求值、强制后同一对象身份、shadow及prefix重命名不捕获；空实参、多实参和点尾由eval报syntax。官方明确表达式多值效果未指定，本实现force的let要求单值只作为公开策略，不扩成R6RS必需条件。

关联Rust测试：`java_0791_lazypromisetest_delaydefersevaluationandmemoizesthevalueandobjectidentity_1`、`java_0792_lazypromisetest_delaydefersevaluationandmemoizesthevalueandobjectidentity_2`、`java_1190_r5rscompatibilitycontracttest_delayishygienicunderrenamingandshadowswithoutcapturinglambdaorprivatenames_1`、`java_1191_r5rscompatibilitycontracttest_delayishygienicunderrenamingandshadowswithoutcapturinglambdaorprivatenames_2`、`java_1193_r5rscompatibilitycontracttest_everycompatibilityprocedureanddelaychecksitscallshape_2`。

### R5M-05

force在同VM调用thunk，使用强制时的动态处理器；%promise-commit读取当前已完成值并优先保留，写入后清空thunk，因此递归force和续延重入不能覆盖首次完成值。测试逐一观察count、对象eq?、当前raise-continuable handler返回42、逃逸后重试以及原7不能被99覆盖；未完成异常没有缓存。arity与promise对象域另有反例，未把函数形式的示例实现要求成promise必须是procedure。

关联Rust测试：`java_0791_lazypromisetest_delaydefersevaluationandmemoizesthevalueandobjectidentity_1`、`java_0794_lazypromisetest_recursiveforcingusesthefirstcompletedvalue_1`、`java_0795_lazypromisetest_recursiveforcingusesthefirstcompletedvalue_2`、`java_0796_lazypromisetest_failuresdonotcacheavalueandcanberetried_1`、`java_0797_lazypromisetest_reenteringthethunkcontinuationcannotoverwritethememoizedvalue_1`、`java_1183_r5rscompatibilitycontracttest_promiseforcingusescurrentdynamichandlersandcachesonlythecompletedvalue_1`、`java_1184_r5rscompatibilitycontracttest_promiseforcingusescurrentdynamichandlersandcachesonlythecompletedvalue_2`、`java_1192_r5rscompatibilitycontracttest_everycompatibilityprocedureanddelaychecksitscallshape_1`。

### R5M-06

null-environment与scheme-report-environment共享恰一实参检查，再经Number::as_integer要求精确整数并与5比较；不把可转整数的5.0当精确整数。反例包含4/6/5.0/5/2/布尔/符号/非实复数及0或2实参；正例#e5.0按Reader正规化为精确5并可求值42。该版本参数限定来自官方must，和本实现可用库范围、资源上限分开记录。

关联Rust测试：`java_1187_r5rscompatibilitycontracttest_bothenvironmentconstructorsrequireexactlyfiveandrejectwrongarity_1`、`java_1188_r5rscompatibilitycontracttest_bothenvironmentconstructorsrequireexactlyfiveandrejectwrongarity_2`、`java_1189_r5rscompatibilitycontracttest_bothenvironmentconstructorsrequireexactlyfiveandrejectwrongarity_3`。

### R5M-07

null环境从R6RS导入映射筛选26个R5RS语法关键词，保留binding的canonical和syntax身份。独立单元测试逐名比较完整集合并与rnrs base的else/=>/.../_身份对照，阶段可用性不混作绑定身份。运行正例覆盖lambda、letrec-syntax和模式省略号，反例证明car等过程未泄漏；这不是只检查名字存在，亦未为null环境额外引入letrec*或syntax-case。

关联Rust测试：`unit::evaluation::tests::report_environment_keywords_match_exact_r6rs_bindings_and_exclusions`、`java_1186_r5rscompatibilitycontracttest_environmentkeywordsarethesamer6rsbindingsandauxiliaryliterals_6`、`java_0419_evaltest_nullenvironmentcontainssyntaxbutnoprocedures_1`、`java_0420_evaltest_nullenvironmentcontainssyntaxbutnoprocedures_2`、`java_0421_evaltest_nullenvironmentcontainssyntaxbutnoprocedures_3`。

### R5M-08

report环境合并R6RS对应库后按明确的R5RS过程及26语法列表筛选，组合car/cdr只允许2至4层a/d。完整单元比较辅助literal身份，并明确排除load、interaction-environment、transcript-on/off、char-ready?以及新增raise/environment/letrec*/syntax-case/call/cc。运行测试验证quotient、delay、cond=>、case及可变对象，环境绑定本身仍只读；未将R5RS旧版过程语义替换当前R6RS对应过程。

关联Rust测试：`unit::evaluation::tests::report_environment_keywords_match_exact_r6rs_bindings_and_exclusions`、`java_1185_r5rscompatibilitycontracttest_environmentkeywordsarethesamer6rsbindingsandauxiliaryliterals_5`、`java_0422_evaltest_reportenvironmentcontainscompatibilityproceduresanddelay_1`、`java_0423_evaltest_reportenvironmentcontainscompatibilityproceduresanddelay_2`、`java_0424_evaltest_reportenvironmentdoesnotexposeneworremovedinterfaces_1`、`java_1018_mutableobjectcontracttest_explicitlibraryrenamingandthereportenvironmentretainmutationsemantics_3`。

### R5M-09

set-car!/set-cdr!各要求两个实参，从原pair取出两字段及可变位后只替换目标字段，再以原Value标识更新同一heap slot，因此别名观察同一存储位置。测试覆盖点尾、保留另一字段、两个官方循环equal?场景及report环境调用；非法pair和arity为assertion。任意obj可成为新字段，不强求cdr为有限正规列表，返回值未指定而非固定Scheme值。

关联Rust测试：`java_1010_mutableobjectcontracttest_pairmutatorspreservealiasesandsupportbothofficialcyclicexamples_1`、`java_1011_mutableobjectcontracttest_pairmutatorspreservealiasesandsupportbothofficialcyclicexamples_2`、`java_1015_mutableobjectcontracttest_invalidmutatordomainsaritiesandimmutableobjectchecksareconsistent_1`、`java_1016_mutableobjectcontracttest_explicitlibraryrenamingandthereportenvironmentretainmutationsemantics_1`。

### R5M-10

标准对不可变pair修改使用should建议，本实现公开采纳拒绝策略。编译文字pair的可变位为false，两个修改入口均在heap replace前调用mutable，产生Assertion错误；原19组测试含quoted pair的set-car!及set-cdr!反例且guard严格检查assertion。cons/list构造可变pair的正例同时保留，不能因采纳建议而禁用全部pair修改，也不宣称建议等于规范无条件must。

关联Rust测试：`java_1015_mutableobjectcontracttest_invalidmutatordomainsaritiesandimmutableobjectchecksareconsistent_1`、`java_1010_mutableobjectcontracttest_pairmutatorspreservealiasesandsupportbothofficialcyclicexamples_1`。

### R5M-11

字符串以Vec<char>保存Unicode标量，string-set!以精确合法索引定位单槽并替换字符；copy和substring建立新的字符数组。补充平面正例确认替换后长度仍为3、拷贝仍保留128512且子串独立可写；反例覆盖负下标、长度边界、0.0、不为字符及arity。独立边界模型另检查巨大精确索引仍为assertion而非数值restriction，参数域验证与资源耗尽策略分开。

关联Rust测试：`java_1012_mutableobjectcontracttest_stringmutationusesscalarindicesandcopiesdonotsharecharacterslots_1`、`java_1015_mutableobjectcontracttest_invalidmutatordomainsaritiesandimmutableobjectchecksareconsistent_1`、`java_boundary_models::huge_indices_and_immutable_symbol_storage_keep_assertion_domains`。

### R5M-12

string-fill!检查恰两个参数、可变字符串和字符后逐个替换标量，最终更新原存储slot；每字符工作量计费不改变字符串标量长度。测试将三字符字符串填成补充平面字符，确认所有元素相同；可变空串填充正常结束，前缀导入仍是同一过程语义。非字符、错误arity和非字符串均由guard确认assertion；标准没有要求对无元素的可变空串制造修改异常。

关联Rust测试：`java_1013_mutableobjectcontracttest_stringmutationusesscalarindicesandcopiesdonotsharecharacterslots_2`、`java_1017_mutableobjectcontracttest_explicitlibraryrenamingandthereportenvironmentretainmutationsemantics_2`、`java_1015_mutableobjectcontracttest_invalidmutatordomainsaritiesandimmutableobjectchecksareconsistent_1`。

### R5M-13

标准建议不可变字符串传入string-set!引发异常，本实现对set!及fill!一致先检查可变位并产生Assertion。原反例同时验证字符串文字的两种修改及symbol->string所得非空名称不能写；正例先string-copy再修改为bonstant，同时原symbol与名称保留constant，防止把字符串不可变性扩散到新拷贝。该记录只裁定采纳的建议和实际路径，临时克隆分配失败另属于OOM验收。

关联Rust测试：`java_1015_mutableobjectcontracttest_invalidmutatordomainsaritiesandimmutableobjectchecksareconsistent_1`、`java_1014_mutableobjectcontracttest_symbolnamesareimmutableandexplicitcopiesremainmutable_3`。

### R5M-14

symbol->string要求一个symbol参数，将Arc符号名逐标量复制到Object::String并明确设置mutable=false；这是名字结果必须不可变的标准要求，不只是文字修改should建议。宿主层独立检查constant、空名及带补充平面字符的三种结果均为String且不可变，Scheme guard另验证非空名称修改失败。显式copy可写且不改变原符号，防止通过宿主拷贝或字符槽别名破坏符号身份。

关联Rust测试：`java_boundary_models::huge_indices_and_immutable_symbol_storage_keep_assertion_domains`、`java_1014_mutableobjectcontracttest_symbolnamesareimmutableandexplicitcopiesremainmutable_3`、`java_1015_mutableobjectcontracttest_invalidmutatordomainsaritiesandimmutableobjectchecksareconsistent_1`。

### REC-001

record_form的默认maker/predicate/accessor/mutator统一从type_name调用contextual_name，按原identifier的introduction group复用或生成新key，而不是从field的调用处上下文推导。两个宏引擎分别验证被捕获type与被捕获field的四种组合、外层同名setter遮蔽、重复展开及导入重命名后eval。库导出记录的rtd/rcd引用作为record元数据保留，不把生成名称当作全局字符串别名。

关联Rust测试：`java_1195_recordcontracttest_implicitnameskeepmacrointroductionmarksandavoidoutervariables_1`、`java_1196_recordcontracttest_implicitmutablenameskeeptherecordcontextinbothmacroengines_1`、`java_alignment_contracts::mixed_context_mutable_record_names_follow_type_not_field`、`java_1201_recordcontracttest_importedrecordmacrosretainimplicitnamesacrossrenamingandeval_1`。

### REC-002

record_form记录protocol子句是否显式出现；出现时在构造描述符之前包裹%record-require-protocol，所以#f不再被误当成省略子句的默认值。基类、parent、parent-rtd三种显式#f及其他非过程被拒绝，省略子句的默认构造另有合法正例。验证发生在运行期表达式求值之后，表达式仍只求值一次，不通过编译期常量特判收窄合法过程表达式。

关联Rust测试：`java_1202_recordcontracttest_explicitsyntacticprotocolsmustbeproceduresincludingfalse_1`、`java_1203_recordcontracttest_explicitsyntacticprotocolsmustbeproceduresincludingfalse_2`、`java_1204_recordcontracttest_explicitsyntacticprotocolsmustbeproceduresincludingfalse_3`、`java_1205_recordcontracttest_explicitsyntacticprotocolsmustbeproceduresincludingfalse_4`。

### REC-003

parent-rtd必须恰好两个表达式且不能与parent并存，分别以%record-require-rtd与%record-require-cd校验实际值；make_rcd再核对构造描述符rtd与实际父类型一致。#f/#f、有效rtd配#f和不匹配父构造三条反例拒绝，合法父子例分别读取41/42。这里语法接口两表达式均不可省略，不能复用过程接口以#f自动推导父构造描述符的策略。

关联Rust测试：`java_1206_recordcontracttest_parentrtdclauserequiresbothdescriptorsandmatchingtypes_1`、`java_1207_recordcontracttest_parentrtdclauserequiresbothdescriptorsandmatchingtypes_2`、`java_1208_recordcontracttest_parentrtdclauserequiresbothdescriptorsandmatchingtypes_3`、`java_1209_recordcontracttest_parentrtdclauserequiresbothdescriptorsandmatchingtypes_4`。

### REC-004

RecordSetup先求type_expression再求constructor_expression，各结果初始化到私有槽，maker仅取已建立的record-constructor。协议表达式及父rtd/cd表达式在初始化时求值一次；协议过程在生成constructor时调用，之后每次实例调用只执行返回的constructor。独立events结果只包含一次cd/expression/protocol/rtd，返回的constructor还可引用随后初始化的u?绑定，不能误把全部生成绑定排除在普通递归定义区域之外。

关联Rust测试：`java_1210_recordcontracttest_syntacticexpressionsrunonceandprotocolscanrefertoothergeneratedbindings_1`、`java_1231_recordtest_customprotocolchainstransformargumentsateverylevel_1`。

### REC-005

生成名称携带contextual key，body定义扫描使用该身份检查重复，内部rtd/rcd使用fresh私有槽，独立宏展开的同文本名字不相等。嵌套引入和重复展开的实例只被本次predicate接受，显式contextual名字与默认生成名字匹配。重复fields/parent等子句及非法辅助语法另行拒绝；测试覆盖有限引入组合，不把这些正例推导为全部宏身份图或跨会话缓存已穷举。

关联Rust测试：`java_1197_recordcontracttest_nestedintroductionsandrepeatedexpansionskeepindependentrecords_1`、`java_1198_recordcontracttest_implicitnamesmatchexplicitcontextualnameswithcapturedtypeandfieldnames_1`、`java_descriptors::record_auxiliaries_reject_independent_use_and_malformed_clauses`。

### REC-006

省略nongenerative时向make-record-type-descriptor传#f，每次执行创建独立类型；匿名nongenerative在展开时产生UID并嵌入编译产物，所以同一声明编译后重复执行共享，而两次独立eval或宏展开不能共享。原fresh在每次编译清零，导致跨eval合并，已改为检查溢出的展开epoch加声明编号；八组独立预期专项和六类直接回归覆盖生成、重复执行、独立eval字段、显式UID及宏展开。该修复仅属Rust，JVM独立UUID身份原本正确，旧失败和原冻结来源均保留。

关联Rust测试：`java_descriptors::anonymous_record_identity_is_scoped_to_each_expansion_not_each_execution`。

### REC-007

UID按符号名查用户registry，复用前比较parent实际身份、sealed、declared_opaque及完整有序字段名/可变性列表，不比较显示name。declared_opaque与继承后的opaque分开，避免在opaque父之下错误接受两个不同声明。兼容重复字段与不同显示名正例、逐组件不兼容反例及opaque父专项分别检查，registry容量和跨执行域身份政策保留在资源与generativity审查中，不由本项推广。

关联Rust测试：`java_1213_recordcontracttest_nongenerativecompatibilitycheckseverycomponentbutignoresdisplayname_1`、`java_1214_recordcontracttest_nongenerativecompatibilitycheckseverycomponentbutignoresdisplayname_2`、`java_1215_recordcontracttest_nongenerativecompatibilitycheckseverycomponentbutignoresdisplayname_3`、`java_1216_recordcontracttest_nongenerativecompatibilitycheckseverycomponentbutignoresdisplayname_4`、`java_alignment_contracts::nongenerative_record_checks_declared_opacity_under_opaque_parent`。

### REC-008

过程接口按字段序号保存name/mutable，不按字段名字建立去重映射，因此同层和继承层同名字段均保留独立存储。make_type以父total确定offset；accessor/mutator只加本级offset。独立布局模型枚举宽度0至3、深度1至4，每个槽写入互异整数再逐槽读取，包含零字段层和重复名称，避免仅以构造器返回值证明布局正确。

关联Rust测试：`java_alignment_contracts::inherited_field_offsets_match_independent_layout_oracle`、`java_1221_recordtest_mutatorsrespecttypeandfieldoffsets_1`。

### REC-009

make-record-type-descriptor检查父描述符的sealed，make_type内部也保留检查，所有语法与过程路径最终不能扩展sealed父。sealed子本身仍能创建实例和读取元数据，sealed与opaque分别保存且不互相隐含。直接扩展sealed描述符得到assertion，固定父子元数据正例表明非sealed父可以有sealed子；错误检查顺序按JVM先布尔参数后sealed父限制再fields，避免在多坏参数时选择不同错误。

关联Rust测试：`java_1230_recordtest_opacityisinheritedbutpredicatesandaccessorsremainusable_3`、`java_0300_descriptorcontracttest_descriptorinspectiondistinguisheslocalinheritedopaqueandsealedmetadata_1`。

### REC-010

make_type将parent.opaque并入实际opaque，保留原声明值用于UID兼容；record?对opaque实例返回假，record-rtd拒绝它。专用predicate沿parent实际身份链检查，accessor/mutator不依赖通用record?，所以已持有描述符仍可读写。正例同时验证隐藏实例、专用谓词与字段读取，反例验证通用检查拒绝，不能因继承透明声明#f而取消opaque父的隐藏政策。

关联Rust测试：`java_1228_recordtest_opacityisinheritedbutpredicatesandaccessorsremainusable_1`、`java_1229_recordtest_opacityisinheritedbutpredicatesandaccessorsremainusable_2`、`java_0301_descriptorcontracttest_generatedrecordoperationscheckarityandtypeswithoutrevealingopaquerecords_1`。

### REC-011

默认构造器使用父total分割完整实参，先调用父base再把本级own字段追加，最终%make-record核对rtd.total。多层父子按照祖先至后代的顺序保存，零字段层分割点不增加；字段offset由父total计算且每个accessor只选择本级k。四种宽度乘四种深度的独立整数布局逐槽读写，另有默认构造器少多字段拒绝，排除只验证总长度而没有检查继承顺序的假阳性。

关联Rust测试：`java_1219_recordtest_defaultconstructorsinitializeinheritedfieldsinorder_1`、`java_1220_recordtest_defaultconstructorsinitializeinheritedfieldsinorder_2`、`java_alignment_contracts::inherited_field_offsets_match_independent_layout_oracle`。

### REC-012

record-constructor用Scheme回调递归建立父子协议，protocol接受n并返回constructor，不在Rust原生栈中执行嵌套解释器；协议与生成构造过程都经同一VM处理多值、异常和continuation。默认#f属于过程描述符合同而显式语法protocol必须procedure。原continuation逃逸、wind清理及多层参数变换正例核对回调控制流，新十三组专项补齐坏描述符、非过程返回的message/who/irritant原身份和未捕获分类，不将原guard拒绝真值代替完整异常观察。

关联Rust测试：`java_1235_recordtest_protocolcallbacksretaincontinuationandexceptionsemantics_1`、`java_1231_recordtest_customprotocolchainstransformargumentsateverylevel_1`、`java_descriptors::record_constructor_checks_descriptor_domain_and_keeps_protocol_result_payload`。

### REC-013

k先要求精确整数及实现支持的非负20位范围，再按t.fields本级长度判断，不允许通过子rtd访问父字段；有效k映射为offset+k。负值及超过20位的值保留range，非精确值保留type，支持范围内超出本级长度则为assertion，后二者都映射成可捕获assertion类但宿主码仍独立核对。二十五组专项和多层独立布局分别约束错误分类与正确槽定位。

关联Rust测试：`java_alignment_contracts::inherited_field_offsets_match_independent_layout_oracle`、`java_descriptors::record_error_domains_indexes_and_validation_order_match_reference`、`java_1218_recordcontracttest_descriptordomainsandindexesalwaysraiseschemeassertions_2`。

### REC-014

展开先登记记录名供后续宏识别，但RecordSetup捕获声明之前的initializer_records；compile_record_setup临时切回该环境编译父及protocol初始化表达式，完成后恢复并登记新rtd/rcd槽。因此自身初始化引用解析到外层同名记录或拒绝，不能看见正在初始化的新记录名；普通生成maker/predicate/accessor仍处于body递归区域。外层sealed与内层字段、无外层自身引用及返回constructor后引用u?分别构成正反对照。

关联Rust测试：`java_1250_recordtest_recordnamesarenotrecursivelyvisibleintheirowninitializers_1`、`java_1251_recordtest_recordnamesarenotrecursivelyvisibleintheirowninitializers_2`、`java_1252_recordtest_recordnamesarenotrecursivelyvisibleintheirowninitializers_3`、`java_1210_recordcontracttest_syntacticexpressionsrunonceandprotocolscanrefertoothergeneratedbindings_1`。

### REC-INSPECT

RecordType分离uid、sealed、declared_opaque与继承opaque，并保存本级fields和实际parent对象；检查过程不以Instance或ConstructorDescriptor代替rtd。固定例对opaque父、sealed子和零字段generative类型逐个核对名字、父身份、UID、全部标志、本级字段及可变性。record?隐藏opaque实例但专用predicate/accessor仍可用；坏描述符、opaque record-rtd和公开arity有独立拒绝路径。

关联Rust测试：`java_0300_descriptorcontracttest_descriptorinspectiondistinguisheslocalinheritedopaqueandsealedmetadata_1`、`java_0301_descriptorcontracttest_generatedrecordoperationscheckarityandtypeswithoutrevealingopaquerecords_1`、`java_0302_descriptorcontracttest_generatedrecordoperationscheckarityandtypeswithoutrevealingopaquerecords_2`。

### REC-METADATA-POLICY

record-type-field-names每次以本级fields名称建立新的可变vector，不共享可修改字段槽；内部符号名可共享但符号不可变。固定测试先修改返回的leaf vector，再分别读取base/leaf/empty字段名及mutable标志，原描述符必须不变。R6RS允许实现选择返回vector可否修改，本项目以JVM的可变独立副本为兼容政策，不把本政策强加于其他Scheme或把复制行为推广到record实例字段载荷。

关联Rust测试：`java_0300_descriptorcontracttest_descriptorinspectiondistinguisheslocalinheritedopaqueandsealedmetadata_1`。

### REC-GENERATED-DOMAINS

生成predicate/accessor固定一参、mutator固定两参，先count再检查实例；predicate对非实例为假，accessor/mutator接受描述符的子类型且不要求实例公开可见。构造器通过Scheme协议调用，最终检查完整字段数；opaque仍可由已知描述符操作。补审发现原guard反例遗漏type/arity/range的宿主区别，新增直接错误码、即时值与每次失败后恢复测试，不能只凭assertion-violation?真值宣称行为完全对齐。

关联Rust测试：`java_0301_descriptorcontracttest_generatedrecordoperationscheckarityandtypeswithoutrevealingopaquerecords_1`、`java_0302_descriptorcontracttest_generatedrecordoperationscheckarityandtypeswithoutrevealingopaquerecords_2`、`java_descriptors::record_native_procedures_report_arity_before_argument_domains`、`java_descriptors::record_error_domains_indexes_and_validation_order_match_reference`。

### RHI-001

保留输入在跨变换器调用时携带反标记，antimark与当前输入标记抵消后仍捕获预期绑定。对应迁移场景明确区分旧绑定和同名当前绑定，避免用来源对象身份替代标记语义。

关联Rust测试：`java_1253_retainedinputhygienetest_savedbindingcapturescurrentinputafterantimarkcancellation_1`。

### RHI-002

保留引用继续使用保存时的词法替换，新输出插入的绑定才覆盖等价当前引用；不能简单删除mark而让调用方同名变量捕获旧引用。两个迁移场景分别验证旧自由引用和新增绑定的相反方向。

关联Rust测试：`java_1255_retainedinputhygienetest_retainedfreereferencekeepsitsearlierlexicalsubstitution_1`、`java_1256_retainedinputhygienetest_newlyinsertedbindingoverridesbothearlierlexicalsubstitutions_1`。

### RHI-003

绑定等价同时比较名称与完整标记链，普通绑定、syntax定义和模式变量都能被保留输入正确捕获；不同宏调用的introduction mark不会合并。三项迁移测试覆盖语法绑定、模式绑定和独立标记身份。

关联Rust测试：`java_1257_retainedinputhygienetest_retainedbindingsalsocapturesyntaxdefinitions_1`、`java_1259_retainedinputhygienetest_retainedbindingsalsocapturepatternvariables_1`、`java_1261_retainedinputhygienetest_distinctintroductionmarksarenevermerged_1`。

### RHI-004

datum->syntax更换标识符名称时保留输入的上下文、替换和后续局部语法状态；后续宏重命名不会退回当前调用位置。迁移覆盖跨名称转换和再次宏转换，比较绑定结果而非只检查语法对象打印。

关联Rust测试：`java_1260_retainedinputhygienetest_retainedcontextsremainavailabletodatumtosyntaxwithanothername_1`、`java_1267_retainedinputhygienetest_alatermacrocanrenamethepreservedcontextwithoutlosingitssubstitutions_1`、`java_1268_retainedinputhygienetest_alatermacrocanrenamethepreservedcontextwithoutlosingitssubstitutions_2`。

### RHI-005

外层宏引入新标记不会破坏保留输入已有标记和自由语法替换；不同transformer调用的输出绑定仍各自卫生。迁移场景覆盖嵌套引入、自由syntax和标记保留，限制记录在当前实现的展开上下文模型内。

关联Rust测试：`java_1261_retainedinputhygienetest_distinctintroductionmarksarenevermerged_1`、`java_1262_retainedinputhygienetest_retainedinputskeepexistingmarkswhentheiroutermacrointroducesthem_1`、`java_1263_retainedinputhygienetest_savedfreesyntaxkeepsitsearliersubstitution_1`。

### SN-01

LEAST和GREATEST固定为-2^60和2^60-1，fixnum?先要求精确整数再检查闭区间；fixnum-width返回61，与宿主指针宽度无关。测试明确核对位宽、两端、两端之外的bignum以及1.0和布尔反例，七个代表整数覆盖正负零谓词。61位是本实现与JVM的共同政策，满足标准至少24位的要求，不表示R6RS只允许这一范围。

关联Rust测试：`unit::specialized_numeric_tests::fixnum_metadata_and_comparisons`。

### SN-02

固定整数入口在计算比较或选择结果之前收集并验证全部实参，避免前一比较已假时跳过后面的坏域。独立调用表与全部安装的fx/fixnum过程集合相等，分别检查每个有限arity边界，并逐参数替换布尔、inexact、rational、complex和越界正负整数；fixnum?作为总谓词单独保留。此表核对公开调用域，不以内部BigInt可表示范围放宽fixnum实参。

关联Rust测试：`unit::specialized_numeric_tests::every_fixnum_call_shape_and_operand`。

### SN-03

运算先用精确BigInt求值，再由bounded对结果检查61位闭区间，越界使用Unsupported并映射为&implementation-restriction；实参类型、零除及非法位索引使用assertion路径。独立模型对600组三元数的加减乘分开判断可表示结果和溢出，公开guard又验证六种合法域溢出含restriction且不含assertion，避免只凭内部错误枚举推断条件层次。

关联Rust测试：`unit::specialized_numeric_tests::fixnum_arithmetic_and_carry_independent_reconstruction`、`unit::specialized_numeric_tests::fixnum_domain_errors_differ_from_unrepresentable_results`。

### SN-04

五种比较对已验证的精确整数相邻窗口逐项判断，保证完整单调关系，重复值在严格和非严格关系中分别处理；五数值谓词直接按零、符号和最低位计算。测试包含三实参升降序、相等与反例、两端负数奇偶和零；min/max对单值保持该整数，并用多值序列核对实际最小最大值。调用表同时检查比较至少两个和min/max至少一个的边界。

关联Rust测试：`unit::specialized_numeric_tests::fixnum_metadata_and_comparisons`、`unit::specialized_numeric_tests::every_fixnum_call_shape_and_operand`。

### SN-05

普通加乘为二元，减法允许单元取负及二元相减；三个carry以精确总和求61位有符号low，再返回(total-low)/2^61的high。独立模型通过(total+2^60)的向下整除构建high并重建low，算法不同于实现的低位掩码，600组三元正负值逐项核对两个返回值及次序。arity由独立调用表验证，carry合法低位截取不被误当普通运算溢出。

关联Rust测试：`unit::specialized_numeric_tests::fixnum_arithmetic_and_carry_independent_reconstruction`、`unit::specialized_numeric_tests::every_fixnum_call_shape_and_operand`。

### SN-06

除模入口先拒绝零除数，用截断除法后按除数符号修正到非负余数；平衡版本在2r>=abs(y)时选择负半区，满足半开余数区间。独立测试对被除数-40至40、非零除数-12至12，用rem_euclid和重建商核对全部六过程、正负除数、平局及双值次序；least/-1的合法域商溢出单独检查为restriction，零除仍assertion。

关联Rust测试：`unit::specialized_numeric_tests::fixnum_division_independent_euclidean_model`、`unit::specialized_numeric_tests::fixnum_domain_errors_differ_from_unrepresentable_results`。

### SN-07

> 本节保留历史冻结版本的解释。当前查询和写入边界见本文开头的 SN-07 勘误。

逻辑运算使用有符号无限二补码，负数bit-count为补码有效一位计数的负值减一，length计算取反后的有效位，零的first-bit-set返回-1。500组随机有符号整数与宿主按位运算独立比较，显式例子覆盖60号符号位写入及清除、负值查询、空字段与域外位保持；字段操作只替换掩码区域并按61位wrap。非法索引和字段顺序另用可捕获assertion检查。

关联Rust测试：`unit::specialized_numeric_tests::fixnum_logic_fields_and_shifts`、`unit::specialized_numeric_tests::fixnum_domain_errors_differ_from_unrepresentable_results`。

### SN-08

> 本节保留历史冻结版本的解释。当前旋转次数的合法范围见本文开头的 SN-08 勘误。

固定宽度旋转先验证start/end索引和非负域宽，再要求非负count严格小于width；因此零宽字段不存在合法旋转次数，不能套用任意精度bitwise旋转的取模及空域直返政策。显式例子核对42的子域旋转结果52及域外位不变；count等于域宽和零宽count=0两项公开guard均要求assertion，其余参数类型和arity由全调用域矩阵覆盖。

关联Rust测试：`unit::specialized_numeric_tests::fixnum_logic_fields_and_shifts`、`unit::specialized_numeric_tests::fixnum_domain_errors_differ_from_unrepresentable_results`。

### SN-09

移位过程在执行前要求次数绝对值小于61，单向过程再拒绝负数；右移使用算术符号扩展，左移不静默wrap而检查最终结果。独立测试遍历-127至127及0至11次数，分别比较左移、右移和带负次数的一般移位；-61、单向负次数及61次右移属于assertion，合法60次左移得到超界正数则为restriction，明确区分域错误和结果不可表示。

关联Rust测试：`unit::specialized_numeric_tests::fixnum_logic_fields_and_shifts`、`unit::specialized_numeric_tests::fixnum_domain_errors_differ_from_unrepresentable_results`。

### SN-10

flonum以Number::Inexact的binary64表示；flonum?单参总谓词，其余专用fl入口先验证所有参数确为Inexact，再执行比较或算术。独立调用表与全部安装名称精确相等，逐个检查有限arity及每个操作数的布尔、精确整数、分数和复数反例；real->flonum与fixnum->flonum的合法域另列，不能把所有一参入口粗略按相同域检查。

关联Rust测试：`unit::specialized_numeric_tests::every_flonum_call_shape_and_operand`。

### SN-11

比较采用IEEE关系，正负零相等，NaN参与相等及有序关系为假；positive/negative使用严格符号关系所以-0.0不为负。integer要求有限且无小数，odd/even先拒绝NaN、无穷及非整数。直接预期覆盖这些类别和多参单调关系，min/max另按JVM政策传播NaN并选择有符号零，不能把这项实现政策宣传为规范对所有NaN位模式的统一要求。

关联Rust测试：`unit::specialized_numeric_tests::flonum_predicates_comparisons_and_minmax`、`unit::specialized_numeric_tests::conversions_and_invalid_domains`。

### SN-12

加乘空调用分别给+0.0和1.0，单参保留原值；单元减和倒数、其余多参左结合使用binary64运算。独立期望逐位核对符号零、最小次正规数生成和除二下溢、2^53附近两个nearest-even平局及三参次序；NaN只核对类别，不要求payload位相同。全部操作数先验证，不能因前面的NaN或无穷结果跳过后面的坏域。

关联Rust测试：`unit::specialized_numeric_tests::flonum_arithmetic_ieee_boundaries`、`unit::specialized_numeric_tests::every_flonum_call_shape_and_operand`。

### SN-13

专用入口对零除数和非有限被除数返回NaN，再由一般numeric分支处理非有限除数；有限参数转精确有理数计算欧几里得商余数和平衡半开区间，最终转回flonum。独立测试遍历-24至24和非零-8至8，以宿主rem_euclid重建商，逐项核对六过程与双值次序，并检查四个单值零除返回NaN。小整数模型不等于全部binary64输入已穷举。

关联Rust测试：`unit::specialized_numeric_tests::flonum_division_independent_euclidean_model`。

### SN-14

有限非零分子分母由binary64精确有理表示的最简分数计算，0.75得到3.0和4.0；零与非有限值先分支保留-0.0分子、分母1.0和NaN类别。floor/ceiling/truncate/round委派libm对应函数，独立位级预期检查负半数、正负nearest-even平局、负数舍入成-0.0以及-0.0、无穷和NaN传播，未把四种舍入粗略实现为Rust强转整数。

关联Rust测试：`unit::specialized_numeric_tests::flonum_rational_parts_and_rounding_modes`。

### SN-15

专用sin/cos通过按fdlibm原求值顺序移植的no_std兼容内核，其他初等函数仍由libm执行。log二参为log(x)/log(base)，atan二参保持atan2(y,x)顺序，sqrt及pow按实数域返回NaN而非构造复数。直接预期包含符号零、基本恒等式、可选实参及非法域；专用九函数4842固定IEEE输入逐位通过，扩大专用sin/cos各8218输入通过。用户已批准普通sin/cos确定性参考修订，三普通函数另24654输入通过，旧292处Math差异记录保留；有限样本不证明全部binary64正确舍入。

关联Rust测试：`unit::specialized_numeric_tests::flonum_elementary_identities_domains_and_optional_arguments`、`unit::specialized_numeric_tests::every_flonum_call_shape_and_operand`。

### SN-16

&no-infinities与&no-nans是&implementation-restriction的无新增字段子类型，条件表给出零字段构造器和单参总谓词。冻结规范声明排版出现obj，而同节define-condition-type代码和无字段继承关系要求零参；实现采用定义代码，保留原声明字符串不静默修订资料。构造器接受零参、拒绝一参，谓词对任意对象为布尔并按复合条件祖先链识别；当前binary64支持无穷和NaN，不因存在该条件类型就主动禁止它们。

关联Rust测试：`java_0171_conditioncontracttest_standardconditionconstructorscheckallrequiredfieldcounts_1`、`java_descriptors::all_standard_condition_predicates_are_total_and_check_arity`。

### SN-17

real->flonum先验证实数并按统一精确有理数到binary64舍入路径转换，fixnum->flonum额外要求精确整数处于61位闭区间，3.0和域外bignum不能因值可转换而被接受。直接预期核对分数、精确整数、符号零及非有限值；保留原JavaRandom算法和种子的10000个位模式，对其中有限非零样本作精确二进制往返，另有nearest-even平局、次正规和溢出独立预期。该随机序列不作为全部binary64枚举证明。

关联Rust测试：`unit::specialized_numeric_tests::conversions_and_invalid_domains`、`java_numeric::exact_binary_roundtrips_original_java_random_sequence`、`java_numeric::rational_halfway_subnormal_and_overflow_conversions`。

### SYN-TRANSFORMER

procedural_transformer先编译任意表达式并在独立展开VM中求值，只接受过程或Derived/VariableTransformer包装；apply_transformer按普通调用、operator和set!分别保留输入语法。输出未包装symbol、坏arity及非标识符域在展开前抛syntax/assertion。直接lambda、变量宏、派生表达式和非法包装测试覆盖两条路径及完整arity矩阵。

关联Rust测试：`java_1138_proceduraltransformertest_lambdatransformersusesyntaxcaseandthefullvm_1`、`java_1143_proceduraltransformertest_variabletransformersexpandreadcallandassignmentuses_1`、`java_1166_proceduraltransformertest_derivedtransformerscanbereturnedbyarbitraryexpressions_1`、`java_1156_proceduraltransformertest_malformedtransformersandunwrappedsymbolsarerejected_1`、`java_core_control::syntax_object_arity_and_identifier_domains_match_original_matrix`。

### SYN-LOCAL-CONTEXT

body_region按正文/表达式上下文处理定义拼接，letrec-syntax把局部绑定加入当前macro scope后展开body；空定义splice可消失，空表达式仍构造syntax错误。顶层和库body允许导出及transformer，表达式context拒绝定义。六组空形态、局部syntax和顶层splice测试分别覆盖合法值与静态拒绝。

关联Rust测试：`java_1334_syntaxbodytest_emptydefinitionsplicesandemptyexpressionshavedistinctrules_1`、`java_1331_syntaxbodytest_localsyntaxworksinexpressioncontextwithoutacceptingdefinitions_1`、`java_1340_syntaxbodytest_toplevelandlibrarysplicessupportexportedvaluesandtransformers_1`。

### SYN-RULES

syntax-rules先编译所有clause模板再按顺序匹配，Pattern保存literal绑定、重复维度、点尾和vector结构，Template按捕获维度渲染并应用卫生mark。未选中或空clause中的坏维度也在定义期拒绝；输入长度不一致、无匹配和恶意递归受syntax/resource限制。专项覆盖广播、嵌套重复、quoted vector、局部递归transformer及失败后恢复。

关联Rust测试：`java_macro_validation::unused_rule_templates_are_checked_in_direct_and_procedural_transformers`、`java_0982_macrotemplatevalidationtest_unselectedandemptyclausescannothideinvalidtemplatedimensions_1`、`java_0990_macrotemplatevalidationtest_lowerrankvariablescanbroadcastundercontrollingellipses_1`、`java_1400_syntaxrulestest_vectordottedpatternsandquotedtemplateswork_1`、`java_1411_syntaxrulestest_localandrecursivetransformersrespectsyntaxscope_1`、`java_1415_syntaxrulestest_malicioustransformersandmalformedrulesarebounded_1`。

### SYN-IDENTIFIER-MACRO

identifier-syntax的read、operator和set!三形态分别由变量transformer及应用展开处理；普通transformer的set!在apply前拒绝。setter保留usesite表达式、重复/点尾/vector捕获和值束，调用方参数只在普通编译路径求值一次。跨库私有绑定、rename、多值、尾位置及坏pattern测试覆盖全部入口，避免把identifier宏降级为简单别名。

关联Rust测试：`java_0687_identifiersyntaxtest_simpleidentifiertemplatesreadthedefiningvariableandrejectassignments_1`、`java_0690_identifiersyntaxtest_operatorusesexpandintocallsandkeeptheoriginalarguments_1`、`java_0692_identifiersyntaxtest_assignmentpatternsdestructuresyntaxandhandlerepeatedelements_1`、`java_0698_identifiersyntaxtest_exportedtemplatesretainprivatebindingsandworkthroughimportrenaming_1`、`java_control::macro_forms_preserve_multivalues_and_tail_frame_bounds`、`java_0700_identifiersyntaxtest_malformedclausespatternsandnonvariablesyntaxassignmentfailatcompiletime_1`。

### SYN-CASE

syntax-case把输入表达式保存为一次求值的syntax对象，按逆序构造fallback但运行时先试原序clauses；fender失败跳下一条而不重复输入。captures带Wrapped context，pattern维度和template错误在编译期检查。常量/vector/点尾/重复、literal rename、fender副作用及失败条件原input测试共同核对语义。

关联Rust测试：`java_macro_validation::syntax_case_decomposes_cyclic_lists_before_matching_and_keeps_shared_input`、`java_macro_validation::syntax_case_rejects_multiple_repetitions_before_execution_and_recovers`、`java_1347_syntaxcasetest_patternscapturewrappedvaluesandtemplatessubstitutethem_1`、`java_1351_syntaxcasetest_literalscomparebindingsandsupportrenaming_1`、`java_1353_syntaxcasetest_patternshandleconstantsvectorsdottedtailsandwildcardrepetition_1`、`java_1357_syntaxcasetest_fenderstrythenextclausewithoutrepeatingtheinputexpression_1`、`java_1365_syntaxcasetest_emptyandfailedmatchesraisesyntaxconditionscontainingtheoriginalinput_1`、`java_1367_syntaxcasetest_malformedpatternsandtemplatesfailbeforeruntime_1`。

### SYN-IDENTITY

identifier?只接受Wrapped Datum::Identifier；bound比较name/input/key/epoch，free比较realm解析后的词法绑定并考虑局部slot及输入反标记。syntax对象不把raw symbol或其它Wrapped值冒充标识符，transformer输入保留input_origin和ReferenceBoundary。词法遮蔽、mark、antimark、非标识符及arity矩阵覆盖正反域。

关联Rust测试：`java_1370_syntaxobjecttest_identifiersarewrappedsymbolsandnotrawsymbolsorotherwrappedobjects_1`、`java_1374_syntaxobjecttest_freeidentityfollowslexicalbindingswhileboundidentityfollowsmarks_1`、`java_1149_proceduraltransformertest_retainedoriginalinputshavethesameantimarkacrossapplications_1`、`java_core_control::syntax_object_arity_and_identifier_domains_match_original_matrix`。

### SYN-CONVERT

syntax->datum递归去掉Wrapped上下文但保留列表点尾、vector、Unicode及嵌入值，循环通过active集合拒绝。datum->syntax以模板标识符Context包装普通datum，嵌入syntax对象直接保留其身份，不重新套模板；坏template/arity拒绝。专项同时检查共享embedded identity与循环恢复。

关联Rust测试：`java_1372_syntaxobjecttest_syntaxconversionstraverselistsvectorsdottedtailsandunicode_1`、`java_1376_syntaxobjecttest_datumtosyntaxusesthetemplatecontextandpreservesembeddedcontexts_1`、`unit::syntax::tests::datum_to_syntax_preserves_embedded_syntax_object_identity`、`java_core_control::syntax_object_arity_and_identifier_domains_match_original_matrix`。

### SYN-TEMPORARIES

generate-temporaries只读取proper list或list-structured syntax的长度，按每个元素创建Wrapped identifier；Rust修复后key和Unbound binding包含VM owner identity及单调计数器，显示名可重复但词法身份不会与temporary-1等用户名称相等。跨调用、空输入、两种输入表示及非法点尾测试覆盖唯一性、长度与边界恢复。

关联Rust测试：`java_1377_syntaxobjecttest_temporariesareidentifierswithdistinctbindingsandacceptbothlistrepresentations_1`、`java_0210_coresyntaxcontrolcontracttest_generatedtemporariesarepairwisedistinctacrosscallsandkeeprequestedlength_1`、`java_core_control::syntax_object_arity_and_identifier_domains_match_original_matrix`、`unit::syntax::tests::generated_temporary_identities_and_context_roundtrips_remain_hygienic`。

### SYN-DERIVED

with-syntax并行匹配多个pattern后在局部body安装绑定，允许内部定义；quasisyntax按level处理unsyntax/unsyntax-splicing，在列表、vector和点尾中通过syntax-splice展开。嵌套quasisyntax只在对应深度求值，辅助下划线/省略号作为裸identifier或application被拒绝。专项覆盖拼接、嵌套层级、内部定义及辅助语法边界。

关联Rust测试：`java_1359_syntaxcasetest_withsyntaxbindsparallelpatternsandallowsinternaldefinitions_1`、`java_1162_proceduraltransformertest_quasisyntaxevaluatesunsyntaxandsplicesintolistsvectorsanddottedtails_1`、`java_1163_proceduraltransformertest_nestedquasisyntaxonlyevaluatesatthecorrespondingdepth_1`、`java_core_control::auxiliary_syntax_is_rejected_as_bare_identifier_and_application`。

### SYN-VIOLATION

syntax-violation检查who/message域后创建&syntax与&message条件，form原对象和可选subform均作为irritant保留；subform省略使用#f。who为#f时从form首元素标识符推断，否则不制造&who，坏域/arity转assertion。正例逐项检查原syntax对象身份、推断who及缺省subform。

关联Rust测试：`java_1378_syntaxobjecttest_syntaxviolationpreservesoriginalobjectsandinferredwho_1`、`java_1379_syntaxobjecttest_syntaxviolationpreservesoriginalobjectsandinferredwho_2`、`java_core_control::syntax_object_arity_and_identifier_domains_match_original_matrix`。

### TPL-001

直接规则在parse收集全部规则后逐个validate，过程式syntax在编译模板时同样检查维度，因而未调用宏、未选子句及空重复不能绕过结构约束。源程序整体编译完成才执行，宿主输出捕获验证非法宏之前的display没有副作用，eval将同一静态错误转换为可捕获syntax条件。本次补审发现向量首省略号被当成列表转义，已列独立缺陷及六处公开入口反例，修复与验收不由原正例通过自动推出。

关联Rust测试：`java_macro_validation::unused_rule_templates_are_checked_in_direct_and_procedural_transformers`、`java_macro_validation::malformed_templates_prevent_all_top_level_and_library_execution`、`java_macro_validation::vector_template_heads_are_not_list_ellipsis_escapes`、`java_0988_macrotemplatevalidationtest_evalconvertsdefinitiontimeerrorstocatchablesyntaxconditions_1`。

### TPL-002

模式变量记录重复维度，模板引用深度少于模式深度立即syntax；低维变量可以在由高维变量控制的重复中广播，所以不能简单要求所有变量维度完全相同。独立预期核对两层flatten、保留嵌套、空列表及带固定头尾的广播，未使用非法模板仍拒绝。直接规则维度表与过程式Template::Variable保持同一合同，作用域身份的正确性仍由单独绑定协议审查约束。

关联Rust测试：`java_0989_macrotemplatevalidationtest_validnestedandemptyrepetitionsremainlegal_1`、`java_0990_macrotemplatevalidationtest_lowerrankvariablescanbroadcastundercontrollingellipses_1`、`java_0991_macrotemplatevalidationtest_lowerrankvariablescanbroadcastundercontrollingellipses_2`、`java_macro_validation::unused_rule_templates_are_checked_in_direct_and_procedural_transformers`。

### TPL-003

静态编译要求每层省略号存在可控制该维度的模式变量，直接规则依据dimensions，过程式模板逐层调用drives；常量重复及维度不足在使用前拒绝。实际捕获的长度只有匹配后可知，两条渲染路径分别用重复计数或repeat_count核对同层长度相等，故长度不一致但未使用的宏定义仍合法，真正调用时报告syntax。静态义务与运行期长度义务分开保留，空捕获不能跳过定义期验证。

关联Rust测试：`java_0982_macrotemplatevalidationtest_unselectedandemptyclausescannothideinvalidtemplatedimensions_1`、`java_0990_macrotemplatevalidationtest_lowerrankvariablescanbroadcastundercontrollingellipses_1`、`java_0995_macrotemplatevalidationtest_inconsistentinputlengthsarestillcheckedatmacrouse_2`、`java_0994_macrotemplatevalidationtest_inconsistentinputlengthsarestillcheckedatmacrouse_1`。

### TPL-004

转义必须是恰含省略号和一个模板的真列表，进入后递归禁用省略号特殊含义，模式变量替换仍继续。被词法变量遮蔽的省略号不应按文本强制识别。向量首项是省略号时不能套用列表转义规则，本次六处真实差异已单独固定；修复仅在列表节点识别转义，合法向量重复和列表转义内部的向量仍保留。三路径十五组独立预期与同VM恢复回归覆盖该边界，最终状态由修复证据裁定。

关联Rust测试：`java_0992_macrotemplatevalidationtest_ellipsisescapesandshadowedauxiliariesremainlegal_1`、`java_0993_macrotemplatevalidationtest_ellipsisescapesandshadowedauxiliariesremainlegal_2`、`java_macro_validation::vector_template_heads_are_not_list_ellipsis_escapes`。

### TOP-001

expand_body_forms使用local、namespace和imports区分显式顶层程序与库/内部正文，前者允许定义与表达式交错，后者遇到表达式后定义即拒绝。完整body扫描后再生成代码，仍按原forms顺序执行。迁移正例在输出表达式后定义变量与宏，反例分别检查函数和库正文限制；交互会话的允许重定义是单独宿主政策，不由本条推导为标准程序可以重复定义。

关联Rust测试：`java_boundary_models::top_level_source_order_and_final_value_bundles_are_preserved`、`java_1426_toplevelprogramtest_syntaxdefinitionsandmacrogenerateddefinitionscanfollowexpressions_1`、`java_1431_toplevelprogramtest_libraryandinternalbodiesstillrequiredefinitionsbeforeexpressions_1`、`java_1432_toplevelprogramtest_libraryandinternalbodiesstillrequiredefinitionsbeforeexpressions_2`。

### TOP-002

body扫描先expand_head再分类，宏生成begin和定义递归回到相同区域；记录/条件转换为descriptor setup与公开构造定义，枚举安装syntax及runtime绑定后继续扫描。因而定义交错规则依据展开后的形式，不能仅预扫描原源码define。迁移涵盖表达式后define-syntax、宏生成变量、record/condition/enumeration及打包跨库场景；每个生成绑定仍走重复名和导入只读校验，不能借派生形式绕过。

关联Rust测试：`java_1426_toplevelprogramtest_syntaxdefinitionsandmacrogenerateddefinitionscanfollowexpressions_1`、`java_1427_toplevelprogramtest_recordsconditionsandenumerationscanfollowexpressions_1`、`cli::packaged::java_packaged_28`。

### TOP-003

body_region先完整展开并reserve区域绑定，再编译每个保存form，恢复局部syntax快照同时用最终区域环境替换公共前缀。后定义关键词因此在较早过程body中可见，变量先Declare但初值仍在原位置设置，早访问保留未初始化条件。迁移区分闭包前向捕获、立即读取失败和后定义宏可见，不以把所有初值提前执行代替完整区域语义；宏在自身展开时的依赖顺序另受check_expansion_binding_change约束。

关联Rust测试：`java_1435_toplevelprogramtest_syntacticbindingsdefinedlaterremainvisibleinearlierprocedurebodies_1`、`java_1423_toplevelprogramtest_forwardreferenceskeepthewholeprogramregionanduninitializedchecks_1`、`java_1424_toplevelprogramtest_forwardreferenceskeepthewholeprogramregionanduninitializedchecks_2`、`java_1425_toplevelprogramtest_forwardreferenceskeepthewholeprogramregionanduninitializedchecks_3`。

### TOP-004

提前Declare只创建未初始化单元，不执行定义RHS；随后body.forms按保存顺序编译，所以先前表达式、副作用初值和后续表达式按源码次序发生。独立输出预期ab41c配合最终(41 42)区分提前执行初值、延后表达式和错误重排，打包CLI路径另验证。define-syntax的展开期执行与变量运行期初值分别处理，不能以宏需要先扫描定义为由重排运行副作用。

关联Rust测试：`java_boundary_models::top_level_source_order_and_final_value_bundles_are_preserved`、`cli::packaged::java_packaged_28`。

### TOP-005

body_region对除最后form之外的结果发出Op::Pop，VM以Bundle为栈项丢弃整束，不强制单值；最后form按tail编译并保留其零/一/多值。独立程序在定义前产生双值、定义后产生零值、最后返回42与43，迁移另覆盖最终空值束。定义初值仍有自己的单值约束，不能将非最终表达式可丢弃任意值数误扩大到定义或if测试等单值上下文。

关联Rust测试：`java_1428_toplevelprogramtest_nonfinalexpressionsdiscardanyvaluecountandfinalexpressionspreserveit_2`、`java_boundary_models::top_level_source_order_and_final_value_bundles_are_preserved`。

### TOP-006

reserve_name继续拒绝导入绑定重定义，body.definitions及syntax_definitions分别检测重复并检查两类交叉冲突。允许显式程序交错只影响定义出现位置，不取消库和内部正文的定义先行要求，也不允许重复import或重复名字导致身份混合。迁移反例在交错后重定义同名及导入名，并覆盖库/内部宏生成的非法定义；交互会话有独立允许重定义开关，不用其行为替代标准程序规则。

关联Rust测试：`java_1429_toplevelprogramtest_toplevelflexibilitydoesnotpermitduplicateorimportedbindings_1`、`java_1430_toplevelprogramtest_toplevelflexibilitydoesnotpermitduplicateorimportedbindings_2`、`java_1433_toplevelprogramtest_libraryandinternalbodiesstillrequiredefinitionsbeforeexpressions_3`、`java_1434_toplevelprogramtest_libraryandinternalbodiesstillrequiredefinitionsbeforeexpressions_4`。

### TC-01

initialize在每个VM只分配三个预定义Codec对象并由根集合保留，公开零参过程返回对应原Value，不重新分配。迁移正例逐一比较三种codec重复调用的eqv?；域矩阵拒绝多参，构造器接受这三个对象并保存原codec身份。标准身份约束是同一运行环境内的重复调用，不要求不同VM共享堆对象，也不由字符串名字冒充codec。

关联Rust测试：`java_1445_transcodercontracttest_predefinedcodecsandeverytranscoderoptionretaintheiridentityanddefaults_1`、`java_transcoder_models::every_codec_call_shape_and_argument_domain_raises_assertion`。

### TC-02

编译器识别导入解析后的eol-style关键词，恰一参数且只读取参数符号名字，直接发出对应符号常量，不求值该标识符。正例让lf与crlf绑定为假仍得到原选项；未知windows在编译期拒绝。七种名字表与运行时构造器一致，未知名字按本实现明确拒绝的实现相关政策处理，不声称R6RS强制所有实现采用同一扩展选项。

关联Rust测试：`java_1448_transcodercontracttest_predefinedcodecsandeverytranscoderoptionretaintheiridentityanddefaults_4`、`java_1130_porttest_enumsyntaxrejectsunknownoptionsandsupportsimportrenaming_1`。

### TC-03

next_stream在None分支直接返回解码标量；其他六种选项共用同一输入归一化，CR保存跨块状态并吸收后续LF或NEL，孤立CR、NEL和LS分别输出一个LF。迁移以六类混合换行检查每种选项并独立检查none保留原串。CR之后的非法字节先缓冲成pending事件，先返回有效LF再报告错误，不能由输出选项名字限制输入识别集合。

关联Rust测试：`java_1449_transcodercontracttest_alleolstylesnormalizeinputandonlyrewriteoutputlinefeeds_1`、`java_1450_transcodercontracttest_alleolstylesnormalizeinputandonlyrewriteoutputlinefeeds_2`、`java_1119_porttest_linenormalizationreturnsavalidcrbeforereportingthefollowingbadbyte_1`。

### TC-04

encode仅在输入码点等于LF时按Eol选择一或两个输出码点，其他码点直接进入codec，故原CR/NEL/LS不会被再次转换；none和lf都输出LF。正例逐选项比较实际UTF8字节，包含相邻LF、CR、NEL和LS以防误把字符串先整体归一化。字符编码能力与换行替换分别处理，Latin1遇到替换生成的不可编码LS仍按错误模式处理，不保证任意codec与选项组合无损。

关联Rust测试：`java_1451_transcodercontracttest_alleolstylesnormalizeinputandonlyrewriteoutputlinefeeds_3`、`java_1120_porttest_latin1encodinghonorsallerrormodesandreportsthecharacter_1`。

### TC-05

非法序列由decoder先消费相应最大子部分，再以BAD内部事件返回；ports在实际读取到事件时store更新后的状态并构造含调用方文本端口的i/o-decoding条件。前瞻重复不会重放同一错误，guard恢复后可读有效后缀。CR与后续BAD分开产出，单字节回调保持部分序列及token状态。该审查核对实际端口身份和恢复顺序，不把打开端口时预先扫描整段数据当作合法惰性行为。

关联Rust测试：`java_1115_porttest_decodingerrorsarelazyandretaintheactualportcondition_1`、`java_1116_porttest_decodingerrorsarelazyandretaintheactualportcondition_2`、`java_1117_porttest_decodingerrorsarelazyandretaintheactualportcondition_3`、`java_1118_porttest_decodingerrorsarelazyandretaintheactualportcondition_4`、`java_1119_porttest_linenormalizationreturnsavalidcrbeforereportingthefollowingbadbyte_1`、`java_transcoder_models::one_byte_callbacks_and_ignored_prefixes_preserve_bom_and_codec_state`。

### TC-06

Latin1编码raise分支返回原输入码点，write_data与回调编码入口用原文本端口和原Character建立i/o-encoding条件，不能泄漏二进制backing端口。迁移反例同时核对i/o-encoding-error?、i/o-error-port的eq?与失败字符；已成功写出的前缀保持可观察。无端口的string->bytevector转换用#f代表没有端口，与有实际端口的操作分别记录，不能伪造真实端口对象。

关联Rust测试：`java_1122_porttest_latin1encodinghonorsallerrormodesandreportsthecharacter_3`、`java_1120_porttest_latin1encodinghonorsallerrormodesandreportsthecharacter_1`。

### TC-07

error-handling-mode和eol-style共用关键词分派但各有独立名字表，只允许ignore/raise/replace并生成符号常量。局部raise绑定不影响语法含义；未知模式是编译错误。运行时make-transcoder另验证模式实参为合法符号，错误类型与未知符号产生assertion。迁移同时覆盖语法与过程两层，不把quote符号传构造器的合法用法误要求必须经该语法产生。

关联Rust测试：`java_1448_transcodercontracttest_predefinedcodecsandeverytranscoderoptionretaintheiridentityanddefaults_4`、`java_1131_porttest_enumsyntaxrejectsunknownoptionsandsupportsimportrenaming_2`、`java_transcoder_models::every_codec_call_shape_and_argument_domain_raises_assertion`。

### TC-08

raw对UTF8非法首字节、受限第二字节、截断前缀及UTF16孤立代理/奇数尾字节产生BAD；随后按Ignore循环、Replace输出U+FFFD、Raise输出延迟错误事件。独立手写期望列出每个最大子部分，三个模式都保留有效后缀，单字节回调另验证跨块与EOF。未完成序列在尚未EOF时返回Need并回滚相应位置，不能把暂时缺字节误报告截断错误。

关联Rust测试：`java_transcoder_models::malformed_utf8_and_utf16_preserve_maximal_subparts_and_suffixes`、`java_transcoder_models::one_byte_callbacks_and_ignored_prefixes_preserve_bom_and_codec_state`、`java_1115_porttest_decodingerrorsarelazyandretaintheactualportcondition_1`。

### TC-09

Latin1直接输出0到255码点；超出范围时ignore跳过、replace输出问号字节63、raise返回原字符并由端口层建立条件。三个迁移场景分别检查替换的实际字节、忽略后的前后缀和抛错对象，不以UTF8编码后的字节是否小于256判断字符可编码性。Unicode两codec接受所有Scheme标量，非法代理由Reader或字符构造器拒绝，不在这里制造宿主无效char。

关联Rust测试：`java_1120_porttest_latin1encodinghonorsallerrormodesandreportsthecharacter_1`、`java_1121_porttest_latin1encodinghonorsallerrormodesandreportsthecharacter_2`、`java_1122_porttest_latin1encodinghonorsallerrormodesandreportsthecharacter_3`。

### TC-10

make-transcoder接受一至三参，按codec、EOL、mode顺序验证并建立不可变对象；一参缺省lf及replace，两参保留指定EOL并缺省replace。本实现native固定UTF8/lf/replace，符合已公开的嵌入默认政策。三codec乘七EOL乘三mode的63组合逐一检查accessor原身份和符号；负矩阵检查所有过程arity及参数域。平台相关native选项不推断为R6RS规定必须UTF8或LF。

关联Rust测试：`java_1446_transcodercontracttest_predefinedcodecsandeverytranscoderoptionretaintheiridentityanddefaults_2`、`java_1447_transcodercontracttest_predefinedcodecsandeverytranscoderoptionretaintheiridentityanddefaults_3`、`java_transcoder_models::every_codec_call_shape_and_argument_domain_raises_assertion`。

### TC-11

UTF16仅在decoder尚未started时读取编码头并设置字节序，之后FEFF作为正文；无头按大端，空输入与单BOM都为空串，重复BOM保留第二个。UTF8仅首标量BOM特殊，非法前缀即使ignore也使started置真，Latin1所有字节均正文。内存/文件/分块回调和打包跨库eval均有运行证据，独立Rust字符编码oracle覆盖2048采样标量与边界；有限样本不证明所有流分割。

关联Rust测试：`java_1436_transcodercontracttest_utf16codecconsumesonlytheencodingbomandpreservesthefirstdatascalar_1`、`java_1439_transcodercontracttest_utf16memoryportskeeprepeatedlookaheadandcharacterreadsinbothorders_1`、`java_1440_transcodercontracttest_chunkedcustominputsharesthecodecwithoutdroppingdataorreplayingbytes_1`、`java_1441_transcodercontracttest_emptyinputsinglebomandbomlessdatakeeptheirdistinctmeanings_1`、`java_transcoder_models::utf16_os_file_keeps_both_encoding_bom_and_leading_data_bom`、`java_transcoder_models::seeded_unicode_matches_independent_utf8_and_both_utf16_encodings`、`cli::packaged::java_packaged_06`。

### TC-12

encode首次非空UTF16输出写FEFF大端编码头，再按实际正文逐标量编码，正文首FEFF另存一份；代理对使用char::encode_utf16生成，补充平面和10FFFF均有效。文件测试同时核对六个原始字节及读回的两个标量，输出端first状态跨多次写保持。空串当前不产生编码头，与冻结JVM策略一致；UTF8输出不主动插头，解码首FEFF政策与编码不保证任意文本无损需分别理解。

关联Rust测试：`java_1437_transcodercontracttest_utf16codecconsumesonlytheencodingbomandpreservesthefirstdatascalar_2`、`java_1438_transcodercontracttest_utf16codecconsumesonlytheencodingbomandpreservesthefirstdatascalar_3`、`java_transcoder_models::utf16_os_file_keeps_both_encoding_bom_and_leading_data_bom`、`java_transcoder_models::seeded_unicode_matches_independent_utf8_and_both_utf16_encodings`。

### UC-01

四个char入口分别查询simple表0/1/2/3，只返回一个合法char；sharp-s不扩展为SS，fold使用固定ICU默认非Turkic简单映射，I-dot和dotless-i保留简单折叠例外。测试逐标量验证拉丁、希腊sigma、标题DZ、Deseret补充平面及无映射emoji，并另对照字符串sharp-s完整扩展，防止两种接口误共享多字符映射。运行时不依赖宿主locale或Rust工具链自带Unicode版本。

关联Rust测试：`java_1461_unicodelibrarytest_simplecharactermappingsdonotexpandandfoldturkiccharactersindependently_1`、`java_1462_unicodelibrarytest_simplecharactermappingsdonotexpandandfoldturkiccharactersindependently_2`、`java_1456_unicodecontracttest_characterandstringfoldinghavedistinctexpansionandnoimplicitnormalization_1`。

### UC-02

char-ci五种比较先逐实参调用character和simple折叠并收集结果，至少两个实参；完成所有类型检查后才对相邻窗口计算关系，因此前面已不满足关系也不能跳过后面的非法参数。比较对象是单char标量，不是UTF16码元序，也不采用完整字符串fold。固定测试覆盖五关系、补充平面与E000顺序、I-dot例外及所有错误参数位置，arity检查由全Unicode过程枚举补充。

关联Rust测试：`java_1467_unicodelibrarytest_comparisonsfoldfullyanduseunicodescalarorder_1`、`java_1471_unicodelibrarytest_wrongtypesandeveryargumentofcomparisonsarechecked_1`、`java_1452_unicodecontracttest_everyunicodeprocedurechecksarityandallargumenttypes_1`。

### UC-03

alphabetic/whitespace/upper/lower分别读取固定数据二元属性位，numeric由ICU UnicodeNumericValue存在性生成而非只检查Nd，title-case检查通用类别Lt。这样组合U+0345也可Alphabetic，分数与中文四可Numeric，罗马数字与修饰字母可具有大小写属性。迁移固定断言逐个区分这些属性和ASCII直觉，另验证NBSP/NEL及所有过程类型/arity；数据版本固定15.1，不依赖系统分类。

关联Rust测试：`java_1463_unicodelibrarytest_categoriesusebinarypropertiesandincludenondecimalnumericcharacters_1`、`java_1452_unicodecontracttest_everyunicodeprocedurechecksarityandallargumenttypes_1`。

### UC-04

char-general-category将固定属性中的类别编号映射为30种标准短名symbol，保持Lu/Ll等大小写，不返回字符串或擅自小写化。测试明确检查小写字母Ll、空格Zs、未分配10FFFF的Cn、emoji的So及私用区Co；字符输入由Rust char保证不是surrogate，不能以不可构造Cs字符冒充动态路径测试。所有非法类型和参数数目另由全过程枚举拒绝。

关联Rust测试：`java_1464_unicodelibrarytest_categoriesusebinarypropertiesandincludenondecimalnumericcharacters_2`、`java_1452_unicodecontracttest_everyunicodeprocedurechecksarityandallargumenttypes_1`。

### UC-05

string up/down/fold使用full表追加多标量，标题入口对首cased选择full title，其余采用full down；final_sigma查看原始输入两侧的Cased与Case_Ignorable，避免已经转换的输出改变上下文。固定测试含sharp-s/I-dot的长度扩展、希腊词尾和非词尾，locale对照要求i/I保持默认语言无关结果。官方词边界1826输入四种转换7304次通过补充组合覆盖，但不穷举所有字符串上下文。

关联Rust测试：`java_1465_unicodelibrarytest_fullstringcasinghandlesexpansionandcontextualfinalsigma_1`、`java_1469_unicodelibrarytest_casingisindependentoftheprocesslocale_1`。

### UC-06

word_boundary遵循固定Word_Break类别，ASCII/小写形式/全角冒号均保持MidLetter；每次新词重置titled并以Cased属性定位首字符，不跳过有大小写的组合标记。原文sigma上下文与词内首cased选择相互独立，a:Sigma和a::A等预期逐个保留。官方WordBreakTest转换差分覆盖全部1826行，明确使用去掉冒号定制的ICU规则作预期，不把该转换比较称为独立分词边界证明。

关联Rust测试：`java_1457_unicodelibrarytest_titlecaseusesdefaultmidletterincludingallcolonforms_1`、`java_1458_unicodelibrarytest_titlecasekeepsseparatewordsandoriginalsigmacontext_1`、`java_1459_unicodelibrarytest_titlecaseselectscasedcombiningcharactersatthestartofwords_1`、`java_1460_unicodelibrarytest_titlecasecombiningselectionrespectswordandcaseignorablecontext_1`。

### UC-07

string-ci五比较先完整fold全部实参，再按Vec<char>字典序比较相邻结果，前面的false不跳过后续类型检查；string-ci-hash复用同一完整fold。sharp-s与SS相等而预组重音与分解重音仍不相等，说明没有隐式正规化；E000和10000按标量顺序而非UTF16排序。相关固定测试同时区分简单字符fold与完整字符串fold，并检查哈希和比较的一致性，不要求不同字符串必无哈希碰撞。

关联Rust测试：`java_1467_unicodelibrarytest_comparisonsfoldfullyanduseunicodescalarorder_1`、`java_1456_unicodecontracttest_characterandstringfoldinghavedistinctexpansionandnoimplicitnormalization_1`、`java_1472_unicodelibrarytest_caseinsensitivehashusesthesamefoldascomparison_1`。

### UC-08

规范/兼容分解使用不同固定表操作，结合类稳定重排后C/KC再按组合阻塞规则重组，D/KD保留分解。固定测试检查é、连字、全角、Hangul、补充字符、重排与四种幂等关系。新增公开VM直接采用官方NormalizationTest15.1五列预期，全19074行每行20个NFC/NFD/NFKC/NFKD不变量共381480次比较通过；尚未用Part1外全部已分配标量补齐恒等检查，不能宣称完整Unicode规范验证已结束。

关联Rust测试：`java_1454_unicodecontracttest_normalizationsatisfiescanonicalcompatibilityandidempotenceidentities_1`、`java_1455_unicodecontracttest_normalizationsatisfiescanonicalcompatibilityandidempotenceidentities_2`、`java_1468_unicodelibrarytest_normalizationhandlescanonicalcompatibilityandsupplementarycharacters_1`。

### UC-09

所有八个字符串转换都将新结果Vec统一heap.alloc为Object::String(result,true)，不会复用输入可写槽；包括输入内容已满足转换时仍独立分配，这是冻结实现允许的本地政策。测试逐过程以可变源字符串验证结果可改、修改结果不改变源、再修改源不改变结果，另有literal输入的固定值检查；没有把新身份或可变性提升成所有R6RS实现都必须采用的更强规范要求。

关联Rust测试：`java_1453_unicodecontracttest_everystringtransformationreturnsdetachedmutablestorage_1`、`java_1470_unicodelibrarytest_unicoderesultsaremutablewithoutmodifyingtheinput_1`。

### UNI-005

word_boundary按固定Word_Break类别实现CR/LF、新行、ZWJ扩展图形、WSegSpace、忽略字符、字母/希伯来字母、数字、中间标点、Katakana、ExtendNumLet及RI奇偶规则。MidLetter使用数据类别4，未针对ASCII、小写或全角冒号扣除；a:A、a::A和sigma原文上下文的明确结果均与冻结JVM相同。官方WordBreakTest1826行四种转换共7304次公开VM比较通过，预期ICU74.2规则显式去掉冒号定制；这是转换结果差分，不把它称为独立边界算法证明。

关联Rust测试：`java_1457_unicodelibrarytest_titlecaseusesdefaultmidletterincludingallcolonforms_1`、`java_1458_unicodelibrarytest_titlecasekeepsseparatewordsandoriginalsigmacontext_1`、`cli::packaged::java_packaged_20`。

### UNI-001

casing和check_expansion都按word_boundary重置titled，再用固定数据的Cased位选择首个有大小写字符，而非Alphabetic或非组合字符；此前无Cased字符时原样复制，之后采用完整下转换。U+0345独立、字母前后、数字后和前导Extend上下文有明确标量预期，打包CLI及eval复用相同内置数据。官方词边界1826行的四种转换另逐行对照固定ICU；该语料不是所有组合上下文穷举。

关联Rust测试：`java_1459_unicodelibrarytest_titlecaseselectscasedcombiningcharactersatthestartofwords_1`、`java_1460_unicodelibrarytest_titlecasecombiningselectionrespectswordandcaseignorablecontext_1`、`java_1466_unicodelibrarytest_titlecaseusesunicodewordboundaries_1`、`cli::packaged::java_packaged_21`。

### UNI-002

full按完整映射表追加多个标量，数据生成固定ICU15.1和Locale.ROOT；运行时不查询进程locale。final_sigma在原始input的两侧跳过Case_Ignorable后检查Cased，先前输出不会影响上下文。明确用sharp-s、I-dot、希腊末尾sigma及土耳其locale无关结果核验，不用逐字符simple映射替代字符串映射。词边界官方全部输入的up/down/title/fold四入口7304次比较通过，未宣称完整全标量大小写上下文已穷举。

关联Rust测试：`java_1465_unicodelibrarytest_fullstringcasinghandlesexpansionandcontextualfinalsigma_1`、`java_1469_unicodelibrarytest_casingisindependentoftheprocesslocale_1`、`java_1459_unicodelibrarytest_titlecaseselectscasedcombiningcharactersatthestartofwords_1`。

### UNI-003

字符串fold遍历输入并使用full操作3，生成时UCharacter.foldCase(text,true)固定默认非Turkic完整映射；字符入口单独使用simple操作3，两者有意不合并。string-ci比较及string-ci-hash均复用相同full fold，比较Vec<char>按标量而非UTF16顺序，且不隐式正规化。sharp-s/SS、I-dot、补充标量顺序和预组/分解重音的固定断言确认语义，官方词边界输入补充1826次fold比较，不能据此推断所有字符串穷举。

关联Rust测试：`java_1465_unicodelibrarytest_fullstringcasinghandlesexpansionandcontextualfinalsigma_1`、`java_1467_unicodelibrarytest_comparisonsfoldfullyanduseunicodescalarorder_1`、`java_1472_unicodelibrarytest_caseinsensitivehashusesthesamefoldascomparison_1`、`java_1456_unicodecontracttest_characterandstringfoldinghavedistinctexpansionandnoimplicitnormalization_1`。

### UNI-004

normalize先按操作4/5展开规范或兼容分解，按canonical combining class稳定重排；C/KC再按starter和blocking条件查询组合表，D/KD不组合。Hangul组合及补充标量在固定表中，未使用系统Unicode版本。公开VM执行官方NormalizationTest15.1全部19074行的NFC/NFD/NFKC/NFKD各五个不变量，381480次比较零差异，预期直接来自官方列而非本实现或ICU。尚未执行Part1外所有已分配标量的恒等补测，记录该证据边界而不宣称完整Unicode符合性。

关联Rust测试：`java_1468_unicodelibrarytest_normalizationhandlescanonicalcompatibilityandsupplementarycharacters_1`、`java_1454_unicodecontracttest_normalizationsatisfiescanonicalcompatibilityandidempotenceidentities_1`、`java_1455_unicodecontracttest_normalizationsatisfiescanonicalcompatibilityandidempotenceidentities_2`。

## r6rs-Z-H-12.html

[规范原文](https://www.r6rs.org/final/html/r6rs/r6rs-Z-H-12.html)

- `<number> syntax`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-ca9907d525037e00baaf`。

数值字面量先由统一Reader解析精确/非精确、四基数、有理数、指数、宽度及复数形式，再编译为常量，运行不将其当变量查找。独立语法表同时核对合法数学值与重复前缀、零分母、非法基数、坏指数/复数等拒绝；同一测试的反例明确执行词法错误路径。精确资源与实现指数上限另发布，不声称所有合法任意长度文本都能无限资源执行。

- `<boolean> syntax`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-82e936acbf35b412c795`。

Reader将标准短式布尔字面量转换为Boolean，编译常量不经变量绑定；官方正反例核对大小写短式及非法扩展拼写。语言真值只有#f是假，空表、0和空串均真，后续if等控制不重定义布尔字面量的值。不能引入其他方言#true/#false来悄然扩大冻结语言语法，也不能把字符t/f或同名symbol当成布尔。

- `<character> syntax`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-e0682d4b7059abfa8e4b`。

字符字面量支持单标量、标准区分大小写名字及十六进制标量，拒绝surrogate、超10FFFF与非法名字。官方字符表用独立整数值对照，不借同一打印器循环验证；拒绝表另检查后继datum消费与分隔。编译成Character常量不执行查名，补充平面占一个字符而非UTF16两个码元，源码位置仍按已发布UTF16合同记录。

- `<string> syntax`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-8d34af064c56df2ffade`。

字符串字面量由Reader处理转义、标量hex和标准续行，物理换行按规范正规化，编译常量导入为不可变字符串。官方表用独立标量序列验证内容，错误表区分非法转义、未终止及端口关联条件。自求值不表示可原地修改，运行时string/copy/UTF转换产生的新可变字符串另按各接口语义，不反向改变字面量属性。

- `<bytevector> syntax`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-565496ccea9138535622`。

#vu8字面量在Reader闭合容器时逐项要求精确0至255，点尾和非八位元素拒绝；作为表达式自求值并由常量导入为不可变Bytevector。官方datum表与基础往返正例核对内容，compound语法反例核对坏分隔及非法元素。它与普通vector不同，不能把-1字面量按fill规则接受，也不把quote当作自求值的必需包装。

- `<variable> syntax`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3b6e05ecb1a5a7cbd74a`。

变量引用按展开后的绑定身份定位共享cell，词法闭包保留定义环境，set!修改同一位置而不复制捕获值。闭包计数器和内部前向定义正例核对共享单元，letrec*提前读后续未初始化位置的反例检查uninitialized。导入只读、局部遮蔽与宏引入身份另各有义务审查，不能仅按symbol打印名在全局表查找替代绑定解析。

- `(<operator> <operand1> ...) syntax`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-c97fee9a9a3e0f0e117d`。

普通调用先编译运算符和各操作数为单值上下文，再按参数数量执行过程，尾位置使用尾传递并保留返回值束。项目沿JVM选择从左到右的确定顺序，R6RS允许选择求值次序；副作用顺序测试和尾多值矩阵实际核对。非过程/错误arity的控制调用反例执行失败路径，不将宏形式当普通过程应用或把多值自动打包为列表。


## r6rs-Z-H-14.html

[规范原文](https://www.r6rs.org/final/html/r6rs/r6rs-Z-H-14.html)

- `(define <variable> <expression>) syntax`：正例方法关联2，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-326b996d786af78fd035`。

变量定义在定义区域先登记位置，内部正文所有位置于RHS执行前Declare，按源序Initialize；因此前向过程引用可捕获相同单元，尚未初始化读取仍受限制。正文区域和顺序初始化正例与重复/表达式后定义反例分别执行。普通程序顶层允许表达式间定义是明确的项目宽松政策，库与内部定义仍严格，不把宽松扩展用来忽略内部区域重复。

- `(define <variable>) syntax`：正例方法关联2，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-992bbe0f658ebece1100`。

definition识别只有变量的形状并合成Unspecified初值，初始化后变量有可赋值位置；不会把它永久留在letrec尚未初始化的None状态。顶层set!后读3及内部set!后读4验证可用位置，定义区重复与非法放置另有syntax反例。标准没有承诺未指定初值的具体打印或对象身份，记录只据已赋值后的观察，不把#<unspecified>暴露为可移植语言常量。

- `(define (<variable> <formals>) <body>) syntax`：正例方法关联2，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-70f4bdb8bc55d9ff4ac0`。

过程简写从声明头剥离过程名，保留其余固定形参及可能点尾，构造核心lambda后走共同定义路径；所以闭包捕获、区域、正文末值与显式lambda一致。点形参空rest及卫生内部过程定义正例执行，卫生重名形参和区域重复/非法定义位置反例拒绝。过程名字先进入所在定义区域，递归不是每次调用重新查找使用处裸名字。

- `(define (<variable> . <formal>) <body>) syntax`：正例方法关联2，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-5a53c8be27c38926b5d2`。

只有点尾的过程头同样由definition降为lambda的全rest形参，不把rest当单个普通实参；invoke为本次所有实参建立新列表并绑定一个新位置。新增直接定义及调用collect正例分别接零个和三个参数，得到(() (1 2 3))，补足原端口合同只编译不调用fail的不足；点尾为42的直接负例在eval抛syntax。共享程序还由两端比较，原冻结来源与标准测试均未删改。

- `(define-syntax <keyword> <expression>) syntax`：正例方法关联3，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-b47659efd56789bb656b`。

定义扫描时编译并在展开VM求值变换器表达式，安装有定义身份的keyword，变换器可以是syntax-rules/identifier-syntax或合法过程。过程宏与表达式后宏定义正例核对展开时序和定义区域，畸形/非合法返回对象反例拒绝。展开期能力、预算与运行期初始化分开，不能将define-syntax简单替换成运行期变量赋值而丢失阶段隔离。

- `(quote <datum>) syntax`：正例方法关联4，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-ab2d0688ebee26946e93`。

恰好一datum编译为常量，内部symbol不查变量，pair/vector/string/bytevector子对象按字面不可变导入。读入数据与quoted数据对照明确区分运行时可变性，核心畸形形式表包含quote无参反例。quote返回的对象可能共享实现常量，不能给eq?相似字面量之间增加标准未保证的独立身份承诺，也不能为每次求值递归复制为可写对象。

- `(lambda <formals> <body>) syntax`：正例方法关联4，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e8345da7fc001447dec8`。

lambda支持固定、单rest、点尾三种formals，固定及rest同集合检查重复，每次调用创建新形参Env，闭包保留定义处Env句柄。正文有独立定义区域并要求最终表达式，最后表达式直接返回全部值。正例核对rest内容和多次续体重入的共享变量，反例覆盖缺正文、重复rest名及实际调用少参；不将复用代码对象误当复用形参位置。

- `(if <test> <consequent> <alternate>) syntax`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6b0086f4c4cc0b5a4adf`。

test只计算一次且只有#f进入alternate，JumpFalse与Jump确保只执行一个分支；分支末值保留完整Bundle并继承tail。尾矩阵对两个被选分支分别传播零一多值及执行3000次递归，非法操作数数量在eval为syntax，零值test按本地单值上下文政策拒绝。分支同时编译用于发现语法错误，不代表未选分支运行时副作用会执行。

- `(if <test> <consequent>) syntax`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-21e63a5d7efcf5227dd2`。

缺少alternate时compile_if只合成Unspecified分支，真分支仍以原tail标志编译并完整返回其值；test为假时结果未指定，测试不规定该结果的打印或值数。33尾上下文中明确含(if #t %s)，核对其零一多值及有界帧；缺consequent与多余分支语法反例另拒绝，零值test的拒绝属于本地明确政策。

- `(set! <variable> <expression>) syntax`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-48473174bf571f3b906c`。

先以相同卫生解析规则找到变量Runtime slot，RHS在单值上下文求值后更新已有Env单元，返回未指定值。正例核对别名引用和闭包看到更新，同时内部定义遮蔽不修改捕获形参；数字目标及缺RHS为syntax，递归未初始化位置的过早赋值为assertion限制。导入绑定普通程序编译不可写，eval的assertion责任另有专项，不能把set!实现为新增同名定义。

- `(cond <cond clause1> <cond clause2> ...) syntax`：正例方法关联4，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-a5b20840f7e5545cc243`。

依次求test并保留唯一结果，test-only返回原对象，=>只在test真时调用recipient一个参数，正文末项继承tail与多值。else按绑定身份识别且必须最后有正文；无命中返回未指定值。副作用计数为1、memv结果交length及多值正文提供正例；else在前与=>多操作数提供反例，接收器形状不因运行时分支不选而免于语法验证。

- `=> auxiliary syntax`：正例方法关联4，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-142e79dc937aa099f3c6`。

=>是cond接收器子句的辅助语法，识别依赖实际keyword绑定而非单纯拼写；词法同名变量可改变子句解释。导出身份与局部遮蔽正例核对该规则，独立辅助矩阵将裸=>和(=>)经eval要求syntax拒绝。辅助名字没有独立运行期值或过程实现，接收器在test真时才求值并接收test的单个原值。

- `else auxiliary syntax`：正例方法关联4，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-75e5d9a92c876ac9577a`。

else在cond/case等允许位置作为末尾默认子句标记，通过绑定身份识别，词法遮蔽后不再自动充当默认关键字。相应派生语法测试核对局部同名绑定，辅助矩阵拒绝独立裸引用及调用。它不是永远为真的全局变量，也不允许在任意中间子句忽略后续内容；子句位置及正文形状由具体核心编译分支验证。

- `(case <key> <case clause1> <case clause2> ...) syntax`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-6dc1da40237c4f2c681d`。

key先求一次存栈，各datum作为字面常量由CaseMatch用eqv?比较，选中正文后移除key并保留末项多值/tail；未选不执行正文。测试核对key副作用一次及遮蔽memv不影响case，并在尾矩阵覆盖普通与else子句。else未放最后和缺正文为syntax反例；不使用用户可变memv绑定来实现规范匹配，也不把equal?替代eqv?。

- `(and <test1> ...) syntax`：正例方法关联3，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-a7aaf525435a0bddcb28`。

零项and返回#t；有项时每个非末test在单值上下文只算一次，假时直接保留该#f结果，真时丢弃并继续，最后项可返回任意值数并处于tail。固定(1 3)结果3、#f绕过unbound与尾矩阵提供正例；新增直接反例分别拒绝非末零值和两值，同时确认假值短路raise及末项两值传播。该值数拒绝是明确政策，未将多值尾项限制为布尔。

- `(or <test1> ...) syntax`：正例方法关联3，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-d5944d44de25f92ef944`。

零项or返回#f；非末项Dup后由JumpFalse判断，真时原值留栈并跳末尾，假时丢弃再求下一项；最后项继承tail且不额外单值化。固定空or、空表真值以及9短路unbound核对原值，尾矩阵核对零一多值；(or (values) #t)明确拒绝非末零值上下文，不把空值束当#f或空列表。

- `(let <bindings> <body>) syntax`：正例方法关联5，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-da54252dd6ec9201847a`。

parallel bindings将正文编译成捕获外层Env的lambda，RHS在弹出形参作用域后于调用方环境计算，调用才为所有名字建立位置；初始化器看不到同let的新绑定。卫生p/q捕获和尾矩阵正例验证新区域与全部末值，重复声明和缺正文为syntax反例。左至右求RHS是当前允许的实现选择，不作为标准跨实现必须顺序；固定128绑定上限已公开为实现限制。

- `(let* <bindings> <body>) syntax`：正例方法关联5，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-321311d91a09e803f863`。

顺序绑定迭代生成逐层闭包，每个RHS在尚未加入自身名字的先前区域求值，再新建一个形参位置；跨组同名因此合法，后组遮蔽前组。卫生旧替换p/q正例最终得到42，尾矩阵含x从1重绑2并保留末值数；绑定形状或缺正文由共同语法检查拒绝。实现以迭代代码生成避免宿主递归，但仍保留与冻结JVM相同的合成嵌套额度。

- `(letrec <bindings> <body>) syntax`：正例方法关联5，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b0543ddff9fa5b0e5872`。

先在共同Env为全部名字Declare(None)，再计算全部RHS并留栈，最后才逐项Initialize；即使第一个RHS已得到1，后RHS也不可读该位置。互递归闭包10000步正例证明可捕获预先建立的位置，后RHS读x及自身set!两反例要求未初始化错误。Initialize还拒绝初始化续体重复进入；RHS当前求值顺序可确定但不放宽全部赋值前不可引用的规范限制。

- `(letrec* <bindings> <body>) syntax`：正例方法关联5，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-461f77d8daa57b13ffca`。

所有名字同区域先Declare，随后按源序逐个求RHS并立即Initialize，后面的RHS能读取前面已赋值位置，但未轮到的名字仍为None。固定x=1后y=x+2结果3，与letrec读取x失败形成语义对照；尾矩阵保持零一多值，卫生重复与缺正文反例拒绝。没有把该结构降为let*，因此后定义闭包仍能引用整个共同递归区域。

- `(let-values <mv-bindings> <body>) syntax`：正例方法关联5，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d745c490b1e06c5769ae`。

所有producer先在外层环境计算完整Bundle，然后BindValues逐组匹配固定/点尾/全rest，统一建立新Env；所有组固定与rest名字在同一唯一集合检查。正例区分外层a=9、点rest剩余(2 3)、全rest及空formals接零值；少值固定组和跨组重名反例拒绝。rest列表由原Value句柄新建spine，不将多值对象本身伪装成单个列表结果。

- `(let*-values <mv-bindings> <body>) syntax`：正例方法关联5，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b75d972f07fa934a1988`。

每组producer在前面组的区域计算，BindValues后push_assigned_scope再进入下一组，因而后组读到a=1且跨组x重绑定合法。每组内部的固定与rest名字仍必须互异，卫生重复矩阵包含同一组p/q并要求syntax。全rest与点形参卫生正例确认捕获新区域，不因顺序形式而省略值数匹配；空组集合也创建独立正文定义区域并保留末项tail。

- `(begin <form> ...) syntax`：正例方法关联5，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-3ba2084625d9ce7c1edb`。

定义区begin以expand_body的显式pending栈展开并拼接到包含BodyExpansion，不产生新的词法定义区域；空定义拼接合法，生成定义仍共享整段正文且按序初始化。正文拼接和空定义例提供正例，拼接后重复或表达式后的内部定义为syntax反例。该形式与表达式begin分别判定，不用定义区空形式的合法性去接受任意位置的空表达式。

- `(begin <expression> <expression> ...) syntax`：正例方法关联5，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-a756cb8da920acff30bc`。

表达式begin必须非空，顺序求每项并用pop_bundle丢弃非末结果，最后一项继承tail且可返回零或多个值；不得把非末序列误设为单值上下文。14个非末上下文逐项测试零/多值丢弃，尾矩阵含begin验证传递；空begin在表达式位置以及局部正文空表达式的反例拒绝。正文定义区begin另有独立声明，因此不以顶层空拼接行为覆盖此处要求。

- `(eqv? obj1 obj2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-22dbe79f9d0ce4bd48fc`。

eqv?对数值比较表示敏感等价：精确有理值相同才等价，浮点按位比较因而正负零不同，复数递归比较分量；其他Scheme对象按身份或即时值比较。迁移区分相同位置、独立分配及数值精确性，严格双参由arity矩阵核对。NaN同位模式政策属于实现选择，不把数值=关系直接套用此过程。

- `(eq? obj1 obj2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-c61a34d8c95dca7fc695`。

eq?按Value对象身份判断，同一堆位置为真、两个独立分配的同值数对象也可为假；即时布尔、字符、符号依其值身份比较，宿主引用按显式HostReference身份合同。迁移核对同位置和复制对象的差别，双参反例核对arity；不再调用Number::equivalent导致同值独立数对象错误为真。

- `(equal? obj1 obj2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-85f5d193e5e9c1ceb231`。

equal?先用eqv?比较叶值，再以显式工作栈比较pair、vector、string及bytevector内容，已见对象对防止循环结构无限展开。循环的无限展开一致即可相等，不要求共享图拓扑一致；迁移包含循环与非等价结构，arity矩阵验证双参。遍历预算和实现上限产生明确条件，不能把资源耗尽伪装为假。

- `(procedure? obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-3b1e2776dcadf1cdafae`。

单参总谓词识别primitive、host/native、closure、case-closure和continuation等可调用表示，不尝试以某一固定arity调用对象来判断。原例显式对lambda为真、符号car为假，混合对象总谓词矩阵确认任意非过程都返回布尔而不抛域异常。可调用对象的参数个数仍由实际调用检验，本谓词不承诺所有过程都接受零参数。

- `(number? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d3bc9edf850e55ae757d`。

总谓词通过vm.number识别精确有理、浮点和复数三个数对象分支，非数只返回假，不能因不支持宿主转换而误报类型异常。数塔迁移逐项核对整数、分数、零虚部复数、无穷与非数，调用形状矩阵另外核对零参及多参失败；合法非数输入与错误arity分开处理。

- `(complex? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-23c19d075a366741f408`。

complex?与number?共用完整数塔识别，实数和整数也是复数，不只检查Number::Complex存储标签；非数返回假。矩阵对complex?合法单参及arity边界实际调用，数塔共享语料核对实对象和显式零虚部表示，源码确认两谓词共用同一分支，避免把数学子类型误当存储变体。

- `(real? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-795c2ca2e9ea8cf8403e`。

real?检查数对象是否通过Number::real，精确有理和浮点包括NaN及无穷为真，显式保留的非精确零虚部复数为假；它不同于real-valued?。数塔用例固定3.0+0.0i为假而实值谓词为真，非数也返回假，arity矩阵拒绝错误参数个数，不将零虚部数值相等当实对象身份。

- `(rational? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3596d51b80377f68444b`。

rational?先要求实对象，再以精确标签或有限浮点判定；任意大精确分数不经f64转换，有限二进制浮点都表示有理数。无穷、NaN、显式复数及非数返回假。数塔正例包含精确分数与无穷反分类，公开调用矩阵检查单参合同，避免巨大精确数转无穷后错误判假。

- `(integer? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-32a28b89b54e763bcccf`。

精确有理只按约分分母为一判整，浮点要求有限且模1为零，显式复数和非数为假；不使用精确分数的浮点近似判整。直接回归覆盖极小、接近1的非整数及巨大数，数塔验证零虚部复数仍不是integer?，arity反例另核对单参边界，保留数学整值与表示类别的区别。

- `(real-valued? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-357ff650bb42d5f331a0`。

real-valued?是单参总谓词，任何非数返回#f，复数虚部为数值零即可接受，不要求虚部精确；实部为NaN或无穷仍可为真。源码先验证数对象再取分量，用b.is_zero判断而非把整个复数转f64。迁移矩阵检查全部数值类别和非精确零虚部，新增直接边界含非数、非零虚部、NaN/无穷及非精确化后的复数；空/多参数为assertion。该含义与只接受实对象的real?保持区别。

- `(rational-valued? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-9a30402e4c8d6030c2ff`。

rational-valued?要求数对象的虚部为零，实部若精确则直接为真，若非精确则要求有限；精确巨整数或极小分数不因转换为inf/0而改变原分类。非精确虚部会在构造时触发两分量转换，因此巨大精确实部经make-rectangular与0.0组合可能成为无穷，应按已转换对象返回假。独立正反例覆盖该区别、普通分数、非数、非零虚部与NaN；arity矩阵限制恰一参。

- `(integer-valued? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6b71211e77f67e073faa`。

integer-valued?先要求零虚部，再按实部数值表示分类；Exact只能检查约分分母是否为1，Inexact必须有限且余1为零。四组10进制指数的极小正负分数、1上下邻近有理数和巨大半整数均明确返回假，精确巨整数和有限整值浮点返回真。公开构造的非精确零虚部允许丢失精度，所以按转换后值分类；非数、非零虚部、NaN及无穷为假。已发现的四处旧错误保留专项失败及修复证据，arity反例另验。

- `(exact? z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-60ede003229d1dfe2f3d`。

exact?要求参数是数，精确有理为真、浮点为假，复数递归要求两个分量都精确；非数产生assertion而非返回假。转换迁移同时核对精确和非精确复数、负零精确化，调用形状矩阵在每个参数位置放入非数并检查arity，不能通过打印形式推导精确性。

- `(inexact? z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-9c7df9d42a4cd3247c39`。

inexact?在已验证数域上取is_exact的反值，因此与exact?互补，包含有限浮点、NaN、无穷及非精确复数。非数和错误参数个数必须抛条件，不能套用number?的总谓词政策。转换正例及全部调用形状反例共同核对，共享实现仍分别保留两个公开声明的语义审查记录。

- `(inexact z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-2d3be4fe38b87ed4bfd8`。

转换递归处理复数分量，实数通过精确有理到binary64舍入；已有非精确值保留其数值与负零。超范围可成为无穷，次正规和中点遵守二进制舍入。迁移核对分数与复数转换，独立数值测试检查中点上下、最小次正规及溢出；单参数和非数域由公开矩阵验证。

- `(exact z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-454e4525b46aca495023`。

有限浮点转为表示原binary64值的精确有理数，负零转精确零；复数逐分量转换并按精确零虚部折叠。已有精确值数值不变，NaN和无穷无法精确表示而抛assertion。原Java随机序列一万次二进制往返及复数迁移为正例，非有限实数和非有限复分量为拒绝反例。

- `(= z1 z2 z3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-254445de1e71d79f7c6c`。

至少两参数，先验证全部参数为数，再比较相邻值；复数按实虚分量数值相等，精确与有限浮点用精确二进制有理比较。NaN导致假，正负零数值相等；前一对已假也不跳过后续非法参数。原比较迁移核对精度和NaN，尾部非数矩阵证明完整域校验。

- `(< x1 x2 x3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-11aec0c34287b695de14`。

严格递增判断至少两实对象，先对所有数执行real检查再作相邻Less比较；精确大数与浮点通过精确有理比较保持次序，NaN无序返回假。即使首对不是递增也拒绝后续非法值，比较迁移与尾部域反例实际覆盖，复数不能仅凭零虚部通过实对象合同。

- `(> x1 x2 x3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-9e161971982aa83fdfef`。

严格递减使用相邻Greater关系，参数下界二且全部必须为实对象。Number::compare对精确有理与浮点混合保持原值精度，非有限值按无穷次序和NaN无序处理；先收集验证再判关系保证早假后的错误仍触发。比较正例和每种关系的尾部非数反例共同验证此公开入口。

- `(<= x1 x2 x3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-5e93052ceb0f185f0753`。

非递减关系接受Less或Equal，NaN的None不能视作相等，正负浮点零按数值相等处理。全部参数先检查数域和实对象，至少两个输入；任一已假关系不能隐藏末尾非法值。精确混合比较迁移和晚参数错误矩阵覆盖此分支，不以浮点舍入后的大小替代精确原值比较。

- `(>= x1 x2 x3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f2ace362eb18066b54a9`。

非递增关系只接受Greater或Equal，任意NaN比较返回假；无限精确数仍直接按有理比较，和正负无穷的关系单独分类。arity和全参数实对象检查发生在关系计算前，测试涵盖原比较表及所有关系的早假尾部非数，避免利用短路掩盖应该抛出的assertion条件。

- `(zero? z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7a51ee242a3cbe597eeb`。

zero?接受整个数域，精确有理检查零分子、浮点正负零都为真，复数要求两个分量都为零；NaN不是零。它不强制real合同，也不把极小精确数转浮点后当零。符号分类正例含0.0-0.0i和巨大精确数相关场景，调用矩阵验证非数及错误arity必须拒绝。

- `(positive? x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-523272a107bb95b07602`。

positive?先要求单个实对象，再用原数与精确零比较Greater；巨大或极小精确有理数不经过f64，正无穷为真，NaN和有符号零为假。原符号迁移覆盖小于binary64最小量级的正精确分数，调用形状矩阵检查非数和arity，保持与零虚部复数实值谓词的区别。

- `(negative? x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-16ffb96cb16d2929faca`。

negative?使用与精确零的Less关系，极小负分数不会因下溢负零而漏判；负无穷为真，NaN及负零为假。它只接受实对象且严格单参，原符号迁移固定巨大分母负有理数分类，错误输入和参数个数由公开矩阵逐入口核对，不用符号位代替数学负值判定。

- `(odd? n) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-03af0a5f17c9652b4ec4`。

odd?接受精确整数或有限整值实浮点，后者先还原二进制精确整数再模二；负奇数与任意大整数正确分类。分数、非整浮点、无穷、NaN及显式零虚部复数抛assertion，不能截断后判断。原符号表覆盖负整值浮点和巨大奇数，整数域反例逐类核对拒绝条件。

- `(even? n) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7b0c10284a92922de8cd`。

even?在验证整数域后检查任意精度整数模二为零，整值有限浮点先精确转换；正负零都是偶数。合法输入上与odd?互补，但不接受分数和非有限数。巨大精确偶数正例及五类非法整数域反例验证实际入口，arity另受共享单参检查，避免宿主整数宽度截断。

- `(finite? x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-b0ad8a7708d88f4eef55`。

finite?只接受实对象，所有精确有理数直接为真，不因转binary64可能溢出而返回假；浮点使用is_finite，NaN和正负无穷为假。原符号分类含10的1000次方这一超浮点范围精确整数，调用形状矩阵验证非数和arity，源码确认标签分类在近似转换之前。

- `(infinite? x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f4da64a3c79b4295c297`。

infinite?要求单个实数，仅原对象为Inexact且is_infinite时为真；精确大数永远为假，NaN也为假。符号与IEEE迁移核对精确超范围整数、浮点无穷和运算产生的无穷，参数矩阵拒绝非数及错误arity，不以数值转浮点后的结果替代原对象有限性。

- `(nan? x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-210ed60d9368f1717004`。

nan?仅对原实浮点NaN为真，精确有理、有限浮点及无穷为假；调用之前执行数域和real检查，因此复数不能因为as_f64返回NaN而误判。符号与IEEE迁移包含显式NaN和无穷相消、零除零，公开调用矩阵核对非数及arity，保持表示域错误和NaN分类的边界。

- `(max x1 x2 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6681de8700530261aa03`。

max至少接受一个实对象，全部验证后按精确比较选择最大值，存在非精确输入时结果非精确；NaN传播策略与JVM一致。迁移核对4与3.0产生4.0、无穷和精确分数，专门反例在NaN前后放非法值证明未短路漏检，空参数由arity矩阵拒绝。

- `(min x1 x2 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f989e873448dc08c9aaa`。

min先验证所有输入为实对象，再按Less选值，精确分数直接比较而非浮点近似；任一输入非精确则输出转换为非精确，NaN按既有JVM策略传播。正例含分数和负无穷，NaN专用反例覆盖多个位置及非数和复数，调用矩阵另外拒绝零参，不能由NaN提前返回避开域验证。

- `(+ z1 ...) procedure`：正例方法关联9，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-fb9bcf35e914524f240b`。

加法零参返回精确零，单参保留数值，多个输入按顺序计算并保持精确有理及复数分量；混合浮点运算按JVM政策先避免精确操作数的过早舍入。独立i128约分分数与笛卡尔复数模型核对真实值，原迁移保留有符号零和可变参行为，非数位置矩阵拒绝非法输入。

- `(* z1 ...) procedure`：正例方法关联9，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3acd083812c093ebb9ff`。

乘法零参为精确一，逐操作数执行精确或混合运算，复数采用笛卡尔积并按number_bits限制结果。独立分数和复数模型分别用i128交叉乘法生成期望，公开可变参迁移检查空及单参，完整域矩阵保证即使已有零也验证后续非数，IEEE零乘无穷仍按非精确运算产生NaN。

- `(- z) procedure`：正例方法关联9，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7b30beee3f1bc236039f`。

单参减法直接调用negated，精确有理取相反数，浮点翻转符号包括正负零，复数两个分量分别取反；不通过从精确零相减实现，以免破坏有符号零。可变参原测试包含单参负号政策，公开矩阵拒绝零参及非数，源码分支确认它与多参左折叠的实现明确区分。

- `(- z1 z2 ...) procedure`：正例方法关联9，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-363e3f17a4d72ffb86ea`。

多参减法以第一个数为累积值按从左到右减后续数，精确有理及复数保持精确分量，混合数沿统一数值运算政策。两个独立模型实际核对分数差和笛卡尔分量差，公开形状矩阵逐位置注入非数；全部操作数先取数对象，不因前面运算结果而跳过后续类型验证。

- `(/ z) procedure`：正例方法关联9，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-5f9ae3c38d31ae6dd479`。

单参除法从精确一开始除以唯一输入，精确非零数得到约分倒数，复数沿统一复数除法，非精确零按IEEE产生有符号无穷。独立分数回归专门拒绝精确零的单参倒数，原可变参迁移核对合法倒数，矩阵拒绝缺参和非数；精确除零与非精确除零政策分别保留。

- `(/ z1 z2 ...) procedure`：正例方法关联9，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-eb795fa6f1f0c9c4684c`。

多参除法左结合，精确有理结果约分，精确复数除法以模平方构造实虚分量，数值预算限制巨大结果。独立分数及复数模型生成不含零除数的期望并另验精确零拒绝，公开矩阵验证所有输入域；浮点IEEE特殊值与精确除零条件不混用，也不通过浮点近似比较精确商。

- `(abs x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-30f3c007815c56c2af8a`。

abs严格单个实对象，精确有理取绝对值保持精确，浮点取绝对值保持非精确并将负零变正零；负无穷成为正无穷。原符号极值迁移固定负分数和负无穷结果，参数矩阵验证非数和arity，复数应使用magnitude而不能借由零虚部绕过real对象要求。

- `(div-and-mod x1 x2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-60287e0a8b1a199bee35`。

欧几里得除法同时返回q和r两个值，满足x1=x2*q+r及0<=r<abs(x2)，负除数采用朝正无穷商调整。有限浮点先还原精确有理再计算并保持非精确传播，独立区间模型遍历500组正负分数并核对两返回值，零除数和非有限被除数矩阵验证拒绝条件。

- `(div x1 x2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-363b53827f14b00e474b`。

div只返回欧几里得商，负除数时向正无穷取整而不是一律floor，使配套余数保持非负且小于除数绝对值。独立分数区间模型同时验证正负被除数和除数，混合表示迁移核对非精确结果，零除数、非有限被除数及复数反例实际执行，不与R5RS quotient朝零策略混同。

- `(mod x1 x2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d9f23f631f7c7157417b`。

mod返回欧几里得余数r，符号与除数无关而始终落在非负半开区间，精确分数参与时仍可为非整数有理数。独立模型按除数绝对值构造区间及余数，覆盖500组正负分数，原迁移另验非精确传播；三种零除数和不合法实对象反例保证不使用宿主整数取余替代此合同。

- `(div0-and-mod0 x1 x2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8ad050c4bb7875fcda27`。

平衡除法从欧几里得结果调整，若2r>=abs(x2)则余数减绝对除数、商按除数符号进一，区间为负半值包含而正半值不包含。同时返回q和r并保持精确性传播；独立区间模型检查等式及半开端点，非有限被除数、零除数及复数错误由专门域矩阵核对。

- `(div0 x1 x2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e54e515871b155141dfd`。

div0只返回平衡商，其半值选择由余数区间决定，不是round最近偶数规则；除数为负时进位方向随之反转。500组独立正负有理区间模型核对商，原混合表示迁移保持非精确输出，所有零表示和非法被除数反例拒绝，不能用单个宿主浮点舍入函数替代该定义。

- `(mod0 x1 x2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-1477fdd3ad400f4b95d1`。

mod0返回平衡余数，满足-abs(x2)/2<=r<abs(x2)/2，正半值必须映射到负半值，且保持原商余等式。独立分数模型与双返回值入口一起核对真实结果，混合浮点保留非精确性；零除数及不满足实对象域的参数反例验证拒绝，不能按被除数符号套用remainder语义。

- `(gcd n1 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-ceff626571451eba9aea`。

gcd接受零个或多个整数，空输入为精确零，结果非负；有限整值浮点按精确二进制整数计算，有非精确输入则结果非精确。独立Euclid模型检查300对正负整数，另核对得到一之后仍验证后续非法值，非整数、NaN、无穷和显式复数拒绝，不能凭早期最大公约数一短路漏检。

- `(lcm n1 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-fcc9d7f765af9f34d8ce`。

lcm空输入为精确一，用先除gcd再乘的任意精度公式生成非负结果，包含零时为零但仍需验证全部后续整数。300组独立Euclid与积公式核对实际结果，非精确污染迁移另验表示；专门反例含(lcm 0 #f)及分数、非有限、复数输入，不能用零吸收提前返回跳过域错误。

- `(numerator q) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-382a9de592a581671e57`。

numerator对精确有理取约分后的有符号分子；有限实浮点先转表示二进制原值的精确有理，再将分子输出为非精确整数。独立模型核对约分与负号，转换迁移检查原binary64值；无穷分子请求和非数域反例被拒绝，不能用十进制打印分数替代二进制精确展开。

- `(denominator q) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-a7885018fa130a5e17f4`。

denominator返回约分后的正分母，精确输入保持精确，有限浮点先精确还原后输出非精确分母；整数的分母为一。独立小分数模型验证符号规范化和约分，binary64转换迁移核对浮点有理部分，NaN及不满足有理实对象的输入拒绝，不因分子为零忽略参数域。

- `(floor x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8bd616f3ebbc342a9be8`。

精确有理先向零整除，负余数时减一实现向负无穷取整，保持精确；浮点调用libm::floor保持非精确及IEEE非有限分类。独立i128模型遍历正负97个分子和12个分母，另有浮点舍入迁移；公开矩阵核对单参和非数域，不能直接用Rust整数截断替代floor。

- `(ceiling x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-2837f47ca52ec065ca07`。

精确分数向零求商后只在正余数时加一，实现向正无穷取整并保留精确性；浮点使用libm::ceil。独立整数模型用负数floor的对偶计算期望，遍历正负分子及多分母，与实现分支不同；浮点迁移和公开单参非数反例共同核对，负数不能一律商加一。

- `(truncate x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e642ffe9ac554b616674`。

truncate精确分数直接使用朝零整除结果，浮点用libm::trunc并维持非精确表示；该过程与floor在负非整数上不同。独立小整数模型遍历正负分数直接按i128朝零除法核对，浮点舍入迁移覆盖非精确路径；arity和非数拒绝由完整调用形状测试验证。

- `(round x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-c541e29364a8c1052d30`。

round比较绝对余数两倍与分母，中点时仅奇数商向分子符号方向进一，实现最近偶数舍入；浮点调用libm::rint而非宿主round的远零中点策略。独立模型遍历两侧半整数及负数，浮点迁移另测tie，公开矩阵验证单参和域错误，精确结果仍是精确整数。

- `(rationalize x1 x2) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f3eb3b540f30674cd61f`。

rationalize在x加减容差绝对值的闭区间内用连分数选最简有理数，先按原对象分类NaN和无穷，精确巨大数不能因近似溢出走特殊分支。独立最小分母穷举验证200组正负容差，另有极端精确值迁移；两参数域及arity由矩阵核对，连分数深度限制作为实现资源政策公开。

- `(exp z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7e1df9cb41767799e6d1`。

实数exp调用确定性libm::exp，复数返回非精确近似并保留复数表示。有限大实部按ln2高低位规约，把三角因子拆为尾数与指数后恢复尺度，避免exp(710+pi/4*i)的中间溢出；无穷NaN及零符号保留专门分支。用户批准的独立JVM补丁使用对应StrictMath和尺度算法，正式三端338复数、8218普通、80特殊输入通过，另完整共享1068通过；基础迁移及非数arity矩阵保持。旧溢出与末位失败原件保留，有限证据不证明全域正确舍入。

- `(log z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-1c3afd049948e75d4f2a`。

log精确正数以位宽缩放或精确减一后的log1p避免上溢下溢，负数与复数采用主值log模长加i相位，负零虚部决定割线方向。原主分支和极端负数测试核对符号，精确零所有表示在运算前拒绝；非精确零的IEEE结果单独保留，不将精确极小正数误当零处理。

- `(log z1 z2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-def87e57df8044da566e`。

双参log先校验两数，再按log(z1)/log(z2)求值；任一负数或复数走复数主值除法，缩放保持极大极小精确分量，分母负零虚部的支路不能丢失。迁移核对8以2为底及极端负底、分数分子，反例对两个参数的精确零逐一拒绝，不只检查首参数。

- `(sin z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-1de4e46c9effbe2992b3`。

实数sin采用移植fdlibm的确定性内核和参数规约，复数按sin(x)cosh(y)+i*cos(x)sinh(y)计算；零及无穷NaN分类由原迁移核对，调用矩阵拒绝错误域和arity。用户批准独立JVM补丁将普通入口改为StrictMath.sin，正式8218固定输入逐位通过，完整共享程序另有证据；旧硬件Math内建差异保留在历史失败，不把有限样本推广为所有实数或复数输入证明。

- `(cos z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-b3f2fef8cc04fb07c1ec`。

实数cos及复数cos(x)cosh(y)-i*sin(x)sinh(y)共用确定性fdlibm正余弦实现，零输入结果为一。公开参数矩阵验证非数和arity。两个巨大binary64反例与旧默认Math.cos相差末位，用户批准独立参考补丁改用StrictMath.cos后，8218普通cos输入及含原反例的完整1068共享程序通过。专用flcos证据与本入口分开，旧失败保留，有限复审不代表所有输入正确舍入。

- `(tan z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e307261a03aabc2e0316`。

实数tan调用libm内核，复数使用复数sin除以cos，除法按二进制指数缩放并对大分子先除四，避免商有限时的中间加法溢出。原基础函数迁移检查tan零恒等式，公开形状矩阵核对单参和非数域；极点附近误差及sin/cos双溢出仍受整体数值验收约束，不能以已修复除法扩大为完整复平面保证。

- `(asin z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6749e24b2cc5cc10fe4d`。

实对象绝对值不超过一时用实asin，超过一或原复数进入Hull分区算法，以r/s/a/b计算主值并在极大或极小分量处使用渐近式，避免朴素平方溢出和相消。原迁移核对asin零及形状拒绝，新增直接回归核对正负极大虚部、近轴极小虚部和解析误差；Apache1.2来源与Boost许可保留。有限边界专项不等于全复平面逐位舍入证明。

- `(acos z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7d94214d4840b40f80cd`。

实acos在闭区间负一到一调用实内核，区间外或复数使用Hull分区算法，独立计算实部而非pi/2减asin，保留2+1e-300i的极小正实部。共享asin的尺度分支和虚部计算，对负实部用pi-re，虚部翻转输入符号；原形状/非法域和新增正负极值、近轴大小回归分别核对。NaN、无穷与有符号零分支按Apache1.2适配，仍需更广输入专项，不能由有限样本推导全部正确舍入。

- `(atan z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-c35d19bd1242cacb9c83`。

单参atan允许数塔输入，实对象用libm::atan，复数按-i*atanh(i*z)求主值；atanh用log1p、补偿分母及大小量分区避免两个近等复对数相减丢失小分量。新增1e308及1e-300的正负纯虚输入核对有限性、符号与非零值大小，原调用矩阵逐参数验证非数错误；一参复数与双参实对象域保持分开。该算法与来源审计不声称全部输入逐位舍入已证明。

- `(atan x1 x2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-0152024d99e12748e9dd`。

双参atan要求两实对象并按atan2(y,x)保留象限，不直接计算y/x后atan；有限精确数共同按位宽缩放，零输入保留原有符号，非有限分支对精确数只取符号代理。原迁移验证正y零x落在pi/2附近，公开矩阵逐参数验证非数错误，源码另核对不同于单参复数的域约束。

- `(sqrt z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-bb997d50ff250a0227b4`。

精确有理分子分母均完全平方时返回精确根，否则按偶数位宽缩放后再开方，避免输入先溢出而根本可表示。负实数返回非负虚部主根，复数按尺度和原虚部符号恢复分量。独立大整数开方oracle覆盖十三种极端指数，负根测试核对主支；公开矩阵拒绝非数及arity。

- `(exact-integer-sqrt k) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-c227f70691f2b420168f`。

仅接受非负精确整数，同时返回s和r两个精确整数，满足k=s*s+r且s*s<=k<(s+1)*(s+1)，不能丢掉余数。独立回归检查150个512位输入的等式、非负性和上界；反例明确包含负整数、非精确整值数、精确分数和复数，公开arity另由数值形状矩阵覆盖。

- `(expt z1 z2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-285499b07e8a5eb4ab94`。

精确底数加精确整数指数走平方求幂，负指数取倒数并受65536指数限制；其他输入按复数主对数和精确相位规约，保留接近整数的微小相位。独立幂表、极大相位偏移及零底数政策测试核对真实值，错误源位置与同Engine复用另验；未定义零幂抛实现条件而不是伪造数值。

- `(make-rectangular x1 x2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-ee743decf22cafa3fd40`。

两实对象构造直角形式，精确零虚部折叠到原实部；否则任一分量非精确时两分量共同非精确化，非精确零虚部仍保留复数表示。原几何和转换迁移核对分量及精确性，公开矩阵检查双参和两位置非数；不能把精确极小实部与0.0组合后仍按原精确数分类。

- `(make-polar x3 x4) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-786b271c6ba2d9c79350`。

make-polar要求两个实对象，精确零角度直接返回半径保留其精确性，否则以r*cos(theta)、r*sin(theta)构造非精确复数。原几何迁移验证半径二精确零角度与实数二一致，公开双参矩阵核对arity及两侧非数；负半径按公式处理，不额外施加标准没有要求的非负半径限制。

- `(real-part z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-ecfb1e520e48fb5a8555`。

real-part对复数取保存的实分量，对实数返回其数值，分量精确性和浮点负零由原表示保留；不得先转整个复数为浮点。几何迁移核对3+4i的实部及转换后的精确分量，公开矩阵验证单参数和非数域，源码parts只克隆既有分量，没有重新进行近似计算。

- `(imag-part z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-339dbe1960a8b465ccc4`。

imag-part对复数返回已有虚分量，实数返回实现规定的精确零；显式复数非精确负零虚部保持原符号，影响后续主支计算。原几何测试核对3+4i的虚部为四，转换迁移检查分量精确性，单参及非数错误由公开矩阵核验；不根据实数是否非精确擅自把零结果改为0.0。

- `(magnitude z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-062525a73b30fa19e178`。

精确数的模长先以精确分量平方求和再sqrt_real，可精确开方时保留精确，否则缩放求近似；非精确数用hypot减轻平方溢出，并遵守无穷与NaN组合政策。几何迁移核对3+4i、7+24i及inf/nan模长，根oracle核对缩放路径，公开矩阵验证单参和非数错误。

- `(angle z) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-fa591494b4b2f7b36eaf`。

angle取数的实虚分量并调用共同缩放atan2，返回非精确主相位，保留负零虚部对负实轴方向的影响；精确巨大分量不单独转无穷后丢失比例。基础主对数用例核对同一相位路径，公开形状矩阵实际调用angle 2+3i并验证单参非数错误，零值相位的实现政策和全域精度仍有独立验收边界。

- `(number->string z) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f9107395368b65871254`。

默认十进制将精确整数/有理数和非精确实复数写成可读回的数值文本，分量保持精确性、负零及非有限类别。独立舍入区间模型检查最短小数、所有binary64指数邻域和固定随机样本；全数值调用矩阵拒绝非数值及错误arity。结果是新可变字符串，打印搜索按预算计费，不能用宿主默认Display替代项目确定性表示。

- `(number->string z radix) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-93fe0e7df60617347b1d`。

显式radix只允许精确2/8/10/16，精确整数与分数按该基数输出，非十进制非精确数保留统一#i前缀及复数分量政策。原测试逐基数对有限/非有限实复数往返，NaN按类别而非身份；调用矩阵拒绝非法基数和类型。不能把宿主32进制等扩展悄然接受，也不在每个复数分量前重复添加不合法的数值前缀。

- `(number->string z radix precision) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-e2864b6427a974b748e6`。

三参数precision是正精确整数且只用于十进制非精确数，描述能读回原值的最小有效宽度，不简单等于小数位数。直接模型和全部指数舍入区间核对每个实复数分量与次正规双重舍入；原反例拒绝0、非精确precision、精确z和非十进制。合法但超实现能力的宽度使用restriction，不用格式化失败或随意截断隐藏限制。

- `(string->number string) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f2ae8193d2e4c7f32360`。

一参以默认十进制及显式数值前缀解析整个字符串，合法精确/非精确复数保留相应值，非数值语法返回#f。原复数往返与非法文本测试区分返回假和类型/arity错误，底层复用Number解析器。仅Reader词法错误转换为假，资源、取消和固有限制继续传播，不能用捕获所有错误返回#f掩盖预算或内存故障。

- `(string->number string radix) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f1f2a746340c4802047a`。

显式基数接受精确2/8/10/16并用于无基数前缀文本，字符串内显式前缀按统一数值语法处理。原测试四基数往返实数与复数，覆盖非有限和负零；全调用矩阵拒绝非法基数、非字符串与错误arity。非法数值文本仍返回#f，基数参数本身错误应抛assertion，不把宿主解析失败和语言参数域混为同一个布尔结果。

- `(not obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-08db9da22a313609e9eb`。

严格单参并返回Value::truth的反值，只有#f映射为#t，其余值均为#f；没有以空表或零作为假。十一类对象的map not有完整明确预期，if空表的分支反例另排除把Nil等同false。过程可接受任何值，不以非布尔作为参数域错误；多值操作数仍受普通单值应用上下文约束。

- `(boolean? obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-36a59d857885625f7944`。

单参总谓词，仅Value::Boolean两种值为真，不检查对象的条件真值。固定十一类输入逐项得到两个#t和九个#f，数值零、空表、字符和过程的假结果不抛异常。该谓词不执行被检查过程、不访问pair内容，也不把库中名为true或false的符号当作布尔值。

- `(boolean=? bool1 bool2 bool3 ...) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-20ad38aad6aea0f88a68`。

至少两个参数，先遍历全部参数确认Boolean，再比较相邻值，全部相同才真。三真、两假及真假混合有明确预期；(#f #t 1)即使前两值已不相同仍必须拒绝第三个非布尔，不能以all比较短路跳过域验证。返回为布尔而非原实参，与and/or返回原真值的语义分开。

- `(pair? obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-3c4fa5e57e1c73da2efb`。

pair?是总谓词，仅堆对象为Pair时返回真，不要求cdr是列表，因此点尾及循环pair也为真；空表和其他即时值为假而不抛类型错误。基础对象总谓词迁移核对多种值类别，单参数矩阵拒绝零参和多参；不能借用list?的完整结构遍历来实现pair?。

- `(cons obj1 obj2) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-5f71f4127c09d08b833e`。

cons接受任意两个Scheme值，分配新的可变Pair，car和cdr保留传入值的身份；第二参数无需是列表。构造迁移检验新spine与共享元素及尾部，双参矩阵核对缺参与多参错误，分配由受管堆和预算约束。它不能复制聚合实参内容，也不能因为实参来自字面量就把新pair标为不可变。

- `(car pair) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-a2cb1bf85ae9f1ef73ba`。

car只检查输入是pair并返回首字段原Value身份，不要求完整列表，也不遍历cdr。构造别名迁移保证嵌套可变元素仍为同一对象，typed域矩阵拒绝空表及非pair，单参形状矩阵检查arity。借用读取后只克隆句柄而非深复制，所以点尾及循环结构的car也可正常读取。

- `(cdr pair) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-0bb01ee5ec54cb318da8`。

cdr返回pair第二字段原身份，可为任意值而不只列表，不验证后续完整结构；对空表或非pair产生assertion条件。列表构造迁移核对尾部共享和修改可见性，域矩阵及arity矩阵验证错误输入。读取不应因尾部有环而失败，也不能为了返回列表形式额外复制或规范化尾部。

- `(caar pair) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-c940bab2113e5df7751a`。

caar是car(car(pair))，通用组合访问器从名称右向左解释a/d，每一步必须为pair，只返回叶值原身份。独立深度五pair树模型枚举所有二到四级路径并核对值，另对空表这一非pair入口验证拒绝；标准声明只列部分代表名字，但实际全部28个组合过程均执行该模型。

- `(cadr pair) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-75f8380d93b3078bb405`。

cadr先cdr再car，等价car(cdr(pair))，名称解析必须从右到左，不能按文本顺序先car。独立pair树模型枚举全部28路径以检验方向和深度，并以空表验证非pair入口条件；通用分支严格单参且不要求完整proper list，所以点尾结构只要目标访问路径有效即可。

- `(cdddar pair) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-5df80d7ac3e2e0f4c7f3`。

cdddar等价cdr(cdr(cdr(car(pair))))，名称四层从右侧a开始，再取三次d，每层验证pair。独立树模型生成期望叶值而不调用Scheme组合访问器，覆盖该路径及所有同深路径，另以空表验证非pair入口拒绝；源码每层复用pair验证，不把最终任意叶值误要求为列表。

- `(cddddr pair) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8eb49d38f21693ad3ae1`。

cddddr执行连续四次cdr，前四节点必须为pair，最终返回值可以是点尾或其他任意对象并保留身份。通用访问器深度限制二到四，独立树模型遍历四层全d路径及全部28路径并验空表入口拒绝；它不同于先验证完整列表的length，不应读取第四次之后的尾部。

- `(null? obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9b4dc3388079e8677128`。

null?只对Value::Nil为真，是所有Scheme对象上的总谓词；#f、空向量、空字符串与空表互不混同，空表仍为Scheme真值。总谓词迁移同时核对类型分类与唯一假值，公开形状矩阵拒绝错误参数数量，源码不读取堆和不遍历列表，因而不会把非空循环pair错认为空表。

- `(list? obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-fd7c3e137f6ad47ad831`。

list?以elements检查有限proper list，空表为真、点尾和循环为假；只将Type结构错误转换为假，取消及Resource错误必须传播。迁移核对总谓词类别及循环对象，参数矩阵核对单参；实现百万元素上限单独作为已发布限制，不能据此宣称任意有限列表都可执行，也不能吞掉宿主预算耗尽。

- `(list obj ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-bd7c03e2949d27e1b05f`。

list支持任意参数数量，零参为空表，按原顺序构造全新可变spine并保留各元素对象身份。由于所有值和数量均合法，反例针对不应出现的深复制或spine复用而非杜撰类型错误；三项原构造迁移核对元素别名、新列表位置和尾部语义，分配失败仍由受管资源机制报告。

- `(length list) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-b9ff800257e04006470d`。

length必须遍历完整proper list，返回精确非负整数，空表长度零；点尾及循环不能仅计算已见前缀后返回。构造迁移核对列表结构和长度，typed及arity矩阵验证不满足列表域和参数个数，遍历每步计费并受元素限制。它不能复用list-tail的只检查所需前缀政策。

- `(append list ... obj) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-0780ff2de88e53a183c6`。

append零参为空表，末参数允许任意值且原身份作为结果尾部保留，之前参数必须是proper list并复制其spine，元素对象继续共享。原构造迁移检查点尾、新spine及尾部身份，typed反例检查非末参数非法结构；单参直接返回原末参数，不应强制检查它为列表或深复制其内容。

- `(reverse list) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-440fcc9c983e6e91e692`。

reverse读取完整proper list到工作序列，倒转顺序后分配新可变spine，不改变原列表且保留元素身份。构造迁移核对倒序及别名，typed和arity矩阵拒绝点尾、非列表和错误参数个数；空表返回空表，循环列表在完整遍历时拒绝，不能原地修改输入pair的cdr。

- `(list-tail list k) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-7eebc637cfed3757b0c3`。

list-tail只检查走过的k个pair，k为零可返回任意原对象，走完后的尾部允许点尾或循环且保持原身份。索引必须非负精确整数并满足20位固有上限及宿主限制，不能先转换usize后漏掉巨大值。前缀正例和巨大/非法索引反例验证，不预先调用elements检查整个列表。

- `(list-ref list k) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-25f5b4c504a4a9ad3966`。

list-ref先按k次cdr到目标位置，再要求目标本身为pair并取car，所以比list-tail多检查一个pair而不检查后续尾部。有限索引可访问循环或点尾前缀，元素原身份保留；索引域及20位实现上限与list-tail一致。原前缀场景分别核对成功和过短失败，巨大索引及arity反例保持。

- `(map proc list1 list2 ...) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9e86f081be03dbb7eddd`。

map在本实现选择从左到右调用回调，先验证至少一个proper列表及等长，再检查过程，逐组heads调用且要求单值，建立新结果spine保留元素身份。多列表和续延重入正例检验顺序与旧结果不被覆盖，回调arity/多值及不等长反例拒绝；十九组专项另修复缺输入、检查顺序与条件载荷，不把本实现的调用顺序选择说成标准唯一要求。

- `(for-each proc list1 list2 ...) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-59c04bce3427de70962d`。

for-each按输入列表顺序逐组调用过程，忽略回调返回值束并返回未指定值；至少一个proper列表且各列表等长。副作用日志正例核对左到右，多值回调正例核对丢弃结果，缺列表及不等长反例拒绝。修复后检查顺序与JVM一致，先验证列表再验证过程，真实Scheme调用保留原动态handler和续延环境。

- `(symbol? obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-060296e4f5ed378e9ab8`。

单参总谓词以Value::Symbol判断，内部Arc名称共享不改变语言类别；字符串和字符即使文本相同也不是符号。原类型矩阵逐对象调用总谓词保证结果为布尔，符号转换往返例确认运行时创建名称仍使用同一符号值表示。名称的大小写与正规化策略属于比较/转换，不由本谓词进行文本推断。

- `(symbol->string symbol) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-3af848bb16cce4e86c7f`。

单个符号参数转换为同标量名称字符串，包含补充平面字符；实现每次分配不可变String，不暴露Arc内部存储或附加quote转义。原可变输入修改后名称仍保持A及emoji，非符号拒绝，返回名称修改被assertion拒绝。返回不可变是明确项目策略，不要求任意Scheme实现采用相同分配或eq?结果。

- `(symbol=? symbol1 symbol2 symbol3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-158067aac74ea141770c`。

至少双参，先确认全部Value::Symbol，再按名称精确比较；不同Arc但同标量序列仍相同。三个a、a与b、大小写A/a及预组合/组合重音各有明确结果。('a 'b 1)不能因前两者不相等而跳过第三项域检查，原guard要求assertion；比较不会折叠大小写或执行Unicode正规化。

- `(string->symbol string) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-746487f3e6d278ba111f`。

单参字符串先读取标量并形成独立名称Arc，后续string-set!不改变已有符号。两个相同名称字符串得到eq?符号，大小写及组合方式不同仍不同；非字符串符号输入被拒绝。实现不使用永久全局驻留表，符号按名称相等而存储可回收，不把这一内部策略错误表述为返回新语言身份。

- `(char? obj) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-58d1989e3e49b391b26b`。

单参总谓词只识别Value::Character，数值码点、单字符字符串和名称相同符号均保持各自类别。底层Rust char排除代理码点，对合法字符不再做额外ASCII限定；类型矩阵含字符及十类非字符，总谓词均正常返回布尔。字符构造与integer->char的标量边界独立复审，不能用本谓词正确性推导全部字符转换已证明。

- `(char->integer char) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-7b866d346b1167e8aa34`。

char->integer只接受一个Character，返回其Unicode标量值的精确整数，不使用UTF16代理项或UTF8首字节。独立标量表覆盖零、ASCII边界、代理区两侧、补充平面及最高标量；类型域矩阵检查非字符，arity矩阵检查缺参与多参。往返测试是边界抽样，不声称逐个穷举所有字符。

- `(integer->char sv) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-4edfcbe26162e04e5256`。

integer->char先要求精确非负整数并限制到10FFFF，再用char::from_u32排除D800至DFFF代理区，返回对应Unicode字符。独立标量边界表核对成功往返，迁移反例拒绝负数、两端代理、越界大整数、1.0、分数及布尔。不能因为非精确数的值为整数就接受它，也不能截断大整数。

- `(char=? char1 char2 char3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-29b263a1505d7608bae3`。

char=?至少接受两个字符，先把全部实参验证为Character，再比较所有相邻标量是否相等。三参相同字符给出真；带非字符的第三参产生assertion条件，即使前两参已经不相等也不跳过类型检查。arity矩阵拒绝零参和单参，比较不进行大小写折叠或Unicode正规化。

- `(char<? char1 char2 char3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-0401b7543d43a3eb90ab`。

char<?对至少两个已验证字符按Unicode标量序比较所有相邻项，必须严格递增。E000、10000及10FFFF的正例特意区分标量序与UTF16码元序；逆序前缀后放非字符的反例仍须报类型条件。实现先收集全部字符再比较，不把补充平面拆成代理项，不使用区域设置排序。

- `(char>? char1 char2 char3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-b07418c0ebd508a9393e`。

char>?要求至少两个字符，按标量值严格递减，全部相邻关系成立才返回真。正例为z、b、a三参链，反例逐个比较过程检查第三参为整数时的assertion条件；arity矩阵核对不足两个参数。实现共享关系分派但使用Greater分支，不能把严格比较改成允许相等。

- `(char<=? char1 char2 char3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-7c5b77c79813a460f49a`。

char<=?使用Unicode标量的非递减关系，至少两个参数，允许相邻字符相等。三参a、a、b核对相等边界与后续增长；类型反例检查所有参数为字符，形状矩阵拒绝缺参。源码先验证完整参数列表，因此前部比较为假不会吞掉后部非法类型，也不对字符执行大小写转换。

- `(char>=? char1 char2 char3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-016f9db319f1118a1a03`。

char>=?使用Unicode标量的非递增关系，至少两个字符，允许相等而不允许后继变大。b、a、a的三参正例覆盖下降与相等；第三参为非字符的逐过程反例及arity矩阵覆盖类型和形状错误。原始大小写按码点参与比较，不能借用char-ci>=?的折叠逻辑替换本过程。

- `(string? obj) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-85a00f2c5ed096dd3434`。

string?是单参总谓词，仅堆对象为String时返回真，其他即时值和聚合对象返回假；可变性不影响字符串分类。基础对象分类矩阵覆盖字符串、字符、向量、字节向量等，arity矩阵拒绝零参和多参。它不读取或复制字符串内容，也不能把字符列表、符号名称或字符向量自动视为字符串。

- `(make-string k) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-a9ef3ca817a04caa44f5`。

单参make-string要求精确非负长度，创建相应标量槽数的可变新字符串；省略填充值时本实现用NUL，标准只要求内容未指定。正例创建零长度字符串、合法填充后核对长度为零；负长度和1.0反例及arity矩阵验证域和形状，typed矩阵另含单参创建非空串，不把未指定初值写成标准保证。

- `(make-string k char) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-a1ffc91d7818bf7f235a`。

双参make-string把同一个字符标量填入k个位置，长度以字符而非UTF16码元计，结果可变。补充平面字符填充三槽的正例检查长度及后续独立转换；零长度但坏填充值仍应拒绝，typed矩阵另检查布尔填充值。实现先验证长度及字符再分配，受项目资源上限约束，不以字节数作为字符数。

- `(string char ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-d1faa3c0d0184d320d38`。

string接受任意多个字符并按顺序创建可变新字符串，零参得到空串；每个实参均须为字符。混合普通与补充平面字符正例核对索引、复制及修改，零参正例与空拼接比较；字符后跟整数的反例检查类型错误。源码逐参收集Character，不经宿主有损编码，不把数字自动转换成字符。

- `(string-length string) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-ed2fc392448a3c20708a`。

string-length读取String的标量槽数并返回精确整数，补充平面字符仍只计一个位置。三字符混合串及拼接后四字符正例检查结果，typed矩阵拒绝非字符串，单参形状矩阵拒绝缺参与多参。实现直接借用长度，不复制整个字符串；长度不随某一位置从ASCII改成补充平面字符而改变。

- `(string-ref string k) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-a55eb037495a8f4e243e`。

string-ref要求字符串及精确非负下标，返回从零开始的第k个Unicode标量。混合字符的读取正例核对补充平面值和修改后内容；下标等于长度的反例必须拒绝，typed矩阵拒绝非字符串。源码先取得有界索引再用get检验严格小于长度，不允许读取结尾，不返回UTF8字节或UTF16代理半字符。

- `(string=? string1 string2 string3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-ec2040629946239bfca1`。

string=?至少接受两个字符串，逐标量及长度比较所有相邻实参，不做正规化或大小写折叠。空构造与空拼接相等，预组合é与分解字符序列不相等；第三参非法的反例即使前两串不等仍需报assertion条件。源码先验证全部字符串再比较，arity矩阵验证至少双参，不能只比较共同前缀。

- `(string<? string1 string2 string3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-1143ba530e0d494d3cb7`。

string<?按Unicode标量的字典序要求相邻字符串严格递增，共同前缀相同时较短串在前。E000与10000正例区分UTF16排序，a与aa正例核对前缀；逆序两参之后的非法第三参仍须检查类型。至少双参，不使用本地化排序或正规化，字符串拷贝和比较中的资源计费仍按实现合同执行。

- `(string>? string1 string2 string3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-488864b3b1b84d6a196b`。

string>?对至少两个字符串执行标量字典序严格递减检查，z、b、a的三参链为真；每对必须Greater，完全相同的字符串不能满足严格关系。逐过程非法第三参及arity矩阵验证类型和形状，源码共享逐标量比较与长度后备排序，不能仅用首字符或把相等视为大于。

- `(string<=? string1 string2 string3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-74039330651611ef7427`。

string<=?要求至少双参并按Unicode标量字典序非递减，允许相等。a、a、b正例覆盖相等边界，类型反例逐个过程验证非法第三参数，arity矩阵拒绝零参和单参。实现先完成所有字符串域验证，再逐对使用非Greater关系；大小写、组合方式和前缀长度均按原字符序列处理。

- `(string>=? string1 string2 string3 ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-5505a1a1b47979c78719`。

string>=?对至少两个字符串检查标量字典序非递增，允许相等但不能接受后继更大。b、a、a正例核对下降及相等，逐过程非法第三参反例与arity矩阵核对错误。源码先验证全体参数再逐相邻对比较，字符串长度只在共同前缀完全相同时决定次序，不依据编码字节或区域规则排序。

- `(substring string start end) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-74f3fffa9a1fd648e1e9`。

substring按标量位置复制半开区间[start,end)，允许空区间及end等于长度，要求精确非负索引且start不大于end。独立五标量模型遍历全部合法区间，另修改源串与子串证明分离可变存储；逆序和越界反例必须拒绝。实现get(start..end)后创建可变String，不共享可写切片，也不把补充字符拆开。

- `(string-append string ...) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-d53ac0d39acaefca7ee1`。

string-append接受任意多个字符串，按顺序复制标量到可变新串，零参返回空串；输入随后修改不应改变已拼接结果。正例覆盖空前缀、补充字符及零参，反例检查后续非字符串。实现分别计标量存储和UTF16实现上限并检查预算，不能把资源限制误当标准长度定义；不在复审中推断全域OOM恢复。

- `(string->list string) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-ec79c16e2b2b70893789`。

string->list按字符串标量顺序创建新的可变列表，元素是字符值；后续修改源串不能影响列表内容。补充平面填充串先转换再修改的正例检查三个原字符保留，typed矩阵拒绝非字符串，arity矩阵验证单参。实现读取字符副本后经vm.list分配新pair，不共享可写字符槽或返回UTF16码元列表。

- `(list->string list) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-109ad513b429a1d0ea34`。

list->string要求有限proper字符列表，按顺序生成可变新字符串；不接受非字符元素、点尾或非列表对象。补充平面列表往返的正例检验标量值，坏元素及点尾反例和typed矩阵检验域错误。源码先由vm.elements验证列表结构，再逐元素character检查，结果不保留输入pair的可变存储。

- `(string-for-each proc string1 string2 ...) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-1a047b182abba17ffbd8`。

string-for-each将每串按Unicode标量转换成字符列表，交给for-each按索引顺序调用，至少一串且标量长度相等；回调可返回任意值束并被丢弃。A加补充平面字符和BC的正例核对标量及左右顺序，多值回调合法，缺输入及长度不等反例拒绝。包装改为variadic转换全部输入再apply，保留JVM缺输入诊断和原动态环境。

- `(string-copy string) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-fd002572be9e014e32c8`。

string-copy只接受单个字符串，复制全部字符到新的可变String；源串的可变性不限制结果可变性。正例分别修改源串与副本的不同位置，验证原字符和复制内容互不受影响；typed与arity矩阵核对非字符串、缺参及多参。源码克隆字符存储而非仅返回原句柄，不能让复制后的写入污染源串。

- `(vector? obj) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-c3110e952d3c2528dc34`。

vector?是单参总谓词，仅Object::Vector返回真，可变与不可变向量都属于向量；其他即时值及字符串、字节向量返回假。对象分类矩阵与arity矩阵核对类别和形状，源码只检查对象标签，不复制元素或访问长度。它不能把具有索引能力的任意聚合对象或空表自动归为向量。

- `(make-vector k) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-4b5576a2b90f08af3580`。

单参make-vector接受精确非负长度并分配可变新向量，元素初值未指定，本实现使用Unspecified。正例核对长度为2，反例拒绝负长度及1.0，arity矩阵检查参数形状；不把初值策略说成标准保证。源码先检查有界长度和向量分配预算，再建立槽位，长度不从非精确整数自动转换。

- `(make-vector k fill) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-b98b877614aef66bf041`。

双参make-vector将同一fill对象的句柄放入k个槽，分配新容器而不深复制元素；任何Scheme值都可作为fill。可变pair填充后修改pair的正例证明各槽保留身份，后续替换一个槽不应替换其他槽。arity矩阵覆盖超出两参的形状错误；长度域与单参入口共享同一bounded_length路径。

- `(vector obj ...) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-8a019a9e4d36b3df4f81`。

vector接受任意数目任意值，按顺序创建可变新容器，零参为空向量；不存在非法元素类型或固定arity反例。别名正例及反向约束由同一测试检查两个槽必须指向同一传入pair，pair修改须同时可见，不能深复制或重新排序。源码直接保存参数Value列表；资源失败仍由堆策略裁定。

- `(vector-length vector) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-58a08493f3d92b3d0e57`。

vector-length要求一个向量，返回槽数的精确整数，不依赖元素类型或可变性。正例核对三槽、两槽及空向量，反例拒绝整数实参，arity矩阵拒绝零参与多参。实现借用向量直接读取len，不复制元素或把占用字节数作为长度；元素替换不应改变容器长度。

- `(vector-ref vector k) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-bcc15310de42702654fa`。

vector-ref要求向量及精确非负索引，返回第k槽的原Value身份，不复制嵌套对象。填充与pair别名测试核对返回句柄及修改可见性，等于长度的下标和非向量反例必须拒绝。源码先校验有界整数再get保证严格小于len；不可变向量可以读取，不能因读取而改变容器或元素。

- `(vector-set! vector k obj) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-1fe2c80285ce89675da3`。

vector-set!替换可变向量的单槽，保持容器身份及其他槽，写入对象保留原身份；返回值未指定。正例替换中间槽后检查原先转换副本仍保留旧元素，负下标及字面量不可变向量反例必须拒绝。源码验证可变性和索引后replace同一堆位置，不能为修改返回另一个不关联的容器。

- `(vector->list vector) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-8c791fe94f787f1d00ea`。

vector->list按槽位顺序分配新proper列表，各元素保留原身份。正例在转换后分别改向量槽、列表首pair及共享元素，区分新spine与共享对象；列表实参和其他非向量反例必须拒绝。源码复制句柄后vm.list创建可变pair，不把向量槽与列表car绑定成同一可写位置，也不深复制元素图。

- `(list->vector list) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-41d4768d56ee77af5159`。

list->vector要求有限proper列表，按car顺序分配新的可变向量并保留元素身份。转换后修改原列表首pair不改变向量槽，共享元素内部修改仍可见；点尾和非列表反例必须拒绝。源码vm.elements校验列表结构后建立Vector，容器spine被复制而嵌套对象不深复制，不能接受点尾后静默丢弃尾值。

- `(vector-fill! vector fill) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-5de53d168b33355f5b92`。

vector-fill!把可变向量全部槽替换为同一fill句柄，保持长度与容器身份，返回值未指定。正例使用另一向量作为fill并检验末槽eq?，反例拒绝不可变字面量及非向量。源码逐槽计工作预算后replace同一堆位置，fill可以是任意值；复审只裁定语言与既有错误行为，不据此证明全域OOM或暂停时延。

- `(vector-map proc vector1 vector2 ...) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-bda2fa2c56704697f564`。

vector-map把向量槽序列转换为列表后复用map，返回新可变向量；至少一向量、等长且每次回调单值。双向量求和及回调续延重入正例证明内容和先前结果不变，多值回调与长度不等反例拒绝。实现选择左到右调用，具体顺序作为兼容合同保留；十九组专项另验证缺输入及非法回调的who和irritant。

- `(vector-for-each proc vector1 vector2 ...) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d8784d34cdfdf7b489d1`。

vector-for-each按向量索引从左到右逐组调用用户过程，忽略回调任意值束并返回未指定值；输入先转列表，再由for-each核对等长和回调。正例的副作用日志明确顺序，多值回调不会产生单值错误，缺输入反例和十九组独立专项核对错误域、长度优先级与条件载荷。元素以原Value身份传递，不深复制聚合对象或另建VM执行。

- `(error who message irritant1 ...) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-0cdcdb73ef63a63908cb`。

至少who/message两参，who允许symbol/string/#f、message必须string，尾部所有对象保留为irritants原序列表。构造&error而非&assertion并非继续raise，who=#f时不添加&who。独立复合字段检查与四类非法who/message及少参反例分别验证，不因make-message-condition的宽域而放松error的明确must要求。

- `(assertion-violation who message irritant1 ...) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-dcb4b82677d537bf3b42`。

与error共享明确who/message域和可变数量irritants，但主组件必须&assertion，继承&violation而非&error。正例who=source、message=no及irritant=x逐值核对，非法布尔who、非字符串message及不足两参被拒绝；过程没有正常返回，处理器返回仍遵守非继续异常协议，不与assert语法真值返回合同混淆。

- `(assert <expression>) syntax`：正例方法关联1，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-5e42abee1b8fec656b49`。

表达式只求一次，仅#f触发含&assertion和&message的异常，真值按规范原样返回；旧两实现误返回Unspecified已共同修正。直接回归核对六类对象身份、计数一次、原表达式irritant、无who条件及零多值/坏arity，另验证遮蔽if和assertion-violation不影响核心语义。JVM使用明确的独立补丁版，原失败与专项成功证据见ASSERT-RETURN-AND-WHO缺陷记录；不把旧提交冒称符合本声明。

- `(apply proc arg1 ... rest-args) procedure`：正例方法关联4，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-cf328573d89983487dfc`。

恰以最后参数为proper list拼接固定实参，Action::Apply在invoke循环转交目标过程，不增加等待自身返回的调用帧；最终调用的值数和动态上下文直接属于调用者。加法前缀、点形参及10000轮递归正例核对结果，不正规列表、缺参数和非过程反例拒绝。列表展开先验证完整有限结构，资源/取消错误保留原类型，不用无限遍历换取兼容。

- `(call-with-current-continuation proc) procedure`：正例方法关联4，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-31fbd84460162bf7755c`。

一个过程参数收到当前续体，Capture保存执行帧、操作数和动态环境的快照；Env和Value身份共享，重入不撤销已经完成的变量赋值。续体支持多次及多个返回参数，恢复后消费者决定合法值数。嵌套加法、两值逃逸及共享n三次重入正例核对结果，外部arity/非过程/零参回调反例拒绝；call/cc在标准过程查找时归一为同一个过程身份。

- `(call/cc proc) procedure`：正例方法关联4，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-003966be137640e033e4`。

别名与call-with-current-continuation进入相同Action::Capture分支，将当前续延传给proc；续延可多次调用，恢复控制栈而不回滚共享cell。原测试核对待求操作数栈逃逸及多次恢复，控制矩阵拒绝错误arity与非过程。动态风和异常处理器在转移路径恢复，不能用一次性Rust闭包替代多次续延或在别名路径丢失诊断来源。

- `(values obj ...) procedure`：正例方法关联4，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e827311fed0858e51f7c`。

values接受任意个实参并把原Bundle返回，不分配Scheme列表或强行选首值，零值也与一个空表严格区分。零与两值直接结果和33种尾上下文传播提供正例；负例是消费方单值加法与if测试拒绝错误值数，values自身没有非法arity。记录明确这类拒绝属于项目单值上下文政策，不虚构values的最大参数数目或标准必需类型域。

- `(call-with-values producer consumer) procedure`：正例方法关联4，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-54c8521e5b9e9b774c26`。

入口要求两个参数，Receiver帧先无参调用producer，正常返回后以全部返回值作为consumer实参，不把consumer提前应用或单值化producer。求和3、rest列表(1 2)及零值producer的尾矩阵提供正例；错arity、非过程、需要参数的producer与一参consumer接两值提供反例。producer逃逸时未实际调用consumer的域不提前检查，保持调用时责任与续体行为。

- `(dynamic-wind before thunk after) procedure`：正例方法关联8，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b8f4f8a7d43e13ed848f`。

按before、thunk、after的实际调用时点检查过程及零参数arity，钩子返回值忽略而thunk完整Bundle保存；before逃逸不触及尚未执行的坏thunk/after。续体transfer以wind唯一id共同前缀决定退出/进入，兄弟区域不重进共同父区域，hook再次逃逸可替换切换。固定日志、逃逸和多值hook正例，延迟坏回调与公开arity反例共同覆盖；不预先统一检查三个过程改变控制流。

- `(let <variable> <bindings> <body>) syntax`：正例方法关联5，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-0dd23d1411c36d8999ee`。

循环名在独立递归thunk中先建立位置并绑定正文闭包，取得闭包后初始化器在调用者原区域计算；循环名只对正文可见。外层loop=10的初始化器仍得到10，10000次求和得到50005000，证明作用域与递归转交；重复绑定x的反例在closure形参检查拒绝。生成的私有闭包和调用均保留原tail，不能直接用扩大整个letrec区域的改写导致初始化捕获循环名。

- `(quasiquote <qq template>) syntax`：正例方法关联1，反例方法关联16；已逐项复审，限记录范围。ID：`declaration-037f5a2ef8ca1ed0320c`。

按marker的实际keyword身份和嵌套层数展开，活跃unquote执行表达式，splice只在序列中展开列表；列表、点尾和向量分别构造。静态子结构经Constant导入为不可变，插入对象仍是原Value，不递归冻结宿主运行值。嵌套/点尾/向量和可变插入身份正例、裸splice与静态折叠不能隐藏坏marker反例分别通过；消耗的展开工作与深度受公开限制。

- `unquote auxiliary syntax`：正例方法关联1，反例方法关联16；已逐项复审，限记录范围。ID：`declaration-9f86db13cee1e7a7a947`。

unquote仅在相应quasiquote深度激活，列表或向量序列位置允许零/多表达式各贡献单值，点尾另有形状要求。外部R6RS回归核对零/多插入，库重命名测试确认marker按导入身份而非固定拼写识别；辅助矩阵拒绝模板外裸引用和应用。嵌套层数不能被静态字面折叠跳过，表达式多返回值也不能隐式展开为多项。

- `unquote-splicing auxiliary syntax`：正例方法关联1，反例方法关联16；已逐项复审，限记录范围。ID：`declaration-f926f51bfc8420b9e48c`。

激活层的splicing将各表达式所得正规列表的元素插入列表/向量序列，保持元素原身份，不允许任意点尾位置或模板外独立使用。派生语法正例核对向量和嵌套，裸splice及辅助矩阵给出syntax反例；非列表结果另走可捕获参数错误。识别受keyword绑定和嵌套深度约束，不能把同名普通变量无条件当作模板标记。

- `(let-syntax <bindings> <form> ...) syntax`：正例方法关联3，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-c950dbfa628d8d42871d`。

非递归RHS在未加入本组宏的外部语法环境解析，全部transformer完成后才安装本组绑定；只对指定form正文有效，兄弟表达式不获得该替换。定义位置可拼接生成定义，表达式位置仍拒绝定义。官方非递归模板与局部宏不泄漏正例配合卫生重名和表达式里定义反例，明确区分生成定义的包含区域与局部宏自身的作用域。

- `(letrec-syntax <bindings> <form> ...) syntax`：正例方法关联3，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-9b2e261775bbdcb5f495`。

递归形式先在新macro区域登记所有id，再逐个解析RHS并填充transformer，故RHS模板可以引用本组自身和其他宏；解析完成后仅正文受该区域影响。固定卫生q递归和官方递归模板结果提供正例，重复卫生声明及表达式位置定义提供反例。宏解析时不能实际使用尚未完成的transformer得到有效结果，跨阶段宽松引用仍是另列实现政策。

- `(syntax-rules (<literal> ...) <syntax rule> ...) syntax (expand)`：正例方法关联11，反例方法关联10；已逐项复审，限记录范围。ID：`declaration-9993dd00b9beb07175a3`。

逐序匹配规则，字面量按绑定身份比较，捕获保持使用处上下文，模板引入标识符保持定义处上下文；所有规则在定义期检查模板维度，而非仅检查实际选中的一条。该次声明复审重点核对空和嵌套重复、广播与列表省略号转义，并登记向量首省略号被误当列表转义的真实缺陷；不把模板专项替代整个宏卫生和库阶段审查。

- `_ auxiliary syntax (expand)`：正例方法关联14，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-552387c270b4ea509038`。

展开期导出的_为模式通配标记，匹配输入但不建立模式变量，也不能拿它重复引用捕获值。常量、向量、点尾及wildcard重复正例核对匹配行为，辅助矩阵拒绝独立表达式引用及调用。导出阶段expand用于变换器可见性，不产生运行期过程；模式literal列表和普通同名绑定仍须按实际语法身份区分。

- `... auxiliary syntax (expand)`：正例方法关联14，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-33dbe58a6061fc204873`。

展开期省略号描述前项模式或模板的重复维度，嵌套空维度必须保留，不作为普通可求值标识符。重复捕获正例验证空维度与展开，未使用坏模板仍在定义期拒绝的反例确认不能延迟验证。列表(... template)是转义形式，向量没有同等转义；默认名字及自定义省略号分别通过绑定解析，不把所有拼写相同symbol都当标记。

- `(identifier-syntax <template>) syntax (expand)`：正例方法关联3，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-ec3d43855c62ba76ed14`。

单模板变换器在标识符引用处展开为保留定义环境的template，运算符位置保留原参数形成调用，没有setter形式则set!拒绝。原测试分别验证读取定义变量和不允许赋值，操作符及卫生另由identifier协议矩阵核对。它是展开期变换器表达式而非普通运行过程，模板引用不能在使用点被同名变量意外捕获。

- `(identifier-syntax (<id1> <template1>) ((set! <id2> <pattern>) <template2>)) syntax (expand)`：正例方法关联3，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-a2ad11ceb7da16568722`。

双形式分别展开读取与set!，id1/id2绑定到实际使用点keyword，setter pattern可拆解语法且输入表达式只求一次。getter/setter及协议正例核对使用上下文、原变量、尾位置与多值，反例拒绝目标名和value模式重复引入同一变量。不能先在宿主求值setter RHS再展开，也不能在import rename后仍用定义时打印名替代实际keyword身份。


## r6rs-lib-Z-H-2.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-2.html)

- `(char-upcase char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-499028870cc71be2e305`。

char-upcase从固定Unicode15.1简单映射表取单个大写标量，无映射时保留原字符，不扩展成字符串。正例覆盖i、sharp-s、补充平面Deseret和无大小写emoji，sharp-s保持单字符；统一矩阵拒绝零参、非字符及多参。实现使用表的upper列，与宿主locale和系统Unicode版本无关。

- `(char-downcase char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7bb25e17f3b5e50d5a4a`。

char-downcase读取简单lower列并返回一个Character，无映射时恒等，不应用字符串的上下文末尾sigma规则。I及补充平面Deseret正例核对码点，统一矩阵覆盖单参类型和arity。固定表由已钉住ICU生成，运行时不查询locale，不把可多字符展开的完整字符串小写映射用于本过程。

- `(char-titlecase char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-96b7da47ec23d74ef535`。

char-titlecase使用简单title列，返回单个标题形式字符，不能直接等同于char-upcase。正例含小写i、不能展开的sharp-s及digraph的独立标题码点453，统一矩阵核对非法域和参数数。它不执行词边界扫描；词首选择和后续小写只属于string-titlecase，固定映射保证跨宿主一致。

- `(char-foldcase char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-4943ab1141282f51ae18`。

char-foldcase使用单标量简单折叠，sigma两种小写及大写收敛到963，sharp-s保持223，带点及无点Turkic字符保持各自简单折叠结果。正例明确区分字符与完整字符串折叠，统一矩阵验证错误实参。不会先upper再lower近似，也不展开为ss，更不隐式正规化字符。

- `(char-ci=? char1 char2 char3 ...) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-4cea3be779a65e8e376e`。

char-ci=?至少双参，先对全部字符做简单fold，再要求各相邻结果相等。三种sigma相等，但sharp-s与s、带点I与i不相等；正例覆盖这些界限。统一域与形状矩阵检查各参数包括第三参，不能以早先比较为假跳过类型检查，也不能套用可展开的string-ci=?逻辑。

- `(char-ci<? char1 char2 char3 ...) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3343fd8b7e756c332f94`。

char-ci<?在简单折叠后按Unicode标量序严格递增，至少两个字符；z与Z折叠相等所以为假，E000小于10000。正例同时核对相等排除和补充平面排序，统一矩阵检查每个参数及不足双参。实现比较折叠后的单字符向量，不使用UTF16码元顺序或locale排序。

- `(char-ci>? char1 char2 char3 ...) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-1122309b2a86a5d09ac4`。

char-ci>?要求至少双参，先验证并简单折叠全部字符，再逐相邻项检查严格Greater。Z与a正例为真，比较采用标量值且严格关系排除相等；统一矩阵核对零参、单参及各位置坏类型。与字符大写转换分离，不能以字符串完整折叠造成一个字符展开后改变比较对象域。

- `(char-ci<=? char1 char2 char3 ...) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-a18a854af724391fbbdb`。

char-ci<=?在简单折叠后检查非递减标量序，至少双参，允许折叠后相等。a、A、B的三参链核对相等与增长，统一类型和arity矩阵检查各参数；源码使用非Greater分支，先完成域验证，不因前缀比较为假放过坏尾参。折叠不依赖进程locale，不进行Unicode正规化。

- `(char-ci>=? char1 char2 char3 ...) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d94adbe54490cec072da`。

char-ci>=?简单折叠全部字符后按非递增标量序比较，至少双参；Z与z正例因相等而为真。统一矩阵核对缺参、单参以及首中尾的非法类型，源码关系为非Less，不能误用严格Greater。每个字符仍为一个标量，结果与locale、字符串正规化和多字符折叠展开无关。

- `(char-alphabetic? char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3606ab9ede8c88a55229`。

char-alphabetic?读取固定Unicode15.1的Alphabetic二元属性位，并非只接受一般类别L开头字符。正例用组合字符0345区分二元属性与简单字母类别判断，统一矩阵拒绝非字符和错误参数数。源码直接查区间属性表的bit0，不能借用ASCII字母范围、宿主is_alphabetic版本或locale分类。

- `(char-numeric? char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d3bdb2587854e5f197ed`。

本冻结实现的char-numeric?按ICU是否存在Unicode数值属性判定，除十进制数字外也包含二分之一及汉字四；复审保留这一具体兼容合同，不将其缩成ASCII或Nd判断。对应正例核对非十进制数值字符，统一矩阵检查域和arity。源码读取生成表bit7，其来源是getUnicodeNumericValue而非宿主字符分类。

- `(char-whitespace? char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-05c69f72a95ce5bd31e8`。

char-whitespace?读取Unicode15.1 White_Space属性bit1，NBSP和NEL的正例必须为真，不能只用ASCII空白或一般类别Zs。统一矩阵拒绝非字符及错误arity，固定区间表与Reader采用的Unicode属性来源一致。此过程只返回字符属性，不消费输入，不因是否可用于词法分隔符而进行额外状态判断。

- `(char-upper-case? char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-b06cfc7d6e01c95d66e0`。

char-upper-case?使用Uppercase二元属性bit2，而非只比较一般类别Lu或检查大写映射是否恒等。罗马数字2160正例区分这两种分类，统一矩阵验证非字符及参数形状。固定表保存ICU15.1属性，不依赖宿主Unicode版本；无大小写字符的大写映射可恒等，不能据此误判为大写。

- `(char-lower-case? char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-2f88166b1858fd089c48`。

char-lower-case?读取Lowercase二元属性bit3，不限于一般类别Ll。AA阴性序数指示符正例核对其他类别中的小写属性，统一矩阵覆盖非法类型及缺参多参。源码查固定表，不通过char-downcase结果是否相同推断小写性，否则无大小写字符也会被错误判真；运行时与locale无关。

- `(char-title-case? char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-2008b91dd13fcb83dd53`。

char-title-case?按Unicode一般类别Lt判断，表内类别编号3为真；标题digraph01C5为真，普通大写I为假。统一矩阵拒绝非字符与错误arity；该谓词不同于字符能否被char-titlecase转换，也不同于Uppercase属性。源码固定类别判断避免将所有词首可用的大写字母都误归为标题类别。

- `(char-general-category char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-531959fcedcaf3684e17`。

char-general-category返回固定Unicode15.1一般类别的短名称符号，区别字母、分隔符、未分配、其他符号与私用字符。正例检查Ll、Zs、Cn、So及Co，统一矩阵拒绝非字符和错误参数数。源码从属性字段取类别并映射完整短名称表，不能返回字符串、长名称或受locale影响的分类描述。

- `(string-upcase string) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f5b40d0555a67b12a55d`。

string-upcase对完整字符序列使用Unicode15.1完整大写映射，允许sharp-s展开为SS，结果为独立可变字符串。正例覆盖Straße、无点i及locale独立结果，所有转换的存储隔离测试检查互不污染；统一矩阵验证类型和arity。实现先检查展开上限再分配，不以简单char-upcase逐字符替代完整映射。

- `(string-downcase string) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6d43840a9cb6133e293e`。

string-downcase使用完整小写映射并按原输入的Cased和Case_Ignorable上下文处理末尾sigma；单独Sigma与词尾Sigma结果不同。正例检查希腊词及locale独立I，存储隔离测试保证新串可变且不修改输入；统一矩阵检查域及arity。final_sigma扫描原字符序列，不用已转换前缀改变后续判断。

- `(string-titlecase string) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-b57330f93ee45263b6b0`。

string-titlecase按默认Unicode词边界选择每词首个Cased字符用完整title映射，其后字符用完整lower，保留原sigma上下文。正例含撇号、数字、sharp-s展开、三类冒号和有大小写属性的组合字符；新串隔离与错误矩阵分别核对存储和域。源码实现MidLetter及忽略字符规则，不以ASCII空格切词或把每词第一码点固定大写。

- `(string-foldcase string) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-5de59882f014101ed736`。

string-foldcase应用默认完整Unicode折叠，sharp-s展开为ss，带点I可展开为i和组合点，不执行正规化或locale定制。正例明确与单字符foldcase区分，并核对新可变存储隔离；统一矩阵检查类型和arity。源码逐字符使用full fold列并检查展开长度，不能用逐字符简单折叠替代完整字符串折叠。

- `(string-ci=? string1 string2 string3 ...) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-64497473a03906acc374`。

string-ci=?至少双参，先验证并完整折叠所有字符串，再检查相邻折叠序列相等。Straße与STRASSE及strasse相等，但é与分解e加重音不相等，表明没有隐式正规化；统一矩阵检查尾部坏参数和不足双参。源码full fold可扩展字符数，不按原长度或简单字符折叠提前判不等。

- `(string-ci<? string1 string2 string3 ...) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-fec31d8277b881543467`。

string-ci<?先完整折叠每个字符串，再按标量字典序严格递增；至少双参，相等的z与Z为假，E000小于10000。正例区分折叠相等与严格排序以及UTF16次序，统一矩阵覆盖各位置坏域和arity。实现比较完整Vec<char>序列，不按原字符串编码或locale排序，也不自动正规化。

- `(string-ci>? string1 string2 string3 ...) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-86148fa85ca78ba5ef12`。

string-ci>?要求至少双参，全部完整折叠后按标量字典序严格递减。补充平面10000大于E000的正例区分标量与UTF16码元序，统一矩阵检查非法参数和形状。源码先验证折叠完整参数列表再逐对Greater，不能用原始长度或首码点作近似，也不能放过后部非法字符串。

- `(string-ci<=? string1 string2 string3 ...) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-0fec5109afca6c9107e1`。

string-ci<=?完整折叠后检查非递减标量字典序，至少双参且允许相等。A、a、B三参正例核对相等及增长，统一矩阵核对缺参和所有位置的坏域。源码关系为非Greater，比较折叠后的完整序列并以长度处理共同前缀；不以简单字符映射或locale定制替代默认完整折叠。

- `(string-ci>=? string1 string2 string3 ...) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-b3116c7f00920942168f`。

string-ci>=?至少接受两个字符串，默认完整折叠后按标量字典序非递增，允许相等的Z与z。统一矩阵核对各位置坏参数及不足双参；源码使用非Less关系并先完成所有类型验证和折叠。比较不修改输入，不自动正规化，不把完整折叠可能产生的多字符序列截成一个字符。

- `(string-normalize-nfd string) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6912b616e358b06e4e97`。

NFD使用固定表完整规范分解，再按combining class稳定重排，不进行兼容分解或重组。é及A加双重组合符正例核对分解顺序，跨规范恒等式和新串存储隔离核对可观察语义，统一矩阵核对错误域和arity。源码以fuel限制重排工作，超限产生明确资源错误，不静默返回部分正规化结果。

- `(string-normalize-nfkd string) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8b0cbe7ee666b71cc9ef`。

NFKD使用完整兼容分解列并按组合类稳定排序，不重组；连字FB03分解为ffi，兼容恒等式与规范组合顺序正例核对其与NFD的区别。新串隔离测试保证结果可变且不影响输入，统一矩阵验证类型和单参。源码compatibility=true及composition=false，不得仅以NFD替代或把正规化混入大小写折叠。

- `(string-normalize-nfc string) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-cf3aa7b7f1796d28815f`。

NFC先规范分解和稳定重排，再按starter、blocking组合类及固定compose表重组。e加重音、Hangul三Jamo及A加两组合符正例核对组合，恒等式与独立可变存储测试另覆盖结果合同；统一矩阵核对域和arity。compose表已包含Hangul有效对，不进行兼容分解，不能跳过规范排序直接逐相邻字符贪心拼合。

- `(string-normalize-nfkc string) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-1674e12a9dc0096b8b77`。

NFKC先完整兼容分解并稳定重排，再做规范重组；全角A转ASCII A，跨NFKD/NFKC恒等式及A多组合符正例核对结果。所有转换的存储隔离测试保证新可变串，统一矩阵核对类型及arity。源码同时启用compatibility和composition，不能把它等同于NFC、单纯宽度转换或额外的大小写折叠。


## r6rs-lib-Z-H-3.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-3.html)

- `(endianness <endianness symbol>) syntax`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-7d904b38a5c62bf4e37a`。

编译分支只接受一个名字为big或little的标识符，产生对应symbol常量，不读取同名变量的值；局部big=#f、little=42仍得到两个端序名。eval反例分别拒绝零参、双参、quote列表及middle，错误属于syntax。此语法不是普通函数，不能把求值后的符号代入来替代声明要求。

- `(native-endianness) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-4f616184d93b6e5e7a7a`。

零参数分支依据编译目标target_endian返回little或big符号，不能在交叉编译时误用构建主机顺序。直接模型将返回值与目标cfg比较，并以各宽度native写入后的实际字节核对该选择；多一个参数由独立arity枚举拒绝。目前实际执行为小端主机与ARM仿真，大端目标尚没有运行证据。

- `(bytevector? obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b31c6bf2e808077d69d8`。

单参数谓词检查堆对象的Bytevector变体，对普通vector、string、pair及即时对象返回假，不因空容器或打印形式相似而误判。general测试同时核对字节向量与另外三类对象互斥；arity枚举验证零参和双参均为可捕获assertion。谓词本身不复制内容，成功仅表示对象种类，不保证该实例可变。

- `(make-bytevector k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-52c018416aef46766be2`。

单参构造先验证k是非负精确整数并检查实现容量及堆预算，分配独立可变Vec<u8>，当前未指定fill采用0，这是允许的实现选择。general原断言检查空构造长度为0，字段模型对非空默认构造执行后续读写。负长度、1.0等错误域可捕获拒绝；不将默认零填充提升为所有标准实现的额外要求。

- `(make-bytevector k fill) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-82eb7dfffe38d9ef4de6`。

双参构造允许fill为-128至255的精确整数，将低八位写入各字节；因此-1对应255，不接受256、-129及0.0。直接测试遍历全部384个合法fill并确认结果可变和内容，另检查长度错误域。每次调用建立新的堆对象，资源检查在实际分配前进行，但这不证明系统分配器耗尽时所有临时申请均可恢复。

- `(bytevector-length bytevector) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-535247688e50151d6398`。

借用Bytevector存储的len后构造精确整数，长度以字节计，不是整数域数量或UTF字符数。空构造及多宽度列表编码正例分别验证零和按size扩展的长度；非字节向量参数由错误域测试拒绝。查询不复制整个容器，先前单槽访问分配测量另记录性能证据，长度可变性仍由固定容器合同约束。

- `(bytevector=? bytevector1 bytevector2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-e121941d134964b7d9aa`。

恰好两个字节向量按长度及每个u8内容比较，返回布尔值，不用堆身份代替内容。general测试对独立构造及复制对象比较，并区分向量等不同种类；第二参数#f的反例保证不以第一参数内容或先前比较结果跳过域检查。当前bytes辅助会复制双方临时内容，语义审查不宣称该入口已满足小内存工作区目标。

- `(bytevector-fill! bytevector fill) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-45bcf56169299bfc35d4`。

先检查目标可变，再将-128至255精确fill转换为低八位并替换全部槽，保持长度。general正例以负fill验证无符号字节结果，错误域反例检查-129及字面量目标；零长度字面量也不能借空循环绕过不可变约束。循环逐字节charge_work，当前借临时副本成功后整体replace，预算失败不能写入半成品。

- `(bytevector-copy! source source-start target target-start k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-3666344f600d44c8b8ab`。

五参数复制先保存源字节和目标副本，检查两个半开区间与目标可变性，再整体替换，源目标同一对象时具有快照效果。独立copy_within模型穷举长度0至6的全部合法起点、终点和数量，覆盖双向重叠及零复制；反例包括源范围不足、零长度但目标起点越界、不可变目标。成功保持目标总长度与区间外字节。

- `(bytevector-copy bytevector) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-8fa808eb3af0530622a7`。

单参数过程逐字节复制到新可变Bytevector，不保留输入的不可变标志，因此可以从字面量得到可写副本。general测试检查独立存储与后续写入不改变源，重叠模型也从字面量复制后修改；非字节向量#f必须拒绝。复制循环逐字节计费，返回内容和长度保持原值，不通过共享可写缓冲区实现浅复制。

- `(bytevector-u8-ref bytevector k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f50243b42a25aede2ddd`。

只读入口直接借用字节向量第k槽并以精确0至255返回，不对高位1解释为负数。整数布局模型含0、1、255及跨宽度样本，明确与s8的符号解释不同；负、非精确、非整数及末端越界下标均拒绝。k的单位是字节，单字节读取不存在端序或对齐要求，查询避免为单槽结果复制整个字节向量。

- `(bytevector-s8-ref bytevector k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-e9699653944b785ebf40`。

signed分支按一个字节的二进制补码构造BigInt，结果范围-128至127，0x80与0xFF分别解释为-128、-1。独立数组模型对正负边界核对写入内容和读回数学值，错误域测试拒绝非法下标及不足字段。此两参数入口不接受端序参数，也不增加native八位变体，arity另由六十过程枚举固定。

- `(bytevector-u8-set! bytevector k octet) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f1303ae3398c7b987a1b`。

三参数写入要求可变目标、合法k与精确0至255的octet，修改单槽而不改变长度；不能把负fill规则误用于u8-set!。数组模型验证0和最大无符号值及区间外字节，反例逐个拒绝-1、256、0.0、布尔与字面量目标。实现修改临时副本后replace，所有检查通过前不会把不合法的整数截断写入原存储。

- `(bytevector-s8-set! bytevector k byte) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-82380ad4d50765dc605c`。

三参数有符号写入只接受-128至127的精确整数，put_integer先检查补码范围再提取低八位，负数按算术右移生成字节。独立模型涵盖最小负值、-1、0及最大正值，错误域逐项拒绝-129、128和非精确值；不可变目标仍拒绝。成功后与s8-ref构成同值往返，不把255按位截断解释为合法有符号实参。

- `(bytevector->u8-list bytevector) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-740c2208f404c2a76d77`。

依次将每个u8转换为精确整数，构造新的正规列表，空字节向量对应空表；结果顺序与字节下标递增一致。general和整数布局模型通过列表表示逐字节比对完整内容，负填充值输出仍是0至255的无符号数。少参多参由全入口枚举拒绝，结果pair可写且独立于原Bytevector，不把内部Vec暴露成共享的可变列表视图。

- `(u8-list->bytevector list) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d3fc31d104d29c18e531`。

先以elements检查正规有限列表，再逐项要求精确0至255整数并收集新可变字节向量，空表产生空容器。general测试核对往返、独立存储及可变结果；点尾列表、-1、256、1.0逐项由反例拒绝。列表元素不是fill语法，负整数不能只取低八位接受，失败过程中构造的临时字节不会对输入pair造成修改。

- `(bytevector-uint-ref bytevector k endianness size) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-e388ff3a27b20b8f401b`。

按指定端序从k读取size字节，返回非负精确整数，允许非对齐偏移；size必须为正精确整数且字段完整在向量内。独立补码数组模型及4096位数正例检查宽字段，错误矩阵核对类型、端序和范围。8192字节固有限制以上现在可捕获implementation-restriction，不能将它混同宿主堆资源耗尽。

- `(bytevector-sint-ref bytevector k endianness size) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-91f57503bc9832509c61`。

以size字节补码解释字段，按大小端构造有符号BigInt，返回精确整数并允许非对齐访问。独立模型覆盖负边界、负一及正最大值，4096位宽字段验证不通过i64截断。错误检查包含正精确size、端序及完整范围，超过8192字节为可捕获实现限制；不在失败前修改向量或返回部分读取值。

- `(bytevector-uint-set! bytevector k n endianness size) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-e908ad7284b0b18bdce0`。

要求精确整数n在0至2^(8*size)-1，按端序写入可变向量的完整字段，非对齐偏移合法。独立字节数组模型同时核对字段值及两侧哨兵，错误矩阵检查负数、越界、非法端序及不可变目标不修改存储。超固有宽度现在为可捕获实现限制，直接测试核对原字节及失败后VM恢复，未固定未指定返回值。

- `(bytevector-sint-set! bytevector k n endianness size) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-aba2516f05b3c08a6547`。

字段值域为[-2^(8*size-1),2^(8*size-1)-1]，按补码和指定端序写入，保留字段外字节。独立数组模型核对正负边界、偏移及宽字段，非法值和不可变目标失败不提交写入。size超过8192字节的固有限制改为可捕获条件，直接测试验证字节7保持以及同VM继续求值；不把有符号负值简单转绝对值编码。

- `(bytevector->uint-list bytevector endianness size) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-c1fc4047d4d242150a18`。

要求向量长度可被正size整除，按从零递增的字段顺序生成无符号精确整数proper-list，空向量产生空表。宽字段及两端序模型核对元素顺序与数值，非法余段、端序和size反例检查拒绝。即便输入为空也检查size固有限制，超过8192字节应可捕获，不因没有元素而绕过验证。

- `(bytevector->sint-list bytevector endianness size) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-4ce3c933b0aceb00c892`。

依次把每个size字节字段按补码解码为精确整数，返回proper-list且不修改原字节向量；字段不足不能截断忽略。宽数与负三同字段的正例区分有符号/无符号解释，反例覆盖非法域及不整除长度。空向量仍验证正size、端序和8192字节限制，超限为可捕获实现条件而非宿主资源终止。

- `(uint-list->bytevector list endianness size) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f226a9bcf7f47bcad741`。

将proper-list中的每个非负精确整数按指定宽度和端序编码到新可变字节向量，元素必须落在无符号字段范围。宽数顺序模型与非法列表、字段值反例核对结果；乘积长度先检查溢出及1048576字节固有限制，超限为可捕获条件。额外宿主heap_bytes限制仍是资源错误，不能把二者混为同一政策。

- `(sint-list->bytevector list endianness size) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-a3faab1409f15497fd8d`。

按元素原顺序把精确整数编码为固定宽度补码，新向量与列表存储独立，每项必须在有符号字段范围。宽字段模型核对负数与两端序，非法域及列表反例覆盖拒绝；129个8192字节字段超结果上限现在可捕获，128个字段恰好1048576字节仍成功。只裁定固有限制分类，不声称所有分配失败均可恢复。

- `(bytevector-u16-ref bytevector k endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d0d08c7910a66fe5a761`。

显式端序的无符号16位读取使用从k开始两个字节，结果为精确0至65535，不要求k偶数。独立补码数组在big/little两顺序检查各边界数学值，另有非对齐位置1的公开正例。负或非精确下标、字段不足以及错误对象均拒绝；端序符号参与过程求值，与endianness宏只按标识符名字的规则分开。

- `(bytevector-s16-ref bytevector k endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9b1b8b646b9dc41aba0f`。

两个字节按给定big/little顺序解释为有符号补码，返回精确-32768至32767；最高位1不应产生无符号大正数。数组模型独立核对最小值、最大值、-1与0的内容及结果，允许奇数k。错误域包括非精确下标和末端不足两字节；有符号扩展发生在数学结果构造时，不依赖Rust宿主i16读取或未对齐指针。

- `(bytevector-u16-native-ref bytevector k) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-4597619a3c5fad60fe9d`。

两参数native读取固定取目标本机端序、两个字节无符号整数，并要求k是2的倍数。专门模型以0与2偏移核对最大无符号值及实际字节顺序，同时检查偏移1产生可捕获assertion；因此反例由同一测试内独立rejected分支覆盖。普通显式端序版本仍允许奇数位置，不能共享native对齐拒绝规则。

- `(bytevector-s16-native-ref bytevector k) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-da025813552ddc7af06f`。

按目标本机端序读取有符号16位补码，k为非负精确整数且须整除2。模型在两个合法对齐位置写入最小负值再读回，并把底层字节与独立补码模型比较；同一测试另拒绝偏移1的native读取。实现通过字节切片构造BigInt，不依赖CPU是否容忍未对齐访问，返回值为精确整数而非宿主短整型。

- `(bytevector-u16-set! bytevector k n endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-6944ed91012e997f9b92`。

四参数将精确0至65535整数编码到两个字节，big顺序最高有效字节先写、little反之，k不强制对齐。独立布局模型核对全部边界样本与未写区间，错误域拒绝-1、65536、0.0及布尔。put_integer先检查范围再修改临时目标，最后要求原目标可变；成功保持容器长度，失败不截断超范围整数。

- `(bytevector-s16-set! bytevector k n endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-375cfecb52f209066a67`。

显式端序有符号16位写入接受精确-32768至32767，用两字节补码表示，奇数k合法。独立模型同时比较读回数学值和编码数组，负数用算术右移逐字节分解；反例覆盖-32769、32768和非整数域。写入前验证字段范围，目标不可变时拒绝，区间外数据不因负数符号扩展而被覆盖。

- `(bytevector-u16-native-set! bytevector k n) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-8e1ad7fb91f12662e745`。

三参数native写入以目标端序编码无符号16位，精确整数范围与显式端序版本相同，但k必须按两字节对齐。模型在0和2位置写65535并独立比较其字节与读回值；另在偏移1调用setter并要求捕获assertion，覆盖拒绝路径。不会使用构建主机端序缓存，交叉编译由cfg目标属性选择顺序。

- `(bytevector-s16-native-set! bytevector k n) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-c1c6079bb7dc8fdab7af`。

有符号16位native setter以目标端序编码精确补码，须k%2为0且字段完全落在容器内。模型选择-32768在两个合法偏移写入、读取并核对底层字节，另外明确验证偏移1写入被拒绝。此对齐限制只适用native入口，不应误传给显式端序setter；成功不会改变容器长度或其他字节。

- `(bytevector-u32-ref bytevector k endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-5bd4709be29d85fdc53e`。

显式端序读取四字节无符号32位值并返回精确BigInt，最大4294967295不得经有符号i32变成-1。big与little数组模型验证最大值、0、1和中间模式，公开正例另允许偏移1。错误下标和不足四字节的缓冲区必须拒绝；实现按字节转换而非宿主指针读取，在MCU与64位主机上保持相同数学结果。

- `(bytevector-s32-ref bytevector k endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-ab23e9f08621fb62b93a`。

显式big/little读取四字节补码得到精确-2^31至2^31-1，非对齐起点合法。独立数组模型以最小负值、-1、0、最大正值验证符号扩展和顺序；错误域逐个拒绝负、非精确、非数字下标与不足字段。不能把内存的无符号u32结果直接提升为正BigInt，有符号分支明确调用signed bytes构造。

- `(bytevector-u32-native-ref bytevector k) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-dd2d8d585645bcbf69f3`。

native无符号32位读取以目标端序处理四字节并要求k%4为0，返回精确整数。专项模型在偏移0、4写入2^32-1并核对读回值和字节顺序，偏移1读则捕获assertion。对齐判定来自声明合同而非硬件访问能力；本轮没有大端执行机，不能把小端主机模型通过当作大端运行验收。

- `(bytevector-s32-native-ref bytevector k) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d721f2171872c9b7e9b0`。

两参数按目标本机端序取四字节补码，k必须是4的倍数，数学结果保持精确。模型用-2^31在偏移0与4验证符号、顺序和宽度，另外单独检查偏移1的拒绝路径。没有通过宿主isize保存结果，因此32位或64位宿主不改变有符号数值范围；字段不足和类型错误仍由公共检查路径处理。

- `(bytevector-u32-set! bytevector k n endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-1b90e84a6cdeb98f62f4`。

显式端序32位setter接受精确0至2^32-1，四字节编码不受宿主有符号整型上限影响，k可以不对齐。独立模型比较big/little的各边界数组和读回结果；反例包括-1、2^32、0.0和布尔。写入保持目标其他字节及总长度，范围错误不能通过取低32位静默成功，目标必须可变。

- `(bytevector-s32-set! bytevector k n endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-bd22cec472205238d79d`。

四参数有符号32位写入按精确-2^31至2^31-1验证n，再按给定端序存四字节补码，允许非对齐偏移。模型分别验证最小负数、-1和最大正数的字节及数学往返；超出两端一单位和非精确整数均拒绝。临时副本完成编码才replace，负数右移仅用于域内补码生成，不允许符号扩展覆盖四字节之外。

- `(bytevector-u32-native-set! bytevector k n) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-482861209e2f088ef19f`。

native写入四字节无符号数时由目标cfg选择端序，k须为4的倍数。专项以2^32-1在0、4偏移编码后对照独立补码数组和native读取，偏移1的setter调用必须可捕获失败。三参数入口没有显式端序实参，多参由独立arity枚举拒绝；不能因为平台支持未对齐访问就接受不满足标准对齐要求的k。

- `(bytevector-s32-native-set! bytevector k n) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-88b426ef191a60d1ae88`。

三参数有符号32位native写入使用四字节补码及目标端序，精确最小负值在模型的0和4偏移均往返正确。模型逐字节对照预期，另将相同写入放在偏移1并要求捕获assertion，区分合法数值与非法对齐。底层采用字节循环，不通过unsafe未对齐指针写内存；整数范围、可变性和容器边界仍需全部满足。

- `(bytevector-u64-ref bytevector k endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-db73cf559b10e04b58e3`。

显式端序从任意合法字节起点读取八字节无符号整数，精确结果可达2^64-1，不能经i64截断或转负。独立模型在big/little两种顺序核对全部边界样本，包含超过2^63的结果；不足八字节、非法下标与类型由反例拒绝。返回BigInt保证MCU的usize只有32位时也不缩小标准数学值域。

- `(bytevector-s64-ref bytevector k endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-7b26110a6091e8ade343`。

八字节按给定端序解释成有符号64位补码，返回精确-2^63至2^63-1。独立数组模型核对最小值、-1、0及最大值，并有位置1的非对齐正例；错误域拒绝字段不足及非法下标。实现不依赖浮点转换，因此2^53以上整数不会舍入；符号扩展由signed bytes构造决定，与无符号u64入口保持区别。

- `(bytevector-u64-native-ref bytevector k) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-1ea166563be442db9ff8`。

本机端序的无符号64位读取要求k是8的倍数，并精确保留八字节的全部64位。专项在0与8位置写入2^64-1并对照字节布局与读回值，偏移1调用则捕获assertion。这里对齐的是字段宽度而非Rust Value大小，32位MCU也按八字节合同检查，不能把主机字长作为对齐大小。

- `(bytevector-s64-native-ref bytevector k) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-da40bbe36c8f6a536410`。

两参数native读取八字节补码，要求k%8为0，端序选择来自目标。模型以-2^63在偏移0和8核对精确读回及独立数组顺序，并另检查未对齐位置1可捕获拒绝。数学结果通过任意精度整数对象表示，不以宿主指针宽度决定可用位数；此审查只裁定字节布局和入口检查，不提供目标板吞吐量结论。

- `(bytevector-u64-set! bytevector k n endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-e616adc156a179e43d24`。

显式端序写八字节无符号数接受0至2^64-1的精确整数，不用as_i64丢弃高位；k无需按八字节对齐。数组模型以最大值和中间位模式核对两种顺序，负数、2^64、0.0与布尔分别拒绝。编码逐字节提取BigInt低八位，字段范围及目标可变性全部满足后替换，未写区间保持不变。

- `(bytevector-s64-set! bytevector k n endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-25ef8a5fac849ab2966a`。

四参数有符号64位写入按精确-2^63至2^63-1检查范围，再以给定端序编码八字节补码。独立布局模型覆盖两端、-1及0，并核对读取不经过浮点舍入；超出两端一单位与错误数值类型由反例拒绝。显式端序版本允许位置1，不沿用native的八字节对齐限制，容器边界和不可变性仍必须检查。

- `(bytevector-u64-native-set! bytevector k n) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b0678bc5ed43571a74f9`。

三参数native写入64位无符号整数，目标cfg决定端序，k须整除8。专项在0与8偏移编码2^64-1，独立数组逐字节验证后再读取确认数学值；位置1的写入单独验证assertion。没有以host usize或i64约束合法n，因此在32位目标上仍应保持同一精确范围，实际板级运行另按设备任务验收。

- `(bytevector-s64-native-set! bytevector k n) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-a453ce69a16fc4422d7f`。

native有符号64位setter把精确整数编码为目标端序八字节补码，按字段宽度要求k%8为0。专项用-2^63在0与8位置同时验证原始字节与数学往返，另检查相同值在位置1写入被可捕获拒绝。范围验证在编码前进行，返回未指定值不应被应用作成功布尔；可变目标和完整字段边界依旧是必需前置条件。

- `(bytevector-ieee-single-native-ref bytevector k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-570d8b67be100620f772`。

按目标端序读取四字节IEEE binary32并精确提升为binary64非精确实数，要求k%4为0。独立模型用浮点to_bits和字节缓冲对照零、负零、次正规、有限边界与无穷，NaN仅判类别而不承诺载荷。非法对齐、类型及字段边界由IEEE反例覆盖；不能将原始32位整数当作数值转换成浮点。

- `(bytevector-ieee-single-ref bytevector k endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-4b61b84cc3720e45c237`。

显式big/little四字节先还原原始binary32位再提升成语言非精确实数，允许非对齐k。独立模型在位置1核对两端序以及负零符号、次正规与无穷；NaN只核对类别，不将硬件载荷传播策略当作标准承诺。错误端序、字段不足及非精确下标拒绝，读取不修改输入字节或产生可写共享视图。

- `(bytevector-ieee-double-native-ref bytevector k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-c9e90199767969145da7`。

两参数native入口按目标端序读取八字节binary64，k必须按8对齐，结果直接由from_bits形成非精确实数。模型逐位核对所有非NaN输入，特别保留负零和最小次正规；NaN仅检查类别。反例检查错误对象、未对齐与不足字段，不能把IEEE位模式先变为BigInt数值再以数学转换替代位级重解释。

- `(bytevector-ieee-double-ref bytevector k endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-135d5c709e83b9731f31`。

三参数按显式端序解析八字节binary64，不要求k按8对齐，返回保留位模式的非精确实数。字节模型以位置1覆盖big/little和完整浮点边界，负零不能被等于零的数值比较漏掉，因此用to_bits核对。非法端序、下标、对象及不足字段由IEEE域反例拒绝；NaN类别一致不等同于所有载荷和信号行为一致。

- `(bytevector-ieee-single-native-set! bytevector k x) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b8fa1a8e1b8b78ab97d8`。

native单精度setter要求实数x，先转换到binary32再按目标端序写四字节，k按4对齐。独立模型覆盖有限溢出为无穷、次正规舍入及负零，读取结果按f32提升后的值比较。反例确认复数、布尔、未对齐及字面量目标失败后字节不变；精确有理数允许转为实数而不是被错误限制为已有flonum对象。

- `(bytevector-ieee-single-set! bytevector k x endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-526f1c712c4e25eb8244`。

显式端序单精度写入把实数舍入为binary32，以四字节编码，允许非对齐偏移。模型核对big/little原始字节和负零，原JUnit另确认精确3/2被接受并读回1.5；IEEE反例检查非实域、错误端序、越界和不可变目标且存储保持原值。NaN不承诺特定载荷，有限binary64超出binary32范围按浮点规则写无穷。

- `(bytevector-ieee-double-native-set! bytevector k x) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-17eb4990237473562924`。

native双精度setter先将实数转为binary64，再以目标端序存八字节原始位，要求k%8为0。独立模型在对齐偏移8核对最小次正规、有限最大值、两无穷与负零的字节及读回位；NaN只核对类别。非法实参、不可变目标和未对齐写入均拒绝且原字节不变，没有使用宿主结构体转型或不安全指针写入。

- `(bytevector-ieee-double-set! bytevector k x endianness) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-fdc982c572bc7e049401`。

四参数双精度写入按显式big/little编码binary64八字节，任意合法字节起点可用。模型在位置1逐字节对照独立to_be_bytes/to_le_bytes，并以to_bits检查读回非NaN结果与负零。IEEE反例同时验证复数域、错误端序、字段不足及不可变目标失败不会部分修改；合法精确实数可转换，结果返回未指定值。

- `(string->utf8 string) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d899403baeac1ea7401c`。

一个字符串参数按合法Unicode标量生成UTF8，结果是新可变Bytevector，不自动添加BOM，原字符串中的FEFF正常编码。独立宿主UTF8数组模型覆盖NUL、边界和补充平面，存储测试确认修改结果不改变源。非字符串参数拒绝；Rust char排除surrogate，不能用宿主非法UTF16码元混入语言字符串来测试非标准状态。

- `(string->utf16 string) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-2e3fba81142782608a83`。

省略端序时固定生成大端UTF16字节，无自动BOM；补充平面标量拆为高低代理对，字符串自身FEFF仍作为数据。独立encode_utf16模型核对默认输出与显式大端一致，结果可变且与源存储独立。零参和三参由arity枚举拒绝；默认大端不依赖本机端序，因此跨平台共享代码的结果字节可保持一致。

- `(string->utf16 string endianness) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b79ca24e0ab35f6eea52`。

双参数UTF16编码按big/little选择每个16位码元的字节顺序，代理对的高低码元顺序不随字节端序反转。独立模型覆盖多种标量并逐字节核对，另检查返回对象可变且不共享源存储。全arity反例拒绝缺必需字符串和多于可选端序的实参；此过程不添加BOM，不能与带BOM流式codec的默认策略混同。

- `(string->utf32 string) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-22e7ed7fc143a8f513cf`。

省略端序的UTF32编码固定按大端为每个Unicode标量生成四字节，不加BOM，补充字符仍占一个32位字。独立标量word模型检查NUL、FEFF和10FFFF等边界，另验证新结果可变且独立。非法参数数量由统一arity测试拒绝；字符串以标量而非UTF16码元遍历，因此不得把一个补充字符错误编码成两个代理值。

- `(string->utf32 string endianness) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-2dd666c3c68c4a1841f5`。

UTF32双参编码以big/little选择四字节标量word顺序，每字符恰占四字节且不添加BOM。独立模型由char整数生成be/le数组，对照补充平面、非字符码点及FEFF；新Bytevector可变并与原字符串独立。少参与超出可选端序数量由arity反例拒绝，循环逐标量计工作量，语义结果不依赖宿主locale或机器字宽。

- `(utf8->string bytevector) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f55525dd0af684f04348`。

UTF8按标量解码为新可变字符串，BOM保留为数据；非法字节按冻结JDK消费分组替换，不用from_utf8_lossy拆分surrogate前缀。十九个直接样例覆盖完整/截断代理、过长、最大标量及后继ASCII，另验证两次结果和原字节存储独立；双VM35组专项已复验。非字节对象拒绝，端口转码器的独立错误处理规则不随本入口改变。

- `(utf16->string bytevector endianness) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-51a5cca640aaf369d3c3`。

双参UTF16解码先查开头BOM，存在则覆盖传入端序并移除该BOM，否则使用给定big/little；合法代理对合成单标量。mandatory测试在反向端序参数下检查BOM探测，独立存储测试验证可变结果及多次解码不共享。错误端序符号、非符号及非字节对象拒绝；孤立代理与奇数字节尾按替换规则处理，不以宿主UTF16字符串保存非法码元。

- `(utf16->string bytevector endianness endianness-mandatory) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-566e5b342fe7ceffd61e`。

第三参数按Scheme真值判断，只有#f允许探测并剥离BOM，0、空表、空字符串和过程都强制使用传入端序并把BOM当数据。直接测试逐个覆盖这些真值及省略/#f两分支，避免只接受#t的宿主布尔误实现。错误端序依然拒绝，强制端序不绕过码元合法性检查；UTF16畸形代理和尾字节还由独立编码边界专项控制。

- `(utf32->string bytevector endianness) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-5070e1296a1b6f0b2573`。

双参UTF32入口允许首word BOM覆盖传入端序并消耗它，没有BOM则用显式端序。每个完整word必须是合法Unicode标量，surrogate和大于10FFFF改为FFFD，剩余1至3字节合并一个替换。mandatory与独立存储测试检查BOM两序、结果可变和不共享，非法端序及非字节对象另拒绝；不允许将负i32直接转成Rust char。

- `(utf32->string bytevector endianness endianness-mandatory) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-6c8572f0e88e1bedeaec`。

第三参数非#f时固定使用给定端序，开头FEFF作为字符数据，#f或省略才允许BOM探测；该参数不限宿主布尔对象。测试逐项使用symbol、0、空表、字符串、向量和过程等真值，并检查反向端序与空输入。错误端序仍拒绝，UTF32非法标量与不完整尾word用单替换处理，返回新可变字符串而不暴露原字节缓冲区。


## r6rs-lib-Z-H-4.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-4.html)

- `(find proc list) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-cbe4882c6158bb82b83f`。

逐个以proc检查当前元素，返回第一个真值命中元素的原句柄，全部访问且没有命中才返回#f。私有Scheme调用保留原动态环境及continuation，找到元素后不读取未访问的点尾或环后缀；源码与JVM一致。正例检查结果3及元素原身份，反例分别检查arity和实际遍历原子尾；坏proc载荷的新增差异另有专项记录，不从should前缀建议推导全列表预检。

- `(for-all proc list1 list2 ... listn) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-5f50df9f8fc9852789a8`。

多列表仅检查决定结果所需的当前前缀，空列表组返回#t，任意proc结果为#f立即结束，最后一组调用处于尾位置并保留实际值。固定JVM合同还允许最后回调的零或多值传播。独立10000轮交替尾调用模型核对帧深度和42，原例核对空结果及3；缺列表或已触及坏尾的反例可捕获，不能对未访问点尾预扫描。who缺失已另作兼容缺陷记录。

- `(exists proc list1 list2 ... listn) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-dfd3418f1afefb4b46e9`。

空列表组返回#f，按列表头组合调用proc，首个非#f原值直接作为结果；没有命中才检查下一组。最后组用尾apply，冻结实现合同的零值也原样传播，与for-all的末尾多值规则对应。实际前缀才进行pair和长度同步检查，保留官方点尾短路及循环未访问后缀行为；原例、独立尾帧模型和缺列表/已触及坏尾反例分别执行，具体错误载荷另有新增专项。

- `(filter proc list) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-02d006d42ee04373c70c`。

先按冻结JVM合同验证proc和proper-list，再从左至右调用谓词；结果仅为#f时剔除元素，其他真值保留原对象，并以新spine维持输入顺序。捕获谓词continuation重新进入不会修改上次已返回结果；独立身份和旧结果观察测试实际覆盖。反例检查坏列表和谓词多值单值上下文，新专项补非法列表在任何回调副作用前拒绝；这项预检不扩散到find等前缀搜索。

- `(partition proc list) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-a0adf3ac06c6304263b7`。

返回两个值而非单一列表：第一列表保留谓词真值元素，第二保留假值元素，各自顺序与原输入一致且元素身份不变。两条反向spine仅使用新cons，捕获回调continuation后再次求值不修改之前返回结果；空输入恰为两个空表。正例核对身份、空多值和重入旧结果，反例核对非法列表及回调多值；JVM预检输入后才回调的差异已纳入本轮修复。

- `(fold-left combine nil list1 list2 ...listn) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-ab0f5111353c432afe1a`。

所有列表预先检查存在且等长，然后验证combine过程，空列表直接返回nil。按左至右顺序以累加器为第一个实参、各列表当前元素随后调用combine，循环为尾调用；标准nil是初值参数名，不代表必须空表。独立嵌套list模型和调用日志明确区分顺序与累加器位置，反例检查坏过程和不等长；缺列表诊断与验证优先级的新增兼容差异单列保存。

- `(fold-right combine nil list1 list2 ...listn) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-7bf629177dd621f40ff5`。

所有列表存在且等长的验证先于combine检查；先递归处理尾部，再以各列表当前head为前置实参、递归结果为末尾实参调用combine，所以回调从右至左。空输入返回初值，不强制它是空表。双列表嵌套结果及副作用日志具有独立预期，足以区分右折叠和把参数倒序的左折叠；反例验证过程域与不等长，非尾增长继续由VM资源任务约束。

- `(remp proc list) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-9ee912c854a438dd15ba`。

验证原proc后，通过私有filter调用(not (proc value))，因此剔除谓词真值而保留#f对应元素，顺序和元素原句柄保留。复用filter也恢复JVM在非法完整列表上先校验再回调的政策，避免点尾前已执行用户副作用。身份正例及continuation重入后旧结果测试已迁移，非法列表和多值谓词反例执行；包装器不捕获用户异常或建立新的动态环境。

- `(remove obj list) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-ad371dd5a322b3748eeb`。

以私有equal?闭包调用remp，删除与obj结构相等的全部元素，而不是只删除首个或只按对象身份比较。测试让两份不同但结构相等的可变list作为目标与元素，明确要求全部删除；没有被删除的元素沿用原句柄、输入链不变。二参数arity与实际坏列表反例分别检查，底层equal?的图遍历及资源边界按其自身合同处理，不在此承诺任意大小环图都可完成。

- `(remv obj list) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-3a3866d65f15ba88766d`。

通过私有eqv?谓词包装remp，对每个元素按当前语言的eqv?规则删除，保留其余元素顺序与原对象身份，输入不修改。基础eqv?的精确性、负零和对象存储身份由基础合同定义，本包装不另做Rust强转。可变list同一对象出现两次的正例要求全部删除且其余b保留；arity与非法列表的遍历类型反例已执行，新filter预检路径由共同列表专项补充。

- `(remq obj list) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-26b4334a98157b7663ef`。

以eq?为比较器调用remp，删除所有匹配身份的元素，不能因结构相同但存储位置不同而额外删除。结果保留未删除元素的原Value句柄和顺序，原链不会就地重写。正例用重复出现的同一可变list及独立b观察身份和输入不变；反例核对缺参、多参和实际坏列表。数值eq?的冻结实现政策由基础对象合同另记，包装本身不强化R6RS未规定的数值身份。

- `(memp proc list) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-417aa0cc9b97fc1af9fe`。

逐元素调用proc，首次真值时返回当前子链本身，不复制链、也不返回元素或谓词值；完整无命中返回#f。允许未访问点尾或环后缀，实际访问到坏尾才由car/cdr拒绝，符合冻结前缀访问政策。正例以eq?确认返回原tail并核对短路；非法列表与回调单值域反例执行，坏回调的who/message/irritants由本轮公共检查修复补充，不预先扫描整个链。

- `(member obj list) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-30726ca103fe263d4fa6`。

私有闭包用equal?比较obj与当前元素，再由memp返回第一个匹配位置的原子链；结构相等但不同存储的key可以命中。正例让different与key结构相同但eq?不同，要求member结果eq?原tail；点尾短路例保留未访问后缀。缺参、额外参数及到达原子输入的反例均执行，结构比较仍受equal?预算限制，不把任意图可终止性作为本包装的额外保证。

- `(memv obj list) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-70faffc4112b3411ed1d`。

使用eqv?包装memp，返回首次匹配的原tail并保留所有后缀，未命中完整空尾返回#f；不以equal?替代，也不返回新构造的相同内容列表。身份正例和(a . ignored)短路正例实际覆盖，不遍历命中后的点尾。二参数arity和已到达非法输入由反例验证；数值精确性及负零按现有eqv?实现合同，不在包装中转换或归一化。

- `(memq obj list) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-78cc48cf4a3f9c0972da`。

用eq?按身份搜索，并由memp保留当前tail原对象；正例同时证明相同key命中和仅结构相同different不命中，避免与member混同。到达匹配时不读取后续链，符号在点尾列表中的命中例实际通过；没有匹配且遇坏尾仍应拒绝。arity与遍历类型分别有反例；数值身份遵循已记录冻结策略，不声称标准对所有数值eq?都作统一规定。

- `(assp proc alist) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-52f186205e2aae4dac79`。

遍历关联表，先取当前entry的car作为key传给proc，首次真值返回entry原pair，不返回外层tail或新复制项。正例以eq?确认entry身份，并检查命中后未访问非法后缀；实际访问到非pair entry时应由car拒绝。arity、原子关联表与回调多值有真实反例，新增公共检查保存坏proc原身份；动态逃逸仍在原VM环境，不预先验证未访问的全部entry。

- `(assoc obj alist) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-cef84dbec8ea4aae6e23`。

通过equal?包装assp，以结构比较每个entry的key，返回首次匹配entry原对象。不同存储但结构相同的key正例明确要求eq?原entry；命中后的bad entry和点尾不应影响结果。未命中而实际走到bad entry则抛assertion，真实反例覆盖这一区别；未就地修改关联表，比较深度和资源限制由基础equal?继续约束。

- `(assv obj alist) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-7944d8dec789aa8843af`。

以eqv?比较关联entry的key，由assp保留第一命中pair原身份，不复制entry或返回它的value。正例同时检查同一可变key身份以及符号命中后不继续读bad entry；未命中而访问到非pair entry时反例必须产生assertion。数值eqv?的精确性、符号零等规则由底层统一提供，包装不将key字符串化或使用Rust宿主相等比较。

- `(assq obj alist) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-6d58be872cfef4581dae`。

用eq?按key身份调用assp，原测试明确区分结构相同different不命中与相同key返回原entry。符号命中后保留bad后缀而不遍历，只有真正到达坏entry才失败，反例检查未命中路径。实现使用私有标准绑定，不受用户全局eq?或assp重定义影响；不改变entry或外链，数值eq?仍按冻结实现政策另行处理。

- `(cons* obj1 ... objn obj) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-28758547c36cac5d3cf7`。

至少一个实参，将除最后实参以外的对象按原顺序cons成新前缀，最后实参直接作为尾，允许它是原子或共享列表。源码在rest为空时返回first，否则递归并新建pair；测试同时核对(1 2 . 3)、共享cddr原tail和两次调用前缀独立，修改一次前缀不影响另一次。零参数必须抛arity对应的assertion，非尾递归深度及分配失败继续受资源任务验收约束。

- `(cons* obj) procedure`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-3c04892e15c65c2eb512`。

单参数是cons*的零前缀分支，直接返回该对象本身，既不建立单元素列表也不复制其存储。原测试以可变tail的eq?明确检查这个分支，并同时用多参数验证仅前缀新建、尾保持共享；因此不能仅按打印内容相等裁定身份。没有参数时依旧缺少必需first并产生可捕获assertion，公开过程不允许把零参解释为空表。


## r6rs-lib-Z-H-5.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-5.html)

- `(list-sort proc list) procedure`：正例方法关联6，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-35b03efb0f7fbcb88e6d`。

返回稳定排序列表且不修改输入，允许规范许可的尾共享。实现二分归并，相等键优先左侧，比较次数由归并递推得到O(n log n)；81种带位置标签的输入独立核对稳定性和原列表不变。续延重入不修改之前返回结果，比较器在当前动态环境执行；反例覆盖非过程、坏列表、arity、比较器参数及异常传播，不承诺未指定比较顺序。

- `(vector-sort proc vector) procedure`：正例方法关联6，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-bb8685070b1980077eec`。

先将向量转为列表作稳定归并排序，再建立新可变向量；输入向量可不可变均保持原内容，元素引用身份不深拷贝。81种标签序列核对稳定性，新结果修改不影响来源且续延重入不覆写先前结果；反例检查非向量、非过程、arity和当前环境的异常及逃逸。比较次数来自共享O(n log n)结构，未将新容器与新元素对象混为一谈。

- `(vector-sort! proc vector) procedure`：正例方法关联6，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9e57145182978053dc4c`。

对原向量写回排序元素，返回值未指定；本实现先完成共享稳定归并再逐索引写入，稳定性比该破坏式入口最低规范要求更强，但不扩大可移植承诺。81种输入核对目标内容及元素身份，空向量无实际写入可正常结束；错误arity、非过程、非向量及非空不可变目标为反例。异常与call/cc保留调用方上下文，不由当前先排序再写回推导所有资源失败都具有事务性。


## r6rs-lib-Z-H-6.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-6.html)

- `(when <test> <expression1> <expression2> ...) syntax`：正例方法关联3，反例方法关联16；已逐项复审，限记录范围。ID：`declaration-ef5fd45e3fb16f82c7af`。

when要求test及至少一个表达式，降为核心if的真分支begin，test为假时返回未指定值且不执行正文。副作用将x改2的正例和尾矩阵确认末项完整零一多值，(when #t)和(when)在eval的syntax反例拒绝。未选分支结果未指定，未添加布尔返回约束；正文不是定义区域，不能以定义填充必需表达式。

- `(unless <test> <expression1> <expression2> ...) syntax`：正例方法关联3，反例方法关联16；已逐项复审，限记录范围。ID：`declaration-3209f1eee5332d9ae69f`。

unless同样要求非空表达式正文，以核心if的假分支begin实现，仅#f选择正文，不经用户可遮蔽的not过程。固定(unless #f 1)返回1，尾矩阵逐项验证零一多值及tail；省略正文或test的反例均为syntax。test为真时返回未指定值且正文不执行，不以实现的未指定对象打印来约束可移植程序。

- `(do ((<variable1> <init1> <step1>) ...) (<test> <expression> ...) <command> ...) syntax`：正例方法关联3，反例方法关联16；已逐项复审，限记录范围。ID：`declaration-3ed7a6c05286ced96833`。

lower_do要求正规绑定与非空终止测试，为每个变量取init和可选step；无step复用旧变量。递归调用的所有step在旧Env计算完后一起作为新调用实参，正文命令非末结果可丢弃任意值数，终止表达式允许为空。Fibonacci同步更新与10000轮累加正例，以及重复变量/四字段绑定syntax反例核对；尾矩阵覆盖终止结果的全部值。

- `(case-lambda <case-lambda clause> ...) syntax`：正例方法关联3，反例方法关联19；已逐项复审，限记录范围。ID：`declaration-44254d9e516c6d1cec58`。

每条clause按lambda编译并保留源序，CaseClosure选择第一条能接受实参数目的闭包，支持固定、rest及点形参；所有闭包共享定义处捕获单元。零/一/多参和重叠rest优先、跨子句赋值正例核对选择与捕获；空子句集合的创建合法但任何调用arity失败，单子句多参数及缺正文反例另拒绝。末项tail与普通lambda一致，无宿主递归分派。


## r6rs-lib-Z-H-7.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-7.html)

- `(define-record-type <name spec> <record clause>*) syntax`：正例方法关联7，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-6920817943f429672d38`。

record_form解析单标识符或三标识符命名，按type的上下文生成默认maker、predicate和字段操作，RecordSetup保留初始化前记录环境。各子句至多一次，未知及非正规子句拒绝；底层建立rtd/rcd后绑定操作而非以普通变量模拟记录名。正例核对默认和显式名、局部生成性及前缀导入，反例核对未知、重复和错误字段形状。匿名nongenerative跨eval身份缺陷已有独立失败、修复专项及同候选完整迁移证据。

- `fields auxiliary syntax`：正例方法关联7，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-0654c1b899748c138217`。

fields只在记录子句位置解释，省略或空子句均产生零个本级字段；单字段标识符默认immutable，显式mutability按合法长度解析，保持声明顺序并只给本级字段编号。父字段由描述符偏移继承，三层正例核对a/b/c顺序。辅助绑定独立引用或应用、重复fields和过多字段名称被静态拒绝，不把fields作为运行时过程。

- `mutable auxiliary syntax`：正例方法关联7，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-79fbb225bfbab6f055f7`。

mutable字段接受(field-name)默认操作名或同时显式accessor/mutator的四元素形状，不接受仅给一个操作名的三元素形状。实现将可变位写入描述符，并在相同实例槽生成setter，正例修改父字段且经子实例和前缀导入可见。mutability辅助可重命名但必须有相应绑定；独立使用、少/多名称反例为语法条件。

- `immutable auxiliary syntax`：正例方法关联7，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-6f9111a572022b38b683`。

immutable字段只生成accessor，允许默认或单个显式accessor名称，不生成mutator；省略mutability的字段同样不可变。正例检查显式get-color及不可变字段读取，过程式record-mutator对immutable字段必须拒绝，不能靠未导出setter掩盖底层可写。辅助裸引用、应用及额外setter名称静态拒绝。

- `parent auxiliary syntax`：正例方法关联7，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-e96dd3867eccf886267e`。

parent必须引用可见的语法记录名，展开为父rtd和rcd引用，继承字段及constructor协议，不把名字当表达式反复求值。导出重命名父类型及子实例操作正例验证绑定身份；与parent-rtd互斥，缺名字、自身无外层定义及辅助独立使用被拒绝。sealed父由共同描述符路径拒绝，不因语法继承绕过。

- `protocol auxiliary syntax`：正例方法关联7，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-e86bb3ba352b6e672c99`。

protocol有恰一个表达式，RecordSetup只求值一次并经%record-require-protocol检查procedure；显式#f不得冒充省略协议。根类型接收分配器，子类型接收组合父构造器的n，三层转换正例按层改变字段，副作用记录核对表达式和协议各一次。protocol正文可引用已生成的其他运行时绑定，正在初始化的记录名可见性仍独立受限制。

- `sealed auxiliary syntax`：正例方法关联7，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-ea315444180249f0e7ec`。

sealed子句要求一个字面布尔值，默认#f，与opaque分别存储；sealed类型仍可构造和访问，只禁止作为新类型的父。描述符元数据正例区分本级sealed和父关系，底层make_type及公开构造入口均拒绝扩展sealed父。重复子句和缺值静态拒绝，不能执行任意表达式作为sealed参数。

- `opaque auxiliary syntax`：正例方法关联7，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-31ac082d7b6b33de4836`。

opaque只接受字面布尔值，保存本级声明和从父继承后的有效值；子声明#f不能公开opaque父的实例。record?对opaque实例假且record-rtd拒绝，类型专用predicate/accessor仍能工作；正反例分别检查这两类观察能力。nongenerative兼容检查比较声明opacity而非只比较继承结果，避免错误合并不同声明。

- `nongenerative auxiliary syntax`：正例方法关联7，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-2e44b0e54a6aea0af0ba`。

无子句为每次运行生成新类型，匿名子句在展开时分配UID，同一次展开的重复执行共享而独立eval不共享；显式UID必须是标识符并按符号注册。复用前检查父身份、字段有序名与可变位、sealed和声明opaque，忽略显示类型名。epoch加声明编号修复跨eval碰撞，直接六场景覆盖共享、生成、独立eval及宏展开；不兼容与非标识符UID反例保留。

- `parent-rtd auxiliary syntax`：正例方法关联7，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-42fa22157777f465622b`。

此子句有恰两个表达式，分别必须得到rtd和与之匹配的rcd，不能使用#f表示缺省父；两表达式各求值一次，与parent互斥。实现先以require-rtd/cd校验域，再由constructor描述符检查实际类型身份；正例核对继承两字段及副作用各一次，三个负例分别拒绝两个#f、缺cd及另一个类型的cd。

- `(record-type-descriptor <record name>) syntax`：正例方法关联1，反例方法关联6；已逐项复审，限记录范围。ID：`declaration-4b83bdaeef7c1a60694e`。

恰一个参数且为可见的语法记录名，通过record_reference解析卫生绑定后Load对应rtd，标准条件类型走Standard；参数不作为一般表达式求值。返回实例的真实类型与显式描述符eq?、库导出重命名正例确认身份。普通变量遮蔽记录名及在自身初始化中无外层记录可用时编译拒绝，防止用字符串全局注册表绕过词法可见性。

- `(record-constructor-descriptor <record name>) syntax`：正例方法关联1，反例方法关联6；已逐项复审，限记录范围。ID：`declaration-da31385d9f187ecf3afd`。

与record-type-descriptor共用单记录名和绑定解析，但返回该声明的rcd槽，保留实际protocol及父构造链；标准条件没有显式槽时从其rtd建立默认rcd。parent-rtd三层与两层正例验证返回物确能组合构造而非只打印描述符。错误词法记录名拒绝，另一个类型的合法rcd不能与本rtd混合；普通变量遮蔽检查走两形式共享的record_reference。

- `(make-record-type-descriptor name parent uid sealed? opaque? fields) procedure`：正例方法关联4，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-e6c521c8e50639a67533`。

严格六参，按name、parent、uid、sealed、opaque、sealed父限制和fields顺序验证；fields必须vector，各元素为二项proper list和有效mutable/immutable符号。记录保存本级字段次序与父偏移，uid相同时复用兼容描述符，显示名不参与身份。固定元数据与布局正例、十种坏域及双坏参数优先级反例分别验证，不以过程接口字段同名推导语法声明允许重名。

- `(record-type-descriptor? obj) procedure`：正例方法关联2，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-b514ee4a387443cd758c`。

单参的总谓词，仅Object::RecordType为真，构造描述符、实例和即时值为假，不把heap.get失败当作参数域异常。固定opaque记录例同时比较rtd、cd、r三类对象，直接公开过程矩阵另验证少参/多参为arity并在每次失败后恢复VM。谓词只判断类别，不公开opaque实例的实际rtd或比较两个nongenerative描述符的兼容性。

- `(make-record-constructor-descriptor rtd parent-constructor-descriptor protocol) procedure`：正例方法关联3，反例方法关联5；已逐项复审，限记录范围。ID：`declaration-b8771b1e4c2f5cecd4e8`。

三参依次检查rtd、可选protocol过程和可选父构造描述符，#f在过程接口表示默认策略，不能沿用到显式语法protocol。父描述符必须匹配rtd.parent；自定义父协议不能由默认子协议扩展，自定义子协议需显式父描述符。多个坏参数时procedure错误优先于parent错误，有独立诊断后缀观察；生成constructor及后续实例创建另走VM调用。

- `(record-constructor constructor-descriptor) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-95bf6ee961f8591b0441`。

严格一参且必须构造描述符，先在%rcd-rtd验证域再建立Scheme协议链。protocol在生成constructor时调用，返回值必须procedure；错误条件保留who=record-constructor、规定的JVM兼容message及原返回对象irritant，未捕获为uncaught。零字段默认构造、父子参数变换、continuation逃逸与wind清理正例和九种坏域及非过程返回反例分别验证，失败后同VM恢复不遗漏控制帧。

- `(record-predicate rtd) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-0d7684d87b318f1ae66c`。

工厂一参并要求实际rtd，返回固定一参谓词；实例的实际类型等于rtd或沿parent链可达rtd才为真，父实例不被子谓词接受。非实例均为假，opaque不改变专用谓词。父子默认构造结果明确为父/子都真、子谓词对父实例假；opaque例和生成谓词少多参反例独立检查，不能使用通用record?替代该语义。

- `(record-accessor rtd k) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-68fcc99ab43d07f8e102`。

工厂两参且k只选择rtd本级字段，生成过程一参，接受rtd及后代实例并读取offset+k原值。opaque不阻止已知rtd读取，非实例与不兼容实例拒绝；即时值不能泄漏heap.get的type错误。布局独立模型逐槽验证，1/2/1048575/1048576/负值/非精确值区分本级范围和实现上限，并在失败后同VM继续求值。

- `(record-mutator rtd k) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-0720b85853f5cfdaa727`。

工厂要求有效本级k且字段mutable，返回固定两参的写过程；先检查实例为rtd或后代再更新offset+k，结果未指定。不可变字段在取得mutator时就拒绝，不延迟至实例写入。独立多层模型保证同名及父子槽不互相覆盖，opaque正例可写，坏实例和两层索引错误及arity直接核对宿主类别，不以通用guard吞掉的同类条件掩盖差异。

- `(record? obj) procedure`：正例方法关联2，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-e4a6ead10d8ee27478c9`。

单参总谓词，只有非opaque Record实例返回真；rtd、构造描述符、过程和即时值均假，继承opaque实例也假。专用predicate仍可接受隐藏实例，这与record?的公开可见性政策分开。固定opaque正例同时核对专用谓词、可写访问及多个非实例假值，另有两种公开arity错误及同VM恢复，谓词不对opaque对象抛域错误。

- `(record-rtd record) procedure`：正例方法关联2，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-fbe5ac2c8c45be6ac232`。

单参且只接受非opaque实例，返回实例实际rtd原身份；不能因持有父accessor而把实际rtd降为父描述符。opaque实例、描述符自身、构造描述符与即时值都拒绝，少多参优先arity；即时值以前错误返回type已加入直接assertion分类回归。专用predicate/accessor可用不意味着通用record-rtd必须公开opaque身份，两种接口权限保持区分。

- `(record-type-name rtd) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-23a3aaf8e6c2248af607`。

严格一参并以descriptor校验实际rtd，返回创建时保存的本类型显示名称符号。不同nongenerative声明显示名不同仍可复用原rtd，所以结果来自已复用描述符本身，不从最近一次请求重新命名。元数据例返回leaf而非base，实例参数被拒绝，少多参优先arity；显示名称既不是UID，也不能作为父子或类型相等判断依据。

- `(record-type-parent rtd) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d32a1233e27f43a821ed`。

单参rtd检查后返回原parent描述符对象，基类返回#f，不创建父类型副本或返回父构造描述符。固定元数据例以eq?比较leaf的parent和base，并检查base无parent；非法构造描述符参数和少多参被拒绝。opaque父并不隐藏已知rtd的parent元数据，通用record-rtd的实例可见性规则不能套用在这个持有rtd的检查接口。

- `(record-type-uid rtd) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f01ac73d9e20fee3813f`。

严格一参rtd，uid存在时返回同名符号，否则返回#f；UID不等于显示name，也不由父uid继承。固定leaf-id与empty的#f以及同stable UID不同显示名复用例分别验证，#f作为错误rtd和公开arity错误被拒绝。符号内部名称共享不改变eq?/symbol=?按名字的语言身份，未指定UID的语法生成策略仍属于单独generativity复审。

- `(record-type-generative? rtd) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-1749a726e5872b059e72`。

单参rtd检查后以uid是否缺省决定布尔结果，与fields是否为空、opaque和sealed无关。固定empty无uid为真、leaf有uid为假以及不同显示名称的stable复用例独立核对；实例和arity错误被拒绝。本声明只复审已建立描述符的标志查询，不由查询正确性推导全部动态eval、匿名nongenerative和跨会话生成身份策略已完整验证。

- `(record-type-sealed? rtd) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-083ab1a7162a1a5883d9`。

严格一参rtd并返回本类型声明的sealed布尔值，不将父是否opaque、字段是否immutable或存在子类型当作sealed标志。固定base为假、leaf为真，同时核对两者opaque和本级字段；构造描述符及少多参拒绝。sealed父的扩展拒绝另有独立过程反例，本查询不会通过分配替代描述符改变父子身份或修改原类型。

- `(record-type-opaque? rtd) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-bd25106ce3da8ddd54af`。

单参检查后返回继承合成的实际opaque，而不是仅declared_opaque；父opaque为真时子即便声明#f仍为真。元数据例同时比较opaque父、声明透明的子和透明empty，隐藏实例仍可由已知rtd的专用操作访问。#f错误rtd与arity拒绝，不把UID兼容检查所需的原声明值混入对外查询结果。

- `(record-type-field-names rtd) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-85553f04eac29dc2cc98`。

严格一参rtd，按本级fields声明次序产生符号vector，不含父字段；零字段返回空vector。为对齐JVM每次返回可变独立副本，修改leaf副本后重新查询仍为原字段，base保持自己的x/y。实例错误参数与少多参拒绝。向量可变性属于实现选择，本项目明确选定且有修改后不影响元数据的测试，不将它视为所有R6RS实现强制政策。

- `(record-field-mutable? rtd k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-00c2b4cc93de5e5d06e8`。

严格两参，检查rtd后将k按精确非负20位范围和本级字段长度分层验证，返回声明时保存的布尔可变性。父同名mutable字段不改变子immutable同名字段，固定元数据例明确比较二者；坏rtd及少多参拒绝。边界专项核对支持范围内越界为assertion而非range，超20位才是实现range，错误后VM继续可用。


## r6rs-lib-Z-H-8.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-8.html)

- `(with-exception-handler handler thunk) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-e6d974aa8bbbb72e8130`。

严格两过程实参，安装handler后零参调用thunk并透传其值束，在动态退出时撤销安装身份；handler内raise用先前处理器，可继续返回后重新安装。事件序列和处理器续延再入分别验证正常及非局部路径。错误handler实际arity和错误thunk零参应用通过当时处理器链传播，不用宿主嵌套解释器执行回调。

- `(guard (<variable> <cond clause1> <cond clause2> ...) <body>) syntax`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-c6984fa88ec7a59c28cd`。

绑定异常对象后在guard自身的继续与动态环境求值隐式cond，匹配子句最后表达式保持tail；正常body零值透明传出。无匹配子句时resume原抛出位置并使用外层handler重抛，事件测试明确验证wind退出与再入。七种缺绑定/body、非法变量及cond子句语法被eval拒绝，避免只验证正常guard而不检查语法完整性。

- `=> auxiliary syntax`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f6831767e996eb46715c`。

exceptions库的=>与base同一辅助绑定，guard子句通过正常cond编译识别，测试真值一次求得后作为唯一实参传接收器，接收器在guard外层动态环境运行。独立事件例核对test/outer顺序与返回42；缺接收器或额外操作数的=>形状被拒绝。本声明只复审guard暴露的辅助绑定，不替代所有cond卫生或导入组合。

- `else auxiliary syntax`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-353ad742f7d95519d19c`。

exceptions库else共享base辅助身份，guard最后else子句作为无条件后备，仅无显式else时才自动补充重抛分支。零值正文不错误触发else，处理器尾递归不增加普通返回链；非末尾else通过新反例拒绝。本项不把用户绑定同名字串的普通变量误认为else，也不将隐式fallback算作用户可见额外分支。

- `(raise obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-752916376036de1a3b5a`。

严格单参且对象不必是条件，撤下当前handler后将原对象单参传给它；正常返回任何值数都新抛&non-continuable，不能返回raise调用方。新增载荷复审要求按JVM附message并将处理器原返回值束放irritants，vector身份保持，具体载荷是兼容政策。无handler的嵌入行为返回结构化uncaught，公开arity与处理器失败路径单独核对。

- `(raise-continuable obj) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d38b47e633f8365a0600`。

严格单参接受任意异常对象，处理器调用期间使用先前handler，返回后恢复自身并将完整零/多值束继续交给原调用位置。条件accessor中的零值、三值和处理器续延二次恢复均有精确预期，错误handler arity及公开少多参单列为反例。实现通过显式Frame保存控制状态，没有在宿主Rust栈递归重入求值。

- `&condition condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-8c01caedf081cacb7c13`。

根条件描述符无父类及字段，非sealed且非opaque；简单条件按此身份的后代记录定义，复合条件另有不相交表示。opaque子条件仍可由条件接口识别；空复合条件不包含&condition组件，普通描述符与非条件不能冒充条件类型。标准描述符初始化后不占用户UID登记额度，这属于实现政策。

- `(condition condition1 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-51b469760f0999caa466`。

零或多个条件按组件顺序扁平拼接，重复简单对象仍保持eq?身份，空及多组件使用复合Condition，单组件也采用规范允许的复合表示。#f与其他非条件参数拒绝，修复即时值错误归类后未捕获码与JVM同为assertion。65536组件及资源限制另行公开，复制分配的成本不由语义正例代替验证。

- `(simple-conditions condition) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8edf858725573831965b`。

单条件返回仅含原对象的列表，复合条件返回按原构造顺序扁平化的组件列表，空条件得到空表；vm.list以不可变参数构造列表，不复制简单记录对象。opaque简单条件同样可拆分。少/多参和非条件即时值均有失败反例，标准允许修改列表的效果未指定，项目不依赖这种违规修改结果。

- `(condition? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-94e08c034fd0766d4a14`。

对任意对象返回布尔：空或非空Condition与&condition后代记录为真，普通记录、描述符、数值与其他基本对象为假。识别不依赖record?，因而opaque条件不丢失身份。总性矩阵核对十一类非条件及少/多参，不能把工厂要求的条件类型域误施加到这个总谓词上。

- `(condition-predicate rtd) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-dd13e842c795266a14e5`。

只接受&condition后代rtd，返回持有该描述符GC根的单参原生谓词，按组件存在性判定后代匹配；空复合条件为假，opaque条件有效。错误rtd即时值与普通rtd拒绝，公开工厂及生成谓词错误arity均按JVM使用arity码；这些补测避免guard把旧type/assertion差异吞成同一个真值。

- `(condition-accessor rtd proc) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-3270d448180b8833de81`。

先验证条件rtd再验证proc，返回单参过程选择第一个匹配组件并经Action::Apply调用，保留续延及零多值。缺组件不调用proc，坏proc现在构造含who、message与原实参irritant的Scheme非继续异常，未捕获码uncaught；两级arity另为arity。这些诊断细节是JVM兼容政策，规范只要求相应条件及应用行为。

- `(define-condition-type <condition-type> <supertype> <constructor> <predicate> <field-spec1> ...) syntax`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-937534b6eab6a6867b27`。

语法各名称须标识符，field/accessor为严格二元素列表，展开成默认协议记录与条件谓词/访问器；自有字段不可变、非sealed和非opaque，父字段在构造参数前部。同名field但不同accessor合法，重复绑定或非法字段拒绝；跨库宏、rename与eval保留绑定身份，不将这一路径扩展为全部语法卫生已证明。

- `&message condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-2f1f95ea646e959b9b98`。

&message是&condition的直接后代，只有不可变message字段，非sealed及非opaque。独立父链模型同时验证本类型、祖先与兄弟谓词关系，字段矩阵保持原载荷身份；非条件对象不能因可打印或具有字符串表示就识别为消息条件，具体error过程的message字符串域另行约束。

- `(make-message-condition message) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-eb3db6fd776ac73f355b`。

严格单参，每次创建具有标准&message描述符的简单条件，message按原Value句柄保存，不字符串化或复制。原list和vector载荷的eq?均保持，少/多参拒绝；官方等价define-condition-type没有额外message必须字符串的构造器域，不将error过程的独立must条件误加在此接口。

- `(message-condition? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-70f49aa8a480e6fb3f55`。

单参总谓词，对简单&message后代或含其组件的复合条件返回真，对空复合及其他对象返回假。独立父链矩阵核对消息与warning等兄弟互不混淆，十一类非条件域矩阵及少/多参反例通过；判定依据描述符继承，不依据message字段内容或字符串形状。

- `(condition-message condition) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d6d5f4a0aa89b86bc075`。

严格单参，按组件顺序取首个&message后代的message字段，返回原载荷对象。多组件例排除开头warning并用vector eq?核对未复制；#f、空复合和仅warning条件及少/多参拒绝，修正后即时值域错误为assertion。该操作不推导消息一定可打印成字符串，也不改变条件原组件。

- `&warning condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-0d405d8ea783f592969e`。

&warning由无自有字段的标准描述符表示，直接父类型是&condition，不是&serious。初始化固定父链接并创建不可变字段的记录类型；独立层级矩阵构造warning后遍历全部谓词，既验证warning真也验证serious/error/violation等无关类型假。条件类型标识符用于记录描述符语法，不作为普通值构造器调用。

- `(make-warning) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-0027229396755d216f14`。

零参构造新&warning简单条件，field_count沿父链计数仍为0；不是抛异常，也不自动附加message或who。独立父链模型实际构造后验证warning及所有祖先/非祖先谓词结果，原构造器arity测试给一个参数并要求捕获assertion。返回记录可参加compound condition，字段为空不表示它与空复合条件相同。

- `(warning? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d94bc48655a00be7081c`。

一参谓词对简单条件和复合条件中的匹配warning子类型返回真，对非条件对象返回假而不是抛域错误。层级模型核对匹配和不匹配类型，descriptor测试覆盖布尔、整数、表、字符串、向量、字节向量、过程、端口及描述符；零参和双参仍可捕获拒绝。判断通过记录父链，不依据类型显示名称字符串猜测。

- `&serious condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-a0e2c3266cb802084f84`。

&serious为&condition的无字段子类型，是&error与&violation共同祖先，warning不在其子树。独立父链模型为所有标准类型检查完整真假矩阵，防止把严重性标记仅实现成几个硬编码错误名。描述符初始化按父先子后建立标准记录父关系，条件字段继承机制与用户条件子类型使用同一records路径。

- `(make-serious-condition) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-b66053a839e3e6d96dba`。

零参返回新的&serious简单条件，父链没有字段，构造本身不触发处理器或模拟不可继续异常。层级模型检查返回对象被serious-condition?识别且不误判error或violation具体子类；原arity枚举确认额外参数拒绝。是否raise该条件由调用程序决定，不能因为类型名字serious就在构造阶段终止执行。

- `(serious-condition? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-472aab03d59184f75e6a`。

对&serious本身、&error及&violation派生条件返回真，也搜索复合条件分量，warning不匹配。独立层级矩阵以祖先遍历形成预期；通用谓词域测试确认全部非条件对象假而非抛异常。参数数量必须恰好一，零参和多参仍为错误，不能把total谓词误解为任何调用形状都返回假。

- `&error condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-6abec4e8370d404e7b5d`。

&error无自有字段，父类型为&serious，是标准&i/o条件树的祖先，与&violation平行。层级独立矩阵检查I/O类型对error谓词为真、assertion等violation子树为假，避免把所有可捕获错误都归入&error。定义作为标准记录描述符进入同一父链判断机制，message等附加信息通过独立条件分量组合。

- `(make-error) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-81ab7b01c7554edb2125`。

零参构造&error简单条件，返回对象满足error及serious谓词，不自动创建message、who或irritants。独立父链模型实际调用并检查各类型判断，原构造器arity枚举拒绝任意额外字段。此过程与可变参数的error抛异常接口职责不同，不能将两者按相似名称路由为同一个动作。

- `(error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-73d727748e07272a8110`。

单参error?识别&error及其I/O派生类型和复合分量，&assertion虽然是严重条件但不属于error树。独立祖先模型核对这一区别及所有标准类型，通用descriptor测试覆盖十二类非条件输入均返回假。少参或多参会拒绝，处理器能捕获调用形状错误，不能把Rust内部所有ErrorKind一律映射为此谓词真。

- `&violation condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-c1157083f9b452748e18`。

&violation是&serious的无字段子类型，作为assertion、non-continuable、implementation-restriction、lexical、syntax和undefined共同祖先。独立模型对全部标准条件建立预期父链并比较真假，特别与&error兄弟树区别。记录描述符负责继承，不要求把这些条件的构造值立即raise；异常控制由单独的raise路径承担。

- `(make-violation) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-4788defbdabedc900ef5`。

零参创建&violation简单条件，累计字段数为0，返回的记录满足violation与serious但不满足error。父链模型实际构造并检查所有谓词，原测试枚举给一参数时应拒绝。此构造器不会凭空加入断言、词法或语法子类别，也不会附加空字符串message，调用方可自行组合其他简单条件。

- `(violation? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-9139604ade3793e1d6e3`。

通过真实记录继承关系识别violation子树，复合条件只要有匹配分量就为真，message或warning单独出现不能匹配。独立层级模型核对所有标准类型祖先与非祖先，descriptor反例验证非条件输入假以及少参多参拒绝。total域行为和正确arity是两个分别检查的合同，不能用捕获所有错误返回假掩盖调用形状问题。

- `&assertion condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-e9f27cb0012a3690bbb3`。

&assertion直接继承&violation且无字段，表示断言或参数约束责任，不等同于带message或who的复合异常。独立层级矩阵要求assertion同时满足violation与serious，但不满足error和无关子类型。VM可把部分内部错误转为含assertion分量的条件；资源耗尽与固有限制仍有独立分类，不能全部并入本类型。

- `(make-assertion-violation) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-278b179968358eda3bda`。

零参返回不带字段的&assertion简单条件，构造本身不抛异常，和assertion-violation可变参抛异常接口区分。独立模型验证返回对象的全部祖先/非祖先判断，原arity反例给一字段要求可捕获拒绝。用户需要message、who或irritants时通过condition组合，不能把构造器暗中改为必需接收错误文字。

- `(assertion-violation? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6f162b69bd8b267810e8`。

一参识别&assertion记录或复合条件里的匹配分量，不把所有violation子类如syntax或restriction都判为assertion。独立祖先矩阵给出正负类型预期，descriptor测试对非条件值返回假并核对零/双参拒绝。此谓词不检查message字符串是否出现assertion字样，因而用户自定义子类型仍能按记录父链正确识别。

- `&irritants condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-7df2edab804b353ec6d8`。

&irritants直接继承&condition，自有一个不可变irritants字段，和error严重性分类独立。父链矩阵核对类型关系，descriptor载荷测试用原vector身份验证字段只保存Value而不复制或格式化。字段构造不擅自增加列表域要求，和error/assertion接口将剩余参数组成irritants列表的包装政策分开。

- `(make-irritants-condition irritants) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-4ae36434cf2541da2773`。

一参构造&irritants条件，按原Value保存载荷而不进行打印、深拷贝或替换成单元素列表。descriptor模型将vector作为字段并与访问器结果做eq?，证实任意载荷身份保留；原构造器arity检查拒绝零参及双参。构造字段的通用记录语义与抛异常包装自动建立实参列表的接口并非同一操作。

- `(irritants-condition? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8cee8837e18fbeab1da1`。

谓词按&irritants描述符识别简单或复合分量，字段内容的种类不影响条件类型判断。独立层级矩阵构造带列表字段的正例并核对其他条件类型是假，descriptor域枚举对非条件对象返回假。零参和双参拒绝，因此不能用忽略arity的宿主try-catch实现total谓词，用户派生记录通过父链仍应匹配。

- `(condition-irritants condition) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7618c0b085f59635338f`。

按复合分量顺序选择第一个&irritants子类型并返回其原字段，不合并多组irritants，也不复制载荷。descriptor测试将原vector放在第一匹配分量、第二放#f，要求返回eq?原vector；同一测试分别拒绝少参、多参、非条件、空复合及仅warning条件。实现以继承字段偏移定位，因此派生类型不改变访问器责任。

- `&who condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-698c7eedf0f1784ab078`。

&who直接继承&condition，只有一个不可变who字段，不是严重性或断言的子类型。父链模型对构造值核对所有标准谓词，descriptor测试进一步确认字段保留原对象身份；定义本身没有引入字符串化策略。error等包装对who的额外域约束是各自接口责任，不能反向给通用条件构造器增加未声明的强制转换。

- `(make-who-condition who) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-b26f249ab714d0d6316c`。

一参保存原who字段并返回&who简单条件，不把symbol名称转成字符串。descriptor测试甚至以可变vector载荷确认没有复制或额外字段域限制，访问器返回eq?原值；原arity枚举拒绝零参、双参。它不会抛异常或自动组合message，用户可以将其与任何其他简单条件组合，字段身份保持到后续访问。

- `(who-condition? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-04d8822468dc6ffc7a4f`。

单参检查是否有&who匹配条件分量，不根据载荷是否为symbol/string决定真值。独立层级矩阵核对who与其他标准类型的父链正负预期；descriptor测试对普通值返回假并核对少参多参拒绝。复合条件的分量搜索与condition-who访问器使用同一类型继承判断，但谓词缺匹配返回假，访问器缺匹配则必须报错。

- `(condition-who condition) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-06ee111f91cc8e6be7f6`。

从第一个&who匹配分量返回原who对象；复合条件前面的warning不妨碍查找，后面的第二who不覆盖第一个。descriptor模型通过原vector的eq?验证身份及首次选择，并覆盖非条件、空复合、无who、零参和双参拒绝。不能把缺who时返回#f当成通用访问器语义，即使某些错误打印器用#f代表缺失来源。

- `&non-continuable condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-8a21dca711220c58210e`。

&non-continuable直接继承&violation且没有字段，用来表示不可继续异常的处理器返回等责任。独立层级矩阵验证它同时匹配violation/serious而不匹配error、assertion或restriction。VM为处理器返回构造的message和irritants属于附加复合分量，不把这些额外载荷错误声明为本标准类型自有字段。

- `(make-non-continuable-violation) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-93906250a04dbc28f6e9`。

零参仅构造&non-continuable简单条件，不执行raise、不捕获当前续延，也不自行重放处理器。独立模型实际构造值并检查祖先/非祖先谓词，原arity测试将一个值作为字段传入时应拒绝。VM在不可继续处理器返回时可能再附加返回值束，但那属于错误控制包装，不能据此把公开构造器改为需要一个返回值参数。

- `(non-continuable-violation? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-fe6642bf0d5adaaf1637`。

单参按条件父链识别non-continuable分量；处理器返回零、一或多值产生的复合条件也应识别，原值束保存由独立控制回归核对。层级模型给出其他条件的负预期，descriptor枚举对普通对象返回假且对错误arity拒绝。不能以是否含message或某个错误码字符串代替类型判断，也不把所有raise对象都视为不可继续条件。

- `&implementation-restriction condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-ffb40b8b67f8f60fdde3`。

实现限制条件是&violation的无字段子类型，no-infinities和no-nans继承它；与assertion及宿主不可捕获Resource错误分别处理。独立父链矩阵验证其所有祖先和两个标准派生类型匹配。字节向量超固有上限已专项修复为该条件，不因实现自身容量有限就声称输入违反标准参数域，现场内存耗尽另按资源合同。

- `(make-implementation-restriction-violation) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-2465faa3df092d8ce95d`。

零参构造无字段的实现限制简单条件，供调用方组合和raise，不立即触发资源预算。独立层级模型验证返回类型与祖先，原构造器arity枚举拒绝额外实参。该过程没有接收容量或message的隐式参数，相关信息需由其他简单条件提供；能够构造此对象不等于系统分配器已经耗尽时仍保证可分配新错误对象。

- `(implementation-restriction-violation? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-84c7830deca6cb105718`。

单参识别实现限制本身及其no-infinities/no-nans子类型和复合分量。父链模型核对所有标准类型，字节向量直接回归实际捕获固有限制并确认原存储及同VM恢复；非条件输入假、零参/双参拒绝由descriptor枚举检查。不能将任意&violation或所有宿主内存预算终止都归为此可捕获条件。

- `&lexical condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-2baa78dd240795a6fa06`。

&lexical直接继承&violation且无字段，用于非法词法表示，不等同于&syntax或&i/o-read。层级矩阵验证祖先及兄弟类型区分；端口读取时可同时附加&i/o-port等分量而不是改变lexical的父链。描述符使用标准记录机制，故用户派生lexical子类型仍通过祖先谓词，不依赖内部Reader错误字符串。

- `(make-lexical-violation) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7f706cdbf9289af45fbc`。

零参返回&lexical简单条件，不自动读取输入或产生源码位置字段；调用者可自行组合message与port条件。父链模型实际构造并检查lexical、violation、serious真及其他类型假，原arity枚举拒绝额外字段。Reader将错误转成该分量时采用单独包装，因此公开构造器不能误要求token或Source参数。

- `(lexical-violation? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-76410bef0410cf40a175`。

按条件描述符识别lexical分量，普通条件无此分量返回假，回调Reader的非法输入复合条件仍可同时被lexical和port谓词识别。独立层级矩阵及真实读取正例验证类型行为，descriptor测试核对非条件域和arity。不能通过匹配异常文字推断词法类别，源码编译阶段与端口运行时错误的捕获路径也分别保留。

- `&syntax condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-ff2726e668f2243afbdb`。

&syntax继承&violation并含form与subform两个不可变字段，字段顺序固定，不能与lexical类别合并。独立层级矩阵核对类型继承，descriptor测试分别把vector放入两个字段并检查原身份及首次匹配分量。标准描述符与用户条件共用记录字段偏移，语法对象或普通datum都作为Value保存，不在构造阶段擅自格式化。

- `(make-syntax-violation form subform) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-2124d7a49c438704d136`。

恰好两参构造语法条件，依次保存form和subform原对象，不将#f解释为缺参。descriptor模型分别测试两个槽的vector身份及复合首次选择，原构造器arity枚举拒绝一参和三参。该过程只构造值，syntax-violation抛异常接口的who/message域和输出来源属于其他包装，不在这里增添额外参数或复制输入datum。

- `(syntax-violation? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-0f4ee69e392a6c83eef5`。

单参总谓词按简单或复合条件分量的记录祖先链识别&syntax及其子类；原始语法对象、普通记录、非条件返回假。独立条件父链矩阵及真实syntax-case无匹配异常分别核对构造与运行路径，descriptor枚举检查非条件和错误arity。此谓词不尝试编译其参数，不因参数是无效Scheme文本就判真。

- `(syntax-violation-form condition) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-21f16c55c4848e515782`。

从第一个&syntax匹配分量取form字段，保留原datum或语法对象身份，不能返回打印文本或错误来源树副本。descriptor测试以vector载荷和第二匹配#f验证首个选择与eq?身份，同一测试拒绝非条件、无匹配、空复合及错误arity。字段偏移根据继承总数计算，用户派生syntax类型增加新字段不应改变form位置。

- `(syntax-violation-subform condition) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-df16dd8535d469952710`。

取第一个syntax分量的第二个自有字段subform，#f是合法字段值而不是访问失败标志。descriptor模型把原vector只放进subform并验证eq?，同时检查form槽不会被错取；零/双参、普通值、无匹配和空复合分别拒绝。实现返回原Value，不能在访问器调用时重新从form搜索相似子表达式而改变身份或来源。

- `&undefined condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9b0d98535f8c07ba6a07`。

&undefined为&violation的无字段子类型，用于规范要求的未初始化或未定义相关责任，不继承&syntax或&assertion。独立层级矩阵核对该标准父链以及所有兄弟类型负预期。编译期未绑定错误与运行时读取未初始化位置可以走不同路径，类型声明审查不把某个宿主unbound错误码一律等同于所有标准undefined场景。

- `(make-undefined-violation) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-274c69bdc634389bb2a2`。

零参创建无字段&undefined简单条件，构造动作不会读取变量、初始化位置或主动抛异常。父链模型实际执行构造并核对undefined及祖先真、无关类型假；原arity测试额外参数拒绝。错误文字、变量名字或源码位置不属于此类型字段，需要由其他条件分量或宿主诊断载体表达，不能把构造器参数隐式扩展。

- `(undefined-violation? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-599bfa9cd42455edd443`。

单参数识别&undefined及派生分量，其他violation兄弟类型不匹配。独立父链矩阵核对正反类型，descriptor枚举确认数值、容器、过程和端口等非条件对象只返回假，同时零/双参拒绝。判断来自记录类型的父链，不根据对象是否含未初始化Value标记，也不把任意执行失败都转换成undefined以便谓词返回真。


## r6rs-lib-Z-H-9.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-9.html)

- `&i/o condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-88b59d9f622d1d81c200`。

&i/o直接继承&error且无字段，是读、写、文件名、端口及位置错误的共同祖先。独立父链矩阵对所有标准I/O子类型要求i/o、error、serious真而violation假，避免按错误文本前缀判断类别。类型描述符与实际宿主错误转换分工，声明存在不表示所有OS错误均已覆盖或能在无文件系统的MCU上直接操作文件。

- `(make-i/o-error) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-4ccdd400cccc5eb024fe`。

零参仅创建&i/o简单条件，父链无字段，不要求提供文件名、端口或系统errno。独立层级模型实际构造并验证I/O及error祖先，原arity枚举拒绝一参。构造动作不执行I/O也不raise，额外宿主诊断通过message等复合分量提供；不能把它同打开文件失败处理器直接合并。

- `(i/o-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7d990d080fa45d7a5036`。

单参识别&i/o所有子树和复合分量，对普通端口对象本身仍返回假。父链矩阵覆盖read/write/filename/port及编码子类，descriptor域枚举明确把current-output-port放入非条件反例，并检查少参多参拒绝。类型判断不依赖当前端口是否已关闭，也不能把宿主Rust Result::Err自动等同于标准I/O条件。

- `&i/o-read condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d49c1af0f7f268b5e7f9`。

&i/o-read是&i/o的无字段子类，表达读取失败类别，与&i/o-write为兄弟。层级矩阵从独立父关系生成预期，读错误必须满足I/O和error祖先而不满足write或violation。端口字段不在本类型自有布局中，若需要关联具体端口应组合&i/o-port分量，不能把read与decoding的父链擅自合并。

- `(make-i/o-read-error) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-0e1a06ecee4e14c9c167`。

零参构造&i/o-read简单条件，不读取任何端口也不主动触发错误处理。独立模型检查返回值被read及I/O/error祖先识别、write假，原arity枚举拒绝一个额外字段。没有为OS errno或输入字节增加私有必需参数，调用者可以通过condition附加message、filename或port，保持标准构造器形状。

- `(i/o-read-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-64122137921be1456b5c`。

通过记录父链识别read条件或其派生分量，单独&i/o或write条件不能匹配。独立矩阵核对正负类型，descriptor测试保证普通输入端口、布尔、容器等只返回假，零参及双参拒绝。谓词不执行实际读取或检查EOF，EOF本身是普通哨兵对象，不应被误当作读取错误条件。

- `&i/o-write condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-971b399df478a980fde1`。

&i/o-write无字段并直接继承&i/o，是读错误的兄弟类别，不能仅按端口可输出标志识别。独立父链矩阵核对write、I/O、error、serious祖先真及read假。实际编码错误类型继承&i/o-port而非write，可能通过复合分量同时表达相关信息；本声明不把所有输出过程的assertion错误都归为write。

- `(make-i/o-write-error) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7a38f4e67b7d59971570`。

零参数创建&i/o-write简单条件，不发送数据、flush缓冲或raise。层级模型实际执行后核对write及祖先与read等非祖先，原构造器arity测试拒绝一参。端口和诊断文字不属于本无字段类型，按需要组合独立标准条件分量；不能因构造器名称含write就给它添加输出端口参数。

- `(i/o-write-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7bc003d2cf3e8b6faba7`。

一参按标准write条件父链与复合分量判断，普通输出端口或任意&i/o条件本身不是正例。独立层级矩阵给出类型正反预期，descriptor枚举验证非条件对象假以及参数数量错误拒绝。谓词不修改端口状态或尝试flush，不能在判断过程中引入新的I/O副作用，实际错误报告与类型识别职责分开。

- `&i/o-invalid-position condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d89c8520a96206ffd36f`。

位置错误类型直接继承&i/o，含一个不可变position字段；不把该字段当作record的内部下标。父链矩阵验证类型关系，descriptor模型用vector身份核对载荷原样保留。实际端口位置令牌可以不是整数，故标准条件存储不擅自转换为usize；具体set-port-position!输入域及宿主位置能力由端口实现另行裁定。

- `(make-i/o-invalid-position-error position) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f8838f0dcec91ab3371e`。

一参创建位置错误条件并保存原position对象，不调用端口seek或强制转为精确整数。descriptor测试传入vector并由访问器eq?核对原身份，原arity枚举拒绝零参和双参。构造器只表达条件载荷，不能把所有设备位置令牌限制为宿主文件字节偏移，也不会因position为#f就省略这个必需字段。

- `(i/o-invalid-position-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-5b125813f0a1e420757a`。

识别位置错误描述符及其子类型分量，而不是判断输入是否为非法整数位置。层级模型验证构造值与其他I/O类型的区分，descriptor域枚举对数值、端口及容器等非条件输入返回假并检查错误arity。字段值的合法性不会在谓词阶段重新验证，因此原样保存的任意position载荷仍然属于同一条件类型。

- `(i/o-error-position condition) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-42018b8bd93826f50185`。

从首个&i/o-invalid-position匹配分量返回原position，不能从port条件临时查询当前偏移替代载荷。descriptor测试以vector确认原身份和首个匹配规则，同一测试覆盖普通值、空复合、无匹配和少参多参拒绝。访问器不调用get-position回调，因而读取错误载荷不会再次触发I/O或改变发生错误时保存的位置令牌。

- `&i/o-filename condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-4fb91a72a6cc700f3972`。

文件名条件直接继承&i/o并新增一个不可变filename字段，是file-protection、already-exists和does-not-exist祖先。独立父链矩阵核对整个子树，字段模型确认派生条件也保存原filename对象而非复制文本。类型不等于实际文件句柄；无文件系统目标仍能构造标准条件，实际文件能力另由宿主注入。

- `(make-i/o-filename-error filename) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-02a974756a668feae70c`。

一参创建文件名错误简单条件并按原Value保存filename，不检查文件存在或把它转成主机绝对路径。descriptor字段模型以vector载荷检查身份与复合首次匹配，原arity枚举拒绝少参多参。文件操作接口对路径字符串的约束在其自身检查，不应由通用条件构造器擅自增加OS访问或路径正规化副作用。

- `(i/o-filename-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-feaf2014c439897ba4ce`。

谓词匹配filename类型及file-protection、read-only、already-exists和does-not-exist派生分量。独立父链矩阵核对继承及I/O其他兄弟负例；descriptor反例对字符串本身和文件端口返回假，并验证零/双参拒绝。不能因对象能当文件名就判真，也不通过OS查询决定条件类型，返回结果只由描述符父链与复合分量决定。

- `(i/o-error-filename condition) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-9c903ac13f717fabb383`。

按&i/o-filename祖先匹配首个分量，返回继承filename原字段，对四类派生构造器也使用同一字段偏移。descriptor模型逐一覆盖filename、protection、read-only、exists及not-exist，要求原vector eq?；少参多参、非条件和缺匹配分别拒绝。不会为派生类型返回其类型名，也不把保存文件名改写成当前工作目录下的新路径。

- `&i/o-file-protection condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-7713372376fa17f04d78`。

保护错误直接继承&i/o-filename，无自有字段但继承filename，是read-only条件的直接祖先。独立父链矩阵验证其与exists/not-exist兄弟区别，字段模型检查protection构造值可由通用filename访问器取原载荷。不能因没有自有字段就把累计字段数算零，构造器仍必须接收一个继承文件名参数。

- `(make-i/o-file-protection-error filename) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-110b96598b0693e31c72`。

一参数保存继承filename字段并创建file-protection条件，field_count沿父链累计得到1。descriptor模型用vector检查通用i/o-error-filename访问保留原身份，arity反例拒绝零及双参数。构造动作不检测真实权限或执行chmod，实际OS错误映射另行验证；不能因为当前类型没有自有字段而错误接受零参数。

- `(i/o-file-protection-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-edb0b78947c2e26ed46d`。

单参识别protection及read-only子类型分量，普通filename、already-exists和does-not-exist不能匹配。独立矩阵覆盖每个祖先和兄弟真值，descriptor枚举对普通对象返回假、错误arity拒绝。谓词不检查当前磁盘权限，已保存条件的类别不会随文件后来权限改变；记录父链与当下环境状态保持分离。

- `&i/o-file-is-read-only condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9d7827fa27a279ab52a8`。

read-only条件直接父类型是file-protection，继续继承filename与I/O/error祖先，无额外字段。独立层级矩阵验证完整祖先链而不仅是filename判断，descriptor字段模型确认继承filename载荷可被通用访问器取出。此类型不是只读端口状态，也不将字面量容器的不可变错误错误映射成文件只读条件。

- `(make-i/o-file-is-read-only-error filename) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-9caa8dea1864bb26f57d`。

一参构造read-only简单条件，保存两级祖先继承的filename字段，并不新增permission字段。descriptor模型核对原vector经i/o-error-filename返回时身份不变，原arity枚举拒绝零/双参。构造不实际打开文件或探测文件系统只读挂载，端侧无文件能力也可表达这一标准条件值，OS转换责任在宿主文件接口。

- `(i/o-file-is-read-only-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3be718537925aa7edee6`。

一参只匹配read-only条件及其派生分量，普通file-protection父类型不反向匹配。独立祖先模型给出这种单向继承正反例，descriptor测试保证字符串、端口、记录描述符等非条件对象返回假，并检查错误arity。不能通过端口可写标志或文件权限查询推断该条件值类型，谓词本身没有I/O副作用。

- `&i/o-file-already-exists condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-c99399f7faa6709d9af3`。

already-exists直接继承&i/o-filename，继承一个filename字段，无自有字段，不是protection子类。独立层级矩阵核对祖先和not-exist等兄弟负例，descriptor模型确认继承载荷原身份。实际创建文件的no-fail等选项是否触发此条件由文件操作决定，不能把类型本身实现成每次构造都查询文件存在状态。

- `(make-i/o-file-already-exists-error filename) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-4b0a5c6ea22326ee972b`。

一参数构造already-exists并保留继承filename，不创建或打开真实文件。descriptor测试经通用filename访问器要求返回eq?原vector，arity反例拒绝零和双参数。构造器不要求文件此时仍存在，错误载荷应能在原文件被删除后继续保留；不能把宿主Path对象替换到语言字段而破坏原Value身份。

- `(i/o-file-already-exists-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-774a3b35961899c44e22`。

依据already-exists记录类型识别条件分量，不根据filename字段当前是否对应磁盘文件。独立父链矩阵验证与does-not-exist、protection区分，descriptor域枚举保证非条件输入假和错误arity拒绝。已发生错误的条件类型在环境变化后保持稳定，谓词不会访问文件系统，也不把普通&i/o-filename父类型视为already-exists。

- `&i/o-file-does-not-exist condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-296e5a44cd8834a81424`。

does-not-exist直接继承&i/o-filename，只有继承filename字段，与already-exists相互独立。层级模型核对两兄弟不能互判真，同时都满足filename/I/O/error祖先；descriptor模型验证载荷原身份。类型不是文件存在性布尔结果，实际缺文件与非法文件名的错误分类由宿主接口另行验证，不能在本声明里混同。

- `(make-i/o-file-does-not-exist-error filename) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-73a6add4d1101f33fb0d`。

一参构造缺文件简单条件，按原Value保留filename，累计字段数来自父类型而不是空的自有字段列表。descriptor测试经filename访问器核对原vector身份，原arity枚举拒绝少参和多参。构造过程不执行stat或禁止后来创建同名文件，错误对象保存的是发生时的载荷与类型，不依赖当前文件系统状态。

- `(i/o-file-does-not-exist-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-31e9b8cf5826d38c12d4`。

单参搜索does-not-exist类型分量，普通文件名字符串或filename父条件并非匹配。独立层级矩阵核对精确子类型与所有兄弟负例，descriptor测试对非条件返回假并检查少参多参拒绝。谓词不重新查询文件存在性，因此后来创建文件不改变已经捕获条件的判断；这与file-exists?普通文件系统查询有不同责任。

- `&i/o-port condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d0608d7e63f0c181362a`。

&i/o-port直接继承&i/o并新增port字段，decoding和encoding均继承此类型。父链模型核对二者对port/I/O/error真，字段模型以任意原对象验证port字段及派生类型继承偏移。标准条件存储不负责关闭端口或取得所有权，携带实际端口值仅由具体出错路径决定，不能让GC错误快照暗中拥有宿主流生命周期。

- `(make-i/o-port-error port) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-999c502923ab8f85d22b`。

一参按原Value保存port字段并创建端口条件，不调用close或检查I/O方向。descriptor测试传入vector检查身份，原arity枚举拒绝零/双参，防止构造器因为字段命名就擅自引入额外宿主域限制。实际端口异常需保留发生错误的原端口对象由其他回归核对；本构造器不把它复制成当前标准端口或文本摘要。

- `(i/o-port-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-65737405385338990432`。

一参识别port、decoding、encoding类型分量；端口对象本身不是条件因而返回假。独立父链矩阵核对祖先和I/O其他兄弟，descriptor域枚举含current-output-port等对象，并检查错误arity拒绝。谓词只读条件类型，不查看port字段是否关闭或可用，也不触发实际I/O，携带任意载荷的合法条件仍按记录类型识别。

- `(i/o-error-port condition) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-08cae9aac665e08c28dc`。

选首个&i/o-port匹配分量并返回继承port字段，decoding与encoding条件都应支持通用访问器。descriptor模型分别覆盖三类构造器，以vector确认原身份和首次选择；非条件、空复合、无匹配及错误arity均拒绝。访问器不返回当前端口或新包装句柄，不重新打开已关闭的流，因此错误载荷可在后续清理后保持可追溯。

- `(file-options <file-options symbol> ...) syntax`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-038e7d7c28853e3d7dae`。

编译器将字面no-create/no-fail/no-truncate列表交给私有共享enumeration构造器；空项为空集，重复项幂等，全集有固定三成员。union及universe正例证明每次使用同一枚举类型而非新建互不兼容集合，create未知选项静态拒绝。语法不求值选项标识符，实际文件覆盖政策另由FileOptions执行。

- `(buffer-mode <buffer-mode symbol>) syntax`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f6a5dc6ea506f9603dfd`。

单字面选项none/line/block展开为对应符号对象，入口按语法绑定允许rename而非固定源拼写。编译器明确校验单参数和允许集合；正例rename为mode后得到block并被谓词接受，非模式符号与字符串反例不会混作mode对象。该语法指定策略，不承诺所有宿主实际采用相同缓冲块大小。

- `(buffer-mode? obj) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-25cc65396926c1975638`。

恰一参数总谓词，当前表示为三个特定Symbol；none/line/block真，其余符号与同文字符串假。标准输出和当前错误端口的buffer-mode结果均经谓词确认，invalid和字符串none反例验证类型区分。不能通过任意字符串转符号自动扩大允许集合，错误arity在入口检查。

- `(latin-1-codec) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8e86789792638c513cb8`。

零实参返回VM根集合中的Latin1 codec原对象，同一VM重复调用eqv?为真。所有0到255输入字节直接成为对应标量，不识别UTF8或UTF16字节头；正例明确把239/187/191保留为三个字符，防止公共BOM剥离误用于Latin1。多余实参由统一arity检查拒绝并呈现assertion条件，不接受以名字相同符号代替真实codec对象。

- `(utf-8-codec) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-923be25f7a35b057e3e1`。

零参返回固定Utf8对象并保持eqv?身份。输入首标量BOM按冻结政策消耗一次，后续FEFF是正文；编码按Unicode标量产生一到四字节。独立编码oracle核对2048采样及边界，非法前缀测试核对三个错误模式与有效后缀。统一arity拒绝额外参数；具体BOM策略与UTF8编码合法性分别记录，不能由往返成功推定所有文本无损。

- `(utf-16-codec) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-18bed9503869e2b6e689`。

零参返回固定Utf16对象，同一VM重复调用身份稳定。解码根据首BOM选择大小端，无头按大端，只消费编码头而保留正文FEFF；输出使用大端编码头及正常代理对。正例核对双字节序与补充平面，负例核对孤立代理及截断尾恢复，并拒绝多余实参。codec不可变且不把每个端口的decoder状态存于共享codec，避免端口之间串扰。

- `(eol-style <eol-style symbol>) syntax`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8d74fe8696bfc49f7e11`。

语法需要一个符号名字，只识别lf/cr/crlf/nel/crnel/ls/none并产生该符号值，不求值局部同名变量。已核对编译器关键词分派及参数形状，正例用绑定为假的lf和crlf证明按名字解释，未知windows反例在编译期失败。未知名字标准允许实现相关行为，本实现公开拒绝；不能把运行时make-transcoder的符号域错误与语法阶段错误混为一谈。

- `(native-eol-style) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e4e5aec86a6dd99c1f1b`。

零参返回当前实现固定的lf符号，与make-transcoder缺省EOL和native-transcoder的EOL一致。正例比较缺省构造器accessor与此过程结果，负矩阵确认额外参数为assertion。Rust嵌入与no_std没有统一OS地区设置，本版本明确以LF作为原生文本约定；该选择属于实现策略，若未来增加平台配置须同步缺省构造器及端口初始化并重新验收。

- `&i/o-decoding condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-37c9a589633465a227cc`。

&i/o-decoding继承&i/o-port，自有字段为零但继承port。层级矩阵核对它不是&i/o-read的子类，字段模型确认通用i/o-error-port能取原载荷。端口codec的raise模式实际构造此条件，replace/ignore不一定抛异常；不能因为字节向量utf8->string采用替换就移除标准端口解码错误类型或改变继承关系。

- `(make-i/o-decoding-error port) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-a77f2470b9bfb7a42f65`。

一参创建decoding简单条件，保存继承port字段，虽没有自有字段仍不能零参调用。descriptor模型经i/o-error-port验证原vector身份，原arity反例拒绝零和双参。构造不尝试解码输入或消耗字节，实际出错位置及malformed前缀消费属于codec回归责任，不能在条件构造时重复读取原流。

- `(i/o-decoding-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-19eec03804577667b314`。

按decoding描述符识别条件分量，encoding或普通port父条件不能反向匹配。独立层级矩阵核对祖先与兄弟，descriptor枚举对原字节、文本、端口等非条件对象返回假并验证错误arity。此谓词不是UTF字节合法性校验器，不会扫描输入或消耗流，是否产生decoding条件由具体codec的错误处理模式决定。

- `&i/o-encoding condition type`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-90eacb9a021cc068129b`。

&i/o-encoding继承&i/o-port并新增char字段，因此累计字段顺序是port在前、char在后。独立父链矩阵验证encoding不是write或decoding子类；descriptor字段模型分别在port和char槽放vector，核对继承和自有字段不会错位。实际不能编码字符时的宿主转换另验，标准类型布局不因不同codec而改变。

- `(make-i/o-encoding-error port char) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-107fb29564c439308a41`。

两参构造encoding条件，按继承字段port和自有字段char顺序保存原Value。descriptor模型分别替换两个槽为vector并用两个访问器核对身份，原arity反例拒绝一参和三参。构造器不执行实际编码或写入流，不能只保存char而丢失port，也不将char提前格式化为打印字符串来替代原载荷。

- `(i/o-encoding-error? obj) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-2a87552f4db428c79769`。

单参识别encoding类型及其派生分量，decoding和一般port条件均不匹配。独立父链模型检查精确类型与祖先矩阵，descriptor枚举确认普通字符、端口或容器等对象只返回假且错误arity拒绝。判断不重新验证字段是否能被某codec编码，因此条件保存后宿主输出配置变化也不影响其标准类型身份。

- `(i/o-encoding-error-char condition) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-faafc398bf6b431e4873`。

从首个encoding匹配分量取自有char字段，位置在继承port之后，不能误返回端口或后面的第二匹配字段。descriptor模型把vector放入char槽并要求eq?原载荷，另在port槽测试通用访问器，从两侧验证字段偏移；错误arity、缺匹配和非条件均拒绝。访问器不重复编码字符，不对保存值做额外强制转换。

- `(error-handling-mode <error-handling-mode symbol>) syntax`：正例方法关联4，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-50135b5af63ff1568763`。

编译器要求单一符号参数，从ignore/raise/replace名字表选择常量，不执行参数表达式。正例让raise局部绑定为假仍得到符号raise；未知other在编译时拒绝。该关键词走导入绑定解析，参数本身只按名字，两个层面不可混淆。未知值按实现相关的明确拒绝政策，运行时构造器仍单独检查符号域以覆盖经quote直接传入的参数。

- `(make-transcoder codec) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-75fef0699bb78aad88fd`。

一参形式先验证为真实Codec对象，建立独立不可变Transcoder，保留原codec Value并缺省native EOL及replace模式。正例验证缺省EOL与native-eol-style相等、mode为replace；负矩阵包含无参、四参和#f codec。构造过程不读取或写入数据流，不把编码状态保存在transcoder中，所以同一对象可被多个端口安全复用各自decoder状态。

- `(make-transcoder codec eol-style) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f1166af420cd43392920`。

两参形式保留合法codec和指定七种EOL之一，错误模式缺省replace，先验证codec再验证EOL。迁移正例经两个参数构造器分别执行六种输入归一化及none原样保留，负矩阵包含#f EOL、未知符号及非codec。构造器接收合法符号值，不要求调用方必须使用eol-style语法；对象保存配置而不携带端口游标，多个端口使用时状态各自独立。

- `(make-transcoder codec eol-style handling-mode) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-9c0d953db5ccfa28bcfa`。

三参形式按codec/EOL/mode顺序验证域，建立保存原codec及两枚举配置的不可变对象。三codec乘七EOL乘三mode的63组合逐项运行，accessor返回原codec身份和准确符号。负例包括模式非符号、未知符号、错误codec和EOL及实参数量越界，全部捕获assertion。合法组合允许后续出现编码错误，例如Latin1输出LS；构造成功并不承诺所有字符都可编码。

- `(native-transcoder) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-904d222668d5fa274e5d`。

VM初始化保存UTF8/lf/replace的原生transcoder，零参过程返回该对象，标准宿主文本端口使用同一默认配置但各自持有流状态。正例分别核对全部输入换行归一化、非法UTF8和截断前缀的替换字符，以及当前输出端口transcoder的eq?身份，额外实参拒绝。原生编码为实现相关选择，当前未独立比较其三个accessor完整组合；该覆盖限制明确保留，不据此宣称平台地区行为已验。

- `(transcoder-codec transcoder) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-01cb3846af5451e434ee`。

恰一参并验证真实Transcoder后返回其中保存的原codec Value，不重新构造codec。63配置组合逐一用eqv?检查该accessor与构造参数身份相等；负矩阵包括无参、#f对象和多参。该过程不会改变端口或transcoder状态，codec域与普通符号分离；读取配置不暴露或共享decoder的BOM、字节序及pending状态，状态始终归具体端口所有。

- `(transcoder-eol-style transcoder) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e93f3a659ad997965a88`。

恰一参，验证对象后由Eol枚举一对一返回none/lf/cr/crlf/nel/crnel/ls符号。63组合正例逐一检查与构造参数一致，一参缺省构造另检查与native相同；负矩阵覆盖错误对象和arity。accessor表示配置，输入端所有非none模式都统一识别换行，不能把返回crlf误理解为该端口只识别CRLF序列，也不能以转换结果反推原配置已改变。

- `(transcoder-error-handling-mode transcoder) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-47cfd58fb14c42d1ceee`。

恰一参，从合法Transcoder的Mode枚举返回ignore/raise/replace符号。63配置组合验证指定模式原样保留，一参形式验证缺省replace；错误对象和少参、多参均拒绝。模式适用于输入解码及输出编码两个方向，但Latin1替换字节问号与Unicode替换标量FFFD各有独立规则；本accessor只返回策略不触发实际I/O，也不消费错误或重置端口状态。

- `(bytevector->string bytevector transcoder) procedure`：正例方法关联5，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-b958cf0e0951dd33a3f9`。

两参先验证bytevector再验证transcoder，创建本次转换的独立Decoder，以eof=true完整解码并应用换行与错误模式，返回新可变字符串。独立UTF8/双序UTF16编码oracle及BOM正例验证标量，不借助本实现encode生成全部期望。错误域/arity反例直接调用本过程，非法序列模式另由共享decoder的端口路径验收；无端口转换raise时条件端口为#f，实际端口错误身份由端口专项覆盖。

- `(string->bytevector string transcoder) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6e3c8e70c460fab15685`。

两参验证字符串和transcoder，逐标量计费并调用共享encode，按EOL只改写LF后产生新可变bytevector。正例对七种EOL比较实际UTF8字节，并核对UTF16编码头与正文FEFF分别存在及补充平面代理对；负例覆盖非字符串、非transcoder与arity。输出长度和累计资源均受预算限制，无端口转换的编码失败以#f端口条件表示，不能把资源超限归成普通字符域错误。

- `(eof-object) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-95c7528fafbeb8b9c42e`。

零参返回当前VM唯一EOF对象，读取结束与显式构造使用同一值；EOF不是普通符号eof也不是空表。正例核对多种二进制读取和lookahead结束，反例排除两个普通datum混淆。EOF不具可写外部表示且不是I/O异常，零长读取返回空容器的规则另由对应过程判断。

- `(eof-object? obj) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-7077e80a5b632356110e`。

单参比较专用EOF值，字符和二进制读取结束都真，不通过显示字符串或符号判等。读取当前空输入及显式eof-object共享表示，eof符号和空表不能冒充；实现不要求参数本身是端口。不得把空字符串或空字节向量当EOF，否则count=0的合法读取会被误分类。

- `(port? obj) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-77b2f7ae18603c8a2e78`。

对任意单对象检查Object::Port，关闭不改变端口身份，文本/二进制及输入/输出均属port。正例显式关闭三个方向和种类后仍真，布尔、整数、空表、字符串和EOF均假。打开状态只限制后续I/O动作，不用于port?判别，非端口不会抛域异常。

- `(port-transcoder port) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-0e7437acb9e05b4a764c`。

恰一端口返回保存的transcoder对象，无转码器返回#f；原生字符串端口为文本但没有transcoder，不能从textual标志捏造一个。transcoded-port将同一tx值存入端口而非复制配置；关闭不抹除该元数据。正例分别覆盖无转码文本与真实UTF转码，非端口由共同port域检查拒绝。

- `(textual-port? port) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-9647d85548cf8b8206ce`。

此接口参数域是port，不同于port?的任意对象总谓词；先验证端口再返回textual位。关闭文本端口仍真，标准二进制端口假、当前转码文本端口真；#f非端口反例必须assertion。实现不会因任意对象不是文本端口便简单返回假，保留标准签名中的域差别。

- `(binary-port? port) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-f4e99cbf973a561bc2fe`。

单端口域检查后返回textual的反值，端口恰属binary或textual一种，方向和关闭状态独立。已关闭字节输出仍binary，standard三个端口为binary，current三端口为textual；非端口反例拒绝。不能通过是否具有transcoder判断binary，因为字符串端口也是无transcoder的textual。

- `(transcoded-port binary-port transcoder) procedure`：正例方法关联1，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-bf8f5cab5b06bbe646d4`。

验证tx及开放binary后新建相同方向的textual端口，保存tx/backing与buffer mode，并关闭原binary公共入口以转移所有权。输入从原当前位置继续，输出extract仍可从原缓冲取得字节；回调/host backing保存可用内部owner，文本关闭和flush继续转发。两类正例检查位置与所有权，原raw再读写以及非法端口拒绝，不能简单共用开放raw导致重复读取。

- `(port-has-port-position? port) procedure`：正例方法关联4，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-2b1578d57f17291d1458`。

查询位置能力不实际调用get-position；custom检查get handler是否#f，与set能力独立。内存端口可定位，standard及没有位置合同的转码backing不声称可定位，文件走适配层。独立能力正例包含只有get或只有set的两个端口，负向能力返回#f；非端口仍域错误，不通过调用回调成功与否临时探测能力。

- `(port-position port) procedure`：正例方法关联4，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-b0a4910594c49e40ff3f`。

返回可用于恢复的位置对象，内存文本按Unicode标量、二进制按字节；custom textual用不透明cookie包含lookahead状态，不将其强制为数。补充平面正例从0到1，binary预读仍位置0、读取后1，textual cookie恢复后重读相同字符。closed或无能力入口拒绝，不能把底层回调已预取位置直接当用户逻辑位置。

- `(port-has-set-port-position!? port) procedure`：正例方法关联4，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-612103909179e56301e9`。

单端口只查询set handler或内存/文件定位能力，不要求get同时存在。正例只有set的输出端口返回真而get假，只有get的输入端口反向为真/假；查询不触发set副作用。非端口拒绝，standard和普通转码端口的无能力保持假，实际位置值有效性由set动作验证。

- `(set-port-position! port pos) procedure`：正例方法关联4，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-b166baa2c4a61d4ddbae`。

二参按端口位置合同恢复，内存位置先要求非负精确整数，负数Assertion且位置不变；非负但超当前范围建立&i/o-invalid-position并保留原port和巨大pos对象。custom textual接受自己产生的cookie恢复预读，custom set可接受其约定的任意对象；不将全端口pos统一裁成usize。正例核对补充字符、预读恢复与超大回调位置，反例核对普通超界及超机器整数载荷不截断；直接回归另核对负位置及同VM恢复。

- `(close-port port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-5beb85f250b9101bedc2`。

单端口同时关闭其方向，重复close幂等；先提交closed再调用custom close，回调抛错也不能二次运行。关闭输出执行适当flush并传播真实端口条件，transcoded转发内部owner、文件释放handle。关闭后类型谓词仍真而I/O拒绝，extract可单独取得已写内容；回调返回多值不会冒充close的语言结果。

- `(call-with-port port proc) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-d520e0c17eba7f26169f`。

通过call-with-values执行(proc port)，正常返回后close并原样返回零/一/多值。call/cc逃逸不经过close，不能以dynamic-wind强行关闭；异常路径同样不保证关闭。正例核对两个结果及正常后读拒绝、零值和三值，逃逸反例保留可读端口，用于排除错误的无条件finally语义。

- `(input-port? obj) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-860797ecec0c984cdf61`。

单参总谓词检查端口input位，duplex可同时input/output真，关闭不丢方向。文本输入关闭后仍真，输出和任意非端口为假；与textual/binary种类互相独立。实现不尝试读数据或以剩余长度推断方向，EOF端口仍是input-port。

- `(port-eof? input-port) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-8e4a72a02fa4a523a7e4`。

要求开放输入端口，可为binary或textual，尝试预取一个单位后判断是否结束而不消耗正常单位。内存、custom和流分别共享buffer；编码错误作为解码条件传播，不能被当EOF。正例核对读完及peek后的逻辑位置，wrong方向和非端口拒绝，查询可能为确定EOF而进行底层I/O，并非纯元数据谓词。

- `(open-file-input-port filename) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-6424398e6e1a3f9f5e3f`。

filename字符串以input方向打开，缺省空file-options、block缓冲、#f转码器，因此返回binary。输入选项不创建或截断文件，原字节保持；缺文件转成&i/o-file-does-not-exist并带原filename。FileSystem可注入内存或OS适配，测试两者核对实际文件变化，宿主无能力按公开Unsupported政策拒绝而不隐式换后端。

- `(open-file-input-port filename file-options) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-0df7f81b1254758f6f9b`。

显式file-options必须是标准全集的枚举集，输入场景忽略创建/覆盖效果，不因no-fail创建不存在文件。缺省mode仍block且为binary；共享底层先校验options universe再open，非法同名自建枚举不满足合同。正例读完整两字节且文件不变，缺文件即便no-fail仍报告带filename的不存在条件。

- `(open-file-input-port filename file-options buffer-mode) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-f2821a084007df517861`。

第三参数取none/line/block之一，仍缺省#f转码器；mode由共同file-open验证后存到raw，不能把mode误作transcoder。显式none文件读取路径和完整选项模型复审共同核对默认参数展开，非法mode在open前拒绝。输入不执行输出截断语义，实际缓冲实现可随宿主而异，不以该声明承诺固定块尺寸。

- `(open-file-input-port filename file-options buffer-mode maybe-transcoder) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-d67fc6c4de921ce43ba3`。

第四参数#f为binary，有效tx为textual并接管raw所有权；在文件open前检查tx、mode及options。UTF16 BOM/补充字符/EOL正例按预期读取，UTF8坏字节懒解码正例先A、条件、再B，异常绑定真实text port。最多三个可选参数，额外参数拒绝；不把整个文件预先解码造成前缀不可用。

- `(open-bytevector-input-port bytevector) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-cd30bd4429675c8ff4f2`。

单bytevector复制其字节为新binary input，初始位置0，可定位，无转码器；不因源是字面量就拒绝读取。正例覆盖逐字节、部分缓冲及EOF，错误方向与对象域沿ports共同检查。内部复制保持源对象后续修改不会破坏读取存储；该复制策略属于允许实现选择，不作标准强制共享承诺。

- `(open-bytevector-input-port bytevector maybe-transcoder) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-25b8912035d139a5fdd6`。

第二参数#f返回binary，有效transcoder返回textual并保存配置及原字节backing；非法tx由统一transcoder域拒绝。UTF8/UTF16及BOM正例从同一公开入口解码，错误编码懒至实际读取位置报告&i/o-decoding并保留text port。构造不会急切解完整数据，因此合法前缀可在后续坏字节前正常读出。

- `(open-string-input-port string) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-255765e5ec9d38ca6b49`。

恰一string建立textual input，复制Unicode标量，初始位置0且支持恢复，无transcoder。补充平面字符读一次位置加1而非UTF16两个码元，lookahead不移位，seek到1返回第二标量。文本输入不允许binary读取或输出，类型和方向错误由共享check拒绝；底层数据不会作为UTF8字节重新解释。

- `(standard-input-port) procedure`：正例方法关联1，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-8350965fa2248e3dc40b`。

零参取得宿主标准输入的binary端口，与current-input的textual包装区分。标准流标记无位置能力，多个入口共享底层流但预读有明确buffer归属；宿主模型核对独立lookahead及所有权转移。读取失败传播带实际请求端口和cause的I/O条件，不把宿主错误变成EOF；跨求值生命周期按宿主会话合同管理。

- `(current-input-port) procedure`：正例方法关联1，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-3a52087e816f27172341`。

零参返回当前动态输入端口，初始为native-transcoder文本包装；不是每次调用新建空输入。文件重定向保存旧端口并按动态范围恢复，正常/逃逸与重入正反场景检查恢复规则。返回对象仍受关闭及方向合同，current函数不读取或消费任何数据。

- `(make-custom-binary-input-port id read! get-position set-position! close) procedure`：正例方法关联5，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-edd740908e02a5937928`。

五参id必须string、read!必须procedure，另外三个可为procedure或#f；构造只检查域不调用回调。read!(bytevector,start,count)返回单一精确0..count，0表示结束；get/set能力独立且预读位置扣除未消费字节。正例比较所有构造器方向及4/5/255流，非法id、缺read及错误回调结果反例拒绝，buffer及procedure保持GC根。

- `(make-custom-textual-input-port id read! get-position set-position! close) procedure`：正例方法关联5，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-c77ae14965ad684d8e65`。

五参规则与binary输入共享，但read!收到可变string且单位为Unicode标量；get-position可返回不透明cookie，VM包装保存预读及owner身份。补充字符切片和cookie重读正例验证，不将任意cookie强制转换整数。read!的错误计数/多值和回调内关闭后返回均拒绝，revision令牌防止旧续延重复提交；构造不执行read或close。

- `(get-u8 binary-input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-47d9a78b1afa29e1b573`。

单开放binary input读取并消费一个octet，返回精确整数0..255，无数据返回EOF。custom与内存共用逻辑单位读取，预读字节由相同buffer消费而非再调用底层。正例含255及结束，textual输入和非端口反例拒绝，读取不能接受输出端口或用非精确浮点表示字节。

- `(lookahead-u8 binary-input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-c4cdb3ff61d3c85d49fe`。

与get-u8相同域和结果，但consume=false保留逻辑位置，后续get-u8得到相同字节；为探测可能调用底层读并缓存。custom正例预读4时位置仍0、消费后1，EOF预读仍EOF。非binary输入拒绝，不能只避免内存position增加却丢掉底层已读字节。

- `(get-bytevector-n binary-input-port count) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-c46b440c07a6db51d71c`。

count 为非负精确整数。零请求返回空字节向量。正数请求在首次 EOF 返回已读字节，没有数据时返回 EOF。恰好请求 1048576 字节并读满时立即返回。更大的请求按实际结果长度检查，超限报告 restriction，下一字节保留在输入端口。

- `(get-bytevector-n! binary-input-port bytevector start count) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-aa68058c366b40b9845f`。

要求可变目标及合法精确start/count且区间不越界，在原bytevector中按序写入并返回实际数；不改区间外内容。正例写两字节至offset1并保留两端0，结束返回EOF、零长返回0。常量目标即使count0也拒绝，越界检查在消费前；不能先读完再报目标非法导致丢输入。

- `(get-bytevector-some binary-input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-ff317ec0a3a44aa46d60`。

返回至少一个可用字节的bytevector或EOF，允许选择一个字节，不为了读满额外阻塞。实现count1和custom收集路径保留这个选择，宿主模型在还未EOF的流上检查立即返回。不能用空bytevector报告无进展或EOF，非binary-input拒绝，读取次数和块大小不作为固定标准承诺。

- `(get-bytevector-all binary-input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-4ffacc651d4df207efe5`。

消费剩余字节，非空返回新可变bytevector，立即EOF返回EOF；既有lookahead仍属于剩余输入。custom按1024块收集，冻结兼容容量为1048576单元，达到容量后额外非消费前瞻；有更多数据抛可捕获restriction且保留下一字节，不把截断结果当全部成功。原生和回调路径都执行该规则；正例核对some/all拼接及lookahead，反例核对方向/类型，新增容量失败及恢复由独立专项保留。容量是实现政策，分配和工作预算仍独立生效。

- `(get-char textual-input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-c3eddeb1c2de8a612a14`。

从开放textual input消费一个Unicode标量，结束返回EOF；decoder在字符交付前处理BOM、EOL及错误策略。补充字符和custom预读正例均一次一个char，binary/wrong方向拒绝。BAD内部事件消费后抛实际端口解码条件，不能转为char U+FFFF或EOF，随后可按错误策略恢复后续输入。

- `(lookahead-char textual-input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-123cb4d684d57d0443e5`。

与get-char相同字符/EOF域但不消费正常字符，重复预读和后续读取共享同一逻辑标量，包括四字节UTF8对应的补充字符。position正例证明预读不前移，custom路径通过consume=false缓存值；真实底层I/O和解码仍可能发生。非textual或非输入拒绝，不通过按字节seek倒退模拟字符预读。

- `(get-string-n textual-input-port count) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-618c1588065df1857a58`。

count 为非负精确整数，长度按 Unicode 标量计算。零请求返回空字符串。正数请求在首次 EOF 返回已读文本，没有数据时返回 EOF。请求超过 1048576 时允许读取较短输入；实际结果超过上限时报告 restriction，保留下一字符。恰好请求上限时不前瞻。

- `(get-string-n! textual-input-port string start count) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-c963192a11dab6264e7a`。

目标必须可变string，start/count精确非负且不越标量长度；原对象区间替换，返回实际字符数，零长0、立即EOF为EOF。正例目标.AB.保留区间外字符，custom补充字符读取不拆代理对。不可变字面量在count0也拒绝，输入/范围/目标检查先于消费；字符数不按UTF16码元数返回。

- `(get-string-all textual-input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-34de322366250c2762a2`。

读取至结束返回新可变字符串，立即EOF返回EOF，文本以Unicode标量计数；与get-string-n共享结果构造及custom块拼接。冻结兼容上限1048576，达到后额外前瞻，更多字符报告restriction并保留下一字符；前瞻遇到非法编码则保留解码错误类别及消费规则。文件和回调转码正例核对字符流，反例核对方向和类型；独立生成式容量专项补充超限、精确边界及同VM恢复。真实工作、累计分配和宿主堆预算仍独立限制，不承诺无限字符串。

- `(get-line textual-input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-51997a5e7ca64163e143`。

消费到换行或EOF并返回不含LF的可变文本；首LF为空串，部分EOF为末行，立即EOF才返回EOF对象。转码先作EOL规范化，原生文本按实际标量读取，不无条件删除CR。冻结容量1048576，取字符后先判断EOF/换行/解码，普通超限字符已消费再restriction；原生流逐步消费便于压缩，自定义回调保持逐字符请求但结果按1024字符块保存。原四段独立预期及UTF16文件正反例继续保留，高预算容量专项单独验收，不用默认预算先耗尽的结果证明容量正确。

- `(get-datum textual-input-port) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-6564be5ad253cbd03d5c`。

使用完整R6RS datum reader读取恰一个对象，前置空白/注释消费，末尾下个datum及后续字符保留；读取的pair/vector/string/bytevector可变。流和custom增量状态机不能等整个流EOF才交付完整datum，独立宿主探针验证。非法datum产生复合lexical与i/o-read并保留实际port，解码错误分类独立，不能把源程序quote的不可变导入政策用于read结果。

- `(output-port? obj) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-c9beadbe7e2bf3e461c8`。

单参总谓词检查Object::Port的output位，关闭不改变类别，二进制/文本输出均真。已关闭输出与非输出输入及普通对象同组正反例验证；duplex两个方向均真。可写能力的类别与当前是否open分开，不能用写一次是否成功来判别输出端口。

- `(flush-output-port output-port) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-cf0382255bb99c9056bb`。

单开放output端口将缓冲写入宿主目标，内存端口无需I/O仍正常返回未指定；transcoded custom向内部owner转发。借用宿主输出的顺序模型核对写/flush顺序和真实错误端口，两流失败均保留。非输出和closed拒绝，flush不关闭端口，不把失败自动改为成功。

- `(output-port-buffer-mode output-port) procedure`：正例方法关联1，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-720e7cc1bcdf08e330b8`。

要求开放output，返回保存的none/line/block模式符号；内存及无指定宿主策略默认none，文件打开参数记录实际选定模式，转码保留该元数据。标准/当前输出返回值均经buffer-mode?验证，文件组合模型另核对模式。输入及非端口拒绝，不通过是否textual猜测mode。

- `(open-file-output-port filename) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-2f3630d26d4028523d63`。

缺省空options、block、无tx建立binary output，新文件从零写入；已存在则报告&i/o-file-already-exists，不能默认覆盖。独立内存/OS适配模型检查创建后字节65及再次打开时原字节保留。文件名域和NUL在共享入口验证，256句柄上限另为可捕获implementation-restriction，不声称无限描述符。

- `(open-file-output-port filename file-options) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-f6ad43f6ada6c22c89e9`。

三选项共八组合分别作用于是否存在的文件：no-create要求存在，no-fail允许已有，no-truncate保留未覆盖尾部，位置仍从0开始。模型逐16种状态比较内容和对应不存在/已存在条件，非法枚举集在副作用前拒绝。不能把no-truncate理解成append，也不因no-fail自动忽略真正的权限或写错误。

- `(open-file-output-port filename file-options buffer-mode) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-75cafe7788a218004567`。

显式mode由%open-file第三可选位读取，无tx保持binary；保存mode并在查询时返回同一标准模式对象。共同入口在调用FileSystem.open之前验证允许none/line/block，错误mode不应截断safe文件，已有副作用模型检查这一点。文件策略与mode独立，none不取消排他创建等选项责任。

- `(open-file-output-port filename file-options buffer-mode maybe-transcoder) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-21ba60c279e3cc9e1860`。

显式transcoder使文件写口为textual，编码BOM/EOL按tx输出，#f仍binary。UTF16 crlf模型比较完整独立字节oracle及buffer-mode block，所有权模型确认raw不可再用而text关闭释放原handle。非法tx在文件创建/截断之前拒绝，不能先打开成功再报类型错误留下破坏副作用。

- `(open-bytevector-output-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-9ce9c5e8ab89b8fd21d9`。

零参返回两个值binary output和零参extract，写入保留到提取；extract返回新可变bytevector并清空缓冲及位置。两次提取和修改旧结果正例证明独立存储，空提取返回空bytevector而非EOF。非法octet反例不写入，后续合法写仍工作，不能把输出端口直接返回为单值或把extract绑定到新缓冲。

- `(open-bytevector-output-port maybe-transcoder) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-1c8d6b447da44e2bc341`。

#f保留binary，有transcoder时返回textual写口但extract始终从raw字节存储取值。最多一个参数，tx经共同域验证；编码BOM及EOL策略由codec处理，不在extract阶段重新编码。正例覆盖UTF编码和关闭后字节提取，错误tx/多参反例拒绝；结果保持字节向量类型和新可变存储。

- `(call-with-bytevector-output-port proc) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-9be9bc58f773e1d99655`。

无transcoder形式建立binary output，调用proc一次，忽略其结果个数，正常后关闭并返回提取的bytevector。新增独立预期明确写7/8/9、回调返回零值，结果仍为三字节；显式#f与多值回调另作对照。非法proc由实际调用拒绝，错误tx/多参由共同构造链拒绝；不把proc返回值误作收集内容，也不声称每个宿主失败点恢复均已穷尽。

- `(call-with-bytevector-output-port proc maybe-transcoder) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-a0e8fc388f218180f810`。

显式native-transcoder让proc收到textual output而收集结果仍为编码字节向量，AB正例返回65/66。proc结果忽略，正常关闭再extract，编码和tx域复用同一构造链；#f等价省略。非法tx/过多可选参数由共享构造器检查，不将编码结果转成Scheme字符串或错误消费proc多值。

- `(open-string-output-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-a0ee7b2569fc485e177e`。

零参返回textual output及extract两个值，无transcoder；extract取完整内容而非仅当前位置之前部分，清空后位置0。修改提取字符串不影响后续结果，seek覆盖后得到aZc、close后仍能extract。close后继续put-char拒绝，不能因保留extract能力重新开放写入口。

- `(call-with-string-output-port proc) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-fdfd3bd86932f9aa340e`。

建立string output调用proc一次，忽略其返回的零/一/多值，正常后close并返回新字符串。明确多值正例返回所写ok而非1/2，底层关闭后写反例说明helper不能继续写。输出收集来自相同端口的extract而非宿主captured_output，非局部逃逸保留正常返回关闭政策，不强加finally。

- `(standard-output-port) procedure`：正例方法关联1，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-1cbe16d723b388e3b277`。

零参提供binary标准输出，底层HostStream::Output与错误通道分离，不能当textual调用put-char。标准/当前输出写入同一宿主流，current通过native编码而standard可直接写octet。正例核对分类和输出组合，故障模型确认报告实际请求端口，借用的宿主流关闭所有权另由HostIo合同约束。

- `(standard-error-port) procedure`：正例方法关联1，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-d7ba95c0611d7551101e`。

零参binary输出指向HostStream::Error，不能与标准输出索引混用；current-error为其文本包装。独立宿主分别记录输出、错误字节和flush失败，确认通道及条件端口正确。标准错误端口仍是output-port而非input，失败不静默回退到普通输出，也不关闭借用宿主对象。

- `(current-output-port) procedure`：正例方法关联1，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-578d4a11ee26f38cd84c`。

零参返回当前textual输出，display/write等省略端口时使用相同对象，文件动态重定向后恢复旧值。初始以native-transcoder编码至标准输出，错误流保持独立。重定向和宿主模型验证实际写入目标，故障仍带请求端口；current读取本身不写入或flush。

- `(current-error-port) procedure`：正例方法关联1，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-86db5af501c6c35d58fb`。

零参返回当前textual错误输出，保存于current_ports第三槽，以native-transcoder包装宿主Error。标准与当前错误输出的binary/textual区别有明确正例，独立通道模型排除被普通Output截获。写/flush故障保留Error通道cause，不能因错误通道失败就吞异常或改写普通输出。

- `(make-custom-binary-output-port id write! get-position set-position! close) procedure`：正例方法关联5，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-9d7aab9990575817ab6a`。

五参数建立binary output，write!必需，其余位置/close可#f；不在构造时调用。按最多1024字节块传buffer/start/count，单一返回计数0..count决定进度，0可重试且受工作预算防无限循环。部分/零进度模型核对顺序，错误计数/多值及close异常反例保留，先closed再close保证仅一次。

- `(make-custom-textual-output-port id write! get-position set-position! close) procedure`：正例方法关联5，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-a25b86c7738e1e7be602`。

五参数建立textual output，write!接收string和标量区间，读取方向关闭；可选get/set和close按相同回调域检查。所有六种构造器分类正例及文本datum写链验证实际接收内容，坏进度值和旧续延重入反例保证每个revision只提交一次。textual位置cookie可不透明，不错误套用binary整数偏移，也不在构造时flush或调用write。

- `(put-u8 binary-output-port octet) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-a8a480cedc8312528a6d`。

恰二参，开放binary output和精确octet0..255；写一个字节并返回未指定。负数、256、巨大整数、非精确整数、分数及布尔均先拒绝且无输出，后续0/255可正常写。custom副作用计数确认坏octet不触发回调，不通过Rust as u8截断或接受1.0。

- `(put-bytevector binary-output-port bytevector) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-b47fa78a37b629d451ed`。

省略start/count写完整源bytevector，源可为常量且不修改，开放binary output必需。新默认helper正例比较7/8/9字节，custom输出按实际回调返回进度循环并保持顺序。错误端口/方向拒绝，返回未指定；空源正常零写，不能把它解释为EOF或执行一字节回调。

- `(put-bytevector binary-output-port bytevector start) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-1b78c5ce65493eabc8e3`。

显式start为0..length的精确索引，缺省count为length-start，从start至尾写入，start=length允许空写。正例start1输出第二字节，模型拒绝巨大/负/非精确及越界start而缓冲仍空。先校验再调用write_data，所以custom不会看到非法范围，不能把省略count错作源总长度。

- `(put-bytevector binary-output-port bytevector start count) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-793489ef7452409e5369`。

start/count均精确非负，count<=length-start，通过减法界检查避免start+count溢出。1/2区间输出2/3且源不变，末尾count0合法；非法组合包括巨大数、负数、非精确和区间越界，必须输出零字节、custom零回调。实际有效写的后续编码或宿主故障不承诺事务回滚。

- `(put-char textual-output-port char) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-5c58478f2edeb2b0abd0`。

开放textual output及char写入一个标量，native/其他codec决定字节，不把补充字符拆成两个Scheme char。新输出helper正例核对U+1F600，Latin1模型按错误模式返回或报告原char。输入端口、binary及非字符拒绝；编码失败携带实际port与char，不静默截断到低八位。

- `(put-string textual-output-port string) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-97d4e9e96bd8ea2abbcf`。

省略区间写全部string标量，源常量合法不修改，目标必须开放textual output。内存提取与UTF8补充字符正例比较实际内容和字节，custom路径按字符串缓冲回调。binary/wrong方向/非字符串反例拒绝，EOL转换由目标tx执行，不能直接把内部char表示当字节输出。

- `(put-string textual-output-port string start) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-76e62f9374eff1e24a62`。

start按Unicode标量索引，剩余count=length-start；A加补充字符的start1只写补充字符，不切UTF8或UTF16中间。start=length允许空串，巨大/负/非精确/越界索引在任何输出前拒绝。与binary切片共用范围策略但数据单位不同，不因编码后字节更长而改变start语义。

- `(put-string textual-output-port string start count) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-c9c848a9beeeb4b7d395`。

显式start/count均是精确标量数且范围在源string内，先构造合法切片再提交写入。末尾零长成功，独立非法范围集合确认输出空且custom回调次数0；Unicode转码另按合法标量编码。不能在验证前逐字符输出导致坏count已有部分副作用，真正I/O故障的部分写仍按宿主合同保留。

- `(put-datum textual-output-port datum) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-a48eb487cf81a72aa78d`。

恰二参用write外部表示写datum到开放textual output，字符/字符串带转义，数据语法可由reader读回；不同于display的去引号输出。先完整render再write_data，循环结构按冻结兼容政策可捕获assertion且端口不部分追加，共享无环结构仍可写。文件及custom duplex正例核对实际文本流，wrong kind拒绝。

- `(open-file-input/output-port filename) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-c0521f1132fe894a5d39`。

方向2同时input/output为真，省略参数按空options/block/#f展开，遵循输出创建和覆盖规则，单一handle共享位置。duplex模型核对预读、读、写再seek后的实际字节，底层read/write选项由同一FileOptions构造。缺省排他创建不能被输入标志取消；非法配置仍在open之前拒绝。

- `(open-file-input/output-port filename file-options) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-693081f15cb2463fd07e`。

显式options与output打开共用三位策略而输入/输出方向均置真，缺省block无tx。no-create/no-truncate模型保留文件，预读不丢字节，写入当前逻辑位置并可恢复；no-truncate不使位置跳尾部。参数验证和不存在/已存在条件来自共同file-open，不另造duplex专用宽松校验。

- `(open-file-input/output-port filename file-options buffer-mode) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-8992f65811d076c0e029`。

第三参数指定模式后仍为binary双向，共享单一文件位置，none正例按0、预读1、读后位置1和写后seek验证。common入口检查mode集合再open，返回端口保存该mode。读写切换由custom端口缓冲及file-position协作，不把已预取的底层位置当已消费位置；错误配置不得先截断文件。

- `(open-file-input/output-port filename file-options buffer-mode transcoder) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-909efc8dab74396b8815`。

完整参数经共同%open-file，方向保持双向，#f返回binary，有效tx包装为双向textual且转移内部raw所有权；正文允许的maybe-transcoder行为不被标题省略maybe限制。共享文件和转码模型分别验证位置链和编码链，源码检查包装保留两个方向位。现有组合模型不宣称所有混合方向编解码状态均已穷尽，资源及真实硬件验收仍独立。

- `(make-custom-binary-input/output-port id read! write! get-position set-position! close) procedure`：正例方法关联5，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-155610ef2167f6da2347`。

六参数双向binary，read!/write!均必需为procedure，get/set/close可#f。两方向共享位置与revision，file duplex模型验证预读后读写切换不丢字节；非法区间在零回调时拒绝，内层重入读取使外层旧token失效。构造本身不读写，不能把两个独立端口拼起来造成位置和close所有权分裂。

- `(make-custom-textual-input/output-port id read! write! get-position set-position! close) procedure`：正例方法关联5，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-fe71cfc4059242760ead`。

六参数textual双向，两个必需回调分别接收可变读buffer和写string，start/count都按标量；可选位置及close与单向共享验证。datum writer加newline再line reader正例在同对象上组合两个方向，非法区间零回调、非法位置/回调结果反例拒绝。当前动态异常及续延上下文保留，不能在新的宿主VM调用用户回调丢失上下文。

- `(call-with-input-file filename proc) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-8dd0a646d4b838622bce`。

先验证proc是procedure，再以native转码文本输入打开filename并交给call-with-port。正常返回保留零/一/多值并关闭；非局部逃逸不关闭，模型在escape后仍可从saved读到o。文件不存在和非法proc由共享路径拒绝，验证先于文件副作用；不将原始binary端口传给简单I/O回调。

- `(call-with-output-file filename proc) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-a69ce011b5bb1c0faf57`。

先查procedure再排他创建native-transcoder文本输出，正常回调后关闭且原样返回多个值。模型写ok、返回7/8、saved再写被拒绝并核对实际文件字节。非法proc不会创建not-created文件，已存在文件不被默认覆盖；逃逸和异常按call-with-port正常返回政策而非finally关闭。

- `(with-input-from-file filename thunk) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-f7bc2cd8035e04ce10cb`。

打开native文本输入并在dynamic-wind before安装current input，after恢复原端口；正常thunk返回保留多值并关闭文件，逃逸仍恢复current。嵌套first/second输入模型给1/3/2且正常、异常、逃逸后原current身份不变；续延重入可恢复尚未正常关闭的文件继续读B。缺文件和非procedure拒绝，不全局永久修改默认输入。

- `(with-output-to-file filename thunk) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-588ed3b09eb8983d8808`。

将current textual output在thunk动态范围内指向新文件，dynamic-wind保证离开时恢复旧对象，正常返回关闭并保留全部结果。独立模型file加newline进文件，host后续进captured输出，值4/5及原current身份均核对。文件已存在/非法回调沿共享验证拒绝，不能只用临时宿主字符串缓冲模拟重定向而漏掉嵌套调用。

- `(open-input-file filename) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-801de552c002ab6eaac8`。

一字符串以input方向、空options、block及native-transcoder建立textual输入；与open-file-input-port无tx默认binary不同。简单I/O助手的实际文件读取模型复用此路径，源字节保持且可由read-char/read读取。非法filename及缺文件条件保留原名字，编码错误懒至读取位置，构造不预读整个文件。

- `(open-output-file filename) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-f88f98bde5093dea3f66`。

一字符串排他创建native文本输出，默认block，供display/write/newline直接使用；无tx一般文件打开的binary默认不沿用。文件模型核对输出ok与file换行，existing反例报告already-exists且旧字节65不变。关闭释放handle，字面filename本身可为不可变字符串，接口不修改路径数据。

- `(close-input-port input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-c0199c1f6142817c0297`。

单输入端口域检查后走共同close-port，关闭底层资源并禁止后续I/O；若对象双向则整体关闭，而非留下可用输出半边。重复关闭幂等，closed仍input-port?真；custom close最多一次，异常也不重新开放。错误arity、非端口和wrong direction拒绝，HostIo借用流所有权由适配器政策另管理。

- `(close-output-port output-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-a3362087a3356a64c38c`。

单输出端口先验证方向再close，输出适当flush、文件释放、custom close一次；duplex整体关闭。宿主flush失败先提交closed，之后重复close不再flush，不能因失败重新允许写。close后extract可读取已收集数据但put-char拒绝，arity和非端口负例统一可捕获断言。

- `(read-char) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-0f9926b44b4ed9d32353`。

零参数选择current-input-port，然后执行同get-char的textual标量读取，消费一个字符或EOF。标准宿主模型先读A再从binary标准流读B，文件动态重入模型读取A/B证明current路由正确。底层故障仍报告请求的文本端口和cause，不能创建新流或用standard-input的raw字节代替。

- `(read-char textual-input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-5c3fa9e78ad39c59e146`。

显式一端口覆盖current，代码与get-char同分支检查textual/input/open并消费单个Unicode标量。补充字符后read-char读取A、位置2，EOF与peek共享buffer。wrong kind及非端口拒绝，多于一参数arity错误；显式端口不改变current对象，也不按UTF16代理单元返回半个字符。

- `(peek-char) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-d7996488e8714cfc45dd`。

省略端口选择current textual input，复用lookahead-char consume=false；底层预取缓存后多次peek或read均观察同一字符。源码明确optional路由及不增加position，current重定向和显式peek模型共同核对组合路径。无字符EOF不是空表，底层读取/解码故障不能伪装EOF；该复审不声称窥看绝不会触发宿主I/O。

- `(peek-char textual-input-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-904923c863ec6732a0a0`。

显式端口版本按lookahead-char工作，normal字符不消费，custom预读的U+1F600随后get-char仍返回同一标量，结束窥看返回EOF。参数域为开放textual input，binary/wrong direction/非端口拒绝，不修改current。回调实际读入的字节或字符存在VM buffer，不能简单调用read!后丢弃结果。

- `(read) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-aa8171f57b6167445e37`。

零参从current textual input读一个datum，沿get-datum同样处理空白、注释、可变导入和EOF；文件嵌套current模型得到1/3/2。宿主含补充字符及CRLF的真实流先get-line再read(a 1)验证共享位置。非法datum由reader复合lexical/I/O条件而非eval语法错误报告，read不执行读取对象，也不强制等待流EOF。

- `(read textual-input-port) procedure`：正例方法关联2，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-05bb939cee9d7021bffb`。

显式开放textual input覆盖current并读一个datum，保留后续空白字符和第二个对象，读入pair等可变而非quote常量。注释、点尾、vector和复数同组正例准确消费，未闭列表及缺少datum注释反例产生lexical条件。参数不接受binary输入，错误不变成返回源文本，位置以消费字符与共享buffer协调。

- `(write-char char) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-8cf8960a8a70d7e74d0a`。

一char经current-output-port文本路径写一个标量，无外部表示前缀；实现character域检查后to_string交write_text。宿主current路由和补充标量输出模型分别核对两个共同路径，非字符/非法目标按共享边界拒绝。native编码或目标EOL策略仍生效，不直接把char as u8送到标准binary端口；返回未指定。

- `(write-char char textual-output-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-0eea38cd4a309acb0364`。

二参次序char在前、目标在后，与put-char相反；语义为向显式textual output直接写该标量。源码从a[0]检查char、a[1]作为write_text目标，保证不互换；补充字符及textual输出共享模型提供值路径证据。wrong kind及非端口拒绝，目标选择不改变current，编解码限制沿目标transcoder处理。

- `(newline) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-f57b16b2a601ccb55cc4`。

零参把LF标量写current textual output，由目标transcoder选择LF/CRLF等实际字节。文件重定向模型明确得到file加LF且恢复后host输出不混入文件。newline不额外写空格、不自动关闭端口；write_text失败传播宿主或编码条件，不将没有显式参数解释为标准raw输出。

- `(newline textual-output-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-36645f5949094bf8f915`。

一端口显式选择textual output写LF，无其他字符；custom duplex正例在datum后newline形成预期输出，转码EOL共享链可改写字节序列。wrong kind、输入或非端口拒绝，current不被替换。newline返回未指定，不保证所有宿主同时flush，缓冲动作由mode与适配器合同独立决定。

- `(display obj) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-ee51dbafaa121fc31709`。

一对象render(display=true)后写current textual output，字符串与字符不带write的引用/转义，其余datum仍按显示表示。中文宿主输出不带引号，数值模型确认所有打印入口共享十进制精度与有符号零政策。失败保持原I/O条件与已发生输出，取消/预算不被display吞掉；返回未指定，求值结果列表不混作显式输出。

- `(display obj textual-output-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-dd5a2bf80ec56453e066`。

对象在前、显式textual output在后，显示模式渲染后交同一write_text，current不变。宿主错误通道显示错与普通Output独立，string output正例显示new并可close后extract。非输出/binary/非端口拒绝，循环值按已公开打印政策拒绝且先render后写，不因对象内部有pair就向错误方向输出部分前缀。

- `(write obj) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-0990a14d940118426ec4`。

一对象以外部write表示写current textual output，string/char保留必要引用转义，数字使用统一可读十进制合同。数值打印与列表字符串区别正例核对render结果，宿主write错误传播实际端口。write不会把Evaluation.values中的所有结果自动输出，不执行obj；不可表示循环按冻结实现政策拒绝，资源限制不声称全对象总可打印。

- `(write obj textual-output-port) procedure`：正例方法关联3，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-420faaf8774e7bc0b409`。

对象加显式textual output，与put-datum共享render(false)外部表示策略，参数顺序相反；目标域与current分离。字符串、列表及数值正例核对表示，wrong kind和宿主故障反例检查拒绝和条件。完整render完成后才交写入，因此语法不可表示故障不先追加前缀；真实I/O部分写不回滚，返回未指定。


## r6rs-lib-Z-H-10.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-10.html)

- `(file-exists? filename) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-02b36d165895408c6dbf`。

检查恰一个字符串文件名，std默认通过OsFileSystem metadata查询；不存在返回#f，存在返回#t，其他错误转换为含原filename的I/O条件。真实临时文件测试观察删除前后状态并核对宿主文件确实消失；反例覆盖arity、非字符串及NUL文件名。no_std默认不注入文件系统，需要宿主提供FileSystem能力，否则返回公开的不支持错误，不把该配置冒称具有操作系统文件访问。

- `(delete-file filename) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-bf57410fa3268b7c2875`。

恰一个字符串文件名经宿主FileSystem删除，成功返回未指定值，宿主失败按NotFound/Protection等映射到继承&i/o-filename的条件并携带原输入值。真实文件正例及重复删除反例同时核对Scheme状态、原filename内容和宿主实际文件状态；错误arity、非字符串及NUL另覆盖。无文件能力的no_std配置明确不支持外部文件，本声明不据宿主测试推导板上VFS已适配。


## r6rs-lib-Z-H-11.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-11.html)

- `(command-line) procedure`：正例方法关联4，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-85c4851709ad0181563d`。

官方规定返回含程序名的非空字符串列表；当前实现从宿主冻结上下文逐次建立可变字符串及列表快照，修改返回值不会反改参数，eval读取同一VM上下文。正例保留Unicode、空串及选项并核对独立快照；反例拒绝Scheme额外参数及宿主空参数列表。4096项和1048576个UTF16码元为明确实现上限，不作为标准固定值；参数来源无需进程全局状态。

- `(exit) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-62da4b7cc59a2b0cffba`。

零参数exit按正常退出处理。嵌入VM返回Action::Exit(0)、清理当前帧并设置exit_status，终止本次求值的后续表达式；不杀死宿主进程，操作系统退出由CLI承担。真实同VM循环测试确认不可达display未执行，之后求值42正常；多于一参数由公开arity反例拒绝。此处嵌入退出边界及状态翻译属于当前语言产品政策，不作为R6RS对所有宿主的强制实现方式。

- `(exit obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b1e54dd1a3ea525bf23c`。

保留#f异常退出与#t正常退出责任，具体实现将#f映射1、#t映射0、i32范围精确整数保留原值，其他对象按公开政策为0。六组测试包含整数17、符号及字符串，均不执行exit后的输出且同VM可继续42；两个参数反例为assertion。任意obj在规范域内，不能额外拒绝符号或字符串来制造类型测试；超范围整数和OS状态截断属于单独实现政策。


## r6rs-lib-Z-H-12.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-12.html)

- `(fixnum? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8d47dcbb5837e86d68f7`。

单参总谓词要求精确整数且处于-2^60至2^60-1闭区间，两端为真，端外一位为假；1.0即使数值为整数也不是fixnum，布尔同样为假。与普通fx运算拒绝坏域不同，本过程对非数值正常返回#f；独立调用表验证零参和二参拒绝，不能因使用BigInt表示所有整数而把bignum一并接受。

- `(fixnum-width) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3908131058e06c2c9eee`。

严格零参返回精确整数61，定义的是带符号fixnum范围的位宽，不是宿主usize大小、最大正数位数或BigInt当前容量。元数据测试将位宽与least/greatest精确常量共同比较，单参由独立调用表拒绝；该常量在std、no_std和32位交叉目标保持同一语言政策，标准只规定实现需公布合法位宽。

- `(least-fixnum) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f1753b17c3e705f8d69d`。

零参返回精确整数-1152921504606846976，即61位有符号范围的负端点；自身满足fixnum?而再减一不满足。测试同时检查固定十进制值和单参错误，另验证对least取负属于合法域结果不可表示，触发restriction而不是改变least常量或静默截断为原负数，保持范围定义与算术约束一致。

- `(greatest-fixnum) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-ad84474ba1b999cd6c6b`。

零参返回精确整数1152921504606846975，即2^60-1，范围并非正负对称。元数据测试核对十进制值、自身fixnum?和加一后的非fixnum结果；独立调用表拒绝单参，公开fx+对这个端点加一触发implementation-restriction。这里公布范围，不用运行时分配大小或平台字长推测最大值。

- `(fx=? fx1 fx2 fx3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-11306757b69bc7a25283`。

至少两个fixnum，全部实参完成域验证后比较每对相邻整数，全部相等返回#t。固定2、2、2为真而2、2、3为假，独立调用表对每个参数替换inexact、分数、复数、布尔及正负越界整数并要求assertion；因此前一对不同不会掩盖后续坏域，也不使用数值eq?对象身份代替精确整数比较。

- `(fx>? fx1 fx2 fx3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7910bb26976d84a31c62`。

至少两个已验证fixnum，按参数顺序要求每个前项严格大于后项，不排序输入。固定8、0、-3返回真；参数表验证最小arity及每个位置的坏域，输入先全量验证再进行相邻窗口判断。比较使用有符号精确BigInt关系，不把负数当无符号位串，也不把大于或等于混同为严格降序。

- `(fx<? fx1 fx2 fx3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f0ba091488e0e6e04f0a`。

至少两个fixnum并要求所有相邻对严格递增，-3、0、8为真而8、0、-3为假。完整实参域检查发生在窗口all之前，即使前两个已不递增，后续非fixnum也必须拒绝；独立调用表逐位置替换六类坏值并检查少参。这里使用整数实际大小，不以打印字符串、对象编号或符号位的无符号顺序比较。

- `(fx>=? fx1 fx2 fx3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8c94cdbc44abf9cf1db0`。

至少两个fixnum，对每对相邻整数执行大于或等于，允许重复项但仍要求整体不递增。测试中8、0、0返回真，与严格大于的分支运算符分别核对；独立参数表检查一参拒绝及任意位置非fixnum拒绝。返回总是布尔，不返回最后一个实参，所有域检查在短路关系计算之前完成。

- `(fx<=? fx1 fx2 fx3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-0768520bdf633ed43ad4`。

至少两个fixnum，对参数序列相邻对执行小于或等于，固定0、0、8的重复首项允许并返回真。实现分支与fx<?的严格关系独立，参数表对每个位置替换非精确整数、非数值及超界整数，且拒绝缺少第二个实参；完整域验证不因已经发现逆序而停止，不把关系假值用作忽略参数错误的依据。

- `(fxzero? fx) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-cae9e031b78989e74c6f`。

严格单参fixnum，只有精确整数零返回真，负端点、负奇数、正整数和正端点均假。七个代表值的独立预期由宿主n==0构建；单参域验证排除0.0、分数、复数、布尔和超界整数，而不是像通用zero?一样接受更多数值类型。零参及二参由独立调用表检查，结果不依赖Scheme条件真值。

- `(fxpositive? fx) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-258b0152cee14ed9425f`。

单参并验证fixnum域后按严格正号返回布尔，零为假，1、2及正端点为真，所有负代表值为假。元数据测试独立以n>0计算七项预期，不把非负误作正数；调用域表逐一拒绝inexact、fraction、complex、bool及越界整数，少多参也拒绝，保证专用fixnum谓词不悄悄退化为一般数值谓词。

- `(fxnegative? fx) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6d0d94d3b0f7ceca4cdd`。

单参fixnum按严格负号判断，负端点、-3和-1为真，零及正值为假。测试在61位两端及跨零代表值上使用宿主n<0独立比较，避免用符号位或非正判断引入零值差错；独立调用表拒绝零参、二参及全部坏域。允许任意BigInt内部表示不意味着可接受超出公布fixnum范围的负整数。

- `(fxodd? fx) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-5f522cfaa1200c12d972`。

严格单参fixnum，以无限二补码最低位判断奇数，因此负奇数也为真；测试对-3、-1、0、1、2及两端使用n%2!=0独立求预期。这里不允许值为整数的flonum，也不把负数余数必须等于正一作为判奇条件；独立调用表覆盖少多参和六类坏域，返回布尔而不是最低位的整数0或1。

- `(fxeven? fx) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-962dd60d36b91625db9c`。

严格单参fixnum，最低位为零则返回真，包含零、负端点和正偶数；负奇数与正端点返回假。独立预期以宿主n%2==0形成，不复用实现的BigInt bit方法；全域表核对少多参及非fixnum拒绝。该过程不通过调用fxodd?再取反来吞掉错误，也不接受2.0这样的非精确整数值。

- `(fxmax fx1 fx2 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-7c5b7ce47eda0aaecf42`。

至少一个fixnum并在全部域验证后选择实际最大整数，单参七个代表值保持数值不变，8、0、-3的多参结果为8。独立调用表拒绝空调用并逐实参检查非fixnum，不能在找到正端点后跳过后续坏值；返回精确整数，不要求原数值对象eq?身份，不把浮点min/max的NaN和符号零政策混入此接口。

- `(fxmin fx1 fx2 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-fc6658edc90d80dc6ac4`。

至少一个fixnum并返回所有实参数学意义上的最小精确整数，8、0、-3得到-3，单参在负端点至正端点的七个代表值上保持数值。全部参数先验证再min选择，因此非法后项不能被已选最小值掩盖；空调用及非fixnum逐位置拒绝。不要求保留数值分配身份，公布的范围仍为61位而不是宿主机器整数范围。

- `(fx+ fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-ed4ba1ed041db1505103`。

严格二元fixnum加法先以BigInt得到精确和，结果落在61位范围才返回，不能像fx+/carry一样只保留低位。600组随机三元样本中的二元和用独立精确模型判断返回或Unsupported，公开greatest加一验证可捕获restriction且非assertion；调用表另检查一参、三参及每个坏域，结果溢出与输入错误分离。

- `(fx* fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f7c837730f87710f67c3`。

严格二元fixnum乘法使用任意精度中间积，最终检查61位范围，避免Rust机器整数乘法溢出或静默wrap。独立600组模型逐项比较可表示积及越界Unsupported，公开least乘-1要求restriction而非assertion；一参、三参和每个参数的六类坏域均由独立表验证。普通乘法只返回一个值，不暴露carry高位。

- `(fx- fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-7899b581443f7cf9c25d`。

二元形式按fx1-fx2求精确差，不交换顺序或按绝对值处理；独立600组正负样本以BigInt模型判断每个差的精确结果和溢出路径。实现与单元取负共享一到二参arity，但二元两个位置均须fixnum；三参、空调用、非整数和超界参数由调用表拒绝，普通差只返回一值且不按carry减去第三个数。

- `(fx- fx) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-116c58e29b138bc8c9d6`。

一元形式返回fixnum的精确相反数，显式-4和4分别得到4和-4；不是从自身减自身，也不采用一元加法恒等语义。对最小负端点取负虽然实参合法，正结果超出范围，公开guard要求implementation-restriction且不含assertion；调用表保留零参和三参错误及坏域检查，二参合法形式另有独立声明复审。

- `(fxdiv-and-mod fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-0d7e7a1d83a673d4870b`。

两个实参先验证为61位fixnum，除数非零时同时返回商和非负余数，满足x=y*q+r及0<=r<abs(y)。独立小整数模型覆盖正负被除数和除数并核对两个返回值；错误矩阵检查域及arity，最小fixnum除以负一的商不可表示时为implementation-restriction而非输入assertion。

- `(fxdiv fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-c41355ee5c225e6bea31`。

fxdiv返回欧几里得分解的商，先用整数除法得到临时商余数，再在余数为负时按除数符号调整，不能直接照搬Rust向零截断。独立模型核对-40至40与正负非零除数，域和零除数产生assertion，不可表示商产生implementation-restriction；只返回一个精确fixnum。

- `(fxmod fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-99cce09df7df5c63b07b`。

fxmod选择欧几里得余数，余数始终非负且小于除数绝对值，负除数不会让余数带负号。独立rem_euclid模型覆盖正负组合，统一调用矩阵验证两个实参都是fixnum且恰好双参；零除数报assertion。源码只对选中的余数检查结果范围，不额外要求未返回的商可表示。

- `(fxdiv0-and-mod0 fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-dd41e8cc81240f060382`。

平衡除法返回商及位于[-abs(y)/2,abs(y)/2)的余数；欧几里得余数两倍达到除数绝对值时向负半区调整，因此半值取负余数。独立模型遍历正负参数并验证两个返回值，域及零除数为assertion，最小fixnum除以负一造成结果溢出则为implementation-restriction。

- `(fxdiv0 fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-15439f805f48e536a484`。

fxdiv0返回平衡余数分解的商，调整方向取决于除数符号，不能按向零截断或ties-to-even舍入替代。独立整数模型覆盖正负除数与恰半余数，错误矩阵覆盖非fixnum和arity；零除数为assertion，合法输入得到不可表示的商时报告实现限制。

- `(fxmod0 fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-cebd57af6355617b26b5`。

fxmod0只返回平衡余数，范围左闭右开，恰好一半的正余数要减去除数绝对值。独立模型检查全部小范围正负组合，并与双值入口的第二结果一致；统一矩阵验证fixnum域和双参，零除数报assertion。不把该入口误实现为宿主百分号或总是非负的fxmod。

- `(fx+/carry fx1 fx2 fx3) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-60058b7edfa1e409614a`。

先以BigInt精确求三数之和，低位按2^61取补码有符号表示，高位满足total=low+high*2^61，按低位、高位顺序返回两个fixnum。600组固定随机输入通过独立向下整除重建模型核对，不使用宿主加法溢出位模拟带符号进位；域及arity矩阵逐位置拒绝非法实参。

- `(fx-/carry fx1 fx2 fx3) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-54ff83e9daecd493382a`。

fx-/carry精确计算x-y-z，再拆成61位有符号低位及带符号高位，而不是x-y+z或返回单一借位布尔。固定随机模型独立计算total及基数分解验证两个结果，统一矩阵覆盖三实参的非fixnum与参数数量；中间总和使用BigInt，不提前触发普通fx-的结果溢出限制。

- `(fx*/carry fx1 fx2 fx3) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-4d1bcd60c967805c4a36`。

fx*/carry以精确大整数计算x*y+z，返回满足重建恒等式的低位和高位；乘积超过fixnum范围是该过程的正常用途，不能先调用普通fx*。600组随机数据与独立基数模型核对，域及arity矩阵验证全部三位置。结果分别检查fixnum范围，不将高位强转宿主整数或忽略负积的符号扩展。

- `(fxnot fx) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-1db0c404e0c037510fe8`。

fxnot按无限二进制补码逐位取反，等价于-1-x，输入输出均为61位fixnum。500组固定随机数与宿主带符号补码模型核对，固定例42得到-43；调用矩阵拒绝非精确整数、越界整数及错误arity。不是布尔not，也不把结果裁成无符号61位整数。

- `(fxand fx1 ...) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f1d21dff612d291e3c10`。

fxand接受零个或多个fixnum，空调用的单位元为-1，逐个进行补码按位与并保留有符号结果。随机双参和固定三参正例核对负数符号扩展及空调用，域矩阵逐位置拒绝坏值；源码先收集并验证全部参数，不能因当前累积值为零就跳过后续非法实参。

- `(fxior fx1 ...) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-34a0272ddb026846d1f6`。

fxior零参返回精确0，对全部fixnum进行补码按位或，正负混合不丢符号位。随机模型、固定42与77得到111及空调用核对结果，统一域矩阵检查所有位置。源码完整验证后再折叠，不以逻辑或的真值语义处理数字，也不因为累积为-1提前接受坏参数。

- `(fxxor fx1 ...) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-3466011dbe2d845e18e8`。

fxxor以0为零参单位元，逐个做无限补码异或，固定负42与77得到负101。500组随机比较及空调用验证结果，域矩阵逐位置拒绝非fixnum。实现直接使用BigInt位运算且结果仍检查fixnum范围，不把负数当有限字节数组，也不通过浮点数转换损失低位。

- `(fxif fx1 fx2 fx3) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f76c943900b75eb04d6e`。

fxif将第一实参作为位掩码，逐位选择第二或第三实参，公式为(mask&then)|(~mask&else)，不是Scheme条件表达式。随机三参模型及固定混合符号例核对结果，矩阵验证三位置域及恰三参。所有参数在调用前正常求值，过程不提供if语法的分支惰性。

- `(fxbit-count fx) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-4b38b93c28e55b390de3`。

非负输入返回一位数量；负数按R6RS规则返回-1减其按位取反的一位数量，因此负42为负4。固定及随机补码模型核对该负数约定，域与arity矩阵检查单参。不能返回宿主64位popcount，后者会把额外符号扩展位计入且无法表达标准的负返回值。

- `(fxlength fx) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d9c144b096f921f2e8e7`。

fxlength对非负数返回有效二进制位长，对负数先按位取反再取位长，因此0与-1长度为零，负42长度为6。500组随机输入与leading_zeros独立模型及固定例比较，矩阵检查fixnum域和单参。该长度不是固定61位存储宽度，也不是绝对值位长。

- `(fxfirst-bit-set fx) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-3e1b0eaecc26641e3ef6`。

返回从最低位起第一个一的索引，零没有置位时明确返回-1；负数同样按补码检查，负40返回3。随机模型使用宿主trailing_zeros但为零单独指定-1，固定例核对负数；统一矩阵检查域和参数数量。实现不调用位长代替最低置位，也不把零报告为存储位宽。

- `(fxbit-set? fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f08967b8ad7088224902`。

检查fixnum的第k位，索引必须是0至60的fixnum，包含符号位60，负42的该位为真而正42为假。固定符号位正例核对补码读取，边界反例拒绝负索引和61，调用矩阵核对双参域。无符号强转不能改变符号位结果，越界索引应为assertion而非实现资源错误。

- `(fxcopy-bit fx1 fx2 fx3) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-da05a66d072fab96c2e1`。

在0至60索引写入精确0或1并按61位补码解释结果；向零的符号位写一得到least-fixnum，清除-1的符号位得到greatest-fixnum。固定正例验证这两边界，反例拒绝位值2及坏索引，矩阵核对三位置域。符号位修改是合法回绕，不应误报普通算术溢出。

- `(fxbit-field fx1 fx2 fx3) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-988dc32afa56029f5388`。

返回半开位区间[start,end)右移后的非负整数，两个索引属于0至60且start<=end。负42抽取1至6得到11，空区间返回零；反例拒绝end为61和倒置区间，矩阵核对三参。源码先构造宽度掩码再取位，不把负数右移得到的无限符号扩展直接当作返回值。

- `(fxcopy-bit-field fx1 fx2 fx3 fx4) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-a6a0ba0b0349a424b77f`。

将第四实参的低width位复制到首参[start,end)，区间外的位保持原样，结果按61位补码解释。固定负数例和空区间恒等例核对外部位保留，反例拒绝倒置区间及非法域，矩阵覆盖四参数。来源字段先用宽度掩码截取，不能把来源高位写到目标区间外。

- `(fxarithmetic-shift fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-29858708297aa88ea229`。

正移位数左移、负数算术右移，绝对值必须小于61，右移负数保留符号。独立小范围模型覆盖正负输入及负移位，反例拒绝-61与非法域，左移结果超出fixnum为implementation-restriction。源码以BigInt移位后检查结果，不采用宿主掩码移位数或溢出回绕。

- `(fxarithmetic-shift-left fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-67dde5ac3b046c06838e`。

左移量限定0至60，数学结果必须仍为fixnum；1左移60超出最大正值而产生实现限制，不按符号位回绕。小整数与0至11移位的独立模型核对成功结果，反例拒绝负量并区分结果溢出，调用矩阵验证双参域。零移位保留数值，不要求对象分配身份。

- `(fxarithmetic-shift-right fx1 fx2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-89d8d9eedd61f87997e1`。

右移量为0至60，采用补码算术右移，负值不足有效位时结果为-1，正值为0。独立带符号整数模型核对正负输入的多种移位，边界反例拒绝61及负量，矩阵检查双参和fixnum域。不是向零整数除法，也不能使用无符号逻辑右移让高位填零。

- `(fxrotate-bit-field fx1 fx2 fx3 fx4) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-3fe6b983c2917cfda484`。

仅在[start,end)字段内循环左移，区间外位保持，旋转量必须非负且严格小于字段宽度。固定42在1至5旋转一位得到52；反例覆盖空字段旋转零及量等于宽度，统一矩阵核对四参域。此fixnum入口不接受任意量取模的扩展，不能照搬一般bitwise旋转的实现限制策略。

- `(fxreverse-bit-field fx1 fx2 fx3) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-43afee1837931158d487`。

反转半开字段中的位次序并保留区间外位，字段宽度为零时返回原数。固定42的1至5位反转得到52，负42空区间保持原值；反例拒绝倒置区间，统一矩阵验证三参域。实现逐位反转并计工作量，字段结果再按61位补码解释，不反转整个宿主字节或整个fixnum。

- `(flonum? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-4e342de5b08721caa6d1`。

单参总谓词直接检查Number::Inexact表示，有限数、符号零、无穷和NaN都属于flonum；精确整数和分数即使数值可无损转为double也不是flonum。非数对象返回#f而不抛域错误，只有参数数量不符才报arity。独立调用表覆盖零参和多参，其他专用入口的严格flonum检查不能误用到这个总谓词上。

- `(real->flonum x) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-a2fe47a1d0d9d352d986`。

接受实数并返回binary64对象，精确分数依nearest-even转换，原flonum保留符号零和非有限类别；复数非零虚部及非数对象拒绝，不能简单拿字符串解析或先截成整数代替转换。直接预期包含1/2、精确1、-0.0和无穷，独立有理数例覆盖平局两侧、最小次正规数和上溢；参数数量及每个坏域由调用表验证。

- `(fl=? fl1 fl2 fl3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-30608d5e0b60edf941f5`。

要求至少两个flonum并比较全部相邻数值是否相等；正负零相等，NaN与自身也不相等。固定IEEE类别正例核对两种零和NaN，统一调用矩阵检查精确整数不能替代flonum及各位置坏值。源码先验证全部表示类型再比较，不能因前一对已经不等而漏掉后面的非法参数。

- `(fl<? fl1 fl2 fl3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f76043762da2c7269d7b`。

至少双参，按binary64数值检查严格递增，正负零不构成严格小于，含NaN的相邻关系为假。三参负一、零、一正例及零比较核对数值次序，域及arity矩阵逐位置拒绝非flonum。不得使用IEEE总排序让NaN或零符号参与大小比较，也不进行精确数自动转换。

- `(fl<=? fl1 fl2 fl3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d2ffaa692f6251340ea1`。

fl<=?检查至少两个flonum的非递减关系，允许相等与正负零相等，任一相关NaN比较为假。固定三参零、零、一核对等号分支，统一矩阵检查不足双参及所有位置非法表示。实现直接使用<=，不能改写成非大于，否则NaN会因无序而错误返回真。

- `(fl>? fl1 fl2 fl3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-5ea997394e3fdcc42c3b`。

fl>?按参数顺序检查严格递减，至少双参且各参必须原本就是flonum。固定一、零、负一三参关系核对方向，统一矩阵验证arity及各位置域；源码使用相邻>关系，不把输入颠倒、按位排序或用不小于替代严格比较，含NaN时遵循浮点无序规则。

- `(fl>=? fl1 fl2 fl3 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-c47598dfca3f76b18af0`。

至少双参并检查非递增关系，重复零允许相等，NaN与一的>=关系为假。固定三参及NaN反序正例核对结果，错误矩阵拒绝非flonum和参数不足；源码完整验证后使用>=，不能用非小于重写，否则NaN的无序比较会被误判为满足关系。

- `(flinteger? fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-26a859f842ef0b52fc3a`。

参数必须为flonum，结果要求有限并且除1余数为零，因此正负零及有限大整值double为真，小数、无穷和NaN为假。这里检查数学上的整值，不使用fixnum范围或Rust整数强制转换，也不让无穷因截断后不变而误判。精确整数即使数值为整数仍违反专用入口的表示类型域，调用表核对该反例及参数数量。

- `(flzero? fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-0f2a457ffcc93416a782`。

flzero?只接受一个flonum，数值等于0.0即为真，正负零都满足；最小次正规数、无穷和NaN不满足。固定IEEE类别表及显式负零正例核对数值判零，统一矩阵拒绝精确整数0和错误arity。不能通过字节全零判断，否则会漏掉负零，也不采用epsilon近似判零。

- `(flpositive? fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-4d8d5a31a3c8acb2f9cb`。

flpositive?用严格大于0.0判断，一个原生flonum实参；两种零和NaN均为假，正无穷为真。测试核对NaN及IEEE类别，统一矩阵检查精确正数不能替代表示域和单参arity。源码不只检查符号位，正NaN与正零虽然没有负号也不能被判为正数。

- `(flnegative? fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-b197b09bd40e8178047f`。

flnegative?按数值严格小于0.0判定，负零为假、负无穷为真、任何NaN为假，且只接受一个flonum。固定负零及IEEE类别表核对关键区别，统一矩阵检查域及arity。不能以is_sign_negative代替数值比较，否则负零与负NaN会产生不符合该谓词的结果。

- `(flodd? ifl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-fe3f2ff538cbf1480b54`。

flodd?要求有限且整值的flonum，再根据模2非零判奇；负三为真，正负零为假。固定负奇数正例验证负余数也判奇，反例拒绝1.5与NaN，统一矩阵核对表示域和arity。先验证有限整值而不是转i64，避免巨大整值浮点越界饱和或非整数截断后被错误分类。

- `(fleven? ifl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d9a251178b392772e8ce`。

fleven?只接受有限整值flonum并用模2等于零判断，巨大1e20为真，正负零也为偶。固定大整值与类别正例核对不依赖机器整数范围，反例拒绝无穷等非整值域；统一矩阵验证单参及flonum表示。不能只计算NaN余数后返回假而忽略必须报告的非法整值参数。

- `(flfinite? fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-9c09e50211a80075599c`。

专用flonum参数先做表示检查，再使用IEEE有限类别判断，次正规数、正负零及最大有限数为真，两个无穷和所有NaN为假。该入口不接受精确巨大整数，也不先把它转换为无穷来返回#f；这是专用fl域与通用finite?域的区别。直接类别预期与全调用表共同验证正负例和arity，NaN payload不参与布尔结果。

- `(flinfinite? fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3b222201f38168530878`。

仅两个IEEE无穷类别返回#t，NaN和有限值包括最大有限数均为#f，参数必须已经是flonum。使用is_infinite而非单纯否定is_finite，避免把NaN归入无穷；也不借由将域外精确大数转double来接受错误参数。直接分类预期与调用表验证无穷两符号、NaN和非法对象，错误数量在计算前拒绝。

- `(flnan? fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-b6931dddf8efec41a255`。

flonum域内按IEEE NaN类别判断，与数值相等或eqv?身份判断分开；无穷、符号零和所有有限数返回#f。项目没有要求保留NaN payload或sign位，谓词也不依赖单个规范化NaN位模式。独立分类预期检查NaN为真，完整调用表确认精确数字、非零虚部复数与非数对象仍为域错误，而非宽松返回#f。

- `(flmax fl1 fl2 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d49d1cfcda0e8550186b`。

至少一个flonum，返回数值最大项；任何NaN传播为NaN，正负零同时出现时选正零，单项保持原位值。直接IEEE按位断言核对零符号和单项，NaN只核对类别，统一矩阵检查空调用和所有坏实参。源码先验证全部域，不能使用忽略NaN的宿主max语义。

- `(flmin fl1 fl2 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-b6bb8c6f0848bbfbf44f`。

至少一个flonum并选择最小数值，NaN传播为NaN，正负零同时出现时返回负零，单项直接保持。IEEE位模式正例核对负零和单项，错误矩阵拒绝空参及非flonum；NaN测试仅核对类别而非载荷。实现显式处理符号零，不能因零数值相等而随参数顺序错误选择正零。

- `(fl+ fl1 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-160094a7e118592cc6fe`。

fl+接受任意个flonum，零参为正0.0，单参保留原浮点值及负零，多参按左结合逐次binary64加法。IEEE独立预期核对无穷抵消、负零及2^53附近ties-to-even舍入，域矩阵逐位置拒绝精确整数等非flonum。不能先加精确总和再一次舍入，亦不从0.0起折叠而丢失单参负零。

- `(fl* fl1 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f84494c756f77dc3d9db`。

fl*零参返回1.0，单参直接保持位值，多参按左结合逐次浮点乘法，零乘无穷为NaN。独立IEEE预期核对负零和最小正规数缩放为最小次正规数，统一矩阵检查每个实参必须为flonum。结果保持非精确数，不把浮点溢出当fixnum的实现限制，也不改用融合运算改变中间舍入。

- `(fl- fl1 fl2 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f1b46ebd51169e3c3cc4`。

多参fl-从首数开始依序减去后续浮点数，固定1.0、2.0、3.0得到-4.0，不能理解为首数减去后项交错差。IEEE边界测试核对结果，统一调用矩阵检查非空及全部参数表示域；每一步按binary64舍入，不先转换成精确有理总差再返回近似。单参相反数形状另单独记录。

- `(fl- fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6c42244d0be8e622a7e0`。

单参fl-返回浮点相反数，直接翻转数值符号，负零得到正零。IEEE按位测试核对符号零，域和调用矩阵拒绝精确数及空调用；源码用一元负号而非0.0-x，保证零符号符合相反数语义。与多参共享公开入口但在参数长度为一时单独执行，不返回精确整数。

- `(fl/ fl1 fl2 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-ed6df407f2f4847f3972`。

多参fl/按左结合连续除法，12.0、3.0、2.0得到2.0，非零除正零产生带符号无穷，零除零为NaN。独立位预期还覆盖最小次正规数除二的正负零下溢；统一矩阵检查全部flonum域和非空形状。不能套用一般精确除法的零除数assertion，也不能重组除数乘积改变舍入。

- `(fl/ fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-423d453b03f81cf8003d`。

单参fl/计算1.0除以该flonum，负零得到负无穷，结果仍为非精确实数。独立IEEE测试检查位模式与特殊类别，统一矩阵拒绝非flonum及空调用。源码显式单参倒数，不把它当恒等调用或整数倒数；IEEE无穷和NaN按浮点运算传播，不无条件转为条件异常。

- `(flabs fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-428afc155a257e8ea3f1`。

flabs只接受一个flonum并返回其绝对值，负零必须转正零，负无穷转正无穷，NaN仍为NaN类别。独立IEEE负零预期及统一域/arity矩阵核对公开合同。实现使用浮点abs而不是小于零时取反，否则负零比较不小于零会错误保留符号；不把整值浮点变为精确数。

- `(fldiv-and-mod fl1 fl2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-c643bd4bd0b79e899151`。

正常有限双参返回欧几里得商及非负余数两个flonum，计算先按输入浮点的精确二进制有理值分解，再将结果非精确化。小整数独立模型核对正负除数与返回次序，统一矩阵检查双参表示域。非有限或零除数走NaN政策而非一般精确除法的assertion；有限样本不表示所有舍入边界已穷举。

- `(fldiv fl1 fl2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-be70192e7cbec89942ca`。

fldiv选取欧几里得分解的商并返回flonum，余数定义决定负被除数不能直接向零截断。独立正负小整数模型核对商，零除数固定NaN预期，统一矩阵拒绝精确整数及错误arity。实现经numeric的精确有理分解保留实际输入值，不先做浮点x/y再floor以免中间舍入改变商。

- `(flmod fl1 fl2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-1f0aa78ce257906d737d`。

flmod选取满足0<=r<abs(y)的欧几里得余数并非精确化，负除数不改变余数非负性。独立小整数模型逐组合核对，零除数返回NaN，统一矩阵验证双参都是flonum。不能直接使用宿主百分号，因为其负被除数余数符号不同；特殊值行为与一般mod入口的断言政策分开。

- `(fldiv0-and-mod0 fl1 fl2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d7f28d0ac4e314508ec1`。

返回平衡分解的商和余数两个flonum，有限输入按精确二进制有理值决定半开余数区间，恰半余数移到负半区。独立正负模型验证值束顺序及数值，统一矩阵验证双参域和arity。特殊零除数及非有限输入产生NaN结果政策，不把它当fixnum溢出；未从小整数样本推断全binary64误差证明。

- `(fldiv0 fl1 fl2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3653625f3cf18ecc6725`。

fldiv0返回平衡余数分解的商，恰半边界按负半余数规则调整而非ties-to-even。独立模型遍历正负有限小整数并与双值入口的首结果比较，零除数NaN另核对；调用矩阵拒绝精确数及缺参多参。结果是flonum表示，不能转成fixnum并引入61位范围限制。

- `(flmod0 fl1 fl2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-0d3a65d5cb5e368f8550`。

flmod0返回[-abs(y)/2,abs(y)/2)内的平衡余数，先进行精确二进制有理分解再返回近似。独立模型核对负值、负除数和恰半边界，零除数为NaN，统一矩阵检查双参域。不能用IEEE remainder的ties-to-even商替代，也不使用总为非负的flmod结果。

- `(flnumerator fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e386c579a18a2147c772`。

有限非零flonum按其实际二进制有理值约分后返回分子的近似值，0.75得到3.0；正负零保留原符号，无穷及NaN返回原类别。直接IEEE预期核对负零、负无穷和NaN，统一矩阵检查表示域与单参。不能从显示十进制文本推导分子，也不能套用一般numerator拒绝非有限值的政策。

- `(fldenominator fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-6ce9ff8b1ac69ae5239f`。

有限非零输入约分后的正分母转换为flonum，0.75得到4.0；两种零及无穷的分母为1.0，NaN返回NaN。独立IEEE预期核对这些特殊类别，矩阵拒绝非flonum及错误arity。实际分母可能超过浮点有限范围，转换遵循近似数政策，不以原十进制小数位数或固定2^52当分母。

- `(flfloor fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-8efe3b6f4abc1f44a5db`。

flfloor返回不大于输入的最大整值flonum，负3.5得到负4.0，负零保持符号，无穷和NaN保持其类别。独立位预期检查特殊值及舍入方向，统一矩阵验证单参flonum域。源码转发numeric的浮点floor，不转成机器整数而截断范围，也不把结果标记为精确整数。

- `(flceiling fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-71609d24165116d8d44c`。

flceiling返回不小于输入的最小整值flonum，负3.5得到负3.0，负零、无穷及NaN分别保持符号或类别。独立IEEE预期核对结果，统一矩阵拒绝精确数与错误arity。实现使用浮点ceil而非加一再floor或机器整数强转，避免整值输入、多大数和特殊值出现错误。

- `(fltruncate fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-057eb496771932049c07`。

fltruncate向零取整，负3.5得到负3.0，返回flonum并保留负零；无穷和NaN按对应类别传播。独立按位预期核对这些情况，统一矩阵检查表示域与单参。不能使用向负无穷的floor替代，也不强转i64后再转回浮点，否则大整值和特殊值会被饱和或改变。

- `(flround fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-294534dd03b3ea080690`。

flround取最近整值，恰半选择偶数，2.5与3.5分别为2.0和4.0，负值对称，负0.25得到负零。独立IEEE位预期核对半值与零符号并检查无穷和NaN类别，统一矩阵覆盖域及arity。源码使用libm::rint，不使用Rust默认远离零的round，也不读取宿主可变舍入模式。

- `(flexp fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-09056eb5c04ce0d3aaba`。

flexp严格单参flonum，通过no_std的libm::exp返回指数近似，零指数为1.0，溢出和下溢按浮点类别处理。独立基本恒等式与统一域/arity矩阵核对公开合同；较早九函数逐位专项属于限定样本，不构成全部输入正确舍入证明。该专用入口不自动接受精确零，也不生成复数结果。

- `(fllog fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-485f4648a54228f20c5f`。

单参fllog返回自然对数近似，1.0为正零，0.0为负无穷，负实数为NaN而非一般log的复数主值。独立特殊值和恒等式预期核对分支，矩阵检查flonum表示域及最大双参形状。实现调用libm::log，不由打印文本重读求近似；有限专项不说明全部二进制输入均正确舍入。

- `(fllog fl1 fl2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-1add5ba95555dc01c628`。

双参fllog按log(x)/log(base)计算，4.0以2.0为底得到2.0，两个实参都必须为flonum。独立可选参数正例及统一矩阵检查参数数和两位置域；特殊底数由IEEE除法产生相应无穷或NaN，不套用精确数零除政策。公式存在两次对数舍入及一次除法，不能据此宣称数学精确值或全域正确舍入。

- `(flsin fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-d9a086b77352f005c0a2`。

flsin使用固定fdlibm求值顺序与参数规约，单参flonum，保留负零，巨大参数走宽规约而非直接求多项式。独立符号零正例及统一域/arity矩阵核对入口；专用扩大样本逐位匹配StrictMath，NaN只按类别。普通sin已由用户批准的独立数学补丁使用StrictMath并另有扩大样本和共享程序证据，不把专用测试通过本身当成普通入口证明。

- `(flcos fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-c7ea2c8acf0b3a3f2aa4`。

flcos单参flonum并使用移植fdlibm余弦内核及大参数规约，零得到1.0。公开入口固定两个巨大binary64反例及正负对称位预期，矩阵检查域和arity，专用扩大样本与StrictMath比较通过。普通cos的Math内建差异由独立确定性参考修订解决并有另外的8218输入及共享差分证据，旧失败保留；不将本条复审当全域逐位证明。

- `(fltan fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-fee22547f16a4918120d`。

fltan严格单参flonum，调用libm::tan并保留负零，非有限输入按浮点函数的NaN类别处理。独立符号零正例与统一调用矩阵核对入口，早期逐位样本只覆盖明确列出的输入。不能以sin/cos之比替代内核而改变舍入与极点附近行为，也不接受精确整数作为专用表示域。

- `(flasin fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3962e7cbc1f2d827ff3e`。

flasin返回实反正弦近似，负零保留符号，2.0等超出实定义域的flonum返回NaN，不能构造一般asin的复数主值。独立特殊值预期核对这一区别，矩阵拒绝精确数等非flonum及错误arity。实现调用libm::asin；样本差分不等同所有端点邻域、次正规数和NaN载荷的完整证明。

- `(flacos fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-cca2d554cf838d9e5636`。

flacos返回实反余弦近似，1.0得到正零，负1.0近似pi，2.0为NaN。独立特殊值及pi误差界正例核对结果，矩阵验证单参flonum域；该pi断言使用显式误差界，不冒称逐位oracle。源码调用libm::acos，不通过pi/2减asin重组以免引入不同舍入，也不返回复数。

- `(flatan fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e5a368d0d5425438df0e`。

单参flatan计算实反正切近似，负零保留，严格要求flonum表示。符号零独立位预期及统一域/arity矩阵核对入口，源码调用libm::atan。双参象限形式另有声明，不得把单参隐式补第二参数为零；较早有限样本的位比较不证明全部binary64的最优舍入。

- `(flatan fl1 fl2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-c6ad6228b8eaaa8483cf`。

双参flatan按atan2(y,x)顺序计算象限角，1.0与0.0得到pi/2近似，两个参数均必须原为flonum。独立角度误差界正例核对顺序，调用矩阵逐位置拒绝非法表示及过多参数。实现调用libm::atan2，不先做y/x避免零除、溢出和象限信息丢失；符号零和非有限值遵循浮点内核政策。

- `(flsqrt fl) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e343e4e7b7b327df3606`。

flsqrt返回浮点平方根，负零保留，负1.0返回NaN而非复数。独立IEEE特殊值及统一矩阵核对单参flonum域；源码直接调用libm::sqrt，不用一般sqrt的精确完全平方检测或复数分支。非精确结果与精确数数学相等时也不改变表示类别，有限样本不扩大为所有输入的正确舍入证明。

- `(flexpt fl1 fl2) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-897a7ca4ef555022c3d5`。

flexpt严格接受两个flonum并调用libm::pow，2.0的3.0次与负3.0次分别为8.0和0.125，负底数非整数指数为NaN。独立基本值和实定义域特殊值预期核对结果，统一矩阵检查两位置域及arity。专用入口不返回精确数或一般expt的复数主值，不把有限样本当所有指数范围的一致性证明。

- `&no-infinities condition type`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-ff742643e733878d1d11`。

此无字段标准类型继承&implementation-restriction，用于不能表示无穷的实现报告限制，本实现可表示binary64无穷但仍导出类型。独立父链矩阵验证restriction/violation/serious祖先及no-nans兄弟区分。没有把该类型自有字段扩展为obj；规范标题签名与后续无字段定义矛盾在对应构造器审查明确保留。

- `(make-no-infinities-violation obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-632fef71f564205baf48`。

冻结规范标题含obj，但官方同节define-condition-type示例没有字段，SN义务也明确记录此排版矛盾。按字段定义及JVM实现采用零参构造，保留原签名不伪改冻结来源。层级模型和公开flonum测试实际执行零参并识别其restriction祖先；arity反例明确拒绝一参。此处是有说明的规范解释，不宣称标题中的obj已作为运行时参数支持。

- `(no-infinities-violation? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-5aa189db607f65495780`。

单参谓词检查no-infinities类型及其子类分量，不能因为对象是无限flonum就返回真：输入必须是相应条件对象。层级模型与公开flonum正例验证构造值和祖先关系，descriptor域枚举确认普通数字等非条件返回假，零/双参拒绝。此谓词不探测平台是否支持无穷，也不会为传入+inf.0自动建立限制条件。

- `&no-nans condition type`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-cfde2a74422c6956af6e`。

&no-nans无字段、直接继承&implementation-restriction，与no-infinities为兄弟类型。本实现可表示NaN仍需提供标准条件描述符，独立矩阵核对restriction祖先及两个兄弟的区别。条件类型不是NaN数值表示，不能通过浮点is_nan判断代替记录类型；官方构造器标题的obj排版矛盾在对应记录中单独解释。

- `(make-no-nans-violation obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-79ebf65afadee089411f`。

官方标题签名写obj，后面的define-condition-type却没有自有字段；保留冻结签名并按定义代码及JVM采用零参构造，与SN义务的既有解释一致。层级模型和flonum公开测试实际零参执行成功，构造器反例拒绝一参。没有伪造额外字段或修改原规范快照，这一解释限制需保留在人类可读文档而非隐藏为测试迁移细节。

- `(no-nans-violation? obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-bb308ee9af9e90a0e63c`。

一参识别no-nans条件分量，不把NaN数字本身识别成条件，也不把任何implementation-restriction都判真。独立父链矩阵与公开flonum正例核对精确类型和祖先，descriptor测试对各种非条件对象返回假并检查错误arity。类型构造和平台浮点表示能力相互独立，已有binary64 NaN支持不应导致此标准谓词缺失。

- `(fixnum->flonum fx) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-745e9ee9e914ae695c82`。

先要求精确整数且在-2^60至2^60-1范围，再按统一数值转换产生flonum；该范围超出binary64连续整数区间时允许标准规定的舍入。3.0虽为整值flonum仍不是fixnum，2^100虽为精确整数仍越界，两者都拒绝。直接正例3得到3.0，完整调用表补足两端及arity与错误操作数，语义不随宿主32/64位指针宽度变化。

- `(bitwise-not ei) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-a16b59738373ce914b81`。

按无限二进制补码逐位取反，负数无需限定机器字宽，返回精确整数。Rust BigInt的not与JVM BigInteger.not一致；160组257位带符号样本由512位独立布尔模型核对。单参数arity以及布尔、非精确整数、分数、复数等错误域另由全部十七入口逐位置测试核对，结果仍受公开精确数资源预算约束。

- `(bitwise-and ei1 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-f7ba2b4ae115e9a13a88`。

对任意多个精确整数计算无限补码按位与，零参数恒等元为-1。Rust逐项验证整数域后从-1折叠，JVM以相同恒等元调用BigInteger.and。160组带正负号的大整数由独立布尔真值模型核对，另直接验证零参数；错误对象放在每个参数位置均须产生可捕获assertion而非静默转换为非精确数。

- `(bitwise-ior ei1 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-0121615a30ddff5e37c1`。

无限补码按位或接受零个或多个精确整数，零参数返回精确0，负数保留无限高位1。Rust的BigInt或折叠与JVM BigInteger.or对应；160组257位带符号样本用独立512位真值表模型核对，零参数恒等元单独验证。变参的各位置错误域测试覆盖布尔、1.0、1/2及复数，不把可表示的非精确整数当作精确整数。

- `(bitwise-xor ei1 ...) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-e90a3e234d676d374307`。

无限补码按位异或从精确0折叠全部精确整数，因此零参数为0且负数符号由无限高位异或决定。Rust BigInt和JVM BigInteger的符号规则相同，带符号大整数独立布尔模型及零参数正例已实际执行。全部变参位置分别传入布尔、非精确整数、分数和非实复数，确认不能借助数值强转绕过精确整数域。

- `(bitwise-if ei1 ei2 ei3) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-3d4160f56ae2fcba25e2`。

逐位以第一个整数作选择掩码，掩码为1取第二整数的对应位，为0取第三整数，使用(a&b)|(!a&c)保持无限补码语义。三参数257位正负混合样本与独立布尔选择模型比较，JVM表达式结构一致；少参、多参及三个位置的非精确数、分数、复数、布尔分别拒绝，结果保持精确整数。

- `(bitwise-bit-count ei) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-c32ee07462fe2a277aa0`。

非负整数返回1位数量；负整数返回其补数1位数量的-1减值，因此-1返回-1而不是有限机器字的全1数量。Rust对负数先not再统计u32位段，与JVM的-1-BigInteger.bitCount对应。400组含0、不同位宽和负数由文本补码模型核对，arity及精确整数域另逐项拒绝，不能把负数绝对值的popcount直接作为结果。

- `(bitwise-length ei) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-951a9fa348817d889dea`。

返回表达补码中区别于无限符号扩展部分的位长；0与-1都为0，负数取补后计算位长。Rust bit_length与JVM BigInteger.bitLength匹配，400组文本二进制模型覆盖符号与1至257位宽。单参数与精确整数域严格验证，不使用宿主usize位宽截断数学输入；实现最终受精确数存储预算而非固定整数宽度约束。

- `(bitwise-first-bit-set ei) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-518111cd0f42fb134987`。

精确0返回-1，其余整数返回从最低有效位开始第一个1的位置，负数仍依无限补码解释。Rust trailing_zeros与JVM getLowestSetBit相应；400个带符号文本模型样本通过逐位查找独立预期，不把负号位本身算作最低1。少多参数和非精确、分数、复数、非数对象分别产生assertion，数学结果为精确非负整数或-1。

- `(bitwise-bit-set? ei1 ei2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-68aa9b973ea55305f848`。

索引必须是非负精确整数，但查询无限符号扩展不要求索引能转成机器整数。Rust high_bits先将任意大索引与已存位长比较，再返回负数的1或非负数的0；JVM执行相同分类。65537、2^100、2^4096及正负输入专门核对，700组常规位数组也验证；负索引及任一操作数错误域均拒绝，不能误报资源不足。

- `(bitwise-copy-bit ei1 ei2 ei3) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-79cc067e777aa7037ffe`。

非负索引选择整数一位，第三参数必须是精确0或1；先验证全部操作数，若目标位已相同可直接返回原整数，否则才按精确数预算构造结果。Rust先查无限符号扩展并使用bounded_index，JVM以同样的no-op分支避免无意义大分配。700组独立位数组覆盖清位和置位，另核对负索引、非法位值、错误类型和arity，超限不等同参数域错误。

- `(bitwise-bit-field ei1 ei2 ei3) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-91f85086287fdead59a4`。

从非负start含端到end不含端抽取位域，要求start<=end并将结果右对齐为非负精确整数；空域返回0但仍须验证整数对象和范围。Rust分为high_bits及low_bits，JVM采用相同无限符号扩展和有效结果分类。700组独立位数组验证正负输入与空域，逆序、负索引、非数和非精确操作数的反例覆盖拒绝路径；大结果仍受公开数值预算限制。

- `(bitwise-copy-bit-field ei1 ei2 ei3 ei4) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-dafabed9d83993074884`。

以第四整数最低end-start位替换第一整数的[start,end)位域，域外位保持不变，源整数为负时仍使用无限补码。Rust通过原域与源异或得到changed后只改实际差异，JVM同样避免无变化大索引分配。700组独立逐位copy模型通过；空域也验证第四参数，反向范围、负索引、错误类型与四参数arity反例独立执行，不因结果未变跳过参数验证。

- `(bitwise-arithmetic-shift ei1 ei2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b3be0f6e5588e70a416d`。

正移位数左移，负移位数以符号扩展右移；非精确整数不被接受。Rust在右移量达到有效位长时直接返回0或-1，零输入也先作常量分类，与JVM一致；非零左移结果才进入65536及number_bits资源限制。五个有符号输入与-20至20移位由宿主独立整数模型核对，十七入口的arity和逐操作数精确域反例也实际执行。

- `(bitwise-arithmetic-shift-left ei1 ei2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d9993f3017db50316906`。

等价于非负移位量的算术左移，移位数必须是非负精确整数；即使被移数为0也先检查移位参数类型与符号。Rust与JVM均在合法零输入时返回0，其他输入按结果位长预算分配，超预算是实现限制。该入口的原JUnit等价移植与全部十七入口参数域测试已纳入完整迁移；专门负移位反例通过，不能将此过程误实现成接受负数的通用shift别名。

- `(bitwise-arithmetic-shift-right ei1 ei2) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-16999462d4395cabb25a`。

以非负精确移位量执行符号扩展右移，负数高位补1；超大合法移位量达到有效位长时数学结果直接为0或-1，不需要先转换为usize。Rust与JVM先执行常量结果分类，再进入实际位移；原模型测试及迁移已覆盖大移位结果。负移位数、布尔、非精确整数、分数和复数在逐参数反例中拒绝，保持它与通用有符号shift的域差别。

- `(bitwise-rotate-bit-field ei1 ei2 ei3 ei4) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-92c6cb540d057d19f30f`。

将[start,end)中的位向高位循环移动非负count，实际移动量为count模域宽，域外保持原值。空域也检查count类型与非负性；Rust与JVM在零宽、全零全一和整周旋转时先返回原值。700组独立位数组按各位新位置计算预期，另明确拒绝负count、非精确count、逆序或负范围，验证不因零宽分支漏掉参数错误，结果大小仍受存储预算约束。

- `(bitwise-reverse-bit-field ei1 ei2 ei3) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-6f88e07977b0b9461605`。

只反转[start,end)内的位顺序，域外值不变，非负且有序的空范围合法。Rust逐位反转时计工作量并在copy_field阶段合回原数，JVM对应循环也检查运行时取消。700组独立数组反转模型核对正负数、空宽与各种起止范围；错误精确域、逆序和负索引均在反例中验证。本项有限样本不裁定所有大整数运算已达到硬实时或全域OOM可恢复。


## r6rs-lib-Z-H-13.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-13.html)

- `(make-variable-transformer proc) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9f2139f8ed7b0a13d453`。

构造器严格接受一个过程并保存为VariableTransformer对象，编译transformer RHS时拆出过程并设置variable标记，read/operator/set!由原输入语法分别调用；对象本身保持不透明。正例执行三种宏用法并检查表示，反例矩阵核对两侧arity及非过程域，不能把普通过程直接视作赋值宏。

- `(syntax-case <expression> (<literal> ...) <syntax-case clause> ...) syntax`：正例方法关联4，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-8d766e5b0fa672d0dd20`。

输入存入一次let绑定，按源顺序尝试pattern和可选fender，fender仅#f继续下条；captures保留syntax context和重复维度。literal必须合法标识符，模式变量同键不可重复，变量只能用于syntax模板且可被普通词法绑定遮蔽。点尾/vector/空重复/常量及输入一次、fender两次正例对照；无匹配通过syntax-violation保留原input身份，非法模式和模板在运行前拒绝。

- `_ auxiliary syntax`：正例方法关联14，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-aec5fe96d26f6b37a56c`。

下划线在模式中为不建立绑定的通配符，重复出现合法并可置于省略号前；识别辅助绑定而非任意显示同名符号。(_ ...)正例接受任意数量输入，literal列表中的_和独立表达式/application反例拒绝。通配符不进入captures或模板维度表，不能通过其名字读取最近一次匹配值。

- `... auxiliary syntax`：正例方法关联14，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-ceb7aafe27cf8626b7db`。

省略号控制前项重复和模板维度，保留零长嵌套维度，支持后缀及点尾匹配，列表(... template)可转义以生成其他宏。正例比较嵌套结果、flatten和转义，反例拒绝缺重复变量、过深维度、并行长度不等、literal列表及独立表达式。先前向量误接受转义已限定列表并由当前候选回归，不把向量首项...解释成列表转义。

- `(syntax <template>) syntax`：正例方法关联4，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-26c1ead36f1efad97fee`。

syntax编译模板计划，替换有上下文的模式变量，常量片段保持包装语法对象；每层重复须有控制变量且输入长度一致，列表转义内的省略号按普通标识符输出。模板语法在变换器编译期校验，所以未调用的宏仍拒绝非法结构。新增三路径正反例核对合法转义向量和非法向量首省略号，实际语法对象包装规则与同VM异常恢复分别保留验证。

- `(identifier? obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b126ca2d24f6f2366e58`。

总谓词只对Object::Syntax包裹的Datum::Identifier为真，raw symbol、包装列表/数值等返回假而不抛类型错误；仅参数个数不正确时抛arity。两组迁移检查标识符真值和普通对象假值，公开矩阵另外验证零参和多参拒绝，不将reader符号与词法语法对象混为一类。

- `(bound-identifier=? id1 id2) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-ba3b3fb3d61fe3cb6aa6`。

bound比较名字及内部mark/key/input上下文，不直接采用变量最终槽身份；保留同原始input的反标记可跨应用相等。修复后的fresh temporary与用户同显示名仍不相等，datum->syntax同名往返保留身份。正例覆盖词法替换与mark区别、保留输入和生成身份，反例矩阵要求两参数都是标识符并核对arity。

- `(free-identifier=? id1 id2) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9121988d0cdad7cfb145`。

free比较realm.resolve_identifier的绑定身份，局部运行槽还要求同展开epoch，定义区域引用在后续绑定建立后仍正确解析。普通同名未绑定可以相等，fresh temporary使用独立Unbound身份而不与用户拼写碰撞。测试核对同绑定别名、遮蔽和生成上下文，错误域和参数数量通过公开矩阵验证。

- `(syntax->datum syntax-object) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d484b0921ed5ad1d4ca9`。

strip递归移除Syntax和Identifier上下文，把identifier转换显示symbol，并遍历列表、点尾、vector和嵌入语法对象。普通叶值直接保留，输出保留Unicode及聚合结构；active集合拒绝循环，depth与计费受实现预算。正例验证具体datum结构，arity矩阵核对严格单参；循环错误另由原SyntaxObject迁移覆盖。

- `(datum->syntax template-id datum) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-ee3db47ba37fbc24ed78`。

template必须标识符，普通datum递归采用模板Context，嵌入syntax对象原身份保留；同名datum直接克隆模板Identifier，确保fresh identity和词法引用往返不丢失。异名沿用相同mark上下文并解析对应名字，允许显式捕获。结构、嵌入对象、捕获和同名往返正例及非法模板/arity反例共同核对。

- `(generate-temporaries l) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-a6a9406fd01325430f86`。

proper list与list-structured syntax都按元素数量生成标识符，内容不参与名称选择，空输入为空列表。VM owner和单调计数隔离key与Unbound身份，保证彼此及用户同名标识符不同；显示名不是身份。迁移和直接单元覆盖跨调用、多长度、上下文往返和宏一次求值，公开矩阵拒绝非列表/点尾及错误arity。

- `(with-syntax ((<pattern> <expression>) ...) <body>) syntax`：正例方法关联1，反例方法关联3；已逐项复审，限记录范围。ID：`declaration-6a85df3272d3c3db6851`。

每绑定恰pattern和expression，先在外层上下文计算全部inputs，合成list一次syntax-case匹配，故绑定并行而非逐项let*。body放在局部let中支持内部定义；正例核对两个pattern、数字输入和内外同名捕获各自结果。重复pattern变量静态拒绝，不同绑定重复维度在共同模板展开时长度不等抛syntax，未将新捕获泄漏到其他初始化表达式。

- `(quasisyntax <template>) syntax`：正例方法关联2，反例方法关联10；已逐项复审，限记录范围。ID：`declaration-0781bf859a0363e4896c`。

单模板入口以level=1遍历，普通结构复用卫生syntax模板；嵌套quasisyntax增深，unsyntax减深，仅对应层执行表达式，列表/vector元素使用受控splice。正例覆盖列表、vector、点尾、多个unsyntax表达式、零拼接及双层嵌套。反例拒绝顶层错误拼接位置和错误marker形状；遍历另受syntax_depth及工作预算限制，不把资源终止伪装为标准syntax错误。

- `unsyntax auxiliary syntax`：正例方法关联14，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-cee10b9275d87363e02b`。

unsyntax在对应quasisyntax深度把表达式值嵌入，单值位置要求一个表达式，元素位置可提供多个表达式并保持顺序；点尾也支持单表达式。双层正例区分未激活的x与激活后的name，直接#,...及裸辅助在quasisyntax外静态拒绝。识别以绑定和层数为准，不能遍历到任何同名列表就执行。

- `unsyntax-splicing auxiliary syntax`：正例方法关联14，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-e879909b0dc063cb50ca`。

在列表或vector元素位置将各表达式产生的正规列表逐元素拼入，零表达式为空拼接；与unsyntax直接嵌入整个值不同。正例同一cs在列表和vector均生成c/d两个元素并检查零拼接，反例拒绝模板根直接拼接及quasisyntax外使用。嵌套层数沿共享marker路径处理，最终syntax-splice校验列表形状并保留每元素语法上下文。

- `(syntax-violation who message form) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-320728d2c09717407eef`。

三参创建非继续&syntax及&message，form保留原值、subform缺省#f。who为#f可从form的首个identifier推断名字，无法推断时不构造&who；显式symbol/string保持原who。正例检查字段和对象身份，反例验证who/message域与三至四参数边界，条件通过当前语言handler传播。

- `(syntax-violation who message form subform) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-fbf7203d7d4711b058de`。

四参沿用同一条件路径但subform使用第四个原对象，既不syntax->datum转换也不复制，条件字段可通过eq?观察原身份。who为#f的推断规则与三参一致，message必须string；正例同时检查form/subform及who，错误域与arity由公开矩阵验证，不把subform省略与显式#f区分成不同条件类型。


## r6rs-lib-Z-H-14.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-14.html)

- `(make-eq-hashtable) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b2965dd093b349368023`。

无参case-lambda以#f内部hash及eq?过程创建独立可变空表；空表size为精确0，任意对象可以成为key，两个新分配对象不会仅因结构相同而合并。元数据及身份正例核对这些行为，超出可选单容量实参的调用为arity反例；内部实际使用线性查找，不宣称常数时间性能。

- `(make-eq-hashtable k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-19b3e99a826f7391d863`。

单容量形式使用相同身份等价规则，每次返回新的可变表，k=0也合法。bounded_length拒绝负值、非精确整数并对超出公开上限的正确域值报restriction；元数据正例与坏容量/arity反例已执行。k目前是验证后的容量提示，没有实际预留k槽，不能将本条理解为已证明目标内存或容量性能符合性。

- `(make-eqv-hashtable) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-68637eb7b00cc8967051`。

无参构造保存eqv?及内部hash标记，返回可变空表。eqv数值测试覆盖精确数与非精确数、负零和正零的既有区别，查询equivalence得到标准eqv?过程而hash查询为#f。元数据矩阵核对初始size，过多实参拒绝；未将Rust内部不计算身份hash的线性策略当成用户可依赖行为。

- `(make-eqv-hashtable k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-5a3d8924f4925a8ea5aa`。

单k分支先检查容量域再分配新表，不改变eqv?数值规则或初始可变性。元数据例实际使用17，坏域例包括1.0及负数，arity另核对；超上限正确整数遵循实现限制。与JVM相同，k仅作提示而未直接预分配，记录该存储政策，不将容量输入接受等同于MCU RAM验收。

- `(make-hashtable hash-function equiv) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-7487e69fc26b85358ccf`。

双过程形式在构造时只验证procedure并保存原对象，实际调用时检查hash单值非负精确整数及equiv单值真值。任意精度hash及符号真值正例保持key，非过程、坏hash及arity反例拒绝；查询仍返回原过程身份。调用方负责等价关系和hash一致性，不强制callback只运行一次。

- `(make-hashtable hash-function equiv k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-8d0128eff1f85c1bdb2f`。

三参分支把原hash/equiv及k交给%make-table，返回独立可变空表，查询过程身份不变。容量0正例、1/2及错误过程域反例对应已执行断言；可选容量不会执行用户hash。源码当前仅验证容量提示，未实现按k预留，且不同错误同时存在时检查次序是实现选择，不将其包装成规范规定。

- `(hashtable? hashtable) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-682576f801325d30e03c`。

谓词恰一参，通过堆对象类型识别Table并对其余任意Scheme对象返回#f，参数名hashtable在这里不产生类型前提。正例同时比较#f、空表、向量及新table得到三假一真；反例为缺参。不会尝试运行被检对象或依靠打印前缀判断类型，也不把普通非table输入误报assertion。

- `(hashtable-size hashtable) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-999081591ecd07cd2e8e`。

size借用table后以entries.len生成精确整数，计不同等价key的关联数，不计hash桶或插入次数。全碰撞模型在180步增删替换后独立核对数量，#f值也保留关联；非table及多参反例拒绝。元数据查询不clone整个表，内存和取消专项是附加证据，不能由长度结果推出全部分配路径已安全。

- `(hashtable-ref hashtable key default) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-4f44594f39854e5d8be9`。

ref恰三参，%table-find返回的index决定是否命中；已有值为#f仍返回#f，缺失直接返回default原对象。default过程身份测试同时证明不会当作thunk执行，碰撞模型核对全部17个key的查找结果；非table和缺default反例为assertion。允许任意key，具体域由用户hash/equiv实际调用决定。

- `(hashtable-set! hashtable key obj) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-186cefc4d31fdc09d579`。

set先按hash及equiv查找，再在可变性和revision一致时新增或替换关联；替换仅修改value并保留原key身份，碰撞异键不合并。180步关联模型和直接碰撞例验证size及内容，源表/副本不可变反例拒绝。返回值在规范中未指定，测试只判断后续效果，不要求打印某种哨兵值。

- `(hashtable-delete! hashtable key) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-ec591a98f4ccac93dd86`。

delete恰两参并检查可变table，匹配index才移除entry；不存在时集合和revision保持原样，不误删相同hash的其他key。直接碰撞例及独立模型比较删除后的成员和数量；不可变表即使key缺失也拒绝，缺key参数亦拒绝。冻结JVM兼容政策额外允许更新或等价回调内缺键删除不失效已有快照，真实写仍拒绝；新直接回归分别验证两种情况，不将该防御策略提升为标准对不纯回调的要求。

- `(hashtable-contains? hashtable key) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-b7cadf0a7fcb2c084ad4`。

contains?只由查找index是否-1生成布尔值，保存#f的entry仍属于集合，不将默认值或取出的value真假当成员判据。全碰撞180步模型核对所有17项真值，任意精度hash和非布尔equiv正例验证回调域；非table和少参反例拒绝。查询不写表，回调自身必须遵守官方纯性条件。

- `(hashtable-update! hashtable key proc default) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-867f7e5c9f9afe8c51f4`。

update以原值或default作为唯一实参调用proc，取得单值后才写回；缺失default若为过程仍是普通值。副作用计数和可继续异常例确认一次更新及动态处理器恢复；非procedure、不可变表和arity反例拒绝。逃逸前没有部分提交，callback写同表仍属违规，额外revision防御不变成规范要求的固定调用轨迹。

- `(hashtable-copy hashtable) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-798d629a4ad549a8866e`。

缺省mutable为假，复制entry容器形成独立不可变表，元素Value句柄和hash/equiv保持共享身份。测试清空原表而copy仍保留关联，修改共享vector仍可通过copy看到；八种copy写操作拒绝，过多参数亦拒绝。不可变性约束表的关联，不递归冻结所引用可变对象，也不共享可变容器本身。

- `(hashtable-copy hashtable mutable) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-41728b5fe654152a5378`。

第二参按Scheme真值而非布尔类型解释：#f产生不可变副本，#t及符号true产生可变副本。元数据矩阵实际验证这三种形式，浅共享例区分独立entry存储与共享元素；不可变变异及第三参反例拒绝。复制不运行用户hash/equiv，错误恢复和OOM属于单独资源审查，不能从本项行为推导。

- `(hashtable-clear! hashtable) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9cc8bb251aa1aee33185`。

单参clear先验证可变table，清空entry并提交新revision；所有关联删除后size为0，独立copy及已取得snapshot不被清空。元数据和snapshot正例检查这些结果，不可变表与过多参数反例拒绝。规范返回未指定值，本实现Unspecified不作为可移植程序可依赖的序列化内容，未承诺立即归还allocator全部容量。

- `(hashtable-clear! hashtable k) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f7eac8b902785aba6b41`。

可选k形式检查容量为受支持的非负精确整数，再清空并保持可变性；0形式正例、负容量及不可变表反例分别覆盖。k目前是验证的容量提示，源码不把底层Vec容量重设为近似k，这一实现政策已明确记录，不能宣称容量分配或回收性能验收完成。集合效果和未指定返回值与不带k形式一致。

- `(hashtable-keys hashtable) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-f4bb016adedc5369972e`。

keys返回包含所有key的新vector，元素是原key句柄而容器独立；规范不指定顺序。snapshot例先修改返回vector再清空原表，独立copy的集合和共享值保持正确；非table及缺参反例拒绝。测试按成员和对应关系比较，不把Vec的当前排列当可移植保证，也不通过打印顺序替代集合完整性验证。

- `(hashtable-entries hashtable) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-0a715fdb0d482c88a089`。

私有过程生成两个独立vector，Scheme层以values返回两个值，不能改成一个二元素列表。两个vector同一index严格对应key和value，正例用查表逐对验证并修改snapshot确认不别名表存储；错误table及多实参反例拒绝。顺序未指定，元素仍浅共享，整体OOM恢复不由本条有限snapshot测试证明。

- `(hashtable-equivalence-function hashtable) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-72e141fe65be7365b497`。

该查询借用table并直接返回保存的equivalence Value。eq/eqv构造器的结果分别eq?于标准eq?/eqv?，自定义表和copy保持用户原过程身份；六项元数据正例核对身份，非table与arity反例拒绝。查询不调用过程、不重新包装闭包，GC根由表保存，宿主线程及生命周期另按扩展合同验证。

- `(hashtable-hash-function hashtable) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-87bfa8effed27d6208ac`。

eq与eqv表返回#f，符合官方对内部hash不暴露的要求；自定义表返回原hash过程，copy也保持相同身份。元数据及任意精度hash场景以eq?核对，非table和缺参反例拒绝。不会将Rust线性表使用的常数内部hash泄漏为用户过程，也不执行用户代码来猜测函数或计算样例值。

- `(hashtable-mutable? hashtable) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-1fd6d4366e1ff246c27f`。

mutable?恰一table参数并返回保存的mutable布尔字段。六构造器和copy缺省/#f/#t/符号true矩阵分别验证新表可变及复制真值规则；非table和缺参反例拒绝。本属性只限制关联写操作，不判断key或value对象自身可变性；查询为只读借用，不能为检查可变性复制整个entries容器。

- `(equal-hash obj) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-dd4cb102fcd7f7fec432`。

equal-hash接受任意Scheme对象，以结构及当前内容生成非负精确整数，深度32展开使共享形状和双模拟环一致。循环与共享图正例分别核对equal?和hash相等，零参反例核对arity；不能为任意obj伪造类型错误反例。262144工作上限和资源错误仍适用，固定具体hash数值是JVM兼容政策而非标准要求。

- `(string-hash string) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-1f6238ae35866d7c9564`。

string-hash验证字符串后按当前内容生成非负精确整数，字符编码为UTF16单元只是与JVM数值结果对齐的内部选择。空串、普通字符、sharp-s/sigma和补充平面字符的string-copy正例核对相同内容同hash；符号输入及多参反例拒绝。字符串继续作为key时不得改变内容，不能保证变异key仍能按旧hash查到。

- `(string-ci-hash string) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9b12e7af7cbc59bfc2b2`。

string-ci-hash使用与string-ci=?一致的Unicode full fold后计算文本hash，不用仅ASCII lower或逐字符简单折叠替代。包含sharp-s/sigma及补充字符的正例比较原串和string-foldcase所得串hash，#f输入与零参反例拒绝。具体hash整数不由规范固定，fold过程及其工作内存上限属于独立Unicode和资源合同。

- `(symbol-hash symbol) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-d1f5509861a0e9f74fbe`。

symbol-hash仅接受Symbol，以名称内容生成非负精确整数，同名intern符号hash一致，不使用可漂移的宿主地址。四种字符串转符号的正例核对名称同值一致，字符串冒充symbol和零参反例拒绝。名称按UTF16累积是JVM兼容的具体政策，规范没有指定数值或要求不同符号hash绝不碰撞。


## r6rs-lib-Z-H-15.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-15.html)

- `(make-enumeration symbol-list) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-c1dcc3585f05bd7e213e`。

输入必须为正规符号列表，按首次出现顺序消除重复，并为每次调用创建独立全集存储身份，初始集合含全部成员。正例核对(c a c b a)的全集次序及空类型新鲜性；反例拒绝非符号、点尾和arity。BTreeSet仅用于判重，不改变输出排序；65536个不同符号的上限为公开实现限制，不能声称无界全集或全域分配失败恢复。

- `(enum-set-universe enum-set) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-687b0132d241b28cead8`。

返回输入枚举类型的完整全集而非当前成员快照：实现保留原universe Value，将对应成员位全部置真并建立新Enumeration。正例从空子集取得完整全集，空类型同样保留身份，投影结果仍能与目标类型运算；反例遍历少参、多参及非set。此处返回新集合是实现选择，标准依赖的是同类型及完整全集语义，不依赖新对象身份。

- `(enum-set-indexer enum-set) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-0a635b49fce24d4d0bf5`。

先检查一个枚举集合再返回单参数闭包，闭包从全集查找符号的精确零基位置，未选成员仍有下标，域外符号及任意非符号值返回#f。固定正例从仅含b的集合查询c/a/b下标及数值等域外值；反例检查工厂过程和生成闭包的arity。实现不能把member?要求symbol的域检查直接用于indexer，因为后者明确接受任意value。

- `(enum-set-constructor enum-set) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-2004ed1d445040345344`。

工厂检查枚举集合后返回单参数闭包，捕获整个类型全集；构造器按合法符号列表设成员位、容许重复，并以捕获类型创建子集。正例从空子集取得构造器后仍可构造其他全集成员，输出不按实参排列；反例覆盖域外符号、非符号、点尾及工厂/闭包arity。取消和资源错误保留原类别，不统一吞为坏列表assertion。

- `(enum-set->list enum-set) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-8192bda649998d207e94`。

实现按全集names与members对应位置遍历，只输出选中符号，列表次序由全集初次出现顺序决定，不由构造子集时的符号顺序决定。独立三符号64对子集模型核对所有运算后的成员与原输入不变，固定例明确(b c b)构造输出(c b)；反例检查arity及非集合。返回可变列表不赋予原枚举集合可变性，符号身份保持。

- `(enum-set-member? symbol enum-set) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-ffb35905737f9bfdb78e`。

第二参数必须枚举集合、第一参数必须符号；查询全集中位置后返回实际成员位，域外符号或全集内未选中符号均为#f。固定及独立模型覆盖选中、未选和域外名字；反例检查非符号、非set和错误arity。member?与indexer闭包的任意值域不同，不因两者共享查名字步骤而错误接受非符号作为标准参数。

- `(enum-set-subset? enum-set1 enum-set2) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-a564e95e379b4b9a0859`。

不要求两集合属于同一类型，必须同时满足左全集符号包含于右全集、左成员包含于右成员。源码明确先比较全集再比较成员；三符号域729种合法全集/子集组合以独立整数掩码核对，两边空成员但全集不包含时仍为假。非set及arity为assertion反例；不得使用同类型union的身份约束来收紧subset?域，也不能只比较已选成员。

- `(enum-set=? enum-set1 enum-set2) procedure`：正例方法关联3，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-799e7bf1cf15440744dc`。

比较全集符号集合相等及两个方向的成员包含，不比较全集存储身份或排列顺序。729组模型及不同空类型正例验证不同创建类型可以相等，同为空成员而全集不同则不相等；非set和arity另检查assertion。因此enum-set=?不能充当union等同类型校验，集合相等不等于枚举类型相同，空全集也保留该区别。

- `(enum-set-union enum-set1 enum-set2) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9ca0c22f5b8bc9f017a9`。

要求两个集合具有相同universe存储身份，再对等长成员位作逻辑或，返回同类型集合且不修改输入。独立三符号64对子集用x|y作预期并回读原输入；反例验证内容相同但分别创建的类型也必须拒绝，以及非set和arity。结果保留左全集身份，空结果或全集结果不重新构建新枚举类型，不用enum-set=?替代类型身份。

- `(enum-set-intersection enum-set1 enum-set2) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-ded4c453135fa78709a7`。

同类型检查通过后逐位作a&&b，建立新成员集合并保留原全集，不改变任一输入。64对子集模型以x&y独立预期核对，包含空集及全集，且运算后重新读取两输入；反例要求两个相同符号内容的新类型拒绝并检查非set、arity。跨类型按符号投影属于另一个公开过程，intersection不能静默放宽类型域来完成它。

- `(enum-set-difference enum-set1 enum-set2) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-bc484984da066a29abdf`。

difference按第一集合减第二集合，在同universe身份验证后计算a&&!b，返回类型仍为输入类型。独立64对子集以x&!y为预期同时检查参数方向及输入未变，包含完全重叠与空差集；反例覆盖相同名字不同类型、错误集合域和arity。默认代数分支只由内部已校验的公开操作名进入，不能把对称差误当有向差集。

- `(enum-set-complement enum-set) procedure`：正例方法关联3，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-318105ee326313a8c787`。

对输入类型全集内全部成员位取反，输出仍复用同一universe，不对所有可能符号求补。三符号模型对全部八子集使用7 xor x建立独立预期并确认来源不变；空全集补集仍空且保持类型。错误arity及非集合均通过反例；Vec<bool>长度由全集固定，结果不依赖机器整数位宽，因此该语义可移植到不同Rust目标表示。

- `(enum-set-projection enum-set1 enum-set2) procedure`：正例方法关联2，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-56346a14a2009b2330f1`。

投影保留来源中属于目标全集的符号，输出采用目标类型及次序，不受目标当前成员限制。实现遍历other_names并查询来源位，最后复用other_universe；729组独立模型验证x与目标全集求交并将结果与目标union核对类型。固定空目标子集仍投影得到(c a)，反例检查非set和arity；不误用目标成员或保留来源类型。

- `(define-enumeration <type-name> (<symbol> ...) <constructor-syntax>) syntax`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-bcea00ed08155bea4b10`。

定义两个卫生宏：类型名检查一个全集名字并返回符号，集合构造宏检查零个或多个成员并构造同类型子集；成员按名字识别不读取其词法值。编译器创建隐藏运行时全集绑定，独立局部执行产生新类型，导出宏保留定义库全集。正例覆盖局部shadow与跨库重命名，反例在死分支及未调用lambda也拒绝坏成员、点尾或裸宏，不能延后到运行期。


## r6rs-lib-Z-H-17.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-17.html)

- `(eval expression environment) procedure`：正例方法关联5，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-9a80afdd753edadd968e`。

按官方R6RS库第16章逐句核对：两实参、显式环境、datum表达式、&syntax非法表达式与&assertion环境赋值分开，求值经同VM应用帧保留多值、异常及续延。正例覆盖空环境常量、导入过程、多值和跨eval续延；反例覆盖arity/环境类型、定义及畸形表达式、未调用代码赋值、循环datum与端口值。新文件审查确认未指定值也没有eval datum表示，已补九个嵌套/未执行位置拒绝及恢复回归，18组双CLI专项通过；正常宿主export不受影响。语义受公开结构/资源上限约束，未将有限程序集称为全部表达式证明。

- `(environment import-spec ...) procedure`：正例方法关联5，反例方法关联4；已逐项复审，限记录范围。ID：`declaration-03ed62cc6cf61ec12e65`。

官方environment接受零或多个表示import-spec的datum，返回对应不可变绑定环境。实现复用compile_environment和库初始化图；空环境、only/rename导入、一次初始化及库cell共享均有迁移正例；非法规格、未知库、程序私有绑定不可见与导入赋值拒绝为反例。不可变针对变量绑定，不禁止导入对象内容修改或库过程更新私有状态；宏和依赖完整语法另受库专项审查。


## r6rs-lib-Z-H-18.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-18.html)

- `(set-car! pair obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-07e2475a96b1d19c7d71`。

逐句核对R6RS可变对库：set-car!要求两个参数及可变pair，将新值存到原存储位置的car字段，保留cdr与对象身份。实现以相同slot replace而非创建新pair，别名正例及report环境调用均读取到修改后的car；19组反例包含非pair、少参及常量pair。不可变拒绝属于标准should建议，本实现明确采纳；返回Unspecified，不把该具体值当标准承诺。

- `(set-cdr! pair obj) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-59a1973b790b52656b4e`。

R6RS可变对库规定存储obj到cdr字段，obj不限于列表。实现先校验arity及pair可变位，只替换同slot的cdr并保持car，因此可建立点尾及循环结构。正例覆盖别名观测非列表尾和两个不同周期结构的官方equal?示例；反例覆盖空表、过多参数和常量pair。循环不被修改入口误作非法列表，返回值遵循未指定规则；资源失败不视为标准参数错误。


## r6rs-lib-Z-H-19.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-19.html)

- `(string-set! string k char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-4bda6ef2656f74a62782`。

按可变字符串库核对三参数、字符串/精确合法索引/字符域及原对象修改：Vec<char>以Unicode标量计位，index由Number::as_index验证精确性和边界，replace保留slot身份。正例用补充平面字符替换并核对长度不变、copy及substring不共享字符槽；负例覆盖负值、等于长度、0.0、巨大精确索引、非字符、错误arity及不可变文字。拒绝不可变对象是实现采纳的should建议，替换前临时克隆和全域OOM仍另行验收。

- `(string-fill! string char) procedure`：正例方法关联1，反例方法关联1；已逐项复审，限记录范围。ID：`declaration-a2dea24e2d6cc383c3ec`。

官方要求用char替换字符串每个元素且返回值未指定。实现恰两参数，先确认可变字符串及字符，然后对全部标量逐项计费并赋值，最后提交原slot；正例覆盖空字符串无元素可改、三个ASCII位置填入补充平面字符及前缀导入。负例覆盖非字符串、非字符、少参、多参和不可变文字。收费和取消保留实现资源策略，不将循环收费当成可暂停承诺，也不额外制造可变空串必须抛错的规则。


## r6rs-lib-Z-H-20.html

[规范原文](https://www.r6rs.org/final/html/r6rs-lib/r6rs-lib-Z-H-20.html)

- `(exact->inexact z) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-1f339d891b48d7f3c88f`。

R6RS兼容库把exact->inexact定义为inexact的同语义旧名，实现共用canonical及converted(false)，数值域包含复数两分量，不限于实数。正例用有理复数验证精确转非精确及幂等，已有非精确无穷保留相应数值；反例拒绝布尔及错误arity。别名对象身份由本实现额外合同核对，标准语义不要求应用依赖eq?身份；舍入、溢出及资源上限遵循当前数值表示政策。

- `(inexact->exact z) procedure`：正例方法关联1，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-2f78d9ffe3f845e5c91b`。

兼容旧名复用exact的绑定及converted(true)，对已有Exact直接保留数值，对有限浮点使用from_float恢复准确二进制有理值，对复数递归转换。3/2+5/4i往返及重复精确化正例比较数值、精确性和等价性；布尔和错误arity反例为assertion。非有限对象没有精确表示由共享转换路径拒绝；本条只裁定旧名与exact一致及列出的行为，不取代完整数值库义务复审。

- `(quotient n1 n2) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-64a9ac8bcbdeb46b3d2e`。

官方quotient接受两个整数对象及非零除数，返回n1/n2趋零的整数结果。实现用BigInt避免大精确输入先过double，输入包含非精确则最终恢复非精确整数；独立2240行模型覆盖所有符号及四种精确性组合，超大整数正例排除浮点捷径。负例分别验证零及-0.0、非整数、非有限、非数和arity，非精确超范围另用公开restriction政策，不把实现政策伪装成标准特定错误义务。

- `(remainder n1 n2) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-6a1d27821fb6d820fca1`。

remainder与趋零quotient配合满足n1=n2*q+r，非零余数符号随被除数；实现先检查两整数及非零除数，再用BigInt余数计算并按输入恢复精确性。2240行独立主机模型逐项核对数值及表示类型，大整数正例余22及非精确大边界余0.0补充；负例覆盖零除数、分数、NaN、无穷、布尔及arity。没有将modulo随除数的修正错误用于remainder。

- `(modulo n1 n2) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-9963e73c048a6ec13791`。

modulo结果非零时符号随除数，绝对值小于除数绝对值；实现对趋零余数在异号且非零时加除数，零结果不加。2240行独立i32预期覆盖正负被除数、除数和精确性，超大精确正例验证负输入的补余数。负例含零除数、非法数值域和arity；当混合非精确输入导致modulo结果无法用有限浮点表示时按公开restriction处理，保留该范围限制而不声称无限非精确整数支持。

- `(delay <expression>) syntax`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-e78383e8727373015587`。

官方R6RS兼容库单表达式delay产生promise并延后表达式；实现使用卫生的core lambda和私有promise构造器，保存词法绑定。正例核对未强制不抛异常、延迟副作用及多次force返回同一对象、局部shadow和prefix导入。负例核对空、多实参及点尾语法拒绝；兼容库不泄漏到rnrs复合库。多值效果按正文未指定，本实现单值策略单独公开，未列为标准义务。

- `(force promise) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-258507e0592ff7bdf267`。

官方force要求promise并缓存完成值。实现强制时经调用方动态上下文运行thunk，提交再次检查ready并保留已有结果；首次正常完成后释放thunk引用。正例验证一次副作用、缓存对象身份、递归首次完成、当前异常处理器及续延重入；反例验证普通procedure和数字不能冒充promise、arity错误以及第一次逃逸或异常不缓存并可重试。未把示例中的procedure表示当作必须的内部表示。

- `(null-environment n) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-5c168ee3416bf7b6c760`。

官方要求恰一实参且为精确整数5，环境仅含R5RS语法关键词，辅助=>/.../else/_与rnrs base相同。实现从当前库映射筛选完整26关键词，单元测试比较集合和绑定身份；运行正例覆盖lambda及letrec-syntax，反例确保过程未泄漏并拒绝错误版本、非精确5.0、错误类型和arity。#e5.0读取为精确5可接受；语法绑定与阶段有效性按各自合同核对。

- `(scheme-report-environment n) procedure`：正例方法关联2，反例方法关联2；已逐项复审，限记录范围。ID：`declaration-07135889eb5fe8e77c89`。

官方要求精确整数5并返回R5RS名字集合、五项明确省略过程除外；其中值及关键词应为当前R6RS对应绑定。实现从标准库合并后明确筛选过程、26关键词及2至4层组合car/cdr，测试分别检查完整关键词身份、兼容算术与delay、变更对象和cond=>/case；反例覆盖遗漏接口及其他R6RS新增名不导出、错误版本/arity、环境变量只读。该环境不引入宿主文件或能力授权。


