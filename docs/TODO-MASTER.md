# 项目进度总入口

parrot-scheme-rust 独立于 JVM 和 Parrot 上游仓库。任务覆盖 JVM 审查、标准语言、宿主嵌入、测试迁移、端侧验证和发行。当前数量、状态及移除记录见[实时进度页](http://127.0.0.1:8784/PROJECT_TODO.html)和[范围清单](progress/scope.json)。

## 权威来源

- Rust 的 JVM 对标目录是 `../languages/parrot-scheme-jvm`。核心解释器位于其 `core/src/main/java/parrot/lang/scheme`。源码审查、测试迁移和发行使用同一份[JVM 来源配置](../compat/current-jvm-source.json)。
- [总任务清单](TASKS.md)：唯一状态、已做与待做、依赖、验收、人日和证据ID。
- [完整执行计划](EXECUTION-PLAN.md)列出各项任务的实现、验证、退出条件和依赖。
- [实时页面](progress/PROJECT_TODO.html)：与原进度系统相同模板，实际服务URL见当前交接记录。
- 活动任务及移除记录见[范围修订](progress/scope.json)。每个小步的变更原因见[总任务清单](TASKS.md)。
- [当前执行与批次](progress/current.json)：当前任务、队列、边界、分组和证据索引。
- [页面配置](progress/config.json)：阶段、端口、允许文档与仓库映射。
- [历史进展](PROGRESS.md)：区分新目标与2026-11-18旧候选证据。
- [早期模块方案](PLAN.md)、[架构](ARCHITECTURE.md)、[语言](LANGUAGE.md)、[测试](TESTING.md)、[远端环境](REMOTE_BUILD.md)：保留已有详细资料；部分待按新基线修订。
- [内存失败与恢复合同](MEMORY-FAILURE-RECOVERY.md)：分域记录真实allocator失败、恢复及尚未覆盖的OOM范围。
- [标准库配置与驻留裁剪](LIBRARY-PROFILES.md)：显式库集合、传递依赖、Vm/Engine/Executor用法及同源容量证据。

## 需求对应

- 独立命名及目录、参考项目隔离：T00-02、T00-03、T05-02。
- R6RS及JVM全部语法语义、统一Scheme源码：T01-01至T01-10、T03-03、T04-01。
- 虚拟机与运行时按Rust定制、扩展性：T01-07、T02-02至T02-04、T02-08、T05-01。
- 不含Android或MQTT业务：范围明定；不裁掉JVM非业务语言工具合同。
- 嵌入式、MCU、RK3576：T04-02至T04-05、T05-04至T05-06。
- Parrot框架嵌入：T05-02、T05-03，核心保持单向依赖。
- Java 语言断言和通用宿主测试的迁移、差分及工程验证归入 T03-01 至 T03-06。原冻结集共有 4,236 个登记点。T03-07 至 T03-12 分别追踪上游后续的符号打印、精确除法、标量与端口边界、数值幂、双向端口和有理逼近修订。
- 最新JVM全面review后完整对齐：T00-04及T01/T02/T03，不以原始JUnit通过替代review。
- 完整TODO及进度页面：T00-01、T06-03；工业交付最终裁定T06-04。

## 目录与证据

`docs/progress/evidence/<批次>/raw.json`保存原报告，`report.json`保存派生指标、执行主机、原始摘要和限定范围。新ID拒绝覆盖。`docs/progress/checkpoints/`保存跟踪来源及manifest，明确不含源码备份。离线HTML是当时数据快照，不随任务变化。

`docs/evidence/`为工具持续生成的工作报告，可能被新运行替换；页面批次不直接绑定这些可变文件，而绑定复制后的不可变批次路径。历史证据保留在`docs/evidence/history/2026-11-18/`，不会因旧测试成功关闭新版任务。

## 操作

每次推进都必须核对 PROJECT_TODO 的任务与实际工作是否一致：新增工作先映射已有任务，确实缺项时同时补齐 TASKS、执行计划及 scope；移除任务保留编号、日期、原因和决定，登记在 scope.removed_tasks 并在当前说明标明，不静默删除；状态、已做、待做或验收证据变化时更新对应任务。未通过的报告也必须登记，运行中不能记作通过。

同步完成后核对实际服务 `/api/status` 的任务集合、状态、最新批次及 removed_tasks，确认 warnings 为空，页面刷新后反映最新内容。新增证据必须同时检查不可变原件、current.batches 索引及任务的证据字段，避免仅有报告文件而页面漏登。状态不满足完整退出条件时继续保持进行中，并写明剩余工作。每轮保存追踪保存点和离线页，跨会话沿用此规则。

2026-11-24已核对全部固定目录并补齐22份历史报告索引；仅`latency-review-20261121-r01`的原摘要6298124字节超过页面4MiB读取上限，以已登记r02精简版展示，两份原件SHA256均为`b1a4bb46e065ee274e9c4e7113dac3646e6fc4ae72fdf46b43b6e3feead7c34a`。这是明确的展示替代，不删除报告或任务。逐份操作、原摘要及关联任务见固定批次`tracker-history-index-20261124-r01`。后续不得默许新的目录漏登。

页面保留技能原模板，2026-11-24新增一行本地CSS修订：当前网格子项允许收缩，主内容中的长SHA256及测试名允许换行。未加此约束时390px视口出现约523px宽度溢出；仅修复SHA后证据正文仍溢出，两失败批次另存。最终r03完整浏览器32项通过，T06-03从进行中恢复已验证。项目结构校验要求剔除这一精确修订后与原模板逐字节一致，避免把本地修复误称为未经修改的模板。

```sh
# 编辑来源后，在指定远端校验和保存。
bash tools/remote.sh sync
bash tools/remote.sh run python3 tools/progress_tracker.py --root . sync-plan
bash tools/remote.sh run python3 tools/progress_tracker.py --root . check
bash tools/remote.sh run python3 tools/progress_tracker.py --root . checkpoint --note '实际成果和下一动作'
bash tools/remote.sh run python3 tools/progress_tracker.py --root . export --output docs/progress/PROJECT_TODO_OFFLINE_新批次.html

# 本机仅启动只读页面服务，不编译、不运行语言或自动测试。
python3 tools/progress_tracker.py --root . serve --port 8784
```

服务仅监听127.0.0.1；端口占用顺延，不关闭原服务。页面每30秒可见时刷新，也可手动刷新。只允许访问固定页面、状态API和配置白名单文档，不把整个项目目录发布为静态站点。

固化报告示例：

```sh
bash tools/remote.sh run python3 tools/progress_evidence.py --kind regression \
  --source docs/evidence/jvm-update-regression.json --id rust-language-new-batch \
  --title '自动语言回归' --task T03-02 --register
```

实际批次ID须使用ASCII字母、数字、短横线或下划线，例如`rust-language-20261120-r02`。命令输出证据SHA256；把ID填入对应任务的证据字段。关闭任务前逐条裁定退出条件，填写verified_task_ids、剩余0及已验证状态，再sync-plan和check。

## 恢复与限制

恢复前比较当前来源与保存点manifest，不覆盖后来的改动。恢复单份任务文件后应同时检查scope、计划、当前指针及批次引用。现场实现工作不包含在跟踪保存点中，源码仍在独立项目目录；交接需记录相关代码变更及下一测试命令。凭据、SSH认证和整个私密运行目录不得进入页面、离线导出或快照。

页面采用 project-progress-tracker 模板。Reader 增量参考的 core 和 cli 原始 JUnit 已通过 1307 项。host-api 另按 451 个原始测试方法审查，首批 41 项通过 JVM 执行。Rust 迁移结果见 T03-01、T03-06 及各批次原件。


GC可恢复调度的当前实现、根来源、写入屏障与剩余验收见[实施记录](GC-SCHEDULING.md)，进度页文档菜单也可直接打开。

交互命令输入的前缀保留、取消信号、端口位置和换流合同见[交互输入恢复](INTERACTION-INPUT.md)，对应T04-04.1242。
