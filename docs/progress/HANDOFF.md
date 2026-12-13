# 原生状态退休续接（2026-12-14）

.660/.661已验证：14文件、421项同源，std3345/no_std2968共6313核心与4门禁通过。
新9方法，两配置各9。正式接入未重复测试。34种PendingWork与9种NativeWork盘点及
完整边界见GC-SCHEDULING.md。所有编译、格式化、测试均在指定远端执行。

native_work/retirement.rs穷尽enum；15类可变长所有权逐项释放，其余固定/POD或限深
余项最后释放。Angle内部精度栈最多25层单独说明。ListSearch内部相等比较失败先标记
rejected，再与普通遍历共享64步预算，避免直接析构残留todo。
control_state预留5个completed-native槽，错误执行槽另外接纳尚active的工作；step的
Ok(Some)/Err先交接后传播，Ok(None)才恢复active。run_inner优先退休，不增加指令数。
后继工作与完成槽可共存；嵌套错误保留外层与两个深度槽，反复展开先drain旧负载。
交接和原生排空不分配；真实单次/持续拒绝和VM销毁通过。VM本体未增加按值字段。

原始失败保留：r01测试Number构造API写错；r02两个夹具路径错误（原42帧、短apply）；
r03默认单元6项通过但DebugEvent.procedure类型误用导致拒绝夹具编译失败；r04双配置
16项定向通过；r05加嵌套后6313核心与4门禁全部通过。

下一步.663宿主列表修改触发ListCopy/ListAppend/ListApply.restart：当前clear/truncate
会同步丢弃积累值，需保留待清理段并在advance预算内排空，重复重启/GC根/取消/拒绝验证。
.664旧debugger.failure/debug_failure_frames；.665Plan/Worklist与clear_frames/transfer/exit；
.666Container/ListCopy等把大结果Vec交给heap.alloc后被拒绝及发布前构造入口仍直接析构。
这些不得用本批只保证PendingWork尚持有余项的交接测试代替。其余.630/.625/.1241及
最终完整工作区/JVM/R6RS/四包/7200秒且至少36000轮长稳继续。真机与生产签名外部阻塞。
无活动构建。不做Actor独占VM专项。

权威Rust交付仓为`${SCHEME_PROJECT}`，main，GitHub为`zshuo336/parrot-scheme-rust`。JVM只读参考为`../languages/parrot-scheme-jvm`，HEAD be9e30cb6215fd127c0574f809f44c35e2348ec9，清洁。真实目录从仓外本机配置展示；会话Parrot worktree不是交付仓。所有编译、测试和格式化只在指定远端隔离环境执行，正式同步用--source-update独占锁，完整验收用--release共享锁。

此前Root注册表64槽与发布失效、环境AVL定位、堆状态机与写入失效、代码清扫/退休、原生根分页及语法根暂停扫描均有固定组件证据。上轮syntax-roots正式22项和4门禁对应414项来源；更早完整6821项对应代码清扫/原生/语法/续延修改之前的413项来源，不能覆盖新代码。此后累计新增86个测试方法（std86/no_std83）；下一全量预期6990项，最终以逐目标逐名实际清单为准。

当前所有测试进程已结束，无活动长稳。核心收敛后合批全工作区、当前JVM迁移/差分/标准、四包、最终7200秒且至少36000轮SDK长稳。旧四包绑定更早412项来源，不继承给新代码。

总任务61项：54已验证、3进行中、4外部阻塞。MCU/RK3576真机和生产签名缺失保持外部阻塞，不再询问。不做Actor独占VM专项。进度服务保持http://127.0.0.1:8784/PROJECT_TODO.html，不杀端口；只读页面/API可用性需核对，不绕过此前浏览器origin审批拒绝，不宣称视觉验收通过。

公开工作区及全部Git对象推送前审计，唯一身份zshuo336 <zshuo336@gmail.com>；实际机器路径、地址和原始报告留仓外。每次状态变化同步任务、计划、页面与保存点。无任务移除，整体goal未完成。

远端旧input-storage及gc-scheduling候选的target已按T06-04.1581删除，释放约8.79GiB；源码/归档/原始证据保留，当前error-gc候选target保留，需复现旧批次时重新构建。
