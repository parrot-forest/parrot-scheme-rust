# 来源位置图退休续接（2026-12-14）

.674已验证：4文件（含1个新模块）、426项来源同摘要；std1797/no_std1421共3218项相关回归及4门禁。新增8方法，std8/no_std7。
4文件：source_retirement.rs（新增）、code_gc.rs、lib.rs、tests/allocator_recovery.rs。
RetiredSource无分配接纳SourceSpan，固定大小工作链展开origin/expansion图；失败
先于拆解，部分工作区计费。RetiredFunction.locations共享64步预算，叶位置每条一步；
Heap计费、代码清扫取消/配额/重启保留所有权。正常步数线性；Drop无分配/无递归但
可重扫祖先，仍不承诺墙钟时延。其它宿主直接SourceSpan Drop尚未改造。

before-r01确认512层同步释放；r01夹具Cancellation API误用，编译失败测试0；r02
定向std9/no_std8（含1已有单元）；r03 std1797/no_std1421共3218及4门禁。formal-r01
426项同源四文件接入，接入测试0。新增8方法，std8/no_std7；上一全量6821后累计
std129/no_std124，下一全量无新增预计7074。小栈仅std，额外allocator仅test-support。

下一步.673/.630继续Datum/Plan/Code、Wrapped/Context、规则和运行时Datum统一退休；
可复用RetiredSource处理位置分支。本次尚未改动compiler/syntax_roots.rs，Source仍由
future直接拥有；需沿用.672共享块交接方案并接入通用树退休。宿主直接Drop仍是.625。
随后.669执行重置、.666发布拒绝、.625捕获/尺寸遍历/宿主Drop、.1241全域账本。
当前仅工作链计费，来源本体完整物理/累计逻辑未验收。父状态54/3/4；新增674无移除。

核心收敛后合批完整工作区、最新JVM/R6RS差分、四包和7200秒/至少36000轮SDK长稳。
真机和正式签名缺失，保持外部阻塞；不做Actor独占VM测试，不派子代理。JVM只读
be9e30cb；全部编译/格式化/测试只在指定远端，正式接入--source-update，发行--release。

已清除continuation-retire、error-retire、native-retire、list-restart四份旧target，
释放17025076819字节，清理后36257292288字节可用；新候选构建会再占用。核对候选
源码/成功formal报告/进程/Cargo锁后删除，list-restart使用formal-r02；全部源码、
原始报告和归档保留。清理证据retired-target-cleanup-20261214-r01已登记。
公开仓逻辑路径，真实路径仓外覆盖；页面8784共16个目录条目。提交后审计全部Git
对象与工作区，身份只用zshuo336 <zshuo336@gmail.com>，通过后推送。
