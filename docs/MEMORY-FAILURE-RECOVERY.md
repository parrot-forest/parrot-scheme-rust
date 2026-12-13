# 内存失败与恢复合同

## 记录类型错误的诊断分配

登记第 4097 个非生成式 UID 或创建第 129 层记录类型时，运行时返回 `restriction`。记录过程的参数个数错误返回 `arity`。如果此时连诊断文本也分配失败，错误仍保留分类，宿主可继续使用同一个 VM。两个配置均已用独立进程验证上述三种错误的单次和持续分配拒绝，随后在同一 VM 回收、求值并复验错误。[逐项验收](progress/evidence/jvm-record-05952c0-r01-record-errors-verified/report.json)

## 调用位置与恢复验证

同版 SDK 两配置的 MIR 调用索引及首批逐入口审查已落盘。旧版复数构造的三处分配各有两次终止反例；开发源码两配置各 9 项和 M7 交叉检查通过。合批归档另行验收。 [入口、状态和证据](ALLOCATION-INVENTORY.md)

## 数值原语的中间操作数数组

已发布 SDK 的四条操作数缓冲区路径共复现 8 次分配失败终止。开发源码在三条变长路径上分别核对三次扩容、单次及持续拒绝、同 VM 重试；三个二元商余入口改用栈数组。与数值暂停状态修复合批，std 3143 项、no_std 2610 项、1196 个双 VM 共享程序、Clippy 和 Cortex-M7 通过。 三条变长入口分别为 `primitives::call` 的算术分支、`numeric::call` 和 `integers::call`。每个操作数仍按从左至右转换，底层扩容失败返回 Resource；持续拒绝时错误消息可为空。

这些用例覆盖操作数容器本身。每个大整数的内部存储、复数装箱及后续内核运算另行核查。[发行版失败](evidence/numeric-operands-20261203-r01-before.json) · [合批证据](evidence/numeric-operands-20261203-r01-fixed.json)

## 数值原语保存暂停状态

已交付 SDK 在保存数值原语暂停状态的 288 字节分配被拒绝时终止。开发版改为可失败分配；两配置各 6 项通过，含单次和持续拒绝、旧绑定、GC 与同 VM 重试，Cortex-M7 交叉检查通过。此修复待合批和制包。 该入口位于 `crates/scheme/src/numeric.rs` 的 `run_work`。持续拒绝还会阻止错误消息的分配，此时保留 Resource 类别。数值操作数拷贝、大整数内部工作区仍待逐入口核查。[故障原件](evidence/numeric-work-oom-20261203-r01-before.json) · [恢复验证](evidence/numeric-work-oom-20261203-r01-fixed.json)

## Unicode 大小写转换

`string-upcase`、`string-downcase`、`string-titlecase` 和 `string-foldcase` 借用输入字符串，按 Unicode 展开后的字符数一次申请结果缓冲区。如果分配器拒绝申请，调用方可以观察到 `Resource`，原字符串和接收结果的 Scheme 绑定均可继续使用。解除故障后可在原 VM 内重新执行。显式资源预算仍按输入长度计费。

本批在 8209 个字符的输入上触发 32836 字节的分配拒绝。四种操作分别覆盖单次拒绝和持续拒绝，检查原绑定、GC 和重试后的长度及首尾码点。主机及 AArch64 用户态仿真均分别覆盖 `std` 和 `no_std`。旧实现的八个主机子进程均以 SIGABRT 退出。[修复前报告](evidence/unicode-case-allocation-20261203-r01-before.json) · [主机与 AArch64 复验](evidence/unicode-case-allocation-20261203-r01-verified.json)

## Unicode 合成结果

NFC 和 NFKC 按合成后的字符数为结果扩容。一个 Hangul 音节可分解成三个字符，再合成为一个音节；旧实现把分解工作区的容量带回结果，在能够容纳 1,024 个最终音节的受管堆上误报内存不足。同一输入现在能在该边界通过。两种构建配置还分别对分解工作区和合成结果增长注入分配失败，解除故障后用原输入在同一 VM 重试。[修复前复现](evidence/unicode-composition-storage-20261202-r01-before.json) · [边界与分配恢复](evidence/unicode-composition-storage-20261202-r01-focused.json)

## 输入端口与读取结果

在端口候选 `port-read-into-20261202-r01` 中，`open-bytevector-input-port` 从源字节向量一次构造端口自己的快照。`get-bytevector-n` 和 `get-string-n` 在提交读取位置前为结果预留容量。如果这次预留失败，VM 返回 `Resource`。测试拒绝 8,209 或 32,836 字节的请求，分别运行单次拒绝和从该次起持续拒绝两种情形。解除拒绝并执行 GC 后，原 VM 可重新打开输入或从原位置继续读取。旧版六个子进程全部以 SIGABRT 退出。[失败记录](evidence/port-buffer-recovery-20261202-r01-before.json) · [恢复记录](evidence/port-buffer-recovery-20261202-r01-focused.json)

`get-bytevector-n!` 和 `get-string-n!` 在检查类型、可变性、区间及输入内容后，直接写入目标区间。两个独立进程各使用 8,209 个元素的目标，从偏移 8,206 写入两个元素，同时让分配器拒绝与整个目标同尺寸的申请。修复后这类申请次数为零，返回数量为 2，端口位置为 2，前后相邻元素保留原值。测试覆盖默认和无默认特性两种配置。[故障原件](evidence/port-read-into-20261202-r01-before.json) · [原地读取专项](evidence/port-read-into-20261202-r01-focused.json)

## UTF 转换的结果缓冲区

`string->utf8`、`string->utf16`、`string->utf32` 和三个对应的解码过程会在 VM 中逐步构造结果。当结果缓冲区扩容失败时，调用返回 `Resource`。已完成的部分留在临时缓冲区，调用方的输入和用于接收结果的 Scheme 变量均保持原值。分配器恢复后，可以在同一 VM 中重试。

远端测试用 8,193 个字符构造输入，分别拒绝一次 8,192 字节的扩容，以及从该次扩容起持续拒绝分配。旧实现的 12 个子进程全部以 SIGABRT 退出。修复后，实验在标准配置和无默认特性配置各执行了 12 个场景，检查错误分类、目标变量、GC 后重试和完整结果。持续拒绝也可能使错误消息无法分配，此时仍可读取错误分类。具体覆盖的是转换结果缓冲区，其他分配路径和板级内存上限另行验收。[故障原件](evidence/utf-conversion-oom-20261202-r01-before.json) · [修复后的逐项结果](evidence/utf-conversion-oom-20261202-r01-candidate.json)

## 预留失败后的诊断

整数列表编码器和其他 55 处已审查的路径在内存预留失败后返回 `Resource`。诊断文本单独尝试分配。首次分配被拒绝而后续分配成功时，宿主仍可读取原消息；分配器持续拒绝时，消息可以为空，宿主应按错误类别处理。已审查的位置包括编译器工作区、执行栈、枚举、符号和宿主注册表。逐项位置和消息见[本批源码记录](progress/evidence/integer-field-oom-20261202-r01-regression/raw.json)。

两个字节向量解码入口直接读取输入。拒绝 8,206 字节的整块输入复制时，仍能完成 4,103 个字段的解码。两个反向编码入口需要申请结果缓冲；该申请失败时，结果绑定保留原值，解除限制后同一 VM 可以重试。另对枚举补集、符号转字符串、字符串转符号分别执行了单次拒绝和持续拒绝。在 x86_64 主机与 AArch64 QEMU 的两种构建配置下共保留 56 次子进程结果。其他已审查位置有完整回归和源码核对，独立故障注入的范围以[子进程记录](progress/evidence/integer-field-oom-20261202-r01-injection/raw.json)为准。

内存端口取值会先为结果分配空间。文本或二进制结果申请失败时，端口仍保留已写入的数据；重试成功后才清空。编译器首次创建宏槽、扩展私有槽表、复制共享槽表时也使用可失败的诊断构造。扩容失败保留原槽数及已有共享引用。两组路径在主机与 AArch64 QEMU 双配置共执行 40 次单次或持续分配拒绝。宏槽使用隔离构建中的观测入口，端口直接调用标准语言接口。[对应证据](progress/evidence/port-macro-reserve-20261202-r01-injection/raw.json)

## 宿主打印

`Vm::write_value` 先核对循环与对象访问次数，再生成文本。预检逐个访问向量元素，工作栈随嵌套深度增长。共享子图每次出现都参与计数，循环继续返回 `Assertion`。工作区或输出扩容失败时返回 `Resource`。连诊断文本也无法分配时仍保留错误分类。

宽布尔向量、42 层嵌套向量、循环向量、共享列表、Unicode 转义及宿主引用均经过单次和持续拒绝分配。每个位置都检查原句柄、GC 与同一 VM 的旧闭包。[分配故障报告](evidence/writer-recovery-20261202-r01-allocation.json)

普通及次正规 binary64 数的十进制打印在固定大小的栈缓冲区中计算舍入区间，再尝试为结果文本预留空间。每轮十进制搜索沿用原有的工作量、分配额度及取消检查。独立有理数模型同时核对文本和收费轮数，覆盖舍入边界和显式精度。

对 `0.1`、`1.2345678901234567`、最小正次正规数和最大有限数调用 `Vm::write_value` 时，旧版分别申请 6、100、271、1,186 次内存。拒绝第二次分配曾令这四种输入在单次和持续拒绝两种模式下终止进程。修复后分别申请 3、5、4、5 次。含两个有限非零分量的复数用例申请 7 次。x86_64 及 AArch64 仿真上的标准与无默认特性配置均逐个拒绝了上述申请，共覆盖 192 次故障。每次都返回 `Resource`，解除故障后，原对象能够重新打印，原 VM 中保活的闭包仍返回 42。[修复前记录](evidence/symbol-alignment-20261202-r01-float-before.json) · [分配故障与舍入对照](evidence/finite-decimal-20261202-r01-candidate.json)

## 宿主参数和结果句柄

`Vm::call_value` 从宿主句柄表读取参数。Rust 扩展接收已保活的参数句柄，返回句柄后由 VM 读取结果。
这三个位置在转换前为完整列表预留空间。分配失败向调用者返回 `Resource`，此前创建的有效句柄仍可在同一 VM 使用；
扩展返回其他 VM 所有的句柄仍是宿主错误。异步流登记与恢复共用这两个句柄转换方法。

公开 API 回归 `host_argument_and_result_buffers_recover_without_losing_handles` 为上述三个调用位置
分别注入单次拒绝和持续拒绝。测试在错误返回后显式 GC，调用此前保存的闭包，并检查原有参数句柄。
持续拒绝期间只要求保留错误分类，诊断文本也可能因分配失败而为空。

本文按失败发生的位置区分证据。`heap_bytes`是受管对象估算，累计资源账本是语言工作量合同，两者都不是进程物理内存硬上限。测试均在指定远端的项目私有环境执行，原始失败不会被后续通过报告替换。

## 已有受控恢复边界

受管对象数、估算字节及累计资源额度在提交前检查。超过额度返回不可被Scheme `guard`吞掉的`resource`；固定语言容量边界按冻结行为返回可捕获的`restriction`。分配器拒绝申请与这些逻辑额度是不同故障，必须分别注入。

### 文本操作的工作量和实际分配

`string->number` 直接借用字符切片，按块计量 UTF-8 长度扫描和编码，临时缓冲按实际编码字节数申请。对非数值文本，额度充足时返回 `#f`，额度不足时传播资源错误。专项使用 ASCII、中文和补充平面字符，分别检查输入缓冲和解析器自身的额度。[数值文本反例与复验](evidence/runtime-number-text-20261130-r01-candidate.json)

`substring` 只复制所选区间，`string-copy` 复制到新的可变结果。`string-append` 先核对参数类型、Unicode 长度上限与堆额度，再一次预留结果。字符串比较借用每个参数，保留后续参数的类型检查。公开入口以 50,297 个字符构造输入，在当前测试线程统计申请和扩容；取单字符与比较均只观测到构造原串时的那一次同尺寸分配。另用工作账本验证长复制和大量空参数都会耗费额度。[修复前报告](evidence/string-workspace-20261130-r01-before.json) · [同源修复报告](evidence/string-workspace-20261130-r01-merged.json)

这两组用例的验收范围是工作账本、可变性和指定尺寸的缓冲申请次数。进程级分配器拒绝、单次调度时延和真实目标内存峰值分别按 T04-04、T04-03、T05-04/T05-05 的退出条件验收。

### 定长容器的写入与复制

通过别名观察同一个字符串、向量或字节向量时，单元素写入立即可见。整数和 IEEE 字段写入先检查字节范围、数值和目标可变性，再按字节序原地写入。对同一字节向量使用 `bytevector-copy!` 时允许区间重叠，结果等同于先取出源区间再写入。写入所需工作额度不足时，原目标字节保持完整。分配探针用 50,297 字节的缓冲区比较了基线与字段写入、跨对象复制、自身重叠和空复制。两种配置均通过。[原地写入与资源测试](evidence/bytevector-fields-20261130-r01-merged.json) · [双 VM 全量差分](evidence/differential-bytevector-fields-20261130-r01.json)

### 容器构造与宿主导入的分配失败

`make-string`、`make-vector`、`make-bytevector` 在构造结果前预留完整缓冲。若分配器拒绝这次申请，VM 返回 `ErrorKind::Resource`。端侧宿主从 `Vm::import_value` 导入字符串、字节向量、向量和列表时，导入缓冲也使用可失败申请。宿主可在处理错误后对同一 VM 执行 GC，继续使用先前持有的根，并在资源恢复后重试导入。[构造器拒绝与恢复](evidence/container-allocation-20261130-r01-candidate.json) · [宿主导入拒绝与恢复](evidence/host-container-allocation-20261130-r01-merged.json)

测试在每个子进程拒绝一次真实申请。构造器重试使用原来的 50,297 个元素，宿主导入重试使用原来的 8,193 个元素并核对完整导出值。持续拒绝所有申请、目标设备复位和真实栈高水位的验收条件见本文件的无 OS 章节。

## 宿主容器边界当前候选

2026-11-26的`host-export-budget-20261126-r01-failed`固定六种宿主Datum导出在
普通求值、宏和eval乘工作量/分配乘std/no_std的72项缺口；探针直接检查原生回调中
export自身是否拒绝，后续打印失败不算通过。独立候选在活动执行中按节点、复制的
数字位宽、字符串存储上界和容器工作区先计费，再进行转换；列表和向量数组增长
使用try_reserve。隔离候选72/72通过后已合并，完整回归执行中，尚不裁定整项验收。

另一个独立失败`host-vector-budget-20261126-r01-failed`核对公开set_vector_ref的
真实分配：旧实现每次复制整张向量，三种容量乘std/no_std的计数六进程失败，持续
拒绝申请的另外六进程abort。独立候选通过私有Heap入口原位替换一个Value句柄，
存储、容量、逻辑与物理受管字节保持不变。新十二进程全部通过，每进程32次修改
均零申请；原别名、不可变先于下标检查、越界、外VM句柄及GC后恢复均核对。

另有既有宿主合同64项及永久回归std/no_std各8项通过。所有权父候选23工程已通过，
宿主候选已合并并重新完整验收中。结束执行后的export_value结果检查保留原
行为；活动导出计费不等于限制宿主在VM外任意申请，也不意味着BTree路径节点、
String、Box、错误构造和其他所有物理申请都可在持续系统OOM下恢复。

`Heap::alloc`先校验对象与累计额度，再以`try_reserve`预留槽数组和空闲索引容量，最后才计费、发布槽位及增加对象计数。槽数组预留成功而索引预留失败时，可以保留已取得的容量，但对象数、可见值和累计账本保持不变。原槽数组16384、65536、262144字节三个拒绝阈值已通过公开原生回调验证，不推导全部内存申请都可恢复。

## 清扫时空闲索引扩容

旧实现只在回收槽时`free.push`，大量对象同时失根会使清扫自身申请64KiB或128KiB，拒绝时进程abort。`gc-sweep-20261124-r02-failed`固定六场景中的四个失败：4096/8192/16384对象分别在观察与拒绝模式执行。首轮32768阈值同时拒绝既有标记工作区，另行保留，不只归因空闲索引。

现在新增槽之前就预留能记录全部槽的空闲索引容量，清扫仅追加已预留索引。正式修复批次`gc-sweep-20261124-r03`六项通过，窗口最大申请33024字节；根登记表修复后的`gc-sweep-20261124-r04`再次六项通过。原宿主根及列表保活、失根对象回收、同VM求值42和再导入均实际检查。该修改增加arena保留的索引容量，并未实现无分配GC。

`heap-bookkeeping-20261124-r03`及后续r04分别拒绝4096/8192/16384字节索引预留，准确核对`Managed heap slot bookkeeping allocation failed`，每次都验证累计账本不变、语言不能吞掉错误、原根保活和同VM恢复。容量选择是当前64位主机的实际布局，不是跨目标字宽通用常量。

## 宿主根登记表扩容

首轮索引探针在2048字节出现另一处abort。`heap-bookkeeping-20261124-r02-diagnostic`的原始栈指向`values::Roots::keep`、`RawVec::grow_one`及公开`NativeContext::import_reference`，确认根登记表的`Vec<Weak<Value>>`仍使用不可失败的增长路径。这是独立产品缺口，不能把它改写为空闲索引专项成功。

修复将所有内部根登记调用改为返回`Result<Root>`。登记前使用`try_reserve`，失败为`Host root registry allocation failed`。普通datum及宿主引用导入在转换、计费和发布对象之前预留一个根位置；随后登记不再次扩容。因此根登记表失败不产生半发布对象，也不收取本次受管分配费用。

结果导出、原生参数、异步端口保活、非继续异常及宿主I/O错误条件都传播登记失败；关闭错误仍保留原始I/O原因，并让资源错误优先报告。公开Rust方法签名不变；更改的是私有根登记合同。错误文本及`Arc::new`自身仍可能申请内存，本修复没有将它们改为无分配实现。

固定证据分开保存：

- `root-registry-allocation-20261124-r01`：std宿主引用导入，真实2048字节拒绝及同VM恢复。
- `root-registry-datum-20261124-r01`：std布尔datum导入，不依赖新增堆对象来触发根登记增长。
- `root-registry-allocation-nostd-20261124-r01`与`root-registry-datum-nostd-20261124-r01`：相同两场景链接no_std语言核心。
- `root-registry-unit-20261124-r01`与no_std对应批次：容量溢出失败不改登记表，原句柄可查、外VM句柄拒绝、失根登记可裁剪、后续登记与追踪恢复。

真实分配故障均为单次拒绝，之后允许错误构造和清理申请。no_std核心由Linux探针驱动，不等于裸机allocator或MCU固件验收。

## 不依赖GC的宿主根退役

宿主只调用`import_value`并释放最后一个句柄、期间不求值或显式GC时，旧登记表保留失效`Weak`及其Arc控制块。公开分配器探针在预热256次后重复布尔datum导入、克隆及释放，65536/262144/1048576轮分别仍保留3665920/14675968/58716160字节；三组都超出32768字节回归界限。`root-retirement-memory-20261124-r02-failed`保留实际申请字节及三次独立进程输出。首轮探针因持有统计对象的借用而未编译，独立登记build-failed，不计产品缺陷。

现在`Roots::reserve`先利用剩余容量，仅在空间不足时扫描失效登记。扩容需求扣除已退役的条目，先完成fallible预留，成功后才裁剪；预留失败时登记表不变。只存在于内部表的Weak句柄不能复活已归零的强引用；并发释放Root只可能使可裁剪条目增加，仍存活的克隆句柄继续保留。已有大容量不会自动缩小，因此这是按活跃根高水位复用容量，不是容量归零或所有宿主导入无分配的承诺。容量不足时扫描的成本随登记数线性增长；大量存活Root加少量反复退役Root的最坏登记时延仍需独立测量，不能推导固定时间上界。

修复后的std三规模`root-retirement-memory-20261124-r03`与no_std三规模`root-retirement-memory-nostd-20261124-r01`全部通过，测量窗口活跃申请净增长及峰值增长均为0字节。驱动增加ARM路径后，host的r04及no_std的r02再次通过相同三规模；新驱动的ARM64两配置各三规模也全部为0字节，原件分别为`root-retirement-arm64-20261124-r01`与`root-retirement-arm64-nostd-20261124-r01`，包含QEMU摘要及ARM64 ELF身份。四种平台/配置组合不能视为四个不同语言用例。

窗口不求值、不显式GC；同时核对克隆Root及旧列表保活，之后GC与求值42恢复。这里测量分配器请求的活跃字节，不是RSS、设备内存界限、全部对象图或持续OOM保证。两配置各三项单元覆盖退役复用、批量预留和失败原子性；真实根登记分配失败四路径也均以r02复验通过。ARM专项不需要通过完整差分作前置，因为它只裁定该独立内存合同；完整ARM语言门禁与发布仍要求同源码全部差分通过，不能借此绕过原门禁。

```sh
bash tools/remote.sh run python3 tools/run_root_retirement_review.py \
  --report docs/evidence/新的根退役驻留批次.json
bash tools/remote.sh run python3 tools/run_root_retirement_review.py \
  --no-default-features --report docs/evidence/新的无std根退役驻留批次.json
bash tools/remote.sh run python3 tools/run_root_retirement_review.py \
  --arm64 --no-default-features --report docs/evidence/新的ARM根退役专项.json
```

## 大量存活根与稀疏退役

后续审查确认只复用退役位置仍有性能缺口：1023个长期存活根占满1024容量后，每次释放一个临时根再导入，都会扫描全部登记。确定性回归在4096次导入中累计遇到4193280个满表条目，失败原件为`root-sparse-retirement-20261124-r01-failed`。该计数观察触发完整扫描时的登记长度，不等于实际CPU指令数或设备耗时。

现在满表时若退役条目少于登记数的四分之一，优先请求正常增长，给后续短期根留出余量；多数条目已退役时直接复用，维持低存活数量场景的原有容量。额外余量申请失败后尝试最小必要预留，仍有退役位置则原地复用。因此余量是性能优化，不是原本可成功导入的必要条件。必要预留也失败时依然不裁剪登记、不发布新根；已成功取得的容量可保留。

`std/no_std`各四项单元通过，包括稀疏退役扫描总量、容量界限、长期Root及克隆保活、批量预留和失败原子性。新扫描回归使用随操作数线性增长的上限，防止退回每次全表扫描；不宣称单次导入固定时间或无扫描。

公开VM另保留16381个布尔Root，预热不少于四倍持有数量，再做65536/262144/1048576次临时导入、克隆及释放。host的`std/no_std`和ARM64用户态`std`三配置每组三规模通过，活跃净增长0字节、峰值增长680字节；旧列表、克隆及所有长期Root随后均校验，GC与求值42恢复。探针记录耗时但未用它裁定目标设备时延。

压力场景保留1021个Root，在预热及测量期间持续拒绝单次不小于16384字节的申请，以拒绝登记表的可选扩容。host的`std/no_std`和ARM64用户态`no_std`三配置各三规模全部通过；百万轮含预热实际拒绝1052659次，净增长与峰值增长均0字节。拒绝开关在完整性检查和GC前关闭；小于阈值的申请继续允许。这仅证明可选登记余量持续失败时仍可复用退役槽，不能推广为所有内存申请持续失败也能恢复。

固定原件为`root-sparse-memory-20261124-r01`及`root-sparse-memory-nostd-20261124-r01`、`root-sparse-memory-arm64-20261124-r01`；压力对应`root-sparse-pressure-20261124-r01`、`root-sparse-pressure-nostd-20261124-r01`与`root-sparse-pressure-arm64-nostd-20261124-r01`。这些专项不继承旧候选的完整迁移、工程、差分或板测结论。

```sh
bash tools/remote.sh run python3 tools/run_root_retirement_review.py \
  --held-roots 16381 --report docs/evidence/新的稀疏根驻留.json
bash tools/remote.sh run python3 tools/run_root_retirement_review.py \
  --held-roots 1021 --reject-bytes 16384 --no-default-features \
  --report docs/evidence/新的稀疏根压力.json
```

## 故障注入重放

所有报告名必须是新名字。探针禁止core dump，目标目录逐报告隔离，不修改系统allocator或工具链。

```sh
bash tools/remote.sh run python3 tools/run_gc_sweep_review.py \
  --report docs/evidence/新的清扫批次.json
bash tools/remote.sh run python3 tools/run_heap_bookkeeping_review.py \
  --report docs/evidence/新的索引故障批次.json
bash tools/remote.sh run python3 tools/run_heap_bookkeeping_review.py \
  --root-registry --index-bytes 2048 --import-mode datum \
  --no-default-features --report docs/evidence/新的根登记故障批次.json
```

## GC工作区失败的原子恢复

`gc-failure-20261124-r01-baseline`在固定公开VM夹具中先观察21次显式GC申请，再以
21个独立进程逐个拒绝一次；旧实现全部未能正常恢复，原始退出码和stderr保留。
这些申请来自根快照、代码标记、标记队列及代码空闲索引，不能用既有槽数组或
空闲对象索引专项的成功替代。

追踪现在经由私有`TraceSink`接口写入`Worklist`，其`push`、迭代追加及切片追加均先
`try_reserve`。失败位一旦置位，队列停止接收新值；已有内容不会被误当作完整对象图。
所有运行时根来源、continuation、端口、记录、hashtable、语法对象和编译模板使用同一
追踪接口。编译器现有普通Vec收集仍可使用该接口，本修改不承诺编译本身无不可恢复申请。

GC先为代码空闲索引预留每个函数槽的位置，再构造fallible根快照和代码标记表。追踪
过程中若任意队列失败，遍历arena清除本次全部标记，返回`Resource`；不回收对象、
不改堆存活计数、不清扫函数、也不推进成功GC的次数及触发阈值。已成功预留的容量可以
保留，退役Weak登记可以裁剪，这不等于失败时进程物理内存不变。

代码空闲索引由BTreeSet改为保持升序的Vec；容量在追踪前预留，清扫依次覆盖或追加
失活函数编号，清扫本身不申请BTree节点。批量安装代码前一次裁剪被占用的空闲编号，
避免逐函数移除导致重复搬移。槽选择、代码身份及卫生epoch合同保持原规则。

新增`Vm::try_collect_garbage() -> Result<()>`供宿主获取工作区失败。原
`collect_garbage()`保留无返回值签名，失败时安全跳过清扫；自动指令循环、初始化和
结果完成使用fallible入口传播错误，既有错误收尾只尝试安全GC，不用新GC错误覆盖原错误。
错误对象构造、调试快照、析构器及其他内存域仍另行审查。

首版修复的std/no_std各20点实际拒绝均通过；原21次申请与新20次是两候选各自的真实
观察，不能要求失败序号一一对应，更不能算成减少一个语言用例。后续批量空闲索引优化
属于新候选，必须重新固定专项、完整迁移、差分和工程证据。

```sh
bash tools/remote.sh run python3 tools/run_gc_failure_review.py \
  --report docs/evidence/新的GC逐点拒绝.json
bash tools/remote.sh run python3 tools/run_gc_failure_review.py \
  --no-default-features --report docs/evidence/新的无stdGC逐点拒绝.json
bash tools/remote.sh run python3 tools/run_gc_failure_review.py \
  --compatibility --report docs/evidence/新的兼容入口GC逐点拒绝.json
```

每个拒绝场景核对累计账本不变，随后重试GC，核对旧闭包及代码、多次续延、列表、共享
向量、自环、宿主引用和1024个宿主Root，最后同VM继续求值42。注入仅拒绝一次，之后允许
错误构造与清理。不是持续全域OOM、任意对象图、全部自动GC入口、设备allocator或栈耗尽
的证明，不据此关闭T04-04。

## Root共享槽表

前述Weak登记表修复仍为每个新Root创建`Arc<Value>`。公开探针在预热容量后，
连续256轮标量导入、pair_car/cdr、vector_ref、克隆与释放仍观察到申请；持续拒绝
全部申请时旧实现中止。`root-allocation-20261124-r01-baseline`的两个失败场景原件保留。

当前Root持有共享`Arc<spin::Mutex<Registry>>`及槽编号；Registry中的Live槽保存Value
和句柄计数，Free槽保存下一个空闲编号。克隆只增加计数，最后释放立即将槽加入侵入式
空闲链，复用不扫描全表也不单独分配控制块。Vec增长先try_reserve，失败仍返回既有
Resource合同；公开导入仍在对象转换及受管计费前预留。唯一VM所有者负责新增登记，
其他线程只能通过有效Root克隆或释放，因此预留后并发释放不会消耗预留容量。

所有读值、计数、退役及GC根快照在同一锁下执行。槽在最后句柄释放前不会复用，Rust
所有权禁止通过已释放句柄再次克隆，因此不靠可回绕generation防止旧句柄复活。跨VM
检查继续使用共享owner身份，Root相等性仍比较同VM内的Value；同一表只加锁一次，
避免相等比较递归锁。Root可以晚于VM释放，但不会因此保活VM堆，与旧句柄合同一致。
实现仍遵守`forbid(unsafe_code)`，不引入自制原子引用计数的unsafe实现。

主机/ARM64乘std/no_std四配置各9项正式专项通过：两个零申请观察/持续拒绝场景，
七个实际表扩容逐点拒绝。原列表及向量、所有成功导入的根、账本不变、重试GC和同VM
求值42均核对。std七项单元及跨线程20000轮克隆/释放与256次GC竞争通过。持有16381根
后的65536/262144/1048576轮驻留，净增长与峰值增长均0字节。旧稀疏登记压力探针中
“必须实际拒绝可选扩容”的前提不再适用，因为复用路径已经没有该扩容；新的扩容故障
探针仍要求七次真实拒绝，不能以未触发注入算成功。

四配置另各32轮独立并发探针通过。每轮两个工作线程各2048次克隆、比较和释放，VM
线程提前释放自己的Root，再与工作线程最后释放并发进行GC和槽复用；确认宿主载荷
不提前析构，最后由VM线程恰好析构一次，并继续求值42。探针同时覆盖VM释放后Root
仍可克隆、比较和释放。固定批次为`root-concurrency-20261124-r01`及其`nostd`、
`arm64`、`arm64-nostd`对应批次；它们不证明穷尽线程交错或中断安全。

槽表按活跃根高水位保留容量，GC追踪仍遍历已建槽位。spin互斥锁不是中断安全锁；
不得在持锁线程被抢占时从中断服务程序操作Root，否则可能自旋等待。并发测试不是
全部线程交错证明，不承诺公平性或固定目标最坏时延。Vm初始化的共享Arc、错误文本、
其他对象和外部算法仍可能不可恢复OOM，零申请合同只覆盖已预留的Root操作。

```sh
bash tools/remote.sh run python3 tools/run_root_allocation_review.py \
  --report docs/evidence/新的Root申请批次.json
bash tools/remote.sh run python3 tools/run_root_allocation_review.py \
  --arm64 --no-default-features --report docs/evidence/新的ARM无stdRoot申请批次.json
```

## 序列转换和字符串填充

`vector->list` 和 `bytevector->u8-list` 从输入末尾逐项构造结果。每一步先检查工作预算和取消状态，再申请结果的数对。向量元素保留原来的对象身份，字节向量的元素按无符号八位整数导出。两个入口都直接读取输入对象。4,099 个元素的独立进程用例拒绝与源载荷等长的整块申请，两个转换均成功。旧版分别在申请 98,376 和 4,099 字节时中止。[转换反例](evidence/sequence-fill-20261130-r01-sequence-before.json)

`bytevector-copy` 预检目标大小、堆空间及工作预算，再一次性申请副本。独立进程拒绝 4,099 字节的目标申请时，调用返回 `Resource`。回收后宿主仍能读出源对象的全部 4,099 字节，重试能得到可独立修改的副本。此用例在同一 VM 中继续求值得到 42。[双配置恢复报告](evidence/sequence-fill-20261130-r01-focused.json)

`string-fill!` 先验证输入类型、可变性和字符值，再完成写入所需的工作预算检查。整串检查通过后直接覆盖已有字符。32,771 个字符的用例通过别名读回首尾的 U+1F642；错误类型用例向它传入同样长度的向量，Scheme `guard` 收到条件，原向量首元素仍为 0。两种情况下均未触发针对大型缓冲的分配拒绝。旧版分别申请了 131,084 字节和 786,504 字节。[字符串反例](evidence/sequence-fill-20261130-r01-string-before.json)


### 宿主绑定作用域发布

宿主绑定工厂全部成功后仍有一个独立的发布分配点。当前实现使用可失败 owner 和 Entry 预留；若任一点被拒绝，已打开的绑定按逆序撤销并退役，作用域不会对外发布半成品。指定远端的两种拒绝模式已验证返回 `Resource`，但这只覆盖 `HostBindings::open` 的作用域发布入口，不代表其它宿主或所有持续拒绝均已完成。

## 尚未退出的内存域

### 无OS栈观察与不可恢复OOM策略

独立Cortex-M7固件在启动汇编进入Rust之前填充1MiB栈。完整1086项的首轮栈测量
观察159468字节使用、889108字节未触碰，底部256字节保护区完整；扫描自测实际
破坏首字并检测，再恢复哨兵。该结果不是任意程序的最大栈深或溢出防护证明。

不可失败分配接口仍可能调用Rust的终止路径，不能承诺所有内存域都返回Resource，
也不能用catch_unwind恢复已经终止的固件。新增`oom-fail-stop`仅存在于独立示例：
VM初始化后持续拒绝后续申请，明确触发1024字节请求，记录真实拒绝、无分配日志和
panic终止退出1，不执行后续脚本。`mcu-oom-fail-stop-20261124-r02`通过；原r01因
默认Rust诊断跨行且显示0字节而匹配失败，原件保留。报告同时存实际1024及诊断0，
不把两者混淆。一次终止探针不代表全部故障路径都能安全记录，后续不恢复原VM。

固件初始化完成后不可恢复OOM采用结束实例的策略。真实宿主应将VM的故障域与
重要设备控制状态隔离，紧急诊断不能分配，保存复位原因后由板级watchdog或受控复位
重新启动，限制连续启动失败次数。当前只验证新的QEMU进程冷启动；尚无物理复位、
watchdog、ISR或掉电验收，不以该策略关闭全部fallible审计及T04-04。

端口合并候选新增实际扩容失败恢复：std/no_std各两个独立进程先写524288字符，再
观察或拒绝一次4194304字节增长请求。拒绝返回Resource，原有524288字符及末字符97
完整、没有追加前缀，之后提取、GC和同VM求值42恢复。记录为port-growth-failure的
20261124-r02及no_std对应批次；首轮夹具定义顺序错误保留。该注入是一次失败，后续
诊断申请允许；其他Port克隆、错误构造和持续全域OOM仍未全部fallible。

Cortex-M约19MiB堆配置已完成1068共享程序及18基础项，峰值请求15637699字节，
每个VM销毁增量0；默认16MiB的真实容量失败保留。见MCU-EMULATION.md，不能据此
宣称小RAM板型或全内存域恢复完成。

默认VM启动不能只看受管堆。三独立进程的std/no_std测量已分别固定，默认启动活跃请求
约1.91 MB，峰值约4.39 MB；首次求值与GC后约1.66 MB，VM销毁增量归零。std另有56字节
线程中断TLS基线，首轮混入VM生命周期的失败及修订报告均保留。详见
[启动分配与容量基线](STARTUP-MEMORY.md)。这些是64位主机请求量，不能直接作为MCU
最低RAM或全域OOM证明；库裁剪及预编译bootstrap仍需设计实现。

`Arc`对象、错误和诊断、其他`BTreeMap/BTreeSet`、源码与编译工作区、大数与Unicode算法仍需逐域审查。GC工作区已新增fallible路径和单次逐点注入；其中递归语法遍历的栈耗尽、对象析构、全部自动入口及持续拒绝仍未验收。持续拒绝所有小申请、不同目标字宽、栈耗尽及设备allocator的恢复策略未完成。需要继续设计统一的fallible分配边界、紧急错误储备、固定容量配置及故障后隔离/重启策略。不能通过捕获panic代替allocator失败恢复；Rust默认分配失败可能直接abort。

根登记表修复属于新源码候选，须重新执行完整迁移、双VM差分、工程矩阵、Parrot和驻留验证。故障注入通过不自动关闭T04-04，不代替数学差异、可暂停长操作、许可、发布与设备验收。

## 写入字符串和字节向量的切片

`(put-string port text start count)` 的起点和长度按 Unicode 码点计算。`put-bytevector` 的对应参数按字节计算。省略长度表示写到末尾，起点等于长度时可以写入空切片。端口先检查类型和范围，随后按选中的元素数准备转换缓冲区，每个元素占 4 字节。转换额度不足会返回 `Resource`，此时端口仍保有写入前的内容和位置。底层端口扩容或传输失败的行为取决于端口类型。单元素 `put-char`、`put-u8` 直接传入栈上的值。[端口回归](evidence/port-output-slice-20261130-r01-focused.json)

在公开 VM 接口的分配观测中，测试先创建长度为 65,537 的源值和两个空输出端口。只在执行写入指令时统计至少 65,537 字节的单次分配，随后读取并核对实际输出。旧版写字符串的最后一个字符或空切片各触发 1 次这样的分配，字节向量相应场景各触发 2 次。新版在 `std` 和 `no_std` 各测四个场景，全部为 0 次。这个结果覆盖输入切片转换；已有目标端口缓冲区的复制、自定义回调和转码器的分配需分别核验。[分配探针与原始观测](evidence/allocator-port-output-slice-20261130-r01.json)
## 宏模板的源码位置

列表和向量的过程式宏模板会给新对象记录源码位置。首次附加时，堆先检查受管内存上限和累计分配额度，再尝试为 `SourceSpan` 分配存储。分配成功后才扣除额度并向对象发布位置。分配失败时调用方收到 `Resource`，旧绑定和两本账都能保留。更新已有位置时复用原有存储；GC 回收对象时释放位置并回收该对象的受管字节。

在指定 x86_64 Linux 主机上，用 GDB 在 `Heap::set_source` 的调用栈内让一次 72 字节的 `malloc` 返回空指针。旧实现因此收到 `SIGABRT`。修正后的堆测试逐项核对未计费、成功重试、原址更新和回收。`std` 与 `no_std` 核心分别通过包外宿主的列表和向量用例；每次故障后同一 VM 均能读取旧绑定、重新展开宏并继续求值。[旧版退出记录](evidence/source-metadata-20261203-r01-before-std.json) · [公开宿主验证](evidence/source-metadata-20261203-r01-public-local.json)

## 内存输出端口的预留容量

普通内存端口拥有一段可增长的缓冲区。写入终点位于已预留容量内时，VM 直接写入该缓冲区。覆写已有元素时，逻辑长度保持不变。向尾部追加时，每个新增码点或字节在内部占 4 字节。游标跨过原末尾时，间隙用零填充并计入增长量。额度不足时，调用保留端口原先的内容、游标和版本，随后仍可提交能容纳的较小写入。[端口测试与旧版对照](evidence/port-spare-capacity-20261130-r01-merged.json)

在包含 65,537 个元素、仍有预留容量的端口上连续追加 32 次，旧版文本/字节路径分别出现 64/65 次至少 65,537 字节的内存申请。新版相应计数为 0/1，输出长度和首尾观测值一致。独立进程的调用栈把剩余一次 139,264 字节的申请定位到数值创建时的受管堆扩容。缓冲区容量不足后的扩容，以及转码和宿主回调，使用各自的写入路径。[分配观测与调用栈](evidence/trace-port-spare-capacity-20261130-r01.json)


## Engine 执行状态与登记表的真实分配拒绝（2026-12-13）

`Engine::start` 和 `Engine::interaction` 原先在 `Rc::new` 及登记表 `push` 时遇到系统分配拒绝会中止。现在先用 `try_reserve` 准备登记槽，再通过 `owner_cell::Shared` 可失败地发布执行状态；成功后登记弱句柄。弱句柄不延长执行载荷的生命周期，最后一个 owner 在载荷析构前禁止升级，析构 panic 也不会重复释放。Cell/RefCell 保持单 owner 线程约束，库仍禁止 unsafe。

指定远端 Linux 64 位实测：执行状态申请为 3,456 字节，登记表首次和已有四会话的扩容分别为 32、64 字节。测试两次校准真实分配序号，再分别执行单次和持续拒绝；旧版本 10 次中止，修复后 10 次都返回 Resource，旧会话、同 Engine 重试与关闭成功。该数据是本候选的布局观测，不是跨平台固定大小或全域 OOM 证明。唤醒控制块与订阅表仍有独立待验任务。

证据：`engine-publication-20261213-r05-before-frozen` 与 `engine-publication-20261213-r06-final`。


## 唤醒共享控制块和订阅表（2026-12-13）

旧 Signal 先分配 Box 再转标准 Arc，第二次分配不能返回错误；旧订阅表 push 的扩容也可能中止进程。现改用 triomphe 单次可失败申请，弱订阅仅保留唤醒设施，原子 owner 计数在最后 owner 退出后禁止升级。Signal 不持有 VM、Engine 或业务资源；实现没有新增 unsafe。订阅表先 try_reserve，Engine 启动/交互创建/await_work 传播 Resource；PendingToken::wait 将失败发布到待完成操作，再由现有派发退役路径完成 hook 与状态清理，已完成结果不会被覆盖。

指定远端同一永久测试的 14 个子场景：旧版全部 SIGABRT，修复后全部返回 Resource，原 VM、Engine 和交互环境可重试；挂起取消与关闭各一次，迟到完成被拒绝。38 项定向测试及三项工程检查通过。控制块观测为 40 字节，订阅表首次/增长为 32/64 字节，只代表本候选和测试平台。ThreadInterrupt 首次共享状态创建另列 T04-04.1214。证据：wake-allocation-20261213-r03-before、wake-allocation-20261213-r05-after。


## 线程中断冷初始化与合批回归（2026-12-13）

线程尚未导出中断共享句柄时，查询及宿主中断记录使用 TLS 中的标志，不申请堆空间。新增 ThreadInterrupt::try_current/try_new，以 triomphe::Arc::try_new 发布共享状态；try_current 失败不清除已记录中断。旧 current/Default 作为兼容包装保留，在资源拒绝时可能 panic，需恢复的宿主应迁移到 try_ 入口。内部 await_work 传播 Resource，PendingToken 等待通过既有退役路径清理。

首次基线只在冷 await_work 的两种拒绝中复现 SIGABRT；旧 Vm 构造会预热线程状态，因此旧挂起入口并未测到冷初始化，原宿主中断转换用例通过。修复后构造不再隐式导出句柄，新增真实冷等待、挂起退役、中断转换、已记录中断在共享导出失败后的重试，41 项专项与四项工程检查通过。首次完整合批发现旧参数向量测试的跳过计数过时，以及 no_std+test-support 缺少串行锁；均单列 .1215，未把专项结果当成全量通过。


## Realm 记录表与文件系统共享块（2026-12-13）

Realm 原先的 Box 转 Arc、BTreeMap 插入和 make_mut 深拷贝在真实分配失败时中止。原版 5 项测试的 10 个子进程均 SIGABRT。记录表现在使用可失败分配的有序 AVL 节点及 triomphe 共享块；独占替换先准备值，共享写入完成整表复制才发布。5 项永久测试逐次拒绝合计 50 次申请，旧表、共享快照及重试保持正确，专项 56 项与四项工程检查通过。

默认文件系统配置、VM 文件会话及绝对目录原版的 6 个子进程也均中止。FileSystemHandle 将内建后端改为一次可失败共享发布，并无分配包装宿主已有 Arc。绝对目录使用 try_reserve 准备存储，io 错误采用 OutOfMemory 类别，不分配错误正文。显式 in_directory_from/with_working_directory_from 以绝对基准解析相对目录，避免调用 std::env::current_dir；原兼容接口继续支持宿主 CWD，但其标准库内部申请不在新接口的恢复证明内。最终 45 项定向及四项工程检查通过，全域 OOM、最终 SDK 与物理设备验收仍分别跟踪。
