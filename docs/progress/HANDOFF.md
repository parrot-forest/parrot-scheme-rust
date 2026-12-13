# 当前续接记录（2026-12-13）

权威 Rust 仓为 `${SCHEME_PROJECT}`，独立 GitHub 项目为 `zshuo336/parrot-scheme-rust`，运行时代码基线为 `15866440`。JVM 只读参考为 `../languages/parrot-scheme-jvm`，当前 `be9e30cb6215fd127c0574f809f44c35e2348ec9`。会话 Parrot worktree 不是交付仓。实际机器路径只存本机进度服务的仓库外配置。

所有编译、测试、格式化只在指定远端 `${SCHEME_REMOTE_ROOT}` 执行。当前长稳持有 `tools/env-run.sh --release` 共享锁；源码同步必须等锁释放再用 `--source-update`。本轮宿主诊断工具修复已在 `.env/runtime-storage-host-tool-r02.py` 独立候选复验，SHA 为 `a1e8b5857c670027079b527e76b8b38f1b51827cacf3cb9490ff465884da0138`，与本地待提交文件一致；未改动正在验收的运行时代码。

当前已验收的输入与结果：

- `runtime-current-be9e30c-20261213-clean-*`：std 3684、no_std 3048、JVM迁移4638断言、1380共享程序、493项R6RS义务。
- `runtime-storage-be9e30c-20261213-sdk`：双归档一致，空缓存逐名6732项通过，20个共享示例与包外消费者通过；归档SHA为 `cd96b88fe89596a1e1e228e50d415312ce441fd8b67a362715c8979a934bcb08`。
- 同前缀 `install-r02`：32项安装升级回滚；`host-r02`：41项宿主；`allocation-map`：262项位置和实际调用匹配；`latency`：112项采样，不能视为目标时延合格。
- 同前缀 `arm`：7390项；`rk3576`：1380项解包重放。RK原始工具批次为不带后缀的 `runtime-storage-be9e30c-20261213`，最终报告通过 `publication_origin` 保留其摘要；采用目标文件名的归档字节不变。
- M7 `mcu-external` 与 `mcu-full` 各1407项，`mcu-base` 14项，`mcu-oom` 1项通过。第一次制包被拒绝：执行期间公开差分摘要去除了机器信息，最终不可变性检查检测到变化；语言源码、原始差分和固件未变。失败为 `mcu-pack-receipt-change`。报告与公开摘要都属于在用验收输入，后续必须冻结。

正在运行：

- 两小时长稳，终端会话 `61258`；日志 `.env/runtime-storage-soak.log`；原件 `docs/evidence/runtime-storage-be9e30c-20261213-soak.json`；样本 `.env/runtime-storage-be9e30c-20261213-soak/events.out`。参数7200秒、至少36000轮，不得降低。来源清单 `.env/runtime-storage-be9e30c-20261213-manifest.json`。
- M7只重放离线包，终端会话 `48751`；日志 `.env/runtime-storage-mcu-pack-r02.log`；预期原件 `docs/evidence/runtime-storage-be9e30c-20261213-r02-cortex-m7-qemu.json`。复用已通过的三个同源固件报告，未重编译语言。
- 本机进度服务会话 `53986`，地址 `http://127.0.0.1:8784/PROJECT_TODO.html`，保持运行。

下一步：

1. 收集M7包复验、长稳结果；逐份固定原件摘要，发布不含机器身份的公开摘要。原始报告和日志仍保留在远端及仓库外私有缓存。
2. 完成当前Linux CLI归档的包外执行验收和四包校验清单。安装报告中的候选归档已验收，但尚未登记为本轮 `cli-archive`；不能把旧包或旧125项记录当作当前结果。
3. 完成当前源码、JVM、SDK的最终绑定索引和软件门禁汇总。四包摘要必须绑定新的不可变保存点，真实设备和生产签名继续外部阻塞。
4. 长稳释放锁后，通过独占锁同步工具与进度源；不得为同步打断长稳或绕过锁。当前最新进度副本在远端 `.env/progress-runtime-storage-20261213`，该隔离目录用于进度合同检查，避免改动验收中的主目录。
5. 继续按T04-03、T04-04的真实退出条件核对未完成的可暂停范围及全域OOM边界。现有专项、主机测量、仿真和发行检查均不自动关闭这两个父任务。

公开仓库作者、提交者统一为 `zshuo336 <zshuo336@gmail.com>`。提交前扫描全部公开文件、路径和新增证据；失败后禁止继续提交。不得把私有原件、机器实际路径或旧身份放入Git。SDK第三方Windows绑定中存在错误数据参数名的词内匹配，需区分平台API名称与个人身份，不能为字符串扫描更改第三方ABI。
