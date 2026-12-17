# JVM 对标与远端验收

当前 JVM 上游是 `../languages/parrot-scheme-jvm`。从 Rust 项目根目录使用 `tools/current_jvm.py` 将新快照采集到仓库外，来源配置在 `compat/current-jvm-source.json`。历史批次的脚本和补丁记录了当时的来源，复现历史批次时保留这些记录。新源码审查、断言迁移、差分和发布必须关联当前快照的归档 SHA-256。

编译和测试可在配置的远端环境 `${SCHEME_REMOTE_HOST}:${SCHEME_SSH_PORT:-22}` 通过 `bash tools/env-run.sh` 或本机直接运行 Cargo。

切换快照后，在远端执行 `bash tools/env-run.sh python3 tools/run_jvm_review.py --deterministic-reference`，为该快照生成可复用的 JUnit 报告和 CLI。SDK 共享示例和外部套件默认读取快照同名的 `-reference` 批次，并核对完整源码清单、补丁及 JAR 依赖摘要。

同一 JVM 快照有多次 JUnit 验收时，可在快照目录的 accepted-reviews.json 中按 original 和 reference 分别指定报告文件名 name 及 sha256。CLI 与规范索引在取用复验报告时核对摘要，并继续验证快照、执行记录及制品。

在远端以 `bash tools/env-run.sh --release 命令 参数…` 启动完整发行批次。共享锁从首项源码校验持有到所有子任务退出。手工更新远端构建根的源码或 JVM 快照配置统一通过 `bash tools/env-run.sh --source-update 命令 参数…` 获取同一文件的独占锁，`tools/remote.sh sync` 的源码传输也获取独占锁。等待期间在独立候选目录继续编辑和验证。
