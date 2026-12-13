# GC续延来源退休续接（2026-12-14）

.672已验证：7文件（含1个测试支持模块）、425项来源同摘要；std1791/no_std1416共3207项相关回归及4门禁。新增7方法，std7/no_std6。
7文件：vm/root_trace.rs、heap/collection.rs、vm/retirement.rs、heap.rs、lib.rs、
heap/continuation_cursor_probe.rs（新增，仅test-support）和tests/allocator_recovery.rs。
共享块拥有一次Source；future借用该块，不增Source强引用或Vm内联容器。drop future后
原块唯一所有者无分配接纳RetiredContinuation，首片只交接/邮箱页，后续至多64操作。
Heap保留来源，根页与来源分片；固定链申请量计费，失败/取消/重复discard不丢所有权。
扫描future本身失败后再移除堆所有者的真实allocator边界已通过。默认公开API不变。

before-r01为夹具私有字段编译失败；before-r02确认旧版整棵来源即时释放；r01为4/5，
修正深树首片无根输出的夹具假设；r02定向11、r03定向13；r04 std1791通过但测试
Clippy失败；r05最终3207和4门禁。formal-r01七文件425项同摘要接入，接入测试0。
std1038+594+157+2=1791；no_std949+319+146+2=1416。两个额外allocator用例仅
启用test-support执行，未与普通allocator重复计数；Clippy两配置均包含test-support。
小栈用例仅std。累计自完整6821后新增std121/no_std117，下一全量无新增预计7059。

下一步.673/.630：语法和字节码来源树统一退休，包含Datum/Plan/Code、Wrapped/Context、
规则、SourceSpan链和运行时Datum。OwnedRoots在compiler/syntax_roots.rs，Source仍被
future直接拥有；不得沿用一次Drop或clone绕过最后所有者边界。续延共享块方案可借鉴，
但语法树需要通用退休所有者及失败栈安全兜底。尚无.673实现候选，.671/.668保持进行中。
随后.669执行重置、.666发布拒绝、.625捕获/尺寸遍历/宿主Drop、.1241全域计量。
本批只计退休工作链，游标共享块和保留来源本体的完整物理/累计逻辑仍未验收。

最终完整工作区、当前JVM/R6RS差分、四包、7200秒且至少36000轮长稳待核心收敛合批。
父状态54已验证、3进行中、4外部阻塞；新增必需.672/.673无移除。MCU/RK3576设备
和正式签名缺失，不再询问；不做Actor独占VM专项、不派子代理。JVM只读be9e30cb。
编译/格式化/测试只在指定远端独立环境，正式接入--source-update，完整发行--release。
远端本批读到19GiB可用；四个旧候选target约16GiB可在来源/报告/进程/锁核对后清理，
本批未删除，下一大构建前需检查。真实目录留仓外覆盖，进度页8784，15个目录条目。
公开仓和全部Git对象审计通过后推送，唯一身份zshuo336 <zshuo336@gmail.com>。
