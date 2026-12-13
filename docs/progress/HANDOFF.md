# 当前续接记录（2026-12-13）

权威Rust仓为 `${SCHEME_PROJECT}`，独立GitHub项目为 `zshuo336/parrot-scheme-rust`；本批修订从e77efc50开始，当前共享发布修复已通过验收。准确最新提交和工作树状态由本机目录清单提供。JVM只读参考为 `../languages/parrot-scheme-jvm`，HEAD为be9e30cb6215fd127c0574f809f44c35e2348ec9，工作树清洁。会话Parrot worktree不是交付仓；真实路径只存仓库外本机页面配置。

所有编译、测试和格式化只在指定远端进行。隔离候选 `.env/runtime-reader-enum-20261213` 已完成 `shared-publication-20261213-workspace-r02`；正式根已在独占锁内接入27份源码与3份包外夹具，412项来源与候选和本机一致。

本轮修改包括SharedHandle/WeakHandle、宿主身份与授权、Fiber登记、执行控制、IoBytes异步输出和静态来源名称；包外消费者及SDK迁移文档已修改。

已完成：

- 5个旧共享发布SIGABRT和1个异步输出SIGABRT已固定，后者由GDB确认owned_call。
- 共享相关74项、包外宿主36项及1项逃逸编译拒绝，共111项通过。
- 异步输出和来源双配置125项相关验收通过。
- 首轮全量发现旧登记探针依赖标准Arc布局，保留失败；改为逐申请单次/持续拒绝，输出探针按目标动态校准，4项专项通过。
- r02标准配置3727/no_std3066共6793项通过，旧测试缺失0；双配置Clippy、CLI Clippy、fmt与生产MIR通过。

下一步：按当前源码核对T04-03/T04-04完整退出条件，合批执行最终差分/迁移、四包和最终SDK7200秒长稳。旧15866440长稳与四包报告不能覆盖本轮修复；MCU/RK3576真机和发布方签名继续外部阻塞。

本机进度页保持 `http://127.0.0.1:8784/PROJECT_TODO.html`；原服务继续运行，不按端口杀进程。进度合同在远端 `.env/progress-runtime-storage-20261213` 副本检查。
