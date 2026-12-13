# 旧调试容器退休续接（2026-12-14）

.664已验证：七文件、424项同源；std1769/no_std1395共3164项相关回归及4门禁通过。新增7方法，双配置各7。
原始批次before-r01：旧版4096索引在新提交同步释放；r01六项单元通过但集成误用私有字段
导致编译失败；r02双配置14定向通过；r03最终相关回归/门禁通过，formal-r01七文件同源
接入，正式接入执行测试0。旧批次与精确源码归档全部保留。实现与边界见GC-SCHEDULING。

旧debugger.failure和debug_failure_frames在原替换点进入已有堆上控制块的五个深度槽；
每片64条目，空转移不覆盖旧槽，当前失败局部变量及快照继续可见。调试退休不计Scheme
指令；无新公开API。SourceSpan子树析构、新快照生成和宿主Drop未由本批关闭，完整控制
状态计量仍待.1241。本批7新方法双配置各7；自完整6821来源以后累计新增std99/no_std96，
下一全量预期7016，以实际逐名清单为准，不能将旧完整验收继承给当前424项来源。

下一步.665：丢弃GC Plan.roots/Worklist<Value>、Heap collection负载，以及clear_frames/
transfer/exit/reset逐个审查。当前只有只读入口盘点，尚无候选修改。.666原生结果Vec
交给heap.alloc被拒绝及发布前/同步构造入口。其余.630/.625/.1241与最终完整工作区、
当前JVM/R6RS/差分、四包、7200秒且至少36000轮SDK长稳继续开放。

权威Rust交付仓`${SCHEME_PROJECT}`，main，GitHub为zshuo336/parrot-scheme-rust。
JVM只读参考../languages/parrot-scheme-jvm，HEAD be9e30cb6215fd127c0574f809f44c35e2348ec9，
清洁。真实目录通过仓外本机配置展示；会话Parrot worktree不是交付仓。编译/测试/格式化
全部在指定远端独立环境，正式接入--source-update、完整发行--release。

总任务61项：54已验证、3进行中、4外部阻塞。MCU/RK3576真机和发布方签名缺失，
不再询问。无活动构建，不做Actor独占VM专项。进度服务保持8784，不杀端口；HTTP/API
检查不等于视觉验收，不绕过既有浏览器origin拒绝。当前源码未作最终完整发行验收。

公开仓与全部Git对象推送前审计，唯一身份zshuo336 <zshuo336@gmail.com>；真实机器
路径/地址与原始报告留仓外。所有状态变化同步计划、证据、页与保存点。整体goal保持active。
